//! `lumen-nodo` como librería: las piezas del nodo, usables desde tests y
//! desde otros binarios del ecosistema.
//!
//! El binario (`main.rs`) queda como capa fina de CLI sobre esto.

pub mod aplicar;
pub mod cadena;
pub mod conflicto;
pub mod cota_epoch;
pub mod carga;
pub mod digest;
pub mod destino;
pub mod entrada;
pub mod epoch;
pub mod escritura;
pub mod fusion;
pub mod hechos_store;
pub mod hechos_wire;
pub mod host_mvm;
pub mod merkle;
pub mod nodo;
pub mod profile;
pub mod replicacion;

// Identidad y descubrimiento viven ahora en `lumen-flota` para que el motor M
// (`lumen-m-light`, donde está `$DEVICE("lan:*")`) pueda usarlos sin que este
// crate dependa de la MVM. Se re-exportan: las rutas `crate::identidad::…` y
// `lumen_nodo_lib::anuncio::…` siguen funcionando igual.
pub use lumen_flota::{anuncio, descubrir, identidad, servicio_anuncio};
