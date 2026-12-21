---
id: PF-008-no-io-in-loop-score-coverage-and-log-retention
title: "Eliminate PERF-NO-IO-IN-LOOP N+1 sites, promote rule to error, fix Performance score coverage, and cap debug log retention"
spec: contract
status: planned
depends_on:
  - PF-007-worktree-delta-overlays-build-diet-and-throughput
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/reader/
  - crates/acdd-state/src/store/
  - crates/acdd-state/src/usecases/
  - src/cli/
  - src/mcp/
  - src/state_bridge/
  - src/telemetry.rs
  - .acdd/lint/rules.yaml
  - .acdd/lint/allow.yaml
  - tests/acdd/
  - tests/core/
  - tests/mcp/
  - tests/query_context/
  - crates/acdd-state/tests/state_integration/
  - docs/architecture/
  - docs/reference/
  - docs/milestones/PF-008-no-io-in-loop-score-coverage-and-log-retention.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: Every workspace call path satisfies `PERF-NO-IO-IN-LOOP` at `severity: error` by batching real N+1 I/O, confining pure CPU and batch-sink helpers behind explicit rule seams, and limiting `.acdd/lint/allow.yaml` strictly to the 6 irreducible bounded/state-machine loops.'
  - 'INV-SCORE-AXIS-HONEST-COVERAGE: `ScoreAxisId::Performance` reports `coverage: "unavailable"` and is excluded from weighted `overall_score` whenever zero `PERF-*` rules are evaluated in a repository.'
  - 'INV-TELEMETRY-LOG-BOUNDED: `.acdd/command-log-debug--*.jsonl` files are pruned under explicit retention and size caps aligned with `retain_traces` and `max_retained_trace_mib` so `DEBUG: true` never grows `.acdd/` unboundedly.'
acceptance_criteria:
  - 'AC-1: All 3 real N+1 sites in `delta_frontiers.rs` (`collect_changed_resolution_names` -> `load_previous_module_identities`, `expand_import_frontier` -> wave-batched `local_facts` + `import_edges`) and `cleanup.rs` (`cleanup_tombstone` -> single-transaction `mark_tombstones_cleaned`) execute batched DB I/O outside per-item loops.'
  - 'AC-2: All 5 reader/bridge N+1 and trivial-loop sites (`shields.rs:295` `snippets_batch`, `claims.rs:146` `resolve_symbol_defining_paths_batch` + batched `file_digests`, `context.rs:53` & `seam.rs:621` shared `CodeMapReader::tests_inbound_batch` per `INV-SINGLE-OWNER`, and `worktree_db.rs:102` unrolled 2-candidate fallback) execute without per-item loop queries.'
  - 'AC-3: All 15 false-positive / overbroad `PERF-NO-IO-IN-LOOP` sites across `cold_extraction.rs` (4), `build.rs`/`build_vocabularies.rs` (2), `staging.rs` (3), and `delta_frontiers.rs`/`delta_hydration.rs` (6) are cleanly separated into pure CPU (`db/writer/prepare.rs`), build-script, batch-sink (`db/writer/ingest.rs`/`payload_store.rs`), and wave-batch (`db/writer/frontier_batch.rs`) seams reflected in `.acdd/lint/rules.yaml`.'
  - 'AC-4: Exactly the 6 irreducible sites (`admission.rs:222,228`, `run.rs:360`, `sys.rs:154`, `reload.rs:45`, `git/mod.rs:155`) are documented with narrow, justified entries in `.acdd/lint/allow.yaml`, and `PERF-NO-IO-IN-LOOP` is promoted to `severity: error` with 0 errors and 0 warnings across the workspace.'
  - 'AC-5: `ScoreAxisId::Performance` emits `coverage: "unavailable"` (with weight excluded) when 0 `PERF-*` rules are evaluated, and `src/telemetry.rs` enforces retention/size pruning on `.acdd/command-log-debug--*.jsonl`.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# PF-008: Eliminate `PERF-NO-IO-IN-LOOP` N+1 sites, promote rule to `error`, fix Performance score coverage, and cap debug log retention

Closes all 29/29 `PERF-NO-IO-IN-LOOP` warnings in `contextunity-acdd` structurally (batching 8 real N+1 / trivial-loop sites, separating 15 pure CPU / build / batch-sink / wave-BFS seams, and narrowly documenting 6 irreducible loops before promoting `PERF-NO-IO-IN-LOOP` to `severity: error`) alongside two cross-repository performance and operational hygiene defects uncovered by the 6-repo audit (`ScoreAxisId::Performance` reporting fake `100.0 / full` without `PERF-*` rules, and unbounded `.acdd/command-log-debug--*.jsonl` growth under `DEBUG: true`).

## Tasks in this milestone

### task: batch-delta-and-state-io

```yaml
task_ref: batch-delta-and-state-io
target: "Batch the 3 real N+1 SQLite I/O sites in delta frontier resolution (`delta_frontiers.rs:400,543`) and tombstone cleanup (`cleanup.rs:180`) so per-item loops perform zero row-by-row DB queries"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/pipeline/delta_frontiers.rs
  - crates/acdd-index/src/pipeline/invalidation.rs
  - crates/acdd-index/src/pipeline/tests.rs
  - crates/acdd-index/src/db/writer/
  - crates/acdd-state/src/usecases/lifecycle/cleanup.rs
  - crates/acdd-state/src/store/
  - crates/acdd-state/tests/state_integration/
  - tests/core/delta_rollback.rs
invariants:
  - 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: Delta frontier identity/provider lookups and tombstone cleanup persistence execute in batched queries or a single transaction outside item loops.'
acceptance_criteria:
  - 'AC-1: `delta_frontiers.rs:400` (`collect_changed_resolution_names`) uses batched `load_previous_module_identities`; `delta_frontiers.rs:543` (`expand_import_frontier`) uses wave-batched `local_facts` and `import_edges` lookups instead of per-module `module_exposes_provider_contract`; and `cleanup.rs:180` (`cleanup_tombstone`) persists via a single-transaction `mark_tombstones_cleaned` batch.'
status: planned
subtasks:
  - subtask_ref: batch-delta-frontier-identities-and-providers
    title: "Replace per-path load_previous_module_identity and per-module module_exposes_provider_contract with batched DB lookups in delta_frontiers.rs"
  - subtask_ref: batch-tombstone-cleanup-transaction
    title: "Replace per-tombstone mark_tombstone_cleaned calls in cleanup.rs with a single-transaction mark_tombstones_cleaned batch"
```

### task: batch-reader-and-bridge-queries

```yaml
task_ref: batch-reader-and-bridge-queries
target: "Eliminate the 5 real N+1 and trivial-loop query sites across `shields.rs:295`, `claims.rs:146`, `context.rs:53`, `seam.rs:621`, and `worktree_db.rs:102` using shared batched `CodeMapReader` seams (`INV-SINGLE-OWNER`)"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/reader/shields.rs
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/facade/
  - src/state_bridge/code_domain/claims.rs
  - src/state_bridge/code_domain/context.rs
  - src/state_bridge/code_domain/seam.rs
  - src/state_bridge/worktree_db.rs
  - tests/mcp/
invariants:
  - 'INV-SINGLE-OWNER: Inbound test discovery batching lives in one canonical `CodeMapReader::tests_inbound_batch` method shared by `context.rs` and `seam.rs`.'
acceptance_criteria:
  - 'AC-2: `shields.rs:295` preloads via `snippets_batch`; `claims.rs:146` uses `resolve_symbol_defining_paths_batch` plus batched `file_digests`; `context.rs:53` and `seam.rs:621` share `CodeMapReader::tests_inbound_batch`; and `worktree_db.rs:102` unrolls the 2-element `[wt_candidate, primary_candidate]` fallback without a loop.'
status: planned
subtasks:
  - subtask_ref: batch-snippets-and-claim-paths
    title: "Add snippets_batch in shields.rs and resolve_symbol_defining_paths_batch + batched file_digests in claims.rs"
  - subtask_ref: shared-tests-inbound-batch-and-worktree-unroll
    title: "Add canonical CodeMapReader::tests_inbound_batch for context.rs and seam.rs and unroll the 2-candidate fallback in worktree_db.rs"
```

### task: score-perf-coverage-and-debug-log-retention

```yaml
task_ref: score-perf-coverage-and-debug-log-retention
target: "Report `coverage: \"unavailable\"` (excluding weight) for `ScoreAxisId::Performance` when 0 `PERF-*` rules are evaluated, and enforce retention/size pruning on `.acdd/command-log-debug--*.jsonl` in `src/telemetry.rs`"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/db/analyze/score.rs
  - src/telemetry.rs
  - tests/acdd/
  - tests/core/telemetry_spans.rs
  - tests/query_context/diagnostics_and_source/analyze_modes.rs
  - docs/reference/acdd.md
invariants:
  - 'INV-SCORE-AXIS-HONEST-COVERAGE: Unconfigured score axes never inflate `overall_score` with vacuous `100.0 / full` scores.'
  - 'INV-TELEMETRY-LOG-BOUNDED: Debug command logs obey deterministic retention and byte-size bounds alongside `.acdd/run/*` trace pruning.'
acceptance_criteria:
  - 'AC-5: Repositories with 0 evaluated `PERF-*` rules report `ScoreAxisId::Performance` with `coverage: "unavailable"` and omit its weight from `overall_score`; `src/telemetry.rs` prunes old/oversized `.acdd/command-log-debug--*.jsonl` files under `retain_traces` / `max_retained_trace_mib` bounds with unit/integration coverage.'
status: planned
subtasks:
  - subtask_ref: honest-performance-axis-coverage
    title: "Return coverage: unavailable and renormalize weights when zero PERF-* rules are evaluated in score.rs"
  - subtask_ref: debug-command-log-retention-pruning
    title: "Add bounded retention and total-size pruning for .acdd/command-log-debug--*.jsonl in src/telemetry.rs"
```

### task: separate-pure-and-batch-db-seams

```yaml
task_ref: separate-pure-and-batch-db-seams
target: "Separate the 15 false-positive / overbroad `PERF-NO-IO-IN-LOOP` sites across pure CPU helpers (`cold_extraction.rs`), build scripts (`build.rs`/`build_vocabularies.rs`), batch sinks (`staging.rs`), and wave-batched frontier modules (`delta_frontiers.rs`/`delta_hydration.rs`) into explicit module seams and tighten `.acdd/lint/rules.yaml`"
contract_revision: 1
depends_on:
  - batch-delta-and-state-io
  - batch-reader-and-bridge-queries
tags:
  - default
scope:
  - crates/acdd-index/src/pipeline/cold_extraction.rs
  - crates/acdd-index/src/pipeline/staging.rs
  - crates/acdd-index/src/pipeline/delta_frontiers.rs
  - crates/acdd-index/src/pipeline/delta_hydration.rs
  - crates/acdd-index/src/db/writer/
  - .acdd/lint/rules.yaml
  - tests/core/
invariants:
  - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Pure CPU preparation, batch sinks, and wave-batched frontier loaders live in dedicated domain modules rather than broad wildcard suppressions.'
acceptance_criteria:
  - 'AC-3: (B1) `cold_extraction.rs:186,311,314,317` pure helpers (`local_facts_leaf`, `prepare_catalog_storage_with_facts`) move to `db/writer/prepare.rs` with `prepare.rs` + `db/reader/linked_facts.rs` in `to.exclude_paths`; (B2) `**/build.rs` and `crates/acdd-index/build_*.rs` are excluded in `from.exclude_paths` (`build.rs:250`, `build_vocabularies.rs:160`); (B3) `staging.rs:61,63,65` (`MultiValueBatch::push`, `PayloadStore::stage_prepared`) are cleanly separated via `db/writer/ingest.rs` + `db/writer/payload_store.rs` exclusion or `db/writer/staging.rs`; (B4) `delta_frontiers.rs:533,710,755` and `delta_hydration.rs:86,108,112` wave-batched helpers move to `db/writer/frontier_batch.rs` excluded in `to.exclude_paths`; and (B5) narrow `PERF-NO-IO-IN-LOOP` `from.exclude_paths` so `crates/acdd-index/src/db/facade/**` stays checked (closing the #2768 blind spot), and add `ARCH-WORKTREE-DB-DEFAULT-CHECK` and `ARCH-NO-DOUBLE-BEGIN-DEFERRED` rules in `.acdd/lint/rules.yaml` with pass/fail examples.'
status: planned
subtasks:
  - subtask_ref: extract-pure-prepare-and-frontier-batch-modules
    title: "Extract pure CPU helpers to db/writer/prepare.rs and wave-batched frontier loaders to db/writer/frontier_batch.rs"
  - subtask_ref: tighten-no-io-in-loop-rule-seams
    title: "Exclude build scripts, prepare.rs, linked_facts.rs, batch sinks (ingest.rs/payload_store.rs), and frontier_batch.rs in .acdd/lint/rules.yaml"
```

### task: promote-no-io-in-loop-to-error

```yaml
task_ref: promote-no-io-in-loop-to-error
target: "Record the 6 irreducible `PERF-NO-IO-IN-LOOP` loops in `.acdd/lint/allow.yaml` with narrow symbol-scoped justifications and promote `PERF-NO-IO-IN-LOOP` to `severity: error`"
contract_revision: 1
depends_on:
  - batch-delta-and-state-io
  - batch-reader-and-bridge-queries
  - separate-pure-and-batch-db-seams
  - score-perf-coverage-and-debug-log-retention
tags:
  - default
scope:
  - .acdd/lint/rules.yaml
  - .acdd/lint/allow.yaml
  - docs/architecture/performance.md
invariants:
  - 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: `PERF-NO-IO-IN-LOOP` enforces `severity: error` workspace-wide with 0 errors, 0 warnings, and exactly 6 narrow irreducible baseline entries.'
acceptance_criteria:
  - 'AC-4: `.acdd/lint/allow.yaml` documents strictly the 6 irreducible sites (`src/mcp/server/admission.rs:222,228` bounded CAS retry `0..5`, `crates/acdd-state/src/usecases/run.rs:360` `drive_task_gates` sequential state machine, `crates/acdd-core/src/platform/sys.rs:154` cgroup v2 sysfs probe, `src/cli/reload.rs:45` filtered `/proc/<pid>/cmdline`, and `crates/acdd-core/src/git/mod.rs:155` `verify_owned_worktree_registration`), `PERF-NO-IO-IN-LOOP` runs at `severity: error`, and `acdd lint --categories all` passes with 0 errors and 0 warnings.'
status: planned
subtasks:
  - subtask_ref: allowlist-six-irreducible-loops-and-promote-rule
    title: "Add 6 narrow justified allow.yaml entries, promote PERF-NO-IO-IN-LOOP to severity: error in rules.yaml, and document the policy in docs/architecture/performance.md"
```
