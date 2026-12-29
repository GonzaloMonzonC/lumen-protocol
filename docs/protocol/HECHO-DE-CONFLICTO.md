# Conflict fact — from in-memory detection to persistent evidence

> 2026-11-26. Third piece of the reconvergence design.
> Code: `lumen-nodo/src/conflicto.rs`

[Español](HECHO-DE-CONFLICTO_ES.md)

---

## 1 · The hole it closes

Smith, in the design review:

> *"Without an explicit conflict fact, **the union is a silent loss**."*

The system already **detected** conflicts and the two branches coexisted. But that
detection lived **only in memory**, in a `Vec` of the reception summary:

```rust
pub detalle_conflictos: Vec<Conflicto>,   // ← se perdía al reiniciar
```

**A conflict that is forgotten on restart is almost as bad as a discarded one:** the
operator can no longer audit what happened.

## 2 · What it is now

A normal fact — signed, chained, in its own series `conflictos` — with all the
evidence readable:

```
motivo=recurso-disputado;
clave=DRON-1:reserva:0;
rama_a=inst:inst-A hash:0f1adefacf3b806a... epoch:0;
rama_b=inst:inst-B hash:fb9869b3b9dc15d1... epoch:0;
pendiente=operador:true
```

**It reads without tools.** Whoever consults the series sees directly what happened,
with the two hashes of the two branches.

## 3 · Four reasons, and who decides each one

| Reason | Needs operator? | Why |
|---|:---:|---|
| `valores-incompatibles` | ❌ can have a rule | two values, neither more true |
| `recurso-disputado` | ✅ **yes** | *"converges to double assignment"* (Smith) |
| `decision-seguridad` | ✅ **yes** | an executed turn is not rewritten |
| `epoch-sospechoso` | ✅ **yes** | can be a reinstall or an attack |

**Three of the four require a human.** It is not excess of prudence: it is that
resolving them with an automatic rule produces a state that is **incorrect but
convergent**, which is worse than a divergent one.

## 4 · What it does NOT do

**It does not resolve the conflict.** It does not choose a winner. It only leaves a
signed record.

That is exactly what the design asks for:

> *"Semantic conflict = explicit fact + quarantine, **never a silent loss**."*

The resolution, if any, will be **another fact** that references it. **Nothing is
rewritten.**

## 5 · Verified — and a test that had to be redone

```
[OK] las DOS ramas siguen ahi (no se descarta nada)
[OK] el conflicto queda como hecho firmado (motivo: recurso-disputado)
[OK] los conflictos se encadenan como cualquier serie
[OK] tras cerrar y reabrir, el conflicto sigue: 1 hecho(s)
[OK] y se puede leer el motivo: Some(RecursoDisputado)
[OK] la firma sigue valida tras el disco
```

**The restart test was wrong and was redone.** The first version used `MemoryHost`,
which **does not persist between processes**: the test said *"survives the restart"*
but tested nothing. It was rewritten with **real LMDB**: store, close the handle,
reopen.

That is exactly the kind of test that gives false confidence. It is written down.

## 6 · Design state

| Piece | Status |
|---|---|
| **Typed facts** | ✅ |
| **Recalculable digest** | ✅ |
| **Explicit conflict fact** | ✅ |
| Epoch quota (quarantine) | ⬜ |
| Per-resource ownership (escrow) | ⬜ months |

**263 tests in `lumen-nodo`, all green.**

## 7 · What is still missing for full reconvergence

- **For the hub to emit the conflict fact automatically** when it detects one.
  Today the function exists and is tested; it needs hooking to `recibir_hechos`.
- **Quarantine**: today the conflict is recorded, but the disputed resource is still
  in play. It needs marking as blocked until an operator decides.
- **Escrow**: the mechanism that would avoid the conflict at the root (a single
  emitter per resource). It is months, not weeks.
