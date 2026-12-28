# `acdd-cas` — Crate Router

Read [root instructions](../../AGENTS.md), [ADR 0001](../../docs/adr/0001-crate-dag-and-layer-boundaries.md), [ADR 0018](../../docs/adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), and [ADR 0019](../../docs/adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md) before editing this crate.

## Local Rules & Ownership

- Keep `acdd-cas` focused on content-addressable chunk storage, pre-hash secret scrubbing, CoW overlays, and GC leases.
- Depend only on `acdd-core` and frozen CAS dependencies; never pull `acdd-state`, `acdd-index`, `rusqlite`, or `tree-sitter`.
- Keep `#![forbid(unsafe_code)]` at the crate root; delegate CoW reflinks to `acdd-core`.
- Confine `clap` parsing to `src/cli/**`.

## Verification

```bash
cargo clippy -p acdd-cas --all-targets -- -D warnings
cargo test -p acdd-cas --lib
cargo test --test commitment_integrity
```
