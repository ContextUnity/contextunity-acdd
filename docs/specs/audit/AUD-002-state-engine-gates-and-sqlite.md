---
id: AUD-002
title: "v0.10 Audit — State Engine, Gate Capabilities, Runner & SQLite Hardening"
spec: audits
status: active
audit_date: "2026-12-28"
baseline_ref: "b29139ce4"
target_release: "v0.10"
audit_scope: "state-and-sqlite"
---

# AUD-002: State Engine, Gate Capabilities, Runner & SQLite Hardening

## Findings

### finding: missing-gate-traces-non-partial-index

```yaml
finding_id: AUD-002-01
category: performance
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-003-reactive-zero-daemon-core-and-child-runs
owner_task: sqlite-v7-reactive-schema-and-lease-stamp
affected_paths:
  - crates/acdd-state/src/store/sqlite/schema.rs
  - crates/acdd-state/src/store/sqlite/reader.rs
locations:
  - crates/acdd-state/src/store/sqlite/schema.rs:151-182
  - crates/acdd-state/src/store/sqlite/reader.rs:197-199
  - crates/acdd-state/src/store/sqlite/reader.rs:685-688
summary: "gate_traces has only a partial unique index WHERE status = 'running'; every load_run_graph (claim/verify/submit/show), latest_trace, and ON DELETE CASCADE performs a full table scan."
remediation: "Add CREATE INDEX idx_gate_traces_run_node_rev ON gate_traces(run_id, node_id, claim_revision, trace_row_id) in canonical v7 DDL."
lint_guard:
  kind: not_lintable
  detail: "SQLite query-plan index coverage is a schema/planner invariant inside embedded SQL strings; verified via EXPLAIN QUERY PLAN assertions in state_integration SQLite v7 tests."
```

### finding: state-sqlite-missing-trusted-schema-off

```yaml
finding_id: AUD-002-02
category: security
severity: high
status: completed
verified_in: STATE-001-impulse-bus-and-gate-optics
discovered_at: "2026-12-28"
owner_spec: STATE-001-impulse-bus-and-gate-optics
owner_task: feature-gated-store-sqlite-and-mvcc-cas-seam
affected_paths:
  - crates/acdd-state/src/store/sqlite/mod.rs
  - crates/acdd-state/src/store/sqlite/backup.rs
locations:
  - crates/acdd-state/src/store/sqlite/mod.rs:90
  - crates/acdd-state/src/store/sqlite/mod.rs:586
  - crates/acdd-state/src/store/sqlite/backup.rs:258-281
summary: "acdd-state never sets PRAGMA trusted_schema = OFF on SQLite connections, even when opening untrusted restored backup files in backup.rs."
remediation: "Enforce PRAGMA trusted_schema = OFF and uniform busy_timeout across all store/sqlite/ connection openers and backup restore verification."
lint_guard:
  kind: rule
  rules:
    - ARCH-SQLITE-NO-UNCONFINED-OPEN
    - ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES
  detail: "Confines all SQLite opens to store/sqlite/ behind StateStoreFactory; PRAGMA trusted_schema=OFF and busy_timeout are verified by sqlite connection-hardening contract tests."
```

### finding: world-readable-state-db-and-logs

```yaml
finding_id: AUD-002-03
category: security
severity: high
status: completed
verified_in: STATE-001-impulse-bus-and-gate-optics
discovered_at: "2026-12-28"
owner_spec: STATE-001-impulse-bus-and-gate-optics
owner_task: feature-gated-store-sqlite-and-mvcc-cas-seam
affected_paths:
  - crates/acdd-state/src/store/sqlite/
  - crates/acdd-state/src/runner/process.rs
locations:
  - crates/acdd-state/src/store/sqlite/mod.rs:567
  - crates/acdd-state/src/store/sqlite/backup.rs:103
  - crates/acdd-state/src/store/sqlite/backup.rs:334
  - crates/acdd-state/src/runner/process.rs:108-145
summary: "state.sqlite, state.bak.sqlite, and runner stdout/stderr log files used default umask (0o644 world-readable). Remaining waiter socket confinement and bounded registration reads are split into AUD-002-12 for STATE-003."
remediation: "Enforce 0o600 file / 0o700 dir permissions on state.sqlite, backups, and run logs (STATE-001). Waiter socket confinement and bounded reads are tracked in AUD-002-12 (STATE-003)."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE
  detail: "ConfinedDir enforces confined writes; Unix 0o600/0o700 permission bits on state.sqlite, backups, and runner logs are verified by Unix permission-mode contract tests."
```

### finding: waiter-socket-confinement-and-unbounded-read

```yaml
finding_id: AUD-002-12
category: security
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-003-reactive-zero-daemon-core-and-child-runs
owner_task: sqlite-v7-reactive-schema-and-lease-stamp
affected_paths:
  - crates/acdd-state/src/store/sqlite/notify.rs
locations:
  - crates/acdd-state/src/store/sqlite/notify.rs:224
  - crates/acdd-state/src/store/sqlite/notify.rs:328
summary: "Split from AUD-002-03 during STATE-001 integration polish: waiter socket paths still use unconfined /tmp/acdd-w-*.sock and waiter registration JSON is read without a bounded take(MAX) limit."
remediation: "Move waiter files/sockets under a confined 0o700 runtime directory and bound waiter registration JSON reads with take(MAX) in STATE-003."
lint_guard:
  kind: not_lintable
  detail: "Runtime socket directory confinement and bounded take(MAX) registration reads require behavioral contract tests in state_integration waiter/notify suites."
```

### finding: runner-command-inherits-host-secrets

```yaml
finding_id: AUD-002-04
category: security
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-003-reactive-zero-daemon-core-and-child-runs
owner_task: spawner-env-allowlist-scrubbing
affected_paths:
  - crates/acdd-state/src/runner/command.rs
  - crates/acdd-state/src/runner/spawner.rs
locations:
  - crates/acdd-state/src/runner/command.rs:66-106
summary: "sanitize_command_process strips only a stale hardcoded 13-key ACDD_* list (missing ACDD_RUN/ACDD_HOOKS) and leaves host *_KEY, *_TOKEN, *_SECRET, *_PASSWORD env vars inherited by repo-defined verification commands."
remediation: "Scrub dynamic ACDD_* and *_KEY/*_TOKEN/*_SECRET/*_PASSWORD unconditionally before Command::spawn in both runner/spawner.rs and runner/command.rs unless exact-listed in env_allowlist."
lint_guard:
  kind: rule
  rules:
    - ARCH-SUBPROCESS-CONFINED
  detail: "Confines Command::spawn to canonical runner/platform owners; secret-scrubbing behavior is enforced by tests in crates/acdd-state/tests/state_integration/runner_env/."
```

### finding: untyped-command-runner-and-rust-only-test-parser

```yaml
finding_id: AUD-002-05
category: architecture
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-003-reactive-zero-daemon-core-and-child-runs
owner_task: spawner-env-allowlist-scrubbing
affected_paths:
  - crates/acdd-state/src/runner/command.rs
  - crates/acdd-state/src/workflow/schema/commands_proofs.rs
  - crates/acdd-state/src/machine/verify.rs
locations:
  - crates/acdd-state/src/runner/command.rs
  - crates/acdd-state/src/workflow/schema/commands_proofs.rs
  - crates/acdd-state/src/machine/verify.rs
summary: "Test execution parsing is hardcoded to Rust libtest regexes and bypasses a typed capability contract, causing false 0-test passes or broken parsing on pytest/vitest/jest/go/phpunit repos."
remediation: "Introduce first-class CommandRunnerPort + declarative test_runner: Option<TestRunnerKind> producing typed CommandExecOutcome + TestExecutionObservation judged uniformly by gate::Resonator."
lint_guard:
  kind: not_lintable
  detail: "Multi-language test-runner output parsing and Resonator gate-judgment semantics are domain protocol logic; enforced by table-driven TestRunnerKind contract matrices."
```

### finding: knapsack-stranded-in-core-and-full-log-ram-read

```yaml
finding_id: AUD-002-06
category: architecture
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-005-fold-acdd-state-into-root-control-plane
owner_task: consolidate-control-plane-into-crates-acdd
affected_paths:
  - crates/acdd-core/src/response.rs
  - crates/acdd-state/src/context/tiers.rs
locations:
  - crates/acdd-core/src/response.rs:13-22
  - crates/acdd-state/src/context/tiers.rs:149-152
summary: "Hirschberg knapsack DP (pack_knapsack_indices) is stranded in acdd-core/src/response.rs instead of living inside gate::Lens, and tiers.rs reads entire multi-MiB failed logs into RAM via read_to_string just to slice the trailing bytes."
remediation: "Fix full-log read_to_string via SeekFrom::End bounded tail reads in resolve_rework_diagnostics and wrap uniform ContextCandidate packing in STATE-001 (lens-context-budgeter-and-tiers-split), then physically relocate pack_knapsack_indices/KnapsackItem out of crates/acdd-core/src/response.rs + lib.rs into crates/acdd/src/state/context/pack.rs in STATE-005 (consolidate-control-plane-into-crates-acdd) with zero Wave 1 CODE-001 conflict."
lint_guard:
  kind: not_lintable
  detail: "Module domain ownership for pure DP helpers and SeekFrom::End tailing vs bounded small-file reads are architectural/behavioral; guarded by Lens budget and large-log tailing tests."
```

### finding: duplicate-attempt-counters-and-crosscutting-gates

```yaml
finding_id: AUD-002-07
category: architecture
severity: high
status: completed
verified_in: STATE-001-impulse-bus-and-gate-optics
discovered_at: "2026-12-28"
owner_spec: STATE-001-impulse-bus-and-gate-optics
owner_task: prism-attempt-ledger-and-failed-only-barrier
affected_paths:
  - crates/acdd-state/src/types/records.rs
  - crates/acdd-state/src/machine/
locations:
  - crates/acdd-state/src/types/records.rs
  - crates/acdd-state/src/machine/submit/mod.rs
  - crates/acdd-state/src/machine/scope.rs
  - crates/acdd-state/src/machine/verify.rs
summary: "Four overlapping attempt/cycle counters (attempt, cycle_count, root_cycle_count, task_review_cycles), double evaluate_submit calls, manual TransitionPlan literals, and scattered ScopeBarrierPolicy checks create drift and retry bugs."
remediation: "Introduce Impulse reducer, four gate optics (Lens, Membrane, Resonator, Prism with unified AttemptLedger), two-phase PreparedSubmit -> finalize_with_commit_oid; remaining legacy columns/counters split to AUD-002-11 (STATE-003 v7 DDL)."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-DOTTED-ID-SPLIT
    - ARCH-V010-NO-VALUE-IN-WHEN-CTX
    - ARCH-V010-NO-RAW-MENTION-STR
    - ARCH-V010-RUNNER-NO-VALUE
  detail: "Four promoted error-level rules at 0 violations guard dotted-ID splits, untyped when contexts, raw @mention strings, and Value plumbing in runner/; ARCH-V010-NO-LEGACY-STATE-COUNTERS (30 sites) moved to AUD-002-11 (STATE-003)."
```

### finding: legacy-state-counters-and-compat-shims

```yaml
finding_id: AUD-002-11
category: architecture
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-003-reactive-zero-daemon-core-and-child-runs
owner_task: sqlite-v7-reactive-schema-and-lease-stamp
affected_paths:
  - crates/acdd-state/src/
locations:
  - crates/acdd-state/src/
summary: "Split from AUD-002-07 during STATE-001 reconcile: 30 remaining ARCH-V010-NO-LEGACY-STATE-COUNTERS sites (cycle_count, root_cycle_count, tasks# prefix heuristics, parse_node_kind_compat) require state schema v7 DDL."
remediation: "Drop legacy cycle_count/root_cycle_count columns, tasks# prefix shims, and parse_node_kind_compat during STATE-003 SQLite v7 migration."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-LEGACY-STATE-COUNTERS
  detail: "Tracks all 30 remaining legacy state counter and compat-shim sites until STATE-003 v7 DDL closes them."
```

### finding: state-overlay-lock-poison-and-notify-registry-leak

```yaml
finding_id: AUD-002-08
category: reliability
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-003-reactive-zero-daemon-core-and-child-runs
owner_task: sqlite-v7-reactive-schema-and-lease-stamp
affected_paths:
  - crates/acdd-state/src/usecases/overlay.rs
  - crates/acdd-state/src/store/sqlite/notify.rs
locations:
  - crates/acdd-state/src/usecases/overlay.rs:121
  - crates/acdd-state/src/usecases/overlay.rs:251
  - crates/acdd-state/src/usecases/overlay.rs:329
  - crates/acdd-state/src/usecases/overlay.rs:394
  - crates/acdd-state/src/store/sqlite/notify.rs:130-147
summary: "usecases/overlay.rs panics via .expect() on poisoned cache/roadmap Mutexes (closed in STATE-001; 2 remaining workspace hits in crates/acdd-index/src/languages/context.rs), and notify.rs global REGISTRY HashMap never evicts closed worktrees."
remediation: "Recover cleanly from poisoned Mutexes in usecases/overlay.rs (STATE-001) and switch notify.rs REGISTRY to Weak-ref eviction (STATE-003)."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-LOCK-POISON-EXPECT
  detail: "Catches all 4 .lock().expect() sites in usecases/overlay.rs; Weak-ref eviction in notify.rs is verified by worktree drop/eviction tests."
```

### finding: runner-process-stdin-thread-leak-and-raw-ffi

```yaml
finding_id: AUD-002-09
category: concurrency
severity: medium
status: completed
verified_in: STATE-001-impulse-bus-and-gate-optics
discovered_at: "2026-12-28"
owner_spec: STATE-001-impulse-bus-and-gate-optics
owner_task: platform-sys-ffi-consolidation-and-runner-hygiene
affected_paths:
  - crates/acdd-state/src/runner/process.rs
  - crates/acdd-core/src/platform/sys.rs
locations:
  - crates/acdd-state/src/runner/process.rs:297-424
  - crates/acdd-state/src/runner/process.rs:659-711
summary: "Early ? returns in runner/process.rs leak the spawned acdd-stdin-writer thread and unmanaged Child before ManagedChild wrapping; raw POSIX unsafe FFI (fcntl, poll, waitid without // SAFETY:, kill) lives outside acdd-core::platform."
remediation: "Wrap Child + stdin writer in Drop-safe guards and relocate POSIX fd/wait/signal FFI into crates/acdd-core/src/platform/sys.rs."
lint_guard:
  kind: rule
  rules:
    - ARCH-UNSAFE-CONFINED
  detail: "Tightening ARCH-UNSAFE-CONFINED (removing runner/process.rs allowlist entry in STATE-005) structurally prevents raw FFI from returning outside acdd-core::platform."
```

### finding: sqlite-error-misattribution-and-ambient-clock

```yaml
finding_id: AUD-002-10
category: hygiene
severity: medium
status: completed
verified_in: STATE-001-impulse-bus-and-gate-optics
discovered_at: "2026-12-28"
owner_spec: STATE-001-impulse-bus-and-gate-optics
owner_task: state-store-factory-clock-and-typed-contracts
affected_paths:
  - crates/acdd-state/src/store/sqlite/
  - crates/acdd-state/src/usecases/
  - crates/acdd-state/src/machine/
locations:
  - crates/acdd-state/src/store/sqlite/
  - crates/acdd-state/src/usecases/
  - crates/acdd-state/src/machine/
summary: "store/sqlite/ overloads ErrorCode::WorkflowSchemaInvalid for DB I/O/corruption errors, and 15+ usecases/machine call sites read ambient wall clocks instead of an injected Clock."
remediation: "Map SQLite errors to ErrorCode::StorageError and inject acdd_core::platform::clock::Clock across StateEngine/usecases."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-STORE-NO-WORKFLOW-SCHEMA-ERROR
    - ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE
  detail: "Both active ratchet rules enforce typed StorageError in store/sqlite/ and injected Clock in machine/usecases/runner."
```
