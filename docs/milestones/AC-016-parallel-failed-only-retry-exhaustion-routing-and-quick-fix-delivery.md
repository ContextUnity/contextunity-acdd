---
id: AC-016-parallel-failed-only-retry-exhaustion-routing-and-quick-fix-delivery
title: "Declarative exhaustion routing, bounded quick-fix delivery, universal reconcile gate, and automatic commit subjects"
spec: contract
status: planned
depends_on: []
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/subsystems.rs
  - crates/acdd-core/src/ports/mod.rs
  - crates/acdd-state/src/workflow/schema/
  - crates/acdd-state/src/workflow/validate/
  - crates/acdd-state/src/workflow/embedded/
  - crates/acdd-state/src/types/
  - crates/acdd-state/src/harness.rs
  - crates/acdd-state/src/machine/
  - crates/acdd-state/src/usecases/
  - crates/acdd-state/tests/
  - src/state_bridge/code_domain/
  - .acdd/workflows/
  - AGENTS.md
  - docs/adr/0002-workspace-confinement-and-path-policy.md
  - docs/reference/workflows.md
  - skills/acdd/references/
  - tests/acdd/
  - tests/mcp/harness_contract.rs
  - ROADMAP.md
  - docs/milestones/AC-016-parallel-failed-only-retry-exhaustion-routing-and-quick-fix-delivery.md
invariants:
  - 'INV-DECLARATIVE-EXHAUSTION-ROUTING: When a gate declaring `on_exhausted: <target>` reaches `gate.max_attempts` while the task remains below `limits.max_review_cycles` (`INV-CUMULATIVE-REVIEW-LOOP`) and `<target>` has remaining attempts, the state machine routes to `<target>` with `reset_context: true`, treats `on_exhausted`-only targets as recovery siblings in linear progression, and resets the exhausted gate''s `attempt` and `cycle_count` counters (including parallel parent `cycle_count` and child counters) to `0` instead of freezing in `NodeStatus::Escalated`.'
  - 'INV-ZERO-HARDCODE-QUICK-FIX-DELIVERY: `need:` accepts declarative `any_of` selector groups (`deliver.need: [{ any_of: [review, quick_fix] }]`, without requiring stale `build` `TreeOid` equality after `quick_fix`), `quick_fix` sits as a recovery sibling between `review` and `deliver` (`independent_from: [build, quick_fix]` on `deliver`), and `code.diff_bounds` enforces YAML-configured `against_gate`, `max_changed_lines`, and `allow_new_files` constraints inside `CodeDomainProvider` with zero hardcoded gate names or line limits in `acdd-state` (`INV-STATE-PURE-MACHINE`).'
  - 'INV-UNIVERSAL-CODE-RECONCILE-GATE: Embedded `crates/acdd-state/src/workflow/embedded/code.yaml` defines `limits.max_review_cycles: 5` (making `on_exhausted: rearchitect` reachable after `max_attempts: 3`) and a universal, language-agnostic `reconcile` gate (`tasks -> reconcile -> run_tests -> integration_review -> handoff`, patched to `null` in `hotfix.yaml`) with `protected_paths: [".acdd/workflows/**", ".acdd/lint/**"]` and `allow_protected_paths: [".acdd/lint/**"]` (blocking `ScopeMode::Lazy` auto-admission, runtime `extend_scope`, `task.extended_scope`, unscoped gates, and broad wildcard globs such as `**`, while honoring declarative gate `allow_protected_paths` and explicit non-wildcard static spec-authored `task.scope` narrowed to the protected subtree per amended ADR 0002 §2.4), requiring anti-bloat `proofs.reconcile` dispositions (`already_covered | extended_existing_rule | added_structural_rule | not_statically_expressible`) and documentation reconciliation before `run_tests`.'
  - 'INV-MEANINGFUL-AUTO-COMMIT-MESSAGES: Automatic `save: commit` and `save: handoff` submissions (when `SubmitReq.summary` is omitted or mechanical `acdd run` executes) synthesize distinct single-line conventional commit subjects (`<= 80` chars, moving overflow details to the commit body) from task `task_ref` + `SpecDocument` task `target` (or `--goal` text), gate `custom_evidence.summary` (`reconcile`, etc.), or gate scope—never repeating the bare milestone title across every task commit and never emitting raw `"automated mechanical gate pass for ..."` or `"GOAL-goal-..."` subjects.'
acceptance_criteria:
  - 'AC-2: GIVEN a review gate declaring `max_attempts: 3` and `on_exhausted: rearchitect` under a task with `limits.max_review_cycles: 5`, WHEN the 3rd rejection occurs on that gate, THEN the machine transitions to `rearchitect` (`Ready`, `reset_context: true`) and resets the review gate''s `attempt` and `cycle_count` counters to `0`, escalating to `NodeStatus::Escalated` only when `rearchitect` exhausts its `max_attempts` or task `review_cycles` reaches `limits.max_review_cycles`.'
  - 'AC-3: GIVEN `proofs.review.rejection_kinds` declaring `minor_defect`, `quick_fix` placed after `review` and before `deliver` with `code.diff_bounds` (`against_gate`, `max_changed_lines`, `allow_new_files: false`), and `deliver` configured with `independent_from: [build, quick_fix]`, `need: [{ any_of: [review, quick_fix] }]`, and `context: [code.review_signals]`, WHEN a reviewer rejects with `minor_defect -> quick_fix`, THEN `quick_fix` is skipped/cancelled on normal `review -> deliver` passes, accepts bounded `T1 -> T2` edits and delivers `T2` without `TASK_CANDIDATE_MISMATCH` against `build`''s `T1`, and fails verification closed on out-of-bounds line counts or new files.'
  - 'AC-4: GIVEN embedded `code.yaml` declaring `protected_paths: [".acdd/workflows/**", ".acdd/lint/**"]` and the universal `reconcile` gate (`tasks -> reconcile -> run_tests`, `allow_protected_paths: [".acdd/lint/**"]`, universal `scope:` tokens without repo-specific `ROADMAP.md`/`website/**`, `save: commit`, `proof: reconcile`), `.acdd/workflows/default.yaml` patching repo-specific `reconcile` scope/command overrides, `.acdd/workflows/hotfix.yaml` patching `reconcile: null`, and updated documentation & reference examples (`docs/reference/workflows.md`, `skills/acdd/references/workflow-reference.md`, `skills/acdd/references/acdd_workflow.yaml.example` / `docs/reference/acdd_workflow.yaml.example`, `skills/acdd/references/acdd-workflow-examples/hotfix.yaml`), WHEN tasks complete in a milestone run, THEN `reconcile` runs before `run_tests` (without breaking `polish -> run_tests` loop-backs), ordinary task builds cannot lazy-admit or `extend_scope` into `.acdd/lint/**`, all new gate fields (`on_exhausted`, `need.any_of`, `allow_protected_paths`, `code.diff_bounds`, `reconcile`) are documented with parse-valid examples, and `acdd validate` + `acdd docs check` pass.'
  - 'AC-5: GIVEN automated or subagent `save: commit` submissions without `--summary` (including `acdd run` mechanical commits, milestone `task:<task_ref>:deliver`, ephemeral `--goal` `goal.deliver`, `reconcile`, and `polish`), WHEN commits are created, THEN each task commit gets a distinct conventional subject derived from `<task_ref>` + task `target` (never repeating the milestone frontmatter `title:` across tasks, never `"automated mechanical gate pass for ..."`, and never `"acdd(goal.deliver): accept gate"` when `--goal` target text exists), root gates derive conventional `chore(<gate_id>): ...` subjects from `custom_evidence.summary` or gate context, and multi-sentence summaries wrap cleanly into subject + body.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# AC-016: Parallel failed-only retry, declarative exhaustion routing, and bounded quick-fix delivery

## Context and architectural motivation

Live multi-milestone execution exposed three structural inefficiencies in the task review loop:

1. **Redundant `arch_review` re-runs vs sequential latency**: Running `impl_review` and `arch_review` sequentially (`build -> impl_review -> arch_review`) doubles single-round review latency (`T_impl + T_arch`) and risks spending implementation review cycles on structurally flawed code, whereas the existing `mode: parallel` barrier resets **every** child (including an already-`Completed` `arch_review`) whenever a sibling rejects (`ResetMode::Exit` in `crates/acdd-state/src/machine/submit/parallel/barrier.rs`) and demands exact `TreeOid` equality across all children at `deliver` (`check_need_predecessors` in `crates/acdd-state/src/machine/submit/mod.rs`).
2. **Dead-end escalation on `max_attempts`**: In `crates/acdd-state/src/machine/submit/reject.rs`, reaching `new_attempt >= gate.max_attempts` unconditionally sets `NodeStatus::Escalated` instead of allowing declarative fallback routing (`on_exhausted: rearchitect`) while cumulative task cycles remain within `limits.max_review_cycles`.
3. **Full review-cycle tax on trivial nits**: A 5-line fix (`pub(crate)` visibility, missing matrix row, doc/comment fix) currently forces a full `build -> review -> deliver` round-trip because `need:` lacks a pure `any_of` `TreeOid` combinator and `CodeDomainProvider` lacks a parameterized `code.diff_bounds` check to bound a fast-track `quick_fix -> deliver` gate without hardcoding rules in `acdd-state`.
4. **Out-of-band post-task lint-rule and documentation reconciliation**: Converting new milestone `INV-*` invariants and recurring review `findings` into deterministic `.acdd/lint/` rules—and reconciling docs before `run_tests`—either risked task-builder rule tampering/merge conflicts during `tasks.build`, invalidated `TreeOid`s if placed in `handoff`, or lived only as manual prose in `AGENTS.md`. Putting a universal `reconcile` gate directly into embedded `crates/acdd-state/src/workflow/embedded/code.yaml` (`tasks -> reconcile -> run_tests -> integration_review -> handoff`, patched to `null` in `hotfix.yaml`) gives every `inherit: code` repository automatic post-task guardrail + doc reconciliation while `.acdd/workflows/default.yaml` patches only `contextunity-acdd`-specific paths/commands (`ROADMAP.md`, `website/**`).
5. **Identical / placeholder automatic commit messages (`post_save.rs` & `run.rs`)**: When `acdd submit` runs without `--summary` or via automated `acdd run`, `format_gate_commit_message` (`crates/acdd-state/src/usecases/submit/post_save.rs:85`) currently falls back to `spec_title`—stamping the exact same milestone title across all N `task:<task_ref>:deliver` commits—while `run.rs:689` hardcodes `"automated mechanical gate pass for {cursor}"` and ephemeral `--goal` runs drop the goal text into `"acdd(goal.deliver): accept gate"`.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../adr/0001-crate-dag-and-layer-boundaries.md) | `acdd-state` stays free of `acdd-index` and host git/code diff inspection (`INV-STATE-NO-INDEX`); Git `TreeOid` line/new-file diff checks live in `src/state_bridge/code_domain/`. |
| [ADR 0002](../adr/0002-workspace-confinement-and-path-policy.md) | `protected_paths` hard-blocks `auto:lazy_scope`, `extend_scope`, `task.extended_scope`, unscoped gates, and broad wildcard globs (`**`); amended §2.4 explicitly documents declarative gate `allow_protected_paths` and narrowed non-wildcard static spec `task.scope` authorization. |
| [ADR 0003](../adr/0003-unified-profile-graph-and-state-machine.md) | `crates/acdd-state/src/machine/` remains a pure functional transition planner (`INV-STATE-PURE-MACHINE`), and task-level cumulative rejections still enforce `limits.max_review_cycles` (`INV-CUMULATIVE-REVIEW-LOOP`). |
| [ADR 0005](../adr/0005-content-addressed-git-snapshots-and-integration.md) | `deliver` (`save: { commit: { immutable: true } }`) commits only a verified `TreeOid` bound to a completed predecessor gate satisfying `need:`. |

## Tasks

### task: machine-retry-exhaustion-need-any-and-commits

```yaml
task_ref: machine-retry-exhaustion-need-any-and-commits
target: "Add gate `on_exhausted` routing (including linear recovery-sibling classification and closed `ExhaustionMode`), `need:` `any_of` selector groups, `allow_protected_paths`, and task/gate-specific automatic conventional commit message synthesis in `acdd-state` (deferring parallel `retry: failed_only` to the upcoming Workflow Bus milestone)"
contract_revision: 2
depends_on: []
tags:
  - default
scope:
  - crates/acdd-state/src/workflow/schema/
  - crates/acdd-state/src/workflow/validate/
  - crates/acdd-state/src/types/
  - crates/acdd-state/src/harness.rs
  - crates/acdd-state/src/machine/
  - crates/acdd-state/src/usecases/
  - crates/acdd-state/tests/
invariants:
  - 'INV-DECLARATIVE-EXHAUSTION-ROUTING: When a gate declaring `on_exhausted: <target>` reaches `gate.max_attempts` while the task remains below `limits.max_review_cycles` (`INV-CUMULATIVE-REVIEW-LOOP`) and `<target>` has remaining attempts, the state machine routes to `<target>` with `reset_context: true`, classifies `on_exhausted` targets as recovery siblings in `tree/linear.rs`, and resets the exhausted gate''s `attempt` and `cycle_count` counters (including parallel parent `cycle_count` and child counters) to `0` instead of freezing in `NodeStatus::Escalated`.'
  - 'INV-UNIVERSAL-CODE-RECONCILE-GATE: `protected_paths` hard-blocks `ScopeMode::Lazy` auto-admission (`auto:lazy_scope`), runtime `extend_scope`, `task.extended_scope`, unscoped gates, and broad wildcard globs (`**`), unless exempted by declarative gate `allow_protected_paths` (subset of non-empty gate `scope:`) or explicit non-wildcard static spec-authored `task.scope` narrowed to the protected subtree.'
  - 'INV-MEANINGFUL-AUTO-COMMIT-MESSAGES: Automatic `save: commit` / `save: handoff` submissions synthesize distinct single-line conventional commit subjects (`<= 80` chars + body overflow) from task `task_ref` + `SpecDocument` task `target` (or `--goal` text) or gate `custom_evidence.summary`, never repeating the bare milestone title across task commits or emitting `"automated mechanical gate pass for ..."`.'
acceptance_criteria:
  - 'AC-2: GIVEN a gate with `max_attempts: 3`, `on_exhausted: rearchitect`, and task `limits.max_review_cycles: 5`, WHEN its 3rd rejection is submitted, THEN `rearchitect` becomes `Ready` with `reset_context: true` (and cancels cleanly on terminal task pass), `need: [{ any_of: [review, quick_fix] }]` succeeds iff at least one `Completed` member matches the live `TreeOid`, and `allow_protected_paths` permits writes only on declaring gates (or narrowed non-wildcard static spec `task.scope`) while blocking `auto:lazy_scope`, `extend_scope`, `extended_scope`, and wildcards.'
  - 'AC-5: GIVEN automated or subagent `save: commit` submissions without `--summary` (including `acdd run`, milestone `task:<task_ref>:deliver`, ephemeral `--goal` `goal.deliver`, `reconcile`, and `polish`), WHEN commits are persisted in `post_save.rs`/`commit_message.rs`, THEN each task delivery gets a distinct conventional subject (`feat(<task_ref>): <concise target>` or `--goal` subject), root gates use `chore(<gate_id>): <evidence_or_gate_summary>`, and multi-line/long summaries split cleanly into subject + body.'
status: planned
subtasks:
  - subtask_ref: workflow-schema-retry-exhaustion-need-and-protected
    title: "Extend GateDef and MachineGateDef with on_exhausted target validation, NeedRequirement (gate selector | any_of), and allow_protected_paths"
  - subtask_ref: machine-barrier-exhaustion-linear-recovery-and-scope
    title: "Extend exhaustion.rs, reject.rs, parallel/barrier.rs (on_exhausted only, preserving default retry: all barrier), tree/linear.rs, submit/need.rs, machine/scope.rs, and machine/verify.rs"
  - subtask_ref: auto-commit-message-synthesis-and-seam-matrix
    title: "Extract commit_message.rs for format_gate_commit_message and fix run.rs mechanical summary placeholder, and add table-driven machine + commit-message seam tests"
```

- **Wave**: `0` | **Budget**: `~480` net production LOC (ceiling `500`).
- **Reference pattern**: `evaluate_reject` in `crates/acdd-state/src/machine/submit/reject.rs`, `sibling_targets_candidate` in `crates/acdd-state/src/machine/tree/linear.rs`, `detect_scope_violations` in `crates/acdd-state/src/machine/verify.rs`, and `format_gate_commit_message` in `crates/acdd-state/src/usecases/submit/commit_message.rs`.
- **Edge cases**: `on_exhausted`-only recovery target in linear container -> `sibling_targets_candidate` recognizes it as a recovery sibling and cancels it when `deliver` completes, and `on_exhausted` resets both `attempt` and `cycle_count` to `0` (including parallel parent/children) while leaving `ClaimOutcome::Cancelled` claims excluded from recovery target `max_attempts` and preserving non-exhausted mechanical `fail:` routing; `need: [{ any_of: [...] }]` succeeds iff at least one completed member matches the live `TreeOid`; `ScopeMode::Lazy` admits `allow_protected_paths` and narrowed non-wildcard static `task.scope` while hard-blocking `auto:lazy_scope`, `extend_scope`, `task.extended_scope`, unscoped gates, and wildcards; `deliver` in multi-task milestone submitted without `--summary` -> each task gets `feat(<task_ref>): <task target>`; `acdd run` mechanical `save: commit` gate -> no `"automated mechanical gate pass for ..."` subject; ephemeral `acdd start --goal "Fix X"` -> commits with `"Fix X"`; `req.summary` of 250 chars / multiple lines -> line 1 capped cleanly at sentence/word boundary (`<= 80` chars) with full text preserved in commit body.

### task: diff-bounds-quick-fix-and-code-reconcile

```yaml
task_ref: diff-bounds-quick-fix-and-code-reconcile
target: "Implement parameterized `code.diff_bounds` in CodeDomainProvider and wire `minor_defect -> quick_fix -> deliver` + `on_exhausted: rearchitect` + universal `reconcile` gate (`tasks -> reconcile -> run_tests`) into embedded `base.yaml`/`code.yaml`, with repo-specific overrides in `.acdd/workflows/default.yaml` and `reconcile: null` in `hotfix.yaml`"
contract_revision: 1
depends_on:
  - machine-retry-exhaustion-need-any-and-commits
tags:
  - default
scope:
  - crates/acdd-core/src/subsystems.rs
  - crates/acdd-core/src/ports/mod.rs
  - crates/acdd-state/src/usecases/verify/mod.rs
  - crates/acdd-state/src/usecases/submit/freshness.rs
  - src/state_bridge/code_domain/
  - crates/acdd-state/src/workflow/embedded/
  - crates/acdd-state/tests/
  - .acdd/workflows/
  - AGENTS.md
  - docs/adr/0002-workspace-confinement-and-path-policy.md
  - docs/reference/workflows.md
  - skills/acdd/references/
  - tests/acdd/
  - tests/mcp/harness_contract.rs
invariants:
  - 'INV-ZERO-HARDCODE-QUICK-FIX-DELIVERY: `quick_fix` sits after `review` and before `deliver` as a recovery sibling, `deliver` declares `independent_from: [build, quick_fix]` and `need: [{ any_of: [review, quick_fix] }]` + `context: [code.review_signals]`, and `code.diff_bounds` reads `against_gate`, `max_changed_lines`, and `allow_new_files` strictly from YAML `with:` parameters.'
  - 'INV-UNIVERSAL-CODE-RECONCILE-GATE: Embedded `code.yaml` defines `limits.max_review_cycles: 5` (making `on_exhausted: rearchitect` reachable after `max_attempts: 3`), universal `protected_paths: [".acdd/workflows/**", ".acdd/lint/**"]`, and the universal `reconcile` gate (`tasks -> reconcile -> run_tests`, `allow_protected_paths: [".acdd/lint/**"]`, universal `scope:` tokens without repo-specific `ROADMAP.md`/`website/**`, `proofs.reconcile` dispositions, `save: commit`, zero `need: [reconcile]` on `run_tests` so `polish -> run_tests` loop-backs never hit `TASK_CANDIDATE_MISMATCH`), `.acdd/workflows/default.yaml` keeps sequential `impl_review -> arch_review` with `on_exhausted: rearchitect` + `minor_defect -> quick_fix` + repo-specific `ROADMAP.md`/`website/**` patches, `.acdd/workflows/hotfix.yaml` patches `reconcile: null`, and ADR 0002 §2.4 documents the reconciled `allow_protected_paths` and narrowed non-wildcard static `task.scope` policy.'
acceptance_criteria:
  - 'AC-3: GIVEN `base.yaml`, `code.yaml`, and `.acdd/workflows/default.yaml` declaring `minor_defect` in `proofs.review.rejection_kinds`, `quick_fix` (`after: review`, before `deliver`) with `code.diff_bounds` (`against_gate: review`, `max_changed_lines: 25`, `allow_new_files: false`), `deliver` with `independent_from: [build, quick_fix]`, `need: [{ any_of: [review, quick_fix] }]`, and `context: [code.review_signals]`, and `on_exhausted: rearchitect` on `review`/`impl_review`, WHEN a minor finding routes through `quick_fix`, THEN `quick_fix` cancels on normal `review -> deliver` passes, delivers `T2` directly on bounded edits without conflicting with `build`''s `T1`, and fails `code.diff_bounds` closed on >25 changed lines or new files.'
  - 'AC-4: GIVEN embedded `code.yaml` declaring universal `reconcile` (`tasks -> reconcile -> run_tests`, `allow_protected_paths: [".acdd/lint/**"]`, universal `scope:` tokens), `.acdd/workflows/default.yaml` patching `ROADMAP.md` + `website/**` + `reconcile_check`, and `.acdd/workflows/hotfix.yaml` patching `reconcile: null`, WHEN all tasks complete in any `inherit: code` milestone run, THEN `reconcile` runs ahead of `run_tests`, `polish -> run_tests` loop-backs remain mismatch-free, `embedded_code_profile_shape_and_dispatch_plan` and all `code`-profile integration tests pass, `AGENTS.md`, `docs/reference/workflows.md`, `skills/acdd/references/workflow-reference.md`, `skills/acdd/references/acdd_workflow.yaml.example`, and `skills/acdd/references/acdd-workflow-examples/hotfix.yaml` document all new gate fields (`on_exhausted`, `need.any_of`, `allow_protected_paths`, `code.diff_bounds`, `reconcile`) with parse-valid examples, and `acdd validate` + `acdd docs check` pass.'
status: planned
subtasks:
  - subtask_ref: code-domain-diff-bounds-check
    title: "Add parameterized `code.diff_bounds` (`against_gate` / baseline tree, `max_changed_lines`, `allow_new_files`) to CodeDomainProvider reusing budget_facts Git tree diffing"
  - subtask_ref: universal-code-yaml-reconcile-and-quick-fix-wiring
    title: "Wire `minor_defect`, `quick_fix`, `on_exhausted: rearchitect`, `deliver` (`any_of` + `code.review_signals`), `protected_paths`, and universal `reconcile` into `base.yaml`/`code.yaml`, patch `.acdd/workflows/default.yaml` + `hotfix.yaml`, and update `embedded_and_schema.rs`, `AGENTS.md`, `docs/reference/workflows.md`, `skills/acdd/references/workflow-reference.md`, `skills/acdd/references/acdd_workflow.yaml.example`, and `skills/acdd/references/acdd-workflow-examples/hotfix.yaml`"
  - subtask_ref: quick-fix-diff-bounds-and-reconcile-e2e-tests
    title: "Add end-to-end workflow tests in `tests/acdd/` proving `minor_defect -> quick_fix -> deliver` (`T1 -> T2` without `build` mismatch), over-budget/new-file fail-closed rejection, `protected_paths` blocking on task builds vs `reconcile` `.acdd/lint/**` admission, `tasks -> reconcile -> run_tests -> polish -> run_tests` DAG transitions, and `hotfix.yaml` skipping `reconcile`"
```

- **Wave**: `1` | **Budget**: `~470` net production LOC (including embedded YAML + workflow docs/examples; ceiling `500`).
- **Reference pattern**: `CodeDomainProvider::run_check` in `src/state_bridge/code_domain/mod.rs`, `budget_facts_with` in `src/state_bridge/code_domain/budget_facts.rs`, `provide_review_signals` in `src/state_bridge/code_domain/review_signals.rs`, and `embedded_code_profile_shape_and_dispatch_plan` in `crates/acdd-state/tests/state_integration/profile/embedded_and_schema.rs`.
- **Edge cases**: normal `build (T1) -> review (T1) -> deliver (T1)` -> `quick_fix` (`Pending`) auto-cancels as a recovery sibling when `deliver` completes; `review (T1) -> quick_fix (T2) -> deliver (T2)` -> `deliver` (`need: [{ any_of: [review, quick_fix] }]`) accepts `T2` without `build` (`T1`) mismatch while enforcing `independent_from: [build, quick_fix]`; `reconcile` submitting zero file edits -> `save: commit` no-ops cleanly preserving `TreeOid`; `run_tests` failing after `reconcile` and routing `polish (T_polish) -> run_tests` -> `run_tests` has no `need: [reconcile]` pin so `T_polish` verifies cleanly; `code.yaml` `reconcile.scope` omits `ROADMAP.md` and `website/**` (preserving universal `code` profile purity per `embedded_and_schema.rs:436-440`) while `default.yaml` appends them; every `embedded/code.yaml` guidance entry stays `<= 1000` serialized bytes.
