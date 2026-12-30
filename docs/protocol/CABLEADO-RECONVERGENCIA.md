# Wiring — the four pieces now talk to each other

> 2026-11-26. Closes the reconvergence design: the pieces were tested separately,
> but not connected.

[Español](CABLEADO-RECONVERGENCIA_ES.md)

---

## 1 · What was missing

| Piece | Tested | Was it used? |
|---|:---:|---|
| Typed facts | ✅ | yes, when creating new facts |
| Recalculable digest | ✅ | **only in tests** |
| Conflict fact | ✅ | **no, nobody emitted it** |
| Epoch quota | ✅ | **no, nobody checked it** |

**Three of four pieces were in the drawer.** It is the classic pattern: correct code
that never runs in production.

## 2 · What was connected

### Quota at reception

`recibir_hechos_con_cota(...)` checks the epoch **before storing**:

```rust
if let Some(cota) = cota {
    let veredicto = cota.revisar(epoch_previo, h.epoch);
    if veredicto.va_a_cuarentena() {
        r.en_cuarentena += 1;
        r.cuarentena.push((h.instance_id.clone(), veredicto.motivo()));
        continue;   // NO se guarda
    }
}
```

**Before storing, not after:** a fact with an impossible epoch that reaches the store
can no longer be evicted without violating "never delete".

### Conflicts persisted

`persistir_conflictos(...)` turns the `Vec<Conflicto>` of the summary into signed facts
in the `conflictos` series, chained like any other series.

**That was the hole:** the summary is memory; on restart, the conflicts disappeared.

`ResumenRecepcion` gains two fields:

```rust
pub en_cuarentena: usize,
pub cuarentena: Vec<(String, String)>,   // (instancia, motivo)
```

## 3 · The three bugs that appeared when wiring

And this confirms the pattern: **bugs appear when joining, not when building.**

### Bug 1 — `aceptados=1` but `guardados=0`

The test said the fact was accepted... and the store was empty. **The worst kind of
bug:** it reports success and stores nothing.

**It was the test's, not the code's:** `contar_serie` looks in the main branch
(instance `""`), and the fact went to `inst-A`. The fact **was** stored.

Lesson: `contar_serie` and `leer_serie_de_rama` do not look at the same thing.
Confusing them gives a false negative that looks like a write bug.

### Bug 2 — every conflict came out as `decision-seguridad`

In `persistir_conflictos` the type was passed **fixed**:

```rust
let tipo = TipoHecho::ConRevision;   // ← SIEMPRE
let motivo = motivo_de(c, tipo);
```

So **a disputed resource reservation was classified as a security decision**. Real
consequence: the urgent goes to the slow queue, and the operator looks at what does
not matter first.

**Fix:** `Conflicto` now carries the `tipo` of the fact that clashed, and the real one
is used.

```
antes:  DRON-1:reserva:0 -> motivo Some(DecisionDeSeguridad)
ahora:  DRON-1:reserva:0 -> motivo Some(RecursoDisputado)
```

### Bug 3 — `Conflicto` without the type field in 4 places

The tests and `conflicto.rs` itself built `Conflicto` without `tipo`. It does not
compile, but **if it had been fixed with `Default`** it would have silently put in a
wrong type. It was filled in by hand.

## 4 · Verified

```
[OK] el epoch fuera de cota NO llega al store
[OK] la rama queda anotada para cuarentena
[OK] sin cota, un epoch alto se acepta (compatibilidad)
[OK] epoch normal: aceptados=1 guardados=1
[OK] conflictos persistidos como hechos: 1
[OK] y se pueden releer del store: 1 hecho(s)
[OK] tras 'reiniciar', 1/1 conflictos siguen legibles
[OK] la cadena de conflictos verifica
```

**284 tests in `lumen-nodo`, all green.**

The quota is **optional** (`None` = previous behaviour): it does not break whoever
does not use it.

## 5 · What is still not there

- **Quarantine is not persisted.** It lives in the `ResumenRecepcion` of that call.
  If the node restarts, it forgets which branches it had set aside — **the same mistake
  we fixed with conflicts**, now one level up.
- **`sim_flota` does not use `recibir_hechos_con_cota`.** The simulation fleet still
  has no quota.
- **Escrow still does not exist.** Resource conflicts are detected and recorded, but
  nothing prevents two branches reserving the same resource.

## 6 · State of the reconvergence design

| Piece | Built | Wired |
|---|:---:|:---:|
| Typed facts | ✅ | ✅ |
| Recalculable digest | ✅ | ⬜ only in tests |
| Conflict fact | ✅ | ✅ |
| Epoch quota | ✅ | ✅ |

**The digest still needs wiring** and quarantine needs persisting. The rest is in use.
