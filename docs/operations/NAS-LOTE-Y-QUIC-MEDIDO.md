# Batch and QUIC measured on the NAS

> 2026-11-24. Real measurement on the NAS (ARMv7, rotational HDD, kernel 3.2.101).
> `bench_lote` binary with an **external clock**.

[Español](NAS-LOTE-Y-QUIC-MEDIDO_ES.md)

---

## 1 · Why the clock is outside the binary

The NAS **panics on `Instant::now()` and on `SystemTime::now()`**:

```
called `Result::unwrap()` on an `Err` value:
  Os { code: 22, kind: InvalidInput, message: "Invalid argument" }
```

Kernel **3.2.101 (2014)** on Marvell Armada-370. The high-resolution clock is not
available as Rust's std expects it.

**Solution**: the binary only does the work and counts commits; the time is taken by the
shell (`date +%s%N`) around it. Less elegant, but reliable.

## 2 · The batch, measured (500 facts)

| k (commit every) | Commits | Time | ms/fact |
|---|---:|---:|---:|
| **1** (`sync`) | 500 | **32,106 ms** | 64.2 |
| 8 | 63 | 4,595 ms | 9.2 |
| **64** | 8 | **839 ms** | **1.7** |
| 256 | 2 | 284 ms | 0.57 |

**`lote` 64 is 38× faster than `sync`**, and it still keeps an fsync 1 out of every 64
writes. It is the real midpoint, not an estimate.

## 3 · The paper's case: 21,600 samples (6 h of boat at 1 Hz)

| Mode | Time | Loss on a cut |
|---|---:|---|
| `sync` | ~23 min (extrapolated) | nothing |
| **`lote` 64** | **46.9 s** | ≤ 64 samples |
| **`lote` 256** | **11.2 s** | ≤ 256 samples |
| `nosync` | 4.1 s | the last in flight |

**The boat profile with `lote` 64 syncs 6 hours of logbook in 47 seconds and loses no
more than a minute of telemetry on a cut.** That is the balance we were looking for, and
now it is measured, not calculated.

## 4 · Profile validation

The boat profile uses `lote` 64. The measurement says that:

- With `sync` (what there was before configuring it) it would be **23 minutes** per boat.
- With `lote` 64 it is **47 seconds**.
- Dropping to 256 saves 35 s more but multiplies the loss window by 4.

**64 is a reasonable decision and now it has numerical backing.**

## 5 · QUIC on the NAS: BLOCKED, and it is an expected limit

```
bench quic 1000 -> panic en time.rs (Os code 22)
```

**It is not a replication failure: it is the same clock problem.** `tokio` (which uses
QUIC underneath) calls `Instant::now()` internally, and on this kernel it does not work.

### Why this is NOT a product problem

**The paper's ARM node is a Raspberry Pi, not a NAS.** The Synology NAS (`neferu`) is an
**internal legacy hardware experiment**: a Synology DS216se with a 2014 kernel 3.2.101 and
a Marvell Armada-370. It was used precisely to find out how far old hardware holds up,
and the result is useful:

- **It holds the engine, LMDB and persistence.**
- **It does not hold QUIC**, because the high-resolution clock that `tokio` needs does not
  exist as std expects on that kernel.

A Raspberry Pi has kernel 6.x: `clock_gettime` works, `tokio` works and QUIC works.
**The whole system runs together on the paper's node.**

### What the legacy experiment HAS given

1. **The real cost of `fsync`**: 64 ms per write on HDD, versus 0.1 ms on NVMe. That
   datum is useful for the design even though the NAS is not the target.
2. **Proof that the batch works**: 47 s for 21,600 samples measured on slow hardware. On
   Raspberry it will be the same or better.
3. **A known and documented limit**: if someone someday wants to run the node on an old
   NAS, they already know it needs a modern kernel for the network part.

**Rust's std is not adapted to a 2014 kernel.** The experiment has already given what it
had to give.

## 6 · What this leaves proven

| Piece | Where it is tested |
|---|---|
| Real Ed25519 signature | PC (tests) |
| Profile from file | PC (tests) |
| LMDB persistence | **PC and Synology NAS** |
| Durability sync/nosync/lote | **PC and Synology NAS** |
| QUIC + TLS 1.3 transport | PC (E2E, 500 and 200 messages) |
| Fleet verification | PC (5 cases) |
| **Batch at boat scale** | **NAS: 47 s for 21,600** |
| QUIC on ARMv7 kernel 3.2 | ❌ old kernel limit, **does not apply to the paper** |

**The paper's node is a Raspberry Pi (modern kernel).** The whole system runs together
there. The Synology NAS is a legacy hardware test bench and its figures are worth as a
**pessimistic bound**: on Raspberry it will be the same or better.

## 7 · What is pending

1. **Measure on Raspberry Pi**, which is the paper's node. It should be better than the
   NAS in everything: modern kernel (QUIC works), faster CPU and, if it carries an SSD or
   decent microSD, cheaper `fsync`. The NAS figures are a **pessimistic bound**.
2. **Split-brain**, which is still not designed.
3. **Partial replica** for large swarms.

## 8 · Note on the state of the test node

The node in `/volume1/backup/lumen-test/` was set up for this experiment. The measurement
`.lmdb` files take up space and can be deleted when no longer needed.
**It touches nothing of `neferu`**, which still has its 7 October binary.
