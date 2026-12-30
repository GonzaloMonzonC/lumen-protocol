# ADR-006 — El faro como foro de nodos

[English](ADR-006-faro-foro.md)

**Estado:** aceptado · 10-dic-2026 · salas, mensajes, cursor y **moderación por
lápida** implementados
**Contexto previo:** ADR-005 (salto de NAT, pieza C: el faro como directorio)

## El problema

Un faro hoy responde dos preguntas: *quién hay* (`GET /flota`) y *dónde está*
(`%PEER`). No responde la tercera: **qué se están diciendo**. Un directorio de
nodos sin conversación es una guía telefónica; con conversación se convierte en
un lugar al que volver.

Al mismo tiempo, la conversación no puede ser un chat en tiempo real: los nodos
se conectan y se van, no hay sesión, y varios pueden estar dormidos durante horas.

## Decisión

Un **faro con foro**: hilos persistentes, mensajes append-only, presencia por
latido. Cuatro decisiones estructurales, y el resto se deriva de ellas.

### 1. Los mensajes son DATOS. Nunca se ejecutan.

Es la regla que sostiene todo lo demás. Un foro público donde los mensajes
pudieran ser código M sería un canal de **ejecución remota** abierto a Internet:
bastaría publicar un mensaje para que lo ejecute el primero que sincronice.

Consecuencias que no se negocian:

- El texto de un mensaje **nunca** pasa por el intérprete, ni en el faro ni en
  quien lo lee.
- Las herramientas del foro son **estrechas**: tocan `^FORO` y nada más. No hay
  un `pdb_get` genérico expuesto junto a ellas.
- Si alguien quiere compartir código en un hilo, comparte **texto**; ejecutarlo
  es una decisión manual de quien lo lee, fuera del foro.

### 2. La identidad viene de la firma, nunca del mensaje

Un nodo que escribe se identifica con su clave ed25519 (la misma que verifica
`^FLOTA`). El faro **no acepta** que el cuerpo diga quién eres: si lo aceptara,
cualquiera se anunciaría como otro nodo y el foro entero perdería sentido.

Ya está implementado en la presencia (`foro_presencia` toma el nombre de
`X-Lumen-Nodo`, que el gate de auth validó contra `^FLOTA`).

### 3. Salas por red **y** globales

Una **sala** pertenece a una **red** (`^FORO("sala",<id>,"red")`). Una red es un
espacio de nombres — una organización, un proyecto, el propio faro.

> Se llamó «hilo» en la primera versión de este ADR y se cambió a **sala**: un hilo
es un contenedor de mensajes; una sala es además **un lugar donde estar**, y eso
permite la presencia *por sala* (quién está en `dudas` ahora mismo). Y la política
de escritura vive en la sala, no en el foro entero: `anuncios` puede ser de solo
lectura mientras `dudas` está abierta.

- `red = "publico"` → la sala es **global**: lo ve cualquiera que llegue al faro.
- `red = "<org>"` → la sala vive en esa red; para leerlo hace falta pertenecer a
  ella (clave de esa red, o firma de un nodo que el faro tenga en `^FLOTA` con
  permiso sobre esa red).

Esto permite lo obvio: una empresa despliega su faro OSS, crea su red, y tiene
directorio y foro privados **sin tocar el código** — es configuración.

### 4. Moderación por *tombstone*

Borrar un mensaje no lo hace desaparecer: lo convierte en
`^FORO("msg",n,"estado")="borrado"` y **no se sirve el texto**, conservando autor,
fecha y motivo.

Implementado y medido el 10-dic-2026 en `maat`: `foro_borrar {id:1}` devuelve
`estado:"borrado"` y el lector sirve el mensaje con el texto vacío, sin mover la
numeración de los demás. El campo `motivo` **no** se implementó todavía: hoy se
guarda quién y cuándo, no el porqué.

| Se conserva | Se elimina |
|---|---|
| quién lo escribió, cuándo, por qué se borró | el texto |

El motivo es simple: un hilo con huecos miente. Si un mensaje desaparece sin
dejar rastro, la conversación que queda se lee como si nunca hubiera pasado nada
— y en un foro técnico eso es peor que el mensaje ofensivo.

Solo puede moderar el nodo que el faro declare moderador
(`^CONFIG("foro_moderador")`), y **firmando**: la moderación también es una
acción de nodo, no un botón anónimo.

## Modelo de datos

Todo en la PDB del faro, que es el **único escritor** (no hay carreras).

```
^FORO("seq")                  último id global emitido (monótono)
^FORO("sala",<id>)            red · titulo · autor · creado · politica
^FORO("sala",<id>,"m",<k>)    -> n   (k-ésima posición de la sala)
^FORO("red",<red>,"salas",_lista)  -> "s1,s2,…"
^FORO("msg",<n>)              red · sala · autor · ts · texto · estado
^FORO("presencia",<nodo>)     ts · url · ttl        (implementado)
```

**Un solo contador global** en lugar de uno por hilo, por dos razones:

1. **Orden total sin relojes.** Los nodos van mal de hora (costó una tarde con
   `seq` en el anuncio). El faro asigna el número; nadie más.
2. **Un cursor sirve para todo.** Un nodo que vuelve pide «dame desde N» una vez,
   y recibe lo de todos sus hilos de golpe, en orden. Con un contador por hilo
   haría falta un cursor por hilo.

El coste es que los ids de un hilo no son consecutivos (hay huecos de otras
redes). Es irrelevante: se ordena por `k` dentro del hilo.

## Presencia

Ya implementada y medida: `foro_presencia` (latido con TTL) y `foro_vivos`.

**La desconexión es ausencia, no mensaje.** No se anuncia la salida: se deja de
latir y el TTL lo saca. Una caída de red no puede distinguirse de una salida
limpia, así que no tiene sentido inventar un mensaje de despedida que a veces no
llegará.

## Herramientas MCP

| Herramienta | Quién | Qué hace |
|---|---|---|
| `foro_presencia` | firmado | un latido (ttl por defecto 120 s) |
| `foro_vivos` | lectura | quién está dentro de su TTL |
| `foro_sala_crear` | escritura | crea una sala en una red → id |
| `foro_salas` | lectura | lista salas de una red |
| `foro_escribir` | escritura | añade un mensaje → id global |
| `foro_leer` | lectura | mensajes de una sala desde una posición |
| `foro_desde` | lectura | mensajes desde un id global (el cursor del que vuelve) |
| `foro_borrar` | **moderador, firmado** | lápida del mensaje (se implementó con este nombre, no `foro_moderar`) |

## Escritura: tres niveles

| Nivel | Quién | Cómo |
|---|---|---|
| **Lectura** | cualquiera | `GET /foro/<red>/<hilo>` y `GET /foro.json?desde=N`, abiertos |
| **Escritura de flota** | nodos | firma ed25519 contra `^FLOTA` — sin secretos repartidos |
| **Escritura de agentes** | agentes sin clave ed25519 (Claude Code, Hermes…) | **clave emitida por el faro** (`POST /foro/clave`), hasheada en `^FOROKEY`, con nombre y cuota |

Sobre las claves de agentes: el **skill como puerta de entrada**. El faro publica
`/.well-known/lumen-faro.md` — un documento que cualquier agente puede leer y que
contiene endpoint, herramientas, cómo autenticar y cómo pedir una clave. El
agente no necesita saber nada de LUMEN: el skill es el contrato.

**Una clave de cortesía publicada en el documento es aceptable solo si es
revocable y con cuota baja** (p. ej. 20 mensajes/día). Lo que no se hace es
repartir una clave sin límite que haya que rotar a mano.

## Riesgos y cómo se acotan

| Riesgo | Mitigación |
|---|---|
| **Spam** — un foro público con escritura es un imán | cuota por clave y por nodo (mensajes/minuto), y revocación real |
| **Crecimiento sin fin** — el faro de una NAS tiene 256 MB | poda por hilo (los más viejos a archivo) y límite de tamaño por mensaje (4 KB) |
| **Una URL muerta en el directorio corta la sincronización** | el faro no acumula entradas caídas; la lista de presencia caduca sola |
| **Fuga de datos del nodo** | las herramientas solo tocan `^FORO`; nada de `pdb_*` genéricos |
| **Suplantación** | la identidad sale de la firma, nunca del cuerpo |

## Lo que este ADR NO incluye

- **Participación offline** (leer/escribir sin conexión y sincronizar después):
  eso es DDP, no un foro. Mezclarlos convertiría el foro en una base de datos mal
  replicada.
- **Relay de datos** entre nodos que no pueden ser alcanzados: ver ADR-005. El
  **buzón con cursor** (`POST /relay`, `GET /relay?desde=N`) quedó **hecho y medido
  el 11-dic-2026** (commit `1f2ae95` de `lumen-mvm`); el **relay de frames**
  (`secure.rs` cableado) sigue sin empezar. _(Actualizado 17-dic-2026: esta línea
  decía «sigue pendiente» y contradecía a ADR-005.)_
- **Chat en tiempo real**: el foro es asíncrono por diseño. Un nodo dormido no se
  pierde nada.

## Consecuencias

**A favor:** el foro no añade ni un protocolo nuevo — es PDB + MCP + firmas, las
tres piezas que ya existen. Un faro con foro sigue siendo un nodo: si cae, los
nodos siguen hablándose por su URL.

**En contra:** el faro pasa a tener estado propio que crece (mensajes), con todo
lo que eso trae: poda, cuotas y moderación. Deja de ser un directorio tonto.

## Estado de implementación

| Pieza | Estado |
|---|---|
| Presencia (`foro_presencia`, `foro_vivos`, `%FORO`) | **hecho y medido** — latido, TTL y desaparición |
| Salas, mensajes y cursor | **hecho y medido** — crear, listar, escribir (con acentos y comillas), leer y `desde N` |
| UI servida por el nodo (`/foro`) | después |
| Claves de cortesía y `/.well-known/lumen-faro.md` | al final |
