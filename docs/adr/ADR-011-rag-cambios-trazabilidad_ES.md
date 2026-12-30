# ADR-011 — RAG de cambios: trazabilidad del repo (índice aparte, enrutado por intención)

[English](ADR-011-rag-cambios-trazabilidad.md)

**Estado:** aceptado · 19-dic-2026 · **primera versión implementada** (índice de
cambios + enrutado en la demo de voz)
**Contexto previo:** ADR-010 (el RAG de la demo de voz: enumerar, medir, no degradar)

## El problema

El RAG contesta sobre lo que dicen los documentos; no sobre **cómo han cambiado**.
«¿Cuándo se tocó el ADR-007?», «¿qué cambios hubo en lumen-wasm esta semana?»,
«¿todos los cambios de este fichero?» no tienen material: el corpus son los `.md`,
y el historial de git no estaba en ninguna parte (por trozo solo viajaban `gf/gl/gn`
como números, sin fechas ni asuntos intermedios).

Lo evidente (verter los commits en el mismo índice de documentos) tiene el mismo
fallo que ya se midió con los README de sección: un vocabulario y unos textos
cortos que **compiten** y tapan las respuestas de los documentos.

## Decisión

### 1. Un índice de CAMBIOS separado, en el mismo `corpus.json`

- Trozo por commit, id `cambios/<repo>/<hash>#0`, con `f` = fecha (YYYY-MM-DD) y
  `url` al commit en GitHub (`../<repo>/commit/<hash>`).
- Texto: `[fecha] cambios <repo> <hash> — <asunto> · toca: <hasta 5 ficheros>`.
- Fuente: `git log -n 250 --date=short --format=… --name-only` de `lumen-protocol`
  y `lumen-wasm` (tope 250 por repo para no engordar el corpus; 19-dic: **1270
  trozos / 624 docs**, antes 770 / 124).
- Se genera dentro de `tools/corpus_rag.py` (misma cadena que los documentos):
  un corpus, dos familias.

### 2. La combinación es por INTENCIÓN, no por fusión de rankings

- `voz.m` detecta la intención por palabras: **CAMBIO / HISTORIAL / COMMIT / VERSION /
  «SE TOC»** → la consulta va con filtro `cambios/` (solo cambios).
- En **cualquier otra** pregunta los cambios se **excluyen** con `-cambios/` en
  todas las consultas (principal, subconsultas por partes y rama LISTA). Así los
  dos índices conviven en un `corpus.json` pero nunca compiten en el top.
- Sin cambios en el motor: el filtro del host (`FiltroRag`) ya admitía prefijos
  con `a|b` y exclusiones con `-`.

### 3. Trazabilidad por fichero (la que faltaba)

El id no lleva la ruta (la ruta va en el texto: `toca:`), así que «todos los
cambios de un fichero» todavía se resuelve por texto/ranking. Siguiente paso
natural: pasar a `cambios/<repo>/<ruta>#<hash>` para que el filtro por prefijo del
host dé todos los cambios de un fichero en una consulta (como se hizo con `adr/`).

## Medido (19-dic-2026, wasm local, banco determinista)

- Corpus: **1270 trozos / 624 docs** (500 commits + los 770 trozos de documentos).
- «¿qué cambios hubo en el ADR-007?» → el ctx trae `cambios/lumen-protocol/5c33843`
  (el commit que añadió el ADR-007) y `cambios/lumen-wasm/b4b1ddb`.
- «¿qué es el split-brain?» → top-4 **sin** ningún `cambios/` (la exclusión
  funciona; la pregunta sigue trayendo `ddp-barco-codigo-real#2`,
  `ddp-split-brain-diseno#0`, etc.).
- Bancos: `_t_recupera` **13/13**, `_t_bench` recall@4 **16/16 = 100 %**,
  MRR **0.729**, abstención **3/6** (la de la línea base, sin cambio).

## Lo que este ADR NO incluye (todavía)

- **Autor** en el texto del trozo (está en el log; no se pintó, por tamaño).
- Orden «últimos N» por fecha: hace falta una acción por fecha (hoy el filtro no
  ordena por fecha).
- Preguntas de cambios en el **banco** (`_t_bench.mjs`): faltan 3–4 casos
  («¿cuándo se tocó el ADR-007?», «cambios de lumen-wasm») para que el contrato
  cubra también esta familia.
- Ruta en el id (arriba) y poda/rotación del histórico completo.
- Para nodos MVM con git: `git log` en vivo en vez de corpus precomputado (otro
  camino, se decide cuando toque).

## Consecuencias

**A favor:** las preguntas de cambios se contestan con commits reales (hash y
fecha); no se toca el motor; los documentos no se contaminan (exclusión
`-cambios/`); es un `*_rag.py` más que entra solo en la cadena (ADR-010 D6).

**En contra:** el `corpus.json` crece (920 → 1077 KB) y crecerá con commits; el
tope de 250 por repo deja fuera el histórico antiguo; la elección de intención es
por palabras: «¿qué cambió en el protocolo?» sí entra, «¿en qué quedó lo del
relay?» no (se queda en documentos).

## Referencias

- `lumen-wasm/tools/corpus_rag.py` — colección de commits (`cambios/<repo>/<hash>#0`)
  y `meta.hash_docs` (anclaje repo↔corpus, ADR-010 D6)
- `lumen-wasm/demo/voz/voz.m` — intención CAMBIOS y exclusiones `-cambios/`
- `lumen-protocol/implementations/rust/lumen-m-light/src/host.rs` — `FiltroRag`
  (prefijos `a|b`, `-`/`!` excluye), `rag:docs`
- ADR-010 (banco y plan), ADR-007 (cambios en docs de cifrado — ejemplo medido)
