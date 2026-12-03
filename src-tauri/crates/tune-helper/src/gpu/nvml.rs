//! Backend natif NVIDIA NVML (`nvml.dll` chargée STRICTEMENT depuis System32, I4).
//!
//! Correctifs v2.3 (I3, I4, I12) :
//! - Structure `nvmlClockOffset_v1_t` conforme à la documentation officielle NVIDIA (6 champs, 24 octets,
//!   `version = 0x01000018`, offsets vérifiés par tests unitaires).
//! - Chargement 100 % exclusif depuis System32 (aucun repli NVSMI hors System32).
//! - Tous les setters NVML (écriture ET reset) strictement fermés tant que non qualifiés sur GPU NVIDIA réel.

use crate::gpu::{FactoryResetOutcome, GpuMetrics, GpuSnapshot, GpuVendor};
use crate::win::load_system32_dll;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use tune_core::bounds::{NvidiaGpuRanges, NvidiaGpuTarget};

const NVML_SUCCESS: u32 = 0;
const NVML_TEMPERATURE_GPU: u32 = 0;
const NVML_CLOCK_GRAPHICS: u32 = 0;
const NVML_CLOCK_MEM: u32 = 2;
const NVML_PSTATE_0: u32 = 0;

/// Structure officielle `nvmlClockOffset_v1_t` (`nvml.h`, 6 champs = 24 octets, `version = (1 << 24) | 24 = 0x01000018`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NvmlClockOffsetV1 {
    pub version: c_uint,
    pub clock_type: c_uint,
    pub pstate: c_uint,
    pub clock_offset_mhz: c_int,
    pub min_clock_offset_mhz: c_int,
    pub max_clock_offset_mhz: c_int,
}

impl NvmlClockOffsetV1 {
    pub fn new(clock_type: u32, pstate: u32, offset_mhz: i32) -> Self {
        Self {
            version: (1u32 << 24) | (std::mem::size_of::<Self>() as u32),
            clock_type,
            pstate,
            clock_offset_mhz: offset_mhz,
            min_clock_offset_mhz: 0,
            max_clock_offset_mhz: 0,
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

#[repr(C)]
#[derive(Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
struct NvmlPciInfo {
    bus_id_legacy: [c_char; 16],
    domain: u32,
    bus: u32,
    device: u32,
    pci_device_id: u32,
    pci_sub_system_id: u32,
    bus_id: [c_char; 32],
}

struct NvmlSession {
    lib: libloading::Library,
}

impl NvmlSession {
    fn load_library() -> Result<libloading::Library, String> {
        // Chargement STRICTEMENT depuis System32 (correctif I4 — aucun repli hors System32)
        load_system32_dll("nvml.dll")
    }

    fn open() -> Result<Self, String> {
        let lib = Self::load_library()?;
        type InitFn = unsafe extern "C" fn() -> u32;
        let r = unsafe {
            let f: libloading::Symbol<InitFn> = lib
                .get(b"nvmlInit_v2\0")
                .or_else(|_| lib.get(b"nvmlInit\0"))
                .map_err(|e| format!("nvmlInit : {e}"))?;
            f()
        };
        if r != NVML_SUCCESS {
            return Err(format!("nvmlInit_v2 échec (code {r})"));
        }
        Ok(Self { lib })
    }

    fn driver_version(&self) -> String {
        type Fn = unsafe extern "C" fn(*mut c_char, c_uint) -> u32;
        let mut buf = [0i8; 80];
        let ok = unsafe {
            self.lib
                .get::<Fn>(b"nvmlSystemGetDriverVersion\0")
                .map(|f| f(buf.as_mut_ptr(), buf.len() as u32) == NVML_SUCCESS)
                .unwrap_or(false)
        };
        if ok { unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned() } else { String::new() }
    }

    fn supports_clock_offsets(&self) -> bool {
        unsafe {
            self.lib.get::<*const c_void>(b"nvmlDeviceSetClockOffsets\0").is_ok()
                && self.lib.get::<*const c_void>(b"nvmlDeviceGetClockOffsets\0").is_ok()
        }
    }

    fn primary_device(&self) -> Result<*mut c_void, String> {
        type CountFn = unsafe extern "C" fn(*mut c_uint) -> u32;
        type GetFn = unsafe extern "C" fn(c_uint, *mut *mut c_void) -> u32;
        let mut count = 0u32;
        let rc = unsafe {
            let f: libloading::Symbol<CountFn> = self.lib.get(b"nvmlDeviceGetCount_v2\0").map_err(|e| format!("{e}"))?;
            f(&mut count)
        };
        if rc != NVML_SUCCESS || count == 0 {
            return Err("Aucun GPU NVIDIA détecté via NVML".into());
        }
        let mut dev: *mut c_void = std::ptr::null_mut();
        let rg = unsafe {
            let f: libloading::Symbol<GetFn> = self.lib.get(b"nvmlDeviceGetHandleByIndex_v2\0").map_err(|e| format!("{e}"))?;
            f(0, &mut dev)
        };
        if rg != NVML_SUCCESS || dev.is_null() {
            return Err(format!("nvmlDeviceGetHandleByIndex_v2 échec ({rg})"));
        }
        Ok(dev)
    }

    fn device_name(&self, dev: *mut c_void) -> String {
        type Fn = unsafe extern "C" fn(*mut c_void, *mut c_char, c_uint) -> u32;
        let mut buf = [0i8; 96];
        let ok = unsafe {
            self.lib
                .get::<Fn>(b"nvmlDeviceGetName\0")
                .map(|f| f(dev, buf.as_mut_ptr(), buf.len() as u32) == NVML_SUCCESS)
                .unwrap_or(false)
        };
        if ok { unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned() } else { "NVIDIA GPU".into() }
    }

    fn power_ranges(&self, dev: *mut c_void) -> Result<NvidiaGpuRanges, String> {
        type ConstraintsFn = unsafe extern "C" fn(*mut c_void, *mut c_uint, *mut c_uint) -> u32;
        type DefaultFn = unsafe extern "C" fn(*mut c_void, *mut c_uint) -> u32;
        let (mut min_mw, mut max_mw, mut def_mw) = (0u32, 0u32, 0u32);
        unsafe {
            let fc: libloading::Symbol<ConstraintsFn> = self.lib.get(b"nvmlDeviceGetPowerManagementLimitConstraints\0").map_err(|e| format!("{e}"))?;
            if fc(dev, &mut min_mw, &mut max_mw) != NVML_SUCCESS {
                return Err("nvmlDeviceGetPowerManagementLimitConstraints échec".into());
            }
            let fd: libloading::Symbol<DefaultFn> = self.lib.get(b"nvmlDeviceGetPowerManagementDefaultLimit\0").map_err(|e| format!("{e}"))?;
            if fd(dev, &mut def_mw) != NVML_SUCCESS {
                return Err("nvmlDeviceGetPowerManagementDefaultLimit échec".into());
            }
        }
        Ok(NvidiaGpuRanges {
            power_min_mw: min_mw,
            power_default_mw: def_mw,
            power_max_mw: max_mw,
            driver_supports_clock_offsets: self.supports_clock_offsets(),
        })
    }

    fn current_power_limit_mw(&self, dev: *mut c_void) -> Option<u32> {
        type Fn = unsafe extern "C" fn(*mut c_void, *mut c_uint) -> u32;
        let mut mw = 0u32;
        let ok = unsafe {
            self.lib
                .get::<Fn>(b"nvmlDeviceGetPowerManagementLimit\0")
                .map(|f| f(dev, &mut mw) == NVML_SUCCESS)
                .unwrap_or(false)
        };
        ok.then_some(mw)
    }

    fn get_clock_offset(&self, dev: *mut c_void) -> Result<i32, String> {
        type Fn = unsafe extern "C" fn(*mut c_void, *mut NvmlClockOffsetV1) -> u32;
        let mut cfg = NvmlClockOffsetV1::new(NVML_CLOCK_GRAPHICS, NVML_PSTATE_0, 0);
        let r = unsafe {
            let f: libloading::Symbol<Fn> = self.lib.get(b"nvmlDeviceGetClockOffsets\0").map_err(|_| "GetClockOffsets absent".to_string())?;
            f(dev, &mut cfg)
        };
        if r == NVML_SUCCESS { Ok(cfg.clock_offset_mhz) } else { Err(format!("GetClockOffsets ({r})")) }
    }
}

impl Drop for NvmlSession {
    fn drop(&mut self) {
        type ShutFn = unsafe extern "C" fn() -> u32;
        unsafe {
            if let Ok(f) = self.lib.get::<ShutFn>(b"nvmlShutdown\0") {
                let _ = f();
            }
        }
    }
}

pub fn read_primary_nvidia_gpu() -> Result<GpuSnapshot, String> {
    let sess = NvmlSession::open()?;
    let dev = sess.primary_device()?;
    let name = sess.device_name(dev);
    let driver_version = sess.driver_version();
    let ranges = sess.power_ranges(dev).ok();
    let cur_mw = sess.current_power_limit_mw(dev);
    let cur_off = sess.get_clock_offset(dev).unwrap_or(0);

    let mut mem = NvmlMemory::default();
    type MemFn = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> u32;
    let total_vram_mb = unsafe {
        sess.lib
            .get::<MemFn>(b"nvmlDeviceGetMemoryInfo\0")
            .ok()
            .filter(|f| f(dev, &mut mem) == NVML_SUCCESS)
            .map(|_| (mem.total / (1024 * 1024)) as u32)
            .unwrap_or(0)
    };

    let mut pci: NvmlPciInfo = unsafe { std::mem::zeroed() };
    type PciFn = unsafe extern "C" fn(*mut c_void, *mut NvmlPciInfo) -> u32;
    let pnp_id = unsafe {
        sess.lib
            .get::<PciFn>(b"nvmlDeviceGetPciInfo_v3\0")
            .ok()
            .filter(|f| f(dev, &mut pci) == NVML_SUCCESS)
            .map(|_| format!("PCI\\VEN_{:04X}&DEV_{:04X}", pci.pci_device_id & 0xFFFF, pci.pci_device_id >> 16))
            .unwrap_or_default()
    };

    let nvidia_current = match (&ranges, cur_mw) {
        (Some(r), Some(mw)) if r.power_default_mw > 0 => Some(NvidiaGpuTarget {
            power_limit_pct: ((mw as u64 * 100) / r.power_default_mw as u64) as i32,
            core_clock_offset_mhz: cur_off,
            max_locked_clock_mhz: None,
        }),
        _ => None,
    };

    let is_at_factory = match (&ranges, cur_mw) {
        (Some(r), Some(mw)) => Some(mw.abs_diff(r.power_default_mw) <= 1000 && cur_off == 0),
        _ => None,
    };

    Ok(GpuSnapshot {
        vendor: GpuVendor::Nvidia,
        name,
        pnp_id,
        driver_version,
        total_vram_mb,
        is_at_factory,
        // Écriture volontairement verrouillée tant que la qualification sur GPU NVIDIA réel n'est pas effectuée (I3).
        tuning_supported: false,
        requires_admin_for_write: true,
        hardware_beta_required: true,
        beta_note: Some("GPU NVIDIA détecté (télémétrie NVML active) : l'écriture des limites de puissance/horloge reste verrouillée tant que la validation bêta sur carte NVIDIA réelle n'a pas été exécutée.".into()),
        amd_ranges: None,
        amd_current: None,
        nvidia_ranges: ranges,
        nvidia_current,
    })
}

pub fn read_metrics() -> Result<GpuMetrics, String> {
    let sess = NvmlSession::open()?;
    let dev = sess.primary_device()?;
    let name = sess.device_name(dev);

    type TempFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> u32;
    type U32Fn = unsafe extern "C" fn(*mut c_void, *mut u32) -> u32;
    type ClkFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> u32;
    type UtilFn = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> u32;
    type MemFn = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> u32;

    let mut temp = 0u32;
    let temp_ok = unsafe { sess.lib.get::<TempFn>(b"nvmlDeviceGetTemperature\0").map(|f| f(dev, NVML_TEMPERATURE_GPU, &mut temp) == NVML_SUCCESS).unwrap_or(false) };
    let mut pwr_mw = 0u32;
    let pwr_ok = unsafe { sess.lib.get::<U32Fn>(b"nvmlDeviceGetPowerUsage\0").map(|f| f(dev, &mut pwr_mw) == NVML_SUCCESS).unwrap_or(false) };
    let mut fan_pct = 0u32;
    let fan_ok = unsafe { sess.lib.get::<U32Fn>(b"nvmlDeviceGetFanSpeed\0").map(|f| f(dev, &mut fan_pct) == NVML_SUCCESS).unwrap_or(false) };
    let mut clk_gfx = 0u32;
    let clk_gfx_ok = unsafe { sess.lib.get::<ClkFn>(b"nvmlDeviceGetClockInfo\0").map(|f| f(dev, NVML_CLOCK_GRAPHICS, &mut clk_gfx) == NVML_SUCCESS).unwrap_or(false) };
    let mut clk_mem = 0u32;
    let clk_mem_ok = unsafe { sess.lib.get::<ClkFn>(b"nvmlDeviceGetClockInfo\0").map(|f| f(dev, NVML_CLOCK_MEM, &mut clk_mem) == NVML_SUCCESS).unwrap_or(false) };
    let mut util = NvmlUtilization::default();
    let util_ok = unsafe { sess.lib.get::<UtilFn>(b"nvmlDeviceGetUtilizationRates\0").map(|f| f(dev, &mut util) == NVML_SUCCESS).unwrap_or(false) };
    let mut mem = NvmlMemory::default();
    let mem_ok = unsafe { sess.lib.get::<MemFn>(b"nvmlDeviceGetMemoryInfo\0").map(|f| f(dev, &mut mem) == NVML_SUCCESS).unwrap_or(false) };

    Ok(GpuMetrics {
        vendor: GpuVendor::Nvidia,
        name,
        usage_pct: util_ok.then_some(util.gpu as f32),
        gpu_clock_mhz: clk_gfx_ok.then_some(clk_gfx as i32),
        vram_clock_mhz: clk_mem_ok.then_some(clk_mem as i32),
        temp_edge_c: temp_ok.then_some(temp as f32),
        temp_hotspot_c: None,
        temp_vram_c: None,
        power_w: pwr_ok.then_some(pwr_mw as f32 / 1000.0),
        fan_rpm: None,
        fan_pct: fan_ok.then_some(fan_pct),
        vram_used_mb: mem_ok.then_some((mem.used / (1024 * 1024)) as u32),
        voltage_mv: None,
    })
}

pub fn apply_nvidia_target(_target: &NvidiaGpuTarget) -> Result<(String, String), String> {
    Err("Écriture NVIDIA NVML désactivée par sécurité jusqu'à la qualification bêta sur matériel NVIDIA réel (I3).".into())
}

/// Remise usine NVML verrouillée tant que les écritures NVIDIA ne sont pas qualifiées sur matériel réel (I3).
pub fn reset_to_factory_verified() -> FactoryResetOutcome {
    FactoryResetOutcome {
        vendor: GpuVendor::Nvidia,
        ok: false,
        verified: false,
        detail: "Écriture et remise usine NVIDIA NVML désactivées par sécurité jusqu'à la qualification bêta sur GPU GeForce réel (I3).".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn nvml_clock_offset_v1_matches_official_24_byte_nvidia_abi_i3() {
        assert_eq!(std::mem::size_of::<NvmlClockOffsetV1>(), 24);
        assert_eq!(offset_of!(NvmlClockOffsetV1, version), 0);
        assert_eq!(offset_of!(NvmlClockOffsetV1, clock_type), 4);
        assert_eq!(offset_of!(NvmlClockOffsetV1, pstate), 8);
        assert_eq!(offset_of!(NvmlClockOffsetV1, clock_offset_mhz), 12);
        assert_eq!(offset_of!(NvmlClockOffsetV1, min_clock_offset_mhz), 16);
        assert_eq!(offset_of!(NvmlClockOffsetV1, max_clock_offset_mhz), 20);
        let c = NvmlClockOffsetV1::new(NVML_CLOCK_GRAPHICS, NVML_PSTATE_0, 0);
        assert_eq!(c.version, 0x0100_0018);
    }
}
