---
id: PLAN-003-golden-evals-and-adversarial-simulation
title: "Exploratory study: golden repository eval corpora and adversarial reward-hacking simulations"
spec: contract
status: planned
track: state
binary: acdd
release: "backlog"
supersedes:
  - plan-golden-evals-and-adversarial-simulation
depends_on: []
guidance:
  hitl: pro
owners:
  - docs/specs/backlog/
invariants:
  - 'INV-GOLDEN-EVAL-REPRODUCIBILITY: Golden evals run deterministically offline against pinned commits and fail closed on silent suppression or test weakening.'
acceptance_criteria:
  - 'AC-1: Adversarial mutation suites verify that `acdd-code lint` and `Impulse` gate optics catch reward-hacking patterns with zero false passes.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# PLAN-003: Exploratory study — golden repository eval corpora and adversarial reward-hacking simulations

Preserved from `docs/plans/golden-evals-and-adversarial-simulation.md` (`roadmap: false`). Extends `scripts/verify-live-corpus.sh` and `acdd-code lint eval` with adversarial agent-mutation benchmarks.
