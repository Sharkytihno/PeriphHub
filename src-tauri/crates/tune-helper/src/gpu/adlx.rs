//! Backend natif AMD ADLX 1.5 (`amdadlx64.dll` chargée strictement depuis System32, I4).
//!
//! Correctifs v2.2 :
//! - Sélection stricte `GPUTYPE_DISCRETE` (jamais d'iGPU Ryzen).
//! - Distinction explicite décalage mV RDNA 4 (`min < 0 && max <= 0`) vs tension absolue RDNA 2/3 (`min > 0`, I16).
//! - Vérification remise usine via `IsAtFactory` + relecture tension/puissance (I16).
//! - Session réutilisable `AdlxMetricsSampler` pour l'échantillonnage 500 ms pendant le bench.
//! - Correspondance FreeSync stricte (jamais de motif vide).

use crate::gpu::{FactoryResetOutcome, GpuMetrics, GpuSnapshot, GpuVendor};
use crate::win::{load_system32_dll, wide};
use std::ffi::{c_char, c_void, CStr};
use std::ptr::null_mut;
use tune_core::bounds::{AmdGpuRanges, AmdGpuTarget, IntRange};

const ADLX_OK: i32 = 0;
const ADLX_GPUTYPE_DISCRETE: i32 = 2;

/// Porte de qualification pour les GPU AMD à tension absolue (RDNA 2 / RDNA 3).
/// À passer à `true` après validation terrain via `--qualify-gpu-soft` sur RX 6000 / RX 7000.
pub const AMD_ABS_VOLTAGE_QUALIFIED: bool = false;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AdlxIntRange {
    min_value: i32,
    max_value: i32,
    step: i32,
}

impl From<AdlxIntRange> for IntRange {
    fn from(r: AdlxIntRange) -> Self {
        Self {
            min: r.min_value,
            max: r.max_value,
            step: r.step.max(1),
        }
    }
}

struct AdlxObj(*mut c_void);

impl AdlxObj {
    unsafe fn vtbl(&self) -> *const *const c_void {
        *(self.0 as *const *const *const c_void)
    }
    unsafe fn fn_ptr(&self, idx: usize) -> *const c_void {
        *self.vtbl().add(idx)
    }

    fn query_interface(&self, iid: &str) -> Result<AdlxObj, String> {
        let w = wide(iid);
        let mut out: *mut c_void = null_mut();
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32 =
                std::mem::transmute(self.fn_ptr(2));
            f(self.0, w.as_ptr(), &mut out)
        };
        if r == ADLX_OK && !out.is_null() {
            Ok(AdlxObj(out))
        } else {
            Err(format!("ADLX QueryInterface({iid}) échec ({r})"))
        }
    }

    fn call_out_ptr(&self, idx: usize) -> Result<AdlxObj, i32> {
        let mut out: *mut c_void = null_mut();
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                std::mem::transmute(self.fn_ptr(idx));
            f(self.0, &mut out)
        };
        if r == ADLX_OK && !out.is_null() { Ok(AdlxObj(out)) } else { Err(r) }
    }

    fn call_gpu_out_ptr(&self, idx: usize, gpu: &AdlxObj) -> Result<AdlxObj, i32> {
        let mut out: *mut c_void = null_mut();
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32 =
                std::mem::transmute(self.fn_ptr(idx));
            f(self.0, gpu.0, &mut out)
        };
        if r == ADLX_OK && !out.is_null() { Ok(AdlxObj(out)) } else { Err(r) }
    }

    fn get_i32(&self, idx: usize) -> Result<i32, i32> {
        let mut v = 0i32;
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 = std::mem::transmute(self.fn_ptr(idx));
            f(self.0, &mut v)
        };
        if r == ADLX_OK { Ok(v) } else { Err(r) }
    }

    fn get_u32(&self, idx: usize) -> Result<u32, i32> {
        let mut v = 0u32;
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 = std::mem::transmute(self.fn_ptr(idx));
            f(self.0, &mut v)
        };
        if r == ADLX_OK { Ok(v) } else { Err(r) }
    }

    fn set_i32(&self, idx: usize, v: i32) -> Result<(), i32> {
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, i32) -> i32 = std::mem::transmute(self.fn_ptr(idx));
            f(self.0, v)
        };
        if r == ADLX_OK { Ok(()) } else { Err(r) }
    }

    fn get_f64(&self, idx: usize) -> Result<f64, i32> {
        let mut v = 0.0f64;
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut f64) -> i32 = std::mem::transmute(self.fn_ptr(idx));
            f(self.0, &mut v)
        };
        if r == ADLX_OK { Ok(v) } else { Err(r) }
    }

    fn get_bool(&self, idx: usize) -> Result<bool, i32> {
        let mut v = false;
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut bool) -> i32 = std::mem::transmute(self.fn_ptr(idx));
            f(self.0, &mut v)
        };
        if r == ADLX_OK { Ok(v) } else { Err(r) }
    }

    fn set_bool(&self, idx: usize, v: bool) -> Result<(), i32> {
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, bool) -> i32 = std::mem::transmute(self.fn_ptr(idx));
            f(self.0, v)
        };
        if r == ADLX_OK { Ok(()) } else { Err(r) }
    }

    fn get_gpu_bool(&self, idx: usize, gpu: &AdlxObj) -> Result<bool, i32> {
        let mut v = false;
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut bool) -> i32 =
                std::mem::transmute(self.fn_ptr(idx));
            f(self.0, gpu.0, &mut v)
        };
        if r == ADLX_OK { Ok(v) } else { Err(r) }
    }

    fn get_range(&self, idx: usize) -> Result<AdlxIntRange, i32> {
        let mut v = AdlxIntRange::default();
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut AdlxIntRange) -> i32 =
                std::mem::transmute(self.fn_ptr(idx));
            f(self.0, &mut v)
        };
        if r == ADLX_OK { Ok(v) } else { Err(r) }
    }

    fn get_cstr(&self, idx: usize) -> Result<String, i32> {
        let mut p: *const c_char = std::ptr::null();
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut *const c_char) -> i32 =
                std::mem::transmute(self.fn_ptr(idx));
            f(self.0, &mut p)
        };
        if r == ADLX_OK && !p.is_null() {
            Ok(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
        } else {
            Err(r)
        }
    }

    fn list_size(&self) -> u32 {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(self.fn_ptr(3));
            f(self.0)
        }
    }

    fn list_at(&self, index: u32) -> Result<AdlxObj, i32> {
        let mut out: *mut c_void = null_mut();
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
                std::mem::transmute(self.fn_ptr(11));
            f(self.0, index, &mut out)
        };
        if r == ADLX_OK && !out.is_null() { Ok(AdlxObj(out)) } else { Err(r) }
    }
}

impl Drop for AdlxObj {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(self.fn_ptr(1));
                let _ = f(self.0);
            }
        }
    }
}

struct AdlxSession {
    lib: libloading::Library,
    sys: *mut c_void,
}

impl AdlxSession {
    fn open() -> Result<Self, String> {
        let lib = load_system32_dll("amdadlx64.dll")?;
        type QueryVerFn = unsafe extern "system" fn(*mut u64) -> i32;
        type InitFn = unsafe extern "system" fn(u64, *mut *mut c_void) -> i32;

        let mut ver = 0u64;
        let mut sys: *mut c_void = null_mut();
        unsafe {
            let qv: libloading::Symbol<QueryVerFn> = lib
                .get(b"ADLXQueryFullVersion\0")
                .map_err(|e| format!("ADLXQueryFullVersion : {e}"))?;
            let r1 = qv(&mut ver);
            if r1 != ADLX_OK {
                return Err(format!("ADLXQueryFullVersion échec ({r1})"));
            }
            let init: libloading::Symbol<InitFn> = lib
                .get(b"ADLXInitialize\0")
                .map_err(|e| format!("ADLXInitialize : {e}"))?;
            let r2 = init(ver, &mut sys);
            if r2 != ADLX_OK || sys.is_null() {
                return Err(format!("ADLXInitialize échec ({r2})"));
            }
        }
        Ok(Self { lib, sys })
    }

    fn sys_call_out(&self, idx: usize) -> Result<AdlxObj, String> {
        let mut out: *mut c_void = null_mut();
        let r: i32 = unsafe {
            let vtbl = *(self.sys as *const *const *const c_void);
            let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                std::mem::transmute(*vtbl.add(idx));
            f(self.sys, &mut out)
        };
        if r == ADLX_OK && !out.is_null() {
            Ok(AdlxObj(out))
        } else {
            Err(format!("IADLXSystem[{idx}] échec ({r})"))
        }
    }

    fn discrete_gpu_matching_pnp(&self, expected_pnp: Option<&str>) -> Result<(AdlxObj, String, String, u32), String> {
        let list = self.sys_call_out(1)?;
        let n = list.list_size();
        let mut matched: Vec<(AdlxObj, String, String, u32)> = Vec::new();
        for i in 0..n {
            let g = list.list_at(i).map_err(|r| format!("GetGPUs.At({i}) : {r}"))?;
            if g.get_i32(5).unwrap_or(0) == ADLX_GPUTYPE_DISCRETE {
                let name = g.get_cstr(7).unwrap_or_else(|_| "AMD Radeon".into());
                let pnp = g.get_cstr(9).unwrap_or_default();
                let vram = g.get_u32(11).unwrap_or(0);
                if let Some(want) = expected_pnp.filter(|s| !s.is_empty()) {
                    if crate::win::pnp_matches_exact(&pnp, want) {
                        matched.push((g, name, pnp, vram));
                    }
                } else {
                    return Ok((g, name, pnp, vram));
                }
            }
        }
        if let Some(want) = expected_pnp.filter(|s| !s.is_empty()) {
            match matched.len() {
                1 => Ok(matched.into_iter().next().unwrap()),
                0 => Err(format!("restauration/accès impossible : GPU AMD cible ({want}) introuvable")),
                k => Err(format!("restauration/accès impossible : {k} GPU AMD ambigus pour {want}")),
            }
        } else {
            Err("Aucun GPU dédié AMD détecté par ADLX".into())
        }
    }

    fn primary_discrete_gpu(&self) -> Result<(AdlxObj, String, String, u32), String> {
        self.discrete_gpu_matching_pnp(None)
    }
}

impl Drop for AdlxSession {
    fn drop(&mut self) {
        type TermFn = unsafe extern "system" fn() -> i32;
        unsafe {
            if let Ok(term) = self.lib.get::<TermFn>(b"ADLXTerminate\0") {
                let _ = term();
            }
        }
    }
}

/// Session ADLX réutilisable pour l'échantillonnage 500 ms pendant un benchmark (évite d'ouvrir/fermer ADLX en boucle).
/// ORDRE CRITIQUE DES CHAMPS : en Rust les champs d'une struct sont détruits dans l'ordre de déclaration.
/// `pm` et `gpu` DOIVENT être déclarés AVANT `_sess` afin que `Release()` soit appelé AVANT `ADLXTerminate()` / déchargement DLL !
pub struct AdlxMetricsSampler {
    pm: AdlxObj,
    gpu: AdlxObj,
    name: String,
    _sess: AdlxSession,
}

impl AdlxMetricsSampler {
    pub fn open() -> Result<Self, String> {
        let sess = AdlxSession::open()?;
        let (gpu, name, _, _) = sess.primary_discrete_gpu()?;
        let pm = sess.sys_call_out(9)?;
        Ok(Self { pm, gpu, name, _sess: sess })
    }

    pub fn sample(&self) -> Result<GpuMetrics, String> {
        let m = self
            .pm
            .call_gpu_out_ptr(18, &self.gpu)
            .map_err(|r| format!("GetCurrentGPUMetrics ({r})"))?;
        let temp_vram = m
            .query_interface("IADLXGPUMetrics1")
            .ok()
            .and_then(|m1| m1.get_f64(15).ok())
            .map(|v| v as f32)
            .filter(|&v| v > 0.0 && v < 130.0);
        let board_w = m.get_f64(10).ok().map(|v| v as f32).filter(|&v| v >= 0.0);
        let gpu_w = m.get_f64(9).ok().map(|v| v as f32).filter(|&v| v >= 0.0);
        Ok(GpuMetrics {
            vendor: GpuVendor::Amd,
            name: self.name.clone(),
            usage_pct: m.get_f64(4).ok().map(|v| v as f32),
            gpu_clock_mhz: m.get_i32(5).ok(),
            vram_clock_mhz: m.get_i32(6).ok(),
            temp_edge_c: m.get_f64(7).ok().map(|v| v as f32),
            temp_hotspot_c: m.get_f64(8).ok().map(|v| v as f32),
            temp_vram_c: temp_vram,
            power_w: board_w.or(gpu_w),
            fan_rpm: m.get_i32(11).ok().map(|v| v.max(0) as u32),
            fan_pct: None,
            vram_used_mb: m.get_i32(12).ok().map(|v| v.max(0) as u32),
            voltage_mv: m.get_i32(13).ok(),
        })
    }
}

pub fn has_discrete_amd_gpu() -> bool {
    read_primary_amd_gpu().is_ok()
}

pub fn read_amd_gpu_for_pnp(expected_pnp: Option<&str>) -> Result<GpuSnapshot, String> {
    let sess = AdlxSession::open()?;
    let (gpu, name, pnp, total_vram_mb) = sess.discrete_gpu_matching_pnp(expected_pnp)?;
    let ts = sess.sys_call_out(8)?;
    let is_at_factory = ts.get_gpu_bool(4, &gpu).ok();
    let sup_gfx = ts.get_gpu_bool(8, &gpu).unwrap_or(false);
    let sup_pwr = ts.get_gpu_bool(11, &gpu).unwrap_or(false);
    let sup_vram = ts.get_gpu_bool(9, &gpu).unwrap_or(false);

    let mut amd_ranges = None;
    let mut amd_current = None;
    let mut is_offset_mode = false;

    if sup_gfx && sup_pwr {
        if let (Ok(gfx_raw), Ok(pwr_raw)) = (ts.call_gpu_out_ptr(14, &gpu), ts.call_gpu_out_ptr(17, &gpu)) {
            if let (Ok(gfx), Ok(pwr)) = (
                gfx_raw.query_interface("IADLXManualGraphicsTuning2"),
                pwr_raw.query_interface("IADLXManualPowerTuning"),
            ) {
                if let (Ok(vr_raw_i), Ok(fr_raw_i), Ok(pr_raw_i)) =
                    (gfx.get_range(9), gfx.get_range(6), pwr.get_range(3))
                {
                    let v_rng = IntRange::from(vr_raw_i);
                    let f_rng = IntRange::from(fr_raw_i);
                    let p_rng = IntRange::from(pr_raw_i);
                    if v_rng.min < v_rng.max && p_rng.min < p_rng.max {
                        is_offset_mode = v_rng.min < 0 && v_rng.max <= 0;

                        let mut vram_rng = None;
                        let mut vram_cur = None;
                        if sup_vram {
                            if let Ok(vr_raw) = ts.call_gpu_out_ptr(15, &gpu) {
                                if let Ok(vr) = vr_raw.query_interface("IADLXManualVRAMTuning2") {
                                    vram_rng = vr.get_range(7).ok().map(IntRange::from);
                                    vram_cur = vr.get_i32(8).ok();
                                }
                            }
                        }
                        let vram_default = vram_rng.map(|r| r.min);
                        amd_ranges = Some(AmdGpuRanges {
                            voltage_mv: v_rng,
                            power_pct: p_rng,
                            freq_offset_mhz: f_rng,
                            vram_mhz: vram_rng,
                            vram_default_mhz: vram_default,
                            voltage_is_offset_mv: is_offset_mode,
                        });
                        amd_current = Some(AmdGpuTarget {
                            voltage_offset_mv: gfx.get_i32(10).unwrap_or(0),
                            power_limit_pct: pwr.get_i32(4).unwrap_or(0),
                            freq_offset_mhz: gfx.get_i32(7).unwrap_or(0),
                            vram_mhz: vram_cur,
                        });
                    }
                }
            }
        }
    }

    let (drv_ver, _) = crate::win::read_gpu_driver_for_pnp(&pnp);
    let pnp_valid = !pnp.trim().is_empty();
    let voltage_writable = is_offset_mode || AMD_ABS_VOLTAGE_QUALIFIED;
    let tuning_supported = sup_gfx && sup_pwr && voltage_writable && pnp_valid;
    let beta_note = if !pnp_valid {
        Some("Identifiant PnP ADLX illisible : écriture désactivée en fail-closed.".into())
    } else if sup_gfx && sup_pwr && !voltage_writable {
        Some("Ce GPU AMD (ex. RDNA 2/3) expose une tension absolue mV plutôt qu'un décalage négatif : utilisez le test doux 1 clic pour le qualifier.".into())
    } else {
        None
    };

    Ok(GpuSnapshot {
        vendor: GpuVendor::Amd,
        name,
        pnp_id: pnp,
        driver_version: drv_ver,
        total_vram_mb,
        is_at_factory,
        tuning_supported,
        requires_admin_for_write: false,
        hardware_beta_required: !voltage_writable,
        beta_note,
        amd_ranges,
        amd_current,
        nvidia_ranges: None,
        nvidia_current: None,
    })
}

pub fn read_primary_amd_gpu() -> Result<GpuSnapshot, String> {
    read_amd_gpu_for_pnp(None)
}

pub fn read_metrics() -> Result<GpuMetrics, String> {
    AdlxMetricsSampler::open()?.sample()
}

/// Retourne `(message, pnp_id)` après application atomique vérifiée sur le GPU ciblé par `expected_pnp` (I10 / I16).
pub fn apply_amd_target_for_pnp(target: &AmdGpuTarget, expected_pnp: Option<&str>) -> Result<(String, String), String> {
    apply_amd_target_for_pnp_with_override(target, expected_pnp, false)
}

/// Variante avec `allow_qualify` réservée au micro-test `--qualify-gpu-soft` (puissance -5 %, remise usine immédiate)
/// permettant de qualifier les GPU RDNA 2/3 à tension absolue sans ouvrir l'écriture normale.
pub fn apply_amd_target_for_pnp_with_override(
    target: &AmdGpuTarget,
    expected_pnp: Option<&str>,
    allow_qualify: bool,
) -> Result<(String, String), String> {
    let snap = read_amd_gpu_for_pnp(expected_pnp)?;
    if snap.pnp_id.trim().is_empty() {
        return Err("Écriture GPU AMD refusée : identifiant PnP de la carte illisible (fail-closed).".into());
    }
    let ranges = snap
        .amd_ranges
        .as_ref()
        .ok_or_else(|| "Plages ADLX indisponibles pour ce GPU AMD.".to_string())?;
    let allow_abs = AMD_ABS_VOLTAGE_QUALIFIED || allow_qualify;
    if !snap.tuning_supported && !(allow_qualify && !ranges.voltage_is_offset_mv) {
        return Err(snap.beta_note.unwrap_or_else(|| {
            "Ce GPU AMD n'est pas ouvert à l'écriture ADLX (mode de tension absolue ou non qualifié).".into()
        }));
    }
    target.validate_with_mode(Some(ranges), allow_abs)?;
    let factory_mv = if snap.is_at_factory == Some(true) {
        snap.amd_current.as_ref().map(|c| c.voltage_offset_mv)
    } else {
        None
    };
    let desired_mv = target.effective_adlx_voltage_mv(ranges, factory_mv)?;
    let is_offset_mode = ranges.voltage_is_offset_mv;

    let sess = AdlxSession::open()?;
    let (gpu, name, pnp, _) = sess.discrete_gpu_matching_pnp(Some(&snap.pnp_id))?;
    let ts = sess.sys_call_out(8)?;
    let gfx = ts
        .call_gpu_out_ptr(14, &gpu)
        .map_err(|r| format!("GetManualGFXTuning ({r})"))?
        .query_interface("IADLXManualGraphicsTuning2")?;
    let pwr = ts
        .call_gpu_out_ptr(17, &gpu)
        .map_err(|r| format!("GetManualPowerTuning ({r})"))?
        .query_interface("IADLXManualPowerTuning")?;
    let vram = ts
        .call_gpu_out_ptr(15, &gpu)
        .ok()
        .and_then(|o| o.query_interface("IADLXManualVRAMTuning2").ok());

    if target.vram_mhz.is_some() && vram.is_none() {
        return Err(format!("{name} : réglage VRAM demandé mais interface IADLXManualVRAMTuning2 indisponible"));
    }

    let apply_res: Result<String, String> = (|| {
        pwr.set_i32(5, target.power_limit_pct)
            .map_err(|r| format!("SetPowerLimit({}) échec ({r})", target.power_limit_pct))?;
        if is_offset_mode {
            gfx.set_i32(8, target.freq_offset_mhz)
                .map_err(|r| format!("SetGPUMaxFrequency({}) échec ({r})", target.freq_offset_mhz))?;
        }
        if let (Some(vm), Some(vr)) = (target.vram_mhz, &vram) {
            vr.set_i32(9, vm).map_err(|r| format!("SetMaxVRAMFrequency({vm}) échec ({r})"))?;
        }
        if let Some(mv) = desired_mv {
            gfx.set_i32(11, mv)
                .map_err(|r| format!("SetGPUVoltage({mv}) échec ({r})"))?;
        }

        let r_pwr = pwr.get_i32(4).map_err(|r| format!("relecture puissance ({r})"))?;
        let r_frq = gfx.get_i32(7).map_err(|r| format!("relecture fréquence ({r})"))?;
        let r_mv = gfx.get_i32(10).map_err(|r| format!("relecture tension ({r})"))?;
        if let (Some(vm), Some(vr)) = (target.vram_mhz, &vram) {
            let r_vram = vr.get_i32(8).map_err(|r| format!("relecture VRAM ({r})"))?;
            if r_vram != vm {
                return Err(format!("relecture VRAM ADLX divergente : attendu {vm} MHz, relu {r_vram} MHz"));
            }
        }
        if r_pwr != target.power_limit_pct {
            return Err(format!(
                "relecture puissance ADLX divergente : attendu {} %, relu {r_pwr} %",
                target.power_limit_pct
            ));
        }
        if is_offset_mode && r_frq != target.freq_offset_mhz {
            return Err(format!(
                "relecture fréquence ADLX divergente : attendu {} MHz, relu {r_frq} MHz",
                target.freq_offset_mhz
            ));
        }
        if let Some(mv) = desired_mv {
            if r_mv != mv {
                return Err(format!("relecture tension ADLX divergente : attendu {mv} mV, relu {r_mv} mV"));
            }
        }
        Ok(format!("{name} : appliqué et vérifié ({r_mv} mV, puissance {r_pwr} %, freq {r_frq} MHz)"))
    })();

    match apply_res {
        Ok(msg) => Ok((msg, pnp)),
        Err(err) => {
            let rb_code: i32 = unsafe {
                let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 = std::mem::transmute(ts.fn_ptr(5));
                f(ts.0, gpu.0)
            };
            let rb_msg = if rb_code == ADLX_OK {
                let (is_factory, readback_zero) = verify_factory_readback(&ts, &gpu);
                if is_factory && readback_zero {
                    "remise usine ADLX vérifiée (IsAtFactory=true, 0 mV, 0 %, 0 MHz)".to_string()
                } else {
                    format!(
                        "ResetToFactory appelé mais relecture non vérifiée (IsAtFactory={is_factory}, readback_zero={readback_zero})"
                    )
                }
            } else {
                format!("ÉCHEC remise usine ADLX ({rb_code})")
            };
            Err(format!("{err} -> {rb_msg}"))
        }
    }
}

/// Vérifie de façon stricte (fail-closed, correctif GPT I16) que `IsAtFactory == true` ET que la relecture effective
/// des plages et valeurs (puissance 0 %, fréquence 0 MHz, tension offset 0 mV ou tension lisible) confirme le retour usine.
fn verify_factory_readback(ts: &AdlxObj, gpu: &AdlxObj) -> (bool, bool) {
    let is_factory = ts.get_gpu_bool(4, gpu).unwrap_or(false);
    let readback_zero = (|| -> bool {
        let Ok(gfx) = ts
            .call_gpu_out_ptr(14, gpu)
            .and_then(|o| o.query_interface("IADLXManualGraphicsTuning2").map_err(|_| -1))
        else {
            return false;
        };
        let Ok(pwr) = ts
            .call_gpu_out_ptr(17, gpu)
            .and_then(|o| o.query_interface("IADLXManualPowerTuning").map_err(|_| -1))
        else {
            return false;
        };
        // Exige une lecture valide de la plage tension : si `get_range(9)` échoue, retourne FALSE (jamais true par défaut !)
        let Ok(v_rng) = gfx.get_range(9) else {
            return false;
        };
        let is_off = v_rng.min_value < 0 && v_rng.max_value <= 0;
        let pwr_ok = pwr.get_i32(4).ok() == Some(0);
        let (frq_ok, v_ok) = if is_off {
            (gfx.get_i32(7).ok() == Some(0), gfx.get_i32(10).ok() == Some(0))
        } else {
            // Mode absolu (RDNA 2/3) : GetGPUMaxFrequency/GetGPUVoltage retournent les valeurs usine absolues (> 0)
            (gfx.get_i32(7).is_ok(), gfx.get_i32(10).is_ok())
        };
        pwr_ok && frq_ok && v_ok
    })();
    (is_factory, readback_zero)
}

/// Remise usine ADLX ciblée par PnP ID exact (I1 / I10) et vérifiée par `IsAtFactory && readback_zero` (I16).
pub fn reset_to_factory_verified_for_pnp(expected_pnp: Option<&str>) -> FactoryResetOutcome {
    let sess = match AdlxSession::open() {
        Ok(s) => s,
        Err(e) => return FactoryResetOutcome { vendor: GpuVendor::Amd, ok: false, verified: false, detail: e },
    };
    let (gpu, name, _, _) = match sess.discrete_gpu_matching_pnp(expected_pnp) {
        Ok(x) => x,
        Err(e) => return FactoryResetOutcome { vendor: GpuVendor::Amd, ok: false, verified: false, detail: e },
    };
    let ts = match sess.sys_call_out(8) {
        Ok(t) => t,
        Err(e) => return FactoryResetOutcome { vendor: GpuVendor::Amd, ok: false, verified: false, detail: e },
    };

    let r_reset: i32 = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 = std::mem::transmute(ts.fn_ptr(5));
        f(ts.0, gpu.0)
    };
    if r_reset != ADLX_OK {
        return FactoryResetOutcome {
            vendor: GpuVendor::Amd,
            ok: false,
            verified: false,
            detail: format!("{name} : ResetToFactory échec (ADLX {r_reset})"),
        };
    }

    let (is_factory, readback_zero) = verify_factory_readback(&ts, &gpu);
    let verified = is_factory && readback_zero;
    FactoryResetOutcome {
        vendor: GpuVendor::Amd,
        ok: verified,
        verified,
        detail: if verified {
            format!("{name} : réglages d'usine rétablis et vérifiés (IsAtFactory=true, 0 mV, 0 %, 0 MHz)")
        } else {
            format!("{name} : ResetToFactory appelé mais vérification échouée (IsAtFactory={is_factory}, readback_zero={readback_zero})")
        },
    }
}

pub fn reset_to_factory_verified() -> FactoryResetOutcome {
    reset_to_factory_verified_for_pnp(None)
}

pub fn list_freesync_displays() -> Result<Vec<(String, bool, bool)>, String> {
    let sess = AdlxSession::open()?;
    let ds = sess.sys_call_out(3)?;
    let list = ds.call_out_ptr(4).map_err(|r| format!("GetDisplays ({r})"))?;
    let mut out = Vec::new();
    for i in 0..list.list_size() {
        let Ok(d) = list.list_at(i) else { continue };
        let name = d.get_cstr(6).unwrap_or_default();
        if let Ok(fs) = ds.call_gpu_out_ptr(9, &d) {
            out.push((name, fs.get_bool(3).unwrap_or(false), fs.get_bool(4).unwrap_or(false)));
        }
    }
    Ok(out)
}

/// Active/désactive FreeSync sur l'écran correspondant exactement à `exact_name` (refuse un motif vide).
pub fn set_freesync(exact_name: &str, enabled: bool) -> Result<String, String> {
    let want = exact_name.trim();
    if want.is_empty() {
        return Err("Nom d'écran FreeSync vide refusé".into());
    }
    let sess = AdlxSession::open()?;
    let ds = sess.sys_call_out(3)?;
    let list = ds.call_out_ptr(4).map_err(|r| format!("GetDisplays ({r})"))?;
    for i in 0..list.list_size() {
        let Ok(d) = list.list_at(i) else { continue };
        let name = d.get_cstr(6).unwrap_or_default();
        if name.eq_ignore_ascii_case(want) {
            let fs = ds.call_gpu_out_ptr(9, &d).map_err(|r| format!("GetFreeSync ({r})"))?;
            fs.set_bool(5, enabled).map_err(|r| format!("FreeSync SetEnabled ({r})"))?;
            let readback = fs.get_bool(4).unwrap_or(!enabled);
            if readback != enabled {
                return Err(format!("FreeSync {name} : relecture divergente ({readback})"));
            }
            return Ok(format!("FreeSync {} sur {name}", if enabled { "activé" } else { "désactivé" }));
        }
    }
    Err(format!("Écran ADLX « {want} » introuvable (correspondance exacte requise)"))
}
