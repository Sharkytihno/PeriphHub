//! Machine à états du Watchdog anti-boucle v2.2 (100 % pure & testable sans matériel).
//!
//! Correctifs v2.2 (relectures croisées GPT & Claude) :
//! - Vérification obligatoire du consentement légal versionné au boot (révocation = blocage immédiat).
//! - Acquittements & dates de validation STRICTEMENT SÉPARÉS CPU vs GPU (I5).
//! - Vérification d'arrêt propre (`1074`/`6006`/`13`) systématique même si la session précédente était stable (I6).
//! - Contrôle identité matérielle (`gpu_pnp_id`, `cpu_identity`) : changement de GPU/CPU désactive la cible (I10).
//! - Filtrage strict TDR : `Display` provider sur `4101`, `LiveKernelEvent` P1 ∈ {141, 117} uniquement (I7).
//! - `gpu_enabled == false` au logon -> `NoProfileConfigured` (jamais d'écrasement d'Adrenalin, I9).

use crate::state::{GpuProfileTarget, TuneState, WatchdogAlert};
use crate::time::{format_utc, max_timestamp};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WinEvent {
    pub event_id: u32,
    pub provider: String,
    pub time_utc: i64,
    pub message: String,
    pub bugcheck_code: Option<u32>,
}

/// Source de journaux Windows injectable (fail-closed : toute erreur / troncature retourne `Err`).
pub trait EventLogSource {
    fn query_system_events(&self, since_utc: i64, event_ids: &[u32]) -> Result<Vec<WinEvent>, String>;
    /// UUID uniques `ReportId` des événements WER `Application/1001` `LiveKernelEvent` **strictement TDR GPU (P1 ∈ {141, 117})**.
    fn query_wer_gpu_tdr_report_ids(&self) -> Result<Vec<String>, String>;
    /// Fichiers récents dans le dossier STRICT `C:\Windows\LiveKernelReports\WATCHDOG\`.
    fn list_watchdog_dumps_since(&self, since_utc: i64) -> Result<Vec<String>, String>;
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SystemVersions {
    pub boot_id: String,
    pub bios_version: String,
    pub pawnio_version: String,
    pub cpu_identity: String,
    pub gpu_driver_version: String,
    pub gpu_pnp_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootDecision {
    pub apply_cpu: bool,
    pub allow_gpu_for_boot: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogonGpuDecision {
    Apply(GpuProfileTarget),
    NoProfileConfigured,
    ForceFactoryReset {
        reason: String,
        exit_code: i32,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RearmTarget {
    All,
    Cpu,
    Gpu,
}

/// Codes LiveKernelEvent correspondant réellement à un TDR / timeout moteur GPU (I7).
/// Exclut explicitement `15e` (NDIS réseau), `193`, `1a8`, `1b8`, etc.
pub fn is_gpu_tdr_code(p1: &str) -> bool {
    let clean = p1.trim().trim_start_matches("0x").trim_start_matches("0X");
    clean.eq_ignore_ascii_case("141") || clean.eq_ignore_ascii_case("117")
}

/// Extrait l'UUID `ReportId` / `ID de rapport` d'un texte WER uniquement si c'est un `LiveKernelEvent` TDR GPU (P1 ∈ {141, 117}).
pub fn extract_wer_gpu_tdr_uuid(message: &str) -> Option<String> {
    if !message.contains("LiveKernelEvent") {
        return None;
    }
    let lower = message.to_ascii_lowercase();
    // Vérifie présence P1 = 141 ou 117 dans le texte (ex. "P1 : 141" ou "P1: 117")
    let has_tdr_p1 = lower.lines().any(|line| {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("p1") {
            let rest = rest.trim_start();
            if let Some(after_colon) = rest.strip_prefix(':') {
                return is_gpu_tdr_code(after_colon.trim());
            }
        }
        false
    });
    if !has_tdr_p1 {
        return None;
    }
    for needle in ["id de rapport", "report id"] {
        if let Some(pos) = lower.find(needle) {
            let after = &message[pos + needle.len()..];
            if let Some(colon) = after.find(':') {
                let candidate = after[colon + 1..].trim_start();
                let token: String = candidate.chars().take(36).collect();
                if is_valid_uuid(&token) {
                    return Some(token.to_ascii_lowercase());
                }
            }
        }
    }
    None
}

pub fn is_valid_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (i, &c) in b.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if c != b'-' {
                return false;
            }
        } else if !c.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn is_clean_shutdown_provider(p: &str) -> bool {
    matches!(p, "User32" | "EventLog" | "Microsoft-Windows-Kernel-General")
}

fn is_system_incident_provider(p: &str) -> bool {
    matches!(
        p,
        "Microsoft-Windows-Kernel-Power"
            | "Microsoft-Windows-WER-SystemErrorReporting"
            | "Microsoft-Windows-WHEA-Logger"
    )
}

fn is_dirty_shutdown_provider(p: &str) -> bool {
    is_system_incident_provider(p) || p == "EventLog"
}

/// Vérifie qu'un `BootId` est exploitable et déterministe (jamais vide ni `"reg:unknown"`).
pub fn is_valid_boot_id(id: &str) -> bool {
    !id.is_empty() && id != "reg:unknown"
}

pub fn evaluate_boot(
    state: &mut TuneState,
    versions: &SystemVersions,
    logs: &dyn EventLogSource,
    now_utc: i64,
) -> BootDecision {
    let mut notes = Vec::new();
    let now_iso = format_utc(now_utc);

    // -1. Contrôle BootId déterministe (N7 : un BootId absent ou "reg:unknown" interdit toute persistance en fail-closed !)
    if !is_valid_boot_id(&versions.boot_id) {
        let reason = format!("BootId système indéterminé ('{}') : persistance bloquée en fail-closed", versions.boot_id);
        if state.cpu_enabled {
            state.desactive_cpu = true;
            state.motif_cpu = reason.clone();
        }
        if state.gpu_enabled {
            state.desactive_gpu = true;
            state.motif_gpu = reason.clone();
        }
        state.boot_autorise_gpu = false;
        notes.push(reason.clone());
        state.alert_banner = Some(WatchdogAlert {
            at: now_iso,
            scope: "both".into(),
            reason,
            factory_reset_verified: None,
        });
        return BootDecision {
            apply_cpu: false,
            allow_gpu_for_boot: false,
            notes,
        };
    }

    // 0. Contrôle obligatoire du consentement légal versionné (révocation = blocage immédiat !)
    if state.cpu_enabled && state.disclaimer.require_tier3().is_err() {
        state.desactive_cpu = true;
        state.motif_cpu = "consentement légal Palier 3 révoqué ou expiré".into();
        notes.push(state.motif_cpu.clone());
    }
    if state.gpu_enabled && state.disclaimer.require_tier2().is_err() {
        state.desactive_gpu = true;
        state.motif_gpu = "consentement légal Palier 2 révoqué ou expiré".into();
        notes.push(state.motif_gpu.clone());
    }

    // 1. Contrôle identité matérielle + versions (I10)
    let bios_changed = !state.bios_version.is_empty() && state.bios_version != versions.bios_version;
    let pawnio_changed = state.cpu_enabled
        && !state.pawnio_version.is_empty()
        && state.pawnio_version != versions.pawnio_version;
    let cpu_changed = state.cpu_enabled
        && !state.cpu_identity.is_empty()
        && state.cpu_identity != versions.cpu_identity;
    if bios_changed || pawnio_changed || cpu_changed {
        let reason = format!(
            "matériel ou firmware changé (BIOS {}->{}, PawnIO {}->{}, CPU {}->{})",
            state.bios_version, versions.bios_version,
            state.pawnio_version, versions.pawnio_version,
            state.cpu_identity, versions.cpu_identity
        );
        if state.cpu_enabled {
            state.desactive_cpu = true;
            state.motif_cpu = reason.clone();
        }
        if bios_changed && state.gpu_enabled {
            state.desactive_gpu = true;
            state.motif_gpu = reason.clone();
        }
        notes.push(reason);
    }

    let gpu_drv_changed = state.gpu_enabled
        && !state.gpu_driver_version.is_empty()
        && state.gpu_driver_version != versions.gpu_driver_version;
    let gpu_hw_changed = state.gpu_enabled
        && !state.gpu_pnp_id.is_empty()
        && !versions.gpu_pnp_id.is_empty()
        && !state.gpu_pnp_id.eq_ignore_ascii_case(&versions.gpu_pnp_id);
    if gpu_drv_changed || gpu_hw_changed {
        let reason = format!(
            "GPU ou pilote changé (pilote {}->{}, PnP {}->{}) : réarmement GPU requis (CPU conservé)",
            state.gpu_driver_version, versions.gpu_driver_version,
            state.gpu_pnp_id, versions.gpu_pnp_id
        );
        state.desactive_gpu = true;
        state.motif_gpu = reason.clone();
        notes.push(reason);
    }

    // Bornes temporelles STRICTEMENT SÉPARÉES CPU vs GPU (I5)
    let since_cpu = max_timestamp(
        &[
            &state.derniere_application_cpu,
            &state.acquitte_jusqua_cpu,
            &state.date_validation_cpu,
        ],
        now_utc - 3600,
    );
    let since_gpu = max_timestamp(
        &[
            &state.derniere_application_gpu,
            &state.last_boot_gpu_allowed_at,
            &state.acquitte_jusqua_gpu,
            &state.date_validation_gpu,
        ],
        now_utc - 3600,
    );

    // 2. Contrôle arrêt propre de la session précédente (I6 : couvre aussi les sessions déjà marquées stables !)
    if state.cpu_enabled && state.applications_cpu > 0 && !state.desactive_cpu {
        match (
            logs.query_system_events(since_cpu, &[1074, 6006, 13]),
            logs.query_system_events(since_cpu, &[41, 6008, 1001, 18, 19]),
        ) {
            (Ok(clean), Ok(bad)) => {
                let clean_cnt = clean.iter().filter(|e| is_clean_shutdown_provider(&e.provider)).count();
                let bad_cnt = bad.iter().filter(|e| is_dirty_shutdown_provider(&e.provider)).count();
                if bad_cnt > 0 {
                    let reason = format!("incident arrêt/matériel sur la session précédente (bad={bad_cnt}, clean={clean_cnt})");
                    state.desactive_cpu = true;
                    state.motif_cpu = reason.clone();
                    if state.gpu_enabled {
                        state.desactive_gpu = true;
                        state.motif_gpu = reason.clone();
                    }
                    notes.push(reason);
                } else if !state.session_stable_cpu && clean_cnt > 0 {
                    notes.push(format!(
                        "Session précédente arrêtée proprement avant 10 min ({clean_cnt} evt arrêt propre, 0 incident) : profil maintenu."
                    ));
                } else if clean_cnt == 0 {
                    // Aucun événement d'arrêt propre depuis la dernière application -> coupure brutale / course KP41 (I6)
                    let reason = "aucun événement d'arrêt propre (1074/6006/13) détecté depuis la dernière application CPU".into();
                    state.desactive_cpu = true;
                    state.motif_cpu = reason;
                    if state.gpu_enabled {
                        state.desactive_gpu = true;
                        state.motif_gpu = state.motif_cpu.clone();
                    }
                    notes.push(state.motif_cpu.clone());
                }
            }
            (Err(e), _) | (_, Err(e)) => {
                let reason = format!("erreur lecture journaux session précédente (fail-closed) : {e}");
                state.desactive_cpu = true;
                state.motif_cpu = reason.clone();
                if state.gpu_enabled {
                    state.desactive_gpu = true;
                    state.motif_gpu = reason.clone();
                }
                notes.push(reason);
            }
        }
    }

    // 2bis. Contrôle arrêt propre côté GPU seul (N7 : couvre aussi les courses KP41 sans profil CPU actif)
    if state.gpu_enabled && state.applications_gpu > 0 && !state.desactive_gpu {
        match (
            logs.query_system_events(since_gpu, &[1074, 6006, 13]),
            logs.query_system_events(since_gpu, &[41, 6008, 1001]),
        ) {
            (Ok(clean), Ok(bad)) => {
                let clean_cnt = clean.iter().filter(|e| is_clean_shutdown_provider(&e.provider)).count();
                let bad_cnt = bad.iter().filter(|e| is_dirty_shutdown_provider(&e.provider)).count();
                if bad_cnt > 0 || clean_cnt == 0 {
                    let reason = if bad_cnt > 0 {
                        format!("incident d'arrêt sur la session GPU précédente (bad={bad_cnt}, clean={clean_cnt})")
                    } else {
                        "aucun événement d'arrêt propre (1074/6006/13) détecté depuis la dernière application GPU".into()
                    };
                    state.desactive_gpu = true;
                    state.motif_gpu = reason.clone();
                    notes.push(reason);
                }
            }
            (Err(e), _) | (_, Err(e)) => {
                let reason = format!("erreur lecture journaux session GPU précédente (fail-closed) : {e}");
                state.desactive_gpu = true;
                state.motif_gpu = reason.clone();
                notes.push(reason);
            }
        }
    }

    // 3. Incidents système graves (KP41, BugCheck 1001, WHEA 18/19) — évalués sur les fenêtres séparées CPU et GPU (I5)
    if state.cpu_enabled && !state.desactive_cpu {
        match logs.query_system_events(since_cpu, &[41, 1001, 18, 19]) {
            Err(e) => {
                state.desactive_cpu = true;
                state.motif_cpu = format!("erreur lecture journal Système CPU (fail-closed) : {e}");
                notes.push(state.motif_cpu.clone());
            }
            Ok(evts) => {
                let bad: Vec<&WinEvent> = evts.iter().filter(|e| is_system_incident_provider(&e.provider)).collect();
                if !bad.is_empty() {
                    let summary: Vec<String> = bad.iter().take(3)
                        .map(|e| format!("{} {} ({})", format_utc(e.time_utc), e.provider, e.event_id))
                        .collect();
                    state.desactive_cpu = true;
                    state.motif_cpu = format!("incident système détecté : {}", summary.join(" | "));
                    notes.push(state.motif_cpu.clone());
                }
            }
        }
    }
    if state.gpu_enabled && !state.desactive_gpu {
        match logs.query_system_events(since_gpu, &[41, 1001]) {
            Err(e) => {
                state.desactive_gpu = true;
                state.motif_gpu = format!("erreur lecture journal Système GPU (fail-closed) : {e}");
                notes.push(state.motif_gpu.clone());
            }
            Ok(evts) => {
                let bad: Vec<&WinEvent> = evts.iter().filter(|e| is_system_incident_provider(&e.provider)).collect();
                if !bad.is_empty() {
                    let summary: Vec<String> = bad.iter().take(3)
                        .map(|e| format!("{} {} ({})", format_utc(e.time_utc), e.provider, e.event_id))
                        .collect();
                    state.desactive_gpu = true;
                    state.motif_gpu = format!("incident système détecté : {}", summary.join(" | "));
                    notes.push(state.motif_gpu.clone());
                }
            }
        }
    }

    // 4. Contrôle TDR GPU strict (Display 4101 provider=Display + dossier WATCHDOG\ + nouveaux UUID WER P1∈{141,117})
    if state.gpu_enabled && !state.desactive_gpu {
        let d4101 = logs.query_system_events(since_gpu, &[4101]);
        let wer = logs.query_wer_gpu_tdr_report_ids();
        let dumps = logs.list_watchdog_dumps_since(since_gpu);
        match (d4101, wer, dumps) {
            (Ok(ev4101), Ok(wer_ids), Ok(new_dumps)) => {
                let disp_4101 = ev4101
                    .iter()
                    .filter(|e| e.event_id == 4101 && e.provider.eq_ignore_ascii_case("Display"))
                    .count();
                let ref_set: BTreeSet<&str> = state.livekernelevent_report_ids.iter().map(|s| s.as_str()).collect();
                let new_wer = wer_ids.iter().filter(|id| !ref_set.contains(id.as_str())).count();
                if disp_4101 > 0 || !new_dumps.is_empty() || new_wer > 0 {
                    let reason = format!(
                        "incident GPU/TDR détecté (Display4101={disp_4101}, WatchdogDumps={}, NewWerTdrIds={new_wer}) — CPU conservé",
                        new_dumps.len()
                    );
                    state.desactive_gpu = true;
                    state.motif_gpu = reason.clone();
                    notes.push(reason);
                }
            }
            (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
                state.desactive_gpu = true;
                state.motif_gpu = format!("erreur lecture journaux GPU/WER (fail-closed) : {e}");
                notes.push(state.motif_gpu.clone());
            }
        }
    }

    // 5. Décision boot courante
    state.boot_id = versions.boot_id.clone();
    let allow_gpu = state.gpu_enabled && !state.desactive_gpu && state.gpu_target.is_some();
    let apply_cpu = state.cpu_enabled && !state.desactive_cpu && state.cpu_target.is_some();
    state.boot_autorise_gpu = allow_gpu;
    if allow_gpu {
        state.last_boot_gpu_allowed_at = now_iso.clone();
    }

    let cpu_blocked = state.cpu_enabled && state.desactive_cpu;
    let gpu_blocked = state.gpu_enabled && state.desactive_gpu;
    state.alert_banner = match (cpu_blocked, gpu_blocked) {
        (true, true) => Some(WatchdogAlert {
            at: now_iso,
            scope: "both".into(),
            reason: format!("CPU : {} | GPU : {}", state.motif_cpu, state.motif_gpu),
            factory_reset_verified: None,
        }),
        (true, false) => Some(WatchdogAlert {
            at: now_iso,
            scope: "cpu".into(),
            reason: state.motif_cpu.clone(),
            factory_reset_verified: None,
        }),
        (false, true) => Some(WatchdogAlert {
            at: now_iso,
            scope: "gpu".into(),
            reason: state.motif_gpu.clone(),
            factory_reset_verified: None,
        }),
        (false, false) => None,
    };

    BootDecision {
        apply_cpu,
        allow_gpu_for_boot: allow_gpu,
        notes,
    }
}

/// Évalue la décision GPU au logon.
/// Correctif I9 : si `gpu_enabled == false`, renvoie `NoProfileConfigured` (n'écrase JAMAIS les réglages Adrenalin).
pub fn evaluate_logon_gpu(
    state: &TuneState,
    current_boot_id: &str,
    current_gpu_driver: &str,
    current_gpu_pnp_id: &str,
) -> LogonGpuDecision {
    if !state.gpu_enabled {
        return LogonGpuDecision::NoProfileConfigured;
    }
    if !is_valid_boot_id(current_boot_id) || !is_valid_boot_id(&state.boot_id) {
        return LogonGpuDecision::ForceFactoryReset {
            reason: format!(
                "BootId système indéterminé au logon (état='{}', courant='{current_boot_id}') : refus fail-closed",
                state.boot_id
            ),
            exit_code: 2,
        };
    }
    if state.boot_id != current_boot_id {
        return LogonGpuDecision::ForceFactoryReset {
            reason: format!(
                "synchronisation watchdog boot manquante (attendu {current_boot_id}, trouvé {})",
                state.boot_id
            ),
            exit_code: 2,
        };
    }
    if state.desactive_gpu || !state.boot_autorise_gpu {
        return LogonGpuDecision::ForceFactoryReset {
            reason: format!("GPU désactivé par le watchdog ({})", state.motif_gpu),
            exit_code: 0,
        };
    }
    if !state.gpu_driver_version.is_empty() && state.gpu_driver_version != current_gpu_driver {
        return LogonGpuDecision::ForceFactoryReset {
            reason: format!(
                "pilote GPU changé au logon ({} -> {current_gpu_driver})",
                state.gpu_driver_version
            ),
            exit_code: 0,
        };
    }
    if !state.gpu_pnp_id.is_empty()
        && !current_gpu_pnp_id.is_empty()
        && !state.gpu_pnp_id.eq_ignore_ascii_case(current_gpu_pnp_id)
    {
        return LogonGpuDecision::ForceFactoryReset {
            reason: format!(
                "adaptateur GPU changé ({} -> {current_gpu_pnp_id})",
                state.gpu_pnp_id
            ),
            exit_code: 0,
        };
    }
    if let Err(e) = state.disclaimer.require_tier2() {
        return LogonGpuDecision::ForceFactoryReset {
            reason: e,
            exit_code: 1,
        };
    }
    match &state.gpu_target {
        Some(target) => LogonGpuDecision::Apply(target.clone()),
        None => LogonGpuDecision::ForceFactoryReset {
            reason: "profil GPU absent dans state.json".into(),
            exit_code: 1,
        },
    }
}

/// Réarmement explicite strictement découplé (I5) :
/// - `RearmTarget::Cpu` met à jour uniquement `acquitte_jusqua_cpu`, `date_validation_cpu`, BIOS/PawnIO/CPU.
/// - `RearmTarget::Gpu` met à jour uniquement `acquitte_jusqua_gpu`, `date_validation_gpu`, pilote/PnP GPU et UUIDs WER TDR.
pub fn apply_rearm(
    state: &mut TuneState,
    target: RearmTarget,
    versions: &SystemVersions,
    current_wer_tdr_ids: Option<Vec<String>>,
    now_utc: i64,
) {
    let now_iso = format_utc(now_utc);

    if matches!(target, RearmTarget::All | RearmTarget::Cpu) {
        state.generation_cpu = state.generation_cpu.saturating_add(1);
        state.date_validation_cpu = now_iso.clone();
        state.acquitte_jusqua_cpu = now_iso.clone();
        state.bios_version = versions.bios_version.clone();
        state.pawnio_version = versions.pawnio_version.clone();
        state.cpu_identity = versions.cpu_identity.clone();
        state.desactive_cpu = false;
        state.motif_cpu.clear();
        state.session_stable_cpu = true;
    }
    if matches!(target, RearmTarget::All | RearmTarget::Gpu) {
        state.date_validation_gpu = now_iso.clone();
        state.acquitte_jusqua_gpu = now_iso;
        state.gpu_driver_version = versions.gpu_driver_version.clone();
        if !versions.gpu_pnp_id.is_empty() {
            state.gpu_pnp_id = versions.gpu_pnp_id.clone();
        }
        // Ne JAMAIS écraser les UUIDs de référence par une liste vide en cas d'échec de lecture WER
        if let Some(ids) = current_wer_tdr_ids {
            let uniq: BTreeSet<String> = ids
                .into_iter()
                .map(|s| s.to_ascii_lowercase())
                .filter(|s| is_valid_uuid(s))
                .collect();
            state.livekernelevent_report_ids = uniq.into_iter().collect();
        }
        state.desactive_gpu = false;
        state.motif_gpu.clear();
        state.boot_autorise_gpu = state.gpu_enabled && state.gpu_target.is_some();
    }

    if !(state.cpu_enabled && state.desactive_cpu) && !(state.gpu_enabled && state.desactive_gpu) {
        state.alert_banner = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounds::{AmdCoTarget, AmdGpuTarget};
    use crate::state::CpuProfileTarget;

    struct MockLogs {
        sys: Result<Vec<WinEvent>, String>,
        wer: Result<Vec<String>, String>,
        dumps: Result<Vec<String>, String>,
    }

    impl MockLogs {
        fn clean_with_shutdown(now: i64) -> Self {
            Self {
                sys: Ok(vec![WinEvent {
                    event_id: 1074,
                    provider: "User32".into(),
                    time_utc: now - 60,
                    message: "Arrêt propre".into(),
                    bugcheck_code: None,
                }]),
                wer: Ok(vec!["11111111-2222-3333-4444-555555555555".into()]),
                dumps: Ok(vec![]),
            }
        }
    }

    impl EventLogSource for MockLogs {
        fn query_system_events(&self, since_utc: i64, event_ids: &[u32]) -> Result<Vec<WinEvent>, String> {
            match &self.sys {
                Err(e) => Err(e.clone()),
                Ok(v) => Ok(v
                    .iter()
                    .filter(|e| e.time_utc >= since_utc && event_ids.contains(&e.event_id))
                    .cloned()
                    .collect()),
            }
        }
        fn query_wer_gpu_tdr_report_ids(&self) -> Result<Vec<String>, String> {
            self.wer.clone()
        }
        fn list_watchdog_dumps_since(&self, _since_utc: i64) -> Result<Vec<String>, String> {
            self.dumps.clone()
        }
    }

    fn base_state_and_vers() -> (TuneState, SystemVersions, i64) {
        let now = 1_796_294_400;
        let mut st = TuneState::default();
        st.disclaimer.accept_tier2(&format_utc(now - 7200), "S-1-5-21-1");
        st.disclaimer.accept_tier3(&format_utc(now - 7200), "S-1-5-21-1").unwrap();
        st.bios_version = "1.00".into();
        st.pawnio_version = "2.2.0".into();
        st.cpu_identity = "AMD Test CPU|8".into();
        st.gpu_driver_version = "30.0.1000.1".into();
        st.gpu_pnp_id = "PCI\\VEN_1002&DEV_0001".into();
        st.date_validation_cpu = format_utc(now - 3600);
        st.date_validation_gpu = format_utc(now - 3600);
        st.cpu_enabled = true;
        st.gpu_enabled = true;
        st.cpu_target = Some(CpuProfileTarget::AmdCo {
            target: AmdCoTarget { per_core: vec![-27; 8] },
            bios_default: vec![-15; 8],
        });
        st.gpu_target = Some(GpuProfileTarget::Amd(AmdGpuTarget {
            voltage_offset_mv: -80,
            power_limit_pct: -15,
            freq_offset_mhz: 0,
            vram_mhz: None,
        }));
        st.livekernelevent_report_ids = vec!["11111111-2222-3333-4444-555555555555".into()];

        let vers = SystemVersions {
            boot_id: "reg:100".into(),
            bios_version: "1.00".into(),
            pawnio_version: "2.2.0".into(),
            cpu_identity: "AMD Test CPU|8".into(),
            gpu_driver_version: "30.0.1000.1".into(),
            gpu_pnp_id: "PCI\\VEN_1002&DEV_0001".into(),
        };
        (st, vers, now)
    }

    #[test]
    fn revoked_disclaimer_blocks_boot_immediately() {
        let (mut st, vers, now) = base_state_and_vers();
        st.disclaimer.revoke_all();
        let d = evaluate_boot(&mut st, &vers, &MockLogs::clean_with_shutdown(now), now);
        assert!(!d.apply_cpu);
        assert!(!d.allow_gpu_for_boot);
    }

    #[test]
    fn gpu_rearm_does_not_mask_cpu_whea_i5() {
        let (mut st, vers, now) = base_state_and_vers();
        // Rearm GPU à now - 50, mais un WHEA CPU a eu lieu à now - 200 (> date_validation_cpu)
        apply_rearm(&mut st, RearmTarget::Gpu, &vers, Some(vec!["11111111-2222-3333-4444-555555555555".into()]), now - 50);
        let mut logs = MockLogs::clean_with_shutdown(now);
        logs.sys.as_mut().unwrap().push(WinEvent {
            event_id: 18,
            provider: "Microsoft-Windows-WHEA-Logger".into(),
            time_utc: now - 200,
            message: "WHEA".into(),
            bugcheck_code: None,
        });
        let d = evaluate_boot(&mut st, &vers, &logs, now);
        assert!(!d.apply_cpu, "Le réarmement GPU ne doit JAMAIS masquer un WHEA CPU");
        assert!(d.allow_gpu_for_boot);
    }

    #[test]
    fn missing_clean_shutdown_blocks_even_if_previous_session_was_stable_i6() {
        let (mut st, vers, now) = base_state_and_vers();
        st.applications_cpu = 1;
        st.session_stable_cpu = true;
        st.derniere_application_cpu = format_utc(now - 900);
        let logs = MockLogs {
            sys: Ok(vec![]), // aucun 1074/6006/13 -> arrêt brutal ou course KP41
            wer: Ok(vec!["11111111-2222-3333-4444-555555555555".into()]),
            dumps: Ok(vec![]),
        };
        let d = evaluate_boot(&mut st, &vers, &logs, now);
        assert!(!d.apply_cpu);
        assert!(!d.allow_gpu_for_boot);
    }

    #[test]
    fn wer_tdr_parser_filters_p1_141_117_and_ignores_15e_ndis_i7() {
        let tdr = "Nom d'événement : LiveKernelEvent\nP1 : 141\nID de rapport : A1B2C3D4-E5F6-7890-ABCD-EF1234567890";
        assert_eq!(extract_wer_gpu_tdr_uuid(tdr).as_deref(), Some("a1b2c3d4-e5f6-7890-abcd-ef1234567890"));
        let ndis = "Nom d'événement : LiveKernelEvent\nP1 : 15e\nID de rapport : A1B2C3D4-E5F6-7890-ABCD-EF1234567890";
        assert_eq!(extract_wer_gpu_tdr_uuid(ndis), None);
    }

    #[test]
    fn hardware_swap_blocks_profile_i10() {
        let (mut st, mut vers, now) = base_state_and_vers();
        vers.gpu_pnp_id = "PCI\\VEN_10DE&DEV_2684".into();
        let d = evaluate_boot(&mut st, &vers, &MockLogs::clean_with_shutdown(now), now);
        assert!(d.apply_cpu);
        assert!(!d.allow_gpu_for_boot);
    }

    #[test]
    fn disabled_gpu_persistence_returns_no_profile_configured_i9() {
        let (mut st, _, _) = base_state_and_vers();
        st.gpu_enabled = false;
        let lg = evaluate_logon_gpu(&st, "reg:100", "30.0.1000.1", "PCI\\VEN_1002&DEV_0001");
        assert_eq!(lg, LogonGpuDecision::NoProfileConfigured);
    }

    #[test]
    fn gpu_only_missing_clean_shutdown_blocks_logon_n7() {
        let (mut st, vers, now) = base_state_and_vers();
        st.cpu_enabled = false;
        st.applications_gpu = 1;
        st.derniere_application_gpu = format_utc(now - 900);
        let logs = MockLogs {
            sys: Ok(vec![]),
            wer: Ok(vec!["11111111-2222-3333-4444-555555555555".into()]),
            dumps: Ok(vec![]),
        };
        let d = evaluate_boot(&mut st, &vers, &logs, now);
        assert!(!d.allow_gpu_for_boot);
        assert!(st.desactive_gpu);
    }

    #[test]
    fn unknown_boot_id_blocks_persistence_fail_closed_n7() {
        let (mut st, mut vers, now) = base_state_and_vers();
        vers.boot_id = "reg:unknown".into();
        let d = evaluate_boot(&mut st, &vers, &MockLogs::clean_with_shutdown(now), now);
        assert!(!d.apply_cpu);
        assert!(!d.allow_gpu_for_boot);
        assert!(st.desactive_cpu && st.desactive_gpu);
    }

    #[test]
    fn logon_gpu_rejects_unknown_boot_id_even_when_equal() {
        let (mut st, _, _) = base_state_and_vers();
        st.boot_id = "reg:unknown".into();
        st.boot_autorise_gpu = true;
        st.gpu_enabled = true;
        let dec = evaluate_logon_gpu(&st, "reg:unknown", "32.0.1", "PCI\\VEN_1002&DEV_7550");
        assert!(matches!(dec, LogonGpuDecision::ForceFactoryReset { exit_code: 2, .. }));
        assert!(!is_valid_boot_id("reg:unknown"));
        assert!(!is_valid_boot_id(""));
        assert!(is_valid_boot_id("reg:101"));
    }
}
