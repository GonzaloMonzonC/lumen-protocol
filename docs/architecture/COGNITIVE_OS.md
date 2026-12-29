# LUMEN Cognitive OS — Complete Architecture

> English translation of [COGNITIVE_OS_ES.md](COGNITIVE_OS_ES.md).

> **Version**: 3.0 | **Date**: 2026-06-19
> **Transport**: LUMEN Level 2 — Shared Memory (mmap ring buffers, zero-copy)
> **Tools (MCP, verified against `TOOLS = [...]` in the code)**: 49 thinking + 13 filesystem + 2 web + 23 PDB + 11 Poli = **98 tools total**
> **Plugin**: `lumen-shm-bridge` (Hermes Agent) — subset via SHM (49 thinking + 13 filesystem + 2 web = 64)

---

## 🧠 Overview

LUMEN Cognitive OS transforms Hermes Agent from a "chatbot with tools" into a **multi-agent cognitive operating system** with:

1. **Mental Wiki** — persistent knowledge editable via dashboard
2. **Cross-Session Awareness** — agents aware of each other, messaging, collision detection
3. **Institutional Memory** — global patterns, decisions, assumptions that survive sessions
4. **Zero-Copy Transport** — SHM Level 2, 0 kernel copies, sub-ms latency

---

## ⚡ SHM Transport — The Foundation of Everything

LUMEN replaces JSON-RPC stdio with **Level 2 Shared Memory (mmap ring buffers)**:

| Metric | JSON-RPC (Hermes built-in) | LUMEN SHM | Advantage |
|---------|---------------------------|-----------|---------|
| **Latency per tool call** | 30-43ms | 0.3-4.2ms | **9× faster** |
| **Thinking throughput** | ~100 calls/sec | **3,407 calls/sec** | **34× higher** |
| **Filesystem throughput** | ~100 calls/sec | **525 calls/sec** | **5× higher** |
| **Kernel copies** | 2 per message | **0** (zero-copy mmap) | ∞ |
| **Wire savings** | 0% | **5-59%** (avg 29%) | Fewer tokens |
| **Errors** | — | **0 in 530+ calls** | 100% reliability |

### How it works

```
Hermes Agent                    LUMEN MCP Server
    │                                │
    │  read_file("doc.txt")         │
    ├──► SHM ring buffer ──────────►│  ① Write request to ring
    │      (zero-copy mmap)         │
    │                               │  ② OS maps file via mmap
    │      ◄── SHM ring buffer ────┤
    │          (zero-copy mmap)     │  ③ Write response to ring
    │                               │
    └── Result displayed ───────────┘  ④ Agent reads from ring

    Total kernel copies: 0
    Total memcpy operations: 1 (ring → agent buffer)
```

**Without SHM (Hermes built-in)**:
```
Hermes Agent ──► kernel ──► bash ──► kernel ──► file
                                     (2 copies + fork + exec)
```

---

## 🗺️ Architecture of 98 Tools

### Thinking Server — 49 tools

| Subsystem | Tools | Purpose |
|------------|-------|-----------|
| **Reasoning Chain Engine** (9) | `sequential_thinking`, `thought_similarity`, `thought_contradiction`, `thought_summarize`, `thought_to_plan`, `thought_evaluate`, `thought_bridge` | External structured reasoning |
| **Assumption Tracker** (3) | `assume`, `list_assumptions`, `check_assumption` | Surface for hidden premises |
| **Mental Model Builder** (6) | `model_add`, `model_query`, `model_stats`, `model_map`, `model_remove`, `model_scan` | Persistent knowledge graph |
| **Context Preservation** (3) | `context_preserve`, `context_check`, `context_estimate` | Cross-session anchoring |
| **Work Tracking** (4) | `work_start`, `work_block`, `work_done`, `work_log` | Multi-session tasks |
| **Session Management** (2) | `session_init`, `session_list` | Multi-agent isolation |
| **Pattern Memory** (2) | `pattern_record`, `pattern_match` | Institutional memory + global store |
| **Decision Log** (2) | `decision_log`, `decision_list` | Decisions with revisit triggers |
| **Kanban Cognitive** (7) | `niche_create`, `niche_list`, `niche_update`, `task_create`, `task_move`, `task_list`, `task_link` | Organization by cognitive niches |
| **Agent Loop** (5) | `objective_create`, `objective_judge`, `objective_plan`, `objective_status`, `objective_task_done` | Autonomous mini-agents for objectives |
| **Web Snapshots** (2) | `web_snapshot`, `web_snapshots_list` | Persistent capture of web pages |
| **Q&A** (3) | `qa_ask`, `qa_list`, `qa_link` | Persistent question-answer pairs |
| **Token-Efficient** (5) | `state_snapshot`, `thought_compress`, `chain_diff`, `tool_cache`, `batch_call` | Operations with 90-95% fewer tokens |
| **Cross-Session Comms** (3) | `agent_message`, `agent_inbox`, `collision_check` | 🆕 Messaging between agents + conflict detection |

### Filesystem Server — 13 tools

`read_file`, `write_file`, `search_files`, `patch`, `list_directory`, `read_files` (bulk), `search_with_context`, `stream_read`, `server_stats`, `file_info`, `disk_usage`, `search_filename`, `find_duplicates`

### Web Server — 2 tools

`web_search`, `web_extract`

### PDB Server — 23 tools

MUMPS-compatible process database with SQLite backend. Full CRUD: pdb_get, pdb_set, pdb_kill, pdb_order, pdb_data, pdb_incr, pdb_merge, pdb_query, pdb_schema, pdb_fts_search, pdb_backup, pdb_batch_set.

---

## 🔗 Cross-Session Cognition

### Agents that communicate

```python
# Agent A (default)
agent_message(to_session="agent-b", content="I reviewed the PR, do you have any objections?")

# Agent B (agent-b session)
agent_inbox()
# → 📨 default: "I reviewed the PR, do you have any objections?"

# Agent B replies
agent_message(to_session="default", content="No objections. Merge approved.")
```

### Collision detection

```python
# Agent A touches a file with model_add with deps=["repo-file-x"]
# Agent B touches the same file
collision_check()
# → ⚠️ repo-file-x: default, agent-b
# 💡 Use agent_message to coordinate
```

### Global institutional memory

```python
# Agent A records a pattern
pattern_record(pattern_name="null-check-async", description="Bug in callbacks...")

# Days later, Agent B encounters the same bug
pattern_match(description="null pointer in async callback")
# → 42% match: null-check-async → fix: "add null guard before await"
```

Patterns are stored in `_global_patterns` (shared across all sessions) and persisted to disk every 10 tool calls.

---

## 📊 Complete Benchmarks

### Thinking Server (29 original tools)

| Metric | Value |
|---------|-------|
| Total calls | 250 |
| Errors | 0 |
| Throughput | **3,407 calls/sec** |
| Avg latency | **0.29ms** |
| p99 latency | <1ms |
| Cross-chain ops | 6/6 functional |
| Pattern match (Jaccard) | 18-38% |
| model_scan speedup | **2,375×** (19s→8ms) |
| Wire savings | 10-59% (avg 29%) |

### Filesystem (13 tools) — vs Hermes built-in

| Tool | LUMEN | Hermes | Ratio |
|------|-------|--------|-------|
| search_files | 4.2ms | 43ms (grep) | **10.4×** |
| stream_read | 1.1ms | 29ms (head) | **26.8×** |
| read_files (bulk) | 3.2ms | 58ms (2 calls) | **18.1×** |
| search_filename | 2.1ms | 41ms (find+grep) | **19.8×** |
| **AVERAGE** | **4.1ms** | **33ms** | **9×** |

### Cognitive Burst (200 mixed ops)

| Operation | Result |
|-----------|-----------|
| Total time | 59ms |
| Avg latency | 0.29ms |
| Throughput | 3,407 calls/sec |
| Errors | 0 |

---

## 🔧 Cross-Session Tools — API Reference

### `agent_message`
Sends a message to another Hermes session.

```json
{
  "to_session": "agent-b",
  "content": "Message",
  "priority": "normal|high|urgent"
}
```

### `agent_inbox`
Reads received messages.

```json
{
  "limit": 20,
  "unread_only": false
}
```

### `collision_check`
Detects files modified by multiple sessions in the last 5 minutes.

```json
{
  "window_seconds": 300
}
```

---

## 🧠 PDB — Process Database (The Agent's Memory)

> **23 tools** · SQLite B-tree · Dual KV+SQL · MUMPS heritage (1966)
> 15.5 μs GET · 30.8 μs SET · 81 MB of persistent memory in this repo

### What is it?

A hierarchical key-value database with SQL superpowers. No schemas, no migrations, no DDL. The agent stores data as trees:

```
^STATE("session:abc","chain:42","thought")     = "..."    ← reasoning chains
^STATE("global:objective:6")                     = {...}    ← agent loop objectives
^STATE("global:task:99")                         = {...}    ← kanban tasks
^CASITY("consent","device","AA:BB:CC:DD:EE:02") = true     ← WiFi scans
^SCRATCH("current_project")                      = "Casity" ← ephemeral memory
```

Each `^NS(sub1,sub2,...)=value` is a node in a B-tree. The primary key `(ns, subkey)` **is** the index.

### Why does it exist?

**1966 — MUMPS at Massachusetts General Hospital.** They invented "globals": persistent hierarchical trees with no schemas. With `SET`, `GET`, `ORDER` (next/previous sibling), `DATA` (does it exist? does it have children?), `KILL` (deletes a subtree). The same 7 operations we have today.

MUMPS was 30 years ahead of its time: hierarchical before MongoDB, atomic before Redis, schema-less before any NoSQL. **Epic, the US healthcare system, still runs on MUMPS.** The VA, Kaiser, NHS — all of them.

But MUMPS had cryptic syntax, was proprietary, and had no SQL.

**2026 — PDB on top of SQLite.** We take the MUMPS model and run it on top of SQLite. The `_globals(ns, subkey, value)` table is a pure B-tree. The KV tools navigate the tree (`$ORDER`, `$DATA`), SQL queries it flat (`SELECT`, `GROUP BY`, `JOIN`). The LLM chooses.

### Live metrics

| Operation | Latency | Throughput |
|-----------|:--------:|:----------:|
| GET (exact key) | **15.5 μs** | 64,700/sec |
| SET (1 level) | **30.8 μs** | 32,500/sec |
| SET (3 levels) | **56.2 μs** | 17,800/sec |
| $DATA (exists) | **33.9 μs** | 29,500/sec |
| $INCREMENT | **96.0 μs** | 10,400/sec |
| KILL (subtree) | **26.7 μs** | 37,500/sec |
| $ORDER (next sibling) | **~5 μs** | ~200,000/sec |
| Batch (2,476 records) | **649 ms** | 3,817 rec/sec |
| FTS5 search | **~50 ms** | BM25 ranking |

Benchmark: 100K iterations, SQLite WAL, stdio JSON-RPC (SHM is 20× slower for KV).

### Dual Interface

```python
# KV — hierarchical navigation (MUMPS-style)
pdb_order(ns="STATE", subs=["session:abc","chain"])   → next chain ID
pdb_data(ns="STATE", subs=["session:abc"])             → 10 (has children, no value)

# SQL — flat analytics
pdb_query("SELECT ns, COUNT(*) as n FROM _globals GROUP BY ns")
pdb_query("SELECT value FROM _globals WHERE value LIKE '%error%'")
```

### Why not use Redis / MongoDB / PostgreSQL?

| System | Schema-less | Hierarchical | ACID | SQL | GET latency |
|---------|:-----------:|:----------:|:----:|:---:|:-----------:|
| **PDB** | ✅ | ✅ | ✅ | ✅ | **15 μs** |
| Redis | ✅ | ❌ | ✅ | ❌ | ~50 μs |
| MongoDB | ✅ | ✅ | ❌ | ❌ | ~100 μs |
| PostgreSQL | ❌ | ❌ | ✅ | ✅ | ~100 μs |
| Plain SQLite | ❌ | ❌ | ✅ | ✅ | ~10 μs |

PDB is the only one that combines all four: schema-less + hierarchical + ACID + SQL.

### In one line

> *SQLite's B-tree is the same concept as MUMPS globals — just 60 years cheaper, faster, and with SQL.*

See also: [`implementations/mcp-servers/pdb/`](../../implementations/mcp-servers/pdb/README.md) | [TOOLS_GUIDE → PDB section](../../implementations/mcp-servers/docs/TOOLS_GUIDE.md#pdb-database)

---

## 🏗️ Multi-Agent Workflow

```
┌──────────────────────────────────────────────────────────┐
│                 LUMEN Cognitive OS Dashboard              │
│  ┌─────────┐ ┌──────────┐ ┌───────────┐ ┌────────────┐ │
│  │  Wiki   │ │ 📬 Inbox │ │⚠️Collision│ │🧠 Patterns │ │
│  │  CRUD   │ │ agent→   │ │ auto-detect│ │ global     │ │
│  └─────────┘ └──────────┘ └───────────┘ └────────────┘ │
│                        │                                  │
│  ┌─────────────────────▼──────────────────────────────┐  │
│  │        Thinking Server (shared state in memory)     │  │
│  │  sessions │ model │ messages │ global_patterns     │  │
│  │  file_touches │ agent_messages │ call_timeline     │  │
│  └─────────────────────┬──────────────────────────────┘  │
│         │              │              │                    │
│    ┌────▼───┐    ┌─────▼────┐    ┌───▼─────┐           │
│    │ Agent  │    │  Agent   │    │ Agent   │           │
│    │   A    │◄──►│    B     │◄──►│    N    │           │
│    └────────┘    └──────────┘    └─────────┘           │
└──────────────────────────────────────────────────────────┘
```

---

## 📈 Roadmap

| Phase | Status | Features |
|------|--------|----------|
| **A — Mental Wiki** | ✅ | HTTP CRUD `/model`, `properties` in model_add, dashboard editor |
| **B — Cross-Session** | ✅ | `agent_message`, `agent_inbox`, `/collisions`, `/touch` |
| **C — Cognitive OS** | ✅ | `_global_patterns`, `collision_check`, `session_list` warnings, persistence |
| **D — Auto-Negotiation** | 🔮 | Agents negotiate automatically when collisions are detected |
| **E — Distributed** | 🔮 | Multiple thinking server instances with sync |

---


---

## 🦀 Rust Native Stack (July 2026)

> The cognitive OS is no longer just Python + MCP. We now have a complete runtime in pure Rust.

### Crates

| Crate | Purpose |
|-------|-----------|
| `lumen-m-light` | M VM (1,535 lines): opcodes, compiler, M types |
| `lumen-pdb` | Native storage (redb): ^GLOBALS in Rust, no SQLite |
| `lumen-mvm` | Tokio scheduler + cognitive OS: JobActor, LlmEngine, PromptBuilder, ToolDispatch, Agent Loop |

### New capabilities (not in the Python version)

- **Native Agent Loop**: M code with CHECK_MAILBOX → THINK → YIELD
- **LlmEngine**: POST to any LLM API from Rust (no Python)
- **PromptBuilder**: builds prompts from ^GLOBALS with limits ($ORDER)
- **ResponseParser**: extracts ```m / ```tool / ```msg from LLM responses
- **ToolDispatch**: non-blocking tool calls via mpsc channel
- **Device 8 (HTTP)**: `O 8:"GET url"` with async reqwest
- **Device 9 (Webhook)**: `O 9:":8767"` with axum server
- **WAITING state**: 100ms back-off, wake-up via mailbox
- **Persistence**: jobs in ^PROCESSES survive node restart

See [ARCHITECTURE.md](../../ARCHITECTURE.md) for the complete detail of layers, modules and tests.

---

## 📚 References

- [Thinking Server README](../../implementations/mcp-servers/thinking/README.md)
- [MCP Servers README](../../implementations/mcp-servers/README.md)
- [TOOLS_GUIDE](../../implementations/mcp-servers/docs/TOOLS_GUIDE.md)
- [RFC LUMEN](../../RFC_LUMEN.md)
- [Hermes Integration](../../HERMES_INTEGRATION.md)
