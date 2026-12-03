//! Bibliothèque partagée `tune-helper` : utilisée à la fois en interne par `periphhub.exe`
//! (lecture/diagnostic sans sous-processus) et par le binaire privilégié `PeriphHubTune.exe`.

pub mod cpu;
pub mod gpu;
pub mod ops;
pub mod service;
pub mod win;
