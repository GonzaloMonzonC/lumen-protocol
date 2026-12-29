# 🚀 GUIDE: MVM Web Engine + DDP Server (`vm_api.py`)

> **English translation** of [GUIA_VM_API_ES.md](GUIA_VM_API_ES.md).

> **Status**: ✅ Current (2026-08-18) · Verified on Windows 11 (git-bash), Python 3.11
> **Role**: local HTTP server of the LUMEN ecosystem — runs M code in the Rust MVM, serves DDP (namespace sync) and exposes web/quantum/agent routes.
> **Port**: `8081` by default (Poli uses `8082`; vm_api does not conflict).

---

## 1. What it is

`implementations/python/pdb-sync/vm_api.py` is the **"MVM Web Engine + DDP Server"**: an `HTTPServer` (stdlib, single-threaded) that orchestrates:

| Layer | Piece | Role |
|------|-------|-----|
| HTTP / orchestration | `vm_api.py` (Python) | REST endpoints, HMAC auth, audit, routine registry |
| M engine | `lumen_mlight.dll` (Rust, crate `implementations/rust/lumen-m-light`) | compiles and runs M (17μs compile, 6.4× faster than the Python evaluator) |
| Persistence | canonical SQLite PDB (`_paths.DB_PATH`) | the VM writes **directly** into SQLite via `sqlite_path` mode |
| Fallback | `m_routines.py` / `m_light.py` (Python) | if the DLL is unavailable, it degrades to the Python StackVM |

Startup registers the `SALUDO^%WEB` routine and enables **write auditing** (`^AUDIT`): every `S ^NS(...)=v` executed by the engine is recorded IN M (see §7).

---

## 2. Prerequisites

### 2.1 venv + LUMEN package

```bash
python -m venv .venv
.venv/Scripts/pip install -e implementations/python     # Windows
.venv/bin/pip install -e implementations/python         # macOS/Linux
```

### 2.2 ⚠️ The Rust MVM DLL (critical — do not skip it)

`vm_api.py` imports `lumen_mlight` (a ctypes binding to the DLL). **If the DLL does not exist, the first startup launches a blocking `cargo build --release` of ~4 minutes** which in a background terminal looks like a hang (no output until it finishes). Build it explicitly the first time:

```bash
cd implementations/rust/lumen-m-light
cargo build --release --features minreq        # ~4 min la primera vez
# resultado: target/release/lumen_mlight.dll (Windows) / .so (Linux) / .dylib (macOS)
```

- The Python binding checks mtimes: if `Cargo.toml`/`src/*.rs` are newer than the DLL, it **rebuilds** on the next use. After touching Rust, rebuild by hand.
- Override to point at another DLL (useful for dev): `export LUMEN_MLIGHT_LIB=/ruta/lumen_mlight.dll`
- Without cargo or without the DLL, the system **does not crash**: `available()` returns `False` and vm_api degrades to the Python StackVM (slower, same API).

---

## 3. Startup

```bash
# desde la raíz del repo
.venv/Scripts/python.exe implementations/python/pdb-sync/vm_api.py [puerto]   # Windows
.venv/bin/python implementations/python/pdb-sync/vm_api.py [puerto]           # macOS/Linux
```

With no argument it uses `8081`. Quick check:

```bash
curl http://localhost:8081/ddp/health        # → {"ok": true, "ddp": "local", "hmac": false}
curl http://localhost:8081/web/saludo        # → HTML del MVM Web Engine
```

The `SyntaxWarning: invalid escape sequence '\$'` messages on startup are **pre-existing** (docstrings with `\$O`, `\$G`, `\$D`) — harmless.

---

## 4. Endpoints

| Method | Route | Function |
|--------|------|---------|
| GET | `/ddp/health` | DDP status + HMAC mode |
| GET | `/ddp/pull?ns=X` | pull sync of a namespace |
| POST | `/ddp/push` | push sync (writes to DB + audit) |
| POST | `/ddp/allocate` | task creation with an atomic counter |
| POST | `/ddp/bitacora` | DDP logbook |
| POST | `/vm/execute` | **execute M code** (see §5) |
| POST | `/vm/register` | register an M routine |
| POST | `/web/register` | register a web route |
| GET | `/web/<name>` | serve a registered web routine (`SALUDO^%WEB` demo) |
| POST | `/quantum/run` | quantum runner |
| POST | `/ddp/salon/write` | write a `.md` into the Salón (dashboard + optional HMAC) |
| POST | `/ddp/agent/chat` | A2A chat via the agent dispatcher |

---

## 5. `/vm/execute` contract

**Request** (JSON):

```json
{ "script": "S ^KANBAN(\"t1\")=$1 W \"ok\"", "args": ["valor"] }
```

**Internal flow**:
1. `script` is first tried as a **named routine** (`RoutineExecutor.exec` / `RustExecutor.exec`).
2. If the error contains `not found` → **inline fallback** (`exec_code`): the script runs as direct M code.
3. Backend: **Rust MVM if `available()`** (DLL), otherwise the Python StackVM — transparent to the caller.
4. With the Rust backend, writes (`S`, `K`) go **straight to SQLite** (`sqlite_path=_paths.DB_PATH`) — they really persist.

**Response**:

```json
{ "ok": true, "result": "valor", "vars": {}, "error": null, "exec_ms": 39.9, "script": "..." }
```

| Field | Meaning |
|-------|-------------|
| `ok` | `true` if there is no error (⚠️ before the fix it was always `false` with the Rust backend — see §9) |
| `result` | last value on the VM stack (e.g. what an `S x=...` or `QUIT` leaves behind) |
| `error` | engine error message or `null` (⚠️ it was not included before the fix — opaque failures) |
| `exec_ms` | total handler time |

**Args**: `args` → `$1..$n` + `$ZARGS` in the VM (both in routines and inline; ⚠️ inline did not pass them before the fix).

**Verified examples** (Windows, git-bash — escape quotes with `\"`):

```bash
# inline simple
curl -s -X POST localhost:8081/vm/execute -H "Content-Type: application/json" \
  -d '{"script": "W \"hola desde MVM!\""}'

# con args
curl -s -X POST localhost:8081/vm/execute -H "Content-Type: application/json" \
  -d '{"script": "S ^PRUEBA(2)=$1 S ^PRUEBA(3)=$2", "args": ["tom", "smith"]}'

# rutina registrada (la demo del arranque)
curl -s -X POST localhost:8081/vm/execute -H "Content-Type: application/json" \
  -d '{"script": "SALUDO^%WEB"}'

# kill de namespace (limpia la prueba anterior)
curl -s -X POST localhost:8081/vm/execute -H "Content-Type: application/json" \
  -d '{"script": "K ^PRUEBA"}'
```

---

## 6. HMAC auth (optional)

- `DDP_HMAC_KEY` not set → **local mode**: `/ddp/health` reports `"hmac": false` and requests pass unsigned.
- Set → the server requires `X-DDP-HMAC` (SHA256 of the body/query depending on the endpoint) on push/pull/raw. Failure → `403 {"error": "HMAC auth failed"}`.

```bash
export DDP_HMAC_KEY=mi-secreto-compartido
```

> ⚠️ The **daily sync to the edge worker fails with 401** as long as the local secret does not match the one on the Cloudflare worker.

---

## 7. Write auditing (`^AUDIT`)

At startup, `_install_engine_audit()` monkeypatches `lumen_mlight.execute_sqlite` with `_audit_engine_write`, which **chains in the registry's M code**: every `S ^NS(...)=v` (NS ∉ {AUDIT, WEIGHTS, CHANGES, CORDON}) additionally executes

```
S ^AUDIT("<NS>","<ts-UTC>")=$INCREMENT(^AUDIT("<NS>","<ts-UTC>"))
```

on the SAME engine. The registry lives in M, not in Python. See: the audit `GET /ddp/...` (`_audit_trail`) and the `[VM] AUDIT-ERR: ...` log if anything fails (it does not break the flow).

---

## 8. Canonical DB and `_paths.py`

Every path in the ecosystem resolves from `implementations/python/pdb-sync/_paths.py` (zero hardcoding):

```
PDB_PATH (env) > PDB_DB (env) > <repo>/implementations/mcp-servers/pdb/lumen-pdb.db
```

- The DB creates itself on first use; it is gitignored (`*.db`).
- `m_rust_executor` and all helpers use `_paths.DB_PATH` — do not touch absolute paths in the code.
- The "memory" DB lives **inside the repo**: a `git clean`/re-clone loses it. To make it survive, export `PDB_PATH` to another location (e.g. `~/pdb-data/lumen-pdb.db`).

---

## 9. Troubleshooting

| Symptom | Cause | Solution |
|---------|-------|----------|
| Startup "hung" with no banner (background) | blocking `cargo build` because the DLL is missing | Build by hand (§2.2) and wait for it to finish |
| `/vm/execute` returns `ok:false` with `error:null` | bug prior to the fix (key-presence check) | `git pull` — fixed in the repo |
| `undefined variable: $1` on inline | bug prior to the fix (exec_code ignored args) | `git pull` — fixed in the repo |
| `^S` writes do not persist | bug prior to the fix (no `sqlite_path`) | `git pull` — fixed in the repo |
| `_audit_engine_write() got an unexpected keyword argument 'source'` | bug prior to the fix (narrow wrapper signature) | `git pull` — fixed in the repo |
| `401 HMAC auth failed` on edge sync | missing/mismatched `DDP_HMAC_KEY` with the worker | Configure the shared secret (§6) |
| `SyntaxWarning: invalid escape sequence '\$'` | pre-existing docstrings | Harmless — do not touch |
| `{ok:false, error:"..."}` on `/vm/execute` | real M engine error (gas, syntax, undefined var) | Read the `error` field of the response |

---

## 10. History of relevant fixes

| Commit | What it fixed |
|--------|-------------|
| (2026-09-14) | **SQL-direct** `_collect`/`_push` in `vm_api` (no MVM per node) + `ThreadingHTTPServer` + `_WRITE_LOCK` — pulls ~850× faster |
| (2026-08-18) | `/vm/execute` with the Rust backend: `ok` always false, hidden error, args ignored on inline, writes without persistence, audit wrapper incompatible with `execute_sqlite(source=...)`, `variables` dropped in `execute_sqlite`'s direct mode |
| (2026-08-17) | Removed all hardcoded `C:\Users\<user>\...` paths from the ecosystem → canonical `_paths.py` |
|  | Angi→KANBAN sync silently dead (`_LenteConn` broke `row_factory`) |

---

## 11. Agents with an LLM inside the MVM (`$DEVICE("llm:call", ...)` / Smith)

**The MVM has a native LLM.** It only needs the key in the process environment:

| Provider | Env var | Endpoint |
|----------|---------|----------|
| `deepseek` (default) | `DEEPSEEK_API_KEY` | `api.deepseek.com/v1/chat/completions` |
| `openrouter` | `OPENROUTER_API_KEY` | `openrouter.ai/api/v1/chat/completions` |
| `lingyi`/`zai`/`yi`/`01ai` | `LINGYI_API_KEY` | `api.lingyiwanwu.com` |
| `anthropic` | `ANTHROPIC_AUTH_TOKEN` | `api.z.ai/api/anthropic` |

**M contract** (verified 2026-08-18 with deepseek-v4-flash):

```m
; llamada síncrona — el VM hace fork + yield + resume automáticamente
S r=$DEVICE("llm:call", prompt, system, provider, model)
; defaults: provider="deepseek", model="deepseek-v4-flash"

; fork explícito (async) → id, luego await:
S id=$DEVICE("llm:fork", prompt, system, "deepseek", "deepseek-v4-flash")
S resp=$DEVICE("llm:await", id)

; encadenar: llm:chain(parent_id, prompt, system, provider, model)
; esperar varios: llm:all("id1,id2")   ·  cancelar: llm:cancel(id)
```

**Smith — multi-agent orchestration** (fork per domain + synthesis):

```m
S r=$DEVICE("smith:orchestrate", "mensaje", "fisica,poesia")
```

Each domain is a fork with its own identity configurable in the PDB:
`^PERSONALITY("<domain>","identity"|"provider"|"model")` — if it is not defined,
`identity` defaults to "You are an expert advisor in <domain>..." and
provider/model = deepseek / deepseek-v4-flash. The final result is a
**synthesis** of all the answers (verified: 2 forks + synthesis in ~19s).

**Verified curl examples** (with `DEEPSEEK_API_KEY` in the server environment):

```bash
curl -s -X POST localhost:8081/vm/execute -H "Content-Type: application/json" \
  -d '{"script": "S r=$DEVICE(\"llm:call\",\"Presentate en 1 frase\",\"Eres un agente LUMEN\") W r"}'

curl -s -X POST localhost:8081/vm/execute -H "Content-Type: application/json" \
  -d '{"script": "S r=$DEVICE(\"smith:orchestrate\",\"Que es la entropia?\",\"fisica,poesia\") W r"}'
```

### ⚠️ Pitfalls discovered in practice (Windows)

1. **Background processes do not inherit `export`**: when launching vm_api in the
   background (nohup/&/process manager), the child shell does not see the session's
   `export`s → `401 Authentication Fails (auth header format should be Bearer sk-...)`.
   Pass the key **literally in the command**: `DEEPSEEK_API_KEY=sk-... python vm_api.py`.
2. **DLL locked on Windows**: if the server is running, `cargo build` fails
   with `Acceso denegado (os error 5)` (Access denied) because `lumen_mlight.dll` is loaded.
   Stop the server → rebuild → relaunch.
3. **Stale DLL after Rust commits**: `ensure_built()` compares the mtimes of
   `src/*.rs` against the DLL; if the repo was updated, the backend degrades
   **silently** to the Python StackVM and `$DEVICE` returns `[UNKNOWN $DEVICE]`.
   Classic symptom: `ok:true` but `[UNKNOWN $DEVICE]`. Solution: rebuild.
4. **Reasoning models** (`deepseek-v4-flash`): they exhaust the budget on
   `reasoning_content` and leave `content` empty — the MVM already falls back
   automatically (`reasoning_content` + `max_tokens` 8192). For direct answers
   without reasoning, pass `"deepseek-chat"` as the model.
5. **Capturing the result**: `W $DEVICE(...)` writes to the output stream;
   use `S r=$DEVICE(...)` so the value stays on the stack and appears in
   the API's `result`.
6. **UTF-8 on Windows/git-bash**: `curl -d '{"script": ..., "args": ["¿...?"]}'`
   with accents or `¿` sends the body in the console codepage and the server
   fails with `'utf-8' codec can't decode byte 0xbf ... invalid start byte`
   (the `¿` is 0xC2 0xBF). Solution: write the JSON to a UTF-8 file and use
   `curl --data-binary @archivo.json`.

### Complete example: creating your first agent (SHUTTLE)

The repo includes `implementations/python/pdb-sync/seed_agente_shuttle.py` — an
agent that is an expert in vintage electronics from space shuttles
(multidisciplinary: Shuttle avionics, Apollo AGC, TMR/PASS-BFS,
MIL-STD-1553, the history of MUMPS and its application to current systems):

```bash
# 1. sembrar identidad (^PERSONALITY) + rutina (^ROUTINE) en la PDB canónica
.venv/Scripts/python.exe implementations/python/pdb-sync/seed_agente_shuttle.py

# 2. invocarlo (server con DEEPSEEK_API_KEY en el entorno)
curl -s -X POST localhost:8081/vm/execute -H "Content-Type: application/json" \
  --data-binary @pregunta.json        # {"script": "SHUTTLE", "args": ["¿...?"]}

# 3. o vía Smith con su dominio (misma identidad)
#    {"script": "S r=$DEVICE(\"smith:orchestrate\",\"¿...?\",\"shuttle\") W r"}
```

**Pattern for creating your own agent**: write into the PDB
`^PERSONALITY("<domain>","identity"|"provider"|"model")` and an M routine in
`^ROUTINE("NAME",<line>)` whose **first line is the entry label**
(`NAME ; comment` — the Rust VM returns `unknown label` if it is missing) and that
calls the LLM with the question as `$1`:

```m
NOMBRE ; comentario
S ident=$G(^PERSONALITY("<dominio>","identity"))
S prov=$G(^PERSONALITY("<dominio>","provider"))
S mod=$G(^PERSONALITY("<dominio>","model"))
S r=$DEVICE("llm:call",$1,ident,prov,mod)
```

The identity is edited by re-running the seed (INSERT OR REPLACE); the routine
reads it from `^PERSONALITY` on every call — nothing needs recompiling.

### Autonomous birth: NACER (an agent that creates agents)

`implementations/python/pdb-sync/seed_agente_shuttle.py` also seeds **NACER** — the progenitor. With the
parent's identity (`^NACER("padre")`, default `shuttle`) as the system prompt,
the LLM picks the child's name+domain, designs its identity and writes it to the
PDB (^PERSONALITY + ^ROUTINE + lineage). The birth takes **two invocations**
(a single `llm:call` per invocation — see pitfalls):

```bash
# 1) concebir: el LLM elige NOMBRE||DOMINIO
curl -s -X POST localhost:8081/vm/execute -H "Content-Type: application/json" \
  --data-binary @parto1.json       # {"script": "NACER", "args": ["diseno"]}
# → CONCEBIDO APOLLO (dominio: ...) — ahora invoca NACER('identidad')

# 2) nacer: diseña la identidad y escribe al hijo
curl -s -X POST localhost:8081/vm/execute -H "Content-Type: application/json" \
  --data-binary @parto2.json       # {"script": "NACER", "args": ["identidad"]}
# → NACIDO APOLLO (dominio: ...) — linaje: 1
```

The newborn child is invoked as a routine (`{"script": "NAME", "args": [...]}`)
or via Smith (`smith:orchestrate` with its domain). Verified live on 2026-08-18:
SHUTTLE fathered **APOLLO-CORE** (an expert in critical software engineering
from the Apollo/Shuttle era + MUMPS) and it answered on its own.

### ⚠️ Birth pitfalls (verified in practice)

7. **Chained `I cond I cond`**: the MVM runtime did not parse them
   (`undefined variable: "x" I $F(...)`) — **fixed in the repo** (vm.rs
   `split_if` recognizes `I`/`IF`/`F`/`FOR`/`X`/`XECUTE` as a body boundary).
   Rebuild the DLL to pick up the fix.
8. **A routine with >1 sequential `$DEVICE("llm:call")` + yield** → resume
   **re-executes the routine from the beginning** (the effects are almost
   idempotent but counters/records get dirty). Rule: **one LLM call per
   routine invocation** — split the flow into phases (like NACER).
9. **GOTO/DO to interior labels** (`G DIS`) → `unknown label DIS`: phase
   dispatch with `I cond G label` does not work; use chained
   postconditionals (fixed in 7) or separate routines.
10. **Routine names with `_`** → `unknown label`: valid M identifiers
    are only letters, digits and `%`.
11. **Slow models in long phases**: deepseek-v4-flash with long system prompts
    can exceed the yield cap (120s→240s in `lumen_mlight.py`).
    For orchestration steps use an explicit `deepseek-chat`:
    `$DEVICE("llm:call",prompt,sys,"deepseek","deepseek-chat")`.

---

## See also

- [`EXTENSIBILIDAD-MVM.md`](../architecture/EXTENSIBILIDAD-MVM.md) — the MVM's HTTP device (F1) and phases F2/F3
- [`INDEX.md`](../INDEX.md) — documentation map
