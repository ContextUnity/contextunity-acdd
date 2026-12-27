---
id: SC-001-guard-pdp-policy-diff-and-provenance
title: "Guard PDP Policy, Diff Checks, and Output Provenance"
spec: contract
status: cancelled
cancellation_reason: "superseded by SEC-001, CODE-001, SEC-010"
depends_on:
  - AR-010-lint-crate-and-subsystem-registry
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/symbols/search/
  - crates/acdd-index/src/reader/
  - src/mcp/tools/code_tools/
  - tests/
  - docs/reference/
invariants:
  - 'INV-GUARD-CORE-PURE: Guard policy types, taint classes, SandboxProvider port traits, and PDP decisions live in acdd-core without SQLite, network, or VMM dependencies.'
  - 'INV-GUARD-DIFF-LINT-OWNER: Diff security contracts live in acdd-lint and evaluators extend acdd-index/src/db/lint/ instead of creating a parallel linter.'
  - 'INV-GUARD-PROVENANCE-MARKED: Outputs from untrusted_external sources carry trust classification and sanitize invisible Unicode or hidden HTML comments.'
acceptance_criteria:
  - 'AC-1: acdd-core defines closed GuardVerdict, TaintClass (trusted, untrusted_external, untrusted_workspace), and deterministic PDP evaluation.'
  - 'AC-2: acdd-lint contracts and acdd-index/src/db/lint/ evaluators flag hidden Unicode (U+E0000 tags, zero-width, bidi), unapproved control-plane modifications, and risky skill patterns (obfuscation, bypass phrases like ACDD_HOOKS=off, dangerous shell commands) in guard.diff and skills/ checks.'
  - 'AC-3: acdd_read and acdd_search sanitize or visibly mark invisible characters and attach provenance markers for untrusted_external content.'
required_skills:
  - acdd
  - agent-instructions
repositories: []
linked_to: []
---

# `SC-001`: Guard PDP Policy, Diff Checks, and Output Provenance

Deferred security foundation for the `guard` v4 design (lightweight `process` sandbox default, opt-in `microvm` later).

### task: guard-core-policy-and-pdp

```yaml
task_ref: guard-core-policy-and-pdp
target: "Define closed guard policy, verdict, and split TaintClass types with deterministic pure PDP evaluation in acdd-core"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/guard/
  - crates/acdd-core/src/lib.rs
  - tests/core.rs
  - docs/reference/configuration.md
invariants:
  - 'INV-GUARD-CORE-PURE'
acceptance_criteria:
  - 'AC-1: PDP evaluates allow, ask, and deny deterministically with split untrusted_external vs untrusted_workspace taint.'
status: planned
subtasks:
  - subtask_ref: guard-types-and-taint-classes
    title: "Add GuardVerdict, GuardEffect, and split TaintClass enums in acdd-core"
  - subtask_ref: guard-pdp-evaluator
    title: "Implement pure deterministic PDP evaluation with floor-rule precedence"
```

### task: guard-diff-and-unicode-lint

```yaml
task_ref: guard-diff-and-unicode-lint
target: "Add guard.diff contracts in acdd-lint and evaluators in acdd-index/src/db/lint/ for hidden Unicode, unapproved control-plane edits, and static skill scanning"
contract_revision: 1
depends_on:
  - guard-core-policy-and-pdp
tags:
  - default
scope:
  - crates/acdd-lint/src/
  - crates/acdd-index/src/db/lint/
  - tests/core.rs
  - docs/reference/lint-rule-recipes.md
invariants:
  - 'INV-GUARD-DIFF-LINT-OWNER'
acceptance_criteria:
  - 'AC-2: Hidden Unicode tags, zero-width, bidi controls, control-plane edits, and risky patterns in skills/**/SKILL.md and skills/**/scripts/* (hidden HTML comments, obfuscated blobs, dangerous shell commands, ACDD_HOOKS=off / bypass phrases) produce typed findings through acdd-lint contracts and acdd-index evaluators.'
status: planned
subtasks:
  - subtask_ref: guard-diff-lint-contracts
    title: "Add guard.diff and skill-scan finding contracts and rule definitions in acdd-lint"
  - subtask_ref: hidden-unicode-and-control-plane-evaluators
    title: "Implement hidden Unicode, control-plane diff, and static skill-scan evaluators in acdd-index/src/db/lint/"
```

### task: output-sanitization-and-provenance

```yaml
task_ref: output-sanitization-and-provenance
target: "Sanitize invisible Unicode/HTML comments and attach trust-class provenance markers on acdd_read and acdd_search outputs"
contract_revision: 1
depends_on:
  - guard-core-policy-and-pdp
tags:
  - default
scope:
  - crates/acdd-index/src/reader/
  - crates/acdd-index/src/db/symbols/search/
  - src/mcp/tools/code_tools/
  - tests/mcp.rs
  - docs/reference/mcp-tools.md
invariants:
  - 'INV-GUARD-PROVENANCE-MARKED'
acceptance_criteria:
  - 'AC-3: Reader and search outputs strip or reveal invisible characters and mark untrusted_external content with source provenance.'
status: planned
subtasks:
  - subtask_ref: invisible-char-and-comment-sanitizer
    title: "Sanitize invisible Unicode and surface hidden HTML comments in reader and search outputs"
  - subtask_ref: provenance-spotlighting-markers
    title: "Attach trust-class provenance markers to untrusted_external read and search results"
```
