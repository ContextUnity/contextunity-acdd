---
id: LS-008-v091-test-suite-consolidation
title: Consolidate the v0.9.1 test-suite growth
doc_type: contract
status: completed
depends_on:
- LS-007-cognitive-complexity-staged-remediation
guidance:
  hitl: pro
owners:
- tests/
- crates/acdd-state/tests/
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- TESTS.md
- ROADMAP.md
- CHANGELOG.md
- docs/milestones/LS-008-v091-test-suite-consolidation.md
invariants:
- 'INV-TESTS-PROVE-CONTRACTS: Every retained test proves an observable contract through its narrowest real production seam; a removed test maps to a retained seam that rejects the same contract-breaking mutation.'
- 'INV-PRODUCTION-UNTOUCHED: Production code does not change; only test code, inline `#[cfg(test)]` modules, and test harnesses move or shrink.'
acceptance_criteria:
- 'AC-01: GIVEN the tests added or grown since `v0.9.0` (1076 tests and ~143K test LOC at `v0.9.0`; 1189 tests and ~157K at the start of this milestone) and oversized test monoliths (`tests/acdd/swarm.rs`, `tests/core/arch_lint.rs`, `usecases_queries_lifecycle.rs`), WHEN `consolidate-v091-tests` completes, THEN per-finding review rows and duplicate fixture setups are folded into existing contract matrices and shared harnesses, oversized test files are split along domain seams below `1500` lines (ready for `LS-009` `syntax.test_file_lines_exceeded` enforcement), each removal is recorded as `old test -> retained seam`, and the total test count and test LOC end below the milestone-start baseline.'
- 'AC-02: GIVEN tests that wait with wall-clock sleeps or spawn processes, Git repositories, or worktrees without proving a process, transport, timeout, or isolation contract, WHEN `speed-up-slow-tests` completes, THEN sleeps are replaced by readiness signals with explicit deadlines, those fixtures run in-process on shared base state built once, and the `mcp` and `languages` test binaries run measurably faster on Linux and macOS with the full suite green and zero leaked temporary directories.'
required_skills:
- acdd
- test-suite-rules
closure:
  status: completed
  closed_at: 2026-12-16T15:48:55.350Z
  target_base: dev
  target_base_commit: b97d95fe7b4bc621b511c7121e74c73216562674
  task_receipts:
    consolidate-v091-tests:
      run_id: LS-008-v091-test-sui-20261216114935-1066353-1
      node_cursor: root:consolidate-v091-tests.deliver
      gate_id: deliver
      worker_id: deliver-wave0
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 302d5529841ad4842079ce1ee49912e1b1db3a67
      committed_oid: 76e1388a1912af05f737fa7c394557af726fb240
      accepted_at: 2026-12-16T13:16:30.775Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
        review_summary: Verified candidate tree 302d5529841ad4842079ce1ee49912e1b1db3a67 matches accepted build, impl_review, and arch_review receipts; all changes stay within admitted scope and INV-PRODUCTION-UNTOUCHED holds.
    speed-up-slow-tests:
      run_id: LS-008-v091-test-sui-20261216114935-1066353-1
      node_cursor: root:speed-up-slow-tests.deliver
      gate_id: deliver
      worker_id: deliver-wave1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 5bc31d560ef0f3a7823847ffc4324e875dc027b6
      committed_oid: 9e58d008f082324640ea58ff40e99d5dccd8be82
      accepted_at: 2026-12-16T15:14:05.584Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
        review_summary: Verified candidate tree 5bc31d560ef0f3a7823847ffc4324e875dc027b6 matches accepted build, impl_review (impl-reviewer-wave1), and arch_review (arch-reviewer-wave1-r3) receipts; all changes stay within admitted scope (tests/, crates/acdd-state/tests/, TESTS.md) and INV-PRODUCTION-UNTOUCHED holds.
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - '{"decision":"design_a_two_wave_subtask_decomposition","selected":"Design A: Keep two AC-aligned wave tasks (consolidate-v091-tests Wave 0 -> speed-up-slow-tests Wave 1) partitioned into disjoint-scope subtasks plus sequential rollup subtasks, keeping production code untouched (INV-PRODUCTION-UNTOUCHED) by reusing existing test-only/in-process seams (invalidate_mcp_connection_cache, run_argv_with_writer, in_process_server, RunHarness::in_memory, ExtractorHarness, VirtualWorkspace, OnceLock<PersistedSnapshot>).","rejected":"Design B: Split into 6+ parallel top-level wave tasks per binary/crate or add production test-mode TTL hooks in src/mcp/server/admission.rs. Rejected because multi-task top-level splits cause TASK_SCOPE_CONFLICT across TESTS.md/tests/common/root binary files and fragment global <1189 test / <157K LOC rollup verification, while production hooks violate INV-PRODUCTION-UNTOUCHED when existing test-support seams suffice."}'
    deferred_findings:
    - 'Non-blocking follow-up (owner: tests/commitment_integrity/): tests/commitment_integrity/state_boundaries.rs is 864 LOC (pre-existing at HEAD; only pub(super) fn collect_rs_files changed in Wave 0), exceeding the < 500-LOC rule restated in TESTS.md and tests/AGENTS.md. Consider splitting along domain seams in a follow-up cleanup.'
    - 'Non-blocking arch_review follow-ups (for speed-up-slow-tests / root:polish): (1) crates/acdd-state/src/harness.rs::tests::cas_transitions_pagination_and_worktree_resolution_matrix (in-memory) and crates/acdd-state/tests/state_integration/sqlite.rs::disk_security_read_only_zero_create_and_backup_reconciliation_matrix assert global /tmp/contextunity-test-* equality via duplicated count_contextunity_temp_dirs() helpers (kept in harness.rs to preserve docs/architecture/test-harness.md:29 citation); when another test process runs concurrently in /tmp, the in-memory test can race (observed 20 != 15 and 28 != 27 while parallel cargo test --test languages ran; passed 25/25 and 74/74 once isolated). Recommend updating docs/architecture/test-harness.md in root:polish and removing global-/tmp assertions from parallel unit tests. (2) Minor post-cargo-fmt line-count drift in scratch .acdd/tmp/ logs (wave0_consolidation_inventory.md lists installer.rs 690L vs 720L, test_read.rs 166L vs 170L, context/tests/ +1,807 vs 1,801L; older subtask notes list harness.rs 1,281 vs 1,297L and test_read.rs 20 vs 170L) and consecutive assert!(!spec_rs.is_empty()) at tests/commitment_integrity/spec_boundaries.rs:159-163.'
    - 'Non-blocking follow-up (#1858 unit-test half): Wave 1 cleanly moved the integration check in crates/acdd-state/tests/state_integration/{sqlite.rs,common.rs} off global /tmp onto scoped tempdir (!tmp_path.exists()), while the out-of-scope production/doc half in crates/acdd-state/src/harness.rs:1280-1296 (global /tmp scan) and docs/architecture/test-harness.md:29 remains deferred for root:polish or a follow-up outside INV-PRODUCTION-UNTOUCHED.'
    - 'Non-blocking follow-ups from integration_review (owner: docs/architecture/test-harness.md & crates/acdd-state/src/harness.rs): (1) docs/architecture/test-harness.md:93,95 still mention ''>1,500–2,000 lines'' and ''800–1,600 lines'' even though line 32 defers placement rules to tests/AGENTS.md and TESTS.md:183 + tests/AGENTS.md:90-99 were reconciled to ''>= 1,500'' / ''800–1,499'' / ''strictly < 1,500 lines'' (consider aligning lines 93,95 in pre-handoff doc scan or LS-009). (2) As tracked in #1858/#1862, crates/acdd-state/src/harness.rs:1281 still calls global count_contextunity_temp_dirs() inside an in-memory unit test (preserved per INV-PRODUCTION-UNTOUCHED / test-harness.md:29 citation); retire when updating harness tests under LS-009.'
    review_summary: 'Completed LS-008 terminal handoff: verified consolidate-v091-tests (76e1388a), speed-up-slow-tests (9e58d008), polish (158951e8), post-polish run_tests (Linux 1153 & macOS 1148 green, 0 tmp leaks), integration_review pass, and pre-handoff retrospective RETRO-012.'
  metrics_summary:
    decisions_count: 1
    deferred_findings_count: 4
    failed_traces: 1
    passed_traces: 9
    task_receipts_count: 2
    tasks_cancelled: 0
    tasks_completed: 2
    tasks_total: 2
    total_claims: 26
    total_review_cycles: 3
    total_traces: 10
---

# LS-008: Consolidate the v0.9.1 test-suite growth

`v0.9.1` grew the suite from 1076 to 1189 tests and by ~14K test LOC. Much of the growth is review-fix bloat: one test row per reviewer edge case across the `LN-005`, `AR-008`, `AR-009`, and `LS-007` review and polish rounds, which `test-suite-rules` forbids (fix the root mechanism; at most one row for a genuinely missing boundary). This milestone applies the `test-suite-rules` refactoring order to that growth before the `v0.9.1` release.

## Tasks in this milestone

### task: consolidate-v091-tests

```yaml
task_ref: consolidate-v091-tests
target: Inventory the tests added or grown since v0.9.0, classify reachability (KEEP defensive | REWRITE | REMOVE), fold per-finding rows and duplicate fixture setups into existing contract matrices and shared harnesses, split >1500-line test monoliths along domain seams, record old test -> retained seam, and end with fewer tests and less test LOC than at milestone start
scope:
- tests/
- crates/acdd-state/tests/
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- TESTS.md
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: state-and-inline-tests
  title: 'Consolidate and split crates/acdd-state/tests/ and inline src/ + crates/*/src/ #[cfg(test)] modules below 1500 LOC (disjoint from tests/)'
  status: completed
  evidence: 'Split all 8 >=1500-LOC targets in crates/acdd-state and inline #[cfg(test)], consolidated -20 tests into matrices, 0 non-test prod LOC changed, clippy + lib + state_integration green (.acdd/tmp/state-and-inline-tests_audit.md)'
- subtask_ref: acdd-and-mcp-tests
  title: Consolidate and split tests/acdd/ and tests/mcp/ below 1500 LOC (disjoint dirs; keep tests/common and root tests/*.rs for final rollup)
  status: completed
  evidence: Split all 5 >=1500-LOC targets in tests/acdd and tests/mcp (keeping tests/mcp/cli.rs untouched), consolidated -43 tests into matrices, 0 lint errors/clones/dead_tails, clippy + acdd(93) + mcp(147) green (.acdd/tmp/acdd-and-mcp-tests_audit.md)
- subtask_ref: core-query-linker-tests
  title: Consolidate and split tests/{core,incremental,commitment_integrity,query_context,linker,receivers,languages,framework_manifests}/ below 1500 LOC
  status: completed
  evidence: Split all 5 >=1500-LOC targets in tests/{core,query_context,linker,...}, consolidated -46 tests into matrices, 0 lint errors, clippy + core(123) + query_context(73) + linker(81) + languages(268) + commitment_integrity(12) green (.acdd/tmp/core-query-linker-tests_audit.md)
- subtask_ref: finalize-inventory-and-docs
  title: 'Sequential rollup: update tests/*.rs roots if split, verify 0 UNCERTAIN, <1500 LOC/file, <1189 tests/<157K LOC, old->retained map, TESTS.md, tests/AGENTS.md'
  status: completed
  evidence: 'Reconciled TESTS.md, tests/AGENTS.md, tests/acdd/AGENTS.md to <1500 LOC; verified 0 files >=1500 LOC, 1070 compiled tests (<1189), 1149 #[test] attrs (-90 vs HEAD), 155572 external LOC (-470 vs HEAD), 0 lint errors, 0 /tmp leaks (.acdd/tmp/wave0_consolidation_inventory.md)'
receipt:
  run_id: LS-008-v091-test-sui-20261216114935-1066353-1
  node_cursor: root:consolidate-v091-tests.deliver
  gate_id: deliver
  worker_id: deliver-wave0
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 302d5529841ad4842079ce1ee49912e1b1db3a67
  committed_oid: 76e1388a1912af05f737fa7c394557af726fb240
  accepted_at: 2026-12-16T13:16:30.775Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    review_summary: Verified candidate tree 302d5529841ad4842079ce1ee49912e1b1db3a67 matches accepted build, impl_review, and arch_review receipts; all changes stay within admitted scope and INV-PRODUCTION-UNTOUCHED holds.
```

- **Wave**: `0` | **Budget**: production LOC unchanged; test LOC net-negative. Edits under `crates/*/src/` and `src/` are limited to inline `#[cfg(test)]` modules. Block closure while any classification stays `UNCERTAIN`.

### task: speed-up-slow-tests

```yaml
task_ref: speed-up-slow-tests
target: Replace wall-clock sleeps with readiness signals and explicit deadlines, move subprocess/Git/worktree fixtures that prove no process or isolation contract in-process on shared base state, and cut the mcp and languages binary run times
scope:
- tests/
- crates/acdd-state/tests/
- TESTS.md
depends_on:
- consolidate-v091-tests
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: mcp-cli-and-transport
  title: Move non-isolation CLI/MCP fixtures in tests/{common/{cli,mcp_client,workspace}.rs,mcp.rs,mcp/} in-process and replace fixed sleeps/polling waits
  status: completed
  evidence: Routed tests/common/cli.rs in-process via run_argv_with_writer (with Output status/stderr reconstruction), replaced both 5100ms sleeps in tests/mcp.rs with invalidate_mcp_connection_cache, kept env-var cache tests on mcp_client::run_cli; cargo test --test mcp passed 190/190.
- subtask_ref: languages-and-manifests
  title: Replace unnecessary cold disk builds in tests/{languages,framework_manifests}/ with in-memory harnesses or shared OnceLock snapshots
  status: completed
  evidence: Added index_in_memory in tests/languages/harness.rs, migrated pure-query vue_runtime/nuxt/django_templates tests off PersistedWorkspaceHarness, and pruned redundant renamed/overflow delta replays; cargo test --test languages 268/268 passed (87.62s -> 52.31s), clippy 0 warnings, 0 tmp leaks.
- subtask_ref: core-acdd-and-state
  title: Move non-isolation tests in tests/{core,query_context,acdd}/ and crates/acdd-state/tests/ in-process or to shared state and readiness waits
  status: completed
  evidence: 'Fixed #1858 global /tmp race in state_integration/sqlite.rs, routed docs_check/allow_baseline/diff_scoped_lint/live_edit/roadmap CLIs in-process, reduced polling sleeps in debug_logging/overview_and_pagerank/swarm; core 30.19s->19.37s (141/141), query_context 80/80, state_integration 8.42s->5.44s (74/74), acdd 8.75s->7.57s (92/93 pending cli.rs exit-code fix).'
- subtask_ref: timings-leaks-and-docs
  title: 'Sequential rollup: verify full suite green, measure mcp/languages/state_integration/core speedups vs baseline, check /tmp leaks==0, update TESTS.md'
  status: completed
  evidence: 'Verified full suite green: mcp 190/190 (60.08s vs 92s AR-009), languages 268/268 (50.78s vs 56s AR-009 / 87.62s pre-Wave1), core 141/141 (18.96s vs 23s AR-009 / 30.19s pre-Wave1), query_context 80/80 (7.49s), acdd 93/93 (7.70s), linker 94/94 (3.07s), commitment_integrity 12/12 (4.43s), state_integration 74/74 (7.75s vs 34s AR-009). /tmp/contextunity-test-* BEFORE=8 == AFTER=8 (0 leaks). Updated TESTS.md (+7 lines), cargo fmt --check, cargo clippy -D warnings, and acdd lint/duplicates/dead_tails all clean (0).'
receipt:
  run_id: LS-008-v091-test-sui-20261216114935-1066353-1
  node_cursor: root:speed-up-slow-tests.deliver
  gate_id: deliver
  worker_id: deliver-wave1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 5bc31d560ef0f3a7823847ffc4324e875dc027b6
  committed_oid: 9e58d008f082324640ea58ff40e99d5dccd8be82
  accepted_at: 2026-12-16T15:14:05.584Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    review_summary: Verified candidate tree 5bc31d560ef0f3a7823847ffc4324e875dc027b6 matches accepted build, impl_review (impl-reviewer-wave1), and arch_review (arch-reviewer-wave1-r3) receipts; all changes stay within admitted scope (tests/, crates/acdd-state/tests/, TESTS.md) and INV-PRODUCTION-UNTOUCHED holds.
```

- **Wave**: `1` | **Budget**: production LOC unchanged; test LOC net-negative. Baseline from the `AR-009` `run_tests` (Linux): `mcp` 190 tests ~92 s, `languages` 270 tests ~56 s, `state_integration` 67 tests ~34 s, `core` 148 tests ~23 s. The 27 sleeps sit in `tests/acdd/swarm.rs`, `tests/common/mcp_client.rs`, `tests/common/workspace.rs`, `tests/core/debug_logging.rs`, `tests/mcp/cli_roots.rs`, `tests/mcp/installer.rs`, `tests/mcp/transport.rs`, and `tests/query_context/diagnostics_and_source.rs`; about 285 process/Git spawns exist across the test tree. Keep child processes only where process lifecycle, signals, timeouts, IPC transport, or physical isolation is the contract.
