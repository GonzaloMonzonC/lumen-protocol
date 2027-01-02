# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/). History predating this file
lives in `git log` and the GitHub Releases.

## [2027-01] — 2027-01-02

### Added

- **M-Light — `py:call`: Python CALIENTE por tarjeta sobre LUMEN SHM (cero copia).**
  Sustituye a `shell:exec` (que arranca Python en CADA llamada → 1,32 s por
  petición, medido). El proceso Python se reutiliza (anillos SPSC en mmap,
  32 MB por defecto), watchdog 10 min sin uso, si muere se relanza.
  Tarjeta: `^CONFIG("py_call") = "inmo=<bin>|<script>|…|<shm MB>"`.
  Firma: `$DEVICE("py:call", "<tarjeta>", "<metodo>", "<query>", "<cuerpo>", [timeout])`;
  `$DEVICE("py:status")`.
- **M-Light — `ext:*`: librerías nativas C/C++ desde M (fases 0-1).**
  La unidad pública es LA LIBRERÍA: `^CONFIG("ext_<lib>") = <ruta .dll/.so>` y las
  funciones se resuelven de ella (libloading). Contrato C puro con args y punteros:
  número→`long`, cadena→`const char*`, lista→`const long*`; dispatch por aridad 0..4.
  `$DEVICE("ext:call","<lib>:<fun>",args…)`, `ext:list`, `ext:info`.
  Allowlist `^CONFIG("ext_allow")` (sin ella, deshabilitado). Ver `docs/research/IDEA-EXTENSIONES-C.md`.
- **M-Light — `json:set` / `json:del`**: modificar un JSON desde M (lo hace serde:
  rutas con puntos/índices). Los necesitan los POST de inmo (demanda-estado, cambio-estado).
- **M-Light — `pdb:json` / `pdb:jsonv` / `pdb:jsonarr`**: leer un global y devolverlo
  como JSON **escapado por Rust** (en M no hay forma de escapar bien: `$TR` es 1-a-1
  y un bucle char-a-char agotó la memoria, 61 KB → 65 MB, medido 25-dic).
  `pdb:json` → `{"ok":true,"ns":…,"valor":"…"}`; `"crudo"` como último arg = sin escapar.
- **M-Light — `shell:exec` con `@stdin`**: ese argumento va por STDIN en vez de por la
  línea de comandos (límite ~32 KB en Windows; un lote de 120 externos = 68 KB). 
  `MAX_SALIDA` 200 KB → 32 MB (cortaba `/boot` a medias).
- **M-Light — `$ZDATE`, `$ZCONVERT`, `$ZTR`** (funciones MUMPS/InterSystems clásicas que
  usan las rutinas).
- **lumen-mvm — `serve --solo-rutas`**: nodo de DATOS (sin gateway): bloquea `/v1/*`,
  `/mcp`, `/foro`, `/relay`, `/panel`, `/flota` (404) y permite escuchar en LAN sin
  gateway token (ADR-002 se mantiene para el gateway: el nodo de datos no lo es).
- **lumen-mvm — CORS en `serve`** (`Access-Control-Allow-*` + preflight OPTIONS),
  lista `CORS_ORIGENES`.
- **lumen-mvm — host GEMELO por petición** (`MemoryHost::gemelo()`: clona el store,
  sin reabrir LMDB) y **id de petición en `^HTTP(<id>,…)` + `$J`**.
- **lumen-mvm — tope por ruta** 5000 → 60 000 → 180 000 ms (boot 21 s, cruce 10 s,
  carga de un lote 71 s no cabían).

### Changed

- **M-Light — `Value::String(Arc<String>)`** (era `String`): clone de un Value deja de
  copiar la cadena. Con el atajo de concatenación `X = X _ resto` (que SACA el Arc del
  map con `vars.remove`, para que `make_mut` no copie): medido en el asus,
  **TW4 491 ms → 243 ms** (era 35,6 s antes de los atajos), `estado` 218 ms, `boot` 5,1 s.
  Ojo: `Arc<str>` (inmutable) lo empeoró a 19,8 s — por eso `Arc<String>`.
- **M-Light — `$O`: tope de la cache de hijos 32 → 65536** (scan 1,55-2,3× más rápido),
  `enumerate_children` con **un cursor** (`prefix_iter`) en vez de `get_greater_than` en bucle.
- **M-Light — `^HTTP` vive SOLO en RAM** (no en LMDB): un cuerpo de respuesta de 33 s → ms.
- **M-Light — `$JUSTIFY`: tope de widths grandes** (65536, el de la std de Rust — paniqueaba).
- **M-Light — `$E(s, inicio, fin)` con inicio>fin**: devolvía 1 carácter en vez de vacío.
- **M-Light — `$$FUNC` local dentro de `D ^RUTINA`**: el rewriting lo dejaba sin el
  sufijo `^RUTINA` (976ETIQ → 976ETIQ^RUTINA).

### Docs

- **BENCHMARKS — pareja bilingüe (EN/ES) y re-medición con el motor 0.3.1 (2027-01-02).**
  `BENCHMARKS_ES.md` nueva + fila en `TRANSLATIONS.md` (la página salía en `lang="es"`
  con contenido en inglés). Re-medido en L13: motor nativo **~2× más rápido**
  (compile 3,6→1,3 µs; bucle 100: 268→132 µs) y ledger al día (firmar+fsync
  **511,9 µs**; hash 12→4,1 µs = 2,9×). Las secciones de julio (Apple Silicon) y
  la de noviembre quedan marcadas como históricas/superadas.
- **CORRECCIÓN grande: el `fsync` NO es gratis en NVMe.** `DDP-SYNC-VS-NOSYNC-NAS-PC`
  decía 105 ms vs 105 ms (ratio 1,0×) en el PC. Re-medido con `bench_sync` (3 pasadas,
  fichero nuevo por pasada): **22 ms vs 1 ms (22×)** y **361 ms vs 20 ms (18×)**, o sea
  **~340 µs por `fsync`**. Causa del número viejo: `LUMEN_LMDB_NOSYNC=1` en el entorno
  hace que AMBOS caminos sean nosync (`lmdb_store.rs:245`). Retirada la afirmación
  «en SSD, sync es gratis» en `DDP-DURABILIDAD-CONFIGURABLE`.
- **`DDP-DURABILIDAD-CONFIGURABLE` sección 3b: cuándo `nosync` es adecuado.** Tabla de
  decisión (✅ telemetría 1 Hz, dron, config, cachés, importación masiva; ❌ ledger,
  pago/auditoría, único rastro irreversible).
- **RAG re-medido en L13** (20.010 trozos): 2,4 ms con índice vs 145,5 ms sin él (61×;
  mediana de 3 pasadas), índice construido en 806,9 ms. El 283× citado era de dic-2026
  con 31.971 trozos. Publicado en `lumen-mvm` y `lumen-wasm`.
- `docs/protocol/DEVICES-CATALOGO.md`: regenerado — **114 devices, 0 sin documentar**
  (antes 92 devices, 45 sin doc). Descripciones añadidas para los devices nuevos.
- `docs/protocol/DEVICES-NUEVOS-2026-12.md`: firma, salida, errores y uso de los
  devices de diciembre (json:set/del, pdb:json*, shell:exec, py:call, ext:*, file:*).
- `docs/research/IDEA-EXTENSIONES-C.md`: diseño de las extensiones nativas C/C++.

### Fixes

- **M-Light — `gpu:upload` acepta un ARRAY NATIVO de M (`Value::Array`), sin JSON.**
  El cuello del device no era el kernel sino `serde_json` (471 ms a 10⁶ floats).
  Si M pasa un array (no texto), se recorre tal cual y se elimina la
  serialización: medido en la R7 (Vulkan, `gpu_bench --gis`),
  **13,7 ms vs 59,1 ms → 4,3×** a 10⁶ valores (8,4× a 10⁴, 4,1× a 10⁵).
  Test `upload_value_equivale_al_json`: los dos caminos dejan el mismo buffer.
- **M-Light — nuevo device `file:*` (lo que en M clásico era OPEN/USE/READ/WRITE/CLOSE).**
  Acciones: `exists · size · leer · leer_json · escribir · append · borrar ·
  listar`, más dos puentes con el device gpu:
  `file:gpu_upload <ruta>` (array JSON de números → buffer residente, sin pasar
  por texto por M) y `file:gpu_download <ruta> [max]` (buffer → fichero JSON,
  porque `gpu:download` en M devuelve texto y el stdout se corta a ~38 KB).
  Mismo contrato que los demás devices: sin fichero responde `0;reason=…`,
  `Err` sólo por uso incorrecto. **Motivo**: la línea de comandos de Windows no
  aguanta 1,5 MB en `-e` y M-Light no tenía forma de pasar un array grande al
  device `gpu:*` (bloqueaba `gpairs` con 127k floats). Tests: `escribir_leer_borrar`,
  `leer_no_existe_no_es_panico`, `accion_desconocida_es_err_de_uso`.

- **M-Light — el device `gpu:*` PREFIERE la GPU discreta y lo dice en `gpu:info`.**
  En el asus conviven la R8 M435DX (`DiscreteGpu`, `device=0x6660`, 2 GB) y la R7
  integrada (`IntegratedGpu`, `device=0x9874`), y **las dos reportan
  `name="AMD Radeon R7 Graphics"`** (el driver reutiliza la etiqueta): el nombre
  no sirve para distinguirlas. Antes se cogía "la primera no-CPU"; ahora se
  busca `DeviceType::DiscreteGpu` y solo si no hay se cae a la integrada.
  `gpu:info` añade `type=discrete|integrated` y `device=0x…` para auditar la
  elección: `adapter="AMD Radeon R7 Graphics" type=discrete device=0x6660`.

- **M-Light — `gpu:gpairs` TROCEA por bloques de filas cuando no cabe.**
  `max_buffer_binding_size` medido en la R8/R7 = **128 MB** (33.554.432 floats):
  una matriz de 5 000 × 10 000 (50M pares, 200 MB) no cabe en un binding. Se
  parte en bloques de filas (`nb = (max_binding - 2*ni - 2)/(ni + 2)`): cada
  bloque es un buffer `[nb, ni, nb pares, ni pares, nb*ni]` que se sube y se
  procesa; el llamante recoge el resultado antes del siguiente.
  Medido: **5 000 × 10 000 en 2 bloques de 3 352 filas → 375,6 ms** (subir +
  calcular, 134 MB/bloque). Test `gpairs_troceado_por_filas`: dos llamadas con
  `desde` dan el mismo resultado que una (`maxdiff < 1e-6`).

- **M-Light — `gpu:gpairs`: matriz N×M de distancias (demandas × inmuebles).**
  El caso real del scoring: `run("gpairs", nd, ni)` con el layout
  `[nd, ni, nd pares, ni pares, nd*ni km]`. Test diferencial
  `gpairs_coincide_con_cpu` (40×60, maxdiff < 1 m). El dispatch se parte en
  pases cuando supera `max_compute_workgroups_per_dimension` (65535 grupos ×
  64 hilos ≈ 4,2M invocaciones por pase) usando `p.off` como desplazamiento.

  Medido en la **AMD Radeon R8 M435DX** del asus (Vulkan, la discreta: el
  adaptador que wgpu elige primero por `type=DiscreteGpu`, `device=0x6660` —
  el nombre que reporta dice «R7 Graphics», el chip es la R8):

  | nd × ni | pares | gpu ms | cpu 1 hilo ms | GPU/CPU | subir ms | MB |
  |---|---|---|---|---|---|---|
  | 381 × 444 | 169 164 | 0,72 | 1,3 | **1,9×** | 0 | 0,7 |
  | 1 000 × 2 000 | 2 000 000 | 1,04 | 12,4 | **11,9×** | 1 | 8,0 |
  | 2 000 × 5 000 | 10 000 000 | 5,09 | 76,3 | **15,0×** | 62 | 40,1 |

  **Límite del hardware**: `max_buffer_binding_size` = 128 MB → una matriz de
  ~32M floats (p.ej. 5 000 × 10 000 = 50M pares, 200 MB) NO cabe en un solo
  binding; habría que trocear el buffer o escribir por lotes.
- **M-Light — el device `gpu:*` gana un kernel GEOGRÁFICO (`gdist`).** Mismo
  contrato que `needs_step`: M decide, la GPU hace la aritmética, la PDB manda.
  Estado = pares `(lat, lon)` en `f32`; `gdist` mide todos los puntos contra el
  punto 0 y escribe el km en el hueco de la lat. Fórmula **idéntica a `GDIST.m`**
  (equirectangular con `cos(lat)` por polinomio, sin trig: el MVM no tiene
  `sin`/`cos`). Test diferencial `gdist_coincide_con_cpu`: **maxdiff 2,0·10⁻⁴ km
  (20 cm)** en 300 puntos de hasta 60 km — tope 1 m, f32(GPU) vs f64(MVM).
  Medido en la **AMD Radeon R7** del asus (Vulkan, `gpu_bench --gis`):

  | n puntos | gpu ms | cpu 1 hilo ms | GPU/CPU | subir ms | JSON ms |
  |---|---|---|---|---|---|
  | 100 | 0,26 | 0,00 | 0,0× | 0,0 | 0,0 |
  | 10 000 | 0,30 | 0,14 | 0,5× | 0,1 | 1,0 |
  | 100 000 | 0,94 | 1,22 | **1,3×** | 0,5 | 11,7 |
  | 1 000 000 | 2,26 | 12,51 | **5,5×** | 1,7 | 124,3 |

  Cruce de rentabilidad **~50 000 puntos** (por debajo manda el dispatch de
  ~0,25 ms; el JSON de frontera sigue siendo el cuello real, 63× el kernel).
- **M-Light — the engine can use the GPU headless, as another `$DEVICE`.** `wgpu`
  enumerates the machine's adapter (Vulkan, DX12 or GL) with no browser, no OpenCL
  and no ROCm; `$DEVICE("gpu:*")` exposes `info`, `upload`, `run`, `download` and
  `release`, with the `needs_step` and `stencil` kernels. Whole module behind the
  **`gpu` feature** (opt-in): the default build, the 1.3 MB musl node and `wasm32`
  are untouched.

  Contract, same shape as `llm:call`: **M decides the phase, the GPU only runs the
  numeric part**, the PDB stays the source of truth. **No adapter returns
  `0;reason=…`, never `Err`** — falling back to the M phase is part of the
  contract. `Err` is for misuse only (bad JSON, unknown op, misaligned `upload`).

  Measured, `needs_step` over 8 `f32` per agent, 1 M agents, **median of 5 and 6
  passes**:

  | machine | kernel | CPU 1 thread | GPU/CPU |
  |---|---|---|---|
  | Intel UHD (i7-10510U), Vulkan | **7.43 ms** | 142.9 ms | **18.4×** |
  | AMD Radeon R7, Vulkan | **6.36 ms** | 181 ms | **27.6×** |

  The GPU is *not* the bottleneck: at 1 M agents the JSON boundary costs **471 ms**
  (L13) / **463 ms** (R7) — **~63× the kernel**. Below ~10⁴ agents the GPU *loses*
  against one CPU thread: the dispatch is ~0.8 ms. Resident state + deltas, not a
  snapshot per tick.

  Two bugs found while reviewing the contribution were the same defect from
  different angles: **device and `params` lived in the process, not in the host.**
  `GpuCore` now holds what is genuinely per-process (device, queue, pipelines, and
  a cached init `Err`: `gpu:info` went from 733 ms *every call* to 733 ms once and
  0 ms after), while `GpuSlot` holds `params` and the host's buffers; a cloned host
  gets an empty slot. Details and limits in
  [docs/architecture/DEVICE-GPU-MVM.md](docs/architecture/DEVICE-GPU-MVM.md).

### Fixed

- **`lumen-nodo` no compilaba con `--features motor-lmdb`.** `lumen-m-light/src/ext.rs`
  llamaba a `abrir()` en dos sitios sin guardar, y `abrir()` existe solo con la feature
  `dll`; `lumen-nodo` declara `lumen-m-light` con `default-features = false`
  (`["sqlite","lmdb"]`), así que `abrir()` no estaba en el scope (E0425 x2). Las dos
  llamadas quedan bajo `#[cfg(feature = "dll")]`. Arregla el build de `bench_lumen`.
- **LMDB — `KILL` no borraba nada cuando el subíndice era texto numérico
  (`^SESSION("llm",cliente,sesión,"hist","12")`).** El recorte de la memoria de
  conversación de los nodos avanzaba su contador pero no borraba: 28 mensajes
  vivos donde el contrato dice 24, medido en el nodo `neferu` (`n=28`,
  `first=5`, 28 claves vivas; en `hermes/default`, `first=1907` con 1.166
  huérfanas por debajo).
  Causa: `key_matches_subtree` comparaba el tipo del `Subscript` (`Number(12)`
  leído de disco contra `String("12")` pedido por el llamante) mientras que
  `encode_one_sub` **normaliza con `numero()` al escribir** — en disco
  `^G("12")` y `^G(12)` son la misma clave. El filtro no casaba nunca, `kill_raw`
  devolvía `Ok(0)` **sin error** y nadie miraba el retorno.
  Arreglo: la equivalencia la resuelve `mismo_nodo`, con el mismo criterio que
  el encoder. Nuevo test `tests/mem_recorte_lmdb.rs` sobre LMDB real (no sobre
  `BTreeMap` en RAM, que es lo que ocultaba el fallo) que replica el bucle de
  `memory_store` y exige 24 mensajes vivos.

## [2026-11] — 2026-11-21

### Added
- **M-Light — `rag:embed` device: semantic search without a model inside the
  engine.** The existing `rag:query` is lexical TF-IDF: it only matches *equal
  words*. For "can someone vote with an expired ID" the manual says "identity
  document **in force**" — no shared tokens, so TF-IDF returned an unrelated
  form at score 0.12.

  Design: **vectors are data, not code.** They are computed offline (fastembed)
  and loaded into the same global as the text —
  `^RAG("doc",id,"vec")` next to `^RAG("doc",id,"texto")`, with the question's
  vector in `^RAG("qvec",sha1)`. Because both are L2-normalised, the dot
  product *is* the cosine. A 1.2 MB engine does semantic search over 384 dims
  and still fits in WASM, 32-bit nodes and the browser.

  ```m
  $DEVICE("rag:embed","<sha1>",[ns],[k],[filtro])
  $DEVICE("rag:embed:stats",[ns])   → "vecs=341;dim=384"
  ```

  The `filtro` works like `rag:query`'s: id prefixes separated by `|`, so two
  corpora can share one engine without contaminating each other.

  **Measured** (25 in-domain / 15 out-of-domain questions): TF-IDF separation
  1.45× · embeddings 2.06× · **hybrid RRF 2.17×**, which is what makes honest
  abstention possible. Chunking by proposition (one rule = one chunk) raised
  TF-IDF top-1 from 20% to 44% *before* touching the model — segmentation
  matters more than the embedder. Full numbers, including the finding that
  prefixing chunks with their section *hurts* (66% → 75% without it), in
  [docs/architecture/RAG-EMBEDDINGS_ES.md](docs/architecture/RAG-EMBEDDINGS_ES.md).

- **Native MVM: the engine as a Linux `.so`.** `liblumen_mlight.so` (6.5 MB,
  x86_64) built inside the image; C API `lm_compile_json` / `lm_execute_json` /
  `lm_string_free`. Verified differences against the WASM API, both of which
  cost hours if unknown: the `W` output lives in **`state.output`**, not at the
  root, and **`gas_limit` must be explicit** or the globals come back empty and
  look like a missing corpus. Both APIs are stateless — globals must be passed
  on every call. See [docs/architecture/RAG-MVM-NATIVA_ES.md](docs/architecture/RAG-MVM-NATIVA_ES.md).

### Fixed
- **`m-light` build with modern toolchains**: `rust:1.83` fails because
  `zeroize 1.9.2` requires the `edition2024` feature; needs ≥ 1.85 (dev machine
  is on 1.95).

## [2026-09] — 2026-09-18

### Added
- **M-Light — `spawn:run` device**: auto-launches the compile sandbox with a
  timeout; `zroutines:rollback` (`.bak`) for ZS saves.
- **`deepseek` provider without thinking**: `"thinking":{"type":"disabled"}` in
  the request body (~702 ms, zero reasoning; the API ignores
  `chat_template_kwargs` for this).

### Fixed
- **`D ^RUTINA` — definitive fix**: routine calls now run **inline**
  (`inline_frames`) — the only path that resumes **yields** correctly
  (`$DEVICE` LLM/READ calls inside routines return their answer instead of
  empty); local labels in the routine source are rewritten to
  `D ETIQ^RUTINA` before inlining. Verified: `%LLT` yields+phrase ✓ ·
  `%TT` args ✓ · `%TT2` labels ✓.
- **`D ^RTN(args)`**: split-target regression — arguments are re-wrapped in
  `(...)` before delegation.
- **`D ^RUTINA` ≡ `D PRIMERLABEL^RUTINA`**: local labels resolve
  («unknown label CHECK» was this).
- **`spawn`**: empty timeout ⇒ 10 s default (was 1 s).
- **M classic semantics**: `$L(x,d)` = piece count · `$P` out of range = `""` ·
  `$E(x,i)` = to end of string (suite `%CONF` 37/37 green). ⚠️ Consumer note:
  code that relied on the old lax behavior (`$E(x,1)` = first char) must use the
  explicit `$E(x,1,1)` — this change silently regressed the fleet's `%ME`/`%ML`
  chain routines until fixed routine-side (v3.1, 2026-09-18).
- **Chained `I c1 I c2 D` before a DO block**: the extra conditionals stayed
  *inside* the \x01 condition → MUNDEF «undefined variable» with plain operands,
  or (string comparisons) the block fired unconditionally. The compiler now
  normalizes the chain to comma-AND with short-circuit (`I c1, c2 D`) — same M
  semantics; verified by the new `chained_if_before_do_block` test (12 cases).

## [2026-09] — 2026-09-17

### Docs
- **Paper — *Curación distribuida de modelos LLM gratuitos*** (architecture +
  empirical evaluation: 87 validations / 14 models / 5 sources / $0): Markdown +
  print-ready HTML + `.docx` + `.pdf`.
- **LUMEN para la democratización**: fit comparison + **Lumen@Home**
  (SETI-style volunteering) + **radio P2P** (Reticulum/LoRa) — LUMEN payloads
  fit in 1 kbps.

## [2026-09] — 2026-09-16

### Added
- **M-Light — `ssh:exec` device** (feature `ssh`): SSH hands for MVMs
  (BatchMode, `^CONFIG("ssh_allow")` allowlist, hard timeout, output cap).
  **Fail-closed**: without allowlist the device is disabled (not even
  localhost).
- **Portable `Atomic64`**: shim for targets without 64-bit atomics (fixes
  mips32 builds; port to MIPS routers with build-std).

### Fixed
- **Live READ**: pending output is flushed before blocking on `R`; «live READ»
  marker in the REPL (real wait vs slow LLM).
- **thinking**: counters re-read the persisted max id before assigning
  (incident 6 fix).

## [2026-09] — 2026-09-14

### Added
- **Node devices**: `sys:top` (the node's own top — RSS/peak/CPU/threads/fds/
  load/RAM from /proc), `rag:query`/`rag:stats` (local TF-IDF over `^RAG`;
  per-book scope filter), `ddp:agent` (borrowed voice), `ddp:health`/`pull`/
  `push` (F2) and **DDP refs in the host** (F2c: `get`/`order`/`data` by
  reference + `has_value`/`has_children`, bounded cache).
- **`ddp_client.rs`** — DDP over plain `TcpStream` + legacy HMAC
  (`ts + data + key`).
- **LLM key fallback**: if the env has no key, `^CONFIG("llm_key_<prov>")` is
  used (self-configuring node; verified on the NAS at 703 ms).
- **vm_api (hub)**: `_collect`/`_push`/`_cordone`/`_allocate` **SQL-direct** +
  `ThreadingHTTPServer` + `_WRITE_LOCK` — pulls ~**850× faster**.
- **`compilation.rs` (JIT)**: `MVM_NO_JIT` gate for toolchain-less nodes; no
  retry after failure; creates workspace/src (ENOENT fix).

### Fixed
- **Interpreter**: local labels in routines (nested program context + args
  bound to the first label), multi-group `^G(a)(b)` parser, formal
  save/restore (recursion), tolerant `^AGENTES` lookup.
- **Network resilience**: `minreq` retry (3 attempts, backoff, lookup/connect
  only) for http/llm + DNS retry in the SSRF guard (LAN hiccups aborted
  suites: 11/11 and 8/8 green).
- **`host.rs` stubs without `minreq`** + stack-overflow guard in `eval_expr`.

## [2026-09] — 2026-09-13

### Fixed
- **PDB**: tolerant `decode_subkey` — 3 subkey formats that broke the DB (9.4%
  of cases).
- **thinking/kanban**: monotonic counters (`task_create` overwrote ids); dead
  path to create tasks from the dashboard repaired; `save` no longer erases
  other instances' tasks.

## [2026-09] — 2026-09-11

### Added
- 🌐 **Website — [lumen.cadences.app](https://lumen.cadences.app)**: the door to the metal —
  live numbers generated from this repo (`scripts/extract_data.py` in the private site repo),
  benchmarks, the 8 areas, MCP tools, implementations, Colab CTA; EN/ES with theme toggle.
  Repo homepage points to it.

### Fixed
- **`^ROUTINE`**: ASCII subkey decoder fixed («unknown routine LQ»); quantum
  submit now surfaces real errors (e.g. 429 from Tuna-9).

### Docs
- README: 🌐 Website link in the nav row. README_ES: same + tool-count consistency —
  **115 tools** registered across 4 MCP servers (matching the published benchmark).

## [2026-09] — 2026-09-10

### Security
- **Removed a hardcoded internal URL** from `implementations/python/pdb-sync/pdb_ddp_client.py`:
  the client now requires `PDB_EDGE_URL` (env var or local secrets file) or an explicit
  `base_url` — no private infrastructure endpoints live in this repository.

### Added
- **`examples/colab/lumen_demo.ipynb` — the demo, v3** (self-contained, zero
  keys): runs the **A·I·E tríada** (the real MIT routines from
  [astrid](https://github.com/GonzaloMonzonC/astrid),
  [iris](https://github.com/GonzaloMonzonC/iris),
  [elena](https://github.com/GonzaloMonzonC/elena)) on the real MVM + PDB,
  with:
  - a **local GPU LLM** reached through the MVM's native
    `$DEVICE("llm:call", …, "local")` provider — model selector
    (Qwen3.8-27B / Qwen3.5-9B / Qwen2.5-14B) with auto-fallback, and a 3B CPU
    mode;
  - the full **evidence → hypothesis → decision** cycle, notary contract (cid)
    and local semantic search;
  - an interactive **chat UI** (Gradio): pick a sibling or the council — with
    conversation memory, every exchange recorded in the PDB;
  - the **full MCP arsenal**: a local MCP server (system tools + thinking kit
    writing into the shared PDB), native `mcp:call` from the Rust MVM, web
    fetch via the HTTP device, and Elena signing a decision card with live
    data in hand;
  - the **parallel council**: `$FORK ×3 + $AWAIT` with the local provider
    (~3× vs sequential);
  - the **embedded browser console**: M-WASM console wired to the notebook's
    PDB (vm_api + same-origin proxy + Colab port-forward) — write M live
    (`ZW ^HYPOTHESIS`, `D ^%GL`, `S ^GLOBAL=…`).
- Release asset **`mvm-console-pkg.zip`** (console + WASM pkg) under
  `mlight-v0.1.0`.

### Fixed
- **`m_light_console.html` routines** rewritten for the current MVM parser
  (labels must start a line): `ZW` is now 2-level (keys + subkeys/values),
  `%GL` works (`^GLOBAL_SIZES` computed client-side on every merge), and
  output + errors are both shown.

### Docs
- README (+ ES): the **tríada A·I·E** referenced in the layer map, the MIT
  contents list and the closing call-to-action.
