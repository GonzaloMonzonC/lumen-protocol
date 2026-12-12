//! Bench del device `gpu:*` — escalado, coste de snapshot y comparación con el
//! intérprete M por el camino real (`execute_json`).
//!
//!     cargo run --release --features gpu --example gpu_bench
//!     LUMEN_GPU_BACKEND=dx12 cargo run --release --features gpu --example gpu_bench
//!     cargo run --release --features gpu --example gpu_bench -- --mvm   (solo intérprete)
//!
//! Separa cuatro costes que se confunden con facilidad:
//!   1. `gpu`   — el kernel con el estado ya residente (lo que se quiere medir);
//!   2. `json`  — parsear el array si el estado viaja como texto desde M
//!                (80 MB para 10^6 agentes: si se suma al kernel, se miente);
//!   3. `subir`/`bajar` — mover el estado (decide si "snapshot por tick" vale);
//!   4. `cpu1`  — la misma fase en un hilo, y aparte el intérprete M.
//!
//! Cada medida es el mínimo de 3 corridas, y antes se hace un warm-up: la primera
//! ejecución paga compilación de pipeline y subida de clocks (medido: 55 ms en
//! frío vs 7,6 ms en caliente para el mismo dispatch de 10^6 agentes).
//!
//! f32(GPU) vs f64(MVM): los números no son bit a bit comparables, el orden de
//! magnitud sí.

use std::time::Instant;

const STRIDE: usize = 8;
const REPETICIONES: usize = 3;

fn estado(n: usize) -> Vec<f32> {
    (0..n * STRIDE)
        .map(|i| ((i * 37 % 100) as f32) * 0.01 + 20.0)
        .collect()
}

fn needs_step_cpu(v: &mut [f32], iters: u32) {
    for _ in 0..iters {
        for i in 0..v.len() / STRIDE {
            let b = i * STRIDE;
            v[b + 2] = (v[b + 2] + 3.0).clamp(0.0, 100.0);
            v[b + 3] = (v[b + 3] - 2.0).clamp(0.0, 100.0);
            let comida = v[b + 4];
            let gasto = if comida > 0.5 { 0.4 } else { 0.9 };
            v[b] = (v[b] - gasto).clamp(0.0, 100.0);
            v[b + 1] = (v[b + 1] + v[b + 5] * 0.01 - v[b + 2] * 0.02 + v[b + 3] * 0.01)
                .clamp(0.0, 100.0);
        }
    }
}

fn min_ms<F: FnMut()>(mut f: F) -> f64 {
    let mut best = f64::MAX;
    for _ in 0..REPETICIONES {
        let t = Instant::now();
        f();
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    best
}

/// Misma fase escrita en M, con estilo de bloque (una instrucción por línea tras
/// `F`): `I cond S x=1` en la misma línea costaría ~77× más por rama tomada.
fn rutina_m(n: usize, iters: u32) -> String {
    format!(
        r#"
; bench needs_step: N={n} agentes, {iters} horas
 S I=0
 F  S I=$O(^POB(I)) Q:I=""  S ^POB(I,"e")=20,^POB(I,"a")=20,^POB(I,"h")=20,^POB(I,"s")=20,^POB(I,"c")=1,^POB(I,"d")=10
 S T=0
 F  S T=T+1 Q:T>{iters}
 . F I=1:1:{n} D
 . . S E=^POB(I,"e"),A=^POB(I,"a"),H=^POB(I,"h"),SO=^POB(I,"s"),C=^POB(I,"c"),D=^POB(I,"d")
 . . S H=H+3
 . . S SO=SO-2
 . . S G=0.9
 . . I C>0.5 S G=0.4
 . . S E=E-G
 . . S A=A+D*0.01-H*0.02+SO*0.01
 . . S ^POB(I,"e")=E,^POB(I,"a")=A,^POB(I,"h")=H,^POB(I,"s")=SO
 S ^BENCH("n")={n}
 S ^BENCH("ticks")=T
 Q
"#
    )
}

fn corre_m(n: usize, iters: u32) -> f64 {
    let req = serde_json::json!({
        "source": rutina_m(n, iters),
        "gas_limit": 2_000_000_000u64,
    });
    let t = Instant::now();
    let raw = lumen_mlight::ffi::execute_json(&req.to_string());
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let ok = serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .and_then(|v| v["ok"].as_bool())
        .unwrap_or(false);
    if !ok {
        eprintln!("MVM fallo (n={n}, t={iters}): {}", &raw[..raw.len().min(400)]);
    }
    ms
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let solo_mvm = args.iter().any(|a| a == "--mvm");
    let backend = std::env::var("LUMEN_GPU_BACKEND").unwrap_or_else(|_| "auto".into());
    let iters: u32 = 20;

    if !solo_mvm {
        let mut slot = lumen_mlight::gpu::GpuSlot::default();
        let info = lumen_mlight::gpu::info(&slot);
        let sin_gpu = info.starts_with("0;");
        println!("# fase needs_step · SoA {STRIDE} floats/agente · iters={iters} · backend={backend}");
        println!("# gpu:info -> {info}");
        if sin_gpu {
            eprintln!("# sin GPU: solo se mide la CPU");
        }
        println!("# n\tgpu_ms\tgpu_Magt_h\tjson_ms\tsubir_ms\tbajar_ms\tcpu1_ms\tcpu_Magt_h\tgpu/cpu");

        for n in [1_000usize, 10_000, 100_000, 1_000_000] {
            let v = estado(n);
            let json = serde_json::to_string(&v).unwrap();
            let (mut json_ms, mut up_ms, mut gpu_ms, mut down_ms) =
                (f64::NAN, f64::NAN, f64::NAN, f64::NAN);

            if !sin_gpu {
                // warm-up: primera ejecución paga pipeline + clocks
                let _ = lumen_mlight::gpu::upload_f32(&mut slot, &v[..8_000.min(v.len())]);
                let _ = lumen_mlight::gpu::run(&mut slot, "needs_step", 1, 1.0);

                json_ms = min_ms(|| {
                    let p: Vec<f64> = serde_json::from_str(&json).unwrap();
                    std::hint::black_box(p);
                });
                up_ms = min_ms(|| {
                    std::hint::black_box(lumen_mlight::gpu::upload_f32(&mut slot, &v));
                });
                gpu_ms = min_ms(|| {
                    let r = lumen_mlight::gpu::run(&mut slot, "needs_step", iters, 1.0);
                    if !r.starts_with("1;") {
                        eprintln!("# n={n}: run -> {r}");
                    }
                });
                down_ms = min_ms(|| {
                    std::hint::black_box(lumen_mlight::gpu::download(&slot, n.min(4096) * STRIDE));
                });
            }

            let mut cpu = v.clone();
            let cpu_ms = min_ms(|| needs_step_cpu(&mut cpu, iters));

            let at = (n as f64 * iters as f64) / 1e6; // millones de agentes-hora
            println!(
                "{n}\t{:.2}\t{:.1}\t{:.1}\t{:.1}\t{:.2}\t{:.1}\t{:.1}\t{:.1}x",
                gpu_ms,
                at / (gpu_ms / 1000.0),
                json_ms,
                up_ms,
                down_ms,
                cpu_ms,
                at / (cpu_ms / 1000.0),
                cpu_ms / gpu_ms
            );
        }
        println!("# gpu_Magt_h / cpu_Magt_h = millones de agentes-hora por segundo (mayor = mejor)");
        println!("# json/subir/bajar NO estan sumados a gpu_ms: son costes de frontera");
        println!("# bajar = descarga de 4096 agentes (32 KB), no del estado entero");
    }

    // ── el rival real: el intérprete M ────────────────────────────────────
    println!("\n# MVM (intérprete M, misma fase, host en RAM)");
    println!("# n\tticks\tms\tMagt_h\tµs/agente-tick");
    for (n, ticks) in [(100usize, 20u32), (1_000, 5), (10_000, 2)] {
        let ms = corre_m(n, ticks);
        let at = (n as f64 * ticks as f64) / 1e6;
        println!(
            "{n}\t{ticks}\t{ms:.1}\t{:.3}\t{:.1}",
            at / (ms / 1000.0),
            (ms * 1000.0) / (n as f64 * ticks as f64)
        );
    }
    println!("# Nota: el intérprete paga accesos al arbol por campo; el kernel GPU");
    println!("# trabaja sobre un array contiguo. No es el mismo trabajo, es el mismo MODELO.");
}
