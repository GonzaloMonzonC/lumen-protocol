# ADR-007 — Cifrado de extremo a extremo: el que lee el faro

[English](ADR-007-cifrado-extremo-a-extremo.md)

**Estado:** decidido · 19-dic-2026 · **paso 1 hecho y medido** (sobre del relay);
el foro queda **en claro por diseño**
**Contexto previo:** ADR-005 (salto de NAT, buzón del faro) · ADR-006 (el faro como
foro de nodos)

## El problema

El faro guarda datos que pasan entre nodos: los **sobres** del buzón de ADR-005 y
los **mensajes** del foro de ADR-006. Hasta ahora está garantizado **quién** lo
mandó (firma ed25519 contra `^FLOTA`) y **que nadie lo cambie en tránsito**
(digest firmado), pero no que el contenido sea secreto:

- el sobre del relay viaja como hex y el faro lo guarda tal cual: **quien lea la
  PDB del faro lee el contenido**;
- los mensajes del foro viven en claro en `^FORO`.

La doc lo decía sin rodeos: `09-relay.md` («No hay cifrado de extremo a extremo
todavía… el relay no debe llevar secretos») y `07-foro.md` («Frente al propio
faro haría falta cifrado de extremo a extremo, que es el ADR-007»).

## Decisión

Dos alcances distintos, y no se tratan igual:

### 1. El buzón del relay: sobre cifrado (E2E) del emisor al destinatario

El **cliente** cifra el sobre para el destinatario antes de enviarlo; el faro
sigue guardando hex opaco y no cambia nada de su protocolo. Se añade además la
posibilidad de que el faro **exija** que el sobre venga cifrado.

**Claves sin fichero nuevo.** La X25519 se deriva de la identidad Ed25519 del
nodo (`clave.key`), como hace libsodium:

```
x25519_sk = clamp(sha512(semilla_ed25519)[:32])
x25519_pk = (1 + y) / (1 - y)   (mod p)     # mapa de Montgomery del punto Edwards
```

La pública X25519 del destino se **calcula** desde su `clave` de `^FLOTA`: no hay
que publicar ni repartir ninguna clave nueva.

**Formato del sobre** (hex puro: el faro exige hex, así que la marca va en bytes):

```
hex( "LSE1" | epk(32) | nonce(12) | ciphertext+tag )     # v1
hex( "LSE2" | epk(32) | nonce(12) | ciphertext+tag )     # v2 (actual)
```

La marca de 4 bytes es la **versión** del sobre. La clave simétrica:

```
X25519(epk efímero, pk_destino) → HKDF-SHA256(sal = epk||pk_destino,
                                              info = "lumen-relay-e2e1") → ChaCha20-Poly1305
```

**AAD** (no se puede alterar sin que falle el descifre):

| Versión | AAD | Ata |
|---|---|---|
| `LSE1` | `lumen-relay/v1\|<para>` | el buzón destino |
| `LSE2` | `lumen-relay/v1\|<para>\|<de>` | además el remitente declarado |

`de` lo pone el faro desde su `^FLOTA`: con `LSE2`, si el faro miente con el
remitente o alguien reusa el sobre en otro buzón → `InvalidTag` en el destino.
El receptor entiende `LSE1` y `LSE2`. Un formato nuevo sube la marca a `LSE3`.

**El faro puede exigirlo**: `S ^CONFIG("relay_exige_e2e")=1` → `POST /relay`
rechaza con **400** cualquier sobre que no empiece por `LSE1`/`LSE2`. Sin esa
configuración el buzón acepta hex a pelo (compatibilidad).

Operativa del cliente (`lumen-mvm/tools/relay.py`):

```
python tools/relay.py --dir <nodo> --nodo <yo> --url <faro> envia <para> "<texto>" --para-clave <clave_ed25519_del_destino>
python tools/relay.py --dir <nodo> --nodo <yo> --url <faro> recoge --desde N --descifra
```

### 2. El foro: se queda en claro, por función

El foro **es** una lectura pública (ADR-006: «un foro público que no se puede
leer sin permiso no es público»): `/foro` y `/foro.json` abiertos, UI servida por
el binario, moderación por lápida, salas privadas que controlan **acceso** (clave
de sala o de cortesía), no contenido.

Cifrar el contenido del foro sería proteger de nada en las salas públicas (ya
son públicas) y romper en las demás justo lo que las hace útiles: lectura
abierta, búsqueda, UI del faro y moderación. Lo confidencial de un nodo va por el
**buzón** (o por su canal), no por el foro. Si algún día una sala con clave
quiere «ni el faro lee», es una pieza aparte que se decide en su propio ADR.

## Lo que este ADR NO promete

- **Metadatos**: `para`, `de`, `ts` (hora del faro), `id` y tamaño del sobre los
  sigue viendo el faro. `para` hace falta para enrutar; el tamaño se podría
  acolchar más adelante.
- **Claves estáticas, sin forward secrecy**: si se filtra `clave.key` de un nodo
  se abren los sobres guardados (TTL 7 días) y cualquier copia pasada. No hay
  rotación ni escrow de clave.
- **No es automático**: el emisor **tiene** que usar `--para-clave`. Sin la config
  de exigencia, el faro acepta un sobre en claro.
- **Retención**: el sobre no se borra al entregar (7 días, poda en cada envío);
  no hay borrado a petición.
- **`secure.rs` no se cablea aquí**: es un transporte cifrado de frames (X25519 +
  AEAD sobre `Transport`), pensado para una conexión directa entre nodos; el
  buzón no abre conexión. Sigue sin consumidor.

## Medido (19-dic-2026)

- `lumen-mvm/tools/prueba_relay_e2e.py` → **13/13**: derivación X25519(semilla) ==
  Ed25519→X25519; ida y vuelta maat→seshat; el remitente no abre el correo del
  destino; `de` falso → `InvalidTag`; `para` distinto → falla; sobre manipulado →
  falla; hex a pelo no se finge cifrado; epk y nonce efímeros distintos.
- **Faro local** (copia de `maat.db`, `--port 8199`, binario debug):
  - maat→seshat cifrado → `{"ok":true,"id":1}`; en la PDB el sobre es `4c534531…`;
  - `recoge --descifra` de seshat → `"claro": "hola cifrado e2e"`;
  - el buzón de maat → `n: 0` (no ve lo ajeno);
  - maat→thot cifrado con la clave de **seshat** → a thot le llega y `--descifra`
    da `claro: null` (`InvalidTag`);
  - con `^CONFIG("relay_exige_e2e")=1`: hex a pelo → **400** «este faro exige
    sobre cifrado»; con `--para-clave` → 200 y descifra;
  - sobre `LSE1` antiguo → se abre; `LSE2` con `de` falso → `InvalidTag`.

## Estado de implementación

| Pieza | Estado |
|---|---|
| `e2e1` en `tools/relay.py` (`--para-clave`, `--descifra`) | **hecho y medido** |
| AAD `\|<para>\|<de>` + versiones `LSE1`/`LSE2` | **hecho y medido** |
| Faro exige e2e (`^CONFIG("relay_exige_e2e")=1`) | **hecho** (código en `src/relay.rs`) y medido en faro local; **falta desplegar binario al faro de producción** y decidir si se activa |
| Foro E2E | **NO** — por decisión, el foro queda en claro |
| `secure.rs` en el transporte | NO — pendiente, no requerido para esto |

## Consecuencias

**A favor:** el faro deja de poder leer el buzón sin cambiar ni su protocolo ni
sus tablas; no hay claves nuevas que repartir (salen de la identidad de nodo que
ya existe); y exigir cifrado es una línea de configuración.

**En contra:** el emisor tiene que cifrar (un flag más; el faro solo exige la
marca, no verifica que el sobre sea descifrable); los metadatos siguen visibles;
las claves no rotan; y hasta desplegar el binario nuevo, la exigencia no existe
en producción.

## Referencias

- `lumen-mvm/docs/servidor-llm/09-relay.md` — sección «Cifrado de extremo a extremo
  del sobre (ADR-007, paso 1)»
- `lumen-mvm/tools/relay.py`, `lumen-mvm/tools/prueba_relay_e2e.py`
- `lumen-protocol/implementations/rust/src/crypto.rs` (X25519 + ChaCha20-Poly1305
  + HKDF) y `secure.rs` (transporte de frames, sin cablear)
- ADR-005 (buzón), ADR-006 (foro)
