// Désinstallation complète : désinstalleur officiel, puis recherche et suppression de tout ce qui
// reste (dossiers, raccourcis, installeurs téléchargés, registre, démarrage, services, tâches, pare-feu).
// L'interface n'envoie que des identifiants : les commandes et chemins viennent toujours d'ici.
//
// Deux niveaux, choisis à l'exécution (`full`) :
// - PeriphHub ouvert normalement : désinstalleur officiel (Windows demande lui-même l'autorisation), puis
//   restes qui appartiennent à l'utilisateur (AppData, HKCU, raccourcis). Le reste est seulement signalé ;
// - PeriphHub en administrateur ET installé dans Program Files : tout, services et HKLM compris.
use serde::Serialize;
use serde_json::{json, Value};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use winreg::enums::*;
use winreg::RegKey;

const NO_WINDOW: u32 = 0x0800_0000;
const NEEDS_ADMIN: &str = "droits administrateur nécessaires";
const LOCKED: &str = "anti-triche ou sécurité de Windows : à désinstaller depuis les Paramètres de Windows";

/// Noms de dossiers ou de réglages à ne jamais proposer dans les « restes oubliés », en plus de la liste commune
pub static KEEP: std::sync::OnceLock<&'static [&'static str]> = std::sync::OnceLock::new();

fn sys(rel: &str) -> PathBuf {
    PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join(rel)
}

fn is_admin() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

// Nettoyage de toute la machine : seulement en administrateur depuis Program Files. Les sauvegardes sont
// alors rangées à côté de l'exe, là où un programme sans droits ne peut pas les modifier : « Annuler » les
// réimporte en administrateur.
fn full() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let e = low(&exe);
    is_admin() && [env("ProgramFiles"), env("ProgramFiles(x86)")].iter().any(|p| !p.is_empty() && e.starts_with(&format!("{p}\\")))
}

fn backups() -> Result<PathBuf, String> {
    if full() {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        return Ok(exe.parent().ok_or("dossier de l'exe introuvable")?.join("desinstallations"));
    }
    let base = std::env::var("LOCALAPPDATA").map_err(|_| "dossier LOCALAPPDATA introuvable")?;
    Ok(PathBuf::from(base).join("PeriphHub").join("desinstallations"))
}

// Fichiers et réglages communs à tous les comptes : Windows en refuse la suppression sans droits administrateur
fn needs_admin(it: &Item) -> bool {
    match it.kind {
        "service" | "task" | "firewall" => true,
        "regkey" | "regvalue" => !it.target.starts_with("HKCU\\"),
        _ => {
            let t = it.target.to_lowercase();
            [env("ProgramFiles"), env("ProgramFiles(x86)"), env("ProgramData"), env("PUBLIC")]
                .iter().any(|r| !r.is_empty() && t.starts_with(&format!("{r}\\")))
        }
    }
}

// Retire ce que PeriphHub n'a pas le droit de supprimer, et le signale
fn split_admin(items: Vec<Item>, kept: &mut Vec<Value>, all: bool) -> Vec<Item> {
    let (mut mine, theirs): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|i| all || !needs_admin(i));
    kept.extend(theirs.iter().filter(|i| i.conf >= 2).map(|i| json!({ "path": i.path, "why": NEEDS_ADMIN })));
    for (n, i) in mine.iter_mut().enumerate() {
        i.id = n;
    }
    mine
}
const UNINSTALL: &str = r"Microsoft\Windows\CurrentVersion\Uninstall";

// Mots trop courants pour identifier un programme
const STOP: &[&str] = &[
    "the", "for", "and", "with", "software", "windows", "microsoft", "update", "updater", "edition", "version",
    "setup", "install", "installer", "uninstall", "uninstaller", "launcher", "client", "driver", "drivers",
    "tools", "tool", "app", "apps", "application", "player", "system", "service", "services", "runtime", "free",
    "x64", "x86", "64bit", "32bit", "bit", "pro", "plus", "lite", "beta", "portable", "helper", "manager",
    "unins000", "unins001", "uninst", "code", "main", "bin", "program", "programs", "games", "game", "studio",
    "stable", "release", "official", "desktop", "browser", "online",
];
// Éditeurs trop gros : pas de recherche par dossier d'éditeur ni par mots isolés (dossiers partagés)
const BIG_VENDORS: &[&str] = &[
    "microsoft", "microsoftcorporation", "google", "googlellc", "googleinc", "advancedmicrodevicesinc", "amd",
    "intel", "intelcorporation", "nvidia", "nvidiacorporation", "adobe", "adobeinc", "adobesystemsincorporated",
    "apple", "appleinc", "realtek", "realteksemiconductorcorp",
];
// Clés de registre jamais considérées comme le dossier d'un éditeur
const REG_SKIP: &[&str] = &["microsoft", "classes", "policies", "wow6432node", "clients", "registeredapplications", "windows"];

#[derive(Serialize, Clone)]
pub struct Program {
    id: String,
    name: String,
    publisher: String,
    version: String,
    location: String,
    size: u64,
    date: String,
    msi: bool,
    store: bool,
    orphan: bool,
    silent: bool,
    locked: bool, // anti-triche, sécurité de Windows : jamais touché, mais connu pour protéger ses dossiers
    #[serde(skip)]
    root: String, // HKLM / HKCU
    #[serde(skip)]
    key: String, // sous-clé complète du programme (vue 64 bits)
    #[serde(skip)]
    uninstall: String,
    #[serde(skip)]
    quiet: String,
    #[serde(skip)]
    icon: String,
    #[serde(skip)]
    pkg: String, // appli du Store : nom complet du paquet
    #[serde(skip)]
    family: String,
}

#[derive(Serialize, Clone)]
pub struct Item {
    id: usize,
    kind: &'static str, // folder, file, shortcut, setup, regkey, regvalue, service, task, firewall
    path: String,
    conf: u8, // 3 sûr, 2 probable, 1 à vérifier
    size: u64,
    why: String,
    prog: String, // programme concerné (vide pour les restes de programmes déjà partis)
    #[serde(skip)]
    target: String,
    #[serde(skip)]
    only_if_empty: bool,
}

#[derive(Default)]
struct State {
    programs: Vec<Program>,
    scan: Vec<Item>,
    scan_for: Vec<String>, // programmes du dernier scan (vide : restes de programmes déjà partis)
}

#[derive(Default)]
pub struct Uninstaller(Mutex<State>);

fn hkey(root: &str) -> RegKey {
    RegKey::predef(if root == "HKCU" { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE })
}

fn open(root: &str, path: &str) -> Option<RegKey> {
    hkey(root).open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY).ok()
}

fn sval(k: &RegKey, name: &str) -> String {
    k.get_value::<String, _>(name).unwrap_or_default().trim().to_string()
}

pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

// Mots d'un nom : séparés par ponctuation/espaces et par majuscules (« SteamService » → steam, service)
fn tokens(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in s.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() { out.push(std::mem::take(&mut cur)); }
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        cur.extend(c.to_lowercase());
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

fn low(p: &Path) -> String {
    p.to_string_lossy().to_lowercase().trim_end_matches('\\').to_string()
}

// Exe d'une ligne de commande : "C:\a b\x.exe" /S  ou  C:\a\x.exe,0
fn exe_of(cmd: &str) -> Option<PathBuf> {
    let s = cmd.trim();
    if let Some(r) = s.strip_prefix('"') {
        return r.split('"').next().map(PathBuf::from);
    }
    let l = s.to_lowercase();
    let i = l.find(".exe").map(|i| i + 4).or_else(|| l.find(".ico").map(|i| i + 4))?;
    Some(PathBuf::from(&s[..i]))
}

fn env_raw(name: &str) -> String {
    std::env::var(name).unwrap_or_default().trim_end_matches('\\').to_string()
}

fn env(name: &str) -> String {
    env_raw(name).to_lowercase()
}

fn is_shared_dir(d: &str) -> bool {
    let windir = env("WINDIR");
    d.len() < 4 || (!windir.is_empty() && d.starts_with(&windir)) || d.contains(r"\installer") || d.contains(r"\package cache")
        || d.contains(r"\windowsapps") || d.ends_with(r"\common files") || d.contains(r"\temp")
        || protected_path(d)
}

// Dossier d'installation : indiqué, ou déduit de l'icône / du désinstalleur
fn derive_location(loc: &str, icon: &str, uninst: &str) -> String {
    let loc = loc.trim().trim_matches('"').replace('/', "\\");
    let loc = loc.trim_end_matches('\\');
    if !loc.is_empty() {
        return loc.to_string();
    }
    for c in [icon.split(',').next().unwrap_or(""), uninst] {
        if c.to_lowercase().contains("msiexec") {
            continue;
        }
        if let Some(dir) = exe_of(c).as_deref().and_then(Path::parent) {
            // C:\Programme\bin\64bit\x.exe → C:\Programme
            let mut dir = dir.to_path_buf();
            while dir.file_name().is_some_and(|n| {
                let n = n.to_string_lossy().to_lowercase();
                n.contains("uninst") || matches!(n.as_str(), "bin" | "bin64" | "64bit" | "32bit" | "x64" | "x86" | "win64" | "win32")
            }) {
                match dir.parent() { Some(p) => dir = p.to_path_buf(), None => break }
            }
            if dir.is_dir() && !is_shared_dir(&low(&dir)) {
                return dir.to_string_lossy().trim_end_matches('\\').to_string();
            }
        }
    }
    String::new()
}

// Arguments silencieux reconnus d'après le désinstalleur (Inno Setup, NSIS)
fn silent_args(exe: &Path) -> Option<&'static str> {
    let name = exe.file_name()?.to_string_lossy().to_lowercase();
    const INNO: &str = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART";
    if name.starts_with("unins") && name.len() == 12 && name[5..8].chars().all(|c| c.is_ascii_digit()) {
        return Some(INNO);
    }
    let mut head = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(std::fs::File::open(exe).ok()?, 4 << 20), &mut head).ok()?;
    let has = |pat: &[u8]| head.windows(pat.len()).any(|w| w == pat);
    if has(b"Nullsoft") {
        Some("/S")
    } else if has(b"Inno Setup") {
        Some(INNO)
    } else {
        None
    }
}

fn read_programs() -> Vec<Program> {
    let mut out: Vec<Program> = Vec::new();
    let views = [
        ("HKLM", format!(r"SOFTWARE\{UNINSTALL}")),
        ("HKLM", format!(r"SOFTWARE\WOW6432Node\{UNINSTALL}")),
        ("HKCU", format!(r"Software\{UNINSTALL}")),
    ];
    for (root, base) in &views {
        let Some(k) = open(root, base) else { continue };
        for sub in k.enum_keys().flatten() {
            let Ok(p) = k.open_subkey_with_flags(&sub, KEY_READ | KEY_WOW64_64KEY) else { continue };
            let name = sval(&p, "DisplayName");
            let uninstall = sval(&p, "UninstallString");
            if name.is_empty() || uninstall.is_empty() && sval(&p, "QuietUninstallString").is_empty()
                || p.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1
                || !sval(&p, "ParentKeyName").is_empty()
                || matches!(sval(&p, "ReleaseType").as_str(), "Update" | "Hotfix" | "Security Update")
            {
                continue;
            }
            let quiet = sval(&p, "QuietUninstallString");
            let icon = sval(&p, "DisplayIcon");
            let msi = p.get_value::<u32, _>("WindowsInstaller").unwrap_or(0) == 1 || uninstall.to_lowercase().contains("msiexec");
            let exe = exe_of(&uninstall);
            let orphan = !msi && exe.as_ref().is_some_and(|e| e.is_absolute() && !e.exists());
            let silent = msi || !quiet.is_empty() || exe.as_deref().is_some_and(|e| e.exists() && silent_args(e).is_some());
            let location = derive_location(&sval(&p, "InstallLocation"), &icon, &uninstall);
            out.push(Program {
                id: format!("{root}|{base}\\{sub}"),
                version: sval(&p, "DisplayVersion"),
                publisher: sval(&p, "Publisher"),
                size: p.get_value::<u32, _>("EstimatedSize").map(|kb| kb as u64 * 1024).unwrap_or(0),
                date: sval(&p, "InstallDate"),
                root: root.to_string(),
                key: format!("{base}\\{sub}"),
                locked: crate::vendors::protected(&format!("{name} {location} {uninstall}")),
                name, location, uninstall, quiet, icon, msi, orphan, silent,
                store: false, pkg: String::new(), family: String::new(),
            });
        }
    }
    // Même programme listé en 32 et 64 bits : une seule ligne
    out.sort_by_key(|a| a.name.to_lowercase());
    out.dedup_by(|a, b| a.name == b.name && a.version == b.version);
    out
}

// Applis du Store installées pour l'utilisateur (hors composants système et frameworks)
fn read_store() -> Vec<Program> {
    let ps = "Get-AppxPackage | ?{ -not $_.IsFramework -and -not $_.NonRemovable -and $_.SignatureKind -eq 'Store' } | \
              %{ [pscustomobject]@{ n=$_.Name; f=$_.PackageFullName; fam=$_.PackageFamilyName; v=[string]$_.Version; l=$_.InstallLocation } } | ConvertTo-Json -Compress";
    let Ok(out) = Command::new(sys(r"System32\WindowsPowerShell\v1.0\powershell.exe")).args(["-NoProfile", "-Command", ps]).creation_flags(NO_WINDOW).output() else { return Vec::new() };
    let v: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    let list = match v { Value::Array(a) => a, Value::Object(_) => vec![v], _ => Vec::new() };
    let tag = |xml: &str, t: &str| -> Option<String> {
        let a = xml.find(&format!("<{t}>"))? + t.len() + 2;
        let b = xml[a..].find(&format!("</{t}>"))? + a;
        Some(xml[a..b].trim().to_string()).filter(|s| !s.is_empty() && !s.starts_with("ms-resource"))
    };
    list.iter().map(|p| {
        let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let (n, loc) = (s("n"), s("l"));
        let xml = std::fs::read_to_string(Path::new(&loc).join("AppxManifest.xml")).unwrap_or_default();
        let pretty = n.rsplit('.').next().unwrap_or(&n).to_string();
        Program {
            id: format!("appx|{}", s("f")),
            locked: crate::vendors::protected(&n),
            name: tag(&xml, "DisplayName").unwrap_or(pretty),
            publisher: tag(&xml, "PublisherDisplayName").unwrap_or_default(),
            version: s("v"), location: String::new(), size: 0, date: String::new(),
            msi: false, store: true, orphan: false, silent: true,
            root: String::new(), key: String::new(), uninstall: String::new(), quiet: String::new(),
            icon: store_logo(&loc, tag(&xml, "Logo").unwrap_or_default().as_str()),
            pkg: s("f"), family: s("fam"),
        }
    }).collect()
}

impl Uninstaller {
    pub fn list(&self) -> Vec<Program> {
        let mut all = read_programs();
        all.extend(read_store());
        all.sort_by_key(|a| a.name.to_lowercase());
        self.0.lock().unwrap().programs = all.clone();
        all
    }

    fn get(&self, id: &str) -> Result<Program, String> {
        self.0.lock().unwrap().programs.iter().find(|p| p.id == id).cloned().ok_or_else(|| "programme inconnu : actualisez la liste".into())
    }

    // Le programme est-il encore inscrit dans Windows ?
    pub fn exists(&self, id: &str) -> Result<bool, String> {
        let p = self.get(id)?;
        if p.store {
            let out = Command::new(sys(r"System32\WindowsPowerShell\v1.0\powershell.exe")).args(["-NoProfile", "-Command", &format!("[bool](Get-AppxPackage | ?{{ $_.PackageFullName -eq '{}' }})", p.pkg.replace('\'', ""))])
                .creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
            return Ok(String::from_utf8_lossy(&out.stdout).trim().eq_ignore_ascii_case("true"));
        }
        Ok(open(&p.root, &p.key).is_some())
    }

    // Ferme les processus du programme puis lance son désinstalleur et attend qu'il rende la main
    pub fn run(&self, id: &str, silent: bool) -> Result<Value, String> {
        let p = self.get(id)?;
        if p.locked {
            return Err(LOCKED.into());
        }
        // Jamais un dossier partagé (C:\\, Program Files…) : tout ce qui tourne serait fermé
        let closed = if is_shared_dir(&low(Path::new(&p.location))) { Vec::new() } else { close_under(&p.location) };
        if p.store {
            let out = Command::new(sys(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
                .args(["-NoProfile", "-Command", &format!("Remove-AppxPackage -Package '{}'", p.pkg.replace('\'', ""))])
                .creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("échec de la suppression").to_string());
            }
            return Ok(json!({ "closed": closed, "code": 0 }));
        }
        if p.orphan {
            return Err("le désinstalleur de ce programme n'existe plus : passez directement au nettoyage des restes".into());
        }
        let status = if p.msi {
            let src = format!("{} {}", p.key, p.uninstall);
            let guid = src.find('{').and_then(|a| src[a..].find('}').map(|b| &src[a..=a + b])).ok_or("identifiant MSI introuvable")?;
            let mut args = vec!["/x", guid];
            if silent {
                // Sans droits administrateur, « /qn » échoue sans rien demander : « /qb » laisse Windows demander
                args.extend([if is_admin() { "/qn" } else { "/qb" }, "/norestart"]);
            }
            Command::new(sys(r"System32\msiexec.exe")).args(&args).status()
        } else {
            let cmd = if silent && !p.quiet.is_empty() {
                p.quiet.clone()
            } else if silent {
                match exe_of(&p.uninstall).as_deref().and_then(silent_args) {
                    Some(a) => format!("{} {a}", p.uninstall),
                    None => p.uninstall.clone(),
                }
            } else {
                p.uninstall.clone()
            };
            Command::new(sys(r"System32\cmd.exe")).raw_arg(format!("/c \"{cmd}\"")).creation_flags(NO_WINDOW).status()
        }
        .map_err(|e| e.to_string())?;
        Ok(json!({ "closed": closed, "code": status.code() }))
    }

    // Restes d'un ou plusieurs programmes (ceux de la sélection ne se protègent pas entre eux)
    pub fn scan(&self, ids: &[String]) -> Result<Value, String> {
        if ids.is_empty() || ids.len() > 50 {
            return Err("sélection invalide".into());
        }
        let progs = ids.iter().map(|id| self.get(id)).collect::<Result<Vec<_>, _>>()?;
        if progs.iter().any(|p| p.locked) {
            return Err(LOCKED.into());
        }
        let others: Vec<Program> = self.0.lock().unwrap().programs.iter().filter(|o| !ids.contains(&o.id)).cloned().collect();
        let (mut items, mut kept) = (Vec::<Item>::new(), Vec::<Value>::new());
        for p in &progs {
            let (found, k) = scan(p, &others);
            for mut it in found {
                if items.iter().any(|i| i.target.eq_ignore_ascii_case(&it.target)) {
                    continue;
                }
                it.id = items.len();
                it.prog = p.name.clone();
                items.push(it);
            }
            kept.extend(k);
        }
        let items = split_admin(items, &mut kept, full());
        let mut st = self.0.lock().unwrap();
        st.scan = items.clone();
        st.scan_for = ids.to_vec();
        Ok(json!({ "items": items, "kept": kept }))
    }

    // Restes de programmes déjà désinstallés : raccourcis cassés, dossiers vides du menu Démarrer,
    // dossiers et réglages qu'aucun programme installé ne revendique et que plus rien n'utilise
    pub fn orphans(&self) -> Value {
        if self.0.lock().unwrap().programs.is_empty() {
            self.list();
        }
        let progs = self.0.lock().unwrap().programs.clone();
        let mut kept = Vec::new();
        let items = split_admin(orphans(&progs), &mut kept, full());
        let mut st = self.0.lock().unwrap();
        st.scan = items.clone();
        st.scan_for = Vec::new();
        json!({ "items": items, "kept": kept })
    }

    pub fn reveal(&self, item: usize) -> Result<(), String> {
        let st = self.0.lock().unwrap();
        let it = st.scan.iter().find(|i| i.id == item).ok_or("élément inconnu")?;
        if matches!(it.kind, "folder" | "file" | "shortcut" | "setup") {
            Command::new(sys("explorer.exe")).raw_arg(format!("/select,\"{}\"", it.target)).spawn().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn clean(&self, ids: &[usize], recycle: bool, backup_root: &Path) -> Result<Value, String> {
        let all = full();
        let (items, name) = {
            let st = self.0.lock().unwrap();
            let names: Vec<String> = st.scan_for.iter().filter_map(|id| st.programs.iter().find(|p| &p.id == id)).map(|p| p.name.clone()).collect();
            let name = match names.len() {
                0 => "Restes de programmes déjà désinstallés".to_string(),
                1 => names[0].clone(),
                n => format!("{n} programmes : {}", names.join(", ")),
            };
            (st.scan.iter().filter(|i| ids.contains(&i.id) && (all || !needs_admin(i))).cloned().collect::<Vec<_>>(), name)
        };
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut slug = norm(&name);
        slug.truncate(40);
        let dir = backup_root.join(format!("{stamp}-{slug}"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut report = Vec::new();
        let (mut done, mut failed, mut reboot, mut freed) = (0, 0, 0, 0u64);
        // Ordre : services et tâches d'abord (ils verrouillent des fichiers), dossiers « si vides » en dernier
        let rank = |i: &Item| match i.kind {
            "service" => 0, "task" => 1, "firewall" | "regvalue" => 2, "regkey" => 3,
            _ if i.only_if_empty => 5, _ => 4,
        };
        let mut items = items;
        items.sort_by_key(|i| (rank(i), std::cmp::Reverse(i.target.len())));
        for (n, it) in items.iter().enumerate() {
            // `undo` : ce qu'il faut pour revenir en arrière (fichier de sauvegarde ou corbeille)
            let mut undo = Value::Null;
            let r = match it.kind {
                "service" => {
                    let f = format!("{n:02}-service.reg");
                    reg_export("HKLM", &format!(r"SYSTEM\CurrentControlSet\Services\{}", it.target), &dir.join(&f));
                    undo = json!({ "type": "service", "file": f });
                    delete_service(&it.target)
                }
                "task" => {
                    let f = format!("{n:02}-tache.xml");
                    let src = PathBuf::from(env_raw("WINDIR")).join("System32").join("Tasks").join(it.target.trim_start_matches('\\'));
                    if std::fs::copy(&src, dir.join(&f)).is_ok() {
                        undo = json!({ "type": "task", "file": f, "name": it.target });
                    }
                    run_ok(Command::new(sys(r"System32\schtasks.exe")).args(["/Delete", "/TN", &it.target, "/F"]))
                }
                "firewall" | "regvalue" => {
                    let f = format!("{n:02}-valeur.json");
                    undo = json!({ "type": "value", "file": f });
                    delete_value(&it.target, &dir.join(&f))
                }
                "regkey" => {
                    let f = format!("{n:02}.reg");
                    undo = json!({ "type": "key", "file": f });
                    delete_key(&it.target, it.only_if_empty, &dir.join(&f))
                }
                _ => {
                    let r = delete_path(Path::new(&it.target), recycle, it.only_if_empty);
                    if matches!(r, Ok(Some(ref m)) if m == RECYCLED) {
                        undo = json!({ "type": "bin", "path": it.target });
                    }
                    r.map(|m| m.filter(|m| m != RECYCLED))
                }
            };
            match &r {
                Ok(Some(_)) => reboot += 1,
                Ok(None) => { done += 1; freed += it.size }
                Err(_) => failed += 1,
            }
            if !matches!(r, Ok(None)) {
                undo = Value::Null;
            }
            report.push(json!({ "kind": it.kind, "path": it.path, "undo": undo, "result": match r {
                Ok(None) => "supprimé".to_string(), Ok(Some(m)) => m, Err(e) => format!("échec : {e}") } }));
        }
        let journal = json!({ "programme": name, "date": stamp, "corbeille": recycle, "annule": false, "elements": report });
        let _ = std::fs::write(dir.join("rapport.json"), serde_json::to_string_pretty(&journal).unwrap());
        Ok(json!({ "done": done, "failed": failed, "reboot": reboot, "freed": freed, "report": report, "backup": dir.to_string_lossy() }))
    }
}

// ---------- Historique et annulation ----------

fn read_journal(dir: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(dir.join("rapport.json")).ok()?).ok()
}

pub fn history(root: &Path) -> Vec<Value> {
    let mut out: Vec<Value> = list_dir(root).iter().filter(|e| is_real_dir(&e.path())).filter_map(|e| {
        let j = read_journal(&e.path())?;
        let els = j["elements"].as_array().cloned().unwrap_or_default();
        Some(json!({
            "id": e.file_name().to_string_lossy(),
            "programme": j["programme"], "date": j["date"], "annule": j["annule"],
            "supprimes": els.iter().filter(|x| x["result"] == "supprimé").count(),
            "annulables": els.iter().filter(|x| !x["undo"].is_null()).count(),
            "elements": els.iter().map(|x| json!({ "kind": x["kind"], "path": x["path"], "result": x["result"], "undo": !x["undo"].is_null() })).collect::<Vec<_>>(),
        }))
    }).collect();
    out.sort_by_key(|v| std::cmp::Reverse(v["date"].as_u64().unwrap_or(0)));
    out
}

// Remet ce qui peut l'être, dans l'ordre inverse de la suppression
pub fn undo(root: &Path, id: &str) -> Result<Value, String> {
    if id.is_empty() || id.contains(['\\', '/', ':']) || id.contains("..") {
        return Err("entrée inconnue".into());
    }
    let dir = root.join(id);
    let mut j = read_journal(&dir).ok_or("entrée inconnue")?;
    if j["annule"] == true {
        return Err("déjà annulé".into());
    }
    let file = |v: &Value| -> Result<PathBuf, String> {
        let f = v["file"].as_str().unwrap_or("");
        if f.is_empty() || f.contains(['\\', '/', ':']) || f.contains("..") { return Err("sauvegarde invalide".into()); }
        Ok(dir.join(f))
    };
    let (mut restored, mut failed, mut reboot) = (0, 0, false);
    let mut report = Vec::new();
    let all = full();
    let els = j["elements"].as_array().cloned().unwrap_or_default();
    for el in els.iter().rev() {
        let u = &el["undo"];
        if u.is_null() {
            continue;
        }
        let r: Result<(), String> = match u["type"].as_str().unwrap_or("") {
            "service" | "task" if !all => Err(NEEDS_ADMIN.into()),
            "key" => file(u).and_then(|f| if all || only_hkcu(&read_text(&f)) { Ok(f) } else { Err(NEEDS_ADMIN.into()) }).and_then(|f| run_ok(Command::new(sys(r"System32\reg.exe")).arg("import").arg(&f)).map(drop)),
            "service" => file(u).and_then(|f| run_ok(Command::new(sys(r"System32\reg.exe")).arg("import").arg(&f)).map(|_| { reboot = true; })),
            "value" => file(u).and_then(|f| restore_value(&f, all)),
            "task" => file(u).and_then(|f| {
                let name = u["name"].as_str().unwrap_or("");
                if !name.starts_with('\\') { return Err("tâche invalide".into()); }
                run_ok(Command::new(sys(r"System32\schtasks.exe")).args(["/Create", "/TN", name, "/XML"]).arg(&f).arg("/F")).map(drop)
            }),
            "bin" => restore_from_bin(Path::new(u["path"].as_str().unwrap_or(""))),
            _ => Err("type inconnu".into()),
        };
        match &r { Ok(()) => restored += 1, Err(_) => failed += 1 }
        report.push(json!({ "kind": el["kind"], "path": el["path"], "result": match r { Ok(()) => "remis".into(), Err(e) => format!("échec : {e}") } }));
    }
    j["annule"] = Value::Bool(true);
    let _ = std::fs::write(dir.join("rapport.json"), serde_json::to_string_pretty(&j).unwrap());
    Ok(json!({ "restored": restored, "failed": failed, "reboot": reboot, "report": report }))
}

// Un fichier .reg qui ne touche que les réglages de l'utilisateur
fn only_hkcu(reg: &str) -> bool {
    let mut keys = reg.lines().filter_map(|l| l.trim_start().strip_prefix('[')).peekable();
    keys.peek().is_some() && keys.all(|k| k.starts_with(r"HKEY_CURRENT_USER\"))
}

fn restore_value(f: &Path, all: bool) -> Result<(), String> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(f).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let (root, key) = split_reg(v["cle"].as_str().unwrap_or(""))?;
    if !all && root != "HKCU" {
        return Err(NEEDS_ADMIN.into());
    }
    let name = v["nom"].as_str().ok_or("valeur invalide")?;
    let hex = v["octets"].as_str().ok_or("valeur invalide")?;
    let bytes = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16)).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let vtype = match v["type"].as_u64().unwrap_or(99) {
        0 => REG_NONE, 1 => REG_SZ, 2 => REG_EXPAND_SZ, 3 => REG_BINARY, 4 => REG_DWORD, 5 => REG_DWORD_BIG_ENDIAN,
        6 => REG_LINK, 7 => REG_MULTI_SZ, 11 => REG_QWORD, _ => return Err("type de valeur inconnu".into()),
    };
    let (k, _) = hkey(root).create_subkey_with_flags(key, KEY_ALL_ACCESS | KEY_WOW64_64KEY).map_err(|e| e.to_string())?;
    k.set_raw_value(name, &winreg::RegValue { bytes: bytes.into(), vtype }).map_err(|e| e.to_string())
}

// Corbeille : fichiers $I (chemin d'origine) et $R (contenu) dans X:\$Recycle.Bin\<SID>
fn restore_from_bin(orig: &Path) -> Result<(), String> {
    let s = orig.to_string_lossy();
    if s.len() < 4 || !s[1..].starts_with(":\\") {
        return Err("chemin invalide".into());
    }
    if orig.exists() {
        return Err("un élément du même nom existe déjà".into());
    }
    let bin = PathBuf::from(format!("{}\\$Recycle.Bin", &s[..2]));
    for sid in list_dir(&bin) {
        for e in list_dir(&sid.path()) {
            let n = e.file_name().to_string_lossy().to_string();
            let Some(rest) = n.strip_prefix("$I") else { continue };
            let Ok(data) = std::fs::read(e.path()) else { continue };
            if data.len() < 28 {
                continue;
            }
            // Version 2 (Windows 10+) : longueur en caractères à l'octet 24 ; version 1 : 260 caractères fixes
            let (start, len) = if data[0] == 2 { (28, u32::from_le_bytes([data[24], data[25], data[26], data[27]]) as usize) } else { (24, 260) };
            let end = (start + len * 2).min(data.len());
            let path = utf16(&data[start..end]).trim_end_matches('\0').to_string();
            if !path.eq_ignore_ascii_case(&s) {
                continue;
            }
            let r = sid.path().join(format!("$R{rest}"));
            if let Some(parent) = orig.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::rename(&r, orig).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(e.path());
            return Ok(());
        }
    }
    Err("introuvable dans la corbeille (vidée ?)".into())
}

// ---------- Recherche des restes ----------

fn protected_path(p: &str) -> bool {
    let p = p.trim_end_matches('\\');
    let up = env("USERPROFILE");
    let (pf, pf86, pd) = (env("ProgramFiles"), env("ProgramFiles(x86)"), env("ProgramData"));
    let (ad, lad) = (env("APPDATA"), env("LOCALAPPDATA"));
    let windir = env("WINDIR");
    let exact = [
        pf.clone(), pf86.clone(), pd.clone(), ad.clone(), lad.clone(), up.clone(), env("PUBLIC"), env("TEMP"),
        format!(r"{up}\appdata"), format!(r"{up}\appdata\locallow"), format!(r"{up}\documents"), format!(r"{up}\downloads"),
        format!(r"{up}\desktop"), format!(r"{up}\pictures"), format!(r"{up}\videos"), format!(r"{up}\music"), format!(r"{up}\onedrive"), format!(r"{up}\saved games"), format!(r"{lad}\programs"), format!(r"{lad}\packages"),
        format!(r"{lad}\microsoft"), format!(r"{ad}\microsoft"), format!(r"{pd}\microsoft"), format!(r"{pf}\common files"),
        format!(r"{pf86}\common files"), format!(r"{ad}\microsoft\windows\start menu\programs"),
        format!(r"{pd}\microsoft\windows\start menu\programs"), r"c:\users".into(),
    ];
    p.len() <= 3 || exact.iter().any(|e| !e.is_empty() && e == p) || (!windir.is_empty() && p.starts_with(&windir))
        || p.contains(r"\windowsapps") || p.contains("periphhub") || crate::vendors::protected(p)
}

struct Matcher {
    strong: Vec<String>,
    near: String, // deux premiers mots d'un nom plus long : « Epic Games » contient aussi les jeux
    words: Vec<String>,
    publisher: String,
    big: bool,
    loc: String, // en minuscules, sans \ final
    other_locs: Vec<String>,
    other_names: Vec<String>,
}

impl Matcher {
    fn new(p: &Program, others: &[Program]) -> Self {
        // Nom sans numéro de version ni parenthèses : « Discord 1.0.9 (x64) » → discord
        let mut clean = String::new();
        let mut depth = 0;
        for c in p.name.chars() {
            match c { '(' | '[' => depth += 1, ')' | ']' => depth -= 1, _ if depth == 0 => clean.push(c), _ => {} }
        }
        let words_raw: Vec<&str> = clean.split(|c: char| c.is_whitespace() || c == '-' || c == '_').filter(|w| !w.is_empty()).collect();
        let base: Vec<&str> = words_raw.iter().copied().filter(|w| !w.chars().any(|c| c.is_ascii_digit()) || w.chars().any(|c| c.is_alphabetic()) && !w.contains('.')).collect();
        let mut strong = vec![norm(&base.join(""))];
        let near = if base.len() > 2 { norm(&base[..2].join("")) } else { String::new() };
        if !p.location.is_empty() {
            strong.push(norm(Path::new(&p.location).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default().as_str()));
        }
        let keyname = p.key.rsplit('\\').next().unwrap_or("");
        if !keyname.starts_with('{') {
            strong.push(norm(keyname.trim_end_matches("_is1")));
        }
        if !p.family.is_empty() {
            strong.push(norm(p.pkg.split('_').next().unwrap_or("")));
        }
        if let Some(stem) = exe_of(p.icon.split(',').next().unwrap_or("")).and_then(|e| e.file_stem().map(|s| norm(&s.to_string_lossy()))) {
            strong.push(stem);
        }
        strong.retain(|s| s.len() >= 4 && !STOP.contains(&s.as_str()));
        strong.sort();
        strong.dedup();
        let mut publisher = norm(&p.publisher);
        for suffix in ["inc", "ltd", "llc", "gmbh", "corporation", "corp", "co", "sas", "sa", "srl", "limited", "ag", "ab", "bv", "oy"] {
            if let Some(s) = publisher.strip_suffix(suffix) {
                if s.len() >= 3 { publisher = s.to_string(); }
            }
        }
        let big = BIG_VENDORS.contains(&norm(&p.publisher).as_str()) || BIG_VENDORS.contains(&publisher.as_str());
        let words = if big { Vec::new() } else {
            base.iter().map(|w| norm(w)).filter(|w| w.len() >= 5 && !STOP.contains(&w.as_str())).collect()
        };
        let loc = p.location.to_lowercase().trim_end_matches('\\').to_string();
        Matcher {
            strong, near, words, publisher, big,
            // Une 2e inscription du même programme (autre version, 32/64 bits) ne protège pas son dossier
            other_locs: others.iter().map(|o| o.location.to_lowercase().trim_end_matches('\\').to_string())
                .filter(|o| !o.is_empty() && *o != loc).collect(),
            loc,
            other_names: others.iter().map(|o| norm(&o.name)).collect(),
        }
    }

    fn score(&self, name: &str) -> u8 {
        let n = norm(name);
        if n.len() < 3 {
            return 0;
        }
        if self.strong.contains(&n) {
            return 3;
        }
        if self.other_names.contains(&n) {
            return 0;
        }
        // Seulement « le nom trouvé contient celui du programme » : l'inverse (« Uninstall » dans
        // « BCUninstaller ») attrapait les dossiers d'autres programmes
        // et en début de mot : « TestToolsTeamFoundation » ne contient pas « steam »
        let toks = tokens(name);
        let starts = (0..toks.len()).map(|i| toks[i..].concat()).collect::<Vec<_>>();
        if self.strong.iter().any(|s| s.len() >= 5 && starts.iter().any(|t| t.starts_with(s.as_str()))) {
            return 2;
        }
        if self.near.len() >= 5 && n == self.near || self.words.iter().any(|w| toks.contains(w)) {
            return 1;
        }
        0
    }

    // Le texte (commande, chemin) désigne-t-il le dossier du programme ? Pas s'il vise un autre
    // programme installé à l'intérieur (Wallpaper Engine dans le dossier de Steam)
    fn in_loc(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        let lp = format!("{}\\", self.loc);
        !self.loc.is_empty() && self.loc.len() > 3 && (text.contains(&lp) || text.trim_matches('"').ends_with(&self.loc))
            && !self.other_locs.iter().any(|o| o.starts_with(&lp) && text.contains(o.as_str()))
    }

    // Chemin utilisable ? Sinon, raison pour laquelle il est gardé
    fn path_ok(&self, p: &str) -> Result<(), String> {
        if protected_path(p) {
            return Err("dossier de Windows ou de l'utilisateur".into());
        }
        let inside_mine = !self.loc.is_empty() && (p == self.loc || p.starts_with(&format!("{}\\", self.loc)));
        for o in &self.other_locs {
            if o == p || o.starts_with(&format!("{p}\\")) {
                return Err(format!("contient un autre programme installé ({o})"));
            }
            if !inside_mine && p.starts_with(&format!("{o}\\")) {
                return Err(format!("fait partie d'un autre programme ({o})"));
            }
        }
        Ok(())
    }
}

fn dir_size(p: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![p.to_path_buf()];
    let mut seen = 0;
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 200_000 {
                return total;
            }
            match e.metadata() {
                Ok(m) if m.is_dir() => if is_real_dir(&e.path()) { stack.push(e.path()) },
                Ok(m) => total += m.len(),
                Err(_) => {}
            }
        }
    }
    total
}

struct Scan<'a> {
    m: &'a Matcher,
    items: Vec<Item>,
    kept: Vec<Value>,
}

impl Scan<'_> {
    fn has(&self, target: &str) -> bool {
        let t = target.to_lowercase();
        self.items.iter().any(|i| {
            let it = i.target.to_lowercase();
            it == t || matches!(i.kind, "folder") && !i.only_if_empty && t.starts_with(&format!("{it}\\"))
        })
    }

    fn add_path(&mut self, path: &Path, kind: &'static str, mut conf: u8, mut why: &str, mut only_if_empty: bool) {
        let target = path.to_string_lossy().trim_end_matches('\\').to_string();
        if conf == 0 || self.has(&target) {
            return;
        }
        // Dossier parent du programme (C:\Program Files\Éditeur) : seulement s'il ne reste rien dedans
        if !self.m.loc.is_empty() && self.m.loc.starts_with(&format!("{}\\", low(path))) {
            (conf, why, only_if_empty) = (2, "Dossier parent (supprimé seulement s'il est vide)", true);
        }
        if let Err(reason) = self.m.path_ok(&low(path)) {
            if conf >= 2 && !self.kept.iter().any(|k| k["path"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(&target))) {
                self.kept.push(json!({ "path": target, "why": reason }));
            }
            return;
        }
        let size = if path.is_dir() { if only_if_empty { 0 } else { dir_size(path) } } else { path.metadata().map(|m| m.len()).unwrap_or(0) };
        let id = self.items.len();
        self.items.push(Item { id, kind, path: target.clone(), conf, size, why: why.into(), prog: String::new(), target, only_if_empty });
    }

    #[allow(clippy::too_many_arguments)]
    fn add_reg(&mut self, kind: &'static str, root: &str, key: &str, value: Option<&str>, label: String, conf: u8, why: &str, only_if_empty: bool) {
        let target = match value { Some(v) => format!("{root}\\{key}|{v}"), None => format!("{root}\\{key}") };
        if crate::vendors::protected(&target) || crate::vendors::protected(&label) {
            return;
        }
        if self.items.iter().any(|i| i.target.eq_ignore_ascii_case(&target)) {
            return;
        }
        let id = self.items.len();
        self.items.push(Item { id, kind, path: label, conf, size: 0, why: why.into(), prog: String::new(), target, only_if_empty });
    }
}

fn utf16(data: &[u8]) -> String {
    let wide: Vec<u16> = data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&wide)
}

fn list_dir(p: &Path) -> Vec<std::fs::DirEntry> {
    std::fs::read_dir(p).map(|rd| rd.flatten().collect()).unwrap_or_default()
}

fn contains_path(file: &Path, m: &Matcher) -> bool {
    if m.loc.len() <= 3 {
        return false;
    }
    let Ok(data) = std::fs::read(file) else { return false };
    if data.len() > 1 << 20 {
        return false;
    }
    let ascii = String::from_utf8_lossy(&data).to_lowercase();
    ascii.contains(&m.loc) || utf16(&data).to_lowercase().contains(&m.loc)
}

fn read_text(file: &Path) -> String {
    let Ok(data) = std::fs::read(file) else { return String::new() };
    if data.starts_with(&[0xFF, 0xFE]) {
        utf16(&data[2..])
    } else {
        String::from_utf8_lossy(&data).into_owned()
    }
}

fn scan(p: &Program, others: &[Program]) -> (Vec<Item>, Vec<Value>) {
    let m = Matcher::new(p, others);
    let mut s = Scan { m: &m, items: Vec::new(), kept: Vec::new() };
    // Chemins avec leur vraie casse (affichage) ; les comparaisons se font en minuscules
    let up = env_raw("USERPROFILE");
    let (ad, lad, pd) = (env_raw("APPDATA"), env_raw("LOCALAPPDATA"), env_raw("ProgramData"));

    // 1. Dossier d'installation
    if !m.loc.is_empty() && Path::new(&p.location).exists() {
        // D:\\Jeux annoncé comme dossier d'un seul jeu : jamais coché d'office
        let folder = norm(m.loc.rsplit('\\').next().unwrap_or(""));
        let shallow = m.loc.matches('\\').count() < 2 && !norm(&p.name).contains(&folder);
        let (conf, why) = if shallow { (1, "Dossier d'installation annoncé, au nom différent : vérifiez son contenu") } else { (3, "Dossier d'installation") };
        s.add_path(Path::new(&p.location), "folder", conf, why, false);
    }

    // 2. Dossiers de données, de cache et du menu Démarrer (niveau 1, et niveau 2 dans le dossier de l'éditeur)
    let roots: Vec<(String, u8, &str)> = vec![
        (env_raw("ProgramFiles"), 3, "Programmes"), (env_raw("ProgramFiles(x86)"), 3, "Programmes (x86)"),
        (pd.clone(), 3, "Données partagées (ProgramData)"), (ad.clone(), 3, "Données de l'utilisateur (AppData\\Roaming)"),
        (lad.clone(), 3, "Données locales (AppData\\Local)"), (format!(r"{lad}\Programs"), 3, "Programmes de l'utilisateur"),
        (format!(r"{up}\AppData\LocalLow"), 3, "Données (AppData\\LocalLow)"), (env_raw("TEMP"), 2, "Fichiers temporaires"),
        (format!(r"{ad}\Microsoft\Windows\Start Menu\Programs"), 3, "Menu Démarrer"),
        (format!(r"{pd}\Microsoft\Windows\Start Menu\Programs"), 3, "Menu Démarrer (tous les utilisateurs)"),
        (format!(r"{up}\Documents"), 1, "Documents (peut contenir des sauvegardes de jeu)"),
        (format!(r"{up}\Saved Games"), 1, "Parties sauvegardées"),
    ];
    for (root, cap, label) in &roots {
        for e in list_dir(Path::new(root)) {
            let name = e.file_name().to_string_lossy().to_string();
            let path = e.path();
            let is_dir = path.is_dir();
            let sc = m.score(&name).min(*cap);
            if sc > 0 {
                let kind = if is_dir { "folder" } else if name.to_lowercase().ends_with(".lnk") { "shortcut" } else { "file" };
                s.add_path(&path, kind, sc, label, false);
            } else if is_dir && !m.big && m.publisher.len() >= 3 && norm(&name) == m.publisher {
                // Dossier de l'éditeur : son contenu lié au programme, puis lui-même s'il ne reste rien
                let kids = list_dir(&path);
                let mut matched = 0;
                for k in &kids {
                    let kn = k.file_name().to_string_lossy().to_string();
                    let ks = m.score(&kn).min(*cap);
                    if ks > 0 {
                        matched += 1;
                        s.add_path(&k.path(), if k.path().is_dir() { "folder" } else { "file" }, ks, label, false);
                    }
                }
                if matched > 0 && matched == kids.len() {
                    s.add_path(&path, "folder", 2, "Dossier de l'éditeur (supprimé seulement s'il est vide)", true);
                }
            }
        }
    }
    // Paquet du Store : son dossier de données
    if !p.family.is_empty() {
        s.add_path(&Path::new(&lad).join("Packages").join(&p.family), "folder", 3, "Données de l'appli du Store", false);
    }

    // 3. Raccourcis (menu Démarrer, bureau) qui pointent vers le programme
    let mut stack: Vec<(PathBuf, u8)> = vec![
        (PathBuf::from(format!(r"{ad}\Microsoft\Windows\Start Menu")), 0), (PathBuf::from(format!(r"{pd}\Microsoft\Windows\Start Menu")), 0),
        (PathBuf::from(format!(r"{up}\Desktop")), 2), (PathBuf::from(format!(r"{}\Desktop", env_raw("PUBLIC"))), 2),
        (PathBuf::from(format!(r"{ad}\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar")), 2),
    ];
    while let Some((d, depth)) = stack.pop() {
        for e in list_dir(&d) {
            let path = e.path();
            if path.is_dir() {
                if depth < 3 { stack.push((path, depth + 1)); }
                continue;
            }
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !(name.ends_with(".lnk") || name.ends_with(".url")) {
                continue;
            }
            if contains_path(&path, &m) {
                s.add_path(&path, "shortcut", 3, "Raccourci vers le programme", false);
            } else {
                let stem = name.trim_end_matches(".lnk").trim_end_matches(".url");
                s.add_path(&path, "shortcut", m.score(stem).min(2), "Raccourci au nom du programme", false);
            }
        }
    }

    // 4. Installeurs téléchargés
    for e in list_dir(Path::new(&format!(r"{up}\Downloads"))) {
        let name = e.file_name().to_string_lossy().to_lowercase();
        let ext_ok = [".exe", ".msi", ".msix", ".appx", ".zip", ".7z", ".rar"].iter().any(|x| name.ends_with(x));
        if !ext_ok || e.path().is_dir() {
            continue;
        }
        let stem = name.rsplit_once('.').map(|(a, _)| a).unwrap_or(&name);
        let sc = m.score(stem).max(m.score(&stem.replace(|c: char| c.is_ascii_digit() || c == '.', "")));
        s.add_path(&e.path(), "setup", sc.min(2), "Installeur téléchargé", false);
    }

    // 5. Registre : clés du programme et de l'éditeur
    for (root, base, label) in [("HKCU", "Software", "HKCU\\Software"), ("HKLM", "SOFTWARE", "HKLM\\SOFTWARE"), ("HKLM", r"SOFTWARE\WOW6432Node", "HKLM\\SOFTWARE\\WOW6432Node")] {
        let Some(k) = open(root, base) else { continue };
        for sub in k.enum_keys().flatten() {
            let ln = sub.to_lowercase();
            if REG_SKIP.contains(&ln.as_str()) {
                continue;
            }
            let sc = m.score(&sub);
            if sc > 0 {
                s.add_reg("regkey", root, &format!(r"{base}\{sub}"), None, format!(r"{label}\{sub}"), sc, "Réglages du programme", false);
            } else if !m.big && m.publisher.len() >= 3 && norm(&sub) == m.publisher {
                let Ok(pk) = k.open_subkey_with_flags(&sub, KEY_READ | KEY_WOW64_64KEY) else { continue };
                let kids: Vec<String> = pk.enum_keys().flatten().collect();
                let mut matched = 0;
                for kid in &kids {
                    let ks = m.score(kid);
                    if ks > 0 {
                        matched += 1;
                        s.add_reg("regkey", root, &format!(r"{base}\{sub}\{kid}"), None, format!(r"{label}\{sub}\{kid}"), ks, "Réglages du programme", false);
                    }
                }
                if matched > 0 && matched == kids.len() && pk.enum_values().count() == 0 {
                    s.add_reg("regkey", root, &format!(r"{base}\{sub}"), None, format!(r"{label}\{sub}"), 2, "Clé de l'éditeur (supprimée seulement si elle est vide)", true);
                }
            }
        }
    }
    // Inscription dans la liste des programmes, si le désinstalleur l'a laissée
    if !p.store && open(&p.root, &p.key).is_some() {
        s.add_reg("regkey", &p.root, &p.key, None, format!("{}\\{}", p.root, p.key), 3, "Inscription dans « Programmes installés »", false);
    }

    // 6. Démarrage automatique
    let runs = [("HKCU", r"Software\Microsoft\Windows\CurrentVersion\Run"), ("HKCU", r"Software\Microsoft\Windows\CurrentVersion\RunOnce"),
        ("HKLM", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"), ("HKLM", r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run"),
        ("HKLM", r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce")];
    let mut startup_names = Vec::new();
    for (root, key) in runs {
        let Some(k) = open(root, key) else { continue };
        for (name, v) in k.enum_values().flatten() {
            let data = v.to_string().to_lowercase();
            let sc = if m.in_loc(&data) { 3 } else { m.score(&name).min(2) };
            if sc > 0 {
                startup_names.push(name.clone());
                s.add_reg("regvalue", root, key, Some(&name), format!("Démarrage : {name}"), sc, "Lancement automatique avec Windows", false);
            }
        }
    }
    for root in ["HKCU", "HKLM"] {
        for sub in ["Run", "Run32", "StartupFolder"] {
            let key = format!(r"{}\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\{sub}", if root == "HKCU" { "Software" } else { "SOFTWARE" });
            let Some(k) = open(root, &key) else { continue };
            for (name, _) in k.enum_values().flatten() {
                let sc = if startup_names.contains(&name) { 3 } else { m.score(name.trim_end_matches(".lnk")).min(2) };
                if sc > 0 {
                    s.add_reg("regvalue", root, &key, Some(&name), format!("Démarrage (état) : {name}"), sc, "Entrée de l'onglet Démarrage du Gestionnaire des tâches", false);
                }
            }
        }
    }
    // Chemins d'applis (commande « Exécuter »)
    for key in [r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths", r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths"] {
        let Some(k) = open("HKLM", key) else { continue };
        for sub in k.enum_keys().flatten() {
            let Ok(a) = k.open_subkey_with_flags(&sub, KEY_READ | KEY_WOW64_64KEY) else { continue };
            if m.in_loc(&sval(&a, "").to_lowercase()) {
                s.add_reg("regkey", "HKLM", &format!(r"{key}\{sub}"), None, format!("Raccourci « Exécuter » : {sub}"), 3, "Chemin d'appli", false);
            }
        }
    }

    // 7. Services
    if let Some(k) = open("HKLM", r"SYSTEM\CurrentControlSet\Services") {
        for sub in k.enum_keys().flatten() {
            let Ok(sk) = k.open_subkey_with_flags(&sub, KEY_READ | KEY_WOW64_64KEY) else { continue };
            let image = sval(&sk, "ImagePath").to_lowercase();
            if !image.is_empty() && m.in_loc(&image) && !crate::vendors::protected(&format!("{sub} {image}")) {
                let shown = sval(&sk, "DisplayName");
                let id = s.items.len();
                s.items.push(Item { id, kind: "service", path: format!("Service : {}", if shown.is_empty() || shown.starts_with('@') { &sub } else { &shown }),
                    conf: 3, size: 0, why: "Service Windows du programme".into(), prog: String::new(), target: sub, only_if_empty: false });
            }
        }
    }

    // 8. Tâches planifiées (hors tâches de Windows)
    let tasks_root = PathBuf::from(env("WINDIR")).join(r"System32\Tasks");
    let mut stack = vec![tasks_root.clone()];
    while let Some(d) = stack.pop() {
        for e in list_dir(&d) {
            let path = e.path();
            if path.is_dir() {
                if !e.file_name().to_string_lossy().eq_ignore_ascii_case("microsoft") { stack.push(path); }
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let text = read_text(&path).to_lowercase();
            let sc = if m.in_loc(&text) { 3 } else { m.score(&name).min(2) };
            if sc > 0 && !crate::vendors::protected(&name) {
                let tn = format!("\\{}", path.strip_prefix(&tasks_root).unwrap_or(&path).to_string_lossy());
                let id = s.items.len();
                s.items.push(Item { id, kind: "task", path: format!("Tâche planifiée : {tn}"), conf: sc, size: 0,
                    why: "Tâche planifiée du programme".into(), prog: String::new(), target: tn, only_if_empty: false });
            }
        }
    }

    // 9. Règles du pare-feu pour les exe du programme
    let fw = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
    if let Some(k) = open("HKLM", fw) {
        for (name, v) in k.enum_values().flatten() {
            let data = v.to_string();
            let dl = data.to_lowercase();
            if dl.split('|').any(|f| f.strip_prefix("app=").is_some_and(|a| m.in_loc(a))) {
                let rule = data.split('|').find_map(|f| f.strip_prefix("Name=")).unwrap_or(&name).to_string();
                s.add_reg("firewall", "HKLM", fw, Some(&name), format!("Pare-feu : {rule}"), 3, "Règle du pare-feu", false);
            }
        }
    }

    (s.items, s.kept)
}

// ---------- Restes de programmes déjà désinstallés ----------

// Dossiers et clés jamais proposés : Windows, pilotes, gros éditeurs, bibliothèques de jeux
const ORPHAN_SKIP: &[&str] = &[
    "microsoft", "windows", "packages", "temp", "tmp", "programs", "commonfiles", "windowsapps", "modifiablewindowsapps",
    "referenceassemblies", "msbuild", "dotnet", "windowspowershell", "uninstallinformation", "windowsdefender",
    "windowsdefenderadvancedthreatprotection", "windowsmail", "windowsmediaplayer", "windowsnt", "windowsphotoviewer",
    "windowssidebar", "internetexplorer", "packagecache", "crashdumps", "d3dscache", "connecteddevicesplatform", "comms",
    "virtualstore", "publishers", "peernetworking", "fontcache", "history", "usoshared", "usoprivate", "ssh",
    "softwaredistribution", "regidcom", "microsoftcorporation", "applicationdata", "desktop", "documents", "programdata",
    "classes", "policies", "wow6432node", "clients", "registeredapplications", "appdatalow", "appevents", "console",
    "control", "environment", "keyboardlayout", "network", "printers", "system", "volatileenvironment", "eudc",
    "ati", "amd", "nvidia", "nvidiacorporation", "intel", "realtek", "google", "adobe", "razer", "gigabyte",
    // Lanceurs et bibliothèques de jeux : souvent hors de la liste des programmes, avec les parties sauvegardées
    "steam", "epicgames", "eagames", "electronicarts", "ubisoft", "battlenet", "blizzardentertainment", "gogcom", "gog",
    "rockstargames", "minecraft", "curseforge", "itch", "playnite", "savedgames", "mygames",
    // Windows et dossiers partagés par plusieurs programmes (InstallShield : désinstalleurs d'autres programmes)
    "installshieldinstallationinformation", "common", "onedrive", "peerdistrepub", "speech", "whesvc", "mssdk",
    "syncengines", "changetracker", "deviceinfo", "khronos",
];
// Préfixes d'éditeurs de Windows et de pilotes (AMDIdentifyWindow, NVIDIA Corporation…)
const ORPHAN_VENDOR_PREFIX: &[&str] = &["amd", "ati", "nvidia", "intel", "realtek", "microsoft", "windows", "adobe", "google", "razer", "gigabyte"];
const DAY: u64 = 86_400;

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// Dernière modification dans le dossier (en secondes) et présence de programmes (.exe, .dll, .sys)
fn last_activity(p: &Path) -> Option<(u64, bool)> {
    let secs = |m: &std::fs::Metadata| m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let mut newest = secs(&std::fs::symlink_metadata(p).ok()?);
    let mut bin = false;
    let mut stack = vec![p.to_path_buf()];
    let mut seen = 0;
    while let Some(d) = stack.pop() {
        for e in list_dir(&d) {
            seen += 1;
            if seen > 20_000 {
                return None; // trop gros pour juger : on n'y touche pas
            }
            let Ok(m) = e.metadata() else { continue };
            newest = newest.max(secs(&m));
            if m.is_dir() {
                if is_real_dir(&e.path()) { stack.push(e.path()); }
            } else if let Some(x) = e.path().extension() {
                bin |= ["exe", "dll", "sys"].iter().any(|b| x.eq_ignore_ascii_case(b));
            }
        }
    }
    Some((newest, bin))
}

// Cibles des raccourcis, lues en une fois par le shell Windows
fn shortcut_targets(files: &[PathBuf]) -> Vec<(PathBuf, String)> {
    if files.is_empty() {
        return Vec::new();
    }
    let list = std::env::temp_dir().join(format!("periphhub-lnk-{}.txt", std::process::id()));
    let text: String = files.iter().map(|f| f.to_string_lossy().to_string() + "\n").collect();
    if std::fs::write(&list, text).is_err() {
        return Vec::new();
    }
    let ps = "$OutputEncoding=[Text.Encoding]::UTF8; [Console]::OutputEncoding=[Text.Encoding]::UTF8; $w=New-Object -ComObject WScript.Shell; \
              Get-Content -LiteralPath $env:PH_LIST -Encoding UTF8 | %{ $_ + '|' + $w.CreateShortcut($_).TargetPath }";
    let out = Command::new(sys(r"System32\WindowsPowerShell\v1.0\powershell.exe")).args(["-NoProfile", "-NonInteractive", "-Command", ps]).env("PH_LIST", &list)
        .creation_flags(NO_WINDOW).output();
    let _ = std::fs::remove_file(&list);
    let Ok(out) = out else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| {
        let (f, t) = l.trim().rsplit_once('|')?;
        Some((PathBuf::from(f), t.to_string()))
    }).collect()
}

fn orphans(progs: &[Program]) -> Vec<Item> {
    let matchers: Vec<Matcher> = progs.iter().map(|p| Matcher::new(p, &[])).collect();
    let pubs: Vec<String> = matchers.iter().map(|m| m.publisher.clone()).chain(progs.iter().map(|p| norm(&p.publisher))).filter(|p| p.len() >= 3).collect();
    let locs: Vec<String> = progs.iter().map(|p| p.location.to_lowercase()).filter(|l| l.len() > 3).collect();
    // Ce qui est utilisé en ce moment : services, démarrage, processus ouverts
    let mut in_use: Vec<String> = Vec::new();
    if let Some(k) = open("HKLM", r"SYSTEM\CurrentControlSet\Services") {
        in_use.extend(k.enum_keys().flatten().filter_map(|s| k.open_subkey_with_flags(&s, KEY_READ).ok()).map(|sk| sval(&sk, "ImagePath").to_lowercase()));
    }
    for (root, key) in [("HKCU", r"Software\Microsoft\Windows\CurrentVersion\Run"), ("HKLM", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"),
        ("HKLM", r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run")] {
        if let Some(k) = open(root, key) { in_use.extend(k.enum_values().flatten().map(|(_, v)| v.to_string().to_lowercase())); }
    }
    in_use.extend(crate::procs::list().into_iter().filter_map(|p| p.path).map(|p| p.to_lowercase()));
    in_use.retain(|s| !s.is_empty());
    let claimed = |name: &str, path: &str| {
        let n = norm(name);
        n.len() < 3 || name.starts_with('.') || name.starts_with('{') || ORPHAN_SKIP.iter().any(|s| n == *s || n.starts_with(s) && s.len() >= 5)
            || KEEP.get().is_some_and(|k| k.contains(&n.as_str())) || crate::vendors::protected(name)
            || ORPHAN_VENDOR_PREFIX.iter().any(|v| n.starts_with(v))
            || BIG_VENDORS.contains(&n.as_str()) || pubs.contains(&n) || matchers.iter().any(|m| m.score(name) >= 2)
            || !path.is_empty() && (locs.iter().any(|l| l == path || l.starts_with(&format!("{path}\\")) || path.starts_with(&format!("{l}\\")))
                || in_use.iter().any(|u| u.contains(&format!("{path}\\"))))
    };
    let mut items: Vec<Item> = Vec::new();
    #[allow(clippy::too_many_arguments)]
    fn push(items: &mut Vec<Item>, kind: &'static str, path: String, target: String, conf: u8, size: u64, why: String, only_if_empty: bool) {
        let id = items.len();
        items.push(Item { id, kind, path, conf, size, why, prog: String::new(), target, only_if_empty });
    }
    let (up, ad, lad, pd) = (env_raw("USERPROFILE"), env_raw("APPDATA"), env_raw("LOCALAPPDATA"), env_raw("ProgramData"));
    let now = now_secs();

    // 1. Raccourcis dont la cible n'existe plus (sur un disque présent)
    let mut lnks = Vec::new();
    let mut stack: Vec<(PathBuf, u8)> = vec![
        (PathBuf::from(format!(r"{ad}\Microsoft\Windows\Start Menu\Programs")), 0), (PathBuf::from(format!(r"{pd}\Microsoft\Windows\Start Menu\Programs")), 0),
        (PathBuf::from(format!(r"{up}\Desktop")), 3), (PathBuf::from(format!(r"{}\Desktop", env_raw("PUBLIC"))), 3),
        (PathBuf::from(format!(r"{ad}\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar")), 3),
    ];
    let mut start_dirs = Vec::new();
    while let Some((d, depth)) = stack.pop() {
        for e in list_dir(&d) {
            let p = e.path();
            if is_real_dir(&p) {
                if depth < 3 { stack.push((p.clone(), depth + 1)); start_dirs.push(p); }
            } else if e.file_name().to_string_lossy().to_lowercase().ends_with(".lnk") {
                lnks.push(p);
            }
        }
    }
    for (f, target) in shortcut_targets(&lnks) {
        let t = Path::new(&target);
        let drive_ok = target.len() > 3 && Path::new(&target[..3]).exists();
        if drive_ok && t.is_absolute() && !t.exists() && !protected_path(&low(&f)) {
            push(&mut items, "shortcut", f.to_string_lossy().into(), f.to_string_lossy().into(), 3, 0, format!("Raccourci cassé : « {target} » n'existe plus"), false);
        }
    }
    // 2. Dossiers du menu Démarrer vides (ou qui ne contenaient que des raccourcis cassés)
    const START_KEEP: &[&str] = &["startup", "démarrage", "administrative tools", "windows administrative tools", "accessibility",
        "accessories", "maintenance", "system tools", "windows powershell", "windows tools", "windows accessories",
        "windows ease of access", "windows system", "outils d'administration windows", "accessoires windows", "options d'ergonomie"];
    start_dirs.sort_by_key(|d| std::cmp::Reverse(d.as_os_str().len()));
    for d in start_dirs {
        let name = d.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if START_KEEP.contains(&name.as_str()) || !low(&d).contains(r"\start menu\programs\") || protected_path(&low(&d)) {
            continue;
        }
        let left = list_dir(&d).iter().filter(|e| {
            let el = low(&e.path());
            !items.iter().any(|i| i.target.to_lowercase() == el)
        }).count();
        if left == 0 {
            push(&mut items, "folder", d.to_string_lossy().into(), d.to_string_lossy().into(), 3, 0,
                "Dossier vide du menu Démarrer (supprimé seulement s'il est vide)".into(), true);
        }
    }
    // 3. Dossiers de données qu'aucun programme installé ne revendique, inutilisés depuis 6 mois
    let roots = [(env_raw("ProgramFiles"), "Programmes"), (env_raw("ProgramFiles(x86)"), "Programmes (x86)"), (pd.clone(), "ProgramData"),
        (ad.clone(), "AppData\\Roaming"), (lad.clone(), "AppData\\Local"), (format!(r"{up}\AppData\LocalLow"), "AppData\\LocalLow"),
        (format!(r"{lad}\Programs"), "Programmes de l'utilisateur")];
    for (root, label) in &roots {
        for e in list_dir(Path::new(root)) {
            let p = e.path();
            let (name, pl) = (e.file_name().to_string_lossy().to_string(), low(&p));
            if !is_real_dir(&p) || protected_path(&pl) || claimed(&name, &pl) {
                continue;
            }
            let Some((last, bin)) = last_activity(&p) else { continue };
            let age = now.saturating_sub(last) / DAY;
            if age < 180 {
                continue;
            }
            let months = age / 30;
            let (conf, why) = if age >= 365 && !bin {
                (2, format!("{label} : aucun programme installé ne l'utilise, rien n'y a changé depuis {months} mois"))
            } else {
                (1, format!("{label} : sans programme installé, inutilisé depuis {months} mois{}", if bin { " (contient des programmes : peut-être un logiciel portable)" } else { "" }))
            };
            push(&mut items, "folder", p.to_string_lossy().into(), p.to_string_lossy().into(), conf, dir_size(&p), why, false);
        }
    }
    // 4. Réglages (HKCU\Software) d'éditeurs sans programme installé, inchangés depuis un an
    if let Some(k) = open("HKCU", "Software") {
        for sub in k.enum_keys().flatten() {
            if claimed(&sub, "") {
                continue;
            }
            let Ok(sk) = k.open_subkey_with_flags(&sub, KEY_READ) else { continue };
            let Ok(info) = sk.query_info() else { continue };
            let ft = info.last_write_time;
            let secs = ((ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64) / 10_000_000;
            let age = now.saturating_sub(secs.saturating_sub(11_644_473_600)) / DAY;
            if age >= 365 {
                push(&mut items, "regkey", format!(r"HKCU\Software\{sub}"), format!(r"HKCU\Software\{sub}"), 1, 0,
                    format!("Réglages sans programme installé, inchangés depuis {} mois", age / 30), false);
            }
        }
    }
    items
}

// ---------- Suppression ----------

fn run_ok(c: &mut Command) -> Result<Option<String>, String> {
    let out = c.creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(None) } else { Err(String::from_utf8_lossy(&out.stdout).trim().to_string() + String::from_utf8_lossy(&out.stderr).trim()) }
}

fn delete_service(name: &str) -> Result<Option<String>, String> {
    let _ = Command::new(sys(r"System32\sc.exe")).args(["stop", name]).creation_flags(NO_WINDOW).output();
    std::thread::sleep(std::time::Duration::from_millis(800));
    run_ok(Command::new(sys(r"System32\sc.exe")).args(["delete", name]))
}

fn split_reg(target: &str) -> Result<(&str, &str), String> {
    let (root, rest) = target.split_once('\\').ok_or("clé invalide")?;
    // Garde-fou : jamais une clé de premier ou deuxième niveau (SOFTWARE, SOFTWARE\WOW6432Node…)
    let path = rest.split('|').next().unwrap_or(rest);
    let depth = path.split('\\').count();
    let min = if path.to_lowercase().starts_with(r"software\wow6432node\") { 3 } else { 2 };
    if !matches!(root, "HKLM" | "HKCU") || depth < min || REG_SKIP.iter().any(|s| path.to_lowercase().rsplit('\\').next() == Some(s)) {
        return Err("clé protégée".into());
    }
    Ok((root, rest))
}

fn reg_export(root: &str, key: &str, file: &Path) {
    let _ = Command::new(sys(r"System32\reg.exe")).args(["export", &format!("{root}\\{key}"), &file.to_string_lossy(), "/y"]).creation_flags(NO_WINDOW).output();
}

fn delete_key(target: &str, only_if_empty: bool, backup: &Path) -> Result<Option<String>, String> {
    let (root, key) = split_reg(target)?;
    let (parent, leaf) = key.rsplit_once('\\').ok_or("clé invalide")?;
    let pk = hkey(root).open_subkey_with_flags(parent, KEY_ALL_ACCESS | KEY_WOW64_64KEY).map_err(|e| e.to_string())?;
    if only_if_empty {
        if let Ok(k) = pk.open_subkey_with_flags(leaf, KEY_READ | KEY_WOW64_64KEY) {
            if k.enum_keys().count() > 0 || k.enum_values().count() > 0 {
                return Ok(Some("gardée (pas vide)".into()));
            }
        }
    }
    reg_export(root, key, backup);
    match pk.delete_subkey_all(leaf) {
        Ok(()) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn delete_value(target: &str, backup: &Path) -> Result<Option<String>, String> {
    let (root, rest) = split_reg(target)?;
    let (key, name) = rest.split_once('|').ok_or("valeur invalide")?;
    let k = hkey(root).open_subkey_with_flags(key, KEY_ALL_ACCESS | KEY_WOW64_64KEY).map_err(|e| e.to_string())?;
    if let Ok(v) = k.get_raw_value(name) {
        // Type et octets bruts : de quoi remettre la valeur à l'identique
        let hex: String = v.bytes.iter().map(|b| format!("{b:02x}")).collect();
        let _ = std::fs::write(backup, serde_json::to_string_pretty(&json!({
            "cle": format!("{root}\\{key}"), "nom": name, "type": v.vtype.clone() as u32, "octets": hex, "donnees": v.to_string() })).unwrap());
    }
    match k.delete_value(name) {
        Ok(()) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain([0]).collect()
}

fn recycle(p: &Path) -> bool {
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NO_UI, FO_DELETE, SHFILEOPSTRUCTW};
    let mut from = wide(p);
    from.push(0); // liste terminée par deux zéros
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NO_UI) as u16;
    unsafe { SHFileOperationW(&mut op) == 0 && op.fAnyOperationsAborted == 0 && !p.exists() }
}

// Dossier qui n'est pas un point d'analyse (jonction, lien symbolique, point de montage)
fn is_real_dir(p: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
}

// Ce qui est verrouillé est supprimé au prochain démarrage de Windows
fn delete_at_reboot(p: &Path) -> usize {
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
    let mut n = 0;
    let mut dirs = Vec::new();
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        // Jonction ou lien : on supprime le lien lui-même, jamais ce vers quoi il pointe
        if is_real_dir(&d) {
            dirs.push(d.clone());
            for e in list_dir(&d) { stack.push(e.path()); }
        } else {
            let w = wide(&d);
            if unsafe { MoveFileExW(w.as_ptr(), std::ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT) } != 0 { n += 1; }
        }
    }
    for d in dirs.iter().rev() {
        let w = wide(d);
        unsafe { MoveFileExW(w.as_ptr(), std::ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
    }
    n
}

// Résultat interne de delete_path : supprimé, mais récupérable depuis la corbeille
const RECYCLED: &str = "corbeille";

fn delete_path(p: &Path, to_bin: bool, only_if_empty: bool) -> Result<Option<String>, String> {
    if !p.exists() {
        return Ok(None);
    }
    if protected_path(&low(p)) {
        return Err("chemin protégé".into());
    }
    if only_if_empty {
        return match std::fs::remove_dir(p) {
            Ok(()) => Ok(None),
            Err(_) => Ok(Some("gardé (pas vide)".into())),
        };
    }
    if to_bin && recycle(p) {
        return Ok(Some(RECYCLED.into()));
    }
    let r = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
    match r {
        Ok(()) => Ok(None),
        Err(_) if !p.exists() => Ok(None),
        // La suppression au redémarrage demande des droits administrateur
        Err(_) if !is_admin() => Err("en cours d'utilisation : fermez le programme, puis réessayez".into()),
        Err(_) => {
            delete_at_reboot(p);
            Ok(Some("en cours d'utilisation : supprimé au prochain redémarrage".into()))
        }
    }
}

// ---------- Fermeture du programme avant sa désinstallation ----------

unsafe extern "system" fn close_window(w: windows_sys::Win32::Foundation::HWND, l: isize) -> i32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE};
    let pids = &*(l as *const Vec<u32>);
    let mut pid = 0;
    GetWindowThreadProcessId(w, &mut pid);
    if pids.contains(&pid) && IsWindowVisible(w) != 0 {
        PostMessageW(w, WM_CLOSE, 0, 0);
    }
    1
}

// Ferme ce qui tourne depuis ce dossier, et seulement ça : comme le bouton ✕, puis de force après 3 s
fn close_under(dir: &str) -> Vec<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    use windows_sys::Win32::UI::WindowsAndMessaging::EnumWindows;
    let d = format!("{}\\", dir.to_lowercase().trim_end_matches('\\'));
    let me = std::process::id();
    let running = || -> Vec<(u32, String)> {
        crate::procs::list().into_iter()
            .filter(|p| p.pid != me && !crate::vendors::system_process(&p.name) && !crate::vendors::protected(&p.name))
            .filter(|p| p.path.as_ref().is_some_and(|x| x.to_lowercase().starts_with(&d)))
            .map(|p| (p.pid, p.name.trim_end_matches(".exe").to_string())).collect()
    };
    let found = running();
    if found.is_empty() {
        return Vec::new();
    }
    let pids: Vec<u32> = found.iter().map(|p| p.0).collect();
    unsafe { EnumWindows(Some(close_window), &pids as *const Vec<u32> as isize) };
    for _ in 0..12 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if running().is_empty() {
            break;
        }
    }
    for (pid, _) in running() {
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !h.is_null() {
                TerminateProcess(h, 1);
                CloseHandle(h);
            }
        }
    }
    let mut names: Vec<String> = found.into_iter().map(|p| p.1).collect();
    names.sort();
    names.dedup();
    names
}

// ---------- Icônes ----------

// Logo d'une appli du Store : « Assets\StoreLogo.png » existe en plusieurs tailles (StoreLogo.scale-200.png)
fn store_logo(loc: &str, logo: &str) -> String {
    let rel = Path::new(logo);
    let Some(stem) = rel.file_stem().map(|s| s.to_string_lossy().to_lowercase()) else { return String::new() };
    let dir = Path::new(loc).join(rel.parent().unwrap_or(Path::new("")));
    list_dir(&dir).into_iter().filter_map(|e| {
        let n = e.file_name().to_string_lossy().to_lowercase();
        let size = e.metadata().ok()?.len();
        (n.starts_with(&stem) && n.ends_with(".png") && !n.contains("contrast") && size < 60_000).then(|| (size, e.path()))
    }).max_by_key(|x| x.0).map(|x| x.1.to_string_lossy().to_string()).unwrap_or_default()
}

fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

const ICON: i32 = 48;

// Icône d'un .exe ou d'un .ico, en pixels RVBA
fn icon_rgba(file: &str, index: i32) -> Option<Vec<u8>> {
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, PrivateExtractIconsW, ICONINFO};
    if file.len() >= 260 || !Path::new(file).is_file() {
        return None;
    }
    // Tampon de 260 caractères, taille attendue par Windows
    let mut name = [0u16; 260];
    for (d, s) in name.iter_mut().zip(file.encode_utf16().take(259)) {
        *d = s;
    }
    let len = (ICON * ICON * 4) as usize;
    unsafe {
        let mut icon = std::ptr::null_mut();
        let n = PrivateExtractIconsW(name.as_ptr(), index, ICON, ICON, &mut icon, std::ptr::null_mut(), 1, 0);
        if n == 0 || n == u32::MAX || icon.is_null() {
            return None;
        }
        let mut info: ICONINFO = std::mem::zeroed();
        let ok = GetIconInfo(icon, &mut info) != 0;
        DestroyIcon(icon);
        if !ok {
            return None;
        }
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let read = |bmp| -> Option<Vec<u8>> {
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: ICON, biHeight: -ICON, biPlanes: 1, biBitCount: 32,
                biCompression: BI_RGB, ..std::mem::zeroed()
            };
            let mut px = vec![0u8; len];
            (GetDIBits(dc, bmp, 0, ICON as u32, px.as_mut_ptr().cast(), &mut bi, DIB_RGB_COLORS) == ICON).then_some(px)
        };
        let color = if info.hbmColor.is_null() { None } else { read(info.hbmColor) };
        let mask = if info.hbmMask.is_null() { None } else { read(info.hbmMask) };
        for b in [info.hbmColor, info.hbmMask] {
            if !b.is_null() { DeleteObject(b); }
        }
        DeleteDC(dc);
        let mut px = color?;
        // Vieilles icônes sans transparence propre : c'est le masque qui dit ce qui est transparent
        let flat = px.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
        for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            p.swap(0, 2);
            if flat {
                p[3] = if mask.as_ref().is_some_and(|m| m[i * 4] != 0) { 0 } else { 255 };
            }
        }
        Some(px)
    }
}

fn icon_of(p: &Program) -> Option<Value> {
    if p.store {
        let data = std::fs::read(&p.icon).ok()?;
        return Some(json!({ "id": p.id, "png": base64(&data) }));
    }
    // « C:\X\app.exe,-101 » ; sinon le désinstalleur, s'il est dans le dossier du programme
    let raw = p.icon.trim().trim_matches('"').replace('"', "");
    let (file, index) = match raw.rsplit_once(',') {
        Some((f, i)) if i.trim().parse::<i32>().is_ok() => (f.trim().to_string(), i.trim().parse().unwrap_or(0)),
        _ => (raw, 0),
    };
    let px = icon_rgba(&file, index).or_else(|| {
        let e = exe_of(&p.uninstall).filter(|_| !p.msi)?;
        low(&e).starts_with(&p.location.to_lowercase()).then(|| icon_rgba(&e.to_string_lossy(), 0)).flatten()
    })?;
    Some(json!({ "id": p.id, "size": ICON, "rgba": base64(&px) }))
}

// ---------- Commandes ----------
// Tout passe par des identifiants issus de la dernière liste ou du dernier scan : rien d'arbitraire depuis l'interface

use tauri::{AppHandle, Manager};

async fn work<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn prog_list(app: AppHandle) -> Result<Value, String> {
    work(move || json!({ "full": full(), "programs": app.state::<Uninstaller>().list() })).await
}

// Version du Microsoft Store : la page est masquée, et rien n'est lancé ni supprimé
#[tauri::command]
pub fn prog_store() -> bool {
    crate::update::from_store()
}

fn not_store() -> Result<(), String> {
    if crate::update::from_store() { Err("indisponible dans la version du Microsoft Store".into()) } else { Ok(()) }
}

#[tauri::command]
pub async fn prog_icons(app: AppHandle, ids: Vec<String>) -> Result<Vec<Value>, String> {
    work(move || {
        let st = app.state::<Uninstaller>();
        ids.iter().take(24).filter_map(|id| st.get(id).ok()).filter_map(|p| icon_of(&p)).collect()
    }).await
}

#[tauri::command]
pub async fn prog_exists(app: AppHandle, id: String) -> Result<bool, String> {
    work(move || app.state::<Uninstaller>().exists(&id)).await?
}

#[tauri::command]
pub async fn prog_uninstall(app: AppHandle, id: String, silent: bool) -> Result<Value, String> {
    not_store()?;
    work(move || app.state::<Uninstaller>().run(&id, silent)).await?
}

#[tauri::command]
pub async fn prog_scan(app: AppHandle, ids: Vec<String>) -> Result<Value, String> {
    work(move || app.state::<Uninstaller>().scan(&ids)).await?
}

#[tauri::command]
pub async fn prog_orphans(app: AppHandle) -> Result<Value, String> {
    work(move || app.state::<Uninstaller>().orphans()).await
}

#[tauri::command]
pub async fn prog_history() -> Result<Value, String> {
    let root = backups()?;
    work(move || Value::from(history(&root))).await
}

#[tauri::command]
pub async fn prog_undo(id: String) -> Result<Value, String> {
    let root = backups()?;
    work(move || undo(&root, &id)).await?
}

#[tauri::command]
pub fn prog_reveal(app: AppHandle, item: usize) -> Result<(), String> {
    app.state::<Uninstaller>().reveal(item)
}

#[tauri::command]
pub async fn prog_clean(app: AppHandle, items: Vec<usize>, recycle: bool) -> Result<Value, String> {
    not_store()?;
    let dir = backups()?;
    work(move || app.state::<Uninstaller>().clean(&items, recycle, &dir)).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prog(name: &str, location: &str) -> Program {
        Program {
            id: name.into(), name: name.into(), publisher: String::new(), version: String::new(), location: location.into(), size: 0,
            date: String::new(), msi: false, store: false, orphan: false, silent: false, locked: false, root: "HKCU".into(),
            key: format!(r"Software\{UNINSTALL}\{{0}}"), uninstall: String::new(), quiet: String::new(), icon: String::new(),
            pkg: String::new(), family: String::new(),
        }
    }

    fn item(kind: &'static str, target: &str) -> Item {
        Item { id: 7, kind, path: target.into(), conf: 3, size: 0, why: String::new(), prog: String::new(), target: target.into(), only_if_empty: false }
    }

    // Une jonction vers un autre dossier ne doit jamais être parcourue (sinon son contenu partirait au redémarrage)
    #[test]
    fn jonction_pas_parcourue() {
        let base = std::env::temp_dir().join(format!("ph-test-{}", std::process::id()));
        let (cible, prog) = (base.join("cible"), base.join("prog"));
        std::fs::create_dir_all(&cible).unwrap();
        std::fs::create_dir_all(&prog).unwrap();
        let lien = prog.join("lien");
        let st = Command::new(sys(r"System32\cmd.exe")).arg("/c").arg("mklink").arg("/J").arg(&lien).arg(&cible).creation_flags(NO_WINDOW).output().unwrap();
        assert!(st.status.success(), "mklink /J");
        assert!(is_real_dir(&prog));
        assert!(!is_real_dir(&lien));
        assert!(lien.is_dir(), "is_dir suit la jonction : c'est le piège évité");
        let _ = std::fs::remove_dir(&lien);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn dossiers_de_windows_et_anti_triche_jamais_touches() {
        for v in ["ProgramFiles", "ProgramData", "APPDATA", "LOCALAPPDATA", "USERPROFILE", "WINDIR"] {
            assert!(protected_path(&env(v)), "{v}");
        }
        for d in ["documents", "desktop", "downloads", "pictures", "onedrive"] {
            assert!(protected_path(&format!(r"{}\{d}", env("USERPROFILE"))), "{d}");
        }
        assert!(protected_path(r"c:\"));
        assert!(protected_path(r"c:\program files\riot vanguard"));
        assert!(protected_path(&format!(r"{}\easyanticheat", env("ProgramFiles(x86)"))));
        assert!(!protected_path(&format!(r"{}\exemple", env("APPDATA"))));
        assert!(split_reg(r"HKLM\SOFTWARE").is_err() && split_reg(r"HKCU\Software\Microsoft").is_err());
        assert!(split_reg(r"HKCU\Software\Exemple").is_ok());
    }

    // Sans droits administrateur : seulement ce qui appartient à l'utilisateur, le reste est signalé
    #[test]
    fn sans_admin_seulement_l_utilisateur() {
        let mine = format!(r"{}\Exemple", env_raw("APPDATA"));
        let list = || vec![item("service", "Exemple"), item("folder", &format!(r"{}\Exemple", env_raw("ProgramFiles"))),
            item("folder", &mine), item("regkey", r"HKLM\SOFTWARE\Exemple"), item("regkey", r"HKCU\Software\Exemple")];
        let mut kept = Vec::new();
        let got = split_admin(list(), &mut kept, false);
        assert_eq!(got.iter().map(|i| (i.id, i.target.as_str())).collect::<Vec<_>>(), [(0, mine.as_str()), (1, r"HKCU\Software\Exemple")]);
        assert_eq!(kept.len(), 3);
        assert_eq!(split_admin(list(), &mut Vec::new(), true).len(), 5);
        assert!(only_hkcu("Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Software\\X]\r\n\"a\"=\"b\""));
        assert!(!only_hkcu("[HKEY_CURRENT_USER\\Software\\X]\r\n[HKEY_LOCAL_MACHINE\\SOFTWARE\\Y]"));
        assert!(!only_hkcu("vide"));
    }

    #[test]
    fn restes_reconnus_sans_attraper_les_voisins() {
        let m = Matcher::new(&prog("Lanceur Exemple Pro (x64) 3.2", ""), &[prog("Autre Logiciel", r"C:\Jeux\Autre")]);
        assert_eq!(m.score("Lanceur Exemple Pro"), 3);
        assert_eq!(m.score("Lanceur Exemple"), 1, "nom plus court : peut contenir les autres logiciels de la marque");
        assert_eq!(m.score("Autre Logiciel"), 0);
        assert!(m.path_ok(r"c:\jeux").is_err(), "contient un autre programme");
        assert!(m.path_ok(r"c:\jeux\autre\data").is_err());
    }

    #[test]
    fn icones() {
        assert_eq!((base64(b"M"), base64(b"Ma"), base64(b"Man")), ("TQ==".into(), "TWE=".into(), "TWFu".into()));
        let px = icon_rgba(&sys("explorer.exe").to_string_lossy(), 0).expect("icône de l'Explorateur");
        assert_eq!(px.len(), (ICON * ICON * 4) as usize);
        assert!(px.as_chunks::<4>().0.iter().any(|p| p[3] > 200) && px.as_chunks::<4>().0.iter().any(|p| p[3] == 0));
    }

    #[test]
    fn suppression_et_annulation_d_un_reglage() {
        let key = format!(r"Software\PeriphHubEssai{}", std::process::id());
        let (k, _) = hkey("HKCU").create_subkey(&key).unwrap();
        k.set_value("nom", &"valeur").unwrap();
        let root = std::env::temp_dir().join(format!("ph-undo-{}", std::process::id()));
        let u = Uninstaller::default();
        {
            let mut st = u.0.lock().unwrap();
            st.scan = vec![Item { id: 0, ..item("regkey", &format!(r"HKCU\{key}")) }];
        }
        let r = u.clean(&[0], true, &root).unwrap();
        assert_eq!((r["done"].as_u64(), r["failed"].as_u64()), (Some(1), Some(0)));
        assert!(open("HKCU", &key).is_none());
        let id = history(&root)[0]["id"].as_str().unwrap().to_string();
        let r = undo(&root, &id).unwrap();
        assert_eq!(r["restored"].as_u64(), Some(1), "{r}");
        assert_eq!(sval(&open("HKCU", &key).unwrap(), "nom"), "valeur");
        assert!(undo(&root, &id).is_err(), "une seule fois");
        hkey("HKCU").delete_subkey_all(&key).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    // Lecture seule de ce PC : `cargo test liste_de_ce_pc -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn liste_de_ce_pc() {
        let u = Uninstaller::default();
        let l = u.list();
        let icons = l.iter().filter(|p| icon_of(p).is_some()).count();
        println!("{} programmes, {icons} icônes, {} protégés, {} orphelins", l.len(), l.iter().filter(|p| p.locked).count(), l.iter().filter(|p| p.orphan).count());
        let o = u.orphans();
        println!("restes oubliés : {} proposés, {} signalés", o["items"].as_array().unwrap().len(), o["kept"].as_array().unwrap().len());
    }
}
