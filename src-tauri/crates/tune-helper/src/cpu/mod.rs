//! Backends CPU unifiés (AMD Ryzen SMU & Intel MSR via le pilote signé PawnIO uniquement).

pub mod amd_smu;
pub mod intel_msr;

use serde::{Deserialize, Serialize};
use tune_core::state::CpuProfileTarget;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CpuVendor {
    Amd,
    Intel,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuSnapshot {
    pub vendor: CpuVendor,
    pub name: String,
    pub physical_cores: u32,
    pub pawnio_ready: bool,
    pub tuning_supported: bool,
    pub hardware_beta_required: bool,
    pub status_note: String,
    // AMD Ryzen
    pub amd_codename: Option<String>,
    pub amd_co_offsets: Option<Vec<i32>>,
    // Intel
    pub intel_uvp_locked: Option<bool>,
    pub intel_pl_locked: Option<bool>,
    pub intel_pl1_watts: Option<u32>,
    pub intel_pl2_watts: Option<u32>,
}

pub fn detect_cpu_snapshot() -> CpuSnapshot {
    let name = crate::win::read_cpu_name();
    let cores = amd_smu::physical_cores().unwrap_or(0);
    let low = name.to_ascii_lowercase();

    if low.contains("amd") || low.contains("ryzen") {
        match amd_smu::read_amd_snapshot(&name, cores) {
            Ok(s) => s,
            Err(e) => CpuSnapshot {
                vendor: CpuVendor::Amd,
                name,
                physical_cores: cores,
                pawnio_ready: false,
                tuning_supported: false,
                hardware_beta_required: false,
                status_note: e,
                amd_codename: None,
                amd_co_offsets: None,
                intel_uvp_locked: None,
                intel_pl_locked: None,
                intel_pl1_watts: None,
                intel_pl2_watts: None,
            },
        }
    } else if low.contains("intel") {
        match intel_msr::read_intel_snapshot(&name, cores) {
            Ok(s) => s,
            Err(e) => CpuSnapshot {
                vendor: CpuVendor::Intel,
                name,
                physical_cores: cores,
                pawnio_ready: false,
                tuning_supported: false,
                hardware_beta_required: true,
                status_note: e,
                amd_codename: None,
                amd_co_offsets: None,
                intel_uvp_locked: None,
                intel_pl_locked: None,
                intel_pl1_watts: None,
                intel_pl2_watts: None,
            },
        }
    } else {
        CpuSnapshot {
            vendor: CpuVendor::Other,
            name,
            physical_cores: cores,
            pawnio_ready: false,
            tuning_supported: false,
            hardware_beta_required: false,
            status_note: "Architecture CPU non prise en charge pour le tuning.".into(),
            amd_codename: None,
            amd_co_offsets: None,
            intel_uvp_locked: None,
            intel_pl_locked: None,
            intel_pl1_watts: None,
            intel_pl2_watts: None,
        }
    }
}

pub fn apply_cpu_target(target: &CpuProfileTarget) -> Result<(String, Option<Vec<i32>>), String> {
    match target {
        CpuProfileTarget::AmdCo { target, .. } => {
            let (msg, before) = amd_smu::apply_co_offsets(target)?;
            Ok((msg, Some(before)))
        }
        CpuProfileTarget::IntelPl { target, origin_pl1_w, origin_pl2_w } => {
            let orig = (*origin_pl1_w > 0 && *origin_pl2_w > 0).then_some(tune_core::backup::IntelPlOrigin {
                pl1_watts: *origin_pl1_w,
                pl2_watts: *origin_pl2_w,
                raw_msr_610: 0,
            });
            let (msg, _) = intel_msr::apply_power_limits(target, orig.as_ref())?;
            Ok((msg, None))
        }
    }
}

pub fn rollback_cpu_target(target: &CpuProfileTarget) -> Result<String, String> {
    match target {
        CpuProfileTarget::AmdCo { bios_default, .. } => {
            if bios_default.is_empty() {
                return Err("aucune origine CO enregistrée : redémarrez le PC pour rétablir automatiquement les valeurs du BIOS".into());
            }
            let t = tune_core::bounds::AmdCoTarget {
                per_core: bios_default.clone(),
            };
            let (msg, _) = amd_smu::apply_co_offsets(&t)?;
            Ok(msg)
        }
        CpuProfileTarget::IntelPl { .. } => {
            Err("restauration Intel PL1/PL2 nécessite raw_msr_610 depuis backup-machine.json".into())
        }
    }
}
