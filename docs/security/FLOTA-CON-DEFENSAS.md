# The fleet with the defences connected — and tested

> 2026-11-26. Closes the circuit: the epoch quota and the conflicts no longer live only in tests.
> **They are exercised with the real fleet.**

[Español](FLOTA-CON-DEFENSAS_ES.md)

---

## 1 · What was connected in `sim_flota`

| Before | Now |
|---|---|
| `recibir_hechos(...)` without quota | **`recibir_hechos_con_cota(...)`** |
| conflicts only in the summary (memory) | **persisted as signed facts** |
| separate branches, in memory | **noted in the persisted quarantine** |

And the `FIN` now says it, so as not to have to guess:

```
FIN barcos=… aceptados=… rechazados=… conflictos=… cuarentena=… conflictos_persistidos=…
```

## 2 · The fleet is still without losses

| Boats | Facts | Accepted |
|---:|---:|---:|
| 20 | 240,000 | **240,000** |
| 40 | 240,000 | **240,000** |
| **40** | **480,000** | **480,000** |

**Zero rejections, zero quarantines** — because there was nothing to attack. That the defence does not
trigger when it should not is as important as that it triggers when it should.

## 3 · And the attack test

`LUMEN_EPOCH` was added to the simulated boat, to be able to **provoke** the attack that the quota must stop.
A compromised drone would send an impossible epoch.

Three boats against the hub: **two legitimate and one with epoch 999,999**.

```
BARCO 1: recibidos=50 aceptados=50 rechazados=0 conflictos=0
BARCO 2: recibidos=50 aceptados=0  rechazados=49 conflictos=0
         motivo=epoch 0 -> 999999: salto de 999999, cota 1
                — puede ser reinstalacion legitima o un nodo comprometido
```

**The intruder does not enter. The legitimate ones do.** Not a single fact from the attacker reaches the
store.

## 4 · Why this test is worth more than the unit tests

The unit tests check the function. **This one checks that the function is connected to the real path.**

That is exactly what was missing: the four pieces were tested, and **three of them were not running
anywhere**. Today, if the quota were disconnected by mistake, this test would detect it.

## 5 · What is verified and what is not

| | |
|---|---|
| The quota rejects an impossible epoch in the fleet | ✅ |
| The legitimate boats keep entering | ✅ |
| The conflicts are persisted | ✅ (in integration tests) |
| **Two branches splitting and meeting again in the fleet** | ✅ **tested on 2026-11-27** (`protocol/PARTICION-DIAGNOSTICO.md`) |

**The partition was tested the next day (2026-11-27):** the paper's scenario —two hubs, each with its boats,
and then bringing them together— is closed and verified against disk in `protocol/PARTICION-DIAGNOSTICO.md`.
_(Updated 2026-12-17: this paragraph said «The real partition is still untested».)_

## 6 · State of the circuit

| Piece | Built | Wired | **Tested with fleet** |
|---|:---:|:---:|:---:|
| Typed facts | ✅ | ✅ | ✅ |
| Recalculable digest | ✅ | ✅ | ⬜ |
| Conflict fact | ✅ | ✅ | ⬜ |
| Epoch quota | ✅ | ✅ | ✅ |
| Persisted quarantine | ✅ | ✅ | ⬜ |

**290 tests in `lumen-nodo`, all green.**

## 7 · What is missing

- **Real partition**: two hubs, two halves of the fleet, bringing them together and seeing what happens. It is
  the paper's scenario and **it is not tested**.
- **Digest and conflicts with the fleet**: wired and tested in integration, but not in the 40-node simulation.

**The attack is covered; the partition too since 2026-11-27 (see §5).**
