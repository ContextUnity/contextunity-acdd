# `acdd-code` — Crate Router

Read [root instructions](../../AGENTS.md), [source router](../../src/AGENTS.md), [indexing architecture](../../docs/architecture/indexing.md), [performance](../../docs/architecture/performance.md), [ADR 0007](../../docs/adr/0007-sqlite-code-map-concurrency-and-staged-publication.md), [ADR 0008](../../docs/adr/0008-merkle-commitments-and-compressed-fact-storage.md), and [ADR 0016](../../docs/adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) before editing. Read [language extractors](src/languages/AGENTS.md) before modifying `src/languages/`.

## Optical Crystallography Submodule Ownership Map

The crate follows an acyclic top-level DAG (`13/15` entries in Wave 0, reserving `main.rs` + `cli/` for Wave 3):

| Stage / Module | Role | Key Ownership & Boundaries |
|---|---|---|
| `models/` | Pure domain types & interning | Graph types, `SymbolNodeId`, tags, `interner.rs` |
| `semantic/` | Semantic IR & packed fact store | Relations, builtins, `typed_facts/` |
| `lint_contract/` | Pure lint contracts (`#![forbid(unsafe_code)]`) | Absorbed from `acdd-lint`: rule/selector/settings/allow/positions; zero SQLite or parser deps |
| `scanner/` | File discovery & role stamping | `acdd_core::fs::walk` consumer; stamps `FileEntry.role` |
| `docs/` | Markdown indexing & doc links | Links/slugs reuse `acdd_core::markdown` |
| `languages/` | Language profiles & framework manifests | Feature-gated `lang-*` / `all-languages`; loads `.acdd/frameworks` via `ConfinedDir` |
| `ast/` | Tree-sitter extraction & scope analysis | Single-pass extraction, `walk_in_order_with_ancestors` |
| `linker/` | Cross-file symbol/bond resolution | Language-free universal linker |
| `pipeline/` | Cold/delta build orchestration | `CodeMapStore`, atomic staging, `effective_file_role_classifier` |
| `store/` | SQLite Lattice (sole `rusqlite` owner) | `commitments/`, `facade/`, `reader/`, `symbols/`, `writer/`, `schema.rs`, `source.rs`, `cache.rs`, `paging.rs`, `ast_search.rs`, `test_scope.rs`. **Zero upward edges to `reader/`, `spectrum/`, or `pipeline/`.** |
| `spectrum/` | Read-only Spectrum analysis | `analyze/`, `traversal/` (incl. `test_discovery.rs`), `lint/` evaluators (`#![forbid(unsafe_code)]`) |
| `reader/` | Spectrometer & Assay Bench (`<= 11/15`) | `codemap/` (`CodeMapReader`, `LockedCodeMapSession`, facade impls), `diagnostics.rs`, `governance.rs`, `edit_pulse/`, `eval.rs`, `shields.rs`, `search.rs`, `hints.rs`, `inline_budget.rs`, `env.rs` |

## Local Rules & Invariants

- Depend only on `acdd-core` within the workspace. Never depend on `acdd-state` or `src/`.
- Reuse `acdd_core::{config, errors, file_roles, format, fs, git, markdown, path_policy, platform}` (`INV-SINGLE-OWNER`, `INV-GIT-SINGLE-OWNER`).
- Keep `lint_contract/` and `spectrum/lint/` free of `unsafe` (`#![forbid(unsafe_code)]`).
- Confine `rusqlite` usage strictly inside `store/`, `spectrum/`, and `reader/codemap/` (never `lint_contract/`, `models/`, `semantic/`, `ast/`, `linker/`).
- No Cargo `feature = "lint"` inside `acdd-code`; keep `lang-*`, `all-languages`, and `test-support` feature cells green.
- Confine `rayon` to top-level parallel owners (`PERF-RAYON-CONFINED`); avoid manual `TreeCursor` descent outside `ast/walk.rs` (`PERF-AST-NO-MANUAL-CURSOR-DESCENT`).

## Verification

```bash
cargo check -p acdd-code --no-default-features --features lang-rust
cargo check -p acdd-code --all-features
cargo clippy -p acdd-code --all-targets -- -D warnings
cargo test -p acdd-code
```
