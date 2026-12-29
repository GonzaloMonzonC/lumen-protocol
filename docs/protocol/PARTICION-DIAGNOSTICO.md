# Partition and reconvergence: real state

> 2026-11-27. **The paper's scenario is closed and verified against disk.**
> This document corrects the previous one, which had three things wrong.

[Español](PARTICION-DIAGNOSTICO_ES.md)

---

## 1 · The scenario, tested end to end

```
1. Dos hubs, cada uno con su mitad de la flota    ✅
2. Cada mitad escribe en su hub (partición)       ✅
3. Se restablece el enlace: convergen             ✅
```

**Measured on disk** (`sim-flota estado <dir>`), after reconvergence:

```
H1: SERIES 2 · BARCO-A:gps 20 · BARCO-B:gps 20 · TOTAL 40
H2: SERIES 2 · BARCO-A:gps 20 · BARCO-B:gps 20 · TOTAL 40
```

The two partitioned hubs end up in the same state. **Zero facts lost.**

---

## 2 · The three corrections to the previous diagnosis

### 2.1 · «The `reunir` mode was lost in a git stash» — **false**

It was whole in `stash@{0}`, with its function, its dispatch and the `hechos_wire`
functions. Recovered with `git stash apply` (after a `checkout` of the file: the
working copy had changes and the apply aborted without saying so).

### 2.2 · «LMDB does not allow two opens; two mpsc channels are needed» — **the solution was another**

The failure was real, but the diagnosis fell short. Measured with
`tests/lmdb_multihilo.rs`:

| Path | Result |
|---|---|
| Reopen with `from_lmdb` from the thread | ❌ `environment already open in this program` |
| Reopen with the SAME options | ❌ **fails the same** |
| **Clone the host** | ✅ **works** |

`heed` registers the environments open per process and `EnvOpenOptions::open()` does
not reuse the existing one. But **`LmdbStore: Clone` shares the `Env`** (it is an
internal `Arc`), so a clone reads without reopening — and sees what the main one
writes **after** the clone (measured: 12 of 12).

**The two mpsc channels were unnecessary.** A `.clone()` does the job, without manual
synchronisation and without risk of blocking.

### 2.3 · «The thread cannot open the LMDB the main one has open» — **true, but it was not the blocker**

`reunir` opens its **own** LMDB in its **own process**. That never failed.
The in-process problem only affected the live hub, and it is resolved with the clone.

---

## 3 · The real bugs that appeared (and which nobody had seen)

They are all the same family: **an index or a misaligned structure that returns a
plausible value (0) instead of failing.**

| # | Bug | How it was seen | Fix |
|---|---|---|---|
| 1 | The hub did `join()` before reading the channel | the catalogue saw 1 series out of 2 and 9 facts out of 20 | persist as they arrive |
| 2 | `contabilidad[i]` with the outer loop's index, not the channel's | `certificado de 'BARCO-B' pero los hechos son de 'BARCO-A'` | `enumerate()` and use `j` |
| 3 | `pendientes.remove(i)` shifted the vector | misaligned accounting | `Option::take()`, stable indices |
| 4 | The wait loop advanced in strict order | if connection 0 was slow, 1 was never looked at | go over ALL of them each round |

And one that **was not a bug**: `aceptados=0` when `reunir` points at the same
directory as the hub. They are duplicates, and idempotency works (tested in
`reconverger_dos_veces_no_duplica_hechos`).

---

## 4 · How it discovers what to ask for (the catalogue)

Before, each series had to be named by hand via `LUMEN_SERIES`. As soon as the fleet
changes, the list goes stale and reconvergence brings **zero facts in silence**.

Now the node asks:

```
CATALOGO                    -> petición
CATALOGOR|<nodo>|<serie>    -> una entrada por mensaje
FIN                         -> fin de la lista
```

And then it asks each series with `SERIE|<nodo>|<serie>`.

`LUMEN_SERIES` still exists as a manual shortcut for debugging, but it is no longer
needed.

---

## 5 · Code state

| Piece | Where | Tested |
|---|---|---|
| `hechos_store::catalogo()` | walks HECHOS→nodo→serie | `reconvergencia.rs` |
| `CATALOGO`/`CATALOGOR` messages | `hechos_wire.rs` | `reconvergencia.rs` |
| Service in the hub (by clone) | `sim_flota.rs` | E2E scenario |
| `reunir` with discovery | `sim_flota.rs` | E2E scenario |
| Persist as they arrive | `sim_flota.rs` | E2E scenario |
| `estado <dir>` (verification) | `sim_flota.rs` | manual |
| Multithreaded read by clone | `lmdb_multihilo.rs` | 3 tests |

**304 tests green, 0 failures.**

---

## 6 · What is NOT done

- **Automatic merge of two branches.** Today it is detected, the signed conflict is
  recorded and both branches are stored. No winner is chosen. That is deliberate
  (Smith: *"do not resolve implicitly by max"*), but it means a real conflict needs an
  operator.
- **Ownership escrow.** Months.
- **Certificate revocation and expiry.**
- **Partial replica at scale.**
- **The paper says «no conflicts» and «total order».** The system records explicit
  conflicts and uses `epoch + instance`, not a wall clock. The paper has to be
  corrected to say what the system does.

---

## 7 · The lesson

**When a failure stops teaching you something, stop.**

And the second: **verify against the artefact, not against the report.** Three times in
this session the report (mine or the document's) said one thing and the disk said
another. `sim-flota estado <dir>` exists for that.
