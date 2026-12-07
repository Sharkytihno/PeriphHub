//! Gestion des tâches planifiées du Watchdog via API COM `ITaskService` :
//! - ZÉRO S4U, ZÉRO fenêtre console, ZÉRO parsing texte `schtasks` dépendant de la langue (FR/EN/DE…).
//! - ZÉRO fichier XML temporaire sur disque (`RegisterTask` direct).
//! - Liée exclusivement au SID propriétaire (`InteractiveToken` + `LeastPrivilege`).

use crate::win::{BOOT_TASK_NAME, LOGON_TASK_NAME};
use std::path::Path;
use windows::core::BSTR;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::TaskScheduler::{
    ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE, TASK_ENUM_HIDDEN, TASK_LOGON_INTERACTIVE_TOKEN,
};
use windows::Win32::System::Variant::VARIANT;

const HRESULT_FILE_NOT_FOUND: i32 = 0x8007_0002u32 as i32;
const HRESULT_PATH_NOT_FOUND: i32 = 0x8007_0003u32 as i32;

fn with_task_service<T>(f: impl FnOnce(&ITaskService) -> windows::core::Result<T>) -> Result<T, String> {
    unsafe {
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let res = (|| {
            let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let none = VARIANT::default();
            svc.Connect(&none, &none, &none, &none)?;
            f(&svc)
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        res.map_err(|e| format!("TaskScheduler COM (0x{:08X}) : {}", e.code().0 as u32, e.message()))
    }
}

fn is_not_found_hresult(code: i32) -> bool {
    code == HRESULT_FILE_NOT_FOUND || code == HRESULT_PATH_NOT_FOUND
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Construit le XML de tâche `PeriphHub-Tune-Logon` liée exclusivement au `owner_sid`
/// (`InteractiveToken`, `LeastPrivilege`, JAMAIS S4U, JAMAIS tous les utilisateurs).
pub fn build_logon_task_xml(tune_exe: &Path, owner_sid: &str) -> Result<String, String> {
    if !owner_sid.starts_with("S-1-5-21-") {
        return Err(format!("SID utilisateur invalide pour la tâche logon : {owner_sid}"));
    }
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>PeriphHub — Application sécurisée du profil GPU (Watchdog v2.3, session interactive)</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{sid}</UserId>
      <Delay>PT45S</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{sid}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT5M</ExecutionTimeLimit>
    <Priority>6</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>--watchdog-logon</Arguments>
    </Exec>
  </Actions>
</Task>"#,
        sid = xml_escape(owner_sid),
        exe = xml_escape(&tune_exe.to_string_lossy()),
    ))
}

/// Installe la tâche interactive GPU (`PeriphHub-Tune-Logon`) via COM `RegisterTask` après canonicalisation Program Files.
pub fn install_logon_task(tune_exe: &Path, owner_sid: &str) -> Result<(), String> {
    let canon = std::fs::canonicalize(tune_exe).map_err(|e| format!("canonicalize {} : {e}", tune_exe.display()))?;
    let low = canon.to_string_lossy().trim_start_matches(r"\\?\").to_ascii_lowercase();
    let in_pf = ["ProgramW6432", "ProgramFiles"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .any(|pf| low.starts_with(&(pf.to_ascii_lowercase() + r"\periphhub-tune\")));
    if !in_pf {
        return Err("refus sécurité : la tâche ne peut pointer que vers %ProgramFiles%\\PeriphHub-Tune\\".into());
    }
    let canon_str = canon.to_string_lossy();
    let clean_path = Path::new(canon_str.trim_start_matches(r"\\?\"));
    let xml = build_logon_task_xml(clean_path, owner_sid)?;
    with_task_service(|svc| unsafe {
        let root = svc.GetFolder(&BSTR::from("\\"))?;
        let user_var = VARIANT::from(BSTR::from(owner_sid));
        let none = VARIANT::default();
        let _ = root.RegisterTask(
            &BSTR::from(LOGON_TASK_NAME),
            &BSTR::from(xml.as_str()),
            TASK_CREATE_OR_UPDATE.0,
            &user_var,
            &none,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &none,
        )?;
        Ok(())
    })
}

/// Arrête et supprime les tâches `PeriphHub-Tune-*` via COM `ITaskService` (HRESULT exact, indépendant de la langue).
pub fn stop_and_remove_tune_tasks() -> Result<Vec<String>, String> {
    with_task_service(|svc| unsafe {
        let root = svc.GetFolder(&BSTR::from("\\"))?;
        let mut removed = Vec::new();
        for tn in [LOGON_TASK_NAME, BOOT_TASK_NAME] {
            let bname = BSTR::from(tn);
            match root.GetTask(&bname) {
                Ok(task) => {
                    let _ = task.Stop(0);
                    root.DeleteTask(&bname, 0)?;
                    removed.push(tn.to_string());
                }
                Err(e) if is_not_found_hresult(e.code().0) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(removed)
    })
}

pub fn logon_task_exists() -> bool {
    with_task_service(|svc| unsafe {
        let root = svc.GetFolder(&BSTR::from("\\"))?;
        Ok(root.GetTask(&BSTR::from(LOGON_TASK_NAME)).is_ok())
    })
    .unwrap_or(false)
}

/// Énumère récursivement tous les chemins de tâches planifiées (racine + sous-dossiers) via COM `ITaskService`.
pub fn list_all_task_paths() -> Result<Vec<String>, String> {
    with_task_service(|svc| unsafe {
        let mut out = Vec::new();
        let mut folders = vec![svc.GetFolder(&BSTR::from("\\"))?];
        while let Some(folder) = folders.pop() {
            if let Ok(subs) = folder.GetFolders(0) {
                for i in 1..=subs.Count().unwrap_or(0) {
                    if let Ok(f) = subs.get_Item(&VARIANT::from(i)) {
                        folders.push(f);
                    }
                }
            }
            let Ok(tasks) = folder.GetTasks(TASK_ENUM_HIDDEN.0) else {
                continue;
            };
            for i in 1..=tasks.Count().unwrap_or(0) {
                if let Ok(t) = tasks.get_Item(&VARIANT::from(i)) {
                    if let Ok(p) = t.Path() {
                        out.push(p.to_string());
                    }
                }
            }
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logon_task_xml_binds_owner_sid_and_forbids_s4u() {
        let xml = build_logon_task_xml(
            Path::new(r"C:\Program Files\PeriphHub-Tune\PeriphHubTune.exe"),
            "S-1-5-21-123456-789-1001",
        )
        .unwrap();
        assert!(!xml.contains("S4U"));
        assert!(!xml.contains("GroupId"));
        assert!(xml.contains("InteractiveToken"));
        assert!(xml.contains("LeastPrivilege"));
        assert!(xml.contains("S-1-5-21-123456-789-1001"));
        assert!(build_logon_task_xml(Path::new(r"C:\Program Files\PeriphHub-Tune\PeriphHubTune.exe"), "S-1-5-32-545").is_err());
    }

    #[test]
    fn hresult_not_found_check_is_language_independent() {
        assert!(is_not_found_hresult(0x8007_0002u32 as i32));
        assert!(is_not_found_hresult(0x8007_0003u32 as i32));
        assert!(!is_not_found_hresult(0x8007_0005u32 as i32)); // ACCESS_DENIED
    }
}
