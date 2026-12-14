# Demo de voz: el bucle cognitivo hablando

> `https://lumen-wasm.cadences.app/demo/voz/` es la implementación de referencia de una
> idea concreta: **el mismo motor que razona decide qué se dice y por qué camino**, y una
> capa de voz lo pronuncia con pausas medidas. No es un chatbot con voz encima: la rutina
> M es la que busca, decide y escribe la respuesta; la voz solo la lee.
>
> Este documento recoge lo que está **medido** en esa demo (14-dic-2026). Lo que no se ha
> medido no se afirma.

## Qué hay en el bucle

```
pregunta → rutina M (voz.m) → RAG en el navegador (corpus.json → ^RAG)
        → modelo (frontera del nodo → cadena free) → ^VOZ("out")
        → director de voz → motor de habla
```

Tres decisiones que definen el resto:

1. **Todo el razonamiento vive en la rutina M**, no en JavaScript. El host solo pinta,
   habla y guarda memoria. Cambiar el comportamiento de la demo es editar `voz.m`.
2. **La voz no inventa nada**: lee `^VOZ("out")` después de limpiarla (sin citas de trozo,
   sin unidades raras, sin la firma del nodo).
3. **Se dice por qué camino se fue** (`^VOZ("via")`): `rag+modelo`, `foco+modelo`,
   `mapa+modelo`, `regla`, `sin-documentar`, `rag-sin-modelo`. El chip lo enseña.

## El director de voz

Portado de las ideas de `gen_director_audio.py` (los audiolibros). Lo que se pudo traer:

| idea del audiolibro | en el navegador |
|---|---|
| pausas reales entre segmentos (0,35 s de silencio medido) | temporizadores: 520 ms entre párrafos, 420 ms tras un título, 260 ms entre puntos de lista |
| prosodia por personaje (narradora −6 %, máquina −4 %) | `rate`/`pitch` por tipo de bloque; la primera frase de cada bloque entra un 5 % más lenta |
| dos voces (narración y máquina del libro) | las citas `« »` se leen con **otra voz** distinta de la principal |
| `fix_tts`: números a palabras, siglas expandidas | `paraElOido()` + diccionario de pronunciación |
| énfasis palabra a palabra (SSML) | **no se puede**: `speechSynthesis` no acepta SSML |

Dentro de un bloque las frases se encolan de golpe (encadenarlas con `onend` mete ~0,2 s
por frase y se nota); entre bloques sí hay silencio.

## El problema de la rampa (y el truco `eco`)

En Windows, **cada locución nueva arranca el dispositivo de audio** y una rampa de
~100-200 ms se come el principio: se pierde media palabra. Medido de oído por Gonzalo,
no en laboratorio.

Lo que **no** funcionó o no bastó: subir el `max_tokens`, cambiar de voz, encolar de
golpe, un `…` delante.

Lo que **sí** funciona, y es la solución del proyecto: el audio se sintetiza en el
servidor (Aura-2) y se le mete **400 ms de silencio delante** — la rampa se come el
silencio. Es lo mismo que hacen los audiolibros, por eso allí no se pierde nada.

Como truco cuando se usa la voz del navegador (sin red), existe el modo `eco`: se repite
el arranque de la frase para que la rampa se coma la **copia**. Palabras cortas enteras
(«El El digest…»), largas por sus 4 primeras letras.

> **Aviso de método:** este defecto **no se reproduce en Chrome headless**. Se montó un
> banco que cuenta palabras por eventos `boundary` y da 21/21 en todos los modos, con y
> sin separación. La rampa es de audio/render: el juez es el oído.

## Diccionario de pronunciación

`demo/voz/pronunciacion.json`: cómo se **dice** cada término del corpus. 49 entradas
curadas. No lo decide un script porque no se puede: `RAG` se dice *rag* (palabra) y `PDB`
se dice *pe-de-be* (letras), y eso es criterio.

`tools/diccionario_voz.py` recorre el corpus y **propone** candidatos con frecuencia y
contexto (889 términos con ≥2 apariciones, clasificados en SIGLA / CAMEL / DIGITO /
SEPARADO). Entre ellos salen falsos positivos —`NO`, `GET`, `SET`, `VERIFICADO`, `MB`—
que es exactamente la razón de que el diccionario sea curado y no automático.

Reglas de la casa:

- siglas pronunciables como palabra → se dejan en palabra (`RAG`, `NAS`, `QUIC`, `MUMPS`);
- siglas que no → se deletrean (`PDB`, `MVM`, `LLM`, `MCP`, `DDP`, `WASM`);
- nombres propios, a la española (`Neferu` → *Neferú*, `Vallmoll` → *Vallmol*).

El reemplazo es **por token** y solo afecta a lo que va a la voz: en pantalla se respeta
el original. Se aplica igual al motor del navegador y al mp3.

Correcciones hechas de oído (no por gusto): `JSON` → *yeison*, `SQL` → *ese ku ele*,
`WASM` → *uve doble a ese eme*.

## Unidades y texto para el oído

Lo que se escribe y lo que se dice **no son lo mismo**:

| se escribe | se dice |
|---|---|
| `5254 ms` | 5254 milisegundos |
| `4 MB` · `2 GB` · `500 kg` · `3 km` | 4 megas · 2 gigas · 500 kilos · 3 kilómetros |
| `30 €` · `40 %` | 30 euros · 40 por ciento |
| `2.5` | 2,5 (se dice *coma*) |
| `etc.` · `p. ej.` · `nº 3` · `A vs B` | etcétera · por ejemplo · número 3 · frente a |

Y se quitan para el oído (no para la pantalla): `()`, `[]`, comillas angulares y URLs.
El sintetizador se queda **muy pausado** en `(` y en `»`.

## La firma del nodo

El nodo añade al final del texto:

```
— modelo: deepseek-flash · 5254 ms (llamada 1003 ms · pacing 0 ms · PDB 795 ms)
```

Es un dato del nodo, no de la respuesta: `sinFirma()` la corta antes de pintar, de hablar
y de registrar. **Cuidado**: esa firma acaba en `)`, y un detector de frases cortadas que
mire solo el último carácter concluirá que la respuesta está completa. Le pasó a esta
demo: las respuestas se quedaban a media palabra y el sistema no lo notaba.

## Respuestas cortadas

El tope de tokens manda (400/800/700 según longitud) y una respuesta larga se corta a
media frase. La demo lo **detecta** (no acaba en `. ! ? … » " ) ]`, ya sin la firma) y
pide al modelo que **continúe desde el corte**, con el mismo motor que respondió, hasta
dos veces. Al empalmar se quita el solape (trozo repetido o la palabra duplicada:
«bien el» + «el pragmatismo» → «bien el pragmatismo»). El chip dice `continuada ×N`.

## El informe (determinista)

Cada turno se registra (`lw_voz_log`, 50 turnos) con: pregunta, respuesta íntegra, vía,
tono, modelo, latencia total y del modelo, llamadas, error, html, voz y locuciones, y los
trozos citados con su % respecto al mejor de **ese** turno.

`/demo/voz/informe.html` lo convierte en un **acta** con tres niveles —resumen, medio,
extenso— imprimible y descargable en Markdown. **Ningún modelo redacta el informe**: si
un dato no está en el registro, no se dice.

### La síntesis narrativa (rutina MVM, opcional)

El resultado sigue siendo determinista; encima hay un botón **«redactar síntesis»** que
es lo único que llama a un modelo, y **solo al pulsarlo** (al cargar, cero peticiones).

- La página calcula los agregados (turnos, vías, documentos citados, incidencias,
  latencia) y los pasa en `^INF("datos")`.
- La rutina **`informe.m`** (nombre `INF`) corre en el MVM (wasm), arma el prompt y lo
  pide por `$DEVICE("llm:call",…)`; deja `^INF("sintesis")` y `^INF("via")`.
- El prompt prohíbe inventar cifras, documentos o citas: «si algún dato no está en la
  lista, no lo menciones ni lo estimes».
- El JS **solo pinta** lo que devuelve la rutina, con la nota de que es del modelo. Si
  no responde, lo dice y el acta determinista sigue valiendo.
- Va en sesión propia (`X-Lumen-Session: informe-<ts>`) para que el historial de la
  demo no se cuele en el acta. El worker reenvía esa cabecera y admite el preflight.
- Medido: `_t_sintesis` 11/11 (cero llamadas al cargar, datos = registro, una llamada al
  pulsar, el texto cita el documento citado) y `_t_informe` 20/20.

Y un fallo que salió al medirlo: `esDocumentada()` usaba `/rag|document/i` y contaba
`sin-documentar` como documentado —el «% con documentación» salía al 100 %—; ahora
excluye «sin-documentar» y cuenta `rag`/`foco`/`mapa`.

## El núcleo (`demo/voz/core/`)

La lógica de la demo está extraída en `lumen-wasm/demo/voz/core/`: ES modules sin DOM con
dependencias inyectadas (`almacen`, `memoria`, `cadena`, `motor`, `voz`, `sesion`, y la
fachada `crearNucleo`). `index.html` solo hace de interfaz (pintar, modal, asistente,
perfiles) y baja de ~2.394 a ~1.345 líneas. Cada módulo acepta un almacén y un `fetch`
de mentira, así que el núcleo corre también en Node: `corpus/_t_nucleo.mjs` lo prueba sin
navegador (23/23). El informe usa la misma forma: determinismo y datos en el JS, y la
rutina M (`informe.m`) corre en el MVM.

## Límites conocidos

- **Latencia**: 6-14 s por respuesta en la cadena free; el primer turno tras cargar ha
  llegado a 30 s (arranque del wasm + corpus). El primer token de la cadena free llega a
  659 ms de mediana, pero el nodo acumula y suelta a los ~7 s: sin streaming real.
- **Endpoint de voz con límite por IP**: una respuesta son 3-4 peticiones (una por
  bloque) más la precarga; se serializan con 700 ms de separación y un 429 se reintenta
  (máx. 4 intentos por bloque) en vez de degradar a la voz del navegador.
- **Un solo nodo** en la frontera; si cae, todo va a la cadena free.
- **La rampa** sigue estando en la voz del navegador: el modo `eco` la mitiga, no la
  elimina.

## Lo que NO se ha hecho (y por qué)

- **Streaming/live**: exige tocar el worker del nodo para reemitir trozos y manejar texto
  a medias; se aparcó a propósito hasta tener el core extraído y el informe cerrado.
- **Síntesis narrativa del informe**: ya hecha (rutina `informe.m` + botón, ver arriba);
  lo que falta es la **extracción del core** para que el informe pueda vivir también en
  el `/live` sin duplicar el arnés.
