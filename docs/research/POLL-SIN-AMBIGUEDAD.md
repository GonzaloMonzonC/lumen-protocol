# `poll()` without ambiguity — `Vacio | Cerrado`

> 2026-11-24. Closes the debt Poli pointed out in the review.
> Code: `lumen-znet/src/quic_backend.rs` · `Lectura`

[Español](POLL-SIN-AMBIGUEDAD_ES.md)

---

## 1 · The problem

`poll()` returned a `usize` where **`0` meant two different things**:

- the peer **closed** the stream (end of connection)
- **nothing arrived** in this round

With that ambiguity, the caller **has to guess**. And the only way to guess is to count
rounds with no data:

```rust
// el hub de la simulación, antes
if n == 0 {
    sin_datos += 1;
    if sin_datos > 6000 { break; }   // ← ¿y si solo va lento?
}
```

That counter **cut live connections** with high volume. It happened to the hub with
62,291 lost facts — although the real cause of that particular loss was the `MAPSIZE`,
the heuristic was there and was a bomb waiting.

**Poli** said it in the review: *"`poll()` collapses three states into one"*.

## 2 · The solution

An explicit enum:

```rust
pub enum Lectura {
    Datos(usize),  // llegaron n mensajes completos
    Vacio,         // no hay frames todavía — LA CONEXIÓN VIVE
    Cerrado,       // el par cerró el stream
}
```

And `poll_estado()` that returns it.

**`poll()` stays the same.** Nothing that already uses it is broken: the old tests,
`pump`, `bench`. The new path is additive.

## 3 · The case that really mattered

**Half a frame is not a close.**

If bytes arrive but do not complete a frame, the connection is **alive** and the rest will
arrive. Confusing that with a close is exactly the failure that produced premature cuts.

```rust
let completo = serializar(&[...]);
let media = completo[..completo.len() / 2].to_vec();  // cortada por la mitad
// antes:  poll() -> 0   (indistinguible de "cerrado")
// ahora:  poll_estado() -> Lectura::Vacio
```

## 4 · Verified

```
el_cierre_del_stream_se_ve_como_cerrado        OK   stream vacío -> Cerrado
media_trama_se_ve_como_vacio_no_como_cierre    OK   media trama -> Vacio
un_frame_completo_se_ve_como_datos             OK   frame -> Datos(1)
el_lector_puede_seguir_hasta_cerrado_sin_adivinar  OK  sin contadores
```

**43 tests in `lumen-znet`, 202 in `lumen-nodo`, all green.**

## 5 · The hub no longer guesses

`sim_flota.rs` moved from the round counter to the explicit state:

```rust
match qz.poll_estado(&mut znet)? {
    Lectura::Datos(_) => { vueltas_vacias = 0; }
    Lectura::Vacio    => { sleep(2ms); }      // la conexión vive
    Lectura::Cerrado  => break,                // fin de verdad
}
```

There remains a **safety net** of 60 s without data or close, which is a protection
against a block, not a heuristic to detect the end.

## 6 · Measured: the same or better

Complete fleet after the change:

| Boats | Facts | Accepted | Rejected |
|---:|---:|---:|---:|
| 20 | 240,000 | **240,000** | 0 |
| 40 | 240,000 | **240,000** | 0 |
| 40 | 480,000 | **480,000** | 0 |

**Zero losses.** And the receiver's code stops depending on a timer.

## 7 · What is still pending

1. **`pump()` also carries the ambiguity**: it returns `(sent, received)` without state.
   A `pump_estado()` would be coherent. Today it is not needed because the hub uses
   `poll_estado`, but it is the same debt half closed. *(Since done: see
   `operations/PUMP-ESTADO.md`.)*
2. **`Transport::read` still returns `usize`** with ambiguous `0` in `quic.rs`.
   The distinction is made in `poll_estado` looking at the `read`, so the trait stays as
   it is. Changing it would force touching stdio and SHM.
3. **`MAPSIZE` as a profile field** — still an environment variable, with automatic
   growth. *(Since done: see `operations/MAPSIZE-EN-EL-PERFIL.md`.)*
