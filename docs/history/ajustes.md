# Adjustments to the PDB + M-Light + MVM evolution plan

> Review of the plan contrasted with the repo's real code.
> Date: 2026-07-14 · Reviewer: Claude (verification on the working tree)

[Español](ajustes_ES.md)

General verdict: **the strategy (spec first, close the contract, engine later) is solid and the Phase 1
diagnosis is correct, but the document underestimates what is already built and there is an active
journal_mode conflict that is worth resolving now, not in Phase 1.**

---

## 1. What it verifies well

- `PRAGMA journal_mode=DELETE` confirmed in `pdb_tools.py:131`, 146, 168, 223 and 289. The slow-write diagnosis
  is correct.
- The DDP push no-op confirmed: `ddp_sync.py:131-139` has the `TODO: implement local change tracking` and
  returns an empty list.

---

## 2. Discrepancies with the repo's reality

### 2.1 There is an active journal_mode conflict today

`pdb_ttl.py:70` (and lines 148, 174) already sets `journal_mode=WAL` on `lumen-pdb.db`, while `pdb_tools.py`
forces `DELETE` on every connection. WAL is a persistent property of the database: each process is changing
the other's mode, and leaving WAL requires an exclusive lock, so this can produce intermittent `database is
locked` errors right now.

It is not just a pending optimisation — it is a latent bug that reinforces doing Phase 1 first (or even
before Phase 0).

### 2.2 Phase 2 is partially built

The plan says "change-tracking is missing", but in `pdb-sync/` there already exist:

- `pdb_journal.py` — journal in `^CHANGES` with source tagging and anti-loop
- `pdb_journal_daemon.py`, `pdb_journal_ddp_bridge.py`, `pdb_journal_recovery.py`
- `pdb_sync_engine.py`
- Bidirectional mirroring tests: `test_mirroring.py`, `test_bidirectional.py`

That is: there are **two parallel DDP implementations** — `ddp_sync.py` (push no-op) and the pdb-sync suite
(bidirectional SyncEngine). Phase 2 should start by consolidating them, not by building from scratch.

Note: the existing journal is indexed by ISO timestamp, not by monotonic seq as the plan asks — migrating
that is a concrete task that is missing to be named.

### 2.3 The "23 shortcuts" are 22, and ~8 are bench/tests/debug

`bench/judge_v3.py`, `bench/results/*`, `test_thinking_tools.py`, etc. can be exempted from the contract. The
real production inventory is ~14 files: 10 in `thinking/`, `ddp_sync.py`, and `pdb_type.py` /
`pdb_help_system.py` / `pdb_ttl.py` / `m_routines.py` in pdb-sync. The task is smaller than it sounds.

### 2.4 Indirection has an embryo

`pdb_indirect.py` already resolves dynamic references `^NS(subs)` at tool level (with `tests_indirect.py`).
What is missing is the `@` operator inside M-Light, but it does not start from zero.

### 2.5 Broken hardcoded paths

`pdb_ttl.py`, `pdb_journal.py` and `pdb_indirect.py` point to `~/Documents/GitHub/lumen-protocol/...`, but
the repo lives in `~/Desktop/projects2/lumen-protocol`. Either those modules are broken right now, or they
are operating against an old copy of the database (which would be worse: two divergent PDBs).

The Phase 1 inventory should include "a single source of `PDB_PATH`" together with the prohibition of
`sqlite3.connect`.

---

## 3. Suggested adjustments to the plan

### 3.1 Phase 5 has a sequencing tension

It proposes adding `@` and TSTART/TCOMMIT directly in the Rust port, but the plan's premise is "you pass spec
+ tests, you do not port m_light.py" — and for those two features there would be no Python reference nor
conformance tests.

Suggestion: implement them in Python (they are small, and `@` already has a base) during Phase 0-1 so that
the conformance suite covers them before the port, or mark them explicitly as "spec v2".

### 3.2 Phase 1: "Risk: none" is almost true but not quite

- `synchronous=NORMAL` in WAL can lose the last transactions on a power cut (acceptable here, but worth
  saying in the doc).
- WAL leaves `-wal`/`-shm` files that affect backup scripts that copy the `.db` raw.
- Reverting requires a prior checkpoint.

### 3.3 Nit

The plan's reference says `alternativas2.md` but the file on disk is called `alternativa2.md` (without the
first "s").

---

## 4. Immediate actions derived

1. Resolve the WAL/DELETE conflict between `pdb_ttl.py` and `pdb_tools.py` (actionable today, independent of
   the phases).
2. Unify `PDB_PATH` — eliminate hardcoded paths to `~/Documents/GitHub/`.
3. When planning Phase 2, start from the existing journal in `pdb-sync/` and decide the consolidation
   `ddp_sync.py` vs `pdb_sync_engine.py`.
