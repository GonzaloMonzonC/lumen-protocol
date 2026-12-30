# Hub RAM — measured, and the conclusion was not the expected one

> 2026-11-24. The hub's RAM was investigated before looking for the boat ceiling,
> because the paper's case (40 × 21,600) seemed doomed.
> **Conclusion: there is no leak. The RAM is LMDB's, and it is correct.**

[Español](RAM-HUB-MEDIDA_ES.md)

---

## 1 · The initial suspicion

The hub accumulated the facts in a `Vec` per connection and stored them at the end.
With 864,000 facts (40 boats × 21,600) that would be hundreds of MB in RAM **that are
not needed**, because the facts go to LMDB anyway.

It was a reasonable suspicion. And **it was half false**.

## 2 · What was measured

| Boats | Samples | Facts | Accepted | Peak RAM | KB/fact |
|---:|---:|---:|---:|---:|---:|
| 5 | 6,000 | 30,000 | 30,000 | 21.3 MB | 0.73 |
| 10 | 6,000 | 60,000 | 60,000 | 30.8 MB | 0.53 |
| 20 | 6,000 | 120,000 | 120,000 | 56.3 MB | 0.48 |
| 20 | 12,000 | 240,000 | 177,709 | 96.6 MB | 0.41 |
| 40 | 2,000 | 80,000 | 80,000 | 44.9 MB | 0.58 |
| 40 | 6,000 | 240,000 | 204,072 | 90.4 MB | 0.39 |

The rate **drops** as the volume rises (0.73 → 0.39 KB/fact). That is the opposite of a
leak: a leak keeps or raises the rate.

## 3 · The test that settled the matter

**Same 120,000 facts, distributed differently:**

| Distribution | Facts | RAM |
|---|---:|---:|
| 2 boats × 60,000 | 120,000 | **47.5 MB** |
| 20 boats × 6,000 | 120,000 | **56.4 MB** |

Only **9 MB of difference for 18 more connections** — about 0.5 MB per connection. If
the facts were accumulated in RAM, the two cases would weigh the same. They do not
weigh the same for the facts, but for the **connections**.

## 4 · The conclusion

**The hub's RAM is LMDB's page cache.**

- 120,000 facts × ~470 B of real value ≈ **56 MB of data**.
- Measured: **47–56 MB**. It matches the **bytes written**, not the number of accumulated
  facts.
- LMDB caches in RAM the pages it writes. That is its normal behaviour, and **that memory
  is reclaimable** by the system (it is clean mmap, not anonymous heap).

And a check of the code that confirms it: `MemoryHost::set` with LMDB **does not store in
the RAM map** except for `^SYSINFO`. The in-memory BTreeMap is only used when there is no
LMDB behind.

## 5 · What was changed anyway

Although there was no leak, the previous design (accumulate and store at the end) **was
fragile**: it depended on each connection sending little. It moved to **streaming per
channel**: the network thread receives and sends batches; the main thread stores and
releases.

**Draining the channels during acceptance was tried** and it made things worse: it
blocked the `accept` loop and the boats ran out (18,000 of 120,000). It was reverted.

Per-channel streaming is kept because the design is better, even though the measurement
shows the RAM did not come from there.

## 6 · What this means for the paper

**40 boats × 21,600 samples = 864,000 facts.**

| Component | Estimated RAM |
|---|---:|
| Data in LMDB (page cache) | ~400 MB |
| Connections (40 × 0.5 MB) | ~20 MB |
| **Total** | **~420 MB** |

It fits on any modern machine. **And on a Raspberry Pi with 4 GB, too.**

The problem that was feared — the hub dying for RAM — **does not exist**. What there was
is an improvable architecture, not a failure.

## 7 · What is a real problem: the ceiling of 20-40 boats

In the measurements a pattern appears that **is not about RAM and does have to be
solved**:

| Case | Accepted | Rejected |
|---|---:|---:|
| 20 × 6,000 | 120,000 | **0** |
| 20 × 12,000 | 177,709 | **62,291** |
| 40 × 6,000 | 204,072 | **35,928** |

From a certain volume per boat **facts are lost**, and the hub does not reject them for a
bad signature: they are cut by the inactivity timer (3 s).

**It is a limit of the simulation, not of the protocol**, but it points to something
real: the hub needs **flow control** (telling the boat "wait, I am filling up") instead of
depending on the boat sending fast.

## 8 · What remains

1. **Flow control in replication.** The current ACK is end-of-send; an intermediate ACK or
   a window is needed, so the boat does not saturate.
2. **Look for the real ceiling** (100, 500 boats) now that it is known that RAM is not the
   limit.
3. **The 3 s timer** is a band-aid: with high volume, the hub must keep reading while it
   has data, without cutting for silence.
