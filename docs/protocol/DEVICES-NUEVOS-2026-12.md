# New devices (December 2026)

Devices added to the engine between 25 and 29 December 2026. Format per
`DEVICES-PLANTILLA.md`. The full auto-generated catalogue is in `DEVICES-CATALOGO.md`.

[Español](DEVICES-NUEVOS-2026-12_ES.md)

## Data: JSON without escaping by hand

In M there is no way to escape JSON well: `$TR` is 1-to-1 (MUMPS spec) and a
char-by-char loop ran out of memory in tests (61 KB → 65 MB). These devices do the
escape/modification in Rust (serde).

### `json:set` — sets a field in a JSON

    W $DEVICE("json:set", JSON, "estado_demanda", "Activa")

| argument | type | what it is |
|---|---|---|
| `JSON` | text | the JSON document |
| `ruta` | text | field (`"a"`) or path with dots/indices (`"a.b[2]"`) |
| `valor` | text | `"true"`/`"false"` → bool · `"null"` → null · number → number · otherwise → string |

**Returns** the new JSON. If the input JSON does not parse or the path does not
exist: empty string (**fails silently** — check for a non-empty result).

**NOTE**: it does not create arrays or intermediate keys; the index must exist.

**Where it is used**: routines `DEMSTSRV`, `CAMBIOEST` (inmo).

### `json:del` — removes a field

    W $DEVICE("json:del", JSON, "campo")

**Returns** the JSON without that field (it sets it to `null`). Empty if it fails.

## Data: reading globals as JSON

### `pdb:json` — a global as an escaped JSON string

    W $DEVICE("pdb:json", "NS", "sub1", ["sub2", …])

**Returns** `{"ok":true,"ns":"NS","valor":"…"}` where `valor` is the string
**escaped by Rust** (`\"`, `\\`), ready to put between quotes.
With children and no value, it concatenates the subnodes (`$O`).
With `"crudo"` as the last argument it returns the value unescaped.

**Where it is used**: `RAGSRV` (inmo) to escape the chunk text.

### `pdb:jsonv` / `pdb:jsonarr`

`pdb:jsonv` — reads a global as a JSON value (number/bool) without escaping.
`pdb:jsonarr` — dump of `^NS(i,n)` as a JSON array (`{"n":N,"…":[…]}`).
Used in `DEMSRV`/`INMSRV`.

## System: running binaries

### `shell:exec` — runs a system binary

    W $DEVICE("shell:exec", "python", "script.py", "arg1")

**Requires** `^CONFIG("shell_allow")` (list of allowed binaries; without it
**disabled** — fails closed). The first argument may carry a path
(absolute on Windows); the `.exe` is ignored when comparing with the allowlist.
Timeout in **seconds** (1..120).

`@stdin` as an argument: that argument is passed via STDIN instead of the command
line (limit ~32 KB on Windows; broken = empty POST). Used for large bodies
(batches of 120 externals = 68 KB).

**Output**: cap 32 MB (before 200 KB, it cut `/boot` in half).

**Measured cost**: 1.32 s per call (it starts Python every time) → that is why
`py:call` exists.

### `py:call` — hot Python per card (LUMEN SHM)

    W $DEVICE("py:call", "inmo", "carga", query, cuerpo, 115)

| argument | what it is |
|---|---|
| `tarjeta` | card name — configured in `^CONFIG("py_call")` |
| `metodo` | mode/path to serve |
| `query` | request query |
| `cuerpo` | body (may be large; goes over SHM) |
| `timeout` | optional, seconds |

**Card**: `^CONFIG("py_call") = "inmo=<bin>|<script>|…|<shm MB>"`, e.g.
`inmo=C:\…\python.exe|C:\LUMEN\inmo\inmo_puente.py|32`.

**How it works**: the Python process is started on first use and **reused**
(SPSC rings in mmap, 32 MB by default, no startup per request). Watchdog:
10 min without use → it shuts down; if it dies, it is relaunched.

`py:status` — state of the cards (live processes).

**Where it is used**: the 11 inmo routes (`BOOTSRV`, `CARGASRV`, `CRUCESRV`, …).

## System: native C/C++ extensions

### `ext:call` / `ext:list` / `ext:info`

    W $DEVICE("ext:call", "suma:suma", 2, 3)        → 5
    W $DEVICE("ext:list", "suma")                  → manifiesto (funciones)
    W $DEVICE("ext:info")                          → librerías cargadas

**Registry**: `^CONFIG("ext_<lib>") = <path to the .dll/.so>`; the functions are
resolved from the library (they are not declared one by one).
**Contract**: pure C — number→`long` (i64), string→`const char*`, list→`const long*`;
dispatch by arity 0..4.
**Security**: allowlist `^CONFIG("ext_allow")` (without it, disabled).

See `docs/research/IDEA-EXTENSIONES-C.md`.

## Files: `file:*`

`file:exists`, `file:size`, `file:leer`, `file:leer_json`, `file:escribir`,
`file:append`, `file:borrar`, `file:listar` — what in classic M was
OPEN/USE/READ/WRITE/CLOSE. Bridge for passing large arrays to the gpu device
(`file:gpu_upload` / `file:gpu_download`).
