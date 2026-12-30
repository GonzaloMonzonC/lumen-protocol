# ADR-002 — Node profile: one binary, several rows

**Date:** 2026-11-24
**Status:** accepted (Gonzalo's decision)
**Context:** P2P paper + repo audit (`lumen-znet/tests/quic_e2e.rs`, `host.rs:1440`, `quic.rs:115`)

[Español](ADR-002-perfil-de-nodo_ES.md)

---

## Decision

There is **a single node product** (`lumen-nodo`). PC, NAS and boat are **the same binary** with a different
configuration row. **The browser is another product** and does not enter this table.

## Why the browser is left out

It is not a judgement: it is a measured incapacity.

| what the node needs | native | browser |
|---|---|---|
| UDP socket | `UdpSocket::bind` | does not exist |
| QUIC with TLS 1.3 | `quinn` + `rustls` | WebTransport has to be used (another API) |
| its own disk | `std::fs` + sqlite | OPFS, not implemented |
| stable clock | `Instant::now` | approximate, the tab sleeps |
| staying alive | it is a process | the user kills it |
| compiling to wasm | — | **fails today** (`getrandom`) |

Also `host.rs:2832` returns an error on purpose in `web:fetch` inside WASM: by design, the browser is not a
network peer. It shares **the frame** and **the `Host` trait**; it does not share a lifecycle.

---

## The profile (the table)

The table lives in the PDB, under `^SYS("NET",...)`. **It can only contain values whose code exists and has a
test.** A value without an implementation is not a value: it is a lie shaped like a flag.

```m
^SYS("NET","mode")         = "lan" | "wan" | "offline"
^SYS("NET","role")         = "hub" | "store" | "edge"
^SYS("NET","discovery")    = "multicast" | "none" | "seeds"*
^SYS("NET","transport")    = "quic" | "shm"
^SYS("NET","identity")     = "pin" | "pubkey" | "none"
^SYS("NET","clave_publica") = "<64 hex ed25519 del nodo>"   (si identity=pubkey)
^SYS("NET","raiz_armador")  = "<64 hex ed25519 del armador>" (opcional)
^SYS("NET","storage")      = "lmdb" | "sqlite"
^SYS("NET","pin")          = "<sha256 hex del certificado del par>" (requerido si identity=pin)
^SYS("NET","sign")         = "none" | "hash-chain"
^SYS("NET","auth")         = "macaroon" | "hmac" | "dev"
```

`*` = **not implemented**. The binary starts and says it to your face, not in a log.

### Real state of each value (measured, not assumed)

| value | code | proof |
|---|---|---|
| `mode=lan` | yes | `quic_e2e` on LAN/localhost |
| `mode=offline` | yes | does not open endpoint (trivial) |
| `mode=wan` | **partial** | QUIC works; NAT does not (no ICE/STUN) |
| `role=hub` | yes | accepts and writes to PDB |
| `role=store` | yes | same + serves `pull` |
| `role=edge` | yes | connects outwards |
| `discovery=multicast` | **yes** (see ADR-004) | `lumen-flota::descubrir` + `anuncio` v2: multicast, `bind_reutilizable`, binary announcement **signed with capabilities**, verified on 3 nodes on 2026-12-09 |
| `discovery=none` | yes | requires explicit peer |
| `transport=quic` | **yes** | `lumen-znet/tests/quic_e2e.rs:20` green |
| `transport=shm` | yes | `shm.rs` |
| **`identity=pin`** | **yes** | `PinnedVerifier` + `pinned_client_config` in `quic.rs`; `lumen-znet/tests/pin_e2e.rs` green (2/2) |
| `identity=none` | yes | `SkipCertVerifier` — dev only |
| **`identity=pubkey`** | **yes** | `identidad.rs` (Ed25519) + `tests/flota_pki.rs` (6 tests: own fleet accepts, foreign fleet rejects, impostor rejected) |
| `sign=none` | yes | — |
| `sign=hash-chain` | **yes** | `cadena.rs` + `tests/cadena_lmdb.rs` (deletes sample 5 of 8 and locates it, even after reopening the LMDB) |
| `auth=macaroon` | yes (Python) | `tests_macaroon.py` 31/31 |
| `auth=hmac` | yes | DDP signed, verified today |
| `auth=dev` | yes | **and must refuse to listen outside 127.0.0.1** |

### `storage` — the engine is configuration, not build

`sqlite` loads the database into RAM on open; `lmdb` reads by mmap without preloading, which is what allows a
node with a large PDB to start in seconds. Choosing it is a row of the profile, not a different recompile.

| value | engine | verified |
|---|---|---|
| `storage=lmdb` | `MemoryHost::from_lmdb` (mmap, directory) | writes, **persists after closing and reopening**, and sees the **same key** as sqlite (`lmdb_y_sqlite_ven_la_misma_clave`) |
| `storage=sqlite` | `MemoryHost::from_sqlite` (file) | writes and persists after reopening |

If `storage=lmdb` is requested in a binary compiled without the `motor-lmdb` feature, `validate()` returns
`NotImplemented` and **the node does not start**: starting by reading with sqlite while the config says lmdb
would be exactly the lie this ADR forbids.

⚠️ Classic confusion: **sqlite works on a file, LMDB on a DIRECTORY** (`data.mdb` + `lock.mdb`). The binary
prints which one it uses and where it comes from before serving.

---

## Transport bug found when connecting two nodes (2026-11-24)

The first day two `lumen-nodo` really talked, the receiver processed **valid frames of length 0** after each
good frame: 6 frames "applied" and 8,223 bytes when 31 had been sent.

It was not the node: it was `QuicTransport::read`. `read_buffer` is resized to 65,536 with zeros and
`recv.read` only fills the first `n`; the "still pending" condition compared against the **size of the Vec**
(65,536) instead of against the bytes read. Result: after the first real read, the next one delivered ~65 KB
of padding and **lost** the bytes of the second read.

Fixed with a `read_len` field (real bytes) and a regression in `lumen-znet/tests/read_sin_relleno.rs`. It
affected **any** consumer of the transport (node, znet, MCP), not only the node. Commit `98083504`.

**Lesson for the ADR:** this failure was not visible by reading the code nor with unit tests of the codec.
It came out when running two processes. It is the strongest argument for the ADR to demand *code with an
executed test*, and not only code.

### `identity=pin` — what it does exactly

The QUIC client compares the SHA-256 fingerprint of the certificate the peer presents with the one fixed in
`^SYS("NET","pin")`. If they do not match, **the handshake does not complete** — there is no connection, no
"warning and continue".

It is not PKI: there is no authority nor chain of trust. It is "I trust exactly this node and no other",
which is what a PC↔NAS needs before a fleet root exists. The fingerprint is obtained from the server node
itself (`server_with_pin()` returns it on startup).

**Verified** (`lumen-znet/tests/pin_e2e.rs`): with the right fingerprint the DDP frame travels and returns
intact; with another node's fingerprint, the handshake fails.

---

## Rule of security over configuration

**A `mode=lan` with `auth=dev` cannot listen on `0.0.0.0`.** Without exception.
A development mode that accepts connections from the network is not a development mode: it is an open door
with a label that says "dev".

The binary validates its profile on startup and **refuses to start** if the profile is incoherent. It does
not warn and continue: it does not start.

---

## Reference profiles

Updated 2026-12-09: the fleet of four nodes (neferu, asus, surface6, L13) runs with **`identity=pubkey`**, not
`pin`. `pin` is still valid for a loose PC↔NAS, but it does not allow a fleet (there is no record of who is
who).

| | PC (L13) | NAS (Neferu) | Boat |
|---|---|---|---|
| `mode` | `lan` | `lan` | `wan` |
| `role` | `hub` | `store` | `edge` |
| `discovery` | `multicast` | `multicast` | `seeds`* |
| `transport` | `quic` | `quic` | `quic` |
| `identity` | `pubkey` | `pubkey` | `pubkey` |
| `sign` | `none` | `none` | `hash-chain` |
| `auth` | `hmac` | `hmac` | `macaroon` |

`identity=pin` is still available and is the transport layer (fixes the TLS certificate); `pubkey` is the
authorship layer of the datum. They can coexist.

**All the values in the table have code and an executed test.** Only `discovery=seeds` remains unimplemented.

---

## `identity=pubkey` — authorship and fleet

With `pin`, trust is a hash copied by hand: it serves for PC↔NAS, not for a fleet. Here **the node is its
key** (Ed25519) and there is a **shipowner root** that signs the keys of its boats:

```text
  RAÍZ DEL ARMADOR (Ed25519)
     └── firma ──▶ clave del BARCO
                    └── firma ──▶ sus muestras
```

A boat accepts another if its key **hangs from the root of its shipowner** — without hash lists and without
a remote authority.

### What distinguishes this from `sign=hash-chain`

| | `sign=hash-chain` | `identity=pubkey` |
|---|---|---|
| proves | that no stretch is missing | **who** wrote |
| proves | that nobody altered a sample | which fleet it is from |
| **does not** prove | who wrote | that the datum is true |

**Both together are a defensible logbook**: chain + signature + fleet.

### Layers, not substitutes

`pin` verifies the certificate **of the transport** (TLS). `pubkey` verifies **authorship of the datum**.
They do not compete: a node can have pin and pubkey at the same time.

### Decision: it is rejected by fleet, not by signature

A boat from another shipowner can present a **cryptographically perfect** signature and still be rejected.
That is the test that matters (`un_barco_de_otra_flota_se_rechaza_aunque_firme_bien`): for a shipowner, "the
signature is good" is not enough; it has to be **from this fleet**.

### Custody of the root

The root's seed is the key to the whole fleet. If it leaks, **all the certificates have to be reissued**. The
binary warns when generating it (`--nueva-raiz`) and recommends keeping it offline.

---

## `sign=hash-chain` — integrity, not authorship

The value is stored chained, in plain text readable from M:

```
|<valor>|<prev_hash>|<hash>          hash = sha256(prev || valor)
```

Every 100 samples the block is sealed (`sha256(sello_anterior || hashes...)`), which allows verifying 21,600
samples with 216 checks instead of 21,600 — the difference between verifying on board or not being able to.

**⚠️ What the chain proves and what it does not:**

| proves | does not prove |
|---|---|
| that no stretch is missing (and which one is) | **who** wrote the samples |
| that nobody altered a sample without breaking the chain | that the sender is who it says it is |
| that the order is the right one | that the datum is true |

For authorship `identity=pubkey` is needed (implemented: `identidad.rs` + `tests/flota_pki.rs`). `pin` does
**not** give authorship of the datum: it only fixes the transport's certificate. Saying "signed" when there
is only a chain — or only a pin — is exactly the kind of exaggeration this ADR exists to avoid.

**Rewriting the past is rejected:** chaining a sample earlier than the last of its series would break
everything that hangs from it, so the node denies it.

**The state lives in `^CADENA` and is not accepted over the network.** If a peer could write the "last
hash", it would falsify the past of an entire series. It is a cache, not the truth: if it is lost, it is
rebuilt by walking the series with `--verificar`.

---

## Consequences

**In favour:** one bug is fixed in the three places at once. The hash chain is activated on the boats with a
row, not with a fork.

**Against:** a lying profile ruins the advantage. Hence the rule of "no value without code and test", which
is the only thing that prevents this table from becoming the paper again.
