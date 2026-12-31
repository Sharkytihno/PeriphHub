// PeriphHub — un seul logiciel léger pour tous vos périphériques.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod airpods;
mod audio;
mod background;
mod camera;
mod devices;
mod feedback;
mod generic_hid;
mod galaxybuds;
mod gpu_fans;
mod headset;
mod hid;
mod input;
mod notify;
mod oldcopy;
mod opening;
mod openrgb;
mod openrgb_off;
mod openrgb_service;
mod pads;
mod phonelink;
mod pnp;
mod procs;
mod scan;
mod sensors;
mod sign;
mod slim;
mod startup;
mod system;
mod taskbar;
mod usage;
mod thx;
mod toast;
mod tune;
mod uninstall;
mod update;
mod vendors;
mod watchdog;

use serde_json::Value;
use tauri::State;
use thx::ThxWorker;

#[tauri::command]
async fn scan() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(scan::run)
        .await
        .map_err(|e| e.to_string())
}

// Allègement : plan, application, annulation, ouverture et fermeture à la demande
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn slim_plan(vendor: String) -> Result<Value, String> {
    blocking(move || slim::plan(&vendor)).await
}

#[tauri::command]
async fn slim_apply(vendor: String, ids: Vec<String>, close: bool) -> Result<Value, String> {
    blocking(move || slim::apply(&vendor, &ids, close)).await
}

#[tauri::command]
async fn slim_apply_all(vendors: Vec<String>) -> Result<Value, String> {
    blocking(move || slim::apply_all(&vendors)).await
}

#[tauri::command]
async fn slim_undo(vendor: String) -> Result<Value, String> {
    blocking(move || slim::undo(&vendor)).await
}

#[tauri::command]
async fn slim_open(vendor: String) -> Result<Value, String> {
    blocking(move || slim::open(&vendor)).await
}

#[tauri::command]
async fn slim_close(vendor: String) -> Result<Value, String> {
    blocking(move || slim::close(&vendor)).await
}

#[tauri::command]
fn slim_journal() -> Vec<slim::VendorLog> {
    slim::journal()
}

// Casques via HeadsetControl (module vérifié par empreinte, options en liste blanche)
#[tauri::command]
async fn headset_list(app: tauri::AppHandle) -> Result<Value, String> {
    blocking(move || headset::list(&app)).await
}

#[tauri::command]
async fn headset_set(app: tauri::AppHandle, vid: u16, pid: u16, setting: String, value: Value) -> Result<Value, String> {
    blocking(move || headset::set(&app, vid, pid, &setting, &value)).await
}

// Son (micros, cartes son, DAC, sorties) par les API audio de Windows
#[tauri::command]
async fn audio_list() -> Result<Value, String> {
    blocking(audio::list).await
}

#[tauri::command]
async fn audio_set(id: String, what: String, value: Value) -> Result<(), String> {
    blocking(move || audio::set(&id, &what, &value)).await
}

#[tauri::command]
async fn audio_formats(id: String) -> Result<Value, String> {
    blocking(move || audio::formats(&id)).await
}

// Webcams : réglages vidéo standard (UVC) annoncés par chaque caméra
#[tauri::command]
async fn camera_list() -> Result<Value, String> {
    blocking(camera::list).await
}

#[tauri::command]
async fn camera_set(path: String, control: String, value: i32, auto: bool) -> Result<(), String> {
    blocking(move || camera::set(&path, &control, value, auto)).await
}

// Manettes Xbox et compatibles XInput
#[tauri::command]
async fn pads_list() -> Result<Value, String> {
    blocking(|| Ok(pads::list())).await
}

#[tauri::command]
async fn pads_rumble(slot: u32, strength: u8) -> Result<(), String> {
    blocking(move || pads::rumble(slot, strength)).await
}

// Éclairage via OpenRGB (serveur SDK local, s'il est lancé)
#[tauri::command]
async fn openrgb_list() -> Result<Value, String> {
    blocking(openrgb::list).await
}

#[tauri::command]
async fn openrgb_info(app: tauri::AppHandle) -> Result<Value, String> {
    blocking(move || openrgb::info(&app)).await
}

#[tauri::command]
async fn openrgb_launch(app: tauri::AppHandle) -> Result<Value, String> {
    blocking(move || openrgb::launch(&app)).await
}

/// Active (« install ») ou retire (« uninstall ») l'éclairage de la mémoire et de la carte mère :
/// une validation Windows. false : l'utilisateur l'a refusée.
#[tauri::command]
async fn openrgb_admin(action: String) -> Result<bool, String> {
    blocking(move || {
        // L'OpenRGB lancé par PeriphHub occupe le port du serveur : arrêté, le service prend le relais
        openrgb::stop();
        let code = match openrgb_service::elevate(&action)? {
            None => return Ok(false),
            Some(c) => c,
        };
        match code {
            0 => Ok(true),
            1 => Err("OpenRGB livré avec PeriphHub est incomplet ou modifié : réinstallez PeriphHub".into()),
            2 => Err("copie d’OpenRGB dans Program Files impossible".into()),
            3 => Err("installation du pilote PawnIO impossible (antivirus ?)".into()),
            4 => Err("création du service OpenRGB impossible".into()),
            c => Err(format!("échec (code {c})")),
        }
    })
    .await
}

/// Températures et ventilateurs (service des capteurs démarré s'il le faut)
#[tauri::command]
async fn sensors_read() -> Result<Value, String> {
    blocking(sensors::read).await
}

#[tauri::command]
async fn sensors_info() -> Result<Value, String> {
    blocking(|| Ok(sensors::info())).await
}

/// Ventilateurs : une commande au service des capteurs (« fan », « test », « asus_mode », « reset »), revérifiée par lui
#[tauri::command]
async fn sensors_fan(cmd: Value) -> Result<Value, String> {
    blocking(move || sensors::command(&cmd)).await
}

/// Ventilateurs GPU AMD natifs via ADLX 1.5 (RDNA 2/3/4, dont RX 9070 XT)
#[tauri::command]
async fn gpu_fans_state(state: State<'_, gpu_fans::GpuFans>) -> Result<Value, String> {
    let gf = state.inner().clone();
    blocking(move || Ok(gf.state())).await
}

#[tauri::command]
async fn gpu_fans_set(state: State<'_, gpu_fans::GpuFans>, cfg: gpu_fans::GpuFanCfg) -> Result<Value, String> {
    let gf = state.inner().clone();
    blocking(move || gf.set(cfg)).await
}

#[tauri::command]
async fn gpu_fans_test(state: State<'_, gpu_fans::GpuFans>, pct: Option<i32>, sec: Option<u64>) -> Result<Value, String> {
    let gf = state.inner().clone();
    blocking(move || gf.test_pulse(pct.unwrap_or(75), sec.unwrap_or(4))).await
}

#[tauri::command]
async fn gpu_fans_reset(state: State<'_, gpu_fans::GpuFans>) -> Result<Value, String> {
    let gf = state.inner().clone();
    blocking(move || gf.reset()).await
}

/// Installe (« install ») ou retire (« uninstall ») le service des capteurs : une validation Windows.
/// false : l'utilisateur l'a refusée.
#[tauri::command]
async fn sensors_admin(action: String) -> Result<bool, String> {
    blocking(move || {
        if !matches!(action.as_str(), "install" | "uninstall") {
            return Err("action inconnue".into());
        }
        let code = match openrgb_service::elevate_with("--sensors-service", &action)? {
            None => return Ok(false),
            Some(c) => c,
        };
        match code {
            0 => Ok(true),
            1 => Err("module capteurs livré avec PeriphHub incomplet ou modifié : réinstallez PeriphHub".into()),
            2 => Err("copie du module capteurs dans Program Files impossible".into()),
            3 => Err("installation du pilote PawnIO impossible (antivirus ?)".into()),
            4 => Err("création du service des capteurs impossible".into()),
            c => Err(format!("échec (code {c})")),
        }
    })
    .await
}

// Optimisation / Diagnostic / Tuning matériel sécurisé (3 paliers + Watchdog v2.2)
#[tauri::command]
async fn tune_info() -> Result<Value, String> {
    blocking(|| Ok(tune::info())).await
}

#[tauri::command]
async fn tune_diag() -> Result<Value, String> {
    blocking(tune::run_diag).await
}

#[tauri::command]
async fn tune_service_admin(action: String) -> Result<bool, String> {
    blocking(move || {
        if !matches!(action.as_str(), "install" | "uninstall") {
            return Err("action inconnue".into());
        }
        let code = match tune::elevate_tune_service(&action)? {
            None => return Ok(false),
            Some(c) => c,
        };
        match code {
            0 => Ok(true),
            1 => Err("fichiers de PeriphHub incomplets ou modifiés : réinstallez PeriphHub".into()),
            2 => Err("copie dans Program Files impossible".into()),
            3 => Err("installation du pilote signé PawnIO impossible".into()),
            4 => Err("le service Windows n'a pas pu démarrer : redémarrez le PC et réessayez".into()),
            6 => Err("le service est retiré, mais une partie des réglages n'a pas pu être annulée : redémarrez le PC, puis cliquez sur « Tout annuler »".into()),
            7 => Err("le dossier Program Files\\PeriphHub-Tune n'a pas pu être supprimé complètement".into()),
            8 => Err("le service ne s'arrête pas : rien n'a été retiré, réessayez après un redémarrage".into()),
            c => Err(format!("l'opération a échoué (code {c})")),
        }
    })
    .await
}

#[tauri::command]
async fn tune_accept_disclaimer(tier: u8, admin_ack: bool) -> Result<Value, String> {
    blocking(move || tune::accept_disclaimer_action(tier, admin_ack)).await
}

#[tauri::command]
async fn tune_revoke_disclaimer() -> Result<Value, String> {
    blocking(|| {
        if tune_helper::win::is_admin() || openrgb_service::state(tune::SERVICE).is_some() {
            tune::privileged_command(&serde_json::json!({ "op": "revoke_disclaimer" }))
        } else {
            let st = tune_helper::ops::revoke_disclaimer_locked()?;
            Ok(serde_json::json!({ "ok": true, "state": st }))
        }
    })
    .await
}

#[tauri::command]
async fn tune_fix_action(
    guard: State<'_, tune::DisplayRevertGuard>,
    action: String,
    param: Option<String>,
    value: Option<u32>,
    persist: Option<bool>,
) -> Result<Value, String> {
    let persist_flag = persist.unwrap_or(false);
    if action == "fix_display_hz" && persist_flag {
        guard.disarm();
    }
    let res = blocking(move || match action.as_str() {
        "fix_mouse_accel_off" => Ok((
            serde_json::json!({ "ok": true, "message": tune_helper::ops::fix_mouse_accel_off()? }),
            None,
        )),
        "fix_freesync_on" => {
            let mon = param.ok_or("nom d'écran manquant")?;
            Ok((
                serde_json::json!({ "ok": true, "message": tune_helper::ops::fix_freesync_on(&mon)? }),
                None,
            ))
        }
        "fix_display_hz" => {
            let dev = param.ok_or("identifiant d'écran manquant")?;
            let hz = value.ok_or("fréquence cible manquante")?;
            let (msg, prev_hz) = tune_helper::ops::apply_display_hz(&dev, hz, persist_flag)?;
            let arm = (!persist_flag).then_some((dev, prev_hz));
            Ok((serde_json::json!({ "ok": true, "message": msg }), arm))
        }
        "fix_usb_epm_off" => Ok((
            tune::privileged_command(&serde_json::json!({ "op": "fix_usb_epm_off" }))?,
            None,
        )),
        other => Err(format!("action Palier 1 inconnue : {other}")),
    })
    .await?;
    if let Some((dev, prev_hz)) = res.1 {
        guard.arm(dev, prev_hz);
    }
    Ok(res.0)
}

#[tauri::command]
async fn tune_gpu_metrics(vendor: Option<String>) -> Result<Value, String> {
    blocking(move || {
        let v = match vendor.as_deref() {
            Some("amd") => Some(tune_helper::gpu::GpuVendor::Amd),
            Some("nvidia") => Some(tune_helper::gpu::GpuVendor::Nvidia),
            Some("intel") => Some(tune_helper::gpu::GpuVendor::Intel),
            _ => None,
        };
        let m = tune_helper::gpu::read_metrics_for(v)?;
        serde_json::to_value(m).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn tune_apply_gpu(target: tune_core::state::GpuProfileTarget, profile_name: String, persist: bool) -> Result<Value, String> {
    blocking(move || tune::apply_gpu_action(target, profile_name, persist)).await
}

#[tauri::command]
async fn tune_reset_gpu(vendor: Option<String>) -> Result<Value, String> {
    blocking(move || {
        let gpus = tune_helper::gpu::detect_all_gpus();
        let selected = match vendor.as_deref() {
            Some("amd") => gpus.into_iter().find(|g| g.vendor == tune_helper::gpu::GpuVendor::Amd),
            Some("nvidia") => gpus.into_iter().find(|g| g.vendor == tune_helper::gpu::GpuVendor::Nvidia),
            Some("intel") => gpus.into_iter().find(|g| g.vendor == tune_helper::gpu::GpuVendor::Intel),
            _ => gpus.into_iter().next(),
        }
        .ok_or("Aucun GPU compatible détecté")?;
        if !selected.tuning_supported {
            return Err(selected.beta_note.unwrap_or_else(|| {
                "Carte graphique pas encore confirmée : PeriphHub ne la modifie pas.".into()
            }));
        }
        let _gpu_lock = tune_helper::win::GpuSessionLock::acquire(10_000)?;
        let out = tune_helper::gpu::reset_factory_verified_for_pnp(selected.vendor, Some(&selected.pnp_id));
        if out.verified && selected.vendor == tune_helper::gpu::GpuVendor::Amd {
            let bp = tune_helper::win::user_backup_path();
            if let Some(mut bak) = tune_core::backup::OriginalBackup::load_strict(&bp)? {
                bak.clear_gpu_modified();
                bak.save_atomic(&bp)?;
            }
        }
        serde_json::to_value(out).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn tune_apply_cpu(target: tune_core::state::CpuProfileTarget, persist: bool) -> Result<Value, String> {
    blocking(move || tune::apply_cpu_action(target, persist)).await
}

#[tauri::command]
async fn tune_rearm(target: String) -> Result<Value, String> {
    blocking(move || tune::rearm_action(&target)).await
}

#[tauri::command]
async fn tune_rollback_all() -> Result<Value, String> {
    blocking(tune::rollback_all_action).await
}

#[tauri::command]
async fn tune_qualify_report() -> Result<Value, String> {
    blocking(|| Ok(tune::qualify_report_action())).await
}

#[tauri::command]
async fn tune_qualify_gpu_soft() -> Result<Value, String> {
    blocking(tune::qualify_gpu_soft_action).await
}

#[tauri::command]
async fn tune_qualify_cpu_soft() -> Result<Value, String> {
    blocking(tune::qualify_cpu_soft_action).await
}

#[tauri::command]
fn tune_bench_start(
    bm: State<'_, tune::BenchManager>,
    mode: String,
    seconds: u32,
    iters: Option<u32>,
    vram_mb: Option<u32>,
    ram_mb: Option<u32>,
    slot: Option<String>,
) -> Result<(), String> {
    bm.start(
        mode,
        seconds,
        iters.unwrap_or(4096),
        vram_mb.unwrap_or(1024),
        ram_mb.unwrap_or(0),
        slot.unwrap_or_else(|| "standalone".into()),
    )
}

#[tauri::command]
fn tune_bench_status(bm: State<'_, tune::BenchManager>) -> tune::BenchStatus {
    bm.status()
}

#[tauri::command]
fn tune_bench_stop(bm: State<'_, tune::BenchManager>) {
    bm.stop();
}

#[tauri::command]
async fn openrgb_color(index: u32, rgb: [u8; 3]) -> Result<(), String> {
    blocking(move || openrgb::set_color(index, rgb)).await
}

#[tauri::command]
async fn openrgb_resize(index: u32, zone: u32, size: u32) -> Result<(), String> {
    blocking(move || openrgb::resize_zone(index, zone, size)).await
}

#[tauri::command]
async fn openrgb_color_all(rgb: [u8; 3]) -> Result<serde_json::Value, String> {
    blocking(move || openrgb::set_color_all(rgb)).await
}

#[tauri::command]
async fn openrgb_mode(
    index: u32,
    mode: u32,
    speed: Option<u32>,
    direction: Option<u32>,
    colors: Option<Vec<[u8; 3]>>,
    save: bool,
) -> Result<(), String> {
    blocking(move || openrgb::set_mode(index, mode, speed, direction, colors, save)).await
}

// Réglages Windows de la souris et du clavier (toutes marques), batterie des appareils Bluetooth
#[tauri::command]
async fn input_get() -> Result<Value, String> {
    blocking(|| Ok(input::get())).await
}

#[tauri::command]
async fn input_set(what: String, value: Value) -> Result<(), String> {
    blocking(move || input::set(&what, &value)).await
}

// Notification Windows (batterie faible) : textes courts, jamais plus de 5 s
#[tauri::command]
async fn notify_show(title: String, body: String) -> Result<(), String> {
    let title: String = title.chars().take(64).collect();
    let body: String = body.chars().take(200).collect();
    blocking(move || {
        watchdog::timed(std::time::Duration::from_secs(5), move || toast::show(&title, &body))
            .unwrap_or_else(|| Err("Windows ne répond pas".into()))
    })
    .await
}

#[tauri::command]
async fn notify_state() -> Result<String, String> {
    blocking(|| {
        Ok(watchdog::timed(std::time::Duration::from_secs(5), || toast::state().to_string())
            .unwrap_or_else(|| "unknown".into()))
    })
    .await
}

#[tauri::command]
async fn bt_batteries() -> Result<Value, String> {
    blocking(|| {
        let mut list: Vec<Value> = pnp::bluetooth_batteries()
            .iter()
            .map(|b| serde_json::json!({ "name": b.name, "address": b.address, "level": b.level }))
            .collect();
        // AirPods / Beats : Windows ne lit pas leur batterie, elle vient de leurs annonces BLE
        for b in airpods::batteries() {
            let a = b.adv;
            // L'écouteur le plus bas est celui qui s'épuise en premier ; un écouteur rangé dans le boîtier charge
            let level = match (a.left, a.right) { (l, r) if l < 0 => r, (l, r) if r < 0 => l, (l, r) => l.min(r) };
            list.retain(|x| x["address"] != b.address.as_str() || b.address.is_empty());
            list.push(serde_json::json!({
                "name": b.name, "address": b.address, "level": level,
                "charging": (a.left < 0 || a.left_chg) && (a.right < 0 || a.right_chg),
                "buds": { "left": a.left, "right": a.right, "case": a.case,
                          "leftChg": a.left_chg, "rightChg": a.right_chg, "caseChg": a.case_chg },
            }));
        }
        // Galaxy Buds : trame d'état envoyée à l'ouverture de leur liaison RFCOMM
        for b in galaxybuds::batteries() {
            let s = b.status;
            let level = match (s.left, s.right) { (l, r) if l < 0 => r, (l, r) if r < 0 => l, (l, r) => l.min(r) };
            if level < 0 {
                continue;
            }
            list.retain(|x| x["address"] != b.address.as_str());
            list.push(serde_json::json!({
                "name": b.name, "address": b.address, "level": level,
                "buds": { "left": s.left, "right": s.right, "case": s.case },
            }));
        }
        // Téléphone relié par Phone Link
        if let Some(p) = phonelink::phone() {
            list.push(serde_json::json!({
                "name": p.name, "address": "phonelink", "level": p.level, "kind": "téléphone", "stale": p.stale, "via": "Phone Link",
            }));
        }
        Ok(Value::Array(list))
    })
    .await
}

/// Batterie HID standard des appareils qu'aucun pilote ne prend (`skip` : « vid:pid » déjà pris)
#[tauri::command]
async fn hid_batteries(skip: Vec<String>) -> Result<Value, String> {
    blocking(move || {
        Ok(Value::Array(
            generic_hid::batteries(&skip)
                .into_iter()
                .map(|f| serde_json::json!({ "vid": f.vid, "pid": f.pid, "name": f.name, "level": f.level, "usagePage": f.usage_page, "usage": f.usage }))
                .collect(),
        ))
    })
    .await
}

// Effets THX des casques Razer (DLL Razer signée, facultative)
#[tauri::command]
async fn thx_state(w: State<'_, ThxWorker>) -> Result<Value, String> {
    w.run(|t| {
        t.state().or_else(|_| {
            t.reset();
            t.state()
        })
    })?
}

#[tauri::command]
async fn thx_set(w: State<'_, ThxWorker>, func: String, value: Value) -> Result<bool, String> {
    w.run(move |t| t.set(&func, &value))?
}

// Catalogue des appareils pris en charge (noms commerciaux, statut)
#[tauri::command]
fn catalog() -> Value {
    serde_json::from_str(include_str!("../../data/devices.json")).unwrap_or_default()
}

// Messages de la console de l'interface recopiés dans la sortie du processus (diagnostic)
#[tauri::command]
fn ui_log(level: String, text: String) {
    eprintln!("[ui:{level}] {text}");
}

// Ouvre le formulaire de ticket GitHub prérempli (adresse fixe, voir feedback.rs)
#[tauri::command]
fn report_device(model: String, version: String, report: String) -> Result<(), String> {
    feedback::open_issue(&model, &version, &report)
}

/// « #rrggbb » → COLORREF de Windows (0x00bbggrr)
fn colorref(hex: &str) -> Option<u32> {
    let hex = hex.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
    Some(u32::from_str_radix(hex, 16).ok()?.swap_bytes() >> 8)
}

// Barre de titre assortie au thème choisi dans l'interface (None : comme Windows). `caption` : couleur du
// haut de la fenêtre, pour que la barre se fonde dans le fond (Windows 11 ; ignoré avant)
#[tauri::command]
fn ui_theme(window: tauri::WebviewWindow, theme: Option<String>, caption: Option<String>) {
    let t = match theme.as_deref() {
        Some("light") => Some(tauri::Theme::Light),
        Some("dark") => Some(tauri::Theme::Dark),
        _ => None,
    };
    let _ = window.set_theme(t);
    if let (Some(color), Ok(hwnd)) = (caption.as_deref().and_then(colorref), window.hwnd()) {
        use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR};
        for attr in [DWMWA_CAPTION_COLOR, DWMWA_BORDER_COLOR] {
            // SAFETY : fenêtre valide pendant l'appel, valeur u32 lue sur place avec sa taille exacte
            unsafe { DwmSetWindowAttribute(hwnd.0 as _, attr as u32, (&color as *const u32).cast(), 4) };
        }
    }
}

fn main() {
    // Instance administrateur lancée par l'allègement (fenêtre de validation Windows)
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == "--elevated" {
        std::process::exit(slim::elevated_main(&args[2]));
    }
    // Instance administrateur : service OpenRGB pour la mémoire et la carte mère (openrgb_service.rs)
    if args.len() == 3 && args[1] == "--openrgb-service" {
        std::process::exit(openrgb_service::elevated_main(&args[2]));
    }
    // Instance administrateur : service des capteurs (températures, sensors.rs)
    if args.len() == 3 && args[1] == "--sensors-service" {
        std::process::exit(sensors::elevated_main(&args[2]));
    }
    // Instance administrateur : service d'optimisation et Watchdog v2.2 (tune.rs)
    if (args.len() == 3 || args.len() == 4) && args[1] == "--tune-service" {
        std::process::exit(tune::elevated_main(&args[2], args.get(3).map(|s| s.as_str())));
    }
    // `--scan` : affiche l'analyse en JSON dans la console (tests, rapports de bug)
    if std::env::args().any(|a| a == "--scan") {
        // l'exe de version finale n'a pas de console : on se rattache à celle qui l'a lancé
        unsafe { windows_sys::Win32::System::Console::AttachConsole(u32::MAX) };
        println!(
            "{}",
            serde_json::to_string_pretty(&scan::run()).unwrap_or_default()
        );
        return;
    }
    // `--gpu-fans-test` : lecture seule des ventilateurs GPU AMD via ADLX (JSON)
    if args.iter().any(|a| a == "--gpu-fans-test") {
        unsafe { windows_sys::Win32::System::Console::AttachConsole(u32::MAX) };
        let r = gpu_fans::read_cli();
        let pretty = serde_json::to_string_pretty(&r).unwrap_or_default();
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::write(exe.with_file_name("gpu-fans-test.json"), &pretty);
        }
        println!("{pretty}");
        return;
    }
    // Erreurs internes notées dans %LOCALAPPDATA%\PeriphHub\erreurs.log (jointes au diagnostic)
    system::install_crash_log();
    opening::wait_if_retry();
    std::thread::spawn(update::cleanup_old);
    std::thread::spawn(background::refresh_shell_icon);
    let hidden = background::launched_hidden();
    tauri::Builder::default()
        // En premier : une 2e instance (raccourci, clé Run) ne fait que ramener la fenêtre existante
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| background::show(app)))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(hid::Hid::default())
        .manage(ThxWorker::new())
        .manage(gpu_fans::GpuFans::default())
        .manage(uninstall::Uninstaller::default())
        .manage(tune::BenchManager::default())
        .manage(tune::DisplayRevertGuard::default())
        .setup(move |app| {
            use tauri::Manager;
            let h = app.handle();
            opening::main_window(h, hidden);
            // Ancien exemplaire installé dans le compte (avant la 2.3.0) : retiré par celui-ci
            std::thread::spawn(oldcopy::retire);
            if let Err(e) = background::tray(h) {
                eprintln!("[PeriphHub] zone de notification indisponible : {e}");
            }
            for e in notify::start(h) {
                eprintln!("[PeriphHub] {e}");
            }
            {
                let gf = h.state::<gpu_fans::GpuFans>().inner().clone();
                let cfg_dir = h.path().app_config_dir().ok();
                std::thread::spawn(move || {
                    gf.init(cfg_dir.as_deref());
                    gf.start_supervisor();
                });
            }
            background::refresh_run_path();
            // La fenêtre est créée cachée (tauri.conf.json) : affichée sauf au démarrage de Windows
            if let Some(w) = background::main_window(h) {
                background::set_shown(&w, !hidden);
            }
            Ok(())
        })
        .on_window_event(|w, e| {
            // Fermer = cacher (si l'icône de notification existe pour la rouvrir) : les réglages restent appliqués
            if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                if background::on_close(w) {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            scan,
            hid::hid_devices,
            hid::hid_probe,
            hid::hid_open,
            hid::hid_close,
            hid::hid_send,
            hid::hid_send_feature,
            hid::hid_get_feature,
            hid::hid_get_input,
            hid::hid_send_output,
            headset_list,
            headset_set,
            openrgb_list,
            openrgb_info,
            openrgb_launch,
            openrgb_admin,
            audio_list,
            audio_set,
            audio_formats,
            camera_list,
            camera_set,
            pads_list,
            pads_rumble,
            openrgb_color,
            sensors_read,
            sensors_info,
            sensors_fan,
            sensors_admin,
            gpu_fans_state,
            gpu_fans_set,
            gpu_fans_test,
            gpu_fans_reset,
            tune_info,
            tune_diag,
            tune_service_admin,
            tune_accept_disclaimer,
            tune_revoke_disclaimer,
            tune_fix_action,
            tune_gpu_metrics,
            tune_apply_gpu,
            tune_reset_gpu,
            tune_apply_cpu,
            tune_rearm,
            tune_rollback_all,
            tune_qualify_report,
            tune_qualify_gpu_soft,
            tune_qualify_cpu_soft,
            tune_bench_start,
            tune_bench_status,
            tune_bench_stop,
            openrgb_color_all,
            openrgb_resize,
            openrgb_mode,
            input_get,
            input_set,
            bt_batteries,
            hid_batteries,
            notify_show,
            notify_state,
            thx_state,
            thx_set,
            ui_theme,
            catalog,
            slim_plan,
            slim_apply,
            slim_apply_all,
            slim_undo,
            slim_open,
            slim_close,
            slim_journal,
            ui_log,
            report_device,
            uninstall::prog_store,
            uninstall::prog_list,
            uninstall::prog_icons,
            uninstall::prog_exists,
            uninstall::prog_uninstall,
            uninstall::prog_scan,
            uninstall::prog_orphans,
            uninstall::prog_history,
            uninstall::prog_undo,
            uninstall::prog_reveal,
            uninstall::prog_clean,
            system::sys_info,
            system::uac_info,
            background::bg_set,
            background::bg_hide,
            background::bg_quit,
            background::bg_state,
            background::autostart_set,
            taskbar::taskbar_set,
            taskbar::taskbar_state,
            update::update_check,
            update::update_install
        ])
        .build(tauri::generate_context!())
        .expect("PeriphHub n'a pas pu démarrer")
        .run(|app, e| {
            // OpenRGB lancé par PeriphHub : arrêté avec lui (le job Windows le ferait aussi, plus tard)
            if let tauri::RunEvent::Exit = e {
                use tauri::Manager;
                if let Some(gf) = app.try_state::<gpu_fans::GpuFans>() {
                    gf.on_exit();
                }
                openrgb::stop();
            }
        });
}

#[cfg(test)]
mod theme_tests {
    #[test]
    fn couleur_de_la_barre_de_titre() {
        assert_eq!(super::colorref("#1b1538"), Some(0x0038151b));
        for bad in ["", "1b1538", "#fff", "rgba(0, 0, 0, 1)", "#zzzzzz"] {
            assert_eq!(super::colorref(bad), None, "{bad}");
        }
    }
}
