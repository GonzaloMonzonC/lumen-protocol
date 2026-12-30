# ADR-008 — Dynamic routes: an endpoint is a row

**Status:** accepted and implemented · 2026-12-10

[Español](ADR-008-rutas-dinamicas_ES.md)

## A precedent from 2001

It is not a new idea here: in 2001 Gonzalo built, alone, an HTTP server on Micronetics MSM in PHP/ASP style —
HTML files with tags that executed M code, with MSM *jobbing* to serve several connections in parallel.
Twenty-five years later the problem is the same: **that the HTML and the logic live where the datum lives**.
What changes is the limit: back then it was the machine; now it is the interpreter's execution budget.

## The problem

Every new endpoint on the node demanded recompiling and redeploying: two minutes on x86, two more on ARMv7,
three machines. For a configuration screen or a small management program — what is asked for often — the
cycle is disproportionate.

## Decision

**The server consults the PDB when a route does not exist in the code.**

```
^RUTA("/r/hola","rutina") = "%HOLA"
^RUTA("/r/hola","auth")   = "abierto" | "firma"
^RUTA("/r/hola","ms")     = 2000
^RUTA("/r/hola","autor")  = "maat"
^RUTA("_lista")           = "/r/hola,…"
```

The contract with the routine is two globals, not a function signature:

```
ENTRADA   ^HTTP("req","metodo"/"ruta"/"query"/"cuerpo")
SALIDA    ^HTTP("res","estado"/"tipo"/"cuerpo")
```

> **AMENDMENT (2026-12-28): the global carries the request id.**
> `^HTTP("req", …)` was **a single set of globals for the whole node** and the serve attends each connection
> in its thread: two requests at once **stepped on each other's** body and response (measured: `boot` +
> `gestiones` + `cambios` + `altas` in parallel → `cambios`/`altas` returned 200 with 0 bytes). Now:
>
> ```
>                  $1 = id de petición (monótono, por proceso)
> ENTRADA    ^HTTP(<id>,"req","metodo") (…,"ruta") (…,"query") (…,"cuerpo")
> SALIDA     ^HTTP(<id>,"res","estado") ("tipo")   ("cuerpo")
> ```
>
> The id enters the routine as `$1` (`D ^RUTINA(id)`) and in `$J` (job_id). Also each request runs on a
> **twin host** (its own `^HTTP`, without mutex), so they can really go in parallel.

That way a route can be written by anyone who knows M, without knowing the server.

## The security doubt, and what resolved it

Running a routine from HTTP is **remote execution**. The real risk is not the access — that is controlled by
`auth` and the signature — but that **the routine runs in the server's thread**: an infinite loop hangs the
node and **a Rust thread cannot be killed**.

The initial design said: run in a child process with `--ro` and timeout. On reading the code, the answer was
already inside: **the interpreter yields** (`run_slice` with a step budget) and `mcp_run` already exploits it
with a time cap. A routine that hangs **exhausts its budget and is cut**, without touching the thread.

Consequence: **the child is not needed**. The route runs in process, it can write to the PDB (which is what a
form needs), and the node does not fall.

| | |
|---|---|
| Default budget | 2000 ms, maximum 5000 (`^RUTA(...,"ms")`) |
| When it runs out | 500 with the reason, the node stays alive |
| Writing | allowed: the routine belongs to the node's owner |

## Who can register a route

**Only with a node signature** (`ruta_registrar`). A route is attack surface: whoever registers chooses what
code is executed on each request. The registry stores the author.

`auth = "abierto"` (default) or `"firma"`. A `"firma"` route also demands the fleet signature in the header,
like `mcp:call`.

## Non-existent routes

With authentication configured, an unknown route answers **401, not 404**: the node does not confirm which
routes exist to whoever has not identified themselves. It was measured and it is deliberate.

## Consequences

**In favour:** adding an endpoint stops being a deployment. An agent can register a route and serve its own
screen in the same minute. And it fits LUMEN's idea: *an agent is a row*; now **an endpoint too**.

**Against:** the attack surface grows with each route, and the node starts hosting hand-written code that
does not pass review beyond that of whoever signs. Mitigation: `^RUTA("_lista")` allows auditing at a glance
what is registered, and each route stores its author.

## Status

Implemented and measured: `/r/hola` serves HTML from `%HOLA` without a token, with the query intact
(`?x=1&y=2`), and answers 500 with a reason if the cap is exceeded.
