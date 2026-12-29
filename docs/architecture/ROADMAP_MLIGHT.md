> English translation of [ROADMAP_MLIGHT_ES.md](ROADMAP_MLIGHT_ES.md).

- $VIEW with MSM system memory emulation
- MSM STU coverage: ~70% of basic syntax

---

## ✅ S1-S4: Rust Cognitive OS (July 2026)

> The original roadmap planned "Phase 5.1: native PdbHost" as future work.
> July 2026: all 4 phases are complete and in production.

### S1 — PdbHost + Device 8/9 (completed)

- `RedbHost`: ^GLOBALS in pure Rust (redb), no Python FFI
- `Device 8`: native HTTP client — `O 8:"GET url"` → reqwest async
- `Device 9`: native webhook server — `O 9:":8767"` → axum
- `Opcode::Open` parses device number and args
- Tests: post-crash persistence, HTTP dispatch, webhook receive

### S2 — LlmEngine + PromptBuilder + ResponseParser (completed)

- `LlmEngine` trait + `HttpLlmEngine` (OpenAI API)
- `PromptBuilder v0.2`: ^GLOBALS → LLM prompt with $ORDER limits
- `ResponseParser`: ```m / ```tool / ```msg / text
- `THINK_INTERNAL` hook intercepted in JobActor

### S3 — Tool Dispatch + WAITING (completed)

- `ToolDispatcher`: non-blocking tool calls via mpsc channel
- `WAITING` state with 100ms back-off + mailbox wake-up
- Mailbox between jobs: message in WAITING → READY

### S4 — Persistent Agent (completed)

- `Agent Loop`: canonical M code (CHECK_MAILBOX → THINK → YIELD)
- `^PROCESSES`: jobs survive restart, automatic reanimation
- End-to-end tests: webhook → mailbox → think → output

### Docs

- [ARCHITECTURE.md](../../ARCHITECTURE.md) — layers, modules, data flow, tests
- [AGENT_GUIDE.md](../../AGENT_GUIDE.md) — building your first agent
- [COGNITIVE_OS_ES.md](COGNITIVE_OS_ES.md) — overview with the Rust stack

---

## 🚀 September 2026 — M-Light on the metal (`mvm-nas` nodes)

The Rust stack-VM already runs the `mvm-nas` node family (ARMv7, 256 MB):
native devices, LLM from the node, DDP, and a conversational REPL with live READ.
Date-by-date details in [`CHANGELOG.md`](../../CHANGELOG.md).

- **Devices**: `http`/`llm` (native TLS), `ddp:*` (health/pull/push/agent + refs
  by reference), `ssh:exec` (fail-closed), `rag:query`/`rag:stats` (local TF-IDF),
  **`rag:embed`/`rag:embed:stats` (cosine vector search)**,
  `sys:top`, `zroutines` (MSM-style ZS), `spawn:run`.
- **Interpreter**: inline `D ^RUTINA` with resumable yields (devices inside
  routines), local labels resolved, classic `$L/$P/$E` (`%CONF` suite
  37/37), live READ in the REPL.
- **Reliability**: DNS retry (http/llm/ssrf), portable `Atomic64` (mips32),
  `MVM_NO_JIT` gate for nodes without a toolchain.
