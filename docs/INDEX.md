# LUMEN documentation

Welcome — this is the documentation of **LUMEN**: the protocol, the architecture, the operations and the research. If you are new, start with the [Quickstart](../QUICKSTART.md); for the product overview read the [README](../README.md); below is the map of every document.

*Status: 2026-12-04 · [Español](INDEX_ES.md)*

## Start here

| Document | Why it matters |
|---|---|
| [Quickstart](../QUICKSTART.md) / [Empezar aquí](../QUICKSTART_ES.md) | From zero to a local LUMEN stack |
| [Architecture](architecture/README.md) | Cognitive OS, PDB, MVM and the execution model |
| [M-Light in WASM/JS](architecture/M-LIGHT-WASM-JS.md) | The engine's JS/WASM API in the browser (what `lumen-wasm` uses) |
| [Gas: a process here is not an eternal process](architecture/GAS-WHAT-A-PROCESS-IS.md) | Why a job does not last for ever, how it is split into batches and why a process must observe itself |
| [Protocol & ledger](protocol/README.md) | Wire, DDP, signed facts and proofs |
| [Security](security/README.md) | Hybrid PQC, TLS and fleet identity |
| [Research](research/README.md) | Benchmarks, studies and papers |

## Map

| Folder | Scope | Docs |
|---|---|---|
| **[Architecture](architecture/README.md)** | The cognitive substrate: wire, PDB, MVM, specs, evolution, agent use cases and the voice demo. | 21 |
| **[Protocol & ledger](protocol/README.md)** | Transport, DDP replication, signed facts, Merkle proofs, split-brain and fleet behaviour. | 27 |
| **[Security](security/README.md)** | Post-quantum cryptography, TLS identities, fleet defences and platform-specific crypto findings. | 5 |
| **[Operations](operations/README.md)** | Running the engine: VM API, node procedures, NAS measurements, durability, builds and bug closures. | 21 |
| **[Research & benchmarks](research/README.md)** | Benchmarks, stress tests, studies, design proposals and the papers generated from the work. | 20 |
| **[Architecture decisions](adr/README.md)** | The ADRs that record irreversible design choices. | 3 |
| **[History](history/README.md)** | Session notes, old maps and superseded plans. Kept for traceability, not as current guidance. | 4 |
| **[Papers](research/papers/README.md)** | Paper artifacts (Markdown, HTML, DOCX and PDF) in one place. | 4 |

## Translations

See [TRANSLATIONS.md](TRANSLATIONS.md) for the current English/Spanish pairs and which
documents are still source-language only.

