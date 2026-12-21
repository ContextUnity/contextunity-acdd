---
id: PF-007-worktree-delta-overlays-build-diet-and-throughput
title: "Worktree delta overlays, cross-worktree conflict slice, node details diet, build throughput, and ExtractionCache retirement"
spec: contract
status: planned
depends_on: []
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/semantic/types/
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/typed_facts/
  - src/cli/
  - src/format/
  - src/mcp/
  - src/state_bridge/
  - tests/acdd/
  - tests/commitment_integrity/
  - tests/core/
  - tests/incremental/
  - tests/languages/
  - tests/mcp/
  - tests/query_context/
  - docs/architecture/
  - docs/reference/
  - docs/adr/
  - docs/milestones/PF-007-worktree-delta-overlays-build-diet-and-throughput.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-NODE-DETAILS-BOUNDED: Persisted `nodes.details` holds strictly a compact query/UI projection (compact signature/type display text, terminal-callee pre-filtered `decorated_registrations`, bounded multiline decorators, and precomputed lightweight flags); transient linker arrays (`call_sites`, `bindings`, `rebindings`, `assignment_events`) and verbose `TypeExpr` AST JSON stay in binary `local_facts` (with `load_call_site_facts` lint consumers migrated cleanly), and unexported `anonymous@` closures fold into their enclosing named callable.'
  - 'INV-PERF-DETERMINISTIC-MERKLE-SEALING: Build throughput optimizations in `value_flow` and `persist_graph` preserve bit-for-bit deterministic `output_root` Merkle commitments and graph equivalence.'
  - 'INV-LINT-CACHE-SUPERSET-SLICING: Generation-keyed `LintReportCache` serves narrower `--rule`, `TARGET`, and category-subset queries in memory from a cached full workspace report without overwriting or invalidating the superset cache slot, preserving exact pagination and allow-baseline semantics.'
  - 'INV-SQLITE-SELF-DESCRIBING-DIAGNOSTICS: Persisted `resolution_coverage.reason_id` codes are backed by a canonical `coverage_reasons(reason_id, name)` lookup table populated from `UnresolvedReason::ALL`, and build timing reports explicitly distinguish wall-clock stage duration from summed worker-thread CPU time.'
  - 'INV-SINGLE-WORKTREE-DELTA-MODEL: Each active Git worktree stores only its changed-file frontier and tombstones in `<primary>/.acdd/overlays/<worktree>.sqlite` anchored to `base_tree_oid`; no duplicate full `code-map.sqlite` copies per worktree and no separate global `ExtractionCache` disk mirror remain once cutover completes.'
  - 'INV-CROSS-WORKTREE-SLICE-READONLY: Cross-worktree symbol/caller overlap and conflict slices read primary `code-map.sqlite` + active `.acdd/overlays/*.sqlite` strictly read-only without mutating any worktree.'
  - 'INV-OVERLAY-TRANSITIVE-PARITY: Resolving queries and lint against `base ∪ overlay − tombstones` preserves transitive relink semantics (ADR 0009) and matches a cold build of the same worktree tree.'
  - 'INV-SCORE-AXIS-TRUTHFULNESS: `PERF-*` and `TEST-*` rules never distort `boundary_doc_alignment`; weights sum strictly to `1.00` (`modularity_cohesion: 0.15`, `api_encapsulation: 0.15`, `duplication_dead_weight: 0.20`, `agent_integrity_error_hygiene: 0.20`, `test_signal_isolation: 0.10`, `boundary_doc_alignment: 0.10`, `performance: 0.10`); uncategorized custom rules go to an explicit non-doc catch-all.'
  - 'INV-LINKED-FACTS-PARITY: Reusing linked-workspace `local_facts` produces identical graph nodes, edges, and commitments as cold extraction and fails closed to extraction when missing or stale.'
acceptance_criteria:
  - 'AC-1: `nodes.details` evicts transient linker arrays (`call_sites`, `bindings`, `rebindings`, `assignment_events`) into binary `local_facts` with `load_call_site_facts` lint consumers migrated seamlessly, pre-filters `decorated_registrations` by exact terminal callee/attribute matching, replaces duplicated verbose `TypeExpr` AST JSON trees with compact display strings, bounds multiline decorator payloads (`@pytest.mark.parametrize`) while preserving decorator identities/markers, and folds unexported `anonymous@` closures and local config-object literal keys into enclosing named callables — measurably cutting `nodes.details` by >60% and reducing `persist_files_ms` / `seal_fts_ms` with zero lint or resolution regressions.'
  - 'AC-2: Linker `value_flow`, `persist_graph`, delta integrity verification (missing `.verified.json` sidecar), and `typescript/metadata.rs` `compile_cached` lookups are profiled and optimized without semantic regressions, and `LintReportCache` caches the full 6-category workspace report per generation while serving `--rule`, `TARGET`, and category-subset slices in memory without single-slot overwrite/re-evaluation, verified with `--release` timing deltas and full determinism/commitment-integrity tests.'
  - 'AC-3: `acdd delta` inside any linked worktree writes only the changed/deleted file frontier and tombstones into `<primary>/.acdd/overlays/<worktree>.sqlite` anchored to `base_tree_oid`, with stale overlays pruned automatically when worktrees are removed.'
  - 'AC-4: A cross-worktree slice query (`acdd analyze --mode worktree_diff` / MCP) reports touched symbols, impacted callers, and overlapping edits across all active worktrees from `<primary>/.acdd/overlays/*.sqlite` (reusable by `UX-007` Architecture Map).'
  - 'AC-5: Legacy per-worktree full `code-map.sqlite` duplication, the separate `~/.cache/contextunity-acdd/extractions` `ExtractionCache`, and duplicate in-memory overlay paths are retired cleanly with zero dead shims (`INV-NO-DEAD-CODE-SHIMS`), while cold/delta query and lint results match full-build parity tests.'
  - 'AC-6: `classify_rule` maps `PERF-` -> `Performance`, `TEST-` -> `TestSignalIsolation`, `ARCH-`/`docs.` -> `BoundaryDocAlignment`, and unknown rules to an explicit non-doc catch-all; the 4 `ARCH-L2-HOTPATH-*` rules in `docs/architecture/indexing.md` move to `PERF-L2-HOTPATH-*`; CLI/MCP formatting, parity tests, and reference docs are updated.'
  - 'AC-7: Cold builds reuse compatible pre-indexed linked-workspace `local_facts` when index identity and content hashes match, cutting linked re-extraction without losing commitment parity.'
  - 'AC-8: `code-map.sqlite` persists a `coverage_reasons(reason_id, name)` lookup table populated from `UnresolvedReason::ALL` (surfaced in SQL schema hints for `acdd query sql`), and `acdd build --format json` reports explicit wall-clock extraction duration alongside summed worker-thread CPU time.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# PF-007: Worktree delta overlays, build diet, throughput, and ExtractionCache retirement

Unifies storage/build-diet improvements, multi-slice lint report caching, SQLite/timing observability, linked-workspace fact reuse, and a single canonical worktree delta model:
1. Shrink `nodes.details` (~65%+) and `nodes` row bloat based on the 5-repo SQLite audit: evict transient linker arrays (`call_sites` 26–35%, `bindings`/`rebindings`/`assignment_events` ~6%) into binary `local_facts` (migrating `load_call_site_facts` lint consumers), pre-filter `decorated_registrations` (9–15%) by terminal callee, replace verbose `TypeExpr` AST JSON trees (~17.5%) with compact display text, bound oversized multiline decorators (`@pytest.mark.parametrize`, ~1.1%), and fold unexported `anonymous@` closures and local config-literal keys into enclosing named callables.
2. Optimize linker `value_flow`, SQLite `persist_graph`, missing `.verified.json` delta integrity checks, and remaining `typescript/metadata.rs` `compile_cached` lookups under deterministic Merkle sealing, while upgrading `LintReportCache` to cache the full 6-category workspace report per generation and serve `--rule`/`TARGET`/category-subset slices in memory without single-slot cache overwrite.
3. Add a `coverage_reasons(reason_id, name)` lookup table for `acdd query sql` and clarify wall-clock vs thread-CPU extraction timing in build reports, separate `PERF-*`/`TEST-*` rules onto a dedicated 7th `performance` score axis, and hydrate compatible linked-workspace `local_facts` on cold builds.
4. Replace three overlapping worktree mechanisms (per-worktree full `code-map.sqlite`, global `ExtractionCache`, and ad-hoc in-memory `edit_pulse` overlays) with one canonical `<primary>/.acdd/overlays/<worktree>.sqlite` store, enabling cross-worktree conflict slices and retiring `ExtractionCache` cleanly without throwaway eviction work.

## Tasks in this milestone

### task: node-details-decorator-diet

```yaml
task_ref: node-details-decorator-diet
target: "Evict transient linker payloads (`call_sites`, `bindings`/`rebindings`/`assignment_events`, verbose `TypeExpr` AST JSON) from `nodes.details` into binary `local_facts`, pre-filter `decorated_registrations` by terminal callee, bound multiline decorator payloads, and fold unexported `anonymous@` closures into enclosing named callables"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/semantic/types/
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/symbols/search/
  - crates/acdd-index/src/db/lint/types.rs
  - crates/acdd-index/src/db/lint/types/
  - crates/acdd-index/src/db/lint/registry.rs
  - crates/acdd-index/src/db/lint/arch/edges.rs
  - crates/acdd-index/src/db/lint/design_depth/universal.rs
  - crates/acdd-index/src/db/lint/hygiene/error_handling.rs
  - tests/core/
  - tests/languages/profiles/type_reference_facts.rs
  - docs/architecture/performance.md
invariants:
  - 'INV-NODE-DETAILS-BOUNDED: `nodes.details` stores strictly a compact query/UI projection while `local_facts` serves linker and lint call-site/type-AST consumers with zero semantic regressions.'
acceptance_criteria:
  - 'AC-1: `call_sites` (26–35%), `bindings`/`rebindings`/`assignment_events` (~6%), and verbose `TypeExpr` AST JSON (~17.5%) are omitted from persisted `nodes.details` (with `load_call_site_facts` lint consumers migrated to compact `local_facts` reads); `decorated_registrations` (9–15%) require exact terminal callee/attribute matching before recording; large multiline decorators (`@pytest.mark.parametrize(...)`, ~1.1%) are bounded while preserving callee/marker identity; and unexported `anonymous@` closures and local config-literal keys fold into their enclosing named callable.'
status: planned
subtasks:
  - subtask_ref: evict-transient-linker-blobs-and-migrate-lint-readers
    title: "Omit call_sites, bindings/rebindings/assignment_events, and verbose TypeExpr AST JSON from persisted nodes.details and migrate load_call_site_facts lint consumers to local_facts"
  - subtask_ref: prefilter-decorated-registrations-and-bound-decorators
    title: "Require exact terminal callee/attribute matching for decorated_registrations and bound raw multiline decorator argument payloads"
  - subtask_ref: fold-anonymous-closures-and-footprint-verification
    title: "Fold unexported anonymous@ closures and local config-object keys into enclosing named callables and add SQLite footprint/parity contract tests"
```

### task: value-flow-and-persist-hotpath

```yaml
task_ref: value-flow-and-persist-hotpath
target: "Optimize linker value_flow, SQLite persist_graph, missing .verified.json delta verification, and remaining per-node compile_cached metadata lookups, and upgrade LintReportCache for multi-slice in-memory filtering over cached full workspace reports"
contract_revision: 1
depends_on:
  - node-details-decorator-diet
tags:
  - default
scope:
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/programming/typescript/
  - crates/acdd-index/src/db/cache.rs
  - crates/acdd-index/src/db/facade/codemap.rs
  - crates/acdd-index/src/db/analyze/mod.rs
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/lint/mod.rs
  - crates/acdd-index/src/pipeline/
  - tests/core/
  - docs/architecture/performance.md
invariants:
  - 'INV-PERF-DETERMINISTIC-MERKLE-SEALING: Optimized linking and persistence produce identical graph edges, coverage rows, and Merkle `output_root`.'
  - 'INV-LINT-CACHE-SUPERSET-SLICING: Narrower `--rule`, `TARGET`, and category-subset lint queries filter an existing cached full workspace report in memory without overwriting the superset cache slot.'
acceptance_criteria:
  - 'AC-2: Linker `value_flow`, `persist_graph`, delta integrity verification (missing `.verified.json` sidecar), and `typescript/metadata.rs` `compile_cached` lookups are profiled and optimized without semantic regressions, and `LintReportCache` serves `acdd score` plus `--rule`/`TARGET`/category-subset slices from one generation-keyed full report in milliseconds without single-slot thrashing.'
status: planned
subtasks:
  - subtask_ref: value-flow-hotpath-tuning
    title: "Eliminate redundant allocations and lookups in linker value_flow and typescript/metadata.rs"
  - subtask_ref: persist-graph-and-sidecar-batching
    title: "Optimize coverage/edge persistence batching and .verified.json sidecar preservation under Merkle determinism"
  - subtask_ref: multi-slice-lint-report-generation-cache
    title: "Cache full 6-category workspace LintReport keyed by index_generation + lint_digest for acdd score and serve --rule/TARGET/category-subset slices in memory without single-slot cache overwrite"
```

### task: sqlite-coverage-reasons-and-timing-clarity

```yaml
task_ref: sqlite-coverage-reasons-and-timing-clarity
target: "Add a canonical `coverage_reasons(reason_id, name)` SQLite lookup table populated from `UnresolvedReason::ALL` for `acdd query sql` and clarify wall-clock vs worker-thread CPU extraction timing in build reports"
contract_revision: 1
depends_on:
  - value-flow-and-persist-hotpath
tags:
  - default
scope:
  - crates/acdd-index/src/db/schema.rs
  - crates/acdd-index/src/db/writer/dictionary.rs
  - crates/acdd-index/src/db/reader/diagnostics.rs
  - crates/acdd-index/src/pipeline/cold.rs
  - tests/core/
  - tests/commitment_integrity/disk_index.rs
  - docs/reference/cli.md
invariants:
  - 'INV-SQLITE-SELF-DESCRIBING-DIAGNOSTICS: `coverage_reasons` stays 1:1 with `UnresolvedReason::ALL`, and build JSON distinguishes wall-clock extraction duration from summed worker-thread CPU time.'
acceptance_criteria:
  - 'AC-8: `code-map.sqlite` populates `coverage_reasons(reason_id, name)` on every build so `acdd query sql` can join `resolution_coverage.reason_id` without hardcoded `0..13` magic numbers (reflected in SQL schema hints), and `acdd build --format json` reports explicit wall-clock stage duration alongside summed thread-CPU extraction time.'
status: planned
subtasks:
  - subtask_ref: coverage-reasons-lookup-table
    title: "Create and populate coverage_reasons(reason_id, name) from UnresolvedReason::ALL and update SQL schema hints"
  - subtask_ref: build-timing-wall-vs-cpu-clarity
    title: "Report explicit wall-clock extraction time alongside summed worker-thread CPU time in cold build JSON and CLI docs"
```

### task: primary-worktree-overlay-store

```yaml
task_ref: primary-worktree-overlay-store
target: "Persist per-worktree changed-file frontiers and tombstones in <primary>/.acdd/overlays/<worktree>.sqlite anchored to base_tree_oid with transitive relink parity and automatic pruning of deleted worktrees"
contract_revision: 1
depends_on:
  - linked-workspace-local-facts-reuse
tags:
  - default
scope:
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/linker/
  - src/state_bridge/
  - src/mcp/server/worktree.rs
  - src/mcp/server/admission.rs
  - tests/incremental/
  - tests/mcp/cache_isolation.rs
  - docs/architecture/indexing.md
  - docs/adr/
invariants:
  - 'INV-OVERLAY-TRANSITIVE-PARITY: Overlay extraction + transitive relink produces graph edges and symbols identical to a cold build of the worktree.'
acceptance_criteria:
  - 'AC-3: `acdd delta` in a linked worktree updates `<primary>/.acdd/overlays/<worktree>.sqlite` without creating a full per-worktree `code-map.sqlite`; removing a worktree prunes its overlay cleanly.'
status: planned
subtasks:
  - subtask_ref: overlay-schema-and-writer
    title: "Add overlay SQLite schema, base_tree_oid anchor, tombstones, and transitive relink writer"
  - subtask_ref: overlay-reader-and-parity-tests
    title: "Wire base + overlay read-only composition and cold-build parity contract tests"
```

### task: cross-worktree-conflict-slice

```yaml
task_ref: cross-worktree-conflict-slice
target: "Expose read-only cross-worktree symbol/caller overlap and conflict slice over <primary>/.acdd/overlays/*.sqlite on CLI and MCP"
contract_revision: 1
depends_on:
  - primary-worktree-overlay-store
tags:
  - default
scope:
  - crates/acdd-index/src/db/analyze/
  - src/cli/
  - src/format/analyze.rs
  - src/mcp/
  - tests/mcp/
  - docs/reference/cli.md
  - docs/reference/mcp-tools.md
invariants:
  - 'INV-CROSS-WORKTREE-SLICE-READONLY: Cross-worktree inspection is strictly read-only and confined to active Git worktrees.'
acceptance_criteria:
  - 'AC-4: Cross-worktree slice reports modified symbols, impacted callers, and overlapping scopes across all active worktrees in one read-only query.'
status: planned
subtasks:
  - subtask_ref: cross-worktree-slice-query
    title: "Implement read-only cross-worktree symbol/caller overlap query over active overlays"
  - subtask_ref: slice-cli-mcp-tests
    title: "Expose slice on CLI/MCP and add multi-worktree overlap contract tests"
```

### task: retire-extraction-cache-and-legacy-overlays

```yaml
task_ref: retire-extraction-cache-and-legacy-overlays
target: "Retire ExtractionCache, per-worktree full code-map.sqlite duplication, and duplicate in-memory overlay paths once primary-overlay cutover is verified"
contract_revision: 1
depends_on:
  - cross-worktree-conflict-slice
tags:
  - default
scope:
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/db/lint/edit_pulse/
  - src/state_bridge/
  - src/mcp/server/worktree.rs
  - tests/core/
  - tests/incremental/
  - docs/architecture/indexing.md
  - docs/architecture/performance.md
  - CHANGELOG.md
invariants:
  - 'INV-SINGLE-WORKTREE-DELTA-MODEL: Zero ExtractionCache disk mirror or duplicate worktree full-DB code paths remain.'
acceptance_criteria:
  - 'AC-5: `ExtractionCache` and legacy per-worktree full-DB / duplicate overlay shims are deleted cleanly with full test and lint parity.'
status: planned
subtasks:
  - subtask_ref: delete-extraction-cache
    title: "Remove ExtractionCache and route edit_pulse / delta reads through the canonical overlay reader"
  - subtask_ref: parity-and-docs-cleanup
    title: "Verify full workspace parity and update performance/indexing docs and CHANGELOG"
```

### task: score-axis-perf-classification

```yaml
task_ref: score-axis-perf-classification
target: "Add dedicated 7th `performance` axis (`weight: 0.10`) in `crates/acdd-index/src/db/analyze/score.rs`, route `PERF-` generically to `performance` and `TEST-` generically to `test_signal_isolation`, keep `boundary_doc_alignment` (`weight: 0.10`) strictly for `ARCH-*`/`docs.*`, and re-prefix the 4 `ARCH-L2-HOTPATH-*` rules in `docs/architecture/indexing.md` to `PERF-L2-HOTPATH-*`"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/db/analyze/
  - src/format/analyze.rs
  - docs/architecture/indexing.md
  - tests/acdd/
  - tests/mcp/
  - tests/query_context/diagnostics_and_source/analyze_modes.rs
  - docs/reference/cli.md
  - docs/reference/mcp-tools.md
  - docs/reference/mcp-markdown-contracts.md
invariants:
  - 'INV-SCORE-AXIS-TRUTHFULNESS: `PERF-*` and `TEST-*` rules never distort `boundary_doc_alignment`; weights sum strictly to `1.00` (`modularity_cohesion: 0.15`, `api_encapsulation: 0.15`, `duplication_dead_weight: 0.20`, `agent_integrity_error_hygiene: 0.20`, `test_signal_isolation: 0.10`, `boundary_doc_alignment: 0.10`, `performance: 0.10`); uncategorized custom rules go to an explicit non-doc catch-all.'
acceptance_criteria:
  - 'AC-6: `classify_rule` maps `PERF-` -> `Performance`, `TEST-` -> `TestSignalIsolation`, `ARCH-`/`docs.` -> `BoundaryDocAlignment`, and unknown rules to an explicit non-doc catch-all; the 4 `ARCH-L2-HOTPATH-*` rules in `docs/architecture/indexing.md` move to `PERF-L2-HOTPATH-*`; CLI/MCP formatting, parity tests, and reference docs are updated.'
status: planned
subtasks:
  - subtask_ref: split-perf-score-axis
    title: "Add 7th `performance` axis (0.10), route `PERF-` and `TEST-` generically, and isolate unknown custom rules from `boundary_doc_alignment`"
  - subtask_ref: re-prefix-hotpath-rules
    title: "Move `ARCH-L2-HOTPATH-*` rules in `docs/architecture/indexing.md` to `PERF-L2-HOTPATH-*` with zero leftover references"
  - subtask_ref: score-axis-tests-and-docs
    title: "Update CLI/MCP scorecard formatting, contract tests, and reference docs"
```

### task: linked-workspace-local-facts-reuse

```yaml
task_ref: linked-workspace-local-facts-reuse
target: "Hydrate pre-existing linked-workspace `local_facts` during cold builds instead of re-extracting unchanged linked repositories (e.g. 69% of files / 213.9s CPU `extract_ms` in `contextunity-ext-commerce`)"
contract_revision: 1
depends_on:
  - sqlite-coverage-reasons-and-timing-clarity
tags:
  - default
scope:
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/db/
  - tests/core/
  - tests/query_context/
invariants:
  - 'INV-LINKED-FACTS-PARITY: Reusing linked-workspace `local_facts` produces identical graph nodes, edges, and commitments as cold extraction and fails closed to extraction when missing or stale.'
acceptance_criteria:
  - 'AC-7: Cold builds reuse compatible pre-indexed linked-workspace `local_facts` when index identity and content hashes match, cutting linked re-extraction without losing commitment parity.'
status: planned
subtasks:
  - subtask_ref: hydrate-linked-local-facts
    title: "Load compatible linked-workspace local_facts during cold extraction"
  - subtask_ref: linked-facts-parity-tests
    title: "Add cold-vs-reused linked-workspace commitment parity tests"
```
