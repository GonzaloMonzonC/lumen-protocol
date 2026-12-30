# Fleet simulation — 20 real nodes

> 2026-11-24. Twenty real `mvm-nas` processes, each with its own LMDB, writing at the
> same time. Orchestrator: `simular_flota.py`.

[Español](SIMULACION-FLOTA-20-NODOS_ES.md)

---

## 1 · What it simulates and what it does not

**Simulates:** N independent nodes writing telemetry in parallel, each with its own
process and its own database. That stresses CPU, disk, memory and file descriptors in a
realistic way.

**Does not simulate:** the network. Here there is no QUIC replication between nodes; each
one writes locally. Replication is tested separately (`quic_e2e`, `flota_multinodo`).

## 2 · Result

```
SIMULACION DE FLOTA — 20 nodos, 300 muestras cada uno
total muestras a escribir: 6000

[1] ESCRITURA EN PARALELO
    nodos que terminaron bien: 20 de 20
    tiempo por nodo: min=7.749 ms  mediana=8.212 ms  max=8.477 ms
    tiempo de PARED (los 20 a la vez): 8,5 s
    muestras/s agregadas: 706

[2] INTEGRIDAD
    nodos con pérdida: 0 de 20      ← ninguna muestra perdida

[3] ESPACIO
    ocupado: 671 MB (33 MB por nodo)
```

**The fleet holds up.** Not one error, not one lost sample.

The times per node are **tightly grouped** (7.7 – 8.5 s): there is none left behind, which
is what would happen if there were serious contention.

## 3 · Three things that came out when running it

None was from the system. All three were from the environment, and all three matter.

### 3.1 LMDB reserves 1 GB of mmap by default

With 20 nodes that is **20 GB of address space**. On a disk with little margin it gives
`error 112: Espacio en disco insuficiente`.

Solution: `LUMEN_LMDB_MAPSIZE_MB`. In the simulation 32 MB is used, and it is still
realistic — a boat does not need a 1 GB map.

**It is a setting the profile should be able to fix**, just like durability. Today it is
an environment variable.

### 3.2 The PC's disk was at 100 %

**117 MB free.** My own previous simulations had left 2.2 GB of temporaries, and that made
the 20-node one fail in a way that **looked like a system bug**:

```
nodos que terminaron bien: 0 de 3
```

Before accusing the software, look at the disk. It took two attempts to realise.

### 3.3 A 1 GB `data.mdb` is not what is occupied

When measuring space, `data.mdb` appears with 1 GB per node: it is the **reserved mmap**,
not written disk. The real consumption is seen in the allocated blocks (or by lowering
`MAPSIZE`).

## 4 · What this does NOT prove

- **It does not prove replication between the 20.** Each node writes to its LMDB and
  nobody takes it. Fleet verification with several nodes is in `flota_multinodo.rs`, with
  5 boats over QUIC.
- **It does not prove cuts or partitions.** They all write non-stop.
- **It does not prove the hub.** There is no central hub in this simulation.

## 5 · Natural next step

**Join the two things:** the 20 nodes writing *and* replicating to a hub over QUIC. That
would indeed be the paper's scenario: a converging fleet.

Today they are separate because replication needs the `lumen-nodo` module and `mvm-nas`
does not carry it. It would have to be ported or the node compiled from `lumen-nodo`.

## 6 · How to repeat it

```bash
cd ~/AppData/Local/hermes/scripts
LUMEN_LMDB_MAPSIZE_MB=32 python simular_flota.py 20 300
```

Parameters: `[n_nodos] [n_muestras]`. With `--keep` it keeps the data to inspect them.
