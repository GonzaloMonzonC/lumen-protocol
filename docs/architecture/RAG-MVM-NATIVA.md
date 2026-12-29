# Native MVM: the M-Light engine on Linux

> English translation of [RAG-MVM-NATIVA_ES.md](RAG-MVM-NATIVA_ES.md).

> Implemented on 21-Nov-2026. Complements [`RAG-EMBEDDINGS_ES.md`](RAG-EMBEDDINGS_ES.md).

## WASM or native: when to use each

The engine compiles to two targets. They are not mutually exclusive alternatives;
they serve different purposes.

| | WASM (`pkg/`) | Native (`liblumen_mlight.so`) |
|---|---|---|
| Size | **1,2 MB** | 6,5 MB |
| Startup | milliseconds | milliseconds |
| Runs on | browser, edge, 32-bit nodes | Linux (container, server) |
| New capabilities | implement in Rust and recompile | same, but everything fits |
| In-process embeddings | **no** (120 MB model) | **yes** |
| External services | needs a separate vectorizer | none |

**Rule of thumb**:

- **WASM** if the goal is portability: the same engine working in a browser, on
  a 32-bit node and in a container.
- **Native** if the goal is a service with everything inside: fewer pieces,
  fewer containers, fewer things that can fall over.

To serve a search engine with embeddings, native wins: **one container instead
of two**.

## The C API

The `.so` exports three functions:

```c
char *lm_compile_json(const char *source);
char *lm_execute_json(const char *request_json);
void  lm_string_free(char *value);
```

The returned strings belong to the engine: they must be freed with
`lm_string_free`. Forgetting it is a slow leak that only shows up in a long-lived
service.

### The request

```json
{
  "program": { ...what lm_compile_json returned... },
  "globals": [ ...the globals from the previous call... ],
  "gas_limit": 50000000
}
```

**The globals are passed on every call.** The engine is stateless: what you
loaded before does not exist now. If they are not passed, `rag:embed:stats`
answers `vecs=0` and it looks like the corpus did not load, when what actually
happened is that it was lost.

**Explicit `gas_limit`.** Without it, loading 341 chunks with their 384 floats
falls short and returns the globals empty — the same symptom, another cause.

### The response

```json
{
  "ok": true,
  "execution": "halted",
  "program": { ... },
  "state": {
    "output": "vecs=341;dim=384",
    "vars": {}, "ip": 6, ...
  },
  "globals": [ ... ]
}
```

⚠️ **The `W` output is in `state.output`, NOT at the root.**

In the WASM API the response carries `output` at the root. In the C API it comes
inside `state`. Copying code from one to the other without noticing this gives
`output = None` with `ok = true`, which is the worst possible error: it looks
like it works.

## Building

### For native Linux (from Linux itself, or in Docker)

```bash
cd build-iso-i686/mlight-so
cargo build --release
# → target/release/liblumen_mlight.so
```

**The Rust version matters.** With `rust:1.83` it fails: `zeroize 1.9.2`
requires the `edition2024` feature, not stabilized until 1.85. The development
machine uses 1.95. If the local toolchain is raised, raise the image's too.

### For i686 (32-bit nodes)

```bash
bash build-i686-so-gnu.sh
# → build-iso-i686/mlight-so/target/i686-unknown-linux-gnu/release/liblumen_mlight.so
```

It uses `zigcc-i686` as the cross compiler and **glibc**: musl does not support
`cdylib`.

### Cross-compiling from Windows to x86_64

Not supported on this machine: `x86_64-linux-gnu-gcc` is missing. If it is
needed, the clean path is to build inside the Docker image (see the example
Dockerfile below), which is reproducible and does not depend on the local
toolchain.

## Example: container with engine + embeddings in a single process

```dockerfile
FROM rust:1.95-slim AS motor
RUN apt-get update && apt-get install -y --no-install-recommends build-essential \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY _motor/ /src/implementations/rust/lumen-m-light/
COPY _so/ /src/build-iso-i686/mlight-so/
RUN cd /src/build-iso-i686/mlight-so && cargo build --release \
    && mkdir -p /out && cp target/release/liblumen_mlight.so /out/

FROM python:3.12-slim
RUN apt-get update && apt-get install -y --no-install-recommends libgomp1 \
    && rm -rf /var/lib/apt/lists/*
RUN pip install --no-cache-dir fastembed==0.8.0 numpy
COPY --from=motor /out/liblumen_mlight.so /app/
COPY servidor.py /app/
CMD ["python", "/app/servidor.py"]
```

`libgomp1` is needed for onnxruntime (fastembed uses it). Without it, the model
does not load and the error does not say so clearly.

## Minimal Python wrapper

```python
import ctypes, json

m = ctypes.CDLL("/app/liblumen_mlight.so")
m.lm_compile_json.restype = ctypes.c_void_p
m.lm_compile_json.argtypes = [ctypes.c_char_p]
m.lm_execute_json.restype = ctypes.c_void_p
m.lm_execute_json.argtypes = [ctypes.c_char_p]
m.lm_string_free.argtypes = [ctypes.c_void_p]

def _coge(p):
    if not p:
        return ""
    try:
        return ctypes.string_at(p).decode("utf-8", "replace")
    finally:
        m.lm_string_free(p)

GLOBALS = []

def ejecuta(src: str) -> str:
    global GLOBALS
    program = json.loads(_coge(m.lm_compile_json(src.encode())))
    if program.get("error"):
        raise RuntimeError(program["error"])
    r = json.loads(_coge(m.lm_execute_json(json.dumps({
        "program": program,
        "globals": GLOBALS,
        "gas_limit": 50_000_000,
    }).encode())))
    if isinstance(r.get("globals"), list):
        GLOBALS = r["globals"]          # essential: the engine does not remember
    if r.get("error"):
        raise RuntimeError(r["error"])
    return (r.get("state") or {}).get("output", "")    # NOTE: state.output
```

## Quick check

```bash
docker run --rm -v $PWD/datos:/datos:ro mi-mvm-native \
  python -c "
import json,urllib.request
print(json.loads(urllib.request.urlopen('http://127.0.0.1:8183/health').read()))
"
# → {"ok": true, "trozos": 235, "dim": 768, "error": null}
```

If `ok` is `false` and `error` says `esperaba N vecs, hay 0`, the problem is in
the load (lost globals or insufficient gas), not in the corpus.

---

## What is the engine's job, and what is not

The engine does **one thing well**: given a query vector and a corpus of
preloaded vectors, it returns the k most similar chunks by dot product.
That is the operation of the search loop, and it performs it with no model
inside, no dependencies, and on any architecture where Rust compiles.

That makes it useful in places where other stacks do not fit: a 32-bit node, a
minimal container, a service that must start in milliseconds.

**What is not its job** is deciding the quality of the search. The chunking, the
choice of embedding model and the threshold are decided outside, with data, and
fed in as data. The engine does not opine: it executes.

That split has a practical advantage: improving the RAG **does not require
recompiling the engine**. The vectors and the corpus are changed, and the engine
stays the same. Changing the chunking of a whole manual is regenerating a JSON,
not touching Rust.

See [`RAG-EMBEDDINGS_ES.md`](RAG-EMBEDDINGS_ES.md) for the three decisions that do
determine quality (chunking, model, threshold), with the measured figures.
