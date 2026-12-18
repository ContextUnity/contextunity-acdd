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
  - 'INV-ARCH-LINT-PRECOMPILED-SELECTORS: Architecture YAML rules precompile path/zone selectors once per run into a file-to-selector membership table in `LintIndexData` and evaluate over distinct file pairs instead of running uncompiled glob matching per edge; `acdd lint --categories all` completes in < 2s on this workspace and single-file lint in < 200ms.'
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
- **22s → <2s arch lint:** precompile file→selector membership once in `LintIndexData`, evaluate over distinct file pairs (~14.5K pairs vs 116K edges), cache typed `LintReport` per generation for pagination, and add a lint rule banning per-edge uncompiled glob matching.
- **Workspace `analyze --mode hotspots` fix:** replace quadratic `covered JOIN json_each(?1)` in `db/symbols/test_discovery.rs` (`1.6s @ 2k → 0.09s @ 30k`).
- **Typed `UnresolvedReason`:** eliminate prose round-tripping across 15,340 dropped `unknown` rows, cut ~36 MB of un-deduplicated coverage strings, and classify external unresolved method calls.
- **Shared `CodeCommand` + `ToolId`:** converge CLI and MCP code/lint/query dispatch, unify budget-exhaustion hints, and collapse parallel owners (`run_git_raw`, `load_adapter`).

## Tasks in this milestone

### task: arch-lint-precompiled-selectors-and-typed-report

```yaml
task_ref: arch-lint-precompiled-selectors-and-typed-report
target: "Build a per-run file-to-selector membership table once in LintIndexData, evaluate YAML arch rules over distinct file pairs with parallel AST-pattern evaluation, return a typed LintReport cached by index generation for paged CLI/MCP reads, and add an ARCH-L2-HOTPATH-NO-GLOB-MATCH lint rule banning uncompiled glob matching inside per-edge lint loops"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-index/src/db/lint/
  - crates/acdd-core/src/path_policy.rs
  - src/state_bridge/lint_domain/
  - .acdd/lint/
  - tests/
status: planned
```

- **Wave**: `0` | **Budget**: `~350` net prod LOC.

### task: hotspots-join-and-typed-resolution-reasons

```yaml
task_ref: hotspots-join-and-typed-resolution-reasons
target: "Rewrite the quadratic covered JOIN json_each(?1) in crates/acdd-index/src/db/symbols/test_discovery.rs so workspace analyze --mode hotspots completes well under the 2s budget, introduce a closed UnresolvedReason enum stored as a typed id (replacing English-prose matching in db/reader/diagnostics.rs and deduplicating coverage evidence), and classify unresolved method calls targeting non-workspace names as external"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/linker/
  - tests/
  - docs/architecture/
status: planned
```

- **Wave**: `0` | **Budget**: `~400` net prod LOC. Parallel with `arch-lint-precompiled-selectors-and-typed-report`.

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
  - crates/acdd-core/src/
  - crates/acdd-index/src/scanner/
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

- **Wave**: `1` | **Budget**: `~400` net prod LOC.
