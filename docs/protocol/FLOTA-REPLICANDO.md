# Fleet replicating — boats that write and converge on a hub

> 2026-11-24. First full scenario of the paper: N boats write their logbook
> **and replicate it over QUIC** to a hub that verifies and stores.
> Code: `src/bin/sim_flota.rs` · Orchestrator: `experimentos/flota/flota_replicando.py`

[Español](FLOTA-REPLICANDO_ES.md)

---

## 1 · What is tested

Each boat is a **real process** that:

1. Writes its logbook to its LMDB, signed, with the `Escritor` that respects the
   profile (batch 64).
2. Opens a QUIC+TLS 1.3 connection to the hub, with fingerprint pin.
3. Sends each fact as a DDP message.
4. Sends `FIN` so the hub knows it is done.

The hub accepts, verifies (chain, signatures, fleet) and stores in its own LMDB.

## 2 · Measured results

| Boats | Samples | Expected | Accepted | Rejected | Result |
|---:|---:|---:|---:|---:|---|
| 3 | 50 | 150 | **150** | 0 | ✅ converges |
| 4 | 30 | 120 | **120** | 0 | ✅ converges |
| 5 | 20 | 100 | **100** | 0 | ✅ converges |
| 8 | 50 | 400 | **400** | 0 | ✅ converges |
| **10** | 50 | 500 | **500** | 0 | ✅ **converges** |
| 20 | 100 | 2000 | 190 | 0 | ❌ hub accepted only 2 |

**Up to 10 simultaneous boats, zero losses.** At 20 it fails — and it is not data
loss: the hub **does not get to accept** the connections.

## 3 · The limit found, and what it belongs to

**It is not the replication protocol's. It is the test server's.**

`QuicEndpoint::accept()` does `accept_bi()`, which waits for the client **to open a
stream**. And it serves **one connection per call**, blocking.

With 20 boats at once:

1. The boats take ~2 s to write their logbook before connecting.
2. The hub waits in `accept()` for the first.
3. Those arriving while the hub is busy get `ConnectionRefused`.
4. The orchestrator's retry resends them, but they take turns.
5. From ~15 onwards it stalls: the hub waits for connections that have given up.

**This does NOT invalidate replication.** The 10 boats that did connect sent
everything, without a rejection. What is missing is a server that accepts
connections **in parallel**, not one at a time.

## 4 · The three bugs that came up along the way

All three were mine, in the simulation binary. All three are lessons worth keeping
for the real code:

### 4.1 `pump()` returns `(sent, received)`

Not `(read, messages)`. Confusing the first value cut the connection **always**,
because the hub never has anything to send → 0.

```
antes:  recibidos=0   leidos=0
ahora:  recibidos=50  aceptados=50
```

### 4.2 There is no way to detect the end of sending

`pump()` returns 0 both on "no data" and on EOF. The hub cannot know when a boat has
finished.

**Solution: the boat sends an explicit `FIN`.** One more message, and the protocol
stops depending on guessing.

### 4.3 A retry's duplicate is not a loss

A boat that retries resends its facts. The hub sees them as **duplicates** (same
hash), not as accepted. Comparing "accepted == expected" gave false failures.

The correct check: **accepted + duplicates == expected**, and rejected == 0.

## 5 · What this shows

**The whole circuit works:** a boat writes signed, travels over QUIC with TLS, the
hub verifies the chain and the belonging, and stores it. Without losing anything.

**And it holds 10 at a time.** For the paper's scenario (a fleet of boats
replicating), that is a real result, not an in-memory simulation.

## 6 · What is missing to scale

1. **QUIC server that accepts in parallel.** Today `accept()` is sequential by
   design. It is the piece that blocks going beyond 10 boats.
2. **Retry with backoff in the node itself**, not in the orchestrator.
3. **The hub should store while receiving**, not at the end of each connection.
4. **Fleet verification at reception**: today the hub verifies chain and
   signatures, but does not check the certificate against the shipowner root because
   the simulation boats carry no certificate.

---

## 9 · Final scale reached (2026-11-26)

After the parallel QUIC server, the certificate acceptance and the automatic growth
of LMDB:

| Boats | Samples/boat | Facts | Accepted | Rejected |
|---:|---:|---:|---:|---:|
| 20 | 12,000 | 240,000 | **240,000** | 0 |
| 40 | 6,000 | 240,000 | **240,000** | 0 |
| **40** | **12,000** | **480,000** | **480,000** | **0** |

**480,000 facts from 40 boats at once, without a single loss.**

Requires `LUMEN_LMDB_MAPSIZE_MB` of at least 1024 (or automatic growth, which raises
the map when it fills). With 64 MB and no growth, the hub failed when storing and
**looked like** a network loss: it was `MDB_MAP_FULL`. See
[`MAP-FULL-DIAGNOSTICO.md`](../architecture/MAP-FULL-DIAGNOSTICO.md).
