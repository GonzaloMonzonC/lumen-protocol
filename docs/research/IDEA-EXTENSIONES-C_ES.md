# Extensiones nativas C/C++ en el MVM — diseño (28-dic-2026)

[English](IDEA-EXTENSIONES-C.md)

> **Estado: implementado (fases 0, 1 y 3 ✅)**. El device `ext:*` existe
> (`ext:call`, `ext:list`, `ext:info` en `lumen-m-light/src/ext.rs`), y su
> `ext:info` se ve en el `/health` del nodo (campo `ext`) y en el `/panel`
> (tarjeta «Librerias nativas (ext)»).
>
> Queda **fase 2** (usar UN gap real medible: Vulkan/OpenBLAS/numpy…): es
> *posible*, no requisito — se elige cuando haya una necesidad medida.
> Ver «Plan».

## Qué es

Que el MVM pueda **cargar librerías nativas (`.dll`/`.so`) y llamar sus funciones
desde M**, con el mismo modelo de seguridad que el resto de devices.

No es «compilar M a C»: es **abrir la puerta al ecosistema nativo** (CUDA,
OpenBLAS, ffmpeg, tesseract, libvips, GEOS, openssl, sqlite-vec…). Lo que hoy
sólo se alcanza «colgándose» de Python, aquí se llama directamente.

**La unidad pública es la LIBRERÍA, no la función.** No se registra un «método»
por función (eso limitaría y multiplicaría el trabajo): se registra la librería
y sus funciones se resuelven de la propia librería.

## Sintaxis M

```
$DEVICE("ext:info")                      -> JSON: librerías cargadas (nombre, ruta, hora)
$DEVICE("ext:info", "cuda")              -> JSON: una librería
$DEVICE("ext:list", "cuda")              -> JSON: funciones que declara (lumen_ext_info)
$DEVICE("ext:call", "cuda:score", a, b)  -> llama a la función
```

El nombre en M es `"<libreria>:<funcion>"`: la librería es el namespace.

## El contrato de llamada: C puro con args y punteros (decisión 28-dic-2026)

Lo que el usuario pidió: **C puro con args y punteros**, la de los viejos
tiempos. Se le llama directamente, sin JSON en medio:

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

Reglas de la ABI:

| valor M        | en C                                            |
|----------------|-------------------------------------------------|
| número         | `long` (i64)                                    |
| cadena         | `const char*` (CString, NUL final; libera el MVM) |
| lista de números | `const long*` + longitud aparte               |
| retorno        | `long` (0 = ok, ≠0 = error con texto del MVM)    |

- Sin descriptor de firma por función: la extensión conoce (es C, tipado
  estático); el M llama y si se equivoca de aridad/tipo, el que revienta es el
  que llamó. **El MVM sólo valida la aridad** que declara la función.
- Las funciones **se declaran** en `lumen_ext_info` (ver abajo) para que `ext:list`
  y el panel sepan qué hay; no hace falta para llamar (el `libloading` resuelve
  por nombre del símbolo).
- **No hay JSON en el bucle**: es lo que se pidió. (El JSON sigue siendo el
  contrato de `ffi.rs` y de los devices, pero no de `ext:`.)

### `lumen_ext_info`

Un símbolo opcional y **de datos** (no de código), que la librería exporta:

```c
__declspec(dllexport) const char *lumen_ext_info(void) {
    return "{\"nombre\":\"suma\",\"version\":\"1.0\",\"funciones\":[\"suma\",\"dot\"]}";
}
```

`ext:list` lo llama si existe; si no, contesta que la librería no se describe.
Es un *manifiesto*: no se requiere para llamar.

## Seguridad (decisión 28-dic-2026: allowlist, lo más eficiente)

Mismo modelo que `shell:exec` (`shell_allow`), sin inventar nada:

| capa | regla |
|---|---|
| **allowlist** | `^CONFIG("ext_allow")` = `"suma,cuda,openblas"`. **Sin esta clave el device está deshabilitado.** Se compara por nombre de librería (la clave de `^CONFIG("ext_<nombre>")`). |
| **ruta** | `^CONFIG("ext_suma")` = `C:\LUMEN\ext\suma.dll`. La ruta la pone **el administrador del nodo**; el llamante nace nunca la da. |
| **sandbox** | con `host.sandbox == true` (endpoint público), `ext:*` **prohibido** (patrón ya existente: `sandbox` desabilita todos los devices). |

**Lo que no se puede eliminar**: un fallo de la extensión (segfault) mata el
nodo entero (con `shell:exec` moría el hijo). Es el precio de ir in-process y
se documenta: las extensiones de producción se escriben con cuidado y se
prueban desacopladas.

## Ciclo de vida

- **Lazy**: en el primer `ext:call` se abre la librería (`libloading::Library::new`).
- **Se cachea** el handle en un `OnceLock<Mutex<HashMap<String, Library>>>`
  (patrón `GpuCore` / `vec`).
- **No se descarga nunca** (descargar un DLL en caliente es crash seguro).
- `ext:info` da las cargadas: para el panel y para el `/estado` del nodo.

## Binarios por arquitectura (estudio — 28-dic-2026)

Las extensiones son código nativo: **un `.dll` es específico de SO y de
arquitectura**. Lo bueno: el ecosistema ya publica binarios para «casi todo».

| destino | quién lo publica |
|---|---|
| **Windows x64** | CUDA (nvcc/msvc), OpenBLAS (releases oficiales), ffmpeg (gyan.dev), tesseract, libvips (vcpkg), GEOS (OSGeo4W), openssl (slproweb) |
| **Linux ARM (nodo)** | Debian/Ubuntu ARM: `libopenblas0`, `libtesseract5`, `libvips42`, `libgeos-c1`, `libssl3` — paquetes `.so` de distro |
| **Linux x64** | idem, más CUDA |

**Lo que NO hay que hacer**: compilar extensiones en los nodos. El patrón real
es: *el administrador pone el binario donde el nodo lo espera* (`^CONFIG("ext_<n>")`).
Si el nodo es ARM y la librería da binario ARM (lo normal), se copia y ya.

**Lo que falta y hay que estudiar**, si el camino merece la pena:

1. **El inventario de lo que hay** (este documento: qué librerías tienen binario
   para Windows x64 y para Linux ARM, y qué versiones).
2. **El caso raro**: ¿hay librerías con binario sólo para x64 y el nodo es ARM?
   ahí sí se compila (en tu máquina, y se copia el resultado).

## Los gaps que llenaría (con criterio)

| gap hoy | librería nativa |
|---|---|
| GPU genérica (`gpu:*` tiene 4 ops fijas) | CUDA / OpenCL / Vulkan compute |
| álgebra (hoy vía Python/numpy = 300 MB) | OpenBLAS |
| OCR de fichas PDF | tesseract / poppler |
| imágenes de anuncios | libvips / ImageMagick |
| vídeo/audio | ffmpeg |
| vectores (RAG) | sqlite-vec / faiss (C) |
| geometría | GEOS |

## Riesgos

1. **Segfault = nodo caído** (no hay sandbox de proceso).
2. **Específico de arquitectura**: no es «escribe una vez, corre en todas» —
   eso es lo que da Python, y aquí se pierde.
3. **Seguridad**: con allowlist el nodo puede ejecutar código nativo, sólo el
   administrador decide qué.
4. **Mantenimiento**: cada extensión es C que alguien mantiene y recompila.
5. **Orden**: `ext:` es **complemento** de `py:call`+SHM (las rutas de negocio en
   Python), no sustituto.

## Plan

- **Fase 0** (este documento) — ✅.
- **Fase 1** — device mínimo: `ext:call` + `ext:info` + `ext:list` con una
  librería trivial (`suma`) compilada y una rutina M que la llame. Sin tocar lo
  existente. — **✅ hecho (28-dic-2026)**: los tres `ext:call` / `ext:list` /
  `ext:info` están en `lumen-m-light/src/ext.rs` (device `ext` en `host.rs`),
  con allowlist `^CONFIG("ext_allow")` y ruta `^CONFIG("ext_<lib>")`. NO
  compila en wasm (dlopen) → `#[cfg(not(target_arch = "wasm32"))]`.
- **Fase 2** — UN gap real y medible (sugerencia: OpenBLAS o CUDA para el bucle
  del cruce). **pendiente**.
- **Fase 3** — `ext:info` en el `/estado` del nodo y en el panel. — **✅ hecho
  (29-dic-2026)**: `/health` expone `"ext"` (`lumen_mlight::ext::ext_info`) y el
  `/panel` pinta la tarjeta «Librerias nativas (ext)»; feature `dll` añadido a
  `lumen-mvm` (sin él `ext:*` no existía en el nodo). Verificado con el binario
  en :8199: `/health` → `"ext":"{}"`, `/panel` → «ninguna libreria cargada».

## Tabla de decisiones (28-dic-2026)

| pregunta | decisión |
|---|---|
| unidad pública | **la librería** (no el método) |
| contrato | **C puro con args y punteros** (sin JSON en el bucle) |
| seguridad | **allowlist** (`^CONFIG("ext_allow")`) — lo más eficiente, igual que `shell_allow` |
| sandbox | `ext:*` prohibido en nodo público |
| binarios | se ponen por arquitectura (estudio de inventario, abajo) |
