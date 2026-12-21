---
id: LS-014-rust-self-indexing-and-coverage-parity
title: "Rust self-indexing accuracy (macro newtypes, integration test crate roots, primitive builtins) and coverage-reason parity"
spec: contract
status: planned
depends_on:
  - LS-013-cross-repo-indexer-accuracy-and-lint-guards
guidance:
  hitl: pro
owners:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/db/analyze/
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/languages/programming/rust/
  - crates/acdd-index/src/linker/
  - tests/core/
  - tests/languages/
  - tests/linker/
  - tests/receivers/
  - docs/architecture/
  - docs/reference/
  - docs/milestones/LS-014-rust-self-indexing-and-coverage-parity.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-RUST-MACRO-DECLARATION-EXTRACT: Declarative `macro_rules!` newtype and key-enum invocations (`define_ident_newtype!`, `define_oid_newtype!`, and sibling declaration-generating patterns) emit addressable Rust type nodes and standard inherent methods without fabricating unverified links.'
  - 'INV-RUST-INTEGRATION-CRATE-ROOT: Rust integration test binaries (`tests/<bin>.rs` and `crates/*/tests/<bin>.rs`) resolve `crate::` imports relative to their enclosing integration-test crate root rather than `src/lib.rs`, and primitive associated constants (`usize::MAX`, etc.) classify as `language_builtin`.'
  - 'INV-COVERAGE-REASON-SURFACE-PARITY: SQL `resolution_coverage`/`coverage_reasons` labels and `code_map_overview` diagnostic buckets report consistent reason names without silently relabeling `shadowed_binding` into `unresolved_receiver_type`.'
acceptance_criteria:
  - 'AC-1: Macro-generated domain newtypes and key enums (`RunId`, `WorkerId`, `TaskRef`, `RunName`, `NodeId`, `RuleId`, `SessionId`, `ThreadId`, `CommandId`, `ActionId`, `NodeDetailKey`) materialize as addressable Rust nodes so cross-crate imports and `::new`/`as_str` calls resolve without cascading `alias_target_missing`, `no_lexical_candidate`, and `no_verified_method` failures.'
  - 'AC-2: All 69 `missing_indexed_import` unresolved entries in `contextunity-acdd` integration test suites (`tests/mcp/*.rs`, `crates/acdd-state/tests/state_integration/**/*.rs`, `tests/framework_manifests/**/*.rs`) resolve `crate::...` against their owning `tests/<bin>.rs` root, primitive associated constants (`usize::MAX`, etc.) classify as `language_builtin`, and `trait_object_dispatch` `analysis_gap` (570) is explicitly tracked and classified with deterministic diagnostics.'
  - 'AC-3: `resolution_coverage` / `coverage_reasons` SQL queries and `code_map_overview` share one canonical reason-label mapping, reconciling the `shadowed_binding` (8,066 in `commerce`) vs `unresolved_receiver_type` (7,728) discrepancy.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# LS-014: Rust self-indexing accuracy and coverage-reason parity

Addresses the Rust-specific indexer/linker gaps and cross-surface coverage-reason drift uncovered by the 6-repository audit (`contextunity-acdd` was outside `LS-013`'s 5-repo audit scope and currently sits at 82.0% Resolution Health with 22,302 unresolved references). Closes macro-generated newtype/enum visibility, integration-test crate-root `crate::` resolution, Rust primitive associated constant classification, `trait_object_dispatch` accounting, and `shadowed_binding` vs `unresolved_receiver_type` parity between SQL and `code_map_overview`.

## Tasks in this milestone

### task: rust-macro-newtype-and-enum-extraction

```yaml
task_ref: rust-macro-newtype-and-enum-extraction
target: "Extract addressable Rust type declarations and standard inherent methods from declarative `macro_rules!`-generated newtype and string-key enum invocations (`define_ident_newtype!`, `define_oid_newtype!`, `NodeDetailKey`) without fabricating heuristic links"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/languages/programming/rust/
  - crates/acdd-index/src/ast/
  - tests/languages/
invariants:
  - 'INV-RUST-MACRO-DECLARATION-EXTRACT: Declaration-generating Rust `macro_rules!` invocations emit deterministic type and method nodes backed by the macro definition in the same crate.'
acceptance_criteria:
  - 'AC-1: `RunId`, `WorkerId`, `TaskRef`, `RunName`, `NodeId`, `RuleId`, `SessionId`, `ThreadId`, `CommandId`, `ActionId`, and `NodeDetailKey` materialize as addressable Rust nodes with inherent `new`/`as_str` methods, eliminating their cascading `alias_target_missing`, `no_lexical_candidate`, and `no_verified_method` diagnostics.'
status: planned
subtasks:
  - subtask_ref: rust-macro-rules-type-synthesis
    title: "Match local macro_rules! definitions generating struct/enum items and emit addressable Rust nodes at invocation sites"
  - subtask_ref: rust-macro-newtype-regression-tests
    title: "Add table-driven Rust macro newtype/enum extraction and method-resolution regression tests"
```

### task: coverage-reason-overview-and-sql-parity

```yaml
task_ref: coverage-reason-overview-and-sql-parity
target: "Unify `resolution_coverage` / `coverage_reasons` SQL labels and `code_map_overview` diagnostic bucket names so `shadowed_binding` and `unresolved_receiver_type` report identical semantics across both surfaces"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/analyze/
  - tests/core/
  - docs/reference/acdd.md
invariants:
  - 'INV-COVERAGE-REASON-SURFACE-PARITY: Every `UnresolvedReason` variant maps 1:1 between persisted `coverage_reasons.name` and rendered `code_map_overview` diagnostics.'
acceptance_criteria:
  - 'AC-3: SQL queries against `resolution_coverage` + `coverage_reasons` and `code_map_overview` produce identical counts and reason names for `shadowed_binding` and `unresolved_receiver_type`, with regression coverage proving zero silent relabeling.'
status: planned
subtasks:
  - subtask_ref: reconcile-shadowed-binding-overview-mapping
    title: "Align overview diagnostic aggregation with persisted coverage_reasons.name so shadowed_binding is never silently relabeled as unresolved_receiver_type"
  - subtask_ref: coverage-reason-parity-tests-and-docs
    title: "Add SQL-vs-overview parity tests and document canonical coverage_reasons semantics in docs/reference/acdd.md"
```

### task: rust-integration-test-crate-roots-and-builtins

```yaml
task_ref: rust-integration-test-crate-roots-and-builtins
target: "Bind `crate::` resolution inside Rust integration test binaries (`tests/<bin>.rs` and `crates/*/tests/<bin>.rs`) to their owning test crate root, classify primitive associated constants (`usize::MAX`) as `language_builtin`, and surface explicit `trait_object_dispatch` diagnostics"
contract_revision: 1
depends_on:
  - rust-macro-newtype-and-enum-extraction
tags:
  - default
scope:
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/languages/programming/rust/
  - tests/linker/
  - tests/receivers/
  - docs/architecture/indexing.md
invariants:
  - 'INV-RUST-INTEGRATION-CRATE-ROOT: Every Rust integration test binary acts as its own `crate::` resolution root while keeping `src/lib.rs` resolution isolated.'
acceptance_criteria:
  - 'AC-2: All 69 `missing_indexed_import` unresolved entries across `tests/mcp/*.rs`, `crates/acdd-state/tests/state_integration/**/*.rs`, and `tests/framework_manifests/**/*.rs` resolve against their owning `tests/<bin>.rs` crate root; `usize::MAX` and sibling primitive associated constants classify as `language_builtin`; and `trait_object_dispatch` `analysis_gap` entries (570) are explicitly accounted for without false `no_verified_method` noise.'
status: planned
subtasks:
  - subtask_ref: rust-integration-test-crate-root-resolution
    title: "Resolve crate:: paths inside tests/<bin>/ submodules against their enclosing integration-test root file"
  - subtask_ref: rust-primitive-assoc-consts-and-trait-dispatch
    title: "Classify Rust primitive associated constants as language_builtin and verify trait_object_dispatch analysis_gap accounting"
```
