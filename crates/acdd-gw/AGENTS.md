# `acdd-gw` — Crate Router

Read [root instructions](../../AGENTS.md), [ADR 0001](../../docs/adr/0001-crate-dag-and-layer-boundaries.md), [ADR 0013](../../docs/adr/0013-workspace-topology-transport-security-and-anti-impersonation.md), and [ADR 0018](../../docs/adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) before editing this crate.

## Local Rules & Ownership

- Keep `acdd-gw` strictly free of `rusqlite` and SQL dependencies.
- Depend on `acdd-core`, `acdd-cas`, and frozen gateway dependencies; never pull `acdd-state`, `acdd-index`, or `tree-sitter`.
- Confine `unsafe` to `src/{sandbox,keyring,exec,service}/**` and `src/net/peercred.rs`.
- Confine subprocess spawning to `src/{sandbox,exec,tool,service,daemon}/**`.
- Confine `rmcp` protocol types to `src/ingress/http_mcp.rs` and `clap` parsing to `src/cli/**`.

## Verification

```bash
cargo clippy -p acdd-gw --all-targets -- -D warnings
cargo test -p acdd-gw --lib
cargo test --test commitment_integrity
```
