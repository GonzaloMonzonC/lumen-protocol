//! Anuncio de descubrimiento **v2** (ADR-004): binario, firmado y con capacidades.
//!
//! Por qué binario y no texto: la firma cubre **exactamente los bytes que
//! viajan**, sin canonicalización. Firmar una cadena de texto obliga a ponerse
//! de acuerdo en orden, separadores, mayúsculas y codificación; cualquier
//! discrepancia entre emisor y receptor invalida firmas buenas o, peor, acepta
//! malas. Aquí no hay nada que interpretar: se firma el prefijo del payload.
//!
//! Distribución (big-endian, longitud fija por id):
//!
//! ```text
//! off  tam  campo
//!   0    1  version = 2
//!   1    1  flags            (reservado, 0)
//!   2    2  puerto           (0 = no acepta conexiones entrantes)
//!   4    4  cap              (máscara de capacidades)
//!   8    8  seq              (monótona por emisor; anti-replay)
//!  16    8  ts               (epoch en segundos)
//!  24   32  clave pública ed25519
//!  56    1  len_id
//!  57    L  id               (UTF-8, 1..=24 bytes)
//! 57+L   4  ipv4             (la que el emisor cree tener)
//! 61+L  64  firma ed25519 sobre los bytes [0, 61+L)
//! ```

use std::net::Ipv4Addr;

use crate::identidad::{self, Identidad, CLAVE_PUBLICA_LEN, FIRMA_LEN};

/// Versión de este formato. Un nodo v1 (texto) se detecta por su primer byte.
pub const VERSION: u8 = 2;

/// Primer byte de un anuncio v1 de texto (`'L'` de `LUMEN1|…`).
pub const PRIMER_BYTE_V1: u8 = b'L';

/// Byte donde empieza el id.
const OFF_ID: usize = 57;

/// Bytes que van **después** del id: ipv4(4) + firma(64).
const COLA: usize = 4 + FIRMA_LEN;

/// Longitud máxima del id: cabe en un byte y no infla el datagrama.
pub const MAX_ID: usize = 24;

/// ── Capacidades (máscara fija del protocolo) ────────────────────────────────
pub mod cap {
    /// Ejecuta M.
    pub const MVM: u32 = 1 << 0;
    /// Sirve inferencia (endpoint compatible OpenAI).
    pub const LLM_SERVE: u32 = 1 << 1;
    /// Expone herramientas MCP.
    pub const MCP_SERVER: u32 = 1 << 2;
    /// Consume herramientas MCP.
    pub const MCP_CLIENT: u32 = 1 << 3;
    /// Tiene corpus indexado.
    pub const RAG: u32 = 1 << 4;
    /// Persiste réplicas.
    pub const STORE: u32 = 1 << 5;
    /// Sirve `pull` de replicación.
    pub const PULL: u32 = 1 << 6;
    /// Ejecuta trabajos periódicos.
    pub const CRON: u32 = 1 << 7;
    /// Participa en la sincronización de hechos.
    pub const DDP: u32 = 1 << 8;

    /// Bits definidos en v2. Uno fuera de esta máscara es un anuncio de otra
    /// versión mal etiquetada: se rechaza en vez de adivinar.
    pub const DEFINIDAS: u32 = 0b1_1111_1111;

    /// Capacidades que exigen ser alcanzable: prometerlas con `puerto=0` es una
    /// promesa que no se puede cumplir (ADR-004 §5).
    pub const EXIGEN_ENTRANTES: u32 = LLM_SERVE | MCP_SERVER | STORE | PULL;

    /// Nombre legible de un bit (0..=8). `None` si está fuera de rango.
    pub fn nombre(bit: u32) -> Option<&'static str> {
        Some(match bit {
            0 => "mvm",
            1 => "llm.serve",
            2 => "mcp.server",
            3 => "mcp.client",
            4 => "rag",
            5 => "store",
            6 => "pull",
            7 => "cron",
            8 => "ddp",
            _ => return None,
        })
    }

    /// Lista legible de una máscara: `"mvm,llm.serve"`.
    pub fn lista(mask: u32) -> String {
        let mut v: Vec<&str> = Vec::new();
        for bit in 0..32u32 {
            if mask & (1 << bit) != 0 {
                v.push(nombre(bit).unwrap_or("desconocida"));
            }
        }
        v.join(",")
    }

    /// Inversa de [`lista`]: `"mvm, llm.serve"` → máscara. Acepta espacios.
    pub fn desde_nombres(texto: &str) -> Result<u32, String> {
        let mut mask = 0u32;
        for parte in texto.split(',') {
            let p = parte.trim();
            if p.is_empty() {
                continue;
            }
            let bit = (0..32u32)
                .find(|b| nombre(*b) == Some(p))
                .ok_or_else(|| format!("capacidad desconocida: {p}"))?;
            mask |= 1 << bit;
        }
        Ok(mask)
    }

    /// ¿La máscara sólo usa bits definidos en esta versión?
    pub fn valida(mask: u32) -> bool {
        mask & !DEFINIDAS == 0
    }
}

/// Rol del nodo: **preset local**, no viaja en el anuncio (ADR-004 §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rol {
    Hub,
    Store,
    Edge,
}

impl Rol {
    pub fn desde_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "hub" => Some(Rol::Hub),
            "store" => Some(Rol::Store),
            "edge" => Some(Rol::Edge),
            _ => None,
        }
    }

    pub fn nombre(&self) -> &'static str {
        match self {
            Rol::Hub => "hub",
            Rol::Store => "store",
            Rol::Edge => "edge",
        }
    }

    /// Capacidades que implica el rol al arrancar.
    pub fn cap_preset(&self) -> u32 {
        match self {
            Rol::Hub => {
                cap::MVM | cap::STORE | cap::PULL | cap::MCP_SERVER | cap::MCP_CLIENT
            }
            Rol::Store => cap::MVM | cap::STORE | cap::PULL | cap::MCP_CLIENT,
            // `edge` NO es una capacidad: es la ausencia de alcanzabilidad.
            Rol::Edge => cap::MVM | cap::MCP_CLIENT,
        }
    }

    /// ¿Puede recibir conexiones entrantes?
    pub fn acepta_entrantes(&self) -> bool {
        !matches!(self, Rol::Edge)
    }
}

/// Perfil de red efectivo, para validar coherencia **al arrancar**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerfilRed {
    pub rol: Rol,
    /// Puerto de servicio anunciado. `0` = no alcanzable.
    pub puerto: u16,
    /// Capacidades finales (preset del rol + lo que encienda la configuración).
    pub cap: u32,
}

impl PerfilRed {
    /// Comprueba que el perfil no promete lo que no puede cumplir.
    ///
    /// ADR-002 exige negarse a arrancar con un perfil incoherente; aquí están
    /// las dos reglas del ADR-004 §5.
    pub fn validar(&self) -> Result<(), String> {
        if !cap::valida(self.cap) {
            return Err(format!(
                "capacidades con bits no definidos: 0x{:08x} (sólo 0x{:08x})",
                self.cap,
                cap::DEFINIDAS
            ));
        }
        let entrantes = self.puerto > 0;
        if self.rol.acepta_entrantes() && !entrantes {
            return Err(format!(
                "rol={} exige puerto > 0 (un nodo alcanzable sin puerto no es alcanzable)",
                self.rol.nombre()
            ));
        }
        if !self.rol.acepta_entrantes() && entrantes {
            return Err(format!(
                "rol=edge no puede anunciar puerto {} (edge sólo conecta hacia afuera)",
                self.puerto
            ));
        }
        if !entrantes {
            let sobran = self.cap & cap::EXIGEN_ENTRANTES;
            if sobran != 0 {
                return Err(format!(
                    "puerto=0 pero se anuncian capacidades que exigen entrantes: {}",
                    cap::lista(sobran)
                ));
            }
        }
        Ok(())
    }
}

/// Anuncio v2 ya firmado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anuncio {
    pub puerto: u16,
    pub cap: u32,
    pub seq: u64,
    pub ts: u64,
    pub clave: [u8; CLAVE_PUBLICA_LEN],
    pub id: String,
    pub ip: Ipv4Addr,
    pub firma: [u8; FIRMA_LEN],
}

impl Anuncio {
    /// Construye y **firma** un anuncio.
    pub fn firmado(
        id: &str,
        yo: &Identidad,
        puerto: u16,
        cap: u32,
        seq: u64,
        ts: u64,
        ip: Ipv4Addr,
    ) -> Result<Self, String> {
        if id.is_empty() || id.len() > MAX_ID {
            return Err(format!("id debe medir 1..={MAX_ID} bytes, mide {}", id.len()));
        }
        if !cap::valida(cap) {
            return Err(format!("capacidades con bits no definidos: 0x{cap:08x}"));
        }
        let mut a = Anuncio {
            puerto,
            cap,
            seq,
            ts,
            clave: yo.clave_publica(),
            id: id.to_string(),
            ip,
            firma: [0u8; FIRMA_LEN],
        };
        let bytes = a.a_bytes();
        let firmables = bytes.len() - FIRMA_LEN;
        a.firma = yo.firmar(&bytes[..firmables]);
        Ok(a)
    }

    /// Bytes exactos que van por el cable.
    pub fn a_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(tam(self.id.len()));
        b.push(VERSION);
        b.push(0); // flags
        b.extend_from_slice(&self.puerto.to_be_bytes());
        b.extend_from_slice(&self.cap.to_be_bytes());
        b.extend_from_slice(&self.seq.to_be_bytes());
        b.extend_from_slice(&self.ts.to_be_bytes());
        b.extend_from_slice(&self.clave);
        b.push(self.id.len() as u8);
        b.extend_from_slice(self.id.as_bytes());
        b.extend_from_slice(&self.ip.octets());
        b.extend_from_slice(&self.firma);
        b
    }

    /// Parsea. `None` si no es un anuncio v2 **bien formado** (la firma se
    /// comprueba aparte con [`Anuncio::verificar`], para poder distinguir
    /// «basura» de «suplantación»).
    pub fn desde_bytes(d: &[u8]) -> Option<Self> {
        if d.len() < OFF_ID + 1 + COLA || d[0] != VERSION {
            return None;
        }
        let len_id = d[OFF_ID - 1] as usize;
        if len_id == 0 || len_id > MAX_ID || d.len() != tam(len_id) {
            return None;
        }
        let id = std::str::from_utf8(&d[OFF_ID..OFF_ID + len_id]).ok()?;
        let mut p = OFF_ID + len_id;
        let ip = Ipv4Addr::new(d[p], d[p + 1], d[p + 2], d[p + 3]);
        p += 4;
        let mut firma = [0u8; FIRMA_LEN];
        firma.copy_from_slice(&d[p..p + FIRMA_LEN]);
        let mut clave = [0u8; CLAVE_PUBLICA_LEN];
        clave.copy_from_slice(&d[24..24 + CLAVE_PUBLICA_LEN]);
        let cap = u32::from_be_bytes([d[4], d[5], d[6], d[7]]);
        if !cap::valida(cap) {
            return None;
        }
        Some(Anuncio {
            puerto: u16::from_be_bytes([d[2], d[3]]),
            cap,
            seq: u64::from_be_bytes(d[8..16].try_into().ok()?),
            ts: u64::from_be_bytes(d[16..24].try_into().ok()?),
            clave,
            id: id.to_string(),
            ip,
            firma,
        })
    }

    /// Verifica la firma contra la clave que el propio anuncio trae.
    ///
    /// ⚠️ Eso sólo prueba que el emisor tiene esa clave privada; que la clave
    /// sea **de esta flota** es cosa de `^FLOTA` (ADR-003), no de esta función.
    pub fn verificar(&self) -> Result<(), identidad::ErrorIdentidad> {
        let b = self.a_bytes();
        let firmables = b.len() - FIRMA_LEN;
        identidad::verificar(&self.clave, &b[..firmables], &self.firma)
    }

    /// Clave pública del emisor en hex (64 caracteres).
    ///
    /// Es lo que se busca en `^FLOTA` para decidir si sus capacidades valen
    /// (ADR-003 + ADR-004): la firma prueba la clave, `^FLOTA` prueba la flota.
    pub fn clave_hex(&self) -> String {
        let mut s = String::with_capacity(64);
        for b in &self.clave {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }

    /// ¿El payload es de un nodo v1 (texto) y por tanto entra como no verificado?
    pub fn es_legacy_v1(d: &[u8]) -> bool {
        d.first() == Some(&PRIMER_BYTE_V1)
    }

    /// Tamaño que debe tener el payload para un id de `len_id` bytes.
    pub fn tam_esperado(len_id: usize) -> usize {
        tam(len_id)
    }
}

fn tam(len_id: usize) -> usize {
    OFF_ID + len_id + COLA
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identidad_de(byte: u8) -> Identidad {
        Identidad::desde_semilla(&[byte; 32])
    }

    fn anuncio(yo: &Identidad, cap: u32, puerto: u16) -> Anuncio {
        Anuncio::firmado(
            "nodo-a",
            yo,
            puerto,
            cap,
            7,
            1_796_654_361,
            Ipv4Addr::new(192, 168, 1, 20),
        )
        .expect("debe firmar")
    }

    #[test]
    fn ida_y_vuelta_con_firma_valida() {
        let yo = identidad_de(1);
        let a = anuncio(&yo, cap::MVM | cap::LLM_SERVE, 8142);
        let bytes = a.a_bytes();
        let b = Anuncio::desde_bytes(&bytes).expect("debe parsear");
        assert_eq!(a, b);
        assert!(b.verificar().is_ok());
    }

    #[test]
    fn el_tamano_es_el_esperado() {
        let yo = identidad_de(1);
        let a = anuncio(&yo, cap::MVM, 8142);
        // id "nodo-a" = 6 bytes → 57 + 6 + 68 = 131
        assert_eq!(a.a_bytes().len(), 131);
        assert_eq!(Anuncio::tam_esperado(6), 131);
        // Un id de 8 y otro de 24 caben de sobra en un datagrama.
        assert!(Anuncio::tam_esperado(MAX_ID) < 200);
    }

    #[test]
    fn la_firma_de_otro_nodo_no_vale() {
        let yo = identidad_de(1);
        let mut a = anuncio(&yo, cap::MVM, 8142);
        // Sustituye la clave por la de otro sin re-firmar: suplantación.
        a.clave = identidad_de(2).clave_publica();
        assert!(a.verificar().is_err(), "una clave ajena no puede validar la firma");
    }

    #[test]
    fn cambiar_una_capacidad_invalida_la_firma() {
        let yo = identidad_de(1);
        let mut a = anuncio(&yo, cap::MVM, 8142);
        // El ataque obvio: me añado llm.serve sin la clave.
        a.cap |= cap::LLM_SERVE;
        assert!(
            a.verificar().is_err(),
            "añadir una capacidad debe romper la firma"
        );
    }

    #[test]
    fn cambiar_la_ip_o_el_puerto_invalida_la_firma() {
        let yo = identidad_de(1);
        let mut a = anuncio(&yo, cap::MVM, 8142);
        a.puerto = 9999;
        assert!(a.verificar().is_err());
        let mut b = anuncio(&yo, cap::MVM, 8142);
        b.ip = Ipv4Addr::new(10, 0, 0, 1);
        assert!(b.verificar().is_err());
    }

    #[test]
    fn longitud_incorrecta_se_rechaza() {
        let yo = identidad_de(1);
        let a = anuncio(&yo, cap::MVM, 8142);
        let mut bytes = a.a_bytes();
        bytes.push(0);
        assert!(Anuncio::desde_bytes(&bytes).is_none());
        let corto = &bytes[..40];
        assert!(Anuncio::desde_bytes(corto).is_none());
    }

    #[test]
    fn otra_version_se_rechaza() {
        let yo = identidad_de(1);
        let mut bytes = anuncio(&yo, cap::MVM, 8142).a_bytes();
        bytes[0] = 3;
        assert!(Anuncio::desde_bytes(&bytes).is_none());
    }

    #[test]
    fn id_vacio_o_demasiado_largo_se_rechaza() {
        let yo = identidad_de(1);
        assert!(Anuncio::firmado("", &yo, 8142, cap::MVM, 1, 1, Ipv4Addr::LOCALHOST).is_err());
        let largo = "x".repeat(MAX_ID + 1);
        assert!(Anuncio::firmado(&largo, &yo, 8142, cap::MVM, 1, 1, Ipv4Addr::LOCALHOST).is_err());
    }

    #[test]
    fn bits_de_capacidad_no_definidos_se_rechazan() {
        let yo = identidad_de(1);
        assert!(Anuncio::firmado("n", &yo, 8142, 1 << 20, 1, 1, Ipv4Addr::LOCALHOST).is_err());
        let mut bytes = anuncio(&yo, cap::MVM, 8142).a_bytes();
        // cap va big-endian en los bytes 4..8: el byte 6 lleva los bits 15..8.
        bytes[6] |= 0b1000_0000; // bit 15, no definido en v2
        assert!(Anuncio::desde_bytes(&bytes).is_none());
    }

    #[test]
    fn un_anuncio_v1_se_reconoce_como_legacy() {
        assert!(Anuncio::es_legacy_v1(b"LUMEN1|id=asus|port=8142"));
        let yo = identidad_de(1);
        assert!(!Anuncio::es_legacy_v1(&anuncio(&yo, cap::MVM, 8142).a_bytes()));
    }

    #[test]
    fn presets_de_rol() {
        assert_eq!(Rol::desde_str("hub"), Some(Rol::Hub));
        assert_eq!(Rol::desde_str("EDGE"), Some(Rol::Edge));
        assert_eq!(Rol::desde_str("pirata"), None);

        // hub y store persisten y sirven pull; edge no.
        for r in [Rol::Hub, Rol::Store] {
            assert!(r.cap_preset() & cap::STORE != 0, "{:?}", r);
            assert!(r.cap_preset() & cap::PULL != 0, "{:?}", r);
            assert!(r.acepta_entrantes());
        }
        assert_eq!(Rol::Edge.cap_preset() & cap::STORE, 0);
        assert!(!Rol::Edge.acepta_entrantes());
        // Todos ejecutan M y consumen MCP.
        for r in [Rol::Hub, Rol::Store, Rol::Edge] {
            assert!(r.cap_preset() & cap::MVM != 0);
            assert!(r.cap_preset() & cap::MCP_CLIENT != 0);
        }
    }

    #[test]
    fn perfil_coherente_pasa() {
        let p = PerfilRed {
            rol: Rol::Hub,
            puerto: 8140,
            cap: Rol::Hub.cap_preset() | cap::LLM_SERVE | cap::RAG,
        };
        assert!(p.validar().is_ok());
    }

    #[test]
    fn edge_con_puerto_no_arranca() {
        let p = PerfilRed {
            rol: Rol::Edge,
            puerto: 8140,
            cap: Rol::Edge.cap_preset(),
        };
        let e = p.validar().unwrap_err();
        assert!(e.contains("edge"), "{e}");
    }

    #[test]
    fn hub_sin_puerto_no_arranca() {
        let p = PerfilRed {
            rol: Rol::Hub,
            puerto: 0,
            cap: Rol::Hub.cap_preset(),
        };
        assert!(p.validar().is_err());
    }

    #[test]
    fn servir_llm_sin_ser_alcanzable_no_arranca() {
        let p = PerfilRed {
            rol: Rol::Edge,
            puerto: 0,
            cap: Rol::Edge.cap_preset() | cap::LLM_SERVE,
        };
        let e = p.validar().unwrap_err();
        assert!(e.contains("llm.serve"), "{e}");
    }

    #[test]
    fn nombres_de_capacidad_ida_y_vuelta() {
        let m = cap::MVM | cap::LLM_SERVE | cap::RAG;
        let texto = cap::lista(m);
        assert_eq!(texto, "mvm,llm.serve,rag");
        assert_eq!(cap::desde_nombres(&texto).unwrap(), m);
        assert_eq!(cap::desde_nombres(" mvm , cron ").unwrap(), cap::MVM | cap::CRON);
        assert!(cap::desde_nombres("mvm,telepatia").is_err());
    }
}
