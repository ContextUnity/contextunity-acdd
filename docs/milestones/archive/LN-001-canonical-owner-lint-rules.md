---
id: LN-001-canonical-owner-lint-rules
title: "Lint enforcement: canonical owner rules for directory walks, path normalization, and temp directories"
doc_type: contract
status: completed
depends_on:
  - AC-011-governance-enforcement-and-review-loop-integrity
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/fs.rs
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/scanner/
  - crates/acdd-index/src/db/source.rs
  - crates/acdd-index/src/languages/dependency_registry/collect.rs
  - src/state_bridge/code_domain/
  - src/engine/reader.rs
  - .acdd/lint/
  - .acdd/workflows/default.yaml
  - tests/
  - crates/acdd-state/tests/state_integration/
  - docs/reference/
  - docs/architecture/modularity.md
  - docs/milestones/LN-001-canonical-owner-lint-rules.md
invariants:
  - 'INV-CANONICAL-WALK-OWNER: Directory walks and gitignore matching use the canonical scanner owner; no other production module constructs ignore::WalkBuilder, ignore::gitignore, or ignore::overrides matchers.'
  - 'INV-CANONICAL-PATH-NORMALIZATION: Workspace-relative path normalization goes through acdd_core::path_policy; production code does not hand-roll prefix trimming such as trim_start_matches("./").'
  - 'INV-NO-FS-TESTS-IN-CRATE-SRC: Filesystem/tempdir tests live in canonical tests/ binaries; inside crates/**/src only acdd_core::fs owns std::env::temp_dir() and only the test-support harness uses tempfile.'
acceptance_criteria:
  - 'AC-01: GIVEN the cleaned workspace, WHEN acdd lint --categories all runs with ARCH-WALK-SINGLE-OWNER, ARCH-PATH-NORMALIZE-SINGLE-OWNER, and ARCH-TEMPDIR-SINGLE-OWNER at severity error, THEN it reports zero violations, and a fixture that adds a new WalkBuilder, trim_start_matches("./"), or tempfile use outside the owners fails.'
  - 'AC-02: GIVEN the completed milestone, WHEN acdd validate, acdd docs check, and workspace tests run, THEN they pass, relocated tests keep their assertions, and default.yaml guidance no longer restates rules now enforced by lint.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
---

# LN-001: Canonical owner lint rules

## Goal & Non-goals

**Goal.** Move code-shape rules that are mechanically checkable out of workflow guidance into `.acdd/lint/`, removing existing violations first. Ships in `v0.8.2`.

**Non-goals.**
- The file-size ratchet baseline: verified stable for worktree-isolated tasks (the baseline is the task branch fork point; snapshots live under `refs/acdd/snapshots/` and never move `HEAD`). The in-place case, where each re-claim recaptures `claim_tree`, moves to [LN-002](../LN-002-design-depth-lints-and-seam-deferral.md) because it needs a persisted per-task baseline.
- `unused_public_api` deferral for blueprint `outgoing_seams` and structural design lints (`tangle`, `shallow-module`, `field-leak`, `wide-directory`, allow-file baselines); those belong to [LN-002](../LN-002-design-depth-lints-and-seam-deferral.md).
- A generic "new violations only" ratchet for every arch rule; existing violations are removed before each rule turns on.
- Linting process rules (budgets, reopen, scope, spec amendments); those belong to [AC-011](AC-011-governance-enforcement-and-review-loop-integrity.md).
- Linting wall-clock assertions in tests: macro arguments are opaque token trees to AST patterns and `.elapsed()` has legitimate polling uses, so that rule stays in `repo.tests` guidance.

## Evidence

| Gap | Location | Effect |
|---|---|---|
| Parallel walkers/matchers outside the scanner | `src/engine/reader.rs`, `src/state_bridge/code_domain/common.rs`, `crates/acdd-index/src/db/source.rs`, `crates/acdd-index/src/languages/dependency_registry/collect.rs` | A fifth matcher (`is_rel_path_ignored`) appeared in `UX-005` with divergent ignore semantics |
| Hand-rolled `trim_start_matches("./")` | 10 sites across `acdd-core`, `acdd-index`, `acdd-state`, `src/` | `UX-005` added four more copies that accept `..` |
| FS/tempdir tests in `crates/**/src` | `acdd-core` `git.rs`, `config/paths.rs`; `acdd-state` `usecases/tests.rs`, `git_ops/tests.rs`, `runner/tests.rs`, `usecases/lifecycle/mod.rs` | Rule exists only as guidance text and is violated on `main` |

## Tasks in this milestone

### task: canonical-walk-and-path-owners

```yaml
task_ref: canonical-walk-and-path-owners
target: "Route all directory walks and gitignore/override matching through the scanner owner and all prefix normalization through acdd_core::path_policy, then enable ARCH-WALK-SINGLE-OWNER and ARCH-PATH-NORMALIZE-SINGLE-OWNER at error"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/scanner/
  - crates/acdd-index/src/db/source.rs
  - crates/acdd-index/src/languages/dependency_registry/collect.rs
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd-core/src/config/schema.rs
  - crates/acdd-core/src/config/refs.rs
  - crates/acdd-index/src/docs.rs
  - crates/acdd-state/src/validate.rs
  - crates/acdd-state/src/usecases/commands/start.rs
  - src/engine/reader.rs
  - src/state_bridge/code_domain/common.rs
  - src/state_bridge/docs_domain/walk.rs
  - .acdd/lint/rules.yaml
  - tests/core/
  - docs/architecture/modularity.md
status: completed
subtasks:
  - subtask_ref: walk-owner-consolidation
    title: "Expose the scanner's walk/ignore/override construction as the single owner and migrate the four parallel walkers"
  - subtask_ref: path-normalization-consolidation
    title: "Replace hand-rolled './' trimming with path_policy normalization, preserving each site's accepted inputs"
  - subtask_ref: owner-rules
    title: "Add ARCH-WALK-SINGLE-OWNER (single_owner on ignore) and ARCH-PATH-NORMALIZE-SINGLE-OWNER (ast_pattern) at error"
```

- **Wave**: `0` | **Budget**: `~200` net prod LOC (expected near zero or negative after consolidation).
- **Seam proof (`AC-01`)**: existing scanner and path-policy matrices keep passing; `acdd lint` reports zero violations; one lint fixture row per new rule.

### task: crate-src-fs-test-relocation

```yaml
task_ref: crate-src-fs-test-relocation
target: "Relocate filesystem/tempdir tests from crates/**/src into canonical tests/ binaries without weakening assertions, then enable ARCH-TEMPDIR-SINGLE-OWNER at error and drop the matching guidance from default.yaml"
contract_revision: 1
depends_on:
  - canonical-walk-and-path-owners
tags:
  - default
scope:
  - crates/acdd-core/src/git.rs
  - crates/acdd-core/src/config/paths.rs
  - crates/acdd-state/src/usecases/tests.rs
  - crates/acdd-state/src/usecases/lifecycle/mod.rs
  - crates/acdd-state/src/git_ops/tests.rs
  - crates/acdd-state/src/runner/tests.rs
  - crates/acdd-state/tests/state_integration/
  - tests/core/
  - tests/core.rs
  - .acdd/lint/rules.yaml
  - .acdd/workflows/default.yaml
  - TESTS.md
status: completed
subtasks:
  - subtask_ref: relocate-fs-tests
    title: "Move tempdir/Git/FS tests into tests/core/ or state_integration matrices, reusing shared harnesses and keeping assertions intact"
  - subtask_ref: tempdir-owner-rule
    title: "Add ARCH-TEMPDIR-SINGLE-OWNER (temp_dir owned by acdd_core::fs, tempfile by the test-support harness, include_tests) and remove the duplicated repo.tests guidance"
```

- **Wave**: `1` (shares `.acdd/lint/rules.yaml` with `canonical-walk-and-path-owners`) | **Budget**: `~40` net prod LOC; moved tests are not production LOC.

## Negative boundaries

- No new Cargo dependencies and no new lint rule kinds; use existing `single_owner` / `ast_pattern` with `include_tests`.
- No exclusion lists for legacy violations; each rule turns on only after its cleanup lands.
- No assertion deletions or loosening during test relocation.
