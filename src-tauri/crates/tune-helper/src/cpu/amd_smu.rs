//! Backend natif AMD Ryzen Curve Optimizer via le pilote signé PawnIO + module signé `RyzenSMU.bin`
//! (PawnIO.Modules 0.2.12). Zéro pilote vulnérable, 100 % compatible HVCI/VBS/anti-triche.
//!
//! Correctifs v2.2 (C2, C4, I21) :
//! - Vermeer (Zen 3 / Ryzen 5000) FERMÉ à l'écriture (lecture seule) : évite toute collision d'opcode `0x06` !
//! - Raphael (Zen 4) marqué explicitement `hardware_beta_required = true` (seul Zen 5 Granite Ridge validé en réel).
//! - Lecture initiale de TOUS les cœurs obligatoire avant écriture (`?`, jamais de `None` silencieux) +
//!   validation bornes `-50..=0` sur les valeurs `before` avant rollback atomique.

use crate::cpu::{CpuSnapshot, CpuVendor};
use crate::win::wide;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use tune_core::bounds::{AmdCoTarget, AMD_CO_MAX, AMD_CO_MIN};
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_ABANDONED,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::SystemInformation::{
    GetLogicalProcessorInformation, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows_sys::Win32::System::IO::DeviceIoControl;

const RYZEN_SMU_BIN: &[u8] = include_bytes!("../../resources/RyzenSMU.bin");

const fn pawn_ctl(func: u32) -> u32 {
    (41394 << 16) | (func << 2)
}
const IOCTL_LOAD: u32 = pawn_ctl(0x821);
const IOCTL_EXEC: u32 = pawn_ctl(0x841);

// Énumération CodeName de RyzenSMU.p (CPU_Colfax = 0)
const CODE_VERMEER: u64 = 11;
const CODE_RAPHAEL: u64 = 16;
const CODE_GRANITE_RIDGE: u64 = 17;

// Opcodes RSMU / MP1 exclusivement pour Zen 4 (Raphael) et Zen 5 (Granite Ridge)
const RSMU_GET_DLDO_PSM_MARGIN: u32 = 0xD5;
const RSMU_SET_DLDO_PSM_MARGIN: u32 = 0x06;
const MP1_ADDR_MSG: u32 = 0x3B10530;
const MP1_ADDR_RSP: u32 = 0x3B1057C;
const MP1_ADDR_ARG: u32 = 0x3B109C4;
const MP1_SET_DLDO_PSM_MARGIN: u32 = 0x35;
const SMU_RETRIES_MAX: u32 = 8096;

pub(crate) struct PawnHandle(HANDLE);

impl PawnHandle {
    pub(crate) fn open_with_module(module_bytes: &[u8], module_name: &str) -> Result<Self, String> {
        let path = wide(r"\\?\GLOBALROOT\Device\PawnIO");
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null_mut(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            let e = std::io::Error::last_os_error();
            return Err(match e.raw_os_error() {
                Some(2) | Some(3) => "Pilote signé PawnIO non installé ou arrêté".into(),
                Some(5) => "Droits administrateur (ou service PeriphHubTuneSvc) requis pour accéder à PawnIO".into(),
                _ => format!("Ouverture PawnIO impossible : {e}"),
            });
        }
        let p = Self(h);
        p.ioctl(IOCTL_LOAD, module_bytes, &mut [])
            .map_err(|e| format!("Chargement module PawnIO {module_name} : {e}"))?;
        Ok(p)
    }

    fn ioctl(&self, code: u32, input: &[u8], out: &mut [u8]) -> Result<usize, String> {
        let mut n = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                code,
                input.as_ptr() as *const c_void,
                input.len() as u32,
                out.as_mut_ptr() as *mut c_void,
                out.len() as u32,
                &mut n,
                null_mut(),
            )
        };
        if ok == 0 { Err(std::io::Error::last_os_error().to_string()) } else { Ok(n as usize) }
    }

    pub(crate) fn exec(&self, name: &str, args: &[u64], n_out: usize) -> Result<Vec<u64>, String> {
        let mut input = vec![0u8; 32];
        let nb = name.as_bytes();
        input[..nb.len().min(32)].copy_from_slice(&nb[..nb.len().min(32)]);
        for a in args {
            input.extend_from_slice(&a.to_le_bytes());
        }
        let mut out = vec![0u8; n_out * 8];
        self.ioctl(IOCTL_EXEC, &input, &mut out)
            .map_err(|e| format!("{name} : {e}"))?;
        Ok(out.as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect())
    }
}

impl Drop for PawnHandle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

struct PciLock(HANDLE);

impl PciLock {
    fn take() -> Result<Self, String> {
        let name = wide(r"Global\Access_PCI");
        let h = unsafe { CreateMutexW(null_mut(), 0, name.as_ptr()) };
        if h.is_null() {
            return Err(format!("verrou Access_PCI : {}", std::io::Error::last_os_error()));
        }
        let r = unsafe { WaitForSingleObject(h, 5000) };
        if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
            Ok(Self(h))
        } else {
            unsafe { CloseHandle(h) };
            Err("verrou Access_PCI : délai dépassé (5 s)".into())
        }
    }
}

impl Drop for PciLock {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

pub fn physical_cores() -> Result<u32, String> {
    let mut len = 0u32;
    unsafe { GetLogicalProcessorInformation(null_mut(), &mut len) };
    let sz = size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
    let n = len as usize / sz + 1;
    let mut buf: Vec<SYSTEM_LOGICAL_PROCESSOR_INFORMATION> = Vec::with_capacity(n);
    len = (n * sz) as u32;
    if unsafe { GetLogicalProcessorInformation(buf.as_mut_ptr(), &mut len) } == 0 {
        return Err(format!("topologie CPU : {}", std::io::Error::last_os_error()));
    }
    unsafe { buf.set_len(len as usize / sz) };
    Ok(buf.iter().filter(|i| i.Relationship == RelationProcessorCore).count() as u32)
}

pub fn core_mask(core: u32) -> u32 {
    ((core / 8) << 28) | ((core % 8) << 20)
}

pub fn margin_arg(core: u32, v: i32) -> u32 {
    let m = ((if v < 0 { 0x100000 } else { 0 }) + v) as u32 & 0xFFFF;
    (core_mask(core) & 0xFFF0_0000) | m
}

/// Vérifie si le périphérique PawnIO accepte réellement une ouverture (pas seulement la version du fichier, GPT B2).
pub fn probe_pawnio_device_ready() -> bool {
    PawnHandle::open_with_module(RYZEN_SMU_BIN, "RyzenSMU").is_ok()
}

struct SmuCtx {
    pawn: PawnHandle,
    code_name: u64,
    cores: u32,
}

impl SmuCtx {
    fn open() -> Result<Self, String> {
        let pawn = PawnHandle::open_with_module(RYZEN_SMU_BIN, "RyzenSMU")?;
        let code_name = pawn.exec("ioctl_get_code_name", &[], 1)?[0];
        let cores = physical_cores()?;
        Ok(Self { pawn, code_name, cores })
    }

    /// (libellé, écriture autorisée, bêta matérielle requise).
    /// Correctif C4 + I21 + N8 :
    /// - Granite Ridge (Zen 5, 8 cœurs mono-CCD) : ouvert à l'écriture en bêta matérielle.
    /// - Granite Ridge (Zen 5, 16 cœurs double-CCD) : bêta matérielle dédiée requise (second CCD non qualifié -> fermé).
    /// - Raphael (Zen 4) & Vermeer (Zen 3) : STRICTEMENT FERMÉS à l'écriture (lecture seule).
    fn codename_policy(&self) -> (&'static str, bool, bool) {
        match self.code_name {
            CODE_GRANITE_RIDGE if self.cores == 8 => ("Granite Ridge (Zen 5 / Ryzen 9000 · 8 cœurs)", true, false),
            CODE_GRANITE_RIDGE => ("Granite Ridge (Zen 5 double-CCD — bêta matérielle requise)", false, true),
            CODE_RAPHAEL => ("Raphael (Zen 4 / Ryzen 7000 — bêta matérielle requise)", false, true),
            CODE_VERMEER => ("Vermeer (Zen 3 / Ryzen 5000 — lecture seule, opcodes non qualifiés)", false, true),
            _ => ("AMD Ryzen (famille non ouverte à l'écriture)", false, true),
        }
    }

    fn rsmu(&self, msg: u32, args: [u32; 6]) -> Result<[u32; 6], String> {
        let mut input = vec![msg as u64];
        input.extend(args.iter().map(|a| *a as u64));
        let out = self.pawn.exec("ioctl_send_smu_command", &input, 6)?;
        let mut r = [0u32; 6];
        for i in 0..6 {
            r[i] = out[i] as u32;
        }
        Ok(r)
    }

    fn read_reg(&self, addr: u32) -> Result<u32, String> {
        Ok(self.pawn.exec("ioctl_read_smu_register", &[addr as u64], 1)?[0] as u32)
    }

    fn write_reg(&self, addr: u32, v: u32) -> Result<(), String> {
        self.pawn.exec("ioctl_write_smu_register", &[addr as u64, v as u64], 0).map(drop)
    }

    fn mp1(&self, msg: u32, args: [u32; 6]) -> Result<[u32; 6], String> {
        let mut v = 0;
        for _ in 0..SMU_RETRIES_MAX {
            v = self.read_reg(MP1_ADDR_RSP)?;
            if v != 0 { break; }
        }
        if v == 0 { return Err("MP1 occupé".into()); }
        self.write_reg(MP1_ADDR_RSP, 0)?;
        for (i, a) in args.iter().enumerate() {
            self.write_reg(MP1_ADDR_ARG + 4 * i as u32, *a)?;
        }
        self.write_reg(MP1_ADDR_MSG, msg)?;
        v = 0;
        for _ in 0..SMU_RETRIES_MAX {
            v = self.read_reg(MP1_ADDR_RSP)?;
            if v != 0 { break; }
        }
        match v {
            0 => return Err("MP1 délai dépassé".into()),
            1 => {}
            0xFC => return Err("MP1 occupé (0xFC)".into()),
            0xFD => return Err("MP1 prérequis refusé (0xFD)".into()),
            0xFE => return Err("MP1 commande inconnue (0xFE)".into()),
            x => return Err(format!("MP1 échec (0x{x:X})")),
        }
        let mut r = [0u32; 6];
        for (i, slot) in r.iter_mut().enumerate() {
            *slot = self.read_reg(MP1_ADDR_ARG + 4 * i as u32)?;
        }
        Ok(r)
    }

    fn get_co(&self, core: u32) -> Result<i32, String> {
        let _lock = PciLock::take()?;
        let r = self.rsmu(RSMU_GET_DLDO_PSM_MARGIN, [core_mask(core), 0, 0, 0, 0, 0])?;
        Ok(r[0] as i32)
    }

    fn set_co_zen5(&self, core: u32, v: i32) -> Result<&'static str, String> {
        if !(AMD_CO_MIN..=AMD_CO_MAX).contains(&v) {
            return Err(format!("valeur CO {v} hors bornes sûres ({AMD_CO_MIN}..={AMD_CO_MAX})"));
        }
        let arg = margin_arg(core, v);
        let mp1_ok = {
            let _lock = PciLock::take()?;
            self.mp1(MP1_SET_DLDO_PSM_MARGIN, [arg, 0, 0, 0, 0, 0]).is_ok()
        };
        if mp1_ok && self.get_co(core)? == v {
            return Ok("MP1");
        }
        {
            let _lock = PciLock::take()?;
            self.rsmu(RSMU_SET_DLDO_PSM_MARGIN, [arg, 0, 0, 0, 0, 0])?;
        }
        let lu = self.get_co(core)?;
        if lu == v {
            Ok("RSMU")
        } else {
            Err(format!("cœur {core} : écrit {v}, relu {lu}"))
        }
    }
}

pub fn read_current_co_offsets() -> Result<Vec<i32>, String> {
    let ctx = SmuCtx::open()?;
    if ctx.code_name != CODE_GRANITE_RIDGE && ctx.code_name != CODE_RAPHAEL {
        return Err("Lecture CO SMU non qualifiée pour cette famille AMD".into());
    }
    let mut vals = Vec::with_capacity(ctx.cores as usize);
    for c in 0..ctx.cores {
        let v = ctx.get_co(c)?;
        if !(AMD_CO_MIN..=AMD_CO_MAX).contains(&v) {
            return Err(format!("Valeur CO lue hors plage sûre sur cœur {c} : {v}"));
        }
        vals.push(v);
    }
    Ok(vals)
}

pub fn read_amd_snapshot(name: &str, cores: u32) -> Result<CpuSnapshot, String> {
    let ctx = SmuCtx::open()?;
    let (label, writable, beta) = ctx.codename_policy();
    let offsets = if ctx.code_name == CODE_GRANITE_RIDGE || ctx.code_name == CODE_RAPHAEL {
        let mut vals = Vec::with_capacity(ctx.cores as usize);
        for c in 0..ctx.cores {
            vals.push(ctx.get_co(c)?);
        }
        Some(vals)
    } else {
        None
    };

    Ok(CpuSnapshot {
        vendor: CpuVendor::Amd,
        name: name.to_string(),
        physical_cores: cores.max(ctx.cores),
        pawnio_ready: true,
        tuning_supported: writable,
        hardware_beta_required: beta,
        status_note: if writable {
            format!("{label} prêt via PawnIO signé (RyzenSMU).")
        } else {
            format!("{label} : écriture désactivée (seul Ryzen 9000 Zen 5 8/16 cœurs est qualifié sur matériel réel).")
        },
        amd_codename: Some(label.to_string()),
        amd_co_offsets: offsets,
        intel_uvp_locked: None,
        intel_pl_locked: None,
        intel_pl1_watts: None,
        intel_pl2_watts: None,
    })
}

/// Applique les offsets Curve Optimizer sur Zen 5 avec lecture initiale OBLIGATOIRE (C2, C4),
/// validation des valeurs `before` et rollback atomique incluant le cœur courant.
/// Lorsque `allow_qualify == true`, autorise uniquement le test doux sur Zen 4 (Raphael) et
/// Zen 5 double-CCD (12/16 cœurs), JAMAIS sur Zen 3 (Vermeer, opcodes non vérifiés).
pub fn apply_co_offsets_with_override(
    target: &AmdCoTarget,
    allow_qualify: bool,
) -> Result<(String, Vec<i32>), String> {
    let ctx = SmuCtx::open()?;
    let (label, writable, _) = ctx.codename_policy();
    // Masque `core_mask(core)` exact uniquement pour CCD complet sans cœurs désactivés en usine (8 ou 16 cœurs).
    // Les puces à cœurs fusionnés (6 ou 12 cœurs) seront ouvertes une fois la carte de topologie CCD/APIC lue.
    let topology_supported = matches!(ctx.cores, 8 | 16);
    let qualify_eligible = allow_qualify
        && topology_supported
        && (ctx.code_name == CODE_GRANITE_RIDGE || ctx.code_name == CODE_RAPHAEL);
    if !writable && !qualify_eligible {
        return Err(format!("Écriture Curve Optimizer refusée : {label} ({} cœurs)", ctx.cores));
    }
    target.validate(ctx.cores)?;

    // Lecture initiale complète obligatoire : un seul cœur illisible ou hors bornes -> refus immédiat (C2/C4)
    let mut before = Vec::with_capacity(ctx.cores as usize);
    for c in 0..ctx.cores {
        let v = ctx.get_co(c).map_err(|e| format!("lecture initiale CO cœur {c} impossible : {e}"))?;
        if !(AMD_CO_MIN..=AMD_CO_MAX).contains(&v) {
            return Err(format!("valeur initiale CO cœur {c} = {v} hors bornes sûres ({AMD_CO_MIN}..={AMD_CO_MAX}) : écriture refusée"));
        }
        before.push(v);
    }

    let mut touched: Vec<u32> = Vec::new();
    let mut ways: Vec<String> = Vec::new();

    let rollback_all = |touched: &[u32]| -> String {
        let mut rb = Vec::new();
        for &c in touched.iter().rev() {
            let old_v = before[c as usize];
            match ctx.set_co_zen5(c, old_v) {
                Ok(_) => rb.push(format!("{c}:{old_v}=OK")),
                Err(e) => rb.push(format!("{c}:{old_v}=ERR({e})")),
            }
        }
        rb.join(" ")
    };

    for (i, &val) in target.per_core.iter().enumerate() {
        let c = i as u32;
        touched.push(c);
        match ctx.set_co_zen5(c, val) {
            Ok(way) => ways.push(format!("{c}:{val}({way})")),
            Err(e) => {
                let rb = rollback_all(&touched);
                return Err(format!("Échec CO cœur {c} ({e}) ; rollback [{rb}]"));
            }
        }
    }

    for (i, &val) in target.per_core.iter().enumerate() {
        let after = ctx.get_co(i as u32).ok();
        if after != Some(val) {
            let rb = rollback_all(&touched);
            return Err(format!(
                "Relecture finale CO divergente sur cœur {i} (attendu {val}, relu {after:?}) ; rollback [{rb}]"
            ));
        }
    }

    Ok((
        format!("Curve Optimizer appliqué et relu {}/{} ({})", ctx.cores, ctx.cores, ways.join(" ")),
        before,
    ))
}

pub fn apply_co_offsets(target: &AmdCoTarget) -> Result<(String, Vec<i32>), String> {
    apply_co_offsets_with_override(target, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smu_mask_and_margin_encoding_match_zen5_spec() {
        assert_eq!(core_mask(0), 0x0000_0000);
        assert_eq!(core_mask(7), 0x0070_0000);
        assert_eq!(core_mask(8), 0x1000_0000);
        assert_eq!(margin_arg(0, -15), 0x0000_FFF1);
        assert_eq!(margin_arg(3, -27), 0x0030_FFE5);
        assert_eq!(margin_arg(0, 0), 0x0000_0000);
    }
}
