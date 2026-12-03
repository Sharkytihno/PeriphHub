//! Durcissement ACL NTFS natif anti-TOCTOU / anti-jonction (correctif C3) :
//! - Ouvre le dossier via handle (`FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS`).
//! - Refuse tout point d'analyse / jonction (`FILE_ATTRIBUTE_REPARSE_POINT`).
//! - Vérifie le propriétaire existant (SYSTEM `S-1-5-18` ou Administrateurs `S-1-5-32-544` uniquement).
//! - Applique propriétaire Administrateurs + DACL protégée (`SY:F / BA:F / BU:RX`) directement sur le HANDLE (`SetSecurityInfo`).
//! - Durcit également le répertoire parent (`C:\ProgramData\PeriphHub`).

use crate::win::wide;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    GetSecurityInfo, SetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    GetSecurityDescriptorDacl, GetSecurityDescriptorOwner, ACL, DACL_SECURITY_INFORMATION,
    OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_ALWAYS, OPEN_EXISTING, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};

/// SDDL complet avec Propriétaire = Administrateurs (`O:BA`) + DACL protégée (`SY:F, BA:F, BU:RX`).
pub const HARDENED_DIR_SDDL: &str = "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)";

/// SDDL exclusif pour `.state.lock` (correctif I8 GPT + Claude) : Propriétaire `BA`, DACL protégée `D:P`
/// sans AUCUN accès `BU` (empêche tout compte standard d'ouvrir un handle lecture et de poser `LockFileEx`).
pub const LOCK_FILE_SDDL: &str = "O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)";

const SID_SYSTEM: &str = "S-1-5-18";
const SID_ADMINS: &str = "S-1-5-32-544";

struct DirHandle(HANDLE);
impl Drop for DirHandle {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn open_dir_no_reparse(path: &Path, access: u32) -> Result<DirHandle, String> {
    let w = wide(&path.to_string_lossy());
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(format!("ouverture {} : {}", path.display(), std::io::Error::last_os_error()));
    }
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(h, &mut info) } == 0 {
        unsafe { CloseHandle(h) };
        return Err(format!("inspection {} : {}", path.display(), std::io::Error::last_os_error()));
    }
    if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        unsafe { CloseHandle(h) };
        return Err(format!(
            "REFUS SÉCURITÉ : {} est une jonction ou un lien symbolique (reparse point)",
            path.display()
        ));
    }
    Ok(DirHandle(h))
}

fn sid_to_string(sid: PSID) -> Option<String> {
    if sid.is_null() {
        return None;
    }
    let mut p: *mut u16 = null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut p) } == 0 || p.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while *p.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        LocalFree(p as *mut c_void);
        Some(s)
    }
}

fn verify_handle_owner_trusted(h: HANDLE, path: &Path) -> Result<(), String> {
    let mut owner: PSID = null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    let err = unsafe {
        GetSecurityInfo(
            h,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut sd,
        )
    };
    if err != 0 {
        return Err(format!("GetSecurityInfo({}) échec Win32 {err}", path.display()));
    }
    let sid_str = sid_to_string(owner).unwrap_or_default();
    if !sd.is_null() {
        unsafe { LocalFree(sd) };
    }
    if sid_str == SID_SYSTEM || sid_str == SID_ADMINS {
        Ok(())
    } else {
        Err(format!(
            "REFUS SÉCURITÉ : {} appartient à un propriétaire non privilégié ({sid_str}) — risque de pré-création locale",
            path.display()
        ))
    }
}

/// Vérifie qu'un dossier privilégié existe, n'est PAS un reparse point et appartient à SYSTEM/Admins.
pub fn verify_safe_privileged_dir(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if parent.file_name().is_some_and(|n| n.eq_ignore_ascii_case("PeriphHub")) {
            let hp = open_dir_no_reparse(parent, READ_CONTROL)?;
            verify_handle_owner_trusted(hp.0, parent)?;
        }
    }
    let h = open_dir_no_reparse(path, READ_CONTROL)?;
    verify_handle_owner_trusted(h.0, path)
}

fn harden_one_dir(path: &Path) -> Result<(), String> {
    let existed = path.exists();
    if !existed {
        std::fs::create_dir(path).map_err(|e| format!("création {} : {e}", path.display()))?;
    }
    let h = open_dir_no_reparse(path, READ_CONTROL | WRITE_DAC | WRITE_OWNER)?;
    if existed {
        verify_handle_owner_trusted(h.0, path)?;
    }

    let sddl = wide(HARDENED_DIR_SDDL);
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        )
    };
    if ok == 0 || sd.is_null() {
        return Err(format!("SDDL invalide : {}", std::io::Error::last_os_error()));
    }
    let mut present = 0i32;
    let mut defaulted = 0i32;
    let mut dacl: *mut ACL = null_mut();
    let mut owner: PSID = null_mut();
    let mut owner_def = 0i32;
    let got_dacl = unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted) };
    let got_owner = unsafe { GetSecurityDescriptorOwner(sd, &mut owner, &mut owner_def) };
    if got_dacl == 0 || present == 0 || dacl.is_null() || got_owner == 0 || owner.is_null() {
        unsafe { LocalFree(sd) };
        return Err("impossible d'extraire propriétaire et DACL".into());
    }

    let err = unsafe {
        SetSecurityInfo(
            h.0,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            owner,
            null_mut(),
            dacl,
            null_mut(),
        )
    };
    unsafe { LocalFree(sd) };
    if err != 0 {
        return Err(format!("SetSecurityInfo({}) échec Win32 {err}", path.display()));
    }
    Ok(())
}

/// Durcit le dossier privilégié ET son parent `PeriphHub` si présent, avec contrôle anti-jonction et propriétaire.
pub fn harden_directory_acl(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if parent.file_name().is_some_and(|n| n.eq_ignore_ascii_case("PeriphHub")) {
            harden_one_dir(parent)?;
        }
    }
    harden_one_dir(path)
}

/// Ouvre/crée `.state.lock` avec DACL explicite `SY/BA` uniquement (sans aucun droit `BU`),
/// contrôle anti-reparse point, contrôle propriétaire et réapplication `SetSecurityInfo` à chaque acquisition.
pub fn open_hardened_lock_file(path: &Path) -> Result<std::fs::File, String> {
    use std::os::windows::io::FromRawHandle;

    let sddl = wide(LOCK_FILE_SDDL);
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        )
    };
    if ok == 0 || sd.is_null() {
        return Err(format!("SDDL verrou invalide : {}", std::io::Error::last_os_error()));
    }

    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };
    let w = wide(&path.to_string_lossy());
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            FILE_GENERIC_READ | FILE_GENERIC_WRITE | READ_CONTROL | WRITE_DAC | WRITE_OWNER,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            &sa,
            OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        let e = std::io::Error::last_os_error();
        unsafe { LocalFree(sd) };
        return Err(format!("ouverture verrou {} : {e}", path.display()));
    }

    let check_and_harden: Result<(), String> = (|| {
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(h, &mut info) } == 0 {
            return Err(format!("inspection verrou {} : {}", path.display(), std::io::Error::last_os_error()));
        }
        if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return Err(format!("REFUS SÉCURITÉ : {} est un lien/reparse point", path.display()));
        }
        verify_handle_owner_trusted(h, path)?;

        let mut present = 0i32;
        let mut defaulted = 0i32;
        let mut dacl: *mut ACL = null_mut();
        let mut owner: PSID = null_mut();
        let mut owner_def = 0i32;
        let got_dacl = unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted) };
        let got_owner = unsafe { GetSecurityDescriptorOwner(sd, &mut owner, &mut owner_def) };
        if got_dacl == 0 || present == 0 || dacl.is_null() || got_owner == 0 || owner.is_null() {
            return Err("impossible d'extraire propriétaire et DACL du verrou".into());
        }
        let err = unsafe {
            SetSecurityInfo(
                h,
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                owner,
                null_mut(),
                dacl,
                null_mut(),
            )
        };
        if err != 0 {
            return Err(format!("SetSecurityInfo({}) échec Win32 {err}", path.display()));
        }
        Ok(())
    })();

    unsafe { LocalFree(sd) };
    if let Err(e) = check_and_harden {
        unsafe { CloseHandle(h) };
        return Err(e);
    }

    Ok(unsafe { std::fs::File::from_raw_handle(h as _) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sddl_sets_admin_owner_and_rx_only_for_users() {
        assert!(HARDENED_DIR_SDDL.starts_with("O:BAD:PAI"));
        assert!(HARDENED_DIR_SDDL.contains("(A;OICI;FA;;;SY)"));
        assert!(HARDENED_DIR_SDDL.contains("(A;OICI;FA;;;BA)"));
        assert!(HARDENED_DIR_SDDL.contains("(A;OICI;FRFX;;;BU)"));
        assert!(!HARDENED_DIR_SDDL.contains("FA;;;BU"));
        assert!(!HARDENED_DIR_SDDL.contains("FW;;;BU"));
    }

    #[test]
    fn lock_file_sddl_forbids_standard_users_completely() {
        assert!(LOCK_FILE_SDDL.starts_with("O:BAD:P"));
        assert!(LOCK_FILE_SDDL.contains("(A;;FA;;;SY)"));
        assert!(LOCK_FILE_SDDL.contains("(A;;FA;;;BA)"));
        assert!(!LOCK_FILE_SDDL.contains(";;;BU"));
        assert!(!LOCK_FILE_SDDL.contains(";;;WD"));
        assert!(!LOCK_FILE_SDDL.contains(";;;AU"));
    }
}
