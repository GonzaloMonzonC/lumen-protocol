# Brief — Redesign of lumen.cadences.app as the official OSS site of lumen-protocol

> Handover document. Prepared 2026-11-22 when closing the session.
> **No decisions have been taken.** It collects verified data, findings and options
> so that the next session decides with criterion, not to execute blindly.

[Español](BRIEF-web-oss_ES.md)

---

## 1. What Gonzalo asked for (literally)

> "We should revise the content of the main page of lumen.cadences.app.
> It is the website of the official lumen-protocol repo, and I would say it is not up
> to standard. Check the main README: it mentions AGENT_USE_CASES_ES.md and that doc
> should come out in English, I don't know if we have it. And then as the main page,
> what we have in lumen.cadences.app I don't like much. It would be good to leave it
> as a section... /agentes, /agentes/demo I don't know. But on the website of an OSS
> project like lumen-protocol we should... one has to really investigate, we should
> look at pages of similar repositories to see what they usually put on the web and
> then decide whether to just add content to what is there, or redo it. On the matter
> of chat with agents, since we have ecos.cadenceslab.com, it is not necessary."

Open questions he left:
1. Add to what is there, redo, or restructure?
2. What of LUMEN is released more (OSS) and what stays in ECOS (proprietary)?

---

## 2. Verified findings

### 2.1 The linked doc is in Spanish
`README.md` (in English, lines 246 and 364) points to
`docs/architecture/AGENT_USE_CASES_ES.md`, and that document **is in Spanish** (25 KB).

It is a real coherence failure: an English reader who clicks the link lands in another
language.

**Options:**
- Translate it to `docs/architecture/AGENT_USE_CASES.md` (en) and keep the Spanish as
  `CASOS_USO_AGENTES.es.md`.
- Translate it and leave only English (loses the Spanish-speaking reader).
- The same applies to the other ~44 docs in `docs/`, many in Spanish.

**To decide:** what is the project's reference language?
The README is in English, the docs mostly in Spanish. A policy has to be chosen and
applied, not leave the mixture.

### 2.2 The README has 396 lines and 14 sections
```
🌍 Why LUMEN exists — the three bets
Why?
Quick Start
Protocol in one diagram
Key metrics
Implementations
MCP Servers
🧠 Your Personal Assistant with Cognitive Superpowers
🧠 The Cognitive OS — agents that build their own system
Transport levels
Hermes Agent Integration
Status & Roadmap
Docs
License
```
It is a **complete** README, almost a product document. That is relevant:
the website should not repeat it, it should **summarise it and link it**.

### 2.3 Current state of the website (`lumen-site`, deployed at lumen.cadences.app)
- `/` — positioning "An agent is a row, not a class". Good thesis,
  but it is a **product landing**, not an OSS project site.
- `/demo/` — 20 agents in the browser (WASM). Works.
- `/console/` — MVM operation panel. Works.

Underlying problem: **the site sells** (commercial landing) when it should
**explain and document** (open project site). They are different registers.

### 2.4 What reference OSS projects do (investigated)
Patterns that repeat in the websites of consolidated OSS projects:

| Element | Why it is there |
|---|---|
| **Hero with the proposal in one sentence** | What it is, in 5 seconds |
| **Installation in 1-2 lines** (`npm i`, `cargo add`, `docker run`) | The first thing a dev looks for |
| **Working demo or GIF** | Proof before installing |
| **Features in 3-4 short blocks** | Scannable, not a wall |
| **Links to docs / API / examples** | The site does not document: it refers |
| **Who uses it / real cases** | Trust |
| **Project state** (version, license, CI, roadmap) | Health signal |
| **How to contribute** | It is an open project, not a product |

Sources consulted: Docusaurus/GitBook/Mintlify pattern for docs;
anatomy of OSS landings (Strapi); examples of agent frameworks
(GraphBit, HAMLET, Bunshin) — all with the same structure:
**hero → install → features → docs → contribute**.

### 2.5 What must NOT go on the OSS website
- Live chat with agents → already exists in **ecos.cadenceslab.com** (proprietary).
  Gonzalo discarded it explicitly.
- Commercial tone, superlatives, comparisons with other frameworks.

---

## 3. The underlying tension: LUMEN (OSS) vs ECOS (proprietary)

This came up in previous conversations and **is not resolved**:

- **ECOS** = Edge Cognitive OS. Proprietary product. It has its website with chat.
- **LUMEN / lumen-protocol** = the engine, the protocol, the routines. It is what is open.

**Open question:** what is released.
- The whole engine and base routines? (already in the repo, MIT)
- The reference agents (astrid, elena, iris, lumi)? Some?
- The complete cognitive stack (PDB, DDP, MVM)? Or does part stay in ECOS?
- Where is the exact boundary between "what you give away" and "what you sell"?

Without this answer, the website cannot honestly say what is OSS.

---

## 4. Options for the website (undecided)

### Option A — Add content to what is there
Keep `/` as it is and add `/docs`, `/agentes`, `/roadmap`.
- **Pro:** fast, breaks nothing.
- **Con:** the hero is still commercial; it does not resolve the register.

### Option B — Restructure into sections
Keep the design but reorganise the site as a project website:
```
/                    hero + qué es + install de 2 líneas + enlaces
/agentes             los 20 agentes (tabla navegable) + demo
/agentes/demo        la demo actual
/console             el panel actual
/docs                índice de documentación
/docs/<doc>          los docs renderizados
/roadmap             estado y próximos pasos
/contribuir          cómo participar
```
- **Pro:** keeps what works, changes the role of the home.
- **Con:** the home has to be written again anyway.

### Option C — Redo with a docs generator (Docusaurus / Astro Starlight)
- **Pro:** navigation, search and docs versioning for free; it is the standard.
- **Con:** more weight, another tool to maintain; the WASM demo has to be fitted
  separately.

---

## 5. Technical data useful for the next session

- Repo: `~/Documents/GitHub/lumen-protocol` (public, MIT)
- Website: `~/Documents/GitHub/lumen-site` → Cloudflare Pages, project `lumen`
- Deploy: `npx wrangler pages deploy site --project-name=lumen`
- Docs: 45 files in `docs/`, mostly in Spanish
- README: 396 lines, English
- Demo: 20 agents, 444 KB gzip, verified in production
- Console: operation panel, verified in production
- LLM proxy: `functions/api/llm.js`, key in secret, 11 `:free` models in cascade

---

## 6. What has to be decided before writing a line of code

1. **Project language?** English as reference and Spanish translated, or the other way
   round?
2. **What is released and what stays proprietary?** The LUMEN/ECOS boundary.
3. **Option A, B or C?** Add, restructure or redo with a generator.
4. **Does the demo stay on the home or move to `/agentes/demo`?**
5. **Is the tone "open project" or "product"?** It changes all the copy.

With those five answers, the work is mechanical.

---

## 7. Method note

Gonzalo prefers: variants rotated before programming, plain answers,
without negative language, and real data never placeholders. The site must read
like something someone **uses**, not like something someone **sells**.
