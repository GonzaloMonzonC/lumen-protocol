# The same business logic in M and in Python

A real comparison, not a synthetic micro-benchmark: **one admission engine with 15 prioritised
rules**, written twice — once in Python the way a good programmer would write it, once in M for the
MVM. Then both are run over the same cases and compared **case by case**.

The point is not "M is faster". It is not. The point is what you trade.

## Run it

```bash
python verificar.py 200      # 200 cases: verifies both engines agree, exits 1 if not
python medir.py              # sizes + timings
```

Requires `implementations/mcp-servers/pdb/lumen_mlight.py` (the DLL wrapper) and the built
`lumen_mlight.dll`. Set `LUMEN_MLIGHT_LIB` to compare a different build.

## Step 1 — prove they do the same thing

Comparing size or speed is meaningless until both produce identical output. `verificar.py` decides
every case in both engines and compares **score, the rule that fired, and the verdict**:

```
n = 200
casos en M: 200
divergencias: 0
huella python: 385154
huella M     : 385154
IDENTICOS: SI
```

The stamp (`sum(score × (id+1))`) collapses the whole result set into one number: 385154 on both
sides means 200 decisions are byte-for-byte equivalent.

**This step caught a real bug in the M translation** — the Python had `min(int(income/100), 30)` and
the M version was missing the cap, so 69 of 200 cases diverged. The engine was right; the port was
wrong. Comparing before measuring is what surfaced it.

## Step 2 — what it costs, both ways

| | Python | M (MVM) |
|---|---:|---:|
| **Lines of logic** | 133 | **64** |
| Files | 1 | 1 |
| **External dependencies** | 8 imports (stdlib) | **0** |
| Classes / dataclasses / enums | 4 | 0 |

**M is 2.1× shorter with zero dependencies.** No imports, no Decimal, no dataclass, no Enum — just
the engine. That matters for a reason a CTO feels: fewer modules means fewer contracts that break,
nothing to install, and no drift between what the docs say and what runs. **The logic is readable
end to end, and what is readable is auditable.**

## Step 3 — and what it loses

Timings after the 2026-11-27 inline-cache fix (see `docs/research/BENCHMARKS.md`). `medir.py` times the
**full process** for both sides, and the M column runs `perf_m.py` (engine only — not
`verificar.py`, which would add the Python reference run to M's time):

| n | Python | M (MVM) | Ratio |
|---:|---:|---:|---:|
| 200 | 418 ms | 544 ms | 1,3× slower |
| 2.000 | 449 ms | 1.572 ms | 3,5× slower |
| 20.000 | 1.088 ms | 12.247 ms | **11,3× slower** |

> **Be careful with the small-n rows.** At n=200 most of the time is process start-up (loading the
> DLL, initialising the engine), not the workload. The difference grows with volume because Python
> holds 20.000 cases in a list in RAM while every `^CASE(i,...)` in M is a store read.
>
> Absolute values move with machine load — an earlier run on the same machine gave 7.688 ms
> instead of 12.247 ms at n=20.000. **The ratio is the finding; the milliseconds are not.**

**Before the fix this was ~41× slower at n=20.000.** The fix (caching the normalised body of inline
`IF` blocks instead of re-processing it on every execution) cut it to ~11×. The remaining gap is
storage access, not the interpreter.

## The honest conclusion

| | Verdict |
|---|---|
| **Where M wins** | Size, dependency count, auditability, and where the state lives (a PDB global, not an ORM). |
| **Where M loses** | Computationally heavy loops. 14× at 20.000 cases, and it will not close by itself. |
| **What that means** | M is for **business logic and orchestration**, where the cost is complexity, not CPU. It is not for bulk data processing. |

Anyone claiming M is "just faster" is selling something. It is *smaller and legible*; the price is
raw computation. For a decision engine that has to be explained years later, that is usually the
right trade. For a backtest over 20 million rows, it is not.

## Files

| File | What |
|---|---|
| `admission.py` | The Python implementation — written properly, not as a straw man |
| `ADMISION.m` | The same engine in M, idiomatic, no line-count tricks |
| `verificar.py` | Case-by-case equivalence check (this is the one that matters) |
| `perf_m.py` | Engine-only run, for timing M fairly |
| `medir.py` | Sizes and timings |
