# Study — Shared kanban between LUMEN nodes and Hermes (single point of truth)

**Date:** 2026-10-19 · **Status:** prior study, no code
**Gonzalo's idea:** *"connect LUMEN sessions with the kanban/tasks/projects of cadences.app so that there would
be a final shared point between LUMEN nodes and Hermes nodes via MCP"*

[Español](ESTUDIO-kanban-compartido-nodos_ES.md)

---

## The finding that orders the problem: **there are already THREE kanbans**

Before designing anything, the real inventory:

| # | Kanban | Where it lives | Who writes it | Rows today |
|---|---|---|---|---|
| **A** | **PDB `^KANBAN`** | `~/pdb-data/lumen-pdb.db` (local SQLite) | MCP thinking (`task_*`), Poli, M agents | **4,330** |
| **B** | **`tasks` (D1 ProjectOS)** | Cloudflare D1 `projectos-db` | cadences.app (UI), API | ? (production) |
| **C** | **`synapse_tasks` (D1)** | same D1, `0097_synapse_studio.sql` | Synapse Studio | ? |

**And they do not talk to each other.** Hermes/Poli's is A; the web's is B. They are **two
different truths of the same concept**, each with its own schema.

### Why this matters more than the transport

The natural question would be *"how do I connect A with B over MCP?"*. But the real problem
is earlier:

> **`^KANBAN` and `tasks` share neither identifiers nor state semantics.**

| | `^KANBAN` (PDB) | `tasks` (D1) |
|---|---|---|
| ID | `task_257` (sequential, regenerable) | `id TEXT PRIMARY KEY` (uuid) |
| State | kanban columns: `backlog/in progress/review/done` | `pending/in_progress/completed/cancelled/blocked` |
| Project | `niche_id` (14 niches, some "Test") | `projectId` + `customerId` |
| Priority | `critical/high/medium/low` | `0/1/2/3` numeric |
| Hierarchy | flat + niches | tasks + sub-tasks (`checklist` JSON) |

**Mapping this afterwards is impossible without loss.** If they are synchronised without a
common identifier, each sync creates duplicates — and we have already seen what happens
with that (`task_230` inflated the kanban from 709 to 232 because of failed writes).

---

## The three possible architectures

### Option A — Hub-and-spoke: **cadences.app as single truth** (recommended)

```
   Hermes (PC)  ──┐
   Hermes (Asus)──┤
   Poli          ─┼── MCP ──►  cadences.app /api/kanban  ──►  D1 (verdad única)
   Zalo          ─┤                    │
   Agentes M     ─┘                    └──►  UI web
```

**How:** an **MCP server** (`lumen-kanban-mcp`) that exposes the kanban operations and
talks to the cadences.app API. All nodes use *that* MCP. The local PDB stops having its
own `^KANBAN`: it becomes a **read cache** or disappears.

| ✅ In favour | ❌ Against |
|---|---|
| **A single point of truth** — it is literally what you ask for | Requires network; offline does not work |
| The web UI is one more client, not a special case | Latency (~100-300 ms per op) |
| No conflicts: D1 serialises | The 4,330 `^KANBAN` records have to be migrated |
| M agents use it via `mcp:call` (already exists) | cadences.app becomes a critical dependency |

### Option B — PDB as single truth, the web as client

```
   cadences.app UI ──► pdb-edge ──► D1 edge ──► DDP ──► PDB local
   Hermes/Poli ──────► PDB local (directo, 0,14 ms)
```

**How:** DDP already exists (`^COLAB`, pdb-edge). The kanban lives in PDB and the web reads
via edge.

| ✅ In favour | ❌ Against |
|---|---|
| Agents read at **0.14 ms** (local) | The web depends on a node being online |
| Works offline on the node | DDP is unidirectional in practice (`^COLAB` says so) |
| Coherent with "PDB first" | Conflicts if two nodes edit without connection |

### Option C — Federation with LWW and canonical IDs

```
   Hermes PC ──┐
               ├── cada nodo su PDB ── DDP bidireccional ── merge LWW
   Hermes Asus─┘
```

**How:** each node keeps its kanban; DDP synchronises with *last-write-wins* and a global ID
(`uuid` + `node_id`).

| ✅ In favour | ❌ Against |
|---|---|
| Robust without network; scales to N nodes | **The most expensive** and the hardest to debug |
| There is no single point of failure | LWW loses concurrent edits silently |
| | The DDP bug of "loses data silently" is already there (`task_221`) |

---

## Recommendation: **A, but in phases**

### Phase 0 — The common identifier (without this, nothing works)

**Add `uid` (UUID v4) to `^KANBAN` and to `tasks`.** A `uid` does not change with sync, is
not regenerated and does not depend on the node.

```python
# en la creación, ambos lados
task["uid"] = str(uuid.uuid4())   # inmutable, viaja en el sync
task["id"]  = "task_257"          # local, no viaja
```

Pairing: `^UID_MAP(uid) -> {node, local_id}`. It is the piece that avoids duplicates.

**Cost:** low. **Without this, A, B and C all fail.**

### Phase 1 — Kanban MCP (the connector you ask for)

A new MCP server, `lumen-kanban`, with the **7 `task_*` tools** that already exist, but
**backed by cadences.app**:

| Tool | Implementation |
|---|---|
| `task_list` | `GET /api/kanban/tasks` |
| `task_create` | `POST /api/kanban/tasks` (with `uid`) |
| `task_move` | `PATCH /api/kanban/tasks/:uid` (column change) |
| `task_search` | `GET /api/kanban/tasks?q=` |
| `task_delete` | `DELETE /api/kanban/tasks/:uid` |
| `task_link` / `task_link_url` | same, by `uid` |

**And here is the connection with what we already did:** the MVM already has `mcp:call` and
`^TOOLS` accepts `kind = "mcp:server/tool"`. **An M agent could use the shared kanban
without writing a line of Rust.** It would only register `^SYS("MCP","kanban",url,"http")`
and put the entries in `^TOOLS`.

### Phase 2 — Migration of the 4,330 records

With `uid` assigned, dump `^KANBAN` → D1. **Once**, with dry-run and count verification.

### Phase 3 — The local PDB as cache

`^KANBAN` stops being the truth. It is filled from the API (with short TTL) for fast reads.
If the node is offline: **reads the cache, does not write** (explicit degraded mode, not
silent).

---

## What has to be decided before starting

| Decision | Options | My recommendation |
|---|---|---|
| **Where is the truth?** | A (cadences.app) / B (PDB) / C (federated) | **A** — it is what you asked for and avoids conflicts |
| **Migrate the 4,330 records?** | single dump with `uid` | **Yes, Phase 2** |
| **The 14 niches → what?** | `projectId` in D1 | Needs mapping; **9 niches are "Test"** worth deleting first |
| **Offline?** | read-only cache / no support | **Read-only cache** (explicit degradation) |
| **Authentication?** | API key + HMAC (like the rest) | **HMAC** (`X-DDP-HMAC`), already tested |

---

## Risks

| Risk | Mitigation |
|---|---|
| **Migrating 4,330 rows with duplicates** | Phase 0 (`uid`) **before** any dump; dry-run and count verification |
| **Latency on each op** (~100-300 ms) | Local read cache; asynchronous writes in the agent |
| **cadences.app down → agents without kanban** | Read-only cache; explicit degradation |
| **Two simultaneous writes of the same `uid`** | D1 serialises; with `uid` it is a `PATCH`, not an insert |
| **Local offline work is lost** | Read-only mode: **does not write**, warns |

---

## What I do NOT propose

- **Not** federating (C) now: the DDP bug that loses data (`task_221`) is still open.
  Synchronising two kanbans over a transport that loses data silently is guaranteeing
  corruption.
- **Not** synchronising `^KANBAN` ↔ `tasks` directly: without a common `uid`, it is a
  duplicate factory.
- **Not** starting with the MCP: without `uid` and without deciding the truth, the MCP only
  makes the incorrect faster.

---

## First concrete step (and cheap)

**Phase 0: adding `uid` to `^KANBAN`.** It is one step, it does not touch the web, it does
not touch the transport and **it unlocks the three architectures**. It can be done today
and verified with an idempotence test.

Everything else depends on that.
