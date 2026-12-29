# Chain of custody of the epoch

> 2026-11-24. Closes point 4: the epoch can no longer be raised at will.
> Code: `src/epoch.rs` · Tests: `tests/epoch_custodia.rs`

[Español](DDP-EPOCH-CUSTODIA_ES.md)

---

## 1 · The hole it closes

With `instance_id` and `epoch` (v2 format) a reinstall can already be told apart
from an impersonation. But **the jump was not controlled**: anyone with the boat's
key could declare `epoch = 999999` and win every comparison.

The boat's key is already powerful (it signs facts). But **the epoch is the order
between histories**. If whoever shouts loudest decides it, there is no order.

## 2 · The rule

Each epoch jump is **signed with the boat's key over the previous epoch**:

```text
E0 ──firma(E0)──▶ E1 ──firma(E1)──▶ E2 ──firma(E2)──▶ E3
```

To be at `E3` you have to present the whole chain. **Having the key is not enough:
you have to prove continuity.**

And the jump is **one at a time** (`SALTO_MAXIMO = 1`). Allowing jumps of N would
open the door to "I was at 3 and now at 1000" without presenting the 997 steps.

## 3 · Implementation

```rust
let salto = SaltoEpoch::crear(0, 1, "inst-NUEVA", &identidad)?;
// ...travels with the facts...
verificar_cadena(epoch_conocido, epoch_pretendido, &saltos, &clave) -> Custodia
```

`Custodia` distinguishes five cases, so the operator knows **what** failed:

| Variant | What happened |
|---|---|
| `Valido` | reached, with chain |
| `FaltanSaltos { desde, hacia }` | there is a gap in the chain |
| `FirmaInvalida { desde, hacia }` | a jump does not verify |
| `SaltoDemasiadoGrande` | a jump jumps more than one |
| `Retroceso` | the claimed epoch is earlier |
| `FueraDeCota { veredicto, motivo }` | an impossible jump: **not absorbed, goes to quarantine** (added; see [Epoch quota](COTA-DE-EPOCH.md)) |

`verificar_con_cota()` checks the quota first ([Epoch quota](COTA-DE-EPOCH.md)): an
impossible jump does not get to verify 1,000 signatures (which an attacker could
provoke at will — CPU denial). Within the quota, it verifies the chain.
[Updated 2026-12-29: the enum has 6 variants; `FueraDeCota` was missing.]

And it is **connected to reception**: `recibir_hechos_custodiados()` filters the
facts whose epoch does not pass custody before storing them.

**The module alone was not enough.** A verifier nobody calls is an illusion of
security — the same mistake that already appeared with the block seal.

## 4 · Verified

```
[OK] reinstalacion con salto firmado (0->1)      -> Valido
[OK] epoch 999 SIN cadena                        -> FaltanSaltos { 0, 999 }
[OK] salto firmado por un impostor               -> FirmaInvalida
[OK] salto de 0 a 5 (de golpe)                   -> rechazado al crear
[OK] retroceso de epoch 5 a 2                    -> Retroceso
[OK] recepcion con epoch 99 sin cadena           -> 0 aceptados, 0 guardados
[OK] reinstalacion legitima                      -> 5 aceptados, 5 guardados
[OK] hecho v1 (sin epoch)                        -> entra sin custodia
[OK] cadena 0->1->2->3 completa                  -> Valido
[OK] cadena con el salto 1->2 quitado            -> FaltanSaltos
```

**202 tests in `lumen-nodo`, all green.**

## 5 · Why this is NOT consensus

There is no voting or quorum. It is a **verifiable chain of signatures**: a node
checks by itself whether an epoch is legitimate, without talking to anyone.

That is exactly what a boat without coverage needs. The paper does not ask for
consensus, and adding it would have brought latency and complexity for a problem
that does not need it.

## 6 · What it does NOT solve (and has to be decided someday)

**If the key is lost, the jump cannot be signed.**

The boat is trapped in its epoch: it can keep writing facts, but cannot reinstall
with a new one. The only way out would be a **recovery epoch signed by the
shipowner root** — and today the root **signs certificates, not recoveries**.

It is deliberately outside this module: **we do not want an automatic mechanism to
be able to bypass custody**. It is an operator decision with a fleet signature, not
a protocol shortcut.

## 7 · What is left

1. **Recovery epoch** (above): decide whether to add it and with which signature.
2. **Conflict policies per branch**: `por_epoch` and `por_rama`. Now that the epoch
   is reliable, `por_epoch` already makes sense.
3. **Fleet replicating to a hub** with epoch custody included.
