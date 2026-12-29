//! M-Light compiler and resumable stack VM.
//!
//! The Rust VM owns language semantics, bytecode and execution state. Storage
//! remains behind [`host::Host`], so production integrations can keep SQLite
//! access inside `pdb_tools` instead of bypassing triggers and journals.

pub mod atomic64;
pub mod compiler;
pub mod compilation;
pub mod ddp_client;
pub mod ffi;
pub mod host;
// Utilidades de red (ip_local). El descubrimiento v1 se eliminó con ADR-004.
pub mod red;
#[cfg(feature = "lmdb")]
pub mod lmdb_store;
/// Alias estable del store LMDB para las firmas de `spawn`.
///
/// Las dos variantes de `FiberBgPool::spawn` (con y sin la feature `lmdb`) deben
/// tener la MISMA firma, porque el unico llamador (host.rs:3512) pasa siempre el
/// quinto argumento. Sin este alias, la variante sin feature no podia nombrar el
/// tipo (`crate::lmdb_store` no existe) y el build por defecto fallaba con E0061.
#[cfg(feature = "lmdb")]
pub type LmdbStoreRef<'a> = Option<&'a lmdb_store::LmdbStore>;
#[cfg(not(feature = "lmdb"))]
pub type LmdbStoreRef<'a> = Option<&'a ()>;
pub mod smith;
#[cfg(feature = "ssh")]
pub mod ssh;
/// Device `shell:exec` — ejecutar un binario del sistema (p. ej. python) con
/// lista de permitidos (`^CONFIG("shell_allow")`) y timeout. 25-dic-2026.
pub mod shell;
/// Device `py:call` — un PYTHON CALIENTE por tarjeta (stdin/stdout del mismo
/// proceso, cero arranque por peticion, se apaga tras 10 min sin uso).
/// 28-dic-2026.
/// 29-dic-2026: no compila en wasm (usa SHM y proceso hijo) -> cfg.
#[cfg(not(target_arch = "wasm32"))]
pub mod pyc;
/// LUMEN Level 2 — Zero-Copy Shared Memory Transport (copia de
/// implementations/rust/src/shm.rs, byte-compatible con
/// implementations/python/src/lumen/shm.py). La usa `py:call` para hablar con
/// el Python caliente sin copiar por stdin/stdout. 28-dic-2026.
#[cfg(not(target_arch = "wasm32"))]
pub mod shm;
#[cfg(feature = "zroutines")]
pub mod zroutines;
/// Funciones MUMPS/InterSystems clasicas que faltaban: $ZDATE, $ZCONVERT, $ZTR
/// (26-dic-2026). Se anaden porque las rutinas las usan "porque en MUMPS clasico
/// estan" y el motor respondia `unsupported function`.
pub mod zfuncs;
#[cfg(feature = "spawn")]
pub mod spawn;
pub mod transpiler;
pub mod value;
pub mod vm;

#[cfg(feature = "wasm")]
pub mod wasm;

#[cfg(feature = "wasm")]
pub mod ddp;

/// Hardware fisico por $DEVICE("hw:*") — solo /sys (no aplica a wasm).
#[cfg(not(target_arch = "wasm32"))]
pub mod hw;
/// Ficheros y streams por `$DEVICE("file:*")` (lo que en M clásico era
/// OPEN/USE/READ/WRITE/CLOSE). Puente para pasar arrays grandes al device gpu.
pub mod file;
/// Leer globals de la PDB y devolver JSON escapado por Rust (`$DEVICE("pdb:json",…)`).
/// Existe porque en M no hay forma de escapar JSON: `$TR` es 1-a-1 (spec MUMPS) y un
/// bucle char-a-char agotó la memoria (61 KB → 65 MB, medido 25-dic-2026).
pub mod pdb_json;
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
pub mod gpu;
#[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
pub mod embed;

/// Audio, imagen y camara por $DEVICE("audio:*"|"img:*"|"cam:*") — DISENO-4.
#[cfg(not(target_arch = "wasm32"))]
pub mod av;

/// Servidor MCP nativo (`mcp:serve`) — el MVM se EXPONE como servidor MCP para
/// que clientes externos llamen a sus rutinas M. Solo nativo (abre un socket).
#[cfg(not(target_arch = "wasm32"))]
pub mod mcp_server;

/// Auth HMAC del servidor MCP (esquema DDP del ecosistema + política por tiers).
#[cfg(not(target_arch = "wasm32"))]
pub mod mcp_auth;

/// Device `sql:query` / `sql:exec` — SQL externo, solo lectura por defecto.
///
/// Compila en TODOS los targets (también wasm32): el device debe existir y dar
/// un error limpio en navegador, no romper el build con "cannot find module".
pub mod sql_device;

/// `fiber:await` — espera bloqueante de fibers (sin yield del VM).
///
/// En wasm32 usa una espera acotada (no hay `thread::sleep`): el device
/// responde con error explicativo en vez de panic.
pub mod fiber_await;
/// Device `ext:*` — librerías nativas C/C++ desde M (allowlist en ^CONFIG).
/// 28-dic-2026. Ver docs/IDEA-EXTENSIONES-C.md.
/// 29-dic-2026: no compila en wasm (dlopen de .dll/.so) -> cfg.
#[cfg(not(target_arch = "wasm32"))]
pub mod ext;

pub use compiler::{Compiler, Instruction, Opcode, Program};
pub use host::{GlobalEntry, Host, LlmCallStats, MemoryHost, llm_call_sync, llm_call_sync_json, llm_call_sync_json_stats, llm_pace_wait, leer_sse, ultimo_send_intentos, ultimo_ttft_ms};
// llm_call_stream_json va detras de `minreq` (el build wasm lo excluye): si se
// re-exporta sin cfg, el wasm no compila (medido 19-dic-2026 al subir el tope de k).
#[cfg(feature = "minreq")]
pub use host::llm_call_stream_json;
pub use value::{Subscript, Value};
pub use vm::{Execution, LocalScope, LoopFrame, Vm, VmError, VmState, VM_VERSION};

/// Segundos desde UNIX epoch, portátil entre nativo y WASM.
///
/// En wasm32-unknown-unknown `std::time::SystemTime::now()` panica
/// ("time not implemented on this platform"), así que el reloj se obtiene
/// de JavaScript vía `Date.now()` (inyectado por wasm-bindgen). En nativo
/// usa SystemTime con fallback a 0.0.
pub fn time_now_secs() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_now_secs()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    // ⚠️ FIX 26-ago: js_name=Date genera `Date()` (constructor → string → NaN).
    // js_namespace=Date + fn now() genera `Date.now()` (número real).
    #[wasm_bindgen(js_namespace = Date)]
    fn now() -> f64;
}

#[cfg(target_arch = "wasm32")]
fn js_now_secs() -> f64 {
    // Date.now() devuelve milisegundos como entero
    now() / 1000.0
}
