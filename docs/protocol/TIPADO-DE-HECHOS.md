# Typed facts — the piece that makes reconvergence real

> 2026-11-26. First implemented piece of the reconvergence design.
> Code: `lumen-nodo/src/replicacion.rs` (`TipoHecho`), format **v3**.

[Español](TIPADO-DE-HECHOS_ES.md)

---

## 1 · Why it is needed

Poli, in the design review:

> *"If you treat all facts as equal, you will have orphan facts that nobody knows
> whether they matter. **Without typing, the separation is cosmetic.**"*

All facts weighed the same: telemetry, an airspace reservation and a flight-mode
change were treated alike. Reconvergence cannot decide what to do with a fact if it
does not know **what kind of fact it is**.

## 2 · The four types

| Type | Convergence | Example |
|---|---|---|
| **`Idempotente`** | simple union, the new one replaces | *"the battery is at 47%"* |
| **`Conmutativo`** | union, the order does not matter | counters, flight hours |
| **`RecursoExclusivo`** | **explicit conflict** | *"I reserve this volume of air"* |
| **`ConRevision`** | **commit + revocation** | *"switch to RTH mode"* |

```rust
TipoHecho::Idempotente.converge_solo()       // true
TipoHecho::Conmutativo.converge_solo()       // true
TipoHecho::RecursoExclusivo.converge_solo()  // false
TipoHecho::ConRevision.converge_solo()       // false
```

**An exclusive resource and a security decision do not converge on their own.** If
they did, the system would converge to an **incorrect** state — what Smith called
*"a successful divergence"*.

## 3 · The decision that matters: the type is SIGNED

**The type is part of the canonical content of the v3 fact.** If it were not, someone
could turn a telemetry fact into a security one **without invalidating the
signature**, and the convergence rule would obey it.

The test that shows it:

```
[OK] cambiar el tipo de v3 INVALIDA la firma
```

It is the security piece of the whole design. Without it, typing would be decorative.

## 4 · Why version 3 and not adding to v2

The v1 and v2 facts **are already signed** without the type field. Adding it to the
signed content of v2 would have invalidated **all existing facts**.

| Version | Instance | Epoch | Type |
|---|:---:|:---:|:---:|
| v1 | — | — | — |
| v2 | ✅ | ✅ | — |
| **v3** | ✅ | ✅ | ✅ |

**v1 and v2 are still read and verified.** They are not re-signed (that would destroy
immutability).

```
[OK] hecho v1 sigue verificando
[OK] hecho v2 sigue verificando
[OK] v1 y v2 conviven en el mismo store
```

## 5 · On-disk format

**One field** is added at the end of the line:

```
v2:   valor|prev_hash|firma|ts|clave|instancia|epoch
v3:   valor|prev_hash|firma|ts|clave|instancia|epoch|tipo
```

`desde_texto` accepts 5, 7 or 8 fields depending on the version. **Zero migration.**

## 6 · What is still missing

Typing is **one of the five pieces** of the design:

| From the design | Status |
|---|---|
| **Typed facts** | ✅ **done** |
| Recalculable digest between replicas | ⬜ |
| Explicit conflict fact | ⬜ |
| Epoch quota (quarantine) | ⬜ |
| Per-resource ownership (escrow) | ⬜ months |

**Typing alone does not do reconvergence.** It makes it *possible*: without it, the
rest would have nothing to decide on.

## 7 · What this does NOT change

- **There is no reconvergence yet.** The types are stored, but nobody uses them yet
  to merge two branches.
- **There is no escrow.** `RecursoExclusivo` marks that a fact needs an explicit
  conflict, but the ownership mechanism is not built.
- **Split-brain is just as well:** the two branches coexist and nothing is discarded.
  Typing does not touch that.
