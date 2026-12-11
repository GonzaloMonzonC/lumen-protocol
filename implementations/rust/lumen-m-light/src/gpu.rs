//! Device `gpu:*` — cómputo en GPU por fases (feature `gpu`, solo nativo).
//!
//! Contrato (el mismo patrón que `$DEVICE("llm:call")`): M decide QUÉ fase toca
//! y con qué parámetros; la GPU solo ejecuta la parte numérica sobre un estado
//! empaquetado SoA (`f32`, `STRIDE` por agente). La PDB sigue siendo la fuente
//! de verdad: esto es una calculadora, no un almacén.
//!
//!     S ok=$DEVICE("gpu:upload", ^SERIE("estado"))   ; JSON [f32…] → buffer residente
//!     S r=$DEVICE("gpu:run","needs_step","20")       ; 20 "horas" en un dispatch
//!     S ^SERIE("nuevo")=$DEVICE("gpu:download","64") ; solo lo que quepa en M
//!     I ok=0 D FASE_CPU^PUEBLO                       ; fallback obligatorio
//!
//! **Nunca devuelve Err por falta de hardware**: sin adapter responde
//! `"0;reason=…"` para que la rutina M caiga a su camino en CPU en vez de
//! abortar con MDEV. El `Err` se reserva para uso incorrecto (JSON inválido,
//! op desconocida), que sí es un bug de la rutina.
//!
//! Dos cosas que este módulo NO hace, a propósito:
//!  - no interpreta M en kernels (ramas + subkeys string = divergencia de warps);
//!  - no da el mismo bit que el intérprete: la MVM calcula en f64 y GCN3 en f32.
//!    El test `needs_step_coincide_con_cpu` mide la tolerancia real; habilitar
//!    un camino rápido exige ese test en verde con la ε acordada.

use std::sync::{Mutex, OnceLock};

use crate::value::Value;

/// Floats por agente en el layout SoA (energia, animo, hambre, social, comida,
/// dinero, x, y). Cambiarlo rompe la compatibilidad con las rutinas M: va
/// versionado en `gpu:info` (`stride=8`).
pub const STRIDE: usize = 8;

const WGSL: &str = r#"
struct P { n: u32, iters: u32, dt: f32, pad: f32 };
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

struct GpuState {
    /// El `Instance` debe vivir más que los buffers creados con él.
    _instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    bgl: wgpu::BindGroupLayout,
    pipe_needs: wgpu::ComputePipeline,
    pipe_stencil: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    /// (buffer residente, nº de floats)
    data: Option<(wgpu::Buffer, usize)>,
    info: String,
}

static STATE: OnceLock<Mutex<Option<GpuState>>> = OnceLock::new();

fn slot() -> &'static Mutex<Option<GpuState>> {
    STATE.get_or_init(|| Mutex::new(None))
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

fn init() -> Result<GpuState, String> {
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
    let adapter = adapters
        .iter()
        .find(|a| {
            let i = a.get_info();
            i.device_type != wgpu::DeviceType::Cpu
                && !i.name.contains("Basic Render")
                && !i.name.contains("llvmpipe")
                && !i.name.contains("SwiftShader")
        })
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

    let params = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("lumen-gpu-params"),
        size: 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let backend = match ai.backend {
        wgpu::Backend::Vulkan => "vulkan",
        wgpu::Backend::Dx12 => "dx12",
        wgpu::Backend::Gl => "gl",
        wgpu::Backend::Metal => "metal",
        other => return Err(format!("backend no soportado: {other:?}")),
    };
    let info = format!(
        "backend={backend} adapter=\"{}\" driver=\"{}\" max_buffer_mb={} stride={STRIDE} ops=needs_step,stencil",
        ai.name,
        ai.driver_info,
        max_buffer / (1024 * 1024),
    );

    Ok(GpuState {
        _instance: instance,
        device,
        queue,
        bgl,
        pipe_needs,
        pipe_stencil,
        params,
        data: None,
        info,
    })
}

fn with_state<F: FnOnce(&mut GpuState) -> Result<String, String>>(f: F) -> String {
    let mut guard = match slot().lock() {
        Ok(g) => g,
        Err(_) => return "0;reason=mutex envenenado".to_string(),
    };
    if guard.is_none() {
        match init() {
            Ok(s) => *guard = Some(s),
            Err(e) => return format!("0;reason={e}"),
        }
    }
    match f(guard.as_mut().expect("init dejo el estado")) {
        Ok(s) => s,
        Err(e) => format!("0;reason={e}"),
    }
}

/// `$DEVICE("gpu:info")` — qué hay y qué se puede pedir. Barato y sin efectos:
/// es lo que una rutina consulta antes de elegir camino.
pub fn info() -> String {
    with_state(|s| {
        let resident = s.data.as_ref().map_or(0, |(_, n)| *n);
        Ok(format!("1;{};resident_floats={resident}", s.info))
    })
}

/// `$DEVICE("gpu:upload", json)` — array JSON de números → buffer residente.
/// Sustituye el estado anterior (no hay multi-buffer: un nodo, una simulación).
pub fn upload(json: &str) -> Result<String, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("upload: JSON invalido: {e}"))?;
    let arr = parsed
        .as_array()
        .ok_or_else(|| "upload: se esperaba un array JSON de numeros".to_string())?;
    if arr.is_empty() {
        return Err("upload: array vacio".to_string());
    }
    let values: Vec<f32> = arr.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect();
    Ok(upload_f32(&values))
}

/// Igual que `upload` pero sin pasar por JSON: lo usa el propio `upload` y sirve
/// para medir la transferencia sin el coste de parsear (que en 10^6 agentes son
/// ~80 MB de texto y domina el tiempo si se confunden las dos cosas).
pub fn upload_f32(values: &[f32]) -> String {
    if values.is_empty() {
        return "0;reason=array vacio".to_string();
    }
    with_state(|s| {
        let bytes = (values.len() * 4) as u64;
        let fits = s.data.as_ref().is_some_and(|(b, _)| b.size() >= bytes);
        if !fits {
            s.data = Some((
                s.device.create_buffer(&wgpu::BufferDescriptor {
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
        let (buf, len) = s.data.as_mut().expect("recien creado");
        s.queue.write_buffer(buf, 0, as_bytes(values));
        *len = values.len();
        Ok(format!("1;floats={}", values.len()))
    })
}

/// `$DEVICE("gpu:run", op, [iters], [dt])` — un dispatch. Hace `poll` para que
/// un fallo del device salga aquí y no en el `download` de la fase siguiente.
pub fn run(op: &str, iters: u32, dt: f32) -> String {
    with_state(|s| {
        let Some((buf, floats)) = s.data.clone() else {
            return Err("run: no hay estado subido (gpu:upload primero)".to_string());
        };
        let (pipeline, n, gx, gy) = match op {
            "needs_step" => {
                if floats % STRIDE != 0 {
                    return Err(format!(
                        "run: needs_step espera multiplos de {STRIDE} floats, hay {floats}"
                    ));
                }
                let n = (floats / STRIDE) as u32;
                (&s.pipe_needs, n, n.div_ceil(64), 1u32)
            }
            "stencil" => {
                let side = (floats as f64).sqrt().round() as u32;
                if (side as usize) * (side as usize) != floats {
                    return Err(format!(
                        "run: stencil espera un cuadrado perfecto de floats, hay {floats}"
                    ));
                }
                let g = side.div_ceil(16);
                (&s.pipe_stencil, side, g, g)
            }
            other => return Err(format!("run: op desconocida '{other}'")),
        };

        let pu: [u32; 4] = [n, iters, dt.to_bits(), 0];
        s.queue.write_buffer(&s.params, 0, as_bytes_u32(&pu));

        let bind = s.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lumen-gpu-bg"),
            layout: &s.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: s.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: buf.as_entire_binding(),
                },
            ],
        });

        let mut enc = s
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumen-gpu-enc"),
            });
        {
            let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("lumen-gpu-pass"),
                timestamp_writes: None,
            });
            cp.set_pipeline(pipeline);
            cp.set_bind_group(0, &bind, &[]);
            cp.dispatch_workgroups(gx, gy, 1);
        }
        s.queue.submit([enc.finish()]);
        if let Err(e) = s.device.poll(wgpu::PollType::wait_indefinitely()) {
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
pub fn download(max: usize) -> String {
    with_state(|s| {
        let Some((buf, floats)) = s.data.clone() else {
            return Err("download: no hay estado".to_string());
        };
        let n = floats.min(max.max(1));
        let out_bytes = (n * 4) as u64;

        let staging = s.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lumen-gpu-staging"),
            size: out_bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = s
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        enc.copy_buffer_to_buffer(&buf, 0, &staging, 0, out_bytes);
        s.queue.submit([enc.finish()]);

        let (tx, rx) = std::sync::mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        if let Err(e) = s.device.poll(wgpu::PollType::wait_indefinitely()) {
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

/// `$DEVICE("gpu:release")` — suelta el buffer residente (el device se queda
/// caliente: recrear los pipelines cuesta cientos de ms).
pub fn release() -> String {
    with_state(|s| {
        let had = s.data.take().map_or(0, |(_, n)| n);
        Ok(format!("1;liberados={had}"))
    })
}

/// Punto de entrada único desde `host.rs::device_call`. Devuelve el string que
/// verá M; el error de uso (JSON inválido, op desconocida) se propaga como `Err`
/// para que salga como MDEV, que es un bug de la rutina y no falta de hardware.
pub fn call(action: &str, args: &[Value]) -> Result<Value, String> {
    let a0 = args.first().map(|v| v.as_string()).unwrap_or_default();
    let out = match action {
        "info" => info(),
        "upload" => upload(&a0)?,
        "run" => {
            let iters = args
                .get(1)
                .map(|v| v.as_string().trim().parse::<u32>().unwrap_or(1))
                .unwrap_or(1);
            let dt = args
                .get(2)
                .map(|v| v.as_string().trim().parse::<f32>().unwrap_or(1.0))
                .unwrap_or(1.0);
            run(a0.trim(), iters.max(1), dt)
        }
        "download" => {
            let max = args
                .first()
                .map(|v| v.as_string().trim().parse::<usize>().unwrap_or(4096))
                .unwrap_or(4096);
            download(max)
        }
        "release" => release(),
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
        let s = info();
        println!("gpu:info -> {s}");
        assert!(s.starts_with("1;") || s.starts_with("0;"), "formato: {s}");
    }

    #[test]
    fn needs_step_coincide_con_cpu() {
        let agentes = 2_000;
        let iters = 5u32;
        let dt = 1.0f32;
        let inicio = estado_inicial(agentes);

        let json = serde_json::to_string(&inicio).unwrap();
        if let Err(e) = upload(&json) {
            panic!("upload fallo: {e}");
        }
        let r = run("needs_step", iters, dt);
        if r.starts_with("0;") {
            // Sin GPU no es un fallo del test: es el caso degradado previsto y
            // es justo lo que la rutina M tiene que saber manejar.
            eprintln!("skip: sin adapter de GPU ({r})");
            return;
        }
        let out = download(inicio.len());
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

    #[test]
    fn upload_invalido_es_error_de_uso_no_de_hardware() {
        assert!(upload("no es json").is_err());
        assert!(upload("{}").is_err());
    }
}
