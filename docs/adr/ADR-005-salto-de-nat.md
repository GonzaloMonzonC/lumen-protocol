# ADR-005 — Crossing NAT between nodes

**Status:** B **implemented and measured** · C partial · 2026-12-09/10
**Decides:** how two nodes that are behind different NATs talk to each other.

[Español](ADR-005-salto-de-nat_ES.md)

## Context

Today the fleet discovers itself by **UDP multicast** (`239.255.77.77:9444`) and talks over **HTTP/MCP**
against each peer's URL (`^SYS("MCP",par,"url")`). That works on a LAN and does not work outside it: the
announcement does not cross the router, and the peer's URL is a private IP.

The protocol, however, **already foresaw the case**: `secure.rs` defines X25519 end-to-end encryption
"designed to give confidentiality when the frame crosses a relay that terminates TLS". The relay was never
built.

House constraints: **simplicity** (every piece that does not exist is a piece that does not fail) and
**multiplying nodes without multiplying configuration**.

## Options

### A. NAT punching (STUN/ICE + hole punching)
The nodes discover public addresses through a STUN server and try to open a hole simultaneously.

- **In favour:** no relay, direct traffic, minimum latency.
- **Against:** **it fails on symmetric NAT and on CGNAT** — which is exactly what there is in mobile networks
  and in many installations. UDP, ICE, keepalives have to be implemented, and the 10-20 % of cases that do
  not connect have to be debugged. It is the most expensive path for the most fragile result.
- **Verdict:** no.

### B. Outgoing tunnel per node (Cloudflare Tunnel or another)
Each node opens an **outgoing** connection to a public endpoint and becomes published at a stable HTTPS URL.

- **In favour:** it works **always** (an outgoing connection is never blocked by a NAT), zero new protocol —
  `mcp:call` already speaks HTTP against a URL, so only the URL changes. A node can be revoked by closing its
  tunnel. A stranger cloning the repo understands it in a minute.
- **Against:** it depends on a third party (Cloudflare) or on a VPS; one more process per node; it does not
  scale to thousands of nodes for free.
- **Verdict:** **yes, as a first step.** It is the shortest way for two nodes to talk today, and it mortgages
  nothing.

### C. Lighthouse: registry + own relay
A public node (the **lighthouse**) where the others register by outgoing connection and through which the
frames are forwarded.

- **In favour:** no third-party dependency, it scales, and `secure.rs` already gives E2E over a relay that
  terminates TLS. The lighthouse does not see the content.
- **Against:** it has to be built (signed registry, forwarding, quotas, and what happens if the lighthouse
  falls).
- **Verdict:** **yes, as a second step**, when B falls short.

## Decision

**B now, C later. A never.**

1. **B — `public_url` in the announcement.** The node declares its public URL (by configuration), and the
   fleet registry uses it if it exists; if not, the LAN IP. The change is small and does not touch the
   protocol: it is one more field in the signed announcement.
2. **C — lighthouse.** A node with a public endpoint where the others register and refresh signed
   capabilities. The frames travel through it; with `secure.rs` wired, the lighthouse forwards without being
   able to read.
3. **`secure.rs` is wired** when building C, not before: today there is no relay to cross, and turning it on
   without a relay only adds a layer nobody uses.

## Consequences

- A node can be **in two places at once**: it announces itself on the LAN by multicast and at the lighthouse
  by outgoing. The fleet merges both sources and **deduplicates by key**, not by URL.
- `^FLOTA` is still the root of trust: a URL is only worth it if its capability comes signed by a known key.
  **A new URL is not a new node.**
- Revoking = removing the key from `^FLOTA`, not closing a port.
- The lighthouse **does not decide**: it forwards and says who is there. If it lies about who is there, the
  node's signature denounces it.

## What has to be measured before taking this as good

1. Two nodes on different NATs talk to each other over B: latency and whether the signed announcement arrives
   intact.
2. Tunnel down: how long the fleet takes to stop announcing it.
3. With C: how many hops the relay adds and what it costs in bandwidth.

---

## Real state (2026-12-10)

What is built and measured, so that this ADR does not age like the rest:

| Piece | Status | Measurement |
|---|---|---|
| `/health` publishes `clave_pub` and `public_url` | done | `{"nodo":"maat","clave_pub":"62fa…"}` — same key over LAN and over tunnel |
| `%PEER` registers a peer verifying its key | done | 4 paths tested: correct, false key, node outside `^FLOTA`, URL that does not resolve |
| Outgoing tunnel (B) | done | **asus on mobile network → neferu through public URL: 830 ms** |
| Lighthouse: `POST /flota/registro` and `GET /flota` | done | registration + listing with deduplication by name |
| `%FARO` (sign-up, reading, verification and registration) | **done and measured** | 2 entries: one registered, another rejected by key |
| `mcp:call` signed with fleet identity | **done and measured** | the client sent the node name empty; fixed. `pdb_censo` between nodes, without token |
| Frame relay (`secure.rs` wired) | not started | only needed if the lighthouse forwards data |
| **Mailbox with cursor** (`POST /relay`, `GET /relay?desde=N`) | **done and measured (2026-12-11)** · commit `1f2ae95` of `lumen-mvm` | 10/10 negative tests (anonymous 401, other's signature 401, replay 401, old `ts` 401, nonexistent destination 404 only if signed, non-hex envelope 400, a node **does not see** another's mail) **+ 5 of real delivery**: seshat collects maat's, maat does not see seshat's, thot receives its own, seshat still has 1 after sending to thot, `--desde` does not repeat |

### What practice corrected from the design

- **The lighthouse does not need to be trusted**, and that was confirmed: since each node publishes its key,
  the lighthouse can lie about who is there and `%PEER` denounces it.
- **Registering is not the same as being able to call.** The first real attempt returned
  `401 no autorizado`: `mcp:call` asked for a credential even though the peer was verified. Hence the
  signature piece.
- **`http:get` returns an envelope**, not the body: `{status,ok,body,truncated}` with the body escaped. A client
  that does not unwrap it reads the envelope as if it were the answer.
- **The anti-SSRF blocks `127.0.0.1`**, so the circuit cannot be tested locally: it has to be tested with a
  public URL or with an explicit exception.

### The mailbox with cursor (what was built, and why like this)

The data relay is not a proxy. A proxy demands an open connection between the two parties; the node that can
only go out does not have one. What was built is a **mailbox with cursor**:

```
emisor ──POST /relay (firmado)──▶ faro guarda (para, de, ts, sobre)
receptor ─GET /relay?desde=N (firmado)─▶ faro devuelve lo suyo desde N
```

Four decisions that are not obvious:

1. **The recipient of the reading is whoever signs.** `GET /relay` does not accept any node parameter. If it
   did, the signer could change it and read someone else's mail. There is no field where to ask for it, so
   the failure does not exist.
2. **The signature is checked before looking at `^FLOTA`.** The first attempt did it the other way round and
   an anonymous client could distinguish «nonexistent node» (404) from «bad signature» (401): a census of the
   fleet without credentials. Now identity first, world afterwards.
3. **The digest of the envelope is signed, not the envelope.** An envelope can weigh kilobytes; signing the
   whole hex forces building a huge string at both ends for the same result.
4. **It is not deleted on delivery.** If the response is lost along the way, the envelope would disappear
   without anyone having read it. It expires after 7 days.

The envelope is **opaque for the lighthouse**: hex of what the client already encrypted. Here `secure.rs` has
not been wired; the end-to-end encryption is ADR-007. As long as that does not exist, the relay transports
bytes and **does not promise confidentiality against the lighthouse**: it promises that there is no open
port, that the identity comes from the signature and that nobody collects another's mail.

### Date correction (2026-12-11)

The mailbox row said «done and measured (2026-12-10)» since the day before, and **it was not true**:
`git log -S RELAY-ENVIO --all` was empty, `/relay` returned 404 on the five live nodes and only the client
(`tools/relay.py`) and the tests existed. The `README` comment of `lumen-mvm` did recognise it («the
forwarding of frames through the lighthouse is not built»); the ADR and `09-relay.md` did not. It was built
on the 11th and measured against a live node.

And a warning about the measurement itself: the ten tests were **all negative**. A mailbox that delivered
nothing would also pass them. That is why the battery was extended with five of real delivery, which are the
ones that prove that the envelope arrives at the right mailbox and at no other. The five are in the message of
commit `1f2ae95`.

Another thing the implementation corrected: the relay's `seq` **cannot** be the same counter as `mcp:call`'s.
The client numbers with the clock in milliseconds; put into `MCPSEQ`, that value would leave the node unable
to execute remote routines forever. It goes in `RELAYSEQ`, separate.
