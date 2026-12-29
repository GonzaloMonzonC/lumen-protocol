# Epoch quota — what custody alone cannot stop

> 2026-11-26. Fourth and last "weeks" piece of the reconvergence design.
> Code: `lumen-nodo/src/cota_epoch.rs` + `epoch::verificar_con_cota`

[Español](COTA-DE-EPOCH_ES.md)

---

## 1 · The attack, as Smith described it

> *"Anyone with a drone's key manufactures `epoch = 2^63`, and since the merge is
> monotonic, that seal is an **irreversible absorbing state** — you cannot undo it
> without violating 'never delete'."*

## 2 · Why custody is not enough

The chain of custody (`epoch.rs`) demands **each jump be signed**. It prevents
inventing a jump from 3 to 1000 without signing the 997 intermediate ones.

**But a compromised node can sign them all.** It has the key.

Verified in a test:

```
atacante firma 100 saltos validos
[OK] la custodia los acepta: Valido      ← EL AGUJERO
```

**The signatures are valid. Custody has nothing to object to.**

## 3 · The quota

A second independent check: **is this total jump credible?**

| Attack | What stops it |
|---|---|
| Unsigned jump | custody |
| **1000 jumps signed by a compromised node** | **the quota** |

```
[OK] la cota lo detecta y NO lo absorbe
     epoch 0 -> 100: salto de 100, cota 1 — puede ser reinstalacion legitima
     o un nodo comprometido. NO se absorbe: requiere revision
```

## 4 · Quarantine, not rejection

The verdict **is not "invalid"**: it is **"not absorbed, requires review"**.

That distinction matters. A large jump can be:
- A drone reinstalled after losing its configuration (legitimate)
- A compromised node (attack)

**You cannot know which.** So the branch is set aside and **the node keeps operating
with the good one**:

```
[OK] la rama atacante queda apartada
[OK] la rama buena sigue operando
[OK] un operador puede liberarla tras revisar
```

## 5 · The reason text says what is known, not what is assumed

```
epoch 0 -> 5000: salto de 5000, cota 1 — puede ser reinstalacion legitima
o un nodo comprometido. NO se absorbe: requiere revision
```

**It does not say "attack".** It cannot be known. It says both possibilities and
leaves the decision to whoever has context.

## 6 · And a detail that avoids a CPU attack

**The quota is checked BEFORE verifying the signatures.**

If not, an attacker could send a huge epoch with 10,000 signed jumps and force the
node to verify 10,000 Ed25519 signatures before rejecting it. On the NAS that is
**3.5 ms per signature**: 35 seconds of CPU per message.

Checking the quota first costs **one subtraction**. It is the difference between a
denial-of-service attack and nothing.

## 7 · It is configurable, because the number depends on the deployment

| Deployment | Reasonable quota |
|---|---:|
| Drone that is never touched | **1** (default) |
| Drone that is reinstalled often | 5-10 |
| Fleet with frequent maintenance | 20+ |

```
[OK] cota 1  -> cuarentena (salto de 8)
[OK] cota 10 -> aceptado (salto de 8)
```

## 8 · What this does NOT do

**It does not prevent the attack.** Smith was explicit:

> *"Without consensus, a compromised drone owns the sky. The only honest thing is to
> **detect**, not prevent."*

A compromised node **can** keep writing valid facts with the key it has. The quota
detects the **epoch jump**, which is the way to take control of the state. The other
ways need:
- **Escrow** (a single emitter per resource) — months
- **Consensus / BFT** — years

## 9 · Design state

| Piece | Status |
|---|---|
| **Typed facts** | ✅ |
| **Recalculable digest** | ✅ |
| **Explicit conflict fact** | ✅ |
| **Epoch quota (quarantine)** | ✅ |
| Per-resource ownership (escrow) | ⬜ months |

**The four "weeks" pieces are complete. 279 tests green.**

## 10 · What is left to close reconvergence

The pieces are there, but **they are not wired to each other**:

- **`recibir_hechos` does not call `verificar_con_cota`.** The function is tested; it
  needs to be used at reception.
- **The hub does not emit conflict facts automatically.** Same: tested, not wired.
- **Quarantine is not persisted.** Today it lives in a `Cuarentena`'s memory; if the
  node restarts, it is forgotten — the same mistake we fixed with conflicts.

**That is plumbing, not design.** And it is what comes next.
