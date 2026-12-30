# LUMEN for the democratisation of AI
## Fit comparison · Lumen@Home (SETI-style volunteering) · P2P by radio

*2026-09-17 — Gonzalo Monzón + Hermes. Status: analysis and proposed architecture (not implemented).*

[Español](DEMOCRATIZACION-LUMEN-HOME-RADIO_ES.md)

---

## 1 · The baseline comparison: what is ALREADY REAL in a neferu-type node

Before dreaming, the honest picture. A node like **neferu** (NAS02, ARMv7, ~4 MB binary)
already does today, verified in production:

| Capability | Status | Why it matters for democratising |
|---|---|---|
| Single ~4 MB binary (ARMv7 musl) | ✅ live | Runs on cast-off NASes, Raspberry, routers. No Docker, no GPU, no K8s. |
| Embedded PDB + M routines (plain text) | ✅ | All the state and logic = readable, versionable, auditable files. |
| Free LLM with curated and self-updated chain ($0) | ✅ | The power of an assistant without a card or a subscription: consorted free-tier + daily curator. |
| Isolation by construction (config absent, fail-closed) | ✅ | Security without walls: what is not configured does not exist. |
| HTTP bridges + tunnel (without opening ports) | ✅ | Publishable from a home network with one URL. |
| Native cron + supervised runners + signed work-reports | ✅ | A node that works alone, has an opinion and lets itself be watched. |
| Native devices: SSH (fail-closed), HTTP, `llm:call`, RAG | ✅ | The AI is ONE more device: replaceable, testable, profileable. |
| 5 staggered validation sources (today) | ✅ | The quality of the free chain is maintained as a team, not in a datacentre. |
| Macaroons (granular auth per capability) | 🟡 exists (31/31 tests) | Delegable permissions without central accounts. Layer 2 pending deployment. |
| DDP (node↔node transport) | 🟡/✅ | In the private one; off by design in the public one. |

**Thesis of the comparison:** democratising AI is not "more GPUs for everyone".
It is **small, cheap, autonomous and connectable nodes** — and this architecture already has
half of it built (isolation, free chain, work-units, signatures). What is missing is not
power: it is **network**.

---

## 2 · "A thousand things": fit map by use case

| Use case | Already supported | Missing | Difficulty |
|---|---|---|---|
| Living library / city of books (neferu) | ✅ 48 voices, 1,275 phrases, console | — | done |
| Public cultural console (voice, quotes, free) | ✅ | micro STT | low |
| Tutor with local corpus (RAG per book) | ✅/🟡 | school interfaces | low |
| Agent for a municipality/NGO (reports, cron, mail) | 🟡 | templates + pilot | medium |
| Citizen science node (validate models, curate corpus) | ✅ base protocol | generalise work-units | low |
| **Lumen@Home** (voluntary network, SETI style) | 🟡 primitives ready | spec + onboarding | medium |
| Community radio / off-grid messaging | 🟡 | radio bridge + local model | medium |
| Rural school: 1 NAS + local WiFi = AI classroom | 🟡 | "all-in-one" image | medium |
| Sensors / agri (alerts, weather, pests) | ⚪ | serial/MQTT devices | medium |
| Free TTS voice server for collectives | ✅ edge | deployment | low |
| Resilient cultural archive (books, voices, PDB) | ✅ | external mirrors | low |

Pattern: **what brings sovereignty already works; what is missing is interconnection and
packaging.**

---

## 3 · Lumen@Home — a SETI@home for our network

### What SETI@home learned (1999–2020, 5.2 M volunteers, 12,000 M detections)

- **Small** work units + **invisible** client + **visible** credits = millions of PCs
  donating cycles.
- BOINC is still alive (~30 projects): the model is solid if the cost of participating ≈ 0.
- Key lesson: **the community is worth more than the computation**. Belonging > hardware.

### Our version is born from something that ALREADY works

The `%ME` of neferu and A **are real work units**: they ask for work, run with a gas limit,
sign the result and upload it to a central registry. Today 5 sources do it (curator,
research, 2 nodes, local, poli). Lumen@Home = **opening that same circuit to volunteers**.

### Design (reusing what is built)

1. **Work unit** `^WORK(id)`: `{tipo, fuente_M, gas, deadline, hash}` signed by the network.
   Initial types: validate models (already), mine quotes/VOCES of corpus, index RAG, M
   regression tests, read and verify websites (`%WB`/`%WR`), translate, summarise.
2. **Volunteer client**: `mvm-nas --volunteer <url>` — 1 binary, 1 line, idle-priority.
   Asks for work → runs it (gas-limit + isolation) → signs (HMAC/macaroon) → uploads.
3. **Validation**: quorum (2-of-3) for verifiable works; simple reputation per node.
   Macaroons already exist: permission per *type of work* without central accounts.
4. **Credits**: counter per node (simple ledger, no blockchain) — seeing one's own
   contribution moves.
5. **Registry**: `cadences.app` already has that role (KV + API + feed). No need to invent
   it.

### Natural pilot tasks (in order of ease)

- T1: validate the free chain from 100 different nodes = 100 time zones/regions (already
  tested with 5).
- T2: mine voices/quotes from the 12 books with quorum (the miner already exists:
  `build_voces_rag.py`).
- T3: PDB mirrors between nodes (archive resilience).

---

## 4 · P2P by radio — is it possible? Yes, in layers (and LUMEN fits naturally)

### Physical reality (no smoke)

| Technology | Bandwidth | Range | Notes |
|---|---|---|---|
| LoRa / Meshtastic (ISM 868/915) | ~0.2–20 kbps depending on preset (LongFast ≈ 1 kbps useful) | km per hop, mesh | duty-cycle (~1% in EU868), unlicensed |
| Reticulum (RNS) over LoRa/packet/HF/WiFi | that of the medium | that of the medium | **e2e encrypted stack, "unstoppable networks"**; `rnx`/`rncp` move files over radio |
| Packet radio VHF / APRS | 1.2–9.6 kbps | tens of km | classic, requires ham license for power |
| HF (Winlink, JS8Call) | ~a few kbps | hundreds/thousands km | ionospheric propagation |
| WiFi AREDN (ham) | Mbps | km | fixed links |

### The key observation

**LUMEN's data is the IDEAL case for radio**: M routines are bytes of text, the work units
and results are JSON of KB, the signatures are bytes. **The whole coordination layer —
work, results, reputation, model chain — FITS in a 1 kbps channel.**

What does NOT travel by radio: models and large contents. They stay local, synchronised
opportunistically over WiFi when there is any. And here is the piece that closes the
circle:

### The 100% autonomous node = LOCAL model + radio

Adding a `local` provider to the `llm:call` device (Ollama/llama.cpp on the NAS itself,
already supported in the device's design) turns each node self-sufficient: **it receives
work by radio, computes with its local model (no internet), returns the result by radio.**
There the cloud stops being necessary — not for ideology: for physics.

### 3-level architecture

```
L0 · RADIO      Reticulum (recomendado) o Meshtastic como transporte
                 (serial↔nododel puente, o UDP si hay IP)
L1 · PUENTE     device "radio:" en el nodo (serial / RNS socket)
                 ↔ PDB / HTTP interno   [mismo patrón que ssh/http/llm]
L2 · LUMEN      work units, DDP, firmas, macaroons  (lo de hoy)
```

### Hardware per node

Existing NAS/Pi + **LoRa module €20–40** (SX1262) or T-Beam/Heltec for mobile nodes.
Unlicensed in ISM bands (with duty-cycle); ham only if HF/power is wanted.
Solar repeaters for ridges — the pattern of real community networks.

### Proposed milestones

1. `device radio` in mvm-nas (serial → Meshtastic local API): **1–2 afternoons**.
2. Reticulum bridge (`rncp` for payloads) and neferu ↔ neighbour node test: **2–3
   afternoons**.
3. End-to-end demo: neferu emits a work unit by LoRa → neighbour node runs it (local model)
   → signed result back: **the first `%ME` by radio in history** 🎯.
4. Lumen@Home over radio with (solar) relays: the network that survives the cloud.

### Honest limits

Bandwidth (KB/s), latency (store-and-forward), duty-cycle, energy (solar in repeaters), and
that heavy content will still need a comfortable socket from time to time.

---

## 5 · Closing: why all this fits

- Centralised AI needs datacentres. **This architecture needs a NAS and a €20 radio.**
- The hard part is already done and verified: isolation, self-healed free chain, work-units,
  signatures, registry, resilient cron, 5 validation sources.
- What is missing is **network and packaging** — and both are built in layers, without
  betting anything: every milestone is useful on its own (the local provider is worth it
  even without radio; the radio is worth it even without volunteers; the volunteers are
  worth it even without radio).

> **SETI@home looked for signals from others. Lumen@Home distributes intelligence among us.**
> And by radio, if need be. 📡

---

*References: Reticulum (markqvist/Reticulum, reticulum.network) · Meshtastic presets ·
SETI@home/BOINC (Berkeley; 5.2 M volunteers; hibernation 2020) · own architecture:
mvm-nas, nas_bridge, `%ME`/`%ML`, cadences.app (registry), ProjectOS AI Gateway.*
