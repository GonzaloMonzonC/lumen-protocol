# M-Light (MVM) — the engine that decides

> What it is, where it runs and what limits it has **measured**. If anything here
> does not match the real behaviour, behaviour wins: this gets corrected.

[Español](m-light_ES.md)

## In one sentence

**M-Light is the M language interpreter that runs the routines: the decision.**
A language model can write prose, but here it decides nothing: an M routine
decides, which is reproducible and can be signed.

It is also called **MVM** (M virtual machine) when talking about the whole engine:
interpreter + database + devices.

## Where the same engine runs

| target | how | why it matters |
|---|---|---|
| **native (Rust)** | `lumen-mvm` | fleet nodes, serves HTTP and MCP |
| **WASM in the browser** | [`@gonzalomonzonc/lumen-wasm`](M-LIGHT-WASM-JS.md) | the visitor runs the engine in their tab: 0 servers |
| **32-bit / i686** | own build | old hardware, the "year 90" of the talk |

The same M code produces the same result in all three. That is what allows
showing the engine "in plain sight" on a static site.

## How a routine is executed

1. The **globals** (`^RAG`, `^VOZ`…) are loaded into the engine.
2. The routine is compiled (`m_compile("D ^VOZ")`).
3. It runs. If the routine calls a **device** that needs network or a model, it
   **yields the turn**, the host makes the call and it **resumes** where it was.

That yielding is what lets the logic be deterministic and the network not block
the engine.

## Measured limits of the interpreter (v3.0.0-rust, 2026-12-13)

Checked with isolated tests, not assumptions:

| construct | result |
|---|---|
| `G` to a label (jump) | **MLABEL** — no jumps; use `D` blocks |
| `F I=1:1:N S ...` with the body on the same line | **one loop only** (iterates wrong) |
| `F I=1:1:N D` + lines with `.` | iterates fine |
| `F ... D LABEL` | iterates fine |
| `[` operator (contains) | **MUNDEF** — use `$FIND` |
| `I`, `D`, `K` as variable names | **MUNDEF** (they are commands) |
| resuming after a yield | **re-executes the prologue**: no counters before `llm:call` |
| wasm module already used | a new instance per run (~11 ms) |

These traps cost hours. They are here so you do not pay for them again.

## And what it is not

- It is not an agent framework: an agent is **one row** in the PDB.
- It does not generate text: for that it yields the turn to a model.
- It is not a vector database: it has RAG because it needs it, not as its product.

## Where to go next

- **M-Light in JavaScript/WASM** — [M-LIGHT-WASM-JS.md](M-LIGHT-WASM-JS.md): the module
  API in the browser (what `lumen-wasm` uses: console, RAG, voice demo).
  Live docs: [lumen-wasm.cadences.app](https://lumen-wasm.cadences.app)
- [What is LUMEN](que-es-lumen.md) — the whole
- [RAG performance](rag-rendimiento.md) — the measured search_engine
- [Cognitive OS](COGNITIVE_OS.md) — the execution model
