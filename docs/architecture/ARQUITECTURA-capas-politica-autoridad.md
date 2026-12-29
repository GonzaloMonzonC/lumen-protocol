# Revised architecture — real layers, single policy, write authority

**Date:** 2026-10-19 · **Status:** design, no code
**Origin:** correction from Gonzalo + validation with Zalo and Smith (Poli)

[Español](ARQUITECTURA-capas-politica-autoridad_ES.md)

---

## Gonzalo's correction (and why my previous model was wrong)

> *"Lumen local PDB. Then LUMEN nodes between networks etc, shared by namespaces. But **Hermes is not in
> there in the middle** — it is using LUMEN tools that pull from those LUMEN PDB tools. Then the next
> step is to unify everything into a pure cadences.app backend, so that we can have different users
> working in one organization or several, starting tasks and reviewing all the information generated
> in each task. Dump all the content **if you accept this design part**."*

**My mistake:** I modelled a 3-level federation with Hermes as an intermediary node. **Hermes is not a data
node: it is a tools client.** And the full dump is not my decision: **it is the client's.**

---

## The four real layers

```
┌──────────────────────────────────────────────────────────────────┐
│ LAYER 4 · CADENCES.APP — tools backend + acting on nodes         │
│   organizations · users · tasks · billing                        │
│   ★ PDP: authz, quotas, audit (single policy point)              │
└───────────────────────────┬──────────────────────────────────────┘
                            │  tools + decision token
┌───────────────────────────▼──────────────────────────────────────┐
│ LAYER 3 · HERMES — tools CLIENT, NOT a data intermediary         │
│   invokes LUMEN tools · does not carry content                   │
│   receives intent + token signed by the PDP                      │
└───────────────────────────┬──────────────────────────────────────┘
                            │  mcp:call / LUMEN tools
┌───────────────────────────▼──────────────────────────────────────┐
│ LAYER 2 · LUMEN NODES — share by NAMESPACE                       │
│   ★ ACL per namespace + capability (macaroon with scope)         │
│   the namespace name is NOT the boundary                         │
└───────────────────────────┬──────────────────────────────────────┘
                            │
┌───────────────────────────▼──────────────────────────────────────┐
│ LAYER 1 · LOCAL PDB — write authority over its namespaces        │
│   full export only if the CLIENT asks for it                     │
└──────────────────────────────────────────────────────────────────┘
```

---

## The three mistakes Zalo caught in this model

> *"**1. You treat the namespace as a security boundary.** A namespace is logical, not cryptographic: if a node
> shares 2 namespaces, the receiver already has everything inside. You need ACL per namespace +
> capability/macaroon with scope, **not names**.*
>
> ***2. "Hermes is not an intermediary" → you are left without a policy point.** If each tool talks directly to the node's
> PDB, authz, quotas and audit get duplicated in every tool, and the client is coupled to N node versions
> (N×M). **Hermes must not be a data bottleneck, but it should be the single point of authorization and
> contract/version.**
>
> ***3. Opt-in for the full dump frees you from nothing.** The client decides, but the processing is still yours:
> DPA, per-node encryption and verifiable deletion. And it leaves you **two semantics** (index-only vs
> full-content) that the UI and searches must distinguish… without defining **who has write authority**
> over the task when org and node disagree."*

**Point 2 is the one that changes the design**: I had removed Hermes from the middle *as data* (correct) but
also *as policy* (incorrect). **Data and policy are different axes.**

---

## The correct architecture (Smith, on Gonzalo's layers)

> *1. **Layer 1**: local PDB per node = **write authority over its local namespaces**; full export
> only if the client asks.
> 2. **Layer 2**: LUMEN exposes **namespaces** (not names); **ACL is evaluated per namespace + role**, never by
> resource name.
> 3. **Layer 3**: Hermes only invokes LUMEN tools; **it does not carry data, only intent + decision token**.
> 4. **Layer 4**: cadences.app = tools backend + acting on nodes; there lives the **PDP**
> (authz/quotas/audit).
> 5. **Single policy point**: every tool→node goes through the PDP; without a valid token the node rejects; audit is
> emitted at the PDP, not in Hermes.
> 6. **Write authority**: each namespace declares an **owner** (node or org). Owner=node → node wins, org
> only reads/proposes; owner=org → org writes and the node applies or rejects by local policy.
> 7. **Org↔node discrepancy**: resolved by the **namespace owner**, not by hierarchy; conflict = write
> rejected + audit event, **never a silent merge**.
> 8. **Users/orgs/tasks**: org membership gives roles over org-owned namespaces; **tasks are cadences objects
> with a namespace ACL, not a node ACL**.*

**The concept that resolves everything is #6: the namespace `owner`.** Not a hierarchy, not an LWW, not a
"cadences rules". **Each namespace declares who is in charge of it.**

---

## What exists today (measured)

| Piece | Status |
|---|---|
| PDB with namespaces | ✅ `_globals(ns, subkey, value)` — the `ns` is a string |
| **Namespace owner** | ❌ **does not exist** |
| **ACL per namespace** | ❌ **does not exist** |
| **PDP / decision token** | ❌ **does not exist** |
| Macaroons (capability with scope) | ✅ `macaroon.rs`, 16 functions |
| `organizationId` in projects | ✅ `migrations/0010:125` |
| `permissions` (JSON, no ACL) | ⚠️ exists, but not normalised |

Verified by running `PRAGMA table_info` on `~/pdb-data/lumen-pdb.db`: the tables are `_globals`,
`_event_routes`, `_fts*`, `_vec_embeddings*`. **There is no namespaces table, no owner, no ACL.**

---

## What has to be built, in order

| # | piece | layer | cost | why first |
|---|---|---|---|---|
| **1** | **`owner` per namespace** in the PDB (`^NS_META(ns, "owner") = "node" \| "org:<id>"`) | 1 | **low** | without this there is no write authority |
| **2** | **ACL per namespace + role** (ACL table, not JSON) | 2 and 4 | medium | the real boundary |
| **3** | **PDP in cadences.app**: authz + quotas + audit | 4 | medium | single policy point |
| **4** | **Signed decision token** (macaroon with scope `ns × role × epoch`) | 3-4 | low (`macaroon.rs` already exists) | Hermes passes intent, not data |
| **5** | **`org_nodes`** with `pubkey`, `epoch`, `revoked_at` | 4 | low | identity + revocation |
| **6** | **Optional full-content dump** with DPA, per-node encryption, verifiable deletion | 1→4 | **high** | it is the client's, but the processing is yours |

**The 6th is the only expensive one**, and it is precisely the one Gonzalo wants to be able to offer. The
first five are cheap foundation.

---

## The two semantics that must be distinguished in the UI

Zalo: *"it leaves you two semantics (index-only vs full-content) that the UI and the searches must distinguish."*

| Mode | What goes up to cadences | What can be done in the UI |
|---|---|---|
| **`index-only`** | metadata + index | search, see that it exists, **not see the content** |
| **`full-content`** (client opt-in) | full content | search, read, review the whole task |

**The UI must say which one each task is in.** Otherwise the user does not know whether what they see is
complete or just a reference. And search returns different results in each mode.

---

## The decision still open

**Who is the `owner` of `^KANBAN`?**

| If owner = **node** | If owner = **org** |
|---|---|
| The node rules; the org reads and proposes | The org rules; the node applies or rejects |
| Autonomous kanban, full offline | Central governance, multi-user |
| Two users cannot edit the same task | Org users work together |

**For what Gonzalo wants in the end** (users in orgs setting tasks and **reviewing the information of each
task**) → **owner = org** on the tasks.

But the node's **working** namespaces (memory, patterns, traces) → **owner = node**.

**It is not a global decision: it is per namespace.** And there lies the elegance of the model.

---

## What does not change

- **The SaaS infrastructure already exists** (orgs, members, billing, api_keys, agents).
- **The node as a first-class member** remains the concept.
- **Hermes is not a data node** — Gonzalo is right and Zalo confirms it: only intent + token.
- **Macaroons already exist** in the repo: the capability layer does not have to be invented.
