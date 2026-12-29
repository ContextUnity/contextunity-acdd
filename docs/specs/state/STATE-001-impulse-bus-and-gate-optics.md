---
id: STATE-001-impulse-bus-and-gate-optics
title: "Impulse transition bus, four gate optics (Lens, Membrane, Resonator, Prism), feature-gated Postgres-ready StateBackend, two-phase PreparedSubmit, and parallel retry: failed_only"
spec: contract
status: planned
track: state
binary: acdd
release: "v0.10"
supersedes: []
depends_on:
  - CORE-001-core-seams-spec-absorption-and-cutover
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/errors.rs
  - crates/acdd-core/src/fs/atomic.rs
  - crates/acdd-core/src/fs/confined_dir.rs
  - crates/acdd-core/src/fs/confined_io.rs
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd-core/src/git/
  - crates/acdd-core/src/platform/mod.rs
  - crates/acdd-core/src/platform/lock.rs
  - crates/acdd-core/src/platform/sys.rs
  - crates/acdd-core/src/platform/styx.rs
  - crates/acdd-state/AGENTS.md
  - crates/acdd-state/src/
  - crates/acdd-state/tests/state_integration.rs
  - crates/acdd-state/tests/state_integration/
  - docs/reference/workflows.md
  - docs/adr/0003-unified-profile-graph-and-state-machine.md
  - docs/architecture/test-harness.md
  - docs/memories/state-and-workflows.md
  - tests/core/database_guard.rs
  - tests/core/fs_confinement.rs
  - tests/core/git_worktrees.rs
invariants:
  - 'INV-STATE-IMPULSE-SINGLE-REDUCER: Every gate transition in `acdd-state::machine` emits versioned `TransitionEvent` records reduced once into `TransitionPlan`, persisted cleanly alongside state updates and observed passively by `TelemetryTap` (atomically writing confined `.acdd/state-metrics.json` and `.acdd/state-snapshot.json` via `acdd-core::platform::lock` advisory lock on `.acdd/state-snapshot.lock` with a monotonic `WriteSeq` guard skipping stale out-of-order writes, plus worktree `.acdd/run/active-claim.json` on `claim`/`extend-scope`/`submit`, keeping snapshot DTOs inside `crates/acdd-state/src/observability/` to avoid Wave 1 collisions and `unused_public_api`) and `OutboxTap` without manual `TransitionPlan` construction in `usecases/` or double `evaluate_submit` execution.'
  - 'INV-STATE-STORE-CONFINED: `rusqlite` sits behind default Cargo feature `store-sqlite = ["dep:rusqlite"]`, DB driver imports exist strictly inside `store/<driver>/**` behind `StateStoreFactory` (`open_backend`/`open_reader`), `--no-default-features` compiles `machine/`, `types/`, `workflow/`, `observability/`, and `store/traits.rs` with zero `rusqlite` types (while SQLite-backed `store/memory.rs` and `harness.rs` gate cleanly behind `#[cfg(feature = "store-sqlite")]`), and `StateBackend`/`StateTx` express claim acquisition, `claim_next_ready`, lease reclamation, and `inbox` folding via explicit atomic CAS/upsert predicates (MVCC-safe for future Postgres `FOR UPDATE SKIP LOCKED`).'
  - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Lens` (`ClaimResp` 6-tier budgeter with `24 KiB` compact and `48 KiB` full ceilings), `Membrane` (sole `ScopeBarrierPolicy` owner), `Resonator` (target-node `TreeOid` + `execution_digest_salt` + `need:`/`any_of` + `max_net_loc` proof verifier), and `Prism` (unified `AttemptLedger`, `on_exhausted`, and `retry: all | failed_only`, preserving Wave 1 `NodeRecord`/`RunRecord` projection compatibility until `STATE-003` SQLite v7 drops the legacy columns) own each gate concern once.'
  - 'INV-SUBMIT-TWO-PHASE-RECOVERY: `PreparedSubmit -> finalize_with_commit_oid` executes `evaluate_submit` once per pass and recovers idempotently across crash failpoints between Git commit creation and state finalization without leaving orphan commits.'
acceptance_criteria:
  - 'AC-1: GIVEN `claim`, `extend-scope`, `verify`, and `submit` (`pass` and `reject`), WHEN executed through `Impulse` + `PreparedSubmit -> finalize_with_commit_oid` over feature-gated `StateBackend`, THEN `cargo check -p acdd-state --no-default-features` builds cleanly with zero `rusqlite` types and zero `anyhow` dependency inside `acdd-state`, `evaluate_submit` executes once per pass, `ScopeBarrierPolicy` has one constructor (`Membrane`), `freshness` binds to target-node context + `TreeOid`, `TelemetryTap` atomically updates `.acdd/state-metrics.json`, `.acdd/state-snapshot.json`, and `.acdd/run/active-claim.json`, `OutboxTap` observes versioned `TransitionEvent` records, and failpoint crashes before `finalize_with_commit_oid` recover cleanly without orphan commits.'
  - 'AC-2: GIVEN a `mode: parallel` container configured with `retry: failed_only` where 1 of 3 shards rejects and 2 pass, WHEN the barrier settles, THEN only the rejected shard resets for retry while completed sibling shards remain `Completed` without reviving `when: false` skipped nodes.'
  - 'AC-3: GIVEN `Lens` context budgeting (`24 KiB` compact default, `48 KiB` `detail="full"`) and oversized `multi_domain` state files (`machine/inputs.rs` 955 LOC, `workflow/validate/gates.rs` 979 LOC, `usecases/commands/claim.rs` 978 LOC, `context/tiers.rs` 924 LOC, `usecases/run.rs` 874 LOC), WHEN split along domain seams into modules `<= 600` prod LOC, THEN all `state_integration` suites (including `parallel_retry/`) pass with zero `tests/acdd/` overlap against Wave 1 `CODE-001`.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# STATE-001: `Impulse` transition bus, four gate optics (`Lens`, `Membrane`, `Resonator`, `Prism`), two-phase `PreparedSubmit`, and parallel `retry: failed_only`

`STATE-001` launches **Track `state` in Wave 1** concurrently with `CODE-001`, `CAS-001`, and `SEC-001` over a strictly disjoint `crates/acdd-state/` + selected `crates/acdd-core/` leaf files + `docs/reference/workflows.md` write scope ([ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md)). Every new public API introduced in `acdd-core` ships in the same vertical task as its live production consumer in `acdd-state` (`dead_tails = 0`); host/CLI/MCP-only APIs (`SiblingBinary`, `render_cli_error`, `ExtensionManifest`, `DrainGuard`/`SignalGuard`/`ReloadEpoch`) land with their first live consumers in Wave 2 `STATE-002`, and workspace-wide `DiagCode`/`DiagnosticStatus`/`ValidateWarning` + physical `pack_knapsack_indices` relocation land atomically in Wave 5 `STATE-005`.

## Quantified Baseline and Target

| Seam / Defect Surface | Measured Baseline (`v0.9.5`) | `STATE-001` Target |
|---|---|---|
| `ScopeBarrierPolicy` assembly sites | `5` separate builders across `machine/verify.rs`, `machine/submit/mod.rs`, `usecases/submit/{observations,freshness}.rs`, `usecases/verify/mod.rs` | **`1` owner (`gate::Membrane`)** governing `ScopeMode`, `protected_paths`, `allow_protected_paths`, `extend_scope`, `independent_from` |
| `evaluate_submit` invocations & manual `TransitionPlan`s | `evaluate_submit` runs **twice** on `save: commit`; manual `TransitionPlan` literals in `usecases/{run,commands/claim,submit/}` | **`1` evaluation (`PreparedSubmit -> finalize_with_commit_oid`)** with failpoint-verified idempotent crash recovery; `0` manual `TransitionPlan` literals outside `Impulse` |
| `TransitionEvent` persistence, tap ports & local snapshots | Ad-hoc inline trace emission; no `OutboxTap` port; `gw`/`ui`/`hooks` open SQLite directly | **Versioned `TransitionEvent` persistence** with passive `TelemetryTap` (atomically writing `.acdd/state-metrics.json`, `.acdd/state-snapshot.json`, and `.acdd/run/active-claim.json` using `acdd-core::platform::lock`, zero `unsafe` in `observability/`) and `OutboxTap` ports |
| `StateBackend` driver isolation & MVCC portability | Unconditional `rusqlite` dep + 10 concrete `SqliteStateBackend`/`SqliteStateReader` leaks (`anyhow` already removed in `CORE-001`) | **Default feature `store-sqlite = ["dep:rusqlite"]`** (`--no-default-features` zero-`rusqlite` build of pure core/machine/traits), **`INV-STATE-STORE-CONFINED`**, zero `anyhow`, and explicit atomic CAS/upsert `StateTx` predicates |
| `Lens` `ClaimResp` budget ceilings | Unconsolidated `tiers.rs` (924 LOC) alongside `budget.rs` | **`Lens` single owner** enforcing **`24 KiB` (`24,576 B`) compact** and **`48 KiB` (`49,152 B`) full** response budgets |
| `freshness.rs` `DomainCheckReq` context & `TreeOid` binding | Built from predecessor context without `TreeOid` preflight binding | **Bound strictly to target-node context + `TreeOid` + `execution_digest_salt` (`gate::Resonator`)** |
| Parallel barrier retry (`AC-016` deferred `AC-1`) | Only full-container reset (`retry: all`); risk of reviving `when: false` skipped children | **Unified subtree state machine in `gate::Prism` supporting `retry: all \| failed_only`** + unified `AttemptLedger` (retaining read-only projection compatibility on `NodeRecord`/`RunRecord` until `STATE-003` SQLite v7 schema cutover drops the 4 legacy columns) |
| Oversized `multi_domain` files in `acdd-state` | `5` files `874–979` prod LOC (`inputs.rs`, `validate/gates.rs`, `claim.rs`, `tiers.rs`, `run.rs`) | **All resulting modules `<= 600` prod LOC** split along `file_domains` seams (`crates/acdd-state/src/` remains `12/15` top-level entries) |
| Unconfined atomic writes (`AUD-002-03` / `ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE`) | `10` sites in `crates/acdd-state` (`git_ops/{commit.rs x4, task_snapshot.rs, worktree.rs}`, `usecases/commands/{start.rs x2, run_ops.rs}`, `usecases/submit/post_save.rs`), `0` in `crates/acdd-core` | **`0` violations** across `crates/acdd-state` & `crates/acdd-core` (migrated to `ConfinedDir::atomic_write` across T3/T4/T11/T13a) |
| Zero-tree sentinels (`ARCH-V010-STATE-NO-ZERO-TREE-SENTINEL`, non-audit ratchet) | `19` sites across `17` files in `crates/acdd-state` | **`5 / 19` burned in `STATE-001`** (`types/records.rs:191` T4, `machine/submit/need.rs:164` & `usecases/submit/freshness.rs:391` T9, `machine/submit/parallel/task_unlock.rs:294` T10, `usecases/lifecycle/runs.rs:216` T13a); remaining **`14 / 19`** Wave 1 `TreeOid` compatibility sites assigned to `STATE-003` alongside SQLite v7 + typed `ClaimResp` |

### Audit Ledger Split & `reconcile` Handoff

Every `STATE-001`-owned audit finding's single-wave `lint_guard.rules` reaches `0` violations inside `crates/acdd-state` (and `crates/acdd-core` where owned) during `tasks`. Two multi-wave audit rules intentionally span Wave 1 `STATE-001` and Wave 2 `STATE-003` (SQLite v7 + typed `ClaimResp` cutover):

- `AUD-002-07` (`ARCH-V010-NO-LEGACY-STATE-COUNTERS`, `30` baseline sites): `T10` deletes all `7 / 30` `normalize_legacy_*` workflow rewriter sites; the remaining `23 / 30` sites (`cycle_count`, `root_cycle_count`, `tasks#` prefix shims, `parse_node_kind_compat`) belong to `STATE-003` SQLite v7 DDL (already split in `AUD-002-07` remediation). Before `integration_review`, the milestone `reconcile` gate (which owns `docs/specs/audit/**`) moves `ARCH-V010-NO-LEGACY-STATE-COUNTERS` to a `STATE-003`-owned audit finding so all 4 `STATE-001` rules on `AUD-002-07` (`ARCH-V010-NO-DOTTED-ID-SPLIT`, `ARCH-V010-NO-VALUE-IN-WHEN-CTX`, `ARCH-V010-NO-RAW-MENTION-STR`, `ARCH-V010-RUNNER-NO-VALUE`) verify at `0` violations.
- `AUD-004-04` (`ARCH-V010-NO-VALUE-IN-GATE-IO`, `15` baseline sites): `T4` retires `1 / 15` (`usecases/lifecycle/io.rs:273` `append_trace_event(&Value)`); the remaining `14 / 15` sites in `context/types.rs` (`ClaimResp`/`ClaimContextRequest` `serde_json::Value` fields) stay frozen across Wave 1 for `src/format/lifecycle.rs` compatibility and belong to `STATE-003`. Before `integration_review`, `reconcile` moves `ARCH-V010-NO-VALUE-IN-GATE-IO` to a `STATE-003`-owned audit finding so `AUD-004-04`'s `ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS` (`19 -> 0`) verifies at `0` violations.

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0003](../../adr/0003-unified-profile-graph-and-state-machine.md) | Preserves `INV-STATE-PURE-MACHINE` and extends `INV-STATE-SQLITE-CONFINED` to `INV-STATE-STORE-CONFINED`: `Impulse` reduction is a pure deterministic function over state snapshots; `rusqlite` is gated behind `store-sqlite = ["dep:rusqlite"]`; `TelemetryTap` and `OutboxTap` observe versioned committed events passively. |
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | Establishes the four gate optics (`Lens`, `Membrane`, `Resonator`, `Prism`) and keeps `STATE-001` strictly disjoint from concurrent Wave 1 `CODE-001`, `CAS-001`, and `SEC-001` before `STATE-005` consolidates `src/` + `crates/acdd-state/` into `crates/acdd/`. |

## Tasks in this milestone

### task: feature-gated-store-sqlite-and-mvcc-cas-seam

```yaml
task_ref: feature-gated-store-sqlite-and-mvcc-cas-seam
target: "Wire cfg(feature = \"store-sqlite\") gating (pre-declared in crates/acdd-state/Cargo.toml by CORE-001 so STATE-001 has zero Cargo.toml/Cargo.lock overlap with Wave 1 CODE-001) across lib.rs, store/mod.rs (incl. rusqlite-backed helper macros), store/sqlite/**, store/memory.rs, harness.rs, and SQLite-dependent unit tests in machine/tests.rs so pure machine/types/workflow/observability/store::traits compile cleanly with --no-default-features; add ErrorCode::StorageError in crates/acdd-core/src/errors.rs and immediately consume it in store/sqlite/ to replace all 100 WorkflowSchemaInvalid misattributions (burning ARCH-V010-STORE-NO-WORKFLOW-SCHEMA-ERROR to 0 without touching AcddError.diag_code or adding std::process to core_pure); extend CORE-001's ConfinedDir in crates/acdd-core/src/fs/confined_dir.rs with atomic_write (supporting private 0o600 and executable/standard file modes for downstream T3/T4/T11/T13a confined writes), ensure_dir, and lock_file; add typed LockRank { Repo=1, Overlay=2, Backup=3, StateSnapshot=4, HooksInstall=5, Traces=6 } + bounded acquire_ranked() in crates/acdd-core/src/platform/lock.rs (consumed immediately by store/sqlite/backup.rs via LockRank::Backup + ConfinedDir::lock_file so dead_tails = 0); enforce PRAGMA trusted_schema = OFF, uniform busy_timeout, bounded jittered SQLite BUSY retry, and 0o600 permissions on state.sqlite & backups in store/sqlite/{mod,backup}.rs; and enforce explicit MVCC-safe atomic CAS/upsert predicates in StateBackend/StateTx (StateStoreFactory ships with its live usecases/ callers in state-store-factory-clock-and-typed-contracts so every new public API has immediate production callers)"
max_net_loc: 400
contract_revision: 8
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/errors.rs
  - crates/acdd-core/src/fs/atomic.rs
  - crates/acdd-core/src/fs/confined_dir.rs
  - crates/acdd-core/src/platform/lock.rs
  - crates/acdd-state/src/lib.rs
  - crates/acdd-state/src/harness.rs
  - crates/acdd-state/src/machine/mod.rs
  - crates/acdd-state/src/machine/submit/mod.rs
  - crates/acdd-state/src/machine/swarm/mod.rs
  - crates/acdd-state/src/machine/tests.rs
  - crates/acdd-state/src/observability/tests.rs
  - crates/acdd-state/src/store/mod.rs
  - crates/acdd-state/src/store/traits.rs
  - crates/acdd-state/src/store/memory.rs
  - crates/acdd-state/src/store/sqlite/
  - crates/acdd-state/tests/state_integration/harness_meta.rs
  - crates/acdd-state/tests/state_integration/sqlite.rs
  - tests/core/database_guard.rs
  - tests/core/fs_confinement.rs
  - tests/core/git_worktrees.rs
invariants:
  - 'INV-STATE-STORE-CONFINED: DB driver imports live strictly under `store/<driver>/**` behind `store-sqlite = ["dep:rusqlite"]`, `--no-default-features` compiles `machine/`, `types/`, `workflow/`, `observability/`, and `store/traits.rs` with zero `rusqlite` types, `store/sqlite/` uses `ErrorCode::StorageError` + `PRAGMA trusted_schema = OFF` + `0o600` permissions + `LockRank::Backup`, and claim/reclamation/inbox mutations use explicit atomic CAS/upsert predicates without relying on SQLite-global `BEGIN IMMEDIATE` serialization.'
acceptance_criteria:
  - 'AC-1: `cargo check -p acdd-state --no-default-features` succeeds with zero `rusqlite` types; `StateBackend`/`StateTx` CAS/upsert contract tests pass under default features; and `dead_tails` reports zero unused public APIs.'
status: planned
subtasks:
  - subtask_ref: gate-store-sqlite-feature-and-no-default-build
    title: "Gate rusqlite behind default store-sqlite = [\"dep:rusqlite\"] (with cfg-gated store/sqlite, store/memory, harness) and prove --no-default-features compilation"
  - subtask_ref: mvcc-cas-upsert-contracts-and-sqlite-hardening
    title: "Add ErrorCode::StorageError, ConfinedDir write/lock ops, LockRank + bounded acquire_ranked, PRAGMA trusted_schema = OFF + 0o600 backups, and explicit MVCC-safe CAS/upsert predicates in StateBackend/StateTx"
```

### task: platform-sys-ffi-consolidation-and-runner-hygiene

```yaml
task_ref: platform-sys-ffi-consolidation-and-runner-hygiene
target: "Introduce minimal ShutdownToken (Arc<AtomicBool> cancellation handle; ReloadEpoch/DrainGuard/SignalGuard land with their live CLI/MCP callers in Wave 2 STATE-002) in crates/acdd-core/src/platform/styx.rs (wired via pub mod styx; in platform/mod.rs) and consume it live in crates/acdd-state/src/runner/process.rs; fix the macOS RSS bug in existing acdd_core::platform::sys::exceeds_memory_budget() via real task_info/rusage (zero new unused APIs) and move ONLY the POSIX unsafe FFI helpers immediately consumed by crates/acdd-state/src/runner/process.rs and crates/acdd-state/src/usecases/lifecycle/io.rs (gethostname, process-group spawn/wait/kill, is_local_pid_alive) into crates/acdd-core/src/platform/sys.rs (zero unsafe left in runner/process.rs and usecases/lifecycle/io.rs, zero unused platform::sys APIs); fix early-? acdd-stdin-writer / ManagedChild leaks and enforce 0o600 permissions on run log files in runner/process.rs; add ConfinedDir::remove_dir_all in crates/acdd-core/src/fs/confined_dir.rs and consume it live in usecases/lifecycle/io.rs to confine remove_dir_all; apply LockRank::Traces on traces.lock in usecases/lifecycle/io.rs:282 and LockRank::Repo on repo.lock in usecases/lifecycle/repo_lock.rs:65 (burning ARCH-V010-NO-UNBOUNDED-LOCK in crates/acdd-state to 0 for AUD-005-02); and retire serde_json::Value in runner/waves.rs (burning ARCH-V010-RUNNER-NO-VALUE to 0)"
max_net_loc: 380
contract_revision: 2
depends_on:
  - feature-gated-store-sqlite-and-mvcc-cas-seam
tags:
  - default
scope:
  - crates/acdd-core/src/fs/confined_dir.rs
  - crates/acdd-core/src/platform/mod.rs
  - crates/acdd-core/src/platform/styx.rs
  - crates/acdd-core/src/platform/sys.rs
  - crates/acdd-state/src/runner/process.rs
  - crates/acdd-state/src/runner/waves.rs
  - crates/acdd-state/src/usecases/lifecycle/io.rs
  - crates/acdd-state/src/usecases/lifecycle/repo_lock.rs
invariants:
  - 'INV-CORE-LEAF: POSIX/Darwin `unsafe` FFI from `runner/process.rs` and `usecases/lifecycle/io.rs` consolidates strictly inside `acdd_core::platform::sys` alongside live `ShutdownToken` cancellation in `platform::styx`, bounded `LockRank::{Traces,Repo}` locks own `traces.lock` (`lifecycle/io.rs`) and `repo.lock` (`lifecycle/repo_lock.rs`), with zero `unused_public_api` and `0o600` run logs.'
acceptance_criteria:
  - 'AC-1: `runner/process.rs` and `usecases/lifecycle/io.rs` contain zero raw `libc::` FFI calls, early-`?` stdin-writer/child leak tests pass, `runner/waves.rs` passes `ARCH-V010-RUNNER-NO-VALUE`, `crates/acdd-state` passes `ARCH-V010-NO-UNBOUNDED-LOCK` with 0 violations (`AUD-005-02`), and `dead_tails` reports zero unused public APIs.'
status: planned
subtasks:
  - subtask_ref: shutdown-token-and-sys-ffi-consolidation
    title: "Add ShutdownToken in platform/styx.rs, ConfinedDir::remove_dir_all in fs/confined_dir.rs, fix macOS RSS in platform/sys.rs, and relocate runner/process.rs + usecases/lifecycle/io.rs POSIX FFI into platform/sys.rs"
  - subtask_ref: runner-process-hygiene-and-typed-waves
    title: "Fix ManagedChild/stdin-writer leaks with 0o600 logs, confine remove_dir_all + LockRank::Traces in lifecycle/io.rs, migrate repo.lock to LockRank::Repo in lifecycle/repo_lock.rs, and retire Value in runner/waves.rs"
```

### task: core-git-hardening-and-state-git-ops-consolidation

```yaml
task_ref: core-git-hardening-and-state-git-ops-consolidation
target: "Memoize match_segments and collapse consecutive '**' segments in crates/acdd-core/src/path_policy.rs (fixing exponential Glob ReDoS, 0 new pub APIs); bound crates/acdd-core/src/fs/confined_io.rs helper reads with explicit take(MAX) byte caps (0 new pub APIs); harden existing crates/acdd-core/src/git/ operations (GIT_TERMINAL_PROMPT=0, LC_ALL=C, GIT_OPTIONAL_LOCKS=0 on read-only ops, full STRIPPED_GIT_ENV_VARS incl. GIT_CONFIG_PARAMETERS/GIT_CONFIG_COUNT/GIT_EXTERNAL_DIFF/GIT_DIFF_OPTS/GIT_PAGER/GIT_LITERAL_PATHSPECS/GIT_NO_REPLACE_OBJECTS/GIT_SSH_COMMAND, --end-of-options/--/--literal-pathspecs injection guards, bounded stdout/blob caps + timeout + ShutdownToken on run_git_raw/git/blobs.rs, fallible Err instead of writer.join().expect() in git/exec.rs, fixing repo.rs:106 manual hex/SHA-256 OID validation and unbounded rev-list HEAD RAM load via is_ancestor) and add ONLY the exact GitWorktree methods immediately consumed in crates/acdd-state/src/git_ops/ and touched usecases/ in this task (diff_numstat/diff_hunks with -c core.quotePath=false -c diff.noprefix=false --no-ext-diff, commits_batch, read_blobs_bytes_batch, is_clean — code-indexer-only GitWorktree methods land with their live callers in Wave 2 CODE-002 so dead_tails = 0); pull all 4 raw git invocations out of usecases/ (submit/budget.rs:53,73 -> GitWorktree::diff_numstat/diff_hunks fixing --no-renames inflation, submit/archive.rs:461 git_command, lifecycle/archive_reconcile.rs:219 git_stdout) into git_ops/ backed by GitWorktree (burning ARCH-V010-NO-RAW-GIT-IN-USECASES in crates/acdd-state/ to 0); add --no-gpg-sign / -c commit.gpgsign=false in git_ops/{commit,repack,integrate}.rs, migrate git_ops/{worktree,integrate}.rs onto existing list_owned_worktrees_info and git_ops/repack.rs onto is_clean, eliminate double temp_index.write_tree() in git_ops/commit.rs, replace N+1 show loops with commits_batch, duplicate cat-file --batch framing in git_ops/snapshot.rs with read_blobs_bytes_batch, TOCTOU fs::copy in git_ops/task_snapshot.rs with ConfinedDir O_NOFOLLOW copy/write (zero dependency on Wave 1 CAS-001 clone_or_copy_confined), migrate all 6 unconfined atomic_write/atomic_replace calls in git_ops/ (commit.rs:483,488,558,600, task_snapshot.rs:296, worktree.rs:310) onto ConfinedDir::atomic_write (AUD-002-03), sort multi-repo locks canonically by git_common_dir in git_ops/ref_cleanup.rs under LockRank::Repo, and type raw &str OID params in touched git_ops/ helpers"
max_net_loc: 420
contract_revision: 2
depends_on:
  - platform-sys-ffi-consolidation-and-runner-hygiene
tags:
  - default
scope:
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd-core/src/fs/atomic.rs
  - crates/acdd-core/src/fs/confined_io.rs
  - crates/acdd-core/src/git/
  - tests/core/database_guard.rs
  - tests/core/fs_confinement.rs
  - tests/core/git_worktrees.rs
  - crates/acdd-state/src/git_ops/
  - crates/acdd-state/src/usecases/submit/budget.rs
  - crates/acdd-state/src/usecases/submit/archive.rs
  - crates/acdd-state/src/usecases/lifecycle/archive_reconcile.rs
invariants:
  - 'INV-GIT-SINGLE-OWNER: All Git execution in `acdd-state` routes through `git_ops/` backed by hardened `acdd_core::git::GitWorktree` (`ARCH-V010-NO-RAW-GIT-IN-USECASES = 0`), with zero unconsumed `GitWorktree` public methods, memoized ReDoS-safe `path_policy`, bounded `confined_io`, and `O_NOFOLLOW` `ConfinedDir` task-snapshot copies.'
acceptance_criteria:
  - 'AC-1: Glob ReDoS regression test completes in `< 10 ms`, `git_ops/` + `submit/{budget,archive}` + `lifecycle/archive_reconcile` pass `ARCH-V010-NO-RAW-GIT-IN-USECASES`, `--no-gpg-sign` and env-scrubbing unit tests pass, and `dead_tails` reports zero unused public APIs.'
status: planned
subtasks:
  - subtask_ref: harden-core-git-path-policy-and-confined-io
    title: "Memoize path_policy glob matching, bound confined_io reads, harden acdd_core::git env/flags/caps/OID/is_ancestor, and add state-consumed GitWorktree methods"
  - subtask_ref: consolidate-state-git-ops-and-retire-usecase-git
    title: "Route submit/{budget,archive} and lifecycle/archive_reconcile through git_ops/, eliminate N+1 show/cat-file/write_tree/GPG-hang/TOCTOU-copy defects, and enforce canonical LockRank::Repo ordering"
```

### task: impulse-transition-event-reducer-and-taps

```yaml
task_ref: impulse-transition-event-reducer-and-taps
target: "Introduce versioned TransitionEvent records, pure Impulse reducer, typed TraceRecord in observability/ (replacing untyped append_trace_event(event: &Value) across all 5 usecases emitters in scope), typed RunTombstoneSummary & RunTombstoneMetrics (schema_version: 1, #[serde(deny_unknown_fields)]) in observability/digest.rs (eliminating raw json! assembly), typed BlackboardPayload (Note | Decision(BudgetOverride | Text) | Finding | Blocker replacing raw JSON string parsing in types/records.rs), typed CandidateTree::{StateOnly, Tree(TreeOid)} in types/records.rs (consumed live in types/records.rs:191 with zero types -> machine import cycle, so dead_tails = 0 and both Wave 3 T9 and Wave 4 T10 share one upstream owner), TelemetryTap (writing schema_version: 1 confined .acdd/state-metrics.json and .acdd/state-snapshot.json via ConfinedDir::atomic_write + LockRank::StateSnapshot on .acdd/state-snapshot.lock with monotonic WriteSeq guard + schema_version: 1 worktree .acdd/run/active-claim.json and schema_version: 1 traces.jsonl, snapshot DTOs owned inside observability/, cfg-gating SQLite-dependent tests in observability/tests.rs behind feature = \"store-sqlite\") and OutboxTap ports — wired live into usecases/ lifecycle/claim/submit paths in this task so dead_tails = 0 — migrate the 2 unconfined atomic_write calls in usecases/commands/start.rs:290,300 onto ConfinedDir::atomic_write (AUD-002-03), fold machine/{scope,contention,review_cycles}.rs into machine/gate/{mod,lens,membrane,resonator,prism}.rs (reducing machine/ from 15 -> 14 entries under wide_directory <= 15), move ScopeBarrierPolicy (keeping fields pub(crate) until prepared-submit-two-phase-finalize retires the last external literal), detect_scope_violations, and Membrane::policy_for_node from machine/verify.rs into machine/gate/membrane.rs (wiring machine/verify.rs:273 as the first live caller so dead_tails = 0 and concurrent Wave 3 tasks Membrane and Resonator share one upstream constructor), and update all 10 importing src files plus state_integration/machine/{reopen_sync,schedule_claim_verify}.rs while preserving Wave 1 public DTO source compatibility on NodeKind/ClaimResp/ShowResp/RunTombstoneRecord so src/format/lifecycle.rs and tests/acdd/ compile untouched (breaking ClaimResp/DTO typing aligns with SQLite v7 in STATE-003)"
max_net_loc: 440
contract_revision: 9
depends_on:
  - platform-sys-ffi-consolidation-and-runner-hygiene
tags:
  - default
scope:
  - crates/acdd-state/src/types/mod.rs
  - crates/acdd-state/src/types/transitions.rs
  - crates/acdd-state/src/types/transition_events.rs
  - crates/acdd-state/src/types/records.rs
  - crates/acdd-state/src/machine/mod.rs
  - crates/acdd-state/src/machine/impulse/
  - crates/acdd-state/src/machine/gate/mod.rs
  - crates/acdd-state/src/machine/gate/lens.rs
  - crates/acdd-state/src/machine/gate/membrane.rs
  - crates/acdd-state/src/machine/gate/resonator.rs
  - crates/acdd-state/src/machine/gate/prism.rs
  - crates/acdd-state/src/machine/scope.rs
  - crates/acdd-state/src/machine/contention.rs
  - crates/acdd-state/src/machine/review_cycles.rs
  - crates/acdd-state/src/machine/claim.rs
  - crates/acdd-state/src/machine/verify.rs
  - crates/acdd-state/src/machine/schedule.rs
  - crates/acdd-state/src/machine/submit/mod.rs
  - crates/acdd-state/src/observability/
  - crates/acdd-state/src/store/traits.rs
  - crates/acdd-state/src/store/memory.rs
  - crates/acdd-state/src/store/sqlite/
  - crates/acdd-state/src/usecases/commands/task_ops.rs
  - docs/adr/0003-unified-profile-graph-and-state-machine.md
  - docs/architecture/test-harness.md
  - docs/memories/state-and-workflows.md
  - crates/acdd-state/src/validate.rs
  - crates/acdd-state/src/workflow/validate/gates.rs
  - crates/acdd-state/src/context/mod.rs
  - crates/acdd-state/src/usecases/overlay.rs
  - crates/acdd-state/src/usecases/lifecycle/mod.rs
  - crates/acdd-state/src/usecases/lifecycle/io.rs
  - crates/acdd-state/src/usecases/lifecycle/workspace.rs
  - crates/acdd-state/src/usecases/commands/start.rs
  - crates/acdd-state/src/usecases/commands/claim.rs
  - crates/acdd-state/src/usecases/verify/mod.rs
  - crates/acdd-state/src/usecases/submit/mod.rs
  - crates/acdd-state/src/usecases/submit/evaluation.rs
  - crates/acdd-state/src/usecases/submit/observations.rs
  - crates/acdd-state/src/usecases/submit/freshness.rs
  - crates/acdd-state/tests/state_integration.rs
  - crates/acdd-state/tests/state_integration/impulse/
  - crates/acdd-state/tests/state_integration/machine/reopen_sync.rs
  - crates/acdd-state/tests/state_integration/machine/schedule_claim_verify.rs
invariants:
  - 'INV-STATE-IMPULSE-SINGLE-REDUCER: Versioned `TransitionEvent` records persist deterministically and reduce into `TransitionPlan` through one `Impulse` reducer wired live into `usecases/`, `ScopeBarrierPolicy` + `detect_scope_violations` + `Membrane::policy_for_node` move into `machine/gate/membrane.rs` (keeping fields `pub(crate)` until `prepared-submit-two-phase-finalize` seals them), `TelemetryTap` atomically writes `.acdd/state-metrics.json` and `.acdd/state-snapshot.json` using `LockRank::StateSnapshot` (zero `unsafe` in `observability/`) with a monotonic `WriteSeq` guard preventing parallel-worker rollback plus `.acdd/run/active-claim.json`, and `OutboxTap` observes committed events passively.'
acceptance_criteria:
  - 'AC-1: Pure `RunHarness::in_memory()` and concurrency tests verify `TransitionEvent` versioning/persistence, deterministic reduction (`Claimed`, `ScopeAutoAdmitted`, `Verified`, `Passed`, `Rejected`, `BarrierParked`, `Exhausted`, `Settled`, `RunCompleted`), `WriteSeq`-ordered `TelemetryTap` snapshot writes (proving an out-of-order `seq = 10` writer never overwrites `seq = 11`), `.acdd/run/active-claim.json` updates, `OutboxTap` hook invocation, updated `state_integration/machine/{reopen_sync,schedule_claim_verify}.rs` imports, and zero `dead_tails` or broken `machine::scope`/`contention` imports.'
status: planned
subtasks:
  - subtask_ref: versioned-transition-events-reducer-and-taps
    title: "Define versioned TransitionEvent, Impulse reducer, typed TraceRecord/BlackboardPayload/RunTombstoneSummary, and live-wired TelemetryTap + OutboxTap observers"
  - subtask_ref: fold-gate-optics-and-update-imports
    title: "Fold machine/{scope,contention,review_cycles}.rs plus ScopeBarrierPolicy/detect_scope_violations/Membrane::policy_for_node into machine/gate/ and rewire all 10 src callers plus 2 state_integration/machine test files"
```

### task: lens-context-budgeter-and-tiers-split

```yaml
task_ref: lens-context-budgeter-and-tiers-split
target: "Consolidate 6-tier ClaimResp budgeting and domain-agnostic repackaging into machine/gate/lens.rs (24 KiB compact / 48 KiB full ceilings; wrapping existing acdd_core::pack_knapsack_indices in uniform ContextCandidate packing inside context/pack.rs without hardcoded JSON byte-length offsets 23/18/25/16 — physical removal of pack_knapsack_indices from crates/acdd-core/src/response.rs + tests/acdd/ lands atomically in Wave 5 STATE-005 so Wave 1 has zero overlap with CODE-001 and zero duplicates.exact), split context/tiers.rs (924 LOC) along domain seams below 600 prod LOC, fix render_claim_prompt_markdown chained .replace() recursive expansion bug via a single-pass template tokenizer, replace full-log read_to_string in resolve_rework_diagnostics with SeekFrom::End tail reads, remove hardcoded limit: 100 silent blackboard truncation and hardcoded agent == \"builder\" fallback, drop dead ProofDef::ResolvedNamed references in context/budget.rs:514 and context/tests/seams_and_manifest.rs:227 (preparing variant deletion in Wave 6b), and invert upward context -> usecases/runner imports cleanly (moving ClaimEnvelopeBudget into context/types.rs re-exported by usecases/config.rs, SessionAction into types/ re-exported by runner/waves.rs, and context/slices.rs test helper out of usecases/archive_notes.rs while preserving ClaimResp/ShowResp public field compatibility across Wave 1; typed ClaimBrief cutover lands alongside SQLite v7 in STATE-003)"
max_net_loc: 360
contract_revision: 4
depends_on:
  - impulse-transition-event-reducer-and-taps
tags:
  - default
scope:
  - crates/acdd-state/src/machine/gate/lens.rs
  - crates/acdd-state/src/context/
  - crates/acdd-state/src/types/mod.rs
  - crates/acdd-state/src/usecases/config.rs
  - crates/acdd-state/src/usecases/archive_notes.rs
  - crates/acdd-state/src/runner/waves.rs
invariants:
  - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Lens` enforces deterministic `24 KiB` compact and `48 KiB` full `ClaimResp` ceilings with fail-closed Tier 1 protection, `SeekFrom::End` tail reads, and zero upward `context -> usecases/runner` imports.'
acceptance_criteria:
  - 'AC-1: `context/tiers.rs` splits into modules `<= 600` prod LOC, `context/` has zero upward imports to `usecases/` or `runner/`, and budget matrices prove `24 KiB` compact and `48 KiB` `detail="full"` tier allocations.'
status: planned
subtasks:
  - subtask_ref: lens-24k-48k-budget-and-import-inversion
    title: "Wire gate::Lens 24/48 KiB budgeting over uniform ContextCandidate packing, fix template expansion + tail reads, and invert context -> usecases/runner imports"
  - subtask_ref: split-context-tiers-along-seams
    title: "Split context/tiers.rs along diagnostic, slice, and knapsack-packing domain seams below 600 prod LOC"
```

### task: workflow-schema-inherit-and-typed-ids

```yaml
task_ref: workflow-schema-inherit-and-typed-ids
target: "Replace hardcoded domain == \"docs\" in workflow/schema/gates.rs using already-existing DomainCapabilities.supports_collection_context (burning ARCH-V010-WORKFLOW-NO-HARDCODED-DOMAIN-BRANCH to 0 with zero edits to crates/acdd-core/src/ports/; full ADR 0023 ExtensionManifest/BinaryManifestBundle ships with live host consumers in Wave 2 STATE-002 and TestRunnerKind ships with CommandRunnerPort in Wave 2 STATE-003), normalize scalar call: <ext>.<action> + with: and ordered list call: [...] CallEntry into GateDef.calls: Vec<CallRef>, add GateDef.executor: Option<ExecutorRef> and WorkflowDef.extensions: { required, optional }, fix RawGateDef #[serde(skip_serializing)] corruption on ResolvedWorkflow.gate_templates and WorkingGate::expand_template silently dropping children/patches, delete legacy REMOVED_REFS table (keeping ProofDef::ResolvedNamed and its exhaustive match arm in workflow/validate/gates/ compiling until Wave 7 patch-field-and-transition-plan-cleanup deletes the variant and all remaining exhaustive arms atomically), move CommandDef::deserialize and guidance budgeting out of shell_template.rs, validate SwarmSupervisorDef.wake_on via a closed SupervisorWakeTrigger enum and stop polluting known_gates with profile.proofs.keys(), replace raw std::fs::symlink_metadata(\".acdd/workflows/default.yaml\") in workflow/inherit.rs with ConfinedDir + DEFAULT_WORKFLOW_PATH (ARCH-V010-NO-HARDCODED-ACDD-DOTDIR = 0 in workflow/), parse workflow dotted IDs once into typed GateId/CommandId/AgentId/DomainCheckId/ContextLensId/GuidanceId/WorkflowTag (retiring .split_once('.') in workflow/inherit/working.rs under ARCH-V010-NO-DOTTED-ID-SPLIT; WhenEvalContext typed-view cutover and workflow/when.rs move atomically with machine/swarm/ in Wave 6 state-store-factory-clock-and-typed-contracts), inject workflows_dirs into workflow/inherit.rs from usecases/{lifecycle/workspace,commands/start_spec}.rs (retiring all 3 nested load_adapter calls under ARCH-V010-NO-NESTED-LOAD-ADAPTER = 0 in acdd-state), replace synthetic __scope__.rs probe in workflow/shell_template.rs with CompiledGlobSet::matches_dir_prefix (ARCH-V010-NO-SYNTHETIC-GLOB-PROBE = 0), derive ResourceLimits::default().max_metadata_bytes from acdd_core::config::MAX_METADATA_BYTES, and replace workflow/validate/gates.rs -> workflow/validate/gates/mod.rs (physically deleting the flat .rs file so directory + file never coexist under wide_directory <= 15) below 600 prod LOC"
max_net_loc: 420
contract_revision: 7
depends_on:
  - impulse-transition-event-reducer-and-taps
tags:
  - default
scope:
  - crates/acdd-state/src/workflow/schema/
  - crates/acdd-state/src/workflow/inherit.rs
  - crates/acdd-state/src/workflow/inherit/
  - crates/acdd-state/src/workflow/shell_template.rs
  - crates/acdd-state/src/workflow/limits.rs
  - crates/acdd-state/src/workflow/validate/mod.rs
  - crates/acdd-state/src/workflow/validate/gates.rs
  - crates/acdd-state/src/workflow/validate/gates/
  - crates/acdd-state/src/usecases/lifecycle/workspace.rs
  - crates/acdd-state/src/usecases/commands/start_spec.rs
invariants:
  - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `workflow/validate/gates.rs` stays `<= 600` prod LOC, `workflow/inherit.rs` uses `ConfinedDir` + injected `workflows_dirs`, and workflow schema/validation preserve deterministic diagnostics with zero `acdd-core/src/ports/` collisions.'
acceptance_criteria:
  - 'AC-1: All `workflow/validate/gates/` modules measure `<= 600` prod LOC, `workflow/schema/` + `inherit.rs` + `inherit/working.rs` + `shell_template.rs` + `usecases/lifecycle/workspace.rs` burn the 5 touched `ARCH-V010-*` rules cleanly (`WORKFLOW-NO-HARDCODED-DOMAIN-BRANCH`, `NO-HARDCODED-ACDD-DOTDIR`, `NO-NESTED-LOAD-ADAPTER`, `NO-DOTTED-ID-SPLIT` in `workflow/inherit/working.rs`, `NO-SYNTHETIC-GLOB-PROBE`), and profile validation suites pass.'
status: planned
subtasks:
  - subtask_ref: harden-workflow-schema-inherit-and-typed-ids
    title: "Fix RawGateDef/expand_template bugs, normalize GateDef.calls/executor/extensions, retire hardcoded docs branch + nested load_adapter + dotted splits in working.rs + synthetic glob probe"
  - subtask_ref: split-validate-gates-by-rule-domain
    title: "Replace workflow/validate/gates.rs with workflow/validate/gates/{mod,topology,proofs,parallel}.rs below 600 prod LOC"
```

### task: machine-inputs-domain-split

```yaml
task_ref: machine-inputs-domain-split
target: "Replace flat crates/acdd-state/src/machine/inputs.rs (955 LOC) with cohesive domain submodules crates/acdd-state/src/machine/inputs/{mod,claim,verify,submit,lifecycle}.rs below 600 prod LOC (physically deleting machine/inputs.rs so directory + file never coexist under wide_directory <= 15) while keeping the exhaustive ProofDef::ResolvedNamed match arm (line 832) compiling until Wave 7 patch-field-and-transition-plan-cleanup deletes the variant and all remaining arms atomically, and preserving public re-exports of MachineProfileInput/MachineGateDef from machine/inputs/mod.rs so all 29 importing files across acdd-state compile untouched with zero blast radius"
max_net_loc: 280
contract_revision: 3
depends_on:
  - workflow-schema-inherit-and-typed-ids
tags:
  - default
scope:
  - crates/acdd-state/src/machine/inputs.rs
  - crates/acdd-state/src/machine/inputs/
invariants:
  - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `machine/inputs.rs` stays `<= 600` prod LOC with zero behavioral or API drift across its 29 callers.'
acceptance_criteria:
  - 'AC-1: All `machine/inputs/` modules measure `<= 600` prod LOC, flat `machine/inputs.rs` is deleted, and all machine/profile unit tests pass.'
status: planned
subtasks:
  - subtask_ref: split-machine-inputs-by-action
    title: "Decompose machine/inputs.rs into cohesive claim, verify, submit, and lifecycle input submodules preserving MachineProfileInput/MachineGateDef re-exports"
```

### task: membrane-single-scope-barrier-owner

```yaml
task_ref: membrane-single-scope-barrier-owner
target: "Consolidate ScopeBarrierPolicy evaluation, protected_paths, lazy auto-admission, scope contention, and independent_from enforcement inside gate::Membrane across machine/gate/membrane.rs, machine/verify.rs, usecases/commands/claim.rs, and usecases/verify/ using the Membrane::policy_for_node constructor established in impulse-transition-event-reducer-and-taps (retiring usecases/verify/mod.rs:334 and machine/verify.rs test literals while keeping ScopeBarrierPolicy fields pub(crate) and preserving Membrane::policy_for_node signature until prepared-submit-two-phase-finalize retires the last external literals and privatizes fields), retire remaining .split_once('.') dotted-ID splits in machine/verify.rs & usecases/verify/checks.rs, retire raw json! artifacts in machine/verify.rs & usecases/verify/{claims,mod}.rs, and thread &dyn Clock into usecases/verify/{mod,action}.rs"
max_net_loc: 340
contract_revision: 5
depends_on:
  - impulse-transition-event-reducer-and-taps
tags:
  - default
scope:
  - crates/acdd-state/src/machine/gate/membrane.rs
  - crates/acdd-state/src/machine/verify.rs
  - crates/acdd-state/src/usecases/commands/claim.rs
  - crates/acdd-state/src/usecases/verify/
invariants:
  - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Membrane` is the sole evaluator of `ScopeBarrierPolicy` (`ScopeMode`, `protected_paths`, `allow_protected_paths`, `extend_scope`, `independent_from`) across `claim` and `verify`, preserving `ScopeBarrierPolicy` field visibility until `prepared-submit-two-phase-finalize` seals construction.'
acceptance_criteria:
  - 'AC-1: `machine/verify.rs`, `machine/gate/membrane.rs`, `usecases/commands/claim.rs`, and `usecases/verify/` route exclusively through `gate::Membrane::policy_for_node`, protected-path / scope-contention checks behave identically across `claim` and `verify`, and `verify/` burns `ARCH-V010-NO-DOTTED-ID-SPLIT` and ambient clock calls cleanly.'
status: planned
subtasks:
  - subtask_ref: membrane-policy-constructor
    title: "Consolidate unified ScopeBarrierPolicy evaluation, protected_paths, lazy admission, and contention rules inside machine/gate/membrane.rs"
  - subtask_ref: rewire-claim-and-verify-to-membrane
    title: "Route machine/verify.rs, claim.rs, and usecases/verify/ through Membrane::policy_for_node and retire raw json!/dotted splits/ambient clocks in verify/"
```

### task: resonator-target-node-freshness-and-proof

```yaml
task_ref: resonator-target-node-freshness-and-proof
target: "Move target-node TreeOid, execution_digest_salt, need/any_of, and max_net_loc proof verification into gate::Resonator (CommandRunnerPort / TestExecutionObservation / multi-language TestRunnerKind stay cleanly in Wave 2 STATE-003 spawner-env-allowlist-scrubbing per AUD-002-05 with zero duplicate scope), type AcceptedSnapshotArtifact (schema_version: 1, #[serde(deny_unknown_fields)]) in machine/submit/proofs.rs, consume T4's CandidateTree::{StateOnly, Tree(TreeOid)} in machine/submit/need.rs:164 and usecases/submit/freshness.rs:391, rewire usecases/submit/freshness.rs:275 onto gate::Membrane::policy_for_node (established in impulse-transition-event-reducer-and-taps), thread &dyn Clock into freshness.rs, and bind freshness.rs strictly to target-node context"
max_net_loc: 320
contract_revision: 5
depends_on:
  - impulse-transition-event-reducer-and-taps
tags:
  - default
scope:
  - crates/acdd-state/src/machine/gate/resonator.rs
  - crates/acdd-state/src/usecases/submit/freshness.rs
  - crates/acdd-state/src/machine/submit/need.rs
  - crates/acdd-state/src/machine/submit/proofs.rs
invariants:
  - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Resonator` binds `DomainCheckReq` freshness, `TreeOid`, and `execution_digest_salt` strictly to the target node rather than predecessor context.'
acceptance_criteria:
  - 'AC-1: Target-node `freshness.rs` and `Resonator` stale-marking tests reject predecessor-bound drift, route scope checks through `Membrane::policy_for_node`, emit typed `AcceptedSnapshotArtifact`, and pass salted `TreeOid` verification.'
status: planned
subtasks:
  - subtask_ref: resonator-proof-and-salt-owner
    title: "Implement Resonator target-node proof, need:/any_of, TreeOid salt verification, and typed AcceptedSnapshotArtifact"
  - subtask_ref: bind-freshness-to-target-node
    title: "Bind usecases/submit/freshness.rs DomainCheckReq construction strictly to target-node context, Membrane::policy_for_node, and Clock"
```

### task: prism-attempt-ledger-and-failed-only-barrier

```yaml
task_ref: prism-attempt-ledger-and-failed-only-barrier
target: "Implement unified AttemptLedger inside gate::Prism as the single internal retry/exhaustion/review-cycle engine (preserving NodeRecord/RunRecord projection fields across Wave 1 so src/format/lifecycle.rs and tests/acdd/ compile untouched until STATE-003 SQLite v7 drops the legacy columns), type FindingsArtifact (schema_version: 1, #[serde(deny_unknown_fields)], fixing dropped trace_row_id and retiring raw json!) in machine/submit/parallel/findings.rs, delete all 5 legacy persisted-workflow JSON rewriters (normalize_legacy_persisted_workflow, normalize_legacy_roles, normalize_legacy_save_policy, normalize_legacy_tasks_field, normalize_legacy_gate_value), and implement parallel retry: all | failed_only subtree lifecycle without reviving when: false skipped nodes"
max_net_loc: 420
contract_revision: 4
depends_on:
  - workflow-schema-inherit-and-typed-ids
tags:
  - default
scope:
  - crates/acdd-state/src/types/records.rs
  - crates/acdd-state/src/machine/gate/prism.rs
  - crates/acdd-state/src/machine/inputs/profile.rs
  - crates/acdd-state/src/machine/inputs/lifecycle.rs
  - crates/acdd-state/src/machine/submit/reject.rs
  - crates/acdd-state/src/machine/submit/exhaustion.rs
  - crates/acdd-state/src/machine/submit/parallel/
  - crates/acdd-state/src/workflow/schema/mod.rs
  - crates/acdd-state/src/workflow/schema/gates.rs
  - crates/acdd-state/src/workflow/validate/mod.rs
  - crates/acdd-state/src/workflow/validate/retry.rs
invariants:
  - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Prism` owns all retry, exhaustion, and review-cycle accounting through `AttemptLedger`, deletes all 5 `normalize_legacy_*` workflow shims, and preserves `when: false` skipped nodes across `retry: failed_only` resets (physical column/field deletion aligns with `STATE-003` SQLite v7 cutover).'
acceptance_criteria:
  - 'AC-2: Pure machine matrices prove `retry: failed_only` resets only failed parallel shards, keeps passed siblings `Completed`, never revives `when: false` skipped nodes, and rejects invalid retry schema configs; all 5 `normalize_legacy_*` functions are physically deleted.'
status: planned
subtasks:
  - subtask_ref: prism-attempt-ledger-and-schema
    title: "Add retry: all | failed_only schema/validation (declaring mod retry in workflow/validate/mod.rs), unify counter logic in AttemptLedger, and delete all 5 normalize_legacy_* shims"
  - subtask_ref: failed-only-parallel-subtree-reset
    title: "Update parallel barrier settlement and propagation to reset strictly failed shards while preserving Completed and Skipped states"
```

### task: prepared-submit-two-phase-finalize

```yaml
task_ref: prepared-submit-two-phase-finalize
target: "Replace double evaluate_submit and manual TransitionPlan literals across submit/ with two-phase PreparedSubmit -> finalize_with_commit_oid, add domain-agnostic allowed_scope: Vec<String> to SavePolicy::Handoff in workflow/schema/save.rs (updating HandoffSaveConfig literals in harness.rs and workflow/schema/mod.rs and non-terminal handoff validation in workflow/validate/gates/ so handoff can appear anywhere in a workflow whenever gate.pass.is_some(), verifying immutable: true TreeOid equality outside allowed_scope while admitting declared terminal closure paths inside allowed_scope, and rolling back modified/created allowed_scope paths to T_accepted via GitWorktree/ConfinedDir if any mid-chain Closure action fails before commit finalization for strict retry idempotency per ADR 0023, with zero hardcoded close_audits flags), type GateReportArtifact (schema_version: 1, #[serde(deny_unknown_fields)]) in usecases/submit/post_save.rs and migrate usecases/submit/post_save.rs:540 onto ConfinedDir::atomic_write (AUD-002-03), retire raw json! assembly in machine/submit/mod.rs, route the final 2 ScopeBarrierPolicy literals in machine/submit/mod.rs:217 and usecases/submit/observations.rs:201 through gate::Membrane::policy_for_node and privatize ScopeBarrierPolicy fields inside machine/gate/membrane.rs so zero external literals can exist, thread &dyn Clock into submit/{mod,evaluation,observations,post_save}.rs, replace \"@all\" in evaluation.rs:167 with BlackboardRecipient::All, and verify failpoint crash recovery"
max_net_loc: 420
contract_revision: 5
depends_on:
  - membrane-single-scope-barrier-owner
  - resonator-target-node-freshness-and-proof
  - prism-attempt-ledger-and-failed-only-barrier
tags:
  - default
scope:
  - crates/acdd-state/src/workflow/schema/save.rs
  - crates/acdd-state/src/workflow/schema/mod.rs
  - crates/acdd-state/src/workflow/validate/gates/
  - crates/acdd-state/src/harness.rs
  - crates/acdd-state/src/machine/gate/membrane.rs
  - crates/acdd-state/src/usecases/submit/mod.rs
  - crates/acdd-state/src/usecases/submit/post_save.rs
  - crates/acdd-state/src/usecases/submit/evaluation.rs
  - crates/acdd-state/src/usecases/submit/observations.rs
  - crates/acdd-state/src/machine/submit/mod.rs
  - crates/acdd-state/tests/state_integration.rs
  - crates/acdd-state/tests/state_integration/submit_two_phase/
invariants:
  - 'INV-SUBMIT-TWO-PHASE-RECOVERY: `evaluate_submit` executes once per submission via `PreparedSubmit -> finalize_with_commit_oid`, zero external `ScopeBarrierPolicy` literals remain (`ScopeBarrierPolicy` fields are privatized inside `machine/gate/membrane.rs`), `SavePolicy::Handoff.allowed_scope` is non-terminal when `gate.pass.is_some()`, and retrying after a crash between Git commit creation and state commit recovers idempotently without orphan commits.'
acceptance_criteria:
  - 'AC-1: Failpoint-injected crash tests between Git commit creation and `finalize_with_commit_oid` recover cleanly on retry with zero duplicate commits or stale `TransitionPlan` state, `ScopeBarrierPolicy` construction is sealed private inside `machine/gate/membrane.rs`, and non-terminal `handoff.allowed_scope` validation + rollback tests pass.'
status: planned
subtasks:
  - subtask_ref: two-phase-prepared-submit-wiring
    title: "Implement PreparedSubmit -> finalize_with_commit_oid, non-terminal HandoffSaveConfig.allowed_scope (incl. harness.rs, workflow/schema/mod.rs, workflow/validate/gates/), retire final 2 ScopeBarrierPolicy literals and privatize fields in gate/membrane.rs"
  - subtask_ref: failpoint-crash-recovery-tests
    title: "Add failpoint-gated crash-recovery integration tests proving idempotent recovery between commit creation and finalize"
```

### task: claim-and-run-usecase-splits

```yaml
task_ref: claim-and-run-usecase-splits
target: "Replace usecases/commands/claim.rs (978 LOC) -> usecases/commands/claim/mod.rs (eliminating triple redundant load_active_run_graph/collect_external_satisfied_deps passes) and usecases/run.rs (874 LOC) -> usecases/run/mod.rs (deleting dead SessionCache, replacing silent 0..1024/0..256 loop exits with explicit diagnostic halt, and tail-reading runner logs instead of full read_to_string; physically deleting flat .rs files so directory + file never coexist under wide_directory <= 15) along domain seams below 600 prod LOC, eliminating their manual TransitionPlan literals via Impulse"
max_net_loc: 340
contract_revision: 3
depends_on:
  - lens-context-budgeter-and-tiers-split
  - membrane-single-scope-barrier-owner
tags:
  - default
scope:
  - crates/acdd-state/src/usecases/commands/claim.rs
  - crates/acdd-state/src/usecases/commands/claim/
  - crates/acdd-state/src/usecases/run.rs
  - crates/acdd-state/src/usecases/run/
invariants:
  - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: `claim` and `run` use-case submodules each stay `<= 600` prod LOC with zero manual `TransitionPlan` literals and zero API surface drift.'
acceptance_criteria:
  - 'AC-3: All split modules under `usecases/commands/claim/` and `usecases/run/` compile cleanly below 600 prod LOC with zero manual `TransitionPlan` literals and pass existing `state_integration` suites.'
status: planned
subtasks:
  - subtask_ref: split-claim-command-usecases
    title: "Split usecases/commands/claim.rs into cursor selection, worktree materialization, and context assembly modules and route transitions through Impulse"
  - subtask_ref: split-run-orchestration-usecases
    title: "Split usecases/run.rs into wave dispatch, step execution, and trace/session accounting modules and route transitions through Impulse"
```

### task: state-store-factory-clock-and-typed-contracts

```yaml
task_ref: state-store-factory-clock-and-typed-contracts
target: "Introduce StateStoreFactory (open_backend/open_reader with custom userinfo-redacting Debug/Display on StateStoreUrl and driver-agnostic StateBackendOptions/RestoredActiveRun in store/, preserving SqliteBackendOptions compatibility alias in store/sqlite/mod.rs) and migrate all 8 concrete store/sqlite leak files across usecases/{mod,config,overlay,queries/readonly,lifecycle/{io,archive_reconcile},deps/{syntax,external}}.rs onto StateStoreFactory (burning ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES to 0 with zero dead_tails and recovering cleanly from all 4 poisoned cache/roadmap Mutexes in usecases/overlay.rs under ARCH-V010-NO-LOCK-POISON-EXPECT); wire constructor-injected Clock across all remaining ambient now_utc_iso_ms()/unix_epoch_ms() calls in usecases/{lifecycle/archive_reconcile.rs,queries.rs} and runner/spawner.rs:210 (burning ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE to 0); type ArchiveMetricsSummary (schema_version: 1, #[serde(deny_unknown_fields)]) in crates/acdd-state/src/usecases/archive_notes.rs, migrate the final unconfined atomic_write site in usecases/commands/run_ops.rs:255 onto ConfinedDir::atomic_write (burning ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE to 0 across crates/acdd-state for AUD-002-03), and retire raw Value mutation in usecases/commands/run_ops.rs & raw json! in machine/graph.rs (burning ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS to 0); replace remaining raw '@all'/'@agent:...' strings across swarm_ops, machine/swarm/ctx.rs, machine/submit/swarm_transitions.rs, and store/sqlite/notify.rs with typed BlackboardRecipient (burning ARCH-V010-NO-RAW-MENTION-STR to 0); complete WhenEvalContext typed-view cutover (SpecWhenView/DiffWhenView/GateStatusMap) + .split_once('.') cleanup atomically across workflow/when.rs and machine/swarm/{ctx,materialize,task_match}.rs (burning ARCH-V010-NO-VALUE-IN-WHEN-CTX to 0); replace the usecases/lifecycle/runs.rs:216 zero-tree sentinel via T4's CandidateTree (completing STATE-001's 5/19 zero-tree sentinel burndown while the remaining 14/19 Wave 1 TreeOid compatibility sites belong to STATE-003); and fold usecases/queries.rs into usecases/queries/mod.rs (reducing usecases/ from 15 -> 14 entries under wide_directory <= 15)"
max_net_loc: 380
contract_revision: 3
depends_on:
  - core-git-hardening-and-state-git-ops-consolidation
  - machine-inputs-domain-split
  - prepared-submit-two-phase-finalize
  - claim-and-run-usecase-splits
tags:
  - default
scope:
  - crates/acdd-state/src/store/
  - crates/acdd-state/src/usecases/mod.rs
  - crates/acdd-state/src/usecases/config.rs
  - crates/acdd-state/src/usecases/overlay.rs
  - crates/acdd-state/src/usecases/queries.rs
  - crates/acdd-state/src/usecases/queries/
  - crates/acdd-state/src/usecases/lifecycle/
  - crates/acdd-state/src/usecases/deps/
  - crates/acdd-state/src/usecases/archive_notes.rs
  - crates/acdd-state/src/usecases/commands/run_ops.rs
  - crates/acdd-state/src/usecases/swarm_ops.rs
  - crates/acdd-state/src/runner/spawner.rs
  - crates/acdd-state/src/workflow/when.rs
  - crates/acdd-state/src/machine/graph.rs
  - crates/acdd-state/src/machine/swarm/
  - crates/acdd-state/src/machine/submit/swarm_transitions.rs
invariants:
  - 'INV-STATE-STORE-CONFINED: Zero concrete `SqliteStateBackend`/`SqliteStateReader`/`store::sqlite` imports remain outside `store/sqlite/` (`ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES = 0`), zero ambient clock calls (`ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE = 0`), zero raw JSON state artifacts (`ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS = 0`), zero raw mention strings (`ARCH-V010-NO-RAW-MENTION-STR = 0`), zero `serde_json::Value` fields on `WhenEvalContext` (`ARCH-V010-NO-VALUE-IN-WHEN-CTX = 0`), zero `.lock().expect()` panics (`ARCH-V010-NO-LOCK-POISON-EXPECT = 0`), and zero unconfined `atomic_write`/`atomic_replace` calls (`ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE = 0`) remain in `crates/acdd-state`.'
acceptance_criteria:
  - 'AC-1: `cargo check -p acdd-state --no-default-features` and `cargo test -p acdd-state --features test-support,failpoints` pass with all 7 `ARCH-V010-*` rules at 0 violations in `crates/acdd-state` (`runs.rs:216` migrated to `CandidateTree` as the 5th of 5 `STATE-001` zero-tree sites) and zero `dead_tails`.'
status: planned
subtasks:
  - subtask_ref: state-store-factory-and-clock-injection
    title: "Introduce StateStoreFactory/StateStoreUrl/StateBackendOptions and migrate all 8 usecases store/sqlite callers, recover poisoned Mutexes in overlay.rs, and route remaining ambient clock reads (incl. runner/spawner.rs) through Clock"
  - subtask_ref: typed-archive-notes-when-ctx-mentions-and-queries-fold
    title: "Type ArchiveMetricsSummary, BlackboardRecipient, and WhenEvalContext across workflow/when.rs + machine/swarm/, confine run_ops.rs:255 atomic_write, migrate runs.rs:216 to CandidateTree, and fold usecases/queries.rs into queries/mod.rs"
```

### task: patch-field-and-transition-plan-cleanup

```yaml
task_ref: patch-field-and-transition-plan-cleanup
target: "Replace all 11 Option<Option<T>> fields on NodeStatusPatch with closed PatchField<T> (Unset | Clear | Set), remove TransitionPlan.significant_transition (routing transition tracking cleanly through versioned TransitionEvents), and atomically delete the dead ProofDef::ResolvedNamed variant from workflow/schema/commands_proofs.rs together with all remaining exhaustive match arms in workflow/validate/gates/, machine/inputs/, and tests/state_integration/profile/embedded_and_schema.rs:266, updating every production caller across types/, store/sqlite/, machine/, usecases/run/, and workflow/ plus all 7 affected state_integration test files explicitly in scope"
max_net_loc: 300
contract_revision: 2
depends_on:
  - state-store-factory-clock-and-typed-contracts
tags:
  - default
scope:
  - crates/acdd-state/src/types/mod.rs
  - crates/acdd-state/src/types/transitions.rs
  - crates/acdd-state/src/store/sqlite/tx.rs
  - crates/acdd-state/src/store/sqlite/tx_ops.rs
  - crates/acdd-state/src/machine/claim.rs
  - crates/acdd-state/src/machine/inputs/
  - crates/acdd-state/src/machine/reopen.rs
  - crates/acdd-state/src/machine/impulse/
  - crates/acdd-state/src/machine/gate/
  - crates/acdd-state/src/machine/submit/mod.rs
  - crates/acdd-state/src/machine/submit/reject.rs
  - crates/acdd-state/src/machine/submit/parallel/barrier.rs
  - crates/acdd-state/src/machine/submit/parallel/propagation.rs
  - crates/acdd-state/src/machine/submit/parallel/task_unlock.rs
  - crates/acdd-state/src/machine/sync/mod.rs
  - crates/acdd-state/src/machine/sync/patch.rs
  - crates/acdd-state/src/machine/tree/patch.rs
  - crates/acdd-state/src/usecases/run/
  - crates/acdd-state/src/workflow/schema/common.rs
  - crates/acdd-state/src/workflow/schema/commands_proofs.rs
  - crates/acdd-state/src/workflow/validate/gates/
  - crates/acdd-state/tests/state_integration/harness_meta.rs
  - crates/acdd-state/tests/state_integration/impulse/
  - crates/acdd-state/tests/state_integration/machine/helpers.rs
  - crates/acdd-state/tests/state_integration/profile/docs_lifecycle_and_blueprint.rs
  - crates/acdd-state/tests/state_integration/profile/embedded_and_schema.rs
  - crates/acdd-state/tests/state_integration/roadmap_query_waves/multi_run_and_next.rs
  - crates/acdd-state/tests/state_integration/sqlite.rs
  - crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs
invariants:
  - 'INV-STATE-IMPULSE-SINGLE-REDUCER: `NodeStatusPatch` represents unset/clear/set strictly via closed `PatchField<T>`, `TransitionPlan.significant_transition` is physically removed in favor of versioned `TransitionEvent`s, and dead `ProofDef::ResolvedNamed` plus all remaining exhaustive match arms are deleted atomically with zero broken production or `state_integration` callers.'
acceptance_criteria:
  - 'AC-1: `cargo check -p acdd-state --no-default-features` and `cargo test -p acdd-state --features test-support,failpoints` compile and pass with zero `Option<Option<T>>` fields on `NodeStatusPatch`, zero `significant_transition` references, zero `ProofDef::ResolvedNamed` references, and zero `dead_tails`.'
status: planned
subtasks:
  - subtask_ref: patch-field-and-drop-significant-transition
    title: "Replace NodeStatusPatch Option<Option<T>> fields with PatchField<T> and drop TransitionPlan.significant_transition across all src and state_integration consumers"
  - subtask_ref: delete-dead-proof-def-resolved-named
    title: "Atomically delete dead ProofDef::ResolvedNamed from workflow/schema/commands_proofs.rs and remove its exhaustive match arms in workflow/validate/gates/, machine/inputs/, and profile/embedded_and_schema.rs"
```

### task: state-parallel-retry-e2e-and-docs

```yaml
task_ref: state-parallel-retry-e2e-and-docs
target: "Add end-to-end parallel retry: failed_only integration suite in crates/acdd-state/tests/state_integration/parallel_retry/ exercising Prism retry: failed_only, Resonator target-node freshness, and PreparedSubmit crash recovery without reviving when: false skipped nodes; rewrite crates/acdd-state/AGENTS.md under the Control Tower / Impulse / 4 Gate Optics / ADR 0023 Class 1 Core & handoff.allowed_scope architecture with an explicit submodule ownership table (machine/impulse/ = single TransitionEvent reducer; machine/gate/{lens,membrane,resonator,prism}.rs = pure gate optics & scope/path checks; usecases/submit/mod.rs = submit orchestration only; usecases/submit/post_save.rs = SavePolicy::{Commit,Handoff,Snapshot} Git save/drift/rollback mechanics; store/ = StateStoreFactory & feature-gated drivers; observability/ = TelemetryTap/OutboxTap snapshots; git_ops/ = sole GitWorktree adapter in acdd-state); and document retry: all | failed_only, handoff.allowed_scope, and gate optics in docs/reference/workflows.md"
max_net_loc: 320
contract_revision: 2
depends_on:
  - patch-field-and-transition-plan-cleanup
tags:
  - default
scope:
  - crates/acdd-state/AGENTS.md
  - crates/acdd-state/tests/state_integration.rs
  - crates/acdd-state/tests/state_integration/parallel_retry/
  - docs/reference/workflows.md
invariants:
  - 'INV-GATE-OPTICS-SINGLE-OWNERS: End-to-end `parallel_retry/` workflows exercise `Prism` `retry: failed_only`, `Resonator` target-node freshness, and `PreparedSubmit` without reviving `when: false` nodes, and `crates/acdd-state/AGENTS.md` + `docs/reference/workflows.md` match live code.'
acceptance_criteria:
  - 'AC-2: `cargo check -p acdd-state --no-default-features` and `cargo test -p acdd-state --features test-support,failpoints` pass (including `parallel_retry/`), and `docs/reference/workflows.md` accurately documents `retry: all | failed_only` with zero broken links.'
status: planned
subtasks:
  - subtask_ref: parallel-retry-e2e-matrix
    title: "Add crates/acdd-state/tests/state_integration/parallel_retry/ end-to-end matrices covering retry: failed_only, Resonator, and PreparedSubmit"
  - subtask_ref: update-state-agents-and-workflows-docs
    title: "Rewrite crates/acdd-state/AGENTS.md under ADR 0023 and document retry: all | failed_only, handoff.allowed_scope, and gate optics in docs/reference/workflows.md"
```
