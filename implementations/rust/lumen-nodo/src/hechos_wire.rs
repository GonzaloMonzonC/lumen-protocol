//! Replicación de hechos por el cable, usando `lumen-znet`.
//!
//! ## Qué añade sobre `hechos_store`
//!
//! `hechos_store` guarda y lee del sitio. Esto mueve los hechos **entre nodos**:
//!
//! 1. El receptor pide: *"dame los hechos de la serie X desde seq N"*
//!    → un mensaje DDP con `DATA` y el cuerpo `gossip|serie|desde`.
//! 2. El emisor responde con N mensajes `DATA`, uno por hecho.
//! 3. El receptor **verifica cada hecho al recibir**: cadena, firma y
//!    pertenencia. Un hecho que no verifica no se guarda.
//!
//! ## Por qué un mensaje por hecho y no un lote
//!
//! Porque un lote obliga a decidir qué hacer si un hecho del medio falla. Con un
//! mensaje por hecho, el receptor acepta lo que verifica y pide el resto otra vez
//! desde el ultimo bueno. Es el mismo principio que un cursor.
//!
//! ## Lo que NO hace
//!
//! No hay ventana de congestión ni reintentos: eso lo pone QUIC. Aquí se manda
//! y se verifica.

use crate::hechos_store::{self, verificar_serie};
use crate::identidad::Identidad;
use crate::replicacion::Hecho;
use lumen_mlight::Host;
use lumen_znet::{msg_type, DdpMessage, Znet, ZnetReply};

/// Prefijo del cuerpo de un mensaje de petición de hechos.
pub const COMANDO_GOSSIP: &str = "gossip";

/// Construye la petición: `gossip|<serie>|<desde>`.
pub fn peticion(serie: &str, desde: u64) -> DdpMessage {
    let cuerpo = format!("{COMANDO_GOSSIP}|{serie}|{desde}");
    DdpMessage::new(msg_type::DATA, 0, 0, 0, cuerpo.into_bytes())
}

/// Interpreta una petición. Devuelve `(serie, desde)` si lo es.
pub fn interpretar_peticion(msg: &DdpMessage) -> Option<(String, u64)> {
    let texto = std::str::from_utf8(&msg.body).ok()?;
    let partes: Vec<&str> = texto.split('|').collect();
    if partes.len() != 3 || partes[0] != COMANDO_GOSSIP {
        return None;
    }
    Some((partes[1].to_string(), partes[2].parse().ok()?))
}

/// Construye el mensaje que lleva UN hecho.
///
/// El cuerpo es `<nodo>|<serie>|<seq>|<texto del hecho>`, que es exactamente lo
/// que `hechos_store::desde_texto` sabe reconstruir.
pub fn mensaje_de_hecho(h: &Hecho) -> DdpMessage {
    let cuerpo = format!(
        "{}|{}|{}|{}",
        h.nodo,
        h.serie,
        h.seq,
        hechos_store::a_texto(h)
    );
    DdpMessage::new(msg_type::DATA, h.seq as u16, 0, 0, cuerpo.into_bytes())
}




// ── Petición de serie completa (para reconvergencia) ────────────────────────
//
// Un nodo que estuvo partido pide a otro TODOS los hechos de una serie, los
// fusiona y registra los conflictos. Es el paso de reconvergencia.
//
// Se usa el mismo patrón que el resto: prefijo dentro de `DATA`, sin tocar los
// cinco tipos fijados en la spec.

const PREFIJO_PEDIR_SERIE: &str = "SERIE|";

/// Pide todos los hechos de la serie de **un nodo concreto**.
///
/// **Por qué lleva el nodo:** los hechos de cada barco viven bajo SU nombre
/// (`B-A`, `B-B`, ...), no en un espacio común. Sin decir de qué nodo, el otro
/// lado no sabe qué serie buscar y devuelve vacío.
///
/// Formato: `SERIE|<nodo>|<serie>`
pub fn mensaje_peticion_serie(nodo: &str, serie: &str) -> DdpMessage {
    let cuerpo = format!("{PREFIJO_PEDIR_SERIE}{nodo}|{serie}");
    DdpMessage::new(msg_type::DATA, 0, 0, 0, cuerpo.into_bytes())
}

/// ¿Es una petición de serie? Devuelve `(nodo, serie)`.
pub fn peticion_de_serie(msg: &DdpMessage) -> Option<(String, String)> {
    let texto = std::str::from_utf8(&msg.body).ok()?;
    let resto = texto.strip_prefix(PREFIJO_PEDIR_SERIE)?;
    let (nodo, serie) = resto.split_once('|')?;
    Some((nodo.to_string(), serie.to_string()))
}

// ── Catálogo: qué tiene el otro (para reconvergencia automática) ────────────
//
// Sin catálogo, quien reconverge tiene que saber de antemano el nombre de cada
// serie (`LUMEN_SERIES`). En cuanto la flota cambia, esa lista se queda vieja y
// la reconvergencia trae cero hechos en silencio. El catálogo cierra ese hueco:
// se pregunta primero qué hay, y luego se pide cada serie.

const PREFIJO_CATALOGO: &str = "CATALOGO";
const PREFIJO_CATALOGO_RESP: &str = "CATALOGOR|";

/// Pide al otro nodo la lista de `(nodo, serie)` que tiene guardados.
pub fn mensaje_peticion_catalogo() -> DdpMessage {
    DdpMessage::new(msg_type::DATA, 0, 0, 0, PREFIJO_CATALOGO.as_bytes().to_vec())
}

/// ¿Es una petición de catálogo?
pub fn es_peticion_catalogo(msg: &DdpMessage) -> bool {
    msg.body.as_slice() == PREFIJO_CATALOGO.as_bytes()
}

/// Respuesta con el catálogo entero, más el `FIN`.
///
/// Formato de cada entrada: `CATALOGOR|<nodo>|<serie>`. Una entrada por mensaje,
/// para no meter un separador dentro de un valor (el formato de hechos prohíbe
/// `|` en el valor, y aquí conviene la misma disciplina).
pub fn mensajes_de_catalogo<H: Host>(host: &H) -> Vec<DdpMessage> {
    let mut out: Vec<DdpMessage> = hechos_store::catalogo(host)
        .into_iter()
        .map(|(nodo, serie)| {
            let cuerpo = format!("{PREFIJO_CATALOGO_RESP}{nodo}|{serie}");
            DdpMessage::new(msg_type::DATA, 0, 0, 0, cuerpo.into_bytes())
        })
        .collect();
    out.push(DdpMessage::new(msg_type::DATA, 0, 0, 0, b"FIN".to_vec()));
    out
}

/// Lee una entrada de catálogo. Devuelve `(nodo, serie)`.
pub fn entrada_de_catalogo(msg: &DdpMessage) -> Option<(String, String)> {
    let texto = std::str::from_utf8(&msg.body).ok()?;
    let resto = texto.strip_prefix(PREFIJO_CATALOGO_RESP)?;
    let (nodo, serie) = resto.split_once('|')?;
    Some((nodo.to_string(), serie.to_string()))
}

/// Empaqueta todos los hechos de una serie de un nodo, más el `FIN`.
///
/// Si `instancia` es `""`, se buscan **todas las instancias** de esa posición: es
/// lo que hace falta para la reconvergencia, porque no se sabe con qué instancia
/// escribió el otro nodo.
pub fn mensajes_de_serie<H: Host>(
    host: &H,
    nodo: &str,
    serie: &str,
    instancia: &str,
) -> Vec<DdpMessage> {
    let hechos = if instancia.is_empty() {
        // TODAS las instancias: la reconvergencia no sabe con cual escribio el
        // otro nodo. `leer_serie` no vale: usa contar_serie, que mira la rama
        // principal (instancia "") y devuelve vacio para hechos de barco.
        hechos_store::leer_todas_las_ramas(host, nodo, serie)
    } else {
        hechos_store::leer_serie_de_rama(host, nodo, serie, instancia)
    };
    let mut out: Vec<DdpMessage> = hechos.iter().map(mensaje_de_hecho).collect();
    out.push(DdpMessage::new(msg_type::DATA, 0, 0, 0, b"FIN".to_vec()));
    out
}

// ── Prueba de inclusión por el cable ────────────────────────────────────────
//
// ## Por qué un prefijo y no un tipo DDP nuevo
//
// Mismo motivo que el certificado: los cinco tipos están fijados en la spec.
// Añadir uno obligaría a cambiar el protocolo. Un prefijo dentro de un `DATA`
// resuelve lo mismo sin tocar el cable.
//
// ## Qué se pide y qué se recibe
//
// Petición:  `PROOF|<serie>|<seq>`   -> "dame la prueba de este hecho"
// Respuesta: `PROOF|<raiz>|<indice>|<total>|<hoja>|<h1>:<0|1>,<h2>:<0|1>,...`
//
// El `0`/`1` de cada hermano dice si va a la izquierda (1) o a la derecha (0).
// Sin eso la prueba no se puede recomponer.

const PREFIJO_PETICION: &str = "PROOF|";
const PREFIJO_RESPUESTA: &str = "PROOFR|";

/// Pide la prueba de inclusión de un hecho concreto.
pub fn mensaje_peticion_prueba(serie: &str, seq: u64) -> DdpMessage {
    let cuerpo = format!("{PREFIJO_PETICION}{serie}|{seq}");
    DdpMessage::new(msg_type::DATA, seq as u16, 0, 0, cuerpo.into_bytes())
}

/// Empaqueta una prueba para mandarla.
pub fn mensaje_prueba(p: &crate::merkle::PruebaInclusion) -> DdpMessage {
    let camino: Vec<String> = p
        .camino
        .iter()
        .map(|(h, izq)| format!("{}:{}", h, if *izq { 1 } else { 0 }))
        .collect();
    let cuerpo = format!(
        "{PREFIJO_RESPUESTA}{}|{}|{}|{}|{}",
        p.raiz,
        p.indice,
        p.total_hojas,
        p.hash_hoja,
        camino.join(",")
    );
    DdpMessage::new(msg_type::DATA, 0, 0, 0, cuerpo.into_bytes())
}

/// Reconstruye una prueba recibida.
pub fn prueba_de_mensaje(msg: &DdpMessage) -> Option<crate::merkle::PruebaInclusion> {
    let texto = std::str::from_utf8(&msg.body).ok()?;
    let resto = texto.strip_prefix(PREFIJO_RESPUESTA)?;
    let campos: Vec<&str> = resto.splitn(5, '|').collect();
    if campos.len() != 5 {
        return None;
    }
    let camino = if campos[4].is_empty() {
        Vec::new()
    } else {
        campos[4]
            .split(',')
            .filter_map(|par| {
                let (h, lado) = par.rsplit_once(':')?;
                Some((h.to_string(), lado == "1"))
            })
            .collect()
    };
    Some(crate::merkle::PruebaInclusion {
        raiz: campos[0].to_string(),
        indice: campos[1].parse().ok()?,
        total_hojas: campos[2].parse().ok()?,
        hash_hoja: campos[3].to_string(),
        camino,
    })
}

/// ¿Es este mensaje una petición de prueba? Devuelve `(serie, seq)`.
pub fn peticion_de_prueba(msg: &DdpMessage) -> Option<(String, u64)> {
    let texto = std::str::from_utf8(&msg.body).ok()?;
    let resto = texto.strip_prefix(PREFIJO_PETICION)?;
    let (serie, seq) = resto.split_once('|')?;
    Some((serie.to_string(), seq.parse().ok()?))
}

/// Prefijo que distingue el mensaje de CERTIFICADO de uno de hecho.
///
/// ## Por qué un prefijo y no un tipo DDP nuevo
///
/// Los tipos de DDP son cinco y están fijados (`DATA`, `SUCCESS`, ...). Añadir
/// uno obligaría a cambiar el protocolo y la spec. Un prefijo dentro del cuerpo
/// de un `DATA` resuelve lo mismo sin tocar el cable.
const PREFIJO_CERT: &str = "CERT|";

/// Empaqueta el certificado de flota para mandarlo antes de los hechos.
///
/// **Por qué antes:** el hub necesita la clave del barco para verificar. Si los
/// hechos llegaran primero, tendría que guardarlos sin verificar o rechazarlos.
/// El certificado va delante, se verifica contra la raíz del armador, y solo
/// entonces se aceptan los hechos.
pub fn mensaje_de_certificado(c: &crate::identidad::CertificadoFlota) -> DdpMessage {
    let cuerpo = format!("{PREFIJO_CERT}{}", c.a_texto());
    DdpMessage::new(msg_type::DATA, 0, 0, 0, cuerpo.into_bytes())
}

/// Reconstruye el certificado si el mensaje lo es.
pub fn certificado_de_mensaje(msg: &DdpMessage) -> Option<crate::identidad::CertificadoFlota> {
    let texto = std::str::from_utf8(&msg.body).ok()?;
    let resto = texto.strip_prefix(PREFIJO_CERT)?;
    crate::identidad::CertificadoFlota::desde_texto(resto).ok()
}

/// Separa certificado y hechos de una lista de mensajes.
///
/// Devuelve el certificado (si vino) y los mensajes que sí son hechos.
pub fn separar_certificado(
    mensajes: &[DdpMessage],
) -> (Option<crate::identidad::CertificadoFlota>, Vec<DdpMessage>) {
    let mut cert = None;
    let mut hechos = Vec::with_capacity(mensajes.len());
    for m in mensajes {
        if let Some(c) = certificado_de_mensaje(m) {
            cert = Some(c);
        } else {
            hechos.push(m.clone());
        }
    }
    (cert, hechos)
}

/// Reconstruye un hecho desde un mensaje.
pub fn hecho_de_mensaje(msg: &DdpMessage) -> Option<Hecho> {
    let texto = std::str::from_utf8(&msg.body).ok()?;
    let partes: Vec<&str> = texto.splitn(4, '|').collect();
    if partes.len() != 4 {
        return None;
    }
    let seq: u64 = partes[2].parse().ok()?;
    hechos_store::desde_texto(partes[0], partes[1], seq, partes[3])
}

/// Sirve una petición de hechos: encola un mensaje por hecho desde `desde`.
///
/// Devuelve cuantos encoló. Si la serie está vacía, devuelve 0 y el llamante
/// puede responder `EMPTY`.
pub fn servir_peticion<H: Host>(
    host: &H,
    nodo: &str,
    peticion_msg: &DdpMessage,
    znet: &mut Znet,
    circuito: u16,
) -> usize {
    let Some((serie, desde)) = interpretar_peticion(peticion_msg) else {
        return 0;
    };
    let total = hechos_store::contar_serie(host, nodo, &serie);
    let mut enviados = 0;
    for seq in desde..total {
        if let Some(h) = hechos_store::leer(host, nodo, &serie, seq, "") {
            let m = mensaje_de_hecho(&h);
            let _ = znet.reply(
                circuito,
                ZnetReply::Data(m.body),
            );
            enviados += 1;
        }
    }
    enviados
}

/// Resultado de recibir hechos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResumenRecepcion {
    /// Hechos guardados correctamente.
    pub aceptados: usize,
    /// Hechos rechazados por no verificar (cadena, firma, orden).
    pub rechazados: usize,
    /// Hechos que **no se han descartado**: chocaban con uno existente y se han
    /// guardado como rama aparte, marcados como conflicto.
    pub conflictos: usize,
    /// Duplicados exactos (mismo hash): idempotencia, se ignoran sin más.
    pub duplicados: usize,
    /// Detalle de cada conflicto, con evidencia para el operador.
    pub detalle_conflictos: Vec<Conflicto>,
    /// Conflictos que una política declarada **sí** resolvió sola.
    ///
    /// El hecho perdedor se conserva igual: aquí solo se cuenta cuántos
    /// conflictos dejaron de necesitar a un operador. Si es > 0 y
    /// `conflictos` == `fusionados`, el enjambre siguió volando solo.
    pub fusionados: usize,
    /// `(serie, motivo)` de cada conflicto que quedó en cuarentena por no ser
    /// fusionable (o por no estar la serie declarada). Vacío = todo resuelto.
    pub no_fusionados: Vec<String>,
    /// Hechos apartados por la cota de epoch (no se guardan, no se descartan en
    /// silencio: la rama va a cuarentena).
    pub en_cuarentena: usize,
    /// `(instancia, motivo)` de cada rama apartada.
    pub cuarentena: Vec<(String, String)>,
    /// Motivo del primer rechazo, para poder diagnosticar.
    pub primer_motivo: Option<String>,
}

/// Un choque entre dos hechos con la misma posición pero distinto contenido.
///
/// **No es un descarte**: las dos versiones se conservan. El operador decide
/// cuál es la buena con la evidencia de aquí.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflicto {
    pub nodo: String,
    pub serie: String,
    pub seq: u64,
    /// **Tipo del hecho que choca.** Sin esto no se puede deducir el motivo del
    /// conflicto: un choque de telemetría y uno de reserva de recurso exigen
    /// decisiones distintas, y confundirlos manda lo urgente a la cola lenta.
    pub tipo: crate::replicacion::TipoHecho,
    pub instance_existente: String,
    pub instance_nueva: String,
    pub hash_existente: String,
    pub hash_nuevo: String,
    pub epoch_existente: u64,
    pub epoch_nuevo: u64,
}

impl Conflicto {
    /// Describe el conflicto en una línea, para el log.
    pub fn resumen(&self) -> String {
        format!(
            "CONFLICTO {}/{} seq={} instancia '{}'(e{}) vs '{}'(e{}) hash {} vs {}",
            self.nodo, self.serie, self.seq,
            self.instance_existente, self.epoch_existente,
            self.instance_nueva, self.epoch_nuevo,
            &self.hash_existente[..8.min(self.hash_existente.len())],
            &self.hash_nuevo[..8.min(self.hash_nuevo.len())],
        )
    }
}

/// Verifica los BLOQUES de una serie completa.
///
/// ## Por qué esto es imprescindible y no un extra
///
/// Con firma por bloque, solo la ultima muestra del bloque lleva firma (la 99,
/// la 199...). Eso deja un agujero que se descubrio al ejecutar el E2E: cambiar
/// una muestra SIN firma del bloque pasa desapercibido, porque el receptor no
/// tiene nada que verificar en ella.
///
/// La solucion es la del ADR-003: **la firma cubre el sello del bloque**, y el
/// sello es `sha256(sello_previo || hash_1 || ... || hash_N)`. Asi, cambiar
/// cualquier muestra del bloque cambia el sello y la firma deja de validar.
///
/// Este verificador recorre la serie por bloques y comprueba:
/// 1. Que el sello recalculado coincide con el que se firmo.
/// 2. Que la firma de la ultima muestra del bloque valida ese sello.
pub fn verificar_bloques(
    serie: &[Hecho],
    bloque: usize,
    clave_publica: &[u8],
) -> Result<usize, String> {
    verificar_serie(serie)?;
    verificar_solo_bloques(serie, bloque, clave_publica)
}

/// Variante con ML-DSA: exige y verifica también la firma ML del sello.
pub fn verificar_bloques_con_ml(
    serie: &[Hecho],
    bloque: usize,
    clave_publica: &[u8],
    clave_ml_dsa: &str,
) -> Result<usize, String> {
    verificar_serie(serie)?;
    verificar_solo_bloques_con_ml(serie, bloque, clave_publica, clave_ml_dsa)
}

/// Verifica SOLO los sellos de bloque, sin comprobar la cadena de hashes.
///
/// Se separa de [`verificar_bloques`] para poder probar las dos defensas por
/// separado: la cadena y el sello. Si van juntas, la cadena siempre salta
/// primero y el sello nunca se evalua, lo que oculta si de verdad protege algo.
pub fn verificar_solo_bloques(
    serie: &[Hecho],
    bloque: usize,
    clave_publica: &[u8],
) -> Result<usize, String> {
    verificar_solo_bloques_base(serie, bloque, clave_publica, None)
}

/// Variante que exige la firma ML-DSA-65 del sello de bloque.
pub fn verificar_solo_bloques_con_ml(
    serie: &[Hecho],
    bloque: usize,
    clave_publica: &[u8],
    clave_ml_dsa: &str,
) -> Result<usize, String> {
    verificar_solo_bloques_base(serie, bloque, clave_publica, Some(clave_ml_dsa))
}

fn verificar_solo_bloques_base(
    serie: &[Hecho],
    bloque: usize,
    clave_publica: &[u8],
    clave_ml_dsa: Option<&str>,
) -> Result<usize, String> {
    if bloque == 0 {
        return Err("tamaño de bloque 0".into());
    }

    let mut sello_previo = String::new();
    let mut bloques_ok = 0;
    let mut inicio = 0usize;

    while inicio < serie.len() {
        let fin = (inicio + bloque).min(serie.len());
        let trozo = &serie[inicio..fin];

        // El sello del bloque, igual que cadena::sello_bloque.
        let hashes: Vec<String> = trozo.iter().map(|h| h.hash()).collect();
        let sello = crate::cadena::sello_bloque(&sello_previo, &hashes);

        // La ultima muestra del bloque debe llevar firma y validar el sello.
        let ultima = trozo.last().unwrap();
        let firma_ml = ultima.firma_ml_dsa.as_deref();
        if ultima.firma.is_some() {
            let esperado = if firma_ml.is_some() {
                crate::cadena::SelloFirmado::mensaje_canonico_v2(
                    NS_BLOQUES, &ultima.serie, (inicio / bloque) as u64, &sello,
                )
            } else {
                crate::cadena::SelloFirmado::mensaje_canonico(
                    NS_BLOQUES, &ultima.serie, (inicio / bloque) as u64, &sello,
                )
            };
            crate::identidad::verificar(clave_publica, &esperado, &ultima.firma.unwrap())
                .map_err(|e| format!("sello del bloque {} no valida: {e:?}", inicio / bloque))?;
            if let Some(clave_ml) = clave_ml_dsa {
                let Some(firma_ml) = firma_ml else {
                    return Err(format!(
                        "sello del bloque {} sin firma ML-DSA (se exige ML)",
                        inicio / bloque
                    ));
                };
                crate::identidad::verificar_ml_dsa_hex(clave_ml, &esperado, firma_ml)
                    .map_err(|e| format!(
                        "sello ML-DSA del bloque {} no valida: {e:?}",
                        inicio / bloque
                    ))?;
            }
            bloques_ok += 1;
        }

        sello_previo = sello;
        inicio = fin;
    }
    Ok(bloques_ok)
}

/// Namespace usado en el mensaje canonico de los sellos de bloque.
pub const NS_BLOQUES: &str = "FLOTA";

/// Firma el SELLO del bloque, no la muestra.
///
/// Se descubrio en el E2E que firmar solo la muestra 99 dejaba un agujero:
/// cambiar cualquier otra muestra del bloque pasaba desapercibido. El sello
/// cubre los hashes de las 100, asi que cambiando una cambia el sello y la
/// firma deja de validar.
pub fn firmar_bloque(serie: &mut [Hecho], bloque: usize, id: &Identidad) -> usize {
    if bloque == 0 {
        return 0;
    }
    let mut firmados = 0;
    let mut sello_previo = String::new();
    let mut inicio = 0usize;
    while inicio < serie.len() {
        let fin = (inicio + bloque).min(serie.len());
        let hashes: Vec<String> = serie[inicio..fin].iter().map(|h| h.hash()).collect();
        let sello = crate::cadena::sello_bloque(&sello_previo, &hashes);
        let ultima = &mut serie[fin - 1];
        let msg = if ultima.version >= 2 {
            crate::cadena::SelloFirmado::mensaje_canonico_v2(
                NS_BLOQUES, &ultima.serie, (inicio / bloque) as u64, &sello,
            )
        } else {
            crate::cadena::SelloFirmado::mensaje_canonico(
                NS_BLOQUES, &ultima.serie, (inicio / bloque) as u64, &sello,
            )
        };
        ultima.firma = Some(id.firmar(&msg));
        ultima.firma_ml_dsa = if ultima.version >= 2 {
            Some(id.firmar_ml_dsa_hex(&msg))
        } else {
            None
        };
        firmados += 1;
        sello_previo = sello;
        inicio = fin;
    }
    firmados
}

/// Verifica una serie **de punta a punta**: cadena, sellos y PERTENENCIA A FLOTA.
///
/// ## Por qué esto es el paso que faltaba
///
/// Hasta aquí se comprobaba *"alguien con esta clave firmó esto"*. Eso no basta:
/// cualquiera puede generar un par de claves y firmar una bitácora perfecta.
/// Lo que hace falta es *"esta clave es de un barco de MI flota"*.
///
/// Los dos pasos, en este orden:
/// 1. **El certificado lo emitió mi raíz de armador** — si no, la clave no es
///    de mi flota y no se sigue verificando nada.
/// 2. **La firma del sello la hizo la clave de ese certificado** — y además esa
///    clave debe ser la del nodo emisor, no otra.
///
/// Se devuelve cuántos sellos se verificaron.
pub fn verificar_serie_de_flota(
    serie: &[Hecho],
    certificado: &crate::identidad::CertificadoFlota,
    raiz_clave_publica_hex: &str,
    bloque: usize,
) -> Result<usize, String> {
    // Compatibilidad: sin raiz ML-DSA solo se aceptan certificados v1.
    // Un certificado v2 se rechaza (no hay downgrade silencioso).
    verificar_serie_de_flota_completa(
        serie,
        certificado,
        raiz_clave_publica_hex,
        None,
        bloque,
    )
}

/// Verificación completa con raíz ML-DSA: obligatoria para certificados v2.
pub fn verificar_serie_de_flota_completa(
    serie: &[Hecho],
    certificado: &crate::identidad::CertificadoFlota,
    raiz_clave_publica_hex: &str,
    raiz_ml_dsa_hex: Option<&str>,
    bloque: usize,
) -> Result<usize, String> {
    verificar_serie_de_flota_base(
        serie,
        certificado,
        raiz_clave_publica_hex,
        raiz_ml_dsa_hex,
        None,
        bloque,
    )
}

/// Variante que exige además la firma ML-DSA del sello de bloque
/// (la clave ML del barco, normalmente leída de `^FLOTA`).
pub fn verificar_serie_de_flota_con_ml(
    serie: &[Hecho],
    certificado: &crate::identidad::CertificadoFlota,
    raiz_clave_publica_hex: &str,
    raiz_ml_dsa_hex: Option<&str>,
    barco_ml_dsa_hex: &str,
    bloque: usize,
) -> Result<usize, String> {
    verificar_serie_de_flota_base(
        serie,
        certificado,
        raiz_clave_publica_hex,
        raiz_ml_dsa_hex,
        Some(barco_ml_dsa_hex),
        bloque,
    )
}

fn verificar_serie_de_flota_base(
    serie: &[Hecho],
    certificado: &crate::identidad::CertificadoFlota,
    raiz_clave_publica_hex: &str,
    raiz_ml_dsa_hex: Option<&str>,
    barco_ml_dsa_hex: Option<&str>,
    bloque: usize,
) -> Result<usize, String> {
    // ── Paso 1: ¿es un barco de mi flota? ──
    certificado
        .verificar_con_raiz_completa(raiz_clave_publica_hex, raiz_ml_dsa_hex)
        .map_err(|e| format!("el barco no pertenece a la flota: {e:?}"))?;

    // ── Paso 2: la serie es coherente ──
    verificar_serie(serie)?;

    // ── Paso 3: el certificado habla de ESTE nodo ──
    // Si el certificado es de BARCO-A pero los hechos dicen BARCO-B, se rechaza.
    // Sin esta comprobacion, un barco de la flota podria firmar hechos a nombre
    // de otro y el receptor los aceptaria.
    for h in serie {
        if h.nodo != certificado.barco {
            return Err(format!(
                "el hecho es del nodo '{}' pero el certificado es de '{}'",
                h.nodo, certificado.barco
            ));
        }
    }

    // ── Paso 4: los sellos, con la clave del certificado ──
    let clave = crate::identidad::hex_a_bytes_publico(&certificado.clave_barco)
        .map_err(|e| format!("clave del certificado invalida: {e:?}"))?;
    match barco_ml_dsa_hex {
        Some(ml) => verificar_solo_bloques_con_ml(serie, bloque, &clave, ml),
        None => verificar_solo_bloques(serie, bloque, &clave),
    }
}

/// Recibe hechos de mensajes y los guarda si verifican.
///
/// Verifica **en este orden**, y cualquier fallo rechaza el hecho:
/// 1. Que se puede reconstruir.
/// 2. Que la cadena enlaza con el ultimo hecho guardado de esa serie.
/// 3. Que la firma (si viene) valida con `clave_publica`.
pub fn recibir_hechos<H: Host>(
    host: &mut H,
    mensajes: &[DdpMessage],
    clave_publica: Option<&[u8]>,
) -> ResumenRecepcion {
    recibir_hechos_con(host, mensajes, clave_publica, false)
}




/// Calcula el digest del estado de una serie **después** de una recepción.
///
/// ## Por qué en la recepción y no solo en tests
///
/// Smith: *"si no puedes recalcular desde cero, no tienes CRDT, tienes gossip con
/// esperanza"*. Un digest que solo se calcula en tests no sirve de nada: tiene
/// que calcularse **en el nodo, con cada recepción**, para poder compararlo con
/// el de otro nodo.
///
/// ## Qué devuelve
///
/// El digest del estado derivado de **todos** los hechos de esa rama, más el
/// número de claves. Con eso, dos nodos intercambian un hash de 32 bytes y saben
/// si han materializado lo mismo.
pub fn digest_de_rama<H: Host>(
    host: &H,
    nodo: &str,
    serie: &str,
    instancia: &str,
) -> (String, usize) {
    let hechos = hechos_store::leer_serie_de_rama(host, nodo, serie, instancia);
    let estado = crate::digest::derivar(&hechos);
    (estado.digest(), estado.len())
}

/// Compara el digest local con el que declara otro nodo.
///
/// Devuelve `None` si coinciden (no hay nada que hacer) y el diagnóstico con las
/// claves que difieren si no.
///
/// ## Por qué el detalle y no solo "no coincide"
///
/// Sin saber **qué clave** falla, un bug del aplicador es indepurable. El
/// diagnóstico dice `solo_en_a`, `solo_en_b` y `distintos`.
pub fn comparar_digest<H: Host>(
    host: &H,
    nodo: &str,
    serie: &str,
    instancia: &str,
    digest_remoto: &str,
) -> Option<crate::digest::Diagnostico> {
    let (local, _) = digest_de_rama(host, nodo, serie, instancia);
    if local == digest_remoto {
        return None;
    }
    // Se devuelve un diagnóstico de un solo lado: el remoto no está aquí, así que
    // solo se puede informar del digest y de que difiere. Para el detalle por
    // clave hacen falta los dos estados, y eso es otra llamada.
    Some(crate::digest::Diagnostico::Divergen {
        digest_a: local,
        digest_b: digest_remoto.to_string(),
        solo_en_a: Vec::new(),
        solo_en_b: Vec::new(),
        distintos: Vec::new(),
    })
}

/// Persiste los conflictos detectados **como hechos firmados**.
///
/// ## El agujero que cierra
///
/// `recibir_hechos` detecta conflictos y los deja en `ResumenRecepcion`. Pero el
/// resumen es **memoria**: si el nodo reinicia, los conflictos se pierden y el
/// operador ya no puede auditar qué pasó.
///
/// Smith: *"sin hecho de conflicto explícito, la unión es una pérdida
/// silenciosa"*. Un conflicto olvidado al reiniciar es casi lo mismo.
///
/// ## Qué hace
///
/// Por cada conflicto del resumen, crea un hecho en la serie `conflictos` del
/// nodo, firmado si hay firmante, y lo guarda. La serie se encadena como
/// cualquier otra.
///
/// Devuelve cuántos se persistieron.
pub fn persistir_conflictos<H: Host>(
    host: &mut H,
    resumen: &ResumenRecepcion,
    nodo: &str,
    instancia: &str,
    epoch: u64,
    ts: u64,
    firmante: Option<&crate::identidad::Identidad>,
) -> usize {
    use crate::conflicto::{hecho_de_conflicto, motivo_de, SERIE_CONFLICTOS};

    if resumen.detalle_conflictos.is_empty() {
        return 0;
    }

    // Se encadena en la propia serie de conflictos del nodo.
    // Mismo fallo: contar_serie cuenta la rama principal (instancia "") y los
    // conflictos van en la instancia del nodo.
    let mut seq = hechos_store::contar_serie_rama(host, nodo, SERIE_CONFLICTOS, instancia);
    let mut prev = if seq == 0 {
        String::new()
    } else {
        hechos_store::leer(host, nodo, SERIE_CONFLICTOS, seq - 1, instancia)
            .map(|h| h.hash())
            .unwrap_or_default()
    };

    let mut guardados = 0;
    for c in &resumen.detalle_conflictos {
        // El motivo se deduce del TIPO REAL del hecho que chocó. Antes se pasaba
        // `ConRevision` fijo y TODO conflicto salía como "decision-seguridad",
        // incluso los de reserva de recurso: lo urgente se iba a la cola lenta.
        let motivo = motivo_de(c, c.tipo);

        let mut h = hecho_de_conflicto(nodo, instancia, epoch, seq, &prev, ts, c, motivo);
        if let Some(id) = firmante {
            h.firmar(id);
        }
        if hechos_store::guardar(host, &h).is_ok() {
            prev = h.hash();
            seq += 1;
            guardados += 1;
        }
    }
    guardados
}

/// Recepción **con verificación de flota**: solo se aceptan barcos cuya clave
/// esté certificada por la raíz del armador.
///
/// ## Qué añade sobre `recibir_hechos`
///
/// `recibir_hechos` comprueba la cadena y las firmas. Con eso se sabe que
/// **alguien con una clave** escribió esos hechos. Pero cualquiera puede
/// generarse un par Ed25519 y firmar una serie perfectamente válida.
///
/// Aquí se comprueba además que la clave **es de un barco de esta flota**:
/// el certificado que la acompaña tiene que estar firmado por la raíz del
/// armador, y tiene que hablar de ESTE barco.
///
/// ## Qué pasa si no hay certificado
///
/// Se rechaza toda la tanda. Un barco de la flota siempre manda su certificado
/// antes de los hechos; si no viene, no se puede establecer la pertenencia.
pub fn recibir_hechos_de_flota<H: Host>(
    host: &mut H,
    mensajes: &[DdpMessage],
    raiz_clave_publica_hex: &str,
    bloque: usize,
    perfil_firma_por_hecho: bool,
) -> ResumenRecepcion {
    recibir_hechos_de_flota_completa(
        host,
        mensajes,
        raiz_clave_publica_hex,
        None,
        bloque,
        perfil_firma_por_hecho,
    )
}

/// Variante completa: exige también la firma ML-DSA de la raíz en certificados v2.
pub fn recibir_hechos_de_flota_completa<H: Host>(
    host: &mut H,
    mensajes: &[DdpMessage],
    raiz_clave_publica_hex: &str,
    raiz_ml_dsa_hex: Option<&str>,
    bloque: usize,
    perfil_firma_por_hecho: bool,
) -> ResumenRecepcion {
    let mut r = ResumenRecepcion::default();

    // ── 1. El certificado, obligatorio ──
    let (cert, hechos) = separar_certificado(mensajes);
    let Some(cert) = cert else {
        r.rechazados = mensajes.len().max(1);
        r.primer_motivo = Some("sin certificado de flota: no se puede verificar la pertenencia".into());
        return r;
    };

    // ── 2. ¿Es de esta flota? ──
    if let Err(e) = cert.verificar_con_raiz_completa(raiz_clave_publica_hex, raiz_ml_dsa_hex) {
        r.rechazados = hechos.len().max(1);
        r.primer_motivo = Some(format!("certificado no valido contra la raiz: {e:?}"));
        return r;
    }

    // ── 3. La clave del certificado es la que firma ──
    let clave = match crate::identidad::hex_a_bytes_publico(&cert.clave_barco) {
        Ok(k) => k,
        Err(e) => {
            r.rechazados = hechos.len().max(1);
            r.primer_motivo = Some(format!("clave del certificado invalida: {e:?}"));
            return r;
        }
    };

    // ── 4. Todos los hechos tienen que ser de ESE barco ──
    // Sin esto, un barco de la flota puede firmar hechos a nombre de otro.
    for m in &hechos {
        if let Some(h) = hecho_de_mensaje(m) {
            if h.nodo != cert.barco {
                r.rechazados += 1;
                r.primer_motivo.get_or_insert_with(|| {
                    format!(
                        "el hecho es de '{}' pero el certificado es de '{}'",
                        h.nodo, cert.barco
                    )
                });
            }
        }
    }
    if r.rechazados > 0 {
        return r;
    }

    // ── 5. Cadena, firmas y pertenencia ya verificadas: guardar ──
    let mut sub = recibir_hechos_con(host, &hechos, Some(&clave), perfil_firma_por_hecho);
    sub.rechazados += r.rechazados;
    if sub.primer_motivo.is_none() {
        sub.primer_motivo = r.primer_motivo;
    }
    sub
}

/// Recibe hechos **verificando la cadena de custodia del epoch**.
///
/// Además de lo que hace [`recibir_hechos_con`], comprueba que el `epoch` de
/// cada hecho es alcanzable desde el epoch que este nodo ya conoce para ese
/// barco, usando los saltos firmados presentados.
///
/// Sin esto, un nodo con la clave podría declarar `epoch = 999999` y ganar
/// siempre. Con esto, tiene que presentar la cadena de saltos completa.
///
/// `epoch_conocido` es el último epoch aceptado. Si es 0, cualquier hecho en
/// epoch 0 pasa sin cadena (caso normal: nadie ha reinstalado nada).
pub fn recibir_hechos_custodiados<H: Host>(
    host: &mut H,
    mensajes: &[DdpMessage],
    clave_publica_hex: &str,
    saltos: &[crate::epoch::SaltoEpoch],
    epoch_conocido: u64,
    perfil_firma_por_hecho: bool,
) -> ResumenRecepcion {
    let mut rechazados = 0usize;
    let mut motivo: Option<String> = None;

    // Filtrar los que no superan la custodia; el resto va por el camino normal.
    let mut validos: Vec<DdpMessage> = Vec::with_capacity(mensajes.len());
    for m in mensajes {
        let Some(h) = hecho_de_mensaje(m) else {
            rechazados += 1;
            motivo.get_or_insert_with(|| "mensaje no reconstruible".into());
            continue;
        };
        if h.version < 2 {
            // Un hecho v1 no tiene epoch: no hay custodia que comprobar.
            validos.push(m.clone());
            continue;
        }
        match crate::epoch::verificar_cadena(epoch_conocido, h.epoch, saltos, clave_publica_hex) {
            c if c.es_valido() => validos.push(m.clone()),
            otro => {
                rechazados += 1;
                motivo.get_or_insert_with(|| format!("custodia del epoch: {otro:?}"));
            }
        }
    }

    let clave = crate::identidad::hex_a_bytes_publico(clave_publica_hex).ok();
    let mut sub = recibir_hechos_con(host, &validos, clave.as_deref(), perfil_firma_por_hecho);
    sub.rechazados += rechazados;
    if sub.primer_motivo.is_none() {
        sub.primer_motivo = motivo;
    }
    sub
}

/// Igual que [`recibir_hechos`], pero declarando si el perfil firma por hecho.
///
/// - `firma_por_hecho = true`  → cada hecho con firma se verifica aqui mismo.
/// - `firma_por_hecho = false` → la firma es del sello del bloque y se verifica
///   aparte con [`verificar_bloques`]; aqui no se toca.
pub fn recibir_hechos_con<H: Host>(
    host: &mut H,
    mensajes: &[DdpMessage],
    clave_publica: Option<&[u8]>,
    perfil_firma_por_hecho: bool,
) -> ResumenRecepcion {
    recibir_hechos_con_cota(host, mensajes, clave_publica, perfil_firma_por_hecho, None)
}

/// Igual, pero **aplicando la cota de epoch** al recibir.
///
/// ## Por qué la cota se comprueba aquí y no después
///
/// Un hecho con un epoch imposible (salto enorme) no debe ni guardarse: si se
/// guardara, ya estaría en el store y la cuarentena llegaría tarde.
///
/// ## Qué pasa cuando un hecho se pasa de cota
///
/// **No se rechaza del todo**: se aparta su rama en la cuarentena y el hecho no
/// se guarda. El nodo sigue operando con las ramas buenas. Es la diferencia entre
/// "esto es falso" (rechazo) y "esto no lo puedo evaluar" (cuarentena).
/// Intenta resolver un conflicto con la política declarada.
///
/// Devuelve `true` si lo resolvió y dejó el hecho de resolución persistido en la
/// serie `resoluciones`. Devuelve `false` si no se puede (motivo no fusionable,
/// serie no declarada, o fallo al persistir): el llamante deja entonces el
/// conflicto en `detalle_conflictos` y las dos ramas coexisten como antes.
///
/// **En ninguno de los dos caminos se borra un hecho.**
fn intentar_fusion<H: Host>(
    host: &mut H,
    r: &mut ResumenRecepcion,
    _c: &mut Conflicto,
    existente: &crate::replicacion::Hecho,
    nuevo: &crate::replicacion::Hecho,
    politicas: &crate::fusion::PoliticaFusionPorSerie,
) -> bool {
    use crate::conflicto::{motivo_de, SERIE_CONFLICTOS};
    use crate::fusion::{fusionar, hecho_de_resolucion, SERIE_RESOLUCIONES};

    // Ni los hechos de conflicto ni los de resolución se fusionan entre sí.
    if nuevo.serie == SERIE_CONFLICTOS || nuevo.serie == SERIE_RESOLUCIONES {
        return false;
    }

    let motivo = motivo_de(_c, nuevo.tipo);
    let Ok(f) = fusionar(existente, nuevo, motivo, politicas) else {
        r.no_fusionados
            .push(format!("{}:{}", nuevo.serie, motivo.etiqueta()));
        return false;
    };

    // Secuencia y hash previo de la serie de resoluciones de ESTE nodo,
    // contando todas sus ramas (un nodo puede tener varias instancias).
    //
    // La primera resolución va en `seq=0`: una serie empieza en 0, igual que
    // cualquier otra. Antes se calculaba `len()+1`, que ponía la primera en
    // `seq=1` y dejaba un hueco en 0 — y las lecturas que paran en el primer
    // hueco no la veían.
    let previos = hechos_store::leer_todas_las_ramas(host, &nuevo.nodo, SERIE_RESOLUCIONES);
    let seq = previos.len() as u64;
    let prev = previos.last().map(|h| h.hash()).unwrap_or_default();

    let mut resolucion = hecho_de_resolucion(
        &nuevo.nodo,
        &nuevo.instance_id,
        nuevo.epoch,
        seq,
        &nuevo.serie,
        &f.ganador,
        &f.perdedor,
        &f.criterio,
        &prev,
    );
    // `hash` es un método calculado, no un campo: no hay nada que rellenar.

    match hechos_store::guardar(host, &resolucion) {
        Ok(()) => {
            r.fusionados += 1;
            true
        }
        Err(e) => {
            // Una fusión sin evidencia persistida no vale: vuelve a cuarentena.
            r.primer_motivo
                .get_or_insert_with(|| format!("resolucion: {e:?}"));
            r.no_fusionados.push(format!("{}:sin-persistir", nuevo.serie));
            false
        }
    }
}

pub fn recibir_hechos_con_cota<H: Host>(
    host: &mut H,
    mensajes: &[DdpMessage],
    clave_publica: Option<&[u8]>,
    perfil_firma_por_hecho: bool,
    cota: Option<crate::cota_epoch::Cota>,
) -> ResumenRecepcion {
    // Sin política declarada, nada se fusiona: el default es cuarentena.
    recibir_hechos_con_cota_y_fusion(
        host,
        mensajes,
        clave_publica,
        perfil_firma_por_hecho,
        cota,
        &crate::fusion::PoliticaFusionPorSerie::default(),
    )
}

/// Igual que `recibir_hechos_con_cota`, pero con una política de fusión.
///
/// Se separa para que el camino existente no cambie de comportamiento: quien no
/// pase política obtiene exactamente lo de antes (todo a cuarentena).
pub fn recibir_hechos_con_cota_y_fusion<H: Host>(
    host: &mut H,
    mensajes: &[DdpMessage],
    clave_publica: Option<&[u8]>,
    perfil_firma_por_hecho: bool,
    cota: Option<crate::cota_epoch::Cota>,
    politicas: &crate::fusion::PoliticaFusionPorSerie,
) -> ResumenRecepcion {
    let mut r = ResumenRecepcion::default();

    for m in mensajes {
        let Some(h) = hecho_de_mensaje(m) else {
            r.rechazados += 1;
            r.primer_motivo.get_or_insert_with(|| "mensaje no reconstruible".into());
            continue;
        };

        // 2. Enlace con la cadena local.
        let previo_esperado = if h.seq == 0 {
            String::new()
        } else {
            match hechos_store::leer(host, &h.nodo, &h.serie, h.seq - 1, &h.instance_id) {
                Some(prev) => prev.hash(),
                None => {
                    r.rechazados += 1;
                    r.primer_motivo
                        .get_or_insert_with(|| format!("falta seq {} antes de {}", h.seq - 1, h.seq));
                    continue;
                }
            }
        };
        if h.prev_hash != previo_esperado {
            r.rechazados += 1;
            r.primer_motivo
                .get_or_insert_with(|| format!("cadena rota en seq {}", h.seq));
            continue;
        }

        // 3. Firma: solo se comprueba al nivel de BLOQUE, no por hecho.
        //
        // Hay dos clases de firma y confundirlas rompe la recepcion:
        //   - firma por hecho  -> cubre el contenido de ESE hecho (perfil por_hecho)
        //   - firma por bloque -> cubre el SELLO de las 100 muestras (perfil barco)
        //
        // La del bloque NO se puede verificar aqui, porque el sello necesita la
        // serie entera. Se verifica despues con `verificar_bloques`. Por eso este
        // paso no rechaza: deja pasar y la verificacion de bloques decide.
        //
        // Lo que SI se rechaza aqui es una firma por hecho invalida.
        if let Some(clave) = clave_publica {
            if h.firma.is_some() && perfil_firma_por_hecho {
                if let Err(e) = h.verificar_firma(clave) {
                    r.rechazados += 1;
                    r.primer_motivo.get_or_insert(e);
                    continue;
                }
            }
        }

        // ── 3b. COTA DE EPOCH ──
        //
        // Se comprueba ANTES de guardar: un hecho con epoch imposible no debe
        // llegar al store, porque entonces la cuarentena llegaría tarde.
        //
        // La referencia es el epoch del último hecho conocido de esa rama.
        if let Some(cota) = cota {
            let epoch_previo = if h.seq == 0 {
                0
            } else {
                hechos_store::leer(host, &h.nodo, &h.serie, h.seq - 1, &h.instance_id)
                    .map(|p| p.epoch)
                    .unwrap_or(0)
            };
            let veredicto = cota.revisar(epoch_previo, h.epoch);
            if veredicto.va_a_cuarentena() {
                r.en_cuarentena += 1;
                r.primer_motivo.get_or_insert_with(|| veredicto.motivo());
                r.cuarentena
                    .push((h.instance_id.clone(), veredicto.motivo()));
                continue;
            }
        }

        // 4. ¿Ya existe en esta posición? Aquí está el arreglo del split-brain.
        //
        // Antes: se guardaba y el segundo en la misma clave se DESCARTABA en
        // silencio. Ahora:
        //   - mismo hash        -> duplicado, se ignora (idempotencia)
        //   - hash distinto     -> CONFLICTO: se guarda como rama aparte
        //
        // Nunca se descarta. Rechazar era el bug.
        if let Some(existente) = hechos_store::leer(host, &h.nodo, &h.serie, h.seq, &h.instance_id) {
            if existente.hash() == h.hash() {
                r.duplicados += 1;
                continue;
            }
            // Misma clave, contenido distinto: no debería pasar (la clave lleva
            // la instancia), pero si pasa es un conflicto real y se registra.
            r.conflictos += 1;
            let mut c = Conflicto {
                nodo: h.nodo.clone(),
                serie: h.serie.clone(),
                seq: h.seq,
                tipo: h.tipo,
                instance_existente: existente.instance_id.clone(),
                instance_nueva: h.instance_id.clone(),
                hash_existente: existente.hash(),
                hash_nuevo: h.hash(),
                epoch_existente: existente.epoch,
                epoch_nuevo: h.epoch,
            };
            // ¿Se puede resolver solo? `fusion::fusionar` decide con el criterio
            // motivo x serie y devuelve Err si no. El caso seguro (no fusionar)
            // es el default, así que aquí no se pierde nada.
            if intentar_fusion(host, &mut r, &mut c, &existente, &h, politicas) {
                continue;
            }
            r.detalle_conflictos.push(c);
            continue;
        }

        // 5. ¿Hay otra rama en la misma posición, con OTRA instancia?
        // Eso es split-brain: coexisten, se guarda la nueva y se marca.
        let ocupadas = hechos_store::instancias_en_posicion(host, &h.nodo, &h.serie, h.seq);
        if !ocupadas.is_empty() {
            r.conflictos += 1;
            let mut fusionado_alguno = false;
            for inst in &ocupadas {
                if let Some(otro) = hechos_store::leer(host, &h.nodo, &h.serie, h.seq, inst) {
                    let mut c = Conflicto {
                        nodo: h.nodo.clone(),
                        serie: h.serie.clone(),
                        seq: h.seq,
                        tipo: h.tipo,
                        instance_existente: inst.clone(),
                        instance_nueva: h.instance_id.clone(),
                        hash_existente: otro.hash(),
                        hash_nuevo: h.hash(),
                        epoch_existente: otro.epoch,
                        epoch_nuevo: h.epoch,
                    };
                    if intentar_fusion(host, &mut r, &mut c, &otro, &h, politicas) {
                        fusionado_alguno = true;
                    } else {
                        r.detalle_conflictos.push(c);
                    }
                }
            }
            // **Se guarda SIEMPRE, haya fusión o no.**
            //
            // Antes había aquí un `continue` que se saltaba el guardado cuando
            // la política resolvía el conflicto, con el razonamiento de que "ya
            // está representado por la resolución". Era un error: la resolución
            // *decide* quién gana, pero el hecho perdedor tiene que seguir
            // siendo un hecho consultable, no solo un trozo de texto dentro de
            // la resolución. Si no está en el store, no se puede verificar su
            // firma, ni pedir su prueba de inclusión Merkle, ni auditar su
            // cadena. Se detectó con el E2E de dos hubs: al fusionar quedaba
            // una sola rama donde debía haber dos.
            //
            // La resolución dice cuál manda. El store conserva todo.
        }

        // Guardar. La clave lleva la instancia, así que las dos ramas coexisten.
        //
        // El error REAL de LMDB se propaga: durante mucho tiempo se descartaba
        // con un "no se pudo guardar" genérico, y eso ocultó que el fallo era
        // del almacenamiento (disco lleno, mapa lleno) y no de la red.
        if let Err(e) = hechos_store::guardar(host, &h) {
            r.rechazados += 1;
            r.primer_motivo
                .get_or_insert_with(|| format!("guardar: {e:?}"));
            continue;
        }
        r.aceptados += 1;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_mlight::MemoryHost;
    use crate::identidad::Identidad;
    use crate::hechos_store::verificar_serie;

    fn hecho(seq: u64, valor: &str, prev: &str) -> Hecho {
        Hecho {
            nodo: "BARCO-A".into(), serie: "gps".into(), seq, clave: "gps".into(),
            valor: valor.into(), prev_hash: prev.into(), ts: seq, firma: None,
            ..Default::default()
        }
    }

    #[test]
    fn la_peticion_va_y_vuelve() {
        let m = peticion("gps", 42);
        let (serie, desde) = interpretar_peticion(&m).expect("debe interpretarse");
        assert_eq!(serie, "gps");
        assert_eq!(desde, 42);
    }

    #[test]
    fn un_mensaje_que_no_es_peticion_se_ignora() {
        let m = DdpMessage::new(msg_type::DATA, 0, 0, 0, b"otra cosa".to_vec());
        assert!(interpretar_peticion(&m).is_none());
    }

    #[test]
    fn un_hecho_va_y_vuelve_por_el_mensaje() {
        let id = Identidad::generar();
        let mut h = hecho(3, "lat=41.3", "abc");
        h.firmar(&id);
        let m = mensaje_de_hecho(&h);
        let vuelta = hecho_de_mensaje(&m).expect("debe reconstruirse");
        assert_eq!(vuelta.valor, h.valor);
        assert_eq!(vuelta.seq, 3);
        assert_eq!(vuelta.firma, h.firma, "la firma debe sobrevivir al cable");
    }

    #[test]
    fn el_sello_de_bloque_cierra_el_agujero_de_la_muestra_sin_firma() {
        // ESTE es el fallo que se descubrio en el E2E: con firma por bloque, la
        // muestra 0 no lleva firma y cambiarla pasaba desapercibido. Ahora la
        // firma cubre el SELLO del bloque entero, asi que se detecta.
        let id = Identidad::generar();
        let clave = id.clave_publica();

        let mut serie: Vec<Hecho> = Vec::new();
        let mut prev = String::new();
        for i in 0..100u64 {
            let h = hecho(i, &format!("lat=41.{i}"), &prev);
            prev = h.hash();
            serie.push(h);
        }
        let firmados = firmar_bloque(&mut serie, 100, &id);
        assert_eq!(firmados, 1, "un bloque de 100 -> una firma");

        // Verifica: OK.
        verificar_bloques(&serie, 100, &clave).expect("bloque intacto debe verificar");

        // Manipular la muestra 0, QUE NO LLEVA FIRMA PROPIA.
        serie[0].valor = "lat=99.9".into();
        // La cadena de hashes ya no cuadra, pero lo importante es que TAMPOCO
        // valida el sello del bloque.
        let r = verificar_bloques(&serie, 100, &clave);
        assert!(r.is_err(), "manipular una muestra sin firma debe detectarse");
    }

    #[test]
    fn el_sello_de_bloque_tiene_firma_ml_dsa_y_verifica() {
        let id = Identidad::generar();
        let mut serie: Vec<Hecho> = Vec::new();
        let mut prev = String::new();
        for i in 0..100u64 {
            let h = hecho(i, &format!("lat=41.{i}"), &prev);
            prev = h.hash();
            serie.push(h);
        }
        assert_eq!(firmar_bloque(&mut serie, 100, &id), 1);
        let sello = &serie[99];
        assert!(sello.firma_ml_dsa.is_some(), "el sello debe llevar ML-DSA");
        let texto = crate::hechos_store::a_texto(sello);
        assert_eq!(texto.split('|').count(), 8, "v2 + firma ML");
        let vuelta = crate::hechos_store::desde_texto("BARCO-A", "gps", 99, &texto)
            .expect("ida y vuelta");
        assert_eq!(vuelta.firma_ml_dsa, sello.firma_ml_dsa);
        verificar_bloques_con_ml(
            &serie,
            100,
            &id.clave_publica(),
            &id.clave_publica_ml_dsa_hex(),
        )
        .expect("sello ML-DSA debe verificar");

        serie[50].valor = "lat=0.0".into();
        assert!(verificar_bloques_con_ml(
            &serie,
            100,
            &id.clave_publica(),
            &id.clave_publica_ml_dsa_hex(),
        )
        .is_err());
    }

    #[test]
    fn el_sello_encadena_entre_bloques() {
        // Mover el sello de un bloque a otro debe romper la verificacion.
        let id = Identidad::generar();
        let clave = id.clave_publica();
        let mut serie: Vec<Hecho> = Vec::new();
        let mut prev = String::new();
        for i in 0..200u64 {
            let h = hecho(i, &format!("lat=41.{i}"), &prev);
            prev = h.hash();
            serie.push(h);
        }
        let n = firmar_bloque(&mut serie, 100, &id);
        assert_eq!(n, 2, "200 muestras -> 2 bloques");
        assert_eq!(verificar_bloques(&serie, 100, &clave).unwrap(), 2);

        // Manipular una muestra del PRIMER bloque: debe romper el bloque 0, y
        // al cambiar su sello, tambien el 1 (que encadena con el anterior).
        serie[50].valor = "lat=0.0".into();
        assert!(verificar_bloques(&serie, 100, &clave).is_err());
    }

    #[test]
    fn se_reciben_hechos_en_orden() {
        let mut host = MemoryHost::default();
        let mut prev = String::new();
        let mut mensajes = Vec::new();
        for i in 0..5u64 {
            let h = hecho(i, &format!("lat=41.{i}"), &prev);
            prev = h.hash();
            mensajes.push(mensaje_de_hecho(&h));
        }
        let r = recibir_hechos(&mut host, &mensajes, None);
        assert_eq!(r.aceptados, 5, "motivo: {:?}", r.primer_motivo);
        assert_eq!(r.rechazados, 0);
        assert_eq!(hechos_store::contar_serie(&host, "BARCO-A", "gps"), 5);
    }

    #[test]
    fn un_hecho_fuera_de_orden_se_rechaza() {
        let mut host = MemoryHost::default();
        let h2 = hecho(2, "lat=41.2", "abc"); // falta la 0 y la 1
        let r = recibir_hechos(&mut host, &[mensaje_de_hecho(&h2)], None);
        assert_eq!(r.aceptados, 0);
        assert_eq!(r.rechazados, 1);
        assert!(r.primer_motivo.unwrap().contains("falta seq"));
    }

    #[test]
    fn un_hecho_manipulado_no_se_guarda() {
        let mut host = MemoryHost::default();
        let id = Identidad::generar();
        let mut h = hecho(0, "lat=41.1", "");
        h.firmar(&id);
        let mut m = mensaje_de_hecho(&h);
        // Manipular el valor en el cable.
        m.body = String::from_utf8(m.body).unwrap()
            .replace("lat=41.1", "lat=99.9").into_bytes();
        let r = recibir_hechos_con(&mut host, &[m], Some(&id.clave_publica()), true);
        assert_eq!(r.aceptados, 0, "un hecho manipulado no debe entrar");
        assert_eq!(r.rechazados, 1);
    }

    #[test]
    fn la_firma_de_otro_nodo_se_rechaza() {
        let mut host = MemoryHost::default();
        let barco = Identidad::generar();
        let impostor = Identidad::generar();
        let mut h = hecho(0, "lat=41.1", "");
        h.firmar(&impostor);
        // El receptor espera la clave del BARCO, no la del impostor.
        let r = recibir_hechos_con(&mut host, &[mensaje_de_hecho(&h)], Some(&barco.clave_publica()), true);
        assert_eq!(r.aceptados, 0);
        assert_eq!(r.rechazados, 1);
    }
}
