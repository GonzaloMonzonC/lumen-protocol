# P0-2 — Per-tool telemetry: design and plan

**Date:** 2026-10-19 · **Repo:** `lumen-protocol` @ `a29a964c`
**Status:** design (19-oct). **Implemented and tested afterwards** — see `P0-2-RESULTADO.md` (14/14 checks). _(Updated 2026-12-17: this line said «No code yet».)_
**Origin:** review of the chain (`REVISION-cadena-decisiones.md`) — Astrid: *"without telemetry, pruning is an
act of faith"*.

[Español](DISENO-P0-2-telemetria_ES.md)

---

## The requirement, in one line

> To know **which tool is used, how many times, how long it takes and how many times it fails** — and that it
> survives a restart.

## The acceptance criterion (fixed before coding)

From the original `05`, which still holds:

> *"Counter `{tool: {calls, errors, p50_ms}`, persisted next to the state, exposed in `server_stats`.
> After 10 calls, `server_stats` shows the breakdown; **it survives a restart**."*

---

## Current state (measured, not assumed)

| Server | What it has today | Persists | Useful for pruning |
|---|---|---|---|
| **thinking** | `_global_tool_calls` (a single counter), `_tool_recent` (last 12, **in RAM**) | ❌ only the global one | ❌ |
| **filesystem** | `_tool_usage: {tool: count}` + `server_stats` | ❌ RAM, lost on restart | ⚠️ partial |
| **pdb** | nothing | — | ❌ |
| **web** | nothing | — | ❌ |

**Conclusion:** today **there is no way of knowing** whether `pattern_record` has ever been used in
production. Tomorrow's pruning would be blind — exactly what Astrid pointed out.

---

## Where it is instrumented

### The single point in `thinking/server.py`

There is **a single** place where any tool is executed (line ~4263, `tools/call` method):

```python
handler = HANDLERS.get(tool_name)
if handler:
    try:
        result = handler(tool_args)
        send(...)
    except Exception as e:
        send({"error": ...})
```

**It is the right place:** it covers all the tools without touching 89 handlers.

### The structure

```python
_tool_stats: dict[str, dict] = {}
# {
#   "task_list": {"calls": 42, "errors": 0, "times_ms": [0.31, 0.28, ...]},
# }
```

**p50** is computed over the list of times. To avoid growing without limit: **sliding window of 200 samples**
per tool (deque). With 200 samples the p50 is already stable and the memory is bounded.

### The instrument

```python
def _record_tool(tool: str, ms: float, ok: bool) -> None:
    st = _tool_stats.setdefault(tool, {"calls": 0, "errors": 0, "times_ms": deque(maxlen=200)})
    st["calls"] += 1
    if not ok:
        st["errors"] += 1
    st["times_ms"].append(ms)
```

Wrapping the existing handler:

```python
t0 = time.perf_counter()
try:
    result = handler(tool_args)
    _record_tool(tool_name, (time.perf_counter()-t0)*1000, True)
except Exception:
    _record_tool(tool_name, (time.perf_counter()-t0)*1000, False)
    raise
```

**3 lines of instrumentation per server.** Nothing else.

---

## Persistence (here is the real work)

### Do not use `_auto_save()` for this

`_auto_save()` serialises **the whole state** (18 KB) and already costs **34 ms on the PC** and **127 ms on the
Asus** (D4 of the study). Putting telemetry in there **worsens the defect we are measuring**.

### Design: its own file, lazy dump

```
LUMEN_STATE_DIR/tool_stats.json      (default %LOCALAPPDATA%/lumen/thinking)
```

| Rule | Why |
|---|---|
| Dump **every 50 calls or 60 s**, whichever comes first | With 1 dump every 50 calls, the amortised cost is negligible |
| Dump **also on close** (SIGTERM/atexit) | So as not to lose the session |
| **Atomic** write (`tmp` unique per `pid+uuid` + rename) | It is bug P1-5: two processes competing for the same `.tmp` → silent EACCES |
| Outside the repo tree | P1-5: today there are 35 `.thinking*` files polluting `git status` |

**This solves P1-5 along the way**, at least for the new file. It does not fix the existing
`.thinking_state.*` (that is its own entry), but **it does not add one more to the problem**.

---

## Exposure

`server_stats` today returns server metrics. This is added to it:

```json
{
  "tool_stats": {
    "task_list":  {"calls": 42, "errors": 0, "p50_ms": 0.31},
    "work_start": {"calls": 17, "errors": 0, "p50_ms": 34.2},
    "pattern_record": {"calls": 0, "errors": 0, "p50_ms": null}
  },
  "tool_stats_since": "2026-10-19T18:20:00Z"
}
```

**`p50_ms: null` for tools never called** — the distinction matters: *"never used"* ≠ *"used and fast"*.

---

## Coverage per server (realistic scope)

| Server | Phase | Effort | Why |
|---|---|---|---|
| **thinking** | **1 (now)** | low — 1 instrumentation point + 1 file | 82 tools, 74 % of the catalogue. That is where the decision is |
| **filesystem** | 2 | low — it already has `_tool_usage`, only persisting and adding ms is missing | 13 tools |
| **pdb** | 2 | low — same pattern | 20 tools, but the server already has a profile |
| **web** | 3 | trivial | 2 tools; there is no decision to take |

**Phase 1 alone answers the question that blocks P0-1:** which of the 82 thinking tools are used?
The other phases block nothing.

---

## Execution plan

| # | step | verification |
|---|---|---|
| 1 | `_tool_stats` + `_record_tool` + instrument the dispatch | 10 calls → `server_stats` shows the breakdown |
| 2 | Persistence in `LUMEN_STATE_DIR` (atomic, outside the repo) | restart → the counters remain |
| 3 | Dump by threshold (50 calls / 60 s) + `atexit` | `work_start` does not degrade (measure before/after) |
| 4 | `server_stats` exposes `tool_stats` | format above |
| 5 | Test: `test_tool_telemetry.py` | 0 calls ≠ p50 null; restart preserves it |

**Closure criterion:** after a real work session, `server_stats` answers *"has `pattern_record` been used?"* with
a number, not with an intuition.

---

## What this entry does NOT do

- **Does not** decide what to prune. It only measures. Pruning is P0-1, and comes **after**.
- **Does not** reconcile the 5 agent figures. That is another entry (and another ontology).
- **Does not** fix the 35 existing `.thinking*` files. It only does not add one more.
- **Does not** touch `_auto_save()` nor the 100 budget (P0-4 and D3).

---

## Main risk and mitigation

**Risk:** that the instrumentation degrades `work_start` (which is already at 34 ms / 127 ms) and we end up
measuring a slower system for measuring it.

**Mitigation:** the dump **does not** go on the call path. `_record_tool` only touches a `dict` in memory
(~µs). The dump to disk happens every 50 calls, outside the handler. **Measure before and after with
`bench_handlers.py` and publish the delta** — if `work_start` goes up, the design is wrong.
