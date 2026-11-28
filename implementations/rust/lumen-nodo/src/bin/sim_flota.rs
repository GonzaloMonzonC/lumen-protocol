//! `sim-flota` — nodos reales escribiendo Y replicando a un hub por QUIC.
//!
//! ## Qué es
//!
//! El escenario del paper: una flota que converge. Cada nodo escribe su
//! telemetría en su LMDB **y la manda a un hub** que la verifica, comprueba la
//! pertenencia a la flota y la guarda.
//!
//! ## Modos
//!
//! ```text
//! sim-flota hub <puerto> <dir> <n-barcos> <raiz-priv-hex>
//!     Escucha, acepta flotas, verifica y guarda. Imprime el resumen.
//!
//! sim-flota barco <addr-hub> <dir> <n-muestras> <nome-del-barco> <raiz-priv>
//!     Escribe N muestras firmadas y las replica al hub.
//! ```
//!
//! Sin firma de flota todavía no se puede: la raíz del armador certifica al
//! barco, y el hub comprueba la pertenencia. Aquí se usa la identidad directa
//! para medir el circuito completo.

use lumen_mlight::Host;
use lumen_nodo_lib::escritura::Escritor;
use lumen_nodo_lib::hechos_store;
use lumen_nodo_lib::hechos_wire;
use lumen_nodo_lib::identidad::Identidad;
use lumen_nodo_lib::replicacion::{Hecho, PerfilReplicacion};
use lumen_znet::{QuicZnet, Znet};

fn ahora() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros())
        .unwrap_or(0)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 2 {
        eprintln!("uso: {} hub|barco ...", a[0]);
        std::process::exit(2);
    }
    match a[1].as_str() {
        "hub" => hub(&a),
        "barco" => barco(&a),
        // Trae los hechos de otro nodo y los funde en el store local.
        // Es el paso de RECONVERGENCIA tras una particion.
        "reunir" => reunir(&a),
        // Lee el store en disco y dice qué hay: catálogo + hechos por serie.
        // Sirve para VERIFICAR el resultado de una reconvergencia sin abrir hub.
        "estado" => estado(&a),
        // Genera una raiz de armador nueva e imprime su clave privada en hex.
        // El orquestador la usa para hub y barcos.
        "raiz" => {
            let id = Identidad::generar();
            println!("{}", id.semilla_hex());
        }
        otro => {
            eprintln!("modo desconocido: {otro}");
            std::process::exit(2);
        }
    }
}

/// El hub: acepta barcos, verifica y guarda.
/// El hub: acepta barcos, verifica y guarda.
///
/// ## Por que un hilo por conexion
///
/// accept() bloquea y pump() espera datos. Si se atiende una conexion de
/// principio a fin antes de volver a accept(), los demas barcos se encuentran
/// el puerto sin atender y salta ConnectionRefused. Con 20 barcos a la vez eso
/// pasa siempre.
fn hub(a: &[String]) {
    if a.len() < 5 {
        eprintln!("uso: {} hub <puerto> <dir> <n-barcos-esperados>", a[0]);
        std::process::exit(2);
    }
    let puerto: u16 = a[2].parse().expect("puerto");
    let dir = a[3].clone();
    let esperados: usize = a[4].parse().expect("n-barcos");

    // La raiz del armador. En una flota real la tiene el armador, no el hub;
    // aqui la tiene el hub para poder emitir los certificados de los barcos de
    // simulacion. El hub NO la usa para verificar: para eso usa la publica.
    let raiz_priv = a[5].clone();
    let armador = Identidad::desde_hex(&raiz_priv).expect("raiz del armador");
    let raiz_pub = armador.clave_publica_hex();

    let (mut ep, huella) = lumen::quic::server_with_pin(&format!("127.0.0.1:{puerto}"))
        .expect("servidor quic");
    println!("LISTO {} {}", ep.local_addr().expect("addr"), huella);

    // UN SOLO host para todo el hub.
    //
    // LMDB no admite el mismo entorno abierto dos veces en un proceso: si cada
    // hilo abre el suyo, se quedan esperandose y el hub se CUELGA. Por eso el
    // host vive en el hilo principal y los hilos de red le pasan los hechos por
    // un canal. Asi la RAM del hub no crece con el volumen: cada lote se guarda
    // y se suelta.
    let mut host = lumen_mlight::MemoryHost::from_lmdb_con_durabilidad(&dir, true)
        .expect("lmdb hub");

    let t0 = ahora();
    let mut total_aceptados = 0usize;
    let mut total_rechazados = 0usize;
    let mut total_conflictos = 0usize;
    let mut total_cuarentena = 0usize;
    let mut total_conflictos_persistidos = 0usize;
    let mut barcos = 0usize;

    // Un canal por conexion, guardado junto a su hilo.
    // `Option` para poder extraer una conexion ya recogida SIN desplazar el
    // vector: los indices de `contabilidad` y `certificados` dependen de que
    // cada posicion siga significando la misma conexion.
    type Pendiente = Option<(
        std::thread::JoinHandle<(usize, Option<String>, Option<String>)>,
        std::sync::mpsc::Receiver<Vec<lumen_znet::DdpMessage>>,
    )>;
    let mut pendientes: Vec<Pendiente> = Vec::new();

    // Se aceptan  barcos MAS conexiones de reconvergencia: el hub no
    // puede cerrar al recibir el ultimo barco o no aceptaria la reunion.
    let margen_extra: usize = std::env::var("LUMEN_MARGEN_CONEXIONES")
        .ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    while barcos < esperados + margen_extra {
        // aceptar_conexion() vuelve en cuanto termina el handshake, SIN esperar
        // al primer stream. Con accept() el hub se quedaba clavado esperando
        // datos de un barco mientras los demas recibian ConnectionRefused.
        let conexion = match ep.aceptar_conexion() {
            Ok(t) => t,
            Err(e) => {
                eprintln!("accept: {e:?}");
                break;
            }
        };
        barcos += 1;

        let (tx, rx) = std::sync::mpsc::channel::<Vec<lumen_znet::DdpMessage>>();
        let mut t = conexion;
        // Lector para atender pedidos de reconvergencia (CATALOGO y SERIE).
        //
        // CLAVE: es un CLON del host, no una reapertura. `heed` registra los
        // entornos abiertos por proceso y `EnvOpenOptions::open()` NO reutiliza
        // el existente: reabrir falla con "environment already open in this
        // program" aunque las opciones sean identicas. `LmdbStore: Clone`
        // comparte el `Env` (Arc interno), asi que un clon lee sin reabrir y ve
        // lo que el principal escriba DESPUES del clon.
        //
        // Medido en tests/lmdb_multihilo.rs: lectura por clon OK, y ve las
        // escrituras posteriores (12 de 12).
        let host_lector = host.clone();
        let hilo = std::thread::spawn(move || -> (usize, Option<String>, Option<String>) {
            let mut znet = Znet::new();
            znet.init();
            if let Err(e) = t.aceptar_stream() {
                eprintln!("stream: {e:?}");
            }
            let mut qz = QuicZnet::new(t);
            let mut lote: Vec<lumen_znet::DdpMessage> = Vec::new();
            let mut recibidos = 0usize;
            let mut primer_nodo: Option<String> = None;
            let mut error: Option<String> = None;

            // Antes habia un contador `sin_datos` que cortaba a las 6000 vueltas
            // sin datos. Era una HEURISTICA para adivinar el cierre, y con
            // volumen alto cortaba conexiones vivas.
            //
            // Ahora `poll_estado` distingue Vacio de Cerrado: se drena mientras
            // la conexion viva, y se para SOLO cuando el par cierra de verdad.
            let mut vueltas_vacias = 0u32;
            loop {
                // Primero enviar lo pendiente (el hub responde ACK por ventana).
                let _ = qz.flush(&mut znet);
                let lectura = match qz.poll_estado(&mut znet) {
                    Ok(l) => l,
                    Err(e) => {
                        error = Some(format!("{e:?}"));
                        break;
                    }
                };
                match lectura {
                    lumen_znet::Lectura::Cerrado => break,
                    lumen_znet::Lectura::Vacio => {
                        // Sin datos AHORA, pero la conexion vive. Se espera un
                        // poco para no girar en vacio, sin limite de vueltas:
                        // el FIN del barco o el cierre del stream deciden.
                        vueltas_vacias += 1;
                        std::thread::sleep(std::time::Duration::from_millis(2));
                        // Red de seguridad anti-bloqueo: 60 s sin nada.
                        if vueltas_vacias > 30_000 {
                            error = Some("60 s sin datos ni cierre".into());
                            break;
                        }
                    }
                    lumen_znet::Lectura::Datos(_) => {
                        vueltas_vacias = 0;
                    }
                }
                let mut fin = false;
                // Drenar TODA la cola antes de mirar FIN: si se corta al verlo,
                // los del mismo lote detras de el se pierden en silencio.
                while let Some(m) = znet.recv() {
                    if m.body.as_slice() == b"FIN" {
                        fin = true;
                        continue;
                    }
                    lote.push(m);
                }
                // ── Servicio de reconvergencia ────────────────────────────────
                //
                // Un nodo partido pide (a) el catalogo de lo que tenemos y (b)
                // series concretas. Se atiende con `host_lector`, el clon que
                // comparte el Env con el principal: no reabre LMDB.
                //
                // Se atiende ANTES que los hechos porque estos mensajes no son
                // hechos y no deben contarse en el ACK (desalinearian la
                // ventana, igual que el certificado).
                let pide_catalogo = lote.iter().any(hechos_wire::es_peticion_catalogo);
                let pedidos: Vec<(String, String)> = lote
                    .iter()
                    .filter_map(|m| hechos_wire::peticion_de_serie(m))
                    .collect();

                if pide_catalogo || !pedidos.is_empty() {
                    if pide_catalogo {
                        let msgs = hechos_wire::mensajes_de_catalogo(&host_lector);
                        println!("SERVICIO catalogo -> {} series", msgs.len().saturating_sub(1));
                        for r in msgs {
                            let _ = znet.reply(0u16, lumen_znet::ZnetReply::Data(r.body));
                        }
                    }
                    for (nodo_pedido, serie) in &pedidos {
                        let msgs = hechos_wire::mensajes_de_serie(&host_lector, nodo_pedido, serie, "");
                        println!(
                            "SERVICIO {nodo_pedido}:{serie} -> {} hechos",
                            msgs.len().saturating_sub(1)
                        );
                        for r in msgs {
                            let _ = znet.reply(0u16, lumen_znet::ZnetReply::Data(r.body));
                        }
                    }
                    let _ = qz.flush(&mut znet);

                    // Lo que no sea peticion de servicio se trata como hechos.
                    lote.retain(|m| {
                        !hechos_wire::es_peticion_catalogo(m)
                            && hechos_wire::peticion_de_serie(m).is_none()
                    });
                    if lote.is_empty() {
                        continue;
                    }
                }

                if !lote.is_empty() {
                    if primer_nodo.is_none() {
                        if let Some(h) = lote.iter().find_map(|m| hechos_wire::hecho_de_mensaje(m)) {
                            primer_nodo = Some(h.nodo.clone());
                        }
                    }
                    // Contar solo HECHOS: el certificado no es un hecho y el
                    // barco no lo espera en el ACK. Contarlo desalinea la
                    // ventana y el barco se queda esperando un numero que no
                    // va a llegar nunca.
                    let n_cert = lote
                        .iter()
                        .filter(|m| hechos_wire::certificado_de_mensaje(m).is_some())
                        .count();
                    recibidos += lote.len() - n_cert;
                    if tx.send(std::mem::take(&mut lote)).is_err() {
                        break;
                    }
                    lote = Vec::new();
                    // ACK POR VENTANA: el barco espera esto antes de mandar la
                    // siguiente. Sin ACK por lote, el emisor llena la ventana de
                    // QUIC y se bloquea, y el hub nunca termina de leer.
                    let ack = format!("ACK {recibidos}").into_bytes();
                    let _ = znet.reply(0u16, lumen_znet::ZnetReply::Data(ack));
                    if qz.flush(&mut znet).is_err() {
                        break;
                    }
                }
                if fin {
                    break;
                }
            }

            // ACK: el barco espera esto antes de cerrar. Sin el, su proceso
            // termina y se pierden los hechos que aun no se habian leido.
            let ack = format!("ACK {recibidos}").into_bytes();
            let _ = znet.reply(0u16, lumen_znet::ZnetReply::Data(ack));
            let _ = qz.flush(&mut znet);
            (recibidos, error, primer_nodo)
        });

        // NO se espera aqui: esperar convertiria el bucle en secuencial.
        pendientes.push(Some((hilo, rx)));

    }

    // Contabilidad por conexion, para poder drenar en cualquier orden sin
    // perder los totales: cada lote suma en su casilla.
    let mut contabilidad: Vec<Contabilidad> = (0..pendientes.len()).map(|_| Contabilidad::default()).collect();
    // Certificado de flota de cada conexion (llega dentro de los mensajes).
    let mut certificados: std::collections::HashMap<usize, lumen_nodo_lib::identidad::CertificadoFlota> =
        std::collections::HashMap::new();
    // Conexiones ya terminadas: (indice, recibidos, error, nodo detectado).
    let mut recogidos: Vec<(usize, usize, Option<String>, Option<String>)> = Vec::new();

    // ── BUCLE DE ESPERA: drenar y recoger hasta que no quede ninguna ─────────
    //
    // Antes se hacia `hilo.join()` de cada conexion ANTES de leer su canal. Con
    // los barcos solos daba igual (el hub moria al final). Pero la reconvergencia
    // llega MIENTRAS los barcos siguen escribiendo: el otro nodo pide el catalogo
    // y el hub responde con lo que haya en LMDB. Si los hechos siguen en el canal
    // sin persistir, el catalogo ve una foto intermedia y trae menos.
    //
    // Medido: el catalogo encontraba 1 serie de 2 y 9 hechos de 20.
    //
    // Arreglo de raiz: persistir segun llegan. Se drena el canal de cada
    // conexion en cada vuelta; `join` cuando su hilo ya termino.
    //
    // OJO: se recorre TODAS las pendientes en cada vuelta, no solo la primera.
    // Con un indice que avanzaba en orden estricto, si la conexion 0 tardaba,
    // la 1 no se miraba nunca y sus hechos se quedaban en el canal.
    loop {
        // 1. Drenar TODO lo que haya en cada canal pendiente (sin bloquear).
        //
        // Cada canal pertenece a UNA conexion concreta, asi que se usa el indice
        // de ESE canal (`j`), no uno exterior. Un indice equivocado no falla:
        // da un valor plausible hasta que algo no cuadra.
        for (j, pendiente) in pendientes.iter().enumerate() {
            let Some((_, rx)) = pendiente else { continue };
            while let Ok(lote) = rx.try_recv() {
                let (cert, hechos) = hechos_wire::separar_certificado(&lote);
                if let Some(c) = cert {
                    certificados.insert(j, c);
                }
                if hechos.is_empty() {
                    continue;
                }
                let r = hechos_wire::recibir_hechos_con_cota(
                    &mut host,
                    &hechos,
                    None,
                    false,
                    Some(lumen_nodo_lib::cota_epoch::Cota::default()),
                );
                contabilidad[j].anotar(&mut host, &r, j, ahora() as u64);
            }
        }

        // 2. Recoger TODAS las conexiones cuyo hilo ya termino.
        //
        // NO se hace `remove(i)`: desplazaria el vector y todos los indices
        // posteriores cambiarian de significado, dejando `contabilidad` y
        // `certificados` desalineados. Se extrae con `Option::take()`.
        let mut queda_alguno = false;
        for i in 0..pendientes.len() {
            let terminado = match &pendientes[i] {
                Some((hilo, _)) => hilo.is_finished(),
                None => false,
            };
            if !terminado {
                // Solo cuenta como pendiente si aun no se recogio.
                if pendientes[i].is_some() {
                    queda_alguno = true;
                }
                continue;
            }

            let (hilo, rx) = pendientes[i].take().expect("pendiente ya recogido");
            let (recibidos, error, nodo_detectado) =
                hilo.join().unwrap_or((0, Some("hilo murio".into()), None));

            // Drenar lo que haya quedado en el canal antes de soltarlo.
            while let Ok(lote) = rx.recv() {
                let (cert, hechos) = hechos_wire::separar_certificado(&lote);
                if let Some(c) = cert {
                    certificados.insert(i, c);
                }
                if !hechos.is_empty() {
                    let r = hechos_wire::recibir_hechos_con_cota(
                        &mut host,
                        &hechos,
                        None,
                        false,
                        Some(lumen_nodo_lib::cota_epoch::Cota::default()),
                    );
                    contabilidad[i].anotar(&mut host, &r, i, ahora() as u64);
                }
            }

            recogidos.push((i, recibidos, error, nodo_detectado));
        }

        if !queda_alguno {
            break;
        }

        // 3. Nadie listo todavia: respirar 1 ms y volver a drenar.
        std::thread::sleep(std::time::Duration::from_millis(1));
    }

    // ── VERIFICAR el certificado de cada conexion ya recogida ──────────────
    for (i, recibidos, error, nodo_detectado) in recogidos.into_iter() {
        let n = i + 1;
        let c = contabilidad[i].clone();
        total_aceptados += c.aceptados;
        total_rechazados += c.rechazados;
        total_conflictos += c.conflictos;
        total_cuarentena += c.cuarentena;
        total_conflictos_persistidos += c.conflictos_persistidos;

        let Some(cert) = certificados.get(&i) else {
            println!(
                "BARCO {} RECHAZADO: sin certificado de flota ({} hechos descartados)",
                n, recibidos
            );
            total_rechazados += recibidos;
            continue;
        };
        if let Err(e) = cert.verificar_con_raiz(&raiz_pub) {
            println!(
                "BARCO {} RECHAZADO: certificado no valido contra la raiz: {e:?}",
                n
            );
            total_rechazados += recibidos;
            continue;
        }
        // El certificado habla de ESTE nodo, y los hechos son suyos.
        if let Some(nodo) = &nodo_detectado {
            if &cert.barco != nodo {
                println!(
                    "BARCO {} RECHAZADO: certificado de '{}' pero los hechos son de '{}'",
                    n, cert.barco, nodo
                );
                total_rechazados += recibidos;
                continue;
            }
        }

        println!(
            "BARCO {} recibidos={} aceptados={} rechazados={} conflictos={}{}",
            n, recibidos, c.aceptados, c.rechazados, c.conflictos,
            match (error, c.detalle_real, c.motivo) {
                (Some(e), _, _) => format!(" error={e}"),
                (None, Some(d), _) => format!(" motivo={d}"),
                (None, None, Some(m)) => format!(" motivo={m}"),
                _ => String::new(),
            }
        );
    }

    let ms = ahora().saturating_sub(t0);
    let series = hechos_store::contar_serie(&host, "BARCO-A", "gps");
    println!(
        "FIN barcos={} aceptados={} rechazados={} conflictos={} cuarentena={} conflictos_persistidos={} serie_principal={} ms={}",
        barcos, total_aceptados, total_rechazados, total_conflictos,
        total_cuarentena, total_conflictos_persistidos, series, ms
    );
}


/// Totales de una conexion. Se acumulan de lote en lote para que el hub pueda
/// drenar en cualquier orden (y mientras los hilos siguen vivos) sin perder
/// contabilidad.
#[derive(Default, Clone)]
struct Contabilidad {
    aceptados: usize,
    rechazados: usize,
    conflictos: usize,
    cuarentena: usize,
    conflictos_persistidos: usize,
    motivo: Option<String>,
    detalle_real: Option<String>,
}

impl Contabilidad {
    /// Suma el resultado de un lote y persiste lo que deba persistirse.
    ///
    /// Se persiste AQUI, no al final: el hub tiene que poder servir el catalogo
    /// a otro nodo mientras los barcos siguen mandando hechos.
    fn anotar(
        &mut self,
        host: &mut lumen_mlight::MemoryHost,
        r: &hechos_wire::ResumenRecepcion,
        i: usize,
        ts: u64,
    ) {
        self.aceptados += r.aceptados;
        self.rechazados += r.rechazados;
        self.conflictos += r.conflictos;
        self.cuarentena += r.en_cuarentena;
        if self.motivo.is_none() {
            self.motivo = r.primer_motivo.clone();
        }
        if r.rechazados > 0 && self.detalle_real.is_none() {
            self.detalle_real = r.primer_motivo.clone();
        }

        // Los conflictos se persisten como hechos firmados.
        if !r.detalle_conflictos.is_empty() {
            self.conflictos_persistidos += hechos_wire::persistir_conflictos(
                host,
                r,
                &format!("HUB-{}", i + 1),
                "hub",
                0,
                ts,
                None,
            );
        }

        // Las ramas apartadas se anotan en la cuarentena persistida.
        for (inst, motivo_c) in &r.cuarentena {
            let _ = lumen_nodo_lib::cota_epoch::persistir_evento(
                host,
                &format!("HUB-{}", i + 1),
                "hub",
                0,
                ts,
                inst,
                lumen_nodo_lib::cota_epoch::AccionCuarentena::Apartar,
                motivo_c,
                None,
            );
        }
    }
}

/// Recibe mensajes hasta ver `FIN`. Devuelve todo lo anterior al `FIN`.
/// Se drena la cola entera antes de mirar la bandera: si se corta al ver `FIN`,
/// los mensajes del mismo lote que vienen detrás se pierden en silencio (misma
/// lección que en el hub).
fn recibir_hasta_fin<S: lumen::transport::Transport>(
    qz: &mut QuicZnet<S>,
    znet: &mut Znet,
) -> Vec<lumen_znet::DdpMessage> {
    let mut lote: Vec<lumen_znet::DdpMessage> = Vec::new();
    let mut vueltas = 0u32;
    loop {
        vueltas += 1;
        // Tope de seguridad: 60 s a 2 ms por vuelta.
        if vueltas > 30_000 {
            eprintln!("recibir_hasta_fin: tope de vueltas sin FIN");
            break;
        }
        match qz.poll_estado(znet) {
            Ok(lumen_znet::Lectura::Cerrado) => break,
            Ok(lumen_znet::Lectura::Vacio) => {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            }
            Ok(lumen_znet::Lectura::Datos(_)) => {}
            Err(_) => break,
        }
        let mut fin = false;
        while let Some(msg) = znet.recv() {
            if msg.body.as_slice() == b"FIN" {
                fin = true;
                continue;
            }
            lote.push(msg);
        }
        if fin {
            break;
        }
    }
    lote
}

/// Lee un store en disco y dice qué contiene. Sin abrir hub, sin red.
///
/// ```text
/// sim-flota estado <dir>
/// ```
///
/// Salida:
/// ```text
/// SERIES n
/// <nodo>:<serie> <hechos>
/// ...
/// TOTAL <hechos>
/// ```
///
/// Existe para verificar una reconvergencia contra el DISCO, no contra el
/// informe que da la herramienta que la hizo.
fn estado(a: &[String]) {
    if a.len() < 3 {
        eprintln!("uso: {} estado <dir>", a[0]);
        std::process::exit(2);
    }
    let dir = &a[2];
    if !std::path::Path::new(dir).exists() {
        println!("SERIES 0");
        println!("TOTAL 0");
        return;
    }
    let host = match lumen_mlight::MemoryHost::from_lmdb_con_durabilidad(dir, true) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("no se pudo abrir {dir}: {e}");
            std::process::exit(3);
        }
    };
    let cat = hechos_store::catalogo(&host);
    println!("SERIES {}", cat.len());
    let mut total = 0usize;
    for (nodo, serie) in &cat {
        let n = hechos_store::leer_todas_las_ramas(&host, nodo, serie).len();
        total += n;
        println!("{nodo}:{serie} {n}");
    }
    println!("TOTAL {total}");
}

/// **Reconvergencia**: trae los hechos de otro nodo y los funde en el local.
///
/// ## Qué simula
///
/// Dos hubs que estuvieron partidos. Cada uno tiene hechos que el otro no vio.
/// Al restablecerse el enlace, uno pide al otro lo que tiene y lo fusiona.
///
/// ## Qué hace con los conflictos
///
/// **No elige ganador.** Los hechos de las dos ramas se guardan (la clave lleva la
/// instancia, así que coexisten) y el conflicto se registra como hecho firmado.
/// Después, un operador decide.
///
/// Eso es lo que dijo Smith: *"no resuelvas implícitamente por max"*.
///
/// ## Uso
///
/// ```text
/// sim-flota reunir <addr-otro> <huella> <dir> <nodo> <raiz-priv>
/// ```
fn reunir(a: &[String]) {
    if a.len() < 6 {
        eprintln!("uso: {} reunir <addr> <huella> <dir> <nodo> <raiz-priv>", a[0]);
        std::process::exit(2);
    }
    let addr = &a[2];
    let huella = &a[3];
    let dir = &a[4];
    let nodo = &a[5];
    let raiz_priv = &a[6];

    let armador = Identidad::desde_hex(raiz_priv).expect("raiz");
    let raiz_pub = armador.clave_publica_hex();

    let mut host = lumen_mlight::MemoryHost::from_lmdb_con_durabilidad(dir, true)
        .expect("lmdb");
    let perfil = PerfilReplicacion::barco();
    perfil.aplicar_al_entorno();

    // Conectar al otro nodo, igual que hace un barco.
    let cfg = lumen::quic::pinned_client_config(huella).expect("pin");
    let mut ep = lumen::quic::QuicEndpoint::client_with_config(Some(cfg)).expect("cliente");
    let t = match ep.connect(addr) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("NO CONECTA: {e:?}");
            std::process::exit(3);
        }
    };
    let mut znet = Znet::new();
    znet.init();
    let _c = znet.connect("par").expect("circuito");
    let mut qz = QuicZnet::new(t);

    // Pedir TODAS las series conocidas del otro.
    // El otro responde con sus hechos; aqui se piden las series una a una.
    println!("REUNIENDO desde {addr}");
    let mut traidos = 0usize;
    let mut aceptados = 0usize;
    let mut rechazados = 0usize;
    let mut conflictos = 0usize;

    // ── 1. DESCUBRIR qué tiene el otro ──────────────────────────────────────
    //
    // Antes había que decirle a mano cada serie por `LUMEN_SERIES`. En cuanto la
    // flota cambia, esa lista se queda vieja y la reconvergencia trae CERO
    // hechos sin avisar. Ahora se pregunta: el otro responde con su catálogo.
    //
    // `LUMEN_SERIES` se mantiene como atajo manual (útil para depurar), pero ya
    // no es necesario: si no está, se descubre.
    let pedidas_a_mano: Option<Vec<(String, String)>> = std::env::var("LUMEN_SERIES")
        .ok()
        .map(|s| {
            s.split(',')
                .filter_map(|e| {
                    let (n, se) = e.split_once(':').unwrap_or(("-", e));
                    if n == "-" {
                        None
                    } else {
                        Some((n.to_string(), se.to_string()))
                    }
                })
                .collect()
        });

    let series: Vec<(String, String)> = match pedidas_a_mano {
        Some(v) if !v.is_empty() => {
            println!("series: {} (de LUMEN_SERIES)", v.len());
            v
        }
        _ => {
            // Pedir el catálogo.
            let m = hechos_wire::mensaje_peticion_catalogo();
            let _ = znet.reply(0u16, lumen_znet::ZnetReply::Data(m.body));
            if qz.flush(&mut znet).is_err() {
                eprintln!("NO SE PUDO PEDIR EL CATALOGO");
                std::process::exit(4);
            }
            let lote = recibir_hasta_fin(&mut qz, &mut znet);

            let mut descubiertas: Vec<(String, String)> = Vec::new();
            for msg in &lote {
                if let Some(par) = hechos_wire::entrada_de_catalogo(msg) {
                    if !descubiertas.contains(&par) {
                        descubiertas.push(par);
                    }
                }
            }
            println!("catalogo del otro: {} series", descubiertas.len());
            for (n, s) in &descubiertas {
                println!("  - {n}:{s}");
            }
            descubiertas
        }
    };

    if series.is_empty() {
        println!("FIN REUNION: el otro no tiene nada que traer");
        return;
    }

    for (nodo_pedido, serie) in &series {
        let m = hechos_wire::mensaje_peticion_serie(nodo_pedido, serie);
        let _ = znet.reply(0u16, lumen_znet::ZnetReply::Data(m.body));
        if qz.flush(&mut znet).is_err() {
            break;
        }

        let lote = recibir_hasta_fin(&mut qz, &mut znet);

        traidos += lote.len();
        println!("  {nodo_pedido}:{serie} -> {} hechos", lote.len());
        if !lote.is_empty() {
            // Fusionar CON COTA y persistiendo conflictos.
            // Los hechos traen su propio nodo dentro, asi que se fusionan tal cual.
            //
            // La politica de fusion sale del PERFIL: si `fusion` esta vacio en el
            // JSON (o el perfil no lo trae), no se fusiona nada y todo va a
            // cuarentena, igual que antes.
            let politicas = perfil.politicas_fusion();
            let r = hechos_wire::recibir_hechos_con_cota_y_fusion(
                &mut host, &lote, None, false,
                Some(lumen_nodo_lib::cota_epoch::Cota::default()),
                &politicas,
            );
            aceptados += r.aceptados;
            rechazados += r.rechazados;
            conflictos += r.conflictos;
            if r.fusionados > 0 {
                println!("    {} conflicto(s) resueltos por politica", r.fusionados);
            }
            for nf in &r.no_fusionados {
                println!("    a operador: {nf}");
            }

            if !r.detalle_conflictos.is_empty() {
                let n_conf = hechos_wire::persistir_conflictos(
                    &mut host, &r, nodo, "hub", 0, ahora() as u64, None,
                );
                println!("  conflictos persistidos: {n_conf}");
            }
        }
    }

    // Digest del estado resultante.
    let (digest, claves) = hechos_wire::digest_de_rama(&host, nodo, "gps", "hub");
    println!(
        "FIN REUNION traidos={} aceptados={} rechazados={} conflictos={} claves={} digest={}",
        traidos, aceptados, rechazados, conflictos, claves, &digest[..16]
    );
}

/// Un barco: escribe N muestras y las replica al hub.
fn barco(a: &[String]) {
    if a.len() < 7 {
        eprintln!("uso: {} barco <addr-hub:puerto> <huella> <dir> <n> <nombre> <clave-priv-hex>",
            a[0]);
        std::process::exit(2);
    }
    let addr = &a[2];
    let huella = &a[3];
    let dir = &a[4];
    let n: u64 = a[5].parse().expect("n");
    let nombre = &a[6];
    let clave_priv = if a.len() > 7 { Some(a[7].clone()) } else { None };

    let id = match clave_priv {
        Some(h) => Identidad::desde_hex(&h).expect("clave"),
        None => Identidad::generar(),
    };

    // El barco emite su propio certificado con la raiz del armador, igual que
    // un barco real al darse de alta en la flota. El hub lo verificara.
    let raiz_priv = a.get(7).cloned().or_else(|| std::env::var("LUMEN_RAIZ_ARMADOR").ok());
    let certificado = raiz_priv.as_ref().and_then(|r| {
        let armador = Identidad::desde_hex(r).ok()?;
        lumen_nodo_lib::identidad::CertificadoFlota::emitir(
            &armador, "ARMADOR-SIM", nombre, &id.clave_publica_hex(),
        )
        .ok()
    });
    let perfil = PerfilReplicacion::barco();
    // El perfil decide el MAPSIZE: ya no hay dos fuentes de verdad.
    perfil.aplicar_al_entorno();

    // 1. Escribir la bitacora en local, con el Escritor (respeta el perfil).
    let mut host = lumen_mlight::MemoryHost::from_lmdb_con_durabilidad(dir, true)
        .expect("lmdb barco");
    let inst = format!("inst-{nombre}");
    let t_esc0 = ahora();
    let mut serie: Vec<Hecho> = Vec::with_capacity(n as usize);
    {
        let mut prev = String::new();
        let mut w = Escritor::nuevo(&mut host, &perfil).expect("escritor");
        // El epoch se puede forzar por entorno para PROBAR LAS DEFENSAS: un
        // dron comprometido mandaria un epoch imposible.
        let epoch_forzado: u64 = std::env::var("LUMEN_EPOCH")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        for i in 0..n {
            let mut h = Hecho::v3(
                nombre, "gps", i, &inst, epoch_forzado, "gps",
                &format!("lat=41.{i}"), &prev, i,
                lumen_nodo_lib::replicacion::TipoHecho::Idempotente,
            );
            h.firmar(&id);
            prev = h.hash();
            w.escribir(&h).expect("escribir");
            serie.push(h);
        }
        w.terminar().expect("cerrar lote");
    }
    let t_esc = ahora().saturating_sub(t_esc0);

    // 2. Replicar al hub por QUIC, EN VENTANAS.
    //
    // ## Por que en ventanas y no todo de golpe
    //
    // La version anterior hacia un `flush` con los N hechos: `write_all` de
    // ~1,5 MB en un stream. QUIC tiene ventana de flujo limitada, asi que
    // `write_all` **se bloquea** esperando credito que solo llega si el hub lee.
    // Y el hub lee 8 KB por ciclo con 2 hilos de runtime: con 20 conexiones a la
    // vez, se serializan.
    //
    // Medido: 20 barcos x 12.000 -> 177.709 de 240.000 (62.291 perdidos).
    //
    // Ahora se manda en ventanas de 256, esperando el ACK de cada una. El flujo
    // nunca se llena y ninguna parte se queda bloqueada esperando a la otra.
    // Es el patron que coincidieron Poli y Zalo: **estreamear en lotes, ACK por
    // lote, nunca uno global al final**.
    const VENTANA: usize = 256;

    let cfg = lumen::quic::pinned_client_config(huella).expect("pin");
    let mut ep = lumen::quic::QuicEndpoint::client_with_config(Some(cfg)).expect("cliente");
    let t = ep.connect(addr).expect("conectar al hub");
    let mut znet = Znet::new();
    znet.init();
    let c = znet.connect("hub").expect("circuito");
    let mut qz = QuicZnet::new(t);

    let t_env0 = ahora();
    let mut enviados = 0usize;

    // El certificado va PRIMERO: el hub lo necesita antes de verificar.
    //
    // OJO: su flush NO se cuenta en `enviados`. Si contara, el barco esperaria
    // "ACK 6" cuando el hub responde "ACK 5" (el certificado no es un hecho) y
    // se quedaria esperando para siempre.
    if let Some(cert) = &certificado {
        let m = hechos_wire::mensaje_de_certificado(cert);
        let _ = znet.reply(c, lumen_znet::ZnetReply::Data(m.body));
        let _cert_enviados = qz.flush(&mut znet).unwrap_or(0);
    }
    let mut fallo_flujo: Option<String> = None;

    for trozo in serie.chunks(VENTANA) {
        for h in trozo {
            let m = hechos_wire::mensaje_de_hecho(h);
            let _ = znet.reply(c, lumen_znet::ZnetReply::Data(m.body));
        }
        // Flush de la ventana: a lo sumo 256 mensajes (~32 KB). Cabe en la
        // ventana de QUIC sin bloquearse.
        match qz.flush(&mut znet) {
            Ok(n) => enviados += n,
            Err(e) => {
                fallo_flujo = Some(format!("flush: {e:?}"));
                break;
            }
        }

        // Esperar el ACK de ESTA ventana antes de mandar la siguiente.
        let objetivo = format!("ACK {enviados}");
        let mut espera = 0;
        let mut confirmado = false;
        while espera < 20000 {
            // `pump_estado` distingue Vacio de Cerrado: si el hub cierra, se
            // sabe en el acto en vez de esperar 20 s a que se agote el contador.
            match qz.pump_estado(&mut znet) {
                Ok((_e, lectura)) => {
                    match lectura {
                        lumen_znet::Lectura::Cerrado => {
                            fallo_flujo = Some("el hub cerro la conexion".into());
                            break;
                        }
                        lumen_znet::Lectura::Datos(_) => {
                            while let Some(m) = znet.recv() {
                                if m.body.as_slice() == objetivo.as_bytes() {
                                    confirmado = true;
                                }
                            }
                        }
                        lumen_znet::Lectura::Vacio => {}
                    }
                }
                Err(e) => {
                    fallo_flujo = Some(format!("pump: {e:?}"));
                    break;
                }
            }
            if confirmado || fallo_flujo.is_some() {
                break;
            }
            espera += 1;
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        if !confirmado {
            fallo_flujo = Some(format!(
                "sin ACK de la ventana tras {enviados} enviados"
            ));
            break;
        }
    }

    // FIN explicito: el hub lo necesita para saber que no vienen mas.
    let _ = znet.reply(c, lumen_znet::ZnetReply::Data(b"FIN".to_vec()));
    let _ = qz.flush(&mut znet);
    let t_env = ahora().saturating_sub(t_env0);

    if let Some(f) = &fallo_flujo {
        eprintln!("aviso: {f}");
    }
    println!(
        "BARCO {} n={} escritos={} en {}ms · enviados={} en {}ms · clave={}{}",
        nombre, n, serie.len(), t_esc, enviados, t_env,
        &id.clave_publica_hex()[..16],
        match &fallo_flujo {
            Some(f) => format!(" · INCOMPLETO: {f}"),
            None => String::new(),
        }
    );
}
