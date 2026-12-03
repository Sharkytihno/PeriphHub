//! Schéma d'état persistant (`state.json`, schéma v2.2) :
//! - Acquittements & dates de validation séparés CPU vs GPU (I5).
//! - Identité matérielle liée (`gpu_pnp_id`, `cpu_identity`) + `owner_sid` (C1, I10).
//! - Compteur `generation` + fichier temporaire unique (PID + horloge) pour éviter toute course (I8).

use crate::bounds::{AmdCoTarget, AmdGpuTarget, IntelPlTarget, NvidiaGpuTarget};
use crate::disclaimer::DisclaimerState;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub const STATE_SCHEMA_VERSION: u32 = 22;
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "vendor", rename_all = "snake_case")]
pub enum GpuProfileTarget {
    Amd(AmdGpuTarget),
    Nvidia(NvidiaGpuTarget),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "vendor", rename_all = "snake_case")]
pub enum CpuProfileTarget {
    AmdCo {
        target: AmdCoTarget,
        /// Capturé côté service avant toute écriture dans la session (jamais fourni par un client non fiable).
        #[serde(default)]
        bios_default: Vec<i32>,
    },
    IntelPl {
        target: IntelPlTarget,
        #[serde(default)]
        origin_pl1_w: u32,
        #[serde(default)]
        origin_pl2_w: u32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WatchdogAlert {
    pub at: String,
    pub scope: String,
    pub reason: String,
    pub factory_reset_verified: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TuneState {
    pub schema_version: u32,
    /// Compteur monotone global incrémenté à chaque sauvegarde.
    #[serde(default)]
    pub generation: u64,
    /// Compteur monotone strictement dédié aux mutations CPU (I5/I8 : une sauvegarde GPU n'annule JAMAIS la surveillance WHEA CPU).
    #[serde(default)]
    pub generation_cpu: u64,
    /// Horodatage UTC de la dernière autorisation GPU au boot (N7 : lie la preuve d'arrêt propre GPU à la session précédente).
    #[serde(default)]
    pub last_boot_gpu_allowed_at: String,
    /// SID Windows de l'utilisateur ayant installé / autorisé le service (C1).
    #[serde(default)]
    pub owner_sid: String,
    /// Identifiant de démarrage monotone : `"reg:<BootId>"` (`PrefetchParameters\BootId`).
    #[serde(default)]
    pub boot_id: String,
    #[serde(default)]
    pub boot_autorise_gpu: bool,

    // Versions et identité matérielle de référence (I10)
    #[serde(default)]
    pub bios_version: String,
    #[serde(default)]
    pub pawnio_version: String,
    #[serde(default)]
    pub cpu_identity: String,
    #[serde(default)]
    pub gpu_driver_version: String,
    #[serde(default)]
    pub gpu_pnp_id: String,

    // Acquittements & validations STRICTEMENT SÉPARÉS CPU / GPU (I5)
    #[serde(default)]
    pub date_validation_cpu: String,
    #[serde(default)]
    pub acquitte_jusqua_cpu: String,
    #[serde(default)]
    pub date_validation_gpu: String,
    #[serde(default)]
    pub acquitte_jusqua_gpu: String,

    // État CPU
    #[serde(default)]
    pub cpu_enabled: bool,
    #[serde(default)]
    pub desactive_cpu: bool,
    #[serde(default)]
    pub motif_cpu: String,
    #[serde(default = "default_true")]
    pub session_stable_cpu: bool,
    #[serde(default)]
    pub applications_cpu: u32,
    #[serde(default)]
    pub derniere_application_cpu: String,
    #[serde(default)]
    pub cpu_target: Option<CpuProfileTarget>,

    // État GPU
    #[serde(default)]
    pub gpu_enabled: bool,
    #[serde(default)]
    pub desactive_gpu: bool,
    #[serde(default)]
    pub motif_gpu: String,
    #[serde(default)]
    pub applications_gpu: u32,
    #[serde(default)]
    pub derniere_application_gpu: String,
    #[serde(default)]
    pub gpu_profile_name: String,
    #[serde(default)]
    pub gpu_target: Option<GpuProfileTarget>,

    /// UUID uniques `ReportId` WER des TDR GPU (`LiveKernelEvent` P1 ∈ {141, 117}).
    #[serde(default)]
    pub livekernelevent_report_ids: Vec<String>,

    #[serde(default)]
    pub alert_banner: Option<WatchdogAlert>,

    #[serde(default)]
    pub disclaimer: DisclaimerState,
}

fn default_true() -> bool {
    true
}

impl Default for TuneState {
    fn default() -> Self {
        Self {
            schema_version: STATE_SCHEMA_VERSION,
            generation: 0,
            generation_cpu: 0,
            last_boot_gpu_allowed_at: String::new(),
            owner_sid: String::new(),
            boot_id: String::new(),
            boot_autorise_gpu: false,
            bios_version: String::new(),
            pawnio_version: String::new(),
            cpu_identity: String::new(),
            gpu_driver_version: String::new(),
            gpu_pnp_id: String::new(),
            date_validation_cpu: String::new(),
            acquitte_jusqua_cpu: String::new(),
            date_validation_gpu: String::new(),
            acquitte_jusqua_gpu: String::new(),
            cpu_enabled: false,
            desactive_cpu: false,
            motif_cpu: String::new(),
            session_stable_cpu: true,
            applications_cpu: 0,
            derniere_application_cpu: String::new(),
            cpu_target: None,
            gpu_enabled: false,
            desactive_gpu: false,
            motif_gpu: String::new(),
            applications_gpu: 0,
            derniere_application_gpu: String::new(),
            gpu_profile_name: String::new(),
            gpu_target: None,
            livekernelevent_report_ids: Vec::new(),
            alert_banner: None,
            disclaimer: DisclaimerState::default(),
        }
    }
}

impl TuneState {
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path).map_err(|e| format!("lecture {} : {e}", path.display()))?;
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        serde_json::from_str(raw).map_err(|e| format!("JSON invalide ({}) : {e}", path.display()))
    }

    pub fn save_atomic(&mut self, path: &Path) -> Result<(), String> {
        self.schema_version = STATE_SCHEMA_VERSION;
        self.generation = self.generation.saturating_add(1);
        let text = serde_json::to_string_pretty(self).map_err(|e| format!("sérialisation état : {e}"))?;
        write_atomic(path, text.as_bytes())
    }
}

/// Écriture atomique avec nom temporaire unique par processus & séquence (évite toute collision multi-écrivains).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("création dossier {} : {e}", dir.display()))?;
    }
    let pid = std::process::id();
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let stem = path.file_name().and_then(|s| s.to_str()).unwrap_or("state");
    let tmp = path.with_file_name(format!("{stem}.{pid}.{seq}.tmp"));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("création {} : {e}", tmp.display()))?;
        f.write_all(bytes).map_err(|e| format!("écriture {} : {e}", tmp.display()))?;
        f.sync_all().map_err(|e| format!("sync {} : {e}", tmp.display()))?;
    }
    if let Err(first_err) = std::fs::rename(&tmp, path) {
        #[cfg(windows)]
        {
            if replace_file_win(&tmp, path).is_ok() {
                return Ok(());
            }
        }
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("remplacement atomique {} : {first_err}", path.display()));
    }
    Ok(())
}

#[cfg(windows)]
fn replace_file_win(src: &Path, dst: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn MoveFileExW(lpExistingFileName: *const u16, lpNewFileName: *const u16, dwFlags: u32) -> i32;
    }
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    let s: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
    let d: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
    let ok = unsafe { MoveFileExW(s.as_ptr(), d.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
    if ok != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_save_increments_generation() {
        let dir = std::env::temp_dir().join(format!("ph-tune-state-v22-{}", std::process::id()));
        let path = dir.join("state.json");
        let mut st = TuneState {
            boot_id: "reg:100".into(),
            ..Default::default()
        };
        st.save_atomic(&path).unwrap();
        assert_eq!(st.generation, 1);
        st.boot_id = "reg:101".into();
        st.save_atomic(&path).unwrap();
        let reloaded = TuneState::load(&path).unwrap();
        assert_eq!(reloaded.generation, 2);
        assert_eq!(reloaded.boot_id, "reg:101");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
