---
id: AC-012-review-signals-and-blueprint-behavior-contract
title: "Review signals in tasks.review context and an enforced blueprint behavior contract (consumers, edge cases, reference patterns, spec audit)"
doc_type: contract
status: active
depends_on:
  - AC-011-governance-enforcement-and-review-loop-integrity
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/ports.rs
  - crates/acdd-state/src/context/
  - crates/acdd-state/src/git_ops/
  - crates/acdd-state/src/usecases/queries.rs
  - crates/acdd-state/src/workflow/embedded/base.yaml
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
  - src/state_bridge/code_domain/
  - src/state_bridge/docs_domain/
  - src/cli/
  - src/engine/guide.rs
  - src/mcp/tools/
  - tests/acdd/
  - tests/mcp/
  - .acdd/lint/rules.yaml
  - .acdd/workflows/default.yaml
  - docs/adr/0003-unified-profile-graph-and-state-machine.md
  - docs/adr/0004-domain-provider-spi-and-plugin-tools.md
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
  - 'INV-DOMAIN-AGNOSTIC-CONTEXT-LENSES: Domain-specific claim context signals (including code.review_signals) are materialized exclusively through DomainProvider::provide_context declared via gate context: [<domain>.<lens>] in workflow YAML; acdd-state never hardcodes code/test/review signal computation in core context assembly, enforced by .acdd/lint/rules.yaml.'
  - 'INV-PARALLEL-SIBLING-CLAIM-AND-NEXT: acdd next reports all leaf Ready gates recursively including children of mode: parallel containers, and check_task_scope_overlap never rejects concurrent claims by sibling gates within the same mode: parallel task container.'
  - 'INV-NO-HARDCODED-REVIEW-PROOF-KIND: ProofKind contains only execution primitives (None, Command, Call); structured review/approval verdicts are expressed declaratively via CustomSchema proofs (proofs.review in base.yaml/code.yaml) with zero ProofKind::Review or legacy shims.'
acceptance_criteria:
  - 'AC-01: GIVEN a task candidate that adds production code across two rejected rounds, modifies an existing test file, and edits a path declared by another task, WHEN the reviewer claims tasks.review, THEN ClaimResp reports each round delta, each modified existing test file with (+added/-removed) line churn, and each foreign-scope path within the claim Tier 1 budget.'
  - 'AC-02: GIVEN a blueprint slice without consumers, edge_cases, or reference_patterns, or a blueprint review without spec_audit, WHEN submitted, THEN submit fails closed naming the missing field; a complete blueprint passes.'
  - 'AC-03: GIVEN a workflow gate with a declarative fail map (e.g. architecture -> { to: rearchitect, reset_context: true }, bugfix -> build) aligned with its proof schema, WHEN acdd validate runs or parallel/leaf review gates reject with different kinds, THEN schema mismatches fail closed at validate time and runtime/barrier routing deterministically follows the declared priority and reset_context policy.'
  - 'AC-04: GIVEN the completed milestone, WHEN acdd validate, acdd docs check, ./website/build.sh --check, and workspace tests run, THEN they pass and guidance that restated these checks shrinks to pointers.'
  - 'AC-05: GIVEN code.yaml declaring context: [..., code.review_signals] on tasks.review and a non-code workflow without code.review_signals, WHEN claims assemble context, THEN CodeDomainProvider::provide_context materializes review_signals only where declared, acdd-state has zero hardcoded review/code signal logic, ADR 0004/docs/website document the DomainProvider lens contract, and .acdd/lint/rules.yaml enforces it.'
  - 'AC-06: GIVEN a task with Ready leaf gates inside a mode: parallel container (e.g. review.impl_review and review.arch_review), WHEN acdd next runs and both siblings claim concurrently, THEN acdd next lists both Ready leaf gates and both sibling claims succeed without TASK_SCOPE_CONFLICT.'
  - 'AC-07: GIVEN ProofKind::Review retired with zero legacy shims and review expressed as a declarative CustomSchema proof (proofs.review) with rejection_kinds and fail routing, WHEN workflows validate and review gates submit pass/reject across CLI, MCP, and state integration tests, THEN all checks pass and legacy proof: review fails closed.'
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
status: completed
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
status: completed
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
status: completed
subtasks:
  - subtask_ref: declarative-fail-map-schema-and-validation
    title: "Support scalar fail: <gate> or ordered fail: { <kind>: <gate> | { to, reset_context? } } in GateDef and validate route keys against proof rejection schemas"
  - subtask_ref: runtime-and-barrier-route-dispatch
    title: "Route leaf and mode: parallel barrier rejections via the declared fail map and priority order, retiring hardcoded fail_drift/RejectionKind magic in code.yaml and .acdd/workflows/default.yaml"
```

- **Wave**: `1` | **Budget**: `~250` net prod LOC.

### task: declarative-code-review-signals-lens

```yaml
task_ref: declarative-code-review-signals-lens
target: "Move review_signals out of acdd-state core into CodeDomainProvider::provide_context as declarative context lens code.review_signals (declared in code.yaml), pass only domain-agnostic graph metadata via DomainContextReq, add .acdd/lint/rules.yaml enforcement, and document the lens contract in ADR 0004, docs, and website"
contract_revision: 1
depends_on:
  - declarative-fail-routing
tags:
  - default
scope:
  - crates/acdd-core/src/ports.rs
  - crates/acdd-state/src/context/
  - crates/acdd-state/src/git_ops/
  - crates/acdd-state/src/usecases/submit/budget.rs
  - crates/acdd-state/src/usecases/submit/mod.rs
  - crates/acdd-state/src/workflow/embedded/code.yaml
  - src/state_bridge/code_domain/
  - src/state_bridge/docs_domain/
  - crates/acdd-state/tests/state_integration/usecases_queries_lifecycle.rs
  - crates/acdd-state/tests/state_integration/profile.rs
  - crates/acdd-state/tests/state_integration/validate.rs
  - crates/acdd-state/tests/state_integration/usecases_e2e.rs
  - tests/acdd/
  - tests/mcp/harness_contract.rs
  - .acdd/lint/rules.yaml
  - .acdd/workflows/default.yaml
  - docs/adr/0004-domain-provider-spi-and-plugin-tools.md
  - docs/reference/workflows.md
  - docs/reference/tasks.md
  - website/
status: planned
subtasks:
  - subtask_ref: code-review-signals-domain-lens
    title: "Move review_signals computation to CodeDomainProvider::provide_context('review_signals'), wire context: [..., code.review_signals] in code.yaml, and remove hardcoded ProofKind::Review dispatch from acdd-state"
  - subtask_ref: lens-docs-and-lint-rule
    title: "Document DomainProvider context lenses in ADR 0004, reference docs, and website, and add an architectural lint rule in .acdd/lint/rules.yaml preventing domain-specific context logic in acdd-state"
```

- **Wave**: `2` (disjoint from `parallel-next-and-sibling-claim-fixes`) | **Budget**: `~220` net prod LOC.

### task: parallel-next-and-sibling-claim-fixes

```yaml
task_ref: parallel-next-and-sibling-claim-fixes
target: "Make acdd next recursively return Ready leaf gates inside nested mode: parallel containers and allow sibling gates within the same mode: parallel task container to claim concurrently without TASK_SCOPE_CONFLICT"
contract_revision: 1
depends_on:
  - declarative-fail-routing
tags:
  - default
scope:
  - crates/acdd-state/src/usecases/queries.rs
  - crates/acdd-state/src/machine/schedule.rs
  - crates/acdd-state/src/machine/claim.rs
  - crates/acdd-state/tests/state_integration/machine/schedule_claim_verify.rs
  - crates/acdd-state/tests/state_integration/roadmap_query_waves.rs
status: planned
subtasks:
  - subtask_ref: next-recursive-ready-gates
    title: "Return Ready leaf gates inside nested mode: parallel containers from handle_next"
  - subtask_ref: parallel-sibling-claim-no-self-conflict
    title: "Allow concurrent claims by sibling gates within the same mode: parallel task container without TASK_SCOPE_CONFLICT"
```

- **Wave**: `2` (disjoint from `declarative-code-review-signals-lens`) | **Budget**: `~120` net prod LOC.

### task: retire-proof-kind-review

```yaml
task_ref: retire-proof-kind-review
target: "Retire hardcoded ProofKind::Review with zero legacy shims, express review declaratively via CustomSchema proofs (proofs.review in base.yaml/code.yaml/documentation.yaml), unify submit/review_cycles/CLI/MCP/tests/docs, and enforce pure execution-only ProofKind in .acdd/lint/rules.yaml"
contract_revision: 1
depends_on:
  - declarative-code-review-signals-lens
  - parallel-next-and-sibling-claim-fixes
tags:
  - default
scope:
  - crates/acdd-state/src/
  - crates/acdd-state/tests/state_integration/
  - src/cli/
  - src/engine/guide.rs
  - src/mcp/tools/
  - tests/acdd/
  - tests/mcp/
  - .acdd/lint/rules.yaml
  - .acdd/workflows/default.yaml
  - docs/
  - skills/
  - website/
status: planned
subtasks:
  - subtask_ref: declarative-review-custom-schema
    title: "Remove ProofKind::Review and replace with declarative proofs.review CustomSchema in embedded workflows and default.yaml, failing closed on legacy proof: review"
  - subtask_ref: unify-submit-cli-mcp-docs-lint
    title: "Unify submit validation, review_cycles, CLI/MCP submit surfaces, tests, docs/skills/website, and add a lint rule keeping ProofKind domain-agnostic"
```

- **Wave**: `3` | **Budget**: `~350` net prod LOC.
