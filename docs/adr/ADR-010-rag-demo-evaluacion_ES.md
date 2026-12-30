# ADR-010 — El RAG de la demo de voz: enumerar, medir y no degradar

[English](ADR-010-rag-demo-evaluacion.md)

**Estado:** propuesto · 19-dic-2026 · se ejecuta **una pieza a la vez**, cada una con
su banco y su medida antes de entrar
**Contexto previo:** ADR-006 (foro), ADR-007 (cifrado), demo de voz `lumen-wasm`

## El problema

La demo de voz (`lumen-wasm/demo/voz`) ya responde con RAG y cita fuentes, y desde
el 17-19-dic tiene palancas medidas: cabecera por trozo, re-rank por estado
(`vigente 1.10 · aceptada 1.05 · propuesta 0.85`), expansión acotada, subconsultas
por partes, rama LISTA e índice por carpeta. Pero la sesión del 19-dic dejó a la
vista **seis techos** que no se arreglan con otra vuelta de tuerca en `voz.m`:

1. **El motor no sabe enumerar ni filtrar.** `rag:query` devuelve **como máximo 20
   líneas** aunque se pida k=32 o k=60: de los 9 documentos ADR sólo entraron 7 en
   el top-20 (ADR-002 y ADR-008 quedaron fuera). Y el **filtro** medido por el 2º
   argumento (`"adr/"`) devolvió **0 líneas**, cuando el contrato de `serve.rs`
   (comentario `filtro_de_scope`, líneas 1229-1255) dice que es una lista de
   **prefijos de id** en dialecto `a|b`. Una de las dos cosas está mal y no está
   probada.
2. **Los README/INDEX de sección no están en el corpus** (se excluyen a propósito:
   son menús que ganaban BM25 y arruinaban respuestas). El listado de una familia
   se resolvió con un parche bueno — un trozo sintético `<carpeta>/_indice#0` con
   una línea por documento (6 carpetas, 760 trozos / 123 docs) — pero un índice
   debe ser **dato**, no sustituto de que el motor sepa listar.
3. **El corpus es TF-IDF.** Existe el diseño de búsqueda vectorial
   (`rag-embeddings`, `rag-mvm-nativa`) y embeddings locales medidos; no está
   integrado en la demo ni comparado contra el banco.
4. **No hay evaluación continua.** Cada palanca se mide a mano; en la ronda de
   agentes del 17-dic apareció una regresión real (#24 smith, la expansión plena) y
   se detectó por casualidad. Sin banco fijo con métricas y controles, todo lo
   demás se degrada en silencio.
5. **Voz: la continuación no se dispara en flujo.** Medido 19-dic en prod: la
   respuesta a «hablame de los doc ADR, haz una lista…» se corta a mitad de frase
   («El ADR-004 (7-dic-2026, vigente) es «» con `1 llamada(s)` y sin chip
   `continuada ×N`), pese a que `cadena.js` ya la encadena en `responder` y en
   flujo y ya pide ≥800 tokens (con 500 la frontera daba 502). Sonda directa al
   worker: `max_tokens:1400` + texto largo → `finish_reason:"length"` a **≈992
   tokens**: el proveedor capa en torno a **1024**. Y el chip `/600` es la **cuota
   diaria de llamadas** (KV `CUOTA`, `ip:<ip>:<día>`), no tokens.
6. **La cadena es a mano**: corpus → bancos → `site_gen` → deploy → verificar. El
   corpus ya quedó desfasado una vez (17-dic) y no hay forma de saber si el
   `corpus.json` desplegado salió de los docs que están en el repo.

## Decisión

Seis piezas, en este orden. Ninguna entra sin su prueba; las que tocan el motor
llevan banco determinista (no gastan cuota) y las de voz, medida de latencia.

### D1 · Motor: que `rag:query` sepa enumerar y filtrar (y `rag:docs`)

- **k real**: quitar el tope de 20 líneas del motor (devolver hasta k, tope duro
  ~100) — o, si el coste lo desaconseja, un `rag:query` con **cursor** (`desde`).
- **Filtro por prefijo de id** funcionando y **probado**: `adr/` → sólo docs de
  `adr/`; `adr/|protocol/` → dos carpetas. Un test de host (Rust) que lo fije, y
  su eco en `voz.m`.
- **Estado/fecha**: filtro opcional (p. ej. sólo `vigente|aceptada`).
- **`rag:docs`** (nuevo): lista de fichas `id · título · fecha · estado · nºtrozos`
  por carpeta. «¿Qué documentos hay sobre X?» deja de ser búsqueda y pasa a ser
  consulta; la rama LISTA de `voz.m` lo usa si está y el índice sintético queda
  como respaldo.
- Criterio de aceptación: «lista de los ADR» trae **los 9** en una sola llamada;
  filtro `adr/` devuelve sólo ADR; banco actual sigue 13/13 y sin empeorar la
  latencia mediana.

### D2 · Índice por carpeta: se queda, es dato

- Se mantiene `<carpeta>/_indice#0` (una línea por documento: título · fecha ·
  estado; sin descripciones), generado por `tools/corpus_rag.py`.
- Cuando D1 esté, el índice pasa a ser **respaldo y atajo** (una consulta por
  familia sin depender de k), no la única vía.
- Regla: ningún README/INDEX vuelve al corpus (son menús).

### D3 · Evaluación como contrato

- **Banco fijo con métricas**, en `corpus/_t_bench.mjs`:
  - `recall@4` (¿está el trozo/documento correcto en los 4 del ctx?),
  - `MRR` (posición del primero correcto),
  - **abstención correcta** (banco de control: preguntas cuya respuesta es «no
    consta» — la respuesta debe abstenerse, no inventar),
  - latencias (mediana y p90) del turno, con modelo simulado.
- **Regla de entrada**: ninguna palanca (D4 o de voz) se acepta si baja recall@4
  o MRR en el banco, o si falla un control.
- **Página pública**: los resultados del banco, con fecha y trozos, para que la
  demo sea evidencia verificable y no una impresión.
- Criterio: el banco corre en < 30 s, sin cuota, y un fallo devuelve código ≠ 0.

### D4 · Retrieval híbrido, medido contra D3

- **Embeddings** precomputados en `corpus.json` (vectores cortos, p. ej. 384 dims
  cuantizados) o en el motor; fusión **BM25 + vectorial con RRF**. Se compara
  contra el banco antes/después; si no gana, no entra.
- **Chunking**: medir tamaño y solapamiento; troceado semántico sólo si gana.
- **Re-rank**: mantener estado (`vigente/aceptada/propuesta`) y añadir
  decaimiento por fecha suave, medido.
- **Vecinos ±1** por si la pregunta necesita el contexto anterior/siguiente del
  trozo; sólo si gana.
- Criterio: recall@4 y MRR suben o empatan, controles pasan, y el peso del
  `corpus.json` no pasa de ~1,5 MB.

### D5 · Voz: cerrar la continuación y medir el turno

- **Causa del corte en flujo**: instrumentar `responderFlujo` (log antes de
  `completar`, y su `catch`) para ver si `terminada()` da verdadero (carácter
  invisible al final) o si hay una excepción de ámbito — hoy no se llama.
- **Plan con el proveedor capado en ~1024 tokens**: no depender de una tirada
  larga — **continuación encadenada** (2 × ~1000 = sobra para 9 ADR) y
  detección por **`finish_reason == "length"`** además del signo de cierre.
- **Panel de latencias** por turno: STT → RAG → LLM → TTS con **p50/p90** (hoy se
  ve `llamada 3911 ms` de la sonda directa, no del turno).
- **Half-duplex**: hoy se pierden palabras mientras suena «Vale, dime»; probar AEC
  del dispositivo con WebAudio (`getUserMedia`) y barge-in (pack 1–5, fade-out
  del TTS al parar, reprompt por silencio).
- Criterio: «lista de los ADR» termina con los 9 y frase cerrada, `continuada ×1`
  o `×2` como máximo; p50 del turno medido y publicado.

### D6 · Cadena automática

- **Un comando**: `tools/cadena.sh` (o `make`) = `corpus_rag.py` → bancos →
  `site_gen.py` → commit/deploy → **verificación en prod** (corpus desplegado,
  página viva, cuenta de trozos).
- **Cron** al cambiar `docs/`: regenerar y desplegar si los bancos están verdes.
- **Anclaje**: `corpus.json` guarda `meta.hash_docs` (hash de los `.md` de los que
  salió) y el `site_gen` lo estampa; así se detecta si lo desplegado no corresponde
  al repo.
- Criterio: un cambio de doc en `lumen-protocol` acaba en prod sin mano humana, y
  un banco rojo bloquea el despliegue.

## Lo que este ADR NO incluye

- Más perfiles de voz, historial compacto, o infraestructura nueva: rinden poco
  por lo que cuestan y añaden carga.
- Cifrado o cambios de protocolo (eso es ADR-007).
- Un LLM propio para el ranking (no hay evidencia de que gane a D4 con los datos
  de este corpus).

## Orden y criterio por pieza

| Fase | Qué | Su prueba | Criterio para pasar |
|---|---|---|---|
| F1 | D1 motor (k, filtro, `rag:docs`) | host (Rust) + `_t_recupera` | lista ADR = 9/9; filtro `adr/` correcto; banco 13/13 |

_(19-dic-2026: k y filtro **hechos y medidos** — `.clamp(1, 20)` → `clamp(1, 100)` en los tres sitios del host; `rag:query("ADR","",k,"adr/","0")` devuelve solo docs de `adr/`; la rama LISTA de `voz.m` pasa el filtro por el tema y trae **los 10 ADR + el índice**. El wasm no compilaba: `llm_call_stream_json` re-exportado sin `#[cfg(feature = "minreq")]` en `lib.rs` → corregido. `rag:docs` hecho (`$DEVICE("rag:docs",[ns],[filtro])` → fichas `id · n trozo(s) · fecha estado`; 124 docs, `adr/` → 11).)_

_(D4 19-dic: **identificador genérico** en `voz.m` (token con dígito/guion o ≥6 letras que salpica 1–4 ids de `rag:docs` → `rag:query` filtrado a esos docs): recall@4 **16/16 = 100 %**, MRR **0.729**; la abstención **sigue 3/6**: el umbral 0.70 no separa (controles 0.00–1.59 vs reales 0.87–1.66) y el **anclaje léxico** probado (ninguna palabra ≥5 en el texto → abstenerse) **se descarta por ahora**: 2/6 y rompía listas válidas. Híbrido con embeddings: pendiente.)_

_(D6 19-dic: `tools/cadena.sh` (corpus → rutinas → bancos → banco con métricas → site; con `deploy` commitea/publica; un banco rojo para) y `meta.hash_docs` + `meta.fecha_gen` en `corpus.json`.)_

_(Banco con métricas, línea base 19-dic: **recall@4 15/16 = 94 %**, **MRR 0.661**, **abstención en 6 controles 3/6** — el umbral 0.70 del motor NO separa lo que está fuera de dominio: es el primer hueco que D4 tiene que atacar. `node corpus/_t_bench.mjs`, código ≠ 0 si recall < 75 %.)_
| F2 | D3 banco con métricas + página pública | `_t_bench.mjs` | recall@4, MRR y controles con número; < 30 s |
| F3 | D4 híbrido embeddings + re-rank fecha | `_t_bench.mjs` | gana o empata en recall@4/MRR; `corpus.json` ≤ 1,5 MB |
| F4 | D5 voz (continuación, panel p50/p90, half-duplex) | `_t_pregunta` + banco voz | lista completa y cerrada; p50/p90 publicados |
| F5 | D6 cadena + cron + hash_docs | prueba de un cambio doc→prod | sin manos; banco rojo bloquea deploy |

## Referencias

- `lumen-wasm/tools/corpus_rag.py` (índices por carpeta, fechas/estado, exclusiones)
- `lumen-wasm/demo/voz/voz.m` — rama LISTA (tope 10 documentos), subconsultas por
  partes con promoción de candidato en el pool (`KZ2`), re-rank por estado
- `lumen-wasm/demo/voz/core/cadena.js` — `completar`, continuación en flujo,
  tope ≥800 en la continuación
- `lumen-wasm/demo/voz/core/sesion.js` — tope por largo y por pregunta de lista
- `lumen-mvm/src/serve.rs` — `filtro_de_scope` (prefijos de id, dialecto `a|b`)
- `lumen-wasm/workers/asus-llm/src/index.js` — cuota por IP/día (KV `CUOTA`),
  `max_tokens` hasta 2000
- Bancos: `corpus/_t_recupera.mjs` (13), `_t_corpus_meta.mjs` (12),
  `_t_conflictos.mjs` (7), `_t_perfiles.mjs` (22), `_t_rutinas.mjs` (22),
  `_t_historial.mjs` (6)
