# RESOLVED — a `$$FUNC` that yields lost its return value

> Found and closed on 2026-11-23 while debugging Smith.
> Commit: `27c330f8` in `lumen-protocol`.

[Español](BUG-func-yield-return_ES.md)

## Symptom

An M function that makes a call to a device that produces `yield` (`llm:call`,
`user:ask`) and then returns a value with `QUIT`, **lost that value** when the engine
resumed.

```m
A1(n)              ; sin ceder -> funcionaba
 QUIT n
     W $$A1^T(7)   ->  7        ✅

A2(n)              ; cedía en llm:call -> NO funcionaba
 NEW r
 SET r=$DEVICE("llm:call","hola","sys","local","m")
 QUIT 1
     W $$A2^T(1)   ->  ""       ❌ (debería ser 1)
```

It failed **in silence**: no error, no exception, empty value. The worst mode.

## Why it broke — two chained causes

The first fix attempt fell short because the failure had two layers, and the second was
not visible until the first was removed.

### Layer 1 — the infinite loop of `yield_future`

`reanudar_funcion` did `yield_future = None` on resuming, with the idea that "the device
is already resolved". But `$DEVICE("llm:call")` is **re-executable by design**: if it
finds an id in `yield_future`, it reuses that future and does `poll` instead of creating
another fork.

By deleting the id, the re-executed `SET r=$DEVICE(...)` instruction created a **new**
LLM call, which yielded again, which resumed again… Real trace of the loop:

```
[REANUDAR] entrada inner_ip=4 recogido=false
[REANUDAR]   i=4 op=Set ctrl=Continue yield=true
[REANUDAR] entrada inner_ip=4 recogido=false      ← y otra vez, 60+ veces
```

`inner_ip` nailed to the `SET` forever. The id **must not be deleted**: the device itself
cleans it when `llm_poll` returns `Some`.

### Layer 2 — the value travelled in an ephemeral register

With layer 1 removed, the function already reached the `QUIT`. But the value was still
lost, and the reason is by design:

- The `QUIT` value travelled in `return_value`, a **single and ephemeral** register.
- The main instruction (`W "|",$$A2^T(1),"|"`) had already been executed with the `Null`
  that `eval_function` returned on yielding.
- That `Null` was already printed. When the real value arrived, **it had nowhere to go**:
  the instruction had already been consumed.

## The fix — the same mechanism by which `.REF` already worked

The conceptual key: **`.REF` works because it writes to `state.vars`, which survives the
yield**. `$$FUNC` had no such place. It had to be given one, not to fix "the journey" of
the value.

1. **The resume's `QUIT` deposits the value in `state.vars`**, with key
   `%QUITFUNC:LABEL.RUT#depth` (label + routine + depth, so as not to collide with nested
   `$$FUNC`s).
2. **The main ip is rewound** and the expression is re-evaluated.
3. **`eval_function` collects the value** from `state.vars` and returns it, **without
   re-entering the function** (re-entering would trigger a second `llm:call`).
4. **On rewinding `state.output` is truncated** to what there was before the instruction.
   Without this the partial WRITE of each attempt accumulated: `"|||1|"` instead of
   `"|1|"`.

That last point took a while to see and is essential: the rewinding re-executes the whole
instruction, including its `WRITE`.

## Verification (real output)

```
A1 sin ceder     '|7|'          control
A2 cede, QUIT 1  '|1|'          antes: ''
A3 cede, QUIT r  '|OP:sys|'     antes: ''
```

Smith end to end, with `^LLMROUTER(mode)="local^m"` pointing at the mock:

```
$$STREAM^SMITH  ->  '|RET=1|OUT_LEN=223|'
```

**Both** paths at once: return value (`RET=1`) and `.REF` with 223 characters of text from
the advisers.

Tests: **80/80** (79 previous + `funcion_que_cede_devuelve_su_valor_de_retorno`).
Green are those that protect the path that should not change:

- `yield_inside_local_do_resumes_no_replay`
- `yield_inside_do_block_no_duplicate_effects`
- `yield_inside_for_body_no_duplicate_effects`
- `nested_for_with_device_resumes_without_collision`

## What was discarded along the way (with tests, not guesses)

| Hypothesis | Result |
|---|---|
| `QUIT` with a value does not compile well | **No.** `vm.rs` evaluates the argument and sets `return_value` |
| The function does not reach the `QUIT` | **No.** A `WRITE` before the `QUIT` does print |
| `.REF` is broken | **No.** It is the channel that always worked |
| The value is lost in `reanudar_funcion` | **Partial.** There was layer 1; layer 2 was earlier |
| Rewinding the ip is enough | **No.** `state.output` must be truncated and the value deposited in `state.vars` |

## Reproduce

```bash
# Caso mínimo (necesita el mock en 127.0.0.1:58099)
python ~/AppData/Local/hermes/scripts/diag_quit_yield.py

# Pipeline completo de Smith
python ~/AppData/Local/hermes/scripts/smith_e2e2.py
```

Engine trace:

```bash
LUMEN_TRACE_FUNC=1 python diag_quit_yield.py
```

## Method lesson

The fix came from an observation by Gonzalo: *"pass-by-reference works, now we use
`D FUNC^RUTINA(.variable)`"*.

Not because `.REF` had to be used in Smith, but because `.REF` works **because it writes
to a place that survives**. That is what had to be copied to the return. The journey of
the value was being fixed when the problem was the destination.
