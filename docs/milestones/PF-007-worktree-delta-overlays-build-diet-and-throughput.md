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
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/linker/
  - src/cli/
  - src/mcp/
  - tests/core/
  - tests/incremental/
  - tests/mcp/
  - docs/architecture/
  - docs/reference/
  - docs/adr/
  - docs/milestones/PF-007-worktree-delta-overlays-build-diet-and-throughput.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-NODE-DETAILS-BOUNDED: Persisted `nodes.details` metadata (including multiline decorators such as `@pytest.mark.parametrize`) is bounded per entry so FTS5 and SQLite `nodes` table size scales with symbol count rather than raw test-matrix payloads, while preserving decorator identities needed by framework rules and lints.'
  - 'INV-PERF-DETERMINISTIC-MERKLE-SEALING: Build throughput optimizations in `value_flow` and `persist_graph` preserve bit-for-bit deterministic `output_root` Merkle commitments and graph equivalence.'
  - 'INV-SINGLE-WORKTREE-DELTA-MODEL: Each active Git worktree stores only its changed-file frontier and tombstones in `<primary>/.acdd/overlays/<worktree>.sqlite` anchored to `base_tree_oid`; no duplicate full `code-map.sqlite` copies per worktree and no separate global `ExtractionCache` disk mirror remain once cutover completes.'
  - 'INV-CROSS-WORKTREE-SLICE-READONLY: Cross-worktree symbol/caller overlap and conflict slices read primary `code-map.sqlite` + active `.acdd/overlays/*.sqlite` strictly read-only without mutating any worktree.'
  - 'INV-OVERLAY-TRANSITIVE-PARITY: Resolving queries and lint against `base ∪ overlay − tombstones` preserves transitive relink semantics (ADR 0009) and matches a cold build of the same worktree tree.'
acceptance_criteria:
  - 'AC-1: Multiline/oversized decorator text stored in `nodes.details` is normalized/bounded at extraction while preserving decorator callee identity, framework registration hooks, and test-marker detection (`@pytest.mark.*`, `@unittest.skip`), measurably reducing `nodes` and `node_search_data` SQLite footprint and `persist_files_ms` / `seal_fts_ms`.'
  - 'AC-2: Linker `value_flow`, `persist_graph`, delta integrity verification (missing `.verified.json` sidecar), and `typescript/metadata.rs` `compile_cached` lookups are profiled and optimized without semantic regressions, verified with `--release` timing deltas on large multi-package workspaces and full determinism/commitment-integrity tests.'
  - 'AC-3: `acdd delta` inside any linked worktree writes only the changed/deleted file frontier and tombstones into `<primary>/.acdd/overlays/<worktree>.sqlite` anchored to `base_tree_oid`, with stale overlays pruned automatically when worktrees are removed.'
  - 'AC-4: A cross-worktree slice query (`acdd analyze --mode worktree_diff` / MCP) reports touched symbols, impacted callers, and overlapping edits across all active worktrees from `<primary>/.acdd/overlays/*.sqlite` (reusable by `UX-007` Architecture Map).'
  - 'AC-5: Legacy per-worktree full `code-map.sqlite` duplication, the separate `~/.cache/contextunity-acdd/extractions` `ExtractionCache`, and duplicate in-memory overlay paths are retired cleanly with zero dead shims (`INV-NO-DEAD-CODE-SHIMS`), while cold/delta query and lint results match full-build parity tests.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# PF-007: Worktree delta overlays, build diet, throughput, and ExtractionCache retirement

Unifies storage/build-diet improvements with a single canonical worktree delta model:
1. Bound oversized multiline decorator payloads (`@pytest.mark.parametrize`) in `nodes.details` / FTS5 (`nodes` 25.5 MiB, `node_search_data` 8.4 MiB).
2. Optimize linker `value_flow`, SQLite `persist_graph`, missing `.verified.json` delta integrity checks, and remaining `typescript/metadata.rs` `compile_cached` lookups under deterministic Merkle sealing.
3. Replace three overlapping worktree mechanisms (per-worktree full `code-map.sqlite`, global `ExtractionCache`, and ad-hoc in-memory `edit_pulse` overlays) with one canonical `<primary>/.acdd/overlays/<worktree>.sqlite` store, enabling cross-worktree conflict slices and retiring `ExtractionCache` cleanly without throwaway eviction work.

## Tasks in this milestone

### task: node-details-decorator-diet

```yaml
task_ref: node-details-decorator-diet
target: "Bound oversized decorator payloads in nodes.details while preserving decorator identities, framework registrations, and test markers"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/db/writer/
  - tests/core/
  - docs/architecture/performance.md
invariants:
  - 'INV-NODE-DETAILS-BOUNDED: Decorator entries in `nodes.details` preserve callee/marker identity while bounding raw argument payload length.'
acceptance_criteria:
  - 'AC-1: Large multiline decorators (e.g. `@pytest.mark.parametrize(...)`) are stored compactly in `nodes.details` without breaking framework syntax rules, `TestVocabulary` markers, or FTS symbol search.'
status: planned
subtasks:
  - subtask_ref: compact-decorator-metadata
    title: "Bound decorator argument text during extraction while retaining full decorator head and markers"
  - subtask_ref: sqlite-footprint-verification
    title: "Add contract tests verifying decorator preservation and bounded details byte length"
```

### task: value-flow-and-persist-hotpath

```yaml
task_ref: value-flow-and-persist-hotpath
target: "Optimize linker value_flow, SQLite persist_graph, missing .verified.json delta verification, and remaining per-node compile_cached metadata lookups while preserving deterministic Merkle commitments"
contract_revision: 1
depends_on:
  - node-details-decorator-diet
tags:
  - default
scope:
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/programming/typescript/
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/pipeline/
  - tests/core/
  - docs/architecture/performance.md
invariants:
  - 'INV-PERF-DETERMINISTIC-MERKLE-SEALING: Optimized linking and persistence produce identical graph edges, coverage rows, and Merkle `output_root`.'
acceptance_criteria:
  - 'AC-2: Linker `value_flow`, `persist_graph`, delta integrity verification (missing `.verified.json` sidecar), and `typescript/metadata.rs` `compile_cached` lookups are profiled and optimized without semantic regressions, verified with `--release` timing deltas on large multi-package workspaces and full determinism/commitment-integrity tests.'
status: planned
subtasks:
  - subtask_ref: value-flow-hotpath-tuning
    title: "Eliminate redundant allocations and lookups in linker value_flow and typescript/metadata.rs"
  - subtask_ref: persist-graph-and-sidecar-batching
    title: "Optimize coverage/edge persistence batching and .verified.json sidecar preservation under Merkle determinism"
  - subtask_ref: lint-report-generation-cache-for-score
    title: "Cache full 6-category evaluate_lint report keyed by index_generation + lint_digest so repeated acdd score / code.score calls return in milliseconds instead of 13-25s (letting AnalyzeMode::Score drop its temporary 60s QueryBudget)"
```

### task: primary-worktree-overlay-store

```yaml
task_ref: primary-worktree-overlay-store
target: "Persist per-worktree changed-file frontiers and tombstones in <primary>/.acdd/overlays/<worktree>.sqlite anchored to base_tree_oid with transitive relink parity and automatic pruning of deleted worktrees"
contract_revision: 1
depends_on:
  - value-flow-and-persist-hotpath
tags:
  - default
scope:
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/linker/
  - tests/incremental/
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
  - crates/acdd-index/src/db/lint/edit_pulse/
  - tests/core/
  - tests/incremental/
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
  - docs/reference/cli.md
  - docs/reference/mcp-tools.md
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
depends_on: []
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
