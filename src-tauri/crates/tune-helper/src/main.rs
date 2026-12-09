//! `PeriphHubTune.exe` — Binaire natif privilégié & Watchdog v2.3 (zéro fenêtre console).
//!
//! Correctif C1 / N2 : aucune lecture/écriture de fichier JSON dans un dossier utilisateur pour les
//! opérations UAC. Toutes les opérations élevées reçoivent des arguments CLI immuables (figés dans
//! la boîte UAC) et dérivent le SID exclusivement du jeton Windows (`win::current_user_sid()`).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::atomic::AtomicBool;
use tune_core::bounds::AmdCoTarget;
use tune_core::state::CpuProfileTarget;
use tune_core::watchdog::RearmTarget;
use tune_helper::{cpu, gpu, ops, service, win};

fn attach_console_if_present() {
    #[cfg(not(debug_assertions))]
    unsafe {
        extern "system" {
            fn AttachConsole(dwProcessId: u32) -> i32;
        }
        AttachConsole(u32::MAX);
    }
}

fn require_admin_cli(cmd: &str) -> Result<(), i32> {
    if !win::is_admin() {
        attach_console_if_present();
        eprintln!("Accès refusé : {cmd} exige des droits administrateur (UAC).");
        Err(5)
    } else {
        Ok(())
    }
}

fn main() {
    // Verrouille la recherche DLL à System32 avant toute autre opération (correctif I4)
    win::lock_system32_dll_search();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("--service");

    let code = match cmd {
        "--service" => service::run_windows_service(),

        "--watchdog-boot" => {
            if let Err(c) = require_admin_cli(cmd) {
                c
            } else {
                let stop = AtomicBool::new(false);
                let no_wait = args.iter().any(|a| a == "--no-wait");
                ops::run_watchdog_boot(&stop, !no_wait)
            }
        }

        "--watchdog-logon" => ops::run_watchdog_logon(),

        "--init-owner" => {
            if let Err(c) = require_admin_cli(cmd) {
                c
            } else {
                // Dérive prioritairement du jeton Windows, repli sur l'argument SID explicite valide
                let sid = win::current_user_sid()
                    .filter(|s| s.starts_with("S-1-5-21-"))
                    .or_else(|| args.get(1).filter(|s| s.starts_with("S-1-5-21-")).cloned())
                    .unwrap_or_default();
                match ops::init_owner_sid(&sid) {
                    Ok(_) => 0,
                    Err(e) => {
                        attach_console_if_present();
                        eprintln!("Erreur init-owner : {e}");
                        1
                    }
                }
            }
        }

        // Sous-commandes UAC immuables (zéro fichier temporaire utilisateur — C1 / N2)
        "--elevated-accept" => {
            if let Err(c) = require_admin_cli(cmd) {
                c
            } else {
                let tier = args.get(1).and_then(|s| s.parse::<u8>().ok()).unwrap_or(0);
                let admin_ack = args.get(2).map(|s| s == "1" || s == "true").unwrap_or(false);
                let sid = win::current_user_sid().unwrap_or_default();
                match ops::accept_disclaimer_locked(tier, admin_ack, &sid) {
                    Ok(_) => 0,
                    Err(_) => 1,
                }
            }
        }

        "--elevated-rearm" => {
            if let Err(c) = require_admin_cli(cmd) {
                c
            } else {
                let t = match args.get(1).map(|s| s.as_str()).unwrap_or("all") {
                    "cpu" => RearmTarget::Cpu,
                    "gpu" => RearmTarget::Gpu,
                    _ => RearmTarget::All,
                };
                match ops::run_rearm(t) {
                    Ok(_) => 0,
                    Err(_) => 1,
                }
            }
        }

        "--elevated-apply-cpu" => {
            if let Err(c) = require_admin_cli(cmd) {
                c
            } else {
                let Some(co_val) = args.get(1).and_then(|s| s.parse::<i32>().ok()) else {
                    std::process::exit(2);
                };
                let persist = args.get(2).map(|s| s == "1" || s == "true").unwrap_or(false);
                let cores = cpu::amd_smu::physical_cores().unwrap_or(0) as usize;
                if cores == 0 || !(-50..=0).contains(&co_val) {
                    std::process::exit(2);
                }
                let target = CpuProfileTarget::AmdCo {
                    target: AmdCoTarget {
                        per_core: vec![co_val; cores],
                    },
                    bios_default: Vec::new(), // toujours capturé côté service (C2)
                };
                match ops::configure_cpu_profile(target, persist) {
                    Ok(_) => 0,
                    Err(_) => 1,
                }
            }
        }

        "--elevated-rollback-machine" => {
            if let Err(c) = require_admin_cli(cmd) {
                c
            } else {
                let rep = ops::run_rollback_machine();
                if rep.ok { 0 } else { 1 }
            }
        }

        "--rollback-user" => {
            let rep = ops::run_rollback_user_session();
            if rep.ok { 0 } else { 1 }
        }

        "--uninstall-cleanup" => {
            if let Err(c) = require_admin_cli(cmd) {
                c
            } else {
                let rep = ops::run_uninstall_cleanup();
                if rep.ok { 0 } else { 1 }
            }
        }

        "--rearm" => {
            if let Err(c) = require_admin_cli(cmd) {
                c
            } else {
                attach_console_if_present();
                let t = match args.get(1).map(|s| s.as_str()).unwrap_or("all") {
                    "cpu" => RearmTarget::Cpu,
                    "gpu" => RearmTarget::Gpu,
                    _ => RearmTarget::All,
                };
                match ops::run_rearm(t) {
                    Ok(st) => {
                        println!("{}", serde_json::to_string_pretty(&st).unwrap_or_default());
                        0
                    }
                    Err(e) => {
                        eprintln!("Erreur réarmement : {e}");
                        1
                    }
                }
            }
        }

        "--rollback-machine" => {
            if let Err(c) = require_admin_cli(cmd) {
                c
            } else {
                attach_console_if_present();
                let rep = ops::run_rollback_machine();
                println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
                if rep.ok { 0 } else { 1 }
            }
        }

        "--rollback-all" => {
            attach_console_if_present();
            let rep = ops::run_rollback_all();
            println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
            if rep.ok { 0 } else { 1 }
        }

        "--diag" => {
            attach_console_if_present();
            let bundle = ops::run_tier1_diagnostic(None);
            println!("{}", serde_json::to_string_pretty(&bundle).unwrap_or_default());
            0
        }

        "--gpu-read" => {
            attach_console_if_present();
            let gpus = gpu::detect_all_gpus();
            println!("{}", serde_json::to_string_pretty(&gpus).unwrap_or_default());
            0
        }

        "--gpu-metrics" => {
            attach_console_if_present();
            match gpu::read_primary_metrics() {
                Ok(m) => {
                    println!("{}", serde_json::to_string_pretty(&m).unwrap_or_default());
                    0
                }
                Err(e) => {
                    eprintln!("Erreur capteurs GPU : {e}");
                    1
                }
            }
        }

        "--cpu-read" => {
            attach_console_if_present();
            let c = cpu::detect_cpu_snapshot();
            println!("{}", serde_json::to_string_pretty(&c).unwrap_or_default());
            0
        }

        "--versions" => {
            attach_console_if_present();
            let v = win::read_system_versions("");
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            0
        }

        "--qualify" => {
            attach_console_if_present();
            let rep = ops::run_qualification_report();
            println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
            0
        }

        "--qualify-gpu-soft" => {
            attach_console_if_present();
            match ops::run_soft_gpu_qualification() {
                Ok(res) => {
                    println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
                    if res.ok { 0 } else { 1 }
                }
                Err(e) => {
                    eprintln!("Erreur qualification GPU douce : {e}");
                    1
                }
            }
        }

        "--qualify-cpu-soft" => {
            if let Err(c) = require_admin_cli(cmd) {
                c
            } else {
                attach_console_if_present();
                match ops::run_soft_cpu_qualification() {
                    Ok(res) => {
                        println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
                        if res.ok { 0 } else { 1 }
                    }
                    Err(e) => {
                        eprintln!("Erreur qualification CPU douce : {e}");
                        1
                    }
                }
            }
        }

        _ => {
            attach_console_if_present();
            eprintln!("Usage : PeriphHubTune.exe [--service | --watchdog-boot | --watchdog-logon | --rearm [all|cpu|gpu] | --rollback-all | --rollback-user | --diag | --gpu-read | --gpu-metrics | --cpu-read | --versions | --qualify | --qualify-gpu-soft | --qualify-cpu-soft]");
            2
        }
    };
    std::process::exit(code);
}
