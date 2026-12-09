//! Bornes dures inviolables pour le tuning GPU et CPU + liste noire des composants protégés.
//!
//! Règles absolues :
//! - JAMAIS de tension positive, JAMAIS de limite de puissance positive (> usine).
//! - JAMAIS d'overclock non verrouillé sur NVIDIA (I12) : offset positif refusé sans plafond d'horloge sûr.
//! - Origine Intel obligatoire (> 0) : une origine nulle ou inconnue bloque TOUTE écriture (C2).
//! - Liste noire par jeton exact (pas de faux positif « Patriot » / « riot »).

use serde::{Deserialize, Serialize};

// Bornes dures AMD GPU (ADLX RDNA 4 offset)
pub const AMD_GPU_MIN_VOLTAGE_MV: i32 = -200;
pub const AMD_GPU_MAX_VOLTAGE_MV: i32 = 0;
pub const AMD_GPU_MIN_POWER_PCT: i32 = -30;
pub const AMD_GPU_MAX_POWER_PCT: i32 = 0;
pub const AMD_GPU_MIN_FREQ_OFFSET_MHZ: i32 = -500;
pub const AMD_GPU_MAX_FREQ_OFFSET_MHZ: i32 = 0;

// Bornes dures NVIDIA GPU (NVML)
pub const NV_GPU_MIN_POWER_PCT: i32 = 50;
pub const NV_GPU_MAX_POWER_PCT: i32 = 100;
pub const NV_GPU_MIN_CLOCK_OFFSET_MHZ: i32 = -200;
pub const NV_GPU_MAX_CLOCK_OFFSET_MHZ: i32 = 0; // Politique sans overclock (I12)

// Bornes dures CPU AMD (Curve Optimizer SMU)
pub const AMD_CO_MIN: i32 = -50;
pub const AMD_CO_MAX: i32 = 0;
pub const AMD_MAX_CORES: u32 = 64;

// Bornes dures CPU Intel (PL1/PL2)
pub const INTEL_MIN_POWER_LIMIT_W: u32 = 15;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct IntRange {
    pub min: i32,
    pub max: i32,
    pub step: i32,
}

impl IntRange {
    pub fn contains(self, v: i32) -> bool {
        v >= self.min && v <= self.max
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AmdGpuRanges {
    pub voltage_mv: IntRange,
    pub power_pct: IntRange,
    pub freq_offset_mhz: IntRange,
    pub vram_mhz: Option<IntRange>,
    pub vram_default_mhz: Option<i32>,
    /// `true` uniquement si ADLX expose une plage de décalage négative (`min < 0 && max <= 0`, ex. RDNA 4).
    /// Sur RDNA 2/3, ADLX expose une tension absolue (`min > 0`) : non écrit tant que non qualifié (I16).
    #[serde(default)]
    pub voltage_is_offset_mv: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AmdGpuTarget {
    pub voltage_offset_mv: i32,
    pub power_limit_pct: i32,
    pub freq_offset_mhz: i32,
    pub vram_mhz: Option<i32>,
}

impl AmdGpuTarget {
    pub fn factory() -> Self {
        Self {
            voltage_offset_mv: 0,
            power_limit_pct: 0,
            freq_offset_mhz: 0,
            vram_mhz: None,
        }
    }

    pub fn validate(&self, hw_ranges: Option<&AmdGpuRanges>) -> Result<(), String> {
        self.validate_with_mode(hw_ranges, false)
    }

    /// Valide une cible GPU AMD. Lorsque `allow_absolute_voltage == true` (RDNA 2/3 qualifié ou
    /// micro-test `--qualify-gpu-soft`), accepte une tension absolue (`voltage_offset_mv <= 0`
    /// appliqué sous `voltage_mv.max`) et impose `freq_offset_mhz == 0` (horloge absolue non touchée).
    pub fn validate_with_mode(
        &self,
        hw_ranges: Option<&AmdGpuRanges>,
        allow_absolute_voltage: bool,
    ) -> Result<(), String> {
        if !(AMD_GPU_MIN_VOLTAGE_MV..=AMD_GPU_MAX_VOLTAGE_MV).contains(&self.voltage_offset_mv) {
            return Err(format!(
                "Décalage de tension GPU AMD {} mV refusé (bornes sûres : {}..={} mV, jamais positif)",
                self.voltage_offset_mv, AMD_GPU_MIN_VOLTAGE_MV, AMD_GPU_MAX_VOLTAGE_MV
            ));
        }
        if !(AMD_GPU_MIN_POWER_PCT..=AMD_GPU_MAX_POWER_PCT).contains(&self.power_limit_pct) {
            return Err(format!(
                "Limite de puissance GPU AMD {} % refusée (bornes sûres : {}..={} %, jamais positive)",
                self.power_limit_pct, AMD_GPU_MIN_POWER_PCT, AMD_GPU_MAX_POWER_PCT
            ));
        }
        if !(AMD_GPU_MIN_FREQ_OFFSET_MHZ..=AMD_GPU_MAX_FREQ_OFFSET_MHZ).contains(&self.freq_offset_mhz) {
            return Err(format!(
                "Décalage fréquence GPU AMD {} MHz refusé (bornes sûres : {}..={} MHz, jamais positif)",
                self.freq_offset_mhz, AMD_GPU_MIN_FREQ_OFFSET_MHZ, AMD_GPU_MAX_FREQ_OFFSET_MHZ
            ));
        }
        if let Some(r) = hw_ranges {
            if !r.voltage_is_offset_mv {
                if !allow_absolute_voltage {
                    return Err(format!(
                        "Ce GPU AMD expose une tension absolue ({}..={} mV, ex. RDNA 2/3) et non un décalage : toute écriture ADLX est bloquée en attente de qualification bêta.",
                        r.voltage_mv.min, r.voltage_mv.max
                    ));
                }
                if self.freq_offset_mhz != 0 {
                    return Err(
                        "Sur GPU AMD à tension/fréquence absolue (RDNA 2/3), le décalage fréquence doit rester à 0."
                            .into(),
                    );
                }
                if let Some(abs_mv) = self.effective_adlx_voltage_mv(r, Some(r.voltage_mv.max))? {
                    if !r.voltage_mv.contains(abs_mv) || abs_mv > r.voltage_mv.max {
                        return Err(format!(
                            "Tension absolue calculée {abs_mv} mV hors plage ADLX ({}..={} mV)",
                            r.voltage_mv.min, r.voltage_mv.max
                        ));
                    }
                }
            } else {
                if !r.voltage_mv.contains(self.voltage_offset_mv) {
                    return Err(format!(
                        "Tension {} mV hors plage matérielle ADLX ({}..={})",
                        self.voltage_offset_mv, r.voltage_mv.min, r.voltage_mv.max
                    ));
                }
                if !r.freq_offset_mhz.contains(self.freq_offset_mhz) {
                    return Err(format!(
                        "Fréquence {} MHz hors plage matérielle ADLX ({}..={})",
                        self.freq_offset_mhz, r.freq_offset_mhz.min, r.freq_offset_mhz.max
                    ));
                }
            }
            if !r.power_pct.contains(self.power_limit_pct) {
                return Err(format!(
                    "Puissance {} % hors plage matérielle ADLX ({}..={})",
                    self.power_limit_pct, r.power_pct.min, r.power_pct.max
                ));
            }
            if let Some(vram) = self.vram_mhz {
                let vr = r.vram_mhz.ok_or("Réglage VRAM non exposé par le pilote")?;
                let cap = r.vram_default_mhz.unwrap_or(vr.min).min(vr.max);
                if vram < vr.min || vram > cap {
                    return Err(format!(
                        "Fréquence VRAM {} MHz refusée (plage sûre sans overclock : {}..={} MHz)",
                        vram, vr.min, cap
                    ));
                }
            }
        }
        Ok(())
    }

    /// Calcule la valeur à passer à `IADLXManualGraphicsTuning2::SetGPUVoltage`.
    /// - En mode offset (RDNA 4) : `Some(self.voltage_offset_mv)`.
    /// - En mode absolu (RDNA 2/3) : `None` si `voltage_offset_mv == 0` (ne touche pas à la tension usine),
    ///   sinon part STRICTEMENT de `factory_voltage_mv` (plafonné par `ranges.voltage_mv.max`) afin de
    ///   ne JAMAIS dépasser la tension d'usine même si le pilote expose une plage max supérieure.
    pub fn effective_adlx_voltage_mv(
        &self,
        ranges: &AmdGpuRanges,
        factory_voltage_mv: Option<i32>,
    ) -> Result<Option<i32>, String> {
        if ranges.voltage_is_offset_mv {
            return Ok(Some(self.voltage_offset_mv));
        }
        if self.voltage_offset_mv == 0 {
            return Ok(None);
        }
        let base_mv = factory_voltage_mv
            .filter(|&v| ranges.voltage_mv.contains(v))
            .ok_or_else(|| {
                "Tension d'usine absolue inconnue : sous-voltage absolu refusé en fail-closed.".to_string()
            })?
            .min(ranges.voltage_mv.max);
        let abs_mv = base_mv.saturating_add(self.voltage_offset_mv);
        if !ranges.voltage_mv.contains(abs_mv) || abs_mv >= base_mv {
            return Err(format!(
                "Tension absolue calculée {abs_mv} mV refusée (usine {base_mv} mV, plage ADLX {}..={} mV)",
                ranges.voltage_mv.min, ranges.voltage_mv.max
            ));
        }
        Ok(Some(abs_mv))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NvidiaGpuRanges {
    pub power_min_mw: u32,
    pub power_default_mw: u32,
    pub power_max_mw: u32,
    pub driver_supports_clock_offsets: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NvidiaGpuTarget {
    /// Pourcentage par rapport à la limite par défaut constructeur (50..=100 %, JAMAIS > 100 %).
    pub power_limit_pct: i32,
    /// Décalage fréquence (`<= 0 MHz` uniquement tant que les courbes V/F verrouillées ne sont pas qualifiées sur matériel NVIDIA).
    pub core_clock_offset_mhz: i32,
    pub max_locked_clock_mhz: Option<u32>,
}

impl NvidiaGpuTarget {
    pub fn factory() -> Self {
        Self {
            power_limit_pct: 100,
            core_clock_offset_mhz: 0,
            max_locked_clock_mhz: None,
        }
    }

    pub fn target_power_mw(&self, ranges: &NvidiaGpuRanges) -> Result<u32, String> {
        self.validate(Some(ranges))?;
        let raw = ((ranges.power_default_mw as u64) * (self.power_limit_pct as u64) / 100) as u32;
        Ok(raw.clamp(ranges.power_min_mw, ranges.power_default_mw))
    }

    pub fn validate(&self, hw_ranges: Option<&NvidiaGpuRanges>) -> Result<(), String> {
        if !(NV_GPU_MIN_POWER_PCT..=NV_GPU_MAX_POWER_PCT).contains(&self.power_limit_pct) {
            return Err(format!(
                "Limite de puissance GPU NVIDIA {} % refusée (bornes sûres : {}..={} %, jamais > 100 %)",
                self.power_limit_pct, NV_GPU_MIN_POWER_PCT, NV_GPU_MAX_POWER_PCT
            ));
        }
        if !(NV_GPU_MIN_CLOCK_OFFSET_MHZ..=NV_GPU_MAX_CLOCK_OFFSET_MHZ).contains(&self.core_clock_offset_mhz) {
            return Err(format!(
                "Décalage horloge NVIDIA {} MHz refusé (bornes sûres sans overclock : {}..={} MHz)",
                self.core_clock_offset_mhz, NV_GPU_MIN_CLOCK_OFFSET_MHZ, NV_GPU_MAX_CLOCK_OFFSET_MHZ
            ));
        }
        if let Some(lock) = self.max_locked_clock_mhz {
            if !(600..=3500).contains(&lock) {
                return Err(format!("Plafond d'horloge NVIDIA {lock} MHz hors bornes sûres (600..=3500 MHz)"));
            }
        }
        if let Some(r) = hw_ranges {
            if r.power_default_mw == 0 || r.power_min_mw > r.power_default_mw {
                return Err("Plage de puissance NVML invalide".into());
            }
            if self.core_clock_offset_mhz != 0 && !r.driver_supports_clock_offsets {
                return Err("Le pilote NVIDIA installé ne supporte pas nvmlDeviceSetClockOffsets".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AmdCoTarget {
    pub per_core: Vec<i32>,
}

impl AmdCoTarget {
    pub fn validate(&self, physical_cores: u32) -> Result<(), String> {
        if physical_cores == 0 || physical_cores > AMD_MAX_CORES {
            return Err(format!("Nombre de cœurs physiques invalide : {physical_cores}"));
        }
        if self.per_core.len() != physical_cores as usize {
            return Err(format!(
                "Nombre d'offsets CO ({}) différent du nombre de cœurs physiques ({physical_cores})",
                self.per_core.len()
            ));
        }
        for (i, &v) in self.per_core.iter().enumerate() {
            if !(AMD_CO_MIN..=AMD_CO_MAX).contains(&v) {
                return Err(format!(
                    "Curve Optimizer cœur {i} = {v} refusé (bornes sûres : {AMD_CO_MIN}..={AMD_CO_MAX}, jamais positif)"
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IntelPlTarget {
    pub pl1_watts: u32,
    pub pl2_watts: u32,
}

impl IntelPlTarget {
    /// Valide que PL1/PL2 restent strictement <= aux limites d'origine lues côté matériel.
    /// Correctif C2 : une origine nulle ou invalide (< 15 W) bloque TOUTE écriture (fail-closed).
    pub fn validate(&self, origin_pl1_w: u32, origin_pl2_w: u32) -> Result<(), String> {
        if origin_pl1_w < INTEL_MIN_POWER_LIMIT_W || origin_pl2_w < INTEL_MIN_POWER_LIMIT_W {
            return Err(format!(
                "Origine matérielle Intel PL invalide (PL1={origin_pl1_w} W, PL2={origin_pl2_w} W) : écriture bloquée."
            ));
        }
        if self.pl1_watts < INTEL_MIN_POWER_LIMIT_W || self.pl2_watts < INTEL_MIN_POWER_LIMIT_W {
            return Err(format!(
                "Limites Intel PL1={} W / PL2={} W sous le minimum sûr ({INTEL_MIN_POWER_LIMIT_W} W)",
                self.pl1_watts, self.pl2_watts
            ));
        }
        if self.pl1_watts > self.pl2_watts {
            return Err(format!("PL1 ({} W) ne peut pas dépasser PL2 ({} W)", self.pl1_watts, self.pl2_watts));
        }
        if self.pl1_watts > origin_pl1_w {
            return Err(format!("PL1 ({} W) refusé : dépasse l'origine matérielle ({origin_pl1_w} W)", self.pl1_watts));
        }
        if self.pl2_watts > origin_pl2_w {
            return Err(format!("PL2 ({} W) refusé : dépasse l'origine matérielle ({origin_pl2_w} W)", self.pl2_watts));
        }
        Ok(())
    }
}

/// Liste noire absolue par jeton exact (évite le faux positif « Patriot » contenant « riot »).
const PROTECTED_EXACT_TOKENS: &[&str] = &[
    "vgk",
    "vgc",
    "vanguard",
    "valorant",
    "riot",
    "riotclientservices",
    "beservice",
    "battleye",
    "easyanticheat",
    "eac",
    "rt640x64",
    "hvci",
    "deviceguard",
    "hypervisor",
];

pub fn is_protected_component(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|tok| !tok.is_empty())
        .any(|tok| PROTECTED_EXACT_TOKENS.contains(&tok))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amd_gpu_blocks_positive_values_and_rdna2_3_absolute_voltage() {
        assert!(AmdGpuTarget { voltage_offset_mv: 1, power_limit_pct: 0, freq_offset_mhz: 0, vram_mhz: None }.validate(None).is_err());
        assert!(AmdGpuTarget { voltage_offset_mv: -80, power_limit_pct: 1, freq_offset_mhz: 0, vram_mhz: None }.validate(None).is_err());
        let rdna3_abs = AmdGpuRanges {
            voltage_mv: IntRange { min: 700, max: 1150, step: 1 },
            power_pct: IntRange { min: -10, max: 15, step: 1 },
            freq_offset_mhz: IntRange { min: 500, max: 3000, step: 1 },
            vram_mhz: None,
            vram_default_mhz: None,
            voltage_is_offset_mv: false,
        };
        assert!(AmdGpuTarget { voltage_offset_mv: -50, power_limit_pct: -10, freq_offset_mhz: 0, vram_mhz: None }.validate(Some(&rdna3_abs)).is_err());
        assert!(AmdGpuTarget { voltage_offset_mv: 0, power_limit_pct: -10, freq_offset_mhz: 0, vram_mhz: None }.validate(Some(&rdna3_abs)).is_err());

        // En mode absolu qualifié / --qualify-gpu-soft : puissance seule ou sous-voltage sûr sous tension usine accepté
        let soft_pwr = AmdGpuTarget { voltage_offset_mv: 0, power_limit_pct: -5, freq_offset_mhz: 0, vram_mhz: None };
        assert!(soft_pwr.validate_with_mode(Some(&rdna3_abs), true).is_ok());
        assert_eq!(soft_pwr.effective_adlx_voltage_mv(&rdna3_abs, None).unwrap(), None);

        let uv_rdna3 = AmdGpuTarget { voltage_offset_mv: -50, power_limit_pct: -10, freq_offset_mhz: 0, vram_mhz: None };
        assert!(uv_rdna3.validate_with_mode(Some(&rdna3_abs), true).is_ok());
        // Part de la tension d'usine réelle (1100 mV) même si range.max vaut 1150 mV
        assert_eq!(uv_rdna3.effective_adlx_voltage_mv(&rdna3_abs, Some(1100)).unwrap(), Some(1050));
        assert!(uv_rdna3.effective_adlx_voltage_mv(&rdna3_abs, None).is_err());

        assert!(AmdGpuTarget { voltage_offset_mv: -50, power_limit_pct: -10, freq_offset_mhz: -100, vram_mhz: None }.validate_with_mode(Some(&rdna3_abs), true).is_err());
    }

    #[test]
    fn nvidia_rejects_positive_overclock_and_power_above_100() {
        let r = NvidiaGpuRanges {
            power_min_mw: 150_000,
            power_default_mw: 300_000,
            power_max_mw: 360_000,
            driver_supports_clock_offsets: true,
        };
        assert!(NvidiaGpuTarget { power_limit_pct: 105, core_clock_offset_mhz: 0, max_locked_clock_mhz: None }.validate(Some(&r)).is_err());
        assert!(NvidiaGpuTarget { power_limit_pct: 85, core_clock_offset_mhz: 90, max_locked_clock_mhz: None }.validate(Some(&r)).is_err());
        let ok = NvidiaGpuTarget { power_limit_pct: 85, core_clock_offset_mhz: 0, max_locked_clock_mhz: None };
        assert_eq!(ok.target_power_mw(&r).unwrap(), 255_000);
    }

    #[test]
    fn intel_zero_origin_is_strictly_blocked_c2() {
        assert!(IntelPlTarget { pl1_watts: 125, pl2_watts: 180 }.validate(0, 253).is_err());
        assert!(IntelPlTarget { pl1_watts: 125, pl2_watts: 180 }.validate(125, 0).is_err());
        assert!(IntelPlTarget { pl1_watts: 100, pl2_watts: 160 }.validate(125, 253).is_ok());
    }

    #[test]
    fn protected_components_uses_exact_tokens_not_substrings() {
        for p in ["vgk", "Vanguard", "VALORANT-Win64-Shipping", "BEService", "EasyAntiCheat_EOS", "rt640x64.sys", "HVCI"] {
            assert!(is_protected_component(p), "should protect {p}");
        }
        assert!(!is_protected_component("Patriot Viper DDR5"), "Patriot must NOT match 'riot'");
        assert!(!is_protected_component("PeriphHub-Tune-Logon"));
    }
}
