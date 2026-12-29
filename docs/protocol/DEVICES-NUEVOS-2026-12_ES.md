# Devices nuevos (diciembre 2026)

[English](DEVICES-NUEVOS-2026-12.md)

Devices añadidos al motor entre el 25 y el 29 de diciembre de 2026. Formato según
`DEVICES-PLANTILLA.md`. El catálogo completo y auto-generado está en
`DEVICES-CATALOGO.md`.

## Datos: JSON sin escapar a mano

En M no hay forma de escapar JSON bien: `$TR` es 1-a-1 (spec MUMPS) y un bucle
char-a-char agotó la memoria en pruebas (61 KB → 65 MB). Estos devices hacen el
escape/modificación en Rust (serde).

### `json:set` — pone un campo en un JSON

    W $DEVICE("json:set", JSON, "estado_demanda", "Activa")

| argumento | tipo | qué es |
|---|---|---|
| `JSON` | texto | el documento JSON |
| `ruta` | texto | campo (`"a"`) o ruta con puntos/índices (`"a.b[2]"`) |
| `valor` | texto | `"true"`/`"false"` → bool · `"null"` → null · número → number · si no → string |

**Devuelve** el JSON nuevo. Si el JSON de entrada no parsea o la ruta no existe:
cadena vacía (**falla en silencio** — comprobar el resultado no vacío).

**OJO**: no crea arrays ni claves intermedias; el índice debe existir.

**Dónde se usa**: rutinas `DEMSTSRV`, `CAMBIOEST` (inmo).

### `json:del` — quita un campo

    W $DEVICE("json:del", JSON, "campo")

**Devuelve** el JSON sin ese campo (lo deja en `null`). Vacío si falla.

## Datos: leer globals como JSON

### `pdb:json` — un global como cadena JSON escapada

    W $DEVICE("pdb:json", "NS", "sub1", ["sub2", …])

**Devuelve** `{"ok":true,"ns":"NS","valor":"…"}` donde `valor` es la cadena
**escapada por Rust** (`\"`, `\\`), lista para meter entre comillas.
Con hijos y sin valor, concatena los subnodos (`$O`).
Con `"crudo"` como último argumento devuelve el valor sin escapar.

**Dónde se usa**: `RAGSRV` (inmo) para escapar el texto de los trozos.

### `pdb:jsonv` / `pdb:jsonarr`

`pdb:jsonv` — lee un global como valor JSON (número/bool) sin escapar.
`pdb:jsonarr` — dump de `^NS(i,n)` como array JSON (`{"n":N,"…":[…]}`).
Usado en `DEMSRV`/`INMSRV`.

## Sistema: ejecutar binarios

### `shell:exec` — ejecuta un binario del sistema

    W $DEVICE("shell:exec", "python", "script.py", "arg1")

**Requiere** `^CONFIG("shell_allow")` (lista de binarios permitidos; sin ella
**deshabilitado** — falla cerrado). El primer argumento puede ir con ruta
(absoluta en Windows); el `.exe` se ignora al comparar con la allowlist.
Timeout en **segundos** (1..120).

`@stdin` como argumento: ese argumento se pasa por STDIN en vez de por la línea
de comandos (límite ~32 KB en Windows; roto = POST vacío). Se usa para cuerpos
grandes (lotes de 120 externos = 68 KB).

**Salida**: tope 32 MB (antes 200 KB, cortaba `/boot` a medias).

**Coste medido**: 1,32 s por llamada (arranca Python cada vez) → por eso existe
`py:call`.

### `py:call` — Python caliente por tarjeta (LUMEN SHM)

    W $DEVICE("py:call", "inmo", "carga", query, cuerpo, 115)

| argumento | qué es |
|---|---|
| `tarjeta` | nombre de la tarjeta — configurada en `^CONFIG("py_call")` |
| `metodo` | modo/ruta a atender |
| `query` | query de la petición |
| `cuerpo` | cuerpo (puede ser grande; va por SHM) |
| `timeout` | opcional, segundos |

**Tarjeta**: `^CONFIG("py_call") = "inmo=<bin>|<script>|…|<shm MB>"`, p. ej.
`inmo=C:\…\python.exe|C:\LUMEN\inmo\inmo_puente.py|32`.

**Cómo funciona**: se arranca el proceso Python al primer uso y **se reutiliza**
(anillos SPSC en mmap, 32 MB por defecto, sin arranque por petición). Watchdog:
10 min sin uso → se apaga; si muere, se relanza.

`py:status` — estado de las tarjetas (procesos vivos).

**Dónde se usa**: las 11 rutas inmo (`BOOTSRV`, `CARGASRV`, `CRUCESRV`, …).

## Sistema: extensiones nativas C/C++

### `ext:call` / `ext:list` / `ext:info`

    W $DEVICE("ext:call", "suma:suma", 2, 3)        → 5
    W $DEVICE("ext:list", "suma")                  → manifiesto (funciones)
    W $DEVICE("ext:info")                          → librerías cargadas

**Registro**: `^CONFIG("ext_<lib>") = <ruta del .dll/.so>`; las funciones se
resuelven de la librería (no se declaran una a una).
**Contrato**: C puro — número→`long` (i64), cadena→`const char*`, lista→`const long*`;
dispatch por aridad 0..4.
**Seguridad**: allowlist `^CONFIG("ext_allow")` (sin ella, deshabilitado).

Ver `docs/research/IDEA-EXTENSIONES-C.md`.

## Ficheros: `file:*`

`file:exists`, `file:size`, `file:leer`, `file:leer_json`, `file:escribir`,
`file:append`, `file:borrar`, `file:listar` — lo que en M clásico era
OPEN/USE/READ/WRITE/CLOSE. Puente para pasar arrays grandes al device gpu
(`file:gpu_upload` / `file:gpu_download`).
