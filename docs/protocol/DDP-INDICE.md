# DDP of facts — index

> English translation of [DDP-INDICE_ES.md](DDP-INDICE_ES.md).

> Replication of an append-only log of signed facts between LUMEN nodes.
> **This is the DDP of the papers** (fleet, cryptocurrency, swarm), not the
> PDB key-sync one.
>
> Last updated: 26-Nov-2026.

---

## Where to start

| If you want to… | Read |
|---|---|
| **Know what works today** | [`ESTADO-REAL-POR-AFIRMACION_ES.md`](../research/ESTADO-REAL-POR-AFIRMACION_ES.md) — *Fact replication* section |
| Understand why it is designed this way | [`DDP-ESCENARIOS-PAPERS.md`](../research/DDP-ESCENARIOS-PAPERS.md) |
| See the protocol | [`DDP-LUMEN-SPEC.md`](DDP-LUMEN-SPEC.md) |
| Configure a node | [`DDP-CONFIGURABLE-PERFILES.md`](DDP-CONFIGURABLE-PERFILES.md) |
| The measured numbers | [`COSTE-VERIFICACION-NAS-VS-PC.md`](../operations/COSTE-VERIFICACION-NAS-VS-PC.md) |

---

## 1 · Design and decisions

| Document | What it contains |
|---|---|
| [`DDP-ESCENARIOS-PAPERS.md`](../research/DDP-ESCENARIOS-PAPERS.md) | **The fundamental correction**: it is not about syncing the PDB between peers, it is about replicating **facts**. No consensus in the core |
| [`DDP-ESCENARIOS-estudio.md`](../research/DDP-ESCENARIOS-estudio.md) | Prior study of scenarios E1–E4 and why PDB sync was not enough |
| [`DDP-PROTOTIPOS-A-vs-B.md`](../research/DDP-PROTOTIPOS-A-vs-B.md) | Facts (A) versus convergent state (B). Verdict: *"A where you need to test, B where you don't"* |
| [`DDP-CONFIGURABLE-PERFILES.md`](DDP-CONFIGURABLE-PERFILES.md) | Everything configurable: 4 profiles with opposing policies, and the bench that proves each one delivers in its scenario |
| [`DDP-SPLIT-BRAIN-DISENO.md`](DDP-SPLIT-BRAIN-DISENO.md) | Split-brain: why a reinstall and a partition cannot be treated the same way |
| [`DDP-LUMEN-SPEC.md`](DDP-LUMEN-SPEC.md) | 6-byte header, five types, base-100, and **what it does not guarantee** |

## 2 · Construction and verification

| Document | What it contains |
|---|---|
| [`DDP-BARCO-CODIGO-REAL.md`](DDP-BARCO-CODIGO-REAL.md) | From prototype to code: real Ed25519, profile from file, real chain |
| [`DDP-FLOTA-E2E.md`](DDP-FLOTA-E2E.md) | Fleet verification: the 5 cases, including the boat that signs on someone else's behalf |
| [`FLOTA-EN-RECEPCION.md`](FLOTA-EN-RECEPCION.md) | The certificate travels over the wire; the hub no longer accepts anyone with a key |
| [`DDP-EPOCH-CUSTODIA.md`](DDP-EPOCH-CUSTODIA.md) | An epoch jump requires the previous one's signature. Without this, anyone can raise the epoch |
| [`DDP-QUIC-E2E.md`](DDP-QUIC-E2E.md) | 200 messages over a real TLS 1.3 socket |
| [`QUIC-SERVIDOR-PARALELO.md`](../operations/QUIC-SERVIDOR-PARALELO.md) | Parallel acceptance: from 10 to 40 boats |
| [`POLL-SIN-AMBIGUEDAD.md`](../research/POLL-SIN-AMBIGUEDAD.md) | `Vacio` versus `Cerrado`: closes the ambiguity of `0` |
| [`PUMP-ESTADO.md`](../operations/PUMP-ESTADO.md) | The same across the full cycle |

## 3 · Storage and durability

| Document | What it contains |
|---|---|
| [`DDP-DURABILIDAD-CONFIGURABLE.md`](../operations/DDP-DURABILIDAD-CONFIGURABLE.md) | `sync` / `nosync` / `lote` in the profile. The **disk** decides, not the machine |
| [`DDP-DURABILIDAD-MEDIDA-NAS.md`](../operations/DDP-DURABILIDAD-MEDIDA-NAS.md) | First measurement on the NAS |
| [`DDP-SYNC-VS-NOSYNC-NAS-PC.md`](../operations/DDP-SYNC-VS-NOSYNC-NAS-PC.md) | **NAS versus PC**: on NVMe fsync costs nothing; on HDD it costs 291× |
| [`MAPSIZE-POR-AMBITO.md`](../operations/MAPSIZE-POR-AMBITO.md) | 1 GB holds 24 days of boats and **4 hours** of a ledger with 1 M users |
| [`MAPSIZE-EN-EL-PERFIL.md`](../operations/MAPSIZE-EN-EL-PERFIL.md) | A single source of truth, and the 1,400 MB ceiling on 32-bit |
| [`MAP-FULL-DIAGNOSTICO.md`](../architecture/MAP-FULL-DIAGNOSTICO.md) | **The diagnosis that cost hours**: it was not flow control, it was `MDB_MAP_FULL` hidden inside a generic error |
| [`RAM-HUB-MEDIDA.md`](../operations/RAM-HUB-MEDIDA.md) | The hub's RAM is the LMDB cache, not a leak |

## 4 · Measurement

| Document | What it contains |
|---|---|
| [`COSTE-VERIFICACION-MEDIDO.md`](../operations/COSTE-VERIFICACION-MEDIDO.md) | On the PC: **the expensive part is the hash chain, not the signatures** |
| [`COSTE-VERIFICACION-NAS-VS-PC.md`](../operations/COSTE-VERIFICACION-NAS-VS-PC.md) | **On ARM the conclusion flips**: signatures cost 45× more |
| [`VERIFICACION-POR-LOTES-NAS.md`](../operations/VERIFICACION-POR-LOTES-NAS.md) | Chunking does not save the individual signature; seals do |
| [`ED25519-EN-ARM-DIAGNOSTICO.md`](../security/ED25519-EN-ARM-DIAGNOSTICO.md) | Why it is 45× slower: **architecture, not frequency** (no NEON) |
| [`FLOTA-REPLICANDO.md`](FLOTA-REPLICANDO.md) | First complete scenario: boats that write and converge on a hub |
| [`SIMULACION-FLOTA-20-NODOS.md`](../research/SIMULACION-FLOTA-20-NODOS.md) | 20 real processes writing at the same time |
| [`NAS-LOTE-Y-QUIC-MEDIDO.md`](../operations/NAS-LOTE-Y-QUIC-MEDIDO.md) | Batching and QUIC on ARMv7. **47 s for 21,600 samples** |

---

## What is NOT there

So that nobody goes looking for it in vain:

| | |
|---|---|
| **Consensus** (PoW/PoS/BFT) | **It does not exist, by design.** The paper does not ask for it |
| **Certificate revocation** | Does not exist |
| **Certificate expiry** | Does not exist |
| **Recovery epoch** with a lost key | Designed, not built |
| **Partial replication** at scale (swarms of thousands) | The policy exists in the profile, untested |
| **BLE / LoRa / Wi-Fi Direct** | The `Transport` trait would allow it; **zero lines written** |
| **DHT** | Discovery is multicast on the LAN, and the ADR explains why |

## The three numbers that sum up the state

| | |
|---|---|
| **480,000** facts from 40 boats, zero losses | fleet replicating |
| **4.1 s** for 21,600 samples (6 h of boat) | on ARMv7 NAS with `nosync` |
| **45×** slower to verify on ARM than on x86 | why per-block signing is not optional |
