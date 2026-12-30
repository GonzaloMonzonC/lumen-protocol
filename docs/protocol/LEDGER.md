# The LUMEN ledger — facts that can be proven

> **What this document is.** The complete picture of the layer that sits on top of PDB and LMDB:
> signed facts, hash chains, Merkle proofs, fleet identity, partition reconvergence and explicit
> conflicts. Written because this layer was built and tested but never *told* — and a project that
> does not tell what it has gets judged by what it appears to be.

**Status: verified.** `lumen-nodo` — **312 tests, 0 failures**. Last full run: 2026-11-27, commit
`e8b31ecb`.

> **Updated 2026-12-29.** Verified against the code: `identidad.rs` and `descubrir.rs` live in
> `lumen-flota/src/` (not `lumen-nodo`), and the line counts were refreshed.

---

## 0. The problem, in one paragraph

A signed datum proves **who** wrote it. It does not prove that **no segment is missing**. A fleet
node that loses radio coverage for six hours and then uploads 21,600 samples needs to show that the
gap is real. A hub that receives facts from two boats needs to know that a signature is valid before
believing it. Two hubs that were partitioned need to come back saying the same thing — and when
they cannot, they need to say *that*, out loud, as a signed fact, instead of silently picking a
winner.

SQLite does none of that. Neither does LMDB. That is what this layer is for.

---

## 1. Signed facts (`hechos_store`, `replicacion`)

A **fact** is the unit of state. It is not a row: it carries provenance.

```text
^HECHOS(nodo, serie, seq, instancia) = <valor>|<prev_hash>|...|<firma>|<epoch>|<tipo>
```

| Field | Purpose |
|---|---|
| `nodo` | Which node produced it |
| `serie` | Which logical stream (`gps`, `conflicts`, `quarantine`…) |
| `seq` | Position in the series |
| `instance_id` | Installation identity — distinguishes a reinstall from an impersonation |
| `epoch` | Monotonic term, bounded (see §6) |
| `prev_hash` | Links to the previous fact: forms the chain |
| `firma` | Ed25519 over the canonical message |
| `tipo` | Type of fact — decides how it converges (§8) |

Stored on **PDB or LMDB, chosen by the node profile**. The ledger layer does not care which; it
works against the `Host` trait.

> **Why `instance_id` matters.** Without it, a reinstalled node looks like an attacker and an
> attacker looks like a reinstall. With it, two branches in the same position are **visible**
> instead of one silently overwriting the other.

**Module:** [`hechos_store.rs`](../../implementations/rust/lumen-nodo/src/hechos_store.rs) (796 lines),
[`replicacion.rs`](../../implementations/rust/lumen-nodo/src/replicacion.rs).

---

## 2. Hash chain and block seals (`cadena`)

The chain links every fact to its predecessor. That proves **order and continuity**.

But proving continuity by re-hashing 21,600 facts is expensive, and a series can be much larger.
So every **100 samples** the chain is **sealed**: a signed summary of the block.

| What it answers | How |
|---|---|
| "Is this fact the one that was written?" | `prev_hash` link |
| "Is any fact missing?" | chain walk — a gap breaks the link |
| "Can I verify without re-reading everything?" | **block seal every 100 samples** |

**Module:** [`cadena.rs`](../../implementations/rust/lumen-nodo/src/cadena.rs) — 1,470 lines, 35 public
functions.

---

## 3. Merkle inclusion proofs (`merkle`)

The chain proves completeness but requires **the whole series**. For an audit that is the wrong
shape: you want to prove *one* fact without handing over a million.

| Metric | Value |
|---|---|
| Full series (21,600 facts) | **1,382,400 bytes** |
| Inclusion proof for one fact | **15 hashes = 975 bytes** |
| Saving | **~1,418×** |
| Verification time | under 1 ms |

The test asserts the proof fits in a single message (`< 1200 bytes`), so it can travel over the
wire like any other fact.

> **What this enables.** An auditor asks "is fact #12,345 in your ledger, and was it there
> unmodified?" You answer with **975 bytes** instead of 1.38 MB. That is the difference between an
> audit you can run over a network and one you cannot.

**Module:** [`merkle.rs`](../../implementations/rust/lumen-nodo/src/merkle.rs).
**Tests:** [`merkle_hechos.rs`](../../implementations/rust/lumen-nodo/tests/merkle_hechos.rs),
[`merkle_cable.rs`](../../implementations/rust/lumen-nodo/tests/merkle_cable.rs).

---

## 4. Fleet identity (`identidad`, `entrada`)

With `identity=pin`, trust is a hash copied by hand. That works PC↔NAS. It does not work for a
fleet: a boat cannot carry a pin for every peer, and someone would have to hand them out.

So the fleet has an **owner root** and issues **certificates**:

```text
Owner root (Ed25519)
  └── CertificadoFlota { issued_to, public_key, signature }
        └── boat signs its facts with its key
              └── hub verifies the signature AND the certificate against the owner root
```

**The hole this closes** — and it is worth stating plainly, because the code says it better than
any marketing could:

> *"Until `entrada.rs` existed, the node **signed** what it wrote but **stored whatever it was
> sent**. That is half the job: a signature nobody checks protects nothing."*

Reception now verifies:
1. The fact reconstructs.
2. The chain link holds.
3. The **fact signature** is valid.
4. The **fleet certificate** validates against the owner root.
5. The certificate names **this** node, and the facts are actually its.

**Module:** [`identidad.rs`](../../implementations/rust/lumen-flota/src/identidad.rs) (1001 lines),
[`entrada.rs`](../../implementations/rust/lumen-nodo/src/entrada.rs).
**Tests:** [`flota_pki.rs`](../../implementations/rust/lumen-nodo/tests/flota_pki.rs),
[`nodo_certificado.rs`](../../implementations/rust/lumen-nodo/tests/nodo_certificado.rs),
[`flota_recepcion.rs`](../../implementations/rust/lumen-nodo/tests/flota_recepcion.rs).

---

## 5. Replication and reconvergence (`hechos_wire`)

Facts move between nodes over the DDP wire. Four message families, all as `DATA` payloads with a
prefix — **the five fixed DDP types are not touched**:

| Message | Prefix | Meaning |
|---|---|---|
| Fact | *(payload)* | One signed fact |
| Series request | `SERIE\|<nodo>\|<serie>` | "Give me everything you have of this series" |
| **Catalogue** | `CATALOGO` / `CATALOGOR\|<nodo>\|<serie>` | **"What do you have?"** |
| Inclusion proof | `PROOF\|` / `PROOFR\|` | Verify one fact without the series |
| Fleet certificate | `CERT\|` | Node identity |

### The catalogue — why it exists

The first version of reconvergence needed the operator to name every series by hand
(`LUMEN_SERIES`). As soon as the fleet changes, that list is stale and reconvergence pulls **zero
facts without saying so** — a silent failure with a plausible return value, the worst kind.

Now the node **asks**: it requests the catalogue, the peer answers with its `(node, series)` pairs,
and each one is then requested.

> A failure that returns a plausible value is worse than one that throws. This is not abstract: the
> silent-zero bug appeared **three times** in this repo (`contar_serie`, `leer_serie`, and the
> catalogue itself). It is now fixed at the root, and there is a regression test named after it:
> [`bug_contar_serie.rs`](../../implementations/rust/lumen-nodo/tests/bug_contar_serie.rs).

### Verified: two partitioned hubs converge

Run against real LMDB stores, verified **on disk** (not from the tool's own report):

```text
H1: SERIES 2 · BARCO-A:gps 20 · BARCO-B:gps 20 · TOTAL 40
H2: SERIES 2 · BARCO-A:gps 20 · BARCO-B:gps 20 · TOTAL 40
```

Two hubs, each with half the fleet, disconnected. After the link is restored, both hold the same
state. **Zero facts lost.**

**Module:** [`hechos_wire.rs`](../../implementations/rust/lumen-nodo/src/hechos_wire.rs) — 1,434
lines, 36 public functions.
**Tests:** [`reconvergencia.rs`](../../implementations/rust/lumen-nodo/tests/reconvergencia.rs),
[`cierre_reconvergencia.rs`](../../implementations/rust/lumen-nodo/tests/cierre_reconvergencia.rs),
[`replicacion_e2e.rs`](../../implementations/rust/lumen-nodo/tests/replicacion_e2e.rs).

---

## 6. Conflicts are explicit, never silent (`conflicto`)

LUMEN does **not** resolve conflicts by picking a winner.

> *"Without an explicit conflict fact, **the merge is a silent loss**."*

When two branches write to the same position:

| Case | What happens |
|---|---|
| Same hash | Duplicate — ignored (idempotence). Not an error. |
| Different hash, same instance | **Conflict fact recorded**, carrying both branches and the reason |
| Different instance at the same position | **Split brain**: both branches kept, conflict marked |

The conflict is **persisted as a signed fact** with a reason (`MotivoConflicto`) and a flag saying
whether it needs an operator. Convergence without correctness is still wrong; a system that
converges to a double assignment has **successfully diverged**. Recording it is the honest
behaviour.

**Module:** [`conflicto.rs`](../../implementations/rust/lumen-nodo/src/conflicto.rs).
**Tests:** [`conflicto_persistente.rs`](../../implementations/rust/lumen-nodo/tests/conflicto_persistente.rs),
[`split_brain.rs`](../../implementations/rust/lumen-nodo/tests/split_brain.rs).

---

## 7. Epoch bound and quarantine (`cota_epoch`, `epoch`)

A monotonic merge has a failure mode that is easy to miss:

> *"Anyone holding a drone's key can declare `epoch = 2^63`, and since the merge is monotonic,
> that seal is **an irreversible absorbing state**."*

One compromised node could then win every future merge, forever.

The defence is a **custody chain**: epochs advance, but by a **bounded jump**, verified against the
chain. What fails the bound does not get merged — it goes to a **persisted quarantine**, as an
event, with a reason.

**Verified against a real fleet: an attacker declaring `epoch = 999.999` is rejected.**

**Module:** [`cota_epoch.rs`](../../implementations/rust/lumen-nodo/src/cota_epoch.rs) (395 lines),
[`epoch.rs`](../../implementations/rust/lumen-nodo/src/epoch.rs) (340 lines).
**Tests:** [`cota_ataque.rs`](../../implementations/rust/lumen-nodo/tests/cota_ataque.rs),
[`epoch_custodia.rs`](../../implementations/rust/lumen-nodo/tests/epoch_custodia.rs).

---

## 8. Fact typing (`TipoHecho`)

Reconvergence cannot know what it may merge without knowing **what kind of fact** it holds.

| Type | Convergence rule |
|---|---|
| Idempotent | Last write is safe to repeat |
| Commutative | Order does not matter |
| Disputed resource | Two writers = conflict, by definition |
| Security decision | Never merged implicitly |

Without typing, the system would have to guess — and guessing is how you get a double assignment
that *looks* like convergence.

**Module:** [`replicacion.rs`](../../implementations/rust/lumen-nodo/src/replicacion.rs).
**Tests:** [`tipado_hechos.rs`](../../implementations/rust/lumen-nodo/tests/tipado_hechos.rs).

---

## 9. Recalculable digest (`digest`)

> *"Be able to recompute from scratch and compare digests between replicas. **If you cannot
> recompute, you do not have a CRDT — you have gossip with hope.**"*

A digest derived from the fact set lets two replicas detect that they **materialised different
states from the same facts** — which is a bug class that hash chains alone cannot catch, because
the facts match.

**Module:** [`digest.rs`](../../implementations/rust/lumen-nodo/src/digest.rs).
**Tests:** [`digest_replicas.rs`](../../implementations/rust/lumen-nodo/tests/digest_replicas.rs).

---

## 10. Peer discovery (`descubrir`)

> *"In a LAN you do not need Kademlia: you need to know **who is there**."*

Multicast datagram to a group. The announcement carries the protocol version, the node role, its
QUIC address, and — the important part — **the sha256 fingerprint of its certificate**.

Without the fingerprint, discovering a node means discovering a stranger you must accept blindly.
With it, discovery is what makes the pin *usable*: you learn the address **and** the identity to
pin, in the same message.

Nine tests cover the announcement round-trip, fingerprint integrity, corrupt payloads, truncated
messages, version mismatch, self-identification, and address parsing.

**Module:** [`descubrir.rs`](../../implementations/rust/lumen-flota/src/descubrir.rs).
**Tests:** [`descubrimiento.rs`](../../implementations/rust/lumen-nodo/tests/descubrimiento.rs).

---

## 11. The node profile — "an agent is a row" (`profile`, `carga`)

One binary, several roles. The node **reads its profile from the live PDB** (`^SYS("NET",…)`) and
the command line only overrides.

> **Hard rule: values exist only if the code exists and has a test.** A value the binary cannot
> execute is not an option — it is a lie with a flag's shape.

So every dimension is a **closed enum**: mode, role, discovery, transport, identity, sign, storage,
auth. And if the profile asks for something the binary does not know how to do, **the node refuses
to start**. It does not warn and continue.

> *"That is the whole difference between infrastructure and a banner."*

**Module:** [`profile.rs`](../../implementations/rust/lumen-nodo/src/profile.rs) (1,166 lines),
[`carga.rs`](../../implementations/rust/lumen-nodo/src/carga.rs).
**Tests:** [`perfiles_json.rs`](../../implementations/rust/lumen-nodo/tests/perfiles_json.rs).

---

## 12. Durability, chosen by profile (`escritura`)

Measured on the NAS (ARMv7, slow disk):

| Mode | 1 write | 1,000 writes |
|---|---:|---:|
| `sync` (commit per write) | 71 ms | 74 s |
| `nosync` | 0.41 ms | 0.2 s |

**173× apart.** The replication profile decides, not the environment — one source of truth per
store. A boat that must not lose a sample picks `sync`; a lab bench picks `nosync` and goes fast.

**Module:** [`escritura.rs`](../../implementations/rust/lumen-nodo/src/escritura.rs).
**Docs:** [DDP-DURABILIDAD-MEDIDA-NAS.md](../operations/DDP-DURABILIDAD-MEDIDA-NAS.md).

---

## 13. What this layer is, in one sentence

> **A signed fact can be verified by another node without trusting it, and two nodes that were
> disconnected come back saying the same thing — or say, in a signed fact, that they cannot.**

---

## 14. Honest limits

Written down because a document that only lists strengths is a brochure, and this is not one.

| Limit | Reality |
|---|---|
| **No automatic merge of two valid branches** | Conflicts are detected, signed and preserved. Reconciliation is an operator decision. Deliberate (see §6), but it means a conflict needs a human. |
| **No property escrow** | Months of work, not built. |
| **No certificate revocation or expiry** | Certificates are issued and verified; they are not yet revocable. |
| **No partial replication at scale** | Today the unit is the series. Sharding by range is not built. |
| **Reconstruction is linear** | ~11 µs per fact to read a branch back. 10,000 facts ≈ 112 ms; one million ≈ 11 s. Fine for audits, needs paging for very large histories. |
| **Durability is the real ceiling** | Signed + durable write is ~553 µs p50 on a Windows PC (measured 2026-11-27). This is not an HFT engine and does not claim to be. |

---

## 15. Test inventory

| Area | Tests |
|---|---:|
| Reconvergence and close-out | 11 |
| Epoch bound and custody | 12 |
| Conflicts and split brain | 9 |
| Merkle (facts + wire) | 9 |
| Fleet / PKI / reception | 17 |
| Replica digests | 4 |
| Discovery | 9 |
| Chain and seals | 2 |
| Profiles and typing | 7 |
| Replication E2E and QUIC | 9 |
| LMDB (persistence, multi-thread) | 4 |
| Remaining (bench, wiring, regression) | 119 |
| **`lumen-nodo` total** | **312** |

Run them:

```bash
cd implementations/rust/lumen-nodo
CARGO_TARGET_DIR='C:/cargo-target' cargo test --features motor-lmdb
```

> **A note on numbers.** In this repo a figure is only allowed if it says **what** it measured,
> **where**, and **when**. A benchmark in this project once reported "register a decision = 25 µs",
> and the real cost — signed and durable — turned out to be **553 µs**. The arithmetic that exposed
> it is now written into the benchmark's own header so nobody can cite it wrong again:
> [`bench_lumen.rs`](../../implementations/rust/lumen-nodo/src/bin/bench_lumen.rs).

---

*Every capability in this document corresponds to a module that implements it and tests that prove
it. If a claim here is not backed by code, that is a bug — open an issue.*
