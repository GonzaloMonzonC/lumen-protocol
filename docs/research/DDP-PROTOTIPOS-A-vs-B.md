# Prototypes A vs B — result with hands in the dirt

> 2026-11-24. Two runnable prototypes, same scenario, real measurements.
> Code in `experimentos/ddp-modelos/`.

[Español](DDP-PROTOTIPOS-A-vs-B_ES.md)

## How to run them

```bash
cd experimentos/ddp-modelos
python proto_a_hechos.py     # registro append-only
python proto_b_estado.py     # estado convergente (LWW)
python comparar.py           # los dos, con coste medido
```

---

## 1 · Result side by side

| | **A · Facts** | **B · State (LWW)** |
|---|---|---|
| Value change | ✅ as a new fact, **with a trace** | ✅ but **no trace** of the previous one |
| Deletion | ✅ travels as a fact | ✅ with **mandatory tombstone** |
| Conflict | ✅ **keeps both** | 🟡 converges, **one is lost in silence** |
| Gap in the series | ✅ **detected and located** | ❌ **undetectable** |
| Tampering | ✅ **detected** (`seq=100`) | ❌ there is nothing to verify |
| Current state | derived (last fact) | direct |
| Growth | with the **samples** (time) | with the **keys** (schema) |
| Compaction | **necessary** | cheap (tombstone TTL) |

## 2 · Measured cost

Fleet of **50 boats, 1 sample/s for 1 hour = 180,000 samples**:

| Model | Time | Stores | Size |
|---|---:|---:|---:|
| **A (facts)** | 1,056 ms | 180,000 facts | **~21.6 MB** |
| **B (state)** | 221 ms | 50 keys | **~0.006 MB** |

**After 24 h:** A would have **4.3 million facts**; B would still have **50 keys**.

That is the real tension: **A is 5× slower and 3,600× bigger**, and in exchange it proves
things that B cannot prove.

## 3 · A failure that came out when running it

In the first version of A, two boats writing at the same time used **`seq=0` both** and
collided: the hub **silently discarded one**. Exactly the same failure we are trying to
fix, reappearing inside the fix.

**Correction: the fact key is `(nodo, serie, seq)`, not `(serie, seq)`.**
That way each boat has its own sequence and they do not step on each other. Verified: now
`hub recibe 2 hechos de 2`.

**Lesson that is worth for the final design:** a fact's identifier has to carry the node
inside, or the problem comes back.

## 4 · The verdict

**It is not "A or B". It is A where proving is needed, B where not.**

The question that decides is not technical: **is someone going to have to prove what
happened?** If the answer is yes, A is needed. If it is no, B is better in everything.

| Datum | Model | Why |
|---|---|---|
| Boat telemetry | **A** | One has to prove that no hour is missing |
| Logbook / audit | **A** | It is the meaning of the datum |
| Cryptocurrency | **A** | A record of facts is what it is |
| Drone samples | **A** | Evidence of what was flown |
| Agent config | B | Nobody audits why an agent has temperature 0.7 |
| Preferences / UI | B | Converging is all that is asked |
| M routines and personalities | B | State, not history |

**And here is the important thing: both share the same transport.**

`lumen-znet` moves messages; it does not matter if the content is a fact or a state. What
changes is the layer above. That is why one does not have to choose in advance nor put
both in the core: **the core replicates facts; the state is a view derived from the
facts.**

## 5 · Architecture proposal

```
  CAPA 3 · VISTAS
    · estado_actual (KV, derivado)  · consultas · índices
  ─────────────────────────────────────────────────────
  CAPA 2 · MODELO
    · hechos firmados (nodo, serie, seq, clave, valor, prev_hash, firma)
    · la cadena de hashes YA existe (cadena.rs, ADR-003)
  ─────────────────────────────────────────────────────
  CAPA 1 · TRANSPORTE
    · lumen-znet (31 tests verdes) — no cambia
```

The state **is not replicated**: it is recalculated. If two nodes have the same facts, they
derive the same state. That removes at once the conflicts of the state layer: there is no
need to merge state, there is a need to merge facts, and facts are immutable.

**Advantage I did not expect:** conflicts stop being a transport problem. Two boats write
different facts; both are kept; the derived state applies whichever policy is chosen. And
the policy can be changed without replicating anything again.

## 6 · What this implies for `pdb_sync_engine`

It goes from being **the synchronisation mechanism** to being **the derived view**.
It stops having to resolve conflicts, tombstones and value diffs: if the facts are well
replicated, the view is a `SELECT` over them.

And today's failure (it only replicates new keys) stops mattering, because the state is no
longer the source of truth.

## 7 · Open questions

1. **Fact compaction**: how much is retained? A boat with 6 months of data at 1 Hz is
   ~15 M facts. With block seals every 100, it can be archived and keep the proof.
   **Acceptable?**
2. **Are the facts replicated to everyone?** In a swarm of 1,000 drones, no. There
   **partial replication by interest** is needed (who needs what).
3. **Per-fact or per-block signature?** Per fact is safer and more expensive. Per block of
   100 is 100× cheaper, but a failure affects 100 samples.
4. **Where does the state's merge policy live?** In the view, not in the node.
