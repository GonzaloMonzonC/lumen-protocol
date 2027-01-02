# Configurable durability — sync / nosync / batch

> 2026-11-24. The disk-confirm mode comes from the profile, not from the code.
> Code: `src/escritura.rs`.

[Español](DDP-DURABILIDAD-CONFIGURABLE_ES.md)

---

## 1 · Why it is the profile's and not a constant

What decides is not the machine: **it is the disk**.

| Where | Disk | fsync costs | Convenient |
|---|---|---|---|
| NAS Synology ARMv7 | mechanical/slow | **71 ms** | `nosync` or `lote` |
| Laptop | NVMe | **340 µs** (18–22× nosync, measured 2027-01-02) | `sync` is cheap but NOT free: fine at 1 Hz, not in a bulk import |
| Drone | ephemeral | — | `nosync` (memory goes with the battery) |
| Accounting server | SSD | cheap | `sync` (nothing can be lost) |

That is why it is a line of the profile and not an engine decision.

## 2 · The three modes

| Mode | What it does | Lost on a cut | Measured on NAS |
|---|---|---|---:|
| `sync` | `commit` + `fsync` per write | nothing | **71 ms/write** |
| `nosync` | no `fsync` | the last in flight | **0.41 ms/write** |
| `lote` | one `commit` every N | at most the batch in progress | intermediate |

Measured on the NAS: **173× difference** between `sync` and `nosync`.

## 3 · What each profile carries by default

| Profile | Durability | Why |
|---|---|---|
| **barco** | `lote` (64) | Slow disk on board. With `sync` it would be 71 ms per 1 Hz sample; per batch it drops to ~1 ms and at most the last second is lost |
| **enjambre** | `nosync` | A drone loses memory on landing anyway. Paying 70 ms for a datum that goes with the battery makes no sense |
| **ledger** | `sync` | An accounting record cannot lose writes. Here the fsync is paid |
| **config** | `nosync` | If an agent's temperature is lost, it is written again |

## 3b · When `nosync` is appropriate (and when not)

Measured on L13 (NVMe, 2027-01-02): `fsync` costs **~340 µs per write** (18–22× `nosync`).
On a power cut you lose **what is in flight**; nothing gets corrupted.

| Situation | `nosync`? | Why |
|---|---|---|
| 1 Hz telemetry (boat, sensors) | ✅ or `lote` | Losing 1 s is just the next sample; `lote` is the middle ground |
| Drone / swarm | ✅ | The memory goes with the battery anyway |
| Config / ephemeral state (agent temperature) | ✅ | It gets rewritten next cycle |
| Caches, rebuildable indexes | ✅ | If lost, recompute from the original |
| Bulk import / mass load (thousands of rows) | ✅ or `lote` | 18× faster; and it is re-runnable |
| **Ledger / signed decision** | ❌ `sync` | A ledger cannot lose writes |
| Payment, invoice, audit | ❌ `sync` | A signature without the persisted fact proves nothing |
| Only trace of an irreversible event | ❌ `sync` | If lost, there is no way to rebuild it |

**Rule of thumb:** if the data can be **lost and rewritten** (or losing it does not matter),
`nosync`; if it is the **proof** of something that already happened, `sync`. On an NVMe the
price of `sync` is 340 µs: invisible at 1 Hz, visible in a 10 000-row loop (361 ms vs 20 ms).

## 4 · The calculation this resolves

Replicating a boat's 21,600 samples (6 h at 1 Hz):

| Mode | Time |
|---|---:|
| `sync` | **26 minutes** ❌ |
| `lote` 64 | **≈ 5 seconds** ✅ |
| `nosync` | 4.5 seconds |

## 5 · How it is implemented

`src/escritura.rs` — an `Escritor` that groups before confirming:

```rust
let mut w = Escritor::nuevo(&mut host, &perfil)?;   // lee el perfil
for h in &hechos { w.escribir(h)?; }                 // agrupa según el modo
w.terminar()?;                                       // cierra el lote
```

It uses `Host::transaction_start/commit`, **which already existed in the trait**: the
engine did not have to be touched. And it has `Drop` as a safety net: if someone forgets
`terminar()`, the batch is closed anyway.

## 6 · Verified

```
escritura::tests::el_perfil_de_barco_agrupa_en_lotes       -> 100 hechos / lote 10 = 10 commits
escritura::tests::sync_hace_un_commit_por_hecho            -> 20 hechos = 20 commits
escritura::tests::el_lote_con_resto_no_pierde_los_ultimos  -> 105 hechos / lote 10 = 11 commits, 105 guardados
escritura::tests::nosync_escribe_todos_los_hechos
escritura::tests::un_perfil_invalido_no_crea_escritor
escritura::tests::los_cuatro_perfiles_traen_su_durabilidad
```

**The remainder case is the important one**: 105 facts with batch 10 are 10 complete
batches and 5 loose. Without closing the last batch, those 5 would be lost in silence.
There is a test.

**181 tests, all green.**

## 7 · What remains

- **Measure `lote` on the NAS with the new binary.** The 71 ms and 0.41 ms are measured;
  the batch midpoint is calculated, not measured.
- ~~**`LUMEN_LMDB_NOSYNC` is an environment variable**, not a profile field.~~ **Done**:
  `durabilidad` and `durabilidad_lote` are already profile fields in the 4 JSON
  (`barco` lote 64 · `enjambre` nosync · `ledger` sync · `config` nosync).
  `LUMEN_LMDB_NOSYNC` is still read for compatibility, but the path is the profile
  (`MAPSIZE-EN-EL-PERFIL.md`). [Updated 2026-12-29]
- **Replication is still not in the NAS binary** (`mvm-nas` does not use `lumen-nodo`).
