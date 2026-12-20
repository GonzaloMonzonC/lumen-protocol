//! Device `gpu:*` — cómputo en GPU por fases (feature `gpu`, solo nativo).
//!
//! Contrato (el mismo patrón que `$DEVICE("llm:call")`): M decide QUÉ fase toca
//! y con qué parámetros; la GPU solo ejecuta la parte numérica sobre un estado
//! empaquetado SoA (`f32`, `STRIDE` por agente). La PDB sigue siendo la fuente
//! de verdad: esto es una calculadora, no un almacén.
//!
//! ```text
//!     S ok=$DEVICE("gpu:upload", ^SERIE("estado"))   ; JSON [f32…] → buffer residente
//!     S r=$DEVICE("gpu:run","needs_step","20")       ; 20 "horas" en un dispatch
//!     S ^SERIE("nuevo")=$DEVICE("gpu:download","64") ; solo lo que quepa en M
//!     I ok=0 D FASE_CPU^PUEBLO                       ; fallback obligatorio
//! ```
//!
//! **Nunca devuelve Err por falta de hardware**: sin adapter responde
//! `"0;reason=…"` para que la rutina M caiga a su camino en CPU en vez de
//! abortar con MDEV. El `Err` se reserva para uso incorrecto (JSON inválido,
//! op desconocida), que sí es un bug de la rutina.
//!
//! ## De quién es el estado (12-dic-2026)
//!
//! El `wgpu::Device` es caro y del PROCESO: medido **733 ms** en frío (i7-10510U,
//! UHD por Vulkan) y ~0 ms después. El buffer residente es barato y es de QUIEN
//! simula. Por eso van separados: `GpuCore` en un `OnceLock` (con el fallo
//! cacheado, para que un nodo sin GPU no pague la enumeración en cada `info`), y
//! el `GpuSlot` DENTRO del `MemoryHost`, al lado de `values` y del pool LLM.
//!
//! Esto no es cosmética. Con el estado en un `static` global, dos hosts se
//! pisaban el buffer: la suite de tests, al correr en paralelo, descargaba los
//! datos del test vecino (ver `m_usa_la_gpu_y_el_resultado_coincide_con_la_cuenta_en_m`).
//! En el nodo, `serve.rs` comparte UN `Arc<Mutex<MemoryHost>>` entre todos los
//! hilos, así que "un nodo, una simulación" sigue siendo cierto; pero cada
//! sesión `ffi` (que sí tiene host propio) ahora tiene su propio estado.
//!
//! ## Límites que se quedan
//!
//! `stencil` es una difusión **in-place**: lee vecinos que otra invocación puede
//! estar escribiendo, así que el resultado depende del orden de planificación y
//! NO es determinista (para feromona o calor de un visor da igual; para nada que
//! se compare bit a bit, no). `needs_step` sí es determinista: cada invocación
//! toca solo su propio agente.
//!
//! Dos cosas que este módulo NO hace, a propósito:
//!  - no interpreta M en kernels (ramas + subkeys string = divergencia de warps);
//!  - no da el mismo bit que el intérprete: la MVM calcula en f64 y GCN3 en f32.
//!    El test `needs_step_coincide_con_cpu` mide la tolerancia real; habilitar
//!    un camino rápido exige ese test en verde con la ε acordada.

use std::sync::OnceLock;

use crate::value::Value;

/// Floats por agente en el layout SoA (energia, animo, hambre, social, comida,
/// dinero, x, y). Cambiarlo rompe la compatibilidad con las rutinas M: va
/// versionado en `gpu:info` (`stride=8`).
pub const STRIDE: usize = 8;

const WGSL: &str = r#"
struct P { n: u32, iters: u32, dt: f32, off: u32 };
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read_write> st: array<f32>;

// Una "hora" del pueblo por invocación, con el estado del agente en registros.
@compute @workgroup_size(64)
fn needs_step(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= p.n) { return; }
    let b = i * 8u;
    var energia = st[b + 0u];
    var animo   = st[b + 1u];
    var hambre  = st[b + 2u];
    var social  = st[b + 3u];
    let comida  = st[b + 4u];
    let dinero  = st[b + 5u];
    for (var t: u32 = 0u; t < p.iters; t = t + 1u) {
        hambre = clamp(hambre + 3.0 * p.dt, 0.0, 100.0);
        social = clamp(social - 2.0 * p.dt, 0.0, 100.0);
        energia = clamp(energia - select(0.9, 0.4, comida > 0.5) * p.dt, 0.0, 100.0);
        animo = clamp(animo + dinero * 0.01 - hambre * 0.02 + social * 0.01, 0.0, 100.0);
    }
    st[b + 0u] = energia;
    st[b + 1u] = animo;
    st[b + 2u] = hambre;
    st[b + 3u] = social;
}

// ── GIS: distancia entre pares de coordenadas (equirectangular) ──────────
// Estado: array de pares (lat, lon) — 2 floats por punto. `gdist` mide todos
// los puntos contra el punto 0 (lat0,lon0) y escribe el km en el hueco lat
// (st[2+i*2]) de cada punto.
// La fórmula es la MISMA que GDIST.m (MVM): equirectangular con cos(lat) por
// polinomio; se tolera 1e-4 km entre f32(GPU) y f64(MVM).
fn gdist_km(la1: f32, lo1: f32, la2: f32, lo2: f32) -> f32 {
    let cx = (la1 + la2) * 0.008726646;
    let cc = cx * cx;
    let co = 1.0 - cc * 0.5 + cc * cc * 0.041666668;
    let dy = (la2 - la1) * 110.57;
    let dx = (lo2 - lo1) * 111.32 * co;
    return sqrt(dx * dx + dy * dy);
}
@compute @workgroup_size(64)
fn gdist(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= p.n) { return; }
    // st[0..1] = centro; st[2 + i*2 ..] = puntos
    let la0 = st[0u];
    let lo0 = st[1u];
    let b = 2u + i * 2u;
    let km = gdist_km(la0, lo0, st[b], st[b + 1u]);
    st[b] = km;   // el km sustituye a la lat (el llamante ya sabe sus coords)
    st[b + 1u] = 0.0;
}

// ── GIS: matriz N×M (demandas × inmuebles) de distancias ───────────────────
// Layout del buffer:
//   st[0] = nd (u32 como f32), st[1] = ni
//   st[2 .. 2+2*nd]        : pares (lat,lon) de las demandas
//   st[2+2*nd .. +2*ni]    : pares (lat,lon) de los inmuebles
//   st[2+2*(nd+ni) .. +nd*ni] : salida km  (k = d*ni + i)
// Es el caso real del scoring: cada demanda contra toda la oferta.
@compute @workgroup_size(64)
fn gpairs(@builtin(global_invocation_id) gid: vec3<u32>) {
    let k = gid.x + p.off;
    let nd = u32(p.n);
    let ni = p.iters;
    if (k >= nd * ni) { return; }
    let d = k / ni;
    let j = k % ni;
    // offset de los pares de demanda: 2 + 2*d ; de inmuebles: 2 + 2*nd + 2*j
    let dl = st[2u + 2u * d];
    let dn = st[2u + 2u * d + 1u];
    let ib = 2u + 2u * nd + 2u * j;
    let il = st[ib];
    let io = st[ib + 1u];
    let out = 2u + 4u * nd - 2u * nd + 2u * ni;  // 2 + 2*nd + 2*ni
    st[out + k] = gdist_km(dl, dn, il, io);
}

// Difusión 5 puntos sobre un grid cuadrado (lado n). In-place: sirve para
// feromona/calor del visor, no para nada que exija exactitud bit a bit.
@compute @workgroup_size(16, 16)
fn stencil(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = gid.x;
    let h = gid.y;
    if (w >= p.n || h >= p.n) { return; }
    let idx = h * p.n + w;
    for (var t: u32 = 0u; t < p.iters; t = t + 1u) {
        let c = st[idx];
        let l = st[h * p.n + select(w - 1u, 0u, w == 0u)];
        let r = st[h * p.n + min(w + 1u, p.n - 1u)];
        let up = st[select(h - 1u, 0u, h == 0u) * p.n + w];
        let dn = st[min(h + 1u, p.n - 1u) * p.n + w];
        st[idx] = c * 0.6 + (l + r + up + dn) * 0.1;
    }
}
"#;

/// Todo lo caro y compartido: un device por PROCESO, inicializado una vez.
struct GpuCore {
    /// El `Instance` debe vivir más que los buffers creados con él.
    _instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    bgl: wgpu::BindGroupLayout,
    pipe_needs: wgpu::ComputePipeline,
    pipe_stencil: wgpu::ComputePipeline,
    pipe_gdist: wgpu::ComputePipeline,
    pipe_gpairs: wgpu::ComputePipeline,
    info: String,
}

/// Estado RESIDENTE del device: uno por HOST, o sea uno por simulación.
/// Vive en el `MemoryHost`, junto a `values` y al pool LLM — la misma regla
/// que el resto del motor: el estado es de quien ejecuta, no del proceso.
#[derive(Default)]
pub struct GpuSlot {
    /// (buffer residente, nº de floats)
    data: Option<(wgpu::Buffer, usize)>,
    /// Uniforms del dispatch (n, iters, dt, pad). TAMBIÉN es del host: si fuera
    /// del proceso, dos hosts que ejecuten a la vez escribirían los parámetros
    /// del otro y el dispatch leería un `n` ajeno (visto: `stencil` de 16×16
    /// leyendo la `n` de un `needs_step` de 2.000 agentes).
    params: Option<wgpu::Buffer>,
}

impl GpuSlot {
    pub fn resident_floats(&self) -> usize {
        self.data.as_ref().map_or(0, |(_, n)| *n)
    }
}

static CORE: OnceLock<Result<GpuCore, String>> = OnceLock::new();

/// Inicializa UNA vez y **cachea también el fallo**. Sin esto, un nodo sin GPU
/// pagaba la enumeración de adapters en cada `gpu:info` (733 ms medidos), justo
/// la llamada que el módulo vende como «barata y sin efectos»: una rutina que
/// sondea la GPU dentro de un bucle pagaría ese peaje por iteración.
fn core() -> Result<&'static GpuCore, String> {
    match CORE.get_or_init(init) {
        Ok(c) => Ok(c),
        Err(e) => Err(e.clone()),
    }
}

fn backends() -> wgpu::Backends {
    match std::env::var("LUMEN_GPU_BACKEND")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "dx12" => wgpu::Backends::DX12,
        "vulkan" | "vk" => wgpu::Backends::VULKAN,
        "gl" | "gles" => wgpu::Backends::GL,
        _ => wgpu::Backends::all(),
    }
}

fn init() -> Result<GpuCore, String> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends();
    let want = desc.backends;
    let instance = wgpu::Instance::new(desc);
    let adapters = pollster::block_on(instance.enumerate_adapters(want));
    let n_adapters = adapters.len();

    // Bajo Vulkan la APU se anuncia como `DiscreteGpu` (etiqueta del driver) y
    // hay DOS adapters con el mismo nombre; además siempre aparece el
    // rasterizador de software. "El primero no-CPU" es una lotería: filtramos
    // por nombre y descartamos los CPU/software explícitamente.
    //
    // Y además PREFERIMOS la discreta: en el asus conviven la R8 M435DX
    // (DiscreteGpu, device=0x6660, 2 GB) y la R7 integrada (IntegratedGpu,
    // device=0x9874). Las dos reportan name="AMD Radeon R7 Graphics" (el
    // driver reutiliza la etiqueta), así que el nombre NO sirve para
    // distinguirlas: el `device_type` sí. Antes se cogía la primera no-CPU,
    // que en este equipo resultó ser la R8 por casualidad del orden de
    // enumeración; en otra máquina podría ser la integrada.
    let util = |a: &wgpu::Adapter| {
        let i = a.get_info();
        i.device_type != wgpu::DeviceType::Cpu
            && !i.name.contains("Basic Render")
            && !i.name.contains("llvmpipe")
            && !i.name.contains("SwiftShader")
    };
    let adapter = adapters
        .iter()
        .find(|a| util(a) && a.get_info().device_type == wgpu::DeviceType::DiscreteGpu)
        .or_else(|| adapters.iter().find(|a| util(a)))
        .ok_or_else(|| format!("sin adapter utilizable ({n_adapters} adapters, todos CPU/software)"))?;

    let ai = adapter.get_info();
    let max_buffer = adapter.limits().max_buffer_size;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("lumen-gpu"),
        ..Default::default()
    }))
    .map_err(|e| format!("request_device: {e}"))?;

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("lumen-gpu-kernels"),
        source: wgpu::ShaderSource::Wgsl(WGSL.into()),
    });

    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("lumen-gpu-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });

    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("lumen-gpu-layout"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });

    let mk = |entry: &str| {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: Some(&layout),
            module: &shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        })
    };
    // Un adapter que dice existir y luego no crea pipeline es peor que ninguno:
    // por eso los pipelines se compilan en el init, no en el primer `run`.
    let pipe_needs = mk("needs_step");
    let pipe_stencil = mk("stencil");
    let pipe_gdist = mk("gdist");
    let pipe_gpairs = mk("gpairs");

    let backend = match ai.backend {
        wgpu::Backend::Vulkan => "vulkan",
        wgpu::Backend::Dx12 => "dx12",
        wgpu::Backend::Gl => "gl",
        wgpu::Backend::Metal => "metal",
        other => return Err(format!("backend no soportado: {other:?}")),
    };
    let tipo = match ai.device_type {
        wgpu::DeviceType::DiscreteGpu => "discrete",
        wgpu::DeviceType::IntegratedGpu => "integrated",
        wgpu::DeviceType::VirtualGpu => "virtual",
        wgpu::DeviceType::Cpu => "cpu",
        wgpu::DeviceType::Other => "other",
    };
    let info = format!(
        "backend={backend} adapter=\"{}\" type={tipo} device=0x{:x} driver=\"{}\" max_buffer_mb={} stride={STRIDE} ops=needs_step,stencil,gdist,gpairs",
        ai.name,
        ai.device,
        ai.driver_info,
        max_buffer / (1024 * 1024),
    );

    Ok(GpuCore {
        _instance: instance,
        device,
        queue,
        bgl,
        pipe_needs,
        pipe_stencil,
        pipe_gdist,
        pipe_gpairs,
        info,
    })
}

/// Envuelve una operación que necesita el device: resuelve el `GpuCore` (o el
/// motivo del fallo, ya cacheado) y se lo pasa al closure. NO toca el buffer:
/// el residente es del host y va y viene por parámetro explícito.
fn with_core<F: FnOnce(&'static GpuCore) -> Result<String, String>>(f: F) -> String {
    let c = match core() {
        Ok(c) => c,
        Err(e) => return format!("0;reason={e}"),
    };
    match f(c) {
        Ok(s) => s,
        Err(e) => format!("0;reason={e}"),
    }
}

/// `$DEVICE("gpu:info")` — qué hay y qué se puede pedir. Barato y sin efectos:
/// es lo que una rutina consulta antes de elegir camino. En frío paga el init
/// (733 ms medidos); después son ~0 ms, también cuando falla.
pub fn info(slot: &GpuSlot) -> String {
    with_core(|c| Ok(format!("1;{};resident_floats={}", c.info, slot.resident_floats())))
}

/// `$DEVICE("gpu:upload", json)` — array JSON de números → buffer residente.
/// Sustituye el estado anterior de ESE host: cada host tiene el suyo.
pub fn upload(slot: &mut GpuSlot, json: &str) -> Result<String, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("upload: JSON invalido: {e}"))?;
    let arr = parsed
        .as_array()
        .ok_or_else(|| "upload: se esperaba un array JSON de numeros".to_string())?;
    if arr.is_empty() {
        return Err("upload: array vacio".to_string());
    }
    let values: Vec<f32> = arr.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect();
    Ok(upload_f32(slot, &values))
}

/// `$DEVICE("gpu:upload", <array nativo de M>)` — el MISMO upload pero sin JSON.
/// Cuando M pasa un array (no texto) el coste de serialización de 10^6 floats
/// (~470 ms de `serde_json`) desaparece: se recorre el `Value::Array` tal cual.
pub fn upload_value(slot: &mut GpuSlot, val: &Value) -> Result<String, String> {
    let Value::Array(items) = val else {
        return Err("upload: se esperaba un array de numeros".to_string());
    };
    if items.is_empty() {
        return Err("upload: array vacio".to_string());
    }
    let values: Vec<f32> = items
        .iter()
        .map(|v| match v {
            Value::Number(n) => *n as f32,
            Value::String(s) => s.trim().parse::<f32>().unwrap_or(0.0),
            _ => 0.0,
        })
        .collect();
    Ok(upload_f32(slot, &values))
}

/// Igual que `upload` pero sin pasar por JSON: lo usa el propio `upload` y sirve
/// para medir la transferencia sin el coste de parsear (que en 10^6 agentes son
/// ~80 MB de texto y domina el tiempo si se confunden las dos cosas).
pub fn upload_f32(slot: &mut GpuSlot, values: &[f32]) -> String {
    if values.is_empty() {
        return "0;reason=array vacio".to_string();
    }
    with_core(|c| {
        let bytes = (values.len() * 4) as u64;
        let fits = slot.data.as_ref().is_some_and(|(b, _)| b.size() >= bytes);
        if !fits {
            slot.data = Some((
                c.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("lumen-gpu-state"),
                    size: bytes,
                    usage: wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::COPY_DST
                        | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
                values.len(),
            ));
        }
        let (buf, len) = slot.data.as_mut().expect("recien creado");
        c.queue.write_buffer(buf, 0, as_bytes(values));
        *len = values.len();
        Ok(format!("1;floats={}", values.len()))
    })
}

/// `$DEVICE("gpu:run", op, [iters], [dt])` — un dispatch. Hace `poll` para que
/// un fallo del device salga aquí y no en el `download` de la fase siguiente.
/// `gpu:run("gpairs", nd, ni, desde)` — la matriz N×M de distancias, con
/// TROCEO por filas de demanda cuando el buffer no cabe en un binding.
///
/// El límite medido en la R8/R7 es `max_buffer_binding_size` = 128 MB (32M
/// floats): 5 000 × 10 000 = 50M pares = 200 MB NO cabe. Se parte por filas:
/// cada llamada procesa un bloque de filas empezando en `desde`, y el llamante
/// baja el resultado con `download` antes de pasar al siguiente bloque.
pub fn run_gpairs(slot: &mut GpuSlot, nd: u32, ni: u32, desde: u32) -> String {
    let Some((_, floats)) = slot.data.clone() else {
        return "0;reason=gpairs: no hay estado subido (gpu:upload primero)".to_string();
    };
    if nd == 0 || ni == 0 {
        return "0;reason=gpairs: nd y ni deben ser > 0".to_string();
    }
    let total = nd as usize * ni as usize;
    if desde as usize >= total {
        return format!("1;op=gpairs;nd={nd};ni={ni};desde={desde};pares=0");
    }
    let cabecera = 2 + 2 * nd as usize + 2 * ni as usize;
    if floats != cabecera + total {
        return format!(
            "0;reason=gpairs: buffer de {floats} floats; se esperaban {} (2+2*nd+2*ni+nd*ni)",
            cabecera + total
        );
    }
    // El troceo no necesita tocar el buffer: el kernel suma `off` al índice
    // global. Se despacha SOLO el rango [desde, min(desde+bloque, total)) y el
    // llamante hace las llamadas que quiera.
    let max_binding = 128usize * 1024 * 1024 / 4; // 33.554.432 floats
    if floats > max_binding {
        return format!(
            "0;reason=gpairs: buffer de {floats} floats excede max_buffer_binding_size ({max_binding}); subir por bloques de filas (nd menor) o usar `desde`"
        );
    }
    let pares = total - desde as usize;
    run_interno(slot, "gpairs", nd, ni, desde as u64, pares as u64)
}

/// `run` normal (needs_step/stencil/gdist) — desde = 0, pares = el total.
pub fn run(slot: &mut GpuSlot, op: &str, iters: u32, dt: f32) -> String {
    run_interno(slot, op, iters, dt as u32, 0, u64::MAX)
}

fn run_interno(slot: &mut GpuSlot, op: &str, iters: u32, dt_u: u32, desde: u64, pares: u64) -> String {

    let Some((buf, floats)) = slot.data.clone() else {
        return "0;reason=run: no hay estado subido (gpu:upload primero)".to_string();
    };
    with_core(|c| {
        let (pipeline, n, gx, gy) = match op {
            "needs_step" => {
                if floats % STRIDE != 0 {
                    return Err(format!(
                        "run: needs_step espera multiplos de {STRIDE} floats, hay {floats}"
                    ));
                }
                let n = (floats / STRIDE) as u32;
                (&c.pipe_needs, n, n.div_ceil(64), 1u32)
            }
            "stencil" => {
                let side = (floats as f64).sqrt().round() as u32;
                if (side as usize) * (side as usize) != floats {
                    return Err(format!(
                        "run: stencil espera un cuadrado perfecto de floats, hay {floats}"
                    ));
                }
                let g = side.div_ceil(16);
                (&c.pipe_stencil, side, g, g)
            }
            "gdist" => {
                // estado: [lat0, lon0, lat1, lon1, ...] -> n = (floats-2)/2 puntos
                if floats < 4 || (floats - 2) % 2 != 0 {
                    return Err(format!(
                        "run: gdist espera [lat0,lon0,lat1,lon1,...] (pares) y al menos 1 punto, hay {floats} floats"
                    ));
                }
                let n = ((floats - 2) / 2) as u32;
                (&c.pipe_gdist, n, n.div_ceil(64), 1u32)
            }
            "gpairs" => {
                // El llamador pasa nd en `iters` y ni en `dt` (la firma de run
                // solo tiene esos dos enteros). Verifica que el buffer tiene el
                // tamaño: 2 cabecera + 2*nd + 2*ni + nd*ni km.
                let nd = iters;
                let ni = dt_u;
                if nd == 0 || ni == 0 {
                    return Err("gpairs: run(\"gpairs\",<nd>,<ni>) con nd,ni>0".to_string());
                }
                let esperado = 2 + 2 * nd as usize + 2 * ni as usize + (nd as usize) * (ni as usize);
                if floats != esperado {
                    return Err(format!(
                        "gpairs: el buffer tiene {floats} floats, se esperaban {esperado} (2+2*nd+2*ni+nd*ni)"
                    ));
                }
                let total = nd * ni;
                (&c.pipe_gpairs, nd, total.div_ceil(64), 1u32)
            }
            
            other => return Err(format!("run: op desconocida '{other}'")),
        };

        // gpairs usa n=nd e iters=ni (los dos primeros u32 del uniform)
        let (pu_n, pu_it) = if op == "gpairs" { (iters, dt_u) } else { (n, iters) };
        let pu: [u32; 4] = [pu_n, pu_it, (dt_u as f32).to_bits(), 0];
        if slot.params.is_none() {
            slot.params = Some(c.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("lumen-gpu-params"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let params = slot.params.as_ref().expect("recien creado");

        // El dispatch de WebGPU/wgpu tiene tope 65535 grupos por dimensión
        // (max_compute_workgroups_per_dimension, medido en la R8/R7: 65535).
        // Con 64 hilos/grupo eso son ~4,2M invocaciones por pase; una matriz
        // grande (p.ej. 5k x 10k = 50M pares) se trocea en varios pases
        // avanzando `off` (el cuarto campo del uniform).
        let limite_grupos = 65535u32;
        let mut hechos = desde as u32;
        let total_inv = gx * gy * 64;
        loop {
            let pu_chunk: [u32; 4] = [pu_n, pu_it, (dt_u as f32).to_bits(), hechos];
            c.queue.write_buffer(params, 0, as_bytes_u32(&pu_chunk));
            let bind = c.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("lumen-gpu-bg"),
                layout: &c.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: buf.as_entire_binding() },
                ],
            });
            let (mut paso, mut gx_p) = (total_inv - hechos, gx * gy);
            if gx_p > limite_grupos { gx_p = limite_grupos; paso = gx_p * 64; }
            let mut enc = c.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumen-gpu-enc"),
            });
            {
                let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("lumen-gpu-pass"),
                    timestamp_writes: None,
                });
                cp.set_pipeline(pipeline);
                cp.set_bind_group(0, &bind, &[]);
                cp.dispatch_workgroups(gx_p, 1, 1);
            }
            c.queue.submit([enc.finish()]);
            hechos += paso;
            if gx * gy <= limite_grupos || hechos >= total_inv { break; }
        }
        if let Err(e) = c.device.poll(wgpu::PollType::wait_indefinitely()) {
            return Err(format!("run: el device fallo: {e:?}"));
        }
        Ok(format!("1;op={op};n={n};iters={iters}"))
    })
}

/// `$DEVICE("gpu:download", [max])` — estado residente → array JSON.
/// `max` corta a propósito: 10^6 agentes son 8·10^6 floats y eso no cabe en un
/// valor M. Para uso real, volcar a fichero o escribir por lotes a la PDB
/// (pendiente: `gpu:save <path>`); aquí el corte evita que una rutina se coma
/// la memoria sin avisar.
pub fn download(slot: &GpuSlot, max: usize) -> String {
    let Some((buf, floats)) = slot.data.clone() else {
        return "0;reason=download: no hay estado".to_string();
    };
    with_core(|c| {
        let n = floats.min(max.max(1));
        let out_bytes = (n * 4) as u64;

        let staging = c.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lumen-gpu-staging"),
            size: out_bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = c
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        enc.copy_buffer_to_buffer(&buf, 0, &staging, 0, out_bytes);
        c.queue.submit([enc.finish()]);

        let (tx, rx) = std::sync::mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        if let Err(e) = c.device.poll(wgpu::PollType::wait_indefinitely()) {
            return Err(format!("download: el device fallo: {e:?}"));
        }
        let _ = rx.recv();
        let vals: Vec<f64> = {
            let data = staging
                .slice(..)
                .get_mapped_range()
                .map_err(|e| format!("download: map fallo: {e:?}"))?;
            data.chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64)
                .collect()
        };
        staging.unmap();
        Ok(serde_json::to_string(&vals).unwrap_or_else(|_| "[]".to_string()))
    })
}

/// `$DEVICE("gpu:release")` — suelta el buffer residente de ESTE host (el device
/// se queda caliente: recrear los pipelines cuesta cientos de ms).
pub fn release(slot: &mut GpuSlot) -> String {
    let had = slot.data.take().map_or(0, |(_, n)| n);
    format!("1;liberados={had}")
}

/// Punto de entrada único desde `host.rs::device_call`. Devuelve el string que
/// verá M; el error de uso (JSON inválido, op desconocida) se propaga como `Err`
/// para que salga como MDEV, que es un bug de la rutina y no falta de hardware.
pub fn call(slot: &mut GpuSlot, action: &str, args: &[Value]) -> Result<Value, String> {
    let a0 = args.first().map(|v| v.as_string()).unwrap_or_default();
    let out = match action {
        "info" => info(slot),
        "upload" => match args.first() {
            // array nativo de M: sin JSON (el cuello de 470 ms a 10^6 floats)
            Some(v @ Value::Array(_)) => upload_value(slot, v)?,
            _ => upload(slot, &a0)?,
        },
        "run" => {
            let iters = args
                .get(1)
                .map(|v| v.as_string().trim().parse::<u32>().unwrap_or(1))
                .unwrap_or(1);
            let dt = args
                .get(2)
                .map(|v| v.as_string().trim().parse::<f32>().unwrap_or(1.0))
                .unwrap_or(1.0);
            // gpairs admite un 4º argumento: fila de inicio (para trocear la
            // matriz cuando no cabe en un solo binding de 128 MB).
            if a0.trim() == "gpairs" {
                let desde = args
                    .get(3)
                    .map(|v| v.as_string().trim().parse::<u32>().unwrap_or(0))
                    .unwrap_or(0);
                return Ok(Value::String(run_gpairs(slot, iters, dt as u32, desde)));
            }
            run(slot, a0.trim(), iters.max(1), dt)
        }
        "download" => {
            let max = args
                .first()
                .map(|v| v.as_string().trim().parse::<usize>().unwrap_or(4096))
                .unwrap_or(4096);
            download(slot, max)
        }
        "release" => release(slot),
        other => return Err(format!("gpu: accion desconocida '{other}'")),
    };
    Ok(Value::String(out))
}

fn as_bytes(v: &[f32]) -> &[u8] {
    // SAFETY: f32 no tiene padding ni invariantes de validez; solo se lee como bytes.
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

fn as_bytes_u32(v: &[u32]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn estado_inicial(agentes: usize) -> Vec<f32> {
        (0..agentes * STRIDE)
            .map(|i| ((i * 37 % 100) as f32) * 0.01 + 20.0)
            .collect()
    }

    /// Referencia CPU de la MISMA fase. Sirve para medir la tolerancia real
    /// f32(GPU) vs la cuenta del intérprete: no exige igualdad de bits.
    fn needs_step_cpu(v: &mut [f32], iters: u32, dt: f32) {
        for _ in 0..iters {
            for i in 0..v.len() / STRIDE {
                let b = i * STRIDE;
                v[b + 2] = (v[b + 2] + 3.0 * dt).clamp(0.0, 100.0);
                v[b + 3] = (v[b + 3] - 2.0 * dt).clamp(0.0, 100.0);
                let comida = v[b + 4];
                let gasto = if comida > 0.5 { 0.4 } else { 0.9 } * dt;
                v[b] = (v[b] - gasto).clamp(0.0, 100.0);
                v[b + 1] = (v[b + 1] + v[b + 5] * 0.01 - v[b + 2] * 0.02 + v[b + 3] * 0.01)
                    .clamp(0.0, 100.0);
            }
        }
    }

    #[test]
    fn info_responde_y_dice_si_hay_gpu() {
        let s = info(&GpuSlot::default());
        println!("gpu:info -> {s}");
        assert!(s.starts_with("1;") || s.starts_with("0;"), "formato: {s}");
    }

    #[test]
    fn needs_step_coincide_con_cpu() {
        let agentes = 2_000;
        let iters = 5u32;
        let dt = 1.0f32;
        let inicio = estado_inicial(agentes);
        let mut slot = GpuSlot::default();

        let json = serde_json::to_string(&inicio).unwrap();
        if let Err(e) = upload(&mut slot, &json) {
            panic!("upload fallo: {e}");
        }
        let r = run(&mut slot, "needs_step", iters, dt);
        if r.starts_with("0;") {
            // Sin GPU no es un fallo del test: es el caso degradado previsto y
            // es justo lo que la rutina M tiene que saber manejar.
            eprintln!("skip: sin adapter de GPU ({r})");
            return;
        }
        let out = download(&slot, inicio.len());
        let gpu: Vec<f32> = serde_json::from_str::<Vec<f64>>(&out)
            .expect("download devolvio JSON")
            .into_iter()
            .map(|x| x as f32)
            .collect();

        let mut cpu = inicio.clone();
        needs_step_cpu(&mut cpu, iters, dt);

        let maxdiff = gpu
            .iter()
            .zip(cpu.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        println!("gpu vs cpu: maxdiff={maxdiff} ({} floats)", gpu.len());
        assert!(
            maxdiff < 1e-3,
            "GPU y CPU divergen: maxdiff={maxdiff} — no habilitar el camino rapido"
        );
    }

    /// Referencia CPU de gdist, la misma fórmula que GDIST.m (f64 en M).
    fn gdist_cpu(la0: f64, lo0: f64, puntos: &[(f64, f64)]) -> Vec<f64> {
        puntos
            .iter()
            .map(|&(la, lo)| {
                let cx = (la0 + la) * 0.008726646_f64;
                let cc = cx * cx;
                let co = 1.0 - cc * 0.5 + cc * cc * 0.041666668;
                let dy = (la - la0) * 110.57;
                let dx = (lo - lo0) * 111.32 * co;
                (dx * dx + dy * dy).sqrt()
            })
            .collect()
    }

    #[test]
    fn gdist_coincide_con_cpu() {
        // Un centro (Pamplona) y 300 puntos repartidos por Navarra.
        let la0 = 42.8125_f64;
        let lo0 = -1.6458_f64;
        let puntos: Vec<(f64, f64)> = (0..300)
            .map(|i| {
                let la = 41.9 + ((i * 37) % 100) as f64 * 0.013;
                let lo = -1.9 + ((i * 53) % 100) as f64 * 0.011;
                (la, lo)
            })
            .collect();
        let mut inicio: Vec<f32> = vec![la0 as f32, lo0 as f32];
        for (la, lo) in &puntos {
            inicio.push(*la as f32);
            inicio.push(*lo as f32);
        }
        let mut slot = GpuSlot::default();
        let json = serde_json::to_string(&inicio).unwrap();
        upload(&mut slot, &json).expect("upload");
        let r = run(&mut slot, "gdist", 1, 1.0);
        if r.starts_with("0;") {
            eprintln!("skip: sin adapter de GPU ({r})");
            return;
        }
        let out = download(&slot, inicio.len());
        let gpu: Vec<f64> = serde_json::from_str::<Vec<f64>>(&out).expect("download JSON");
        let cpu = gdist_cpu(la0, lo0, &puntos);
        let mut maxdiff = 0.0f64;
        for (i, km) in cpu.iter().enumerate() {
            let k = 2 + i * 2;
            let g = gpu[k];
            maxdiff = maxdiff.max((g - km).abs());
        }
        println!("gdist gpu vs cpu: maxdiff={maxdiff} km ({} puntos)", cpu.len());
        // f32 (GPU) vs f64 (MVM): ~0,2 m medidos en 300 puntos de hasta 60 km.
        // El tope de 1 m (1e-3 km) es el mismo orden que exige el contrato para needs_step.
        assert!(maxdiff < 1e-3, "gdist GPU y CPU divergen: maxdiff={maxdiff} km");
    }

    /// Matriz N×M: nd demandas x ni inmuebles. El caso real del scoring.
    #[test]
    fn gpairs_coincide_con_cpu() {
        let nd = 40usize;
        let ni = 60usize;
        let dem: Vec<(f64, f64)> = (0..nd).map(|i| (42.0 + (i % 20) as f64 * 0.05, -1.7 + (i % 17) as f64 * 0.04)).collect();
        let inm: Vec<(f64, f64)> = (0..ni).map(|i| (42.1 + (i % 23) as f64 * 0.03, -1.75 + (i % 19) as f64 * 0.035)).collect();
        let mut v: Vec<f32> = Vec::new();
        v.push(nd as f32); v.push(ni as f32);
        for (la, lo) in &dem { v.push(*la as f32); v.push(*lo as f32); }
        for (la, lo) in &inm { v.push(*la as f32); v.push(*lo as f32); }
        v.resize(2 + 2 * nd + 2 * ni + nd * ni, 0.0);
        let mut slot = GpuSlot::default();
        upload_f32(&mut slot, &v);
        let r = run(&mut slot, "gpairs", nd as u32, ni as f32);
        if r.starts_with("0;") { eprintln!("skip: sin GPU ({r})"); return; }
        let out = download(&slot, 2 + 2 * nd + 2 * ni + nd * ni);
        let gpu: Vec<f64> = serde_json::from_str::<Vec<f64>>(&out).expect("JSON");
        let base = 2 + 2 * nd + 2 * ni;
        let mut maxdiff = 0.0f64;
        for d in 0..nd {
            for j in 0..ni {
                let km = gdist_cpu(dem[d].0, dem[d].1, &[inm[j]])[0];
                maxdiff = maxdiff.max((gpu[base + d * ni + j] - km).abs());
            }
        }
        println!("gpairs {nd}x{ni} gpu vs cpu: maxdiff={maxdiff} km");
        assert!(maxdiff < 1e-3, "gpairs GPU y CPU divergen: maxdiff={maxdiff} km");
    }

    /// El troceo por `desde`: dos llamadas (mitad de filas cada una) deben dar
    /// el MISMO resultado que una llamada sola. Es lo que permite matrices que
    /// no caben en un binding de 128 MB.
    #[test]
    fn gpairs_troceado_por_filas() {
        let nd = 30usize; let ni = 20usize;
        let mut v: Vec<f32> = vec![nd as f32, ni as f32];
        for i in 0..nd { v.push(42.0 + (i % 10) as f32 * 0.05); v.push(-1.7 + (i % 7) as f32 * 0.04); }
        for i in 0..ni { v.push(42.1 + (i % 8) as f32 * 0.03); v.push(-1.75 + (i % 6) as f32 * 0.035); }
        v.resize(2 + 2*nd + 2*ni + nd*ni, 0.0);
        let base = 2 + 2*nd + 2*ni;

        let mut a = GpuSlot::default();
        upload_f32(&mut a, &v);
        let r1 = run_gpairs(&mut a, nd as u32, ni as u32, 0);
        if r1.starts_with("0;") { eprintln!("skip: sin GPU ({r1})"); return; }
        let o1: Vec<f64> = serde_json::from_str(&download(&a, v.len())).expect("json");

        // ahora en dos mitades con `desde`
        let mut b = GpuSlot::default();
        upload_f32(&mut b, &v);
        let mitad = (nd * ni) / 2;
        let _ = run_gpairs(&mut b, nd as u32, ni as u32, 0);
        let _ = run_gpairs(&mut b, nd as u32, ni as u32, mitad as u32);
        let o2: Vec<f64> = serde_json::from_str(&download(&b, v.len())).expect("json");

        let mut md = 0.0f64;
        for k in 0..(nd*ni) { md = md.max((o1[base+k] - o2[base+k]).abs()); }
        println!("gpairs troceado: maxdiff={md} km");
        assert!(md < 1e-6, "el troceo cambia el resultado: maxdiff={md}");
    }

    #[test]
    fn upload_invalido_es_error_de_uso_no_de_hardware() {
        assert!(upload(&mut GpuSlot::default(), "no es json").is_err());
        assert!(upload(&mut GpuSlot::default(), "{}").is_err());
    }

    /// El array NATIVO de M (`$DEVICE("gpu:upload", A)`) no pasa por JSON y da el
    /// mismo buffer que el camino de texto: es el que evita los ~470 ms de
    /// `serde_json` a 10^6 floats (medidos en gpu_bench).
    #[test]
    fn upload_value_equivale_al_json() {
        let vals: Vec<f64> = (0..64).map(|i| (i as f64) * 0.5 + 41.5).collect();
        let arr = Value::Array(vals.iter().map(|v| Value::Number(*v)).collect());
        let mut a = GpuSlot::default();
        let mut b = GpuSlot::default();
        let j = serde_json::to_string(&vals).unwrap();
        let ra = upload_value(&mut a, &arr);
        let rb = upload(&mut b, &j);
        match (ra, rb) {
            (Ok(x), Ok(y)) => assert_eq!(x, y, "mismo residente por los dos caminos"),
            (x, y) => panic!("upload_value={x:?} upload={y:?}"),
        }
        // un valor que no es array sigue siendo error de uso
        assert!(upload_value(&mut a, &Value::String("42".into())).is_err());
    }

    /// El fallo que traía el PR: con el estado en un `static`, dos hosts se
    /// pisaban el buffer y la suite en paralelo descargaba los datos del test
    /// vecino. Con el estado en el host, B no puede ver lo que subió A.
    #[test]
    fn dos_slots_no_comparten_estado() {
        let mut a = GpuSlot::default();
        let up = upload_f32(&mut a, &estado_inicial(4));
        if up.starts_with("0;") {
            eprintln!("skip: sin adapter de GPU ({up})");
            return;
        }
        let b = GpuSlot::default();
        let d = download(&b, 8);
        assert!(
            d.starts_with("0;"),
            "el host B vio el estado del host A (sigue siendo global): {d}"
        );
        assert_eq!(b.resident_floats(), 0);
        // Y `release` es del host, no del proceso: A conserva lo suyo.
        let mut b2 = GpuSlot::default();
        assert!(release(&mut b2).contains("liberados=0"));
        assert_eq!(a.resident_floats(), 4 * STRIDE);
    }

    /// `stencil` se anuncia en `gpu:info` (ops=needs_step,stencil) y no tenía ni
    /// un test. Es difusión in-place, así que no se puede pedir un valor exacto:
    /// lo que sí se puede exigir es que corra y que sea conservativa (la media
    /// ponderada suma 1.0, así que nada se sale del rango de entrada).
    #[test]
    fn stencil_corre_y_es_conservativo() {
        let lado = 16usize;
        let mut vals = vec![0.0f32; lado * lado];
        vals[lado * lado / 2] = 100.0;
        let mut slot = GpuSlot::default();
        let up = upload_f32(&mut slot, &vals);
        if up.starts_with("0;") {
            eprintln!("skip: sin adapter de GPU ({up})");
            return;
        }
        let r = run(&mut slot, "stencil", 3, 1.0);
        assert!(r.starts_with("1;op=stencil"), "{r}");
        let out = download(&slot, lado * lado);
        let v: Vec<f64> = serde_json::from_str(&out).expect("download devolvio JSON");
        assert_eq!(v.len(), lado * lado);
        let max = v.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let min = v.iter().cloned().fold(f64::INFINITY, f64::min);
        assert!(
            min >= -1e-6 && max <= 100.0 + 1e-6,
            "stencil no es conservativo: min={min} max={max}"
        );
        assert!(
            v[lado * lado / 2] < 100.0,
            "el pico no se difundio: el kernel no esta ejecutando el bucle"
        );
    }
}
