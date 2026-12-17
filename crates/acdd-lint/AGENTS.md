# `acdd-lint` — Crate Router

Read [root instructions](../../AGENTS.md), [source router](../../src/AGENTS.md), [ADR 0016](../../docs/adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md), [ADR 0001](../../docs/adr/0001-crate-dag-and-layer-boundaries.md), and [modularity](../../docs/architecture/modularity.md) before editing this crate.

## Local Rules & Ownership

- Enforce `INV-LINT-CONTRACT-CRATE` (rules `INV-LINT-CONTRACT-CRATE`, `INV-LINT-CONTRACT-EXTERNALS`): depend strictly on `acdd-core` within the workspace and strictly on workspace-inherited `serde`, `serde_json`, `serde_yaml`, and `schemars` externally. Never import `acdd-spec`, `acdd-index`, `acdd-state`, `src/`, `rusqlite`, `tree-sitter`, or `pulldown-cmark`.
- Own every lint contract and its configuration here (`INV-SINGLE-OWNER`): closed enums, rule and selector contracts, `ast_pattern`, rule examples, the allow file, built-in rule declarations and the `settings/` resolver (`decl.rs` declarations, `common.rs` overrides and resolver, `mod.rs` decoding and the single `RuleSettings::validate`), `.acdd/lint/*.yaml` loading (`load.rs`, `lint_file.rs`), fenced `acdd-rule` block validation (`parse_acdd_rule_block`), and the rule-entry position scanner (`positions/`).
- Keep the crate `#![forbid(unsafe_code)]`; the position scanner is safe Rust and reproduces the line of every rule entry and zone key of the parsed YAML (`ARCH-UNSAFE-CONFINED`).
- Keep SQL-confined evaluators in `crates/acdd-index/src/db/lint/`; this crate holds no SQLite, index fact, or evaluator code. `acdd-core` and `acdd-state` never depend on this crate.
- Settings change only through decoding plus `RuleSettings::validate`; there is no mutable access to the override map.

## Verification

```bash
cargo clippy -p acdd-lint --all-targets --all-features -- -D warnings
cargo test -p acdd-lint
cargo test --test commitment_integrity
```
