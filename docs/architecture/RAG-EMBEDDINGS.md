# RAG in M-Light: from TF-IDF to vector search

> English translation of [RAG-EMBEDDINGS_ES.md](RAG-EMBEDDINGS_ES.md).

> Status: implemented and verified on 21-Nov-2026. Commit `287c1edf`.
> It returns measured results, not estimates.

## What there was, and what was missing

M-Light shipped `$DEVICE("rag:query")`, a lexical TF-IDF over the global
`^RAG("doc",id,"texto")`. It works well when the question uses **the same
words** as the document. It fails when it doesn't.

The case that exposed this, a real one, from the Electoral Tables Manual:

| Citizen's question | What the manual says | What TF-IDF returned |
|---|---|---|
| «Can I vote with an **expired ID card**?» | «These documents **will be accepted even if they are expired**» | a registration form, score 0.12 |

Zero words in common between «expired ID» (*DNI caducado*) and «valid identity
document» (*documento de identidad en vigor*), except the stem «caduc-». TF-IDF
counts equal words, not meanings.

**`rag:embed` adds search by meaning without putting a model inside the engine.**

## The design decision: vectors are DATA, not code

The engine runs in WASM and on 32-bit nodes. An embedding model takes
120-470 MB and does not fit — neither in the interpreter nor in the memory of
those nodes.

That is why the vectors **are computed outside** and loaded into the same
global as the texts:

```
^RAG("doc",id,"texto")        the chunk (as always)
^RAG("doc",id,"vec")          the vector, comma-separated, L2-normalized
^RAG("qvec",sha1(pregunta))   the question vector, preloaded by the caller
```

The engine only does a **dot product**. Since both vectors are L2-normalized,
the dot product **is** the cosine. A 1.2 MB engine performs semantic search
with 384 dimensions.

This preserves three properties that matter:

1. **The engine stays autonomous**: it depends on no Python, no network, no GPU.
2. **Deterministic**: same data, same result, always.
3. **Portable**: it fits where it already fit. 32-bit nodes included.

## API

```m
; vector search. The question arrives as a sha1 because the engine cannot
; compute embeddings: the caller embeds it, stores it in ^RAG("qvec",hash)
; and requests the search by that hash.
$DEVICE("rag:embed","<sha1>",[ns="RAG"],[k=4],[filtro])

; how many vectors there are and of what dimension
$DEVICE("rag:embed:stats",[ns="RAG"])   → "vecs=341;dim=384"
```

**The filter works exactly as in `rag:query`**: id prefixes separated by
`|`. That allows two corpora in the same engine without cross-contamination:

```m
$DEVICE("rag:embed","abc123","RAG",4,"mesa-")      ; only the tables manual
$DEVICE("rag:embed","abc123","RAG",4,"altcamp-")   ; only municipal data
```

### Complete example

```m
; 1. load (once)
S ^RAG("doc","mesa-080","texto")="Se aceptará la presentación de estos documentos aunque estén caducados"
S ^RAG("doc","mesa-080","vec")="0.027,-0.011,0.094,..."
S ^RAG("qvec","a1b2c3")="0.033,-0.008,0.101,..."

; 2. query
W $DEVICE("rag:embed","a1b2c3","RAG",3,"mesa-")
; → — [mesa-080] (s=0.812) Se aceptará la presentación de estos documentos…
```

## What was measured

### 1. Chunking weighs more than the model

Before touching vectors, the chunking was measured. A 2026 study of 36
strategies across 6 domains found that **paragraph grouping works best on
legal text**, and that chunking by characters gives a precision@1 of only
2-3 %.

Chunking by **provision** (one rule = one chunk, ~200 characters) raised
TF-IDF's accuracy **from 20 % to 44 %** — without changing the engine or the
model.

### 2. In-domain / out-of-domain separation

25 legitimate questions, 15 out of domain («how do you make a paella?»).
What matters is not getting it right, it is **being able to abstain**: in a
domain with legal consequences, answering wrongly is worse than saying «I
don't know».

| Retriever | In/out ratio | Threshold | Covers |
|---|---|---|---|
| TF-IDF alone | 1.45× | 0.551 | 14/25 |
| Embeddings alone | 2.06× | 0.408 | 21/25 |
| **Hybrid (RRF)** | **2.17×** | **0.400** | **23/25** |

TF-IDF never reaches 1.5× separation. Vectors do. **Both pieces are
necessary**: chunking is the main problem, embeddings are what allow
distinguishing «paella» from «papeleta» (ballot paper).

### 3. Embedding asymmetry makes the result worse

First version: documents were embedded with a prefix
(`"Identificación de votantes · página 9. texto"`) and the question was
embedded raw. Measured:

| | Top-3 accuracy | Top1-top2 margin |
|---|---|---|
| With section prefix | 66 % | 0.034 |
| **Text only** | **75 %** | **0.044** |

The prefix **injected noise** into the vector instead of providing context. It
was removed.

### 4. The neighbour window

A topic gets split into several contiguous chunks and the winner is usually
the **neighbour** of the right one. Returning the winner plus its contiguous
neighbours:

| Window | Top-1 accuracy |
|---|---|
| Top-1 only | 52 % |
| +1 neighbour | 60 % |
| +2 neighbours | 64 % |

Free: it touches neither the model nor the engine.

## Final result, with the real manual

| Question | Score | Chunk |
|---|---|---|
| Is the postal vote envelope opened? | **0.832** | «Postal vote. Immediately afterwards…» p11 |
| What is a null vote? | **0.734** | «The following are NULL VOTES:…» p13 |
| Who helps me if I cannot read? | **0.526** | «If a person cannot read…» p10 |
| How much is the payment? | **0.400** | «Allowance of €75» p4 |
| Who won the World Cup? | 0.332 | **abstains** |
| How do you make a paella? | 0.397 | **abstains** |

## How it is used from outside the engine

The engine cannot compute embeddings, so the split is:

```
browser → gateway (Worker)        secret token, rate limit, cache
        → proxy                   embeds the question if qvec is missing
        → vector service          fastembed + multilingual MiniLM (384 dims)
        → M-Light                 $DEVICE("rag:embed") → cosine → paragraph
```

- **The browser only sends text.** It downloads no model.
- **The embedder is a separate service** (fastembed + onnxruntime, ~120 MB):
  putting it inside the engine or the proxy would fatten an image that does
  not need it.
- **The engine receives the vector in `^RAG("qvec",hash)`** and works with the
  cosine.

In a **native** MVM (Linux) the embedder can live in the same process, and
then the separate service disappears. See `docs/architecture/RAG-MVM-NATIVA_ES.md`.

## Differences between the WASM API and the C API

When porting search to a native MVM, two differences appeared that cost hours
if you don't know about them:

| | WASM (`pkg/lumen_mlight.js`) | Native (`liblumen_mlight.so`) |
|---|---|---|
| Call | `m_compile(src)` → `m_execute_raw(compiled, globals_json)` | `lm_compile_json(src)` → `lm_execute_json(request_json)` |
| **`W` output** | `{"output": "..."}` at the root | **`{"state": {"output": "..."}}`** |
| Globals | passed in and collected the same way | same |
| State | stateless: globals must be passed on every call | same |

**Both are stateless.** Globals loaded in one call **do not exist** in the
next one; they must be passed in every request and you must keep the ones it
returns. It was measured: `stats` returned `vecs=0` until the globals were
passed in.

## How the vectors are computed

```python
from fastembed import TextEmbedding
import numpy as np

model = TextEmbedding("sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2")
V = np.array(list(model.embed(textos)))
V = V / np.linalg.norm(V, axis=1, keepdims=True)      # L2 → cosine by dot product
# store each row as "0.027,-0.011,0.094,..." in ^RAG("doc",id,"vec")
```

**Chosen model**: `paraphrase-multilingual-MiniLM-L12-v2` (384 dims, 220 MB,
CPU). Alternatives evaluated:

- `intfloat/multilingual-e5-small` — not supported by `fastembed` 0.8; the one
  that is supported is `e5-large`, at 2.24 GB, disproportionate for 341 chunks.
- `all-MiniLM-L6-v2` — **do not use**: English only.

## What it does not do

- **It does not generate text.** It returns the literal paragraph. Generating
  an answer with an LLM additionally requires a validator that checks the
  quote is a real substring of the document; without that, the model
  paraphrases and alters deadlines and figures.
- **It does not filter by threshold in the engine.** The engine returns the
  best k with their score; the threshold is applied by the caller, because it
  depends on the corpus.

---

# Building a RAG over a manual: the three decisions that matter

A practical guide, with the figures measured on the Electoral Tables Manual
(37 pages, 235 chunks, 49 evaluation questions). If you are going to build a
RAG over a regulatory document, these are the three levers and the order in
which they move the result.

## 1. Chunking weighs more than the model

Before choosing a model, chunk well. On the same engine and the same
retriever, changing only the chunking moved top-1 accuracy **from 20 % to
44 %**.

What works:

- **One unit of meaning = one chunk.** One rule, one requirement, one step. If
  the text contains a list («you must provide any of these documents: national
  ID, passport, driving licence»), the list goes **whole**, together with its
  introductory sentence. Cutting a list in half produces chunks that start
  mid-idea and no vector knows what they are about.
- **150-400 characters per chunk.** Enough context for the vector to capture
  the topic, short enough that it doesn't dilute it.
- **Named chunks.** Prefixing the text with a `tema` field written in the words
  the asker would use — not the document's title — improves matching. The
  index does not say «Voter identification» (*Identificación de votantes*); it
  says «expired ID photocopy driving licence passport» (*DNI caducado
  fotocopia carné conducir pasaporte*). It is the bridge between the
  vocabulary of the person asking and that of the person who drafted the rule.
- **Discard the cover, table of contents and forms.** They repeat the whole
  vocabulary and always win in any lexical search.

An LLM helps with chunking and with writing those topics: it is fast, cheap
and respects the boundaries of ideas better than a rule. **With one
condition**: every returned chunk is verified as a **literal substring** of
the original. If it paraphrases, it is discarded. Without that gate, invented
text enters the corpus of an official document.

## 2. The model is chosen by language and by task, not by size

On the same corpus and the same chunking, measured with 49 questions:

| Model | Dims | Size | Top-3 accuracy |
|---|---|---|---|
| Small multilingual general-purpose | 384 | 220 MB | 70 % |
| Large English general-purpose | 1024 | 640 MB | 70 % |
| **Spanish-specialized** | **768** | **640 MB** | **85 %** |

**Four times more dimensions bought nothing** (the 1024-dim one tied with the
384-dim one). The winner was the one **specialized in the document's
language**.

Rule: if the corpus is in Spanish, the embedding model is too. Size matters
less than marketing suggests; language and retrieval training, much more.

## 3. Calibrate the threshold with a labelled set

Without a threshold, the system answers everything. With a badly set
threshold, it answers wrongly or stays silent too often. The threshold **is
not chosen by eye**: it is calibrated.

**The method:**

1. Write **34 legitimate questions** and **15 out-of-domain** ones. The
   out-of-domain ones are not absurd: they are questions someone would ask by
   mistake (another administration, another procedure, another subject).
2. Manually annotate, for each legitimate one, a fragment that **must** appear
   in the winning chunk. It counts as a hit only if it appears.
3. Sweep the threshold and, for each value, count: how many legitimate
   questions it answers, and **how many out-of-domain ones it answers too**
   (false positives).
4. Choose by **utility**, not by F1: `hits − 5 × false_positives`.

**Why the 5.** A false negative is annoying. A false positive in a regulatory
domain gets **acted upon**: someone acts on a wrong answer. It weighs more.

**Typical curve** (same system, different thresholds):

| Threshold | Answers | Correct among those answered | False+ |
|---|---|---|---|
| low | 34/34 | 91 % | 4 |
| medium | 31/34 | 90 % | 2 |
| high | 20/34 | 95 % | 1 |
| very high | 18/34 | 94 % | 0 |

There is no single winner: **there is a product choice**. Coverage or
precision. It is decided knowing the cost of each side.

## What doesn't pay off

Two reasonable techniques that, measured on this corpus, did not improve the
result. They are noted so as not to walk the same road again:

**Filtering by section before searching.** The idea is good: if the question is
about identification, a paragraph about the count should not win. In practice
it **lowers utility** (from 21 to 17), because the section classifier fails
precisely on ambiguous questions — and when it fails, it **excludes the
correct answer**. Searching the whole corpus and letting the ranking decide
gives a better result.

**A bigger chunk to «give context».** Prefixing the section title to the text
before embedding worsened accuracy (66 % → 75 % when removed). The prefix
injects noise into the vector instead of orienting it; the useful context goes
in the `tema` field, written with the vocabulary of the person asking.

## Summary

1. Chunk by unit of meaning, with a `tema` in the words of the person asking.
   Verify that every chunk is literal.
2. Choose the model by language and by retrieval training. Size, afterwards.
3. Calibrate the threshold with labelled questions, weighting false positives
   more heavily. And decide explicitly between coverage and precision.
