# Validation with Zalo and Poli — LUMEN as a bridge SaaS ↔ nodes

**Date:** 2026-10-19 · **Consulted:** Zalo (ecosystem KB), Poli in Astrid mode and Smith
**Verdict:** **the idea holds up, but as it was posed it had a fault that kills it.**
The three consulted agree on which one and on how to fix it.

[Español](VALIDACION-puente-saas-nodos_ES.md)

---

## What Zalo found: **8 holes**, not opinions

> *"1. **Identity**: a node is not a user. You need node keys + delegated macaroons with
> revocation; otherwise it is a glorified api-key without an owner.
> 2. **Index-only is not privacy**: the index leaks content (terms, cardinalities,
> embeddings → semantic inversion).
> 3. **Unidirectional push without ack or revocation**: a decommissioned node still has a
> copy of the index. Epoch + CRL + tombstones are missing.
> 4. **Without return there is no proof of life or of computation**: billing per node is
> unauditable; **trivial sybil** (10 fake nodes = 10 seats).
> 5. **Offline = drift**: without signed snapshots and merkle resync, the index diverges
> in two weeks.
> 6. **Permissions**: the index is not row-level; a node with 3 roles uploads an index
> with mixed visibilities.
> 7. **GDPR**: index at the client endpoint = processing across the border.
> 8. **Monetisation**: if the node does not return content, **you charge for presence,
> not for use**. The value is in the org, the cost in the node."*

The eight are real. **Four of them (2, 4, 6, 8) invalidated the value proposition I wrote.**

---

## The fatal fault (consensus of the three sources)

**Astrid** (with the verified data):
> *"The most serious for commercialising is the **multi-tenant content isolation/leak via
> the node index**, not the sybil billing. With `permissions` in JSON without RLS per
> project, `projects` without row `visibility` and without `org_nodes`, **there is no
> verifiable technical boundary**. That breaks enterprise trust, blocks contracts and
> creates legal liability."*

**Verified in code** (`ProjectOS`):

| Claim | Verified |
|---|---|
| `permissions` is loose JSON, without normalised ACL | ✅ `migrations/0010:60` — `permissions TEXT -- JSON` |
| `projects` has no row visibility | ✅ only `organizationId`, `scope`, `isOrgShared` |
| `org_nodes` does not exist | ✅ there is no table with that name |

**Consequence:** my statement *"it uploads only the index, not the content → sovereignty
preserved"* **is false**. The index **is** content: it reveals terms, cardinalities and
structure. An index without row isolation **leaks between organisations**.

---

## The 3 changes that make it sellable (without redesigning)

**Smith:**
> *"They are foundations, not features:*
> *1. **Real per-tenant isolation in `projects` + index.** `org_id NOT NULL`, RLS forced
> with policy by `current_setting('app.org_id')`, app role without bypass. The index
> partitioned/namespaced by `org_id` and queried with mandatory `org_id`: **that it be
> incapable of returning content from another org**, not a later filter.*
> *2. **`org_nodes` as identity and revocation contract.** `org_id`, `node_id`, `pubkey`,
> `status`, `revoked_at`, `epoch`, `region/retention`. Short push tokens, signed and bound
> to `org_node_id + epoch`; the gateway checks revocation. It closes push without
> revocation, offline drift and part of GDPR.*
> *3. **Normalise permissions and billing per org.** Move `permissions` JSON out to an ACL
> table (`org_id`, `node_id`, `subject`, `role`) with RLS; the JSON stays as cache.
> **Billing and quotas bound to `org_id` with node approval**, not to node identity: it
> kills sybil billing and makes the bridge monetisable."*

---

## Corrections to the study `ESTUDIO-lumen-puente-saas-nodos.md`

| What I wrote | Correction |
|---|---|
| "It uploads only the index, not the content → sovereignty preserved" | **False.** The index is content. Without isolation by `org_id`, it leaks between organisations |
| "First step: `org_nodes`" | **Correct**, but **it is not the first**: before that comes **normalising isolation** (RLS in `projects`) and **taking `permissions` out of JSON** |
| "Unidirectional push" | **Incomplete.** Needs `epoch` + revocation + tombstones, or a decommissioned node still has a copy |
| "Charge for presence" | As it was, **yes**: if the node does not return content, you charge for the seat, not for use. One has to decide which of the two is the model |
| "Real offline" | **Drift risk.** Without signed snapshots and merkle resync, it diverges in two weeks |

---

## The correct order, revised

| # | step | why this order |
|---|---|---|
| **0** | **RLS in `projects` + normalised ACL** (take `permissions` out of JSON) | without this, the index leaks between orgs. **It is the fatal fault** |
| **1** | `org_nodes` with `pubkey`, `epoch`, `revoked_at` | identity + revocation + GDPR base |
| **2** | `uid` in `tasks` and `^KANBAN` | sync without a common identifier duplicates |
| **3** | MCP `lumen-org` (7 tools) | now with verifiable boundary |
| **4** | Index namespaced by `org_id` + merkle resync | avoids offline drift |
| **5** | Decide charging model: **presence or use** | determines what is measured |

**My previous proposal put step 0 last.** It is the first.

---

## What still stands of the idea

- **The SaaS part already exists** (`organizations`, `organization_members`,
  `organization_api_keys` with `api_key_mode`, `billing_plans`, `ai_agents`, `workflows`).
  None of the three sources disputes that.
- **The node as a first-class member** is the right concept.
- **Cadences provides governance; LUMEN provides sovereignty** — it is still the value
  proposition, **but only if the isolation is verifiable**.

---

## What has to be decided before writing code

1. **Presence or use?** If the node does not return content, you charge for the seat
   (sybil-trivial). If it returns content, sovereignty is lost. **One has to choose and
   cannot have both.**
2. **GDPR: where does the index live?** If the index is in the node, the org cannot search
   without querying it. If it is in D1, it is not sovereignty. Third way: index encrypted
   with the client's key.
3. **Mandatory `org_id` in all queries** or database RLS? Smith proposes RLS; it is more
   expensive but it is the only *verifiable* boundary.

---

## Conclusion

> **The idea is good and sellable, but my first version sold sovereignty without having
> the isolation that makes it real.** Zalo found 8 holes; Astrid identified the fatal one;
> Smith gave the three foundations.

**The product does not have to be redesigned: the foundations have to be put before the
walls.** And the first foundation is RLS per organisation, not `org_nodes`.

**None of the three said the idea was bad.** All three said, in different words, the same:
*"the model is fine, but without a verifiable boundary it cannot be sold to a company".*
