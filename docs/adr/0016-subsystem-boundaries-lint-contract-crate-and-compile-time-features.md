---
title: "ADR 0016: Lint Contract Crate and Five-Crate DAG"
doc_type: adr
status: accepted
date: 2026-12-17
---

# ADR 0016: Lint Contract Crate and Five-Crate DAG

## Status

Accepted for `v0.9.5`. Amends [ADR 0001](0001-crate-dag-and-layer-boundaries.md) (`INV-CORE-LEAF`, `INV-STATE-NO-INDEX`, and their `acdd-rule` blocks). Superseded for `v0.10` by [ADR 0018](0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) and [ADR 0022](0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md) (`crates/acdd-lint` folds into standalone `crates/acdd-code/src/lint_contract/` with `#![forbid(unsafe_code)]`, retiring the compile-time `feature = "lint"` toggle).

## Context

Lint was a domain inside the leaf `acdd-core` crate: every workspace configuration load parsed `.acdd/lint` into the `Adapter`, the rule-entry position scanner used `unsafe_libyaml` FFI inside the "pure" leaf, and `acdd-core` owned rule, selector, settings, and catalog contracts that no non-lint consumer needs.

## Decision

1. **Unified `lint_contract/` module inside `crates/acdd-code`.** `crates/acdd-code/src/lint_contract/` (formerly the standalone `crates/acdd-lint` crate in `v0.9.5`) forbids `unsafe` code (`#![forbid(unsafe_code)]`), depends only on `acdd-core` and `serde`/`serde_json`/`serde_yaml`/`schemars`, and is the single owner of lint contracts and configuration: closed lint enums, rule, selector, and `ast_pattern` contracts, rule examples, the allow file, built-in rule declarations (`syntax.parse`, `syntax.parse_gap`, design-depth, hygiene, docs, duplicates, dead tails, cycles) and the `settings/` resolver, `.acdd/lint/*.yaml` loading, fenced `acdd-rule` block validation, and a safe Rust position scanner (`unsafe_libyaml` is no direct dependency of the workspace).
2. **No lint field in the workspace configuration.** `Adapter` carries no lint rules, settings, or allow entries. `acdd_code::scanner::load_workspace` loads the adapter, loads lint configuration through `acdd_code::lint_contract::load_architecture`, and folds only the zone definitions into the adapter's index identity (`Adapter::with_index_zones`).
3. **Graph fact vocabulary stays in `acdd-core`.** Index producers, `CodeProviderClient` wire DTOs, and lint selectors share it without lint-specific mirrors.
4. **Dependency direction.** `acdd-code -> acdd-core` (`lint_contract/` -> `acdd-core` only; `spectrum/lint/` -> `store/` lattice traits with `#![forbid(unsafe_code)]`); slim host `acdd` (`src/`) has zero `tree-sitter*` dependencies and reaches `acdd-code` over the typed NDJSON `CodeProviderClient` boundary (`ENGINE_SCHEMA_VERSION = 23`). `acdd-core` and `acdd-state` never depend on `acdd-code`; `acdd-state` reaches code/lint capabilities only through `DomainProvider`.
5. **No compatibility re-exports.** Retired `crates/acdd-lint` and `crates/acdd-index` paths carry zero compatibility re-export shims.

> [!IMPORTANT]
> Invariant: `crates/acdd-code/src/lint_contract/` owns lint contracts and configuration with `#![forbid(unsafe_code)]`; `acdd-core` stays a pure leaf without lint or Tree-sitter.
> - INV-LINT-CONTRACT-CRATE: `crates/acdd-code/src/lint_contract/` depends only on `acdd-core` and `serde`/`serde_json`/`serde_yaml`/`schemars`, forbids `unsafe` code, and never depends on `acdd-state`, `rusqlite`, `tree-sitter`, or `pulldown-cmark`; `acdd-core` and `acdd-state` never depend on `acdd-code`. [`load_architecture`](../../crates/acdd-code/src/lint_contract/load.rs)

```acdd-rule
id: INV-LINT-CONTRACT-CRATE
invariant: INV-LINT-CONTRACT-CRATE
severity: error
kind: allow_only_dependencies
from:
  zones: [lint]
to:
  zones: [core]
forbid_external_symbols: ["acdd_state", "rusqlite", "tree_sitter", "pulldown_cmark", "zstd", "rayon", "hashbrown", "petgraph", "walkdir", "ignore", "clap", "rmcp", "tokio", "libc", "regex", "unsafe_libyaml"]
include_tests: true
```

## Compile-time language feature cells (and retirement of `feature = "lint"`)

1. **Always-on lint inside `acdd-code`.** Extracting `crates/acdd-code` (`[[bin]] acdd-code`) retires the compile-time `feature = "lint"` toggle on `acdd-code`: lint contracts and evaluators are always compiled into `acdd-code`, while slim `acdd` stays tree-sitter-free and delegates via `CodeProviderClient`.
2. **Retained `lang-*` feature cells.** `crates/acdd-code/Cargo.toml` retains per-language `lang-*` features (13 default profiles + `all-languages` for all 21 profiles, plus built-in SQL) so `--no-default-features --features lang-rust` builds a single-language `acdd-code` binary with full lint support.
3. **Compiled capability is index identity.** The writer records `compiled_capability` (compiled language profiles) and integer `ENGINE_SCHEMA_VERSION = 23` in code-map metadata. The strict reader refuses an index with a different capability or schema version, and the writer rebuilds it cold.

## Consequences

- Editing a lint rule, setting, or allow entry does not change `acdd-core` or the workspace configuration type; only zone definitions shape the index identity.
- The leaf `acdd-core` contains no `unsafe` YAML FFI and no lint or parser dependencies; slim `acdd` contains zero `tree-sitter*` dependencies.
- Lint evaluators live in `crates/acdd-code/src/spectrum/lint/` with `#![forbid(unsafe_code)]`, separated from SQLite persistence in `crates/acdd-code/src/store/` behind lattice traits.
- Single-language `acdd-code` builds (`--no-default-features --features lang-rust` and `--all-features`) stay verified in CI and `scripts/check-full-repo.sh`.
