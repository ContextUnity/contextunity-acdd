---
id: AC-011-governance-enforcement-and-review-loop-integrity
title: "Governance enforcement: bounded budget overrides, cumulative review-loop limits, reserved task scopes, and run-scoped spec SSOT"
doc_type: contract
status: completed
depends_on: []
guidance:
  hitl: pro
owners:
  - crates/acdd-state/src/usecases/submit/
  - crates/acdd-state/src/usecases/commands/
  - crates/acdd-state/src/machine/
  - crates/acdd-state/src/context/
  - crates/acdd-state/src/git_ops/
  - crates/acdd-state/src/workflow/embedded/
  - crates/acdd-state/tests/state_integration/
  - src/cli/
  - tests/acdd/
  - docs/adr/0003-unified-profile-graph-and-state-machine.md
  - docs/reference/
  - skills/acdd/
  - website/
  - ROADMAP.md
  - CHANGELOG.md
  - docs/milestones/AC-011-governance-enforcement-and-review-loop-integrity.md
invariants:
  - 'INV-BOUNDED-BUDGET-AUTHORITY: A task submit exceeds blueprint max_net_loc only under a numeric approval whose approved value covers the measured net LOC; the latest approval per task governs, free-text overrides never lift the budget, and an implementer never approves its own task. Approvals above 2x the blueprint max_net_loc remain a procedural operator decision: the coordinator presents a critical assessment and recommendation, and the operator decides.'
  - 'INV-CUMULATIVE-REVIEW-LOOP: Every task tracks cumulative build/review rejection cycles across reopen, sync, and rearchitect; reopen never resets that count, and a task that reaches its cycle limit stays escalated until an operator decision releases, splits, or descopes it.'
  - 'INV-RESERVED-TASK-SCOPES: extend_scope rejects any path declared in the scope or extended_scope of another non-terminal task in the run (pending, ready, or in progress), regardless of worktree isolation, and admits extensions only inside the spec owners roots.'
  - 'INV-RUN-SCOPED-SPEC-SSOT: The run worktree spec is the single source of truth for an active run: task worktrees receive the spec from the run worktree, sync commits the amended spec to the run branch, and claim fails closed when the spec in the claimed worktree does not match the run spec digest.'
acceptance_criteria:
  - 'AC-01: GIVEN a task whose measured net LOC exceeds its blueprint max_net_loc, WHEN submit runs with (a) a plain-text BUDGET_OVERRIDE line, (b) a newer numeric approval below the measured value while an older one covers it, (c) a numeric approval authored by the claiming worker, and (d) a non-self numeric approval covering the measured value, THEN (a)-(c) fail closed with actionable errors naming the measured value and the required approval form, and (d) passes.'
  - 'AC-02: GIVEN a task with rejected build/review cycles, WHEN the coordinator reopens build, syncs, or routes through rearchitect, THEN the cumulative cycle count persists, ClaimResp and acdd status report it, and the task escalates at the configured limit until an operator release, split, or descope.'
  - 'AC-03: GIVEN a run with a claimed task and a pending task whose scope lists a path, WHEN the claimed task extends scope to that path (with distinct worktrees) or to a path outside the spec owners roots, THEN extend_scope fails closed with TASK_SCOPE_CONFLICT or OUT_OF_SCOPE_CHANGES; extensions inside unreserved owners roots succeed.'
  - 'AC-04: GIVEN a run whose spec was amended in the run worktree and synced while the primary checkout holds a different uncommitted copy, WHEN a new task worktree is claimed, THEN it receives the run worktree spec, the run branch contains the amended spec commit, and claiming a worktree whose spec differs from the run spec digest fails closed.'
  - 'AC-05: GIVEN the completed milestone, WHEN acdd validate, acdd docs check, acdd lint --categories all, ./website/build.sh --check, and workspace tests run, THEN they pass, and docs/reference, ADR 0003, embedded code workflow guidance, skills/acdd, website, ROADMAP.md, and CHANGELOG.md describe the enforced behavior instead of procedural workarounds.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
---

# AC-011: Governance enforcement and review-loop integrity

## Goal & Non-goals

**Goal.** Make the engine enforce the governance limits that the `UX-005` run showed to be text-only, so agents can no longer grow a task without bound through budget overrides, reopen loops, scope grabs, or diverging spec copies. Each fix replaces a procedural rule currently carried in workflow guidance; once enforced, that guidance shrinks back to a pointer.

**Non-goals.**
- Changing the workflow gate graph (`build -> review -> deliver`, `rearchitect`) beyond adding escalation outcomes.
- New MCP tools or CLI commands beyond what operator authority requires (see open questions).
- Reworking the `UX-005` code; that milestone restarts after this one lands.

## Evidence (UX-005 run, 2026-12-01..02)

| Defect | Location | Observed effect |
|---|---|---|
| Plain-text `BUDGET_OVERRIDE:` lifts the budget without a ceiling; old overrides stay valid; `author` is free text | `crates/acdd-state/src/usecases/submit/budget.rs` (`is_explicit_budget_override`, `has_container_budget_decision`), `src/cli/dispatch_state.rs` (`--author`) | 7 incremental coordinator overrides; budgets grew 260 -> 2,280, 240 -> 815, 260 -> 1,330 net LOC |
| `reopen` resets `attempt` to `0` | `crates/acdd-state/src/machine/reopen.rs` | `build` at `Attempt 0/3` with `Rev 16-17`; `max_attempts` never fired |
| `extend_scope` overlap check covers only claimed tasks and is skipped across distinct worktrees | `crates/acdd-state/src/machine/schedule.rs` (`check_task_scope_overlap`) | Wave 0/1 tasks wrote into Wave 2/3 task scopes (`src/cli/*`, `src/engine/reader.rs`) |
| Task worktrees copy the spec from the primary checkout; specs are never committed during a run | `crates/acdd-state/src/git_ops/worktree.rs` (`create_task_worktree`), `usecases/commands/claim.rs` | Three divergent spec copies; the active builder worked against a superseded contract |

Lint-side defects from the same run live in [LN-001](LN-001-canonical-owner-lint-rules.md) (`v0.8.2`) and [LN-002](../LN-002-design-depth-lints-and-seam-deferral.md) (next).

## Tasks in this milestone

### task: budget-and-review-loop-authority

```yaml
task_ref: budget-and-review-loop-authority
target: "Enforce numeric, latest-wins, non-self, operator-gated budget approvals and a cumulative build/review cycle limit that survives reopen, sync, and rearchitect"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-state/src/usecases/submit/
  - crates/acdd-state/src/usecases/commands/task_ops.rs
  - crates/acdd-state/src/machine/reopen.rs
  - crates/acdd-state/src/machine/submit.rs
  - crates/acdd-state/tests/state_integration/usecases_e2e.rs
  - src/cli/dispatch_state.rs
  - docs/reference/tasks.md
  - docs/reference/cli.md
  - docs/adr/0003-unified-profile-graph-and-state-machine.md
status: completed
subtasks:
  - subtask_ref: numeric-budget-authority
    title: "Accept only numeric budget approvals, apply the latest per task, and reject self-approval"
  - subtask_ref: cumulative-cycle-limit
    title: "Track cumulative rejection cycles per task across reopen/sync/rearchitect, surface them in ClaimResp and status, and escalate at a workflow-configurable limit (default 3)"
```

- **Wave**: `0` | **Budget**: `~250` net prod LOC.
- **Seam proof (`AC-01`, `AC-02`)**: extend the existing budget matrix in `usecases_e2e.rs` with the four approval rows and a reopen/sync/rearchitect cycle row.

### task: reserved-scopes-and-run-spec-ssot

```yaml
task_ref: reserved-scopes-and-run-spec-ssot
target: "Reserve every non-terminal task's declared scope against extend_scope regardless of worktree, confine extensions to spec owners roots, and make the run worktree spec the single source for task worktrees with commit-on-sync and claim digest checks"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-state/src/machine/schedule.rs
  - crates/acdd-state/src/machine/scope.rs
  - crates/acdd-state/src/git_ops/worktree.rs
  - crates/acdd-state/src/usecases/commands/claim.rs
  - crates/acdd-state/src/usecases/commands/run_ops.rs
  - crates/acdd-state/tests/state_integration/
  - tests/acdd/
  - docs/reference/tasks.md
status: completed
subtasks:
  - subtask_ref: reserved-task-scopes
    title: "Reject extend_scope overlaps with any non-terminal task's scope and paths outside spec owners roots"
  - subtask_ref: run-spec-ssot
    title: "Copy the spec from the run worktree into task worktrees, commit synced spec amendments to the run branch, and fail claim on spec digest mismatch"
```

- **Wave**: `0` (scopes disjoint from `budget-and-review-loop-authority` except `docs/reference/tasks.md`, which moves to the docs task if both run concurrently) | **Budget**: `~250` net prod LOC.
- **Seam proof (`AC-03`, `AC-04`)**: state-integration matrix rows for pending/claimed/distinct-worktree overlap and owners confinement; one Git-backed `tests/acdd/` scenario for spec copy, commit-on-sync, and digest mismatch.

### task: governance-docs-and-guidance-reconciliation

```yaml
task_ref: governance-docs-and-guidance-reconciliation
target: "Replace procedural workaround guidance in the embedded code workflow, repository override, and skills with references to the enforced behavior, and reconcile reference docs, ADR 0003, website, ROADMAP.md, and CHANGELOG.md"
contract_revision: 1
depends_on:
  - budget-and-review-loop-authority
  - reserved-scopes-and-run-spec-ssot
tags:
  - default
  - docs
scope:
  - crates/acdd-state/src/workflow/embedded/code.yaml
  - .acdd/workflows/default.yaml
  - skills/
  - docs/reference/
  - website/
  - ROADMAP.md
  - CHANGELOG.md
status: completed
subtasks:
  - subtask_ref: guidance-shrink
    title: "Shrink role/gate guidance workarounds to pointers at the enforced engine behavior"
  - subtask_ref: docs-sync
    title: "Reconcile reference docs, ADR 0003, website, ROADMAP.md, and CHANGELOG.md; verify validate, docs check, and website build"
```

- **Wave**: `1` | **Budget**: `~150` doc lines.

## Operator decisions

- Budget approvals above `2x` stay procedural: the coordinator presents a critical assessment and recommendation, and the operator decides. Authenticated operator approval is out of scope.
- The cumulative rejection-cycle limit defaults to `3` and is configurable per workflow.
- Reviewer model-family diversity is not required.
- Ships in `v0.8.2` as critical engine fixes; review signals and the blueprint behavior contract move to [AC-012](../AC-012-review-signals-and-blueprint-behavior-contract.md).

## Negative boundaries

- No new third-party Cargo dependencies.
- No new MCP tools or CLI commands; reuse existing `acdd_state` / `acdd_submit` / blackboard actions.
- No SQLite schema migration when the cycle count is derivable from existing claim and rejection records; escalate before adding one.
