# Inclusion proof (Merkle) — proving a fact without handing over the record

> 2026-11-26. Last piece missing for the cryptocurrency scenario.
> Code: `lumen-nodo/src/merkle.rs`

[Español](MERKLE-PRUEBA-INCLUSION_ES.md)

---

## 1 · The problem it solves

The hash chain proves **completeness**: that no fact is missing. But to check it you
have to have **the whole series**.

- A boat with 21,600 facts: feasible.
- A ledger with a million facts: **not**.

Merkle adds **inclusion proof**: showing that ONE fact is in the record **without
handing over the record**.

## 2 · Measured with the boat's real facts

```
21.600 hechos firmados y encadenados:
  árbol construido en      1,17 s
  prueba generada:         15 hashes = 975 bytes
  serie completa sería     1.382.400 bytes
  AHORRO:                  1417x
  la prueba verifica en    676 µs
```

**Proving that fact 12,345 is in the record costs 975 bytes instead of 1.38 MB.** And
it verifies in under a millisecond.

## 3 · It is logarithmic, not linear

| Facts | Proof size |
|---:|---:|
| 100 | ~7 hashes (~455 B) |
| 21,600 | **15 hashes (975 B)** |
| 1,000,000 | ~20 hashes (~1.3 KB) |

Doubling the facts adds **one hash** to the proof. That is the property that makes a
ledger feasible: the proof does not grow with the record.

## 4 · What was checked that CANNOT be done

| Attack | Result |
|---|---|
| Change the fact and prove it | ❌ does not verify |
| Change a sibling hash on the path | ❌ does not verify |
| Delete a fact from the middle | ❌ the root changes |
| Prove a later fact against the original root | ❌ does not verify |
| Reorder the series | ❌ different root |
| Use a proof from another tree | ❌ not valid |
| Index out of range | no proof |

## 5 · A security decision worth explaining

**With an odd number of nodes, the last one goes up as is. It is NOT duplicated.**

Bitcoin does duplicate the last node, and that allowed **CVE-2012-2459**: two
different sets of transactions produced the **same root**, so an attacker could slip
in a different block that validated the same.

This implementation does not duplicate, and there is a test that shows it: 5 leaves
and 5+duplicate give **different** roots.

A **`\x1f` separator** is also used between the two children of an internal node.
Without it, `hash("ab" + "c")` and `hash("a" + "bc")` would collide.

## 6 · What Merkle does NOT prove

This matters as much as what it does prove. **Merkle proves inclusion, not
authorship.**

| Question | Who answers it |
|---|---|
| Is any fact missing? | Hash chain |
| **Is this concrete fact there?** | **Merkle, without giving everything** |
| Did the right one sign it? | Ed25519 |
| Is the key from my fleet? | Certificate against the shipowner root |
| Did they rebuild the history from scratch? | Epoch custody |

**Five different checks.** None replaces the others.

## 7 · State of the cryptocurrency scenario

| Requirement | Status |
|---|---|
| Immutable append-only | ✅ |
| Double spending (detection by resource) | ✅ |
| **Inclusion proof** | ✅ **now** |
| Consensus | 🔵 not in the core (decision taken) |

**No technical requirement is left pending** of those the scenario study marked for
cryptocurrency.

## 8 · Over the wire (closed)

The proof is requested and returned over DDP with two messages, again with a prefix
inside `DATA` so as not to touch the five types fixed in the spec:

```
PETICIÓN    PROOF|<serie>|<seq>
RESPUESTA   PROOFR|<raiz>|<indice>|<total>|<hoja>|<h>:<0|1>,...
```

The `0`/`1` of each sibling says whether it goes on the left or the right: without
that the proof cannot be recomposed.

**Measured end to end** (`tests/merkle_cable.rs`):

| | |
|---|---:|
| Request | **16 bytes** |
| Response for 300 facts | **747 bytes** (9 hashes) |
| Response for 5,000 facts | **1,017 bytes** |
| Whole series of 5,000 over the wire | **1,107,716 bytes** |
| **Saving** | **1089×** |

And the verifier **does not receive the facts**: only the 9 hashes of the path.

Also checked that a proof **tampered with on the wire** does not verify, neither by
changing the leaf nor by changing a sibling on the path.

The tree is now built from the **real store** (`hechos_store::arbol_de_serie` and
`prueba_de_hecho`), not from loose hashes.

## 9 · What is still pending

- **Published root**: for it to be worth anything, the root has to be somewhere the
  verifier does not control. If the same node serves it, the proof is only worth
  against that node — which the signature already guaranteed.
- **Persisting the tree**: today it is rebuilt from the series. For 21,600 facts it
  takes 1.17 s (acceptable); with a million it would have to be built by blocks.
