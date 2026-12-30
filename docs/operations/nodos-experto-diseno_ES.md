# Nodos de conocimiento: un experto por dominio

[English](nodos-experto-diseno.md)

> La idea de producto: **un nodo LUMEN = un experto en algo**. Un nodo es un
> ejecutable (o un `.so`, o un contenedor mínimo): caben muchos en una máquina. En vez
> de «el nodo del Asus», se tienen `asus-nutrinen`, `asus-tpv23`,
> `asus-gh_moonbase2090-lumen`. Cada uno con su corpus, su RAG y su clave.

## Por qué así y no un namespace

Un filtro o un namespace dentro de un corpus grande es **una etiqueta**: el índice
sigue siendo el mismo y la recuperación compite entre dominios. Un nodo separado es
**otra base**: su corpus, su índice, su política. No compiten, no se contaminan y se
pueden apagar, mover o vender por separado.

## Anatomía de un nodo experto

| pieza | qué es | dónde vive |
|---|---|---|
| corpus | los documentos indexados del dominio | su propia PDB / su propio `corpus.json` |
| **perfil del owner** | las indicaciones de quien manda en ese repo o empresa (qué es prioritario, qué no se dice) — va como primer documento | corpus, documento de entrada |
| clave | `lm_<id>_<secreto>` con rol `subscriber` | `^LLMKEY` del nodo |
| hostname | `asus-<dominio>.cadences.app` | túnel de Cloudflare |
| registro | `{nombre, url, clave, experto}` | KV `registro:nodos` del Worker |

Con eso, **añadir un nodo es una entrada en KV y un hostname**: no se toca código ni
se redespliega la demo.

## Cómo se consume

- **Demo por nodo**: `https://lumen-wasm.cadences.app/demo/voz/?nodo=tpv23` (o
  `?nodo=repo:owner/name`). La cabecera `X-Nodo` pide ese experto concreto.
- **Incrustado en la web de un repo OSS**: el mismo Worker, con clave pública de
  lectura y cuota por IP. Un `<iframe>` o un botón que abre la demo con `?nodo=`.
- **Privado para una organización**: misma pieza, clave propia y cuota propia; el
  corpus nunca sale de su nodo.

## Ingesta de un repo (lo que hace falta)

1. **Traer**: `git clone` (o el ZIP de la release) del repo.
2. **Filtrar**: `*.md` + docstrings de código + `README` + `docs/`. Fuera: `node_modules`,
   binarios, tests enormes, `LICENSE`.
3. **Trocear** con lo ya medido aquí: **cabecera de sección** delante de cada trozo y
   **encabezado de datos** (las cifras del propio trozo) para que no se pierdan al
   recortar. `RAG_TROZO` = 600.
4. **Indexar** en la PDB del nodo (índice invertido; 5,5 ms por consulta con 31.971 docs).
5. **Perfil del owner**: un documento corto con sus reglas («esto es lo importante»,
   «esto está obsoleto», «no hables de X»). Va el primero y pesa más.

## Backoffice (desde LUMEN)

El suelo ya está: el Worker expone

| ruta | qué da |
|---|---|
| `GET /nodos` | qué nodos están activos y de qué es experto cada uno |
| `GET /huecos?nodo=X` (X-Admin) | **lo que la gente pregunta y el corpus no cubre**, ordenado por repeticiones |
| `POST /log` | lo que llama la demo cuando contesta «fuera del corpus» o «charla» |

Con eso el backoffice no adivina: **lee las preguntas reales**. El ciclo es
`preguntas sin cobertura → documento nuevo → reindexar → medir el banco de contenido`.

## Lo que falta (honesto)

1. **Un corpus por nodo en la demo**: hoy la demo sirve un corpus; cada nodo necesita el
   suyo (`/rag/<nodo>.json`) y elegirlo por `?nodo=`.
2. **Ingesta automatizada**: el paso 1–4 existe a mano; falta el comando que lo hace
   desde una URL de repo.
3. **Claves por organización**: emitirlas, revocarlas y ver su consumo (el `/huecos` y
   la cuota ya están por nodo).
4. **Widget incrustable**: hoy es una página; falta el `<script>` de una línea.
5. **Facturación**: no está, y sin ella esto es infraestructura, no negocio.
