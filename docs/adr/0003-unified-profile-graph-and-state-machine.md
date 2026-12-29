---
title: "ADR 0003: Unified Profile Graph and State Machine"
doc_type: adr
status: accepted
date: 2026-11-17
---

# ADR 0003: Unified Profile Graph and State Machine

## Status

Accepted. Extended for `v0.10` by [ADR 0018](0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) (`Impulse` bus, four Gate Optics, `acdd-spec` absorbed into `acdd-core`), [ADR 0020](0020-local-swarm-authority-and-three-tier-memory-bus.md) (`v7` reactive queues, Postgres-ready `StateBackend`, nested `workflow:` gates and `pass: workflow:<name>` chaining), [ADR 0021](0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md) (organ-scoped `docs/specs/`), and [ADR 0023](0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md) (three-class extensions, seven gate windows, non-terminal `handoff.allowed_scope`, first-class embedded `audit`).

## Context

Maintaining separate execution engines, storage tables, and CLI/MCP surfaces for milestones, in-place plans, and root-only workflows duplicated DAG scheduling, claim locking, review routing, and recovery paths. Unifying all stateful execution around one declarative workflow graph and one pure state-transition core eliminates structural drift while supporting both Git-tracked specifications and ephemeral `--goal` runs.

## Decision

### 1. Two Primitives: `WorkflowDef` (`version: 2`) and `Run`

All lifecycle execution collapses onto two orthogonal primitives across `crates/acdd-spec` and `crates/acdd-state`:

1. **`WorkflowDef` (`version: 2`)**: Declarative YAML graph (`inherit`, `git:`, `save:`, `tags:`, `protected_paths:`, `default_tools:`, `modules:`, `limits:`, `agents:`, `commands:`, `scope_args_by_pattern:`, `proofs:`, `guidance:`, `contours:`, `gate_templates:`, `gates:` or mutually exclusive `gates_patch:`). Agents under `agents:` (adding built-in `coordinator: { mode: inline }`) declare execution mode, model preferences, optional `runner:`, and structured `reuse:` (`never | on_reject | always | { policy, max_reuses?, max_context_tokens? }`). Save policies use mutually exclusive variants (`none | readonly | snapshot | commit | handoff: { archive, prune, commit_scope, immutable, scope_mode?: lazy|strict|off, repack?: none|linear|by_task|last|squash, report? }`). Embedded baselines are strictly three core workflows (`base`, `code`, `documentation`), while auxiliary templates (`audit`, `spec_planning`, `hotfix`) ship under `skills/acdd/references/acdd-workflow-examples/`. `.acdd/workflows/default.yaml` automatically becomes the workspace default when present (discovered via `workflows_dirs`, default `[".acdd/workflows"]`), while `in_place` is an execution mode (`--in-place` or `git.isolation: in_place` in a workflow) that neutralizes `save: commit` to `none`. Strict `deny_unknown_fields` parsing rejects legacy or invalid workflow YAML (`ACDD_WORKFLOW_SCHEMA_INVALID`) separately from specification validation failures (`ACDD_SPEC_SCHEMA_INVALID`), and gate `save.report` materializes reports strictly under `.acdd/reports/*.{md,json}` on pass (`SubmitResp.report_path`).
2. **`Run`**: One active or completed execution instance bound to a `SpecDocument` (`docs/milestones/*.md`, `docs/plans/*.md`, parsed and statically validated in `crates/acdd-spec` over `SpecRuntimeOverlay`) or an ephemeral `--goal` specification (`.acdd/run/<run_id>/spec.md`, with optional `inputs` and `event`) and materialized into a `gate_nodes` DAG addressed by validated [`NodeCursor`](../../crates/acdd-core/src/contracts/ids.rs) and `GateSelector` identifiers.

### 2. Node Hierarchy, `SpecDocument`, and `blueprint_synthesis`

- **Unified `GateMode` & `swarm:` executor**: Plain `gates:` containers execute with `mode: linear` (default sequential) or `mode: parallel` (simultaneous heterogeneous `gates[]` up to `max_concurrency` joining at one consolidated rejection barrier). Dynamic sharding uses first-class `swarm: { over, gates, max_concurrency, supervisor? }` alongside `command:` and `agent:`, evaluating `swarm.over` (`spec.<field>`, `input.<field>`, `<gate_id>.<field>`, pipe fallback chains, `{ count: N }`, or `{ items, args }`) left-to-right to the first non-empty collection and binding typed payloads into `ClaimResp.inputs` (while `GateDef.with` remains strictly for `call:`/`check:`). Any container may bind `coordinator: <agent>` to `thread_id = <container_cursor>`.
- **`GateNode` hierarchy & cursors**: `container` (linear, parallel, or swarm gate group such as `blueprint_synthesis` or `tasks`), `root_gate` (pre-task or post-task gate such as `verify`, `polish`, `integration_review`, `handoff`), `task` (`gate_id = "__task__"`, `task_ref = <ref>`), and `task_gate` / shard gate addressed by uniform hierarchical cursors (`<container>[<item_id>].<gate>`, e.g. `tasks[core-cleanup].build`).
- **Lifecycle states**: `SpecDocument` uses four statuses (`planned`, `active`, `completed`, `cancelled`; cancelled requires a non-empty `cancellation_reason`). `GateNode` uses `pending`, `ready`, `in_progress`, `completed`, `stale`, `escalated`, and `cancelled`.
- **Conditional `when:` & routing**: Root, container, and shard gates support pure boolean `when:` expressions (`!`, `&`, `+`, `|`, parentheses) over `tags`, `spec.*`, `input.*`, `<gate_id>.*`, `item.*`, `event.*`, and `diff.*`. Execution proofs ([`ProofKind`](../../crates/acdd-state/src/workflow/schema/commands_proofs.rs)) remain strictly `none | command | call`, while structured review and approval contracts (`proofs.review` in `base.yaml`, `proofs.blueprint`, and `proofs.blueprint_review`) are declarative JSON Schemas under `proofs:` (enforcing 1:1 `gate.contours` keys on any schema declaring `contours`). Sibling routing uses explicit `pass:` and declarative `fail:` (`<gate>` scalar or priority-ordered `{ <kind>: <gate> | { to, reset_context? } }` maps validated statically against proof `rejection_kinds`) with bounded `max_attempts` (default `3`, `>= 1`; a per-gate counter that `reopen` resets) and `independent_from` worker separation (`TASK_REVIEW_NOT_INDEPENDENT`). The task-wide `limits.max_review_cycles` (default `3`) counts rejected build/review cycles from persisted `findings` artifacts, so `reopen`, `sync`, and `rearchitect` never reset it, and the rejection that reaches it escalates the gate. Any matched `fail:` route with `reset_context: true` (such as `tasks.review -> rearchitect -> build` for `architectural_drift` in `code.yaml` / `.acdd/workflows/default.yaml`) flags `ClaimResp.context_reset_required = true` on the resumed gate and rotates `ACDD_AGENT_SESSION_ID` in `acdd run` (or resets `last_session_id` per `AgentReusePolicy`) so workers discard stale assumptions; in `mode: parallel` containers, the barrier selects the first matching route in declared map order regardless of child completion order. Optional lazy `swarm.supervisor: { agent, wake_on, interval_seconds?, max_interventions? }` wakes only on configured triggers and closes automatically on `settled`.
- **Lock-free `save: none` vs mutating isolation**: `save: none` executes concurrently under SQLite `BEGIN IMMEDIATE` CAS (`claim_revision` + `node_version`) with zero `repo.lock` or `TreeOid` snapshots; `save != none` enforces disjoint `scope` globs (`TASK_SCOPE_CONFLICT`) or isolated per-item/per-branch worktrees integrated deterministically before `save: handoff` (which defaults to `scope_mode: lazy`, stamps `Acdd-Integrated` trailers, absorbs pre-handoff `polish`, and supports worktree-only `repack`).
- **Pre-task blueprint fan-out & budgets**: Passing `blueprint_synthesis` with `proof.tasks[<task_ref>]` (including `canonical_owners`, `mechanism_rules`, and optional `max_net_loc` alongside scope, interfaces, and incoming/outgoing seams) fans out per-task architectural slices (`pre_task_slice`) delivered to each task on `claim`, along with `paths.instructions` (`AGENTS.md`, scoped `TESTS.md`) and `paths.adrs` (relevant ADRs). `tasks.build` enforces `max_net_loc` against scoped production Git delta (excluding test files) unless the latest numeric `blackboard` decision (`topic: decisions`, `approved_max_net_loc: N`) on the task, authored by someone other than the implementer, covers the measured delta; free-text overrides never lift the budget.
- **Run spec and task scopes**: The run worktree spec is the source of truth for an active run. Task worktrees copy it from the run worktree, `sync` commits an amended spec to an ACDD-managed run branch after the state update, and `claim` fails closed when the claimed worktree spec differs from the run `spec_digest`. `extend_scope` reserves the declared scope of every non-terminal task, pending tasks and distinct worktrees included, and stays inside the spec `owners` roots when the spec declares them.
- **Terminal pruning**: Terminal `archive` / `prune` or `acdd clear` removes active run rows into compact `run_tombstones` while retaining committed archive manifests (`closure:` + per-task `receipt:`).

### 3. Pure Functional Core and `StateBackend` CAS Boundary

> [!IMPORTANT]
> Invariant: The state machine reducer stays 100% pure and SQLite imports stay confined to `crates/acdd-state/src/store/sqlite/`.
> - INV-STATE-PURE-MACHINE: `crates/acdd-state/src/machine/` is a pure functional transition planner with zero `std::fs`, `std::process`, `std::net`, or `rusqlite` calls. [`evaluate_transition`](../../crates/acdd-state/src/machine/mod.rs)
> - INV-STATE-SQLITE-CONFINED: Direct `rusqlite` usage in `crates/acdd-state/src/` is confined exclusively to `crates/acdd-state/src/store/sqlite/`, while `usecases/` routes persistence through `&dyn StateBackend` (`exec_tx_dyn`). [`open_read_only_if_exists`](../../crates/acdd-state/src/store/sqlite/mod.rs)
> - INV-BOUNDED-BUDGET-AUTHORITY: A task exceeds its blueprint `max_net_loc` only under the latest numeric non-self approval covering the measured net LOC; free-text overrides never lift the budget. [`enforce_blueprint_max_net_loc`](../../crates/acdd-state/src/usecases/submit/budget.rs)
> - INV-CUMULATIVE-REVIEW-LOOP: Rejected build/review cycles are counted per task from persisted findings and escalate at `limits.max_review_cycles`; `reopen`, `sync`, and `rearchitect` never reset the count. [`task_review_cycles`](../../crates/acdd-state/src/machine/gate/prism.rs)
> - INV-RESERVED-TASK-SCOPES: `extend_scope` and `ScopeMode::Lazy` verify auto-admission share one admission policy (spec `owners` confinement plus reservations) and reject paths declared by any other non-terminal task regardless of worktree isolation. [`check_task_scope_overlap`](../../crates/acdd-state/src/machine/gate/membrane.rs)
> - INV-RUN-SCOPED-SPEC-SSOT: An active run reads its spec from the run worktree, and `claim` fails closed on a spec digest mismatch in the claimed worktree. [`run_spec_root`](../../crates/acdd-state/src/context/slices.rs)
> - INV-STATE-SINGLE-VALIDATOR: All workspace, spec, workflow, and dependency validation routes through `acdd_spec::{validate, deps}`, `acdd_state::validate`, and `acdd_state::usecases::deps`, and all `when:` parsing/evaluation routes through `WhenExpr`. [`validate_workspace`](../../crates/acdd-state/src/validate.rs) [`normalize_optional_when`](../../crates/acdd-state/src/workflow/when.rs)

```acdd-rule
id: INV-STATE-PURE-MACHINE
invariant: INV-STATE-PURE-MACHINE
severity: error
kind: forbid_dependency
from:
  zones: [state_machine]
to:
  paths:
    - "crates/acdd-state/src/store/**"
    - "crates/acdd-state/src/git_ops/**"
    - "crates/acdd-state/src/runner/**"
    - "crates/acdd-state/src/usecases/**"
    - "crates/acdd-core/src/fs/mod.rs"
    - "crates/acdd-core/src/git/**"
    - "crates/acdd-core/src/platform/lock.rs"
    - "crates/acdd-core/src/platform/sys.rs"
  external_symbols: ["std::fs", "std::process", "std::net", "std::env", "std::time::SystemTime", "std::time::Instant", "rusqlite"]
include_tests: false
```

```acdd-rule
id: INV-STATE-SQLITE-CONFINED
invariant: INV-STATE-SQLITE-CONFINED
severity: error
kind: single_owner
from:
  zones: [state]
to:
  external_symbols: ["rusqlite"]
owner_paths: ["crates/acdd-state/src/store/sqlite/**"]
include_tests: false
```

```acdd-rule
id: INV-STATE-SQLITE-LEAF
invariant: INV-STATE-SQLITE-CONFINED
severity: error
kind: forbid_dependency
from:
  zones: [state_sqlite]
to:
  paths:
    - "crates/acdd-state/src/git_ops/**"
    - "crates/acdd-state/src/usecases/**"
    - "crates/acdd-state/src/runner/**"
    - "crates/acdd-core/src/git/**"
include_tests: false
```

- **`StateBackend` (`StateReader` / `StateTx`)**: Short optimistic-CAS transactions verify `node_version` and `runs.generation`, returning `ErrorCode::BackendConflict` on concurrent drift.
- **Canonical errors**: `acdd-core::errors::AcddError` is the sole structured error type across all workspace crates (`StateError` compatibility alias removed), carrying `ErrorCode`, a message, and an optional hint while keeping stable wire names and exit codes.
- **SQLite schema**: [`crates/acdd-state/src/store/sqlite/schema.rs`](../../crates/acdd-state/src/store/sqlite/schema.rs) defines `_sqlite_meta` (`schema_version = 5`, `write_seq`, `last_backup_seq`) and 10 domain tables: `runs` (including `inputs_json`, `event_json`, `attached_specs_json`), `gate_nodes` (including `last_session_id`, `reuse_count`, `last_context_tokens`, `supervisor_interventions`), `task_dependencies`, `subtasks`, `gate_claims`, `gate_traces`, `gate_artifacts`, `blackboard` (including `thread_id`, `seq`, `mentions_json`), `run_tombstones`, and `swarm_inputs`.

Use `ControlFlow` for early exits and borrow loaded graph slices through use-case phases. Keep one-caller preparation and accumulator structs out of the state API.

### 4. Operational Swarm Control and Peer Blackboard

- **Operational `acdd swarm` (`claim | pulse | wait`)**: `acdd swarm claim` atomically claims the next ready shard/gate (optionally scoped to `--container`); `acdd swarm pulse` (`acdd_state(action: "swarm_pulse")`) provides a `< 5 ms` read-only status snapshot (`SwarmPulseResp`, optionally enriched by `DomainProvider::swarm_health`); `acdd swarm wait` (`acdd_state(action: "swarm_wait")`) waits bounded by `--timeout` until the swarm or container settles.
- **Semantic `acdd blackboard` (`read | post | wait`)**: Blackboard messages scope to a `Run`, `NodeCursor`, `SubtaskRef`, or container `thread_id` across six topics (`draft`, `notes`, `findings`, `blockers`, `decisions`, `deferred`) with `@mention` routing (`@<worker_id>`, `@<node_cursor>`, `@agent:<agent>`, `@coordinator`, `@all`) and monotonic `seq`. Reads return summaries newest-first (default 50 items, max 100, with `runs.generation` paging fences). `acdd blackboard --action wait` (`acdd_blackboard(action: "wait")`) defaults to `mentions_only: true` for zero-token bounded peer coordination.

## Consequences

- Ephemeral `--goal` runs, `in_place` plans, taskless workflows, parallel/swarm containers, and multi-task `worktree` milestones execute through one flat CLI (`acdd start`, `claim`, `verify`, `submit`, `next`, `status`, `show`, `run`, `swarm`, `blackboard`, `validate`, `roadmap`, `draft`) and five MCP state tools (`acdd_state`, `acdd_claim`, `acdd_verify`, `acdd_submit`, `acdd_blackboard`).
- Pure `machine/` transition rules execute in `< 5 ms` against in-memory backends in `RunHarness::in_memory()` without disk or Git overhead.
- Unrecognized YAML fields, stale `claim_revision`, and worker collisions fail closed with deterministic `ErrorCode` diagnostics (exit codes `2`, `3`, `4`).
