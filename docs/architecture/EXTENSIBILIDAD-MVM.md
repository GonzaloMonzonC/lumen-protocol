# EXTENSIBILITY — MVM (Lumen M-Light) — Internet Access (F1)

> Status: **CLOSED** — verified E2E 2026-08-17.
> See also: `docs/PDB-SYNC.md`, skill `lumen-mvm-development`.

[Español](EXTENSIBILIDAD-MVM_ES.md)

## 1. Full HTTP device (host.rs)

The MVM (Rust, `lumen-m-light`) now reaches the Internet with full HTTP, no
technical debt. It replaces the previous bare `get/post` (no headers, no timeout,
no status).

### Call from M

```
; GET with timeout
W $DEVICE("http:get","https://example.com")

; GET with headers + timeout
W $DEVICE("http:get","https://api.example.com/x","{""User-Agent"":""Mozilla/5.0""}","30")

; POST with JSON body + headers + timeout
W $DEVICE("http:post","https://<tu-worker>.workers.dev/v1/fetch","{""url"":""https://example.com""}","{""x-api-key"":""KEY""}","60")

; HEAD / PUT / DELETE — same signature
```

### JSON response contract (always structured)

```json
{"status": 200, "ok": true, "body": "...", "truncated": false}
{"status": 0, "ok": false, "body": "device error message"}
```

Fields: `status` (HTTP, 0 = network failure), `ok` (status 2xx/3xx), `body`
(text or serialised JSON), `truncated` (response > 200KB).

### Device parameters

| # | arg | description |
|---|-----|-------------|
| 1 | `action` | `get` \| `head` \| `post` \| `put` \| `delete` |
| 2 | `url` | full URL |
| 3 | `body` | (post/put only) raw body |
| 4 | `headers` | JSON `{"Header":"value"}` (optional) |
| 5 | `timeout` | seconds 1–300 (optional, default 30) |

Defaults applied: browser `User-Agent` (avoids WAF 403), `Content-Type:
application/json` if there is a body, 200KB read limit.

### SSRF guard (2026-08-18)

The device **blocks before connecting** any local/private host: `localhost`,
literal private/loopback/link-local/unspecified IPs, and hostnames that resolve
(all their IPs) to internal ranges (protection against DNS → internal IP). Clear
error: `HTTP: SSRF bloqueado: ...`. minreq does not follow redirects
automatically → the guard is applied per call.

```
$DEVICE("http:get","http://127.0.0.1:8082/health")  → error: HTTP: SSRF bloqueado: IP privada 127.0.0.1
$DEVICE("http:get","https://example.com")           → OK (public)
```

## 2. M-LIGHT PITFALL — doubled quotes (CRITICAL)

**The M lexer does NOT understand `\"`. Quotes inside a string are DOUBLED:**

```
OK    : "http:post","url","{""a"":""b""}"
FAILS : "http:post","url","{\"a\":\"b\"}"   → undefined variable
```

When generating M code from Python/JSON: `body.replace('"', '""')` before
interpolating.

## 3. Free web research stack (F1)

```
M (local MVM) ──$DEVICE("http:post")──▶ Tom /v1/fetch (CF Worker, free)
                                        │ CF native fetch + browser UA
                                        │ 25s timeout · 150KB limit (streaming)
                                        │ text extraction (title + clean body)
                                        │ mode=resume → GRANITE summary (free)
                                        └──▶ {status, title, text|summary, truncated}
```

- **Tom `/v1/fetch`** — deployed on Cloudflare Workers (2026-08-17); the worker URL
  is ecosystem-internal, not published.
  Body: `{url, mode: 'text'|'resume'|'raw', max_chars}`. Auth: `X-DDP-HMAC` or
  `x-tom-key` (global middleware).
- **Cost: 0 €** (Workers free plan + Workers AI).
- **Use from M** (verified E2E 2026-08-17: M → Tom → Wikipedia → summary in M).

## 4. Following phases (noted in Angi)

- **F2** — Limits: CF free = 10ms CPU/request; split fetch from summary if there
  are timing problems; consider HTMLRewriter streaming (Porto's contribution).
- **F3 — XLA / local-process device**: MVM launching OS processes (browser,
  Playwright) from M code — the modern `$ZF`, with the *local per-scope* nuance
  (the VMs live on local machines; the PDB only syncs data between dispersed
  cores). Use case: XLA (X Local Agent, business-only) — Angi task registered.
- **Tom security**: `TOM_API_KEY` in the local wrangler.toml is a placeholder
  (`"***"`) — put the real secret (`wrangler secret put TOM_API_KEY <real>`).

## 5. Starting poli_server (process pitfall)

`poli_server.py` starts the HTTP `:8082` and THEN enters the MCP loop (stdin).
**If stdin is closed, the process dies** (and with it the HTTP).
To launch it as a daemon:

```bash
tail -f /dev/null | python poli_server.py   # stdin open forever
```

(A plain background start can die silently when the parent's stdin closes.)
