# M-Light (MVM) — el motor que decide

[English](m-light.md)

> Qué es, dónde corre y qué límites tiene **medidos**. Si algo de aquí no encaja con
> el comportamiento real, manda el comportamiento: esto se corrige.

## En una frase

**M-Light es el intérprete del lenguaje M que ejecuta las rutinas: la decisión.**
Un modelo de lenguaje puede redactar, pero aquí no decide nada: decide una rutina M,
que es reproducible y se puede firmar.

Se le llama también **MVM** (máquina virtual M) cuando se habla del motor completo:
intérprete + base de datos + devices.

## Dónde corre el mismo motor

| destino | cómo | por qué importa |
|---|---|---|
| **nativo (Rust)** | `lumen-mvm` | nodos de la flota, sirve HTTP y MCP |
| **WASM en el navegador** | [`@gonzalomonzonc/lumen-wasm`](M-LIGHT-WASM-JS.md) | el visitante corre el motor en su pestaña: 0 servidores |
| **32 bits / i686** | build propio | hardware viejo, el «año 90» del discurso |

El mismo código M produce el mismo resultado en los tres. Eso es lo que permite
enseñar el motor «a la vista» en una web estática.

## Cómo se ejecuta una rutina

1. Se cargan los **globals** (`^RAG`, `^VOZ`…) en el motor.
2. Se compila la rutina (`m_compile("D ^VOZ")`).
3. Se ejecuta. Si la rutina llama a un **device** que necesita red o modelo, **cede
   el turno** (`yield`), el host hace la llamada y se **reanuda** donde estaba.

Ese ceder el turno es lo que permite que la lógica sea determinista y la red no
bloquee el motor.

## Límites medidos del intérprete (v3.0.0-rust, 13-dic-2026)

Comprobados con pruebas aisladas, no supuestos:

| construcción | resultado |
|---|---|
| `G` a una etiqueta (salto) | **MLABEL** — no hay saltos; usar bloques `D` |
| `F I=1:1:N S ...` con el cuerpo en la misma línea | **una sola vuelta** (itera mal) |
| `F I=1:1:N D` + líneas con `.` | itera bien |
| `F ... D ETIQUETA` | itera bien |
| operador `[` (contiene) | **MUNDEF** — usar `$FIND` |
| `I`, `D`, `K` como nombres de variable | **MUNDEF** (son comandos) |
| reanudar tras una cesión | **re-ejecuta el prólogo**: nada de contadores antes del `llm:call` |
| módulo wasm ya usado | una instancia nueva por ejecución (≈11 ms) |

Estas cuatro trampas se llevaron horas. Están aquí para no volver a pagarlas.

## Y lo que no es

- No es un framework de agentes: un agente es **una fila** en la PDB.
- No genera texto: para eso cede el turno a un modelo.
- No es una base de datos vectorial: tiene RAG porque lo necesita, no porque sea su producto.

## Por dónde seguir

- **M-Light en JavaScript/WASM** — [M-LIGHT-WASM-JS.md](M-LIGHT-WASM-JS.md): la API del
  módulo en el navegador (lo que usa `lumen-wasm`: consola, RAG, demo de voz).
  Documentación viva: [lumen-wasm.cadences.app](https://lumen-wasm.cadences.app)
- [Qué es LUMEN](que-es-lumen.md) — el conjunto
- [Rendimiento del RAG](rag-rendimiento.md) — lo medido del buscador
- [Cognitive OS](cognitive_os.md) — el modelo de ejecución
