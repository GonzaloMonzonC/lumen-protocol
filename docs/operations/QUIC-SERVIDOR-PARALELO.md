# Parallel QUIC server — from 10 to 40 boats

> 2026-11-24. Closes the limit that was blocking the fleet: the hub now accepts
> connections **in parallel**.
> Code: `src/quic.rs` (`aceptar_conexion`, `aceptar_stream`) ·
> `lumen-nodo/src/bin/sim_flota.rs`

[Español](QUIC-SERVIDOR-PARALELO_ES.md)

---

## 1 · The limit there was

With `QuicEndpoint::accept()` the hub held **10 boats** and from there it stalled:

```
20 barcos -> el hub acepto 2 y se quedo 30 s bloqueado
```

**The cause:** `accept()` does `accept_bi()`, which waits for the client **to open a
stream**. And it serves **one connection per call, blocking**. While it waited for data
from one boat, the others got `ConnectionRefused`.

## 2 · The new piece

```rust
// Devuelve en cuanto termina el handshake, SIN esperar stream.
let conexion = ep.aceptar_conexion()?;
// El stream se acepta despues, cuando el cliente lo abra.
conexion.aceptar_stream()?;
```

Two methods, neither breaks what there was:

| Method | What it does |
|---|---|
| `QuicEndpoint::aceptar_conexion()` | handshake and returns, without stream |
| `QuicTransport::aceptar_stream()` | waits for the first stream |
| `QuicTransport::tiene_stream()` | is there a stream already? |
| `QuicEndpoint::accept()` | **unchanged**, still waits for stream |

`accept()` is kept intact: whoever uses it today (tests, E2E) does not notice.

## 3 · The three corrections that were needed afterwards

Accepting in parallel uncovered three more failures. All three were the simulation's,
and all three are lessons for the real code.

### 3.1 A `break` that did not exit the right loop

On finding `FIN`, the hub **cut the queue draining**. The messages that came in the same
batch after `FIN` were left undrained and lost in silence.

```rust
// mal:  if es_fin { break; }
// bien: if es_fin { fin = true; continue; }  // seguir vaciando
```

From 1008 to 1192 facts. Better, but still losing.

### 3.2 The boat died before the hub read it

**This was the main cause.** The boat process finished, its socket closed and the hub
kept what it had time to read.

**The solution is an ACK:** the hub answers `ACK <n>` and the boat **waits** before
exiting. Measured: from 1192 to **2000 of 2000**.

It is the usual pattern in reliable protocols: **the sender does not close until the
other confirms it received.**

### 3.3 Joining the threads turned the loop sequential

First version of the fix: launch a thread per connection but do an immediate `join()`.
That **cancels the parallelism**: the next `accept` does not arrive until the current
boat finishes.

The `JoinHandle`s are stored and joined **at the end**, after accepting all.

## 4 · Measured result

| Boats | Facts | Received | Accepted | Time |
|---:|---:|---:|---:|---:|
| 20 | 2,000 | **2,000** | **2,000** | **0.53 s** |
| **40** | 4,000 | **4,000** | **4,000** | **1.17 s** |

With 20 the time goes from **30 s stalled to 0.53 s**. And with 40 boats, 4,000 facts,
zero rejections, zero losses.

Before the change: 10 boats as ceiling. **Now 40, and the new limit has not been looked
for.**

## 5 · Verified

- `lumen`: **183 tests green** (includes the QUIC ones, unchanged).
- `lumen-nodo`: **202 tests green**.

`accept()` did not change, so `quic_e2e`, `flota_multinodo` and the others keep passing
without touching them.

## 6 · What remains

1. **Look for the new ceiling.** 40 works; 100 and 500 have not been tested. The limit
   should now be CPU or ports, not the design.
2. **The ACK goes on circuit 0 by hand.** It works, but the hub should answer on **the
   same circuit** each message arrived on. Today there is one circuit per connection and
   it does not matter; with several, it would be a bug.
3. **Store while receiving.** The hub accumulates the messages in memory and stores them
   at the end of each connection. With 40 boats × 100 facts it is 4,000 facts in RAM:
   fine. With 40 × 21,600 it would be 864,000, and there it would weigh.
4. **Fleet certificate verification** against the shipowner root: the simulation boats
   carry no certificate, so it is not checked.
