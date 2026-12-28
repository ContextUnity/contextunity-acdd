# `acdd-ui` — Crate Router

Read [root instructions](../../AGENTS.md), [ADR 0001](../../docs/adr/0001-crate-dag-and-layer-boundaries.md), [ADR 0013](../../docs/adr/0013-workspace-topology-transport-security-and-anti-impersonation.md), and [ADR 0018](../../docs/adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) before editing this crate.

## Local Rules & Ownership

- Keep `acdd-ui` strictly free of `rusqlite`, SQL dependencies, and OpenSSL linkage.
- Keep `#![forbid(unsafe_code)]` at the crate root.
- Gate Linux tray/notification dependencies (`ksni`, `notify-rust`) under `[target.'cfg(target_os = "linux")'.dependencies]`.
- Confine subprocess client spawning to `src/client/**` and `clap` parsing to `src/cli/**`.

## Verification

```bash
cargo clippy -p acdd-ui --all-targets -- -D warnings
cargo test -p acdd-ui --lib
cargo test --test commitment_integrity
```
