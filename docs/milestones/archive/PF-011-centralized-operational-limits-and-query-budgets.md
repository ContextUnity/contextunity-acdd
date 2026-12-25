---
id: PF-011-centralized-operational-limits-and-query-budgets
title: Centralized operational limits registry and inherited SQLite query budgets
spec: contract
status: completed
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
closure:
  status: completed
  closed_at: 2026-12-25T14:43:05.844Z
  target_base: dev
  target_base_commit: 43f777025ef0bde26a1427c23e9b69c1bcc91a5d
  task_receipts:
    centralized-limits-registry:
      run_id: PF-011-centralized-o-20261225115048-4096803-1
      node_cursor: root:centralized-limits-registry.deliver
      gate_id: deliver
      worker_id: pf011-t1-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 1052899d0b73bfb7e8b4df5156d4320e29191d03
      committed_oid: dc078ed7f4938778e1f32d249b71d13204287916
      accepted_at: 2026-12-25T12:39:40.301Z
      need_proofs:
        centralized-limits-registry.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-core/src/contracts/limits.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/limits.rs:21 — new public callable `duration`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/limits.rs:31 — new public callable `label`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/limits.rs:42 — new public callable `format_budget_duration`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/codemap_handle.rs:20 — new public callable `with_budget`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/codemap_handle.rs:149 — new public callable `operation_interrupt`'
            - '[xray.cochange] untouched sibling ''tests/query_context/diagnostics_and_source/diagnostics_and_source_preview.rs'' relates to ''tests/query_context/diagnostics_and_source/overview_and_pagerank.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/query_context/diagnostics_and_source/analyze_modes.rs'' relates to ''tests/query_context/diagnostics_and_source/overview_and_pagerank.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/query_context/ranking_and_coverage/test_mapping.rs'' relates to ''tests/query_context/diagnostics_and_source/overview_and_pagerank.rs'' (9 shared commits/callees)'
            execution_digest_salt: index_generation=c991591b28b7160a9b3432129438787774a946e4682c4a6d5afdac9c8c7f3bbf;live_files_digest=8db8fb6884bc8521dbee970ddde027a721b4c2880c8ab213b8aa0ce4405480fa
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LIMITS-SINGLE-OWNER: All query budget classes and operational timeout constants live in `crates/acdd-core/src/contracts/limits.rs` (`INV-CORE-LEAF`).'
          - 'INV-QUERY-BUDGET-INHERITANCE: `QueryBudget::inherit_or` preserves an active outer `WorkspaceScan` deadline rather than clamping it to `Interactive` (`2s`).'
          - 'INV-BUDGET-DIAGNOSTIC-HONEST: `OperationInterrupted` and `budget_exhaustion_hint` reflect the active budget duration rather than a hardcoded `"2-second"` string.'
          verified: []
        review_summary: 'feat(limits): add centralized operational limits registry and inherited query budgets'
    enforce-limits-ssot-and-docs:
      run_id: PF-011-centralized-o-20261225115048-4096803-1
      node_cursor: root:enforce-limits-ssot-and-docs.deliver
      gate_id: deliver
      worker_id: pf011-t3-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 268fdcf0d9ff64be1e1e81d23c4ca56714fc6539
      committed_oid: 34febe6c9d7c5c07790e75e83ee99187666428d4
      accepted_at: 2026-12-25T14:03:38.579Z
      need_proofs:
        enforce-limits-ssot-and-docs.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''tests/commitment_integrity/state_boundaries/crate_and_bridge.rs'' relates to ''tests/commitment_integrity/state_boundaries/single_owner_fences.rs'' (3 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/commitment_integrity/state_boundaries/host_isolation_fences.rs'' relates to ''tests/commitment_integrity/state_boundaries/single_owner_fences.rs'' (3 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''docs/reference/tasks.md'' relates to ''docs/runbooks/limits-and-freshness.md'' (2 shared commits/callees)'
            execution_digest_salt: index_generation=5221698c27b17adb84f26b13276dea92c9affa497291358d73aa123e5845bc86;live_files_digest=e6a5aeec2c1ed7e6ab9dcc08ce24878d6f677cff5eacdf94fece334901093a80
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LIMITS-SINGLE-OWNER: Enforced continuously by `tests/commitment_integrity`.'
          verified: []
        review_summary: 'test(limits): enforce centralized limits SSOT fence and document query budget classes'
    migrate-query-and-sqlite-timeouts:
      run_id: PF-011-centralized-o-20261225115048-4096803-1
      node_cursor: root:migrate-query-and-sqlite-timeouts.deliver
      gate_id: deliver
      worker_id: pf011-t2-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 6b9060a6d1127e72cca4bb88974946fef02f9cc4
      committed_oid: 2a5810371cf8f6d04245e1119e94d94bebe300ca
      accepted_at: 2026-12-25T13:47:47.642Z
      need_proofs:
        migrate-query-and-sqlite-timeouts.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/eval.rs'' relates to ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' (17 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/ast/mod.rs'' relates to ''crates/acdd-index/src/ast/parse.rs'' (16 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/facade/overlay.rs'' relates to ''crates/acdd-index/src/db/writer/delta.rs'' (15 shared commits/callees)'
            execution_digest_salt: index_generation=2132a95a44fd51886b1e1d0307c609353ca79be3eee9dd7c01ab41a1cc211dbe;live_files_digest=e3e3efe786fddb6144149cde743b111f998c8f522bd123a13423baef22b2b6ad
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LIMITS-SINGLE-OWNER: Zero local query-budget or `PRAGMA busy_timeout` magic numbers remain in `acdd-index/src/db/`, `acdd-index/src/ast/`, or `acdd-state/src/store/sqlite/`.'
          - 'INV-QUERY-BUDGET-INHERITANCE: Full-workspace `acdd lint` opens `QueryBudgetClass::WorkspaceScan` (`60s`), and inner loaders (`lint/types/mod.rs`, `local_facts.rs`, `docs_lint.rs`, `file_lines.rs`, `traversal/cycles.rs`) inherit it via `QueryBudget::inherit_or`.'
          verified: []
        review_summary: 'refactor(limits): migrate query budgets, AST deadlines, and SQLite timeouts to central registry'
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LIMITS-SINGLE-OWNER: All query budget classes and operational timeout constants live in `crates/acdd-core/src/contracts/limits.rs` (`INV-CORE-LEAF`).'
      - 'INV-QUERY-BUDGET-INHERITANCE: `QueryBudget::inherit_or` preserves an active outer `WorkspaceScan` deadline rather than clamping it to `Interactive` (`2s`).'
      - 'INV-BUDGET-DIAGNOSTIC-HONEST: `OperationInterrupted` and `budget_exhaustion_hint` reflect the active budget duration rather than a hardcoded `"2-second"` string.'
      - 'INV-LIMITS-SINGLE-OWNER: Zero local query-budget or `PRAGMA busy_timeout` magic numbers remain in `acdd-index/src/db/`, `acdd-index/src/ast/`, or `acdd-state/src/store/sqlite/`.'
      - 'INV-QUERY-BUDGET-INHERITANCE: Full-workspace `acdd lint` opens `QueryBudgetClass::WorkspaceScan` (`60s`), and inner loaders (`lint/types/mod.rs`, `local_facts.rs`, `docs_lint.rs`, `file_lines.rs`, `traversal/cycles.rs`) inherit it via `QueryBudget::inherit_or`.'
      - 'INV-LIMITS-SINGLE-OWNER: Enforced continuously by `tests/commitment_integrity`.'
      verified: []
    decisions:
    - |-
      PF-011 architectural blueprint decision:
      1. Canonical leaf owner (`INV-CORE-LEAF`, `INV-LIMITS-SINGLE-OWNER`): add `crates/acdd-core/src/contracts/limits.rs` (keeping `crates/acdd-core/src/` at 14 entries; `contracts/` 6->7) declaring `QueryBudgetClass` (`LiveEditPulse=500ms`, `Interactive=2s`, `AstSearch=5s`, `WorkspaceScan=60s`), canonical `format_budget_duration`, and grouped constant modules `sqlite`, `locks`, and `ast`.
      2. Budget inheritance & cross-thread worker propagation (`INV-QUERY-BUDGET-INHERITANCE`): upgrade `QueryBudget` (`crates/acdd-index/src/db/paging.rs`) with `for_class` (top-level / explicit tighter clamp) and `inherit_or` (preserves active outer deadline/class on `conn_key` without shrinking `WorkspaceScan` to `Interactive`). Wave 0 migrates `paging::{count,collect_rows}` and keeps temporary `QueryBudget::new` delegating to `inherit_or(Interactive)` + temporary 1-arg `IndexError::within_budget` for `hotspots.rs` until Wave 1 deletes both. Wave 1 opens `WorkspaceScan` in `evaluate_lint_uncached`, propagates the active parent deadline/class into every file-backed worker lane connection in `lint/registry.rs` (`spawn`/`run_lane` — critical because `ACTIVE_BUDGETS` is thread-local), preserves `WorkspaceScan` through `score/collect.rs::load_file_centrality` -> `pagerank_centrality`, keeps `AnalyzeMode::Score` on `WorkspaceScan` and all other `AnalyzeMode` variants (including SQL sandbox `Summary` and `Hotspots` default) on `Interactive` (`2s`), and migrates all 21 `QueryBudget::new`, 3 `QueryBudget::with_duration`, 10 `busy_timeout`, 6 AST deadline (`ast/parse.rs:151` 2s parse timeout, `ast_search.rs` 5s, `ast_pattern.rs` 2s, `ast/search/budget.rs` 2s, `special_case.rs` 2s, `edit_pulse/rules.rs` 500ms), and 2 lock-timeout (`cache.rs`, `ref_cleanup.rs`) sites.
      3. Honest typed diagnostics (`INV-BUDGET-DIAGNOSTIC-HONEST`): `IndexError::OperationInterrupted` carries typed active budget metadata (`From<String>`/`From<&str>` compatible) populated from `QueryBudget::check` and watchdog-fired drop telemetry (never misattributing external `progress_handler` cancels); `src/state_bridge/code_domain/command.rs::budget_exhaustion_hint` renders the actual duration (`2s`/`60s`/`500ms`/`0ms`) for CLI and MCP without string parsing.
      4. SPEC SCOPE GAPS REQUIRING COORDINATOR AMENDMENT BEFORE TASK 1 BUILD:
         - Out-of-scope tests asserting hardcoded `"two second budget"` / `"2-second SQLite budget"` that will fail once `INV-BUDGET-DIAGNOSTIC-HONEST` / AC-1 lands: `tests/query_context/diagnostics_and_source/overview_and_pagerank.rs:773,1064` (passes `PageRankConfig { budget: Duration::ZERO }` and asserts `"two second budget"`) and `tests/mcp/tool_evolution/mcp_limits.rs:303` (asserts `"2-second SQLite budget"` on Interactive runaway SQL). Neither `tests/query_context/` nor `tests/mcp/` is in PF-011 `owners:` or Task 1 `scope:`, so `acdd extend-scope` will reject them unless PF-011 `owners:` + Task 1 `scope:` are amended via `acdd sync`.
         - `tests/core.rs` is not in `owners:` / `scope:`, so Task 1 and Task 2 must place new contract matrices inside existing `tests/core/reader_row_limits.rs` (200 LOC, already registered in `tests/core.rs:128`).
         - Minor spec wording note: `crates/acdd-index/src/ast/mod.rs:263` (`30s`) is `#[cfg(test)]`; the real production `AST_PARSE_TIMEOUT` (`2s`) is `crates/acdd-index/src/ast/parse.rs:151` (`set_timeout_micros(2_000_000)`), which is already inside `crates/acdd-index/src/ast/`.
         - Honest `max_net_loc` re-estimated from live code: `centralized-limits-registry` 380 (spec ~150 was under-counted), `migrate-query-and-sqlite-timeouts` 120, `enforce-limits-ssot-and-docs` 1 (0 prod LOC; test fence + docs).
    - |-
      PF-011 architectural blueprint decision (rev 2, resolving review findings #3231 and aligning with synced PF-011 contract_revision 2):
      1. F1 resolved (Task 3 SSOT fence): `tests/commitment_integrity/state_boundaries/single_owner_fences.rs` blocks not only `QueryBudget::new`, `SCORE_QUERY_BUDGET_SECS`, local lock/parse constants, and numeric `busy_timeout` literals, but also raw numeric `QueryBudget::with_duration(..., Duration::from_*(<digits>))`, raw numeric `PageRankConfig.budget`, and raw numeric AST/edit-pulse/lock deadlines across production code in `crates/acdd-index/src/{db,ast}/`, `crates/acdd-state/src/store/sqlite/`, and `crates/acdd-state/src/git_ops/ref_cleanup.rs` — while keeping unrelated 5ms SQLite backup pacing (`reader/open.rs:72`, `sqlite/backup.rs:126,357`), parameterized `codemap.rs:909-917` test-support probes, `test_strength_examples.rs` fixture strings, and comments free of false positives.
      2. F2 resolved (Task 2 `edit_pulse` threshold parity): `edit_pulse/rules.rs::evaluate_live_index_rules` keeps its existing `Interactive` (`2s`) fallback via `QueryBudget::inherit_or` with NO outer `LiveEditPulse` wrapper (zero unintended tightening on error-propagating pulse paths); `QueryBudgetClass::LiveEditPulse` (`500ms`) sources strictly the existing AST pattern search timeout at `edit_pulse/rules.rs:356`.
      3. F3 & spec sync aligned: PF-011 now admits `tests/query_context/diagnostics_and_source/overview_and_pagerank.rs` and `tests/mcp/tool_evolution/mcp_limits.rs` in `owners:` and Task 1 `scope:` (contract_revision 2) and restricts `WorkspaceScan` (`60s`) to full-workspace `acdd lint` and `acdd score` (`AnalyzeMode::Score`, including `acdd query analyze --mode score`), keeping all non-score `acdd query analyze` modes (including the ADR 0012 SQL sandbox in `AnalyzeMode::Summary`) on `Interactive` (`2s`). Task 1 updates both newly admitted tests directly, and Task 3 documents this exact wording in `docs/architecture/modularity.md` and `docs/runbooks/limits-and-freshness.md`. All other architectural seams from decision #3230 remain unchanged.
    - '{"approved_max_net_loc": 150, "reason": "Allow clean explicit budget.check() enforcement across lint main/worker lanes and conn.busy_timeout() calls per #3248/#3249"}'
    - '{"approved_max_net_loc": 40, "reason": "Docs+test-only task (0 prod Rust LOC): allow clean invariant/runbook documentation lines in modularity.md and limits-and-freshness.md"}'
    deferred_findings:
    - 'PF-011 T1 impl_review, non-blocking (found by code trace, not reproduced). LAST_EXPIRED_BUDGET (crates/acdd-index/src/db/paging.rs, QueryBudget::acquire/drop) is cleared only when a top-level budget starts. If a tighter nested budget expires, its error is handled inside a still-active outer budget, and a caller progress_handler then cancels a later query in that outer scope, from_anyhow would report the inner duration instead of None. Production code installs no progress_handler, so no live path reaches this today; an expired outer budget overwrites the record on drop. The matrix covers the cancel case only without a prior nested expiry. Also, the record is thread-local: when Wave 1 propagates budgets to lint worker lanes, classify the raw SQLite error on the lane thread, otherwise the hint loses its duration. Suggested fix if a caller-side cancel is ever added: clear the record when a nested budget is acquired, with one extra row in the existing matrix.'
    - 'PF-011 Task 1 arch review, non-blocking. (1) crates/acdd-index/src/db/paging.rs Drop for QueryBudget: the watchdog sets `fired` only after its own clock read shows deadline <= now, so `watchdog_fired || now >= deadline` equals `now >= deadline`. The Arc<AtomicBool>, WatchdogEntry and `fired` field can be removed with no behavior change. The blueprint asked for the flag, so this is not a build defect; Task 2 touches the same callers and can simplify it. (2) LAST_EXPIRED_BUDGET is cleared only when a top-level budget opens. If a tighter nested budget expires and its error is swallowed, a later external cancel under the same outer budget would report the nested duration. No production code installs a progress_handler or external interrupt today, so it is unreachable now. (3) Task 2 must consume all 13 limits.rs constants now reported by `acdd lint --categories all` as dead_tails.unused_public_api.'
    - 'Non-blocking test-coverage gap from impl_review round 2. lint_inherits_outer_workspace_scan_and_zero_budget_without_clamping (tests/core/reader_row_limits.rs) does not reach two of the five loaders named in INV-QUERY-BUDGET-INHERITANCE: with syntax/file_lines.rs or traversal/cycles.rs clamped back to Interactive the test still passed 10/10 runs each, because the one-line fixture has no oversized file and no rule that needs runtime import edges. Production code at both sites uses inherit_or correctly (checked by reading). If this fixture is extended later, add an oversized file and an import-cycle rule to the same test.'
    - 'PF-011 T3 arch_review, non-blocking (probed on the candidate fence helper outside the tree). (1) limits_ssot_violations_in_source misses renamed local constants in these shapes: `const LOCAL: Duration = Duration::from_secs(60)` passed to QueryBudget::with_duration in crates/acdd-index/src/db/ outside the deadline-fenced paths; `const MS: u64 = 5000` passed through busy_timeout(Duration::from_millis(MS)); the same u64-constant shape for PageRankConfig.budget and AST deadlines. No live site uses them, and every shape listed in the blueprint slice plus #3233 is rejected. INV-LIMITS-SINGLE-OWNER in modularity.md says the fence forbids "local budget/lock/parse timeout constants", which is wider than the fence. Follow-up: require limits:: or the parameterized probe in those arguments, or narrow the sentence to the named legacy constants. (2) modularity.md and limits-and-freshness.md say WorkspaceScan covers "full-workspace acdd lint"; evaluate_lint_uncached (lint/mod.rs:139) uses it as the fallback for targeted lint too. The pre-handoff documentation scan can drop "full-workspace".'
    - 'PF-011 T3 impl_review, non-blocking, adds to #3267 (probed on a scratch copy of the fence helper). Two numeric busy_timeout forms are also missed: conn.pragma_update(None, "busy_timeout", 5000) and "PRAGMA busy_timeout(5000)". Self::with_duration(conn, Duration::from_secs(2)) inside paging.rs is missed too, because the needle requires the QueryBudget:: prefix; that was the body of the removed QueryBudget::new. No live site uses these shapes and the slice does not list them. If #3267 is picked up, add them as rows in the same synthetic matrix.'
    - 'PF-011 integration_review, non-blocking follow-ups for a later milestone task. (1) macOS is unverified for this run: run_tests ran with SKIP_MACOS_SSH=1. Run ./scripts/test-macos-ssh.sh on the landed tree when the host is back. (2) Fence gaps from #3267/#3268 remain open: renamed local constants, pragma_update/"PRAGMA busy_timeout(N)", and Self::with_duration in paging.rs. A sweep of crates/ and src/ at HEAD found no live use. (3) #3257 remains open: the lint inheritance test does not reach syntax/file_lines.rs or traversal/cycles.rs; both use inherit_or by reading. (4) Stale wording: src/mcp/tools/dispatch.rs:399 (mirrored in docs/reference/mcp-tools.md:22) says "SQLite budget is 2 seconds" but lint and score use 60s; limits.rs QueryBudgetClass::WorkspaceScan doc comment says "full-workspace acdd lint" but targeted lint uses it too; crates/acdd-core/AGENTS.md:9 omits contracts/limits.'
    review_summary: 'chore(PF-011): handoff centralized operational limits registry and inherited SQLite query budgets'
  metrics_summary:
    decisions_count: 4
    deferred_findings_count: 6
    failed_traces: 2
    passed_traces: 10
    task_receipts_count: 3
    tasks_cancelled: 0
    tasks_completed: 3
    tasks_total: 3
    total_claims: 22
    total_review_cycles: 2
    total_traces: 12
---

# PF-011: Centralized operational limits registry and inherited SQLite query budgets

Operational timeouts and SQLite query budgets are currently scattered across dozens of files in `acdd-index`, `acdd-state`, and `src/`:

1. **2-second interactive cap applied to whole-workspace `acdd lint`**: `QueryBudget::new(conn)` (`crates/acdd-index/src/db/paging.rs:213`) hardcodes `Duration::from_secs(2)`. While `code_map_analyze` / `score` already raised its whole-workspace budget to `SCORE_QUERY_BUDGET_SECS = 60` (`crates/acdd-index/src/db/analyze/mod.rs:115`), `acdd lint` and its inner loaders (`lint/types/mod.rs`, `local_facts.rs`, `docs_lint.rs`, `file_lines.rs`, `traversal/cycles.rs`) still call `QueryBudget::new(conn)` (`2s`). Worse, `QueryBudget::with_duration` clamps nested budgets to `outer.min(req)`, so any inner `QueryBudget::new` shrinks even a `60s` outer deadline back to `2s`. On large repositories or loaded hosts, `acdd lint` repeatedly aborts with `sqlite3_interrupt()`.
2. **Scattered magic durations**: AST deadlines (`5s` in `ast_search.rs`, `2s` in `ast_pattern.rs` / `ast/search/budget.rs` / `special_case.rs`, `30s` in `ast/mod.rs`, `500ms` in `edit_pulse/rules.rs`), `PRAGMA busy_timeout` values (`5000`, `2000`, `100`, `10`), and lock timeouts (`30s` in `cache.rs`, `500ms` in `ref_cleanup.rs`) are duplicated with no single owner.
3. **Hardcoded error text**: `src/state_bridge/code_domain/command.rs:24` and `codemap_handle.rs:62` hardcode `"2-second SQLite budget"` / `"two second budget"` regardless of which budget actually fired.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../../adr/0001-crate-dag-and-layer-boundaries.md) | `INV-CORE-LEAF`: `crates/acdd-core/src/contracts/limits.rs` uses pure `std::time::Duration` with zero new crate dependencies; all workspace crates (`acdd-index`, `acdd-state`, `src/`) depend on `acdd-core`. |
| [ADR 0007](../../adr/0007-sqlite-code-map-concurrency-and-staged-publication.md) | Preserve read-only/writer `busy_timeout` and staged snapshot concurrency semantics while sourcing the exact durations from one registry. |
| [Modularity](../../architecture/modularity.md#single-owner-and-modularity-invariants) | `INV-SINGLE-OWNER`: one registry for operational query budgets, SQLite `busy_timeout`, and lock timeouts; zero duplicate local constants. |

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
target: Create the single operational limits registry in crates/acdd-core/src/contracts/limits.rs, upgrade QueryBudget in paging.rs with QueryBudgetClass and inherit_or inheritance semantics, replace hardcoded 2-second budget messages with active-budget diagnostics, and prove inheritance and formatting in tests/core/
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
tags:
- default
invariants:
- 'INV-LIMITS-SINGLE-OWNER: All query budget classes and operational timeout constants live in `crates/acdd-core/src/contracts/limits.rs` (`INV-CORE-LEAF`).'
- 'INV-QUERY-BUDGET-INHERITANCE: `QueryBudget::inherit_or` preserves an active outer `WorkspaceScan` deadline rather than clamping it to `Interactive` (`2s`).'
- 'INV-BUDGET-DIAGNOSTIC-HONEST: `OperationInterrupted` and `budget_exhaustion_hint` reflect the active budget duration rather than a hardcoded `"2-second"` string.'
acceptance_criteria:
- 'AC-1: GIVEN nested `WorkspaceScan` -> `inherit_or(Interactive)` vs. direct `inherit_or(Interactive)`, THEN nested inherits the outer `60s` deadline while direct enforces `2s`; GIVEN an exhausted budget error, THEN `budget_exhaustion_hint` reports the active budget duration.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: core-limits-module
  title: Add crates/acdd-core/src/contracts/limits.rs with QueryBudgetClass and sqlite/lock/ast timeout constants
  status: completed
  evidence: Added crates/acdd-core/src/contracts/limits.rs (exported via contracts/mod.rs) with QueryBudgetClass, format_budget_duration, and grouped sqlite/locks/ast constants; INV-CORE-LEAF preserved.
- subtask_ref: query-budget-inheritance-and-diagnostics
  title: Upgrade QueryBudget with for_class/inherit_or and active-class tracking, and format honest budget exhaustion diagnostics
  status: completed
  evidence: Upgraded QueryBudget in paging.rs with for_class/inherit_or and watchdog fired telemetry, migrated count/collect_rows to inherit_or(Interactive), upgraded IndexError::OperationInterrupted to typed QueryInterrupt (removed dead tail is_operation_interrupted), and updated budget_exhaustion_hint/mcp response.rs for honest active-budget diagnostics.
- subtask_ref: budget-inheritance-tests
  title: Add table-driven unit/core tests for QueryBudgetClass inheritance, clamping behavior, and dynamic exhaustion hints
  status: completed
  evidence: Added query_budget_class_inheritance_clamping_and_diagnostics_matrix in tests/core/reader_row_limits.rs, expanded mcp/response.rs unit matrix, and updated overview_and_pagerank.rs & mcp_limits.rs to assert honest 0ms/2s diagnostics. Scoped tests and commitment_integrity passed.
receipt:
  run_id: PF-011-centralized-o-20261225115048-4096803-1
  node_cursor: root:centralized-limits-registry.deliver
  gate_id: deliver
  worker_id: pf011-t1-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 1052899d0b73bfb7e8b4df5156d4320e29191d03
  committed_oid: dc078ed7f4938778e1f32d249b71d13204287916
  accepted_at: 2026-12-25T12:39:40.301Z
  need_proofs:
    centralized-limits-registry.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-core/src/contracts/limits.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/limits.rs:21 — new public callable `duration`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/limits.rs:31 — new public callable `label`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/limits.rs:42 — new public callable `format_budget_duration`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/codemap_handle.rs:20 — new public callable `with_budget`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/codemap_handle.rs:149 — new public callable `operation_interrupt`'
        - '[xray.cochange] untouched sibling ''tests/query_context/diagnostics_and_source/diagnostics_and_source_preview.rs'' relates to ''tests/query_context/diagnostics_and_source/overview_and_pagerank.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/query_context/diagnostics_and_source/analyze_modes.rs'' relates to ''tests/query_context/diagnostics_and_source/overview_and_pagerank.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/query_context/ranking_and_coverage/test_mapping.rs'' relates to ''tests/query_context/diagnostics_and_source/overview_and_pagerank.rs'' (9 shared commits/callees)'
        execution_digest_salt: index_generation=c991591b28b7160a9b3432129438787774a946e4682c4a6d5afdac9c8c7f3bbf;live_files_digest=8db8fb6884bc8521dbee970ddde027a721b4c2880c8ab213b8aa0ce4405480fa
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LIMITS-SINGLE-OWNER: All query budget classes and operational timeout constants live in `crates/acdd-core/src/contracts/limits.rs` (`INV-CORE-LEAF`).'
      - 'INV-QUERY-BUDGET-INHERITANCE: `QueryBudget::inherit_or` preserves an active outer `WorkspaceScan` deadline rather than clamping it to `Interactive` (`2s`).'
      - 'INV-BUDGET-DIAGNOSTIC-HONEST: `OperationInterrupted` and `budget_exhaustion_hint` reflect the active budget duration rather than a hardcoded `"2-second"` string.'
      verified: []
    review_summary: 'feat(limits): add centralized operational limits registry and inherited query budgets'
```

- **Wave**: `0` | **Budget**: `~150` net production LOC. Keep `QueryBudget::new` temporarily as `#[cfg(test)]` or migrate in Task 2 only if compilation requires it; prefer keeping `QueryBudget::new` delegating to `inherit_or(conn, Interactive)` during Task 1 if needed for clean green compilation before Task 2 deletes it completely.
- **Negative boundaries**: Do not edit `.acdd/lint/**`, `Cargo.toml`, or `docs/adr/**`. Keep `crates/acdd-core/src/` at 14 entries (place `limits.rs` inside `crates/acdd-core/src/contracts/`).

### task: migrate-query-and-sqlite-timeouts

```yaml
task_ref: migrate-query-and-sqlite-timeouts
target: Migrate all SQLite query budgets, AST search timeouts, PRAGMA busy_timeout values, and lock timeouts across acdd-index and acdd-state onto acdd_core::contracts::limits, open WorkspaceScan (60s) at full-workspace lint entrypoints, and delete legacy QueryBudget::new
scope:
- crates/acdd-index/src/db/
- crates/acdd-index/src/ast/
- crates/acdd-state/src/store/sqlite/
- crates/acdd-state/src/git_ops/ref_cleanup.rs
- tests/core/
depends_on:
- centralized-limits-registry
tags:
- default
invariants:
- 'INV-LIMITS-SINGLE-OWNER: Zero local query-budget or `PRAGMA busy_timeout` magic numbers remain in `acdd-index/src/db/`, `acdd-index/src/ast/`, or `acdd-state/src/store/sqlite/`.'
- 'INV-QUERY-BUDGET-INHERITANCE: Full-workspace `acdd lint` opens `QueryBudgetClass::WorkspaceScan` (`60s`), and inner loaders (`lint/types/mod.rs`, `local_facts.rs`, `docs_lint.rs`, `file_lines.rs`, `traversal/cycles.rs`) inherit it via `QueryBudget::inherit_or`.'
acceptance_criteria:
- 'AC-2: GIVEN every query budget, AST deadline, SQLite `busy_timeout`, and lock timeout site across `acdd-index` and `acdd-state`, WHEN migrated onto `acdd_core::contracts::limits` and `QueryBudget::new` is deleted, THEN `acdd lint` runs under `WorkspaceScan` (`60s`), interactive queries stay `Interactive` (`2s`), and all scoped/core tests pass.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: lint-and-analyze-workspace-budgets
  title: Open WorkspaceScan in lint/analyze entrypoints, switch all inner loaders and interactive queries to inherit_or/for_class, and delete QueryBudget::new and SCORE_QUERY_BUDGET_SECS
  status: completed
  evidence: Opened WorkspaceScan in evaluate_lint_uncached, propagated active_snapshot/attach_inherited across lint/registry.rs worker lanes with worker-thread IndexError classification, updated score/collect.rs to pass WorkspaceScan to PageRankConfig, migrated all 21 QueryBudget::new sites and analyze/mod.rs to inherit_or/for_class, and deleted QueryBudget::new, SCORE_QUERY_BUDGET_SECS, and 1-arg IndexError::within_budget.
- subtask_ref: ast-sqlite-and-lock-timeouts
  title: Route AST deadlines, PRAGMA busy_timeout values, and cache/ref_cleanup lock timeouts through acdd_core::contracts::limits
  status: completed
  evidence: Migrated all SQLite busy_timeout sites (reader/open, reader/linked_facts, writer/mod, writer/delta, state/store/sqlite/{mod,backup}), AST deadlines (ast_search, ast_pattern, edit_pulse/rules:356, ast/parse, ast/search/budget, ast/visitor/special_case), and lock timeouts (db/cache, git_ops/ref_cleanup) onto acdd_core::contracts::limits; cargo check -p acdd-index --no-default-features and acdd lint limits.rs (0 violations) passed.
- subtask_ref: lint-budget-regression-test
  title: Add a core seam test proving lint inner loaders inherit the outer WorkspaceScan deadline without 2-second clamping
  status: completed
  evidence: Added lint_inherits_outer_workspace_scan_and_zero_budget_without_clamping in tests/core/reader_row_limits.rs; reader_row_limits (6/6), arch_lint (50/50), and state_integration (167/167) passed.
receipt:
  run_id: PF-011-centralized-o-20261225115048-4096803-1
  node_cursor: root:migrate-query-and-sqlite-timeouts.deliver
  gate_id: deliver
  worker_id: pf011-t2-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 6b9060a6d1127e72cca4bb88974946fef02f9cc4
  committed_oid: 2a5810371cf8f6d04245e1119e94d94bebe300ca
  accepted_at: 2026-12-25T13:47:47.642Z
  need_proofs:
    migrate-query-and-sqlite-timeouts.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/eval.rs'' relates to ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' (17 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/ast/mod.rs'' relates to ''crates/acdd-index/src/ast/parse.rs'' (16 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/facade/overlay.rs'' relates to ''crates/acdd-index/src/db/writer/delta.rs'' (15 shared commits/callees)'
        execution_digest_salt: index_generation=2132a95a44fd51886b1e1d0307c609353ca79be3eee9dd7c01ab41a1cc211dbe;live_files_digest=e3e3efe786fddb6144149cde743b111f998c8f522bd123a13423baef22b2b6ad
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LIMITS-SINGLE-OWNER: Zero local query-budget or `PRAGMA busy_timeout` magic numbers remain in `acdd-index/src/db/`, `acdd-index/src/ast/`, or `acdd-state/src/store/sqlite/`.'
      - 'INV-QUERY-BUDGET-INHERITANCE: Full-workspace `acdd lint` opens `QueryBudgetClass::WorkspaceScan` (`60s`), and inner loaders (`lint/types/mod.rs`, `local_facts.rs`, `docs_lint.rs`, `file_lines.rs`, `traversal/cycles.rs`) inherit it via `QueryBudget::inherit_or`.'
      verified: []
    review_summary: 'refactor(limits): migrate query budgets, AST deadlines, and SQLite timeouts to central registry'
```

- **Wave**: `1` | **Budget**: `~80` net production LOC (mostly 1-for-1 replacements and deletions of local constants).
- **Negative boundaries**: Do not change any behavioral threshold other than giving full-workspace `acdd lint` `WorkspaceScan (60s)` matching `score`/`analyze` (interactive MCP queries remain `2s`, `edit_pulse` remains `500ms`, `busy_timeout` values remain unchanged). Keep `--no-default-features` (`acdd-index` without `lint`) compiling cleanly.

### task: enforce-limits-ssot-and-docs

```yaml
task_ref: enforce-limits-ssot-and-docs
target: Add a commitment_integrity architectural fence preventing raw query budgets or unowned PRAGMA busy_timeout literals outside acdd-core limits, and document the centralized limits registry in modularity.md and limits-and-freshness.md
scope:
- tests/commitment_integrity/
- docs/architecture/modularity.md
- docs/runbooks/limits-and-freshness.md
depends_on:
- migrate-query-and-sqlite-timeouts
tags:
- default
invariants:
- 'INV-LIMITS-SINGLE-OWNER: Enforced continuously by `tests/commitment_integrity`.'
acceptance_criteria:
- 'AC-3: GIVEN the new commitment fence and updated docs, WHEN `cargo test --test commitment_integrity`, `acdd docs check`, `acdd validate`, and `acdd lint --categories all` run, THEN all pass with 0 violations.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: limits-ssot-commitment-fence
  title: Add a structural SSOT fence in tests/commitment_integrity/state_boundaries/single_owner_fences.rs blocking raw QueryBudget::new, local query budget constants, and unowned busy_timeout literals
  status: completed
  evidence: Added INV-LIMITS-SINGLE-OWNER structural fence and 16-case synthetic matrix in tests/commitment_integrity/state_boundaries/single_owner_fences.rs (435 LOC); cargo test --test commitment_integrity passed (15/15).
- subtask_ref: limits-registry-docs
  title: Document the centralized operational limits registry and QueryBudgetClass inheritance in docs/architecture/modularity.md and docs/runbooks/limits-and-freshness.md
  status: completed
  evidence: Documented INV-LIMITS-SINGLE-OWNER, INV-QUERY-BUDGET-INHERITANCE, and INV-BUDGET-DIAGNOSTIC-HONEST in docs/architecture/modularity.md and updated docs/runbooks/limits-and-freshness.md; docs check, validate, and website/build.sh --check all exited 0.
receipt:
  run_id: PF-011-centralized-o-20261225115048-4096803-1
  node_cursor: root:enforce-limits-ssot-and-docs.deliver
  gate_id: deliver
  worker_id: pf011-t3-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 268fdcf0d9ff64be1e1e81d23c4ca56714fc6539
  committed_oid: 34febe6c9d7c5c07790e75e83ee99187666428d4
  accepted_at: 2026-12-25T14:03:38.579Z
  need_proofs:
    enforce-limits-ssot-and-docs.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''tests/commitment_integrity/state_boundaries/crate_and_bridge.rs'' relates to ''tests/commitment_integrity/state_boundaries/single_owner_fences.rs'' (3 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/commitment_integrity/state_boundaries/host_isolation_fences.rs'' relates to ''tests/commitment_integrity/state_boundaries/single_owner_fences.rs'' (3 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''docs/reference/tasks.md'' relates to ''docs/runbooks/limits-and-freshness.md'' (2 shared commits/callees)'
        execution_digest_salt: index_generation=5221698c27b17adb84f26b13276dea92c9affa497291358d73aa123e5845bc86;live_files_digest=e6a5aeec2c1ed7e6ab9dcc08ce24878d6f677cff5eacdf94fece334901093a80
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LIMITS-SINGLE-OWNER: Enforced continuously by `tests/commitment_integrity`.'
      verified: []
    review_summary: 'test(limits): enforce centralized limits SSOT fence and document query budget classes'
```

- **Wave**: `2` | **Budget**: `0` net production LOC (test fence + docs only).

## Verification

`acdd validate && acdd docs check && acdd lint --categories all`, plus `cargo test --workspace --all-targets` and `cargo check -p acdd-index --no-default-features`.
