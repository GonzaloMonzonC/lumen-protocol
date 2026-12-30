# Proposal — transport between LUMEN nodes (not plain HTTP)

**Date:** 2026-10-19 · **Repo:** `lumen-protocol` @ `d0245c85`
**Status:** proposal to decide. Nothing implemented.
**Replaces** the previous idea of "HTTP JSON-RPC endpoint" — it was the lazy solution.

> **Note (2026-12-29) — how it evolved.**
> - **QUIC between nodes already works**: 200 DDP messages over a TLS 1.3 socket, with
>   fingerprint pin (`DDP-QUIC-E2E.md`, 24 Nov). → Phase 1 (transport) is done for DDP.
> - `quic.rs` no longer says "local development only": it works with a certificate
>   fingerprint (`QuicEndpoint::aceptar_conexion`, `huella_hex`).
> - **The MVM still speaks MCP over HTTP** (`mcp_http_request` in host.rs has no
>   `type="quic"` branch): decision 3 below **is still not taken**.
> - The canonical format is still `frame.rs` (the note in
>   `lumen-universal-protocol-strategy.md` already warns that «LUM\x01 + zlib» is the
>   dashboard lineage, not the canonical one).

[Español](PROPUESTA-transporte-entre-nodos_ES.md)

---

## Your question, answered

> *"I would like a more efficient binary communication method between nodes — I think we
> already apply the LUMEN protocol over HTTP, right?"*

**Yes. And there is more than you remember: the LUMEN binary protocol is already
implemented in Rust and in Python.**
But it is badly used, and that is the real problem.

---

## Verified inventory: what really exists

### The real protocol (`implementations/rust/src/`)

| module | what it does |
|---|---|
| **`frame.rs`** | LUMEN frame: `[LEN:Hyb128][TYPE:1B][FLAGS:1B][PAYLOAD]` — **overhead 3-7 bytes** |
| **`compress.rs`** | compression with a **static dictionary** (JSON → compact binary, lossless roundtrip) |
| **`hyb128.rs`** | variable length: ≤63 → 1 byte |
| **`transport.rs`** | LTA transport over streams |
| **`quic.rs`** | **QUIC (RFC 9000)**: mandatory TLS 1.3, 0-RTT, IP migration, multiplexing |
| **`mux.rs`** | stream multiplexing |
| **`datagram.rs`** | datagrams |
| **`shm.rs`** | zero-copy SHM between processes (same host) |

**Frame types**: `REQUEST(0x01)`, `RESPONSE(0x02)`, `NOTIFY(0x03)`, `STREAM_DATA(0x04)`,
`SCHEMA_PATCH(0x05)`, `STREAM_INIT(0x06)`, `DICT_SYNC(0x07)`.

### Python implementations (verified)

| file | what it implements |
|---|---|
| `implementations/mcp-servers/lumen_server.py` | **the complete Rust frame**: `_hyb128_encode` + `_build_lumen_frame` + `compress_value` |
| `implementations/python/src/lumen/shm.py` | SHM with magic `"LUME"` |
| `implementations/mcp-servers/thinking/lumen_transport.py` | WebSocket + another framing (`LUM\x01`+zlib, the dashboard's) |

### The problem: **three different formats** coexisting

| format | where | magic | compression |
|---|---|---|---|
| **Canonical LUMEN frame** | `frame.rs` + `lumen_server.py` | **none** (LEN:Hyb128 first) | static dictionary |
| **SHM** | `shm.rs` + `shm.py` | `0x4C554D45` "LUME" | none (zero-copy) |
| **Dashboard WS** | `lumen_transport.py` | `"LUM\x01"` | **zlib** |

> **Three lineages incompatible with each other.** The one in `lumen_transport.py` says
> so in its own doc: *"passthrough for legacy JSON"* — it is the one left behind.
>
> `docs/protocol/lumen-universal-protocol-strategy.md` describes the format as
> *"LUM\x01 + u32 length + zlib"*, which is **the dashboard's, not the canonical one**.
> The strategy documentation is describing the secondary lineage.

---

## The proposal: **LUMEN over QUIC, not over HTTP**

### Why QUIC and not HTTP

| | HTTP/1.1 or /2 with LUMEN on top | **QUIC (already implemented)** |
|---|---|---|
| Already exists in Rust | ❌ | ✅ `quic.rs` |
| Multiplexing without head-of-line | ❌ (1.1) / ⚠️ (2) | ✅ native |
| Mandatory TLS 1.3 | ⚠️ optional | ✅ **forced** |
| 0-RTT (reconnect without handshake) | ❌ | ✅ |
| IP change without cutting (mobile/WiFi) | ❌ | ✅ |
| Bidirectional streams per stream | ❌ | ✅ |
| Frame overhead | HTTP headers (~200-800 B) | **3-7 B** |

**HTTP + LUMEN on top is the worst of both worlds**: you pay text HTTP headers and then
compress the body. If you already have `quic.rs` with TLS and multiplexing, HTTP only
adds a layer.

### The transport model per link type

```
┌─────────────────────────────────────────────────────────────┐
│ MISMO HOST (Hermes ↔ thinking/pdb)                          │
│   SHM zero-copy · 3407 calls/s @ 0,29 ms · 0 copias         │  ✅ YA EXISTE
├─────────────────────────────────────────────────────────────┤
│ LAN / nodo ↔ nodo (MVM en casa, NAS, taller)                │
│   QUIC + LUMEN frame · TLS 1.3 · 3-7 B overhead             │  ✅ quic.rs
├─────────────────────────────────────────────────────────────┤
│ INTERNET / NAT hostil / CF Worker                           │
│   HTTP/2 o WebSocket + LUMEN frame (fallback)               │  ⚠️ parcial
└─────────────────────────────────────────────────────────────┘
```

**HTTP does not disappear: it remains as a *fallback* where QUIC does not pass**
(corporate proxies, CF Workers, networks blocking UDP). But **it is not the main path
between LUMEN nodes**.

### And here is the key to what you asked about the operating system

> *"we will have lumen nodes running on Windows or Linux or Mac, with our versions of
> lumen-os"*

That is **the decisive argument for QUIC + binary**:

- **HTTP forces a different server stack** on each OS (IIS/Kestrel, nginx, launchd…).
  More surface, more differences.
- **QUIC runs over the system UDP**, and `quic.rs` is **the same Rust code** on all
  three platforms.
- `lumen-os` on ARM32 (neferu), x86 (taller), Windows and macOS → **a single protocol
  binary**, not four web servers to configure.
- The **3-7 byte** frame versus ~200-800 of HTTP headers matters on ARMv7 at 100 Mbps
  and on LoRa.

**One protocol, one binary, three operating systems.** That is what HTTP does not give
you.

---

## What would have to be done (with what already exists)

### Phase 0 — decide the canonical format (today, no code)

**Three lineages, one must win.** I propose: **`frame.rs` (LEN:Hyb128 + dictionary)**.

Reason: it is in Rust (the MVM), it has a Python equivalent (`lumen_server.py`), minimal
overhead, and `DICT_SYNC`/`SCHEMA_PATCH` are already foreseen. The one in
`lumen_transport.py` (zlib + `LUM\x01`) is the one to migrate, because its own code calls
it "legacy".

**Action:** fix `docs/protocol/lumen-universal-protocol-strategy.md`, which today
documents the secondary lineage.

### Phase 1 — MCP bridge over LUMEN-QUIC

Replaces my previous proposal (HTTP endpoint):

| piece | what |
|---|---|
| `pdb`/`thinking` expose MCP over **LUMEN frame over QUIC** | reuse `lumen_server.py` (already has the frame) + `quic.rs` |
| The MVM uses `$DEVICE("mcp:call")` **over QUIC** instead of `mcp_http_request` | add `type="quic"` branch in the `^SYS("MCP",…)` registry |

The registry `^SYS("MCP",server,"type")` **already accepts a type** (`"http"` by
default). The extension is natural: `type = "quic"` or `"lumen"`.

### Phase 2 — HTTP fallback

Where QUIC does not pass (CF Workers, proxies), **the same LUMEN frame over HTTP/2**.
The frame is transport-agnostic: the design already allows that.

---

## What this changes from the previous proposal

| Before (my proposal) | Now |
|---|---|
| "HTTP JSON-RPC endpoint in pdb/thinking" | **LUMEN frame over QUIC**; HTTP only fallback |
| "half an hour of configuration" | still the bottleneck, but now **uses `quic.rs`** |
| JSON on the wire | **binary with dictionary and zlib/dict** |
| 4 web servers to maintain | **1 Rust binary** on the 3 platforms |

---

## Real measurement (this machine, 2026-10-19)

With the repo's code, canonical frame + `compress_value` (dictionary):

| payload | JSON | **HTTP+JSON** | **LUMEN** | saving vs HTTP |
|---|---|---|---|---|
| 1 `pdb_get` call (123 B) | 123 B | **244 B** | **61 B** | **−75 %** |
| 5 items (570 B) | 570 B | **667 B** | **392 B** | **−41 %** |
| 50 items (5.3 KB) | 5,330 B | **5,428 B** | **3,717 B** | **−32 %** |
| 500 items (53 KB) | 53,830 B | **53,929 B** | **37,858 B** | **−30 %** |

**Two findings:**

1. **The LUMEN frame overhead is 4 bytes** (confirmed: `Hyb128(4) + type + flags`). HTTP
   headers are **121 bytes**. On small calls — which are the majority — the frame saves
   **75 %**.
2. **Compression delivers 30-50 %**, and **more on small payloads** (where the static
   dictionary shines) than on large ones (where JSON already repeats and the dictionary
   does not gain as much).

> **Measured conclusion:** LUMEN over QUIC is not a theoretical optimisation. In the
> dominant case (small tool call) it is **4× smaller** than HTTP+JSON.

---

## Real risks (not adorned)

| risk | why it matters | mitigation |
|---|---|---|
| **`quic.rs` warns that the client does NOT verify certificates** | its own doc: *"suitable ONLY for local development"* | demand `rustls::ClientConfig` before production between nodes |
| UDP blocked on corporate/hotel networks | QUIC does not pass | mandatory HTTP/2 fallback from day 1 |
| Three lineages → if not decided, four consolidate | it happened once already | Phase 0 **before** writing anything |
| `lumen_session_contract` and other skills document the current state | they may become obsolete | update after Phase 0 |
| The canonical format has no magic → no versioning | an old peer is not detected | propose `PROBE`/`PROBE_ACK` (`_build_probe_response` already exists) |

---

## Decision I need

1. **Is `frame.rs` the canonical format?** My recommendation: yes. If you say yes,
   `lumen_transport.py` has to be migrated and the strategy doc corrected.
2. **QUIC as the main transport between nodes** and HTTP only as fallback? It is what the
   code already supports.
3. **Does the MVM speak MCP over QUIC** (`^SYS("MCP",…,"type")="quic"`) or do we keep
   expecting HTTP?
4. **The measurement is already done** (table above). What is missing is your decision on
   the canonical format.

**None of this document is implemented.** Phase 0 requires no code, only deciding.
