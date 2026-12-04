//! El bucle del nodo: escucha, valida el frame, lo aplica, responde ACK.
//!
//! Cada decisión está puesta para poder explicarla en voz alta:
//! - un frame que no se entiende **no** se aplica, y se responde FAILURE
//! - un frame válido se aplica y se responde SUCCESS
//! - hay techo de tamaño por frame: un par no puede pedirnos memoria sin límite
//! - hay techo de frames por conexión: una conexión no es un grifo infinito
//! - si el destino está en solo lectura, se responde FAILURE sin tocar la PDB

use std::time::{Duration, Instant};

use lumen::frame::{self, ParseResult};
use lumen::quic::{pinned_client_config, QuicEndpoint};
use lumen::transport::Transport;
use lumen_znet::{ddp_to_frame, frame_to_ddp, msg_type, DdpMessage};

use crate::aplicar::{parsear_set, ErrorAplicar};
use crate::destino::{aplicar, Aplicado, Destino};
use crate::profile::{Identity, Profile};

/// Techo de bytes que se acumulan esperando un frame completo.
/// Un frame mayor que esto se descarta: no vamos a crecer sin límite por un
/// par que dice "voy a mandar 400 MB".
pub const MAX_FRAME: usize = 1 << 20; // 1 MiB

/// Frames máximos atendidos por conexión antes de cerrarla.
pub const MAX_FRAMES_POR_CONEXION: usize = 10_000;

/// Tiempo de espera para el primer byte de una conexión.
pub const TIMEOUT_CONEXION: Duration = Duration::from_secs(30);

/// Qué le pasó a una conexión, para poder registrarlo.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ResumenConexion {
    pub frames_aplicados: usize,
    pub frames_fallidos: usize,
    pub frames_grandes: usize,
    pub bytes_entrantes: usize,
    pub cierre: &'static str,
}

/// Atiende UNA conexión ya aceptada hasta que se cierra o se agota.
///
/// Deliberadamente secuencial: un nodo pequeño no necesita concurrencia para
/// demostrar el camino, y la concurrencia mal hecha es cómo se pierde un frame
/// sin enterarse. Se añadirá cuando haya volumen medido, no antes.
pub fn atender<T: Transport + ?Sized, D: Destino + crate::cadena::EstadoCadena>(
    transporte: &mut T,
    destino: &mut D,
    encadenar: bool,
    firmante: Option<&crate::identidad::Identidad>,
    registro: Option<&dyn crate::entrada::RegistroFlota>,
    perfil_raiz: Option<&str>,
    perfil_raiz_ml: Option<&str>,
    log: &mut dyn FnMut(&str),
) -> ResumenConexion {
    let mut resumen = ResumenConexion::default();
    let mut buf: Vec<u8> = Vec::new();
    let inicio = Instant::now();

    loop {
        if resumen.frames_aplicados + resumen.frames_fallidos >= MAX_FRAMES_POR_CONEXION {
            resumen.cierre = "techo de frames";
            log("cerrando: techo de frames alcanzado");
            break;
        }
        if inicio.elapsed() > TIMEOUT_CONEXION {
            resumen.cierre = "timeout";
            log("cerrando: timeout de conexion");
            break;
        }

        let mut chunk = [0u8; 8192];
        let n = match transporte.read(&mut chunk) {
            Ok(0) => {
                resumen.cierre = "par cerro";
                break;
            }
            Ok(n) => n,
            Err(e) => {
                resumen.cierre = "error de lectura";
                log(&format!("error leyendo: {e}"));
                break;
            }
        };
        resumen.bytes_entrantes += n;
        buf.extend_from_slice(&chunk[..n]);

        if buf.len() > MAX_FRAME {
            resumen.frames_grandes += 1;
            log(&format!(
                "frame demasiado grande ({} > {}): descartado sin aplicar",
                buf.len(),
                MAX_FRAME
            ));
            buf.clear();
            continue;
        }

        // Procesar todos los frames completos que haya en el buffer.
        loop {
            let parsed = frame::parse(&buf);
            let ParseResult::Complete { frame, consumed } = parsed else {
                break;
            };
            let tipo = frame.frame_type;
            let payload = frame.payload.to_vec();
            buf.drain(..consumed);

            let respuesta = procesar(tipo, &payload, destino, encadenar, firmante, registro, perfil_raiz, perfil_raiz_ml, log);
            resumen.frames_aplicados += 1;

            let (ft, fl, p) = ddp_to_frame(&respuesta);
            let mut out = vec![0u8; frame::build_size(p.len())];
            let m = frame::build(ft, fl, &p, &mut out);
            if let Err(e) = transporte.write_all(&out[..m]).and_then(|_| transporte.flush()) {
                resumen.cierre = "error de escritura";
                log(&format!("error respondiendo: {e}"));
                return resumen;
            }
        }
    }
    resumen
}

/// Decide qué hacer con un frame recibido y construye la respuesta DDP.
pub fn procesar<D: Destino + crate::cadena::EstadoCadena>(
    tipo: u8,
    payload: &[u8],
    destino: &mut D,
    encadenar: bool,
    firmante: Option<&crate::identidad::Identidad>,
    registro: Option<&dyn crate::entrada::RegistroFlota>,
    perfil_raiz: Option<&str>,
    perfil_raiz_ml: Option<&str>,
    log: &mut dyn FnMut(&str),
) -> DdpMessage {
    // El frame LUMEN lleva su propio tipo; el DDP va dentro. Si no es DATA,
    // no hay nada que aplicar (NOTIFY se ignora a propósito: no hay gossip).
    match frame_to_ddp(tipo, payload) {
        Ok(msg) => {
            if msg.kind != msg_type::DATA {
                log(&format!("frame tipo 0x{:02x} ignorado (no es DATA)", tipo));
                return DdpMessage::new(msg_type::EMPTY, msg.num1, msg.num2, 0, Vec::new());
            }

            // ── Dos formas de carga según quién escribe ──────────
            //
            // 1. Escritura M (`^NS(subs)=valor`): la manda un par que delega la
            //    escritura (sincronización simple, nodos propios).
            // 2. Muestra ya firmada (`valor|prev|hash|firma`): la manda un
            //    barco de flota. Ya viene encadenada y firmada por él; el nodo
            //    NO la re-encadena, la VERIFICA y la guarda tal cual.
            //
            // Se distinguen por la forma: una escritura M empieza por '^'.
            // 3. Certificado de flota (prefijo `CERT|`).
            //
            // El barco lo manda ANTES de sus muestras para que el receptor sepa
            // que su clave pertenece a la flota. Se verifica contra la raiz del
            // armador en el acto: si no cuadra, se rechaza y el barco lo sabe
            // antes de mandar nada mas.
            //
            // Se comprueba PRIMERO porque un certificado no empieza por '^' y,
            // sin esta rama, caeria en `aplicar_muestra_recibida` y se
            // interpretaria como una muestra mal formada.
            if let Some(cert) = crate::hechos_wire::certificado_de_mensaje(&msg) {
                let resultado: Result<Aplicado, ErrorAplicar> = match perfil_raiz {
                    None => Err(ErrorAplicar::Formato(
                        "certificado de flota recibido pero este nodo no tiene \
                         raiz de armador: no puede verificar la pertenencia"
                            .into(),
                    )),
                    Some(raiz) => match cert.verificar_con_raiz_completa(raiz, perfil_raiz_ml) {
                        Ok(()) => {
                            log(&format!(
                                "certificado OK: barco '{}' del armador '{}'",
                                cert.barco, cert.armador
                            ));
                            Ok(Aplicado { ns: "FLOTA".into(), subs: vec![cert.barco.clone()], bytes: 0, hash: None })
                        }
                        Err(e) => Err(ErrorAplicar::Formato(format!(
                            "certificado no valido contra la raiz: {e:?}"
                        ))),
                    },
                };
                return match resultado {
                    Ok(a) => DdpMessage::new(msg_type::SUCCESS, msg.num1, msg.num2, 0, Vec::new()),
                    Err(e) => {
                        log(&format!("rechazado: {e}"));
                        DdpMessage::new(msg_type::FAILURE, msg.num1, msg.num2, 0, e.to_string().into_bytes())
                    }
                };
            }

            let resultado = if msg.body.first() == Some(&b'^') {
                aplicar_payload_con(&msg.body, destino, encadenar, firmante, registro, perfil_raiz, perfil_raiz_ml, log)
            } else {
                aplicar_muestra_recibida(&msg.body, destino, firmante, registro, perfil_raiz, perfil_raiz_ml, log)
            };

            match resultado {
                Ok(a) => {
                    log(&format!(
                        "aplicado ^{}({})=<{} bytes>",
                        a.ns,
                        a.subs.join(","),
                        a.bytes
                    ));
                    DdpMessage::new(msg_type::SUCCESS, msg.num1, msg.num2, 0, Vec::new())
                }
                Err(e) => {
                    log(&format!("rechazado: {e}"));
                    let detalle = e.to_string().into_bytes();
                    DdpMessage::new(msg_type::FAILURE, msg.num1, msg.num2, 0, detalle)
                }
            }
        }
        Err(e) => {
            log(&format!("frame no es DDP: {e}"));
            // Sin num1/num2 legibles, respondemos con ceros: el par sabrá que
            // su frame no se entendió.
            DdpMessage::new(msg_type::FAILURE, 0, 0, 0, e.to_string().into_bytes())
        }
    }
}

/// Aplica una muestra **ya firmada** que llega de un barco.
///
/// La muestra viene con su firma original: el nodo solo comprueba y guarda. NO
/// la re-encadena ni la re-firma — si lo hiciera, la muestra dejaría de ser del
/// barco y pasaría a ser del nodo, y se perdería la autoría.
///
/// El nombre del barco y la serie se deducen de la propia muestra: el emisor no
/// los declara por separado porque ya van dentro de lo firmado (`ns` y `subs` en
/// el mensaje canónico), así que no puede mentir sobre ellos.
fn aplicar_muestra_recibida<D: Destino + crate::cadena::EstadoCadena>(
    body: &[u8],
    destino: &mut D,
    firmante: Option<&crate::identidad::Identidad>,
    registro: Option<&dyn crate::entrada::RegistroFlota>,
    perfil_raiz: Option<&str>,
    perfil_raiz_ml: Option<&str>,
    log: &mut dyn FnMut(&str),
) -> Result<Aplicado, ErrorAplicar> {
    let texto = std::str::from_utf8(body)
        .map_err(|e| ErrorAplicar::Formato(format!("la muestra no es UTF-8: {e}")))?;

    // Sin registro ni raíz no hay verificación posible: se rechaza en vez de
    // guardar algo que no se puede comprobar.
    let (Some(reg), Some(raiz)) = (registro, perfil_raiz) else {
        return Err(ErrorAplicar::Formato(
            "este nodo no tiene registro de flota ni raiz de armador: \
             no puede verificar muestras firmadas"
                .into(),
        ));
    };

    // La muestra debe traer su serie en el propio frame. Como no viaja el ns ni
    // los subíndices en el cuerpo, se usa el convenio del transporte: la serie
    // se reconstruye desde `^FLOTA(<barco>,<campo>,<n>)` que el emisor incluye
    // en el mensaje firmado. Para esta primera versión exigimos un formato
    // explícito: "NS|barco,campo,n|valor|prev|hash|firma".
    let partes: Vec<&str> = texto.splitn(3, '|').collect();
    if partes.len() < 3 {
        return Err(ErrorAplicar::Formato(
            "muestra firmada mal formada: se espera NS|barco,campo,n|valor|prev|hash|firma".into(),
        ));
    }
    let ns = partes[0];
    let serie_txt = partes[1];
    let resto = partes[2];

    let clave_serie: Vec<String> = serie_txt.split(',').map(|s| s.trim().to_string()).collect();
    let Some(numero_txt) = clave_serie.last() else {
        return Err(ErrorAplicar::Formato("falta el numero de muestra".into()));
    };
    let numero: u64 = numero_txt
        .parse()
        .map_err(|_| ErrorAplicar::Formato(format!("numero de muestra invalido: {numero_txt}")))?;
    let campo_serie = &clave_serie[..clave_serie.len() - 1];
    let Some(barco) = campo_serie.first() else {
        return Err(ErrorAplicar::Formato("falta el nombre del barco".into()));
    };

    let r = crate::entrada::verificar_entrada_con_ml(
        barco,
        ns,
        campo_serie,
        &[(numero, resto.to_string())],
        reg,
        raiz,
        perfil_raiz_ml,
    );
    if let Some(p) = r.problema {
        log(&format!("RECHAZADO por verificacion de flota: {p}"));
        return Err(ErrorAplicar::Host(format!("flota: {p}")));
    }
    log(&format!(
        "flota OK: '{barco}' firmado y respaldado por la raiz del armador"
    ));

    let subs: Vec<String> = clave_serie.clone();
    destino
        .set(ns, &subs, resto)
        .map_err(ErrorAplicar::Host)?;

    // ── Sello de bloque en el nodo receptor ──────────────────────
    // El hub firma el sello del bloque con su identidad (Ed25519 + ML-DSA).
    // Así la telemetría de flota también queda sellada por bloque; las
    // muestras conservan la firma Ed25519 del barco.
    if numero % crate::cadena::MUESTRAS_POR_BLOQUE == 0 {
        if let Some(id) = firmante {
            if let Ok((serie, _)) = crate::cadena::Serie::desde_subs(ns, &subs) {
                let bloque = crate::cadena::bloque_de(numero);
                if let Some(hashes) = destino.hashes_del_bloque(&serie, bloque) {
                    let sello = crate::cadena::sello_bloque("", &hashes);
                    let msg = crate::cadena::SelloFirmado::mensaje_canonico_v2(
                        ns,
                        &serie.etiqueta(),
                        bloque,
                        &sello,
                    );
                    let sf = crate::cadena::SelloFirmado {
                        bloque,
                        sello,
                        firma: id.firmar_hex(&msg),
                        firma_ml_dsa: Some(id.firmar_ml_dsa_hex(&msg)),
                    };
                    destino
                        .guardar_sello(&serie, &sf)
                        .map_err(|e| ErrorAplicar::Host(format!("guardar sello: {e}")))?;
                    log(&format!("sello de bloque {bloque} guardado (v2 ML-DSA)"));
                }
            }
        }
    }

    Ok(Aplicado {
        ns: ns.to_string(),
        subs,
        bytes: resto.len(),
        hash: crate::cadena::MuestraFirmada::desde_texto(resto).map(|m| m.cadena.hash),
    })
}

/// Parsea y aplica la carga. Un solo sitio donde se decide qué es aceptable.
pub fn aplicar_payload<D: Destino + crate::cadena::EstadoCadena>(
    payload: &[u8],
    destino: &mut D,
    log: &mut dyn FnMut(&str),
) -> Result<Aplicado, ErrorAplicar> {
    aplicar_payload_con(payload, destino, false, None, None, None, None, log)
}

/// Igual que `aplicar_payload`, con encadenado y firma explícitos.
///
/// `encadenar=true` (`sign=hash-chain`) guarda `valor|prev|hash`.
/// `firmante=Some` (`identity=pubkey`) añade la firma Ed25519 del nodo:
/// `valor|prev|hash|firma`. Las dos cosas son independientes y combinables.
pub fn aplicar_payload_con<D: Destino + crate::cadena::EstadoCadena>(
    payload: &[u8],
    destino: &mut D,
    encadenar: bool,
    firmante: Option<&crate::identidad::Identidad>,
    registro: Option<&dyn crate::entrada::RegistroFlota>,
    perfil_raiz: Option<&str>,
    perfil_raiz_ml: Option<&str>,
    log: &mut dyn FnMut(&str),
) -> Result<Aplicado, ErrorAplicar> {
    let w = parsear_set(payload)?;
    if w.ns.eq_ignore_ascii_case("CONFIG")
        || w.ns.eq_ignore_ascii_case("SYSINFO")
        || w.ns.eq_ignore_ascii_case(crate::cadena::NS_CADENA)
    {
        // Un par no cambia la configuración del nodo por la red, ni el estado
        // de las cadenas (si pudiera, podría falsear el "último hash" y
        // reescribir el pasado de una serie).
        return Err(ErrorAplicar::NsInvalido(format!(
            "^{} no se acepta por red",
            w.ns
        )));
    }
    log(&format!("escritura ^{}({})", w.ns, w.subs.join(",")));

    // ── Verificación de ENTRADA (identity=pubkey + raíz de armador) ──
    // Si el nodo tiene raíz de armador configurada, lo que llega por red debe
    // venir firmado por un barco registrado de ESA flota. Una firma que nadie
    // comprueba no protege de nada: este es el punto donde se comprueba.
    if let (Some(reg), Some(raiz)) = (registro, perfil_raiz) {
        let (serie, _num) = crate::cadena::Serie::desde_subs(&w.ns, &w.subs)?;
        let barco = serie.clave.first().cloned().unwrap_or_default();
        // El valor llega tal cual lo escribió el barco (valor|prev|hash|firma):
        // la muestra se valida en el frame, sin re-encadenar aquí.
        let numero: u64 = w.subs.last().and_then(|s| s.parse().ok()).unwrap_or(0);
        let lote = vec![(numero, w.valor.clone())];
        let r = crate::entrada::verificar_entrada_con_ml(
            &barco,
            &w.ns,
            &serie.clave,
            &lote,
            reg,
            raiz,
            perfil_raiz_ml,
        );
        if let Some(p) = r.problema {
            log(&format!("RECHAZADO por verificacion de flota: {p}"));
            return Err(ErrorAplicar::Host(format!("flota: {p}")));
        }
        log(&format!(
            "flota OK: '{barco}' firmado y respaldado por la raiz del armador"
        ));
        // Se escribe la muestra TAL CUAL (con su firma original): reescribirla
        // con nuestra clave la convertiria en una muestra nuestra, no del barco.
        destino
            .set(&w.ns, &w.subs, &w.valor)
            .map_err(ErrorAplicar::Host)?;
        return Ok(Aplicado {
            ns: w.ns.clone(),
            subs: w.subs.clone(),
            bytes: w.valor.len(),
            hash: crate::cadena::MuestraFirmada::desde_texto(&w.valor).map(|m| m.cadena.hash),
        });
    }

    if encadenar {
        return crate::cadena::EstadoCadena::aplicar_frame(destino, &w, firmante, log);
    }
    aplicar(destino, &w)
}

/// Arranca el nodo servidor según el perfil. Devuelve el endpoint ya escuchando.
///
/// `pin` es la huella que, si `identity=pin`, se exige al par. El servidor no
/// la usa (él presenta su certificado); se pasa aquí para que el llamador tenga
/// TODO lo que el perfil dice en un solo sitio visible.
pub fn escuchar(perfil: &Profile, pin: Option<&str>) -> Result<(QuicEndpoint, String), String> {
    let addr = perfil
        .listen
        .ok_or_else(|| "el perfil no tiene direccion de escucha".to_string())?;
    if perfil.identity == Identity::Pin && pin.is_none() {
        return Err("identity=pin pero no se paso la huella".into());
    }
    // `server_with_pin` genera certificado propio y devuelve su huella: el
    // operador la fija en el nodo contrario. El servidor no verifica al
    // cliente (no hay mTLS): eso es `identity=pubkey`, que no existe todavía.
    lumen::quic::server_with_pin(&addr.to_string())
        .map_err(|e| format!("no se pudo escuchar en {addr}: {e}"))
}

/// Cliente listo para conectar, con la identidad que diga el perfil.
///
/// `semilla` solo se usa con `identity=pubkey`: valida que la semilla
/// corresponda a `clave_publica` y que haya `peer_pubkey` antes de abrir el
/// socket. El handshake autenticado se hace después, sobre el transporte ya
/// conectado (ver `auth_config`).
pub fn conectar_como_cliente(
    perfil: &Profile,
    semilla: Option<&str>,
) -> Result<QuicEndpoint, String> {
    match perfil.identity {
        Identity::Pin => {
            let hex = perfil
                .pin
                .as_deref()
                .ok_or_else(|| "identity=pin sin huella".to_string())?;
            let cfg = pinned_client_config(hex).map_err(|e| format!("pin invalido: {e}"))?;
            QuicEndpoint::client_with_config(cfg).map_err(|e| e.to_string())
        }
        Identity::None => QuicEndpoint::client_insecure().map_err(|e| e.to_string()),
        Identity::Pubkey => {
            // Falla ANTES de abrir el socket si falta la semilla o el peer.
            let _ = auth_config(perfil, semilla)?;
            // TLS sin pin: la autenticación real la da el handshake Ed25519
            // de aplicación, que un MITM no puede falsificar.
            QuicEndpoint::client_insecure().map_err(|e| e.to_string())
        }
    }
}

/// Construye la config de auth mutua desde la identidad local y el peer del perfil.
pub fn auth_config_con_identidad(
    perfil: &Profile,
    id: &crate::identidad::Identidad,
) -> Result<lumen::handshake::AuthConfig, String> {
    // Multi-peer: lista de claves autorizadas separadas por comas.
    if let Some(lista) = perfil.peer_pubkeys.as_deref().filter(|p| !p.trim().is_empty()) {
        let pubs: Vec<&str> = lista
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        let mls: Vec<&str> = perfil
            .peer_ml_dsas
            .as_deref()
            .map(|s| s.split(',').map(str::trim).collect())
            .unwrap_or_default();
        let mut peers = Vec::with_capacity(pubs.len());
        for (i, pub_hex) in pubs.iter().enumerate() {
            let ed_bytes = crate::identidad::hex_a_bytes_publico(pub_hex)
                .map_err(|e| format!("peer_pubkeys[{i}] invalida: {e}"))?;
            let ed: [u8; 32] = ed_bytes
                .try_into()
                .map_err(|_| format!("peer_pubkeys[{i}] debe ser 32 bytes (64 hex)"))?;
            let ed_vk = ed25519_dalek::VerifyingKey::from_bytes(&ed)
                .map_err(|e| format!("peer_pubkeys[{i}] invalida: {e}"))?;
            let ml = match mls
                .get(i)
                .copied()
                .filter(|s| !s.is_empty() && *s != "none" && *s != "-")
            {
                Some(ml_hex) => Some(
                    crate::identidad::ml_dsa_publica_desde_hex(ml_hex)
                        .map_err(|e| format!("peer_ml_dsas[{i}] invalida: {e}"))?,
                ),
                None => None,
            };
            peers.push(lumen::handshake::PeerAuth {
                ed25519: ed_vk,
                ml_dsa: ml,
            });
        }
        if peers.is_empty() {
            return Err("peer_pubkeys no tiene ninguna clave".into());
        }
        return Ok(id.auth_config_multi(peers));
    }

    // Single-peer (compatibilidad con peer_pubkey/peer_ml_dsa).
    let peer_hex = perfil
        .peer_pubkey
        .as_deref()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| {
            "identity=pubkey sin peer_pubkey/peer_pubkeys: no hay clave esperada del par; \
             define ^SYS(\"NET\",\"peer_pubkey\") o ^SYS(\"NET\",\"peer_pubkeys\")"
                .to_string()
        })?;
    let peer_bytes = crate::identidad::hex_a_bytes_publico(peer_hex)
        .map_err(|e| format!("peer_pubkey invalida: {e}"))?;
    let peer: [u8; 32] = peer_bytes
        .try_into()
        .map_err(|_| "peer_pubkey debe ser 32 bytes (64 hex)".to_string())?;
    let peer_ml_dsa = match perfil.peer_ml_dsa.as_deref().filter(|p| !p.is_empty()) {
        Some(hex) => Some(
            crate::identidad::hex_a_bytes_publico(hex)
                .map_err(|e| format!("peer_ml_dsa invalida: {e}"))?,
        ),
        None => None,
    };
    id.auth_config(&peer, peer_ml_dsa.as_deref())
}

/// Construye la auth del hub desde el registro de flota (`^FLOTA`).
///
/// Solo entran barcos cuyo certificado verifica contra `raiz_armador` y cuya
/// clave de registro coincide con la del certificado. Si el barco tiene fila
/// `ml_dsa`, su peer exige auth híbrida; si no, Ed25519.
///
/// Fail-closed: si no queda ningún barco válido, el hub no arranca.
pub fn auth_config_desde_flota(
    perfil: &Profile,
    id: &crate::identidad::Identidad,
    registro: &crate::host_mvm::RegistroPdb,
) -> Result<lumen::handshake::AuthConfig, String> {
    let raiz = perfil
        .raiz_armador
        .as_deref()
        .filter(|r| !r.is_empty())
        .ok_or_else(|| "auth desde flota requiere raiz_armador".to_string())?;
    let raiz_ml = perfil.raiz_armador_ml_dsa.as_deref();

    let mut peers = Vec::new();
    for (nombre, barco) in registro.barcos() {
        let Ok(cert) = crate::identidad::CertificadoFlota::desde_texto(&barco.certificado) else {
            continue;
        };
        if cert.verificar_con_raiz_completa(raiz, raiz_ml).is_err() {
            continue;
        }
        if !barco.clave.eq_ignore_ascii_case(&cert.clave_barco) {
            continue;
        }
        let ed_bytes = crate::identidad::hex_a_bytes_publico(&barco.clave)
            .map_err(|e| format!("barco '{nombre}': clave invalida: {e}"))?;
        let ed: [u8; 32] = ed_bytes
            .try_into()
            .map_err(|_| format!("barco '{nombre}': la clave Ed25519 no son 32 bytes"))?;
        let ed_vk = ed25519_dalek::VerifyingKey::from_bytes(&ed)
            .map_err(|e| format!("barco '{nombre}': clave Ed25519 invalida: {e}"))?;
        let ml_dsa = match barco.ml_dsa.as_deref().filter(|m| !m.trim().is_empty()) {
            Some(ml_hex) => Some(
                crate::identidad::ml_dsa_publica_desde_hex(ml_hex)
                    .map_err(|e| format!("barco '{nombre}': ML-DSA invalida: {e}"))?,
            ),
            None => None,
        };
        peers.push(lumen::handshake::PeerAuth {
            ed25519: ed_vk,
            ml_dsa,
        });
    }

    if peers.is_empty() {
        return Err(
            "flota: ningun barco con certificado valido contra raiz_armador".to_string(),
        );
    }
    Ok(id.auth_config_multi(peers))
}

/// Construye la config de auth mutua desde la semilla (camino cliente CLI).
pub fn auth_config(
    perfil: &Profile,
    semilla: Option<&str>,
) -> Result<lumen::handshake::AuthConfig, String> {
    let semilla = semilla.ok_or_else(|| {
        "identity=pubkey requiere LUMEN_NODO_SEMILLA o --semilla para autenticar".to_string()
    })?;
    let id = crate::identidad::Identidad::desde_hex(semilla)
        .map_err(|e| format!("semilla invalida: {e}"))?;
    let publicada = perfil.clave_publica.as_deref().unwrap_or("");
    if !id.clave_publica_hex().eq_ignore_ascii_case(publicada) {
        return Err("la semilla no corresponde a clave_publica del perfil".into());
    }
    auth_config_con_identidad(perfil, &id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::destino::DestinoMemoria;

    fn frame_ddp(payload: &[u8]) -> Vec<u8> {
        let msg = DdpMessage::new(msg_type::DATA, 7, 3, 0, payload.to_vec());
        let (ft, fl, p) = ddp_to_frame(&msg);
        let mut out = vec![0u8; frame::build_size(p.len())];
        let n = frame::build(ft, fl, &p, &mut out);
        out.truncate(n);
        out
    }

    /// Transporte en memoria: permite probar el bucle SIN red.
    struct Mem {
        entrada: Vec<u8>,
        pos: usize,
        salida: Vec<u8>,
    }
    impl Transport for Mem {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let n = (self.entrada.len() - self.pos).min(b.len());
            b[..n].copy_from_slice(&self.entrada[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
        fn write_all(&mut self, b: &[u8]) -> std::io::Result<()> {
            self.salida.extend_from_slice(b);
            Ok(())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn aplica_un_frame_y_responde_ack() {
        let carga = b"^FLOTA(BARCO,lat)=41.38";
        let mut t = Mem {
            entrada: frame_ddp(carga),
            pos: 0,
            salida: Vec::new(),
        };
        let mut d = DestinoMemoria::default();
        let mut logs = Vec::new();
        let r = atender(&mut t, &mut d, false, None, None, None, None, &mut |s: &str| logs.push(s.to_string()));

        assert_eq!(r.frames_aplicados, 1);
        assert_eq!(r.frames_fallidos, 0);
        assert_eq!(d.escrituras.len(), 1);
        assert_eq!(d.escrituras[0].0, "FLOTA");
        assert_eq!(d.escrituras[0].2, "41.38");

        // La salida debe ser un frame DDP de tipo SUCCESS.
        let ParseResult::Complete { frame, .. } = frame::parse(&t.salida) else {
            panic!("la respuesta no es un frame completo");
        };
        let resp = frame_to_ddp(frame.frame_type, frame.payload).unwrap();
        assert_eq!(resp.kind, msg_type::SUCCESS);
        assert_eq!(resp.num1, 7, "el id de mensaje debe volver intacto");
        assert_eq!(resp.num2, 3, "el circuito debe volver intacto");
    }

    #[test]
    fn varios_frames_en_un_solo_chunk() {
        let mut entrada = frame_ddp(b"^A(k)=1");
        entrada.extend(frame_ddp(b"^B(k)=2"));
        let mut t = Mem {
            entrada,
            pos: 0,
            salida: Vec::new(),
        };
        let mut d = DestinoMemoria::default();
        let r = atender(&mut t, &mut d, false, None, None, None, None, &mut |_: &str| {});
        assert_eq!(r.frames_aplicados, 2);
        assert_eq!(d.escrituras.len(), 2);
        assert_eq!(d.escrituras[0].0, "A");
        assert_eq!(d.escrituras[1].0, "B");
    }

    #[test]
    fn carga_invalida_no_escribe_y_responde_failure() {
        let mut t = Mem {
            entrada: frame_ddp(b"esto no es un set"),
            pos: 0,
            salida: Vec::new(),
        };
        let mut d = DestinoMemoria::default();
        let r = atender(&mut t, &mut d, false, None, None, None, None, &mut |_: &str| {});
        assert_eq!(r.frames_aplicados, 1);
        assert!(d.escrituras.is_empty(), "no debe escribir nada");
        let ParseResult::Complete { frame, .. } = frame::parse(&t.salida) else {
            panic!("sin respuesta");
        };
        let resp = frame_to_ddp(frame.frame_type, frame.payload).unwrap();
        assert_eq!(resp.kind, msg_type::FAILURE);
    }

    #[test]
    fn config_por_red_se_rechaza() {
        let mut d = DestinoMemoria::default();
        let mut logs = Vec::new();
        let e = aplicar_payload(b"^CONFIG(x)=y", &mut d, &mut |s| logs.push(s.to_string()))
            .unwrap_err();
        assert!(matches!(e, ErrorAplicar::NsInvalido(_)));
        assert!(d.escrituras.is_empty());
    }

    #[test]
    fn sysinfo_por_red_se_rechaza() {
        let mut d = DestinoMemoria::default();
        assert!(aplicar_payload(b"^SYSINFO(x)=y", &mut d, &mut |_| {}).is_err());
    }

    #[test]
    fn destino_solo_lectura_no_escribe() {
        let mut d = DestinoMemoria {
            solo_lectura: true,
            ..Default::default()
        };
        let e = aplicar_payload(b"^A(k)=1", &mut d, &mut |_| {}).unwrap_err();
        assert_eq!(e, ErrorAplicar::NoAceptaEscrituras);
        assert!(d.escrituras.is_empty());
    }

    /// Un frame que declara un payload razonable pero deja el buffer a medias
    /// NO debe aplicarse: se espera a tenerlo completo. Este test existe
    /// porque el primero que escribi usaba un byte 0x7f como "longitud
    /// absurda" y resulta que NO lo es: con el bit alto a 0 es una longitud
    /// corta (<64). Con el, `frame::parse` cerraba frames validos de 0 bytes
    /// y el nodo los contaba como aplicados. El test estaba mal y el bucle
    /// estaba bien; esto lo fija.
    #[test]
    fn frame_truncado_no_se_aplica() {
        // Longitud declarada 100 (u16), pero solo llegan 10 bytes de payload.
        let mut buf = vec![0x80u8, 100, 0, 0x01, 0x00];
        buf.extend_from_slice(&[0u8; 10]);
        let mut t = Mem {
            entrada: buf,
            pos: 0,
            salida: Vec::new(),
        };
        let mut d = DestinoMemoria::default();
        let r = atender(&mut t, &mut d, false, None, None, None, None, &mut |_: &str| {});
        assert_eq!(r.frames_aplicados, 0, "un frame truncado NO se aplica");
        assert!(d.escrituras.is_empty());
        assert_eq!(r.cierre, "par cerro");
    }

    /// Un buffer que supera MAX_FRAME sin contener un frame completo se
    /// descarta y se anota, sin contar frames inexistentes.
    #[test]
    fn buffer_desmesurado_se_descarta_sin_aplicar() {
        // Hyb128 modo u32 con valor enorme: imposible de completar.
        let mut buf = vec![0xC0u8, 0xFF, 0xFF, 0xFF, 0x7F];
        buf.extend(std::iter::repeat(0u8).take(MAX_FRAME + 10));
        let mut t = Mem {
            entrada: buf,
            pos: 0,
            salida: Vec::new(),
        };
        let mut d = DestinoMemoria::default();
        let r = atender(&mut t, &mut d, false, None, None, None, None, &mut |_: &str| {});
        assert!(d.escrituras.is_empty());
        assert_eq!(r.frames_aplicados, 0, "no debe contar frames inexistentes");
        assert!(
            r.frames_grandes > 0,
            "debe registrar que descarto un buffer desmesurado (resumen: {r:?})"
        );
    }

    #[test]
    fn auth_desde_flota_autoriza_barcos_certificados() {
        use crate::entrada;
        use crate::identidad::Identidad;
        use crate::profile::{minimal_profile, Identity, Sign};

        let raiz = Identidad::generar();
        let b1 = Identidad::generar();
        let b2 = Identidad::generar();
        let hub = Identidad::generar();

        let c1 = entrada::alta_de_barco_con_ml_dsa(
            &raiz,
            "Armadora",
            "B1",
            &b1.clave_publica_hex(),
            &b1.clave_publica_ml_dsa_hex(),
        )
        .expect("certificado B1");
        let c2 = entrada::alta_de_barco(&raiz, "Armadora", "B2", &b2.clave_publica_hex())
            .expect("certificado B2");

        let mut reg = crate::host_mvm::RegistroPdb::default();
        reg.insertar("B1", c1);
        reg.insertar("B2", c2);

        let mut p = minimal_profile();
        p.identity = Identity::Pubkey;
        p.clave_publica = Some(hub.clave_publica_hex());
        p.raiz_armador = Some(raiz.clave_publica_hex());
        p.raiz_armador_ml_dsa = Some(raiz.clave_publica_ml_dsa_hex());
        p.sign = Sign::HashChain;

        let cfg = auth_config_desde_flota(&p, &hub, &reg).expect("auth desde flota");
        assert_eq!(cfg.peers.len(), 2);
        assert!(cfg.buscar_peer(&b1.clave_publica()).is_some());
        assert!(cfg.buscar_peer(&b2.clave_publica()).is_some());
        assert!(cfg
            .buscar_peer(&b1.clave_publica())
            .unwrap()
            .ml_dsa
            .is_some());
        assert!(cfg
            .buscar_peer(&b2.clave_publica())
            .unwrap()
            .ml_dsa
            .is_none());
    }

    #[test]
    fn auth_desde_flota_rechaza_certificado_de_otra_raiz() {
        use crate::entrada;
        use crate::identidad::Identidad;
        use crate::profile::{minimal_profile, Identity, Sign};

        let raiz = Identidad::generar();
        let otra = Identidad::generar();
        let barco = Identidad::generar();
        let hub = Identidad::generar();

        let cert = entrada::alta_de_barco(&otra, "Otra", "B", &barco.clave_publica_hex())
            .expect("certificado de otra raiz");
        let mut reg = crate::host_mvm::RegistroPdb::default();
        reg.insertar("B", cert);

        let mut p = minimal_profile();
        p.identity = Identity::Pubkey;
        p.clave_publica = Some(hub.clave_publica_hex());
        p.raiz_armador = Some(raiz.clave_publica_hex());
        p.raiz_armador_ml_dsa = Some(raiz.clave_publica_ml_dsa_hex());
        p.sign = Sign::HashChain;

        assert!(
            auth_config_desde_flota(&p, &hub, &reg).is_err(),
            "un certificado de otra raiz no puede autorizar a nadie"
        );
    }
}
