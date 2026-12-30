---
id: STATE-003-reactive-zero-daemon-core-and-child-runs
title: "State v7 reactive swarm queues (timers, deduplicated inbox, outbox, lease_expires_at), state_store URI & StateNotifier wakeup, zero-token manual approvals, acdd tick, and pause-and-spawn child runs"
spec: contract
status: planned
track: state
binary: acdd
release: "v0.10"
supersedes:
  - AC-008-always-on-reactive-triggers-and-deferred-approvals
depends_on:
  - STATE-001-impulse-bus-and-gate-optics
  - CORE-002-wave1-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/config/limits.rs
  - crates/acdd-state/AGENTS.md
  - crates/acdd-state/src/
  - crates/acdd-state/tests/state_integration.rs
  - crates/acdd-state/tests/state_integration/
  - src/format/lifecycle.rs
  - src/cli/commands/state/
  - tests/acdd/claim_knapsack_and_sql_callers.rs
  - tests/acdd/docs_domain_contract.rs
  - tests/acdd/score_contract.rs
  - tests/acdd/spec_schemas/items.rs
  - tests/acdd/spec_schemas/paths.rs
  - tests/acdd/swarm/when_and_sessions.rs
  - tests/acdd/swarm/barriers.rs
  - tests/acdd/swarm/concurrency_and_contention.rs
  - tests/acdd/swarm/nested_containers.rs
  - tests/acdd/verification_and_git/review_signals.rs
  - docs/reference/tasks.md
  - docs/runbooks/reactive-tick.md
invariants:
  - 'INV-LOCAL-SWARM-SINGLE-WRITER: Only the workspace-owning `acdd` control plane mutates the configured state store (`state_store` URI defaulting to `sqlite://...`, backwards-compatible with `state_db`, overridden by `ACDD_STATE_STORE_URL`; `v6 -> v7`: `timers`, `inbox`, `outbox`, `lease_expires_at`, `parent_run_id`, `waiting_on_run_id`), enforcing explicit MVCC-safe atomic CAS/upsert predicates (never relying on SQLite-global `BEGIN IMMEDIATE` serialization), `claim_revision` CAS + anti-self-approval against active claim workers, zero MCP `approve`/`reject` exposure, `StateNotifier` wakeup abstraction (local Unix socket for SQLite; `LISTEN/NOTIFY`-ready for Postgres), and fail-closed version rejection on older binaries.'
  - 'INV-ZERO-DAEMON-REACTIVE-PULSE: `AgentDef.mode: manual` gates sleep at `0` LLM tokens and `0` idle RAM, `acdd tick` executes one crash-safe locked pulse (`timers -> leases -> inbox -> outbox`) with bounded payloads and dead-letter retention, and nested `workflow: <name>` gates enforce explicit gate `limits.max_depth` / `WorkflowDef.limits` with `GateDef.save` integration and failure cascade (while `pass: <gate_id>` loops use gate/workflow `limits` and tail-call `pass: workflow:<name>` chains cleanly without growing the call stack).'
  - 'INV-SECRET-ISOLATION: `runner/spawner.rs` scrubs `*_KEY`, `*_TOKEN`, `*_SECRET`, and `*_PASSWORD` host env vars unconditionally before `Command::spawn` unless exact keys appear in `AgentDef.env_allowlist` (wildcard `*` rejected fail-closed).'
acceptance_criteria:
  - 'AC-1: GIVEN SQLite `v6 -> v7` migration, `AgentDef.mode: manual`, `limits.claim_ttl_seconds` renewal on `verify`/`wait`, and `spawner.rs` `env_allowlist` scrubbing, WHEN manual gates park and `acdd approve|reject` or `acdd tick` executes, THEN `0` tokens/processes idle, stale `claim_revision` or self-approval attempts fail closed, older binaries reject `v7` DBs cleanly, expired leases reclaim without `BACKEND_CONFLICT` corruption, and un-allowlisted secrets never reach child processes.'
  - 'AC-2: GIVEN durable `timers`, `inbox` (`dedup_key`, `coalesce_window`, `acdd event`), `OutboxTap`-backed `outbox` (`approval_needed`, `escalated`, `run_completed`), nested `workflow: <name>` gates (with explicit gate `limits.max_depth`), `pass: <gate_id>` loop edges, `pass: workflow:<name>` tail-chaining, and `acdd start --parent-run`, WHEN crash-injected mid-tick pulses and child/chained runs execute, THEN `save: none` `inbox` dispatches skip `.git/acdd/repo.lock`, mid-tick crashes never duplicate inbox or outbox delivery, child failures/cancellations route to parent fail/escalation, and exceeding a nested gate''s declared `limits.max_depth` fails closed.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# STATE-003: SQLite `v7` reactive swarm queues (`timers`, deduplicated `inbox`, `outbox`, `lease_expires_at`), zero-token manual approvals, `acdd tick`, and pause-and-spawn child runs

`STATE-003` delivers the zero-daemon reactive swarm authority of **Track `state` in Wave 2** ([ADR 0020](../../adr/0020-local-swarm-authority-and-three-tier-memory-bus.md), absorbing `AC-008`) directly inside `crates/acdd-state/` and `src/cli/commands/state/` (extending `CORE-001`'s `src/cli/commands/state/{mod,args}.rs` directory module with `{approve,event,tick}.rs` behind `#[command(flatten)] State(state::StateCommand)`) on top of `STATE-001`'s `Impulse`/`OutboxTap` bus, 7 Gate Extension Windows, and feature-gated `StateBackend`. It runs **in parallel with `STATE-002`, `CODE-002`, and `GW-001`** with strictly disjoint scopes (no `src/cli/hooks/`, no `src/mcp/`, no `src/cli/commands/mod.rs`), before `STATE-005` consolidates `src/` and `crates/acdd-state/` into `crates/acdd/` in Wave 5.

## Quantified Baseline and Target

| Capability | Measured Baseline (`v0.9.5`) | `STATE-003` Target |
|---|---|---|
| State SQLite schema & stale claims | `CURRENT_SCHEMA_VERSION = 6`; crashed worker claims require manual recovery | **`CURRENT_SCHEMA_VERSION = 7`** (`timers`, `inbox`, `outbox`, `lease_expires_at`, `parent_run_id`, `waiting_on_run_id`); automatic TTL lease reclamation (`limits.claim_ttl_seconds`) renewed on `verify`/`wait`; fail-closed on older binaries |
| Human approval cost (`mode: manual`) & safety | Requires active session wait; no worker anti-self-approval check | **`0` LLM tokens & `0` idle RAM**; CAS `claim_revision` + anti-self-approval (`usecases/commands/approval.rs` + `src/cli/commands/state/approve.rs`); zero MCP approval tools |
| Event ingress, tick & outbox | No `acdd event`, no `acdd tick`, no durable `timers`/`inbox`/`outbox` | **`acdd event` + crash-safe `acdd tick` (`timers -> leases -> inbox -> outbox`)** with `dedup_key`/`coalesce_window`, payload caps, dead-letter retention, and `OutboxTap` pacing |
| Multi-workflow composition | Single workflow per run | **Nested `workflow: <name>` gates (explicit gate `limits.max_depth`) + `pass: <gate_id>` loops + tail-call `pass: workflow:<name>` chaining** governed by `GateDef.save` with parent wake-up receipts/spec paths and failure/cancel cascade |
| Worker environment hygiene | Inherits host env vars | **Pre-spawn `spawner.rs` scrubbing** stripping `*_KEY/*_TOKEN/*_SECRET/*_PASSWORD` unless exact-listed in `env_allowlist` (no `*`) |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0020](../../adr/0020-local-swarm-authority-and-three-tier-memory-bus.md) | State persistence is mutated exclusively by the `acdd` owner via `state_store` URI / `ACDD_STATE_STORE_URL` with MVCC-safe atomic CAS/upsert predicates and `StateNotifier` wakeup signals; external UI/gateway peers never link `rusqlite`, submit CAS-checked `claim_revision` approvals, and wake timers via `acdd up` / `sleep_until(next_timer)` calling `acdd tick`. |
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | `OutboxTap` on `STATE-001`'s `Impulse` bus populates `outbox` rows atomically inside the same `StateTx` transaction. |
| [ADR 0024](../../adr/0024-domain-agnostic-territory-graph-slicing-and-active-supervisor-engine.md) | `inbox` / `acdd event` carries domain-agnostic typed `source` and `signal_kind` metadata, and `acdd tick` exposes a post-drain dispatch seam for Lvl2 `supervisor` wakeup without coupling to any specific domain. |

## Tasks in this milestone

### task: sqlite-v7-reactive-schema-and-lease-stamp

```yaml
task_ref: sqlite-v7-reactive-schema-and-lease-stamp
target: "Migrate state schema v6 -> v7 (timers, inbox, outbox with CHECK (json_valid(...)) on all JSON columns and typed schema_version: 1 #[serde(deny_unknown_fields)] InboxPayload/OutboxEvent structs, non-partial CREATE INDEX idx_gate_traces_run_node_rev ON gate_traces(run_id, node_id, claim_revision, trace_row_id) eliminating full table scans on load_run_graph/latest_trace/CASCADE, gate_claims.lease_expires_at, runs.parent_run_id & runs.waiting_on_run_id typed as Option<RunId> under ARCH-TYPED-DOMAIN-ID; writing PRAGMA user_version = 7 on every migration, disabling foreign_keys safely in migrate_up_to, failing closed on corrupt swarm_inputs JSON, replacing positional 0..30 row_decode column indices with named column mapping, removing global _sqlite_meta.write_seq single-row write contention, collapsing the v1->v6 table-rebuild ladder into a clean canonical v7 DDL that physically drops legacy attempt/cycle_count/root_cycle_count/task_review_cycles, dead gate_traces.{tests_passed,tests_failed,tests_ignored} & 'expected_failure'/'compile_error' CHECK variants, dead gate_artifacts.snapshot_ref, parse_node_kind_compat, and swarm_inputs empty-string node_id='' sentinel overload; retire the legacy REMOVED_REFS table in crates/acdd-state/src/workflow/validate/{options.rs,gates/mod.rs} (preserved during STATE-001 polish per supervisor #3876 to avoid Wave 1 tests/acdd/ overlap) together with the matching expectations in tests/acdd/spec_schemas/paths.rs; and finishing the breaking public DTO typing cutover for NodeKind, ClaimResp.candidate_tree -> CandidateTree (burning all 15 remaining ARCH-V010-STATE-NO-ZERO-TREE-SENTINEL sites handed off from STATE-001: context/{mod,tiers,types}.rs, git_ops/integrate.rs, machine/submit/swarm_transitions.rs, types/records.rs:389, usecases/{commands/claim/{execute,mod},queries/mod,run/integrate,submit/{budget,freshness,observations},verify/{checks,mod}}.rs) while keeping GateNodeRecord.claim_tree: Option<TreeOid> source-compatible for Wave 2 STATE-002 src/state_bridge/services.rs, typed ClaimContract/GuidanceBlock/BlackboardEntryDto/ContextLensSection/ClaimBrief replacing all 8 serde_json::Value fields on ClaimResp/ShowResp (burning ARCH-V010-NO-VALUE-IN-GATE-IO to 0), RunTombstoneRecord, and constructor-injected AcddEnv in usecases/lifecycle/io.rs across acdd-state, runner/waves.rs, src/format/lifecycle.rs, and the 10 tests/acdd/ callers) under store-sqlite, wire resolved state_store URI from acdd_core::config into StateStoreFactory (preserving userinfo-redacting Debug/Display on StateStoreUrl), adapt existing store/sqlite/notify.rs behind StateNotifier in store/notifier.rs (replacing unconfined /tmp/acdd-w-*.sock + per-commit read_dir with confined 0o700 runtime dir sockets, 0o600 schema_version: 1 #[serde(deny_unknown_fields)] WaiterRegistration/WaitTarget files read with bounded take(MAX) under .acdd/waiters/*.json, and Weak-ref/eviction on InProcessNotifier REGISTRY so closed worktrees never leak), stamp initial lease_expires_at on claim, and enforce forward-version rejection"
max_net_loc: 460
contract_revision: 4
depends_on: []
tags:
  - default
scope:
  - crates/acdd-state/src/store/mod.rs
  - crates/acdd-state/src/store/notifier.rs
  - crates/acdd-state/src/store/traits.rs
  - crates/acdd-state/src/store/memory.rs
  - crates/acdd-state/src/store/sqlite/
  - crates/acdd-state/src/types/
  - crates/acdd-state/src/machine/
  - crates/acdd-state/src/usecases/
  - crates/acdd-state/src/runner/waves.rs
  - crates/acdd-state/src/context/
  - crates/acdd-state/src/observability/digest.rs
  - crates/acdd-state/src/harness.rs
  - src/format/lifecycle.rs
  - crates/acdd-state/tests/state_integration.rs
  - crates/acdd-state/tests/state_integration/
  - tests/acdd/claim_knapsack_and_sql_callers.rs
  - tests/acdd/docs_domain_contract.rs
  - tests/acdd/score_contract.rs
  - tests/acdd/spec_schemas/items.rs
  - tests/acdd/spec_schemas/paths.rs
  - tests/acdd/swarm/when_and_sessions.rs
  - tests/acdd/swarm/barriers.rs
  - tests/acdd/swarm/concurrency_and_contention.rs
  - tests/acdd/swarm/nested_containers.rs
  - tests/acdd/verification_and_git/review_signals.rs
invariants:
  - 'INV-LOCAL-SWARM-SINGLE-WRITER: Migration `v6 -> v7` owns `CURRENT_SCHEMA_VERSION = 7`, collapses historical v1->v6 table-rebuild DDL into one canonical schema that physically drops `attempt`/`cycle_count`/`root_cycle_count`, dead `gate_traces.{tests_passed,tests_failed,tests_ignored}` and `gate_artifacts.snapshot_ref` columns, dead `''expected_failure''`/`''compile_error''` CHECK variants, `parse_node_kind_compat`, and `swarm_inputs` `node_id = ''''` sentinel overloading (`ARCH-V010-NO-LEGACY-STATE-COUNTERS`), resolves `state_store` URI (`sqlite://...` default, `state_db` compat, `ACDD_STATE_STORE_URL` env override) without storing remote credentials in `acdd.yaml`, implements local Unix-socket `StateNotifier`, preserves `--no-default-features` `InMemoryStore` parity, and rejects older-binary/downgrade access fail-closed.'
acceptance_criteria:
  - 'AC-1: `v6 -> v7` migration tests, `state_store` URI + `ACDD_STATE_STORE_URL` resolution, local Unix-socket `StateNotifier` wakeups, `InMemoryStore` (`--no-default-features`) parity, shared linked-worktree DB behavior, and older-binary schema rejection pass.'
status: planned
subtasks:
  - subtask_ref: sqlite-v7-tables-and-store-uri-dispatch
    title: "Add state v7 schema/migration under store-sqlite, wire state_store URI + ACDD_STATE_STORE_URL dispatch in store/mod.rs, and implement local Unix-socket StateNotifier"
  - subtask_ref: reactive-types-and-claim-lease-stamp
    title: "Define MVCC-safe reactive store types/traits (plus InMemoryStore parity) and stamp initial lease_expires_at in machine/claim.rs"
```

### task: spawner-env-allowlist-scrubbing

```yaml
task_ref: spawner-env-allowlist-scrubbing
target: "Strip *_KEY, *_TOKEN, *_SECRET, and *_PASSWORD host env vars unconditionally before Command::spawn in both runner/spawner.rs and runner/command.rs using AcddEnv registry constants unless exact-listed in AgentDef/CommandDef env_allowlist, reject wildcard * in schema validation, replace the stale 13-key hardcoded ACDD_* scrub list in runner/command.rs with dynamic ACDD_* scrubbing (covering ACDD_RUN, ACDD_RUN_ID, ACDD_NODE_CURSOR, ACDD_WORKTREE, ACDD_HOOKS so child cargo tests never fail with RUN_SELECTOR_AMBIGUOUS), add declarative test_runner: Option<TestRunnerKind> (CargoLibtest, Pytest, Vitest, Jest, GoTest, PhpUnit, JunitXml, Custom) on DetailedCommandDef and PatternCommandEntry in workflow/schema/commands_proofs.rs, and implement multi-language TestRunnerKind summary observers behind CommandRunnerPort returning typed CommandExecOutcome + TestExecutionObservation::{NotApplicable, Observed, Unparsed} evaluated uniformly in machine/gate/resonator.rs and usecases/verify/ without mutating exit_code"
max_net_loc: 300
contract_revision: 2
depends_on:
  - sqlite-v7-reactive-schema-and-lease-stamp
tags:
  - default
scope:
  - crates/acdd-state/src/runner/spawner.rs
  - crates/acdd-state/src/runner/command.rs
  - crates/acdd-state/src/workflow/schema/agents.rs
  - crates/acdd-state/src/workflow/schema/commands_proofs.rs
  - crates/acdd-state/src/machine/gate/resonator.rs
  - crates/acdd-state/src/usecases/verify/
  - crates/acdd-state/tests/state_integration/runner_env/
invariants:
  - 'INV-SECRET-ISOLATION: Secret scrubbing runs unconditionally before `Command::spawn` with an explicit safe default env and rejects wildcard `*` in `env_allowlist`.'
acceptance_criteria:
  - 'AC-1: Tests prove un-allowlisted `*_KEY`/`*_TOKEN`/`*_SECRET`/`*_PASSWORD` env vars never reach spawned workers, exact allowlist entries pass through, and `*` fails `ACDD_WORKFLOW_SCHEMA_INVALID`.'
status: planned
subtasks:
  - subtask_ref: agent-env-allowlist-schema
    title: "Add AgentDef.env_allowlist schema field and fail-closed wildcard * rejection in workflow/schema/agents.rs"
  - subtask_ref: pre-spawn-env-scrubber
    title: "Implement pre-spawn secret env scrubber in runner/spawner.rs and register tests in runner_env/"
```

### task: manual-mode-park-and-cas-approve-reject

```yaml
task_ref: manual-mode-park-and-cas-approve-reject
target: "Implement AgentDef.mode: manual zero-token run parking (exit 0, including escalated gates) and CAS claim_revision + anti-self-approval acdd approve|reject CLI and usecase commands (extending CORE-001's src/cli/commands/state/{mod,args}.rs directory module with approve.rs behind #[command(flatten)] State(state::StateCommand))"
max_net_loc: 380
contract_revision: 3
depends_on:
  - sqlite-v7-reactive-schema-and-lease-stamp
tags:
  - default
scope:
  - crates/acdd-state/src/usecases/commands/mod.rs
  - crates/acdd-state/src/usecases/commands/approval.rs
  - crates/acdd-state/src/machine/reactive/mod.rs
  - crates/acdd-state/src/machine/reactive/park.rs
  - src/cli/commands/state/mod.rs
  - src/cli/commands/state/args.rs
  - src/cli/commands/state/approve.rs
invariants:
  - 'INV-LOCAL-SWARM-SINGLE-WRITER: `approve`/`reject` require matching `claim_revision` (`STALE_CLAIM_REVISION`), reject callers matching the active claim worker, and stay absent from MCP.'
acceptance_criteria:
  - 'AC-1: `mode: manual` and escalated gates park with exit `0` at `0` tokens, stale `claim_revision` fails with `STALE_CLAIM_REVISION`, and self-approval by the active claim worker fails closed.'
status: planned
subtasks:
  - subtask_ref: manual-park-machine-transition
    title: "Add clean exit-0 parking for AgentDef.mode: manual and escalated gates in machine/reactive/park.rs"
  - subtask_ref: cas-and-anti-self-approval-cli
    title: "Implement CAS claim_revision and anti-self-approval checks in usecases/commands/approval.rs and src/cli/commands/state/{mod,approve}.rs"
```

### task: claim-lease-renewal-and-reclamation

```yaml
task_ref: claim-lease-renewal-and-reclamation
target: "Add limits.claim_ttl_seconds in acdd-core, renew claim lease_expires_at on verify and wait activity using constructor-injected acdd_core::platform::clock::Clock (zero ambient Utc::now/SystemTime::now; deterministic FakeClock tests), and reclaim expired leases via explicit MVCC-safe atomic CAS predicates (claim_next_ready / lease reclamation) with BACKEND_CONFLICT race protection"
max_net_loc: 300
contract_revision: 1
depends_on:
  - manual-mode-park-and-cas-approve-reject
tags:
  - default
scope:
  - crates/acdd-state/src/machine/gate/prism.rs
  - crates/acdd-state/src/machine/reactive/mod.rs
  - crates/acdd-state/src/machine/reactive/lease.rs
  - crates/acdd-state/src/usecases/verify/mod.rs
  - crates/acdd-state/src/usecases/verify/lease.rs
  - crates/acdd-core/src/config/limits.rs
invariants:
  - 'INV-ZERO-DAEMON-REACTIVE-PULSE: Active claims renew `lease_expires_at` on `verify` and `wait` while expired hung leases reclaim deterministically via explicit atomic CAS predicates (MVCC-safe for future Postgres `FOR UPDATE SKIP LOCKED`) without corrupting active worktrees or racing (`BACKEND_CONFLICT`).'
acceptance_criteria:
  - 'AC-1: Renewed leases stay active across TTL windows, expired leases reclaim cleanly via explicit CAS predicates, and concurrent lease races return `BACKEND_CONFLICT`.'
status: planned
subtasks:
  - subtask_ref: claim-ttl-config-and-renewal
    title: "Add limits.claim_ttl_seconds and lease renewal hooks on verify and wait activity"
  - subtask_ref: expired-lease-reclamation-machine
    title: "Implement deterministic MVCC-safe atomic CAS expired-lease reclamation and race handling in machine/lease.rs"
```

### task: durable-timers-cron-and-snooze

```yaml
task_ref: durable-timers-cron-and-snooze
target: "Implement durable cron and one-shot snooze/defer timers in SQLite v7 evaluated strictly via constructor-injected acdd_core::platform::clock::Clock (deterministic FakeClock tests, zero sleep) with strict cron schema validation and zero-polling enqueue into inbox"
max_net_loc: 360
contract_revision: 1
depends_on:
  - claim-lease-renewal-and-reclamation
tags:
  - default
scope:
  - crates/acdd-state/src/machine/gate/prism.rs
  - crates/acdd-state/src/machine/reactive/mod.rs
  - crates/acdd-state/src/machine/reactive/timers.rs
  - crates/acdd-state/src/usecases/reactive/mod.rs
  - crates/acdd-state/src/usecases/reactive/timers.rs
  - crates/acdd-state/src/workflow/schema/mod.rs
  - crates/acdd-state/src/workflow/schema/timers.rs
invariants:
  - 'INV-ZERO-DAEMON-REACTIVE-PULSE: Recurring cron schedules and one-shot `snooze`/`defer` timers validate at schema load (`ACDD_WORKFLOW_SCHEMA_INVALID` on malformed cron) and fire due triggers without busy polling.'
acceptance_criteria:
  - 'AC-2: Malformed cron expressions fail closed; due recurring cron and one-shot `snooze`/`defer` timers enqueue inbox items deterministically.'
status: planned
subtasks:
  - subtask_ref: timer-schema-and-cron-eval
    title: "Add workflow timer schema validation and deterministic next-fire cron evaluation"
  - subtask_ref: snooze-defer-and-due-timer-enqueue
    title: "Implement one-shot snooze/defer scheduling and due-timer inbox enqueue in usecases/timers.rs"
```

### task: inbox-dedup-coalesce-and-event-cli

```yaml
task_ref: inbox-dedup-coalesce-and-event-cli
target: "Implement acdd event CLI, bounded-payload inbox enqueue with explicit MVCC-safe atomic upsert dedup_key and coalesce_window folding, StateNotifier wakeup emission, input.<field> binding, persisted session_id @mention wake, dead-letter handling, and lock-free save: none dispatch"
max_net_loc: 420
contract_revision: 1
depends_on:
  - durable-timers-cron-and-snooze
tags:
  - default
scope:
  - crates/acdd-state/src/usecases/reactive/mod.rs
  - crates/acdd-state/src/usecases/reactive/inbox.rs
  - src/cli/commands/state/mod.rs
  - src/cli/commands/state/event.rs
invariants:
  - 'INV-ZERO-DAEMON-REACTIVE-PULSE: Bursty triggers sharing `dedup_key` or `coalesce_window` fold via explicit MVCC-safe atomic upsert predicates under payload-size and dead-letter bounds, notify waiters through `StateNotifier`, acquire `repo.lock` strictly when `save != none`, and resume parked `session_id` workers on `@mention`.'
acceptance_criteria:
  - 'AC-2: `acdd event` enqueues payloads bound to `input.<field>`, folds bursts via atomic upsert predicates, signals `StateNotifier`, resumes parked `session_id` sessions, rejects oversized payloads, and dispatches `save: none` channels without `.git/acdd/repo.lock`.'
status: planned
subtasks:
  - subtask_ref: acdd-event-cli-and-inbox-coalescing
    title: "Implement acdd event CLI with domain-agnostic typed source/signal_kind metadata (per ADR 0024), payload cap enforcement, atomic upsert dedup_key/coalesce_window folding, and StateNotifier signaling"
  - subtask_ref: lockfree-dispatch-session-wake-and-dead-letter
    title: "Wire input.<field> binding, session_id @mention wake, dead-letter transition, and lock-free save: none dispatch"
```

### task: outbox-tap-and-idempotent-delivery

```yaml
task_ref: outbox-tap-and-idempotent-delivery
target: "Bind STATE-001's OutboxTap port to durable SQLite outbox rows emitting strictly on approval_needed, escalated, and run_completed with (run_id, node_id, claim_revision, event_kind) deduplication, backoff, and digest pacing"
max_net_loc: 340
contract_revision: 1
depends_on:
  - inbox-dedup-coalesce-and-event-cli
tags:
  - default
scope:
  - crates/acdd-state/src/machine/impulse/mod.rs
  - crates/acdd-state/src/machine/impulse/outbox_tap.rs
  - crates/acdd-state/src/usecases/reactive/mod.rs
  - crates/acdd-state/src/usecases/reactive/outbox.rs
invariants:
  - 'INV-LOCAL-SWARM-SINGLE-WRITER: Outbox accepts only `approval_needed`, `escalated`, and `run_completed`, deduplicated per `(run_id, node_id, claim_revision, event_kind)` inside the committing `StateTx`.'
acceptance_criteria:
  - 'AC-2: Unsupported event kinds fail closed; retried dispatches deliver at most once per deduplication tuple with bounded backoff, digest pacing, and dead-letter retention.'
status: planned
subtasks:
  - subtask_ref: outbox-tap-impulse-bridge
    title: "Implement OutboxTap enqueueing closed transition events atomically on Impulse commit"
  - subtask_ref: idempotent-outbox-flush-and-pacing
    title: "Implement deduplicated outbox flush, bounded retry backoff, digest pacing, and retention pruning"
```

### task: pause-and-spawn-child-runs

```yaml
task_ref: pause-and-spawn-child-runs
target: "Implement unified pause_and_spawn_child_run supporting nested workflow: <name> gates (uniform with leaf gate / gates: containers, with nesting depth configured explicitly via gate limits.max_depth / WorkflowDef.limits), pass: <gate_id> back-edges (looping under gate/workflow limits), tail-call pass: workflow:<name> workflow chaining (including from non-terminal save: handoff, without growing the call stack), unified AttemptLedger.epoch (`SessionEpoch`) + uniform `reset_epoch: true` on `pass:`/`fail:`/`on_exhausted:` routes (placed once on `rearchitect` `pass: { to: build, reset_epoch: true }` so bumping `epoch` atomically resets per-gate `(gate, epoch)` `attempt_count` and invalidates prior-epoch builder/reviewer sessions with `context_reset_required = true`, while `AgentDef.reuse` stays intra-epoch and `limits.max_review_cycles` bounds total cycles across epochs), enforce shared `RouteTarget`/`GatePolicy` sub-structs + exhaustive destructuring (no `..` wildcards) in `workflow/inherit.rs` and `machine/inputs/lifecycle.rs` so adding any new `GateDef` field fails to compile unless wired through inheritance and `MachineGateDef`, and acdd start --parent-run with GateDef.save commit integration, child failure/cancel routing, and parent wake-up receipts"
max_net_loc: 420
contract_revision: 1
depends_on:
  - durable-timers-cron-and-snooze
tags:
  - default
scope:
  - crates/acdd-state/src/machine/gate/prism.rs
  - crates/acdd-state/src/machine/reactive/mod.rs
  - crates/acdd-state/src/machine/reactive/child_run.rs
  - crates/acdd-state/src/usecases/run/mod.rs
  - crates/acdd-state/src/usecases/run/child.rs
  - crates/acdd-state/src/workflow/inherit.rs
  - crates/acdd-state/src/workflow/schema/mod.rs
  - crates/acdd-state/src/workflow/schema/spawn.rs
  - crates/acdd-state/src/machine/inputs/lifecycle.rs
invariants:
  - 'INV-ZERO-DAEMON-REACTIVE-PULSE: Nested `workflow: <name>` gates enforce explicit gate `limits.max_depth` / `WorkflowDef.limits`, `pass: <gate_id>` loops enforce gate/workflow `limits`, and tail-call `pass: workflow:<name>` transitions (including from non-terminal `save: handoff`) chain cleanly without growing the call stack; nested child runs integrate commits strictly under `GateDef.save`, cascade parent cancellation, and route child failures to parent fail/escalation.'
acceptance_criteria:
  - 'AC-2: Nested `workflow: <name>` gates wake parents with receipts and produced spec paths while failing closed when exceeding explicit `limits.max_depth`; `pass: <gate_id>` loops respect gate/workflow `limits`; tail-call `pass: workflow:<name>` closes the current run and launches the next; and failed/cancelled nested children trigger parent fail routing.'
status: planned
subtasks:
  - subtask_ref: spawn-run-schema-and-depth-guard
    title: "Add nested workflow: <name> gate form with explicit limits.max_depth, plus pass: <gate_id> | workflow:<name> routing"
  - subtask_ref: child-run-pause-wake-and-cascade
    title: "Implement pause_and_spawn_child_run wake-up, GateDef.save integration, failure routing, cancellation cascade, and Prism AttemptLedger.epoch + uniform reset_epoch: true transitions (resetting per-(gate, epoch) attempt_count and invalidating prior-epoch builder/reviewer sessions while keeping limits.max_review_cycles cross-epoch)"
```

### task: tick-pulse-orchestration-crash-safety-and-runbook

```yaml
task_ref: tick-pulse-orchestration-crash-safety-and-runbook
target: "Orchestrate one-shot locked acdd tick (timers -> leases -> inbox -> outbox) with crash-safe idempotency, queue retention, acdd up/sleep_until integration note, embed first-class audit.yaml workflow, wire workflow extensions: { required, optional } + fail-closed validation across all 7 Gate Extension Windows (including PredicateCapability on when: and Closure actions against SavePolicy::Handoff.allowed_scope), codify the clean reconcile (verified lint/docs/instruction edits pre-run_tests) vs handoff (allowed_scope post-review audit closure flips, .retro/ synthesis, spec archival, and VCS delivery commit) split plus the integration_review minor_defect -> quick_polish -> handoff fast-path in crates/acdd-state/src/workflow/embedded/{mod.rs,code.yaml,audit.yaml} per ADR 0023, rewrite crates/acdd-state/AGENTS.md under ADR 0023, crates/acdd-state/tests/state_integration/reactive/, and tasks/runbook docs"
max_net_loc: 440
contract_revision: 2
depends_on:
  - spawner-env-allowlist-scrubbing
  - manual-mode-park-and-cas-approve-reject
  - claim-lease-renewal-and-reclamation
  - durable-timers-cron-and-snooze
  - inbox-dedup-coalesce-and-event-cli
  - outbox-tap-and-idempotent-delivery
  - pause-and-spawn-child-runs
tags:
  - default
scope:
  - crates/acdd-state/AGENTS.md
  - crates/acdd-state/src/machine/reactive/mod.rs
  - crates/acdd-state/src/usecases/reactive/mod.rs
  - crates/acdd-state/src/usecases/reactive/tick.rs
  - crates/acdd-state/src/workflow/embedded/mod.rs
  - crates/acdd-state/src/workflow/embedded/code.yaml
  - crates/acdd-state/src/workflow/embedded/audit.yaml
  - src/cli/commands/state/mod.rs
  - src/cli/commands/state/tick.rs
  - crates/acdd-state/tests/state_integration.rs
  - crates/acdd-state/tests/state_integration/reactive/
  - docs/reference/tasks.md
  - docs/runbooks/reactive-tick.md
invariants:
  - 'INV-ZERO-DAEMON-REACTIVE-PULSE: Concurrent `acdd tick` invocations serialize via lock/lease, drain strictly `timers -> leases -> inbox -> outbox`, and remain idempotent after mid-tick crashes.'
acceptance_criteria:
  - 'AC-2: Crash-recovery, concurrent-tick, child-run wake-up, and retention tests in `crates/acdd-state/tests/state_integration/reactive/` pass; `docs/reference/tasks.md` and `docs/runbooks/reactive-tick.md` (`systemd.timer`, `launchd`, `cron`, `acdd up` wakeup) pass `acdd docs check`.'
status: planned
subtasks:
  - subtask_ref: crash-safe-tick-drain-pipeline
    title: "Implement locked timers -> leases -> inbox -> outbox tick pipeline with post-drain Lvl2 supervisor dispatch seam (per ADR 0024), mid-tick crash-safe idempotency, and retention pruning"
  - subtask_ref: reactive-e2e-suite-and-tick-runbook
    title: "Add crates/acdd-state/tests/state_integration/reactive/ matrix and document reactive tasks plus systemd/launchd/cron/acdd-up runbook"
```
