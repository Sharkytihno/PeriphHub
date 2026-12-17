//! Pilotage natif des ventilateurs GPU AMD via ADLX 1.5 (`amdadlx64.dll` depuis System32).
//!
//! LibreHardwareMonitor 0.9.6 utilise l'ancienne API ADL (`atiadlxx.dll`), inopérante sur
//! AMD RDNA 4 (RX 9070 / 9070 XT) et parfois instable sur RDNA 2/3. ADLX (`IADLXManualFanTuning`)
//! fonctionne directement en session utilisateur (sans droits administrateur), écrit la vraie
//! courbe matérielle 5 points + Zero RPM dans le pilote/firmware AMD, et remet uniquement les
//! ventilateurs d'origine via `IADLXManualFanTuning1::GetDefaultFanTuningStates` (sans jamais
//! toucher à l'undervolt ni à la limite de puissance).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::ffi::{c_char, c_void, CStr};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ADLX_OK: i32 = 0;
const ADLX_GPUTYPE_DISCRETE: i32 = 2;

const GPU_HOT_CORE: f64 = 88.0;
const GPU_OK_CORE: f64 = 80.0;
const GPU_HOT_SPOT: f64 = 102.0;
const GPU_OK_SPOT: f64 = 94.0;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IntRange {
    pub min: i32,
    pub max: i32,
    pub step: i32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FanPoint {
    pub t: i32,
    pub p: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GpuFanMode {
    Auto,
    Fixed,
    Curve,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GpuFanCfg {
    pub mode: GpuFanMode,
    #[serde(default = "default_pct")]
    pub pct: i32,
    #[serde(default = "default_true")]
    pub zero_rpm: bool,
    #[serde(default)]
    pub t: Vec<i32>,
    #[serde(default)]
    pub p: Vec<i32>,
}

fn default_pct() -> i32 {
    50
}
fn default_true() -> bool {
    true
}

impl Default for GpuFanCfg {
    fn default() -> Self {
        Self {
            mode: GpuFanMode::Auto,
            pct: 50,
            zero_rpm: true,
            t: vec![],
            p: vec![],
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn load_system32_adlx() -> Result<libloading::Library, String> {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let path = PathBuf::from(root).join("System32").join("amdadlx64.dll");
    if !path.is_file() {
        return Err("amdadlx64.dll absent".into());
    }
    unsafe { libloading::Library::new(&path) }.map_err(|e| format!("chargement amdadlx64.dll : {e}"))
}

// ---------- Bas niveau COM/vtable ADLX ----------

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
        if r == ADLX_OK && !out.is_null() {
            Ok(AdlxObj(out))
        } else {
            Err(r)
        }
    }

    fn call_gpu_out_ptr(&self, idx: usize, gpu: &AdlxObj) -> Result<AdlxObj, i32> {
        let mut out: *mut c_void = null_mut();
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32 =
                std::mem::transmute(self.fn_ptr(idx));
            f(self.0, gpu.0, &mut out)
        };
        if r == ADLX_OK && !out.is_null() {
            Ok(AdlxObj(out))
        } else {
            Err(r)
        }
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

    fn get_i32(&self, idx: usize) -> Result<i32, i32> {
        let mut v = 0i32;
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 =
                std::mem::transmute(self.fn_ptr(idx));
            f(self.0, &mut v)
        };
        if r == ADLX_OK { Ok(v) } else { Err(r) }
    }

    fn set_i32(&self, idx: usize, v: i32) -> Result<(), i32> {
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, i32) -> i32 =
                std::mem::transmute(self.fn_ptr(idx));
            f(self.0, v)
        };
        if r == ADLX_OK { Ok(()) } else { Err(r) }
    }

    fn get_f64(&self, idx: usize) -> Result<f64, i32> {
        let mut v = 0.0f64;
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut f64) -> i32 =
                std::mem::transmute(self.fn_ptr(idx));
            f(self.0, &mut v)
        };
        if r == ADLX_OK { Ok(v) } else { Err(r) }
    }

    fn get_bool(&self, idx: usize) -> Result<bool, i32> {
        let mut v = false;
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut bool) -> i32 =
                std::mem::transmute(self.fn_ptr(idx));
            f(self.0, &mut v)
        };
        if r == ADLX_OK { Ok(v) } else { Err(r) }
    }

    fn set_bool(&self, idx: usize, v: bool) -> Result<(), i32> {
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, bool) -> i32 =
                std::mem::transmute(self.fn_ptr(idx));
            f(self.0, v)
        };
        if r == ADLX_OK { Ok(()) } else { Err(r) }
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
            let f: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(self.fn_ptr(3));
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
        if r == ADLX_OK && !out.is_null() {
            Ok(AdlxObj(out))
        } else {
            Err(r)
        }
    }

    fn get_fan_ranges(&self) -> Result<(IntRange, IntRange), i32> {
        let mut spd = IntRange::default();
        let mut tmp = IntRange::default();
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut IntRange, *mut IntRange) -> i32 =
                std::mem::transmute(self.fn_ptr(3));
            f(self.0, &mut spd, &mut tmp)
        };
        if r == ADLX_OK { Ok((spd, tmp)) } else { Err(r) }
    }

    fn is_valid_fan_states(&self, list: &AdlxObj) -> Result<i32, i32> {
        let mut err_idx = -1i32;
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i32) -> i32 =
                std::mem::transmute(self.fn_ptr(6));
            f(self.0, list.0, &mut err_idx)
        };
        if r == ADLX_OK { Ok(err_idx) } else { Err(r) }
    }

    fn set_fan_states(&self, list: &AdlxObj) -> Result<(), i32> {
        let r: i32 = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
                std::mem::transmute(self.fn_ptr(7));
            f(self.0, list.0)
        };
        if r == ADLX_OK { Ok(()) } else { Err(r) }
    }
}

impl Drop for AdlxObj {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void) -> i32 =
                    std::mem::transmute(self.fn_ptr(1));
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
        let lib = load_system32_adlx()?;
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
                return Err(format!("ADLXQueryFullVersion ({r1})"));
            }
            let init: libloading::Symbol<InitFn> = lib
                .get(b"ADLXInitialize\0")
                .map_err(|e| format!("ADLXInitialize : {e}"))?;
            let r2 = init(ver, &mut sys);
            if r2 != ADLX_OK || sys.is_null() {
                return Err(format!("ADLXInitialize ({r2})"));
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
            Err(format!("IADLXSystem[{idx}] ({r})"))
        }
    }

    fn discrete_gpu(&self) -> Result<(AdlxObj, String, String), String> {
        let list = self.sys_call_out(1)?;
        let n = list.list_size();
        for i in 0..n {
            let g = list.list_at(i).map_err(|r| format!("GetGPUs.At({i}) ({r})"))?;
            if g.get_i32(5).unwrap_or(0) == ADLX_GPUTYPE_DISCRETE {
                let name = g.get_cstr(7).unwrap_or_else(|_| "AMD Radeon".into());
                let pnp = g.get_cstr(9).unwrap_or_default();
                return Ok((g, name, pnp));
            }
        }
        Err("aucun GPU dédié AMD détecté par ADLX".into())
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

fn read_states_list(list: &AdlxObj) -> Result<Vec<FanPoint>, String> {
    let n = list.list_size();
    let mut out = Vec::with_capacity(n as usize);
    for i in 0..n {
        let st = list.list_at(i).map_err(|r| format!("FanStates.At({i}) ({r})"))?;
        let p = st.get_i32(3).map_err(|r| format!("GetFanSpeed({i}) ({r})"))?;
        let t = st.get_i32(5).map_err(|r| format!("GetTemperature({i}) ({r})"))?;
        out.push(FanPoint { t, p });
    }
    Ok(out)
}

// ---------- Calculs de courbe (testés sans matériel) ----------

/// Interpole une courbe `(t, p)` à une température donnée.
pub fn eval_curve(pts: &[FanPoint], temp: f64) -> f64 {
    if pts.is_empty() {
        return 100.0;
    }
    if temp <= pts[0].t as f64 {
        return pts[0].p as f64;
    }
    for w in pts.windows(2) {
        if temp <= w[1].t as f64 {
            let dt = (w[1].t - w[0].t).max(1) as f64;
            let frac = (temp - w[0].t as f64) / dt;
            return w[0].p as f64 + frac * (w[1].p - w[0].p) as f64;
        }
    }
    pts.last().unwrap().p as f64
}

/// Construit exactement `count` points valides pour ADLX à partir d'une vitesse fixe `pct`.
pub fn fixed_points(pct: i32, count: usize, spd: IntRange, tmp: IntRange) -> Vec<FanPoint> {
    let count = count.max(2);
    let sp = pct.clamp(spd.min, spd.max);
    let t_lo = 30.clamp(tmp.min, tmp.max.saturating_sub(count as i32));
    let t_hi = 90.clamp(t_lo + count as i32 - 1, tmp.max);
    (0..count)
        .map(|i| {
            let t = if count == 1 {
                t_lo
            } else {
                t_lo + ((t_hi - t_lo) * i as i32) / (count as i32 - 1)
            };
            FanPoint { t, p: sp }
        })
        .collect()
}

/// Adapte une courbe utilisateur (2..8 points) au nombre exact de points exigé par le matériel AMD (souvent 5),
/// en garantissant des températures strictement croissantes dans `tmp` et des vitesses croissantes dans `spd`.
pub fn resample_curve(t_in: &[i32], p_in: &[i32], count: usize, spd: IntRange, tmp: IntRange) -> Vec<FanPoint> {
    let count = count.max(2);
    if t_in.is_empty() || t_in.len() != p_in.len() {
        return fixed_points(50, count, spd, tmp);
    }
    let mut src: Vec<FanPoint> = t_in
        .iter()
        .zip(p_in.iter())
        .map(|(&t, &p)| FanPoint { t, p })
        .collect();
    src.sort_by_key(|x| x.t);

    let mut out: Vec<FanPoint> = if src.len() == count {
        src
    } else {
        let t0 = src.first().unwrap().t.clamp(tmp.min, tmp.max);
        let t1 = src.last().unwrap().t.clamp(tmp.min, tmp.max);
        let span = (t1 - t0).max(count as i32 - 1);
        let t_start = t0.min(tmp.max - span);
        (0..count)
            .map(|i| {
                let t = t_start + (span * i as i32) / (count as i32 - 1);
                let p = eval_curve(&src, t as f64).round() as i32;
                FanPoint { t, p }
            })
            .collect()
    };

    // Bornes + températures strictement croissantes + vitesses croissantes
    for i in 0..out.len() {
        let max_here = tmp.max - (out.len() - 1 - i) as i32;
        let min_here = if i == 0 {
            tmp.min
        } else {
            (out[i - 1].t + 1).max(tmp.min)
        };
        out[i].t = out[i].t.clamp(min_here, max_here.max(min_here));
        let mut p = out[i].p.clamp(spd.min, spd.max);
        if i > 0 && p < out[i - 1].p {
            p = out[i - 1].p;
        }
        out[i].p = p;
    }
    out
}

pub fn states_match(a: &[FanPoint], b: &[FanPoint]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(x, y)| (x.t - y.t).abs() <= 1 && (x.p - y.p).abs() <= 1)
}

// ---------- Lecture et écriture matérielle ADLX ----------

#[derive(Clone, Debug)]
struct HwSnapshot {
    name: String,
    pnp: String,
    rpm: Option<i32>,
    temp_core: Option<f64>,
    temp_hotspot: Option<f64>,
    speed_range: IntRange,
    temp_range: IntRange,
    zero_rpm_supported: bool,
    zero_rpm: bool,
    default_zero_rpm: bool,
    states: Vec<FanPoint>,
    default_states: Vec<FanPoint>,
}

fn read_hw(fallback_def: &Option<(Vec<FanPoint>, bool)>) -> Result<HwSnapshot, String> {
    let sess = AdlxSession::open()?;
    let (gpu, name, pnp) = sess.discrete_gpu()?;
    let ts = sess.sys_call_out(8)?;
    let pm = sess.sys_call_out(9)?;

    let sup = ts.get_gpu_bool(10, &gpu).unwrap_or(false);
    if !sup {
        return Err(format!("{name} : pilotage manuel des ventilateurs non pris en charge par ADLX"));
    }
    let fan_raw = ts
        .call_gpu_out_ptr(16, &gpu)
        .map_err(|r| format!("GetManualFanTuning ({r})"))?;
    let fan = fan_raw.query_interface("IADLXManualFanTuning")?;
    let fan1 = fan_raw.query_interface("IADLXManualFanTuning1").ok();

    let (speed_range, temp_range) = fan
        .get_fan_ranges()
        .map_err(|r| format!("GetFanTuningRanges ({r})"))?;
    let zero_rpm_supported = fan.get_bool(8).unwrap_or(false);
    let zero_rpm = if zero_rpm_supported {
        fan.get_bool(9).unwrap_or(false)
    } else {
        false
    };

    let cur_list = fan
        .call_out_ptr(4)
        .map_err(|r| format!("GetFanTuningStates ({r})"))?;
    let states = read_states_list(&cur_list)?;

    let (default_states, default_zero_rpm) = if let Some(ref f1) = fan1 {
        let ds = f1
            .call_out_ptr(23)
            .ok()
            .and_then(|l| read_states_list(&l).ok())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| {
                fallback_def
                    .as_ref()
                    .map(|(s, _)| s.clone())
                    .unwrap_or_else(|| states.clone())
            });
        let dz = if zero_rpm_supported {
            f1.get_bool(27).unwrap_or(zero_rpm)
        } else {
            false
        };
        (ds, dz)
    } else if let Some((s, z)) = fallback_def {
        (s.clone(), *z)
    } else {
        (states.clone(), zero_rpm)
    };

    let (rpm, temp_core, temp_hotspot) = match pm.call_gpu_out_ptr(18, &gpu) {
        Ok(m) => (
            m.get_i32(11).ok().map(|v| v.max(0)),
            m.get_f64(7).ok().filter(|v| *v > 0.0 && *v < 130.0),
            m.get_f64(8).ok().filter(|v| *v > 0.0 && *v < 130.0),
        ),
        Err(_) => (None, None, None),
    };

    Ok(HwSnapshot {
        name,
        pnp,
        rpm,
        temp_core,
        temp_hotspot,
        speed_range,
        temp_range,
        zero_rpm_supported,
        zero_rpm,
        default_zero_rpm,
        states,
        default_states,
    })
}

fn write_hw(target_states: &[FanPoint], target_zero_rpm: bool) -> Result<(Vec<FanPoint>, bool), String> {
    let sess = AdlxSession::open()?;
    let (gpu, name, _) = sess.discrete_gpu()?;
    let ts = sess.sys_call_out(8)?;
    if !ts.get_gpu_bool(10, &gpu).unwrap_or(false) {
        return Err(format!("{name} : pilotage manuel des ventilateurs non pris en charge"));
    }
    let fan_raw = ts
        .call_gpu_out_ptr(16, &gpu)
        .map_err(|r| format!("GetManualFanTuning ({r})"))?;
    let fan = fan_raw.query_interface("IADLXManualFanTuning")?;
    let zero_sup = fan.get_bool(8).unwrap_or(false);

    // Si on désactive Zero RPM, on le fait AVANT la courbe (certains pilotes l'exigent)
    if zero_sup && !target_zero_rpm {
        let _ = fan.set_bool(10, false);
    }

    let list = fan
        .call_out_ptr(4)
        .map_err(|r| format!("GetFanTuningStates ({r})"))?;
    let cnt = list.list_size() as usize;
    if cnt != target_states.len() {
        return Err(format!(
            "nombre de points ADLX inattendu (matériel {cnt}, fourni {})",
            target_states.len()
        ));
    }
    for (i, pt) in target_states.iter().enumerate() {
        let st = list.list_at(i as u32).map_err(|r| format!("At({i}) ({r})"))?;
        st.set_i32(6, pt.t).map_err(|r| format!("SetTemperature({i}, {}) ({r})", pt.t))?;
        st.set_i32(4, pt.p).map_err(|r| format!("SetFanSpeed({i}, {}) ({r})", pt.p))?;
    }

    let err_idx = fan
        .is_valid_fan_states(&list)
        .map_err(|r| format!("IsValidFanTuningStates ({r})"))?;
    if err_idx >= 0 {
        return Err(format!("courbe GPU refusée par le pilote AMD (point {err_idx})"));
    }
    fan.set_fan_states(&list)
        .map_err(|r| format!("SetFanTuningStates ({r})"))?;

    if zero_sup {
        let _ = fan.set_bool(10, target_zero_rpm);
    }

    // Relecture matérielle immédiate pour vérification
    let verify_list = fan
        .call_out_ptr(4)
        .map_err(|r| format!("relecture GetFanTuningStates ({r})"))?;
    let readback = read_states_list(&verify_list)?;
    let rb_zero = if zero_sup {
        fan.get_bool(9).unwrap_or(target_zero_rpm)
    } else {
        false
    };
    if !states_match(&readback, target_states) {
        return Err("relecture ADLX divergente : la carte n'a pas conservé la consigne".into());
    }
    Ok((readback, rb_zero))
}

// ---------- Gestionnaire d'état, persistance, supervision & sécurité ----------

struct Inner {
    cfg: GpuFanCfg,
    cfg_path: Option<PathBuf>,
    fallback_def: Option<(Vec<FanPoint>, bool)>,
    panic: bool,
    test_until: Option<Instant>,
    test_pct: i32,
    last_error: Option<String>,
    available: Option<bool>,
}

#[derive(Clone)]
pub struct GpuFans(Arc<Mutex<Inner>>);

impl Default for GpuFans {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Inner {
            cfg: GpuFanCfg::default(),
            cfg_path: None,
            fallback_def: None,
            panic: false,
            test_until: None,
            test_pct: 75,
            last_error: None,
            available: None,
        })))
    }
}

impl Inner {
    fn load(&mut self, path: PathBuf) {
        self.cfg_path = Some(path.clone());
        if let Ok(txt) = std::fs::read_to_string(&path) {
            if let Ok(c) = serde_json::from_str::<GpuFanCfg>(&txt) {
                self.cfg = c;
            }
        }
    }

    fn save(&self) {
        let Some(ref path) = self.cfg_path else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(txt) = serde_json::to_string_pretty(&self.cfg) {
            let _ = std::fs::write(path, txt);
        }
    }

    fn desired(&self, hw: &HwSnapshot) -> (Vec<FanPoint>, bool) {
        let cnt = hw.states.len().max(2);
        if self.panic {
            return (fixed_points(100, cnt, hw.speed_range, hw.temp_range), false);
        }
        if let Some(until) = self.test_until {
            if Instant::now() < until {
                return (fixed_points(self.test_pct, cnt, hw.speed_range, hw.temp_range), false);
            }
        }
        match self.cfg.mode {
            GpuFanMode::Auto => (hw.default_states.clone(), hw.default_zero_rpm),
            GpuFanMode::Fixed => (
                fixed_points(self.cfg.pct, cnt, hw.speed_range, hw.temp_range),
                false,
            ),
            GpuFanMode::Curve => (
                resample_curve(&self.cfg.t, &self.cfg.p, cnt, hw.speed_range, hw.temp_range),
                self.cfg.zero_rpm && hw.zero_rpm_supported,
            ),
        }
    }

    fn update_panic(&mut self, hw: &HwSnapshot) {
        let core = hw.temp_core.unwrap_or(0.0);
        let spot = hw.temp_hotspot.unwrap_or(0.0);
        if core >= GPU_HOT_CORE || spot >= GPU_HOT_SPOT {
            self.panic = true;
        } else if core < GPU_OK_CORE && spot < GPU_OK_SPOT {
            self.panic = false;
        }
    }

    fn apply_now(&mut self, force: bool) -> Result<HwSnapshot, String> {
        let mut hw = read_hw(&self.fallback_def)?;
        self.available = Some(true);
        if self.fallback_def.is_none() {
            self.fallback_def = Some((hw.default_states.clone(), hw.default_zero_rpm));
        }
        self.update_panic(&hw);

        // Fin d'essai temporaire ?
        let mut test_expired = false;
        if let Some(until) = self.test_until {
            if Instant::now() >= until {
                self.test_until = None;
                test_expired = true;
            }
        }

        let need_apply = force || test_expired || self.panic || self.test_until.is_some() || self.cfg.mode != GpuFanMode::Auto;
        if need_apply {
            let (want_states, want_zero) = self.desired(&hw);
            let zero_diff = hw.zero_rpm_supported && hw.zero_rpm != want_zero;
            if force || test_expired || !states_match(&hw.states, &want_states) || zero_diff {
                let (rb_states, rb_zero) = write_hw(&want_states, want_zero)?;
                hw.states = rb_states;
                hw.zero_rpm = rb_zero;
            }
        }
        self.last_error = None;
        Ok(hw)
    }

    fn to_json(&self, hw: &HwSnapshot) -> Value {
        let (want_states, want_zero) = self.desired(hw);
        let hw_match = states_match(&hw.states, &want_states)
            && (!hw.zero_rpm_supported || hw.zero_rpm == want_zero);
        let eff_temp = hw.temp_hotspot.or(hw.temp_core);
        let target_pct = if hw.zero_rpm && hw.rpm == Some(0) && self.cfg.mode != GpuFanMode::Fixed && self.test_until.is_none() && !self.panic {
            0
        } else {
            eff_temp
                .map(|t| eval_curve(&hw.states, t).round() as i32)
                .unwrap_or_else(|| hw.states.first().map(|x| x.p).unwrap_or(0))
        };
        let test_rem_ms = self
            .test_until
            .and_then(|u| u.checked_duration_since(Instant::now()))
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);

        json!({
            "available": true,
            "backend": "ADLX",
            "name": hw.name,
            "pnp": hw.pnp,
            "rpm": hw.rpm,
            "tempCore": hw.temp_core.map(|v| (v * 10.0).round() / 10.0),
            "tempHotspot": hw.temp_hotspot.map(|v| (v * 10.0).round() / 10.0),
            "speedRange": hw.speed_range,
            "tempRange": hw.temp_range,
            "zeroRpmSupported": hw.zero_rpm_supported,
            "zeroRpm": hw.zero_rpm,
            "defaultZeroRpm": hw.default_zero_rpm,
            "states": hw.states,
            "defaultStates": hw.default_states,
            "duty": target_pct,
            "cfg": self.cfg,
            "panic": self.panic,
            "verified": hw_match,
            "testingMs": test_rem_ms,
            "error": self.last_error,
        })
    }
}

impl GpuFans {
    pub fn init(&self, config_dir: Option<&Path>) {
        let mut s = self.0.lock().unwrap();
        if let Some(dir) = config_dir {
            s.load(dir.join("gpu_fans.json"));
        }
        // Si un réglage manuel était enregistré, on le réapplique au démarrage
        if s.cfg.mode != GpuFanMode::Auto {
            if let Err(e) = s.apply_now(true) {
                s.last_error = Some(e);
            }
        }
    }

    /// Boucle de supervision : veille/reprise, dérive Adrenalin, expiration des tests et sécurité thermique.
    pub fn start_supervisor(&self) {
        let me = self.clone();
        std::thread::spawn(move || {
            let mut last_wall = std::time::SystemTime::now();
            loop {
                let fast = {
                    let s = me.0.lock().unwrap();
                    s.test_until.is_some()
                };
                std::thread::sleep(Duration::from_secs(if fast { 1 } else { 5 }));

                let now_wall = std::time::SystemTime::now();
                let woke = now_wall
                    .duration_since(last_wall)
                    .map(|d| d > Duration::from_secs(15))
                    .unwrap_or(false);
                last_wall = now_wall;

                let mut s = me.0.lock().unwrap();
                let active = s.cfg.mode != GpuFanMode::Auto || s.test_until.is_some() || s.panic;
                if !active {
                    continue;
                }
                if s.available == Some(false) && !woke {
                    continue;
                }
                if let Err(e) = s.apply_now(woke) {
                    s.last_error = Some(e);
                }
            }
        });
    }

    pub fn state(&self) -> Value {
        let mut s = self.0.lock().unwrap();
        match read_hw(&s.fallback_def) {
            Ok(hw) => {
                s.available = Some(true);
                if s.fallback_def.is_none() {
                    s.fallback_def = Some((hw.default_states.clone(), hw.default_zero_rpm));
                }
                s.update_panic(&hw);
                s.to_json(&hw)
            }
            Err(e) => {
                if e.contains("absent") || e.contains("aucun GPU") {
                    s.available = Some(false);
                }
                json!({ "available": false, "reason": e })
            }
        }
    }

    pub fn set(&self, mut cfg: GpuFanCfg) -> Result<Value, String> {
        if cfg.mode == GpuFanMode::Curve {
            if cfg.t.len() < 2 || cfg.t.len() > 8 || cfg.t.len() != cfg.p.len() {
                return Err("courbe GPU : 2 à 8 points attendus".into());
            }
            if cfg.t.windows(2).any(|w| w[0] >= w[1]) {
                return Err("courbe GPU : températures croissantes attendues".into());
            }
            for i in 1..cfg.p.len() {
                if cfg.p[i] < cfg.p[i - 1] {
                    cfg.p[i] = cfg.p[i - 1];
                }
            }
        }
        cfg.pct = cfg.pct.clamp(0, 100);

        let mut s = self.0.lock().unwrap();
        s.test_until = None;
        s.cfg = cfg;
        let hw = match s.apply_now(true) {
            Ok(h) => {
                s.save();
                h
            }
            Err(e) => {
                s.last_error = Some(e.clone());
                return Err(e);
            }
        };
        Ok(s.to_json(&hw))
    }

    pub fn test_pulse(&self, pct: i32, sec: u64) -> Result<Value, String> {
        let mut s = self.0.lock().unwrap();
        s.test_pct = pct.clamp(30, 100);
        s.test_until = Some(Instant::now() + Duration::from_secs(sec.clamp(1, 10)));
        let hw = match s.apply_now(true) {
            Ok(h) => h,
            Err(e) => {
                s.test_until = None;
                s.last_error = Some(e.clone());
                return Err(e);
            }
        };
        Ok(s.to_json(&hw))
    }

    pub fn reset(&self) -> Result<Value, String> {
        self.set(GpuFanCfg::default())
    }

    /// En quittant PeriphHub : annule tout essai temporaire en cours pour ne pas laisser la carte bloquée à 75 %.
    pub fn on_exit(&self) {
        if let Ok(mut s) = self.0.lock() {
            if s.test_until.take().is_some() {
                let _ = s.apply_now(true);
            }
        }
    }
}

/// Diagnostic lecture seule en ligne de commande (`--gpu-fans-test`)
pub fn read_cli() -> Value {
    match read_hw(&None) {
        Ok(hw) => json!({
            "available": true,
            "backend": "ADLX",
            "name": hw.name,
            "pnp": hw.pnp,
            "rpm": hw.rpm,
            "tempCore": hw.temp_core,
            "tempHotspot": hw.temp_hotspot,
            "speedRange": hw.speed_range,
            "tempRange": hw.temp_range,
            "zeroRpmSupported": hw.zero_rpm_supported,
            "zeroRpm": hw.zero_rpm,
            "defaultZeroRpm": hw.default_zero_rpm,
            "states": hw.states,
            "defaultStates": hw.default_states,
        }),
        Err(e) => json!({ "available": false, "error": e }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPD: IntRange = IntRange { min: 15, max: 100, step: 1 };
    const TMP: IntRange = IntRange { min: 25, max: 100, step: 1 };

    #[test]
    fn fixe_genere_5_points_valides_clamps() {
        let pts = fixed_points(5, 5, SPD, TMP);
        assert_eq!(pts.len(), 5);
        assert!(pts.iter().all(|x| x.p == 15));
        assert!(pts.windows(2).all(|w| w[0].t < w[1].t));
        assert!(pts.first().unwrap().t >= 25 && pts.last().unwrap().t <= 100);
    }

    #[test]
    fn reechantillonnage_4_vers_5_points() {
        let pts = resample_curve(&[35, 55, 70, 80], &[30, 50, 75, 100], 5, SPD, TMP);
        assert_eq!(pts.len(), 5);
        assert!(pts.windows(2).all(|w| w[0].t < w[1].t));
        assert!(pts.windows(2).all(|w| w[0].p <= w[1].p));
        assert_eq!(pts[0].t, 35);
        assert_eq!(pts[0].p, 30);
        assert_eq!(pts[4].t, 80);
        assert_eq!(pts[4].p, 100);
    }

    #[test]
    fn courbe_5_points_conservee_et_bornee() {
        let pts = resample_curve(&[20, 45, 60, 75, 105], &[10, 40, 35, 80, 100], 5, SPD, TMP);
        assert_eq!(pts.len(), 5);
        assert_eq!(pts[0].t, 25);
        assert_eq!(pts[0].p, 15);
        assert_eq!(pts[2].p, 40); // non décroissant
        assert_eq!(pts[4].t, 100);
    }

    #[test]
    fn evaluation_courbe_lineaire() {
        let pts = vec![FanPoint { t: 40, p: 20 }, FanPoint { t: 80, p: 100 }];
        assert_eq!(eval_curve(&pts, 30.0), 20.0);
        assert_eq!(eval_curve(&pts, 60.0), 60.0);
        assert_eq!(eval_curve(&pts, 90.0), 100.0);
    }
}
