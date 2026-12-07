//! `lumen-nodo` como librería: las piezas del nodo, usables desde tests y
//! desde otros binarios del ecosistema.
//!
//! El binario (`main.rs`) queda como capa fina de CLI sobre esto.

pub mod aplicar;
pub mod anuncio;
pub mod cadena;
pub mod conflicto;
pub mod cota_epoch;
pub mod carga;
pub mod descubrir;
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
pub mod identidad;
pub mod nodo;
pub mod profile;
pub mod replicacion;
pub mod servicio_anuncio;
