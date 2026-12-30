# P0-1 seen from the game study — and a finding that widens it

**Date:** 2026-10-19 · **Source:** `analisis/estudio-lumen-juego-pdb-mvm-2026-10/` (26 docs) + real code

[Español](P0-1-vs-estudio-juego_ES.md)

---

## Summary

> **P0-1 does not break, but it falls short: the MCP catalogue is not the only inventory of
> tools in the stack.**
> The MVM has its own — `^TOOLS` + `$DEVICE("tool:list")` + `%AGENTE.m` (full tool-calling
> loop, DISENO-4, 2026-10-04). Pruning Hermes's catalogue **does not prune the real surface
> of the stack**: it prunes one.

---

## 1. The finding: there are TWO tool catalogues — and their state in OSS is asymmetric

### Real state in the OSS repo (verified with `git ls-files`)

| Piece | In the OSS repo? | Evidence |
|---|---|---|
| **`llm:tools` + `tool:list` (Rust host)** | ✅ **YES** | `implementations/rust/lumen-m-light/src/host.rs` — versioned, compiled by default |
| **`%AGENTE.m` (tool-calling loop)** | ❌ **NO** | `.gitignore:132` — `build-iso-i686/` entirely excluded |
| **`^TOOLS` base (the 10)** | ❌ **NO** | written from `%AGENTE.m` (`D TOOLS^%AGENTE`) |
| Rest of the `.m` routines | only **5** in git | the ISO workshop stays outside by design |

**Correction to what I said before:** the *mechanism* is in OSS and in production;
**`%AGENTE.m` and its `^TOOLS` catalogue are not**. They are in the workshop of
`build-iso-i686/`, excluded on purpose (869 MB of artefacts + private IPs of the internal
network). A `git clone` of the OSS repo **does not bring the loop nor the catalogue**.

That is: **the capability is in the base, the reference agent is not published.** That is a
relevant difference for any conclusion about "surface of the stack".

| | MCP catalogue (what we prune in P0-1) | MVM catalogue (`^TOOLS`) |
|---|---|---|
| Where it lives | `TOOLS` in 4 `server.py` | global `^TOOLS(__names + desc)` |
| Who lists it | `tools/list` (JSON-RPC) | **`$DEVICE("tool:list")`** |
| Who runs it | the MCP client | **`%AGENTE.m` → `$$EJECUTA`** |
| Cost in the prompt | **14,138 tokens, every turn** | **0 until you ask** |
| State | always loaded | 82 → 17 after P0-1 (pending) |

**Evidence in code** (`implementations/rust/lumen-m-light/src/host.rs`):

```
$DEVICE("tool:list")          -> "nombre|descripcion" por tool
$DEVICE("tool:list","g:NS")   -> idem leyendo el catalogo de ^NS
$DEVICE("tool:list","r:RTN")  -> idem con RTN devolviendo "nombre|desc" por linea
```

And `%AGENTE.m` is the whole loop: asks for the catalogue → `llm:tools` → runs the calls →
returns results to the LLM → repeats up to `MX` rounds. **Native tool-calling in M, without
MCP in between.**

### What it means for P0-1

- **It does not invalidate the proposal.** Hermes's prompt still pays 14,138 tokens and is
  still where trimming is cheapest.
- **It bounds its scope, and that has to be said.** «117 → 52 tools» is true **for the
  Hermes client**. It is not «LUMEN's surface is 52 tools»: the MVM has its own inventory,
  and `^TOOLS` **we have not measured it**.
- **It opens a question that is already answered:** `^TOOLS` base has **10 tools**
  (measured, see below). The MVM does not have the surface problem: it solved it by design.

---

## 2 · The MVM has the mechanism, but not the cognitive catalogue

`tools_for_profile()` + allowlist + `$DEVICE("tool:list")` **which already accepts a
reference** (`"g:NS"`, `"r:RTN"`) means the MVM **can** serve a different catalogue per
profile without touching the engine: `^TOOLS` on one side, `^TOOLS_AGENTE` on another, and
`%AGENTE` points at whichever.

**But today that catalogue is 10 node utilities.** The mechanism is there; the cognitive
content is not.
If some day the MVM has to do Hermes's job, **the cognition tools have to be taken to it** —
and then P0-1 (which 17 are loaded) becomes the design of *that* catalogue. Today it is not
a migration: it is a gap.

**It is not an argument to touch P0-1 now.** It is context so as not to believe that the
MVM already solves this.

---

## 3 · The replay (doc `15`) will change the pruning criterion — but not today

The thesis of `15`: the agent runs in the MVM with the LLM as a **device with cache**, and
each decision leaves a **certificate with digest** re-executable.

If that advances, some thinking tools lose weight:

| tool | with replay in MVM |
|---|---|
| `decision_log` | **the certificate replaces it** |
| `assume` | the certificate records the assumptions |
| `state_snapshot` | **the digest** is the verifiable snapshot |
| `agent_message` | just as useful |
| `task_*` | just as useful |

**It does not change today's decision**: the `19-que-toca-la-base` makes clear that the
**LLM cache contract is not defined** (*"today there is none"*), and the replay does not
exist. But it is worth having written for the pruning in 3 months: **if the certificate
arrives, `decision_log` and `assume` are worth less than the Asus study says.**

---

## 4 · Gas is the SAME defect as the 100/100 budget

**Source:** `11-gas-como-mercado` §1, `22-enums-wasm-y-gas`.

MVM's gas is **flat**: a taken branch (~30 µs) and a non-taken one (~6 µs) cost the **same
1 gas**. And the `22` found that **from ~250 writes the program runs out of gas** with the
default of 1000.

> It is literally `Budget exceeded: 100/100` in thinking: flat counter, arbitrary default,
> cuts legitimate work mid-task, fails in silence.

**Consequence:** when we fix P0-4 (or the budget), **the criterion must be the same in both
places** —the limit protects against loops, it does not ration interactive work; and the
default must not cut legitimate use—, not one solution per server. Otherwise we fix the
same pattern twice with two different criteria.

---

## 5 · What is NOT affected (verified, so as not to look again)

| Doc | False alarm |
|---|---|
| `09` FHIR factory | its «profiles» are `StructureDefinition`, not tool catalogues |
| `16` tree / profiler | product and data, not agent tools |
| `16` VistA/Cache niche | asks **not to break what works** — exactly what P0-1 does |
| `12` voice as `$DEVICE` | fits «without touching anything»: reinforces, does not condition |
| `02`,`04`,`05`,`13`,`14` (network, sailboats, trucks, van, swarm) | product and hardware; do not touch the core |

---

## Verdict

| Question | Answer |
|---|---|
| Does P0-1 change? | **No.** 117 → 52 tools in Hermes's prompt is still right and measurable. |
| What has to be added? | **Scope note**: there are **two** surfaces (MCP and `^TOOLS`); P0-1 touches one. |
| What NOT to advance? | Pruning by «the certificate replaces `decision_log`»: the replay does not exist. |
| What is reinforced? | Flat gas and 100/100 are **the same pattern**: fix them with the same criterion. |
| What is corrected? | `^TOOLS` **is not a pruning precedent**: they are 10 node utilities, none cognitive. |
| What is discovered? | `%AGENTE.m` and `^TOOLS` **are not in OSS** (`.gitignore`); only the *mechanism* (`llm:tools`, `tool:list`) is published. |

### `^TOOLS` measured — and why it is NOT an argument in favour of P0-1

`%AGENTE.m` line 113 declares the base catalogue:

```
^TOOLS("__names") = "%SS,%GD,%WIFI,%NM,%CRON,%AG,sys:ps,sys:mvm,audio:info,cam:list"
```

**10 entries.** Against the 117 of MCP. **But they are not comparable, and saying «the MVM
is already pruned» was a bad reading of mine.** Look at what they are:

| tool | what it is |
|---|---|
| `%SS` | system status (process, RAM, network, DDP, jobs) |
| `%GD` | directory of globals and routines |
| `%WIFI` | wireless network |
| `%NM` | network manager |
| `%CRON` | scheduled tasks |
| `%AG` | agent |
| `sys:ps`, `sys:mvm` | processes / VM |
| `audio:info`, `cam:list` | devices |

> **They are node administration, not a catalogue of AI agent tools.** They are the
> equivalent of `htop`, `iwconfig`, `crontab -l`. None of them is «read memory», «record a
> decision», «search the PDB» or «talk to another session».

**Consequence:** the MVM has **10 system utilities**, not 10 cognitive tools. **P0-1's
principle does not apply there**, because there is nothing to prune: they are few and all of
them are needed. And **it does not serve as a precedent** that «the stack already prunes by
design» — that argument falls.

What **does** stand: the *mechanism* (`tool:list` with reference to `^NS` or `r:RTN`) allows
serving different catalogues. It is a capability, not an applied policy.

**Where `^TOOLS` is revealing:** with 10 node utilities and **no cognitive tool**, the MVM
**cannot** today do the same work that Hermes does with thinking+pdb. The 117 MCP tools are
not redundant with `^TOOLS`: **they are the layer missing in the MVM**. That moves the
question's place — it is not «we can prune both», it is «one has 10 node utilities and the
other 117 of cognition».

**None of this blocks P0-1.** The game study confirms the direction and adds two future
fronts that are worth leaving written, not solved.
