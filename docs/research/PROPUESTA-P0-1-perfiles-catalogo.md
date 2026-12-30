# P0-1 — Catalogue profiles: proposal based on the real code

**Date:** 2026-10-19 · **Repo:** `lumen-protocol` @ `4eae8b09`
**Status:** proposal to decide. **No code written yet.**

[Español](PROPUESTA-P0-1-perfiles-catalogo_ES.md)

---

## Prior finding that changes the work

> **P0-1 is already implemented — in the `pdb` server, and only there.**
> The study said «0 occurrences of `LUMEN_MCP_PROFILE`» and it was true, but for the wrong reason:
> the variable is called **`LUMEN_PDB_PROFILE`** and the concept is called **«profile»**, not `PROFILE`.

What exists today in `pdb/pdb_tools.py`:

| Piece | What it does |
|---|---|
| `PROFILE_AGENT = "agente"` / `PROFILE_ADMIN = "admin"` | two profiles |
| `tools_for_profile(profile)` | filters the catalogue |
| `resolve_profile(argv)` | `--profile X` wins over `LUMEN_PDB_PROFILE`; **a typo falls to `agente` with a warning** |
| `_synthetic_schema()` | generates a minimal `inputSchema` for handlers without schema (admin) |
| `_EXPOSED_NAMES` in `server.py` | when calling a non-exposed tool: *«it exists but is not in the 'agente' profile»* instead of «Unknown tool» |
| `test_pdb_catalog_allowlist.py` | **its own allowlist tests** |

**This does not have to be invented: it has to be replicated.** The pattern is proven and has tests.
Copying it to `thinking` is moving 60 lines, not designing a system.

---

## The real map: where `tools/list` is served

Five places in the code. **But on this machine only one is active** (verified 2026-10-19):

| Server | File | Line | Filter status | Active here? |
|---|---|---|---|---|
| **pdb** | `pdb/server.py` | 32 | ✅ **already filters** (`EXPOSED`) | ✅ yes |
| **thinking** | `thinking/server.py` | 4237 | ❌ full `TOOLS` — **82 tools, 74 % of the cost** | ✅ **yes (stdio)** |
| **filesystem** | `filesystem/server.py` | 59 | ❌ `shared_tools.TOOLS` (13) | — |
| **web** | `web/server.py` | 581 | ❌ `TOOLS` (2) | — |
| shm (native) | `shm_native_server.py` | 207 | ❌ serves without filter | ❌ **NO** |
| shm (bridge) | `shm_bridge_plugin.py` | 174 | ❌ `tools/list` forwarded as is | ❌ **NO** |

### ⚠️ CORRECTION (2026-10-19, after measuring live)

**This document said before:** *"on this PC the tools arrive through the SHM plugin; filtering only
`server.py` changes nothing"*. **It is FALSE.** Verified with `psutil` on the live processes:

```
8040  19:44:48  .../mcp-servers/thinking/server.py     ← el que sirve las tools
3520  19:44:48  .../mcp-servers/thinking/server.py     ← hijo del anterior
```

- **All the thinking processes run `server.py`**, none `server_shm.py`.
- The plugin (`lumen-shm-bridge`) **declares** `_THINKING_SHM = .../thinking/server_shm.py`, but the
  resulting process is `server.py`: **the SHM attempt falls back to stdio**.
- Practical consequence: **on this machine SHM is not active for thinking.** The tools arrive over stdio.

**What it implies for P0-1:**

1. **The critical step is `thinking/server.py`** (line 4237), not the SHM ones. That **simplifies** the
   work.
2. The SHM ones still have to be touched **for other machines** where they do start — but **they do not
   block here**.
3. The same correction applies to `shm_bridge_plugin.py`: it is code to maintain, not the active path.

**Method lesson:** I took for granted that the SHM plugin was active because it was installed. Installed ≠
on the path. It is checked with `psutil` on the live processes, not by reading the config.

---

## Correction to the study's thesis (measured, not opined)

The `02` and the `04` conclude: *"filesystem and web duplicate native ones, verdict: remove from the agent's
context"*.

**Measured on this machine, that is false.**

| | LUMEN filesystem | Hermes native |
|---|---|---|
| `read_file` p50 | **0.31 ms** | — |
| `search_files` p50 | **0.28 ms** | — |
| `disk_usage`, `file_info`, `find_duplicates`, `stream_read` | **exist** | **do not exist** |

And `lumen_web`:

| | LUMEN web | Hermes native |
|---|---|---|
| `web_search` | chain **DDG (no key) → Tavily** | managed provider |
| Marginal cost | **0 on the DDG path** | per call |

**Both arguments of the study fall:**

1. *"They duplicate with fewer capabilities"* → filesystem contributes **4 tools we do not have** and is
   **faster** (0.31 ms). It is not a duplicate: it is a different path.
2. *"They contribute nothing to the agent"* → the agent **of the Asus** used them, in a clean install.
   **Correction (2026-10-19):** I said that *"on this machine the native `read_file`/`web_search` are already
   LUMEN via SHM, and the study contradicts itself"*. **That was false** — verified that SHM is not active
   here and the tools arrive over stdio. The study **does not contradict itself**; it simply measured
   another installation. What does still stand is point 1: filesystem contributes 4 tools Hermes does not
   have and is faster.

> **Conclusion:** `filesystem` and `web` **stay in the `agent` profile**. What is left over is not the
> server, it is **the 13 filesystem tools that partially overlap** — and that is another conversation (P2).

---

## Where the real saving is: `thinking`

Of the 14,138-token catalogue, thinking is **10,513 (74.3 %)**. Breakdown by family:

| family | n | tokens~ | real use? |
|---|---|---|---|
| `thought_*` | 7 | 1,042 | ❌ |
| `model_*` | 6 | 916 | ❌ |
| `pdb_*` (namespaces) | 10 | 787 | ❌ duplicate `pdb_get/set` |
| `pattern_*` | 4 | 777 | ❌ |
| `task_*` | 7 | 739 | ⚠️ kanban |
| `objective_*` | 7 | 636 | ❌ |
| `work_*` | 4 | 628 | ✅ **yes** |
| `wiki_*` | 5 | 542 | ❌ |
| `sequential_thinking` | 1 | 522 | ❌ |
| `agent_*` | 2 | 293 | ✅ **yes** (promote) |
| `assume` | 1 | 232 | ✅ **yes** |
| `decision_log` | 2 | 391 | ✅ **yes** |
| rest (context, state, session, check, checklist, search, niche…) | 24 | ~2,100 | mixed |

---

## Concrete proposal

### `agent` profile — verified allowlist

**Rule: what is included is what (a) the study measured is used, or (b) contributes something we do not have
by another path.**

#### In `thinking` — 17 tools · 2,531 tokens *(measured, not estimated)*

| # | tool | why it enters |
|---|---|---|
| 1 | `agent_message` | **most useful and least visible primitive** (the study promotes it) |
| 2 | `agent_inbox` | same |
| 3 | `assume` | leave evidence |
| 4 | `decision_log` | leave evidence |
| 5 | `work_start` | open work |
| 6 | `work_done` | close work |
| 7 | `work_log` | see work |
| 8 | `state_snapshot` | diagnosis |
| 9 | `session_init` | session start (LUMEN contract) |
| 10 | `checklist` | turn tasks |
| 11-17 | `task_list`, `task_create`, `task_move`, `task_search`, `task_delete`, `task_link`, `task_link_url` | **kanban: complete family** (7, daily use) |

> **The 4 `pdb_*` (get/has/set/vec_search) are NOT here**: they live in the `pdb` server, which already has
> them exposed with its own profile. Putting them in thinking's whitelist is an error — they do not exist
> in its `TOOLS`.

**72 of the 89 thinking handlers remain outside the agent catalogue**, all invocable by name.

#### In `filesystem` and `web` — they are left COMPLETE

13 + 2 tools. **They are not a duplicate: they are another path.** `read_file` 0.31 ms, `search_files`
0.28 ms, and 4 tools Hermes does not have (`disk_usage`, `file_info`, `find_duplicates`, `stream_read`).
`web_search` is chain **DDG without key → Tavily**: marginal cost 0 on the DDG path.

### Decision taken: `task_*` IN (2026-10-19)

`task_*` are **7 tools / 739 tokens**. They stay in the `agent` profile. Reason: with **256 tasks and 14
niches in real use**, the kanban is not a tool to use "some day" — it is daily work. 739 tokens (~5 % of the
catalogue) against having to go looking for the tool every time a task appears does not compensate the
saving.

**The complete family is included, not half.** Half a family breaks the flow: you create the task and you
cannot move it. All 7 or none.

### The rest goes to `operator`

`thought_*`, `model_*`, `pattern_*`, `objective_*`, `wiki_*`, `niche_*`, `task_*`, `context_*`,
`file_*`, `pdb_ns_*`, `sequential_thinking`, `thought_to_plan`… — **they still exist and are invocable by
name**, they just stop being loaded in the prompt.

### Estimated saving *(figures verified against the code)*

| | today | proposal |
|---|---|---|
| **thinking** | 82 tools · 10,513 tok | **17 tools · 2,531 tok** |
| filesystem | 13 · 1,904 | **13 · 1,904** (they stay) |
| web | 2 · 333 | **2 · 333** |
| pdb | 20 · 1,388 | 20 · 1,388 |
| **TOTAL** | **117 · 14,138** | **52 · ~6,156** |

**−7,982 tokens per turn (−56 %)**, without losing any capability: the 72 thinking handlers that leave the
catalogue still exist and are invocable by name.

---

## Execution plan (5 steps, each verifiable)

| # | step | verification |
|---|---|---|
| 1 | Extract `tools_for_profile` + `resolve_profile` from `pdb_tools.py` to a shared module | pdb tests stay green |
| 2 | **Apply it in `thinking/server.py` with a whitelist of 17** | `censo_stdio.py` → thinking ≤ 17 tools |
| 3 | Apply it also in `shm_native_server.py` / `shm_bridge_plugin.py` **for the machines where SHM does start** | the tool scan drops there too |
| 4 | Add `test_thinking_catalog_allowlist.py` copying the pdb one | green test |
| 5 | `LUMEN_MCP_PROFILE` (generic) with fallback to `LUMEN_PDB_PROFILE` | typo → falls to `agent` with a warning |

**Correction (2026-10-19):** this document said *"step 3 is the only one that changes anything on this
machine"*. **False.** Verified with `psutil`: on this PC **all** the thinking processes run `server.py`
(stdio); SHM is not active. **The step that changes something here is 2.** 3 is still needed for
portability, not as a local unlock.

---

## What I do NOT propose

- **Not** filtering `filesystem` nor `web`: they contribute and are faster. Measured decision, not opinion.
- **Not** deleting handlers: the **catalogue** is pruned, not the server.
- **Not** touching `work_start` (P0-4) in the same batch: one entry = one defect.
- **Not** changing names: it breaks the clients' contract.

---

## Decision closed (2026-10-19)

**`agent` profile = 52 tools · ~6,156 tokens · −7,982 tokens per turn (−56 %).**

- **thinking**: 82 → **17 tools** (2,531 tok). Verified against the real `TOOLS`: `task_update` does not
  exist (it is `task_link`), and the 4 `pdb_*` are NOT in thinking — they live in the `pdb` server.
- **filesystem (13) and web (2) complete** inside: they contribute and are faster (0.31 ms / DDG without
  key).
- **`task_*` inside**: daily use, 256 live tasks. Complete family, not half.
- The rest, to `operator`, **without deleting anything**: 72 handlers still invocable by name.

**Next step:** execute the 5-step plan, starting with **2** (`thinking/server.py`) — it is the one that
changes something on this machine, because the tools arrive over stdio (verified 2026-10-19). 3 (SHM) is
portability for other machines, not a local unlock.

---

## Errata corrected in this document (2026-10-19)

| It claimed | Measured reality |
|---|---|
| "on this PC the tools arrive through the SHM plugin" | **False.** All thinking processes run `server.py` (stdio). The plugin declares `server_shm.py` but falls back to stdio |
| "filtering only `server.py` changes nothing" | **False.** It is exactly what changes something |
| "step 3 (SHM) is the only one that changes something here" | **False.** Step 2 is the one that changes something here |
| "the study contradicts itself: it criticises duplication while running on it" | **False.** The study measured another installation; it does not contradict itself. The argument of the 4 unique tools still stands |

**Cause of the four:** I took for granted that the SHM plugin was on the path because it was **installed**.
Installed ≠ active. It is checked with `psutil` on live processes, not by reading config.
