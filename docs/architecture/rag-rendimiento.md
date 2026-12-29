# RAG performance — what is measured, with figures

> Every figure here is **measured**, with machine and date. What is not measured is
> said as such. If someone quotes a different number, let them show the measurement.

[Español](rag-rendimiento_ES.md)

## What having an index speeds up

Without an index, each query walks the whole corpus. With an inverted index, it
skips what does not contain the terms: **the index makes the query 283× faster**.

| | without index | with index | speed-up |
|---|---|---|---|
| query | **1,548 ms** | **5.5 ms** | **×283** |

Measured on 2026-12-13 on the main node's index (31,971 documents, drift 0). It is
the difference between a search that can be used and one that cannot.

## How it scores

**BM25** with `k1 = 1.2` and `b = 0.75` — the usual values, not tuned by eye.

Engine parameters, measured on the 20-question bench:

| parameter | values tried | result |
|---|---|---|
| minimum threshold (`min_pct`) | 35 / 20 / 10 | hits 25 % / 5 % / 25 % |
| `k` (chunks) | 2 / 5 / 10 | 1/20 · 2/20 · 2/20 |
| union original + rewrite | — | **+7 points** (McNemar 11/3) |

The union of the original question with a rewrite improves, but costs ~3.4 s more:
that is why it lives as an opt-in profile (`lumen-ds-memory-plus`) and not by
default.

## Two measured pitfalls (and avoided)

1. **Chunked indexes and READMEs ruin the search.** A chunk that is a list of paths
   wins by repeating file names. They are filtered out.
2. **The document title is the only signal on generic questions.** "LUMEN" appears
   in the 121 documents: its IDF discriminates nothing. That is why the title goes
   inside the indexed text.

## A practical limit of the engine in the browser

`rag:index:build` **does not exist in wasm** (there is no LMDB to live in). In the
browser `rag:query` walks the corpus: with 706 chunks that is faster than building
an index. In a node with 30,000 documents, the index makes the difference (×283).

And the device **returns ~260 characters per chunk**: if the data is at the end of
the chunk, it is lost. That is why the corpus carries a `[datos: …]` header at the
start of each chunk, with the figures extracted from the text itself.
