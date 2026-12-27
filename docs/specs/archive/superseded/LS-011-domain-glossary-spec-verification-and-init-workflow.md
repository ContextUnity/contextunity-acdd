---
id: LS-011-domain-glossary-spec-verification-and-init-workflow
title: "Domain glossary spec schema, code-map/lint verification, and glossary onboarding workflow"
spec: contract
status: cancelled
cancellation_reason: "superseded by CODE-011"
depends_on: []
guidance:
  hitl: pro
owners:
  - crates/acdd-spec/src/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/reader/
  - crates/acdd-state/src/workflow/
  - src/state_bridge/
  - crates/acdd-state/tests/
  - tests/acdd/
  - tests/query_context/
  - docs/reference/
  - docs/milestones/
  - skills/acdd/SKILL.md
  - website/pages/
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-GLOSSARY-SPEC-REUSE: Glossary specs reuse `SpecSchemaDef` (`acdd-spec`) and existing `symbols` item resolution (`src/state_bridge/spec_collection.rs`) without introducing a parallel schema format or shadow parser (`INV-SINGLE-OWNER`).'
  - 'INV-GLOSSARY-BOUNDED-SCOPE: Glossary term checks and `pre_edit_shield` projections match only the edited file''s declared bounded-context `scope` and never leak unrelated contexts.'
  - 'INV-GLOSSARY-WORKFLOW-SEPARATE: The embedded `glossary_init` workflow is standalone and does not alter `acdd init` behavior.'
acceptance_criteria:
  - 'AC-1: Embedded `glossary` Spec schema (`crates/acdd-spec/src/embedded/glossary.yaml`, registered in `crates/acdd-spec/src/schema.rs`) validates bounded-context glossary documents declaring `### term: <canonical_name>` items with `context`, `definition`, `scope`, optional `symbols`, and optional `aliases_forbidden`, failing closed on unknown fields, empty item refs, or missing required properties via `acdd validate`.'
  - 'AC-2: `acdd docs check` resolves every declared `symbols` reference in glossary terms through the existing `spec_collection.rs` / code-map owner and reports stale, renamed, or missing symbol anchors with file and line diagnostics.'
  - 'AC-3: A configurable glossary term-drift lint rule flags `aliases_forbidden` occurrences in public symbol declarations and admitted docs inside the owning bounded context''s `scope`, emitting an actionable fix hint naming the canonical term and zero findings outside that context.'
  - 'AC-4: `pre_edit_shield` surfaces compact canonical terms scoped to the edited file''s bounded context within the existing shield byte budget without dropping higher-priority `inv=` / `callers=` entries.'
  - 'AC-5: Embedded `glossary_init` workflow (`crates/acdd-state/src/workflow/embedded/glossary_init.yaml`, registered in `crates/acdd-state/src/workflow/inherit.rs`) passes `acdd validate --workflow glossary_init`, materializes the declared discovery/authoring/verification gate graph under `acdd start --workflow glossary_init`, and fails closed at the verification gate when the glossary spec fails `acdd validate` or `acdd docs check`.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# LS-011: Domain glossary spec schema, code-map/lint verification, and glossary onboarding workflow

Agents drift into synonymous naming (`TaskRecord` vs `GateNode` vs `WorkItem`) across tasks and documentation when ubiquitous-language terms exist only as passive prose. This milestone turns DDD bounded-context glossaries into a validated declarative Spec reused by `acdd validate`, `acdd docs check`, `acdd lint`, `pre_edit_shield`, and an embedded `glossary_init` onboarding workflow. It sits alongside `LS-010` in `v0.11.0`, where those same canonical terms can link to OpenAPI, SQL, and Protobuf contract schemas without changing the glossary spec format.

## Tasks in this milestone

### task: glossary-spec-schema-and-validation

```yaml
task_ref: glossary-spec-schema-and-validation
target: "Add embedded declarative glossary spec schema and verify term symbols anchors through existing spec_collection resolution"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-spec/src/embedded/glossary.yaml
  - crates/acdd-spec/src/schema.rs
  - crates/acdd-spec/src/validate.rs
  - crates/acdd-index/src/db/lint/docs_lint.rs
  - src/state_bridge/spec_collection.rs
  - tests/acdd/
invariants:
  - 'INV-GLOSSARY-SPEC-REUSE: Reuse `SpecSchemaDef` and `src/state_bridge/spec_collection.rs` `symbols` resolution rather than adding a parallel glossary parser or field name.'
acceptance_criteria:
  - 'AC-1: `acdd validate` validates embedded `glossary` specs and fails closed on unknown fields, empty `### term:` refs, missing `context`/`definition`/`scope`, or malformed `scope` patterns.'
  - 'AC-2: `acdd docs check` flags dangling or renamed `symbols` declared in glossary terms.'
status: planned
subtasks:
  - subtask_ref: embedded-glossary-schema
    title: "Add embedded glossary.yaml SpecSchemaDef and register it in crates/acdd-spec/src/schema.rs"
  - subtask_ref: glossary-symbol-verification
    title: "Reuse spec_collection.rs symbols resolution to verify glossary anchors in docs_lint"
```

### task: glossary-lint-and-shield-context

```yaml
task_ref: glossary-lint-and-shield-context
target: "Detect forbidden synonym drift in scoped public symbols/docs and surface bounded-context glossary terms in pre_edit_shield"
contract_revision: 1
depends_on:
  - glossary-spec-schema-and-validation
tags:
  - default
scope:
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/reader/shields.rs
  - tests/query_context/
invariants:
  - 'INV-GLOSSARY-BOUNDED-SCOPE: Term-drift lint findings and shield terms stay strictly confined to the bounded context owning the target file.'
acceptance_criteria:
  - 'AC-3: Glossary drift rule flags `aliases_forbidden` in public symbols and admitted docs inside the context `scope` with a canonical-term fix hint and zero cross-context false positives.'
  - 'AC-4: `pre_edit_shield` appends compact bounded-context glossary terms inside the existing byte budget without evicting `inv=` or `callers=`.'
status: planned
subtasks:
  - subtask_ref: glossary-alias-lint-rule
    title: "Add scoped term-drift lint rule and fix/pass/skip eval fixtures"
  - subtask_ref: shield-glossary-terms
    title: "Project compact bounded-context glossary terms into pre_edit_shield"
```

### task: glossary-init-workflow-and-docs

```yaml
task_ref: glossary-init-workflow-and-docs
target: "Ship embedded glossary_init workflow and update reference docs, skill, and website pages"
contract_revision: 1
depends_on:
  - glossary-spec-schema-and-validation
tags:
  - default
scope:
  - crates/acdd-state/src/workflow/embedded/glossary_init.yaml
  - crates/acdd-state/src/workflow/inherit.rs
  - crates/acdd-state/tests/state_integration/
  - docs/reference/workflows.md
  - docs/reference/configuration.md
  - skills/acdd/SKILL.md
  - website/pages/
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-GLOSSARY-WORKFLOW-SEPARATE: Standalone `glossary_init` workflow leaves `acdd init` unchanged.'
acceptance_criteria:
  - 'AC-5: `acdd validate --workflow glossary_init` passes, `acdd start --workflow glossary_init` builds the declared discovery/authoring/verification gate graph, and the verification gate fails closed on an invalid glossary spec.'
status: planned
subtasks:
  - subtask_ref: embedded-glossary-init-workflow
    title: "Author embedded glossary_init.yaml, register in inherit.rs, and verify graph + fail-closed gate in state_integration"
  - subtask_ref: glossary-docs-and-website
    title: "Document glossary spec schema, lint rule, and glossary_init workflow in reference docs, skill, and website"
```
