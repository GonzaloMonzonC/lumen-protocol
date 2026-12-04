//! Fusión de ramas — resolver `ValoresIncompatibles`, no elegir al azar.
//!
//! ## El problema que resuelve
//!
//! `conflicto.rs` **detecta** y **firma** el conflicto, pero no lo resuelve. Hoy
//! dos hubs partidos convergen si no hay disputa; si la hay, queda registrada y
//! espera un humano. El propio diseño lo decía: *"un enjambre que necesita un
//! humano cada vez que se parte no vuela autónomo"*.
//!
//! ## Lo que NO se fusiona, nunca
//!
//! - **`RecursoDisputado`** — dos ramas reservaron el mismo recurso exclusivo.
//!   Smith: *"converge perfectamente a un estado con doble asignación"*. Converger
//!   no es corregir.
//! - **`DecisionDeSeguridad`** — un viraje evasivo ya ejecutado no se reescribe.
//! - **`EpochSospechoso`** — el epoch saltó más de lo permitido; fusionar con ese
//!   dato sería premiar al que saltó.
//!
//! ## Lo que sí, y solo si alguien lo declaró
//!
//! Solo `ValoresIncompatibles`, y **solo en las series que el perfil declare
//! fusionables**. La distinción por serie no es un lujo:
//!
//! | serie        | contenido                | ¿fusionable? |
//! |--------------|--------------------------|--------------|
//! | `gps`        | última posición conocida | sí — es estado |
//! | `sensores`   | última lectura           | sí — es estado |
//! | `decisiones` | qué decidió un agente    | **no** — reescribiría la historia |
//! | `reservas`   | recurso exclusivo        | **no** — doble asignación |
//!
//! Por eso el valor por defecto del perfil es **no fusionar**: si mañana alguien
//! añade una serie nueva, nace en cuarentena hasta que se decida lo contrario.
//!
//! ## Fusionar no borra nada
//!
//! El hecho perdedor **se queda**. Se escribe además un hecho de resolución en la
//! serie `resoluciones` que dice qué dos hechos chocaron, cuál ganó y por qué. La
//! fusión es un hecho más, firmado, con el mismo trato que todos los demás.

use crate::conflicto::MotivoConflicto;
use crate::replicacion::{Hecho, TipoHecho};

/// Serie donde viven los hechos de resolución.
pub const SERIE_RESOLUCIONES: &str = "resoluciones";

/// Qué hacer cuando dos ramas escribieron valores distintos para la misma clave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoliticaFusion {
    /// Gana el hecho con `epoch` mayor. Empate → mayor `instance_id` (texto).
    ///
    /// Determinista: dos nodos que vean los mismos dos hechos eligen el mismo
    /// ganador, sin consultarse. Es lo que permite converger sin coordinador.
    UltimoPorEpoch,
    /// Gana el hecho con `epoch` menor. Empate → menor `instance_id`.
    ///
    /// Para series donde el primer valor es el bueno: una lectura inicial, un
    /// valor de referencia que no debe moverse.
    PrimeroPorEpoch,
    /// No se fusiona. Cuarentena y operador. **Es el valor por defecto.**
    RequiereOperador,
}

impl PoliticaFusion {
    /// Lee la política de una etiqueta del perfil.
    ///
    /// Cualquier cosa que no se reconozca cae en `RequiereOperador`: un error de
    /// tecleo en el perfil no debe activar fusiones por accidente.
    pub fn desde_etiqueta(etiqueta: &str) -> Self {
        match etiqueta.trim().to_ascii_lowercase().as_str() {
            "ultimo-epoch" | "ultimo_gana" => PoliticaFusion::UltimoPorEpoch,
            "primero-epoch" | "primero_gana" => PoliticaFusion::PrimeroPorEpoch,
            _ => PoliticaFusion::RequiereOperador,
        }
    }

    pub fn etiqueta(&self) -> &'static str {
        match self {
            PoliticaFusion::UltimoPorEpoch => "ultimo-epoch",
            PoliticaFusion::PrimeroPorEpoch => "primero-epoch",
            PoliticaFusion::RequiereOperador => "requiere-operador",
        }
    }

    pub fn fusiona(&self) -> bool {
        !matches!(self, PoliticaFusion::RequiereOperador)
    }
}

/// La tabla completa: qué serie se fusiona y cómo.
///
/// Se construye una vez desde el perfil y se consulta por serie. El comodín `*`
/// es el valor por defecto para toda serie no listada.
#[derive(Debug, Clone)]
pub struct PoliticaFusionPorSerie {
    por_serie: std::collections::BTreeMap<String, PoliticaFusion>,
    por_defecto: PoliticaFusion,
}

impl Default for PoliticaFusionPorSerie {
    fn default() -> Self {
        Self {
            por_serie: std::collections::BTreeMap::new(),
            // El valor seguro. Nada se fusiona si no se pidió explícitamente.
            por_defecto: PoliticaFusion::RequiereOperador,
        }
    }
}

impl PoliticaFusionPorSerie {
    pub fn nueva(por_defecto: PoliticaFusion) -> Self {
        Self {
            por_serie: std::collections::BTreeMap::new(),
            por_defecto,
        }
    }

    /// Declara la política de una serie concreta. `"*"` fija el valor por defecto.
    pub fn declarar(&mut self, serie: &str, politica: PoliticaFusion) {
        if serie == "*" {
            self.por_defecto = politica;
        } else {
            self.por_serie.insert(serie.to_string(), politica);
        }
    }

    /// Política efectiva para una serie.
    pub fn para(&self, serie: &str) -> PoliticaFusion {
        self.por_serie
            .get(serie)
            .copied()
            .unwrap_or(self.por_defecto)
    }

    /// Desde el mapa JSON del perfil: `{"gps": "ultimo-epoch", "*": "requiere-operador"}`.
    pub fn desde_mapa(mapa: &std::collections::BTreeMap<String, String>) -> Self {
        let mut p = Self::default();
        for (serie, etiqueta) in mapa {
            p.declarar(serie, PoliticaFusion::desde_etiqueta(etiqueta));
        }
        p
    }
}

/// Por qué no se fusionó, cuando no se fusionó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoFusionado {
    /// El motivo del conflicto nunca se resuelve solo (recurso, seguridad, epoch).
    MotivoNoFusionable(MotivoConflicto),
    /// El motivo lo permitiría, pero esa serie no está declarada fusionable.
    SerieNoDeclarada(String),
}

impl NoFusionado {
    pub fn explicacion(&self) -> String {
        match self {
            NoFusionado::MotivoNoFusionable(m) => format!(
                "el motivo '{}' nunca se resuelve solo: afecta a recursos, seguridad o al epoch",
                m.etiqueta()
            ),
            NoFusionado::SerieNoDeclarada(s) => format!(
                "la serie '{s}' no esta declarada fusionable en el perfil"
            ),
        }
    }
}

/// El resultado de intentar fusionar dos hechos de la misma clave.
#[derive(Debug, Clone)]
pub struct Fusion {
    /// El hecho que se conserva como valor vigente.
    pub ganador: Hecho,
    /// El que queda registrado pero no vigente. **No se borra.**
    pub perdedor: Hecho,
    /// Cómo se decidió, en texto, para que vaya dentro del hecho de resolución.
    pub criterio: String,
}

/// Decide qué hecho gana. Determinista: mismos dos hechos → mismo ganador.
///
/// No mira relojes de pared. Usa `epoch` y, en empate, `instance_id` en orden
/// lexicográfico — las dos cosas viajan dentro del hecho firmado, así que dos
/// nodos que vean el mismo par deciden igual sin hablar.
fn elegir(a: &Hecho, b: &Hecho, politica: PoliticaFusion) -> (Hecho, Hecho, String) {
    if a.epoch == b.epoch {
        // Empate de epoch: desempata la instancia, en orden de texto.
        let a_gana = a.instance_id >= b.instance_id;
        let (g, p) = if a_gana { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) };
        let criterio = format!(
            "empate de epoch en {}; desempata instance_id ('{}' >= '{}')",
            a.epoch, g.instance_id, p.instance_id
        );
        return (g, p, criterio);
    }
    let a_mayor = a.epoch > b.epoch;
    let (g, p) = match (politica, a_mayor) {
        (PoliticaFusion::UltimoPorEpoch, true) => (a.clone(), b.clone()),
        (PoliticaFusion::UltimoPorEpoch, false) => (b.clone(), a.clone()),
        (PoliticaFusion::PrimeroPorEpoch, true) => (b.clone(), a.clone()),
        (PoliticaFusion::PrimeroPorEpoch, false) => (a.clone(), b.clone()),
        // RequiereOperador no debería llegar aquí; si llega, no se elige.
        (PoliticaFusion::RequiereOperador, _) => (a.clone(), b.clone()),
    };
    let criterio = format!(
        "{} por epoch ({} vs {}), politica '{}'",
        if politica == PoliticaFusion::UltimoPorEpoch { "gana el mas reciente" } else { "gana el mas antiguo" },
        g.epoch, p.epoch, politica.etiqueta()
    );
    (g, p, criterio)
}

/// Intenta fusionar dos hechos. Devuelve `Err` con la razón si no se puede.
///
/// El llamante, ante `Err`, deja los dos hechos como están y escribe el hecho de
/// conflicto de siempre. **Nada se pierde en ninguno de los dos caminos.**
pub fn fusionar(
    a: &Hecho,
    b: &Hecho,
    motivo: MotivoConflicto,
    politicas: &PoliticaFusionPorSerie,
) -> Result<Fusion, NoFusionado> {
    // 1. El motivo tiene que ser fusible. Recurso, seguridad y epoch no lo son
    //    nunca, en ninguna serie.
    if motivo.requiere_operador() {
        return Err(NoFusionado::MotivoNoFusionable(motivo));
    }

    // 2. La serie tiene que estar declarada fusionable. Por defecto, no lo está.
    let politica = politicas.para(&a.serie);
    if !politica.fusiona() {
        return Err(NoFusionado::SerieNoDeclarada(a.serie.clone()));
    }

    // 3. Un hecho de seguridad no se fusiona ni aunque la serie lo permita.
    //    Doble cinturón: el motivo ya lo cubre, pero el tipo del hecho es la
    //    verdad de lo que contiene, y el motivo puede venir mal clasificado.
    if a.tipo == TipoHecho::ConRevision || b.tipo == TipoHecho::ConRevision {
        return Err(NoFusionado::MotivoNoFusionable(
            MotivoConflicto::DecisionDeSeguridad,
        ));
    }

    let (ganador, perdedor, criterio) = elegir(a, b, politica);
    Ok(Fusion { ganador, perdedor, criterio })
}

/// Construye el hecho que deja constancia de la resolución.
///
/// Mismo formato legible que el hecho de conflicto: todo en texto, para que
/// quien consulte la serie `resoluciones` vea qué pasó sin herramientas.
pub fn hecho_de_resolucion(
    nodo: &str,
    instancia: &str,
    epoch: u64,
    seq: u64,
    serie_afectada: &str,
    ganador: &Hecho,
    perdedor: &Hecho,
    criterio: &str,
    prev_hash: &str,
) -> Hecho {
    let valor = format!(
        "serie={serie_afectada};ganador_instancia={};ganador_epoch={};ganador_hash={};\
perdedor_instancia={};perdedor_epoch={};perdedor_hash={};perdedor_valor={};criterio={}",
        ganador.instance_id,
        ganador.epoch,
        ganador.hash(),
        perdedor.instance_id,
        perdedor.epoch,
        perdedor.hash(),
        perdedor.valor,
        criterio,
    );
    Hecho {
        version: 3,
        nodo: nodo.to_string(),
        serie: SERIE_RESOLUCIONES.to_string(),
        seq,
        instance_id: instancia.to_string(),
        epoch,
        clave: serie_afectada.to_string(),
        valor,
        prev_hash: prev_hash.to_string(),
        // Una resolucion es un hecho normal: se escribe una vez y no se
        // reinterpreta. `Idempotente` es el tipo correcto.
        tipo: TipoHecho::Idempotente,
        ts: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        // Sin firmar aqui: la firma la pone quien lo persiste, igual que con
        // cualquier otro hecho. Este modulo construye, no firma.
        firma: None,
        firma_ml_dsa: None,
    }
}
