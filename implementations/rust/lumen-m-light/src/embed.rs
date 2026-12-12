//! Device `vec:*` — embeddings ONNX dentro del nodo (feature `embed`, solo nativo).
//!
//! Por qué existe: el RAG del motor es LÉXICO. Medido el 12-dic-2026 con un banco
//! de 70 preguntas parafraseadas, acierta el **14,3%** a k=5 (contra 86,2% cuando
//! la pregunta usa las palabras del documento). La causa no es el umbral: es que
//! no hay representación del significado. Esto la aporta, en el propio nodo y sin
//! servicios externos.
//!
//! Contrato (mismo patrón que `gpu:*` y `llm:call`):
//!
//!     S v=$DEVICE("vec:embed","por que el foro no se pinta en M")  ; JSON [f32…]
//!     S s=$DEVICE("vec:cos", v1, v2)                                ; "0.8734"
//!     S i=$DEVICE("vec:info")   ; modelo, dimension, carga_ms, ultima_ms
//!     S e=$DEVICE("vec:stats")  ; llamadas, mediana, p95
//!
//! **Nunca devuelve Err por falta de modelo**: si no está configurado o no carga,
//! responde `"0;reason=…"` para que la rutina M caiga a su camino léxico. El `Err`
//! se reserva a uso incorrecto (texto vacío, JSON inválido), que sí es un bug.
//!
//! ## De quién es el estado
//!
//! La sesión ONNX es CARA de abrir (medido: 1.549 ms en el asus con el modelo
//! multilingüe de 224 MB) y del PROCESO, no de cada host. Va en un `OnceLock`
//! con el fallo cacheado, igual que `GpuCore`: un nodo sin modelo no debe pagar
//! 1,5 s en cada llamada para descubrir que no lo tiene.
//!
//! El modelo NO se incrusta en el binario: se lee de disco al primer uso, para
//! que el mismo exe sirva en un nodo con modelo y en otro sin él.

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use tokenizers::Tokenizer;

use crate::value::Value;

/// Rutas por entorno, con valor por defecto en el directorio del nodo.
const ENV_MODELO: &str = "LUMEN_EMBED_MODEL";
const ENV_TOKENIZER: &str = "LUMEN_EMBED_TOKENIZER";
const DEF_MODELO: &str = r"C:\LUMEN\modelos\embed.onnx";
const DEF_TOKENIZER: &str = r"C:\LUMEN\modelos\tokenizer.json";

/// Tope de tokens por texto: el modelo se entrenó a 128; pasar de ahí no aporta
/// y multiplica el coste de atención.
const MAX_TOKENS: usize = 128;

struct Ctx {
    sesion: Mutex<ort::session::Session>,
    tokenizer: Tokenizer,
    dim: usize,
    modelo: String,
    carga_ms: u128,
    llamadas: Mutex<Vec<f64>>, // ms de cada embed, para mediana y p95
}

static CTX: OnceLock<Result<Ctx, String>> = OnceLock::new();

fn rutas() -> (String, String) {
    let m = std::env::var(ENV_MODELO).unwrap_or_else(|_| DEF_MODELO.to_string());
    let t = std::env::var(ENV_TOKENIZER).unwrap_or_else(|_| DEF_TOKENIZER.to_string());
    (m, t)
}

fn ctx() -> Result<&'static Ctx, String> {
    let r = CTX.get_or_init(|| {
        let (modelo, tok_path) = rutas();
        let t0 = Instant::now();
        let tokenizer = match Tokenizer::from_file(&tok_path) {
            Ok(t) => t,
            Err(e) => return Err(format!("tokenizer {tok_path}: {e}")),
        };
        let sesion = match ort::session::Session::builder()
            .and_then(|b| b.commit_from_file(&modelo))
        {
            Ok(s) => s,
            Err(e) => return Err(format!("modelo {modelo}: {e}")),
        };
        let dim = match dim_de_salida(&sesion) {
            Some(d) => d,
            None => return Err("salida del modelo sin forma reconocible".to_string()),
        };
        Ok(Ctx {
            sesion: Mutex::new(sesion),
            tokenizer,
            dim,
            modelo,
            carga_ms: t0.elapsed().as_millis(),
            llamadas: Mutex::new(Vec::new()),
        })
    });
    match r {
        Ok(c) => Ok(c),
        Err(e) => Err(e.clone()),
    }
}

/// La última dimensión de la salida (last_hidden_state: [1, seq, dim]).
fn dim_de_salida(sesion: &ort::session::Session) -> Option<usize> {
    let out = sesion.outputs.first()?;
    out.output_type
        .tensor_shape()
        .and_then(|s| s.last().and_then(|d| usize::try_from(*d).ok()))
}

/// Mean pooling ponderado por la máscara + normalización L2: es lo que hace
/// fastembed con este mismo modelo, para que los vectores del nodo y los que
/// genere un script Python sean intercambiables.
fn agrupa(y: &[f32], dim: usize, tokens: usize, mascara: &[i64]) -> Vec<f32> {
    let mut v = vec![0f32; dim];
    let mut n = 0f32;
    for t in 0..tokens {
        let w = mascara.get(t).copied().unwrap_or(1) as f32;
        if w <= 0.0 {
            continue;
        }
        n += w;
        for d in 0..dim {
            v[d] += y[t * dim + d] * w;
        }
    }
    if n > 0.0 {
        for d in 0..dim {
            v[d] /= n;
        }
    }
    let norma = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norma > 0.0 {
        for d in 0..dim {
            v[d] /= norma;
        }
    }
    v
}

fn embed(texto: &str) -> Result<(Vec<f32>, f64), String> {
    let c = ctx()?;
    if texto.trim().is_empty() {
        return Err("texto vacío".to_string());
    }
    let enc = c
        .tokenizer
        .encode(texto, true)
        .map_err(|e| format!("tokenizar: {e}"))?;
    let ids: Vec<i64> = enc.get_ids().iter().take(MAX_TOKENS).map(|&x| x as i64).collect();
    let mascara: Vec<i64> = enc
        .get_attention_mask()
        .iter()
        .take(MAX_TOKENS)
        .map(|&x| x as i64)
        .collect();
    let tipos = vec![0i64; ids.len()];
    let tokens = ids.len();

    let t0 = Instant::now();
    let mut s = c.sesion.lock().map_err(|_| "sesión envenenada".to_string())?;
    let ids_t = ort::value::Tensor::from_array(([1usize, tokens], ids))
        .map_err(|e| format!("tensor input_ids: {e}"))?;
    let mask_t = ort::value::Tensor::from_array(([1usize, tokens], mascara.clone()))
        .map_err(|e| format!("tensor attention_mask: {e}"))?;
    let tipos_t = ort::value::Tensor::from_array(([1usize, tokens], tipos))
        .map_err(|e| format!("tensor token_type_ids: {e}"))?;
    let salidas = s
        .run(ort::inputs![
            "input_ids" => ids_t,
            "attention_mask" => mask_t,
            "token_type_ids" => tipos_t
        ])
        .map_err(|e| format!("inferencia: {e}"))?;
    let (forma, datos) = salidas[0]
        .try_extract_tensor::<f32>()
        .map_err(|e| format!("salida: {e}"))?;
    let forma: Vec<usize> = forma.iter().map(|&d| d as usize).collect();
    let dim = c.dim;
    if forma.len() != 3 || forma[2] != dim {
        return Err(format!("forma inesperada {forma:?} (esperaba [1, n, {dim}])"));
    }
    let v = agrupa(datos, dim, tokens, &mascara);
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    // `s` se suelta al final del ámbito: soltarlo aquí a mano no compila porque
    // `datos` sigue tomado prestado de `salidas`, que vive dentro de la sesión.
    if let Ok(mut hist) = c.llamadas.lock() {
        hist.push(ms);
        if hist.len() > 512 {
            hist.remove(0);
        }
    }
    Ok((v, ms))
}

fn a_json(v: &[f32]) -> String {
    let mut s = String::with_capacity(v.len() * 10);
    s.push('[');
    for (i, x) in v.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{x:.6}"));
    }
    s.push(']');
    s
}

fn parse_vec(txt: &str) -> Result<Vec<f32>, String> {
    let t = txt.trim();
    if !t.starts_with('[') || !t.ends_with(']') {
        return Err("no es un vector JSON".to_string());
    }
    t[1..t.len() - 1]
        .split(',')
        .filter(|x| !x.trim().is_empty())
        .map(|x| x.trim().parse::<f32>().map_err(|e| format!("valor '{x}': {e}")))
        .collect()
}

fn stats(c: &'static Ctx) -> String {
    let h = match c.llamadas.lock() {
        Ok(h) => h.clone(),
        Err(_) => return "0;reason=histórico no disponible".to_string(),
    };
    if h.is_empty() {
        return "0;reason=sin llamadas todavía".to_string();
    }
    let mut ord = h.clone();
    ord.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let med = ord[ord.len() / 2];
    let p95 = ord[((ord.len() as f64 * 0.95) as usize).min(ord.len() - 1)];
    let total: f64 = h.iter().sum();
    format!(
        "1;llamadas={};mediana_ms={:.1};p95_ms={:.1};media_ms={:.1}",
        h.len(),
        med,
        p95,
        total / h.len() as f64
    )
}

/// Punto de entrada del device. `args` son los argumentos ya evaluados por M.
pub fn call(action: &str, args: &[Value]) -> Result<Value, String> {
    match action {
        "info" => match ctx() {
            Ok(c) => Ok(Value::String(format!(
                "1;modelo={};dim={};carga_ms={}",
                c.modelo, c.dim, c.carga_ms
            ))),
            Err(e) => Ok(Value::String(format!("0;reason={e}"))),
        },
        "embed" => {
            let texto = args.first().map(|v| v.as_string()).unwrap_or_default();
            if let Err(e) = ctx() {
                return Ok(Value::String(format!("0;reason={e}")));
            }
            match embed(&texto) {
                Ok((v, _ms)) => Ok(Value::String(a_json(&v))),
                Err(e) => Ok(Value::String(format!("0;reason={e}"))),
            }
        }
        "cos" => {
            let a = args.first().map(|v| v.as_string()).unwrap_or_default();
            let b = args.get(1).map(|v| v.as_string()).unwrap_or_default();
            let (va, vb) = (parse_vec(&a)?, parse_vec(&b)?);
            if va.len() != vb.len() || va.is_empty() {
                return Err(format!("dimensiones distintas: {} y {}", va.len(), vb.len()));
            }
            let mut punto = 0f64;
            let mut na = 0f64;
            let mut nb = 0f64;
            for i in 0..va.len() {
                let (x, y) = (va[i] as f64, vb[i] as f64);
                punto += x * y;
                na += x * x;
                nb += y * y;
            }
            if na == 0.0 || nb == 0.0 {
                return Ok(Value::String("0;reason=vector nulo".to_string()));
            }
            Ok(Value::String(format!("{:.4}", punto / (na.sqrt() * nb.sqrt()))))
        }
        "stats" => match ctx() {
            Ok(c) => Ok(Value::String(stats(c))),
            Err(e) => Ok(Value::String(format!("0;reason={e}"))),
        },
        _ => Err(format!("vec: acción desconocida '{action}'")),
    }
}
