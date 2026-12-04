//! `lumen-nodo` — un binario, varias filas (ADR-002).
//!
//! El nodo arranca leyendo su perfil de `^SYS("NET",...)` y **se niega a
//! arrancar** si el perfil pide algo que el binario no sabe hacer. No avisa y
//! sigue: no arranca. Esa es toda la diferencia entre una infraestructura y
//! una bandera decorativa.
//!
//! Uso:
//!   lumen-nodo --perfil                      imprime el perfil resuelto
//!   lumen-nodo --seco                        valida y sale (no abre sockets)
//!   lumen-nodo --pdb <ruta> --almacen <ruta> sirve con una PDB/entorno dados
//!   lumen-nodo --escuchar                    arranca el nodo (escucha y aplica)
//!   lumen-nodo --enviar <addr> "^NS(k)=v"    manda una escritura a otro nodo
//!   lumen-nodo --verificar --serie "^NS(k)"  verifica la cadena de una serie
//!   lumen-nodo --set k=v ...                 override de perfil

use lumen::transport::Transport;
use lumen_nodo_lib::profile::{self, Profile, ProfileError, Storage};
use lumen_nodo_lib::{aplicar, cadena, carga, descubrir, entrada, host_mvm, identidad, nodo};
use std::process::ExitCode;

/// Códigos de salida: distinguibles desde un script.
const OK: u8 = 0;
const PERFIL_INVALIDO: u8 = 3;
const NO_IMPLEMENTADO: u8 = 4;
const FALLO_ARRANQUE: u8 = 5;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--ayuda" || a == "-h" || a == "--help") {
        imprimir_ayuda();
        return ExitCode::from(OK);
    }

    // ── Órdenes de identidad (no necesitan perfil ni almacen) ────
    // Se atienden ANTES de cargar perfil o abrir PDB: generan claves que el
    // perfil usará después. Sin esto, `--nueva-identidad` exigiría --almacen.
    if args.iter().any(|a| a == "--nueva-identidad") {
        return nueva_identidad();
    }
    if args.iter().any(|a| a == "--nueva-raiz") {
        return nueva_raiz();
    }
    if let Some(ruta) = valor_de(&args, "--emitir-certificado") {
        return emitir_certificado(&ruta, &args);
    }
    if let Some(ruta) = valor_de(&args, "--verificar-certificado") {
        return verificar_certificado_cli(&ruta, &args);
    }

    let mut perfil = profile::minimal_profile();

    // ── La PDB es la fuente de verdad; la CLI solo hace override ──
    let ruta_pdb = valor_de(&args, "--pdb");
    #[cfg(feature = "pdb")]
    if let Some(ref ruta) = ruta_pdb {
        match carga::leer_de_sqlite(ruta) {
            Ok(campos) => {
                let c = carga::cargar(|k| {
                    campos
                        .iter()
                        .find(|(kk, _)| kk == k)
                        .map(|(_, v)| v.clone())
                });
                perfil = c.perfil;
                if !c.desde_pdb.is_empty() {
                    println!("perfil leido de PDB: {}", c.desde_pdb.join(" "));
                }
                if let Some(f) = c.fallo {
                    println!("AVISO: campos ignorados de la PDB: {f}");
                }
            }
            Err(e) => {
                println!("AVISO: no se pudo leer la PDB ({e}); usando perfil minimo");
            }
        }
    }
    #[cfg(not(feature = "pdb"))]
    if ruta_pdb.is_some() {
        println!("AVISO: binario compilado sin feature 'pdb'; --pdb ignorado");
    }

    // Overrides por línea de comandos: `--set mode=lan --set identity=pin`
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--set" {
            let Some(kv) = args.get(i + 1) else {
                eprintln!("--set necesita k=v");
                return ExitCode::from(PERFIL_INVALIDO);
            };
            let (k, v) = match kv.split_once('=') {
                Some(x) => x,
                None => {
                    eprintln!("--set espera k=v, recibido: {kv}");
                    return ExitCode::from(PERFIL_INVALIDO);
                }
            };
            if let Err(e) = perfil.set_field(k, v) {
                eprintln!("ERROR: {e}");
                return ExitCode::from(PERFIL_INVALIDO);
            }
            i += 2;
            continue;
        }
        i += 1;
    }

    // ── El perfil resuelto, siempre visible ───────────────────────
    println!("lumen-nodo {}", env!("CARGO_PKG_VERSION"));
    println!("perfil: {}", perfil.describe());

    for aviso in perfil.warnings() {
        println!("AVISO: {aviso}");
    }

    // ── La validación: antes de abrir ningún socket ───────────────
    match perfil.validate() {
        Ok(()) => println!("perfil: VALIDO"),
        Err(e @ ProfileError::NotImplemented { .. }) => {
            eprintln!("NO ARRANCA: {e}");
            eprintln!("(ADR-002: un valor sin código y sin test no es una opción)");
            return ExitCode::from(NO_IMPLEMENTADO);
        }
        Err(e) => {
            eprintln!("NO ARRANCA: {e}");
            return ExitCode::from(PERFIL_INVALIDO);
        }
    }

    let quiere_escuchar = args.iter().any(|a| a == "--escuchar");
    let destino_envio = valor_de(&args, "--enviar");
    let quiere_verificar = args.iter().any(|a| a == "--verificar");

    if args.iter().any(|a| a == "--perfil" || a == "--seco") && !quiere_escuchar {
        return ExitCode::from(OK);
    }

    // ── Dónde se guarda el estado ─────────────────────────────────
    // sqlite trabaja sobre un fichero; lmdb sobre un DIRECTORIO (data.mdb +
    // lock.mdb). Confundirlos es el error clásico, así que se resuelve aquí
    // y se imprime lo que se va a usar.
    let (ruta_estado, origen) = match (valor_de(&args, "--almacen"), ruta_pdb.clone()) {
        (Some(a), _) => (a, "--almacen"),
        (None, Some(p)) => (p, "--pdb"),
        (None, None) => {
            eprintln!("falta --almacen <ruta>: sin sitio donde guardar, el nodo no sirve");
            return ExitCode::from(FALLO_ARRANQUE);
        }
    };
    println!(
        "almacen: {} ({}) -> {}",
        match perfil.storage {
            Storage::Sqlite => "sqlite",
            Storage::Lmdb => "lmdb",
        },
        origen,
        ruta_estado
    );

    // Rol: `edge` conecta hacia afuera y no acepta entrantes; `hub`/`store` sí.
    let acepta_entrantes = perfil.role != profile::Role::Edge;
    let solo_lectura = perfil.mode == profile::Mode::Offline;

    let mut destino = match host_mvm::DestinoMvm::abrir_con_opciones(
        &ruta_estado,
        perfil.storage,
        solo_lectura,
        perfil.lmdb_nosync,
    ) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("NO ARRANCA: {e}");
            return ExitCode::from(FALLO_ARRANQUE);
        }
    };

    // ── Modo registrar barco (necesita la PDB ya abierta) ────────
    if args.iter().any(|a| a == "--registrar-barco") {
        return registrar_barco(&mut destino, &args);
    }

    // ── Ciclo de vida de claves (necesitan la PDB abierta) ───────
    if args.iter().any(|a| a == "--rotar-raiz") {
        return rotar_raiz(&mut destino, &args);
    }
    if args.iter().any(|a| a == "--revocar-barco") {
        return revocar_barco(&mut destino, &args, true);
    }
    if args.iter().any(|a| a == "--reactivar-barco") {
        return revocar_barco(&mut destino, &args, false);
    }

    // ── Modo envío: una escritura a otro nodo ────────────────────
    if let Some(addr) = destino_envio {
        let Some(carga_txt) = valor_posicional(&args) else {
            eprintln!("--enviar necesita la carga como argumento: \"^NS(k)=v\"");
            return ExitCode::from(FALLO_ARRANQUE);
        };
        let semilla_envio = std::env::var("LUMEN_NODO_SEMILLA")
            .ok()
            .or_else(|| valor_de(&args, "--semilla"));
        // Diagnóstico: autentica el canal con la semilla, pero no firma la
        // muestra (útil para probar el transporte contra un nodo sin flota).
        let sin_firmar = args.iter().any(|a| a == "--sin-firmar");
        let lote = valor_de(&args, "--lote")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(1);
        if lote == 0 || lote > nodo::MAX_FRAMES_POR_CONEXION {
            eprintln!(
                "--lote debe estar entre 1 y {}",
                nodo::MAX_FRAMES_POR_CONEXION
            );
            return ExitCode::from(PERFIL_INVALIDO);
        }
        return match enviar(
            &perfil,
            &addr,
            &carga_txt,
            &mut destino,
            semilla_envio.as_deref(),
            !sin_firmar,
            lote,
        ) {
            Ok(msg) => {
                println!("respuesta: {msg}");
                ExitCode::from(OK)
            }
            Err(e) => {
                eprintln!("FALLO al enviar: {e}");
                ExitCode::from(FALLO_ARRANQUE)
            }
        };
    }

    // ── Modo verificar: comprobar la cadena de una serie ─────────
    if quiere_verificar {
        if perfil.shards > 1 {
            let destino = match host_mvm::DestinoShard::abrir(
                destino,
                &ruta_estado,
                perfil.storage,
                perfil.shards,
                solo_lectura,
                perfil.lmdb_nosync,
            ) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("NO ARRANCA: {e}");
                    return ExitCode::from(FALLO_ARRANQUE);
                }
            };
            return verificar_cadena(&destino, &args);
        }
        return verificar_cadena(&destino, &args);
    }

    // ── Modo escucha ─────────────────────────────────────────────
    if quiere_escuchar {
        if !acepta_entrantes {
            eprintln!("NO ARRANCA: role=edge no acepta conexiones entrantes");
            return ExitCode::from(PERFIL_INVALIDO);
        }
        let destino = if perfil.shards <= 1 {
            host_mvm::DestinoShard::de_unico(destino)
        } else {
            match host_mvm::DestinoShard::abrir(
                destino,
                &ruta_estado,
                perfil.storage,
                perfil.shards,
                solo_lectura,
                perfil.lmdb_nosync,
            ) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("NO ARRANCA: {e}");
                    return ExitCode::from(FALLO_ARRANQUE);
                }
            }
        };
        return escuchar(&perfil, destino, &args);
    }

    println!("nada que hacer: usa --escuchar, --enviar <addr> \"^NS(k)=v\" o --verificar");
    ExitCode::from(OK)
}

/// Arranca el nodo servidor: escucha y aplica lo que llega.
fn escuchar(
    perfil: &Profile,
    destino: host_mvm::DestinoShard,
    args: &[String],
) -> ExitCode {
    let (mut servidor, huella) = match nodo::escuchar(perfil, perfil.pin.as_deref()) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("NO ARRANCA: {e}");
            return ExitCode::from(FALLO_ARRANQUE);
        }
    };
    let addr = servidor
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| "?".into());

    println!("ESCUCHANDO en {addr} (udp/quic)");
    println!("huella de mi certificado: {huella}");
    println!("  fija esta huella en el nodo contrario:");
    println!("  ^SYS(\"NET\",\"pin\")=\"{huella}\"  con identity=pin");

    // ── Descubrimiento: anunciar y escuchar en la LAN ─────────────
    // Se abre DESPUÉS de tener la huella: el anuncio la lleva, y ese es el
    // motivo de que el descubrimiento sirva para algo (sin huella, descubrir
    // un nodo es descubrir un desconocido al que aceptar a ciegas).
    let mut descubrimiento = if perfil.discovery == profile::Discovery::Multicast {
        let iface = perfil.interface.clone().unwrap_or_default();
        match descubrir::Descubrimiento::unirse(&perfil.grupo, &iface) {
            Ok(d) => {
                println!(
                    "DESCUBRIMIENTO: grupo {} por interfaz {}",
                    perfil.grupo, iface
                );
                let anuncio = descubrir::Anuncio {
                    version: descubrir::VERSION_ANUNCIO,
                    role: formato_rol(perfil.role).to_string(),
                    quic: servidor
                        .local_addr()
                        .unwrap_or_else(|_| "0.0.0.0:0".parse().unwrap()),
                    huella: huella.clone(),
                };
                match d.anunciar(&anuncio) {
                    Ok(n) => println!("anuncio emitido ({n} bytes)"),
                    Err(e) => println!("AVISO: no se pudo anunciar: {e}"),
                }
                Some(d)
            }
            Err(e) => {
                // Un fallo de descubrimiento NO tumba el nodo: sigue
                // escuchando por si alguien le da la dirección a mano.
                println!("AVISO: descubrimiento no disponible ({e}); sigo escuchando");
                None
            }
        }
    } else {
        println!("DESCUBRIMIENTO: desactivado (discovery=none) — habrá que dar la dirección a mano");
        None
    };

    println!("listo. Ctrl-C para parar.");

    let firmar = perfil.sign == profile::Sign::HashChain;
    if firmar {
        println!("CADENA: sign=hash-chain activo (valor|prev|hash, sello cada 100)");
    }

    // ── Identidad del nodo (identity=pubkey) ─────────────────────
    // La semilla NO viaja en el perfil: es un secreto. Se lee del entorno
    // (LUMEN_NODO_SEMILLA) o de un fichero indicado con --semilla. La clave
    // pública sí está en el perfil y debe coincidir con la semilla: si no,
    // el nodo estaría firmando con una clave distinta de la que publica, y
    // todo lo firmado se rechazaría al verificarlo.
    let mut firmante: Option<identidad::Identidad> = None;
    let mut raiz: Option<String> = None;
    if perfil.identity == profile::Identity::Pubkey {
        let semilla = std::env::var("LUMEN_NODO_SEMILLA")
            .ok()
            .or_else(|| valor_de(&args, "--semilla"));
        let Some(semilla) = semilla else {
            eprintln!("NO ARRANCA: identity=pubkey requiere la semilla del nodo.");
            eprintln!("  defínela en LUMEN_NODO_SEMILLA o pasa --semilla <hex>");
            eprintln!("  (la semilla es SECRETA: no va en la PDB ni en el perfil)");
            return ExitCode::from(FALLO_ARRANQUE);
        };
        let id = match identidad::Identidad::desde_hex(&semilla) {
            Ok(i) => i,
            Err(e) => {
                eprintln!("NO ARRANCA: semilla invalida: {e}");
                return ExitCode::from(FALLO_ARRANQUE);
            }
        };
        // ── La comprobación que evita firmar con la clave equivocada ──
        let publicada = perfil.clave_publica.as_deref().unwrap_or("");
        if !id.clave_publica_hex().eq_ignore_ascii_case(publicada) {
            eprintln!("NO ARRANCA: la semilla NO corresponde a la clave_publica del perfil");
            eprintln!("  semilla produce: {}", id.clave_publica_hex());
            eprintln!("  perfil publica:  {publicada}");
            eprintln!("  (firmar con una clave distinta de la publicada haria que todo se rechazara)");
            return ExitCode::from(FALLO_ARRANQUE);
        }
        // ── Sin cadena no hay nada que firmar ────────────────────────
        if !firmar {
            eprintln!("NO ARRANCA: identity=pubkey requiere sign=hash-chain");
            eprintln!("  la firma cubre el hash de la muestra, que solo existe con cadena");
            return ExitCode::from(PERFIL_INVALIDO);
        }
        println!("IDENTIDAD: pubkey {}", id.clave_publica_hex());
        match perfil.raiz_armador.as_deref() {
            Some(r) if !r.is_empty() => {
                println!("FLOTA: raiz del armador {r}");
                println!("  verificando la ENTRADA: solo se acepta lo firmado por barcos");
                println!("  de esta flota registrados en ^FLOTA(<ns>,<barco>,\"clave\"/\"certificado\")");
                raiz = perfil.raiz_armador.clone();
            }
            _ => println!("FLOTA: sin raiz de armador (identifica, no verifica entrada)"),
        }
        firmante = Some(id);
    }

    // ── Registro de flota (para verificar lo que llega) ──────────
    // Se lee de la PDB al arrancar: ^FLOTA(<ns>,<barco>,"clave") y "certificado".
    let registro = if raiz.is_some() {
        let r = host_mvm::registro_de_flota(destino.host0().host());
        println!("FLOTA: {} barcos en el registro", r.len());
        Some(r)
    } else {
        None
    };

    let mut conexiones = 0usize;
    let mut pares_vistos: Vec<String> = Vec::new();
    let mut ultimo_anuncio = std::time::Instant::now();

    // Auth mutua del handshake (identity=pubkey + peer_pubkey). Se construye
    // una vez: la identidad del nodo no cambia durante la vida del proceso.
    let auth_servidor = if perfil.identity == profile::Identity::Pubkey {
        match firmante.as_ref() {
            Some(id) => {
                // Precedencia: lista explícita de peers > registro ^FLOTA.
                let sin_peers_explicitos =
                    perfil.peer_pubkeys.as_deref().unwrap_or("").trim().is_empty()
                        && perfil.peer_pubkey.as_deref().unwrap_or("").trim().is_empty();
                let cfg = if sin_peers_explicitos && perfil.raiz_armador.is_some() {
                    match registro.as_ref() {
                        Some(reg) => nodo::auth_config_desde_flota(&perfil, id, reg),
                        None => nodo::auth_config_con_identidad(&perfil, id),
                    }
                } else {
                    nodo::auth_config_con_identidad(&perfil, id)
                };
                match cfg {
                    Ok(a) => Some(a),
                    Err(e) => {
                        eprintln!("NO ARRANCA: {e}");
                        return ExitCode::from(FALLO_ARRANQUE);
                    }
                }
            }
            None => None,
        }
    } else {
        None
    };

    // ── Estado compartido entre workers de conexión ──────────────
    // `DestinoShard` ya lleva un mutex por shard; las series distintas pueden
    // escribir en paralelo y el shard 0 conserva ^FLOTA.
    let firmante = std::sync::Arc::new(firmante);
    let registro = std::sync::Arc::new(registro);
    let auth_servidor = std::sync::Arc::new(auth_servidor);
    let raiz = std::sync::Arc::new(raiz);
    let raiz_ml = std::sync::Arc::new(perfil.raiz_armador_ml_dsa.clone());

    loop {
        // ── Anunciar periódicamente y recoger pares ───────────────
        if let Some(ref mut d) = descubrimiento {
            // Re-anunciar cada 10 s: un nodo que arranca después nos encuentra.
            if ultimo_anuncio.elapsed() > std::time::Duration::from_secs(10) {
                let anuncio = descubrir::Anuncio {
                    version: descubrir::VERSION_ANUNCIO,
                    role: formato_rol(perfil.role).to_string(),
                    quic: servidor
                        .local_addr()
                        .unwrap_or_else(|_| "0.0.0.0:0".parse().unwrap()),
                    huella: huella.clone(),
                };
                let _ = d.anunciar(&anuncio);
                ultimo_anuncio = std::time::Instant::now();
            }
            match d.recibir() {
                Ok(Some((a, origen))) => {
                    if descubrir::es_propio(&a, &huella) {
                        // Es nuestro propio anuncio (loopback multicast).
                    } else {
                        let firma = format!("{}|{}", a.quic, a.huella);
                        if !pares_vistos.contains(&firma) {
                            println!("--- PAR DESCUBIERTO (desde {origen}) ---");
                            println!("  escucha en: {}", a.quic);
                            println!("  rol: {}", a.role);
                            println!("  huella: {}", a.huella);
                            println!("  para hablarle con identidad verificada:");
                            println!("  lumen-nodo --enviar {} \"^NS(k)=v\" \\", a.quic);
                            println!("    --set identity=pin --set pin={}", a.huella);
                            pares_vistos.push(firma);
                        }
                    }
                }
                Ok(None) => {}
                Err(e) => println!("AVISO: error leyendo anuncios: {e}"),
            }
        }

        // ── Aceptar conexiones (con timeout corto para no bloquear
        //    el bucle de anuncios) ──────────────────────────────────
        match servidor.aceptar_conexion_con_timeout(std::time::Duration::from_millis(200)) {
            Ok(Some(transporte)) => {
                conexiones += 1;
                let n = conexiones;
                println!("--- conexion #{n} aceptada ---");
                let destino = destino.clone();
                let firmante = firmante.clone();
                let registro = registro.clone();
                let auth_servidor = auth_servidor.clone();
                let raiz = raiz.clone();
                let raiz_ml = raiz_ml.clone();
                std::thread::spawn(move || {
                    let mut transporte = transporte;
                    if let Err(e) = transporte.aceptar_stream() {
                        println!("--- conexion #{n} sin stream: {e} ---");
                        return;
                    }
                    let mut transporte: Box<dyn lumen::transport::Transport> =
                        match auth_servidor.as_ref() {
                            Some(auth) => match lumen::secure::server_accept_authenticated(
                                Box::new(transporte),
                                &[],
                                auth,
                            ) {
                                Ok(t) => {
                                    println!(
                                        "  auth OK (KEM={}, ML-DSA={})",
                                        t.is_pqc(),
                                        t.is_auth_pqc()
                                    );
                                    t
                                }
                                Err(e) => {
                                    println!("--- conexion #{n} RECHAZADA por auth: {e} ---");
                                    return;
                                }
                            },
                            None => Box::new(transporte),
                        };
                    let mut destino = destino;
                    let mut log = |s: &str| println!("  [{n}] {s}");
                    let r = nodo::atender(
                        &mut *transporte,
                        &mut destino,
                        firmar,
                        firmante.as_ref().as_ref(),
                        registro
                            .as_ref()
                            .as_ref()
                            .map(|r| r as &dyn entrada::RegistroFlota),
                        raiz.as_ref().as_deref(),
                        raiz_ml.as_ref().as_deref(),
                        &mut log,
                    );
                    println!(
                        "--- conexion #{n} cerrada: {} aplicados, {} fallidos, \
                         {} bytes, motivo: {} ---",
                        r.frames_aplicados, r.frames_fallidos, r.bytes_entrantes, r.cierre
                    );
                });
            }
            Ok(None) => {}
            Err(e) => {
                eprintln!("AVISO aceptando conexion: {e}");
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
    }
}

/// Genera una identidad de nodo nueva (par Ed25519) y la imprime.
///
/// La SEMILLA es un secreto: quien la tenga puede firmar como este nodo. Se
/// imprime para que el operador la guarde, y se avisa de ello.
fn nueva_identidad() -> ExitCode {
    let id = identidad::Identidad::generar();
    println!("IDENTIDAD NUEVA (Ed25519 + ML-DSA-65)");
    println!("clave_publica:        {}", id.clave_publica_hex());
    println!("clave_publica_ml_dsa: {}", id.clave_publica_ml_dsa_hex());
    println!("semilla:              {}", id.semilla_hex());
    println!();
    println!("  ^SYS(\"NET\",\"identity\")=\"pubkey\"");
    println!("  ^SYS(\"NET\",\"clave_publica\")=\"{}\"", id.clave_publica_hex());
    println!(
        "  (en el OTRO nodo: ^SYS(\"NET\",\"peer_pubkey\")=\"{}\")",
        id.clave_publica_hex()
    );
    println!(
        "  (en el OTRO nodo: ^SYS(\"NET\",\"peer_ml_dsa\")=\"{}\")",
        id.clave_publica_ml_dsa_hex()
    );
    println!();
    println!("AVISO: la semilla es SECRETA. Quien la tenga firma como este nodo.");
    println!("       Guardala fuera del repo y no la pegues en un chat.");
    ExitCode::from(OK)
}

/// Genera una raíz de armador (una identidad más, pero con otro uso).
fn nueva_raiz() -> ExitCode {
    let raiz = identidad::Identidad::generar();
    println!("RAIZ DE ARMADOR (Ed25519 + ML-DSA-65)");
    println!("clave_publica:        {}", raiz.clave_publica_hex());
    println!("clave_publica_ml_dsa: {}", raiz.clave_publica_ml_dsa_hex());
    println!("semilla:              {}", raiz.semilla_hex());
    println!();
    println!("  reparte las claves publicas a tus barcos:");
    println!(
        "  ^SYS(\"NET\",\"raiz_armador\")=\"{}\"",
        raiz.clave_publica_hex()
    );
    println!(
        "  ^SYS(\"NET\",\"raiz_armador_ml_dsa\")=\"{}\"",
        raiz.clave_publica_ml_dsa_hex()
    );
    println!();
    println!("AVISO: la semilla de la raiz es SECRETA y es la llave de toda la flota.");
    println!("       Guardala offline. Si se filtra, hay que reemitir TODOS los");
    println!("       certificados de la flota.");
    ExitCode::from(OK)
}

/// Emite un certificado de flota: firma la clave de un barco con la raíz.
///
/// Uso: `--emitir-certificado --raiz-semilla <hex> --armador <nombre>
///       --barco <nombre> --clave-barco <hex64>`
fn emitir_certificado(_ruta: &str, args: &[String]) -> ExitCode {
    let (Some(semilla), Some(armador), Some(barco), Some(clave)) = (
        valor_de(args, "--raiz-semilla"),
        valor_de(args, "--armador"),
        valor_de(args, "--barco"),
        valor_de(args, "--clave-barco"),
    ) else {
        eprintln!(
            "--emitir-certificado necesita --raiz-semilla <hex> --armador <n> \
             --barco <n> --clave-barco <hex64>"
        );
        return ExitCode::from(FALLO_ARRANQUE);
    };
    let raiz = match identidad::Identidad::desde_hex(&semilla) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("raiz invalida: {e}");
            return ExitCode::from(FALLO_ARRANQUE);
        }
    };
    match identidad::CertificadoFlota::emitir(&raiz, &armador, &barco, &clave) {
        Ok(cert) => {
            println!("CERTIFICADO DE FLOTA");
            println!("{}", cert.a_texto());
            println!();
            println!("  en el barco:  ^SYS(\"NET\",\"certificado_flota\")=\"<esa linea>\"");
            ExitCode::from(OK)
        }
        Err(e) => {
            eprintln!("no se pudo emitir: {e}");
            ExitCode::from(FALLO_ARRANQUE)
        }
    }
}

/// Verifica un certificado de flota contra una raíz.
fn verificar_certificado_cli(_ruta: &str, args: &[String]) -> ExitCode {
    let (Some(cert_txt), Some(raiz)) = (
        valor_de(args, "--certificado"),
        valor_de(args, "--raiz-armador"),
    ) else {
        eprintln!("--verificar-certificado necesita --certificado <linea> --raiz-armador <hex64>");
        return ExitCode::from(FALLO_ARRANQUE);
    };
    let cert = match identidad::CertificadoFlota::desde_texto(&cert_txt) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("certificado ilegible: {e}");
            return ExitCode::from(FALLO_ARRANQUE);
        }
    };
    let raiz_ml = valor_de(args, "--raiz-armador-ml-dsa");
    let comprobacion = match raiz_ml.as_deref() {
        Some(ml) => cert.verificar_con_raiz_completa(&raiz, Some(ml)),
        None => cert.verificar_con_raiz(&raiz),
    };
    match comprobacion {
        Ok(()) => {
            println!("CERTIFICADO VALIDO");
            println!("  armador: {}", cert.armador);
            println!("  barco:   {}", cert.barco);
            println!("  clave:   {}", cert.clave_barco);
            if cert.firma_ml_dsa_raiz.is_some() && raiz_ml.is_none() {
                println!("  AVISO: certificado v2; pase --raiz-armador-ml-dsa para verificar la firma ML-DSA");
            }
            ExitCode::from(OK)
        }
        Err(e) => {
            println!("CERTIFICADO RECHAZADO");
            println!("  {e}");
            ExitCode::from(FALLO_ARRANQUE)
        }
    }
}

/// Registra un barco en la flota local: `^FLOTA(<barco>, "clave"|"certificado")`.
///
/// Es una orden **local** a propósito: si un par pudiera registrar barcos por
/// red, se registraría a sí mismo y la verificación de entrada no serviría de
/// nada. Solo el operador del nodo toca este registro.
fn registrar_barco(destino: &mut host_mvm::DestinoMvm, args: &[String]) -> ExitCode {
    use lumen_nodo_lib::destino::Destino;
    let (Some(barco), Some(clave), Some(cert)) = (
        valor_de(args, "--barco"),
        valor_de(args, "--clave-barco"),
        valor_de(args, "--certificado"),
    ) else {
        eprintln!(
            "--registrar-barco necesita --barco <n> --clave-barco <hex64> \
             --certificado \"<linea del certificado>\""
        );
        return ExitCode::from(FALLO_ARRANQUE);
    };

    // Validar antes de escribir: un certificado mal formado en el registro
    // haría fallar TODA la verificación de ese barco, y el error aparecería
    // mucho después, al recibir tráfico.
    let c = match identidad::CertificadoFlota::desde_texto(&cert) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("certificado ilegible: {e}");
            return ExitCode::from(FALLO_ARRANQUE);
        }
    };
    if !c.clave_barco.eq_ignore_ascii_case(&clave) {
        eprintln!("la clave no coincide con la del certificado:");
        eprintln!("  --clave-barco:  {clave}");
        eprintln!("  certificado:    {}", c.clave_barco);
        return ExitCode::from(FALLO_ARRANQUE);
    }

    if let Err(e) = destino.set(
        host_mvm::NS_FLOTA,
        &[barco.clone(), "clave".into()],
        &clave,
    ) {
        eprintln!("no se pudo escribir la clave: {e}");
        return ExitCode::from(FALLO_ARRANQUE);
    }
    if let Err(e) = destino.set(
        host_mvm::NS_FLOTA,
        &[barco.clone(), "certificado".into()],
        &cert,
    ) {
        eprintln!("no se pudo escribir el certificado: {e}");
        return ExitCode::from(FALLO_ARRANQUE);
    }

    // Un alta/renovación del barco lo deja activo; la revocación es explícita.
    let _ = destino.set(
        host_mvm::NS_FLOTA,
        &[barco.clone(), "revocado".into()],
        "0",
    );

    if let Some(ml) = valor_de(args, "--ml-dsa") {
        let ml = ml.trim().to_string();
        if ml.len() != 3904 || !ml.chars().all(|c| c.is_ascii_hexdigit()) {
            eprintln!("--ml-dsa mal formada: se esperan 3904 hex (clave ML-DSA-65)");
            return ExitCode::from(FALLO_ARRANQUE);
        }
        if let Err(e) = destino.set(
            host_mvm::NS_FLOTA,
            &[barco.clone(), "ml_dsa".into()],
            &ml,
        ) {
            eprintln!("no se pudo escribir la clave ML-DSA: {e}");
            return ExitCode::from(FALLO_ARRANQUE);
        }
    }

    println!("BARCO REGISTRADO en ^FLOTA");
    println!("  barco:   {barco}");
    println!("  armador: {}", c.armador);
    println!("  clave:   {}", c.clave_barco);
    ExitCode::from(OK)
}

/// Rotación de la raíz del armador: reemite todos los certificados v2 con una
/// raíz nueva, conservando las claves de los barcos.
fn rotar_raiz(destino: &mut host_mvm::DestinoMvm, args: &[String]) -> ExitCode {
    use lumen_nodo_lib::destino::Destino;

    let reg = host_mvm::registro_de_flota(destino.host());
    let nuevo = identidad::Identidad::generar();
    let armador_defecto = valor_de(args, "--armador").unwrap_or_else(|| "Armadora".into());
    let mut reemitidos = 0usize;

    for (barco, info) in reg.barcos() {
        let armador = identidad::CertificadoFlota::desde_texto(&info.certificado)
            .map(|c| c.armador)
            .unwrap_or_else(|_| armador_defecto.clone());
        let cert = match identidad::CertificadoFlota::emitir(
            &nuevo,
            &armador,
            barco,
            &info.clave,
        ) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("no se pudo reemitir el certificado de '{barco}': {e}");
                return ExitCode::from(FALLO_ARRANQUE);
            }
        };
        if let Err(e) = destino.set(
            host_mvm::NS_FLOTA,
            &[barco.clone(), "certificado".into()],
            &cert.a_texto(),
        ) {
            eprintln!("no se pudo guardar el certificado de '{barco}': {e}");
            return ExitCode::from(FALLO_ARRANQUE);
        }
        reemitidos += 1;
    }

    println!("RAIZ DE ARMADOR ROTADA");
    println!("clave_publica:        {}", nuevo.clave_publica_hex());
    println!("clave_publica_ml_dsa: {}", nuevo.clave_publica_ml_dsa_hex());
    println!("semilla:              {}", nuevo.semilla_hex());
    println!("certificados reemitidos: {reemitidos}");
    println!();
    println!("  actualiza el perfil de los hubs:");
    println!(
        "  --set raiz_armador={} --set raiz_armador_ml_dsa={}",
        nuevo.clave_publica_hex(),
        nuevo.clave_publica_ml_dsa_hex()
    );
    println!("  la raiz anterior deja de valer: no hay downgrade.");
    println!("  AVISO: la semilla de la raiz es SECRETA; guardala offline.");
    ExitCode::from(OK)
}

fn ahora_epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Revoca (`revocar=true`) o reactiva un barco en `^FLOTA`.
fn revocar_barco(
    destino: &mut host_mvm::DestinoMvm,
    args: &[String],
    revocar: bool,
) -> ExitCode {
    use lumen_nodo_lib::destino::Destino;

    let Some(barco) = valor_de(args, "--barco") else {
        eprintln!("--revocar-barco/--reactivar-barco necesita --barco <nombre>");
        return ExitCode::from(FALLO_ARRANQUE);
    };
    if destino
        .leer(host_mvm::NS_FLOTA, &[barco.clone(), "clave".into()])
        .is_none()
    {
        eprintln!("el barco '{barco}' no esta en ^FLOTA");
        return ExitCode::from(FALLO_ARRANQUE);
    }

    let valor = if revocar { "1" } else { "0" };
    if let Err(e) = destino.set(
        host_mvm::NS_FLOTA,
        &[barco.clone(), "revocado".into()],
        valor,
    ) {
        eprintln!("no se pudo escribir revocado: {e}");
        return ExitCode::from(FALLO_ARRANQUE);
    }
    if revocar {
        let _ = destino.set(
            host_mvm::NS_FLOTA,
            &[barco.clone(), "revocado_en".into()],
            &ahora_epoch().to_string(),
        );
        if let Some(motivo) = valor_de(args, "--motivo") {
            let _ = destino.set(
                host_mvm::NS_FLOTA,
                &[barco.clone(), "revocado_motivo".into()],
                &motivo,
            );
        }
    } else {
        let _ = destino.set(
            host_mvm::NS_FLOTA,
            &[barco.clone(), "revocado_en".into()],
            "",
        );
        let _ = destino.set(
            host_mvm::NS_FLOTA,
            &[barco.clone(), "revocado_motivo".into()],
            "",
        );
    }

    println!(
        "{}: '{}'{}",
        if revocar { "REVOCADO" } else { "REACTIVADO" },
        barco,
        if revocar {
            " (dejara de autenticar en el proximo arranque/recarga)"
        } else {
            ""
        }
    );
    ExitCode::from(OK)
}

/// El rol como texto para el anuncio.
fn formato_rol(rol: profile::Role) -> &'static str {
    match rol {
        profile::Role::Hub => "hub",
        profile::Role::Store => "store",
        profile::Role::Edge => "edge",
    }
}

/// Verifica la cadena de una serie leída de la PDB.
///
/// Uso: `--verificar --serie "^FLOTA(BARCO,lat)"`
/// Lectura de una serie, para verificar tanto un almacén único como shardeado.
trait LeerSeries {
    fn leer_serie(&self, ns: &str, subs: &[String]) -> Option<String>;
}

impl LeerSeries for host_mvm::DestinoMvm {
    fn leer_serie(&self, ns: &str, subs: &[String]) -> Option<String> {
        self.leer(ns, subs)
    }
}

impl LeerSeries for host_mvm::DestinoShard {
    fn leer_serie(&self, ns: &str, subs: &[String]) -> Option<String> {
        self.leer(ns, subs)
    }
}

fn verificar_cadena<D: LeerSeries>(destino: &D, args: &[String]) -> ExitCode {
    let Some(serie) = valor_de(args, "--serie") else {
        eprintln!("--verificar necesita --serie \"^NS(clave,campo)\" (sin el numero)");
        return ExitCode::from(FALLO_ARRANQUE);
    };
    let serie = serie.trim().trim_start_matches('^').to_string();
    let (ns, resto) = match serie.split_once('(') {
        Some((n, r)) => (n.to_string(), r.trim_end_matches(')').to_string()),
        None => {
            eprintln!("--serie debe tener forma ^NS(clave,campo)");
            return ExitCode::from(FALLO_ARRANQUE);
        }
    };
    let clave: Vec<String> = if resto.trim().is_empty() {
        Vec::new()
    } else {
        resto.split(',').map(|s| s.trim().to_string()).collect()
    };

    // Recorrer 1..N. La serie puede empezar en 1; se corta tras dos ausencias
    // consecutivas (el final de la serie).
    let mut muestras: Vec<(u64, String)> = Vec::new();
    let mut huecos = 0u32;
    for n in 1u64..=1_000_000 {
        let mut subs = clave.clone();
        subs.push(n.to_string());
        match destino.leer_serie(&ns, &subs) {
            Some(v) => {
                muestras.push((n, v));
                huecos = 0;
            }
            None => {
                if muestras.is_empty() {
                    if n > 1000 {
                        break;
                    }
                } else {
                    huecos += 1;
                    if huecos >= 2 {
                        break;
                    }
                }
            }
        }
    }

    if muestras.is_empty() {
        println!("serie ^{ns}({}) vacia o inexistente", clave.join(","));
        return ExitCode::from(OK);
    }

    println!(
        "verificando ^{ns}({}) — {} muestras leidas (n={}..{})",
        clave.join(","),
        muestras.len(),
        muestras.first().map(|(n, _)| *n).unwrap_or(0),
        muestras.last().map(|(n, _)| *n).unwrap_or(0)
    );

    // Si se pide autoría, la firma es obligatoria.
    let clave_pub = valor_de(args, "--clave-publica");
    let clave_ml = valor_de(args, "--clave-publica-ml-dsa");
    if let Some(ref c) = clave_pub {
        println!("autoría: exigiendo firmas de la clave {c}");
    }
    if let Some(ref c) = clave_ml {
        println!("autoría: exigiendo también ML-DSA de la clave {}", &c[..16.min(c.len())]);
    }

    let v = if clave_ml.is_some() {
        cadena::verificar_con_clave_completa(
            &muestras,
            clave_pub.as_deref(),
            clave_ml.as_deref(),
            &ns,
            &clave,
        )
    } else {
        cadena::verificar_con_clave(&muestras, clave_pub.as_deref(), &ns, &clave)
    };
    match &v.problema {
        None => {
            println!(
                "RESULTADO: INTEGRA — {} muestras en cadena, {} sellos de bloque, {} firmas",
                v.muestras_ok, v.sellos_ok, v.firmas_ok
            );
            ExitCode::from(OK)
        }
        Some(p) => {
            println!("RESULTADO: ROTA");
            println!("  {p}");
            ExitCode::from(FALLO_ARRANQUE)
        }
    }
}

/// Manda una escritura a otro nodo y espera la respuesta.
///
/// Si `semilla` está presente, la muestra se **firma y encadena** antes de
/// salir: es lo que hace un barco al publicar telemetría en un nodo de flota.
/// Sin semilla, el valor se manda crudo (válido solo contra nodos que no
/// verifican entrada).
fn enviar(
    perfil: &Profile,
    addr: &str,
    carga_txt: &str,
    estado: &mut host_mvm::DestinoMvm,
    semilla: Option<&str>,
    firmar_muestra: bool,
    lote: usize,
) -> Result<String, String> {
    use lumen::frame::{self, ParseResult};
    use lumen_nodo_lib::cadena::EstadoCadena;
    use lumen_znet::{ddp_to_frame, frame_to_ddp, msg_type, DdpMessage};

    // Validar la carga ANTES de salir: no mandamos basura a la red.
    let w = aplicar::parsear_set(carga_txt.as_bytes()).map_err(|e| e.to_string())?;

    // ── Encadenar y firmar (N muestras consecutivas) ─────────────
    let lote = lote.max(1);
    let (serie, numero_base) =
        cadena::Serie::desde_subs(&w.ns, &w.subs).map_err(|e| e.to_string())?;
    let id = if firmar_muestra {
        semilla
            .map(|sem| {
                identidad::Identidad::desde_hex(sem)
                    .map_err(|e| format!("semilla invalida: {e}"))
            })
            .transpose()?
    } else {
        None
    };
    let mut cargas: Vec<Vec<u8>> = Vec::with_capacity(lote);
    for j in 0..lote {
        let numero = numero_base + j as u64;
        let mut subs_j = w.subs.clone();
        *subs_j.last_mut().expect("una muestra necesita subindices") = numero.to_string();
        let carga = if let Some(id) = &id {
            let prev = estado.hash_ultimo(&serie).unwrap_or_default();
            let m = cadena::encadenar(&prev, &w.valor).map_err(|e| e.to_string())?;
            let msg = cadena::MuestraFirmada::mensaje_canonico_v2(&w.ns, &subs_j, &m.hash);
            let mf = cadena::MuestraFirmada {
                cadena: m.clone(),
                firma: id.firmar_hex(&msg),
                firma_ml_dsa: Some(id.firmar_ml_dsa_hex(&msg)),
            };
            estado
                .guardar(&serie, numero, &m.hash)
                .map_err(|e| format!("guardar estado: {e}"))?;
            format!("{}|{}|{}", w.ns, subs_j.join(","), mf.a_texto()).into_bytes()
        } else {
            carga_txt.as_bytes().to_vec()
        };
        cargas.push(carga);
    }

    let mut cliente = nodo::conectar_como_cliente(perfil, semilla)?;
    let transporte = cliente
        .connect(addr)
        .map_err(|e| format!("conectar {addr}: {e}"))?;

    // Con identity=pubkey el canal se autentica con Ed25519 sobre el
    // transcript del handshake; sin peer_pubkey no se llega aquí.
    let mut transporte: Box<dyn lumen::transport::Transport> =
        if perfil.identity == profile::Identity::Pubkey {
            let auth = nodo::auth_config(perfil, semilla)?;
            let t = lumen::secure::client_connect_authenticated(Box::new(transporte), &[], &auth)
                .map_err(|e| format!("auth con {addr}: {e}"))?;
            println!(
                "  auth OK (KEM={}, ML-DSA={})",
                t.is_pqc(),
                t.is_auth_pqc()
            );
            t
        } else {
            Box::new(transporte)
        };

    let mut ultimo = String::new();
    for (j, carga) in cargas.into_iter().enumerate() {
        let msg = DdpMessage::new(msg_type::DATA, 1, 1, 0, carga);
        let (ft, fl, p) = ddp_to_frame(&msg);
        let mut out = vec![0u8; frame::build_size(p.len())];
        let n = frame::build(ft, fl, &p, &mut out);
        transporte
            .write_all(&out[..n])
            .and_then(|_| transporte.flush())
            .map_err(|e| format!("escribir lote {j}: {e}"))?;

        let mut buf = Vec::new();
        let inicio = std::time::Instant::now();
        let texto = loop {
            if inicio.elapsed() > std::time::Duration::from_secs(15) {
                return Err(format!("timeout esperando respuesta del lote {j}"));
            }
            let mut chunk = [0u8; 4096];
            let m = transporte
                .read(&mut chunk)
                .map_err(|e| format!("leer lote {j}: {e}"))?;
            if m == 0 {
                return Err(format!("el par cerro antes de responder al lote {j}"));
            }
            buf.extend_from_slice(&chunk[..m]);
            if let ParseResult::Complete { frame, .. } = frame::parse(&buf) {
                let r = frame_to_ddp(frame.frame_type, frame.payload)
                    .map_err(|e| format!("respuesta no es DDP: {e}"))?;
                break match r.kind {
                    msg_type::SUCCESS => "SUCCESS (aplicado por el par)".to_string(),
                    msg_type::FAILURE => {
                        return Err(format!(
                            "lote {j} rechazado: {}",
                            String::from_utf8_lossy(&r.body)
                        ))
                    }
                    msg_type::EMPTY => "EMPTY (frame ignorado)".to_string(),
                    other => format!("tipo 0x{other:02x}"),
                };
            }
        };
        ultimo = texto;
    }
    Ok(if lote == 1 {
        ultimo
    } else {
        format!("{ultimo} ({lote} muestras)")
    })
}

/// Valor de un `--flag <valor>`.
fn valor_de(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|p| args.get(p + 1))
        .cloned()
}

/// Primer argumento que no empieza por `--` y no es valor de otro flag.
fn valor_posicional(args: &[String]) -> Option<String> {
    let con_valor = ["--pdb", "--set", "--almacen", "--enviar", "--serie", "--lote"];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if con_valor.contains(&a.as_str()) {
            i += 2;
            continue;
        }
        if !a.starts_with("--") {
            return Some(a.clone());
        }
        i += 1;
    }
    None
}

fn imprimir_ayuda() {
    println!(
        r#"lumen-nodo — nodo LUMEN (ADR-002: un binario, varias filas)

  --perfil                imprime el perfil resuelto y los avisos
  --seco                  valida el perfil y sale sin abrir sockets
  --escuchar              arranca el nodo: escucha y aplica lo que llega
  --enviar <addr> "<set>" manda una escritura a otro nodo y espera respuesta
  --lote <N>              con --enviar: N muestras consecutivas en la misma conexión
  --sin-firmar            con --enviar: autentica el canal pero no firma la muestra
  --verificar             verifica la cadena de una serie (con --serie)
  --serie "^NS(clave)"    serie a verificar, sin el numero de muestra
  --clave-publica <hex64> exige firma Ed25519 de esa clave
  --clave-publica-ml-dsa <hex3904> exige también firma ML-DSA (muestras v2)
  --pdb <ruta>            lee el perfil de ^SYS("NET",...) de esa PDB
  --almacen <ruta>        donde guarda el estado (fichero sqlite / dir lmdb)
  --set k=v               override de un campo del perfil (repetible)
  --registrar-barco       alta local en ^FLOTA: --barco <n> --clave-barco <hex> --certificado <linea> [--ml-dsa <hex>]
  --rotar-raiz            reemite certificados v2 con una raiz nueva; requiere --almacen/--pdb
  --revocar-barco         marca un barco como revocado: --barco <n> [--motivo <texto>]
  --reactivar-barco       vuelve a activar un barco revocado: --barco <n>
  -h, --ayuda             esta ayuda

Campos: mode role discovery transport identity sign auth storage pin peer_pubkey peer_ml_dsa peer_pubkeys peer_ml_dsas raiz_armador raiz_armador_ml_dsa shards lmdb_nosync listen interface grupo
Valores válidos (solo si el código existe):
  mode        lan | wan | offline
  role        hub | store | edge
  discovery   none | multicast | seeds*
  transport   quic | shm
  identity    none | pin | pubkey
  sign        none | hash-chain
  auth        hmac | macaroon | dev
  storage     lmdb | sqlite
  shards      numero de almacenes independientes (1-64); reparte series por hash
  lmdb_nosync true|false  solo LMDB: sin fsync por escritura (benchmarks; no produccion)
  pin         sha256 hex (64) del certificado del par, si identity=pin
  peer_pubkey clave ed25519 (64 hex) esperada del par; activa auth mutua del handshake
  peer_ml_dsa clave ML-DSA-65 (3904 hex) esperada del par; activa auth híbrida PQC
  peer_pubkeys lista de claves Ed25519 autorizadas (64 hex separadas por comas); multi-peer
  peer_ml_dsas lista de claves ML-DSA-65 por peer (3904 hex o none, separadas por comas)
  raiz_armador clave ed25519 (64 hex) de la raiz; con identity=pubkey y sin peers
               explicitos, el hub autoriza desde ^FLOTA (certificado + ML-DSA opcional)
  interface   IPv4 local por la que anunciar (requerido si discovery=multicast)
  * = no implementado: el binario lo dice y NO arranca

Ejemplos:
  lumen-nodo --perfil --pdb pdb-data/lumen-pdb.db
  lumen-nodo --escuchar --almacen D:/nodo --set identity=pin --set pin=<hex>
  lumen-nodo --escuchar --almacen D:/nodo --set identity=pubkey \
    --set clave_publica=<hex> --set peer_pubkey=<hex> --set sign=hash-chain
    (para auth PQC añade --set peer_ml_dsa=<3904 hex>)
    (hub multi-peer: --set peer_pubkeys=<hex1>,<hex2> --set peer_ml_dsas=<ml1>,<ml2>)
    (con LUMEN_NODO_SEMILLA=<hex> en el entorno)
  lumen-nodo --escuchar --almacen D:/nodo --set sign=hash-chain
  lumen-nodo --enviar 203.0.113.10:9443 "^FLOTA(BARCO,lat,1)=41.38"
  lumen-nodo --verificar --serie "^FLOTA(BARCO,lat)" --almacen D:/nodo
"#
    );
}
