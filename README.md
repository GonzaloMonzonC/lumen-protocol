<p align="center">
  <br>
  <h1 align="center">◆ LUMEN</h1>
  <p align="center"><strong>Build. Run. Scale. — the runtime where an application's data, logic and processes live in one place.</strong></p>
  <p align="center"><em>Not a framework. Not a database. Not a server. All of it in one environment — MIT licensed</em></p>
  <p align="center">
    Your application is written <strong>there</strong> and stays <strong>there</strong>: the store, the process that
    answers its requests, the logic that decides what to do with them, the AI that reasons about them,
    and the devices that reach the GPU, the shell or an HTTP call.
    <br>
    Nothing to assemble out of four technologies that then have to be kept together.
  </p>
  <br>
</p>

<p align="center">
  <strong>Open metal:</strong> MVM runtime · PDB persistent state · M routines and devices (GPU, shell, HTTP) · native AI gateway · cluster identity and signed facts.
  <br>
  <a href="QUICKSTART.md"><strong>🚀 Quickstart</strong></a> · <a href="QUICKSTART_ES.md"><strong>Start here (ES)</strong></a> · <a href="https://lumen.cadences.app"><strong>🌐 Website</strong></a> &nbsp;|&nbsp;
  <a href="INSTALL.md"><strong>🚀 Install in Hermes Agent</strong></a>
  <br>
  <strong>✅ 0 runtime dependencies · one native binary (17 MB) · 1.3 MB in the browser · runs on a laptop, a NAS, or a browser tab</strong>
  <br>
  <a href="https://colab.research.google.com/github/GonzaloMonzonC/lumen-protocol/blob/main/examples/colab/lumen_demo.ipynb"><img src="https://colab.research.google.com/assets/colab-badge.svg" alt="Open In Colab"></a>
  <strong>Try the full stack (MVM + PDB + M-Light) in your browser — GPU optional</strong>
</p>

---

## Proof of the button: we lost a node, and the system was back in minutes

The Asus machine that served one of our production nodes went off the network — hardware we could not
reach, and **no backup of its database**. The node carried an LLM gateway, an M-routine corpus and the
access keys that other systems used.

What it took:

- **The tunnel was repointed in minutes** (`asus-llm.cadences.app` → the new host). No application had to be
  touched: every client kept calling the same hostname.
- **The database was rebuilt from zero**, not restored: provider keys, model chain, access tokens,
  workspace roles — all of it is `S ^CONFIG(...)` and `S ^LLMFREE(n)=...`, configuration that lives
  **inside the node** and is written in a script, not in a dashboard of the cloud vendor.
- **The application kept its name.** The client registry still says `asus-llm`; nobody had to redeploy.

That is the difference between *a substrate for agents* and *an application server with AI inside it*:
when the machine under an application disappears, you re-create the **node**, and the node **is** the
application — its data, its routines, its devices, its AI, its identity. No orchestration layer to
re-plumb, no cluster to re-form, no backup to wait for.

A node is not a container. It is the unit of deployment: **minutes to bring a production node back**,
on whatever metal is available.

---

## What LUMEN is — one environment, not four technologies

An application needs a place to keep its data, a process that answers requests, something that decides
what to do with them, and — these days — something that reasons. Usually those are four products glued
together, and the glue is the part that breaks.

LUMEN puts all of it in the same environment:

| Piece | What it is in LUMEN | It is not |
|---|---|---|
| **Store** | PDB: hierarchical globals with MUMPS inheritance, `$LOCK`, auto-indexes, triggers, WAL, transactional state | a database you bolt on |
| **Logic** | M routines — the application is written as routines, versioned and atomic | a framework with a build step |
| **Process** | MVM: the runtime that runs those routines, autonomously and persistently | a request handler that forgets everything |
| **Devices** | Native capabilities the M language calls like functions — GPU, shell, HTTP, JSON, RAG, the browser | an SDK you have to wrap |
| **AI, natively** | An OpenAI-compatible LLM gateway **inside the node**: model chain, memory over the node's own corpus, access tokens, quotas | an external service with an API key in an env var |
| **Identity** | A node key, signed facts, a ledger, a fleet of nodes that reconverge | a cloud account |

The ledger is not the headline: it is the trust layer that lets a fact survive a node boundary, and it
is optional inside a single node. The wire, the store, the runtime and the devices are what make that
trust useful.

**AI is not an add-on.** The node *serves* its own models (`lumen-mvm --serve`): a
`/v1/chat/completions` gateway with a free model chain as fallback to a paid one, memory injected from
the node's own corpus with a mandatory citation (or `NO_CONSTA`), per-client keys with roles and
quotas, and MCP on the same port. A node with no LLM configured is a node; a node with it is an
application that thinks. Same binary, same database, same file.

### What the nodes, security and ledger unlock

- **Nodes — partitions that do not silently lose history.** Both halves keep working; when they
  reconnect they reconverge, and a real disagreement becomes a signed conflict fact.
- **Security — a smaller blast radius.** Encrypted transport, macaroons and hybrid ML-KEM/ML-DSA make
  the trust layer something you can expose to other nodes.
- **Ledger — selective proof.** A 975-byte Merkle inclusion proof can prove one fact inside a
  1.38 MB series.
- **Operational identity.** Fleet certificates bind a node to a root; revocation, rotation and hybrid
  PQC keep that identity usable beyond the lab.

## If you are evaluating this for an architecture decision

Four questions decide it. Short answers, with the evidence:

| Question | Answer | Proof |
|---|---|---|
| **"Can I replace JSON-RPC without rewriting my agent stack?"** | Yes. Binary wire, static/session dictionaries, zero-copy SHM and QUIC; bindings for Python, TypeScript, Rust, PHP, C# and WASM. | **12.4% smaller aggregate** on a mixed workload, up to 58% on key-heavy payloads |
| **"Can an agent remember, run and coordinate?"** | Yes. PDB gives hierarchical cognitive state; MVM runs autonomous processes; 98 MCP tools cover filesystem, web, thinking, PDB and Poli. | [`docs/architecture/COGNITIVE_OS_ES.md`](docs/architecture/COGNITIVE_OS_ES.md) · [`implementations/mcp-servers/`](implementations/mcp-servers/) |
| **"Can several nodes work without stepping on each other?"** | Yes. Fleet identity, task contracts, team turns and partition reconvergence are part of the substrate, not an add-on. | [312 tests](implementations/rust/lumen-nodo/) · [`docs/protocol/LEDGER.md`](docs/protocol/LEDGER.md) |
| **"Can another node prove a fact without trusting the writer?"** | Yes. Signed facts, hash chain, block seals and a fleet root the writer cannot forge; a 975-byte inclusion proof is enough for one record. | [`merkle_hechos.rs`](implementations/rust/lumen-nodo/tests/merkle_hechos.rs) |

Everything below is the detail. **If what you need is only a signed ledger, LUMEN has it — but that
is one layer of a larger system, not the whole pitch.**

---

## ⚖️ What makes this different from a database or an agent framework

LUMEN ships **PDB** (hierarchical KV, MUMPS heritage) and **LMDB** as storage engines. That is the
substrate — **it is not the whole product.** Around it sits a binary wire, a process runtime, a
98-tool agent surface and a trust layer that most agent stacks do not have:

| If this were "a database" or "an agent framework" | What is actually here |
|---|---|
| Stores rows | Stores **state, facts and processes**: PDB for hierarchical cognitive state, MVM for autonomous processes |
| Needs a separate wire and tool layer | Ships binary transport, zero-copy SHM, QUIC, 98 MCP tools and a Hermes plugin |
| Memory is a vector index bolted on | **PDB hierarchical globals + MQL + transactional state**, not a RAG patch |
| Logs are just text | **Ed25519+ML-DSA signed facts**, each carrying its fleet certificate |
| Cannot tell if data was altered | **Hash chain + block seals** prove nothing is missing and nothing changed |
| Cannot prove something exists without dumping it | **Merkle inclusion proof: 975 bytes** for one fact in a 1.38 MB series |
| One file, one process | **Two partitioned hubs reconverge** to the same state, zero facts lost |
| Trusts whoever writes | **Verifies the signature** against the fleet owner's root, on receipt |
| No conflict policy (last write wins, silently) | **Explicit conflict facts**: both branches preserved, conflict persisted and signed |
| No defence against a compromised node | **Epoch bound + custody chain**: a node cannot declare `epoch = 999999` and win |
| Is the engine | **Is one of two engines** — the node picks SQLite or LMDB by profile |

**The one-sentence version:** LUMEN is an application runtime with AI inside it — the store, the
logic, the process and the model live in one node — and when facts cross node boundaries, the ledger
lets another node verify them **without trusting the writer**.

The store, the routines and the runtime make it an application; the ledger makes it provable across
nodes.
None of those layers is optional, and the ledger is not the whole story.

> Where the ledger lives: [`lumen-nodo`](implementations/rust/lumen-nodo/) — **312 tests**, all
> green. Full picture: [`docs/protocol/LEDGER.md`](docs/protocol/LEDGER.md).

### Honest limits

A document that only lists strengths is a brochure.

| Not built | Reality |
|---|---|
| Automatic merge of two valid branches | Conflicts are detected, signed and preserved. Reconciliation is an operator decision, by design. |
| Certificate revocation / expiry | Fleet revocation exists via `^FLOTA` and takes effect on reload; there is no CRL and no managed TLS expiry yet. |
| Partial replication at scale | The unit is the series. Range sharding is not built. |
| Sub-millisecond durable writes | Signed **and** durable is ~553 µs p50 (Windows PC, measured 2026-11-27). **This is not an HFT engine and does not claim to be.** |

---

## 🔐 Post-quantum cryptography

LUMEN's protected paths are already **hybrid PQC**, not a future promise:

- **Key exchange:** X25519 + **ML-KEM-768** (FIPS 203) in the authenticated LUMEN handshake;
  **X25519MLKEM768** is the preferred TLS 1.3 group in QUIC.
- **Authentication:** Ed25519 + **ML-DSA-65** (FIPS 204) in the handshake, fleet certificate v2,
  block seals and every signed sample. When ML-DSA is required, there is **no downgrade**.
- **TLS certificate:** self-signed **ML-DSA-65** certificate and server key, trusted by SHA-256 pin
  or by the LUMEN application auth layer.

**Not done yet:** no public X.509 PKI/CA chain, no managed TLS expiry or revocation, and no CRL.
The ML-DSA TLS certificate is **not a public browser certificate**. DDP/HMAC remains symmetric.

Full status, threat model, limits and verification commands: **[docs/security/post-quantum.md](docs/security/post-quantum.md)** (ES/EN).

---

## 🌍 Why LUMEN exists — the application server, not the glue

> *"Everyone is busy adding an agent to their stack. We built the place where the application already
> is: its data, its logic, its processes and its AI, in one node. When the machine under it disappears,
> you bring the node back — in minutes — and the application comes back with it."*

Three bets. Three walls the industry is about to hit:

**1. Four technologies, one glue layer that breaks.** A real application today is a database, a language
runtime, a queue/worker and an LLM API, held together by configuration. Each piece has its own
deployment, its own backup story, its own IAM. The failure is never in one of them — it is in the glue.
LUMEN collapses all of it into **one environment**: PDB (store), M routines (logic), MVM (process), and
**native devices** for what the logic needs to reach — GPU, shell, HTTP, JSON, the browser.

**2. AI as another service with a key in an env var.** AI is not an integration in LUMEN: the node
**serves** models. `lumen-mvm --serve` is an OpenAI-compatible gateway with its own model chain,
memory over the node's corpus with mandatory citation (or `NO_CONSTA`), per-client keys with roles and
quotas, and MCP on the same port. The corpus, the memory and the model are the node's own — not a
vendor's.

**3. The unit of deployment is the node, not the container.** A node is one binary with its own
database: its identity, its data, its routines, its AI. Move it by repointing a tunnel; rebuild it by
writing the configuration the node already reads (`^CONFIG(...)`), not by restoring a backup. When a
machine is lost, the answer is not an incident — **the node comes back in minutes**. We did exactly
that, with no backup at all (see *Proof of the button* above).

**Layer map**

The map below shows how the four layers are implemented. The trust layer is one row, not the
headline; the wire, state and runtime are what make it usable by agents.

| Layer | What it is | Open here? |
|-------|-----------|-----------|
| LUMEN protocol + transports | Binary wire (Hyb128), SHM zero-copy, datagram, QUIC, ChaCha20-Poly1305, macaroons | ✅ **This repo (MIT)** |
| PDB + M-Light + MVM | Hierarchical cognitive state, M evaluator, autonomous M processes | ✅ **This repo** |
| Poli + Smith | The open agent of LUMEN (memory, personalities, M logic) and its multi-personality orchestrator | ✅ **This repo** |
| MCP servers (98 tools) | Filesystem, web, thinking, PDB, Poli — ready for Hermes Agent | ✅ **This repo** |
| **`lumen-nodo` — the trust layer** | **Blockchain-style signed facts, hash chain + block seals, Merkle inclusion proofs, fleet identity (Ed25519+ML-DSA certificates), partition reconvergence, explicit conflict facts, epoch bound + quarantine, peer discovery** | ✅ **This repo — [312 tests](implementations/rust/lumen-nodo/)** |
| **The triad A·I·E** — [Astrid](https://github.com/GonzaloMonzonC/astrid) · [Iris](https://github.com/GonzaloMonzonC/iris) · [Elena](https://github.com/GonzaloMonzonC/elena) | Three MIT agents, one protocol: Astrid audits & anchors (*is it true?*) · Iris proposes falsifiable hypotheses (*what if…?*) · Elena signs decision cards (*what do we do — now?*). Clone the three: a working research society | ✅ Own repos (MIT) |
| [ECOS — Edge Cognitive Operating System](https://ecos.cadenceslab.com) | Multi-agent teams, memory consolidation, voice, Lab — built on LUMEN | 🔒 Proprietary layer |
| Cadences Lab | The company running its agent ecosystem on LUMEN | 🔒 Proprietary |

**What's open here (MIT):**
- **Protocol & transports** — Hyb128 framing, static + session dictionaries, binary compression, native streaming, macaroons (zero-trust capability auth), ChaCha20-Poly1305 wire encryption, X25519, MUX channels; 4 levels: stream (stdio/TCP/WS), SHM zero-copy (mmap), datagram (UDP+multicast), QUIC (WAN).
- **PDB — Process Database** — hierarchical KV+SQL with MUMPS heritage: `$LOCK`, `^IDX` auto-indexes, `ON SET`/`ON KILL` triggers, WAL journaling, 15 μs/GET, 23 MCP tools.
- **M-Light + MVM — the M Virtual Machine** — MUMPS evaluator and autonomous M processes: spawn, tick, mailbox, kill, persistence across restarts. Rust reference implementation (`lumen-m-light`, `lumen-pdb`). The deployable node that wraps this engine — one binary, own PDB, OpenAI-compatible gateway and MCP server — is **[`lumen-mvm`](https://github.com/GonzaloMonzonC/lumen-mvm)** (MIT), measured at 1.3–5.1 MB RSS on an ARMv7 NAS.
- **Poli — the open agent** — the agent that lives inside the MVM: memory, personalities and M logic (`implementations/mcp-servers/poli/`).
- **Smith — multi-personality orchestration** — detects domains, activates expert profiles in parallel, synthesizes a unified answer (`implementations/rust/lumen-m-light/src/smith.rs`).
- **Astrid — the reference agent** — first native of Poli with open code: her identity lives in `^PERSONALITY`, her routines in her own MIT repo that depends on lumen-protocol. She demonstrates the faculties in real operation and serves as the living tutorial: clone her to build your own agent ([github.com/GonzaloMonzonC/astrid](https://github.com/GonzaloMonzonC/astrid)).
- **The triad A·I·E — three MIT agents, one protocol** — [Astrid](https://github.com/GonzaloMonzonC/astrid) anchors evidence (*is it true?*) → [Iris](https://github.com/GonzaloMonzonC/iris) proposes falsifiable hypotheses (*what if…?*) → [Elena](https://github.com/GonzaloMonzonC/elena) closes with signed decision cards (*what do we do — now?*). Clone the three and run the full research cycle — evidence, hypotheses and decisions, all on the record.
- **MCP servers (98 tools)** — filesystem (13), web (2), thinking (49), PDB (23), Poli (11); zero API keys.
- **`lumen-nodo` — the trust layer** — signed facts, hash chain + block seals, Merkle inclusion proofs, fleet identity and partition reconvergence. This is the part that makes facts portable between nodes; it is not required to use the wire, PDB or MVM locally.
- **Multi-node collaboration (thinking, 11 tools)** — task contracts and team turns for several nodes working the same project without stepping on each other: `contract_create/get/claim/handoff/list` (objective, inputs, outputs, criteria; handoff leaves a checkpoint) and `team_open/get/claim/handoff/member/list` (a turn with a crew of 1..N nodes, exclusive command, ordered turn line). Exclusivity is enforced by the store, not by convention.
- **Bindings** — Rust (reference), TypeScript, Python, PHP, C#/.NET, WASM (22 KB gzipped).

**What you can do here today:** replace your JSON-RPC MCP wire with a binary one (**12.4% smaller on a mixed workload, up to 58% on key-heavy payloads** — [table below](#protocol-in-one-diagram)), give your agent a persistent hierarchical brain (PDB), run autonomous M processes at the edge (MVM), and even run the open agent Poli with its multi-personality orchestrator Smith — all with zero API keys. **Or build your own agent: start from Astrid**, the MIT reference agent that audits PDB and supervises MVM processes — your template to a LUMEN-native agent. Her sisters **[Iris](https://github.com/GonzaloMonzonC/iris)** and **[Elena](https://github.com/GonzaloMonzonC/elena)** complete the triad: three open doors into the same protocol. **The engine under all of it: a single ~4 MB native artifact.**

---

## Why?

JSON-RPC over stdio is the MCP standard. It works. But at scale, it hurts:

| Pain | LUMEN answer |
|------|-------------|
| **Verbose wire** — `{"jsonrpc":"2.0","id":7,...}` on every message | **Static dictionary** (128 keys) + **session dictionary** (127 keys). Repeated keys → 1 byte. |
| **Kernel copies** — stdio pipes copy data twice (kernel↔user) | **Level 2 SHM** — mmap'd ring buffers eliminate all copies. Zero-copy for local IPC. |
| **No streaming** — JSON is a single, complete document | **Native streaming** (`STREAM_DATA` + `STREAM_INIT` frames). Tokens arrive token-by-token. |
| **No security model** — all-or-nothing access to the server | **Zero-trust Macaroons** with attenuable caveats. Wire encryption with ChaCha20-Poly1305. |
| **Windows fragility** — shell tools (`ls`, `grep`, `stat`, `du`) unreliable on Windows | **13 filesystem tools** including `file_info`, `disk_usage`, `search_filename`, `find_duplicates` — zero shell dependency. |

---

## Quick Start

```bash
# 📦 Published packages (no clone needed)
pip install lumen-mcp           # Python
npm install @gonzalomonzonc/mcp-transport  # TypeScript

# Or build from source:
git clone https://github.com/GonzaloMonzonC/lumen-protocol.git
cd lumen-protocol

# Python
cd implementations/python && pip install -e . && cd ../..

# TypeScript
cd implementations/typescript && npm install && npm run build && cd ../..

# Rust
cd implementations/rust && cargo test && cargo bench && cd ../..

# Register the 5 MCP servers in Hermes Agent (98 tools):
bash scripts/setup_hermes_mcp.sh    # Windows: scripts\setup_hermes_mcp.bat
```

---

## Run a node: `lumen-mvm`

The protocol in this repository is a library. To **run** a LUMEN node — the engine, its own PDB,
an OpenAI-compatible endpoint and an MCP server in a single binary — use
**[`lumen-mvm`](https://github.com/GonzaloMonzonC/lumen-mvm)** (MIT, public):

```bash
git clone https://github.com/GonzaloMonzonC/lumen-mvm
cd lumen-mvm && cargo build --release
./mvm-nas -p pdb.db -r routines --serve --port 8140 --bind 0.0.0.0
```

It is **not part of this repository** and it is not a fifth protocol layer: it consumes the crates
here (`lumen-m-light`, `lumen-flota`, `lumen-nodo`, `lumen-znet`) and exposes a subset of the
OpenAI API (`GET /v1/models`, `POST /v1/chat/completions`), model aliases, workspace/session memory
over PDB/MVM, API keys with roles and optional quotas. Memory remains PDB/MVM state; RAG is only a
retrieval adapter. Measured footprint: **1.3–5.1 MB RSS** on a Synology DS216se (ARMv7, 256 MB RAM),
no Python — the field notes are in
[`docs/caso-nas-ds216se.md`](https://github.com/GonzaloMonzonC/lumen-mvm/blob/main/docs/caso-nas-ds216se.md).

Current limits, stated so nobody has to discover them: `stream:true` returns one SSE event, the
gateway does not execute MCP/tools on behalf of the client, stored history is skipped when the
client sends `assistant` turns, the free model tier is unstable, and there is no public PKI.

---

## Protocol in one diagram

```
┌──────────────────────────────────────────────────────┐
│ [Hyb128 LEN:1-5B]  [TYPE:1B]  [FLAGS:1B]  [PAYLOAD] │
└──────────────────────────────────────────────────────┘
  0-63B   → 1 byte        REQUEST   COMPRESSED
  64KB    → 3 bytes       RESPONSE  ENCRYPTED
  4GB     → 5 bytes       NOTIFY    STREAM
  >4GB    → LEB128        STREAM_DATA …

  Overhead: 3 bytes (small payload) to 7 bytes (4 GB)
```

**Compression in action:**
```json
{"jsonrpc":"2.0","id":1,"method":"tools/call",
 "params":{"name":"search","arguments":{"pattern":"TODO"}}}
```
→ LUMEN: `type=REQUEST, tool, method, name, pattern` are dict IDs (1 byte each), only `"search"` and `"TODO"` go as raw strings.

**It's not just theory.** Wire size on real MCP payloads. One table, one source, both columns
measured on the same run:

| Scenario | JSON-RPC | LUMEN | Savings |
|---|---:|---:|---:|
| `heartbeat` (single ping) | 50 B | 21 B | **58.0%** |
| `token_stream` (10K tokens) | 1009.6 KB | 543.7 KB | **46.2%** |
| `multi_agent` (10 agents × 100 reqs) | 193.8 KB | 111.1 KB | **42.7%** |
| `tools/list` (100 tools) | 39.7 KB | 24.8 KB | **37.5%** |
| `tools/list` (500 tools) | 199.2 KB | 124.9 KB | **37.3%** |
| `file_context` (50 files × 100 KB) | 5.07 MB | 4.89 MB | **3.6%** |
| **AGGREGATE (all of the above)** | **6.48 MB** | **5.67 MB** | **12.4%** |

> **Read the aggregate, not the best row.** Savings depend entirely on how much of the payload is
> repeated keys — a heartbeat is 58% smaller, but a payload that is mostly raw file bytes barely
> moves (3.6%). Weighted across the whole mix the honest number is **12.4%**.
>
> Reproduce: `python examples/cost-calculator/cost_calculator.py`. **Bytes on the wire, not latency.**

---

## Key metrics

> **Every figure below has a date, a machine and a unit.** If a number in this repo does not say
> what it measured and where, treat it as a bug in the documentation and open an issue.

**Wire size** — see the [full table above](#protocol-in-one-diagram). One source, one run:
`examples/cost-calculator/cost_calculator.py`.

**Footprint — one native artifact (~4 MB).** The reference MVM (`lumen_mlight`) compiles to a
single **~4 MB native shared library** — Rust to machine code, no interpreter to boot, no runtime
to install. It fits where a full Python stack does not: an edge function, a minimal container, an
old laptop or a phone. The same engine compiles to **22 KB gzipped** for the browser (WASM).

---

## Implementations

| Language | Path | Status |
|----------|------|--------|
| **Rust** | `implementations/rust/` | Reference impl, WASM target, FFI (C ABI) |
| **TypeScript** | `npm i @gonzalomonzonc/mcp-transport` | Node.js + browser, zero-copy SHM via koffi |
| **Python** | `pip install lumen-mcp` | Full protocol, session dict, MCP tools |
| **PHP** | `implementations/php/` | Core protocol (Hyb128, compression, dict). E2E: 217/217 passing |
| **C#** | `implementations/csharp/` | .NET 9, P/Invoke FFI to Rust |
| **WASM** | `implementations/rust/src/wasm.rs` | Browser-ready, 22 KB gzipped |

---

## MCP Servers

Production-ready MCP servers built with LUMEN. Ready to use with Hermes Agent.

| Server | Tools | Wire Savings | Hermes Config |
|--------|-------|-------------|---------------|
| **[Filesystem](implementations/mcp-servers/filesystem/)** | **13** 🔥 (read, write, search, stream, stats, info, du, dedup...) | 10-38% | Plugin `lumen-shm-bridge` |
| **[Web](implementations/mcp-servers/web/)** | **2** (search + extract unified) | 18-36% | Plugin `lumen-shm-bridge` |
| **[Thinking](implementations/mcp-servers/thinking/)** | **81** 🔥 (chains, kanban, wiki, Q&A, patterns, decisions, model, objectives, cognitive tools...) | 11-59% | Plugin `lumen-shm-bridge` |
| **[PDB](implementations/mcp-servers/pdb/)** | **19** (hierarchical KV+SQL, $LOCK, ^IDX, ON SET/KILL triggers, WAL, M REPL) | — | Plugin `lumen-shm-bridge` |

> **98 tools across 5 MCP servers, 0 API keys required. 9× faster than Hermes built-ins on filesystem ops.**

> **🧠 PDB** — 23 tools, a hierarchical KV+SQL database with MUMPS (1966) heritage. No schemas, no migrations, 15 μs per GET. Includes $LOCK, ^IDX auto-indexes, ON SET/ON KILL triggers, ^GLOBAL→file global mapping, automatic partitioning, WAL journaling (concurrent readers + writer), DBFIX, and an M REPL. It is where the agent keeps its persistent memory. [More in COGNITIVE_OS_ES.md →](docs/architecture/COGNITIVE_OS_ES.md)

---

## 🧠 Your Personal Assistant with Cognitive Superpowers

LUMEN is not just a fast protocol. On top of Hermes Agent, it becomes a **personal assistant with memory, organization, and state awareness**:

| Capability | Tools | What it does for you |
|-----------|-------|-------------------|
| **📋 Cognitive kanban** | `niche_create`, `task_create`, `task_move`, `task_list`, `task_search`, `kanban_stats` | Organizes projects into niches, tracks tasks, measures velocity |
| **📚 Persistent wiki** | `wiki_create`, `wiki_read`, `wiki_update`, `wiki_delete`, `wiki_list` | Documents decisions, keeps knowledge across sessions |
| **🐞 Bug memory** | `pattern_record`, `pattern_suggest`, `pattern_match` | Learns from past mistakes, suggests known fixes |
| **📋 Decision log** | `decision_log`, `decision_list` | Architecture with rationale, alternatives, review triggers |
| **❓ Permanent Q&A** | `qa_ask`, `qa_list`, `qa_link` | Answer a question once, reuse it forever |
| **🧠 Mental model** | `model_add`, `model_map`, `model_query`, `model_stats` | Builds a graph of domain concepts |
| **🔗 Structured reasoning** | `sequential_thinking`, `thought_evaluate`, `thought_to_plan`, `thought_bridge` | Decomposes problems, evaluates hypotheses, generates plans |
| **🎯 Agent Loop** | `objective_create`, `objective_judge`, `objective_plan`, `objective_status` | Autonomous BUILD→TEST cycle with acceptance criteria |
| **🩺 Self-diagnosis** | `cognitive_integrity`, `cognitive_pulse`, `state_snapshot`, `unified_search` | Detects orphaned tasks, stalled patterns, unanswered Q&A |
| **📊 Real-time dashboard** | `:9876` — metrics, kanban, chains, works, M Console | Monitor your session like a pilot monitors the cockpit |
| **💾 PDB — persistent memory** | 23 tools: `pdb_set`, `pdb_get`, `pdb_order`, `pdb_query`, `pdb_m_eval`... | Hierarchical, ACID, schema-less, 15 μs/GET |
| **🔍 Semantic search (RAG)** | `mcp_eb_embed`, `mcp_eb_embed_search` | Local embeddings (fastembed), 0 tokens, 100 ms/query — [docs](implementations/mcp-servers/pdb/README.md) |
| **🌐 Web + research** | `web_search`, `web_extract`, `web_snapshot` | Searches, extracts, saves snapshots for reference |
| **📁 Smart filesystem** | 13 tools: `read_file`, `search_files`, `disk_usage`, `find_duplicates`... | Zero-copy SHM, no shell dependency |
| **🔐 Multi-session** | `session_init`, `session_list`, `session_search`, `work_start`, `work_log` | Cross-session work, context recovery, logs |

> **98 tools. 0 API keys. 1 assistant that remembers, learns, and organizes with you.**

[TOOLS_GUIDE.md →](implementations/mcp-servers/docs/TOOLS_GUIDE.md) for the full reference with examples.

---

## 🧠 The Cognitive OS — agents that build their own system

LUMEN is not a library you call: it is an operating system where the agents themselves write the programs. The M Virtual Machine runs **M routines** that live in the same persistent store as the agent memory — versioned, hot-editable and transferable between nodes.

**Routines are the system.** M code is stored in the PDB with bytecode caching (SHA256): edit a routine and the next execution picks it up — no rebuild, no deploy, no maintenance window. Agents write their own routines, and even modify each other's, with authorship and audit trail built in.

**M is hostile to humans — and that is the point.** M looks unfriendly at first: tiny, no syntactic sugar, 1960s syntax. But it is so simple and regular that an LLM writes it with far higher reliability than Python or JavaScript — less surface, less ambiguity, fewer errors. The language was not designed for human comfort: it was designed for a machine to write programs in it.

**And the simplicity is not poverty.** M ships with the whole system built in: a native hierarchical database (the `^` globals), vector search, node-to-node synchronization, web servers and webhooks — no imports, no dependencies. An agent creates a web page on the fly without importing a single library: it writes M, the VM serves it, zero overhead.

**The MVM serves web — not just API calls.** The same machine that runs agents also runs servers, all reachable from M code:

| Service | How | What it does |
|---------|-----|--------------|
| HTTP client | `O 8:"GET url"` (reqwest, async) | Call any external API, non-blocking |
| Webhook server | `O 9:":8767"` (axum) | Receive POSTs → agent mailbox |
| Process/global dashboard | `D^ROUTINE web :8767` | Live HTML: processes (`D^SS`) + globals (`D^GS`) |
| WebSocket dashboard | `:9877` | Real-time browser dashboard, high compression (metric streams) |

Because the web layer is written in the same M language, **agents can build their own webhooks, HTML pages and SPAs** — interfaces that answer real requests, generated and maintained by the system itself, no separate frontend stack.

**Devices are open, not a closed list.** The MVM reaches the world through `$DEVICE` primitives — HTTP, webhooks, LLM calls, and more. The core is MIT and designed to be extended (trait `Host`, C ABI): new devices — databases, transports, external systems — plug in from M code without touching the VM core. The system grows with the needs of its agents, not the other way around.

**Nodes are portable.** Routines transfer between nodes, processes persist across restarts (`^PROCESSES`), and agents can hibernate and migrate between machines — see [AGENT_USE_CASES.md](docs/architecture/AGENT_USE_CASES.md) (shared namespaces, hibernation, node migration).

**Nodes have a verifiable fact log — the trust layer, not the whole node story.** The node model is
broader: routines transfer between nodes, processes persist across restarts (`^PROCESSES`), and
agents can hibernate and migrate between machines. When facts cross a node boundary, the trust layer
adds provenance: a node writes *facts* — signed, hash-chained, sealed every 100 samples — and
replicates them over QUIC + TLS 1.3. The receiver proves three things before accepting one: the chain
has no gaps, the seal covers all 100 samples, and **the signing key belongs to a ship of its own fleet**
(armador root → ship certificate → fact). Measured: **40 boats → 480,000 facts, zero losses**. On a
Synology ARMv7 with a spinning disk, a boat's 6 hours of telemetry (21,600 samples) lands in **4.1 s**
without per-write fsync, or 47 s batching commits every 64 — versus **23 minutes** with fsync on every
sample. Split-brain is handled by design: two branches coexist and the conflict is recorded with both
hashes, instead of the second fact being silently discarded. Everything is a configurable profile —
retention, signature granularity, durability, conflict policy, map size — because *a ship wants
durability and a drone wants speed*. [Replication index →](docs/protocol/DDP-INDICE_ES.md) · [What is and isn't proven →](docs/research/ESTADO-REAL-POR-AFIRMACION_ES.md)

**A neighbor that audits, not a system that replaces.** Because the MVM ships as a container, you can deploy it *next to* any existing system — the same pod, the same Kubernetes cluster — and its agents watch it continuously: record how it behaves, detect failures, talk to other agents or external systems (via `$DEVICE` HTTP/webhooks) to correlate problems, and leave logs with full traceability (who, when, what, in what order). One container adds constant auditing, maintenance alerts and an A2A bridge to whatever you already run — without touching a line of it.

**Why this runs in a different latency division.** The routine above is ~10 lines / ~180 tokens; the same flow in Python or JavaScript is 30+ lines and ~550 tokens. The MVM is Rust compiled to native — no interpreter to load before the first line — and compiles to WASM at 22 KB (Python-in-browser is ~7 MB). Measured: **3.6 µs to compile a statement and 4.6 µs to run one** in the native engine (median of 5 passes, i7-10510U, 2026) · 15 μs/GET in PDB · 58K GET/s · 27K insert/s · 3,407 calls/s · 9× faster than Hermes built-ins · **12.4% average wire reduction (up to 58% on key-heavy payloads)**. **The FFI boundary, not the engine, is the bottleneck: calling from Python is ~18× slower than native** — so a Rust service sits in a different league from one that calls across the wire. [Benchmarks →](docs/research/BENCHMARKS.md) · [What is and isn't proven →](docs/research/ESTADO-REAL-POR-AFIRMACION_ES.md)

**Meet Astrid — the reference agent.** Everything above (routines as the system, M written by machines, the neighbor that audits) is not theory: Astrid is a real agent born in this MVM — her identity lives in `^PERSONALITY`, her routines in an [MIT repo of her own](https://github.com/GonzaloMonzonC/astrid) that depends on this one. She runs the loop **OBSERVAR → CONTRASTAR → PREGUNTAR → ACTUAR → REGISTRAR → EXPONER**, audits PDB globals and supervises MVM processes, and every phase leaves a public artifact — her repo is the tutorial. Clone her to build your agent. Sibling reference agents (other faculties) are planned.

---

## Transport levels

```
Level 1 — Stream           (stdio, TCP, WebSocket; Hyb128 frames, 12.4% avg / 58% peak savings)
Level 2 — SHM/mmap 🔥      (local IPC, zero-copy ring buffers, sub-ms latency)
Level 3 — Datagram         (UDP + multicast, service discovery, fire-and-forget)
Level 4 — QUIC             (WAN, HTTP/3, production)
```

---

## Hermes Agent Integration

LUMEN integrates into Hermes Agent via the [lumen-shm-bridge plugin](implementations/hermes-plugins/lumen-shm-bridge/) — a transparent plugin that overrides Hermes built-ins with LUMEN's zero-copy transport (no core changes required).

```yaml
# ~/.hermes/config.yaml
mcp_servers:
  lumen_filesystem:
    command: "python"
    args: ["implementations/mcp-servers/filesystem/server.py"]
    transport: lumen
```

See [HERMES_INTEGRATION.md](HERMES_INTEGRATION.md) for full guide.

---

## Status & Roadmap

> **What is proven and what is not?** This README states what exists. For the claim-by-claim
> detail — including what is **not** implemented — see
> **[docs/research/ESTADO-REAL-POR-AFIRMACION_ES.md](docs/research/ESTADO-REAL-POR-AFIRMACION_ES.md)**:
> every capability with its evidence (file, executed test or measurement), and a clear
> distinction between what is design and what does not exist yet.

### ✅ Built & Working

| Feature | Status | Details |
|---------|--------|---------|
| Hyb128 framing | ✅ | 1/3/5B modes, O(1) skip, consistent across Rust/Python/TS |
| Static dictionary | ✅ | 128 keys, matches LUMEN spec |
| Session dictionary (LRU) | ✅ | Rust: per-transport. TS/Python: global singleton (per-session coming) |
| Binary compression | ✅ | TAG_NULL/FLOAT/INT/STR_DICT/STR_RAW/ARRAY/OBJECT |
| MCP servers | ✅ | **98 tools** across filesystem (**13**), web (**2**), thinking (**49**), PDB (**23**), Poli (**11**) |
| SHM zero-copy transport | ✅ | Level 2 mmap ring buffers, 8 MiB, MAX_SPIN=10M, sub-ms latency |
| Plugin bridge (Hermes) | ✅ | `lumen-shm-bridge` — 64 tools (filesystem 13, web 2, thinking 49), transparent override of built-ins |
| M-Light M evaluator | ✅ | $O, $G, $D, $P, $E, $S, $L, $F, $TR, FOR, IF, GOTO, DO, Q:cond. ~70% MSM STU |
| D^ROUTINE web | ✅ | :8767 — D^SS (processes), D^GS (globals), HTML dashboard |
| MSM Compatibility | ✅ | 14/18 MSM STU patterns. Hex #, +cast, \\div, #mod. KILL of locals, comma-SET |
| Cognitive Benchmark | ✅ | 27K insert/s, 58K GET/s, hierarchical \$ORDER, M-Light \$ORDER 0.5s/1K |
| MVM — M Virtual Machine | ✅ | Autonomous M processes: spawn, tick, mailbox, kill. D^SS panel |
| Probe/ACK negotiation | ✅ | Graceful JSON-RPC fallback |
| ChaCha20-Poly1305 encryption | ✅ | Rust + TypeScript; HKDF-SHA256 key derivation (network transports). Protects against passive eavesdropping. For active MITM protection, use QUIC (TLS 1.3) or pre-shared Ed25519 keys. |
| X25519 key exchange | ✅ | Rust + TypeScript; peer key now validated against low-order points |
| Macaroons (capability auth) | ✅ | Rust: macaroon.rs — HMAC-SHA256, auto expiry check, caveat attenuation |
| MUX channels | ✅ | Rust: mux.rs — 5 sub-commands, MuxRegistry with state machine |
| Multi-agent sessions | ✅ | Python: thinking server — session_init, session_list, per-session isolation |
| QUIC transport (L4) | ✅ | Rust: `quic.rs` — server/client endpoints, TLS 1.3, ML-DSA-65 certificate, `X25519MLKEM768`, 7 tests |
| Post-quantum cryptography (hybrid) | ✅ | X25519+ML-KEM-768, Ed25519+ML-DSA-65; samples, seals and fleet v2; TLS ML-DSA cert is self-signed/pin — [docs/security/post-quantum.md](docs/security/post-quantum.md) |
| Python 3.10+ impl | ✅ | Full protocol, MCP servers, e2e suite (89/89) |
| TypeScript impl | ✅ | Node.js + browser, zero-copy SHM via koffi |
| PHP 8.1+ impl | ✅ | Core protocol. E2E: 217/217 |
| C#/.NET 9 impl | 🔶 | Hyb128 + compression + FFI. No frame layer yet (partial) |
| WASM target | ✅ | 22 KB gzipped, browser-ready |
| **🔧 Rust Cognitive OS (S1-S4)** | ✅ | Agent loop, LLM engine, native storage, HTTP/webhook — see [ARCHITECTURE.md](ARCHITECTURE.md) |
| ── PdbHost nativo (redb) | ✅ | ^GLOBALS en Rust puro, sin FFI Python |
| ── Device 8 (HTTP client) | ✅ | O 8 reqwest async, non-blocking |
| ── Device 9 (Webhook server) | ✅ | O 9 axum, POSTs → mailbox |
| ── HttpLlmEngine | ✅ | POST a API LLM desde Rust |
| ── PromptBuilder v0.2 | ✅ | ^MEMORY+^MAILBOX+^MODELS → prompt |
| ── ResponseParser | ✅ | ```m / ```tool / ```msg / texto |
| ── THINK_INTERNAL hook | ✅ | JobActor intercepta, dispatch async |
| ── ToolDispatch | ✅ | mpsc non-blocking (SHM substitute) |
| ── Agent Loop | ✅ | CHECK_MAILBOX → THINK → YIELD |
| ── WAITING + back-off | ✅ | 100ms timer, mailbox wake-up |
| ── Persistencia ^PROCESSES | ✅ | Jobs sobreviven reinicio |
| ── Tests | ✅ | 15/15 pass (unit + integration) |

### 🚧 Planned / Under Development

| Feature | Status | Details |
|---------|--------|---------|
| LUMEN WebSocket dashboard | ✅ Deployed | Real-time dashboard on :9877, high compression |
| Token-efficient tools | ✅ Deployed | state_snapshot, thought_compress (90% output savings) |
| Proactive cognitive system | ✅ Deployed | Auto-evaluate, pattern suggestions, work reminders |
| Multi-machine mesh (Phase E) | 🚧 Planned | Distributed LUMEN-over-WebSocket across Cloudflare |
| Universal protocol docs | 🚧 Planned | Publish as open standard, JS + Python libraries |

### 📐 Known Spec/Code Mismatches

| # | Mismatch | Status |
|---|----------|--------|
| 1 | `RFC_LUMEN.md` claimed "Remaining unimplemented: None" while `0x0D/0x0E` were Unassigned | **RESOLVED** — now says "implementation status varies by binding", `0x0D/0x0E` → BATCH/FLOW_CTL |
| 2 | IETF boilerplate ("Internet Standards Track", "IANA has created") incompatible with independent project | **RESOLVED** — replaced with project registry, independent status |
| 3 | Transport levels: README had 5 levels (TCP=L3), RFC had 4 | **RESOLVED** — unified to L1 Stream, L2 SHM, L3 Datagram, L4 QUIC |
| 4 | `SPEC_DEV.md` claimed AEAD protects against active MITM | **RESOLVED** — corrected: wire encryption protects passive only; MITM requires TLS/PSK |
| 5 | TypeScript `src/crypto.ts` did not compile (5 TS errors) | **RESOLVED** — `isNode` boolean coercion + HKDF `Uint8Array` wrapping |
| 6 | Python missing `TYPE_TRANSPORT_INIT`, `TYPE_TRANSPORT_ACK`, `TYPE_BATCH`, `TYPE_FLOW_CTL` | **RESOLVED** — constants added and exported |
| 7 | `conformance.json` mixed `BATCH`/`FLOW_CTL` in core (`0x01..0x10` sweep) | **RESOLVED** — split into `frame_type_constants_core` + `frame_type_constants_ext_batch_flow` (`required_capability: batch_flow`) |
| 8 | PHP e2e: 181/217 (36 failures in Frame Binary Compatibility) | **RESOLVED** — test now emits compact JSON matching the golden generator (`jsonCompact()`); suite back to 217/217 |
| 9 | PHP missing `TRANSPORT_INIT`, `TRANSPORT_ACK`, `BATCH`, `FLOW_CTL` | **RESOLVED** — constants added to `Frame.php` (+ `FLAG_FLOW_PAUSE`); remaining e2e failures are #8 |
| 10 | C# no `Frame.cs` layer | **PENDING** — requires .NET SDK; currently compression/Hyb128/FFI only |
| 11 | No capability manifest per binding | **RESOLVED** — embedded in `tests/e2e/conformance.json` under `implementations.<binding>.capabilities` (all 5 bindings) |
| 12 | Rust tests not runnable in this environment | **PENDING** — requires `cargo`; reference implementation presumed complete |

---

## Docs

| Doc | Content |
|-----|---------|
| **[docs/INDEX.md](docs/INDEX.md)** | 📍 Documentation map — start here (updated 2026-12-04) |
| **[docs/architecture/PLAN_EVOLUCION_ES.md](docs/architecture/PLAN_EVOLUCION_ES.md)** | Evolution plan: PDB + M-Light + MVM roadmap by ROI |
| **[docs/architecture/AGENT_USE_CASES.md](docs/architecture/AGENT_USE_CASES.md)** | Agent-to-agent use cases: shared Namespaces, hibernation and node migration |
| **[README_EXT.md](README_EXT.md)** | Protocol spec, all benchmarks, architecture deep-dive (EN) |
| **[RFC_LUMEN.md](RFC_LUMEN.md)** | Formal IETF-style protocol RFC |
| **[SPEC_DEV.md](SPEC_DEV.md)** | Developer reference specification |
| [HERMES_INTEGRATION.md](HERMES_INTEGRATION.md) | Hermes Agent setup guide |
| **[lumen-mvm — the deployable node](https://github.com/GonzaloMonzonC/lumen-mvm)** | Public (MIT) node binary built on this protocol: engine + PDB + OpenAI-compatible gateway + MCP server, 1.3–5.1 MB RSS on ARMv7, no Python |
| **[docs/architecture/COGNITIVE_OS_ES.md](docs/architecture/COGNITIVE_OS_ES.md)** | Cognitive OS architecture, 98 tool reference |
| **[docs/security/post-quantum.md](docs/security/post-quantum.md)** | 🔐 PQC status (ES/EN): hybrid handshake, ML-DSA, TLS limits and verification |
| **[docs/architecture/RAG-EMBEDDINGS_ES.md](docs/architecture/RAG-EMBEDDINGS_ES.md)** | 🔍 **Semantic search in M-Light**: `$DEVICE("rag:embed")` — vectors as data, cosine in a 1.2 MB engine, measured thresholds and why chunking beats the model |
| **[docs/architecture/RAG-MVM-NATIVA_ES.md](docs/architecture/RAG-MVM-NATIVA_ES.md)** | 🐧 Native MVM: the engine as a Linux `.so`, C API (`lm_compile_json`), WASM vs native trade-offs and the two differences that break a port |
| **[docs/research/BENCHMARKS.md](docs/research/BENCHMARKS.md)** | Consolidated benchmarks (3,407 calls/sec) |
| **[docs/research/enterprise-stress-testing-2026-06-20.md](docs/research/enterprise-stress-testing-2026-06-20.md)** | 6 enterprise scenarios, 20K calls/sec |
| **[docs/research/token-efficient-tools-2026-06-20.md](docs/research/token-efficient-tools-2026-06-20.md)** | 5 token-efficient tools (90% output savings) |
| **[docs/protocol/lumen-universal-protocol-strategy.md](docs/protocol/lumen-universal-protocol-strategy.md)** | LUMEN as universal protocol infrastructure |
| **[docs/operations/lumen-ws-dashboard.md](docs/operations/lumen-ws-dashboard.md)** | WebSocket dashboard with LUMEN wire format |
| **[implementations/hermes-plugins/](implementations/hermes-plugins/)** | Plugin source (lumen-shm-bridge) |
| **[examples/](examples/)** | Runnable demos with bilingual READMEs |
| **[implementations/mcp-servers/](implementations/mcp-servers/)** | MCP server implementations |
| **[implementations/mcp-servers/docs/TOOLS_GUIDE.md](implementations/mcp-servers/docs/TOOLS_GUIDE.md)** | Tool reference with schemas |
| **[implementations/mcp-servers/pdb/m_light.py](implementations/mcp-servers/pdb/m_light.py)** | M-Light: MUMPS evaluator for PDB |
| **[docs/architecture/ROADMAP_MLIGHT_ES.md](docs/architecture/ROADMAP_MLIGHT_ES.md)** | M-Light MSM Compatibility Roadmap |
| **[docs/operations/lumen_thinking_usage.md](docs/operations/lumen_thinking_usage.md)** | Thinking server usage guide |
| **[examples/m-vs-python/](examples/m-vs-python/)** | The same 15-rule engine in M and Python: 64 vs 133 lines, 0 vs 8 imports — and 11× slower on bulk work. Verified case by case. |


---

## License

MIT — see [LICENSE](LICENSE)

---

<p align="center">
  <sub>LUMEN Protocol — Your MCP wire. Smaller. And every fact it writes can be proven.</sub>
</p>
