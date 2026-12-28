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
  - crates/acdd-core/src/fs/confined_dir.rs
  - crates/acdd-core/src/fs/confined_io.rs
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd-core/src/ports/capabilities.rs
  - crates/acdd-core/src/git/
  - crates/acdd-core/src/platform/mod.rs
  - crates/acdd-core/src/platform/lock.rs
  - crates/acdd-core/src/platform/sys.rs
  - crates/acdd-core/src/platform/styx.rs
  - crates/acdd-core/src/platform/process.rs
  - crates/acdd-state/AGENTS.md
  - crates/acdd-state/src/
  - crates/acdd-state/tests/state_integration.rs
  - crates/acdd-state/tests/state_integration/
  - docs/reference/workflows.md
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

`STATE-001` launches **Track `state` in Wave 1** concurrently with `CODE-001`, `CAS-001`, and `SEC-001` over a strictly disjoint `crates/acdd-state/` + `docs/reference/workflows.md` write scope ([ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md)). It replaces cross-cutting procedural flags across `submit/`, `verify/`, `claim.rs`, and `barrier.rs` with one deterministic `Impulse` event bus, a versioned `TransitionEvent` log with passive `TelemetryTap` and `OutboxTap` ports, four single-owner gate optics, and crash-safe two-phase commit finalization.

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

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0003](../../adr/0003-unified-profile-graph-and-state-machine.md) | Preserves `INV-STATE-PURE-MACHINE` and extends `INV-STATE-SQLITE-CONFINED` to `INV-STATE-STORE-CONFINED`: `Impulse` reduction is a pure deterministic function over state snapshots; `rusqlite` is gated behind `store-sqlite = ["dep:rusqlite"]`; `TelemetryTap` and `OutboxTap` observe versioned committed events passively. |
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | Establishes the four gate optics (`Lens`, `Membrane`, `Resonator`, `Prism`) and keeps `STATE-001` strictly inside `crates/acdd-state/` (+ `docs/reference/workflows.md`) in Wave 1 so it runs conflict-free alongside `CODE-001` before `STATE-005` consolidates `src/` + `crates/acdd-state/` into `crates/acdd/`. |

## Tasks in this milestone

### task: feature-gated-store-sqlite-and-mvcc-cas-seam

```yaml
task_ref: feature-gated-store-sqlite-and-mvcc-cas-seam
target: "Wire cfg(feature = \"store-sqlite\") gating (pre-declared in crates/acdd-state/Cargo.toml by CORE-001 so STATE-001 has zero Cargo.toml/Cargo.lock overlap with Wave 1 CODE-001) across lib.rs, store/mod.rs (incl. rusqlite-backed helper macros), store/sqlite/**, store/memory.rs, harness.rs, and SQLite-dependent unit tests in machine/tests.rs so pure machine/types/workflow/observability/store::traits compile cleanly with --no-default-features, land the centralized 5-binary error & validation diagnostic taxonomy in crates/acdd-core/src/errors.rs (ErrorCode::{InvalidInput,ConfigInvalid,ConfigCollectionOverlap,ExtensionNotEnabled,StorageError,IndexUnavailable,QueryBudgetExceeded,SchemaVersionSkew,Unauthorized,Forbidden,PayloadTooLarge,RateLimited,NotFound}, closed DiagCode enum incl. ZeroTestsMatched retiring Option<String> + DIAG_* string constants, closed DiagnosticStatus::{Pass,Warn,Fail} + DiagnosticEntry + typed ValidateWarning, ErrorCode::{http_status,is_retryable,to_wire_envelope}, and shared render_cli_error -> std::process::ExitCode), memoize match_segments and collapse consecutive '**' segments in crates/acdd-core/src/path_policy.rs (fixing exponential Glob ReDoS), bound confined_io.rs helper reads with explicit take(MAX) byte caps and extend CORE-001's read-only ConfinedDir in crates/acdd-core/src/fs/confined_dir.rs with atomic_write, ensure_dir, and lock_file (consumed live in store/sqlite/backup.rs and TelemetryTap so dead_tails = 0), introduce Styx/Charon lifecycle & signal runtime in crates/acdd-core/src/platform/styx.rs (ShutdownToken, ReloadEpoch, DrainGuard, SignalGuard for SIGINT/SIGTERM/SIGHUP + SIGPIPE ignore), typed LockRank { Repo=1, Overlay=2, Backup=3, StateSnapshot=4, HooksInstall=5, Traces=6 } + bounded acquire_ranked() in platform/lock.rs (replacing unbounded acquire_exclusive() across repo.lock/backup.lock/traces.lock/state-snapshot.lock and adding bounded jittered SQLite BUSY retry), single SiblingBinary + BoundedSubprocess owner in platform/process.rs, centralized POSIX/Darwin platform helpers in platform/sys.rs (real macOS RSS via task_info/rusage fixing exceeds_memory_budget() == true bug, native sysctl/proc_pidinfo replacing macOS ps subprocess, plus current_euid(), process enumeration/signaling for reload.rs, and POSIX fd/wait helpers for runner/process.rs so scattered unsafe FFI consolidates into acdd-core::platform), and extend CORE-001's initial GitWorktree adapter in crates/acdd-core/src/git/ (enforcing GIT_TERMINAL_PROMPT=0, LC_ALL=C, GIT_OPTIONAL_LOCKS=0 on read-only ops, full STRIPPED_GIT_ENV_VARS incl. GIT_CONFIG_PARAMETERS/GIT_CONFIG_COUNT/GIT_EXTERNAL_DIFF/GIT_DIFF_OPTS/GIT_PAGER/GIT_LITERAL_PATHSPECS/GIT_NO_REPLACE_OBJECTS/GIT_SSH_COMMAND, --end-of-options/--/--literal-pathspecs injection guards, bounded stdout/blob caps + timeout + ShutdownToken on run_git_raw/git/blobs.rs and fallible Err instead of writer.join().expect() in git/exec.rs; fixing repo.rs:106 manual hex/SHA-256 OID validation and unbounded rev-list HEAD RAM load via is_ancestor; and exposing typed DiffTarget::{WorkingTree,Staged,RevToWorktree,TreeToTree} + RenamePolicy + DiffFilter diff_name_status/diff_numstat/diff_hunks/diff_untracked with -c core.quotePath=false -c diff.noprefix=false --no-ext-diff alongside check_ignore, grep_files_literal, list_tracked_files, list_untracked_files, read_blobs_bytes_batch, read_staged_blobs_batch, is_ancestor, current_branch, toplevel/git_dir/git_common_dir, is_clean/paths_clean_against_head, diff_tree_paths/diff_tree_raw, tree_entry_at/ls_tree, commits_batch, ref_exists, for_each_ref, and read_config), enforce PRAGMA trusted_schema = OFF, uniform busy_timeout, and 0o600 permissions on state.sqlite & backups in store/sqlite/{mod,backup}.rs, replace WorkflowSchemaInvalid misattributions in store/sqlite/ with ErrorCode::StorageError (ARCH-V010-STORE-NO-WORKFLOW-SCHEMA-ERROR), introduce StateStoreFactory (open_backend/open_reader with custom userinfo-redacting Debug/Display on StateStoreUrl), and enforce explicit MVCC-safe atomic CAS/upsert predicates in StateBackend/StateTx"
max_net_loc: 460
contract_revision: 6
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/errors.rs
  - crates/acdd-core/src/fs/confined_dir.rs
  - crates/acdd-core/src/fs/confined_io.rs
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd-core/src/git/
  - crates/acdd-core/src/platform/mod.rs
  - crates/acdd-core/src/platform/lock.rs
  - crates/acdd-core/src/platform/sys.rs
  - crates/acdd-core/src/platform/styx.rs
  - crates/acdd-core/src/platform/process.rs
  - crates/acdd-state/AGENTS.md
  - crates/acdd-state/src/lib.rs
  - crates/acdd-state/src/harness.rs
  - crates/acdd-state/src/machine/tests.rs
  - crates/acdd-state/src/store/mod.rs
  - crates/acdd-state/src/store/traits.rs
  - crates/acdd-state/src/store/memory.rs
  - crates/acdd-state/src/store/sqlite/
invariants:
  - 'INV-STATE-STORE-CONFINED: DB driver imports live strictly under `store/<driver>/**` behind `store-sqlite = ["dep:rusqlite"]`, `--no-default-features` compiles `machine/`, `types/`, `workflow/`, `observability/`, and `store/traits.rs` with zero `rusqlite` types, and claim/reclamation/inbox mutations use explicit atomic CAS/upsert predicates without relying on SQLite-global `BEGIN IMMEDIATE` serialization.'
acceptance_criteria:
  - 'AC-1: `cargo check -p acdd-state --no-default-features` succeeds with zero `rusqlite` types; `StateStoreFactory` exposes `open_backend`/`open_reader`; and `StateBackend`/`StateTx` CAS/upsert contract tests pass under default features.'
status: planned
subtasks:
  - subtask_ref: gate-store-sqlite-feature-and-no-default-build
    title: "Gate rusqlite behind default store-sqlite = [\"dep:rusqlite\"] (with cfg-gated store/sqlite, store/memory, harness) and prove --no-default-features compilation"
  - subtask_ref: mvcc-cas-upsert-contracts-and-store-factory
    title: "Implement StateStoreFactory and explicit MVCC-safe CAS/upsert predicates across store/{mod,traits,memory,sqlite}/"
```

### task: impulse-transition-event-reducer-and-taps

```yaml
task_ref: impulse-transition-event-reducer-and-taps
target: "Introduce versioned TransitionEvent records, pure Impulse reducer, typed TraceRecord in observability/ (replacing untyped append_trace_event(event: &Value) across all 5 usecases emitters), typed RunTombstoneSummary & RunTombstoneMetrics (schema_version: 1, #[serde(deny_unknown_fields)]) in observability/digest.rs (eliminating raw json! assembly), typed BlackboardPayload (Note | Decision(BudgetOverride | Text) | Finding | Blocker replacing raw JSON string parsing in types/records.rs), TelemetryTap (writing schema_version: 1 confined .acdd/state-metrics.json and .acdd/state-snapshot.json via ConfinedDir::atomic_write + acdd-core::platform::lock LockRank::StateSnapshot on .acdd/state-snapshot.lock with monotonic WriteSeq guard + schema_version: 1 worktree .acdd/run/active-claim.json and schema_version: 1 traces.jsonl, snapshot DTOs owned inside observability/, cfg-gating SQLite-dependent tests in observability/tests.rs behind feature = \"store-sqlite\") and OutboxTap ports, and immediately fold machine/{scope,contention,review_cycles}.rs into machine/gate/{mod,lens,membrane,resonator,prism}.rs (reducing machine/ from 14 -> 13 entries so intermediate tasks never exceed wide_directory <= 15) while preserving Wave 1 public DTO source compatibility on NodeKind/ClaimResp/ShowResp/RunTombstoneRecord so src/format/lifecycle.rs and tests/acdd/ compile untouched (breaking ClaimResp/DTO typing aligns with SQLite v7 in STATE-003)"
max_net_loc: 460
contract_revision: 5
depends_on:
  - feature-gated-store-sqlite-and-mvcc-cas-seam
tags:
  - default
scope:
  - crates/acdd-state/src/types/mod.rs
  - crates/acdd-state/src/types/transitions.rs
  - crates/acdd-state/src/types/transition_events.rs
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
  - crates/acdd-state/src/observability/
  - crates/acdd-state/tests/state_integration.rs
  - crates/acdd-state/tests/state_integration/impulse/
invariants:
  - 'INV-STATE-IMPULSE-SINGLE-REDUCER: Versioned `TransitionEvent` records persist deterministically and reduce into `TransitionPlan` through one `Impulse` reducer while `TelemetryTap` atomically writes `.acdd/state-metrics.json` and `.acdd/state-snapshot.json` using `acdd_core::platform::lock` (zero `unsafe` in `observability/`) with a monotonic `WriteSeq` guard preventing parallel-worker rollback plus `.acdd/run/active-claim.json`, and `OutboxTap` observes committed events passively.'
acceptance_criteria:
  - 'AC-1: Pure `RunHarness::in_memory()` and concurrency tests verify `TransitionEvent` versioning/persistence, deterministic reduction (`Claimed`, `ScopeAutoAdmitted`, `Verified`, `Passed`, `Rejected`, `BarrierParked`, `Exhausted`, `Settled`, `RunCompleted`), `WriteSeq`-ordered `TelemetryTap` snapshot writes (proving an out-of-order `seq = 10` writer never overwrites `seq = 11`), `.acdd/run/active-claim.json` updates, and `OutboxTap` hook invocation with zero dead stub modules.'
status: planned
subtasks:
  - subtask_ref: versioned-transition-events-and-reducer
    title: "Define versioned TransitionEvent records, pure Impulse reducer, and passive TelemetryTap (state-metrics.json, state-snapshot.json, active-claim.json) + OutboxTap observers"
  - subtask_ref: extract-four-gate-optic-modules
    title: "Create machine/gate/{mod,lens,membrane,resonator,prism}.rs by relocating existing ScopeBarrierPolicy, digest, retry, and context-budget bridge types"
```

### task: lens-context-budgeter-and-tiers-split

```yaml
task_ref: lens-context-budgeter-and-tiers-split
target: "Consolidate 6-tier ClaimResp budgeting and domain-agnostic repackaging into gate::Lens (24 KiB compact / 48 KiB full ceilings; moving Hirschberg pack_knapsack_indices / KnapsackItem into crates/acdd-state/src/context/pack.rs so Lens packs uniform ContextCandidate items from any domain — code.*, docs.*, specs.*, paths.*, blackboard, rework — in one pass without hardcoded JSON byte-length offsets 23/18/25/16), split context/tiers.rs (924 LOC) along domain seams below 600 prod LOC, fix render_claim_prompt_markdown chained .replace() recursive expansion bug via a single-pass template tokenizer, replace full-log read_to_string in resolve_rework_diagnostics with SeekFrom::End tail reads, remove hardcoded limit: 100 silent blackboard truncation and hardcoded agent == \"builder\" fallback, and invert upward context -> usecases/runner imports (preserving ClaimResp/ShowResp public field compatibility across Wave 1; typed ClaimBrief cutover lands alongside SQLite v7 in STATE-003)"
max_net_loc: 320
contract_revision: 2
depends_on: []
tags:
  - default
scope:
  - crates/acdd-state/src/context/
invariants:
  - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Lens` enforces deterministic `24 KiB` compact and `48 KiB` full `ClaimResp` ceilings with fail-closed Tier 1 protection and zero silent contract truncation.'
acceptance_criteria:
  - 'AC-1: `context/tiers.rs` splits into modules `<= 600` prod LOC and budget matrices prove `24 KiB` compact and `48 KiB` `detail="full"` tier allocations.'
status: planned
subtasks:
  - subtask_ref: lens-24k-48k-budget-enforcement
    title: "Align Lens 6-tier budget reservation around 24 KiB compact and 48 KiB full ceilings"
  - subtask_ref: split-context-tiers-along-seams
    title: "Split context/tiers.rs along diagnostic, slice, and knapsack-packing domain seams"
```

### task: inputs-and-validate-gates-domain-splits

```yaml
task_ref: inputs-and-validate-gates-domain-splits
target: "Collapse machine/inputs.rs (955 LOC) parallel mirror hierarchy onto compiled workflow::{Workflow, GateDef}, define the pure ADR 0023 ExtensionManifest & BinaryManifestBundle contract in crates/acdd-core/src/ports/capabilities.rs (#[serde(deny_unknown_fields)], schema_version: u32, DomainCapabilities.requires: Vec<DomainId>, StorageSlot/StorageScope::{RepoTracked,RepoRuntime,UserData,UserCache}, CoreBindings, PredicateCapability, ActionSideEffect::{ReadOnly,Mutating,Closure} + closure_paths, ExecutorCapability, GuidanceFragment, SearchCapability/SearchHit, ExtensionSurface / DomainCommandDef { args_schema, output_schema, aliases: Vec<CommandAlias>, exposure } with zero serde_json::Value schema fields under ARCH-V010-PORTS-CAPABILITIES-NO-VALUE-SCHEMA) consumed live by workflow/schema/ and workflow/validate/ (normalizing scalar call: <ext>.<action> + with: and ordered list call: [...] CallEntry into GateDef.calls: Vec<CallRef>, adding GateDef.executor: Option<ExecutorRef> and WorkflowDef.extensions: { required, optional }, and replacing hardcoded domain == \"docs\" in workflow/schema/gates.rs with supports_collection_context under ARCH-V010-WORKFLOW-NO-HARDCODED-DOMAIN-BRANCH), add declarative test_runner: Option<TestRunnerKind> (CargoLibtest|Pytest|Vitest|Jest|GoTest|PhpUnit|JunitXml|Custom) on DetailedCommandDef and PatternCommandEntry in workflow/schema/commands_proofs.rs, fix RawGateDef #[serde(skip_serializing)] corruption on ResolvedWorkflow.gate_templates and WorkingGate::expand_template silently dropping children/patches, delete dead ProofDef::ResolvedNamed and legacy REMOVED_REFS table, move CommandDef::deserialize and guidance budgeting out of shell_template.rs, type SwarmSupervisorDef.wake_on enum and stop polluting known_gates with profile.proofs.keys(), replace raw std::fs::symlink_metadata(\".acdd/workflows/default.yaml\") in workflow/inherit.rs with ConfinedDir + DEFAULT_WORKFLOW_PATH (ARCH-V010-NO-HARDCODED-ACDD-DOTDIR), parse workflow dotted IDs once into typed GateId/CommandId/AgentId/DomainCheckId/ContextLensId/GuidanceId/WorkflowTag (retiring .split_once('.') in workflow/inherit/working.rs and workflow/when.rs under ARCH-V010-NO-DOTTED-ID-SPLIT), type WhenEvalContext (SpecWhenView/DiffWhenView/GateStatusMap under ARCH-V010-NO-VALUE-IN-WHEN-CTX), inject workflows_dirs into workflow/inherit.rs (retiring nested load_adapter under ARCH-V010-NO-NESTED-LOAD-ADAPTER), replace synthetic __scope__.rs probe in workflow/shell_template.rs with CompiledGlobSet::matches_dir_prefix (ARCH-V010-NO-SYNTHETIC-GLOB-PROBE), derive ResourceLimits::default().max_metadata_bytes from acdd_core::config::MAX_METADATA_BYTES, replace ValidateWarning Vec<Value> with typed acdd_core::errors::ValidateWarning, and replace machine/inputs.rs -> machine/inputs/mod.rs and workflow/validate/gates.rs -> workflow/validate/gates/mod.rs (physically deleting the flat .rs files so directory + file never coexist under wide_directory <= 15) below 600 prod LOC"
max_net_loc: 460
contract_revision: 4
depends_on:
  - feature-gated-store-sqlite-and-mvcc-cas-seam
tags:
  - default
scope:
  - crates/acdd-core/src/ports/capabilities.rs
  - crates/acdd-state/src/machine/inputs.rs
  - crates/acdd-state/src/machine/inputs/
  - crates/acdd-state/src/workflow/schema/
  - crates/acdd-state/src/workflow/when.rs
  - crates/acdd-state/src/workflow/inherit/
  - crates/acdd-state/src/workflow/shell_template.rs
  - crates/acdd-state/src/workflow/limits.rs
  - crates/acdd-state/src/workflow/validate/mod.rs
  - crates/acdd-state/src/workflow/validate/gates.rs
  - crates/acdd-state/src/workflow/validate/gates/
invariants:
  - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `machine/inputs.rs` and `workflow/validate/gates.rs` stays `<= 600` prod LOC and preserves deterministic validation diagnostics.'
acceptance_criteria:
  - 'AC-1: All `machine/inputs` and `workflow/validate` modules measure `<= 600` prod LOC with zero behavioral regression in profile/machine unit suites.'
status: planned
subtasks:
  - subtask_ref: split-machine-inputs-by-action
    title: "Decompose machine/inputs.rs into cohesive claim, verify, submit, and lifecycle input submodules"
  - subtask_ref: split-validate-gates-by-rule-domain
    title: "Decompose workflow/validate/gates.rs into graph-topology, proof-check, and parallel-barrier validation submodules"
```

### task: membrane-single-scope-barrier-owner

```yaml
task_ref: membrane-single-scope-barrier-owner
target: "Consolidate ScopeBarrierPolicy assembly into gate::Membrane across machine/gate/membrane.rs (after impulse folds scope.rs/contention.rs), machine/verify.rs, usecases/commands/claim.rs, and usecases/verify/ (leaving submit/{mod,observations,freshness}.rs rewiring to Resonator and PreparedSubmit)"
max_net_loc: 340
contract_revision: 3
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
  - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Membrane` is the sole constructor and evaluator of `ScopeBarrierPolicy` (`ScopeMode`, `protected_paths`, `allow_protected_paths`, `extend_scope`, `independent_from`).'
acceptance_criteria:
  - 'AC-1: `machine/verify.rs`, `machine/gate/membrane.rs`, `usecases/commands/claim.rs`, and `usecases/verify/` route exclusively through `gate::Membrane`, and protected-path / scope-contention checks behave identically across `claim` and `verify`.'
status: planned
subtasks:
  - subtask_ref: membrane-policy-constructor
    title: "Implement unified ScopeBarrierPolicy construction and evaluation inside machine/gate/membrane.rs"
  - subtask_ref: rewire-claim-and-verify-to-membrane
    title: "Route machine/verify.rs, claim.rs, and usecases/verify/ through Membrane"
```

### task: resonator-target-node-freshness-and-proof

```yaml
task_ref: resonator-target-node-freshness-and-proof
target: "Move target-node TreeOid, execution_digest_salt, need/any_of, max_net_loc, and typed CommandRunnerPort / TestExecutionObservation proof verification into gate::Resonator (evaluating CommandExecOutcome { exit_status: CommandExitStatus, invocations, test_observation: TestExecutionObservation::{NotApplicable, Observed, Unparsed} } uniformly across both command gates and regular verify gates with DiagCode::ZeroTestsMatched instead of mutating exit_code inside runner/command.rs), rewire usecases/submit/freshness.rs to gate::Membrane, and bind freshness.rs strictly to target-node context"
max_net_loc: 320
contract_revision: 2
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
  - 'AC-1: Target-node `freshness.rs` and `Resonator` stale-marking tests reject predecessor-bound drift, route scope checks through `Membrane`, and pass salted `TreeOid` verification.'
status: planned
subtasks:
  - subtask_ref: resonator-proof-and-salt-owner
    title: "Implement Resonator target-node proof, need:/any_of, and TreeOid salt verification"
  - subtask_ref: bind-freshness-to-target-node
    title: "Bind usecases/submit/freshness.rs DomainCheckReq construction strictly to target-node context and Membrane"
```

### task: prism-attempt-ledger-and-failed-only-barrier

```yaml
task_ref: prism-attempt-ledger-and-failed-only-barrier
target: "Implement unified AttemptLedger inside gate::Prism as the single internal retry/exhaustion/review-cycle engine (preserving NodeRecord/RunRecord projection fields across Wave 1 so src/format/lifecycle.rs and tests/acdd/ compile untouched until STATE-003 SQLite v7 drops the legacy columns), type FindingsArtifact (schema_version: 1, #[serde(deny_unknown_fields)], fixing dropped trace_row_id and retiring raw json!) in machine/submit/parallel/findings.rs, delete all 4 legacy persisted-workflow JSON rewriters (normalize_legacy_persisted_workflow, normalize_legacy_roles, normalize_legacy_save_policy, normalize_legacy_gate_value), and implement parallel retry: all | failed_only subtree lifecycle without reviving when: false skipped nodes"
max_net_loc: 450
contract_revision: 2
depends_on:
  - impulse-transition-event-reducer-and-taps
  - inputs-and-validate-gates-domain-splits
tags:
  - default
scope:
  - crates/acdd-state/src/types/records.rs
  - crates/acdd-state/src/machine/gate/prism.rs
  - crates/acdd-state/src/machine/submit/reject.rs
  - crates/acdd-state/src/machine/submit/exhaustion.rs
  - crates/acdd-state/src/machine/submit/parallel/
  - crates/acdd-state/src/workflow/schema/mod.rs
  - crates/acdd-state/src/workflow/schema/gates.rs
  - crates/acdd-state/src/workflow/validate/mod.rs
  - crates/acdd-state/src/workflow/validate/retry.rs
invariants:
  - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Prism` owns all retry, exhaustion, and review-cycle accounting through `AttemptLedger`, deletes `normalize_legacy_persisted_workflow` shims, and preserves `when: false` skipped nodes across `retry: failed_only` resets (physical column/field deletion aligns with `STATE-003` SQLite v7 cutover).'
acceptance_criteria:
  - 'AC-2: Pure machine matrices prove `retry: failed_only` resets only failed parallel shards, keeps passed siblings `Completed`, never revives `when: false` skipped nodes, and rejects invalid retry schema configs; `normalize_legacy_persisted_workflow` is physically deleted.'
status: planned
subtasks:
  - subtask_ref: prism-attempt-ledger-and-schema
    title: "Add retry: all | failed_only schema/validation (declaring mod retry in workflow/validate/mod.rs), unify counter logic in AttemptLedger, and delete normalize_legacy_persisted_workflow shims"
  - subtask_ref: failed-only-parallel-subtree-reset
    title: "Update parallel barrier settlement and propagation to reset strictly failed shards while preserving Completed and Skipped states"
```

### task: prepared-submit-two-phase-finalize

```yaml
task_ref: prepared-submit-two-phase-finalize
target: "Replace double evaluate_submit and manual TransitionPlan literals across submit/ with two-phase PreparedSubmit -> finalize_with_commit_oid, add domain-agnostic allowed_scope: Vec<String> to SavePolicy::Handoff in workflow/schema/save.rs (keeping SavePolicy::Handoff non-terminal whenever gate.pass.is_some() so handoff can appear anywhere in a workflow and chain into follow-on gates, verifying immutable: true TreeOid equality outside allowed_scope while admitting declared terminal closure paths inside allowed_scope, and rolling back modified/created allowed_scope paths to T_accepted via GitWorktree/ConfinedDir if any mid-chain Closure action fails before commit finalization for strict retry idempotency per ADR 0023, with zero hardcoded close_audits flags), type GateReportArtifact (schema_version: 1, #[serde(deny_unknown_fields)]) in usecases/submit/post_save.rs and retire raw json! assembly in machine/submit/mod.rs, route machine/submit/mod.rs and usecases/submit/observations.rs through gate::Membrane, and verify failpoint crash recovery"
max_net_loc: 420
contract_revision: 2
depends_on:
  - membrane-single-scope-barrier-owner
  - resonator-target-node-freshness-and-proof
tags:
  - default
scope:
  - crates/acdd-state/src/workflow/schema/save.rs
  - crates/acdd-state/src/usecases/submit/mod.rs
  - crates/acdd-state/src/usecases/submit/post_save.rs
  - crates/acdd-state/src/usecases/submit/evaluation.rs
  - crates/acdd-state/src/usecases/submit/observations.rs
  - crates/acdd-state/src/machine/submit/mod.rs
  - crates/acdd-state/tests/state_integration.rs
  - crates/acdd-state/tests/state_integration/submit_two_phase/
invariants:
  - 'INV-SUBMIT-TWO-PHASE-RECOVERY: `evaluate_submit` executes once per submission via `PreparedSubmit -> finalize_with_commit_oid`, zero duplicate `ScopeBarrierPolicy` sites remain across `machine/submit/mod.rs` and `usecases/submit/observations.rs`, and retrying after a crash between Git commit creation and state commit recovers idempotently without orphan commits.'
acceptance_criteria:
  - 'AC-1: Failpoint-injected crash tests between Git commit creation and `finalize_with_commit_oid` recover cleanly on retry with zero duplicate commits or stale `TransitionPlan` state.'
status: planned
subtasks:
  - subtask_ref: two-phase-prepared-submit-wiring
    title: "Implement PreparedSubmit -> finalize_with_commit_oid single-evaluation flow across submit/{mod,post_save,evaluation,observations}.rs and machine/submit/mod.rs (wired to Membrane)"
  - subtask_ref: failpoint-crash-recovery-tests
    title: "Add failpoint-gated crash-recovery integration tests proving idempotent recovery between commit creation and finalize"
```

### task: claim-and-run-usecase-splits

```yaml
task_ref: claim-and-run-usecase-splits
target: "Replace usecases/commands/claim.rs (978 LOC) -> usecases/commands/claim/mod.rs (eliminating triple redundant load_active_run_graph/collect_external_satisfied_deps passes) and usecases/run.rs (874 LOC) -> usecases/run/mod.rs (deleting dead SessionCache, replacing silent 0..1024/0..256 loop exits with explicit diagnostic halt, and tail-reading runner logs instead of full read_to_string; physically deleting flat .rs files so directory + file never coexist under wide_directory <= 15) along domain seams below 600 prod LOC, eliminating their manual TransitionPlan literals via Impulse"
max_net_loc: 340
contract_revision: 2
depends_on:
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

### task: state-store-factory-anyhow-cleanup-and-e2e

```yaml
task_ref: state-store-factory-anyhow-cleanup-and-e2e
target: "Migrate all remaining concrete SqliteStateBackend/SqliteStateReader leaks across usecases/{mod,overlay,queries/readonly,lifecycle/io,deps/syntax,deps/external}.rs onto StateStoreFactory (recovering cleanly from poisoned cache/roadmap Mutexes in usecases/overlay.rs instead of .expect()), pull the 3 raw git invocations out of usecases/ (submit/budget.rs run_git_raw -> GitWorktree::diff_numstat/diff_hunks fixing --no-renames inflation, submit/archive.rs git_command, lifecycle/archive_reconcile.rs git_stdout) into git_ops/ backed by acdd_core::git::GitWorktree (adding --no-gpg-sign on commit-tree/commit --amend and -c commit.gpgsign=false on rebase in git_ops/{commit,repack,integrate}.rs, migrating git_ops/{worktree,integrate}.rs worktree list --porcelain -> GitWorktree::list_owned_worktrees_info -z and git_ops/repack.rs status --porcelain -> GitWorktree::is_clean, eliminating double consecutive temp_index.write_tree() in git_ops/commit.rs, replacing N+1 show -s --format=%B loops in git_ops/{commit,integrate,repack}.rs with GitWorktree::commits_batch, duplicate cat-file --batch framing in git_ops/snapshot.rs with GitWorktree::read_blobs_bytes_batch, and TOCTOU fs::copy in git_ops/task_snapshot.rs with ConfinedDir / clone_or_copy_confined O_NOFOLLOW, sorting multi-repo locks canonically by git_common_dir in git_ops/ref_cleanup.rs under LockRank::Repo, burning down ARCH-V010-NO-RAW-GIT-IN-USECASES in crates/acdd-state/ to 0, wiring constructor-injected StateGit / ConfinedDir / Clock ports through StateEngine/usecases so all 15 now_utc_iso_ms() and unix_epoch_ms() calls route through Clock under ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE, confining remove_dir_all and moving unsafe libc::{gethostname,kill} out of usecases/lifecycle/io.rs, relocating raw POSIX unsafe FFI out of runner/process.rs into acdd_core::platform::sys while fixing early-? acdd-stdin-writer / ManagedChild leaks and enforcing 0o600 permissions on run log files, and typing raw &str OID params in touched git_ops/ helpers), type AcceptedSnapshotArtifact (machine/submit/proofs.rs) and ArchiveMetricsSummary (usecases/lifecycle/archive_notes.rs) with schema_version: 1 + #[serde(deny_unknown_fields)] while retiring raw Value mutation in usecases/commands/run_ops.rs and raw json! in machine/{verify,graph}.rs & usecases/verify/{claims,mod}.rs (burning ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS to 0), replace remaining append_trace_event(event: &Value) callers with typed TraceRecord, retire remaining nested load_adapter calls in usecases/{lifecycle/workspace.rs,commands/start_spec.rs}, remaining .split_once('.') dotted-ID splits in machine/verify.rs and usecases/verify/checks.rs, raw '@all'/'@agent:...' strings across swarm_ops/swarm/ctx/evaluation/notify via typed BlackboardRecipient (ARCH-V010-NO-RAW-MENTION-STR), and serde_json::Value in runner/waves.rs (ARCH-V010-RUNNER-NO-VALUE), replace internal NodeStatusPatch Option<Option<T>> fields with PatchField<T>, fold usecases/queries.rs into usecases/queries/mod.rs (keeping usecases/ <= 14 under wide_directory), remove TransitionPlan.significant_transition, add parallel retry: failed_only integration suite in crates/acdd-state/tests/state_integration/parallel_retry/, rewrite crates/acdd-state/AGENTS.md under the Control Tower / Impulse / 4 Gate Optics / ADR 0023 Class 1 Core & handoff.allowed_scope architecture, and document retry: all | failed_only, handoff.allowed_scope, and gate optics in docs/reference/workflows.md"
max_net_loc: 420
contract_revision: 4
depends_on:
  - feature-gated-store-sqlite-and-mvcc-cas-seam
  - lens-context-budgeter-and-tiers-split
  - prism-attempt-ledger-and-failed-only-barrier
  - prepared-submit-two-phase-finalize
  - claim-and-run-usecase-splits
tags:
  - default
scope:
  - crates/acdd-state/AGENTS.md
  - crates/acdd-state/src/
  - crates/acdd-state/tests/state_integration.rs
  - crates/acdd-state/tests/state_integration/
  - docs/reference/workflows.md
invariants:
  - 'INV-STATE-STORE-CONFINED: Zero concrete `SqliteStateBackend`/`SqliteStateReader` imports remain outside `store/sqlite/` (`ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES`), zero `anyhow` imports remain in `crates/acdd-state`, and end-to-end `parallel_retry/` workflows exercise `Prism` `retry: failed_only`, `Resonator` target-node freshness, and `PreparedSubmit` without reviving `when: false` nodes.'
acceptance_criteria:
  - 'AC-2: `cargo check -p acdd-state --no-default-features` and `cargo test -p acdd-state --features test-support,failpoints` pass (including `parallel_retry/`), and `docs/reference/workflows.md` accurately documents `retry: all | failed_only` with zero broken links.'
status: planned
subtasks:
  - subtask_ref: rewire-store-factory-and-patch-field
    title: "Migrate remaining concrete SqliteStateBackend/SqliteStateReader callers onto StateStoreFactory, pull raw git calls from usecases/{submit/{budget,archive},lifecycle/archive_reconcile}.rs into git_ops/ via GitWorktree, fold usecases/queries.rs into queries/mod.rs, introduce PatchField<T>, and drop TransitionPlan.significant_transition"
  - subtask_ref: parallel-retry-e2e-and-workflow-docs
    title: "Add crates/acdd-state/tests/state_integration/parallel_retry/ end-to-end matrices, rewrite crates/acdd-state/AGENTS.md under ADR 0023, and document retry: all | failed_only, handoff.allowed_scope, and gate optics in docs/reference/workflows.md"
```
