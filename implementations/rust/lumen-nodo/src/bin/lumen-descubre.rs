//! `lumen-descubre` — endpoint de descubrimiento para probar el ADR-004.
//!
//! Arranca el servicio vivo (socket permanente + anuncios firmados) y va
//! imprimiendo los nodos que ve, con sus capacidades y la huella de su clave.
//!
//! Sirve para dos cosas:
//!  - probar el protocolo entre dos procesos de la MISMA máquina (que es lo que
//!    habilita simular una flota en un solo equipo), y
//!  - diagnosticar una LAN: quién se anuncia, con qué capacidades y con qué clave.
//!
//! ```text
//! lumen-descubre --id nodo-a --interfaz 192.168.1.17 --puerto 9001 \
//!                --cap mvm,llm.serve --cada 3 [--semilla <64 hex>]
//! ```

use std::time::Duration;

use lumen_nodo_lib::anuncio::{cap, Rol};
use lumen_nodo_lib::identidad::Identidad;
use lumen_nodo_lib::servicio_anuncio::{Config, Servicio};

fn valor(args: &[String], nombre: &str) -> Option<String> {
    args.iter()
        .position(|a| a == nombre)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let id = valor(&args, "--id").unwrap_or_else(|| {
        format!("nodo-{}", std::process::id() % 1000)
    });
    let interfaz = valor(&args, "--interfaz").unwrap_or_else(|| "127.0.0.1".to_string());
    let puerto: u16 = valor(&args, "--puerto")
        .and_then(|v| v.parse().ok())
        .unwrap_or(9000);
    let cada: u64 = valor(&args, "--cada")
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    let cap_txt = valor(&args, "--cap")
        .unwrap_or_else(|| match Rol::Hub.cap_preset() {
            m => cap::lista(m),
        });
    let mask = match cap::desde_nombres(&cap_txt) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error en --cap: {e}");
            std::process::exit(2);
        }
    };

    let yo = match valor(&args, "--clave-file") {
        // Forma recomendada por ADR-003: la semilla en fichero 0600, nunca en la PDB.
        Some(ruta) => match Identidad::cargar_o_crear(&ruta) {
            Ok((i, creada)) => {
                if creada {
                    println!("(clave nueva en {ruta} — ¡respáldala! es la identidad del nodo)");
                }
                i
            }
            Err(e) => {
                eprintln!("no puedo usar {ruta}: {e}");
                std::process::exit(2);
            }
        },
        None => match valor(&args, "--semilla") {
            Some(hex) => match Identidad::desde_hex(&hex) {
                Ok(i) => i,
                Err(e) => {
                    eprintln!("semilla invalida: {e:?}");
                    std::process::exit(2);
                }
            },
            None => {
                let i = Identidad::generar();
                println!(
                    "(semilla nueva: {} — pasala con --semilla o usa --clave-file)",
                    i.semilla_hex()
                );
                i
            }
        },
    };

    let mut cfg = Config::nueva(&interfaz);
    cfg.cada_s = cada;

    let mut srv = match Servicio::arrancar(yo, &id, puerto, mask, cfg) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("no puedo arrancar el descubrimiento en {interfaz}: {e}");
            std::process::exit(1);
        }
    };

    println!("id={id} puerto={puerto} cap=[{}]", cap::lista(mask));
    println!("{}", srv.resumen());
    println!("clave={}", hex32(&srv.clave_publica()));
    println!("--- esperando anuncios (Ctrl-C para salir) ---");

    let mut vistos: u64 = 0;
    loop {
        for r in srv.drenar() {
            vistos += 1;
            println!(
                "[+] {:<12} {:>15}  cap=[{}]  seq={:<6} clave={}",
                r.anuncio.id,
                format!("{}", r.origen),
                cap::lista(r.anuncio.cap),
                r.anuncio.seq,
                &hex32(&r.anuncio.clave)[..16]
            );
        }
        std::thread::sleep(Duration::from_millis(400));
        let c = srv.contadores();
        use std::sync::atomic::Ordering::Relaxed;
        if vistos > 0 && vistos % 20 == 0 {
            println!(
                "    (enviados={} validos={} propios={} firma_mala={} replay={} viejo={} malformado={} legacy={})",
                c.enviados.load(Relaxed),
                c.recibidos_validos.load(Relaxed),
                c.propios.load(Relaxed),
                c.firmas_malas.load(Relaxed),
                c.replays.load(Relaxed),
                c.viejos.load(Relaxed),
                c.malformados.load(Relaxed),
                c.legacy.load(Relaxed),
            );
        }
    }
}

fn hex32(b: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for x in b {
        s.push_str(&format!("{x:02x}"));
    }
    s
}
