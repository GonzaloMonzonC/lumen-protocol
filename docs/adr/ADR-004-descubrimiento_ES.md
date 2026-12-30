# ADR-004 — Descubrimiento de nodos: un protocolo, firmado y con capacidades

[English](ADR-004-descubrimiento.md)

**Fecha:** 7-dic-2026
**Estado:** **implementado y verificado en 4 nodos** (8-dic-2026)
**Contexto:** ADR-002 (perfil de nodo), ADR-003 (identidad de flota) y el estado
medido del nodo Neferu el 7-dic-2026.

> **Actualización 8-dic-2026.** El diseño se implementó y se certificó contra cuatro
> nodos reales (neferu, asus, surface6, L13): el anuncio v2 firmado está vivo, cada
> nodo ve a los otros tres y los marca `confianza=si` según `^FLOTA`. El estado
> «implementación pendiente» de la cabecera original era falso a esa fecha.
>
> Medido: la flota completa pasó 25/25 pruebas (descubrimiento, identidad, RAG propio
> y MCP entre pares). El detalle operativo —y las trampas que costaron horas— está en
> `mvm-nas/docs/servidor-llm/10-flota-descubrimiento-mcp.md`.
>
> Lo que sigue vigente de este ADR: **`^FLOTA` se siembra a mano y no es escribible
> por red** (confirmado: `pdb_set` remoto rechaza el namespace `FLOTA`). El
> descubrimiento descubre y etiqueta; **no auto-registra**. Eso no es una carencia:
> es el diseño, y ahora está comprobado en negativo.
>
> **Nota de nombres y direcciones (9-dic-2026).** Lo que este ADR llama `mvm-nas` es
> hoy el repo público **[`lumen-mvm`](https://github.com/GonzaloMonzonC/lumen-mvm)**
> (MIT). El nombre antiguo se conserva porque es el que tenían los commits, los
> binarios y los procesos cuando se tomó la decisión; traducirlo aquí falsearía el
> registro. Las direcciones que aparecen son `10.0.0.x` **placeholders**: la LAN real
> no se publica.

---

## El problema

Hoy conviven **dos protocolos de descubrimiento** que no se hablan:

| | `lumen-nodo::descubrir` | `mvm-nas` (`lumen-m-light::lan`) |
|---|---|---|
| Transporte | multicast `239.255.77.77:9444` | broadcast `255.255.255.255:47113` |
| Formato | frame LUMEN + payload `v1\|rol\|ip:port\|huella` | texto suelto `LUMEN1\|id=…` |
| Identidad | huella del certificado TLS | **ninguna** |
| N nodos por máquina | sí (`bind_reutilizable`) | no |
| Autenticación | ninguna (permite pin) | **ninguna** |

Consecuencias medidas el 7-dic-2026, con tres nodos reales (NAS `.14`, L13 `.17`,
Asus `.20`):

1. **Se ven por suerte.** El ciclo es «anunciar y luego escuchar 6 s de cada 20».
   Muchas ventanas terminan en `fin: 0 nodo(s)`; el Asus tardó minutos en ver a L13.
2. **Cualquiera puede envenenar `^NODOS`.** Un anuncio sin firma no se distingue
   de uno legítimo: cualquier host de la LAN puede inventar un nodo.
3. **`^NODOS` no dice qué sabe hacer cada nodo**, así que M no puede enrutar
   («mándalo al nodo que sirve LLM») sin configuración a mano.

Y una contradicción de fondo: el ADR-002 dice «existe **un solo** producto de
nodo», pero `mvm-nas` reimplementó descubrimiento e identidad en paralelo
mientras esas funciones se incorporaban a `lumen-protocol`.

---

## Decisión

### 1. Una sola implementación

El descubrimiento vive **en `lumen-protocol`** y lo usan todos los productos.
`lumen-m-light::lan` y `mvm-nas::lan_bg` **se borran**. No hay dos protocolos.

> **Hecho el 9-dic-2026.** `mvm-nas::lan_bg` ya no existía (sólo quedaba el
> comentario que lo sustituía). Faltaba `lumen-m-light::lan`: eran 319 líneas de
> anuncio/discovery v1 de las que **sólo se usaba `ip_local()`** desde `host.rs`.
> Se borró el fichero y `ip_local()` pasó a `lumen-m-light::red` — una utilidad de
> red sin relación con el descubrimiento. El ADR decía «se borra» y no era cierto;
> ahora lo es, y `red.rs` existe para que no vuelva a crecer un `lan.rs` a medias.

Se mantiene el transporte del ADR-002: **multicast** `239.255.77.77:9444`, TTL 1
(no cruza router), socket `bind_reutilizable` (varios nodos por máquina) y frame
`TYPE_DISCOVER` (0x08). `MAX_FRAME_PAYLOAD` es 65500, así que el tamaño no es un
problema.

### 2. El anuncio es binario, versionado y firmado

El texto era aceptable para un «hola»; con firmas es un riesgo: la firma depende
de una canonicalización de texto y ahí se cuelan los bugs (orden, espacios,
mayúsculas, codificación). El payload es binario de **longitud fija**, big-endian,
y la firma cubre **exactamente los bytes que viajan**, sin reinterpretación.

```
off  tam  campo
  0    1  version = 2
  1    1  flags            (reservado, 0)
  2    2  puerto           (0 = no acepta conexiones entrantes)
  4    4  cap              (máscara de capacidades, ver §3)
  8    8  seq              (monótona por emisor)
 16    8  ts               (epoch en segundos)
 24   32  clave pública ed25519 del nodo
 56    1  len_id
 57    L  id               (UTF-8, 1..24 bytes)
57+L   4  ipv4             (la que el emisor cree que tiene)
61+L  64  firma ed25519 sobre los bytes [0, 61+L)
```

Tamaño típico: **133 bytes**. La firma es `Identidad::firmar()`, la verificación
`verificar()`, ambas ya en `lumen-nodo/src/identidad.rs` (con ML-DSA disponible
para el día que la flota lo pida).

### 3. Las capacidades son una máscara fija del protocolo

| bit | nombre | significado |
|---|---|---|
| 0 | `mvm` | ejecuta M |
| 1 | `llm.serve` | sirve inferencia |
| 2 | `mcp.server` | expone herramientas |
| 3 | `mcp.client` | consume herramientas |
| 4 | `rag` | tiene corpus indexado |
| 5 | `store` | persiste réplicas |
| 6 | `pull` | sirve `pull` de replicación |
| 7 | `cron` | ejecuta trabajos |
| 8 | `ddp` | participa en sync de hechos |
| 9-31 | — | reservado; ampliar exige subir `version` |

**El detalle no va en el anuncio.** Si quieres saber qué modelos sirve o qué
herramientas expone, se pregunta por el canal autenticado. Un anuncio que crece
se fragmenta y empieza a fallar sin explicación; el descubrimiento dice **quién y
qué**, no «todo sobre mí».

### 4. El rol no viaja: es un preset local

Dos fuentes de verdad (`rol` y `cap`) acaban contradiciéndose el día que alguien
configura `rol=store` con la capacidad `store` apagada. Así que en el cable sólo
va `cap`, y el `rol` de ADR-002 se **expande** a capacidades al arrancar:

| `rol` (config local) | expande a | anuncia puerto |
|---|---|---|
| `hub` | `mvm` + `store` + `pull` + `mcp.server` + `mcp.client` | sí |
| `store` | `mvm` + `store` + `pull` + `mcp.client` | sí |
| `edge` | `mvm` + `mcp.client` | **0** |

`edge` no es una capacidad: es la **ausencia** de alcanzabilidad. Un nodo que
sólo conecta hacia afuera se anuncia con `puerto=0`; los demás saben que existe y
que **no pueden usarlo como destino**. No hacen falta bits negativos.

Encima del preset, cada nodo enciende lo suyo por configuración: `llm.serve`,
`rag`, `cron`, `ddp`. Servir LLM es **capacidad de cualquier nodo**, no un
producto aparte: el binario, la identidad y el descubrimiento son los mismos.

### 5. La coherencia se verifica al arrancar, no al descubrir

ADR-002 ya manda negarse a arrancar con un perfil incoherente. Se añaden:

- `puerto > 0` ⇔ acepta entrantes. `rol=edge` con puerto **no arranca**.
- Una capacidad que exige inbound (`llm.serve`, `mcp.server`, `pull`, `store`)
  con `puerto=0` **no arranca**. Servir sin ser alcanzable es una promesa que no
  se puede cumplir.

Lo que no se puede configurar incoherente no se puede anunciar incoherente.

### 6. Confianza: `^FLOTA`, y dos niveles explícitos

El registro es **`^FLOTA(<nodo>,"clave")`**, el mismo del ADR-003, sembrado
**en local** y nunca por red (si un par pudiera registrarse, se registraría a sí
mismo y el registro no serviría de nada).

| nivel | condición | qué se hace con sus capacidades |
|---|---|---|
| `confianza=si` | su clave pública está en `^FLOTA` | **se usan** para enrutar |
| `confianza=no` | no está, o firma inválida | se ve en `^NODOS`, **se ignoran** |

«Ver un nodo» y «confiar en un nodo» dejan de ser lo mismo. Hoy son lo mismo, y
eso es el agujero por el que cualquiera entra en `^NODOS`.

### 7. La escucha es permanente

El socket de escucha se abre **una vez** y queda atendido por un hilo lector; el
anuncio va en su propio temporizador (cada `TTL/3`, por defecto 20 s). Se acaban
las ventanas de 6 s que hacían el descubrimiento cuestión de suerte.

---

## Verificación de un anuncio (en este orden)

1. **Longitud exacta**: `len == 61 + len_id + 64`. Si no, se descarta.
2. **Versión**: `2`. Si el primer byte es `0x4C` (`'L'`) es un anuncio **v1 de
   texto** → se acepta como `confianza=no` (migración, §Migración).
3. **Firma**: `verificar(clave, bytes[0..61+L], firma)`. Si falla → **se
   descarta y se cuenta** (no se silencia: un anuncio con firma mala es señal).
4. **Frescura**: `|ts − ahora| ≤ 300 s`. Fuera → descartado como viejo.
5. **Anti-replay**: `seq` mayor que el último visto de esa clave. Si no →
   descartado.

> **`seq` tiene que ser monótono ENTRE ARRANQUES, no sólo dentro de uno.**
> Medido el 9-dic-2026: el emisor arrancaba en `seq = 0`, y los pares guardan la
> última `seq` vista por clave en memoria. Al reiniciar un nodo que llevaba
> `seq = 6622`, sus anuncios nuevos (`seq = 2`) se descartaron como replay: el
> nodo quedó **invisible** para los demás. La poda de `^NODOS` a los 300 s no
> arregla nada, porque el filtro anti-replay no vive en la PDB sino en el proceso
> receptor. A un anuncio cada `TTL/3`, recuperar el contador serían ~12 horas.
>
> Arreglado arrancando `seq` desde `epoch_s()`: la epoch crece más rápido que el
> contador (1/s frente a 1/6,7 s), así que un arranque posterior siempre da una
> `seq` mayor, sin fichero de estado que custodiar y sin añadir una dependencia
> que el `ts` no tuviera ya (la frescura de ±300 s ya exige relojes sanos).
6. **IP**: si la `ipv4` del payload no coincide con la de origen, se marca
   `nat=si` y **se usa la de origen** (la del payload la elige el emisor).
7. **Confianza**: si la clave no está en `^FLOTA`, entra con `confianza=no`.

En `^NODOS` se escribe: `ip`, `port`, `ver`, `host`, `cap`, `confianza`, `seq`,
`ts`, `visto`, `nat`. Con eso M puede enrutar sin configuración a mano.

---

## Qué prueba y qué NO prueba

| | lo prueba | lo **no** prueba |
|---|---|---|
| firma ed25519 | que el emisor tiene la clave privada | que las capacidades sean ciertas |
| `seq` + `ts` | que no es un anuncio repetido ni viejo | que el reloj del emisor vaya bien |
| `ip` payload vs origen | detecta NAT o suplantación de IP | — |
| capacidad firmada | que **esa clave dice** que sirve LLM | que responda de verdad |
| `^FLOTA` | que la clave es de esta flota | que el nodo esté sano |

Un nodo puede firmar impecablemente «tengo `llm.serve`» y estar caído. La
capacidad es **una promesa**; la verdad se sabe al usarla, y el fallo debe
degradar la confianza. Esto se documenta aquí para que nadie lo lea como una
garantía.

---

## Migración v1 → v2 (sin bandera de día D)

- Un nodo **v1** (texto) se sigue aceptando y entra en `^NODOS` con
  `confianza=no` y `cap=0`. Se ve, no se usa.
- Un nodo **v2** verifica firma y, si la clave está en `^FLOTA`, usa capacidades.
- No hace falta apagar nada: cada nodo se actualiza cuando toca.

---

## Estado de implementación (medido el 9-dic-2026)

La tabla anterior decía «falta» en siete filas. **Era falsa**: se implementó el
8-dic y no se actualizó aquí. Esta es la versión comprobada contra el cable.

| pieza | estado | prueba |
|---|---|---|
| multicast + `bind_reutilizable` + TTL 1 + `TYPE_DISCOVER` | **existe** | `lumen-flota::descubrir`; 3 nodos capturados en el grupo `239.255.77.77:9444` |
| identidad ed25519 (`firmar`/`verificar`, hex) | **existe** | `lumen-flota::identidad`; firmas verificadas de los 3 nodos |
| `^FLOTA` como registro local | **existe** | `^FLOTA` con 4 nodos (asus, l13, neferu, surface6) |
| payload binario v2 firmado | **existe** | 3 anuncios v2 decodificados, **firma ed25519 ✅ válida** en los 3 |
| máscara `cap` y su validación | **existe** | `anuncio::cap`, `DEFINIDAS`, `EXIGEN_ENTRANTES` |
| presets de `rol` → `cap` + validación al arrancar | **existe** | `PerfilRed::validar`; arranque rechazado si incoherente |
| escucha permanente (hilo lector) | **existe** | `servicio_anuncio`: socket abierto una vez, anuncio cada `TTL/3` |
| `^NODOS` con `cap`/`confianza`/`seq`/`ts` | **existe** | surface6 ve `{asus, neferu}` y no se ve a sí mismo |
| borrar `lumen-m-light::lan` y `mvm-nas::lan_bg` | **existe** | `lan_bg` eliminado; `lan.rs` **borrado** el 9-dic, `ip_local()` movido a `red.rs` |

### El envoltorio que este ADR no documentaba

El anuncio **no viaja solo**: va dentro de un frame LUMEN de **5 bytes** que este
documento omitía. Sin esto, quien implemente el parser desde el ADR falla (falló
en la verificación del 9-dic).

```
off  tam  campo
  0    1  0x80           (marca de frame)
  1    1  len            longitud del anuncio = 61 + len_id + 64
  2    2  tipo  BE       0x0008 = TYPE_DISCOVER
  4    1  0x00           (reservado)
  5    L  anuncio v2     el layout de la tabla de arriba
```

Comprobado en los tres nodos: `asus` id de 4 bytes → `len=129`, datagrama 134;
`surface6` id de 8 → `len=133`, datagrama 138; `neferu` id de 6 → `len=131`,
datagrama 136. El `len` del byte 1 cuadra exactamente con `61 + len_id + 64`.

### Las capacidades se derivan del estado, no de una lista fija

Hasta el 9-dic el nodo anunciaba siempre `mvm, llm.serve, mcp.client` (máscara
`11`), aunque tuviera RAG (`rag_scope="*"`) y expusiera MCP (`/mcp` responde).
Anunciar de menos **también es mentir**: el enrutamiento por capacidades no
puede preguntar «quién tiene corpus» si nadie enciende el bit.

Corregido en `mvm-nas::net::capacidades_reales`: `rag` se enciende si
`^RAG` tiene datos y `rag_scope != "-"`; `cron` si `^CRON` tiene trabajos;
`mcp.server`/`llm.serve` si el nodo escucha en un puerto. `^CONFIG("net_cap")`
sigue mandando si está puesto.

> **Trampa medida:** `$DATA` devuelve **1, 10 o 11** según haya valor y/o hijos.
> `^RAG("doc",1,"texto")` da **10** (descendientes sin valor propio). Exigir
> `$DATA=11` dejaba RAG apagado justo en el caso normal de un corpus indexado.
> La condición correcta es `$DATA != 0`.

### Un resto que queda a la vista

`lumen-flota::descubrir` **no** está muerto: es la capa de socket
(`Descubrimiento::unirse`, `GRUPO_POR_DEFECTO`, `interfaz_v4`) que usan
`servicio_anuncio` y `host.rs`. Lo que sobrevive de v1 dentro de él son su
`struct Anuncio` y `VERSION_ANUNCIO = 1`.

Ese resto lo usa el **binario de referencia `lumen-nodo`**, que todavía anuncia
v1. En producción no molesta (la flota corre `mvm-nas`, que anuncia v2 firmado),
pero contradice el «una sola implementación» de este ADR mientras siga ahí. Lo
correcto es migrar `lumen-nodo/main.rs` al anuncio v2 y borrar el `Anuncio` v1,
o retirar ese binario. Queda anotado, no resuelto.

### Lo que sigue sin resolverse

`^NODOS` no volcó igual en los cuatro nodos: surface6 veía a `{asus, neferu}`,
mientras **asus tenía `^NODOS` vacío** en la misma ventana. Los tres anunciaban
(firma válida, `seq` creciente). Es un fallo del volcado al latido, no del
descubrimiento — y demuestra que «anunciar» y «registrar» son dos pasos que hay
que probar por separado.

---

## Consecuencias

**A favor:** un solo protocolo, una sola identidad, y el descubrimiento deja de
ser una puerta abierta. Las capacidades permiten que la flota se organice sola
(«el nodo con `llm.serve` más cercano») sin configuración a mano, y el servidor
LLM deja de justificar un producto aparte.

**En contra:** un anuncio firmado exige que cada nodo tenga su clave — un paso de
aprovisionamiento más, y custodia (la semilla no va en el log). Además, mientras
la flota sea de tres nodos, `^FLOTA` se siembra a mano; eso está bien y es el
precio de que el registro no sea escribible por red.

**Lo que este ADR NO resuelve** (y no debe fingir que sí):

- **Atravesar NAT** (ICE/STUN/TURN): un nodo tras CGNAT no anuncia alcanzabilidad
  y sigue siendo invisible como destino.
- **Revocación de claves**: si una clave se filtra, hoy no hay lista de revocación.
- **Anti-equivocación**: un nodo puede anunciar capacidades distintas a distintos
  vecinos. Requiere consenso, y es otro ADR (el del dinero).
- **IPv6**: sólo IPv4. La LAN de PCs viejos no lo necesita hoy.
- **`discovery=seeds`**: fuera de la LAN sigue sin implementarse.
