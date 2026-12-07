//! Backends GPU unifiés (AMD ADLX, NVIDIA NVML, Intel Arc IGCL) indexés par vendeur et PnP ID (I1, I11).

pub mod adlx;
pub mod igcl;
pub mod nvml;

use serde::{Deserialize, Serialize};
use tune_core::bounds::{AmdGpuRanges, AmdGpuTarget, NvidiaGpuRanges, NvidiaGpuTarget};
use tune_core::state::GpuProfileTarget;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Amd,
    Nvidia,
    Intel,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuMetrics {
    pub vendor: GpuVendor,
    pub name: String,
    pub usage_pct: Option<f32>,
    pub gpu_clock_mhz: Option<i32>,
    pub vram_clock_mhz: Option<i32>,
    pub temp_edge_c: Option<f32>,
    pub temp_hotspot_c: Option<f32>,
    pub temp_vram_c: Option<f32>,
    pub power_w: Option<f32>,
    pub fan_rpm: Option<u32>,
    pub fan_pct: Option<u32>,
    pub vram_used_mb: Option<u32>,
    pub voltage_mv: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuSnapshot {
    pub vendor: GpuVendor,
    pub name: String,
    pub pnp_id: String,
    pub driver_version: String,
    pub total_vram_mb: u32,
    pub is_at_factory: Option<bool>,
    pub tuning_supported: bool,
    pub requires_admin_for_write: bool,
    pub hardware_beta_required: bool,
    pub beta_note: Option<String>,
    pub amd_ranges: Option<AmdGpuRanges>,
    pub amd_current: Option<AmdGpuTarget>,
    pub nvidia_ranges: Option<NvidiaGpuRanges>,
    pub nvidia_current: Option<NvidiaGpuTarget>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactoryResetOutcome {
    pub vendor: GpuVendor,
    pub ok: bool,
    pub verified: bool,
    pub detail: String,
}

pub fn detect_all_gpus() -> Vec<GpuSnapshot> {
    let mut gpus = Vec::new();
    if let Ok(g) = adlx::read_primary_amd_gpu() {
        gpus.push(g);
    }
    if let Ok(g) = nvml::read_primary_nvidia_gpu() {
        gpus.push(g);
    }
    if let Ok(g) = igcl::detect_intel_arc_gpu() {
        gpus.push(g);
    }
    gpus
}

/// Lit les capteurs pour un vendeur précis si indiqué (évite de sonder le mauvais GPU en multi-GPU, I11).
pub fn read_metrics_for(vendor: Option<GpuVendor>) -> Result<GpuMetrics, String> {
    match vendor {
        Some(GpuVendor::Amd) => adlx::read_metrics(),
        Some(GpuVendor::Nvidia) => nvml::read_metrics(),
        Some(GpuVendor::Intel) => Err("Télémétrie Intel Arc IGCL non encore qualifiée".into()),
        None => {
            if let Ok(m) = adlx::read_metrics() {
                return Ok(m);
            }
            if let Ok(m) = nvml::read_metrics() {
                return Ok(m);
            }
            Err("Aucun backend GPU actif (ADLX / NVML) disponible pour les capteurs".into())
        }
    }
}

pub fn read_primary_metrics() -> Result<GpuMetrics, String> {
    read_metrics_for(None)
}

pub fn apply_target_for_pnp(target: &GpuProfileTarget, expected_pnp: Option<&str>) -> Result<(String, String), String> {
    match target {
        GpuProfileTarget::Amd(t) => adlx::apply_amd_target_for_pnp(t, expected_pnp),
        GpuProfileTarget::Nvidia(t) => nvml::apply_nvidia_target_for_pnp(t, expected_pnp),
    }
}

pub fn apply_target(target: &GpuProfileTarget) -> Result<(String, String), String> {
    apply_target_for_pnp(target, None)
}

/// Remise usine forcée ciblée sur le vendeur ET (si fourni) le PnP ID exact (I1 / I10).
pub fn reset_factory_verified_for_pnp(vendor: GpuVendor, expected_pnp: Option<&str>) -> FactoryResetOutcome {
    match vendor {
        GpuVendor::Amd => adlx::reset_to_factory_verified_for_pnp(expected_pnp),
        GpuVendor::Nvidia => nvml::reset_to_factory_verified_for_pnp(expected_pnp),
        GpuVendor::Intel => FactoryResetOutcome {
            vendor: GpuVendor::Intel,
            ok: true,
            verified: true,
            detail: "Intel Arc : aucun tuning écrit par PeriphHub.".into(),
        },
    }
}

pub fn reset_factory_verified(vendor: GpuVendor) -> FactoryResetOutcome {
    reset_factory_verified_for_pnp(vendor, None)
}
