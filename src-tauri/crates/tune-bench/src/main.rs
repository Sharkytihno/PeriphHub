//! `PeriphHubBench.exe` — Binaire isolé de stress et benchmark GPU DX12 / CPU / RAM.
//! Émet des lignes JSON sur stdout (`{"type":"progress",...}` puis `{"type":"result",...}`),
//! zéro fenêtre console (`windows_subsystem = "windows"`), codes de sortie :
//! `0` = OK, `1` = erreur calcul/mémoire, `2` = TDR / périphérique perdu, `3` = erreur init.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cpu_ram;
mod gpu_stress;

fn lock_system32_dll_search() {
    extern "system" {
        fn SetDefaultDllDirectories(directory_flags: u32) -> i32;
    }
    unsafe {
        let _ = SetDefaultDllDirectories(0x0000_0800);
    }
}

fn main() {
    lock_system32_dll_search();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut mode = "gpu-compute".to_string();
    let mut seconds = 30.0f64;
    let mut fixed_iters = 4096u32;
    let mut vram_mb = 1024u64;
    let mut ram_mb = 0u64;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" if i + 1 < args.len() => {
                mode = args[i + 1].clone();
                i += 2;
            }
            "--seconds" if i + 1 < args.len() => {
                seconds = args[i + 1].parse::<f64>().unwrap_or(30.0).clamp(2.0, 3600.0);
                i += 2;
            }
            "--iters" if i + 1 < args.len() => {
                fixed_iters = args[i + 1].parse::<u32>().unwrap_or(4096).clamp(64, 65536);
                i += 2;
            }
            "--vram-mb" if i + 1 < args.len() => {
                vram_mb = args[i + 1].parse().unwrap_or(1024);
                i += 2;
            }
            "--ram-mb" if i + 1 < args.len() => {
                ram_mb = args[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            _ => i += 1,
        }
    }

    let code = match mode.as_str() {
        "gpu-compute" | "gpu-transient" | "gpu-vram" | "gpu-full" => {
            match gpu_stress::run_gpu_bench(&mode, seconds, fixed_iters, vram_mb) {
                Ok(res) => {
                    println!("{}", serde_json::json!({ "type": "result", "ok": true, "gpu": res }));
                    0
                }
                Err((c, msg)) => {
                    println!("{}", serde_json::json!({ "type": "result", "ok": false, "code": c, "error": msg }));
                    c
                }
            }
        }
        "cpu-all-core" | "cpu-per-core" => {
            match cpu_ram::run_cpu_stress(mode == "cpu-per-core", seconds) {
                Ok(res) => {
                    println!("{}", serde_json::json!({ "type": "result", "ok": true, "cpu": res }));
                    0
                }
                Err((c, msg)) => {
                    println!("{}", serde_json::json!({ "type": "result", "ok": false, "code": c, "error": msg }));
                    c
                }
            }
        }
        "ram" => match cpu_ram::run_ram_stress(seconds, ram_mb) {
            Ok(res) => {
                println!("{}", serde_json::json!({ "type": "result", "ok": true, "ram": res }));
                0
            }
            Err((c, msg)) => {
                println!("{}", serde_json::json!({ "type": "result", "ok": false, "code": c, "error": msg }));
                c
            }
        },
        other => {
            println!("{}", serde_json::json!({ "type": "result", "ok": false, "code": 3, "error": format!("mode inconnu : {other}") }));
            3
        }
    };
    std::process::exit(code);
}
