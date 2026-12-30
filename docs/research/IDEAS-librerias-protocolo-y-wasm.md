# IDEAS — protocol libraries and LUMEN in the browser

> Gonzalo's notes, 2026-12-28. They are **ideas to study**, not decisions.
> They are written here so as not to lose them; nothing is implemented.

> **Note (2026-12-29).** **Idea 2 (WASM) is already done**: `lumen-m-light` compiles to
> `wasm32-unknown-unknown` and runs in the browser (`lumen-wasm.cadences.app` has a voice
> demo, an MVM console with 75 devices, examples and RAG; the wasm is
> `lumen_mlight_bg.wasm`). **Idea 1 (Python library of the protocol)** is still not done.
> See `architecture/M-LIGHT-WASM-JS.md` and `operations/build-wasm.md`.

[Español](IDEAS-librerias-protocolo-y-wasm_ES.md)

## 1. Compiled library for Python (protocol client)

**The idea.** Today Python talks to the node over JSON (the `.py` of the inmo bridge:
`inmo_puente.py`, `inmo_api.py`, `cruzar_py`, etc.). LUMEN has its own protocol with
**key compression** (the dictionary/compacting of field names), and the underlying
purpose of LUMEN is that the datum travels in that format, not in JSON with the keys
written out in full.

The trigger measured in the real-estate PoC (`lumen-inmo`):

> **JSON takes 18× longer** than the same datum over the LUMEN protocol — measured.

Practical consequences in the daily load:

| operation | how much |
|---|---|
| dump of ~4,000 dwellings to JSON | ~1 time a day, during the load |
| crosses / routines in Python | all the time (several a day) |
| overhead | the **JSON serialisation** rules (18×) |

**What is wanted.** A **compiled extension for Python** (like `lumen_mlight.dll` /
`lumen-pdb`, which already exist natively) that speaks to the node **over the optimised
protocol** and returns/takes already-converted data, without going through JSON. Thought
of as a *client* of the node: not just "another binding", but the way for a Python script
to convert a batch of 4,000 records into the format the node understands in a single
pass.

**Questions to answer before building it:**

- How much of the 18× is the JSON and how much is the IPC (process→process)? (There is
  already something measured: the two parts have to be isolated with the same datum.)
- How much does it really deliver over TCP with compression? (The protocol compresses the
  *keys*; the **payload** and the TCP latency are not touched.) This has to be measured
  before promising anything — the idea is "no worse", not "10×".
- Is the existing binary (native) the same wire language, or is a new layer needed?
  (`lumen-m-light`/`lumen-pdb` already speak the protocol; the question is whether there
  is a reusable *wire* library or it is coupled to the node.)
- Is it worth it versus "push compressed JSON"? (cheap alternative).

**Bonus (outside the immediate scope).** If the library understands the protocol and the
node exposes `/vm/verify` or similar, the door opens to **remote execution of Python** on
the node — "another story" for when it is time.

**What it is NOT.** It is not "one more native library": the goal is for the real-estate
PoC to stop paying 18× on each load/cross. If the measurement says the bottleneck is TCP
and not JSON, the idea changes to "payload compression".

## 2. LUMEN in the browser (WASM) — the next "inmo node"

**The idea.** Today the `lumen-inmo` PoC is a JavaScript front: the browser paints, but
the logic lives in the node (M routines) or in Python (bridge). It has been considered
whether the **LUMEN engine can compile to WASM** and run in the browser.

**What would happen if it can:**

- the browser would stop talking HTTP+JSON with the node and would speak the LUMEN
  protocol itself (with its key compression);
- the **M routines** (`ESTADOSRV`, `GEMSRV`, ...) could be executed in the client over a
  local copy of the PDB → fewer round trips, no server on each paint;
- it would be a "**inmo node WASM**": the same node, embedded.

**What has to be thought about (and it is a lot):**

- **What it really contributes.** Chrome/Firefox with JS live in the browser; is the gain
  distributing the PDB in the client (offline, local filters/crosses) or pushing the
  protocol over the wire? If it is only "LUMEN in the browser" without solving the
  *offline* or the network cost, nothing measurable is gained.
- **PDB size.** The inmo PDB weighs ~1 GB in the node: it does not fit. It would be a
  subset (e.g. a district, a query) or an already aggregated view.
- **Browser limits.** Tab memory (today 4 GB) and WASM without mmap: it has to be seen if
  the LMDB engine (which is mmap) has a WASM version, or if the in-memory branch
  (`MemoryHost`) is used — which is the perfect base for this.
- **There is already a base.** `lumen-m-light` has a `wasm` branch (constant
  `wasm_llm_fork`, `cfg!(target_arch = "wasm32")`): **the engine was already thought for
  WASM**. See how much is missing.
- **Honest starting point:** the `.m` of the inmo routes (25 routines) are short and
  without labels; a subset would be plausible.

**Underlying question.** Does running LUMEN in the browser contribute something that
JavaScript does not already give with an optimised API? The honest answer is yet to be
written, and it should not be decided before measuring: (a) how much each paint costs
today (round trip to the node), (b) which operations could be done locally with the M
routines as WASM without duplicating logic in JS.

## Sketch of order (proposal, not commitment)

1. Measure the real bottleneck of the 18× (JSON vs IPC vs TCP) — **cheap, no new code**;
   it decides whether idea 1 is worth it.
2. Minimal WASM test of `lumen-m-light` (does it compile? does it run a routine with
   `MemoryHost` in memory?) — also without touching the inmo.
3. Only if 1 and 2 give numbers: Python library and then the WASM inmo node.
