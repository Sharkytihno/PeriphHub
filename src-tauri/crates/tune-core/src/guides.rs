//! Guides BIOS personnalisés par constructeur de carte mère (RAM XMP/EXPO & CPU Intel).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BoardVendor {
    Gigabyte,
    Asus,
    Msi,
    Asrock,
    Generic,
}

pub fn detect_board_vendor(board_name: &str) -> BoardVendor {
    let low = board_name.to_ascii_lowercase();
    if low.contains("gigabyte") || low.contains("aorus") {
        BoardVendor::Gigabyte
    } else if low.contains("asus") || low.contains("rog") || low.contains("tuf") || low.contains("prime") {
        BoardVendor::Asus
    } else if low.contains("msi") || low.contains("micro-star") || low.contains("mag ") || low.contains("mpg ") {
        BoardVendor::Msi
    } else if low.contains("asrock") {
        BoardVendor::Asrock
    } else {
        BoardVendor::Generic
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosGuide {
    pub topic: String,
    pub vendor: BoardVendor,
    pub bios_key: &'static str,
    pub title: String,
    pub steps: Vec<String>,
    pub safety_note: String,
}

pub fn ram_xmp_expo_guide(board_name: &str, is_amd_cpu: bool) -> BiosGuide {
    let vendor = detect_board_vendor(board_name);
    let profile_term = if is_amd_cpu { "EXPO / XMP" } else { "XMP" };
    let (bios_key, steps) = match vendor {
        BoardVendor::Gigabyte => (
            "Suppr (Del)",
            vec![
                "Redémarrez et appuyez sur Suppr (Del) pour entrer dans le BIOS Gigabyte.".into(),
                "Passez en Mode Avancé (F2) ou restez en Easy Mode.".into(),
                format!("Allez dans Tweaker -> Extreme Memory Profile (X.M.P.) / AMD EXPO et choisissez Profile 1 ({profile_term})."),
                "Vérifiez que les barrettes sont bien sur les emplacements A2 et B2 (double canal).".into(),
                "Sauvegardez et quittez (F10), puis lancez le test RAM intégré de PeriphHub (zéro pagination).".into(),
            ],
        ),
        BoardVendor::Asus => (
            "Suppr (Del) ou F2",
            vec![
                "Redémarrez et appuyez sur Suppr ou F2 pour entrer dans le BIOS ASUS.".into(),
                format!("En EZ Mode, activez DOCP / EXPO / XMP (ou en Mode Avancé F7 -> Ai Tweaker -> Ai Overclock Tuner -> {profile_term} I)."),
                "Enregistrez avec F10 puis validez la stabilité avec le test RAM de PeriphHub.".into(),
            ],
        ),
        BoardVendor::Msi => (
            "Suppr (Del)",
            vec![
                "Redémarrez et appuyez sur Suppr pour entrer dans le BIOS MSI Click BIOS.".into(),
                "En haut à gauche (EZ Mode), cliquez sur le bouton A-XMP / EXPO (ou OC -> Extreme Memory Profile -> Profile 1).".to_string(),
                "Enregistrez avec F10 puis lancez le test RAM de PeriphHub.".into(),
            ],
        ),
        BoardVendor::Asrock => (
            "F2 ou Suppr",
            vec![
                "Redémarrez et appuyez sur F2 ou Suppr pour entrer dans le BIOS ASRock.".into(),
                "Allez dans OC Tweaker -> DRAM Configuration -> Load XMP / EXPO Setting -> Profile 1.".to_string(),
                "Enregistrez avec F10 puis vérifiez la stabilité dans PeriphHub.".into(),
            ],
        ),
        BoardVendor::Generic => (
            "Suppr / F2",
            vec![
                "Redémarrez et ouvrez le BIOS UEFI (touche Suppr ou F2).".into(),
                format!("Recherchez Memory / DRAM / Overclocking et activez le profil {profile_term} 1."),
                "Sauvegardez (F10) et validez la stabilité via le test mémoire PeriphHub.".into(),
            ],
        ),
    };
    BiosGuide {
        topic: "ram".into(),
        vendor,
        bios_key,
        title: format!("Activer {profile_term} sur votre carte mère ({board_name})"),
        steps,
        safety_note: "Ne montez jamais VSOC au-delà de 1,25 V sur AMD AM5. En cas de refus de démarrage, un Clear CMOS remet automatiquement le BIOS d'origine.".into(),
    }
}

pub fn intel_cpu_bios_guide(board_name: &str, uvp_locked: bool) -> BiosGuide {
    let vendor = detect_board_vendor(board_name);
    let (bios_key, mut steps) = match vendor {
        BoardVendor::Msi => (
            "Suppr (Del)",
            vec![
                "BIOS MSI -> OC -> Advanced CPU Configuration -> CPU Lite Load : essayez un cran plus bas (ex. Mode 6 à 9) pour réduire fortement tension et chauffe.".into(),
                "Dans OC -> DigitALL Power / Cooler Tuning : sélectionnez les limites Intel par défaut (PL1/PL2 constructeur) plutôt que « Water Cooler » illimité.".into(),
            ],
        ),
        BoardVendor::Asus => (
            "Suppr / F2",
            vec![
                "BIOS ASUS -> Ai Tweaker -> ASUS Performance Enhancement : choisissez « Disabled (Enforce all limits) » pour respecter les limites Intel PL1/PL2.".into(),
                "Pour un sous-voltage matériel : désactivez « IA CEP » si disponible et appliquez un Global Core SVID Voltage -> Adaptive Mode avec Offset négatif (-0,030 V à -0,050 V).".into(),
            ],
        ),
        BoardVendor::Gigabyte => (
            "Suppr (Del)",
            vec![
                "BIOS Gigabyte -> Tweaker -> GIGABYTE PerfDrive : choisissez « Optimization » ou « Spec Enhance » (respecte les limites Intel).".into(),
                "Pour un sous-voltage propre : Dynamic Vcore (DVID) négatif (-0,030 V à -0,050 V) ou AC Loadline abaissé progressivement.".into(),
            ],
        ),
        _ => (
            "Suppr / F2",
            vec![
                "Activez le profil Intel Default Settings / Enforce All Limits pour éviter des pics de puissance inutiles.".into(),
                "Si disponible, appliquez un offset adaptatif négatif modéré (-0,030 V à -0,050 V) puis validez la stabilité.".into(),
            ],
        ),
    };
    if uvp_locked {
        steps.insert(
            0,
            "Sous-voltage logiciel verrouillé par le BIOS (Intel Undervolt Protection / Plundervolt / HVCI) : un ajustement de tension exige de passer par le BIOS ci-dessous ; vous pouvez néanmoins ajuster PL1/PL2 directement depuis PeriphHub.".into(),
        );
    }
    BiosGuide {
        topic: "intel_cpu".into(),
        vendor,
        bios_key,
        title: format!("Optimisation BIOS CPU Intel ({board_name})"),
        steps,
        safety_note: "Ne désactivez pas HVCI (Intégrité de la mémoire) pour contourner le verrouillage : privilégiez les limites PL1/PL2 ou un réglage BIOS propre.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_vendors_and_builds_guides() {
        assert_eq!(detect_board_vendor("Gigabyte Technology Co., Ltd. B650 Gaming"), BoardVendor::Gigabyte);
        assert_eq!(detect_board_vendor("ASUSTeK COMPUTER INC. ROG STRIX B650E"), BoardVendor::Asus);
        let g = ram_xmp_expo_guide("Gigabyte B650 Gaming", true);
        assert!(g.title.contains("EXPO"));
        assert!(!g.steps.is_empty());
        let gi = intel_cpu_bios_guide("MSI MAG Z790", true);
        assert!(gi.steps[0].contains("Undervolt Protection"));
    }
}
