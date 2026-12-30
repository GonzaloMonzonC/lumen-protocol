# Review of the decision chain — Poli, Astrid, Smith and Zalo

**Date:** 2026-10-19 · **Consulted:** Poli (`:8082 /v1/chat`), **Astrid** mode (recorded evidence) and **Creative** mode; **Smith** (multi-perspective synthesis); **Zalo** (ecosystem KB).
**Method:** short messages without accents (the DLL breaks with UTF-8). **Every Poli figure verified** with a second independent query before accepting it.

> **Note (2026-12-29).** This document is a **dated review (2026-10-19)**; it is kept as a record. Afterwards: P0-2 (per-tool telemetry) **was done** (`docs/research/DISENO-P0-2-telemetria.md`, `P0-2-RESULTADO.md`) and the agentic host proposal is still **not implemented** (re-verified 2026-12-29 in `PROPUESTA-MVM-host-agentico.md`).

[Español](REVISION-cadena-decisiones_ES.md)

---

## Verdict of the review: **the chain is badly ordered**

The four decisions (`P0-1` → `agentic host` → `transport` → `Zalo query`) have an **order** problem, not a content one. And none of the three sources agreed with the proposed order.

### The order I proposed

```
P0-1 (prune) → agentic host MVM → QUIC transport → Zalo ratifies
```

### The order the three sources return

| # | step | who asks for it |
|---|---|---|
| **0** | **Zalo pre-ratifies CRITERIA**, not the result | Smith |
| **1** | **Reconcile the 5 agent figures** | Astrid (blocking) |
| **2** | **Baseline + tool graph** (not just frequency) | Astrid + Smith |
| **3** | **ADR/spike of the agentic host** | Smith |
| **4** | **Prune in reversible waves** (alias, shadow, flags) | Smith |
| **5** | **Frame v0 contract + QUIC in parallel** | Smith |
| **6** | **BOUNDED purity certificate** | Creative + Smith |
| **7** | **Final freeze + ratification** | all |

---

## 1. The blocking finding (Astrid, verified)

> *"I cannot criticise the content of the 4 docs: they are not recorded. It does not exist in the evidence: 117 or 52 tools. `^SYS(MCP)` only has type=http and url for 5 servers. **Zero telemetry per tool.**"*

**Without telemetry, pruning 117→52 is an act of faith, not architecture.** My proposal used the real usage *from the Asus study* — one agent, one machine, one week. That is not system telemetry.

And there is a contradiction I myself pointed out and did not apply: **P0-2 (telemetry) was in the backlog and I put it behind P0-1.** Astrid detects it: *"pruning without a measurement prerequisite breaks consumers invisibly and unfalsifiably"*.

## 2. The five agent figures (verified twice)

| Source | Value |
|---|---|
| `^MVM(agents)` | **8** |
| `^MVM(api) agent_count` | **7** |
| `^MVM(api) agents_count` | **4** |
| `^ANGI(metrics,agents_online)` | **12** |
| `^MVM(router) agents` | **2** |

> *"Giving agentic host authority to a component whose own host accounting contradicts itself inside the same node is a governance risk, not a performance one. **The host does not know whom it hosts.**"*

**Confirmed in two independent queries.** It is real and I had not seen it.

**Smith adds the nuance that makes it worse:**
> *"The 5 figures are not 5 numbers: they are **5 ontologies**. Agent ≠ process ≠ session ≠ bot ≠ tool caller. Reconciling is defining identity, not adding up."*

## 3. There is no substrate for transport between nodes

| Verified | Result |
|---|---|
| `^SPACE` | **3 spaces, all 3 on loopback** (`127.0.0.1:9100/9102/9104`) |
| `^BIND` | **does not exist** |
| `^VIRTUAL` | **does not exist** |

> *"Decision 3 (transport between nodes) has no discovery layer to operate on. It is a decision without a prerequisite."*

**A wire format is being decided for nodes that do not exist yet.** Zalo ratified `frame.rs` — but Zalo ratifies against its KB, not against a real multi-node deployment.

## 4. The dispute that adds most value: Astrid vs Creative on the freeze

**Astrid (evidence):**
> *"Inverted canonisation. The wire format is frozen without a single production instance validating it. If the frame is frozen first, pruning and the host re-scope become breaking changes. **It is the most expensive decision to revert and it is placed last — but it operates as first.**"*

**Creative (triggers):**
> *"I disagree: freezing `frame.rs` is cheap and reversible; what is expensive and irreversible is the **purity certificate** it issues. […] The biggest risk is not the ice, it is the museum: exhibiting a stuffed frame as if it were the film."*

**Smith resolves the conflict, and the resolution is better than both positions:**
> *"Astrid is right that the final freeze goes at the end; but it needs a **provisional freeze** before. The difference is «work contract» vs «irreversible lock»."*

**This is what we were missing.** I posed the canonical as a binary decision (yes/no). It is not: there is a **v0 contract** (to be able to measure and build) and a **final freeze** (with certificate). Separating them unblocks everything without compromising anything.

## 5. Where Smith corrects both

> *"**frame.rs and QUIC are not a single decision.** The codec must be transport-agnostic. If you couple frame to QUIC, the purity certificate becomes impossible or very expensive."*

**This invalidates part of my transport proposal.** I wrote *"LUMEN over QUIC"* as if it were one unit. They are two layers: **the codec (frame) and the transport (QUIC)**. Coupling them prevents certifying the codec.

## 6. The warning about pruning I had not considered

> *"**Pruning by use is not pruning by value.** Low-use tools can be a critical fallback, a safety route or a long tail of tasks. The unit of decision is the **task graph**, not the call ranking."*

My whitelist of 17 was based on "what the Asus agent uses". That is call ranking. **It is not a task graph.** And the Asus study itself says that `pattern_*`, `model_*` and `objective_*` were not used — but neither did the flow justifying them exist. **Pruning them now closes the door to a flow that has not yet been tested.**

---

## 7. Concrete corrections to the four documents

| Doc | What changes |
|---|---|
| **P0-1 profiles** | It stops being step 1. **P0-2 (telemetry) goes in front**: without an invocation inventory, pruning is not falsifiable. And the whitelist of 17 is reviewed with a **task graph**, not a use ranking |
| **Agentic host MVM** | Blocked by the **5 figures**. Before giving host authority, identity has to be reconciled |
| **Transport** | **Separate codec and transport.** Frame v0 contract now; final freeze at the end. QUIC can start in parallel, not coupled |
| **Zalo query** | Zalo ratified the canonical **without a multi-node instance validating it**. The ratification is valid as a criterion, not as production evidence |

## 8. What this does NOT change

- **`frame.rs` is still the canonical** (Zalo + code). What changes is **when** it is frozen.
- **`filesystem` and `web` stay** (measured: 0.31 ms, 4 unique tools, DDG free). I sustained that with real data from this machine, and none of the three consulted questioned it.
- **The thesis of the Asus study** (the stack fails by surface) still stands. What fails is my plan to act on it.

---

## Conclusion

**The proposed chain had the order inverted on two axes**, and the three sources agree in pointing it out although they differ in detail:

1. **Measure before pruning** — and I had telemetry in the backlog, behind the pruning.
2. **Reconcile identity before giving host authority** — five contradictory figures in the same node.
3. **Separate contract from freeze** — neither freeze now (Astrid) nor leave it to the end without a contract (my plan).
4. **Separate codec from transport** — coupling them makes it impossible to certify the codec.

**The next real step is not writing code: it is P0-2 (per-tool telemetry).** It is the piece that does not exist today, that unblocks pruning with data and that is also the entry point to reconcile the 5 figures. It is the only one in the whole backlog that is a **prerequisite of the others**.
