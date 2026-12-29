# Rendimiento del RAG — lo medido, con cifras

[English](rag-rendimiento.md)

> Todas las cifras son **medidas**, con máquina y fecha. Lo que no está medido se
> dice como tal. Si alguien cita un número distinto, que enseñe la medición.

## Lo que acelera tener índice

Sin índice, cada consulta recorre el corpus entero. Con índice invertido, se salta
lo que no contiene los términos: **el índice acelera la consulta 283 veces** (×283).

| | sin índice | con índice | aceleración |
|---|---|---|---|
| consulta | **1.548 ms** | **5,5 ms** | **×283** |

Medido el 13-dic-2026 sobre el índice del nodo principal (31.971 documentos,
deriva 0). Es la diferencia entre un buscador que se puede usar y uno que no.

## Cómo se puntúa

**BM25** con `k1 = 1,2` y `b = 0,75` — los valores de siempre, no ajustados a ojo.

Parámetros del motor, medidos en el banco de 20 preguntas:

| parámetro | valores probados | resultado |
|---|---|---|
| umbral mínimo (`min_pct`) | 35 / 20 / 10 | aciertos 25 % / 5 % / 25 % |
| `k` (trozos) | 2 / 5 / 10 | 1/20 · 2/20 · 2/20 |
| unión original + reescritura | — | **+7 puntos** (McNemar 11/3) |

La unión de la pregunta original con una reescritura mejora, pero cuesta ~3,4 s más:
por eso vive como perfil opt-in (`lumen-ds-memory-plus`) y no por defecto.

## Dos trampas medidas (y evitadas)

1. **Los índices y README troceados arruinan la búsqueda.** Un trozo que es una
   lista de rutas gana por repetir nombres de fichero. Se filtran.
2. **El título del documento es la única señal en preguntas genéricas.** «LUMEN»
   aparece en los 121 documentos: su IDF no discrimina nada. Por eso el título va
   dentro del texto indexado.

## Un límite práctico del motor en el navegador

`rag:index:build` **no existe en wasm** (no hay LMDB donde vivir). En el navegador
`rag:query` recorre el corpus: con 706 trozos eso es más rápido que montar un
índice. En un nodo con 30.000 documentos, el índice marca la diferencia (×283).

Y el device **devuelve ~260 caracteres por trozo**: si el dato está al final del
trozo, se pierde. Por eso el corpus lleva un encabezado `[datos: …]` al principio
de cada trozo, con las cifras extraídas del propio texto.
