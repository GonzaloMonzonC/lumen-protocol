# The "flow control" was not flow control: it was `MDB_MAP_FULL`

> 2026-11-24. Complete investigation of the fact losses at scale.
> **Conclusion: there never was a flow or network problem. The hub ran out of
> space in the LMDB map, and the error was discarded with a generic message.**

[Español](MAP-FULL-DIAGNOSTICO_ES.md)

---

## 1 · The symptom, measured

| Boats | Samples | Expected | Accepted | "Lost" |
|---:|---:|---:|---:|---:|
| 2 | 12,000 | 24,000 | 24,000 | 0 |
| 20 | 6,000 | 120,000 | 120,000 | 0 |
| 20 | 12,000 | 240,000 | **177,709** | 62,291 |
| 40 | 6,000 | 240,000 | **204,072** | 35,928 |

It looked as if the sender was saturating the receiver. **That was false.**

## 2 · The investigation, and the two wrong diagnoses

### 2.1 Asking Poli and Zalo

Both were clear and both pointed at the wrong place:

- **Poli:** *"your `poll()` collapses three states into one: `recibidos==0` does
  not distinguish empty from closed"*. True, and it was a real API bug — but it
  **did not cause the losses**.
- **Zalo:** *"it is not flow control losing data; it is an early orderly close from
  your logic"*. Also true as a principle, and also pointing elsewhere.

Both said something valuable: **QUIC does not lose bytes silently**. If something
is lost, it is because someone closed. They were right — but the close was not
mine.

### 2.2 What I tried and did not work

| Attempt | Result |
|---|---|
| 256 windows with batched ACK | 177k → 204k. Better, not resolved |
| Draining channels during `accept` | **Worse**: it blocked the acceptor (18k of 120k) |
| Raising `worker_threads` from 2 to cores | No effect |
| Accepting connections in parallel | Necessary, but not enough |

All of that was real improvement. **None of it was the cause.**

## 3 · The cause, found by instrumenting

When the hub reported the **real error** instead of a generic one:

```
BARCO 17 recibidos=12000 aceptados=2 rechazados=11998
    motivo=guardar: LMDB put: MDB_MAP_FULL: Environment mapsize limit reached

BARCO 20 recibidos=12000 aceptados=0 rechazados=12000
    motivo=guardar: LMDB commit(set): MDB_MAP_FULL
```

**`recibidos=12000`.** The facts **all arrived**. What failed was **saving them**.

The hub had `LUMEN_LMDB_MAPSIZE_MB=64`. 240,000 facts do not fit in 64 MB.

## 4 · The real bug: the error was discarded

In `hechos_wire.rs`:

```rust
// BEFORE
if hechos_store::guardar(host, &h).is_err() {
    r.rechazados += 1;
    r.primer_motivo.get_or_insert_with(|| "no se pudo guardar".into());
}
```

**The LMDB error was thrown away.** `MDB_MAP_FULL` — which says exactly what is
happening and how to fix it — became *"no se pudo guardar"*. That sent the
investigation towards the network for hours.

```rust
// NOW
if let Err(e) = hechos_store::guardar(host, &h) {
    r.rechazados += 1;
    r.primer_motivo.get_or_insert_with(|| format!("guardar: {e:?}"));
}
```

## 5 · The result

With `MAPSIZE=2048`:

| Boats | Samples | Facts | Accepted | Rejected |
|---:|---:|---:|---:|---:|
| 20 | 12,000 | 240,000 | **240,000** | **0** |
| 40 | 6,000 | 240,000 | **240,000** | **0** |
| **40** | **12,000** | **480,000** | **480,000** | **0** |

**480,000 facts, zero losses, 70 seconds.** With 40 boats at once.

## 6 · The `connection lost` that remain are NOT loss

Some boats show:

```
BARCO 21 recibidos=12000 aceptados=12000 rechazados=0
    error=QUIC read: connection lost
```

Read carefully: **it received 12,000, accepted 12,000, rejected 0**. The warning
fires when the boat closes its side after receiving its final ACK. It is cosmetic;
the fact is that nothing is lost.

## 7 · What was fixed along the way (and is worth it)

Although they were not the cause, these improvements are real and stay:

1. **`aceptar_conexion()`** — the hub accepts in parallel. Without this, with 20
   connections, the hub got stuck waiting for streams.
2. **Per-window ACK** — the sender does not fill the QUIC window.
3. **Streaming per channel** — the network thread does not accumulate facts.
4. **`workers_quic()`** — runtime threads by core count, not a fixed 2.
5. **The LMDB error is propagated** — the most important change of all: the
   diagnosis came from this.

## 8 · The lesson

**A generic error message can cost hours of investigation in the wrong
direction.**

`"no se pudo guardar"` looked like a reasonable precaution: not exposing internal
details. In reality it hid `MDB_MAP_FULL`, which literally said what the problem
was and what to do.

And a second one: **asking other agents helps, but none of them had the decisive
data**, because the data was in an error I was throwing away. Instrumentation was
worth more than any opinion.

## 9 · What remains

1. **The hub's `MAPSIZE` must be sized to the expected volume**, not be a fixed
   value. With 40 boats × 21,600 facts more will be needed.
2. **`MDB_MAP_FULL` should be an explicit system error**, with its own name, not a
   string inside a nested `Host(...)`.
3. **The `Vacio | Cerrado` distinction in `poll()`** was resolved later:
   `lumen_znet::Lectura` (`Vacio | Datos | Cerrado`) and `poll_estado`/`pump_estado`
   in `quic_backend.rs` (verified 2026-12-17; Poli pointed it out and was right).
   _(It used to say «sigue pendiente».)_
4. **Stop throwing away errors in generic messages** in the rest of the code.
