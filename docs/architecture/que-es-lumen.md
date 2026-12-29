# What is LUMEN

> Entry document. If someone asks "what is LUMEN?", the answer starts here, not
> at the wire format.

[Español](que-es-lumen_ES.md)

## In one sentence

**LUMEN is a deterministic execution engine with its own database and its own
protocol, that can run on a server, in a browser or on a machine from the 90s,
and that uses language models as writers, never as judges.**

## What is measured (and what is not)

Every figure with its context, because they are different things and mixing them
leads to error:

- **Engine in the browser (WASM):** one run **takes 11 ms** with a fresh instance.
- **RAG search in a node:** one query **takes 5.5 ms with an index** and **1,548 ms
  without**: the index **is 283× faster**.
- Fleet: replication with signed facts, verified end to end.
- **Not measured**: end-to-end latency with large models, nor cost per token in
  production. Whoever claims it without figures is not measuring it.

## The four pieces

| piece | what it is | where it lives |
|---|---|---|
| **M-Light (MVM)** | the M language interpreter: the routine decides | native Rust, WASM in the browser |
| **PDB** | hierarchical database with MUMPS inheritance (`^GLOBAL(sub,sub)`) | SQLite, LMDB or in memory |
| **Protocol** | own binary frame (`LUM\x01` + length + compression) | between nodes and towards MCP |
| **DDP** | replication between nodes with **signed facts** and recomputable digests | fleet |

On top of that: **MCP** to talk to agents, and an **OpenAI-compatible gateway** so
that an LLM can use the engine as memory.

## What it is NOT

- **It is not an agent framework.** An agent, here, is a row in the database: its
  configuration, its memory and its rules are data, not orchestration code.
- **It is not an LLM.** It does not generate text: it runs rules and, when writing
  is needed, **yields the turn** to a model and carries on.
- **It is not a vector database.** It has RAG (BM25 and inverted indexes) because
  the engine needs it, not because it is its product.
- **It is not a closed product.** The engine is MIT; the nodes, the sites and the
  demos can be set up locally.

## Why deterministic

The decision cannot depend on a model that is sometimes right. In LUMEN:

1. **The rule decides** (in M, in the engine). It is reproducible and can be signed.
2. **The model writes** from what the rule gives it.
3. **If the model falls or there is no network, the rule keeps working** and it says
   what it has found, without making things up.

That is what allows a verifiable digest: two replicas that executed the same thing
produce the same fingerprint, and if not, it is detected.

## Where to start

| if you want… | start at |
|---|---|
| to understand the execution model | [Cognitive OS](COGNITIVE_OS.md) |
| to see the protocol between nodes | [LUMEN DDP](../protocol/ddp-lumen-spec.md) |
| to run the engine in a browser | [LUMEN WASM](https://lumen-wasm.cadences.app) |
| to bring up a node | [VM API guide](../operations/guia_vm_api.md) |
| to see what is measured and what is not | [Real state per claim](../research/estado-real-por-afirmacion.md) |
