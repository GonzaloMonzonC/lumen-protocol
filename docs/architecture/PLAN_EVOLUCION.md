# Evolution plan: PDB + M-Light + MVM

> English translation of [PLAN_EVOLUCION_ES.md](PLAN_EVOLUCION_ES.md).

> ⚠️ **NOTE (July 2026):** This document describes the original plan (Python → Rust).
> The migration to Rust was completed in July 2026 (S1-S4). See current status in
> [ROADMAP_MLIGHT_ES.md](ROADMAP_MLIGHT_ES.md) and [ARCHITECTURE.md](../../ARCHITECTURE.md).
> This document remains as a historical reference of the initial design.

> Technical roadmap for the core of the LUMEN ecosystem.
> Aimed at the current team and new members.
>
> Date: 2026-07-14 · Authors: Gonzalo + Zalo + Hermes
> Revision: v1.1 — corrected against the real code (see `ajustes.md` at the root).
> Canonical document: this file. Drafts pasted into chat are superseded.

---

## 0. Executive summary

LUMEN is not "a MUMPS for people". It is an **execution stack for agents**:

```
Agents (Hermes, Zalo, Lisa, Tom, Angi, Campo...)
├── M / M-Light        ← execution language for agents
├── MVM                ← jobs, routines, mailboxes, cron
├── PDB (^GLOBALS)     ← shared hierarchical memory with no schema
├── LUMEN              ← zero-copy binary transport (SHM, QUIC)
└── DDP                ← replication of the same namespace between nodes
```

Every layer is optimized for the agent's scarce resource: **tokens and
round-trips**. M compresses the program (~15 tokens vs ~10,000 in JSON tool-calls),
globals compress the schema (there is none), LUMEN compresses the wire, DDP compresses
distance.

**The current problem:** the implementation is pure Python (~24,000 lines, bus
factor 1). The concept is right; the engine has a ceiling.

**The plan:** freeze the surface (spec), optimize the engine internally without
consumers noticing.

---

## 1. What do we have today? (verified 2026-07-14)

### PDB — hierarchical KV store on SQLite

- ~3,200 lines in `implementations/mcp-servers/pdb/pdb_tools.py`
- Operations: SET/GET/$ORDER/$DATA/KILL/$INCREMENT/MERGE/LOCK/batch/query
- Auto-indexes ^IDX, triggers ON SET/ON KILL, FTS5, embeddings (sqlite-vec)
- **15 μs/GET, 58K GET/s, 27K insert/s**
- Order-preserving encoding of subkeys (portable byte by byte)

### M-Light — M interpreter (two generations living side by side)

- **v1**: ~1,350 lines in `mcp-servers/pdb/m_light.py` — direct interpreter,
  MSM system memory emulation for $VIEW, smart stub (41) with
  runtime dispatch (see `pdb/references/zfuncs-runtime-dispatch.md`)
- **v2**: compiler (`pdb-sync/m_light_compiler.py`) + stack-VM
  (`pdb-sync/m_stackvm.py`, VM_VERSION 2.0.0) with bytecode cache in ^ROUTINE
  and SHA256 invalidation
- ~70% of MSM STU syntax: $O/$G/$D/$P/$E/$S/$L/$F/$TR,
  FOR/IF/GOTO/DO/QUIT/NEW, READ/WRITE/OPEN/USE/CLOSE
- Execution surfaces: triggers, pdb_m_eval, M REPL, web console
  (`m_console.py`, ports 8084/8085, ZW/ZR/ZJOB), HTTP API
  `POST /vm/execute` (`vm_api.py`, port 8081), D^SS/D^GS/D^%SS dashboards

### MVM — M process scheduler

- ~1,550 lines in `mcp-servers/pdb/mvm.py` (⚠ not in pdb-sync as the
  previous draft said)
- States: READY/RUNNING/WAITING/BLOCKED/HALTED/HIBERNATE/DEAD
- Mailboxes ($IO 99), cron-like background jobs, gas per tick
- **Process state persisted in ^STATE/^PROCESSES** — key for durable execution

### DDP — distributed synchronization (more advanced than believed)

There are **two parallel implementations** that must be consolidated:

1. `implementations/ddp_sync.py` — pulls routines from a Cloudflare Worker;
   local→edge push is a no-op (`pdb_get_pending_local` returns `[]`,
   ddp_sync.py:131-139)
2. **pdb-sync suite** (the new one, functional): `pdb_journal.py` (journal in
   ^CHANGES with source tagging and anti-loop), `pdb_journal_daemon.py`,
   `pdb_journal_ddp_bridge.py`, `pdb_journal_recovery.py`,
   `pdb_sync_engine.py`, `pdb_ddp_client.py`. Bidirectional mirroring
   local↔edge validated (TEST-01 7/7, TEST-02 5/5, TEST-04 12/12,
   pipeline ~180ms RTT)

⚠ **Name collision:** the team calls the application journal "WAL"
(`pdb_journal.py` → ^CHANGES). Do not confuse it with SQLite's `journal_mode=WAL`.
In new docs: "DDP journal" for the application one, "SQLite WAL" for the pragma.

### What does NOT work well today

| Problem | Impact | Root cause |
|----------|---------|------------|
| ~~Slow writes~~ ✅ RESOLVED 2026-07-14 | It was ~115-130 SET/s; now 15-21K SET/s via tool_set (see BENCHMARKS.md) | `journal_mode=DELETE` → WAL centralized in `_apply_pragmas()` |
| ~~Active WAL/DELETE conflict~~ ✅ RESOLVED 2026-07-14 | Produced intermittent `database is locked` | All connections already use WAL; verified 1 writer + 3 concurrent readers with no errors |
| No real concurrency | A single SQLite connection with a thread lock | `check_same_thread=False` + single connection |
| ~~Duplicated DDP~~ ✅ RESOLVED 2026-07-14 | `ddp_sync.py` is a deprecated wrapper of the pdb-sync suite; push is no longer a no-op | A single canonical implementation |
| ~~Journal with no monotonic seq~~ ✅ RESOLVED 2026-07-14 | `^CHANGES("journal", seq)` + cursors + migrate_legacy | Total replay order guaranteed |
| ~~22 direct accesses to SQLite~~ ✅ RESOLVED 2026-07-14 | 15 consumers migrated to `pdb_connect()`/`_pdb.py`; guard ratchet in `tests_contract.py` | Only exempt bench/tests remain |
| ~~Broken hardcoded paths~~ ✅ RESOLVED 2026-07-14 | 83 files migrated to `_paths.py` (repo-relative) | Only legacy bench/debug scripts with Windows paths remain |
| No formal spec | The code IS the specification | There is no normative document for the M subset |
| ~~No multi-tenancy~~ ✅ RESOLVED 2026-07-14 | Macaroons with ns_prefix/op caveats in bridge and DDP | Edge worker verification still missing (v2) |
| No TSTART/TCOMMIT | Two agents cannot maintain atomic invariants | Multi-key transactions missing |
| Incomplete indirection (@) | You cannot execute a global name held in a variable from M | There is an embryo at the tool level (`pdb_indirect.py` + tests); the @ operator is missing in M-Light |

---

## 2. The strategy: spec first, engine later

The guiding principle: **separate the WHAT from the HOW**.

- **WHAT** (the surface): globals + M + jobs + DDP. That is the product. It does not change.
- **HOW** (the engine): SQLite today, redb tomorrow, Rust the day after. That is
  replaceable.

### 2.1 Close the data contract (PDB API)

Today the "contract" is the tools: `pdb_set`, `pdb_get`, `pdb_order`, `pdb_data`,
`pdb_kill`, `pdb_incr`, `pdb_merge`, `pdb_lock`, `pdb_batch_set`, `pdb_query`,
`pdb_fts_search`...

But **22 files open SQLite directly** (~14 in production: 10 in
`thinking/`, `ddp_sync.py`, and `pdb_type.py`/`pdb_help_system.py`/`pdb_ttl.py`/
`m_routines.py` in pdb-sync; the rest are exemptable bench/tests).

**Action:** for each production consumer:
- If it does something that already has a tool → refactor to use the tool
- If it does something new → add a new tool
- Ban `sqlite3.connect` outside `pdb_tools.py`
- **A single source of `PDB_PATH`** (env var + default), zero hardcoded paths

Result: **1 entry point**. Swapping SQLite for redb = changing 1 place.

### 2.2 M-Agent spec (M language + execution model)

A normative document that defines:
1. The supported M subset: syntax, functions, operators, edge cases
2. The semantics of globals: $ORDER, $DATA, KILL, MERGE, LOCK
3. The job model: states, mailboxes, gas, persistence in ^STATE
4. ^GLOBALS naming convention (see `pdb-sync/SYSTEM_SCHEMA.md` as a basis)
5. Lock model: $LOCK semantics, timeouts, deadlock prevention
6. Layer diagram: API tools → M-Light → PDB → SQLite
7. Conformance suite: tests that any implementation must pass

**What it is for:**
- It is the contract you teach to LLMs so they generate correct M
- It is the basis for porting to Rust: you pass spec + tests, not "port m_light.py"
- It enables external contributions without reading 24K lines
- It separates the WHAT (spec) from the HOW (implementation)

**Risk to avoid:** the spec being too dry. Each section includes a brief rationale.

**Sequencing note (v1.1 correction):** `@` and TSTART/TCOMMIT must be
implemented **in Python first** (Phase 0-1; `@` already has an embryo in
`pdb_indirect.py`) so that the conformance suite covers them before the port
to Rust. Otherwise the spec would describe features with no reference implementation.
Alternative: explicitly mark them as "spec v2".

---

## 3. Phased execution plan

```
Phase 1a: WAL fix + paths                 ✅ DONE (2026-07-14, see §3.1)
Phase 1b: PDB API contract                ✅ DONE (2026-07-14, see §3.2)
Phase 0:  M-Agent spec                    ✅ v0.1 DELIVERED (spec-m-agent.md)
Phase 2:  DDP: consolidate + monotonic seq  ✅ DONE (2026-07-14, see §3.3)
Phase 3:  Macaroons per namespace         ✅ DONE (2026-07-14, see §3.4)
Phase 4:  lumen-pdb crate (redb)          ✅ DONE (2026-07-15, see §3.5)
Phase 5:  M-Light in Rust                 ✅ DONE (2026-07-15, see §3.6)
Phase 6:  MVM on tokio                    ✅ DONE (2026-07-15, see §3.7)
```

### Phase 1a — WAL fix + paths — ✅ DONE (2026-07-14)

1. ✅ `PRAGMA journal_mode=WAL` + `synchronous=NORMAL` + `mmap_size=256MB`
   centralized in `_apply_pragmas()` (pdb_tools.py) — resolves the
   active conflict with pdb_ttl.py. Benchmark via API: 15-21K SET/s
   sustained (was ~115-130); 1 writer + 3 concurrent readers in
   separate processes, 0 `database is locked` (see BENCHMARKS.md)
2. ✅ Unified paths: `pdb-sync/_paths.py` (repo-relative from
   `__file__`, env `PDB_PATH` > `PDB_DB` > default) — 81 pdb-sync files
   migrated + ddp_sync.py + ddp_cron.py
3. ✅ Verified: 83 offline tests green (stackvm 28, compiler 12,
   journal 16, indirect 13, bij 14) + smoke test from a foreign cwd
4. Minor pending: cached prepared statements (micro-opt, low priority)

**Risk (v1.1 correction — previously said "none"):**
- `synchronous=NORMAL` in WAL can lose the last transactions on a
  power cut (acceptable for this use case, but it must be said)
- WAL leaves `-wal`/`-shm` files: backup scripts that copy the `.db`
  raw must checkpoint first or copy all three files
- Reverting requires `PRAGMA wal_checkpoint(TRUNCATE)` beforehand

### Phase 0 — M-Agent spec — ✅ v0.1 DELIVERED (2026-07-14)

- `docs/architecture/spec-m-agent.md`: M subset, globals semantics (normative
  encode_subkey, $ORDER/$DATA/KILL/LOCK), MVM model (states/gas/mailboxes),
  namespace convention, access contract, versioning
- `pdb-sync/run_conformance.py`: suite by categories with a self-contained
  fixture. Baseline: **✅ 425/425 (closed at 0, stable double pass)**
  — it closed 4 real engine bugs: $DATA false positive for
  children, out-of-order bytecode cache (idx string) and without labels,
  StackVM without call_stack outside compile, slow daemon stop
- Pending v0.x: review the spec with Gonzalo (vision)

### Phase 1b — PDB API contract — ✅ DONE (2026-07-14)

1. ✅ Public `pdb_connect(readonly=)` in pdb_tools (env-aware path
   PDB_PATH>PDB_DB, WAL PRAGMAs, readonly via query_only) + `thinking/_pdb.py`
2. ✅ 15 production consumers migrated (~30 sites): thinking/
   (server, objective_loop, pdb_ns, m_commands, file_tools, pdb_watch,
   fuzzy_search, d_routine_server, replace_gl), pdb-sync (ttl, type,
   help_system, m_routines, pdb-sync.py), ddp_sync.py
3. ✅ Bonus: both bridge plugins had a broken `_find_server()`
   (it only looked at ~/Documents/GitHub) — fixed with __file__-relative
   + env LUMEN_PDB_SERVER
4. ✅ Guard ratchet `tests_contract.py` (5/5): forbids sqlite3.connect
   and hardcoded paths outside the allowlist; the allowlist only shrinks

### Phase 2 — DDP: consolidate + monotonic seq — ✅ DONE (2026-07-14)

1. ✅ **Journal v2**: `^CHANGES("journal", seq)` with atomic seq
   ($INCREMENT), per-consumer cursors (`^CHANGES("cursor", name)`) and
   idempotent `migrate_legacy()` for the v1 ts-keyed entries.
   Verified: 15/15 new tests (`tests_journal_seq.py`) — ts collisions
   resolved, total order, purge by seq
2. ✅ **Incremental push**: `SyncEngine.push_pending` uses the "push"
   cursor (at-least-once; the cursor only advances after a confirmed push)
3. ✅ **Consolidation**: `ddp_sync.py` is now a deprecated wrapper of the
   pdb-sync suite (same API for `ddp_cron.py`); its push is NO LONGER a no-op
4. ✅ **Real bugs caught by the E2E smoke against the live edge**:
   `pull_and_apply` crashed with encode_subkey-format keys (the ones
   full_sync had uploaded) and `SyncEngine._log` did not exist
5. ✅ **Verified against the real edge** (ddp-v0.2): pull 500 entries,
   incremental pull by checkpoint, journal→push→edge round-trip
6. Pending: changefeed for subscriptions (move to Phase 3+, non-blocking)

### Phase 3 — Macaroons per namespace — ✅ DONE (2026-07-14)

1. ✅ `pdb/pdb_macaroon.py`: 1:1 port of `macaroon.rs` — **byte-for-byte
   compatibility verified** with a cross golden test (`rust/tests/macaroon_golden.rs`,
   cargo test 2/2: Rust encodes identically to Python and verifies Python tokens)
2. ✅ Caveats: `ns_prefix` (several = intersection), `op = read|write`,
   `expiry` auto-verified, `tool`. Fail-closed on unknown caveats
3. ✅ Bridge enforcement: gate in `_call_tool` of both plugins
   (`PDB_MACAROON_REQUIRED=1`; token in `_macaroon` arg or env)
4. ✅ DDP enforcement: `X-DDP-Macaroon` header (client) + local gate in
   SyncEngine (push=read, pull/apply=write)
5. ✅ CLI mint/inspect/verify/keygen; root key env or `~/.hermes/` (0600)
6. ✅ `tests_macaroon.py` 31/31 → conformance **456/456**
7. Pending (v2): verification in the edge worker (Cloudflare, separate repo)

**Why:** secure external multi-agent. The LUMEN+PDB synergy is here.

### Phase 4 — lumen-pdb crate (redb) via FFI — ✅ DONE (2026-07-15)

1. ✅ `subkey.rs`: 1:1 port of `encode_subkey`/`decode_subkey`; 31 Python
   golden vectors pin empties, `None`, negatives, floats, Unicode and multilevel.
2. ✅ `globals.rs`: SET/GET/$ORDER/$DATA/KILL/$INCREMENT/MERGE on redb.
3. ✅ `ffi.rs`: C ABI + `cdylib`, bulk set and durable flush.
4. ✅ `lumen_pdb.py`: ctypes wrapper and `PDB_ENGINE=redb|sqlite` with fallback.
5. ✅ `pdb_migrate.py`: bulk SQLite→redb, safe destination and optional
   full raw verification.
6. ✅ `tests_redb.py` incorporated into conformance: storage 38/38; full offline
   suite 494/494. Rust: 4/4 + fmt + clippy with no warnings.
7. ✅ Reproducible benchmark and raw JSON in `implementations/rust/lumen-pdb/`.

**Risk:** divergences in the encoding — mitigated with golden tests.

**Local performance result:** equivalent GET (~321k SQLite vs ~328k
redb ops/s), but redb clearly loses on single commits (~5.5k vs ~90k
SET/s). Do not change the engine for performance without a concurrent/batch
benchmark on the target hardware. The redb API covers the core; extensions such as history,
triggers, partitioning and free SQL remain SQLite-only.

**Decision:** production continues on SQLite. redb remains as an
experimental/interchangeable engine and a portability proof, not as the default.

### Phase 5 — M-Light in Rust — ✅ DONE (2026-07-15)

1. ✅ `lumen-m-light` crate: compiler to versioned bytecode (SHA256) and
   Rust stack-VM against spec M-Agent v0.2.
2. ✅ Indirection `@` integrated in reads, SET and KILL, local and global.
3. ✅ Nestable TSTART/TCOMMIT/TROLLBACK; automatic rollback on error;
   atomic sections do not yield mid-transaction.
4. ✅ Serializable state: IP, stack, locals, call stack, scopes, FOR frames,
   output, error and gas. `save_state/load_state` persist in ^STATE.
5. ✅ C ABI JSON (`cdylib`) + ctypes wrapper; `MLIGHT_ENGINE=rust` opt-in with
   Python fallback. SQLite remains canonical and persistence goes through
   `pdb_tools` (triggers, indexes and journal).
6. ✅ 8 golden vectors shared Rust/Python; Rust 17/17 tests (3 unit +
   14 integration), wrapper 21/21 and a dedicated conformance category.
7. ✅ Reproducible benchmark: Rust speeds up FOR 100 ~4x even paying
   the JSON ABI cost; tiny scripts are dominated by serialization.

**Deliberate limit of Phase 5:** the SQLite adapter uses an optimistic snapshot
of the referenced namespaces and applies the final diff in a single SQLite
transaction through the PDB API. The commit is atomic and validates preconditions to
reject lost updates on the touched keys. That limit only applies to
isolated `execute_sqlite()`: the Phase 6 live Host already eliminates the snapshot for
Jobs and covers mapped/partitioned namespaces.

**Important:** M is not replaced by another language. M is the ISA of the
agents. It is ported, not replaced.

### Phase 6 — MVM on tokio — ✅ DONE (2026-07-15)

1. ✅ `lumen-mvm` crate: one Tokio actor/task per Job, cooperative round-robin
   scheduler and `tokio::sync::mpsc` mailbox.
2. ✅ Live SQLite Host via C ABI callback: `$GET/SET/$ORDER/$DATA/KILL`,
   routines and TSTART/TCOMMIT/TROLLBACK go through `pdb_tools`; the
   Phase 5 snapshot/diff disappears for Jobs and mapped namespaces work.
3. ✅ Full M-Light state + gas persisted automatically per transition
   in `^STATE(pid,"rust_snapshot")`, together with the legacy fields, via an
   atomic SQLite batch. Automatic restore on scheduler creation.
4. ✅ `READ` with no input produces `WAITING` without advancing the IP; a durable
   message wakes the Job and retries the same instruction.
5. ✅ `HIBERNATE` and restore of the remaining time with `tokio::time` +
   `^SCHEDULE`; persistent M cron in `^CRON`, also without polling.
6. ✅ C ABI + `lumen_mvm.py` wrapper; `MVM_ENGINE=rust|python`, Rust opt-in and
   Python fallback if the dylib is not available. The MCP tools do not
   change their API.
7. ✅ Real SQLite integration covers yield/gas, mapping, transactions,
   mailbox, timer, restart and cron. Reproducible benchmark in
   `rust/lumen-mvm/benchmark_tokio_vs_python.json`.

**Reading the benchmark:** with 50 small Jobs, spawn and tick remain
equivalent (difference <1.1%) even while persisting snapshot + legacy. Rust
restores 100 Jobs ~2.6× faster. The Rust mailbox is more expensive because it does
persist the message and the WAITING→READY transition; the measured Python had already let
those readers die. The goal remains isolation, exact resumption
and reactive timers, not replacing the Phase 4 SQLite decision.

### Phase 5.1 — Post-review closure of F5/F6 — ✅ DONE (2026-07-15)

Gaps flagged in the external review of F5, verified and implemented
(spec M-Agent v0.3):

1. ✅ **LOCK/UNLOCK as an M command** in the Rust compiler + stack-VM.
   Without timeout: cooperative lock (the VM yields and the job becomes `BLOCKED`;
   the Tokio scheduler retries the instruction on each tick — the scheduler
   is never blocked). With `:timeout`: result in `$TEST`. Dead
   jobs release their locks. The bridge uses `pdb_lock`/`pdb_unlock` with
   `owner=mvm_<pid>` (re-entry by the same owner = acquired) over
   `_lock_table` — real multi-process contention.
2. ✅ **$ functions**: `$A/$ASCII` and `$C/$CHAR` (exact parity with the
   Python reference), `$FN/$FNUMBER` (in both engines, half-away-from-zero
   rounding) and `$H/$HOROLOG` in UTC. `$T/$TEST` serialized
   in VmState. Review note: $H/$FN were **not** in spec
   v0.2 nor in the Python reference — they were added as a v0.3 extension,
   they were not a compliance failure.
3. ✅ **RedbHost** (`lumen-pdb/src/host.rs`): the VM's `Host` trait
   directly on redb — the Rust VM runs standalone without the Python
   bridge. Nested TSTART/TCOMMIT/TROLLBACK via per-level undo-log
   over a WriteTransaction (redb savepoints require a clean
   transaction); routines from ^ROUTINE; same JSON value format as
   SQLite/migrator. 7 VM↔redb integration tests.
4. ✅ Correctness fix in the VM: a READ/LOCK that yields inside a
   FOR body rewinds `body_ip` — previously the instruction was skipped on
   resume.
5. ✅ Correctness fix in the VM (found by testing real use cases):
   the exhausted gas slice inside `D ^ROUTINE` restarted the routine
   from scratch on every tick → livelock with any routine containing
   a FOR and a small `gas_limit`. External routines now execute
   atomically with respect to the scheduler, like transactions (`inline_depth`
   suppresses the per-slice yield; `gas_budget` still cuts in).
6. ✅ Full conformance suite after the changes: **519/519**.

---

## 4. What does NOT change (the product)

Agents and consumers keep seeing exactly the same thing:

```
^GLOBAL(subs)=value         ← read/write
$ORDER(^GLOBAL(subs))       ← ordered iteration
$DATA(^GLOBAL(subs))        ← existence
KILL ^GLOBAL(subs)          ← delete
MERGE ^A(subs)=^B(subs)     ← subtree copy
LOCK ^GLOBAL                ← mutual exclusion
DO ^ROUTINE                 ← M routine execution
F  S N=$O(^T(N)) Q:N=""     ← M terseness (15 tokens vs 100 tool-calls)
```

**M syntax is not debt: it is the bet.** For a consumer that pays per
token and per round-trip, a 15-token program competes against 10,000 tokens
of JSON tool-calls. M is not for people — it is the instruction set of
the agents.

---

## 5. What a team joining learns

1. **The data model** — hierarchical tree with no schema, ordered by default.
   FoundationDB and DynamoDB sell the same thing today as "sorted KV". We
   have it integrated with the execution language.
2. **$ORDER is not magic** — it is a range-scan of the B-tree with the
   order-preserving encoding of subkeys. That encoding (`encode_subkey`) is the
   most valuable and portable piece of the project.
3. **The MVM is not an OS process** — it is a state persisted in ^STATE that a
   cooperative scheduler resumes. That enables durable execution and migration of
   jobs between nodes via DDP. Temporal/DBOS/Restate sell the same thing today as
   "durable execution" — we have had it since the original design.
4. **DDP is not file sync** — it is replication of the same namespace between
   nodes. Code and data travel over the same channel.
5. **LUMEN is not REST** — it is a binary protocol with compression, macaroons and
   zero-copy SHM. Every layer (M, globals, DDP, LUMEN) is optimized to
   minimize tokens, round-trips and bytes on the wire.

---

## 6. References

- `ajustes.md` (root) — v1.1 review: plan vs code discrepancies
- `alternativas.md` (root) — analysis of alternative storage engines
  (redb, heed/LMDB, fjall, rusqlite, sled, RocksDB)
- `alternativa2.md` (root) — complementary analysis
- `docs/architecture/ROADMAP_MLIGHT_ES.md` — status of the M subset
- `docs/architecture/AGENT_USE_CASES_ES.md` — A2A cases over shared Namespaces,
  hibernation and migration between nodes
- `docs/research/BENCHMARKS.md` — performance benchmarks
- `docs/architecture/COGNITIVE_OS_ES.md` — vision of the cognitive operating system
- `docs/INDEX.md` — map of all the documentation
- `implementations/mcp-servers/pdb/m_light.py` — M interpreter v1
- `implementations/python/pdb-sync/m_stackvm.py` — stack-VM v2
- `implementations/mcp-servers/pdb/pdb_tools.py` — PDB core
- `implementations/mcp-servers/pdb/mvm.py` — the MVM
- `implementations/python/pdb-sync/SYSTEM_SCHEMA.md` — ^System schema
