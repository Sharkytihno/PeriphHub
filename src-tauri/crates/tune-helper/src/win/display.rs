//! Énumération et réglage natif des écrans (fréquence Hz + confirmation sûre) via Win32 GDI.

use crate::win::wide;
use tune_core::diag::DisplayAuditInfo;
use windows_sys::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplayDevicesW, EnumDisplaySettingsExW, CDS_TEST,
    CDS_UPDATEREGISTRY, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DISPLAY_DEVICEW,
    DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICE_PRIMARY_DEVICE, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT,
    DM_PELSWIDTH, ENUM_CURRENT_SETTINGS,
};

fn from_wide(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end]).trim().to_string()
}

pub fn list_displays() -> Vec<DisplayAuditInfo> {
    let mut out = Vec::new();
    let mut dev_idx = 0u32;
    loop {
        let mut dd: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), dev_idx, &mut dd, 0) } == 0 {
            break;
        }
        dev_idx += 1;
        if (dd.StateFlags & DISPLAY_DEVICE_ACTIVE) == 0 {
            continue;
        }
        let dev_name = from_wide(&dd.DeviceName);
        let is_primary = (dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE) != 0;

        // Nom convivial du moniteur attaché
        let mut mon: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        mon.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        let monitor_name = if unsafe { EnumDisplayDevicesW(dd.DeviceName.as_ptr(), 0, &mut mon, 0) } != 0 {
            let s = from_wide(&mon.DeviceString);
            if s.is_empty() || s.eq_ignore_ascii_case("Generic PnP Monitor") {
                dev_name.clone()
            } else {
                s
            }
        } else {
            dev_name.clone()
        };

        let mut cur: DEVMODEW = unsafe { std::mem::zeroed() };
        cur.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if unsafe { EnumDisplaySettingsExW(dd.DeviceName.as_ptr(), ENUM_CURRENT_SETTINGS, &mut cur, 0) } == 0 {
            continue;
        }

        let mut max_hz = cur.dmDisplayFrequency;
        let mut mode_idx = 0u32;
        loop {
            let mut m: DEVMODEW = unsafe { std::mem::zeroed() };
            m.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            if unsafe { EnumDisplaySettingsExW(dd.DeviceName.as_ptr(), mode_idx, &mut m, 0) } == 0 {
                break;
            }
            mode_idx += 1;
            if m.dmPelsWidth == cur.dmPelsWidth
                && m.dmPelsHeight == cur.dmPelsHeight
                && m.dmDisplayFrequency > max_hz
                && m.dmDisplayFrequency <= 1000
            {
                max_hz = m.dmDisplayFrequency;
            }
        }

        out.push(DisplayAuditInfo {
            device_name: dev_name,
            monitor_name,
            is_primary,
            current_width: cur.dmPelsWidth,
            current_height: cur.dmPelsHeight,
            current_hz: cur.dmDisplayFrequency,
            max_hz_at_current_res: max_hz,
            freesync_supported: None,
            freesync_enabled: None,
        });
    }
    out
}

/// Change la fréquence de rafraîchissement d'un écran après test préalable `CDS_TEST`.
/// Si `persist_registry == false`, le mode est appliqué temporairement (prêt pour confirmation 15 s / rollback).
pub fn set_display_refresh_hz(device_name: &str, target_hz: u32, persist_registry: bool) -> Result<u32, String> {
    if !(24..=1000).contains(&target_hz) {
        return Err(format!("Fréquence cible {target_hz} Hz hors plage"));
    }
    let dev_w = wide(device_name);
    let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    if unsafe { EnumDisplaySettingsExW(dev_w.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm, 0) } == 0 {
        return Err(format!("Écran {device_name} introuvable"));
    }
    dm.dmDisplayFrequency = target_hz;
    dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;

    let test = unsafe { ChangeDisplaySettingsExW(dev_w.as_ptr(), &dm, std::ptr::null_mut(), CDS_TEST, std::ptr::null_mut()) };
    if test != DISP_CHANGE_SUCCESSFUL {
        return Err(format!("Mode {target_hz} Hz refusé par le pilote (code {test})"));
    }
    let flags = if persist_registry { CDS_UPDATEREGISTRY } else { 0 };
    let r = unsafe { ChangeDisplaySettingsExW(dev_w.as_ptr(), &dm, std::ptr::null_mut(), flags, std::ptr::null_mut()) };
    if r != DISP_CHANGE_SUCCESSFUL {
        return Err(format!("Application {target_hz} Hz échouée (code {r})"));
    }
    // Relecture
    let mut after: DEVMODEW = unsafe { std::mem::zeroed() };
    after.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    if unsafe { EnumDisplaySettingsExW(dev_w.as_ptr(), ENUM_CURRENT_SETTINGS, &mut after, 0) } != 0 {
        Ok(after.dmDisplayFrequency)
    } else {
        Ok(target_hz)
    }
}
