# DDP over real QUIC — verified

> 2026-11-24. Closes point 3: the protocol stops being only tested in memory
> and **travels over a TLS 1.3 socket**.
> Test: `tests/quic_e2e.rs`.

[Español](DDP-QUIC-E2E_ES.md)

---

## 1 · What changes

| Before | Now |
|---|---|
| DDP messages built and passed in memory | **Real QUIC server and client** |
| No TLS | **TLS 1.3 with certificate and fingerprint pin** |
| "the protocol is correct" | **"the protocol works over the wire"** |

## 2 · Result

```
E2E POR QUIC REAL — 200 muestras por un socket TLS 1.3
[OK] servidor QUIC escuchando en 127.0.0.1:53640 (huella 91e36e55845dbd9b...)
[OK] cliente conectado por TLS 1.3
[OK] el barco envia 200 mensajes por el cable
[OK] el hub guarda y verifica por QUIC -> 200 muestras, 4 sellos
```

The whole flow, no shortcuts: the boat signs the seals, sends them over QUIC, the
hub receives them, **verifies the fleet** and stores them.

## 3 · Three API failures that appeared

None was the protocol's: all three were **misusing `lumen-znet`**. And all three
would have given a system that "seems to work" and loses data.

### 3.1 `pump()` returns 0 both on "no data" and on EOF

The server closed the connection on the first read with no data. The client saw
`connection lost` and everything remaining was lost.

**Rule:** you cannot use `pump`'s 0 to decide the end. You have to count what has
been received and stop when it is all there (or after consecutive attempts with no
data).

### 3.2 `recv_circuit()` is not the input queue

`pump()` puts messages with `push_incoming`, which is read with **`recv()`**.
`recv_circuit()` reads the **output** queue (what is answered).

Symptom: the counter said *"recibidos=200"* and the list came out **empty**. A
system that reports success and processes nothing.

### 3.3 `reply()` already queues; going through `push_incoming` duplicates

The first attempt sent **400 messages** instead of 200, because I put the facts in
the input queue and then re-queued them as answers.

## 4 · What this shows and what it does not

**Shows:**
- The protocol travels over QUIC with TLS 1.3.
- Fleet verification works on data coming from a socket.
- The 200 facts arrive, verify and are stored.
- The certificate fingerprint pin works (client and server recognise each other).

**Does not show yet:**
- **Latency or throughput.** There is no measurement of how long it takes over the wire.
- **Packet loss and reconnection.** QUIC handles them, but here they are not forced.
- **Several nodes at once.** It is one boat and one hub.
- **Long outages.** The paper's scenario is 6 h without coverage; here everything is
  sent at once.

## 5 · State of the set

| Piece | Status |
|---|---|
| Real Ed25519 signature | ✅ |
| 4 profiles from file | ✅ |
| LMDB persistence | ✅ survives restart |
| Transport by `lumen-znet` (memory) | ✅ |
| **Transport by QUIC + TLS 1.3** | ✅ **200 real messages** |
| Double defence (chain + seal) | ✅ |
| Idempotency | ✅ |
| Fleet verification | ✅ 5 cases |

**174 tests, all green.**

## 6 · What is left

1. **Measure over the wire.** How long it takes to send 21,600 samples from a real
   boat. That is the number that says whether the 6 h outage is resolved in seconds
   or in minutes.
2. **Split-brain.** Neither tested nor designed.
3. **Compaction on disk.** Tested in Python, not in LMDB.
4. **Partial replica** for large swarms.
