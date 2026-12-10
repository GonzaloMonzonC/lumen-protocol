# ADR-005 — Saltar el NAT entre nodos

**Estado:** B **implementado y medido** · C parcial · 9-10 dic 2026
**Decide:** cómo se hablan dos nodos que están detrás de NAT distinto.

## Contexto

Hoy la flota se descubre por **multicast UDP** (`239.255.77.77:9444`) y se habla
por **HTTP/MCP** contra la URL de cada par (`^SYS("MCP",par,"url")`). Eso funciona
en una LAN y no funciona fuera de ella: el anuncio no cruza el router, y la URL
del par es una IP privada.

El protocolo, sin embargo, **ya preveía el caso**: `secure.rs` define cifrado
extremo a extremo X25519 «pensado para dar confidencialidad cuando el frame
atraviesa un relay que termina TLS». El relay nunca se construyó.

Restricciones de la casa: **simplicidad** (cada pieza que no existe es una pieza
que no falla) y **multiplicar nodos sin multiplicar configuración**.

## Opciones

### A. Perforación de NAT (STUN/ICE + hole punching)
Los nodos se descubren direcciones públicas por un servidor STUN e intentan
abrir un agujero simultáneamente.

- **A favor:** sin relay, tráfico directo, latencia mínima.
- **En contra:** **falla en NAT simétrico y en CGNAT** — que es justo lo que hay
  en redes móviles y en muchas instalaciones. Hay que implementar UDP, ICE,
  keepalives, y depurar el 10-20 % de casos que no conectan. Es el camino más
  caro para el resultado más frágil.
- **Veredicto:** no.

### B. Túnel de salida por nodo (Cloudflare Tunnel u otro)
Cada nodo abre una conexión **saliente** hacia un extremo público y queda
publicado en una URL HTTPS estable.

- **A favor:** funciona **siempre** (una conexión saliente nunca la bloquea un
  NAT), cero protocolo nuevo — `mcp:call` ya habla HTTP contra una URL, así que
  solo cambia la URL. Se puede revocar un nodo cerrando su túnel. Un extraño
  clonando el repo lo entiende en un minuto.
- **En contra:** depende de un tercero (Cloudflare) o de un VPS; un proceso más
  por nodo; no escala a miles de nodos gratuitamente.
- **Veredicto:** **sí, como primer paso.** Es la forma más corta de que dos nodos
  se hablen hoy, y no hipoteca nada.

### C. Faro: registro + relay propio
Un nodo público (el **faro**) donde los demás se registran por conexión saliente
y a través del cual se reenvían los frames.

- **A favor:** sin dependencia de terceros, escala, y `secure.rs` ya da E2E sobre
  un relay que termina TLS. El faro no ve el contenido.
- **En contra:** hay que construirlo (registro firmado, reenvío, cuotas, y qué
  pasa si el faro cae).
- **Veredicto:** **sí, como segundo paso**, cuando B se quede corto.

## Decisión

**B ahora, C después. A nunca.**

1. **B — `public_url` en el anuncio.** El nodo declara su URL pública (por
   configuración), y el registro de la flota la usa si existe; si no, la IP de
   LAN. El cambio es pequeño y no toca el protocolo: es un campo más en el
   anuncio firmado.
2. **C — faro.** Un nodo con extremo público donde los demás se registran y
   refrescan capacidades firmadas. Los frames viajan por él; con `secure.rs`
   cableado, el faro reenvía sin poder leer.
3. **`secure.rs` se cablea** al construir C, no antes: hoy no hay relay por el
   que atravesar, y activarlo sin relay solo añade una capa que nadie usa.

## Consecuencias

- Un nodo puede estar **en dos sitios a la vez**: se anuncia en LAN por multicast
  y en el faro por salida. La flota fusiona ambas fuentes y **deduplica por
  clave**, no por URL.
- `^FLOTA` sigue siendo la raíz de confianza: una URL solo vale si su capacidad
  viene firmada por una clave conocida. **Una URL nueva no es un nodo nuevo.**
- Revocar = quitar la clave de `^FLOTA`, no cerrar un puerto.
- El faro **no decide**: reenvía y dice quién está. Si miente sobre quién está,
  la firma del nodo lo delata.

## Lo que hay que medir antes de dar esto por bueno

1. Dos nodos en NAT distinto se hablan por B: latencia y si el anuncio firmado
   llega íntegro.
2. Caída del túnel: cuánto tarda la flota en dejar de anunciarlo.
3. Con C: cuántos saltos añade el relay y qué cuesta en ancho de banda.

---

## Estado real (10-dic-2026)

Lo que está construido y medido, para que este ADR no envejezca como el resto:

| Pieza | Estado | Medición |
|---|---|---|
| `/health` publica `clave_pub` y `public_url` | hecho | `{"nodo":"maat","clave_pub":"62fa…"}` — misma clave por LAN y por túnel |
| `%PEER` registra un par verificando su clave | hecho | 4 caminos probados: correcto, clave falsa, nodo fuera de `^FLOTA`, URL que no resuelve |
| Túnel de salida (B) | hecho | **asus en red móvil → neferu por URL pública: 830 ms** |
| Faro: `POST /flota/registro` y `GET /flota` | hecho | registro + listado con deduplicación por nombre |
| `%FARO` (alta, lectura, verificación y registro) | **hecho y medido** | 2 entradas: una registrada, otra rechazada por clave |
| `mcp:call` firmado con identidad de flota | **hecho y medido** | el cliente mandaba el nombre de nodo vacío; corregido. `pdb_censo` entre nodos, sin token |
| Relay de frames (`secure.rs` cableado) | no empezado | solo hace falta si el faro reenvía datos |

### Lo que la práctica corrigió del diseño

- **El faro no necesita ser de confianza**, y eso se confirmó: como cada nodo
  publica su clave, el faro puede mentir sobre quién está y `%PEER` lo delata.
- **Registrar no es lo mismo que poder llamar.** El primer intento real devolvió
  `401 no autorizado`: `mcp:call` pedía credencial aunque el par estuviera
  verificado. De ahí la pieza de firma.
- **`http:get` devuelve un sobre**, no el cuerpo: `{status,ok,body,truncated}` con
  el cuerpo escapado. Un cliente que no lo desenvuelva lee el sobre como si
  fuera la respuesta.
- **El anti-SSRF bloquea `127.0.0.1`**, así que el circuito no se puede probar en
  local: hay que probarlo con una URL pública o con una excepción explícita.
