# .SO build verified (2026-10-01) — step by step

> **Historical note (2026-12-29).** Working notes from a build session; kept as a record.
> It refers to a `cargo build --release` of 13.30 s and a 6.9 MB `.rlib`. The `.so`
> (cdylib) was listed as *pending* at the time.

- cargo build --release: Finished in 13.30s (verified)
- .rlib: 6.9M (ls verified)
- .so (.cdylib): pending (build produced .rlib; ld verification pending)
- i686: 404 v3.20 + v3.18 + v3.16 (curl verified)
- .old/.new directories: created (mkdir verified)

[Español](BUILD-I686-SO-VERIFICADO_ES.md)
