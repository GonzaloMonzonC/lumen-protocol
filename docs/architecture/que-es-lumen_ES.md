# Qué es LUMEN

[English](que-es-lumen.md)

> Documento de entrada. Si alguien pregunta «¿qué es LUMEN?», la respuesta empieza
> aquí y no en el wire format.

## En una frase

**LUMEN es un motor de ejecución determinista con su propia base de datos y su propio
protocolo, que puede correr en un servidor, en un navegador o en una máquina de los
años 90, y que usa modelos de lenguaje como redactores, nunca como jueces.**

## Lo que está medido (y lo que no)

Cada cifra con su contexto, porque son cosas distintas y mezclarlas lleva a error:

- **Motor en el navegador (WASM):** una ejecución **tarda 11 ms** con instancia nueva.
- **Buscador RAG en un nodo:** una consulta **tarda 5,5 ms con índice** y **1.548 ms sin
  índice**: el índice **acelera 283 veces**.
- Flota: replicación con hechos firmados, verificada de extremo a extremo.
- **No medido**: latencia de extremo a extremo con modelos grandes, ni coste por
  token en producción. Quien lo afirme sin cifras, no lo está midiendo.

## Las cuatro piezas

| pieza | qué es | dónde vive |
|---|---|---|
| **M-Light (MVM)** | el intérprete del lenguaje M: la rutina decide | Rust nativo, WASM en el navegador |
| **PDB** | base jerárquica con herencia MUMPS (`^GLOBAL(sub,sub)`) | SQLite, LMDB o en memoria |
| **Protocolo** | trama binaria propia (`LUM\x01` + longitud + compresión) | entre nodos y hacia MCP |
| **DDP** | replicación entre nodos con **hechos firmados** y digests recalculables | flota |

Encima de eso: **MCP** para hablar con agentes, y un **gateway OpenAI-compatible** para
que un LLM pueda usar el motor como memoria.

## Lo que NO es

- **No es un framework de agentes.** Un agente, aquí, es una fila en la base: su
  configuración, su memoria y sus reglas son datos, no código de orquestación.
- **No es un LLM.** No genera texto: ejecuta reglas y, cuando hace falta redactar,
  **cede el turno** a un modelo y sigue.
- **No es una base de datos vectorial.** Tiene RAG (BM25 e índices invertidos) porque
  el motor lo necesita, no porque sea su producto.
- **No es un producto cerrado.** El motor es MIT; los nodos, los sitios y las demos
  se pueden montar en local.

## Por qué determinista

La decisión no puede depender de un modelo que a veces acierta. En LUMEN:

1. **La regla decide** (en M, en el motor). Es reproducible y se puede firmar.
2. **El modelo redacta** a partir de lo que la regla le da.
3. **Si el modelo cae o no hay red, la regla sigue funcionando** y se dice lo que se
   ha encontrado, sin inventar.

Eso es lo que permite tener un digest verificable: dos réplicas que ejecutaron lo
mismo producen la misma huella, y si no, se detecta.

## Por dónde empezar

| si quieres… | empieza en |
|---|---|
| entender el modelo de ejecución | [Cognitive OS](cognitive_os.md) |
| ver el protocolo entre nodos | [DDP de LUMEN](../protocol/ddp-lumen-spec.md) |
| correr el motor en un navegador | [LUMEN WASM](https://lumen-wasm.cadences.app) |
| levantar un nodo | [Guía del VM API](../operations/guia_vm_api.md) |
| ver qué está medido y qué no | [Estado real por afirmación](../research/estado-real-por-afirmacion.md) |
