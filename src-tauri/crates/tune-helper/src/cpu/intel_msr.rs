//! Backend natif CPU Intel (12e/13e/14e/Core Ultra) via PawnIO signé + module `IntelMSR.bin`.
//!
//! Politique de sécurité :
//! - `INTEL_PL_QUALIFIED = false` tant que la qualification terrain (`--qualify-cpu-soft`)
//!   n'a pas validé l'écriture MSR 0x610 + relecture + tenue face à DPTF/MCHBAR sur silicium Intel réel.
//! - Jamais de hausse au-dessus des limites d'origine lues côté matériel ; bit 63 (Lock) refusé en fail-closed.
//! - Relecture immédiate après écriture et restauration atomique de `raw_msr_610` en cas de divergence.

use crate::cpu::amd_smu::PawnHandle;
use crate::cpu::{CpuSnapshot, CpuVendor};
use tune_core::backup::IntelPlOrigin;
use tune_core::bounds::IntelPlTarget;

/// Porte de qualification matérielle Intel PL1/PL2 (`MSR 0x610`).
/// À passer à `true` après validation terrain via `--qualify-cpu-soft` sur plateforme Intel réelle.
pub const INTEL_PL_QUALIFIED: bool = false;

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

/// Encode de nouvelles limites PL1/PL2 dans `MSR 0x610` en préservant les bits d'activation,
/// de clamping et de fenêtres temporelles d'origine. Refuse tout MSR verrouillé (bit 63 = 1).
/// Lorsque `pl2_w` est égal au PL2 déjà présent dans `orig_msr_610`, le champ brut 15 bits de PL2
/// est conservé tel quel afin qu'aucun arrondi ne puisse jamais relever PL2.
pub fn encode_rapl_pl1_pl2_msr(
    orig_msr_610: u64,
    pl1_w: u32,
    pl2_w: u32,
    unit_w: f64,
) -> Result<u64, String> {
    if !unit_w.is_finite() || unit_w <= 0.0 {
        return Err(format!("Unité RAPL invalide ({unit_w})"));
    }
    if ((orig_msr_610 >> 63) & 1) != 0 {
        return Err("MSR 0x610 verrouillé par le BIOS (bit Lock = 1) : écriture impossible.".into());
    }
    let (orig_pl1_w, orig_pl2_w, _) = decode_pl1_pl2(orig_msr_610, unit_w);
    let raw_pl1 = if pl1_w == orig_pl1_w {
        orig_msr_610 & 0x7FFF
    } else {
        (pl1_w as f64 / unit_w).round() as u64
    };
    let raw_pl2 = if pl2_w == orig_pl2_w {
        (orig_msr_610 >> 32) & 0x7FFF
    } else {
        (pl2_w as f64 / unit_w).round() as u64
    };
    if raw_pl1 == 0 || raw_pl1 > 0x7FFF || raw_pl2 == 0 || raw_pl2 > 0x7FFF {
        return Err(format!(
            "Valeurs RAPL encodées hors champ 15 bits (raw_pl1={raw_pl1}, raw_pl2={raw_pl2})"
        ));
    }
    let preserve_mask = !((0x7FFFu64) | (0x7FFFu64 << 32) | (1u64 << 63));
    Ok((orig_msr_610 & preserve_mask) | (raw_pl1 & 0x7FFF) | ((raw_pl2 & 0x7FFF) << 32))
}

fn read_msr(pawn: &PawnHandle, msr: u64) -> Result<u64, String> {
    Ok(pawn.exec("ioctl_read_msr", &[msr], 1)?[0])
}

fn write_msr(pawn: &PawnHandle, msr: u64, val: u64) -> Result<(), String> {
    pawn.exec("ioctl_write_msr", &[msr, val], 0).map(drop)
}

/// Lit l'état complet RAPL PL1/PL2 + MSR brut 0x610 depuis le matériel via PawnIO signé.
pub fn read_intel_pl_origin() -> Result<(IntelPlOrigin, bool, f64), String> {
    let pawn = PawnHandle::open_with_module(INTEL_MSR_BIN, "IntelMSR")?;
    let unit_msr = read_msr(&pawn, MSR_RAPL_POWER_UNIT)?;
    let unit_w = decode_rapl_power_unit_watts(unit_msr);
    let raw_610 = read_msr(&pawn, MSR_PKG_POWER_LIMIT)?;
    let (pl1_w, pl2_w, locked) = decode_pl1_pl2(raw_610, unit_w);
    Ok((
        IntelPlOrigin {
            pl1_watts: pl1_w,
            pl2_watts: pl2_w,
            raw_msr_610: raw_610,
        },
        locked,
        unit_w,
    ))
}

pub fn read_intel_snapshot(name: &str, cores: u32) -> Result<CpuSnapshot, String> {
    let (origin, pl_locked, _) = read_intel_pl_origin()?;
    let hvci = crate::win::usb_net::read_hvci_enabled().unwrap_or(false);
    let writable = INTEL_PL_QUALIFIED && !pl_locked;

    let status_note = if pl_locked {
        format!(
            "Diagnostic Intel actif (PL1={} W / PL2={} W, verrou BIOS actif, HVCI={hvci}). Limites verrouillées par le BIOS : utilisez le guide BIOS.",
            origin.pl1_watts, origin.pl2_watts
        )
    } else if INTEL_PL_QUALIFIED {
        format!(
            "Intel RAPL prêt via PawnIO signé (PL1={} W / PL2={} W, HVCI={hvci}).",
            origin.pl1_watts, origin.pl2_watts
        )
    } else {
        format!(
            "Diagnostic Intel actif (PL1={} W / PL2={} W, verrou BIOS=false, HVCI={hvci}). Prêt pour qualification douce 1 clic (--qualify-cpu-soft) ; écriture normale fermée tant que non qualifiée.",
            origin.pl1_watts, origin.pl2_watts
        )
    };

    Ok(CpuSnapshot {
        vendor: CpuVendor::Intel,
        name: name.to_string(),
        physical_cores: cores,
        pawnio_ready: true,
        tuning_supported: writable,
        hardware_beta_required: !INTEL_PL_QUALIFIED,
        status_note,
        amd_codename: None,
        amd_co_offsets: None,
        intel_uvp_locked: Some(hvci),
        intel_pl_locked: Some(pl_locked),
        intel_pl1_watts: Some(origin.pl1_watts),
        intel_pl2_watts: Some(origin.pl2_watts),
    })
}

/// Applique PL1/PL2 sur `MSR 0x610` avec validation stricte contre l'origine matérielle,
/// relecture vérifiée et restauration automatique en cas de divergence.
pub fn apply_power_limits_with_override(
    target: &IntelPlTarget,
    origin_override: Option<&IntelPlOrigin>,
    allow_qualify: bool,
) -> Result<(String, IntelPlOrigin), String> {
    if !INTEL_PL_QUALIFIED && !allow_qualify {
        return Err(
            "Écriture Intel PL1/PL2 fermée par sécurité jusqu'à la qualification bêta (MSR 0x610) sur matériel Intel réel : lancez le test doux de qualification ou utilisez le guide BIOS."
                .into(),
        );
    }
    let pawn = PawnHandle::open_with_module(INTEL_MSR_BIN, "IntelMSR")?;
    let unit_msr = read_msr(&pawn, MSR_RAPL_POWER_UNIT)?;
    let unit_w = decode_rapl_power_unit_watts(unit_msr);
    let current_raw = read_msr(&pawn, MSR_PKG_POWER_LIMIT)?;
    let (cur_pl1, cur_pl2, locked) = decode_pl1_pl2(current_raw, unit_w);
    if locked {
        return Err("MSR 0x610 verrouillé par le BIOS (Lock = 1) : écriture PL1/PL2 impossible.".into());
    }

    let live_origin = IntelPlOrigin {
        pl1_watts: cur_pl1,
        pl2_watts: cur_pl2,
        raw_msr_610: current_raw,
    };
    let ref_origin = origin_override.unwrap_or(&live_origin);
    target.validate(ref_origin.pl1_watts, ref_origin.pl2_watts)?;

    let desired_msr = encode_rapl_pl1_pl2_msr(current_raw, target.pl1_watts, target.pl2_watts, unit_w)?;
    write_msr(&pawn, MSR_PKG_POWER_LIMIT, desired_msr)?;

    let rollback_and_verify = || -> String {
        match write_msr(&pawn, MSR_PKG_POWER_LIMIT, current_raw) {
            Ok(()) => match read_msr(&pawn, MSR_PKG_POWER_LIMIT) {
                Ok(rb) if rb == current_raw => "restauré et vérifié (MSR brut identique)".into(),
                Ok(rb) => format!("restauré mais relecture divergente (0x{rb:016X} != 0x{current_raw:016X})"),
                Err(e) => format!("restauré mais relecture impossible ({e})"),
            },
            Err(e) => format!("ÉCHEC écriture restauration ({e})"),
        }
    };

    let readback_raw = match read_msr(&pawn, MSR_PKG_POWER_LIMIT) {
        Ok(v) => v,
        Err(e) => {
            let rb = rollback_and_verify();
            return Err(format!("Relecture MSR 0x610 impossible après écriture ({e}) ; rollback : {rb}"));
        }
    };
    if readback_raw != desired_msr {
        let (rb_pl1, rb_pl2, _) = decode_pl1_pl2(readback_raw, unit_w);
        let rb = rollback_and_verify();
        return Err(format!(
            "Relecture MSR 0x610 divergente : attendu 0x{desired_msr:016X} ({}/{} W), relu 0x{readback_raw:016X} ({rb_pl1}/{rb_pl2} W) ; rollback : {rb}",
            target.pl1_watts, target.pl2_watts
        ));
    }
    let (rb_pl1, rb_pl2, _) = decode_pl1_pl2(readback_raw, unit_w);

    Ok((
        format!(
            "Intel RAPL appliqué et relu : PL1={rb_pl1} W / PL2={rb_pl2} W (origine {}/{} W)",
            ref_origin.pl1_watts, ref_origin.pl2_watts
        ),
        live_origin,
    ))
}

pub fn apply_power_limits(
    target: &IntelPlTarget,
    origin: Option<&IntelPlOrigin>,
) -> Result<(String, IntelPlOrigin), String> {
    apply_power_limits_with_override(target, origin, false)
}

/// Restaure exactement la valeur brute `raw_msr_610` d'origine (limites + bits enable/clamp/fenêtres) et vérifie la relecture.
pub fn restore_power_limits_raw_with_override(
    raw_msr_610: u64,
    allow_qualify: bool,
) -> Result<String, String> {
    if !INTEL_PL_QUALIFIED && !allow_qualify {
        return Err("Restauration MSR Intel fermée (mode lecture seule).".into());
    }
    if ((raw_msr_610 >> 63) & 1) != 0 {
        return Err("Valeur brute MSR 0x610 invalide (bit Lock = 1) : restauration refusée.".into());
    }
    let pawn = PawnHandle::open_with_module(INTEL_MSR_BIN, "IntelMSR")?;
    let unit_msr = read_msr(&pawn, MSR_RAPL_POWER_UNIT)?;
    let unit_w = decode_rapl_power_unit_watts(unit_msr);
    let cur = read_msr(&pawn, MSR_PKG_POWER_LIMIT)?;
    if ((cur >> 63) & 1) != 0 {
        return Err("MSR 0x610 verrouillé par le BIOS (Lock = 1) : impossible de restaurer sans redémarrage.".into());
    }

    write_msr(&pawn, MSR_PKG_POWER_LIMIT, raw_msr_610)?;
    let readback = read_msr(&pawn, MSR_PKG_POWER_LIMIT)?;
    if readback != raw_msr_610 {
        return Err(format!(
            "Relecture restauration MSR 0x610 divergente : attendu 0x{raw_msr_610:016X}, relu 0x{readback:016X}"
        ));
    }
    let (rb_pl1, rb_pl2, _) = decode_pl1_pl2(readback, unit_w);
    Ok(format!("Intel RAPL restauré et vérifié (MSR brut exact) : PL1={rb_pl1} W / PL2={rb_pl2} W"))
}

pub fn restore_power_limits_raw(raw_msr_610: u64) -> Result<String, String> {
    restore_power_limits_raw_with_override(raw_msr_610, false)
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

    #[test]
    fn rapl_encode_preserves_control_bits_and_rejects_locked() {
        let unit = decode_rapl_power_unit_watts(0x000A_0E03); // 1/8 W
        // Enable PL1 (bit 15), Clamp PL1 (bit 16), TimeWindow1 (0x6E << 17), Enable PL2 (bit 47)
        let control_bits = (1u64 << 15) | (1u64 << 16) | (0x6Eu64 << 17) | (1u64 << 47);
        let orig = control_bits | (125 * 8u64) | ((253 * 8u64) << 32);

        let encoded = encode_rapl_pl1_pl2_msr(orig, 95, 180, unit).unwrap();
        assert_eq!(decode_pl1_pl2(encoded, unit), (95, 180, false));
        // Tous les bits de contrôle et fenêtres temporelles doivent être strictement préservés
        let ctrl_mask = !((0x7FFFu64) | (0x7FFFu64 << 32));
        assert_eq!(encoded & ctrl_mask, orig & ctrl_mask);

        // Bit 63 (Lock) doit bloquer l'encodage en fail-closed
        let locked_orig = orig | (1u64 << 63);
        assert!(encode_rapl_pl1_pl2_msr(locked_orig, 95, 180, unit).is_err());

        // Quand PL2 est inchangé, son champ brut 15 bits (même fractionnaire, ex. 252.875 W -> 253 W) est conservé tel quel
        let frac_pl2_raw = 2023u64; // 252.875 W, s'arrondit à 253 W
        let orig_frac = control_bits | (125 * 8u64) | (frac_pl2_raw << 32);
        let enc_pl1_only = encode_rapl_pl1_pl2_msr(orig_frac, 115, 253, unit).unwrap();
        assert_eq!((enc_pl1_only >> 32) & 0x7FFF, frac_pl2_raw);
    }
}
