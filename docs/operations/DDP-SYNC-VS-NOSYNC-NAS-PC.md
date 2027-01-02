# Sync vs nosync — NAS versus PC, measured

> 2026-11-24. Comparison of the same binary and the same tests in both environments.
> **Corrects an earlier measurement that was badly done.**

[Español](DDP-SYNC-VS-NOSYNC-NAS-PC_ES.md)

---

## 1 · The hardware

| | **NAS (neferu)** | **PC (L13)** |
|---|---|---|
| CPU | Marvell Armada-370 (ARMv7, ~795 BogoMIPS) | Intel i7-10510U (4 cores) |
| Disk | **rotational HDD** (2 disks, `rotational=1`) | Samsung **SSD NVMe** |
| RAM | 242 MB | 15.7 GB |

## 2 · The results, with 3 passes and median

| Writes | NAS `sync` | NAS `nosync` | PC `sync` | PC `nosync` |
|---|---:|---:|---:|---:|
| 100 | 5,371 ms | **36 ms** | 89 ms | 89 ms |
| 1,000 | 59,159 ms | **203 ms** | 105 ms | 105 ms |

## 2b · CORRECTION — 2027-01-02: the PC column was wrong (1.0x is false)

The PC column above (`sync` = 105 ms, `nosync` = 105 ms, ratio **1.0x**) is **wrong**.
Re-measured on the same L13 with `bench_sync` (same method: 3 passes, new file per pass,
median, 10 writes of warm-up outside the clock):

| Writes | sync | nosync | ratio |
|---|---:|---:|---:|
| 100 | 22 ms | 1 ms | **22×** |
| 1,000 | 361 ms | 20 ms | **18×** |

**`fsync` is NOT free on an NVMe.** It is 18–22× cheaper than the NAS (291×), but it is
not zero. Per write: 361 µs durable vs 20 µs without, i.e. **~340 µs per `fsync`** —
consistent with the `bench_lumen` figure (511.9 µs sign+write durable vs 19.6 µs nosync).

**Why the old number said 1.0x:** `LUMEN_LMDB_NOSYNC=1` in the environment makes BOTH
paths nosync (`lmdb_store.rs:245`). Any session where that variable is set silently
measures nosync twice. Also the first pass (76,771 ms) was the cold LMDB environment
creation — the median of 3 hides it, and with the env var set the median is now equal in
both columns.

**What this changes in the design:** the `ledger` profile still uses `sync` (correct for
a ledger), but the statement "in SSD, sync is free" is withdrawn — it costs ~340 µs per
write. On a 1 Hz stream that is nothing; on a bulk import it is 18× slower than nosync.
`lote` remains the right middle ground. Always check `LUMEN_LMDB_NOSYNC` is **unset**
before measuring durability.

**The datum that matters:**

| | Ratio sync/nosync |
|---|---:|
| **NAS (HDD)** | **291×** |
| **PC (NVMe)** | **1.0×** (no difference) |

## 3 · The conclusion, and it is clear

**The cost of `fsync` depends on the disk, not on the processor.**

- On the PC with NVMe, `sync` **costs nothing**: 105 ms versus 105 ms. The fsync is so
  cheap it is not noticed.
- On the NAS with HDD, `sync` costs **291× more**.

That validates the design decision: **durability is configured by the disk**.
A laptop can go in `sync` without paying anything; a NAS cannot afford it.

## 4 · The methodological correction (important)

**The first measurement of the PC gave 76,771 ms for `sync` with 21,600 writes.**
It was a false reading: the first cold pass. Repeating three times and taking the
median:

| 21,600 writes | First pass | Median of 3 |
|---|---:|---:|
| PC `sync` | 76,771 ms | **110 ms** |
| PC `nosync` | 111 ms | **102 ms** |

The first pass pays for the creation of the LMDB environment, the file extension and
the first `fsync` of the volume. **Measuring only once gives figures that are not worth
anything** — and in this case they would have led to concluding that the PC suffered
too, when it does not.

**Method applied from now on: 3 passes, median, and each pass with its own file.**

## 5 · What it means for the profiles

| Profile | Durability | Why it is still correct |
|---|---|---|
| **barco** | `lote` 64 | The boat may carry HDD/SD. On the NAS, `sync` is 59 s per 1,000 samples; 21,600 would be ~21 minutes |
| **enjambre** | `nosync` | Memory goes with the battery; there is nothing to protect |
| **ledger** | `sync` | If the ledger runs on SSD (the normal thing), `sync` **costs nothing**: 105 ms per 1,000 |
| **config** | `nosync` | Ephemeral state |

And a consequence for the `ledger` that was not clear before: **on SSD, `sync` is
free**. It is only expensive on a slow disk. So the ledger does not need to give up
durability.

## 6 · Figures for the paper's case

A boat with 6 h of outage = 21,600 samples. On the NAS (HDD):

| Mode | Time |
|---|---:|
| `sync` | **~21 minutes** (extrapolated from 59 s / 1,000) |
| `nosync` | **~4 s** (measured: 4,120 ms) |

On a laptop with SSD, `sync` would be **~110 ms**: both modes are the same.

## 7 · What is still not measured

- **The `lote` as such.** What is measured are the extremes. The batch will be between
  the two, closer to `nosync` (the fsync falls 1 out of every 64).
- **Replication over QUIC on the NAS.** `mvm-nas` does not use `lumen-nodo`; what is
  measured there is the engine and LMDB.
