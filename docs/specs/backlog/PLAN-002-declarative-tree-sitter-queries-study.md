---
id: PLAN-002-declarative-tree-sitter-queries-study
title: "Exploratory study: declarative Tree-sitter query compilation vs numeric kind_id table dispatch"
spec: contract
status: planned
track: code
binary: acdd-code
release: "backlog"
supersedes:
  - plan-053-declarative-tree-sitter-queries-study
depends_on: []
guidance:
  hitl: pro
owners:
  - docs/specs/backlog/
invariants:
  - 'INV-EXTRACTOR-SINGLE-PASS-THROUGHPUT: Any declarative query mechanism must match or beat single-pass numeric `kind_id` `TreeCursor` throughput (`CODE-002`) before adoption.'
acceptance_criteria:
  - 'AC-1: Comparative `--release` extraction throughput and memory measurements determine whether `SyntaxGrammarSpec` retains table-driven `kind_id` dispatch.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# PLAN-002: Exploratory study — declarative Tree-sitter query compilation vs numeric `kind_id` table dispatch

Preserved from `docs/plans/declarative-tree-sitter-queries-study.md` (`roadmap: false`). Benchmarks Tree-sitter `QueryCursor` overhead against `SyntaxGrammarSpec` single-pass `kind_id` tables under `tree-sitter 0.25`.
