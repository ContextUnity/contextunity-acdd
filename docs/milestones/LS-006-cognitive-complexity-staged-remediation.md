---
id: LS-006-cognitive-complexity-staged-remediation
title: "Staged cognitive-complexity remediation down to the limit"
doc_type: contract
status: planned
depends_on:
  - LN-004-file-domain-analysis-and-complexity-ceiling
  - LS-005-field-leak-fidelity-and-design-depth-remediation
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
  - ROADMAP.md
  - CHANGELOG.md
  - docs/milestones/LS-006-cognitive-complexity-staged-remediation.md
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

# LS-006: Staged cognitive-complexity remediation down to the limit

Pays down the complexity debt made visible by [LN-004](archive/LN-004-file-domain-analysis-and-complexity-ceiling.md). On `dev` after `LN-003`, 521 production callables exceed the limit of 20: 120 exceed 40, 31 exceed 60, and the maximum is 155.

The ceiling descends in stages so each step is reviewable and cannot regress. Prioritize callables in files with high change frequency (`code_map_analyze(mode="hotspots" | "cochange")`); a complex callable nobody touches pays off last.

## Tasks in this milestone

### task: reduce-complexity-above-60

```yaml
task_ref: reduce-complexity-above-60
target: "Decompose the callables above cognitive complexity 40 into named domain steps, starting with the 31 above 60, shrink the oversized_callables files deferred by LS-005 below 1200 lines, and lower the ceiling to 40"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/zones.yaml
  - tests/
status: planned
```

- **Wave**: `0` | **Budget**: refactor-only, net prod LOC near zero. Split into per-crate subtasks if one builder cannot finish it.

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
  - .acdd/lint/zones.yaml
  - tests/
status: planned
```

- **Wave**: `1` | **Budget**: refactor-only, net prod LOC near zero. Split into per-crate subtasks.
