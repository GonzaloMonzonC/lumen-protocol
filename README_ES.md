<p align="center">
  <br>
  <h1 align="center">◆ LUMEN</h1>
  <p align="center"><strong>Construye. Ejecuta. Escala. — el runtime donde los datos, la lógica y los procesos de una aplicación viven en un solo sitio.</strong></p>
  <p align="center"><em>No es un framework. No es una base de datos. No es un servidor. Todo eso en el mismo entorno — licencia MIT</em></p>
  <p align="center">
    Una aplicación se escribe <strong>ahí</strong> y se queda <strong>ahí</strong>: el almacén, el proceso que
    atiende sus peticiones, la lógica que decide qué hacer con ellas, la IA que razona sobre ellas
    y los dispositivos que llegan a la GPU, al shell o a una llamada HTTP.
    <br>
    No hay que ensamblarla a partir de cuatro tecnologías que luego hay que mantener juntas.
  </p>
  <br>
</p>

<p align="center">
  <strong>Este repo es el metal abierto de LUMEN:</strong> runtime MVM · estado persistente PDB · rutinas M y dispositivos (GPU, shell, HTTP) · gateway de IA nativo · identidad de flota y hechos firmados.
  <br>
  <a href="QUICKSTART_ES.md"><strong>🚀 Empezar aquí</strong></a> · <a href="QUICKSTART.md">Quickstart (EN)</a> · <a href="https://lumen.cadences.app"><strong>🌐 Web</strong></a> &nbsp;|&nbsp;
  <a href="INSTALL.md"><strong>🚀 Instalar en Hermes Agent</strong></a>
  <br>
  <strong>✅ 0 dependencias en runtime · un binario nativo (17 MB) · 1,3 MB en el navegador · corre en un portátil, una NAS o una pestaña</strong>
</p>

---

## La prueba del botón: se cayó un nodo y el sistema volvió en minutos

La máquina Asus que servía uno de nuestros nodos de producción salió de la red — hardware al que no
podíamos llegar y **sin copia de seguridad de su base de datos**. El nodo llevaba un gateway de IA,
un corpus de rutinas M y las claves de acceso que usaban otros sistemas.

Lo que hizo falta:

- **El túnel se reapuntó en minutos** (`asus-llm.cadences.app` → la máquina nueva). Ninguna aplicación
  hubo que tocarla: todos los clientes siguieron llamando al mismo hostname.
- **La base de datos se reconstruyó desde cero**, no se restauró: claves de proveedor, cadena de
  modelos, tokens de acceso, roles y espacios de trabajo — todo eso son `S ^CONFIG(...)` y
  `S ^LLMFREE(n)=...`, configuración que vive **dentro del nodo** y se escribe en un script, no en el
  panel de un proveedor de nube.
- **La aplicación conservó su nombre.** El registro de clientes sigue diciendo `asus-llm`; no hubo que
  redesplegar nada.

Esa es la diferencia entre *un substrato para agentes* y *un servidor de aplicaciones con IA dentro*:
cuando la máquina de debajo de una aplicación desaparece, se recrea **el nodo** — y el nodo **es** la
aplicación: sus datos, sus rutinas, sus dispositivos, su IA, su identidad. No hay capa de orquestación
que re-cablear, ni clúster que re-formar, ni backup que esperar.

Un nodo no es un contenedor. Es la unidad de despliegue: **minutos para devolver un nodo de
producción**, sobre el metal que haya.

---

## 🌍 Por qué existe LUMEN — el servidor de aplicaciones, no el pegamento

> *"Todos están ocupados añadiendo un agente a su stack. Nosotros hemos construido el sitio donde la
> aplicación ya está: sus datos, su lógica, sus procesos y su IA, en un nodo. Cuando la máquina que
> tiene debajo desaparece, se recupera el nodo — en minutos — y la aplicación vuelve con él."*

Tres apuestas. Tres muros con los que la industria va a chocar:

**1. Cuatro tecnologías y una capa de pegamento que se rompe.** Una aplicación real hoy es una base de
datos, un runtime de lenguaje, una cola/motor de trabajos y una API de LLM, unidos por configuración.
Cada pieza tiene su despliegue, su forma de hacer copia de seguridad y su IAM. El fallo no está nunca
en una de ellas: está en el pegamento. LUMEN lo colapsa en **un solo entorno**: PDB (almacén),
rutinas M (lógica), MVM (proceso) y **dispositivos nativos** para lo que la lógica necesita alcanzar
— GPU, shell, HTTP, JSON, el navegador.

**2. La IA como otro servicio con una clave en una variable de entorno.** En LUMEN la IA no es una
integración: el nodo **sirve** modelos. `lumen-mvm --serve` es un gateway compatible con OpenAI, con
su propia cadena de modelos, memoria sobre el corpus del nodo con cita obligatoria (o `NO_CONSTA`),
claves por cliente con roles y cuotas, y MCP en el mismo puerto. El corpus, la memoria y el modelo son
del nodo — no de un proveedor.

**3. La unidad de despliegue es el nodo, no el contenedor.** Un nodo es un binario con su propia base
de datos: su identidad, sus datos, sus rutinas, su IA. Se mueve reapuntando un túnel; se reconstruye
escribiendo la configuración que el nodo ya lee (`^CONFIG(...)`), no restaurando una copia. Cuando se
pierde una máquina no hay incidente — **el nodo vuelve en minutos**. Lo hicimos exactamente así, sin
ningún backup (ver *La prueba del botón* arriba).

**Mapa de capas**

| Capa | Qué es | ¿Abierta aquí? |
|------|--------|----------------|
| Protocolo LUMEN + transportes | Wire binario (Hyb128), SHM zero-copy, datagram, QUIC, ChaCha20-Poly1305, macaroons | ✅ **Este repo (MIT)** |
| PDB + M-Light + MVM | Estado cognitivo jerárquico, evaluador M, procesos M autónomos | ✅ **Este repo** |
| Servidores MCP (98 tools) | Filesystem, web, thinking, PDB — listos para Hermes Agent | ✅ **Este repo** |
| **La tríada A·I·E** — [Astrid](https://github.com/GonzaloMonzonC/astrid) · [Iris](https://github.com/GonzaloMonzonC/iris) · [Elena](https://github.com/GonzaloMonzonC/elena) | Tres agentes MIT, un protocolo: Astrid audita y ancla (*¿es verdad?*) · Iris propone hipótesis falsables (*¿y si…?*) · Elena firma decision cards (*¿y ahora qué?*). Clona los tres: una sociedad de investigación funcionando | ✅ Repos propios (MIT) |
| Orquestación ECOS | Equipos multi-agente, consolidación de memoria, voz, Lab | 🔒 Capa propietaria |

**Qué puedes hacer hoy aquí:** sustituir tu wire MCP JSON-RPC por uno binario (hasta 58% más pequeño), dar a tu agente un cerebro jerárquico persistente (PDB) y ejecutar procesos M autónomos en el edge (MVM) — todo sin claves de API. **O monta tu propia sociedad: la tríada MIT [Astrid](https://github.com/GonzaloMonzonC/astrid) · [Iris](https://github.com/GonzaloMonzonC/iris) · [Elena](https://github.com/GonzaloMonzonC/elena) corre el ciclo completo — evidencia, hipótesis y decisiones, todo en acta.**

---

## ⚖️ En qué se diferencia de una base de datos

Esta sección va antes que los números porque es la que se salta la gente al hacer `git clone`, y
de ahí sale la impresión equivocada.

LUMEN trae **PDB** (KV jerárquica, herencia MUMPS) y **LMDB** como motores de almacenamiento. Eso
es lo que hace posible el resto — **no es lo que el proyecto es.** Encima de esos motores hay una
capa fácil de no ver y difícil de encontrar en otro sitio:

| Si esto fuera «una base de datos» | Lo que hay de verdad |
|---|---|
| Guarda filas | Guarda **hechos firmados con Ed25519**, cada uno con su certificado de flota |
| No detecta si alguien cambió algo | **Cadena de hashes + sellos de bloque**: prueba que no falta nada y que nada se tocó |
| No puede probar que un dato existe sin volcarlo todo | **Prueba de inclusión Merkle: 975 bytes** para probar un hecho en una serie de 1,38 MB |
| Un fichero, un proceso | **Dos hubs partidos reconvergen** al mismo estado, sin perder un solo hecho |
| Se fía de quien escribe | **Verifica la firma** contra la raíz del armador, al recibir |
| Sin política de conflicto (gana el último, en silencio) | **Hechos de conflicto explícitos**: las dos ramas se conservan y el conflicto queda firmado |
| Sin defensa ante un nodo comprometido | **Cota de epoch + cadena de custodia**: un nodo no puede declarar `epoch = 999999` y ganar |
| Es el motor | **Es uno de los dos motores** — el nodo elige SQLite o LMDB por perfil |

**En una frase:** un hecho firmado por un nodo puede ser verificado por otro **sin fiarse de él**, y
dos nodos que estuvieron desconectados vuelven diciendo lo mismo **sin haber perdido nada**.

Todo lo demás — el protocolo binario, los globals MUMPS, la máquina virtual M — existe para que
eso sea barato.

> Dónde vive el ledger: [`lumen-nodo`](implementations/rust/lumen-nodo/) — **312 tests**, todos en
> verde. El detalle completo está en [`docs/protocol/LEDGER.md`](docs/protocol/LEDGER.md).

---

## ¿Por qué? (resumen técnico)

JSON-RPC sobre stdio es el estándar MCP. Funciona. Pero a escala, duele — y la tabla completa está en el [README principal (EN)](README.md). En una línea: **el wire JSON pierde contra el binario en tamaño, copias de kernel, streaming, seguridad y fiabilidad en Windows**; LUMEN gana en los cinco frentes con implementaciones en Rust, TypeScript, Python, PHP, C# y WASM.

Benchmarks reales: `tools/list` con 106 tools pasa de 39.7 KB (JSON-RPC) a 24.8 KB (LUMEN, **-37%**); un stream de 10K tokens de LLM, de 1009 KB a 543 KB (**-46%**); un loop de agente de 30 turnos, de 6.4 KB a 3.3 KB (**-48%**). Ver [docs/research/BENCHMARKS.md](docs/research/BENCHMARKS.md)

---

## Guía rápida

```bash
# 📦 Paquetes publicados (sin clonar)
pip install lumen-mcp           # Python
npm install @gonzalomonzonc/mcp-transport  # TypeScript

# O desde fuente:
git clone https://github.com/GonzaloMonzonC/lumen-protocol.git
cd lumen-protocol

# Python
cd implementations/python && pip install -e . && cd ../..

# TypeScript
cd implementations/typescript && npm install && npm run build && cd ../..

# Rust
cd implementations/rust && cargo test && cargo bench && cd ../..

# Registrar los 5 servidores MCP en Hermes Agent (98 tools):
bash scripts/setup_hermes_mcp.sh    # Windows: scripts\setup_hermes_mcp.bat
```

---

## Gateway externo de referencia (no normativo)

Un nodo LUMEN puede consumirse mediante un gateway OpenAI-compatible implementado en el proyecto
separado [mvm-nas](https://github.com/GonzaloMonzonC/mvm-nas). **No forma parte de este repositorio**
ni es una quinta capa del protocolo. Expone un subconjunto de la API de OpenAI
(`GET /v1/models`, `POST /v1/chat/completions`), alias de modelo, memoria por workspace/sesión sobre
PDB/MVM, API keys con roles y cuotas opcionales. La memoria sigue siendo estado PDB/MVM; RAG es solo
un adaptador de recuperación. Límites actuales: `stream:true` devuelve un único evento SSE, el
gateway no ejecuta MCP/tools, el historial se omite si el cliente envía turnos `assistant`, el tier
free es inestable y no hay PKI pública. Ver
[`mvm-nas/docs/servidor-llm/`](https://github.com/GonzaloMonzonC/mvm-nas/tree/main/docs/servidor-llm)
para el contrato y las notas de despliegue.

---

## Estado y hoja de ruta (resumen)

✅ **Construido y funcionando**: framing Hyb128 (1/3/5B), diccionario estático 128 keys, diccionario de sesión LRU, compresión binaria, **98 tools MCP**, **SHM zero-copy Nivel 2**, plugin `lumen-shm-bridge` para Hermes, **M-Light** (evaluador M, ~70% MSM STU), **MVM** (procesos M autónomos), cifrado ChaCha20-Poly1305, X25519, macaroons, canales MUX, **QUIC (L4)**, objetivo WASM (22 KB gzipped), Cognitive OS Rust (loop de agente, PdbHost nativo redb, HttpLlmEngine, persistencia `^PROCESSES`, 15/15 tests).

🚧 **En desarrollo**: mesh multi-máquina LUMEN-over-WebSocket en Cloudflare (Fase E), publicar el protocolo como estándar abierto universal.

La tabla completa (incluyendo los 12 spec/code mismatches, todos resueltos salvo C# frame layer y tests Rust) está en el [README principal (EN)](README.md).

---

## Docs

| Doc | Contenido |
|-----|-----------|
| [docs/INDEX_ES.md](docs/INDEX_ES.md) | 📍 Mapa de documentación — empieza aquí |
| [docs/architecture/COGNITIVE_OS_ES.md](docs/architecture/COGNITIVE_OS_ES.md) | Arquitectura del Cognitive OS, referencia de 98 tools |
| [docs/architecture/PLAN_EVOLUCION_ES.md](docs/architecture/PLAN_EVOLUCION_ES.md) | Plan de evolución PDB + M-Light + MVM por ROI |
| [docs/research/BENCHMARKS.md](docs/research/BENCHMARKS.md) | Benchmarks consolidados (3.407 llamadas/seg) |
| [RFC_LUMEN.md](RFC_LUMEN.md) | RFC del protocolo en formato IETF |
| [HERMES_INTEGRATION.md](HERMES_INTEGRATION.md) | Guía de integración con Hermes Agent |
| **[Gateway de referencia mvm-nas](https://github.com/GonzaloMonzonC/mvm-nas/tree/main/docs/servidor-llm)** | Gateway OpenAI-compatible externo (no normativo): contrato, límites y despliegue |
| [README_EXT.md](README_EXT.md) | Spec del protocolo, benchmarks, arquitectura (EN) |

---

## Licencia

MIT — ver [LICENSE](LICENSE)

---

<p align="center">
  <sub>LUMEN Protocol · <em>Tu wire MCP. Más pequeño. Más rápido. Más seguro.</em></sub>
</p>
