# LUMEN — Benchmarks de rendimiento


[English](BENCHMARKS.md)

> **¿Qué cifras son las vigentes?**
>
> | Sección | Máquina | Fecha | Autoridad |
> |---|---|---|---|
> | [Re-medición — enero 2027](#re-medición--enero-2027-motor-031) | Lenovo L13, i7-10510U | **2027-01-02** | ✅ **Vigente.** Misma máquina y banco, 3 pasadas, carga de CPU 4–10 % antes de cada una. |
> | [Ledger — re-medición enero 2027](#ledger--re-medición-enero-2027-motor-031) | Lenovo L13, i7-10510U | **2027-01-02** | ✅ **Vigente.** `bench_lumen`, p50 sobre 2–10 k ops. `fsync` sigue siendo el techo (≈512 µs). |
> | [Motor nativo — sin frontera](#motor-nativo--sin-frontera-añadido-2026-11-24) | Lenovo L13, i7-10510U | **2026-11-24** | ⚠️ Superada por la re-medición de enero 2027 (pre-optimizaciones de dic). |
> | [Nodo inmo completo en L13 — enero 2027](#nodo-inmo-completo-en-l13--enero-2027) | Lenovo L13, i7-10510U, NVMe, iGPU Vulkan | **2027-01-01** | ✅ **Vigente para un nodo completo.** Rutas HTTP, cruce geo GPU vs CPU, E/S NVMe. |
> | [Diciembre 2026 — motor en el asus](#diciembre-2026--motor-en-el-asus) | asus, Windows | **2026-12-29** | ⚠️ Se conserva como registro de cambios de M-Light (25–29 dic). Los tiempos de ruta quedan superados por la sección de L13. |
> | [Micro-operaciones](#micro-operaciones-microsegundos) | mixta | 2026 | ⚠️ Leer junto con la sección anterior. |
> | [M-Light Rust v3 — Fase 5](#m-light-rust-v3--fase-5-2026-07-15) | Apple Silicon | 2026-07-15 | 📜 Histórica. Rust frente al evaluador Python viejo. Se conserva como registro. |
> | [MVM Tokio — Fase 6](#mvm-tokio--fase-6-2026-07-15) | Apple Silicon | 2026-07-15 | 📜 Histórica. Comparativa de schedulers. |
>
> **Las secciones de julio (Apple Silicon) no son comparables con las de noviembre (i7-10510U).**
> Máquina distinta, generación distinta del motor. No mezclar una cifra de una tabla con la de otra.
>
> **Toda cifra de aquí debe decir: qué midió, en qué máquina y cuándo.** Si una cifra de este
> fichero no lo dice, trátala como un fallo y abre un issue. Los valores absolutos dependen
> mucho de la carga de la máquina — un benchmark nuestro llegó a publicar «registrar una
> decisión = 25 µs» y el coste real, firmado y durable, era **553 µs**. La aritmética que lo
> destapó está en la cabecera de
> [`bench_lumen.rs`](../../implementations/rust/lumen-nodo/src/bin/bench_lumen.rs) para que nadie
> vuelva a citarlo mal.
---

## M-Light Rust v3 — Fase 5 (2026-07-15)

Apple Silicon arm64, macOS 15.7.7, Python 3.14.6, build Rust `--release`.
Las cifras Rust incluyen ctypes, JSON request/response y allocation de
strings; son el coste observable desde Python, no un benchmark nativo ideal.

| Escenario | Python mediana | Rust FFI mediana | Lectura |
|-----------|----------------:|-----------------:|---------|
| compilar 1 línea | 1,291 µs | 2,208 µs | domina la frontera FFI |
| compilar 4 líneas | 4,542 µs | 3,500 µs | Rust 1,30× más rápido |
| compilar + ejecutar 4 líneas | 8,250 µs | 10,708 µs | JSON domina script diminuto |
| ejecutar 4 líneas precompiladas | 4,250 µs | 12,083 µs | se reenvía bytecode JSON completo |
| FOR 1→100 | 269,875 µs | 67,959 µs | Rust **3,97× más rápido** |

Conclusión: el port ya gana cuando hay trabajo real dentro del VM. En scripts
de 1-4 instrucciones la ABI JSON cuesta más que la ejecución; Fase 6 elimina
esa copia en Jobs manteniendo handles/programas residentes en el scheduler.
SQLite no participa en esta medición y continúa como almacenamiento canónico.
Raw reproducible: `implementations/rust/lumen-m-light/benchmark_rust_vs_python.json`.

## MVM Tokio — Fase 6 (2026-07-15)

Mismo Apple Silicon y misma SQLite vía `pdb_tools` para ambos schedulers.
Carga: 50 Jobs de 5 SET locales, 50 mensajes durables y restore de 100
Jobs. No es un benchmark de VM puro: mide deliberadamente persistencia.

| Escenario | Python | Rust Tokio | Lectura |
|-----------|-------:|-----------:|---------|
| spawn | 1.362 Jobs/s | 1.347 Jobs/s | equivalentes (Rust -1,1%) |
| tick completo | 1.376 Jobs/s | 1.365 Jobs/s | equivalentes (Rust -0,8%) |
| mailbox durable | 20.495 msg/s | 3.959 msg/s | Python legacy no hace READ en WAITING; no son garantías equivalentes |
| restore 100 Jobs | 10,76 ms | **4,16 ms** | Rust 2,58× más rápido |

La cifra de mailbox no es un speedup objetivo ni una comparación semántica
perfecta: el scheduler Python actual termina el Job ante READ vacío en esa
carga, mientras Rust persiste el mensaje y la transición WAITING→READY.
La conclusión útil es que el callback/SQLite, no Tokio ni el bytecode, domina
Jobs diminutos. Raw reproducible:
`implementations/rust/lumen-mvm/benchmark_tokio_vs_python.json`.

**Fecha:** 2026-07-12
**Entorno:** Python 3.11, Windows 10, AMD Ryzen

## Almacén PDB — SQLite WAL (añadido 2026-07-14, macOS/Apple Silicon)

Tras centralizar los PRAGMAs en `_apply_pragmas()` (WAL + synchronous=NORMAL +
mmap 256MB). BD scratch sin triggers/índices; un commit por SET como hace
`tool_set`.

| Escenario | Resultado |
|-----------|-----------|
| SQL crudo, journal DELETE (antes) | 5.066 SET/s |
| SQL crudo, journal WAL (ahora) | 88.696 SET/s (~18×) |
| `tool_set` API, sin lectores | 21.359 SET/s |
| `tool_set` API, sostenido 6 s con 3 lectores concurrentes | **15.212 SET/s, 0 errores** |
| 3 lectores (`tool_get`+`tool_order`) durante escritura sostenida | ~22.000 ops/s cada uno, **0 `database is locked`** |

Referencia pre-WAL en producción: ~115-130 SET/s (bloqueo escritor↔lectores).
El salto real de la API es ~120×. WAL es persistente en el fichero de BD:
las conexiones que no tocan el pragma lo heredan automáticamente.

## Diciembre 2026 — motor en el asus

Medido en el **asus** (Windows, `lumen-mvm` sobre la PDB del inmo) al aplicar los
cambios de M-Light del 25–29 de diciembre. No es un banco aislado: son las cifras
de rutinas reales antes y después del cambio.

| Qué cambió | Antes | Después |
|---|---:|---:|
| `Value::String(Arc<String>)` + atajo de concatenación (`X = X _ resto`) — TW4 | 491 ms | **243 ms** |
| igual, antes de los atajos | 35,6 s | 491 ms |
| `$O`: tope de la caché de hijos 32 → 65536 | — | scan **1,55–2,3×** más rápido |
| `^HTTP` solo en RAM (antes en LMDB) — escribir un cuerpo de respuesta | 33 s | **ms** |
| ruta `estado` | — | 218 ms |
| ruta `boot` | — | 5,1 s |

Notas: `Arc<str>` (inmutable) lo empeoró (19,8 s) — por eso `Arc<String>`. El tope
65536 y `enumerate_children` con un cursor (`prefix_iter`) van en el mismo cambio.
`$JUSTIFY` con widths grandes (65536) fue un arreglo de pánico, no de velocidad.

## Nodo inmo completo en L13 — enero 2027

Primera medición de un **nodo entero** (no micro-operaciones): `lumen-mvm 0.3.1`
(M-Light 3.0.0-rust) sirviendo la PDB del inmo real, `C:\LUMEN\inmo\inmo.lmdb` (1 074 MB),
HTTP en `127.0.0.1:8202`. Reconstruido en un PC **bueno pero viejo**.

**Entorno: Lenovo T490s (20R3), Intel i7-10510U (4C/8T, 2,30 GHz), 16 GB RAM,
Samsung PM981 NVMe 512 GB, Intel UHD Graphics (integrada, Vulkan).**

### Rutas HTTP del nodo (mediana de 5 peticiones, local)

| ruta | asus (2026-12-25) | **L13 (2027-01-01)** | payload | mejora |
|---|---:|---:|---:|---:|
| `altas` | 1 121 ms | **2 ms** | 22 B | 560× |
| `cambios` | 1 121 ms | **2 ms** | 24 B | 560× |
| `estado` | 3 222 ms | **39 ms** | 106 B | 82× |
| `boot` | 6 776 ms | **1 358 ms** | 8,2 MB | 5× |
| `gestiones` | 54 ms | **56 ms** | 1,5 MB | igual (E/S pura) |

⚠️ `sync` (1,8 KB vs 67 KB) y `externos` (1,8 MB vs 2,8 MB) tenían **payload distinto** en
ambas máquinas y no son comparación limpia — por eso no van en la tabla.

Lo que `MEDICION-NODO.md` diagnosticaba como «el coste está en la rutina M» (un `altas` de
25 B tardando 1,1 s) **desaparece en L13**: 2 ms. El peor caso real, `boot`, baja de 6,8 s
a 1,4 s.

### Cruce geo por distancia — GPU Vulkan vs CPU (mismo dato, mismo código)

`$DEVICE("gpu:info")` → `backend=vulkan adapter="Intel(R) UHD Graphics" type=integrated
max_buffer_mb=4095 ops=gdist,gpairs`: **GPU nativa real, no emulación.**
Cruce 310 demandas × 2 445 inmuebles = 758 000 pares → **154 959 pares ≤ 5 km, idénticos
con y sin GPU.**

| fase | GPU (Vulkan) | CPU (Python) |
|---|---:|---:|
| leer `^GEO` (rutina M) | 540 ms | 540 ms |
| **calcular** | **697 ms** | **383 ms** |
| embalaje JSON (3,8 MB in / 12,9 MB out) | 1 479 ms | — |
| **total** | **2 112 ms** | **899 ms** |

**La GPU integrada pierde incluso en el cálculo puro** (697 vs 383 ms): 758 k comparaciones
son muy poco trabajo y el overhead Vulkan + el paso del buffer por fichero lo dominan.
Resultado honesto: **no activar `gpairs` por defecto en una iGPU**; queda para GPU dedicada o
rejillas de distancia mucho mayores. Desglose del camino GPU: escribir buffer 415 ms +
upload/compute/download 697 ms + leer salida 293 ms + filtrar en Python 136 ms.
Raw: `docs/RENDIMIENTO-L13.md` en `lumen-inmo` y `tools/bench_gpu.py`.

### Disco — NVMe (LMDB `data.mdb`, 1 074 MB)

| métrica | NVMe (L13) | HDD mecánico (referencia) |
|---|---:|---:|
| secuencial 1 MB | **1 670 MB/s** | ~150 MB/s |
| aleatoria 4 KB | **0,008 ms/op (129 000 IOPS)** | ~8 ms/op (~120 IOPS) |

LMDB lee por páginas de forma mayoritariamente aleatoria (`^GEO`, `^RUTINAS`, `^INMO`), así
que ese ~1000× en latencia aleatoria es la explicación más probable de los `altas`/`estado`
en milisegundos. **El HDD no está medido aquí** (solo había NVMe; el `Z:` es un NAS por SMB):
la columna HDD es referencia conocida y debe tratarse como tal.

## Ledger — re-medición enero 2027 (motor 0.3.1)

Mismo L13, mismo banco (`bench_lumen`, `--features motor-lmdb`), 2 000–10 000 ops, p50.
Además se arregló el build de `lumen-nodo` (declara `default-features = false`, así que
`ext.rs` no compilaba sin la feature `dll` — dos llamadas a `abrir()` sin guardar).

| Operación (p50) | 2026-11-27 | **2027-01-02** | cambio |
|---|---:|---:|---:|
| Leer LMDB | 2,6 µs | **2,2 µs** | 1,2× |
| Leer LMDB, almacén durable | 3,2 µs | **2,5 µs** | 1,3× |
| Hash de un hecho (SHA-256) | 12 µs | **4,1 µs** | 2,9× |
| Escribir LMDB, `nosync` | 27 µs | **19,6 µs** | 1,4× |
| Firmar (Ed25519) | 36 µs | **29,9 µs** | 1,2× |
| Verificar firma | 68 µs | **49,9 µs** | 1,4× |
| Escribir LMDB, durable | 495 µs | **354 µs** | 1,4× |
| **Firmar + escribir, durable (`fsync`)** | **553 µs** | **511,9 µs** | 1,08× |
| Reconstruir 10 200 decisiones | 112 ms | **84,3 ms** | 1,3× |
| Digest de 10 200 hechos | 57 ms | **45,6 ms** | 1,25× |

**El titular honesto no cambia: `fsync` es el techo (≈512 µs p50, p99 1,8 ms, p99.9 23 ms).**
Cada pieza no durable es 1,2–2,9× más rápida (el hash 2,9×), pero firmar + persistir un
hecho está limitado por el volcado a disco. Esa es la cifra que se cita para una decisión.

## Micro-operaciones (microsegundos)

| Operación | Tiempo (μs) | Descripción |
|-----------|-----------|-------------|
| compile (1 línea) | 5,6 | `S x=42 W x Q` |
| compile (4 líneas) | 16,4 | `S x=42` `S y=x+1` `W y` `Q` |
| SET x=42 + exec | 17,4 | Una asignación de variable |
| SET + aritmética (3 ops) | 11,4 | `S x=10 S y=x+5 S z=x*y` |
| `$P("a,b,c",",",2)` | 8,4 | Extraer pieza → "b" |
| `$E("hello",3,7)` | 12,3 | Extraer subcadena → "llo w" |
| `$TR("hello","aeiou","-----")` | 24,4 | Traducción de caracteres |

## Re-medición — enero 2027 (motor 0.3.1)

Las cifras del 2026-11-24 se tomaron en la misma máquina pero **antes** de las
optimizaciones de M-Light del 25–29 de diciembre (`Arc<String>`, caché de `$O` a 65536,
`^HTTP` en RAM) y del trabajo de diciembre sobre los cuerpos `IF`. Se repitió en el mismo
L13 con el build actual (`lumen-mvm 0.3.1`, `bench_nativo.rs`), **3 pasadas, carga de CPU
4–10 % antes de cada una**, 20 000 iteraciones/caso; se publica la mediana de las medianas
de cada pasada + el rango:

| caso (p50) | 2026-11-24 | **2027-01-02** | mediana | rango entre pasadas |
|---|---:|---:|---:|---|
| compile (1 línea) | 3,6 µs | **1,3 µs** | 1,30 | 1,30 – 1,70 |
| ejecutar 1 asignación | 4,6 µs | **1,7 µs** | 1,70 | 1,70 – 2,10 |
| compile (4 líneas) | 8,3 µs | **3,0 µs** | 3,00 | 2,90 – 3,60 |
| aritmética (3 ops) | 2,3 µs | **1,4 µs** | 1,40 | 1,40 – 1,50 |
| `$ORDER` (10 items) | 7,0 µs | **3,6 µs** | 3,60 | 3,50 – 4,80 |
| global SET/GET | — | **5,8 µs** | 5,80 | 5,70 – 7,90 |
| bucle 100 iteraciones | 268 µs | **132 µs** | 132,3 | 131,9 – 135,5 |

**≈2× más rápido en todo** (1,9–2,7× según el caso). Misma máquina, mismo banco — lo único
que cambia es el motor. Confirma que el trabajo de diciembre en M-Light se nota en el
compilador/ejecutor, no solo en las rutas HTTP (ver la sección del nodo inmo).

Nota: `ejecutar` crea un `MemoryHost` nuevo por iteración, así que un servicio que reutiliza
el host es igual o más rápido que esta tabla. Raw: `cargo test --release --test bench_nativo
-- --nocapture` en `implementations/rust/lumen-m-light`.

## Motor nativo — sin frontera (añadido 2026-11-24)

Las cifras de arriba incluyen ctypes + JSON + allocation (lo que ve Python). Esta
tabla mide el **motor solo**: `Compiler::compile` y `Vm::run` en Rust puro, sin
FFI ni serialización. Banco: `tests/bench_nativo.rs`
(`cargo test --release --test bench_nativo -- --nocapture`).

**Entorno: Lenovo L13, Intel i7-10510U (4C/8T, 1,80 GHz base), 15,7 GB RAM con
13,3 GB ocupados.** 20.000 iteraciones por caso, **5 pasadas midiendo la CPU
antes y después de cada una**. Se publica mediana y rango, no el mejor caso.

| Operación | p50 mediana (µs) | rango entre pasadas (µs) |
|-----------|-----------------:|-------------------------:|
| compile (1 línea) | **3,6** | 2,0 – 4,9 |
| compile (4 líneas) | 8,3 | 4,6 – 11,1 |
| ejecutar 1 asignación | **4,6** | 3,4 – 7,6 |
| aritmética | 2,3 | 2,2 – 5,0 |
| `$ORDER` | 7,0 | 6,0 – 11,4 |
| bucle 100 iteraciones | **268** | 203 – 469 |

**La correlación con la carga es directa y sirve de control:**

| pasada | CPU antes → después | compile 1 línea |
|--------|--------------------|----------------:|
| 5 | 13,6 % → 18,8 % | **2,0 µs** |
| 1 | 19,5 % → 82,0 % | 2,3 µs |
| 3 | 60,9 % → 81,1 % | 3,6 µs |
| 2 | 95,7 % → 52,7 % | **4,9 µs** |

### Motor nativo frente a frontera FFI

Medido en la misma sesión, bajo la misma carga — por eso la **relación** es
fiable aunque las cifras absolutas dependan de la máquina:

| | nativo | vía Python | factor |
|---|---:|---:|---:|
| compile 1 línea | ~2–5 µs | ~14–27 µs | **~6×** |
| ejecutar 1 asignación | ~3–6 µs | ~92–174 µs | **~18×** |
| `$ORDER` | ~6–11 µs | ~100–178 µs | **~18×** |

**El cuello de botella es la frontera con Python, no el motor.** Un servicio
escrito en Rust está en la columna izquierda.

### Cuerpos de bloque inline — 25× tras el arreglo del 2026-11-27

Cada `IF <cond> S x=1` re-normalizaba su cuerpo **en cada ejecución**: split/join de líneas más
**42 `String::replace`** sobre el mismo texto sin cambios. Cachear el cuerpo normalizado
(con clave el cuerpo crudo) eliminó el coste. Medido en 20.000 iteraciones, release, misma sesión:

| Operación | Antes | Después | Mejora |
|---|---:|---:|---:|
| `IF` verdadero (el cuerpo se ejecuta) | **112,65 µs** | **4,38 µs** | **25,7×** |
| `IF` falso (cuerpo saltado) | 2,26 µs | 1,65 µs | 1,4× |
| Dos `IF` anidados, ambos verdaderos | **237,00 µs** | **7,30 µs** | **32,5×** |

**El hallazgo durable es la relación, no el absoluto:** un `IF` verdadero costaba **65×** lo que
uno falso; ahora cuesta **~3×**. Esa relación se mantiene con cualquier carga de máquina; los
absolutos no. Commit `b852aa41`.

Afecta a todo el código M del ecosistema (Poli, Astrid, Smith), no solo al benchmark.

### Operaciones de ledger (2026-11-27, PC Windows)

Lo que cuesta de verdad un ledger de hechos firmados. Banco: `lumen-nodo/src/bin/bench_lumen.rs`
(`cargo build --release --features motor-lmdb --bin bench_lumen` y ejecutarlo).
3 pasadas, build release, percentiles (no medias — el p99 es lo que rompe un SLA).

| Operación | p50 | p99 | p99.9 |
|---|---:|---:|---:|
| Leer LMDB | **2,6 µs** | 6,4 µs | 14 µs |
| Leer LMDB, almacén durable | 3,2 µs | 8,1 µs | 29 µs |
| Hash de un hecho (SHA-256) | 12 µs | 80 µs | 224 µs |
| Escribir LMDB, `nosync` | 27 µs | 146 µs | 313 µs |
| Firmar (Ed25519) | 36 µs | 65 µs | 107 µs |
| Verificar firma | 68 µs | 123 µs | 227 µs |
| **Firmar + escribir, durable (`fsync`)** | **553 µs** | 2,1 ms | **42,5 ms** |
| Escribir LMDB, durable | 495 µs | 1,3 ms | 10,4 ms |

**Dos lecturas honestas que deben viajar juntas con estas cifras:**

1. **`fsync` es el techo real.** Firmar + escritura durable son **553 µs p50**, 21× la escritura
   no durable. Esto **no es un motor de HFT y no presume de serlo** — hasta un motor de
   emparejamiento de baja latencia modesto opera en nanosegundos. LUMEN sirve para registrar
   decisiones y hechos, no para competir con un libro de órdenes.
2. **La reconstrucción masiva es lineal** (medido aparte, 200/200 casos idénticos):

   | Decisiones | Reconstrucción | Digest (prueba de integridad) |
   |---:|---:|---:|
   | 10.200 | **112 ms** | **57 ms** |

   11 µs por decisión. Bien para una auditoría; una historia muy grande necesita paginación.

## Operaciones a nivel de script (milisegundos)

| Operación | Tiempo (ms) | Descripción |
|-----------|-----------|-------------|
| bucle FOR 1→100 | 2,31 | `F i=1:1:100 S t=t+i` (100 iteraciones) |
| DO ^script | 104,5 | Primera llamada (carga de módulo + compile + exec) |
| DO ^script (con caché de bytecode) | ~5 | Segunda llamada (acierto de caché, sin recompilar) |
| DO ^script con args | 111,7 | Parámetros `$1`, `$2` |

## DDP en la nube (milisegundos)

| Operación | Tiempo (ms) | Notas |
|-----------|-----------|-------|
| Comprobación de salud DDP | 154 | Dominado por el cold-start de Cloudflare |
| Estado DDP | 156 | Dominado por el cold-start de Cloudflare |

## Observaciones clave

1. **Compilar es rápido** — 5-16 μs para scripts típicos
2. **Las `$funciones` son rápidas** — 8-24 μs (Python puro, sin regex)
3. **Bucle FOR** — 2,3 ms para 100 iteraciones = ~43.000 iteraciones/s
4. **Sobrecoste de `DO ^script`** — lo dominan los imports de módulo de Python (~100 ms). La caché de bytecode lo reduce a ~5 ms
5. **DDP en la nube** — la latencia es el cold-start de Cloudflare (150+ ms); peticiones en caliente serían <20 ms

## Comparación con Python eval()

| Operación | M-Light v2 | Python eval() | Ralentización |
|-----------|------------|---------------|----------|
| Asignación de variable | 17 μs | ~0,1 μs | ~170× |
| Función de cadena ($P) | 8 μs | ~0,5 μs | ~16× |
| FOR 100 iteraciones | 2,3 ms | ~0,3 ms | ~8× |
| Llamada a script completo | 104 ms | ~1 ms | ~100× |

La ralentización es la esperada — M-Light es una VM MUMPS interpretada completa con tablas de
dispatch, manejadores de opcode y tablas de funciones. `eval()` de Python es C nativo.

## Impacto en el mundo real

- **Compilación de script**: imperceptible (< 0,1 ms)
- **Operaciones de datos** (SET, GET, KILL): imperceptible (μs)
- **Procesamiento de cadenas** ($P, $E, $TR): 8-24 μs — imperceptible para un humano
- **Sincronización DDP**: 150 ms en la nube → lo domina la red, no la VM
- **DO ^script**: 5 ms con caché — suficiente para la automatización de agentes

---
