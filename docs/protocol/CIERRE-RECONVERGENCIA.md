# Closing reconvergence — and the bug that appeared while closing it

> 2026-11-26. Last two pieces wired: quarantine persisted and digest in use.
> **And in the process a real production bug appeared.**

[Español](CIERRE-RECONVERGENCIA_ES.md)

---

## 1 · What was closed

### Quarantine persisted

Quarantine lived in memory: on restart, the node **forgot which branches it had set
aside** and admitted them again without review. **The same mistake we fixed with
conflicts**, one level up.

Now it is a **series of facts** (`cuarentena`), like everything else:

```
accion=apartar; motivo=epoch 0 -> 9999: salto de 9999, cota 1...
accion=liberar; motivo=revisado por operador
```

Advantages of it being a series and not a separate table:

- It is stored in the PDB/LMDB **like everything else**.
- It remains **signed and chained**: nobody deletes a quarantine without it showing.
- There is **history**: when it was set aside and when it was released.

`reconstruir()` walks the events and keeps the last per branch: if a branch was set
aside and later released, **it is not in quarantine**.

### Digest in use

`digest_de_rama()` and `comparar_digest()` compute the digest **in the node**, not only
in tests. Two nodes exchange 32 bytes and know whether they materialised the same.

## 2 · THE PRODUCTION BUG

And this is the finding of the day.

### Symptom

The test said: **5 quarantine events, only 1 stored.**

### Cause

```rust
let seq = hechos_store::contar_serie(host, nodo, SERIE_CUARENTENA);  // ← MAL
```

`contar_serie` counts the **main** branch (instance `""`):

```rust
.get(NS_HECHOS, &subs(nodo, serie, n, ""))   // ← instancia ""
```

But the events are stored in the node's instance (`"hub"`). So `contar_serie` returned
**0 always**, and **all events were written at `seq 0` and overwrote each other**.

**Five quarantine events, one stored. The other four, lost in silence.**

### Scope

The same bug was in **`persistir_conflictos`**: the conflicts were also written at
`seq 0`. **If there were three conflicts, only the last remained.**

It is exactly the kind of failure the design wanted to avoid: *"never a silent
loss"*.

### Fix

New function `contar_serie_rama(host, nodo, serie, instancia)`, and both calls fixed.

```
antes:  5 eventos -> 1 guardado
ahora:  5 eventos -> 5 guardados y encadenados
```

## 3 · The lesson, which has already appeared twice

**`contar_serie` and `leer_serie_de_rama` do not look at the same thing.**

- `contar_serie` → main branch (instance `""`)
- `leer_serie_de_rama` → the instance you ask for

Confusing them **fails silently** with a plausible value (0). It raises no error,
gives no warning: it simply writes over the previous one.

It already happened to me once in a test (and I blamed a write bug). The second time
it was **production code**.

There should be a single function, or a name that does not invite confusion. It is
noted.

## 4 · Three badly posed tests, corrected

While closing, three tests appeared that failed **for being badly written**, not for
the code:

| Test | What it thought | Reality |
|---|---|---|
| "different order → same digest" | B received backwards and would store everything | The chain **rejects** a fact without its predecessor. Correct. |
| "20 facts → 20 keys" | each fact is a key | The 20 were from the same key: **1 key**. Correct. |
| "quarantine series" | — | The real `contar_serie` bug |

**The first two were my wrong expectations.** The third was a real bug. Telling them
apart is what costs.

## 5 · Verified

```
[OK] tras 'reiniciar', la rama sigue apartada
[OK] tras liberar, la rama vuelve a operar
[OK] 5 eventos de cuarentena encadenados y verificados
[OK] un hecho sin su predecesor se RECHAZA (correcto)
[OK] en orden, entran los 3
[OK] digests distintos -> divergencia
[OK] comparar consigo mismo no da falso positivo
[OK] mismo conjunto -> mismo digest
[OK] y derivar no depende del orden del vector
```

**290 tests in `lumen-nodo`, all green.**

## 6 · Final state of the reconvergence design

| Piece | Built | Wired |
|---|:---:|:---:|
| Typed facts | ✅ | ✅ |
| Recalculable digest | ✅ | ✅ |
| Conflict fact | ✅ | ✅ |
| Epoch quota | ✅ | ✅ |
| Quarantine persisted | ✅ | ✅ |

**The five pieces of the design are built and in use.**

## 7 · What is still not there

- **`sim_flota` does not use `recibir_hechos_con_cota`.** The simulation fleet still has
  no quota or persisted conflicts.
- **Escrow does not exist.** Nothing prevents two branches reserving the same resource:
  it is detected and recorded, but not prevented.
- **Full reconvergence is not there.** The pieces allow **detecting** and **recording**;
  the automatic merge of two branches has not been written.
- **Soak of 40 drones.** Smith warned that symmetric partitions are the easy ones and
  that only weeks of real testing say anything.
