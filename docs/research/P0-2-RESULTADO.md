# P0-2 — Result: per-tool telemetry

**Date:** 2026-10-19 · **Repo:** `lumen-protocol` (`46602785`) + Hermes plugin
**Status:** implemented and tested (14/14 checks). **The real path on this machine is the plugin** (see §5).

[Español](P0-2-RESULTADO_ES.md)

---

## ⚠️ The most important thing in this document: there are THREE dispatch paths

Telemetry was implemented in `thinking/server.py`, tested (9/9) and **wrote nothing**. The
cause is structural and is worth having written down:

```
Hermes  →  plugin lumen-shm-bridge  →  conn.call_tool()  →  JSON-RPC "tools/call" por SHM
                                                                     ↓
                                                        ShmNativeServer.run()
                                                        (SU PROPIO dispatch)
                                                                     ↓
                                                        self.handlers[tool](*args)
```

| Path | Where the dispatch is | Active on this machine? |
|---|---|---|
| **stdio** | `thinking/server.py` → `handle_message()` | ❌ no (even if the processes are `server.py`) |
| **native SHM** | `shm_native_server.py` → `ShmNativeServer.run()` | ✅ **YES — it is the real one** |
| **plugin** | `plugins/lumen-shm-bridge/__init__.py` → `call_tool()` | ✅ **it is the waypoint of all calls** |

**Consequence:** the instrumentation of `thinking/server.py` is right for stdio installs,
but **on this machine it measures nothing**. The point that sees **all** the calls is the
plugin's `call_tool()`.

---

## What has been built

### 1. In `thinking/server.py` (stdio path, for portability)

| Piece | What it does |
|---|---|
| `_tool_stats` | `{tool: {calls, errors, times_ms}}` in memory |
| `_record_tool()` | +1 call, +1 error if it fails, time sample |
| `_maybe_flush_tool_stats()` | **Lazy** dump: every 50 calls or 60 s |
| `_load_tool_stats()` | Loads on startup → survives restart |
| `tool_server_stats()` | New tool: breakdown + list of **never used** |
| `_telemetry_wrap()` | Wraps handlers for the `ShmNativeServer` path |

### 2. In the Hermes plugin (the REAL path of this machine)

`plugins/lumen-shm-bridge/__init__.py` → `call_tool()` instrumented (10 lines) +
`_telemetry_record()` / `_telemetry_flush()` / `telemetry_report()`.

**Backup before touching** (the plugin is not a git repo): `__init__.py.bak-20261019-195820`.

**File:** `LUMEN_STATE_DIR/tool_stats.json` (default `%LOCALAPPDATA%/lumen/thinking/`) —
**outside the repo tree** (does not add another `.thinking*` to the P1-5 problem). Atomic
write with a `tmp` unique per `pid+uuid`. Key per server: `"thinking/assume"`,
`"filesystem/read_file"`.

---

## Acceptance criterion — 14/14

**stdio path (9):**
```
PASA   P0-2a telemetria registra llamadas
PASA   P0-2b p50 calculado
PASA   P0-2c tool nunca llamada NO tiene p50 (null != 0)
PASA   P0-2d toda tool con calls>0 tiene p50
PASA   P0-2e fichero escrito
PASA   P1-5  fichero FUERA del repo
PASA   P0-2f sobrevive a reinicio (recarga)
PASA   P0-2g cuenta errores
PASA   P0-2h server_stats tool registrada
```

**SHM/plugin path (5):**
```
PASA   SHM-1 el camino SHM registra llamadas
PASA   SHM-2 p50 presente
PASA   SHM-3 error por camino SHM cuenta
PASA   SHM-4 el wrapper no altera el resultado
PASA   SHM-5 volcado a disco
```

**Bug found and fixed in the plugin:** the merge with what was already dumped added the
whole `calls` on each dump → 55 calls appeared as 107. Now it carries a **delta** per key:
`55 + 40 = 95` (verified).

---

## Deployment state: pending Hermes restart

The plugin is loaded **inside the gateway process** (`slash_worker`). Python read
`__init__.py` when starting the session, so **the change on disk is not applied until
restart**.

| Step | Status |
|---|---|
| Code written and tested | ✅ |
| Backup of the original plugin | ✅ `__init__.py.bak-20261019-195820` |
| Backup of the original `server.py` | ✅ in git (`46602785`) |
| **Real data accumulating** | ❌ **need to restart gateway + UI** |

**After restarting**, verify:
```bash
ls -la "$LOCALAPPDATA/lumen/thinking/tool_stats.json"
```

---

## The measurement that corrected myself

My design warned: *"if `work_start` goes up, the design is wrong"*. I measured it, it went
up from 6.4 → 8.2 ms, and **I went looking for the cause**:

| Measurement | Result |
|---|---|
| `work_start` with telemetry | **8.32 ms** |
| `work_start` **with telemetry disabled** | **15.57 ms** |
| Cost of `_record_tool` | **0.7 µs** |

> The variation was from the environment (disk cache), not from the instrumentation.
> Disabling the telemetry gives a *worse* number. The "6.4 ms baseline" was from another
> cache.

**Lesson:** do not accept a 1.5 ms regression without isolating the variable.

---

## What this unlocks — and what it does NOT authorise

`server_stats()` / `telemetry_report()` answer *"has `pattern_record` been used?"* with a
number. **Pruning stops being an act of faith.** But **it does not authorise it**:

- One session gives **one** sample. Astrid asked for an inventory; Smith asked for a
  **task graph**.
- `pattern_record` unused today does not mean useless: the flow that justifies it has not
  been tested yet.
- **Days of real use have to accumulate** before deciding.

---

## Pending

| Pending | Why |
|---|---|
| **Restart Hermes** (gateway + UI) | the only step to start accumulating |
| filesystem / pdb / web | the plugin already covers them by instrumenting `call_tool()` (key per server) |
| Fix the 35 `.thinking*` files | P1-5 of its own; this work does not add one more |
| Decide if the plugin moves to a git repo | today it lives in `AppData/` without version control |

---

## Residual risk

**The state is lost if the process dies without a dump** (kill -9). Mitigation: dump every
50 calls or 60 s. Maximum loss: 49 calls. **Acceptable** for deciding what to prune, not for
billing.

**Several processes write the same file** (several `slash_worker`, MCP servers). The dump
does a *merge* with what is already on disk and carries a delta per key, but **there is no
lock between processes**: two simultaneous dumps can lose one's delta. With dumps every 60 s
and atomic write (`os.replace`), the impact is one lost sample, not corruption. If
exactness is wanted, the next step is a file lock.

**The plugin is not in git.** Any change there is lost if Hermes is reinstalled. The backup
`__init__.py.bak-20261019-195820` is next to it, but **it is worth taking it to a repo**.
