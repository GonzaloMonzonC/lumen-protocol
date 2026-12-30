# ADR-011 — Changes RAG: repo traceability (separate index, routed by intent)

**Status:** accepted · 2026-12-19 · **first version implemented** (changes index + routing in the voice demo)
**Prior context:** ADR-010 (the voice demo's RAG: enumerate, measure, do not degrade)

[Español](ADR-011-rag-cambios-trazabilidad_ES.md)

## The problem

The RAG answers about what the documents say; not about **how they have changed**.
«When was ADR-007 touched?», «what changes were there in lumen-wasm this week?», «all the changes of this
file?» have no material: the corpus is the `.md` files, and the git history was nowhere (per chunk only
`gf/gl/gn` travelled as numbers, without dates nor in-between subjects).

The obvious thing (pouring the commits into the same document index) has the same failure that was already
measured with the section READMEs: a vocabulary and short texts that **compete** and cover up the documents'
answers.

## Decision

### 1. A separate CHANGES index, in the same `corpus.json`

- One chunk per commit, id `cambios/<repo>/<hash>#0`, with `f` = date (YYYY-MM-DD) and `url` to the commit on
  GitHub (`../<repo>/commit/<hash>`).
- Text: `[fecha] cambios <repo> <hash> — <asunto> · toca: <up to 5 files>`.
- Source: `git log -n 250 --date=short --format=… --name-only` of `lumen-protocol` and `lumen-wasm` (cap 250
  per repo so as not to fatten the corpus; 19 Dec: **1270 chunks / 624 docs**, before 770 / 124).
- Generated inside `tools/corpus_rag.py` (same chain as the documents): one corpus, two families.

### 2. The combination is by INTENT, not by fusing rankings

- `voz.m` detects the intent by words: **CAMBIO / HISTORIAL / COMMIT / VERSION / «SE TOC»** → the query goes
  with filter `cambios/` (changes only).
- In **any other** question the changes are **excluded** with `-cambios/` in all the queries (main, subqueries
  by parts and LIST branch). That way the two indexes coexist in one `corpus.json` but never compete in the
  top.
- No changes in the engine: the host filter (`FiltroRag`) already accepted prefixes with `a|b` and exclusions
  with `-`.

### 3. Per-file traceability (the one that was missing)

The id does not carry the path (the path goes in the text: `toca:`), so «all the changes of a file» is still
resolved by text/ranking. Natural next step: move to `cambios/<repo>/<ruta>#<hash>` so that the host's prefix
filter gives all the changes of a file in one query (as was done with `adr/`).

## Measured (2026-12-19, local wasm, deterministic bench)

- Corpus: **1270 chunks / 624 docs** (500 commits + the 770 document chunks).
- «¿qué cambios hubo en el ADR-007?» → the ctx brings `cambios/lumen-protocol/5c33843` (the commit that added
  ADR-007) and `cambios/lumen-wasm/b4b1ddb`.
- «¿qué es el split-brain?» → top-4 **without** any `cambios/` (the exclusion works; the question still
  brings `ddp-barco-codigo-real#2`, `ddp-split-brain-diseno#0`, etc.).
- Benches: `_t_recupera` **13/13**, `_t_bench` recall@4 **16/16 = 100 %**, MRR **0.729**, abstention **3/6**
  (the baseline one, without change).

## What this ADR does NOT include (yet)

- **Author** in the chunk text (it is in the log; it was not painted, for size).
- «Last N» order by date: an action by date is needed (today the filter does not sort by date).
- Change questions in the **bench** (`_t_bench.mjs`): 3–4 cases are missing («¿cuándo se tocó el ADR-007?»,
  «cambios de lumen-wasm») so that the contract also covers this family.
- Path in the id (above) and pruning/rotation of the full history.
- For MVM nodes with git: live `git log` instead of precomputed corpus (another path, decided when it is
  time).

## Consequences

**In favour:** change questions are answered with real commits (hash and date); the engine is not touched;
the documents are not contaminated (`-cambios/` exclusion); it is one more `*_rag.py` that enters the chain by
itself (ADR-010 D6).

**Against:** `corpus.json` grows (920 → 1077 KB) and will grow with commits; the cap of 250 per repo leaves
the old history out; the choice of intent is by words: «¿qué cambió en el protocolo?» does enter, «¿en qué
quedó lo del relay?» does not (it stays in documents).

## References

- `lumen-wasm/tools/corpus_rag.py` — commit collection (`cambios/<repo>/<hash>#0`) and `meta.hash_docs`
  (repo↔corpus anchoring, ADR-010 D6)
- `lumen-wasm/demo/voz/voz.m` — CAMBIOS intent and `-cambios/` exclusions
- `lumen-protocol/implementations/rust/lumen-m-light/src/host.rs` — `FiltroRag` (prefixes `a|b`, `-`/`!`
  excludes), `rag:docs`
- ADR-010 (bench and plan), ADR-007 (changes in encryption docs — measured example)
