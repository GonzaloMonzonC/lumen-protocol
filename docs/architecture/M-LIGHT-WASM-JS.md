# M-Light in JavaScript/WASM: the engine API in the browser

> The same `lumen-m-light` interpreter compiled to `wasm32-unknown-unknown`, with its
> JavaScript wrapper. It is what **lumen-wasm** uses (the console, the lab, the RAG
> and the voice demo) and what any page that wants to run M in the user's tab uses.

[Español](M-LIGHT-WASM-JS_ES.md)

**Full, live documentation:** [lumen-wasm.cadences.app](https://lumen-wasm.cadences.app)
(code: [github.com/GonzaloMonzonC/lumen-wasm](https://github.com/GonzaloMonzonC/lumen-wasm), MIT).

This document is the **map**: what the module exports, how a routine is executed,
what it can and cannot do. The measured detail (sizes, benchmarks, pitfalls) lives
in lumen-wasm and is linked below.

## What it is

- **The engine, not a reimplementation.** It is the `lumen-m-light` from
  `lumen-protocol/implementations/rust/lumen-m-light`, compiled with
  `--no-default-features --features wasm`.
- **~1.4 MB of wasm** + JS glue (`lumen_mlight.js`) + types (`.d.ts`).
- **No backend**: no network request to run M. *Devices* that need network or a
  model **yield the turn** and the host (the page) resolves them.
- **Same result as native**: the determinism test compares *digests*
  (see [Determinism](https://lumen-wasm.cadences.app/05-determinismo)).

## The API (what the module exports)

| Function | Signature | What it does |
|---|---|---|
| `m_version` | `() -> string` | engine version |
| `m_compile` | `(code: string) -> Uint8Array` | compiles M to bytecode; throws if it does not compile |
| `m_execute` | `(compiled, globals_json) -> string` | runs and returns **the output** |
| `m_execute_raw` | `(compiled, globals_json) -> string` | same, without the normal-mode helpers |
| `m_execute_ddp` | `(compiled, globals_json, writable_ns) -> string` | runs and returns **the writes** (⊃ DDP) |
| `m_execute_routines` | `(compiled, globals_json, routines_json) -> string` | adds routines for `D ^ROUTINE` |
| `m_execute_routines_out` | `(compiled, globals_json, routines_json) -> string` | same, also returning the output |
| `m_execute_async` | `(compiled, globals_json, routines_json, llm_cb?, user_cb?) -> Promise` | variant with callbacks for LLM and user |
| `m_execute_resume` | `(compiled, globals_json, state_json?) -> string` | resumes after injecting an answer |

### State: an array, not a map

`globals_json` is a **list** of entries `{ns, subs, value}`:

```json
[{"ns": "Q", "subs": ["a"], "value": "7"}]
```

That is `^Q("a")=7`. A global with no subscripts is `{"ns":"a","subs":[],"value":1}`.
Passing an object `{...}` instead of a list gives
`Parse globals JSON: invalid type: map, expected a sequence` (the first stumble
for anyone using the API).

### Reading a device from M

```js
const comp = wasm.m_compile('W $DEVICE("rag:query","my question",,6,,0),!');
wasm.m_execute(comp, JSON.stringify(globals));   // globals = docs as ^RAG("doc",id,"texto")
```

### Yielding the turn (`yield`)

If the routine calls a device that needs network or a model (`llm:call`, `http:get`,
`user:ask`), **the engine yields** and the host makes the call. With
`m_execute_async` you pass callbacks; with `m_execute_resume` the answer is
injected. That is what lets the logic be deterministic and the network not block
the interpreter.

## RAG in the browser

`rag:query` **is in the wasm and answers**. The corpus is one global per chunk
(`S ^RAG("doc", id, "texto")=texto`) passed as `globals`. **There is no index**:
`rag:index:build` answers `sin LMDB: el índice no tiene dónde vivir` — the index
lives in LMDB (disk). Consequence: in the browser `rag:query` **walks the corpus**
and scores with BM25. For a corpus of a few hundred chunks that is faster than
building an index; at ~30,000 chunks the difference is 283× and there you need the
node (`lumen-mvm`).

## Limits (measured)

See [Limits](https://lumen-wasm.cadences.app/06-limites). The essentials:

- Does not compile / does not exist in wasm: LMDB, native threads, network in the
  engine (done in the host), system files.
- **No jumps (`G` to label)**: use `D` blocks. `F ... S ...` on the same line
  iterates once. `[` (contains) does not exist → `$FIND`. `I`, `D`, `K` as
  variable names are reserved.
- After resuming from a yield **the prologue is re-executed**: no counters before
  the `llm:call`.

## Where is what

| Topic | Where |
|---|---|
| The module API, with executed examples | [lumen-wasm / 03-api](https://lumen-wasm.cadences.app/03-api) |
| Building it (`cargo … --features wasm`, build pitfalls) | [lumen-wasm / 04-construir](https://lumen-wasm.cadences.app/04-construir) |
| Determinism (wasm vs native, digests) | [lumen-wasm / 05-determinismo](https://lumen-wasm.cadences.app/05-determinismo) |
| Limits and sizes | [lumen-wasm / 06-limites](https://lumen-wasm.cadences.app/06-limites) |
| The console, the voicebot, the RAG and the profiles in the browser | [lumen-wasm / 02-en-el-navegador](https://lumen-wasm.cadences.app/02-en-el-navegador) |
| What M-Light is and where it runs | [M-Light (MVM)](m-light.md) |
| The engine in Rust | `implementations/rust/lumen-m-light` (this repo) |

## Related

- [M-Light (MVM) — el motor que decide](m-light.md)
- [RAG in M-Light: from TF-IDF to vector search](RAG-EMBEDDINGS.md)
- [Demo de voz — el bucle cognitivo hablando](DEMO-DE-VOZ.md)
