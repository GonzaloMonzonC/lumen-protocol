# IDEAS — bibliotecas del protocolo y LUMEN en el navegador

[English](IDEAS-librerias-protocolo-y-wasm.md)

> Notas de Gonzalo, 28-dic-2026. Son **ideas para estudiar**, no decisiones.
> Se apuntan aquí para no perderlas; no hay nada implementado.

> **Nota (29-dic-2026).** La **idea 2 (WASM) ya está hecha**: `lumen-m-light` compila
> a `wasm32-unknown-unknown` y corre en el navegador (`lumen-wasm.cadences.app` tiene
> demo de voz, consola MVM con 75 devices, ejemplos y RAG; el wasm es
> `lumen_mlight_bg.wasm`). La **idea 1 (biblioteca Python del protocolo)** sigue sin
> hacer. Ver `architecture/M-LIGHT-WASM-JS.md` y `operations/build-wasm.md`.

## 1. Biblioteca compilada para Python (cliente del protocolo)

**La idea.** Hoy Python habla con el nodo por JSON (los `.py` del puente del
inmo: `inmo_puente.py`, `inmo_api.py`, `cruzar_py`, etc.). LUMEN tiene su propio
protocolo con **compresión de las claves** (el diccionario/compactado de nombres
de campo), y el propósito de fondo de LUMEN es que el dato viaje en ese formato,
no en JSON con las claves escritas enteras.

El detonante medido en la PoC inmobiliaria (`lumen-inmo`):

> **JSON tarda 18× más** que el mismo dato por el protocolo LUMEN — medido.

Consecuencias prácticas en la carga diaria:

| operación | cuánto |
|---|---|
| volcado de ~4.000 viviendas a JSON | ~1 vez al día, en la carga |
| cruces / rutinas en Python | cada rato (varias al día) |
| sobrecarga | la **serialización JSON** manda (18×) |

**Lo que se quiere.** Una **extensión compilada para Python** (como
`lumen_mlight.dll` / `lumen-pdb`, que ya existen nativos) que se hable con el
nodo **por el protocolo optimizado** y devuelva/tome datos ya convertidos, sin
pasar por JSON. Pensado como *cliente* del nodo: no solo "otro binding", sino la
vía de que un script Python convierta un lote de 4.000 registros en el formato
que el nodo entiende de una sola pasada.

**Preguntas a responder antes de construirlo:**

- ¿Cuánto del 18× es el JSON y cuánto es el IPC (proceso→proceso)? (Ya hay algo
  medido: hay que aislar las dos partes con el mismo dato.)
- ¿Cuánto rinde de verdad sobre TCP con compresión? (El protocolo comprime las
  *claves*; el **payload** y la latencia TCP no se tocan.) Esto hay que medirlo
  antes de prometer nada — la idea es "no peor", no "10×".
- ¿El binario ya existente (nativo) es el mismo lenguaje de wire, o hace falta
  un layer nuevo? (`lumen-m-light`/`lumen-pdb` ya hablan el protocolo; la
  pregunta es si hay una biblioteca de *wire* reutilizable o se acopla al nodo.)
- ¿Sale a cuenta frente a "empujar el JSON comprimido"? (alternativa barata).

**Bonus (fuera del alcance inmediato).** Si la biblioteca entiende el protocolo y
el nodo expone `/vm/verify` o similar, se abre la puerta a **ejecución remota de
Python** sobre el nodo — "otra historia" para cuando toque.

**Lo que NO es.** No es "otra nativa más": el objetivo es que la PoC inmobiliaria
deje de pagar 18× en cada carga/cruce. Si la medida dice que el cuello es TCP y
no JSON, la idea cambia a "compresión de payload".

## 2. LUMEN en el navegador (WASM) — el siguiente "inmo nodo"

**La idea.** Hoy la PoC de `lumen-inmo` es un front en JavaScript: el navegador
pinta, pero la lógica vive en el nodo (rutinas M) o en Python (puente). Se ha
pensado si el **motor LUMEN puede compilar a WASM** y correr en el navegador.

**Qué pasaría si se puede:**

- el navegador dejaría de hablar HTTP+JSON con el nodo y hablaría el propio
  protocolo LUMEN (con su compresión de claves);
- las **rutinas M** (`ESTADOSRV`, `GEMSRV`, ...) podrían ejecutarse en el
  cliente sobre una copia local de la PDB → menos idas y vueltas, sin servidor
  en cada pintada;
- sería un "**inmo nodo WASM**": el mismo nodo, embebido.

**Qué hay que pensar (y es mucho):**

- **Qué aporta de verdad.** Chrome/Firefox con JS viven en el navegador; ¿la
  ganancia es repartir la PDB en el cliente (offline, filtros/cruces locales) o
  pasar el protocolo por el cable? Si es solo "lUMEN en el navegador" sin
  resolver el *offline* o el coste de red, no se gana nada medible.
- **Tamaño de la PDB.** La PDB del inmo pesa ~1 GB en el nodo: no cabe. Sería
  un subconjunto (p.ej. un distrito, una búsqueda) o una vista ya agregada.
- **Límites en el navegador.** Memoria del tab (hoy 4 GB) y WASM sin mmap: hay
  que ver si el motor LMDB (que es mmap) tiene versión WASM, o si se usa la
  rama en memoria (`MemoryHost`) — que es la base perfecta para esto.
- **Ya hay base.** `lumen-m-light` tiene una rama `wasm` (constante
  `wasm_llm_fork`, `cfg!(target_arch = "wasm32")`): **el motor ya se pensó para
  WASM**. Ver cuánto falta.
- **Punto de partida honesto:** los `.m` de las rutas del inmo (25 rutinas)
  son cortos y sin etiquetas; un subconjunto sería plausible.

**Pregunta de fondo.** ¿Ejecutar LUMEN en el navegador aporta algo que no dé
JavaScript ya con una API optimizada? La respuesta honesta está por escribir, y
no se debe decidir antes de medir: (a) cuánto cuesta hoy cada pintada (ida y
vuelta al nodo), (b) qué operaciones se podrían hacer en local con las rutinas
M como WASM sin duplicar lógica en JS.

## Esbozo de orden (propuesta, no compromiso)

1. Medir el cuello real del 18× (JSON vs IPC vs TCP) — **barato, sin código
   nuevo**; decide si la idea 1 merece la pena.
2. Prueba mínima WASM de `lumen-m-light` (¿compila? ¿corre una rutina con
   `MemoryHost` en memoria?) — también sin tocar el inmo.
3. Solo si 1 y 2 dan números: biblioteca Python y luego el inmo-nodo WASM.
