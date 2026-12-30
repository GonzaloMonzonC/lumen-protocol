# WASM build

`pkg/` is an **artefact**: it does not go in git (it is in `.gitignore`). It is
regenerated with:

```bash
bash scripts/build_wasm.sh
```

[Español](build-wasm_ES.md)

---

## The wasm build is NOT the default build

This is error no. 1. With the default features (`sqlite`, `minreq`, `dll`), the build
for `wasm32-unknown-unknown` **fails**, and the message does not say what the real
problem is:

```
error: the wasm*-unknown-unknown targets are not supported by default,
       you may need to enable the "js" feature.
error: failed to run custom build command for `ring v0.17.14`
error: failed to run custom build command for `libsqlite3-sys v0.28.0`
```

**The cause is a chain, not a loose dependency:**

```
minreq → rustls → ring → getrandom
```

`getrandom` does not compile on `wasm32-unknown-unknown` without wasm-bindgen's JS
backend.

**The solution is NOT to add `getrandom = { features = ["js"] }` to `Cargo.toml`.** It is
enough to exclude `minreq` from the build:

```bash
cargo build --release --lib --target wasm32-unknown-unknown \
  --no-default-features --features wasm
```

`--lib` (2026-12-29): without it cargo also compiles the crate's binaries
(`mvm-mcp-serve` uses `rusqlite`) and the build fails. `scripts/build_wasm.sh` already
passes it.

With that, `minreq` (and its whole chain) leaves the graph and no dependency has to be
touched. Verified: the clean build passes without patches.

---

## What `scripts/build_wasm.sh` does

1. Installs the `wasm32-unknown-unknown` target if missing.
2. Installs `wasm-bindgen-cli` **with the same version as the `Cargo.lock`**.
   If they do not match, the JS glue and the `.wasm` do not talk and it fails on
   instantiation with an imports error.
3. Compiles with `--no-default-features --features wasm`.
4. Generates `pkg/` with `wasm-bindgen --target nodejs` **and** `pkg-web/` with
   `--target web` (ESM for the browser). [2026-12-29: before only the nodejs one came
   out; copying that to a web page gives `exports is not defined`.]

```bash
bash scripts/build_wasm.sh           # release
bash scripts/build_wasm.sh --debug   # debug, para depurar
```

---

## The test had a false red (fixed)

`test_wasm_vs_nativo.py` did not check that `pkg/` existed. If it was missing, every
case ended in `ERR_MODULE_NOT_FOUND` and it was counted as a **determinism divergence**:

```
FALLO: 11 caso(s) divergen -> entero, string, decimal exacto, ...
       WASM y nativo NO son intercambiables en esos casos.
```

That is false and alarming: there is no divergence, the artefact is missing.

**Now:**

| Situation | What it says | Exit |
|---|---|---|
| `pkg/` missing | `NO EJECUTABLE: pkg/ no construido... ejecuta scripts/build_wasm.sh` | **2** |
| The wasm does not run | `ERROR DE EJECUCIÓN en N casos` (separate from divergence) | 1 |
| Genuinely different digests | `FALLO: N casos con digest DISTINTO` | 1 |
| All good | `PASS: 11 casos, mismo digest` | 0 |

The distinction **execution error ≠ different digest** matters: before both said
"diverges", and they are completely different problems.

---

## Check

```bash
cd implementations/rust/lumen-m-light
LUMEN_REPO=<ruta-repo> python test_wasm_vs_nativo.py
```

It covers 11 cases, including `0.1+0.2` (ULP), `1/3`, negatives, a loop with branches,
nested subscripts, several namespaces and overwriting.

---

## The website package is another one

`ecos/site/sim/pkg/` is a **copy** with `--target web`. This script does not regenerate
it. For the browser:

```bash
cd implementations/rust/lumen-m-light
wasm-pack build --target web --no-default-features --features wasm
# wasm-pack escribe en pkg/ ; copiar a ecos/site/sim/pkg/
```

**Careful:** `wasm-pack --out-dir <path>` fails on this machine. Without `--out-dir` it
uses `pkg/` and works.
