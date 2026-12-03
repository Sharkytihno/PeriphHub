//! `tune-core` : logique métier pure du module d'Optimisation / Diagnostic / Tuning de PeriphHub.
//!
//! Principes non négociables :
//! - Aucune écriture matérielle directe ici : 100 % testable unitairement avec des mocks.
//! - Bornes dures inviolables : jamais de hausse de tension ni de limite de puissance positive.
//! - Watchdog anti-boucle v2.1+ : BootId registre, fail-closed EventLog, découplage CPU/GPU,
//!   détection arrêt propre < 10 min, déduplication WER par UUID unique, acquittement explicite.
//! - Liste noire absolue : ne jamais toucher aux anti-triches (Vanguard/BattlEye/EAC), HVCI/VBS,
//!   ni au pilote Ethernet Realtek NDIS (`rt640x64.sys`).

pub mod backup;
pub mod bounds;
pub mod diag;
pub mod disclaimer;
pub mod guides;
pub mod profiles;
pub mod state;
pub mod time;
pub mod watchdog;
