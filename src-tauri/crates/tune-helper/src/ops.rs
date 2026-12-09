//! Opérations orchestrées (Palier 1, Palier 2, Palier 3, Watchdog v2.2, Réarmement, Rollback 1 clic).
//!
//! Correctifs v2.3 (relectures croisées GPT & Claude) :
//! - N1 : séparation stricte état machine (`ProgramData`, `load_machine_state_strict`) vs état utilisateur —
//!   en contexte admin/SYSTEM, `%LOCALAPPDATA%` n'est JAMAIS lu ni promu.
//! - I8 / Révocation : `StateLock` tenu sur toute la séquence ultime (contrôle consentement + génération + écriture CPU) ;
//!   relecture `state.json` à chaque tentative logon GPU ; échec de verrou au rollback = arrêt fail-closed.
//! - N4 : impossible d'effacer un blocage Watchdog GPU (`desactive_gpu`) sans réarmement explicite UAC (`rearm gpu`).
//! - N5 : origine CO refusée si conflit externe actif ; restauration CO uniquement si `cpu_identity` ET `boot_id` concordent ;
//!   effacement des marqueurs de prise en charge après restauration vérifiée.
//! - I1 / I10 : remise usine AMD ciblée sur le `pnp_id` exact enregistré dans la sauvegarde.
//! - I2 / I9 : propagation des erreurs de suppression de tâche ; `state.json` conservé si le rollback échoue à la désinstallation.

use crate::{cpu, gpu, win};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tune_core::backup::{DisplayOrigin, MouseAccelOrigin, OriginalBackup};
use tune_core::diag::{analyze_diagnostics, DiagInput, DiagReport, ThermalSnapshot};
use tune_core::guides::{intel_cpu_bios_guide, ram_xmp_expo_guide, BiosGuide};
use tune_core::profiles::{build_gpu_presets, GpuPresetDescriptor};
use tune_core::state::{CpuProfileTarget, GpuProfileTarget, TuneState};
use tune_core::time::format_utc;
use tune_core::watchdog::{
    apply_rearm, evaluate_boot, evaluate_logon_gpu, is_valid_boot_id, EventLogSource,
    LogonGpuDecision, RearmTarget,
};

#[derive(Debug, Clone, Serialize)]
pub struct FullDiagnosticBundle {
    pub report: DiagReport,
    pub input: DiagInput,
    pub gpus: Vec<gpu::GpuSnapshot>,
    pub cpu: cpu::CpuSnapshot,
    pub gpu_presets: Vec<GpuPresetDescriptor>,
    pub ram_guide: BiosGuide,
    pub intel_guide: Option<BiosGuide>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollbackStep {
    pub element: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollbackReport {
    pub ok: bool,
    pub steps: Vec<RollbackStep>,
}

/// Charge l'état MACHINE strict (`C:\ProgramData\PeriphHub\Tune\state.json`) après vérification ACL/reparse point.
/// Correctif N1 : ne lit JAMAIS `%LOCALAPPDATA%` en contexte privilégié (admin/SYSTEM) !
pub fn load_machine_state_strict() -> Result<Option<TuneState>, String> {
    let dir = win::program_data_dir();
    if dir.exists() {
        win::acl::verify_safe_privileged_dir(&dir)?;
    }
    let pd = win::state_path();
    if !pd.exists() {
        return Ok(None);
    }
    TuneState::load(&pd).map(Some)
}

/// Charge l'état effectif pour affichage/lecture UI :
/// - En contexte admin/SYSTEM : UNIQUEMENT `ProgramData` (jamais `%LOCALAPPDATA%`, N1).
/// - En contexte utilisateur standard : `ProgramData` si présent (lecture seule), sinon `user_state_path()`.
pub fn load_effective_state() -> TuneState {
    if win::is_admin() {
        return load_machine_state_strict().ok().flatten().unwrap_or_default();
    }
    let pd = win::state_path();
    if pd.exists() {
        if let Ok(s) = TuneState::load(&pd) {
            return s;
        }
    }
    let ud = win::user_state_path();
    if ud.exists() {
        if let Ok(s) = TuneState::load(&ud) {
            return s;
        }
    }
    TuneState::default()
}

pub fn save_effective_state(state: &mut TuneState) -> Result<(), String> {
    if win::is_admin() {
        let dir = win::program_data_dir();
        win::acl::harden_directory_acl(&dir)?;
        win::acl::verify_safe_privileged_dir(&dir)?;
        state.save_atomic(&win::state_path())
    } else {
        state.save_atomic(&win::user_state_path())
    }
}

/// Enregistre le SID propriétaire lors de l'installation du service (C1 / N1).
/// Part STRICTEMENT de l'état machine existant ou `TuneState::default()` — n'importe JAMAIS `%LOCALAPPDATA%`.
pub fn init_owner_sid(sid: &str) -> Result<TuneState, String> {
    if !win::is_admin() {
        return Err("Droits administrateur requis pour initialiser le propriétaire.".into());
    }
    if !sid.starts_with("S-1-5-21-") {
        return Err(format!("SID propriétaire invalide : {sid}"));
    }
    let _lock = win::StateLock::acquire(5000)?;
    let dir = win::program_data_dir();
    win::acl::harden_directory_acl(&dir)?;
    win::acl::verify_safe_privileged_dir(&dir)?;
    let mut state = load_machine_state_strict()?.unwrap_or_default();
    state.owner_sid = sid.to_string();
    state.save_atomic(&win::state_path())?;
    Ok(state)
}

/// Accepte l'avertissement légal Palier 2 ou Palier 3 sous verrou et lie le consentement au SID du jeton Windows.
pub fn accept_disclaimer_locked(tier: u8, admin_ack: bool, caller_sid: &str) -> Result<TuneState, String> {
    let _lock = win::StateLock::acquire(5000)?;
    let mut st = if win::is_admin() {
        load_machine_state_strict()?.unwrap_or_default()
    } else {
        load_effective_state()
    };
    let now_iso = format_utc(win::now_unix_utc());
    let sid = if caller_sid.starts_with("S-1-5-21-") {
        caller_sid.to_string()
    } else if !st.owner_sid.is_empty() {
        st.owner_sid.clone()
    } else {
        win::current_user_sid().unwrap_or_default()
    };
    if st.owner_sid.is_empty() && sid.starts_with("S-1-5-21-") {
        st.owner_sid = sid.clone();
    }
    match tier {
        2 => st.disclaimer.accept_tier2(&now_iso, &sid),
        3 => st.disclaimer.accept_tier3(&now_iso, &sid)?,
        _ => return Err("palier disclaimer invalide (2 ou 3)".into()),
    }
    if admin_ack {
        st.disclaimer.admin_service_acknowledged = true;
    }
    save_effective_state(&mut st)?;
    Ok(st)
}

/// Révoque immédiatement le consentement légal, désarme toute persistance boot/logon et propage les erreurs tâches (I9).
pub fn revoke_disclaimer_locked() -> Result<TuneState, String> {
    let _lock = win::StateLock::acquire(5000)?;
    let mut st = if win::is_admin() {
        load_machine_state_strict()?.unwrap_or_default()
    } else {
        load_effective_state()
    };
    st.disclaimer.revoke_all();
    st.generation_cpu = st.generation_cpu.saturating_add(1);
    st.cpu_enabled = false;
    st.gpu_enabled = false;
    st.boot_autorise_gpu = false;
    st.desactive_cpu = true;
    st.desactive_gpu = true;
    st.motif_cpu = "consentement légal révoqué".into();
    st.motif_gpu = "consentement légal révoqué".into();
    st.alert_banner = None;
    save_effective_state(&mut st)?;
    if win::is_admin() {
        // Correctif GPT critique I5 + Claude mineur #1 :
        // Exécute la restauration CO CPU EN PREMIER et INDÉPENDAMMENT de la suppression des tâches,
        // afin qu'une erreur `schtasks` ne puisse JAMAIS laisser un CO actif après révocation !
        let mut errs: Vec<String> = Vec::new();
        let bp = win::machine_backup_path();
        match OriginalBackup::load_strict(&bp) {
            Ok(Some(mut bak)) => {
                if let Some(co_orig) = bak.cpu_co_bios.clone() {
                    let cur_boot = win::read_boot_id();
                    let cur_cpu = win::read_cpu_identity();
                    if is_valid_boot_id(&cur_boot)
                        && bak.cpu_co_written_boot_id == cur_boot
                        && (bak.cpu_identity.is_empty() || bak.cpu_identity == cur_cpu)
                    {
                        match cpu::amd_smu::physical_cores() {
                            Ok(cores) => {
                                let t = tune_core::bounds::AmdCoTarget { per_core: co_orig };
                                if let Err(e) = t.validate(cores) {
                                    errs.push(format!("origine CO invalide lors de la révocation ({e})"));
                                } else if let Err(e) = cpu::amd_smu::apply_co_offsets(&t) {
                                    errs.push(format!("restauration CO BIOS immédiate échouée : {e}"));
                                } else {
                                    bak.clear_cpu_co_origin();
                                    if let Err(e) = bak.save_atomic(&bp) {
                                        errs.push(format!("CO restauré mais sauvegarde backup-machine.json échouée : {e}"));
                                    }
                                }
                            }
                            Err(e) => errs.push(format!("détection cœurs CPU pour restauration CO : {e}")),
                        }
                    }
                }
                if let Some(pl_orig) = bak.intel_pl.clone() {
                    let cur_boot = win::read_boot_id();
                    let cur_cpu = win::read_cpu_identity();
                    if is_valid_boot_id(&cur_boot)
                        && bak.intel_pl_written_boot_id == cur_boot
                        && (bak.cpu_identity.is_empty() || bak.cpu_identity == cur_cpu)
                    {
                        if let Err(e) = cpu::intel_msr::restore_power_limits_raw(pl_orig.raw_msr_610) {
                            errs.push(format!("restauration Intel PL1/PL2 immédiate échouée : {e}"));
                        } else {
                            bak.clear_intel_pl_origin();
                            if let Err(e) = bak.save_atomic(&bp) {
                                errs.push(format!("Intel PL restauré mais sauvegarde backup-machine.json échouée : {e}"));
                            }
                        }
                    }
                }
            }
            Ok(None) => {}
            Err(e) => errs.push(format!("backup-machine.json illisible lors de la révocation : {e}")),
        }
        if let Err(e) = win::tasks::stop_and_remove_tune_tasks() {
            errs.push(format!("suppression tâche logon échouée : {e}"));
        }
        if !errs.is_empty() {
            return Err(format!(
                "consentement révoqué dans state.json mais nettoyage incomplet : {}",
                errs.join(" ; ")
            ));
        }
    }
    Ok(st)
}

/// Audit complet Palier 1 (< 10 s, 100 % lecture seule, zéro risque garantie).
pub fn run_tier1_diagnostic(extra_thermal: Option<ThermalSnapshot>) -> FullDiagnosticBundle {
    let board_name = win::read_board_name();
    let bios_version = win::read_bios_version();
    let cpu_name = win::read_cpu_name();
    let ram_modules = win::smbios::read_ram_modules().unwrap_or_default();
    let mut displays = win::display::list_displays();

    if let Ok(fs_list) = gpu::adlx::list_freesync_displays() {
        for d in &mut displays {
            let low = d.monitor_name.to_ascii_lowercase();
            if let Some((_, sup, en)) = fs_list.iter().find(|(n, _, _)| {
                let nl = n.to_ascii_lowercase();
                !nl.is_empty() && (low.contains(&nl) || nl.contains(&low))
            }) {
                d.freesync_supported = Some(*sup);
                d.freesync_enabled = Some(*en);
            }
        }
        if displays.iter().all(|d| d.freesync_supported.is_none()) {
            for (idx, (_, sup, en)) in fs_list.iter().enumerate() {
                if let Some(d) = displays.get_mut(idx) {
                    d.freesync_supported = Some(*sup);
                    d.freesync_enabled = Some(*en);
                }
            }
        }
    }

    let networks = win::usb_net::audit_network_adapters();
    let usb_epm_list = win::usb_net::scan_usb_hid_epm();
    let usb_hid_epm_enabled_count = usb_epm_list.iter().filter(|e| e.original_value != 0).count() as u32;
    let mouse_accel_enabled = win::usb_net::read_mouse_accel().map(|m| m.speed != 0);
    let stability = win::eventlog::audit_stability_90d();
    let hvci_enabled = win::usb_net::read_hvci_enabled();
    let pawnio_version = win::usb_net::read_pawnio_version().unwrap_or_default();
    let pawnio_installed = !pawnio_version.is_empty();
    let anticheats_detected = win::usb_net::detect_anticheats_readonly();
    let external_tuning_conflicts = win::usb_net::detect_external_tuning_conflicts();

    let gpus = gpu::detect_all_gpus();
    let cpu_snap = cpu::detect_cpu_snapshot();

    let mut thermal = extra_thermal.unwrap_or_default();
    let primary_vendor = gpus.first().map(|g| g.vendor);
    if let Ok(m) = gpu::read_metrics_for(primary_vendor) {
        if thermal.gpu_name.is_empty() {
            thermal.gpu_name = m.name;
        }
        thermal.gpu_edge_c = thermal.gpu_edge_c.or(m.temp_edge_c);
        thermal.gpu_hotspot_c = thermal.gpu_hotspot_c.or(m.temp_hotspot_c);
        thermal.gpu_vram_c = thermal.gpu_vram_c.or(m.temp_vram_c);
        thermal.gpu_load_pct = thermal.gpu_load_pct.or(m.usage_pct);
    }
    let has_thermal = thermal.gpu_edge_c.is_some()
        || thermal.gpu_hotspot_c.is_some()
        || thermal.cpu_temp_c.is_some()
        || thermal.hottest_ssd_c.is_some();

    let amd_ranges = gpus.iter().find_map(|g| g.amd_ranges.as_ref());
    let nv_ranges = gpus.iter().find_map(|g| g.nvidia_ranges.as_ref());
    let gpu_presets = build_gpu_presets(amd_ranges, nv_ranges);

    let is_amd_cpu = cpu_snap.vendor == cpu::CpuVendor::Amd;
    let ram_guide = ram_xmp_expo_guide(&board_name, is_amd_cpu);
    let intel_guide = if cpu_snap.vendor == cpu::CpuVendor::Intel {
        Some(intel_cpu_bios_guide(
            &board_name,
            cpu_snap.intel_uvp_locked.unwrap_or(true),
        ))
    } else {
        None
    };

    let input = DiagInput {
        board_name,
        bios_version,
        cpu_name,
        ram_modules,
        displays,
        networks,
        usb_hid_epm_enabled_count,
        usb_selective_suspend_ac: None,
        mouse_accel_enabled,
        thermal: has_thermal.then_some(thermal),
        stability,
        hvci_enabled,
        pawnio_installed,
        pawnio_version,
        anticheats_detected,
        external_tuning_conflicts,
    };

    let report = analyze_diagnostics(&input);
    FullDiagnosticBundle {
        report,
        input,
        gpus,
        cpu: cpu_snap,
        gpu_presets,
        ram_guide,
        intel_guide,
    }
}

pub fn fix_mouse_accel_off() -> Result<String, String> {
    let now_iso = format_utc(win::now_unix_utc());
    let bp = win::user_backup_path();
    let mut bak = OriginalBackup::load_or_init_strict(&bp, &now_iso)?;
    if let Some(cur) = win::usb_net::read_mouse_accel() {
        bak.record_mouse_accel_if_absent(cur);
        bak.save_atomic(&bp)?;
    }
    win::usb_net::set_mouse_accel(&MouseAccelOrigin {
        threshold1: 0,
        threshold2: 0,
        speed: 0,
    })?;
    Ok("Accélération souris Windows désactivée (sauvegarde enregistrée).".into())
}

pub fn fix_freesync_on(monitor_name: &str) -> Result<String, String> {
    let now_iso = format_utc(win::now_unix_utc());
    let bp = win::user_backup_path();
    let mut bak = OriginalBackup::load_or_init_strict(&bp, &now_iso)?;
    let displays = win::display::list_displays();
    let fs_list = gpu::adlx::list_freesync_displays().unwrap_or_default();
    let prev_fs = fs_list
        .iter()
        .find(|(n, _, _)| n.eq_ignore_ascii_case(monitor_name))
        .or_else(|| {
            fs_list
                .iter()
                .find(|(n, _, _)| n.to_ascii_lowercase().contains(&monitor_name.to_ascii_lowercase()))
        })
        .map(|(_, _, en)| *en);
    if let Some(d) = displays
        .iter()
        .find(|d| d.monitor_name.eq_ignore_ascii_case(monitor_name))
        .or_else(|| {
            displays
                .iter()
                .find(|d| d.monitor_name.to_ascii_lowercase().contains(&monitor_name.to_ascii_lowercase()))
        })
    {
        bak.record_display_if_absent(DisplayOrigin {
            device_name: d.device_name.clone(),
            monitor_name: d.monitor_name.clone(),
            width: d.current_width,
            height: d.current_height,
            refresh_hz: d.current_hz,
            freesync_enabled: prev_fs,
        });
        bak.save_atomic(&bp)?;
    }
    gpu::adlx::set_freesync(monitor_name, true)
}

pub fn apply_display_hz(device_name: &str, target_hz: u32, persist: bool) -> Result<(String, u32), String> {
    let now_iso = format_utc(win::now_unix_utc());
    let bp = win::user_backup_path();
    let mut bak = OriginalBackup::load_or_init_strict(&bp, &now_iso)?;
    let prev_hz = if let Some(d) = win::display::list_displays()
        .into_iter()
        .find(|x| x.device_name == device_name)
    {
        let hz = d.current_hz;
        bak.record_display_if_absent(DisplayOrigin {
            device_name: d.device_name,
            monitor_name: d.monitor_name,
            width: d.current_width,
            height: d.current_height,
            refresh_hz: hz,
            freesync_enabled: None,
        });
        bak.save_atomic(&bp)?;
        hz
    } else {
        60
    };
    let actual = win::display::set_display_refresh_hz(device_name, target_hz, persist)?;
    Ok((format!("Écran {device_name} passé à {actual} Hz"), prev_hz))
}

pub fn fix_usb_epm_off() -> Result<String, String> {
    if !win::is_admin() {
        return Err("Droits administrateur (ou service PeriphHubTuneSvc) requis pour le registre USB.".into());
    }
    let _lock = win::StateLock::acquire(5000)?;
    let now_iso = format_utc(win::now_unix_utc());
    let dir = win::program_data_dir();
    win::acl::harden_directory_acl(&dir)?;
    win::acl::verify_safe_privileged_dir(&dir)?;
    let bp = win::machine_backup_path();
    let mut bak = OriginalBackup::load_or_init_strict(&bp, &now_iso)?;
    let list = win::usb_net::scan_usb_hid_epm();
    let to_save: Vec<_> = list.into_iter().filter(|e| e.original_value != 0).collect();
    let to_change: Vec<(String, u32)> = to_save
        .iter()
        .map(|e| (e.reg_path.clone(), 0u32))
        .collect();
    if to_change.is_empty() {
        return Ok("Aucune instance USB souris/clavier en veille énergétique détectée.".into());
    }
    bak.record_usb_epm_if_absent(to_save);
    bak.save_atomic(&bp)?;
    let n = win::usb_net::set_usb_epm_values(&to_change)?;
    Ok(format!(
        "Veille USB désactivée et relue sur {n}/{} périphérique(s) souris/clavier (effet complet au prochain redémarrage/rebranchement).",
        to_change.len()
    ))
}

pub fn record_user_gpu_ownership(vendor: &str, pnp_id: &str) -> Result<(), String> {
    let now_iso = format_utc(win::now_unix_utc());
    let bp = win::user_backup_path();
    let mut bak = OriginalBackup::load_or_init_strict(&bp, &now_iso)?;
    bak.record_gpu_modified(vendor, pnp_id);
    bak.save_atomic(&bp)
}

/// Enregistre l'état GPU AMD persisté côté service.
/// Correctif N4 : refuse si `state.desactive_gpu == true` (exige un `rearm gpu` explicite par UAC !).
/// Correctif I9 : propage les erreurs de suppression de tâche lorsque `persist == false`.
pub fn save_gpu_amd_state_locked(
    target: GpuProfileTarget,
    profile_name: String,
    persist: bool,
    pnp_id: String,
    caller_sid: &str,
) -> Result<TuneState, String> {
    if !win::is_admin() {
        return Err("Droits administrateur ou service requis pour enregistrer la persistance GPU.".into());
    }
    if persist {
        let conflicts = win::usb_net::detect_external_tuning_conflicts();
        if !conflicts.is_empty() {
            return Err(format!(
                "Persistance refusée : tâche(s) d'optimisation externe déjà active(s) ({}). Désactivez-les ou utilisez l'application session uniquement.",
                conflicts.join(", ")
            ));
        }
    }
    let _lock = win::StateLock::acquire(5000)?;
    let mut state = load_machine_state_strict()?.unwrap_or_default();
    state.disclaimer.require_tier2()?;

    // Correctif N4 : ne JAMAIS effacer un blocage Watchdog GPU via le canal non élevé !
    if state.desactive_gpu {
        return Err(format!(
            "Profil GPU bloqué par le Watchdog ({}) : utilisez « Réarmer (validation UAC) » avant de réactiver un profil GPU.",
            if state.motif_gpu.is_empty() { "incident ou révocation" } else { &state.motif_gpu }
        ));
    }

    match &target {
        GpuProfileTarget::Amd(t) => t.validate(None)?,
        GpuProfileTarget::Nvidia(_) => {
            return Err("save_gpu_amd_state réservé aux cibles GPU AMD.".into());
        }
    }

    let versions = win::read_system_versions(&pnp_id);
    if persist && !is_valid_boot_id(&versions.boot_id) {
        return Err(format!(
            "Persistance GPU refusée : BootId système indéterminé ('{}', fail-closed).",
            versions.boot_id
        ));
    }
    let now_iso = format_utc(win::now_unix_utc());
    let wer_ids = win::eventlog::WinEventLog.query_wer_gpu_tdr_report_ids().ok();

    if is_valid_boot_id(&versions.boot_id) {
        state.boot_id = versions.boot_id;
    }
    state.bios_version = versions.bios_version;
    state.gpu_driver_version = versions.gpu_driver_version;
    state.gpu_pnp_id = if !versions.gpu_pnp_id.is_empty() {
        versions.gpu_pnp_id
    } else {
        pnp_id
    };
    state.date_validation_gpu = now_iso.clone();
    state.acquitte_jusqua_gpu = now_iso.clone();
    if let Some(ids) = wer_ids {
        state.livekernelevent_report_ids = ids;
    }
    state.gpu_enabled = persist;
    state.boot_autorise_gpu = persist;
    state.derniere_application_gpu = now_iso;
    state.applications_gpu = state.applications_gpu.saturating_add(1);
    state.gpu_profile_name = profile_name;
    state.gpu_target = Some(target);
    if !(state.cpu_enabled && state.desactive_cpu) {
        state.alert_banner = None;
    }

    let owner = if !state.owner_sid.is_empty() {
        state.owner_sid.clone()
    } else if caller_sid.starts_with("S-1-5-21-") {
        state.owner_sid = caller_sid.to_string();
        caller_sid.to_string()
    } else {
        String::new()
    };

    save_effective_state(&mut state)?;

    if persist {
        if owner.is_empty() {
            return Err("SID propriétaire manquant : réinstallez le service PeriphHubTuneSvc pour activer la persistance logon.".into());
        }
        if let Some(dir) = win::service_install_dir() {
            let exe = dir.join("PeriphHubTune.exe");
            if exe.exists() {
                win::tasks::install_logon_task(&exe, &owner)
                    .map_err(|e| format!("état sauvé mais tâche logon échouée : {e}"))?;
            }
        }
    } else {
        win::tasks::stop_and_remove_tune_tasks()
            .map_err(|e| format!("état mis en session seule mais suppression tâche logon échouée : {e}"))?;
    }

    Ok(state)
}

/// Applique et enregistre un profil GPU NVIDIA côté service privilégié (`SYSTEM` / admin).
/// Enregistre le marqueur `modified_gpu_vendor = "nvidia"` dans `backup-machine.json` AVANT l'écriture NVML.
pub fn apply_gpu_nvidia_locked(
    target: GpuProfileTarget,
    profile_name: String,
    persist: bool,
    caller_sid: &str,
) -> Result<(String, TuneState), String> {
    if !win::is_admin() {
        return Err("Droits administrateur ou service PeriphHubTuneSvc requis pour appliquer un profil GPU NVIDIA.".into());
    }
    let GpuProfileTarget::Nvidia(nv_t) = &target else {
        return Err("apply_gpu_nvidia_locked réservé aux cibles GPU NVIDIA.".into());
    };
    if persist {
        let conflicts = win::usb_net::detect_external_tuning_conflicts();
        if !conflicts.is_empty() {
            return Err(format!(
                "Persistance GPU NVIDIA refusée : tâche(s) d'optimisation externe active(s) ({}).",
                conflicts.join(", ")
            ));
        }
    }
    let _lock = win::StateLock::acquire(5000)?;
    let mut state = load_machine_state_strict()?.unwrap_or_default();
    state.disclaimer.require_tier2()?;
    if state.desactive_gpu {
        return Err(format!(
            "Profil GPU bloqué par le Watchdog ({}) : réarmez d'abord via UAC.",
            if state.motif_gpu.is_empty() { "incident ou révocation" } else { &state.motif_gpu }
        ));
    }

    let expected_pnp = (!state.gpu_pnp_id.is_empty()).then_some(state.gpu_pnp_id.as_str());
    let snap = gpu::nvml::read_nvidia_gpu_for_pnp(expected_pnp)?;
    if snap.pnp_id.trim().is_empty() {
        return Err("Écriture GPU NVIDIA refusée : identifiant PnP illisible (fail-closed).".into());
    }
    if !snap.tuning_supported {
        return Err(snap.beta_note.unwrap_or_else(|| {
            "Écriture NVIDIA NVML désactivée tant que la qualification bêta n'est pas validée.".into()
        }));
    }
    nv_t.validate(snap.nvidia_ranges.as_ref())?;

    let versions = win::read_system_versions(&snap.pnp_id);
    if persist && !is_valid_boot_id(&versions.boot_id) {
        return Err(format!(
            "Persistance GPU NVIDIA refusée : BootId système indéterminé ('{}', fail-closed).",
            versions.boot_id
        ));
    }

    let now_iso = format_utc(win::now_unix_utc());
    let dir = win::program_data_dir();
    win::acl::harden_directory_acl(&dir)?;
    win::acl::verify_safe_privileged_dir(&dir)?;
    let bp = win::machine_backup_path();
    let mut bak = OriginalBackup::load_or_init_strict(&bp, &now_iso)?;
    bak.record_gpu_modified("nvidia", &snap.pnp_id);
    bak.save_atomic(&bp)?;

    let (msg, applied_pnp) = match gpu::nvml::apply_nvidia_target_for_pnp(nv_t, Some(&snap.pnp_id)) {
        Ok(x) => x,
        Err(e) => {
            if e.contains("rétablis et vérifiés") {
                bak.clear_gpu_modified();
                let _ = bak.save_atomic(&bp);
            }
            return Err(e);
        }
    };

    let wer_ids = win::eventlog::WinEventLog.query_wer_gpu_tdr_report_ids().ok();
    if is_valid_boot_id(&versions.boot_id) {
        state.boot_id = versions.boot_id;
    }
    state.bios_version = versions.bios_version;
    state.gpu_driver_version = if !snap.driver_version.is_empty() {
        snap.driver_version
    } else {
        versions.gpu_driver_version
    };
    state.gpu_pnp_id = applied_pnp;
    state.date_validation_gpu = now_iso.clone();
    state.acquitte_jusqua_gpu = now_iso.clone();
    if let Some(ids) = wer_ids {
        state.livekernelevent_report_ids = ids;
    }
    state.gpu_enabled = persist;
    state.boot_autorise_gpu = persist;
    state.derniere_application_gpu = now_iso;
    state.applications_gpu = state.applications_gpu.saturating_add(1);
    state.gpu_profile_name = profile_name;
    state.gpu_target = Some(target);
    if state.owner_sid.is_empty() && caller_sid.starts_with("S-1-5-21-") {
        state.owner_sid = caller_sid.to_string();
    }
    if !(state.cpu_enabled && state.desactive_cpu) {
        state.alert_banner = None;
    }
    save_effective_state(&mut state)?;
    Ok((msg, state))
}

/// Remise usine vérifiée d'un GPU NVIDIA côté service privilégié (`SYSTEM` / admin).
pub fn reset_gpu_nvidia_locked(expected_pnp: Option<&str>) -> Result<gpu::FactoryResetOutcome, String> {
    if !win::is_admin() {
        return Err("Droits administrateur ou service PeriphHubTuneSvc requis pour réinitialiser NVML.".into());
    }
    let _lock = win::StateLock::acquire(5000)?;
    let out = gpu::nvml::reset_to_factory_verified_for_pnp(expected_pnp);
    if out.verified {
        let bp = win::machine_backup_path();
        if let Ok(Some(mut bak)) = OriginalBackup::load_strict(&bp) {
            if bak.modified_gpu_vendor == "nvidia" {
                bak.clear_gpu_modified();
                let _ = bak.save_atomic(&bp);
            }
        }
    }
    Ok(out)
}

/// Applique directement un profil CPU (Mode Expert Palier 3) sous élévation UAC.
/// Correctifs C2 + N5 :
/// - Refuse toute capture d'origine si un gestionnaire de tuning externe est actif (conflit).
/// - Capture l'origine CO réelle côté privilégié avant écriture + enregistre le `boot_id` d'écriture.
/// - Ne marque `session_stable_cpu = true` que si non persistant (si persistant, la validation suit le cycle normal).
pub fn configure_cpu_profile(target: CpuProfileTarget, persist: bool) -> Result<String, String> {
    if !win::is_admin() {
        return Err("Droits administrateur (élévation UAC) requis pour le réglage CPU Mode Expert.".into());
    }
    let conflicts = win::usb_net::detect_external_tuning_conflicts();
    if !conflicts.is_empty() {
        return Err(format!(
            "Réglage CPU refusé : gestionnaire d'optimisation externe détecté ({}). Désactivez-le d'abord afin de préserver une capture d'origine CO fiable (N5).",
            conflicts.join(", ")
        ));
    }

    let _lock = win::StateLock::acquire(5000)?;
    let mut state = load_machine_state_strict()?.unwrap_or_default();
    state.disclaimer.require_tier3()?;
    if state.desactive_cpu {
        return Err(format!(
            "Profil CPU bloqué par le Watchdog ({}) : réarmez d'abord via UAC.",
            state.motif_cpu
        ));
    }
    if win::program_data_dir().join(".whea-pending").exists() {
        return Err("Un incident WHEA non confirmé (.whea-pending) bloque toute nouvelle écriture CPU : réarmez d'abord via UAC.".into());
    }

    let now_iso = format_utc(win::now_unix_utc());
    let dir = win::program_data_dir();
    win::acl::harden_directory_acl(&dir)?;
    win::acl::verify_safe_privileged_dir(&dir)?;

    let versions = win::read_system_versions(&state.gpu_pnp_id);
    if !is_valid_boot_id(&versions.boot_id) {
        return Err(format!(
            "Réglage CPU refusé : BootId système indéterminé ('{}', fail-closed).",
            versions.boot_id
        ));
    }
    let cpu_id = versions.cpu_identity.clone();
    let bp = win::machine_backup_path();
    let mut bak = OriginalBackup::load_or_init_strict(&bp, &now_iso)?;

    let sanitized_target = match target {
        CpuProfileTarget::AmdCo { target: co_t, .. } => {
            let phys_cores = cpu::amd_smu::physical_cores()?;
            co_t.validate(phys_cores)?;
            // Correctif v2.7 (GPT + Claude) : sur un nouveau boot (`cpu_co_written_boot_id != boot_id`),
            // PeriphHub n'a encore rien écrit dans le SMU : on relit et recapture TOUJOURS la vraie origine BIOS
            // avant de mettre à jour `cpu_co_written_boot_id`. Sur le même boot, on conserve l'origine initiale.
            let need_recapture = bak.cpu_co_bios.is_none()
                || bak.cpu_co_written_boot_id != versions.boot_id
                || (!bak.cpu_identity.is_empty() && bak.cpu_identity != cpu_id);
            if need_recapture {
                let real_origin = cpu::amd_smu::read_current_co_offsets()?;
                tune_core::bounds::AmdCoTarget {
                    per_core: real_origin.clone(),
                }
                .validate(phys_cores)
                .map_err(|e| format!("origine CO BIOS lue invalide ({e})"))?;
                bak.update_cpu_co_origin_for_new_boot(&cpu_id, real_origin, &versions.boot_id);
            } else {
                let existing = bak.cpu_co_bios.clone().unwrap_or_default();
                tune_core::bounds::AmdCoTarget { per_core: existing }
                    .validate(phys_cores)
                    .map_err(|e| format!("sauvegarde d'origine CO invalide ({e})"))?;
            }
            bak.save_atomic(&bp)?;
            let origin = bak
                .cpu_co_bios
                .clone()
                .ok_or_else(|| "origine CO BIOS absente après capture".to_string())?;
            CpuProfileTarget::AmdCo {
                target: co_t,
                bios_default: origin,
            }
        }
        CpuProfileTarget::IntelPl { target: pl_t, .. } => {
            if !cpu::intel_msr::INTEL_PL_QUALIFIED {
                return Err(
                    "Écriture Intel PL1/PL2 désactivée tant que la qualification matérielle (MSR 0x610) n'est pas validée. Lancez le test doux de qualification ou utilisez le guide BIOS intégré."
                        .into(),
                );
            }
            let need_recapture = bak.intel_pl.is_none()
                || bak.intel_pl_written_boot_id != versions.boot_id
                || (!bak.cpu_identity.is_empty() && bak.cpu_identity != cpu_id);
            if need_recapture {
                let (real_origin, locked, _) = cpu::intel_msr::read_intel_pl_origin()?;
                if locked {
                    return Err("MSR 0x610 verrouillé par le BIOS (Lock = 1) : écriture PL1/PL2 impossible.".into());
                }
                pl_t.validate(real_origin.pl1_watts, real_origin.pl2_watts)?;
                bak.update_intel_pl_origin_for_new_boot(&cpu_id, real_origin, &versions.boot_id);
            } else {
                let existing = bak
                    .intel_pl
                    .as_ref()
                    .ok_or_else(|| "origine Intel PL absente de backup-machine.json".to_string())?;
                pl_t.validate(existing.pl1_watts, existing.pl2_watts)?;
            }
            bak.save_atomic(&bp)?;
            let origin = bak
                .intel_pl
                .as_ref()
                .ok_or_else(|| "origine Intel PL absente après capture".to_string())?;
            CpuProfileTarget::IntelPl {
                target: pl_t,
                origin_pl1_w: origin.pl1_watts,
                origin_pl2_w: origin.pl2_watts,
            }
        }
    };

    let (apply_msg, _) = cpu::apply_cpu_target(&sanitized_target)?;

    state.boot_id = versions.boot_id;
    state.bios_version = versions.bios_version;
    state.pawnio_version = versions.pawnio_version;
    state.cpu_identity = versions.cpu_identity;
    state.date_validation_cpu = now_iso.clone();
    state.acquitte_jusqua_cpu = now_iso.clone();
    state.cpu_enabled = persist;
    state.generation_cpu = state.generation_cpu.saturating_add(1);
    state.desactive_cpu = false;
    state.motif_cpu.clear();
    // Si persistant, ne prétend pas la session déjà validée 10 min avant preuve d'arrêt propre (I6/Révocation)
    state.session_stable_cpu = !persist;
    state.derniere_application_cpu = now_iso;
    state.applications_cpu = state.applications_cpu.saturating_add(1);
    state.cpu_target = Some(sanitized_target);
    if !(state.gpu_enabled && state.desactive_gpu) {
        state.alert_banner = None;
    }

    save_effective_state(&mut state)?;
    Ok(apply_msg)
}

/// Watchdog Boot v2.3 (`SYSTEM`, Session 0).
/// Correctifs C3 + I8 + Révocation :
/// - Vérifie `verify_safe_privileged_dir` avant toute lecture/écriture.
/// - Tient `StateLock` pendant la dernière vérification (`disclaimer`, `generation`, `cpu_target`) ET l'écriture SMU CPU
///   afin qu'aucune révocation ni aucun rollback ne puisse s'intercaler entre les deux !
pub fn run_watchdog_boot(stop_flag: &AtomicBool, wait_10min: bool) -> i32 {
    if !win::is_admin() {
        return 5;
    }
    let dir = win::program_data_dir();
    if win::acl::verify_safe_privileged_dir(&dir).is_err() {
        return 5;
    }
    let log_path = dir.join("watchdog-boot.log");
    let st_path = win::state_path();

    let initial = match TuneState::load(&st_path) {
        Ok(s) => s,
        Err(e) => {
            win::append_log(&log_path, &format!("Boot watchdog ignoré : {e}"));
            return 0;
        }
    };
    if !initial.cpu_enabled && !initial.gpu_enabled {
        return 0;
    }

    // 1. Attendre la disponibilité réelle du Journal des événements Windows (max 30 s)
    for _ in 0..15 {
        if stop_flag.load(Ordering::Relaxed) {
            return 0;
        }
        if win::eventlog::WinEventLog
            .query_system_events(win::now_unix_utc().saturating_sub(60), &[6005])
            .is_ok()
        {
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
    }

    // 2. Attendre la disponibilité réelle du périphérique \\.\PawnIO (max 30 s)
    if initial.cpu_enabled {
        for _ in 0..15 {
            if stop_flag.load(Ordering::Relaxed) {
                return 0;
            }
            if cpu::amd_smu::probe_pawnio_device_ready() {
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    // 3. Évaluation atomique sous StateLock
    let (decision, versions) = {
        let Ok(_lock) = win::StateLock::acquire(10_000) else {
            win::append_log(&log_path, "ERREUR : impossible d'acquérir StateLock au boot.");
            return 3;
        };
        if win::acl::verify_safe_privileged_dir(&dir).is_err() {
            return 5;
        }
        let Ok(mut state) = TuneState::load(&st_path) else {
            win::append_log(&log_path, "ERREUR : state.json illisible sous verrou au boot.");
            return 3;
        };
        // Correctif GPT critique I5/I8 : consomme un éventuel marqueur d'incident WHEA non confirmé de la session précédente
        let whea_flag = dir.join(".whea-pending");
        let had_pending_whea = whea_flag.exists();
        if had_pending_whea {
            let reason = std::fs::read_to_string(&whea_flag)
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "incident WHEA non confirmé lors de la session précédente".into());
            state.generation_cpu = state.generation_cpu.saturating_add(1);
            state.desactive_cpu = true;
            state.session_stable_cpu = false;
            state.motif_cpu = reason.clone();
            win::append_log(&log_path, &format!("Marqueur .whea-pending détecté -> CPU bloqué ({reason})."));
        }
        let versions = win::read_system_versions(&state.gpu_pnp_id);
        let now_utc = win::now_unix_utc();
        let decision = evaluate_boot(&mut state, &versions, &win::eventlog::WinEventLog, now_utc);
        for note in &decision.notes {
            win::append_log(&log_path, note);
        }
        if let Err(e) = state.save_atomic(&st_path) {
            win::append_log(&log_path, &format!("ERREUR sauvegarde atomique state.json (fail-closed) : {e}"));
            return 3;
        }
        if had_pending_whea {
            let _ = std::fs::remove_file(&whea_flag);
        }
        (decision, versions)
    };

    // 3bis. Persistance GPU NVIDIA côté service SYSTEM (NVML exige admin/SYSTEM, jamais la tâche logon utilisateur)
    if decision.allow_gpu_for_boot {
        if let Ok(_lock) = win::StateLock::acquire(10_000) {
            if let Ok(mut st) = TuneState::load(&st_path) {
                if let Some(GpuProfileTarget::Nvidia(ref nv_t)) = st.gpu_target.clone() {
                    if st.gpu_enabled && !st.desactive_gpu && st.disclaimer.require_tier2().is_ok() {
                        let want_pnp_owned = st.gpu_pnp_id.clone();
                        let want_pnp = (!want_pnp_owned.is_empty()).then_some(want_pnp_owned.as_str());
                        let mut nv_ok = false;
                        for attempt in 1..=2 {
                            match gpu::nvml::apply_nvidia_target_for_pnp(nv_t, want_pnp) {
                                Ok((msg, applied_pnp)) => {
                                    let bp = win::machine_backup_path();
                                    if let Ok(mut bak) = OriginalBackup::load_or_init_strict(&bp, &format_utc(win::now_unix_utc())) {
                                        bak.record_gpu_modified("nvidia", &applied_pnp);
                                        let _ = bak.save_atomic(&bp);
                                    }
                                    st.derniere_application_gpu = format_utc(win::now_unix_utc());
                                    st.applications_gpu = st.applications_gpu.saturating_add(1);
                                    let _ = st.save_atomic(&st_path);
                                    win::append_log(&log_path, &format!("GPU NVIDIA appliqué au boot (essai {attempt}) : {msg}"));
                                    nv_ok = true;
                                    break;
                                }
                                Err(e) => {
                                    win::append_log(&log_path, &format!("ÉCHEC GPU NVIDIA boot essai {attempt} : {e}"));
                                    std::thread::sleep(Duration::from_millis(500));
                                }
                            }
                        }
                        if !nv_ok {
                            let rb = gpu::nvml::reset_to_factory_verified_for_pnp(want_pnp);
                            st.desactive_gpu = true;
                            st.boot_autorise_gpu = false;
                            st.motif_gpu = format!("échec application NVIDIA au boot -> reset vérifié={}", rb.verified);
                            let _ = st.save_atomic(&st_path);
                            win::append_log(&log_path, &st.motif_gpu);
                        }
                    }
                }
            }
        }
    }

    if !decision.apply_cpu {
        win::append_log(
            &log_path,
            &format!(
                "CPU non appliqué | boot_id={} | boot_autorise_gpu={}",
                versions.boot_id, decision.allow_gpu_for_boot
            ),
        );
        return 0;
    }

    // 4. Vérification finale + marquage `session_stable_cpu = false` + enregistrement boot_id backup + écriture CPU
    //    tous SÉRIALISÉS SOUS StateLock (I8 / Révocation / Claude mineur N5)
    let boot_id = versions.boot_id.clone();
    let apply_ts = win::now_unix_utc();
    let (applied_cpu_gen, cpu_target) = {
        let Ok(_lock) = win::StateLock::acquire(10_000) else {
            win::append_log(&log_path, "ERREUR StateLock avant écriture CPU (annulé).");
            return 3;
        };
        if win::acl::verify_safe_privileged_dir(&dir).is_err() {
            return 5;
        }
        let Ok(mut fresh) = TuneState::load(&st_path) else {
            return 3;
        };
        if !fresh.cpu_enabled || fresh.desactive_cpu || fresh.disclaimer.require_tier3().is_err() {
            win::append_log(&log_path, "Profil CPU désactivé/révoqué avant écriture : annulé sous verrou.");
            return 0;
        }
        let Some(cpu_target) = fresh.cpu_target.clone() else {
            return 0;
        };
        // Exige une sauvegarde d'origine complète et cohérente AVANT réapplication SMU (correctif GPT critique N5/N6)
        let bp = win::machine_backup_path();
        let mut bak = match OriginalBackup::load_strict(&bp) {
            Ok(Some(b)) => b,
            Ok(None) => {
                let msg = "Sauvegarde d'origine backup-machine.json absente : réapplication CPU persistante refusée en fail-closed.";
                fresh.generation_cpu = fresh.generation_cpu.saturating_add(1);
                fresh.desactive_cpu = true;
                fresh.motif_cpu = msg.into();
                let _ = fresh.save_atomic(&st_path);
                win::append_log(&log_path, msg);
                return 3;
            }
            Err(e) => {
                win::append_log(&log_path, &format!("ERREUR backup-machine.json illisible ({e}) : écriture CPU annulée."));
                return 3;
            }
        };
        let sanitized_cpu_target = match cpu_target {
            CpuProfileTarget::AmdCo { target: co_t, .. } => {
                // Correctif GPT critique I1/N5/N6 + Claude mineur #2 :
                // Valide le nombre exact de cœurs physiques, les bornes cible ET origine par cœur,
                // l'identité CPU, et vérifie que les valeurs BIOS actuelles n'ont pas changé avant écriture SMU.
                let phys_cores = match cpu::amd_smu::physical_cores() {
                    Ok(c) => c,
                    Err(e) => {
                        win::append_log(&log_path, &format!("ERREUR détection cœurs physiques ({e}) : écriture CPU annulée."));
                        return 3;
                    }
                };
                let target_ok = co_t.validate(phys_cores);
                let origin_opt = bak.cpu_co_bios.clone();
                let origin_ok = origin_opt
                    .as_ref()
                    .ok_or_else(|| "aucune origine CO dans backup-machine.json".to_string())
                    .and_then(|v| {
                        tune_core::bounds::AmdCoTarget { per_core: v.clone() }.validate(phys_cores)
                    });
                let id_ok = !bak.cpu_identity.is_empty() && bak.cpu_identity == versions.cpu_identity;

                if target_ok.is_err() || origin_ok.is_err() || !id_ok {
                    let msg = format!(
                        "Origine ou cible CO invalide avant réapplication (cœurs={phys_cores}, id_ok={id_ok}, target={target_ok:?}, origin={origin_ok:?}) : profil CPU désactivé en fail-closed."
                    );
                    fresh.generation_cpu = fresh.generation_cpu.saturating_add(1);
                    fresh.desactive_cpu = true;
                    fresh.motif_cpu = msg.clone();
                    let _ = fresh.save_atomic(&st_path);
                    win::append_log(&log_path, &msg);
                    return 3;
                }
                let origin_vec = origin_opt.unwrap();
                if bak.cpu_co_written_boot_id != boot_id {
                    match cpu::amd_smu::read_current_co_offsets() {
                        Ok(live_bios) => {
                            if live_bios != origin_vec {
                                let msg = format!(
                                    "Valeurs CO BIOS modifiées manuellement ({origin_vec:?} -> {live_bios:?}) : profil CPU désactivé par sécurité (réconfigurez pour capturer la nouvelle origine)."
                                );
                                fresh.generation_cpu = fresh.generation_cpu.saturating_add(1);
                                fresh.desactive_cpu = true;
                                fresh.motif_cpu = msg.clone();
                                let _ = fresh.save_atomic(&st_path);
                                win::append_log(&log_path, &msg);
                                return 3;
                            }
                        }
                        Err(e) => {
                            let msg = format!(
                                "Lecture CO BIOS actuelle impossible avant réapplication ({e}) : profil CPU désactivé en fail-closed."
                            );
                            fresh.generation_cpu = fresh.generation_cpu.saturating_add(1);
                            fresh.desactive_cpu = true;
                            fresh.motif_cpu = msg.clone();
                            let _ = fresh.save_atomic(&st_path);
                            win::append_log(&log_path, &msg);
                            return 3;
                        }
                    }
                }
                CpuProfileTarget::AmdCo {
                    target: co_t,
                    bios_default: origin_vec,
                }
            }
            CpuProfileTarget::IntelPl { target: pl_t, .. } => {
                if !cpu::intel_msr::INTEL_PL_QUALIFIED {
                    let msg = "Intel PL1/PL2 non qualifié : réapplication au boot ignorée en fail-closed.";
                    win::append_log(&log_path, msg);
                    return 0;
                }
                let id_ok = !bak.cpu_identity.is_empty() && bak.cpu_identity == versions.cpu_identity;
                let Some(orig) = bak.intel_pl.clone() else {
                    let msg = "Origine Intel PL absente de backup-machine.json : profil CPU désactivé en fail-closed.";
                    fresh.generation_cpu = fresh.generation_cpu.saturating_add(1);
                    fresh.desactive_cpu = true;
                    fresh.motif_cpu = msg.into();
                    let _ = fresh.save_atomic(&st_path);
                    win::append_log(&log_path, msg);
                    return 3;
                };
                if !id_ok || pl_t.validate(orig.pl1_watts, orig.pl2_watts).is_err() {
                    let msg = format!(
                        "Origine ou cible Intel PL invalide avant réapplication (id_ok={id_ok}) : profil CPU désactivé."
                    );
                    fresh.generation_cpu = fresh.generation_cpu.saturating_add(1);
                    fresh.desactive_cpu = true;
                    fresh.motif_cpu = msg.clone();
                    let _ = fresh.save_atomic(&st_path);
                    win::append_log(&log_path, &msg);
                    return 3;
                }
                if bak.intel_pl_written_boot_id != boot_id {
                    match cpu::intel_msr::read_intel_pl_origin() {
                        Ok((live, locked, _)) => {
                            if locked {
                                let msg = "MSR 0x610 verrouillé par le BIOS au boot : profil Intel PL désactivé.";
                                fresh.generation_cpu = fresh.generation_cpu.saturating_add(1);
                                fresh.desactive_cpu = true;
                                fresh.motif_cpu = msg.into();
                                let _ = fresh.save_atomic(&st_path);
                                win::append_log(&log_path, msg);
                                return 3;
                            }
                            if live.raw_msr_610 != orig.raw_msr_610 {
                                let msg = format!(
                                    "Limites BIOS Intel PL modifiées (0x{:016X} {}/{} W -> 0x{:016X} {}/{} W) : profil CPU désactivé (réconfigurez pour capturer la nouvelle origine).",
                                    orig.raw_msr_610, orig.pl1_watts, orig.pl2_watts, live.raw_msr_610, live.pl1_watts, live.pl2_watts
                                );
                                fresh.generation_cpu = fresh.generation_cpu.saturating_add(1);
                                fresh.desactive_cpu = true;
                                fresh.motif_cpu = msg.clone();
                                let _ = fresh.save_atomic(&st_path);
                                win::append_log(&log_path, &msg);
                                return 3;
                            }
                            bak.intel_pl = Some(live);
                        }
                        Err(e) => {
                            let msg = format!("Lecture MSR 0x610 impossible au boot ({e}) : profil Intel PL désactivé.");
                            fresh.generation_cpu = fresh.generation_cpu.saturating_add(1);
                            fresh.desactive_cpu = true;
                            fresh.motif_cpu = msg.clone();
                            let _ = fresh.save_atomic(&st_path);
                            win::append_log(&log_path, &msg);
                            return 3;
                        }
                    }
                }
                bak.intel_pl_written_boot_id = boot_id.clone();
                CpuProfileTarget::IntelPl {
                    target: pl_t,
                    origin_pl1_w: orig.pl1_watts,
                    origin_pl2_w: orig.pl2_watts,
                }
            }
        };
        if matches!(sanitized_cpu_target, CpuProfileTarget::AmdCo { .. }) {
            bak.cpu_co_written_boot_id = boot_id.clone();
        }
        if let Err(e) = bak.save_atomic(&bp) {
            win::append_log(&log_path, &format!("ERREUR sauvegarde boot_id dans backup-machine.json ({e}) : écriture CPU annulée."));
            return 3;
        }

        fresh.generation_cpu = fresh.generation_cpu.saturating_add(1);
        fresh.session_stable_cpu = false;
        fresh.derniere_application_cpu = format_utc(apply_ts);
        fresh.applications_cpu = fresh.applications_cpu.saturating_add(1);
        if let Err(e) = fresh.save_atomic(&st_path) {
            win::append_log(&log_path, &format!("ERREUR écriture session_stable_cpu=false ({e}) : écriture CPU annulée."));
            return 3;
        }
        let cpu_gen = fresh.generation_cpu;

        let mut applied = false;
        for attempt in 1..=2 {
            match cpu::apply_cpu_target(&sanitized_cpu_target) {
                Ok((msg, _)) => {
                    win::append_log(&log_path, &format!("CPU appliqué sous verrou (essai {attempt}, boot_id={boot_id}) : {msg}"));
                    applied = true;
                    break;
                }
                Err(e) => {
                    win::append_log(&log_path, &format!("ÉCHEC CPU essai {attempt} : {e}"));
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
        if !applied {
            let rb = match &sanitized_cpu_target {
                CpuProfileTarget::AmdCo { .. } => {
                    let r = cpu::rollback_cpu_target(&sanitized_cpu_target);
                    if r.is_ok() {
                        bak.clear_cpu_co_origin();
                        let _ = bak.save_atomic(&bp);
                    }
                    r
                }
                CpuProfileTarget::IntelPl { .. } => match bak.intel_pl.as_ref() {
                    Some(orig) => {
                        let r = cpu::intel_msr::restore_power_limits_raw(orig.raw_msr_610);
                        if r.is_ok() {
                            bak.clear_intel_pl_origin();
                            let _ = bak.save_atomic(&bp);
                        }
                        r
                    }
                    None => Err("origine Intel PL absente pour rollback".into()),
                },
            };
            fresh.generation_cpu = fresh.generation_cpu.saturating_add(1);
            fresh.desactive_cpu = true;
            fresh.motif_cpu = format!("échec écriture/relecture CPU après 2 essais -> rollback ({rb:?})");
            let _ = fresh.save_atomic(&st_path);
            win::append_log(&log_path, &fresh.motif_cpu);
            return 2;
        }

        (cpu_gen, sanitized_cpu_target)
    };

    if !wait_10min {
        return 0;
    }

    // 5. Surveillance 10 min (600 s) par tranches de 1 s (réactif à l'arrêt propre)
    for _ in 0..600 {
        if stop_flag.load(Ordering::Relaxed) {
            win::append_log(&log_path, "Arrêt propre du service avant 10 min — attente interrompue.");
            return 0;
        }
        std::thread::sleep(Duration::from_secs(1));
    }

    // 6. Contrôle WHEA 18/19 (fail-closed — correctifs GPT I5/I8 + Claude #2)
    let whea_res = win::eventlog::WinEventLog.query_system_events(apply_ts, &[18, 19]);
    let whea_cnt: i32 = match whea_res {
        Err(e) => {
            win::append_log(&log_path, &format!("ERREUR WHEA 10 min (fail-closed) : {e}"));
            -1
        }
        Ok(evts) => evts
            .iter()
            .filter(|e| e.provider == "Microsoft-Windows-WHEA-Logger")
            .count() as i32,
    };

    // En cas d'incident WHEA (ou erreur lecture journal), le rollback CPU est PRIORITAIRE (GPT critique I5/I8) :
    // 1. Journalise immédiatement `.whea-pending` (survit même à un arrêt/reboot avant acquisition du verrou) ;
    // 2. Acquiert TOUJOURS `StateLock` avant toute écriture SMU (jamais d'écriture SMU hors verrou !) ;
    // 3. Traite une sauvegarde absente ou corrompue comme `co_still_applied = true` (fail-closed) ;
    // 4. Restaure depuis `cpu_target` dont `bios_default` a été validé contre `backup-machine.json` à l'étape 4 ;
    // 5. Ne supprime `.whea-pending` qu'après persistance réussie de `desactive_cpu = true` ET confirmation rollback.
    if whea_cnt != 0 {
        let whea_flag = dir.join(".whea-pending");
        let pending_note = format!("WHEA détecté dans les 10 min (count={whea_cnt}, boot_id={boot_id})");
        let whea_flag_saved = match tune_core::state::write_atomic(&whea_flag, pending_note.as_bytes()) {
            Ok(()) => true,
            Err(e) => {
                win::append_log(&log_path, &format!("AVERTISSEMENT : échec écriture marqueur .whea-pending ({e})"));
                false
            }
        };

        let mut lock_opt = None;
        for _ in 0..12 {
            if stop_flag.load(Ordering::Relaxed) {
                break;
            }
            match win::StateLock::acquire(5_000) {
                Ok(l) => {
                    lock_opt = Some(l);
                    break;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(250)),
            }
        }
        match lock_opt {
            Some(_lock) => {
                let bp = win::machine_backup_path();
                let mut bak_res = OriginalBackup::load_strict(&bp);
                let cpu_still_applied = match (&cpu_target, &bak_res) {
                    (CpuProfileTarget::AmdCo { .. }, Ok(Some(b))) => {
                        b.cpu_co_bios.is_some() && b.cpu_co_written_boot_id == boot_id
                    }
                    (CpuProfileTarget::IntelPl { .. }, Ok(Some(b))) => {
                        b.intel_pl.is_some() && b.intel_pl_written_boot_id == boot_id
                    }
                    (_, Ok(None)) => true, // sauvegarde disparue après écriture CPU sur ce boot -> fail-closed
                    (_, Err(_)) => true,   // sauvegarde corrompue -> fail-closed
                };
                let mut fresh_opt = TuneState::load(&st_path).ok();
                let (rb_ok, rb_msg) = if cpu_still_applied {
                    let rb = match &cpu_target {
                        CpuProfileTarget::AmdCo { .. } => cpu::rollback_cpu_target(&cpu_target),
                        CpuProfileTarget::IntelPl { .. } => match &bak_res {
                            Ok(Some(b)) => match b.intel_pl.as_ref() {
                                Some(orig) => cpu::intel_msr::restore_power_limits_raw(orig.raw_msr_610),
                                None => Err("origine Intel PL absente de backup-machine.json".into()),
                            },
                            _ => Err("backup-machine.json indisponible pour rollback Intel PL".into()),
                        },
                    };
                    let ok = rb.is_ok();
                    if ok {
                        if let Ok(Some(ref mut b)) = bak_res {
                            match &cpu_target {
                                CpuProfileTarget::AmdCo { .. } => b.clear_cpu_co_origin(),
                                CpuProfileTarget::IntelPl { .. } => b.clear_intel_pl_origin(),
                            }
                            let _ = b.save_atomic(&bp);
                        }
                    }
                    (ok, format!("WHEA détecté dans les 10 min (count={whea_cnt}) -> rollback immédiat ({rb:?})"))
                } else {
                    (true, format!("WHEA détecté dans les 10 min (count={whea_cnt}) — CPU déjà restauré, profil verrouillé"))
                };
                win::append_log(&log_path, &rb_msg);
                let state_saved = if let Some(ref mut f) = fresh_opt {
                    f.generation_cpu = f.generation_cpu.saturating_add(1);
                    f.desactive_cpu = true;
                    f.session_stable_cpu = false;
                    f.motif_cpu = rb_msg;
                    f.save_atomic(&st_path).is_ok()
                } else {
                    false
                };
                if rb_ok && state_saved {
                    let _ = std::fs::remove_file(&whea_flag);
                }
            }
            None => {
                // Jamais d'écriture SMU hors verrou : rapporte honnêtement l'état réel du marqueur `.whea-pending`.
                win::append_log(
                    &log_path,
                    &format!(
                        "WHEA 10 min (count={whea_cnt}) + StateLock indisponible/arrêt : aucune écriture SMU hors verrou (marqueur .whea-pending persisté={whea_flag_saved})."
                    ),
                );
            }
        }
        return 4;
    }

    let Ok(_lock) = win::StateLock::acquire(10_000) else {
        return 3;
    };
    let Ok(mut fresh) = TuneState::load(&st_path) else {
        return 3;
    };
    // Compare UNIQUEMENT `generation_cpu` (jamais la génération globale touchée par le GPU !)
    if fresh.generation_cpu != applied_cpu_gen || fresh.boot_id != boot_id || fresh.desactive_cpu || !fresh.cpu_enabled {
        win::append_log(&log_path, "Fin 10 min : profil CPU modifié entre-temps (generation_cpu différente) — aucune réécriture.");
        return 0;
    }

    fresh.session_stable_cpu = true;
    let _ = fresh.save_atomic(&st_path);
    win::append_log(&log_path, &format!("Session stable CPU validée (10 min sans WHEA, boot_id={boot_id})."));
    0
}

/// Watchdog Logon v2.3 (session interactive utilisateur, zéro console, ADLX AMD).
/// Correctifs I8 / I10 :
/// - Relit `state.json` et revérifie `evaluate_logon_gpu` + `generation` avant CHAQUE essai.
/// - Cible le `pnp_id` exact lors de toute remise usine.
pub fn run_watchdog_logon() -> i32 {
    let log_dir = win::user_data_dir();
    let log_path = log_dir.join("watchdog-gpu.log");
    let alert_path = log_dir.join("ALERTE-WATCHDOG.txt");
    let st_path = win::state_path();
    let boot_id = win::read_boot_id();

    let mut state_opt = None;
    for _ in 0..40 {
        if let Ok(st) = TuneState::load(&st_path) {
            if !st.gpu_enabled {
                return 0;
            }
            if st.boot_id == boot_id {
                state_opt = Some(st);
                break;
            }
            state_opt = Some(st);
        }
        std::thread::sleep(Duration::from_secs(3));
    }

    let Some(initial_state) = state_opt else {
        let bp = win::user_backup_path();
        if let Ok(Some(mut bak)) = OriginalBackup::load_strict(&bp) {
            if bak.modified_gpu_vendor == "amd" && !bak.modified_gpu_pnp_id.is_empty() {
                let Ok(_gpu_lock) = win::GpuSessionLock::acquire(10_000) else {
                    win::append_log(&log_path, "state.json illisible mais GpuSessionLock occupé -> remise usine reportée (fail-closed).");
                    return 3;
                };
                let outcome = gpu::adlx::reset_to_factory_verified_for_pnp(Some(&bak.modified_gpu_pnp_id));
                win::append_log(
                    &log_path,
                    &format!("state.json illisible mais GPU AMD géré -> remise usine ({}, verified={})", outcome.detail, outcome.verified),
                );
                if outcome.verified {
                    bak.clear_gpu_modified();
                    let _ = bak.save_atomic(&bp);
                }
                return if outcome.verified { 2 } else { 5 };
            }
        }
        return 0;
    };

    if matches!(initial_state.gpu_target, Some(GpuProfileTarget::Nvidia(_))) {
        return 0;
    }

    let mut ok = false;
    for attempt in 1..=3 {
        // Sérialise la relecture d'autorisation ET l'écriture ADLX sous GpuSessionLock (GPT I8/I10)
        let outcome_step = {
            let Ok(_gpu_lock) = win::GpuSessionLock::acquire(10_000) else {
                win::append_log(&log_path, "GpuSessionLock occupé au logon -> annulation.");
                return 3;
            };
            let cur_state = match TuneState::load(&st_path) {
                Ok(s) => s,
                Err(_) => {
                    win::append_log(&log_path, "state.json devenu illisible entre essais logon -> annulation.");
                    return 3;
                }
            };
            let (gpu_drv, gpu_pnp) = win::read_gpu_driver_for_pnp(&cur_state.gpu_pnp_id);
            match evaluate_logon_gpu(&cur_state, &boot_id, &gpu_drv, &gpu_pnp) {
                LogonGpuDecision::NoProfileConfigured => return 0,
                LogonGpuDecision::ForceFactoryReset { reason, exit_code } => {
                    let target_pnp = (!cur_state.gpu_pnp_id.is_empty()).then_some(cur_state.gpu_pnp_id.as_str());
                    let outcome = gpu::adlx::reset_to_factory_verified_for_pnp(target_pnp);
                    win::append_log(
                        &log_path,
                        &format!("REFUS GPU ({reason}) -> {} (verified={})", outcome.detail, outcome.verified),
                    );
                    let _ = std::fs::create_dir_all(&log_dir);
                    let _ = std::fs::write(
                        &alert_path,
                        format!(
                            "Alerte Watchdog PeriphHub ({})\r\nGPU remis aux valeurs d'usine (vérifié={})\r\nMotif : {reason}\r\nOuvrez PeriphHub -> Optimisation pour consulter le motif et réarmer si souhaité.\r\n",
                            format_utc(win::now_unix_utc()),
                            outcome.verified
                        ),
                    );
                    if outcome.verified {
                        let bp = win::user_backup_path();
                        if let Ok(Some(mut bak)) = OriginalBackup::load_strict(&bp) {
                            bak.clear_gpu_modified();
                            let _ = bak.save_atomic(&bp);
                        }
                    }
                    return if outcome.verified { exit_code } else { 5 };
                }
                LogonGpuDecision::Apply(target) => {
                    let want_pnp = (!cur_state.gpu_pnp_id.is_empty()).then_some(cur_state.gpu_pnp_id.as_str());
                    // Correctif GPT N4/I8/I10 : résout un PnP unique et non vide, valide cible & bornes
                    // AVANT de journaliser la prise en charge GPU dans backup-user.json.
                    let prep: Result<String, String> = (|| {
                        let snap = gpu::adlx::read_amd_gpu_for_pnp(want_pnp)?;
                        if snap.pnp_id.trim().is_empty() {
                            return Err("identifiant PnP GPU AMD illisible (refus fail-closed)".into());
                        }
                        if !snap.tuning_supported {
                            return Err(snap.beta_note.unwrap_or_else(|| "GPU AMD non ouvert à l'écriture ADLX".into()));
                        }
                        if let GpuProfileTarget::Amd(ref t) = target {
                            t.validate(snap.amd_ranges.as_ref())?;
                        }
                        record_user_gpu_ownership("amd", &snap.pnp_id)
                            .map_err(|e| format!("échec sauvegarde marqueur GPU avant écriture : {e}"))?;
                        Ok(snap.pnp_id)
                    })();
                    match prep {
                        Ok(pnp) => gpu::apply_target_for_pnp(&target, Some(&pnp)),
                        Err(e) => Err(e),
                    }
                }
            }
        };
        match outcome_step {
            Ok((msg, _applied_pnp)) => {
                win::append_log(&log_path, &format!("GPU appliqué (essai {attempt}, boot_id={boot_id}) : {msg}"));
                ok = true;
                break;
            }
            Err(e) => {
                win::append_log(&log_path, &format!("GPU essai {attempt} échoué : {e}"));
                std::thread::sleep(Duration::from_secs(10));
            }
        }
    }

    if !ok {
        let Ok(_gpu_lock) = win::GpuSessionLock::acquire(10_000) else {
            win::append_log(&log_path, "ÉCHEC 3 essais + GpuSessionLock occupé -> remise usine impossible.");
            return 5;
        };
        // Relit l'état courant et backup-user.json sous GpuSessionLock : ne reset que le PnP effectivement géré !
        let bp = win::user_backup_path();
        let bak_opt = OriginalBackup::load_strict(&bp).ok().flatten();
        let managed_pnp = bak_opt
            .as_ref()
            .filter(|b| b.modified_gpu_vendor == "amd" && !b.modified_gpu_pnp_id.is_empty())
            .map(|b| b.modified_gpu_pnp_id.clone());
        let Some(target_pnp) = managed_pnp else {
            win::append_log(&log_path, "ÉCHEC 3 essais mais aucune écriture GPU enregistrée -> aucune remise usine effectuée.");
            return 3;
        };
        let outcome = gpu::adlx::reset_to_factory_verified_for_pnp(Some(&target_pnp));
        win::append_log(
            &log_path,
            &format!("ÉCHEC 3 essais -> remise usine ({}, verified={})", outcome.detail, outcome.verified),
        );
        if outcome.verified {
            if let Some(mut bak) = bak_opt {
                bak.clear_gpu_modified();
                let _ = bak.save_atomic(&bp);
            }
        }
        let _ = std::fs::write(
            &alert_path,
            format!(
                "Alerte Watchdog PeriphHub : échec application GPU après 3 essais -> remise usine (vérifié={}).\r\n",
                outcome.verified
            ),
        );
        return if outcome.verified { 3 } else { 5 };
    }

    if initial_state.desactive_cpu {
        let _ = std::fs::write(
            &alert_path,
            format!("GPU actif, mais CPU désactivé par le watchdog : {}\r\n", initial_state.motif_cpu),
        );
    } else {
        let _ = std::fs::remove_file(&alert_path);
    }
    0
}

/// Réarmement explicite (élévation UAC requise, acquittements CPU & GPU séparés, I5).
pub fn run_rearm(target: RearmTarget) -> Result<TuneState, String> {
    if !win::is_admin() {
        return Err("Droits administrateur (élévation UAC) requis pour réarmer le Watchdog.".into());
    }
    let _lock = win::StateLock::acquire(5000)?;
    let mut state = load_machine_state_strict()?.unwrap_or_default();
    let versions = win::read_system_versions(&state.gpu_pnp_id);
    let wer_ids = win::eventlog::WinEventLog.query_wer_gpu_tdr_report_ids().ok();
    let now_utc = win::now_unix_utc();
    apply_rearm(&mut state, target, &versions, wer_ids, now_utc);
    save_effective_state(&mut state)?;
    if matches!(target, RearmTarget::Cpu | RearmTarget::All) {
        let _ = std::fs::remove_file(win::program_data_dir().join(".whea-pending"));
    }
    let log_path = win::program_data_dir().join("watchdog-boot.log");
    win::append_log(
        &log_path,
        &format!(
            "RÉARMEMENT explicite ({target:?}) : cpu={} | gpu={} | BIOS={} | PawnIO={} | GPU={}",
            state.acquitte_jusqua_cpu,
            state.acquitte_jusqua_gpu,
            state.bios_version,
            state.pawnio_version,
            state.gpu_driver_version
        ),
    );
    Ok(state)
}

/// Rollback 1 clic — volet machine (privilégié : tâches, `state.json`, CPU, USB EPM).
/// Correctifs I1 / I8 / N5 :
/// - Échoue fermé si `StateLock` ne peut pas être acquis.
/// - Restaure le CO uniquement si `cpu_identity` ET `cpu_co_written_boot_id` correspondent au CPU/boot actuel,
///   puis efface le marqueur CO.
pub fn run_rollback_machine() -> RollbackReport {
    let mut steps = Vec::new();
    if !win::is_admin() {
        steps.push(RollbackStep {
            element: "Volet machine privilégié".into(),
            ok: false,
            detail: "Droits administrateur ou service PeriphHubTuneSvc requis.".into(),
        });
        return RollbackReport { ok: false, steps };
    }

    let _lock = match win::StateLock::acquire(10_000) {
        Ok(l) => l,
        Err(e) => {
            steps.push(RollbackStep {
                element: "Verrou d'état machine".into(),
                ok: false,
                detail: format!("Rollback machine interrompu (fail-closed) : {e}"),
            });
            return RollbackReport { ok: false, steps };
        }
    };

    // 1. Arrêt et suppression des tâches PeriphHub-Tune-*
    match win::tasks::stop_and_remove_tune_tasks() {
        Ok(removed) => steps.push(RollbackStep {
            element: "Tâches Watchdog PeriphHub".into(),
            ok: true,
            detail: if removed.is_empty() {
                "Aucune tâche PeriphHub-Tune active.".into()
            } else {
                format!("Arrêtée(s) et supprimée(s) : {}", removed.join(", "))
            },
        }),
        Err(e) => steps.push(RollbackStep {
            element: "Tâches Watchdog PeriphHub".into(),
            ok: false,
            detail: format!("Échec suppression tâche(s) : {e}"),
        }),
    }

    // 2. Désactivation atomique state.json (uniquement état machine, N1)
    let mut state = load_machine_state_strict().ok().flatten().unwrap_or_default();
    state.generation_cpu = state.generation_cpu.saturating_add(1);
    state.cpu_enabled = false;
    state.gpu_enabled = false;
    state.desactive_cpu = true;
    state.desactive_gpu = true;
    state.boot_autorise_gpu = false;
    state.motif_cpu = "désactivé par retour arrière 1 clic".into();
    state.motif_gpu = "désactivé par retour arrière 1 clic".into();
    state.alert_banner = None;
    let st_ok = save_effective_state(&mut state);
    steps.push(RollbackStep {
        element: "Persistance Watchdog".into(),
        ok: st_ok.is_ok(),
        detail: st_ok
            .map(|_| "État persistant désactivé atomiquement.".into())
            .unwrap_or_else(|e| format!("Échec écriture state.json : {e}")),
    });

    let bp = win::machine_backup_path();
    let mut bak = match OriginalBackup::load_strict(&bp) {
        Ok(Some(b)) => b,
        Ok(None) => OriginalBackup::default(),
        Err(e) => {
            steps.push(RollbackStep {
                element: "Sauvegarde d'origine machine".into(),
                ok: false,
                detail: format!("Sauvegarde illisible (non ignorée, fail-closed) : {e}"),
            });
            return RollbackReport { ok: false, steps };
        }
    };
    let mut bak_dirty = false;

    // 3. CPU depuis la sauvegarde d'origine (ordre corrigé : BootId valide -> BootId égalité -> cpu_identity)
    if let Some(co_orig) = bak.cpu_co_bios.clone() {
        let cur_boot = win::read_boot_id();
        let cur_cpu = win::read_cpu_identity();
        if !is_valid_boot_id(&cur_boot) {
            // Correctif GPT N7/I1 : ne JAMAIS effacer la sauvegarde quand le BootId courant est inconnu !
            steps.push(RollbackStep {
                element: "CPU AMD Curve Optimizer".into(),
                ok: false,
                detail: format!(
                    "BootId système indéterminé ('{cur_boot}') : sauvegarde d'origine conservée en fail-closed (redémarrez le PC pour rétablir le BIOS)."
                ),
            });
        } else if !is_valid_boot_id(&bak.cpu_co_written_boot_id) {
            steps.push(RollbackStep {
                element: "CPU AMD Curve Optimizer".into(),
                ok: false,
                detail: format!(
                    "BootId d'écriture CO absent ou indéterminé ('{}') dans la sauvegarde : restauration/suppression aveugle refusée (redémarrez le PC pour rétablir le BIOS).",
                    bak.cpu_co_written_boot_id
                ),
            });
        } else if bak.cpu_co_written_boot_id != cur_boot {
            // Un redémarrage a déjà eu lieu (y compris après changement de CPU) : le CO SMU volatil est déjà revenu au BIOS !
            bak.clear_cpu_co_origin();
            bak_dirty = true;
            steps.push(RollbackStep {
                element: "CPU AMD Curve Optimizer".into(),
                ok: true,
                detail: "Aucune écriture CO PeriphHub dans ce démarrage (valeurs BIOS déjà rétablies au redémarrage).".into(),
            });
        } else if !bak.cpu_identity.is_empty() && bak.cpu_identity != cur_cpu {
            steps.push(RollbackStep {
                element: "CPU AMD Curve Optimizer".into(),
                ok: false,
                detail: format!(
                    "Restauration impossible : processeur différent de la sauvegarde ({} vs {cur_cpu}).",
                    bak.cpu_identity
                ),
            });
        } else {
            let t = tune_core::bounds::AmdCoTarget { per_core: co_orig };
            let r = cpu::amd_smu::apply_co_offsets(&t).map(|(m, _)| m);
            if r.is_ok() {
                bak.clear_cpu_co_origin();
                bak_dirty = true;
            }
            steps.push(RollbackStep {
                element: "CPU AMD Curve Optimizer".into(),
                ok: r.is_ok(),
                detail: r.unwrap_or_else(|e| format!("Échec restauration CO : {e}")),
            });
        }
    }

    // 3a-bis. CPU Intel PL1/PL2 depuis la sauvegarde d'origine (MSR 0x610 brut)
    if let Some(pl_orig) = bak.intel_pl.clone() {
        let cur_boot = win::read_boot_id();
        let cur_cpu = win::read_cpu_identity();
        if !is_valid_boot_id(&cur_boot) {
            steps.push(RollbackStep {
                element: "CPU Intel PL1/PL2".into(),
                ok: false,
                detail: format!("BootId système indéterminé ('{cur_boot}') : sauvegarde Intel PL conservée en fail-closed."),
            });
        } else if !is_valid_boot_id(&bak.intel_pl_written_boot_id) {
            steps.push(RollbackStep {
                element: "CPU Intel PL1/PL2".into(),
                ok: false,
                detail: "BootId d'écriture Intel PL absent : restauration aveugle refusée (redémarrez le PC).".into(),
            });
        } else if bak.intel_pl_written_boot_id != cur_boot {
            bak.clear_intel_pl_origin();
            bak_dirty = true;
            steps.push(RollbackStep {
                element: "CPU Intel PL1/PL2".into(),
                ok: true,
                detail: "Aucune écriture MSR Intel dans ce démarrage (valeurs BIOS déjà rétablies au redémarrage).".into(),
            });
        } else if !bak.cpu_identity.is_empty() && bak.cpu_identity != cur_cpu {
            steps.push(RollbackStep {
                element: "CPU Intel PL1/PL2".into(),
                ok: false,
                detail: format!("Processeur différent de la sauvegarde ({} vs {cur_cpu}).", bak.cpu_identity),
            });
        } else {
            let r = cpu::intel_msr::restore_power_limits_raw(pl_orig.raw_msr_610);
            if r.is_ok() {
                bak.clear_intel_pl_origin();
                bak_dirty = true;
            }
            steps.push(RollbackStep {
                element: "CPU Intel PL1/PL2".into(),
                ok: r.is_ok(),
                detail: r.unwrap_or_else(|e| format!("Échec restauration Intel PL1/PL2 : {e}")),
            });
        }
    }

    // 3bis. GPU NVIDIA géré côté machine (NVML exige admin/SYSTEM)
    if bak.modified_gpu_vendor == "nvidia" && !bak.modified_gpu_pnp_id.is_empty() {
        let res = gpu::nvml::reset_to_factory_verified_for_pnp(Some(&bak.modified_gpu_pnp_id));
        if res.verified {
            bak.clear_gpu_modified();
            bak_dirty = true;
        }
        steps.push(RollbackStep {
            element: "GPU NVIDIA (géré par PeriphHub)".into(),
            ok: res.verified,
            detail: res.detail,
        });
    }

    // 4. USB EPM depuis sauvegarde d'origine
    if !bak.usb_epm.is_empty() {
        let pairs: Vec<(String, u32)> = bak
            .usb_epm
            .iter()
            .map(|e| (e.reg_path.clone(), e.original_value))
            .collect();
        let r = win::usb_net::restore_usb_epm_values(&pairs);
        steps.push(RollbackStep {
            element: "Veille USB souris/clavier".into(),
            ok: r.is_ok(),
            detail: match r {
                Ok((n, 0)) => format!("{n}/{} clé(s) USB restaurées depuis la sauvegarde.", pairs.len()),
                Ok((n, skip)) => format!("{n} clé(s) USB restaurées ({skip} protégée(s) SYSTEM ou périphérique débranché)."),
                Err(e) => format!("Échec restauration USB : {e}"),
            },
        });
    }

    if bak_dirty {
        let _ = bak.save_atomic(&bp);
    }

    let ok = steps.iter().all(|s| s.ok);
    RollbackReport { ok, steps }
}

/// Rollback 1 clic — volet session interactive utilisateur (ADLX AMD ciblé PnP, souris, écrans Hz/FreeSync).
/// Correctifs I1 / I10 / N6 :
/// - Cible le `pnp_id` exact enregistré ; efface le marqueur de prise en charge après remise usine vérifiée.
pub fn run_rollback_user_session() -> RollbackReport {
    let mut steps = Vec::new();
    let _gpu_lock = match win::GpuSessionLock::acquire(10_000) {
        Ok(l) => l,
        Err(e) => {
            steps.push(RollbackStep {
                element: "Verrou session GPU".into(),
                ok: false,
                detail: format!("Rollback session interrompu : {e}"),
            });
            return RollbackReport { ok: false, steps };
        }
    };
    let bp = win::user_backup_path();
    let mut bak = match OriginalBackup::load_strict(&bp) {
        Ok(Some(b)) => b,
        Ok(None) => OriginalBackup::default(),
        Err(e) => {
            steps.push(RollbackStep {
                element: "Sauvegarde session utilisateur".into(),
                ok: false,
                detail: format!("Sauvegarde utilisateur illisible (fail-closed) : {e}"),
            });
            return RollbackReport { ok: false, steps };
        }
    };
    let mut bak_dirty = false;

    // 1. GPU AMD uniquement si PeriphHub a effectivement modifié CE PnP ID exact
    if bak.modified_gpu_vendor == "amd" && !bak.modified_gpu_pnp_id.is_empty() {
        let res = gpu::reset_factory_verified_for_pnp(gpu::GpuVendor::Amd, Some(&bak.modified_gpu_pnp_id));
        if res.verified {
            bak.clear_gpu_modified();
            bak_dirty = true;
        }
        steps.push(RollbackStep {
            element: "GPU AMD (géré par PeriphHub)".into(),
            ok: res.verified,
            detail: res.detail,
        });
    } else {
        steps.push(RollbackStep {
            element: "GPU AMD".into(),
            ok: true,
            detail: "Aucun profil GPU AMD modifié par PeriphHub (réglages existants préservés).".into(),
        });
    }

    // 2. Accélération souris
    if let Some(ma) = &bak.mouse_accel {
        let r = win::usb_net::set_mouse_accel(ma);
        steps.push(RollbackStep {
            element: "Accélération souris".into(),
            ok: r.is_ok(),
            detail: r.map(|_| "Réglage d'origine restauré.".into()).unwrap_or_else(|e| e),
        });
    }

    // 3. Écrans (Hz + FreeSync)
    for d in &bak.displays {
        let r = win::display::set_display_refresh_hz(&d.device_name, d.refresh_hz, true);
        steps.push(RollbackStep {
            element: format!("Écran {} ({} Hz)", d.monitor_name, d.refresh_hz),
            ok: r.is_ok(),
            detail: r
                .map(|hz| format!("Fréquence restaurée à {hz} Hz."))
                .unwrap_or_else(|e| format!("Échec restauration fréquence : {e}")),
        });
        if let Some(fs_orig) = d.freesync_enabled {
            let rf = gpu::adlx::set_freesync(&d.monitor_name, fs_orig);
            steps.push(RollbackStep {
                element: format!("FreeSync {}", d.monitor_name),
                ok: rf.is_ok(),
                detail: rf.unwrap_or_else(|e| e),
            });
        }
    }

    if bak_dirty {
        let _ = bak.save_atomic(&bp);
    }

    let ud = win::user_state_path();
    if ud.exists() {
        if let Ok(mut st) = TuneState::load(&ud) {
            st.cpu_enabled = false;
            st.gpu_enabled = false;
            st.boot_autorise_gpu = false;
            let _ = st.save_atomic(&ud);
        }
    }

    let ok = steps.iter().all(|s| s.ok);
    RollbackReport { ok, steps }
}

pub fn run_rollback_all() -> RollbackReport {
    let mut steps = Vec::new();
    if win::is_admin() {
        steps.extend(run_rollback_machine().steps);
    }
    steps.extend(run_rollback_user_session().steps);
    let ok = steps.iter().all(|s| s.ok);
    RollbackReport { ok, steps }
}

/// Nettoyage complet lors de la désinstallation du service (I2 / N5) :
/// N'efface `state.json` et `backup-machine.json` QUE si le rollback machine a entièrement réussi ;
/// en cas d'échec, conserve l'état de reprise et renvoie `ok = false`.
pub fn run_uninstall_cleanup() -> RollbackReport {
    let mut rep = run_rollback_machine();
    if !rep.ok {
        rep.steps.push(RollbackStep {
            element: "Conservation état de reprise".into(),
            ok: false,
            detail: "state.json et backup-machine.json conservés car le rollback machine est incomplet.".into(),
        });
        return rep;
    }
    if win::is_admin() {
        for (label, path) in [
            ("Nettoyage state.json", win::state_path()),
            ("Nettoyage backup-machine.json", win::machine_backup_path()),
            ("Nettoyage .whea-pending", win::program_data_dir().join(".whea-pending")),
        ] {
            if path.exists() {
                match std::fs::remove_file(&path) {
                    Ok(()) => rep.steps.push(RollbackStep {
                        element: label.into(),
                        ok: true,
                        detail: "Supprimé proprement.".into(),
                    }),
                    Err(e) => {
                        rep.ok = false;
                        rep.steps.push(RollbackStep {
                            element: label.into(),
                            ok: false,
                            detail: format!("Impossible de supprimer {} : {e}", path.display()),
                        });
                    }
                }
            }
        }
    }
    rep.ok = rep.steps.iter().all(|s| s.ok);
    rep
}

#[derive(Debug, Clone, Serialize)]
pub struct QualificationReport {
    pub generated_at: String,
    pub board_name: String,
    pub bios_version: String,
    pub cpu: cpu::CpuSnapshot,
    pub gpus: Vec<gpu::GpuSnapshot>,
    pub primary_gpu_metrics: Option<gpu::GpuMetrics>,
    pub pawnio_installed: bool,
    pub pawnio_version: Option<String>,
    pub external_tuning_conflicts: Vec<String>,
}

/// Rapport de qualification matériel 100 % lecture seule (zéro écriture, anonymisé, prêt à partager).
pub fn run_qualification_report() -> QualificationReport {
    let gpus = gpu::detect_all_gpus();
    let best_vendor = gpus.iter().max_by_key(|g| g.total_vram_mb).map(|g| g.vendor);
    let primary_gpu_metrics = gpu::read_metrics_for(best_vendor).ok();
    let pv = win::usb_net::read_pawnio_version().unwrap_or_default();
    let pawnio_installed = !pv.is_empty();
    let pawnio_version = pawnio_installed.then_some(pv);
    QualificationReport {
        generated_at: format_utc(win::now_unix_utc()),
        board_name: win::read_board_name(),
        bios_version: win::read_bios_version(),
        cpu: cpu::detect_cpu_snapshot(),
        gpus,
        primary_gpu_metrics,
        pawnio_installed,
        pawnio_version,
        external_tuning_conflicts: {
            let mut cats: Vec<String> = win::usb_net::detect_external_tuning_conflicts()
                .iter()
                .map(|c| win::usb_net::categorize_external_conflict(c).to_string())
                .collect();
            cats.sort();
            cats.dedup();
            cats
        },
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SoftGpuQualifyResult {
    pub ok: bool,
    pub vendor: String,
    pub gpu_name: String,
    pub pnp_id: String,
    pub apply_step: String,
    pub reset_verified: bool,
    pub reset_detail: String,
}

/// Micro-test de qualification GPU ultra-doux et réversible (Power Limit -5 % / 95 %, relecture, puis remise usine vérifiée).
/// N'applique aucun overclocking et ne persiste rien dans `state.json`.
pub fn run_soft_gpu_qualification() -> Result<SoftGpuQualifyResult, String> {
    let conflicts = win::usb_net::detect_external_tuning_conflicts();
    if !conflicts.is_empty() {
        return Err(format!(
            "Test GPU doux refusé : outil d'optimisation externe détecté ({}).",
            conflicts.join(", ")
        ));
    }
    let gpus = gpu::detect_all_gpus();
    let target_gpu = gpus
        .iter()
        .max_by_key(|g| g.total_vram_mb)
        .ok_or_else(|| "Aucun GPU dédié AMD ou NVIDIA détecté.".to_string())?;

    match target_gpu.vendor {
        gpu::GpuVendor::Nvidia => {
            if !win::is_admin() {
                return Err("Droits administrateur requis pour --qualify-gpu-soft sur GPU NVIDIA (NVML).".into());
            }
            let soft = tune_core::bounds::NvidiaGpuTarget {
                power_limit_pct: 95,
                core_clock_offset_mhz: 0,
                max_locked_clock_mhz: None,
            };
            let apply_step = match gpu::nvml::apply_nvidia_target_for_pnp_with_override(
                &soft,
                Some(&target_gpu.pnp_id),
                true,
            ) {
                Ok((msg, _)) => msg,
                Err(e) => return Err(format!("Échec étape 1 (Power Limit 95 %) : {e}")),
            };
            let reset = gpu::nvml::reset_to_factory_verified_for_pnp_with_override(
                Some(&target_gpu.pnp_id),
                true,
            );
            let res = SoftGpuQualifyResult {
                ok: reset.verified,
                vendor: "nvidia".into(),
                gpu_name: target_gpu.name.clone(),
                pnp_id: target_gpu.pnp_id.clone(),
                apply_step,
                reset_verified: reset.verified,
                reset_detail: reset.detail,
            };
            let dir = win::program_data_dir();
            if win::acl::harden_directory_acl(&dir).is_ok() && win::acl::verify_safe_privileged_dir(&dir).is_ok() {
                if let Ok(bytes) = serde_json::to_vec_pretty(&res) {
                    let _ = tune_core::state::write_atomic(&dir.join("last-qualify-gpu.json"), &bytes);
                }
            }
            Ok(res)
        }
        gpu::GpuVendor::Amd => {
            let _gpu_lock = win::GpuSessionLock::acquire(10_000)?;
            let live_snap = gpu::adlx::read_amd_gpu_for_pnp(Some(&target_gpu.pnp_id))?;
            if live_snap.is_at_factory != Some(true) {
                return Err(
                    "Test GPU doux annulé : un réglage GPU AMD personnalisé est déjà actif (IsAtFactory != true). Remettez le GPU aux valeurs d'usine manuellement si vous souhaitez lancer la qualification afin de ne jamais effacer un OC existant."
                        .into(),
                );
            }
            if live_snap.amd_ranges.is_none() {
                return Err("Plages matérielles ADLX illisibles : test GPU doux annulé en fail-closed.".into());
            }
            let soft = tune_core::bounds::AmdGpuTarget {
                voltage_offset_mv: 0,
                power_limit_pct: -5,
                freq_offset_mhz: 0,
                vram_mhz: None,
            };
            let apply_step = match gpu::adlx::apply_amd_target_for_pnp_with_override(
                &soft,
                Some(&target_gpu.pnp_id),
                true,
            ) {
                Ok((msg, _)) => msg,
                Err(e) => return Err(format!("Échec étape 1 (Power Limit -5 %) : {e}")),
            };
            let reset = gpu::adlx::reset_to_factory_verified_for_pnp(Some(&target_gpu.pnp_id));
            Ok(SoftGpuQualifyResult {
                ok: reset.verified,
                vendor: "amd".into(),
                gpu_name: target_gpu.name.clone(),
                pnp_id: target_gpu.pnp_id.clone(),
                apply_step,
                reset_verified: reset.verified,
                reset_detail: reset.detail,
            })
        }
        gpu::GpuVendor::Intel => Err("Qualification écriture Intel Arc IGCL non encore implémentée.".into()),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SoftCpuQualifyResult {
    pub ok: bool,
    pub vendor: String,
    pub cpu_name: String,
    pub physical_cores: u32,
    pub apply_step: String,
    pub restore_verified: bool,
    pub restore_detail: String,
}

/// Micro-test de qualification CPU ultra-doux et réversible (zéro persistance dans `state.json`).
/// - Intel : PL1 - 10 W (plus frais) -> relecture MSR 0x610 -> restauration exacte `raw_msr_610` vérifiée.
/// - AMD Zen 4 / Zen 5 (6/8/16 cœurs) : CO -5 sur tous les cœurs -> relecture -> restauration BIOS exacte vérifiée.
///
/// Refuse immédiatement si un outil de tuning externe (conflit) est actif.
pub fn run_soft_cpu_qualification() -> Result<SoftCpuQualifyResult, String> {
    if !win::is_admin() {
        return Err("Droits administrateur (UAC) requis pour --qualify-cpu-soft.".into());
    }
    let _lock = win::StateLock::acquire(10_000)?;
    let conflicts = win::usb_net::detect_external_tuning_conflicts();
    if !conflicts.is_empty() {
        return Err(format!(
            "Test CPU doux refusé : outil d'optimisation externe détecté ({}).",
            conflicts.join(", ")
        ));
    }
    let snap = cpu::detect_cpu_snapshot();
    match snap.vendor {
        cpu::CpuVendor::Intel => {
            let (origin, locked, _) = cpu::intel_msr::read_intel_pl_origin()?;
            if locked {
                return Err("MSR 0x610 verrouillé par le BIOS (Lock = 1) : test d'écriture impossible.".into());
            }
            if origin.pl1_watts < 30 {
                return Err(format!(
                    "PL1 d'origine ({} W) trop bas pour le micro-test -10 W.",
                    origin.pl1_watts
                ));
            }
            let soft_pl1 = (origin.pl1_watts - 10).max(tune_core::bounds::INTEL_MIN_POWER_LIMIT_W);
            let soft_pl2 = origin.pl2_watts.max(soft_pl1);
            let soft = tune_core::bounds::IntelPlTarget {
                pl1_watts: soft_pl1,
                pl2_watts: soft_pl2,
            };
            let (apply_step, _) =
                cpu::intel_msr::apply_power_limits_with_override(&soft, Some(&origin), true)?;
            let restore = cpu::intel_msr::restore_power_limits_raw_with_override(origin.raw_msr_610, true);
            let (restore_verified, restore_detail) = match restore {
                Ok(m) => (true, m),
                Err(e) => (false, e),
            };
            let res = SoftCpuQualifyResult {
                ok: restore_verified,
                vendor: "intel".into(),
                cpu_name: snap.name,
                physical_cores: snap.physical_cores,
                apply_step,
                restore_verified,
                restore_detail,
            };
            let dir = win::program_data_dir();
            if win::acl::harden_directory_acl(&dir).is_ok() && win::acl::verify_safe_privileged_dir(&dir).is_ok() {
                if let Ok(bytes) = serde_json::to_vec_pretty(&res) {
                    let _ = tune_core::state::write_atomic(&dir.join("last-qualify-cpu.json"), &bytes);
                }
            }
            Ok(res)
        }
        cpu::CpuVendor::Amd => {
            let orig = cpu::amd_smu::read_current_co_offsets()?;
            if orig.is_empty() {
                return Err("Aucun cœur AMD détecté pour la lecture CO.".into());
            }
            if orig.iter().any(|&v| v <= -45) {
                return Err("Offset CO BIOS déjà <= -45 : micro-test -5 annulé par sécurité.".into());
            }
            let soft_vals: Vec<i32> = orig.iter().map(|&v| (v - 5).max(tune_core::bounds::AMD_CO_MIN)).collect();
            let soft_target = tune_core::bounds::AmdCoTarget { per_core: soft_vals };
            let (apply_step, _) = cpu::amd_smu::apply_co_offsets_with_override(&soft_target, true)?;
            let restore_target = tune_core::bounds::AmdCoTarget { per_core: orig };
            let restore = cpu::amd_smu::apply_co_offsets_with_override(&restore_target, true);
            let (restore_verified, restore_detail) = match restore {
                Ok((m, _)) => (true, m),
                Err(e) => (false, e),
            };
            let res = SoftCpuQualifyResult {
                ok: restore_verified,
                vendor: "amd".into(),
                cpu_name: snap.name,
                physical_cores: snap.physical_cores,
                apply_step,
                restore_verified,
                restore_detail,
            };
            let dir = win::program_data_dir();
            if win::acl::harden_directory_acl(&dir).is_ok() && win::acl::verify_safe_privileged_dir(&dir).is_ok() {
                if let Ok(bytes) = serde_json::to_vec_pretty(&res) {
                    let _ = tune_core::state::write_atomic(&dir.join("last-qualify-cpu.json"), &bytes);
                }
            }
            Ok(res)
        }
        cpu::CpuVendor::Other => Err("Architecture CPU non prise en charge pour la qualification douce.".into()),
    }
}
