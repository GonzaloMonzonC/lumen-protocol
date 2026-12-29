# Proposal — the MVM as an agentic host (stack family)

**Date:** 2026-10-19 · **Repo:** `lumen-protocol` @ `d0245c85`
**Status:** proposal for decision. **Nothing implemented.**
**Re-verified 2026-12-29:** still nothing implemented — `server.py`/`server_native.py`
remain stdio (no `HTTPServer`), `mcp:call` is still HTTP (`mcp_http_request()`),
there is no `^TOOLS_AGENTE` nor `^FAMILIA`, and `%AGENTE.m` is still in
`build-iso-i686/` (in `.gitignore`, outside OSS).

[Español](PROPUESTA-MVM-host-agentico_ES.md)

---

## The question

That the MVM stop being "an engine that runs M" and become **an agentic host like Hermes**: a place where
an agent thinks, calls tools, remembers and leaves a trace — but running natively, sovereign and with replay.

---

## Finding that changes the proposal: **almost everything is built**

Before designing anything, a real inventory of `host.rs` (verified, not assumed):

### Cognitive devices that ALREADY exist

| device | what it does | status |
|---|---|---|
| `llm:call` | model call per provider | ✅ |
| `llm:tools` | **tool-calling** (OpenAI format, returns full JSON) | ✅ DISENO-4 |
| `mcp:list` / `mcp:ping` / `mcp:tools` / `mcp:call` | **native MCP client**, JSON-RPC 2.0, registry in `^SYS("MCP",…)` with url/type/HMAC | ✅ 2026-09-09 |
| `rag:query` / `rag:stats` | semantic retrieval | ✅ |
| `search:text` / `search:web` | search | ✅ |
| `ddp:agent` / `ddp:push` / `ddp:pull` / `ddp:health` | federation between nodes | ✅ |
| `tool:list` / `tool:describe` | tool catalogue (`^TOOLS`, `^NS`, or `r:RTN`) | ✅ |
| `user:ask` | ask the human | ✅ |
| `familia:accion` | actions between agents? | ⚠️ to verify |
| `sys:*`, `http:*`, `json:*`, `hw:*`, `audio:*`, `cam:*` | system, network, utilities | ✅ |
| `set:`, `kill:`, `ssh:`, `tcp:`, `img:` | assorted | ✅ |

### What an agent ALREADY does today in the MVM

`%AGENTE.m` (outside OSS, in `build-iso-i686/`) implements the full loop:
`catalogue → llm:tools → execute calls → return to the LLM → repeat until MX`.

> **Uncomfortable but useful conclusion: the MVM already is an agentic host.** It does not lack an engine. It
> lacks **the cognitive tools** (memory, decisions, kanban) and **the family** (identity, trace, replay).

---

## The real blocker of step 1 (verified)

It seemed the MVM could plug in the 117 tools today. **Not exactly, and it must be said before promising it.**

`mcp:call` uses `mcp_http_request()` → **HTTP transport**. The four MCP servers of the stack are **stdio**
(`read_message`/`write_message` over stdin/stdout). **They do not talk to each other.**

What does exist:
- `thinking/server.py:4841` has a `do_POST` — **but it is the dashboard's** (`/kanban/move`, `/metrics`,
  `/health`), **not a JSON-RPC MCP endpoint**.
- `server_native.py` and `server_shm.py` exist per server — **SHM, not HTTP**.
- The MVM **does have** full `http:post`, so **it** can make the request. What is missing is **who receives
  it**.

### So the real step 1 is twofold

| 1a | Expose `pdb` and `thinking` over **HTTP JSON-RPC** (a `do_POST` that receives `tools/call`) | ~1 file per server |
| 1b | Register in `^SYS("MCP",…,"url","http")` and test `mcp:call` from an M routine | configuration |

**Without 1a, 1b cannot work.** It is still cheap, but **it is not "configuration and half an hour"** — it is
a new HTTP endpoint in each server. I correct my own estimate.

Note: `poli_server.py` is already HTTP (`:8082`), so **there is a precedent in the repo** of an MCP server
over HTTP. That pattern can be copied instead of invented.

`^TOOLS` has **10 node utilities** (`%SS`, `%GD`, `%WIFI`, `%NM`, `%CRON`, `%AG`, `sys:ps`, `sys:mvm`,
`audio:info`, `cam:list`). **None is cognitive**: no reading memory, no recording a decision, no kanban, no
talking to another session.

**But** `^TOOLS(name,"kind")` accepts **`"mcp:server/tool"`**. That is:

> **An MVM tool can be, literally, a tool of an MCP server.**

And `mcp:call` exists. Therefore **the MVM can use TODAY the 117 Hermes tools** by registering the servers in
`^SYS("MCP",…)` and putting them in `^TOOLS` with `kind = "mcp:pdb/pdb_get"`.

**That changes where the proposal sits.** Thinking and pdb do not have to be ported to M. They have to be
**plugged in**.

---

## The catalogue: 10 node utilities, none cognitive

`^TOOLS` has **10 entries** (`%SS`, `%GD`, `%WIFI`, `%NM`, `%CRON`, `%AG`, `sys:ps`, `sys:mvm`,
`audio:info`, `cam:list`). **None is cognitive**: no reading memory, no recording a decision, no kanban, no
talking to another session. They are `htop`, `iwconfig`, `crontab -l`.

**But** `^TOOLS(name,"kind")` accepts **`"mcp:server/tool"`** (comment in `host.rs:1932`). That is: an MVM
tool can be **literally** a tool of an MCP server. That is the bridge, and it is the reason this proposal is
viable once the transport is (see blocker above).

---

## Proposed architecture: 3 layers

```
┌─────────────────────────────────────────────────────────┐
│ LAYER 3 · Family (identity and trace)                   │
│   agente_id, lineage, certificate, replay               │  ← NEW
├─────────────────────────────────────────────────────────┤
│ LAYER 2 · Cognitive catalogue (^TOOLS_AGENTE)           │
│   kind = "m:…" | "mcp:server/tool" | "d:device:action"  │  ← ALREADY SUPPORTED
├─────────────────────────────────────────────────────────┤
│ LAYER 1 · Engine (what already exists)                  │
│   %AGENTE.m + llm:tools + mcp:call + rag + ddp          │  ✅ EXISTS
└─────────────────────────────────────────────────────────┘
```

**The work is at the top, not the bottom.** Layer 1 is done; layer 2 is configuration; layer 3 is the only
new thing.

---

## Layer 2 — the agentic catalogue (what is proposed)

A `^TOOLS_AGENTE` that mixes the three sources, **with the P0-1 criterion**: few, the ones that are used.

| # | tool | kind | why |
|---|---|---|---|
| 1 | `memoria_get` | `mcp:pdb/pdb_get` | read state |
| 2 | `memoria_has` | `mcp:pdb/pdb_has` | check |
| 3 | `memoria_set` | `mcp:pdb/pdb_set` | write state |
| 4 | `memoria_buscar` | `mcp:pdb/pdb_vec_search` | semantic retrieval |
| 5 | `decidir` | `mcp:thinking/decision_log` | record it |
| 6 | `suponer` | `mcp:thinking/assume` | explicit assumptions |
| 7 | `trabajo_abrir` | `mcp:thinking/work_start` | open work |
| 8 | `trabajo_cerrar` | `mcp:thinking/work_done` | close |
| 9 | `trabajo_ver` | `mcp:thinking/work_log` | see |
| 10 | `senal` | `mcp:thinking/state_snapshot` | diagnostics |
| 11 | `par` | `mcp:thinking/agent_message` | talk to another agent |
| 12 | `buzon` | `mcp:thinking/agent_inbox` | receive |
| 13 | `nodo_estado` | `m:%SS` | system (native, faster) |
| 14 | `nodo_globals` | `m:%GD` | globals |
| 15 | `web` | `d:search:web` | search (native device) |
| 16 | `rag` | `d:rag:query` | local semantic memory |
| 17 | `humano` | `d:user:ask` | ask |

**17 tools, same figure as P0-1.** Coherence: the Hermes agent and the MVM agent see **the same conceptual
catalogue** — some over MCP directly, others via `mcp:call`.

> **Spanish names** (`decidir`, `suponer`, `par`) vs the technical MCP names. **To decide:** keep
> `decision_log` so the same prompt works in both hosts, or name in Spanish because the MVM is sovereign.
> **I recommend keeping the technical names**: a catalogue named the same in both hosts allows porting
> routines and prompts between them without translation.

---

## Layer 3 — the family (the only really new thing)

Here is the value and also the risk. **What "being family" means:**

### 3.1 Verifiable identity

```
^FAMILIA(<agente_id>,"clave_publica")   ; signs its certificates
^FAMILIA(<agente_id>,"linaje")          ; which agent it descends from
^FAMILIA(<agente_id>,"host")            ; "mvm:nodo-X" | "hermes:pc-desarrollo"
^FAMILIA(<agente_id>,"capacidades")     ; which tools it sees (the layer 2 catalogue)
```

A family agent **identifies itself and signs**. That is what we do not have today: my decisions are not
signed, and neither are `%AGENTE`'s.

### 3.2 Decision certificate (from study `15`)

Each decision leaves:
```
{ agente_id, entradas, versión_reglas, versión_modelo,
  respuestas_llm_cacheadas, digest_estado, gas_used, firma }
```

**Requirement the `19` marks as unresolved:** the **LLM cache contract** (key = prompt + model + version).
Without that there is no replay. **It is the real blocker of layer 3.**

### 3.3 Replay

`lumen replay <certificate>` re-runs and compares the digest. If it matches, the decision is proven.

**Depends on:** MVM determinism (exists), LLM cache (does not exist), decimal arithmetic (to verify).

---

## Execution plan by ROI

| # | step | cost | wins | blocked by |
|---|---|---|---|---|
| **1a** | **HTTP JSON-RPC endpoint** in `pdb` and `thinking` (`poli_server.py` pattern) | **low-medium** — 1 file per server | unblocks everything else | nothing |
| **1b** | Register in `^SYS("MCP",…)` + test `mcp:call` from M | low — config | **the MVM sees the cognitive tools** | 1a |
| **2** | `^TOOLS_AGENTE` with the 17 (layer 2) | low — data | pruned catalogue coherent with P0-1 | 1b |
| **3** | Bring `%AGENTE.m` to the OSS repo (today in `.gitignore`) | low | the loop stops being invisible | your decision (private IPs) |
| 4 | `^FAMILIA` with identity + signature | medium | identifiable agents | — |
| 5 | LLM cache contract | **high** | enables replay | new design |
| 6 | Replay + digest | high | the product of study `15` | step 5 |

**Step 1a is the key.** Without an HTTP endpoint there is no `mcp:call`, and without `mcp:call` the MVM sees
no cognitive tool. It is the only place where this proposal can die — and it is verified in an afternoon, not
in a month.

---

## What I do NOT propose (and why)

- **Do not reimplement thinking/pdb in M.** `mcp:call` already exists. Porting 117 tools to M would be
  months of work to end up with two implementations that diverge. (Exception: the 10 node ones, which are
  already native and must stay.)
- **Do not touch P0-1.** It stands: 117 → 52 in Hermes's prompt.
- **Do not start with replay.** It is the flashiest of study `15` and the most expensive. Without an LLM
  cache it does not exist, and the cache without identity is useless.
- **Do not put the whole MCP catalogue into `^TOOLS`.** It would repeat the mistake of the 117: the value is
  in the 17.

---

## Risks

| risk | probability | mitigation |
|---|---|---|
| **`mcp:call` is HTTP and the servers are stdio** | **CONFIRMED** — not a risk, it is the blocker | step 1a: HTTP endpoint. `poli_server.py` is the precedent |
| HMAC badly configured → silent 401 | medium | `mcp:ping` first (initialize), as the comment itself says |
| Determinism does not hold with a real LLM | high | that is exactly the reason for the cache contract (step 5) |
| Two catalogues diverge (`^TOOLS_AGENTE` vs MCP `agent`) | medium | generate both from a single source of truth |
| `%AGENTE.m` outside OSS = the finding is not reproducible by third parties | **high** | step 3: publish it or document it |

---

## What this document corrects from my own proposal

Two things I said and were not true, verified before committing:

1. **"`^TOOLS` is pruned by design, reinforces P0-1"** → False. They are 10 node utilities, none cognitive.
   They are not a precedent for anything. *(also corrected in `P0-1-vs-estudio-juego.md`)*
2. **"Step 1 is half an hour of configuration"** → False. `mcp:call` is HTTP and the servers are stdio: a
   new HTTP endpoint is needed. Still cheap, but **it is not configuration.**

---

## The decision I need

1. **Do we start with step 1a** (minimal HTTP JSON-RPC endpoint in `pdb`, copying `poli_server.py`)?
   It is the one that decides whether all this is real or theoretical — and today it is **unverified**.
2. **Spanish names or the technical MCP ones?** I recommend the technical ones, so the catalogue is the
   same in both hosts.
3. **Does `%AGENTE.m` get published in OSS?** Today it is in `.gitignore` next to the ISO workshop. Without
   it, "the MVM is an agentic host" cannot be verified by anyone from outside.

**None of this document is implemented. Step 1 does not require writing product code.**
