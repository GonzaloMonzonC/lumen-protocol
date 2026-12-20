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
    let gis = args.iter().any(|a| a == "--gis");
    let backend = std::env::var("LUMEN_GPU_BACKEND").unwrap_or_else(|_| "auto".into());
    let iters: u32 = 20;

    if gis {
        // Bench del kernel gdist (GIS): un centro -> n puntos. Escala realista:
        // 10^2 (una calle), 10^4 (una comarca), 10^6 (una España entera).
        let mut slot = lumen_mlight::gpu::GpuSlot::default();
        let info = lumen_mlight::gpu::info(&slot);
        let sin_gpu = info.starts_with("0;");
        println!("# fase gdist (GIS equirectangular) · backend={backend}");
        println!("# gpu:info -> {info}");
        if sin_gpu { eprintln!("# sin GPU: solo CPU"); }
        println!("# n\tgpu_ms\tcpu1_ms\tgpu/cpu\tsubir_ms\tjson_ms");
        for n in [100usize, 1_000, 10_000, 100_000, 1_000_000] {
            // centro Pamplona + n puntos por Navarra (misma fórmula que GDIST.m)
            let mut v = Vec::with_capacity(2 + n * 2);
            v.push(42.8125f32);
            v.push(-1.6458f32);
            for i in 0..n {
                v.push(41.9 + ((i * 37) % 100) as f32 * 0.013);
                v.push(-1.9 + ((i * 53) % 100) as f32 * 0.011);
            }
            let json = serde_json::to_string(&v).unwrap();
            let (mut gpu_ms, mut up_ms, mut json_ms) = (f64::NAN, f64::NAN, f64::NAN);
            if !sin_gpu {
                let _ = lumen_mlight::gpu::upload_f32(&mut slot, &v[..2 + 64 * 2]);
                let _ = lumen_mlight::gpu::run(&mut slot, "gdist", 1, 1.0);
                json_ms = min_ms(|| { let p: Vec<f64> = serde_json::from_str(&json).unwrap(); std::hint::black_box(p); });
                up_ms = min_ms(|| { std::hint::black_box(lumen_mlight::gpu::upload_f32(&mut slot, &v)); });
                gpu_ms = min_ms(|| { let r = lumen_mlight::gpu::run(&mut slot, "gdist", 1, 1.0); if !r.starts_with("1;") { eprintln!("# n={n}: {r}"); } });
            }
            let la0 = 42.8125f64; let lo0 = -1.6458f64;
            let cpu_ms = min_ms(|| {
                let mut s = 0.0f64;
                for i in 0..n { let la = 41.9 + ((i * 37) % 100) as f64 * 0.013; let lo = -1.9 + ((i * 53) % 100) as f64 * 0.011;
                    let cx = (la0 + la) * 0.008726646; let cc = cx * cx; let co = 1.0 - cc * 0.5 + cc * cc * 0.041666668;
                    let dy = (la - la0) * 110.57; let dx = (lo - lo0) * 111.32 * co; s += (dx * dx + dy * dy).sqrt(); }
                std::hint::black_box(s);
            });
            println!("{n}\t{gpu_ms:.2}\t{cpu_ms:.2}\t{:.1}x\t{up_ms:.1}\t{json_ms:.1}", cpu_ms / gpu_ms);
        }
        println!("# ── TROCEO: 5.000 x 10.000 filas (50M pares) en bloques de filas ──");
        {
            let (nd_total, ni) = (5_000usize, 10_000usize);
            let max_binding = 128*1024*1024/4;   // 33.554.432 floats
            // bloque: nb filas + los ni inmuebles.  nb*ni + 2*nb + 2*ni <= max
            let nb = (max_binding - 2*ni - 2) / (ni + 2);
            println!("# filas por bloque: {nb} ({} MB por bloque)", ((nb*ni + 2*nb + 2*ni)*4) as f64 / 1e6);
            let mut ms_total = 0.0; let mut bloques = 0;
            let mut done = 0usize;
            while done < nd_total {
                let nb_aqui = nb.min(nd_total - done);
                // buffer del bloque: [nb_aqui, ni, nb_aqui pares, ni pares, nb_aqui*ni]
                let total = 2 + 2*nb_aqui + 2*ni + nb_aqui*ni;
                let mut v: Vec<f32> = Vec::with_capacity(total);
                v.push(nb_aqui as f32); v.push(ni as f32);
                for i in done..done+nb_aqui { v.push(41.9 + (i % 100) as f32 * 0.013); v.push(-1.9 + (i % 100) as f32 * 0.011); }
                for i in 0..ni { v.push(41.9 + (i % 100) as f32 * 0.013); v.push(-1.9 + (i % 100) as f32 * 0.011); }
                v.resize(total, 0.0);
                let mut slot = lumen_mlight::gpu::GpuSlot::default();
                let t = Instant::now();
                lumen_mlight::gpu::upload_f32(&mut slot, &v);
                let r = lumen_mlight::gpu::run_gpairs(&mut slot, nb_aqui as u32, ni as u32, 0);
                if r.starts_with("0;") { eprintln!("# bloque fallo: {r}"); break; }
                ms_total += t.elapsed().as_secs_f64()*1000.0;
                bloques += 1; done += nb_aqui;
            }
            println!("# 5000x10000: {bloques} bloques, {ms_total:.1} ms total (subir+calcular), {} MB por bloque",
                ((nb*ni + 2*nb + 2*ni)*4) as f64 / 1e6);
        }
        println!("# gdist: 1 dispatch = n distancias; json/subir son costes de frontera");
        // ── ESCENARIO FICTICIO POTENTE: matriz demandas x inmuebles (scoring) ──
        // Casos: Navarra hoy (381x444), comarca (1k x 2k), España (5k x 20k),
        // y el tope que aguante esta R8 (2 GB max_buffer).
        println!("
# ESCENARIO FICTICIO: matriz N x M (demandas x inmuebles) de km");
        println!("# nd	ni	pares	gpu_ms	cpu_ms	gpu/cpu	subir_ms	MB");
        for (nd, ni) in [(381usize, 444usize), (1_000, 2_000), (2_000, 5_000)] {
            let pares = nd * ni;
            let total = 2 + 2 * nd + 2 * ni + pares;
            let mut v: Vec<f32> = Vec::with_capacity(total);
            v.push(nd as f32); v.push(ni as f32);
            for i in 0..nd { v.push(41.9 + (i % 100) as f32 * 0.013); v.push(-1.9 + (i % 100) as f32 * 0.011); }
            for i in 0..ni { v.push(41.9 + (i % 100) as f32 * 0.013); v.push(-1.9 + (i % 100) as f32 * 0.011); }
            v.resize(total, 0.0);
            let mb = (total * 4) as f64 / 1e6;
            let (mut gpu_ms, mut up_ms) = (f64::NAN, f64::NAN);
            if !sin_gpu {
                let _ = lumen_mlight::gpu::upload_f32(&mut slot, &v[..2 + 2*nd + 2*ni + 64]);
                let _ = lumen_mlight::gpu::run(&mut slot, "gpairs", nd as u32, ni as f32);
                up_ms = min_ms(|| { std::hint::black_box(lumen_mlight::gpu::upload_f32(&mut slot, &v)); });
                gpu_ms = min_ms(|| { let r = lumen_mlight::gpu::run(&mut slot, "gpairs", nd as u32, ni as f32); if !r.starts_with("1;") { eprintln!("# {nd}x{ni}: {r}"); } });
            }
            // CPU: la misma matriz (1 hilo), misma fórmula
            let dem: Vec<(f64,f64)> = (0..nd).map(|i| (41.9 + (i % 100) as f64 * 0.013, -1.9 + (i % 100) as f64 * 0.011)).collect();
            let inm: Vec<(f64,f64)> = (0..ni).map(|i| (41.9 + (i % 100) as f64 * 0.013, -1.9 + (i % 100) as f64 * 0.011)).collect();
            let cpu_ms = min_ms(|| {
                let mut s = 0.0f64;
                for d in 0..nd { let (la1, lo1) = dem[d];
                    for j in 0..ni { let (la2, lo2) = inm[j];
                        let cx = (la1 + la2) * 0.008726646; let cc = cx*cx; let co = 1.0 - cc*0.5 + cc*cc*0.041666668;
                        let dy = (la2-la1)*110.57; let dx = (lo2-lo1)*111.32*co;
                        s += (dx*dx + dy*dy).sqrt(); } }
                std::hint::black_box(s);
            });
            println!("{nd}	{ni}	{pares}	{gpu_ms:.2}	{cpu_ms:.1}	{:.1}x	{up_ms:.0}	{mb:.1}", cpu_ms/gpu_ms);
        }
        // ── frontera: JSON vs array NATIVO de M (Value::Array) ──
        {
            use lumen_mlight::value::Value;
            println!("
# frontera de subida: JSON (serde_json) vs array nativo de M");
            println!("# n	valor_nativo_ms	json_ms	ganancia");
            for n in [10_000usize, 100_000, 1_000_000] {
                let f: Vec<f64> = (0..n).map(|i| 41.9 + (i % 100) as f64 * 0.013).collect();
                let arr = Value::Array(f.iter().map(|x| Value::Number(*x)).collect());
                let j = serde_json::to_string(&f).unwrap();
                let mut sl = lumen_mlight::gpu::GpuSlot::default();
                let t_nat = min_ms(|| { std::hint::black_box(lumen_mlight::gpu::upload_value(&mut sl, &arr)); });
                let t_js = min_ms(|| { let p: Vec<f64> = serde_json::from_str(&j).unwrap(); std::hint::black_box(p); });
                println!("{n}	{t_nat:.1}	{t_js:.1}	{:.1}x", t_js / t_nat);
            }
        }
        return;
    }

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
