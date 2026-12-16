---
id: MEM-001
title: Instructions, Skills, Blueprints, and Worker Orchestration Memory
spec: memories
status: active
owners:
  - AGENTS.md
  - "**/AGENTS.md"
  - skills/**
  - .acdd/workflows/**
---

# Instructions, Skills, Blueprints, and Worker Orchestration

### rule: strict-domain-separation-for-rules-and-skills
```yaml
scope:
  - AGENTS.md
  - "**/AGENTS.md"
  - skills/**
  - .acdd/workflows/**
statement: Keep generic skills free of repository/orchestrator specifics, keep embedded workflows free of host-repo module names, and confine project bindings to .acdd/workflows/default.yaml and AGENTS.md.
status: active
evidence:
  - AC-006-universal-repository-memory-synthesis
  - docs/adr/0015-retrospective-memory-and-diff-aware-context.md
```

### rule: seam-only-blueprints-and-realistic-budgets
```yaml
scope:
  - skills/contract-planning/SKILL.md
  - .acdd/workflows/default.yaml
  - AGENTS.md
statement: Author blueprints at architectural seams with zero pseudocode; allocate ~600-1,000 prod LOC (incl. rustfmt/cfg(test) headroom) for AST/lint tasks and check cross-task scope reservations.
status: active
evidence:
  - AR-002-modularize-db-reader-and-traversal
  - AR-003-unified-lint-engine-and-documentation-profile
  - LS-004-rust-entrypoints-and-inline-module-exports
  - RETRO-008 (LN-005)
```

### rule: cross-model-integration-review-and-no-builder-scouts
```yaml
scope:
  - AGENTS.md
  - .acdd/workflows/**
statement: Skip read-only scouts for builders, rotate to a fresh builder session on >= 2nd rejections, and pair integration_review with strong cross-model auditors to catch cross-layer regressions.
status: active
evidence:
  - LS-004-rust-entrypoints-and-inline-module-exports
  - UX-003-knapsack-context-rrf-search-and-sql-callers
  - AR-004-agnostic-linker-lint-hygiene-and-modularity-overhaul
```

### rule: swarm-worker-acdd-cli-ergonomics
```yaml
scope:
  - AGENTS.md
  - skills/acdd/SKILL.md
  - .acdd/workflows/**
statement: Swarm workers lack MCP tools — pass a pre-built binary path (target/debug/acdd -C <worktree>) instead of cargo run wrappers, or use invoke_subagent when MCP access is needed.
status: active
evidence:
  - docs/adr/0015-retrospective-memory-and-diff-aware-context.md
```

### rule: reviewer-awareness-of-engine-managed-and-test-seams
```yaml
scope:
  - AGENTS.md
  - skills/close-review-findings/SKILL.md
  - .acdd/workflows/**
  - crates/acdd-state/src/git_ops/**
  - tests/**
symbols:
  - current_scope_tree
  - engine_managed_paths
statement: 'Remember current_scope_tree excludes active spec_path via engine_managed_paths by design, and verify callers under tests/*.rs before demanding #[cfg(test)] on library test hooks.'
status: active
evidence:
  - AR-005-typed-graph-core-linker-traits-and-idiomatic-cleanup
```

### rule: docs-and-website-coevolution
```yaml
scope:
  - AGENTS.md
  - docs/AGENTS.md
  - website/**
  - skills/**
statement: Whenever changing user-facing CLI/MCP commands, workflows, or acdd.yaml config, update docs/reference/, skills/, and website/pages/*.md.in together and pass docs check, validate, and ./website/build.sh --check.
status: active
evidence:
  - AR-006-acdd-spec-crate-and-workflow-cutover
  - UX-004-mcp-tool-surface-consolidation
```

### rule: blueprint-consumer-census-before-start
```yaml
scope:
  - AGENTS.md
  - skills/contract-planning/SKILL.md
  - .acdd/workflows/default.yaml
statement: 'Run a workspace-wide code_map_impact and test/lint-caller census (tests/**, .acdd/lint/, docs/) before blueprint_synthesis submit so every affected consumer sits in an admitted task scope.'
status: active
evidence:
  - AR-007-host-sqlite-engine-isolation-and-workspace-facade
  - skills/contract-planning/SKILL.md
```

### rule: strict-contract-scope-and-no-unreviewed-integration-code
```yaml
scope:
  - AGENTS.md
  - skills/contract-planning/SKILL.md
  - skills/close-review-findings/SKILL.md
statement: 'Never fold out-of-contract patches or new milestones into an active build to save a review cycle, and never add unreviewed behavior changes as integration glue; split into its own task or review gate.'
status: active
evidence:
  - AC-011-governance-enforcement-and-review-loop-integrity
  - skills/contract-planning/SKILL.md
```

### rule: review-proportionality-and-closed-acceptance-bounds
```yaml
scope:
  - AGENTS.md
  - skills/close-review-findings/SKILL.md
  - .acdd/workflows/**
statement: Reject only real Class A/B contract defects; reserve kind architectural_drift for blueprint changes needing rearchitect and use kind defect for code-level AC fixes so they route straight to build.
status: active
evidence:
  - RETRO-008 (LN-005)
  - RETRO-009 (AR-008)
  - RETRO-010 (AR-009)
```

### rule: parallel-disjoint-slices-for-wide-tasks
```yaml
scope:
  - AGENTS.md
  - skills/acdd/SKILL.md
  - .acdd/workflows/**
statement: Partition wide multi-crate or >15-file tasks into disjoint parallel subtasks instead of one overloaded builder, and size max_net_loc from actual consumer/callable counts rather than flat caps.
status: active
evidence:
  - RETRO-009 (AR-008)
  - RETRO-011 (LS-007)
```

### rule: pre-handoff-retrospective-and-dedicated-coordinator
```yaml
scope:
  - AGENTS.md
  - .acdd/workflows/**
  - docs/memories/**
statement: Run a dedicated coordinator agent through handoff and always write the pre-handoff retrospective to primary docs/memories/.retro/<workflow>/ before submitting handoff.
status: active
evidence:
  - RETRO-005 (LS-005)
  - RETRO-006 (hotfix-lazy-scope-admission)
  - RETRO-007 (hotfix-language-module-fmt)
```
