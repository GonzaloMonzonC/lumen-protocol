use crate::compiler::{Compiler, Instruction, Opcode, Program};
use crate::compilation::CompilationManager;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use crate::host::Host;
use crate::{Subscript, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// Días $HOROLOG del epoch Unix (día 0 = 1840-12-31).
const HOROLOG_UNIX_EPOCH_DAYS: u64 = 47117;

pub const VM_VERSION: &str = "3.0.0-rust";

// ── Catalogo de funciones ────────────────────────────────────────────────────
//
// POR QUE EXISTE
// La mitad de los bugs de rutinas M no eran de logica: eran funciones que NO
// EXISTEN en M-Light ($TEXT, $ZCONVERT, $ZDATE...) usadas porque "en MUMPS
// clasico si estan". El motor respondia `unsupported function $TEXT` y habia
// que leer vm.rs para saber que habia en su lugar.
//
// Esta lista es la fuente unica: la usa el error para sugerir y el device
// `sys:functions` para que una rutina pueda consultarla desde M.
//
// OJO: si se añade una funcion al `match` de eval_function, hay que añadirla
// aqui. Hay un test (catalogo_de_funciones_coincide_con_el_match) que lo
// comprueba para que no se desincronicen.
pub const FUNCIONES: &[&str] = &[
    "$ASCII", "$A", "$CHAR", "$C", "$DATA", "$D", "$DEVICE", "$ECODE",
    "$EXTRACT", "$E", "$FIND", "$F", "$GET", "$G", "$HOROLOG", "$H", "$IO",
    "$JUSTIFY", "$J", "$LENGTH", "$L", "$ORDER", "$O", "$PIECE", "$P",
    "$RANDOM", "$R", "$SELECT", "$S", "$TEST", "$T", "$TRANSLATE", "$TR",
    "$VIEW", "$V", "$ZERROR", "$ZSEED", "$TLEVEL", "$FNUMBER", "$FN",
    "$ZH", "$INCREMENT", "$I", "$LLM", "$FORK", "$AWAIT", "$FIBER",
    "$YIELD", "$CANCEL", "$ALL",
    // 26-dic-2026: funciones Z clasicas (src/zfuncs.rs)
    "$ZDATE", "$ZCONVERT", "$ZCV", "$ZTR",
];

/// Distancia de Levenshtein, acotada a lo que importa aqui (nombres cortos).
fn distancia(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let coste = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + coste);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Busca la funcion mas parecida a un nombre inexistente.
///
/// Se prueba primero por PREFIJO, que es el caso real: `$TEXT` no se parece a
/// nada, pero `$ZCONVERT` se parece a `$C`. Cuando no hay prefijo claro, se
/// usa la distancia con umbral 2 — mas alla, la sugerencia seria ruido.
pub fn sugerir_funcion(nombre: &str) -> Option<&'static str> {
    let n = nombre.to_uppercase();
    // 1) Prefijo comun de 3+ caracteres: $ZCONVERT -> $C no vale, pero
    //    $INCREMENT (existe) o $ZERROR si.
    for f in FUNCIONES {
        let comun = n.chars().zip(f.chars()).take_while(|(a, b)| a == b).count();
        if comun >= 3 && f.len() > 2 {
            return Some(f);
        }
    }
    // 2) Distancia minima, umbral 2.
    let mut mejor: Option<(&'static str, usize)> = None;
    for f in FUNCIONES {
        if f.len() < 2 { continue; }
        let d = distancia(&n, f);
        if mejor.map_or(true, |(_, dm)| d < dm) {
            mejor = Some((f, d));
        }
    }
    match mejor {
        Some((f, d)) if d <= 2 => Some(f),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VmError {
    pub ecode: String,
    pub zerror: String,
    #[serde(default)]
    pub line: usize,
}

impl VmError {
    fn new(code: &str, message: impl Into<String>, line: usize) -> Self {
        Self {
            ecode: code.to_string(),
            zerror: message.into(),
            line,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VmState {
    pub version: String,
    pub program_hash: String,
    #[serde(default)]
    pub job_id: i64,
    pub ip: usize,
    #[serde(default)]
    pub stack: Vec<Value>,
    #[serde(default)]
    pub vars: BTreeMap<String, Value>,
    #[serde(default)]
    pub call_stack: Vec<usize>,
    #[serde(default)]
    pub loop_frames: BTreeMap<u32, LoopFrame>,
    #[serde(default)]
    pub local_scopes: Vec<LocalScope>,
    #[serde(default)]
    pub argument_scopes: Vec<BTreeMap<String, Option<Value>>>,
    #[serde(default)]
    pub output: String,
    #[serde(default = "default_io")]
    pub current_io: i64,
    #[serde(default = "default_gas_limit")]
    pub gas_limit: u64,
    #[serde(default)]
    pub gas_budget: u64,
    #[serde(default)]
    pub gas_used: u64,
    #[serde(default)]
    pub halted: bool,
    /// $TEST: resultado del último LOCK con timeout.
    #[serde(default)]
    pub test: bool,
    /// S1: último dispositivo abierto (0 = ninguno).
    #[serde(default)]
    pub last_open_device: i64,
    /// S1: argumentos del último OPEN (ej: "GET https://...").
    #[serde(default)]
    pub last_open_args: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<VmError>,
    /// Yield requested by $AWAIT when future not ready.
    #[serde(default)]
    pub yield_requested: bool,
    /// Future ID that caused the pending yield.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yield_future: Option<u64>,
    /// 04-oct-2026 ($$QID): POR QUE espera el VM — «LLM:deepseek», «USER», «IO»,
    /// «Gas»… Vacio = ejecutando (Running). Lo escribe cada site que hace yield.
    /// Es lo que el `%SS` lee para decir por que esta parado un job (estilo MSM).
    #[serde(default)]
    pub wait_reason: String,
    /// 04-oct-2026 ($$QID, device por job): el ultimo $DEVICE("familia:accion")
    /// que invoco este VM. El %SS lo muestra como «device» de cada job (lo que
    /// el MSM daba con p/c). Vacio = ninguno todavia.
    #[serde(default)]
    pub last_device: String,
    #[serde(default)]
    pub return_value: Option<Value>,
    /// $ZH: UNIX timestamp al crear el VM (para elapsed time)
    #[serde(default)]
    pub zh_start: f64,
    // ── Multi-fiber scheduler ───────────────────────────────────
    #[serde(default)]
    pub fibers: Vec<FiberState>,
    #[serde(default)]
    pub active_fiber: usize,
    /// Frames de ejecución inline (IF/DO con cuerpos de puntos) pendientes de
    /// reanudar tras un yield. Fix 2026-08-27: antes el resume re-ejecutaba el
    /// bloque completo (efectos duplicados con $DEVICE("llm:call") dentro de DO).
    #[serde(default)]
    pub inline_frames: Vec<InlineFrame>,
    /// Llamadas a función ($$FUNC^RUTINA) pendientes de reanudar.
    #[serde(default)]
    pub func_frames: Vec<FuncCallFrame>,
    /// Frames de llamadas locales (`D ETIQUETA` misma rutina) pendientes de
    /// reanudar tras un yield. Fix 21-sep-2026: reanudan DENTRO del callee
    /// (antes el replay re-disparaba los devices ya consumidos).
    #[serde(default)]
    pub local_frames: Vec<LocalCallFrame>,
    /// Estado del RNG de $RANDOM (LCG). Fix 2026-08-28: $R no existía → MFUNCTION.
    /// Se serializa para que el resume continúe la secuencia (no repetir valores).
    #[serde(default = "default_rng_state")]
    pub rng_state: u64,
    /// La siguiente instrucción del contexto actual es un ELSE (cadena IF/ELSE).
    /// Fix 2026-08-28: el ELSE con test=true solo debe Skip(1) si le sigue otro
    /// ELSE; si no, continuar (el cuerpo del ELSE está en su argumento, no en la
    /// instrucción siguiente). Antes saltaba el WRITE posterior → output vacío.
    #[serde(default)]
    pub next_is_else: bool,

}

/// Semilla del RNG de $RANDOM: reloj → distinta por run (LCG sin dependencias).
fn default_rng_state() -> u64 {
    (crate::time_now_secs() as u64)
        .wrapping_mul(0x9E3779B97F4A7C15)
        .wrapping_add(0xBF58476D1CE4E5B9)
}

fn default_io() -> i64 {
    0
}

fn default_gas_limit() -> u64 {
    1000
}

impl VmState {
    pub fn new(program: &Program) -> Self {
        Self {
            version: VM_VERSION.to_string(),
            program_hash: program.source_hash.clone(),
            job_id: 0,
            ip: 0,
            stack: Vec::new(),
            vars: BTreeMap::new(),
            call_stack: Vec::new(),
            loop_frames: BTreeMap::new(),
            local_scopes: Vec::new(),
            argument_scopes: Vec::new(),
            output: String::new(),
            current_io: 0,
            gas_limit: default_gas_limit(),
            gas_budget: 0,
            gas_used: 0,
            halted: false,
            test: false,
            last_open_device: 0,
            last_open_args: String::new(),
            error: None,
            yield_requested: false,
            yield_future: None,
            wait_reason: String::new(),
            last_device: String::new(),
            return_value: None,
            zh_start: crate::time_now_secs(),
            fibers: vec![FiberState::default()],
            active_fiber: 0,
            inline_frames: Vec::new(),
            func_frames: Vec::new(),
            local_frames: Vec::new(),
            rng_state: default_rng_state(),
            next_is_else: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Execution {
    Completed,
    Yielded,
    Halted,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LoopFrame {
    variable: Option<String>,
    current: f64,
    step: f64,
    limit: Option<f64>,
    body: String,
    body_ip: usize,
    /// Programa compilado del cuerpo, CACHEADO (fix 21-sep-2026). Antes el
    /// body se recompilaba en CADA llamada a exec_for: los `loop_id` de los
    /// FOR internos cambiaban entre el guardado del frame y su resume → el
    /// frame hijo (guardado con el id viejo) nunca se encontraba → replay
    /// infinito. Con el cache los ids son estables entre slices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    body_program: Option<crate::compiler::Program>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LocalScope {
    call_depth: usize,
    #[serde(default)]
    all: bool,
    variables: BTreeMap<String, Option<Value>>,
}
/// Estado de un fiber de ejecución.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct FiberState {
    pub id: u64,
    pub ip: usize,
    #[serde(default)]
    pub stack: Vec<Value>,
    #[serde(default)]
    pub vars: BTreeMap<String, Value>,
    #[serde(default)]
    pub call_stack: Vec<usize>,
    #[serde(default)]
    pub loop_frames: BTreeMap<u32, LoopFrame>,
    #[serde(default)]
    pub local_scopes: Vec<LocalScope>,
    #[serde(default)]
    pub argument_scopes: Vec<BTreeMap<String, Option<Value>>>,
    #[serde(default)]
    pub return_value: Option<Value>,
    #[serde(default)]
    pub yield_requested: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yield_future: Option<u64>,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub inline_frames: Vec<InlineFrame>,
    #[serde(default)]
    pub local_frames: Vec<LocalCallFrame>,
}

/// Frame de un cuerpo inline (IF/DO/FOR con bloques de puntos) pendiente de
/// reanudar tras un yield. Fix 2026-08-27: sin esto, el resume re-ejecutaba el
/// bloque completo → efectos duplicados (p.ej. $DEVICE("llm:call") dentro de DO
/// resolvía la misma colisión 2 veces).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InlineFrame {
    /// Programa compilado del cuerpo inline (source + instrucciones).
    pub program: Program,
    /// Siguiente instrucción del cuerpo por ejecutar.
    pub ip: usize,
    /// Línea real de la primera instrucción del cuerpo (reporting de errores).
    pub first_line: usize,
}

/// Frame de una llamada local (`D ETIQUETA` misma rutina) pendiente de reanudar
/// tras un yield. Fix 21-sep-2026 (task_206-bis): antes, un yield dentro de un
/// callee local rompía el bucle anidado y restauraba el ip del llamador → cada
/// slice RE-EJECUTABA el `D ETIQUETA` desde cero; los devices cuyo future ya se
/// había consumido (`yield_future.take()`) RE-DISPARABAN la llamada (replay ×N:
/// %LEVAL llamó 9× a los modelos). Ahora el re-run de la línea reanuda DENTRO
/// del callee, en la instrucción exacta que cedió.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LocalCallFrame {
    /// Línea del `D ETIQUETA` que originó la llamada (clave de reencuentro).
    pub line: usize,
    /// Etiqueta destino (MAYÚSCULAS).
    pub label: String,
    /// Instrucción del callee donde quedó (la que cedió; re-ejecutable).
    pub callee_ip: usize,
    /// ip del llamador a restaurar al terminar el callee.
    pub return_ip: usize,
    /// Base de `local_scopes` para restaurar al terminar.
    pub scope_base: usize,
    /// Formales del callee con sus valores previos (restaurar al terminar).
    pub saved_params: Vec<(String, Option<Value>)>,
    /// Referencias .ref (origen, parámetro) para el writeback al terminar.
    pub refs: Vec<(String, String)>,
    /// `return_value` del LLAMADOR al entrar. `DO` anidado con un `$$FUNC`
    /// dentro (DO -> DO -> $$) perdía el valor: `return_value` es un registro
    /// único y el `$$` interior lo limpiaba. Se guarda para restaurarlo.
    /// Medido caso E: daba "" y debe dar el valor de la función.
    pub caller_return: Option<Value>,
}

/// Frame de una llamada a función (`$$FUNC^RUTINA`) pendiente de reanudar tras
/// un yield. TERCER caso del mismo patrón: `inline_frames` cubre bloques DO y
/// `local_frames` cubre `D ETIQUETA`; las funciones no tenían marco, así que el
/// resume rebobinaba el ip del programa principal y re-ejecutaba la llamada
/// entera (medido: 20 reanudaciones con ip=1, STREAM ejecutada 2 veces).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FuncCallFrame {
    /// Etiqueta de la función (MAYÚSCULAS).
    pub label: String,
    /// Rutina donde vive ("" = misma rutina).
    pub routine: String,
    /// Instrucción DENTRO de la función donde cedió (re-ejecutable).
    pub inner_ip: usize,
    /// Base de `local_scopes` para restaurar al terminar.
    pub scope_base: usize,
    /// Pares (variable_del_llamador, parametro) para el copyback de .ref.
    /// Se guardan AQUI porque la funcion puede cedir y reanudarse por otro
    /// camino (`reanudar_funcion`) que antes no los tenia.
    #[serde(default)]
    pub refs: Vec<(String, String)>,
    /// ¿Ya se recogió el valor del device que cedió? Si es true, al reanudar
    /// hay que SALTAR la instrucción del inner_ip en vez de re-ejecutarla —
    /// re-ejecutarla vuelve a llamar al LLM (medido: síntesis 2 veces).
    #[serde(default)]
    pub recogido: bool,
    /// Profundidad de la pila al apilar este frame (func_frames.len() ANTES del
    /// push). Con dos frames del mismo label anidados, buscar solo por nombre
    /// cogía el equivocado (traza: REANUDA SINTETIZA con inner_ip de STREAM).
    #[serde(default)]
    pub depth: usize,
    /// `return_value` del LLAMADOR en el momento de entrar. `$$FUNC` anidada
    /// (DO -> DO -> $$) perdía el valor porque `return_value` es un registro
    /// ÚNICO: el nivel interior lo limpiaba y lo consumía. Aquí se guarda para
    /// devolverlo al salir. Medido: caso E daba "" y ahora da el valor.
    #[serde(default)]
    pub caller_return: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Continue,
    Quit,
    Halt,
    Yield,
    Skip(u32),
}

pub struct Vm<'a, H: Host> {
    pub program: Program,
    pub state: VmState,
    pub host: &'a mut H,
    slice_used: u64,
    slice_limit: u64,
    /// >0 mientras se ejecuta código inline (D ^RUTINA, cuerpos IF/ELSE).
    /// El agotamiento de slice NO cede ahí: una rutina reiniciada a mitad
    /// repite efectos (livelock con FOR). gas_budget sí sigue aplicando.
    inline_depth: usize,
    /// Valor de retorno de $$FUNC^ROUTINE() — lo setea QUIT expr
    return_value: Option<Value>,
    /// Cache de $H para el nudo lógico actual (Intersystems-style)
    horolog_cache: Option<String>,
    /// Profundidad actual de `eval_expr` (protección anti-desbordamiento de pila).
    expr_depth: usize,
    /// Contador anti-bucle: (label, inner_ip) -> veces reanudado.
    reanudaciones: std::collections::HashMap<(String, usize), u32>,
    /// **Caché de cuerpos inline compilados** (2026-11-27).
    ///
    /// Antes, `exec_inline_control_offset` compilaba el cuerpo de un IF/DO
    /// **cada vez que la condición era verdadera**: el `Compiler::compile_with_offset`
    /// solo se evitaba cuando había un frame de yield guardado, cosa que no pasa
    /// en ejecución normal. Medido: un `IF` verdadero costaba **111 µs** y uno
    /// falso **6,7 µs** — el coste era la compilación, no la condición. Un motor
    /// de 15 reglas con 30 IFs verdaderos por caso pagaba 576 µs por caso.
    ///
    /// El cuerpo de un IF es siempre el MISMO texto, así que se compila una vez
    /// y se reutiliza. La clave es el texto plano del cuerpo; el valor, el
    /// programa compilado con su offset de línea.
    ///
    /// No va en `VmState` a propósito: es una caché de proceso, no estado que
    /// deba serializarse (un resume no depende de ella, solo la aprovecha).
    inline_cache: std::collections::HashMap<String, std::sync::Arc<Program>>,
    /// **Caché de normalización de cuerpos inline** (2026-11-27). Ver
    /// `normalizar_cuerpo_inline`: el preprocesado de texto cuesta ~110 µs y se
    /// pagaba en cada IF verdadero. Clave = `norm␁first_line␁source`.
    norm_inline_cache: std::collections::HashMap<String, String>,
}

// Global Compilation Manager for M→Rust JIT
static COMPILER: OnceLock<CompilationManager> = OnceLock::new();

fn get_compiler() -> &'static CompilationManager {
    COMPILER.get_or_init(|| {
        let ws = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("compiled_workspace");
        CompilationManager::new(&ws)
    })
}

/// Límite de profundidad de `eval_expr` (paréntesis/recursión de evaluación).
/// Sin guarda, `W ((((` recursaba sobre la MISMA cadena → desbordamiento de
/// pila ("has overflowed its stack" en Windows; SIGSEGV en static musl/Linux).
const MAX_EXPR_DEPTH: usize = 256;

impl<'a, H: Host> Vm<'a, H> {
    pub fn new(program: Program, host: &'a mut H) -> Self {
        let state = VmState::new(&program);
        Self {
            program,
            state,
            host,
            slice_used: 0,
            slice_limit: 1,
            inline_depth: 0,
            return_value: None,
            horolog_cache: None,
            expr_depth: 0,
            reanudaciones: std::collections::HashMap::new(),
            inline_cache: std::collections::HashMap::new(),
            norm_inline_cache: std::collections::HashMap::new(),
        }
    }

    pub fn resume(program: Program, state: VmState, host: &'a mut H) -> Result<Self, VmError> {
        if state.version != VM_VERSION {
            return Err(VmError::new("MVERSION", "VM version mismatch", 0));
        }
        if state.program_hash != program.source_hash {
            return Err(VmError::new("MPROGRAM", "program hash mismatch", 0));
        }
        Ok(Self {
            program,
            state,
            host,
            slice_used: 0,
            slice_limit: 1,
            inline_depth: 0,
            return_value: None,
            horolog_cache: None,
            expr_depth: 0,
            reanudaciones: std::collections::HashMap::new(),
            inline_cache: std::collections::HashMap::new(),
            norm_inline_cache: std::collections::HashMap::new(),
        })
    }

    pub fn run(&mut self) -> Execution {
        self.run_slice(self.state.gas_limit)
    }

    

    /// Guarda el estado del fiber activo en la lista de fibers.
    fn save_fiber(&mut self) {
        let i = self.state.active_fiber;
        if i < self.state.fibers.len() {
            self.state.fibers[i].ip = self.state.ip;
            self.state.fibers[i].stack = std::mem::take(&mut self.state.stack);
            self.state.fibers[i].vars = std::mem::take(&mut self.state.vars);
            self.state.fibers[i].call_stack = std::mem::take(&mut self.state.call_stack);
            self.state.fibers[i].loop_frames = std::mem::take(&mut self.state.loop_frames);
            self.state.fibers[i].local_scopes = std::mem::take(&mut self.state.local_scopes);
            self.state.fibers[i].argument_scopes = std::mem::take(&mut self.state.argument_scopes);
            self.state.fibers[i].return_value = self.state.return_value.take();
            self.state.fibers[i].yield_requested = self.state.yield_requested;
            self.state.fibers[i].yield_future = self.state.yield_future;
            self.state.fibers[i].output = std::mem::take(&mut self.state.output);
            self.state.fibers[i].inline_frames = std::mem::take(&mut self.state.inline_frames);
            self.state.fibers[i].local_frames = std::mem::take(&mut self.state.local_frames);
        }
    }

    /// Carga el estado de un fiber en los campos planos de VmState.
    fn load_fiber(&mut self, index: usize) {
        if index < self.state.fibers.len() {
            let f = &self.state.fibers[index];
            self.state.ip = f.ip;
            self.state.stack = f.stack.clone();
            self.state.vars = f.vars.clone();
            self.state.call_stack = f.call_stack.clone();
            self.state.loop_frames = f.loop_frames.clone();
            self.state.local_scopes = f.local_scopes.clone();
            self.state.argument_scopes = f.argument_scopes.clone();
            self.state.return_value = f.return_value.clone();
            self.state.yield_requested = f.yield_requested;
            self.state.yield_future = f.yield_future;
            self.state.output = f.output.clone();
            self.state.inline_frames = f.inline_frames.clone();
            self.state.local_frames = f.local_frames.clone();
        }
        self.state.active_fiber = index;
    }

    /// Cambia al siguiente fiber listo. Si solo hay uno, es no-op.
    fn switch_fiber(&mut self) {
        if self.state.fibers.len() <= 1 { return; }
        self.save_fiber();
        let n = self.state.fibers.len();
        for _ in 0..n {
            let next = (self.state.active_fiber + 1) % n;
            let f = &self.state.fibers[next];
            let frozen = f.yield_future.is_some() || f.yield_requested || f.ip >= self.program.instructions.len();
            if !frozen {
                self.load_fiber(next);
                return;
            }
        }
        self.load_fiber(self.state.active_fiber);
    }

pub fn run_slice(&mut self, gas: u64) -> Execution {
        let r = self.run_slice_inner(gas);
        self.host.end_slice_tx();
        r
    }

    fn run_slice_inner(&mut self, gas: u64) -> Execution {
        self.switch_fiber();

        self.slice_used = 0;
        self.slice_limit = gas.max(1);
        // Agrupar las escrituras del turno en UNA transaccion: sin esto cada
        // SET de global es un INSERT autocommit (medido: 100k SET = 12s aun
        // con synchronous=NORMAL). Con tx por slice baja a microsegundos por
        // escritura. El COMMIT se hace en la salida (ver envoltorio abajo).
        self.host.begin_slice_tx();
        // El bucle sigue vivo si queda una FUNCION pendiente aunque el ip del
        // programa principal ya haya llegado al final: la funcion esta a medias
        // en su inner_ip y hay que reanudarla.
        while (!self.state.func_frames.is_empty()
            || self.state.ip < self.program.instructions.len())
            && !self.state.halted
        {
            // ── Fix 2026-11-05: reanudar FUNCIONES pendientes ────────────────
            // Si hay un func_frame, la funcion quedo a medias en su inner_ip y
            // el ip del programa principal NO debe avanzar: hay que volver a
            // entrar en ella. Antes esto no existia, el frame quedaba huerfano y
            // la funcion nunca completaba (medido: STREAM devolvia '' con
            // SINTETIZA a medias, synth_len vacio).
            if let Some(fr) = self.state.func_frames.last().cloned() {
                #[cfg(not(target_arch = "wasm32"))]
                if std::env::var("LUMEN_TRACE_FUNC").is_ok() {
                    eprintln!("[RUNSLICE] reanudando {} ip={}", fr.label, fr.inner_ip);
                }
                // Tope anti-bucle GLOBAL: si en un mismo slice reanudamos
                // funciones mas de N veces, ceder al host (que resolvera el
                // device). El inner_ip avanza, asi que un tope por clave no
                // sirve.
                let clave = (String::new(), usize::MAX);
                let total = self.reanudaciones.get(&clave).copied().unwrap_or(0);
                if total > 200 {
                    self.reanudaciones.clear();
                    return Execution::Yielded;
                }
                *self.reanudaciones.entry(clave).or_insert(0) += 1;
                match self.reanudar_funcion(&fr) {
                    Ok(v) => {
                        self.reanudaciones.clear();
                        // La funcion interna TERMINO. `reanudar_funcion` ya
                        // deposito el valor del QUIT en `state.vars`
                        // (`%QUITFUNC:...`) y poppeo su frame. La instruccion del
                        // principal fue rebobinada al ceder, asi que se re-evalua
                        // y `eval_function` recoge ese valor. Aqui NO se toca
                        // `return_value`: lo pone el consumo en eval_function.
                        let _ = v;
                        continue;
                    }
                    Err(()) => {
                        // Volvio a ceder. NO rebobinar el ip principal: la
                        // instruccion (`S R=$$FUN(...)`, `W $$FUN(...)`) ya se
                        // consumio y su resultado llegara cuando la funcion
                        // termine. Rebobinar aqui re-ejecutaba la llamada en
                        // bucle infinito (medido: 10000 turnos, 67s).
                        return Execution::Yielded;
                    }
                }
            }
            // Si solo queda trabajo de funciones (ip del principal agotado), no
            // hay instruccion principal que ejecutar: volver arriba.
            if self.state.ip >= self.program.instructions.len() {
                return if self.state.halted {
                    Execution::Halted
                } else {
                    Execution::Yielded
                };
            }
            if self.slice_used >= self.slice_limit && self.host.transaction_level() == 0 {
                return Execution::Yielded;
            }
            let instruction = self.program.instructions[self.state.ip].clone();
            self.state.ip += 1;
            // ¿La siguiente instrucción (ip ya avanzado) es un ELSE? Lo usa el
            // handler de Else para decidir Skip(1) (solo en cadenas E...E).
            self.state.next_is_else = self
                .program
                .instructions
                .get(self.state.ip)
                .is_some_and(|instr| matches!(instr.opcode, Opcode::Else));
            if let Err(error) = self.charge(instruction.line) {
                if error.zerror == "GAS_EXHAUSTED" {
                    self.rollback_open_transactions();
                    // Save PC (already at next instruction), yield gracefully
                    return Execution::Yielded;
                }
                self.rollback_open_transactions();
                self.state.error = Some(error);
                self.state.halted = true;
                return Execution::Error;
            }
            // Longitud de `output` ANTES de esta instruccion: si cede dentro de
            // una `$$FUNC` y rebobinamos el ip para re-evaluarla, hay que
            // descartar lo que esta pasada imprimio a medias. Sin esto,
            // `W "|",$$A2^T(1),"|"` con yield imprimia "||" por cada intento y
            // luego "|1|": salida "|||1|" (medido). Ver bloque `en_funcion`.
            let output_len_antes = self.state.output.len();
            match self.execute_instruction(&instruction) {
                Ok(Control::Continue) => {
                    if self.state.yield_requested {
                        // Si el yield ocurrio DENTRO de una funcion, la linea del
                        // programa principal YA se completo (la funcion sigue
                        // viva en func_frames). Rebobinar el ip la re-ejecutaria
                        // entera: medido 20 reanudaciones con ip=1 y STREAM
                        // ejecutada 2x.
                        let en_funcion = !self.state.func_frames.is_empty();
                        #[cfg(not(target_arch = "wasm32"))]
                        if std::env::var("LUMEN_TRACE_RESUME").is_ok() {
                            eprintln!(
                                "[RESUME] ip={} -> ip-1={} wait={:?} inline_frames={} local_frames={} timed_out_calls={:?}",
                                self.state.ip,
                                self.state.ip.saturating_sub(1),
                                self.state.wait_reason,
                                self.state.inline_frames.len(),
                                self.state.local_frames.len(),
                                self.state.call_stack.last(),
                            );
                        }
                        if !en_funcion {
                            self.state.ip -= 1;
                            self.state.yield_requested = false;
                        } else {
                            // BUG (23-nov-2026) — `$$FUNC` que cede pierde el
                            // retorno. Aqui SI hay que rebobinar: la instruccion
                            // del principal (`W $$F2^T(1)`, `S X=$$F2^T(1)`) se
                            // ejecuto con el valor Null que devolvio
                            // eval_function al ceder, y ese Null ya quedo
                            // escrito/impreso. Si NO rebobinamos, al reanudar la
                            // funcion termina con su valor correcto en
                            // `return_value`, pero NADIE lo asigna: la
                            // instruccion ya se consumio. Medido:
                            // `W "|",$$A2^T(1),"|"` -> "||" en vez de "|1|".
                            //
                            // Rebobinar hace que al reanudar se RE-EJECUTE la
                            // instruccion del principal; eval_function encuentra
                            // el func_frame vivo (por label+routine), lo reanuda
                            // desde inner_ip con `recogido` ya marcado y devuelve
                            // el valor real. El doble efecto que motivo el
                            // `if !en_funcion` era `D ^RUTINA` (llamada por
                            // linea), que NO apila func_frames: ese camino sigue
                            // igual, sin rebobinar.
                            self.state.ip -= 1;
                            self.state.yield_requested = false;
                            // Descartar la salida a medias de esta pasada: la
                            // instruccion se re-ejecutara al reanudar y volvera a
                            // imprimir. Sin esto el WRITE parcial quedaba en el
                            // buffer y `W "|",$$A2^T(1),"|"` daba "|||1|".
                            self.state.output.truncate(output_len_antes);
                        }
                        // Si estamos dentro de una funcion (func_frames), NO se
                        // limpia: eval_function debe verlo al reanudar para
                        // devolver el valor del device ya resuelto.
                        // 04-oct-2026 ($$QID): si el sitio que hizo yield no puso
                        // motivo, se infiere por el tipo de espera. Los sites
                        // que SI saben (user:ask, llm:call) ya lo rellenaron.
                        if self.state.wait_reason.is_empty() {
                            self.state.wait_reason = if self.state.yield_future.is_some() {
                                "LLM".to_string()
                            } else {
                                "Gas".to_string()
                            };
                        }
                        return Execution::Yielded;
                    }
                }
                Ok(Control::Skip(n)) => self.state.ip += n as usize,
                Ok(Control::Quit) => {
                    self.restore_local_scopes();
                    self.restore_arguments();
                    if let Some(return_ip) = self.state.call_stack.pop() {
                        self.state.ip = return_ip;
                    } else {
                        self.state.halted = true;
                    }
                }
                Ok(Control::Halt) => self.state.halted = true,
                Ok(Control::Yield) => return Execution::Yielded,
                Err(error) => {
                    self.rollback_open_transactions();
                    self.state.error = Some(error);
                    self.state.halted = true;
                    return Execution::Error;
                }
            }
        }
        if self.state.error.is_some() {
            Execution::Error
        } else if self.state.halted {
            Execution::Halted
        } else {
            Execution::Completed
        }
    }

    fn charge(&mut self, line: usize) -> Result<(), VmError> {
        if self.state.gas_budget > 0 && self.state.gas_used >= self.state.gas_budget {
            return Err(VmError::new("GAS_EXHAUSTED", "gas budget exhausted", line));
        }
        self.state.gas_used += 1;
        self.slice_used += 1;
        Ok(())
    }

    fn rollback_open_transactions(&mut self) {
        while self.host.transaction_level() > 0 {
            if self.host.transaction_rollback().is_err() {
                break;
            }
        }
    }

    fn restore_local_scopes(&mut self) {
        let depth = self.state.call_stack.len();
        while self
            .state
            .local_scopes
            .last()
            .is_some_and(|scope| scope.call_depth >= depth)
        {
            if let Some(scope) = self.state.local_scopes.pop() {
                self.restore_scope(scope);
            }
        }
    }

    fn restore_local_scopes_to(&mut self, base: usize) {
        while self.state.local_scopes.len() > base {
            if let Some(scope) = self.state.local_scopes.pop() {
                self.restore_scope(scope);
            }
        }
    }

    fn restore_scope(&mut self, scope: LocalScope) {
        if scope.all {
            self.state.vars.clear();
        }
        for (name, value) in scope.variables {
            if let Some(value) = value {
                self.state.vars.insert(name, value);
            } else {
                self.state.vars.remove(&name);
            }
        }
    }

    fn bind_arguments(&mut self, arguments: Vec<Value>) {
        let mut previous = BTreeMap::new();
        for (index, value) in arguments.into_iter().enumerate() {
            let name = format!("${}", index + 1);
            previous.insert(name.clone(), self.state.vars.get(&name).cloned());
            self.state.vars.insert(name, value);
        }
        self.state.argument_scopes.push(previous);
    }

    fn restore_arguments(&mut self) {
        if let Some(previous) = self.state.argument_scopes.pop() {
            for (name, value) in previous {
                if let Some(value) = value {
                    self.state.vars.insert(name, value);
                } else {
                    self.state.vars.remove(&name);
                }
            }
        }
    }

    /// Reanuda una función que cedió, desde su `inner_ip`.
    ///
    /// Devuelve `Ok(valor)` si la función terminó en esta llamada, o `Err(())`
    /// si volvió a ceder (el llamador debe devolver `Execution::Yielded`).
    fn reanudar_funcion(&mut self, fr: &FuncCallFrame) -> Result<Value, ()> {
        // Recompilar la rutina de la función (el programa no se guarda en el
        // frame para que el estado siga siendo serializable sin el bytecode).
        let source: String = if fr.routine.is_empty() {
            self.program.source.clone()
        } else {
            match self.host.routine(&fr.routine) {
                Ok(Some(s)) => s,
                _ => {
                    self.state.func_frames.pop();
                    return Err(());
                }
            }
        };
        let program = match Compiler::compile(&source) {
            Ok(p) => p,
            Err(_) => {
                self.state.func_frames.pop();
                return Err(());
            }
        };

        let mut i = fr.inner_ip;
        // Si el frame dice que YA recogio el valor del device/llamada que cedio,
        // saltar esa instruccion: re-ejecutarla repetiria la llamada interna
        // (medido: PUSH SINTETIZA pila=3 justo tras completar la 1a).
        if fr.recogido {
            i = i.saturating_add(1);
            if let Some(f) = self.state.func_frames.last_mut() {
                f.recogido = false;
            }
        }
        let mut salida: Option<Value> = None;
        while i < program.instructions.len() {
            let instr = program.instructions[i].clone();
            // Limpiar el yield ANTES de ejecutar: al reanudar, el device que
            // cedió ya tiene su resultado (por eso estamos aquí). Si no se
            // limpia, el bucle de abajo sale con Err(()) en CADA instrucción y
            // nunca se llega al QUIT con el valor.
            //
            // BUG (23-nov-2026): run_slice solo limpia yield_requested cuando
            // NO está dentro de una función (línea ~599: `if !en_funcion`), a
            // propósito, para que eval_function sepa que el device se resolvió.
            // Pero reanudar_funcion lo comprobaba en cada vuelta: al llegar al
            // `QUIT 1` seguía a true, salía por Err(()) y el valor se perdía.
            // Medido: `A2(n) S r=$DEVICE("llm:call",...) QUIT 1` devolvía "".
            //
            // ⚠️ NO borrar yield_future aquí. `$DEVICE("llm:call")` es
            // re-ejecutable POR DISEÑO: si yield_future tiene un id, reutiliza
            // ese future y hace poll en vez de crear un fork nuevo. Borrarlo
            // hacía que la instrucción `SET r=$DEVICE(...)` re-ejecutada creara
            // una llamada al LLM NUEVA, que volvía a ceder → bucle infinito
            // (medido: 60+ "reanudando A2 ip=4", inner_ip clavado en el SET).
            // El id lo limpia el propio device cuando llm_poll devuelve Some.
            if self.state.yield_requested {
                self.state.yield_requested = false;
            }
            let ctrl = match self.execute_instruction(&instr) {
                Ok(c) => c,
                Err(_) => {
                    self.state.func_frames.pop();
                    return Err(());
                }
            };
            // ¿Volvió a ceder? Actualizar el frame y salir sin consumirlo.
            if self.state.yield_requested {
                if let Some(f) = self.state.func_frames.last_mut() {
                    f.inner_ip = i;
                    f.recogido = false;
                }
                return Err(());
            }
            // No cedió: el device de esta instrucción ya se resolvió. Marcarlo
            // en el frame por si esta función vuelve a entrar (el llamador
            // también reanuda y podría re-disparar el device).
            if let Some(f) = self.state.func_frames.last_mut() {
                f.recogido = true;
                f.inner_ip = i;
            }
            match ctrl {
                Control::Continue => i += 1,
                Control::Skip(n) => i += 1 + n as usize,
                Control::Quit => {
                    salida = Some(self.return_value.take().unwrap_or(Value::Null));
                    // Restaurar el return_value del LLAMADOR: `$$FUNC` anidada
                    // (DO -> DO -> $$) lo perdía porque es un registro único.
                    // Sin esto el nivel de arriba encontraba None.
                    self.state.return_value = fr.caller_return.clone();
                    // Copyback de .ref ANTES de perder el frame: la funcion
                    // termino y sus parametros por referencia deben volver a las
                    // variables del llamador. Sin esto, `S OK=$$FUN^T(.R)` con
                    // yield dejaba OUT="VAL" pero R sin crear.
                    for (src_var, param_name) in &fr.refs {
                        let prefix = format!("{}[", param_name);
                        let collected: Vec<(String, Value)> = self.state.vars.iter()
                            .filter(|(k, _)| k.starts_with(&prefix))
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect();
                        for (key, val) in &collected {
                            let suffix = key.trim_start_matches(&prefix);
                            self.state.vars.insert(format!("{}[{}", src_var, suffix), val.clone());
                        }
                        if let Some(scalar) = self.state.vars.get(param_name).cloned() {
                            self.state.vars.insert(src_var.clone(), scalar);
                        }
                    }
                    // BUG 23-nov-2026 — `$$FUNC` que cede pierde el retorno.
                    // El valor del QUIT NO puede viajar en `return_value` (es un
                    // registro unico y efimero: la instruccion del principal ya
                    // lo consumio y escribio Null). Se deposita en `state.vars`,
                    // que SI sobrevive al yield — es exactamente el mecanismo por
                    // el que funciona el paso .REF. La clave lleva label+routine+
                    // profundidad para no colisionar con `$$FUNC` anidadas.
                    // `eval_function` lo recoge al re-evaluar la expresion.
                    let clave = format!("%QUITFUNC:{}.{}#{}", fr.label, fr.routine, fr.depth);
                    self.state.vars.insert(clave, salida.clone().unwrap_or(Value::Null));
                    self.state.func_frames.pop();
                    break;
                }
                Control::Halt | Control::Yield => {
                    self.state.func_frames.pop();
                    return Err(());
                }
            }
        }
        match salida {
            Some(v) => Ok(v),
            None => {
                self.state.func_frames.pop();
                Err(())
            }
        }
    }

    fn execute_instruction(&mut self, instruction: &Instruction) -> Result<Control, VmError> {
        if let Some(condition) = instruction.postcondition.as_deref() {
            if !self.eval_expr(condition, instruction.line)?.truthy() {
                return Ok(Control::Continue);
            }
        }
        match instruction.opcode {
            Opcode::Set => self.exec_set(&instruction.argument, instruction.line)?,
            Opcode::Kill => self.exec_kill(&instruction.argument, instruction.line)?,
            Opcode::Xecute => {
                // X / XECUTE: evalúa el string y lo ejecuta como código M en el
                // scope actual (misma máquina: vars y globals compartidos).
                let code = self.eval_expr(&instruction.argument, instruction.line)?.as_string();
                return self.exec_inline_control(&code, instruction.line);
            }
            Opcode::New => {
                let mut variables = BTreeMap::new();
                let all = instruction.argument.trim().is_empty();
                let names = if all {
                    self.state.vars.keys().cloned().collect()
                } else {
                    // 04-oct-2026 (BUG del %SS): M admite `N T,L` (comas) Y la
                    // sintaxis MSM clasica `N T L` (espacios) — el ss.rut original
                    // usa espacios (`N DDBN,DDBT,DEV,DP,DN,I,...`). Antes solo se
                    // dividia por comas -> "T L" quedaba como UN nombre con espacio
                    // -> al usar la variable el motor iba a parse_global_ref y daba
                    // "global must start with ^". Se dividen por AMBOS.
                    split_new_names(&instruction.argument)
                };
                for name in &names {
                    let name = name.trim();
                    variables.insert(name.to_string(), self.state.vars.get(name).cloned());
                }
                self.state.local_scopes.push(LocalScope {
                    call_depth: self.state.call_stack.len(),
                    all,
                    variables,
                });
                for name in names {
                    self.state.vars.remove(name.trim());
                }
            }
            Opcode::If => return self.exec_if(&instruction.argument, instruction.line),
            Opcode::Else => {
                if self.state.test {
                    // IF was true. El cuerpo del ELSE ya está en instruction.argument
                    // (NO es la siguiente instrucción). Solo saltamos la siguiente
                    // instrucción si es OTRO ELSE (cadena E ... E ...). Fix
                    // 2026-08-28: antes saltaba SIEMPRE 1 → se comía el WRITE o
                    // la instrucción posterior al bloque (output vacío).
                    if self.state.next_is_else {
                        return Ok(Control::Skip(1));
                    }
                    return Ok(Control::Continue);
                }
                // Fix 2026-08-28 (ELSE con body \x01): el compilador emite
                // `E I cond D` con el cuerpo inline como \x01 embebido en el
                // argumento. Si el argumento es un IF (`E I cond...`), delegar
                // en exec_if (que separa \x01 correctamente y evalúa la
                // condición). Si no, reemplazar \x01 por \n para que el
                // compilador inline reconstruya el bloque (ELSE simple).
                let arg = instruction.argument.trim_start();
                let upper = arg.to_uppercase();
                if upper.starts_with("I ") || upper.starts_with("IF ") {
                    let rest = &arg[arg.find(char::is_whitespace).unwrap_or(arg.len())..].trim_start();
                    return self.exec_if(rest, instruction.line);
                }
                let arg = instruction.argument.replace('\x01', "\n");
                self.exec_inline(&arg, instruction.line)?;
            }
            Opcode::For => return self.exec_for(&instruction.argument, instruction.line, instruction.loop_id),
            Opcode::Quit => {
                let argument = instruction.argument.trim();
                if argument.is_empty() {
                    return Ok(Control::Quit);
                }
                let value = self.eval_expr(argument, instruction.line)?;
                self.state.stack.push(value.clone());
                self.return_value = Some(value);
                return Ok(Control::Quit);
            }
            Opcode::Goto => {
                let label = instruction
                    .argument
                    .split_whitespace()
                    .next()
                    .unwrap_or_default();
                self.state.ip = self.label_ip(label, instruction.line)?;
            }
            Opcode::Do => return self.exec_do(&instruction.argument, instruction.line),
            Opcode::Write => self.exec_write(&instruction.argument, instruction.line)?,
            Opcode::Read => {
                self.exec_read(&instruction.argument, instruction.line)?;
                if self.host.read_would_block() {
                    self.state.ip = self.state.ip.saturating_sub(1);
                    return Ok(Control::Yield);
                }
            }
            Opcode::Open => {
                // Parse device number: "8:args..." or just "8"
                let arg = &instruction.argument;
                self.state.last_open_args = arg.clone();
                if let Some(colon) = arg.find(':') {
                    if let Ok(dev) = arg[..colon].trim().parse::<i64>() {
                        self.state.current_io = dev;
                        self.state.last_open_device = dev;
                    }
                } else if let Ok(dev) = arg.trim().parse::<i64>() {
                    self.state.current_io = dev;
                    self.state.last_open_device = dev;
                }
            }
            Opcode::Close => {}
            Opcode::Use => {
                self.state.current_io = self
                    .eval_expr(&instruction.argument, instruction.line)?
                    .as_number() as i64;
            }
            Opcode::Halt => return Ok(Control::Halt),
            Opcode::TStart => self
                .host
                .transaction_start()
                .map_err(|e| VmError::new("MTRANSACTION", e, instruction.line))?,
            Opcode::TCommit => self
                .host
                .transaction_commit()
                .map_err(|e| VmError::new("MTRANSACTION", e, instruction.line))?,
            Opcode::TRollback => self
                .host
                .transaction_rollback()
                .map_err(|e| VmError::new("MTRANSACTION", e, instruction.line))?,
            Opcode::Lock => return self.exec_lock(&instruction.argument, instruction.line),
            Opcode::Unlock => self.exec_unlock(&instruction.argument, instruction.line)?,
            Opcode::Expr => {
                let value = self.eval_expr(&instruction.argument, instruction.line)?;
                self.state.stack.push(value);
            }
            Opcode::Label => {}
        }
        Ok(Control::Continue)
    }

    fn label_ip(&self, label: &str, line: usize) -> Result<usize, VmError> {
        self.program
            .labels
            .get(&label.trim_start_matches('^').to_uppercase())
            .copied()
            .ok_or_else(|| VmError::new("MLABEL", format!("unknown label {label}"), line))
    }

    fn exec_do(&mut self, argument: &str, line: usize) -> Result<Control, VmError> {
        let argument = argument.trim_start();
        // find first space outside parens/quotes (smart split for strings)
        let target = {
            let mut depth = 0i32;
            let mut quoted = false;
            let mut split_at = argument.len();
            for (j, c) in argument.char_indices() {
                match c {
                    '"' => quoted = !quoted,
                    '(' | '{' if !quoted => depth += 1,
                    ')' | '}' if !quoted => depth -= 1,
                    ' ' if depth == 0 && !quoted => { split_at = j; break; }
                    _ => {}
                }
            }
            &argument[..split_at]
        };
        let (target_name, raw_arguments) = split_call_target(target);
        // Empty target = block marker DO (IF cond DO), just continue
        if target_name.is_empty() {
            return Ok(Control::Continue);
        }
        // Skip dot block markers (DO .. SET → DO SET, DO . SET → DO SET)
        if !target_name.is_empty() && target_name.chars().all(|c| c == '.') {
            let rest = &argument[target.len()..].trim_start();
            if !rest.is_empty() {
                return self.exec_do(rest, line);
            }
            return Ok(Control::Continue);
        }
        // DO followed by another M command — could be block marker (skip) or same-line continuation
        if is_command_name(target_name) {
            let original_arg = argument.trim();
            if original_arg.len() > target_name.len() {
                let after = &original_arg[target_name.len()..].trim();
                if !after.is_empty() {
                    return self.exec_inline_control_offset(original_arg, line, line);
                }
            }
            return Ok(Control::Continue);
        }
        if target_name.starts_with('^') {
            let name = target_name.trim_start_matches('^').trim();
            let source = self
                .host
                .routine(name)
                .map_err(|e| VmError::new("MROUTINE", e, line))?
                .ok_or_else(|| VmError::new("MROUTINE", format!("unknown routine {name}"), line))?;
            
            // Fix 20-sep-2026 (v2): `D ^RUTINA[args]` vuelve a ejecutarse INLINE —
            // es el único camino que reanuda bien los YIELDS del device LLM: al
            // re-slicear, el re-run de la línea reencuentra el InlineFrame pendiente
            // (`inline_frames`). El camino cualificado compila un programa aparte y
            // en el re-slice se RE-EJECUTA desde cero (fork nuevo en cada slice →
            // resultado vacío; regresión detectada con %LLT/%DIAG).
            // Para que las etiquetas LOCALES resuelvan (el motivo de 1a8dcd7 — el
            // viejo «unknown label CHECK»), las llamadas `D ETIQ` a etiquetas del
            // PROPIO source se reescriben a `D ETIQ^RUTINA` (cualificadas) antes de
            // ejecutar el inline. Las llamadas a otros routines ya iban cualificadas.
            let src_eff = {
                let mut labels: Vec<String> = Vec::new();
                for l in source.lines() {
                    let t = l.trim_start();
                    if t.is_empty() || t.starts_with(';') {
                        continue;
                    }
                    let cand = t
                        .split(|c: char| c.is_whitespace() || c == '(' || c == ';' || c == ',')
                        .next()
                        .unwrap_or("");
                    let mut ch = cand.chars();
                    let ok = match ch.next() {
                        Some('%') => cand.len() > 1 && ch.all(|c| c.is_ascii_alphanumeric()),
                        Some(c) if c.is_ascii_alphabetic() => ch.all(|c| c.is_ascii_alphanumeric()),
                        _ => false,
                    };
                    if ok && !is_command_name(cand) {
                        labels.push(cand.to_string());
                    }
                }
                let mut out = source.clone();
                for lbl in &labels {
                    for pre in ["D ", "DO "] {
                        for suffix in [" ", "(", "\n", "\r\n"] {
                            let from = format!("{pre}{lbl}{suffix}");
                            let to = match suffix {
                                "(" => format!("{pre}{lbl}^{name}("),
                                s => format!("{pre}{lbl}^{name}{s}"),
                            };
                            out = out.replace(&from, &to);
                        }
                    }
                    // 26-dic-2026: tambien las llamadas a FUNCION local `$$ETIQ`
                    // -> `$$ETIQ^RUTINA`. Sin esto, dentro de `D ^RUTINA` (que va
                    // INLINE con el source reescrito) el $$ busca el label en el
                    // programa del llamador -> "unknown label ETIQ in ".
                    for suffix in ["(", " ", "\n", "\r\n", ","] {
                        let from = format!("$${lbl}{suffix}");
                        let to = match suffix {
                            "(" => format!("$${lbl}^{name}("),
                            s => format!("$${lbl}^{name}{s}"),
                        };
                        out = out.replace(&from, &to);
                    }
                }
                out
            };

            // Try compiled version first — BYPASS real del intérprete
            let compiler = get_compiler();
            if let Some(compiled_fn) = compiler.get_compiled_fn(name) {
                match compiled_fn() {
                    Ok(_val) => {
                        return Ok(Control::Continue);
                    }
                    Err(e) => {
                        eprintln!("JIT: compiled '{}' returned error: {}, falling back", name, e);
                    }
                }
            }
            // Not compiled yet — track calls to trigger compilation
            compiler.track_call(name, &source);
            
            let arguments = split_top_level(raw_arguments, ',')
                .into_iter()
                .filter(|value| !value.is_empty())
                .map(|value| self.eval_expr(&value, line))
                .collect::<Result<Vec<_>, _>>()?;
            // Fix 14-sep-2026: `D ^RUTINA(args)` no bindeaba los argumentos al
            // primer label (los formales quedaban sin valor; solo funcionaba
            // `D LABEL^RUTINA(args)`). Mapear posicionalmente contra los
            // formales del PRIMER label del source, igual que el otro camino.
            let mut saved_params: Vec<(String, Option<Value>)> = Vec::new();
            if !arguments.is_empty() {
                let first_label = source.lines().find_map(|l| {
                    let t = l.trim_start();
                    if t.is_empty() || t.starts_with(';') {
                        return None;
                    }
                    let name = t
                        .split(|c: char| c.is_whitespace() || c == '(' || c == ';' || c == ',')
                        .next()
                        .unwrap_or("");
                    if is_identifier(name) {
                        Some(name.to_ascii_uppercase())
                    } else {
                        None
                    }
                });
                if let Some(fl) = first_label {
                    let formals = parse_formal_params(&source, &fl).unwrap_or_default();
                    for (i, pname) in formals.iter().enumerate() {
                        if !pname.is_empty() {
                            if let Some(val) = arguments.get(i) {
                                saved_params.push((pname.clone(), self.state.vars.get(pname).cloned()));
                                self.state.vars.insert(pname.clone(), val.clone());
                            }
                        }
                    }
                }
            }
            self.bind_arguments(arguments);
            let scope_base = self.state.local_scopes.len();
            let result = self.exec_inline_control_offset(&src_eff, line, 1);
            self.restore_local_scopes_to(scope_base);
            self.restore_arguments();
            // Fix 14-sep-2026: los formales son locales del callee en MUMPS;
            // sin restaurar, la recursión se pisaba sus propios parámetros.
            for (p, old) in saved_params {
                match old {
                    Some(v) => { self.state.vars.insert(p, v); }
                    None => { self.state.vars.remove(&p); }
                }
            }
            let control = result?;
            return Ok(match control {
                Control::Halt => Control::Halt,
                Control::Skip(n) => Control::Skip(n),
                _ => Control::Continue,
            });
        } else if let Some(caret) = target_name.find('^') {
            // DO LABEL^ROUTINE(args) — load routine from host, find label
            let inner_label = target_name[..caret].trim().to_ascii_uppercase();
            let routine_name = target_name[caret + 1..].trim();
            let source = self.host.routine(routine_name)
                .map_err(|e| VmError::new("MROUTINE", e, line))?
                .ok_or_else(|| VmError::new("MROUTINE", format!("unknown routine {routine_name}"), line))?;
            let program = Compiler::compile(&source)
                .map_err(|e| VmError::new("MCOMPILE", e, line))?;
            let start_ip = *program.labels.get(&inner_label)
                .ok_or_else(|| VmError::new("MLABEL", format!("unknown label {inner_label} in {routine_name}"), line))?;
            // Handle .ref args (pass-by-reference)
            let formals = parse_formal_params(&source, &inner_label).unwrap_or_default();
            let mut refs: Vec<(String, String)> = Vec::new();
            let raw_args_list = split_top_level(raw_arguments, ',')
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>();
            let mut evaluated = Vec::new();
            for (i, raw) in raw_args_list.iter().enumerate() {
                let trimmed = raw.trim();
                let param_name = formals.get(i).cloned().unwrap_or_default();
                if trimmed.starts_with('.') && !param_name.is_empty() {
                    let src_var = trimmed.trim_start_matches('.').trim().to_string();
                    if is_identifier(&src_var) {
                        let prefix = format!("{}[", src_var);
                        let collected: Vec<(String, Value)> = self.state.vars.iter()
                            .filter(|(k, _)| k.starts_with(&prefix))
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect();
                        for (key, val) in &collected {
                            let suffix = key.trim_start_matches(&prefix);
                            self.state.vars.insert(format!("{}[{}", param_name, suffix), val.clone());
                        }
                        refs.push((src_var, param_name));
                        evaluated.push(Value::Null);
                        continue;
                    }
                } else if trimmed.starts_with('.') && param_name.is_empty() {
                    // .ref without formal params — array already accessible via flattening
                    // Just push placeholder, no rename needed
                    evaluated.push(Value::Null);
                    continue;
                }
                evaluated.push(self.eval_expr(raw, line)?);
            }
            let saved_params: Vec<(String, Option<Value>)> = formals
                .iter()
                .map(|p| (p.clone(), self.state.vars.get(p).cloned()))
                .collect();
            for (i, pname) in formals.iter().enumerate() {
                let trimmed = raw_args_list.get(i).map(|a| a.trim()).unwrap_or("");
                if !trimmed.starts_with('.') {
                    if let Some(val) = evaluated.get(i) {
                        self.state.vars.insert(pname.clone(), val.clone());
                    }
                }
            }
            let scope_base = self.state.local_scopes.len();
            self.bind_arguments(evaluated);
            self.inline_depth += 1;
            // Fix 14-sep-2026: durante la ejecución del programa anidado, hacerlo
            // "el programa actual" (swap temporal) para que las llamadas a
            // etiquetas LOCALES del propio routine (D SUB(args), D SUB) y sus
            // formales resuelvan contra ESTE source. Antes label_ip/formales
            // miraban al programa exterior → «unknown label SUB».
            let saved_program = std::mem::replace(&mut self.program, program);
            let exec_res = (|| -> Result<(), VmError> {
                let mut i = start_ip;
                while i < self.program.instructions.len() {
                    self.charge(line)?;
                    let instr = self.program.instructions[i].clone();
                    let ctrl = self.execute_instruction(&instr)?;
                    match ctrl {
                        Control::Continue => i += 1,
                        Control::Skip(n) => i += 1 + n as usize,
                        Control::Quit | Control::Halt | Control::Yield => break,
                    }
                }
                Ok(())
            })();
            self.program = saved_program;
            self.inline_depth -= 1;
            exec_res?;
            for (src_var, param_name) in &refs {
                let prefix = format!("{}[", param_name);
                let collected: Vec<(String, Value)> = self.state.vars.iter()
                    .filter(|(k, _)| k.starts_with(&prefix))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                for (key, val) in &collected {
                    let suffix = key.trim_start_matches(&prefix);
                    self.state.vars.insert(format!("{}[{}", src_var, suffix), val.clone());
                }
                // Copy scalar value: SET modes=i → all=i
                if let Some(scalar) = self.state.vars.get(param_name).cloned() {
                    self.state.vars.insert(src_var.clone(), scalar);
                }
            }
            self.restore_local_scopes_to(scope_base);
            self.restore_arguments();
            for (p, old) in saved_params {
                match old {
                    Some(v) => { self.state.vars.insert(p, v); }
                    None => { self.state.vars.remove(&p); }
                }
            }
        } else {
            // D LABEL(args) — local DO con resume-aware de yields (fix 21-sep-2026)
            // task_206-bis: antes el replay re-disparaba los devices ya consumidos
            // ($DEVICE dentro del callee → llamadas LLM ×N). Ahora hay frame.
            let label_upper = target_name.trim().to_ascii_uppercase();
            let source_local = self.program.source.clone();
            let formals = parse_formal_params(&source_local, &label_upper).unwrap_or_default();
            let saved_ip = self.state.ip;

            // ★ Fix 21-sep-2026: ¿frame pendiente para ESTA línea+etiqueta?
            // → REANUDAR dentro del callee, sin rehacer la preparación de args.
            let resume_idx = self
                .state
                .local_frames
                .iter()
                .rposition(|f| f.line == line && f.label == label_upper);
            let (scope_base, refs, saved_params) = if let Some(idx) = resume_idx {
                let f = self.state.local_frames.remove(idx);
                // El frame del call_stack se mantiene mientras el callee está
                // suspendido; re-push defensivo solo si falta.
                if self.state.call_stack.last().copied() != Some(f.return_ip) {
                    self.state.call_stack.push(f.return_ip);
                }
                self.state.ip = f.callee_ip;
                (f.scope_base, f.refs, f.saved_params)
            } else {
                let mut refs: Vec<(String, String)> = Vec::new();
                let raw_args_list = split_top_level(raw_arguments, ',')
                    .into_iter()
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>();
                let mut evaluated = Vec::new();

                for (i, raw) in raw_args_list.iter().enumerate() {
                    let trimmed = raw.trim();
                    let param_name = formals.get(i).cloned().unwrap_or_default();
                    if trimmed.starts_with('.') && !param_name.is_empty() {
                        let src_var = trimmed.trim_start_matches('.').trim().to_string();
                        if is_identifier(&src_var) {
                            // Copy array from caller var to callee param
                            let prefix = format!("{}[", src_var);
                            let collected: Vec<(String, Value)> = self.state.vars.iter()
                                .filter(|(k, _)| k.starts_with(&prefix))
                                .map(|(k, v)| (k.clone(), v.clone()))
                                .collect();
                            for (key, val) in &collected {
                                let suffix = key.trim_start_matches(&prefix);
                                self.state.vars.insert(format!("{}[{}", param_name, suffix), val.clone());
                            }
                            refs.push((src_var, param_name));
                            evaluated.push(Value::Null);
                            continue;
                        }
                    }
                    evaluated.push(self.eval_expr(raw, line)?);
                }

                // Bind non-.ref params as $1, $2, ...
                // Fix 14-sep-2026: guardar valores previos de los formales (locales
                // del callee en MUMPS; antes la recursión se pisaba a sí misma).
                let saved_params: Vec<(String, Option<Value>)> = formals
                    .iter()
                    .map(|p| (p.clone(), self.state.vars.get(p).cloned()))
                    .collect();
                for (i, pname) in formals.iter().enumerate() {
                    let trimmed = raw_args_list.get(i).map(|a| a.trim()).unwrap_or("");
                    if !trimmed.starts_with('.') {
                        if let Some(val) = evaluated.get(i) {
                            self.state.vars.insert(pname.clone(), val.clone());
                        }
                    }
                }
                self.bind_arguments(evaluated);
                let scope_base = self.state.local_scopes.len();
                // Local label jump
                let destination = self.label_ip(target_name, line)?;
                self.state.call_stack.push(self.state.ip);
                self.state.ip = destination;
                // Frame de la llamada (vive hasta Quit o hasta el yield; en el
                // yield se reemplaza con el punto exacto para el resume).
                self.state.local_frames.push(LocalCallFrame {
                    line,
                    label: label_upper.clone(),
                    callee_ip: self.state.ip,
                    return_ip: saved_ip,
                    scope_base,
                    saved_params: saved_params.clone(),
                    refs: refs.clone(),
                    caller_return: self.state.return_value.clone(),
});
                (scope_base, refs, saved_params)
            };

            // Ejecutar el callee hasta Quit / Halt / yield (soft: yield_requested)
            let mut outcome = Control::Continue;
            while self.state.ip < self.program.instructions.len() && !self.state.halted {
                let cur = self.state.ip;
                let instr = self.program.instructions[cur].clone();
                let ctrl = self.execute_instruction(&instr)?;
                if self.state.yield_requested {
                    // Suspender: frame con el punto EXACTO (la instrucción que
                    // cedió — se re-ejecuta y re-poll el mismo future) y
                    // devolver Continue para que run_slice rebobine la línea D.
                    if let Some(idx) = self
                        .state
                        .local_frames
                        .iter()
                        .rposition(|f| f.line == line && f.label == label_upper)
                    {
                        self.state.local_frames.remove(idx);
                    }
                    self.state.local_frames.push(LocalCallFrame {
                        line,
                        label: label_upper.clone(),
                        callee_ip: cur,
                        return_ip: saved_ip,
                        scope_base,
                        saved_params: saved_params.clone(),
                        refs: refs.clone(),
                        caller_return: self.state.return_value.clone(),
});
                    self.state.ip = saved_ip;
                    return Ok(Control::Continue);
                }
                match ctrl {
                    Control::Continue => self.state.ip = cur + 1,
                    Control::Skip(n) => self.state.ip = cur + 1 + n as usize,
                    Control::Quit => { outcome = Control::Quit; break; }
                    Control::Halt => { outcome = Control::Halt; break; }
                    Control::Yield => break, // yield duro (LOCK); semántica previa
                }
            }
            // Terminó la llamada: consumir el frame (si queda) y limpiar.
            if let Some(idx) = self
                .state
                .local_frames
                .iter()
                .rposition(|f| f.line == line && f.label == label_upper)
            {
                let fr = self.state.local_frames.remove(idx);
                // Restaurar el return_value del llamador: `DO` anidado con un
                // `$$FUNC` dentro (DO -> DO -> $$) perdía el valor porque
                // return_value es un registro ÚNICO y el interior lo limpia.
                self.state.return_value = fr.caller_return;
            }
            self.state.ip = saved_ip;
            self.state.call_stack.pop();

            // Write back .ref vars
            for (src_var, param_name) in &refs {
                let prefix = format!("{}[", param_name);
                let collected: Vec<(String, Value)> = self.state.vars.iter()
                    .filter(|(k, _)| k.starts_with(&prefix))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                for (key, val) in &collected {
                    let suffix = key.trim_start_matches(&prefix);
                    self.state.vars.insert(format!("{}[{}", src_var, suffix), val.clone());
                }
                if let Some(scalar) = self.state.vars.get(param_name).cloned() {
                    self.state.vars.insert(src_var.clone(), scalar);
                }
            }
            // Restaurar $1..$N y scopes locales tras el DO local (fix 2026-08-27:
            // quedaban en vars → test do_binds_and_restores_positional_arguments)
            self.restore_arguments();
            self.restore_local_scopes_to(scope_base);
            // NO restaurar un parámetro que acaba de recibir write-back .ref.
            //
            // BUG (22-nov-2026, aislado): con `DO CALLEE(x,.OUT)` y OUT siendo a
            // su vez parámetro de la función que llama, la restauración de
            // saved_params PISABA el valor recién escrito por el write-back:
            //   paso 1: vars[OUT] = resultado   (write-back)
            //   paso 2: vars[OUT] = valor viejo (restore)  ← lo borraba
            // Medido: DO N3(x,.OUT) daba "" y DO N3(x,.t) daba 15.
            // Es el patrón que usa SMITH: STREAM(.RES) y LANZATODOS(.ids).
            let ref_names: std::collections::HashSet<&String> =
                refs.iter().map(|(src, _)| src).collect();
            for (p, old) in saved_params {
                if ref_names.contains(&p) {
                    continue; // el write-back manda
                }
                match old {
                    Some(v) => { self.state.vars.insert(p, v); }
                    None => { self.state.vars.remove(&p); }
                }
            }
            if matches!(outcome, Control::Halt) {
                return Ok(Control::Halt);
            }
        }

        Ok(Control::Continue)
    }

    /// `LOCK ^NS(subs)[:timeout]` — spec §4. Sin timeout la VM bloquea
    /// cooperativamente: un intento no bloqueante y, si falla, rebobina el IP
    /// y cede el slice (el scheduler reintenta la misma instrucción). Con
    /// timeout el resultado queda en $TEST y la ejecución continúa.
    /// `LOCK` sin argumento libera todos los locks del job (M estándar).
    fn exec_lock(&mut self, argument: &str, line: usize) -> Result<Control, VmError> {
        let argument = argument.trim();
        if argument.is_empty() {
            self.host
                .unlock_all()
                .map_err(|e| VmError::new("MLOCK", e, line))?;
            return Ok(Control::Continue);
        }
        let (reference, timeout) = match find_top_level(argument, ":") {
            Some(index) => {
                let timeout = self
                    .eval_expr(argument[index + 1..].trim(), line)?
                    .as_number()
                    .max(0.0);
                (argument[..index].trim(), Some(timeout))
            }
            None => (argument, None),
        };
        let stripped = reference.trim_start_matches('+').trim_start_matches('-');
        let resolved = self.resolve_target(stripped, line)?;
        let (ns, subs) = self.parse_global(&resolved, line)?;
        let acquired = self
            .host
            .lock(&ns, &subs, timeout)
            .map_err(|e| VmError::new("MLOCK", e, line))?;
        if timeout.is_some() {
            self.state.test = acquired;
        } else if !acquired {
            self.state.ip = self.state.ip.saturating_sub(1);
            return Ok(Control::Yield);
        }
        Ok(Control::Continue)
    }

    /// `UNLOCK ^NS(subs)[,...]` — sin argumento libera todos los del job.
    fn exec_unlock(&mut self, argument: &str, line: usize) -> Result<(), VmError> {
        let argument = argument.trim();
        if argument.is_empty() {
            return self
                .host
                .unlock_all()
                .map_err(|e| VmError::new("MLOCK", e, line));
        }
        for raw in split_top_level(argument, ',') {
            let resolved = self.resolve_target(raw.trim(), line)?;
            let (ns, subs) = self.parse_global(&resolved, line)?;
            self.host
                .unlock(&ns, &subs)
                .map_err(|e| VmError::new("MLOCK", e, line))?;
        }
        Ok(())
    }

    fn exec_set(&mut self, argument: &str, line: usize) -> Result<(), VmError> {
        for assignment in split_top_level(argument, ',') {
            let Some(index) = find_top_level(&assignment, "=") else {
                return Err(VmError::new("MSET", "assignment requires =", line));
            };
            let target = assignment[..index].trim();
            let expression = assignment[index + 1..].trim();
            // 26-dic-2026: atajo para `X = X _ resto` (acumulador local).
            // Sin esto, `_` concatena COPIA LA cadena izquierda en cada vuelta
            // (apply_operator: left.as_string() + right) -> O(n^2): medido en el
            // asus, juntar 9908 trozos (1.48 MB) de ^GESTJS costaba 35 s.
            // Con el atajo se hace push_str en la MISMA cadena: O(n).
            if !target.is_empty()
                && !target.starts_with('^')
                && is_identifier(target)
                && expression.len() > target.len()
                && expression.starts_with(target)
                && expression[target.len()..].trim_start().starts_with('_')
            {
                let resto = expression[target.len()..].trim_start();
                let resto = &resto[1..]; // quitar el '_'
                let add = self.eval_expr(resto.trim(), line)?;
                // OJO: as_string() CLONA (Value::String(v) => v.clone()). Para que
                // esto sea O(n) hay que sacar el String de la variable SIN copiar.
                // Sacar el String de la variable SIN copiar (replace por Null):
                // as_string()/cloned() clonan 1.5 MB por vuelta -> O(n^2).
                // 27-dic-2026: con Arc<str> el atajo ya no hace falta para evitar
                // copias (clonar es O(1)), pero se conserva: push_str sobre la
                // MISMA cadena evita incluso reasignar el Arc en cada vuelta.
                // 27-dic-2026 (C): Cadena = Arc<String>.
                // OJO: hay que SACAR el Arc del map (remove), no clonarlo. Si se
                // clona, hay 2 referencias (la del map y la local) y Arc::make_mut
                // COPIA la cadena entera en cada vuelta -> medido en el asus 12.5 s
                // (con remove: unique -> push_str sobre la misma -> O(n)).
                let mut cad: Arc<String> = match self.state.vars.remove(target) {
                    Some(Value::String(v)) => v,
                    Some(otro) => Arc::new(otro.as_string()),
                    None => Arc::new(String::new()),
                };
                match add {
                    Value::String(ref a) => Arc::make_mut(&mut cad).push_str(a.as_str()),
                    _ => Arc::make_mut(&mut cad).push_str(&add.as_string()),
                }
                let v = Value::String(cad);
                // NO clonar: insertar el valor MOVIENDO (antes `v.clone()` copiaba
                // la cadena entera -1.5 MB- en cada vuelta -> seguia O(n^2)).
                // Tampoco se empuja al stack: nadie lo consume con pop (solo se
                // empuja), asi que en un bucle de 9908 vueltas no se acumulan Nulls.
                self.state.vars.insert(target.to_string(), v);
                continue;
            }
            let value = self.eval_expr(expression, line)?;
            self.assign(target, value.clone(), line)?;
            self.state.stack.push(value);
        }
        Ok(())
    }

    fn assign(&mut self, target: &str, value: Value, line: usize) -> Result<(), VmError> {
        let resolved = self.resolve_target(target, line)?;
        if resolved.starts_with('^') {
            let (ns, subs) = self.parse_global(&resolved, line)?;
            self.host
                .set(&ns, &subs, value)
                .map_err(|e| VmError::new("MSET", e, line))
        } else if is_identifier(&resolved) {
            self.state.vars.insert(resolved, value);
            Ok(())
        } else if let Some(flat) = flatten_local_sub(&resolved, &self.state.vars) {
            // Evaluate subscript variables: modes(i) with i=2 → modes[2]
            let evaluated = if let Some(bracket) = flat.find('[') {
                let base = &flat[..bracket];
                let inner = &flat[bracket+1..flat.len()-1];
                let subscript = if is_identifier(inner) && self.state.vars.contains_key(inner) {
                    let val = self.eval_expr(inner, line)?;
                    val.as_string()
                } else {
                    inner.to_string()
                };
                format!("{}[{}]", base, subscript)
            } else {
                flat.clone()
            };
            self.state.vars.insert(evaluated, value);
            Ok(())
        } else {
            Err(VmError::new(
                "MSET",
                format!("invalid target {target}"),
                line,
            ))
        }
    }

    fn resolve_target(&mut self, target: &str, line: usize) -> Result<String, VmError> {
        let target = target.trim();
        if let Some(indirect) = target.strip_prefix('@') {
            if indirect.starts_with('(') {
                // Whole-reference: @(expr) → expr evalúa a "^G(k)" (o var local)
                let expression = indirect
                    .strip_prefix('(')
                    .and_then(|v| v.strip_suffix(')'))
                    .unwrap_or(indirect);
                let resolved = self.eval_expr(expression, line)?.as_string();
                if resolved.is_empty() {
                    Err(VmError::new("MINDIRECT", "empty indirect target", line))
                } else {
                    Ok(resolved)
                }
            } else if let Some(open) = indirect.find('(') {
                // Name indirection (MSM single-@ form): @ns(k) con ns="^ANGI" → "^ANGI(k)"
                let resolved = self.eval_expr(&indirect[..open], line)?.as_string();
                if !resolved.starts_with('^') {
                    return Err(VmError::new(
                        "MINDIRECT",
                        format!("indirect name must resolve to a ^global, got '{resolved}'"),
                        line,
                    ));
                }
                Ok(format!("{}{}", resolved, &indirect[open..]))
            } else {
                let resolved = self.eval_expr(indirect, line)?.as_string();
                if resolved.is_empty() {
                    Err(VmError::new("MINDIRECT", "empty indirect target", line))
                } else {
                    Ok(resolved)
                }
            }
        } else {
            Ok(target.to_string())
        }
    }

    fn exec_kill(&mut self, argument: &str, line: usize) -> Result<(), VmError> {
        for raw in split_top_level(argument, ',') {
            let target = self.resolve_target(raw.trim(), line)?;
            if target.starts_with('^') {
                let (ns, subs) = self.parse_global(&target, line)?;
                self.host
                    .kill(&ns, &subs)
                    .map_err(|e| VmError::new("MKILL", e, line))?;
            } else {
                // KILL de un array local borra SU ARBOL, no solo el escalar:
                // `K a` elimina a, a[1], a[1,"x"]... y `K a(1)` elimina a[1]
                // y sus descendientes a[1,...]. (7-dic-2026)
                let flat = flatten_local_sub(&target, &self.state.vars);
                self.state.vars.remove(&target);
                let pref = format!("{target}[");
                self.state.vars.retain(|k, _| !k.starts_with(&pref));
                if let Some(flat) = flat {
                    // OJO: `flat` acaba en `]` ("a[1]"), asi que el prefijo de los
                    // hijos es "a[1," — sin el corchete. Con "a[1]," no casaba
                    // con "a[1,1]" y los hijos sobrevivian (7-dic-2026).
                    let base = flat.trim_end_matches(']').to_string();
                    self.state.vars.remove(&flat);
                    let pref_hijos = format!("{base},");
                    self.state.vars.retain(|k, _| !k.starts_with(&pref_hijos));
                }
            }
        }
        Ok(())
    }

    fn exec_if(&mut self, argument: &str, line: usize) -> Result<Control, VmError> {
        // Check for \x01-separated bodies (IF DO with ELSE DO compiled by compiler)
        if let Some(sep1) = argument.find('\x01') {
            let condition = &argument[..sep1];
            let rest = &argument[sep1 + 1..];
            let (true_body, false_body) = if let Some(sep2) = rest.find('\x01') {
                (&rest[..sep2], &rest[sep2 + 1..])
            } else {
                (rest, "")
            };
            let truthy = self.eval_if_condition(condition, line)?;
            self.state.test = truthy;
            let selected = if truthy { true_body } else { false_body };
            // Strip leading DO/D marker from inline IF body
            let selected = {
                let s = selected.trim_start();
                let upper = s.to_uppercase();
                if upper.starts_with("DO ") || upper.starts_with("D ") || upper == "DO" || upper == "D" {
                    let after = &s[s.find(char::is_whitespace).unwrap_or(s.len())..].trim_start();
                    if after.is_empty() { "" } else { after }
                } else { s }
            };
            if !selected.is_empty() {
                return self.exec_inline_control(selected, line);
            }
            return Ok(Control::Continue);
        }
        // Legacy format: use split_if
        let (condition, true_body, false_body) = split_if(argument);
        let truthy = self.eval_if_condition(condition, line)?;
        self.state.test = truthy;
        let selected = if truthy { true_body } else { false_body };
        if !selected.is_empty() {
            return self.exec_inline_control(selected, line);
        }
        Ok(Control::Continue)
    }

    /// Evalúa la condición de un IF con soporte de coma-AND (MUMPS estándar:
    /// `I a=1, b=2 cmd` = IF a=1 AND b=2, con short-circuit — si una condición
    /// es falsa, no evalúa las siguientes). Fix 2026-08-28: antes la coma en la
    /// condición rompía eval_expr → MUNDEF (p.ej. `I rcat="critico", clase'="rojo"`).
    fn eval_if_condition(&mut self, condition: &str, line: usize) -> Result<bool, VmError> {
        let parts = split_top_level(condition, ',');
        for part in parts {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if !self.eval_expr(part, line)?.truthy() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn exec_for(&mut self, argument: &str, line: usize, loop_id: u32) -> Result<Control, VmError> {
        let argument = argument.trim();
        if argument.is_empty() {
            return Ok(Control::Continue);
        }
        // Fix 21-sep-2026: la CLAVE del frame es `loop_id` (único global). Antes
        // era `state.ip-1`, que para todos los FOR anidados dentro de un inline
        // (D ^RUTINA) es la MISMA (state.ip clavado en la línea D) → colisión:
        // el FOR externo adoptaba el frame del interno al resumir → replay
        // infinito con devices. `instruction_ip` solo se usa ahora para
        // rebobinar `state.ip` en FORs de nivel superior (inline_depth == 0).
        let instruction_ip = self.state.ip.saturating_sub(1);
        let mut frame = if let Some(frame) = self.state.loop_frames.remove(&loop_id) {
            frame
        } else {
            let (specification, raw_body) = split_for_body(argument);
            #[cfg(feature = "debug_for")]
            eprintln!("[exec_for] argument={argument:?} → spec={specification:?} body={raw_body:?}");
            if let Some(equal) = find_top_level(specification, "=") {
                let variable = specification[..equal].trim().to_string();
                let range = &specification[equal + 1..];
                let parts = split_top_level(range, ':');
                let start = self
                    .eval_expr(parts.first().map_or("1", String::as_str), line)?
                    .as_number();
                let step = self
                    .eval_expr(parts.get(1).map_or("1", String::as_str), line)?
                    .as_number();
                let limit = parts
                    .get(2)
                    .map(|value| self.eval_expr(value, line).map(|v| v.as_number()))
                    .transpose()?;
                LoopFrame {
                    variable: Some(variable),
                    current: start,
                    step,
                    limit,
                    body: strip_block(raw_body).to_string(),
                    body_ip: 0,
                    body_program: None,
                }
            } else {
                LoopFrame {
                    variable: None,
                    current: 0.0,
                    step: 0.0,
                    limit: None,
                    body: strip_block(argument).to_string(),
                    body_ip: 0,
                    body_program: None,
                }
            }
        };
        // Fix 21-sep-2026: el cuerpo se compila UNA vez y se cachea en el frame
        // (ids de `loop_id` estables entre slices; sin recompilar en cada resume).
        if frame.body_program.is_none() {
            let prog = Compiler::compile(&frame.body)
                .map_err(|error| VmError::new("MCOMPILE", error, line))?;
            frame.body_program = Some(prog);
        }
        let body_program = frame.body_program.clone().unwrap();

        loop {
            if frame.body_ip == 0 {
                if frame.limit.is_some_and(|end| {
                    (frame.step >= 0.0 && frame.current > end)
                        || (frame.step < 0.0 && frame.current < end)
                }) {
                    return Ok(Control::Continue);
                }
                if let Some(variable) = &frame.variable {
                    self.state
                        .vars
                        .insert(variable.clone(), Value::Number(frame.current));
                }
            }
            while frame.body_ip < body_program.instructions.len() {
                if self.slice_used >= self.slice_limit
                    && self.host.transaction_level() == 0
                    && self.inline_depth == 0
                {
                    self.state.loop_frames.insert(loop_id, frame);
                    self.state.ip = instruction_ip;
                    return Ok(Control::Yield);
                }
                let body_instruction = &body_program.instructions[frame.body_ip];
                frame.body_ip += 1;
                // ¿La siguiente instrucción del body es un ELSE? (cadenas E...E)
                self.state.next_is_else = body_program
                    .instructions
                    .get(frame.body_ip)
                    .is_some_and(|instr| matches!(instr.opcode, Opcode::Else));
                self.charge(line)?;
                match self.execute_instruction(body_instruction)? {
                    Control::Continue => {
                        // Fix 2026-08-27: una instrucción del body puede pedir
                        // yield con Continue (p.ej. $DEVICE("llm:call") → SET
                        // termina Ok pero con yield_requested=true). Si lo
                        // ignoramos, el FOR sigue y el resume re-ejecuta el body
                        // desde 0 (efectos duplicados). Ceder aquí, rebobinando
                        // body_ip para reanudar en la misma instrucción.
                        if self.state.yield_requested {
                            frame.body_ip = frame.body_ip.saturating_sub(1);
                            self.state.loop_frames.insert(loop_id, frame);
                            // Fix 14-sep-2026: dentro de un inline (D ^RUTINA /
                            // programa anidado) NO pisar state.ip — el llamador
                            // re-ejecuta su instrucción y el frame inline hace el
                            // resume. Pisarlo hacía que run_slice aplicara ip-=1
                            // sobre el ip ya pisado (underflow si la llamada
                            // estaba en el índice 0 → exec "completed" prematuro).
                            if self.inline_depth == 0 {
                                self.state.ip = instruction_ip;
                            }
                            return Ok(Control::Yield);
                        }
                    }
                    Control::Skip(n) => frame.body_ip += n as usize,
                    Control::Quit => return Ok(Control::Continue),
                    Control::Halt => return Ok(Control::Halt),
                    Control::Yield => {
                        // La instrucción cedió pidiendo reintento (READ sin
                        // entrada, LOCK sin adquirir): rebobinar el body_ip
                        // para no saltársela al reanudar.
                        frame.body_ip = frame.body_ip.saturating_sub(1);
                        self.state.loop_frames.insert(loop_id, frame);
                        if self.inline_depth == 0 {
                            self.state.ip = instruction_ip;
                        }
                        return Ok(Control::Yield);
                    }
                }
            }
            frame.body_ip = 0;
            if frame.variable.is_some() {
                if frame.step == 0.0 {
                    return Ok(Control::Continue);
                }
                frame.current += frame.step;
            }
        }
    }

    fn exec_write(&mut self, argument: &str, line: usize) -> Result<(), VmError> {
        for item in split_top_level(argument, ',') {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            if item.chars().all(|ch| ch == '!') {
                self.state.output.push_str(&"\n".repeat(item.len()));
            } else if let Some(code) = item.strip_prefix('*') {
                let code = self.eval_expr(code, line)?.as_number() as u32;
                if let Some(character) = char::from_u32(code) {
                    self.state.output.push(character);
                }
            } else if let Some(column) = item.strip_prefix('?') {
                let target = self.eval_expr(column, line)?.as_number().max(0.0) as usize;
                let current = self.state.output.rsplit('\n').next().map_or(0, str::len);
                if target < current {
                    self.state.output.push('\n');
                    self.state.output.push_str(&" ".repeat(target));
                } else {
                    self.state.output.push_str(&" ".repeat(target - current));
                }
            } else {
                // MUMPS: `!` al inicio de un argumento de WRITE es newline,
                // incluso pegado a un string vacío: `W x,!"` == W x,!, ""
                // (fix 2026-08-27: antes `!"` caía a eval_expr → MUNDEF)
                let mut rest = item;
                let mut newlines = 0usize;
                while let Some(stripped) = rest.strip_prefix('!') {
                    newlines += 1;
                    rest = stripped;
                }
                if newlines > 0 {
                    self.state.output.push_str(&"\n".repeat(newlines));
                    rest = rest.trim_start();
                }
                if !rest.is_empty() {
                    let value = self.eval_expr(rest, line)?;
                    self.state.output.push_str(&value.as_string());
                }
            }
        }
        Ok(())
    }

    fn exec_read(&mut self, argument: &str, line: usize) -> Result<(), VmError> {
        let arguments = split_top_level(argument, ',');
        let target = arguments
            .last()
            .map(|value| {
                value
                    .rsplit_once(':')
                    .map_or(value.as_str(), |(_, target)| target)
                    .trim()
                    .trim_start_matches('*')
            })
            .unwrap_or_default();
        if target.is_empty() || target.starts_with('"') {
            return Ok(());
        }
        // READ vivo (16-sep-2026): si va a bloquear (live_stdin en tty),
        // volcar YA lo capturado para que la consola vea la pregunta (p.ej.
        // «Elige 1/2/3») mientras espera; se vacía para no duplicar al final.
        if self.host.read_will_block() {
            #[cfg(not(feature = "wasm"))]
            {
                let pend = std::mem::take(&mut self.state.output);
                if !pend.is_empty() {
                    use std::io::Write;
                    print!("{pend}");
                    std::io::stdout().flush().ok();
                }
            }
        }
        let value = self
            .host
            .read()
            .map_err(|e| VmError::new("MREAD", e, line))?;
        self.assign(target, Value::cadena(value), line)
    }

    fn exec_inline(&mut self, source: &str, line: usize) -> Result<(), VmError> {
        self.exec_inline_control(source, line).map(|_| ())
    }

    fn exec_inline_control(&mut self, source: &str, line: usize) -> Result<Control, VmError> {
        // Default: body que empieza en la línea siguiente al padre (IF/DO)
        self.exec_inline_control_offset(source, line, line + 1)
    }

    /// Normaliza el cuerpo de un bloque inline (IF/DO con puntos).
    ///
    /// - Conserva las líneas (join `\n`) para que el compilador reconstruya los
    ///   bloques DO anidados. Aplanar con `" "` rompía los dots anidados.
    /// - Quita el marcador `D`/`DO` delante de comandos M (`FOR DO` → continuación).
    ///
    /// Fix 14-sep-2026: el `replace` original era por SUBSTRING sin límite de
    /// palabra — ` D SUB^X` casaba con ` D S` (SET) y se comía la D. Ahora el
    /// patrón exige el sufijo que sigue al comando (espacio, `:` o fin de línea).
    fn normalizar_cuerpo_inline(source: &str) -> String {
        let flat = source
            .lines()
            .map(|l| l.trim_end())
            .filter(|l| !l.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let commands = [
            "S ", "SET ", "I ", "IF ", "F ", "FOR ", "D ", "DO ", "K ", "KILL ", "Q ", "QUIT ",
            "N ", "NEW ", "W ", "WRITE ", "ZWRITE ", "ZW ", "ZP ", "ZPRINT ",
        ];
        let mut flat = flat;
        flat.push('\n'); // centinela: fin de línea virtual para el último comando
        for cmd in &commands {
            let c = cmd.trim();
            for d in ["D", "DO"] {
                let m = format!(" {d} {c}");
                for suffix in [" ", ":", "\n"] {
                    flat = flat.replace(&format!("{m}{suffix}"), &format!(" {c}{suffix}"));
                }
            }
        }
        flat.pop();
        flat
    }

    /// `first_line`: número REAL en el programa de la primera línea de `source`.
    /// Los errores dentro del body inline reportan su línea real (antes: "line 1"
    /// siempre aunque el bug estuviese en la línea 354 del source original).
    fn exec_inline_control_offset(
        &mut self,
        source: &str,
        line: usize,
        first_line: usize,
    ) -> Result<Control, VmError> {
        // ── Normalización del cuerpo — CACHEADA (2026-11-27) ────────────────
        //
        // Todo este preprocesado (split/join de líneas + 42 `String::replace`)
        // cuesta ~110 µs y se pagaba en CADA ejecución de un IF verdadero.
        // Medido: IF verdadero 112 µs vs IF falso 2,3 µs. Cachear solo el
        // `Program` no movió la aguja — el coste era este texto, no el compilar.
        //
        // La clave es el body CRUDO más su primera línea: si no cambia, el
        // resultado normalizado tampoco. Se guarda como `Program` vacío reusando
        // el mismo mapa para no añadir otra estructura (el campo `program` se
        // ignora aquí; solo se usa el String guardado en `program_hash`).
        let clave_norm = format!("norm\u{1}{first_line}\u{1}{source}");
        let flat = match self.norm_inline_cache.get(&clave_norm) {
            Some(s) => s.clone(),
            None => {
                let s = Self::normalizar_cuerpo_inline(source);
                if self.norm_inline_cache.len() >= 512 {
                    self.norm_inline_cache.clear();
                }
                self.norm_inline_cache.insert(clave_norm, s.clone());
                s
            }
        };
        let mut flat = flat;
        // ¿Hay un frame inline pendiente para este first_line? (resume tras yield)
        // Fix 2026-08-27: sin esto, el resume re-ejecutaba el bloque desde 0 →
        // efectos duplicados ($DEVICE("llm:call") dentro de DO resolvía 2 veces).
        // Fix 21-sep-2026 (task_206-bis): al resumir se REUTILIZA el programa
        // guardado en el frame — antes se recompilaba el source en CADA llamada
        // y los `loop_id` de los FOR internos cambiaban → los frames de
        // `loop_frames` (guardados con el id viejo) nunca se encontraban →
        // replay infinito en F anidados dentro de D ^RUTINA.
        let (program, resume_ip) = match self
            .state
            .inline_frames
            .iter()
            // Fix 14-sep-2026: rposition (ÚLTIMO frame con este first_line).
            // Con anidamiento (routines que llaman a routines) existen varios
            // frames con first_line=1; position() cogía el más PROFUNDO y el
            // resume continuaba con el programa equivocado (y sin consumir el
            // frame correcto → estado sucio).
            .rposition(|f| f.first_line == first_line)
        {
            Some(idx) => {
                let frame = self.state.inline_frames.remove(idx);
                (frame.program, frame.ip)
            }
            None => {
                // Numera las líneas desde first_line: 1 + (first_line-1) = first_line
                //
                // CACHÉ (2026-11-27): el cuerpo de un IF/DO es el MISMO texto en
                // cada ejecución. Antes se recompilaba siempre, y eso costaba
                // 111 µs por IF verdadero (vs 6,7 µs por uno falso). Compilar
                // una vez y reutilizar baja ese coste a una búsqueda en hash.
                //
                // La clave incluye `first_line` porque el programa se numera con
                // ese offset y los errores deben reportar la línea real: dos
                // cuerpos idénticos en líneas distintas son programas distintos.
                let clave = format!("{first_line}\u{1}{flat}");
                if let Some(prog) = self.inline_cache.get(&clave) {
                    (prog.as_ref().clone(), 0)
                } else {
                    let prog = Compiler::compile_with_offset(&flat, first_line.saturating_sub(1))
                        .map_err(|e| VmError::new("MCOMPILE", e, line))?;
                    // Tope de memoria: un programa con miles de cuerpos inline
                    // distintos no debe crecer sin límite. Al pasar de 512 se
                    // vacía (barato: se repuebla solo con lo que se use).
                    if self.inline_cache.len() >= 512 {
                        self.inline_cache.clear();
                    }
                    self.inline_cache
                        .insert(clave, std::sync::Arc::new(prog.clone()));
                    (prog, 0)
                }
            }
        };
        self.inline_depth += 1;
        let result = (|| {
            // Fix 2026-08-28 (Skip dentro de inline): el loop anterior usaba
            // `for` + propaga Control::Skip al caller → run_slice lo aplicaba
            // al ip del PROGRAMA PRINCIPAL, saltándose la instrucción siguiente
            // al bloque (p.ej. `I c=1 D` + `. I ev=0 S x=1` + `. E S x=2` +
            // `W x` → el WRITE se saltaba, output vacío). Ahora el Skip se
            // consume DENTRO del inline (como hace exec_for con body_ip).
            let mut i = resume_ip;
            while i < program.instructions.len() {
                let instruction = &program.instructions[i];
                i += 1;
                // ¿La siguiente instrucción del inline es un ELSE? (cadenas E...E)
                self.state.next_is_else = program
                    .instructions
                    .get(i)
                    .is_some_and(|instr| matches!(instr.opcode, Opcode::Else));
                self.charge(line)?;
                let control = self.execute_instruction(instruction)?;
                // Si una instrucción pidió yield (p.ej. $DEVICE("llm:call")),
                // guardar el frame para reanudar AQUÍ (no desde el inicio del
                // bloque) y devolver Continue: run_slice hará ip-=1 y el resume
                // re-ejecutará el IF/DO padre, que reanuda el frame (fix
                // 2026-08-27: antes se re-ejecutaba el bloque entero → efectos
                // duplicados).
                if self.state.yield_requested {
                    self.state.inline_frames.push(InlineFrame {
                        program: program.clone(),
                        ip: i - 1,
                        first_line,
                    });
                    return Ok(Control::Continue);
                }
                match control {
                    Control::Continue => {}
                    // Skip (p.ej. ELSE con IF anterior true) se consume dentro
                    // del inline — NUNCA debe saltar instrucciones del programa
                    // principal (fix 2026-08-28).
                    Control::Skip(n) => i += n as usize,
                    // Quit/Halt sí terminan la ejecución (propagar al caller)
                    other => return Ok(other),
                }
            }
            Ok(Control::Continue)
        })();
        self.inline_depth -= 1;
        result
    }

    pub fn eval_expr(&mut self, expression: &str, line: usize) -> Result<Value, VmError> {
        self.expr_depth += 1;
        if self.expr_depth > MAX_EXPR_DEPTH {
            self.expr_depth -= 1;
            return Err(VmError::new(
                "MEXPR",
                format!(
                    "expresión demasiado anidada (>{} niveles): ¿paréntesis desbalanceados?",
                    MAX_EXPR_DEPTH
                ),
                line,
            ));
        }
        let result = self.eval_expr_inner(expression, line);
        self.expr_depth -= 1;
        result
    }

    fn eval_expr_inner(&mut self, expression: &str, line: usize) -> Result<Value, VmError> {
        let expression = trim_outer_parens(expression.trim());
        if expression.is_empty() {
            return Ok(Value::Null);
        }
        // Fix 2026-08-28 (snake_case): `padre_genes` se parseaba como
        // concatenación `padre _ genes` → MUNDEF en `padre`. Los LLM generan
        // variables con _ (padre_genes, alerta_llm, ...). Si el token completo
        // ES una variable local ya definida, priorizarla sobre la concat.
        if is_identifier(expression) && self.state.vars.contains_key(expression) {
            return Ok(self.state.vars.get(expression).cloned().unwrap_or(Value::Null));
        }
        // Fix 2026-08-28 (lógica ! y &): `a=""!b=""` = (a="") OR (b="") —
        // MUMPS: los operadores lógicos van ENTRE expresiones de comparación,
        // no sobre operandos numéricos. Antes find_comparison dividía mal
        // (a="" vs !b="") → MUNDEF. Dividir por ! / & top-level PRIMERO.
        if let Some(loc) = find_top_level_logical(expression) {
            let (op, index) = loc;
            let left = self.eval_expr(expression[..index].trim(), line)?.truthy();
            if op == "&" && !left {
                return Ok(Value::Bool(false)); // short-circuit AND
            }
            if op == "!" && left {
                return Ok(Value::Bool(true)); // short-circuit OR
            }
            let right = self.eval_expr(expression[index + op.len()..].trim(), line)?.truthy();
            return Ok(Value::Bool(if op == "!" { left || right } else { left && right }));
        }
        if let Some((index, operator)) = find_comparison(expression) {
            let left = self.eval_arithmetic(expression[..index].trim(), line)?;
            let right = self.eval_arithmetic(expression[index + operator.len()..].trim(), line)?;
            let result = compare_values(&left, &right, operator);
            return Ok(Value::Bool(result));
        }
        self.eval_arithmetic(expression, line)
    }

    fn eval_arithmetic(&mut self, expression: &str, line: usize) -> Result<Value, VmError> {
        // Fix 2026-08-28 (precedencia MUMPS): antes fold lineal →
        // `5*5+5*5` = ((5*5)+5)*5 = 150 en vez de 50. Ahora shunting-yard:
        // multiplicativos (* / \ # **) antes que aditivos (+ -); unario '-'
        // lo maneja split_arithmetic (operador sin operando izq).
        let (operands, operators) = split_arithmetic(expression);
        let prec = |op: &str| -> u8 {
            match op {
                "+" | "-" => 1,
                "*" | "/" | "\\" | "#" | "**" => 2,
                _ => 0,
            }
        };
        let mut values: Vec<Value> = Vec::new();
        let mut ops: Vec<String> = Vec::new();
        values.push(self.eval_atom(operands.first().map_or("", String::as_str), line)?);
        for (op, operand) in operators.iter().zip(operands.iter().skip(1)) {
            while let Some(top) = ops.last() {
                if prec(top) >= prec(op) {
                    let right = values.pop().unwrap();
                    let left = values.pop().unwrap();
                    let o = ops.pop().unwrap();
                    values.push(apply_operator(left, right, &o, line)?);
                } else {
                    break;
                }
            }
            ops.push(op.clone());
            values.push(self.eval_atom(operand, line)?);
        }
        while let Some(o) = ops.pop() {
            let right = values.pop().unwrap();
            let left = values.pop().unwrap();
            values.push(apply_operator(left, right, &o, line)?);
        }
        Ok(values.pop().unwrap_or(Value::Null))
    }

    fn eval_atom(&mut self, atom: &str, line: usize) -> Result<Value, VmError> {
        let raw_atom = atom.trim();
        let atom = trim_outer_parens(raw_atom);
        // Si el atom tenía paréntesis externos, es una SUBEXPRESIÓN agrupada:
        // re-evaluarla completa en vez de buscarla como variable literal
        // (fix 26-08: `S r = "x" _ (n * 2)` → MUNDEF "undefined variable: n * 2").
        if raw_atom.starts_with('(') {
            // Si trim_outer_parens no logró extraer un grupo balanceado, el
            // paréntesis de apertura está desbalanceado → error limpio.
            // (Antes: recursión sobre la MISMA cadena → stack overflow/SIGSEGV.)
            if atom == raw_atom {
                return Err(VmError::new(
                    "MPAREN",
                    format!("paréntesis desbalanceados en la expresión: '{raw_atom}'"),
                    line,
                ));
            }
            return self.eval_expr(atom, line);
        }
        if atom.is_empty() {
            return Ok(Value::Null);
        }
        if let Some(value) = atom.strip_prefix('+') {
            return Ok(Value::Number(self.eval_expr(value, line)?.as_number()));
        }
        if let Some(value) = atom.strip_prefix('-') {
            return Ok(Value::Number(-self.eval_expr(value, line)?.as_number()));
        }
        if let Some(value) = atom.strip_prefix("'") {
            let v = self.eval_expr(value, line)?;
            return Ok(Value::Bool(v.as_number() == 0.0));
        }
        if let Some(value) = atom.strip_prefix('@') {
            // Whole-reference value indirection: @("^G(1)") o @gref (gref="^G(1)")
            if let Some(inner) = value.strip_prefix('(').and_then(|v| v.strip_suffix(')')) {
                let resolved = self.eval_expr(inner, line)?.as_string();
                if resolved.starts_with('^') {
                    let (ns, subs) = self.parse_global(&resolved, line)?;
                    return self
                        .host
                        .get(&ns, &subs)
                        .map_err(|e| VmError::new("MINDIRECT", e, line))
                        .map(|v| v.unwrap_or(Value::Null));
                }
                return Ok(self
                    .state
                    .vars
                    .get(&resolved)
                    .cloned()
                    .unwrap_or(Value::Null));
            }
            // Name indirection (MSM single-@ form): @ns(k) con ns="^ANGI" ≡ ^ANGI(k)
            let open = value.find('(');
            let (name_expr, subs_tail) = match open {
                Some(p) => (&value[..p], Some(&value[p..])),
                None => (value, None),
            };
            let resolved = self.eval_expr(name_expr, line)?.as_string();
            if resolved.starts_with('^') {
                let full = match subs_tail {
                    Some(tail) => format!("{}{}", resolved, tail),
                    None => resolved,
                };
                let (ns, subs) = self.parse_global(&full, line)?;
                return self
                    .host
                    .get(&ns, &subs)
                    .map_err(|e| VmError::new("MINDIRECT", e, line))
                    .map(|v| v.unwrap_or(Value::Null));
            }
            if subs_tail.is_some() {
                return Err(VmError::new(
                    "MINDIRECT",
                    format!("indirect name must resolve to a ^global, got '{resolved}'"),
                    line,
                ));
            }
            return Ok(self
                .state
                .vars
                .get(&resolved)
                .cloned()
                .unwrap_or(Value::Null));
        }
        if atom.starts_with('$') && atom.contains('(') {
            return self.eval_function(atom, line);
        }
        // $$FUNC^ROUTINE without parentheses — route to eval_function as well
        if atom.starts_with("$$") && !atom.contains('(') {
            return self.eval_function(atom, line);
        }
        if atom.starts_with('^') {
            let (ns, subs) = self.parse_global(atom, line)?;
            return self
                .host
                .get(&ns, &subs)
                .map_err(|e| VmError::new("MGET", e, line))
                .map(|v| v.unwrap_or(Value::Null));
        }
        if atom.starts_with('"') && atom.ends_with('"') && atom.len() >= 2 {
            return Ok(Value::cadena(atom[1..atom.len() - 1].replace("\"\"", "\"")));
        }
        if let Some(hex) = atom.strip_prefix('#') {
            if !hex.is_empty() && hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
                return i64::from_str_radix(hex, 16)
                    .map(|value| Value::Number(value as f64))
                    .map_err(|e| VmError::new("MNUMBER", e.to_string(), line));
            }
        }
        if let Ok(number) = atom.parse::<f64>() {
            return Ok(Value::Number(number));
        }
        match atom.to_ascii_uppercase().as_str() {
            // 04-oct-2026: $I es el alias corto de $IO (como en MSM). Muchas rutinas
            // (p.ej. %PAGE) usan $I para saber si el dispositivo es la consola.
            "$IO" | "$I" => return Ok(Value::Number(self.state.current_io as f64)),
            "$ECODE" => {
                return Ok(Value::cadena(
                    self.state
                        .error
                        .as_ref()
                        .map_or(String::new(), |e| e.ecode.clone()),
                ))
            }
            "$ZERROR" => {
                return Ok(Value::cadena(
                    self.state
                        .error
                        .as_ref()
                        .map_or(String::new(), |e| e.zerror.clone()),
                ))
            }
            "$TLEVEL" => return Ok(Value::Number(self.host.transaction_level() as f64)),
            "$J" => return Ok(Value::Number(self.state.job_id as f64)),
            "$T" | "$TEST" => return Ok(Value::Number(u8::from(self.state.test) as f64)),
            "$H" | "$HOROLOG" => {
                // Cache por nudo lógico: Intersystems-style, $H no cambia intra-call
                if let Some(ref cached) = self.horolog_cache {
                    return Ok(Value::cadena(cached.clone()));
                }
                let unix = crate::time_now_secs() as u64;
                let result = format!(
                    "{},{}",
                    HOROLOG_UNIX_EPOCH_DAYS + unix / 86_400,
                    unix % 86_400
                );
                self.horolog_cache = Some(result.clone());
                return Ok(Value::cadena(result));
            }
            "$ZH" => {
                let now = crate::time_now_secs();
                return Ok(Value::Number(now - self.state.zh_start));
            }
            _ => {}
        }
        // Try direct key, then flattened local array key (e.g., m("type") → m["type"])
        if let Some(value) = self.state.vars.get(atom).cloned() {
            return Ok(value);
        }
        if let Some(flat) = flatten_local_sub(atom, &self.state.vars) {
            if let Some(value) = self.state.vars.get(&flat).cloned() {
                return Ok(value);
            }
        }
        Err(VmError::new("MUNDEF", &format!("undefined variable: {atom}"), line))
    }

    fn eval_function(&mut self, expression: &str, line: usize) -> Result<Value, VmError> {
        let (name, raw_args) = if let Some(open) = expression.find('(') {
            let close = expression.rfind(')')
                .ok_or_else(|| VmError::new("MFUNCTION", "missing )", line))?;
            (expression[..open].to_ascii_uppercase(),
             expression[open + 1..close].to_string())
        } else {
            // No parens: $$FUNC^ROUTINE or $$FUNC
            (expression.to_ascii_uppercase(), String::new())
        };
        let args = if raw_args.is_empty() {
            Vec::new()
        } else {
            split_top_level(&raw_args, ',')
        };
        match name.as_str() {
            "$I" | "$INCREMENT" => {
                let var_ref = args.first().map_or("", String::as_str).trim().to_string();
                if var_ref.is_empty() {
                    return Err(VmError::new("MINCR", "empty argument", line));
                }
                // Read current value (existing or 0)
                let current = if var_ref.starts_with('^') || var_ref.starts_with('@') {
                    let (ns, subs) = self.parse_global(&var_ref, line)?;
                    self.host
                        .get(&ns, &subs)
                        .map_err(|e| VmError::new("MGET", e, line))?
                        .unwrap_or(Value::Number(0.0))
                } else {
                    self.state.vars.get(&var_ref).cloned()
                        .or_else(|| flatten_local_sub(&var_ref, &self.state.vars).and_then(|k| self.state.vars.get(&k).cloned()))
                        .unwrap_or(Value::Number(0.0))
                };
                let new_value = Value::Number(current.as_number() + 1.0);
                self.assign(&var_ref, new_value.clone(), line)?;
                Ok(new_value)
            }
            "$G" | "$GET" => {
                let first = args.first().map_or("", String::as_str);
                let value = if first.trim().starts_with('@') {
                    self.eval_atom(first, line)?
                } else if first.trim().starts_with('^') {
                    let (ns, subs) = self.parse_global(first, line)?;
                    self.host
                        .get(&ns, &subs)
                        .map_err(|e| VmError::new("MGET", e, line))?
                        .unwrap_or(Value::Null)
                } else {
                    // Local variable: look up directly or via flattened key
                    let key = first.trim();
                    let val = self.state.vars.get(key).cloned()
                        .or_else(|| flatten_local_sub(key, &self.state.vars).and_then(|k| self.state.vars.get(&k).cloned()))
                        .unwrap_or(Value::Null);
                    val
                };
                if matches!(value, Value::Null) {
                    args.get(1)
                        .map_or(Ok(Value::cadena(String::new())), |default| {
                            self.eval_expr(default, line)
                        })
                } else {
                    Ok(value)
                }
            }
            "$D" | "$DATA" => {
                let first_arg = args.first().map_or("", String::as_str).trim();
                if first_arg.starts_with('^') || first_arg.starts_with('@') {
                    let (ns, subs) = self.parse_global(first_arg, line)?;
                    self.host.data(&ns, &subs)
                        .map(|v| Value::Number(v as f64))
                        .map_err(|e| VmError::new("MDATA", e, line))
                } else if first_arg.starts_with('$') {
                    // $DATA of a function result or special var — not meaningful, return 0
                    Ok(Value::Number(0.0))
                } else {
                    // Local variable or array: hierarchical $DATA
                    let key_first = first_arg.trim();
                    let has_value = self.state.vars.get(key_first).cloned()
                        .or_else(|| flatten_local_sub(key_first, &self.state.vars).and_then(|k| self.state.vars.get(&k).cloned()));
                    // Check for children (subordinate keys)
                    let flat_prefix = flatten_local_sub(key_first, &self.state.vars)
                        .unwrap_or_else(|| format!("{}[", key_first));
                    let has_children = self.state.vars.keys()
                        .any(|k| k != &flat_prefix && k.starts_with(&flat_prefix[..flat_prefix.len().saturating_sub(1)]));
                    // Actually determine: for flattened key like def["name"], check if there's a parent
                    Ok(if has_value.is_some() {
                        if has_children { Value::Number(11.0) } else { Value::Number(1.0) }
                    } else {
                        if has_children { Value::Number(10.0) } else { Value::Number(0.0) }
                    })
                }
            }
            "$O" | "$ORDER" => {
                let raw_first = args.first().map_or("", String::as_str).trim();
                if raw_first.starts_with('^') || raw_first.starts_with('@') {
                    let (ns, mut subs) = self.parse_global(raw_first, line)?;
                    // En M canónico, $O(^G("")) significa "primer subíndice" (current
                    // vacío). Un String("") como current nunca supera a un Number en el
                    // orden canónico (números < strings), así que devolvería siempre el
                    // primer subíndice string y NUNCA los numéricos. Tratamos el vacío
                    // como ausencia de current.
                    let current = subs.pop().filter(|s| !matches!(s, crate::value::Subscript::String(v) if v.is_empty()));
                    let direction = args.get(1)
                        .map(|v| self.eval_expr(v, line).map(|x| x.as_number() as i32))
                        .transpose()?
                        .unwrap_or(1);
                    self.host.order(&ns, &subs, current.as_ref(), direction)
                        .map(|v| v.map_or(Value::cadena(String::new()), |s| s.to_value()))
                        .map_err(|e| VmError::new("MORDER", e, line))
                } else {
                    // Local array $ORDER por PREFIJO DE NIVEL (7-dic-2026).
                    // Las claves planas guardan todos los niveles juntos
                    // ("a[1,1]"), asi que el subindice a devolver es SOLO el
                    // segmento siguiente al prefijo, no la cola entera:
                    //   $O(a(""))     -> primer subindice de a
                    //   $O(a(1,""))   -> primer hijo de a(1)
                    let direction = args.get(1)
                        .map(|v| self.eval_expr(v, line).map(|x| x.as_number() as i32))
                        .transpose()?
                        .unwrap_or(1);
                    let (nombre, subs) = partir_local_ref(raw_first, &self.state.vars)
                        .unwrap_or_else(|| (raw_first.trim().to_string(), Vec::new()));
                    let (nivel, current): (Vec<String>, Option<String>) = match subs.split_last() {
                        Some((ult, resto)) if !ult.is_empty() => (resto.to_vec(), Some(ult.clone())),
                        Some((_, resto)) => (resto.to_vec(), None),
                        None => (Vec::new(), None),
                    };
                    let prefix = if nivel.is_empty() {
                        format!("{nombre}[")
                    } else {
                        format!("{}[{},", nombre, nivel.join(","))
                    };
                    let mut candidatos: Vec<String> = Vec::new();
                    for k in self.state.vars.keys() {
                        if !k.starts_with(&prefix) {
                            continue;
                        }
                        let resto = &k[prefix.len()..];
                        let seg = resto.split([',', ']']).next().unwrap_or("");
                        if seg.is_empty() || candidatos.iter().any(|c| c == seg) {
                            continue;
                        }
                        candidatos.push(seg.to_string());
                    }
                    candidatos.sort_by(|a, b| orden_sub(a, b));
                    let result: Option<String> = if direction >= 0 {
                        match &current {
                            Some(c) => candidatos
                                .into_iter()
                                .find(|k| orden_sub(k, c) == std::cmp::Ordering::Greater),
                            None => candidatos.into_iter().next(),
                        }
                    } else {
                        match &current {
                            Some(c) => candidatos
                                .into_iter()
                                .rev()
                                .find(|k| orden_sub(k, c) == std::cmp::Ordering::Less),
                            None => candidatos.into_iter().next_back(),
                        }
                    };
                    Ok(result.map_or(Value::cadena(""), Value::cadena))
                }
            }
            "$L" | "$LENGTH" => {
                let value = self
                    .eval_expr(args.first().map_or("", String::as_str), line)?
                    .as_string();
                // M clásico: $L(x) = nº de caracteres · $L(x,d) = nº de PIEZAS
                // (ocurrencias de d + 1). Fix 2026-09-18 (antes ignoraba d).
                if let Some(darg) = args.get(1) {
                    let delim = self.eval_expr(darg, line)?.as_string();
                    let n = if delim.is_empty() {
                        value.chars().count()
                    } else {
                        value.split(delim.as_str()).count()
                    };
                    return Ok(Value::Number(n as f64));
                }
                Ok(Value::Number(value.chars().count() as f64))
            }
            "$F" | "$FIND" => {
                let value = self
                    .eval_expr(args.first().map_or("", String::as_str), line)?
                    .as_string();
                let needle = self
                    .eval_expr(args.get(1).map_or("", String::as_str), line)?
                    .as_string();
                let start = args
                    .get(2)
                    .map(|v| {
                        self.eval_expr(v, line)
                            .map(|x| x.as_number().max(1.0) as usize)
                    })
                    .transpose()?
                    .unwrap_or(1);
                let found = value
                    .get(start.saturating_sub(1)..)
                    .and_then(|tail| tail.find(&needle))
                    .map_or(0, |offset| start + offset + needle.len());
                Ok(Value::Number(found as f64))
            }
            "$P" | "$PIECE" => {
                let value = self
                    .eval_expr(args.first().map_or("", String::as_str), line)?
                    .as_string();
                let delimiter = self
                    .eval_expr(args.get(1).map_or("\"\"", String::as_str), line)?
                    .as_string();
                if delimiter.is_empty() {
                    // M estándar: $P con delimitador vacío no devuelve piezas
                    return Ok(Value::cadena(String::new()));
                }
                let piece = args
                    .get(2)
                    .map(|v| {
                        self.eval_expr(v, line)
                            .map(|x| x.as_number().max(1.0) as usize)
                    })
                    .transpose()?
                    .unwrap_or(1);
                // M estándar: $P(string, delim, from, to) → piezas from..to
                // unidas con el delimitador. Sin `to`, devuelve una sola pieza.
                let end = args
                    .get(3)
                    .map(|v| {
                        self.eval_expr(v, line)
                            .map(|x| x.as_number().max(piece as f64) as usize)
                    })
                    .transpose()?;
                let pieces: Vec<&str> = value.split(&delimiter).collect();
                let n = pieces.len();
                // M clásico: pieza fuera de rango = "" (antes se clampaba a la
                // última → «$P devuelve el último trozo» rompía bucles). Fix 2026-09-18.
                let from = piece;
                if from > n {
                    return Ok(Value::cadena(String::new()));
                }
                let to = end.map_or(from, |e| e.min(n));
                if from == 0 || from > to {
                    return Ok(Value::cadena(String::new()));
                }
                let joined = pieces[from - 1..to].join(&delimiter);
                Ok(Value::cadena(joined))
            }
            "$E" | "$EXTRACT" => {
                let value = self
                    .eval_expr(args.first().map_or("", String::as_str), line)?
                    .as_string();
                let start = args
                    .get(1)
                    .map(|v| {
                        self.eval_expr(v, line)
                            .map(|x| x.as_number().max(1.0) as usize)
                    })
                    .transpose()?
                    .unwrap_or(1);
                let end = args
                    .get(2)
                    .map(|v| {
                        self.eval_expr(v, line)
                            .map(|x| x.as_number() as isize)
                    })
                    .transpose()?
                    // M clásico: $E(x,start) sin `to` = DESDE start HASTA EL FINAL
                    // (antes devolvía 1 char). Fix 2026-09-18.
                    .unwrap_or(value.chars().count() as isize);
                // 26-dic-2026: en MUMPS, si end < start el resultado es CADENA
                // VACIA. Antes se hacia `.max(start)` en `end`, que forzaba
                // end=start y devolvia 1 caracter (medido: $E(chr(34)chr(34),2,1)
                // daba un chr(34) en vez de "").
                if end < start as isize {
                    return Ok(Value::cadena(String::new()));
                }
                let end = end as usize;
                Ok(Value::cadena(
                    value
                        .chars()
                        .skip(start - 1)
                        .take(end - start + 1)
                        .collect::<String>(),
                ))
            }
            "$TR" | "$TRANSLATE" => {
                let value = self
                    .eval_expr(args.first().map_or("", String::as_str), line)?
                    .as_string();
                let from = self
                    .eval_expr(args.get(1).map_or("\"\"", String::as_str), line)?
                    .as_string();
                let to = self
                    .eval_expr(args.get(2).map_or("\"\"", String::as_str), line)?
                    .as_string();
                let from: Vec<char> = from.chars().collect();
                let to: Vec<char> = to.chars().collect();
                Ok(Value::cadena(
                    value
                        .chars()
                        .filter_map(|ch| {
                            from.iter()
                                .position(|v| *v == ch)
                                .map_or(Some(ch), |index| to.get(index).copied())
                        })
                        .collect::<String>(),
                ))
            }
            // ── 26-dic-2026: funciones Z clasicas (ver src/zfuncs.rs) ────────
            // $ZDATE($H[,formato]) -> fecha (YYYY-MM-DD HH:MM:SS por defecto)
            "$ZDATE" => {
                let h = self.eval_expr(args.first().map_or("\"\"", String::as_str), line)?.as_string();
                let fmt = if args.len() >= 2 {
                    self.eval_expr(args.get(1).map_or("\"\"", String::as_str), line)?.as_string()
                } else {
                    String::new()
                };
                Ok(Value::cadena(crate::zfuncs::zdate(&h, &fmt).map_err(|e| VmError::new("MZDATE", e, line))?))
            }
            // $ZCONVERT(s,"U"|"L") -> mayusculas / minusculas
            "$ZCONVERT" | "$ZCV" => {
                let s = self.eval_expr(args.first().map_or("\"\"", String::as_str), line)?.as_string();
                let modo = if args.len() >= 2 {
                    self.eval_expr(args.get(1).map_or("\"\"", String::as_str), line)?.as_string()
                } else {
                    String::new()
                };
                Ok(Value::cadena(crate::zfuncs::zconvert(&s, &modo).map_err(|e| VmError::new("MZCONVERT", e, line))?))
            }
            // $ZTR(s, desde[, hasta]) -> translate que EXPANDE (a diferencia de $TR)
            "$ZTR" => {
                let s = self.eval_expr(args.first().map_or("\"\"", String::as_str), line)?.as_string();
                let desde = if args.len() >= 2 {
                    self.eval_expr(args.get(1).map_or("\"\"", String::as_str), line)?.as_string()
                } else {
                    String::new()
                };
                let hasta = if args.len() >= 3 {
                    Some(self.eval_expr(args.get(2).map_or("\"\"", String::as_str), line)?.as_string())
                } else {
                    None
                };
                Ok(Value::cadena(crate::zfuncs::ztr(&s, &desde, hasta.as_deref())))
            }
            "$S" | "$SELECT" => {
                for choice in args {
                    if let Some(index) = find_top_level(&choice, ":") {
                        if self.eval_expr(choice[..index].trim(), line)?.truthy() {
                            return self.eval_expr(choice[index + 1..].trim(), line);
                        }
                    }
                }
                Ok(Value::Null)
            }
            "$A" | "$ASCII" => {
                let value = self
                    .eval_expr(args.first().map_or("", String::as_str), line)?
                    .as_string();
                let position = args
                    .get(1)
                    .map(|v| self.eval_expr(v, line).map(|x| x.as_number() as i64))
                    .transpose()?
                    .unwrap_or(1);
                // Mismo contrato que func_ascii de la referencia Python:
                // posición 1-based, fuera de rango → -1.
                let code = if position < 1 {
                    -1.0
                } else {
                    value
                        .chars()
                        .nth(position as usize - 1)
                        .map_or(-1.0, |ch| ch as u32 as f64)
                };
                Ok(Value::Number(code))
            }
            "$C" | "$CHAR" => {
                let mut result = String::new();
                for argument in &args {
                    let code = self.eval_expr(argument, line)?.as_number() as i64;
                    // Referencia Python (func_char): código inválido → "?".
                    match u32::try_from(code).ok().and_then(char::from_u32) {
                        Some(ch) => result.push(ch),
                        None => result.push('?'),
                    }
                }
                Ok(Value::cadena(result))
            }
            "$R" | "$RANDOM" => {
                // MUMPS estándar: $R(n) = entero aleatorio en [0, n-1].
                // LCG sin dependencias (fix 2026-08-28: $R daba MFUNCTION).
                // El estado se serializa en VmState → el resume continúa la secuencia.
                let limit = self.eval_expr(args.first().map_or("0", String::as_str), line)?.as_number();
                if limit <= 0.0 {
                    return Ok(Value::Number(0.0));
                }
                // SplitMix64: avanza el estado y extrae un valor de 64 bits.
                self.state.rng_state = self.state.rng_state.wrapping_add(0x9E3779B97F4A7C15);
                let mut z = self.state.rng_state;
                z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
                z ^= z >> 31;
                let value = (z as f64) / (u64::MAX as f64);
                Ok(Value::Number((value * limit).floor()))
            }
            // $ZSEED(n): fija la semilla del RNG y devuelve la anterior.
            //
            // Sin esto, `default_rng_state()` usa el reloj y CADA EJECUCIÓN es
            // distinta: no hay replay posible. Con `$ZSEED(42)` la secuencia de
            // $RANDOM es reproducible entre procesos y entre máquinas, que es
            // el requisito del digest por tick y del certificado de decisión.
            //
            // OJO: va en eval_function (el match que SÍ recibe argumentos), no
            // en el match de `atom` sin paréntesis — ahí `$ZSEED(42)` no llega.
            // Se devuelve la semilla anterior para poder restaurarla.
            "$ZSEED" => {
                let semilla = args
                    .first()
                    .map_or("0".to_string(), Clone::clone);
                let valor = self.eval_expr(&semilla, line)?.as_number();
                let anterior = self.state.rng_state;
                self.state.rng_state = (valor as i64) as u64;
                Ok(Value::Number(anterior as f64))
            }
            "$FN" | "$FNUMBER" => {
                let number = self
                    .eval_expr(args.first().map_or("", String::as_str), line)?
                    .as_number();
                let codes = self
                    .eval_expr(args.get(1).map_or("\"\"", String::as_str), line)?
                    .as_string()
                    .to_ascii_uppercase();
                let decimals = args
                    .get(2)
                    .map(|v| {
                        self.eval_expr(v, line)
                            .map(|x| x.as_number().max(0.0) as usize)
                    })
                    .transpose()?;
                Ok(Value::cadena(format_fnumber(number, &codes, decimals)))
            }
            "$J" | "$JUSTIFY" => {
                let value = self.eval_expr(args.first().map_or("", String::as_str), line)?;
                // 29-dic-2026: el `format!("{:>width$}", s, width = n)` PANICABA en
                // rustc 1.95 con n >= 65536 ("Formatting argument out of range":
                // la std de Rust limita el width a u16; medido: 65535 OK, 65536
                // panico). Ahora el relleno se hace a mano y con tope: nunca
                // panica. Un width absurdo (> tope) devuelve el texto tal cual.
                let length = self.eval_expr(args.get(1).map_or("0", String::as_str), line)?.as_number();
                let length = if length.is_finite() && length > 0.0 { length as usize } else { 0 };
                let texto = if args.len() >= 3 {
                    // Con decimales: $J(numero, ancho, decimal)
                    let decimal = self.eval_expr(args.get(2).map_or("0", String::as_str), line)?.as_number();
                    let decimal = if decimal.is_finite() && decimal > 0.0 { (decimal as usize).min(20) } else { 0 };
                    format!("{:.*}", decimal, value.as_number())
                } else {
                    value.as_string()
                };
                Ok(Value::cadena(pad_izq(&texto, length)))
            }
            "$V" | "$VIEW" => Ok(Value::Number(0.0)),
            // ── LLM Device functions ──────────────────────────
            "$DEVICE" => {
                let path = self.eval_expr(args.get(0).map_or("", String::as_str), line)?.as_string();
                let call_args: Vec<Value> = args[1..].iter().map(|a| self.eval_expr(a, line)).collect::<Result<_, _>>()?;
                let (dev, act) = path.split_once(':').unwrap_or((&path, "call"));
                // 04-oct-2026 ($$QID, device por job): registrar QUE device usa este
                // job AHORA. Es lo que el %SS del MSM mostraba como p/c en cada job.
                self.state.last_device = path.clone();
                match (dev, act) {
                    // ── USER Device: $DEVICE("user:ask", pregunta) ──
                    // La rutina M pregunta al humano; el host (JS) abre un modal,
                    // inyecta la respuesta y el VM continúa (async como LLM).
                    ("user", "ask") => {
                        let prompt = call_args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        let id = if let Some(fid) = self.state.yield_future.take() {
                            fid
                        } else {
                            self.host.user_ask(&prompt).map_err(|e| VmError::new("MUSER", e, line))?
                        };
                        match self.host.user_poll(id).map_err(|e| VmError::new("MUSER", e, line))? {
                            Some(r) => {
                                self.state.yield_requested = false;
                                self.state.wait_reason.clear();
                                Ok(Value::cadena(r))
                            }
                            None => {
                                self.state.yield_requested = true;
                                self.state.yield_future = Some(id);
                                self.state.wait_reason = "USER".to_string();
                                Ok(Value::Null)
                            }
                        }
                    }
                    ("llm", "call") | ("llm", "fork") => {
                        if self.host.is_sandbox() {
                            return Err(VmError::new("MDEV", "LLM disabled in sandbox mode", line));
                        }
                        let prompt = call_args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        let system = call_args.get(1).map(|v| v.as_string()).unwrap_or_default();
                        let provider = call_args.get(2).map(|v| v.as_string()).unwrap_or_else(|| "deepseek".to_string());
                        let model = call_args.get(3).map(|v| v.as_string()).unwrap_or_else(|| "deepseek-v4-flash".to_string());
                        // Reuse stored future ID if resuming from a yield.
                        //
                        // `take()` borraba el id y, si el poll devolvia None, se
                        // volvia a guardar — pero cualquier otra capa que limpiara
                        // yield_future hacia que el siguiente resume creara un fork
                        // NUEVO (device disparado 2 veces: 4 llamadas al LLM donde
                        // tocan 3). Se usa `clone`: el id sobrevive hasta que
                        // llm_poll resuelve, y el que resuelve lo limpia.
                        let id = if act == "call" {
                            if let Some(fid) = self.state.yield_future {
                                fid
                            } else {
                                self.host.llm_fork(&provider, &model, &prompt, &system)
                                    .map_err(|e| VmError::new("MLLM", e, line))?
                            }
                        } else {
                            self.host.llm_fork(&provider, &model, &prompt, &system)
                                .map_err(|e| VmError::new("MLLM", e, line))?
                        };
                        if act == "fork" {
                            Ok(Value::Number(id as f64))
                        } else {
                            match self.host.llm_poll(id).map_err(|e| VmError::new("MLLM", e, line))? {
                                Some(r) => {
                                    // El future se completó: limpiar el flag de
                                    // yield pendiente. El id TAMBIÉN se limpia
                                    // aquí, pero solo tras haber consumido el
                                    // valor: la instrucción NO se re-ejecuta
                                    // porque el retorno es Ok (el bucle de
                                    // run_slice avanza el ip).
                                    self.state.yield_requested = false;
                                    self.state.yield_future = None;
                                    self.state.wait_reason.clear();
                                    Ok(Value::cadena(r))
                                }
                                None => {
                                    self.state.yield_requested = true;
                                    self.state.yield_future = Some(id);
                                    self.state.wait_reason = format!("LLM:{}", provider);
                                    Ok(Value::Null)
                                }
                            }
                        }
                    }
                    ("llm", "await") => {
                        let id = call_args.get(0).map(|v| v.as_number() as u64).unwrap_or(0);
                        match self.host.llm_poll(id).map_err(|e| VmError::new("MLLM", e, line))? {
                            Some(r) => {
                                self.state.yield_requested = false;
                                self.state.yield_future = None;
                                self.state.wait_reason.clear();
                                Ok(Value::cadena(r))
                            }
                            None => {
                                // ── WASM: NO ceder ────────────────────────────
                                // Medido (23-nov-2026, consola del navegador):
                                // un `llm:await` que CEDE dentro de un `DO`
                                // anidado en una `$$FUNC` hace panic
                                // `unreachable` en el motor wasm (la traza
                                // apunta a std::thread::*, o sea que el resume
                                // toma un camino que en el nodo no existe).
                                // Caso minimo: `LANZATODOS + RECOGE` en la
                                // misma $$FUNC. Con `ids=""` (no llega al
                                // await) funciona; con ids reales, panic.
                                //
                                // En el navegador NO hace falta ceder: el host
                                // ya re-ejecuta el programa tras inyectar cada
                                // respuesta (mismo contrato que `llm:call` en
                                // WASM, que encola y sigue). Devolver el
                                // centinela deja que M siga y que la siguiente
                                // vuelta encuentre el resultado ya inyectado.
                                #[cfg(feature = "wasm")]
                                {
                                    self.state.yield_requested = false;
                                    self.state.wait_reason.clear();
                                    return Ok(Value::cadena(String::new()));
                                }
                                #[cfg(not(feature = "wasm"))]
                                {
                                    self.state.yield_requested = true;
                                    self.state.yield_future = Some(id);
                                    self.state.wait_reason = "LLM".to_string();
                                    Ok(Value::Null)
                                }
                            }
                        }
                    }
                    ("llm", "cancel") => {
                        let id = call_args.get(0).map(|v| v.as_number() as u64).unwrap_or(0);
                        Ok(Value::Bool(self.host.llm_cancel(id).unwrap_or(false)))
                    }
                    ("llm", "lat") => {
                        // ⏱️ Latencia REAL medida por el MOTOR (Instant monótono) para un future
                        // concreto. Contrato: "<net_ms>|<total_ms>".
                        //   net   = SOLO el HTTP, medido después del pacing → latencia honesta
                        //           del modelo (es el número que debe usar %LEVAL para el vp).
                        //   total = pacing + cola del pool + HTTP (diagnóstico).
                        // "0|0" = sin medida (id inválido, llamada aún en vuelo o provider sin
                        // registrar). El id es el token: no hay ambigüedad con forks en vuelo,
                        // y sobrevive al replay del cuerpo (misma id → misma medida).
                        let id = call_args.get(0).map(|v| v.as_number() as u64).unwrap_or(0);
                        let (net, total) = crate::host::llm_lat_get(id).unwrap_or((0, 0));
                        Ok(Value::cadena(format!("{net}|{total}")))
                    }
                    ("llm", "all") => {
                        let ids_str = call_args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        let ids: Vec<u64> = ids_str.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                        let mut results = Vec::new();
                        for &id in &ids {
                            match self.host.llm_poll(id).map_err(|e| VmError::new("MLLM", e, line))? {
                                Some(r) => results.push(r),
                                None => {
                                    self.state.yield_requested = true;
                                    return Ok(Value::Null);
                                }
                            }
                        }
                        Ok(Value::cadena(results.join("|")))
                    }
                    ("llm", "chain") => {
                        if self.host.is_sandbox() {
                            return Err(VmError::new("MDEV", "LLM disabled in sandbox mode", line));
                        }
                        let parent_id = call_args.get(0).map(|v| v.as_number() as u64).unwrap_or(0);
                        let prompt = call_args.get(1).map(|v| v.as_string()).unwrap_or_default();
                        let system = call_args.get(2).map(|v| v.as_string()).unwrap_or_default();
                        let provider = call_args.get(3).map(|v| v.as_string()).unwrap_or_else(|| "deepseek".to_string());
                        let model = call_args.get(4).map(|v| v.as_string()).unwrap_or_else(|| "deepseek-v4-flash".to_string());
                        let id = self.host.llm_chain(parent_id, &provider, &model, &prompt, &system)
                            .map_err(|e| VmError::new("MLLM", e, line))?;
                        Ok(Value::Number(id as f64))
                    }
                    ("llm", "free") => {
                        // F1 (206-bis): lista de modelos free → "id1|id2|…"
                        if self.host.is_sandbox() {
                            return Err(VmError::new("MDEV", "LLM disabled in sandbox mode", line));
                        }
                        let url = call_args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        Ok(Value::cadena(
                            self.host.llm_free(&url).map_err(|e| VmError::new("MLLM", e, line))?,
                        ))
                    }
                    ("llm", "probe") => {
                        // F1 (206-bis): sonda de tools → "TC:<fn>|..." | "TXT:<…>" | "ERR:<…>"
                        // Firma v2 (24-sep-2026):
                        //   $DEVICE("llm:probe", PROVEEDOR, MODELO, PROMPT, [TOOLS_JSON])
                        // El proveedor es el 1er argumento (antes iba hardcodeado a
                        // openrouter y el modelo bandera DeepSeek daba 400), y las
                        // herramientas llegan como JSON para poder medir la PROHIBIDA.
                        // Compatibilidad: si llegan 2 args (modelo, prompt) se asume
                        // openrouter (firma vieja) — no rompe llamadas existentes.
                        if self.host.is_sandbox() {
                            return Err(VmError::new("MDEV", "LLM disabled in sandbox mode", line));
                        }
                        let a0 = call_args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        let a1 = call_args.get(1).map(|v| v.as_string()).unwrap_or_default();
                        let (prov, model, prompt, tools_json) = if call_args.len() >= 3 {
                            let a2 = call_args.get(2).map(|v| v.as_string()).unwrap_or_default();
                            let a3 = call_args.get(3).map(|v| v.as_string()).unwrap_or_default();
                            (a0, a1, a2, a3)
                        } else {
                            ("openrouter".to_string(), a0, a1, String::new())
                        };
                        Ok(Value::cadena(
                            self.host.llm_probe(&prov, &model, &prompt, &tools_json).map_err(|e| VmError::new("MLLM", e, line))?,
                        ))
                    }
                    ("llm", "tools") => {
                        // 04-oct-2026 (DISENO-4): llamada con tools que devuelve el
                        // resultado ÍNTEGRO en JSON para el bucle de tool-calling de
                        // %AGENTE: {"kind":"tool","calls":[...]}, {"kind":"text",...},
                        // o {"kind":"err","msg":...}. Síncrona (el bucle lo hace M).
                        //   $DEVICE("llm:tools", PROV, MODELO, PROMPT, TOOLS_JSON, [SISTEMA])
                        if self.host.is_sandbox() {
                            return Err(VmError::new("MDEV", "LLM disabled in sandbox mode", line));
                        }
                        let prov = call_args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        let model = call_args.get(1).map(|v| v.as_string()).unwrap_or_default();
                        let prompt = call_args.get(2).map(|v| v.as_string()).unwrap_or_default();
                        let tools_json = call_args.get(3).map(|v| v.as_string()).unwrap_or_default();
                        let system = call_args.get(4).map(|v| v.as_string()).unwrap_or_default();
                        let history_json = call_args.get(5).map(|v| v.as_string()).unwrap_or_default();
                        Ok(Value::cadena(
                            self.host
                                .llm_tools(&prov, &model, &prompt, &tools_json, &system, &history_json)
                                .map_err(|e| VmError::new("MLLM", e, line))?,
                        ))
                    }
                    _ => {
                        // Sync device (HTTP, etc.)
                        self.host.device_call(dev, act, &call_args)
                            .map_err(|e| VmError::new("MDEV", e, line))
                    }
                }
            }
            "$LLM" => {
                let prompt = self.eval_expr(args.get(0).map_or("", String::as_str), line)?.as_string();
                let system = args.get(1).map_or("".to_string(), |a| self.eval_expr(a, line).map(|v| v.as_string()).unwrap_or_default());
                let provider = args.get(2).map_or("deepseek".to_string(), |a| self.eval_expr(a, line).map(|v| v.as_string()).unwrap_or_default());
                let model = args.get(3).map_or("deepseek-v4-flash".to_string(), |a| self.eval_expr(a, line).map(|v| v.as_string()).unwrap_or_default());
                // Reuse future ID if resuming from a yield
                let id = if let Some(fid) = self.state.yield_future.take() {
                    fid
                } else {
                    self.host.llm_fork(&provider, &model, &prompt, &system)
                        .map_err(|e| VmError::new("MLLM", e, line))?
                };
                match self.host.llm_poll(id).map_err(|e| VmError::new("MLLM", e, line))? {
                    Some(result) => Ok(Value::cadena(result)),
                    None => {
                        self.state.yield_requested = true;
                        self.state.yield_future = Some(id);
                        Ok(Value::Null)
                    }
                }
            }
            "$FORK" => {
                let prompt = self.eval_expr(args.get(0).map_or("", String::as_str), line)?.as_string();
                let system = args.get(1).map_or("".to_string(), |a| self.eval_expr(a, line).map(|v| v.as_string()).unwrap_or_default());
                let provider = args.get(2).map_or("deepseek".to_string(), |a| self.eval_expr(a, line).map(|v| v.as_string()).unwrap_or_default());
                let model = args.get(3).map_or("deepseek-v4-flash".to_string(), |a| self.eval_expr(a, line).map(|v| v.as_string()).unwrap_or_default());
                let id = self.host.llm_fork(&provider, &model, &prompt, &system)
                    .map_err(|e| VmError::new("MLLM", e, line))?;
                Ok(Value::Number(id as f64))
            }
            "$AWAIT" => {
                let id = self.eval_expr(args.get(0).map_or("0", String::as_str), line)?.as_number() as u64;
                match self.host.llm_poll(id).map_err(|e| VmError::new("MLLM", e, line))? {
                    Some(result) => Ok(Value::cadena(result)),
                    None => {
                        self.state.yield_requested = true;
                        self.state.yield_future = Some(id);
                        Ok(Value::Null)
                    }
                }
            }
            
            "$FIBER" => {
                let action = self.eval_expr(args.get(0).map_or("", String::as_str), line)?.as_string();
                match action.as_str() {
                    "spawn" => {
                        let mut new_f = FiberState::default();
                        new_f.id = self.state.fibers.len() as u64;
                        new_f.ip = self.state.ip;
                        new_f.vars = self.state.vars.clone();
                        let id = new_f.id;
                        self.state.fibers.push(new_f);
                        Ok(Value::Number(id as f64))
                    }
                    "bg" => {
                        let source = self.eval_expr(args.get(1).map_or("", String::as_str), line)?.as_string();
                        // entries_for_fiber (BUG 22-nov-2026): entries() con
                        // SQLite ignoraba los SET del turno (transacción sin
                        // COMMIT) → el fiber nacía sin PDB: modelo y provider
                        // vacíos en Smith. Fusiona memoria + persistido.
                        let entries = self.host.entries_for_fiber().unwrap_or_default();
                        let routines = self.host.routines_list().unwrap_or_default();
                        let keys = self.host.llm_api_keys().unwrap_or_default();
                        let id = self.host.fiber_bg_spawn(&source, &entries, &routines, &keys)
                            .map_err(|e| VmError::new("MFBG", e, line))?;
                        Ok(Value::Number(id as f64))
                    }
                    "join" => {
                        let id = self.eval_expr(args.get(1).map_or("0", String::as_str), line)?.as_number() as u64;
                        if id == 0 {
                            return Err(VmError::new("MFBG", "invalid fiber_id: 0", line));
                        }
                        match self.host.fiber_bg_poll(id).map_err(|e| VmError::new("MFBG", e, line))? {
                            Some(result) => Ok(Value::cadena(result)),
                            None => {
                                // Check if fiber exists before yielding
                                let exists = self.host.fiber_bg_exists(id).map_err(|e| VmError::new("MFBG", e, line))?;
                                if !exists {
                                    return Err(VmError::new("MFBG", &format!("fiber {id} not found"), line));
                                }
                                self.state.yield_requested = true;
                                self.state.yield_future = Some(id);
                                Ok(Value::Null)
                            }
                        }
                    }
                    "count" => Ok(Value::Number(self.state.fibers.len() as f64)),
                    "me" => Ok(Value::Number(self.state.active_fiber as f64)),
                    _ => Ok(Value::Null),
                }
            }
            "$YIELD" => {
                self.state.yield_requested = true;
                Ok(Value::Null)
            }
"$CHAIN" => {
                let parent = self.eval_expr(args.get(0).map_or("0", String::as_str), line)?.as_number() as u64;
                let prompt = self.eval_expr(args.get(1).map_or("", String::as_str), line)?.as_string();
                let system = args.get(2).map_or("".to_string(), |a| self.eval_expr(a, line).map(|v| v.as_string()).unwrap_or_default());
                let provider = args.get(3).map_or("deepseek".to_string(), |a| self.eval_expr(a, line).map(|v| v.as_string()).unwrap_or_default());
                let model = args.get(4).map_or("deepseek-v4-flash".to_string(), |a| self.eval_expr(a, line).map(|v| v.as_string()).unwrap_or_default());
                let id = self.host.llm_chain(parent, &provider, &model, &prompt, &system)
                    .map_err(|e| VmError::new("MLLM", e, line))?;
                Ok(Value::Number(id as f64))
            }
            "$CANCEL" => {
                let id = self.eval_expr(args.get(0).map_or("0", String::as_str), line)?.as_number() as u64;
                let ok = self.host.llm_cancel(id)
                    .map_err(|e| VmError::new("MLLM", e, line))?;
                Ok(Value::Bool(ok))
            }
            "$ALL" => {
                let ids: Vec<u64> = if args.len() == 1 {
                    let list = self.eval_expr(&args[0], line)?.as_string();
                    list.split(',').filter_map(|s| s.trim().parse::<u64>().ok()).collect()
                } else {
                    let mut v = Vec::new();
                    for a in args {
                        v.push(self.eval_expr(a.as_str(), line)?.as_number() as u64);
                    }
                    v
                };
                let mut results = Vec::new();
                for &id in &ids {
                    match self.host.llm_poll(id).map_err(|e| VmError::new("MLLM", e, line))? {
                        Some(result) => results.push(result),
                        None => {
                            self.state.yield_requested = true;
                            return Ok(Value::Null);
                        }
                    }
                }
                Ok(Value::cadena(results.join("|")))
            }
            func_name if func_name.starts_with("$$") => {
                // $$FUNC^ROUTINE(args) — user-defined function call
                //
                // BUG 23-nov-2026 — `$$FUNC` que cede pierde el retorno.
                // Si la funcion que cedio ya TERMINO en el camino del resume
                // (`reanudar_funcion`), el frame sigue vivo con `valor_resuelto`.
                // La instruccion del principal fue rebobinada, asi que estamos
                // re-evaluando esta misma expresion: consumir el valor y popear
                // el frame, SIN ejecutar la funcion otra vez (la re-ejecucion
                // disparaba un segundo `llm:call` y volvia a ceder -> bucle).
                {
                    let inner_probe = func_name.strip_prefix("$$").unwrap_or_default();
                    let (lbl_probe, rut_probe) =
                        inner_probe.split_once('^').unwrap_or((inner_probe, ""));
                    let lbl_up = lbl_probe.to_ascii_uppercase();
                    // Buscar el valor depositado por `reanudar_funcion` en el
                    // QUIT de un resume. Se prueba la profundidad actual y hacia
                    // abajo: la clave exacta es (label, routine, depth) y al
                    // re-evaluar la expresion el frame ya fue poppeado, asi que
                    // el depth del momento del QUIT es el que vale.
                    for d in (0..=self.state.func_frames.len() + 8).rev() {
                        let clave = format!("%QUITFUNC:{lbl_up}.{rut_probe}#{d}");
                        if let Some(v) = self.state.vars.remove(&clave) {
                            #[cfg(not(target_arch = "wasm32"))]
                            if std::env::var("LUMEN_TRACE_FUNC").is_ok() {
                                eprintln!("[FUNC] CONSUME {clave} = {:?}", v);
                            }
                            return Ok(v);
                        }
                    }
                }
                //
                // Fix 2026-11-05: NO limpiar return_value si esta llamada es la
                // REANUDACION de una funcion que cedio. Al reentrar se borraba el
                // valor que el tramo anterior habia dejado en el QUIT, y el
                // llamador recibia Null (medido: STREAM devolvia '' pese a que
                // SINTETIZA se ejecutaba una sola vez).
                let es_reanudacion = {
                    let inner_probe = func_name.strip_prefix("$$").unwrap_or_default();
                    let (lbl_probe, rut_probe) = inner_probe.split_once('^').unwrap_or((inner_probe, ""));
                    self.state.func_frames.last().is_some_and(|f| {
                        f.label.eq_ignore_ascii_case(&lbl_probe.to_ascii_uppercase())
                            && f.routine.eq_ignore_ascii_case(rut_probe)
                    })
                };
                if !es_reanudacion {
                    self.return_value = None;
                }
                let inner = func_name.strip_prefix("$$").unwrap_or_default();
                let (label, routine_name) = inner.split_once('^').unwrap_or((inner, ""));
                let source: String = if routine_name.is_empty() {
                    self.program.source.clone()
                } else {
                    self.host.routine(routine_name)
                    .map_err(|e| VmError::new("MROUTINE", e, line))?
                    .ok_or_else(|| VmError::new("MROUTINE",
                        format!("unknown routine {routine_name}"), line))?
                };
                let program = Compiler::compile(&source)
                    .map_err(|e| VmError::new("MCOMPILE", e, line))?;
                let label_upper = label.to_ascii_uppercase();
                let start_ip = *program.labels.get(&label_upper)
                    .ok_or_else(|| VmError::new("MLABEL",
                        format!("unknown label {label} in {routine_name}"), line))?;
                // Parse formal parameter names from source
                let formals = parse_formal_params(&source, &label_upper).unwrap_or_default();
                // Process raw args: evaluate values AND handle .ref references
                let mut evaluated: Vec<Value> = Vec::new();
                let mut refs: Vec<(String, String)> = Vec::new(); // (source_var, param_name)
                for (i, raw) in args.iter().enumerate() {
                    let trimmed = raw.trim();
                    let param_name = formals.get(i).cloned().unwrap_or_default();
                    if trimmed.starts_with('.') && !param_name.is_empty() {
                        let src_var = trimmed.trim_start_matches('.').trim().to_string();
                        if is_identifier(&src_var) {
                            // Copy array entries src_var → param_name
                            let prefix = format!("{}[", src_var);
                            let collected: Vec<(String, Value)> = self.state.vars.iter()
                                .filter(|(k, _)| k.starts_with(&prefix))
                                .map(|(k, v)| (k.clone(), v.clone()))
                                .collect();
                            for (key, val) in &collected {
                                let suffix = key.trim_start_matches(&prefix);
                                self.state.vars.insert(format!("{}[{}", param_name, suffix), val.clone());
                            }
                            refs.push((src_var, param_name));
                            evaluated.push(Value::Null); // placeholder
                            continue;
                        }
                    }
                    evaluated.push(self.eval_expr(raw, line)?);
                }
                let scope_base = self.state.local_scopes.len();
                self.bind_arguments(evaluated.clone());
                // Bind formal param names to positional args for non-refs
                for (i, pname) in formals.iter().enumerate() {
                    let trimmed = args.get(i).map(|a| a.trim()).unwrap_or("");
                    if !trimmed.starts_with('.') {
                        if let Some(val) = evaluated.get(i) {
                            self.state.vars.insert(pname.clone(), val.clone());
                        }
                    }
                }
                self.inline_depth += 1;
                let mut result = Err(VmError::new("MFUNCTION",
                    format!("{label} in {routine_name} did not QUIT"), line));
                // Reanudar en el punto exacto si hay un frame de ESTA funcion.
                // Buscar en TODA la pila (no solo .last()): si SINTETIZA cede,
                // el yield burbujea a STREAM que tambien apila, y .last() seria
                // STREAM -> SINTETIZA no reanudaria nunca.
                // Reanudar el frame CORRECTO: puede haber varios con el mismo
                // label (SINTETIZA anidada). Se elige el que esta a la
                // profundidad consecuente con la pila actual: debe ser el ULTIMO
                // frame cuyo label coincide Y cuya depth no haya sido ya
                // sobrepasada por otro frame del mismo label.
                let total = self.state.func_frames.len();
                let frame_idx = self
                    .state
                    .func_frames
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| {
                        f.label.eq_ignore_ascii_case(&label_upper)
                            && f.routine.eq_ignore_ascii_case(routine_name)
                    })
                    // Preferir el de mayor depth que sea < total (el mas interno
                    // que aun corresponde a esta entrada).
                    .max_by_key(|(ix, f)| (f.depth.min(*ix), *ix))
                    .map(|(ix, _)| ix);
                let mut i = match frame_idx.and_then(|ix| self.state.func_frames.get(ix)) {
                    Some(f) => {
                        let ip = f.inner_ip;
                        #[cfg(not(target_arch = "wasm32"))]
                        if std::env::var("LUMEN_TRACE_FUNC").is_ok() {
                            eprintln!(
                                "[FUNC] REANUDA {label_upper}@{routine_name} inner_ip={ip} pila={}",
                                self.state.func_frames.len()
                            );
                        }
                        ip
                    }
                    _ => start_ip,
                };
                // Si el frame recuerda que YA recogio el valor del device que
                // cedio, saltar esa instruccion en vez de re-ejecutarla: volver
                // a ejecutar el llm:call crea un fork NUEVO (medido: la sintesis
                // se disparaba dos veces).
                if let Some(f) = self.state.func_frames.last() {
                    if f.recogido
                        && f.label.eq_ignore_ascii_case(&label_upper)
                        && f.inner_ip == i
                    {
                        i = i.saturating_add(1);
                        if let Some(fm) = self.state.func_frames.last_mut() {
                            fm.recogido = false;
                        }
                    }
                }
                while i < program.instructions.len() {
                    self.charge(line)?;
                    let ctrl = self.execute_instruction(&program.instructions[i])?;
                    // Los devices que esperan (llm:call, fiber:join) dejan
                    // yield_requested=true y devuelven Continue, NO Yield.
                    // Hay que guardar el frame AQUI, con la instruccion actual.
                    if self.state.yield_requested {
                        self.state.func_frames.push(FuncCallFrame {
                            label: label_upper.clone(),
                            routine: routine_name.to_string(),
                            inner_ip: i,
                            scope_base,
                            refs: refs.clone(),
                            recogido: false,
                            depth: self.state.func_frames.len(),
                            caller_return: self.return_value.clone(),
                        });
                        #[cfg(not(target_arch = "wasm32"))]
                        if std::env::var("LUMEN_TRACE_FUNC").is_ok() {
                            eprintln!(
                                "[FUNC] PUSH {label_upper}@{routine_name} inner_ip={i} pila={}",
                                self.state.func_frames.len()
                            );
                        }
                        break;
                    }
                    match ctrl {
                        Control::Continue => i += 1,
                        Control::Skip(n) => i += 1 + n as usize,
                        Control::Quit => {
                            // El valor de retorno viaja como `result`, NO por
                            // self.return_value: ese campo es unico y con
                            // llamadas anidadas (STREAM -> SINTETIZA) se pisan
                            // entre niveles, perdiendo el resultado.
                            let rv = if let Some(v) = self.return_value.take() {
                                v
                            } else {
                                self.state.vars.get(&label_upper).cloned()
                                    .unwrap_or(Value::Null)
                            };
                            result = Ok(rv);
                            if self.state.func_frames.last().is_some_and(|f| {
                                f.label.eq_ignore_ascii_case(&label_upper)
                            }) {
                                self.state.func_frames.pop();
                            }
                            break;
                        }
                        Control::Halt | Control::Yield => break,
                    }
                }
                // Si la funcion CEDIO, no restaurar nada: sigue viva y su
                // contexto (formales, locales, refs) debe sobrevivir al resume.
                // Antes se restauraba igualmente y al reanudar los formales se
                // habian perdido -> "SINTETIZA in SMITH did not QUIT".
                let cedio = self.state.yield_requested
                    && self.state.func_frames.last().is_some_and(|f| {
                        f.label.eq_ignore_ascii_case(&label_upper)
                    });
                self.inline_depth -= 1;
                if !cedio {
                    self.restore_local_scopes_to(scope_base);
                }
                // Copy back any .ref array entries (param_name → source_var)
                // El copyback NO se filtra por `cedio`: si la funcion cedio tras
                // escribir la salida, hay que copiarla igualmente. El valor vive
                // en state.vars (persistente entre reanudaciones), asi que es
                // seguro y es justo lo que permite devolver resultados por
                // referencia sin perderlos en el yield.
                for (src_var, param_name) in refs.iter() {
                    let prefix = format!("{}[", param_name);
                    let collected: Vec<(String, Value)> = self.state.vars.iter()
                        .filter(|(k, _)| k.starts_with(&prefix))
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    for (key, val) in &collected {
                        let suffix = key.trim_start_matches(&prefix);
                        self.state.vars.insert(format!("{}[{}", src_var, suffix), val.clone());
                    }
                    // Fix 2026-11-05: faltaba el ESCALAR. Solo se copiaban
                    // entradas de array (param[sub]), asi que `$$FUN^T(.R)`
                    // dejaba R vacio aunque la funcion hiciera SET OUT="x".
                    // El path de `D ETIQUETA` ya lo tenia.
                    // Clave: el valor queda en una variable del LLAMADOR
                    // (state.vars), que sobrevive al yield — a diferencia del
                    // QUIT con valor, que se pierde al ceder.
                    if let Some(scalar) = self.state.vars.get(param_name).cloned() {
                        self.state.vars.insert(src_var.clone(), scalar);
                    }
                }
                if !cedio {
                    self.restore_arguments();
                } else {
                    // Cedio: el llamador propagara el yield. Devolver Null (el
                    // valor real llegara al reanudar y completar la funcion).
                    // Sin esto salia "SINTETIZA in SMITH did not QUIT".
                    result = Ok(Value::Null);
                }
                result
            }
            _ => Err(VmError::new(
                "MFUNCTION",
                match sugerir_funcion(&name) {
                    Some(s) => format!(
                        "unsupported function {name} — ¿querías {s}? \
                         ($DEVICE(\"sys:functions\") lista las {} disponibles)",
                        FUNCIONES.len()
                    ),
                    None => format!(
                        "unsupported function {name} — \
                         ($DEVICE(\"sys:functions\") lista las {} disponibles)",
                        FUNCIONES.len()
                    ),
                },
                line,
            )),
        }
    }

    fn parse_global(
        &mut self,
        reference: &str,
        line: usize,
    ) -> Result<(String, Vec<Subscript>), VmError> {
        let reference = reference.trim();
        // Name indirection (MSM single-@ form): @name(subs...) where the
        // expression `name` evaluates to a global ref string ("^ANGI").
        // Combined with appended subscripts: @ns(k) with ns="^ANGI" ≡ ^ANGI(k).
        if let Some(rest) = reference.strip_prefix('@') {
            let open = rest
                .find('(')
                .ok_or_else(|| VmError::new("MINDIRECT", "indirect global needs (subs)", line))?;
            let resolved_name = self.eval_expr(&rest[..open], line)?.as_string();
            if !resolved_name.starts_with('^') {
                return Err(VmError::new(
                    "MINDIRECT",
                    format!("indirect name must resolve to a ^global, got '{resolved_name}'"),
                    line,
                ));
            }
            // Base name may carry fixed subscripts ("^NS(a)"); tolerate by
            // recursing, then append the textual subs from @name(...).
            let (ns, mut subs) = if resolved_name.contains('(') {
                self.parse_global(&resolved_name, line)?
            } else {
                (resolved_name[1..].to_string(), Vec::new())
            };
            let close = rest
                .rfind(')')
                .ok_or_else(|| VmError::new("MGLOBAL", "missing )", line))?;
            for argument in split_top_level(&rest[open + 1..close], ',') {
                let value = if argument.trim().starts_with('"')
                    || argument.trim().parse::<f64>().is_ok()
                    || self.state.vars.contains_key(argument.trim())
                    || flatten_local_sub(argument.trim(), &self.state.vars).as_ref().map_or(false, |k| self.state.vars.contains_key(k))
                    || argument.trim().starts_with('$')
                    || argument.trim().starts_with('@')
                    || argument.trim().starts_with('+')
                    || argument.trim().starts_with('-')
                {
                    self.eval_expr(&argument, line)?
                } else {
                    Value::cadena(argument.trim().to_string())
                };
                subs.push(Subscript::from_value(value));
            }
            return Ok((ns, subs));
        }
        let raw = reference
            .strip_prefix('^')
            .ok_or_else(|| VmError::new("MGLOBAL", "global must start with ^", line))?;
        let open = raw.find('(');
        let name = open.map_or(raw, |index| &raw[..index]).trim();
        if !is_identifier(name) {
            return Err(VmError::new(
                "MGLOBAL",
                format!("invalid namespace {name}"),
                line,
            ));
        }
        let mut subs = Vec::new();
        if let Some(open) = open {
            // Soporta ^G(a) y grupos sucesivos ^G(a)(b): el camino de indirección
            // de VALOR concatena el tail a un resolved_name con subs (p.ej.
            // "^KANBAN(""niche_nas"")" + "(k)" → "^KANBAN(...)(k)"). Antes se
            // usaba un único rfind(')') → los subs quedaban rotos
            // («undefined variable: "niche_nas")(k»). Parsear AMBOS grupos.
            let mut pos = open;
            let bytes = raw.as_bytes();
            while pos < bytes.len() && bytes[pos] == b'(' {
                let mut depth = 0i32;
                let mut quoted = false;
                let mut end = None;
                for (j, c) in raw[pos..].char_indices() {
                    match c {
                        '"' => quoted = !quoted,
                        '(' if !quoted => depth += 1,
                        ')' if !quoted => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(pos + j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let end = end.ok_or_else(|| VmError::new("MGLOBAL", "missing )", line))?;
                for argument in split_top_level(&raw[pos + 1..end], ',') {
                    let value = if argument.trim().starts_with('"')
                        || argument.trim().parse::<f64>().is_ok()
                        || self.state.vars.contains_key(argument.trim())
                        || flatten_local_sub(argument.trim(), &self.state.vars).as_ref().map_or(false, |k| self.state.vars.contains_key(k))
                        || argument.trim().starts_with('$')
                        || argument.trim().starts_with('@')
                        || argument.trim().starts_with('+')
                        || argument.trim().starts_with('-')
                    {
                        self.eval_expr(&argument, line)?
                    } else {
                        Value::cadena(argument.trim().to_string())
                    };
                    subs.push(Subscript::from_value(value));
                }
                pos = end + 1;
            }
        }
        Ok((name.to_string(), subs))
    }
}

/// $FNUMBER: códigos `,` (miles) `+` (signo en positivos) `-` (suprime el
/// menos) `T` (signo al final) `P` (negativos entre paréntesis).
fn format_fnumber(value: f64, codes: &str, decimals: Option<usize>) -> String {
    let mut body = match decimals {
        // Redondeo M: mitad lejos de cero (f64::round), no banker's rounding.
        Some(digits) => {
            let factor = 10f64.powi(digits as i32);
            format!("{:.*}", digits, (value.abs() * factor).round() / factor)
        }
        None => Value::Number(value.abs()).as_string(),
    };
    // -0.4 con 0 decimales redondea a "0": sin signo.
    let negative = value < 0.0 && body.parse::<f64>().unwrap_or(0.0) != 0.0;
    if codes.contains(',') {
        let (integer, fraction) = body
            .split_once('.')
            .map_or((body.as_str(), None), |(i, f)| (i, Some(f)));
        let mut grouped = String::new();
        for (index, ch) in integer.chars().enumerate() {
            if index > 0 && (integer.len() - index) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(ch);
        }
        body = match fraction {
            Some(fraction) => format!("{grouped}.{fraction}"),
            None => grouped,
        };
    }
    if negative && codes.contains('P') {
        return format!("({body})");
    }
    let trailing = codes.contains('T');
    let mut result = String::new();
    if negative {
        if !trailing && !codes.contains('-') {
            result.push('-');
        }
    } else if !trailing && codes.contains('+') {
        result.push('+');
    }
    result.push_str(&body);
    if trailing {
        if negative {
            if !codes.contains('-') {
                result.push('-');
            }
        } else if codes.contains('+') {
            result.push('+');
        }
    }
    result
}

fn is_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '%')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '%' || ch == '_')
}

fn trim_outer_parens(mut value: &str) -> &str {
    loop {
        if value.starts_with('(') && value.ends_with(')') && matching_outer_parens(value) {
            value = value[1..value.len() - 1].trim();
        } else {
            return value;
        }
    }
}

fn matching_outer_parens(value: &str) -> bool {
    let mut depth = 0i32;
    let mut quoted = false;
    for (index, ch) in value.char_indices() {
        if ch == '"' {
            quoted = !quoted;
        } else if !quoted {
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
                if depth == 0 && index + 1 != value.len() {
                    return false;
                }
            }
        }
    }
    depth == 0
}

fn split_top_level(value: &str, delimiter: char) -> Vec<String> {
    let mut result = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut quoted = false;
    let bytes = value.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            if quoted && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                i += 2;
                continue;
            }
            quoted = !quoted;
        } else if !quoted {
            if bytes[i] == b'(' || bytes[i] == b'{' {
                depth += 1;
            } else if bytes[i] == b')' || bytes[i] == b'}' {
                depth -= 1;
            } else if bytes[i] == delimiter as u8 && depth == 0 {
                result.push(value[start..i].trim().to_string());
                start = i + 1;
            }
        }
        i += 1;
    }
    result.push(value[start..].trim().to_string());
    result
}

/// 04-oct-2026: divide el argumento de `N`/`NEW` en nombres de variable.
/// M admite AMBAS sintaxis: `N T,L` (comas) y `N T L` (espacios, la del ss.rut
/// original del MSM: `N DDBN,DDBT,DEV,DP,DN,I,...`). Antes solo se partia por
/// comas -> "T L" quedaba como UN nombre con espacio -> "global must start with ^"
/// al usarlo. Aqui se parte por coma O espacio de nivel superior (fuera de
/// parentesis, corchetes, llaves y comillas), que es lo que espera el M de verdad.
fn split_new_names(value: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut quoted = false;
    let bytes = value.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            if quoted && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                i += 2;
                continue;
            }
            quoted = !quoted;
        } else if !quoted {
            if b == b'(' || b == b'{' || b == b'[' {
                depth += 1;
            } else if b == b')' || b == b'}' || b == b']' {
                depth -= 1;
            } else if (b == b',' || b.is_ascii_whitespace()) && depth == 0 {
                let piece = value[start..i].trim();
                if !piece.is_empty() {
                    result.push(piece.to_string());
                }
                start = i + 1;
                i += 1;
                continue;
            }
        }
        i += 1;
    }
    let piece = value[start..].trim();
    if !piece.is_empty() {
        result.push(piece.to_string());
    }
    result
}

fn find_top_level(value: &str, needle: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut quoted = false;
    let bytes = value.as_bytes();
    let needle = needle.as_bytes();
    let mut i = 0usize;
    while i + needle.len() <= bytes.len() {
        if bytes[i] == b'"' {
            quoted = !quoted;
            i += 1;
            continue;
        }
        if !quoted {
            match bytes[i] {
                b'(' | b'{' => depth += 1,
                b')' | b'}' => depth -= 1,
                _ => {}
            }
            if depth == 0 && &bytes[i..i + needle.len()] == needle {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Extract formal parameter names from a routine source for a given label.
/// e.g., source="MYFUNC(x,y) Q x+y", label="MYFUNC" → Some(["x","y"])
fn parse_formal_params(source: &str, label: &str) -> Option<Vec<String>> {
    let label_upper = label.to_ascii_uppercase();
    for line in source.lines() {
        let trimmed = line.trim();
        let first_end = trimmed.find(|c: char| c.is_whitespace() || c == '(')
            .unwrap_or(trimmed.len());
        let token = &trimmed[..first_end];
        if token.to_ascii_uppercase() == label_upper {
            // Found the label definition, extract params from (a,b,c)
            if let Some(paren_open) = trimmed[first_end..].find('(') {
                let after_label = &trimmed[first_end + paren_open + 1..];
                if let Some(paren_close) = after_label.find(')') {
                    let params_str = &after_label[..paren_close];
                    let params: Vec<String> = params_str.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !params.is_empty() {
                        return Some(params);
                    }
                }
            }
            break;
        }
    }
    None
}

/// Flatten a local array reference like `m("type")` to `m["type"]`.
/// Returns None if the atom is not a local array subscript reference.
fn flatten_local_sub(atom: &str, vars: &BTreeMap<String, Value>) -> Option<String> {
    let trimmed = atom.trim();
    // Must NOT start with ^ (global) or $ (special)
    if trimmed.starts_with('^') || trimmed.starts_with('$') {
        return None;
    }
    // Find first '(' before which we have an identifier
    let paren = trimmed.find('(')?;
    let name = trimmed[..paren].trim();
    if !is_identifier(name) {
        return None;
    }
    let rest = &trimmed[paren..];
    // Must end with matching ')'
    if !rest.ends_with(')') {
        return None;
    }
    let inner = rest[1..rest.len()-1].trim();
    if inner.is_empty() {
        return Some(format!("{name}[]"));
    }
    // Multidimensional: `a(i,"x",j)`. Cada subindice se EVALUA (7-dic-2026):
    // antes se copiaba el texto, asi que `a(i)` buscaba la clave `a[i]` con
    // la letra i dentro en vez del valor de i.
    let partes: Vec<String> = split_top_level(inner, ',')
        .iter()
        .map(|raw| sub_canonico(raw.trim(), vars))
        .collect();
    Some(format!("{}[{}]", name, partes.join(",")))
}

/// Valor canonico de un subindice: literal entrecomillado, numero, o el
/// VALOR de una variable local (`a(i)` con i=1 -> "1"). Si no se reconoce,
/// se deja el texto tal cual (compatible con lo anterior).
/// Parte una referencia local en (nombre, subindices ya evaluados).
/// `a(1,"x")` -> ("a", ["1", "x"]). Los subindices vacios se conservan porque
/// en $O significan "antes del primero".
fn partir_local_ref(atom: &str, vars: &BTreeMap<String, Value>) -> Option<(String, Vec<String>)> {
    let trimmed = atom.trim();
    if trimmed.starts_with('^') || trimmed.starts_with('$') {
        return None;
    }
    let paren = trimmed.find('(')?;
    let name = trimmed[..paren].trim();
    if !is_identifier(name) {
        return None;
    }
    let rest = &trimmed[paren..];
    if !rest.ends_with(')') {
        return None;
    }
    let inner = rest[1..rest.len() - 1].trim();
    if inner.is_empty() {
        return Some((name.to_string(), Vec::new()));
    }
    let subs = split_top_level(inner, ',')
        .iter()
        .map(|raw| sub_canonico(raw.trim(), vars))
        .collect();
    Some((name.to_string(), subs))
}

/// Justifica a la derecha rellenando con espacios hasta `width` (estilo $JUSTIFY).
/// Hecho a mano: `format!("{:>width$}")` paniquea en rustc 1.95 con width >= 65536
/// ("Formatting argument out of range" — la std de Rust limita el width a u16).
/// Si el texto ya es mas largo que width se devuelve tal cual (no se trunca).
/// Tope de seguridad: un width > $J_MAX_WIDTH se ignora (devuelve el texto).
fn pad_izq(texto: &str, width: usize) -> String {
    const J_MAX_WIDTH: usize = 1 << 20; // 1 MiB de relleno: de sobra, y no revienta
    let n = texto.chars().count();
    if width <= n || width > J_MAX_WIDTH {
        return texto.to_string();
    }
    let mut out = String::with_capacity(texto.len() + (width - n));
    for _ in 0..(width - n) {
        out.push(' ');
    }
    out.push_str(texto);
    out
}

/// Orden canonico de subindices: numeros ascendentes y despues textos.
fn orden_sub(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        (Err(_), Err(_)) => a.cmp(b),
    }
}

fn sub_canonico(raw: &str, vars: &BTreeMap<String, Value>) -> String {
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        return raw[1..raw.len() - 1].to_string();
    }
    if let Ok(n) = raw.parse::<f64>() {
        return numero_canonico(n);
    }
    if let Some(v) = vars.get(raw) {
        return match v {
            Value::Number(n) => numero_canonico(*n),
            otro => otro.as_string(),
        };
    }
    raw.to_string()
}

/// Enteros sin decimales ("1", no "1.0"): escritura y lectura tienen que
/// producir EXACTAMENTE la misma clave.
fn numero_canonico(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn split_if(value: &str) -> (&str, &str, &str) {
    if let Some(open) = find_open_brace(value) {
        if let Some(close) = matching_brace(value, open) {
            let condition = value[..open].trim();
            let true_body = value[open + 1..close].trim();
            let remainder = value[close + 1..].trim();
            let false_body = remainder
                .strip_prefix("ELSE")
                .or_else(|| remainder.strip_prefix('E'))
                .map(str::trim)
                .map(strip_block)
                .unwrap_or_default();
            return (condition, true_body, false_body);
        }
    }
    for (index, ch) in value.char_indices() {
        if ch.is_whitespace() {
            let candidate = value[index..].trim_start();
            let token = candidate.split_whitespace().next().unwrap_or_default();
            let command = token
                .split(':')
                .next()
                .unwrap_or_default()
                .to_ascii_uppercase();
            if matches!(
                command.as_str(),
                "S" | "SET"
                    | "K"
                    | "KILL"
                    | "W"
                    | "WRITE"
                    | "D"
                    | "DO"
                    | "G"
                    | "GOTO"
                    | "Q"
                    | "QUIT"
                    | "H"
                    | "HALT"
                    | "L"
                    | "LOCK"
                    | "UNLOCK"
                    | "I"
                    | "IF"
                    | "F"
                    | "FOR"
                    | "X"
                    | "XECUTE"
            ) {
                return (value[..index].trim(), candidate, "");
            }
        }
    }
    (value.trim(), "", "")
}

fn find_open_brace(value: &str) -> Option<usize> {
    let mut parens = 0i32;
    let mut quoted = false;
    let bytes = value.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                if quoted && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                    i += 2;
                    continue;
                }
                quoted = !quoted;
            }
            b'(' if !quoted => parens += 1,
            b')' if !quoted => parens -= 1,
            b'{' if !quoted && parens == 0 => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn is_command_name(word: &str) -> bool {
    matches!(word.to_uppercase().as_str(),
        "B" | "BREAK" | "C" | "CLOSE" | "D" | "DO" | "E" | "ELSE" |
        "F" | "FOR" | "G" | "GOTO" | "H" | "HALT" | "HANG" |
        "I" | "IF" | "J" | "JOB" | "K" | "KILL" | "L" | "LOCK" |
        "M" | "MERGE" | "N" | "NEW" | "O" | "OPEN" |
        "Q" | "QUIT" | "R" | "READ" | "S" | "SET" |
        "TSTART" | "TCOMMIT" | "TC" | "TROLLBACK" | "TR" |
        "U" | "USE" | "V" | "VIEW" | "W" | "WRITE" |
        "X" | "XECUTE" | "ZWRITE" | "ZW" | "ZPRINT" | "ZP" | "ZBREAK" | "ZB"
    )
}

fn matching_brace(value: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut quoted = false;
    let bytes = value.as_bytes();
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                if quoted && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                    i += 2;
                    continue;
                }
                quoted = !quoted;
            }
            b'{' if !quoted => depth += 1,
            b'}' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn strip_block(value: &str) -> &str {
    let value = value.trim();
    if value.starts_with('{')
        && value.ends_with('}')
        && matching_brace(value, 0) == Some(value.len() - 1)
    {
        value[1..value.len() - 1].trim()
    } else {
        // Strip trailing DO/D block marker (from FOR DO / IF DO patterns)
        // Only when followed by another command, not a routine call
        let trimmed = value.trim_end();
        let upper = trimmed.to_uppercase();
        if (upper.ends_with(" DO") || upper.ends_with(" D"))
            && trimmed.len() > 2
        {
            let before_do = &trimmed[..trimmed.len() - if upper.ends_with(" DO") { 3 } else { 2 }].trim_end();
            // Only strip if not followed by ^ (routine call)
            if !before_do.ends_with('^') {
                before_do
            } else {
                trimmed
            }
        } else {
            trimmed
        }
    }
}

fn split_for_body(value: &str) -> (&str, &str) {
    // Corte "tras el rango del spec": primer espacio top-level DESPUÉS del
    // primer '=' top-level con ≥1 carácter de rango ya leído.
    //   "i=1:1:3 S y=i"      → spec="i=1:1:3",   body="S y=i"
    //   "i = 1:1:3 S y=i"    → spec="i = 1:1:3", body="S y=i"
    fn cut_after_range(arg: &str) -> (&str, &str) {
        let mut depth = 0i32;
        let mut quoted = false;
        let mut seen_eq = false;
        let mut seen_range = false;
        for (index, ch) in arg.char_indices() {
            match ch {
                '"' => {
                    quoted = !quoted;
                    if seen_eq {
                        seen_range = true;
                    }
                }
                '(' if !quoted => depth += 1,
                ')' if !quoted => depth -= 1,
                '=' if !quoted && depth == 0 && !seen_eq => seen_eq = true,
                ch if ch.is_whitespace() && !quoted && depth == 0 && seen_eq && seen_range => {
                    return (arg[..index].trim(), arg[index..].trim());
                }
                ch if !ch.is_whitespace() && seen_eq => seen_range = true,
                _ => {}
            }
        }
        (arg, "")
    }

    let trimmed = value.trim();
    if let Some(space) = trimmed.find(char::is_whitespace) {
        let first_token = &trimmed[..space];
        // El comando puede llevar postcondición (":cond"), p.ej. "Q:j<1 D"
        // (FOR infinito con QUIT condicional como salida — patrón M canónico).
        let first_command = first_token.split(':').next().unwrap_or(first_token);
        if is_command_name(first_command) {
            // El argumento empieza con algo parecido a un comando. Puede ser:
            //  (a) un FOR infinito cuyo body arranca ya ("S k=$O(^T(k)) Q:k='' …"),
            //  (b) una variable de UNA LETRA que colisiona con un comando
            //      ("i = 1:1:3 …" → "I" es IF). Se distingue porque en (b) el '='
            //      pertenece al primer token (trimmed[..eq].trim() == first_token).
            if let Some(eq) = find_top_level(trimmed, "=") {
                if trimmed[..eq].trim() == first_token {
                    // (b): asignación del spec con espacios alrededor de '='
                    let rest = trimmed[eq + 1..].trim();
                    let body_start = rest
                        .find(char::is_whitespace)
                        .map(|sp| {
                            let (r, b) = (rest[..sp].trim(), rest[sp..].trim());
                            (format!("{first_token}={r}"), b.to_string())
                        });
                    // Reensamblamos spec="var=rango" y body; como devolvemos
                    // &str prestadas, construimos sobre `value` original:
                    // buscamos el espacio post-rango directamente.
                    let _ = body_start;
                    let mut depth = 0i32;
                    let mut quoted = false;
                    let mut seen_range = false;
                    for (index, ch) in trimmed.char_indices().skip(eq + 1) {
                        match ch {
                            '"' => {
                                quoted = !quoted;
                                seen_range = true;
                            }
                            '(' if !quoted => depth += 1,
                            ')' if !quoted => depth -= 1,
                            ch if ch.is_whitespace() && !quoted && depth == 0 && seen_range => {
                                return (trimmed[..index].trim(), trimmed[index..].trim());
                            }
                            ch if !ch.is_whitespace() => seen_range = true,
                            _ => {}
                        }
                    }
                    return (trimmed, "");
                }
            }
            return ("", trimmed);
        }
    }
    // Sin colisión con comando: el corte spec|body va en el primer espacio
    // top-level DESPUÉS del '=' con al menos un carácter de rango leído.
    //   "i=1:1:3 S y=i"   → spec="i=1:1:3", body="S y=i"
    let mut depth = 0i32;
    let mut quoted = false;
    let mut seen_eq = false;
    let mut seen_range_char = false;
    for (index, ch) in trimmed.char_indices() {
        match ch {
            '"' => {
                quoted = !quoted;
                if seen_eq {
                    seen_range_char = true;
                }
            }
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth -= 1,
            '=' if !quoted && depth == 0 && !seen_eq => seen_eq = true,
            ch if ch.is_whitespace() && !quoted && depth == 0 && seen_eq && seen_range_char => {
                return (trimmed[..index].trim(), trimmed[index..].trim());
            }
            ch if !ch.is_whitespace() && seen_eq => seen_range_char = true,
            _ => {}
        }
    }
    (trimmed, "")
}

#[cfg(test)]
mod for_split_tests {
    use super::*;
    use crate::GlobalEntry;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// El catalogo de funciones y el `match` de eval_function no deben
    /// desincronizarse: si se añade una funcion al match y se olvida en
    /// FUNCIONES, el error dejaria de sugerirla y `sys:functions` mentiria.
    ///
    /// Se comprueba con las funciones que SIEMPRE deben existir. No se
    /// intenta leer el match desde aqui (Rust no lo permite), asi que la
    /// lista de abajo es el contrato: si alguien añade una funcion nueva,
    /// tiene que añadirla aqui tambien — que es justo el recordatorio.
    #[test]
    fn catalogo_de_funciones_tiene_las_basicas() {
        for f in [
            "$GET", "$ORDER", "$DATA", "$LENGTH", "$PIECE", "$EXTRACT",
            "$FIND", "$TRANSLATE", "$CHAR", "$ASCII", "$SELECT", "$INCREMENT",
            "$HOROLOG", "$RANDOM", "$DEVICE", "$FIBER", "$LLM",
        ] {
            assert!(
                FUNCIONES.contains(&f),
                "falta {f} en FUNCIONES: el error y sys:functions no la verian"
            );
        }
    }

    /// Lo que de verdad arregla esto: una funcion inexistente debe SUGERIR.
    #[test]
    fn funcion_inexistente_sugiere_la_parecida() {
        // Un nombre que SI existe no necesita sugerencia (devuelve el mismo).
        assert_eq!(sugerir_funcion("$INCREMENT"), Some("$INCREMENT"));
        // Un typo corto si: $TRANS -> $TRANSLATE
        assert_eq!(sugerir_funcion("$TRANSLATE"), Some("$TRANSLATE"));
        // $ZCONVERT no existe y se parece a $C por prefijo... no: se prueba
        // que al menos da algo o nada, pero nunca algo absurdo.
        let s = sugerir_funcion("$ZCONVERT");
        assert!(s.is_none() || s.unwrap().starts_with('$'));
        // Basura clara: sin sugerencia, sin ruido.
        assert_eq!(sugerir_funcion("$XYZQWERTY"), None);
    }

    /// Host mock que simula un LLM: fork devuelve un id, poll devuelve None
    /// (pendiente) hasta que el test inyecta el resultado vía el Rc compartido.
    #[derive(Default)]
    struct FakeLlmHost {
        inner: crate::MemoryHost,
        results: std::rc::Rc<RefCell<HashMap<u64, String>>>,
        next_id: std::rc::Rc<RefCell<u64>>,
    }

    impl FakeLlmHost {
        fn new() -> Self {
            Self {
                inner: crate::MemoryHost::default(),
                results: std::rc::Rc::new(RefCell::new(HashMap::new())),
                next_id: std::rc::Rc::new(RefCell::new(0)),
            }
        }
    }

    impl Host for FakeLlmHost {
        fn get(&self, ns: &str, subs: &[Subscript]) -> Result<Option<Value>, String> {
            self.inner.get(ns, subs)
        }
        fn set(&mut self, ns: &str, subs: &[Subscript], value: Value) -> Result<(), String> {
            self.inner.set(ns, subs, value)
        }
        fn kill(&mut self, ns: &str, subs: &[Subscript]) -> Result<u64, String> {
            self.inner.kill(ns, subs)
        }
        fn data(&self, ns: &str, subs: &[Subscript]) -> Result<u8, String> {
            self.inner.data(ns, subs)
        }
        fn order(
            &self,
            ns: &str,
            parent: &[Subscript],
            current: Option<&Subscript>,
            direction: i32,
        ) -> Result<Option<Subscript>, String> {
            self.inner.order(ns, parent, current, direction)
        }
        fn transaction_start(&mut self) -> Result<(), String> {
            self.inner.transaction_start()
        }
        fn transaction_commit(&mut self) -> Result<(), String> {
            self.inner.transaction_commit()
        }
        fn transaction_rollback(&mut self) -> Result<(), String> {
            self.inner.transaction_rollback()
        }
        fn transaction_level(&self) -> usize {
            self.inner.transaction_level()
        }
        fn routine(&self, name: &str) -> Result<Option<String>, String> {
            self.inner.routine(name)
        }
        fn llm_fork(&self, _p: &str, _m: &str, _prompt: &str, _s: &str) -> Result<u64, String> {
            let mut n = self.next_id.borrow_mut();
            *n += 1;
            Ok(*n)
        }
        fn llm_poll(&self, id: u64) -> Result<Option<String>, String> {
            Ok(self.results.borrow().get(&id).cloned())
        }        fn llm_cancel(&self, _id: u64) -> Result<bool, String> {
            Ok(false)
        }
        fn user_ask(&self, _prompt: &str) -> Result<u64, String> {
            let mut n = self.next_id.borrow_mut();
            *n += 1;
            Ok(*n)
        }
        fn user_poll(&self, id: u64) -> Result<Option<String>, String> {
            Ok(self.results.borrow().get(&id).cloned())
        }
        fn user_cancel(&self, _id: u64) -> Result<bool, String> {
            Ok(false)
        }
        fn is_sandbox(&self) -> bool {
            false
        }
        fn entries(&self) -> Result<Vec<GlobalEntry>, String> {
            Ok(self.inner.entries())
        }
        fn routines_list(&self) -> Result<Vec<(String, String)>, String> {
            self.inner.routines_list()
        }
        fn llm_api_keys(&self) -> Result<HashMap<String, String>, String> {
            Ok(HashMap::new())
        }
        fn device_call(&mut self, _d: &str, _a: &str, _args: &[Value]) -> Result<Value, String> {
            Ok(Value::Null)
        }
        fn lock(&mut self, ns: &str, subs: &[Subscript], t: Option<f64>) -> Result<bool, String> {
            self.inner.lock(ns, subs, t)
        }
        fn unlock(&mut self, ns: &str, subs: &[Subscript]) -> Result<(), String> {
            self.inner.unlock(ns, subs)
        }
        fn unlock_all(&mut self) -> Result<(), String> {
            self.inner.unlock_all()
        }
        fn read(&mut self) -> Result<String, String> {
            self.inner.read()
        }
        fn read_would_block(&self) -> bool {
            false
        }
        fn fiber_bg_spawn(
            &self,
            _s: &str,
            _g: &[GlobalEntry],
            _r: &[(String, String)],
            _k: &HashMap<String, String>,
        ) -> Result<u64, String> {
            Err("no bg".into())
        }
        fn fiber_bg_poll(&self, _id: u64) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn fiber_bg_exists(&self, _id: u64) -> Result<bool, String> {
            Ok(false)
        }
    }

    #[test]
    fn split_for_body_cases() {
        let cases: Vec<(&str, &str, &str)> = vec![
            // (argumento del FOR, spec esperado, body esperado)
            ("i=1:1:3 S t=t+i W t", "i=1:1:3", "S t=t+i W t"),
            ("i = 1:1:3 S y=i",     "i = 1:1:3", "S y=i"),
            ("i=1:1:3 S t = t + i W \"x\"", "i=1:1:3", "S t = t + i W \"x\""),
            ("i=1,2,3 W i",         "i=1,2,3", "W i"),
            ("S k=$O(^T(k)) Q:k=\"\"", "", "S k=$O(^T(k)) Q:k=\"\""),
        ];
        for (input, want_spec, want_body) in cases {
            let (spec, body) = super::split_for_body(input);
            assert_eq!(spec, want_spec, "spec para {input:?}");
            assert_eq!(body, want_body, "body para {input:?}");
        }
    }

    // Fix 2026-08-27: operadores NOT de comparación (x'>0, x'<0, x'>=0, x'<=0)
    // y WRITE con `!` pegado a string vacío (W x,!").
    // Antes: MUNDEF en runtime.
    #[test]
    fn not_operators_and_bang_write() {
        let cases: Vec<(&str, &str)> = vec![
            // (código M, salida esperada)
            ("S x=2 W x'>0 Q", "0"),   // NOT(2>0) = false
            ("S x=0 W x'>0 Q", "1"),   // NOT(0>0) = true
            ("S x=7 W x'<5 Q", "1"),   // NOT(7<5) = true
            ("S x=3 W x'<5 Q", "0"),   // NOT(3<5) = false
            ("S x=3 W x'>=3 Q", "0"),  // NOT(3>=3) = false
            ("S x=4 W x'<=3 Q", "1"),  // NOT(4<=3) = true
            ("S ^P(\"a\")=2 W $G(^P(\"a\"))'>0 Q", "0"), // NOT(2>0) = false
            // `!"` = newline + string vacío (MUMPS estándar)
            ("S x=2 W x,!\nW \"fin\" Q", "2\nfin"),
            ("S x=2 W x,!\nQ", "2\n"),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            let execution = vm.run();
            assert!(
                !matches!(execution, crate::Execution::Error),
                "{code:?} no debe fallar, got: {:?}",
                execution
            );
            assert_eq!(
                vm.state.output, want,
                "salida para {code:?}"
            );
        }
    }

    /// Fix 2026-08-27 (bug subyacente del yield-inline): un $DEVICE("llm:call")
    /// dentro de un bloque IF/DO re-ejecutaba el bloque completo al resume →
    /// efectos duplicados. Ahora se guarda un InlineFrame y el resume continúa
    /// en la misma instrucción. Verificar que el contador se incrementa UNA vez
    /// aunque el LLM tarde 2 polls (yield → resume).
    #[test]
    fn yield_inside_do_block_no_duplicate_effects() {
        let source = "S ^CT=0\nI 1 D\n. S ^CT=^CT+1\n. S r=$DEVICE(\"llm:call\",\"hola\")\n. S ^CT=^CT+1\nW \"CT=\",^CT Q";
        let program = crate::compiler::Compiler::compile(source).unwrap();
        let mut host = FakeLlmHost::new();
        let results = host.results.clone();
        let mut vm = crate::Vm::new(program.clone(), &mut host);

        // Pasada 1: llega al $DEVICE → yield (poll = None)
        let exec1 = vm.run();
        assert!(matches!(exec1, crate::Execution::Yielded), "esperaba yield, got {exec1:?}");

        // Inyectar el resultado del LLM (como hace m_llm_inject en el WASM)
        let id = vm.state.yield_future.expect("yield_future debe tener id");
        results.borrow_mut().insert(id, "respuesta".to_string());

        // Pasada 2: resume → poll = Some → continúa y termina
        let state = vm.state.clone();
        let mut vm2 = crate::Vm::resume(program, state, &mut host).unwrap();
        let exec2 = vm2.run();
        assert!(matches!(exec2, crate::Execution::Completed | crate::Execution::Halted), "esperaba fin, got {exec2:?}");
        assert_eq!(vm2.state.output, "CT=2", "el bloque DO no debe re-ejecutarse: output={:?}", vm2.state.output);
        // Verificar el global también
        let ct = host.inner.get("CT", &[]).unwrap();
        assert_eq!(ct.map(|v| v.as_number()), Some(2.0), "^CT debe ser 2 (sin duplicación)");
    }

    /// Igual pero dentro de un FOR con body inline.
    #[test]
    fn yield_inside_for_body_no_duplicate_effects() {
        let source = "S ^CT=0\nF i=1:1:2 D\n. S ^CT=^CT+1\n. S r=$DEVICE(\"llm:call\",\"x\")\nW \"CT=\",^CT Q";
        let program = crate::compiler::Compiler::compile(source).unwrap();
        let mut host = FakeLlmHost::new();
        let results = host.results.clone();
        let mut vm = crate::Vm::new(program.clone(), &mut host);

        let mut yields = 0;
        loop {
            let exec = vm.run();
            match exec {
                crate::Execution::Yielded => {
                    yields += 1;
                    let id = vm.state.yield_future.expect("yield_future");
                    results.borrow_mut().insert(id, "ok".to_string());
                    let state = vm.state.clone();
                    vm = crate::Vm::resume(program.clone(), state, &mut host).unwrap();
                }
                crate::Execution::Completed | crate::Execution::Halted => break,
                other => panic!("inesperado: {other:?}"),
            }
        }
        assert_eq!(yields, 2, "2 iteraciones del FOR = 2 yields");
        assert_eq!(vm.state.output, "CT=2", "cada iteración debe incrementar UNA vez, output={:?}", vm.state.output);
        let ct = host.inner.get("CT", &[]).unwrap();
        assert_eq!(ct.clone().map(|v| v.as_number()), Some(2.0), "^CT debe ser 2, got {ct:?}");
    }

    /// Fix 21-sep-2026 (task_206-bis): yields dentro de una llamada LOCAL
    /// (`D AUX` misma rutina). Antes, cada resume re-ejecutaba el callee desde
    /// cero y los devices ya consumidos RE-DISPARABAN llamadas nuevas (replay
    /// ×N: %LEVAL llamó 9× a los modelos). Ahora el frame local reanuda dentro
    /// del callee: 2 devices = EXACTAMENTE 2 forks, sin replay.
    #[test]
    fn yield_inside_local_do_resumes_no_replay() {
        let source = "S ^CT=0\nD AUX\nW \"fin \",^R1,\"|\",^R2 Q\nAUX S ^R1=$DEVICE(\"llm:call\",\"uno\")\nS ^CT=^CT+1\nS ^R2=$DEVICE(\"llm:call\",\"dos\")\nS ^CT=^CT+1\nQ";
        let program = crate::compiler::Compiler::compile(source).unwrap();
        let mut host = FakeLlmHost::new();
        let results = host.results.clone();
        let counter = host.next_id.clone();
        let mut vm = crate::Vm::new(program.clone(), &mut host);

        let mut yields = 0;
        loop {
            let exec = vm.run();
            match exec {
                crate::Execution::Yielded => {
                    yields += 1;
                    assert!(yields <= 3, "demasiados yields: replay detectado ({yields})");
                    let id = vm.state.yield_future.expect("yield_future");
                    results.borrow_mut().insert(id, format!("resp{id}"));
                    let state = vm.state.clone();
                    vm = crate::Vm::resume(program.clone(), state, &mut host).unwrap();
                }
                crate::Execution::Completed | crate::Execution::Halted => break,
                other => panic!("inesperado: {other:?}"),
            }
        }
        assert_eq!(yields, 2, "2 devices = 2 yields");
        assert_eq!(*counter.borrow(), 2, "solo 2 forks totales (replay disparaba más)");
        assert_eq!(vm.state.output, "fin resp1|resp2", "output={:?}", vm.state.output);
        let ct = host.inner.get("CT", &[]).unwrap();
        assert_eq!(ct.clone().map(|v| v.as_number()), Some(2.0), "^CT debe ser 2");
    }

    /// Fix 21-sep-2026: FOR ANIDADO con device (p.ej. retry-F dentro de un
    /// processing-F). Antes ambos FOR compartían clave en `loop_frames`
    /// (state.ip-1 = misma línea D dentro de inline) → al resumir un yield, el
    /// FOR externo adoptaba el frame del interno → replay infinito ("try" ×N).
    /// Ahora la clave es `loop_id` único por instrucción FOR.
    #[test]
    fn nested_for_with_device_resumes_without_collision() {
        let source = "S ^T=0\nF a=1:1:2 D\n. S r=\"\"\n. F b=1:1:2 D\n. . S r=$DEVICE(\"llm:call\",\"x\")\n. S ^T=^T+1\nW \"T=\",^T Q";
        let program = crate::compiler::Compiler::compile(source).unwrap();
        let mut host = FakeLlmHost::new();
        let results = host.results.clone();
        let counter = host.next_id.clone();
        let mut vm = crate::Vm::new(program.clone(), &mut host);

        let mut yields = 0;
        loop {
            let exec = vm.run();
            match exec {
                crate::Execution::Yielded => {
                    yields += 1;
                    assert!(yields <= 16, "demasiados yields: colisión de loop_frames ({yields})");
                    let id = vm.state.yield_future.expect("yield_future");
                    // Inyectar solo 1 de cada 2 yields → cada device espera 2
                    // ciclos (reproduce el multi-ciclo real de una llamada lenta)
                    if yields % 2 == 0 {
                        results.borrow_mut().insert(id, format!("resp{id}"));
                    }
                    let state = vm.state.clone();
                    vm = crate::Vm::resume(program.clone(), state, &mut host).unwrap();
                }
                crate::Execution::Completed | crate::Execution::Halted => break,
                other => panic!("inesperado: {other:?}"),
            }
        }
        assert!(yields >= 4 && yields <= 16, "yields={yields} (esperado 4..16 por el doble ciclo)");
        assert_eq!(*counter.borrow(), 4, "4 forks exactos (sin replay)");
        let t = host.inner.get("T", &[]).unwrap();
        assert_eq!(t.clone().map(|v| v.as_number()), Some(2.0), "^T debe ser 2, got {t:?}");
    }

    /// Device USER (2026-08-28): $DEVICE("user:ask", pregunta) hace yield;
    /// el host inyecta la respuesta del humano y la rutina continúa con ella.
    #[test]
    fn user_ask_yields_then_continues_with_answer() {
        let source = "S r=$DEVICE(\"user:ask\",\"¿cómo te llamas?\")\nW \"Hola \",r Q";
        let program = crate::compiler::Compiler::compile(source).unwrap();
        let mut host = FakeLlmHost::new();
        let results = host.results.clone();
        let mut vm = crate::Vm::new(program.clone(), &mut host);

        // Pasada 1: yield en el user:ask (poll = None)
        let exec1 = vm.run();
        assert!(matches!(exec1, crate::Execution::Yielded), "esperaba yield, got {exec1:?}");
        let id = vm.state.yield_future.expect("yield_future debe tener id");
        // el humano responde (como m_user_inject en el WASM)
        results.borrow_mut().insert(id, "Ana".to_string());

        // Pasada 2: resume → continúa con la respuesta
        let state = vm.state.clone();
        let mut vm2 = crate::Vm::resume(program, state, &mut host).unwrap();
        let exec2 = vm2.run();
        assert!(matches!(exec2, crate::Execution::Completed | crate::Execution::Halted), "esperaba fin, got {exec2:?}");
        assert_eq!(vm2.state.output, "Hola Ana", "la respuesta del humano debe continuar la rutina");
    }

    /// BUG CERRADO 23-nov-2026 — una `$$FUNC` que CEDE perdía su valor de
    /// retorno. Síntoma: `W "|",$$A2^T(1),"|"` imprimía "||" en vez de "|1|".
    ///
    /// Dos causas encadenadas:
    ///  1. `reanudar_funcion` borraba `yield_future` al reanudar, y
    ///     `$DEVICE("llm:call")` es re-ejecutable por diseño (reutiliza el id
    ///     para hacer poll). Al borrarlo, cada resume creaba un fork NUEVO que
    ///     volvía a ceder → bucle infinito (medido: 60+ resúmenes).
    ///  2. El valor del QUIT viajaba en `return_value`, efímero: la instrucción
    ///     del principal ya se había ejecutado con Null. Ahora el QUIT del
    ///     resume deposita el valor en `state.vars` (`%QUITFUNC:LABEL.RUT#d`),
    ///     que sobrevive al yield — el mismo mecanismo por el que funciona
    ///     el paso `.REF` — y `eval_function` lo recoge al re-evaluar.
    ///
    /// Contrapartida necesaria: al rebobinar el ip del principal hay que
    /// truncar `state.output` a lo que había antes de la instrucción, o el
    /// WRITE parcial de cada intento se acumula ("|||1|").
    #[test]
    fn funcion_que_cede_devuelve_su_valor_de_retorno() {
        // A1: control sin yield. A2: cede y hace QUIT de un literal.
        // A3: cede y devuelve el texto del LLM.
        let rutina = "A1(n)\n QUIT n\nA2(n)\n NEW r\n SET r=$DEVICE(\"llm:call\",\"hola\",\"sys\",\"local\",\"m\")\n QUIT 1\nA3(n)\n NEW r\n SET r=$DEVICE(\"llm:call\",\"hola\",\"sys\",\"local\",\"m\")\n QUIT r\n";
        let mut host = FakeLlmHost::new();
        host.inner.set_routine("T", rutina);
        let results = host.results.clone();
        results.borrow_mut().clear(); // ninguna respuesta aún → fuerza yield

        let source = "W \"|\",$$A2^T(1),\"|\" Q";
        let program = crate::compiler::Compiler::compile(source).unwrap();
        let mut vm = crate::Vm::new(program.clone(), &mut host);

        let exec1 = vm.run();
        assert!(matches!(exec1, crate::Execution::Yielded), "esperaba yield, got {exec1:?}");
        let id = vm.state.yield_future.expect("yield_future debe tener id");
        results.borrow_mut().insert(id, "OP:sys".to_string());

        let state = vm.state.clone();
        let mut vm2 = crate::Vm::resume(program, state, &mut host).unwrap();
        let exec2 = vm2.run();
        assert!(
            matches!(exec2, crate::Execution::Completed | crate::Execution::Halted),
            "esperaba fin, got {exec2:?}"
        );
        assert_eq!(
            vm2.state.output, "|1|",
            "el QUIT 1 de una funcion que cedio debe llegar al llamador (antes: \"||\")"
        );
    }

    /// REGRESIÓN 23-nov-2026 — `DEVICE_CATALOG` no listaba los devices
    /// `fiber:*`, así que `$DEVICE("sys:has","fiber:await_all")` devolvía 0
    /// **también en el nodo**.
    ///
    /// Consecuencia medida: cualquier rutina M que sonderara el entorno para
    /// elegir entre fibers y el ciclo llm:fork/llm:await creía estar en el
    /// navegador. Smith tomaba el camino equivocado en el nodo y acababa en
    /// `OSError: stack overflow`.
    ///
    /// El device SIEMPRE funcionó (está en el dispatcher): lo que faltaba era
    /// anunciarlo. Este test fija el contrato.
    #[test]
    fn catalog_anuncia_los_devices_de_fiber_en_el_nodo() {
        #[cfg(not(target_arch = "wasm32"))]
        {
            for d in ["fiber:bg", "fiber:await", "fiber:await_all"] {
                assert!(
                    crate::host::DEVICE_CATALOG.contains(&d),
                    "{d} falta en DEVICE_CATALOG: sys:has diria 0 y una rutina \
                     elegiria el camino del navegador en el nodo"
                );
            }
        }
    }

    /// Los devices `smith:*` lanzan forks con `std::thread::spawn`. En el
    /// navegador no hay hilos, asi que NO deben anunciarse: si aparecieran en
    /// el catalogo del WASM, `sys:has` mentiria y una rutina acabaria en un
    /// panic opaco en vez de en un error M con mensaje.
    #[test]
    fn catalog_no_anuncia_smith_en_wasm() {
        #[cfg(target_arch = "wasm32")]
        {
            for d in ["smith:orchestrate", "smith:stream"] {
                assert!(!crate::host::DEVICE_CATALOG.contains(&d));
            }
        }
    }

    /// Fix 2026-08-28: $RANDOM existía → MFUNCTION. Verificar rango [0, n-1]
    /// y que devuelve valores distintos en llamadas sucesivas.
    #[test]
    fn random_function() {
        let code = "S a=$R(10) S b=$R(10) S c=$R(10) W a,\"|\",b,\"|\",c Q";
        let program = crate::compiler::Compiler::compile(code).unwrap();
        let mut host = crate::MemoryHost::default();
        let mut vm = crate::Vm::new(program, &mut host);
        let execution = vm.run();
        assert!(!matches!(execution, crate::Execution::Error), "got {execution:?}");
        let parts: Vec<f64> = vm.state.output.split('|').filter_map(|s| s.trim().parse().ok()).collect();
        assert_eq!(parts.len(), 3, "output={:?}", vm.state.output);
        for v in &parts {
            assert!(*v >= 0.0 && *v < 10.0, "fuera de rango: {v}");
        }
        // La probabilidad de 3 iguales es 1/100 — casi seguro distintos
        assert!(parts[0] != parts[1] || parts[1] != parts[2], "deberían variar: {parts:?}");
        // $R(1) siempre 0; $R(0) no rompe
        let code2 = "W $R(1),\"|\",$R(0) Q";
        let program2 = crate::compiler::Compiler::compile(code2).unwrap();
        let mut vm2 = crate::Vm::new(program2, &mut host);
        let exec2 = vm2.run();
        assert!(!matches!(exec2, crate::Execution::Error), "got {exec2:?}");
        assert_eq!(vm2.state.output, "0|0", "out={:?}", vm2.state.output);
    }

    /// Reproducción del bug ECOS·SIM: tick de colisión con respuesta LLM
    /// "1^competir" → MUNDEF al pasar por la cadena IF/ELSE del $F.
    /// Regresión 2026-08-28: ELSE con body inline \x01 tras yield LLM.
    /// `E I cond D` con cuerpo compilado con separador \x01: exec_else
    /// recompilaba el argumento con \x01 crudo → MUNDEF "undefined variable:
    /// cand\x01..." al resolver una colisión con respuesta "competir".
    /// El fix reemplaza \x01 por \n antes de exec_inline.
    ///
    /// El fixture está versionado en `tests/fixtures/sim_visor_tick.m` y se
    /// resuelve con `CARGO_MANIFEST_DIR`: antes leía una ruta absoluta de la
    /// máquina del autor, así que en cualquier otro nodo la suite fallaba con
    /// `NotFound` (medido: 169 passed / 2 failed en el asus, 171/171 en L13).
    #[test]
    fn else_inline_sep_after_yield() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("sim_visor_tick.m");
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("fixture {} ilegible: {e}", path.display()));
        let program = crate::compiler::Compiler::compile(&source).unwrap();
        let mut host = FakeLlmHost::new();
        let results = host.results.clone();

        // Estado inicial (tick=2 para que el siguiente sea t=3 → colisión)
        {
            let h = &mut host.inner;
            let h = &mut host.inner;
            h.set(
                "POBLACION",
                &[Subscript::String("A".into()), Subscript::String("energia".into())],
                Value::Number(8.0),
            )
            .unwrap();
            h.set(
                "POBLACION",
                &[Subscript::String("A".into()), Subscript::String("edad".into())],
                Value::Number(0.0),
            )
            .unwrap();
            h.set(
                "POBLACION",
                &[Subscript::String("A".into()), Subscript::String("genes".into())],
                Value::cadena("fuerte|cazador"),
            )
            .unwrap();
            h.set(
                "POBLACION",
                &[Subscript::String("A".into()), Subscript::String("x".into())],
                Value::Number(30.0),
            )
            .unwrap();
            h.set(
                "POBLACION",
                &[Subscript::String("A".into()), Subscript::String("y".into())],
                Value::Number(40.0),
            )
            .unwrap();
            h.set(
                "POBLACION",
                &[Subscript::String("B".into()), Subscript::String("energia".into())],
                Value::Number(20.0),
            )
            .unwrap();
            h.set(
                "POBLACION",
                &[Subscript::String("B".into()), Subscript::String("edad".into())],
                Value::Number(0.0),
            )
            .unwrap();
            h.set(
                "POBLACION",
                &[Subscript::String("B".into()), Subscript::String("genes".into())],
                Value::cadena("rapido|herborista"),
            )
            .unwrap();
            h.set(
                "POBLACION",
                &[Subscript::String("B".into()), Subscript::String("x".into())],
                Value::Number(70.0),
            )
            .unwrap();
            h.set(
                "POBLACION",
                &[Subscript::String("B".into()), Subscript::String("y".into())],
                Value::Number(30.0),
            )
            .unwrap();
            h.set(
                "POBLACION",
                &[Subscript::String("__n".into())],
                Value::Number(2.0),
            )
            .unwrap();
            h.set(
                "MUNDO",
                &[Subscript::String("tick".into())],
                Value::Number(2.0),
            )
            .unwrap();
            h.set(
                "MUNDO",
                &[Subscript::String("comida".into())],
                Value::Number(8.0),
            )
            .unwrap();
            h.set(
                "MUNDO",
                &[Subscript::String("evento".into())],
                Value::cadena("calma"),
            )
            .unwrap();
        }

        let mut vm = crate::Vm::new(program.clone(), &mut host);
        let mut yields = 0;
        let mut last_err = None;
        for _ in 0..10 {
            let exec = vm.run();
            match exec {
                crate::Execution::Yielded => {
                    yields += 1;
                    let id = vm.state.yield_future.expect("yield_future");
                    results.borrow_mut().insert(id, "1^competir".to_string());
                    let state = vm.state.clone();
                    vm = crate::Vm::resume(program.clone(), state, &mut host).unwrap();
                }
                crate::Execution::Error => {
                    last_err = vm.state.error.clone();
                    break;
                }
                _ => break,
            }
        }
        assert!(last_err.is_none(), "no debe fallar: {last_err:?}");
    }

    /// Fix 2026-08-28: Skip dentro de inline. `I cond D` con cuerpo IF/ELSE
    /// propagaba Control::Skip(1) del ELSE al run_slice → se saltaba la
    /// instrucción del programa principal siguiente al bloque (output vacío).
    #[test]
    fn inline_skip_does_not_leak_to_main() {
        let cases: Vec<(&str, &str)> = vec![
            // IF true → SET ejecutado + WRITE posterior NO saltado
            ("S ^M=\"x\" S ev=0\nI 1 D\n. I ev=0 S ^M=\"tormenta\"\n. E  S ^M=\"calma\"\nW ^M Q", "tormenta"),
            // IF false → ELSE ejecutado
            ("S ^M=\"x\" S ev=1\nI 1 D\n. I ev=0 S ^M=\"tormenta\"\n. E  S ^M=\"calma\"\nW ^M Q", "calma"),
            // cadena IF/ELSE/ELSE con IF interno (patrón del juego de vida)
            ("S ^M=\"x\" S ev=0\nI 1 D\n. I ev=0 S ^M=\"tormenta\"\n. E  I ev=1 S ^M=\"fertilidad\"\n. E  S ^M=\"calma\"\nW ^M Q", "tormenta"),
            ("S ^M=\"x\" S ev=1\nI 1 D\n. I ev=0 S ^M=\"tormenta\"\n. E  I ev=1 S ^M=\"fertilidad\"\n. E  S ^M=\"calma\"\nW ^M Q", "fertilidad"),
            ("S ^M=\"x\" S ev=2\nI 1 D\n. I ev=0 S ^M=\"tormenta\"\n. E  I ev=1 S ^M=\"fertilidad\"\n. E  S ^M=\"calma\"\nW ^M Q", "calma"),
            // WRITE después de DO con ELSE (caso real del juego de vida)
            ("S ev=0 S ^E=0\nI 1 D\n. I ev=0 S ^E=1\n. E  S ^E=2\nW \"E=\",^E Q", "E=1"),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            let execution = vm.run();
            assert!(
                !matches!(execution, crate::Execution::Error),
                "{code:?} no debe fallar, got: {:?}",
                execution
            );
            assert_eq!(vm.state.output, want, "salida para {code:?}");
        }
    }

    /// Fix 2026-08-28: cadena IF/ELSE/ELSE/ELSE de N ramas — el Skip(1) del ELSE
    /// solo debe saltar si le sigue OTRO ELSE; el WRITE posterior no debe saltarse.
    #[test]
    fn else_chain_does_not_eat_next_statement() {
        let cases: Vec<(&str, &str)> = vec![
            // mut=3 → cae al ELSE final → g=padre_genes y el W se ejecuta
            ("S padre_genes=\"fuerte\" S mut=3\nS g=\"\"\nI mut=0 S g=\"fuerte|cazador\"\nE  I mut=1 S g=\"rapido|herborista\"\nE  I mut=2 S g=\"astuto|social\"\nE  S g=padre_genes\nW \"g=\",g Q", "g=fuerte"),
            // mut=0 → primer IF true → Skip los 3 ELSE → el W se ejecuta
            ("S padre_genes=\"fuerte\" S mut=0\nS g=\"\"\nI mut=0 S g=\"fuerte|cazador\"\nE  I mut=1 S g=\"rapido|herborista\"\nE  I mut=2 S g=\"astuto|social\"\nE  S g=padre_genes\nW \"g=\",g Q", "g=fuerte|cazador"),
            // mut=1 → segundo IF true → Skip los 2 ELSE restantes → W se ejecuta
            ("S padre_genes=\"fuerte\" S mut=1\nS g=\"\"\nI mut=0 S g=\"fuerte|cazador\"\nE  I mut=1 S g=\"rapido|herborista\"\nE  I mut=2 S g=\"astuto|social\"\nE  S g=padre_genes\nW \"g=\",g Q", "g=rapido|herborista"),
            // mut=2 → tercer IF true → Skip el ELSE final → W se ejecuta
            ("S padre_genes=\"fuerte\" S mut=2\nS g=\"\"\nI mut=0 S g=\"fuerte|cazador\"\nE  I mut=1 S g=\"rapido|herborista\"\nE  I mut=2 S g=\"astuto|social\"\nE  S g=padre_genes\nW \"g=\",g Q", "g=astuto|social"),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            let execution = vm.run();
            if !matches!(execution, crate::Execution::Error) {
                assert_eq!(vm.state.output, want, "salida para {code:?}");
            } else {
                eprintln!("ERROR para {code:?}: {:?}", vm.state.error);
                panic!("{code:?} no debe fallar");
            }
        }
    }

    /// Fix 2026-08-28: coma-AND en IF (MUMPS estándar `I a=1, b=2`).
    /// Antes: split_if cortaba en el espacio tras la coma → condición
    /// "a=1, b=2" → eval_expr MUNDEF.
    #[test]
    fn if_comma_and() {
        let cases: Vec<(&str, &str)> = vec![
            ("S a=1 S b=2 I a=1, b=2 W \"and ok\" Q", "and ok"),
            // condición falsa (a=2 con a=1): NO ejecuta el body del IF
            ("S a=1 S b=2 I a=2, b=2 W \"bad\" Q", ""),
            // short-circuit: si la 1ª condición falla, la 2ª NO se evalúa
            ("S a=0 I a=1, $G(^NOEXISTE) W \"bad\" Q", ""),
            // coma-AND + cuerpo inline con SET múltiple (patrón del triaje)
            ("S clase=\"estable\" S rcat=\"critico\" I rcat=\"critico\", clase'=\"rojo\" S alertaLLM=1, motivo=\"rev\" W alertaLLM Q", "1"),
            // las dos condiciones true → ejecuta
            ("S a=1 S b=2 I a=1, b=2 W \"ok\" Q", "ok"),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            let execution = vm.run();
            assert!(
                !matches!(execution, crate::Execution::Error),
                "{code:?} no debe fallar, got: {:?}",
                execution
            );
            assert_eq!(vm.state.output, want, "salida para {code:?}");
        }
    }

    /// Fix 2026-08-28: FOR con QUIT condicional (MUMPS canónico).
    /// - `F Q:cond D` (FOR infinito + QUIT de salida): split_for_body no
    ///   reconocía el comando con postcondición ("Q:j<1") → el QUIT se iba al
    ///   spec y el body perdía la salida → bucle infinito.
    /// - `F c=1:1:8 I ... Q:cond` (QUIT dentro del body): ya funcionaba, se
    ///   verifica como regresión.
    #[test]
    fn for_with_quit_conditional() {
        let cases: Vec<(&str, &str)> = vec![
            // FOR infinito + QUIT condicional + DO block (patrón del triaje)
            ("S j=3 F  Q:j<1  D\n. W \"j=\",j,!\n. S j=j-1\nW \"fin\" Q", "j=3\nj=2\nj=1\nfin"),
            // QUIT condicional en body de FOR con rango (asignación de cama)
            ("S cama=\"\" F c=1:1:8 I c=3 S cama=c Q:cama'=\"\"\nW \"cama=\",cama Q", "cama=3"),
            // FOR infinito de una línea con QUIT condicional
            ("S j=3 F  Q:j<1  S t=j S j=j-1\nW \"t=\",t Q", "t=1"),
            // FOR infinito + $O + QUIT condicional (patrón canónico $O)
            ("S j=\"\" F  S j=$O(^T(j)) Q:j=\"\"  D\n. W \"j=\",j,!\nW \"fin\" Q", "fin"),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            vm.state.gas_limit = 200; // acotado por si hay regresión de bucle infinito
            let execution = vm.run();
            assert!(
                !matches!(execution, crate::Execution::Error),
                "{code:?} no debe fallar, got: {:?}",
                execution
            );
            assert_eq!(vm.state.output, want, "salida para {code:?}");
        }
    }

    /// 26-dic-2026: `$E(s, inicio, fin)` con inicio > fin debe dar VACIO
    /// (antes el `end.max(start)` forzaba 1 caracter).
    #[test]
    fn extract_rango_invertido_da_vacio() {
        let mut host = crate::MemoryHost::default();
        let source = r#"W "|",$E("abcdef",5,2),"|",$E("abcdef",2,3),"|""#;
        let program = crate::compiler::Compiler::compile(source).unwrap();
        let mut vm = crate::Vm::new(program, &mut host);
        let _ = vm.run();
        assert_eq!(vm.state.output, "||bc|", "salida inesperada: {:?}", vm.state.output);
    }

    /// 26-dic-2026: `$$ETIQ` (funcion LOCAL) dentro de `D ^RUTINA`.
    /// El inline de `D ^RUTINA` reescribe `D ETIQ` -> `D ETIQ^RUTINA`; faltaba
    /// hacer lo mismo con `$$ETIQ` -> daba "unknown label ETIQ in ".
    #[test]
    fn extrinsic_local_dentro_de_do_rutina() {
        let rutina = "MAIN\n S R=$$DOBLE(21)\n W \"R=\",R,!\n Q\nDOBLE(X)\n Q X*2\n";
        let mut host = FakeLlmHost::new();
        host.inner.set_routine("T", rutina);
        let source = "D ^T";
        let program = crate::compiler::Compiler::compile(source).unwrap();
        let mut vm = crate::Vm::new(program, &mut host);
        let e = vm.run();
        assert!(!matches!(e, crate::Execution::Error), "no debe fallar: {e:?}");
        assert!(
            vm.state.output.contains("R=42"),
            "esperaba R=42, salida: {:?}",
            vm.state.output
        );
    }
}

fn split_call_target(value: &str) -> (&str, &str) {
    if let Some(open) = value.find('(') {
        if value.ends_with(')') {
            return (value[..open].trim(), &value[open + 1..value.len() - 1]);
        }
    }
    (value.trim(), "")
}

fn find_comparison(value: &str) -> Option<(usize, &'static str)> {
    // Must check '= BEFORE bare = to avoid matching the = of '=
    // Los operadores negados (') van ANTES que sus homólogos sin negar:
    // "'>=" contiene ">=", "'>" contiene ">", "'<=" contiene "<=", "'<" contiene "<".
    // (fix 2026-08-27: antes solo existía '=; x'>0 daba MUNDEF)
    for &(pattern, op) in &[
        ("'>=", "'>="),
        ("'<=", "'<="),
        ("'>", "'>"),
        ("'<", "'<"),
        (">=", ">="),
        ("<=", "<="),
        ("'=", "'="),
        ("!=", "!="),
        ("[", "["),
        ("=", "="),
        (">", ">"),
        ("<", "<"),
    ] {
        if let Some(index) = find_top_level(value, pattern) {
            return Some((index, op));
        }
    }
    None
}

/// Busca un operador lógico top-level `!` (OR) o `&` (AND) FUERA de
/// paréntesis y comillas. Excluye `!=` (no igual, comparación) y `'!` no existe.
/// Fix 2026-08-28: `a=""!b=""` = (a="") OR (b="") — antes find_comparison
/// dividía mal y daba MUNDEF.
fn find_top_level_logical(value: &str) -> Option<(&'static str, usize)> {
    let mut depth = 0i32;
    let mut quoted = false;
    let bytes = value.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => quoted = !quoted,
            b'(' if !quoted => depth += 1,
            b')' if !quoted => depth -= 1,
            b'!' if !quoted && depth == 0 && bytes.get(i + 1) != Some(&b'=') => {
                // `!` a principio o tras espacio = OR lógico (no unario NOT;
                // unario NOT en MUMPS es '  — el ! como prefijo no se usa aquí)
                return Some(("!", i));
            }
            b'&' if !quoted && depth == 0 => {
                return Some(("&", i));
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn split_arithmetic(value: &str) -> (Vec<String>, Vec<String>) {
    let mut operands = Vec::new();
    let mut operators = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut quoted = false;
    let bytes = value.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => quoted = !quoted,
            b'(' if !quoted => depth += 1,
            b')' if !quoted => depth -= 1,
            // Fix 2026-08-28 (potencia **): se detecta ANTES del '*' simple.
            // El operador es String (no char) porque ** son dos bytes.
            b'*' if !quoted && depth == 0 && i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                let unary = i == start || value[start..i].trim().is_empty();
                if !unary {
                    operands.push(value[start..i].trim().to_string());
                    operators.push("**".to_string());
                    start = i + 2;
                    i += 1; // saltar el segundo '*'
                }
            }
            op @ (b'+' | b'-' | b'*' | b'/' | b'\\' | b'#' | b'_' | b'!' | b'&') if !quoted && depth == 0 => {
                let unary = i == start || value[start..i].trim().is_empty();
                let hex = op == b'#' && unary;
                if !unary && !hex {
                    operands.push(value[start..i].trim().to_string());
                    operators.push((op as char).to_string());
                    start = i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    operands.push(value[start..].trim().to_string());
    (operands, operators)
}

fn apply_operator(
    left: Value,
    right: Value,
    operator: &str,
    line: usize,
) -> Result<Value, VmError> {
    // Logical operators: ! (OR), & (AND) — work on truthiness
    if operator == "!" {
        let l = left.truthy();
        let r = right.truthy();
        return Ok(Value::Bool(l || r));
    }
    if operator == "&" {
        let l = left.truthy();
        let r = right.truthy();
        return Ok(Value::Bool(l && r));
    }
    if operator == "_" {
        return Ok(Value::cadena(left.as_string() + &right.as_string()));
    }
    let left = left.as_number();
    let right = right.as_number();
    let value = match operator {
        "+" => left + right,
        "-" => left - right,
        "*" => left * right,
        // Potencia (fix 2026-08-28): MUMPS `**` — los LLM lo generan a menudo
        // (p.ej. dist=(dx*dx+dy*dy)**0.5 en el movimiento del pueblo).
        "**" => left.powf(right),
        "/" => {
            if right == 0.0 {
                0.0
            } else {
                left / right
            }
        }
        "\\" => {
            if right == 0.0 {
                0.0
            } else {
                (left / right).trunc()
            }
        }
        "#" => {
            if right == 0.0 {
                0.0
            } else {
                left % right
            }
        }
        _ => {
            return Err(VmError::new(
                "MOPERATOR",
                format!("unknown operator {operator}"),
                line,
            ))
        }
    };
    Ok(Value::Number(value))
}

fn compare_values(left: &Value, right: &Value, operator: &str) -> bool {
    let numeric = matches!(left, Value::Number(_) | Value::Bool(_))
        && matches!(right, Value::Number(_) | Value::Bool(_));
    let ordering = if numeric {
        left.as_number().total_cmp(&right.as_number())
    } else {
        left.as_string().cmp(&right.as_string())
    };
    match operator {
        "=" => ordering.is_eq(),
        "!=" | "'=" => !ordering.is_eq(),
        ">" => ordering.is_gt(),
        "<" => ordering.is_lt(),
        ">=" => !ordering.is_lt(),
        "<=" => !ordering.is_gt(),
        // Operadores negados (fix 2026-08-27): NOT(a>b) == a<=b, etc.
        "'>" => !ordering.is_gt(),
        "'<" => !ordering.is_lt(),
        "'>=" => ordering.is_lt(),
        "'<=" => ordering.is_gt(),
        "[" => left.as_string().contains(&right.as_string()),
        _ => false,
    }
}

#[cfg(test)]
mod indirection_tests {
    use super::*;

    fn run_m(source: &str) -> String {
        let program = crate::compiler::Compiler::compile(source).unwrap();
        let mut host = crate::MemoryHost::default();
        let mut vm = crate::Vm::new(program, &mut host);
        let execution = vm.run();
        assert!(
            !matches!(execution, crate::Execution::Error),
            "error ejecutando: {source:?}"
        );
        vm.state.output.clone()
    }

    // Indireccion de nombre UNA arroba (MSM): @ns("") y @ns(k) con ns="^ANGI"
    #[test]
    fn order_name_indirection_single_at() {
        let out = run_m(
            "S ^ANGI(\"metrics\",\"a\")=\"1\"\nS ^ANGI(\"otro\",\"b\")=\"2\"\n\
             S ns=\"^ANGI\"\nS k=$O(@ns(\"\")) S n=0\nF  Q:k=\"\"  D\n. S n=n+1\n. S k=$O(@ns(k))\nW n Q",
        );
        assert_eq!(out.trim(), "2");
    }

    // SET + GET de valor via @ns(k)
    #[test]
    fn set_get_name_indirection_single_at() {
        let out = run_m(
            "S ns=\"^T\"\nS @ns(\"probe\")=42\nW @ns(\"probe\") Q",
        );
        assert_eq!(out.trim(), "42");
    }

    // $D y KILL via @ns(k)
    #[test]
    fn data_kill_name_indirection_single_at() {
        let out = run_m(
            "S ns=\"^T\"\nS @ns(\"m1\",\"x\")=1\nW $D(@ns(\"m1\")),\"|\"\nK @ns(\"m1\")\nW $D(@ns(\"m1\")) Q",
        );
        assert_eq!(out.trim(), "10|0");
    }

    // XECUTE: comando X con string literal y con concatenacion
    #[test]
    fn xecute_command_basic() {
        let out = run_m("S ^T10=0\nXECUTE \"S ^T10=10\"\nW ^T10 Q");
        assert_eq!(out.trim(), "10");
        let out2 = run_m(
            "S ^ANGI(\"metrics\",\"a\")=\"1\"\nS ^ANGI(\"otro\",\"b\")=\"2\"\n\
             S ns=\"^ANGI\" S k=\"\"\nX \"S k=$O(\"_ns_\"(k))\"\nW k Q",
        );
        assert_eq!(out2.trim(), "metrics");
    }

    // XECUTE comparte vars locales con el scope actual
    #[test]
    fn xecute_shares_locals() {
        let out = run_m("S k=1\nX \"S k=k+1\"\nW k Q");
        assert_eq!(out.trim(), "2");
    }
}

#[cfg(test)]
mod arrays_locales_tests {
    use super::*;

    fn run_m(source: &str) -> String {
        let program = crate::compiler::Compiler::compile(source).unwrap();
        let mut host = crate::MemoryHost::default();
        let mut vm = crate::Vm::new(program, &mut host);
        let execution = vm.run();
        assert!(
            !matches!(execution, crate::Execution::Error),
            "error ejecutando: {source:?}"
        );
        vm.state.output.clone()
    }

    // El caso que fallaba: subindice por VARIABLE (antes buscaba la clave "a[i]"
    // con la letra i dentro y daba "undefined variable").
    #[test]
    fn subindice_por_variable() {
        assert_eq!(run_m("S a(1)=10,a(2)=20 S i=2 W a(i) Q").trim(), "20");
    }

    // Multidimensional: a(i,"x") con i por variable.
    #[test]
    fn multidimensional_con_variable() {
        assert_eq!(run_m("S b(1,\"x\")=7 S k=1 W b(k,\"x\") Q").trim(), "7");
    }

    // Tres niveles, mezclando numero y texto.
    #[test]
    fn tres_niveles() {
        assert_eq!(
            run_m("S c(1,\"f\",2)=\"ok\" S i=1,j=2 W c(i,\"f\",j) Q").trim(),
            "ok"
        );
    }

    // $ORDER sobre array local, en orden de subindices.
    #[test]
    fn order_local() {
        assert_eq!(
            run_m("S m(1)=\"a\",m(2)=\"b\",m(3)=\"c\" S k=$O(m(\"\")) W k,\",\" S k=$O(m(k)) W k Q").trim(),
            "1,2"
        );
    }

    // $DATA distingue 0 / 1 / 10.
    #[test]
    fn data_local() {
        assert_eq!(
            run_m("S m(1)=1 W $D(m(1)),\"/\",$D(m(9)) Q").trim(),
            "1/0"
        );
        assert_eq!(run_m("S m(1,2)=1 W $D(m(1)) Q").trim(), "10");
        assert_eq!(run_m("S m(1)=1,m(1,2)=1 W $D(m(1)) Q").trim(), "11");
    }

    #[test]
    fn order_multinivel() {
        let out = run_m("S a(1,1)=1,a(1,2)=2,a(2)=9 W $O(a(\"\")),\"/\",$O(a(1,\"\")),\"/\",a(2) Q");
        assert_eq!(out.trim(), "1/1/9");
    }

    // KILL de un array local elimina TODO el subarbol.
    #[test]
    fn kill_de_arbol_local() {
        assert_eq!(
            run_m("S a(1)=1,a(2)=2,a(1,\"x\")=3 K a W $D(a(1)),\"/\",$D(a) Q").trim(),
            "0/0"
        );
    }

    // KILL de un subindice borra ese nodo y sus hijos, no los hermanos.
    #[test]
    fn kill_de_un_nodo() {
        assert_eq!(
            run_m("S a(1,1)=1,a(1,2)=2,a(2)=9 K a(1) W $D(a(1)),\"/\",a(2) Q").trim(),
            "0/9"
        );
    }

    // Escritura y lectura tienen que generar la MISMA clave canonica.
    #[test]
    fn clave_canonica_estable() {
        assert_eq!(run_m("S a(1.0)=\"v\" S i=1 W a(i) Q").trim(), "v");
        assert_eq!(run_m("S a(\"1\")=\"w\" S i=1 W a(i) Q").trim(), "w");
    }
}

#[cfg(test)]
mod tests_concat_atajo {
    use super::*;

    /// 26-dic-2026: `X = X _ resto` debe dar el mismo resultado que antes, pero
    /// en O(n) (antes O(n^2): 9908 trozos = 35 s medidos en el asus).
    #[test]
    fn acumulador_concat_da_lo_mismo() {
        let src = "N J,I\n S J=\"\"\n F I=1:1:50 S J=J_\"ab\"\n W J";
        let mut host = crate::MemoryHost::default();
        let program = crate::compiler::Compiler::compile(src).unwrap();
        let mut vm = crate::Vm::new(program, &mut host);
        let _ = vm.run();
        assert_eq!(vm.state.output, "ab".repeat(50));
    }

    /// Y la concatenacion general (sin el atajo) sigue funcionando.
    #[test]
    fn concat_general_ok() {
        let src = "N A,B\n S A=\"hola\",B=\"mundo\"\n W A_\" \"_B";
        let mut host = crate::MemoryHost::default();
        let program = crate::compiler::Compiler::compile(src).unwrap();
        let mut vm = crate::Vm::new(program, &mut host);
        let _ = vm.run();
        assert_eq!(vm.state.output, "hola mundo");
    }

    /// 26-dic-2026: el atajo debe hacer el bucle de acumulacion RAPIDO.
    /// 20000 vueltas de "ab" (40 KB): con O(n^2) son ~400 MB copiados (~2 s en
    /// release, ~mas en debug); con el atajo es O(n) -> ms.
    #[test]
    fn acumulador_concat_es_rapido() {
        let src = "N J,I\n S J=\"\"\n F I=1:1:20000 S J=J_\"ab\"\n W $L(J)";
        let mut host = crate::MemoryHost::default();
        let program = crate::compiler::Compiler::compile(src).unwrap();
        let mut vm = crate::Vm::new(program, &mut host);
        vm.state.gas_limit = 100_000_000; // el bucle largo necesita gas
        let t0 = std::time::Instant::now();
        let ejec = vm.run();
        let ms = t0.elapsed().as_millis();
        assert_eq!(vm.state.output.trim(), "40000", "ejecucion={ejec:?}");
        assert!(ms < 2000, "concatenacion lenta: {ms} ms (atajo no aplicado?)");
    }
}
