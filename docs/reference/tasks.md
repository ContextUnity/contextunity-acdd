---
doc_type: api
title: State, tasks & lifecycle
---

# State, tasks & lifecycle

A single declarative `Run` + `WorkflowDef` state engine in
[`crates/acdd-state`](../../crates/acdd-state/src/lib.rs), declarative spec
parsing/validation/roadmap in [`crates/acdd-core/src/spec/`](../../crates/acdd-core/src/spec/mod.rs),
and leaf contracts in [`crates/acdd-core`](../../crates/acdd-core/src/lib.rs)
([ADR 0003](../adr/0003-unified-profile-graph-and-state-machine.md)).
Domain-specific code/docs hooks (`call:`, `checks:`, `context:`, and `<domain>_<name>`
plugin tools) connect through [`DomainProvider`](../../crates/acdd-core/src/ports/domain.rs)
implementations in [`src/state_bridge/`](../../src/state_bridge/mod.rs)
([ADR 0004](../adr/0004-domain-provider-spi-and-plugin-tools.md)).

---

## Core Concepts: `Run`, `WorkflowDef`, and `GateNode`

Every lifecycle execution instantiates one **`Run`** bound to a resolved
**`v2` `WorkflowDef`**:

- **`Run`**: Created by `acdd start` (from a workspace-confined spec file or
  ephemeral `--goal`), storing immutable `profile_json`, `spec_digest`,
  `isolation` (`worktree` or `in_place`), optional `target_base` / `branch` /
  `worktree`, `trace_id`, and monotonic optimistic `generation` (`>= 1`).
- **`GateNode` (`gate_nodes`)**: Materializes the workflow's `gates:` hierarchy
  (including `mode: linear | parallel` containers and `swarm:` dynamic sharding)
  into one tree of typed nodes addressed by dotted/hierarchical `NodeCursor` identifiers:
  - `container`: Structural group of gates (`linear`, `parallel`, or `swarm`, e.g. `blueprint_synthesis`, `tasks`) or shard root (`task_ref` set, `gate_id = "__task__"`, identified by `GateNodeRecord::is_shard_root()`) matching `swarm.over` / `when:` expressions.
  - `gate`: Executable leaf gate — either root/milestone-scoped (`task_ref` unset, e.g. `run_tests`, `polish`, `integration_review`, `handoff`) or shard-scoped (`task_ref` set, e.g. `<task_ref>.build`, `<container>[<item_id>].<gate>`).
- **Node statuses**: `pending`, `ready`, `in_progress`, `completed`, `stale`,
  `escalated`, and `cancelled`.

### Specification format (`### task:`)

Specs under configured `specs:` collections (`docs/milestones/*.md`,
`docs/plans/*.md`) use YAML frontmatter + fenced `### task: <task_ref>` blocks:

```yaml
task_ref: example-task
target: Clear bounded objective
subtasks:
  - subtask_ref: s1
    title: Implement slice
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - src/example.rs
status: planned
```

For full field parsing rules, see [`crates/acdd-core/src/spec/document/mod.rs`](../../crates/acdd-core/src/spec/document/mod.rs)
and the example feature plan in [example-feature-plan.md](example-feature-plan.md).

---

## Five Flat MCP State Tools and CLI Parity

State operations map symmetrically across the flat CLI and five state MCP tools (`acdd_state`, `acdd_claim`, `acdd_verify`, `acdd_submit`, `acdd_blackboard`):

| Operation | MCP tool / action | CLI command | Purpose |
| --- | --- | --- | --- |
| Status / List / Show / Next | `acdd_state(action: "status \| list \| show \| next \| observability")` | `acdd status`, `list`, `show`, `next` | Read-only run/node inspection, ready waves, and telemetry |
| Start / Draft | `acdd_state(action: "start")` | `acdd start`, `acdd draft` | Initialize a new `Run` (MCP/CLI) or draft numbered spec (CLI `acdd draft`) |
| Roadmap | *(CLI only; `acdd_state` redirects)* | `acdd roadmap` | Inspect cross-spec runs, dependency waves, and critical path |
| Scope / Reopen / Sync / Subtask | `acdd_state(action: "extend_scope \| reopen \| sync \| subtask")` | `acdd extend-scope`, `reopen`, `sync`, `subtask` | Manage scope extensions, cascades, spec sync, and subtasks |
| Clear / Run | `acdd_state(action: "clear \| run")` | `acdd clear`, `acdd run` | Clear tombstones and execute DAG waves (with internal `rebase-ff` landing) |
| Claim | `acdd_claim` | `acdd claim [<node>] [--detail compact\|full]` | Atomically claim a ready/active node and return `ClaimResp` (`<= 24 KiB` compact soft cap, `48 KiB` full) |
| Verify | `acdd_verify` | `acdd verify <node>` | Execute `command:`, `call:`, `checks:`, and scope barrier without advancing |
| Submit | `acdd_submit` | `acdd submit <node> --action pass\|reject` | Advance on `pass` or rewind along `fail:` with `RejectionFindings` |
| Snapshot | `acdd_state(action: "snapshot", snapshot_action: "save \| restore \| clear \| list")` | `acdd snapshot save\|restore\|list\|clear` | Save, restore, list, or delete task and standalone Git checkpoints |
| Swarm Ops | `acdd_state(action: "swarm_claim \| swarm_pulse \| swarm_wait")` | `acdd swarm claim\|pulse\|wait` | Atomic shard claim, `< 5 ms` read-only pulse, and bounded settle wait |
| Blackboard | `acdd_blackboard(action: "read \| post \| wait")` | `acdd blackboard --action read\|post\|wait` | Scoped coordination messages (`draft`, `notes`, `findings`, `blockers`, `decisions`, `deferred`) with `@mention` routing and bounded wait |

- **Optional `worktree` selector**: supported across all 17 built-in MCP tools and `<domain>_<name>` plugin tools (see [CLI reference](cli.md) and [MCP tools](mcp-tools.md)). Out-of-workflow `roadmap` and `draft` actions are excluded from MCP `acdd_state` and fail closed with redirect hints to CLI `acdd roadmap` and `acdd draft`.
- **Enforced invariants (`[ENFORCED]`)**: in Tier 6 `ClaimResp.context_lenses`, `docs.invariants` marks invariants backed by `.acdd/lint/*.yaml` `rules`, `settings:` `invariant` entries, or `acdd-rule` blocks with `[ENFORCED]`.
- **Scoped vs. workspace lint checks**: `lint.lint` runs scoped to the task's files on task gates and workspace-wide on root gates, binding `index_generation` and `live_files_digest` into `execution_digest`.

---

## Gates and evidence

Every gate transition is mediated by `claim -> verify -> submit` (with `verify`
required before `submit` whenever the gate declares `command:`, `call:`,
`checks:`, or `proof: command|call`) inside `crates/acdd-state/src/machine/`:

- **Claim (`claim`)**:
  - Atomically locks or resumes the gate in `gate_claims`, bumping `claim_revision` and `node_version` and recording `claim_tree`.
  - Returns the 6-tier `ClaimResp` envelope (setting `context_reset_required: true` when re-entering after `rearchitect`).
  - Under `git.worktrees: managed` (`acdd start --worktree`), claiming a task gate creates `.worktrees/<run_name>-<task_ref>` on branch `task/<run_name>-<task_ref>`; under `manual` or an explicit `worktree`, it binds to the selected checkout.
  - Taking over another worker's active claim requires `--force` (plus `--steal-remote` across different host fingerprints).
- **Verify (`verify`)**:
  1. Validates working-tree edits against `WorkspacePathPolicy::is_agent_writable` and `protected_paths`. Under `IsolationMode::Worktree` task builds (`ScopeMode::Lazy`), `protected_paths` and candidate inclusion remain hard write barriers (failing closed with `OUT_OF_SCOPE_CHANGES` before any scope mutation), while non-protected out-of-scope edits auto-admit into `extended_scope` (`auto:lazy_scope`) without invalidating the active claim or bumping `contract_revision`, after the same spec `owners` and cross-task reservation checks as `extend-scope` (a failing path fails closed with the same `OUT_OF_SCOPE_CHANGES` or `TASK_SCOPE_CONFLICT` error and hint); `in_place` runs and narrow gates stay strictly scoped (`ScopeMode::Strict`).
  2. Runs configured `command:` (expanding `{test_filter}` when `--test` is passed) or `call: <domain>.<action>`, streaming output to `.acdd/run/<run_id>/traces.jsonl`.
  3. Runs configured `checks: [<domain>.<check>]` (such as `code.seam` and `lint.lint`, which forwards non-blocking Diff X-Ray diagnostics—untouched co-change/shared-callee siblings and ranked `reuse_hints`—via `DomainCheckOutcome::Passed.diagnostics` into `VerifyResp` on both CLI and MCP), then observes post-check freshness (`observe_freshness`) after all checks pass so post-mutation `index_generation` and `execution_digest_salt` values bind into `execution_digest`. When a passing `command:` refreshes `index_generation` or a check's freshness salt on an unchanged candidate tree (for example, by running `acdd build`), `verify` re-runs the configured `checks:` outside `repo.lock` and updates `check_results` and `execution_digest` before finalizing the trace so `submit` does not reject a stale digest. On task gates, `DomainCheckReq` forwards blueprint `outgoing_seams` (`deferred_public_seams`) for non-completed target tasks so `dead_tails.unused_public_api` defers declared seam symbols until `integration_review` / `run_tests` or target completion, and `in_place` runs resolve `baseline_ref` from the task's earliest `GateClaimRecord.claim_tree` (falling back to `parent_task.claim_tree`) so re-claims never raise the file-size ratchet. Both `.acdd/lint/allow.yaml` and `deferred_public_seams` bind into `lint.lint`'s live digest salt.
  4. Checks `ProofKind` (`command` requires exit status `0`; `call` requires action success).
  5. On a mechanical gate (`agent` omitted) with a `fail:` route, interactive
     `acdd verify` and `acdd_verify` record the failed trace and return the error
     with the same claim still active. Retry verification under that claim or
     use `acdd submit --action reject` to take the failure route. `acdd run`
     takes the failure route automatically.
- **Submit (`submit`)**:
  - **Concurrency & independence**: verifies active claim ownership (`TASK_ALREADY_CLAIMED`), `claim_revision` (`STALE_CLAIM_REVISION`), and `independent_from` worker separation (`TASK_REVIEW_NOT_INDEPENDENT`).
  - **Trace & tree/LOC guards**: requires a fresh passing `verify` trace and non-mutating `observe_freshness` parity without auto-running `verify` (`TASK_PROOF_UNOBSERVED` when missing or stale), plus `immutable` checks against `claim_tree` (`TASK_CANDIDATE_MISMATCH`), `need:` predecessor parity, and `max_net_loc` budgets on `tasks.build`.
  - **Budget approvals**: when the scoped production net LOC exceeds the blueprint `max_net_loc`, only a numeric open `decisions` item on the task container lifts the budget: JSON `{"approved_max_net_loc": N, ...}` or an `approved_budget: N` line. The latest numeric approval governs, even when an older one approved more. It must cover the measured net LOC, and its author must not be the claiming worker or the gate agent. A numeric approval binds only to a budget-enforced gate or that gate's task container: posting one with any other `node_id`/`recipient_node_id` target fails with `WORKFLOW_SCHEMA_INVALID`, so it never silently lapses at submit. Free-text `BUDGET_OVERRIDE` lines never lift the budget. Each failure returns `GATE_VERIFICATION_FAILED` with the measured net LOC and the required numeric form.
  - **On `--action pass`**: validates execution proofs (`command`, `call`) and JSON Schema `custom_evidence` (`proofs.review`, `proofs.blueprint`, `proofs.blueprint_review`, or custom `proofs:` / inline schemas, including 1:1 `gate.contours` checks when declared), confirms all task `subtasks` have terminal evidence on `save: commit | handoff`, runs `save` (`none`, `readonly`, `snapshot`, `commit`, or `handoff`), writes `save.report`, and advances along `pass:`.
  - **On `--action reject`**: requires structured `RejectionFindings` (optional `kind` defaulting to `defect`, routed via the gate's declarative `fail:` scalar or `{ <kind>: <gate> | { to, reset_context? } }` map, failing closed on undeclared kinds), or marks the node `escalated` at `max_attempts`.
  - **Cumulative review loop**: each rejection persists a `findings` artifact. The task's count of these artifacts is its cumulative build/review cycle count. `reopen`, `sync`, and `rearchitect` never reset it. The rejection that brings the count to `limits.max_review_cycles` (default `3`) marks the rejecting gate `escalated`. After that, every operator `acdd reopen` allows one more claim, and the next rejection escalates again. `ClaimResp.review_cycles`, `acdd status` (`review_cycles` per task), and `acdd show` on task nodes report `{count, limit}`.

### 6-Tier Claim Context Budget (`ClaimResp`)

[`GateContextAssembler`](../../crates/acdd-state/src/context/mod.rs) (exposed via
`build_claim_context`) builds `ClaimResp` identically for `claim`, `show`, and
`run` with `optional_target_cap = response_max_bytes.min(response_hard_cap)`
(default `24,576`-byte (`24 KiB`) compact soft ceiling; `detail: "full"` expands to `48 KiB`)
and `response_hard_cap` (`ResponsePolicy.max_output_bytes`, bounded by `48 KiB`
in full mode, capping the entire `ClaimResp` across Tiers 1–6 and
`omitted_sections`) across six ordered tiers:

1. **Tier 1 (`contract` + `guidance`)**: Mandatory claimed contract (omitting
   empty `invariants` and default `tools` matching `workflow.default_tools`,
   sending the full spec body on `blueprint_synthesis` or taskless specs and
   `spec_path` on post-task root gates, plus budget-projected
   `contract.attached_specs[]` with `attached_specs_omitted` tracking and
   optional reclaim when multi-spec runs attach secondary specs) plus resolved gate guidance (never
   truncated; settled at its exact `total_bytes` fixpoint and failing closed with
   `GUIDANCE_BUDGET_EXCEEDED` only when Tier 1 exceeds
   `tier1_cap = limits.max_guidance_bytes.min(response_hard_cap)`, or when
   mandatory Tier 1 plus required omission notices still exceeds
   `response_hard_cap` after reclaiming optional items). When compact Tier 1
   fits within `tier1_cap` but exceeds `optional_target_cap` (`24,576` bytes),
   `ClaimResp` succeeds with zero optional budget and records omitted Tiers 2–6
   in `omitted_sections` within `response_hard_cap` (reclaiming lower-priority
   optional items when needed so omission notices are never silently dropped).
   When `limits.max_guidance_bytes < optional_target_cap`, `tier1_cap` bounds
   only Tier 1 while optional Tiers 2–6 may fill up to
   `optional_target_cap <= response_hard_cap`.
2. **Tier 2 (`unresolved_findings` + failed trace tail)**: Container-sibling
   (`parent_id == node.parent_id`) rework findings and latest failed trace
   excerpt, cleared automatically once the rejecting node passes or the latest
   container trace passes/runs; drops trace tail first and omits
   `unresolved_findings` into `omitted_sections` when compact budget is exceeded.
3. **Tier 3 (`pre_task_slice`)**: Per-task slice (`proof.tasks[<task_ref>]`,
   including optional `consumers`, `edge_cases`, and `reference_patterns`)
   with global negative boundaries and cited invariants, or the global
   blueprint slice on post-task root gates, plus `predecessor_proofs` from
   completed same-container sibling gates emitting `ArtifactKind::Proof`
   (e.g., `recon` $\to$ `analyze` $\to$ `triage` in `audit`) (skipped alongside Tiers 4–5 on pure
   receipt/commit gates).
   When the full slice exceeds the compact claim cap, `ClaimResp` attaches a
   projected core slice (`max_net_loc`, `canonical_owners`, `reference_patterns`
   with compact symbol outlines, `consumers`, `edge_cases`, `negative_boundaries`,
   `verification_seam`)
   instead of dropping the blueprint whole. `*.build` claims and `acdd verify`
   also surface the live `budget` (`BudgetStatus`: `max_net_loc`, `approved`,
   `net_loc`, `remaining`), `modified_existing_tests`, caller-ranked reuse symbols,
   and `foreign_scope_writes` escalate hints; `acdd verify` delivers `edit_pulse`
   ratchet findings (`file_growth`, `complexity_regression`, `new_public_symbol`,
   `new_file`) and edit-time co-change sibling hints.
4. **Tier 4 (`dependency_receipts`)**: Accepted receipts of completed dependency
   tasks, deduplicated to the latest `claim_revision` per dependency with compact
   coordinates (`node_cursor`, `candidate_tree`, `committed_oid?`, `accepted_at`).
5. **Tier 5 (`blackboard`)**: Up to 8 open messages (`Open` only, excluding
   `Findings` and `Deferred`), prioritizing `Decisions` and `Blockers` before
   filling remaining slots with newest `Notes`. Full payloads (up to 1200 chars)
   are kept for `Blockers`, budget decisions, and the latest `Decisions`
   targeting the claimed node; older `Notes` and other-node decisions render as
   compact 1-line pointers (`#id [topic] <summary>`). Omitted counts are recorded
   in `omitted_sections` whenever `shown < relevant_total`.
   Every `acdd claim` also persists the full `detail="full"` Markdown snapshot under
   `.acdd/run/<run_id>/claim-<lowercase_slug>-<sha12>-r<rev>.md` (up to a 48-byte lowercase
   ASCII slug plus the first 12 hex chars of SHA-256 over the original case-sensitive `node_id`,
   omitting the slug prefix if empty, and `-r<claim_revision>`), linking that `.md` file by
   default in `ClaimResp.full_claim_path` and Markdown output.
6. **Tier 6 (`context_lenses`)**: `DomainProvider` lenses declared in `gate.context`
   (`specs.<name>`, `paths.<name>`, `docs.invariants`, `code.symbols`, `code.tests`, `code.external_callers`, `code.review_signals`)
   receive proportional per-lens budgets using domain-agnostic graph metadata from
   `DomainContextReq` (`baseline_ref`, `candidate_tree`, `rejected_claim_trees`, `reserved_task_scopes`).
   Producers compact lens payloads upfront
   (`paths.instructions` omits heading TOC spam, `code.symbols` filters generated/derive
   methods, `code.tests` deduplicates paths capped at top 8, `code.external_callers`
   caps at top 5 plus overflow count, and `code.review_signals` caps and trims
   `round_deltas`, `modified_existing_tests`, and `foreign_scope_writes` with
   `*_omitted` overflow counts within `max_bytes`). Providers and Tier 6 fallback share compact JSON
   accounting for complete and truncated envelopes, including array separators. Bounded 0-1
   knapsack selection preserves original candidate order across equal-score subsets. Empty
   lenses are skipped, and budget-exhausted lenses are recorded in `omitted_sections`.
   `code.external_callers` surfaces non-test external consumers for both public callables and
   scoped `.sql` `table` nodes (active or baseline-deleted) across `defines_table`,
   `queries_table`, `mutates_table`, and `references_table` incoming edges. Baseline lookup
   for unindexed targets uses the same quote-aware SQL identifier keys as graph linking.
   `code.signature_scope` checks callable signatures only.

> - INV-NO-HARDCODED-REVIEW-PROOF-KIND: `acdd-state` execution and machine transitions stay decoupled from hardcoded `Review` proof kinds or review-signal structs, relying on declarative workflow gate definitions.

---

## Task snapshots

Manage Git checkpoints via `acdd snapshot <save|restore|list|clear> ...` or `acdd_state(action: "snapshot", snapshot_action: "save|restore|clear|list", ...)`:

- **`save`**: captures admitted files (task scope when matched to a run task; otherwise all non-`.acdd/**` worktree candidates).
- **`restore`**: reapplies a selected snapshot revision inside that scope.
- **`list`**: lists saved snapshot revisions for a task or standalone label.
- **`clear`**: deletes one revision (`--rev`), refs older than `<N><s|m|h|d|w>` (`--older-than`), a named prefix, or `--all` (alias `--delete`).
- **Task vs. standalone refs**: omitting `--run` resolves to task mode if the target matches an unambiguously resolved active run (cleaned up automatically on `deliver`, run `clear`, or `handoff`). When clearing with `--rev` or `--older-than` without `--run`, it targets standalone refs at `refs/acdd/snapshots/_adhoc/<label>/r<rev>`, which task lifecycle events never delete.
- **Workflow hook**: `save: snapshot` is valid only on leaf task/shard gates.

---

## Scope and candidate tree management

[`WorkspacePathPolicy`](../../crates/acdd-core/src/path_policy.rs) defines four
strictly separated path predicates so candidate tree computation, human spec
authority, and agent writes never conflate:

1. **`is_engine_managed(rel_path)`**: Matches active `Run` `spec_path` /
   `archive_path` files. Human spec edits are reconciled via `acdd sync`.
2. **`is_candidate_included(rel_path)`**: Computes reproducible Git tree OIDs
   (`claim_tree`, `accepted_tree`). Excludes `.git/**`, `.worktrees/**`,
   `is_engine_managed`, configured `state_db` / `code_db` (+ `-wal`, `-shm`,
   `.backup` sidecars), and `.acdd/**` **except** the tracked configuration
   whitelist (`.acdd/workflows/**`, `.acdd/specs/**`, `.acdd/lint/**`, `.acdd/frameworks/**`).
   Tracked assets like `Cargo.lock` and `tests/**/*.jsonl` remain included.
3. **`is_scope_admitted(rel_path, scope)`**: Brace-aware (`{a,b}`) component-wise
   glob/directory match owned solely by `acdd_core::path_policy` against the
   node's initial `scope` + approved `extended_scope`.
4. **`is_agent_writable(rel_path, admitted_scope, protected_paths)`**: Enforces
   `is_candidate_included(rel_path)` AND `!is_scope_admitted(rel_path, protected_paths)`
   AND `is_scope_admitted(rel_path, admitted_scope)`. Out-of-scope edits fail
   closed with `OUT_OF_SCOPE_CHANGES`.

### Scope extension and worktree integration

- **`extend-scope`**: Extends `admitted_scope` for a claimed node with a
  non-empty `--reason`. Protected paths (`.acdd/**`, `protected_paths`) and,
  when the run spec declares `owners`, paths outside those roots fail with
  `OUT_OF_SCOPE_CHANGES`.
  Paths that overlap the `scope` or `extended_scope` of any other non-terminal
  task (pending, ready, in progress, or escalated) fail with
  `TASK_SCOPE_CONFLICT`, even when the tasks use distinct worktrees.
  `ScopeMode::Lazy` auto-admission during `verify` applies this same policy and
  fails closed with the same error code and hint; for `save: none` gates it
  takes `repo.lock` and reloads the run snapshot before checking reservations.
- **Run spec source**: The run worktree spec is the source of truth for an
  active run. `acdd sync` reads the spec from the run worktree; in an
  ACDD-managed run worktree (`run/<run_name>`) it commits an amended spec to the
  run branch after the sync plan commits; live task worktrees stay untouched and
  their next claim fails closed until the task branch is rebased onto the run
  branch. User-owned
  checkouts are never committed to. New task worktrees copy the spec from the run
  worktree. `claim` fails with `ACDD_SPEC_SCHEMA_INVALID` when the spec file in
  the claimed worktree differs from the run `spec_digest`.
- **Worktree integration**: Headless `acdd run` waves land completed task
  branches into the run worktree internally via `rebase-ff`
  (`integrate_task_branch`), protecting `main`/`master` unless `--allow-main`
  is supplied (`MAIN_BRANCH_PROTECTED`) and aborting cleanly on conflicts
  (`GIT_INTEGRATION_CONFLICT`). Manual worktree runs integrate linearly with
  `git rebase <run-branch>` in the task worktree followed by
  `git merge --ff-only <task-branch>` in the run worktree, and terminal verification checks content parity
  by Git `TreeOid` (`verify_tasks_integrated` / `TASK_NOT_INTEGRATED`).

### Linked repository tasks

- **Indexing & read-only dependencies**: `linked_workspaces` in `acdd.yaml` federates code/docs indexing and supports read-only cross-workspace task dependencies (`<ws>/<run>:<task>`). See [linked workspaces configuration](configuration.md#linked-workspaces-linked_workspaces) for path resolution.
- **Write confinement**: active `runs`, `gate_nodes`, and agent write scopes remain strictly confined to the primary workspace repository and its Git worktrees.
- **Ref cleanup locking**: cross-repository `refs/acdd/*` cleanup ([`lock_cleanup_repos`](../../crates/acdd-state/src/git_ops/ref_cleanup.rs)) skips non-Git siblings and runs a lock-free read-only `git for-each-ref --count=1` pre-check on secondary Git repositories. Idle repositories with zero matching `refs/acdd/*` refs skip `repo.lock` unless they are the primary repository or active snapshot write target. Secondary repositories that require locking use bounded retry (`500 ms`) to avoid AB-BA deadlock. Pre-check Git errors fail closed with `EXTERNAL_GIT_DRIFT`. `submit` and `snapshot clear` fail closed with `BACKEND_CONFLICT` when a required secondary lock stays busy. Run `clear` catches the cleanup error, succeeds with `cleanup_pending` set on the tombstone, and retries cleanup on a later run start or archive.

---

## SQLite storage, locks, and backup recovery

[`crates/acdd-state/src/store/`](../../crates/acdd-state/src/store/mod.rs) provides two `StateBackend` implementations (`SqliteStateBackend` for durable runs and `MemoryStateBackend` for in-memory tests) using optimistic CAS counters (`node_version` and `runs.generation`). Read-only queries open SQLite with `SQLITE_OPEN_READ_ONLY` and never create missing database files.

### Primary worktree layout and advisory locks

Regardless of which linked Git worktree invokes `acdd`, ACDD resolves the
primary repository root and common Git dir via
`git rev-parse --path-format=absolute --git-common-dir`:

- **State DB**: `<primary_worktree>/.acdd/state.sqlite` (overridable via `state_db` / `--state-db`)
- **Run trace dir**: `<primary_worktree>/.acdd/run/<run_id>/traces.jsonl` (pruned via `retain_traces`, default `20`)
- **Report artifacts (`save.{readonly,snapshot,commit,handoff}.report`)**: `<primary_worktree>/.acdd/reports/...` (confined strictly under `.acdd/reports/`, gitignored by default)
- **Advisory locks & backup** (inside `<git_common_dir>/acdd/`):
  - `repo.lock`: Serializes Git branch/worktree/ref mutations, run initialization, and `save: none` lazy scope admission during `verify` (cross-repo `refs/acdd/*` cleanup skips `repo.lock` for idle secondary repositories; see [linked repository tasks](#linked-repository-tasks))
  - `backup.lock`: Serializes snapshot backup creation and recovery promotion
  - `traces.lock`: Serializes run trace retention pruning
  - `state.bak.sqlite`: Verified SQLite online-backup snapshot maintained atomically alongside `_sqlite_meta.write_seq` / `last_backup_seq`

### Schema (`v6`: 10 domain tables + `_sqlite_meta`)

[`crates/acdd-state/src/store/sqlite/schema.rs`](../../crates/acdd-state/src/store/sqlite/schema.rs)
defines `_sqlite_meta` (`schema_version = 6`, `write_seq`, `last_backup_seq`; with read-only decode compatibility for `v5` node kinds) plus
10 pure domain tables:

| Table | Purpose |
| --- | --- |
| `runs` | Run identity, `spec_id`, `inputs_json`, `event_json`, `attached_specs_json`, resolved `profile_json`, `spec_digest`, `isolation`, `target_base`, `status`, `generation` |
| `gate_nodes` | Hierarchical nodes (`container`, `gate`), `task_ref`/`parent_id`, status, `node_version`, `claim_revision`, `contract_revision`, trees, scopes, `last_session_id`, `reuse_count`, `last_context_tokens`, `supervisor_interventions` |
| `task_dependencies` | Intra-run and cross-run task dependency DAG edges and satisfaction flags |
| `subtasks` | Subtask status (`pending \| in_progress \| completed \| cancelled`) with mandatory terminal `evidence` CHECK constraint |
| `gate_claims` | Active and historical claim revisions (`active \| passed \| rejected \| superseded \| reopened \| cancelled`) |
| `gate_traces` | Observed command, action, and check verification runs (`running`, `passed`, `failed`, `timed_out`, `check_failed`, `scope_violation`, `aborted`) |
| `gate_artifacts` | Structured `proof`, `findings`, `receipt`, and accepted candidate tree JSON + commit OIDs |
| `blackboard` | Scoped coordination messages (`draft \| notes \| findings \| blockers \| decisions \| deferred`) with `thread_id`, `seq`, `mentions_json`, and resolution status |
| `run_tombstones` | Compact closed-run summaries, `metrics_json`, and cleanup manifests retained across `archive` / `prune` / `clear` |
| `swarm_inputs` | Versioned run `inputs`/`event` and gate-level `swarm` coalescing inputs |

When `.acdd/state.sqlite` is missing or damaged, `SqliteStateBackend` restores from
`<git_common_dir>/acdd/state.bak.sqlite` under `backup.lock`, reconciles
committed archive manifests and tombstones, and verifies SQLite `quick_check`.

---

## Canonical Diagnostic Error Codes (`ErrorCode`)

[`crates/acdd-core/src/errors.rs`](../../crates/acdd-core/src/errors.rs) maps `AcddError` (the sole structured error type across all workspace crates) and its `ErrorCode` variants to stable CLI exit codes:

| Exit Code | Category | Diagnostic Codes |
| --- | --- | --- |
| **`2`** | Usage, Config & Schema | `CONFIG_MIGRATION_REQUIRED`, `ACDD_WORKFLOW_SCHEMA_INVALID`, `ACDD_SPEC_SCHEMA_INVALID`, `COMMAND_UNBOUND`, `COMMAND_TEST_FILTER_UNSUPPORTED`, `COMMAND_TEST_FILTER_PLACEHOLDER_REQUIRED`, `UNKNOWN_GUIDANCE_SLOT`, `GUIDANCE_BUDGET_EXCEEDED`, `RUN_SELECTOR_AMBIGUOUS`, `FEATURE_DISABLED`, `FEATURE_NOT_COMPILED`, `WORKFLOW_RUNNER_REQUIRED`, `DB_WORKSPACE_ROOT_MISMATCH` |
| **`3`** | State, Gate & Scope | `TASK_ALREADY_CLAIMED`, `STALE_CLAIM_REVISION`, `TASK_REVIEW_NOT_INDEPENDENT`, `OUT_OF_SCOPE_CHANGES`, `TASK_SCOPE_CONFLICT`, `TASK_PROOF_UNOBSERVED`, `TASK_CANDIDATE_MISMATCH`, `TASK_NOT_INTEGRATED`, `PRE_TASK_ARTIFACT_STALE`, `DEPENDENT_TASK_COMPLETED`, `DOMAIN_CAPABILITY_UNAVAILABLE`, `MAIN_BRANCH_PROTECTED`, `CLAIM_HELD` |
| **`4`** | Execution, Git & Storage | `GATE_VERIFICATION_FAILED`, `RUNNER_NO_SUBMISSION`, `GIT_INTEGRATION_CONFLICT`, `EXTERNAL_GIT_DRIFT`, `MUTATING_ACTION_UNCERTAIN_OUTCOME`, `BACKEND_CONFLICT` |

Additional validation diagnostics include `LINT_VALID` (single-file lint validation reported by the `code` provider via `DomainProvider::validate_config`), `WORKFLOW_VALID` (pass diagnostic from `acdd validate` for resolved `WorkflowDef` documents), structured `AcddError.diag_code` spec diagnostics (`SPEC_FIELD_UNKNOWN`, `SPEC_ITEM_UNKNOWN`, `ITEM_DEPENDENCY_UNKNOWN` on `ACDD_SPEC_SCHEMA_INVALID`), `CLAIM_HELD` / `MEMORY_EVIDENCE_UNKNOWN` (when newly added/changed citations declared via collection-schema `citation_fields` in any `SpecDocument` collection or `custom_evidence` review contours fail `ClaimGrounder` verification against active-run blackboard `#<id>` / `blackboard#<id>`, active/archived workspace Spec `<SPEC_ID>` / `<SPEC_ID>#<item_ref>`, confined file paths/line spans, candidate-ancestry commits, or `code.claims` symbol/freshness checks in [`claims.rs`](../../crates/acdd-state/src/usecases/verify/claims.rs) and [`memory_evidence.rs`](../../crates/acdd-state/src/usecases/verify/memory_evidence.rs)), and registry-local `FEATURE_REQUIRED_BY_PRESET` text inside `ACDD_WORKFLOW_SCHEMA_INVALID` `message` from `SubsystemRegistry::validate()` ([`subsystems.rs`](../../crates/acdd-core/src/subsystems.rs)), while cross-layer workspace-preset vs. workflow `modules.required` mismatches emit `DOMAIN_CAPABILITY_UNAVAILABLE` ([`validate/mod.rs`](../../crates/acdd-state/src/workflow/validate/mod.rs)). See [configuration](configuration.md#state-storage-and-module-toggles), [CLI reference](cli.md), and [MCP tools](mcp-tools.md) for the exact `StartReq` / `StateInput`, `SyncReq` / `SyncResp`, `DraftReq` / `DraftResp`, `ValidateReq`, and `RoadmapReq` / `RoadmapSpecEntry` field contracts.
