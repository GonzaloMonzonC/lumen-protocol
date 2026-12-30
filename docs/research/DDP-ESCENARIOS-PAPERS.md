# DDP for the paper scenarios — what there is, what is missing

> Study 2026-11-24. Answers: **if the target is cryptocurrency, a fleet of boats and a fleet of aircraft, what
> replication is needed and what do we have?**
> Everything marked VERIFIED is read in code or executed.

[Español](DDP-ESCENARIOS-PAPERS_ES.md)

---

## 0 · The conclusion, first

**The plan I proposed yesterday was badly sized.** I designed a local↔edge PDB sync, which serves "my PC and my
NAS". Cryptocurrency, maritime fleets and aerial swarms do not ask for that: they ask for **replication between
peers without a central authority, with cryptographic proof of what is replicated**.

And here is the good part: **you already have half of that built and we did not know it.**

| Piece | What it proves | Status |
|---|---|---|
| `lumen-znet` | Transport between nodes | ✅ 31 tests |
| `lumen-nodo/cadena.rs` | **Completeness by hash chain** (Sha-256, seals every 100) | ✅ **verified, tampering tests** |
| `lumen-nodo/identidad.rs` | **Authorship by Ed25519 + hierarchical shipowner root** | ✅ **142 tests in lumen-nodo** |
| `pdb_sync_engine` | Local↔edge replication | 🔴 **broken: only replicates new keys** |

**Replication is the only missing link.** Everything else is already there.

---

## 1 · What is already built (VERIFIED today)

### 1.1 Hash chain — completeness

`implementations/rust/lumen-nodo/src/cadena.rs`, ADR-003.

```
hash_muestra = sha256( prev_hash || valor )
valor guardado = <valor>|<prev_hash>|<hash>
```

Seals every 100 samples:
`sello = sha256(sello_anterior || hash_1 || … || hash_100)`

Verifying 21,600 samples (6 h of telemetry at 1 Hz) costs **216 checks** instead of 21,600. That is the
difference between being able to audit aboard a boat or not.

**The module's doc says it with the words of the real use case:**
> "A boat that loses coverage for six hours and then uploads 21,600 samples needs the receiver to be able to
> prove that they are all there, in order, without gaps."

Green tests that prove it: `detecta_y_localiza_una_muestra_borrada`, `una_muestra_manipulada_en_disco_se_detecta`,
`detecta_cadena_rota_por_enlace`.

### 1.2 Fleet identity — authorship

`implementations/rust/lumen-nodo/src/identidad.rs`, ADR-003.

```
  RAÍZ DEL ARMADOR (Ed25519)
     └── firma ──▶ clave del BARCO A
                    └── firma ──▶ sus muestras, sus anuncios
```

A boat B accepts A if (1) A's key verifies what it sends and (2) that key is signed by the shipowner root that
B already has. **Without hash lists and without a remote authority.**

Green tests: `una_flota_entera_funciona_y_las_ajenas_se_rechazan`, `un_impostor_no_puede_firmar_como_un_barco_de_la_flota`,
`cambiar_el_nombre_del_barco_en_el_certificado_lo_invalida`.

**This is exactly what the fleet paper asks for.** It does not have to be designed: it is there.

### 1.3 What ADR-003 says it does NOT prove

And this is as important as the above. The ADR states it explicitly: it answers completeness, integrity,
authorship and membership — **and no more**.
It does not prove that the datum is *true* (a sensor can lie), nor that the node has not rewritten its own
history before signing.

---

## 2 · What is missing — and it is not what I had planned

### 2.1 Replication (the broken link)

Confirmed with a test executed yesterday: `push_full_diff` uses
`set(local) - set(edge)` → **it only replicates new keys**. Value changes and deletions are lost silently.

### 2.2 The right replication model for fleets is NOT local↔edge

This is what has to change in mindset:

| Context | Model | Why |
|---|---|---|
| PC ↔ NAS | local↔edge, bidirectional | Two nodes, one canonical |
| **Fleet of boats** | **many↔many, with outages** | A boat without coverage for 6 h cannot wait for an edge |
| **Aerial fleet / swarm** | **many↔many, ephemeral** | Nodes appear and disappear |
| **Cryptocurrency** | **append-only + proof** | It is not "synchronising state": a record is replicated |

**A central edge is a single point of failure and a bottleneck** — and at sea there is no guaranteed
connectivity. The design has to work **between peers**.

### 2.3 What each scenario demands

| Scenario | Hard requirement | Do we have it? |
|---|---|---|
| **Fleet of boats** | Completeness after a long outage; authorship by shipowner | ✅ chain + Ed25519 |
| | Replication between peers without an edge | 🔴 missing |
| | Merge of series with gaps | 🟡 the chain detects gaps; policy missing |
| **Aerial fleet / swarm** | Ephemeral nodes, high turnover | 🔴 missing |
| | Partial order, not total | 🔴 missing |
| | Low latency between peers | 🟡 lumen-znet serves |
| **Cryptocurrency** | Append-only, immutable | 🟡 the chain gives immutability |
| | **Inclusion proof (Merkle)** | 🔴 missing |
| | Double spend / uniqueness | 🔴 missing |
| | Consensus (or deliberate absence of it) | 🔴 pending decision |

---

## 3 · The underlying decision that has to be taken

**Is LUMEN a distributed database or a verifiable registry?**

They are two different things and they lead to different designs:

**Option A — Distributed database (CRDT / convergent state)**
- The nodes converge to the same state.
- Automatic conflict resolution (LWW, version vectors, CRDT).
- Good for: fleet of boats, sensors, telemetry.
- Cost: conflicts are inevitable and a policy has to be chosen.

**Option B — Verifiable registry (append-only, log/ledger type)**
- There is no "current state": there is a sequence of signed facts.
- The truth is the set of facts, not a row.
- Good for: cryptocurrency, logbook, audit.
- Cost: a fact cannot be "corrected"; another one that cancels it has to be added.

**My reading: they are not mutually exclusive, and the papers ask for both.**
The boat's telemetry is an append-only registry (option B) that is queried as state (option A). And that you
already have solved with the hash chain: **each sample is an immutable fact, and the state is the last
sample.**

What would be missing is that the **replication** treats the series as append-only instead of as a KV that is
overwritten today.

---

## 4 · What I propose to do, in order

### Phase 0 · Decide (no code)
1. Central edge or peers? My vote: **peers**, with an edge optional as a mirror.
2. Do we replicate **facts** (append-only) or **state** (KV last value)?
   My vote: **facts**, because the chain is already there and it fits the three papers.
3. Consensus? My vote: **not in the core**. A swarm and a fleet do not need global consensus; they need proof.
   Consensus can be an optional layer.

### Phase 1 · Fact replication (the missing link)
4. A fact = sample signed with `(nodo, serie, seq, valor, prev_hash, firma)`.
5. Replication: "give me the facts of series X from seq N".
6. Verification on receipt: chain + signature + fleet membership.
7. Idempotence: resending the same fact does not duplicate.

### Phase 2 · Derived state
8. The current KV is **derived** from the facts (last sample per key).
9. That way the PDB sync stops being the source of truth and becomes a view.

### Phase 3 · What is specific to each paper
10. Merkle per block for inclusion proof (cryptocurrency).
11. Partial order and short windows (aerial swarm).
12. Compaction and retention (boat with months of data).

---

## 5 · What I would NOT do

- **I would not fix `pdb_sync_engine` as it is.** If the model moves to replicated facts, that code changes
  role: it becomes the *derived view*, not the synchronisation mechanism.
- **I would not put consensus in the core.** It adds complexity and latency for a problem (double spend) that
  belongs to the application layer, not to the transport.
- **I would not touch `lumen-znet`**: 31 green tests and it does what it should.
- **I would not implement a full CRDT**: the chain already gives the order per series.

---

## 6 · Open questions for Gonzalo

1. **Central edge or peers?** It changes everything else.
2. **Do we replicate facts or state?** My vote: facts.
3. **Does the cryptocurrency share the same mechanism** or is it a separate product?
4. **What is the first thing you want to be able to demonstrate?** A boat with 6 h of outage that uploads
   everything and is verified, or a swarm of drones exchanging state.
5. **How many nodes per fleet?** 10 boats is one problem; 10,000 drones is another.
