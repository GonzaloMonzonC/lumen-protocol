# Documentation subcategories

> **2026-12-30.** The navigation groups of the site. Only the four large folders
> are grouped (`protocol`, `operations`, `architecture`, `research`); `adr`,
> `security`, `history` and `papers` stay flat — a classification nobody needs
> is one more thing to maintain and to get wrong.

This file is **the single source of truth**: `tools/site_gen.py` reads it and
falls back to a flat nav when the file is missing or a folder has no rules.

## How it works

```
[protocol]
Replication = ddp-*, digest-*, hecho-*, merkle-*, ledger, tipado-*, cota-*, cableado-*, cierre-*, particion-*, reconvergencia-*, flota-*
Devices     = device*, devices-*
Transport   = *transporte*, ddp_llm_access, ddp-quic-e2e
Studies     = revision-*, lumen-universal-*, nodo-real-*
```

- `[carpeta]` opens a folder. The `=` lines below it are its groups.
- Each line is `Label = pattern, pattern, ...`; patterns are **fnmatch** on the
  file name without `.md`, in lower case.
- **First match wins.** Order the lines from most specific to most general.
- Anything matching none lands in **"Other"** — that is the alarm that this file
  is out of date. Never add a catch-all pattern.
- The `README` of each folder is shown **above the groups** as the folder index
  and is never classified (the generator takes it out before matching).
- The `_ES` pair is filtered by language afterwards, so labels are written once.

## Rules for keeping it honest

1. A new document that matches no group shows up in "Other". Fix the rules the
   same day.
2. Labels are short (one or two words) and say what the reader would call it.
3. No group for fewer than three documents: two links fit in "Other".
4. Same rules for both languages: patterns match the *base* name, so
   `ddp-*` catches the EN and the `_ES` doc made from it.

## Groups

### protocol — 30 docs

| group | what goes there |
|---|---|
| Replication | DDP, signed facts, digests, Merkle proofs, split-brain, epoch quota, fleet |
| Devices | the `$DEVICE` catalogue and how to document one |
| Transport | QUIC between nodes, LLM access, transport proposals |
| Studies | reviews, strategy, end-to-end verification |

### operations — 22 docs

| group | what goes there |
|---|---|
| Benchmarks | measured cost of verification, batch vs index, RAM, QUIC, NAS measurements |
| Durability | sync / nosync / batch, durability in the profile, mapsize |
| Deployment | the Asus node, the node gateway, the vm-api guide |
| Bugs | closed bugs with their root cause |
| Build | wasm and `.so` builds |

### architecture — 22 docs

| group | what goes there |
|---|---|
| The engine | M-Light, WASM/JS, extensibility, the GPU device, the M-Agent spec |
| PDB | PDB primer, PDB-first, PDB↔M-Light evolution |
| RAG | RAG in M-Light, native RAG, embeddings, performance |
| Overview | what LUMEN is, the cognitive OS, the layers, the FAQ, the voice demo |

### research — 21 docs

| group | what goes there |
|---|---|
| DDP studies | scenarios, papers, A-vs-B prototypes, fleet simulation |
| Proposals | P0-1, P0-2, extensions in C, libraries, the web brief |
| Studies | kanban, SaaS bridge, democratisation, stress tests, benchmarks |
| Status | what is really built, by claim |

## The file

```
[protocol]
Replication = ddp-*, digest-*, hecho-*, merkle-*, ledger, tipado-*, cota-*, cableado-*, cierre-*, particion-*, reconvergencia-*, flota-*
Devices     = device*, devices-*
Transport   = *transporte*, ddp_llm_access, ddp-quic-e2e
Studies     = revision-*, lumen-universal-*, nodo-real-*

[operations]
Benchmarks  = coste-verificacion-*, verificacion-por-lotes-*, ram-hub-*, quic-servidor-*, nas-lote-*, coste-*
Durability  = ddp-durabilidad-*, ddp-sync-*, mapsize-*, pump-estado
Deployment  = asus-llm-*, procedimiento-nodo-asus, nodos-experto-*, guia_vm_api, lumen-ws-dashboard, lumen_thinking_usage
Bugs        = bug-*
Build       = build-*

[architecture]
Engine      = m-light*, m-light-wasm-js, extensibilidad-mvm, device-gpu-*, spec-m-agent, roadmap_mlight, map-full-diagnostico
PDB         = pdb_primer, pdb-first-*, plan_evolucion, propuesta-mvm-host-agentico
RAG         = rag-*, m-light-rag
Overview    = que-es-lumen, cognitive_os, arquitectura-*, faq-evaluadores, demo-de-voz, agent_use_cases

[research]
DDP studies = ddp-*, simulacion-*
Proposals   = propuesta-*, p0-*, diseno-*, idea-extensiones-c, ideas-librerias-*, brief-web-oss, poll-sin-ambiguedad
Studies     = estudio-*, validacion-*, democratizacion-*, enterprise-*, benchmarks, token-efficient-*, estado-real-*
```
