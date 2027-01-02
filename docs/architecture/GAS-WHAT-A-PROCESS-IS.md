# Gas: a process here is not an eternal process

> **The difference from classic MUMPS, said plainly.**
> In a traditional MSM/MUMPS a job stays in memory for its whole life: it starts at
> three in the morning and by five it is still walking the same global, eighty hours
> if need be. Not here. Here a process **has a gas budget** and **yields the turn**
> when it runs out.

## Why it is capped

Because a node is not a single-tenant machine. The HTTP server, the LLM gateway, the
cron and the agents' jobs share the same process: if an M loop can hold the thread
for ever, it holds the whole node with it.

A classic MUMPS avoids that by not having concurrency at all. Here the price is paid
the other way round: **what is capped is the unit of execution** (the gas *slice*),
not the process.

| | Classic MUMPS | LUMEN |
|---|---|---|
| An infinite loop | takes the job (and the machine) | **cuts: gas exhausted**, hands the turn back |
| Half-done state | job is lost | **persisted**, resumed on the next slice |
| Who is in control | the operator watches `^JOB` | the node, by design |

## How it works (what is really in the code)

- `--gas <n>` — budget per slice (default **500,000**).
- `MAX_SLICES` — up to **10,000** slices per command; `run_command`'s loop re-slices
  itself while gas is replenished.
- If gas really **is** exhausted (slices are gone), the command **has not finished**:
  what you see is a half-way state. Since 2 Jan 2027 it says so:

  ```
  ! gas agotado: el comando NO ha terminado (N rebanadas). Es un estado a medias;
  sube --gas o parte la rutina en trozos.
  ```

  Before, it said nothing and the symptom was a process working without advancing.
  That is how the protocol corpus load went: 200,270 statements in a single routine,
  the process sat at 21,168 of 66,752 chunks and did not complain.

## What this implies for whoever writes routines

**1. A process cannot be eternal: make it inexhaustible.**

If the task is long (walking a corpus, sweeping a global, indexing), it is **not**
written as one loop that ends when the global ends. It is split:

```
; instead of one F walking 200,000 nodes at once
S desde=$G(^ESTADO("corpus","ultimo"))
D LOTE^MI_RUTINA(desde, 4000)   ; one batch per call
```

And whoever calls it (the node's cron, a job, or the worker itself) repeats until
there is no more left. Each call fits in its gas and leaves the state (`^ESTADO`)
for the next one.

**2. The state has to live outside the routine.**

A resumed process does not remember local variables: it remembers what it wrote to
the PDB. That is the difference between:
- *insisting*: starting over and repeating work (and duplicating writes if it is not
  controlled),
- *resuming*: reading `^ESTADO(...)`, continuing where it stopped, writing the new cursor.

That is idempotence: the batch can be repeated with no effect if it was cut half-way.

**3. And above all: the process must observe itself.**

In a classic MUMPS somebody watches `^JOB` from the outside. Here the accounting lives
**inside** the node and is read in the same language:

| What you want to know | Where it is |
|---|---|
| server counters | `^ROUTER` |
| service and state | `/health` |
| how far along, how much left | the routine **writes it itself** into `^ESTADO` |

A long process **writes its own progress** (`^ESTADO("corpus","hechos")=21168`) on each
batch. So that:
- if it is cut, the next round knows exactly where to continue;
- if it stalls, it shows (the counter does not move) without having to look at the process;
- whoever started it can ask for the result instead of guessing it.

**Self-observation is not decoration**: it is the only mechanism coherent with a capped
engine. If gas can cut you at any point, the process has to **know where it is**, or the
cut becomes lost work or duplicated data.

## A warning for those coming from classic MUMPS

This is not a capacity cut: it is a different execution model.

| Idea you bring | How it is here |
|---|---|
| «start the job and wait» | split into batches and resume, state in the PDB |
| «watch the job with `$JOB`» | the process writes its progress into `^ESTADO` and you read it |
| «a job can run for days» | a command lasts one gas budget; the *work* lasts as long as it takes |
| «if it falls over, restart it» | if cut, it **resumes** (the state is already written) |

## In one line

**Gas does not limit what a node can do; it limits how much it can do in one
sitting.** Long work is spread into batches and each batch records where it got to —
because a process that can be cut at any point **must observe itself**.
