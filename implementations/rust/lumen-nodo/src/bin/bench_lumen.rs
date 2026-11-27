//! BENCHMARK HONESTO del stack LUMEN.
//!
//! # ⚠️ LEER ANTES DE CITAR CUALQUIER CIFRA DE ESTE BINARIO
//!
//! Las secciones miden **piezas sueltas**, no la operación completa. Citar
//! "registrar una decisión = 25 µs" es **FALSO** y se hizo una vez en una
//! conversación de negocio antes de detectarlo. La revisión (Lisa,
//! 27-nov-2026) lo demostró por aritmética:
//!
//! - hash (12 µs) + firmar (36 µs) = 48 µs **> 25 µs** medidos de "registrar"
//!   ⇒ **`registrar` NO incluye la firma.**
//! - `registrar` p99.9 (290 µs) **<** fsync p99 (1.260 µs) ⇒ si fuera durable
//!   sería imposible ⇒ **NO incluye fsync.**
//!
//! **Coste real durable + firmado: ~543 µs p50 (21,7× la cifra citada).**
//! Y el replay CON verificación de firmas es ~79 µs/decisión (7,2×), no 11 µs.
//!
//! Por eso este binario es útil para **comparar piezas entre sí** (lectura vs
//! escritura, fsync vs nosync, PC vs NAS), no para prometer latencias de una
//! operación de negocio.
//!
//! ## Qué mide
//!
//! **A) Piezas de auditoría** — registrar (sin firma ni fsync), firmar,
//!    verificar, reconstruir, digest.
//! **B) Motor puro** — escritura y lectura LMDB, con y sin fsync.
//! **C) Hash** — coste base del encadenado.
//!
//! ## Cómo se mide
//!
//! - **Percentiles, no media.** Una media esconde los picos, y en latencia el
//!   pico es lo que rompe un SLA.
//! - **Calentamiento antes de medir.** La primera llamada paga page faults.
//! - **n pequeño en p99.9**: con n=10.000 el p99.9 son ~10 muestras, así que
//!   tiene poca confianza. Reportar siempre `n` junto al percentil.
//!
//! Uso:
//! ```text
//! bench_lumen <n-operaciones>
//! ```

use lumen_mlight::{Host, MemoryHost};
use lumen_nodo_lib::hechos_store;
use lumen_nodo_lib::identidad::Identidad;
use lumen_nodo_lib::replicacion::Hecho;
use std::time::Instant;

fn ahora_ns() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Estadísticas de un conjunto de muestras en nanosegundos.
struct Stats {
    n: usize,
    p50: u128,
    p90: u128,
    p99: u128,
    p999: u128,
    max: u128,
    media: u128,
}

impl Stats {
    fn de(mut v: Vec<u128>) -> Self {
        v.sort_unstable();
        let n = v.len();
        if n == 0 {
            return Self { n: 0, p50: 0, p90: 0, p99: 0, p999: 0, max: 0, media: 0 };
        }
        let idx = |p: f64| -> usize {
            let i = ((n as f64) * p).floor() as usize;
            i.min(n - 1)
        };
        let suma: u128 = v.iter().sum();
        Self {
            n,
            p50: v[idx(0.50)],
            p90: v[idx(0.90)],
            p99: v[idx(0.99)],
            p999: v[idx(0.999)],
            max: v[n - 1],
            media: suma / n as u128,
        }
    }

    fn fila(&self, etiqueta: &str) {
        println!(
            "  {:<28} n={:<7} p50={:>9} p90={:>9} p99={:>9} p99.9={:>10} max={:>10}  (ns)",
            etiqueta, self.n, self.p50, self.p90, self.p99, self.p999, self.max
        );
    }

    fn en_us(&self, etiqueta: &str) {
        println!(
            "  {:<28} p50={:>8.2}µs p99={:>8.2}µs p99.9={:>9.2}µs max={:>9.2}µs",
            etiqueta,
            self.p50 as f64 / 1000.0,
            self.p99 as f64 / 1000.0,
            self.p999 as f64 / 1000.0,
            self.max as f64 / 1000.0
        );
    }
}

fn dir_temporal(nombre: &str) -> String {
    let d = std::env::temp_dir().join(format!("lumen-bench-{nombre}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.to_string_lossy().to_string()
}

fn hecho(nodo: &str, seq: u64, inst: &str, valor: &str, prev: &str) -> Hecho {
    // CLAVE UNICA por decision: en un registro real cada decision es una entrada
    // distinta. Si todas usan la misma clave, el digest solo ve 1 clave viva y
    // el numero de "hechos" que reporta es 1 -- un cero disfrazado.
    Hecho {
        version: 3,
        nodo: nodo.into(),
        serie: "decisiones".into(),
        seq,
        instance_id: inst.into(),
        clave: format!("dec-{seq:012}"),
        valor: valor.into(),
        prev_hash: prev.into(),
        epoch: 1,
        ts: seq,
        ..Default::default()
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n: u64 = if a.len() > 1 { a[1].parse().expect("n") } else { 10_000 };

    println!("╔══════════════════════════════════════════════════════════════════════════════╗");
    println!("║  LUMEN — benchmark honesto. n={n} operaciones por prueba.                          ║");
    println!("╚══════════════════════════════════════════════════════════════════════════════╝");

    // ══════════════════════════════════════════════════════════════════════════
    // A0) OPERACIÓN COMPLETA: firmar + persistir CON fsync
    // ══════════════════════════════════════════════════════════════════════════
    //
    // Esta es la cifra que se puede citar en una conversación de negocio.
    // Las de A1..A5 son piezas sueltas y NO se suman ni se presentan como
    // ══════════════════════════════════════════════════════════════════════════
    println!("\n═══ A) PIEZAS DE AUDITORÍA (NO sumar: ver aviso de cabecera) ═══\n");

    let dir = dir_temporal("auditoria");
    let mut host = MemoryHost::from_lmdb_con_durabilidad(&dir, true).expect("lmdb");
    let armador = Identidad::generar();
    let agente = Identidad::generar();

    // "registrar una decisión".
    println!("\n═══ A0) DECISIÓN COMPLETA (firmar + persistir durable) ═══\n");
    {
        let dir_dur = dir_temporal("auditoria-durable");
        let mut host_dur =
            MemoryHost::from_lmdb_con_durabilidad(&dir_dur, false).expect("lmdb durable");

        // Calentamiento.
        for i in 0..100u64 {
            let mut h = hecho("AGENTE-D", i, "inst-D", &format!("WARM {i}"), "");
            h.firma = Some(agente.firmar(h.hash().as_bytes()));
            let _ = hechos_store::guardar(&mut host_dur, &h);
        }

        let n_dur = n.min(2_000); // fsync es caro: no hace falta 10.000
        let mut prev_d = String::new();
        let mut muestras: Vec<u128> = Vec::with_capacity(n_dur as usize);
        for i in 0..n_dur {
            let mut h = hecho("AGENTE-D", 100 + i, "inst-D", &format!("BUY {i}"), &prev_d);
            let t0 = Instant::now();
            h.firma = Some(agente.firmar(h.hash().as_bytes()));
            let _ = hechos_store::guardar(&mut host_dur, &h);
            muestras.push(t0.elapsed().as_nanos());
            prev_d = h.hash();
        }
        let s = Stats::de(muestras);
        s.fila("firmar + guardar (DURABLE)");
        s.en_us("firmar + guardar (DURABLE)");

        drop(host_dur);
        let _ = std::fs::remove_dir_all(&dir_dur);
    }

    // ══════════════════════════════════════════════════════════════════════════
    // A) AUDITORÍA DE DECISIONES — piezas sueltas

    // --- A1. Registrar una decisión (hecho + firma + persistir) ---
    // Calentamiento: 200 operaciones que no se miden.
    let mut prev = String::new();
    for i in 0..200u64 {
        let h = hecho("AGENTE-A", i, "inst-A", &format!("BUY {i}"), &prev);
        prev = h.hash();
        let _ = hechos_store::guardar(&mut host, &h);
    }

    let mut muestras_reg: Vec<u128> = Vec::with_capacity(n as usize);
    let mut seq = 200u64;
    for i in 0..n {
        let h = hecho("AGENTE-A", seq, "inst-A", &format!("BUY {i}"), &prev);
        let t0 = Instant::now();
        let _ = hechos_store::guardar(&mut host, &h);
        muestras_reg.push(t0.elapsed().as_nanos());
        prev = h.hash();
        seq += 1;
    }
    let s_reg = Stats::de(muestras_reg);
    s_reg.fila("registrar decision");
    s_reg.en_us("registrar decision");

    // --- A2. Firmar una decisión (Ed25519) ---
    let mut muestras_firma: Vec<u128> = Vec::with_capacity(n as usize);
    for i in 0..n.min(2000) {
        let mut h = hecho("AGENTE-A", 1000 + i, "inst-A", &format!("SELL {i}"), &prev);
        let t0 = Instant::now();
        h.firma = Some(agente.firmar(h.hash().as_bytes()));
        muestras_firma.push(t0.elapsed().as_nanos());
    }
    let s_firma = Stats::de(muestras_firma);
    s_firma.fila("firmar decision (Ed25519)");
    s_firma.en_us("firmar decision (Ed25519)");

    // --- A3. Verificar la firma ---
    let mut muestras_ver: Vec<u128> = Vec::with_capacity(n as usize);
    let pubk = agente.clave_publica();
    for i in 0..n.min(2000) {
        let h = hecho("AGENTE-A", 5000 + i, "inst-A", &format!("VER {i}"), &prev);
        let firma = agente.firmar(h.hash().as_bytes());
        let t0 = Instant::now();
        let _ = lumen_nodo_lib::identidad::verificar(
            &pubk, h.hash().as_bytes(), &firma,
        );
        muestras_ver.push(t0.elapsed().as_nanos());
    }
    let s_ver = Stats::de(muestras_ver);
    s_ver.fila("verificar firma");
    s_ver.en_us("verificar firma");

    // --- A4. Reconstruir una serie de decisiones (el caso del auditor) ---
    // Un auditor abre el caso 6 meses después y lee la serie entera.
    let mut muestras_recon: Vec<u128> = Vec::with_capacity(10);
    for _ in 0..10 {
        let t0 = Instant::now();
        let serie = hechos_store::leer_todas_las_ramas(&host, "AGENTE-A", "decisiones");
        std::hint::black_box(serie.len());
        muestras_recon.push(t0.elapsed().as_nanos());
    }
    let s_recon = Stats::de(muestras_recon);
    let total = hechos_store::leer_todas_las_ramas(&host, "AGENTE-A", "decisiones").len();
    println!(
        "  {:<28} p50={:>8.2}µs  (reconstruye {} decisiones)",
        "reconstruir serie entera",
        s_recon.p50 as f64 / 1000.0,
        total
    );
    println!(
        "  {:<28} {:>8.2}µs por decision",
        "  coste unitario",
        (s_recon.p50 as f64 / 1000.0) / (total.max(1) as f64)
    );

    // --- A5. Digest de la rama (prueba de integridad global) ---
    //
    // OJO: `digest_de_rama` lee UNA instancia concreta (`leer_serie_de_rama`).
    // Si se le pasa una instancia que no existe, recorre una serie VACIA y tarda
    // microsegundos: parece un dato estrella y es un cero disfrazado. Se pasa la
    // instancia REAL donde se escribieron los hechos.
    let mut muestras_dig: Vec<u128> = Vec::with_capacity(10);
    let mut digest_n = 0usize;
    for _ in 0..10 {
        let t0 = Instant::now();
        let (d, k) = lumen_nodo_lib::hechos_wire::digest_de_rama(
            &host, "AGENTE-A", "decisiones", "inst-A",
        );
        std::hint::black_box(d.len());
        digest_n = k;
        muestras_dig.push(t0.elapsed().as_nanos());
    }
    let s_dig = Stats::de(muestras_dig);
    println!(
        "  {:<28} p50={:>8.2}µs  (digest sobre {digest_n} hechos reales)",
        "digest de rama",
        s_dig.p50 as f64 / 1000.0
    );
    if digest_n == 0 {
        println!("    ⚠️  AVISO: digest_n=0 → la instancia no tiene hechos, el número NO vale.");
    }

    drop(host);

    // ══════════════════════════════════════════════════════════════════════════
    // B) MOTOR PURO — LMDB en memoria vs LMDB con durabilidad
    // ══════════════════════════════════════════════════════════════════════════
    println!("\n═══ B) MOTOR PURO (LMDB) ═══\n");

    for (etiqueta, nosync) in [("lmdb sin fsync (nosync)", true), ("lmdb con fsync (durable)", false)] {
        let d = dir_temporal(&format!("motor-{}", nosync));
        let mut h = MemoryHost::from_lmdb_con_durabilidad(&d, nosync).expect("lmdb");

        // Calentamiento
        for i in 0..100u64 {
            let _ = hechos_store::guardar(&mut h, &hecho("BENCH", i, "inst", "x", ""));
        }

        let mut esc: Vec<u128> = Vec::with_capacity(n as usize);
        for i in 0..n {
            let he = hecho("BENCH", 100 + i, "inst", &format!("v{i}"), "");
            let t0 = Instant::now();
            let _ = hechos_store::guardar(&mut h, &he);
            esc.push(t0.elapsed().as_nanos());
        }
        Stats::de(esc).fila(&format!("{etiqueta} · escritura"));

        let mut lec: Vec<u128> = Vec::with_capacity(n as usize);
        for i in 0..n {
            let t0 = Instant::now();
            let v = hechos_store::leer(&h, "BENCH", "decisiones", 100 + i, "inst");
            std::hint::black_box(v.is_some());
            lec.push(t0.elapsed().as_nanos());
        }
        Stats::de(lec).fila(&format!("{etiqueta} · lectura"));

        drop(h);
        let _ = std::fs::remove_dir_all(&d);
    }

    // ══════════════════════════════════════════════════════════════════════════
    // C) HASH — el coste base de encadenar
    // ══════════════════════════════════════════════════════════════════════════
    println!("\n═══ C) HASH DE HECHO (SHA-256, base del encadenado) ═══\n");
    let mut muestras_hash: Vec<u128> = Vec::with_capacity(n as usize);
    let hh = hecho("AGENTE-A", 1, "inst-A", "BUY 100 @ 42.10", "");
    for _ in 0..n {
        let t0 = Instant::now();
        std::hint::black_box(hh.hash());
        muestras_hash.push(t0.elapsed().as_nanos());
    }
    Stats::de(muestras_hash).fila("hash de un hecho");

    let _ = std::fs::remove_dir_all(&dir);
    println!("\n── fin ──");
}
