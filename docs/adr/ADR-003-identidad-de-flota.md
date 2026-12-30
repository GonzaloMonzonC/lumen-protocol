# ADR-003 — Fleet identity and logbook proof

**Date:** 2026-11-24
**Status:** implemented and verified
**Context:** ADR-002 (node profile). LUMEN P2P paper.

[Español](ADR-003-identidad-de-flota_ES.md)

---

## The problem

Telemetry that **arrives** is not telemetry that **proves** anything. Today at sea that is solved with AIS (a
2001 format, without payload integrity) or with closed satellite terminals. In neither of the two can you
answer, with proofs, these four questions:

1. Is the sequence **complete**, or did someone remove the hours that did not suit them?
2. Did someone alter it along the way?
3. **Who** wrote it?
4. Is that who from **my fleet**, or is it pretending to be one of mine?

This ADR documents the system that answers the four, verified in execution. It answers those four and **none
other**: what it does not prove is in the last section, and it is as important as what it does.

---

## The four proofs

### 1. Completeness — `sign=hash-chain`

Each sample chains the previous one's hash:

```
hash_muestra = sha256( prev_hash || valor )
valor guardado = <valor>|<prev_hash>|<hash>
```

Since `prev` is the previous sample's hash, **changing any earlier sample changes all the later hashes**. The
verifier walks the series and locates the exact gap:

```
falta la muestra 7 (entre 6 y 8)
```

Every 100 samples the block is sealed (`sha256(sello_anterior || hash_1 || … || hash_100)`), which allows
verifying 21,600 samples with 216 checks instead of 21,600 — the difference between auditing on board or not
being able to.

### 2. Integrity against tampering

Same chain. A value changed without recomputing the hash does not add up; a recomputed hash breaks the link
with the next one. The verifier distinguishes the two cases (`CadenaRota` by value vs by link).

### 3. Authorship — `identity=pubkey`

Each sample is signed with the boat's Ed25519 key:

```
valor guardado = <valor>|<prev_hash>|<hash>|<firma>
```

**The hash** is signed, and that has a large consequence: since the hash includes the `prev`, **the
signature covers the whole chain up to genesis**. Altering sample 3 makes the signature of sample 4,000 stop
verifying.

The signed message includes `ns` and the subscripts:

```
LUMEN-MUESTRA/v1\n<ns>\n<subs>\n<hash>
```

That prevents **moving a signed sample to another series or position**: the signature of `^FLOTA(ESTRELLA,lat,7)`
is not valid for `^FLOTA(SIRIUS,lat,7)`.

### 4. Fleet membership — shipowner root

```
RAÍZ DEL ARMADOR (Ed25519)
   └── firma ──▶ clave del BARCO
                  └── firma ──▶ sus muestras
```

A boat accepts another if its key **hangs from the root of its shipowner**. Without hash lists copied by hand
and without a remote authority.

**Important decision:** it is rejected **by fleet, not by signature**. A boat from another shipowner can
present a cryptographically perfect signature and still be rejected. For a shipowner, "the signature is good"
is not enough: it has to be **from this fleet**.

---

## Entry verification

A node with a shipowner root configured checks, **before writing**:

1. the boat is in the fleet registry
2. its certificate was issued by **our** root
3. the registry's key matches the certificate's
4. the chain is valid and **each sample comes signed** by that key

If any fails, `FAILURE` is answered with the reason. **What cannot be verified is not stored.**

The received sample is stored **exactly as it arrived**. The node does not re-chain it nor re-sign it: if it
did, it would stop being the boat's and would become the node's, and the very authorship that is meant to be
proved would be lost.

### The registry is not touched over the network

`^FLOTA(<barco>,"clave"|"certificado")` is seeded with a **local** command (`--registrar-barco`). It is
deliberate: if a peer could register boats over the network, **it would register itself** and the
verification would be worth nothing.

---

## What it proves and what it does NOT prove

This table is the most important part of the document.

| | `hash-chain` | `pubkey` + root |
|---|---|---|
| that no stretch is missing | ✅ | — |
| that nobody altered a sample | ✅ | ✅ |
| **who** wrote it | ❌ | ✅ |
| which fleet it is from | ❌ | ✅ |
| **that the datum is true** | ❌ | ❌ |
| **that the boat's clock was right** | ❌ | ❌ |
| **that the sensor was not manipulated** | ❌ | ❌ |
| **that the key was not compromised** | ❌ | ❌ |
| **that two valid stories do not exist** | ❌ | ❌ |

The last four rows matter:

- **True datum**: what the boat says is signed. If the sensor lies, a lie is signed with perfect authorship.
- **Clock**: the chain's order is the order in which the boat wrote. If its clock was wrong, the timestamps
  are wrong and the signature does not detect it.
- **Compromised key**: if someone obtains the boat's seed, they can sign as it and the verification does not
  distinguish it. The mitigation is custody (the seed does not go in the PDB nor in the profile) and
  **certificate revocation**, which today is not implemented.
- **Two stories**: if the boat emits two branches of its chain (one for the shipowner and another for the
  insurer), both would verify separately. **There is no anti-equivocation.** That requires consensus, and it
  is money — see below.

---

## What is NOT implemented

| missing | why it matters | cost |
|---|---|---|
| **Certificate revocation** | a compromised key is still valid today | design + revocation list per root |
| **Anti-equivocation** (two branches of the same series) | a boat can tell two stories | consensus — it is the money problem |
| **Traversing NAT** (ICE/STUN/TURN) | behind CGNAT a boat does not connect | big block, not a config value |
| `discovery=seeds` | only needed outside the LAN; the real problem there is NAT | low, little value today |
| **Custody of the root seed** | if it leaks, the whole fleet has to be reissued | operating procedure, not code |
| Verification in `--verificar` with block-signed seal | today the chain and the sample signatures are verified; the seal is issued and signed, but the verifier does not yet demand it | low |

---

## Consequences

**In favour:** a boat can prove completeness, integrity, authorship and fleet **without trusting any
server**. That is what a shipowner, an insurer or SAR need, and today they do not have it.

**Against:** PKI adds key custody. A leaked seed cannot be revoked today. The system gives proofs of
provenance; **not** truth of the datum.

**And the boundary that must not be crossed:** this **is not a cryptocurrency**. There is no ledger of value,
nor total order, nor consensus, nor anti-double-spend. It is a verifiable logbook. Calling it money would be
exactly the kind of exaggeration the ADR-002 exists to avoid. If some day money is needed, the consensus ADR
has to be written first.
