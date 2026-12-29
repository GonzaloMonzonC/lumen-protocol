# Configurable DDP — profiles and scenario bench

> 2026-11-24. Implements the requirement: **nothing fixed, everything configurable, and
> opposite configurations each complying in its own scenario.**
> Runnable code in `experimentos/ddp-modelos/`.

[Español](DDP-CONFIGURABLE-PERFILES_ES.md)

## How to run it

```bash
cd experimentos/ddp-modelos
python perfiles.py           # los 4 perfiles, lado a lado
python banco_escenarios.py   # cada perfil contra su escenario (sale 1 si falla)
```

---

## 1 · The five configurable decisions

| Key | What it decides | Values |
|---|---|---|
| `retencion_modo` | how much is kept | `todo` · `ventana` · `sellado` |
| `retencion_horas` | window size | number (only if `ventana`) |
| `replicacion` | to whom it replicates | `todos` · `interes` · `flota` · `hub` |
| `firma` | how authorship is proved | `por_hecho` · `por_bloque` · `ninguna` |
| `compactacion` | what is done with old data | `archivar` · `sellos` · `descartar` |
| `conflicto` | what wins when deriving state | `ultimo_gana` · `primero_gana` · `manual` |

## 2 · The four profiles

| | **barco** | **enjambre** | **ledger** | **config** |
|---|---|---|---|---|
| retention | window 168 h | window 6 h | **total** | window 1 h |
| replication | fleet | **interes** | all | hub |
| signature | **by_block 100** | by_fact | by_fact | **none** |
| compaction | seals | discard | archive | discard |
| conflict | last wins | last wins | **manual** | last wins |

**Four opposite policies. One single implementation.** The only thing that changes is
the dictionary.

## 3 · Bench result

```
ESCENARIO 1 · BARCO — 6 h sin cobertura (21.600 muestras)
  [OK] firma por bloque, no por hecho      -> 216 firmas para 21.600 muestras
  [OK] el hub recibe todas las muestras    -> 21600 de 21600
  [OK] cadena intacta sin huecos
  [OK] compacta y conserva el sello        -> 21600 descartados, 217 bloques
  [OK] el estado sigue correcto tras compactar -> lat=41.021599

ESCENARIO 2 · ENJAMBRE — nodos efímeros
  [OK] replica lo de interés               -> 3 recibidos
  [OK] rechaza lo que no le interesa       -> rechazado por política
  [OK] firma por hecho (pocos, barato)     -> 3 firmas para 3 hechos

ESCENARIO 3 · LEDGER — inmutable
  [OK] replica todo                        -> 2 hechos
  [OK] el conflicto se DETECTA, no se resuelve -> "60"
  [OK] nada se borra nunca                 -> 3 hechos siguen

ESCENARIO 4 · CONFIG — estado puro
  [OK] el estado es el último valor        -> {'temperatura': '0.9'}
  [OK] sin firma                           -> 0 firmas
  [OK] replica al hub                      -> 2 recibidos
  [OK] descarta lo viejo sin sellar        -> 1 descartado, 0 bloques

RESULTADO: las 4 configuraciones cumplen en su escenario
```

---

## 4 · Three failures that only appeared when running it

None would have been seen by reading the design. All three were **conceptual
failures**, not code ones.

### Failure 1 · The `hub` policy looked at the sender, not at me

```python
# MAL:  return otro_nombre.startswith("HUB")
# BIEN: return self.nombre.startswith("HUB") or otro_nombre.startswith("HUB")
```

The policy says *"this node only replicates with the hub"*. The filter must look at
**who I am**, not who sends. It was backwards and rejected everything.

### Failure 2 · Double spending is not detected by key

Two payments (`pago:A->B` and `pago:A->C`) have **different keys**, so looking key by
key there is no conflict. But both spend the **same resource**: A's balance.

**Lesson:** a conflict is declared by **resource**, not by key. And the resource can
be deduced from the key (`pago:A->B` → `saldo:A`), without the user having to declare
it. Implemented that way.

### Failure 3 · Compaction was eating the current state

When compacting, the boat discarded **21,600 facts out of 21,600** and the state was
left empty. It is the classic error: **the last fact of a series cannot be thrown
away** without losing the present.

**Rule adopted:** compaction archives history; **the last fact of each series is
always kept**. Implemented and verified.

---

## 5 · What this shows

The requirement was *"that different configurations go well and comply for the
different scenarios"*. The bench checks it with explicit criteria, not with "it did
not crash":

- The boat **proves completeness** (21,600 out of 21,600, chain intact).
- The swarm **filters** and signs each fact.
- The ledger **does not delete** and **detects** the conflict instead of resolving it.
- The config **does without history** and signs nothing.

If any of those policies broke, the bench exits with code 1.

## 6 · What is still NOT resolved

- **The profile is not yet a real configuration file.** Today it is a Python
  dictionary. What is missing is how it is declared (¿`^SYS("DDP","PERFIL")`?, ¿JSON?)
  and how it is changed hot.
- **The signature is simulated** (hash, not real Ed25519). The real PKI already exists
  in `lumen-nodo/identidad.rs`; it needs connecting.
- **Replication is in memory.** There is no transport: `lumen-znet` needs using.
- **There is no load test** with the 4 configurations at once.
- **The partition scenario** (split-brain) that Poli pointed out is missing.

## 7 · Proposed next step

Take **one** profile (the boat's, which is the most demanding) to real code:
configuration file, real Ed25519 signature and transport over `lumen-znet`. The other
three profiles are already tested in the prototype and would only have to change the
dictionary.
