# DDP end to end — fleet verification

> 2026-11-24. Closes the missing link: **prove that the logbook comes from a boat
> of MY fleet**, not just that someone with a key signed it.
> Code in `src/hechos_wire.rs` · tests in `tests/flota_e2e.rs`.

[Español](DDP-FLOTA-E2E_ES.md)

---

## 1 · The difference it resolves

| Before | Now |
|---|---|
| "someone with this key signed this" | **"this key belongs to a boat of my fleet"** |
| Anyone generates a key pair and signs | Only boats certified by my shipowner root |
| The receiver trusts a loose key | The receiver trusts its **shipowner root** |

Without this, an attacker generates an Ed25519 pair, writes 300 GPS samples that are
perfectly chained and signed, and the hub accepts them as good. The cryptography was
fine; what was missing was the **chain of trust**.

## 2 · The four checks

`verificar_serie_de_flota(serie, certificado, raiz_pub, bloque)`:

1. **The certificate was issued by my root** — if not, the boat is not of my fleet.
2. **The series is coherent** — hash chain without gaps.
3. **The certificate speaks of THIS node** — if the certificate is from BOAT-A but
   the facts say BOAT-B, out.
4. **The block seals** — verified with the certificate's key.

## 3 · Tests result

```
[OK] barco de MI flota                    -> bitacora aceptada (3 sellos)
[OK] barco de OTRA flota                  -> rechazado: no pertenece a la flota
[OK] impostor con certificado prestado    -> rechazado: el hecho es de BARCO-Z
                                             pero el certificado es de BARCO-A
[OK] certificado con el nombre cambiado   -> rechazado: no pertenece a la flota
[OK] barco de la flota suplantando a otro -> rechazado: el hecho es de BARCO-A
                                             pero el certificado es de BARCO-B
```

## 4 · The hole that had to be closed (check 3)

Check 3 **was not planned and turned out to be essential**.

A boat with a valid certificate could sign facts **in the name of another boat**.
Technically its signature verifies: it is a fleet key and it signed correctly. The
problem is that the facts said `BARCO-B` when the signer was `BARCO-A`.

Without that check, any boat of the fleet can **write in another's logbook**. In a
maritime context that means a boat can falsify the position of another boat of its
shipowner.

Now it is rejected with an explicit message saying which node signed and which node
appears in the certificate.

## 5 · Full flow verified

```
barco escribe 300 muestras en LMDB
  → firma los sellos con su clave
  → el hub las lee
  → verifica la flota (3 pasos)
  → SOLO SI verifica, las guarda en su LMDB
  → 300 de 300 en el hub
```

And the certificate survives the trip as plain text (`armador|barco|clave|firma`),
which is how it would be transmitted over a real connection.

## 6 · State of the set

| Piece | Status |
|---|---|
| Real Ed25519 signature | ✅ |
| Profile from file (4 profiles) | ✅ |
| LMDB persistence | ✅ survives restart |
| Transport by `lumen-znet` | ✅ 500 verified messages |
| Double defence (chain + seal) | ✅ tested separately |
| Idempotency | ✅ |
| **Fleet verification** | ✅ **5 cases, including impersonation** |

**173 tests, all green.**

## 7 · What is left

1. **Compaction on disk.** Tested in the Python prototype, not in LMDB.
2. **Split-brain.** Two hubs accepting writes during a partition. Neither tested nor
   designed.
3. ~~**Real transport over QUIC.**~~ **DONE** 2026-11-24 — see
   [DDP over real QUIC](DDP-QUIC-E2E.md) (200 messages over a TLS 1.3 socket).
   _(This entry used to say the messages were built and passed in memory.)_
4. **Partial replica.** A swarm of 1,000 drones cannot replicate everything to everyone.
