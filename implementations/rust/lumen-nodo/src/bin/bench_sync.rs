//! bench_sync — sync vs nosync con el MISMO método que DDP-SYNC-VS-NOSYNC-NAS-PC.md:
//! N escrituras, 3 pasadas, fichero nuevo por pasada, se publica la mediana.
//! Uso: bench_sync [n1,n2,...]   por defecto 100,1000

use lumen_mlight::{Host, MemoryHost};
use lumen_nodo_lib::hechos_store;
use lumen_nodo_lib::replicacion::Hecho;
use std::time::Instant;

fn dir_temporal(nombre: &str) -> String {
    let d = std::env::temp_dir().join(format!("lumen-bsync-{nombre}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.to_string_lossy().to_string()
}

fn hecho(nodo: &str, seq: u64, inst: &str, valor: &str) -> Hecho {
    Hecho {
        version: 3,
        nodo: nodo.into(),
        serie: "decisiones".into(),
        seq,
        instance_id: inst.into(),
        clave: format!("dec-{seq:012}"),
        valor: valor.into(),
        prev_hash: String::new(),
        epoch: 1,
        ts: seq,
        ..Default::default()
    }
}

fn pasada(n: u64, nosync: bool) -> u128 {
    let d = dir_temporal(&format!("n{n}-ns{}", nosync as u8));
    let mut h = MemoryHost::from_lmdb_con_durabilidad(&d, nosync).expect("lmdb");
    // calentar (crea el entorno / extiende el fichero): 10 escrituras fuera del reloj
    for i in 0..10u64 {
        let _ = hechos_store::guardar(&mut h, &hecho("BENCH", i, "inst", "warm"));
    }
    let t0 = Instant::now();
    for i in 0..n {
        let _ = hechos_store::guardar(&mut h, &hecho("BENCH", 1000 + i, "inst", "v"));
    }
    let ms = t0.elapsed().as_millis();
    drop(h);
    let _ = std::fs::remove_dir_all(&d);
    ms
}

fn mediana(mut v: Vec<u128>) -> u128 {
    v.sort();
    v[v.len() / 2]
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let ns: Vec<u64> = if a.len() > 1 {
        a[1].split(',').map(|s| s.parse().expect("n")).collect()
    } else {
        vec![100, 1000]
    };
    println!("bench_sync — 3 pasadas, fichero nuevo por pasada, mediana (ms)");
    for n in ns {
        let mut s = Vec::new();
        let mut nsync = Vec::new();
        for _ in 0..3 {
            s.push(pasada(n, false));    // durable (fsync)
            nsync.push(pasada(n, true)); // nosync
        }
        let ms = mediana(s.clone());
        let mn = mediana(nsync.clone());
        let ratio = if mn > 0 { ms as f64 / mn as f64 } else { 0.0 };
        println!("n={n:6}  sync={ms:6} ms {s:?}   nosync={mn:6} ms {nsync:?}   ratio={ratio:.1}x");
    }
}
