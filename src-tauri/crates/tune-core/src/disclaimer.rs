//! Avertissement légal obligatoire avant tout déblocage du tuning matériel (Palier 2 & Palier 3).
//! Vérifié côté backend ET lié au SID utilisateur et à la version exacte du texte légal.

use serde::{Deserialize, Serialize};

pub const DISCLAIMER_VERSION: u32 = 2;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DisclaimerState {
    #[serde(default)]
    pub tier2_gpu_accepted: bool,
    #[serde(default)]
    pub tier2_accepted_at: String,
    #[serde(default)]
    pub tier2_version: u32,
    #[serde(default)]
    pub tier2_accepted_sid: String,

    #[serde(default)]
    pub tier3_expert_accepted: bool,
    #[serde(default)]
    pub tier3_accepted_at: String,
    #[serde(default)]
    pub tier3_version: u32,
    #[serde(default)]
    pub tier3_accepted_sid: String,

    #[serde(default)]
    pub admin_service_acknowledged: bool,
}

impl DisclaimerState {
    pub fn accept_tier2(&mut self, now_iso: &str, sid: &str) {
        self.tier2_gpu_accepted = true;
        self.tier2_accepted_at = now_iso.to_string();
        self.tier2_version = DISCLAIMER_VERSION;
        self.tier2_accepted_sid = sid.to_string();
    }

    /// Palier 3 n'accepte PLUS implicitement le Palier 2 : le Palier 2 doit être accepté explicitement.
    pub fn accept_tier3(&mut self, now_iso: &str, sid: &str) -> Result<(), String> {
        self.require_tier2()?;
        self.tier3_expert_accepted = true;
        self.tier3_accepted_at = now_iso.to_string();
        self.tier3_version = DISCLAIMER_VERSION;
        self.tier3_accepted_sid = sid.to_string();
        Ok(())
    }

    pub fn revoke_all(&mut self) {
        *self = Self::default();
    }

    pub fn is_tier2_valid(&self) -> bool {
        self.tier2_gpu_accepted && self.tier2_version == DISCLAIMER_VERSION
    }

    pub fn is_tier3_valid(&self) -> bool {
        self.is_tier2_valid() && self.tier3_expert_accepted && self.tier3_version == DISCLAIMER_VERSION
    }

    pub fn require_tier2(&self) -> Result<(), String> {
        if self.is_tier2_valid() {
            Ok(())
        } else {
            Err("Avertissement légal Palier 2 (Optimisation GPU) non accepté ou expiré : acceptation explicite requise.".into())
        }
    }

    pub fn require_tier3(&self) -> Result<(), String> {
        if self.is_tier3_valid() {
            Ok(())
        } else {
            Err("Avertissement légal Palier 3 (Mode Expert CPU/RAM) non accepté ou expiré : acceptation explicite requise.".into())
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LegalNotice {
    pub version: u32,
    pub tier: u8,
    pub title: &'static str,
    pub summary: &'static str,
    pub clauses: &'static [&'static str],
    pub checkbox_label: &'static str,
}

pub fn tier2_notice() -> LegalNotice {
    LegalNotice {
        version: DISCLAIMER_VERSION,
        tier: 2,
        title: "Avertissement — Optimisation GPU (sous-voltage et limite de puissance)",
        summary: "PeriphHub n'applique jamais d'augmentation de tension ni de dépassement de puissance au-delà des spécifications d'usine. Toutefois, tout réglage électrique hors valeurs par défaut comporte des risques.",
        clauses: &[
            "Garantie constructeur : la modification des paramètres électriques peut, selon les conditions du fabricant (AMD, NVIDIA, Intel ou partenaires), affecter la prise en charge sous garantie.",
            "Risque d'instabilité : un sous-voltage trop agressif peut provoquer une réinitialisation du pilote graphique (TDR), un gel ou un redémarrage en jeu, y compris sur des titres non couverts par le test de stabilité.",
            "Protection intégrée : bornes dures inviolables (tension ≤ 0 mV, puissance ≤ usine), sauvegarde d'origine liée à l'adaptateur, Watchdog anti-boucle v2.2 et retour usine 1 clic.",
            "Responsabilité : vous activez et validez ces réglages sous votre propre responsabilité.",
        ],
        checkbox_label: "J'ai lu et compris les risques liés au réglage GPU (garantie et stabilité) et j'accepte de débloquer le Palier 2.",
    }
}

pub fn tier3_notice() -> LegalNotice {
    LegalNotice {
        version: DISCLAIMER_VERSION,
        tier: 3,
        title: "Avertissement Mode Expert — Processeur (SMU / MSR) et Mémoire",
        summary: "Le Mode Expert communique avec le processeur via le pilote signé PawnIO (compatible HVCI/VBS et anti-triche). Son déblocage, son application et son réarmement exigent une validation administrateur Windows (UAC).",
        clauses: &[
            "Garantie constructeur : l'utilisation du Curve Optimizer (AMD) peut être considérée comme hors spécifications par le constructeur.",
            "Risque de gel / redémarrage : un Curve Optimizer trop négatif peut provoquer des erreurs WHEA ou un redémarrage brutal, notamment à faible charge ou au repos.",
            "Limites matérielles honnêtes : seul AMD Ryzen 9000 (Zen 5) est validé sur matériel réel ; Ryzen 7000 (Zen 4) reste en bêta ; Ryzen 5000 (Zen 3) et CPU Intel sont en lecture seule + guide BIOS tant que non qualifiés.",
            "Sécurité : valeurs positives interdites, origine capturée côté service avant écriture, rollback atomique par cœur, surveillance 10 min + Watchdog anti-boucle.",
        ],
        checkbox_label: "J'ai compris les risques du Mode Expert CPU/RAM (garantie, instabilité possible) et j'assume l'activation du Palier 3.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier3_requires_explicit_tier2_first() {
        let mut d = DisclaimerState::default();
        assert!(d.accept_tier3("2026-12-03T16:00:00Z", "S-1-5-21-1").is_err());
        d.accept_tier2("2026-12-03T16:00:00Z", "S-1-5-21-1");
        assert!(d.require_tier2().is_ok());
        assert!(d.accept_tier3("2026-12-03T16:01:00Z", "S-1-5-21-1").is_ok());
        assert!(d.require_tier3().is_ok());
        d.revoke_all();
        assert!(d.require_tier2().is_err());
        assert!(d.require_tier3().is_err());
    }

    #[test]
    fn outdated_version_is_rejected() {
        let d = DisclaimerState {
            tier2_gpu_accepted: true,
            tier2_version: DISCLAIMER_VERSION - 1,
            ..Default::default()
        };
        assert!(d.require_tier2().is_err());
    }
}
