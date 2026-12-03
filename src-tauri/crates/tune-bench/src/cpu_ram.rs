//! Stress CPU natif (multi-cœur FMA + rotation exhaustive cœur-par-cœur par affinité Win32)
//! et stress RAM natif multi-thread plafonné sous la RAM physique disponible (`GlobalMemoryStatusEx`)
//! avec verrouillage `VirtualLock` honnêtement rapporté (I15).

use serde::Serialize;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct CpuBenchResult {
    pub mode: String,
    pub threads: usize,
    pub cores_tested: usize,
    pub total_logical_cores: usize,
    pub affinity_failures: usize,
    pub duration_s: f64,
    pub iterations: u64,
    pub errors: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RamBenchResult {
    pub avail_phys_mb: u64,
    pub allocated_mb: u64,
    /// Vrai si tous les tampons ont été verrouillés en RAM physique via `VirtualLock` (jamais codé en dur).
    pub pages_locked: bool,
    /// Vrai si l'allocation respecte le plafond conservateur `<= 65 %` de la RAM physique libre.
    pub below_avail_phys_cap: bool,
    pub duration_s: f64,
    /// Passes complètes sur l'intégralité de `allocated_mb` (minimum complété par tous les threads).
    pub passes: u64,
    pub errors: u64,
}

fn deterministic_fp_kernel(seed: u64, steps: u32) -> u64 {
    let mut a = (seed as f64) * 1e-6 + 1.123_456_789;
    let mut b = 0.999_999_7;
    let mut c = 0.000_000_314_159;
    let mut h = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for _ in 0..steps {
        a = a.mul_add(b, c).fract() + 0.5;
        b = (b * 0.999_999_9).mul_add(1.000_000_1, 1e-12);
        c = c.mul_add(0.999_999, 1e-9);
        h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= a.to_bits();
    }
    h ^ b.to_bits() ^ c.to_bits()
}

pub fn run_cpu_stress(per_core: bool, seconds: f64) -> Result<CpuBenchResult, (i32, String)> {
    let logical = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let steps = 50_000u32;
    let expected = deterministic_fp_kernel(0x1234_5678, steps);
    let t0 = Instant::now();
    let deadline = t0 + Duration::from_secs_f64(seconds.max(1.0));
    let iters = Arc::new(AtomicU64::new(0));
    let errs = Arc::new(AtomicU64::new(0));
    let mut cores_tested = 0usize;
    let mut affinity_failures = 0usize;

    if per_core {
        // Couvre TOUS les threads logiques (jusqu'à 64 dans le groupe principal), sans pause artificielle 5 ms (I15)
        let n_cores = logical.min(64);
        let per_slice = (seconds / n_cores as f64).clamp(0.25, 30.0);
        for cpu_idx in 0..n_cores {
            let mask: usize = 1usize << cpu_idx;
            let prev_mask = unsafe {
                let h = windows_sys::Win32::System::Threading::GetCurrentThread();
                windows_sys::Win32::System::Threading::SetThreadAffinityMask(h, mask)
            };
            if prev_mask == 0 {
                affinity_failures += 1;
                continue;
            }
            let slice_end = Instant::now() + Duration::from_secs_f64(per_slice);
            let mut ran_once = false;
            while Instant::now() < slice_end || !ran_once {
                let got = deterministic_fp_kernel(0x1234_5678, steps);
                iters.fetch_add(1, Ordering::Relaxed);
                ran_once = true;
                if got != expected {
                    errs.fetch_add(1, Ordering::SeqCst);
                    return Err((1, format!("erreur calcul CPU détectée sur thread logique #{cpu_idx}")));
                }
            }
            cores_tested += 1;
            println!(
                "{}",
                serde_json::json!({
                    "type": "progress",
                    "phase": format!("coeur_{cpu_idx}"),
                    "elapsed_s": (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0,
                    "total_s": seconds,
                    "batches": iters.load(Ordering::Relaxed),
                    "errors": errs.load(Ordering::Relaxed),
                })
            );
        }
    } else {
        cores_tested = logical;
        let mut handles = Vec::with_capacity(logical);
        for _ in 0..logical {
            let it = iters.clone();
            let er = errs.clone();
            handles.push(std::thread::spawn(move || {
                while Instant::now() < deadline {
                    let got = deterministic_fp_kernel(0x1234_5678, steps);
                    it.fetch_add(1, Ordering::Relaxed);
                    if got != expected {
                        er.fetch_add(1, Ordering::SeqCst);
                        break;
                    }
                }
            }));
        }
        while Instant::now() < deadline && errs.load(Ordering::Relaxed) == 0 {
            std::thread::sleep(Duration::from_secs(2));
            println!(
                "{}",
                serde_json::json!({
                    "type": "progress",
                    "phase": "cpu_all_core",
                    "elapsed_s": (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0,
                    "total_s": seconds,
                    "batches": iters.load(Ordering::Relaxed),
                    "errors": errs.load(Ordering::Relaxed),
                })
            );
        }
        for h in handles {
            let _ = h.join();
        }
    }

    let total_errs = errs.load(Ordering::SeqCst);
    if total_errs > 0 {
        return Err((1, format!("erreur de calcul CPU détectée ({total_errs} divergence(s))")));
    }
    Ok(CpuBenchResult {
        mode: if per_core { "cpu-per-core" } else { "cpu-all-core" }.into(),
        threads: if per_core { 1 } else { logical },
        cores_tested,
        total_logical_cores: logical,
        affinity_failures,
        duration_s: (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0,
        iterations: iters.load(Ordering::Relaxed),
        errors: 0,
    })
}

fn available_physical_mb() -> Result<u64, String> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut ms: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    ms.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut ms) } == 0 {
        return Err("GlobalMemoryStatusEx échec".into());
    }
    Ok(ms.ullAvailPhys / (1024 * 1024))
}

fn try_virtual_lock(ptr: *const c_void, bytes: usize) -> bool {
    extern "system" {
        fn VirtualLock(lpaddress: *const c_void, dwsize: usize) -> i32;
    }
    unsafe { VirtualLock(ptr, bytes) != 0 }
}

fn virtual_unlock(ptr: *const c_void, bytes: usize) {
    extern "system" {
        fn VirtualUnlock(lpaddress: *const c_void, dwsize: usize) -> i32;
    }
    unsafe {
        let _ = VirtualUnlock(ptr, bytes);
    }
}

/// Test mémoire multi-thread plafonné STRICTEMENT sous `<= 65 %` de la RAM physique libre,
/// avec tentative `VirtualLock` honnêtement rapportée (`pages_locked`) et comptage de passes globales complètes.
pub fn run_ram_stress(seconds: f64, requested_mb: u64) -> Result<RamBenchResult, (i32, String)> {
    let avail_mb = available_physical_mb().map_err(|e| (3, e))?;
    let safe_cap_mb = ((avail_mb as f64) * 0.65) as u64;
    if safe_cap_mb < 256 {
        return Err((3, format!("RAM physique libre insuffisante ({avail_mb} Mo) pour tester sans pagination")));
    }
    let alloc_mb = if requested_mb == 0 {
        safe_cap_mb.min(8192)
    } else {
        requested_mb.min(safe_cap_mb)
    };

    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(16);
    let per_thread_u64 = ((alloc_mb * 1024 * 1024) / (threads as u64 * 8)) as usize;
    let t0 = Instant::now();
    let deadline = t0 + Duration::from_secs_f64(seconds.max(2.0));
    let thread_passes: Arc<Vec<AtomicU64>> = Arc::new((0..threads).map(|_| AtomicU64::new(0)).collect());
    let all_locked = Arc::new(AtomicBool::new(true));
    let errs = Arc::new(AtomicU64::new(0));

    let mut handles = Vec::with_capacity(threads);
    for tid in 0..threads {
        let tp = thread_passes.clone();
        let lk = all_locked.clone();
        let er = errs.clone();
        handles.push(std::thread::spawn(move || {
            let mut buf = vec![0u64; per_thread_u64];
            let byte_len = buf.len() * std::mem::size_of::<u64>();
            let locked = try_virtual_lock(buf.as_ptr() as *const c_void, byte_len);
            if !locked {
                lk.store(false, Ordering::Relaxed);
            }
            let mut round = 0u64;
            while (Instant::now() < deadline || round == 0) && er.load(Ordering::Relaxed) == 0 {
                let seed = 0xD1B5_4A32_D192_ED03u64
                    .wrapping_add((tid as u64) << 40)
                    .wrapping_add(round.wrapping_mul(0x9E37_79B9_7F4A_7C15));
                let mask = if round.is_multiple_of(2) { 0u64 } else { !0u64 };
                for (i, slot) in buf.iter_mut().enumerate() {
                    let mut x = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ seed;
                    x ^= x >> 33;
                    *slot = x ^ mask;
                }
                for (i, &val) in buf.iter().enumerate() {
                    let mut x = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ seed;
                    x ^= x >> 33;
                    if val != (x ^ mask) {
                        er.fetch_add(1, Ordering::SeqCst);
                        if locked {
                            virtual_unlock(buf.as_ptr() as *const c_void, byte_len);
                        }
                        return;
                    }
                }
                round += 1;
                tp[tid].store(round, Ordering::Relaxed);
            }
            if locked {
                virtual_unlock(buf.as_ptr() as *const c_void, byte_len);
            }
        }));
    }

    while Instant::now() < deadline && errs.load(Ordering::Relaxed) == 0 {
        std::thread::sleep(Duration::from_secs(2));
        let full_passes = thread_passes
            .iter()
            .map(|c| c.load(Ordering::Relaxed))
            .min()
            .unwrap_or(0);
        println!(
            "{}",
            serde_json::json!({
                "type": "progress",
                "phase": "ram_stress",
                "elapsed_s": (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0,
                "total_s": seconds,
                "batches": full_passes,
                "errors": errs.load(Ordering::Relaxed),
            })
        );
    }
    for h in handles {
        let _ = h.join();
    }

    let total_errs = errs.load(Ordering::SeqCst);
    if total_errs > 0 {
        return Err((1, format!("erreur mémoire RAM détectée ({total_errs} divergence(s))")));
    }
    let full_passes = thread_passes
        .iter()
        .map(|c| c.load(Ordering::Relaxed))
        .min()
        .unwrap_or(0);
    Ok(RamBenchResult {
        avail_phys_mb: avail_mb,
        allocated_mb: alloc_mb,
        pages_locked: all_locked.load(Ordering::Relaxed),
        below_avail_phys_cap: true,
        duration_s: (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0,
        passes: full_passes,
        errors: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fp_kernel_is_strictly_deterministic() {
        let a = deterministic_fp_kernel(0x1234_5678, 1000);
        let b = deterministic_fp_kernel(0x1234_5678, 1000);
        assert_eq!(a, b);
    }
}
