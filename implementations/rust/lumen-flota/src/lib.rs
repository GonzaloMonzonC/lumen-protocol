//! `lumen-flota` — identidad de nodo y descubrimiento firmado.
//!
//! Aquí vive lo que **comparten** el producto nodo (`lumen-nodo`) y el motor M
//! (`lumen-m-light`):
//!
//! - [`identidad`]: clave ed25519 del nodo (+ ML-DSA) y firma/verificación.
//! - [`anuncio`]: payload v2 de descubrimiento — binario, firmado y con
//!   capacidades (ADR-004).
//! - [`descubrir`]: transporte multicast (join, anuncio, recepción cruda).
//! - [`servicio_anuncio`]: escucha permanente, filtro (firma/frescura/replay).
//!
//! **Por qué un crate y no dentro de `lumen-nodo`:** el device M
//! `$DEVICE("lan:*")` vive en `lumen-m-light`, y este no puede depender de
//! `lumen-nodo` (el nodo depende de la MVM: sería circular). Tampoco se mete en
//! `lumen` core, porque core se compila a WASM y no debe cargar con ML-DSA.
//!
//! `lumen-nodo` re-exporta estos módulos, así que su API pública no cambia.

pub mod anuncio;
pub mod descubrir;
pub mod identidad;
pub mod servicio_anuncio;
