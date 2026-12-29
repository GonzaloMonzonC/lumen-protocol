# The real node verifies the fleet end to end

> 2026-11-26. First time `lumen-nodo` (the production binary, not the simulation)
> accepts a write **verifying that it comes from a boat of the fleet**.
> Reproducible: `experimentos/flota/nodo_real_e2e.py`

[Español](NODO-REAL-FLOTA-E2E_ES.md)

---

## 1 · The result

```
FLOTA: raiz del armador a9b6d470af2bbc5b...
FLOTA: 1 barcos en el registro
--- conexion #1 aceptada ---
  flota OK: 'BARCO-T' firmado y respaldado por la raiz del armador
  aplicado ^FLOTA(BARCO-T,lat,1)=<200 bytes>
--- conexion #1 cerrada: 1 aplicados, 0 fallidos, 230 bytes ---

respuesta: SUCCESS (aplicado por el par)
```

**The sentence that matters:** *"flota OK: 'BARCO-T' firmado y respaldado por la raíz
del armador"*.

---

## 2 · What was NOT missing

My first diagnosis was wrong and it is worth writing down:

> *"The real node does not know how to receive facts; the reception loop is missing."*

**False.** The loop already existed:

```rust
nodo::atender(&mut transporte, destino, firmar, firmante,
              registro.as_ref(), raiz.as_deref(), &mut log)
```

With a fleet registry, shipowner root and applied/failed counters. The code was
complete; **what was missing was knowing how to start it**.

## 3 · What was missing: knowing how to configure the node

The node refuses to verify if it has nothing to do it with, and it says so:

```
rechazado: este nodo no tiene registro de flota ni raiz de armador:
           no puede verificar muestras firmadas
```

**That rejection is correct.** It is the behaviour sought: store nothing that cannot
be checked.

For it to verify, four things are needed:

| Piece | Where |
|---|---|
| `^SYS("NET","raiz_armador")` | node profile (PDB) |
| `^SYS("NET","identity")="pubkey"` + `clave_publica` | node profile (PDB) |
| `semilla` of the identity | `--semilla <hex>`, **never in the profile** |
| `^FLOTA(<barco>,"clave"/"certificado")` | node store (`^almacen`) |

## 4 · Three traps that cost the while

**1. The `_globals` subkey is binary and carries the PATH, not the namespace.**

```python
# MAL: la tabla se llama ns='SYS', pero la ruta es ^SYS("NET",...)
subkey = b'\x02SYS\xff\x02' + campo + b'\xff'

# BIEN
subkey = b'\x02NET\xff\x02' + campo + b'\xff'
```

With the wrong format, the node **raises no error**: it uses the minimal default
profile, and then rejects the traffic. The symptom appears far from the cause.

**2. The root is only read if `identity=pubkey`.** With `identity=none` the node
starts, listens... and never reads `raiz_armador`. The block that loads it is inside
the public identity branch.

**3. The fleet registry goes in the STORE, not in the PDB.** `--registrar-barco`
writes to `^FLOTA` of the `--almacen`, and the node reads it from there on startup.

## 5 · What it means for a working version

**No code is missing.** Replication, fleet verification, the chain, the signatures and
epoch custody are implemented, tested and now **exercised end to end in the real
binary**.

What is missing is **documenting the startup**: the four steps of section 3, and the
three traps of section 4. That is what turns "it works in my test" into "it can be
deployed".

## 6 · What this script does NOT test

## 7 · The two paths, already unified

The real node accepts **both ways of loading**, and tells them apart by the shape of
the message:

| Shape | Who sends it | What the node does |
|---|---|---|
| Starts with `^` | a peer delegating a write | `aplicar_payload_con`: chains and signs |
| `CERT\|<armador>\|<barco>\|<clave>\|<firma>` | a fleet boat | verifies against the root **and stores nothing** |
| Any other | a fleet boat | `aplicar_muestra_recibida`: **verifies** and stores, without re-signing |

**The certificate message was added to the real node's dispatch** (before, only
`sim_flota` understood it). Without that branch, a `CERT|` fell into the "signed
sample" branch and was read as a malformed sample.

Verified in `tests/nodo_certificado.rs`:

```
certificado OK: barco 'BARCO-T' del armador 'ARMADOR-T'
rechazado: certificado no valido contra la raiz: NoPerteneceALaFlota { ... }
rechazado: certificado de flota recibido pero este nodo no tiene raiz de armador
```

**A certificate is not stored: it only authorises.** It speaks of the boat's key, not
of the node's state.

- **Restart and persistence** of the real node after this connection.
- **Several boats** against the same real hub (only one was tested).
