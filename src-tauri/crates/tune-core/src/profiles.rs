//! Profils GPU grand public (Silence-Éco, Équilibré, Performance) et comparatif scientifique contrôlé (I12, I13, I14).

use crate::bounds::{AmdGpuRanges, AmdGpuTarget, NvidiaGpuRanges, NvidiaGpuTarget};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GpuPresetId {
    SilenceEco,
    Balanced,
    Performance,
}

#[derive(Debug, Clone, Serialize)]
pub struct GpuPresetDescriptor {
    pub id: GpuPresetId,
    pub label: &'static str,
    pub badge: Option<&'static str>,
    pub description: &'static str,
    pub amd_target: AmdGpuTarget,
    pub nvidia_target: NvidiaGpuTarget,
}

/// Profils grand public strictement sans overclock ni surtension (I12, I13) :
/// - AMD RDNA 4 (offset mV) : sous-voltage conservateur + baisse de limite de puissance.
/// - NVIDIA : limite de puissance <= 100 % uniquement (`core_clock_offset_mhz = 0`, aucun overclock !).
pub fn build_gpu_presets(
    amd_ranges: Option<&AmdGpuRanges>,
    nv_ranges: Option<&NvidiaGpuRanges>,
) -> Vec<GpuPresetDescriptor> {
    let clamp_amd = |mv: i32, pwr: i32| -> AmdGpuTarget {
        let (v_min, p_min, is_off) = match amd_ranges {
            Some(r) => (r.voltage_mv.min.max(-200), r.power_pct.min.max(-30), r.voltage_is_offset_mv),
            None => (-200, -30, true),
        };
        AmdGpuTarget {
            voltage_offset_mv: if is_off { mv.clamp(v_min, 0) } else { 0 },
            power_limit_pct: pwr.clamp(p_min, 0),
            freq_offset_mhz: 0,
            vram_mhz: None,
        }
    };

    let clamp_nv = |pwr_pct: i32| -> NvidiaGpuTarget {
        let min_pct = nv_ranges
            .filter(|r| r.power_default_mw > 0)
            .map(|r| ((r.power_min_mw as u64 * 100) / r.power_default_mw as u64) as i32)
            .unwrap_or(50)
            .clamp(50, 100);
        NvidiaGpuTarget {
            power_limit_pct: pwr_pct.clamp(min_pct, 100),
            core_clock_offset_mhz: 0, // Jamais d'overclock non verrouillé (I12)
            max_locked_clock_mhz: None,
        }
    };

    vec![
        GpuPresetDescriptor {
            id: GpuPresetId::SilenceEco,
            label: "Silence-Éco",
            badge: None,
            description: "Préréglage fixe orienté silence, températures basses et longévité (-20 % puissance, sous-voltage modéré AMD). À valider par un test de stabilité.",
            amd_target: clamp_amd(-40, -20),
            nvidia_target: clamp_nv(75),
        },
        GpuPresetDescriptor {
            id: GpuPresetId::Balanced,
            label: "Équilibré",
            badge: Some("Recommandé"),
            description: "Préréglage fixe compromis rendement/silence (-15 % puissance, sous-voltage conservateur AMD). À valider avant toute activation au démarrage.",
            amd_target: clamp_amd(-60, -15),
            nvidia_target: clamp_nv(85),
        },
        GpuPresetDescriptor {
            id: GpuPresetId::Performance,
            label: "Performance",
            badge: None,
            description: "Préréglage fixe dans l'enveloppe thermique d'usine (puissance ≤ usine, sous-voltage AMD un peu plus poussé). Test de stabilité indispensable.",
            amd_target: clamp_amd(-75, -5),
            nvidia_target: clamp_nv(95),
        },
    ]
}

pub fn safe_undervolt_with_margin(last_passed_mv: i32, margin_mv: i32) -> i32 {
    let safe_margin = margin_mv.clamp(25, 60);
    (last_passed_mv + safe_margin).min(0)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LoadMetricsSummary {
    pub label: String,
    pub mode: String,
    pub fixed_iters: u32,
    pub duration_s: f64,
    pub is_factory_verified: bool,
    pub samples: usize,
    pub compute_batches: u64,
    pub compute_batches_per_s: f64,
    pub errors: u64,
    pub edge_avg_c: Option<f32>,
    pub edge_max_c: Option<f32>,
    pub hotspot_avg_c: Option<f32>,
    pub hotspot_max_c: Option<f32>,
    pub delta_max_c: Option<f32>,
    pub vram_max_c: Option<f32>,
    pub power_avg_w: Option<f32>,
    pub power_peak_w: Option<f32>,
    pub clock_avg_mhz: Option<f32>,
    pub fan_max_rpm: Option<u32>,
    pub voltage_avg_mv: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HonestComparison {
    pub comparable: bool,
    pub comparability_warning: Option<String>,
    pub baseline: LoadMetricsSummary,
    pub tuned: LoadMetricsSummary,
    pub delta_power_w: Option<f32>,
    pub delta_hotspot_max_c: Option<f32>,
    pub delta_edge_hotspot_c: Option<f32>,
    pub delta_clock_mhz: Option<f32>,
    pub delta_fan_rpm: Option<i32>,
    pub delta_throughput_pct: Option<f32>,
    pub honesty_note: String,
}

/// Compare deux passes en pleine charge en imposant mêmes `(mode, fixed_iters)` et débit normalisé (`lots/s`, I14).
pub fn compare_honestly(baseline: LoadMetricsSummary, tuned: LoadMetricsSummary) -> HonestComparison {
    let sub_opt = |a: Option<f32>, b: Option<f32>| match (a, b) {
        (Some(x), Some(y)) => Some(((y - x) * 10.0).round() / 10.0),
        _ => None,
    };

    let mut warnings = Vec::new();
    if !baseline.is_factory_verified {
        warnings.push("la passe de référence n'a pas été vérifiée aux réglages d'usine (IsAtFactory)");
    }
    if tuned.is_factory_verified {
        warnings.push("la passe « Profil » a été mesurée alors que le GPU était encore aux réglages d'usine (IsAtFactory=true)");
    }
    if baseline.mode != tuned.mode || baseline.fixed_iters != tuned.fixed_iters {
        warnings.push("mode ou nombre d'itérations différent entre les deux passes");
    }
    if (baseline.duration_s - tuned.duration_s).abs() > (baseline.duration_s * 0.15).max(3.0) {
        warnings.push("durée sensiblement différente entre les deux passes");
    }
    let comparable = warnings.is_empty();

    let delta_throughput_pct = if comparable && baseline.compute_batches_per_s > 0.0 {
        Some((((tuned.compute_batches_per_s - baseline.compute_batches_per_s) / baseline.compute_batches_per_s) * 1000.0).round() as f32 / 10.0)
    } else {
        None
    };
    let delta_fan_rpm = match (baseline.fan_max_rpm, tuned.fan_max_rpm) {
        (Some(a), Some(b)) => Some(b as i32 - a as i32),
        _ => None,
    };

    HonestComparison {
        comparable,
        comparability_warning: if warnings.is_empty() { None } else { Some(warnings.join(" ; ")) },
        delta_power_w: sub_opt(baseline.power_avg_w, tuned.power_avg_w),
        delta_hotspot_max_c: sub_opt(baseline.hotspot_max_c, tuned.hotspot_max_c),
        delta_edge_hotspot_c: sub_opt(baseline.delta_max_c, tuned.delta_max_c),
        delta_clock_mhz: sub_opt(baseline.clock_avg_mhz, tuned.clock_avg_mhz),
        delta_fan_rpm,
        delta_throughput_pct,
        honesty_note: "Comparaison normalisée en lots/s (charge identique à paramètres fixes, sondes relevées uniquement pendant la charge soutenue). Ces chiffres reflètent le comportement électrique, thermique et compute — pas une garantie de FPS dans tous les jeux.".into(),
        baseline,
        tuned,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounds::IntRange;

    #[test]
    fn all_presets_pass_strict_no_overclock_bounds() {
        let amd_r = AmdGpuRanges {
            voltage_mv: IntRange { min: -200, max: 0, step: 1 },
            power_pct: IntRange { min: -30, max: 10, step: 1 },
            freq_offset_mhz: IntRange { min: -500, max: 1000, step: 1 },
            vram_mhz: Some(IntRange { min: 2518, max: 3000, step: 1 }),
            vram_default_mhz: Some(2518),
            voltage_is_offset_mv: true,
        };
        let nv_r = NvidiaGpuRanges {
            power_min_mw: 150_000,
            power_default_mw: 300_000,
            power_max_mw: 350_000,
            driver_supports_clock_offsets: true,
        };
        for p in build_gpu_presets(Some(&amd_r), Some(&nv_r)) {
            assert!(p.amd_target.validate(Some(&amd_r)).is_ok());
            assert!(p.nvidia_target.validate(Some(&nv_r)).is_ok());
            assert_eq!(p.nvidia_target.core_clock_offset_mhz, 0);
        }
    }

    #[test]
    fn comparison_rejects_mismatched_iters_or_unverified_baseline() {
        let b = LoadMetricsSummary {
            mode: "gpu-compute".into(),
            fixed_iters: 2048,
            duration_s: 30.0,
            is_factory_verified: false,
            compute_batches_per_s: 50.0,
            power_avg_w: Some(325.4),
            ..Default::default()
        };
        let t = LoadMetricsSummary {
            mode: "gpu-compute".into(),
            fixed_iters: 2048,
            duration_s: 30.0,
            is_factory_verified: false,
            compute_batches_per_s: 52.0,
            power_avg_w: Some(282.1),
            ..Default::default()
        };
        let cmp = compare_honestly(b, t);
        assert!(!cmp.comparable);
        assert!(cmp.delta_throughput_pct.is_none());
        assert_eq!(cmp.delta_power_w, Some(-43.3));
    }
}
