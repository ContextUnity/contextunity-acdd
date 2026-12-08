---
id: AC-012-review-signals-and-blueprint-behavior-contract
title: Review signals in tasks.review context and an enforced blueprint behavior contract (consumers, edge cases, reference patterns, spec audit)
doc_type: contract
status: completed
depends_on:
- AC-011-governance-enforcement-and-review-loop-integrity
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/ports.rs
- crates/acdd-state/src/context/
- crates/acdd-state/src/git_ops/
- crates/acdd-state/src/usecases/queries.rs
- crates/acdd-state/src/workflow/embedded/base.yaml
- crates/acdd-state/src/workflow/embedded/code.yaml
- crates/acdd-state/src/workflow/embedded/documentation.yaml
- crates/acdd-state/src/workflow/inherit.rs
- crates/acdd-state/src/workflow/schema/
- crates/acdd-state/src/workflow/validate/
- crates/acdd-state/src/machine/
- crates/acdd-state/src/harness.rs
- crates/acdd-state/src/types/
- crates/acdd-state/src/usecases/submit/
- crates/acdd-state/src/usecases/tests.rs
- crates/acdd-state/src/runner/waves.rs
- crates/acdd-state/tests/state_integration/
- src/state_bridge/code_domain/
- src/state_bridge/docs_domain/
- src/cli/
- src/engine/guide.rs
- src/mcp/tools/
- tests/acdd/
- tests/mcp/
- .acdd/lint/rules.yaml
- .acdd/workflows/default.yaml
- docs/adr/0003-unified-profile-graph-and-state-machine.md
- docs/adr/0004-domain-provider-spi-and-plugin-tools.md
- docs/milestones/README.md
- docs/reference/
- skills/
- website/
- CHANGELOG.md
- docs/milestones/AC-012-review-signals-and-blueprint-behavior-contract.md
invariants:
- 'INV-REVIEW-SIGNALS: tasks.review context reports, for the candidate under review, the per-round production net LOC delta, existing test files modified by the diff with line churn (+added/-removed), and changed paths declared in another task scope, computed by the same owners that measure budgets and scopes.'
- 'INV-BLUEPRINT-BEHAVIOR-CONTRACT: A blueprint task slice carries non-empty consumers, edge_cases, and reference_patterns, and blueprint_synthesis.review evidence carries a spec_audit verdict; submit fails closed when any is missing.'
- 'INV-DECLARATIVE-FAIL-ROUTING: Gate rejection routing uses a declarative fail map keyed by schema-defined rejection kinds (supporting per-route target and explicit reset_context, ordered by barrier priority in mode: parallel) rather than hardcoded fail_drift/RejectionKind magic, validated statically against the gate proof schema.'
- 'INV-DOMAIN-AGNOSTIC-CONTEXT-LENSES: Domain-specific claim context signals (including code.review_signals) are materialized exclusively through DomainProvider::provide_context declared via gate context: [<domain>.<lens>] in workflow YAML; acdd-state never hardcodes code/test/review signal computation in core context assembly, enforced by .acdd/lint/rules.yaml.'
- 'INV-PARALLEL-SIBLING-CLAIM-AND-NEXT: acdd next reports all leaf Ready gates recursively including children of mode: parallel containers, and check_task_scope_overlap never rejects concurrent claims by sibling gates within the same mode: parallel task container.'
- 'INV-NO-HARDCODED-REVIEW-PROOF-KIND: ProofKind contains only execution primitives (None, Command, Call); structured review/approval verdicts are expressed declaratively via CustomSchema proofs (proofs.review in base.yaml/code.yaml) with zero ProofKind::Review or legacy shims.'
acceptance_criteria:
- 'AC-01: GIVEN a task candidate that adds production code across two rejected rounds, modifies an existing test file, and edits a path declared by another task, WHEN the reviewer claims tasks.review, THEN ClaimResp reports each round delta, each modified existing test file with (+added/-removed) line churn, and each foreign-scope path within the claim Tier 1 budget.'
- 'AC-02: GIVEN a blueprint slice without consumers, edge_cases, or reference_patterns, or a blueprint review without spec_audit, WHEN submitted, THEN submit fails closed naming the missing field; a complete blueprint passes.'
- 'AC-03: GIVEN a workflow gate with a declarative fail map (e.g. architecture -> { to: rearchitect, reset_context: true }, bugfix -> build) aligned with its proof schema, WHEN acdd validate runs or parallel/leaf review gates reject with different kinds, THEN schema mismatches fail closed at validate time and runtime/barrier routing deterministically follows the declared priority and reset_context policy.'
- 'AC-04: GIVEN the completed milestone, WHEN acdd validate, acdd docs check, ./website/build.sh --check, and workspace tests run, THEN they pass and guidance that restated these checks shrinks to pointers.'
- 'AC-05: GIVEN code.yaml declaring context: [..., code.review_signals] on tasks.review and a non-code workflow without code.review_signals, WHEN claims assemble context, THEN CodeDomainProvider::provide_context materializes review_signals only where declared, acdd-state has zero hardcoded review/code signal logic, ADR 0004/docs/website document the DomainProvider lens contract, and .acdd/lint/rules.yaml enforces it.'
- 'AC-06: GIVEN a task with Ready leaf gates inside a mode: parallel container (e.g. review.impl_review and review.arch_review), WHEN acdd next runs and both siblings claim concurrently, THEN acdd next lists both Ready leaf gates and both sibling claims succeed without TASK_SCOPE_CONFLICT.'
- 'AC-07: GIVEN ProofKind::Review retired with zero legacy shims and review expressed as a declarative CustomSchema proof (proofs.review) with rejection_kinds and fail routing, WHEN workflows validate and review gates submit pass/reject across CLI, MCP, and state integration tests, THEN all checks pass and legacy proof: review fails closed.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
closure:
  status: completed
  closed_at: 2026-12-08T06:37:40.352Z
  target_base: ac012-wave01-base
  target_base_commit: ae8aed2d25d20f172ff87fefaf964ae6053ab83f
  task_receipts:
    declarative-code-review-signals-lens:
      run_id: AC-012-review-signal-20261207212225-1410504-1
      node_cursor: root:declarative-code-review-signals-lens.deliver
      gate_id: deliver
      worker_id: deliver-ac012-lens-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 44521dbf30cbe494ad509526c12badc96ffca1bd
      committed_oid: 860a0e80b1f1f05d1077f41f5ef7327577bf2b97
      accepted_at: 2026-12-08T04:55:31.419Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    parallel-next-and-sibling-claim-fixes:
      run_id: AC-012-review-signal-20261207212225-1410504-1
      node_cursor: root:parallel-next-and-sibling-claim-fixes.deliver
      gate_id: deliver
      worker_id: deliver-ac012-parfix-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: a90f081afaee649ad66da8bb18e9144f17155dba
      committed_oid: ad0499e6ae757e5fdf6126f171e2ece7078d99a8
      accepted_at: 2026-12-07T21:50:23.627Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    retire-proof-kind-review:
      run_id: AC-012-review-signal-20261207212225-1410504-1
      node_cursor: root:retire-proof-kind-review.deliver
      gate_id: deliver
      worker_id: deliver-ac012-retire-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 5fcab49da5ecd6b9b04451f77b0ce4e8e792003e
      committed_oid: a4ab0821e7c232b2abbd77913655cf2213ec2366
      accepted_at: 2026-12-08T05:47:31.038Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - 'AC-012 Wave 2-3 Blueprint Decision (ZERO legacy shims): (1) Wave 2a (declarative-code-review-signals-lens): Chosen design extends DomainContextReq in acdd-core/ports.rs with strictly domain-agnostic graph metadata (candidate_tree, rejected_claim_trees, reserved_task_scopes) and moves review_signals computation into CodeDomainProvider::provide_context("review_signals") declared via code.yaml/default.yaml context, reusing compute_scoped_prod_net_loc + is_test_path from acdd-state::usecases::submit::budget (rejected alternative: duplicating Git numstat/test-path parsers in state_bridge or keeping ReviewSignals in acdd-state::context). Enforced by .acdd/lint/rules.yaml. (2) Wave 2b (parallel-next-and-sibling-claim-fixes, disjoint scope): handle_next collects all Ready leaf gates across ready and InProgress tasks including nested mode: parallel children; claim.rs treats SavePolicy::Readonly as non-mutating for parallel-branch overlap while preserving TASK_SCOPE_CONFLICT for mutating branches. (3) Wave 3 (retire-proof-kind-review): EXPLICIT ZERO LEGACY SHIMS — remove ProofKind::Review, MachineProofKind::Review, ReviewEvidence, ReviewContourResult, and SubmitInput.review_evidence completely; define proofs.review CustomSchema (rejection_kinds: [defect, architectural_drift]) once in base.yaml, generalize gate.contours 1:1 validation in machine/submit/mod.rs, fail closed on undeclared proof: review, unify CLI/MCP onto custom_evidence, and enforce execution-only ProofKind in .acdd/lint/rules.yaml.'
    - '{"approved_max_net_loc": 330, "task": "declarative-code-review-signals-lens", "reason": "Original scope is +109 net prod LOC (<= 240); +202 in queries.rs is isolated read-only Git preview (GIT_OBJECT_DIRECTORY + GIT_ALTERNATE_OBJECT_DIRECTORIES) required by #1025/#1026/#1028 with 0 duplicates, 0 lint errors, and all tests green."}'
    - 'Rearchitect Decision (#1033, AC-05 parity + INV-SINGLE-OWNER): Root cause: crates/acdd-state/src/usecases/queries.rs::preview_ready_git_snapshot reimplemented Git candidate discovery without --stage (dropping index_mode=160000 gitlink checks) and filtered with checked_child (rejecting tracked symlinks), diverging from git_ops::snapshot::current_scope_tree. Required fix for build: (1) Parameterize the single canonical Git snapshot owner in crates/acdd-state/src/git_ops/snapshot.rs (current_scope_tree / TemporaryGitIndex / git_ops::exec) with an optional isolated object store object_dir: Option<(&Path, &Path)> (GIT_OBJECT_DIRECTORY + GIT_ALTERNATE_OBJECT_DIRECTORIES), keeping current_scope_tree(..., None) for claim and existing callers, and consolidate the pending managed-worktree preview (pending_base read-tree + spec_path staging) into snapshot.rs on the same TemporaryGitIndex/object-isolation path so StateQuery::Context and StateQuery::Show execute the exact same tracked-symlink, staged-gitlink (160000 -> ExternalGitDrift), non-UTF-8 (-z), and WorkspacePathPolicy rules as claim without writing to .git/objects. (2) Delete preview_ready_git_snapshot (~180 LOC) from crates/acdd-state/src/usecases/queries.rs, returning net prod LOC well under the 240 blueprint budget. (3) Extend code_review_signals_real_git_multi_round_and_budget_matrix in tests/acdd/verification_and_git.rs with tracked-symlink Context/Show/Claim parity and staged-gitlink shared ExternalGitDrift failure assertions while keeping #1028 managed save:none and zero-.git/objects-write checks green.'
    - '{"approved_max_net_loc":380,"resolves_finding":1035,"summary":"Rearchitect Decision (#1035, AC-05 Context/Show/Claim parity + INV-SINGLE-OWNER)","items":[{"id":1,"area":"GIT_ALTERNATE_OBJECT_DIRECTORIES quoting (crates/acdd-state/src/git_ops/snapshot.rs)","fix":"Format real_objects via a git(1)-compliant helper when setting TemporaryGitIndex::object_dir (both preview_scope_tree and current_scope_tree_in): wrap in double quotes with \\ and \" escaped whenever the path contains the platform list separator (: on Unix, ; on Windows) or \", so paths with colons/quotes never break alternate object lookup."},{"id":2,"area":"Occupied planned worktree collision (crates/acdd-state/src/usecases/queries.rs + claim.rs/worktree.rs)","fix":"Share managed-worktree planning/collision check between claim.rs::plan_claim_worktree (and git_ops/worktree.rs::create_managed_worktree target_wt.exists() check) and queries.rs::build_node_context_request before preview_scope_tree runs, so an occupied planned non-worktree directory makes Context/Show fail read-only with the same ExternalGitDrift error as Claim without writing Git objects or creating a worktree."},{"id":3,"area":"Snapshot limits on pending_base (crates/acdd-state/src/git_ops/snapshot.rs)","fix":"In preview_scope_tree pending_base branch, enforce path_policy.max_snapshot_file_bytes (and binary extension check when configured) on admitted non-160000 entries via batched Git object inspection (ls-tree -l / cat-file --batch-check/--batch) matching guard_candidate_path ExternalGitDrift error semantics, so oversized/disallowed tracked files in pending_base fail closed identically across Context, Show, and Claim."},{"id":4,"area":"Real-Git test matrix (tests/acdd/verification_and_git.rs::code_review_signals_real_git_multi_round_and_budget_matrix)","fix":"Add all 3 cases to code_review_signals_real_git_multi_round_and_budget_matrix: (1) repo path with : (Unix) preserving Context/Show/Claim parity, (2) pre-existing occupied managed task worktree path failing with ExternalGitDrift across Context/Show/Claim with zero object writes, and (3) committed pending_base file exceeding max_snapshot_file_bytes failing with ExternalGitDrift across Context/Show/Claim."}]}'
  metrics_summary:
    decisions_count: 4
    deferred_findings_count: 0
    failed_traces: 0
    passed_traces: 21
    task_receipts_count: 3
    tasks_cancelled: 3
    tasks_completed: 3
    tasks_total: 6
    total_claims: 33
    total_review_cycles: 1
    total_traces: 21
---

# AC-012: Review signals and blueprint behavior contract

## Goal & Non-goals

**Goal.** Give reviewers the growth and drift signals that the `UX-005` run hid inside long diffs, and turn the blueprint consumer census, edge-case catalog, reference patterns, and spec audit from guidance into a schema the engine enforces.

**Non-goals.**
- Reviewer model-family diversity (operator decision: not required).
- Authenticated operator approval for budget overrides (stays procedural per [AC-011](AC-011-governance-enforcement-and-review-loop-integrity.md)).

## Tasks in this milestone

<!-- Wave 0/1 tasks (review-signals-lens, blueprint-behavior-contract, declarative-fail-routing) were already delivered onto ac012-wave01-base (commits bf53c5bd, 6a280d1f, 7ebdb5ac) and will be restored as status: completed before handoff. -->

### task: declarative-code-review-signals-lens

```yaml
task_ref: declarative-code-review-signals-lens
target: Move review_signals out of acdd-state core into CodeDomainProvider::provide_context as declarative context lens code.review_signals (declared in code.yaml), pass only domain-agnostic graph metadata via DomainContextReq, add .acdd/lint/rules.yaml enforcement, and document the lens contract in ADR 0004, docs, and website
scope:
- crates/acdd-core/src/ports.rs
- crates/acdd-state/src/context/
- crates/acdd-state/src/git_ops/
- crates/acdd-state/src/usecases/submit/budget.rs
- crates/acdd-state/src/usecases/submit/mod.rs
- crates/acdd-state/src/workflow/embedded/code.yaml
- src/state_bridge/code_domain/
- src/state_bridge/docs_domain/
- crates/acdd-state/tests/state_integration/usecases_queries_lifecycle.rs
- crates/acdd-state/tests/state_integration/profile.rs
- crates/acdd-state/tests/state_integration/validate.rs
- crates/acdd-state/tests/state_integration/usecases_e2e.rs
- tests/acdd/
- tests/mcp/harness_contract.rs
- .acdd/lint/rules.yaml
- .acdd/workflows/default.yaml
- docs/adr/0004-domain-provider-spi-and-plugin-tools.md
- docs/reference/workflows.md
- docs/reference/tasks.md
- website/
extended_scope:
- path: crates/acdd-state/src/usecases/queries.rs
  reason: auto:lazy_scope
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: code-review-signals-domain-lens
  title: 'Move review_signals computation to CodeDomainProvider::provide_context(''review_signals''), wire context: [..., code.review_signals] in code.yaml, and remove hardcoded ProofKind::Review dispatch from acdd-state'
  status: completed
  evidence: Moved review_signals computation to CodeDomainProvider::provide_context('review_signals') in src/state_bridge/code_domain/review_signals.rs reusing compute_scoped_prod_net_loc/is_test_path/git_diff_z/parse_numstat from acdd-state::usecases::submit; extended DomainContextReq with DomainTaskScope, candidate_tree, rejected_claim_trees, reserved_task_scopes and shard_baseline_ref fallback; removed review_signals.rs and hardcoded ClaimResp/ClaimContextRequest review_signals fields from acdd-state/src/context/; declared code.review_signals in code.yaml and .acdd/workflows/default.yaml; updated tests and added real-git multi-round/budget e2e matrix.
- subtask_ref: lens-docs-and-lint-rule
  title: Document DomainProvider context lenses in ADR 0004, reference docs, and website, and add an architectural lint rule in .acdd/lint/rules.yaml preventing domain-specific context logic in acdd-state
  status: completed
  evidence: Added INV-DOMAIN-AGNOSTIC-CONTEXT-LENSES rules (ARCH-STATE-CONTEXT-NO-GIT-OR-REVIEW-SIGNALS, ARCH-STATE-CONTEXT-NO-HARDCODED-REVIEW-SIGNALS, ARCH-STATE-CONTEXT-NO-REVIEW-SIGNALS-KEY) in .acdd/lint/rules.yaml; updated docs/adr/0004-domain-provider-spi-and-plugin-tools.md, docs/reference/workflows.md, docs/reference/tasks.md, website/pages/gates_builtin_code_intro.md.in, and website/pages/gates_workflow_options.md.in; passed acdd lint, acdd docs check, acdd validate, and website/build.sh --check.
receipt:
  run_id: AC-012-review-signal-20261207212225-1410504-1
  node_cursor: root:declarative-code-review-signals-lens.deliver
  gate_id: deliver
  worker_id: deliver-ac012-lens-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 44521dbf30cbe494ad509526c12badc96ffca1bd
  committed_oid: 860a0e80b1f1f05d1077f41f5ef7327577bf2b97
  accepted_at: 2026-12-08T04:55:31.419Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` (disjoint from `parallel-next-and-sibling-claim-fixes`) | **Budget**: `~220` net prod LOC.

### task: parallel-next-and-sibling-claim-fixes

```yaml
task_ref: parallel-next-and-sibling-claim-fixes
target: 'Make acdd next recursively return Ready leaf gates inside nested mode: parallel containers and allow sibling gates within the same mode: parallel task container to claim concurrently without TASK_SCOPE_CONFLICT'
scope:
- crates/acdd-state/src/usecases/queries.rs
- crates/acdd-state/src/machine/schedule.rs
- crates/acdd-state/src/machine/claim.rs
- crates/acdd-state/tests/state_integration/machine/schedule_claim_verify.rs
- crates/acdd-state/tests/state_integration/roadmap_query_waves.rs
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: next-recursive-ready-gates
  title: 'Return Ready leaf gates inside nested mode: parallel containers from handle_next'
  status: completed
  evidence: Updated collect_ready_cursors_for_schedule and handle_next in crates/acdd-state/src/usecases/queries.rs to collect all Ready leaf gates (sorted by seq_order) across schedule.ready_tasks and InProgress tasks while respecting settled ancestors and in_place constraints; verified by seam_next_recursive_ready_gates_in_nested_parallel_tasks.
- subtask_ref: parallel-sibling-claim-no-self-conflict
  title: 'Allow concurrent claims by sibling gates within the same mode: parallel task container without TASK_SCOPE_CONFLICT'
  status: completed
  evidence: Updated collect_active_mutating_leaves and admit_claim in crates/acdd-state/src/machine/claim.rs to treat SaveAction::None (SavePolicy::Readonly) as non-mutating for parallel-branch overlap checks while preserving TASK_SCOPE_CONFLICT for mutating branches, and updated contended_task_nodes in crates/acdd-state/src/machine/schedule.rs to exclude same-task nodes unconditionally; verified by parallel_task_sibling_claim_scope_and_concurrency_matrix.
receipt:
  run_id: AC-012-review-signal-20261207212225-1410504-1
  node_cursor: root:parallel-next-and-sibling-claim-fixes.deliver
  gate_id: deliver
  worker_id: deliver-ac012-parfix-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: a90f081afaee649ad66da8bb18e9144f17155dba
  committed_oid: ad0499e6ae757e5fdf6126f171e2ece7078d99a8
  accepted_at: 2026-12-07T21:50:23.627Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` (disjoint from `declarative-code-review-signals-lens`) | **Budget**: `~120` net prod LOC.

### task: retire-proof-kind-review

```yaml
task_ref: retire-proof-kind-review
target: Retire hardcoded ProofKind::Review with zero legacy shims, express review declaratively via CustomSchema proofs (proofs.review in base.yaml/code.yaml/documentation.yaml), unify submit/review_cycles/CLI/MCP/tests/docs, and enforce pure execution-only ProofKind in .acdd/lint/rules.yaml
scope:
- crates/acdd-state/src/
- crates/acdd-state/tests/state_integration/
- src/cli/
- src/engine/guide.rs
- src/mcp/tools/
- tests/acdd/
- tests/mcp/
- .acdd/lint/rules.yaml
- .acdd/workflows/default.yaml
- docs/
- skills/
- website/
depends_on:
- declarative-code-review-signals-lens
- parallel-next-and-sibling-claim-fixes
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: declarative-review-custom-schema
  title: 'Remove ProofKind::Review and replace with declarative proofs.review CustomSchema in embedded workflows and default.yaml, failing closed on legacy proof: review'
  status: completed
  evidence: 'Removed ProofKind::Review, MachineProofKind::Review, ReviewEvidence, ReviewContourResult, REVIEW_EVIDENCE_HINT, ProofDef::REVIEW_REJECTION_KINDS, and review_evidence.rs; declared proofs.review CustomSchema in base.yaml (inherited by code.yaml, documentation.yaml, default.yaml, website_update.yaml, memory_optimize.yaml); removed ''review'' from reserved proof name ban in validate/mod.rs; enforced 1:1 gate.contours generically when schema declares contours; verified undeclared proof: review fails closed in profile.rs.'
- subtask_ref: unify-submit-cli-mcp-docs-lint
  title: Unify submit validation, review_cycles, CLI/MCP submit surfaces, tests, docs/skills/website, and add a lint rule keeping ProofKind domain-agnostic
  status: completed
  evidence: Unified submit validation, CLI --evidence, and MCP acdd_submit on custom_evidence; updated acdd-state (22 lib + 62 state_integration pass), tests/mcp (174/174 pass), tests/commitment_integrity (12/12 pass), docs/ADRs/skills/website (acdd docs check & website/build.sh --check pass), and added INV-NO-HARDCODED-REVIEW-PROOF-KIND lint rules in .acdd/lint/rules.yaml (acdd lint 0 errors, acdd validate pass).
receipt:
  run_id: AC-012-review-signal-20261207212225-1410504-1
  node_cursor: root:retire-proof-kind-review.deliver
  gate_id: deliver
  worker_id: deliver-ac012-retire-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 5fcab49da5ecd6b9b04451f77b0ce4e8e792003e
  committed_oid: a4ab0821e7c232b2abbd77913655cf2213ec2366
  accepted_at: 2026-12-08T05:47:31.038Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `3` | **Budget**: `~350` net prod LOC.
