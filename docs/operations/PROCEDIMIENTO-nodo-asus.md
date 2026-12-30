# PROCEDURE — connect the Asus as a node to cadences.app

**Date:** 2026-10-19 · **Status:** PC verified (200 OK); **Asus operational** since Dec 2026 (`operations/asus-llm-puerta-nodos.md`, 2026-12-13). _(Updated 2026-12-17: it said «Asus pending».)_

[Español](PROCEDIMIENTO-nodo-asus_ES.md)

---

## What is already done (on the PC)

| Piece | Status |
|---|---|
| `/api/nodes/sync` endpoint | ✅ deployed on `cadences.app` |
| `NODES_HMAC_KEY` secret | ✅ installed in Cloudflare (Tuna-17 quantum key, job 1233912) |
| `tools/node_link.py` client | ✅ in `lumen-protocol` |
| Auth verified | ✅ good key → 200 · bad key → **401** |

**The key is truly quantum**: 64 hex (256 bits) generated in `Tuna-17`, job `1233912`, of 2026-08-03. Id 1 of the 25 available, none used before.

---

## Step 1 — On the Asus: fetch the code

```bash
cd ~/lumen-protocol          # o donde lo tengas
git pull origin main
```

**What to expect:** you should see the new commits, including `47bf9682` (team session) and the `tools/node_link.py` files.

Verify:

```bash
ls -la tools/node_link.py
git log --oneline -3
```

---

## Step 2 — Pass the key (via file, yes)

**Do not** copy it into the repo. It goes to your home, with restricted permissions.

### Option A — from the PC (recommended if you have SSH to the Asus)

On the **PC**:

```bash
scp ~/.cadences-node.key gonzalo@<IP-DEL-ASUS>:~/.cadences-node.key
```

Then, on the **Asus**:

```bash
chmod 600 ~/.cadences-node.key
```

### Option B — by hand

On the **PC**, show the key once:

```bash
cat ~/.cadences-node.key
```

On the **Asus**:

```bash
nano ~/.cadences-node.key     # pega la clave, una sola línea, sin espacios
chmod 600 ~/.cadences-node.key
```

### Option C — without a file (environment variable, one session only)

```bash
export CADENCES_NODE_KEY="<la-clave>"
```

**I recommend A or B.** C is lost when the terminal closes.

### Checking that the file is right

```bash
wc -c ~/.cadences-node.key     # debe dar 65 (64 hex + salto de línea)
```

If it gives 65, it is right. If it gives more, it has spaces or several lines.

---

## Step 3 — Test from the Asus

```bash
cd ~/lumen-protocol
python tools/node_link.py ping
```

**What to expect:**

```
OK   status=200 :: True
```

If that comes out, **the Asus already authenticates against cadences.app**.

### If an error comes out

| Error | Cause | Fix |
|---|---|---|
| `No hay clave.` | cannot find the file | check `~/.cadences-node.key` exists |
| `FALLO status=401 :: Firma inválida.` | key different from the server's | re-copy the key from the PC |
| `FALLO status=401 :: Timestamp fuera de ventana.` | Asus clock off by > 5 min | `sudo ntpdate -s pool.ntp.org` |
| `FALLO status=503` | `NODES_HMAC_KEY` missing in Cloudflare | install it again |
| `FALLO status=405` | endpoint not deployed | `npm run deploy` in ProjectOS |
| `URLError` / timeout | no network or DNS | check `ping cadences.app` |

---

## Step 4 — Register the node

```bash
python tools/node_link.py register --node hermes-asus
```

**What to expect:**

```
OK   status=200 :: identidad verificada; persistencia de nodos pendiente
     nodo registrado: hermes-asus
```

**Honest note:** today `register` only **confirms the identity**. The `nodes` table in D1 (so the node "exists" in cadences.app with its manifest and last-seen) is the **next step**. Right now the value of this is: **authentication works between machines.**

---

## Step 5 — Test the shared turn (this one now uses PDB, not HMAC)

**Careful, this is important and has to be clear:**

`team_*` and `contract_*` work on **the node's local PDB**. For the Asus to see the PC's turns, there are **two paths**:

| Path | What it requires | Status |
|---|---|---|
| **A — shared PDB** | both pointing at the same `.db` (NAS, shared folder) | not mounted |
| **B — synchronise over HTTPS** | `pull`/`push` of turns via `/api/nodes/sync` | **the endpoint only has `ping`/`register`** |

**That is: the HMAC already works, but the exchange of turns between machines does not yet.** That is the next thing to build (`pull`/`push` with merge by id, never overwrite).

**What you can do today on the Asus:** use `team_*` locally (open turns, claim, handoff) — the mechanism works, just on its own PDB.

---

## Summary of what has to be done on the Asus

```bash
# 1. traer código
git pull origin main

# 2. clave (desde el PC: scp ~/.cadences-node.key ...)
chmod 600 ~/.cadences-node.key

# 3. probar
python tools/node_link.py ping

# 4. registrar
python tools/node_link.py register --node hermes-asus
```

**4 commands.** If step 3 gives `OK status=200`, the link is made.

---

## About security (what you raised)

Your reasoning was right: **it is like an API key**. But with nuances I applied:

| Your idea | What I did |
|---|---|
| "Use the current HMAC" | **No**: I created a new one. The current one is committed in `ProjectOS` (`FALLBACK_HMAC_KEY` in `systemone.js`) — even if the repo is private, a key in the git history is hard to revoke |
| "Store it in cadences.app" | ✅ In Cloudflare as a **secret** (never in the repo, never in the bundle) |
| "Like an API key" | ✅ Exactly: HMAC with timestamp + 5 min window + constant-time comparison |
| "It is not critical" | ✅ Agreed: the real risk was **spending your Workers AI credits**, not accessing data |

### Two pending security items

1. **Rotate `FALLBACK_HMAC_KEY`** in `systemone.js`. Even if the repo is private, that key is in the history.
2. **`NODES_HMAC_KEY` is 256 quantum bits** — there is no hurry to rotate it (brute force is not viable).

**What this key does NOT do:** it does not give access to your account, nor to D1, nor to the Cloudflare console. It only allows calling `/api/nodes/sync`. That is why your risk assessment was reasonable.
