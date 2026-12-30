# `MAPSIZE` in the profile — a single source of truth

> 2026-11-24. Closes the remaining inconsistency: the map size was the only piece of
> durability that lived outside the profile.

[Español](MAPSIZE-EN-EL-PERFIL_ES.md)

---

## 1 · What there was

| Piece | Where it came from | Status |
|---|---|---|
| `durabilidad` | **profile** | ✅ |
| `durabilidad_lote` | **profile** | ✅ |
| `mapsize_mb` | **environment variable** | ❌ outside the profile |

And automatic growth already worked: if the map fills, it doubles and retries. **The
real risk was already covered**; what was missing was coherence.

## 2 · What changes

`mapsize_mb` becomes a profile field, with values per node type:

| Profile | `mapsize_mb` | why |
|---|---:|---|
| **config** | 64 | agent state, low volume |
| **barco** | 512 | 40 boats × 21,600 ≈ 420 MB |
| **enjambre** | 1,024 | many ephemeral nodes |
| **ledger** | 8,192 | 1 M users ≈ 2.5 GB/day |

And `PerfilReplicacion::aplicar_al_entorno()` applies it before opening the store.
**A single source: the profile.**

## 3 · The `mapsize` is a FLOOR, not a ceiling

This is the important part and it should not be confused:

- The profile's value is **where it starts from**.
- If it fills, the store **grows on its own** (doubles) and retries.
- Real ceiling: **1,400 MB on 32 bits** (address space), no ceiling on 64.

So a badly set `mapsize` **does not lose data**: at worst it starts with more or less
reserve. It is very different from durability, where a wrong value can cost writes.

## 4 · Validation

```rust
mapsize_mb == 0              -> error
mapsize_mb > 1400 en 32 bits -> error
```

The case of the **ledger on 32 bits** is the interesting one: it asks for 8 GB, which
**does not fit** in an ARMv7 node. The profile rejects it on validation, instead of
failing on write.

**That is the limit we had already identified**: a 32-bit node cannot be a ledger hub.
Now the system says it, not a document.

## 5 · Verified

```
cada_perfil_declara_su_mapsize        OK   64 / 512 / 1024 / 8192
un_mapsize_de_cero_es_invalido        OK   rechazado
en_32_bits_el_mapa_tiene_techo        OK   1401 MB rechazado en 32 bits
```

The 4 JSON profiles load with their `mapsize_mb`.

**Fleet without losses after the change:**

| Boats | Facts | Accepted |
|---:|---:|---:|
| 20 | 240,000 | **240,000** |
| 40 | 240,000 | **240,000** |
| 40 | 480,000 | **480,000** |

**205 tests in `lumen-nodo`, all green.**

## 6 · What remains of durability

Nothing is left outside the profile. The three pieces that decide how it is written —
fsync, commit grouping and map size — are configured in the same place.

**`LUMEN_LMDB_NOSYNC` and `LUMEN_LMDB_MAPSIZE_MB` are still read** from the environment
for compatibility, but the recommended path is the profile.
