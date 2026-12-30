# Session status 22-23 Nov 2026

> Handover to resume cold. What was done, what was verified and what remains.

[Español](ESTADO-sesion-nov23_ES.md)

## Done and verified in production

| What | Where |
|---|---|
| **Smith**: advisers launch again (double escape in Python and in M) | `poli` |
| **`entries_for_fiber`**: the fiber sees the shift's PDB | `lumen-m-light/src/host.rs` |
| **`DEVICE_CATALOG`** wrongly declared `audio/img/cam` | `host.rs` |
| **`hw:temp`** falls back to `/sys/class/hwmon` + 11 tests | `hw.rs` |
| **`sys:mvm`** panicked in WASM | `host.rs` |
| **`m_execute_async`**: the yield/inject/resume loop lives in the engine | `wasm.rs` |
| **Observable state of Smith** (`^SMITHID`: phase, domains, advisers, ms) | `poli` |
| **Three `SET OUT=""`** that broke `.ref` parameters | `poli` |
| **Web**: `/agents`, bilingual, less salesy | `lumen-site` |
| **Test LLM**: cascade of 11 `:free` models, 1500 tokens, per-minute rate limit | `lumen-site/functions` |

**79/79 Rust tests green.**

## Second batch (23 Nov, afternoon)

| What | Where |
|---|---|
| **BUG `$$FUNC` that yields loses its return — CLOSED** | `lumen-m-light/src/vm.rs` (`27c330f8`) |
| **Smith end to end**: `RET=1` + 223 characters through `.REF` | verified |
| New regression: `funcion_que_cede_devuelve_su_valor_de_retorno` | `vm.rs` |

**80/80 Rust tests green.**

The interpreter bug that was blocking Smith is resolved. Summary of the cause: `reanudar_funcion` deleted
`yield_future` (and `$DEVICE("llm:call")` is re-executable by design → a new fork on each resume, infinite
loop), and the `QUIT` value travelled in `return_value`, an ephemeral register that had already been consumed.
Now the value is deposited in `state.vars` (`%QUITFUNC:LABEL.RUT#depth`) —the same mechanism that makes `.REF`
work— and it is collected on re-evaluating the expression.

Full detail in `docs/operations/BUG-func-yield-return.md`.

## Cleanup done

- Deleted `lumen-protocol-web` (repo + Cloudflare project): it duplicated the demo.
- Deleted `lumen-agents`: it was the third copy of the routines. Its `seed/personas.mac` and two docs were
  rescued → `poli/seed/` and `poli/docs/`.
- Deleted `orchestrator.m`: it did not compile as a label and nobody used it.
- Deleted 1.4 MB of duplicated wasm in `lumen-site/site/demo/`.

**Now there is a SINGLE copy of `SMITH.mac`** (`poli/src/core/`). Before there were two with different
content, and the fixes were made in the one that was not running.

## What remains open

### 1. Interpreter BUG — RESOLVED (23 Nov, afternoon)
`docs/operations/BUG-func-yield-return.md`

Closed in `27c330f8`. A `$$FUNC` that yields now keeps its return value. It affected any `S = $$FUNC()` with
an LLM inside and failed in silence.

### 2. Smith end to end — RESOLVED
Verified: `$$STREAM^SMITH` returns `RET=1` **and** fills `.REF` with 223 characters from the advisers. Both
paths work at once.

**Note on credentials**: `llm_router.mac` chooses `deepseek` by default. Without `DEEPSEEK_API_KEY` the
pipeline returns a `401` from `api.deepseek.com` —correctly, inside `OUT`, without breaking—. For tests with
a mock: `S ^LLMROUTER("fast")="local^m"` (and the same for `balanced` and `deep`).

### 3. Fibers in WASM — LARGELY RESOLVED, WITHOUT RAYON

There are no threads: `fiber:bg` gives a clean error because the pool uses `std::thread::spawn` + `mpsc`,
which do not exist in wasm32.

**But Smith no longer needs them.** It was discovered that `llm:fork` and `llm:await` DO work in the browser,
and that it is enough to replace `$FIBER("bg")` with that pair to have the complete pipeline. Measured in the
real WASM:

```
llm:fork  -> id (encola, no bloquea)
llm:await -> texto (o vacío hasta que el host inyecte)
ciclo completo con m_execute_async: RET=1 | FASE=hecho | N=2 | RESP=2
```

Consequence: **`wasm-bindgen-rayon` stops being necessary for Smith**. It would only be needed to run
arbitrary M in parallel at the edge — not for LLM. The `COOP`/`COEP` path and the async redesign of `vm.rs`
are parked until that case appears.

Practical difference between the two paths:
- **node (fibers)**: real parallelism, N HTTP calls at once.
- **browser (fork)**: concurrency, the host resolves them between passes.

### 4. IndexedDB
Assessed: **it does not go in the engine** (IndexedDB has no synchronous API and `$SET` does). It goes in the
consumer: save the `globals` array that each execution already returns.

**Careful when testing in WASM**: `m_execute_routines_out` does NOT persist globals between calls. `r.globals`
has to be passed from one to the next, as the console does with its `globals` variable. Otherwise each
execution starts with an empty PDB and the symptoms deceive (a seed that "does not work", a `DETECT` that
always returns `poli`).

### 5. Access flow example
Designed, not built: access code → PDB → registry → LLM detects pattern → writes rule → applied hot.
**Without HTTP and without facial vision** (discarded for GDPR and for not fitting in the binary).

### 6. Console: paint Smith's state live
`^SMITHID` already publishes everything needed — `fase`, `dominios`, `n`, `resp`, `fallidos`, `timeouts`,
`ms`, `res` and the `hist` trace. The console does not read it yet. **Half an hour of work and it is what
shows most in the demo.**

## Smith: orchestration (23 Nov, night)

After the interpreter bug, the whole orchestration was reviewed and what was wrong was rewritten. Four
commits in `poli` (`8e84e20` → `e05b70e`) plus one in `lumen-protocol` (`5f9839f1`).

### What was fixed

| Problem | Status |
|---|---|
| `DEVICE_CATALOG` did not list `fiber:*` | the device worked but `sys:has` gave 0 **also in the node**; Smith took the browser path in the node and ended in `stack overflow` |
| `wasm_llm_fork` deduplicated against a list that empties itself (`mem::take`) | 3 forks of the same prompt gave `1,2,3`; now `1,1,1` |
| `llm:await` that yields blows up the wasm engine | in wasm it does not yield; the host completes the forks |
| `m_execute_async` only resumed | now it repeats if it completed with forks in flight |
| Three desynchronised agent lists | `SMITHKW` reads the PDB: `KW`, `LABEL` and `MODES` |
| `ACTIVE()` asked for `smith:stream`, which Smith does not use | now for `llm:fork` |
| Header documented a ghost architecture | rewritten |
| Single 120 s timeout per adviser | two levels: `timeout_ms` (90 s) and `deadline_ms` (150 s) |
| A timeout and an error were indistinguishable | `JUNTA` reads the `ok` field; `^SMITHID("fallidos")` |
| Cap of 3 domains invisible | `max_dominios` configurable, with a warning if raised |
| No review of the result | phase `revisando` + `max_rehacer` |

### Phase machine (pattern taken from Lisa)

`STREAM` is no longer a monolithic function: it is a loop over `PASO^SMITH`, which advances **one** phase
and returns. Phases:

```
recibido -> detectando -> lanzando -> esperando -> sintetizando -> revisando
                                                                      |
                                                          hecho / fallido (1 rehacer)
```

`vacio` is terminal (no advisers). Each transition is left in `^SMITHID("hist",n)` with format
`desde|hasta|motivo|hora`, so it can be reconstructed where it passed through, not only where it is.

What was **not** copied from Lisa: its 8 states (`PLANNING`, `BLOCKED`, `REVIEWING` with iterative
feedback). Smith does not plan steps nor execute them; it distributes a query. Putting that vocabulary would
be dressing up as progress something that is not.

### New configuration in `^SMITH`

| Global | Default | What it does |
|---|---|---|
| `^SMITH("regla","max_dominios")` | 3 | cap of advisers per query |
| `^SMITH("regla","timeout_ms")` | 90000 | timeout **per adviser** |
| `^SMITH("regla","deadline_ms")` | 150000 | cap of the whole pipeline |
| `^SMITH("regla","max_rehacer")` | 1 | retries of the synthesis in `revisando` |

**Careful with `timeout_ms`:** `fiber:await_all` applies it to EACH adviser, not to the batch. 3 advisers at
90 s are up to 270 s. That is why `deadline_ms` exists, it is the one that really bounds it.

## Decisions taken (do not reopen)

- **`lumen.cadences.app` IS the official page of lumen-protocol.** The `lumen-protocol.cadences.app` subdomain
  stays on standby: SEO already points to `lumen.cadences.app`.
- **LUMEN/ECOS boundary: it stays as it is.** What is released is not redefined.
- **Language: English and Spanish, all translated.** In `lumen-site` the default is Spanish (Spanish-speaking
  public); in a protocol site it would be English.
- **The web uses `lumen-site`**, not a new repo. Do not create more web repos.

## Known M-Light traps

In `skills/lumen/mvm-interpreter-pitfalls`, which is the living source. Summary of the faces, all with a
reproducible minimal case:

- `FOR` that duplicates iterations if the body calls certain things (creating fibers, yielding, `DEVICE`
  inside).
- `QUIT` without a value returns empty — **it is correct**.
- `SET .ref = "literal"` breaks the reference.
- **DO NOT delete `yield_future` on resuming.** `$DEVICE("llm:call")` is re-executable by design: it reuses
  the id to do `poll`. Deleting it triggers a new LLM on each resume (infinite loop).
- **Rewinding the ip to re-evaluate an expression demands truncating `state.output`** to its previous length,
  or the `WRITE` of each attempt accumulates.
- **`IF cond GOTO ETIQUETA` DOES NOT JUMP — the condition is ignored.** Verified with a minimal case: it
  prints the next line whether the condition is true or not. To dispatch by state, chain `IF ... QUIT 1` and
  `QUIT $$SIGUIENTE^RUTINA(args)`. And careful: a routine call **does not share locals**.
- **`GOTO` to a label in a routine that later yields** loses the result and in WASM ends in `unreachable`.
- **`.ref` of two hops does not propagate**: `DO OTRA(ids,.OUT)` leaves `OUT` empty; an intermediate local
  variable is needed.
- **Several `llm:await` in ONE line** blow up the wasm engine with 2+ ids. One per line.
- **`DO` with a dotted body** duplicates effects when the routine yields.
- `$GLOBAL` does not exist.
- **`m_llm_pending()` does `mem::take`**: it empties the list on reading it. Any deduplication depending on
  it breaks as soon as the host queries it.
- **In WASM, `m_execute_routines_out` does not persist globals**: `r.globals` has to be passed between calls
  or each execution starts with an empty PDB.
- Test fibers with a **persistent** mock, not embedded.
