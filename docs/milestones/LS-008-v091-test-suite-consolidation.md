---
id: LS-008-v091-test-suite-consolidation
title: "Consolidate the v0.9.1 test-suite growth"
doc_type: contract
status: planned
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
---

# LS-008: Consolidate the v0.9.1 test-suite growth

`v0.9.1` grew the suite from 1076 to 1189 tests and by ~14K test LOC. Much of the growth is review-fix bloat: one test row per reviewer edge case across the `LN-005`, `AR-008`, `AR-009`, and `LS-007` review and polish rounds, which `test-suite-rules` forbids (fix the root mechanism; at most one row for a genuinely missing boundary). This milestone applies the `test-suite-rules` refactoring order to that growth before the `v0.9.1` release.

## Tasks in this milestone

### task: consolidate-v091-tests

```yaml
task_ref: consolidate-v091-tests
target: "Inventory the tests added or grown since v0.9.0, classify reachability (KEEP defensive | REWRITE | REMOVE), fold per-finding rows and duplicate fixture setups into existing contract matrices and shared harnesses, split >1500-line test monoliths along domain seams, record old test -> retained seam, and end with fewer tests and less test LOC than at milestone start"
subtasks:
  - subtask_ref: state-and-inline-tests
    title: "Consolidate/split crates/acdd-state/tests/, crates/acdd-state/src/harness.rs inline #[cfg(test)], and src/ + crates/*/src/ inline tests below 1500 LOC (disjoint from tests/)"
  - subtask_ref: acdd-and-mcp-tests
    title: "Consolidate/split tests/acdd/ and tests/mcp/ below 1500 LOC (disjoint dirs; keep tests/mcp/cli.rs, tests/common, and root tests/*.rs intact until finalize-inventory-and-docs)"
  - subtask_ref: core-query-linker-tests
    title: "Consolidate/split tests/{core,incremental,commitment_integrity,query_context,linker,receivers,languages,framework_manifests}/ below 1500 LOC"
  - subtask_ref: finalize-inventory-and-docs
    title: "Sequential rollup: update tests/*.rs roots if split, verify 0 UNCERTAIN, <1500 LOC/file, baseline vs HEAD counts, old->retained map, reconcile 800-1600 rule in TESTS.md & tests/AGENTS.md"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - tests/
  - crates/acdd-state/tests/
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - TESTS.md
status: planned
```

- **Wave**: `0` | **Budget**: production LOC unchanged; test LOC net-negative. Edits under `crates/*/src/` and `src/` are limited to inline `#[cfg(test)]` modules. Block closure while any classification stays `UNCERTAIN`.

### task: speed-up-slow-tests

```yaml
task_ref: speed-up-slow-tests
target: "Replace wall-clock sleeps with readiness signals and explicit deadlines, move subprocess/Git/worktree fixtures that prove no process or isolation contract in-process on shared base state, and cut the mcp and languages binary run times"
subtasks:
  - subtask_ref: mcp-cli-and-transport
    title: "Run before languages-and-manifests & core-acdd-and-state: move non-isolation CLI/MCP fixtures in tests/{common/{mod,cli,mcp_client,workspace}.rs,mcp.rs,mcp/} in-process and replace fixed sleeps"
  - subtask_ref: languages-and-manifests
    title: "After mcp-cli-and-transport (tests/common read-only): replace unnecessary cold disk builds in tests/{languages,framework_manifests}/ with in-memory harnesses or shared OnceLock<PersistedSnapshot>"
  - subtask_ref: core-acdd-and-state
    title: "After mcp-cli-and-transport (tests/common read-only): move non-isolation tests in tests/{core,query_context,acdd}/ and crates/acdd-state/tests/ in-process or to shared state and readiness waits"
  - subtask_ref: timings-leaks-and-docs
    title: "Sequential rollup: verify full suite green, measure mcp/languages/state_integration/core speedups vs baseline, check /tmp leaks==0, update TESTS.md"
contract_revision: 1
depends_on:
  - consolidate-v091-tests
tags: [default]
scope:
  - tests/
  - crates/acdd-state/tests/
  - TESTS.md
status: planned
```

- **Wave**: `1` | **Budget**: production LOC unchanged; test LOC net-negative. Baseline from the `AR-009` `run_tests` (Linux): `mcp` 190 tests ~92 s, `languages` 270 tests ~56 s, `state_integration` 67 tests ~34 s, `core` 148 tests ~23 s. The 27 sleeps sit in `tests/acdd/swarm.rs`, `tests/common/mcp_client.rs`, `tests/common/workspace.rs`, `tests/core/debug_logging.rs`, `tests/mcp/cli_roots.rs`, `tests/mcp/installer.rs`, `tests/mcp/transport.rs`, and `tests/query_context/diagnostics_and_source.rs`; about 285 process/Git spawns exist across the test tree. Keep child processes only where process lifecycle, signals, timeouts, IPC transport, or physical isolation is the contract.
