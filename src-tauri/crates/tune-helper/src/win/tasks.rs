//! Gestion des tâches planifiées du Watchdog (ZÉRO S4U, ZÉRO fenêtre console, liée au SID propriétaire).

use crate::win::{BOOT_TASK_NAME, LOGON_TASK_NAME};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn schtasks(args: &[&str]) -> Result<String, String> {
    let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let exe = Path::new(&sysroot).join("System32").join("schtasks.exe");
    let out = Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("schtasks : {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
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
    <Description>PeriphHub — Application sécurisée du profil GPU (Watchdog v2.2, session interactive)</Description>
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

/// Installe la tâche interactive GPU (`PeriphHub-Tune-Logon`) après canonicalisation stricte du chemin Program Files.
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
    let mut bytes = vec![0xFFu8, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let xml_path = clean_path.with_file_name("periphhub-tune-logon.xml");
    std::fs::write(&xml_path, bytes).map_err(|e| e.to_string())?;
    let res = schtasks(&["/Create", "/TN", LOGON_TASK_NAME, "/XML", &xml_path.to_string_lossy(), "/F"]).map(drop);
    let _ = std::fs::remove_file(&xml_path);
    res
}

/// Arrête et supprime les tâches `PeriphHub-Tune-*` en distinguant « absente » d'une vraie erreur `schtasks` (I1 / I9).
pub fn stop_and_remove_tune_tasks() -> Result<Vec<String>, String> {
    let mut removed = Vec::new();
    let mut errs = Vec::new();
    for tn in [LOGON_TASK_NAME, BOOT_TASK_NAME] {
        match schtasks(&["/Query", "/TN", tn]) {
            Ok(_) => {
                let _ = schtasks(&["/End", "/TN", tn]);
                match schtasks(&["/Delete", "/TN", tn, "/F"]) {
                    Ok(_) => removed.push(tn.to_string()),
                    Err(e) => errs.push(format!("{tn} (delete): {e}")),
                }
            }
            Err(q_err) => {
                let low = q_err.to_ascii_lowercase();
                let not_found = low.contains("introuvable")
                    || low.contains("cannot find")
                    || low.contains("does not exist")
                    || low.contains("n'existe pas")
                    || low.contains("ne trouve pas");
                if !not_found {
                    errs.push(format!("{tn} (query): {q_err}"));
                }
            }
        }
    }
    if errs.is_empty() {
        Ok(removed)
    } else {
        Err(errs.join(" ; "))
    }
}

pub fn logon_task_exists() -> bool {
    schtasks(&["/Query", "/TN", LOGON_TASK_NAME]).is_ok()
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
}
