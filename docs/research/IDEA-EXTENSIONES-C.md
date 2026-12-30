# Native C/C++ extensions in the MVM — design (2026-12-28)

> **Status: implemented (phases 0, 1 and 3 ✅)**. The `ext:*` device exists
> (`ext:call`, `ext:list`, `ext:info` in `lumen-m-light/src/ext.rs`), and its
> `ext:info` is visible in the node's `/health` (field `ext`) and in `/panel`
> (card «Librerias nativas (ext)»).
>
> **Phase 2 remains** (using ONE real measurable gap: Vulkan/OpenBLAS/numpy…): it is
> *possible*, not a requirement — it is chosen when there is a measured need.
> See «Plan».

[Español](IDEA-EXTENSIONES-C_ES.md)

## What it is

That the MVM can **load native libraries (`.dll`/`.so`) and call their functions
from M**, with the same security model as the rest of the devices.

It is not «compile M to C»: it is **opening the door to the native ecosystem** (CUDA,
OpenBLAS, ffmpeg, tesseract, libvips, GEOS, openssl, sqlite-vec…). What today
is only reached by "hanging on" Python, here is called directly.

**The public unit is the LIBRARY, not the function.** A "method" is not registered
per function (that would limit and multiply the work): the library is registered
and its functions are resolved from the library itself.

## M syntax

```
$DEVICE("ext:info")                      -> JSON: librerías cargadas (nombre, ruta, hora)
$DEVICE("ext:info", "cuda")              -> JSON: una librería
$DEVICE("ext:list", "cuda")              -> JSON: funciones que declara (lumen_ext_info)
$DEVICE("ext:call", "cuda:score", a, b)  -> llama a la función
```

The name in M is `"<library>:<function>"`: the library is the namespace.

## The calling contract: pure C with args and pointers (decision 2026-12-28)

What the user asked for: **pure C with args and pointers**, the old-fashioned way. It is
called directly, without JSON in between:

```c
/* enteros */
long suma(long a, long b);

/* cadenas (puntero a char terminado en NUL, el MVM pasa CString) */
long longitud(const char *s);

/* buffers de salida: el M llama con un destino y la extensión escribe */
long copia(const char *in, char *out, long out_len);

/* punteros de entrada numéricos: el M pasa una "list"/"array" y llega
   como long* + n */
long dot(const long *a, long n, const long *b, long m);
```

ABI rules:

| M value | in C |
|---|---|
| number | `long` (i64) |
| string | `const char*` (CString, NUL terminated; the MVM frees it) |
| list of numbers | `const long*` + separate length |
| return | `long` (0 = ok, ≠0 = error with text from the MVM) |

- No signature descriptor per function: the extension knows (it is C, statically typed);
  M calls it and if it gets the arity/type wrong, the one that crashes is the caller.
  **The MVM only validates the arity** the function declares.
- The functions **are declared** in `lumen_ext_info` (see below) so that `ext:list` and
  the panel know what there is; it is not needed to call (the `libloading` resolves by
  symbol name).
- **There is no JSON in the loop**: that is what was asked for. (JSON is still the
  contract of `ffi.rs` and of the devices, but not of `ext:`.)

### `lumen_ext_info`

An optional symbol and **of data** (not of code), which the library exports:

```c
__declspec(dllexport) const char *lumen_ext_info(void) {
    return "{\"nombre\":\"suma\",\"version\":\"1.0\",\"funciones\":[\"suma\",\"dot\"]}";
}
```

`ext:list` calls it if it exists; if not, it answers that the library does not describe
itself. It is a *manifest*: it is not required to call.

## Security (decision 2026-12-28: allowlist, the most efficient)

Same model as `shell:exec` (`shell_allow`), without inventing anything:

| layer | rule |
|---|---|
| **allowlist** | `^CONFIG("ext_allow")` = `"suma,cuda,openblas"`. **Without this key the device is disabled.** It is compared by library name (the key of `^CONFIG("ext_<nombre>")`). |
| **path** | `^CONFIG("ext_suma")` = `C:\LUMEN\ext\suma.dll`. The path is set by **the node's administrator**; the caller never gives it. |
| **sandbox** | with `host.sandbox == true` (public endpoint), `ext:*` **forbidden** (existing pattern: `sandbox` disables all devices). |

**What cannot be removed**: a failure of the extension (segfault) kills the
whole node (with `shell:exec` the child died). It is the price of going in-process and
it is documented: production extensions are written with care and tested decoupled.

## Lifecycle

- **Lazy**: on the first `ext:call` the library is opened (`libloading::Library::new`).
- **The handle is cached** in a `OnceLock<Mutex<HashMap<String, Library>>>`
  (pattern `GpuCore` / `vec`).
- **It is never unloaded** (unloading a DLL hot is a sure crash).
- `ext:info` gives the loaded ones: for the panel and for the node's `/estado`.

## Binaries per architecture (study — 2026-12-28)

Extensions are native code: **a `.dll` is specific to OS and architecture**. The good
thing: the ecosystem already publishes binaries for "almost everything".

| target | who publishes it |
|---|---|
| **Windows x64** | CUDA (nvcc/msvc), OpenBLAS (official releases), ffmpeg (gyan.dev), tesseract, libvips (vcpkg), GEOS (OSGeo4W), openssl (slproweb) |
| **Linux ARM (node)** | Debian/Ubuntu ARM: `libopenblas0`, `libtesseract5`, `libvips42`, `libgeos-c1`, `libssl3` — distro `.so` packages |
| **Linux x64** | same, plus CUDA |

**What NOT to do**: compile extensions on the nodes. The real pattern
is: *the administrator puts the binary where the node expects it* (`^CONFIG("ext_<n>")`).
If the node is ARM and the library gives an ARM binary (the normal thing), it is copied
and that's it.

**What is missing and has to be studied**, if the path is worth it:

1. **The inventory of what there is** (this document: which libraries have a binary
   for Windows x64 and for Linux ARM, and which versions).
2. **The rare case**: are there libraries with a binary only for x64 and the node is ARM?
   there it is compiled (on your machine, and the result is copied).

## The gaps it would fill (with criterion)

| gap today | native library |
|---|---|
| generic GPU (`gpu:*` has 4 fixed ops) | CUDA / OpenCL / Vulkan compute |
| algebra (today via Python/numpy = 300 MB) | OpenBLAS |
| OCR of PDF cards | tesseract / poppler |
| listing images | libvips / ImageMagick |
| video/audio | ffmpeg |
| vectors (RAG) | sqlite-vec / faiss (C) |
| geometry | GEOS |

## Risks

1. **Segfault = node down** (there is no process sandbox).
2. **Architecture specific**: it is not «write once, run everywhere» —
   that is what Python gives, and here it is lost.
3. **Security**: with an allowlist the node can run native code, only the
   administrator decides what.
4. **Maintenance**: each extension is C that someone maintains and recompiles.
5. **Order**: `ext:` is a **complement** of `py:call`+SHM (business paths in
   Python), not its substitute.

## Plan

- **Phase 0** (this document) — ✅.
- **Phase 1** — minimal device: `ext:call` + `ext:info` + `ext:list` with a
  trivial library (`suma`) compiled and an M routine that calls it. Without touching what
  exists. — **✅ done (2026-12-28)**: the three `ext:call` / `ext:list` /
  `ext:info` are in `lumen-m-light/src/ext.rs` (device `ext` in `host.rs`),
  with allowlist `^CONFIG("ext_allow")` and path `^CONFIG("ext_<lib>")`. It does NOT
  compile in wasm (dlopen) → `#[cfg(not(target_arch = "wasm32"))]`.
- **Phase 2** — ONE real and measurable gap (suggestion: OpenBLAS or CUDA for the crossing
  loop). **pending**.
- **Phase 3** — `ext:info` in the node's `/estado` and in the panel. — **✅ done
  (2026-12-29)**: `/health` exposes `"ext"` (`lumen_mlight::ext::ext_info`) and the
  `/panel` paints the card «Librerias nativas (ext)»; feature `dll` added to
  `lumen-mvm` (without it `ext:*` did not exist in the node). Verified with the binary
  on :8199: `/health` → `"ext":"{}"`, `/panel` → «ninguna libreria cargada».

## Decision table (2026-12-28)

| question | decision |
|---|---|
| public unit | **the library** (not the method) |
| contract | **pure C with args and pointers** (no JSON in the loop) |
| security | **allowlist** (`^CONFIG("ext_allow")`) — the most efficient, same as `shell_allow` |
| sandbox | `ext:*` forbidden on a public node |
| binaries | placed per architecture (inventory study, below) |
