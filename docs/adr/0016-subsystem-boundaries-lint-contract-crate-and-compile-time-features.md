---
title: "ADR 0016: Lint Contract Crate and Five-Crate DAG"
doc_type: adr
status: accepted
date: 2026-12-17
---

# ADR 0016: Lint Contract Crate and Five-Crate DAG

## Status

Accepted. Amends [ADR 0001](0001-crate-dag-and-layer-boundaries.md) (`INV-CORE-LEAF`, `INV-STATE-NO-INDEX`, and their `acdd-rule` blocks). Records the first task of the `AR-010` subsystem-boundaries milestone; later tasks of that milestone extend this ADR with the subsystem registry and the compile-time `lint` feature.

## Context

Lint was a domain inside the leaf `acdd-core` crate: every workspace configuration load parsed `.acdd/lint` into the `Adapter`, the rule-entry position scanner used `unsafe_libyaml` FFI inside the "pure" leaf, and `acdd-core` owned rule, selector, settings, and catalog contracts that no non-lint consumer needs.

## Decision

1. **A fifth library crate, `crates/acdd-lint`.** It depends only on `acdd-core` and `serde`/`serde_json`/`serde_yaml`/`schemars`, forbids `unsafe` code, and is the single owner of lint contracts and configuration: closed lint enums, rule, selector, and `ast_pattern` contracts, rule examples, the allow file, built-in rule declarations and the `settings/` resolver, `.acdd/lint/*.yaml` loading, fenced `acdd-rule` block validation, and a safe Rust position scanner that replaces the `unsafe_libyaml` FFI. `unsafe_libyaml` is no direct dependency of the workspace.
2. **No lint field in the workspace configuration.** `Adapter` carries no lint rules, settings, or allow entries. `acdd_index::scanner::load_workspace` is the single loader: it loads the adapter, loads lint configuration through `acdd_lint::load_architecture`, and folds only the zone definitions into the adapter's index identity (`Adapter::with_index_zones`). `WorkspaceServices` and the CLI context hold the loaded lint configuration and pass it to providers and evaluators as caller data.
3. **Graph fact vocabulary stays in `acdd-core`.** Index producers and lint selectors share it; only lint-specific mirrors are deleted.
4. **Dependency direction.** `acdd-lint -> acdd-core`; `acdd-index -> acdd-core, acdd-lint, acdd-spec`; host `src/` may use `acdd-lint`. `acdd-core` and `acdd-state` never depend on `acdd-lint`; `acdd-state` reaches lint only through `DomainProvider` capabilities. The commitment fence (`tests/commitment_integrity/spec_boundaries.rs`) enforces the allowed set of `acdd-lint` and both prohibitions.
5. **No compatibility re-exports.** Moved lint paths are not re-exported from `acdd-core` or `acdd-spec`, and the `acdd_spec::discovery::load_ws_adapter` alias is deleted in favour of `acdd_core::config::load_checkout_adapter`.

> [!IMPORTANT]
> Invariant: the workspace is five library crates plus the host. `acdd-lint` owns lint contracts and configuration; `acdd-core` stays a leaf without lint.
> - INV-LINT-CONTRACT-CRATE: `crates/acdd-lint` depends only on `acdd-core` and `serde`/`serde_json`/`serde_yaml`/`schemars`, forbids `unsafe` code, and never depends on `acdd-spec`, `acdd-index`, `acdd-state`, `rusqlite`, `tree-sitter`, or `pulldown-cmark`; `acdd-core` and `acdd-state` never depend on it. [`load_architecture`](../../crates/acdd-lint/src/load.rs)

```acdd-rule
id: INV-LINT-CONTRACT-CRATE
invariant: INV-LINT-CONTRACT-CRATE
severity: error
kind: allow_only_dependencies
from:
  zones: [lint]
to:
  zones: [core]
include_tests: true
```

```acdd-rule
id: INV-LINT-CONTRACT-EXTERNALS
invariant: INV-LINT-CONTRACT-CRATE
severity: error
kind: forbid_dependency
from:
  zones: [lint]
to:
  external_symbols: ["acdd_spec", "acdd_index", "acdd_state", "rusqlite", "tree_sitter", "pulldown_cmark", "zstd", "rayon", "hashbrown", "petgraph", "walkdir", "ignore", "clap", "rmcp", "tokio", "libc", "regex", "unsafe_libyaml"]
include_tests: true
```

## Consequences

- Editing a lint rule, setting, or allow entry no longer changes `acdd-core` or the workspace configuration type; only zone definitions shape the index identity.
- The leaf `acdd-core` contains no `unsafe` YAML FFI and fewer directory entries.
- Lint evaluators remain SQL-confined in `crates/acdd-index/src/db/lint/`; moving them is out of scope.
