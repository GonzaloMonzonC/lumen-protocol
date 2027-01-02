# Node gateway for the demo: `asus-llm`

> How the public demo uses **frontier** (the DS model of the Asus node) without carrying
> the key in the browser, how the load is shared between nodes and what happens when it
> runs out.

[Español](asus-llm-puerta-nodos_ES.md)

## The pieces

```
navegador (lumen-wasm.cadences.app)
   │   POST /v1/chat/completions   (sin clave)
   ▼
Worker asus-llm  ──┬─ cuota OK ──→ nodo elegido (round-robin) ──→ deepseek-flash
   (clave secreta)  └─ 429 ───────→ la demo sigue en la cadena free
```

| piece | where | what it does |
|---|---|---|
| **Worker `asus-llm`** | `lumen-wasm/workers/asus-llm` | stores the node key as a secret, counts the quota, shares between nodes |
| **`asus-llm` tunnel** | `~/.cloudflared/asus-llm.yml` | `asus-llm.cadences.app → http://127.0.0.1:8142` (L13 since 2027-01-02) |
| **L13 node** | `127.0.0.1:8142` (LMDB, `C:\LUMEN\llmsrv\llm.lmdb`) | serves `lumen-ds-memory-plus` (deepseek-flash); formerly the Asus node |
| **Neferu node** | `neferu-llm.cadences.app` | same gateway, switched off in the sharing until it has its key |

## The node key

Engine format: **`lm_<id 16 hex>_<secret 64 hex>`**. In the PDB:
`^LLMKEY(id,"hash")` stores `HMAC-SHA256(pepper, secret)`; the secret is never stored.
The role decides which models can be requested:

| role | models |
|---|---|
| `free` | `lumen-auto`, `lumen-free`, `lumen-memory` |
| `subscriber` | + `lumen-ds`, `lumen-ds-memory`, `lumen-ds-memory-plus` |
| `pro` / `admin` | + `lumen-ds-pro` |

The demo's key is `voz-demo`, role `subscriber`. **Never** serves `pro`.

## Quota

- Per **IP and day** (`ip:<ip>:<aaaa-mm-dd>` in KV `CUOTA`), `LIMITE` = 20
  [Updated 2026-12-29: in `wrangler.toml` today `LIMITE = "600"` (and the code's default
  if missing is 5). The number lives in the config, not in the doc.]
- With a **courtesy key** (`X-Cortesia: <key>`), the limit is that key's (KV `CLAVES`:
  `k:<key>` → `{nombre, limite, revocada}`), with its own counter.
- When it runs out: **429** with `type: "cuota"`; the demo detects it and continues on
  the free chain. There is no error for the user, only a chip that says so.

## Sharing between nodes

**Round-robin with fallback**, not a race: a node is chosen in turn (counter `rr` in KV)
and, if it fails, the next is tried. A race (send to both and keep the first) **doubles
the cost** without need; the sharing already lowers the average latency.

`X-Nodo: asus` forces a specific node (for tests). The response includes `nodo` to know
who answered, and `fallos` if it had to retry on another.

## Checking that it is healthy

```bash
curl https://asus-llm.gonzalomonzonc.workers.dev/nodos \
  -H "Origin: https://lumen-wasm.cadences.app"
# {"ok":true,"nodos":["asus"],"apagados":["neferu"],"limite":20}

curl https://asus-llm.cadences.app/health          # el nodo directo
```

## Enabling Neferu

1. Get/create a key of the Neferu node with role `subscriber`.
2. `wrangler secret put NEFERU_KEY --name asus-llm` (the URL is already in `wrangler.toml`).
3. Redeploy. The sharing moves to two nodes without touching the demo.

## What it does **not** do

- It does not expose `pro` models nor allow choosing the model from the browser.
- It does not send the same question to two nodes at once.
- It does not replace the node: if the Asus is off, the demo goes on free and it shows in
  the chip.
