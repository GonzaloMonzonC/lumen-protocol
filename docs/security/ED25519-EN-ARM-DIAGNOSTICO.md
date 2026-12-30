# Why Ed25519 is 45× slower on the NAS — and what it implies for Raspberry

> 2026-11-24. There is no Raspberry available. What can be done without one: **understand what the cost
> depends on**, to know what improves and what does not.

[Español](ED25519-EN-ARM-DIAGNOSTICO_ES.md)

---

## 1 · The measured figures

| Operation | PC i7 | NAS Armada-370 | Factor |
|---|---:|---:|---:|
| SHA-256 per hash | 20 µs | **50 µs** | 2.5× |
| Verify Ed25519 | 78 µs | **3,555 µs** | **45×** |

Stability checked: 3 passes of 5,000 verifications give 17,541 / 19,136 / 16,801 ms. ±8 % variation, normal in
a 2014 ARMv7.

## 2 · The datum that explains it: normalised per cycle

| Operation | Cycles on NAS | Cycles on PC | Per cycle |
|---|---:|---:|---:|
| SHA-256 | ~60,000 | ~80,000 | **0.7×** |
| Verify Ed25519 | **~4,266,000** | ~312,000 | **13.7×** |

*NAS at 1.2 GHz, PC at ~4.0 GHz effective.*

**SHA-256 needs FEWER cycles on the NAS than on the PC.** Its 2.5× disadvantage is purely frequency. The
implementation is just as good.

**Ed25519 needs 13.7× more cycles.** That is not frequency: it is **architecture**.

## 3 · The reason is in `/proc/cpuinfo`

```
Features: swp half thumb fastmult vfp edsp vfpv3 vfpv3d16 tls
```

The Armada-370 **does not have**:
- **NEON** (SIMD). `vfpv3d16` is a basic scalar FPU, not vectorial.
- **Cryptographic instructions** (`aes`, `sha1`, `sha2`, `crc32`).

Curve25519 is 256-bit integer arithmetic over a finite field. It is implemented as chained 64-bit operations,
and with SIMD several are processed in parallel. **Without NEON, everything is scalar.**

SHA-256, on the other hand, is inherently sequential (each block depends on the previous one), so **it does not
gain as much with SIMD** — that is why it does not suffer.

## 4 · What it implies for Raspberry Pi 4/5

Without being able to measure, the honest thing is to say **what changes and what does not**:

| Factor | NAS Armada-370 | Raspberry 4/5 | Effect on Ed25519 |
|---|---|---|---|
| **NEON** | ❌ | ✅ | **the big factor**: vectorises field ops |
| Frequency | 1.2 GHz | 1.5 / 2.4 GHz | 1.2–2× |
| Cores | **1** | **4** | 4× in parallel (different series) |
| ARMv8 crypto | ❌ | ✅ | little effect: Ed25519 does not use it |

**Ed25519 does not use ARMv8's cryptographic instructions** — it is pure software. What helps it is **NEON**
(vectorising) and **frequency**.

**Reasonable estimate, and marked as an estimate:**
- For NEON: the 13.7× per-cycle factor should fall to a range of 2–4×.
- For frequency: another 1.2–2×.
- **Total: 3,555 µs → between 300 and 800 µs per verification.**

That would put the verification of 21,600 facts at **6–17 seconds** (against 77 s on the NAS), and with 4 cores
in parallel by different series, **2–5 s**.

**Without measuring it, it cannot be affirmed.** It is an estimate with a basis, not a datum.

## 5 · What NOT to expect from Raspberry

- **It will not make individual signing free.** Not even with NEON, verifying 21,600 signatures will cost
  seconds of CPU.
- **Seals will still be the right option.** With seals, the NAS already takes 1.7 s; on Raspberry it would be
  tenths.
- **Parallelism per series** (2.8× on the PC with 8 cores) will apply on Raspberry with 4 cores.

## 6 · The conclusion that no longer depends on Raspberry

**The decision to sign per block is not in doubt.** On the NAS it reduces the verification cost from 75 s to
1.7 s (**43×**). On a Raspberry the absolute number will improve, but **the proportion holds**: grouping 100
facts per signature is still 100× fewer curve operations.

What Raspberry would change is **how much can be done without seals**, not whether they are needed.

## 7 · What would be needed to really close it

1. **A Raspberry Pi 4 or 5** (borrowed, bought or in the cloud). Any model with ARMv8 works.
2. The binary is already there: `bench-cadenas` compiles with `--target aarch64-unknown-linux-gnu` and runs
   the same. **Five minutes.**
3. Without it, the estimate of section 4 is the most honest that can be given.

## 8 · Method note

Compiling with `-C target-feature=+neon` was tried to measure the difference, and **Rust rejects it**: the
Armada-370 does not have NEON, so that target does not admit it. That confirms in practice what
`/proc/cpuinfo` says.

No Raspberry figures have been invented. What there is is an estimate with explicit reasoning, and the list of
what is missing to turn it into a measurement.
