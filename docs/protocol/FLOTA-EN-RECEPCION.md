# Fleet verification at the hub reception

> 2026-11-24. Closes the last debt: the hub accepted facts from anyone with a
> valid key. Code: `hechos_wire::recibir_hechos_de_flota`

[Español](FLOTA-EN-RECEPCION_ES.md)

---

## 1 · The hole

**Before**, the hub checked:

| Check | What it guarantees |
|---|---|
| Hash chain | no fact is missing or extra |
| Block seal | nobody tampered with the 100 samples |
| Ed25519 signature | **someone with this key** signed it |

With that, an attacker could:

1. Generate an Ed25519 key pair.
2. Write 300 samples, chained and correctly signed.
3. Send them to the hub.

**And the hub accepted them.**

The cryptography was impeccable. What was missing was trust: *is that key from a
boat of my fleet?*

## 2 · What was missing, and it was not code

`verificar_serie_de_flota` **already existed** and had been tested for days, with
the 5 cases (own fleet, foreign fleet, borrowed certificate, changed name,
impersonation). What was missing was that **the certificate travelled over the
wire**: the hub did not receive it, so it could not check anything.

## 3 · The new piece

The certificate goes **before the facts**, with the `CERT|` prefix inside a `DATA`
message:

```rust
pub fn mensaje_de_certificado(c: &CertificadoFlota) -> DdpMessage
pub fn certificado_de_mensaje(msg: &DdpMessage) -> Option<CertificadoFlota>
pub fn separar_certificado(msgs: &[DdpMessage]) -> (Option<CertificadoFlota>, Vec<DdpMessage>)
```

**Why a prefix and not a new DDP type:** the five types are fixed in the spec.
Adding one would force changing the protocol and the wire. A prefix inside a `DATA`
resolves the same without touching anything.

**Why the certificate goes first:** the hub needs the boat's key to verify. If the
facts arrived first, it would have to store them unverified or reject them.

## 4 · Reception, in order

```rust
recibir_hechos_de_flota(host, mensajes, raiz_del_armador, bloque, firma_por_hecho)
```

1. **Did a certificate come?** If not, the whole batch is rejected.
2. **Is it signed by the shipowner root?** If not, rejected.
3. **Is the certificate's key the one that signs?**
4. **Are the facts from THAT boat?** If the certificate is from A and the facts say
   B, rejected.
5. Chain, seals and storage, with the key already validated.

## 5 · Verified

```
[OK] barco de la flota                     -> aceptados=5  guardados=5
[OK] clave valida SIN certificado          -> aceptados=0  guardados=0
     motivo: "sin certificado de flota: no se puede verificar la pertenencia"
[OK] certificado de OTRA flota             -> aceptados=0  rechazados=5
[OK] certificado de A, hechos de B         -> aceptados=0  rechazados=5
[OK] el certificado va y vuelve por el cable
```

**210 tests in `lumen-nodo`, all green.**

## 6 · The sentence this changes

| Before | Now |
|---|---|
| *"someone with this key signed this"* | *"**this key belongs to a boat of my fleet, and that boat is who it says it is**"* |

And the second half matters as much as the first: **a fleet boat cannot sign in
another's name**. Its key is legitimate and its certificate is real, but the facts
say another name and they are rejected.

## 7 · What is still not covered

- **The simulation hub does not use this function yet.** `sim_flota.rs` (in
  `src/bin/`) uses `recibir_hechos_con_cota` / `recibir_hechos_con_cota_y_fusion`
  today because the simulation boats carry no certificate. `recibir_hechos_de_flota`
  is ready and tested; connecting it requires `sim_flota` to emit certificates,
  which is the simulation's job, not the protocol's.
  [Updated 2026-12-29: `sim_flota` no longer calls `recibir_hechos`; it uses the
  quota variants.]
- **Certificate revocation.** If a boat is compromised, today there is no way to
  withdraw its certificate without changing the root.
- **The certificate does not say when it expires.** A 5-year-old certificate still
  counts.
