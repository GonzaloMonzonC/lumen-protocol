# Study — LUMEN as a bridge between organisational SaaS and autonomous nodes

> ⚠️ **REVISED 2026-10-19 after validation with Zalo and Poli.** This study has a root error that invalidates
> its first version: **"uploading only the index" does NOT preserve sovereignty** (the index is content and,
> without isolation by `org_id`, it leaks between organisations). And the order of steps was inverted:
> isolation goes BEFORE `org_nodes`. See `VALIDACION-puente-saas-nodos.md` for the corrections and the correct
> order. What is still valid: the SaaS infrastructure already exists and the concept of "node as a member".

**Date:** 2026-10-19 · **Status:** study, no code
**Origin:** Gonzalo's idea — *"commercialise LUMEN as a bridge between an SaaS organisation and autonomous nodes,
where agents pivot on cadences.app or its subnetworks but with cadences as backing"*

**Change of course:** this study looks at **cadences.app (ProjectOS), NOT Synapse Studio**. The previous study
(`ESTUDIO-kanban-compartido-nodos.md`) fell short: it treated the kanban as the problem, when the kanban is only
**one table** inside something much bigger.

[Español](ESTUDIO-lumen-puente-saas-nodos_ES.md)

---

## The finding: **the multi-tenant infrastructure already exists**

I have audited `ProjectOS` (123 endpoints, ~150 migrations). What is already built:

| Piece | Table / endpoint | Status |
|---|---|---|
| **Organisations** | `organizations` — billing, plan, limits, trial | ✅ built |
| **Members and roles** | `organization_members` — `owner/admin/member/readonly` | ✅ built |
| **Projects per org** | `projects.organizationId` + `scope` + `isOrgShared` | ✅ built |
| **API keys per org** | `organization_api_keys` — key per provider, with `api_key_mode` | ✅ built |
| **Plans and billing** | `billing_plans` (0025), `tier_assignments`, Stripe | ✅ built |
| **Agents** | `ai_agents`, `project_agents`, `agents/[[path]]` | ✅ built |
| **Workflows** | `workflows` + `executions` + `nodeSchemas` | ✅ built |
| **Devices** | `devices` (IoT/edge) | ✅ built |

> **The business model does not have to be invented: LUMEN has to be connected to it.**

This changes the study completely. The question is no longer *"how do we share a kanban?"* but
**"how is a LUMEN node presented as one more member of the organisation?"**

---

## The architecture your idea enables

```
┌─────────────────────────────────────────────────────────────────┐
│  CADENCES.APP  (SaaS · D1 · la verdad organizacional)           │
│                                                                 │
│   organizations ── members ── projects ── tasks ── workflows    │
│        │                                                        │
│        └── organization_api_keys  (OpenAI, ElevenLabs, …)       │
│        └── billing_plans / tier_assignments  (Stripe)           │
└────────────────────────┬────────────────────────────────────────┘
                         │  MCP (LUMEN)  ·  HMAC  ·  por organización
        ┌────────────────┼────────────────┐
        │                │                │
   ┌────▼────┐     ┌─────▼─────┐    ┌─────▼─────┐
   │ Nodo    │     │ Nodo      │    │ Nodo      │
   │ Hermes  │     │ Hermes    │    │ MVM       │
   │ (PC)    │     │ (Asus)    │    │ (LUMEN OS)│
   │  PDB    │     │  PDB      │    │  PDB      │
   └─────────┘     └───────────┘    └───────────┘
        Autónomos: siguen trabajando offline
        Subordinados: lo que importa sube a cadences
```

### The three concepts that have to be defined (and do not exist)

| # | Concept | What it solves | Where it fits |
|---|---|---|---|
| **1** | **Node as a member** | A LUMEN node is an `organization_member` with `role = 'node'` | `organization_members` (+ `kind` field) |
| **2** | **Node identity** | Which node it is, in which organisation, with which key | new table `org_nodes` |
| **3** | **Hierarchical backup** | The node owns its data; the org has the index | `scope` + `isOrgShared` already exist |

---

## The proposed model: **local sovereignty, organisational backup**

This is what makes the idea sellable, and it is different from "SaaS with clients":

| | Classic SaaS | **LUMEN + cadences** |
|---|---|---|
| Data | on the provider's server | **on the client's node** |
| AI | the one the provider pays | **the node's** (or `organization_api_keys` if the client has none) |
| Offline | does not work | **keeps working** |
| Backup | provider's backup | **synchronisation to cadences** (index + audit) |
| Marginal cost per client | high | **~0** (the computation is the client's) |

**The value proposition:** *"your organisation in the cloud, your intelligence in your node"*. The org gets
governance, audit and backup; the client keeps sovereignty and cost.

And **this links with what we already have**: `organization_api_keys` means that **a node can use the client's
key or the org's**, and `api_key_mode` (`inherit | organization | member`) **already solves that problem**.
It does not have to be designed: it is in `migrations/0045`.

---

## What is exposed over MCP (the connector)

An MCP server, `lumen-org`, with a small catalogue — coherence with P0-1:

| Tool | What it does | Table |
|---|---|---|
| `org_info` | which organisation, which plan, which limits | `organizations` |
| `org_projects` | projects of the org visible to the node | `projects` (`organizationId`) |
| `org_tasks` | tasks of those projects | `tasks` |
| `org_task_create` / `org_task_update` | write tasks | `tasks` |
| `org_agents` | registered agents | `ai_agents`, `project_agents` |
| `org_backup_push` | upload the node's index | new `org_nodes` |
| `org_backup_pull` | recover state on a new node | new `org_nodes` |

**Seven tools.** And all of them can be called from the MVM with `mcp:call` — **without writing Rust**.

---

## Why this is sellable

| What the client wants | What cadences gives | What LUMEN adds |
|---|---|---|
| "I do not want my data in your cloud" | — | **data in the node** |
| "I want it to work without internet" | — | **real offline** |
| "I want an audit of what the AI decides" | — | **digest + replay** (game study) |
| "I do not want to pay per token" | — | **own computation** |
| "I want to govern my employees/agents" | ✅ org + roles | — |
| "I want to bill by usage" | ✅ billing + plans | — |

**Cadences provides the SaaS. LUMEN provides the sovereignty.** Neither has it alone.

---

## What is missing to build (and it is little)

| # | Piece | Cost | Blocking |
|---|---|---|---|
| **1** | `org_nodes`: table + endpoint + MCP | **low** | — |
| **2** | `uid` in `tasks` and `^KANBAN` (from the previous study) | **low** | yes, for sync |
| **3** | MCP `lumen-org` (7 tools) | **medium** | 1, 2 |
| **4** | `org_backup_push/pull` — node index to D1 | **medium** | 1 |
| **5** | Explicit offline degradation (reads cache, does not write) | **medium** | 4 |
| **6** | UI: the node as a member in the org panel | **medium** | 1 |

**None of this requires touching what already works.** It is adding a table and an MCP.

---

## Risks

| Risk | Why it matters | Mitigation |
|---|---|---|
| **Confusing "backup" with "synchronisation"** | Bidirectional sync = conflicts; backup = one way | **`push` is unidirectional to D1**; the node sends |
| **The node writes in `tasks` and the UI too** | Two editors | `uid` + `version` (already in `0064_add_versioning.sql`) |
| **Client's sensitive data in D1** | Sovereignty is lost | Only **index + metadata** goes up, never the full content |
| **Depending on cadences to start** | If it goes down, the node does not operate | Node starts with its PDB; cadences is optional |
| **Multi-tenant badly isolated** | Leak between orgs | `organizationId` in EVERY query (already the pattern) |

---

## What I do NOT propose

- **Not** putting the node's content in D1. **The index** (what there is) goes up, not **the what**.
- **Not** bidirectional sync. `push` from the node to the org; `pull` only for recovery.
- **Not** touching `synapse_*` (Synapse Studio). It is another product.
- **Not** federating nodes with each other (DDP bug `task_221` is still open).

---

## First step: `org_nodes`
```sql
CREATE TABLE IF NOT EXISTS org_nodes (
  id            TEXT PRIMARY KEY,        -- node_<uuid>
  organizationId TEXT NOT NULL,          -- FK organizations
  name          TEXT NOT NULL,           -- "PC-desarrollo", "Asus", "neferu"
  kind          TEXT NOT NULL,           -- hermes | mvm | poli
  publicKey     TEXT,                    -- identidad (macaroon / Ed25519)
  lastSeenAt    TEXT,
  status        TEXT DEFAULT 'active',   -- active | offline | revoked
  meta          TEXT,                    -- JSON: versión, capacidad, ubicación
  createdAt     TEXT DEFAULT (datetime('now')),
  FOREIGN KEY (organizationId) REFERENCES organizations(id) ON DELETE CASCADE
);
```

**It is a table and an endpoint.** With that, a LUMEN node "exists" for the organisation — which is the
requirement for everything else and to be able to sell it.

---

## Conclusion

**Your intuition is right and the moment is good:** the SaaS part (orgs, roles, billing, API keys, agents,
workflows) **is already built**. What is missing is the LUMEN piece: **the node as a first-class member**,
with local sovereignty and organisational backup.

That is not "a shared kanban". It is a **product model**:
> **SaaS to govern, node to own.**

And the first step is a table: `org_nodes`.
