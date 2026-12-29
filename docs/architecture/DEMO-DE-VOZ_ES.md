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

## Perfiles: la rutina es el perfil

La demo trae **siete rutinas de fábrica** en `demo/voz/rutinas/` y un desplegable
con dos grupos: **De fábrica** (esas siete) y **Tuyos** (los que guardes en
`localStorage`). Elegir uno carga su `.m` en el editor, se compila y se prueba en
seco antes de usarlo. Los de fábrica no se borran; se editan y se restauran. [Actualizado 29-dic-2026: los perfiles son personas inventadas con nombre.]

| id | quién es | qué cambia respecto a la de fábrica |
|---|---|---|
| `explica` | neutro | la original: qué es, cómo funciona, para qué sirve |
| `vera` | Vera Lloret, auditora de compras | 2ª ronda crítica: revisa su respuesta contra los trozos y quita lo no sustentado |
| `aurelio` | Aurelio Samper, arquitecto a 20 años | exige fichero, función o cifra con su fuente entre paréntesis |
| `candela` | Candela Ríos, periodista de tecnología | titular en 2 frases + cita literal con fecha |
| `damian` | Damián Puga, encargado de taller | habla de taller: no suelta sigla sin traducir |
| `rita` | Rita Sandoval, CTO de una startup rival | 2ª búsqueda con lentes de fallo: dice lo que juega en contra |
| `nacho` | Nacho Beltrán, jefe de máquinas de un barco | pinta un formulario (`user:ask form:`) y responde para ese caso |

**Un perfil no es un parámetro: es un fichero M.** El host no sabe de perfiles; coge
`rutinas/<id>.m` y lo pone en el editor. Cada rutina decide cuántas veces llama al
modelo, si devuelve HTML, o si pregunta al usuario. `rutinas/index.json` es solo el
índice del desplegable (`id`, `nombre`, `desc`).

El harness (`corpus/_t_rutinas.mjs`, 21 checks) exige a todas: compilan, escriben
`^VOZ("out")` y `^VOZ("via")`, y no inventan. Lo demás —persona, tono, reglas— es
libre. Siete rutinas = siete ficheros; ninguna línea de JS cambia entre ellos.

### Preguntar al usuario (`user:ask`) — y la trampa de `""=0`

`$DEVICE("user:ask", "pregunta")` abre un **modal** y espera: el motor cede, la
página pregunta, tú respondes, y la rutina sigue con el texto en la variable.

```m
 I NF=0 D
 . S ASK1=$DEVICE("user:ask","¿Qué tamaño tiene tu empresa y dónde lo pondrías?")
 . I ASK1'="" S Q=Q_" (contexto del CTO: "_ASK1_")"
```

Funciona en wasm por **dos** caminos: `m_execute_async(…, llm_cb, user_cb)` (el
bucle está en Rust y llama a `user_cb(id, pregunta)`, que es lo que usa la demo de
voz), o el loop manual `m_execute_resume` + `m_user_pending()` + `m_user_inject`
(el patrón de ECOS `/play`, `askUserModal`, que da control total sobre el modal).

**La trampa, medida:** la guarda no puede ser `I ASK1=0`. En M-Light `""=0` es
**falso** (no es MUMPS clásico), así que con la variable vacía el `IF` nunca entra
y el modal no se abre — en silencio. Vale `I ASK1=""`, `I ASK1'=""` o `I +ASK1=0`.
Con `I ASK1=0` el banco salía verde en el `out` y el `user:ask` no llegaba a
llamarse: solo un banco que cuente **cuántas preguntas** lo caza.

Y tras la cesión se **re-ejecuta el prólogo** de la rutina: lo que tenga que
sobrevivir a un `user:ask` o a un `llm:call` va en `^VOZ(...)`, no en una
`NEW` local.

### Formularios: `user:ask` con varias preguntas y widgets

Si el texto del `user:ask` empieza por `form:` y a continuación va un JSON, la
página abre un **formulario** (no la pregunta de una línea) y devuelve **los
campos en JSON**:

```m
 S ESQ="form:{""title"":""antes de responder"",""fields"":[{""id"":""tam"",""label"":""¿Tamaño?"",""type"":""select"",""options"":[""1-10"",""11-50"",""51-200"",""+200""]},{""id"":""presu"",""label"":""Presupuesto"",""type"":""range"",""min"":0,""max"":5000,""default"":500}]}"
 S R=$DEVICE("user:ask",ESQ)
 ; R = {"tam":"11-50","presu":500}  -> se mete en el prompt tal cual
```

El esquema admite `title`, `sub` y `fields[]` con `id`, `label`, `type`,
`options`, `default`, `placeholder`, `required`, `pattern`, `min`, `max`, `step`.
Tipos: `text`, `textarea`, `select`, `radio`, `checkbox`, `range` (con valor
visible). `required` vacío o `pattern` que no casa bloquean el envío y marcan el
campo. «Saltar» devuelve los valores por defecto (siempre hay respuesta, nunca
cuelga). Lo resuelve `demo/voz/form-modal.js` (7 checks en `corpus/_t_form.mjs`).

El CTO lo usa en su primera vuelta: una sola llamada al device pide tamaño,
dónde y presupuesto. El texto libre (sin `form:`) sigue siendo el modal de antes.

### Los datos del que pregunta se guardan: no se re-preguntan

Un perfil no le pregunta a nadie «¿cuánto factura tu empresa?» para hablar de
documentación. El CTO pregunta **solo lo que aún no sabe**, y lo que responde el
usuario se queda en las **notas** (`^VOZ("nota",1..nNotas)`, que el host guarda
cuando la rutina escribe `^VOZ("notaNueva")` y re-inyecta en cada turno):

```
nota:  cto|tam=+200|donde=cpd|presu=2000
```

- Si las tres claves están en alguna nota `cto|…`, **no abre el formulario**:
  las mete en el prompt como «datos ya sabidos».
- Si falta alguna, pregunta (y con la respuesta guarda la nota `cto|…`).
- Si el usuario dice «cambia mi tamaño», «otra vez lo del presupuesto» o
  «vuelve a preguntar» (`REASK`), sí pregunta.
- Si hay datos sabidos, la rutina los añade al prompt (`datos ya sabidos: …`)
  para que la respuesta use el contexto sin volver a pedirlo.

Banco: `_t_rutinas.mjs` — 1ª vez pregunta, con notas no pregunta, con «cambia mi
tamaño» sí (25/25). Las rutinas siguen siendo **ficheros sueltos** en
`demo/voz/rutinas/*.m` que el host baja del servidor (`rutinas/index.json`); el
perfil es el fichero, no un parámetro.

### «¿Qué te parece LUMEN?» — las preguntas de opinión no van al RAG

Síntoma: preguntas «qué te parece LUMEN» y el perfil contesta «fase 1 a medias,
no hay fase 2, si se pierde el corpus…» o «el wasm está 37 commits por detrás»,
crítico y exagerado con cualquier perfil.

Causa: la búsqueda trae **avisos técnicos con fecha** — `research/ddp-escenarios-estudio`
(«Estudio previo… 2026-11-24: hoy solo existe la mitad de la fase 1») y
`adr/ADR-009` («el .wasm publicado está viejo… 37 commits») — y el modelo los lee
como **estado de hoy**. No es un fallo del perfil: es la búsqueda (la pregunta es
de opinión, no de documentación).

Arreglo en la rutina, antes del `rag:query`:

```m
 S QM=$TR(Q,"abcdefghijklmnopqrstuvwxyz","ABCDEFGHIJKLMNOPQRSTUVWXYZ")
 S OPIN=0
 I $F(QM,"TE PARECE")!($F(QM,"QUE OPINAS"))!($F(QM,"QUE PIENSAS")) S OPIN=1
 I OPIN S R="",DOMQ=0,GEN=0
 I OPIN S P=P_" Es una pregunta de OPINION ... contesta con tu criterio de persona ..."
 I 'OPIN S R=$DEVICE("rag:query",Q,,4,,0)
```

- `via` pasa a `opinion` (chip en la página: «opinión · sin buscar en la
  documentación»), `ctx` vacío, no se avisa de «no está documentado».
- **Sigue buscando** en preguntas normales: el banco lo comprueba (`ctx > 200`).
- Y una regla extra en el prompt de los trozos: un estudio/ADR/etc. habla de su
  fecha, no de hoy; no generalizarlo a todo LUMEN.

Banco: `_t_rutinas.mjs` — `opinion: via=opinion y sin trozos` +
`pregunta normal: sigue buscando` (25/25).

**Las sugerencias del modal** («secciones del documento» + preguntas del modelo)
llaman a la frontera y pueden tardar ~20 s: mientras tanto el hint lo dice y el
botón no se bloquea (pone «otra vez»). Si la frontera falla, caen a las secciones
del documento sin error visible.

## Límites conocidos

- **Latencia**: 6-14 s por respuesta en la cadena free; el primer turno tras cargar ha
  llegado a 30 s (arranque del wasm + corpus). Con la **frontera** ya hay streaming real
  (ver «/live» abajo): el primer trozo llega a ~1,3–2,9 s según el TTFT del modelo. La
  cadena free NO tiene streaming: si se cae a ella, la respuesta llega entera.
- **Endpoint de voz con límite por IP**: una respuesta son 3-4 peticiones (una por
  bloque) más la precarga; se serializan con 700 ms de separación y un 429 se reintenta
  (máx. 4 intentos por bloque) en vez de degradar a la voz del navegador.
- **Un solo nodo** en la frontera; si cae, todo va a la cadena free.
- **La rampa** sigue estando en la voz del navegador: el modo `eco` la mitiga, no la
  elimina.
- **iOS Safari (iPhone)**: el `speechSynthesis` exige **un gesto en el mismo tick**:
  si el `speak()` llega tras un `await` (la respuesta, que viene de la red) o tras un
  `setTimeout`, el permiso caduca y **no suena** — se oía el relleno («a ver, déjame
  mirarlo…», que va en el clic) y luego nada. Arreglo en `core/voz.js`: `esIOS`,
  `armarSesionVoz()` (un `speak(' ')` silencioso dentro del gesto — la «sesión
  confiable» de easy-speech; se re-arma en cada `pointerdown`/`keydown`) y
  `hablarNavegador` **arranca síncrono en iOS** (sin el `setTimeout(60)` que usa en
  escritorio). En `/live`, además, el micro y la voz pelean por la sesión de audio:
  con el reconocedor abierto (`continuous`) la voz no suena, así que **en iOS el
  micro se suelta mientras suena la voz y se reanuda al terminar** (`pausaMicro`;
  `onHablando`). Consecuencia: en iOS el barge-in por voz no existe (queda el botón
  «Parar voz»); en Chrome/Edge/Android sigue igual. VoiceOver (lector de pantalla)
  lee `#resp` por `aria-live` — eso no depende del TTS y por eso sí se oye.
  Banco: `_t_ios_voz.mjs` (iPhone simulado con UA + `ontouchend`, voz y reconocedor
  de mentira): 5/5 en prod.

## Lo que NO se ha hecho (y por qué)

- ~~**Streaming/live**~~: **HECHO** (L1, 14–15 dic 2026). Ver «/live» abajo.
- **Síntesis narrativa del informe**: ya hecha (rutina `informe.m` + botón, ver arriba). El
  core está extraído (`demo/voz/core/`, I4) y `/live` lo usa; el informe aún no vive
  dentro de `/live`.

## /live — hablar mientras llega (L1)

`/demo/voz/live/` usa el **mismo core** (`demo/voz/core/`) con la misma rutina `voz.m` y
la misma memoria; lo único que cambia es que la respuesta se pide con `stream:true` y se
pinta y se habla **según llega**.

- **Nodo** (`lumen-mvm`): `handle_chat` recibe el socket; con `stream:true` pide al
  upstream con `llm_call_stream_json` (`minreq::send_lazy` + `leer_sse`) y reemite por
  SSE con `flush` por delta (`sse_cabecera` una vez al primer delta, `sse_delta`,
  `sse_fin` + `[DONE]`; al final, como delta, el pie «— modelo: …»). Caída al siguiente
  proveedor solo si aún no se emitió nada. Medido: 317 deltas en un turno, primero a
  5,6 s y último a 7,5 s (antes de recortar el arranque).
- **Worker**: `stream:true` → devuelve el cuerpo SSE del nodo tal cual (nada de `r.json()`).
- **Core**: `cadena.responderFlujo(prompt, {tope, paso, alTrozo, primerByteMs, atascoMs,
  totalMs})` lee el SSE con `getReader()` y llama a `alTrozo(delta, acumulado)`;
  `sesion.preguntar(entrada, {alTrozo, tiemposFlujo})` lo usa. Si la frontera falla antes
  del primer byte (HTTP != 200, red, o límite de tiempo) **cae a la cadena free** como el
  camino normal; si corta a mitad devuelve lo recibido marcando el corte.
  Tiempos máximos por defecto: 45 s cabeceras · 30 s de atasco · 150 s totales (un nodo
  colgado ya no deja la página en «preguntando…»).
- **Arranque medido** (log del nodo, 14-dic): con `lumen-ds-memory-plus` el `pre` era
  `memoria=2611 ms` de los que `expansion=2513 ms` (`reescribe_consulta` = una llamada
  entera al modelo antes de la principal) → primer delta 4,2 s. Ahora la reescritura pide
  `reasoning_effort:"none"`: **543 ms** (y desaparece el `finish=length` vacío que daba
  «expansión fallida»), `pre` 633 ms, primer delta ~1,3–2,9 s según el TTFT. Las
  reescrituras se cachean por pregunta en el nodo (2.ª vez: 0 ms).
- **Página**: pinta cada delta; la **voz** solo recibe frases COMPLETAS (`hablarHasta` con
  `encolar`, `sinMuletilla`) y la cola al cerrar; lo ya oído se pinta en blanco, lo que
  falta atenuado y un cursor ▍ mientras suena (estilo «live captions»);
  `#estado` dice la fase (pensando… / hablando… / escribiendo…). `?simple=1` usa
  `lumen-ds-memory` (sin expansión); `?dicho=…` pregunta sola al cargar.
- **Bancos**: `_t_live` 9 · `_t_live_fondo` 16 (TTS simulado con duración por frase,
  capturas, dictado sin acentos, parar voz, entrada vacía, triple clic = 1 petición,
  móvil) · `_t_live_mas` 21 (deep link, voz apagada, modelo pedido, XSS por SSE, frontera
  429 → free, clic durante el stream, nodo colgado → corta por `primerByteMs` y contesta
  por free en 4,4 s) · `_t_nucleo` 34 (Node, con flujos de mentira).
