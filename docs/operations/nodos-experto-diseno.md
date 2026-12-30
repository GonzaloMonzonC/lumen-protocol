# Knowledge nodes: one expert per domain

> The product idea: **one LUMEN node = one expert in something**. A node is an
> executable (or a `.so`, or a minimal container): many fit in one machine. Instead of
> "the Asus node", you have `asus-nutrinen`, `asus-tpv23`,
> `asus-gh_moonbase2090-lumen`. Each with its corpus, its RAG and its key.

[Español](nodos-experto-diseno_ES.md)

## Why like this and not a namespace

A filter or a namespace inside a big corpus is **a label**: the index is still the same
and retrieval competes between domains. A separate node is **another database**: its
corpus, its index, its policy. They do not compete, they do not contaminate each other,
and they can be switched off, moved or sold separately.

## Anatomy of an expert node

| piece | what it is | where it lives |
|---|---|---|
| corpus | the domain's indexed documents | its own PDB / its own `corpus.json` |
| **owner profile** | the instructions of whoever is in charge of that repo or company (what is priority, what is not to be said) — goes as the first document | corpus, entry document |
| key | `lm_<id>_<secret>` with role `subscriber` | the node's `^LLMKEY` |
| hostname | `asus-<domain>.cadences.app` | Cloudflare tunnel |
| registration | `{nombre, url, clave, experto}` | KV `registro:nodos` of the Worker |

With that, **adding a node is an entry in KV and a hostname**: no code touched and the
demo is not redeployed.

## How it is consumed

- **Demo per node**: `https://lumen-wasm.cadences.app/demo/voz/?nodo=tpv23` (or
  `?nodo=repo:owner/name`). The `X-Nodo` header asks for that specific expert.
- **Embedded in an OSS repo's website**: the same Worker, with a public read key and
  per-IP quota. An `<iframe>` or a button that opens the demo with `?nodo=`.
- **Private for an organisation**: same piece, own key and own quota; the corpus never
  leaves its node.

## Ingesting a repo (what is needed)

1. **Fetch**: `git clone` (or the release ZIP) of the repo.
2. **Filter**: `*.md` + code docstrings + `README` + `docs/`. Out: `node_modules`,
   binaries, huge tests, `LICENSE`.
3. **Chunk** with what is already measured here: **section header** in front of each
   chunk and **data header** (the chunk's own figures) so they are not lost when
   trimming. `RAG_TROZO` = 600.
4. **Index** in the node's PDB (inverted index; 5.5 ms per query with 31,971 docs).
5. **Owner profile**: a short document with its rules ("this is the important thing",
   "this is outdated", "do not talk about X"). It goes first and weighs more.

## Backoffice (from LUMEN)

The floor already exists: the Worker exposes

| route | what it gives |
|---|---|
| `GET /nodos` | which nodes are active and what each one is expert in |
| `GET /huecos?nodo=X` (X-Admin) | **what people ask and the corpus does not cover**, sorted by repetitions |
| `POST /log` | what the demo calls when it answers "outside the corpus" or "chat" |

With that the backoffice does not guess: **it reads the real questions**. The cycle is
`questions with no coverage → new document → reindex → measure the content bench`.

## What is missing (honest)

1. **One corpus per node in the demo**: today the demo serves one corpus; each node
   needs its own (`/rag/<nodo>.json`) and choosing it by `?nodo=`.
2. **Automated ingestion**: steps 1–4 exist by hand; the command that does it from a
   repo URL is missing.
3. **Per-organisation keys**: issuing them, revoking them and seeing their consumption
   (`/huecos` and the quota are already per node).
4. **Embeddable widget**: today it is a page; the one-line `<script>` is missing.
5. **Billing**: it is not there, and without it this is infrastructure, not business.
