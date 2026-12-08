---
id: design-depth-remediation
title: "Design-Depth Lint Baseline Remediation, Field-Leak Fidelity, and ScopedTempDir Relocation Plan"
doc_type: plan
status: planned
linked_to:
  - LN-002-design-depth-lints-and-seam-deferral
---

# Design-Depth Lint Baseline Remediation, Field-Leak Fidelity, and ScopedTempDir Relocation Plan

This plan tracks the staged burn-down of the 98 baseline entries in [`.acdd/lint/allow.yaml`](../../.acdd/lint/allow.yaml) introduced by `LN-002`, the deferred indexer field-access classification for `arch.design_depth.field_leak`, and the `LN-001` `#[cfg(test)]` `ScopedTempDir` carry-over. Each workstream is scoped so it can be promoted into future milestone specs without big-bang refactors.

## 1. Baseline Inventory (`.acdd/lint/allow.yaml`)

| Rule ID | Baseline Count | Scope / Nature |
| --- | ---: | --- |
| `arch.design_depth.tangle` | 3 | Cross-module or >7-member symbol SCCs (`value_flow/expr.rs`, `value_flow/types.rs`, `semantic_context/context.rs`) |
| `arch.design_depth.wide_directory` | 4 | Directories exceeding 15 source entries (`crates/acdd-core/src`, `crates/acdd-index/src/db`, `crates/acdd-index/src/languages`, `crates/acdd-index/src/linker`) |
| `arch.design_depth.shallow_module` | 91 | Modules with >7 externally called functions and `hidden_fns <= external_fns` across `crates/acdd-core`, `crates/acdd-index`, `crates/acdd-state`, `src/format`, `src/mcp`, `src/state_bridge` |
| **Total** | **98** | Regenerated via `acdd lint --categories all --write-allow` |

## 2. Wave 1: Tangles and Wide Directories (7 entries)

### 2.1 Resolve `arch.design_depth.tangle` (3 SCCs)

1. **`crates/acdd-index/src/languages/rust/value_flow/expr.rs` (`value`)** and **`types.rs` (`type_expr_inner`)**: Break mutual recursion across `expr` / `types` or route through a shared value-flow dispatcher trait/module so each SCC stays single-module and `<= 7` members.
2. **`crates/acdd-index/src/linker/semantic_context/context.rs` (`named_target`)**: Extract pure target-name normalization out of the semantic-context cycle so `named_target` does not participate in a multi-module or oversized SCC.

### 2.2 Group `arch.design_depth.wide_directory` (4 directories)

Group cohesive submodules under domain subdirectories (keeping `mod.rs` facades and `<= 15` direct entries per directory):

- `crates/acdd-core/src`: group pure schema/config/lint/path utilities into cohesive submodules.
- `crates/acdd-index/src/db`: group query/writer/lint/commitment modules under domain directories.
- `crates/acdd-index/src/languages`: group shared extraction infrastructure separately from per-language directories.
- `crates/acdd-index/src/linker`: group resolution, semantic context, and edge-materialization stages.

## 3. Wave 2: Shallow Modules Burn-Down (91 entries)

Target `arch.design_depth.shallow_module` by crate owner, prioritizing high-fanout facades and pass-through helpers:

1. **`crates/acdd-core/src`** (`config/{paths,refs,schema}.rs`, `format.rs`, `fs.rs`, `git.rs`, `lint.rs`, `path_policy.rs`, `response.rs`, `schema.rs`, `subsystems.rs`): Consolidate fragmented helper functions behind cohesive domain types or `pub(crate)` entrypoints.
2. **`crates/acdd-index/src`** (`ast/`, `db/`, `docs*.rs`, `languages/`, `linker/`, `pipeline/`, `scanner/`): Internalize single-caller helpers (`pub(super)` / `pub(crate)`) and merge thin pass-through wrappers into their owning stage.
3. **`crates/acdd-state/src`** (`context/`, `git_ops/`, `runner/`, `store/`, `usecases/`, `workflow/`): Narrow cross-module surfaces to usecase/port entrypoints.
4. **`src/`** (`format/core.rs`, `mcp/{response.rs,server/types.rs,tools/code_tools.rs,tools/inputs.rs}`, `state_bridge/{common.rs,services.rs,code_domain/common.rs}`): Keep adapter/formatter surfaces behind single facade modules rather than exporting granular helpers.

After each crate batch lands, regenerate `.acdd/lint/allow.yaml` with `acdd lint --categories all --write-allow` to ratchet the baseline downward.

## 4. Wave 3: Deferred `arch.design_depth.field_leak` Indexer Fidelity

Currently [`collect_design_depth_violations`](../../crates/acdd-index/src/db/lint/design_depth/mod.rs) evaluates `arch.design_depth.field_leak` over indexed `mutates` edges. Because language extractors currently emit coarse `references` edges for most field accesses without classifying writes, mutable borrows, indexing, or mutating method calls, full `field_leak` coverage requires indexer fidelity work:

1. **Language extractors (`crates/acdd-index/src/languages/`)**: Classify field-access sites into read vs write, mutable borrow, index mutation, and mutating method-call kinds when emitting `mutates` facts.
2. **Linker (`crates/acdd-index/src/linker/`)**: Propagate field-write/borrow classification onto resolved cross-type `mutates` edges.
3. **Audit & baseline**: Enable full `field_leak` evaluation on the enriched graph, remediate unintended cross-type field mutations, and baseline any intentional public-struct exceptions via `.acdd/lint/allow.yaml` or `field_leak_guarded_types`.

## 5. Wave 4: `LN-001` `ScopedTempDir` `#[cfg(test)]` Carry-Over

About 15 `#[cfg(test)]` modules under `crates/**/src` still construct temporary directories directly via [`ScopedTempDir`](../../crates/acdd-core/src/fs.rs) (`crates/acdd-core/src/{config/linked.rs,config/loader.rs,config/schema.rs,lock.rs,sys.rs}`, `crates/acdd-index/src/{db/commitments/tests.rs,db/reader/open.rs,db/symbols/mod.rs,db/writer/cache/tests.rs,db/writer/payload_store.rs,docs_check.rs,languages/dependency_registry/tests.rs,pipeline/tests.rs,scanner/mod.rs}`, `crates/acdd-state/src/{runner/command.rs,store/sqlite/notify.rs}`), alongside canonical owners in `crates/acdd-core/src/{fs.rs,git.rs}` and `crates/acdd-state/src/{harness.rs,git_ops/,usecases/queries.rs}`.

1. Relocate those `#[cfg(test)]` filesystem tests into canonical integration test binaries under `tests/` (reusing `RunHarness` and `tests/AGENTS.md` fixtures) or behind public seams.
2. Extend `ARCH-TEMPDIR-SINGLE-OWNER` in `.acdd/lint/` to forbid `ScopedTempDir` in non-owner `crates/**/src` modules.
