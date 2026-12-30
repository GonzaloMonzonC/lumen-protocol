# Batch verification on the NAS — and why the seals make it unnecessary

> 2026-11-24. Measured on the NAS (ARMv7, 1 core). Answers the question: does chopping
> verification up help a small node stay useful?

[Español](VERIFICACION-POR-LOTES-NAS_ES.md)

---

## 1 · The question

Verifying 21,600 facts at once blocks the node for **75 s**. During that time it serves
nothing else.

Does chopping into batches reduce the blocking, even though the total is the same?

## 2 · The answer: the total does not drop, the blocking does

Verifying **each signature** (21,600 facts, 21,600 Ed25519 signatures):

| Batch | Total | Batches | **Blocking per batch** |
|---:|---:|---:|---:|
| **64** | 75,919 ms | 338 | **224 ms** |
| 256 | 78,243 ms | 85 | 920 ms |
| 1,024 | 76,227 ms | 22 | 3,464 ms |
| 4,096 | 75,171 ms | 6 | 12,528 ms |
| **21,600 (all)** | 75,352 ms | 1 | **75,352 ms** |

- **The total does not change**: 75–78 s in all cases. Chopping does not save work.
- **The maximum blocking drops sharply**: from **75 s to 224 ms** with batches of 64.

224 ms is a tolerable blocking: the node can serve requests between batch and batch.
75 s is not.

## 3 · But the seals solve it better

The same series, **verifying block seals** instead of each signature:

```
sellos 21.600 hechos -> 1.662 ms total (216 sellos)
```

| Strategy | Maximum blocking | Total CPU |
|---|---:|---:|
| Individual signature, all | **75 s** | 75 s |
| Individual signature, batches of 64 | 224 ms | 76 s |
| **Seals (block 100)** | **1.7 s** | **1.7 s** |
| Seals + batches of 64 | ~10 ms | 1.7 s |

**The seals are 45× faster in total**, and their single blocking of 1.7 s is already
acceptable without chopping anything.

## 4 · The conclusion

**Batch verification does not save the individual signature: it only makes it
tolerable.** It still consumes 76 s of CPU for every round of 21,600 facts, and on a
1-core node that is the whole node busy.

**The seals make the question unnecessary**: 1.7 s of single blocking is something a
node can afford.

**Order of preference:**

1. **Block seals** (what the boat profile already does). 1.7 s.
2. **Seals + batches**, only if there are spikes demanding millisecond blocking.
3. **Chopped individual signature**, only if for some reason there cannot be seals.
4. **Individual signature all at once**: discarded. 75 s of blocked node.

## 5 · Where chopping is still needed

With seals, chopping still has a use: **not blocking 1.7 s at once** when the node has
interactive traffic. Batches of 16 blocks leave blockings of ~100 ms, which is what the
`Escritor` already does with durability.

It is the same idea as the commit batch in LMDB: **chopping does not speed up, it
improves latency**.

## 6 · What this confirms about the design

| Decision taken before | Confirmed by |
|---|---|
| Boat profile: `firma: por_bloque` | 45× less CPU in the hub |
| `durabilidad: lote` in the profile | Same logic: chopping improves latency |
| Profiles: the signature is configurable | A ledger that does not use seals would pay 45× |

**Two independent decisions turned out to be the same idea:** group before paying the
expensive cost (fsync, or signature).

## 7 · What has not been measured

- **Seals + batches of different sizes** on the NAS (calculated, not measured).
- **With the node serving real traffic** at the same time: here isolation is measured.
- **Raspberry Pi 4/5**, which has hardware cryptography and 4 cores. There the
  individual signature would be much cheaper and perhaps the conclusion would change.
