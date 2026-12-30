# ADR-001 — `lumen_tasks` as a projection separate from `tasks`

**Date:** 2026-10-19 · **Status:** accepted
**Decided by:** Gonzalo
**Scope:** `cadences.app` (`ProjectOS`) × LUMEN/Hermes nodes

[Español](ADR-001-lumen-tasks-proyeccion_ES.md)

---

## Context

`cadences.app` already has `projects` and `tasks` (with `version` for CAS). The `/api/nodes/sync` endpoint
needed a place where the LUMEN/Hermes nodes could leave their work. Two options:

| Option | Description |
|---|---|
| **A — Unify** | The nodes read and write directly in `tasks` |
| **B — Separate projection** | The nodes use `lumen_tasks`, and a layer synchronises |

## Decision

**B is adopted: separate projection, until the model matures.**

---

## Reasons (concrete, not generic)

1. **`tasks` belongs to the front end, with its rules.** It has `customerId`, `assignedTo`, `checklist`,
   `attachments`, `comments`, `estimatedTime`, `data`… A node writing directly has to comply with **all**
   those invariants, including the ones that only exist in the UI.

2. **A schema change in the front end would silently break the nodes.** With the projection, **the
   endpoint is the only contract**: the front end changes, the synchronisation adapts, the nodes do not
   notice.

3. **The node does not need 100 % of the model.** It needs: title, spec, state, priority, version and who it
   is assigned to. `lumen_tasks` has exactly that (plus `parent_id`), and nothing more.

4. **The events are append-only and have no place in `tasks`.** `lumen_events` keeps history, checkpoints and
   results with `artifact_ref/hash` without touching the front end's model.

5. **Reversible and cheap.** If one day it is unified, the projection already has the data and the event
   history serves to migrate.

## Consequences

### In favour
- The node ↔ cadences contract is **a single one** and explicit.
- UI changes do not break nodes.
- The `lease` and the `event log` live outside the front end's model (they do not dirty it).

### Against (assumed)
- **There are two places where a task lives.** That is the real disadvantage: `tasks` (user) and
  `lumen_tasks` (node) can diverge.
- **Mandatory mitigation:** the synchronisation between the two is **the next step**, not a "we'll see".
  Without it, divergence is a matter of time.
- The users do not see the nodes' work until that layer exists.

## What is NOT decided here

- **Who wins if they diverge.** It must be `tasks` (the user wins) with the node's changes proposed as an
  event, never a silent write.
- **When it is unified.** Proposed criterion: when the nodes operate on real tasks for a period without
  divergence incidents.

## References

- `docs/architecture/ARQUITECTURA-capas-politica-autoridad.md` (study): owner per namespace.
- `docs/06-nodos-autonomos-gestion-central.md` (study): the centre projects, it does not command.
- `migrations/lumen-002-project-task-lease.sql`: the projection's schema.
- `functions/api/nodes/sync.js`: the contract (register/pull/push/lease/release).
