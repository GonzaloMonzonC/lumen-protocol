# M-Light en JavaScript/WASM: la API del motor en el navegador

[English](M-LIGHT-WASM-JS.md)

> El mismo intérprete `lumen-m-light` compilado a `wasm32-unknown-unknown`, con su
> envoltorio JavaScript. Es lo que usan **lumen-wasm** (la consola, el
> laboratorio, el RAG y la demo de voz) y cualquier página que quiera ejecutar M
> en la pestaña del usuario.

**Documentación completa y viva:** [lumen-wasm.cadences.app](https://lumen-wasm.cadences.app)
(código: [github.com/GonzaloMonzonC/lumen-wasm](https://github.com/GonzaloMonzonC/lumen-wasm), MIT).

Este documento es el **mapa**: qué exporta el módulo, cómo se ejecuta una rutina,
qué se puede y qué no. El detalle medido (tamaños, benchmarks, trampas) vive en
lumen-wasm y se enlaza abajo.

## Qué es

- **El motor, no una reimplementación.** Es el `lumen-m-light` de
  `lumen-protocol/implementations/rust/lumen-m-light`, compilado con
  `--no-default-features --features wasm`.
- **~1,4 MB de wasm** + glue JS (`lumen_mlight.js`) + tipos (`.d.ts`).
- **Sin backend**: no hay petición de red para ejecutar M. Los *devices* que
  necesitan red o modelo **ceden el turno** y los resuelve el host (la página).
- **Mismo resultado que el nativo**: el test de determinismo compara *digests*
  (ver [Determinismo](https://lumen-wasm.cadences.app/05-determinismo)).

## La API (lo que exporta el módulo)

| Función | Firma | Qué hace |
|---|---|---|
| `m_version` | `() -> string` | versión del motor |
| `m_compile` | `(codigo: string) -> Uint8Array` | compila M a bytecode; lanza si no compila |
| `m_execute` | `(compilado, globals_json) -> string` | ejecuta y devuelve **la salida** |
| `m_execute_raw` | `(compilado, globals_json) -> string` | igual, sin las ayudas del modo normal |
| `m_execute_ddp` | `(compilado, globals_json, ns_escribible) -> string` | ejecuta y devuelve **las escrituras** (⊃ DDP) |
| `m_execute_routines` | `(compilado, globals_json, rutinas_json) -> string` | añade rutinas para `D ^RUTINA` |
| `m_execute_routines_out` | `(compilado, globals_json, rutinas_json) -> string` | igual, devolviendo también la salida |
| `m_execute_async` | `(compilado, globals_json, rutinas_json, llm_cb?, user_cb?) -> Promise` | variante con callbacks para LLM y usuario |
| `m_execute_resume` | `(compilado, globals_json, state_json?) -> string` | reanuda tras inyectar una respuesta |

### El estado: un array, no un mapa

`globals_json` es una **lista** de entradas `{ns, subs, value}`:

```json
[{"ns": "Q", "subs": ["a"], "value": "7"}]
```

Eso es `^Q("a")=7`. Una global sin subíndices es `{"ns":"a","subs":[],"value":1}`.
Pasar un objeto `{...}` en vez de una lista da
`Parse globals JSON: invalid type: map, expected a sequence` (el primer tropiezo
de cualquiera que use la API).

### Leer un device desde M

```js
const comp = wasm.m_compile('W $DEVICE("rag:query","mi pregunta",,6,,0),!');
wasm.m_execute(comp, JSON.stringify(globals));   // globals = docs como ^RAG("doc",id,"texto")
```

### Ceder el turno (`yield`)

Si la rutina llama a un device que pide red o modelo (`llm:call`, `http:get`,
`user:ask`), **el motor cede** y el host hace la llamada. Con
`m_execute_async` se pasan callbacks; con `m_execute_resume` se inyecta la
respuesta. Es lo que permite que la lógica sea determinista y la red no bloquee
el intérprete.

## RAG en el navegador

`rag:query` **está en el wasm y responde**. El corpus es una global por trozo
(`S ^RAG("doc", id, "texto")=texto`) y se pasa como `globals`. **No hay índice**:
`rag:index:build` responde `sin LMDB: el índice no tiene dónde vivir` — el índice
vive en LMDB (disco). Consecuencia: en el navegador `rag:query` **recorre el
corpus** y puntúa con BM25. Para un corpus de unos cientos de trozos eso es más
rápido que montar un índice; con ~30 000 trozos la diferencia es de 283× y ahí
hace falta el nodo (`lumen-mvm`).

## Límites (medidos)

Ver [Límites](https://lumen-wasm.cadences.app/06-limites). Lo esencial:

- No compila / no existe en wasm: LMDB, hilos nativos, red en el motor (se hace
  en el host), ficheros del sistema.
- **Saltos (`G` a etiqueta) no hay**: usar bloques `D`. `F ... S ...` en la misma
  línea itera una sola vez. `[` (contiene) no existe → `$FIND`. `I`, `D`, `K`
  como nombres de variable están reservados.
- Tras reanudar de una cesión **se re-ejecuta el prólogo**: nada de contadores
  antes del `llm:call`.

## Dónde está cada cosa

| Tema | Dónde |
|---|---|
| La API del módulo, con ejemplos ejecutados | [lumen-wasm / 03-api](https://lumen-wasm.cadences.app/03-api) |
| Construirlo (`cargo … --features wasm`, trampas de build) | [lumen-wasm / 04-construir](https://lumen-wasm.cadences.app/04-construir) |
| Determinismo (wasm vs nativo, digests) | [lumen-wasm / 05-determinismo](https://lumen-wasm.cadences.app/05-determinismo) |
| Límites y tamaños | [lumen-wasm / 06-limites](https://lumen-wasm.cadences.app/06-limites) |
| La consola, el voicebot, el RAG y los perfiles en el navegador | [lumen-wasm / 02-en-el-navegador](https://lumen-wasm.cadences.app/02-en-el-navegador) |
| Qué es M-Light y dónde corre | [M-Light (MVM)](m-light_ES.md) |
| El motor en Rust | `implementations/rust/lumen-m-light` (este repo) |

## Related

- [M-Light (MVM) — el motor que decide](m-light_ES.md)
- [RAG en M-Light: de TF-IDF a búsqueda vectorial](RAG-EMBEDDINGS_ES.md)
- [Demo de voz — el bucle cognitivo hablando](DEMO-DE-VOZ.md)
