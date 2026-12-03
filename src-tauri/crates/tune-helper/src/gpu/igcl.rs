//! Socle Intel Arc IGCL (`ControlLib.dll` chargée strictement depuis System32, I4).
//! Correctif I11 : exclut les iGPU Meteor Lake / Core Ultra (« Intel(R) Arc(TM) Graphics »)
//! et ne renvoie que les cartes dédiées Arc A/B ; `is_at_factory = None` (honnête : non mesuré).

use crate::gpu::{GpuSnapshot, GpuVendor};
use crate::win::load_system32_dll;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

pub fn is_discrete_intel_arc_name(desc: &str) -> bool {
    let low = desc.to_ascii_lowercase();
    if !low.contains("arc") || !low.contains("intel") {
        return false;
    }
    // Cartes dédiées : "Intel(R) Arc(TM) A770", "Intel(R) Arc(TM) B580", etc. (jamais "Arc(TM) Graphics" iGPU)
    low.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| {
        (tok.starts_with('a') || tok.starts_with('b'))
            && tok.len() >= 4
            && tok[1..].chars().all(|c| c.is_ascii_digit())
    })
}

pub fn detect_intel_arc_gpu() -> Result<GpuSnapshot, String> {
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    let class = hk
        .open_subkey_with_flags(
            r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}",
            KEY_READ,
        )
        .map_err(|_| "Classe Display inaccessible".to_string())?;

    for sub in class.enum_keys().flatten().filter(|k| k.len() == 4 && k.chars().all(|c| c.is_ascii_digit())) {
        let Ok(k) = class.open_subkey_with_flags(&sub, KEY_READ) else { continue };
        let desc: String = k.get_value("DriverDesc").unwrap_or_default();
        if is_discrete_intel_arc_name(&desc) {
            let ver: String = k.get_value("DriverVersion").unwrap_or_default();
            let pnp: String = k.get_value("MatchingDeviceId").unwrap_or_default();
            let igcl_present = load_system32_dll("ControlLib.dll").is_ok();
            return Ok(GpuSnapshot {
                vendor: GpuVendor::Intel,
                name: desc,
                pnp_id: pnp,
                driver_version: ver,
                total_vram_mb: 0,
                is_at_factory: None,
                tuning_supported: false,
                requires_admin_for_write: false,
                hardware_beta_required: true,
                beta_note: Some(if igcl_present {
                    "Intel Arc dédié détecté (ControlLib.dll présent) : lecture seule ; tuning en attente de validation bêta sur matériel Arc.".into()
                } else {
                    "Intel Arc dédié détecté (ControlLib.dll absent) : tuning en attente de validation bêta.".into()
                }),
                amd_ranges: None,
                amd_current: None,
                nvidia_ranges: None,
                nvidia_current: None,
            });
        }
    }
    Err("Aucun GPU dédié Intel Arc détecté".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_meteor_lake_igpu_and_matches_discrete_arc() {
        assert!(!is_discrete_intel_arc_name("Intel(R) Arc(TM) Graphics"));
        assert!(is_discrete_intel_arc_name("Intel(R) Arc(TM) A770 Graphics"));
        assert!(is_discrete_intel_arc_name("Intel(R) Arc(TM) B580 Graphics"));
    }
}
