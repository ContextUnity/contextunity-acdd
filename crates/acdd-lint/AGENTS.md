# `acdd-lint` — Crate Router

Read [root instructions](../../AGENTS.md), [source router](../../src/AGENTS.md), [ADR 0016](../../docs/adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md), [ADR 0001](../../docs/adr/0001-crate-dag-and-layer-boundaries.md), and [modularity](../../docs/architecture/modularity.md) before editing this crate.

## Local Rules & Ownership

- Enforce `INV-LINT-CONTRACT-CRATE` (rule `INV-LINT-CONTRACT-CRATE`):
  - Depend strictly on `acdd-core` within the workspace.
  - Depend strictly on workspace-inherited `serde`, `serde_json`, `serde_yaml`, and `schemars` externally.
  - Never import `acdd-spec`, `acdd-index`, `acdd-state`, `src/`, `rusqlite`, `tree-sitter`, or `pulldown-cmark`.
- Own every lint contract and its configuration here (`INV-SINGLE-OWNER`):
  - Closed enums, rule and selector contracts, `ast_pattern`, rule examples, and the allow file.
  - Built-in rule declarations and the `settings/` resolver: `decl.rs` declarations, `common.rs` overrides and resolver, `mod.rs` decoding and the single `RuleSettings::validate`.
  - `.acdd/lint/*.yaml` loading (`load.rs`, `lint_file.rs`).
  - Fenced `acdd-rule` block validation (`parse_acdd_rule_block`).
  - The rule-entry position scanner (`positions/`).
- Keep the crate `#![forbid(unsafe_code)]` (`ARCH-UNSAFE-CONFINED`). The position scanner is safe Rust. It reproduces the line of every rule entry and zone key of the parsed YAML.
- Keep SQL-confined evaluators in `crates/acdd-index/src/db/lint/`. This crate holds no SQLite, index fact, or evaluator code.
- `acdd-core` and `acdd-state` never depend on this crate.
- Change settings only through decoding plus `RuleSettings::validate`. There is no mutable access to the override map.

## Verification

```bash
cargo clippy -p acdd-lint --all-targets --all-features -- -D warnings
cargo test -p acdd-lint
cargo test --test commitment_integrity
```
