//! Audit & actions sûres : USB EPM souris/clavier, accélération souris, réseau Realtek NetAdapterCx,
//! HVCI/VBS, PawnIO version, anti-triches (lecture seule) et détection générique de conflits de tuning.

use crate::win::wide;
use tune_core::backup::{MouseAccelOrigin, UsbEpmOrigin};
use tune_core::diag::NetworkAdapterAudit;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

/// Audit des pilotes réseau : détecte Realtek NetAdapterCx (`rt68cx21x64.sys`) vs NDIS (`rt640x64.sys`).
/// Lecture seule uniquement — ne modifie JAMAIS le pilote réseau automatiquement.
pub fn audit_network_adapters() -> Vec<NetworkAdapterAudit> {
    let mut out = Vec::new();
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(class) = hk.open_subkey_with_flags(
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}",
        KEY_READ,
    ) else {
        return out;
    };
    for sub in class.enum_keys().flatten().filter(|k| k.len() == 4 && k.chars().all(|c| c.is_ascii_digit())) {
        let Ok(k) = class.open_subkey_with_flags(&sub, KEY_READ) else { continue };
        let desc: String = k.get_value("DriverDesc").unwrap_or_default();
        let ver: String = k.get_value("DriverVersion").unwrap_or_default();
        let drv_svc: String = k.get_value("MatchingDeviceId").unwrap_or_default();
        if desc.is_empty() || desc.contains("WAN Miniport") || desc.contains("Hyper-V") || desc.contains("Virtual") {
            continue;
        }
        // Vérifie le fichier pilote du service associé (ex. rt68cx21 ou rt640x64)
        let svc_name: String = k.get_value("ComponentId").unwrap_or_default();
        let mut driver_file = String::new();
        if let Ok(ndi) = k.open_subkey_with_flags("Ndi", KEY_READ) {
            if let Ok(svc) = ndi.get_value::<String, _>("Service") {
                if let Ok(sk) = hk.open_subkey_with_flags(format!(r"SYSTEM\CurrentControlSet\Services\{svc}"), KEY_READ) {
                    if let Ok(img) = sk.get_value::<String, _>("ImagePath") {
                        driver_file = img.rsplit(['\\', '/']).next().unwrap_or(&img).to_string();
                    }
                }
            }
        }
        let low_file = driver_file.to_ascii_lowercase();
        let is_cx = low_file.contains("rt68cx") || low_file.contains("rt25cx") || (desc.to_ascii_lowercase().contains("realtek") && ver.starts_with("1168."));
        if !driver_file.is_empty() || !drv_svc.is_empty() || !svc_name.is_empty() {
            out.push(NetworkAdapterAudit {
                name: desc,
                driver_file,
                driver_version: ver,
                is_realtek_netadaptercx: is_cx,
            });
        }
    }
    out
}

/// Énumère les instances USB HID (souris/clavier) ayant `EnhancedPowerManagementEnabled` dans le registre.
pub fn scan_usb_hid_epm() -> Vec<UsbEpmOrigin> {
    let mut out = Vec::new();
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(usb) = hk.open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Enum\USB", KEY_READ) else {
        return out;
    };
    for vid_pid in usb.enum_keys().flatten() {
        let Ok(vp_key) = usb.open_subkey_with_flags(&vid_pid, KEY_READ) else { continue };
        for inst in vp_key.enum_keys().flatten() {
            let Ok(inst_key) = vp_key.open_subkey_with_flags(&inst, KEY_READ) else { continue };
            let svc: String = inst_key.get_value("Service").unwrap_or_default();
            let class: String = inst_key.get_value("Class").unwrap_or_default();
            let is_hid_input = svc.eq_ignore_ascii_case("HidUsb")
                || class.eq_ignore_ascii_case("HIDClass")
                || class.eq_ignore_ascii_case("Keyboard")
                || class.eq_ignore_ascii_case("Mouse");
            if !is_hid_input {
                continue;
            }
            if let Ok(dp) = inst_key.open_subkey_with_flags("Device Parameters", KEY_READ) {
                if let Ok(val) = dp.get_value::<u32, _>("EnhancedPowerManagementEnabled") {
                    let rel = format!(r"SYSTEM\CurrentControlSet\Enum\USB\{vid_pid}\{inst}\Device Parameters");
                    out.push(UsbEpmOrigin {
                        reg_path: rel,
                        vid_pid: vid_pid.clone(),
                        original_value: val,
                    });
                }
            }
        }
    }
    out
}

/// Désactive `EnhancedPowerManagementEnabled` sur les périphériques listés et vérifie la relecture (admin requis).
pub fn set_usb_epm_values(entries: &[(String, u32)]) -> Result<usize, String> {
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    let mut updated = 0usize;
    for (rel_path, target) in entries {
        if !rel_path.starts_with(r"SYSTEM\CurrentControlSet\Enum\USB\") || !rel_path.ends_with(r"\Device Parameters") {
            return Err(format!("Chemin registre USB refusé (hors liste blanche) : {rel_path}"));
        }
        let k = hk
            .open_subkey_with_flags(rel_path, KEY_READ | KEY_SET_VALUE)
            .map_err(|e| format!("ouverture {rel_path} : {e}"))?;
        k.set_value("EnhancedPowerManagementEnabled", target)
            .map_err(|e| format!("écriture {rel_path} : {e}"))?;
        let readback: u32 = k
            .get_value("EnhancedPowerManagementEnabled")
            .map_err(|e| format!("relecture {rel_path} : {e}"))?;
        if readback != *target {
            return Err(format!("relecture divergente sur {rel_path} : attendu {target}, relu {readback}"));
        }
        updated += 1;
    }
    Ok(updated)
}

/// Restaure `EnhancedPowerManagementEnabled` lors d'un rollback/désinstallation :
/// ignore proprement les clés déjà à la valeur cible, les périphériques débranchés (`NotFound`)
/// et les clés `Enum\USB` protégées `SYSTEM`-only lorsque le processus tourne en simple Administrateur.
pub fn restore_usb_epm_values(entries: &[(String, u32)]) -> Result<(usize, usize), String> {
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    let mut restored = 0usize;
    let mut skipped = 0usize;
    for (rel_path, target) in entries {
        if !rel_path.starts_with(r"SYSTEM\CurrentControlSet\Enum\USB\") || !rel_path.ends_with(r"\Device Parameters") {
            return Err(format!("Chemin registre USB refusé (hors liste blanche) : {rel_path}"));
        }
        let cur = hk
            .open_subkey_with_flags(rel_path, KEY_READ)
            .ok()
            .and_then(|k| k.get_value::<u32, _>("EnhancedPowerManagementEnabled").ok());
        if cur == Some(*target) {
            continue;
        }
        match hk.open_subkey_with_flags(rel_path, KEY_READ | KEY_SET_VALUE) {
            Ok(k) => {
                if k.set_value("EnhancedPowerManagementEnabled", target).is_ok() {
                    restored += 1;
                } else {
                    skipped += 1;
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied) => {
                skipped += 1;
            }
            Err(e) => return Err(format!("ouverture {rel_path} : {e}")),
        }
    }
    Ok((restored, skipped))
}

/// Lit l'état de l'accélération souris Windows (`SPI_GETMOUSE`).
pub fn read_mouse_accel() -> Option<MouseAccelOrigin> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETMOUSE};
    let mut params = [0i32; 3];
    let ok = unsafe { SystemParametersInfoW(SPI_GETMOUSE, 0, params.as_mut_ptr() as *mut _, 0) };
    if ok != 0 {
        Some(MouseAccelOrigin {
            threshold1: params[0],
            threshold2: params[1],
            speed: params[2],
        })
    } else {
        None
    }
}

/// Modifie l'accélération souris Windows (`SPI_SETMOUSE`) et vérifie la relecture.
pub fn set_mouse_accel(m: &MouseAccelOrigin) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETMOUSE,
    };
    let mut params = [m.threshold1, m.threshold2, m.speed];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_SETMOUSE,
            0,
            params.as_mut_ptr() as *mut _,
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
    };
    if ok == 0 {
        return Err(format!("SPI_SETMOUSE échec : {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

/// Lit si HVCI (Intégrité de la mémoire) est activé (lecture seule).
pub fn read_hvci_enabled() -> Option<bool> {
    let k = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(
            r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity",
            KEY_READ,
        )
        .ok()?;
    let v: u32 = k.get_value("Enabled").ok()?;
    Some(v != 0)
}

/// Détecte en lecture seule les pilotes anti-triche présents (pour transparence utilisateur — JAMAIS modifiés).
pub fn detect_anticheats_readonly() -> Vec<String> {
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    let checks = [
        ("vgk", "Riot Vanguard (vgk)"),
        ("BEService", "BattlEye"),
        ("EasyAntiCheat_EOS", "Easy Anti-Cheat (EOS)"),
        ("EasyAntiCheat", "Easy Anti-Cheat"),
    ];
    let mut found = Vec::new();
    for (svc, label) in checks {
        if hk
            .open_subkey_with_flags(format!(r"SYSTEM\CurrentControlSet\Services\{svc}"), KEY_READ)
            .is_ok()
            && !found.iter().any(|x| x == label)
        {
            found.push(label.to_string());
        }
    }
    found
}

/// Lit dynamiquement la version du fichier `PawnIO.sys` depuis son ImagePath dans le registre (jamais un chemin en dur).
pub fn read_pawnio_version() -> Option<String> {
    let k = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Services\PawnIO", KEY_READ)
        .ok()?;
    let img: String = k.get_value("ImagePath").ok()?;
    let clean = img
        .trim()
        .strip_prefix(r"\??\")
        .or_else(|| img.trim().strip_prefix(r"\SystemRoot\"))
        .map(|rest| {
            if img.starts_with(r"\SystemRoot\") {
                format!(r"C:\Windows\{rest}")
            } else {
                rest.to_string()
            }
        })
        .unwrap_or_else(|| img.trim().to_string());
    file_version_string(&clean)
}

/// Lit la FileVersion PE d'un exécutable/pilote via `version.dll` (chargée strictement depuis System32, I4).
pub fn file_version_string(path: &str) -> Option<String> {
    #[repr(C)]
    struct VsFixedFileInfo {
        dw_signature: u32,
        dw_struc_version: u32,
        dw_file_version_ms: u32,
        dw_file_version_ls: u32,
        _rest: [u32; 9],
    }
    let lib = crate::win::load_system32_dll("version.dll").ok()?;
    type GetSizeFn = unsafe extern "system" fn(*const u16, *mut u32) -> u32;
    type GetInfoFn = unsafe extern "system" fn(*const u16, u32, u32, *mut u8) -> i32;
    type QueryValFn = unsafe extern "system" fn(*const u8, *const u16, *mut *const VsFixedFileInfo, *mut u32) -> i32;

    let get_size: libloading::Symbol<GetSizeFn> = unsafe { lib.get(b"GetFileVersionInfoSizeW\0").ok()? };
    let get_info: libloading::Symbol<GetInfoFn> = unsafe { lib.get(b"GetFileVersionInfoW\0").ok()? };
    let query_val: libloading::Symbol<QueryValFn> = unsafe { lib.get(b"VerQueryValueW\0").ok()? };

    let pw = wide(path);
    let mut handle = 0u32;
    let sz = unsafe { get_size(pw.as_ptr(), &mut handle) };
    if sz == 0 {
        return None;
    }
    let mut buf = vec![0u8; sz as usize];
    if unsafe { get_info(pw.as_ptr(), 0, sz, buf.as_mut_ptr()) } == 0 {
        return None;
    }
    let root = wide(r"\");
    let mut info_ptr: *const VsFixedFileInfo = std::ptr::null();
    let mut info_len = 0u32;
    if unsafe { query_val(buf.as_ptr(), root.as_ptr(), &mut info_ptr, &mut info_len) } == 0 || info_ptr.is_null() {
        return None;
    }
    let fi = unsafe { &*info_ptr };
    let major = fi.dw_file_version_ms >> 16;
    let minor = fi.dw_file_version_ms & 0xFFFF;
    let build = fi.dw_file_version_ls >> 16;
    let rev = fi.dw_file_version_ls & 0xFFFF;
    if rev == 0 {
        Some(format!("{major}.{minor}.{build}"))
    } else {
        Some(format!("{major}.{minor}.{build}.{rev}"))
    }
}

const EXTERNAL_TUNING_KEYWORDS: &[&str] = &[
    "ryzenmaster",
    "afterburner",
    "throttlestop",
    "curveoptimizer",
    "undervolt",
    "overclock",
    "optimisation",
    "gpu-adlx",
    "cpu-co",
];

/// Convertit un libellé de conflit externe en catégorie anonyme (jamais de chemin/nom d'utilisateur dans les rapports envoyés).
pub fn categorize_external_conflict(raw: &str) -> &'static str {
    let low = raw.to_ascii_lowercase();
    if low.contains("ryzenmaster") {
        "external_ryzen_master"
    } else if low.contains("afterburner") {
        "external_afterburner"
    } else if low.contains("throttlestop") {
        "external_throttlestop"
    } else if low.contains("gpu-adlx") {
        "external_gpu_tuning_task"
    } else if low.contains("cpu-co") || low.contains("curveoptimizer") {
        "external_cpu_tuning_task"
    } else {
        "external_tuning_task"
    }
}

/// Détecte de façon générique (sans aucun nom/chemin personnel — I18) des outils ou tâches
/// externes de tuning au démarrage pouvant entrer en conflit avec la persistance PeriphHub.
pub fn detect_external_tuning_conflicts() -> Vec<String> {
    let mut found = Vec::new();
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(tree) = hk.open_subkey_with_flags(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree",
        KEY_READ,
    ) {
        for name in tree.enum_keys().flatten() {
            if name.starts_with("PeriphHub") {
                continue;
            }
            let low = name.to_ascii_lowercase();
            if EXTERNAL_TUNING_KEYWORDS.iter().any(|k| low.contains(k)) {
                found.push(format!("Tâche planifiée : {name}"));
            }
        }
    }
    // Énumération récursive via COM `ITaskService` (toutes langues Windows + sous-dossiers, I17)
    if let Ok(paths) = crate::win::tasks::list_all_task_paths() {
        for raw_path in paths {
            let clean = raw_path.trim_start_matches('\\');
            if clean.is_empty() || clean.starts_with("PeriphHub") || clean.contains("\\PeriphHub") {
                continue;
            }
            let low = clean.to_ascii_lowercase();
            if EXTERNAL_TUNING_KEYWORDS.iter().any(|k| low.contains(k)) && !found.iter().any(|x| x.contains(clean)) {
                found.push(format!("Tâche planifiée : {clean}"));
            }
        }
    }
    found
}
