---
id: PLAN-001-capability-spikes-and-kill-criteria
title: "Exploratory study: capability spikes and explicit kill criteria for high-uncertainty subsystems"
spec: contract
status: planned
track: core
binary: acdd
release: "backlog"
supersedes:
  - plan-capability-spikes-and-kill-criteria
depends_on: []
guidance:
  hitl: pro
owners:
  - docs/specs/backlog/
invariants:
  - 'INV-SPIKE-KILL-CRITERIA: High-uncertainty grammar, VFS, or VM subsystems declare measurable pass/kill thresholds before full milestone admission.'
acceptance_criteria:
  - 'AC-1: Every exploratory spike records reproducible benchmark/corpus evidence and a binary admit-or-kill decision.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# PLAN-001: Exploratory study — capability spikes and explicit kill criteria for high-uncertainty subsystems

Preserved from `docs/plans/capability-spikes-and-kill-criteria.md` (`roadmap: false`). Governs time-boxed validation spikes (such as `tree-sitter-qmljs` TS-expression parity in `CODE-010`, page-level CoW SQLite VFS if non-reflink overlay storage ever exceeds `CODE-002` bounds, and `libkrun` KVM/HVF viability in `SEC-010`).
