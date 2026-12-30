# `MAPSIZE` — why a fixed number does not work

> 2026-11-24. Gonzalo's question: *"wouldn't a 1 GB mapsize be unreasonable?"*
> Short answer: **it is not unreasonable for boats, and it is insufficient for a ledger.**
> The problem is not the number, it is that it is fixed.

[Español](MAPSIZE-POR-AMBITO_ES.md)

---

## 1 · 1 GB per scope

| Scope | Facts/day | 1 GB holds |
|---|---:|---|
| **40 boats** (1 Hz, 6 h) | 864,000 | **~24 days** ✅ |
| **Swarm of 1,000 drones** (10 Hz) | 10,000,000 | **~2 days** ⚠️ |
| **Crypto ledger, 1 M users** (5 tx/day) | 5,000,000 | **~4 hours** ❌ |
| **Serious ledger** (Visa reference) | 1,000,000,000 | **~1 minute** ❌ |

*Calculation with ~500 B per fact (value + 64 hex hash + 128 hex signature + metadata +
LMDB overhead).*

**For boats, 1 GB gives almost a month.** It is reasonable.

**For the ledger you describe, 1 GB does not even last an afternoon.**

## 2 · The hard ceiling: 32 bits

And there is something worse than the size: **on 32 bits the map cannot go above
~1.4 GB**.

```rust
// Esto YA está en lmdb_store.rs
if cfg!(target_pointer_width = "32") && mapsize_mb > 1400 {
    mapsize_mb = 1400;
}
```

An ARMv7 node (the NAS case, kernel 3.2) **cannot have more than 1.4 GB of map, period**.
It is not configuration: it is the process's address space.

**Consequence:** a 32-bit node does not serve as a ledger hub. It serves as a boat node,
and with retention.

## 3 · Why a fixed number is the root error

Choosing `MAPSIZE` at startup forces you to **guess the future**:

- If you put little → `MDB_MAP_FULL` in production, with the system losing data.
- If you put a lot → you reserve a huge address space that may not fit (especially on
  32 bits).
- And **you cannot change your mind without restarting**.

For a boat, guessing is easy: you know how many samples per hour. For a ledger with
growing users, **it is impossible**.

## 4 · LMDB does know how to grow — and we are not using it

`mdb_env_set_mapsize()` exists and allows **extending the map hot**, without closing the
environment or losing data:

```c
int mdb_env_set_mapsize(MDB_env *env, size_t size);
```

It is in the vendor (`lmdb-master-sys/src/bindings.rs:261`). **It is not used.**

The correct sequence on `MDB_MAP_FULL` is:

1. Detect the error (today it is discarded: that was the bug that cost hours).
2. Compute the current size with `mdb_env_info()`.
3. Extend with `mdb_env_set_mapsize()` — double, for example.
4. **Retry the write.**

Without restarting, without losing anything, without guessing.

## 5 · The proposal

### 5.1 `MAPSIZE` as a **floor**, not a ceiling

- The startup value is an **initial estimate**, not a promise.
- If it fills, the node **grows on its own**, with a warning in the log.

### 5.2 In the profile, next to durability

| Profile | `mapsize_inicial` | Growth |
|---|---:|---|
| barco | 512 MB | yes, up to 1.4 GB (32 bits) |
| enjambre | 1 GB | yes |
| ledger | 8 GB | yes, no ceiling on 64 bits |
| config | 64 MB | not needed |

### 5.3 `MDB_MAP_FULL` with its own name

Today it is a string inside a nested `Host(...)`:

```
guardar: Host("\"LMDB commit(set): MDB_MAP_FULL: Environment mapsize limit reached\"")
```

It should be `ErrorAlmacen::MapaLleno { ocupado, limite }`. It is an **expected and
recoverable** error, not a generic exception.

## 6 · And a deeper question worth asking now

**Is LMDB the right engine for a ledger of millions of users?**

| | LMDB | What a ledger asks for |
|---|---|---|
| Write | **one writer at a time** | many in parallel |
| Map | one per process | distributed |
| Scale | vertical (more disk) | horizontal (more nodes) |
| Retention | everything in the map | history out |

**LMDB is a single-writer engine.** For boats it is perfect: each boat writes its own.
For a ledger with millions of users **writing at once**, the bottleneck will not be the
map: it will be that **only one can write at a time**.

That is not fixed with `MAPSIZE`. It is fixed with **sharding**: each node owns a range
of accounts, and replication is already solved. The ledger is not one big node: it is
**many small nodes**, each with its own LMDB.

## 7 · Summary

| Question | Answer |
|---|---|
| Is 1 GB unreasonable? | No. For boats it gives ~24 days |
| Is it enough for the ledger? | No. 1 GB = ~4 h with 1 M users |
| What is the good number? | **None fixed**: let it grow on its own |
| Can LMDB grow? | **Yes**, `mdb_env_set_mapsize`, and we do not use it |
| Is LMDB the ledger's engine? | Yes, **but with sharding**, not as a single node |
