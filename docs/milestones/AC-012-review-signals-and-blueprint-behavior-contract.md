---
id: AC-012-review-signals-and-blueprint-behavior-contract
title: "Review signals in tasks.review context and an enforced blueprint behavior contract (consumers, edge cases, reference patterns, spec audit)"
doc_type: contract
status: planned
depends_on:
  - AC-011-governance-enforcement-and-review-loop-integrity
guidance:
  hitl: pro
owners:
  - crates/acdd-state/src/context/
  - crates/acdd-state/src/workflow/embedded/code.yaml
  - crates/acdd-state/src/workflow/embedded/documentation.yaml
  - crates/acdd-state/src/workflow/inherit.rs
  - crates/acdd-state/src/workflow/schema/
  - crates/acdd-state/src/workflow/validate/
  - crates/acdd-state/src/machine/
  - crates/acdd-state/src/harness.rs
  - crates/acdd-state/src/types/
  - crates/acdd-state/src/usecases/submit/
  - crates/acdd-state/src/usecases/tests.rs
  - crates/acdd-state/src/runner/waves.rs
  - crates/acdd-state/tests/state_integration/
  - src/state_bridge/docs_domain/tests.rs
  - src/cli/
  - src/engine/guide.rs
  - src/mcp/tools/
  - tests/acdd/
  - tests/mcp/harness_contract.rs
  - tests/mcp/context/guide.rs
  - .acdd/workflows/default.yaml
  - docs/adr/0003-unified-profile-graph-and-state-machine.md
  - docs/milestones/README.md
  - docs/reference/
  - skills/
  - website/
  - CHANGELOG.md
  - docs/milestones/AC-012-review-signals-and-blueprint-behavior-contract.md
invariants:
  - 'INV-REVIEW-SIGNALS: tasks.review context reports, for the candidate under review, the per-round production net LOC delta, existing test files modified by the diff with line churn (+added/-removed), and changed paths declared in another task scope, computed by the same owners that measure budgets and scopes.'
  - 'INV-BLUEPRINT-BEHAVIOR-CONTRACT: A blueprint task slice carries non-empty consumers, edge_cases, and reference_patterns, and blueprint_synthesis.review evidence carries a spec_audit verdict; submit fails closed when any is missing.'
  - 'INV-DECLARATIVE-FAIL-ROUTING: Gate rejection routing uses a declarative fail map keyed by schema-defined rejection kinds (supporting per-route target and explicit reset_context, ordered by barrier priority in mode: parallel) rather than hardcoded fail_drift/RejectionKind magic, validated statically against the gate proof schema.'
acceptance_criteria:
  - 'AC-01: GIVEN a task candidate that adds production code across two rejected rounds, modifies an existing test file, and edits a path declared by another task, WHEN the reviewer claims tasks.review, THEN ClaimResp reports each round delta, each modified existing test file with (+added/-removed) line churn, and each foreign-scope path within the claim Tier 1 budget.'
  - 'AC-02: GIVEN a blueprint slice without consumers, edge_cases, or reference_patterns, or a blueprint review without spec_audit, WHEN submitted, THEN submit fails closed naming the missing field; a complete blueprint passes.'
  - 'AC-03: GIVEN a workflow gate with a declarative fail map (e.g. architecture -> { to: rearchitect, reset_context: true }, bugfix -> build) aligned with its proof schema, WHEN acdd validate runs or parallel/leaf review gates reject with different kinds, THEN schema mismatches fail closed at validate time and runtime/barrier routing deterministically follows the declared priority and reset_context policy.'
  - 'AC-04: GIVEN the completed milestone, WHEN acdd validate, acdd docs check, ./website/build.sh --check, and workspace tests run, THEN they pass and guidance that restated these checks shrinks to pointers.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
---

# AC-012: Review signals and blueprint behavior contract

## Goal & Non-goals

**Goal.** Give reviewers the growth and drift signals that the `UX-005` run hid inside long diffs, and turn the blueprint consumer census, edge-case catalog, reference patterns, and spec audit from guidance into a schema the engine enforces.

**Non-goals.**
- Reviewer model-family diversity (operator decision: not required).
- Authenticated operator approval for budget overrides (stays procedural per [AC-011](archive/AC-011-governance-enforcement-and-review-loop-integrity.md)).

## Tasks in this milestone

### task: review-signals-lens

```yaml
task_ref: review-signals-lens
target: "Expose per-round net LOC deltas, modified existing test files (+added/-removed), and foreign-scope writes in tasks.review context, reusing the submit budget measurement and the reserved-scope owner"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-state/src/context/
  - crates/acdd-state/src/usecases/submit/budget.rs
  - crates/acdd-state/src/usecases/submit/mod.rs
  - crates/acdd-state/src/machine/schedule.rs
  - src/state_bridge/docs_domain/tests.rs
  - crates/acdd-state/tests/state_integration/usecases_queries_lifecycle.rs
  - tests/acdd/claim_knapsack_and_sql_callers.rs
  - tests/acdd/spec_schemas/paths.rs
  - docs/reference/tasks.md
status: planned
subtasks:
  - subtask_ref: review-signals
    title: "Compute and render the three review signals inside the Tier 1 claim budget"
```

- **Wave**: `0` | **Budget**: `~150` net prod LOC.

### task: blueprint-behavior-contract

```yaml
task_ref: blueprint-behavior-contract
target: "Require consumers, edge_cases, and reference_patterns in blueprint task slices and a spec_audit verdict in blueprint review evidence, then shrink the guidance that restates them"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-state/src/workflow/embedded/code.yaml
  - crates/acdd-state/tests/state_integration/profile.rs
  - crates/acdd-state/tests/state_integration/usecases_e2e.rs
  - tests/acdd/verification_and_git.rs
  - skills/
  - docs/reference/workflows.md
  - website/
  - CHANGELOG.md
status: planned
subtasks:
  - subtask_ref: schema-required-fields
    title: "Make the slice fields and spec_audit required in the embedded code workflow proof schemas"
  - subtask_ref: guidance-shrink
    title: "Keep blueprint_synthesis focused on canonical owners, layer boundaries, DAG, scopes, and budgets; replace restatements with pointers and reconcile docs and website"
```

- **Wave**: `0` (disjoint from `review-signals-lens` except `crates/acdd-state/tests/state_integration/`, split by matrix file) | **Budget**: `~80` net prod LOC.

### task: declarative-fail-routing

```yaml
task_ref: declarative-fail-routing
target: "Replace hardcoded fail_drift and two-variant RejectionKind magic with a declarative fail route map keyed by proof-schema rejection kinds (with explicit target gate, optional reset_context, and priority order for mode: parallel barriers)"
contract_revision: 1
depends_on:
  - blueprint-behavior-contract
  - review-signals-lens
tags:
  - default
scope:
  - crates/acdd-state/src/workflow/schema/
  - crates/acdd-state/src/workflow/validate/
  - crates/acdd-state/src/workflow/inherit.rs
  - crates/acdd-state/src/workflow/embedded/code.yaml
  - crates/acdd-state/src/workflow/embedded/documentation.yaml
  - crates/acdd-state/src/machine/
  - crates/acdd-state/src/harness.rs
  - crates/acdd-state/src/types/
  - crates/acdd-state/src/usecases/submit/mod.rs
  - crates/acdd-state/src/usecases/tests.rs
  - crates/acdd-state/src/context/markdown.rs
  - crates/acdd-state/src/context/tiers.rs
  - crates/acdd-state/src/context/types.rs
  - crates/acdd-state/src/context/tests.rs
  - crates/acdd-state/src/runner/waves.rs
  - crates/acdd-state/tests/state_integration/
  - src/cli/
  - src/engine/guide.rs
  - src/mcp/tools/
  - tests/acdd/
  - tests/mcp/harness_contract.rs
  - tests/mcp/context/guide.rs
  - .acdd/workflows/default.yaml
  - docs/adr/0003-unified-profile-graph-and-state-machine.md
  - docs/milestones/README.md
  - docs/reference/
  - skills/acdd/
  - website/
status: planned
subtasks:
  - subtask_ref: declarative-fail-map-schema-and-validation
    title: "Support scalar fail: <gate> or ordered fail: { <kind>: <gate> | { to, reset_context? } } in GateDef and validate route keys against proof rejection schemas"
  - subtask_ref: runtime-and-barrier-route-dispatch
    title: "Route leaf and mode: parallel barrier rejections via the declared fail map and priority order, retiring hardcoded fail_drift/RejectionKind magic in code.yaml and .acdd/workflows/default.yaml"
```

- **Wave**: `1` | **Budget**: `~250` net prod LOC.
