//! Sauvegarde d'origine incrémentale non-destructive liée au matériel pour le rollback 1 clic (I1, C2).
//!
//! Règles d'or :
//! - Ne jamais écraser la valeur d'origine initiale enregistrée pour une clé.
//! - Journaliser précisément quels composants PeriphHub a réellement modifiés (ex. `modified_gpu_pnp_id`)
//!   afin que le rollback 1 clic ne touche JAMAIS un profil tiers non géré par PeriphHub.

use crate::state::write_atomic;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DisplayOrigin {
    pub device_name: String,
    pub monitor_name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub freesync_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UsbEpmOrigin {
    pub reg_path: String,
    pub vid_pid: String,
    pub original_value: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MouseAccelOrigin {
    pub threshold1: i32,
    pub threshold2: i32,
    pub speed: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IntelPlOrigin {
    pub pl1_watts: u32,
    pub pl2_watts: u32,
    pub raw_msr_610: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct OriginalBackup {
    pub created_at: String,
    pub cpu_identity: String,
    pub cpu_co_bios: Option<Vec<i32>>,
    /// BootId dans lequel PeriphHub a écrit le CO (N5 : jamais de restauration aveugle après redémarrage).
    #[serde(default)]
    pub cpu_co_written_boot_id: String,
    pub intel_pl: Option<IntelPlOrigin>,
    /// BootId dans lequel PeriphHub a écrit MSR 0x610 Intel PL1/PL2.
    #[serde(default)]
    pub intel_pl_written_boot_id: String,
    /// PnP ID du GPU effectivement modifié par PeriphHub (vide = PeriphHub n'a touché aucun GPU -> rollback ne touche aucun GPU !).
    #[serde(default)]
    pub modified_gpu_pnp_id: String,
    #[serde(default)]
    pub modified_gpu_vendor: String,
    pub displays: Vec<DisplayOrigin>,
    pub usb_epm: Vec<UsbEpmOrigin>,
    pub mouse_accel: Option<MouseAccelOrigin>,
}

impl OriginalBackup {
    /// Parse un JSON de sauvegarde en mode strict (sans masquer la corruption).
    pub fn parse_strict(raw: &str) -> Result<Self, String> {
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        serde_json::from_str::<Self>(raw).map_err(|e| format!("sauvegarde corrompue : {e}"))
    }

    /// Lecture stricte (I1/I2/N5) : traite UNIQUEMENT `ErrorKind::NotFound` comme une absence (`Ok(None)`),
    /// toute erreur d'E/S ou de JSON corrompu remonte en `Err`.
    pub fn load_strict(path: &Path) -> Result<Option<Self>, String> {
        let raw = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("lecture {} : {e}", path.display())),
        };
        Self::parse_strict(&raw)
            .map(Some)
            .map_err(|e| format!("{} ({})", e, path.display()))
    }

    /// Charge une sauvegarde existante ou en initialise une neuve UNIQUEMENT si le fichier est absent (`NotFound`).
    /// Ne masque JAMAIS un fichier corrompu ou illisible (correctif GPT critique N5/N6).
    pub fn load_or_init_strict(path: &Path, now_iso: &str) -> Result<Self, String> {
        Ok(match Self::load_strict(path)? {
            Some(b) => b,
            None => Self {
                created_at: now_iso.to_string(),
                ..Default::default()
            },
        })
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| format!("sérialisation sauvegarde : {e}"))?;
        write_atomic(path, text.as_bytes())
    }

    pub fn record_cpu_co_if_absent(&mut self, cpu_id: &str, offsets: Vec<i32>, boot_id: &str) {
        if self.cpu_co_bios.is_none() || (!self.cpu_identity.is_empty() && self.cpu_identity != cpu_id) {
            self.cpu_identity = cpu_id.to_string();
            self.cpu_co_bios = Some(offsets);
        }
        self.cpu_co_written_boot_id = boot_id.to_string();
    }

    /// Met à jour l'origine CO BIOS lors d'une reconfiguration explicite sur un NOUVEAU démarrage
    /// (`cpu_co_written_boot_id != boot_id`, donc le CO lu dans le SMU est garanti provenir du BIOS).
    pub fn update_cpu_co_origin_for_new_boot(&mut self, cpu_id: &str, offsets: Vec<i32>, boot_id: &str) {
        self.cpu_identity = cpu_id.to_string();
        self.cpu_co_bios = Some(offsets);
        self.cpu_co_written_boot_id = boot_id.to_string();
    }

    pub fn clear_cpu_co_origin(&mut self) {
        self.cpu_co_bios = None;
        self.cpu_co_written_boot_id.clear();
    }

    pub fn update_intel_pl_origin_for_new_boot(&mut self, cpu_id: &str, origin: IntelPlOrigin, boot_id: &str) {
        self.cpu_identity = cpu_id.to_string();
        self.intel_pl = Some(origin);
        self.intel_pl_written_boot_id = boot_id.to_string();
    }

    pub fn clear_intel_pl_origin(&mut self) {
        self.intel_pl = None;
        self.intel_pl_written_boot_id.clear();
    }

    pub fn record_gpu_modified(&mut self, vendor: &str, pnp_id: &str) {
        self.modified_gpu_vendor = vendor.to_string();
        self.modified_gpu_pnp_id = pnp_id.to_string();
    }

    pub fn clear_gpu_modified(&mut self) {
        self.modified_gpu_vendor.clear();
        self.modified_gpu_pnp_id.clear();
    }

    pub fn record_display_if_absent(&mut self, d: DisplayOrigin) {
        if !self.displays.iter().any(|x| x.device_name == d.device_name) {
            self.displays.push(d);
        }
    }

    pub fn record_usb_epm_if_absent(&mut self, entries: Vec<UsbEpmOrigin>) {
        for e in entries {
            if !self.usb_epm.iter().any(|x| x.reg_path.eq_ignore_ascii_case(&e.reg_path)) {
                self.usb_epm.push(e);
            }
        }
    }

    pub fn record_mouse_accel_if_absent(&mut self, m: MouseAccelOrigin) {
        if self.mouse_accel.is_none() {
            self.mouse_accel = Some(m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_preserves_origin_and_tracks_gpu_pnp_ownership() {
        let mut b = OriginalBackup::default();
        assert!(b.modified_gpu_pnp_id.is_empty());
        b.record_cpu_co_if_absent("AMD Ryzen 9000 Test CPU", vec![-15; 8], "reg:100");
        b.record_cpu_co_if_absent("AMD Ryzen 9000 Test CPU", vec![-25; 8], "reg:100");
        assert_eq!(b.cpu_co_bios, Some(vec![-15; 8]));
        assert_eq!(b.cpu_co_written_boot_id, "reg:100");
        b.record_gpu_modified("amd", "PCI\\VEN_1002&DEV_7550");
        assert_eq!(b.modified_gpu_pnp_id, "PCI\\VEN_1002&DEV_7550");
        b.clear_gpu_modified();
        assert!(b.modified_gpu_pnp_id.is_empty());
        b.clear_cpu_co_origin();
        assert!(b.cpu_co_bios.is_none());
    }

    #[test]
    fn parse_strict_rejects_corrupt_json_instead_of_resetting() {
        assert!(OriginalBackup::parse_strict("{not valid json").is_err());
        assert!(OriginalBackup::parse_strict("").is_err());
        let ok = OriginalBackup::parse_strict(r#"{"created_at":"2026-12-04T00:00:00Z","cpu_identity":"Zen5","cpu_co_bios":[-15],"cpu_co_written_boot_id":"reg:42","intel_pl":null,"displays":[],"usb_epm":[],"mouse_accel":null}"#);
        assert!(ok.is_ok());
    }

    #[test]
    fn new_boot_recaptures_cpu_co_origin_while_same_boot_preserves_it() {
        let mut b = OriginalBackup::default();
        b.update_cpu_co_origin_for_new_boot("Zen5-8C", vec![-15; 8], "reg:100");
        assert_eq!(b.cpu_co_bios, Some(vec![-15; 8]));
        assert_eq!(b.cpu_co_written_boot_id, "reg:100");
        // Même boot : record_cpu_co_if_absent préserve l'origine initiale (-15)
        b.record_cpu_co_if_absent("Zen5-8C", vec![-25; 8], "reg:100");
        assert_eq!(b.cpu_co_bios, Some(vec![-15; 8]));
        // Nouveau boot après modif manuelle du BIOS à 0 : update_cpu_co_origin_for_new_boot recapture 0
        b.update_cpu_co_origin_for_new_boot("Zen5-8C", vec![0; 8], "reg:101");
        assert_eq!(b.cpu_co_bios, Some(vec![0; 8]));
        assert_eq!(b.cpu_co_written_boot_id, "reg:101");
    }
}
