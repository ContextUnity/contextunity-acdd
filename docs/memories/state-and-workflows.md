---
id: MEM-003
title: State Engine, Workflow SPI, and Spec Discovery Memory
spec: memories
status: active
owners:
  - crates/acdd-core/src/config/**
  - crates/acdd-core/src/ports/**
  - crates/acdd-spec/src/**
  - crates/acdd-state/src/**
  - src/state_bridge/**
---

# State Engine, Workflow SPI, and Spec Discovery

### rule: polish-subsystem-sweep-and-live-smoke
```yaml
scope:
  - skills/close-review-findings/SKILL.md
  - crates/acdd-state/src/**
  - src/state_bridge/**
statement: When fixing isolation, cache, visibility, or ranking defects, sweep all equivalent aggregation, fallback, cache-key (with config/schema discriminators), and derived views behind one owner and run a live CLI/MCP smoke check.
status: active
evidence:
  - AC-006-universal-repository-memory-synthesis
  - docs/adr/0015-retrospective-memory-and-diff-aware-context.md
```

### rule: zero-legacy-shims-and-strict-schemas
```yaml
scope:
  - crates/acdd-core/src/**
  - crates/acdd-spec/src/**
  - crates/acdd-state/src/workflow/**
statement: Remove deprecated keys, flags, and fallback wrappers cleanly via serde(deny_unknown_fields), Clap, and SchemaDef instead of compatibility shims or hardcoding spec, field, or repo-path literals in engine crates.
status: active
evidence:
  - AR-006-acdd-spec-crate-and-workflow-cutover
  - docs/adr/0015-retrospective-memory-and-diff-aware-context.md
```

### rule: verify-before-submit-readonly-freshness-and-env-scrub
```yaml
scope:
  - crates/acdd-state/src/usecases/verify/**
  - crates/acdd-state/src/usecases/submit/**
  - crates/acdd-state/src/runner/**
  - src/state_bridge/**
symbols:
  - observe_freshness
statement: Enforce explicit verify before submit (TASK_PROOF_UNOBSERVED), keep observe_freshness strictly read-only without phantom index_generation bumps or broken-worktree fallbacks, and scrub ACDD_*/GIT_*/TRACEPARENT in child spawns.
status: active
evidence:
  - AR-005-typed-graph-core-linker-traits-and-idiomatic-cleanup
  - AR-003-unified-lint-engine-and-documentation-profile
```

### rule: walkdir-depth-zero-dotdir-collection-roots
```yaml
scope:
  - src/state_bridge/**
  - crates/acdd-spec/src/discovery.rs
  - crates/acdd-core/src/config/**
symbols:
  - compute_specs_digest
  - collect_workspace_specs
statement: Guard directory-ignore predicates (SpecConfig.is_ignored_dir_name / .*) with WalkDir depth > 0 while keeping symlink rejection at depth 0 so dot-dir collections (.retro) scan cleanly while .processed/ stays skipped.
status: active
evidence:
  - docs/adr/0015-retrospective-memory-and-diff-aware-context.md
  - src/state_bridge/common.rs
```

### rule: cascade-reopen-and-worktree-validate-fallback
```yaml
scope:
  - crates/acdd-state/src/machine/schedule.rs
  - crates/acdd-state/src/validate.rs
  - crates/acdd-state/src/usecases/verify/**
symbols:
  - is_task_claimed_unfinished
  - handle_verify_with_failure_return
statement: Skip NodeStatus::Stale in is_task_claimed_unfinished to avoid --cascade deadlocks, let validate fall back to worktree state_db on WorkflowSchemaInvalid, and keep interactive acdd verify retries separate from acdd run transitions.
status: active
evidence:
  - AR-006-acdd-spec-crate-and-workflow-cutover
  - UX-003-knapsack-context-rrf-search-and-sql-callers
```

### rule: worktree-binary-isolation-and-verify-safety
```yaml
scope:
  - crates/acdd-state/src/usecases/**
  - .acdd/workflows/default.yaml
  - scripts/check-full-repo.sh
statement: 'Run worktree ./target/debug/acdd whenever code or schemas lead $PATH acdd; never run it for verify run_tests while check_full_repo uses cargo run in the same target/, and clean .acdd/index.db*.'
status: active
evidence:
  - AR-004-agnostic-linker-lint-hygiene-and-modularity-overhaul
  - LS-003-universal-parser-tier1-coverage-and-shell-css-json
  - AR-007-host-sqlite-engine-isolation-and-workspace-facade
```

### rule: preserve-accepted-tree-on-save-none-close
```yaml
scope:
  - crates/acdd-state/src/machine/submit/**
  - crates/acdd-state/src/git_ops/integrate.rs
symbols:
  - close_shard_root
statement: 'Preserve the latest non-zero accepted_tree from completed sibling gates when closing a shard or container via a save: none gate so TASK_NOT_INTEGRATED cannot be bypassed at handoff.'
status: active
evidence:
  - AC-005-unified-swarm-gates-and-peer-board-coordination
  - crates/acdd-state/src/machine/submit/parallel/task_unlock.rs
```

### rule: persisted-workflow-snapshot-cutover-compat
```yaml
scope:
  - crates/acdd-state/src/workflow/schema/**
  - crates/acdd-state/src/sqlite/**
symbols:
  - ResolvedWorkflow
statement: 'Keep workflow YAML config strict (deny_unknown_fields), but normalize legacy keys in ResolvedWorkflow::from_persisted_json across state.sqlite schema upgrades so active runs stay readable.'
status: active
evidence:
  - AC-005-unified-swarm-gates-and-peer-board-coordination
  - crates/acdd-state/src/workflow/schema/mod.rs
```

### rule: owning-worktree-spec-reads-and-fail-closed-scope
```yaml
scope:
  - crates/acdd-state/src/context/slices.rs
  - crates/acdd-state/src/machine/gate/membrane.rs
  - crates/acdd-state/src/usecases/**
symbols:
  - read_spec_readonly
  - plan_extend_scope_with_obs
statement: 'Read specs in read_spec_readonly from the owning worktree (no symlink), fail closed on extend_scope */** widening or unreadable specs, and run verify and submit on the same claimed worktree.'
status: active
evidence:
  - AC-011-governance-enforcement-and-review-loop-integrity
  - crates/acdd-state/src/context/slices.rs
  - crates/acdd-state/src/machine/gate/membrane.rs
```

### rule: lazy-scope-parity-and-save-none-locking
```yaml
scope:
  - crates/acdd-state/src/machine/gate/membrane.rs
  - crates/acdd-state/src/usecases/verify/**
symbols:
  - plan_auto_admit_lazy_scope
  - handle_verify_with_failure_return
statement: Keep ScopeMode::Lazy verify admission aligned with extend-scope reservation checks and acquire git_common_dir repo.lock even for save:none gates to prevent concurrent reservation races.
status: active
evidence:
  - RETRO-005 (LS-005)
  - RETRO-006 (hotfix-lazy-scope-admission)
```

### rule: conventional-deliver-subjects-and-budget-node-id
```yaml
scope:
  - crates/acdd-state/src/usecases/submit/**
  - AGENTS.md
symbols:
  - format_gate_commit_message
statement: Keep conventional acdd(<cursor>) commit subjects with summary in body; always pass --node-id when posting approved_max_net_loc blackboard decisions or submit ignores them.
status: active
evidence:
  - RETRO-005 (LS-005)
  - RETRO-006 (hotfix-lazy-scope-admission)
  - RETRO-007 (hotfix-language-module-fmt)
  - RETRO-008 (LN-005)
```

### rule: explicit-worker-claim-context-and-run-env
```yaml
scope:
  - AGENTS.md
  - crates/acdd-state/src/usecases/**
statement: Always pass explicit --worker on acdd claim, call read-only acdd context instead of re-claiming active nodes, and unset ACDD_RUN (pass --run) when running acdd verify run_tests.
status: active
evidence:
  - RETRO-005 (LS-005)
  - RETRO-006 (hotfix-lazy-scope-admission)
  - RETRO-008 (LN-005)
```

### rule: shared-admission-and-enforcement-predicates
```yaml
scope:
  - crates/acdd-state/src/machine/**
  - crates/acdd-state/src/usecases/**
statement: Share one canonical eligibility predicate between blackboard/scope admission and submit-time enforcement so post-time validation and submit-time evaluation can never drift apart.
status: active
evidence:
  - RETRO-010 (AR-009)
```
