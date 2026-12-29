# Split-brain reconvergence — design

> 2026-11-26. Reviewed by **Poli**, **Smith** and **Zalo** separately.
> All three found deep faults in the initial approach.
> This document collects the corrected design **and the faults that were discarded**.

[Español](RECONVERGENCIA-DISENO_ES.md)

---

## 0 · What the paper asks for and what we have

**The paper** (the two swarm papers) asks for:

> *"reconciling the state trees **without conflicts** through temporal marks of
> **total order** and immutable"*

**What we have:** when the network splits, the two branches coexist with their chain
intact and the conflict is recorded **with evidence of both hashes**. Nothing is ever
discarded.

**What is missing:** that upon meeting again, the swarm operates as one again.

---

## 1 · The initial approach error (and who uncovered it)

My first idea was:

> *"I separate facts from state: facts are never discarded, the state converges to
> one. Thus the swarm flies as one again, but the black box keeps the partition."*

**Poli accepted it with one condition, and Smith destroyed it another way.**

### Fault 1 — "convergence ≠ correctness" (Smith)

> *"Two branches reserve the same volume of air → it converges perfectly to a state
> with double assignment. **You have not designed a divergence failure, you have
> designed a successful divergence.**"*

**This sinks the naive idea of "union everything and it converges".** A set that
converges to an **incorrect** state is worse than one that diverges, because the
failure goes unnoticed.

### Fault 2 — "choosing does not erase, but it does erase from the state" (Poli)

> *"If a fact of the losing branch changed the state, that change **does disappear**
> from the current state. Not from the log, but operationally it is as if it had
> never happened. The difference from the previous bug is that now it is **auditable
> and reversible**, not silent."*

**It is an improvement, not magic.** And it has to be said that way.

### Fault 3 — "LWW over security is a category error" (Smith)

> *"If a new fact can revoke an assignment already acted upon, that is not state: it
> is history that grows, and the old action must remain justified forever."*

**"Last wins" cannot be applied to security decisions.** A drone that already
executed an evasive turn did it; it cannot be rewritten that it did not.

### Fault 4 — "the poison is NOW" (Smith)

If `f` queries *"the maximum epoch I know locally"*, two replicas with partial
knowledge compute different things. **Calling that purity is an accident**, not a
design.

### Fault 5 — "a compromised drone manufactures epoch 2^63" (Smith)

With total order by epoch, **whoever has a drone's key always wins**, and since the
merge is monotonic, it is an **irreversible absorbing state**.

**Without consensus it is not prevented. It is only detected.** And that has to be
said out loud.

---

## 2 · The corrected design

### 2.1 The three planes, separated

Zalo settled it:

> *"At 1 kHz it is unviable and it is also the wrong plane. Separate planes: control
> (1 kHz, local, **does not touch escrow**) vs governance (1–10 Hz, escrow only for
> exclusive resources)."*

| Plane | Frequency | Touches escrow | Replicates |
|---|---|---|---|
| **Control** | 1 kHz | ❌ never | The local flight state |
| **Telemetry** | 1–50 Hz | ❌ | Facts, simple union |
| **Governance** | 1–10 Hz | ✅ | Escrow of exclusive resources |

**Normal flight does not transfer ownership.** If escrow were needed per control
cycle, the design would be wrong.

### 2.2 Typed facts — without this there is nothing (Poli)

> *"If you treat all facts as equal, you will have orphan facts that nobody knows
> whether they matter. Without typing, the separation is cosmetic."*

| Type | Convergence | Example |
|---|---|---|
| **Idempotent** | union | "drone X is at (lat, lon, alt)" |
| **Commutative** | union | "the battery is at 47%" |
| **With reviewer** | **explicit conflict** | "drone X reserves this volume" |
| **Never LWW** | **commit + revocation** | "drone X switches to RTH mode" |

**A security fact is not replaced: it is revoked with another fact that says so.**

### 2.3 Ownership by resource, not by time (Smith + Zalo)

> Smith: *"Do not consensus time. **Partition ownership.** Cells with a single owner;
> ownership = signed chain of escrow."*
>
> Zalo: *"The cell is not territory, it is **who can emit facts about resource X**.
> There is no ownership of a moving zone; there is escrow over exclusive resources. A
> drone crossing does not inherit a zone: it releases escrow, enters, asks for a new
> one."*

**An exclusive resource** (volume of air, lane, landing window) has **a single
emitter** at any moment. Only it can emit facts about it.

That eliminates double use **by construction**, not by a tie-break rule.

### 2.4 Conflicts: explicit or nothing (Smith)

> *"Without an explicit conflict fact, the union is a silent loss."*

When two branches have incompatible facts about the same resource:

1. A signed **conflict fact** is emitted
2. The resource enters **quarantine**
3. A **human operator** (or a declared policy) decides

**It is not resolved implicitly by `max`.** Never.

### 2.5 Bounded epoch, not free (Smith + Zalo)

> Smith: *"Causally justified epoch: `epoch = 1 + max(epoch of the parent seals it
> cites)`. It kills the arbitrary jump."*

And an additional quota:

> Zalo: *"epoch > local + drift → you do not absorb, you mark quarantine."*

**An impossible jump is not accepted: it is put in quarantine and flagged.** It is
detecting, not preventing — which is the only honest thing without consensus.

### 2.6 Recalculable digest — the obligation that cannot be skipped

> Smith: *"Being able to recalculate from scratch and compare the digest between
> replicas. **If you cannot recalculate, you do not have a CRDT, you have gossip with
> hope.**"*

Every node must be able to:
1. Recalculate the state from the facts, from scratch
2. Publish the digest of the result
3. Another node compares: if they differ, there is an applier bug

**Without this, a materialisation bug is permanent divergence** even if the function
is pure.

---

## 3 · What "convergence" is and what it is not

**Convergence** = all replicas compute the same state from the same facts. It is
mathematics and can be proven.

**Correctness** = the state is the right one. **It is not the same**, and Smith was
clear: a swarm can converge perfectly to a state where two drones believe they own the
same air.

| | Proven | How |
|---|---|---|
| **Convergence** | yes | same digest in all replicas |
| **Correctness** | no | requires policy + operator |

**The design guarantees the first. The second is a product decision.**

---

## 4 · What can be built in weeks and what cannot

| | Effort |
|---|---|
| Typed facts | **weeks** |
| Recalculable digest between replicas | **weeks** |
| Explicit conflict fact | **weeks** |
| Epoch quota (quarantine) | **weeks** |
| Escrow of exclusive resources | months |
| Full **mobile** escrow | years |
| Real BFT / consensus | **years** |
| Formal verification | years |

**The "weeks" ones are what gives immediate value.** The years ones are not touched.

---

## 5 · The honest way out that Zalo proposed

> *"If split-brain already works and reconvergence is so hard, perhaps it should not
> be done. Perhaps it is enough to detect the conflict and let the human operator
> decide. Is that an honest way out or is it cowardly?"*

His answer:

> *"Hybrid: **idempotent resources converge on their own**; security conflicts →
> explicit fact, quarantine, human decision. Detecting+stopping+operator is correct
> for the second, **cowardly if you apply it to everything**."*

**That is the design.** And it is much more honest than promising total convergence.

---

## 6 · What no test gives (Smith)

> *"**Asymmetric** and long partition (tests use symmetric ones); merge storm on
> healing (40 drones syncing at once, QUIC backpressure); LMDB with a single writer →
> free list growing and disk filling; **Byzantine** operator with a tampered build;
> real growth to 30 days; hardware corruption over the evidence. **Only the soak of
> weeks says it.**"*

None of this can be demonstrated today with what I have locally. **Saying it is part
of the design.**

---

## 7 · Summary in five lines (Zalo)

```
- Hechos firmados grow-only, unión; estado = f(hechos, contexto citado), nunca "ahora".
- Tipar: idempotente / conmutativo / LWW-solo-no-seguridad / requiere revisión.
- Propiedad por recurso, no por tiempo; escrow firmado, un solo emisor.
- Conflicto semántico = hecho explícito + cuarentena, jamás pérdida silenciosa.
- Epoch acotado y digest recalculable; convergencia ≠ corrección.
```

---

## 8 · What this document does NOT say

- **It does not promise consensus.** There is none and it is not necessary for what
  is built.
- **It does not promise correctness.** Only convergence.
- **There is no soak of 40 drones.** The partitions tested are the ones I invent, and
  Smith warns that symmetric ones are the easy ones.
- **Mobile escrow is not designed.** Only escrow of exclusive resources, and not even
  that is built yet.
