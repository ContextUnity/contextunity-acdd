---
id: LS-007-cognitive-complexity-staged-remediation
title: "Staged cognitive-complexity remediation down to the limit"
doc_type: contract
status: planned
depends_on:
  - LN-004-file-domain-analysis-and-complexity-ceiling
  - LS-005-field-leak-fidelity-and-design-depth-remediation
  - AR-009-design-depth-remediation-and-compiler-lint-enforcement
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/reference/
  - ROADMAP.md
  - CHANGELOG.md
  - docs/milestones/LS-007-cognitive-complexity-staged-remediation.md
invariants:
  - 'INV-COMPLEXITY-CEILING-ONLY-DESCENDS: Each task lowers the absolute cognitive-complexity ceiling in `.acdd/lint/zones.yaml` only after every production callable is at or below the new value, and no task raises it.'
  - 'INV-BEHAVIOR-PRESERVING-REFACTOR: Remediation changes structure only. Existing tests pass unchanged, net production LOC stays near zero, and every decomposition follows `INV-SPLIT-ALONG-DOMAIN-SEAMS` without introducing `pass_through`, `shallow_module`, or `wide_directory` warnings.'
acceptance_criteria:
  - 'AC-01: GIVEN the 31 production callables above 60 and the `oversized_callables` files deferred by LS-005, WHEN `reduce-complexity-above-60` completes, THEN no callable exceeds 40, those files are within 1200 lines, and the ceiling is 40.'
  - 'AC-02: GIVEN the callables between 21 and 40, WHEN `reduce-complexity-above-20` completes, THEN no production callable exceeds 20, the ceiling equals the limit, and `syntax.cognitive_complexity_exceeded` reports 0 warnings without an `allow.yaml` entry.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
---

# LS-007: Staged cognitive-complexity remediation down to the limit

Pays down the complexity debt made visible by [LN-004](archive/LN-004-file-domain-analysis-and-complexity-ceiling.md). On `dev` after `LN-003`, 521 production callables exceed the limit of 20: 120 exceed 40, 31 exceed 60, and the maximum is 155.

The ceiling descends in stages so each step is reviewable and cannot regress. Prioritize callables in files with high change frequency (`code_map_analyze(mode="hotspots" | "cochange")`); a complex callable nobody touches pays off last.

## Tasks in this milestone

### task: rename-aware-lint-baseline

```yaml
task_ref: rename-aware-lint-baseline
target: "Make the Git-baseline complexity ratchet follow file renames and moves, so a callable moved to another file keeps its baseline score and is not reported as new growth while its --no-baseline score is unchanged; prove it with a moved-file row in the existing lint matrix and document the behavior in the lint reference"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/git.rs
  - crates/acdd-index/src/db/lint/
  - tests/core/
  - docs/reference/
status: planned
```

- **Wave**: `0` | **Budget**: `~150` net prod LOC. Lands before the remediation tasks, whose domain-seam splits move callables between files (blackboard #1182, owner decision #1171). This includes callables moved into new files by a split, not only whole-file renames: the language-module format hotfix split `python/mod.rs`, `rust/value_flow/expr.rs`, and `typescript/mod.rs`, and ten unchanged callables (for example `call_field_expression_expr` at 52) now report as new (blackboard #1289). Any rename detection goes through the canonical Git owner, and `crates/acdd-core/src/git.rs` must end smaller if touched.

### task: reduce-complexity-above-60

```yaml
task_ref: reduce-complexity-above-60
target: "Decompose the callables above cognitive complexity 40 into named domain steps, starting with the 31 above 60, shrink the oversized_callables files deferred by LS-005 below 1200 lines, and lower the ceiling to 40"
contract_revision: 1
depends_on:
  - rename-aware-lint-baseline
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - docs/architecture/
  - docs/adr/
  - docs/memories/
  - docs/reference/
  - tests/
status: planned
```

- **Wave**: `1` | **Budget**: refactor-only, net prod LOC near zero. Split into per-crate subtasks if one builder cannot finish it. The deferred file list is the `LS-005` split receipt (blackboard #1245 as corrected by #1251: 35 `oversized_callables` files, plus 3 `cohesive` files left as warnings); it includes `src/state_bridge/common.rs` and `ast/visitor.rs`, whose growth reviewers flagged (blackboard #1149, #1163, #1193), and `crates/acdd-index/src/db/lint/hygiene/dead_tails.rs` (~1,189 prod lines; `wire_indexed_callbacks_and_unresolved_receivers` cc=111, `load_dead_tails_graph` cc=59, `seed_manifest_entrypoints` cc=48) (LN-005 blackboard #1410).

### task: reduce-complexity-above-20

```yaml
task_ref: reduce-complexity-above-20
target: "Decompose the remaining callables between cognitive complexity 21 and 40, then set the ceiling equal to the limit of 20"
contract_revision: 1
depends_on:
  - reduce-complexity-above-60
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - docs/architecture/
  - docs/adr/
  - docs/memories/
  - docs/reference/
  - tests/
status: planned
```

- **Wave**: `2` | **Budget**: refactor-only, net prod LOC near zero. Split into per-crate subtasks. Includes `resolve_inferred_receiver_member`, which grew from 34 to 37 in `LS-005` (blackboard #1182).
