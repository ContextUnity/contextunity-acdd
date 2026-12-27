---
id: PLAN-004-lint-rule-onboarding-workflow
title: "Exploratory study: automated repository lint-rule onboarding and calibration workflow"
spec: contract
status: planned
track: code
binary: acdd-code
release: "backlog"
supersedes:
  - plan-lint-rule-onboarding-workflow
depends_on: []
guidance:
  hitl: pro
owners:
  - docs/specs/backlog/
invariants:
  - 'INV-RULE-ONBOARDING-ZERO-UNMATCHED: Synthesized `.acdd/lint/` rules validate cleanly, match live selectors, and pass `fail`/`pass`/`skip` fixtures before lock-in.'
acceptance_criteria:
  - 'AC-1: Onboarding workflow drafts, evaluates, and ratchets repository-specific `.acdd/lint/` rules on new codebases.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# PLAN-004: Exploratory study — automated repository lint-rule onboarding and calibration workflow

Preserved from `docs/plans/lint-rule-onboarding-workflow.md` (`roadmap: false`). Studies guided `.acdd/lint/` rule synthesis complementing `acdd-code score --suggest-rules` and the `debloat` workflow.
