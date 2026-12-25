// Un seul PeriphHub par PC.
//
// Jusqu'à la 2.2.1, l'installeur posait PeriphHub dans le compte de l'utilisateur
// (%LOCALAPPDATA%\PeriphHub). Depuis la 2.3.0, il l'installe pour tout le PC (Program Files) sans
// voir l'ancien exemplaire : le vieux raccourci rouvrait alors l'ancienne version.
//
// Le ménage est fait ici, au lancement de la version installée dans Program Files, et jamais par
// l'installeur : celui-ci tourne en administrateur, et ce dossier est modifiable par n'importe quel
// programme du compte. PeriphHub, lui, n'a que les droits de l'utilisateur.
//
// Ne sont touchés que les fichiers que l'ancien installeur avait posés. Tout le reste est gardé :
// journal de l'Allègement (allegement.json), erreurs.log, et les réglages, rangés ailleurs.

use std::path::{Path, PathBuf};
use std::time::Duration;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::RegKey;

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PeriphHub";
const PRODUCT: &str = r"Software\PeriphHub\PeriphHub";
const EXE: &str = "periphhub.exe";
const FILES: [&str; 3] = ["uninstall.exe", "periphhub.exe.old", "periphhub.exe.old2"];
const RESOURCE_FILES: [&str; 4] = ["headsetcontrol.exe", "headsetcontrol.exe.old", "headsetcontrol.exe.old2", "PawnIO_setup.exe"];
const RESOURCE_DIRS: [&str; 3] = ["openrgb", "sensors", "tune"];

/// Retire l'ancien exemplaire du compte, s'il y en a un. Sans effet ailleurs que dans la version installée.
pub fn retire() {
    if crate::update::from_store() {
        return;
    }
    let Some(exe) = std::env::current_exe().ok() else { return };
    let Some(here) = exe.parent() else { return };
    // Une version lancée depuis un autre dossier (développement, copie portable) ne touche à rien
    if !install_location(HKEY_LOCAL_MACHINE).is_some_and(|m| same(&m, here)) {
        return;
    }
    let Some(old) = find_old(here, install_location(HKEY_CURRENT_USER), std::env::var_os("LOCALAPPDATA").map(PathBuf::from)) else {
        return;
    };
    retarget_shortcuts(&old.join(EXE), &exe);
    // L'ancien PeriphHub finit peut-être de se fermer : quelques essais, sinon au prochain lancement
    for _ in 0..5 {
        if remove_program(&old) {
            forget(&old);
            return;
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

fn install_location(root: winreg::HKEY) -> Option<PathBuf> {
    let v: String = RegKey::predef(root).open_subkey(UNINSTALL).ok()?.get_value("InstallLocation").ok()?;
    let v = v.trim().trim_matches('"').trim_end_matches('\\');
    (!v.is_empty()).then(|| PathBuf::from(v))
}

fn same(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
    }
}

/// Un vrai dossier, pas un lien vers un autre endroit
fn plain_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

/// L'ancien dossier : celui noté par l'ancien installeur, sinon celui par défaut
fn find_old(here: &Path, noted: Option<PathBuf>, local: Option<PathBuf>) -> Option<PathBuf> {
    [noted, local.map(|l| l.join("PeriphHub"))]
        .into_iter()
        .flatten()
        .find(|d| plain_dir(d) && !same(d, here) && d.join(EXE).is_file() && d.join("uninstall.exe").is_file())
}

/// Vrai si le programme n'est plus là. Son exe d'abord : s'il tourne encore, on ne touche à rien d'autre.
fn remove_program(dir: &Path) -> bool {
    let exe = dir.join(EXE);
    if exe.exists() && std::fs::remove_file(&exe).is_err() {
        return false;
    }
    let res = dir.join("resources");
    if plain_dir(&res) {
        for f in RESOURCE_FILES {
            let _ = std::fs::remove_file(res.join(f));
        }
        for d in RESOURCE_DIRS.map(|d| res.join(d)) {
            if plain_dir(&d) {
                let _ = std::fs::remove_dir_all(d);
            }
        }
        let _ = std::fs::remove_dir(&res); // seulement s'il est vide
    }
    for f in FILES {
        let _ = std::fs::remove_file(dir.join(f));
    }
    let _ = std::fs::remove_dir(dir); // seulement s'il est vide
    true
}

/// L'ancien PeriphHub disparaît aussi de « Applications installées »
fn forget(old: &Path) {
    let cu = RegKey::predef(HKEY_CURRENT_USER);
    let points_here = |v: String| v.trim().trim_matches('"').trim_end_matches('\\').eq_ignore_ascii_case(&old.to_string_lossy());
    for (key, value) in [(UNINSTALL, "InstallLocation"), (PRODUCT, "")] {
        let ours = cu.open_subkey(key).and_then(|k| k.get_value::<String, _>(value)).is_ok_and(points_here);
        if ours {
            let _ = cu.delete_subkey_all(key);
        }
    }
}

/// Bureau, menu Démarrer, barre des tâches : les raccourcis vers l'ancien ouvrent maintenant le nouveau
fn retarget_shortcuts(old: &Path, new: &Path) {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_PublicDesktop, FOLDERID_RoamingAppData};
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let pinned = known(&FOLDERID_RoamingAppData).map(|r| r.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned"));
    let places = [
        (known(&FOLDERID_Programs), known(&FOLDERID_CommonPrograms)),
        (known(&FOLDERID_Desktop), known(&FOLDERID_PublicDesktop)),
        (pinned.as_ref().map(|p| p.join("TaskBar")), None),
        (pinned.as_ref().map(|p| p.join("StartMenu")), None),
    ];
    for (mine, common) in places {
        if let Some(dir) = mine {
            retarget_in(&dir, common.as_deref(), old, new);
        }
    }
    if com {
        unsafe { CoUninitialize() };
    }
}

fn retarget_in(dir: &Path, common: Option<&Path>, old: &Path, new: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for lnk in rd.flatten().map(|e| e.path()) {
        if !lnk.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
            continue;
        }
        // Même fichier, même écrit autrement : un dossier de compte peut avoir un nom abrégé (« RUNNER~1 »)
        if !shortcut_target(&lnk).is_ok_and(|t| same(&t, old)) {
            continue;
        }
        // Le nouvel installeur en a déjà posé un pour tout le PC : pas deux icônes côte à côte
        let twin = common.zip(lnk.file_name()).map(|(c, n)| c.join(n));
        if twin.is_some_and(|t| shortcut_target(&t).is_ok_and(|t| same(&t, new))) {
            let _ = std::fs::remove_file(&lnk);
        } else {
            let _ = set_shortcut(&lnk, new);
        }
    }
}

fn known(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}

fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain([0]).collect()
}

fn open_shortcut(lnk: &Path) -> windows::core::Result<(windows::Win32::UI::Shell::IShellLinkW, windows::Win32::System::Com::IPersistFile)> {
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READWRITE};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        if lnk.exists() {
            file.Load(PCWSTR(wide(lnk).as_ptr()), STGM_READWRITE)?;
        }
        Ok((link, file))
    }
}

fn shortcut_target(lnk: &Path) -> windows::core::Result<PathBuf> {
    use windows::Win32::Foundation::E_FAIL;
    if !lnk.is_file() {
        return Err(E_FAIL.into());
    }
    let (link, _) = open_shortcut(lnk)?;
    let mut buf = [0u16; 1024];
    unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), 0)? };
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

fn set_shortcut(lnk: &Path, target: &Path) -> windows::core::Result<()> {
    use windows::core::PCWSTR;
    let (link, file) = open_shortcut(lnk)?;
    unsafe {
        link.SetPath(PCWSTR(wide(target).as_ptr()))?;
        link.SetIconLocation(PCWSTR(wide(target).as_ptr()), 0)?;
        if let Some(d) = target.parent() {
            link.SetWorkingDirectory(PCWSTR(wide(d).as_ptr()))?;
        }
        file.Save(PCWSTR(wide(lnk).as_ptr()), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Dossier d'essai jetable, avec l'ancien et le nouvel exemplaire
    fn bench(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("periphhub-oldcopy-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (old, new) = (root.join("local").join("PeriphHub"), root.join("pf").join("PeriphHub"));
        for d in ["resources/openrgb/profils", "resources/sensors", "resources/tune"] {
            fs::create_dir_all(old.join(d)).unwrap();
        }
        for f in ["periphhub.exe", "uninstall.exe", "periphhub.exe.old", "allegement.json", "erreurs.log", "resources/headsetcontrol.exe", "resources/openrgb/OpenRGB.exe", "resources/tune/a.exe"] {
            fs::write(old.join(f), f).unwrap();
        }
        fs::create_dir_all(&new).unwrap();
        fs::write(new.join(EXE), "nouveau").unwrap();
        (root, old, new)
    }

    #[test]
    fn retire_le_programme_et_garde_les_donnees() {
        let (root, old, new) = bench("garde");
        assert_eq!(find_old(&new, None, Some(root.join("local"))), Some(old.clone()));
        assert!(remove_program(&old));
        assert!(!old.join(EXE).exists() && !old.join("uninstall.exe").exists() && !old.join("resources").exists());
        assert_eq!(fs::read_to_string(old.join("allegement.json")).unwrap(), "allegement.json");
        assert!(old.join("erreurs.log").exists());
        assert!(new.join(EXE).exists());
        assert_eq!(find_old(&new, None, Some(root.join("local"))), None, "plus rien à retirer");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn garde_un_fichier_inconnu() {
        let (root, old, _) = bench("inconnu");
        fs::write(old.join("resources/a-moi.txt"), "x").unwrap();
        assert!(remove_program(&old));
        assert!(old.join("resources/a-moi.txt").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ne_se_retire_jamais_lui_meme() {
        let (root, old, _) = bench("soi");
        assert_eq!(find_old(&old, Some(old.clone()), Some(root.join("local"))), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ancien_encore_ouvert_rien_n_est_touche() {
        use std::os::windows::fs::OpenOptionsExt;
        let (root, old, _) = bench("ouvert");
        let lock = fs::OpenOptions::new().read(true).share_mode(1).open(old.join(EXE)).unwrap();
        assert!(!remove_program(&old));
        assert!(old.join("uninstall.exe").exists() && old.join("resources/openrgb/OpenRGB.exe").exists());
        drop(lock);
        assert!(remove_program(&old));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn raccourcis_vers_le_nouveau() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let (root, old, new) = bench("raccourcis");
        let (mine, common) = (root.join("bureau"), root.join("bureau-public"));
        fs::create_dir_all(&mine).unwrap();
        fs::create_dir_all(&common).unwrap();
        let (old_exe, new_exe) = (old.join(EXE), new.join(EXE));
        set_shortcut(&mine.join("PeriphHub.lnk"), &old_exe).unwrap();
        set_shortcut(&mine.join("Autre.lnk"), &old.join("uninstall.exe")).unwrap();

        let written_otherwise = old.join("resources").join("..").join(EXE);
        retarget_in(&mine, Some(&common), &written_otherwise, &new_exe);
        assert!(same(&shortcut_target(&mine.join("PeriphHub.lnk")).unwrap(), &new_exe));
        assert!(same(&shortcut_target(&mine.join("Autre.lnk")).unwrap(), &old.join("uninstall.exe")), "les autres raccourcis restent");

        // Un raccourci pour tout le PC existe déjà : celui du compte est retiré
        set_shortcut(&mine.join("PeriphHub.lnk"), &old_exe).unwrap();
        set_shortcut(&common.join("PeriphHub.lnk"), &new_exe).unwrap();
        retarget_in(&mine, Some(&common), &old_exe, &new_exe);
        assert!(!mine.join("PeriphHub.lnk").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
