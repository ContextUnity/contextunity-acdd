---
id: PF-011-centralized-operational-limits-and-query-budgets
title: "Centralized operational limits registry and inherited SQLite query budgets"
spec: contract
status: planned
depends_on:
  - PF-010-worktree-linked-workspace-primary-anchor
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/contracts/limits.rs
  - crates/acdd-core/src/contracts/mod.rs
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/ast/
  - crates/acdd-state/src/store/sqlite/
  - crates/acdd-state/src/git_ops/ref_cleanup.rs
  - src/state_bridge/code_domain/command.rs
  - src/mcp/response.rs
  - tests/core/
  - tests/query_context/diagnostics_and_source/overview_and_pagerank.rs
  - tests/mcp/tool_evolution/mcp_limits.rs
  - tests/commitment_integrity/
  - docs/architecture/modularity.md
  - docs/runbooks/limits-and-freshness.md
  - ROADMAP.md
  - docs/milestones/PF-011-centralized-operational-limits-and-query-budgets.md
invariants:
  - 'INV-LIMITS-SINGLE-OWNER: Every SQLite query budget class (`LiveEditPulse`, `Interactive`, `AstSearch`, `WorkspaceScan`), SQLite `busy_timeout`, and file-lock timeout/poll constant is declared once in `crates/acdd-core/src/contracts/limits.rs` (`INV-CORE-LEAF`, `INV-SINGLE-OWNER`). Callers outside the registry never hardcode raw SQLite query durations or `PRAGMA busy_timeout` literals.'
  - 'INV-QUERY-BUDGET-INHERITANCE: Opening a nested `QueryBudget::inherit_or(conn, class)` preserves an active outer deadline instead of clamping an outer `WorkspaceScan` (`60s`) down to `Interactive` (`2s`). Full-workspace `acdd lint` and `acdd score` (`AnalyzeMode::Score`) execute under `QueryBudgetClass::WorkspaceScan` while interactive MCP/CLI point queries and non-score `acdd query analyze` modes stay bounded by `QueryBudgetClass::Interactive` (`2s`).'
  - 'INV-BUDGET-DIAGNOSTIC-HONEST: When a query exhausts its SQLite deadline, the typed error and user-facing hint report the actual active budget class and duration instead of a hardcoded `"2-second"` string.'
acceptance_criteria:
  - 'AC-1: GIVEN `crates/acdd-core/src/contracts/limits.rs`, WHEN `QueryBudget::for_class` and `QueryBudget::inherit_or` run in nested scopes (outer `WorkspaceScan` calling inner `Interactive` helper vs. direct `Interactive` call), THEN the nested helper inherits the outer `60s` deadline without shrinking it to `2s`, while a direct `Interactive` call enforces `2s`; AND `OperationInterrupted` / `budget_exhaustion_hint` surfaces the active budget duration rather than a hardcoded `"2-second"` string. Proof: `tests/core/` contract matrix.'
  - 'AC-2: GIVEN full-workspace `acdd lint`, `acdd score`, `acdd query analyze`, `cycles`, `file_lines`, `docs_lint`, `local_facts`, `ast_search`, `ast_pattern`, `edit_pulse`, SQLite connection openers (`acdd-index` and `acdd-state`), and `ref_cleanup` locks, WHEN migrated to `acdd_core::contracts::limits`, THEN zero raw `QueryBudget::new` calls remain, `acdd lint` opens `QueryBudgetClass::WorkspaceScan` (`60s`) so inner helpers inherit it, and all existing `lint`, `analyze`, `ast_search`, and `state` tests pass. Proof: workspace tests and migration grep.'
  - 'AC-3: GIVEN a structural fence test in `tests/commitment_integrity/` and updated `docs/architecture/modularity.md` and `docs/runbooks/limits-and-freshness.md`, WHEN `cargo test --test commitment_integrity`, `acdd docs check`, `acdd validate`, and `acdd lint --categories all` run, THEN all pass with 0 violations and any future raw `QueryBudget::new` or unowned `PRAGMA busy_timeout` / query-budget literal in `crates/acdd-index/src/db/` or `crates/acdd-state/src/store/sqlite/` fails the fence. Proof: `commitment_integrity` test and documentation gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# PF-011: Centralized operational limits registry and inherited SQLite query budgets

Operational timeouts and SQLite query budgets are currently scattered across dozens of files in `acdd-index`, `acdd-state`, and `src/`:

1. **2-second interactive cap applied to whole-workspace `acdd lint`**: `QueryBudget::new(conn)` (`crates/acdd-index/src/db/paging.rs:213`) hardcodes `Duration::from_secs(2)`. While `code_map_analyze` / `score` already raised its whole-workspace budget to `SCORE_QUERY_BUDGET_SECS = 60` (`crates/acdd-index/src/db/analyze/mod.rs:115`), `acdd lint` and its inner loaders (`lint/types/mod.rs`, `local_facts.rs`, `docs_lint.rs`, `file_lines.rs`, `traversal/cycles.rs`) still call `QueryBudget::new(conn)` (`2s`). Worse, `QueryBudget::with_duration` clamps nested budgets to `outer.min(req)`, so any inner `QueryBudget::new` shrinks even a `60s` outer deadline back to `2s`. On large repositories or loaded hosts, `acdd lint` repeatedly aborts with `sqlite3_interrupt()`.
2. **Scattered magic durations**: AST deadlines (`5s` in `ast_search.rs`, `2s` in `ast_pattern.rs` / `ast/search/budget.rs` / `special_case.rs`, `30s` in `ast/mod.rs`, `500ms` in `edit_pulse/rules.rs`), `PRAGMA busy_timeout` values (`5000`, `2000`, `100`, `10`), and lock timeouts (`30s` in `cache.rs`, `500ms` in `ref_cleanup.rs`) are duplicated with no single owner.
3. **Hardcoded error text**: `src/state_bridge/code_domain/command.rs:24` and `codemap_handle.rs:62` hardcode `"2-second SQLite budget"` / `"two second budget"` regardless of which budget actually fired.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../adr/0001-crate-dag-and-layer-boundaries.md) | `INV-CORE-LEAF`: `crates/acdd-core/src/contracts/limits.rs` uses pure `std::time::Duration` with zero new crate dependencies; all workspace crates (`acdd-index`, `acdd-state`, `src/`) depend on `acdd-core`. |
| [ADR 0007](../adr/0007-sqlite-code-map-concurrency-and-staged-publication.md) | Preserve read-only/writer `busy_timeout` and staged snapshot concurrency semantics while sourcing the exact durations from one registry. |
| [Modularity](../architecture/modularity.md#single-owner-and-modularity-invariants) | `INV-SINGLE-OWNER`: one registry for operational query budgets, SQLite `busy_timeout`, and lock timeouts; zero duplicate local constants. |

This milestone changes no ADR text, adds no CLI flags or `acdd.yaml` keys, and requires no SQLite schema bump.

## Design decision

1. **Single leaf registry (`crates/acdd-core/src/contracts/limits.rs`)**:
   - Closed `QueryBudgetClass` enum with `duration(&self) -> Duration` and `label(&self) -> &'static str`:
     - `LiveEditPulse` (`500 ms`) — single-file `edit_pulse`
     - `Interactive` (`2 s`) — point MCP/CLI queries (`search`, `inspect`, `explain`, `impact`, `tests`, `hotspots` default, `cochange`)
     - `AstSearch` (`5 s`) — `ast_grep_search` and `ast_pattern`
     - `WorkspaceScan` (`60 s`) — whole-workspace `acdd lint` and `acdd score` (`AnalyzeMode::Score`); non-score `acdd query analyze` modes remain `Interactive` (`2 s`) per ADR 0012
   - Typed sub-modules or grouped constants for `sqlite` (`READER_BUSY_TIMEOUT_MS`, `WRITER_BUSY_TIMEOUT_MS`, `DELTA_BUSY_TIMEOUT_MS`, `STATE_BUSY_TIMEOUT_MS`, `SNAPSHOT_BUSY_TIMEOUT_MS`, `LINKED_FACTS_BUSY_TIMEOUT_MS`) and `locks` / `ast` (`CACHE_LOCK_TIMEOUT`, `CACHE_LOCK_POLL`, `SECONDARY_REPO_LOCK_TIMEOUT`, `SECONDARY_REPO_LOCK_POLL`, `AST_PARSE_TIMEOUT`, `AST_FILE_SEARCH_TIMEOUT`, `SPECIAL_CASE_EVAL_TIMEOUT`).
2. **Explicit budget inheritance (`QueryBudget::for_class` + `QueryBudget::inherit_or`)**:
   - Retire `QueryBudget::new(conn)`.
   - `QueryBudget::for_class(conn, class)` starts a top-level budget (or tightens if an explicit stricter cap is requested via `with_duration`).
   - `QueryBudget::inherit_or(conn, fallback_class)` checks `ACTIVE_BUDGETS`: if an active outer budget already exists on `conn`, it inherits that outer deadline and class without clamping it down; otherwise it starts a fresh budget with `fallback_class`.
   - Store the active `(Instant, QueryBudgetClass)` in `ACTIVE_BUDGETS` so `IndexError::within_budget` and `budget_exhaustion_hint` report the real class and duration (formatting `2s` / `60s` / `500ms` accurately while preserving interactive guidance).
3. **Structural SSOT fence**:
   - Add a `commitment_integrity` fence asserting that production modules in `crates/acdd-index/src/db/` and `crates/acdd-state/src/store/sqlite/` do not reintroduce `QueryBudget::new`, raw `SCORE_QUERY_BUDGET_SECS`, or unowned `busy_timeout = <digits>` literals outside `crates/acdd-core/src/contracts/limits.rs`.

## Tasks in this milestone

### task: centralized-limits-registry

```yaml
task_ref: centralized-limits-registry
target: "Create the single operational limits registry in crates/acdd-core/src/contracts/limits.rs, upgrade QueryBudget in paging.rs with QueryBudgetClass and inherit_or inheritance semantics, replace hardcoded 2-second budget messages with active-budget diagnostics, and prove inheritance and formatting in tests/core/"
contract_revision: 2
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/limits.rs
  - crates/acdd-core/src/contracts/mod.rs
  - crates/acdd-index/src/db/paging.rs
  - crates/acdd-index/src/db/facade/codemap_handle.rs
  - src/state_bridge/code_domain/command.rs
  - src/mcp/response.rs
  - tests/core/
  - tests/query_context/diagnostics_and_source/overview_and_pagerank.rs
  - tests/mcp/tool_evolution/mcp_limits.rs
invariants:
  - 'INV-LIMITS-SINGLE-OWNER: All query budget classes and operational timeout constants live in `crates/acdd-core/src/contracts/limits.rs` (`INV-CORE-LEAF`).'
  - 'INV-QUERY-BUDGET-INHERITANCE: `QueryBudget::inherit_or` preserves an active outer `WorkspaceScan` deadline rather than clamping it to `Interactive` (`2s`).'
  - 'INV-BUDGET-DIAGNOSTIC-HONEST: `OperationInterrupted` and `budget_exhaustion_hint` reflect the active budget duration rather than a hardcoded `"2-second"` string.'
acceptance_criteria:
  - 'AC-1: GIVEN nested `WorkspaceScan` -> `inherit_or(Interactive)` vs. direct `inherit_or(Interactive)`, THEN nested inherits the outer `60s` deadline while direct enforces `2s`; GIVEN an exhausted budget error, THEN `budget_exhaustion_hint` reports the active budget duration.'
status: planned
subtasks:
  - subtask_ref: core-limits-module
    title: "Add crates/acdd-core/src/contracts/limits.rs with QueryBudgetClass and sqlite/lock/ast timeout constants"
  - subtask_ref: query-budget-inheritance-and-diagnostics
    title: "Upgrade QueryBudget with for_class/inherit_or and active-class tracking, and format honest budget exhaustion diagnostics"
  - subtask_ref: budget-inheritance-tests
    title: "Add table-driven unit/core tests for QueryBudgetClass inheritance, clamping behavior, and dynamic exhaustion hints"
```

- **Wave**: `0` | **Budget**: `~150` net production LOC. Keep `QueryBudget::new` temporarily as `#[cfg(test)]` or migrate in Task 2 only if compilation requires it; prefer keeping `QueryBudget::new` delegating to `inherit_or(conn, Interactive)` during Task 1 if needed for clean green compilation before Task 2 deletes it completely.
- **Negative boundaries**: Do not edit `.acdd/lint/**`, `Cargo.toml`, or `docs/adr/**`. Keep `crates/acdd-core/src/` at 14 entries (place `limits.rs` inside `crates/acdd-core/src/contracts/`).

### task: migrate-query-and-sqlite-timeouts

```yaml
task_ref: migrate-query-and-sqlite-timeouts
target: "Migrate all SQLite query budgets, AST search timeouts, PRAGMA busy_timeout values, and lock timeouts across acdd-index and acdd-state onto acdd_core::contracts::limits, open WorkspaceScan (60s) at full-workspace lint entrypoints, and delete legacy QueryBudget::new"
contract_revision: 1
depends_on:
  - centralized-limits-registry
tags:
  - default
scope:
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/ast/
  - crates/acdd-state/src/store/sqlite/
  - crates/acdd-state/src/git_ops/ref_cleanup.rs
  - tests/core/
invariants:
  - 'INV-LIMITS-SINGLE-OWNER: Zero local query-budget or `PRAGMA busy_timeout` magic numbers remain in `acdd-index/src/db/`, `acdd-index/src/ast/`, or `acdd-state/src/store/sqlite/`.'
  - 'INV-QUERY-BUDGET-INHERITANCE: Full-workspace `acdd lint` opens `QueryBudgetClass::WorkspaceScan` (`60s`), and inner loaders (`lint/types/mod.rs`, `local_facts.rs`, `docs_lint.rs`, `file_lines.rs`, `traversal/cycles.rs`) inherit it via `QueryBudget::inherit_or`.'
acceptance_criteria:
  - 'AC-2: GIVEN every query budget, AST deadline, SQLite `busy_timeout`, and lock timeout site across `acdd-index` and `acdd-state`, WHEN migrated onto `acdd_core::contracts::limits` and `QueryBudget::new` is deleted, THEN `acdd lint` runs under `WorkspaceScan` (`60s`), interactive queries stay `Interactive` (`2s`), and all scoped/core tests pass.'
status: planned
subtasks:
  - subtask_ref: lint-and-analyze-workspace-budgets
    title: "Open WorkspaceScan in lint/analyze entrypoints, switch all inner loaders and interactive queries to inherit_or/for_class, and delete QueryBudget::new and SCORE_QUERY_BUDGET_SECS"
  - subtask_ref: ast-sqlite-and-lock-timeouts
    title: "Route AST deadlines, PRAGMA busy_timeout values, and cache/ref_cleanup lock timeouts through acdd_core::contracts::limits"
  - subtask_ref: lint-budget-regression-test
    title: "Add a core seam test proving lint inner loaders inherit the outer WorkspaceScan deadline without 2-second clamping"
```

- **Wave**: `1` | **Budget**: `~80` net production LOC (mostly 1-for-1 replacements and deletions of local constants).
- **Negative boundaries**: Do not change any behavioral threshold other than giving full-workspace `acdd lint` `WorkspaceScan (60s)` matching `score`/`analyze` (interactive MCP queries remain `2s`, `edit_pulse` remains `500ms`, `busy_timeout` values remain unchanged). Keep `--no-default-features` (`acdd-index` without `lint`) compiling cleanly.

### task: enforce-limits-ssot-and-docs

```yaml
task_ref: enforce-limits-ssot-and-docs
target: "Add a commitment_integrity architectural fence preventing raw query budgets or unowned PRAGMA busy_timeout literals outside acdd-core limits, and document the centralized limits registry in modularity.md and limits-and-freshness.md"
contract_revision: 1
depends_on:
  - migrate-query-and-sqlite-timeouts
tags:
  - default
scope:
  - tests/commitment_integrity/
  - docs/architecture/modularity.md
  - docs/runbooks/limits-and-freshness.md
invariants:
  - 'INV-LIMITS-SINGLE-OWNER: Enforced continuously by `tests/commitment_integrity`.'
acceptance_criteria:
  - 'AC-3: GIVEN the new commitment fence and updated docs, WHEN `cargo test --test commitment_integrity`, `acdd docs check`, `acdd validate`, and `acdd lint --categories all` run, THEN all pass with 0 violations.'
status: planned
subtasks:
  - subtask_ref: limits-ssot-commitment-fence
    title: "Add a structural SSOT fence in tests/commitment_integrity/state_boundaries/single_owner_fences.rs blocking raw QueryBudget::new, local query budget constants, and unowned busy_timeout literals"
  - subtask_ref: limits-registry-docs
    title: "Document the centralized operational limits registry and QueryBudgetClass inheritance in docs/architecture/modularity.md and docs/runbooks/limits-and-freshness.md"
```

- **Wave**: `2` | **Budget**: `0` net production LOC (test fence + docs only).

## Verification

`acdd validate && acdd docs check && acdd lint --categories all`, plus `cargo test --workspace --all-targets` and `cargo check -p acdd-index --no-default-features`.
