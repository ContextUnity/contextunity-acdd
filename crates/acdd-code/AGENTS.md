# `acdd-code` — Crate Router

Read [root instructions](../../AGENTS.md), [source router](../../src/AGENTS.md), [indexing architecture](../../docs/architecture/indexing.md), [performance](../../docs/architecture/performance.md), [ADR 0007](../../docs/adr/0007-sqlite-code-map-concurrency-and-staged-publication.md), [ADR 0008](../../docs/adr/0008-merkle-commitments-and-compressed-fact-storage.md), and [ADR 0016](../../docs/adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) before editing. Read [language extractors](src/languages/AGENTS.md) before modifying `src/languages/`.

## Optical Crystallography Submodule Ownership Map

The crate follows an acyclic top-level DAG (`13/15` entries in Wave 0, reserving `main.rs` + `cli/` for Wave 3):

| Stage / Zone | Module | Role & Key Ownership Boundaries |
|---|---|---|
| `code_models` | `models/` | Pure domain types & interning (`SymbolNodeId`, tags, `interner.rs`, `details.rs`) |
| `code_semantic` | `semantic/` | Semantic IR & packed fact store (relations, builtins, `typed_facts/`) |
| `code_lint_contract` | `lint_contract/` | Pure lint contracts (`#![forbid(unsafe_code)]`): `BuiltinRuleId`, `EffectiveSettingValue`, rule/selector/settings/allow/positions; zero SQLite or parser deps; optional YAML `version: 1` validated via `SchemaVersionRegistry` |
| `code_syntax_primitives` | `ast/{syntax.rs,walk.rs,scope_analysis.rs}` | Tree-sitter syntax helpers, `walk_in_order_with_ancestors`, and `Box<dyn ScopeVisitor>`-backed `ScopeAnalysis` (zero `languages/` imports) |
| `code_language_contracts` | `languages/types/` | Split declarative vocabulary contracts (`mod.rs`, `context.rs`, `grammar.rs`, `value_position.rs`, `type_syntax.rs`, etc., each `<= 650` prod LOC) |
| `code_ast_helpers` | `ast/{bindings,declarations,fingerprints,mutation,places,relations,string_literal}.rs` | Grammar-driven structural helpers |
| `code_profiles_and_discovery` | `scanner/`, `docs/`, `languages/` (excl. `types/`) | File discovery & role stamping, markdown indexing/doc links, feature-gated `lang-*`/`all-languages` profiles & framework manifests |
| `code_ast_engine` | `ast/{mod,parse,route_includes,search,visitor}` | Single-pass AST extraction & search |
| `code_linker` | `linker/` | Cross-file symbol/bond resolution (language-free universal linker) |
| `code_pipeline` | `pipeline/` | Cold/delta build orchestration (`CodeMapStore`, atomic staging, `effective_file_role_classifier`) |
| `code_store` | `store/` | SQLite Lattice (sole `rusqlite` owner) via `LatticeView`/`LintLattice`/`AnalyzeLattice` (`SqliteLattice` + `InMemoryLattice`), `commitments/`, `facade/`, `reader/`, `symbols/`, `writer/`, `schema.rs`, `source.rs`, `cache.rs`, `paging.rs`, `ast_search.rs`, `test_scope.rs` |
| `code_spectrum` | `spectrum/` | Read-only Spectrum analysis (`analyze/`, `traversal/` incl. `test_discovery.rs`, `lint/{runner/,docs/,arch/,catalog/,design_depth/,hygiene/,syntax/,types/}` evaluators with `#![forbid(unsafe_code)]`; zero `rusqlite` imports) |
| `code_reader` | `reader/` | Spectrometer & Assay Bench (`<= 11/15`): `codemap/` (`CodeMapReader`, `LockedCodeMapSession`, facade impls), `diagnostics.rs`, `governance.rs`, `edit_pulse/`, `eval.rs`, `shields.rs`, `search.rs`, `hints.rs`, `inline_budget.rs`, `env.rs` |

## Local Rules & Invariants

- Depend only on `acdd-core` within the workspace. Never depend on `acdd-state` or `src/`.
- Reuse `acdd_core::{config, errors, file_roles, format, fs, git, markdown, path_policy, platform}` (`INV-SINGLE-OWNER`, `INV-GIT-SINGLE-OWNER`).
- Keep `lint_contract/` and `spectrum/lint/` free of `unsafe` (`#![forbid(unsafe_code)]`).
- Confine `rusqlite` usage strictly inside `store/` and `reader/codemap/` (never `lint_contract/`, `models/`, `semantic/`, `ast/`, `linker/`, or `spectrum/`).
- No Cargo `feature = "lint"` inside `acdd-code`; keep `lang-*`, `all-languages`, and `test-support` feature cells green.
- Confine `rayon` to top-level parallel owners (`PERF-RAYON-CONFINED`); avoid manual `TreeCursor` descent outside `ast/walk.rs` (`PERF-AST-NO-MANUAL-CURSOR-DESCENT`).

## Verification

```bash
cargo check -p acdd-code --no-default-features --features lang-rust
cargo check -p acdd-code --all-features
cargo clippy -p acdd-code --all-targets -- -D warnings
cargo test -p acdd-code
```
