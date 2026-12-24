//! Palier 1 — Moteur d'audit et de diagnostic (« Gains gratuits », 100 % des PC, zéro risque garantie).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Ok,
    Info,
    Warn,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiagFinding {
    pub id: String,
    /// "ram" | "display" | "network" | "usb" | "thermal" | "stability" | "security"
    pub category: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    /// Identifiant d'action sûre et réversible exécutable en 1 clic (`None` = guide / lecture seule).
    pub action_id: Option<String>,
    pub action_label: Option<String>,
    pub reversible: bool,
    pub warranty_safe: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RamModuleInfo {
    pub locator: String,
    pub manufacturer: String,
    pub part_number: String,
    pub size_mb: u64,
    /// Fréquence nominale maximale annoncée (MT/s)
    pub max_speed_mts: u32,
    /// Fréquence réellement configurée (MT/s)
    pub configured_speed_mts: u32,
    pub memory_type: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DisplayAuditInfo {
    pub device_name: String,
    pub monitor_name: String,
    pub is_primary: bool,
    pub current_width: u32,
    pub current_height: u32,
    pub current_hz: u32,
    pub max_hz_at_current_res: u32,
    pub freesync_supported: Option<bool>,
    pub freesync_enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NetworkAdapterAudit {
    pub name: String,
    pub driver_file: String,
    pub driver_version: String,
    pub is_realtek_netadaptercx: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThermalSnapshot {
    pub gpu_name: String,
    pub gpu_edge_c: Option<f32>,
    pub gpu_hotspot_c: Option<f32>,
    pub gpu_vram_c: Option<f32>,
    pub gpu_load_pct: Option<f32>,
    pub cpu_temp_c: Option<f32>,
    pub hottest_ssd_name: Option<String>,
    pub hottest_ssd_c: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StabilityAudit {
    pub eventlog_ok: bool,
    pub eventlog_error: Option<String>,
    pub kp41_count_90d: u32,
    pub whea_count_90d: u32,
    pub display_4101_count_90d: u32,
    pub unique_wer_live_kernel_count: u32,
    pub watchdog_dumps_count: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiagInput {
    pub board_name: String,
    pub bios_version: String,
    pub cpu_name: String,
    pub ram_modules: Vec<RamModuleInfo>,
    pub displays: Vec<DisplayAuditInfo>,
    pub networks: Vec<NetworkAdapterAudit>,
    pub usb_hid_epm_enabled_count: u32,
    pub usb_selective_suspend_ac: Option<u32>,
    pub mouse_accel_enabled: Option<bool>,
    pub thermal: Option<ThermalSnapshot>,
    pub stability: StabilityAudit,
    pub hvci_enabled: Option<bool>,
    pub pawnio_installed: bool,
    pub pawnio_version: String,
    pub anticheats_detected: Vec<String>,
    /// Outils ou tâches planifiées de tuning externes détectés (générique, zéro chemin personnel — I17/I18).
    #[serde(default)]
    pub external_tuning_conflicts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagReport {
    pub score: u32,
    pub findings: Vec<DiagFinding>,
    pub free_gains_count: usize,
    pub warnings_count: usize,
    pub summary: String,
}

pub fn analyze_diagnostics(input: &DiagInput) -> DiagReport {
    let mut findings = Vec::new();

    // 1. RAM (JEDEC sans XMP/EXPO, single-channel)
    if !input.ram_modules.is_empty() {
        let active: Vec<&RamModuleInfo> = input.ram_modules.iter().filter(|m| m.size_mb > 0).collect();
        let total_gb: u64 = active.iter().map(|m| m.size_mb).sum::<u64>() / 1024;
        let is_ddr5 = active.iter().any(|m| m.memory_type.eq_ignore_ascii_case("DDR5"));
        let is_ddr4 = active.iter().any(|m| m.memory_type.eq_ignore_ascii_case("DDR4"));

        if active.len() == 1 {
            findings.push(DiagFinding {
                id: "ram_single_channel".into(),
                category: "ram".into(),
                severity: Severity::Warn,
                title: format!("Une seule barrette de mémoire ({total_gb} Go)"),
                detail: "Une deuxième barrette identique accélère les jeux qui sollicitent beaucoup le processeur.".into(),
                action_id: Some("guide_bios_ram".into()),
                action_label: Some("Voir le guide".into()),
                reversible: true,
                warranty_safe: true,
            });
        }

        let min_cfg = active.iter().map(|m| m.configured_speed_mts).filter(|&s| s > 0).min().unwrap_or(0);
        let max_rated = active.iter().map(|m| m.max_speed_mts).max().unwrap_or(0);
        let jedec_suspect = (is_ddr4 && min_cfg > 0 && min_cfg <= 2666 && max_rated >= 3000)
            || (is_ddr5 && min_cfg > 0 && min_cfg <= 4800 && max_rated >= 5600)
            || (min_cfg > 0 && max_rated > 0 && min_cfg + 400 <= max_rated);

        if jedec_suspect {
            findings.push(DiagFinding {
                id: "ram_jedec_no_xmp".into(),
                category: "ram".into(),
                severity: Severity::Warn,
                title: "Votre mémoire semble tourner au ralenti".into(),
                detail: format!("{min_cfg} au lieu de {max_rated} MT/s. À activer une fois dans le BIOS, au démarrage du PC : on vous guide."),
                action_id: Some("guide_bios_ram".into()),
                action_label: Some("Voir le guide".into()),
                reversible: true,
                warranty_safe: true,
            });
        } else if !active.is_empty() {
            findings.push(DiagFinding {
                id: "ram_ok".into(),
                category: "ram".into(),
                severity: Severity::Ok,
                title: format!("Mémoire : {} × {} Go ({} MT/s)", active.len(), total_gb / active.len() as u64, min_cfg),
                detail: "Elle tourne à la vitesse prévue.".into(),
                action_id: None,
                action_label: None,
                reversible: true,
                warranty_safe: true,
            });
        }
    }

    // 2. Écrans (60 Hz bloqué, FreeSync désactivé)
    for d in &input.displays {
        if d.max_hz_at_current_res >= d.current_hz + 15 && d.current_hz <= 65 {
            findings.push(DiagFinding {
                id: format!("display_hz_{}", sanitize_id(&d.device_name)),
                category: "display".into(),
                severity: Severity::Warn,
                title: format!(
                    "Votre écran {} tourne à {} Hz au lieu de {}",
                    d.monitor_name, d.current_hz, d.max_hz_at_current_res
                ),
                detail: "L'image sera plus fluide. Sans confirmation de votre part, l'écran revient tout seul en arrière après 15 secondes.".into(),
                action_id: Some(format!("fix_display_hz:{}", d.device_name)),
                action_label: Some(format!("Passer à {} Hz", d.max_hz_at_current_res)),
                reversible: true,
                warranty_safe: true,
            });
        } else if d.current_hz > 0 {
            findings.push(DiagFinding {
                id: format!("display_hz_ok_{}", sanitize_id(&d.device_name)),
                category: "display".into(),
                severity: Severity::Ok,
                title: format!("Écran {} : {}×{} à {} Hz", d.monitor_name, d.current_width, d.current_height, d.current_hz),
                detail: if d.max_hz_at_current_res > d.current_hz {
                    format!("Il peut monter à {} Hz : votre réglage est gardé.", d.max_hz_at_current_res)
                } else {
                    "C'est son maximum.".into()
                },
                action_id: None,
                action_label: None,
                reversible: true,
                warranty_safe: true,
            });
        }

        if d.freesync_supported == Some(true) && d.freesync_enabled == Some(false) {
            findings.push(DiagFinding {
                id: format!("display_freesync_{}", sanitize_id(&d.monitor_name)),
                category: "display".into(),
                severity: Severity::Warn,
                title: format!("FreeSync est désactivé sur {}", d.monitor_name),
                detail: "L'activer évite les images coupées en deux dans les jeux.".into(),
                action_id: Some(format!("fix_freesync_on:{}", d.monitor_name)),
                action_label: Some("Activer FreeSync".into()),
                reversible: true,
                warranty_safe: true,
            });
        }
    }

    // 3. Réseau (Realtek NetAdapterCx problématique — lecture seule + conseil)
    for n in &input.networks {
        if n.is_realtek_netadaptercx {
            findings.push(DiagFinding {
                id: "net_realtek_netadaptercx".into(),
                category: "network".into(),
                severity: Severity::Warn,
                title: format!("Pilote réseau Realtek à surveiller ({})", n.driver_file),
                detail: format!(
                    "Carte {} (version {}). Certaines versions de ce pilote provoquent des saccades. Si vous en avez, essayez l'autre pilote proposé par Realtek (NDIS). PeriphHub n'y touche pas.",
                    n.name, n.driver_version
                ),
                action_id: None,
                action_label: None,
                reversible: true,
                warranty_safe: true,
            });
        }
    }

    // 4. Veille USB souris/clavier & accélération souris
    if input.usb_hid_epm_enabled_count > 0 {
        findings.push(DiagFinding {
            id: "usb_hid_epm".into(),
            category: "usb".into(),
            severity: Severity::Warn,
            title: "Souris et clavier peuvent s'endormir".into(),
            detail: format!("Windows coupe parfois l'USB pour économiser l'énergie. Appareils concernés : {}.", input.usb_hid_epm_enabled_count),
            action_id: Some("fix_usb_epm_off".into()),
            action_label: Some("Les garder éveillés".into()),
            reversible: true,
            warranty_safe: true,
        });
    }
    if input.mouse_accel_enabled == Some(true) {
        findings.push(DiagFinding {
            id: "mouse_accel".into(),
            category: "usb".into(),
            severity: Severity::Info,
            title: "Windows accélère votre souris".into(),
            detail: "Sans accélération, le même geste donne toujours le même déplacement.".into(),
            action_id: Some("fix_mouse_accel_off".into()),
            action_label: Some("Désactiver".into()),
            reversible: true,
            warranty_safe: true,
        });
    }

    // 5. Santé thermique (Edge/Hotspot delta, VRAM, CPU, SSD)
    if let Some(t) = &input.thermal {
        if let (Some(edge), Some(hot)) = (t.gpu_edge_c, t.gpu_hotspot_c) {
            let delta = hot - edge;
            if hot >= 100.0 || delta >= 40.0 {
                findings.push(DiagFinding {
                    id: "thermal_gpu_hotspot".into(),
                    category: "thermal".into(),
                    severity: Severity::Critical,
                    title: format!("Carte graphique très chaude ({hot:.0} °C)"),
                    detail: format!("{} : {:.0} °C d'écart entre le point le plus chaud et le reste. Vérifiez la ventilation, ou baissez un peu la puissance.", t.gpu_name, delta),
                    action_id: Some("open_tier2_gpu".into()),
                    action_label: Some("Baisser la chaleur".into()),
                    reversible: true,
                    warranty_safe: true,
                });
            } else if hot >= 90.0 || delta >= 32.0 {
                findings.push(DiagFinding {
                    id: "thermal_gpu_warm".into(),
                    category: "thermal".into(),
                    severity: Severity::Warn,
                    title: format!("Carte graphique chaude ({hot:.0} °C)"),
                    detail: format!("{} : pas d'alerte, mais un réglage plus doux ferait moins de chaleur et de bruit.", t.gpu_name),
                    action_id: Some("open_tier2_gpu".into()),
                    action_label: Some("Voir les réglages".into()),
                    reversible: true,
                    warranty_safe: true,
                });
            }
        }
        if let Some(vram) = t.gpu_vram_c {
            if vram >= 95.0 {
                findings.push(DiagFinding {
                    id: "thermal_gpu_vram".into(),
                    category: "thermal".into(),
                    severity: Severity::Critical,
                    title: format!("Mémoire de la carte graphique trop chaude ({vram:.0} °C)"),
                    detail: "Vérifiez la ventilation du boîtier et retirez tout overclocking de cette mémoire.".into(),
                    action_id: None,
                    action_label: None,
                    reversible: true,
                    warranty_safe: true,
                });
            }
        }
        if let Some(cpu) = t.cpu_temp_c {
            if cpu >= 90.0 {
                findings.push(DiagFinding {
                    id: "thermal_cpu_hot".into(),
                    category: "thermal".into(),
                    severity: Severity::Warn,
                    title: format!("Processeur très chaud ({cpu:.0} °C)"),
                    detail: "Il approche de sa limite. Vérifiez son refroidissement, ou baissez sa puissance dans « Aller plus loin ».".into(),
                    action_id: None,
                    action_label: None,
                    reversible: true,
                    warranty_safe: true,
                });
            }
        }
        if let (Some(ssd_name), Some(ssd_c)) = (&t.hottest_ssd_name, t.hottest_ssd_c) {
            if ssd_c >= 70.0 {
                findings.push(DiagFinding {
                    id: "thermal_ssd_hot".into(),
                    category: "thermal".into(),
                    severity: Severity::Warn,
                    title: format!("Disque {ssd_name} chaud ({ssd_c:.0} °C)"),
                    detail: "Au-delà de 70 °C, un disque peut ralentir. Vérifiez qu'il est bien ventilé.".into(),
                    action_id: None,
                    action_label: None,
                    reversible: true,
                    warranty_safe: true,
                });
            }
        }
    }

    // 6. Stabilité Windows (fail-closed)
    let st = &input.stability;
    if !st.eventlog_ok {
        findings.push(DiagFinding {
            id: "stability_eventlog_err".into(),
            category: "stability".into(),
            severity: Severity::Warn,
            title: "Le journal de Windows n'a pas pu être lu en entier".into(),
            detail: st.eventlog_error.clone().unwrap_or_else(|| "Impossible de vérifier les plantages récents.".into()),
            action_id: None,
            action_label: None,
            reversible: true,
            warranty_safe: true,
        });
    } else if st.whea_count_90d > 0 || st.kp41_count_90d > 0 || st.display_4101_count_90d > 0 {
        let sev = if st.whea_count_90d > 0 || st.kp41_count_90d >= 2 {
            Severity::Critical
        } else {
            Severity::Warn
        };
        findings.push(DiagFinding {
            id: "stability_incidents".into(),
            category: "stability".into(),
            severity: sev,
            title: "Plantages récents du PC (90 jours)".into(),
            detail: format!(
                "Arrêts brutaux : {}. Erreurs matérielles : {}. Blocages de la carte graphique : {}. Autres traces : {}. Réglez ces plantages avant d'aller plus loin.",
                st.kp41_count_90d, st.whea_count_90d, st.display_4101_count_90d,
                st.unique_wer_live_kernel_count + st.watchdog_dumps_count
            ),
            action_id: None,
            action_label: None,
            reversible: true,
            warranty_safe: true,
        });
    } else {
        findings.push(DiagFinding {
            id: "stability_clean".into(),
            category: "stability".into(),
            severity: Severity::Ok,
            title: "Aucun plantage matériel depuis 90 jours".into(),
            detail: format!(
                "Autres traces plus anciennes : {}.",
                st.unique_wer_live_kernel_count + st.watchdog_dumps_count
            ),
            action_id: None,
            action_label: None,
            reversible: true,
            warranty_safe: true,
        });
    }

    // 7. Coexistence & sécurité (I17 : Warning bloquant la persistance concurrente, générique sans nom perso)
    if !input.external_tuning_conflicts.is_empty() {
        findings.push(DiagFinding {
            id: "coexistence_external_tuning".into(),
            category: "security".into(),
            severity: Severity::Warn,
            title: format!("Un autre logiciel règle déjà ce PC ({})", input.external_tuning_conflicts.join(", ")),
            detail: "Il agit au démarrage de Windows. Ne gardez pas les réglages de PeriphHub au démarrage tant qu'il est actif : ils se contrediraient.".into(),
            action_id: None,
            action_label: None,
            reversible: true,
            warranty_safe: true,
        });
    }

    let warnings_count = findings.iter().filter(|f| matches!(f.severity, Severity::Warn | Severity::Critical)).count();
    let free_gains_count = findings.iter().filter(|f| f.action_id.is_some() && matches!(f.severity, Severity::Warn | Severity::Info)).count();
    let penalty: u32 = findings.iter().map(|f| match f.severity {
        Severity::Critical => 20,
        Severity::Warn => 10,
        Severity::Info => 3,
        Severity::Ok => 0,
    }).sum();
    let score = 100u32.saturating_sub(penalty);

    let summary = if warnings_count == 0 {
        "Rien à améliorer.".into()
    } else {
        format!("{free_gains_count} amélioration(s) possible(s), {warnings_count} point(s) à voir.")
    };

    DiagReport {
        score,
        findings,
        free_gains_count,
        warnings_count,
        summary,
    }
}

fn sanitize_id(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_jedec_60hz_freesync_realtek_usb_and_hotspot() {
        let input = DiagInput {
            ram_modules: vec![RamModuleInfo {
                locator: "A2".into(),
                size_mb: 16384,
                max_speed_mts: 6000,
                configured_speed_mts: 4800,
                memory_type: "DDR5".into(),
                ..Default::default()
            }],
            displays: vec![DisplayAuditInfo {
                device_name: r"\\.\DISPLAY1".into(),
                monitor_name: "GO27Q24G".into(),
                is_primary: true,
                current_width: 2560,
                current_height: 1440,
                current_hz: 60,
                max_hz_at_current_res: 240,
                freesync_supported: Some(true),
                freesync_enabled: Some(false),
            }],
            networks: vec![NetworkAdapterAudit {
                name: "Realtek PCIe GbE".into(),
                driver_file: "rt68cx21x64.sys".into(),
                driver_version: "1168.30.508.2026".into(),
                is_realtek_netadaptercx: true,
            }],
            usb_hid_epm_enabled_count: 15,
            mouse_accel_enabled: Some(true),
            thermal: Some(ThermalSnapshot {
                gpu_name: "Test Discrete GPU".into(),
                gpu_edge_c: Some(50.0),
                gpu_hotspot_c: Some(102.0),
                gpu_vram_c: Some(74.0),
                gpu_load_pct: Some(99.0),
                cpu_temp_c: Some(65.0),
                hottest_ssd_name: None,
                hottest_ssd_c: None,
            }),
            stability: StabilityAudit {
                eventlog_ok: true,
                kp41_count_90d: 4,
                ..Default::default()
            },
            ..Default::default()
        };

        let rep = analyze_diagnostics(&input);
        let ids: Vec<&str> = rep.findings.iter().map(|f| f.id.as_str()).collect();
        assert!(ids.contains(&"ram_single_channel"));
        assert!(ids.contains(&"ram_jedec_no_xmp"));
        assert!(ids.iter().any(|i| i.starts_with("display_hz_")));
        assert!(ids.iter().any(|i| i.starts_with("display_freesync_")));
        assert!(ids.contains(&"net_realtek_netadaptercx"));
        assert!(ids.contains(&"usb_hid_epm"));
        assert!(ids.contains(&"thermal_gpu_hotspot"));
        assert!(ids.contains(&"stability_incidents"));
        assert!(rep.free_gains_count >= 4);
        assert!(rep.score < 50);
    }
}
