# Frequently asked questions from someone evaluating LUMEN

> It exists because a bench of 25 real profiles asked the questions the
> documentation did not answer. **The titles are written as people ask them** (not
> as I would write them), because otherwise the search does not find them. What is
> not measured is said to be so.

[Español](faq-evaluadores_ES.md)

## How much does it cost me per month? Is there a price per user?

**Zero.** The software is MIT: no subscription, no price per token, no price per
user. The cost is the machine it runs on (a small machine is enough: the engine is
a ~4 MB library and the `lumen-mvm` node ~16 MB; the database is one file). If you
connect an external model for writing, that is paid separately; without network,
the engine decides all the same.

## Is this real open source or open core?

**Real open source: MIT licence.** There is no paid version with hidden features
and no "pro" modules. You can use it, change it and sell it keeping the copyright
notice.

## Do you have any paper or public benchmark?

Yes, **published measurements** with date and machine: benchmarks, real state per
claim and replication studies. **There is no peer-reviewed journal article**, and
that is not going to be claimed otherwise.

## Who is behind it and since when?

Maintained by **Gonzalo Monzón** (Cadences Lab), with our own agents taking part in
the development. The commit history of the public repository is the reliable
answer to "since when".

## Do my data ever leave my network?

**Only if you configure it.** The engine does not call home. The two possible exits
are optional: the writing model (if you connect it) and replication to another node
(if you enable it). Without that, everything stays on your machine.

## Is this safe for patient data? Does it comply with GDPR?

The data live in **your** file and the engine does not send them anywhere by itself;
replication between nodes is signed. What there is **not** is a compliance report or
a processor figure: that is contracted separately.

## How do I back it up?

Copying the database file **is** the backup: all the state is there. Replicating to
another node is a second live copy. There is a one-way copy (push) that uploads
index and metadata, never the full content.

## How much latency does the decision have? How long does it take to answer?

- **Engine decision in the browser: 11 ms** per run (fresh instance).
- **Search in a node's RAG: 5.5 ms with an index** (1,548 ms without).
- **Full answer with a model: 1–2 s** on average with the free chain. That wait is
  put there by the model, not the engine.

## How long does it take to deploy for a client?

**There is no honest figure**: it depends on what has to be connected. The minimum
is understanding the execution model and the M routines. Any number of days that
does not come from a real deployment is decoration.

## What do I need to know to maintain it?

Read the M routines, look at the node's `%DOCTOR` and be clear that **decisions are
data**: they are changed in the database, not by recompiling orchestration.

## Is it ready for production?

It depends on what for. **Measured and working:** deterministic engine, PDB, RAG,
replication between nodes, an OpenAI-compatible gateway, MCP and the browser demo.
**Not measured or incomplete:** load with large models in production, automatic high
availability and commercial support.

## Can it go inside an app, a website or a robot?

Yes, in three ways: **wasm** in the browser or in Node, **binary** on the device, or
talking to the node over HTTP/MCP. In a robot the decision is local: if it loses the
cloud, it keeps deciding.

## Can I fork it and sell it?

Yes. MIT allows it, keeping the copyright notice. There is no clause preventing it
and no obligation to publish your changes.

## How does a node authenticate? What encryption do you use?

A node is identified with a **public/private key (Ed25519)** and messages between
nodes are signed: the identity is not a user and password, it is a key. The
transport uses **QUIC with TLS 1.3** and there is a **hybrid post-quantum** layer
(ML-DSA) on the links. For machine-to-machine calls there is **HMAC-SHA256**. All of
that is in the Security section, with the detail of each piece.

## Does this withstand a replay attack?

Yes, there is **anti-replay**: each message carries a per-node sequence number
(`^MCPSEQ`) and a repeated message is discarded. It is implemented and tested; it is
not an intention.

## Have you audited the code?

There is **our own documented audit**: review of dependencies against real
vulnerabilities, audit of native code (`unsafe`, FFI) and protocol tests. What there
is **not** is a paid external audit. The difference matters and it is said here.

## How is it different from LangChain or other orchestrators?

It is not an orchestrator: **there is no graph of agents in code**. In LUMEN a
decision is a **row** in the database, and the engine executes it deterministically.
That means the same state gives the same decision, that it can be compared between
nodes with a digest, and that a separate orchestration runtime is not needed: the
engine **is** the runtime.

## Can I migrate what I have in Postgres?

**There is no Postgres importer** and saying so is the honest answer. What there is
is a hierarchical database (PDB) that can be loaded with batch data using import
tools, and a SQL layer. If your data model depends on complex SQL, this is not a
straight replacement.

## Does it work with Catalan or other languages?

The engine is **language-agnostic**: the routines and the database know nothing
about languages. The documentation is in Spanish and English, and the demo searches
in Spanish. A Catalan corpus works the same if indexed; what there is not is
translated documentation.

## Is it useful to manage my shop's orders?

As a decision engine, yes: orders, stock and rules fit in the database and the
engine executes them without the cloud. What it is **not**: it is not an ERP with
invoicing screens. There are applications on top (ProjectOS/TPV) that are.

## How many documents can it index? Can I put 30,000?

**Tested with 31,971 documents** in a node (index on disk, search in 5.5 ms).
30,000 is not a size problem: it is the order of magnitude already measured. What
grows with the corpus is the index build time, not the query.

## What ports does it open and where does it call?

**It does not open ports outwards.** The exits are **outgoing** connections (HTTP
bridges and tunnels) and replication goes over QUIC. Locally, the node listens on
its HTTP/MCP port (default **8140**; changed with `--port`) and nothing else.
Without configuring a tunnel, nothing is exposed to the internet.

## Does it run on Windows? And on an old server?

**Yes to both.** It is developed on Windows and compiles for x86_64 and i686; the
engine is **~4 MB** (the `lumen-mvm` node, ~16 MB) and the database is a file, so a
modest server is enough. On ARM (armv7) it also compiles: it has been used on a NAS.

## How many users do you have?

**There is no public figure**, and it will not be invented. The project is in active
development with technical users; the metrics published are about performance, not
audience.

## Do you have decent documentation?

Yes, and it is **verifiable**: 148 published documents, with search, canonical map,
an English version of what matters and this very FAQ. Every technical claim links to
the document that supports it; what is not measured is said to be so.
