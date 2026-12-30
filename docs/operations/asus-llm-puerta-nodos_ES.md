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
| **túnel `asus-llm`** | `~/.cloudflared/asus-llm.yml` | `asus-llm.cadences.app → http://192.168.1.20:8142` |
| **nodo Asus** | `192.168.1.20:8142` (LMDB) | sirve `lumen-ds-memory-plus` (deepseek-flash) |
| **nodo Neferu** | `neferu-llm.cadences.app` | misma puerta, apagada en el reparto hasta tener su clave |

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
