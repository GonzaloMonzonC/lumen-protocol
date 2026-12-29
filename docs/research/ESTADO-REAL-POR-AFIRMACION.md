# Real status by claim — LUMEN

> English translation of [ESTADO-REAL-POR-AFIRMACION_ES.md](ESTADO-REAL-POR-AFIRMACION_ES.md).

> Living document. Every row is a claim that **appears in public material
> or in the specification documents**, with its status checked against the
> repo. The rule: if something is in the "NOT IMPLEMENTED" column, it cannot be
> presented as a product feature.

**Last verification:** 24-Nov-2026 (fact replication added 26-Nov-2026) · repo `lumen-protocol` · 120 `.rs` files
scanned + tests executed.

## How to read this table

| Status | Means |
|---|---|
| ✅ **VERIFIED** | Implemented and backed by a test or a measurement |
| 🟡 **PARTIAL** | It exists, but with limits that must be stated when talking about it |
| 🔵 **DESIGN** | Documented, not implemented. Can be presented as a roadmap |
| ❌ **DOES NOT EXIST** | Claimed somewhere and there is no code. **Do not use in public material** |

---

---

## Replication of signed facts (the DDP of the papers)

> **Watch out for the homonymy.** There are two things called DDP in the repo:
>
> - **State DDP** (`ddp.rs`, `pdb-sync`): synchronizes PDB keys between
>   nodes. It existed before and has its own limits (it only propagates new
>   keys, not changes or deletions).
> - **Fact DDP** (`lumen-nodo`): replication of an append-only record of
>   signed facts. **It is the one that supports the paper scenarios** (fleet,
>   cryptocurrency, swarm) and the one that has been built and measured these days.
>
> The rows in this table are for the **Fact DDP**.

| Claim | Status | Evidence |
|---|---|---|
| Immutable facts with identity `(nodo, serie, seq, instancia)` | ✅ VERIFIED | `replicacion.rs`; the node goes inside so that two ships do not collide |
| Real Ed25519 signature of the fact | ✅ VERIFIED | `identidad.rs`; signature, tampering and impostor tests |
| Hash chain per series | ✅ VERIFIED | `cadena::hash_muestra`; verifies with no gaps |
| Block seal every 100 (the signature covers the 100 hashes) | ✅ VERIFIED | `firmar_bloque` + `verificar_solo_bloques`. **It was discovered that signing only sample 99 left a hole** |
| v2 format with version (v1 and v2 coexist) | ✅ VERIFIED | `contenido_canonico` chooses the payload by version; v1 facts **are not re-signed** |
| LMDB persistence that survives restart | ✅ VERIFIED | `hechos_lmdb.rs`; 200 facts + signatures survive and on-disk tampering is detected |
| Replication over QUIC + TLS 1.3 with fingerprint pinning | ✅ VERIFIED | `quic_e2e.rs` (200 messages), `flota_multinodo.rs` |
| QUIC server that accepts connections in parallel | ✅ VERIFIED | `aceptar_conexion()`; 10 → 40 ships |
| Idempotency (resending does not duplicate) | ✅ VERIFIED | `recibir_hechos` counts duplicates by hash |
| **Split-brain: two branches coexist and the conflict is recorded** | ✅ VERIFIED | `split_brain.rs`: 6 facts, 6 saved, 3 conflicts. **Before, 3 were silently lost** |
| **Epoch custody** (a jump requires the signature of the previous one) | ✅ VERIFIED | `epoch.rs` + `recibir_hechos_custodiados`; epoch 999 without a chain is rejected |
| **Fleet verification at reception** | ✅ VERIFIED | `recibir_hechos_de_flota`; without a certificate from the shipowner's root, nothing gets in |
| A ship cannot sign facts on behalf of another | ✅ VERIFIED | `flota_recepcion.rs`; certificate from A + facts from B = rejection |
| Configurable replication profiles (JSON) | ✅ VERIFIED | 4 profiles: ship, swarm, ledger, config; retention, signing, durability, conflict, mapsize |
| Configurable durability: `sync` / `nosync` / `lote` | ✅ VERIFIED | Measured on NAS: 64 ms/write with fsync, 0.41 ms without it |
| Automatic growth of the LMDB map | ✅ VERIFIED | `crecer_mapa`; started at 32 MB, grew to 128, stored 240,000 facts |
| `poll`/`pump` with explicit state (`Vacio` vs `Cerrado`) | ✅ VERIFIED | `Lectura`; closes the ambiguity of `0` |
| Measurement on real hardware (ARMv7 NAS) | ✅ VERIFIED | 21,600 samples: 4.1 s with nosync · 47 s with lote 64 · 23 min with fsync |
| Fleet measurement | ✅ VERIFIED | 40 ships → 480,000 facts, zero losses |
| **Consensus (PoW/PoS/BFT)** | ❌ **DOES NOT EXIST** | By design: the paper does not ask for it. Epoch custody is a verifiable signature chain, not consensus |
| **Certificate revocation** | ❌ **DOES NOT EXIST** | If a ship is compromised there is no way to withdraw its certificate without changing the root |
| **Certificate expiry** | ❌ **DOES NOT EXIST** | A 5-year-old certificate is still valid |
| **Recovery epoch if the key is lost** | 🔵 DESIGN | The ship is trapped in its epoch. It would require a signature from the shipowner's root, which today signs certificates and not recoveries |
| **Partial replication (large swarms)** | 🔵 DESIGN | The `interes` policy exists in the profile, untested at scale |
| **The simulation hub uses `recibir_hechos_de_flota`** | 🟡 PARTIAL | The function is tested; `sim_flota` does not yet issue certificates |

### What was measured and must be said

| Number | Where | Document |
|---|---|---|
| 480,000 facts, 40 ships, 0 losses | PC | `FLOTA-REPLICANDO.md` |
| 21,600 samples in 4.1 s (`nosync`) | ARMv7 NAS | `NAS-LOTE-Y-QUIC-MEDIDO.md` |
| Batch 64 = 47 s · fsync = 23 min | ARMv7 NAS | idem |
| Verify Ed25519: 78 µs PC / 3,555 µs NAS | both | `COSTE-VERIFICACION-NAS-VS-PC.md` |
| The chain costs 2.4× the signatures on PC; on ARM the signatures dominate 43× | both | idem |
| The hub handles 40 ships (previously 10) | PC | `QUIC-SERVIDOR-PARALELO.md` |


## Execution core

| Claim | Status | Evidence |
|---|---|---|
| M virtual machine (MVM) that executes M code | ✅ VERIFIED | `lumen-mvm` + `lumen-m-light/src/vm.rs` (5,083 lines) |
| Native portability (Windows/Linux, 32/64-bit, ARM) | ✅ VERIFIED | targets `i686-unknown-linux-musl`, `x86_64-unknown-linux-gnu`, `armv7-unknown-linux-musleabi`, `lumen_mlight.dll` + `liblumen_mlight.so` |
| WebAssembly (browser) | ✅ VERIFIED | target `wasm32-unknown-unknown`, demo in production with 22 agents |
| Persistent processes (spawn, tick, mailbox, kill, survive restart) | ✅ VERIFIED | `lumen-mvm`, docs/architecture/COGNITIVE_OS_ES.md |
| Fibers that wait without blocking | ✅ VERIFIED | `fiber_await.rs` |
| **No garbage collector** | 🟡 **PARTIAL** | It is true **because it is in Rust**, not because of a memory design of its own. Put it this way: "no GC because there is no managed runtime" |
| **Region-based allocation (arenas)** | ❌ **DOES NOT EXIST** | Zero occurrences of `arena`/`bumpalo` in 120 `.rs`. The `pool`s in the code are **thread pools**, not memory |
| **Zero-copy MVM↔LMDB memory** | ❌ **DOES NOT EXIST** | `MemoryHost::from_lmdb` opens the store; it does not share layout or pointers with the MVM |
| **No gas metering** | ❌ **DOES NOT EXIST** | On the contrary: `gas_limit` is a real and mandatory parameter in `execute()` |
| JIT M→Rust | 🟡 PARTIAL | There is `--jit` in `mvm-nas`, **experimental and disabled by default** |

## Persistence

| Claim | Status | Evidence |
|---|---|---|
| LMDB as embedded engine | ✅ **VERIFIED** | `lmdb_store.rs` (880 lines), `heed` 0.22, **14/14 tests green** (`cargo test --features lmdb --test lmdb_host`) |
| mmap without preloading (fast startup with a large database) | ✅ VERIFIED | real startup: `· store LMDB directo (sin precarga)` |
| Persistence after closing and reopening | ✅ VERIFIED | test `roundtrip_y_persistencia` |
| Nested transactions with rollback | ✅ VERIFIED | test `transacciones_rollback_commit_anidado` |
| SQLite as an alternative | ✅ VERIFIED | `storage=sqlite`, it is the default engine of `mvm-nas` |
| **LMDB as the ONLY engine** | 🟡 PARTIAL | It is **optional** (feature `lmdb`). It must be compiled with the feature or use the `mvm-nas` binary that ships it |
| B+ tree with Copy-on-Write | ✅ VERIFIED | But it is **a property of LMDB**, not LUMEN's own implementation. Word it as "LMDB provides…" |
| Lock-free readers (Single-Writer/Multiple-Readers) | ✅ VERIFIED | It is the LMDB model |
| Hot snapshots without stopping the system | ✅ VERIFIED | `snapshot` in `ddp.rs` |
| 15 µs per GET | ✅ VERIFIED | cited in `README.md` and `docs/architecture/PLAN_EVOLUCION_ES.md` (58K GET/s, 27K insert/s) |
| Vectors/embeddings in the same database | ✅ VERIFIED | `$DEVICE("rag:embed")`, `docs/architecture/RAG-EMBEDDINGS_ES.md`, measured 23/25 on hybrid |

## Distribution and security

| Claim | Status | Evidence |
|---|---|---|
| DDP with delta synchronization | ✅ VERIFIED | `ddp.rs`, `host.rs` |
| QUIC transport | ✅ VERIFIED | `lumen-znet/tests/quic_e2e.rs` green |
| ChaCha20-Poly1305 | ✅ VERIFIED | `crypto.rs` |
| Macaroons with caveats | ✅ VERIFIED | `tests_macaroon.py` executed: **31/31 passed** (24-Nov-2026) |
| Identity by public key (Ed25519) | ✅ VERIFIED | `tests/flota_pki.rs`, 6 tests |
| Offline-first / intermittent networks | ✅ VERIFIED | `mode=offline` |
| **Multicast discovery** | ❌ **DOES NOT EXIST** | `datagram.rs` has `join_multicast`, nobody uses it (acknowledged in ADR-002) |
| **NAT traversal / ICE-STUN** | ❌ **DOES NOT EXIST** | ADR-002: `mode=wan` is **partial**, QUIC works but NAT does not |
| **Blockchain-style consensus (PoW/PoS)** | ❌ **DOES NOT EXIST** | There is no consensus code. DDP synchronizes state, it does not reach consensus |

## Agent capabilities

| Claim | Status | Evidence |
|---|---|---|
| An agent is a row in `^PERSONALITY` | ✅ VERIFIED | 18 real fields in the schema |
| Multi-agent orchestration (Smith) | ✅ VERIFIED | `smith.rs` (1,000 lines), demo in production |
| 129 MCP tools | ✅ VERIFIED | 4 servers: filesystem 13, web 2, thinking 81, PDB 19 |
| Deterministic routing without tokens | ✅ VERIFIED | ordered traversal over the table |

## Latency claims — ⚠️ read before publishing

> ### 🔴 WARNING: the absolute figures are from a development laptop
>
> All measurements were made on the **Lenovo L13**: Intel i7-10510U
> (4 cores / 8 threads, 1.80 GHz base, 2.30 GHz sustained), **15.7 GB of RAM
> with 13.3 GB used** by the development environment.
>
> **What is genuinely measured is 5 passes with the load recorded**, and the
> correlation is direct (table below). Anything extrapolated to another machine is
> **an estimate**, not a measurement, and it is marked as such.

### 1. Pure engine (native Rust) — `bench_nativo.rs`

`Compiler::compile` and `Vm::run`, **no FFI, no JSON, no Python**. 20,000
iterations per case, 5 passes, measuring CPU before and after each one:

| case | compile p50 (min/med/max) | execute p50 (min/med/max) |
|---|---|---|
| 1 line | 2.0 / **3.6** / 4.9 µs | — |
| 4 lines | 4.6 / 8.3 / 11.1 µs | 7.8 / 8.6 / 17.1 µs |
| arithmetic | 2.2 / **2.3** / 5.0 µs | 4.6 / 7.2 / 8.9 µs |
| assignment | — | 3.4 / **4.6** / 7.6 µs |
| `$ORDER` | 2.6 / 3.1 / 5.6 µs | 6.0 / **7.0** / 11.4 µs |
| loop 100 iterations | 3.5 / 4.9 / 8.4 µs | 203 / **268** / 469 µs |

**The correlation with load is the proof that this is not invented noise:**

| pass | CPU before → after | compile 1 line |
|---|---|---|
| 5 | 13.6 % → 18.8 % | **2.0 µs** |
| 1 | 19.5 % → 82.0 % | 2.3 µs |
| 3 | 60.9 % → 81.1 % | 3.6 µs |
| 2 | 95.7 % → 52.7 % | **4.9 µs** |

The more load, the more latency. With the machine free, **2.0 µs**.

### 2. Extrapolation to another machine — ESTIMATE, not measurement

**Single-thread** performance factors (what matters: one fiber executing M):

| machine | factor | execute 1 assignment | loop 100 iterations |
|---|---|---|---|
| **L13 measured** (CPU free) | 1.15 | 2.4 – 4.9 µs | 148 – 409 µs |
| Apple M1 | 1.70 | **1.6 – 3.3 µs** | 100 – 277 µs |
| Ryzen 7 5800X | 1.75 | **1.6 – 3.2 µs** | 97 – 269 µs |
| Apple M2 Pro | 2.00 | **1.4 – 2.8 µs** | 85 – 235 µs |
| Xeon Silver 4314 | 1.30 | 2.2 – 4.3 µs | 131 – 362 µs |
| EPYC 7763 | 1.35 | 2.1 – 4.1 µs | 126 – 348 µs |
| Raspberry Pi 4 (contrast) | 0.35 | 8.0 – 16.0 µs | 486 – 1,343 µs |
| NAS ARMv7 neferu (contrast) | 0.12 | 23.3 – 46.7 µs | 1,417 – 3,917 µs |

**Three warnings that go with this table, without which it is marketing:**

1. The factor is **single-thread**. A 128-thread EPYC does not make one fiber faster:
   it scales in concurrent fibers, not in individual latency.
2. This moves bytes in cache and memory. **Outside cache, RAM latency dominates**,
   and the real factor will be worse than the CPU one.
3. **Only the L13 is measured.** Everything else is an estimate based on public
   factors. To publish a figure for another machine, it must be measured on it.

### 3. Full round trip (Python→FFI→engine) — `bench_latencia.py`

| Operation | observed p50 |
|---|---|
| compile 1 line | 14 – 27 µs |
| execute 1 assignment | 92 – 174 µs |
| loop 100 iterations | 380 – 840 µs |

### The comparison that DOES hold

Measured in the same session and under the same load, so the **relationship** survives
even if the absolute figures do not:

| | native engine | via Python | factor |
|---|---|---|---|
| compile 1 line | ~2–5 µs | ~14–27 µs | **~6×** |
| execute 1 assignment | ~3–6 µs | ~92–174 µs | **~18×** |
| `$ORDER` | ~6–11 µs | ~100–178 µs | **~18×** |

**Architecture conclusion: the bottleneck is the boundary with Python,
not the engine.** A service in Rust is in the left column. That does not depend
on the laptop being busy.

**What CANNOT be claimed:**

- ❌ **"sub-microsecond"** — false in every case. The minimum observed with the
  machine free was **2.0 µs compiling**, and the minimum extrapolated to an M2 Pro
  is 1.4 µs. **No measured or estimated scenario goes below 1 µs.**
- ❌ **"5 µs" or any exact figure from the L13** — it depends on the load: 2.0 µs
  free, 4.9 µs at 95 %.
- ❌ **"p99.99"** — there is no measurement at that depth. The maximum is p99.9.
- ✅ **"executes an M statement in 3–5 µs"** (L13, median of 5 passes).
- ✅ **"~2 µs on modern hardware"** (estimate with single-thread factor, not a measurement).
- ✅ **"the engine is ~18× faster than the FFI boundary"** — measured.

### Requirement to publish a figure

1. Dedicated machine, no other processes.
2. CPU at fixed frequency (`powercfg` on Windows, `performance` governor on Linux).
3. Temperature stabilized before measuring.
4. Repeat **3–5 passes** and publish the **range**, not the best one.
5. Always state CPU, frequency and free memory next to the number.

## Corrections to previous documents

- **"Lightweight Universal *Marine* Enterprise Network"** and
  **"Lightweight Ubiquitous *Mesh* Execution Network"** coexist in the same
  papers folder: they are **two different expansions of the same acronym**. Pick one.
- The two "Especificación Técnica" `.docx` files (normal and "V2") are **identical in
  text**; V2 changes nothing.

---

## How to maintain this

When adding a new capability to public material, **add its row here first**.
If the "Evidence" column cannot be filled with a file, a test or a
measurement, then the status is 🔵 DESIGN or ❌ DOES NOT EXIST — and it is not presented as
a feature.
