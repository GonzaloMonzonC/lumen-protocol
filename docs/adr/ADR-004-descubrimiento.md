# ADR-004 — Node discovery: one protocol, signed and with capabilities

**Date:** 2026-12-07
**Status:** **implemented and verified on 4 nodes** (2026-12-08)
**Context:** ADR-002 (node profile), ADR-003 (fleet identity) and the measured state of the Neferu node on
2026-12-07.

> **Update 2026-12-08.** The design was implemented and certified against four real nodes (neferu, asus,
> surface6, L13): the signed v2 announcement is live, each node sees the other three and marks them
> `confianza=si` according to `^FLOTA`. The "implementation pending" state of the original header was false
> at that date.
>
> Measured: the complete fleet passed 25/25 tests (discovery, identity, own RAG and MCP between peers). The
> operational detail — and the traps that cost hours — is in
> `mvm-nas/docs/servidor-llm/10-flota-descubrimiento-mcp.md`.
>
> What of this ADR still holds: **`^FLOTA` is seeded by hand and is not writable over the network** (confirmed:
> remote `pdb_set` rejects the `FLOTA` namespace). Discovery discovers and labels; **it does not
> self-register**. That is not a shortcoming: it is the design, and now it is proven in the negative.
>
> **Note on names and addresses (2026-12-09).** What this ADR calls `mvm-nas` is today the public repo
> **[`lumen-mvm`](https://github.com/GonzaloMonzonC/lumen-mvm)** (MIT). The old name is kept because it is
> what the commits, binaries and processes had when the decision was taken; translating it here would falsify
> the record. The addresses that appear are `10.0.0.x` **placeholders**: the real LAN is not published.

[Español](ADR-004-descubrimiento_ES.md)

---

## The problem

Today **two discovery protocols** coexist that do not talk to each other:

| | `lumen-nodo::descubrir` | `mvm-nas` (`lumen-m-light::lan`) |
|---|---|---|
| Transport | multicast `239.255.77.77:9444` | broadcast `255.255.255.255:47113` |
| Format | LUMEN frame + payload `v1\|rol\|ip:port\|huella` | loose text `LUMEN1\|id=…` |
| Identity | TLS certificate fingerprint | **none** |
| N nodes per machine | yes (`bind_reutilizable`) | no |
| Authentication | none (allows pin) | **none** |

Consequences measured on 2026-12-07, with three real nodes (NAS `.14`, L13 `.17`, Asus `.20`):

1. **They see each other by luck.** The cycle is "announce and then listen 6 s out of every 20". Many windows
   end in `fin: 0 nodo(s)`; the Asus took minutes to see L13.
2. **Anyone can poison `^NODOS`.** An unsigned announcement is not distinguishable from a legitimate one: any
   host on the LAN can invent a node.
3. **`^NODOS` does not say what each node knows how to do**, so M cannot route ("send it to the node that
   serves LLM") without manual configuration.

And an underlying contradiction: ADR-002 says «there is **a single** node product», but `mvm-nas` reimplemented
discovery and identity in parallel while those functions were being incorporated into `lumen-protocol`.

---

## Decision

### 1. A single implementation

Discovery lives **in `lumen-protocol`** and all products use it. `lumen-m-light::lan` and `mvm-nas::lan_bg`
**are deleted**. There are no two protocols.

> **Done on 2026-12-09.** `mvm-nas::lan_bg` no longer existed (only the comment that replaced it was left).
> `lumen-m-light::lan` was missing: it was 319 lines of v1 announce/discovery of which **only `ip_local()`**
> was used, from `host.rs`. The file was deleted and `ip_local()` moved to `lumen-m-light::red` — a network
> utility unrelated to discovery. The ADR said «it is deleted» and it was not true; now it is, and `red.rs`
> exists so that a half-baked `lan.rs` does not grow back.

The ADR-002 transport is kept: **multicast** `239.255.77.77:9444`, TTL 1 (does not cross a router), socket
`bind_reutilizable` (several nodes per machine) and frame `TYPE_DISCOVER` (0x08). `MAX_FRAME_PAYLOAD` is
65500, so size is not a problem.

### 2. The announcement is binary, versioned and signed

Text was acceptable for a "hello"; with signatures it is a risk: the signature depends on a text
canonicalisation and that is where bugs sneak in (order, spaces, capitals, encoding). The payload is binary
of **fixed length**, big-endian, and the signature covers **exactly the bytes that travel**, without
reinterpretation.

```
off  tam  campo
  0    1  version = 2
  1    1  flags            (reservado, 0)
  2    2  puerto           (0 = no acepta conexiones entrantes)
  4    4  cap              (máscara de capacidades, ver §3)
  8    8  seq              (monótona por emisor)
 16    8  ts               (epoch en segundos)
 24   32  clave pública ed25519 del nodo
 56    1  len_id
 57    L  id               (UTF-8, 1..24 bytes)
57+L   4  ipv4             (la que el emisor cree que tiene)
61+L  64  firma ed25519 sobre los bytes [0, 61+L)
```

Typical size: **133 bytes**. The signature is `Identidad::firmar()`, the verification `verificar()`, both
already in `lumen-nodo/src/identidad.rs` (with ML-DSA available for the day the fleet asks for it).

### 3. The capabilities are a fixed protocol mask

| bit | name | meaning |
|---|---|---|
| 0 | `mvm` | runs M |
| 1 | `llm.serve` | serves inference |
| 2 | `mcp.server` | exposes tools |
| 3 | `mcp.client` | consumes tools |
| 4 | `rag` | has an indexed corpus |
| 5 | `store` | persists replicas |
| 6 | `pull` | serves replication `pull` |
| 7 | `cron` | runs jobs |
| 8 | `ddp` | participates in fact sync |
| 9-31 | — | reserved; extending requires raising `version` |

**The detail does not go in the announcement.** If you want to know which models it serves or which tools it
exposes, you ask over the authenticated channel. An announcement that grows gets fragmented and starts
failing without explanation; discovery says **who and what**, not "everything about me".

### 4. The role does not travel: it is a local preset

Two sources of truth (`rol` and `cap`) end up contradicting each other the day someone configures `rol=store`
with the `store` capability turned off. So on the wire only `cap` goes, and the `rol` of ADR-002 is
**expanded** to capabilities at startup:

| `rol` (local config) | expands to | announces port |
|---|---|---|
| `hub` | `mvm` + `store` + `pull` + `mcp.server` + `mcp.client` | yes |
| `store` | `mvm` + `store` + `pull` + `mcp.client` | yes |
| `edge` | `mvm` + `mcp.client` | **0** |

`edge` is not a capability: it is the **absence** of reachability. A node that only connects outwards
announces itself with `puerto=0`; the others know it exists and that **they cannot use it as a destination**.
Negative bits are not needed.

On top of the preset, each node turns on its own by configuration: `llm.serve`, `rag`, `cron`, `ddp`. Serving
LLM is a **capability of any node**, not a separate product: the binary, the identity and the discovery are
the same.

### 5. Coherence is verified at startup, not at discovery

ADR-002 already commands refusing to start with an incoherent profile. These are added:

- `puerto > 0` ⇔ accepts inbound. `rol=edge` with a port **does not start**.
- A capability that requires inbound (`llm.serve`, `mcp.server`, `pull`, `store`) with `puerto=0` **does not
  start**. Serving without being reachable is a promise that cannot be kept.

What cannot be configured incoherently cannot be announced incoherently.

### 6. Trust: `^FLOTA`, and two explicit levels

The registry is **`^FLOTA(<nodo>,"clave")`**, the same one as ADR-003, seeded **locally** and never over the
network (if a peer could register, it would register itself and the registry would be worth nothing).

| level | condition | what is done with its capabilities |
|---|---|---|
| `confianza=si` | its public key is in `^FLOTA` | **they are used** to route |
| `confianza=no` | it is not, or invalid signature | it is seen in `^NODOS`, **they are ignored** |

"Seeing a node" and "trusting a node" stop being the same thing. Today they are the same, and that is the hole
through which anyone gets into `^NODOS`.

### 7. Listening is permanent

The listening socket is opened **once** and attended by a reader thread; the announcement goes on its own
timer (every `TTL/3`, 20 s by default). The 6 s windows that made discovery a matter of luck are over.

---

## Verification of an announcement (in this order)

1. **Exact length**: `len == 61 + len_id + 64`. If not, it is discarded.
2. **Version**: `2`. If the first byte is `0x4C` (`'L'`) it is a **text v1 announcement** → accepted as
   `confianza=no` (migration, §Migration).
3. **Signature**: `verificar(clave, bytes[0..61+L], firma)`. If it fails → **it is discarded and counted**
   (not silenced: an announcement with a bad signature is a signal).
4. **Freshness**: `|ts − now| ≤ 300 s`. Outside → discarded as old.
5. **Anti-replay**: `seq` greater than the last seen from that key. If not → discarded.

> **`seq` has to be monotonic ACROSS RESTARTS, not only within one.**
> Measured on 2026-12-09: the sender started at `seq = 0`, and the peers keep the last `seq` seen per key in
> memory. On restarting a node that had reached `seq = 6622`, its new announcements (`seq = 2`) were discarded
> as replay: the node became **invisible** to the others. Pruning `^NODOS` at 300 s fixes nothing, because
> the anti-replay filter does not live in the PDB but in the receiving process. At one announcement every
> `TTL/3`, recovering the counter would take ~12 hours.
>
> Fixed by starting `seq` from `epoch_s()`: the epoch grows faster than the counter (1/s versus 1/6.7 s), so a
> later start always gives a greater `seq`, without a state file to guard and without adding a dependency
> that the `ts` did not already have (the ±300 s freshness already demands healthy clocks).
6. **IP**: if the payload's `ipv4` does not match the source's, `nat=si` is marked and **the source's is
   used** (the payload's is chosen by the sender).
7. **Trust**: if the key is not in `^FLOTA`, it enters with `confianza=no`.

In `^NODOS` is written: `ip`, `port`, `ver`, `host`, `cap`, `confianza`, `seq`, `ts`, `visto`, `nat`. With that
M can route without manual configuration.

---

## What it proves and what it does NOT prove

| | proves it | does **not** prove |
|---|---|---|
| ed25519 signature | that the sender has the private key | that the capabilities are true |
| `seq` + `ts` | that it is not a repeated nor old announcement | that the sender's clock is right |
| `ip` payload vs source | detects NAT or IP spoofing | — |
| signed capability | that **that key says** it serves LLM | that it really answers |
| `^FLOTA` | that the key is of this fleet | that the node is healthy |

A node can impeccably sign «I have `llm.serve`» and be down. The capability is **a promise**; the truth is
known when using it, and the failure must degrade trust. This is documented here so that nobody reads it as a
guarantee.

---

## Migration v1 → v2 (without a day-D flag)

- A **v1** node (text) is still accepted and enters `^NODOS` with `confianza=no` and `cap=0`. It is seen, not
  used.
- A **v2** node verifies the signature and, if the key is in `^FLOTA`, uses capabilities.
- Nothing has to be switched off: each node is updated when its turn comes.

---

## Implementation state (measured on 2026-12-09)

The previous table said «missing» in seven rows. **It was false**: it was implemented on the 8th and not
updated here. This is the version checked against the wire.

| piece | status | proof |
|---|---|---|
| multicast + `bind_reutilizable` + TTL 1 + `TYPE_DISCOVER` | **exists** | `lumen-flota::descubrir`; 3 nodes captured in the group `239.255.77.77:9444` |
| ed25519 identity (`firmar`/`verificar`, hex) | **exists** | `lumen-flota::identidad`; signatures verified from the 3 nodes |
| `^FLOTA` as local registry | **exists** | `^FLOTA` with 4 nodes (asus, l13, neferu, surface6) |
| signed binary payload v2 | **exists** | 3 v2 announcements decoded, **ed25519 signature ✅ valid** in all 3 |
| `cap` mask and its validation | **exists** | `anuncio::cap`, `DEFINIDAS`, `EXIGEN_ENTRANTES` |
| `rol` → `cap` presets + validation at startup | **exists** | `PerfilRed::validar`; startup rejected if incoherent |
| permanent listening (reader thread) | **exists** | `servicio_anuncio`: socket opened once, announcement every `TTL/3` |
| `^NODOS` with `cap`/`confianza`/`seq`/`ts` | **exists** | surface6 sees `{asus, neferu}` and does not see itself |
| deleting `lumen-m-light::lan` and `mvm-nas::lan_bg` | **exists** | `lan_bg` eliminated; `lan.rs` **deleted** on the 9th, `ip_local()` moved to `red.rs` |

### The wrapper that this ADR did not document

The announcement **does not travel alone**: it goes inside a **5-byte** LUMEN frame that this document
omitted. Without this, whoever implements the parser from the ADR fails (it failed in the verification of the
9th).

```
off  tam  campo
  0    1  0x80           (marca de frame)
  1    1  len            longitud del anuncio = 61 + len_id + 64
  2    2  tipo  BE       0x0008 = TYPE_DISCOVER
  4    1  0x00           (reservado)
  5    L  anuncio v2     el layout de la tabla de arriba
```

Checked on the three nodes: `asus` id of 4 bytes → `len=129`, datagram 134; `surface6` id of 8 → `len=133`,
datagram 138; `neferu` id of 6 → `len=131`, datagram 136. The `len` of byte 1 matches exactly `61 + len_id +
64`.

### The capabilities are derived from the state, not from a fixed list

Until the 9th the node always announced `mvm, llm.serve, mcp.client` (mask `11`), even when it had RAG
(`rag_scope="*"`) and exposed MCP (`/mcp` answers). Announcing too little **is also lying**: routing by
capabilities cannot ask «who has a corpus» if nobody turns the bit on.

Fixed in `mvm-nas::net::capacidades_reales`: `rag` is turned on if `^RAG` has data and `rag_scope != "-"`;
`cron` if `^CRON` has jobs; `mcp.server`/`llm.serve` if the node listens on a port. `^CONFIG("net_cap")` still
commands if it is set.

> **Measured trap:** `$DATA` returns **1, 10 or 11** depending on whether there is a value and/or children.
> `^RAG("doc",1,"texto")` gives **10** (descendants without their own value). Demanding `$DATA=11` left RAG
> off just in the normal case of an indexed corpus. The right condition is `$DATA != 0`.

### A leftover that remains in sight

`lumen-flota::descubrir` **is not** dead: it is the socket layer (`Descubrimiento::unirse`, `GRUPO_POR_DEFECTO`,
`interfaz_v4`) that `servicio_anuncio` and `host.rs` use. What survives of v1 inside it are its `struct
Anuncio` and `VERSION_ANUNCIO = 1`.

That leftover is used by the **reference binary `lumen-nodo`**, which still announces v1. In production it
does not bother (the fleet runs `mvm-nas`, which announces signed v2), but it contradicts the «single
implementation» of this ADR as long as it is there. The right thing is to migrate `lumen-nodo/main.rs` to the
v2 announcement and delete the v1 `Anuncio`, or retire that binary. It is noted, not resolved.

### What remains unresolved

`^NODOS` did not dump the same on the four nodes: surface6 saw `{asus, neferu}`, while **asus had an empty
`^NODOS`** in the same window. All three were announcing (valid signature, increasing `seq`). It is a failure
of the dump to the heartbeat, not of the discovery — and it shows that «announcing» and «registering» are two
steps that have to be tested separately.

---

## Consequences

**In favour:** a single protocol, a single identity, and discovery stops being an open door. The capabilities
let the fleet organise itself («the nearest node with `llm.serve`») without manual configuration, and the LLM
server stops justifying a separate product.

**Against:** a signed announcement demands that each node has its key — one more provisioning step, and
custody (the seed does not go in the log). Also, as long as the fleet is three nodes, `^FLOTA` is seeded by
hand; that is fine and it is the price of the registry not being writable over the network.

**What this ADR does NOT resolve** (and must not pretend it does):

- **Traversing NAT** (ICE/STUN/TURN): a node behind CGNAT does not announce reachability and remains invisible
  as a destination.
- **Key revocation**: if a key leaks, today there is no revocation list.
- **Anti-equivocation**: a node can announce different capabilities to different neighbours. Requires
  consensus, and it is another ADR (the money one).
- **IPv6**: only IPv4. The LAN of old PCs does not need it today.
- **`discovery=seeds`**: outside the LAN it is still not implemented.
