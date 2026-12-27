---
id: AC-016-parallel-failed-only-retry-exhaustion-routing-and-quick-fix-delivery
title: Declarative exhaustion routing, bounded quick-fix delivery, universal reconcile gate, and automatic commit subjects
spec: contract
status: completed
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
closure:
  status: completed
  closed_at: 2026-12-27T04:09:20.474Z
  target_base: dev
  target_base_commit: a415aa7ef483651875dd38bf7c623eaf9d9082aa
  task_receipts:
    diff-bounds-quick-fix-and-code-reconcile:
      run_id: AC-016-parallel-fail-20261227002925-3051830-1
      node_cursor: root:diff-bounds-quick-fix-and-code-reconcile.deliver
      gate_id: deliver
      worker_id: deliver-ac016-t2-neon
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 3482f7a780b85e8bc315294fb8b65ee495162242
      committed_oid: dd6bfa02271e207b53aed0b3f3f33e11fd1c4ab0
      accepted_at: 2026-12-27T03:44:35.565Z
      need_proofs:
        diff-bounds-quick-fix-and-code-reconcile.arch_review:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 113 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] src/state_bridge/code_domain/diff_bounds.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/commands/claim.rs'' relates to ''crates/acdd-state/src/usecases/verify/mod.rs'' (26 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/verify.rs'' relates to ''crates/acdd-state/src/usecases/verify/mod.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/mod.rs'' relates to ''crates/acdd-state/src/usecases/verify/mod.rs'' (21 shared commits/callees)'
            execution_digest_salt: index_generation=ceda90450ed63ab3c05a641fa3d1762a467a6096c6a082be29cad0898ff590d1;live_files_digest=344995bf3edbfae81d097c4388b1aadd81df94a0038643f7586f61f537287a8f
      rollup:
        verified_invariants:
          applicable:
          - 'INV-ZERO-HARDCODE-QUICK-FIX-DELIVERY: `quick_fix` sits after `review` and before `deliver` as a recovery sibling, `deliver` declares `independent_from: [build, quick_fix]` and `need: [{ any_of: [review, quick_fix] }]` + `context: [code.review_signals]`, and `code.diff_bounds` reads `against_gate`, `max_changed_lines`, and `allow_new_files` strictly from YAML `with:` parameters.'
          - 'INV-UNIVERSAL-CODE-RECONCILE-GATE: Embedded `code.yaml` defines `limits.max_review_cycles: 5` (making `on_exhausted: rearchitect` reachable after `max_attempts: 3`), universal `protected_paths: [".acdd/workflows/**", ".acdd/lint/**"]`, and the universal `reconcile` gate (`tasks -> reconcile -> run_tests`, `allow_protected_paths: [".acdd/lint/**"]`, universal `scope:` tokens without repo-specific `ROADMAP.md`/`website/**`, `proofs.reconcile` dispositions, `save: commit`, zero `need: [reconcile]` on `run_tests` so `polish -> run_tests` loop-backs never hit `TASK_CANDIDATE_MISMATCH`), `.acdd/workflows/default.yaml` keeps sequential `impl_review -> arch_review` with `on_exhausted: rearchitect` + `minor_defect -> quick_fix` + repo-specific `ROADMAP.md`/`website/**` patches, `.acdd/workflows/hotfix.yaml` patches `reconcile: null`, and ADR 0002 §2.4 documents the reconciled `allow_protected_paths` and narrowed non-wildcard static `task.scope` policy.'
          verified: []
        review_summary: 'feat(workflows): add code.diff_bounds, quick_fix delivery, universal reconcile gate, and reference docs/examples'
    machine-retry-exhaustion-need-any-and-commits:
      run_id: AC-016-parallel-fail-20261227002925-3051830-1
      node_cursor: root:machine-retry-exhaustion-need-any-and-commits.deliver
      gate_id: deliver
      worker_id: deliver-ac016-t1-neon
      claim_revision: 1
      contract_revision: 1
      candidate_tree: bd18ceebf492cc0c2a98b2d9714f45cb3a498c5f
      committed_oid: 373c168cb348e3b766db0ea4d1020ca8a309fde2
      accepted_at: 2026-12-27T03:12:11.953Z
      need_proofs:
        machine-retry-exhaustion-need-any-and-commits.arch_review:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 113 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/submit/exhaustion.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/submit/need.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/submit/proofs.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/usecases/submit/commit_message.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/gates.rs:155 — new public callable `selectors`'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/commands/claim.rs'' relates to ''crates/acdd-state/src/usecases/verify/mod.rs'' (26 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/machine/schedule_claim_verify.rs'' relates to ''crates/acdd-state/src/machine/verify.rs'' (19 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/archive.rs'' relates to ''crates/acdd-state/src/usecases/submit/post_save.rs'' (18 shared commits/callees)'
            execution_digest_salt: index_generation=4d060dd0dd78ebc9d86f20e6a0d28912dfcdadcaf24bf9dbcbd50cfc60f28552;live_files_digest=37fa01cd62bf7d7e708697dd5267a933070a9189284a5568a9561bdf73881aac
      rollup:
        verified_invariants:
          applicable:
          - 'INV-DECLARATIVE-EXHAUSTION-ROUTING: When a gate declaring `on_exhausted: <target>` reaches `gate.max_attempts` while the task remains below `limits.max_review_cycles` (`INV-CUMULATIVE-REVIEW-LOOP`) and `<target>` has remaining attempts, the state machine routes to `<target>` with `reset_context: true`, classifies `on_exhausted` targets as recovery siblings in `tree/linear.rs`, and resets the exhausted gate''s `attempt` and `cycle_count` counters (including parallel parent `cycle_count` and child counters) to `0` instead of freezing in `NodeStatus::Escalated`.'
          - 'INV-UNIVERSAL-CODE-RECONCILE-GATE: `protected_paths` hard-blocks `ScopeMode::Lazy` auto-admission (`auto:lazy_scope`), runtime `extend_scope`, `task.extended_scope`, unscoped gates, and broad wildcard globs (`**`), unless exempted by declarative gate `allow_protected_paths` (subset of non-empty gate `scope:`) or explicit non-wildcard static spec-authored `task.scope` narrowed to the protected subtree.'
          - 'INV-MEANINGFUL-AUTO-COMMIT-MESSAGES: Automatic `save: commit` / `save: handoff` submissions synthesize distinct single-line conventional commit subjects (`<= 80` chars + body overflow) from task `task_ref` + `SpecDocument` task `target` (or `--goal` text) or gate `custom_evidence.summary`, never repeating the bare milestone title across task commits or emitting `"automated mechanical gate pass for ..."`.'
          verified: []
        review_summary: 'feat(acdd-state): add on_exhausted routing, need.any_of, allow_protected_paths, and auto-commit subjects'
  rollup:
    verified_invariants:
      applicable:
      - 'INV-DECLARATIVE-EXHAUSTION-ROUTING: When a gate declaring `on_exhausted: <target>` reaches `gate.max_attempts` while the task remains below `limits.max_review_cycles` (`INV-CUMULATIVE-REVIEW-LOOP`) and `<target>` has remaining attempts, the state machine routes to `<target>` with `reset_context: true`, classifies `on_exhausted` targets as recovery siblings in `tree/linear.rs`, and resets the exhausted gate''s `attempt` and `cycle_count` counters (including parallel parent `cycle_count` and child counters) to `0` instead of freezing in `NodeStatus::Escalated`.'
      - 'INV-UNIVERSAL-CODE-RECONCILE-GATE: `protected_paths` hard-blocks `ScopeMode::Lazy` auto-admission (`auto:lazy_scope`), runtime `extend_scope`, `task.extended_scope`, unscoped gates, and broad wildcard globs (`**`), unless exempted by declarative gate `allow_protected_paths` (subset of non-empty gate `scope:`) or explicit non-wildcard static spec-authored `task.scope` narrowed to the protected subtree.'
      - 'INV-MEANINGFUL-AUTO-COMMIT-MESSAGES: Automatic `save: commit` / `save: handoff` submissions synthesize distinct single-line conventional commit subjects (`<= 80` chars + body overflow) from task `task_ref` + `SpecDocument` task `target` (or `--goal` text) or gate `custom_evidence.summary`, never repeating the bare milestone title across task commits or emitting `"automated mechanical gate pass for ..."`.'
      - 'INV-ZERO-HARDCODE-QUICK-FIX-DELIVERY: `quick_fix` sits after `review` and before `deliver` as a recovery sibling, `deliver` declares `independent_from: [build, quick_fix]` and `need: [{ any_of: [review, quick_fix] }]` + `context: [code.review_signals]`, and `code.diff_bounds` reads `against_gate`, `max_changed_lines`, and `allow_new_files` strictly from YAML `with:` parameters.'
      - 'INV-UNIVERSAL-CODE-RECONCILE-GATE: Embedded `code.yaml` defines `limits.max_review_cycles: 5` (making `on_exhausted: rearchitect` reachable after `max_attempts: 3`), universal `protected_paths: [".acdd/workflows/**", ".acdd/lint/**"]`, and the universal `reconcile` gate (`tasks -> reconcile -> run_tests`, `allow_protected_paths: [".acdd/lint/**"]`, universal `scope:` tokens without repo-specific `ROADMAP.md`/`website/**`, `proofs.reconcile` dispositions, `save: commit`, zero `need: [reconcile]` on `run_tests` so `polish -> run_tests` loop-backs never hit `TASK_CANDIDATE_MISMATCH`), `.acdd/workflows/default.yaml` keeps sequential `impl_review -> arch_review` with `on_exhausted: rearchitect` + `minor_defect -> quick_fix` + repo-specific `ROADMAP.md`/`website/**` patches, `.acdd/workflows/hotfix.yaml` patches `reconcile: null`, and ADR 0002 §2.4 documents the reconciled `allow_protected_paths` and narrowed non-wildcard static `task.scope` policy.'
      verified: []
    decisions:
    - |-
      AC-016 architectural blueprint decision:
      1. Layering & purity (ADR 0001, ADR 0003, ADR 0004, ADR 0005): Keep `crates/acdd-state/src/machine/` 100% pure (`INV-STATE-PURE-MACHINE`) and `acdd-state` free of `acdd-index` (`INV-STATE-NO-INDEX`). Imperative-shell `usecases/submit/` evaluates preserved parallel siblings' `checks:` on `T2` outside `repo.lock` and passes pure failure node IDs via `ValidatedObservations` into `machine/`. `code.diff_bounds` lives in `src/state_bridge/code_domain/` (`CodeDomainProvider`), registered in SSOT `acdd-core::subsystems::SUBSYSTEMS` and fed generic `candidate_tree` + sibling `gate_trees` on `acdd-core::ports::DomainCheckReq` so `acdd-state` never hardcodes check names or parameters (`INV-ZERO-HARDCODE-QUICK-FIX-DELIVERY`) and `CodeDomainProvider` stays SQLite-free (`INV-HOST-SQLITE-CONFINED`).
      2. State machine semantics (Wave 0 — `machine-retry-exhaustion-need-any-and-commits`):
         - Closed enums `ParallelRetryPolicy` (`all | failed_only`) and `NeedRequirement` (`Single(GateSelector) | AnyOf { any_of }`) plus `on_exhausted: Option<GateId>` and `allow_protected_paths: Vec<String>` on `GateDef`/`MachineGateDef`, validated fail-closed in `workflow/validate/gates.rs`.
         - Parallel barrier (`barrier.rs`/`reject.rs`/`helpers.rs`/`review_cycles.rs`): `reset_context: true` aborts still-`InProgress` siblings immediately (`ClaimOutcome::Aborted`) and resets all children; mixed rejection targets resolve deterministically by `reset_context: true` > earlier target `seq_order` (`build` dominates `quick_fix`); under `retry: failed_only`, `Completed` children stay `Completed` across non-reset rebuilds and refresh `accepted_tree = T2` iff their declared `checks:` pass on `T2`, re-opening to `Ready` otherwise; `task_review_cycles` counts non-parked `Findings` artifacts across shard `Gate` and `Container` nodes so parallel barrier rounds count accurately under `INV-CUMULATIVE-REVIEW-LOOP`.
         - Exhaustion routing (`reject.rs`/`barrier.rs`/`tree/linear.rs`): when `attempt`/`cycle_count` hits `max_attempts` while below `limits.max_review_cycles` and `on_exhausted` target has remaining attempts (`executed_claims < target.max_attempts`), route to `on_exhausted` with `reset_context: true` and reset the exhausted gate's `attempt` to `0`; recognize `on_exhausted` targets as recovery siblings in `tree/linear.rs`.
         - Protected paths (`scope.rs`/`verify.rs`): `auto:lazy_scope`, `extend_scope`, and unscoped gates always fail closed on `protected_paths`; writes to protected paths pass only when admitted by declarative gate `allow_protected_paths` (subset of `gate.scope`) or explicit static spec-authored `task.scope` (not `extended_scope`).
         - Automatic commit subjects (`post_save.rs`/`run.rs`): reuse `context::slices::read_spec_readonly` to derive distinct task subjects (`feat(<task_ref>): <target>` or `--goal` text) and root subjects (`chore(<gate_id>): <evidence_summary_or_context>`), wrapping `<= 80` chars at UTF-8/word boundaries into subject + body, and remove `"automated mechanical gate pass for {cursor}"` in `run.rs`.
      3. Quick-fix, universal `reconcile`, and docs/examples (Wave 1 — `diff-bounds-quick-fix-and-code-reconcile`):
         - Vertical slice registers `diff_bounds` in `SUBSYSTEMS`, adds `candidate_tree`/`gate_trees` on `DomainCheckReq` populated in `verify/mod.rs` and `freshness.rs`, implements `code.diff_bounds` (reusing `git_diff_z`/`parse_numstat`) and its freshness check in `CodeDomainProvider`, wires `minor_defect`, `quick_fix`, `on_exhausted: rearchitect`, `deliver` (`any_of` + `review_signals`), `protected_paths`, and universal `reconcile` (`tasks -> reconcile -> run_tests`, no `need: [reconcile]` on `run_tests`, `allow_protected_paths: [".acdd/lint/**"]`, `polish` `allow_protected_paths` preserving existing polish scope) into `base.yaml`/`code.yaml`, patches repo-specific parallel review + `reconcile` scope in `.acdd/workflows/default.yaml` and `reconcile: null` in both `hotfix.yaml` files, and updates `AGENTS.md`, `docs/reference/workflows.md`, `skills/acdd/references/{workflow-reference.md, acdd_workflow.yaml.example, acdd-workflow-examples/hotfix.yaml}`.
      4. Spec amendment synced (`spec_digest: a30aec84`): fixed broken ADR 0005 link (`0005-content-addressed-git-snapshots-and-integration.md`), added missing canonical owner paths (`workflow/validate/`, `types/`, `harness.rs` to Task 1; `acdd-core/src/{subsystems.rs, ports/mod.rs}`, `usecases/{verify/mod.rs, submit/freshness.rs}`, `tests/mcp/harness_contract.rs` to Task 2), and aligned honest `max_net_loc` budgets (`500` each including YAML/docs).
    - |-
      AC-016 architectural blueprint revision 2 — resolving all 4 findings from `blackboard#3586` (synced `spec_digest: e6fe7c695dc3354b964906f99e262f6f98443ced5cb43f265ec638d2a69de3f0`):

      1. **Finding 1 (`ClaimOutcome::Cancelled`, no SQLite schema change)**:
         - Replaced non-existent `ClaimOutcome::Aborted` with existing `ClaimOutcome::Cancelled` (`crates/acdd-state/src/types/enums.rs:113`, `barrier.rs:113`, `gate_claims` CHECK constraint) across spec Task 1 edge cases and blueprint Task 1 `mechanism_rules`/`edge_cases`. Zero SQLite schema migrations.
      2. **Finding 2 (`protected_paths` vs static `task.scope`, ADR 0002 §2.4, `validate.rs:337-339`, `verify.rs:795-804`)**:
         - Crisp non-contradictory policy reusing `within_owners`-style containment (`crates/acdd-state/src/machine/scope.rs:225-253`): `protected_paths` ALWAYS hard-blocks `auto:lazy_scope`, runtime `extend_scope`, `task.extended_scope`, unscoped root gates, and broad/wildcard globs (`**`, `*`, or any glob whose literal prefix is broader than the protected subtree, e.g. `.acdd/**` vs `.acdd/lint/**`).
         - Exemptions are strictly: (a) declarative gate `allow_protected_paths` (subset of non-empty `gate.scope`, e.g. `reconcile` & `polish`), and (b) explicit non-wildcard static spec-authored `task.scope` narrowed inside/equal to the protected subtree (keeping all 8 existing planned milestones `AC-007`, `AC-008`, `AC-009`, `AC-010`, `AC-016`, `LS-010`, `LS-022`, `SC-002` valid under `acdd validate` without editing unrelated specs).
         - `verify.rs:795-804` (`scope: ["**"]` rejecting `CARGO.TOML`) remains untouched and green.
         - `validate.rs:337-339` (`AC-005-protected.md`) is updated to assert fail-closed rejection on wildcard `task.scope` (`**`) and `task.extended_scope` hitting `Cargo.toml` while verifying explicit narrowed static `task.scope` passes; Task 1 `negative_boundaries` updated to remove the contradictory clause and lock non-bypassability of `auto:lazy_scope`, `extend_scope`, `task.extended_scope`, unscoped gates, and wildcards.
         - Admitted `docs/adr/0002-workspace-confinement-and-path-policy.md` into `owners:` and Task 2 `scope:` so ADR 0002 §2.4 is co-evolved cleanly.
      3. **Finding 3 (`limits.max_review_cycles: 5` in `code.yaml` + full `attempt` & `cycle_count` reset on `on_exhausted`)**:
         - Task 1 resets BOTH `attempt = 0` AND `cycle_count = 0` on `on_exhausted` routing (for linear gates in `reject.rs`, root gates `new_root_cycle_count = Some(0)`, and parallel barriers in `barrier.rs`: parent `cycle_count = 0` + child `attempt = 0`/`cycle_count = 0`), while preserving `Findings` artifacts so cumulative `task_review_cycles` (`INV-CUMULATIVE-REVIEW-LOOP`) never resets.
         - Task 2 configures `limits: { max_review_cycles: 5 }` in embedded `code.yaml` (inherited by `.acdd/workflows/default.yaml`, matching AC-2 so `max_attempts: 3` -> `on_exhausted: rearchitect` is reachable before cumulative escalation at 5), and updates affected test consumers (`budget_net_loc.rs:494-525` pinning explicit `limits: { max_review_cycles: 3 }` in its inline fixture, plus `embedded_and_schema.rs:996` asserting `code` default `5` and override distinction).
      4. **Finding 4 (Complete consumer census & parallel/shell edge cases)**:
         - Task 1: added `usecases/submit/budget.rs` (`is_budget_enforced_gate` / `is_reset_context_target` extended across nested container children and `on_exhausted`), `usecases/submit/mod.rs` (`handle_submit_dyn` running preserved-sibling check re-evaluation outside `repo.lock` for ALL `SubmitAction::Pass` paths including `save: none` and `trace_eligible == false`), and reverse completion order in `retry: failed_only` (`propagation.rs:settle_parallel_node` -> `finalize_parallel_barrier_failure` preserving `trailing_completed` / just-passing `A` as `Completed` with `accepted_tree = T1` when `B` rejected first).
         - Task 2: added `tests/acdd/support.rs` (`TestProvider::full_composite` registering `diff_bounds`) and `.acdd/workflows/default.yaml:97` (`arch_reviewer.guidance` updated from sequential `"Run AFTER impl_review has passed."` to parallel execution).
    - '{"approved_max_net_loc": 1100, "reason": "Verified zero duplicate walkers/passes (0 duplicates, 0 dead_tails, 0 lint errors/warnings across 113 rules) and completed domain-seam splits (need.rs, proofs.rs, exhaustion.rs, commit_message.rs, ScopeBarrierPolicy). Growth (1036 net prod LOC) comes strictly from bundling 5 orthogonal AC-016 engine features into Task 1."}'
    - '{"approved_max_net_loc": 1180, "reason": "Updated ceiling for rev 2 structural fixes of all 6 Claude Opus impl_review defects (blackboard#3591: Lazy protected_paths exemptions, container-activation preserved sibling refresh, trailing_pass proof/snapshot preservation, parallel exhaustion reset_worker_context, Cancelled claim exclusion, mechanical on_exhausted). 0 lint errors/warnings, 0 duplicates, 0 dead_tails."}'
    - |-
      Rearchitect recovery decision for blackboard#3593 (Task 1, cycle 2/3 — zero budget increase, stays inside approved 1180 LOC from #3592):

      Root cause: Defects 1-3 come from treating `retry: failed_only` preservation at the direct-child level instead of the subtree/branch level and omitting `is_precompleted_skip` guards; Defect 4 comes from conflating mechanical verify failures (no Findings, not a review cycle) with review rejections in `resolve_exhaustion_decision`.

      Seam corrections:
      1. Unified subtree-aware `failed_only` preservation & re-open (`machine/submit/mod.rs`, `machine/submit/parallel/{barrier.rs,mod.rs}`):
         - Export `reset_barrier_subtree` as `pub(in crate::machine::submit)` with `reset_counters: bool` (so `on_exhausted` resets `attempt=0`/`cycle_count=0` across all descendants, not only direct children), deduplicated `upsert_patch` watches/merges, and a `status == Ready && is_swarm_container_node` early stop.
         - Make `refresh_preserved_failed_only_children` return `Result<(), AcddError>`. For each newly `Ready` `Parallel` + `FailedOnly` container, compute `limit = subtree_activation_limit(...)` and current `active_count` (`Ready | InProgress` direct children), then iterate `Completed` direct children sorted by `seq_order` while skipping `is_precompleted_skip(snapshot, &sink.plan.node_patches, child)`:
           - If in `obs.failed_preserved_siblings`: pick `Ready` if `active_count < limit` (incrementing `active_count`) else `Pending`, and call `reset_barrier_subtree(..., false, watch_ids, plan)?` so nested containers (`arch{a1}`, linear/parallel/multi-level) reset their full non-skip subtree and activate claimable leaves cleanly while respecting `max_concurrency`.
           - Otherwise (kept preserved): recursively refresh `accepted_tree = Some(Some(current_tree.clone()))` across `child` and all non-`is_precompleted_skip` `Completed` descendants via `refresh_preserved_subtree_tree`, leaving `when: false` (`accepted_tree = None`) and `Cancelled` nodes untouched.
      2. Full-branch reverse-order trailing pass settlement (`machine/submit/parallel/{barrier.rs,propagation.rs}`):
         - Replace single-patch `trailing_pass` with `TrailingPassBranch { target_child_id, node_patches, artifacts }` built in `settle_parallel_node` from `target_node.node_id`, `&sink.plan.node_patches`, and `&sink.plan.new_artifacts`.
         - Add `apply_trailing_pass_branch` (merges every patch via `upsert_patch` and pushes every artifact) and use it in both `try_preserve_child` (`preserve_completed && trailing.target_child_id == cid`) and `apply_escalated_barrier_settlement` (skipping the fallback loop and `trailing.target_child_id` child when `trailing_pass.is_some()`). Keep the `completed_trailing` fallback only when `trailing_pass` is `None` (`swarm_transitions.rs`). Forward and reverse completion orders now persist identical node state, digests, workers, cancelled recovery siblings, and artifacts for direct and nested children.
      3. Exclude `is_precompleted_skip` in shell collector (`usecases/submit/freshness.rs`):
         - Return `false` at the top of `preserved_subtree_checks_fail` when `is_precompleted_skip(pf.snapshot, &[], node)` and filter `!is_precompleted_skip(pf.snapshot, &[], n)` in `collect_failed_preserved_siblings` so excluded direct/nested `when: false` children never run checks.
         - In `next_activated_parallel_container`, require forward targets to be `Pending | Stale` and descend through `Linear` wrapper containers to their first non-skip non-terminal child.
      4. Explicit `ExhaustionMode` separating review vs mechanical exhaustion (`machine/submit/exhaustion.rs`, `machine/verify.rs`, `machine/submit/reject.rs`, `machine/submit/parallel/barrier.rs`):
         - Add closed enum `ExhaustionMode { ReviewRejection, MechanicalFailure }` to `resolve_exhaustion_decision`:
           - `ReviewRejection` (`reject.rs`, `barrier.rs`): unchanged review semantics (`cycles.count + 1 >= cycles.limit` escalates; otherwise escalate/route `on_exhausted` only on `attempts_exhausted`).
           - `MechanicalFailure` (`verify.rs`): if `!attempts_exhausted`, return `(false, None)` immediately (never escalate before own attempts exhaust); when `attempts_exhausted`, refuse `on_exhausted` and escalate if `cycles.count >= cycles.limit`, else route to `on_exhausted` if available (calling `reset_reentry_before_anchor` if needed).
         - Simplify `reject.rs` to resolve exhaustion before building `Findings`, promote `exhaustion_target` into `ResolvedFailRoute { reset_context: true }`, and delete `apply_exhaustion_reset` + duplicate findings rebuild (net LOC reduction, matching `barrier.rs` `compute_reset_gate_id`).

      Verification matrix rows (fold into `crates/acdd-state/tests/state_integration/machine/submit/reject_routing.rs`):
      - `review(parallel, failed_only){impl_review, arch{a1}}`: (a) re-open `arch` on T2 activates `a1=Ready` and completes through `deliver`; (b) kept `arch` refreshes `accepted_tree=T2` on both `arch` and `a1`; (c) reverse-order (`impl_review` rejects first, `a1` passes second) matches forward-order patches/digests/artifacts and completes cleanly (plus reverse-order escalation leaves `a1=Completed`, never `InProgress`).
      - `when: false` child (direct and nested) inside `review(parallel, failed_only)`: `accepted_tree` stays `None` on T1 activation and after `deliver -> build` reject (never scheduled); shell collector skips excluded children.
      - Mechanical failure with `max_review_cycles=3`, 2 prior review rejections, command gate `max_attempts=3`, `fail: fix`: attempt 1-2 route to `fix` (no `Escalated`); attempt 3 escalates without `on_exhausted`, routes to `on_exhausted` when `cycles.count < limit`, and refuses `on_exhausted` when `cycles.count >= limit`.
    - '{"approved_max_net_loc": 1320, "reason": "Verified R3 post-rearchitect (#3594) recovery fixes (+148 net prod LOC over R2 1165 -> 1313): subtree-aware failed_only preservation/re-open, full-branch TrailingPassBranch reverse-order settlement, is_precompleted_skip exclusion in freshness.rs, and closed ExhaustionMode. 0 lint errors, 0 duplicates, 0 dead_tails, 46 unit + 172 state_integration tests passing."}'
    - '{"decision": "option_c_descope_failed_only", "reason": "Operator approved Option C: defer parallel retry: failed_only (AC-1) to upcoming Workflow Bus + Gate Capabilities refactor; strip failed_only/ParallelRetryPolicy/failed_preserved_siblings/TrailingPassBranch from Task 1 (restoring untouched retry: all parallel barrier) and deliver verified AC-2 (on_exhausted, need.any_of, allow_protected_paths) and AC-5 (commit messages) cleanly."}'
    deferred_findings:
    - 'Non-blocking for impl_review R3. Task 1 owner can address the sole lint warning (machine/submit/parallel/barrier.rs, 1050 production lines) when separating settlement from route selection. Also correct the stale detect_scope_violations comment in machine/verify.rs that says Lazy never honors exemptions. The static and declarative exceptions are intentional per #3591.'
    - 'Non-blocking cleanup for impl_review R4, best folded into the same fix: (a) machine/submit/reject.rs:219 `let _ = max_review_cycles;` discards a leftover binding from line 166; delete both. (b) machine/submit/mod.rs settle_parallel_parent now passes `[attempt.node.node_id]` as trailing instead of HEAD''s `&[]`; every direct consumer skips the current node, so it looks like a failed_only leftover. (c) The detect_scope_violations doc comment in machine/verify.rs still says exemptions never apply under ScopeMode::Lazy, but the code intentionally applies them (#3591, #3597). Process note: the build gate''s scoped tests did not include tests/acdd, so it passed while the barrier matrix failed. Include `--test acdd parallel_barrier` in the next build verification.'
    - 'Non-blocking, for the spec owner. (a) In default.yaml an impl_review minor_defect routes to quick_fix and then deliver, so arch_review never sees that task. The invariant prescribes this route, but it was designed for parallel reviews; under the sequential order from #3599 it skips architecture review. Consider allowing minor_defect only on arch_review, or routing quick_fix to arch_review after an impl_review rejection. (b) The e2e workflow in quick_fix_reconcile.rs replaces quick_fix without code.diff_bounds, so no test covers collect_sibling_gate_trees through the engine (claim_tree fallback after a rejection, freshness at submit). I confirmed by CLI probe that it works; adding the check to the existing quick_fix gate would lock it in without a new test.'
    - 'Non-blocking integration_review polish items: (1) Update stale doc comment on detect_scope_violations in crates/acdd-state/src/machine/verify.rs:194 (exemptions intentionally apply under ScopeMode::Lazy per #3591 and ADR 0002 §2.4). (2) Remove unused `let _ = max_review_cycles;` binding in crates/acdd-state/src/machine/submit/reject.rs:217. (3) In crates/acdd-state/src/usecases/submit/post_save.rs:201, strip `<run_name>:` prefix from `doc.title` for ephemeral `--goal` root commits without explicit/evidence summary (matching `extract_spec_title`; `goal.deliver` is unaffected).'
    review_summary: 'chore(handoff): close AC-016 (on_exhausted routing, quick_fix delivery, universal reconcile gate, and auto-commit subjects)'
  metrics_summary:
    decisions_count: 7
    deferred_findings_count: 4
    failed_traces: 2
    passed_traces: 13
    task_receipts_count: 2
    tasks_cancelled: 0
    tasks_completed: 2
    tasks_total: 2
    total_claims: 26
    total_review_cycles: 2
    total_traces: 19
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
| [ADR 0001](../../adr/0001-crate-dag-and-layer-boundaries.md) | `acdd-state` stays free of `acdd-index` and host git/code diff inspection (`INV-STATE-NO-INDEX`); Git `TreeOid` line/new-file diff checks live in `src/state_bridge/code_domain/`. |
| [ADR 0002](../../adr/0002-workspace-confinement-and-path-policy.md) | `protected_paths` hard-blocks `auto:lazy_scope`, `extend_scope`, `task.extended_scope`, unscoped gates, and broad wildcard globs (`**`); amended §2.4 explicitly documents declarative gate `allow_protected_paths` and narrowed non-wildcard static spec `task.scope` authorization. |
| [ADR 0003](../../adr/0003-unified-profile-graph-and-state-machine.md) | `crates/acdd-state/src/machine/` remains a pure functional transition planner (`INV-STATE-PURE-MACHINE`), and task-level cumulative rejections still enforce `limits.max_review_cycles` (`INV-CUMULATIVE-REVIEW-LOOP`). |
| [ADR 0005](../../adr/0005-content-addressed-git-snapshots-and-integration.md) | `deliver` (`save: { commit: { immutable: true } }`) commits only a verified `TreeOid` bound to a completed predecessor gate satisfying `need:`. |

## Tasks

### task: machine-retry-exhaustion-need-any-and-commits

```yaml
task_ref: machine-retry-exhaustion-need-any-and-commits
target: 'Add gate `on_exhausted` routing (including linear recovery-sibling classification and closed `ExhaustionMode`), `need:` `any_of` selector groups, `allow_protected_paths`, and task/gate-specific automatic conventional commit message synthesis in `acdd-state` (deferring parallel `retry: failed_only` to the upcoming Workflow Bus milestone)'
scope:
- crates/acdd-state/src/workflow/schema/
- crates/acdd-state/src/workflow/validate/
- crates/acdd-state/src/types/
- crates/acdd-state/src/harness.rs
- crates/acdd-state/src/machine/
- crates/acdd-state/src/usecases/
- crates/acdd-state/tests/
tags:
- default
invariants:
- 'INV-DECLARATIVE-EXHAUSTION-ROUTING: When a gate declaring `on_exhausted: <target>` reaches `gate.max_attempts` while the task remains below `limits.max_review_cycles` (`INV-CUMULATIVE-REVIEW-LOOP`) and `<target>` has remaining attempts, the state machine routes to `<target>` with `reset_context: true`, classifies `on_exhausted` targets as recovery siblings in `tree/linear.rs`, and resets the exhausted gate''s `attempt` and `cycle_count` counters (including parallel parent `cycle_count` and child counters) to `0` instead of freezing in `NodeStatus::Escalated`.'
- 'INV-UNIVERSAL-CODE-RECONCILE-GATE: `protected_paths` hard-blocks `ScopeMode::Lazy` auto-admission (`auto:lazy_scope`), runtime `extend_scope`, `task.extended_scope`, unscoped gates, and broad wildcard globs (`**`), unless exempted by declarative gate `allow_protected_paths` (subset of non-empty gate `scope:`) or explicit non-wildcard static spec-authored `task.scope` narrowed to the protected subtree.'
- 'INV-MEANINGFUL-AUTO-COMMIT-MESSAGES: Automatic `save: commit` / `save: handoff` submissions synthesize distinct single-line conventional commit subjects (`<= 80` chars + body overflow) from task `task_ref` + `SpecDocument` task `target` (or `--goal` text) or gate `custom_evidence.summary`, never repeating the bare milestone title across task commits or emitting `"automated mechanical gate pass for ..."`.'
acceptance_criteria:
- 'AC-2: GIVEN a gate with `max_attempts: 3`, `on_exhausted: rearchitect`, and task `limits.max_review_cycles: 5`, WHEN its 3rd rejection is submitted, THEN `rearchitect` becomes `Ready` with `reset_context: true` (and cancels cleanly on terminal task pass), `need: [{ any_of: [review, quick_fix] }]` succeeds iff at least one `Completed` member matches the live `TreeOid`, and `allow_protected_paths` permits writes only on declaring gates (or narrowed non-wildcard static spec `task.scope`) while blocking `auto:lazy_scope`, `extend_scope`, `extended_scope`, and wildcards.'
- 'AC-5: GIVEN automated or subagent `save: commit` submissions without `--summary` (including `acdd run`, milestone `task:<task_ref>:deliver`, ephemeral `--goal` `goal.deliver`, `reconcile`, and `polish`), WHEN commits are persisted in `post_save.rs`/`commit_message.rs`, THEN each task delivery gets a distinct conventional subject (`feat(<task_ref>): <concise target>` or `--goal` subject), root gates use `chore(<gate_id>): <evidence_or_gate_summary>`, and multi-line/long summaries split cleanly into subject + body.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: workflow-schema-retry-exhaustion-need-and-protected
  title: Extend GateDef and MachineGateDef with ParallelRetryPolicy (all | failed_only), on_exhausted target validation, NeedRequirement (gate selector | any_of), and allow_protected_paths
  status: completed
  evidence: Added ParallelRetryPolicy, NeedRequirement, on_exhausted, allow_protected_paths in workflow/schema, workflow/validate, machine/inputs, types/transitions, harness; validate 19/19 passed
- subtask_ref: machine-barrier-exhaustion-linear-recovery-and-scope
  title: Extend parallel/barrier.rs (including deterministic mixed-fail target precedence), reject.rs, tree/linear.rs, submit/mod.rs, machine/scope.rs, and machine/verify.rs
  status: completed
  evidence: Implemented failed_only barrier/trailing_completed preservation, mixed-fail target precedence, ClaimOutcome::Cancelled on reset_context, on_exhausted full counter reset, AnyOf need, review_cycles, linear recovery, budget exclusion, and narrowed protected_paths policy; ac016 2/2 passed, lint 0 errors, clippy -D warnings clean
- subtask_ref: auto-commit-message-synthesis-and-seam-matrix
  title: Fix post_save.rs format_gate_commit_message and run.rs mechanical summary placeholder, and add table-driven machine + commit-message seam tests
  status: completed
  evidence: Updated post_save.rs format_gate_commit_message_with_target reusing read_spec_readonly with UTF-8 80-char wrapping and removed run.rs mechanical summary; gate_commit_message unit test passed
receipt:
  run_id: AC-016-parallel-fail-20261227002925-3051830-1
  node_cursor: root:machine-retry-exhaustion-need-any-and-commits.deliver
  gate_id: deliver
  worker_id: deliver-ac016-t1-neon
  claim_revision: 1
  contract_revision: 1
  candidate_tree: bd18ceebf492cc0c2a98b2d9714f45cb3a498c5f
  committed_oid: 373c168cb348e3b766db0ea4d1020ca8a309fde2
  accepted_at: 2026-12-27T03:12:11.953Z
  need_proofs:
    machine-retry-exhaustion-need-any-and-commits.arch_review:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 113 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/submit/exhaustion.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/submit/need.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/submit/proofs.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/usecases/submit/commit_message.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/gates.rs:155 — new public callable `selectors`'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/commands/claim.rs'' relates to ''crates/acdd-state/src/usecases/verify/mod.rs'' (26 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/machine/schedule_claim_verify.rs'' relates to ''crates/acdd-state/src/machine/verify.rs'' (19 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/archive.rs'' relates to ''crates/acdd-state/src/usecases/submit/post_save.rs'' (18 shared commits/callees)'
        execution_digest_salt: index_generation=4d060dd0dd78ebc9d86f20e6a0d28912dfcdadcaf24bf9dbcbd50cfc60f28552;live_files_digest=37fa01cd62bf7d7e708697dd5267a933070a9189284a5568a9561bdf73881aac
  rollup:
    verified_invariants:
      applicable:
      - 'INV-DECLARATIVE-EXHAUSTION-ROUTING: When a gate declaring `on_exhausted: <target>` reaches `gate.max_attempts` while the task remains below `limits.max_review_cycles` (`INV-CUMULATIVE-REVIEW-LOOP`) and `<target>` has remaining attempts, the state machine routes to `<target>` with `reset_context: true`, classifies `on_exhausted` targets as recovery siblings in `tree/linear.rs`, and resets the exhausted gate''s `attempt` and `cycle_count` counters (including parallel parent `cycle_count` and child counters) to `0` instead of freezing in `NodeStatus::Escalated`.'
      - 'INV-UNIVERSAL-CODE-RECONCILE-GATE: `protected_paths` hard-blocks `ScopeMode::Lazy` auto-admission (`auto:lazy_scope`), runtime `extend_scope`, `task.extended_scope`, unscoped gates, and broad wildcard globs (`**`), unless exempted by declarative gate `allow_protected_paths` (subset of non-empty gate `scope:`) or explicit non-wildcard static spec-authored `task.scope` narrowed to the protected subtree.'
      - 'INV-MEANINGFUL-AUTO-COMMIT-MESSAGES: Automatic `save: commit` / `save: handoff` submissions synthesize distinct single-line conventional commit subjects (`<= 80` chars + body overflow) from task `task_ref` + `SpecDocument` task `target` (or `--goal` text) or gate `custom_evidence.summary`, never repeating the bare milestone title across task commits or emitting `"automated mechanical gate pass for ..."`.'
      verified: []
    review_summary: 'feat(acdd-state): add on_exhausted routing, need.any_of, allow_protected_paths, and auto-commit subjects'
```

- **Wave**: `0` | **Budget**: `~480` net production LOC (ceiling `500`).
- **Reference pattern**: `evaluate_reject` in `crates/acdd-state/src/machine/submit/reject.rs`, `sibling_targets_candidate` in `crates/acdd-state/src/machine/tree/linear.rs`, `detect_scope_violations` in `crates/acdd-state/src/machine/verify.rs`, and `format_gate_commit_message` in `crates/acdd-state/src/usecases/submit/commit_message.rs`.
- **Edge cases**: `on_exhausted`-only recovery target in linear container -> `sibling_targets_candidate` recognizes it as a recovery sibling and cancels it when `deliver` completes, and `on_exhausted` resets both `attempt` and `cycle_count` to `0` (including parallel parent/children) while leaving `ClaimOutcome::Cancelled` claims excluded from recovery target `max_attempts` and preserving non-exhausted mechanical `fail:` routing; `need: [{ any_of: [...] }]` succeeds iff at least one completed member matches the live `TreeOid`; `ScopeMode::Lazy` admits `allow_protected_paths` and narrowed non-wildcard static `task.scope` while hard-blocking `auto:lazy_scope`, `extend_scope`, `task.extended_scope`, unscoped gates, and wildcards; `deliver` in multi-task milestone submitted without `--summary` -> each task gets `feat(<task_ref>): <task target>`; `acdd run` mechanical `save: commit` gate -> no `"automated mechanical gate pass for ..."` subject; ephemeral `acdd start --goal "Fix X"` -> commits with `"Fix X"`; `req.summary` of 250 chars / multiple lines -> line 1 capped cleanly at sentence/word boundary (`<= 80` chars) with full text preserved in commit body.

### task: diff-bounds-quick-fix-and-code-reconcile

```yaml
task_ref: diff-bounds-quick-fix-and-code-reconcile
target: 'Implement parameterized `code.diff_bounds` in CodeDomainProvider and wire `minor_defect -> quick_fix -> deliver` + `on_exhausted: rearchitect` + universal `reconcile` gate (`tasks -> reconcile -> run_tests`) into embedded `base.yaml`/`code.yaml`, with repo-specific overrides in `.acdd/workflows/default.yaml` and `reconcile: null` in `hotfix.yaml`'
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
extended_scope:
- path: crates/acdd-state/src/usecases/verify/checks.rs
  reason: auto:lazy_scope
depends_on:
- machine-retry-exhaustion-need-any-and-commits
tags:
- default
invariants:
- 'INV-ZERO-HARDCODE-QUICK-FIX-DELIVERY: `quick_fix` sits after `review` and before `deliver` as a recovery sibling, `deliver` declares `independent_from: [build, quick_fix]` and `need: [{ any_of: [review, quick_fix] }]` + `context: [code.review_signals]`, and `code.diff_bounds` reads `against_gate`, `max_changed_lines`, and `allow_new_files` strictly from YAML `with:` parameters.'
- 'INV-UNIVERSAL-CODE-RECONCILE-GATE: Embedded `code.yaml` defines `limits.max_review_cycles: 5` (making `on_exhausted: rearchitect` reachable after `max_attempts: 3`), universal `protected_paths: [".acdd/workflows/**", ".acdd/lint/**"]`, and the universal `reconcile` gate (`tasks -> reconcile -> run_tests`, `allow_protected_paths: [".acdd/lint/**"]`, universal `scope:` tokens without repo-specific `ROADMAP.md`/`website/**`, `proofs.reconcile` dispositions, `save: commit`, zero `need: [reconcile]` on `run_tests` so `polish -> run_tests` loop-backs never hit `TASK_CANDIDATE_MISMATCH`), `.acdd/workflows/default.yaml` keeps sequential `impl_review -> arch_review` with `on_exhausted: rearchitect` + `minor_defect -> quick_fix` + repo-specific `ROADMAP.md`/`website/**` patches, `.acdd/workflows/hotfix.yaml` patches `reconcile: null`, and ADR 0002 §2.4 documents the reconciled `allow_protected_paths` and narrowed non-wildcard static `task.scope` policy.'
acceptance_criteria:
- 'AC-3: GIVEN `base.yaml`, `code.yaml`, and `.acdd/workflows/default.yaml` declaring `minor_defect` in `proofs.review.rejection_kinds`, `quick_fix` (`after: review`, before `deliver`) with `code.diff_bounds` (`against_gate: review`, `max_changed_lines: 25`, `allow_new_files: false`), `deliver` with `independent_from: [build, quick_fix]`, `need: [{ any_of: [review, quick_fix] }]`, and `context: [code.review_signals]`, and `on_exhausted: rearchitect` on `review`/`impl_review`, WHEN a minor finding routes through `quick_fix`, THEN `quick_fix` cancels on normal `review -> deliver` passes, delivers `T2` directly on bounded edits without conflicting with `build`''s `T1`, and fails `code.diff_bounds` closed on >25 changed lines or new files.'
- 'AC-4: GIVEN embedded `code.yaml` declaring universal `reconcile` (`tasks -> reconcile -> run_tests`, `allow_protected_paths: [".acdd/lint/**"]`, universal `scope:` tokens), `.acdd/workflows/default.yaml` patching `ROADMAP.md` + `website/**` + `reconcile_check`, and `.acdd/workflows/hotfix.yaml` patching `reconcile: null`, WHEN all tasks complete in any `inherit: code` milestone run, THEN `reconcile` runs ahead of `run_tests`, `polish -> run_tests` loop-backs remain mismatch-free, `embedded_code_profile_shape_and_dispatch_plan` and all `code`-profile integration tests pass, `AGENTS.md`, `docs/reference/workflows.md`, `skills/acdd/references/workflow-reference.md`, `skills/acdd/references/acdd_workflow.yaml.example`, and `skills/acdd/references/acdd-workflow-examples/hotfix.yaml` document all new gate fields (`on_exhausted`, `need.any_of`, `allow_protected_paths`, `code.diff_bounds`, `reconcile`) with parse-valid examples, and `acdd validate` + `acdd docs check` pass.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: code-domain-diff-bounds-check
  title: Add parameterized `code.diff_bounds` (`against_gate` / baseline tree, `max_changed_lines`, `allow_new_files`) to CodeDomainProvider reusing budget_facts Git tree diffing
  status: completed
  evidence: Implemented code.diff_bounds in src/state_bridge/code_domain/diff_bounds.rs and sibling gate tree wiring in crates/acdd-state/src/usecases/verify/checks.rs; accepted on build, impl_review R2, and arch_review at candidate tree 3482f7a780b85e8bc315294fb8b65ee495162242.
- subtask_ref: universal-code-yaml-reconcile-and-quick-fix-wiring
  title: 'Wire `minor_defect`, `quick_fix`, `on_exhausted: rearchitect`, `deliver` (`any_of` + `code.review_signals`), `protected_paths`, and universal `reconcile` into `base.yaml`/`code.yaml`, patch `.acdd/workflows/default.yaml` + `hotfix.yaml`, and update `embedded_and_schema.rs`, `AGENTS.md`, `docs/reference/workflows.md`, `skills/acdd/references/workflow-reference.md`, `skills/acdd/references/acdd_workflow.yaml.example`, and `skills/acdd/references/acdd-workflow-examples/hotfix.yaml`'
  status: completed
  evidence: 'Wired minor_defect, quick_fix, on_exhausted: rearchitect, deliver any_of/review_signals, protected_paths, and universal reconcile into embedded base/code YAML, default/hotfix workflows, ADR 0002, docs, and skills references; verified by acdd validate, docs check, website/build.sh --check, impl_review R2, and arch_review at 3482f7a780b85e8bc315294fb8b65ee495162242.'
- subtask_ref: quick-fix-diff-bounds-and-reconcile-e2e-tests
  title: Add end-to-end workflow tests in `tests/acdd/` proving `minor_defect -> quick_fix -> deliver` (`T1 -> T2` without `build` mismatch), over-budget/new-file fail-closed rejection, `protected_paths` blocking on task builds vs `reconcile` `.acdd/lint/**` admission, `tasks -> reconcile -> run_tests -> polish -> run_tests` DAG transitions, and `hotfix.yaml` skipping `reconcile`
  status: completed
  evidence: Added E2E tests in tests/acdd/verification_and_git/quick_fix_reconcile.rs covering minor_defect->quick_fix->deliver, diff_bounds rejection, protected_paths vs reconcile admission, reconcile->run_tests->polish->run_tests, and hotfix skipping reconcile; verified passing on 3482f7a780b85e8bc315294fb8b65ee495162242.
receipt:
  run_id: AC-016-parallel-fail-20261227002925-3051830-1
  node_cursor: root:diff-bounds-quick-fix-and-code-reconcile.deliver
  gate_id: deliver
  worker_id: deliver-ac016-t2-neon
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 3482f7a780b85e8bc315294fb8b65ee495162242
  committed_oid: dd6bfa02271e207b53aed0b3f3f33e11fd1c4ab0
  accepted_at: 2026-12-27T03:44:35.565Z
  need_proofs:
    diff-bounds-quick-fix-and-code-reconcile.arch_review:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 113 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] src/state_bridge/code_domain/diff_bounds.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/commands/claim.rs'' relates to ''crates/acdd-state/src/usecases/verify/mod.rs'' (26 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/verify.rs'' relates to ''crates/acdd-state/src/usecases/verify/mod.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/mod.rs'' relates to ''crates/acdd-state/src/usecases/verify/mod.rs'' (21 shared commits/callees)'
        execution_digest_salt: index_generation=ceda90450ed63ab3c05a641fa3d1762a467a6096c6a082be29cad0898ff590d1;live_files_digest=344995bf3edbfae81d097c4388b1aadd81df94a0038643f7586f61f537287a8f
  rollup:
    verified_invariants:
      applicable:
      - 'INV-ZERO-HARDCODE-QUICK-FIX-DELIVERY: `quick_fix` sits after `review` and before `deliver` as a recovery sibling, `deliver` declares `independent_from: [build, quick_fix]` and `need: [{ any_of: [review, quick_fix] }]` + `context: [code.review_signals]`, and `code.diff_bounds` reads `against_gate`, `max_changed_lines`, and `allow_new_files` strictly from YAML `with:` parameters.'
      - 'INV-UNIVERSAL-CODE-RECONCILE-GATE: Embedded `code.yaml` defines `limits.max_review_cycles: 5` (making `on_exhausted: rearchitect` reachable after `max_attempts: 3`), universal `protected_paths: [".acdd/workflows/**", ".acdd/lint/**"]`, and the universal `reconcile` gate (`tasks -> reconcile -> run_tests`, `allow_protected_paths: [".acdd/lint/**"]`, universal `scope:` tokens without repo-specific `ROADMAP.md`/`website/**`, `proofs.reconcile` dispositions, `save: commit`, zero `need: [reconcile]` on `run_tests` so `polish -> run_tests` loop-backs never hit `TASK_CANDIDATE_MISMATCH`), `.acdd/workflows/default.yaml` keeps sequential `impl_review -> arch_review` with `on_exhausted: rearchitect` + `minor_defect -> quick_fix` + repo-specific `ROADMAP.md`/`website/**` patches, `.acdd/workflows/hotfix.yaml` patches `reconcile: null`, and ADR 0002 §2.4 documents the reconciled `allow_protected_paths` and narrowed non-wildcard static `task.scope` policy.'
      verified: []
    review_summary: 'feat(workflows): add code.diff_bounds, quick_fix delivery, universal reconcile gate, and reference docs/examples'
```

- **Wave**: `1` | **Budget**: `~470` net production LOC (including embedded YAML + workflow docs/examples; ceiling `500`).
- **Reference pattern**: `CodeDomainProvider::run_check` in `src/state_bridge/code_domain/mod.rs`, `budget_facts_with` in `src/state_bridge/code_domain/budget_facts.rs`, `provide_review_signals` in `src/state_bridge/code_domain/review_signals.rs`, and `embedded_code_profile_shape_and_dispatch_plan` in `crates/acdd-state/tests/state_integration/profile/embedded_and_schema.rs`.
- **Edge cases**: normal `build (T1) -> review (T1) -> deliver (T1)` -> `quick_fix` (`Pending`) auto-cancels as a recovery sibling when `deliver` completes; `review (T1) -> quick_fix (T2) -> deliver (T2)` -> `deliver` (`need: [{ any_of: [review, quick_fix] }]`) accepts `T2` without `build` (`T1`) mismatch while enforcing `independent_from: [build, quick_fix]`; `reconcile` submitting zero file edits -> `save: commit` no-ops cleanly preserving `TreeOid`; `run_tests` failing after `reconcile` and routing `polish (T_polish) -> run_tests` -> `run_tests` has no `need: [reconcile]` pin so `T_polish` verifies cleanly; `code.yaml` `reconcile.scope` omits `ROADMAP.md` and `website/**` (preserving universal `code` profile purity per `embedded_and_schema.rs:436-440`) while `default.yaml` appends them; every `embedded/code.yaml` guidance entry stays `<= 1000` serialized bytes.
