# DDP scenarios — study

> Study before touching code, 2026-11-24.
> Everything marked **VERIFIED** is read in the code or executed.
> What is opinion is marked as such, with who said it.

[Español](DDP-ESCENARIOS-estudio_ES.md)

## 0 · Summary in three sentences

1. **Synchronisation as it stands does not propagate value changes: only new keys.** It is a silent data loss.
2. **The correct incremental mechanism is already written and is disconnected.** It seems there is a phase 2
   and there is not.
3. **Gonzalo's intuition is the right architecture**: full bootstrap first, incremental afterwards. Today only
   half of phase 1 exists.

---

## 1 · Three different pieces called DDP

| Piece | Where | What it does | Status |
|---|---|---|---|
| **lumen-znet** | `implementations/rust/lumen-znet/` | Message transport over LUMEN frames. 6 B header. | ✅ 31 tests |
| **pdb_sync_engine** | `implementations/python/pdb-sync/` | Local↔edge PDB state synchronisation | 🟡 §2 |
| **ddp_client.rs** | `lumen-m-light/src/` | HTTP+HMAC client against `vm_api` | ✅ exists |

`lumen-znet` **does not synchronise**: it transports. Synchronisation is another layer.

---

## 2 · What synchronisation does today — VERIFIED

`pdb_sync_engine.push_full_diff(ns)`:

1. Downloads **all** the edge keys by paging from `"1970-01-01"`
   (up to 200 pages × 500 = 100,000).
2. Reads **all** the local keys with `SELECT subkey, value FROM _globals`.
3. `missing = set(local_map) - edge_keys` → **set difference of KEYS**.
4. Pushes only the missing ones.

### Failure A — it only detects new keys · VERIFIED (reading)
```python
missing = sorted(set(local_map) - edge_keys)
```
If a key exists on both sides with a **different value**, it is not in `missing`.
**It is not synchronised.** The code comment says "compares the REAL content",
but it compares keys. → **Missing empirical proof (scenario E3).**

### Failure B — each sync downloads the whole database · VERIFIED (reading)
It starts in 1970 and pages everything. Cost **O(database)**, not O(changes).

### Failure C — the incremental journal is disconnected · VERIFIED (the code's own comment)
`push_pending()` uses a sequence cursor: **that would be real delta**.
But the code literally admits:
> "The SyncEngine's journal (WAL) is never fed in the real flow
> (MVM/scripts/vm_api write directly to _globals) → `push_pending` returns
> applied=0 ALWAYS"

### Failure D — no tombstones · VERIFIED (no table or deletion field)
Deletions **are not propagated in either direction**. Worse: if the edge has it
and the local does not, it can **resurrect**.

---

## 3 · Scenarios

| # | Scenario | Question | Today |
|---|---|---|---|
| E1 | Empty node → hub with data | Does it take everything? How long? | 🟡 only keys, not values |
| E2 | Hub with data → empty node | Same, inverse | 🟡 idem |
| E3 | **Key modified locally** | Does the change go up or is it lost? | 🔴 **it is lost (A)** |
| E4 | **Modified on both sides** | Who wins? Silent loss? | 🔴 not detected |
| E5 | **Key deleted on one side** | Is it deleted or resurrected? | 🔴 not propagated (D) |
| E6 | Sync interrupted halfway | Does it resume without duplicating? | 🟡 missing watermark |
| E7 | Two nodes on the same namespace | Do they converge? | 🔴 by design no |
| E8 | Database 100K keys, 1 change | How long does it take? | 🔴 O(database) |
| E9 | Node offline for a long time | How much does it reconcile? | 🔴 no log retention |
| E10 | Network failure halfway through push | Is it corrupted? | 🟡 at-least-once by cursor |
| **E11** | **Split-brain / double writer with the edge down** | Added by Poli | 🔴 not contemplated |

**E3, E4, E5 and E11 are the ones that can be losing data today.**

---

## 4 · What Poli, Smith and Zalo say

### Poli — order of severity
Two passes, with a **discrepancy** between them (useful, not noise):

- **1st pass:** A > C > B > D. "A is silent data loss".
- **2nd pass:** C > A > B > D. "C is the root failure: the empty journal makes the whole incremental
  architecture decorative. **It deceives**: it seems there is a path to phase 2 and there is none. A at least
  is visible if you compare values."

**I keep the second one.** C is worse because it hides the problem.

Poli's concrete contributions:
- **The bootstrap forgets the cut point.** The watermark has to be captured **at the same instant** as the
  snapshot, or concurrent writes are lost.
- **Missing `bootstrap_done` state persisted per pair** (node, peer). The bootstrap never "ends" formally.
- **Tombstones with retention** ≥ maximum offline window of a node. Without retention, a long-offline node
  resurrects data.
- **Client timestamp is not enough**: skewed clocks → the one that lies wins.
  Minimum: **LWW by server monotonic version**, not by client clock.
- Adds **E11 (split-brain)** to the scenarios.

### Smith — multi-domain
**Discrepancy with Poli, and I think Smith is right on this:**

- **No separate journal: `seq` in the `_globals` table itself.** Diff = `WHERE seq > cursor`.
  Cost O(changes), trivial cursor. A separate journal is fragile precisely
  because the writers dodge it.
- **Index `(ns, seq)`** and `content_hash` per key to detect divergence cheaply.
- **Bootstrap anchor:** the edge exposes `snapshot(watermark=W)` with W = max(seq)
  at the atomic cut. The node stores W and does incremental `seq > W`.
- **No durable state per pair is needed** if the edge retains the log from
  `min(cursor of live nodes)`. The cursor lives on the node; the retention on the edge.
- **Concrete operation metric:** divergence ratio per pair
  (`hash(local)!=hash(edge) / total`), cursor lag and age of the last OK sync.
- **Security:** HMAC authenticates origin, **not content**. Validate size, ACL per
  namespace, reject non-monotonic seq, and do not trust the client's timestamp.
- **If there were only one day:** fix A (detect changes by value via seq/hash).
  **I would not** do tombstones nor conflict redesign yet: "they seem urgent but
  without A there is nothing to reconcile".

### Zalo — product and operation
- **Symptoms the user sees:** "I edit on one node and on the other the old datum stays";
  "what I deleted reappears"; "the work between two people is stepped on".
- **Notices first: A** — "it is what breaks trust".
- **B is all the same to the client**: the operator suffers it (cost, latency).
- **C is tolerable until it happens once** in production; then it is serious.
- **D is only the operator's pain.**
- **Promise that today is a lie:** "synchronisation between your nodes" / "your data
  equal on all".
- **Promise sustainable today:** "replica of new keys to the edge; changes
  and deletions are managed manually".

---

## 5 · Discrepancies that have to be resolved before deciding

| Topic | Poli | Smith | To decide |
|---|---|---|---|
| Severity | 1st: A>C · 2nd: C>A | A first | **C or A first** |
| Where the `seq` goes | Journal with cursor | **In the `_globals` table** | Smith is more robust: the writers already dodge the journal |
| State per pair | `bootstrap_done` persisted | Derivable from cursors + retention | Depends on how long one wants to hold offline nodes |
| Conflicts | LWW with server version | Epoch/term per pair for split-brain | The minimum: server version; split-brain documented |

---

## 6 · Proposed work order (to validate with Gonzalo)

**Phase 0 — demonstrate the failure (half a day)**
1. Empirical test of E3: write a key locally, change it on the edge, synchronise.
   Confirm that it **does not** propagate. Without this, everything else is theory.
2. Measure E8: real cost of sync with a large database and a single change.

**Phase 1 — do not lose data (the serious minimum)**
3. Diff **by value**, not by key. With `content_hash` or direct comparison.
4. Monotonic `seq` in `_globals` + index `(ns, seq)`.
5. Cursor persisted on the node; retention on the edge.

**Phase 2 — real incremental phase**
6. Bootstrap with atomic watermark and `bootstrap_done` per pair.
7. Activation of `push_pending` over the real `seq`.

**Phase 3 — deletions and conflicts**
8. Tombstones with retention and compaction.
9. Resolution by server version; split-brain documented.

**What is NOT done now** (even if it seems urgent): full CRDT, conflict redesign, MSM adapter. And `lumen-znet`
**is not** touched, it is healthy.

---

## 7 · Hypotheses to validate

- **H1:** today value modifications are lost silently (E3). → ✅ **CONFIRMED, see §8**
- **H2:** the cost of sync is O(full database), not O(changes). → Phase 0.2
- **H3:** putting `seq` in `_globals` gives real phase 2 without changing the protocol. → Phase 1
- **H4:** `lumen-znet` does not need changes for any of this. → to confirm

---

## 8 · H1 CONFIRMED — executed test (2026-11-24)

Reproduction of the real `push_full_diff` algorithm on in-memory SQLite
(`set(local) - set(edge)`). **It does not touch the edge nor the real PDB.**

| Case | Before | What the sync did | Result |
|---|---|---|---|
| **1** · New key | local `k1=original`, edge empty | pushed `k1` | ✅ **it propagates** |
| **2** · **Value modified locally** | local `k1=MODIFICADO`, edge `k1=original` | **pushed NOTHING** | 🔴 **the change does NOT propagate** |
| **3** · Value modified on the edge | local `k1=original`, edge `k1=MODIFICADO` | **pushed NOTHING** | 🔴 **divergence, nobody reconciles** |
| **4** · Key deleted locally | existed on both | pushed `k2`, **not the deletion** | 🔴 **`k1` is still on the edge** |

Literal output of case 2:

```
CASO 2 · valor modificado en local
  antes: local={k1:MODIFICADO}  edge={k1:original}
  empujadas: (NINGUNA)
  edge despues: {'k1': 'original'}
  -> ** FALLO CONFIRMADO **: el cambio NO se propaga
```

**What this means in production:** any datum edited on a node after the first send **stays on that node**.
The edge never sees it. And there is no error, no warning, no log: the sync says "ok, 0 applied" and
everything seems right.

It is exactly what Zalo described as a user symptom: *"I edit something on one
node and on the other the old datum stays: it has not been saved"*.

**Only thing that works today: the creation of new keys.** It is half of phase 1 and none of phase 2.
