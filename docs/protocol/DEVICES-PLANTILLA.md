# Template for documenting a device

> A device is how the engine asks for something **it cannot do on its own**:
> network, disk, a model, a person, the GPU. This template is the minimum
> contract for a device to be truly documented. It is validated with
> `rag:index:build`, which is the hard case (it has state, it measures, and its
> absence does not raise an error).

[Español](DEVICES-PLANTILLA_ES.md)

## Template

```markdown
### `ns:accion` — one line of what it does

**Signature**

    W $DEVICE("ns:accion", arg1, [arg2], [arg3])

| argument | type | default | what it is |
|---|---|---|---|
| `arg1` | text | — | … |

**Returns** — exact format, with a literal example of the output.

**Does it yield the turn?** yes/no. If yes: what arrives in `m_llm_pending()` and
what has to be injected (`"1^"+texto`), and what happens if the host does not answer.

**Errors** — what it returns when it fails, and whether it fails silently (the worst).

**Measured cost** — figure, machine and date. Without this, the device is a promise.

**Where it is used** — ecosystem files that call it. If nobody uses it, say so: it
is a candidate for retirement.
```

## Why each section

| Section | What it avoids |
|---|---|
| signature + argument table | guessing the parameter order (the engine has no named args) |
| literal output | parsing «what it looks like» instead of what it is |
| does it yield the turn? | the wrongly written yield loop: the result is lost and nobody knows why |
| errors | confusing «no index» with «empty index» (it cost us hours) |
| measured cost | someone using it in a loop believing it is free |
| where it is used | documenting dead devices and not noticing |

## The case that validates the template: `rag:index:build`

### `rag:index:build` — builds the inverted index of the corpus

**Signature**

    W $DEVICE("rag:index:build", [ns], [buckets], [tmpdir])

| argument | type | default | what it is |
|---|---|---|---|
| `ns` | text | `"RAG"` | space where the corpus is |
| `buckets` | number | `64` | index buckets |
| `tmpdir` | text | — | temporary directory (native only) |

**Returns** — a summary separated by `;`:

```
ok;docs=31971;terminos=32305;…;ms=11757
```

**Does it yield the turn?** No. It is synchronous and blocking: in a browser it
freezes the tab while it lasts.

**Errors** — if the corpus is empty it returns `ok;docs=0;…`: **it is not an error**,
it is an empty index. And if it is never built, `rag:query` **keeps working**: it
walks the chunks one by one. That is the silent failure that cost hours.

**Measured cost** — 31,971 chunks in **11.8 s** and 32,305 terms (Asus node,
2026-12-13). Querying with index: **5.5 ms**. Without index (scan): **1,548 ms**.
The same answer by both paths, identical hash.

**Where it is used** — `routines/%DOCTOR.m` watches it via `rag:index:stats`; the node
launches it by hand when loading a new corpus. **No other place calls it
automatically**, which is why the Asus index did not exist for months.

### `rag:index:stats` — is it there or not?

    W $DEVICE("rag:index:stats")

```
state=ready;ns=RAG;n_index=31971;n_reales=31971;deriva=0;totaltok=…;built_unix=…
```

- `state=ready` and `deriva=0` is what you want to see.
- `state=ausente` → the node goes by scan (283× slower).
- ⚠️ **`$DEVICE("rag:stats")` is no use for this**: it only returns `docs=N;chars=M`.
  Confusing them makes a diagnosis go red for reading the wrong source.

### `rag:query` — search

    W $DEVICE("rag:query","pregunta",[ns],[k],[filtro],[min_score])

Returns lines `— [id] …`. `min_score` is the **fraction of the query's idf mass** that
the chunk must cover (not a percentage of the memory budget, as the node's
documentation said until 2026-12-13).
