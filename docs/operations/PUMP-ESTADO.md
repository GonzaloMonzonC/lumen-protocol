# `pump_estado()` — closes the ambiguity in the full cycle too

> 2026-11-24. Completes what was started with `poll_estado`: `pump()` also carried the
> ambiguous `0`.

[Español](PUMP-ESTADO_ES.md)

---

## 1 · What was missing

`poll()` was fixed with `Lectura { Datos, Vacio, Cerrado }`, but **`pump()` was still
returning `(sent, received)`** — a counter where `0` means two things, just as before.

Whoever used `pump` had no way of knowing whether the peer was closing. And the
simulation boat used it to wait for the ACK: if the hub closed, **it waited the full
20 s** of the counter before giving up.

## 2 · The new piece

```rust
pub fn pump_estado(&mut self, znet: &mut Znet) -> Result<(usize, Lectura), QuicZnetError>
```

- `enviados`: how many messages went out.
- `lectura`: `Datos(n) | Vacio | Cerrado`, without ambiguity.

**`pump()` is kept** so as not to break whoever already uses it.

## 3 · The immediate effect

The simulation boat waited like this:

```rust
// antes: si el hub cerraba, seguía esperando hasta agotar 20.000 vueltas
match qz.pump(&mut znet) {
    Ok((_e, recibidos)) => { if recibidos > 0 { ... } }
    ...
}
```

```rust
// ahora: si el hub cierra, se sabe en el acto
match qz.pump_estado(&mut znet)? {
    (_, Lectura::Cerrado) => { fallo_flujo = "el hub cerro"; break; }
    (_, Lectura::Datos(_)) => { /* leer el ACK */ }
    (_, Lectura::Vacio)    => {}
}
```

**A close is detected instantly instead of after 20 s of waiting.**

## 4 · Verified

```
pump_estado_distingue_cierre_de_vacio              OK
pump_estado_entrega_los_mensajes_y_dice_cuantos    OK
```

**31 tests in `lumen-znet`.**

And the fleet is still without losses:

| Boats | Facts | Accepted |
|---:|---:|---:|
| 20 | 240,000 | **240,000** |
| 40 | 240,000 | **240,000** |
| 40 | 480,000 | **480,000** |

## 5 · State of the ambiguity

| Layer | Before | Now |
|---|---|---|
| `Transport::read` | ambiguous `0` | **unchanged** — resolved above |
| `poll` | ambiguous `0` | ✅ `Lectura` |
| `pump` | ambiguous `(env, 0)` | ✅ `pump_estado` |

`Transport::read` stays as it is **on purpose**: it is the trait shared by stdio, SHM
and QUIC, and neither of the other two needs it. The distinction is made in the QUIC
layer, which is where it matters.

**The ambiguity no longer reaches any caller.**

## 6 · What remains

- **Fleet verification in the hub**: the hub checks chain and signatures, but not that
  the boat's certificate is signed by the shipowner root. The function
  `verificar_miembro` already exists, not connected.
