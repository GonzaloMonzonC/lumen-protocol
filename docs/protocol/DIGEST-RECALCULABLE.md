# Recalculable digest — detecting that two replicas materialised differently

> 2026-11-26. Second piece of the reconvergence design.
> Code: `lumen-nodo/src/digest.rs`

[Español](DIGEST-RECALCULABLE_ES.md)

---

## 1 · Why it exists

Smith, in the design review:

> *"Being able to recalculate from scratch and compare the digest between replicas.
> **If you cannot recalculate, you do not have a CRDT, you have gossip with hope.**"*

The problem: even if the convergence function is pure, **the code that applies it
can have a bug**. A bad applier produces permanent, silent divergence — two nodes
with the same facts and different states, without noticing.

With a digest, it is detected on the spot.

## 2 · The three rules that make it deterministic

1. **The facts are sorted before deriving.** By `(nodo, serie, seq, instance_id)`.
   The arrival order **cannot** change the result: in a network packets arrive out
   of order.
2. **`BTreeMap` is used, not `HashMap`.** A `HashMap` iterates in a different order
   on each run and the digest would change by itself.
3. **The fact's type goes into the digest**, so that a change of convergence rule
   is visible.

**`ts` is not used** — node clocks are not synchronised. Smith said it: *"the
poison is NOW"*.

## 3 · What was checked

```
[OK] mismo conjunto en orden distinto -> MISMO digest
[OK] el diagnostico dice: iguales
[OK] recalcular desde cero == incremental
[OK] perder el hecho VIGENTE de una clave -> DIVERGEN
[OK] el digest senala la clave concreta: ["clave-3"]
```

And something the test uncovered and **which is worth being clear about**:

```
[OK] perder un hecho NO vigente NO cambia el estado (correcto)
```

**Deleting an intermediate fact does not alter the state.** For the state it is
correct: only the current one counts. But it means that **the digest does not
detect the loss of an intermediate fact** — and that **is not a failure**: that is
what the hash chain is for.

| Question | Who answers it |
|---|---|
| Is an intermediate fact missing? | **Hash chain** |
| Did two replicas compute the same? | **Digest** |
| Is this concrete fact there? | **Merkle** |

**Three different checks, three different mechanisms.** Confusing them is how you
end up with a system that says "all good" without having checked what matters.

## 4 · The diagnosis says WHICH key fails

*"They diverge"* is not enough. If the diagnosis does not point at the key, the bug
is undebuggable.

```
claves distintas: ["clave-3"]
solo en buena:    []
solo en mala:     []
```

With that, an operator knows exactly where to look.

## 5 · What this digest does NOT solve

- **It does not compare the set of facts.** Two nodes after a partition have
  different facts and **different digests**, and that is correct: they have not
  merged yet. Telling "divergence by bug" from "divergence by partition" requires
  comparing the facts too, and that will be done by reconvergence.
- **It does not resolve conflicts.** It derives a state with a simple rule (last by
  canonical order). The full design rule (epoch, explicit conflict, quarantine) is
  built on top.
- **It does not detect lost intermediate facts.** For that, the chain.

## 6 · Design state

| Piece | Status |
|---|---|
| **Typed facts** | ✅ |
| **Recalculable digest** | ✅ |
| Explicit conflict fact | ⬜ |
| Epoch quota (quarantine) | ⬜ |
| Per-resource ownership (escrow) | ⬜ months |

**252 tests in `lumen-nodo`, all green.**

With typing and digest, reconvergence already has something to lean on: it knows
**what class of fact** each one is, and it knows **how to detect** that two nodes
computed differently. What is missing is the merge itself.
