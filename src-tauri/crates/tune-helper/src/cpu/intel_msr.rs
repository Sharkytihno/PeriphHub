//! Backend natif CPU Intel (12e/13e/14e/Core Ultra) via PawnIO signé + module `IntelMSR.bin`.
//!
//! Correctif C2 / B3 : mode **diagnostic lecture seule + guide BIOS** tant que la synchronisation
//! MCHBAR (offset 0x59A0) et la tenue face aux contrôleurs embarqués/DTT n'ont pas été qualifiées
//! sur matériel Intel réel. Aucune écriture MSR n'est ouverte avant bêta matérielle.

use crate::cpu::amd_smu::PawnHandle;
use crate::cpu::{CpuSnapshot, CpuVendor};
use tune_core::bounds::IntelPlTarget;

const INTEL_MSR_BIN: &[u8] = include_bytes!("../../resources/IntelMSR.bin");

const MSR_RAPL_POWER_UNIT: u64 = 0x606;
const MSR_PKG_POWER_LIMIT: u64 = 0x610;

pub fn decode_rapl_power_unit_watts(msr_606: u64) -> f64 {
    let pwr_bits = (msr_606 & 0xF) as u32;
    1.0 / (1u64 << pwr_bits) as f64
}

pub fn decode_pl1_pl2(msr_610: u64, unit_w: f64) -> (u32, u32, bool) {
    let raw_pl1 = (msr_610 & 0x7FFF) as f64;
    let raw_pl2 = ((msr_610 >> 32) & 0x7FFF) as f64;
    let locked = ((msr_610 >> 63) & 1) != 0;
    ((raw_pl1 * unit_w).round() as u32, (raw_pl2 * unit_w).round() as u32, locked)
}

fn read_msr(pawn: &PawnHandle, msr: u64) -> Result<u64, String> {
    Ok(pawn.exec("ioctl_read_msr", &[msr], 1)?[0])
}

pub fn read_intel_snapshot(name: &str, cores: u32) -> Result<CpuSnapshot, String> {
    let pawn = PawnHandle::open_with_module(INTEL_MSR_BIN, "IntelMSR")?;
    let unit_msr = read_msr(&pawn, MSR_RAPL_POWER_UNIT)?;
    let unit_w = decode_rapl_power_unit_watts(unit_msr);
    let pl_msr = read_msr(&pawn, MSR_PKG_POWER_LIMIT)?;
    let (pl1_w, pl2_w, pl_locked) = decode_pl1_pl2(pl_msr, unit_w);
    let hvci = crate::win::usb_net::read_hvci_enabled().unwrap_or(false);

    Ok(CpuSnapshot {
        vendor: CpuVendor::Intel,
        name: name.to_string(),
        physical_cores: cores,
        pawnio_ready: true,
        // Fermé à l'écriture en attendant la qualification MCHBAR + EC/DTT sur silicium Intel réel (C2).
        tuning_supported: false,
        hardware_beta_required: true,
        status_note: format!(
            "Diagnostic Intel actif (PL1={pl1_w} W / PL2={pl2_w} W, verrou BIOS={pl_locked}, HVCI={hvci}). Écriture MSR fermée tant que la synchronisation MCHBAR n'est pas qualifiée ; utilisez le guide BIOS personnalisé ci-dessous."
        ),
        amd_codename: None,
        amd_co_offsets: None,
        intel_uvp_locked: Some(hvci),
        intel_pl_locked: Some(pl_locked),
        intel_pl1_watts: Some(pl1_w),
        intel_pl2_watts: Some(pl2_w),
    })
}

pub fn apply_power_limits(_target: &IntelPlTarget) -> Result<String, String> {
    Err("Écriture Intel PL1/PL2 fermée par sécurité jusqu'à la qualification bêta (MSR + MCHBAR 0x59A0) sur matériel Intel réel : utilisez le guide BIOS.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rapl_pl1_pl2_decode_accurate() {
        let unit = decode_rapl_power_unit_watts(0x000A_0E03); // 1/8 W
        assert!((unit - 0.125).abs() < 1e-9);
        let orig = (253 * 8u64) << 32 | (125 * 8u64) | (1u64 << 15) | (1u64 << 47);
        assert_eq!(decode_pl1_pl2(orig, unit), (125, 253, false));
    }
}
