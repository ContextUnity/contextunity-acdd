---
id: LS-014-rust-self-indexing-and-coverage-parity
title: "Rust self-indexing accuracy (macro projection, #[path] test crate roots, builtins, closures) and canonical coverage-reason parity"
spec: contract
status: planned
depends_on: []
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/config/
  - crates/acdd-core/src/contracts/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/db/analyze/
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/languages/import_context.rs
  - crates/acdd-index/src/languages/programming/rust/
  - crates/acdd-index/src/linker/
  - src/format/discovery/
  - tests/commitment_integrity/
  - tests/core/
  - tests/languages/
  - tests/linker/
  - tests/mcp/
  - tests/query_context/
  - tests/receivers/
  - docs/architecture/
  - docs/reference/
  - docs/milestones/LS-014-rust-self-indexing-and-coverage-parity.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-SINGLE-OWNER: Extend the existing declarative macro projector (`languages/programming/rust/macros/`), keep one canonical `UnresolvedReason` label table in `crates/acdd-core/src/contracts/facts.rs`, and never fabricate unverified heuristic links.'
  - 'INV-RUST-INTEGRATION-CRATE-ROOT: Rust integration test binaries (`tests/<bin>.rs`, `crates/*/tests/<bin>.rs`), `#[path = "..."] mod ...;` declarations, and `#[cfg(test)]` `use super::*` resolve against their owning crate/module root while isolating `src/lib.rs`.'
  - 'INV-COVERAGE-REASON-SURFACE-PARITY: Every `UnresolvedReason` variant maps 1:1 from linker emission through persisted `coverage_reasons.name` to `code_map_overview`, with primary and linked workspace diagnostics kept separate.'
acceptance_criteria:
  - 'AC-1: Extending the existing `project_cross_module_macros` projector handles multi-arm/recursive/nested `macro_rules!` (`define_ident_newtype!`, `define_oid_newtype!`, `impl_validated_str_newtype!`, `closed_wire_enum!`, `closed_lint_enum!`, `tool_ids!`, `std::thread_local!`) across crates, achieving `0` `macro_expansion_not_analyzed` for declarative macros while explicitly fencing proc/cfg-ambiguous macros.'
  - 'AC-2: `#[path = "..."] mod ...;` declarations, integration-test `crate::` roots, `#[cfg(test)]` `use super::*` through `pub use` re-exports, primitive associated constants (`usize::MAX`, `u64::MAX`, `u32::MAX`, `i64::MAX`), `impl WorkspaceTrait for Primitive` (`binary.rs`), and prelude `Type::from` resolve cleanly; and closed `trait_object_dispatch` emits deterministic `possible_calls` edges (ADR 0010) while preserving already-resolved sites.'
  - 'AC-3: `UnresolvedReason` adds canonical `UnresolvedReceiverType` and `DynamicCallback` variants (append-only IDs, bumped `schema_version`), linker emits them directly instead of falling back to `ShadowedBinding`, `diagnostics.rs` removes `.contains(''.'')` text relabeling across all 4 reason substitutions (`ShadowedBinding`, `ExternalImportCall`, `ambiguous`), one label table in `acdd-core` serves SQL and `overview`, and `overview` separates primary vs linked workspace counts.'
  - 'AC-4: Language-agnostic receiver inference resolves closure parameters, iterator items, `with ... as` bindings, union receivers, and intermediate call chains (`s.trim().is_empty()`, `workspace.root().join()`), removing false `dynamic_callee` labels.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# LS-014: Rust self-indexing accuracy and canonical coverage-reason parity

Independent of `LS-013` (`depends_on: []` — improves ACDD's own `dead_tails` and `perf.no_io_in_loop` precision immediately). Snapshot counts from the 6-repo audit (`~22,302` unresolved, `69` `missing_indexed_import`, `570` `trait_object_dispatch`, `9,110` `shadowed_binding`) are historical context; acceptance criteria are behavioral.

## Tasks in this milestone

### task: rust-macro-projection-expansion

```yaml
task_ref: rust-macro-projection-expansion
target: "Extend the existing `project_cross_module_macros` projector to handle multi-arm, recursive, and nested declarative `macro_rules!` invocations (`define_ident_newtype!`, `define_oid_newtype!`, `impl_validated_str_newtype!`, `closed_wire_enum!`, `closed_lint_enum!`, `tool_ids!`, `std::thread_local!`) across crates without fabricating links for proc or cfg-ambiguous macros"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/languages/programming/rust/macros/
  - crates/acdd-index/src/linker/rust/macro_lookup.rs
  - crates/acdd-index/src/linker/rust/resolution.rs
  - tests/languages/
invariants:
  - 'INV-SINGLE-OWNER: Extend the existing declarative macro projector in `languages/programming/rust/macros/` instead of adding a parallel macro synthesizer.'
acceptance_criteria:
  - 'AC-1: Declarative macro-generated newtypes, enums, tool-id tables, and `thread_local!` bindings materialize as addressable Rust nodes across crates (`0` `macro_expansion_not_analyzed` for declarative macros), with explicit negative boundaries for proc macros and cfg-ambiguous expansions.'
status: planned
subtasks:
  - subtask_ref: expand-cross-module-macro-projector
    title: "Support multi-arm/recursive/nested macro_rules! patterns (newtypes, validated str, closed enums, tool_ids, thread_local) across crates"
  - subtask_ref: rust-macro-projection-tests
    title: "Add cross-crate macro projection and proc/cfg-ambiguous negative-boundary regression tests"
```

### task: rust-test-crate-roots-path-attr-and-builtins

```yaml
task_ref: rust-test-crate-roots-path-attr-and-builtins
target: "Resolve Rust `#[path = \"...\"] mod ...;` declarations, integration-test `crate::` roots, `#[cfg(test)]` `use super::*` via `pub use` re-exports, primitive associated constants (`usize::MAX`, etc.), `impl WorkspaceTrait for Primitive`, prelude `Type::from`, and closed `trait_object_dispatch` `possible_calls` edges"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/linker/rust/forwarding/
  - crates/acdd-index/src/linker/rust/linker_impl/
  - crates/acdd-index/src/linker/rust/profile_linker/
  - crates/acdd-index/src/linker/rust/trait_object_calls.rs
  - crates/acdd-index/src/linker/rust/value_flow/
  - crates/acdd-index/src/languages/import_context.rs
  - crates/acdd-index/src/languages/programming/rust/items.rs
  - tests/linker/method_semantics/
  - tests/receivers/rust/
  - docs/architecture/indexing.md
invariants:
  - 'INV-RUST-INTEGRATION-CRATE-ROOT: Every integration test binary, `#[path]` module, and `#[cfg(test)]` submodule resolves relative to its owning crate/module root without polluting `src/lib.rs`.'
acceptance_criteria:
  - 'AC-2: Integration-test `crate::` imports, `#[path = "..."] mod ...;` modules (clearing cascading test unresolved entries in `tests/core.rs`/`tests/mcp.rs`), `#[cfg(test)]` `use super::*` through `pub use`, primitive assoc consts, `impl Trait for Primitive`, and prelude `Type::from` resolve cleanly; closed `trait_object_dispatch` emits deterministic `possible_calls` edges (ADR 0010).'
status: planned
subtasks:
  - subtask_ref: path-attr-test-roots-and-cfg-test-reexports
    title: "Resolve #[path = '...'] mod declarations, integration-test crate:: roots, and #[cfg(test)] pub use re-exports"
  - subtask_ref: primitive-builtins-and-trait-object-possible-calls
    title: "Classify primitive assoc consts, impl Trait for Primitive, prelude Type::from, and emit possible_calls for closed trait_object_dispatch"
```

### task: coverage-reason-canonical-parity

```yaml
task_ref: coverage-reason-canonical-parity
target: "Add append-only `UnresolvedReason::{UnresolvedReceiverType, DynamicCallback}` variants in `acdd-core`, emit them directly from the linker instead of `ShadowedBinding`, eliminate all 4 text relabelings in `diagnostics.rs`, share one label table between SQL and `overview`, and separate primary vs linked workspace counts in `overview`"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-index/src/linker/resolution/value_flow_phase/dispatch.rs
  - crates/acdd-index/src/db/reader/diagnostics.rs
  - crates/acdd-index/src/db/reader/search.rs
  - src/format/discovery/overview.rs
  - tests/commitment_integrity/disk_index.rs
  - tests/core/
  - docs/reference/acdd.md
invariants:
  - 'INV-COVERAGE-REASON-SURFACE-PARITY: Every `UnresolvedReason` variant maps 1:1 from linker emission through `coverage_reasons.name` to rendered `overview` buckets, keeping primary and linked workspace counts separate.'
acceptance_criteria:
  - 'AC-3: `UnresolvedReceiverType` and `DynamicCallback` persist directly with bumped `schema_version`; `.contains(''.'')` heuristic relabeling is removed for all 4 substitutions (`ShadowedBinding`, `ExternalImportCall`, `ambiguous`); SQL and `code_map_overview` report identical counts and labels; and `overview` displays primary vs linked workspace counts separately.'
status: planned
subtasks:
  - subtask_ref: canonical-unresolved-reason-variants-and-emission
    title: "Add UnresolvedReceiverType and DynamicCallback to UnresolvedReason (append-only, schema bump) and emit directly from linker"
  - subtask_ref: remove-diagnostics-relabeling-and-split-overview
    title: "Remove diagnostics.rs text relabeling, share one acdd-core label table, and separate primary vs linked counts in overview"
```

### task: closure-iterator-and-chain-receiver-inference

```yaml
task_ref: closure-iterator-and-chain-receiver-inference
target: "Infer types for closure parameters, iterator items, `with ... as` bindings, union receivers, and intermediate call chains (`s.trim().is_empty()`, `workspace.root().join()`) language-agnostically, removing false `dynamic_callee` diagnostics"
contract_revision: 1
depends_on:
  - rust-test-crate-roots-path-attr-and-builtins
  - coverage-reason-canonical-parity
tags:
  - default
scope:
  - crates/acdd-index/src/linker/resolution/value_flow_phase/
  - tests/receivers/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Closure/iterator/chain receiver inference runs on language-agnostic value-flow facts without hardcoded language branches.'
acceptance_criteria:
  - 'AC-4: Closure parameters, iterator elements, `with ... as` targets, union receivers, and chained calls (`s.trim().is_empty()`, `workspace.root().join()`) resolve deterministically without false `dynamic_callee` or `shadowed_binding` fallbacks.'
status: planned
subtasks:
  - subtask_ref: closure-and-iterator-item-type-inference
    title: "Propagate expected parameter and item types into closures, iterators, and with-as bindings"
  - subtask_ref: union-receiver-and-chain-resolution
    title: "Resolve union receivers and intermediate method-chain types with regression matrix in tests/receivers/"
```
