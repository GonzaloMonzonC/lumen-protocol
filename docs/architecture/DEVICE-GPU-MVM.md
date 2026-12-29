# DEVICE `gpu:*` — GPU compute from M-Light

Status: **in `main`** since 2026-12-12 (PR #9 + PR #10).
Feature: **`gpu`**, opt-in. The default build, the 1.3 MB musl node and the
`wasm32` target **do not change**: the whole module is under
`#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]`.

[Español](DEVICE-GPU-MVM_ES.md)

---

## 1. Why it exists

A simulation phase (ECOS·SIM) is pure arithmetic over *array-of-structs* state:
energy, age, genes, position of N agents. In M it is solved with `FOR` over 10⁵–10⁶
rows. That is exactly what a GPU does 20 times faster… until the transport eats the
gain.

The principle is the same as in `llm:call`: **M decides the phase; the GPU only
executes the numeric part.** The PDB is still the source of truth and M is still in
charge. The GPU does not "think" or decide anything.

## 2. Operations

| call | what it does |
|---|---|
| `$DEVICE("gpu:info")` | `1;backend=vulkan adapter="…" driver="…" max_buffer_mb=… stride=… ops=…` |
| `$DEVICE("gpu:upload",<json state>)` | uploads the SoA state to the host buffer |
| `$DEVICE("gpu:run",<kernel>,<iters>)` | runs `needs_step`, `stencil` or `gdist` |
| `$DEVICE("gpu:download",<n>)` | downloads the first `n` agents |
| `$DEVICE("gpu:release")` | frees resident buffers |

Real code:

```m
W $DEVICE("gpu:info")
; -> 1;backend=vulkan adapter="AMD Radeon R7 Graphics" driver="22.6.1" \
;    max_buffer_mb=2048 stride=8 ops=needs_step,stencil;resident_floats=0

W $DEVICE("gpu:upload",ESTADO),$DEVICE("gpu:run","needs_step",3)
W $DEVICE("gpu:download",16)
; -> [18.8,19.22,29.0,14.0]

### `gdist` — distance from point 0 to all (GIS)

State = `(lat, lon)` pairs in `f32`: `[lat0, lon0, lat1, lon1, …]`. The kernel
measures **all points against point 0** and writes the km into the lat slot of
each point (`st[2+i*2]`). It is the same formula as `GDIST.m` in the MVM
(equirectangular with `cos(lat)` by polynomial — the MVM has no `sin`/`cos`).

```m
; one centre (Pamplona) and N points across Navarre, as a JSON array
W $DEVICE("gpu:upload",PUNTOS),$DEVICE("gpu:run","gdist",1)
W $DEVICE("gpu:download",64)          ; km of the first 32 points
```

Tolerance: f32(GPU) vs f64(MVM) → **maxdiff 2.0·10⁻⁴ km (20 cm)** over 300
points up to 60 km (test `gdist_coincide_con_cpu`, cap 1 m).
```

## 3. Contract (what a caller can assume)

1. **Without an adapter there is no `Err`.** It returns `0;reason=…`. The fallback
   to the M phase is part of the contract, not an error case: on a node without a
   GPU the M code still works, just slower.
2. **`Err` is reserved for misuse**: invalid JSON, unknown operation, `upload`
   with a length that is not a multiple of the stride.
3. **`f32` on the GPU, `f64` in the MVM.** They do not give the same bit. Any fast
   path that replaces an interpreter computation **requires a differential test**
   (today: `maxdiff` 1.9e-6 against the 1e-3 cap, measured on Intel UHD and on R7).
4. **Resident state, not a per-tick snapshot.** Uploading 30 MB costs milliseconds;
   doing it every tick throws the benefit away. See §6.

## 4. Architecture: the GPU state belongs to the HOST, not the process

This cost three blockers in the PR #9 review. The original design kept the device
and the *uniforms* in `static`/`OnceLock`, that is, **per process**:

| element | before | now | why |
|---|---|---|---|
| device / queue / pipelines | global `STATE: OnceLock` | **`GpuCore`** (per process, also caches the init `Err`) | the device is indeed expensive to create and is shared |
| `params` (uniforms, 16 B) | process global | **`GpuSlot`** (per host) | with two hosts, `stencil` read `n=2000` asking for `n=16` |
| host state (`data`) | global | **`GpuSlot`** | two sessions overwrote each other |
| cloned host (`Clone`) | inherited the global | **empty slot** | a cloned host is a new host |

The rule came out the same as for `^GLOBAL` and the LLM pool: **what is per process
is shared; what is per session is not.** And the init `Err` is cached too:
`gpu:info` without a GPU cost **733 ms every time**; now 733 ms the first and 0 ms
after.

Files: `src/gpu.rs` (`GpuCore`, `GpuSlot`), `src/host.rs` (`gpu: GpuSlot` field in
the host constructors + `impl Clone`).

## 5. Measured

### 5.1 Scaling, `needs_step` phase, 8 `f32`/agent SoA state

L13 — Intel UHD Graphics (i7-10510U), **vulkan** backend, 2026-12-12, **median of 5
passes**, 1 M agents:

| | value |
|---|---|
| kernel | **7.43 ms** (range 7.05–9.94) |
| CPU 1 thread | **142.9 ms** (range 127.9–173.7) |
| **GPU/CPU** | **18.4×** (range 17.2–20.8×) |

asus `.20` — AMD Radeon R7 Graphics, **vulkan** backend, 2026-12-12, **median of 6
passes**, 1 M agents:

| | value |
|---|---|
| kernel | **6.36 ms** (range 6.26–6.70) |
| CPU 1 thread | **181 ms** (range 169.5–186.9) |
| **GPU/CPU** | **27.6×** (range 27.1–29.8×) |

> The "40×" that circulated with the PR is a **single pass** on the R7 with the CPU
> reference at its minimum. The honest median of that same pair is 27.6×. The two
> machines differ because **the (GPU, CPU) pair is different**: the kernel is almost
> the same (6.4 vs 7.4 ms), what changes is the reference interpreter.

### 5.3 `gdist` kernel (GIS), asus AMD Radeon R7, Vulkan, 2026-12-19

Measured with `gpu_bench --gis` (minimum of 3 runs, prior warm-up):

| n points | kernel ms | CPU 1 thread ms | GPU/CPU | upload ms | JSON ms |
|---|---|---|---|---|---|
| 100 | 0.26 | 0.00 | 0.0× | 0.0 | 0.0 |
| 1 000 | 0.27 | 0.02 | 0.1× | 0.0 | 0.1 |
| 10 000 | 0.30 | 0.14 | 0.5× | 0.1 | 1.0 |
| 100 000 | 0.94 | 1.22 | **1.3×** | 0.5 | 11.7 |
| 1 000 000 | 2.26 | 12.51 | **5.5×** | 1.7 | 124.3 |

**Break-even: ~50,000 points.** Below that the dispatch rules (~0.25 ms); above it
the GPU wins and at 10⁶ it gives 5.5×. **The boundary JSON is still the bottleneck**
(124 ms at 10⁶ vs 2.26 ms kernel, 55×): any serious use goes back to batch from the
PDB/file or resident state + deltas. For a normal GIS radius (10²–10⁴ properties)
**CPU wins** and the kernel is unnecessary — the device exists for the day there are
10⁵–10⁶ coordinates (an entire Spain, several origins).

### 5.2 Boundary costs at 1 M (L13, median)

| concept | cost | comparison |
|---|---|---|
| kernel | **7.4 ms** | 1× |
| state `upload` | **45.7 ms** (range 7.8–52.7) | 6× |
| `download` (4,096 agents) | 2.0 ms | — |
| **JSON serialization** | **471.5 ms** | **63× the kernel** |

On the R7 the JSON goes at **463 ms** median: the same diagnosis on another GPU.

**Operational conclusion:** with text inside an M call, 90 % of the time is
`serde_json`. The kernel is not the bottleneck. Any serious use goes by **batch from
the PDB or file**, or by resident state + deltas. And below ~10⁴ agents the GPU
**loses**: the dispatch (~0.8 ms) weighs more than the work.

## 6. Known limits (not bugs, decisions)

1. **The deployable binary does not carry GPU.** The *static* musl nodes do not load
   the ICD (`vulkan-1.dll` / `amd-vulkan64.json`). GPU is **another build profile**.
2. **`stencil` does not use double buffering.** It is conservative (tested: diffuses
   the peak and loses no mass), but the result depends on visit order. Bit-exact
   determinism needs double buffering.
3. **`upload` coerces `"x"`/`null` to `0.0`** silently. It is a contract decision,
   not an oversight: pending confirmation with the PR author.
4. **`sys:has` answers by build, not by runtime**: it says there is a GPU if the
   binary was compiled with the feature, not if the adapter exists. To know for
   real: `gpu:info`.

## 7. How to test it

```bash
# compile (needs the ICD; on Windows with AMD/NVIDIA/Intel drivers it is there)
cargo check --release --features gpu

# device tests (they skip with a message if there is no adapter)
cargo test --release --features gpu --lib gpu
cargo test --release --features gpu --test gpu_device

# scaling bench 1k–1M
cargo run --release --features gpu --example gpu_bench
```

**Five passes without `--test-threads=1`** is the real exam: there you see whether
two hosts share state. Failure signatures:

| message | means |
|---|---|
| `pos 0: gpu=0 esperado=18.8` | there is shared state between hosts |
| `stencil no es conservativo: min=… max=…` | `params` went back to being per process |
| `el pico no se difundio` | the kernel does not run the loop |
| `test result: ok. 0 passed` | the feature was not applied (`--features` misspelled) |

On a foreign Windows machine there are two measured pitfalls: `copy`/`scp`
**preserve the mtime** and `cargo` does not recompile (force with PowerShell), and
`cargo test` **stops at the first target that fails** (use `--no-fail-fast`).
