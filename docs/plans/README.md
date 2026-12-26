---
title: "Plans"
doc_type: guide
---

# Plans

The `docs/plans/` directory holds design documents, architectural proposals, research notes, and pre-implementation drafts.

## Purpose

- Technical designs and exploratory subsystem proposals originate here as plans (`doc_type: plan`, executed via `acdd start <path> --in-place` when single-checkout isolation is desired, or in isolated worktrees under `.acdd/workflows/default.yaml` / `code` by default).
- Once accepted and admitted into execution, commitments are tracked via `docs/milestones/`.
- Architectural invariants migrate to `docs/architecture/` and decisions to `docs/adr/`.
- Active plans can be validated with `acdd validate <path>` and started as runs with `acdd start <path>` (or `acdd run`). Inspect active and closed runs via `acdd list`.
- Plans executed directly under a task-based workflow without a pre-task synthesis gate (such as `hotfix`) **must declare at least one `### task:` block**; otherwise `acdd start` rejects the run (`SpecSchemaInvalid`) — use `acdd start --goal "..."` for ephemeral single-goal runs without a task list.

## Active plans

- [Research Study: Declarative Tree-sitter Queries (.scm) for Language Onboarding](declarative-tree-sitter-queries-study.md) (`doc_type: plan`, `status: planned`).
- [Built-in Lint Rule Onboarding Workflow](lint-rule-onboarding-workflow.md) (`doc_type: plan`, `status: planned`).
- [Golden Evals, Reflective Instruction Optimization & Adversarial Simulation](golden-evals-and-adversarial-simulation.md) (`doc_type: plan`, `status: planned`).

## Superseded / archived plans

- [Worktree Standalone `--db` Bypass for `OVERLAY_POLICY_DRIFT`](archive/worktree-standalone-db-overlay-bypass.md) — folded into [PF-012](../milestones/archive/PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db.md).
