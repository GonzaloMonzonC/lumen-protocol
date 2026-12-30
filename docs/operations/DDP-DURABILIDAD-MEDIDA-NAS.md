# Unified durability — real measurement on the NAS

> 2026-11-24. The mechanism unified (a single source of truth) and **measured on the
> NAS ARMv7** with the new binary.
>
> **CORRECTION (same date):** the figures on this page were measured with a SINGLE pass.
> Repeated 3 times and with a median, the PC with SSD shows no difference between sync
> and nosync (105 ms both), and the NAS ones hold. See
> **DDP-SYNC-VS-NOSYNC-NAS-PC.md**, which is the good document.

[Español](DDP-DURABILIDAD-MEDIDA-NAS_ES.md)

---

## 1 · The unification

Before there were **two mechanisms for the same thing**:

| Mechanism | Where | Problem |
|---|---|---|
| `LUMEN_LMDB_NOSYNC` | environment variable | outside the profile |
| `durabilidad` | profile field | the new path |

If someone configured the profile in `sync` and had the variable set, the store would
go without fsync **without anyone knowing**. Two truths for the same thing.

### Solution

- `LmdbStore::open_con_durabilidad(dir, nosync)` — the parameter decides.
- `MemoryHost::from_lmdb_con_durabilidad(dir, nosync)` — the new path.
- `PerfilReplicacion::store_sin_fsync()` — **single** derivation: only `nosync`
  disables the fsync; `sync` and `lote` keep it (the batch is grouped by the writer,
  not the store).
- The environment variable is still accepted **only** in `open()` and in `mvm-nas`, for
  compatibility, and **cannot contradict** whoever passes the explicit parameter.

There is a test: `el_store_respeta_la_durabilidad_explicita_y_no_el_entorno`.

## 2 · REAL measurement on the NAS (ARMv7, 242 MB RAM)

`mvm-nas-test` binary with `LUMEN_DURABILIDAD`, in `/volume1/backup/lumen-test/`.

| Writes | `sync` | `nosync` | Factor |
|---|---:|---:|---:|
| 100 | 4,819 ms | **16.4 ms** | **294×** |
| 1,000 | 63,359 ms | 192 ms | 330× |
| **21,600** (6 h of boat at 1 Hz) | ~23 min (extrapolated) | **4,120 ms** | **~336×** |

**The datum that closes the design: a boat with 6 hours of outage syncs its logbook in
4.1 seconds.** With fsync per sample it would be 23 minutes.

And confirmed that the unification works: the binary reports `durabilidad=nosync` /
`durabilidad=sync` and obeys.

## 3 · What it means for each profile

| Profile | Durability | 21,600 samples |
|---|---|---:|
| barco | `lote` 64 | ~4.1 s (the batch groups; the fsync falls 1 of every 64) |
| enjambre | `nosync` | ~4.1 s |
| ledger | `sync` | ~23 min ← **here it is paid, and it is correct** |
| config | `nosync` | instant |

The `sync` of the ledger seems expensive, but it is **the right decision**: an
accounting record cannot lose writes. And a ledger does not write 21,600 telemetry
samples: it writes transactions, far fewer.

## 4 · Verified

```
escritura::tests::el_perfil_decide_si_el_store_va_sin_fsync          OK
escritura::tests::el_store_respeta_la_durabilidad_explicita_y_no_el_entorno  OK
escritura::tests::los_cuatro_perfiles_traen_su_durabilidad           OK
```

**183 tests, all green.**

## 5 · What is still pending and I say it clearly

1. **The `lote` is not measured as such.** What is measured are the extremes (`sync`
   and `nosync`). The batch groups commits, and to exercise it from M it would be
   necessary to expose it in the interpreter. The `nosync` datum at 4.1 s is an
   **optimistic upper bound**; the real batch will be between 4.1 s and 23 min, and
   closer to the first because the fsync falls 1 of every 64.
2. **Replication is still not on the NAS.** `mvm-nas` does not use `lumen-nodo`: what is
   tested on the NAS is the **engine and LMDB**, not the sending over QUIC nor the fleet
   verification.
3. **The test node writes in `/volume1/backup/lumen-test/`**, separate from neferu.
   Verified that the production `mvm-nas` still has its 7-oct binary.
