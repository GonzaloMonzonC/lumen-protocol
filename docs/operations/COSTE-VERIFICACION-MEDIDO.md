# Real cost of verifying — the bottleneck of a ledger

> 2026-11-24. Measured on the PC (i7-10510U, 8 threads). What verifying signed facts
> really costs, and what is needed for a ledger of millions of users to be feasible.

[Español](COSTE-VERIFICACION-MEDIDO_ES.md)

---

## 1 · The datum that matters

| Facts | Verify all signatures | Chain + seals |
|---:|---:|---:|
| **21,600** (one boat, 6 h) | **1.6 s** | **0.6 s** |
| 240,000 (40 boats) | 18.3 s | 7.0 s |
| 1,000,000 | 76.6 s | 29.2 s |
| 10,000,000 | **12.7 min** | **4.9 min** |

**Cost per fact:** ~76 µs verifying each signature, ~29 µs with chain + seals.

## 2 · The finding: the cost is NOT the signatures

Breakdown with 21,600 facts:

| Component | Time | µs/fact |
|---|---:|---:|
| Seals only (216 Ed25519 signatures) | 179 ms | **8.3** |
| **Chain only (21,600 chained SHA-256)** | **432 ms** | **20.0** |
| Chain + seals | 636 ms | 29.5 |

**The hash chain costs 2.4× more than all the block's signatures.**

That corrects a widespread intuition: it is not elliptic curve cryptography that
weighs, it is **chaining SHA-256 fact by fact**.

And it has a practical consequence: **optimising the signature is not much use**; what
would have to be optimised is the chain walk.

## 3 · Per-block signing: 3×, not 100×

| | Time (21,600) |
|---|---:|
| Sign per fact | 1,285 ms |
| Sign per block (216 seals) | 346 ms |

**3.7× when signing** (216 signatures instead of 21,600), but when **verifying** the
total gain is only 3× because the chain is paid the same.

That is: per-block signing **is still worth it** (boat: 21,600 signatures would be a lot
of battery), but **it is not the silver bullet** it seemed.

## 4 · Parallelism: 2.8× with 8 cores

The chain is sequential **within one series**, but **different series are independent**.
In a ledger, each account is a series.

```
100 series x 200 hechos = 20.000 hechos
  secuencial -> 2.449 ms
  paralelo   ->   874 ms   (2.8x)
  series verificadas OK: 100/100
```

**2.8× with 8 cores**, not 8×: threads are created per batch and that costs. But it is
real gain and without new dependencies (it uses `std::thread::scope`).

Implemented in `hechos_store::verificar_series_en_paralelo`.

## 5 · What it means for the ledger

With **sharding** (each node owning a range of accounts), parallelism is natural: each
node has many series and verifies them at once.

Estimate for a node with 100,000 accounts × 50 facts/day:

| | Facts | Time |
|---|---:|---:|
| One day of a node | 5,000,000 | **4.9 min** alone |
| With real parallelism (8 cores, 2.8×) | 5,000,000 | **~1.7 min** |

**Feasible**, provided that not everything is verified at once on receipt.

## 6 · The three possible strategies

1. **Verify in batches on receipt** — do not block reception.
2. **Verify in parallel per series** — already implemented, 2.8×.
3. **Verify deferred**: accept marking "unverified", verify in the background, and
   **do not serve** an unverified fact to whoever asks for it.

3 is the one that allows absorbing spikes, but it demands being able to answer "I do not
have it verified yet", which is one more state of the system.

## 7 · What has NOT been measured

- **On the NAS ARMv7.** The 76 µs are from the i7. On ARM the cost will be several times
  higher, and there the chain will weigh even more.
- **Verification during reception** with concurrent load: here isolation is measured, not
  the hub serving 40 boats and verifying at the same time.
- **Cost of storing** (LMDB) separated from that of verifying.

## 8 · Conclusion

**The system is feasible for a ledger**, but not because of per-block signing: because
of **sharding + parallelism + deferred verification**.

And the datum that changes priorities: **what is expensive is the hash chain, not the
signatures**. Any future optimisation should start there.
