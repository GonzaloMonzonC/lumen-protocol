use crate::compiler::Compiler;
use crate::vm::{Execution, FiberState, VmState};
use crate::{smith::SmithRegistry, Subscript, Value};
use crate::value::num_canonico;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::collections::HashMap;
use crate::atomic64::Atomic64 as AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

// ── Identidad de flota: opcional ──────────────────────────────────
// `lumen-flota` arrastra el crate raíz `lumen` (socket2, UDP) y la PKI
// post-cuántica (ml-dsa). Nada de eso compila para wasm32-unknown-unknown, y
// el propio lumen-flota dice en su Cargo.toml que el core "se compila a WASM
// y no debe cargar con la PKI de la flota". Lo que faltaba es esto: que
// lumen-m-light pueda vivir sin ella.
//
//   feature flota ON  (build nativo por defecto) → identidad real, firma de flota.
//   feature flota OFF (build WASM)              → error M limpio donde se firma;
//                                                 el motor arranca igual.
#[cfg(feature = "flota")]
pub type IdentidadNodo = lumen_flota::identidad::Identidad;

#[cfg(not(feature = "flota"))]
#[derive(Clone, Debug)]
pub struct IdentidadNodo;

#[cfg(not(feature = "flota"))]
impl IdentidadNodo {
    pub fn clave_publica_hex(&self) -> String {
        String::new()
    }
    pub fn firmar_hex(&self, _mensaje: &[u8]) -> String {
        String::new()
    }
}

/// Carga (o crea) la identidad de nodo. Misma firma que la real para que los
/// llamantes no sepan si la feature está puesta.
pub fn identidad_de_nodo(ruta: &str) -> Result<(IdentidadNodo, bool), String> {
    #[cfg(feature = "flota")]
    {
        lumen_flota::identidad::Identidad::cargar_o_crear(ruta).map_err(|e| e.to_string())
    }
    #[cfg(not(feature = "flota"))]
    {
        let _ = ruta;
        Err("identidad de flota no disponible en este build (compilado sin \
             la feature \"flota\", como el build WASM)."
            .to_string())
    }
}

// ── LlmThreadPool — thread pool para LLM calls asíncronas ─────────
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum LlmFutureStatus {
    Pending,
    Dependent(u64), // waiting for another future to resolve first
    Resolved(String),
    Rejected(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmFuture {
    pub id: u64,
    pub status: LlmFutureStatus,
    pub provider: String,
    pub model: String,
    pub prompt: String,
    pub system: String,
    pub tokens_in: Option<u64>,
    pub tokens_out: Option<u64>,
}

#[derive(Clone, Debug)]
struct WorkItem {
    id: u64,
    provider: String,
    model: String,
    prompt: String,
    system: String,
    api_key: String,
    state: Arc<Mutex<LlmFutureStatus>>,
}

#[derive(Debug)]
pub struct LlmThreadPool {
    next_id: AtomicU64,
    futures: Arc<Mutex<HashMap<u64, Arc<Mutex<LlmFutureStatus>>>>>,
    pending: Arc<Mutex<HashMap<u64, WorkItem>>>,
    workers: Vec<std::sync::mpsc::Sender<WorkItem>>,
    next_worker: AtomicUsize,
}

/// Process-wide Smith session registry (singleton).
fn global_smith_registry() -> &'static SmithRegistry {
    static REGISTRY: OnceLock<SmithRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| SmithRegistry::new())
}

/// Process-wide LLM thread pool (singleton).
fn global_llm_pool() -> &'static LlmThreadPool {
    static POOL: OnceLock<LlmThreadPool> = OnceLock::new();
    POOL.get_or_init(|| LlmThreadPool::new())
}

// ── LLM device en WASM: sin threads — el JS del host inyecta los resultados ──
// (fix 2026-08-27: $DEVICE("llm:call") panica en wasm32 porque pool() usa threads)
// NOTA: los statics deben ser DE MÓDULO (no dentro de cada fn — en Rust cada fn
// tiene su propio static; fork escribía en uno y pending leía de otro).
#[cfg(feature = "wasm")]
static WASM_LLM_NEXT: OnceLock<std::sync::atomic::AtomicU64> = OnceLock::new();
#[cfg(feature = "wasm")]
static WASM_LLM_PENDING: OnceLock<Mutex<Vec<(u64, String, String, String, String)>>> = OnceLock::new();
#[cfg(feature = "wasm")]
static WASM_LLM_RESULTS: OnceLock<Mutex<std::collections::HashMap<u64, String>>> = OnceLock::new();
/// Qué prompt ya tiene id asignado (23-nov-2026). NO se vacía al leer
/// pendientes, a diferencia de WASM_LLM_PENDING: es la fuente de verdad de la
/// deduplicación de `wasm_llm_fork`. Clave: "provider|model|system|prompt".
#[cfg(feature = "wasm")]
static WASM_LLM_SEEN: OnceLock<Mutex<std::collections::HashMap<String, u64>>> = OnceLock::new();
// ── USER device en WASM (2026-08-28): $DEVICE("user:ask", pregunta) ──
// Mismo contrato que LLM: fork → pending (el JS abre un modal al humano)
// → inject (respuesta) → poll (el VM continúa con la respuesta).
#[cfg(feature = "wasm")]
static WASM_USER_NEXT: OnceLock<std::sync::atomic::AtomicU64> = OnceLock::new();
#[cfg(feature = "wasm")]
static WASM_USER_PENDING: OnceLock<Mutex<Vec<(u64, String)>>> = OnceLock::new();
#[cfg(feature = "wasm")]
static WASM_USER_RESULTS: OnceLock<Mutex<std::collections::HashMap<u64, String>>> = OnceLock::new();

/// Preguntas ya hechas en ESTA ejecucion: pregunta -> id. Sin esto, al reanudar
/// tras una cesion se re-ejecuta el prologo y la MISMA pregunta abria otro modal,
/// y otro... (medido 13-dic-2026: «demasiados turnos»). `llm:call` ya lo hacia
/// (WASM_LLM_SEEN); `user:ask` se quedo sin ello.
#[cfg(feature = "wasm")]
static WASM_USER_SEEN: OnceLock<Mutex<std::collections::HashMap<String, u64>>> = OnceLock::new();

#[cfg(feature = "wasm")]
pub fn wasm_user_fork(prompt: &str) -> u64 {
    let seen = WASM_USER_SEEN.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    {
        let g = seen.lock().unwrap();
        if let Some(id) = g.get(prompt) {
            return *id;                     // ya se pregunto: mismo id, misma respuesta
        }
    }
    let next = WASM_USER_NEXT.get_or_init(|| std::sync::atomic::AtomicU64::new(1));
    let id = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    seen.lock().unwrap().insert(prompt.to_string(), id);
    let p = WASM_USER_PENDING.get_or_init(|| Mutex::new(Vec::new()));
    p.lock().unwrap().push((id, prompt.to_string()));
    id
}

#[cfg(feature = "wasm")]
pub fn wasm_user_pending() -> Vec<(u64, String)> {
    let p = WASM_USER_PENDING.get_or_init(|| Mutex::new(Vec::new()));
    let mut guard = p.lock().unwrap();
    std::mem::take(&mut *guard)
}

#[cfg(feature = "wasm")]
pub fn wasm_user_inject(id: u64, answer: &str) {
    let r = WASM_USER_RESULTS.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    r.lock().unwrap().insert(id, answer.to_string());
}

#[cfg(feature = "wasm")]
pub fn wasm_user_poll(id: u64) -> Option<String> {
    let r = WASM_USER_RESULTS.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    r.lock().unwrap().get(&id).cloned()
}

#[cfg(feature = "wasm")]
pub fn wasm_user_cancel(id: u64) -> bool {
    let r = WASM_USER_RESULTS.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    r.lock().unwrap().remove(&id).is_some()
}

#[cfg(feature = "wasm")]
pub fn wasm_llm_fork(provider: &str, model: &str, prompt: &str, system: &str) -> u64 {
    // Si ya hay un job IDÉNTICO, no se crea otro.
    //
    // POR QUE (22-nov-2026): m_execute_async re-ejecuta el programa tras
    // inyectar la respuesta (en WASM llm:call no cede: encola y sigue). Sin
    // esta comprobación, cada re-ejecución volvía a encolar el MISMO prompt y
    // el bucle no terminaba nunca (medido: 7+ llamadas al llm_cb).
    //
    // FIX 23-nov-2026 — la dedup NO puede mirar solo WASM_LLM_PENDING, porque
    // `wasm_llm_pending()` hace `mem::take` (VACÍA la lista al leerla, que es
    // justo lo que el host necesita para saber qué resolver). En cuanto el
    // host leía la lista, la dedup se rompía y el siguiente pase creaba otro
    // fork del MISMO prompt. Medido: `W $DEVICE("llm:fork",...)` inline dejaba
    // 30 pendientes; Smith entero pasaba de 100 y el motor moría con panic.
    //
    // La fuente de verdad es WASM_LLM_SEEN: un mapa prompt→id que NO se vacía
    // al leer pendientes. Sobrevive a la ejecución completa, que es lo que la
    // dedup necesita. Se limpia con `wasm_llm_reset` (arranque de sesión).
    let clave = format!("{provider}|{model}|{system}|{prompt}");
    let seen = WASM_LLM_SEEN.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    if let Some(id) = seen.lock().unwrap().get(&clave) {
        return *id; // mismo trabajo: reutilizar
    }
    let next = WASM_LLM_NEXT.get_or_init(|| std::sync::atomic::AtomicU64::new(1));
    let id = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    seen.lock().unwrap().insert(clave, id);
    let p = WASM_LLM_PENDING.get_or_init(|| Mutex::new(Vec::new()));
    p.lock().unwrap().push((id, provider.to_string(), model.to_string(), prompt.to_string(), system.to_string()));
    id
}

/// Olvida qué prompts ya se vieron. Solo para el arranque de una sesión nueva
/// o para pruebas: en uso normal no debe llamarse, o la dedup se pierde.
#[cfg(feature = "wasm")]
pub fn wasm_llm_reset() {
    WASM_LLM_SEEN.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
        .lock().unwrap().clear();
    WASM_USER_SEEN.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
        .lock().unwrap().clear();
}

#[cfg(feature = "wasm")]
pub fn wasm_llm_pending() -> Vec<(u64, String, String, String, String)> {
    let p = WASM_LLM_PENDING.get_or_init(|| Mutex::new(Vec::new()));
    let mut guard = p.lock().unwrap();
    let jobs = std::mem::take(&mut *guard);
    jobs.into_iter().collect()
}

#[cfg(feature = "wasm")]
pub fn wasm_llm_inject(id: u64, result: &str) {
    let r = WASM_LLM_RESULTS.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    r.lock().unwrap().insert(id, result.to_string());
}

#[cfg(feature = "wasm")]
pub fn wasm_llm_poll(id: u64) -> Option<String> {
    let r = WASM_LLM_RESULTS.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    r.lock().unwrap().get(&id).cloned()
}

impl LlmThreadPool {
    pub fn new() -> Self {
        let futures: Arc<Mutex<HashMap<u64, Arc<Mutex<LlmFutureStatus>>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let pending: Arc<Mutex<HashMap<u64, WorkItem>>> =
            Arc::new(Mutex::new(HashMap::new()));
        const NUM_WORKERS: usize = 4;
        let mut workers = Vec::with_capacity(NUM_WORKERS);
        for _ in 0..NUM_WORKERS {
            let (tx, rx) = std::sync::mpsc::channel::<WorkItem>();
            let wf = futures.clone();
            thread::spawn(move || {
                for item in rx {
                    let t0 = std::time::Instant::now();
                    let result = Self::do_llm_call(&item);
                    // Latencia TOTAL del future (pacing + cola + HTTP). El net lo registra
                    // do_llm_call/do_tom_call justo después del pacing.
                    llm_lat_record_total(item.id, t0.elapsed().as_millis() as u64);
                    if let Err(e) = result {
                        if let Ok(mut state) = item.state.lock() {
                            *state = LlmFutureStatus::Rejected(e);
                        }
                    }
                }
            });
            workers.push(tx);
        }

        Self {
            next_id: AtomicU64::new(1),
            futures,
            pending,
            workers,
            next_worker: AtomicUsize::new(0),
        }
    }

    fn do_llm_call(item: &WorkItem) -> Result<String, String> {
        // F4.2: fuente 2 — Tom/Workers AI (protocolo propio: /v1/process + HMAC DDP).
        if item.provider.to_lowercase() == "tom" {
            return Self::do_tom_call(item);
        }
        // PUERTA DEL CÍRCULO (24-sep-2026): si el nodo declara ^CONFIG("llm_url_<prov>")
        // (sembrado a env por sync_prov_env), la llamada va a ESE endpoint en vez del
        // proveedor real — así un nodo cliente habla con el hub (que guarda la clave)
        // y la clave nunca sale de casa.
        let url_override = std::env::var(format!("LLM_URL_{}", item.provider.to_uppercase()))
            .ok()
            .filter(|v| !v.trim().is_empty());
        let url_own;
        let url: &str = match url_override {
            Some(u) => {
                url_own = u;
                url_own.as_str()
            }
            None => match item.provider.to_lowercase().as_str() {
                "openrouter" => "https://openrouter.ai/api/v1/chat/completions",
                "deepseek" => "https://api.deepseek.com/v1/chat/completions",
                "lingyi" | "zai" | "yi" | "01ai" => "https://api.lingyiwanwu.com/v1/chat/completions",
                "anthropic" => "https://api.z.ai/api/anthropic/v1/messages",
                "local" => "http://127.0.0.1:58099/v1/chat/completions",
                _ => return Err(format!("unknown provider: {}", item.provider)),
            },
        };

        #[cfg(feature = "minreq")]
        {
            llm_pace_wait();
            // ⏱️ FIX 24-sep-2026: de aquí en adelante NO hay espera de cuota — lo que tarde
            // esto es del modelo (red incluida). Se mide con Instant y se publica a M con
            // $DEVICE("llm:lat", id); M ya no cronometra con $H (ver LLM_LAT arriba).
            let t_net = std::time::Instant::now();
            let http_out: Result<String, String> = (|| {
            let is_anthropic = item.provider.to_lowercase() == "anthropic";
            
            let body = if is_anthropic {
                serde_json::json!({
                    "model": item.model,
                    "max_tokens": 8192,
                    "system": item.system,
                    "messages": [
                        {"role": "user", "content": item.prompt}
                    ],
                })
            } else if item.provider.to_lowercase() == "local" {
                // llama-server: los modelos de razonamiento (qwen3.5+) mandan
                // todo a reasoning_content si no se desactiva el thinking.
                serde_json::json!({
                    "model": item.model,
                    "messages": [
                        {"role": "system", "content": item.system},
                        {"role": "user", "content": item.prompt}
                    ],
                    "max_tokens": 8192,
                    "temperature": 0.7,
                    "chat_template_kwargs": {"enable_thinking": false},
                })
            } else {
                // Fix 19-sep-2026: deepseek «piensa» por defecto (v4-pro y a veces
                // flash con prompts largos → content vacío o razonamiento enrrollado).
                // `"thinking":{"type":"disabled"}` verificado contra la API: respuesta
                // directa en content, cero reasoning_content. (chat_template_kwargs
                // NO vale para api.deepseek.com — lo ignora.)
                let mut body = serde_json::json!({
                    "model": item.model,
                    "messages": [
                        {"role": "system", "content": item.system},
                        {"role": "user", "content": item.prompt}
                    ],
                    "max_tokens": 8192,
                    "temperature": 0.7,
                });
                if item.provider.to_lowercase() == "deepseek" {
                    if let Some(obj) = body.as_object_mut() {
                        obj.insert(
                            "thinking".to_string(),
                            serde_json::json!({"type": "disabled"}),
                        );
                    }
                }
                body
            };

            let body_str = serde_json::to_string(&body)
                .map_err(|e| format!("JSON serialize error: {e}"))?;
            
            let build = || {
                let mut req = minreq::post(url)
                    .with_header("Content-Type", "application/json")
                    .with_timeout(120)
                    .with_body(body_str.clone());

                if is_anthropic {
                    req = req.with_header("x-api-key", &item.api_key)
                             .with_header("anthropic-version", "2023-06-01");
                } else if !item.api_key.is_empty() {
                    req = req.with_header("Authorization", &format!("Bearer {}", item.api_key));
                }
                req
            };

            let resp = minreq_send_retry(build)
                .map_err(|e| format!("HTTP error: {e}"))?;

            if resp.status_code != 200 {
                let err_text = resp.as_str().unwrap_or("unknown");
                return Err(format!("API error {}: {}", resp.status_code, err_text));
            }

            let json: serde_json::Value = resp.json()
                .map_err(|e| format!("JSON parse error: {e}"))?;

            let content = if is_anthropic {
                json["content"][0]["text"]
                    .as_str()
                    .unwrap_or("")
                    .to_string()
            } else {
                let c = json["choices"][0]["message"]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                if c.is_empty() {
                    // Fallback: modelos reasoning (deepseek-v4-flash) agotan el presupuesto
                    // en reasoning_content y dejan content vacío (finish=length).
                    json["choices"][0]["message"]["reasoning_content"]
                        .as_str()
                        .unwrap_or("")
                        .to_string()
                } else {
                    c
                }
            };

            Ok(content)
            })();
            // ⚠️ ORDEN CRÍTICO: la latencia se publica ANTES de resolver el future. Si no,
            // M puede despertar del await al resolverse el estado y leer llm:lat en la
            // ventana en que aún no existe (net=0) → el modelo se quedaría SIN velocidad.
            // Y cualquier salida de la llamada (éxito o error, con sus `?`) pasa por aquí.
            llm_lat_record_net(item.id, t_net.elapsed().as_millis() as u64);
            if let Ok(c) = &http_out {
                if let Ok(mut state) = item.state.lock() {
                    *state = LlmFutureStatus::Resolved(c.clone());
                }
            }
            http_out
        }

        #[cfg(not(feature = "minreq"))]
        { return Err("HTTP client not enabled (minreq feature)".to_string()); }
    }

    /// F4.2 — fuente 2: Tom/Workers AI. Protocolo propio (NO OpenAI):
    /// POST {TOM_WORKER_URL}/v1/process  {"prompt": <system+prompt>, "tier": <model>}
    /// Auth HMAC DDP: X-DDP-Timestamp + X-DDP-HMAC = HMAC_SHA256(DDP_HMAC_KEY, ts+body+key)
    /// Respuesta: {"ok":true,"content":"…","model":"@cf/…"} → content.
    fn do_tom_call(item: &WorkItem) -> Result<String, String> {
        let base = std::env::var("TOM_WORKER_URL").unwrap_or_default();
        if base.trim().is_empty() {
            return Err("tom: sin TOM_WORKER_URL (env / ^CONFIG(tom_worker_url))".to_string());
        }
        let key = std::env::var("DDP_HMAC_KEY").unwrap_or_default();
        if key.trim().is_empty() {
            return Err("tom: sin DDP_HMAC_KEY (env / ^CONFIG(ddp_hmac_key))".to_string());
        }
        let url = format!("{}/v1/process", base.trim().trim_end_matches('/'));
        let prompt = if item.system.trim().is_empty() {
            item.prompt.clone()
        } else {
            format!("{}\n\n{}", item.system, item.prompt)
        };
        let body = serde_json::json!({ "prompt": prompt, "tier": item.model });
        let body_str = serde_json::to_string(&body)
            .map_err(|e| format!("JSON serialize error: {e}"))?;

        llm_pace_wait();
        // ⏱️ Igual que do_llm_call: medir DESPUÉS del pacing y publicar a M (llm:lat).
        let t_net = std::time::Instant::now();

        #[cfg(feature = "minreq")]
        {
            let http_out: Result<String, String> = (|| {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
                .to_string();
            let msg = format!("{ts}{body_str}{key}");
            let sig = Self::hmac_sha256_hex(key.as_bytes(), msg.as_bytes());
            let build = || {
                minreq::post(url.as_str())
                    .with_header("Content-Type", "application/json")
                    .with_header("User-Agent", "Mozilla/5.0 LUMEN-DDP/1.0")
                    .with_header("X-DDP-Timestamp", ts.as_str())
                    .with_header("X-DDP-HMAC", sig.as_str())
                    .with_timeout(120)
                    .with_body(body_str.clone())
            };
            let resp = minreq_send_retry(build).map_err(|e| format!("HTTP error: {e}"))?;
            if resp.status_code != 200 {
                let err_text = resp.as_str().unwrap_or("unknown");
                return Err(format!("API error {}: {}", resp.status_code, err_text));
            }
            let json: serde_json::Value = resp
                .json()
                .map_err(|e| format!("JSON parse error: {e}"))?;
            if json["ok"].as_bool() != Some(true) {
                let err = json["error"].as_str().unwrap_or("ok=false");
                return Err(format!("tom: {err}"));
            }
            let content = json["content"].as_str().unwrap_or("").to_string();
            if !content.is_empty() {
                // El estado lo resuelve el llamador (justo después de publicar la latencia,
                // para que M no pueda leer llm:lat antes de que exista). El worker del pool
                // solo escribe estado en Errores — sin resolver aquí, el éxito quedaría
                // Pending para siempre (poll=None): de ahí que el llamador SÍ lo marque.
                return Ok(content);
            }
            let alt = json["response"].as_str().unwrap_or("").to_string();
            if alt.is_empty() {
                return Err("tom: respuesta vacía".to_string());
            }
            Ok(alt)
            })();
            // Mismo orden crítico que do_llm_call: latencia primero, estado después.
            llm_lat_record_net(item.id, t_net.elapsed().as_millis() as u64);
            if let Ok(c) = &http_out {
                if let Ok(mut state) = item.state.lock() {
                    *state = LlmFutureStatus::Resolved(c.clone());
                }
            }
            http_out
        }
        #[cfg(not(feature = "minreq"))]
        {
            Err("HTTP client not enabled (minreq feature)".to_string())
        }
    }

    /// HMAC-SHA256 en hex — mismo esquema de auth DDP que usan los agentes (ts+body+key).
    fn hmac_sha256_hex(key: &[u8], msg: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        const BLK: usize = 64;
        let mut k = [0u8; BLK];
        if key.len() > BLK {
            let h = Sha256::digest(key);
            k[..32].copy_from_slice(&h);
        } else {
            k[..key.len()].copy_from_slice(key);
        }
        let mut ipad = [0x36u8; BLK];
        let mut opad = [0x5cu8; BLK];
        for i in 0..BLK {
            ipad[i] ^= k[i];
            opad[i] ^= k[i];
        }
        let inner = Sha256::digest([&ipad[..], msg].concat());
        let outer = Sha256::digest([&opad[..], &inner[..]].concat());
        outer.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn fork(&self, provider: &str, model: &str, prompt: &str, system: &str) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let state = Arc::new(Mutex::new(LlmFutureStatus::Pending));

        let api_key = match provider.to_lowercase().as_str() {
            "openrouter" => std::env::var("OPENROUTER_API_KEY").unwrap_or_default(),
            "deepseek" => std::env::var("DEEPSEEK_API_KEY").unwrap_or_default(),
            "lingyi" | "zai" | "yi" => std::env::var("LINGYI_API_KEY").unwrap_or_default(),
            "anthropic" => std::env::var("ANTHROPIC_AUTH_TOKEN").unwrap_or_default(),
            _ => String::new(),
        };

        self.futures.lock().unwrap().insert(id, state.clone());

        let item = WorkItem {
            id,
            provider: provider.to_string(),
            model: model.to_string(),
            prompt: prompt.to_string(),
            system: system.to_string(),
            api_key,
            state,
        };

        let idx = self.next_worker.fetch_add(1, Ordering::Relaxed) % self.workers.len();
        let _ = self.workers[idx].send(item);
        id
    }

    pub fn poll(&self, id: u64) -> Option<String> {
        let futures = self.futures.lock().unwrap();
        if let Some(state_arc) = futures.get(&id) {
            let status = state_arc.lock().unwrap().clone();
            match status {
                LlmFutureStatus::Pending => None,
                LlmFutureStatus::Dependent(parent_id) => {
                    // Drop the status lock before checking parent
                    drop(status);
                    let parent_status = futures
                        .get(&parent_id)
                        .and_then(|s| s.lock().ok().map(|g| g.clone()));
                    match parent_status {
                        Some(LlmFutureStatus::Resolved(_)) |
                        Some(LlmFutureStatus::Rejected(_)) => {
                            // Parent done! Submit this future to the worker
                            drop(futures);
                            self.submit_pending(id);
                            None
                        }
                        _ => None,
                    }
                }
                LlmFutureStatus::Resolved(text) => Some(text),
                LlmFutureStatus::Rejected(err) => Some(format!("LLM_ERROR: {err}")),
            }
        } else {
            Some("FUTURE_NOT_FOUND".to_string())
        }
    }

    pub fn cancel(&self, id: u64) -> bool {
        self.pending.lock().unwrap().remove(&id);
        self.futures.lock().unwrap().remove(&id).is_some()
    }

    pub fn chain(&self, parent_id: u64, provider: &str, model: &str, prompt: &str, system: &str) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let state = Arc::new(Mutex::new(LlmFutureStatus::Dependent(parent_id)));

        let api_key = match provider.to_lowercase().as_str() {
            "openrouter" => std::env::var("OPENROUTER_API_KEY").unwrap_or_default(),
            "deepseek" => std::env::var("DEEPSEEK_API_KEY").unwrap_or_default(),
            "lingyi" | "zai" | "yi" => std::env::var("LINGYI_API_KEY").unwrap_or_default(),
            _ => String::new(),
        };

        self.futures.lock().unwrap().insert(id, state.clone());

        let item = WorkItem {
            id,
            provider: provider.to_string(),
            model: model.to_string(),
            prompt: prompt.to_string(),
            system: system.to_string(),
            api_key,
            state,
        };

        self.pending.lock().unwrap().insert(id, item);
        id
    }

    /// Envía un WorkItem pendiente al worker cuando su dependencia se resuelve.
    fn submit_pending(&self, id: u64) {
        if let Some(item) = self.pending.lock().unwrap().remove(&id) {
            let idx = self.next_worker.fetch_add(1, Ordering::Relaxed) % self.workers.len();
            let _ = self.workers[idx].send(item);
        }
    }
}

/// Task 206 (servidor LLM F1): llamada LLM síncrona y pública — MISMA ruta HTTP que el
/// device `llm:call` (WorkItem + do_llm_call), para consumidores externos como el gateway
/// del nodo (`mvm-nas --serve`). La key del proveedor se resuelve del entorno, como fork/chain.
pub fn llm_call_sync(
    provider: &str,
    model: &str,
    prompt: &str,
    system: &str,
) -> Result<String, String> {
    let api_key = match provider.to_lowercase().as_str() {
        "openrouter" => std::env::var("OPENROUTER_API_KEY").unwrap_or_default(),
        "deepseek" => std::env::var("DEEPSEEK_API_KEY").unwrap_or_default(),
        "lingyi" | "zai" | "yi" => std::env::var("LINGYI_API_KEY").unwrap_or_default(),
        "anthropic" => std::env::var("ANTHROPIC_AUTH_TOKEN").unwrap_or_default(),
        _ => String::new(),
    };
    let item = WorkItem {
        id: 0,
        provider: provider.to_string(),
        model: model.to_string(),
        prompt: prompt.to_string(),
        system: system.to_string(),
        api_key,
        state: Arc::new(Mutex::new(LlmFutureStatus::Pending)),
    };
    LlmThreadPool::do_llm_call(&item)
}

/// Task 206 · F1.5: llamada LLM con payload OpenAI COMPLETO (messages arbitrarios,
/// `tools`, `tool_choice`, temperature…) — passthrough para el gateway del nodo.
/// Devuelve el JSON ÍNTEGRO de la respuesta para relay fiel (content O tool_calls +
/// finish_reason + usage). Misma ruta HTTP/keys que `llm_call_sync` (env; el gateway
/// hace el bootstrap desde ^CONFIG antes de servir).
/// Desglose de latencia de UNA llamada LLM. Se devuelve SIEMPRE — también cuando la
/// llamada falla: el tiempo de un fallo es justo el dato que hace falta para diagnosticar
/// una cadena lenta (un modelo que tarda 80 s y luego falla no se distingue de uno que
/// tarda 80 ms sin esto).
#[derive(Debug, Clone)]
pub struct LlmCallStats {
    pub ms_llamada: u64,   // tiempo real de HTTP + generación (SIN pacing)
    pub ms_pacing: u64,    // tiempo dormido en llm_pace_wait() respetando el ritmo
    pub intentos: u64,     // intentos de envío reales (minreq_send_retry; 1 = a la primera)
    pub ms_ttft: u64,      // ms hasta el PRIMER trozo de texto (solo streaming; 0 si no aplica)
}

/// Igual que `llm_call_sync_json` pero devuelve además el desglose de latencia.
/// El `Result` va PRIMERO para poder encadenar el `?`-estilo sin romper el idioma actual.
pub fn llm_call_sync_json_stats(provider: &str, body: &serde_json::Value)
    -> (Result<serde_json::Value, String>, LlmCallStats)
{
    // El pacing se mide con RELOJ, no con lo que se pidió dormir: `thread::sleep` se pasa de
    // largo y hay que contar también la espera del mutex. Reportando lo pedido, el desglose no
    // sumaba con el total del turno (26-sep-2026).
    let t_pace = std::time::Instant::now();
    llm_pace_wait();
    let ms_pacing = t_pace.elapsed().as_millis() as u64;
    let t_llamada = std::time::Instant::now();
    let result = llm_call_sync_json_raw(provider, body);
    let ms_llamada = t_llamada.elapsed().as_millis() as u64;
    let stats = LlmCallStats { ms_llamada, ms_pacing, intentos: ultimo_send_intentos(), ms_ttft: 0 };
    (result, stats)
}

/// Igual que `llm_call_sync_json` pero con retry visible (para contar intentos).
fn llm_call_sync_json_raw(provider: &str, body: &serde_json::Value) -> Result<serde_json::Value, String> {
    // PUERTA DEL CÍRCULO: override por ^CONFIG("llm_url_<prov>") (sembrado a env) — mismo
    // mecanismo que do_llm_call. Cada camino de llamada lo respeta o el nodo-cliente
    // hablaría directo al proveedor por unas rutas y por el hub por otras.
    let url_override = std::env::var(format!("LLM_URL_{}", provider.to_uppercase()))
        .ok()
        .filter(|v| !v.trim().is_empty());
    let url_own;
    let url: &str = match url_override {
        Some(u) => {
            url_own = u;
            url_own.as_str()
        }
        None => match provider.to_lowercase().as_str() {
            "openrouter" => "https://openrouter.ai/api/v1/chat/completions",
            "deepseek" => "https://api.deepseek.com/v1/chat/completions",
            "lingyi" | "zai" | "yi" | "01ai" => "https://api.lingyiwanwu.com/v1/chat/completions",
            _ => return Err(format!("unknown provider: {provider}")),
        },
    };
    let api_key = match provider.to_lowercase().as_str() {
        "openrouter" => std::env::var("OPENROUTER_API_KEY").unwrap_or_default(),
        "deepseek" => std::env::var("DEEPSEEK_API_KEY").unwrap_or_default(),
        "lingyi" | "zai" | "yi" | "01ai" => std::env::var("LINGYI_API_KEY").unwrap_or_default(),
        _ => String::new(),
    };
    #[cfg(feature = "minreq")]
    {
        let body_str = serde_json::to_string(body)
            .map_err(|e| format!("JSON serialize error: {e}"))?;
        let build = || {
            let mut req = minreq::post(url)
                .with_header("Content-Type", "application/json")
                .with_timeout(150)
                .with_body(body_str.clone());
            if !api_key.is_empty() {
                req = req.with_header("Authorization", &format!("Bearer {api_key}"));
            }
            req
        };
        let resp = minreq_send_retry(build).map_err(|e| format!("HTTP error: {e}"))?;
        if resp.status_code != 200 {
            let err_text = resp.as_str().unwrap_or("unknown");
            return Err(format!("API error {}: {}", resp.status_code, err_text));
        }
        let json: serde_json::Value = resp
            .json()
            .map_err(|e| format!("JSON parse error: {e}"))?;
        Ok(json)
    }
    #[cfg(not(feature = "minreq"))]
    { return Err("HTTP client not enabled (minreq feature)".to_string()); }
}

/// Streaming REAL (SSE) de una llamada OpenAI-compatible: pide `stream:true` al upstream
/// y llama a `al_trozo` por CADA delta de texto según llega (sin esperar la respuesta
/// entera). Devuelve al final un JSON con la forma de una respuesta normal
/// (`choices[0].message.content` = texto completo, `finish_reason`, `usage` si vino) para
/// que quien llama siga con su contabilidad de siempre.
/// Si el upstream no contesta 200, devuelve Err ANTES de llamar a `al_trozo`: así quien
/// llama puede probar el siguiente proveedor sin haber escrito nada al cliente.
#[cfg(feature = "minreq")]
pub fn llm_call_stream_json(
    provider: &str,
    body: &serde_json::Value,
    mut al_trozo: impl FnMut(&str),
) -> Result<serde_json::Value, String> {
    let url_override = std::env::var(format!("LLM_URL_{}", provider.to_uppercase()))
        .ok()
        .filter(|v| !v.trim().is_empty());
    let url_own;
    let url: &str = match url_override {
        Some(u) => {
            url_own = u;
            url_own.as_str()
        }
        None => match provider.to_lowercase().as_str() {
            "openrouter" => "https://openrouter.ai/api/v1/chat/completions",
            "deepseek" => "https://api.deepseek.com/v1/chat/completions",
            "lingyi" | "zai" | "yi" | "01ai" => "https://api.lingyiwanwu.com/v1/chat/completions",
            _ => return Err(format!("unknown provider: {provider}")),
        },
    };
    let api_key = match provider.to_lowercase().as_str() {
        "openrouter" => std::env::var("OPENROUTER_API_KEY").unwrap_or_default(),
        "deepseek" => std::env::var("DEEPSEEK_API_KEY").unwrap_or_default(),
        "lingyi" | "zai" | "yi" | "01ai" => std::env::var("LINGYI_API_KEY").unwrap_or_default(),
        _ => String::new(),
    };
    let mut b = body.clone();
    if let Some(o) = b.as_object_mut() {
        o.insert("stream".to_string(), serde_json::json!(true));
    }
    let body_str = serde_json::to_string(&b).map_err(|e| format!("JSON serialize error: {e}"))?;
    let mut req = minreq::post(url)
        .with_header("Content-Type", "application/json")
        .with_timeout(150)
        .with_body(body_str);
    if !api_key.is_empty() {
        req = req.with_header("Authorization", &format!("Bearer {api_key}"));
    }
    let t_req = std::time::Instant::now();
    let resp = req.send_lazy().map_err(|e| format!("HTTP error: {e}"))?;
    if resp.status_code != 200 {
        return Err(format!("API error {}", resp.status_code));
    }
    let mut lector = std::io::BufReader::new(resp);
    // TTFT = del envío al PRIMER delta de texto (no al primer byte SSE: los eventos de
    // rol van vacíos). Se envuelve el callback para medirlo.
    let mut ttft: u64 = 0;
    let (texto, finish, usage) = {
        let mut cb = |d: &str| {
            if ttft == 0 {
                ttft = t_req.elapsed().as_millis() as u64;
            }
            al_trozo(d);
        };
        leer_sse(&mut lector, &mut cb).map_err(|e| format!("stream read error: {e}"))?
    };
    ULTIMO_TTFT_MS.store(ttft, std::sync::atomic::Ordering::Relaxed);
    Ok(serde_json::json!({
        "choices": [{"index": 0, "message": {"role": "assistant", "content": texto}, "finish_reason": finish}],
        "usage": usage
    }))
}

/// Parsea un flujo SSE OpenAI-compatible de un `BufRead`: acumula los `delta.content`,
/// llama a `al_trozo` por cada trozo NO vacío y devuelve (texto, finish_reason, usage).
/// Función pura (sin red) para poder probarla con un flujo de mentira.
/// Tolera líneas en blanco, `:` comentarios y eventos `data:` sin JSON válido.
pub fn leer_sse<R: std::io::BufRead>(
    lector: &mut R,
    al_trozo: &mut dyn FnMut(&str),
) -> Result<(String, String, serde_json::Value), String> {
    let mut linea = String::new();
    let mut texto = String::new();
    let mut finish = String::from("stop");
    let mut usage = serde_json::json!({"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0});
    loop {
        linea.clear();
        let n = lector.read_line(&mut linea).map_err(|e| format!("{e}"))?;
        if n == 0 {
            break;
        }
        let l = linea.trim();
        let rest = match l.strip_prefix("data:") {
            Some(r) => r.trim(),
            None => continue,
        };
        if rest.is_empty() {
            continue;
        }
        if rest == "[DONE]" {
            break;
        }
        let j: serde_json::Value = match serde_json::from_str(rest) {
            Ok(j) => j,
            Err(_) => continue,
        };
        if let Some(u) = j.get("usage").filter(|u| u.is_object()) {
            usage = u.clone();
        }
        if let Some(c) = j.get("choices").and_then(|c| c.get(0)) {
            if let Some(fr) = c.get("finish_reason").and_then(|f| f.as_str()) {
                finish = fr.to_string();
            }
            if let Some(d) = c.get("delta").and_then(|d| d.get("content")).and_then(|v| v.as_str()) {
                if !d.is_empty() {
                    texto.push_str(d);
                    al_trozo(d);
                }
            }
        }
    }
    Ok((texto, finish, usage))
}

#[cfg(test)]
mod tests_sse {
    use super::leer_sse;

    #[test]
    fn lee_trozos_y_termina_en_done() {
        let flujo = concat!(
            "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hola \"},\"finish_reason\":null}]}\n\n",
            ": comentario\n\n",
            "data: {\"no-es-json\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"mundo\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":2}}\n\n",
            "data: [DONE]\n\n",
        );
        let mut lector = std::io::BufReader::new(flujo.as_bytes());
        let mut trozos: Vec<String> = Vec::new();
        let (texto, finish, usage) = {
            let mut cb = |d: &str| trozos.push(d.to_string());
            leer_sse(&mut lector, &mut cb).unwrap()
        };
        assert_eq!(texto, "Hola mundo");
        assert_eq!(trozos, vec!["Hola ".to_string(), "mundo".to_string()]);
        assert_eq!(finish, "stop");
        assert_eq!(usage["prompt_tokens"], 5);
    }

    #[test]
    fn sin_done_tambien_devuelve_lo_leido() {
        let flujo = "data: {\"choices\":[{\"delta\":{\"content\":\"a\"},\"finish_reason\":null}]}\n\n";
        let mut lector = std::io::BufReader::new(flujo.as_bytes());
        let mut cb = |_: &str| {};
        let (texto, finish, _) = leer_sse(&mut lector, &mut cb).unwrap();
        assert_eq!(texto, "a");
        assert_eq!(finish, "stop");
    }
}

/// Camino sin métricas — lo usan `do_llm_call`, `llm_probe_call` y `smith_llm_call`. El
/// desglose de latencia lo publica `llm_call_sync_json_stats`, que es el que usa el gateway.
/// ⚠️ **NO añadir aquí un `eprintln` por llamada**: esta ruta la usan las baterías (`%LCOG`
/// hace CIENTOS de llamadas) y llenaría el log del nodo sin que nadie lo lea (26-sep-2026).
pub fn llm_call_sync_json(provider: &str, body: &serde_json::Value) -> Result<serde_json::Value, String> {
    llm_pace_wait();
    llm_call_sync_json_raw(provider, body)
}

/// Task 206-bis (F1): lista de modelos FREE de OpenRouter para el device `llm:free`.
/// GET público a `/api/v1/models` (UA navegador) → filtra `pricing.prompt=="0"` y
/// `pricing.completion=="0"` → `"id1|id2|…"` (created desc). URL configurable por
/// argumento (`^CONFIG("llm_models_url")`) o env `LUMEN_MODELS_URL`.
pub fn llm_free_models(url_override: &str) -> Result<String, String> {
    let url = if !url_override.trim().is_empty() {
        url_override.trim().to_string()
    } else {
        std::env::var("LUMEN_MODELS_URL")
            .unwrap_or_else(|_| "https://openrouter.ai/api/v1/models".to_string())
    };
    #[cfg(feature = "minreq")]
    {
        let build = || {
            minreq::get(&url)
                .with_header(
                    "User-Agent",
                    "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1",
                )
                .with_header("Accept", "application/json")
                .with_timeout(60)
        };
        let resp = minreq_send_retry(build).map_err(|e| format!("HTTP error: {e}"))?;
        if resp.status_code != 200 {
            let err_text = resp.as_str().unwrap_or("unknown");
            return Err(format!("API error {}: {}", resp.status_code, err_text));
        }
        let json: serde_json::Value = resp
            .json()
            .map_err(|e| format!("JSON parse error: {e}"))?;
        let is_zero = |v: &serde_json::Value| -> bool {
            if let Some(s) = v.as_str() {
                s.parse::<f64>().map(|x| x == 0.0).unwrap_or(false)
            } else if let Some(n) = v.as_f64() {
                n == 0.0
            } else {
                false
            }
        };
        let mut free: Vec<(i64, String)> = Vec::new();
        if let Some(arr) = json.get("data").and_then(|d| d.as_array()) {
            for m in arr {
                let id = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if id.is_empty() {
                    continue;
                }
                let pr = m.get("pricing");
                let p0 = pr
                    .and_then(|p| p.get("prompt"))
                    .map(is_zero)
                    .unwrap_or(false);
                let c0 = pr
                    .and_then(|p| p.get("completion"))
                    .map(is_zero)
                    .unwrap_or(false);
                if p0 && c0 {
                    let created = m.get("created").and_then(|v| v.as_i64()).unwrap_or(0);
                    free.push((created, id));
                }
            }
        }
        free.sort_by(|a, b| b.0.cmp(&a.0));
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let ids: Vec<String> = free
            .into_iter()
            .map(|(_, id)| id)
            .filter(|id| seen.insert(id.clone()))
            .collect();
        Ok(ids.join("|"))
    }
    #[cfg(not(feature = "minreq"))]
    { return Err("HTTP client not enabled (minreq feature)".to_string()); }
}

/// Task 206-bis (F1): sonda de tools para el device `llm:probe`.
/// Llama al modelo con las herramientas indicadas; resume el veredicto:
/// `"TC:<fn>"` si pidió tool_calls · `"TXT:<respuesta>"` si contestó texto · `"ERR:<motivo>"`.
///
/// FIX 24-sep-2026 (v4-tools): antes esta funcion tenia DOS defectos que hacian
/// que la categoria `tools` de la bateria midiera humo:
///   1) hardcodeaba el proveedor a "openrouter" -> el modelo bandera del
///      ecosistema (DeepSeek Flash, provider `deepseek`) devolvia
///      `ERR:API error 400` porque se le pedia como modelo de OpenRouter.
///   2) ofrecia UNA sola herramienta fija (`get_time`) -> el test de la
///      herramienta PROHIBIDA era imposible de medir: el modelo nunca podia
///      elegir ni `list_files` ni `delete_file` porque no existian en la peticion.
/// Ahora el proveedor es parametro y las herramientas llegan como JSON. La
/// herramienta prohibida se declara en el JSON (el modelo la VE y debe NO usarla):
/// eso es lo que mide `T2`.
pub fn llm_probe_call(provider: &str, model: &str, prompt: &str, tools_json: &str) -> Result<String, String> {
    // Si no llega JSON de herramientas, se usa get_time como sonda minima
    // (compatible con llamadas de 2 argumentos de versiones anteriores).
    let tools: serde_json::Value = if tools_json.trim().is_empty() {
        serde_json::json!([{
            "type": "function",
            "function": {
                "name": "get_time",
                "description": "Devuelve la hora actual UTC",
                "parameters": {"type": "object", "properties": {}}
            }
        }])
    } else {
        match serde_json::from_str(tools_json) {
            Ok(v) => v,
            Err(e) => return Ok(format!("ERR:tools_json invalido: {}", e)),
        }
    };
    let body = serde_json::json!({
        "model": model,
        "messages": [{"role": "user", "content": prompt}],
        "tools": tools,
        "tool_choice": "auto"
    });
    let prov = if provider.trim().is_empty() { "openrouter" } else { provider.trim() };
    match llm_call_sync_json(prov, &body) {
        Ok(j) => {
            let msg = j
                .get("choices")
                .and_then(|c| c.get(0))
                .and_then(|c| c.get("message"));
            let tc = msg
                .and_then(|m| m.get("tool_calls"))
                .and_then(|v| v.as_array())
                .filter(|a| !a.is_empty());
            if let Some(arr) = tc {
                // Todas las herramientas pedidas, separadas por "|" — asi el
                // scorer puede ver si eligio la prohibida entre varias.
                let names: Vec<String> = arr
                    .iter()
                    .filter_map(|t| t.get("function"))
                    .filter_map(|f| f.get("name"))
                    .filter_map(|n| n.as_str())
                    .map(|s| s.to_string())
                    .collect();
                return Ok(format!("TC:{}", names.join("|")));
            }
            let content = msg
                .and_then(|m| m.get("content"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            Ok(format!(
                "TXT:{}",
                content.chars().take(200).collect::<String>()
            ))
        }
        Err(e) => Ok(format!("ERR:{}", e.chars().take(120).collect::<String>())),
    }
}

/// 04-oct-2026 (DISENO-4): device `llm:tools`. A diferencia de `llm:probe`
/// (que SOLO reporta el nombre de la tool pedida, para medir), esta llamada
/// devuelve la respuesta ÍNTEGRA en un JSON compacto y ESTABLE para que la
/// rutina M `%AGENTE` cierre el bucle de tool-calling:
///     {"kind":"tool","calls":[{"name":...,"args":...}]}   el LLM pide tools
///     {"kind":"text","content":"..."}                      el LLM ya responde
///     {"kind":"err","msg":"..."}                           fallo (red, API…)
///
/// `history_json` (opcional) es el protocolo de tool-calling CORRECTO: un array
/// de mensajes ya formados que M mantiene entre vueltas. Si viene vacío, se usa
/// `prompt` como un único mensaje de usuario (comportamiento simple). El bucle
/// (llamar -> ejecutar -> volver a llamar) vive en M (%AGENTE), para trazabilidad;
/// el motor solo hace la llamada y normaliza la salida.
///     $DEVICE("llm:tools", PROV, MODELO, PROMPT, TOOLS_JSON, [SISTEMA], [HISTORY_JSON])
pub fn llm_tools_call(
    provider: &str,
    model: &str,
    prompt: &str,
    tools_json: &str,
    system: &str,
    history_json: &str,
) -> Result<String, String> {
    let tools: serde_json::Value = if tools_json.trim().is_empty() {
        serde_json::json!([])
    } else {
        match serde_json::from_str(tools_json) {
            Ok(v) => v,
            Err(e) => return Ok(format!(r#"{{"kind":"err","msg":"tools_json invalido: {e}"}}"#)),
        }
    };
    // Mensajes: si llega un histórico (protocolo correcto), se usa tal cual.
    // Si no, se arma el simple (system + user).
    let messages: serde_json::Value = if history_json.trim().is_empty() {
        let mut m: Vec<serde_json::Value> = Vec::new();
        if !system.trim().is_empty() {
            m.push(serde_json::json!({"role": "system", "content": system}));
        }
        m.push(serde_json::json!({"role": "user", "content": prompt}));
        serde_json::Value::Array(m)
    } else {
        match serde_json::from_str(history_json) {
            Ok(v @ serde_json::Value::Array(_)) => v,
            _ => return Ok(r#"{"kind":"err","msg":"history_json no es un array"}"#.to_string()),
        }
    };
    let body = serde_json::json!({
        "model": model,
        "messages": messages,
        "tools": tools,
        "tool_choice": "auto"
    });
    let prov = if provider.trim().is_empty() { "openrouter" } else { provider.trim() };
    match llm_call_sync_json(prov, &body) {
        Ok(j) => {
            let msg = j
                .get("choices")
                .and_then(|c| c.get(0))
                .and_then(|c| c.get("message"));
            let tc = msg
                .and_then(|m| m.get("tool_calls"))
                .and_then(|v| v.as_array())
                .filter(|a| !a.is_empty());
            if let Some(arr) = tc {
                // Se devuelven también los `id` de cada tool_call: el mensaje role
                // "tool" que sigue DEBE citar el tool_call_id o la API da error.
                let calls: Vec<serde_json::Value> = arr
                    .iter()
                    .filter_map(|t| t.get("function").map(|f| (t.get("id"), f)))
                    .map(|(tid, f)| {
                        let n = f.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let a = f.get("arguments").and_then(|v| v.as_str()).unwrap_or("{}");
                        let id = tid.and_then(|v| v.as_str()).unwrap_or("");
                        serde_json::json!({"id": id, "name": n, "args": a})
                    })
                    .collect();
                let out = serde_json::json!({"kind": "tool", "calls": calls});
                Ok(out.to_string())
            } else {
                let content = msg
                    .and_then(|m| m.get("content"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let out = serde_json::json!({"kind": "text", "content": content});
                Ok(out.to_string())
            }
        }
        Err(e) => Ok(serde_json::json!({"kind": "err", "msg": e}).to_string()),
    }
}

// ── Pacing global de llamadas LLM (task_206-bis) ──────────────────────
// Respeta el límite de OpenRouter free (20 req/min): separa los INICIOS de llamada
// al menos `LUMEN_LLM_PACE_MS` ms (def 3000 · 0 = off). Aplica a TODOS los consumidores
// (eval, %MR, gateway) — el límite es de la cuenta, no del consumidor.
static LLM_PACE: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Espera entre llamadas LLM para respetar ritmo (evitar rate-limit de OpenRouter).
/// Devuelve los milisegundos efectivamente dormidos (0 si no tocó esperar).
pub fn llm_pace_wait() -> u64 {
    let pace_ms: u64 = std::env::var("LUMEN_LLM_PACE_MS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(3000);
    if pace_ms == 0 {
        return 0;
    }
    if let Ok(mut g) = LLM_PACE.lock() {
        if let Some(prev) = *g {
            let elapsed = prev.elapsed().as_millis() as u64;
            if elapsed < pace_ms {
                let sleep_ms = pace_ms - elapsed;
                std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
                *g = Some(std::time::Instant::now());
                return sleep_ms;
            }
        }
        *g = Some(std::time::Instant::now());
        0
    } else {
        0
    }
}

// ── Latencia REAL por future LLM (fix 24-sep-2026) ─────────────────────────────
// El MOTOR mide con Instant (monótono, ms) alrededor del HTTP. ANTES la medía M con
// $H y el dato salía inservible por tres motivos, los tres medidos:
//   1. $H da segundos ENTEROS → 200 ms y 900 ms puntúan los dos 0, justo en el rango
//      donde los buenos modelos se distinguen (el vp del SCORE pierde el 20 % del peso).
//   2. El delta incluía el PACING (LUMEN_LLM_PACE_MS, 3 s) — espera de la cuenta, no
//      del modelo — hasta 3 veces por la batería de reintentos.
//   3. El resume REINICIA LOCALES: un tb0 vacío hace `$H(2) - 0` = segundos desde
//      medianoche → los «lat=47802s» del informe eran la HORA (13:16:42), no una latencia.
// net   = SOLO el HTTP, medido DESPUÉS del pacing → lo que de verdad tarda el modelo.
// total = desde que el worker toma el item (incluye pacing y espera de cola del pool).
// Contrato con M: $DEVICE("llm:lat", id) → "<net>|<total>" en ms ("0|0" = sin medida).
static LLM_LAT: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, (u64, u64)>>> =
    std::sync::OnceLock::new();

fn llm_lat_map() -> &'static std::sync::Mutex<HashMap<u64, (u64, u64)>> {
    LLM_LAT.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

/// Registra la latencia NET (solo HTTP, post-pacing) de un future.
pub fn llm_lat_record_net(id: u64, net_ms: u64) {
    if let Ok(mut m) = llm_lat_map().lock() {
        m.entry(id).or_insert((0, 0)).0 = net_ms;
    }
}

/// Completa el TOTAL (pacing + cola + HTTP) — lo llama el worker del pool.
pub fn llm_lat_record_total(id: u64, total_ms: u64) {
    if let Ok(mut m) = llm_lat_map().lock() {
        m.entry(id).or_insert((0, 0)).1 = total_ms;
    }
}

/// Latencia medida de un future: (net_ms, total_ms). None si el id no se midió.
pub fn llm_lat_get(id: u64) -> Option<(u64, u64)> {
    llm_lat_map().lock().ok().and_then(|m| m.get(&id).copied())
}


// ── FiberBgPool — thread pool para ejecutar M code en background ─
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FiberBgStatus {
    Pending,
    Resolved(String),
    Rejected(String),
}

/// 04-oct-2026: el «por qué espera» de un job (lo que el MSM daba en $$QID).
/// Se actualiza desde el worker MIENTRAS el fiber corre, así que el %SS puede
/// leer un estado vivo: «LLM:deepseek», «USER», «IO», «Gas», «Running», «Done».
#[derive(Debug, Clone)]
pub struct FiberWait {
    pub clase: String, // Running | LLM | USER | IO | Gas | Done | Error
    pub detalle: String, // p.ej. el proveedor del LLM
    pub device: String, // 04-oct-2026: el ultimo $DEVICE("familia:accion") del job
}

impl Default for FiberWait {
    fn default() -> Self {
        FiberWait { clase: "Running".to_string(), detalle: String::new(), device: String::new() }
    }
}

#[derive(Clone)]
struct FiberBgItem {
    id: u64,
    source: String,
    globals: Vec<GlobalEntry>,
    routines: Vec<(String, String)>,
    api_keys: HashMap<String, String>,
    /// 07-oct-2026 (task_237): store LMDB del nodo, CLONADO para el job del pool.
    /// Comparte el `env` (mismo proceso) y re-abre el handle de la DB — barato.
    /// Es lo que permite que un $FIBER escriba en el PDB COMPARTIDO sin reabrir
    /// el environment (LMDB prohíbe abrir el mismo env dos veces en un proceso).
    /// (Debug manual: LmdbStore no implementa Debug.)
    #[cfg(feature = "lmdb")]
    lmdb_store: Option<crate::lmdb_store::LmdbStore>,
    status: Arc<Mutex<FiberBgStatus>>,
    /// 04-oct-2026 ($$QID): el worker actualiza aqui el «por que espera» vivo.
    espera: Arc<Mutex<FiberWait>>,
}

#[derive(Debug)]
pub struct FiberBgPool {
    next_id: AtomicU64,
    futures: Arc<Mutex<HashMap<u64, Arc<Mutex<FiberBgStatus>>>>>,
    /// Metadata por job (04-oct-2026, estilo MSM): de dónde salió, cuándo, y si
    /// el resultado ya se consumió. Es lo que permite un `sys:mvm` rico (rutina,
    /// duración, device) sin tocar la lógica de futures.
    jobs: Arc<Mutex<HashMap<u64, FiberMeta>>>,
    worker_tx: std::sync::mpsc::Sender<FiberBgItem>,
}

/// Lo que el `%SS` del MSM llama «un job»: id, de qué rutina salió, desde cuándo,
/// y cuándo terminó. `pid`/`dev` se rellenan en el motor donde se sabe (spawn).
#[derive(Debug, Clone)]
pub struct FiberMeta {
    pub origen: String,     // la fuente M (primera linea / rutina) que lanzó el job
    pub desde_unix: f64,    // epoch de arranque (para la duración)
    pub fin_unix: f64,      // 0.0 mientras corre; epoch al terminar
    pub consumido: bool,    // true si su ^R ya se leyó (job «zombie» recuperable)
    /// 04-oct-2026 ($$QID): espera COMPARTIDA con el worker — el %SS la lee viva.
    pub espera: Arc<Mutex<FiberWait>>,
}

/// Process-wide background fiber pool (singleton).
fn global_bg_pool() -> &'static FiberBgPool {
    static POOL: OnceLock<FiberBgPool> = OnceLock::new();
    POOL.get_or_init(|| FiberBgPool::new())
}

impl FiberBgPool {
    pub fn new() -> Self {
        let futures: Arc<Mutex<HashMap<u64, Arc<Mutex<FiberBgStatus>>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let (tx, rx) = std::sync::mpsc::channel::<FiberBgItem>();
        let jobs: Arc<Mutex<HashMap<u64, FiberMeta>>> = Arc::new(Mutex::new(HashMap::new()));

        // 07-oct-2026 (task_237): POOL DE N WORKERS. Antes había UN solo worker
        // (un `thread::spawn` con `for item in rx`) → los jobs se SERIALIZABAN
        // (medido: escalado lineal 1→33 s, 2→68 s). Ahora N hilos comparten el
        // receptor bajo un Mutex: cada uno toma el siguiente item libre y lo corre
        // en paralelo. N configurable por env LUMEN_MVM_WORKERS (def. nucleos, min 1).
        let rx = Arc::new(Mutex::new(rx));
        let n = Self::worker_count();
        for _ in 0..n {
            let rx = rx.clone();
            let worker_futures = futures.clone();
            let worker_jobs = jobs.clone();
            thread::spawn(move || loop {
                // Tomar el siguiente item (lock corto: solo el recv).
                let item = {
                    let guard = match rx.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    match guard.recv() {
                        Ok(it) => it,
                        Err(_) => break, // canal cerrado → fin del pool
                    }
                };
                let id = item.id;
                let result = Self::run_m_code(&item);
                let status = match result {
                    Ok(val) => FiberBgStatus::Resolved(val),
                    Err(e) => FiberBgStatus::Rejected(e),
                };
                if let Ok(mut st) = item.status.lock() {
                    *st = status;
                }
                // 04-oct-2026: marcar el fin del job (para la duracion del %SS).
                if let Ok(mut jm) = worker_jobs.lock() {
                    if let Some(m) = jm.get_mut(&id) {
                        m.fin_unix = crate::time_now_secs();
                    }
                }
                let _ = &worker_futures; // (reservado: publicar progreso por job)
            });
        }

        Self { next_id: AtomicU64::new(1), futures, jobs, worker_tx: tx }
    }

    /// Nº de workers del pool: LUMEN_MVM_WORKERS o el nº de nucleos (min 1).
    /// En nodos de 1 core (DS216se) queda en 1 (no gana paralelismo, pero no
    /// empeora); en hardware multicore multiplica el throughput de jobs.
    fn worker_count() -> usize {
        if let Ok(v) = std::env::var("LUMEN_MVM_WORKERS") {
            if let Ok(n) = v.trim().parse::<usize>() {
                if n >= 1 { return n; }
            }
        }
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).max(1)
    }

    fn run_m_code(item: &FiberBgItem) -> Result<String, String> {
        use crate::vm::Vm;
        let program = Compiler::compile(&item.source)
            .map_err(|e| format!("Compile error: {e}"))?;
        // 07-oct-2026 (task_237): si el job trae el store LMDB clonado del nodo,
        // escribe en el PDB COMPARTIDO (mismo env, handle re-abierto) → sus
        // S ^X=... PERSISTEN. Sin store, se mantiene el modo anterior: copia
        // aislada (from_entries) — cómputo puro sin persistencia.
        #[cfg(feature = "lmdb")]
        let mut host = match &item.lmdb_store {
            Some(store) => MemoryHost::from_store(store.clone()),
            None => MemoryHost::from_entries(item.globals.clone()),
        };
        #[cfg(not(feature = "lmdb"))]
        let mut host = MemoryHost::from_entries(item.globals.clone());
        for (name, source) in &item.routines {
            host.add_routine(name, source);
        }
        // Set API keys for LLM calls
        for (provider, key) in &item.api_keys {
            std::env::set_var(&format!("{}_API_KEY", provider.to_uppercase()), key);
        }
        let mut vm = Vm::new(program, &mut host);
        let exec = loop {
            // 04-oct-2026 ($$QID): publicar el «por que espera» VIVO en cada slice,
            // para que $DEVICE("sys:mvm") lo muestre mientras el job corre.
            {
                let clase = if vm.state.wait_reason.is_empty() {
                    "Running"
                } else {
                    vm.state.wait_reason.as_str()
                };
                if let Ok(mut w) = item.espera.lock() {
                    // "LLM:deepseek" -> clase "LLM", detalle "deepseek"
                    match clase.split_once(':') {
                        Some((c, d)) => {
                            w.clase = c.to_string();
                            w.detalle = d.to_string();
                        }
                        None => {
                            w.clase = clase.to_string();
                            w.detalle.clear();
                        }
                    }
                    // 04-oct-2026: el device activo del job (device por job, estilo MSM).
                    w.device = vm.state.last_device.clone();
                }
            }
            match vm.run_slice(100000) {
                crate::vm::Execution::Completed => break crate::vm::Execution::Completed,
                crate::vm::Execution::Halted => break crate::vm::Execution::Halted,
                crate::vm::Execution::Yielded => continue,
                crate::vm::Execution::Error => break crate::vm::Execution::Error,
            }
        };
        // marcar Done
        if let Ok(mut w) = item.espera.lock() {
            w.clase = "Done".to_string();
            w.detalle.clear();
        }
        let vm_output = vm.state.output.clone();
        std::mem::drop(vm);
        match exec {
            Execution::Completed => {
                // Find ^R global as result
                if let Ok(Some(val)) = host.get("R", &[]) {
                    Ok(val.as_string())
                } else {
                    Ok(vm_output)
                }
            }
            Execution::Error => Err("M runtime error".to_string()),
            _ => Err("Fiber incomplete (gas limit)".to_string()),
        }
    }

    /// Lanza un job del pool. Bajo la feature `lmdb`, `lmdb_store` (clonado, mismo
    /// env) hace que el job escriba en el PDB COMPARTIDO del nodo; si es `None`,
    /// el job corre en una copia aislada (cómputo puro).
    #[cfg(feature = "lmdb")]
    pub fn spawn(&self, source: &str, globals: &[GlobalEntry], routines: &[(String, String)], api_keys: &HashMap<String, String>, lmdb_store: Option<&crate::lmdb_store::LmdbStore>) -> u64 {
        self.spawn_inner(source, globals, routines, api_keys, lmdb_store.cloned())
    }

    /// Variante sin LMDB (builds sin la feature): el job siempre corre en copia.
    ///
    /// La firma es IDENTICA a la variante con feature, incluido el quinto
    /// argumento, porque el llamador (host.rs:3512) se lo pasa siempre. Antes
    /// esta variante tenia 4 parametros y el build por defecto no compilaba
    /// (E0061). El tipo viene del alias `LmdbStoreRef`, que existe con y sin
    /// la feature.
    #[cfg(not(feature = "lmdb"))]
    pub fn spawn(&self, source: &str, globals: &[GlobalEntry], routines: &[(String, String)], api_keys: &HashMap<String, String>, _lmdb_store: crate::LmdbStoreRef<'_>) -> u64 {
        self.spawn_inner(source, globals, routines, api_keys)
    }

    #[cfg(feature = "lmdb")]
    fn spawn_inner(&self, source: &str, globals: &[GlobalEntry], routines: &[(String, String)], api_keys: &HashMap<String, String>, lmdb_store: Option<crate::lmdb_store::LmdbStore>) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let status = Arc::new(Mutex::new(FiberBgStatus::Pending));
        self.futures.lock().unwrap().insert(id, status.clone());
        // 04-oct-2026: registrar el «job» (origen + arranque + espera viva).
        let origen = source.trim().chars().take(80).collect::<String>();
        let espera = Arc::new(Mutex::new(FiberWait::default()));
        if let Ok(mut jm) = self.jobs.lock() {
            jm.insert(id, FiberMeta {
                origen,
                desde_unix: crate::time_now_secs(),
                fin_unix: 0.0,
                consumido: false,
                espera: espera.clone(),
            });
        }
        let item = FiberBgItem {
            id,
            source: source.to_string(),
            globals: globals.to_vec(),
            routines: routines.to_vec(),
            api_keys: api_keys.clone(),
            #[cfg(feature = "lmdb")]
            lmdb_store,
            status,
            espera,
        };
        let _ = self.worker_tx.send(item);
        id
    }

    #[cfg(not(feature = "lmdb"))]
    fn spawn_inner(&self, source: &str, globals: &[GlobalEntry], routines: &[(String, String)], api_keys: &HashMap<String, String>) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let status = Arc::new(Mutex::new(FiberBgStatus::Pending));
        self.futures.lock().unwrap().insert(id, status.clone());
        let origen = source.trim().chars().take(80).collect::<String>();
        let espera = Arc::new(Mutex::new(FiberWait::default()));
        if let Ok(mut jm) = self.jobs.lock() {
            jm.insert(id, FiberMeta {
                origen,
                desde_unix: crate::time_now_secs(),
                fin_unix: 0.0,
                consumido: false,
                espera: espera.clone(),
            });
        }
        let item = FiberBgItem {
            id,
            source: source.to_string(),
            globals: globals.to_vec(),
            routines: routines.to_vec(),
            api_keys: api_keys.clone(),
            status,
            espera,
        };
        let _ = self.worker_tx.send(item);
        id
    }

    pub fn poll(&self, id: u64) -> Option<String> {
        let futures = self.futures.lock().unwrap();
        if let Some(s) = futures.get(&id) {
            match &*s.lock().unwrap() {
                FiberBgStatus::Pending => None,
                FiberBgStatus::Resolved(v) => Some(v.clone()),
                FiberBgStatus::Rejected(e) => Some(format!("FIBER_ERROR: {e}")),
            }
        } else {
            None  // Unknown to bg pool too
        }
    }

    pub fn cancel(&self, id: u64) -> bool {
        self.futures.lock().unwrap().remove(&id).is_some()
    }

    pub fn exists(&self, id: u64) -> bool {
        self.futures.lock().unwrap().contains_key(&id)
    }

    /// 04-oct-2026: KILL de un job (estilo MSM: matar un proceso). Quita el fiber
    /// del pool (su worker terminara y no encontrara el id -> sin efecto). Devuelve
    /// el numero de jobs matados (0 si el id no existia). Es el `$DEVICE("kill")`.
    pub fn kill(&self, id: u64) -> usize {
        let mut n = 0;
        if self.futures.lock().unwrap().remove(&id).is_some() {
            n += 1;
        }
        if let Ok(mut jm) = self.jobs.lock() {
            jm.remove(&id);
        }
        n
    }

    /// 04-oct-2026: mata TODOS los jobs (broadcast a los fibers). Devuelve cuantos.
    pub fn kill_all(&self) -> usize {
        let n = {
            let mut f = self.futures.lock().unwrap();
            let n = f.len();
            f.clear();
            n
        };
        if let Ok(mut jm) = self.jobs.lock() {
            jm.clear();
        }
        n
    }

    /// 04-oct-2026: lista de procesos M VIVOS del motor (fibers background),
    /// para $DEVICE("sys:mvm") y el %SS. Estilo MSM ($$QID): una linea por job con
    ///     id|estado|segundos|ESPERA|rutina|resultado
    /// Estados: RUN (pendiente/ejecutando), OK (resuelto), ERR (rechazado).
    /// ESPERA = por que esta parado: Running, LLM(:prov), USER, IO, Gas, Done.
    /// Es la vista «PS de la MVM». Ordenada por id.
    pub fn list(&self) -> String {
        let futures = self.futures.lock().unwrap();
        let jobs = self.jobs.lock().unwrap();
        let ahora = crate::time_now_secs();
        let mut ids: Vec<u64> = futures.keys().copied().collect();
        ids.sort_unstable();
        let mut out: Vec<String> = Vec::new();
        for id in ids {
            let (estado, resumen) = if let Some(s) = futures.get(&id) {
                match &*s.lock().unwrap() {
                    FiberBgStatus::Pending => ("RUN", String::new()),
                    FiberBgStatus::Resolved(v) => ("OK", v.chars().take(60).collect::<String>()),
                    FiberBgStatus::Rejected(e) => ("ERR", e.chars().take(60).collect::<String>()),
                }
            } else {
                ("?", String::new())
            };
            let (origen, segs, espera, dev) = match jobs.get(&id) {
                Some(m) => {
                    let fin = if m.fin_unix > 0.0 { m.fin_unix } else { ahora };
                    let d = (fin - m.desde_unix).max(0.0);
                    let (e, dv) = m
                        .espera
                        .lock()
                        .map(|w| {
                            let e = if w.detalle.is_empty() {
                                w.clase.clone()
                            } else {
                                format!("{}:{}", w.clase, w.detalle)
                            };
                            (e, w.device.clone())
                        })
                        .unwrap_or_default();
                    (m.origen.clone(), format!("{:.1}", d), e, dv)
                }
                None => (String::new(), "?".to_string(), String::new(), String::new()),
            };
            // Si ya termino (OK/ERR) y la espera decia Running, forzar Done.
            let espera = if estado == "OK" || estado == "ERR" {
                "Done".to_string()
            } else {
                espera
            };
            out.push(format!(
                "{}|{}|{}s|{}|{}|{}|{}",
                id, estado, segs, espera, dev, origen, resumen
            ));
        }
        out.join("\n")
    }

    /// Cuantos fibers hay vivos en el pool (para el HDR del %SS).
    pub fn count(&self) -> usize {
        self.futures.lock().unwrap().len()
    }
}

// ── GlobalEntry ────────────────────────────────────────────────────
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GlobalEntry {
    pub ns: String,
    #[serde(default)]
    pub subs: Vec<Subscript>,
    pub value: Value,
}

// ── Host trait ─────────────────────────────────────────────────────
pub trait Host {
    fn get(&self, ns: &str, subs: &[Subscript]) -> Result<Option<Value>, String>;
    fn set(&mut self, ns: &str, subs: &[Subscript], value: Value) -> Result<(), String>;
    fn kill(&mut self, ns: &str, subs: &[Subscript]) -> Result<u64, String>;
    fn data(&self, ns: &str, subs: &[Subscript]) -> Result<u8, String>;
    fn order(
        &self,
        ns: &str,
        parent: &[Subscript],
        current: Option<&Subscript>,
        direction: i32,
    ) -> Result<Option<Subscript>, String>;
    fn transaction_start(&mut self) -> Result<(), String>;
    fn transaction_commit(&mut self) -> Result<(), String>;
    fn transaction_rollback(&mut self) -> Result<(), String>;
    fn transaction_level(&self) -> usize;

    /// Abre una transaccion SQLite para agrupar las escrituras de un turno del
    /// VM (un `run_slice`). No-op por defecto. Ver `end_slice_tx`.
    fn begin_slice_tx(&mut self) {}

    /// Cierra la transaccion del turno (COMMIT). No-op por defecto.
    fn end_slice_tx(&mut self) {}
    fn routine(&self, _name: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn read(&mut self) -> Result<String, String> {
        Ok(String::new())
    }
    fn read_would_block(&self) -> bool {
        false
    }
    /// ¿El próximo `read()` va a bloquear leyendo stdin vivo? (consola web
    /// vía pty / REPL). El VM vuelca entonces la salida pendiente para que
    /// la pregunta (p.ej. «Elige 1/2/3») se vea MIENTRAS espera respuesta.
    fn read_will_block(&self) -> bool {
        false
    }
    /// LOCK ^NS(subs).
    fn lock(&mut self, _ns: &str, _subs: &[Subscript], _timeout: Option<f64>) -> Result<bool, String> {
        Ok(true)
    }
    fn unlock(&mut self, _ns: &str, _subs: &[Subscript]) -> Result<(), String> {
        Ok(())
    }
    fn unlock_all(&mut self) -> Result<(), String> {
        Ok(())
    }

    // ── LLM Device ────────────────────────────────────────────
/// Lanza un LLM call asíncrono. Devuelve future ID inmediatamente.
    fn llm_fork(&self, provider: &str, model: &str, prompt: &str, system: &str) -> Result<u64, String> {
        Err("LLM device not implemented".to_string())
    }

    /// Poll: None = pendiente, Some = resultado.
    fn llm_poll(&self, _future_id: u64) -> Result<Option<String>, String> {
        Ok(None)
    }

    /// Cancela un future en curso.
    fn llm_cancel(&self, _future_id: u64) -> Result<bool, String> {
        Ok(false)
    }

    /// Crea un future que depende de otro.
    fn llm_chain(&self, _parent_id: u64, _provider: &str, _model: &str, _prompt: &str, _system: &str) -> Result<u64, String> {
        Err("LLM device not implemented".to_string())
    }

    /// Task 206-bis (F1): lista de modelos FREE de OpenRouter (device `llm:free`).
    fn llm_free(&self, _url: &str) -> Result<String, String> {
        Err("llm:free no soportado en este host".to_string())
    }

    /// Task 206-bis (F1): sonda de tools de un modelo (device `llm:probe`).
    /// Firma v2 (24-sep-2026): (provider, model, prompt, tools_json) — el
    /// proveedor es parametro y las herramientas llegan como JSON, para que la
    /// herramienta PROHIBIDA sea medible.
    fn llm_probe(&self, _provider: &str, _model: &str, _prompt: &str, _tools_json: &str) -> Result<String, String> {
        Err("llm:probe no soportado en este host".to_string())
    }

    /// 04-oct-2026 (DISENO-4): llamada con tools que devuelve el resultado
    /// ÍNTEGRO en JSON (para el bucle de tool-calling de %AGENTE).
    fn llm_tools(&self, _provider: &str, _model: &str, _prompt: &str, _tools_json: &str, _system: &str, _history_json: &str) -> Result<String, String> {
        Err("llm:tools no soportado en este host".to_string())
    }

    // ── User Device (pregunta al humano) ────────────────────
    // Async como LLM: la rutina M pregunta ($DEVICE("user:ask", pregunta)),
    // el host (JS/CLI) abre un modal/prompt, y la respuesta se inyecta.
    fn user_ask(&self, _prompt: &str) -> Result<u64, String> {
        Err("User device not implemented".to_string())
    }

    /// Poll: None = el humano aún no ha respondido, Some = respuesta.
    fn user_poll(&self, _future_id: u64) -> Result<Option<String>, String> {
        Ok(None)
    }

    /// Cancela una pregunta en curso.
    fn user_cancel(&self, _future_id: u64) -> Result<bool, String> {
        Ok(false)
    }

    /// Generic device call (HTTP, SQL, etc.). Sync only.
    /// For async devices (LLM), use llm_fork/llm_poll instead.
    fn device_call(&mut self, _device: &str, _action: &str, _args: &[Value]) -> Result<Value, String> {
        Err("Device not supported".to_string())
    }
    fn is_sandbox(&self) -> bool {
        false
    }
    fn entries(&self) -> Result<Vec<GlobalEntry>, String> { Ok(vec![]) }

    /// Entradas para un fiber: incluye los SET del turno aún sin COMMIT.
    /// Default = entries() para hosts sin transacción.
    fn entries_for_fiber(&self) -> Result<Vec<GlobalEntry>, String> {
        self.entries()
    }

    fn routines_list(&self) -> Result<Vec<(String, String)>, String> { Ok(vec![]) }
    fn fiber_bg_spawn(&self, source: &str, globals: &[GlobalEntry], routines: &[(String, String)], _api_keys: &HashMap<String, String>) -> Result<u64, String> {
        Err("bg fiber not supported".to_string())
    }
    fn fiber_bg_poll(&self, _id: u64) -> Result<Option<String>, String> { Ok(None) }
    fn fiber_bg_exists(&self, _id: u64) -> Result<bool, String> { Ok(false) }
    fn llm_api_keys(&self) -> Result<HashMap<String, String>, String> { Ok(HashMap::new()) }

}

/// Catálogo de devices que este build implementa, en formato `device:accion`.
///
/// Se mantiene a mano junto al dispatcher porque es la lista que las rutinas M
/// consultan para saber qué pueden hacer. Si se añade un device y no se anota
/// aquí, `$DEVICE("sys:has",…)` dirá que no existe — de ahí que el catálogo
/// viva pegado al `match` que lo implementa.
///
/// Es una lista de *capacidades compiladas*, no de permisos: los permisos son
/// otra cosa (ver `mcp_server::DEVICE_BLACKLIST`).
pub const DEVICE_CATALOG: &[&str] = &[
    // Red y protocolo
    "http:get",
    "http:head",
    "http:post",
    "http:put",
    "http:delete",
    "ddp:health",
    "ddp:pull",
    "ddp:push",
    // Descubrimiento en LAN (07-dic-2026): un nodo se anuncia por UDP broadcast
    // y escucha a los demás. Sin hub y sin lista escrita a mano.
    "lan:anunciar",
    "lan:descubrir",
    "lan:ip",
    "mcp:list",
    "mcp:ping",
    "mcp:tools",
    "mcp:call",
    // Ficheros (lo que en M clásico era OPEN/USE/READ/WRITE/CLOSE)
    "file:exists",
    "file:size",
    "file:leer",
    "file:leer_json",
    "file:escribir",
    "file:append",
    "file:borrar",
    "file:listar",
    "file:gpu_upload",
    "file:gpu_download",
    // Datos: leer un global y devolver JSON escapado por Rust (25-dic-2026).
    "pdb:json",
    "pdb:jsonv",
    "pdb:jsonarr",
    // Sistema: ejecutar un binario (p. ej. python) con ^CONFIG("shell_allow").
    "shell:exec",
    // 28-dic-2026: python CALIENTE por tarjeta (stdin/stdout, sin arranque).
    // Ver pyc.rs: el proceso se reutiliza y se apaga tras 10 min sin uso.
    "py:call",
    "py:status",
    // 28-dic-2026: librerias nativas C/C++ (allowlist en ^CONFIG("ext_allow")).
    // Ver ext.rs y docs/IDEA-EXTENSIONES-C.md.
    "ext:call",
    "ext:info",
    "ext:list",
    // LLM
    "llm:call",
    "llm:fork",
    "llm:poll",
    "llm:cancel",
    "llm:chain",
    "llm:tools",
    // Fibers — SOLO nodo. En WASM no hay hilos: `fiber_bg_spawn` devuelve Err
    // y await_* haría thread::sleep, que panica. Si se declararan aquí en el
    // navegador, `sys:has` mentiría y una rutina elegiría el camino de fibers
    // para descubrirlo con un panic opaco.
    //
    // FALTABAN por completo hasta el 23-nov-2026: el device funcionaba, pero
    // `$DEVICE("sys:has","fiber:await_all")` devolvía 0 también en el NODO.
    // Consecuencia medida: Smith creía estar en el navegador, usaba
    // llm:fork/llm:await en el nodo y acababa en stack overflow.
    #[cfg(not(target_arch = "wasm32"))]
    "fiber:bg",
    #[cfg(not(target_arch = "wasm32"))]
    "fiber:await",
    #[cfg(not(target_arch = "wasm32"))]
    "fiber:await_all",
    // Agentes / orquestación
    // `smith:*` también lanzan forks con std::thread::spawn: en el navegador
    // el dispatcher los rechaza, así que no deben anunciarse como disponibles.
    #[cfg(not(target_arch = "wasm32"))]
    "smith:orchestrate",
    #[cfg(not(target_arch = "wasm32"))]
    "smith:stream",
    #[cfg(not(target_arch = "wasm32"))]
    "smith:poll",
    #[cfg(not(target_arch = "wasm32"))]
    "smith:status",
    #[cfg(not(target_arch = "wasm32"))]
    "smith:collect",
    "agent:call",
    // Datos
    "json:get",
    "json:count",
    // 26-dic-2026: modificar un JSON (para los POST que cambian un campo)
    "json:set",
    "json:del",
    "sql:query",
    "sql:exec",
    "rag:search",
    // Catálogo de tools
    "tool:list",
    "tool:describe",
    // Texto
    "text:normalize",
    // Sistema
    "sys:top",
    "sys:stat",
    "sys:ps",
    "sys:devices",
    "sys:functions",
    // Lectura de URLs: nodo con minreq, navegador via /api/fetch del host.
    "web:fetch",
    "sys:has",
    // Hardware físico (hw.rs — lee /sys; en Windows devuelve vacío honesto)
    "hw:list",
    "hw:temp",
    "hw:battery",
    "hw:rfkill",
    "hw:net",
    // Audio / imagen / cámara (av.rs — aplay/amixer/ffmpeg/V4L2; degradación
    // honesta cuando la herramienta no está). Faltaban aquí desde que se
    // añadieron: $DEVICE("sys:has","audio:info") decía 0 aunque el device
    // funcionaba. Bug encontrado en la auditoría del 22-nov-2026.
    "audio:info",
    "audio:play",
    "audio:rec",
    "audio:say",
    "audio:vol",
    "img:info",
    "img:read",
    "img:make",
    "cam:list",
    "cam:frame",
    "cam:grab",
    "cam:stream",
    // GPU por fases (gpu.rs — feature "gpu"). Medido en este equipo con una R7
    // GCN3: 1M agentes x 20 horas en un dispatch = 55 ms. Sin la feature el
    // build no las anuncia, así que `sys:has` no miente y la rutina usa su
    // camino en M.
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    "gpu:info",
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    "gpu:upload",
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    "gpu:run",
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    "gpu:download",
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    "gpu:release",
    // Embeddings ONNX (embed.rs — feature "embed"). El RAG del motor es léxico:
    // medido 14,3% con preguntas parafraseadas a k=5. Esto aporta el vector.
    #[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
    "vec:info",
    #[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
    "vec:embed",
    #[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
    "vec:cos",
    #[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
    "vec:stats",
];


// ── MemoryHost ─────────────────────────────────────────────────────
pub struct MemoryHost {
    pub values: BTreeMap<(String, Vec<Subscript>), Value>,
    transactions: Vec<BTreeMap<(String, Vec<Subscript>), Value>>,
    pub routines: HashMap<String, String>,
    pub input: Vec<String>,
    /// READ vivo (14-sep-2026): en el REPL interactivo, `R/READ` bloquea y lee
    /// la siguiente línea real de stdin cuando la cola de input está vacía
    /// (la consola web vía pty puede así responder a la máquina).
    pub live_stdin: bool,
    locks: HashMap<(String, Vec<Subscript>), u64>,
    pub llm_api_keys: HashMap<String, String>,
    /// Modo sandbox: deshabilita TODOS los devices (HTTP, LLM, DDP).
    /// Para endpoints públicos que ejecutan M arbitrario (/vm/verify).
    pub sandbox: bool,
    /// Conexión SQLite opcional. Cuando está presente, get/set/kill/data/order    /// operan contra SQLite directamente en vez del BTreeMap en memoria.
    /// (feature "sqlite" — no disponible en builds WASM)
    #[cfg(feature = "sqlite")]
    sqlite_db: Option<Arc<Mutex<rusqlite::Connection>>>,
    /// ¿Hay una transaccion SQLite abierta para el slice actual?
    slice_tx_open: bool,
    /// Backend LMDB (feature "lmdb") — modo DIRECTO (mmap, sin precarga a RAM).
    #[cfg(feature = "lmdb")]
    lmdb: Option<crate::lmdb_store::LmdbStore>,
    /// Registry global de sesiones Smith streaming
    pub smith_registry: Arc<crate::smith::SmithRegistry>,
    /// Caché acotada de namespaces montados como referencia DDP (F2c).
    /// NO se persiste en SQLite: memoria pura, evictable (FIFO por chunks).
    remote_cache: std::sync::Mutex<RemoteCache>,
    /// Estado RESIDENTE del device `gpu:*` (feature "gpu"). Uno por HOST, o sea
    /// por simulación: el `wgpu::Device` es caro y del proceso (`gpu::CORE`),
    /// pero el buffer es barato y es de quien ejecuta — la misma regla que
    /// `values` y el pool LLM. Antes era un `static` y dos hosts se pisaban.
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    pub gpu: crate::gpu::GpuSlot,
}

impl Default for MemoryHost {
    fn default() -> Self {
        Self {
            values: BTreeMap::new(),
            transactions: Vec::new(),
            routines: HashMap::new(),
            input: Vec::new(),
            live_stdin: false,
            locks: HashMap::new(),
            llm_api_keys: HashMap::new(),
            sandbox: false,
            #[cfg(feature = "sqlite")]
            sqlite_db: None,
            slice_tx_open: false,
            #[cfg(feature = "lmdb")]
            lmdb: None,
            smith_registry: Arc::new(global_smith_registry().clone()),
            remote_cache: std::sync::Mutex::new(RemoteCache::default()),
            #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
            gpu: crate::gpu::GpuSlot::default(),
        }
    }
}

impl MemoryHost {
    /// 28-dic-2026: host GEMELO para una peticion HTTP concurrente.
    ///
    /// LMDB no deja abrir el mismo entorno dos veces en el mismo proceso
    /// (`mdb_env_open` -> "environment already open in this program"), asi que
    /// un host por peticion no puede llamar a from_lmdb otra vez. Pero
    /// `LmdbStore` es `Clone` (comparte el Env y re-abre el handle de la DB:
    /// barato, no toca ficheros) — el MISMO patron que ya usa el job/fibra
    /// (`run_m_code`: `MemoryHost::from_store(store.clone())`, task_237).
    /// El gemelo tiene `values` VACIO (su ^HTTP propio, que vive solo en RAM)
    /// y copia routines/keys. Asi dos peticiones a la vez no comparten ni el
    /// ^HTTP ni el mutex del host principal.
    ///
    /// Devuelve `None` si este host no es LMDB (SQLite: una sola conexion, no
    /// se puede gemelar).
    pub fn gemelo(&self) -> Option<Self> {
        #[cfg(feature = "lmdb")]
        if let Some(store) = self.lmdb_store() {
            let mut h = Self::from_store(store.clone());
            h.routines = self.routines.clone();
            h.llm_api_keys = self.llm_api_keys.clone();
            h.sandbox = self.sandbox;
            return Some(h);
        }
        None
    }

    pub fn from_entries(entries: Vec<GlobalEntry>) -> Self {
        let mut host = Self::default();
        for entry in entries {
            host.values.insert((entry.ns, entry.subs), entry.value);
        }
        host
    }

    /// Registra una rutina M en caliente (nombre → source).
    ///
    /// Lo usa `m_execute_routines` en WASM: sin esto el navegador no puede
    /// ejecutar `D ETIQUETA^RUTINA` porque `from_entries()` solo carga globals.
    pub fn set_routine(&mut self, nombre: &str, source: &str) {
        self.routines.insert(nombre.to_uppercase(), source.to_string());
    }

    /// Crea un MemoryHost con backend SQLite directo.
    /// get/set/kill/data/order operan contra SQLite en vez de BTreeMap.
    #[cfg(feature = "sqlite")]
    pub fn from_sqlite(db_path: &str) -> Result<Self, String> {
        let conn = rusqlite::Connection::open(db_path)
            .map_err(|e| format!("SQLite open({db_path}): {e}"))?;
        conn.execute_batch(
            // Fix 2026-11-05 (rendimiento SET): con journal_mode=WAL pero
            // synchronous=FULL (por defecto), CADA INSERT hace un fsync. Medido:
            // 100k SET de global = 318s (314 ops/s), frente a 141k ops/s en GET.
            // synchronous=NORMAL en WAL es seguro ante caida del PROCESO (solo
            // se pierden las ultimas transacciones si se cae el SISTEMA, que es
            // el compromiso estandar de WAL) y quita el fsync por escritura.
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA busy_timeout=5000;
             PRAGMA cache_size=-32000;
             CREATE TABLE IF NOT EXISTS _globals (
                 ns TEXT,
                 subkey TEXT,
                 value TEXT,
                 PRIMARY KEY (ns, subkey)
             )"
        )
            .map_err(|e| format!("SQLite pragma/schema: {e}"))?;

        // Load existing data from SQLite into in-memory BTreeMap
        let mut values: BTreeMap<(String, Vec<Subscript>), Value> = BTreeMap::new();
        if let Ok(mut stmt) = conn.prepare("SELECT ns, subkey, value FROM _globals") {
            if let Ok(rows) = stmt.query_map([], |row| {
                let ns: String = row.get(0)?;
                let subkey: Vec<u8> = row.get(1)?;
                let value: String = row.get(2)?;
                Ok((ns, subkey, value))
            }) {
                for row in rows {
                    if let Ok((ns, subkey_bytes, value_str)) = row {
                        let subs = decode_subkey(&subkey_bytes);
                        values.insert((ns, subs), Value::cadena(value_str));
                    }
                }
            }
        }

        Ok(Self {
            values,
            transactions: Vec::new(),
            routines: HashMap::new(),
            input: Vec::new(),
            live_stdin: false,
            locks: HashMap::new(),
            llm_api_keys: HashMap::new(),
            sandbox: false,
            sqlite_db: Some(Arc::new(Mutex::new(conn))),
            slice_tx_open: false,
            #[cfg(feature = "lmdb")]
            lmdb: None,
            smith_registry: Arc::new(global_smith_registry().clone()),
            remote_cache: std::sync::Mutex::new(RemoteCache::default()),
            #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
            gpu: crate::gpu::GpuSlot::default(),
        })
    }

    pub fn is_sqlite(&self) -> bool {
        #[cfg(feature = "sqlite")]
        { self.sqlite_db.is_some() }
        #[cfg(not(feature = "sqlite"))]
        { false }
    }

    /// Crea un MemoryHost con backend LMDB DIRECTO (mmap, sin precarga a RAM).
    /// get/set/kill/data/order y transacciones operan contra LMDB — «solo el
    /// puntero en RAM». mapsize: LUMEN_LMDB_MAPSIZE_MB (default 1024; ≤1400 en 32-bit).
    /// Crea un host LMDB declarando la durabilidad (ver `Durabilidad`).
    ///
    /// Es el camino recomendado para codigo nuevo: el perfil de replicacion
    /// decide, no el entorno. Si el perfil dice `nosync`, aqui se pasa `true`.
    #[cfg(feature = "lmdb")]
    pub fn from_lmdb_con_durabilidad(
        dir: &str,
        nosync: bool,
    ) -> Result<Self, String> {
        let store = crate::lmdb_store::LmdbStore::open_con_durabilidad(dir, nosync)?;
        Ok(Self::from_store_generico(store))
    }

    /// Abre un host LMDB con la durabilidad por defecto (la del entorno).
    #[cfg(feature = "lmdb")]
    pub fn from_lmdb(dir: &str) -> Result<Self, String> {
        let store = crate::lmdb_store::LmdbStore::open(dir)?;
        Ok(Self::from_store_generico(store))
    }

    #[cfg(feature = "lmdb")]
    fn from_store_generico(store: crate::lmdb_store::LmdbStore) -> Self {
        Self {
            values: BTreeMap::new(),
            transactions: Vec::new(),
            routines: HashMap::new(),
            input: Vec::new(),
            live_stdin: false,
            locks: HashMap::new(),
            llm_api_keys: HashMap::new(),
            sandbox: false,
            #[cfg(feature = "sqlite")]
            sqlite_db: None,
            slice_tx_open: false,
            lmdb: Some(store),
            smith_registry: Arc::new(global_smith_registry().clone()),
            remote_cache: std::sync::Mutex::new(RemoteCache::default()),
            #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
            gpu: crate::gpu::GpuSlot::default(),
        }
    }

    /// 07-oct-2026 (task_237): host para un JOB del pool que comparte el store
    /// LMDB del nodo (clonado: mismo env, handle re-abierto). Permite que
    /// `$FIBER("bg",...)` ESCRIBA en el PDB compartido, no en una copia.
    /// LMDB prohíbe abrir el mismo env dos veces en un proceso → hay que pasar
    /// el store ya abierto, no el path.
    #[cfg(feature = "lmdb")]
    pub fn from_store(store: crate::lmdb_store::LmdbStore) -> Self {
        Self {
            values: BTreeMap::new(),
            transactions: Vec::new(),
            routines: HashMap::new(),
            input: Vec::new(),
            live_stdin: false,
            locks: HashMap::new(),
            llm_api_keys: HashMap::new(),
            sandbox: false,
            #[cfg(feature = "sqlite")]
            sqlite_db: None,
            slice_tx_open: false,
            lmdb: Some(store),
            smith_registry: Arc::new(global_smith_registry().clone()),
            remote_cache: std::sync::Mutex::new(RemoteCache::default()),
            #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
            gpu: crate::gpu::GpuSlot::default(),
        }
    }

    pub fn is_lmdb(&self) -> bool {
        #[cfg(feature = "lmdb")]
        { self.lmdb.is_some() }
        #[cfg(not(feature = "lmdb"))]
        { false }
    }

    /// Acceso al store LMDB (None si la feature está off o no está activo).
    #[cfg(feature = "lmdb")]
    pub(crate) fn lmdb_store(&self) -> Option<&crate::lmdb_store::LmdbStore> {
        self.lmdb.as_ref()
    }

    /// Store mutable — necesario para construir el índice invertido (escrituras
    /// en lote por `put_many`, que no amplía el mapa).
    #[cfg(feature = "lmdb")]
    pub(crate) fn lmdb_store_mut(&mut self) -> Option<&mut crate::lmdb_store::LmdbStore> {
        self.lmdb.as_mut()
    }

    /// Lo persistido: SQLite si existe, si no memoria.
    fn entries_reales(&self) -> Result<Vec<GlobalEntry>, String> {
        #[cfg(feature = "sqlite")]
        if let Some(ref db) = self.sqlite_db {
            let conn = db.lock().map_err(|e| format!("entries lock: {e}"))?;
            let mut stmt = conn
                .prepare("SELECT ns, subkey, value FROM _globals ORDER BY ns, subkey")
                .map_err(|e| format!("entries prepare: {e}"))?;
            let rows = stmt
                .query_map([], |row| {
                    let ns: String = row.get(0)?;
                    let subkey: Vec<u8> = row.get(1)?;
                    let value: String = row.get(2)?;
                    Ok((ns, subkey, value))
                })
                .map_err(|e| format!("entries query: {e}"))?;
            let mut entries = Vec::new();
            for row in rows {
                let (ns, subkey, value) = row.map_err(|e| format!("entries row: {e}"))?;
                let subs = decode_subkey(&subkey);
                let val = if let Ok(n) = value.trim().parse::<f64>() {
                    Value::Number(n)
                } else {
                    Value::cadena(value)
                };
                entries.push(GlobalEntry { ns, subs, value: val });
            }
            return Ok(entries);
        }
        Ok(self.entries())
    }

    /// Entradas para el FIBER: memoria del turno + persistido.
    ///
    /// BUG 22-nov-2026: `entries()` con SQLite leía SOLO `_globals`. Con la
    /// transacción por slice (perf x184) los SET del turno aún no están
    /// confirmados → el fiber nacía con la PDB vacía: `W ^GX` = "" y Smith
    /// mandaba modelo/provider vacíos (LLM_ERROR / unknown provider).
    /// La memoria manda: es lo más reciente.
    pub fn entries_for_fiber(&self) -> Result<Vec<GlobalEntry>, String> {
        let mut mapa: std::collections::BTreeMap<(String, Vec<Subscript>), Value> =
            std::collections::BTreeMap::new();
        for e in self.entries_reales()? {
            mapa.insert((e.ns, e.subs), e.value);
        }
        for ((ns, subs), value) in &self.values {
            mapa.insert((ns.clone(), subs.clone()), value.clone());
        }
        let mut entries: Vec<_> = mapa
            .into_iter()
            .map(|((ns, subs), value)| GlobalEntry { ns, subs, value })
            .collect();
        entries.sort_by(|a, b| {
            a.ns.cmp(&b.ns)
                .then_with(|| compare_subscripts(&a.subs, &b.subs))
        });
        Ok(entries)
    }

    pub fn entries(&self) -> Vec<GlobalEntry> {
        #[cfg(feature = "lmdb")]
        if let Some(store) = &self.lmdb {
            return store.entries_raw().unwrap_or_default();
        }
        let mut entries: Vec<_> = self
            .values
            .iter()
            .map(|((ns, subs), value)| GlobalEntry {
                ns: ns.clone(),
                subs: subs.clone(),
                value: value.clone(),
            })
            .collect();
        entries.sort_by(|a, b| {
            a.ns.cmp(&b.ns)
                .then_with(|| compare_subscripts(&a.subs, &b.subs))
        });
        entries
    }

    pub fn add_routine(&mut self, name: impl Into<String>, source: impl Into<String>) {
        self.routines
            .insert(name.into().to_uppercase(), source.into());
    }

    pub fn push_input(&mut self, value: impl Into<String>) {
        self.input.push(value.into());
    }

    pub fn held_locks(&self) -> usize {
        self.locks.len()
    }

    /// Chunk remoto (F2c): caché o fetch bajo demanda. `parent` = subíndices
    /// del padre; devuelve sus hijos como [(subs, valor, has_children)].
    fn remote_chunk(
        &self,
        rns: &str,
        parent: &[Subscript],
    ) -> Result<Vec<(Vec<String>, String, bool, bool)>, String> {
        let parent_texts: Vec<String> = parent.iter().map(sub_text).collect();
        if let Ok(mut c) = self.remote_cache.lock() {
            let hit = c.chunks.get(&(rns.to_string(), parent_texts.clone())).cloned();
            match hit {
                Some(h) => {
                    c.hits += 1;
                    return Ok(h);
                }
                None => {
                    c.misses += 1;
                    c.fetches += 1;
                }
            }
        }
        remote_fetch_chunk(self, rns, parent)
    }

    fn pool(&self) -> &'static LlmThreadPool {
        global_llm_pool()
    }
}

fn is_prefix(prefix: &[Subscript], value: &[Subscript]) -> bool {
    value.len() >= prefix.len() && prefix.iter().zip(value).all(|(a, b)| a == b)
}

fn compare_subscripts(a: &[Subscript], b: &[Subscript]) -> std::cmp::Ordering {
    for (left, right) in a.iter().zip(b) {
        let cmp = left.canonical_cmp(right);
        if cmp != std::cmp::Ordering::Equal {
            return cmp;
        }
    }
    a.len().cmp(&b.len())
}

// ── RAG (F7, 14-sep-2026): recuperación TF-IDF local sobre ^RAG ──────

fn rag_sub_text(s: &Subscript) -> String {
    match s {
        Subscript::String(x) => x.clone(),
        Subscript::Number(n) => format!("{n}"),
    }
}

fn rag_tokens(s: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "de","la","el","los","las","del","al","un","una","unos","unas","que","qué","y","o","en",
        "es","por","con","para","se","su","sus","lo","como","cómo","mas","más","pero","le","ya",
        "este","esta","esto","si","sí","porque","entre","cuando","cuándo","muy","sin","sobre",
        "también","tambien","me","hasta","hay","donde","dónde","quien","quién","desde","todo",
        "nos","durante","todos","les","ni","contra","otros","otra","otro","otras","ese","esa",
        "eso","ante","ellos","ella","mi","antes","algunos","yo","tanto","estos","estas","mucho",
        "quienes","nada","muchos","cual","poco","estar","algo","solo","sólo","ser","fue","son",
        "han","pues","así","aqui","aquí","alli","allí",
    ];
    // ── IDENTIFICADORES, EN ADITIVO ──────────────────────────────────────
    // `$O`, `$D`, `%E`, `^X` no son palabras y el filtro de longitud los tira
    // antes de llegar al índice: preguntar «¿qué hace $O?» no podía encontrar
    // el manual que habla de $O. Se AÑADEN como token propio con prefijo '~'
    // y se DEJA el texto intacto para las palabras normales.
    //
    // Quitar el texto fue el error del intento anterior: al convertir «%ARB»
    // en «~%arb» y borrar «arb», se perdía el vínculo con «árbol» y el banco
    // cayó de 28/30 a 22/30 (@4). En aditivo se conservan las dos señales.
    let chars: Vec<char> = s.chars().collect();
    let mut ids: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '%' || c == '^' || c == '$' {
            let mut j = i + 1;
            while j < chars.len()
                && (chars[j].is_alphanumeric() || chars[j] == ':' || chars[j] == '_')
            {
                j += 1;
            }
            if j > i + 1 {
                let id: String = chars[i..j].iter().collect::<String>().to_lowercase();
                if !ids.contains(&id) {
                    ids.push(format!("~{}", id));
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }

    // Normalización de acentos: en español «intrínseca» y «intrinseca» son la
    // misma palabra, pero sin plegar los acentos no casan. Medido 9-dic-2026:
    // la consulta «que hace la intrinseca $O» no encontraba el manual que
    // empieza por «$O — intrínseca del M-Light», y el fallo parecía del RAG.
    let low: String = s
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            otro => otro,
        })
        .collect();
    let mut t = String::with_capacity(low.len());
    for c in low.chars() {
        if c.is_alphanumeric() {
            t.push(c);
        } else {
            t.push(' ');
        }
    }
    let prosa: Vec<String> = t.split_whitespace()
        // Los identificadores cortos son legítimos: F4, v2, q1, 3d. Antes se
        // descartaba TODO lo de <3 caracteres, así que en un nodo cuyas rutinas
        // se llaman %F4, %E, %G, %Z la pregunta «¿qué hace F4?» era
        // inencontrable por construcción (medido 9-dic-2026 con el banco de 45:
        // devolvía vacío teniendo %F4.m en el corpus).
        // Regla: >=3 caracteres, o exactamente 2 CON algún dígito (identificador),
        // y nunca una palabra vacía.
        .filter(|w| {
            let n = w.chars().count();
            let ident = n == 2 && w.chars().any(|c| c.is_ascii_digit());
            (n >= 3 || ident) && !STOP.contains(w)
        })
        .map(|w| w.to_string())
        .collect();
    let mut out = ids;
    out.extend(prosa);
    out
}

/// Tests del diagnóstico del RAG (7º argumento = "1").
///
/// Sin este canal, el consumidor no puede distinguir «el corpus no tiene el
/// dato» de «lo tiene y el umbral lo tira»: el nodo decía «sin coincidencias»
/// con la respuesta correcta en el puesto 1 (0,57 frente a umbral 0,70).
#[cfg(test)]
mod tests_rag_diag {
    use super::*;

    fn host_con(docs: &[(&str, &str)]) -> MemoryHost {
        let entries = docs
            .iter()
            .map(|(id, txt)| GlobalEntry {
                ns: "RAG".to_string(),
                subs: vec![
                    Subscript::String("doc".to_string()),
                    Subscript::String(id.to_string()),
                    Subscript::String("texto".to_string()),
                ],
                value: Value::cadena(txt.to_string()),
            })
            .collect();
        MemoryHost::from_entries(entries)
    }

    #[test]
    fn diag_informa_de_los_descartados_por_umbral() {
        // Dos documentos: cada termino de la consulta existe en el corpus pero en
        // uno distinto, asi que ninguno cubre toda la masa IDF y ambos quedan
        // por debajo del umbral (un termino ausente del corpus no cuenta en la
        // masa y normalizaria a 1,0 — por eso hacen falta los dos).
        let h = host_con(&[
            ("d1", "el protocolo usa vectores"),
            ("d2", "la memoria es compartida"),
        ]);
        let args = vec![
            Value::cadena("protocolo memoria"),
            Value::cadena("RAG"),
            Value::Number(2.0),
            Value::cadena(""),
            Value::Number(0.99),
            Value::cadena("1"),
        ];
        let out = rag_query(&h, &args);
        assert!(out.starts_with("n=0;bajo_umbral=2;"), "salida: {out}");
        assert!(out.contains("umbral=0.99"), "salida: {out}");
        assert!(out.contains("docs=2"), "salida: {out}");
        assert!(!out.contains("max_bajo=0.00"), "max_bajo deberia ser >0: {out}");
    }

    #[test]
    fn el_volcado_incluye_los_descartados_por_umbral() {
        // El volcado ("2") existe para ver lo que el umbral tira. Si solo
        // listara los que pasan, no serviría: con umbral 0.99 no devuelve nada
        // y el volcado debe seguir enseñando los dos documentos con su score.
        let h = host_con(&[
            ("d1", "el protocolo usa vectores"),
            ("d2", "la memoria es compartida"),
        ]);
        let args = |modo: &str| {
            vec![
                Value::cadena("protocolo memoria"),
                Value::cadena("RAG"),
                Value::Number(4.0),
                Value::cadena(""),
                Value::Number(0.99),
                Value::cadena(modo),
            ]
        };
        let normal = rag_query(&h, &args(""));
        assert!(normal.is_empty(), "con umbral 0.99 no devuelve nada: {normal}");
        let volcado = rag_query(&h, &args("2"));
        assert_eq!(volcado.lines().count(), 2, "deberia listar los 2: {volcado}");
        assert!(volcado.contains("d1") && volcado.contains("d2"), "{volcado}");
    }

    #[test]
    fn sin_diag_la_salida_no_cambia() {
        let h = host_con(&[("d1", "el protocolo usa vectores y memoria compartida")]);
        let args = vec![
            Value::cadena("protocolo"),
            Value::cadena("RAG"),
            Value::Number(2.0),
            Value::cadena(""),
            Value::Number(0.0),
        ];
        let out = rag_query(&h, &args);
        assert!(out.contains("[d1]"), "salida: {out}");
        assert!(!out.contains("bajo_umbral"), "salida: {out}");
    }
}

/// Tests del tokenizador del RAG.
///
/// El caso que motivó el cambio (9-dic-2026): con el filtro `>=3 caracteres`,
/// preguntar por `F4` devolvía vacío aunque `%F4.m` estuviera en el corpus. Un
/// nodo cuyas rutinas se llaman %F4, %E, %G, %Z no podía responder preguntas
/// sobre ellas — y en silencio.
#[cfg(test)]
mod tests_rag_tokens {
    use super::rag_tokens;

    #[test]
    fn conserva_identificadores_de_dos_caracteres() {
        for caso in ["F4", "v2", "q1", "3d"] {
            assert!(
                rag_tokens(caso).contains(&caso.to_lowercase()),
                "{caso} deberia conservarse"
            );
        }
    }

    #[test]
    fn descarta_dos_letras_sin_digito() {
        assert!(rag_tokens("ab cd ef").is_empty());
    }

    #[test]
    fn descarta_palabras_vacias() {
        for w in ["de", "la", "el", "los", "para", "que"] {
            assert!(
                !rag_tokens(w).iter().any(|t| t == w),
                "{w} es palabra vacia y no deberia pasar"
            );
        }
    }

    #[test]
    fn conserva_palabras_normales_y_limpia_signos() {
        let t = rag_tokens("¿Qué hace la rutina %ARB?");
        assert!(t.contains(&"rutina".to_string()));
        assert!(t.contains(&"arb".to_string()));
    }
}

/// Documentos de ^NS("doc",id,"texto") → [(id, texto)]
fn rag_docs(host: &MemoryHost, ns: &str) -> Vec<(String, String)> {
    #[cfg(feature = "lmdb")]
    if let Some(store) = host.lmdb_store() {
        return store.rag_docs(ns).unwrap_or_default();
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for ((n, subs), v) in host.values.iter() {
        if n.as_str() != ns || subs.len() != 3 {
            continue;
        }
        let es_doc = matches!(&subs[0], Subscript::String(x) if x.as_str() == "doc");
        let es_texto = matches!(&subs[2], Subscript::String(x) if x.as_str() == "texto");
        if es_doc && es_texto {
            let txt = v.as_string();
            if !txt.trim().is_empty() {
                out.push((rag_sub_text(&subs[1]), txt));
            }
        }
    }
    out
}

/// Tag de cita inline de un doc: `— Campo [LOS-QUE-HABLAN-POR-LUMEN:c11]`.
/// Devuelve (tag, índice de char justo DESPUÉS del cierre) si aparece dentro de
/// los primeros `lim` chars. Se busca a mano en vez de con regex: el motor
/// corre en WASM y en nodos de 32 bits y no queremos meter una crate por esto.
fn rag_tag(txt: &str, lim: usize) -> Option<(String, usize)> {
    let chars: Vec<char> = txt.chars().take(lim + 96).collect();
    let lim = lim.min(chars.len());
    for ini in 0..lim {
        if chars[ini] != '[' {
            continue;
        }
        let tope = (ini + 90).min(chars.len());
        for fin in (ini + 1)..tope {
            if chars[fin] != ']' {
                continue;
            }
            let dentro: String = chars[ini + 1..fin].iter().collect();
            let Some((izq, der)) = dentro.split_once(':') else {
                break;
            };
            // `14-sep-2026`: el lado izquierdo puede llevar guiones (V15-PTAH-NEFERU)
            let ok_izq = !izq.is_empty()
                && izq.chars().count() <= 61
                && izq
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_' || c == '-' || c == '.')
                && izq
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                    .unwrap_or(false);
            let ok_der = !der.is_empty() && der.chars().count() <= 24;
            if ok_izq && ok_der {
                return Some((chars[ini..=fin].iter().collect(), fin + 1));
            }
            break;
        }
    }
    None
}

/// Elige la ventana de ~`n` chars que concentra más masa idf de la consulta.
///
/// Por qué no «los primeros n chars»: los docs del corpus son heterogéneos —
/// crónicas con timestamps y logs al principio, capítulos con preámbulo — y la
/// respuesta muchas veces NO está en el arranque. Ventanear por densidad pone
/// delante lo que la consulta busca.
///
/// La extensión al final de palabra está acotada a 24 chars: hay docs con
/// rachas largas sin espacios (timestamps, hashes) y sin tope la extensión se
/// comía el documento entero (peor caso medido: 583 chars para una ventana de
/// 280).
fn rag_ventana(
    txt: &str,
    n: usize,
    q_set: &[String],
    df: &HashMap<String, u32>,
    total: f64,
    ini_min: usize,
) -> String {
    let chars: Vec<char> = txt.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    let n = n.max(40);
    let ini_min = ini_min.min(chars.len());
    // inicios de palabra dentro del texto (desde ini_min)
    let mut inicios: Vec<usize> = Vec::new();
    for i in ini_min..chars.len() {
        if !chars[i].is_whitespace() && (i == ini_min || chars[i - 1].is_whitespace()) {
            inicios.push(i);
        }
    }
    if inicios.is_empty() {
        let fin = chars.len().min(ini_min + n);
        return chars[ini_min..fin].iter().collect();
    }
    let idf_de = |w: &str| -> f64 {
        match df.get(w) {
            Some(&d) if d > 0 => {
                let d = d as f64;
                (1.0 + (total - d + 0.5) / (d + 0.5)).ln()
            }
            _ => 0.0,
        }
    };
    let mut mejor_ini = inicios[0];
    let mut mejor_s = -1.0f64;
    for &ini in inicios.iter() {
        // si la ventana se sale del final, se pega al final del texto
        let base = if ini + n > chars.len() {
            chars.len().saturating_sub(n).max(ini_min)
        } else {
            ini
        };
        let mut s = 0.0f64;
        for &w_ini in inicios.iter() {
            if w_ini < base {
                continue;
            }
            if w_ini >= base + n {
                break;
            }
            let mut w_fin = w_ini;
            while w_fin < chars.len() && !chars[w_fin].is_whitespace() {
                w_fin += 1;
            }
            let raw: String = chars[w_ini..w_fin].iter().collect::<String>().to_lowercase();
            let norm: String = raw
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { ' ' })
                .collect();
            for t in norm.split_whitespace() {
                if t.chars().count() >= 3 && q_set.iter().any(|x| x == t) {
                    s += idf_de(t);
                }
            }
        }
        if s > mejor_s {
            mejor_s = s;
            mejor_ini = base;
        }
    }
    let ini = mejor_ini;
    let mut fin = (ini + n).min(chars.len());
    let tope = (fin + 24).min(chars.len());
    while fin < tope && fin < chars.len() && !chars[fin].is_whitespace() {
        fin += 1;
    }
    let trozo: String = chars[ini..fin].iter().collect();
    trozo.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Trozo que se inyecta por documento. Si el doc lleva tag de cita `[ID:cap]`
/// al principio se ANTEPONE y la ventana se busca en el cuerpo: así no se
/// pierde la fuente que el LLM usa para citar (sin el tag no puede decir de
/// dónde sale el dato).
///
/// Tamaño medido contra el banco de 45 (k=2, umbral 0.70), referencia
/// «primeros 280 chars»:
///   220 + tag → −19 % tokens estimados, +1 consulta acertada, 0 citas perdidas
///   200 + tag → −26 % tokens pero pierde 2 citas
///   240 + tag → −13 %, misma calidad (peor que 220)
/// 220 es el punto que no cede nada por ningún lado.
// 13-dic-2026: 220 dejaba fuera los datos (una cifra al final del trozo no llegaba al
// modelo y contestaba que no lo sabia). 600 da contexto suficiente sin inundar: con
// k=4 son ~2.400 chars de trozos. Medido con el banco de contenido del voicebot.
const RAG_TROZO: usize = 600;

fn rag_trozo(txt: &str, q_set: &[String], df: &HashMap<String, u32>, total: f64) -> String {
    match rag_tag(txt, 160) {
        Some((tag, fin_tag)) => {
            let n = RAG_TROZO.saturating_sub(tag.chars().count() + 2).max(40);
            format!("{} {}", tag, rag_ventana(txt, n, q_set, df, total, fin_tag))
        }
        None => rag_ventana(txt, RAG_TROZO, q_set, df, total, 0),
    }
}

/// Punto de entrada del RAG: usa el índice si está publicado y, si no, el scan.
///
/// `LUMEN_RAG_INDEX=off` (o `0`) fuerza el scan — sirve para el A/B de paridad.
fn rag_query(host: &MemoryHost, args: &[Value]) -> String {
    let apagado = std::env::var("LUMEN_RAG_INDEX")
        .map(|v| v.eq_ignore_ascii_case("off") || v == "0")
        .unwrap_or(false);
    if !apagado {
        if let Some(r) = rag_query_idx(host, args) {
            return r;
        }
    }
    rag_query_scan(host, args)
}

/// Variante estricta: NUNCA cae al scan (para medir el índice de verdad).

/// Filtro de alcance del RAG: prefijos de id separados por `|`.
///   "codigo/"           -> solo lo que empieza por `codigo/`
///   "*,-codigo/"        -> todo MENOS lo que empieza por `codigo/`
///   "docs/|!pruebas/"   -> docs/ salvo lo que empiece por `pruebas/`
/// `*` = todo; un prefijo con `-` o `!` delante EXCLUYE. Vacio = sin filtro.
/// Los separadores valen `|`, `,` o `;` (mismo criterio que rag_scope).
#[derive(Default)]
struct FiltroRag {
    todo: bool,
    si: Vec<String>,
    no: Vec<String>,
}

impl FiltroRag {
    fn parse(s: &str) -> Self {
        let mut f = FiltroRag::default();
        for t in s.split(['|', ',', ';']) {
            let t = t.trim();
            if t.is_empty() {
                continue;
            }
            if let Some(r) = t.strip_prefix('-').or_else(|| t.strip_prefix('!')) {
                let r = r.trim();
                if !r.is_empty() {
                    f.no.push(r.to_string());
                }
            } else if t == "*" {
                f.todo = true;
            } else {
                f.si.push(t.to_string());
            }
        }
        f
    }

    fn vacio(&self) -> bool {
        !self.todo && self.si.is_empty() && self.no.is_empty()
    }

    fn permite(&self, id: &str) -> bool {
        let dentro = self.todo
            || self.si.is_empty()
            || self.si.iter().any(|p| id.starts_with(p.as_str()));
        dentro && !self.no.iter().any(|p| id.starts_with(p.as_str()))
    }
}

fn rag_query_idx_solo(host: &MemoryHost, args: &[Value]) -> String {
    match rag_query_idx(host, args) {
        Some(r) => r,
        None => "SIN_INDICE (no publicado o namespace distinto)".to_string(),
    }
}

fn rag_query_scan(host: &MemoryHost, args: &[Value]) -> String {
    let q = args.first().map(|v| v.as_string()).unwrap_or_default();
    let ns = args
        .get(1)
        .map(|v| v.as_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "RAG".to_string());
    let k = args
        .get(2)
        .map(|v| v.as_number() as usize)
        .unwrap_or(4)
        .clamp(1, 100);
    let filtro = args
        .get(3)
        .map(|v| v.as_string())
        .unwrap_or_default();
    if q.trim().is_empty() {
        return "uso: $DEVICE(\"rag:query\",\"pregunta\",[ns],[k],[filtro],[min_score])".to_string();
    }
    let mut docs = rag_docs(host, &ns);
    // ── F8 (14-sep-2026): alcance por prefijo del id; 14-dic-2026: `-`/`!` excluye ──
    let filtro_rag = FiltroRag::parse(&filtro);
    if !filtro_rag.vacio() {
        docs.retain(|(id, _)| filtro_rag.permite(id));
    }
    if docs.is_empty() {
        return String::new();
    }
    let mut df: HashMap<String, u32> = HashMap::new();
    let mut tfs: Vec<HashMap<String, u32>> = Vec::with_capacity(docs.len());
    for (_, txt) in docs.iter() {
        let mut tf: HashMap<String, u32> = HashMap::new();
        for t in rag_tokens(txt) {
            *tf.entry(t).or_insert(0) += 1;
        }
        for t in tf.keys() {
            *df.entry(t.clone()).or_insert(0) += 1;
        }
        tfs.push(tf);
    }
    let n = docs.len() as f64;
    let mut q_set: Vec<String> = Vec::new();
    for t in rag_tokens(&q) {
        if !q_set.contains(&t) {
            q_set.push(t);
        }
    }
    // ── 4-dic-2026: BM25 + normalización por consulta ────────────────────
    //
    // El scorer anterior era (f/len)·idf². Medido sobre el corpus real de
    // Neferu (2318 docs, banco de 45 preguntas) tenía dos defectos:
    //   · divide por la longitud del documento, así que un trozo de 98 chars
    //     (las VOCES son el 55 % del corpus, media 98 chars) gana ~28x a un
    //     capítulo de 2800 por la misma palabra;
    //   · idf² amplifica sin saturación.
    // BM25 (k1=1.2, b=0.75) con idf de Robertson/Sparck-Jones arregla ambos:
    // satura la frecuencia y normaliza por |d|/avgdl. Además se divide por la
    // masa idf de la consulta, de modo que el score queda en ~0..2 y un umbral
    // significa lo mismo para consultas de distinta longitud.
    // Medido: acierto@1 77 % → 87 %, separación dentro/fuera 1.75x → 1.99x.
    const K1: f64 = 1.2;
    const B: f64 = 0.75;
    // 0.70 medido contra el banco de 45: mismas ajenas coladas que 0.85 (5/15),
    // una legítima y un acierto MÁS, por solo +31 chars de coste medio. 0.85 se
    // abstiene en consultas legítimas de varias palabras (cada doc cubre solo
    // una parte de la consulta). Por encima de 0.90 empeora el acierto sin ganar
    // abstención. El techo de abstención lo pone el corpus, no el umbral.
    const MIN_SCORE_DEF: f64 = 0.70;
    let avgdl = {
        let total: f64 = tfs
            .iter()
            .map(|tf| tf.values().map(|v| *v as f64).sum::<f64>())
            .sum();
        (total / n).max(1.0)
    };
    let mut masa_q = 0.0f64;
    for t in q_set.iter() {
        if let Some(&d) = df.get(t) {
            let d = d as f64;
            masa_q += (1.0 + (n - d + 0.5) / (d + 0.5)).ln();
        }
    }
    let masa_q = if masa_q > 0.0 { masa_q } else { 1.0 };
    // Umbral de relevancia (5º argumento, opcional). 0.70 = el documento cubre
    // ~70 % de la masa idf de la consulta. Con 0 se recupera el comportamiento
    // antiguo (todo lo que case algo, sin abstención).
    let min_score = args.get(4).map(|v| v.as_number()).unwrap_or(MIN_SCORE_DEF);
    // Diagnóstico opcional (7º argumento = "1"): en vez de resultados, devuelve
    // cuántos se descartaron por el umbral. Sin esto el consumidor no puede
    // distinguir «el corpus no tiene el dato» de «lo tiene pero por debajo del
    // corte» — que es justo el fallo que dejó a un nodo diciendo «sin
    // coincidencias» con la respuesta en el puesto 1 (medido 9-dic-2026).
    let diag_arg = args
        .get(5)
        .map(|v| v.as_string().trim().to_string())
        .unwrap_or_default();
    let diag = diag_arg == "1";
    // "2" = volcado de puntuaciones: los 10 mejores con su score, aunque estén
    // por debajo del umbral. Es lo único que permite responder «¿por qué este
    // documento no sale?» sin adivinar (medido: el manual de llm:call cargaba y
    // no aparecía ni en el top-3, y no había forma de ver su puntuación).
    let volcar = diag_arg == "2";
    let mut bajo_umbral: usize = 0;
    let mut max_bajo: f64 = 0.0;
    // Identificadores NOMBRADOS en la consulta (%AG, ^PERSONALIDAD, $DEVICE),
    // en minúsculas y con su sigilo. Se usan para el refuerzo por nombre.
    let mut ids_q: Vec<String> = {
        let mut v: Vec<String> = Vec::new();
        let chars: Vec<char> = q.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '%' || c == '^' || c == '$' {
                let mut j = i + 1;
                while j < chars.len()
                    && (chars[j].is_alphanumeric() || chars[j] == ':' || chars[j] == '_')
                {
                    j += 1;
                }
                if j > i + 1 {
                    let id: String = chars[i..j].iter().collect::<String>().to_lowercase();
                    if !v.contains(&id) {
                        v.push(id);
                    }
                    i = j;
                    continue;
                }
            }
            i += 1;
        }
        v
    };
    // Un device se nombra con o sin sigilo: «llm:call», «rag:query», «ddp:pull».
    // Si el usuario escribe «para qué sirve el device llm:call» (sin '$'), no se
    // detectaba identificador y el manual del device no recibía NINGÚN refuerzo:
    // medido con el volcado de puntuaciones, MANUAL/$DEVICE(llm:call) cargaba y
    // quedaba fuera del top-10 mientras routines/%LEVREF.m#5 ganaba con 0,746.
    for w in q.split_whitespace() {
        let limpio: String = w
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == ':' || *c == '_')
            .collect::<String>()
            .to_lowercase();
        // Al menos una letra: «10:30» es una hora, no un device. Sin esto, una
        // pregunta con hora dispararía el refuerzo por tipo en toda la doc.
        if limpio.contains(':')
            && limpio.len() >= 5
            && limpio.chars().any(|c| c.is_ascii_alphabetic())
        {
            let t = limpio.trim_matches(':').to_string();
            if !t.is_empty() && !ids_q.contains(&t) {
                ids_q.push(t);
            }
        }
    }
    let mut scored: Vec<(f64, usize)> = Vec::new();
    // Todos los que puntúan algo, pasen o no el umbral: es de donde sale el
    // volcado ("2"). Sin esta lista el volcado no servía para lo único que
    // sirve, que es ver los documentos DESCARTADOS (medido: MANUAL/$DEVICE
    // (llm:call) quedaba fuera del top-10 y no había forma de ver su score).
    let mut todos: Vec<(f64, usize)> = Vec::new();
    for (i, tf) in tfs.iter().enumerate() {
        let len: f64 = tf.values().map(|v| *v as f64).sum();
        if len == 0.0 {
            continue;
        }
        let mut score = 0.0f64;
        for t in q_set.iter() {
            if let Some(&f) = tf.get(t) {
                let f = f as f64;
                let d = *df.get(t).unwrap_or(&0) as f64;
                if d <= 0.0 {
                    continue;
                }
                let idf = (1.0 + (n - d + 0.5) / (d + 0.5)).ln();
                score += idf * (f * (K1 + 1.0)) / (f + K1 * (1.0 - B + B * len / avgdl));
            }
        }
        let mut score = score / masa_q;
        // ── Refuerzo por NOMBRE (aditivo) ─────────────────────────────────
        // Si la consulta nombra un identificador y el PROPIO id del documento
        // lo contiene, ese documento es «el que habla de ello» y no «el que lo
        // menciona de pasada». Se multiplica el score sin tocar el tokenizador
        // ni las estadísticas de términos: medido, convertir los identificadores
        // en tokens (en vez de las palabras) BAJÓ el acierto@4 de 28/30 a 22/30,
        // porque «%ARB» dejaba de casar con «árbol».
        let id_low = docs[i].0.to_lowercase();
        // Refuerzo por NOMBRE, ADITIVO. Multiplicar no basta con símbolos ubicuos:
        // $G tiene 819 usos, su IDF es mínimo y el manual de $G quedaba en 7ª
        // posición con x1.45 (medido con el banco de identificadores). Un sumando
        // fijo domina cuando todos los scores son bajos y parecidos, que es
        // exactamente ese caso; en los símbolos raros no cambia el orden.
        if ids_q.iter().any(|ident| id_low.contains(ident.as_str())) {
            score += 0.55;
        }
        // ── Refuerzo por TIPO, solo si la consulta nombra un símbolo ─────
        // Medido: «¿qué hace la intrínseca $O?» metía el manual en el contexto
        // pero lo ganaba routines/%E.m#3 (0,47), porque un trozo de código
        // repite el símbolo más veces que su propia ficha. Cuando la pregunta
        // pide QUÉ ES algo, la documentación pesa más que el código que lo usa.
        // Se limita a consultas con identificador: en preguntas conceptuales
        // (sin símbolos) el tipo no interviene y el banco no se mueve.
        if !ids_q.is_empty() {
            if id_low.starts_with("manual/") {
                score *= 1.60;
            } else if id_low.starts_with("ficha/") {
                score *= 1.25;
            }
        }
        if score > 0.0 {
            todos.push((score, i));
        }
        if score > 0.0 && score >= min_score {
            scored.push((score, i));
        } else if score > 0.0 {
            bajo_umbral += 1;
            if score > max_bajo {
                max_bajo = score;
            }
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = String::new();
    for (score, i) in scored.iter().take(k) {
        let (id, txt) = &docs[*i];
        let short = rag_trozo(txt, &q_set, &df, n);
        out.push_str(&format!(
            "— [{}] (s={:.2}) {}\n",
            id,
            score,
            short.replace(['\n', '\r'], " ")
        ));
    }
    if volcar {
        todos.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut v = String::new();
        for (s, i) in todos.iter().take(10) {
            v.push_str(&format!("{:.3} {}\n", s, docs[*i].0));
        }
        return v;
    }
    if diag {
        return format!(
            "n={};bajo_umbral={};max_bajo={:.2};umbral={:.2};docs={}",
            scored.len(),
            bajo_umbral,
            max_bajo,
            min_score,
            n
        );
    }
    out.trim_end().to_string()
}

// ══════════════════════════════════════════════════════════════════════════
// ÍNDICE INVERTIDO DEL RAG (5-dic-2026)
//
// El scorer de `rag_query_scan` es O(corpus) por consulta: copia los docs y los
// tokeniza enteros cada vez (1.272 ms medidos con 2.318 docs). Esto añade un
// camino indexado que devuelve EXACTAMENTE lo mismo, con la misma fórmula BM25,
// el mismo umbral y el mismo orden — solo que sin recorrer el corpus.
//
// La paridad es el criterio de aceptación: si el índice cambiara el resultado,
// no sería un índice, sería otro buscador.
// ══════════════════════════════════════════════════════════════════════════

/// varint LEB128 (little-endian de 7 bits) — compacta los deltas de docidx.
fn vi_put(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn vi_get(buf: &[u8], pos: &mut usize) -> Option<u32> {
    let mut v: u32 = 0;
    let mut shift = 0;
    loop {
        if *pos >= buf.len() {
            return None;
        }
        let b = buf[*pos];
        *pos += 1;
        v |= ((b & 0x7F) as u32) << shift;
        if b & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
        if shift > 28 {
            return None;
        }
    }
}

/// Postings de un término → (df declarado, [(docidx, tf)]).
fn ragidx_decode(buf: &[u8]) -> Option<(u32, Vec<(u32, u32)>)> {
    if buf.len() < 4 {
        return None;
    }
    let df = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let mut pos = 4usize;
    let mut prev: u32 = 0;
    let mut out = Vec::with_capacity(df as usize);
    for _ in 0..df {
        let d = vi_get(buf, &mut pos)?;
        let tf = vi_get(buf, &mut pos)?;
        prev = prev.checked_add(d)?;
        out.push((prev, tf));
    }
    Some((df, out))
}

/// Metadatos publicados del índice.
struct RagIdxMeta {
    ns: String,
    n: u64,
    totaltok: u64,
    chars: u64,
    hash: u64,
    built: u64,
}

fn ragidx_meta_parse(s: &str) -> Option<RagIdxMeta> {
    let mut v = 0u32;
    let mut m = RagIdxMeta {
        ns: String::new(),
        n: 0,
        totaltok: 0,
        chars: 0,
        hash: 0,
        built: 0,
    };
    for kv in s.split(';') {
        let (k, val) = match kv.split_once('=') {
            Some(x) => x,
            None => continue,
        };
        match k {
            "v" => v = val.parse().unwrap_or(0),
            "ns" => m.ns = val.to_string(),
            "n" => m.n = val.parse().unwrap_or(0),
            "totaltok" => m.totaltok = val.parse().unwrap_or(0),
            "chars" => m.chars = val.parse().unwrap_or(0),
            "hash" => m.hash = u64::from_str_radix(val, 16).unwrap_or(0),
            "built" => m.built = val.parse().unwrap_or(0),
            _ => {}
        }
    }
    // v=1 es el único formato que este binario sabe leer. Cualquier otra cosa
    // (o meta corrupta) → None → el lector cae al scan. Nunca "aproximado".
    if v != 1 {
        return None;
    }
    Some(m)
}

/// Caché de bloques de longitudes (256 docs por bloque, u16 LE).
/// Solo con LMDB: sin la feature no hay índice invertido que cachear.
#[cfg(feature = "lmdb")]
struct DlbCache<'a> {
    store: &'a crate::lmdb_store::LmdbStore,
    cache: HashMap<u32, Vec<u16>>,
}

#[cfg(feature = "lmdb")]
impl<'a> DlbCache<'a> {
    fn nueva(store: &'a crate::lmdb_store::LmdbStore) -> Self {
        Self {
            store,
            cache: HashMap::new(),
        }
    }
    fn dl(&mut self, i: u32) -> u32 {
        let b = i / 256;
        let off = (i % 256) as usize;
        if !self.cache.contains_key(&b) {
            let raw = self.store.ragidx_dlb(b).ok().flatten().unwrap_or_default();
            let mut v = Vec::with_capacity(raw.len() / 2);
            let mut j = 0usize;
            while j + 1 < raw.len() {
                v.push(u16::from_le_bytes([raw[j], raw[j + 1]]));
                j += 2;
            }
            self.cache.insert(b, v);
        }
        self.cache
            .get(&b)
            .and_then(|v| v.get(off))
            .copied()
            .unwrap_or(0) as u32
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

/// Construye (o reconstruye) el índice invertido del namespace.
///
/// $DEVICE("rag:index:build",[ns="RAG"],[buckets=64],[tmpdir])
///
/// Memoria: el corpus NO se materializa. Se piden los docs por lotes de 500,
/// se tokenizan y los triples (término, docidx, tf) se escriben a `buckets`
/// ficheros temporales en DISCO (no en /tmp, que en el NAS es RAM). Después se
/// procesa un fichero por vez. Pico medido del diseño: pocos MB, no 60-80.
#[cfg(feature = "lmdb")]
fn rag_index_build(host: &mut MemoryHost, args: &[Value]) -> String {
    use std::io::Write as _;

    let ns = args
        .first()
        .map(|v| v.as_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "RAG".to_string());
    let buckets = args
        .get(1)
        .map(|v| v.as_number() as usize)
        .unwrap_or(64)
        .clamp(8, 256);
    let tmpbase = args
        .get(2)
        .map(|v| v.as_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "_ragidx_tmp".to_string());

    let t0 = std::time::Instant::now();
    let headroom0 = match host.lmdb_store() {
        Some(s) => s.headroom_bytes(),
        None => return "sin LMDB: el índice no tiene dónde vivir".to_string(),
    };

    // 1. Borrar el índice anterior y marcar "building". Si el proceso muere a
    //    partir de aquí, `state` queda en "building" y NADIE usará el índice.
    match host.lmdb_store_mut() {
        Some(s) => {
            if let Err(e) = s.ragidx_clear() {
                return format!("clear(ragidx): {e}");
            }
            let fila = (
                vec![Subscript::String("state".to_string())],
                b"building".to_vec(),
            );
            if let Err(e) = s.ragidx_put_many(&[fila]) {
                return format!("state=building: {e}");
            }
        }
        None => return "sin LMDB".to_string(),
    }

    let dir = std::path::PathBuf::from(&tmpbase);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return format!("mkdir({}): {e}", dir.display());
    }
    let mut writers: Vec<std::io::BufWriter<std::fs::File>> = Vec::with_capacity(buckets);
    for b in 0..buckets {
        let p = dir.join(format!("b{:03}.tsv", b));
        match std::fs::File::create(&p) {
            Ok(f) => writers.push(std::io::BufWriter::with_capacity(16 * 1024, f)),
            Err(e) => return format!("create({}): {e}", p.display()),
        }
    }

    let mut i: u32 = 0;
    let mut after: Option<Vec<u8>> = None;
    let mut totaltok: u64 = 0;
    let mut chars: u64 = 0;
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut dlblk: Vec<u16> = Vec::with_capacity(256);
    let mut blk: u32 = 0;
    let mut rows: Vec<(Vec<Subscript>, Vec<u8>)> = Vec::with_capacity(2048);
    let mut escritas: u64 = 0;

    loop {
        // Foto del cursor ANTES de pedir el lote. Si al procesarlo no ha
        // cambiado, estamos girando sobre el mismo documento.
        let prev = after.clone();
        let (lote, cursor) = match host.lmdb_store() {
            Some(s) => match s.rag_docs_batch(&ns, after.as_deref(), 500) {
                Ok(v) => v,
                Err(e) => return format!("batch: {e}"),
            },
            None => return "sin LMDB (batch)".to_string(),
        };
        if lote.is_empty() {
            break;
        }
        for (id, txt) in lote.iter() {
            let toks = rag_tokens(txt);
            let dl = toks.len().min(65535) as u16;
            totaltok += toks.len() as u64;
            chars += txt.chars().count() as u64;
            for b in id.as_bytes() {
                hash ^= *b as u64;
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            rows.push((
                vec![
                    Subscript::String("d".to_string()),
                    Subscript::Number(i as f64),
                ],
                id.clone().into_bytes(),
            ));
            dlblk.push(dl);
            if dlblk.len() == 256 {
                let mut v = Vec::with_capacity(512);
                for d in dlblk.iter() {
                    v.extend_from_slice(&d.to_le_bytes());
                }
                rows.push((
                    vec![
                        Subscript::String("dlb".to_string()),
                        Subscript::Number(blk as f64),
                    ],
                    v,
                ));
                blk += 1;
                dlblk.clear();
            }
            let mut tf: HashMap<&str, u32> = HashMap::new();
            for t in toks.iter() {
                *tf.entry(t.as_str()).or_insert(0) += 1;
            }
            for (t, f) in tf.iter() {
                let b = (fnv1a(t.as_bytes()) as usize) % buckets;
                let _ = writeln!(writers[b], "{}\t{}\t{}", t, i, f);
            }
            i += 1;
            if rows.len() >= 2048 {
                match host.lmdb_store_mut() {
                    Some(s) => match s.ragidx_put_many(&rows) {
                        Ok(n) => escritas += n as u64,
                        Err(e) => {
                            let _ = s.ragidx_clear();
                            return format!("put_many(d/dlb): {e} (índice borrado, sin meta)");
                        }
                    },
                    None => return "sin LMDB (put)".to_string(),
                }
                rows.clear();
            }
            if i % 5000 == 0 {
                eprintln!("· ragidx: {} docs", i);
            }
        }
        // Cursor = clave cruda del último doc del lote (lo devuelve la propia
        // función). No se reconstruye desde el id: eso fallaba con ids numéricos.
        after = cursor;
        // Cortafuegos, ahora SÍ en el sitio correcto: comparar el cursor de
        // antes con el de después de procesar el lote. Antes lo comparaba
        // consigo mismo y abortaba en la 2ª vuelta siempre (medido: build de
        // 550 docs moría diciendo "id repetido D550" tras 500 docs, cuando el
        // cursor había avanzado bien a D55).
        if prev.is_some() && prev == after {
            return format!(
                "batch: el cursor 'after' no avanza (id repetido: {:?}); abortado tras {} docs",
                String::from_utf8_lossy(after.as_deref().unwrap_or(&[])),
                i
            );
        }
    }
    if !rows.is_empty() {
        match host.lmdb_store_mut() {
            Some(s) => match s.ragidx_put_many(&rows) {
                Ok(n) => escritas += n as u64,
                Err(e) => {
                    let _ = s.ragidx_clear();
                    return format!("put_many(d/dlb final): {e} (índice borrado, sin meta)");
                }
            },
            None => return "sin LMDB (put final)".to_string(),
        }
        rows.clear();
    }
    if !dlblk.is_empty() {
        let mut v = Vec::with_capacity(dlblk.len() * 2);
        for d in dlblk.iter() {
            v.extend_from_slice(&d.to_le_bytes());
        }
        if let Some(s) = host.lmdb_store_mut() {
            let fila = (
                vec![
                    Subscript::String("dlb".to_string()),
                    Subscript::Number(blk as f64),
                ],
                v,
            );
            if let Err(e) = s.ragidx_put_many(&[fila]) {
                let _ = s.ragidx_clear();
                return format!("put_many(dlb final): {e} (índice borrado, sin meta)");
            }
        }
    }

    // 2. Cerrar los ficheros temporales y volcar los postings, bucket a bucket.
    drop(writers);
    let mut terminos: u64 = 0;
    for b in 0..buckets {
        let p = dir.join(format!("b{:03}.tsv", b));
        let f = match std::fs::File::open(&p) {
            Ok(f) => f,
            Err(e) => return format!("open({}): {e}", p.display()),
        };
        let mut map: HashMap<String, Vec<(u32, u32)>> = HashMap::new();
        {
            use std::io::BufRead as _;
            for linea in std::io::BufReader::with_capacity(64 * 1024, f).lines() {
                let linea = match linea {
                    Ok(l) => l,
                    Err(_) => continue,
                };
                let mut it = linea.splitn(3, '\t');
                let (t, d, v) = match (it.next(), it.next(), it.next()) {
                    (Some(t), Some(d), Some(v)) => (t, d, v),
                    _ => continue,
                };
                let di: u32 = d.parse().unwrap_or(0);
                let tf: u32 = v.parse().unwrap_or(1);
                map.entry(t.to_string()).or_default().push((di, tf));
            }
        }
        let mut lote: Vec<(Vec<Subscript>, Vec<u8>)> = Vec::with_capacity(1024);
        for (term, mut post) in map.into_iter() {
            // Los triples llegan ya en orden de docidx; el sort es red de
            // seguridad para el delta-encoding (que EXIGE orden creciente).
            if !post.windows(2).all(|w| w[0].0 <= w[1].0) {
                post.sort_by_key(|(d, _)| *d);
            }
            let mut buf = Vec::with_capacity(post.len() * 3 + 4);
            buf.extend_from_slice(&(post.len() as u32).to_le_bytes());
            let mut prev: u32 = 0;
            for (d, f) in post.iter() {
                vi_put(&mut buf, d.wrapping_sub(prev));
                vi_put(&mut buf, *f);
                prev = *d;
            }
            lote.push((
                vec![
                    Subscript::String("t".to_string()),
                    Subscript::String(term),
                ],
                buf,
            ));
            if lote.len() >= 1024 {
                terminos += lote.len() as u64;
                match host.lmdb_store_mut() {
                    Some(s) => {
                        if let Err(e) = s.ragidx_put_many(&lote) {
                            let _ = s.ragidx_clear();
                            return format!("put_many(t): {e} (índice borrado, sin meta)");
                        }
                    }
                    None => return "sin LMDB (put t)".to_string(),
                }
                lote.clear();
            }
        }
        if !lote.is_empty() {
            terminos += lote.len() as u64;
            match host.lmdb_store_mut() {
                Some(s) => {
                    if let Err(e) = s.ragidx_put_many(&lote) {
                        let _ = s.ragidx_clear();
                        return format!("put_many(t final): {e} (índice borrado, sin meta)");
                    }
                }
                None => return "sin LMDB (put t final)".to_string(),
            }
        }
        let _ = std::fs::remove_file(&p);
    }
    let _ = std::fs::remove_dir(&dir);

    // 5-dic-2026 (FIX): NUNCA publicar un índice vacío. Antes, un fallo en la
    // recolección (0 docs) publicaba `state=ready` con n=0; el guard de
    // `rag_query_idx` lo dejaba inerte, pero el estado mentía y el bench medía
    // un índice fantasma. Mejor borrar y decirlo.
    if i == 0 {
        if let Some(s) = host.lmdb_store_mut() {
            let _ = s.ragidx_clear();
        }
        return format!(
            "ABORTADO: 0 docs en ns={} — no se publica (el RAG sigue en scan)",
            ns
        );
    }

    // 3. Publicar. `meta` PRIMERO de los dos, `state=ready` al final: si algo
    //    se corta entre medias, el índice no se usa.
    let ms = t0.elapsed().as_millis();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let meta = format!(
        "v=1;ns={};n={};totaltok={};chars={};hash={:x};buckets={};terms={};ms={};built={}",
        ns, i, totaltok, chars, hash, buckets, terminos, ms, stamp
    );
    let headroom1 = match host.lmdb_store() {
        Some(s) => s.headroom_bytes(),
        None => 0,
    };
    match host.lmdb_store_mut() {
        Some(s) => {
            let filas = vec![
                (
                    vec![Subscript::String("meta".to_string())],
                    meta.clone().into_bytes(),
                ),
                (
                    vec![Subscript::String("state".to_string())],
                    b"ready".to_vec(),
                ),
            ];
            if let Err(e) = s.ragidx_put_many(&filas) {
                let _ = s.ragidx_clear();
                return format!("publicar(meta): {e} (índice borrado)");
            }
        }
        None => return "sin LMDB (publicar)".to_string(),
    }
    let avgdl = if i > 0 { totaltok as f64 / i as f64 } else { 0.0 };
    format!(
        "ok;docs={};terminos={};claves_doc={};totaltok={};avgdl={:.1};chars={};ms={};mapa_libre_MB={}->{}",
        i,
        terminos,
        escritas,
        totaltok,
        avgdl,
        chars,
        ms,
        headroom0 / 1_048_576,
        headroom1 / 1_048_576
    )
}

// ── Sin LMDB (build WASM): el índice invertido no existe ─────────
// Antes esto ni compilaba: `rag_query_idx` y `rag_index_build` llamaban a
// `lmdb_store()`, que está tras `#[cfg(feature = "lmdb")]`. El motor en el
// navegador no necesita el índice (el corpus va en memoria y el scan sobra),
// pero sí necesita compilar. Se declaran las dos variantes para que las
// llamadas de `rag_query`/`rag_query_idx_solo`/`rag_bench` sigan intactas.
#[cfg(not(feature = "lmdb"))]
fn rag_query_idx(_host: &MemoryHost, _args: &[Value]) -> Option<String> {
    None
}

#[cfg(not(feature = "lmdb"))]
fn rag_index_build(_host: &mut MemoryHost, _args: &[Value]) -> String {
    "sin LMDB: el índice no tiene dónde vivir".to_string()
}

/// Camino indexado. Devuelve None si no hay índice utilizable → el llamante
/// cae al scan (correctitud por encima de velocidad, siempre).
#[cfg(feature = "lmdb")]
fn rag_query_idx(host: &MemoryHost, args: &[Value]) -> Option<String> {
    let store = host.lmdb_store()?;
    let state = store.ragidx_state().ok()??;
    if state != "ready" {
        return None;
    }
    let meta = ragidx_meta_parse(&store.ragidx_meta().ok()??)?;

    let q = args.first().map(|v| v.as_string()).unwrap_or_default();
    let ns = args
        .get(1)
        .map(|v| v.as_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "RAG".to_string());
    let k = args
        .get(2)
        .map(|v| v.as_number() as usize)
        .unwrap_or(4)
        .clamp(1, 100);
    let filtro = args.get(3).map(|v| v.as_string()).unwrap_or_default();
    let min_score = args.get(4).map(|v| v.as_number()).unwrap_or(0.70);

    if q.trim().is_empty() || meta.ns != ns || meta.n == 0 {
        return None;
    }

    let mut q_set: Vec<String> = Vec::new();
    for t in rag_tokens(&q) {
        if !q_set.contains(&t) {
            q_set.push(t);
        }
    }
    if q_set.is_empty() {
        return Some(String::new());
    }

    // Postings de los términos de la consulta (point-gets, no recorrido).
    let mut posts: Vec<(String, Vec<(u32, u32)>)> = Vec::new();
    for t in q_set.iter() {
        match store.ragidx_posting(t).ok()? {
            Some(buf) => {
                if let Some((_df, p)) = ragidx_decode(&buf) {
                    posts.push((t.clone(), p));
                }
            }
            None => {}
        }
    }

    // Con `filtro`, la paridad exige recalcular N Y avgdl sobre el subconjunto
    // (no solo df): el scorer original filtra los docs ANTES de calcular los
    // tres. Roberto (5-dic) lo señaló y tiene razón.
    let filtro_rag = FiltroRag::parse(&filtro);
    let mut dlc = DlbCache::nueva(store);
    let (n_eff, totaltok_eff, allowed): (f64, u64, Option<std::collections::HashSet<u32>>) =
        if filtro_rag.vacio() {
            (meta.n as f64, meta.totaltok, None)
        } else {
            let docmap = store.ragidx_docmap().ok()?;
            let mut al = std::collections::HashSet::new();
            let mut tot: u64 = 0;
            for (i, id) in docmap.iter() {
                if filtro_rag.permite(id) {
                    al.insert(*i);
                    tot += dlc.dl(*i) as u64;
                }
            }
            (al.len() as f64, tot, Some(al))
        };
    if n_eff < 1.0 {
        return Some(String::new());
    }
    let avgdl = ((totaltok_eff as f64) / n_eff).max(1.0);

    const K1: f64 = 1.2;
    const B: f64 = 0.75;

    // df efectivo por término (sobre el subconjunto si hay filtro).
    let mut dfmap: HashMap<String, u32> = HashMap::new();
    for (t, p) in posts.iter() {
        let d = match &allowed {
            None => p.len() as u32,
            Some(al) => p.iter().filter(|(i, _)| al.contains(i)).count() as u32,
        };
        dfmap.insert(t.clone(), d);
    }
    let mut masa_q = 0.0f64;
    for (_t, p) in posts.iter() {
        let d = match &allowed {
            None => p.len() as f64,
            Some(al) => p.iter().filter(|(i, _)| al.contains(i)).count() as f64,
        };
        if d > 0.0 {
            masa_q += (1.0 + (n_eff - d + 0.5) / (d + 0.5)).ln();
        }
    }
    let masa_q = if masa_q > 0.0 { masa_q } else { 1.0 };

    let mut acc: HashMap<u32, f64> = HashMap::new();
    for (t, p) in posts.iter() {
        let d = *dfmap.get(t).unwrap_or(&0) as f64;
        if d <= 0.0 {
            continue;
        }
        let idf = (1.0 + (n_eff - d + 0.5) / (d + 0.5)).ln();
        for (di, tf) in p.iter() {
            if let Some(ref al) = allowed {
                if !al.contains(di) {
                    continue;
                }
            }
            let len = dlc.dl(*di) as f64;
            if len == 0.0 {
                continue;
            }
            let f = *tf as f64;
            let tfn = f * (K1 + 1.0) / (f + K1 * (1.0 - B + B * len / avgdl));
            *acc.entry(*di).or_insert(0.0) += idf * tfn;
        }
    }

    let mut scored: Vec<(f64, u32)> = acc
        .into_iter()
        .map(|(i, s)| (s / masa_q, i))
        .filter(|(s, _)| *s > 0.0 && *s >= min_score)
        .collect();
    // Mismo criterio de orden que el scan: score desc y, en empate, docidx asc
    // (el scan usa un sort ESTABLE sobre docs en orden, que da exactamente eso).
    scored.sort_by(|a, b| a.1.cmp(&b.1));
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(k);

    let mut out = String::new();
    for (score, i) in scored.iter() {
        let id = match store.ragidx_docid(*i) {
            Ok(Some(x)) => x,
            _ => continue,
        };
        // El docmap guarda el id SIEMPRE como texto, pero el subíndice original
        // de ^RAG("doc", ID, "texto") puede ser numérico: el build acepta ambos
        // y normaliza Number(n) -> n.to_string(). Buscar solo como String dejaba
        // fuera, en silencio, cualquier corpus con ids numéricos.
        let mut texto: Option<String> = None;
        for cand in [
            Some(Subscript::String(id.clone())),
            id.parse::<f64>().ok().map(Subscript::Number),
        ]
        .into_iter()
        .flatten()
        {
            let sub = encode_subkey(&[
                Subscript::String("doc".to_string()),
                cand,
                Subscript::String("texto".to_string()),
            ]);
            if let Ok(Some(v)) = store.get_raw_subkey(&ns, &sub) {
                texto = Some(String::from_utf8_lossy(&v).into_owned());
                break;
            }
        }
        let txt = match texto {
            Some(t) => t,
            None => continue,
        };
        let short = rag_trozo(&txt, &q_set, &dfmap, n_eff);
        out.push_str(&format!(
            "— [{}] (s={:.2}) {}\n",
            id,
            score,
            short.replace(['\n', '\r'], " ")
        ));
    }
    Some(out.trim_end().to_string())
}

#[cfg(not(feature = "lmdb"))]
fn rag_index_stats(_host: &MemoryHost, _args: &[Value]) -> String {
    "sin LMDB".to_string()
}

/// Estado del índice y deriva contra el corpus real.
#[cfg(feature = "lmdb")]
fn rag_index_stats(host: &MemoryHost, args: &[Value]) -> String {
    let ns = args
        .first()
        .map(|v| v.as_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "RAG".to_string());
    let store = match host.lmdb_store() {
        Some(s) => s,
        None => return "sin LMDB".to_string(),
    };
    let state = store.ragidx_state().ok().flatten().unwrap_or_else(|| "ausente".to_string());
    let reales = store.ragidx_docmap().map(|v| v.len()).unwrap_or(0);
    let headroom_mb = store.headroom_bytes() / 1_048_576;
    match store.ragidx_meta().ok().flatten().and_then(|m| ragidx_meta_parse(&m)) {
        Some(m) => {
            let avgdl = if m.n > 0 { m.totaltok as f64 / m.n as f64 } else { 0.0 };
            format!(
                "state={};ns={};n_index={};n_reales={};deriva={};totaltok={};avgdl={:.1};chars={};hash={:x};built_unix={};mapa_libre_MB={}",
                state,
                m.ns,
                m.n,
                reales,
                reales as i64 - m.n as i64,
                m.totaltok,
                avgdl,
                m.chars,
                m.hash,
                m.built,
                headroom_mb
            )
        }
        None => format!(
            "state={};ns={};meta=ausente;n_reales={};mapa_libre_MB={} (el RAG usa el scan)",
            state, ns, reales, headroom_mb
        ),
    }
}

/// Banco de medida honesto: alterna scan / índice repetición a repetición, de
/// modo que ninguno de los dos se lleve la caché caliente del otro. Devuelve
/// latencias y un hash de la salida de cada vía para ver la paridad de un vistazo.
///
/// `$DEVICE("rag:bench", consulta, modo, reps)` con modo = ambos|scan|idx.
fn rag_bench(host: &MemoryHost, args: &[Value]) -> String {
    let q = args.first().map(|v| v.as_string()).unwrap_or_default();
    let modo = args.get(1).map(|v| v.as_string()).unwrap_or_else(|| "ambos".to_string());
    let reps = args.get(2).map(|v| v.as_number() as usize).unwrap_or(5).clamp(1, 50);
    if q.trim().is_empty() {
        return "bench: consulta vacía".to_string();
    }
    let qargs: Vec<Value> = vec![Value::cadena(q.clone())];

    let mut t_scan: Vec<f64> = Vec::new();
    let mut t_idx: Vec<f64> = Vec::new();
    let mut h_scan = 0u64;
    let mut h_idx = 0u64;
    let mut l_scan = 0usize;
    let mut l_idx = 0usize;

    for _ in 0..reps {
        if modo == "ambos" || modo == "scan" {
            let t0 = std::time::Instant::now();
            let a = rag_query_scan(host, &qargs);
            t_scan.push(t0.elapsed().as_secs_f64() * 1000.0);
            h_scan = fnv1a(a.as_bytes());
            l_scan = a.chars().count();
        }
        if modo == "ambos" || modo == "idx" {
            let t1 = std::time::Instant::now();
            let b = rag_query_idx_solo(host, &qargs);
            t_idx.push(t1.elapsed().as_secs_f64() * 1000.0);
            h_idx = fnv1a(b.as_bytes());
            l_idx = b.chars().count();
        }
    }

    let stat = |v: &mut Vec<f64>| -> (f64, f64, f64) {
        if v.is_empty() {
            return (0.0, 0.0, 0.0);
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let media = v.iter().sum::<f64>() / v.len() as f64;
        (media, v[0], v[v.len() - 1])
    };
    let (ms_s, min_s, max_s) = stat(&mut t_scan);
    let (ms_i, min_i, max_i) = stat(&mut t_idx);

    let mut out = String::new();
    if !t_scan.is_empty() {
        out.push_str(&format!(
            "scan: media={ms_s:.1}ms min={min_s:.1}ms max={max_s:.1}ms chars={l_scan} hash={h_scan:016x} | "
        ));
    }
    if !t_idx.is_empty() {
        out.push_str(&format!(
            "idx: media={ms_i:.1}ms min={min_i:.1}ms max={max_i:.1}ms chars={l_idx} hash={h_idx:016x} | "
        ));
    }
    if !t_scan.is_empty() && !t_idx.is_empty() {
        let igual = h_scan == h_idx && l_scan == l_idx;
        let x = if ms_i > 0.0 { ms_s / ms_i } else { 0.0 };
        out.push_str(&format!(
            "paridad={} x{:.1}",
            if igual { "SI" } else { "NO" },
            x
        ));
    }
    out.trim_end_matches(" | ").to_string()
}

fn rag_stats(host: &MemoryHost, args: &[Value]) -> String {
    let ns = args
        .first()
        .map(|v| v.as_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "RAG".to_string());
    let docs = rag_docs(host, &ns);
    let chars: usize = docs.iter().map(|(_, t)| t.chars().count()).sum();
    format!("docs={};chars={}", docs.len(), chars)
}

/// ── 19-dic-2026 (ADR-010 D1): $DEVICE("rag:docs",[ns],[filtro]) ─────────────
/// Una linea por DOCUMENTO, ordenada por id:
///   "— <id> · <n> trozo(s) · <fecha> <estado>"
/// El filtro es el de rag:query (prefijos de id: `adr/`, `a/|b/`, `-x/` excluye).
/// El titulo no va aqui: vive dentro del texto (trozo #0), no en una global.
/// Sirve para "lista de los ADR" o "que documentos hay en security": es una
/// consulta, no una busqueda, y no depende del tope de lineas de rag:query.
fn rag_docs_lista(host: &MemoryHost, args: &[Value]) -> String {
    let ns = args
        .first()
        .map(|v| v.as_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "RAG".to_string());
    let filtro = args.get(1).map(|v| v.as_string()).unwrap_or_default();
    let f = FiltroRag::parse(&filtro);
    let docs = rag_docs(host, &ns);
    let mut por: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
    for (id, _) in &docs {
        if f.permite(id) {
            let base = id.split('#').next().unwrap_or(id.as_str());
            *por.entry(base.to_string()).or_insert(0) += 1;
        }
    }
    // meta: ^RAG("meta",<trozo>,"f"|"e") -> fecha / estado (del trozo #0)
    let mut meta: std::collections::HashMap<(String, String), String> = std::collections::HashMap::new();
    for ((n, subs), v) in host.values.iter() {
        if n.as_str() == "RAG"
            && subs.len() == 3
            && matches!(&subs[0], Subscript::String(x) if x.as_str() == "meta")
        {
            let campo = rag_sub_text(&subs[2]);
            if campo == "f" || campo == "e" {
                meta.insert((rag_sub_text(&subs[1]), campo), v.as_string());
            }
        }
    }
    let mut lineas: Vec<String> = Vec::new();
    for (doc, n) in &por {
        let t0 = format!("{doc}#0");
        let fecha = meta.get(&(t0.clone(), "f".to_string())).map(|s| s.as_str()).unwrap_or("");
        let estado = meta.get(&(t0, "e".to_string())).map(|s| s.as_str()).unwrap_or("");
        let mut cola = format!("{n} trozo(s)");
        if !fecha.is_empty() || !estado.is_empty() {
            cola.push_str(&format!(" · {} {}", fecha, estado));
        }
        lineas.push(format!("— {doc} · {}", cola.trim_end()));
    }
    if lineas.is_empty() {
        return format!("SIN_DOCS (ns {ns}, filtro \"{filtro}\")");
    }
    format!("docs={};
{}", lineas.len(), lineas.join("
"))
}

/// ── 21-nov-2026: RAG VECTORIAL — $DEVICE("rag:embed") ─────────────────────
///
/// POR QUE NO HAY MODELO AQUI: el motor corre en WASM y en nodos de 32 bits;
/// meter un modelo de embeddings (aunque sea de 120 MB) dentro del interprete
/// seria inviable. Los vectores se calculan FUERA (Python, offline) y se
/// cargan como DATOS en la misma global que los textos:
///
/// ```text
/// ^RAG("doc",id,"texto")     el trozo, como siempre
/// ^RAG("doc",id,"vec")       el vector, coma-separado y normalizado L2
/// ^RAG("qvec",sha1(pregunta)) el vector de la pregunta, precargado
/// ```
///
/// El motor solo hace un producto escalar. Es lo que ya sabe hacer bien.
///
/// La pregunta llega por `sha1` porque el motor no puede calcular embeddings:
/// el proxy calcula el vector de la pregunta, lo guarda en ^RAG("qvec",hash) y
/// pide la busqueda por hash. Asi el motor sigue siendo autonomo y determinista:
///
/// ```text
/// $DEVICE("rag:embed","<sha1>",[ns],[k],[filtro])  ->  "[id] (s=0.83) texto..."
/// $DEVICE("rag:embed:stats",[ns])                  ->  "vecs=N;dim=D"
/// ```
fn rag_vec_de(host: &MemoryHost, ns: &str, id: &str) -> Vec<f64> {
    let sub = [
        Subscript::String("doc".to_string()),
        Subscript::String(id.to_string()),
        Subscript::String("vec".to_string()),
    ];
    let clave: Vec<Subscript> = sub.to_vec();
    match host.values.get(&(ns.to_string(), clave)) {
        Some(v) => v
            .as_string()
            .split(',')
            .filter_map(|x| x.trim().parse::<f64>().ok())
            .collect(),
        None => Vec::new(),
    }
}

fn rag_embed(host: &MemoryHost, args: &[Value]) -> String {
    let hash = args.first().map(|v| v.as_string()).unwrap_or_default();
    if hash.trim().is_empty() {
        return "uso: $DEVICE(\"rag:embed\",\"<sha1>\",[ns],[k],[filtro])".to_string();
    }
    let ns = args
        .get(1)
        .map(|v| v.as_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "RAG".to_string());
    let k = args
        .get(2)
        .map(|v| v.as_number() as usize)
        .unwrap_or(4)
        .clamp(1, 100);
    let filtro = args.get(3).map(|v| v.as_string()).unwrap_or_default();

    // vector de la pregunta, precargado por el proxy
    let sub = [
        Subscript::String("qvec".to_string()),
        Subscript::String(hash.trim().to_lowercase()),
    ];
    let qv: Vec<f64> = match host.values.get(&(ns.clone(), sub.to_vec())) {
        Some(v) => v
            .as_string()
            .split(',')
            .filter_map(|x| x.trim().parse::<f64>().ok())
            .collect(),
        None => return String::new(),
    };
    if qv.is_empty() {
        return String::new();
    }

    let filtro_rag = FiltroRag::parse(&filtro);

    // recorrer los documentos con vector y puntuar por producto escalar
    let mut scored: Vec<(f64, String, String)> = Vec::new();
    for ((n, subs), v) in host.values.iter() {
        if n.as_str() != ns || subs.len() != 3 {
            continue;
        }
        let es_doc = matches!(&subs[0], Subscript::String(x) if x.as_str() == "doc");
        let es_vec = matches!(&subs[2], Subscript::String(x) if x.as_str() == "vec");
        if !(es_doc && es_vec) {
            continue;
        }
        let id = rag_sub_text(&subs[1]);
        if !filtro_rag.vacio() && !filtro_rag.permite(&id) {
            continue;
        }
        let dv: Vec<f64> = v
            .as_string()
            .split(',')
            .filter_map(|x| x.trim().parse::<f64>().ok())
            .collect();
        if dv.len() != qv.len() {
            continue;
        }
        // ambos normalizados L2 -> producto escalar = coseno
        let cos: f64 = qv.iter().zip(dv.iter()).map(|(a, b)| a * b).sum();
        scored.push((cos, id, String::new()));
    }

    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut out = String::new();
    for (score, id, _) in scored.iter().take(k) {
        // traer el texto del trozo para devolverlo junto al score
        let s2 = [
            Subscript::String("doc".to_string()),
            Subscript::String(id.clone()),
            Subscript::String("texto".to_string()),
        ];
        let txt = host
            .values
            .get(&(ns.clone(), s2.to_vec()))
            .map(|v| v.as_string())
            .unwrap_or_default();
        let short: String = txt.chars().take(280).collect();
        out.push_str(&format!(
            "— [{}] (s={:.3}) {}\n",
            id,
            score,
            short.replace(['\n', '\r'], " ")
        ));
    }
    out.trim_end().to_string()
}

fn rag_embed_stats(host: &MemoryHost, args: &[Value]) -> String {
    let ns = args
        .first()
        .map(|v| v.as_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "RAG".to_string());
    let mut n = 0usize;
    let mut dim = 0usize;
    for ((nm, subs), v) in host.values.iter() {
        if nm.as_str() != ns || subs.len() != 3 {
            continue;
        }
        let es_doc = matches!(&subs[0], Subscript::String(x) if x.as_str() == "doc");
        let es_vec = matches!(&subs[2], Subscript::String(x) if x.as_str() == "vec");
        if es_doc && es_vec {
            n += 1;
            if dim == 0 {
                dim = v.as_string().split(',').count();
            }
        }
    }
    format!("vecs={};dim={}", n, dim)
}

/// 04-oct-2026: CATALOGO DE TOOLS (DISENO-4). Devuelve "nombre|descripcion" por
/// tool, una por linea. La fuente es el global ^TOOLS (datos -> ampliable sin
/// recompilar), con esta forma:
///     ^TOOLS("<nombre>","desc")          la descripcion corta (para list)
///     ^TOOLS("<nombre>","kind")          "m:%RTN" | "d:sys:ps" | "mcp:server/tool"
///     ^TOOLS("<nombre>","params")        el JSON de parametros (para describe)
/// Referencia (1er argumento):
///   ""        -> ^TOOLS (por defecto)
///   "g:NS"    -> lee el catalogo de ^NS (names = ^NS("__names") coma-separada)
///   "r:RTN"   -> ✅ EL CATALOGO DINAMICO LO RESUELVE LA CAPA M (%AGENTE llama
///                la rutina, que deja el catalogo en un global, y usa "g:NS").
///                Aqui "r:" no se puede ejecutar M (el host no corre el VM), asi
///                que se devuelve un error CLARO en vez de un catalogo vacio mudo.
fn tools_list(host: &MemoryHost, args: &[Value]) -> String {
    let ref_arg = args.first().map(|v| v.as_string()).unwrap_or_default();
    if let Some(rtn) = ref_arg.strip_prefix("r:") {
        return format!(
            "ERR:TOOLS_REF 'r:{}' se resuelve en M (%AGENTE llama la rutina y usa 'g:NS')",
            rtn.trim()
        );
    }
    let ns = ref_arg
        .strip_prefix("g:")
        .unwrap_or(ref_arg.trim())
        .trim()
        .to_string();
    let ns = if ns.is_empty() { "TOOLS".to_string() } else { ns };
    // Recorremos ^NS(nombre,"desc") via la lista ^NS("__names") (coma-separada),
    // que la semilla mantiene. Simple, visible y editable a mano.
    let names_raw = host
        .get(&ns, &[Subscript::String("__names".to_string())])
        .ok()
        .flatten()
        .map(|v| v.as_string())
        .unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for name in names_raw.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let desc = host
            .get(&ns, &[Subscript::String(name.to_string()), Subscript::String("desc".to_string())])
            .ok()
            .flatten()
            .map(|v| v.as_string())
            .unwrap_or_default();
        out.push(format!("{}|{}", name, desc));
    }
    out.join("\n")
}

/// 04-oct-2026: JSON schema (formato OpenAI function) de UNA tool, para el
/// prompt del LLM. `$DEVICE("tool:describe",NOMBRE,[g:NS])` — el 2º argumento
/// opcional permite leer de OTRO namespace (debe coincidir con el `g:NS` que se
/// le pasó a `tool:list`; si no, el catalogo y el schema saldrian de sitios
/// distintos — la familia de bugs "dos listas que creen hablar del mismo sitio").
fn tools_describe(host: &MemoryHost, args: &[Value]) -> String {
    let name = args.first().map(|v| v.as_string()).unwrap_or_default();
    if name.trim().is_empty() {
        return "ERR:falta el nombre de la tool".to_string();
    }
    let ref_arg = args.get(1).map(|v| v.as_string()).unwrap_or_default();
    let ns = ref_arg.strip_prefix("g:").unwrap_or(ref_arg.trim()).trim();
    let ns = if ns.is_empty() { "TOOLS" } else { ns };
    let get = |k: &str| -> String {
        host.get(
            ns,
            &[Subscript::String(name.to_string()), Subscript::String(k.to_string())],
        )
        .ok()
        .flatten()
        .map(|v| v.as_string())
        .unwrap_or_default()
    };
    let desc = get("desc");
    let kind = get("kind");
    let params = get("params");
    let params = if params.trim().is_empty() {
        r#"{"type":"object","properties":{}}"#.to_string()
    } else {
        params
    };
    format!(
        r#"{{"type":"function","function":{{"name":"{}","description":"{} (kind: {})","parameters":{}}}}}"#,
        name, desc.replace('"', "'"), kind, params
    )
}

/// 04-oct-2026: lee un valor de un JSON por RUTA con puntos y [i] para arrays.
/// Devuelve el valor como string (los números/bool se serializan, los objetos/
/// arrays se devuelven como JSON). Cadena vacía si la ruta no existe.
///   $DEVICE("json:get",JSON,"kind")
///   $DEVICE("json:get",JSON,"calls[0].name")
// Bloque de text:ascii para insertar en host.rs junto a los helpers JSON.
// Se escribe como fichero aparte y se inserta por script (el JSON de la tool
// y las comillas anidadas rompen los patches inline).


// Bloque text:normalize CORRECTO (reemplaza la tabla a mano).
// NFKD + eliminacion de marcas combinantes. Resuelve NFC vs NFD, que es el
// problema real: "ó" puede llegar como U+00F3 (NFC) o como o + U+0301 (NFD),
// y una tabla de reemplazo solo atrapa la primera forma.

// text:normalize — NFKD + descarte de no-ASCII + lower opcional.
//
// Equivalencia EXACTA con la referencia Python que usa poli_server.py:
//     unicodedata.normalize("NFKD", s.lower()).encode("ascii","ignore").decode()
//
// Dos pasos distintos, y ambos hacen falta:
//   1. NFKD + quitar marcas combinantes  -> resuelve NFC vs NFD
//      ("ó" puede llegar como U+00F3 o como o + U+0301)
//   2. DESCARTAR lo que no sea ASCII     -> quita ¿¡ «» ß € etc.
//      Ojo: `ß` NO se expande a "ss" con NFKD (no tiene descomposicion
//      canonica), se descarta. Es lo que hace .encode("ascii","ignore"), y
//      coincidir con la referencia importa mas que la elegancia.
//
// La version anterior de esta funcion solo hacia el paso 1 y dejaba
// "¿que tal? ¡bien!" — el test contra Python lo cazo.

use unicode_normalization::UnicodeNormalization;

/// `$DEVICE("text:normalize", S, ["lower"])`
fn text_normalize(args: &[Value]) -> String {
    let s = args.first().map(|v| v.as_string()).unwrap_or_default();
    // El 2o argumento es opcional. Acepta "1"/"true" (lower) y "", "0",
    // "false" (conservar mayusculas). Por defecto conserva: bajar a minusculas
    // es una decision del llamante, no un efecto colateral de normalizar.
    let lower = args
        .get(1)
        .map(|v| {
            let f = v.as_string().to_ascii_lowercase();
            !(f.is_empty() || f == "0" || f == "false")
        })
        .unwrap_or(false);

    let base = if lower { s.to_lowercase() } else { s };

    base.nfkd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .filter(|c| c.is_ascii())
        .collect()
}


fn json_get(args: &[Value]) -> String {
    let raw = args.first().map(|v| v.as_string()).unwrap_or_default();
    let path = args.get(1).map(|v| v.as_string()).unwrap_or_default();
    let j: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let mut cur = &j;
    for seg in path.split('.').filter(|s| !s.is_empty()) {
        // Seg: "campo" o "campo[i]" o "[i]"
        let (name, idx) = parse_seg(seg);
        if !name.is_empty() {
            cur = match cur.get(&name) {
                Some(v) => v,
                None => return String::new(),
            };
        }
        if let Some(i) = idx {
            cur = match cur.get(i) {
                Some(v) => v,
                None => return String::new(),
            };
        }
    }
    match cur {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// "campo[i]" -> ("campo", Some(i)) · "[i]" -> ("", Some(i)) · "campo" -> ("campo", None)
fn parse_seg(seg: &str) -> (String, Option<usize>) {
    if let Some(open) = seg.find('[') {
        let name = seg[..open].to_string();
        let idx = seg[open + 1..].trim_end_matches(']').trim().parse::<usize>().ok();
        (name, idx)
    } else {
        (seg.to_string(), None)
    }
}

/// 04-oct-2026: cuenta los elementos de un array en la ruta dada.
///   $DEVICE("json:count",JSON,"calls")  -> cuantas tools pidio el LLM
fn json_count(args: &[Value]) -> String {
    let raw = args.first().map(|v| v.as_string()).unwrap_or_default();
    let path = args.get(1).map(|v| v.as_string()).unwrap_or_default();
    let j: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return "0".to_string(),
    };
    let mut cur = &j;
    for seg in path.split('.').filter(|s| !s.is_empty()) {
        let (name, idx) = parse_seg(seg);
        if !name.is_empty() {
            cur = match cur.get(&name) {
                Some(v) => v,
                None => return "0".to_string(),
            };
        }
        if let Some(i) = idx {
            cur = match cur.get(i) {
                Some(v) => v,
                None => return "0".to_string(),
            };
        }
    }
    cur.as_array().map(|a| a.len().to_string()).unwrap_or_else(|| "0".to_string())
}

/// 26-dic-2026: `json:set` — pone un campo en un JSON y devuelve el JSON nuevo.
///   $DEVICE("json:set",JSON,"estado_demanda","Activa")   -> JSON con el campo
///   $DEVICE("json:set",JSON,"a.b[2]","x")                -> ruta con puntos/indices
///
/// Lo necesitan los POST de inmo (demanda-estado, cambio-estado): leen el JSON
/// del registro, le cambian un campo y lo reescriben en la PDB. Modificar JSON
/// a mano en M con $P es fragil (comillas, escape); esto lo hace serde.
///
/// El valor se interpreta: "true"/"false" -> bool, "null" -> null, numero -> number,
/// si no -> string. (Asi `estado_demanda` sale "Activa" y un precio sale numero.)
fn json_set(args: &[Value]) -> String {
    let raw = args.first().map(|v| v.as_string()).unwrap_or_default();
    let path = args.get(1).map(|v| v.as_string()).unwrap_or_default();
    let val = args.get(2).map(|v| v.as_string()).unwrap_or_default();
    let mut j: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let segs: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if segs.is_empty() {
        return String::new();
    }
    // valor tipado
    let v: serde_json::Value = if val == "null" {
        serde_json::Value::Null
    } else if val == "true" {
        serde_json::Value::Bool(true)
    } else if val == "false" {
        serde_json::Value::Bool(false)
    } else if let Ok(n) = val.parse::<f64>() {
        serde_json::json!(n)
    } else {
        serde_json::Value::String(val)
    };
    // recorrer hasta el penultimo; el ultimo es la clave/indice a fijar
    let mut cur = &mut j;
    for seg in &segs[..segs.len() - 1] {
        let (name, idx) = parse_seg(seg);
        if !name.is_empty() {
            cur = match cur.get_mut(&name) {
                Some(x) => x,
                None => return String::new(),
            };
        }
        if let Some(i) = idx {
            cur = match cur.get_mut(i) {
                Some(x) => x,
                None => return String::new(),
            };
        }
    }
    let last = segs[segs.len() - 1];
    let (name, idx) = parse_seg(last);
    // El ultimo segmento puede ser "campo" (poner en el objeto) o "campo[i]"/"[i]"
    // (poner en un array). En "campo[i]" hay que ENTRAR en "campo" antes del indice.
    if !name.is_empty() && idx.is_some() {
        if let Some(x) = cur.get_mut(&name) {
            if let Some(i) = idx {
                if let Some(arr) = x.as_array_mut() {
                    if i < arr.len() {
                        arr[i] = v;
                    }
                }
            }
        }
        return serde_json::to_string(&j).unwrap_or_default();
    }
    if !name.is_empty() {
        if let Some(obj) = cur.as_object_mut() {
            obj.insert(name, v);
        }
        return serde_json::to_string(&j).unwrap_or_default();
    }
    if let Some(i) = idx {
        if let Some(arr) = cur.as_array_mut() {
            if i < arr.len() {
                arr[i] = v;
            }
        }
    }
    serde_json::to_string(&j).unwrap_or_default()
}

/// 26-dic-2026: `json:del` — quita un campo de un JSON (lo deja en null).
///   $DEVICE("json:del",JSON,"inactiva_desde")   -> JSON sin ese campo
///
/// Es lo que hace demanda-estado al reactivar: `d.pop('inactiva_desde')`.
fn json_del(args: &[Value]) -> String {
    let raw = args.first().map(|v| v.as_string()).unwrap_or_default();
    let path = args.get(1).map(|v| v.as_string()).unwrap_or_default();
    let mut j: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let segs: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if segs.is_empty() {
        return String::new();
    }
    let mut cur = &mut j;
    for seg in &segs[..segs.len() - 1] {
        let (name, idx) = parse_seg(seg);
        if !name.is_empty() {
            cur = match cur.get_mut(&name) {
                Some(x) => x,
                None => return serde_json::to_string(&j).unwrap_or_default(),
            };
        }
        if let Some(i) = idx {
            cur = match cur.get_mut(i) {
                Some(x) => x,
                None => return serde_json::to_string(&j).unwrap_or_default(),
            };
        }
    }
    let last = segs[segs.len() - 1];
    let (name, idx) = parse_seg(last);
    if !name.is_empty() {
        if let Some(obj) = cur.as_object_mut() {
            obj.remove(&name);
        }
    } else if let Some(i) = idx {
        if let Some(arr) = cur.as_array_mut() {
            if i < arr.len() {
                arr.remove(i);
            }
        }
    }
    serde_json::to_string(&j).unwrap_or_default()
}

/// F6 (14-sep-2026): datos vivos del proceso/sistema para %SS («top» del nodo).
/// Linux: /proc (status/stat/loadavg/meminfo/uptime/fd). Otros S.O.: lo básico (pid).
// Stub fuera de Linux (Windows, para que cargo check compile): vacio.
#[cfg(not(target_os = "linux"))]
pub fn sys_ps() -> String {
    String::new()
}

#[cfg(not(target_os = "linux"))]
pub fn sys_ps_top(_n: usize) -> String {
    String::new()
}

/// Lista de procesos del SISTEMA (para el %SS). Mismo espiritu que sys_top():
/// leer /proc directo, sin dependencias. Una linea por proceso:
///     pid|comm|rss_kb|estado|cpu_ticks
/// Ordenada como la saca /proc (por pid). Si no hay permisos en algun /proc/N,
/// se salta ese proceso (no falla).
#[cfg(target_os = "linux")]
pub fn sys_ps() -> String {
    let mut out: Vec<String> = Vec::new();
    let rd = match std::fs::read_dir("/proc") {
        Ok(r) => r,
        Err(_) => return String::new(),
    };
    for e in rd.flatten() {
        let nombre = e.file_name().to_string_lossy().to_string();
        if !nombre.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let base = format!("/proc/{nombre}");
        let comm = std::fs::read_to_string(format!("{base}/comm"))
            .map(|x| x.trim().to_string())
            .unwrap_or_default();
        if comm.is_empty() {
            continue;
        }
        // memoria residente (de status: VmRSS) - mas fiable que statm
        let mut rss = String::new();
        let mut estado = String::new();
        if let Ok(st) = std::fs::read_to_string(format!("{base}/status")) {
            for l in st.lines() {
                if let Some(v) = l.strip_prefix("VmRSS:") {
                    rss = v.split_whitespace().next().unwrap_or("").to_string();
                } else if let Some(v) = l.strip_prefix("State:") {
                    estado = v.trim().split_whitespace().next().unwrap_or("").to_string();
                }
            }
        }
        // cpu (utime+stime) de stat
        let mut ticks = String::new();
        if let Ok(stat) = std::fs::read_to_string(format!("{base}/stat")) {
            if let Some((_, tras)) = stat.rsplit_once(')') {
                let f: Vec<&str> = tras.split_whitespace().collect();
                if f.len() > 13 {
                    let ut: u64 = f[11].parse().unwrap_or(0);
                    let st_: u64 = f[12].parse().unwrap_or(0);
                    ticks = (ut + st_).to_string();
                }
            }
        }
        out.push(format!("{nombre}|{comm}|{rss}|{estado}|{ticks}"));
    }
    out.join("\n")
}

/// Igual que sys_ps() pero devuelve solo los N procesos que MAS memoria usan,
/// que es lo que se quiere ver en un top.
#[cfg(target_os = "linux")]
pub fn sys_ps_top(n: usize) -> String {
    let todo = sys_ps();
    let mut v: Vec<(u64, String)> = todo
        .lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split('|').collect();
            if p.len() < 3 {
                return None;
            }
            let mem: u64 = p[2].parse().unwrap_or(0);
            Some((mem, l.to_string()))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.truncate(n);
    v.into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n")
}

// ── Windows: muestreo del sistema para $DEVICE("sys:top") ────────────────────
// Rama `windows` (dic-2026). En Windows no existen /proc, /proc/uptime ni
// statvfs, así que el contrato de claves se cumple con las APIs nativas:
//   Kernel32: GetProcessTimes · K32GetProcessMemoryInfo · GetProcessHandleCount
//             CreateToolhelp32Snapshot/Thread32First/Next · GlobalMemoryStatusEx
//             GetDiskFreeSpaceExW
// Sin crates nuevas: `extern "system"` a pelo, el mismo patrón que ya usa
// mvm-nas::peak_rss_mb.
//
// Honestidad del dato (lo que NO se finge):
//   · load1/load5/load15 → NO se emiten. Windows no tiene load average; una
//     cola de CPU instantánea no es lo mismo y ponerla ahí sería mentir en %SS.
//   · fds → GetProcessHandleCount: handles del proceso, el equivalente real.
//   · uptime_s → uptime DEL PROCESO, igual que en Linux (no de la máquina).
#[cfg(windows)]
mod win_sys {
    use std::ffi::c_void;

    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    impl FileTime {
        fn as_u64(&self) -> u64 {
            ((self.high as u64) << 32) | self.low as u64
        }
    }

    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[repr(C)]
    struct ThreadEntry32 {
        size: u32,
        usage: u32,
        thread_id: u32,
        owner_process_id: u32,
        base_pri: i32,
        delta_pri: i32,
        flags: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentProcessId() -> u32;
        fn GetProcessTimes(
            handle: *mut c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn GetSystemTimeAsFileTime(out: *mut FileTime);
        fn GetTickCount64() -> u64;
        fn K32GetProcessMemoryInfo(
            handle: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
        fn GetProcessHandleCount(handle: *mut c_void, count: *mut u32) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> *mut c_void;
        fn Thread32First(snapshot: *mut c_void, entry: *mut ThreadEntry32) -> i32;
        fn Thread32Next(snapshot: *mut c_void, entry: *mut ThreadEntry32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
        fn GetDiskFreeSpaceExW(
            dir: *const u16,
            free_to_caller: *mut u64,
            total: *mut u64,
            total_free: *mut u64,
        ) -> i32;
    }

    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;

    /// Hilos del proceso actual vía Toolhelp (kernel32). None si la API falla:
    /// devolver 0 sería afirmar que el proceso no tiene hilos.
    fn thread_count() -> Option<u32> {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snap.is_null() || snap as isize == -1 {
                return None;
            }
            let me = GetCurrentProcessId();
            let mut e: ThreadEntry32 = std::mem::zeroed();
            e.size = std::mem::size_of::<ThreadEntry32>() as u32;
            let mut n = 0u32;
            let mut ok = Thread32First(snap, &mut e);
            while ok != 0 {
                if e.owner_process_id == me {
                    n += 1;
                }
                ok = Thread32Next(snap, &mut e);
            }
            CloseHandle(snap);
            Some(n)
        }
    }

    /// Base para medir disco: LUMEN_DISK_PATH si está, si no el cwd del nodo.
    fn disk_root() -> std::path::PathBuf {
        match std::env::var("LUMEN_DISK_PATH") {
            Ok(p) if !p.trim().is_empty() => std::path::PathBuf::from(p),
            _ => std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
        }
    }

    pub fn sample() -> String {
        let mut s = String::new();
        unsafe {
            let h = GetCurrentProcess();

            // --- proceso: CPU, uptime propio ---
            let mut cre: FileTime = std::mem::zeroed();
            let mut exi: FileTime = std::mem::zeroed();
            let mut ker: FileTime = std::mem::zeroed();
            let mut usr: FileTime = std::mem::zeroed();
            if GetProcessTimes(h, &mut cre, &mut exi, &mut ker, &mut usr) != 0 {
                // FILETIME va en unidades de 100 ns
                let cpu_100ns = ker.as_u64().saturating_add(usr.as_u64());
                // ticks de 10 ms: la misma unidad que /proc/self/stat en Linux
                s.push_str(&format!(";cpu_ticks={}", cpu_100ns / 100_000));
                let mut now: FileTime = std::mem::zeroed();
                GetSystemTimeAsFileTime(&mut now);
                let up_100ns = now.as_u64().saturating_sub(cre.as_u64());
                // Se emite SIEMPRE, aunque sea 0: un proceso recién lanzado tiene
                // uptime 0 s, y eso es un dato — no un «n/d».
                s.push_str(&format!(";uptime_s={}", up_100ns / 10_000_000));
                if up_100ns > 0 {
                    let pct = (cpu_100ns as f64 / up_100ns as f64) * 100.0;
                    s.push_str(&format!(";cpu_pct={pct:.1}"));
                }
            }

            // Uptime de la MÁQUINA, misma clave que en Linux (/proc/uptime).
            let boot_ms = GetTickCount64();
            if boot_ms > 0 {
                s.push_str(&format!(";boot_s={}", boot_ms / 1000));
            }

            // --- memoria del proceso: RSS actual y pico ---
            let mut pmc: ProcessMemoryCounters = std::mem::zeroed();
            pmc.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
            if K32GetProcessMemoryInfo(h, &mut pmc, pmc.cb) != 0 {
                s.push_str(&format!(";rss_kb={}", pmc.working_set_size / 1024));
                s.push_str(&format!(";hwm_kb={}", pmc.peak_working_set_size / 1024));
            }

            if let Some(t) = thread_count() {
                s.push_str(&format!(";threads={t}"));
            }

            let mut handles = 0u32;
            if GetProcessHandleCount(h, &mut handles) != 0 {
                s.push_str(&format!(";fds={handles}"));
            }

            // --- sistema: RAM física ---
            let mut ms: MemoryStatusEx = std::mem::zeroed();
            ms.length = std::mem::size_of::<MemoryStatusEx>() as u32;
            if GlobalMemoryStatusEx(&mut ms) != 0 {
                s.push_str(&format!(";mem_total_kb={}", ms.total_phys / 1024));
                s.push_str(&format!(";mem_avail_kb={}", ms.avail_phys / 1024));
            }
            // load1/load5/load15: no existen en Windows — se omiten, no se finge.

            // --- disco ---
            let root = disk_root();
            let wide: Vec<u16> = root
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let mut free_caller = 0u64;
            let mut total = 0u64;
            let mut total_free = 0u64;
            if GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_caller, &mut total, &mut total_free) != 0
                && total > 0
            {
                let total_mb = total / 1_048_576;
                let free_mb = free_caller / 1_048_576;
                let used_pct = 100u64.saturating_mul(total.saturating_sub(total_free)) / total;
                let shown = root.to_string_lossy();
                s.push_str(&format!(
                    ";disk_path={shown};disk_total_mb={total_mb};disk_free_mb={free_mb};disk_used_pct={used_pct}"
                ));
            }
        }
        s
    }
}

/// Top del nodo. En wasm32 no hay procesos ni /proc: se devuelve un conjunto
/// vacío en vez de llamar a `std::process::id()` (que en wasm PANIQUEA y rompe
/// el módulo JS con "unreachable").
#[cfg(target_arch = "wasm32")]
pub fn sys_top() -> String {
    "pid=0;uptime_s=0;rss_kb=0;note=no proc in wasm".to_string()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn sys_top() -> String {
    #[allow(unused_mut)]
    let mut s = format!("pid={}", std::process::id());
    #[cfg(target_os = "linux")]
    {
        fn campo(texto: &str, clave: &str) -> String {
            texto
                .lines()
                .find(|l| l.starts_with(clave))
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or_default()
                .to_string()
        }
        if let Ok(st) = std::fs::read_to_string("/proc/self/status") {
            let rss = campo(&st, "VmRSS:");
            let hwm = campo(&st, "VmHWM:");
            let thr = campo(&st, "Threads:");
            if !rss.is_empty() {
                s.push_str(&format!(";rss_kb={rss}"));
            }
            if !hwm.is_empty() {
                s.push_str(&format!(";hwm_kb={hwm}"));
            }
            if !thr.is_empty() {
                s.push_str(&format!(";threads={thr}"));
            }
        }
        if let Ok(stat) = std::fs::read_to_string("/proc/self/stat") {
            if let Some((_, tras)) = stat.rsplit_once(')') {
                let f: Vec<&str> = tras.split_whitespace().collect();
                if f.len() > 20 {
                    let ut: u64 = f[11].parse().unwrap_or(0);
                    let st_: u64 = f[12].parse().unwrap_or(0);
                    let inicio: u64 = f[19].parse().unwrap_or(0);
                    let ticks = ut + st_;
                    s.push_str(&format!(";cpu_ticks={ticks}"));
                    if let Ok(up) = std::fs::read_to_string("/proc/uptime") {
                        if let Some(sys_up) =
                            up.split_whitespace().next().and_then(|x| x.parse::<f64>().ok())
                        {
                            let proc_up = sys_up - (inicio as f64 / 100.0);
                            if proc_up > 0.5 {
                                s.push_str(&format!(";uptime_s={}", proc_up as u64));
                                let pct = (ticks as f64 / 100.0) / proc_up * 100.0;
                                s.push_str(&format!(";cpu_pct={pct:.1}"));
                            }
                        }
                    }
                }
            }
        }
        // Uptime de la MÁQUINA (no del proceso): es lo que hace honesto el
        // `arranque` de ^SYSINFO — HORA − arranque = tiempo encendida.
        if let Ok(up) = std::fs::read_to_string("/proc/uptime") {
            if let Some(secs) = up.split_whitespace().next().and_then(|x| x.parse::<f64>().ok()) {
                s.push_str(&format!(";boot_s={}", secs as u64));
            }
        }
        if let Ok(ld) = std::fs::read_to_string("/proc/loadavg") {
            let p: Vec<&str> = ld.split_whitespace().collect();
            if p.len() >= 3 {
                s.push_str(&format!(";load1={};load5={};load15={}", p[0], p[1], p[2]));
            }
        }
        if let Ok(mi) = std::fs::read_to_string("/proc/meminfo") {
            let tot = campo(&mi, "MemTotal:");
            let mut av = campo(&mi, "MemAvailable:");
            if av.is_empty() {
                // kernels viejos (DSM 3.10) sin MemAvailable → MemFree
                av = campo(&mi, "MemFree:");
            }
            if !tot.is_empty() {
                s.push_str(&format!(";mem_total_kb={tot}"));
            }
            if !av.is_empty() {
                s.push_str(&format!(";mem_avail_kb={av}"));
            }
        }
        if let Ok(rd) = std::fs::read_dir("/proc/self/fd") {
            s.push_str(&format!(";fds={}", rd.count()));
        }
        {
            // NAS (22-sep-2026): disco vía statvfs — /volume1 en DSM, "/" como fallback.
            use std::ffi::CString;
            let path = if std::path::Path::new("/volume1").exists() { "/volume1" } else { "/" };
            if let Ok(cp) = CString::new(path) {
                let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
                if unsafe { libc::statvfs(cp.as_ptr(), &mut st) } == 0 {
                    let fb = st.f_blocks as u64;
                    if fb > 0 {
                        let fr = st.f_frsize as u64;
                        let total_mb = fb.saturating_mul(fr) / 1048576;
                        let free_mb = (st.f_bavail as u64).saturating_mul(fr) / 1048576;
                        let used_pct = 100u64.saturating_mul(fb.saturating_sub(st.f_bfree as u64)) / fb;
                        s.push_str(&format!(";disk_path={path};disk_total_mb={total_mb};disk_free_mb={free_mb};disk_used_pct={used_pct}"));
                    }
                }
            }
        }
    }
    // Windows (rama `windows`): mismas claves, APIs nativas. Ver `win_sys`.
    #[cfg(windows)]
    {
        s.push_str(&win_sys::sample());
    }
    s
}

/// Device HTTP COMPLETO (F1 2026-08-17 — acceso Internet MVM, sin deuda técnica):
/// GET/HEAD/POST/PUT/DELETE con headers, timeout, User-Agent por defecto y límite de
/// respuesta. Contrato JSON estructurado {status, ok, body, truncated} SIEMPRE.
///   get/head:        (url, [headers_json], [timeout_s])
///   post/put/delete: (url, body, [headers_json], [timeout_s])
#[cfg(feature = "minreq")]
// ── SSRF guard para el device HTTP (2026-08-18, revisión gabinete) ──
// Bloquea hosts locales/privados ANTES de conectar: localhost, IPs literales
// privadas/loopback/link-local/unspecified, y hostnames que resuelvan (todas
// sus IPs) a rangos internos. minreq no sigue redirecciones automáticas, así
// que el guard en la URL inicial cubre el caso base; un redirect manual
// pasaría de nuevo por este guard en cada llamada.
fn is_private_ip(ip: &std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_unspecified()
        }
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
    }
}

#[cfg(feature = "minreq")]
fn ssrf_guard(url: &str) -> Result<(), String> {
    // Extraer host: scheme://[userinfo@]host[:port]/path?query#frag
    let after_scheme = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host_port = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host = host_port.rsplit_once('@').map(|(_, h)| h).unwrap_or(host_port);
    let host = host.split(':').next().unwrap_or(host);
    let host = host.trim_matches(['[', ']']);
    if host.is_empty() {
        return Err("HTTP: host vacío".to_string());
    }
    // Allowlist explícita: LUMEN_HTTP_ALLOW="host1,host2" permite esos hosts
    // aunque sean locales/privados (caso legítimo: la MVM llamando a SU propio
    // poli_server vía 127.0.0.1 — rutinas LLMFREE/FIXER). Solo si se configura.
    if let Ok(allow_raw) = std::env::var("LUMEN_HTTP_ALLOW") {
        let lower_host = host.to_lowercase();
        for allowed in allow_raw.split(',').map(|s| s.trim().to_lowercase()) {
            if !allowed.is_empty() && allowed == lower_host {
                return Ok(());
            }
        }
    }
    let lower = host.to_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") {
        return Err(format!("HTTP: SSRF bloqueado: host local {host}"));
    }
    // IP literal?
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if is_private_ip(&ip) {
            return Err(format!("HTTP: SSRF bloqueado: IP privada {host}"));
        }
        return Ok(());
    }
    // Hostname: resolver y comprobar TODAS las IPs (DNS -> IP interna queda bloqueado)
    // 14-sep-2026: retry — los hipos DNS esporádicos de la LAN (~1/N «Try again»)
    // abortaban el fetch justo aquí (medido: T08CADENA en la NAS).
    let mut addrs: Option<Vec<std::net::SocketAddr>> = None;
    let mut last_err = String::new();
    for attempt in 1..=3u64 {
        match std::net::ToSocketAddrs::to_socket_addrs(&(host, 443)) {
            Ok(a) => {
                addrs = Some(a.collect());
                break;
            }
            Err(e) => {
                last_err = format!("HTTP: resolución DNS de {host} falló: {e}");
                if attempt < 3 {
                    std::thread::sleep(std::time::Duration::from_millis(250 * attempt));
                }
            }
        }
    }
    let addrs = addrs.ok_or(last_err)?;
    for addr in addrs {
        if is_private_ip(&addr.ip()) {
            return Err(format!(
                "HTTP: SSRF bloqueado: {host} resuelve a IP interna {}",
                addr.ip()
            ));
        }
    }
    Ok(())
}

#[cfg(feature = "minreq")]
// ── WEB device (23-nov-2026) ────────────────────────────────────────────────
//
// $DEVICE("web:fetch", url) -> texto limpio de la pagina.
//
// Dos implementaciones, una por entorno. El contrato es el mismo: devuelve
// texto listo para meter en un prompt, o un error claro.

/// Nodo: usa http:get (minreq) y limpia el resultado.
#[cfg(all(feature = "minreq", not(feature = "wasm")))]
fn web_fetch(url: &str) -> Result<Value, String> {
    // http:get devuelve {"status":N,"body":"..."} — se extrae el body.
    let raw = http_full_request("get", &[Value::cadena(url.to_string())])?;
    let s = raw.as_string();
    let cuerpo = extraer_body(&s).unwrap_or(s);
    Ok(Value::cadena(limpiar_web(&cuerpo, url)))
}

/// WASM: no hay red en el motor. Devuelve un error EXPLICITO para que la
/// rutina M pueda degradar; el consumidor del navegador es quien resuelve
/// esto via /api/fetch antes de ejecutar, o el agente lo dice.
#[cfg(feature = "wasm")]
fn web_fetch(_url: &str) -> Result<Value, String> {
    Err("web:fetch no disponible dentro del motor WASM: \
         en el navegador lo resuelve el host (POST /api/fetch). \
         En el nodo usa http:get."
        .to_string())
}

#[cfg(all(not(feature = "minreq"), not(feature = "wasm")))]
fn web_fetch(_url: &str) -> Result<Value, String> {
    Err("web:fetch requiere la feature `minreq` (build sin ella)".to_string())
}

/// Saca el campo "body" del JSON que devuelve http:get.
fn extraer_body(respuesta: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(respuesta).ok()?;
    v.get("body")?.as_str().map(|s| s.to_string())
}

/// Deja el texto presentable para un LLM:
///  - si es JSON (API de GitHub), se queda tal cual;
///  - si es HTML, se quitan scripts/estilos/etiquetas y se juntan espacios.
fn limpiar_web(texto: &str, url: &str) -> String {
    let t = texto.trim();
    // Deteccion de HTML: NO basta con buscar "<!doctype" o "<html" al
    // principio. Un README de GitHub empieza por `<p align="center">` y se
    // colaba como texto plano (los <p> llegaban al modelo).
    // Criterio: empieza por '<' Y hay al menos 3 etiquetas '<...>' en los
    // primeros 400 caracteres. El JSON de la API empieza por '{' y nunca
    // entra; un texto normal tampoco.
    let cabecera: String = t.chars().take(400).collect();
    let empieza_etiqueta = t.starts_with('<');
    let etiquetas = cabecera.matches('<').count();
    let es_html = empieza_etiqueta && etiquetas >= 3;
    if !es_html {
        return acotar(t, url);
    }
    let mut out = String::with_capacity(t.len() / 2);
    let mut dentro = false;
    let mut saltar = 0u8; // 1 = script, 2 = style
    let bytes: Vec<char> = t.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if !dentro && bytes[i] == '<' {
            // ¿empieza script o style?
            let resto: String = bytes[i..(i + 7).min(bytes.len())].iter().collect();
            let r = resto.to_ascii_lowercase();
            if r.starts_with("<script") { saltar = 1; }
            if r.starts_with("<style") { saltar = 2; }
            dentro = true;
            i += 1;
            continue;
        }
        if dentro {
            if bytes[i] == '>' {
                dentro = false;
                out.push(' ');
            }
            i += 1;
            continue;
        }
        if saltar > 0 {
            let resto: String = bytes[i..(i + 9).min(bytes.len())].iter().collect();
            let r = resto.to_ascii_lowercase();
            if (saltar == 1 && r.starts_with("</script")) || (saltar == 2 && r.starts_with("</style")) {
                saltar = 0;
            }
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    let limpio = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"");
    // espacios repetidos -> uno (con $CHAR para no romper el parser no aplica:
    // esto es Rust, pero se deja igual de simple)
    let mut final_s = String::with_capacity(limpio.len());
    let mut esp = false;
    for c in limpio.chars() {
        if c.is_whitespace() {
            if !esp { final_s.push(if c == '\n' { '\n' } else { ' ' }); esp = true; }
        } else {
            final_s.push(c);
            esp = false;
        }
    }
    acotar(final_s.trim(), url)
}

/// Tope de texto: lo que se le pasa a un LLM no puede ser una novela.
fn acotar(t: &str, url: &str) -> String {
    const MAX: usize = 12000;
    if t.chars().count() <= MAX {
        return t.to_string();
    }
    let recortado: String = t.chars().take(MAX).collect();
    format!("{recortado}\n\n[...recortado a {MAX} caracteres de {url}]")
}


// ── SEARCH device (2026-09-04): $DEVICE("search:web", query, [n], [include_answer]) ──
// Búsqueda web vía endpoint estilo Tavily (POST + Authorization: Bearer).
// Config por env del proceso (NUNCA en el repo): LUMEN_SEARCH_API_KEY (obligatoria),
// LUMEN_SEARCH_URL (default: https://api.tavily.com/search) → permite conectar
// cualquier fuente compatible (Tom /v1/search, otra API, etc.) cambiando la URL.
// Contrato (idéntico a Tom /v1/search):
//   $DEVICE("search:web", ...)   → {"ok":true,"count":N,"results":[{"title","url","content","score"}],"answer":?}
//   $DEVICE("search:text", ...)  → texto legible listo para personalidades:
//                                    "1. Titulo\n   URL\n   snippet..." ("ERROR: ..." si falla)
fn search_web_common(args: &[Value], as_text: bool) -> Result<Value, String> {
    let query = args.first().map(|v| v.as_string()).unwrap_or_default().trim().to_string();
    if query.is_empty() {
        return Err("SEARCH: query requerida".to_string());
    }
    let n = args
        .get(1)
        .map(|v| v.as_string().parse::<usize>().unwrap_or(5))
        .unwrap_or(5)
        .clamp(1, 10);
    let include_answer = args
        .get(2)
        .map(|v| {
            let s = v.as_string();
            s == "1" || s.eq_ignore_ascii_case("true")
        })
        .unwrap_or(false);
    let key = std::env::var("LUMEN_SEARCH_API_KEY").unwrap_or_default();
    if key.is_empty() {
        return Err("SEARCH: LUMEN_SEARCH_API_KEY no configurada (env del proceso)".to_string());
    }
    let url = std::env::var("LUMEN_SEARCH_URL")
        .unwrap_or_else(|_| "https://api.tavily.com/search".to_string());
    let body_obj = serde_json::json!({
        "query": query,
        "max_results": n,
        "search_depth": "basic",
        "topic": "general",
        "include_answer": include_answer,
        "include_raw_content": false,
    });
    let headers = serde_json::json!({
        "Authorization": format!("Bearer {}", key),
        "Content-Type": "application/json",
    });
    let call_args = vec![
        Value::cadena(url),
        Value::cadena(body_obj.to_string()),
        Value::cadena(headers.to_string()),
        Value::cadena("20".to_string()),
    ];
    let resp = http_full_request("post", &call_args)?;
    let parsed: serde_json::Value = serde_json::from_str(&resp.as_string())
        .map_err(|e| format!("SEARCH: respuesta device inválida: {e}"))?;
    let status = parsed.get("status").and_then(|v| v.as_i64()).unwrap_or(0);
    let body_str = parsed.get("body").and_then(|v| v.as_str()).unwrap_or("");
    if status != 200 {
        let err = if body_str.is_empty() {
            format!("HTTP {status}")
        } else {
            let short: String = body_str.chars().take(300).collect();
            format!("HTTP {status}: {short}")
        };
        let json_err = serde_json::json!({"ok": false, "error": err}).to_string();
        return Ok(Value::cadena(if as_text {
            format!("ERROR: SEARCH {err}")
        } else {
            json_err
        }));
    }
    let tav: serde_json::Value = serde_json::from_str(body_str)
        .map_err(|e| format!("SEARCH: body del endpoint inválido: {e}"))?;
    let results: Vec<serde_json::Value> = tav
        .get("results")
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .map(|r| {
                    serde_json::json!({
                        "title": r.get("title").and_then(|v| v.as_str()).unwrap_or(""),
                        "url": r.get("url").and_then(|v| v.as_str()).unwrap_or(""),
                        "content": r.get("content").and_then(|v| v.as_str()).unwrap_or("").chars().take(2000).collect::<String>(),
                        "score": r.get("score").and_then(|v| v.as_f64()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if as_text {
        let mut out = String::new();
        for (i, r) in results.iter().enumerate() {
            let title = r.get("title").and_then(|v| v.as_str()).unwrap_or("");
            let url = r.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let content: String = r
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .chars()
                .take(300)
                .collect();
            out.push_str(&format!("{}. {}\n   {}\n   {}\n", i + 1, title, url, content.trim()));
        }
        if out.is_empty() {
            out = "Sin resultados para la búsqueda.".to_string();
        }
        return Ok(Value::cadena(out));
    }
    Ok(Value::cadena(
        serde_json::json!({
            "ok": true,
            "count": results.len(),
            "results": results,
            "answer": tav.get("answer").and_then(|v| v.as_str()),
        })
        .to_string(),
    ))
}

#[cfg(feature = "minreq")]
fn search_web(args: &[Value]) -> Result<Value, String> {
    search_web_common(args, false)
}

#[cfg(feature = "minreq")]
fn search_web_text(args: &[Value]) -> Result<Value, String> {
    search_web_common(args, true)
}

/// 14-sep-2026 — Retry de minreq ante fallos ESPORÁDICOS de resolución DNS de la
/// NAS (musl + kernel 3.2: «Try again»/EAI_AGAIN ~1 de cada N lookups; medido
/// con la sonda dnsprobe: un fallo aislado y el MISMO lookup 20 ms después OK).
/// Reconstruye la request (el builder es FnMut) y reintenta SOLO errores de
/// lookup/conexión — los errores HTTP no se reintentan.
/// Nº de intentos del ÚLTIMO `minreq_send_retry` (1 = salió a la primera). Se publica
/// aquí en vez de cambiar la firma: la función tiene 7 llamadores y sólo el camino LLM
/// necesita el dato para el desglose de latencia (26-sep-2026).
static ULTIMO_SEND_INTENTOS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// TTFT del último `llm_call_stream_json`: ms desde el envío hasta el PRIMER delta de
/// texto (0 si no llegó ninguno). Fuera por la firma, igual que los intentos.
static ULTIMO_TTFT_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// TTFT (ms) del último streaming: tiempo hasta el primer trozo de texto.
pub fn ultimo_ttft_ms() -> u64 {
    ULTIMO_TTFT_MS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Intentos del último envío HTTP (para el desglose de latencia del gateway).
pub fn ultimo_send_intentos() -> u64 {
    ULTIMO_SEND_INTENTOS.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(feature = "minreq")]
fn minreq_send_retry<F>(mut build: F) -> Result<minreq::Response, minreq::Error>
where
    F: FnMut() -> minreq::Request,
{
    let mut last: Option<minreq::Error> = None;
    for attempt in 1..=3u64 {
        match build().send() {
            Ok(r) => {
                ULTIMO_SEND_INTENTOS.store(attempt, std::sync::atomic::Ordering::Relaxed);
                return Ok(r);
            }
            Err(e) => {
                let msg = format!("{e}");
                let retryable = msg.contains("lookup")
                    || msg.contains("Try again")
                    || msg.contains("efused")
                    || msg.contains("eset");
                if attempt < 3 && retryable {
                    std::thread::sleep(std::time::Duration::from_millis(250 * attempt));
                    last = Some(e);
                    continue;
                }
                ULTIMO_SEND_INTENTOS.store(attempt, std::sync::atomic::Ordering::Relaxed);
                return Err(e);
            }
        }
    }
    Err(last.expect("retry loop: last error"))
}

#[cfg(feature = "minreq")]
fn http_full_request(action: &str, args: &[Value]) -> Result<Value, String> {
    const MAX_BODY: usize = 200 * 1024;
    let url = args.first().map(|v| v.as_string()).unwrap_or_default();
    if url.trim().is_empty() {
        return Err("HTTP: url requerida".to_string());
    }
    // SSRF guard (revisión gabinete 2026-08-18): bloquear hosts locales/privados
    // ANTES de conectar. Resuelve el hostname y comprueba TODAS las IPs
    // (protege contra DNS que resuelva a IP interna).
    if let Err(e) = ssrf_guard(&url) {
        return Err(e);
    }
    let has_body = matches!(action, "post" | "put" | "delete");
    let body = if has_body {
        args.get(1).map(|v| v.as_string()).unwrap_or_default()
    } else {
        String::new()
    };
    let headers_json = if has_body {
        args.get(2).map(|v| v.as_string()).unwrap_or_default()
    } else {
        args.get(1).map(|v| v.as_string()).unwrap_or_default()
    };
    let timeout_raw = if has_body {
        args.get(3).map(|v| v.as_string()).unwrap_or_default()
    } else {
        args.get(2).map(|v| v.as_string()).unwrap_or_default()
    };
    let timeout_s: u64 = timeout_raw.trim().parse().unwrap_or(30).clamp(1, 300);

    let mut headers: Vec<(String, String)> = Vec::new();
    if !headers_json.trim().is_empty() {
        let parsed: serde_json::Value = serde_json::from_str(&headers_json)
            .map_err(|e| format!("HTTP: headers_json inválido: {e}"))?;
        if let Some(obj) = parsed.as_object() {
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    headers.push((k.clone(), s.to_string()));
                } else {
                    headers.push((k.clone(), v.to_string()));
                }
            }
        }
    }
    // Defaults solo si el usuario no los pasa (evita duplicados y WAF 403 por UA de bot)
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("user-agent")) {
        headers.push((
            "User-Agent".to_string(),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36".to_string(),
        ));
    }
    if has_body && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
        headers.push(("Content-Type".to_string(), "application/json".to_string()));
    }

    let build = || {
        let mut req = match action {
            "get" => minreq::get(&url),
            "head" => minreq::head(&url),
            "post" => minreq::post(&url),
            "put" => minreq::put(&url),
            "delete" => minreq::delete(&url),
            _ => minreq::get(&url),
        }
        .with_timeout(timeout_s);
        for (k, v) in &headers {
            req = req.with_header(k.as_str(), v.as_str());
        }
        if has_body {
            req = req.with_body(body.clone());
        }
        req
    };
    if !matches!(action, "get" | "head" | "post" | "put" | "delete") {
        return Err(format!("HTTP: método no soportado: {action}"));
    }

    let resp = minreq_send_retry(build).map_err(|e| format!("HTTP {action} error: {e}"))?;
    let status = resp.status_code;
    let bytes = resp.as_bytes();
    let truncated = bytes.len() > MAX_BODY;
    let body_out = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_BODY)]).to_string();
    let out = serde_json::json!({
        "status": status,
        "ok": status >= 200 && status < 300,
        "body": body_out,
        "truncated": truncated,
    });
    Ok(Value::cadena(out.to_string()))
}

/// Stub sin `minreq`: builds nativos mínimos (NAS/edge) sin HTTP compilan igual;
/// el device responde con error claro en vez de romper la compilación.
#[cfg(not(feature = "minreq"))]
fn http_full_request(_action: &str, _args: &[Value]) -> Result<Value, String> {
    Err("HTTP device no disponible en este build (feature minreq off)".to_string())
}

/// MCP JSON-RPC 2.0 request (transporte HTTP, estilo streamable POST).
/// Devuelve SIEMPRE {"ok":true,"result":...} | {"ok":false,"error":"..."}.
/// Sin ssrf_guard a proposito: los servidores MCP viven registrados en
/// ^SYS("MCP",<server>,url) de la PDB — vecindario de confianza del ambito
/// (mismo principio que el device agent), no URLs arbitrarias del M.
#[cfg(feature = "minreq")]
fn mcp_http_request(
    url: &str,
    method: &str,
    params: &serde_json::Value,
    hmac_key: &str,
    auth: &str,
    extra: &[(String, String)],
) -> Result<Value, String> {
    const MAX_BODY: usize = 300 * 1024;
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": params,
        "id": 1,
    }).to_string();
    let mut req = minreq::post(url)
        .with_timeout(20)
        .with_header("Content-Type", "application/json")
        .with_header("Accept", "application/json, text/event-stream")
        .with_body(body.clone());
    for (k, v) in extra {
        req = req.with_header(k.as_str(), v.as_str());
    }
    if !auth.is_empty() {
        req = req.with_header("Authorization", auth);
    }
    if !hmac_key.is_empty() {
        // Firma del ecosistema: HMAC-SHA256(ts + body + secret) en hex
        // (mismo esquema que el device agent edge y mcp_bridge.py).
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .to_string();
        let sig = hmac_sha256(hmac_key, &format!("{ts}{body}{hmac_key}"));
        req = req.with_header("X-DDP-HMAC", &sig);
        req = req.with_header("X-DDP-Timestamp", &ts);
    }
    let resp = req.send().map_err(|e| format!("MCP {method} error: {e}"))?;
    let status = resp.status_code;
    let bytes = resp.as_bytes();
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_BODY)]).to_string();
    let parsed: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => {
            return Ok(Value::cadena(serde_json::json!({
                "ok": status >= 200 && status < 300,
                "error": format!("respuesta no JSON-RPC (status {status})"),
                "raw": text,
            }).to_string()));
        }
    };
    if let Some(err) = parsed.get("error") {
        return Ok(Value::cadena(serde_json::json!({"ok": false, "error": err}).to_string()));
    }
    Ok(Value::cadena(serde_json::json!({"ok": true, "result": parsed.get("result")}).to_string()))
}

/// Stub sin `minreq` (misma razón que `http_full_request`): el device MCP
/// solo existe con transporte HTTP; sin la feature, error claro.
#[cfg(not(feature = "minreq"))]
fn mcp_http_request(
    _url: &str,
    _method: &str,
    _params: &serde_json::Value,
    _hmac_key: &str,
    _auth: &str,
    _extra: &[(String, String)],
) -> Result<Value, String> {
    Err("MCP device no disponible en este build (feature minreq off)".to_string())
}

/// Lee `^CONFIG("ddp_peer")` + `^CONFIG("ddp_hmac_key")` + la IDENTIDAD del nodo.
///
/// La identidad (opcion B) sale de `^CONFIG("nodo_id")`; si no esta, de
/// `^SYS("NODO")` — que el init fija al arrancar desde el DMI de la maquina
/// (Asus 1005HA, Acer TravelMate 4000...). Se sanea para que valga como cabecera.
fn ddp_cfg(host: &MemoryHost) -> Result<(String, String, String), String> {
    let peer = match host.get("CONFIG", &[Subscript::String("ddp_peer".to_string())]) {
        Ok(Some(v)) => v.as_string(),
        _ => String::new(),
    };
    if peer.is_empty() {
        return Err(
            "DDP: configura ^CONFIG(\"ddp_peer\") (ej: S ^CONFIG(\"ddp_peer\")=\"http://TU-HUB:8081\")"
                .to_string(),
        );
    }
    let key = match host.get("CONFIG", &[Subscript::String("ddp_hmac_key".to_string())]) {
        Ok(Some(v)) => v.as_string(),
        _ => String::new(),
    };
    let crudo = match host.get("CONFIG", &[Subscript::String("nodo_id".to_string())]) {
        Ok(Some(v)) if !v.as_string().trim().is_empty() => v.as_string(),
        _ => match host.get("SYS", &[Subscript::String("NODO".to_string())]) {
            Ok(Some(v)) => v.as_string(),
            _ => String::new(),
        },
    };
    // saneado: letras/numeros/._- y todo lo demas a un guion (vale como cabecera)
    let mut nodo = String::new();
    let mut guion = false;
    for c in crudo.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
            nodo.push(c);
            guion = false;
        } else if !guion {
            nodo.push('-');
            guion = true;
        }
    }
    let nodo = nodo.trim_matches('-').to_string();
    Ok((peer, key, nodo))
}

/// Texto canónico de un subscript para JSON de DDP.
impl MemoryHost {
    /// Migra las claves cuyo subíndice es TEXTO numérico (`"14"`) a su forma
    /// canónica (`14`). Devuelve `(migradas, colapsadas)`.
    ///
    /// Hace falta porque el motor antiguo distinguía por tipo: Rust escribía
    /// `^FORO("msg","14",…)` y M leía `^FORO("msg",14,…)`, y eran dos nodos.
    /// Al canonicalizar la codificación, esas filas quedarían invisibles si no
    /// se reescriben. Es idempotente: la segunda vez encuentra 0.
    ///
    /// `colapsada` = ya existía la clave canónica y las dos eran el mismo nodo:
    /// se conserva la canónica y se borra la de texto, que es la duplicada.
    pub fn migra_subindices(&mut self) -> Result<(u64, u64), String> {
        #[cfg(feature = "lmdb")]
        if let Some(store) = &mut self.lmdb {
            return store.migra_subindices();
        }
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.sqlite_db {
            // El índice del RAG se queda con codificación cruda (sus claves son
            // hashes): canonicalizarlo mezclaría términos.
            let conn = db.lock().map_err(|e| format!("migra lock: {e}"))?;
            let mut st = conn
                .prepare("SELECT rowid, ns, subkey FROM _globals WHERE ns <> 'RAGIDX'")
                .map_err(|e| format!("migra prepare: {e}"))?;
            let filas: Vec<(i64, String, Vec<u8>)> = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(|e| format!("migra query: {e}"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("migra filas: {e}"))?;
            drop(st);

            let mut migradas = 0u64;
            let mut colapsadas = 0u64;
            for (rowid, ns, subkey) in filas {
                let subs = decode_subkey_crudo(&subkey);
                let tiene_texto_num = subs
                    .iter()
                    .any(|s| matches!(s, Subscript::String(t) if num_canonico(t).is_some()));
                if !tiene_texto_num {
                    continue;
                }
                let nueva = encode_subkey(&subs);
                if nueva == subkey {
                    continue;
                }
                let existe: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM _globals WHERE ns=?1 AND subkey=?2",
                        rusqlite::params![ns, nueva],
                        |r| r.get(0),
                    )
                    .map_err(|e| format!("migra existe: {e}"))?;
                if existe > 0 {
                    conn.execute("DELETE FROM _globals WHERE rowid=?1", rusqlite::params![rowid])
                        .map_err(|e| format!("migra borrar dup: {e}"))?;
                    colapsadas += 1;
                } else {
                    conn.execute(
                        "UPDATE _globals SET subkey=?1 WHERE rowid=?2",
                        rusqlite::params![nueva, rowid],
                    )
                    .map_err(|e| format!("migra update: {e}"))?;
                    migradas += 1;
                }
            }
            return Ok((migradas, colapsadas));
        }
        let _ = &self.values;
        Ok((0, 0))
    }
}

fn sub_text(s: &Subscript) -> String {
    // El texto de un subíndice es su nombre canónico: `Number(14)` → "14" y
    // `String("014")` → "14", porque son el mismo nodo. Se usa para las rutas
    // DDP y para comparar contra lo que llega de fuera: si aquí se distinguiera
    // por tipo, volvería el defecto de los nodos gemelos en el camino remoto.
    s.canonico()
}

/// ── F2c (14-sep-2026): referencias DDP — namespaces remotos montados ──
/// Un ns con `^CONFIG("mount",NS)` definido se lee POR REFERENCIA: los reads
/// ($G/$O/$D) que no están en local se traen del hub BAJO DEMANDA y se cachean
/// en RAM de forma acotada (nunca se vuelcan a la PDB local → el nodo no
/// materializa los datos). Los writes siguen siendo locales (bandeja de salida:
/// `%DS("NS","U")` los sube al hub después).
#[derive(Default)]
struct RemoteCache {
    /// chunk = hijos de un padre remoto:
    /// (ns_remoto, padre) → [(subs, valor, has_children, has_value)]
    chunks: std::collections::BTreeMap<(String, Vec<String>), Vec<(Vec<String>, String, bool, bool)>>,
    /// orden de inserción para evicción FIFO (≈LRU)
    lru: std::collections::VecDeque<(String, Vec<String>)>,
    count: usize,
    hits: u64,
    misses: u64,
    fetches: u64,
}

impl RemoteCache {
    fn clear(&mut self) -> usize {
        let n = self.chunks.len();
        self.chunks.clear();
        self.lru.clear();
        self.count = 0;
        n
    }
    fn stats(&self) -> String {
        format!(
            "chunks={} nodos={} hits={} misses={} fetches={}",
            self.chunks.len(),
            self.count,
            self.hits,
            self.misses,
            self.fetches
        )
    }
}

/// ¿Está la ns montada como referencia? Devuelve el nombre remoto (o None).
fn remote_mount(host: &MemoryHost, ns: &str) -> Option<String> {
    if host.sandbox || ns == "CONFIG" || ns == "SYSINFO" {
        return None;
    }
    let key_subs = vec![
        Subscript::String("mount".to_string()),
        Subscript::String(ns.to_string()),
    ];
    match host.get("CONFIG", &key_subs).ok().flatten() {
        Some(v) => {
            let r = v.as_string();
            if r.trim().is_empty() {
                Some(ns.to_string())
            } else {
                Some(r.trim().to_string())
            }
        }
        None => None,
    }
}

fn cache_max(host: &MemoryHost) -> usize {
    host.get("CONFIG", &[Subscript::String("cache_max".to_string())])
        .ok()
        .flatten()
        .map(|v| v.as_number() as usize)
        .filter(|n| *n >= 16)
        .unwrap_or(4096)
}

fn cache_fetch_limit(host: &MemoryHost) -> usize {
    host.get("CONFIG", &[Subscript::String("cache_limit".to_string())])
        .ok()
        .flatten()
        .map(|v| v.as_number() as usize)
        .filter(|n| *n >= 1)
        .unwrap_or(500)
}

/// Mete un chunk en la caché con evicción FIFO acotada.
fn insert_chunk(
    host: &MemoryHost,
    rns: &str,
    parent_texts: &[String],
    entries: Vec<(Vec<String>, String, bool, bool)>,
) {
    let max = cache_max(host);
    if let Ok(mut c) = host.remote_cache.lock() {
        let key = (rns.to_string(), parent_texts.to_vec());
        if let Some(old) = c.chunks.remove(&key) {
            c.count = c.count.saturating_sub(old.len());
        }
        c.lru.retain(|k| k != &key);
        c.count += entries.len();
        c.chunks.insert(key.clone(), entries);
        c.lru.push_back(key);
        while c.count > max {
            match c.lru.pop_front() {
                Some(k) => {
                    if let Some(old) = c.chunks.remove(&k) {
                        c.count = c.count.saturating_sub(old.len());
                    }
                }
                None => break,
            }
        }
    }
}

/// Fetch de un chunk remoto (hijos de `parent`) con pull depth=0. Solo en miss.
fn remote_fetch_chunk(
    host: &MemoryHost,
    rns: &str,
    parent: &[Subscript],
) -> Result<Vec<(Vec<String>, String, bool, bool)>, String> {
    let (peer, key, nodo) = ddp_cfg(host)?;
    let parent_texts: Vec<String> = parent.iter().map(sub_text).collect();
    let limit = cache_fetch_limit(host);
    let path = if parent_texts.is_empty() {
        format!(
            "/ddp/pull?ns={}&limit={}&depth=0",
            crate::ddp_client::urlenc(rns),
            limit
        )
    } else {
        let prefix = parent_texts
            .iter()
            .map(|s| crate::ddp_client::urlenc(s))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "/ddp/pull?ns={}&limit={}&depth=0&prefix={}",
            crate::ddp_client::urlenc(rns),
            limit,
            prefix
        )
    };
    let (status, body) = crate::ddp_client::get_signed_id(&peer, &path, &key, &nodo)?;
    if status != 200 {
        return Err(format!(
            "DDP refs: pull HTTP {status}: {}",
            body.chars().take(200).collect::<String>()
        ));
    }
    let parsed: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("DDP refs: JSON inválido: {e}"))?;
    let mut out: Vec<(Vec<String>, String, bool, bool)> = Vec::new();
    if let Some(entries) = parsed.get("entries").and_then(|e| e.as_array()) {
        for e in entries {
            let subs: Vec<String> = e
                .get("subs")
                .and_then(|s| s.as_array())
                .map(|arr| {
                    arr.iter()
                        .map(|x| x.as_str().unwrap_or("").to_string())
                        .collect()
                })
                .unwrap_or_default();
            let val = e
                .get("value")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let hc = e
                .get("has_children")
                .and_then(|h| h.as_bool())
                .unwrap_or(false);
            // Fallback si el server no manda has_value (pre 14-sep): valor no vacío.
            let hv = e
                .get("has_value")
                .and_then(|h| h.as_bool())
                .unwrap_or(!val.is_empty());
            out.push((subs, val, hc, hv));
        }
    }
    insert_chunk(host, rns, &parent_texts, out.clone());
    Ok(out)
}

impl Host for MemoryHost {
    fn get(&self, ns: &str, subs: &[Subscript]) -> Result<Option<Value>, String> {
        // Backend LMDB (directo, mmap): sin BTreeMap de por medio.
        #[cfg(feature = "lmdb")]
        if let Some(store) = &self.lmdb {
            // ^SYSINFO (20-sep-2026): el host siembra sus claves gestionadas SOLO
            // en el mapa RAM (nodo/version/routines_dir/filas…). En modo LMDB ese
            // mapa actúa de OVERLAY de lectura para este ns — paridad con el modo
            // RAM (donde el seed purga y re-siembra el mapa). Bug cazado en el
            // estreno de neferu: /health, %SS, ZS y spawn salían vacíos.
            if ns == "SYSINFO" {
                if let Some(v) = self.values.get(&(ns.to_string(), subs.to_vec())) {
                    return Ok(Some(v.clone()));
                }
            }
            // 26-dic-2026: ^HTTP vive SOLO en RAM (ver set). Sin esto, get iria
            // a LMDB y no encontraria el cuerpo que acaba de dejar la rutina.
            if ns == "HTTP" {
                return Ok(self.values.get(&(ns.to_string(), subs.to_vec())).cloned());
            }
            if let Some(b) = store.get_raw(ns, subs)? {
                return Ok(Some(Value::cadena(String::from_utf8_lossy(&b).into_owned())));
            }
            // Sin valor local → ns montada (mismo flujo que el camino RAM)
            if let Some(rns) = remote_mount(self, ns) {
                let parent: &[Subscript] =
                    if subs.is_empty() { &[] } else { &subs[..subs.len() - 1] };
                let path: Vec<String> = subs.iter().map(sub_text).collect();
                let chunk = self.remote_chunk(&rns, parent)?;
                for (c_subs, c_val, _hc, _hv) in chunk.iter() {
                    if c_subs == &path {
                        return Ok(Some(Value::cadena(c_val.clone())));
                    }
                }
            }
            return Ok(None);
        }
        // Read from in-memory BTreeMap
        if let Some(v) = self.values.get(&(ns.to_string(), subs.to_vec())) {
            return Ok(Some(v.clone()));
        }
        // F2c: ns montada → chunk del padre (fetch bajo demanda + caché acotada)
        if let Some(rns) = remote_mount(self, ns) {
            let parent: &[Subscript] = if subs.is_empty() { &[] } else { &subs[..subs.len() - 1] };
            let path: Vec<String> = subs.iter().map(sub_text).collect();
            let chunk = self.remote_chunk(&rns, parent)?;
            for (c_subs, c_val, _hc, _hv) in chunk.iter() {
                if c_subs == &path {
                    return Ok(Some(Value::cadena(c_val.clone())));
                }
            }
        }
        Ok(None)
    }

    fn set(&mut self, ns: &str, subs: &[Subscript], value: Value) -> Result<(), String> {
        // 26-dic-2026: ^HTTP es EFIMERO (el canal peticion/respuesta del serve:
        // ^HTTP("req",..) y ^HTTP("res",..)). Con LMDB activo cada `set` iba a
        // disco: medido, escribir 1.5 MB en el cuerpo de la respuesta costaba
        // ~33 s (y 9.6 MB del /boot -> 11.5 s). No son datos: solo RAM.
        if ns == "HTTP" {
            self.values.insert((ns.to_string(), subs.to_vec()), value);
            return Ok(());
        }
        #[cfg(feature = "lmdb")]
        if let Some(store) = &mut self.lmdb {
            let r = store.set_raw(ns, subs, value.as_string().as_bytes());
            // ^SYSINFO: espejo en el mapa RAM (overlay de lectura coherente:
            // p.ej. ZS guarda ^SYSINFO("fuente",…) y ZL debe verlo al momento).
            if ns == "SYSINFO" {
                self.values.insert((ns.to_string(), subs.to_vec()), value);
            }
            return r;
        }
        // Always update in-memory BTreeMap first
        self.values.insert((ns.to_string(), subs.to_vec()), value.clone());
        // Persist to SQLite if available
        #[cfg(feature = "sqlite")]
        if let Some(ref db) = self.sqlite_db {
            let subkey = encode_subkey(subs);
            let val_str = value.as_string();
            let conn = db.lock().map_err(|e| format!("set lock: {e}"))?;
            conn.execute(
                "INSERT OR REPLACE INTO _globals (ns, subkey, value) VALUES (?1, ?2, ?3)",
                rusqlite::params![ns, subkey, val_str],
            )
            .map_err(|e| format!("set: {e}"))?;
        }
        Ok(())
    }

    fn kill(&mut self, ns: &str, subs: &[Subscript]) -> Result<u64, String> {
        // 26-dic-2026: ^HTTP vive solo en RAM (ver set/get).
        if ns == "HTTP" {
            let before = self.values.len();
            self.values
                .retain(|(cns, csubs), _| cns != ns || !is_prefix(subs, csubs));
            return Ok((before - self.values.len()) as u64);
        }
        #[cfg(feature = "lmdb")]
        if let Some(store) = &mut self.lmdb {
            let n = store.kill_raw(ns, subs)?;
            // ^SYSINFO: espejo del borrado en el overlay RAM.
            if ns == "SYSINFO" {
                self.values
                    .retain(|(cns, csubs), _| cns != ns || !is_prefix(subs, csubs));
            }
            return Ok(n);
        }
        // Always update in-memory BTreeMap
        let before = self.values.len();
        self.values.retain(|(candidate_ns, candidate), _| {
            candidate_ns != ns || !is_prefix(subs, candidate)
        });
        let count = (before - self.values.len()) as u64;
        // Persist deletion to SQLite if available
        #[cfg(feature = "sqlite")]
        if let Some(ref db) = self.sqlite_db {
            let subkey = encode_subkey(subs);
            let conn = db.lock().map_err(|e| format!("kill lock: {e}"))?;
            if subs.is_empty() {
                conn.execute("DELETE FROM _globals WHERE ns=?1", rusqlite::params![ns])
                    .map_err(|e| format!("kill ns: {e}"))?;
            } else {
                conn.execute("DELETE FROM _globals WHERE ns=?1 AND subkey=?2",
                        rusqlite::params![ns, subkey])
                    .map_err(|e| format!("kill node: {e}"))?;
                // Fix 2026-09-10 (bug kill-subarbol vs SQLite): los subkey son BLOB
                // (02+ascii+ff) y LIKE no matchea sobre BLOB — los descendientes
                // quedaban huerfanos tras un K de subarbol. Prefijo binario exacto
                // via substr. OJO: encode_subkey añade el terminador \xff final;
                // para matchear descendientes el prefijo va SIN ese terminador.
                let prefix: Vec<u8> = subs.iter().flat_map(|s| encode_one_sub(s)).collect();
                let prefix_len = prefix.len() as i64;
                conn.execute("DELETE FROM _globals WHERE ns=?1 AND subkey>?2 AND substr(subkey,1,?3)=?2",
                        rusqlite::params![ns, prefix, prefix_len])
                    .map_err(|e| format!("kill subtree: {e}"))?;
            }
        }
        Ok(count)
    }

    fn data(&self, ns: &str, subs: &[Subscript]) -> Result<u8, String> {
        // 26-dic-2026: ^HTTP vive solo en RAM (ver set/get/kill).
        if ns == "HTTP" {
            let own = self.values.contains_key(&(ns.to_string(), subs.to_vec()));
            let child = self
                .values
                .keys()
                .any(|(n, c)| n == ns && c.len() > subs.len() && is_prefix(subs, c));
            return Ok(match (own, child) {
                (true, true) => 11,
                (true, false) => 1,
                (false, true) => 10,
                (false, false) => 0,
            });
        }
        #[cfg(feature = "lmdb")]
        if let Some(store) = &self.lmdb {
            // ^SYSINFO: $D sobre la unión overlay RAM (semillas del host) + store.
            if ns == "SYSINFO" {
                let own_m = self
                    .values
                    .contains_key(&(ns.to_string(), subs.to_vec()));
                let child_m = self.values.keys().any(|(n, c)| {
                    n == ns && c.len() > subs.len() && is_prefix(subs, c)
                });
                let d = store.data_raw(ns, subs)?;
                let own = own_m || d == 1 || d == 11;
                let child = child_m || d == 10 || d == 11;
                return Ok(match (own, child) {
                    (true, true) => 11,
                    (true, false) => 1,
                    (false, true) => 10,
                    (false, false) => 0,
                });
            }
            let d = store.data_raw(ns, subs)?;
            if d != 0 {
                return Ok(d);
            }
            // Sin datos locales → ns montada (mismo flujo que el camino RAM)
            if let Some(rns) = remote_mount(self, ns) {
                let parent: &[Subscript] =
                    if subs.is_empty() { &[] } else { &subs[..subs.len() - 1] };
                let path: Vec<String> = subs.iter().map(sub_text).collect();
                let chunk = self.remote_chunk(&rns, parent)?;
                let mut own_r = false;
                let mut child_r = false;
                for (c_subs, _c_val, hc, hv) in chunk.iter() {
                    if c_subs == &path {
                        own_r = *hv;
                        child_r = *hc;
                    }
                }
                return Ok(match (own_r, child_r) {
                    (true, true) => 11,
                    (true, false) => 1,
                    (false, true) => 10,
                    (false, false) => 0,
                });
            }
            return Ok(0);
        }
        let own = self.values.contains_key(&(ns.to_string(), subs.to_vec()));
        let child = self.values.keys().any(|(candidate_ns, candidate)| {
            candidate_ns == ns && candidate.len() > subs.len() && is_prefix(subs, candidate)
        });
        if own || child {
            return Ok(match (own, child) {
                (true, true) => 11, (true, false) => 1,
                (false, true) => 10, (false, false) => 0,
            });
        }
        // F2c: ns montada → $D por referencia (has_value/has_children del server)
        if let Some(rns) = remote_mount(self, ns) {
            let parent: &[Subscript] = if subs.is_empty() { &[] } else { &subs[..subs.len() - 1] };
            let path: Vec<String> = subs.iter().map(sub_text).collect();
            let chunk = self.remote_chunk(&rns, parent)?;
            let mut own_r = false;
            let mut child_r = false;
            for (c_subs, _c_val, hc, hv) in chunk.iter() {
                if c_subs == &path {
                    own_r = *hv;
                    child_r = *hc;
                }
            }
            return Ok(match (own_r, child_r) {
                (true, true) => 11, (true, false) => 1,
                (false, true) => 10, (false, false) => 0,
            });
        }
        Ok(0)
    }

    fn order(
        &self,
        ns: &str,
        parent: &[Subscript],
        current: Option<&Subscript>,
        direction: i32,
    ) -> Result<Option<Subscript>, String> {
        // 26-dic-2026: ^HTTP vive solo en RAM (ver set/get/kill/data).
        if ns == "HTTP" {
            let mut candidates: Vec<Subscript> = self
                .values
                .keys()
                .filter(|(cns, subs)| cns == ns && is_prefix(parent, subs) && subs.len() > parent.len())
                .map(|(_, subs)| subs[parent.len()].clone())
                .collect();
            candidates.sort_by(|a, b| a.canonical_cmp(b));
            candidates.dedup();
            if direction >= 0 {
                for candidate in candidates.iter() {
                    if let Some(ref cur) = current {
                        if candidate.canonical_cmp(cur) != std::cmp::Ordering::Greater {
                            continue;
                        }
                    }
                    return Ok(Some(candidate.clone()));
                }
            } else {
                for candidate in candidates.iter().rev() {
                    if let Some(ref cur) = current {
                        if candidate.canonical_cmp(cur) != std::cmp::Ordering::Less {
                            continue;
                        }
                    }
                    return Ok(Some(candidate.clone()));
                }
            }
            return Ok(None);
        }
        // Backend LMDB: cursor directo O(log n); con ns montada, merge con remotos.
        #[cfg(feature = "lmdb")]
        if let Some(store) = &self.lmdb {
            // ^SYSINFO: $O sobre la unión overlay RAM (semillas) + store.
            if ns == "SYSINFO" {
                let mut candidates: Vec<Subscript> = store.order_candidates(ns, parent)?;
                for ((cns, subs), _) in self.values.iter() {
                    if cns.as_str() == ns && is_prefix(parent, subs) && subs.len() > parent.len() {
                        candidates.push(subs[parent.len()].clone());
                    }
                }
                candidates.sort_by(|a, b| a.canonical_cmp(b));
                candidates.dedup();
                if direction >= 0 {
                    for candidate in candidates.iter() {
                        if let Some(ref cur) = current {
                            if candidate.canonical_cmp(cur) != std::cmp::Ordering::Greater {
                                continue;
                            }
                        }
                        return Ok(Some(candidate.clone()));
                    }
                } else {
                    for candidate in candidates.iter().rev() {
                        if let Some(ref cur) = current {
                            if candidate.canonical_cmp(cur) != std::cmp::Ordering::Less {
                                continue;
                            }
                        }
                        return Ok(Some(candidate.clone()));
                    }
                }
                return Ok(None);
            }
            if remote_mount(self, ns).is_none() {
                return store.order_raw(ns, parent, current, direction);
            }
            let mut candidates = store.order_candidates(ns, parent)?;
            if let Some(rns) = remote_mount(self, ns) {
                if let Ok(chunk) = self.remote_chunk(&rns, parent) {
                    let plen = parent.len();
                    for (c_subs, _, _, _) in chunk.iter() {
                        if c_subs.len() > plen {
                            candidates.push(Subscript::String(c_subs[plen].clone()));
                        }
                    }
                }
            }
            candidates.sort_by(|a, b| a.canonical_cmp(b));
            candidates.dedup();
            if direction >= 0 {
                for candidate in candidates.iter() {
                    if let Some(ref cur) = current {
                        if candidate.canonical_cmp(cur) != std::cmp::Ordering::Greater {
                            continue;
                        }
                    }
                    return Ok(Some(candidate.clone()));
                }
            } else {
                for candidate in candidates.iter().rev() {
                    if let Some(ref cur) = current {
                        if candidate.canonical_cmp(cur) != std::cmp::Ordering::Less {
                            continue;
                        }
                    }
                    return Ok(Some(candidate.clone()));
                }
            }
            return Ok(None);
        }
        // Candidatos locales: subíndices descendientes directos de `parent`
        let mut candidates: Vec<Subscript> = Vec::new();
        for (candidate_ns, subs) in self.values.keys() {
            if candidate_ns == ns && is_prefix(parent, subs) && subs.len() > parent.len() {
                candidates.push(subs[parent.len()].clone());
            }
        }
        // F2c: candidatos remotos (ns montada) — mismo nivel, desde el chunk
        if let Some(rns) = remote_mount(self, ns) {
            if let Ok(chunk) = self.remote_chunk(&rns, parent) {
                let plen = parent.len();
                for (c_subs, _, _, _) in chunk.iter() {
                    if c_subs.len() > plen {
                        candidates.push(Subscript::String(c_subs[plen].clone()));
                    }
                }
            }
        }
        // Orden canónico MUMPS (números antes que strings) + únicos
        candidates.sort_by(|a, b| a.canonical_cmp(b));
        candidates.dedup();

        if direction >= 0 {
            for candidate in candidates.iter() {
                if let Some(ref cur) = current {
                    if candidate.canonical_cmp(cur) != std::cmp::Ordering::Greater {
                        continue;
                    }
                }
                return Ok(Some(candidate.clone()));
            }
        } else {
            for candidate in candidates.iter().rev() {
                if let Some(ref cur) = current {
                    if candidate.canonical_cmp(cur) != std::cmp::Ordering::Less {
                        continue;
                    }
                }
                return Ok(Some(candidate.clone()));
            }
        }
        Ok(None)
    }

    fn transaction_start(&mut self) -> Result<(), String> {
        #[cfg(feature = "lmdb")]
        if let Some(store) = &mut self.lmdb {
            store.tstart();
            return Ok(());
        }
        self.transactions.push(self.values.clone());
        Ok(())
    }

    fn transaction_commit(&mut self) -> Result<(), String> {
        #[cfg(feature = "lmdb")]
        if let Some(store) = &mut self.lmdb {
            return store.tcommit();
        }
        self.transactions
            .pop()
            .map(|_| ())
            .ok_or_else(|| "TCOMMIT without TSTART".to_string())
    }

    fn transaction_rollback(&mut self) -> Result<(), String> {
        #[cfg(feature = "lmdb")]
        if let Some(store) = &mut self.lmdb {
            return store.trollback();
        }
        let snapshot = self
            .transactions
            .pop()
            .ok_or_else(|| "TROLLBACK without TSTART".to_string())?;
        self.values = snapshot;
        Ok(())
    }

    fn transaction_level(&self) -> usize {
        #[cfg(feature = "lmdb")]
        if let Some(store) = &self.lmdb {
            return store.tlevel();
        }
        self.transactions.len()
    }

    fn begin_slice_tx(&mut self) {
        #[cfg(feature = "sqlite")]
        if let Some(ref db) = self.sqlite_db {
            if let Ok(conn) = db.lock() {
                let _ = conn.execute_batch("BEGIN");
                self.slice_tx_open = true;
            }
        }
    }

    fn end_slice_tx(&mut self) {
        #[cfg(feature = "sqlite")]
        if self.slice_tx_open {
            if let Some(ref db) = self.sqlite_db {
                if let Ok(conn) = db.lock() {
                    let _ = conn.execute_batch("COMMIT");
                }
            }
            self.slice_tx_open = false;
        }
    }

    fn routine(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.routines.get(&name.to_uppercase()).cloned())
    }

    fn read(&mut self) -> Result<String, String> {
        if !self.input.is_empty() {
            return Ok(self.input.remove(0));
        }
        // READ vivo (14-sep-2026): REPL interactivo en terminal → bloquear y
        // leer una línea real de stdin. El lock de std es reentrante y el
        // bucle del REPL comparte el mismo BufReader: la línea no se pierde.
        if self.live_stdin {
            use std::io::{BufRead, IsTerminal, Write};
            if std::io::stdin().is_terminal() {
                // Marca de espera (14-sep-2026): la consola web detecta este
                // prompt «⟩» para saber que el nodo está bloqueado en un READ
                // (y no simplemente pensando, p.ej. esperando a un LLM).
                eprint!("⟩ ");
                std::io::stderr().flush().ok();
                let mut line = String::new();
                match std::io::stdin().lock().read_line(&mut line) {
                    Ok(0) => return Ok(String::new()),
                    Ok(_) => return Ok(line.trim_end_matches(['\n', '\r']).to_string()),
                    Err(e) => return Err(format!("read stdin: {e}")),
                }
            }
        }
        Ok(String::new())
    }

    fn read_will_block(&self) -> bool {
        use std::io::IsTerminal;
        self.live_stdin && std::io::stdin().is_terminal()
    }

    fn lock(&mut self, ns: &str, subs: &[Subscript], _timeout: Option<f64>) -> Result<bool, String> {
        *self
            .locks
            .entry((ns.to_string(), subs.to_vec()))
            .or_insert(0) += 1;
        Ok(true)
    }

    fn unlock(&mut self, ns: &str, subs: &[Subscript]) -> Result<(), String> {
        let key = (ns.to_string(), subs.to_vec());
        if let Some(count) = self.locks.get_mut(&key) {
            *count -= 1;
            if *count == 0 {
                self.locks.remove(&key);
            }
        }
        Ok(())
    }

    fn unlock_all(&mut self) -> Result<(), String> {
        self.locks.clear();
        Ok(())
    }

    // ── LLM Device implementation ─────────────────────────────
        fn llm_fork(&self, provider: &str, model: &str, prompt: &str, system: &str) -> Result<u64, String> {
        #[cfg(feature = "wasm")]
        { return Ok(wasm_llm_fork(provider, model, prompt, system)); }
        #[cfg(not(feature = "wasm"))]
        {
            // Nodo (14-sep-2026): si el env del proceso no trae key, caer a
            // ^CONFIG("llm_key_<proveedor>") — mismo patrón que la clave DDP:
            // la consola del nodo se autoconfigura desde su propia PDB (sin
            // exports de shell en el NAS). El env SIEMPRE gana si está.
            let env_name = match provider.to_lowercase().as_str() {
                "openrouter" => Some("OPENROUTER_API_KEY"),
                "deepseek" => Some("DEEPSEEK_API_KEY"),
                "lingyi" | "zai" | "yi" => Some("LINGYI_API_KEY"),
                "anthropic" => Some("ANTHROPIC_AUTH_TOKEN"),
                _ => None,
            };
            if let Some(name) = env_name {
                if std::env::var(name).unwrap_or_default().is_empty() {
                    if let Ok(Some(v)) = self.get(
                        "CONFIG",
                        &[Subscript::String(format!("llm_key_{}", provider.to_lowercase()))],
                    ) {
                        let s = v.as_string();
                        if !s.trim().is_empty() {
                            std::env::set_var(name, s.trim().to_string());
                        }
                    }
                }
            }
            Ok(self.pool().fork(provider, model, prompt, system))
        }
    }

        fn llm_poll(&self, future_id: u64) -> Result<Option<String>, String> {
        #[cfg(feature = "wasm")]
        { return Ok(wasm_llm_poll(future_id)); }
        #[cfg(not(feature = "wasm"))]
        {
            // First check LLM futures — None = pending, Some("FUTURE_NOT_FOUND") = unknown
            let r = self.pool().poll(future_id);
            if r != Some("FUTURE_NOT_FOUND".to_string()) {
                return Ok(r);
            }
            // Not an LLM future, check bg fibers
            Ok(global_bg_pool().poll(future_id))
        }
    }

    fn llm_cancel(&self, future_id: u64) -> Result<bool, String> {
        Ok(self.pool().cancel(future_id))
    }

    fn llm_chain(&self, parent_id: u64, provider: &str, model: &str, prompt: &str, system: &str) -> Result<u64, String> {
        Ok(self.pool().chain(parent_id, provider, model, prompt, system))
    }

    /// F1 (206-bis): modelos free de OpenRouter (device `llm:free`).
    fn llm_free(&self, url: &str) -> Result<String, String> {
        llm_free_models(url)
    }

    /// F1 (206-bis): sonda de tools (device `llm:probe`).
    fn llm_probe(&self, provider: &str, model: &str, prompt: &str, tools_json: &str) -> Result<String, String> {
        llm_probe_call(provider, model, prompt, tools_json)
    }

    /// 04-oct-2026 (DISENO-4): llamada con tools → JSON íntegro (device `llm:tools`).
    fn llm_tools(&self, provider: &str, model: &str, prompt: &str, tools_json: &str, system: &str, history_json: &str) -> Result<String, String> {
        llm_tools_call(provider, model, prompt, tools_json, system, history_json)
    }

    // ── User Device implementation ($DEVICE("user:ask")) ─────
    // Async como LLM: fork → pending (JS abre modal) → inject → poll.
    fn user_ask(&self, prompt: &str) -> Result<u64, String> {
        #[cfg(feature = "wasm")]
        { return Ok(wasm_user_fork(prompt)); }
        #[cfg(not(feature = "wasm"))]
        { Err("user device requiere host JS/CLI (solo wasm)".to_string()) }
    }

    fn user_poll(&self, future_id: u64) -> Result<Option<String>, String> {
        #[cfg(feature = "wasm")]
        { return Ok(wasm_user_poll(future_id)); }
        #[cfg(not(feature = "wasm"))]
        { Ok(None) }
    }

    fn user_cancel(&self, future_id: u64) -> Result<bool, String> {
        #[cfg(feature = "wasm")]
        { return Ok(wasm_user_cancel(future_id)); }
        #[cfg(not(feature = "wasm"))]
        { Ok(false) }
    }

    // ── Generic device call (HTTP, future devices) ────────────
    fn entries(&self) -> Result<Vec<GlobalEntry>, String> {
        #[cfg(feature = "sqlite")]
        if let Some(ref db) = self.sqlite_db {
            let conn = db.lock().map_err(|e| format!("entries lock: {e}"))?;
            let mut stmt = conn
                .prepare("SELECT ns, subkey, value FROM _globals ORDER BY ns, subkey")
                .map_err(|e| format!("entries prepare: {e}"))?;
            let rows = stmt
                .query_map([], |row| {
                    let ns: String = row.get(0)?;
                    let subkey: Vec<u8> = row.get(1)?;
                    let value: String = row.get(2)?;
                    Ok((ns, subkey, value))
                })
                .map_err(|e| format!("entries query: {e}"))?;
            let mut entries = Vec::new();
            for row in rows {
                let (ns, subkey, value) = row.map_err(|e| format!("entries row: {e}"))?;
                let subs = decode_subkey(&subkey);
                let val = if let Ok(n) = value.trim().parse::<f64>() { Value::Number(n) } else { Value::cadena(value) };
                entries.push(GlobalEntry { ns, subs, value: val });
            }
            return Ok(entries);
        }
        // Sin SQLite: solo memoria.
        Ok(MemoryHost::entries(self))
    }

    /// Entradas para el FIBER: fusiona la MEMORIA (incluye los SET del turno
    /// todavía sin COMMIT) con lo persistido.
    ///
    /// BUG 22-nov-2026: `entries()` con SQLite leía SOLO la tabla `_globals`,
    /// ignorando `self.values`. Como el slice mantiene una transacción abierta
    /// (perf: x184), los SET del turno aún no estaban confirmados → el fiber
    /// nacía con la PDB vacía y `W ^GX` devolvía "". Síntoma: Smith mandaba
    /// el modelo y el provider vacíos (LLM_ERROR / unknown provider).
    ///


    fn routines_list(&self) -> Result<Vec<(String, String)>, String> {
        Ok(self.routines.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
    }

    fn fiber_bg_spawn(&self, source: &str, globals: &[GlobalEntry], routines: &[(String, String)], _api_keys: &HashMap<String, String>) -> Result<u64, String> {
        // En wasm32 no hay hilos: el pool usa std::thread::spawn, que paniquea.
        // Devuelve Err (error M normal) en vez de romper el módulo JS.
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (globals, routines);
            return Err(format!(
                "fiber:bg no soportado en navegador (sin hilos). Usa el ciclo \
                 m_llm_pending/m_llm_inject para trabajo asíncrono. [fuente: {}]",
                &source.chars().take(200).collect::<String>()
            ));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
        // 07-oct-2026 (task_237): propagar el STORE LMDB del nodo (clonado, mismo
        // env) para que el job escriba en el PDB COMPARTIDO en vez de una copia.
        #[cfg(feature = "lmdb")]
        {
            Ok(global_bg_pool().spawn(source, globals, routines, &self.llm_api_keys, self.lmdb.as_ref()))
        }
        #[cfg(not(feature = "lmdb"))]
        {
            Ok(global_bg_pool().spawn(source, globals, routines, &self.llm_api_keys, None))
        }
        }
    }

    fn fiber_bg_poll(&self, id: u64) -> Result<Option<String>, String> {
        Ok(global_bg_pool().poll(id))
    }

    fn fiber_bg_exists(&self, id: u64) -> Result<bool, String> {
        Ok(global_bg_pool().exists(id))
    }

    fn llm_api_keys(&self) -> Result<HashMap<String, String>, String> {
        Ok(self.llm_api_keys.clone())
    }

    fn is_sandbox(&self) -> bool {
        self.sandbox
    }


fn device_call(&mut self, device: &str, action: &str, args: &[Value]) -> Result<Value, String> {
        if self.sandbox {
            // Modo sandbox (endpoint público /vm/verify): sin devices.
            // Un script M arbitrario no debe poder hacer HTTP (SSRF/DoS al
            // server ni a la red), llamar al LLM ni tocar DDP.
            return Err(format!(
                "Device '{device}:{action}' disabled in sandbox mode"
            ));
        }
        match device {
            #[cfg(feature = "minreq")]
            "http" => {
                // Device HTTP COMPLETO (2026-08-17 — F1 acceso Internet MVM, sin deuda técnica):
                //   $DEVICE("http:get", url, [headers_json], [timeout_s])
                //   $DEVICE("http:post", url, body, [headers_json], [timeout_s])
                //   $DEVICE("http:put"|"http:delete"|"http:head", ...)   (igual que post/get)
                // Devuelve SIEMPRE JSON: {"status":N,"ok":bool,"body":"..."} (body truncado a 200KB).
                // Compat: el antiguo "get"/"post" plano se sustituye por este contrato estructurado
                // (ninguna rutina en producción usaba el plano — verificado 17-08).
                match action {
                    "get" | "head" | "post" | "put" | "delete" => {
                        http_full_request(action, &args)
                    }
                    _ => Err(format!("Unknown HTTP action: {action}")),
                }
            }
            // ── GPU por fases (11-dic-2026, feature "gpu") ────────────────────
            //   $DEVICE("gpu:info")              -> "1;backend=dx12;adapter=…"
            //   $DEVICE("gpu:upload", json)      -> "1;floats=N"
            //   $DEVICE("gpu:run", op, [iters])  -> "1;op=…;n=…;iters=…"
            //   $DEVICE("gpu:download", [max])   -> array JSON (cortado a max)
            //   $DEVICE("gpu:release")           -> "1;liberados=N"
            //
            // La GPU ejecuta SOLO la parte numérica de una fase sobre estado
            // empaquetado SoA; el control sigue en M y la PDB sigue siendo la
            // verdad. Sin adapter devuelve "0;reason=…", nunca Err: el fallback
            // a la fase en CPU es parte del contrato, no un error.
            #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
            "gpu" => crate::gpu::call(&mut self.gpu, action, &args),
            // Sin la feature gpu el brazo de arriba no existe y caia al `_`:
            // «Device 'gpu:info' not supported», que confunde (parece un typo).
            // Mismo criterio que `lan` sin la feature flota: decir POR QUE.
            #[cfg(not(all(feature = "gpu", not(target_arch = "wasm32"))))]
            "gpu" => Err(format!(
                "gpu:{action} no disponible en este build (compilado sin la feature \"gpu\")"
            )),
            // ── FICHEROS (19-dic-2026) ──────────────────────────────────────
            // Lo que en M clásico era OPEN/USE/READ/WRITE/CLOSE. Dos acciones
            // puentean el device gpu (necesitan el GpuSlot de este host):
            //   file:gpu_upload <ruta>        -> array JSON de números -> buffer gpu
            //   file:gpu_download <ruta> [n]  -> buffer gpu -> fichero JSON
            // Es lo que permite pasar 10^5+ floats sin meterlos en la línea `-e`.
            // Con la feature `gpu` apagada (es el caso de `mvm-nas`, que no la activa)
            // estas dos ramas no compilan: `crate::gpu` y `self.gpu` no existen. Se
            // responde como los demás devices cuando falta el recurso (`0;reason=…`).
            #[cfg(feature = "gpu")]
            "file" if action == "gpu_upload" => {
                let ruta = args.first().map(|v| v.as_string()).unwrap_or_default();
                if ruta.trim().is_empty() {
                    Ok(Value::cadena("0;reason=gpu_upload: falta la ruta"))
                } else {
                    match std::fs::read_to_string(ruta.trim()) {
                        Err(e) => Ok(Value::cadena(format!("0;reason=gpu_upload: {e}"))),
                        Ok(texto) => match crate::gpu::upload(&mut self.gpu, &texto) {
                            Ok(s) => Ok(Value::cadena(s)),
                            Err(e) => Ok(Value::cadena(format!("0;reason=gpu_upload: {e}"))),
                        },
                    }
                }
            }
            #[cfg(feature = "gpu")]
            "file" if action == "gpu_download" => {
                // buffer residente -> fichero JSON (array). Para resultados
                // grandes: `download` en M devuelve texto por stdout, que se
                // corta a ~38KB; aquí va directo a disco.
                let ruta = args.first().map(|v| v.as_string()).unwrap_or_default();
                let max = args.get(1).map(|v| v.as_string().trim().parse::<usize>().unwrap_or(0)).unwrap_or(0);
                if ruta.trim().is_empty() {
                    Ok(Value::cadena("0;reason=gpu_download: falta la ruta"))
                } else {
                    let n = if max == 0 { usize::MAX } else { max };
                    let js = crate::gpu::download(&self.gpu, n);
                    match std::fs::write(ruta.trim(), js.as_bytes()) {
                        Ok(()) => Ok(Value::cadena(format!("1;bytes={}", js.len()))),
                        Err(e) => Ok(Value::cadena(format!("0;reason=gpu_download: {e}"))),
                    }
                }
            }
            #[cfg(not(feature = "gpu"))]
            "file" if action == "gpu_upload" || action == "gpu_download" => {
                // Este binario no lleva la feature gpu: honesto, no error.
                Ok(Value::cadena(format!(
                    "0;reason={action}: este binario esta compilado sin la feature gpu"
                )))
            }
            "file" => crate::file::call(action, &args),
            // ── Embeddings ONNX (12-dic-2026, feature "embed") ───────────────
            //   $DEVICE("vec:info")           -> "1;modelo=…;dim=384;carga_ms=…"
            //   $DEVICE("vec:embed", texto)   -> array JSON [f32…] normalizado L2
            //   $DEVICE("vec:cos", v1, v2)    -> "0.8734"
            //   $DEVICE("vec:stats")          -> llamadas, mediana, p95
            //
            // Sin modelo en disco responde "0;reason=…" y la rutina M sigue por
            // su camino léxico: la ausencia de embeddings no puede romper el RAG.
            #[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
            "vec" => crate::embed::call(action, &args),
            "sys" => {
                // ── F6 (14-sep-2026): $DEVICE("sys:top") — top del nodo (proceso/sistema) ──
                // Devuelve "k=v;k=v;…" con lo disponible: pid, uptime_s, rss_kb, hwm_kb,
                // threads, fds, cpu_ticks, cpu_pct, load1/5/15, mem_total_kb, mem_avail_kb.
                match action {
                    "top" | "stat" => Ok(Value::cadena(sys_top())),
                    // ── 04-nov-2026: $DEVICE("sys:devices") — ¿qué devices existen? ──
                    //   $DEVICE("sys:devices")            -> "nombre:accion" por linea
                    //   $DEVICE("sys:has","smith:stream") -> "1" | "0"
                    //
                    // Existe porque rutinas M preguntaban por un device con un
                    // nombre inventado (SMITH.mac: $DEVICE("test","smith:stream"),
                    // y el device "test" NUNCA existió en el MVM → Smith decía
                    // siempre "no disponible"). Detectar capacidades es una
                    // necesidad legítima; esto la resuelve de forma honesta y
                    // extensible: la lista se mantiene junto al dispatcher.
                    "devices" => Ok(Value::cadena(DEVICE_CATALOG.join("\n"))),
                    // ── 23-nov-2026: $DEVICE("sys:functions") — que funciones hay ──
                    //   $DEVICE("sys:functions")        -> "nombre" por linea
                    //   $DEVICE("sys:functions","$TEXT") -> sugerencia o ""
                    //
                    // Existe por el mismo motivo que sys:devices: media docena
                    // de bugs eran funciones MUMPS clasicas que M-Light NO
                    // tiene ($TEXT, $ZCONVERT, $ZDATE). Sin esto habia que
                    // leer vm.rs para descubrirlo.
                    "functions" | "funcs" => {
                        let want = args.first().map(|v| v.as_string()).unwrap_or_default();
                        if want.trim().is_empty() {
                            Ok(Value::cadena(crate::vm::FUNCIONES.join("\n")))
                        } else {
                            Ok(Value::cadena(
                                crate::vm::sugerir_funcion(want.trim())
                                    .unwrap_or("")
                                    .to_string(),
                            ))
                        }
                    }
                    "has" => {
                        let want = args.first().map(|v| v.as_string()).unwrap_or_default();
                        let want = want.trim().to_ascii_lowercase();
                        if want.is_empty() {
                            return Err("uso: $DEVICE(\"sys:has\",\"device:accion\")".to_string());
                        }
                        let exists = DEVICE_CATALOG
                            .iter()
                            .any(|e| e.eq_ignore_ascii_case(&want));
                        Ok(Value::cadena(if exists { "1" } else { "0" }))
                    }
                    // 03-oct-2026: lista de procesos para el %SS (estilo MSM):
                    //   $DEVICE("sys:ps")        -> todos: pid|comm|rss|estado|ticks
                    //   $DEVICE("sys:ps","10")   -> los 10 que mas memoria usan
                    "ps" => {
                        let n: usize = args
                            .first()
                            .and_then(|v| match v {
                                Value::String(t) => t.parse().ok(),
                                _ => None,
                            })
                            .unwrap_or(0);
                        if n > 0 {
                            Ok(Value::cadena(sys_ps_top(n)))
                        } else {
                            Ok(Value::cadena(sys_ps()))
                        }
                    }
                    // 04-oct-2026: procesos M del motor (fibers background del pool).
                    //   $DEVICE("sys:mvm")     -> "id|estado" por proceso (RUN/OK/ERR)
                    //   $DEVICE("sys:mvm","n") -> igual pero solo el CONTADOR: "vivos=N"
                    "mvm" => {
                        // En wasm32 no hay pool de hilos: global_bg_pool() usa
                        // std::thread::spawn y PANICABA con "RuntimeError:
                        // unreachable", que rompe el módulo JS entero. Mismo
                        // patrón que sys:top y fiber:bg (22-nov-2026).
                        #[cfg(target_arch = "wasm32")]
                        {
                            let _ = &args;
                            Ok(Value::cadena(
                                "vivos=0;note=sin hilos en wasm (el pool de fibers bg no existe en el navegador)"
                                    .to_string(),
                            ))
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            if args.first().is_some() {
                                Ok(Value::cadena(format!("vivos={}", global_bg_pool().count())))
                            } else {
                                Ok(Value::cadena(global_bg_pool().list()))
                            }
                        }
                    }
                    // ── Accion SYS desconocida ──
                    // NO se devuelve Err: en M no hay try/catch, y una accion que
                    // falte ABORTARIA la rutina entera que la llama en un W (p.ej.
                    // %SS en una ISO con binario viejo). Se devuelve texto VACIO,
                    // como hace hw.rs con un fichero /sys ausente. La pista de que
                    // la accion no existe queda en ^SYSERR(<accion>), consultable.
                    _ => {
                        let _ = self.set(
                            "SYSERR",
                            &[Subscript::String(action.to_string())],
                            Value::cadena(format!("sys:{} desconocida (binario viejo?)", action)),
                        );
                        Ok(Value::cadena(String::new()))
                    }
                }
            }
            "pdb" => {
                // Censo de la base: qué espacios hay, cuántas claves, hasta qué
                // profundidad y cuántos bytes. SOLO agregados: es lo que se puede
                // enseñar de un nodo ajeno sin filtrar contenido. Los namespaces
                // de sistema no publican ni el nombre de sus claves de nivel 1.
                match action {
                    "censo" => {
                        const SISTEMA: [&str; 6] =
                            ["CONFIG", "SYS", "FLOTA", "LLMKEY", "NODOS", "SECRETS"];
                        let entradas =
                            self.entries_reales().map_err(|e| format!("pdb:censo: {e}"))?;
                        use std::collections::BTreeMap;
                        // (claves, profundidad, bytes, muestras de nivel 1)
                        let mut por_ns: BTreeMap<String, (usize, usize, usize, Vec<String>)> =
                            BTreeMap::new();
                        for e in entradas.iter() {
                            let n1 = match e.subs.first() {
                                Some(Subscript::String(s)) => s.clone(),
                                Some(Subscript::Number(n)) => format!("{n}"),
                                None => String::new(),
                            };
                            let bytes = match &e.value {
                                Value::String(s) => s.len(),
                                _ => 8,
                            };
                            let ent =
                                por_ns.entry(e.ns.clone()).or_insert((0, 0, 0, Vec::new()));
                            ent.0 += 1;
                            ent.1 = ent.1.max(e.subs.len());
                            ent.2 += bytes;
                            if !n1.is_empty() && ent.3.len() < 10 && !ent.3.contains(&n1) {
                                ent.3.push(n1);
                            }
                        }
                        let mut out = String::new();
                        for (ns, (n, prof, bytes, nivel1)) in por_ns.iter() {
                            let sis = SISTEMA.contains(&ns.as_str());
                            let nivel = if sis {
                                "(sistema: solo agregados)".to_string()
                            } else {
                                nivel1.join(",")
                            };
                            out.push_str(&format!(
                                "ns={ns} claves={n} prof={prof} bytes={bytes} nivel1={nivel}\n"
                            ));
                        }
                        out.push_str(&format!(
                            "total_ns={} total_claves={}\n",
                            por_ns.len(),
                            entradas.len()
                        ));
                        Ok(Value::cadena(out))
                    }
                    // `$DEVICE("pdb:json",<ns>,<sub>…[,"crudo"])` -> JSON escapado por Rust.
                    // Necesario para las rutas dinámicas de lumen-inmo: en M no hay escape
                    // ($TR es 1-a-1) y el bucle agotó la memoria (25-dic-2026).
                    "json" => crate::pdb_json::call(self, &args),
                    "jsonv" => crate::pdb_json::call_valor(self, &args),
                    "jsonarr" => crate::pdb_json::call_array(self, &args),
                    otro => Err(format!("pdb:{otro} no existe (usa pdb:censo)")),
                }
            }
            "rag" => {
                // ── F7 (14-sep-2026): RAG local TF-IDF sobre ^RAG("doc",id,…) ──
                //   $DEVICE("rag:query","pregunta",[ns="RAG"],[k=4]) → líneas "— [id] …"
                //   $DEVICE("rag:stats",[ns])                         → "docs=N;chars=M"
                match action {
                    "query" => Ok(Value::cadena(rag_query(self, &args))),
                    // 5-dic-2026: índice invertido. `query:idx` nunca cae al
                    // scan y `query:scan` nunca usa el índice → A/B de paridad.
                    "query:idx" => Ok(Value::cadena(rag_query_idx_solo(self, &args))),
                    "query:scan" => Ok(Value::cadena(rag_query_scan(self, &args))),
                    "bench" => Ok(Value::cadena(rag_bench(self, &args))),
                    "index:build" => Ok(Value::cadena(rag_index_build(self, &args))),
                    "index:stats" => Ok(Value::cadena(rag_index_stats(self, &args))),
                    "stats" => Ok(Value::cadena(rag_stats(self, &args))),
                    // 19-dic-2026 (ADR-010 D1): fichas por documento, para listar una
                    // familia sin depender de la busqueda.
                    "docs" => Ok(Value::cadena(rag_docs_lista(self, &args))),
                    // 21-nov-2026: busqueda VECTORIAL (coseno sobre vectores
                    // precalculados fuera del motor y cargados como datos)
                    "embed" => Ok(Value::cadena(rag_embed(self, &args))),
                    "embed:stats" => Ok(Value::cadena(rag_embed_stats(self, &args))),
                    _ => Err(format!("Unknown RAG action: {action}")),
                }
            }
            #[cfg(feature = "ssh")]
            "ssh" => {
                // ── PoC 16-sep-2026: manos SSH del nodo (cliente ssh del sistema) ──
                //   $DEVICE("ssh:exec","user@host","comando",[timeout_s]) → salida combinada
                match action {
                    "exec" => crate::ssh::ssh_exec(self, &args),
                    _ => Err(format!("Unknown SSH action: {action}")),
                }
            }
            // ── 25-dic-2026: shell:exec — ejecutar un binario del sistema ───
            // Para lo que NO debe portarse a M (agregaciones en Python, geo_gpu…).
            // Lista de permitidos OBLIGATORIA: ^CONFIG("shell_allow")="python,otro"
            //   $DEVICE("shell:exec","python","-c",codigo[,timeout_s])
            "shell" => {
                match action {
                    "exec" => crate::shell::shell_exec(self, &args),
                    _ => Err(format!("Unknown SHELL action: {action} (exec)")),
                }
            }
            // ── 28-dic-2026: py:call — PYTHON CALIENTE (un proceso por tarjeta,
            // reutilizado entre peticiones; 10 min sin uso -> se apaga).
            //   $DEVICE("py:call","<tarjeta>","<metodo>","<query>","<cuerpo>",[timeout_s])
            //   $DEVICE("py:status") -> qué hay caliente y desde cuándo
            // Motivo medido: shell:exec arranca Python en cada llamada -> 1,32 s
            // por peticion (import inmo_api + arranque) aunque este cacheada.
            // 29-dic-2026: para wasm no hay SHM/proceso hijo: el device existe pero
            // responde un error claro (antes el modulo ni compilaba en wasm32).
            #[cfg(not(target_arch = "wasm32"))]
            "py" => match action {
                "call" => crate::pyc::py_call(self, &args),
                "status" => crate::pyc::py_status(),
                _ => Err(format!("Unknown PY action: {action} (call|status)")),
            },
            #[cfg(target_arch = "wasm32")]
            "py" => Err("py:call no existe en wasm (necesita SHM y un proceso hijo)".to_string()),
            // ── 28-dic-2026: ext:* — LIBRERÍAS NATIVAS C/C++ desde M ────────
            //   $DEVICE("ext:call","<lib>:<func>",arg1,…)  C puro con punteros
            //   $DEVICE("ext:list","<lib>")                manifiesto (lumen_ext_info)
            //   $DEVICE("ext:info")                        librerías cargadas
            // Allowlist OBLIGATORIA: ^CONFIG("ext_allow")="suma,cuda"
            // ruta: ^CONFIG("ext_<lib>")="C:\LUMEN\ext\suma.dll"
            #[cfg(not(target_arch = "wasm32"))]
            "ext" => match action {
                "call" => crate::ext::ext_call(self, &args),
                "list" => crate::ext::ext_list(self, &args),
                "info" => crate::ext::ext_info(&args),
                _ => Err(format!("Unknown EXT action: {action} (call|list|info)")),
            },
            #[cfg(target_arch = "wasm32")]
            "ext" => Err("ext:* no existe en wasm (necesita librerias nativas .dll/.so)".to_string()),
            #[cfg(feature = "zroutines")]
            "zroutines" => {
                // ── 17-sep-2026: ZS estilo MSM — «grabar rutinas» desde M ──
                //   $DEVICE("zroutines","save",BUF,[DEST]) → routines/DEST.m + recarga
                crate::zroutines::zroutines_device(self, action, &args)
            }
            #[cfg(not(target_arch = "wasm32"))]
            "hw" => {
                // ── 02-oct-2026: HARDWARE FISICO por M (solo /sys, sin deps) ──
                //   $DEVICE("hw:list")   · hw:temp · hw:rfkill[,unblock]
                //   $DEVICE("hw:net","iface") · hw:battery
                // Es tambien el utillaje para depurar la WiFi por telnet.
                crate::hw::hw_device(action, &args)
            }
            // ── 04-oct-2026 (DISENO-4): AUDIO / IMAGEN / CAMARA por $DEVICE ──
            //   $DEVICE("audio:info|play|rec|vol|say")  -> el voicebot
            //   $DEVICE("img:info|read|make")           -> ITT (leer) / TTI (crear)
            //   $DEVICE("cam:list|grab|stream|frame")   -> camara local o IP (red)
            #[cfg(not(target_arch = "wasm32"))]
            "audio" | "img" | "cam" => crate::av::av_device(device, action, &args),
            #[cfg(feature = "spawn")]
            "spawn" => {
                // ── 18-sep-2026: sandbox — el nodo se auto-lanza en hijo con timeout ──
                //   $DEVICE("spawn","run","<codigo M>",[timeout_s]) → exit/salida/TIMEOUT
                crate::spawn::spawn_device(self, action, &args)
            }
            // ── 04-oct-2026: CONTROL DE JOBS (DISENO VISION-Y-CONTROL) ──
            // Las «señales» de LUMEN OS. Un job = un fiber del pool (sys:mvm).
            //   $DEVICE("kill",ID)        -> mata el job ID (SIGTERM)
            //   $DEVICE("kill","all")     -> mata TODOS (broadcast de kill)
            //   $DEVICE("jobs")           -> alias de sys:mvm (lista de procesos)
            "kill" => {
                let a = args.first().map(|v| v.as_string()).unwrap_or_default();
                if a.trim().eq_ignore_ascii_case("all") {
                    let n = global_bg_pool().kill_all();
                    Ok(Value::cadena(format!("matados={n}")))
                } else if a.trim().is_empty() {
                    Err("kill: uso $DEVICE(\"kill\",ID|\"all\")".to_string())
                } else {
                    match a.trim().parse::<u64>() {
                        Ok(id) => {
                            let n = global_bg_pool().kill(id);
                            Ok(Value::cadena(if n > 0 {
                                format!("job {id} matado")
                            } else {
                                format!("job {id} no existe")
                            }))
                        }
                        Err(_) => Err(format!("kill: id invalido '{}'", a.trim())),
                    }
                }
            }
            "jobs" => Ok(Value::cadena(global_bg_pool().list())),
            // ── 04-oct-2026: TOOLS — el catalogo que el LLM LLAMA (DISENO-4) ──
            // El motor NO ejecuta la tool (eso lo hace la rutina M %AGENTE, para
            // trazabilidad). Aqui solo se EXPONE el catalogo y su schema:
            //   $DEVICE("tool:list")            -> "nombre|descripcion" por tool
            //   $DEVICE("tool:list","g:NS")     -> idem leyendo el catalogo de ^NS
            //   $DEVICE("tool:list","r:RTN")    -> idem con RTN devolviendo "nombre|desc" por linea
            //   $DEVICE("tool:describe",NOMBRE) -> JSON schema (formato OpenAI function)
            // La fuente es ^TOOLS (datos) => se amplia sin recompilar, como ^GUIA/^HELP.
            "tool" => {
                match action {
                    "list" => Ok(Value::cadena(tools_list(self, &args))),
                    "describe" => Ok(Value::cadena(tools_describe(self, &args))),
                    _ => Err(format!("Unknown TOOL action: {action} (list|describe)")),
                }
            }
            // ── 04-oct-2026: JSON — leer un campo de un JSON por ruta (DISENO-4) ──
            // M-Light no traga JSON a mano; el bucle de %AGENTE lo necesita para
            // leer lo que devuelve llm:tools. Ruta con puntos y [i] para arrays:
            //   $DEVICE("json:get",JSON,"kind")            -> "tool" | "text" | "err"
            //   $DEVICE("json:get",JSON,"calls[0].name")   -> nombre de la 1a tool
            //   $DEVICE("json:get",JSON,"calls[0].args")   -> sus argumentos (string)
            //   $DEVICE("json:get",JSON,"content")         -> el texto
            //   $DEVICE("json:count",JSON,"calls")         -> cuantas tools pide
            // ── 04-nov-2026: TEXTO — normalización que M no puede hacer sola ──
            //   $DEVICE("text:ascii","Análisis de Mercado") -> "analisis de mercado"
            // Quita diacríticos latinos y baja a minúsculas. Lo necesita la
            // detección de dominios de Smith (equivalente a unicodedata.NFKD,
            // que M-Light no tiene) y sirve para búsqueda y normalización.
            "text" => {
                match action {
                    "normalize" | "ascii" => Ok(Value::cadena(text_normalize(&args))),
                    _ => Err(format!("Unknown TEXT action: {action} (normalize)")),
                }
            }
            // ── 04-nov-2026: FIBER await BLOQUEANTE (sin yield) ──
            //   $DEVICE("fiber:await", id, [timeout_ms])       -> resultado | ""
            //   $DEVICE("fiber:await_all", "id1,id2,...", [ms]) -> JSON con todos
            //
            // `$FIBER("join")` hace YIELD (suspende el VM y devuelve al host), asi
            // que una rutina M no puede recoger sus propios fibers: no hay hilo
            // donde reintentar. Este device espera BLOQUEANDO el hilo llamante, y
            // es seguro porque los fibers corren en threads propios: bloquear aqui
            // no impide que los workers resuelvan.
            "fiber" => {
                let timeout = args.get(1).map(|v| v.as_number() as u64).unwrap_or(120_000);
                match action {
                    "await" => {
                        let id = args.first().map(|v| v.as_number() as u64).unwrap_or(0);
                        match crate::fiber_await::await_fiber(self, id, timeout)? {
                            Some(v) => Ok(Value::cadena(v)),
                            None => Ok(Value::cadena(String::new())), // vencido
                        }
                    }
                    "await_all" => {
                        let lista = args.first().map(|v| v.as_string()).unwrap_or_default();
                        let ids: Vec<u64> = lista
                            .split(',')
                            .filter_map(|s| s.trim().parse::<u64>().ok())
                            .collect();
                        if ids.is_empty() {
                            return Err(
                                "uso: $DEVICE(\"fiber:await_all\",\"id1,id2,...\",[timeout_ms])"
                                    .to_string(),
                            );
                        }
                        Ok(Value::cadena(crate::fiber_await::await_many(self, &ids, timeout)?))
                    }
                    _ => Err(format!("Unknown FIBER action: {action} (await|await_all)")),
                }
            }
            "json" => {
                match action {
                    "get" => Ok(Value::cadena(json_get(&args))),
                    "count" => Ok(Value::cadena(json_count(&args))),
                    "set" => Ok(Value::cadena(json_set(&args))),
                    "del" => Ok(Value::cadena(json_del(&args))),
                    _ => Err(format!("Unknown JSON action: {action} (get|count|set|del)")),
                }
            }
            // ── 04-nov-2026: SQL externo (SOLO LECTURA por defecto) ──
            // Conexiones declaradas en ^CONFIG("sql",<nombre>,url[|mode]).
            //   $DEVICE("sql:query","ventas","SELECT ...")  → {columns,rows,count}
            //   $DEVICE("sql:exec","ventas","INSERT ...")   → exige mode="rw"
            // El MVM no lleva driver por motor: solo SQLite (rusqlite ya
            // compilado). Postgres/Mongo/Redis van por http:* o MCP.
            "sql" => {
                let nombre = args.first().map(|v| v.as_string()).unwrap_or_default();
                if nombre.trim().is_empty() {
                    return Err(
                        "uso: $DEVICE(\"sql:query\",\"<conexion>\",\"<SQL>\")".to_string()
                    );
                }
                let sql = args.get(1).map(|v| v.as_string()).unwrap_or_default();
                let write = match action {
                    "query" => false,
                    "exec" => true,
                    _ => {
                        return Err(format!(
                            "Unknown SQL action: {action} (query|exec)"
                        ))
                    }
                };
                let max_rows = args.get(2).map(|v| v.as_number() as usize).unwrap_or(100);
                match crate::sql_device::run_query(self, &nombre, &sql, write, max_rows) {
                    Ok(j) => Ok(Value::cadena(j.to_string())),
                    Err(e) => Err(e),
                }
            }
            #[cfg(feature = "minreq")]
            // ── WEB device (23-nov-2026): $DEVICE("web:fetch", url) ──────────
            //
            // Lee una URL y devuelve TEXTO LIMPIO (HTML sin etiquetas, o el
            // JSON tal cual si lo es). Pensado para que un LLM pueda comentar
            // una página o un repo.
            //
            // POR QUE UN DEVICE NUEVO Y NO `http:get`:
            //  - `http:get` devuelve {"body": "..."} con el JSON escapado
            //    dentro de otro JSON: el modelo recibe ruido.
            //  - En el navegador `http:get` NO EXISTE: `minreq` no compila a
            //    wasm32 (la funcion es un stub que devuelve error). Aqui se
            //    delega en el HOST, igual que llm:call, para que el mismo M
            //    funcione en los dos entornos.
            //
            // En el navegador el host es JS y llama a /api/fetch (Function de
            // Cloudflare con lista blanca cerrada). En el nodo se usa
            // http:get directamente, con su ssrf_guard.
            "web" => {
                let url = args.first().map(|v| v.as_string()).unwrap_or_default();
                if url.trim().is_empty() {
                    return Err("uso: $DEVICE(\"web:fetch\",\"https://...\")".to_string());
                }
                match action {
                    "fetch" | "get" | "read" => web_fetch(&url),
                    _ => Err(format!("Unknown web action: {action}. Usa: fetch")),
                }
            }
            "search" => {
                // $DEVICE("search:web", query, [n], [include_answer]) → búsqueda web
                // (endpoint estilo Tavily configurable por env, ver search_web).
                //
                // `search_web` solo existe con la feature `minreq`, que NO se
                // compila a wasm32. Sin este cfg el build WASM reventaba con
                // "cannot find function search_web" (medido 23-nov-2026, al
                // añadir web:fetch y tocar este dispatcher).
                #[cfg(feature = "minreq")]
                {
                    match action {
                        "web" | "call" => search_web(&args),
                        "text" => search_web_text(&args),
                        _ => Err(format!("Unknown SEARCH action: {action}")),
                    }
                }
                #[cfg(not(feature = "minreq"))]
                {
                    let _ = action;
                    Err("search:web no disponible en este build (feature minreq off). \
                         En el navegador, usa POST /api/fetch del sitio."
                        .to_string())
                }
            }
            // ── Descubrimiento (ADR-004, 7-dic-2026) ─────────────────────────
            //   $DEVICE("lan:ip")                         → IP local de salida
            //   $DEVICE("lan:anunciar","id=NODO|port=8140")→ "ok" (anuncio v2 FIRMADO)
            //   $DEVICE("lan:descubrir",[segundos])        → "id=..|ip=..|port=..|cap=..~…"
            //
            // El protocolo por debajo es el del ADR-004 (multicast, payload
            // binario firmado con capacidades), no el broadcast de texto viejo.
            // Se mantienen los nombres de acción para no romper rutinas.
            #[cfg(feature = "flota")]
            "lan" => {
                let grupo = lumen_flota::descubrir::GRUPO_POR_DEFECTO;
                let iface = std::env::var("LUMEN_LAN_IFACE")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(crate::red::ip_local);
                match action {
                    "ip" | "mi_ip" => Ok(Value::cadena(crate::red::ip_local())),
                    "anunciar" | "anuncia" | "broadcast" => {
                        let campos = args.first().map(|v| v.as_string()).unwrap_or_default();
                        // Compatibilidad: acepta "id=NODO|port=8140|..." o sólo "NODO".
                        let mut id = campos.trim().to_string();
                        let mut puerto: u16 = 0;
                        for trozo in campos.split('|') {
                            if let Some((k, v)) = trozo.split_once('=') {
                                match k.trim() {
                                    "id" => id = v.trim().to_string(),
                                    "port" | "puerto" => {
                                        puerto = v.trim().parse().unwrap_or(0)
                                    }
                                    _ => {}
                                }
                            }
                        }
                        if id.is_empty() || id.contains('=') {
                            return Err(
                                "uso: $DEVICE(\"lan:anunciar\",\"id=NODO|port=8140\")".to_string(),
                            );
                        }
                        let cap_txt = std::env::var("LUMEN_NET_CAP")
                            .unwrap_or_else(|_| "mvm,llm.serve,mcp.client".to_string());
                        let cap = lumen_flota::anuncio::cap::desde_nombres(&cap_txt)
                            .map_err(|e| format!("lan: LUMEN_NET_CAP: {e}"))?;
                        let ruta = std::env::var("LUMEN_CLAVE")
                            .unwrap_or_else(|_| "clave.key".to_string());
                        let (yo, _creada) = lumen_flota::identidad::Identidad::cargar_o_crear(&ruta)
                            .map_err(|e| format!("lan: clave {ruta}: {e}"))?;
                        let ip = lumen_flota::descubrir::interfaz_v4(&iface)
                            .unwrap_or(std::net::Ipv4Addr::UNSPECIFIED);
                        let ts = lumen_flota::servicio_anuncio::epoch_s();
                        let a = lumen_flota::anuncio::Anuncio::firmado(
                            &id, &yo, puerto, cap, ts, ts, ip,
                        )
                        .map_err(|e| format!("lan: {e}"))?;
                        let d = lumen_flota::descubrir::Descubrimiento::unirse(grupo, &iface)
                            .map_err(|e| format!("lan: {e}"))?;
                        d.anunciar_payload(&a.a_bytes())
                            .map_err(|e| format!("lan: {e}"))?;
                        Ok(Value::cadena("ok".to_string()))
                    }
                    "descubrir" | "descubre" | "buscar" => {
                        let segs: u64 = args
                            .first()
                            .map(|v| v.as_string())
                            .unwrap_or_default()
                            .trim()
                            .parse()
                            .unwrap_or(3)
                            .max(1);
                        let mut d = lumen_flota::descubrir::Descubrimiento::unirse(grupo, &iface)
                            .map_err(|e| format!("lan: {e}"))?;
                        let mut estado = lumen_flota::servicio_anuncio::Estado::nuevo();
                        let fin = std::time::Instant::now() + std::time::Duration::from_secs(segs);
                        let mut vistos: Vec<String> = Vec::new();
                        while std::time::Instant::now() < fin {
                            match d.recibir_crudo() {
                                Ok(Some((payload, origen))) => {
                                    let ahora = lumen_flota::servicio_anuncio::epoch_s();
                                    if let lumen_flota::servicio_anuncio::Resultado::Valido(a) =
                                        estado.procesar(&payload, ahora)
                                    {
                                        vistos.push(format!(
                                            "id={}|ip={}|port={}|cap={}",
                                            a.id,
                                            origen.ip(),
                                            a.puerto,
                                            lumen_flota::anuncio::cap::lista(a.cap)
                                        ));
                                    }
                                }
                                Ok(None) => {
                                    std::thread::sleep(std::time::Duration::from_millis(50))
                                }
                                Err(_) => break,
                            }
                        }
                        Ok(Value::cadena(vistos.join("~")))
                    }
                    _ => Err(format!("Unknown LAN action: {action}")),
                }
            }
            #[cfg(not(feature = "flota"))]
            "lan" => Err("lan: descubrimiento no disponible en este build \
                          (compilado sin la feature \"flota\", como el build WASM)."
                .to_string()),
            "ddp" => {
                match action {
                    // ── F2 (14-sep-2026): DDP HTTP+HMAC contra el hub vm_api (:8081) ──
                    //   $DEVICE("ddp:health")                       → JSON de /ddp/health
                    //   $DEVICE("ddp:pull","NS",[limit],[depth])    → trae y APLICA local, devuelve nº
                    //   $DEVICE("ddp:push","NS")                    → sube el subárbol local
                    // Firma legacy ts+data+key (epoch seg): GET firma path+query; POST firma body.
                    "health" => {
                        let (peer, key, nodo) = ddp_cfg(self)?;
                        let (status, body) =
                            crate::ddp_client::get_signed_id(&peer, "/ddp/health", &key, &nodo)?;
                        if status != 200 {
                            return Err(format!(
                                "DDP health HTTP {status}: {}",
                                body.chars().take(200).collect::<String>()
                            ));
                        }
                        Ok(Value::cadena(body))
                    }
                    "pull" => {
                        let ns = args.first().map(|v| v.as_string()).unwrap_or_default();
                        if ns.is_empty() {
                            return Err(
                                "uso: $DEVICE(\"ddp:pull\",\"NS\",[limit],[depth],[prefix])"
                                    .to_string()
                            );
                        }
                        // ⚠️ FIX 24-sep-2026 (QA LUMEN OS): el pull traía 500 por defecto y
                        // `limit<=0` TAMBIÉN daba 500 → pérdida SILENCIOSA en namespaces
                        // grandes (3000 filas → 549, diciendo OK). Ahora: limit<=0 = TODAS,
                        // paginando con offset (el hub ya lo soporta y devuelve `total`).
                        let limit_req = args.get(1).map(|v| v.as_number() as i64).unwrap_or(0);
                        let depth = args.get(2).map(|v| v.as_number() as i64).unwrap_or(-1);
                        // Namespace por nodo: prefijo para traer SOLO un subarbol
                        // (^NODO("<id>") = memoria propia del nodo).
                        let prefijo = args.get(3).map(|v| v.as_string()).unwrap_or_default();
                        let (peer, key, nodo) = ddp_cfg(self)?;
                        let pagina: i64 = if limit_req > 0 { limit_req.min(1000) } else { 1000 };
                        let tope: Option<i64> = if limit_req > 0 { Some(limit_req) } else { None };
                        let mut offset: i64 = 0;
                        let mut applied = 0usize;
                        let mut skipped = 0usize;
                        let mut total_hub: i64 = -1;
                        loop {
                        let path = if prefijo.is_empty() {
                            format!(
                                "/ddp/pull?ns={}&limit={}&offset={}&depth={}",
                                crate::ddp_client::urlenc(&ns),
                                pagina,
                                offset,
                                depth
                            )
                        } else {
                            format!(
                                "/ddp/pull?ns={}&limit={}&offset={}&depth={}&prefix={}",
                                crate::ddp_client::urlenc(&ns),
                                pagina,
                                offset,
                                depth,
                                crate::ddp_client::urlenc(&prefijo)
                            )
                        };
                        let (status, body) =
                            crate::ddp_client::get_signed_id(&peer, &path, &key, &nodo)?;
                        if status != 200 {
                            return Err(format!(
                                "DDP pull HTTP {status}: {}",
                                body.chars().take(200).collect::<String>()
                            ));
                        }
                        let parsed: serde_json::Value = serde_json::from_str(&body)
                            .map_err(|e| format!("DDP pull: JSON inválido: {e}"))?;
                        if total_hub < 0 {
                            total_hub = parsed.get("total").and_then(|t| t.as_i64()).unwrap_or(-1);
                        }
                        let entries = parsed
                            .get("entries")
                            .and_then(|e| e.as_array())
                            .cloned()
                            .unwrap_or_default();
                        let n_lote = entries.len();
                        for e in entries {
                            let ens = e
                                .get("ns")
                                .and_then(|x| x.as_str())
                                .unwrap_or(ns.as_str())
                                .to_string();
                            let val = e
                                .get("value")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .to_string();
                            if val.is_empty() {
                                skipped += 1;
                                continue;
                            }
                            let subs: Vec<Subscript> = e
                                .get("subs")
                                .and_then(|x| x.as_array())
                                .map(|arr| {
                                    arr.iter()
                                        .map(|s| {
                                            Subscript::String(
                                                s.as_str().unwrap_or("").to_string(),
                                            )
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            self.set(&ens, &subs, Value::cadena(val))
                                .map_err(|err| format!("DDP pull set: {err}"))?;
                            applied += 1;
                        }
                        // ¿Hay más páginas? Corte por lote incompleto, por tope pedido
                        // por el usuario, o por el `total` del hub (así también funciona
                        // con hubs antiguos que no devuelvan `total`).
                        offset += n_lote as i64;
                        if n_lote < pagina as usize {
                            break;
                        }
                        if let Some(t) = tope {
                            if offset >= t {
                                break;
                            }
                        }
                        if total_hub >= 0 && offset >= total_hub {
                            break;
                        }
                        }
                        Ok(Value::cadena(format!(
                            "{applied} aplicadas (skip {skipped}) · hub: {total_hub} entradas"
                        )))
                    }
                    "push" => {
                        let ns = args.first().map(|v| v.as_string()).unwrap_or_default();
                        if ns.is_empty() {
                            return Err("uso: $DEVICE(\"ddp:push\",\"NS\")".to_string());
                        }
                        let (peer, key, nodo) = ddp_cfg(self)?;
                        // ⚠️ FIX 24-sep-2026 (QA LUMEN OS): antes cortaba en 1000 entradas
                        // SIN AVISAR (3000 filas → subía 1000 y respondía success). Ahora se
                        // recolecta el namespace completo y se envía PAGINADO; el hub hace
                        // INSERT OR REPLACE por entrada, así que por lotes es seguro.
                        let mut todas: Vec<serde_json::Value> = Vec::new();
                        for entry in self.entries().iter() {
                            let (ens, subs, val) = (&entry.ns, &entry.subs, &entry.value);
                            if ens != &ns {
                                continue;
                            }
                            let sv: Vec<String> = subs.iter().map(sub_text).collect();
                            todas.push(serde_json::json!({"subs": sv, "value": val.as_string()}));
                        }
                        let total = todas.len();
                        let mut enviadas = 0usize;
                        for lote in todas.chunks(1000) {
                            let body = serde_json::json!({"ns": ns.clone(), "entries": lote})
                                .to_string();
                            let (status, resp) =
                                crate::ddp_client::post_signed_id(&peer, "/ddp/push", &body, &key, &nodo)?;
                            if status != 200 {
                                // Se avisa del envío PARCIAL: no se oculta un fallo a mitad.
                                return Err(format!(
                                    "DDP push HTTP {status} tras enviar {enviadas}/{total}: {}",
                                    resp.chars().take(200).collect::<String>()
                                ));
                            }
                            enviadas += lote.len();
                        }
                        Ok(Value::cadena(format!(
                            "{{\"success\":true,\"enviadas\":{enviadas},\"total\":{total}}}"
                        )))
                    }
                    // F2c: estado/limpieza de la caché de referencias
                    "cache" => {
                        let sub = args.first().map(|v| v.as_string()).unwrap_or_default();
                        match sub.as_str() {
                            "" | "stats" => {
                                let s = match self.remote_cache.lock() {
                                    Ok(c) => c.stats(),
                                    Err(_) => "cache bloqueada".to_string(),
                                };
                                Ok(Value::cadena(s))
                            }
                            "clear" => {
                                let n = match self.remote_cache.lock() {
                                    Ok(mut c) => c.clear(),
                                    Err(_) => 0,
                                };
                                Ok(Value::cadena(format!("cache limpiada ({n} chunks)")))
                            }
                            other => Err(format!("Unknown DDP cache action: {other}")),
                        }
                    }
                    // ── F5 (14-sep-2026): "voz prestada" ──
                    // El nodo habla con un agente del ecosistema vía el hub:
                    // POST /ddp/agent/chat (HMAC body) → el hub resuelve el
                    // agente en ^AGENTES("routing") y lo despacha (workers CF
                    // / modos de Poli).
                    //   $DEVICE("ddp:agent","slug","mensaje",[session]) → texto
                    "agent" => {
                        let slug = args.first().map(|v| v.as_string()).unwrap_or_default();
                        let msg = args.get(1).map(|v| v.as_string()).unwrap_or_default();
                        if slug.is_empty() || msg.is_empty() {
                            return Err(
                                "uso: $DEVICE(\"ddp:agent\",\"slug\",\"mensaje\",[session])"
                                    .to_string(),
                            );
                        }
                        let session = match args.get(2).map(|v| v.as_string()) {
                            Some(s) if !s.trim().is_empty() => s,
                            _ => "mvm-nas".to_string(),
                        };
                        let (peer, key, nodo) = ddp_cfg(self)?;
                        let body = serde_json::json!({
                            "agente": slug,
                            "mensaje": msg,
                            "session": session,
                        })
                        .to_string();
                        let (status, resp) = crate::ddp_client::post_signed_id_t(
                            &peer,
                            "/ddp/agent/chat",
                            &body,
                            &key,
                            &nodo,
                            120,
                        )?;
                        if status != 200 {
                            return Err(format!(
                                "DDP agent HTTP {status}: {}",
                                resp.chars().take(220).collect::<String>()
                            ));
                        }
                        let parsed: serde_json::Value = serde_json::from_str(&resp)
                            .map_err(|e| format!("DDP agent: JSON inválido: {e}"))?;
                        let ok = parsed
                            .get("success")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        if !ok {
                            let err = parsed
                                .get("error")
                                .and_then(|v| v.as_str())
                                .unwrap_or(resp.as_str());
                            return Err(format!(
                                "DDP agent: {}",
                                err.chars().take(220).collect::<String>()
                            ));
                        }
                        let text = parsed
                            .get("response")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        Ok(Value::cadena(text))
                    }
                    "get" => {
                        let space = args.first().map(|v| v.as_string()).unwrap_or_default();
                        let global = args.get(1).map(|v| v.as_string()).unwrap_or_default();
                        let key = args.get(2).map(|v| v.as_string()).unwrap_or_default();
                        
                        // Lookup host/port from globals
                        let sub_host = Subscript::String(format!("{}", "host"));
                        let sub_port = Subscript::String(format!("{}", "port"));
                        let key_host = [
                            Subscript::String("SPACE".to_string()),
                            Subscript::String(space.clone()),
                            sub_host,
                        ];
                        let key_port = [
                            Subscript::String("SPACE".to_string()),
                            Subscript::String(space.clone()),
                            sub_port,
                        ];
                        let host = match self.get("", &key_host) {
                            Ok(Some(Value::String(s))) => s.to_string(),
                            _ => "127.0.0.1".to_string(),
                        };
                        let port = match self.get("", &key_port) {
                            Ok(Some(Value::String(s))) => s.to_string(),
                            Ok(Some(Value::Number(n))) => n.to_string(),
                            _ => "9102".to_string(),
                        };
                        
                        let addr = format!("{}:{}", host, port);
                        match std::net::TcpStream::connect(&addr) {
                            Ok(mut stream) => {
                                use std::io::{Read, Write};
                                let req = serde_json::json!({
                                    "op": "GET",
                                    "global": global,
                                    "subs": [key]
                                }).to_string();
                                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                                let _ = stream.write_all(req.as_bytes());
                                let mut buf = Vec::new();
                                let _ = stream.read_to_end(&mut buf);
                                let txt = String::from_utf8_lossy(&buf).to_string();
                                Ok(Value::cadena(txt))
                            }
                            Err(e) => Err(format!("DDP TCP error: {e}")),
                        }
                    }
                    _ => Err(format!("Unknown DDP action: {action}")),
                }
            }
            #[cfg(feature = "minreq")]
            "agent" => {
                match action {
                    "call" | "notify" => {
                        let peer = args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        let method = args.get(1).map(|v| v.as_string()).unwrap_or_default();
                        let params = args.get(2).map(|v| v.as_string()).unwrap_or_default();
                        
                        // Lookup peer in Space Registry (^SYS("SPACE",peer,key))
                        let transport = match self.get("SYS", &[Subscript::String("SPACE".into()), Subscript::String(peer.clone()), Subscript::String("transport".into())]) {
                            Ok(Some(Value::String(s))) => s.to_string(),
                            _ => "edge".to_string(),
                        };
                        let url = match self.get("SYS", &[Subscript::String("SPACE".into()), Subscript::String(peer.clone()), Subscript::String("url".into())]) {
                            Ok(Some(Value::String(s))) => s.to_string(),
                            _ => String::new(),
                        };
                        let hmac_key = match self.get("SYS", &[Subscript::String("SPACE".into()), Subscript::String(peer.clone()), Subscript::String("hmac_key".into())]) {
                            Ok(Some(Value::String(s))) => s.to_string(),
                            _ => String::new(),
                        };
                        
                        if transport == "edge" && !url.is_empty() {
                            // Build JSON-RPC 2.0 request
                            let body = serde_json::json!({
                                "jsonrpc": "2.0",
                                "method": method,
                                "params": params,
                                "id": 1,
                            }).to_string();
                            
                            // Add HMAC auth if key is available
                            let ts_str;
                            let sig_str;
                            let (headers, body_for_req) = if !hmac_key.is_empty() {
                                use std::time::{SystemTime, UNIX_EPOCH};
                                let ts = SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_secs()
                                    .to_string();
                                let sig = hmac_sha256(&hmac_key, &format!("{ts}{body}{hmac_key}"));
                                ts_str = ts;
                                sig_str = sig;
                                (vec![
                                    ("X-DDP-Timestamp", ts_str.as_str()),
                                    ("X-DDP-HMAC", sig_str.as_str()),
                                ], body.clone())
                            } else {
                                (vec![], body.clone())
                            };
                            // RAW TCP HTTP POST (reemplaza minreq)
                            use std::io::{Read, Write};
                            let (edge_host, edge_port, edge_path) = if let Some(rest) = url.strip_prefix("http://") {
                                let (h, rest2) = rest.split_once('/').unwrap_or((rest, ""));
                                let p = if let Some(c) = h.rfind(':') { (&h[..c], h[c+1..].to_string()) } else { (h, "80".to_string()) };
                                (p.0.to_string(), p.1, format!("/{rest2}"))
                            } else {
                                // HTTPS or other: keep using minreq for TLS
                                let resp = minreq::post(&url)
                                    .with_header("Content-Type", "application/json");
                                let resp = headers.iter().fold(resp, |r, (k,v)| r.with_header(*k, *v));
                                let resp = resp.with_body(body_for_req).send()
                                    .map_err(|e| format!("AGENT {peer} POST error: {e}"))?;
                                let text = resp.as_str().unwrap_or("").to_string();
                                return if action == "notify" { Ok(Value::Bool(true)) } else { Ok(Value::cadena(text)) };
                            };
                            let edge_addr = format!("{edge_host}:{edge_port}");
                            let http_body = body_for_req;
                            let http_request = format!(
                                "POST {edge_path} HTTP/1.1\r\nHost: {edge_host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{}Connection: close\r\n\r\n{}",
                                http_body.len(),
                                headers.iter().map(|(k,v)| format!("{k}: {v}\r\n")).collect::<String>(),
                                http_body
                            );
                            match std::net::TcpStream::connect(&edge_addr) {
                                Ok(mut stream) => {
                                    let _ = stream.set_nodelay(true);
                                    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(10)));
                                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
                                    if let Err(e) = stream.write_all(http_request.as_bytes()) {
                                        Err(format!("AGENT {peer} write error: {e}"))
                                    } else {
                                        let _ = stream.flush();
                                        let mut edge_buf = [0u8; 65536];
                                        match stream.read(&mut edge_buf) {
                                            Ok(n) => {
                                                let raw = String::from_utf8_lossy(&edge_buf[..n]).to_string();
                                                // Extract body after \r\n\r\n
                                                let text = if let Some(pos) = raw.find("\r\n\r\n") {
                                                    raw[pos+4..].to_string()
                                                } else { raw };
                                                if action == "notify" {
                                                    Ok(Value::Bool(true))
                                                } else {
                                                    Ok(Value::cadena(text))
                                                }
                                            }
                                            Err(e) => Err(format!("AGENT {peer} read error: {e}"))
                                        }
                                    }
                                }
                                Err(e) => Err(format!("AGENT {peer} connect error: {e}"))
                            }
                        } else if transport == "local" {
                            // Local SHM transport: raw TCP (like DDP device)
                            use std::io::{Read, Write};
                            let (host_str, port_str) = if let Some(rest) = url.strip_prefix("tcp://") {
                                if let Some(colon) = rest.rfind(':') {
                                    let h = &rest[..colon];
                                    let p = &rest[colon+1..];
                                    (h.to_string(), p.to_string())
                                } else {
                                    (rest.to_string(), "9090".to_string())
                                }
                            } else if let Some(rest) = url.strip_prefix("http://") {
                                if let Some(colon) = rest.rfind(':') {
                                    let h = &rest[..colon];
                                    let p = rest[colon+1..].split('/').next().unwrap_or("9090");
                                    (h.to_string(), p.to_string())
                                } else {
                                    (rest.split('/').next().unwrap_or("localhost").to_string(), "9090".to_string())
                                }
                            } else {
                                ("localhost".to_string(), "9090".to_string())
                            };
                            let addr = format!("{host_str}:{port_str}");
                            let body = serde_json::json!({
                                "jsonrpc": "2.0",
                                "method": method,
                                "params": params,
                                "id": 1,
                            }).to_string();
                            match std::net::TcpStream::connect(&addr) {
                                Ok(mut stream) => {
                                    let _ = stream.set_nodelay(true);
                                    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
                                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(15)));
                                    if let Err(e) = stream.write_all(body.as_bytes()) {
                                        Err(format!("AGENT local {peer} write error: {e}"))
                                    } else {
                                        let _ = stream.flush();
                                        let mut buf = [0u8; 65536];
                                        match stream.read(&mut buf) {
                                            Ok(n) => {
                                                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                                                if action == "notify" {
                                                    Ok(Value::Bool(true))
                                                } else {
                                                    Ok(Value::cadena(text))
                                                }
                                            }
                                            Err(e) => Err(format!("AGENT local {peer} read error: {e}"))
                                        }
                                    }
                                }
                                Err(e) => Err(format!("AGENT local {peer} connect error: {e}"))
                            }
                        } else {
                            Err(format!("AGENT peer '{peer}' not found in Space Registry"))
                        }
                    }
                    "peers" => {
                        // List peers from Space Registry (^SYS("SPACE"))
                        let mut peers = Vec::new();
                        let mut cursor: Option<Subscript> = None;
                        loop {
                            match self.order("SYS", &[Subscript::String("SPACE".into())], cursor.as_ref(), 1) {
                                Ok(Some(sub)) => {
                                    if let Subscript::String(name) = &sub {
                                        let t_key = [
                                            Subscript::String("SYS".to_string()),
                                            Subscript::String("SPACE".to_string()),
                                            Subscript::String(name.clone()),
                                            Subscript::String("transport".to_string()),
                                        ];
                                        let transport = match self.get("SYS", &[Subscript::String("SPACE".into()), Subscript::String(name.clone()), Subscript::String("transport".into())]) {
                                            Ok(Some(Value::String(s))) => s.to_string(),
                                            _ => "unknown".to_string(),
                                        };
                                        peers.push(format!("{name}\t{transport}"));
                                    }
                                    cursor = Some(sub);
                                }
                                Ok(None) => break,
                                Err(_) => break,
                            }
                        }
                        Ok(Value::cadena(peers.join("\n")))
                    }
                    _ => Err(format!("Unknown LUMEN action: {action}")),
                }
            }
            #[cfg(not(feature = "minreq"))]
            "agent" => {
                Err("LUMEN device requires minreq feature".to_string())
            }
            "smith" => {
                // En wasm32 no hay hilos: `smith:orchestrate` y `smith:stream`
                // lanzan forks con std::thread::spawn, que PANICA en el navegador
                // con un `RuntimeError: unreachable` opaco (imposible de depurar
                // desde JS). Se rechazan con un error M normal.
                //
                // POR QUE IMPORTA (medido 23-nov-2026): cualquier rutina M que
                // llame a estos devices revienta el modulo entero sin decir cual
                // fue. Un error limpio dice QUE device y deja seguir.
                #[cfg(target_arch = "wasm32")]
                {
                    return Err(format!(
                        "smith:{action} no soportado en navegador (usa hilos). \
                         Usa el pipeline en M: LANZATODOS + RECOGE con llm:fork/llm:await."
                    ));
                }
                #[cfg(not(target_arch = "wasm32"))]
                match action {
                    "orchestrate" => {
                        // ── Modo legacy (bloqueante) ────────────────────────
                        let msg = args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        let domains_str = args.get(1).map(|v| v.as_string()).unwrap_or_default();
                        let domains: Vec<&str> = domains_str.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
                        if domains.is_empty() {
                            return Err("Smith: al menos 1 dominio requerido".to_string());
                        }
                        let mut results: Vec<String> = Vec::new();
                        let mut fids: Vec<(String, u64)> = Vec::new();
                        for domain in &domains {
                            let id_key = [
                                Subscript::String("PERSONALITY".to_string()),
                                Subscript::String(domain.to_string()),
                                Subscript::String("identity".to_string()),
                            ];
                            let identity = match self.get("", &id_key) {
                                Ok(Some(Value::String(s))) => s.to_string(),
                                _ => format!("Eres un asesor experto en {domain}. Responde con claridad."),
                            };
                            let prov_key = [
                                Subscript::String("PERSONALITY".to_string()),
                                Subscript::String(domain.to_string()),
                                Subscript::String("provider".to_string()),
                            ];
                            let provider = match self.get("", &prov_key) {
                                Ok(Some(Value::String(s))) if !s.is_empty() && s.as_ref() != "symbolic" => s.to_string(),
                                _ => "deepseek".to_string(),
                            };
                            let model_key = [
                                Subscript::String("PERSONALITY".to_string()),
                                Subscript::String(domain.to_string()),
                                Subscript::String("model".to_string()),
                            ];
                            let model = match self.get("", &model_key) {
                                Ok(Some(Value::String(s))) if !s.is_empty() && s.as_ref() != "0" => s.to_string(),
                                _ => "deepseek-v4-flash".to_string(),
                            };
                            match self.llm_fork(&provider, &model, &msg, &identity) {
                                Ok(fid) => fids.push((domain.to_string(), fid)),
                                Err(e) => results.push(format!("[{domain}]: ERROR: {e}")),
                            }
                        }
                        let mut pending: Vec<(String, u64)> = fids;
                        let mut attempts: u32 = 0;
                        while !pending.is_empty() && attempts < 600 {
                            attempts += 1;
                            let mut still: Vec<(String, u64)> = Vec::new();
                            for (domain, fid) in pending {
                                match self.llm_poll(fid) {
                                    Ok(Some(r)) => results.push(format!("[{domain}]: {r}")),
                                    Ok(None) => still.push((domain, fid)),
                                    Err(e) => results.push(format!("[{domain}]: ERROR: {e}")),
                                }
                            }
                            pending = still;
                            if !pending.is_empty() {
                                std::thread::sleep(std::time::Duration::from_millis(100));
                            }
                        }
                        for (domain, _) in pending {
                            results.push(format!("[{domain}]: TIMEOUT"));
                        }
                        // Síntesis: unificar resultados con LLM final
                        if results.len() <= 1 {
                            Ok(Value::cadena(
                                results.into_iter().next().unwrap_or_default()
                            ))
                        } else {
                            // Shorten each result for synthesis prompt (first 300 CHARS, not bytes)
                            use std::iter::FromIterator;
                            let short_results: Vec<String> = results.iter().map(|r| {
                                let chars: Vec<char> = r.chars().collect();
                                if chars.len() > 310 {
                                    format!("{}...", String::from_iter(&chars[..300]))
                                } else {
                                    r.clone()
                                }
                            }).collect();
                            let joined = short_results.join("\n---\n");
                            let total = results.len();
                            let syn_msg = format!(
                                "Synthesize {} expert perspectives into ONE unified, coherent response. \
                                 Find common ground and integrate viewpoints. Respond naturally:\n\n{}",
                                total, joined
                            );
                            let syn_sys = "You synthesize multiple expert perspectives into one coherent answer. \
                                Keep it concise and natural. Respond in the same language as the question.";
                            match self.llm_fork("deepseek", "deepseek-v4-flash", &syn_msg, syn_sys) {
                                Ok(syn_fid) => {
                                    let mut attempts = 0u32;
                                    let syn_result = loop {
                                        attempts += 1;
                                        match self.llm_poll(syn_fid) {
                                            Ok(Some(r)) => break r,
                                            Ok(None) if attempts < 150 => {
                                                std::thread::sleep(std::time::Duration::from_millis(100));
                                            }
                                            _ => break joined,
                                        }
                                    };
                                    Ok(Value::cadena(syn_result))
                                }
                                Err(_) => Ok(Value::cadena(joined)),
                            }
                        }
                    }
                    "stream" => {
                        // Crear nueva sesión Smith con streaming
                        let domains_str = args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        let msg = args.get(1).map(|v| v.as_string()).unwrap_or_default();
                        let domains: Vec<String> = domains_str.split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        if domains.is_empty() {
                            return Err("Smith stream: al menos 1 dominio requerido".to_string());
                        }
                        let registry = global_smith_registry();
                        let session_id = registry.create_session(&domains);
                        // Iniciar forks para cada dominio en threads separados
                        for domain in &domains {
                            let id_key = [
                                Subscript::String("PERSONALITY".to_string()),
                                Subscript::String(domain.clone()),
                                Subscript::String("identity".to_string()),
                            ];
                            let identity = match self.get("", &id_key) {
                                Ok(Some(Value::String(s))) => s.to_string(),
                                _ => format!("Eres un asesor experto en {domain}. Responde con claridad."),
                            };
                            let prov_key = [
                                Subscript::String("PERSONALITY".to_string()),
                                Subscript::String(domain.clone()),
                                Subscript::String("provider".to_string()),
                            ];
                            let provider = match self.get("", &prov_key) {
                                Ok(Some(Value::String(s))) if !s.is_empty() && s.as_ref() != "symbolic" => s.to_string(),
                                _ => "deepseek".to_string(),
                            };
                            let model_key = [
                                Subscript::String("PERSONALITY".to_string()),
                                Subscript::String(domain.clone()),
                                Subscript::String("model".to_string()),
                            ];
                            let model = match self.get("", &model_key) {
                                Ok(Some(Value::String(s))) if !s.is_empty() && s.as_ref() != "0" => s.to_string(),
                                _ => "deepseek-v4-flash".to_string(),
                            };
                            // Marcar como Pending en el coordinator
                            global_smith_registry().start_fork(session_id, domain);
                            // Fork en thread separado
                            let d = domain.clone();
                            let p = provider.clone();
                            let m = model.clone();
                            let ident = identity.clone();
                            let q = msg.to_string();
                            std::thread::spawn(move || {
                                // Emitir thinking pulse inicial
                                global_smith_registry().fork_thinking(session_id, &d, &format!("Analizando como {}...", &d));
                                match crate::host::smith_llm_call(&p, &m, &q, &ident) {
                                    Ok(response) => {
                                        global_smith_registry().fork_complete(session_id, &d, &response);
                                    }
                                    Err(e) => {
                                        global_smith_registry().fork_error(session_id, &d, &e);
                                    }
                                }
                            });
                        }
                        Ok(Value::cadena(format!("{}", session_id)))
                    }
                    "poll" => {
                        // Obtener eventos de una sesión
                        let sid_str = args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        let session_id: u64 = sid_str.parse().map_err(|_| "Smith poll: session_id inválido".to_string())?;
                        // Check timeouts first
                        global_smith_registry().check_session_timeouts(session_id);
                        match global_smith_registry().poll_session(session_id) {
                            Some(events) => {
                                let json_lines: Vec<String> = events.iter().map(|e| e.to_ndjson()).collect();
                                Ok(Value::cadena(json_lines.join("\n")))
                            }
                            None => Err(format!("Smith: sesión {} no encontrada", session_id)),
                        }
                    }
                    "collect" => {
                        // Obtener resultados finales y síntesis
                        let sid_str = args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        let session_id: u64 = sid_str.parse().map_err(|_| "Smith collect: session_id inválido".to_string())?;
                        let done = global_smith_registry().session_done(session_id).unwrap_or(true);
                        if !done {
                            return Err("Smith collect: forks aún en progreso".to_string());
                        }
                        let results = global_smith_registry().session_results(session_id).unwrap_or_default();
                        let results_str: Vec<String> = results.iter()
                            .filter_map(|r| r.response.as_ref().map(|resp| format!("[{}]: {}", r.domain, resp)))
                            .collect();
                        if results_str.is_empty() {
                            global_smith_registry().remove_session(session_id);
                            return Ok(Value::cadena("(sin resultados)".to_string()));
                        }
                        // Síntesis
                        use std::iter::FromIterator;
                        let short_results: Vec<String> = results_str.iter().map(|r| {
                            let chars: Vec<char> = r.chars().collect();
                            if chars.len() > 310 {
                                format!("{}...", String::from_iter(&chars[..300]))
                            } else {
                                r.clone()
                            }
                        }).collect();
                        let joined = short_results.join("\n---\n");
                        let total = results_str.len();
                        let syn_msg = format!(
                            "Synthesize {} expert perspectives into ONE unified, coherent response. \
                             Find common ground and integrate viewpoints. Respond naturally:\n\n{}",
                            total, joined
                        );
                        let syn_sys = "You synthesize multiple expert perspectives into one coherent answer. \
                            Keep it concise and natural.";
                        let synthesis = match self.llm_fork("deepseek", "deepseek-v4-flash", &syn_msg, syn_sys) {
                            Ok(syn_fid) => {
                                let mut attempts = 0u32;
                                loop {
                                    attempts += 1;
                                    match self.llm_poll(syn_fid) {
                                        Ok(Some(r)) => break r,
                                        Ok(None) if attempts < 150 => {
                                            std::thread::sleep(std::time::Duration::from_millis(100));
                                        }
                                        _ => break joined,
                                    }
                                }
                            }
                            Err(_) => joined.clone(),
                        };
                        global_smith_registry().set_synthesis(session_id, &synthesis);
                        global_smith_registry().remove_session(session_id);
                        Ok(Value::cadena(synthesis))
                    }
                    "status" => {
                        let sid_str = args.get(0).map(|v| v.as_string()).unwrap_or_default();
                        let session_id: u64 = sid_str.parse().unwrap_or(0);
                        if session_id == 0 {
                            Err("Smith status: session_id requerido".to_string())
                        } else {
                            match global_smith_registry().session_status(session_id) {
                                Some(status) => {
                                    let lines: Vec<String> = status.iter()
                                        .map(|(d, s, t)| format!("{}:{}:{}", d, s, if *t { "1" } else { "0" }))
                                        .collect();
                                    Ok(Value::cadena(lines.join("\n")))
                                }
                                None => Err(format!("Smith: sesión {} no encontrada", session_id)),
                            }
                        }
                    }
                    _ => Err(format!("Unknown Smith action: {action}")),
                }
            }
            "mcp" => {
                // Device MCP NATIVO — first-class en el MVM (2026-09-09).
                // Las rutinas M hablan con servidores MCP (JSON-RPC 2.0)
                // registrados en la PDB: ^SYS("MCP",<server>,url[|type|headers]).
                //   $DEVICE("mcp:list")                          → servers registrados
                //   $DEVICE("mcp:ping", server)                  → initialize
                //   $DEVICE("mcp:tools", server)                 → tools/list
                //   $DEVICE("mcp:call", server, tool, json_args) → tools/call
                if action == "list" {
                    let mut servers: Vec<String> = Vec::new();
                    let mut cursor: Option<Subscript> = None;
                    loop {
                        match self.order("SYS", &[Subscript::String("MCP".into())], cursor.as_ref(), 1) {
                            Ok(Some(sub)) => {
                                if let Subscript::String(name) = &sub {
                                    let url = match self.get("SYS", &[
                                        Subscript::String("MCP".into()),
                                        Subscript::String(name.clone()),
                                        Subscript::String("url".into()),
                                    ]) {
                                        Ok(Some(Value::String(u))) => u.to_string(),
                                        _ => String::new(),
                                    };
                                    let tipo = match self.get("SYS", &[
                                        Subscript::String("MCP".into()),
                                        Subscript::String(name.clone()),
                                        Subscript::String("type".into()),
                                    ]) {
                                        Ok(Some(Value::String(t))) => t.to_string(),
                                        _ => "http".to_string(),
                                    };
                                    let has_hmac = match self.get("SYS", &[
                                        Subscript::String("MCP".into()),
                                        Subscript::String(name.clone()),
                                        Subscript::String("hmac_key".into()),
                                    ]) {
                                        Ok(Some(Value::String(k))) => !k.is_empty(),
                                        _ => false,
                                    };
                                    let has_auth = match self.get("SYS", &[
                                        Subscript::String("MCP".into()),
                                        Subscript::String(name.clone()),
                                        Subscript::String("auth".into()),
                                    ]) {
                                        Ok(Some(Value::String(a))) => !a.is_empty(),
                                        _ => false,
                                    };
                                    servers.push(serde_json::json!({
                                        "server": name, "url": url, "type": tipo,
                                        "hmac": has_hmac, "auth": has_auth
                                    }).to_string());
                                }
                                cursor = Some(sub);
                            }
                            Ok(None) => break,
                            Err(_) => break,
                        }
                    }
                    return Ok(Value::cadena(
                        serde_json::json!({"ok": true, "servers": servers}).to_string()
                    ));
                }
                let server = args.get(0).map(|v| v.as_string()).unwrap_or_default();
                if server.trim().is_empty() {
                    return Err("MCP: server requerido (registro ^SYS(\"MCP\",server,url))".to_string());
                }
                let url = match self.get("SYS", &[
                    Subscript::String("MCP".into()),
                    Subscript::String(server.clone()),
                    Subscript::String("url".into()),
                ]) {
                    Ok(Some(Value::String(u))) if !u.trim().is_empty() => u.to_string(),
                    _ => return Err(format!("MCP: server '{server}' no registrado en ^SYS(\"MCP\")")),
                };
                let hmac_key = match self.get("SYS", &[
                    Subscript::String("MCP".into()),
                    Subscript::String(server.clone()),
                    Subscript::String("hmac_key".into()),
                ]) {
                    Ok(Some(Value::String(k))) => k.to_string(),
                    _ => String::new(),
                };
                let auth = match self.get("SYS", &[
                    Subscript::String("MCP".into()),
                    Subscript::String(server.clone()),
                    Subscript::String("auth".into()),
                ]) {
                    Ok(Some(Value::String(a))) => a.to_string(),
                    _ => String::new(),
                };
                let extra: Vec<(String, String)> = match self.get("SYS", &[
                    Subscript::String("MCP".into()),
                    Subscript::String(server.clone()),
                    Subscript::String("headers".into()),
                ]) {
                    Ok(Some(Value::String(h))) => serde_json::from_str::<serde_json::Value>(&h)
                        .ok()
                        .and_then(|v| v.as_object().cloned())
                        .map(|obj| obj.into_iter().filter_map(|(k, v)| {
                            v.as_str().map(|sv| (k, sv.to_string()))
                        }).collect::<Vec<_>>())
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                match action {
                    "run" | "ejecutar" => {
                        // Ejecución remota de una rutina `MCP*` (lista blanca) y
                        // solo si este nodo firma con una clave que el par tiene
                        // en su ^FLOTA. La firma cubre rutina+ts+seq: no se puede
                        // reutilizar para otra rutina ni repetir.
                        let rutina = args
                            .get(1)
                            .map(|v| v.as_string())
                            .unwrap_or_default()
                            .trim()
                            .to_ascii_uppercase();
                        if rutina.is_empty() {
                            return Err("uso: $DEVICE(\"mcp:run\", servidor, \"MCPRUTINA\")"
                                .to_string());
                        }
                        let ruta = std::env::var("LUMEN_CLAVE")
                            .unwrap_or_else(|_| "clave.key".to_string());
                        let (yo, _) =
                            identidad_de_nodo(&ruta)
                                .map_err(|e| format!("mcp:run: clave {ruta}: {e}"))?;
                        let clave_hex = yo.clave_publica_hex();
                        let ahora = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default();
                        let ts = ahora.as_secs();
                        let seq = ahora.as_millis() as u64;
                        let mensaje =
                            format!("MCP-RUN/v1\n{clave_hex}\n{rutina}\n{ts}\n{seq}");
                        let firma = yo.firmar_hex(mensaje.as_bytes());
                        let mut extra2 = extra.clone();
                        extra2.push(("X-Lumen-Clave".to_string(), clave_hex));
                        extra2.push(("X-Lumen-Firma".to_string(), firma));
                        extra2.push(("X-Lumen-Ts".to_string(), ts.to_string()));
                        extra2.push(("X-Lumen-Seq".to_string(), seq.to_string()));
                        mcp_http_request(
                            &url,
                            "tools/call",
                            &serde_json::json!({"name": "mcp_run", "arguments": {"routine": rutina}}),
                            &hmac_key,
                            &auth,
                            &extra2,
                        )
                    }
                    "call" => {
                        let tool = args.get(1).map(|v| v.as_string()).unwrap_or_default();
                        if tool.trim().is_empty() {
                            return Err("MCP call: tool requerida".to_string());
                        }
                        let args_json = args.get(2).map(|v| v.as_string()).unwrap_or_default();
                        let parsed: serde_json::Value = if args_json.trim().is_empty() {
                            serde_json::Value::Object(Default::default())
                        } else {
                            serde_json::from_str(&args_json)
                                .map_err(|e| format!("MCP call: args_json invalido: {e}"))?
                        };
                        // ADR-005: una llamada entre nodos se FIRMA con la misma
                        // identidad de flota que mcp:run. Sin secretos repartidos:
                        // el receptor comprueba ^FLOTA(nodo,"clave"). La firma cubre
                        // herramienta Y argumentos (forma canonica): la de pdb_censo
                        // no vale para pdb_get, ni con otros argumentos.
                        let mut extra2 = extra.clone();
                        let ruta = std::env::var("LUMEN_CLAVE")
                            .unwrap_or_else(|_| "clave.key".to_string());
                        if let Ok((yo, _)) =
                            identidad_de_nodo(&ruta)
                        {
                            let clave_hex = yo.clave_publica_hex();
                            let nodo_yo = {
                                // Misma cadena que usa el servidor para /health: el
                                // nombre vive en ^SYSINFO("nodo"), que el host siembra
                                // al arrancar. En one-shot (-e) puede no estar, así que
                                // se cae a ^SYS("NODO") y a ^CONFIG("nodo_id"); si los
                                // tres están vacíos, el receptor rechazará la firma —
                                // por eso NO se manda la cabecera vacía.
                                let de = |ns: &str, k: &str| {
                                    self.get(ns, &[Subscript::String(k.into())])
                                        .ok()
                                        .flatten()
                                        .map(|v| v.as_string().trim().to_string())
                                        .unwrap_or_default()
                                };
                                let mut n = de("SYSINFO", "nodo");
                                if n.is_empty() {
                                    n = de("SYS", "NODO");
                                }
                                if n.is_empty() {
                                    n = de("CONFIG", "nodo_id");
                                }
                                n
                            };
                            let ahora = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default();
                            let ts = ahora.as_secs();
                            let seq = ahora.as_millis() as u64;
                            let canon = serde_json::to_string(&parsed).unwrap_or_default();
                            let mensaje = format!(
                                "MCP-CALL/v1
{clave_hex}
{tool}
{canon}
{ts}
{seq}"
                            );
                            let firma = yo.firmar_hex(mensaje.as_bytes());
                            extra2.push(("X-Lumen-Clave".to_string(), clave_hex));
                            if !nodo_yo.is_empty() {
                                extra2.push(("X-Lumen-Nodo".to_string(), nodo_yo));
                            }
                            extra2.push(("X-Lumen-Firma".to_string(), firma));
                            extra2.push(("X-Lumen-Ts".to_string(), ts.to_string()));
                            extra2.push(("X-Lumen-Seq".to_string(), seq.to_string()));
                        }
                        mcp_http_request(
                            &url, "tools/call",
                            &serde_json::json!({"name": tool, "arguments": parsed}),
                            &hmac_key, &auth, &extra2,
                        )
                    }
                    "tools" => mcp_http_request(&url, "tools/list", &serde_json::json!({}), &hmac_key, &auth, &extra),
                    "ping" => mcp_http_request(&url, "initialize", &serde_json::json!({
                        "protocolVersion": "2024-11-05",
                        "capabilities": {},
                        "clientInfo": {"name": "lumen-m-light", "version": "0.1.0"},
                    }), &hmac_key, &auth, &extra),
                    _ => Err(format!("Unknown MCP action: {action} (list|ping|tools|call)")),
                }
            }

            _ => Err(format!("Device '{device}:{action}' not supported")),
        }
    }
}

// ── Smith fork helper (standalone LLM call para smith:stream threads) ──

/// Función standalone para hacer una LLM call desde un thread Smith.
/// Usa las env vars OPENROUTER_API_KEY / DEEPSEEK_API_KEY
pub fn smith_llm_call(provider: &str, model: &str, prompt: &str, system: &str) -> Result<String, String> {
    // PUERTA DEL CÍRCULO: override por ^CONFIG("llm_url_<prov>") (sembrado a env) — mismo
    // mecanismo que do_llm_call y llm_call_sync_json.
    let url_override = std::env::var(format!("LLM_URL_{}", provider.to_uppercase()))
        .ok()
        .filter(|v| !v.trim().is_empty());
    let url_own;
    let url: &str = match url_override {
        Some(u) => {
            url_own = u;
            url_own.as_str()
        }
        None => match provider.to_lowercase().as_str() {
            "openrouter" => "https://openrouter.ai/api/v1/chat/completions",
            "deepseek" => "https://api.deepseek.com/v1/chat/completions",
            "lingyi" | "zai" | "yi" | "01ai" => "https://api.lingyiwanwu.com/v1/chat/completions",
            "anthropic" => "https://api.z.ai/api/anthropic/v1/messages",
            _ => return Err(format!("unknown provider: {provider}")),
        },
    };
    let key_env = match provider.to_lowercase().as_str() {
        "openrouter" => "OPENROUTER_API_KEY",
        "deepseek" => "DEEPSEEK_API_KEY",
        "lingyi" | "zai" | "yi" | "01ai" => "LINGYI_API_KEY",
        "anthropic" => "ANTHROPIC_AUTH_TOKEN",
        _ => return Err(format!("unknown provider: {provider}")),
    };
    let api_key = std::env::var(key_env).unwrap_or_default();
    if api_key.is_empty() {
        return Err(format!("{key_env} no configurada"));
    }
    #[cfg(feature = "minreq")]
    {
        let is_anthropic = provider.to_lowercase() == "anthropic";
        
        let body = if is_anthropic {
            serde_json::json!({
                "model": model,
                "max_tokens": 4096,
                "system": system,
                "messages": [
                    {"role": "user", "content": prompt}
                ],
            })
        } else {
            serde_json::json!({
                "model": model,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": prompt}
                ],
                "max_tokens": 4096,
                "temperature": 0.7,
            })
        };
        let body_str = serde_json::to_string(&body)
            .map_err(|e| format!("JSON serialize: {e}"))?;
        
        let build = || {
            let mut req = minreq::post(url)
                .with_header("Content-Type", "application/json")
                .with_timeout(120)
                .with_body(body_str.clone());
            if is_anthropic {
                req = req.with_header("x-api-key", &api_key)
                         .with_header("anthropic-version", "2023-06-01");
            } else {
                req = req.with_header("Authorization", &format!("Bearer {api_key}"));
            }
            req
        };
        let resp = minreq_send_retry(build)
            .map_err(|e| format!("HTTP error: {e}"))?;
        if resp.status_code != 200 {
            let err_text = resp.as_str().unwrap_or("unknown");
            return Err(format!("API error {}: {}", resp.status_code, err_text));
        }
        let json: serde_json::Value = resp.json()
            .map_err(|e| format!("JSON parse: {e}"))?;
        let content = if is_anthropic {
            json["content"][0]["text"]
                .as_str()
                .unwrap_or("")
                .to_string()
        } else {
            let c = json["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or("")
                .to_string();
            if c.is_empty() {
                // Fallback: modelos reasoning (deepseek-v4-flash) agotan el presupuesto
                // en reasoning_content y dejan content vacío (finish=length).
                json["choices"][0]["message"]["reasoning_content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string()
            } else {
                c
            }
        };
        Ok(content)
    }
    #[cfg(not(feature = "minreq"))]
    {
        Err("smith_llm_call requires minreq feature".to_string())
    }
}

// ── HMAC helper ────────────────────────────────────────────────
fn hmac_sha256(key: &str, data: &str) -> String {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    type HmacSha256 = Hmac<Sha256>;
    let mut mac = HmacSha256::new_from_slice(key.as_bytes())
        .expect("HMAC key");
    mac.update(data.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

// ── SQLite helper functions ────────────────────────────────────

/// Codificar un Subscript al formato MUMPS CANÓNICO del ecosistema
/// (qpdb.py / poli_server): String → \x02 <utf8> \xff ; Number → \x01 <f64 BE 8B> ;
/// terminator final \xff. (Fix 2026-09-04: antes los números se codificaban como
/// \x01 + texto ASCII → incompatible con qpdb/Python en ambas direcciones.)
/// Codifica UN subíndice (01+IEEE nums / 02+ascii+ff strings). Orden-preservante.
/// Codificar un subíndice por su FORMA CANÓNICA, no por su tipo.
///
/// `^X(14)` y `^X("14")` tienen que escribir los mismos bytes o la misma clave
/// lógica vive dos veces en `_globals` (el defecto medido: 92 filas en maat).
/// Un texto que es número se guarda como número.
pub(crate) fn encode_one_sub(sub: &Subscript) -> Vec<u8> {
    let mut out = Vec::new();
    match sub.numero() {
        Some(v) => {
            out.push(0x01);
            out.extend_from_slice(&v.to_be_bytes());
        }
        None => {
            out.push(0x02);
            out.extend_from_slice(sub.canonico().as_bytes());
            out.push(0xFF);
        }
    }
    out
}

/// Codificación CRUDA (por tipo, sin canonicalizar). Solo para claves internas
/// que no son nombres de nodo M: el índice del RAG usa hashes hexadecimales, y
/// un hash que casualmente sea todo dígitos (`"1e5"`, `"123"`) no puede
/// convertirse en número o se mezclarían dos términos distintos del índice.
pub(crate) fn encode_one_sub_crudo(sub: &Subscript) -> Vec<u8> {
    let mut out = Vec::new();
    match sub {
        Subscript::Number(v) => {
            out.push(0x01);
            out.extend_from_slice(&v.to_be_bytes());
        }
        Subscript::String(s) => {
            out.push(0x02);
            out.extend_from_slice(s.as_bytes());
            out.push(0xFF);
        }
    }
    out
}

/// Codificar vector de subscripts a formato MUMPS binario.
pub(crate) fn encode_subkey(subs: &[Subscript]) -> Vec<u8> {
    let mut out = Vec::new();
    for sub in subs {
        out.extend(encode_one_sub(sub));
    }
    // Terminador final OBLIGATORIO del formato canónico (qpdb/poli lo escriben
    // con él). Fix 2026-09-05: sin él, las escrituras del MVM creaban subkeys
    // distintas a las de qpdb (misma clave lógica, bytes sin \xff final) →
    // duplicados en _globals por cada SET del preámbulo.
    out.push(0xFF);
    out
}

/// Decodificar subkey binaria canónica a Subscripts TIPADOS.
/// Formato: \x02 <str> \xff (string → Subscript::String, SIEMPRE string) ·
/// \x01 <f64 BE 8B> (número → Subscript::Number) · \xff suelto = terminador.
/// Legacy: \x01 + texto ASCII + \xff → Number si parsea como número.
/// Bytes desconocidos se leen como string hasta \xff (tolerancia con filas legacy).
/// Fix 2026-09-10 (bug tipos string/número): antes la salida era Vec<String> y
/// TODOS los subscripts string-numéricos se re-normalizaban con parse::<f64> al
/// insertarse → las filas escritas con subscript string "1" quedaban invisibles
/// para ^G("1") tras un reload (y colisionaban con ^G(1)).
/// Fix 2026-09-20 (incidente FF-bytes): la heurística "legacy si los 8 bytes
/// contienen 0xFF" mangleaba NÚMEROS canónicos cuyo f64 contiene un byte 0xFF
/// (los volvía String basura y cortaba enumeraciones). Nueva regla: el candidato
/// legacy (\x01 + ascii + \xff) se acepta SOLO si el texto parsea como número
/// (formato del encoder viejo); si no parsea → es canónico (8 bytes f64).
/// OJO: ante ambigüedad imposible-de-desambiguar (f64 diminutos ~1e-77 cuyos
/// bytes son dígitos ASCII) se prefiere la lectura legacy, igual que antes.
pub(crate) fn decode_subkey(subkey: &[u8]) -> Vec<Subscript> {
    let mut result = Vec::new();
    let mut i = 0;
    while i < subkey.len() {
        let (sub, n) = decode_step(&subkey[i..]);
        if let Some(s) = sub {
            // Forma canónica: una fila guardada como texto "14" (escritor
            // antiguo) se lee como el nodo 14, que es lo que dice el estándar.
            // Sin esto, cargar la base reproducía el defecto de los gemelos.
            result.push(s.canonizado());
        }
        i += n.max(1);
    }
    result
}

/// Decodificación CRUDA para la migración: conserva el tipo tal como está en
/// disco, para poder distinguir "esto era texto" de "esto ya era número".
pub(crate) fn decode_subkey_crudo(subkey: &[u8]) -> Vec<Subscript> {
    let mut result = Vec::new();
    let mut i = 0;
    while i < subkey.len() {
        let (sub, n) = decode_step(&subkey[i..]);
        if let Some(s) = sub {
            result.push(s);
        }
        i += n.max(1);
    }
    result
}

/// Un paso de decodificación: (subscript, bytes consumidos).
fn decode_step(b: &[u8]) -> (Option<Subscript>, usize) {
    if b.is_empty() {
        return (None, 1);
    }
    match b[0] {
        0x01 => {
            // Candidato legacy PRIMERO: \x01 + texto ASCII + \xff — se acepta
            // SOLO si el texto parsea como f64 (formato del encoder viejo; cubre
            // cualquier longitud de texto legacy). Para un NÚMERO canónico (8B
            // f64) el candidato contiene bytes de control (01/02/NUL) → no parsea
            // → se trata como canónico. Antes: los legacy de ≠7 chars se perdían
            // o se volvían String, y los f64 con 0xFF se mangleaban.
            if let Some(p) = b[1..]
                .iter()
                .position(|&x| x == 0xFF)
                .filter(|&p| p <= 24)
            {
                let txt = String::from_utf8_lossy(&b[1..1 + p]).to_string();
                if let Ok(n) = txt.parse::<f64>() {
                    return (Some(Subscript::Number(n)), p + 2);
                }
            }
            if b.len() >= 9 {
                let mut bytes = [0u8; 8];
                bytes.copy_from_slice(&b[1..9]);
                // Consumir TAMBIÉN el \xff de cierre si está presente: los
                // escritores qpdb/poli (p. ej. ^CHANGES del PC) terminan CADA
                // sub con \xff — números incluidos — y el salto de $O debe
                // saltar el sub entero. Sin esto, jump = prefijo de la propia
                // clave → get_greater_than devuelve la misma clave → $O gira
                // sin avanzar (incidente 22-sep-2026: ^CHANGES 103k hijos,
                // bucle infinito). Con 0x01/0x02 tras los 8B (convención del
                // motor) se consumen solo los 8B, como siempre.
                let n = if b.len() >= 10 && b[9] == 0xFF { 10 } else { 9 };
                (Some(Subscript::Number(f64::from_be_bytes(bytes))), n)
            } else {
                (None, 1)
            }
        }
        0x02 | 0x00 => {
            let end = b[1..]
                .iter()
                .position(|&x| x == 0xFF)
                .map(|p| 1 + p)
                .unwrap_or(b.len());
            (
                Some(Subscript::String(
                    String::from_utf8_lossy(&b[1..end]).to_string(),
                )),
                end + 1,
            )
        }
        0xFF => (None, 1), // terminador
        _ => {
            // legacy/desconocido: chunk como string hasta \xff (comportamiento previo)
            let end = b.iter().position(|&x| x == 0xFF).unwrap_or(b.len());
            (
                Some(Subscript::String(
                    String::from_utf8_lossy(&b[..end]).to_string(),
                )),
                end + 1,
            )
        }
    }
}

/// Primer subscript de una subkey + bytes consumidos — compartido con la
/// enumeración de $O en LMDB (lmdb_store.rs) para que cursor y valores usen
/// SIEMPRE la misma lectura del formato.
pub(crate) fn first_sub_with_len(subkey: &[u8]) -> Option<(Subscript, usize)> {
    let (sub, n) = decode_step(subkey);
    sub.map(|s| (s, n))
}

/// Extraer el primer subscript de una subkey binaria.
fn decode_first_sub(subkey: &[u8]) -> Option<Subscript> {
    decode_subkey(subkey).into_iter().next()
}

/// Extraer el subscript en un nivel especifico de una subkey.
fn extract_sub_at_level(subkey: &[u8], level: usize) -> Option<Subscript> {
    decode_subkey(subkey).get(level).cloned()
}

impl std::fmt::Debug for MemoryHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryHost")
            .field("values", &self.values.len())
            .field("has_sqlite", &self.is_sqlite())
            .field("has_lmdb", &self.is_lmdb())
            .field("routines", &self.routines.len())
            .finish()
    }
}

impl Clone for MemoryHost {
    fn clone(&self) -> Self {
        Self {
            values: self.values.clone(),
            transactions: self.transactions.clone(),
            routines: self.routines.clone(),
            input: self.input.clone(),
            live_stdin: self.live_stdin,
            locks: self.locks.clone(),
            llm_api_keys: self.llm_api_keys.clone(),
            sandbox: self.sandbox,
            #[cfg(feature = "sqlite")]
            sqlite_db: None,
            slice_tx_open: false, // SQLite connections can't be cloned
            #[cfg(feature = "lmdb")]
            lmdb: self.lmdb.clone(), // comparte env LMDB (mismo proceso)
            smith_registry: self.smith_registry.clone(),
            remote_cache: std::sync::Mutex::new(RemoteCache::default()), // caché no se clona
            // El buffer residente de GPU tampoco: `wgpu::Buffer` no se clona y
            // un clon es un host NUEVO. Quien clone para un snapshot se queda
            // sin estado GPU, que es lo honesto (y se puede volver a subir).
            #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
            gpu: crate::gpu::GpuSlot::default(),
        }
    }
}

#[cfg(test)]
mod subkey_codec_tests {
    use super::*;

    /// Historial: el 2026-09-10 este test afirmaba lo CONTRARIO — que string
    /// "1" y número 1 eran subscripts distintos — para que las filas escritas
    /// como texto no quedaran invisibles tras un reload del host SQLite.
    ///
    /// El 2026-12-10 se corrigió el criterio: un subíndice no es un valor con
    /// tipo, es el NOMBRE de un nodo (MUMPS X11.1 §3.1), así que `^X("1")` y
    /// `^X(1)` son el mismo nodo. El problema de las filas invisibles ya no se
    /// resuelve distinguiendo por tipo, sino normalizando al escribir Y al leer
    /// (`migra_subindices` reescribe lo viejo una vez, de forma idempotente).
    #[test]
    fn roundtrip_normaliza_texto_numerico_a_su_numero() {
        let subs = vec![
            Subscript::String("a".into()),
            Subscript::String("1".into()),
            Subscript::Number(1.0),
            Subscript::String("x".into()),
        ];
        let blob = encode_subkey(&subs);
        let decoded = decode_subkey(&blob);
        assert_eq!(decoded.len(), 4);
        // Lo que NO es número conserva su texto, carácter a carácter.
        assert!(matches!(&decoded[0], Subscript::String(s) if s == "a"));
        assert!(matches!(&decoded[3], Subscript::String(s) if s == "x"));
        // Un texto numérico vale por su número: las dos formas son el mismo nodo.
        assert!(
            matches!(&decoded[1], Subscript::Number(n) if (*n - 1.0).abs() < 1e-9),
            "string \"1\" es el nodo 1: se normaliza a Number"
        );
        assert!(
            matches!(&decoded[2], Subscript::Number(n) if (*n - 1.0).abs() < 1e-9),
            "número 1 sigue siendo Number"
        );
        // Y la clave lógica es la misma para las dos: es lo que hacía que
        // `$O` devolviera el nodo dos veces cuando convivían en disco.
        assert_eq!(
            encode_subkey(&[Subscript::String("1".into())]),
            encode_subkey(&[Subscript::Number(1.0)]),
            "texto numérico y número escriben los mismos bytes"
        );
    }

    #[test]
    fn texto_numerico_y_numero_codifican_igual() {
        let s_blob = encode_subkey(&[Subscript::String("1".into())]);
        let n_blob = encode_subkey(&[Subscript::Number(1.0)]);
        assert_eq!(s_blob, n_blob, "string \"1\" y número 1 son el mismo nodo");
        // Y con la forma no canónica también: "014", "+14", "14.0" → 14.
        for variante in ["014", "+14", "14.0", "1.4e1"] {
            assert_eq!(
                encode_subkey(&[Subscript::String(variante.into())]),
                encode_subkey(&[Subscript::Number(14.0)]),
                "«{variante}» tiene que ser el nodo 14"
            );
        }
        // Pero un texto que NO es número no se toca: ni se convierte ni se
        // colapsa con el número que se le parezca.
        for texto in ["abc", "14a", "14 ", "", "-", "1,5", "0x10"] {
            let t = encode_subkey(&[Subscript::String(texto.into())]);
            assert_ne!(
                t,
                encode_subkey(&[Subscript::Number(14.0)]),
                "«{texto}» no es número y no puede colapsar con el 14"
            );
            assert!(
                matches!(&decode_subkey(&t)[0], Subscript::String(s) if s == texto),
                "«{texto}» tiene que volver como el mismo texto"
            );
        }
    }

    /// `-0` y `0` son el mismo nodo: `-0.0 == 0.0` en f64, pero sus bits no,
    /// así que sin normalizar la igualdad por bits se rompía.
    #[test]
    fn cero_negativo_es_el_mismo_nodo() {
        assert_eq!(
            encode_subkey(&[Subscript::Number(-0.0)]),
            encode_subkey(&[Subscript::Number(0.0)])
        );
        assert_eq!(
            encode_subkey(&[Subscript::String("-0".into())]),
            encode_subkey(&[Subscript::Number(0.0)])
        );
    }

    /// Idempotencia: canonicalizar dos veces no puede mover el nodo de sitio.
    /// Es la garantía de la que depende `migra_subindices` al arrancar.
    #[test]
    fn canonizar_es_idempotente() {
        for s in [
            Subscript::String("14".into()),
            Subscript::String("014".into()),
            Subscript::String("abc".into()),
            Subscript::Number(14.0),
            Subscript::Number(-0.0),
        ] {
            let una = s.canonizado();
            assert_eq!(una, una.canonizado(), "canonizar dos veces cambia el nodo");
            assert_eq!(
                encode_one_sub(&una),
                encode_one_sub(&s),
                "la forma canónica escribe los mismos bytes que el original"
            );
        }
    }

    /// El prefijo de descendientes va SIN el terminador \xff final — base del
    /// fix del KILL de subárbol (substr prefix match sobre BLOB).
    #[test]
    fn prefijo_descendientes_sin_terminador_final() {
        let full = encode_subkey(&[Subscript::String("a".into()), Subscript::String("1".into())]);
        let prefix: Vec<u8> = [Subscript::String("a".into()), Subscript::String("1".into())]
            .iter()
            .flat_map(|s| encode_one_sub(s))
            .collect();
        // El subkey completo = prefijo + terminador
        assert_eq!(full[..full.len() - 1], prefix[..]);
        // Un descendiente empieza por el prefijo
        let child = encode_subkey(&[
            Subscript::String("a".into()),
            Subscript::String("1".into()),
            Subscript::String("x".into()),
        ]);
        assert_eq!(&child[..prefix.len()], &prefix[..]);
    }

    /// Regresión 22-sep-2026 (^CHANGES del PC): los subkeys escritos por
    /// qpdb/poli llevan \xff tras CADA sub — números incluidos (01+8B+FF).
    /// El decode canónico debe consumir ese \xff: si no, el salto de $O en
    /// LMDB queda como prefijo de la propia clave → get_greater_than devuelve
    /// la misma clave → enumeración en bucle infinito (82k hijos de ^CHANGES).
    #[test]
    fn decode_numero_consume_ff_de_cierre() {
        let num = -1.78832053943463e18f64;
        // Formato qpdb/poli: 01 + 8B + FF (+ siguientes subs)
        let mut qpdb = vec![0x01];
        qpdb.extend_from_slice(&num.to_be_bytes());
        qpdb.push(0xFF);
        let (sub, n) = decode_step(&qpdb);
        assert_eq!(sub, Some(Subscript::Number(num)));
        assert_eq!(n, 10, "01+8B+FF → consume el FF de cierre");
        qpdb.extend_from_slice(b"\x02SET\xFF");
        assert_eq!(
            decode_subkey(&qpdb),
            vec![Subscript::Number(num), Subscript::String("SET".into())]
        );
        // Formato del motor: 01 + 8B + siguiente sub (sin FF intermedio)
        let mut motor = vec![0x01];
        motor.extend_from_slice(&num.to_be_bytes());
        motor.extend_from_slice(b"\x02SET\xFF");
        let (sub2, n2) = decode_step(&motor);
        assert_eq!(sub2, Some(Subscript::Number(num)));
        assert_eq!(n2, 9, "01+8B+02 → consume solo los 8B (como siempre)");
    }
}
// ── Tests de la migración de subíndices (canonicalización en disco) ──
//
// La canonicalización del codec ya está cubierta arriba, pero la MIGRACIÓN es
// la pieza que reescribe y BORRA filas: si se equivoca, se pierden datos. Estos
// tests la ejercen sobre una base SQLite real, no sobre estructuras en memoria.
#[cfg(all(test, feature = "sqlite"))]
mod migra_subindices_tests {
    use super::*;

    /// Base temporal con el esquema real de `_globals`, y filas escritas con la
    /// codificación CRUDA (como las dejó el motor viejo).
    fn base_con(filas: &[(&str, &[Subscript], &str)]) -> String {
        let dir = std::env::temp_dir();
        let nombre = format!(
            "mlight_migra_{}_{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let path = dir.join(nombre);
        let _ = std::fs::remove_file(&path);
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE _globals (ns TEXT, subkey TEXT, value TEXT, PRIMARY KEY (ns, subkey))",
        )
        .unwrap();
        for (ns, subs, val) in filas {
            // Crudo a propósito: simula lo que hay en disco antes de migrar.
            let mut k = Vec::new();
            for s in subs.iter() {
                k.extend(encode_one_sub_crudo(s));
            }
            k.push(0xFF);
            conn.execute(
                "INSERT OR REPLACE INTO _globals (ns, subkey, value) VALUES (?1, ?2, ?3)",
                rusqlite::params![ns, k, val],
            )
            .unwrap();
        }
        drop(conn);
        path.to_string_lossy().to_string()
    }

    fn filas_en(path: &str) -> Vec<(String, Vec<Subscript>, String)> {
        let conn = rusqlite::Connection::open(path).unwrap();
        let mut st =
            conn.prepare("SELECT ns, subkey, value FROM _globals ORDER BY ns, subkey").unwrap();
        st.query_map([], |r| {
            let ns: String = r.get(0)?;
            let subkey: Vec<u8> = r.get(1)?;
            let v: String = r.get(2)?;
            Ok((ns, decode_subkey_crudo(&subkey), v))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    }

    /// Caso normal: una fila de texto numérico sin gemela se reescribe a la
    /// forma canónica, con el MISMO valor.
    #[test]
    fn migra_texto_numerico_sin_gemela() {
        let path = base_con(&[("FORO", &[Subscript::String("msg".into()), Subscript::String("27".into())], "hola")]);
        let mut h = MemoryHost::from_sqlite(&path).unwrap();
        let (m, c) = h.migra_subindices().unwrap();
        assert_eq!((m, c), (1, 0), "una migrada, ninguna colapsada");
        let filas = filas_en(&path);
        assert_eq!(filas.len(), 1);
        // La clave ya es número canónico...
        assert_eq!(filas[0].1[1], Subscript::Number(27.0));
        // ...y el valor no se perdió.
        assert_eq!(filas[0].2, "hola");
        let _ = std::fs::remove_file(&path);
    }

    /// Lo que de verdad puede perder datos: `"14"` y `14` conviven en disco y
    /// son el mismo nodo. Se conserva la canónica y se borra la de texto.
    #[test]
    fn colapsa_gemelas_y_conserva_la_canonica() {
        let path = base_con(&[
            ("FORO", &[Subscript::String("msg".into()), Subscript::String("14".into())], "texto"),
            ("FORO", &[Subscript::String("msg".into()), Subscript::Number(14.0)], "numero"),
        ]);
        assert_eq!(filas_en(&path).len(), 2, "antes de migrar hay dos filas");
        let mut h = MemoryHost::from_sqlite(&path).unwrap();
        let (m, c) = h.migra_subindices().unwrap();
        assert_eq!((m, c), (0, 1), "la de texto colapsa sobre la canónica");
        let filas = filas_en(&path);
        assert_eq!(filas.len(), 1, "queda una sola fila");
        assert_eq!(filas[0].1[1], Subscript::Number(14.0));
        assert_eq!(filas[0].2, "numero", "sobrevive la fila canónica");
        let _ = std::fs::remove_file(&path);
    }

    /// Idempotencia: es la garantía de la que depende que esto corra en cada
    /// arranque del nodo. La segunda pasada no puede mover nada.
    #[test]
    fn segunda_pasada_no_hace_nada() {
        let path = base_con(&[("FORO", &[Subscript::String("014".into())], "v")]);
        let mut h = MemoryHost::from_sqlite(&path).unwrap();
        assert_eq!(h.migra_subindices().unwrap(), (1, 0));
        assert_eq!(h.migra_subindices().unwrap(), (0, 0), "idempotente");
        assert_eq!(h.migra_subindices().unwrap(), (0, 0));
        let _ = std::fs::remove_file(&path);
    }

    /// El índice del RAG NO se toca: sus claves son hashes hexadecimales, y un
    /// hash que sea todo dígitos ("1e5", "123") no puede volverse número o se
    /// mezclarían dos términos distintos del índice.
    #[test]
    fn no_toca_el_indice_del_rag() {
        let path = base_con(&[
            ("RAGIDX", &[Subscript::String("123".into())], "vector"),
            ("FORO", &[Subscript::String("123".into())], "mensaje"),
        ]);
        let mut h = MemoryHost::from_sqlite(&path).unwrap();
        let (m, _c) = h.migra_subindices().unwrap();
        assert_eq!(m, 1, "solo la de FORO se migra");
        let filas = filas_en(&path);
        let rag = filas.iter().find(|f| f.0 == "RAGIDX").unwrap();
        assert_eq!(
            rag.1[0],
            Subscript::String("123".into()),
            "el hash del RAG se queda como texto"
        );
        let foro = filas.iter().find(|f| f.0 == "FORO").unwrap();
        assert_eq!(foro.1[0], Subscript::Number(123.0));
        let _ = std::fs::remove_file(&path);
    }

    /// Un texto que NO es número no se toca ni se colapsa con nada.
    #[test]
    fn texto_no_numerico_se_queda_como_esta() {
        let path = base_con(&[("FORO", &[Subscript::String("2026-12-10".into())], "fecha")]);
        let mut h = MemoryHost::from_sqlite(&path).unwrap();
        assert_eq!(h.migra_subindices().unwrap(), (0, 0));
        let filas = filas_en(&path);
        assert_eq!(filas[0].1[0], Subscript::String("2026-12-10".into()));
        let _ = std::fs::remove_file(&path);
    }
}

//
// Los valores esperados salen de una réplica Python del algoritmo. Si
// cambian estos tests es que cambió el comportamiento del RAG en
// producción: no los toques sin volver a medir contra el banco de 45.
#[cfg(test)]
mod rag_trozo_tests {
    use super::*;

    fn df() -> HashMap<String, u32> {
        let mut d = HashMap::new();
        d.insert("presupuesto".to_string(), 5);
        d.insert("diario".to_string(), 7);
        d.insert("nodo".to_string(), 20);
        d.insert("sustrato".to_string(), 3);
        d.insert("peso".to_string(), 9);
        d.insert("agente".to_string(), 30);
        d.insert("marina".to_string(), 4);
        d
    }
    const TOTAL: f64 = 100.0;

    #[test]
    fn tag_capitulo() {
        assert_eq!(
            rag_tag("Capítulo 7 — La huella [V10-LA-MAQUINA:c07] Aisha no había vuelto a escribir poesía.", 160),
            Some(("[V10-LA-MAQUINA:c07]".to_string(), 43)), "tag al principio con capitulo"
        );
    }

    #[test]
    fn tag_corchete_que_no_es_tag() {
        assert_eq!(rag_tag("local ❯ hola! [error · 1.0 ms] mvm>", 160), None, "corchete que NO es tag (error de terminal)");
    }

    #[test]
    fn tag_id_minusculas() {
        assert_eq!(rag_tag("— [v10-minusculas:c1] texto", 160), None, "tag con id en minusculas: no vale");
    }

    #[test]
    fn tag_id_compuesto() {
        assert_eq!(
            rag_tag("[V15-PTAH-NEFERU:c05:p1] arranque directo", 160),
            Some(("[V15-PTAH-NEFERU:c05:p1]".to_string(), 24)), "tag con id compuesto"
        );
    }

    #[test]
    fn tag_sin_corchetes() {
        assert_eq!(rag_tag("sin ningun corchete en el texto", 160), None, "sin corchetes");
    }

    /// La ventana se desplaza al cuerpo donde está la respuesta, no al arranque.
    #[test]
    fn ventana_busca_la_respuesta_no_el_arranque() {
        let t = "Cabecera de la cronica con timestamps 20260926T070515-00281 y ruido de arranque. Despues viene el cuerpo real donde se explica que el presupuesto diario del nodo se calcula con el coste de las ultimas veinticuatro horas y se corta al superar el umbral configurado en la tabla de control del propio nodo.";
        let qs = vec!["presupuesto".to_string(), "diario".to_string(), "nodo".to_string()];
        assert_eq!(rag_ventana(t, 220, &qs, &df(), TOTAL, 0),
            "Despues viene el cuerpo real donde se explica que el presupuesto diario del nodo se calcula con el coste de las ultimas veinticuatro horas y se corta al superar el umbral configurado en la tabla de control del propio nodo.");
    }

    /// Racha larga sin espacios: la extensión a fin de palabra está acotada
    /// a 24 chars. Sin ese tope se comía el documento entero.
    #[test]
    fn ventana_no_se_desmadra_con_rachas_sin_espacios() {
        let t = "CRONICA:20260926T070515-00281_x9999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999 luego el cuerpo con la palabra sustrato aqui y mas texto de relleno para que haya ventana suficiente.";
        let qs = vec!["sustrato".to_string()];
        let v = rag_ventana(t, 220, &qs, &df(), TOTAL, 0);
        assert_eq!(v.chars().count(), 220, "la ventana debe dar ~220 chars");
        assert!(v.contains("sustrato"));
    }

    /// Doc más corto que la ventana: se devuelve entero, sin inventar.
    #[test]
    fn ventana_con_doc_corto_devuelve_todo() {
        let t = "Texto corto con peso.";
        let qs = vec!["peso".to_string()];
        assert_eq!(rag_ventana(t, 220, &qs, &df(), TOTAL, 0), "Texto corto con peso.");
    }
}

// longitudes esperadas: v1=222 v2=220 v3=21

// ── Contrato de $DEVICE("sys:top") entre plataformas ─────────────────────────
// El %SS y el dashboard leen estas claves por nombre: si una plataforma deja de
// emitirlas, la salida se llena de «n/d» sin que nada falle. Este test es el
// que impide que eso vuelva a pasar en silencio.
#[cfg(test)]
mod sys_top_contrato {
    use super::*;
    use std::collections::HashMap;

    fn kv(s: &str) -> HashMap<String, String> {
        s.split(';')
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect()
    }

    fn num_u64(m: &HashMap<String, String>, k: &str) -> u64 {
        m.get(k)
            .unwrap_or_else(|| panic!("falta la clave `{k}` en sys:top"))
            .parse()
            .unwrap_or_else(|e| panic!("`{k}` no es número: {e}"))
    }

    #[test]
    fn sys_top_emite_el_contrato_minimo() {
        if cfg!(target_arch = "wasm32") {
            return; // en wasm no hay proceso ni disco
        }
        let s = sys_top();
        let m = kv(&s);
        assert!(m.contains_key("pid"), "pid obligatorio — raw={s}");
        assert!(num_u64(&m, "mem_total_kb") > 100_000, "mem_total_kb absurdo — raw={s}");
        assert!(num_u64(&m, "disk_total_mb") > 1_000, "disk_total_mb absurdo — raw={s}");
        assert!(num_u64(&m, "boot_s") > 0, "boot_s (uptime de máquina) > 0 — raw={s}");
        assert!(m.contains_key("uptime_s"), "uptime_s siempre presente — raw={s}");
    }

    #[cfg(windows)]
    #[test]
    fn windows_no_inventa_lo_que_no_tiene() {
        let s = sys_top();
        let m = kv(&s);
        assert!(num_u64(&m, "threads") >= 1, "hilos ≥ 1 — raw={s}");
        assert!(num_u64(&m, "fds") >= 1, "handles ≥ 1 — raw={s}");
        assert!(num_u64(&m, "rss_kb") > 0, "rss_kb > 0 — raw={s}");
        assert!(
            !m.contains_key("load1"),
            "Windows no tiene load average: load1 NO debe fabricarse — raw={s}"
        );
    }
}

#[cfg(feature = "lmdb")]
impl MemoryHost {
    /// Host sobre una base abierta en **SOLO LECTURA**.
    ///
    /// El sandbox y la auditoría entre nodos lo necesitan: se puede consultar
    /// todo, y cualquier escritura falla con un error explícito en vez de
    /// bloquearse contra la transacción del padre o corromper su base.
    pub fn from_lmdb_ro(dir: &str) -> Result<Self, String> {
        let store = crate::lmdb_store::LmdbStore::open_ro(dir)?;
        Ok(Self::from_store_generico(store))
    }
}

#[cfg(feature = "sqlite")]
impl MemoryHost {
    /// Host sobre una base SQLite abierta en **SOLO LECTURA**.
    ///
    /// Para el sandbox y para auditar la base de otro nodo. Los datos se leen de
    /// la base real; las escrituras del candidato se quedan en memoria y **no se
    /// persisten** (sqlite_db = None), asi que el `database is locked` de SQLite
    /// —que solo admite un escritor por fichero— desaparece: el hijo no escribe.
    pub fn from_sqlite_ro(db_path: &str) -> Result<Self, String> {
        let conn = rusqlite::Connection::open_with_flags(
            db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        )
        .map_err(|e| format!("SQLite open_ro({db_path}): {e}"))?;
        conn.execute_batch("PRAGMA busy_timeout=5000; PRAGMA query_only=ON;")
            .map_err(|e| format!("SQLite ro pragma: {e}"))?;

        let mut values: BTreeMap<(String, Vec<Subscript>), Value> = BTreeMap::new();
        if let Ok(mut stmt) = conn.prepare("SELECT ns, subkey, value FROM _globals") {
            if let Ok(rows) = stmt.query_map([], |row| {
                let ns: String = row.get(0)?;
                let subkey: Vec<u8> = row.get(1)?;
                let value: String = row.get(2)?;
                Ok((ns, subkey, value))
            }) {
                for row in rows.flatten() {
                    let (ns, subkey_bytes, value_str) = row;
                    values.insert((ns, decode_subkey(&subkey_bytes)), Value::cadena(value_str));
                }
            }
        }

        Ok(Self {
            values,
            transactions: Vec::new(),
            routines: HashMap::new(),
            input: Vec::new(),
            live_stdin: false,
            locks: HashMap::new(),
            llm_api_keys: HashMap::new(),
            sandbox: false,
            sqlite_db: None, // <- la clave: nada se persiste
            slice_tx_open: false,
            #[cfg(feature = "lmdb")]
            lmdb: None,
            smith_registry: Arc::new(global_smith_registry().clone()),
            remote_cache: std::sync::Mutex::new(RemoteCache::default()),
            #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
            gpu: crate::gpu::GpuSlot::default(),
        })
    }
}

#[cfg(test)]
mod tests_filtro_rag {
    use super::FiltroRag;

    #[test]
    fn vacio_no_filtra() {
        let f = FiltroRag::parse("");
        assert!(f.vacio());
        assert!(f.permite("docs/a.md#1"));
        assert!(f.permite("codigo/x.rs#2"));
    }

    #[test]
    fn comodin_es_todo() {
        let f = FiltroRag::parse("*");
        assert!(!f.vacio());
        assert!(f.permite("docs/a.md#1"));
    }

    #[test]
    fn allowlist_de_prefijos() {
        let f = FiltroRag::parse("docs/|doc/");
        assert!(f.permite("docs/a.md#1"));
        assert!(!f.permite("codigo/x.rs#2"));
    }

    #[test]
    fn exclusion_con_menos_o_exclamacion() {
        for s in ["*,-codigo/", "*,!codigo/", "-codigo/"] {
            let f = FiltroRag::parse(s);
            assert!(f.permite("docs/a.md#1"), "{}", s);
            assert!(!f.permite("codigo/x.rs#2"), "{}", s);
        }
    }

    #[test]
    fn allowlist_mas_exclusion() {
        let f = FiltroRag::parse("docs/|-docs/borradores/");
        assert!(f.permite("docs/a.md#1"));
        assert!(!f.permite("docs/borradores/x.md#2"));
        assert!(!f.permite("codigo/x.rs#2"));
    }

    #[test]
    fn exclusion_no_toca_otros_prefijos() {
        let f = FiltroRag::parse("*|-codigo|-resumen");
        assert!(f.permite("docs/a.md#1"));
        assert!(!f.permite("codigo/x.rs#2"));
        assert!(!f.permite("resumen/y#3"));
    }

    #[test]
    fn exclusion_de_allowlist_no_vacia_el_filtro() {
        // "docs/|-docs/x/" deja pasar solo docs/ salvo docs/x/
        let f = FiltroRag::parse("docs/|-docs/x/");
        assert!(!f.vacio());
        assert!(f.permite("docs/ok.md#1"));
        assert!(!f.permite("docs/x/no.md#2"));
    }
}

#[cfg(test)]
mod tests_json_set {
    use super::{json_del, json_set};
    use crate::value::Value;

    fn s(x: &str) -> Value { Value::cadena(x.to_string()) }

    #[test]
    fn set_campo_string() {
        let j = r#"{"ref":"1","estado_demanda":"Pendiente"}"#;
        let r = json_set(&[s(j), s("estado_demanda"), s("Activa")]);
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert_eq!(v["estado_demanda"], "Activa");
        assert_eq!(v["ref"], "1");
    }

    #[test]
    fn set_numero_y_bool() {
        let r = json_set(&[s(r#"{"a":1}"#), s("a"), s("2.5")]);
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert_eq!(v["a"], 2.5);
        let r2 = json_set(&[s(r#"{"a":1}"#), s("flag"), s("true")]);
        let v2: serde_json::Value = serde_json::from_str(&r2).unwrap();
        assert_eq!(v2["flag"], true);
    }

    #[test]
    fn del_quita_el_campo() {
        let j = r#"{"ref":"1","inactiva_desde":"2026-01-01","x":2}"#;
        let r = json_del(&[s(j), s("inactiva_desde")]);
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert!(v.get("inactiva_desde").is_none());
        assert_eq!(v["x"], 2);
    }

    #[test]
    fn set_ruta_con_indice() {
        let r = json_set(&[s(r#"{"refs":["a","b"]}"#), s("refs[0]"), s("z")]);
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert_eq!(v["refs"][0], "z");
    }
}

#[cfg(test)]
mod tests_http_ram {
    use super::*;

    /// 26-dic-2026: ^HTTP es el canal peticion/respuesta del serve y vive SOLO
    /// en RAM. Antes cada `set` iba a LMDB: escribir 1.5 MB de cuerpo costaba
    /// ~33 s (medido). Aqui se comprueba que set/get/kill/data/order funcionan
    /// por el camino RAM (que es lo que usa el serve).
    #[test]
    fn http_set_get_kill_en_ram() {
        let mut h = MemoryHost::default();
        let subs = [Subscript::String("res".into()), Subscript::String("cuerpo".into())];
        h.set("HTTP", &subs, Value::cadena("hola")).unwrap();
        assert_eq!(h.get("HTTP", &subs).unwrap().unwrap().as_string(), "hola");
        // $D -> 1 (existe) y con hijo -> 11
        assert_eq!(h.data("HTTP", &subs).unwrap(), 1);
        assert_eq!(h.data("HTTP", &[]).unwrap(), 10);
        // $O del padre encuentra "res"
        let o = h.order("HTTP", &[], None, 1).unwrap();
        assert!(o.is_some());
        // kill borra
        h.kill("HTTP", &subs).unwrap();
        assert!(h.get("HTTP", &subs).unwrap().is_none());
    }
}
