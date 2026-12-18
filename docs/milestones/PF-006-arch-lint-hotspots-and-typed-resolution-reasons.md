---
id: PF-006-arch-lint-hotspots-and-typed-resolution-reasons
title: "Arch-lint precompiled selectors, hotspots join fix, typed resolution reasons, and shared code-command layer"
doc_type: contract
status: planned
depends_on:
  - LS-009-strict-lint-zero-debt-and-error-enforcement
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-index/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/reference/
  - docs/milestones/PF-006-arch-lint-hotspots-and-typed-resolution-reasons.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-ARCH-LINT-PRECOMPILED-SELECTORS: Architecture YAML rules precompile path/zone selectors once per run into a file-to-selector membership table owned by the arch evaluator (`db/lint/arch/`) and evaluate over distinct file pairs instead of running uncompiled glob matching per edge; `acdd lint --categories all` completes in < 2s on this workspace and single-file lint in < 200ms.'
  - 'INV-HOTPATH-NO-UNCOMPILED-GLOB-OR-QUADRATIC-JOIN: Repository lint rules ban calling uncompiled glob matching or regex compilation inside per-edge/hot-loop evaluators (`ARCH-L2-HOTPATH-NO-GLOB-MATCH`), and `analyze --mode hotspots` completes across the full workspace well within the 2s `QueryBudget`.'
  - 'INV-RESOLUTION-REASON-TYPED-ENUM: The linker writes a closed `UnresolvedReason` enum id (never English prose round-tripped by string matching in the reader), deduplicating coverage evidence storage and preventing silent `unknown` label loss.'
  - 'INV-CODE-COMMAND-SINGLE-OWNER: CLI and MCP code/lint/query tools dispatch through one typed `CodeCommand` operation layer in `src/state_bridge/` and `ToolId` enum with unified error/budget-exhaustion formatting.'
acceptance_criteria:
  - 'AC-01: GIVEN this indexed workspace, WHEN `acdd lint --categories all` and single-file `acdd lint <file>` run, THEN results are byte-for-byte equivalent to the baseline while wall time drops from ~22s to < 2s (and single-file from ~2.7s to < 200ms), paginated MCP/CLI lint reads reuse a generation-keyed typed `LintReport` instead of re-evaluating per page, and a new lint rule rejects uncompiled glob matching inside per-edge lint loops.'
  - 'AC-02: GIVEN this indexed workspace, WHEN `acdd query analyze --mode hotspots` runs without a path filter, THEN it completes cleanly inside the 2s `QueryBudget` (zero `interrupted` failures) after rewriting the quadratic `covered JOIN json_each(?1)` in `db/symbols/test_discovery.rs`.'
  - 'AC-03: GIVEN the linker and strict reader, WHEN unresolved references are persisted and queried, THEN `UnresolvedReason` is stored as a typed enum id with zero English-prose string matching in `db/reader/diagnostics.rs`, coverage evidence deduplicates structured parameters instead of raw sentences, and unresolved calls to names absent from workspace callables are classified as external (lifting resolution health without false links).'
  - 'AC-04: GIVEN CLI and MCP code/lint/query invocations, WHEN requests execute or hit a query budget, THEN both transports dispatch through `CodeCommand` in `src/state_bridge/` with identical index-refresh, diff-flag, and error/hint formatting behavior, and parallel duplicate helpers (`run_git_raw`, `load_adapter`) are consolidated onto their single canonical owners.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
---

# PF-006: Arch-lint precompiled selectors, hotspots join fix, typed resolution reasons, and shared code-command layer

Grounded in the post-`AR-010` architecture audit (`acdd-deep-architecture-research.md`), this milestone eliminates the highest-leverage performance bottlenecks and structural drift in the engine before `LS-006`, `LN-006`, and `AC-007`:
- **22s → <2s arch lint:** precompile file→selector membership once per arch evaluation, evaluate over distinct file pairs (~14.5K pairs vs 116K edges), cache typed `LintReport` per generation for pagination, and add a lint rule banning per-edge uncompiled glob matching.
- **Workspace `analyze --mode hotspots` fix:** replace quadratic `covered JOIN json_each(?1)` in `db/symbols/test_discovery.rs` (`1.6s @ 2k → 0.09s @ 30k`).
- **Typed `UnresolvedReason`:** eliminate prose round-tripping across 15,340 dropped `unknown` rows, cut ~36 MB of un-deduplicated coverage strings, and classify external unresolved method calls.
- **Shared `CodeCommand` + `ToolId`:** converge CLI and MCP code/lint/query dispatch, unify budget-exhaustion hints, and collapse parallel owners (`run_git_raw`, `load_adapter`).

## Tasks in this milestone

### task: arch-lint-precompiled-selectors-and-typed-report

```yaml
task_ref: arch-lint-precompiled-selectors-and-typed-report
target: "Build a per-run file-to-selector membership table once per arch evaluation, evaluate YAML arch rules over distinct file pairs with parallel AST-pattern evaluation, return a typed LintReport cached by index generation for paged CLI/MCP reads, and add an ARCH-L2-HOTPATH-NO-GLOB-MATCH lint rule banning uncompiled glob matching inside per-edge lint loops"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd-lint/src/selector.rs
  - crates/acdd-index/src/db/lint/mod.rs
  - crates/acdd-index/src/db/lint/allow.rs
  - crates/acdd-index/src/db/lint/ast_pattern.rs
  - crates/acdd-index/src/db/lint/arch/
  - crates/acdd-index/src/db/lint/catalog/
  - crates/acdd-index/src/db/facade/codemap.rs
  - src/cli/lint.rs
  - src/state_bridge/lint_domain/
  - .acdd/lint/
  - tests/core/arch_lint.rs
  - tests/core/arch_lint/
  - tests/acdd/diff_scoped_lint.rs
  - tests/acdd/allow_baseline_and_seam_deferral.rs
  - tests/mcp/lint_tools.rs
  - tests/mcp/lint_surface.rs
  - docs/architecture/indexing.md
status: planned
```

- **Wave**: `0` | **Budget**: `~350` net prod LOC. The per-run file-to-selector membership table is owned by `db/lint/arch/` (built once per arch evaluation); `db/lint/types.rs` (`LintIndexData`, external occurrences) and `db/lint/edit_pulse/rules.rs` belong to the sibling Wave 0 task. The `CodeMapReader` `LintReport` cache key includes a fingerprint of the live `request.architecture` lint config (index generation alone does not change on `.acdd/lint/` edits), so editing rules without reindexing never returns a stale cached report (AR-010 AC-03 live semantics).

### task: hotspots-join-and-typed-resolution-reasons

```yaml
task_ref: hotspots-join-and-typed-resolution-reasons
target: "Rewrite the quadratic covered JOIN json_each(?1) in crates/acdd-index/src/db/symbols/test_discovery.rs so workspace analyze --mode hotspots completes well under the 2s budget, introduce a closed UnresolvedReason enum stored as a typed id (replacing English-prose matching in db/reader/diagnostics.rs and deduplicating coverage evidence), and classify unresolved method calls targeting non-workspace names as external"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-core/src/config/constants.rs
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/schema.rs
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/commitments/
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/symbols/
  - crates/acdd-index/src/db/traversal/duplicates/
  - crates/acdd-index/src/db/lint/types.rs
  - crates/acdd-index/src/db/lint/eval.rs
  - crates/acdd-index/src/db/lint/edit_pulse/rules.rs
  - crates/acdd-index/src/languages/profile/imports.rs
  - crates/acdd-index/src/languages/profile/references.rs
  - src/format/discovery/overview.rs
  - tests/core/coverage_diagnostics.rs
  - tests/core/compact_schema.rs
  - tests/core/reader_row_limits.rs
  - tests/core/schema_and_storage.rs
  - tests/core/typed_signals.rs
  - tests/core/index_integrity.rs
  - tests/languages/
  - tests/linker/
  - tests/incremental/
  - tests/receivers/
  - tests/framework_manifests/
  - tests/mcp/context/
  - tests/mcp/tool_evolution/
  - tests/mcp/freshness/
  - tests/query_context/
  - tests/commitment_integrity/
  - docs/architecture/performance.md
  - docs/reference/mcp-markdown-contracts.md
status: planned
```

- **Wave**: `0` | **Budget**: `~400` net prod LOC. Parallel with `arch-lint-precompiled-selectors-and-typed-report`; file-disjoint from it (this task owns `db/lint/types.rs`, `db/lint/eval.rs`, and `db/lint/edit_pulse/rules.rs` — the live external-coverage consumer of `CompactCoverage` — while the sibling owns every other touched `db/lint/` path). Retyping must leave live edit-pulse external findings unchanged: import-backed externals keep their module subject and `NoWorkspaceMethod` external rows produce no new external-symbol findings.

### task: shared-code-command-layer-and-parallel-owners

```yaml
task_ref: shared-code-command-layer-and-parallel-owners
target: "Introduce a shared CodeCommand request enum in src/state_bridge/ and ToolId enum beside SubsystemId so CLI and MCP code/lint/query surfaces share dispatch, index refresh, diff flags, and unified error/budget-exhaustion formatting, and consolidate parallel duplicate helpers (run_git_raw, load_adapter) onto single canonical owners"
contract_revision: 1
depends_on:
  - arch-lint-precompiled-selectors-and-typed-report
  - hotspots-join-and-typed-resolution-reasons
tags: [default]
scope:
  - crates/acdd-core/src/subsystems.rs
  - crates/acdd-core/src/git/
  - crates/acdd-core/src/config/loader.rs
  - crates/acdd-index/src/scanner/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/languages/dependency_registry/collect.rs
  - crates/acdd-index/src/reader/hints.rs
  - src/engine/
  - crates/acdd-state/src/git_ops/
  - src/cli/
  - src/mcp/
  - src/state_bridge/
  - src/format/
  - tests/
  - docs/reference/
  - ROADMAP.md
  - CHANGELOG.md
status: planned
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC. Adapter-loading owners: `acdd_core::config::loader::load_adapter` parses config; `acdd_index::scanner::load_adapter` stays the single zone-bound adapter loader used by `pipeline/`, `dependency_registry/collect.rs`, and host callers (not smeared into `load_workspace(..)` call sites); the genuine parallel twin `Server::load_adapter` (`src/mcp/server/types.rs`) is removed in favor of `WorkspaceServices`. `ToolId` replaces tool-name literals in `src/` and `acdd-index` `reader/hints.rs`; only registration tables spell names.
