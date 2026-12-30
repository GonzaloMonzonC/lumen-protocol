# Query to Zalo and Lisa — canonical format and transport between nodes

**Date:** 2026-10-19 · **Consulted:** Zalo (`/v1/chat`, HMAC) and Lisa (`/v1/chat`)
**Method:** the three proposal docs sent as short questions (≤800 chars, per `a2a-communication`)
**Verification:** every technical claim from Zalo checked against the repo's code.

> **Note (2026-12-29) — what was fixed later.**
> - **QUIC's insecure default no longer exists**: `quic.rs` says «there is no insecure default» — the client demands an explicit `ClientConfig`: `pinned_client_config` (peer fingerprint, `identity=pin`) or `insecure_client_config`/`client_insecure`, whose name says exactly what it does (dev/tests only). `SkipCertVerifier` is private.
> - The TLS provider is now **aws-lc-rs with X25519MLKEM768** (post-quantum) first.
> - **Unchanged**: `host.rs` only has `mcp_http_request` — `mcp:call` has no QUIC branch. That is still the real work of Phase 1.
> - `quic.rs` still has `max_early_data_size = u32::MAX` and `enable_early_data = true`.

[Español](CONSULTA-zalo-lisa-transporte_ES.md)

---

## 1. Canonical format — consensus

**Zalo: `frame.rs`.** His reasons, and they match the proposal:

> *"It is the only format in the spec: Hyb128 + type + flags + payload, static dictionary + session, 12 frame types and PROBE/ACK handshake.
> `shm.rs` (magic LUME): zero-copy **intra-node**. It does not cross a socket nor works between machines.
> `lumen_transport.py` (LUM01 + zlib): old Python shim. No negotiation or frame types, and zlib adds dependency + CPU.
> `frame.rs` is fixed little-endian, no padding and no external compressor → same behaviour on Windows/Linux/Mac."*

**Contribution I did not have:** *"`lumen-mcp` already implements it (`frame.py`, `frame_assembler.py`, `negotiation.py`), including the Windows pipes fix."*

✅ **Verified in the repo:** `implementations/python/src/lumen/frame.py`, `frame_assembler.py`, `negotiation.py` exist. **The Python implementation of the canonical one is already written** — it does not have to be created.

**Migration plan Zalo proposes:**
> *"`shm` as local fast-path with fallback to frame; LUM01 deprecated after shim; new connections negotiate PROBE/ACK and, if it fails, JSON-RPC."*

This matches the 3-layer architecture of the proposal: local SHM → frame between nodes → JSON-RPC fallback.

**Lisa:** contributed no technical criterion. Her two answers were generic (*"LUMEN is the cognitive protocol with SHM zero-copy and PDB..."*) even after reformulating the question.
**Her query is discarded** — she is in a memory-response loop, not analytical. It is not a failure of the question: the second one was direct and specific.

---

## 2. Transport — Zalo recommends QUIC, and warns of three serious risks

> *"**Recommendation: QUIC as canonical between nodes (Level 4).**
> QUIC risks: client does not verify certificates → **encryption without authentication**. Anyone with a self-signed cert impersonates a node. Trivial MITM on an untrusted network. 0-RTT → early data **replayable** and without forward secrecy. Idempotent messages only. Never for mutations. DoS surface: fragment reassembly and channel creation without negotiated limits.
> **Mandatory mitigation:** verification with pinning or own CA + **mutual macaroons**. 0-RTT off by default or restricted.
> HTTP + LUMEN on top: double framing and headers, you throw away the semantic compression and the O(1) skipping that justify LUMEN; HTTP/2 flow control adds a queue. Useful as **corporate fallback, not as canon**."*

### Verification in code of his three claims

| Zalo's claim | Verified | Evidence |
|---|---|---|
| The client does NOT verify certificates | ✅ **TRUE** | `quic.rs:43` — `struct SkipCertVerifier` implements `ServerCertVerifier` with a `verify_server_cert` that verifies nothing |
| 0-RTT enabled and unrestricted | ✅ **TRUE** | `quic.rs:103,123,394,417` — `max_early_data_size = u32::MAX` and `enable_early_data = true` |
| X25519 does not authenticate | ✅ **TRUE** | `crypto.rs:36` — *"X25519 key exchange provides encryption but NOT authentication. Without an external authentication mechanism... vulnerable to MITM"* |

**He was not wrong about anything.** And it matches the code itself, which already warned.

### The detail he contributes and I did not have: **macaroons**

> *"the doc already says X25519 alone does not authenticate"* and proposes **mutual macaroons** as authentication.

✅ The repo **has** `implementations/rust/src/macaroon.rs`. **The authentication piece already exists** — PKI does not have to be invented. This turns the blocker "QUIC without cert verification" into something solvable with existing code: **macaroons instead of PKI to authenticate nodes.**

---

## 3. Consensus and corrections to the proposal

| Point | Original proposal | Zalo consensus | Status |
|---|---|---|---|
| Canonical format | `frame.rs` | **`frame.rs`** | ✅ ratified |
| `shm.rs` | local fast-path | **intra-node, does not cross a socket** | ✅ ratified, with nuance |
| `lumen_transport.py` | "legacy" lineage | **old shim, deprecate** | ✅ ratified |
| Transport | QUIC + HTTP fallback | **QUIC canonical, HTTP fallback** | ✅ ratified |
| QUIC authentication | "missing verification" | **mutual macaroons + pinning** | 🔧 **concrete improvement** |
| 0-RTT | advantage | **replay risk: idempotent only** | 🔧 **correction** |
| Python implementation | "has to be migrated" | **`frame.py`/`negotiation.py` already exist** | 🎯 **saves work** |

### Three things that change the plan

1. **The Python framing does not have to be written.** `lumen/frame.py` + `negotiation.py` + `frame_assembler.py` already exist. Phase 1 drops from "implement" to "connect".
2. **Authentication is solved with macaroons**, not PKI. `macaroon.rs` is already there.
3. **0-RTT is not a free advantage.** `max_early_data_size = u32::MAX` is a real risk: restrict it to idempotent frames (`PROBE`) and turn it off for mutations.

---

## 4. What is still unresolved (and I verified)

### ⚠️ The MVM only knows how to speak MCP over HTTP

`host.rs` — the three MCP actions use the **same** function:

```rust
"tools" => mcp_http_request(&url, "tools/list", ...),
"ping"  => mcp_http_request(&url, "initialize", ...),
"call"  => mcp_http_request(...),
```

**There is no QUIC or LUMEN branch.** The field `^SYS("MCP",server,"type")` is read and reported in `mcp:list`, **but it is not used to choose the transport** — the code always goes to `mcp_http_request`.

That is: **the decision "QUIC canonical" is not implemented in the consumer (MVM).** `quic.rs` exists as a library, but `host.rs` does not call it. **That is the real work of Phase 1.**

| piece | status |
|---|---|
| `quic.rs` (QUIC client/server) | ✅ exists |
| `frame.rs` (framing) | ✅ exists |
| `macaroon.rs` (authentication) | ✅ exists |
| `lumen/frame.py` + `negotiation.py` | ✅ exist (Zalo confirmed it) |
| **`host.rs` → transporting `mcp:call` over QUIC** | ❌ **does NOT exist** — today only `mcp_http_request` |

### Lisa is not reliable for architecture

Two attempts, two memory answers (*"LUMEN is the cognitive protocol with SHM zero-copy and PDB..."*), even with the second question reformulated and very specific. **It is not a failure of the question.**
For technical queries: **Zalo (full KB) + verification in code**. Lisa for planning/orchestration.

---

## Conclusion

**Zalo ratifies the three decisions and contributes two improvements that save work** (Python framing already exists, macaroons already exist) **and one security correction** (0-RTT replayable).

The transport proposal is thus:

```
SHM (mismo host)  →  frame.rs sobre QUIC (entre nodos)  →  JSON-RPC (fallback)
                     + macaroons mutuos
                     + 0-RTT solo en PROBE/discovery
```

And the order of work changes a little, now that we know exactly what is missing:

| # | step | status |
|---|---|---|
| **Phase 0** | canonical = `frame.rs` | ✅ **decided** (proposal + Zalo) |
| **1a** | port `frame.py`/`negotiation.py` to the servers | 🎯 the code already exists; needs connecting |
| **1b** | **`host.rs`: `mcp:call` over QUIC** (today only `mcp_http_request`) | ❌ **the real work** |
| 2 | mutual macaroons + pinning + restricted 0-RTT | 🎯 `macaroon.rs` already exists |
| 3 | `^TOOLS_AGENTE` (MVM layer 2) | pending |

**The bottleneck is no longer "deciding the protocol" — it is that the consumer (the MVM) only knows HTTP.**
Everything else is written in the repo.
