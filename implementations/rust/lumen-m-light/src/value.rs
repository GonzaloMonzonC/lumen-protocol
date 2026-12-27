use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::sync::Arc;

/// 27-dic-2026: la cadena de un `Value` es `Arc<str>` en vez de `String`.
/// Motivo: `Value::clone()` copiaba la cadena entera (medido: 3 clones por
/// vuelta en `X = X _ resto` -> O(n^2), 35 s para 1.48 MB). Con `Arc<str>`
/// clonar es contar una referencia (O(1)) y la concatenacion deja de ser
/// cuadratica sin atajos ad-hoc.
pub type Cadena = Arc<String>;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Number(f64),
    String(Cadena),
    Array(Vec<Value>),
    Object(serde_json::Map<String, serde_json::Value>),
}

impl Value {
    pub fn number(value: impl Into<f64>) -> Self {
        Self::Number(value.into())
    }

    /// 27-dic-2026: constructor de cadena desde `String`/`&str` (Arc<str>).
    pub fn cadena(s: impl AsRef<str>) -> Self {
        Self::String(Arc::new(s.as_ref().to_string()))
    }

    pub fn as_number(&self) -> f64 {
        match self {
            Self::Number(v) => *v,
            Self::Bool(v) => u8::from(*v) as f64,
            Self::String(v) => v.trim().parse::<f64>().unwrap_or(0.0),
            _ => 0.0,
        }
    }

    pub fn as_string(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(v) => if *v { "1" } else { "0" }.to_string(),
            Self::Number(v) if v.fract() == 0.0 && v.abs() < 9.0e15 => {
                format!("{}", *v as i64)
            }
            Self::Number(v) => format!("{v}"),
            Self::String(v) => v.to_string(),
            Self::Array(v) => serde_json::to_string(v).unwrap_or_default(),
            Self::Object(v) => serde_json::to_string(v).unwrap_or_default(),
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(v) => *v,
            Self::Number(v) => *v != 0.0 && !v.is_nan(),
            Self::String(v) => !v.is_empty() && v.parse::<f64>() != Ok(0.0),
            Self::Array(v) => !v.is_empty(),
            Self::Object(v) => !v.is_empty(),
        }
    }

    pub fn normalized(self) -> Self {
        match self {
            Self::Number(-0.0) => Self::Number(0.0),
            other => other,
        }
    }

    pub fn from_json(value: serde_json::Value) -> Self {
        match value {
            serde_json::Value::Null => Self::Null,
            serde_json::Value::Bool(v) => Self::Bool(v),
            serde_json::Value::Number(v) => Self::Number(v.as_f64().unwrap_or(0.0)),
            serde_json::Value::String(v) => Self::String(Arc::new(v)),
            serde_json::Value::Array(v) => {
                Self::Array(v.into_iter().map(Self::from_json).collect())
            }
            serde_json::Value::Object(v) => Self::Object(v),
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Null => serde_json::Value::Null,
            Self::Bool(v) => serde_json::Value::Bool(*v),
            Self::Number(v) => serde_json::Number::from_f64(*v)
                .map_or(serde_json::Value::Null, serde_json::Value::Number),
            Self::String(v) => serde_json::Value::String(v.to_string()),
            Self::Array(v) => serde_json::Value::Array(v.iter().map(Self::to_json).collect()),
            Self::Object(v) => serde_json::Value::Object(v.clone()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Subscript {
    Number(f64),
    String(String),
}

// ── Forma canónica del subíndice (MUMPS, X11.1 §3.1) ────────────────────
//
// Un subíndice NO es un valor con tipo: es el nombre de un nodo. `^X(14)` y
// `^X("14")` son el mismo nodo, y `^X("014")` también. La regla no es "número
// contra texto" sino "texto cuya FORMA es la de un número": en cuanto el texto
// es un literal numérico válido, vale por su número, y el nodo se llama con la
// forma canónica de ese número (sin ceros a la izquierda, sin `.0` de cola,
// sin `+` delante, `0` para el cero).
//
// Esto es lo que rompía el motor: `Subscript::from_value` miraba el tipo del
// valor, así que Rust escribiendo `^FORO("msg","14",…)` y M leyendo
// `^FORO("msg",14,…)` tocaban dos nodos distintos — y `$O` los devolvía dos
// veces, porque convivían. Medido: 92 filas de texto numérico solo en maat.

/// ¿Es `texto` un literal numérico MUMPS? Devuelve su valor.
///
/// Acepta `[-+]? dígitos [. dígitos] [E[+-]dígitos]`, con al menos un dígito en
/// la mantisa. Rechaza vacío, espacios, `-` suelto, `1,5`, `14a`. Es delibera-
/// damente estricto: un texto que no es número **no puede** convertirse en
/// número por accidente (`"2026-12-10"`, un hash, un id con guiones).
pub fn num_canonico(texto: &str) -> Option<f64> {
    let b = texto.as_bytes();
    if b.is_empty() {
        return None;
    }
    let mut i = 0;
    if b[i] == b'+' || b[i] == b'-' {
        i += 1;
    }
    let mut digitos = 0usize;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digitos += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digitos += 1;
        }
    }
    if digitos == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let mut exp = 0usize;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            exp += 1;
        }
        if exp == 0 {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    let v: f64 = texto.trim_start_matches('+').parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    // `-0` y `0` son el mismo nodo (y `-0.0` rompía la igualdad por bits).
    Some(if v == 0.0 { 0.0 } else { v })
}

/// Forma canónica de un número como texto de subíndice.
pub fn texto_numero(v: f64) -> String {
    let v = if v == 0.0 { 0.0 } else { v };
    if v.fract() == 0.0 && v.abs() < 9.0e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

impl Subscript {
    /// El nombre canónico del nodo al que apunta este subíndice.
    pub fn canonico(&self) -> String {
        match self {
            Self::Number(v) => texto_numero(*v),
            Self::String(s) => match num_canonico(s) {
                Some(v) => texto_numero(v),
                None => s.clone(),
            },
        }
    }

    /// Valor numérico, si el subíndice lo es por su forma (no por su tipo).
    pub fn numero(&self) -> Option<f64> {
        match self {
            Self::Number(v) => Some(if *v == 0.0 { 0.0 } else { *v }),
            Self::String(s) => num_canonico(s),
        }
    }

    /// La forma que se guarda y se ordena: texto numérico → `Number`.
    pub fn canonizado(&self) -> Self {
        match self.numero() {
            Some(v) => Self::Number(v),
            None => Self::String(self.canonico()),
        }
    }
}

impl PartialEq for Subscript {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.to_bits() == b.to_bits() || a == b,
            (Self::String(a), Self::String(b)) => {
                if a == b {
                    return true;
                }
                matches!((num_canonico(a), num_canonico(b)), (Some(x), Some(y)) if x == y)
            }
            (Self::Number(a), Self::String(b)) | (Self::String(b), Self::Number(a)) => {
                matches!(num_canonico(b), Some(y) if y == *a)
            }
        }
    }
}

impl Eq for Subscript {}

impl std::hash::Hash for Subscript {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        // Por nombre canónico: `Number(14)` y `String("14")` tienen que caer en
        // la misma cubeta o el mapa deja de ser un mapa.
        self.canonico().hash(state);
    }
}

impl Subscript {
    pub fn from_value(value: Value) -> Self {
        // Se normaliza al entrar: el tipo no puede decidir a qué nodo apunta.
        match value {
            Value::Number(v) => Self::Number(if v == 0.0 { 0.0 } else { v }),
            other => Self::String(other.as_string()).canonizado(),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Self::Number(v) => Value::Number(*v),
            Self::String(v) => Value::String(Arc::new(v.clone())),
        }
    }

    pub fn canonical_cmp(&self, other: &Self) -> Ordering {
        // Orden MUMPS: los numéricos primero, por valor; después los textos por
        // bytes. Un texto que *es* número cuenta como número (misma collación
        // que el nodo al que apunta, si no `$O` mentiría sobre el orden).
        match (self.numero(), other.numero()) {
            (Some(a), Some(b)) => a.total_cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => self.canonico().as_bytes().cmp(other.canonico().as_bytes()),
        }
    }
}

impl Ord for Subscript {
    fn cmp(&self, other: &Self) -> Ordering {
        self.canonical_cmp(other)
    }
}

impl PartialOrd for Subscript {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.canonical_cmp(other))
    }
}
