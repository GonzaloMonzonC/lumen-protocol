# Voice demo: the cognitive loop, speaking

> `https://lumen-wasm.cadences.app/demo/voz/` is the reference implementation of a
> concrete idea: **the same engine that reasons decides what is said and by which path**,
> and a voice layer pronounces it with measured pauses. It is not a chatbot with voice
> bolted on: the M routine is what searches, decides and writes the answer; the voice
> just reads it.
>
> This document collects what is **measured** in that demo (2026-12-14). What has not been
> measured is not claimed.

[Español](DEMO-DE-VOZ_ES.md)

## What is in the loop

```
question → M routine (voz.m) → RAG in the browser (corpus.json → ^RAG)
        → model (node frontier → free chain) → ^VOZ("out")
        → voice director → speech engine
```

Three decisions that define the rest:

1. **All the reasoning lives in the M routine**, not in JavaScript. The host only paints,
   speaks and stores memory. Changing the demo's behaviour is editing `voz.m`.
2. **The voice invents nothing**: it reads `^VOZ("out")` after cleaning it (no chunk
   citations, no odd units, no node signature).
3. **It says which path it took** (`^VOZ("via")`): `rag+modelo`, `foco+modelo`,
   `mapa+modelo`, `regla`, `sin-documentar`, `rag-sin-modelo`. The chip shows it.

## The voice director

Ported from the ideas of `gen_director_audio.py` (the audiobooks). What could be brought over:

| audiobook idea | in the browser |
|---|---|
| real pauses between segments (0.35 s of measured silence) | timers: 520 ms between paragraphs, 420 ms after a title, 260 ms between list points |
| prosody per character (narrator −6 %, machine −4 %) | `rate`/`pitch` per block type; the first sentence of each block enters 5 % slower |
| two voices (narration and the book's machine) | `« »` quotes are read with **another voice** than the main one |
| `fix_tts`: numbers to words, acronyms expanded | `paraElOido()` + pronunciation dictionary |
| word-by-word emphasis (SSML) | **not possible**: `speechSynthesis` does not accept SSML |

Within a block the sentences are queued at once (chaining them with `onend` adds ~0.2 s
per sentence and it shows); between blocks there is silence.

## The ramp problem (and the `eco` trick)

On Windows, **every new utterance starts the audio device** and a ~100-200 ms ramp eats
the beginning: half a word is lost. Measured by ear by Gonzalo, not in a lab.

What did **not** work or was not enough: raising `max_tokens`, changing voice, queueing
at once, a `…` in front.

What **does** work, and is the project's solution: the audio is synthesised on the server
(Aura-2) and **400 ms of silence** is put **in front** — the ramp eats the silence. It is
the same as the audiobooks do, which is why nothing is lost there.

As a trick when using the browser voice (no network), there is the `eco` mode: the start
of the sentence is repeated so the ramp eats the **copy**. Whole short words («El El
digest…»), long ones by their first 4 letters.

> **Method warning:** this defect **does not reproduce in headless Chrome**. A bench was
> set up that counts words by `boundary` events and gives 21/21 in all modes, with and
> without separation. The ramp is audio/render: the judge is the ear.

## Pronunciation dictionary

`demo/voz/pronunciacion.json`: how each term of the corpus is **said**. 49 curated
entries. A script cannot decide it: `RAG` is said *rag* (a word) and `PDB` is said
*pe-de-be* (letters), and that is judgement.

`tools/diccionario_voz.py` walks the corpus and **proposes** candidates with frequency and
context (889 terms with ≥2 occurrences, classified as ACRONYM / CAMEL / DIGIT /
SEPARATED). False positives come out — `NO`, `GET`, `SET`, `VERIFICADO`, `MB` — which is
exactly why the dictionary is curated and not automatic.

House rules:

- acronyms pronounceable as a word → left as a word (`RAG`, `NAS`, `QUIC`, `MUMPS`);
- acronyms that are not → spelled out (`PDB`, `MVM`, `LLM`, `MCP`, `DDP`, `WASM`);
- proper names, Spanish-style (`Neferu` → *Neferú*, `Vallmoll` → *Vallmol*).

The replacement is **per token** and only affects what goes to the voice: on screen the
original is respected. It is applied the same to the browser engine and to the mp3.

Corrections made by ear (not by taste): `JSON` → *yeison*, `SQL` → *ese ku ele*,
`WASM` → *uve doble a ese eme*.

## Units and text for the ear

What is written and what is said **are not the same**:

| written | said |
|---|---|
| `5254 ms` | 5254 milisegundos |
| `4 MB` · `2 GB` · `500 kg` · `3 km` | 4 megas · 2 gigas · 500 kilos · 3 kilómetros |
| `30 €` · `40 %` | 30 euros · 40 por ciento |
| `2.5` | 2,5 (said *coma*) |
| `etc.` · `p. ej.` · `nº 3` · `A vs B` | etcétera · por ejemplo · número 3 · frente a |

And they are removed for the ear (not for the screen): `()`, `[]`, angle quotes and URLs.
The synthesiser **lingers** on `(` and `»`.

## The node signature

The node adds at the end of the text:

```
— modelo: deepseek-flash · 5254 ms (llamada 1003 ms · pacing 0 ms · PDB 795 ms)
```

It is a node datum, not the answer's: `sinFirma()` cuts it before painting, speaking and
recording. **Careful**: that signature ends in `)`, and a cut-sentence detector that looks
only at the last character will conclude the answer is complete. It happened to this demo:
answers stayed half a word short and the system did not notice.

## Cut answers

The token cap rules (400/800/700 by length) and a long answer is cut mid-sentence. The
demo **detects** it (does not end in `. ! ? … » " ) ]`, already without the signature) and
asks the model to **continue from the cut**, with the same engine that answered, up to
twice. On splicing, the overlap is removed (repeated chunk or duplicated word: «bien el»
+ «el pragmatismo» → «bien el pragmatismo»). The chip says `continuada ×N`.

## The report (deterministic)

Each turn is recorded (`lw_voz_log`, 50 turns) with: question, whole answer, path, tone,
model, total and model latency, calls, error, html, voice and utterances, and the cited
chunks with their % relative to the best of **that** turn.

`/demo/voz/informe.html` turns it into an **act** with three levels — summary, medium,
extensive — printable and downloadable as Markdown. **No model writes the report**: if a
datum is not in the record, it is not said.

### Narrative synthesis (MVM routine, optional)

The result remains deterministic; on top there is a **«redactar síntesis»** button which
is the only thing that calls a model, and **only when pressed** (on load, zero requests).

- The page computes the aggregates (turns, paths, cited documents, incidents, latency) and
  passes them in `^INF("datos")`.
- The routine **`informe.m`** (name `INF`) runs in the MVM (wasm), builds the prompt and
  asks for it by `$DEVICE("llm:call",…)`; it leaves `^INF("sintesis")` and `^INF("via")`.
- The prompt forbids inventing figures, documents or quotes: «if some datum is not in the
  list, do not mention it or estimate it».
- The JS **only paints** what the routine returns, with the note that it is from the
  model. If it does not answer, it says so and the deterministic act still stands.
- It goes in its own session (`X-Lumen-Session: informe-<ts>`) so the demo's history does
  not slip into the act. The worker forwards that header and allows the preflight.
- Measured: `_t_sintesis` 11/11 (zero calls on load, data = record, one call when pressed,
  the text cites the cited document) and `_t_informe` 20/20.

And a failure that came out when measuring it: `esDocumentada()` used `/rag|document/i`
and counted `sin-documentar` as documented — the «% with documentation» came out at
100 %; now it excludes «sin-documentar» and counts `rag`/`foco`/`mapa`.

## The core (`demo/voz/core/`)

The demo's logic is extracted in `lumen-wasm/demo/voz/core/`: ES modules without DOM with
injected dependencies (`almacen`, `memoria`, `cadena`, `motor`, `voz`, `sesion`, and the
`crearNucleo` facade). `index.html` only acts as interface (painting, modal, assistant,
profiles) and drops from ~2,394 to ~1,345 lines. Each module accepts a fake store and
`fetch`, so the core also runs in Node: `corpus/_t_nucleo.mjs` tests it without a browser
(23/23). The report uses the same shape: determinism and data in the JS, and the M routine
(`informe.m`) runs in the MVM.

## Profiles: the routine is the profile

The demo brings **seven factory routines** in `demo/voz/rutinas/` and a dropdown with two
groups: **De fábrica** (those seven) and **Tuyos** (the ones you save in `localStorage`).
Choosing one loads its `.m` into the editor, compiles it and tests it dry before using it.
The factory ones are not deleted; they are edited and restored.
[Updated 2026-12-29: the profiles are made-up people with names.]

| id | who it is | what changes respect to the factory one |
|---|---|---|
| `explica` | neutral | the original: what it is, how it works, what it is for |
| `vera` | Vera Lloret, purchasing auditor | 2nd critical round: reviews its answer against the chunks and removes the unsupported |
| `aurelio` | Aurelio Samper, architect at 20 years | demands file, function or figure with its source in brackets |
| `candela` | Candela Ríos, technology journalist | headline in 2 sentences + literal quote with date |
| `damian` | Damián Puga, workshop foreman | talks shop: does not leave any acronym untranslated |
| `rita` | Rita Sandoval, CTO of a rival startup | 2nd search with failure lenses: says what plays against |
| `nacho` | Nacho Beltrán, chief engineer of a ship | paints a form (`user:ask form:`) and answers for that case |

**A profile is not a parameter: it is an M file.** The host knows nothing about profiles; it
takes `rutinas/<id>.m` and puts it in the editor. Each routine decides how many times it
calls the model, whether it returns HTML, or whether it asks the user.
`rutinas/index.json` is only the dropdown's index (`id`, `nombre`, `desc`).

The harness (`corpus/_t_rutinas.mjs`, 21 checks) demands of all of them: they compile,
they write `^VOZ("out")` and `^VOZ("via")`, and they invent nothing. The rest —persona,
tone, rules— is free. Seven routines = seven files; not a line of JS changes between them.

### Asking the user (`user:ask`) — and the `""=0` trap

`$DEVICE("user:ask", "pregunta")` opens a **modal** and waits: the engine yields, the page
asks, you answer, and the routine carries on with the text in the variable.

```m
 I NF=0 D
 . S ASK1=$DEVICE("user:ask","¿Qué tamaño tiene tu empresa y dónde lo pondrías?")
 . I ASK1'="" S Q=Q_" (contexto del CTO: "_ASK1_")"
```

It works in wasm by **two** paths: `m_execute_async(…, llm_cb, user_cb)` (the loop is in
Rust and calls `user_cb(id, pregunta)`, which is what the voice demo uses), or the manual
loop `m_execute_resume` + `m_user_pending()` + `m_user_inject` (the ECOS `/play` pattern,
`askUserModal`, which gives total control over the modal).

**The trap, measured:** the guard cannot be `I ASK1=0`. In M-Light `""=0` is **false**
(not classic MUMPS), so with the variable empty the `IF` never enters and the modal does
not open — silently. `I ASK1=""`, `I ASK1'=""` or `I +ASK1=0` work. With `I ASK1=0` the
bench came out green in the `out` and `user:ask` was never called: only a bench that
counts **how many questions** catches it.

And after the yield the routine's **prologue is re-executed**: what has to survive a
`user:ask` or an `llm:call` goes in `^VOZ(...)`, not in a local `NEW`.

### Forms: `user:ask` with several questions and widgets

If the `user:ask` text starts with `form:` followed by a JSON, the page opens a **form**
(not the one-line question) and returns **the fields in JSON**:

```m
 S ESQ="form:{""title"":""antes de responder"",""fields"":[{""id"":""tam"",""label"":""¿Tamaño?"",""type"":""select"",""options"":[""1-10"",""11-50"",""51-200"",""+200""]},{""id"":""presu"",""label"":""Presupuesto"",""type"":""range"",""min"":0,""max"":5000,""default"":500}]}"
 S R=$DEVICE("user:ask",ESQ)
 ; R = {"tam":"11-50","presu":500}  -> se mete en el prompt tal cual
```

The schema accepts `title`, `sub` and `fields[]` with `id`, `label`, `type`, `options`,
`default`, `placeholder`, `required`, `pattern`, `min`, `max`, `step`. Types: `text`,
`textarea`, `select`, `radio`, `checkbox`, `range` (with visible value). `required` empty
or `pattern` that does not match block sending and mark the field. «Saltar» returns the
defaults (there is always an answer, it never hangs). It is resolved by
`demo/voz/form-modal.js` (7 checks in `corpus/_t_form.mjs`).

The CTO uses it in its first round: a single device call asks size, where and budget. Free
text (without `form:`) is still the modal from before.

### The asker's data is stored: it is not asked again

A profile does not ask anyone «how much does your company bill?» to talk about
documentation. The CTO asks **only what it does not yet know**, and what the user answers
stays in the **notes** (`^VOZ("nota",1..nNotas)`, which the host stores when the routine
writes `^VOZ("notaNueva")` and re-injects on each turn):

```
nota:  cto|tam=+200|donde=cpd|presu=2000
```

- If the three keys are in some note `cto|…`, it **does not open the form**: it puts them
  in the prompt as «datos ya sabidos».
- If any is missing, it asks (and with the answer it stores the note `cto|…`).
- If the user says «cambia mi tamaño», «otra vez lo del presupuesto» or «vuelve a
  preguntar» (`REASK`), then it does ask.
- If there are known data, the routine adds them to the prompt (`datos ya sabidos: …`) so
  the answer uses the context without asking again.

Bench: `_t_rutinas.mjs` — 1st time it asks, with notes it does not ask, with «cambia mi
tamaño» it does (25/25). The routines are still **loose files** in `demo/voz/rutinas/*.m`
that the host downloads from the server (`rutinas/index.json`); the profile is the file,
not a parameter.

### «¿Qué te parece LUMEN?» — opinion questions do not go to the RAG

Symptom: questions «qué te parece LUMEN» and the profile answers «fase 1 a medias, no hay
fase 2, si se pierde el corpus…» or «el wasm está 37 commits por detrás», critical and
exaggerated with any profile.

Cause: the search brings **technical notes with dates** —
`research/ddp-escenarios-estudio` («Estudio previo… 2026-11-24: hoy solo existe la mitad
de la fase 1») and `adr/ADR-009` («el .wasm publicado está viejo… 37 commits») — and the
model reads them as **today's state**. It is not a profile failure: it is the search (the
question is opinion, not documentation).

Fix in the routine, before `rag:query`:

```m
 S QM=$TR(Q,"abcdefghijklmnopqrstuvwxyz","ABCDEFGHIJKLMNOPQRSTUVWXYZ")
 S OPIN=0
 I $F(QM,"TE PARECE")!($F(QM,"QUE OPINAS"))!($F(QM,"QUE PIENSAS")) S OPIN=1
 I OPIN S R="",DOMQ=0,GEN=0
 I OPIN S P=P_" Es una pregunta de OPINION ... contesta con tu criterio de persona ..."
 I 'OPIN S R=$DEVICE("rag:query",Q,,4,,0)
```

- `via` becomes `opinion` (chip on the page: «opinión · sin buscar en la documentación»),
  `ctx` empty, no «no está documentado» warning.
- It **keeps searching** on normal questions: the bench checks it (`ctx > 200`).
- And an extra rule in the chunks prompt: a study/ADR/etc. speaks of its date, not of
  today; do not generalise it to all of LUMEN.

Bench: `_t_rutinas.mjs` — `opinion: via=opinion y sin trozos` + `pregunta normal: sigue
buscando` (25/25).

**The modal's suggestions** («secciones del documento» + questions from the model) call the
frontier and can take ~20 s: meanwhile the hint says so and the button is not blocked (it
says «otra vez»). If the frontier fails, they fall back to the document's sections with no
visible error.


## Known limits

- **Latency**: 6-14 s per answer on the free chain; the first turn after loading has
  reached 30 s (wasm boot + corpus). With the **frontier** there is already real
  streaming (see «/live» below): the first chunk arrives at ~1.3–2.9 s depending on the
  model's TTFT. The free chain has NO streaming: if it falls to it, the answer arrives
  whole.
- **Voice endpoint rate-limited per IP**: one answer is 3-4 requests (one per block) plus
  the preload; they are serialised with 700 ms apart and a 429 is retried (max 4 attempts
  per block) instead of degrading to the browser voice.
- **A single node** at the frontier; if it falls, everything goes to the free chain.
- **The ramp** is still there in the browser voice: `eco` mode mitigates it, does not
  eliminate it.
- **iOS Safari (iPhone)**: `speechSynthesis` demands **a gesture in the same tick**: if
  the `speak()` arrives after an `await` (the answer, from the network) or after a
  `setTimeout`, the permission expires and **it does not sound** — the filler was heard
  («a ver, déjame mirarlo…», which goes on the click) and then nothing. Fix in `core/voz.js`:
  `esIOS`, `armarSesionVoz()` (a silent `speak(' ')` inside the gesture — easy-speech's
  «reliable session»; it re-arms on every `pointerdown`/`keydown`) and `hablarNavegador`
  **starts synchronously on iOS** (without the `setTimeout(60)` used on desktop). In
  `/live`, too, the mic and the voice fight over the audio session: with the recogniser
  open (`continuous`) the voice does not sound, so **on iOS the mic is released while the
  voice sounds and resumed at the end** (`pausaMicro`; `onHablando`). Consequence: on iOS
  voice barge-in does not exist (the «Parar voz» button remains); on
  Chrome/Edge/Android it stays the same. VoiceOver (screen reader) reads `#resp` by
  `aria-live` — that does not depend on TTS and therefore it does sound.
  Bench: `_t_ios_voz.mjs` (simulated iPhone with UA + `ontouchend`, fake voice and
  recogniser): 5/5 in prod.

## What has NOT been done (and why)

- ~~**Streaming/live**~~: **DONE** (L1, 14–15 Dec 2026). See «/live» below.
- **Narrative synthesis of the report**: already done (routine `informe.m` + button, see
  above). The core is extracted (`demo/voz/core/`, I4) and `/live` uses it; the report
  does not yet live inside `/live`.

## /live — talking while it arrives (L1)

`/demo/voz/live/` uses the **same core** (`demo/voz/core/`) with the same routine `voz.m`
and the same memory; the only thing that changes is that the answer is requested with
`stream:true` and is painted and spoken **as it arrives**.

- **Node** (`lumen-mvm`): `handle_chat` receives the socket; with `stream:true` it asks
  the upstream with `llm_call_stream_json` (`minreq::send_lazy` + `leer_sse`) and
  re-emits over SSE with a `flush` per delta (`sse_cabecera` once on the first delta,
  `sse_delta`, `sse_fin` + `[DONE]`; at the end, as a delta, the footer «— modelo: …»).
  Fall to the next provider only if nothing has been emitted yet. Measured: 317 deltas in
  one turn, first at 5.6 s and last at 7.5 s (before trimming the boot).
- **Worker**: `stream:true` → returns the node's SSE body as is (no `r.json()`).
- **Core**: `cadena.responderFlujo(prompt, {tope, paso, alTrozo, primerByteMs, atascoMs,
  totalMs})` reads the SSE with `getReader()` and calls `alTrozo(delta, acumulado)`;
  `sesion.preguntar(entrada, {alTrozo, tiemposFlujo})` uses it. If the frontier fails
  before the first byte (HTTP != 200, network, or timeout) it **falls to the free chain**
  as the normal path; if it cuts mid-way it returns what was received marking the cut.
  Default maximum times: 45 s headers · 30 s stall · 150 s total (a hung node no longer
  leaves the page in «preguntando…»).
- **Measured boot** (node log, 14 Dec): with `lumen-ds-memory-plus` the `pre` was
  `memoria=2611 ms` of which `expansion=2513 ms` (`reescribe_consulta` = a whole model
  call before the main one) → first delta 4.2 s. Now the rewrite asks for
  `reasoning_effort:"none"`: **543 ms** (and the empty `finish=length` that gave
  «expansión fallida» disappears), `pre` 633 ms, first delta ~1.3–2.9 s depending on the
  TTFT. The rewrites are cached per question in the node (2nd time: 0 ms).
- **Page**: paints each delta; the **voice** only receives COMPLETE sentences
  (`hablarHasta` with `encolar`, `sinMuletilla`) and the queue on close; what has already
  been heard is painted in white, what is missing dimmed and a ▍ cursor while it sounds
  («live captions» style); `#estado` says the phase (pensando… / hablando… /
  escribiendo…). `?simple=1` uses `lumen-ds-memory` (no expansion); `?dicho=…` asks on
  load by itself.
- **Benches**: `_t_live` 9 · `_t_live_fondo` 16 (simulated TTS with per-sentence
  duration, captures, dictation without accents, stop voice, empty input, triple click =
  1 request, mobile) · `_t_live_mas` 21 (deep link, voice off, requested model, XSS by
  SSE, frontier 429 → free, click during the stream, hung node → cuts by `primerByteMs`
  and answers by free in 4.4 s) · `_t_nucleo` 34 (Node, with fake flows).
