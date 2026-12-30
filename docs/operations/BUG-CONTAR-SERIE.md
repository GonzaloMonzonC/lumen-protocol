# The `contar_serie` / `leer_serie` bug — closed at the root

> 2026-11-26. The failure that appeared **three times** in a single session.

[Español](BUG-CONTAR-SERIE_ES.md)

---

## 1 · What was happening

`contar_serie` and `leer_serie` only looked at the **main** branch (instance `""`):

```rust
.get(NS_HECHOS, &subs(nodo, serie, n, ""))   // ← instancia ""
```

The facts that arrive from a node with identity go in **its** instance (`inst-A`, `hub`,
`inst-B-A`, ...). So both returned **0** for real series.

## 2 · Why it is so dangerous

**It raises no error.** It returns a plausible number — `0` — and the caller concludes
*"there are no facts"*. There is no exception, no warning, no log.

It looks like a system that works and has no data.

## 3 · It failed three times in the same session

| # | Where | Symptom |
|---|---|---|
| 1 | `persistir_conflictos` | 3 conflicts → **1 stored**. They overwrote each other at `seq 0`. |
| 2 | `persistir_evento` (quarantine) | 5 events → **1 stored**. |
| 3 | Reading series for reconvergence | The hub **found nothing** to give another node. |

The first time it was fixed with a new function (`contar_serie_rama`). **The second and
third were the same bug again**, because the fix had been local and not at the root.

## 4 · The root fix

### `contar_serie`

Now it counts **occupied positions**, whatever the instance:

```rust
loop {
    if instancias_en_posicion(host, nodo, serie, n).is_empty() { break; }
    n += 1;
}
```

### `leer_serie`

Returns one entry per position: it prefers the main branch if it exists and, if not,
the first instance present.

### And a separate function for all branches

`leer_todas_las_ramas()` returns **all** the instances. Needed for split-brain: two
branches of the same node are 4 positions and 8 facts.

**Those two quantities are different on purpose:**

| Function | Returns |
|---|---|
| `contar_serie` | **positions** (4 in the two-branch example) |
| `leer_serie` | one per position (4) |
| `leer_todas_las_ramas` | **all** the branches (8) |
| `contar_serie_rama` | those of **one** instance |

## 5 · Verified

```
[OK] contar_serie cuenta los hechos de una instancia con identidad (antes: 0)
[OK] leer_serie devuelve los 10 (antes: vacío)
[OK] y la cadena verifica
[OK] la rama principal (instancia '') sigue contando bien
[OK] dos ramas: contar=4, leer_serie=4, todas_las_ramas=8
[OK] una serie que no existe sigue dando 0 (no un falso positivo)
```

**295 tests in `lumen-nodo`, all green.** None broken: the main branch — where the
existing tests' facts go — behaves the same.

## 6 · The lesson

**A failure that returns a plausible value is worse than one that throws.**

This one did not visibly break anything: it made the system believe there was no data.
And that is why it came back three times — each time I fixed it where the symptom was
seen, not where the cause was.

What would have prevented the three: **a single function**, or names that do not invite
confusion. `contar_serie` vs `contar_serie_rama` look too much alike.

## 7 · What is still pending

**The partition test does not work yet.** The root fix was a necessary condition, but not
sufficient: the hub does not respond to the series request and I have not managed to see
why (its output is not captured in the test).

That remains **parked**, with the `reunir` mode's code saved aside.

The partition is the paper's scenario and **it is not tested**. Saying it is part of the
project's state.
