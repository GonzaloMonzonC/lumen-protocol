# Fact replication — boat profile in real code

> 2026-11-24. Takes the prototype to production: **real Ed25519 signature, profile from
> file, real hash chain.**
> Code in `implementations/rust/lumen-nodo/src/replicacion.rs`.

[Español](DDP-BARCO-CODIGO-REAL_ES.md)

---

## 1 · What has been built

| Piece | Before (Python prototype) | Now (Rust) |
|---|---|---|
| Signature | simulated hash | **real Ed25519** (`ed25519-dalek`) |
| Profile | Python dictionary | **validated JSON file** |
| Chain | own hash | **`cadena::hash_muestra`**, the real module |
| Identity | text name | **Ed25519 public key** |

## 2 · The profile is now a file

`implementations/rust/lumen-nodo/perfiles/`:

```json
{
  "retencion_modo": "ventana",
  "retencion_horas": 168,
  "replicacion": "flota",
  "firma": "por_bloque",
  "firma_bloque_n": 100,
  "compactacion": "sellos",
  "conflicto": "ultimo_gana"
}
```

Four files: `barco.json`, `enjambre.json`, `ledger.json`, `config.json`.
**All load and validate** (test `todos_los_perfiles_json_cargan_y_validan`).

`validar()` rejects incoherent combinations: window without hours, interest without a
series list, per-block signature with size 0, etc.

## 3 · Scenario bench: boat, with real cryptography

```
cargo test --release --test banco_barco -- --nocapture
```

Result over **21,600 samples** (6 h at 1 Hz):

```
[OK] el hub recibe todas las muestras        -> 21600 de 21600
[OK] firma por bloque, no por hecho          -> 216 firmas para 21600 muestras
[OK] cadena intacta sin huecos
[OK] todas las firmas verifican con la clave del barco
[OK] una muestra de un impostor se rechaza
[OK] manipular rompe cadena Y firma
[OK] el ultimo hecho se conserva al compactar -> seq=21599
[OK] el estado es el ultimo valor             -> lat=41.021599

escritura de 21600 muestras firmadas: 239,0 ms
firmas Ed25519 reales: 216
```

**The number that makes the use case feasible: 216 Ed25519 signatures for 21,600
samples.** With per-fact signing it would be 21,600 signatures; the boat cannot. With
per-block signing of 100, it can.

## 4 · Decisions that are now visible in code

### 4.1 The node goes INSIDE the fact identity

```rust
pub fn identidad(&self) -> (String, String, u64) {
    (self.nodo.clone(), self.serie.clone(), self.seq)
}
```

Without the node, two boats with `seq=0` collide and one is lost. That was the failure
that appeared when running the prototype.

### 4.2 The signed content uses a separator, not concatenation

```rust
format!("{}\x1f{}\x1f{}...", nodo, serie, seq, ...)
```

With simple concatenation, `("ab","c")` and `("a","bc")` give the same bytes and the
same signature. With `\x1f` they do not. There is a test:
`el_separador_evita_colisiones_de_concatenacion`.

### 4.3 Compaction does not eat the last fact

Rule inherited from the prototype: if the last fact of a series is thrown away, the
node is left without state. Verified in the bench: `seq=21599` survives.

## 5 · Verified

```
cargo test                        → 140 tests + los nuevos, todos verdes
cargo test --test banco_barco     → 3 tests, 8 criterios OK
cargo test --test perfiles_json   → 4 perfiles cargan y validan
```

New tests in `replicacion.rs`:

- `los_cuatro_perfiles_son_validos`
- `un_perfil_incoherente_se_rechaza`
- `el_perfil_va_y_vuelve_por_json`
- `la_firma_ed25519_verifica_y_detecta_manipulacion`
- `un_impostor_no_puede_firmar_como_el_barco`
- `el_separador_evita_colisiones_de_concatenacion`

## 6 · What is STILL missing (next stretch)

It is still not there, and I do not hide it:

1. **Transport over `lumen-znet`.** The bench builds the series in memory and
   "receives" it in the same process. It needs sending over the wire and verifying on
   arrival. `lumen-znet` already works; what is missing is the glue.
2. **Persistence.** The facts live in a `Vec`. They need writing to the PDB (table
   `_hechos`) so they survive a restart.
3. **Real compaction on disk.** Today it is tested in memory.
4. **Full fleet verification.** `verificar_firma` uses the boat's key; the step of
   checking that key is signed by the shipowner root is missing
   (`identidad::verificar_miembro`, which already exists).
5. **Split-brain.** Untested.

## 7 · Proposed order

1. Persist facts in PDB (table `_hechos` with index `(nodo, serie, seq)`).
2. Real transport over `lumen-znet`.
3. Fleet verification end to end.
4. Compaction on disk.
5. Split-brain.

Points 1 and 2 are what turn this into something usable. Point 3 is what makes it
worth it for the paper: **proving that the datum comes from a boat of my fleet, not
just that someone with a key signed it.**
