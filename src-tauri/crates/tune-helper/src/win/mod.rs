//! Couche Win32 native (zéro PowerShell, zéro WMI en runtime) :
//! - Protection DLL hijacking (`SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`, I4)
//! - Verrou interprocessus `StateLock` (I8)
//! - SID utilisateur courant (C1)
//! - Lecture versions / PnP GPU / CPU identity (I10, I11)

pub mod acl;
pub mod display;
pub mod eventlog;
pub mod smbios;
pub mod tasks;
pub mod usb_net;

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::time::{SystemTime, UNIX_EPOCH};
use tune_core::watchdog::SystemVersions;
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenLinkedToken, TokenUser, TOKEN_LINKED_TOKEN, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, OpenProcessToken, ReleaseMutex, WaitForSingleObject,
};
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

pub const PROGRAM_DATA_DIR: &str = r"C:\ProgramData\PeriphHub\Tune";
pub const SERVICE_NAME: &str = "PeriphHubTuneSvc";
pub const PIPE_NAME: &str = r"\\.\pipe\PeriphHubTune";
pub const LOGON_TASK_NAME: &str = "PeriphHub-Tune-Logon";
pub const BOOT_TASK_NAME: &str = "PeriphHub-Tune-Boot";

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn now_unix_utc() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn is_admin() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

/// Verrouille la recherche DLL du processus à System32 uniquement (correctif I4 anti-détournement DLL en SYSTEM).
pub fn lock_system32_dll_search() {
    extern "system" {
        fn SetDefaultDllDirectories(directory_flags: u32) -> i32;
    }
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
}

/// Charge une DLL système exclusivement depuis System32 (`LOAD_LIBRARY_SEARCH_SYSTEM32`, correctif I4).
pub fn load_system32_dll(filename: &str) -> Result<libloading::Library, String> {
    if filename.contains('\\') || filename.contains('/') || filename.contains("..") {
        return Err(format!("nom de DLL système invalide : {filename}"));
    }
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
    unsafe {
        libloading::os::windows::Library::load_with_flags(filename, LOAD_LIBRARY_SEARCH_SYSTEM32)
            .map(libloading::Library::from)
            .map_err(|e| format!("{filename} indisponible dans System32 : {e}"))
    }
}

/// Verrou interprocessus sérialisant toute lecture-modification-écriture de `state.json` (correctif I8).
/// En contexte privilégié (admin/SYSTEM), utilise un verrou fichier exclusif `LockFileEx` sur
/// `C:\ProgramData\PeriphHub\Tune\.state.lock` (dossier durci `SY/BA` uniquement : impossible à squatter
/// par un compte standard, contrairement à un mutex `Global\`).
pub enum StateLock {
    FileLock(std::fs::File),
    LocalMutex(HANDLE),
}

impl StateLock {
    pub fn acquire(timeout_ms: u32) -> Result<Self, String> {
        if is_admin() {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::{
                LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
            };
            use windows_sys::Win32::System::IO::OVERLAPPED;

            let dir = program_data_dir();
            acl::harden_directory_acl(&dir)?;
            acl::verify_safe_privileged_dir(&dir)?;
            let lock_path = dir.join(".state.lock");
            let file = acl::open_hardened_lock_file(&lock_path)?;
            let raw = file.as_raw_handle() as HANDLE;
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms as u64);
            loop {
                let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
                let ok = unsafe {
                    LockFileEx(
                        raw,
                        LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                        0,
                        1,
                        0,
                        &mut ov,
                    )
                };
                if ok != 0 {
                    return Ok(Self::FileLock(file));
                }
                if std::time::Instant::now() >= deadline {
                    return Err("verrou d'état machine PeriphHub occupé (timeout)".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        } else {
            let name = wide(r"Local\PeriphHub_TuneState_Lock");
            let h = unsafe { CreateMutexW(null_mut(), 0, name.as_ptr()) };
            if h.is_null() {
                return Err(format!("mutex TuneState : {}", std::io::Error::last_os_error()));
            }
            let r = unsafe { WaitForSingleObject(h, timeout_ms) };
            if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
                Ok(Self::LocalMutex(h))
            } else {
                unsafe { CloseHandle(h) };
                Err("verrou d'état PeriphHub occupé (timeout)".into())
            }
        }
    }
}

impl Drop for StateLock {
    fn drop(&mut self) {
        match self {
            Self::FileLock(f) => {
                use std::os::windows::io::AsRawHandle;
                use windows_sys::Win32::Storage::FileSystem::UnlockFileEx;
                use windows_sys::Win32::System::IO::OVERLAPPED;
                let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
                unsafe {
                    let _ = UnlockFileEx(f.as_raw_handle() as HANDLE, 0, 1, 0, &mut ov);
                }
            }
            Self::LocalMutex(h) => unsafe {
                ReleaseMutex(*h);
                CloseHandle(*h);
            },
        }
    }
}

/// Verrou local de session utilisateur sérialisant les écritures et remises usine ADLX GPU (GPT I8/N4).
pub struct GpuSessionLock(HANDLE);

impl GpuSessionLock {
    pub fn acquire(timeout_ms: u32) -> Result<Self, String> {
        let name = wide(r"Local\PeriphHub_GpuSession_Lock");
        let h = unsafe { CreateMutexW(null_mut(), 0, name.as_ptr()) };
        if h.is_null() {
            return Err(format!("mutex GpuSession : {}", std::io::Error::last_os_error()));
        }
        let r = unsafe { WaitForSingleObject(h, timeout_ms) };
        if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
            Ok(Self(h))
        } else {
            unsafe { CloseHandle(h) };
            Err("verrou session GPU occupé (timeout)".into())
        }
    }
}

impl Drop for GpuSessionLock {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

fn sid_from_token_handle(tok: HANDLE) -> Option<String> {
    let mut needed = 0u32;
    unsafe { GetTokenInformation(tok, TokenUser, null_mut(), 0, &mut needed) };
    if needed == 0 {
        return None;
    }
    let mut buf = vec![0u8; needed as usize];
    let ok = unsafe { GetTokenInformation(tok, TokenUser, buf.as_mut_ptr() as *mut c_void, needed, &mut needed) };
    if ok == 0 {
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

/// SID texte (`S-1-5-21-...`) de l'utilisateur du processus courant (dérivé exclusivement du jeton Windows).
/// En cas d'élévation UAC split-token, privilégie le SID du jeton lié (`TokenLinkedToken`).
pub fn current_user_sid() -> Option<String> {
    let mut tok: HANDLE = null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) } == 0 || tok.is_null() {
        return None;
    }
    let mut linked: TOKEN_LINKED_TOKEN = unsafe { std::mem::zeroed() };
    let mut ret = 0u32;
    let linked_sid = if unsafe {
        GetTokenInformation(
            tok,
            TokenLinkedToken,
            &mut linked as *mut _ as *mut c_void,
            std::mem::size_of::<TOKEN_LINKED_TOKEN>() as u32,
            &mut ret,
        )
    } != 0
        && !linked.LinkedToken.is_null()
    {
        let s = sid_from_token_handle(linked.LinkedToken);
        unsafe { CloseHandle(linked.LinkedToken) };
        s
    } else {
        None
    };
    let direct_sid = sid_from_token_handle(tok);
    unsafe { CloseHandle(tok) };
    linked_sid
        .filter(|s| s.starts_with("S-1-5-21-"))
        .or(direct_sid)
}

/// Chemin de profil Windows officiel (`ProfileImagePath`) associé à un SID dans `HKLM\...\ProfileList`.
pub fn profile_path_for_sid(sid: &str) -> Option<String> {
    if !sid.starts_with("S-1-5-21-") {
        return None;
    }
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(
            format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{sid}"),
            KEY_READ,
        )
        .and_then(|k| k.get_value::<String, _>("ProfileImagePath"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn service_install_dir() -> Option<PathBuf> {
    let base = std::env::var("ProgramW6432")
        .or_else(|_| std::env::var("ProgramFiles"))
        .ok()?;
    Some(PathBuf::from(base).join("PeriphHub-Tune"))
}

pub fn program_data_dir() -> PathBuf {
    PathBuf::from(PROGRAM_DATA_DIR)
}

pub fn user_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|b| PathBuf::from(b).join("PeriphHub").join("tune"))
        .unwrap_or_else(|| PathBuf::from(PROGRAM_DATA_DIR))
}

pub fn state_path() -> PathBuf {
    program_data_dir().join("state.json")
}

pub fn user_state_path() -> PathBuf {
    user_data_dir().join("state.json")
}

pub fn machine_backup_path() -> PathBuf {
    program_data_dir().join("backup-machine.json")
}

pub fn user_backup_path() -> PathBuf {
    user_data_dir().join("backup-user.json")
}

/// Identifiant de démarrage monotone insensible au NTP (`PrefetchParameters\BootId`).
pub fn read_boot_id() -> String {
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(k) = hk.open_subkey_with_flags(
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters",
        KEY_READ,
    ) {
        if let Ok(bid) = k.get_value::<u32, _>("BootId") {
            return format!("reg:{bid}");
        }
    }
    "reg:unknown".into()
}

pub fn read_bios_version() -> String {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"HARDWARE\DESCRIPTION\System\BIOS", KEY_READ)
        .and_then(|k| k.get_value::<String, _>("BIOSVersion"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn read_board_name() -> String {
    let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"HARDWARE\DESCRIPTION\System\BIOS", KEY_READ)
    else {
        return String::new();
    };
    let m: String = k.get_value("BaseBoardManufacturer").unwrap_or_default();
    let p: String = k.get_value("BaseBoardProduct").unwrap_or_default();
    format!("{} {}", m.trim(), p.trim()).trim().to_string()
}

pub fn read_cpu_name() -> String {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", KEY_READ)
        .and_then(|k| k.get_value::<String, _>("ProcessorNameString"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn read_cpu_identity() -> String {
    let name = read_cpu_name();
    let cores = crate::cpu::amd_smu::physical_cores().unwrap_or(0);
    format!("{name}|{cores}")
}

/// Extrait la clé matérielle PCI canonique `pci\ven_xxxx&dev_xxxx` (+ `subsys_xxxxxxxx` si présent).
pub fn pci_hw_key(pnp: &str) -> Option<(String, Option<String>)> {
    let low = pnp.to_ascii_lowercase();
    let v_pos = low.find("ven_")?;
    let ven = low.get(v_pos..v_pos + 8)?;
    let d_pos = low.find("dev_")?;
    let dev = low.get(d_pos..d_pos + 8)?;
    let subsys = low
        .find("subsys_")
        .and_then(|s| low.get(s..s + 15))
        .map(|s| s.to_string());
    Some((format!("{ven}&{dev}"), subsys))
}

/// Vérifie la correspondance matérielle exacte entre deux PnP IDs (I10).
pub fn pnp_matches_exact(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    match (pci_hw_key(a), pci_hw_key(b)) {
        (Some((vd_a, sub_a)), Some((vd_b, sub_b))) => {
            if vd_a != vd_b {
                return false;
            }
            match (sub_a, sub_b) {
                (Some(sa), Some(sb)) => sa == sb,
                _ => true,
            }
        }
        _ => false,
    }
}

/// Lit la version du pilote et le PnP réellement observé pour un GPU précis (I10/I11).
/// Si `want_pnp` est non vide : exige une correspondance PCI exacte et NE fait JAMAIS de repli sur un autre GPU !
pub fn read_gpu_driver_for_pnp(want_pnp: &str) -> (String, String) {
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(class) = hk.open_subkey_with_flags(
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}",
        KEY_READ,
    ) else {
        return (String::new(), String::new());
    };
    let mut first_discrete: Option<(String, String)> = None;
    let mut fallback: Option<(String, String)> = None;

    for sub in class.enum_keys().flatten().filter(|k| k.len() == 4 && k.chars().all(|c| c.is_ascii_digit())) {
        let Ok(k) = class.open_subkey_with_flags(&sub, KEY_READ) else { continue };
        let desc: String = k.get_value("DriverDesc").unwrap_or_default();
        let ver: String = k.get_value("DriverVersion").unwrap_or_default();
        let matching: String = k.get_value("MatchingDeviceId").unwrap_or_default();
        if desc.is_empty() || desc.contains("Basic Display") || desc.contains("Remote Display") {
            continue;
        }
        if !want_pnp.is_empty() {
            if pnp_matches_exact(want_pnp, &matching) {
                return (ver, matching);
            }
            continue;
        }
        let low = desc.to_ascii_lowercase();
        let is_igpu = low == "amd radeon(tm) graphics"
            || low == "amd radeon graphics"
            || low == "intel(r) arc(tm) graphics"
            || low.contains("uhd graphics")
            || low.contains("iris(r) xe");
        if !is_igpu && first_discrete.is_none() {
            first_discrete = Some((ver.clone(), matching.clone()));
        }
        if fallback.is_none() {
            fallback = Some((ver, matching));
        }
    }
    if !want_pnp.is_empty() {
        // Aucun adaptateur correspondant trouvé -> ne JAMAIS retourner un autre GPU ni l'attendu !
        return (String::new(), String::new());
    }
    first_discrete.or(fallback).unwrap_or_default()
}

pub fn read_system_versions(target_gpu_pnp: &str) -> SystemVersions {
    let (gpu_drv, observed_pnp) = read_gpu_driver_for_pnp(target_gpu_pnp);
    SystemVersions {
        boot_id: read_boot_id(),
        bios_version: read_bios_version(),
        pawnio_version: usb_net::read_pawnio_version().unwrap_or_default(),
        cpu_identity: read_cpu_identity(),
        gpu_driver_version: gpu_drv,
        // Correctif I10 : toujours le PnP RÉELLEMENT observé (jamais recopie de target_gpu_pnp !)
        gpu_pnp_id: observed_pnp,
    }
}

pub fn append_log(path: &Path, line: &str) {
    if let Some(dir) = path.parent() {
        if dir.starts_with(PROGRAM_DATA_DIR) && acl::verify_safe_privileged_dir(dir).is_err() {
            return;
        }
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let ts = tune_core::time::format_utc(now_unix_utc());
        let _ = writeln!(f, "{ts}  {line}");
    }
}
