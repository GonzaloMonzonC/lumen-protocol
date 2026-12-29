# Split-brain — design

> 2026-11-24. Consulted Poli (2 passes) and Smith (multi-domain).
> **Status: designed 2026-11-24; implemented and verified 2026-11-26/27.**
> _(Updated 2026-12-17: this line said «designed, not implemented». The pieces
> are wired — `conflicto.rs`, `cota_epoch.rs`, `fusion.rs`, `replicacion.rs` — and the
> scenario is tested end to end in `PARTICION-DIAGNOSTICO.md`.)_

[Español](DDP-SPLIT-BRAIN-DISENO_ES.md)

---

## 1 · The bug, verified

Two writers with the same node identity produce facts that collide:

```
hechos enviados:  6
hechos guardados: 3
DESCARTADOS EN SILENCIO: 3
```

No error, no log, no conflict detected. **It is the third time the same pattern
appears** (PDB sync, block seal, and now this): *silent loss where the system says
everything went well*.

**The cause is not the collision. It is the silent discarding.** Poli said it twice
in different words and he is right: a collision is a fact of the world; what is
unacceptable is that nobody finds out.

## 2 · The two cases that must be distinguished

| Case | What happens | Fix |
|---|---|---|
| **a) Reinstall** | A node is reinstalled and comes back with `seq=0`. Its history clashes with the previous one | New `instance_id` + rising epoch, with proof |
| **b) Partition** | Two hubs accept writes from the same boat. Both emit `seq` | Two branches with valid epoch → **explicit conflict** |

They are different and **cannot be treated the same**: in (a) there is a good history
and an old one; in (b) there are two simultaneous histories and neither is "the good
one".

## 3 · The four pieces of the design

### 3.1 `instance_id` signed inside the fact

The fact now carries:

```
(nodo, serie, seq, instance_id, epoch, valor, prev_hash)
```

- `nodo` = **boat identity** (authorisation: the certificate's key).
- `instance_id` = which **process** wrote (UUID at startup).
- `epoch` = era number, rises on reinstall.

`instance_id` **does not create a new series**: the series still belongs to the boat;
it only disambiguates two writers of the same boat.

### 3.2 Format versioning — what Smith saw and we did not

**Adding `instance_id` to the signed body breaks the signatures already written.**
Existing facts do not cover it and would stop verifying.

Solution: **version in the fact itself**.

```
v: 1  -> payload canónico sin instance_id ni epoch   (hechos antiguos)
v: 2  -> payload canónico con instance_id y epoch
```

The verifier picks by `v`. **v1 facts are not re-signed**: that would break
immutability, which is the point of the system.

### 3.3 Epoch with chain of custody

- It is issued by **the boat**, with its own key.
- **"A jump requires the previous epoch's signature"**. Thus having the key is not
  enough: continuity must be proved.
- A node offline for a month **is not left out**: it produces facts with its old
  epoch, and that is an **explicit conflict**, not an exclusion.

**The hole that remains and has to be decided:** if the key is lost, the epoch cannot
be jumped. Without consensus, that is an operator decision. A **recovery epoch signed
by the shipowner root** would be needed. Today the root **is not designed for that**:
it signs certificates, not recoveries. It is a piece that would have to be added if
the lost-key case is to be covered.

### 3.4 Never discard

**The central rule**, and the one that fixes the bug:

> If `(nodo, serie, seq)` already exists **with the same hash** → duplicate, ignored
> (idempotency).
> If it exists **with a different hash** → **CONFLICT**: both are stored and marked.

The winning branch **is not decided by storage**: it is profile policy. Smith insists
on this and he is right — if the decision lives in the storage, it freezes and cannot
be changed without migrating data.

## 4 · Storage structure

With two branches the key has to change:

```
^HECHOS(nodo, serie, seq, instance_id) = <hecho>
^RAMAS(nodo, serie)                    = {ramas: [...], head_elegido: ...}
```

- The key carries `instance_id` so two branches **coexist**.
- `head_elegido` is **separate metadata**, not part of the fact: that way the policy
  can be changed without touching the data.
- **Cost:** every `get()` that today assumes uniqueness `(nodo, serie, seq)` has to
  be reviewed. That is 183 tests and several read points. Smith warns that the likely
  error is "fixing" the tests by relaxing asserts instead of reviewing the semantics.

## 5 · Detection and operation

**Mandatory metric:** `descartes_por_colision` must be **always 0**. If it rises, there
is a bug, not a normal situation.

**`CONFLICTO` event** with: node, series, seq, **the two hashes and the two
signatures**, and the two `instance_id` + `epoch`.

**How the operator tells them apart** (Smith, operations domain):
- **Legitimate reinstall:** epoch with a valid chain of signatures up to the root.
- **Partition:** two branches with a valid and **contemporary** epoch, without a
  revocation signature.

Without the field *"who revoked whom and when"*, the operator cannot tell them apart.
The log must carry the cryptographic evidence, not a narrative.

## 6 · What is NOT done (Poli and Smith agree)

- ❌ **Consensus in the core.** The paper does not ask for it. A fleet needs proof,
  not global agreement.
- ❌ **"Highest epoch wins" on its own.** Without a chain of custody, anyone with the
  key always wins.
- ❌ **Rejecting a branch.** Rejecting is the silent loss we already have.
- ❌ **Deleting the losing branch.** It is marked; let whoever operates decide.
- ❌ **Using the clock for LWW.** Skewed clocks.
- ❌ **Putting `instance_id` as part of the series.** It would create orphan series.

## 7 · Implementation order

1. **v2 format with version** and the verifier choosing payload. Without this, all the
   rest breaks existing facts. *(Smith)*
2. **`instance_id` + `epoch` signed** inside the v2 fact.
3. **Key with `instance_id`** and `head_elegido` as separate metadata.
4. **Never discard**: explicit conflict + event with evidence.
5. **Metric `descartes_por_colision`** and a test demanding 0.
6. **Epoch with chain of custody** (jump signed by the previous one).

## 8 · What remains open

1. **Recovery epoch with a lost key.** Without consensus it is an operator decision,
   and today the shipowner root is not designed to sign it. **It has to be decided
   whether to add it.**
2. **Resolving the good branch.** The design leaves the gap explicitly: it is profile
   policy (`conflicto`). Today `fusion.rs` has `UltimoPorEpoch`
   (`ultimo_gana`/`ultimo-epoch`), `PrimeroPorEpoch` (`primero_gana`/`primero-epoch`)
   and `RequiereOperador` (the default: an unknown label falls here, it does not
   activate merges by accident). The explicit `por_rama` policy (decided by the
   operator with a fact) is missing. [Updated 2026-12-29]
3. **Compaction with two branches.** The rule "do not delete the last fact of the
   series" has to be extended: **the last of each branch cannot be deleted either**.
