# Puerta de los nodos para la demo: `asus-llm`

[English](asus-llm-puerta-nodos.md)

> Cómo la demo pública usa **frontera** (DS del nodo del Asus) sin llevar la clave en
> el navegador, cómo se reparte la carga entre nodos y qué pasa cuando se agota.

## Las piezas

```
navegador (lumen-wasm.cadences.app)
   │   POST /v1/chat/completions   (sin clave)
   ▼
Worker asus-llm  ──┬─ cuota OK ──→ nodo elegido (round-robin) ──→ deepseek-flash
   (clave secreta)  └─ 429 ───────→ la demo sigue en la cadena free
```

| pieza | dónde | qué hace |
|---|---|---|
| **Worker `asus-llm`** | `lumen-wasm/workers/asus-llm` | guarda la clave del nodo como secreto, cuenta la cuota, reparte entre nodos |
| **túnel `asus-llm`** | `~/.cloudflared/asus-llm.yml` | `asus-llm.cadences.app → http://127.0.0.1:8142` (L13 desde el 2-ene-2027) |
| **nodo L13** | `127.0.0.1:8142` (LMDB, `C:\LUMEN\llmsrv\llm.lmdb`) | sirve `lumen-ds-memory-plus` (deepseek-flash); antes era el nodo Asus |
| **nodo Neferu** | `neferu-llm.cadences.app` | misma puerta, apagada en el reparto hasta tener su clave |

## Migración a L13 (2-ene-2027)

El nodo estaba en el Asus (`192.168.1.20:8142`) y la máquina dejó de estar en la red.
Se reconstruyó la PDB en L13 y el túnel se reapuntó sin tocar ninguna aplicación:

| pieza | antes | ahora |
|---|---|---|
| túnel `asus-llm.yml` | `→ http://192.168.1.20:8142` | `→ http://127.0.0.1:8142` |
| nodo | Asus `C:\LUMEN\pdb.lmdb` | L13 `C:\LUMEN\llmsrv\llm.lmdb` |
| arranque | — | tarea `lumen-llmsrv` (al iniciar sesión) + `nodo-l13/arranque_llmsrv_l13.bat` |
| provider de Hermes | `basurl 192.168.1.20` | `https://asus-llm.cadences.app/v1` + token nuevo |
| nombre del provider | `asus` | **`asus` (se queda)** — por eso nada más cambia |

**La cadena `^LLMFREE` se rehízo**: el `nvidia/nemotron-3-super-120b:free` que era el
`DEFAULT_MODEL` del binario **ya no existe en OpenRouter**. Cadena viva (probada una a una
el 2-ene-2027): `nemotron-3-ultra-550b-a55b:free` → `particle-ai/particle-1:free` →
`gemma-4-31b-it:free` → `z-ai/glm-5.3:free` → `nemotron-3.5-lightning:free` (los tres
últimos daban 429 en el momento de montarlo: entran como respaldo).

**Config que lleva la PDB** (todo en `^CONFIG`):

```m
S ^CONFIG("llm_key_openrouter")="<key>"
S ^CONFIG("llm_key_deepseek")="<key>"
S ^CONFIG("llm_tokens")="l13:<token>"
```

**Verificado**: `/health` → 200 (`nodo: L13`, `modo: free+ds`); sin token → 401;
`lumen-free` → `via: free` (nemotron); `lumen-auto` → `via: deepseek`;
`/v1/models` → 12 (5 de cadena + 7 alias); por el túnel → 200; y desde Hermes
(`--provider custom:asus -m lumen-free`) → responde.

### El eslabón que faltaba: la clave LUMEN del Worker

El Worker **no** usa `^CONFIG("llm_tokens")`. Lee su registro de nodos de **KV**
(`CUOTA` → `registro:nodos`): `[{nombre, url, clave, experto}]`, y esa `clave` es
una **clave LUMEN** (`lm_<id 16hex>_<secreto 64hex>`). El nodo la valida así
(`serve.rs`, `resolve_auth`):

```
^LLMKEY(<id>,"hash") == HMAC-SHA256(LUMEN_KEY_PEPPER || "lumen-dev-pepper", <secreto>)
```

Con la PDB rehecha, esa entrada **no existe** y el Worker recibe *«modelo no
permitido»* / 401 aunque el túnel y el nodo estén perfectos. Como el secreto
**no se guarda** (solo su hash), hay dos caminos: **crear una clave nueva con
`POST /admin/keys` y actualizar el registro de KV**, o **registrar el hash de la
clave que el Worker ya tiene** (lo que se hizo, sin tocar el Worker):

```m
S ^LLMKEY("<id>","hash")="<hmac-hex>"
S ^LLMKEY("<id>","label")="worker-demo"
S ^LLMKEY("<id>","role")="subscriber"
S ^LLMKEY("<id>","workspace")="demo"
```

⚠️ `role` importa: el Worker solo admite `lumen-ds`, `lumen-ds-memory` y
`lumen-ds-memory-plus` (`MODELOS` en `src/index.js`), y los alias de memoria
exigen rol `subscriber` o superior. Y el `pepper` manda: si algún día se define
`LUMEN_KEY_PEPPER`, todos los hashes guardados dejan de validar.

Verificado el 2-ene-2027: `POST /v1/chat/completions` por el Worker con
`lumen-ds-memory-plus` → 200, `model: deepseek-flash`, `via: deepseek`.

### Lo que neferu tiene y L13 no (pendiente si se migra)

`/health` de neferu dice `modo: free+ds+tom`; el de L13, `free+ds`. **`tom` es la fuente 2
(Workers AI)** y se enciende con dos claves en la PDB:

```m
S ^CONFIG("tom_worker_url")="<url del Worker>"
S ^CONFIG("ddp_hmac_key")="<clave HMAC>"
```

Sus modelos salen por `/v1/models` como `tom/QWEN`, `tom/FAST`, `tom/GRANITE`, `tom/CHEAP`.
Sin esas dos claves, un nodo que sustituya a neferu **sirve menos** que el original.

Y el token del nodo: el que manda es `/volume1/backup/neferu/llmsrv.key` **en la NAS**
(32 car.), no el que guarda Hermes en `LUMEN_LLM_TOKEN_NEFERU` (era de 48 y daba 401).
Si hay que sincronizarlo: leer el fichero, ponerlo en el `.env`, sin imprimir el valor.

⚠️ Si el Asus vuelve, **no basta con reconectar su túnel**: habría que crear otro
hostname, porque `asus-llm.cadences.app` ya apunta a L13.

## La clave del nodo

Formato del motor: **`lm_<id 16 hex>_<secreto 64 hex>`**. En la PDB:
`^LLMKEY(id,"hash")` guarda `HMAC-SHA256(pepper, secreto)`; el secreto no se guarda
nunca. El rol decide qué modelos se pueden pedir:

| rol | modelos |
|---|---|
| `free` | `lumen-auto`, `lumen-free`, `lumen-memory` |
| `subscriber` | + `lumen-ds`, `lumen-ds-memory`, `lumen-ds-memory-plus` |
| `pro` / `admin` | + `lumen-ds-pro` |

La clave de la demo es `voz-demo`, rol `subscriber`. **Nunca** se sirve `pro`.

## Cuota

- Por **IP y día** (`ip:<ip>:<aaaa-mm-dd>` en KV `CUOTA`), `LIMITE` = 20
  [Actualizado 29-dic-2026: en `wrangler.toml` hoy `LIMITE = "600"` (y el
  defecto del código si falta es 5). El número vive en la config, no en el doc.]
- Con **clave de cortesía** (`X-Cortesia: <clave>`), el límite es el de esa clave
  (KV `CLAVES`: `k:<clave>` → `{nombre, limite, revocada}`), con contador propio.
- Al agotarse: **429** con `type: "cuota"`; la demo lo detecta y sigue en la cadena
  gratuita. No hay error para el usuario, solo un chip que lo dice.

## Reparto entre nodos

**Round-robin con caída**, no carrera: se elige un nodo por turno (contador `rr` en
KV) y, si falla, se prueba el siguiente. Una carrera (mandar a los dos y quedarse el
primero) **dobla el coste** sin necesidad; el reparto ya baja la latencia media.

`X-Nodo: asus` fuerza un nodo concreto (para pruebas). La respuesta incluye `nodo`
para saber quién contestó, y `fallos` si hubo que reintentar en otro.

## Comprobar que está sano

```bash
curl https://asus-llm.gonzalomonzonc.workers.dev/nodos \
  -H "Origin: https://lumen-wasm.cadences.app"
# {"ok":true,"nodos":["asus"],"apagados":["neferu"],"limite":20}

curl https://asus-llm.cadences.app/health          # el nodo directo
```

## Activar Neferu

1. Conseguir/crear una clave del nodo Neferu con rol `subscriber`.
2. `wrangler secret put NEFERU_KEY --name asus-llm` (la URL ya está en `wrangler.toml`).
3. Redesplegar. El reparto pasa a dos nodos sin tocar la demo.

## Lo que **no** hace

- No expone modelos `pro` ni permite elegir modelo desde el navegador.
- No manda la misma pregunta a dos nodos a la vez.
- No sustituye al nodo: si el Asus está apagado, la demo va en free y se ve en el chip.
