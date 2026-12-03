//! Stress & benchmark GPU DX12 (`wgpu`) scientifiquement honnête :
//! - Pipeline ASYNCHRONE triple-buffer (`IN_FLIGHT = 3`) : la file GPU reste saturée à 100 %
//!   sans bulle CPU-GPU.
//! - Paramètres de charge STRICTEMENT FIXES (`fixed_iters` constant entre tous les runs) :
//!   comparaisons Usine vs Profil 100 % équitables.
//! - 100 % des dispatches compute vérifiés (1 dispatch par soumission vérifiée, zéro écrasement
//!   non vérifié) + contrôle croisé CPU bit-exact sur la composante entière (élimine l'angle mort
//!   d'une divergence systématique GPU).
//! - Stress VRAM 2D (`dispatch(wg_x, wg_y, 1)`) garantissant **100,0 % de couverture réelle**
//!   de chaque octet alloué (plus aucun plafond 65535 qui tronquait les blocs de 128 Mo à 50 %).
//! - Couvre : compute FP32/INT soutenu 100 %, rafales transitoires + charges légères haute fréquence +
//!   marches, et stress VRAM multi-buffers vérifié bit-à-bit.

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const N_ELEMS: u32 = 1 << 20; // 1 048 576 éléments par lot compute
const WG: u32 = 256;
const IN_FLIGHT: usize = 3;
const VRAM_WG_X: u32 = 4096; // 4096 * 256 = 1 048 576 u32 (4 Mo) par ligne Y ; <= 65535 partout

/// Shader compute combinant charge FP32 FMA lourde ET chaîne entière u32 déterministe vérifiée par le CPU.
/// Sortie : 2 x u32 par élément (`[2*i]` = hash FP32+INT, `[2*i+1]` = hash INT bit-exact vérifié côté CPU).
const COMPUTE_SHADER: &str = r#"
struct P { iters: u32, seed: u32, n: u32, pad: u32 }
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read_write> o: array<u32>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  let i = gid.x;
  if (i >= p.n) { return; }
  var h = i * 747796405u + p.seed;
  var g = (i * 2654435761u) ^ p.seed;
  var a = vec4<f32>(f32(i & 1023u) * 0.000977, 0.5, 0.25, 0.125);
  let b = vec4<f32>(1.0001, 0.9999, 1.0002, 0.9998);
  let c = vec4<f32>(0.0001, 0.0002, 0.0003, 0.0004);
  for (var k = 0u; k < p.iters; k = k + 1u) {
    a = fract(fma(fma(fma(fma(a, b, c), b, c), b, c), b, c));
    h = (h ^ (h >> 16u)) * 0x45d9f3bu;
    h = h ^ (h >> 13u) ^ bitcast<u32>(a.x);
    g = (g ^ (g >> 16u)) * 0x45d9f3bu;
    g = g ^ (g >> 15u) ^ (k + 1u);
  }
  o[i * 2u] = h ^ bitcast<u32>(a.y) ^ (bitcast<u32>(a.z) * 3u) ^ (bitcast<u32>(a.w) * 7u);
  o[i * 2u + 1u] = g;
}
"#;

/// Shader VRAM 2D : `idx = gid.y * vp.stride + gid.x` couvre **100 %** de `0..vp.len` sans limite 65535.
const VRAM_SHADER: &str = r#"
struct VP { seed: u32, stride: u32, len: u32, invert: u32 }
@group(0) @binding(0) var<uniform> vp: VP;
@group(0) @binding(1) var<storage, read_write> mem: array<u32>;
@group(0) @binding(2) var<storage, read_write> errs: array<atomic<u32>>;

fn pattern(idx: u32, seed: u32, invert: u32) -> u32 {
  var x = (idx * 2654435761u) ^ seed;
  x = (x ^ (x >> 16u)) * 0x45d9f3bu;
  x = x ^ (x >> 16u);
  if (invert != 0u) { x = ~x; }
  return x;
}

@compute @workgroup_size(256, 1, 1)
fn write_pass(@builtin(global_invocation_id) gid: vec3<u32>) {
  let i = gid.y * vp.stride + gid.x;
  if (i >= vp.len) { return; }
  mem[i] = pattern(i, vp.seed, vp.invert);
}

@compute @workgroup_size(256, 1, 1)
fn verify_pass(@builtin(global_invocation_id) gid: vec3<u32>) {
  let i = gid.y * vp.stride + gid.x;
  if (i >= vp.len) { return; }
  let want = pattern(i, vp.seed, vp.invert);
  if (mem[i] != want) {
    atomicAdd(&errs[0], 1u);
  }
}
"#;

#[derive(Debug, Clone, Serialize)]
pub struct GpuBenchResult {
    pub adapter_name: String,
    pub mode: String,
    pub fixed_iters: u32,
    pub duration_s: f64,
    pub compute_batches: u64,
    pub compute_batches_per_s: f64,
    pub cpu_cross_checked: bool,
    pub vram_passes: u64,
    pub vram_tested_mb: u64,
    pub vram_verified_bytes: u64,
    pub vram_coverage_pct: f64,
    pub errors: u64,
    pub device_lost: bool,
}

/// Calcule la grille 2D `(wg_x, wg_y, stride)` couvrant **exactement 100 %** de `0..chunk_elems`
/// tout en respectant la limite DX12 `65535` par axe.
pub fn compute_vram_dispatch(chunk_elems: u32, wg_size: u32) -> (u32, u32, u32) {
    let total_wg = chunk_elems.div_ceil(wg_size);
    if total_wg <= VRAM_WG_X {
        let stride = total_wg * wg_size;
        (total_wg.max(1), 1, stride)
    } else {
        let wg_x = VRAM_WG_X;
        let stride = wg_x * wg_size;
        let wg_y = chunk_elems.div_ceil(stride);
        (wg_x, wg_y, stride)
    }
}

/// Implémentation CPU bit-exacte de la composante entière `g` du shader compute (I15).
pub fn cpu_int_reference(idx: u32, iters: u32, seed: u32) -> u32 {
    let mut g = idx.wrapping_mul(2_654_435_761u32) ^ seed;
    for k in 0..iters {
        g = (g ^ (g >> 16)).wrapping_mul(0x045d_9f3b_u32);
        g = g ^ (g >> 15) ^ (k.wrapping_add(1));
    }
    g
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, lo: u64, hi: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        lo + self.0 % (hi - lo + 1)
    }
}

struct Slot {
    uni: wgpu::Buffer,
    out: wgpu::Buffer,
    stage: wgpu::Buffer,
    bg: wgpu::BindGroup,
}

struct InFlight {
    slot_idx: usize,
    n: u32,
    iters: u32,
    rx: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    sub_idx: wgpu::SubmissionIndex,
}

fn open_device() -> Result<(wgpu::Device, wgpu::Queue, String, Arc<AtomicBool>), String> {
    let inst = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::DX12,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let ad = pollster::block_on(inst.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(|e| format!("adaptateur DX12 introuvable : {e}"))?;
    let name = ad.get_info().name;
    let limits = wgpu::Limits {
        max_storage_buffer_binding_size: ad.limits().max_storage_buffer_binding_size.min(512 << 20),
        max_buffer_size: ad.limits().max_buffer_size.min(512 << 20),
        ..wgpu::Limits::default()
    };
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor {
        label: Some("PeriphHubBench"),
        required_limits: limits,
        ..Default::default()
    }))
    .map_err(|e| format!("périphérique DX12 : {e}"))?;
    let lost = Arc::new(AtomicBool::new(false));
    let l2 = lost.clone();
    dev.set_device_lost_callback(move |r, m| {
        eprintln!("PÉRIPHÉRIQUE PERDU (TDR) : {r:?} {m}");
        l2.store(true, Ordering::SeqCst);
    });
    Ok((dev, q, name, lost))
}

fn emit_progress(phase: &str, elapsed_s: f64, total_s: f64, batches: u64, errors: u64) {
    println!(
        "{}",
        serde_json::json!({
            "type": "progress",
            "phase": phase,
            "elapsed_s": (elapsed_s * 10.0).round() / 10.0,
            "total_s": total_s,
            "batches": batches,
            "errors": errors,
        })
    );
}

/// Exécute un stress GPU DX12 à paramètres STRICTEMENT FIXES (`fixed_iters`, défaut 4096).
pub fn run_gpu_bench(mode: &str, seconds: f64, fixed_iters: u32, vram_mb: u64) -> Result<GpuBenchResult, (i32, String)> {
    let (dev, q, adapter_name, lost) = open_device().map_err(|e| (3, e))?;

    let t0 = Instant::now();
    let mut compute_batches = 0u64;
    let mut vram_passes = 0u64;
    let mut vram_tested_mb = 0u64;
    let mut vram_verified_bytes = 0u64;
    let mut vram_coverage_pct = 0.0f64;
    let mut cpu_cross_checked = false;
    let mut errors = 0u64;

    if mode == "gpu-vram" {
        let vp = run_vram_phase(&dev, &q, &lost, seconds, vram_mb, t0, seconds)?;
        vram_passes = vp.passes;
        vram_tested_mb = vp.tested_mb;
        vram_verified_bytes = vp.verified_bytes;
        vram_coverage_pct = vp.coverage_pct;
        errors = vp.errors;
    } else {
        let sm = dev.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("compute"),
            source: wgpu::ShaderSource::Wgsl(COMPUTE_SHADER.into()),
        });
        let pipe = dev.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("compute_pipe"),
            layout: None,
            module: &sm,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let buf_bytes = (N_ELEMS as u64) * 8; // 2 u32 par élément (8 Mo par slot)
        let bgl = pipe.get_bind_group_layout(0);
        let slots: Vec<Slot> = (0..IN_FLIGHT)
            .map(|_| {
                let uni = dev.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: 16,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let out = dev.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: buf_bytes,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                });
                let stage = dev.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: buf_bytes,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bg = dev.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &bgl,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: uni.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: out.as_entire_binding() },
                    ],
                });
                Slot { uni, out, stage, bg }
            })
            .collect();

        const SEED: u32 = 0x9E37_79B9;

        // Référence calculée deux fois + contrôle croisé CPU bit-exact sur 256 indices répartis
        let run_sync_ref = |slot: &Slot, iters: u32| -> Result<Vec<u32>, (i32, String)> {
            let p = [iters, SEED, N_ELEMS, 0];
            q.write_buffer(&slot.uni, 0, &p.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
            let mut enc = dev.create_command_encoder(&Default::default());
            {
                let mut cp = enc.begin_compute_pass(&Default::default());
                cp.set_pipeline(&pipe);
                cp.set_bind_group(0, &slot.bg, &[]);
                cp.dispatch_workgroups(N_ELEMS.div_ceil(WG), 1, 1);
            }
            enc.copy_buffer_to_buffer(&slot.out, 0, &slot.stage, 0, buf_bytes);
            let idx = q.submit([enc.finish()]);
            let (tx, rx) = mpsc::channel();
            slot.stage.map_async(wgpu::MapMode::Read, 0..buf_bytes, move |r| { let _ = tx.send(r); });
            dev.poll(wgpu::PollType::Wait { submission_index: Some(idx), timeout: Some(Duration::from_secs(20)) })
                .map_err(|e| (2, format!("attente GPU : {e}")))?;
            if lost.load(Ordering::SeqCst) {
                return Err((2, "périphérique perdu (TDR)".into()));
            }
            rx.recv_timeout(Duration::from_secs(5))
                .map_err(|_| (2, "timeout relecture référence".to_string()))?
                .map_err(|e| (2, format!("map_async : {e}")))?;
            let data: Vec<u32> = {
                let view = slot.stage.get_mapped_range(0..buf_bytes).map_err(|e| (2, format!("mapped_range : {e:?}")))?;
                view.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
            };
            slot.stage.unmap();
            Ok(data)
        };

        let ref_a = run_sync_ref(&slots[0], fixed_iters)?;
        let ref_b = run_sync_ref(&slots[1], fixed_iters)?;
        if ref_a != ref_b {
            return Err((1, "divergence déjà présente entre les deux calculs de référence GPU".into()));
        }

        // Vérification croisée CPU indépendante sur 256 indices déterministes (I15)
        let stride = (N_ELEMS / 256).max(1);
        for s in 0..256u32 {
            let idx = (s * stride).min(N_ELEMS - 1);
            let want_int = cpu_int_reference(idx, fixed_iters, SEED);
            let got_int = ref_a[(idx as usize) * 2 + 1];
            if got_int != want_int {
                return Err((
                    1,
                    format!(
                        "divergence GPU vs référence CPU sur indice {idx} (attendu 0x{want_int:08X}, lu 0x{got_int:08X})"
                    ),
                ));
            }
        }
        cpu_cross_checked = true;
        let reference = ref_a;

        let (sustained_s, transient_s, vram_s) = match mode {
            "gpu-compute" => (seconds, 0.0, 0.0),
            "gpu-transient" => (0.0, seconds, 0.0),
            _ => (seconds * 0.50, seconds * 0.30, seconds * 0.20),
        };

        // Correctif N9 : précalcule aussi les références complète FP32+INT des transitoires (short & long)
        // afin de vérifier 100 % des éléments sur les 5 types de rafales (zéro vérification partielle).
        let short_iters = (fixed_iters / 4).max(128);
        let long_iters = fixed_iters.saturating_mul(2).min(16384);
        let ref_short = if transient_s > 0.0 {
            let a = run_sync_ref(&slots[0], short_iters)?;
            let b = run_sync_ref(&slots[1], short_iters)?;
            if a != b {
                return Err((1, "divergence de référence GPU sur profil transitoire court".into()));
            }
            for s in 0..256u32 {
                let idx = (s * stride).min(N_ELEMS - 1);
                let want_int = cpu_int_reference(idx, short_iters, SEED);
                if a[(idx as usize) * 2 + 1] != want_int {
                    return Err((1, format!("divergence GPU vs CPU sur référence transitoire courte (indice {idx})")));
                }
            }
            Some(a)
        } else {
            None
        };
        let ref_long = if transient_s > 0.0 {
            let a = run_sync_ref(&slots[0], long_iters)?;
            let b = run_sync_ref(&slots[1], long_iters)?;
            if a != b {
                return Err((1, "divergence de référence GPU sur profil transitoire long".into()));
            }
            for s in 0..256u32 {
                let idx = (s * stride).min(N_ELEMS - 1);
                let want_int = cpu_int_reference(idx, long_iters, SEED);
                if a[(idx as usize) * 2 + 1] != want_int {
                    return Err((1, format!("divergence GPU vs CPU sur référence transitoire longue (indice {idx})")));
                }
            }
            Some(a)
        } else {
            None
        };

        // 1 SEUL dispatch par soumission -> 100 % du calcul GPU est réellement vérifié (zéro écrasement)
        let submit_slot = |slot_idx: usize, n: u32, iters: u32| -> InFlight {
            let slot = &slots[slot_idx];
            let p = [iters, SEED, n, 0];
            q.write_buffer(&slot.uni, 0, &p.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
            let mut enc = dev.create_command_encoder(&Default::default());
            {
                let mut cp = enc.begin_compute_pass(&Default::default());
                cp.set_pipeline(&pipe);
                cp.set_bind_group(0, &slot.bg, &[]);
                cp.dispatch_workgroups(n.div_ceil(WG), 1, 1);
            }
            let bytes = (n as u64) * 8;
            enc.copy_buffer_to_buffer(&slot.out, 0, &slot.stage, 0, bytes);
            let sub_idx = q.submit([enc.finish()]);
            let (tx, rx) = mpsc::channel();
            slot.stage.map_async(wgpu::MapMode::Read, 0..bytes, move |r| { let _ = tx.send(r); });
            InFlight { slot_idx, n, iters, rx, sub_idx }
        };

        let finish_oldest = |inflight: &mut VecDeque<InFlight>, batches: &mut u64, errs: &mut u64| -> Result<(), (i32, String)> {
            let Some(item) = inflight.pop_front() else { return Ok(()) };
            dev.poll(wgpu::PollType::Wait {
                submission_index: Some(item.sub_idx),
                timeout: Some(Duration::from_secs(20)),
            })
            .map_err(|e| (2, format!("attente GPU : {e}")))?;
            if lost.load(Ordering::SeqCst) {
                return Err((2, "périphérique perdu (TDR)".into()));
            }
            item.rx
                .recv_timeout(Duration::from_secs(5))
                .map_err(|_| (2, "timeout relecture GPU".to_string()))?
                .map_err(|e| (2, format!("relecture GPU : {e}")))?;
            let slot = &slots[item.slot_idx];
            let bytes = (item.n as u64) * 8;
            let expected_ref: &[u32] = if item.iters == fixed_iters {
                &reference
            } else if item.iters == short_iters {
                ref_short.as_deref().unwrap_or(&reference)
            } else {
                ref_long.as_deref().unwrap_or(&reference)
            };
            let diff = {
                let view = slot.stage.get_mapped_range(0..bytes).map_err(|e| (2, format!("mapped_range : {e:?}")))?;
                view.as_chunks::<4>()
                    .0
                    .iter()
                    .zip(&expected_ref[..(item.n as usize) * 2])
                    .filter(|(c, &r)| u32::from_le_bytes(**c) != r)
                    .count()
            };
            slot.stage.unmap();
            *batches += 1;
            if diff > 0 {
                *errs += diff as u64;
                return Err((1, format!("erreur de calcul GPU détectée : {diff} valeur(s) corrompue(s)")));
            }
            Ok(())
        };

        let compute_t0 = Instant::now();
        // Phase 1 : Charge soutenue 100 % continue (triple-buffer in-flight, 100 % vérifié)
        if sustained_s > 0.0 {
            let phase_end = Instant::now() + Duration::from_secs_f64(sustained_s);
            let mut inflight: VecDeque<InFlight> = VecDeque::with_capacity(IN_FLIGHT);
            let mut next_slot = 0usize;
            let mut last_emit = Instant::now();
            emit_progress("soutenue_100pct", t0.elapsed().as_secs_f64(), seconds, compute_batches, errors);

            while Instant::now() < phase_end {
                if inflight.len() == IN_FLIGHT {
                    finish_oldest(&mut inflight, &mut compute_batches, &mut errors)?;
                }
                inflight.push_back(submit_slot(next_slot, N_ELEMS, fixed_iters));
                next_slot = (next_slot + 1) % IN_FLIGHT;
                let _ = dev.poll(wgpu::PollType::Poll);
                if last_emit.elapsed() >= Duration::from_secs(2) {
                    emit_progress("soutenue_100pct", t0.elapsed().as_secs_f64(), seconds, compute_batches, errors);
                    last_emit = Instant::now();
                }
            }
            while !inflight.is_empty() {
                finish_oldest(&mut inflight, &mut compute_batches, &mut errors)?;
            }
        }

        // Phase 2 : Transitoires (100 % des éléments FP32+INT vérifiés sur les 5 cas — correctif N9)
        if transient_s > 0.0 {
            let phase_end = Instant::now() + Duration::from_secs_f64(transient_s);
            let mut rng = Rng(0x2545_F491_4F6C_DD1D);
            let mut step = 0u64;
            let mut last_emit = Instant::now();
            emit_progress("transitoires", t0.elapsed().as_secs_f64(), seconds, compute_batches, errors);
            while Instant::now() < phase_end {
                step += 1;
                let (n, burst_iters, pause_ms) = match step % 5 {
                    0 | 1 => (N_ELEMS, fixed_iters, rng.next(5, 250)),
                    2 | 3 => (N_ELEMS / 16, short_iters, rng.next(2, 20)),
                    _ => (N_ELEMS, long_iters, 600),
                };
                let mut q_one = VecDeque::with_capacity(1);
                q_one.push_back(submit_slot(0, n, burst_iters));
                finish_oldest(&mut q_one, &mut compute_batches, &mut errors)?;
                if pause_ms > 0 && Instant::now() < phase_end {
                    std::thread::sleep(Duration::from_millis(pause_ms));
                }
                if last_emit.elapsed() >= Duration::from_secs(2) {
                    emit_progress("transitoires", t0.elapsed().as_secs_f64(), seconds, compute_batches, errors);
                    last_emit = Instant::now();
                }
            }
        }
        let compute_elapsed_s = compute_t0.elapsed().as_secs_f64().max(0.001);

        // Phase 3 : Stress VRAM multi-buffers bit-à-bit (100 % de chaque bloc)
        if vram_s > 0.0 {
            let vp = run_vram_phase(&dev, &q, &lost, vram_s, vram_mb, t0, seconds)?;
            vram_passes = vp.passes;
            vram_tested_mb = vp.tested_mb;
            vram_verified_bytes = vp.verified_bytes;
            vram_coverage_pct = vp.coverage_pct;
            errors += vp.errors;
        }

        let elapsed = t0.elapsed().as_secs_f64().max(0.001);
        return Ok(GpuBenchResult {
            adapter_name,
            mode: mode.to_string(),
            fixed_iters,
            duration_s: (elapsed * 100.0).round() / 100.0,
            compute_batches,
            // Débit compute mesuré strictement sur la durée compute (non dilué par la phase VRAM, I14)
            compute_batches_per_s: ((compute_batches as f64 / compute_elapsed_s) * 100.0).round() / 100.0,
            cpu_cross_checked,
            vram_passes,
            vram_tested_mb,
            vram_verified_bytes,
            vram_coverage_pct,
            errors,
            device_lost: lost.load(Ordering::SeqCst),
        });
    }

    let elapsed = t0.elapsed().as_secs_f64().max(0.001);
    Ok(GpuBenchResult {
        adapter_name,
        mode: mode.to_string(),
        fixed_iters,
        duration_s: (elapsed * 100.0).round() / 100.0,
        compute_batches,
        compute_batches_per_s: ((compute_batches as f64 / elapsed) * 100.0).round() / 100.0,
        cpu_cross_checked,
        vram_passes,
        vram_tested_mb,
        vram_verified_bytes,
        vram_coverage_pct,
        errors,
        device_lost: lost.load(Ordering::SeqCst),
    })
}

struct VramPhaseStats {
    passes: u64,
    tested_mb: u64,
    verified_bytes: u64,
    coverage_pct: f64,
    errors: u64,
}

fn run_vram_phase(
    dev: &wgpu::Device,
    q: &wgpu::Queue,
    lost: &Arc<AtomicBool>,
    seconds: f64,
    target_vram_mb: u64,
    t0: Instant,
    total_s: f64,
) -> Result<VramPhaseStats, (i32, String)> {
    let sm = dev.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("vram"),
        source: wgpu::ShaderSource::Wgsl(VRAM_SHADER.into()),
    });
    let write_pipe = dev.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("vram_write"),
        layout: None,
        module: &sm,
        entry_point: Some("write_pass"),
        compilation_options: Default::default(),
        cache: None,
    });
    let verify_pipe = dev.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("vram_verify"),
        layout: None,
        module: &sm,
        entry_point: Some("verify_pass"),
        compilation_options: Default::default(),
        cache: None,
    });

    // Blocs de 128 Mo avec dispatch 2D -> 100,0 % des 128 Mo écrits et relus bit-à-bit (correctif GPT + I15)
    let chunk_mb = 128u64;
    let max_chunks = (target_vram_mb.clamp(256, 4096) / chunk_mb).max(1) as usize;
    let chunk_bytes = chunk_mb * 1024 * 1024;
    let chunk_elems = (chunk_bytes / 4) as u32;
    let (wg_x, wg_y, stride) = compute_vram_dispatch(chunk_elems, WG);

    let err_buf = dev.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let err_stage = dev.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let bgl_w = write_pipe.get_bind_group_layout(0);
    let bgl_v = verify_pipe.get_bind_group_layout(0);
    // Un buffer uniform dédié de 16 octets par bloc -> chaque bloc reçoit une graine distincte (détecte aussi l'aliasing)
    let mut chunks = Vec::with_capacity(max_chunks);
    for _ in 0..max_chunks {
        let uni = dev.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let buf = dev.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: chunk_bytes,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let bg_w = dev.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl_w,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uni.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: buf.as_entire_binding() },
            ],
        });
        let bg_v = dev.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl_v,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uni.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: err_buf.as_entire_binding() },
            ],
        });
        chunks.push((uni, buf, bg_w, bg_v));
    }

    let tested_mb = chunks.len() as u64 * chunk_mb;
    let allocated_bytes = chunks.len() as u64 * chunk_bytes;
    let covered_elems_per_chunk = ((wg_x as u64) * (wg_y as u64) * (WG as u64)).min(chunk_elems as u64);
    let verified_bytes_per_pass = chunks.len() as u64 * covered_elems_per_chunk * 4;
    let coverage_pct = ((verified_bytes_per_pass as f64 / allocated_bytes.max(1) as f64) * 10_000.0).round() / 100.0;
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    let mut passes = 0u64;
    let total_errs = 0u64;
    let mut last_emit = Instant::now();
    emit_progress("vram", t0.elapsed().as_secs_f64(), total_s, passes, total_errs);

    while Instant::now() < end || passes == 0 {
        let base_seed = 0xA5A5_1357u32.wrapping_add((passes as u32).wrapping_mul(0x9E37_79B9));
        let invert = (passes & 1) as u32;
        q.write_buffer(&err_buf, 0, &0u32.to_le_bytes());

        for (ci, (uni, _, _, _)) in chunks.iter().enumerate() {
            let chunk_seed = base_seed ^ ((ci as u32).wrapping_mul(0x85EB_CA6B));
            let p = [chunk_seed, stride, chunk_elems, invert];
            q.write_buffer(uni, 0, &p.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        }

        let mut enc = dev.create_command_encoder(&Default::default());
        {
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&write_pipe);
            for (_, _, bg_w, _) in &chunks {
                cp.set_bind_group(0, bg_w, &[]);
                cp.dispatch_workgroups(wg_x, wg_y, 1);
            }
            cp.set_pipeline(&verify_pipe);
            for (_, _, _, bg_v) in &chunks {
                cp.set_bind_group(0, bg_v, &[]);
                cp.dispatch_workgroups(wg_x, wg_y, 1);
            }
        }
        enc.copy_buffer_to_buffer(&err_buf, 0, &err_stage, 0, 4);
        let idx = q.submit([enc.finish()]);
        let (tx, rx) = mpsc::channel();
        err_stage.map_async(wgpu::MapMode::Read, 0..4, move |r| { let _ = tx.send(r); });
        dev.poll(wgpu::PollType::Wait { submission_index: Some(idx), timeout: Some(Duration::from_secs(20)) })
            .map_err(|e| (2, format!("VRAM attente GPU : {e}")))?;
        if lost.load(Ordering::SeqCst) {
            return Err((2, "périphérique perdu pendant stress VRAM (TDR)".into()));
        }
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| (2, "timeout lecture erreur VRAM".to_string()))?
            .map_err(|e| (2, format!("map_async VRAM : {e}")))?;
        let e_cnt = {
            let view = err_stage.get_mapped_range(0..4).map_err(|e| (2, format!("{e:?}")))?;
            u32::from_le_bytes(view[..4].try_into().unwrap())
        };
        err_stage.unmap();
        passes += 1;
        if e_cnt > 0 {
            return Err((1, format!("erreur VRAM détectée ({e_cnt} mot(s) corrompu(s) à la passe {passes})")));
        }
        if last_emit.elapsed() >= Duration::from_secs(2) {
            emit_progress("vram", t0.elapsed().as_secs_f64(), total_s, passes, total_errs);
            last_emit = Instant::now();
        }
    }
    emit_progress("vram", t0.elapsed().as_secs_f64(), total_s, passes, total_errs);

    Ok(VramPhaseStats {
        passes,
        tested_mb,
        verified_bytes: verified_bytes_per_pass,
        coverage_pct,
        errors: total_errs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vram_2d_dispatch_covers_100_percent_of_128mb_and_512mb_chunks() {
        for mb in [64u64, 128, 256, 512] {
            let elems = ((mb * 1024 * 1024) / 4) as u32;
            let (wg_x, wg_y, stride) = compute_vram_dispatch(elems, WG);
            assert!(wg_x <= 65535 && wg_y <= 65535, "limites DX12 dépassées pour {mb} Mo");
            let max_covered = (wg_y - 1) * stride + (wg_x * WG - 1);
            assert!(
                max_covered >= elems - 1,
                "dernier u32 non couvert pour {mb} Mo : max_covered={max_covered} < {}",
                elems - 1
            );
            assert_eq!(wg_x as u64 * wg_y as u64 * WG as u64, elems as u64);
        }
    }

    #[test]
    fn cpu_int_reference_is_deterministic() {
        let a = cpu_int_reference(12345, 512, 0x9E37_79B9);
        let b = cpu_int_reference(12345, 512, 0x9E37_79B9);
        let c = cpu_int_reference(12346, 512, 0x9E37_79B9);
        assert_eq!(a, b);
        assert_ne!(a, c);
    }
}
