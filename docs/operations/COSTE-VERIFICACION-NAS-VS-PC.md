# Cost of verifying — PC versus NAS (ARMv7)

> 2026-11-24. Measured in both environments with the same criterion.
> **On ARM the conclusion flips: per-block signing goes from "improvement" to
> "essential".**

[Español](COSTE-VERIFICACION-NAS-VS-PC_ES.md)

---

## 1 · The hardware

| | PC (L13) | NAS (neferu) |
|---|---|---|
| CPU | Intel i7-10510U, 8 threads | Marvell Armada-370, 1 ARMv7 core |
| Disk | SSD NVMe | rotational HDD |
| Kernel | Windows | **Linux 3.2.101 (2014)** |

## 2 · The numbers

| Operation (per fact) | PC i7 | NAS ARMv7 | Factor |
|---|---:|---:|---:|
| SHA-256 chain | 20.0 µs | **40 µs** | 2× |
| Sign Ed25519 | ~60 µs | **1,052 µs** | 17× |
| **Verify Ed25519** | 78 µs | **3,555 µs** | **45×** |
| Verify seals (block 100) | 8.3 µs | **82 µs** | 10× |

Measured with 21,600 facts (6 h of a boat at 1 Hz), 3 concordant sizes (1,000, 5,000
and 21,600): the rate is stable, it is not noise.

## 3 · The conclusion flips

**On the PC:** the chain costs 2.4× more than all the block's signatures. It seemed
that chaining hashes was the expensive part.

**On the NAS:** verifying the individual signatures costs **43× more** than verifying
the seals (3,555 µs vs 82 µs per fact). **Elliptic curve cryptography completely
dominates.**

**Reason:** SHA-256 has hardware acceleration and is highly optimised; Ed25519 on an
ARMv7 without cryptographic acceleration is **45× slower than on an i7**.

## 4 · What it means for each profile

| Facts | Verify each signature | Chain + seals |
|---:|---:|---:|
| **21,600** (one boat, 6 h) | **76.8 s** | **1.8 s** |
| 240,000 (40 boats) | 14 min | **20 s** |
| 1,000,000 | 59 min | **1.4 min** |

**On the NAS, a hub with 40 boats takes 20 s to verify a complete round with seals, and
14 minutes with individual verification.**

## 5 · The design decision this validates

The boat profile uses `firma: por_bloque` from the start. The original reason was
**the boat's battery** (21,600 signatures eat it).

**Now there is a second, more important reason: the hub cannot verify 21,600 signatures
per boat.** With 40 boats it would be 864,000 Ed25519 verifications on an ARMv7 =
**14 minutes per round**.

Per-block signing is not an optimisation. **It is what makes the system feasible on
modest hardware.**

## 6 · What has NOT been measured

- **Parallel verification on the NAS:** the Armada-370 has **1 core**, so the
  parallelism that gives 2.8× on the PC **does not apply**. That is a hard limit.
- **With the hub serving 40 boats at once** (here isolation is measured).
- **Cryptographic acceleration:** the Armada-370 has no dedicated AES/SHA instructions.
  A Raspberry Pi 4/5 **does** have them, and would be much faster.
  **The NAS figures are a pessimistic bound.**

## 7 · Consequence for the design

| Node | Reasonable role |
|---|---|
| **NAS ARMv7** (1 core, no HW crypto) | Store and replicate with per-block signing. **Not** verify everything. |
| **Raspberry Pi 4/5** (4 cores, HW crypto) | Full hub, with parallelism. |
| **PC** | Development, large hubs. |

And a rule that comes out of this: **the profile must declare `firma: por_bloque`
whenever the node is going to verify more than a few thousand facts.** With individual
verification, a modest ARM does not hold up.

## 8 · Note on the method

The first measurement attempt gave meaningless figures (chain = 0 ms, tare = 846 ms)
because the binary built the hash series **before** the `nada` phase, and that building
was counted as startup time.

Fixed: `nada` does nothing, and the tare dropped to 13 ms. The figures on this page are
the good ones.

And the bench had to be a separate crate (`bench-cadenas`) because the one in
`lumen-nodo` drags in `ring`, which when compiling for ARM from Windows asks for
`-ladvapi32` and breaks the link. To measure verification neither QUIC nor LMDB is
needed: only Ed25519 and SHA-256.
