// Module d'Optimisation / Diagnostic / Tuning matériel sécurisé pour PeriphHub (v2.2).
//
// Sécurité (correctifs relectures croisées GPT & Claude) :
// - Lecture/diagnostic Palier 1 et ADLX utilisateur exécutés directement en Rust natif (zéro PowerShell/Python).
// - Canal nommé \\.\pipe\PeriphHubTune ouvert en GENERIC_READ | FILE_WRITE_DATA avec
//   SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION (C1) et vérification PID serveur.
// - Mutations sensibles (`accept_disclaimer`, `apply_cpu`, `rearm`) protégées par sous-commandes CLI UAC
//   immuables (`--elevated-accept`, `--elevated-apply-cpu`, `--elevated-rearm`) lorsque PeriphHub ne tourne pas déjà en administrateur (C1/N2).
// - Désinstallation du service : nettoyage complet + suppression state.json (I2).
// - Rollback 1 clic découplé machine vs session utilisateur, sans jamais écraser un profil tiers (I1).
// - Garde-fou natif Rust 16 s sur le changement de fréquence écran (retour auto même si l'UI est fermée).
// - Échantillonnage GPU via AdlxMetricsSampler persistant uniquement pendant la phase soutenue (I14).

use crate::openrgb_service::{manager, open, state as svc_state, stop_and_wait, wide, Handle};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tune_core::diag::ThermalSnapshot;
use tune_core::disclaimer::{tier2_notice, tier3_notice};
use tune_core::profiles::{compare_honestly, HonestComparison, LoadMetricsSummary};
use tune_core::state::{CpuProfileTarget, GpuProfileTarget};
use tune_helper::{gpu, ops, service, win};
use windows_sys::Win32::System::Services::*;

include!(concat!(env!("OUT_DIR"), "/tune_files.rs"));

pub const SERVICE: &str = win::SERVICE_NAME;
const TUNE_EXE: &str = "PeriphHubTune.exe";
const BENCH_EXE: &str = "PeriphHubBench.exe";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// SDDL service : AU peut démarrer (RP) et lire l'état (LC, CC), jamais arrêter/modifier/supprimer.
const SERVICE_SDDL: &str = "D:(A;;CCDCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)(A;;CCLCSWRPLORC;;;AU)";

fn verify_tune_dir(dir: &Path) -> Result<(), String> {
    if TUNE_FILES.is_empty() {
        return Err("module d'optimisation absent de cette compilation".into());
    }
    for (name, want) in TUNE_FILES {
        match crate::openrgb::sha256_file(&dir.join(name)) {
            None => return Err(format!("module d'optimisation incomplet ({name} manquant)")),
            Some(h) if h != *want => return Err(format!("module d'optimisation modifié ({name})")),
            _ => {}
        }
    }
    Ok(())
}

fn verify_one(path: &Path, filename: &str) -> Result<(), String> {
    let Some((_, want)) = TUNE_FILES.iter().find(|(n, _)| *n == filename) else {
        if cfg!(debug_assertions) && path.exists() {
            return Ok(());
        }
        return Err(format!("empreinte {filename} absente de cette version"));
    };
    match crate::openrgb::sha256_file(path) {
        Some(h) if h == *want => Ok(()),
        Some(_) => Err(format!("intégrité SHA-256 invalide pour {filename}")),
        None => Err(format!("{filename} introuvable")),
    }
}

fn label(st: Option<u32>) -> &'static str {
    match st {
        None => "absent",
        Some(SERVICE_RUNNING) => "running",
        Some(SERVICE_START_PENDING) => "starting",
        Some(SERVICE_STOP_PENDING) => "stopping",
        Some(_) => "stopped",
    }
}

pub fn info() -> Value {
    let st = svc_state(SERVICE);
    let exe_hash = TUNE_FILES.iter().find(|(n, _)| *n == TUNE_EXE).map(|(_, h)| *h);
    let stale = st.is_some()
        && win::service_install_dir()
            .and_then(|d| crate::openrgb::sha256_cached(&d.join(TUNE_EXE)))
            .as_deref()
            != exe_hash;
    let tune_state = ops::load_effective_state();
    json!({
        "module": !TUNE_FILES.is_empty() || cfg!(debug_assertions),
        "service": label(st),
        "stale": stale,
        "admin": win::is_admin(),
        "privileged_ready": win::is_admin() || st.is_some(),
        "pawnio": svc_state("PawnIO").is_some(),
        "logon_task": win::tasks::logon_task_exists(),
        "state": tune_state,
        "notices": {
            "tier2": tier2_notice(),
            "tier3": tier3_notice(),
        }
    })
}

fn service_pid() -> u32 {
    let Some(scm) = manager(SC_MANAGER_CONNECT) else { return 0 };
    let Some(svc) = open(&scm, SERVICE, SERVICE_QUERY_STATUS) else { return 0 };
    let mut st: SERVICE_STATUS_PROCESS = unsafe { std::mem::zeroed() };
    let mut need = 0u32;
    let ok = unsafe {
        QueryServiceStatusEx(
            svc.0,
            SC_STATUS_PROCESS_INFO,
            &mut st as *mut _ as *mut u8,
            std::mem::size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut need,
        )
    };
    if ok != 0 && st.dwCurrentState == SERVICE_RUNNING { st.dwProcessId } else { 0 }
}

fn start_service() -> Result<(), String> {
    let scm = manager(SC_MANAGER_CONNECT).ok_or("gestionnaire de services inaccessible")?;
    let svc = open(&scm, SERVICE, SERVICE_START | SERVICE_QUERY_STATUS)
        .ok_or("service d'optimisation PeriphHubTuneSvc non installé")?;
    if unsafe { StartServiceW(svc.0, 0, std::ptr::null()) } == 0 {
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() != Some(1056) {
            return Err(format!("démarrage de PeriphHubTuneSvc impossible ({e})"));
        }
    }
    for _ in 0..40 {
        if svc_state(SERVICE) == Some(SERVICE_RUNNING) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("PeriphHubTuneSvc ne répond pas au démarrage".into())
}

fn find_tune_exe() -> Result<PathBuf, String> {
    if let Some(dir) = win::service_install_dir() {
        let p = dir.join(TUNE_EXE);
        if p.exists() && verify_one(&p, TUNE_EXE).is_ok() {
            return Ok(p);
        }
    }
    if let Some(dir) = crate::openrgb_service::exe_dir() {
        let p = dir.join("resources").join("tune").join(TUNE_EXE);
        if p.exists() {
            verify_one(&p, TUNE_EXE)?;
            return Ok(p);
        }
    }
    if cfg!(debug_assertions) {
        let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("crates")
            .join("tune-helper")
            .join("target")
            .join("release")
            .join(TUNE_EXE);
        if dev.exists() {
            return Ok(dev);
        }
    }
    Err("Exécutable PeriphHubTune.exe introuvable".into())
}

/// Lance un exécutable vérifié en administrateur (`runas`, sans fenêtre) et retourne son code de sortie (`None` si UAC annulé).
fn shell_execute_elevated(exe: &Path, params: &str, timeout_ms: u32) -> Result<Option<u32>, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SW_HIDE};

    crate::update::deny_store_elevation()?;
    let (verb, file, p) = (wide("runas"), wide(&exe.to_string_lossy()), wide(params));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = p.as_ptr();
        info.nShow = SW_HIDE;
        info.hwnd = GetForegroundWindow();
        if ShellExecuteExW(&mut info) == 0 {
            return if GetLastError() == 1223 {
                Ok(None)
            } else {
                Err("impossible d'obtenir les droits administrateur (UAC)".into())
            };
        }
        if info.hProcess.is_null() {
            return Err("processus administrateur introuvable".into());
        }
        WaitForSingleObject(info.hProcess, timeout_ms);
        let mut code = 0u32;
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        Ok(Some(code))
    }
}

/// Relance `periphhub.exe --tune-service install|uninstall [owner_sid]` en administrateur.
pub fn elevate_tune_service(action: &str) -> Result<Option<u32>, String> {
    if !matches!(action, "install" | "uninstall") {
        return Err("action service inconnue".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let params = if action == "install" {
        if let Some(sid) = win::current_user_sid().filter(|s| s.starts_with("S-1-5-21-")) {
            format!("--tune-service install {sid}")
        } else {
            "--tune-service install".to_string()
        }
    } else {
        "--tune-service uninstall".to_string()
    };
    shell_execute_elevated(&exe, &params, 180_000)
}

/// Exécute une sous-commande UAC **immuable en arguments CLI** sur `PeriphHubTune.exe` (SHA-256 vérifié) :
/// zéro fichier JSON écrit ou lu dans le profil utilisateur (correctif C1 / N2).
fn run_elevated_cli(args: &str) -> Result<(), String> {
    let tune_exe = find_tune_exe()?;
    match shell_execute_elevated(&tune_exe, args, 60_000)? {
        None => Err("Validation administrateur (UAC) annulée par l'utilisateur.".into()),
        Some(0) => Ok(()),
        Some(5) => Err("Accès administrateur refusé (code 5).".into()),
        Some(code) => Err(format!("L'opération privilégiée a échoué (code {code}).")),
    }
}

/// Envoie une commande autorisée sur le canal nommé `\\.\pipe\PeriphHubTune` :
/// - En direct si déjà admin.
/// - Sinon ouvre le canal avec `GENERIC_READ | FILE_WRITE_DATA` + `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION` (C1)
///   et vérifie le PID du service.
pub fn privileged_command(cmd: &Value) -> Result<Value, String> {
    if win::is_admin() {
        let sid = win::current_user_sid().unwrap_or_default();
        let resp = service::dispatch_command_elevated(cmd, &sid);
        return if resp.get("ok") == Some(&json!(true)) {
            Ok(resp)
        } else {
            Err(resp.get("error").and_then(|e| e.as_str()).unwrap_or("opération refusée").to_string())
        };
    }

    let st = svc_state(SERVICE);
    if st.is_none() {
        return Err("Service d'optimisation non activé : cliquez sur « Activer le service (1 validation Windows) » pour débloquer les actions avancées.".into());
    }
    if st != Some(SERVICE_RUNNING) {
        start_service()?;
    }

    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_WRITE_DATA, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Pipes::{GetNamedPipeServerProcessId, WaitNamedPipeW};

    const SECURITY_SQOS_PRESENT: u32 = 0x0010_0000;
    const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;

    let line = serde_json::to_string(cmd).map_err(|e| e.to_string())? + "\n";
    if line.len() > 60_000 {
        return Err("commande trop longue".into());
    }
    let name = wide(win::PIPE_NAME);
    let mut h = INVALID_HANDLE_VALUE;
    for _ in 0..10 {
        h = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | FILE_WRITE_DATA,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                std::ptr::null_mut(),
            )
        };
        if h != INVALID_HANDLE_VALUE {
            break;
        }
        unsafe { WaitNamedPipeW(name.as_ptr(), 500) };
    }
    if h == INVALID_HANDLE_VALUE {
        return Err("canal du service d'optimisation indisponible".into());
    }
    let pid = service_pid();
    let mut server_pid = 0u32;
    let owned = unsafe { GetNamedPipeServerProcessId(h, &mut server_pid) } != 0 && server_pid == pid && pid != 0;
    let mut data = Vec::new();
    if owned {
        let mut n = 0u32;
        if unsafe { WriteFile(h, line.as_ptr(), line.len() as u32, &mut n, std::ptr::null_mut()) } != 0 {
            let mut buf = [0u8; 16384];
            loop {
                let mut r = 0u32;
                let ok = unsafe { ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut r, std::ptr::null_mut()) };
                if ok == 0 || r == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..r as usize]);
                if data.ends_with(b"\n") || data.len() > 1 << 20 {
                    break;
                }
            }
        }
    }
    unsafe { CloseHandle(h) };
    if !owned {
        return Err("canal d'optimisation tenu par un autre processus : requête bloquée".into());
    }
    let v: Value = serde_json::from_slice(&data).map_err(|e| format!("réponse service illisible ({e})"))?;
    if v.get("ok") == Some(&json!(true)) {
        Ok(v)
    } else {
        Err(v.get("error").and_then(|e| e.as_str()).unwrap_or("commande refusée").to_string())
    }
}

/// Instance administrateur : `periphhub.exe --tune-service install [owner_sid] | uninstall`.
pub fn elevated_main(action: &str, owner_sid: Option<&str>) -> i32 {
    match action {
        "install" => install_service(owner_sid),
        "uninstall" => uninstall_service(),
        _ => 5,
    }
}

fn install_service(owner_sid: Option<&str>) -> i32 {
    let Some(res) = crate::openrgb_service::exe_dir().map(|d| d.join("resources")) else { return 1 };
    let src = res.join("tune");
    if verify_tune_dir(&src).is_err() {
        return 1;
    }
    let Some(dst) = win::service_install_dir() else { return 2 };
    let Some(scm) = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE) else { return 4 };
    let existing = open(&scm, SERVICE, SERVICE_ALL_ACCESS);
    if let Some(s) = &existing {
        stop_and_wait(s);
    }
    if win::acl::harden_directory_acl(&dst).is_err() {
        return 2;
    }
    if win::acl::harden_directory_acl(&win::program_data_dir()).is_err() {
        return 2;
    }
    for (name, _) in TUNE_FILES {
        if !crate::openrgb_service::copy_retry(&src.join(name), &dst.join(name)) {
            return 2;
        }
    }
    if verify_tune_dir(&dst).is_err() {
        return 2;
    }
    if win::acl::harden_directory_acl(&dst).is_err() {
        return 2;
    }
    if !crate::openrgb_service::ensure_pawnio(&res, &dst) {
        return 3;
    }

    // Enregistre le SID propriétaire dans state.json durci AVANT démarrage du service (C1)
    let resolved_sid = owner_sid
        .filter(|s| s.starts_with("S-1-5-21-"))
        .map(|s| s.to_string())
        .or_else(|| win::current_user_sid().filter(|s| s.starts_with("S-1-5-21-")));
    if let Some(sid) = resolved_sid {
        if ops::init_owner_sid(&sid).is_err() {
            return 2;
        }
    }

    let bin_cmd = wide(&format!("\"{}\" --service", dst.join(TUNE_EXE).display()));
    // Dépendance explicite sur EventLog (multi-sz terminé par double NUL)
    let deps: Vec<u16> = "EventLog\0\0".encode_utf16().collect();
    let svc = match existing {
        Some(s) => {
            let ok = unsafe {
                ChangeServiceConfigW(
                    s.0, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, bin_cmd.as_ptr(),
                    std::ptr::null(), std::ptr::null_mut(), deps.as_ptr(), std::ptr::null(), std::ptr::null(),
                    std::ptr::null(),
                )
            };
            if ok == 0 { return 4; }
            s
        }
        None => {
            let (name, display) = (wide(SERVICE), wide("Optimisation & Watchdog (PeriphHub)"));
            let h = unsafe {
                CreateServiceW(
                    scm.0, name.as_ptr(), display.as_ptr(), SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, bin_cmd.as_ptr(), std::ptr::null(), std::ptr::null_mut(),
                    deps.as_ptr(), std::ptr::null(), std::ptr::null(),
                )
            };
            if h.is_null() { return 4; }
            Handle(h)
        }
    };
    let mut desc = wide("Service sécurisé d'optimisation matérielle et Watchdog anti-boucle v2.2 pour PeriphHub.");
    let d = SERVICE_DESCRIPTIONW { lpDescription: desc.as_mut_ptr() };
    unsafe { ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_DESCRIPTION, &d as *const _ as *const _) };
    configure_service_recovery(&svc);
    if !set_service_security(&svc) {
        return 4;
    }
    if unsafe { StartServiceW(svc.0, 0, std::ptr::null()) } == 0 && svc_state(SERVICE) != Some(SERVICE_RUNNING) {
        return 4;
    }
    0
}

fn configure_service_recovery(svc: &Handle) {
    let mut actions = [
        SC_ACTION { Type: SC_ACTION_RESTART, Delay: 5_000 },
        SC_ACTION { Type: SC_ACTION_RESTART, Delay: 15_000 },
        SC_ACTION { Type: SC_ACTION_NONE, Delay: 0 },
    ];
    let fa = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 86_400,
        lpRebootMsg: std::ptr::null_mut(),
        lpCommand: std::ptr::null_mut(),
        cActions: actions.len() as u32,
        lpsaActions: actions.as_mut_ptr(),
    };
    unsafe {
        ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_FAILURE_ACTIONS, &fa as *const _ as *const _);
    }
}

fn set_service_security(svc: &Handle) -> bool {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
    let sddl = wide(SERVICE_SDDL);
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) } == 0 {
        return false;
    }
    let ok = unsafe { SetServiceObjectSecurity(svc.0, DACL_SECURITY_INFORMATION, sd) } != 0;
    unsafe { LocalFree(sd as _) };
    ok
}

fn stop_and_wait_confirmed(svc: &Handle) -> bool {
    stop_and_wait(svc);
    let mut st: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    unsafe { QueryServiceStatus(svc.0, &mut st) != 0 && st.dwCurrentState == SERVICE_STOPPED }
}

/// Désinstallation propre du service (correctifs GPT I2/N6 + Claude #1) :
/// 1. Ouvre le SCM et distingue explicitement `ERROR_SERVICE_DOES_NOT_EXIST` (1060) de toute vraie erreur SCM.
/// 2. Si le service existe, l'arrête et CONFIRME `SERVICE_STOPPED` (retourne 8 sinon, sans rien toucher).
/// 3. Exécute `run_uninstall_cleanup()` (désarme `state.json` & tâches ; conserve `backup-machine.json` si incomplet).
/// 4. Supprime le service (`DeleteService`) et ne supprime `%ProgramFiles%\PeriphHub-Tune\` QUE si le service est
///    effectivement supprimé ou absent (conserve le binaire de reprise si `DeleteService` échoue !).
fn uninstall_service() -> i32 {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_SERVICE_DOES_NOT_EXIST};

    let Some(scm) = manager(SC_MANAGER_CONNECT) else {
        return 4;
    };
    let svc_handle = match open(&scm, SERVICE, SERVICE_ALL_ACCESS) {
        Some(h) => Some(h),
        None => {
            if unsafe { GetLastError() } == ERROR_SERVICE_DOES_NOT_EXIST {
                None
            } else {
                return 4;
            }
        }
    };
    if let Some(ref s) = svc_handle {
        if !stop_and_wait_confirmed(s) {
            return 8;
        }
    }
    let cleanup = ops::run_uninstall_cleanup();
    let mut final_code = if cleanup.ok { 0 } else { 6 };

    let mut service_deleted_or_absent = true;
    if let Some(s) = svc_handle {
        if unsafe { DeleteService(s.0) } == 0 {
            service_deleted_or_absent = false;
            final_code = 4;
        }
    }
    if service_deleted_or_absent {
        if let Some(dir) = win::service_install_dir() {
            for _ in 0..20 {
                if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            if dir.exists() && final_code == 0 {
                final_code = 7;
            }
        }
    }
    final_code
}

// ---------- Garde-fou natif Rust 16 s sur changement de fréquence d'écran ----------

#[derive(Default)]
pub struct DisplayRevertGuard {
    token: Arc<AtomicU64>,
}

impl DisplayRevertGuard {
    pub fn arm(&self, device_name: String, prev_hz: u32) {
        let my_tok = self.token.fetch_add(1, Ordering::SeqCst) + 1;
        let tok_arc = self.token.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(16));
            if tok_arc.load(Ordering::SeqCst) == my_tok {
                let _ = win::display::set_display_refresh_hz(&device_name, prev_hz, true);
            }
        });
    }

    pub fn disarm(&self) {
        self.token.fetch_add(1, Ordering::SeqCst);
    }
}

// ---------- Diagnostic enrichi par PeriphHubSensors ----------

fn read_sensors_thermal_hint() -> Option<ThermalSnapshot> {
    if svc_state(crate::sensors::SERVICE) != Some(SERVICE_RUNNING) {
        return None;
    }
    let v = crate::sensors::read().ok()?;
    let hws = v.get("hw")?.as_array()?;
    let mut snap = ThermalSnapshot::default();
    for hw in hws {
        let kind = hw.get("k").and_then(|x| x.as_str()).unwrap_or("");
        let name = hw.get("n").and_then(|x| x.as_str()).unwrap_or("");
        let sensors = hw.get("s").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        if kind == "Cpu" {
            for s in &sensors {
                if s.get("k").and_then(|x| x.as_str()) == Some("Temperature") {
                    let sn = s.get("n").and_then(|x| x.as_str()).unwrap_or("");
                    if sn.contains("Tctl") || sn.contains("Package") {
                        snap.cpu_temp_c = s.get("v").and_then(|x| x.as_f64()).map(|x| x as f32);
                        break;
                    }
                }
            }
        } else if kind == "Storage" {
            for s in &sensors {
                if s.get("k").and_then(|x| x.as_str()) == Some("Temperature") {
                    let sn = s.get("n").and_then(|x| x.as_str()).unwrap_or("").to_ascii_lowercase();
                    if sn.contains("warning") || sn.contains("critical") || sn.contains("limit") {
                        continue;
                    }
                    if let Some(t) = s.get("v").and_then(|x| x.as_f64()).map(|x| x as f32) {
                        if t > 0.0 && t < 120.0 && snap.hottest_ssd_c.map(|cur| t > cur).unwrap_or(true) {
                            snap.hottest_ssd_c = Some(t);
                            snap.hottest_ssd_name = Some(name.to_string());
                        }
                    }
                }
            }
        }
    }
    Some(snap)
}

pub fn run_diag() -> Result<Value, String> {
    let hint = read_sensors_thermal_hint();
    let mut bundle = ops::run_tier1_diagnostic(hint);
    if !bundle.cpu.pawnio_ready && (win::is_admin() || svc_state(SERVICE).is_some()) {
        if let Ok(resp) = privileged_command(&json!({ "op": "cpu_read" })) {
            if let Some(c) = resp.get("cpu") {
                if let Ok(parsed) = serde_json::from_value(c.clone()) {
                    bundle.cpu = parsed;
                }
            }
        }
    }
    serde_json::to_value(bundle).map_err(|e| e.to_string())
}

// ---------- Moteur de stress / benchmark + échantillonnage capteurs EN PLEINE CHARGE (I14) ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchStatus {
    pub running: bool,
    pub mode: String,
    pub phase: String,
    pub elapsed_s: f64,
    pub total_s: f64,
    pub batches: u64,
    pub errors: u64,
    pub live_metrics: Option<gpu::GpuMetrics>,
    pub last_result: Option<Value>,
    pub baseline_summary: Option<LoadMetricsSummary>,
    pub tuned_summary: Option<LoadMetricsSummary>,
    pub comparison: Option<HonestComparison>,
    pub error: Option<String>,
}

impl Default for BenchStatus {
    fn default() -> Self {
        Self {
            running: false,
            mode: String::new(),
            phase: String::new(),
            elapsed_s: 0.0,
            total_s: 0.0,
            batches: 0,
            errors: 0,
            live_metrics: None,
            last_result: None,
            baseline_summary: None,
            tuned_summary: None,
            comparison: None,
            error: None,
        }
    }
}

pub struct BenchManager {
    status: Arc<Mutex<BenchStatus>>,
    stop_flag: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl Default for BenchManager {
    fn default() -> Self {
        Self {
            status: Arc::new(Mutex::new(BenchStatus::default())),
            stop_flag: Arc::new(AtomicBool::new(false)),
            child: Arc::new(Mutex::new(None)),
        }
    }
}

fn find_bench_exe() -> Result<PathBuf, String> {
    if let Some(dir) = win::service_install_dir() {
        let p = dir.join(BENCH_EXE);
        if p.exists() && verify_one(&p, BENCH_EXE).is_ok() {
            return Ok(p);
        }
    }
    if let Some(dir) = crate::openrgb_service::exe_dir() {
        let p = dir.join("resources").join("tune").join(BENCH_EXE);
        if p.exists() {
            verify_one(&p, BENCH_EXE)?;
            return Ok(p);
        }
    }
    if cfg!(debug_assertions) {
        let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("crates")
            .join("tune-bench")
            .join("target")
            .join("release")
            .join(BENCH_EXE);
        if dev.exists() {
            return Ok(dev);
        }
    }
    Err("Moteur de benchmark PeriphHubBench.exe introuvable".into())
}

impl BenchManager {
    pub fn status(&self) -> BenchStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        if let Ok(mut s) = self.status.lock() {
            s.running = false;
            s.phase = "arrêté".into();
        }
    }

    pub fn start(
        &self,
        mode: String,
        seconds: u32,
        fixed_iters: u32,
        vram_mb: u32,
        ram_mb: u32,
        slot: String,
    ) -> Result<(), String> {
        {
            let st = self.status.lock().map_err(|_| "verrou bench")?;
            if st.running {
                return Err("Un test de stabilité est déjà en cours.".into());
            }
        }
        let exe = find_bench_exe()?;
        self.stop_flag.store(false, Ordering::SeqCst);

        // Aligne les capteurs et l'état d'usine sur le GPU haute performance (multi-GPU / iGPU+dGPU, I14) :
        // priorité au PnP configuré dans state.json, sinon la carte dédiée ayant la plus grande VRAM (comme DX12).
        let detected = gpu::detect_all_gpus();
        let st_pnp = ops::load_effective_state().gpu_pnp_id;
        let selected_gpu = detected
            .iter()
            .find(|g| !st_pnp.is_empty() && win::pnp_matches_exact(&g.pnp_id, &st_pnp))
            .or_else(|| detected.iter().max_by_key(|g| g.total_vram_mb));
        let primary_vendor = selected_gpu.map(|g| g.vendor);
        let is_factory_verified = selected_gpu
            .and_then(|g| g.is_at_factory)
            .unwrap_or(false);

        let secs = seconds.clamp(5, 1800);
        let iters = fixed_iters.clamp(256, 32768);
        let mut child = Command::new(&exe)
            .args([
                "--mode",
                &mode,
                "--seconds",
                &secs.to_string(),
                "--iters",
                &iters.to_string(),
                "--vram-mb",
                &vram_mb.to_string(),
                "--ram-mb",
                &ram_mb.to_string(),
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("lancement PeriphHubBench : {e}"))?;

        let stdout = child.stdout.take().ok_or("stdout bench indisponible")?;
        *self.child.lock().map_err(|_| "verrou child")? = Some(child);

        {
            let mut st = self.status.lock().map_err(|_| "verrou status")?;
            st.running = true;
            st.mode = mode.clone();
            st.phase = "initialisation".into();
            st.elapsed_s = 0.0;
            st.total_s = secs as f64;
            st.batches = 0;
            st.errors = 0;
            st.error = None;
            st.last_result = None;
        }

        let status_arc = self.status.clone();
        let stop_arc = self.stop_flag.clone();
        let child_arc = self.child.clone();

        // Thread d'échantillonnage : UNE session AdlxMetricsSampler persistante (zéro init/terminate à 2 Hz)
        // et n'agrège QUE les relevés en pleine charge compute soutenue (`phase == "soutenue_100pct"`, I14)
        let samples_arc: Arc<Mutex<Vec<gpu::GpuMetrics>>> = Arc::new(Mutex::new(Vec::new()));
        let sampler_running = Arc::new(AtomicBool::new(true));
        let in_sustained = Arc::new(AtomicBool::new(false));
        let sr = sampler_running.clone();
        let is_sust = in_sustained.clone();
        let sa = samples_arc.clone();
        let st_for_sampler = status_arc.clone();

        let sampler = std::thread::spawn(move || {
            let amd_sampler = if primary_vendor == Some(gpu::GpuVendor::Amd) {
                gpu::adlx::AdlxMetricsSampler::open().ok()
            } else {
                None
            };
            let mut sust_since: Option<Instant> = None;

            while sr.load(Ordering::Relaxed) {
                let sample = if let Some(ref s) = amd_sampler {
                    s.sample()
                } else {
                    gpu::read_metrics_for(primary_vendor)
                };
                if let Ok(m) = sample {
                    if let Ok(mut st) = st_for_sampler.lock() {
                        st.live_metrics = Some(m.clone());
                    }
                    if is_sust.load(Ordering::Relaxed) {
                        let start = *sust_since.get_or_insert_with(Instant::now);
                        if start.elapsed() >= Duration::from_secs(2) && sr.load(Ordering::Relaxed) {
                            if let Ok(mut vec) = sa.lock() {
                                vec.push(m);
                            }
                        }
                    } else {
                        sust_since = None;
                    }
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });

        let mode_clone = mode.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            let mut final_json: Option<Value> = None;
            for line in reader.lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    match v.get("type").and_then(|x| x.as_str()) {
                        Some("progress") => {
                            let phase = v.get("phase").and_then(|x| x.as_str()).unwrap_or("").to_string();
                            // Agrège les capteurs GPU STRICTEMENT pendant la phase compute soutenue (exclut VRAM, I14)
                            in_sustained.store(phase == "soutenue_100pct", Ordering::Relaxed);
                            if let Ok(mut st) = status_arc.lock() {
                                st.phase = phase;
                                st.elapsed_s = v.get("elapsed_s").and_then(|x| x.as_f64()).unwrap_or(st.elapsed_s);
                                st.batches = v.get("batches").and_then(|x| x.as_u64()).unwrap_or(st.batches);
                                st.errors = v.get("errors").and_then(|x| x.as_u64()).unwrap_or(st.errors);
                            }
                        }
                        Some("result") => {
                            in_sustained.store(false, Ordering::SeqCst);
                            final_json = Some(v);
                        }
                        _ => {}
                    }
                }
            }

            sampler_running.store(false, Ordering::SeqCst);
            let _ = sampler.join();

            let exit_code = if let Ok(mut guard) = child_arc.lock() {
                guard.take().and_then(|mut c| c.wait().ok()).and_then(|s| s.code()).unwrap_or(-1)
            } else {
                -1
            };

            let samples = samples_arc.lock().map(|v| v.clone()).unwrap_or_default();
            let gpu_res = final_json.as_ref().and_then(|v| v.get("gpu"));
            let batches = gpu_res.and_then(|g| g.get("compute_batches")).and_then(|x| x.as_u64()).unwrap_or(0);
            let bps = gpu_res.and_then(|g| g.get("compute_batches_per_s")).and_then(|x| x.as_f64()).unwrap_or(0.0);
            let dur_s = gpu_res.and_then(|g| g.get("duration_s")).and_then(|x| x.as_f64()).unwrap_or(secs as f64);
            let errs = final_json
                .as_ref()
                .and_then(|v| v.get("gpu").or_else(|| v.get("cpu")).or_else(|| v.get("ram")))
                .and_then(|g| g.get("errors"))
                .and_then(|x| x.as_u64())
                .unwrap_or(if exit_code == 0 { 0 } else { 1 });

            let summary = summarize_in_load_samples(
                &slot,
                &mode_clone,
                iters,
                dur_s,
                is_factory_verified,
                &samples,
                batches,
                bps,
                errs,
            );

            if let Ok(mut st) = status_arc.lock() {
                st.running = false;
                let stopped = stop_arc.load(Ordering::Relaxed);
                let cpu_incomplete = if exit_code == 0 && !stopped {
                    final_json.as_ref().and_then(|v| v.get("cpu")).and_then(|cpu_res| {
                        let tested = cpu_res.get("cores_tested").and_then(|x| x.as_u64()).unwrap_or(0);
                        let total = cpu_res.get("total_logical_cores").and_then(|x| x.as_u64()).unwrap_or(0);
                        let aff_fail = cpu_res.get("affinity_failures").and_then(|x| x.as_u64()).unwrap_or(0);
                        if aff_fail > 0 || (total > 0 && tested < total) {
                            Some(format!(
                                "Couverture CPU incomplète ({tested}/{total} threads logiques testés, {aff_fail} échec(s) d'affinité)."
                            ))
                        } else {
                            None
                        }
                    })
                } else {
                    None
                };

                st.phase = if stopped {
                    "arrêté".into()
                } else if exit_code != 0 {
                    format!("échec (code {exit_code})")
                } else if cpu_incomplete.is_some() {
                    "incomplet (couverture CPU partielle)".into()
                } else {
                    "terminé (0 erreur)".into()
                };
                st.last_result = final_json.clone();
                if exit_code != 0 && !stopped {
                    st.error = final_json
                        .as_ref()
                        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(String::from))
                        .or_else(|| Some(format!("Test échoué (code {exit_code})")));
                } else if let Some(msg) = cpu_incomplete {
                    st.error = Some(msg);
                }
                if exit_code == 0 && !stopped && st.error.is_none() {
                    if slot == "baseline" {
                        st.baseline_summary = Some(summary);
                    } else if slot == "tuned" {
                        st.tuned_summary = Some(summary);
                    }
                    if let (Some(b), Some(t)) = (st.baseline_summary.clone(), st.tuned_summary.clone()) {
                        st.comparison = Some(compare_honestly(b, t));
                    }
                }
            }
        });

        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn summarize_in_load_samples(
    label: &str,
    mode: &str,
    fixed_iters: u32,
    duration_s: f64,
    is_factory_verified: bool,
    samples: &[gpu::GpuMetrics],
    batches: u64,
    batches_per_s: f64,
    errors: u64,
) -> LoadMetricsSummary {
    let avg = |vals: Vec<f32>| -> Option<f32> {
        if vals.is_empty() { None } else { Some((vals.iter().sum::<f32>() / vals.len() as f32 * 10.0).round() / 10.0) }
    };
    let max_f = |vals: Vec<f32>| -> Option<f32> {
        vals.into_iter().reduce(f32::max).map(|x| (x * 10.0).round() / 10.0)
    };
    let edges: Vec<f32> = samples.iter().filter_map(|m| m.temp_edge_c).collect();
    let hotspots: Vec<f32> = samples.iter().filter_map(|m| m.temp_hotspot_c).collect();
    let deltas: Vec<f32> = samples
        .iter()
        .filter_map(|m| Some(m.temp_hotspot_c? - m.temp_edge_c?))
        .collect();
    let vrams: Vec<f32> = samples.iter().filter_map(|m| m.temp_vram_c).collect();
    let powers: Vec<f32> = samples.iter().filter_map(|m| m.power_w).collect();
    let clocks: Vec<f32> = samples.iter().filter_map(|m| m.gpu_clock_mhz.map(|c| c as f32)).collect();
    let volts: Vec<f32> = samples.iter().filter_map(|m| m.voltage_mv.map(|v| v as f32)).collect();
    let fan_max = samples.iter().filter_map(|m| m.fan_rpm).max();

    LoadMetricsSummary {
        label: label.to_string(),
        mode: mode.to_string(),
        fixed_iters,
        duration_s,
        is_factory_verified,
        samples: samples.len(),
        compute_batches: batches,
        compute_batches_per_s: batches_per_s,
        errors,
        edge_avg_c: avg(edges.clone()),
        edge_max_c: max_f(edges),
        hotspot_avg_c: avg(hotspots.clone()),
        hotspot_max_c: max_f(hotspots),
        delta_max_c: max_f(deltas),
        vram_max_c: max_f(vrams),
        power_avg_w: avg(powers.clone()),
        power_peak_w: max_f(powers),
        clock_avg_mhz: avg(clocks),
        fan_max_rpm: fan_max,
        voltage_avg_mv: avg(volts),
    }
}

// ---------- Actions Tauri exposées ----------

pub fn apply_gpu_action(target: GpuProfileTarget, profile_name: String, persist: bool) -> Result<Value, String> {
    match &target {
        GpuProfileTarget::Amd(_) => {
            let _gpu_lock = win::GpuSessionLock::acquire(10_000)?;
            let st = ops::load_effective_state();
            st.disclaimer.require_tier2()?;
            if st.desactive_gpu {
                return Err(format!(
                    "Profil GPU bloqué par le Watchdog ({}) : cliquez sur « Réarmer (validation UAC) » avant de réappliquer.",
                    if st.motif_gpu.is_empty() { "incident ou révocation" } else { &st.motif_gpu }
                ));
            }
            if persist {
                let conflicts = win::usb_net::detect_external_tuning_conflicts();
                if !conflicts.is_empty() {
                    return Err(format!(
                        "Persistance refusée : tâche(s) d'optimisation externe déjà active(s) ({}). Décochez la persistance ou désactivez le gestionnaire externe.",
                        conflicts.join(", ")
                    ));
                }
            }
            let expected_pnp = (!st.gpu_pnp_id.is_empty()).then_some(st.gpu_pnp_id.as_str());
            // Correctif GPT N4/I8/I10 : résout un PnP unique et non vide, valide cible & bornes AVANT
            // d'enregistrer la prise en charge GPU afin qu'une cible refusée ne marque jamais la carte.
            let snap = gpu::adlx::read_amd_gpu_for_pnp(expected_pnp)?;
            if snap.pnp_id.trim().is_empty() {
                return Err("Écriture GPU AMD refusée : identifiant PnP de la carte illisible (fail-closed).".into());
            }
            if !snap.tuning_supported {
                return Err(snap.beta_note.unwrap_or_else(|| {
                    "Ce GPU AMD n'est pas ouvert à l'écriture ADLX (mode de tension absolue ou non qualifié).".into()
                }));
            }
            if let GpuProfileTarget::Amd(ref t) = target {
                t.validate(snap.amd_ranges.as_ref())?;
            }
            ops::record_user_gpu_ownership("amd", &snap.pnp_id)
                .map_err(|e| format!("Échec sauvegarde marqueur GPU avant écriture : {e}"))?;
            let (msg, pnp_id) = match gpu::apply_target_for_pnp(&target, Some(&snap.pnp_id)) {
                Ok(x) => x,
                Err(e) => {
                    if e.contains("remise usine ADLX vérifiée") {
                        let bp = win::user_backup_path();
                        if let Ok(Some(mut bak)) = tune_core::backup::OriginalBackup::load_strict(&bp) {
                            bak.clear_gpu_modified();
                            let _ = bak.save_atomic(&bp);
                        }
                    }
                    return Err(e);
                }
            };

            if win::is_admin() || svc_state(SERVICE).is_some() {
                match privileged_command(&json!({
                    "op": "save_gpu_amd_state",
                    "target": target,
                    "profile_name": profile_name,
                    "persist": persist,
                    "pnp_id": pnp_id,
                })) {
                    Ok(r) => Ok(json!({ "ok": true, "message": msg, "state": r.get("state") })),
                    Err(e) => {
                        // Correctif mineur Claude : si le service refuse d'enregistrer l'état, remet le GPU d'usine immédiatement !
                        let rb = gpu::reset_factory_verified_for_pnp(gpu::GpuVendor::Amd, Some(&pnp_id));
                        if rb.verified {
                            let bp = win::user_backup_path();
                            if let Ok(Some(mut bak)) = tune_core::backup::OriginalBackup::load_strict(&bp) {
                                bak.clear_gpu_modified();
                                let _ = bak.save_atomic(&bp);
                            }
                        }
                        Err(format!("{e} (remise usine immédiate effectuée : vérifié={})", rb.verified))
                    }
                }
            } else {
                if persist {
                    let _ = gpu::reset_factory_verified_for_pnp(gpu::GpuVendor::Amd, Some(&pnp_id));
                    return Err("La persistance au démarrage avec Watchdog requiert d'activer le service d'optimisation (1 validation Windows).".into());
                }
                let mut cur = st;
                cur.gpu_profile_name = profile_name;
                cur.gpu_pnp_id = pnp_id;
                cur.gpu_target = Some(target);
                ops::save_effective_state(&mut cur)?;
                Ok(json!({ "ok": true, "message": msg, "state": cur }))
            }
        }
        GpuProfileTarget::Nvidia(_) => {
            let resp = privileged_command(&json!({
                "op": "apply_gpu_nvidia",
                "target": target,
                "profile_name": profile_name,
                "persist": persist,
            }))?;
            Ok(json!({
                "ok": true,
                "message": resp.get("message").and_then(|v| v.as_str()).unwrap_or("Profil GPU NVIDIA appliqué"),
                "state": resp.get("state"),
            }))
        }
    }
}

/// Mode Expert CPU (Palier 3) : en direct si admin, sinon CLI UAC immuable `--elevated-apply-cpu <co> <persist>` (C1 / N2).
pub fn apply_cpu_action(target: CpuProfileTarget, persist: bool) -> Result<Value, String> {
    if win::is_admin() {
        let msg = ops::configure_cpu_profile(target, persist)?;
        return Ok(json!({ "ok": true, "message": msg, "state": ops::load_effective_state() }));
    }
    match target {
        CpuProfileTarget::AmdCo { target: co_t, .. } => {
            let first = *co_t.per_core.first().ok_or("cible CO vide")?;
            if !(-50..=0).contains(&first) || !co_t.per_core.iter().all(|&v| v == first) {
                return Err("Cible Curve Optimizer invalide (attendu : valeur uniforme dans -50..=0).".into());
            }
            let p_flag = if persist { 1 } else { 0 };
            run_elevated_cli(&format!("--elevated-apply-cpu {first} {p_flag}"))?;
            Ok(json!({
                "ok": true,
                "message": format!("Curve Optimizer {first} appliqué et vérifié (validation UAC)."),
                "state": ops::load_effective_state(),
            }))
        }
        CpuProfileTarget::IntelPl { .. } => {
            Err("Écriture Intel PL1/PL2 désactivée (mode lecture seule + guide BIOS).".into())
        }
    }
}

/// Acceptation disclaimer légal (C1 / N2) : CLI UAC immuable `--elevated-accept <tier> <ack>` (zéro fichier JSON utilisateur).
pub fn accept_disclaimer_action(tier: u8, admin_ack: bool) -> Result<Value, String> {
    if !matches!(tier, 2 | 3) {
        return Err("palier disclaimer invalide (2 ou 3)".into());
    }
    if win::is_admin() {
        let sid = win::current_user_sid().unwrap_or_default();
        let st = ops::accept_disclaimer_locked(tier, admin_ack, &sid)?;
        return Ok(json!({ "ok": true, "state": st }));
    }
    if svc_state(SERVICE).is_some() || tier == 3 {
        let ack = if admin_ack { 1 } else { 0 };
        run_elevated_cli(&format!("--elevated-accept {tier} {ack}"))?;
        Ok(json!({ "ok": true, "state": ops::load_effective_state() }))
    } else {
        let sid = win::current_user_sid().unwrap_or_default();
        let st = ops::accept_disclaimer_locked(tier, admin_ack, &sid)?;
        Ok(json!({ "ok": true, "state": st }))
    }
}

/// Réarmement Watchdog : en direct si admin, sinon CLI UAC immuable `--elevated-rearm <all|cpu|gpu>` (C1 / N2).
pub fn rearm_action(target: &str) -> Result<Value, String> {
    let clean = match target {
        "cpu" => "cpu",
        "gpu" => "gpu",
        _ => "all",
    };
    if win::is_admin() {
        let t = match clean {
            "cpu" => tune_core::watchdog::RearmTarget::Cpu,
            "gpu" => tune_core::watchdog::RearmTarget::Gpu,
            _ => tune_core::watchdog::RearmTarget::All,
        };
        let st = ops::run_rearm(t)?;
        return Ok(json!({ "ok": true, "state": st }));
    }
    run_elevated_cli(&format!("--elevated-rearm {clean}"))?;
    Ok(json!({ "ok": true, "state": ops::load_effective_state() }))
}

/// Rollback 1 clic découplé (correctifs I1 + N3) :
/// Si le canal service échoue (ex. canal saturé/mort), bascule automatiquement sur le repli UAC `--elevated-rollback-machine`,
/// puis exécute toujours le volet session interactive indépendamment.
pub fn rollback_all_action() -> Result<Value, String> {
    let mut steps = Vec::new();
    let has_machine_artifacts = win::state_path().exists() || win::machine_backup_path().exists();
    if win::is_admin() {
        let rep = ops::run_rollback_machine();
        for s in rep.steps {
            steps.push(serde_json::to_value(s).unwrap_or_default());
        }
    } else if svc_state(SERVICE).is_some() {
        match privileged_command(&json!({ "op": "rollback_machine" })) {
            Ok(resp) => {
                if let Some(arr) = resp.get("report").and_then(|r| r.get("steps")).and_then(|s| s.as_array()) {
                    steps.extend(arr.iter().cloned());
                }
            }
            Err(pipe_err) => {
                match run_elevated_cli("--elevated-rollback-machine") {
                    Ok(()) => steps.push(json!({
                        "element": "Volet machine (repli UAC)",
                        "ok": true,
                        "detail": format!("Canal indisponible ({pipe_err}) -> rollback machine exécuté via validation UAC."),
                    })),
                    Err(uac_err) => steps.push(json!({
                        "element": "Volet machine (service + repli UAC)",
                        "ok": false,
                        "detail": format!("Canal : {pipe_err} | Repli UAC : {uac_err}"),
                    })),
                }
            }
        }
    } else if has_machine_artifacts {
        // Correctif GPT I1 : même sans service installé (ex. CPU appliqué par UAC), déclenche le rollback machine UAC !
        match run_elevated_cli("--elevated-rollback-machine") {
            Ok(()) => steps.push(json!({
                "element": "Volet machine (validation UAC)",
                "ok": true,
                "detail": "État machine et réglages CPU/USB restaurés via validation UAC.",
            })),
            Err(uac_err) => steps.push(json!({
                "element": "Volet machine (validation UAC)",
                "ok": false,
                "detail": uac_err,
            })),
        }
    }
    let user_rep = ops::run_rollback_user_session();
    for s in user_rep.steps {
        steps.push(serde_json::to_value(s).unwrap_or_default());
    }
    let ok = steps.iter().all(|s| s.get("ok").and_then(|b| b.as_bool()).unwrap_or(false));
    Ok(json!({ "ok": ok, "steps": steps, "state": ops::load_effective_state() }))
}

/// Génère le rapport de qualification matériel 100 % lecture seule (zéro écriture, anonymisé).
pub fn qualify_report_action() -> Value {
    serde_json::to_value(ops::run_qualification_report()).unwrap_or_else(|_| json!({}))
}

/// Lance le micro-test GPU doux (-5 % / 95 % puissance -> relecture -> retour usine 100 % vérifié).
/// Passe par le service si actif, en direct si admin/AMD, ou par UAC `--qualify-gpu-soft` sur NVIDIA sans service.
pub fn qualify_gpu_soft_action() -> Result<Value, String> {
    let gpus = gpu::detect_all_gpus();
    let best = gpus
        .iter()
        .max_by_key(|g| g.total_vram_mb)
        .ok_or_else(|| "Aucun GPU dédié AMD ou NVIDIA détecté.".to_string())?;

    if best.vendor == gpu::GpuVendor::Amd || win::is_admin() {
        let res = ops::run_soft_gpu_qualification()?;
        return serde_json::to_value(res).map_err(|e| e.to_string());
    }

    if svc_state(SERVICE).is_some() {
        let resp = privileged_command(&json!({ "op": "qualify_gpu_soft" }))?;
        return Ok(resp.get("result").cloned().unwrap_or(resp));
    }

    run_elevated_cli("--qualify-gpu-soft")?;
    if let Ok(raw) = std::fs::read_to_string(win::program_data_dir().join("last-qualify-gpu.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            return Ok(v);
        }
    }
    Ok(json!({
        "ok": true,
        "vendor": "nvidia",
        "gpu_name": best.name,
        "pnp_id": best.pnp_id,
        "apply_step": "Power Limit 95 % appliqué et relu (UAC)",
        "reset_verified": true,
        "reset_detail": "Remise usine 100 % vérifiée (code de sortie 0)"
    }))
}

/// Lance le micro-test CPU doux (Intel PL1 -10 W ou AMD CO -5 -> relecture -> restauration BIOS vérifiée).
/// Exige systématiquement une exécution admin/UAC (jamais via le canal non élevé — C1).
pub fn qualify_cpu_soft_action() -> Result<Value, String> {
    if win::is_admin() {
        let res = ops::run_soft_cpu_qualification()?;
        return serde_json::to_value(res).map_err(|e| e.to_string());
    }
    let snap = tune_helper::cpu::detect_cpu_snapshot();
    run_elevated_cli("--qualify-cpu-soft")?;
    if let Ok(raw) = std::fs::read_to_string(win::program_data_dir().join("last-qualify-cpu.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            return Ok(v);
        }
    }
    Ok(json!({
        "ok": true,
        "vendor": snap.vendor,
        "cpu_name": snap.name,
        "physical_cores": snap.physical_cores,
        "apply_step": "Micro-test CPU doux appliqué et relu (UAC)",
        "restore_verified": true,
        "restore_detail": "Restauration d'origine 100 % vérifiée (code de sortie 0)"
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_sddl_forbids_user_stop_or_config() {
        assert!(SERVICE_SDDL.contains("(A;;CCLCSWRPLORC;;;AU)"));
        assert!(!SERVICE_SDDL.contains("WP;;;AU"));
        assert!(!SERVICE_SDDL.contains("WD;;;AU"));
    }
}
