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
                title: format!("Mémoire en canal unique (1 barrette, {total_gb} Go)"),
                detail: "Une seule barrette réduit la bande passante mémoire jusqu'à 30–40 % dans les jeux sensibles au processeur. L'ajout d'une seconde barrette identique sur les slots A2/B2 active le double canal.".into(),
                action_id: Some("guide_bios_ram".into()),
                action_label: Some("Voir le guide RAM / BIOS".into()),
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
                title: format!("RAM probablement en JEDEC ({min_cfg} MT/s au lieu de {max_rated} MT/s)"),
                detail: "Le profil XMP/EXPO ne semble pas activé dans le BIOS : vous perdez des performances gratuites en jeu (surtout en 1 % low).".into(),
                action_id: Some("guide_bios_ram".into()),
                action_label: Some("Guide BIOS XMP/EXPO".into()),
                reversible: true,
                warranty_safe: true,
            });
        } else if !active.is_empty() {
            findings.push(DiagFinding {
                id: "ram_ok".into(),
                category: "ram".into(),
                severity: Severity::Ok,
                title: format!("Mémoire : {} × {} Go ({} MT/s)", active.len(), total_gb / active.len() as u64, min_cfg),
                detail: "Configuration mémoire cohérente (double canal / fréquence nominale atteinte).".into(),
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
                    "Écran {} bloqué à {} Hz (capable de {} Hz)",
                    d.monitor_name, d.current_hz, d.max_hz_at_current_res
                ),
                detail: format!(
                    "Gain gratuit immédiat : passez en {}×{} @ {} Hz avec confirmation automatique 15 s (retour arrière auto si l'image ne s'affiche pas).",
                    d.current_width, d.current_height, d.max_hz_at_current_res
                ),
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
                title: format!("Écran {} : {}×{} @ {} Hz", d.monitor_name, d.current_width, d.current_height, d.current_hz),
                detail: if d.max_hz_at_current_res > d.current_hz {
                    format!("Fréquence max détectée : {} Hz (réglage actuel conservé).", d.max_hz_at_current_res)
                } else {
                    "Fréquence maximale native active.".into()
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
                title: format!("FreeSync désactivé sur {}", d.monitor_name),
                detail: "L'écran prend en charge AMD FreeSync mais il est désactivé : l'activer supprime le déchirement d'image et améliore la fluidité sans coût de latence notable.".into(),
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
                title: format!("Pilote réseau Realtek NetAdapterCx détecté ({})", n.driver_file),
                detail: format!(
                    "Adaptateur {} (version {}). Certains pilotes Realtek NetAdapterCx (série 1168.x) sont connus pour provoquer des pics de latence ou micro-coupures réseau sur certains systèmes. En cas de saccades réseau, le pilote NDIS officiel Realtek constitue une piste de diagnostic (lecture seule, aucune modification automatique).",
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
            title: format!("Veille énergétique USB active sur {} périphérique(s) souris/clavier", input.usb_hid_epm_enabled_count),
            detail: "EnhancedPowerManagementEnabled=1 peut causer des micro-coupures ou délais de réveil sur les dongles sans fil et claviers/souris gaming.".into(),
            action_id: Some("fix_usb_epm_off".into()),
            action_label: Some("Désactiver la veille USB".into()),
            reversible: true,
            warranty_safe: true,
        });
    }
    if input.mouse_accel_enabled == Some(true) {
        findings.push(DiagFinding {
            id: "mouse_accel".into(),
            category: "usb".into(),
            severity: Severity::Info,
            title: "Accélération souris Windows (« Améliorer la précision du pointeur ») active".into(),
            detail: "La désactiver assure un déplacement 1:1 constant dans les jeux FPS.".into(),
            action_id: Some("fix_mouse_accel_off".into()),
            action_label: Some("Désactiver l'accélération".into()),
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
                    title: format!("GPU {} : Hotspot élevé ({:.0} °C, delta Edge/Hotspot {:.0} °C)", t.gpu_name, hot, delta),
                    detail: "Un delta Edge/Hotspot > 35–40 °C indique une dissipation thermique limite (pâte/PTM d'usine ou ventilation). Un sous-voltage + légère baisse de limite de puissance (Palier 2) réduit fortement ce pic.".into(),
                    action_id: Some("open_tier2_gpu".into()),
                    action_label: Some("Optimiser le GPU (Palier 2)".into()),
                    reversible: true,
                    warranty_safe: true,
                });
            } else if hot >= 90.0 || delta >= 32.0 {
                findings.push(DiagFinding {
                    id: "thermal_gpu_warm".into(),
                    category: "thermal".into(),
                    severity: Severity::Warn,
                    title: format!("GPU {} : Hotspot chaud ({:.0} °C, delta {:.0} °C)", t.gpu_name, hot, delta),
                    detail: "Encore sous le seuil critique, mais un profil Équilibré ou Silence-Éco réduirait température et bruit.".into(),
                    action_id: Some("open_tier2_gpu".into()),
                    action_label: Some("Voir les profils GPU".into()),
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
                    title: format!("Température VRAM critique ({vram:.0} °C)"),
                    detail: "Vérifiez la ventilation du boîtier et évitez tout overclock VRAM.".into(),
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
                    detail: "Proche de TjMax. Vérifiez le refroidissement ou abaissez la puissance/tension (Palier 3).".into(),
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
                    title: format!("SSD {ssd_name} chaud ({ssd_c:.0} °C)"),
                    detail: "Au-delà de 70 °C, un SSD NVMe peut limiter ses débits (thermal throttling). Vérifiez le dissipateur M.2.".into(),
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
            title: "Lecture du Journal des événements Windows incomplète".into(),
            detail: st.eventlog_error.clone().unwrap_or_else(|| "Journal inaccessible (mode fail-closed).".into()),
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
            title: format!(
                "Incidents de stabilité (90 j) : {} KP41, {} WHEA, {} TDR Display 4101",
                st.kp41_count_90d, st.whea_count_90d, st.display_4101_count_90d
            ),
            detail: format!(
                "Également relevé : {} rapport(s) WER LiveKernelEvent uniques et {} vidage(s) WATCHDOG. Stabilisez d'abord votre matériel avant tout réglage agressif.",
                st.unique_wer_live_kernel_count, st.watchdog_dumps_count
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
            title: "Historique stabilité Windows sain (0 WHEA, 0 KP41, 0 TDR Display 4101)".into(),
            detail: format!(
                "Rapports WER LiveKernelEvent historiques uniques : {} ; vidages WATCHDOG : {}.",
                st.unique_wer_live_kernel_count, st.watchdog_dumps_count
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
            title: format!("Autre profil persistant détecté ({})", input.external_tuning_conflicts.join(", ")),
            detail: "Des tâches planifiées d'optimisation externes sont actives au démarrage/logon. La persistance PeriphHub doit rester désactivée tant que cet autre profil est actif pour éviter deux écritures SMU/GPU concurrentes.".into(),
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
        "Configuration saine : aucun goulot d'étranglement gratuit détecté.".into()
    } else {
        format!("{warnings_count} point(s) d'attention détecté(s), dont {free_gains_count} gain(s) gratuit(s) réversible(s).")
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
