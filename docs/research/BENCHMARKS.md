# LUMEN — Performance Benchmarks


[Español](BENCHMARKS_ES.md)

> **Which numbers are current?**
>
> | Section | Machine | Date | Authority |
> |---|---|---|---|
> | [Re-measurement — January 2027](#re-measurement--january-2027-engine-031) | Lenovo L13, i7-10510U | **2027-01-02** | ✅ **Current.** Same machine and harness, 3 passes, CPU load 4–10 % before each. |
> | [Ledger — re-measurement January 2027](#ledger--re-measurement-january-2027-engine-031) | Lenovo L13, i7-10510U | **2027-01-02** | ✅ **Current.** `bench_lumen`, p50 over 2–10 k ops. `fsync` still the ceiling (≈512 µs). |
> | [Native engine — sin frontier](#native-engine--sin-frontier-added-2026-11-24) | Lenovo L13, i7-10510U | **2026-11-24** | ⚠️ Superseded by January 2027 re-measurement (pre-Dec optimisations). |
> | [Nodo inmo completo en L13 — enero 2027](#nodo-inmo-completo-en-l13--enero-2027) | Lenovo L13, i7-10510U, NVMe, Vulkan iGPU | **2027-01-01** | ✅ **Current for a full node.** HTTP routes, geo cross GPU vs CPU, NVMe I/O. |
> | [Diciembre 2026 — motor en el asus](#diciembre-2026-motor-en-el-asus) | asus, Windows | **2026-12-29** | ⚠️ Kept as the M-Light change log (25–29 Dec). Route timings superseded by the L13 section. |
> | [Micro-operations](#micro-operations-microseconds) | mixed | 2026 | ⚠️ Read with the section above. |
> | [M-Light Rust v3 — Fase 5](#m-light-rust-v3--fase-5-2026-07-15) | Apple Silicon | 2026-07-15 | 📜 Historical. Rust vs the old Python evaluator. Kept for the record. |
> | [MVM Tokio — Fase 6](#mvm-tokio--fase-6-2026-07-15) | Apple Silicon | 2026-07-15 | 📜 Historical. Scheduler comparison. |
>
> **The July sections (Apple Silicon) are not comparable with the November ones (i7-10510U).**
> Different machine, different generation of the engine. Do not mix a figure from one table with a
> figure from another.
>
> **Every figure here must say: what it measured, on which machine, and when.** If a number in this
> file does not, treat it as a bug and open an issue. Absolute values depend heavily on machine load
> — a benchmark of ours once reported "register a decision = 25 µs" and the real cost, signed and
> durable, was **553 µs**. The arithmetic that exposed it is in the header of
> [`bench_lumen.rs`](../../implementations/rust/lumen-nodo/src/bin/bench_lumen.rs) so nobody can cite
> it wrong again.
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
Workload: 50 Jobs de 5 SET locales, 50 mensajes durables y restore de 100
Jobs. No es un benchmark de VM puro: mide deliberadamente persistencia.

| Escenario | Python | Rust Tokio | Lectura |
|-----------|-------:|-----------:|---------|
| spawn | 1.362 Jobs/s | 1.347 Jobs/s | equivalentes (Rust -1,1%) |
| tick completo | 1.376 Jobs/s | 1.365 Jobs/s | equivalentes (Rust -0,8%) |
| mailbox durable | 20.495 msg/s | 3.959 msg/s | Python legacy no deja READ en WAITING; no son garantías equivalentes |
| restore 100 Jobs | 10,76 ms | **4,16 ms** | Rust 2,58× más rápido |

La cifra de mailbox no es un speedup objetivo ni una comparación semántica
perfecta: el scheduler Python actual termina el Job ante READ vacío en ese
workload, mientras Rust persiste el mensaje y la transición WAITING→READY.
La conclusión útil es que el callback/SQLite, no Tokio ni el bytecode, domina
Jobs diminutos. Raw reproducible:
`implementations/rust/lumen-mvm/benchmark_tokio_vs_python.json`.

**Date:** 2026-07-12
**Environment:** Python 3.11, Windows 10, AMD Ryzen

## PDB storage — SQLite WAL (added 2026-07-14, macOS/Apple Silicon)

Tras centralizar PRAGMAs en `_apply_pragmas()` (WAL + synchronous=NORMAL +
mmap 256MB). BD scratch sin triggers/índices; un commit por SET como hace
`tool_set`.

| Escenario | Resultado |
|-----------|-----------|
| SQL crudo, journal DELETE (antes) | 5.066 SET/s |
| SQL crudo, journal WAL (ahora) | 88.696 SET/s (~18×) |
| `tool_set` API, sin lectores | 21.359 SET/s |
| `tool_set` API, sostenido 6s con 3 lectores concurrentes | **15.212 SET/s, 0 errores** |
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
| `gestiones` | 54 ms | **56 ms** | 1,5 MB | igual (I/O puro) |

⚠️ `sync` (1,8 KB vs 67 KB) y `externos` (1,8 MB vs 2,8 MB) tenían **payload distinto** en
ambas máquinas y no son comparación limpia — por eso no van en la tabla.

Lo que `MEDICION-NODO.md` diagnosticaba como «el coste está en la rutina M» (un `altas` de
25 B tardando 1,1 s) **desaparece en L13**: 2 ms. El peor caso real, `boot`, baja de 6,8 s
a 1,4 s.

### Geo cross por distancia — GPU Vulkan vs CPU (mismo dato, mismo código)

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

## Ledger — re-measurement January 2027 (engine 0.3.1)

Same L13, same harness (`bench_lumen`, `--features motor-lmdb`), 2 000–10 000 ops, p50.
Also fixed the build for `lumen-nodo` (it declares `default-features = false`, so
`ext.rs` failed to compile without the `dll` feature — two unguarded `abrir()` calls).

| Operation (p50) | 2026-11-27 | **2027-01-02** | change |
|---|---:|---:|---:|
| Read LMDB | 2,6 µs | **2,2 µs** | 1,2× |
| Read LMDB, durable store | 3,2 µs | **2,5 µs** | 1,3× |
| Hash one fact (SHA-256) | 12 µs | **4,1 µs** | 2,9× |
| Write LMDB, `nosync` | 27 µs | **19,6 µs** | 1,4× |
| Sign (Ed25519) | 36 µs | **29,9 µs** | 1,2× |
| Verify signature | 68 µs | **49,9 µs** | 1,4× |
| Write LMDB, durable | 495 µs | **354 µs** | 1,4× |
| **Sign + write, durable (`fsync`)** | **553 µs** | **511,9 µs** | 1,08× |
| Rebuild 10 200 decisions | 112 ms | **84,3 ms** | 1,3× |
| Digest 10 200 facts | 57 ms | **45,6 ms** | 1,25× |

**The honest headline does not change: `fsync` is the ceiling (≈512 µs p50, p99 1,8 ms,
p99.9 23 ms).** Every non-durable piece got 1,2–2,9× faster (hashing 2,9×), but signing +
persisting a fact is bound by the disk flush. That is the number to cite for a decision.

## Micro-operations (microseconds)

| Operation | Time (μs) | Description |
|-----------|-----------|-------------|
| compile (1 line) | 5.6 | `S x=42 W x Q` |
| compile (4 lines) | 16.4 | `S x=42` `S y=x+1` `W y` `Q` |
| SET x=42 + exec | 17.4 | Single variable assignment |
| SET + arithmetic (3 ops) | 11.4 | `S x=10 S y=x+5 S z=x*y` |
| `$P("a,b,c",",",2)` | 8.4 | Piece extraction → "b" |
| `$E("hello",3,7)` | 12.3 | Extract substring → "llo w" |
| `$TR("hello","aeiou","-----")` | 24.4 | Character translation |

## Re-measurement — January 2027 (engine 0.3.1)

The 2026-11-24 figures were taken on the same machine but **before** the M-Light
optimisations of 25–29 Dec (Arc<String>, `$O` cache 65536, `^HTTP` in RAM) and the
December work on `IF` bodies. Re-run on the same Ledger of the same L13 with the current
build (`lumen-mvm 0.3.1`, `bench_nativo.rs`), **3 passes, CPU load 4–10 % before each
pass**, 20 000 iterations/case, publication = median of the pass medians + range:

| case (p50) | 2026-11-24 | **2027-01-02** | median | pass range |
|---|---:|---:|---:|---|
| compile (1 line) | 3,6 µs | **1,3 µs** | 1,30 | 1,30 – 1,70 |
| execute 1 assignment | 4,6 µs | **1,7 µs** | 1,70 | 1,70 – 2,10 |
| compile (4 lines) | 8,3 µs | **3,0 µs** | 3,00 | 2,90 – 3,60 |
| math (3 ops) | 2,3 µs | **1,4 µs** | 1,40 | 1,40 – 1,50 |
| `$ORDER` (10 items) | 7,0 µs | **3,6 µs** | 3,60 | 3,50 – 4,80 |
| global SET/GET | — | **5,8 µs** | 5,80 | 5,70 – 7,90 |
| loop 100 iterations | 268 µs | **132 µs** | 132,3 | 131,9 – 135,5 |

**≈2× faster across the board** (1,9–2,7× depending on the case). Same machine, same
bench harness — the only change is the engine. This confirms the December M-Light work
paid off in the compiler/executor, not only in the HTTP routes (see the inmo node section).

Note: `execute` builds a fresh `MemoryHost` per iteration, so a service that reuses the
host is equal or faster than this table. Raw: `cargo test --release --test bench_nativo
-- --nocapture` in `implementations/rust/lumen-m-light`.

## Native engine — sin frontier (added 2026-11-24)

Las cifras de arriba incluyen ctypes + JSON + allocation (lo que ve Python). Esta
tabla mide el **motor solo**: `Compiler::compile` y `Vm::run` en Rust puro, sin
FFI ni serialización. Banco: `tests/bench_nativo.rs`
(`cargo test --release --test bench_nativo -- --nocapture`).

**Entorno: Lenovo L13, Intel i7-10510U (4C/8T, 1,80 GHz base), 15,7 GB RAM con
13,3 GB ocupados.** 20.000 iteraciones por caso, **5 pasadas midiendo la CPU
antes y después de cada una**. Se publica mediana y rango, no el mejor caso.

| Operation | p50 mediana (µs) | rango entre pasadas (µs) |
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

### Inline block bodies — 25× after the 2026-11-27 fix

Every `IF <cond> S x=1` re-normalised its body **on each execution**: split/join of lines plus
**42 `String::replace`** over the same unchanged text. Caching the normalised body (keyed by the raw
body) removed the cost. Measured on 20.000 iterations, release, same session:

| Operation | Before | After | Improvement |
|---|---:|---:|---:|
| `IF` true (body executes) | **112,65 µs** | **4,38 µs** | **25,7×** |
| `IF` false (body skipped) | 2,26 µs | 1,65 µs | 1,4× |
| Two nested `IF`s, both true | **237,00 µs** | **7,30 µs** | **32,5×** |

**The ratio is the durable finding, not the absolute:** a true `IF` used to cost **65×** a false one;
now it costs **~3×**. That ratio holds across machine load, the absolutes do not. Commit `b852aa41`.

This affects all M code in the ecosystem (Poli, Astrid, Smith), not just the benchmark.

### Ledger operations (2026-11-27, Windows PC)

What a signed-fact ledger actually costs. Banch: `lumen-nodo/src/bin/bench_lumen.rs`
(`cargo build --release --features motor-lmdb --bin bench_lumen`, then run it).
3 passes, release build, percentiles (not averages — the p99 is what breaks an SLA).

| Operation | p50 | p99 | p99.9 |
|---|---:|---:|---:|
| Read LMDB | **2,6 µs** | 6,4 µs | 14 µs |
| Read LMDB, durable store | 3,2 µs | 8,1 µs | 29 µs |
| Hash one fact (SHA-256) | 12 µs | 80 µs | 224 µs |
| Write LMDB, `nosync` | 27 µs | 146 µs | 313 µs |
| Sign (Ed25519) | 36 µs | 65 µs | 107 µs |
| Verify signature | 68 µs | 123 µs | 227 µs |
| **Sign + write, durable (`fsync`)** | **553 µs** | 2,1 ms | **42,5 ms** |
| Write LMDB, durable | 495 µs | 1,3 ms | 10,4 ms |

**Two honest readings that must travel together with these numbers:**

1. **`fsync` is the real ceiling.** Sign + durable write is **553 µs p50**, 21× the non-durable
   write. This is **not an HFT engine and does not claim to be** — an even remotely low-latency
   matching engine operates in nanoseconds. LUMEN is for recording decisions and facts, not for
   racing an order book.
2. **Bulk reconstruction is linear** (measured separately, 200/200 cases identical):

   | Decisions | Rebuild | Digest (integrity proof) |
   |---:|---:|---:|
   | 10.200 | **112 ms** | **57 ms** |

   11 µs per decision. Fine for an audit; a very large history needs paging.

> These figures were **corrected on 2026-11-27**: an earlier version of this document was going to
> cite "register a decision = 25 µs", which measured only the local write — no signature, no
> `fsync`. The arithmetic that exposed it (hash 12 µs + sign 36 µs = 48 µs > 25 µs, and
> p99.9 290 µs < fsync p99 1.260 µs) is now written into the header of `bench_lumen.rs`.

### ⚠️ Cómo leer estas cifras
- **Solo el L13 está medido.** Cualquier otra máquina es estimación.
- **No se puede afirmar «sub-microsegundos»**: el mínimo medido es 2,0 µs y el
  mínimo estimado en un Apple M2 Pro sería ~1,4 µs. Ningún escenario baja de 1 µs.
- **No se puede afirmar «p99.99»**: la profundidad máxima medida es p99.9.
- Para publicar una cifra de otra máquina: medirla allí, con frecuencia fija y
  3–5 pasadas.

Estado por afirmación, con lo que está y lo que no: [`ESTADO-REAL-POR-AFIRMACION_ES.md`](ESTADO-REAL-POR-AFIRMACION_ES.md).

## Script-level operations (milliseconds)

| Operation | Time (ms) | Description |
|-----------|-----------|-------------|
| FOR 1→100 loop | 2.31 | `F i=1:1:100 S t=t+i` (100 iterations) |
| DO ^script | 104.5 | First call (module load + compile + exec) |
| DO ^script (with bytecode cache) | ~5 | Second call (cache hit, no recompile) |
| DO ^script with args | 111.7 | `$1`, `$2` parameters |

## Cloud DDP (milliseconds)

| Operation | Time (ms) | Notes |
|-----------|-----------|-------|
| DDP health check | 154 | Cloudflare cold-start dominated |
| DDP status | 156 | Cloudflare cold-start dominated |

## Key observations

1. **Compile is fast** — 5-16 μs for typical scripts
2. **$functions are fast** — 8-24 μs (pure Python, no regex)
3. **FOR loop** — 2.3ms for 100 iterations = ~43,000 iterations/sec
4. **DO ^script overhead** — dominated by Python module imports (~100ms). Bytecode cache reduces to ~5ms
5. **DDP cloud** — latency is Cloudflare cold-start (150+ms); warm requests would be <20ms

## Comparison with Python eval()

| Operation | M-Light v2 | Python eval() | Slowdown |
|-----------|------------|---------------|----------|
| Variable assignment | 17 μs | ~0.1 μs | ~170x |
| String function ($P) | 8 μs | ~0.5 μs | ~16x |
| FOR 100 iterations | 2.3 ms | ~0.3 ms | ~8x |
| Full script call | 104 ms | ~1 ms | ~100x |

The slowdown is expected — M-Light is a full interpreted MUMPS VM with dispatch tables, opcode handlers, and function tables. Python eval() is native C.

## Real-world impact

- **Script compilation**: imperceptible (< 0.1ms)
- **Data operations** (SET, GET, KILL): imperceptible (μs)
- **String processing** ($P, $E, $TR): 8-24 μs — no human noticeable
- **DDP sync**: 150ms cloud → dominated by network, not VM
- **DO ^script**: 5ms with cache — fast enough for agent automation

---
