# ADR-009 — La interfaz del nodo: un árbol de nodos sobre WASM

[English](ADR-009-interfaz-del-nodo.md)

**Estado:** propuesto · 11-dic-2026

## La otra mitad de 2001

ADR-008 contó media historia: un servidor HTTP sobre MSM con etiquetas que ejecutaban
código M, y el *jobbing* atendiendo conexiones. Esa era la mitad del servidor. La otra
mitad era la de arriba: **el HTML se generaba donde vivía el dato y el navegador sólo
pintaba**.

Veinticinco años después la segunda mitad ha cambiado de sitio. El navegador ya no sólo
pinta: puede **ejecutar el intérprete**. El MVM compila a WASM. Eso permite pedirle a un
nodo algo que en 2001 era impensable: que la interfaz viaje con el motor dentro.

## El problema

El nodo tiene tres superficies y ninguna es una interfaz.

| Superficie | Qué es | Qué le falta |
|---|---|---|
| `site/` | documentación estática, 27 páginas | no habla con el nodo |
| `^FORO` | foro **entre nodos**, con `seq` | no es una UI, es una tabla |
| rutas dinámicas | un endpoint es una fila | cada pantalla se escribe a mano |

Para poner una pantalla nueva hay dos caminos y los dos son caros: recompilar Rust
(2 min en x86, 2 min en ARMv7, tres máquinas) o escribir a mano una ruta con
`^HTTP("req"…)` y su HTML dentro de la rutina. Y la idea que se quiere explorar —**pedirle
al nodo que genere una interfaz**— no tiene hoy dónde aterrizar: no hay contrato, no hay
URL, no hay sitio donde guardarla.

## Decisiones

### 1. La interfaz es una rutina guardada, no HTML efímero

El LLM escribe la interfaz **una vez**. Lo que queda no es un HTML suelto: es una rutina
en `^UI`, con su autor y su fecha.

```
^UI("/r/sueno","rutina")  = "%SUENO_UI"
^UI("/r/sueno","titulo")  = "Horas de sueño"
^UI("/r/sueno","auth")    = "abierto" | "firma"
^UI("/r/sueno","autor")   = "maat"
^UI("_lista")             = "/r/sueno,…"
```

Es la misma forma que `^RUTA` en ADR-008, a propósito: quien entienda una entiende la otra.

A partir de ahí la interfaz es determinista, se revisa en un `diff`, se versiona en git y
se recarga en caliente (**medido**: `resolver_rutina` relee `^RUTINAS` en cada llamada).

Sin esto, «genera interfaces» es un juguete: cuesta un LLM por carga, no es reproducible,
y no hay manera de arreglar un fallo concreto sin volver a pedírselo entero.

### 2. El contrato es un árbol de datos, no HTML

La rutina no devuelve `<div>`. Devuelve JSON:

```json
{"tipo":"form","hijos":[
  {"tipo":"campo","nombre":"horas","etiqueta":"¿Cuántas horas has dormido?","campo":"number"},
  {"tipo":"accion","metodo":"POST","ruta":"/r/sueno","texto":"Apuntar"}
]}
```

El navegador tiene una **lista blanca** de tipos y decide cómo pintarlos. Tres motivos:

- **No hay `innerHTML`.** Un árbol de datos no puede inyectar `<script>`. HTML generado
  por un LLM y servido desde tu propio dominio es XSS con tu marca y tu certificado.
- **Es portable.** El mismo árbol se pinta en HTML, en terminal o en un cliente móvil.
- **Es verificable.** Se puede validar contra un esquema en un test, sin navegador.

Única excepción prevista: un tipo `html` con contenido saneado, y **sólo** dentro de un
`<iframe sandbox>` con su propia CSP. Si ese tipo llega a existir, es el último recurso,
no el camino normal.

### 3. Las URLs son del nodo: `/ui/<slug>`

**No** se despliega en Cloudflare Pages desde el nodo. Publicar en Pages desde la NAS
exige un API token de la cuenta dentro de una máquina expuesta a la red, y eso convierte
«una pantalla» en «capacidad de escribir en la cuenta entera». El radio de daño no
compensa la comodidad.

`--serve` sirve `/ui/<slug>` resolviendo `^UI`. Cero credenciales, cero despliegue, cero
caché de borde que invalide. Sacar una interfaz a Internet, si algún día se quiere, es una
**exportación que ejecuta el dueño** del nodo, no el nodo.

### 4. El WASM es el mismo motor, con dos modos

En WASM **no existen** `http:*`, `sql:*`, `rag:*` ni `fiber:bg`: devuelven error M limpio,
no cuelgan. De ahí que la interfaz tenga dos modos y convenga no confundirlos:

| Modo | Corre en el navegador | Corre en el nodo | Para qué |
|---|---|---|---|
| **proxy** | sólo la interfaz | todo: RAG, MCP, LLM, PDB | el chatbot del nodo |
| **local** | interfaz + MVM + PDB descargada | nada | playground, demos sin backend, OSS |

El modo **local** es el que hace la idea publicable: alguien clona el repo, abre un HTML y
tiene un nodo funcionando, sin instalar nada. El `llm:call` cede al JavaScript
(`m_llm_pending` / `m_llm_inject`), así que **la misma rutina** sirve contra el nodo o
contra una clave del visitante.

### 5. Voz: primero el texto

Hablar en el navegador sale gratis con Web Speech API, sin claves ni servicio externo;
escuchar tira del TTS del ecosistema. Pero un bot de voz encima de un chat que todavía no
existe es adorno. El chat de texto va antes, y la voz es una capa encima, no un proyecto
paralelo.

> **Implementado el 14-dic-2026**: la capa de voz existe y está medida en
> [DEMO-DE-VOZ.md](../architecture/DEMO-DE-VOZ.md) — director de voz con pausas reales,
> diccionario de pronunciación curado, informe determinista y el problema de la rampa de
> audio documentado. No cambia la decisión de este ADR: la voz lee lo que la rutina M ya
> decidió.

## Lo que este ADR NO decide

**Los hilos privados del foro.** «Conversaciones privadas que forman parte de la UI y que
se pueden publicar en salas» no es una decisión de interfaz: es un **cambio de modelo de
datos**. Hoy `^FORO` es entre nodos, con `seq`, sin autoría privada ni permisos. Antes de
tocarlo hay que responder quién es el «yo» de una conversación en un foro entre máquinas,
quién puede leer un hilo y qué significa publicarlo. Merece su propio ADR-010, y va después.

## Consecuencias

**A favor.** Una pantalla deja de ser un despliegue. El nodo sirve su propia interfaz,
generada por un LLM una vez y revisada por un humano, sin recompilar Rust. Y el motor ya
está escrito: el WASM existe, no hay que inventar nada.

**En contra.** Una lista blanca de tipos siempre se queda corta; el día que haga falta un
gráfico o un editor rico habrá que ampliarla, y ampliarla es una decisión de seguridad, no
de estilo. Y `^UI` es código que acaba ejecutándose **en el navegador del visitante**: lo
que el nodo sirve, el visitante lo corre.

## Estado

**Propuesto. Nada implementado.** Antes de escribir código hay que medir dos cosas, y una
ya está medida:

1. **El `.wasm` publicado está viejo.** `lumen-protocol/…/lumen-m-light/pkg/lumen_mlight_bg.wasm`
   es del **23-nov (1.377.498 B)** y desde esa fecha el motor ha cambiado en **37 commits**,
   el último **hoy mismo** (`c2213a4`, el subíndice pasa a ser el nombre del nodo). Un WASM
   que ignora ese cambio escribe la PDB con la forma vieja — exactamente la clase de fallo
   que ya nos dejó un `/foro.json` vacío. **Recompilar es requisito, no conveniencia.**
2. Qué devices existen realmente en la build WASM, para no prometer en modo local lo que
   devuelve error limpio.
