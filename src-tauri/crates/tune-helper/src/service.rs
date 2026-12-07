//! Service Windows natif `PeriphHubTuneSvc` (compte SYSTEM, canal nommé `\\.\pipe\PeriphHubTune`).
//!
//! Correctifs sécurité v2.3 (C1, C3, I4, I8, I20, N3) :
//! - C3 fail-closed : si le durcissement ACL de `C:\ProgramData\PeriphHub\Tune` échoue, le service s'arrête sans lancer le watchdog ni le canal.
//! - SDDL `D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x0012019B;;;AU)` : interdit `FILE_CREATE_PIPE_INSTANCE`.
//! - `FILE_FLAG_FIRST_PIPE_INSTANCE` sur la création initiale : empêche le squatting du nom de canal.
//! - Contrat Microsoft respecté : lecture (`ReadFile` borné 3 s via `PeekNamedPipe`) AVANT `ImpersonateNamedPipeClient(h)`.
//! - Authentification stricte : chemin canonique exact (`%ProgramFiles%` ou `<ProfileImagePath(owner_sid)>\AppData\Local\Programs\PeriphHub\periphhub.exe`), SID == `owner_sid`, session == console active.
//! - Anti-DoS (N3 / I20) : zéro écriture avant authentification, jamais de `FlushFileBuffers` bloquant, écriture réponse asynchrone (`FILE_FLAG_OVERLAPPED` + `WaitForSingleObject` 2 s + `CancelIoEx`).
//! - Mutations sensibles (`accept_disclaimer`, `apply_cpu`, `rearm`) interdites sur le canal non privilégié.

use crate::{cpu, ops, win};
use serde_json::{json, Value};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tune_core::state::{CpuProfileTarget, GpuProfileTarget};
use tune_core::watchdog::RearmTarget;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, RevertToSelf, TokenSessionId, TokenUser, PSECURITY_DESCRIPTOR,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, ImpersonateNamedPipeClient,
    PeekNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SetServiceStatus, StartServiceCtrlDispatcherW,
    SERVICE_ACCEPT_POWEREVENT, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_POWEREVENT, SERVICE_CONTROL_SHUTDOWN,
    SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS,
    SERVICE_STATUS_HANDLE, SERVICE_STOPPED, SERVICE_STOP_PENDING, SERVICE_TABLE_ENTRYW,
    SERVICE_WIN32_OWN_PROCESS,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, OpenProcess, OpenProcessToken, OpenThreadToken,
    WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// SDDL strict (C1) : `SY/BA` complet, `AU` lecture/écriture données SANS `FILE_CREATE_PIPE_INSTANCE` (0x0004).
const PIPE_SDDL: &str = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x0012019B;;;AU)";
const IDLE_STOP_SECS: i64 = 180;
const MAX_CONCURRENT_CLIENTS: usize = 8;
const CLIENT_READ_TIMEOUT_MS: u64 = 3_000;
const CLIENT_WRITE_TIMEOUT_MS: u32 = 2_000;
const PBT_APMRESUMESUSPEND: u32 = 0x0007;
const PBT_APMRESUMEAUTOMATIC: u32 = 0x0012;

static mut SVC_STATUS_HANDLE: SERVICE_STATUS_HANDLE = null_mut();
static SVC_STOP: AtomicBool = AtomicBool::new(false);
static POWER_RESUMED: AtomicBool = AtomicBool::new(false);
static LAST_ACTIVITY: AtomicI64 = AtomicI64::new(0);
static ACTIVE_CLIENTS: AtomicUsize = AtomicUsize::new(0);

struct OwnedHandle(usize);
impl OwnedHandle {
    fn as_raw(&self) -> HANDLE {
        self.0 as HANDLE
    }
}

struct ImpersonationGuard;
impl Drop for ImpersonationGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = RevertToSelf();
        }
    }
}

#[derive(Debug, Clone)]
pub struct AuthenticatedClient {
    pub pid: u32,
    pub exe_path: String,
    pub sid: String,
    pub session_id: u32,
    pub is_system: bool,
}

unsafe extern "system" fn service_ctrl_handler(
    control: u32,
    event_type: u32,
    _event_data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            SVC_STOP.store(true, Ordering::SeqCst);
            set_status(SERVICE_STOP_PENDING, 0);
            0
        }
        SERVICE_CONTROL_POWEREVENT => {
            if event_type == PBT_APMRESUMESUSPEND || event_type == PBT_APMRESUMEAUTOMATIC {
                POWER_RESUMED.store(true, Ordering::SeqCst);
            }
            0
        }
        SERVICE_CONTROL_INTERROGATE => 0,
        _ => 120,
    }
}

fn set_status(state: u32, exit_code: u32) {
    let mut st: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    st.dwServiceType = SERVICE_WIN32_OWN_PROCESS;
    st.dwCurrentState = state;
    st.dwControlsAccepted = if state == SERVICE_RUNNING {
        SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_POWEREVENT
    } else {
        0
    };
    st.dwWin32ExitCode = exit_code;
    st.dwWaitHint = if state == SERVICE_START_PENDING || state == SERVICE_STOP_PENDING {
        5000
    } else {
        0
    };
    unsafe {
        if !SVC_STATUS_HANDLE.is_null() {
            SetServiceStatus(SVC_STATUS_HANDLE, &st);
        }
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    win::lock_system32_dll_search();
    let name = win::wide(win::SERVICE_NAME);
    SVC_STATUS_HANDLE = RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(service_ctrl_handler), null_mut());
    if SVC_STATUS_HANDLE.is_null() {
        return;
    }
    set_status(SERVICE_START_PENDING, 0);

    // Correctif C3 fail-closed : si le durcissement ACL du dossier ProgramData échoue, refus total de démarrer !
    let pd_dir = win::program_data_dir();
    if win::acl::harden_directory_acl(&pd_dir).is_err() || win::acl::verify_safe_privileged_dir(&pd_dir).is_err() {
        set_status(SERVICE_STOPPED, 5);
        return;
    }
    LAST_ACTIVITY.store(win::now_unix_utc(), Ordering::Relaxed);

    let boot_stop = Arc::new(AtomicBool::new(false));
    let st = ops::load_machine_state_strict().ok().flatten().unwrap_or_default();
    let cur_boot = win::read_boot_id();
    let has_persist = st.cpu_enabled || st.gpu_enabled;
    // Correctif N7 : un BootId "reg:unknown" déclenche aussi evaluate_boot (fail-closed) !
    let mut boot_thread = if has_persist && (cur_boot == "reg:unknown" || st.boot_id != cur_boot) {
        let sf = boot_stop.clone();
        Some(std::thread::spawn(move || {
            let _ = ops::run_watchdog_boot(&sf, true);
        }))
    } else {
        None
    };

    set_status(SERVICE_RUNNING, 0);

    let pipe_thread = std::thread::spawn(run_pipe_server);

    while !SVC_STOP.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(500));
        // Correctif I22 (veille / reprise Fast Startup) : journalise la reprise et ré-évalue si BootId a changé
        if POWER_RESUMED.swap(false, Ordering::SeqCst) {
            let st_now = ops::load_machine_state_strict().ok().flatten().unwrap_or_default();
            let now_boot = win::read_boot_id();
            win::append_log(
                &win::program_data_dir().join("watchdog-boot.log"),
                &format!("Événement reprise alimentation détecté (BootId={now_boot}, state.boot_id={}).", st_now.boot_id),
            );
            if (st_now.cpu_enabled || st_now.gpu_enabled)
                && (now_boot == "reg:unknown" || st_now.boot_id != now_boot)
                && boot_thread.as_ref().map(|t| t.is_finished()).unwrap_or(true)
            {
                let sf = boot_stop.clone();
                boot_thread = Some(std::thread::spawn(move || {
                    let _ = ops::run_watchdog_boot(&sf, true);
                }));
            }
        }
        let st_now = ops::load_machine_state_strict().ok().flatten().unwrap_or_default();
        if !st_now.cpu_enabled && !st_now.gpu_enabled {
            let idle = win::now_unix_utc().saturating_sub(LAST_ACTIVITY.load(Ordering::Relaxed));
            if idle > IDLE_STOP_SECS {
                SVC_STOP.store(true, Ordering::SeqCst);
                break;
            }
        }
    }

    boot_stop.store(true, Ordering::SeqCst);
    set_status(SERVICE_STOP_PENDING, 0);
    wake_pipe();
    let _ = pipe_thread.join();
    if let Some(t) = boot_thread {
        let _ = t.join();
    }
    set_status(SERVICE_STOPPED, 0);
}

fn wake_pipe() {
    use windows_sys::Win32::Foundation::GENERIC_READ;
    use windows_sys::Win32::Storage::FileSystem::FILE_WRITE_DATA;
    let p = win::wide(win::PIPE_NAME);
    let h = unsafe {
        CreateFileW(
            p.as_ptr(),
            GENERIC_READ | FILE_WRITE_DATA,
            0,
            null_mut(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    };
    if h != INVALID_HANDLE_VALUE {
        unsafe { CloseHandle(h) };
    }
}

pub fn run_windows_service() -> i32 {
    let mut name = win::wide(win::SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: null_mut(),
            lpServiceProc: None,
        },
    ];
    let ok = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
    if ok != 0 { 0 } else { 1 }
}

/// Annule une E/S asynchrone et attend sa **complétion effective** (`GetOverlappedResult(..., TRUE)`)
/// AVANT toute fermeture d'événement ou libération de pile (`OVERLAPPED` / tampon) — contrat Microsoft `CancelIoEx` (CRITIQUE N3).
unsafe fn cancel_and_wait_overlapped(h: HANDLE, ov: &mut OVERLAPPED) {
    let _ = CancelIoEx(h, ov);
    let mut transferred = 0u32;
    let _ = GetOverlappedResult(h, ov, &mut transferred, 1);
}

fn connect_overlapped(h: HANDLE) -> bool {
    let ev = unsafe { CreateEventW(null_mut(), 1, 0, null_mut()) };
    if ev.is_null() {
        return false;
    }
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    ov.hEvent = ev;
    let ok = unsafe { ConnectNamedPipe(h, &mut ov) };
    let connected = if ok != 0 {
        true
    } else {
        match unsafe { GetLastError() } {
            ERROR_PIPE_CONNECTED => true,
            ERROR_IO_PENDING => loop {
                if SVC_STOP.load(Ordering::Relaxed) {
                    unsafe { cancel_and_wait_overlapped(h, &mut ov) };
                    break false;
                }
                if unsafe { WaitForSingleObject(ev, 250) } == WAIT_OBJECT_0 {
                    let mut dummy = 0u32;
                    break unsafe { GetOverlappedResult(h, &ov, &mut dummy, 0) } != 0;
                }
            },
            _ => false,
        }
    };
    unsafe { CloseHandle(ev) };
    connected
}

/// Pré-contrôle O(1) du SID du processus client AVANT de consommer un des 8 emplacements concurrents (N3).
/// Empêche un autre compte local de saturer la boucle de travailleurs par connexions muettes répétées.
fn pre_check_client_owner_sid(h: HANDLE) -> bool {
    extern "system" {
        fn GetNamedPipeClientProcessId(pipe: HANDLE, client_pid: *mut u32) -> i32;
    }
    let mut pid = 0u32;
    if unsafe { GetNamedPipeClientProcessId(h, &mut pid) } == 0 || pid == 0 {
        return false;
    }
    let proc_h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if proc_h.is_null() {
        return false;
    }
    let mut tok: HANDLE = null_mut();
    let ok = unsafe { OpenProcessToken(proc_h, TOKEN_QUERY, &mut tok) };
    unsafe { CloseHandle(proc_h) };
    if ok == 0 || tok.is_null() {
        return false;
    }
    let sid = read_token_sid(tok);
    unsafe { CloseHandle(tok) };
    let Some(sid) = sid else {
        return false;
    };
    if sid.eq_ignore_ascii_case("S-1-5-18") {
        return true;
    }
    let st = ops::load_machine_state_strict().ok().flatten().unwrap_or_default();
    !st.owner_sid.is_empty() && sid.eq_ignore_ascii_case(&st.owner_sid)
}

fn run_pipe_server() {
    let sddl = win::wide(PIPE_SDDL);
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    let sd_ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        )
    };
    if sd_ok == 0 || sd.is_null() {
        return;
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };
    let pipe_name = win::wide(win::PIPE_NAME);
    let mut first_instance = true;

    while !SVC_STOP.load(Ordering::Relaxed) {
        let open_mode = if first_instance {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED
        };
        let h: HANDLE = unsafe {
            CreateNamedPipeW(
                pipe_name.as_ptr(),
                open_mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                65536,
                65536,
                0,
                &sa,
            )
        };
        if h == INVALID_HANDLE_VALUE {
            if first_instance {
                win::append_log(
                    &win::program_data_dir().join("watchdog-boot.log"),
                    "REFUS SÉCURITÉ : le canal \\\\.\\pipe\\PeriphHubTune existe déjà (FILE_FLAG_FIRST_PIPE_INSTANCE).",
                );
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        first_instance = false;

        let connected = connect_overlapped(h);
        if !connected || SVC_STOP.load(Ordering::Relaxed) {
            unsafe {
                DisconnectNamedPipe(h);
                CloseHandle(h);
            }
            continue;
        }

        // Pré-contrôle O(1) du SID avant de consommer une place travailleur (empêche le DoS multi-comptes, N3)
        if !pre_check_client_owner_sid(h) {
            unsafe {
                DisconnectNamedPipe(h);
                CloseHandle(h);
            }
            continue;
        }

        LAST_ACTIVITY.store(win::now_unix_utc(), Ordering::Relaxed);

        // Si saturé, ferme IMMÉDIATEMENT sans rien écrire ni bloquer la boucle d'acceptation !
        if ACTIVE_CLIENTS.fetch_add(1, Ordering::SeqCst) >= MAX_CONCURRENT_CLIENTS {
            ACTIVE_CLIENTS.fetch_sub(1, Ordering::SeqCst);
            unsafe {
                DisconnectNamedPipe(h);
                CloseHandle(h);
            }
            continue;
        }

        let owned = OwnedHandle(h as usize);
        std::thread::spawn(move || {
            handle_client(owned.as_raw());
            unsafe {
                DisconnectNamedPipe(owned.as_raw());
                CloseHandle(owned.as_raw());
            }
            ACTIVE_CLIENTS.fetch_sub(1, Ordering::SeqCst);
        });
    }

    unsafe { LocalFree(sd as _) };
}

/// Vérifie l'identité complète de l'appelant APRÈS la première lecture (contrat Microsoft `ImpersonateNamedPipeClient`).
fn verify_pipe_client(h: HANDLE) -> Result<AuthenticatedClient, String> {
    extern "system" {
        fn GetNamedPipeClientProcessId(pipe: HANDLE, client_pid: *mut u32) -> i32;
        fn QueryFullProcessImageNameW(
            hprocess: HANDLE,
            dwflags: u32,
            lpexename: *mut u16,
            lpdwsize: *mut u32,
        ) -> i32;
        fn WTSGetActiveConsoleSessionId() -> u32;
    }

    let mut pid = 0u32;
    if unsafe { GetNamedPipeClientProcessId(h, &mut pid) } == 0 || pid == 0 {
        return Err("impossible d'identifier le PID client du canal".into());
    }

    let proc_h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if proc_h.is_null() {
        return Err(format!("OpenProcess({pid}) refusé"));
    }
    let mut name_buf = vec![0u16; 1024];
    let mut size = name_buf.len() as u32;
    let q_ok = unsafe { QueryFullProcessImageNameW(proc_h, 0, name_buf.as_mut_ptr(), &mut size) };
    unsafe { CloseHandle(proc_h) };
    if q_ok == 0 || size == 0 {
        return Err("impossible de résoudre l'exécutable client".into());
    }
    let exe_path = String::from_utf16_lossy(&name_buf[..size as usize]);

    // Impersonation APRÈS lecture (contrat Microsoft respecté) avec RevertToSelf RAII
    if unsafe { ImpersonateNamedPipeClient(h) } == 0 {
        return Err("ImpersonateNamedPipeClient refusé (SECURITY_IDENTIFICATION requis)".into());
    }
    let _imp_guard = ImpersonationGuard;

    let mut tok: HANDLE = null_mut();
    if unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut tok) } == 0 || tok.is_null() {
        return Err("OpenThreadToken client échoué".into());
    }

    let sid = read_token_sid(tok);
    let session_id = read_token_session_id(tok);
    unsafe { CloseHandle(tok) };
    // Revenir immédiatement au contexte SYSTEM avant tout accès fichier/registre (SECURITY_IDENTIFICATION interdit l'ouverture de fichiers !)
    drop(_imp_guard);

    let sid = sid.ok_or_else(|| "SID client introuvable".to_string())?;
    let session_id = session_id.ok_or_else(|| "session client introuvable".to_string())?;
    let is_system = sid.eq_ignore_ascii_case("S-1-5-18");

    let st = ops::load_machine_state_strict()
        .ok()
        .flatten()
        .unwrap_or_default();

    if !is_system {
        let active_console = unsafe { WTSGetActiveConsoleSessionId() };
        if active_console == u32::MAX || session_id != active_console {
            return Err(format!(
                "session client ({session_id}) différente de la console active ({active_console})"
            ));
        }
        if st.owner_sid.is_empty() {
            return Err("aucun propriétaire (owner_sid) enregistré — réinstallez le service".into());
        }
        if !sid.eq_ignore_ascii_case(&st.owner_sid) {
            return Err("SID appelant non autorisé".into());
        }
    }

    let owner_profile = win::profile_path_for_sid(&st.owner_sid);
    if !is_trusted_client_exe(&exe_path, owner_profile.as_deref()) {
        return Err(format!("exécutable client non autorisé : {exe_path}"));
    }

    Ok(AuthenticatedClient {
        pid,
        exe_path,
        sid,
        session_id,
        is_system,
    })
}

fn read_token_sid(tok: HANDLE) -> Option<String> {
    let mut needed = 0u32;
    unsafe { GetTokenInformation(tok, TokenUser, null_mut(), 0, &mut needed) };
    if needed == 0 {
        return None;
    }
    let mut buf = vec![0u8; needed as usize];
    if unsafe { GetTokenInformation(tok, TokenUser, buf.as_mut_ptr() as *mut c_void, needed, &mut needed) } == 0 {
        return None;
    }
    let tu = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut p: *mut u16 = null_mut();
    if unsafe { ConvertSidToStringSidW(tu.User.Sid, &mut p) } == 0 || p.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while *p.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        LocalFree(p as *mut c_void);
        Some(s)
    }
}

fn read_token_session_id(tok: HANDLE) -> Option<u32> {
    let mut sess = 0u32;
    let mut ret = 0u32;
    if unsafe {
        GetTokenInformation(
            tok,
            TokenSessionId,
            &mut sess as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
            &mut ret,
        )
    } != 0
    {
        Some(sess)
    } else {
        None
    }
}

/// Vérifie que l'exécutable appelant est exactement `periphhub.exe` (ou `periphhubtune.exe`)
/// situé dans un dossier d'installation protégé `Program Files` (`perMachine`, C1 : aucun chemin profil utilisateur inscriptible).
pub fn is_trusted_client_exe(raw_path: &str, _owner_profile_dir: Option<&str>) -> bool {
    let clean = raw_path.trim().trim_start_matches(r"\\?\");
    if clean.contains("..") {
        return false;
    }
    let p = PathBuf::from(clean);
    let fname = p
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if fname != "periphhub.exe" && fname != "periphhubtune.exe" {
        return false;
    }
    let low = clean.to_ascii_lowercase();

    for var in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(pf) = std::env::var(var) {
            let pf_low = pf.trim_end_matches('\\').to_ascii_lowercase();
            if low == format!(r"{pf_low}\periphhub\periphhub.exe")
                || low == format!(r"{pf_low}\periphhub-tune\periphhubtune.exe")
            {
                return true;
            }
        }
    }
    #[cfg(debug_assertions)]
    {
        low.ends_with(r"\target\debug\periphhub.exe") || low.ends_with(r"\target\release\periphhub.exe")
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

/// Lecture asynchrone avec délai strict (3 s) et annulation `CancelIoEx` (I20 / N3).
fn read_request_with_timeout(h: HANDLE, timeout: Duration) -> Result<Vec<u8>, String> {
    let start = Instant::now();
    let mut req_bytes = Vec::new();
    let mut buf = [0u8; 4096];

    while start.elapsed() < timeout {
        if SVC_STOP.load(Ordering::Relaxed) {
            return Err("arrêt service".into());
        }
        let mut avail = 0u32;
        let peek_ok = unsafe { PeekNamedPipe(h, null_mut(), 0, null_mut(), &mut avail, null_mut()) };
        if peek_ok == 0 {
            return Err("client déconnecté".into());
        }
        if avail == 0 {
            if !req_bytes.is_empty() && req_bytes.ends_with(b"\n") {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        let to_read = (avail as usize).min(buf.len()) as u32;
        let ev = unsafe { CreateEventW(null_mut(), 1, 0, null_mut()) };
        if ev.is_null() {
            return Err("CreateEvent lecture".into());
        }
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = ev;
        let mut n = 0u32;
        let ok = unsafe { ReadFile(h, buf.as_mut_ptr(), to_read, &mut n, &mut ov) };
        if ok == 0 {
            if unsafe { GetLastError() } == ERROR_IO_PENDING {
                if unsafe { WaitForSingleObject(ev, 500) } == WAIT_OBJECT_0 {
                    let _ = unsafe { GetOverlappedResult(h, &ov, &mut n, 0) };
                } else {
                    unsafe { cancel_and_wait_overlapped(h, &mut ov) };
                    unsafe { CloseHandle(ev) };
                    return Err("timeout lecture".into());
                }
            } else {
                unsafe { CloseHandle(ev) };
                break;
            }
        }
        unsafe { CloseHandle(ev) };
        if n == 0 {
            break;
        }
        req_bytes.extend_from_slice(&buf[..n as usize]);
        if req_bytes.ends_with(b"\n") || req_bytes.len() > 60_000 {
            break;
        }
    }
    if req_bytes.is_empty() {
        return Err("timeout lecture requête client".into());
    }
    Ok(req_bytes)
}

/// Écriture asynchrone bornée dans le temps (2 s) avec `CancelIoEx` — jamais de `FlushFileBuffers` bloquant (N3).
fn write_response_with_timeout(h: HANDLE, bytes: &[u8], timeout_ms: u32) {
    let ev = unsafe { CreateEventW(null_mut(), 1, 0, null_mut()) };
    if ev.is_null() {
        return;
    }
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    ov.hEvent = ev;
    let mut written = 0u32;
    let ok = unsafe { WriteFile(h, bytes.as_ptr(), bytes.len() as u32, &mut written, &mut ov) };
    if ok == 0
        && unsafe { GetLastError() } == ERROR_IO_PENDING
        && unsafe { WaitForSingleObject(ev, timeout_ms) } != WAIT_OBJECT_0
    {
        unsafe { cancel_and_wait_overlapped(h, &mut ov) };
    }
    unsafe { CloseHandle(ev) };
}

/// Attend brièvement (500 ms max) que le client lise la réponse et ferme sa poignée (`ERROR_BROKEN_PIPE`),
/// afin que `DisconnectNamedPipe` ne coupe jamais des octets encore en transit sans jamais bloquer indéfiniment (GPT N3).
fn wait_client_drain_bounded(h: HANDLE, timeout_ms: u32) {
    let ev = unsafe { CreateEventW(null_mut(), 1, 0, null_mut()) };
    if ev.is_null() {
        return;
    }
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    ov.hEvent = ev;
    let mut dummy = [0u8; 1];
    let mut n = 0u32;
    let ok = unsafe { ReadFile(h, dummy.as_mut_ptr(), 1, &mut n, &mut ov) };
    if ok == 0
        && unsafe { GetLastError() } == ERROR_IO_PENDING
        && unsafe { WaitForSingleObject(ev, timeout_ms) } != WAIT_OBJECT_0
    {
        unsafe { cancel_and_wait_overlapped(h, &mut ov) };
    }
    unsafe { CloseHandle(ev) };
}

fn handle_client(h: HANDLE) {
    // 1. Lire d'abord les octets envoyés par le client (requis par le contrat Microsoft d'ImpersonateNamedPipeClient)
    let req_bytes = match read_request_with_timeout(h, Duration::from_millis(CLIENT_READ_TIMEOUT_MS)) {
        Ok(b) => b,
        Err(_) => return,
    };

    // 2. Authentifier le client : en cas d'échec, fermer SILENCIEUSEMENT sans rien écrire (N3 anti-DoS !)
    let client = match verify_pipe_client(h) {
        Ok(c) => c,
        Err(_) => return,
    };

    let resp = match serde_json::from_slice::<Value>(&req_bytes) {
        Ok(v) => dispatch_pipe_command(&v, &client),
        Err(e) => json!({ "ok": false, "error": format!("requête JSON invalide : {e}") }),
    };
    let line = serde_json::to_string(&resp).unwrap_or_else(|_| "{\"ok\":false}".into()) + "\n";
    write_response_with_timeout(h, line.as_bytes(), CLIENT_WRITE_TIMEOUT_MS);
    wait_client_drain_bounded(h, 500);
}

/// Dispatcher du canal nommé (clients authentifiés non élevés) :
/// interdit les mutations sensibles (`accept_disclaimer`, `apply_cpu`, `rearm`) qui exigent UAC (C1).
pub fn dispatch_pipe_command(cmd: &Value, client: &AuthenticatedClient) -> Value {
    let op = cmd.get("op").and_then(|v| v.as_str()).unwrap_or("");
    match op {
        "accept_disclaimer" | "apply_cpu" | "rearm" => json!({
            "ok": false,
            "error": format!("Opération '{op}' refusée sur le canal standard : élévation administrateur Windows (UAC) requise.")
        }),
        _ => dispatch_command_inner(cmd, &client.sid, false),
    }
}

/// Dispatcher complet réservé aux appels déjà élevés (PeriphHub admin ou sous-commandes CLI UAC).
pub fn dispatch_command_elevated(cmd: &Value, caller_sid: &str) -> Value {
    if !win::is_admin() {
        return json!({ "ok": false, "error": "Élévation administrateur requise." });
    }
    dispatch_command_inner(cmd, caller_sid, true)
}

fn dispatch_command_inner(cmd: &Value, caller_sid: &str, elevated: bool) -> Value {
    let op = cmd.get("op").and_then(|v| v.as_str()).unwrap_or("");
    match op {
        "ping" => json!({ "ok": true, "service": win::SERVICE_NAME, "boot_id": win::read_boot_id() }),

        "cpu_read" => json!({ "ok": true, "cpu": cpu::detect_cpu_snapshot() }),

        "state_read" => json!({ "ok": true, "state": ops::load_effective_state() }),

        "accept_disclaimer" if elevated => {
            let tier = cmd.get("tier").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
            let admin_ack = cmd.get("admin_ack").and_then(|v| v.as_bool()).unwrap_or(false);
            match ops::accept_disclaimer_locked(tier, admin_ack, caller_sid) {
                Ok(st) => json!({ "ok": true, "state": st }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "revoke_disclaimer" => match ops::revoke_disclaimer_locked() {
            Ok(st) => json!({ "ok": true, "state": st }),
            Err(e) => json!({ "ok": false, "error": e }),
        },

        "fix_usb_epm_off" => match ops::fix_usb_epm_off() {
            Ok(msg) => json!({ "ok": true, "message": msg }),
            Err(e) => json!({ "ok": false, "error": e }),
        },

        "save_gpu_amd_state" => {
            let target: GpuProfileTarget =
                match serde_json::from_value(cmd.get("target").cloned().unwrap_or_default()) {
                    Ok(t) => t,
                    Err(e) => return json!({ "ok": false, "error": format!("cible GPU invalide : {e}") }),
                };
            let profile_name = cmd
                .get("profile_name")
                .and_then(|v| v.as_str())
                .unwrap_or("Personnalisé")
                .to_string();
            let persist = cmd.get("persist").and_then(|v| v.as_bool()).unwrap_or(false);
            let pnp_id = cmd
                .get("pnp_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            match ops::save_gpu_amd_state_locked(target, profile_name, persist, pnp_id, caller_sid) {
                Ok(st) => json!({ "ok": true, "state": st }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "apply_gpu_nvidia" => {
            let target: GpuProfileTarget =
                match serde_json::from_value(cmd.get("target").cloned().unwrap_or_default()) {
                    Ok(t) => t,
                    Err(e) => return json!({ "ok": false, "error": format!("cible GPU NVIDIA invalide : {e}") }),
                };
            let profile_name = cmd
                .get("profile_name")
                .and_then(|v| v.as_str())
                .unwrap_or("Personnalisé")
                .to_string();
            let persist = cmd.get("persist").and_then(|v| v.as_bool()).unwrap_or(false);
            match ops::apply_gpu_nvidia_locked(target, profile_name, persist, caller_sid) {
                Ok((msg, st)) => json!({ "ok": true, "message": msg, "state": st }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "reset_gpu_nvidia" => {
            let pnp = cmd.get("pnp_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
            match ops::reset_gpu_nvidia_locked(pnp) {
                Ok(out) => json!({ "ok": out.ok, "outcome": out }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "qualify_gpu_soft" => match ops::run_soft_gpu_qualification() {
            Ok(res) => json!({ "ok": res.ok, "result": res }),
            Err(e) => json!({ "ok": false, "error": e }),
        },

        "apply_cpu" if elevated => {
            let target: CpuProfileTarget =
                match serde_json::from_value(cmd.get("target").cloned().unwrap_or_default()) {
                    Ok(t) => t,
                    Err(e) => return json!({ "ok": false, "error": format!("cible CPU invalide : {e}") }),
                };
            let persist = cmd.get("persist").and_then(|v| v.as_bool()).unwrap_or(false);
            match ops::configure_cpu_profile(target, persist) {
                Ok(msg) => json!({ "ok": true, "message": msg, "state": ops::load_effective_state() }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "rearm" if elevated => {
            let target = match cmd.get("target").and_then(|v| v.as_str()).unwrap_or("all") {
                "cpu" => RearmTarget::Cpu,
                "gpu" => RearmTarget::Gpu,
                _ => RearmTarget::All,
            };
            match ops::run_rearm(target) {
                Ok(st) => json!({ "ok": true, "state": st }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "rollback_machine" | "rollback_all" => {
            let rep = ops::run_rollback_machine();
            json!({ "ok": rep.ok, "report": rep, "state": ops::load_effective_state() })
        }

        other => json!({ "ok": false, "error": format!("opération inconnue ou non autorisée : {other}") }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_sddl_forbids_create_pipe_instance_for_au() {
        assert!(!PIPE_SDDL.contains("GRGW"));
        assert!(PIPE_SDDL.contains("0x0012019B;;;AU"));
        assert_eq!(0x0012_019Bu32 & 0x0004, 0);
    }

    #[test]
    fn pipe_blocks_sensitive_ops_even_for_authenticated_owner() {
        let client = AuthenticatedClient {
            pid: 1234,
            exe_path: r"C:\Program Files\PeriphHub\periphhub.exe".into(),
            sid: "S-1-5-21-1-2-3-1001".into(),
            session_id: 1,
            is_system: false,
        };
        for op in ["accept_disclaimer", "apply_cpu", "rearm"] {
            let res = dispatch_pipe_command(&json!({ "op": op }), &client);
            assert_eq!(res["ok"], false, "{op} doit être refusé sur le canal non élevé");
        }
    }

    #[test]
    fn trusted_exe_filter_enforces_exact_install_paths_c1() {
        assert!(is_trusted_client_exe(
            r"C:\Program Files\PeriphHub\periphhub.exe",
            Some(r"C:\Users\Alice")
        ));
        assert!(is_trusted_client_exe(
            r"C:\Program Files\PeriphHub-Tune\PeriphHubTune.exe",
            Some(r"C:\Users\Alice")
        ));
        // En mode perMachine (v2.3), aucun exécutable dans un dossier inscriptible du profil utilisateur n'est accepté !
        assert!(!is_trusted_client_exe(
            r"C:\Users\Alice\AppData\Local\Programs\PeriphHub\periphhub.exe",
            Some(r"C:\Users\Alice")
        ));
        assert!(!is_trusted_client_exe(
            r"C:\Temp\AppData\Local\Programs\PeriphHub\periphhub.exe",
            Some(r"C:\Users\Alice")
        ));
        assert!(!is_trusted_client_exe(
            r"C:\Users\Bob\AppData\Local\Programs\PeriphHub\periphhub.exe",
            Some(r"C:\Users\Alice")
        ));
        assert!(!is_trusted_client_exe(r"C:\Windows\System32\powershell.exe", Some(r"C:\Users\Alice")));
    }
}
