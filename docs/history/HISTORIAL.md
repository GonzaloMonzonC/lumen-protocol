# History of `docs/` retirements

> Record of documents that **were** in `docs/` and are no longer there, with the reason.
> The full content is kept outside the OSS repo (private archive) and in the git history.
>
> Rule: if at some point someone looks for «where was document X», the answer has to be here, not in a lost
> commit.

[Español](HISTORIAL_ES.md)

> Not published on the site: excluded from the public site on purpose (19 Dec 2026). It lives in the repo and on GitHub.

---

## 2026-12-04 — Batch 1 of the docs study

Reference study: `cadenceslab-social/analisis/estudio-docs-lumen-protocol-2026-12-04/`.

| Retired document | Reason | Where it is now |
|---|---|---|
| `SSOT_ARQUITECTURA.md` | **Internal business** architecture: canonical data hierarchy (D1/PDB/edge), M2M HMAC scheme, names of internal workers (Zalo, Angi, Lisa, Tom, Gon, Campo). Published in a public MIT repo and linked from the README. | Private archive (`analisis/…/retirados-de-oss/`) + git history |
| `NAS-NODO-PRUEBAS.md` | Contained the real LAN IP and the SSH user of the test NAS. | Private archive + git history |
| `PENDIENTES.md` | Internal ecosystem backlog (agents, HMAC, product pending items). Nothing to do with the protocol. | Private archive + git history |

**Documents sanitised in the same batch** (not retired, only cleaned):

- `GUIA_VM_API_ES.md` — the public endpoints and the `/vm/execute` contract stay; references to internal
  agents (`Angi→KANBAN`), the internal URL of the edge worker and the link to the SSOT were removed. The HMAC
  scheme **is still documented**: it is part of the protocol, not of the business.
- `DDP-INDICE_ES.md` and `DDP-DURABILIDAD-CONFIGURABLE.md` — stopped linking `NAS-NODO-PRUEBAS.md`.
- `README.md` / `README_ES.md` — the row that pointed to the SSOT in the documentation table was withdrawn.

**Note on the history:** these files are still accessible in previous commits. If it affects the public repo,
evaluate `git filter-repo` on the retired paths (a history purge was done one day). Decide before publishing
the retirement.
