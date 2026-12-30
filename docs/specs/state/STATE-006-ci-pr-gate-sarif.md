---
id: STATE-006-ci-pr-gate-sarif
title: "Stateless acdd ci pr-gate over the code graph, shared OASIS SARIF 2.1.0 formatter, score delta gating, and GitHub Actions template"
spec: contract
status: planned
track: state
binary: acdd
release: "v0.10"
supersedes: []
depends_on:
  - STATE-005-fold-acdd-state-into-root-control-plane
  - CODE-001-standalone-acdd-code-extraction-and-linter-unification
guidance:
  hitl: pro
owners:
  - crates/acdd/src/cli/
  - crates/acdd/src/format/
  - crates/acdd/tests/
  - docs/reference/
  - skills/acdd/
  - website/
invariants:
  - 'INV-CI-GATE-ZERO-DAEMON-AND-SARIF-SSOT: `acdd ci pr-gate` runs statelessly over `acdd-code` (`CodeProviderClient` diff-scoped lint + `score --base <ref>`), emits OASIS SARIF 2.1.0 through one shared `crates/acdd/src/format/` owner reused by `acdd lint --format sarif`, and adds zero new crates or background daemons.'
acceptance_criteria:
  - 'AC-1: `acdd ci pr-gate --base <ref> --format json|markdown|sarif` evaluates diff-scoped architectural/hygiene lints and Cleanliness Score delta against `<ref>`, passes SARIF 2.1.0 schema and Markdown PR-comment tests, and enforces deterministic exit codes (failing strictly on error-severity diff findings or configured score-regression ceilings).'
  - 'AC-2: Reference GitHub Actions PR gate workflow template, `docs/reference/`, `skills/acdd/`, and `website/` are synchronized and pass `acdd validate`, `acdd docs check`, and `./website/build.sh --check`.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# STATE-006: Stateless `acdd ci pr-gate`, shared OASIS SARIF 2.1.0 formatter, and GitHub Actions PR gate (`v0.11`)

`STATE-006` promotes the CI PR gatekeeper from [`STATE-010`](../backlog/STATE-010-incident-ledger-and-ci-pr-gatekeeper.md) into `v0.11` as a stateless control-plane facade over the `acdd-code` graph (`CodeProviderClient`), reusing one shared SARIF 2.1.0 formatter across `acdd ci pr-gate` and `acdd lint` (and ready for future `acdd incidents export` in `STATE-010`).

## Tasks in this milestone

### task: shared-sarif-formatter-and-pr-gate-cli

```yaml
task_ref: shared-sarif-formatter-and-pr-gate-cli
target: "Implement one shared OASIS SARIF 2.1.0 formatter in crates/acdd/src/format/ (reused by acdd ci pr-gate --format sarif and acdd lint --format sarif) and expose stateless acdd ci pr-gate --base <ref> --format json|markdown|sarif over CodeProviderClient diff-scoped lint and score delta with deterministic exit codes"
max_net_loc: 320
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd/src/cli/
  - crates/acdd/src/format/
  - crates/acdd/tests/
invariants:
  - 'INV-CI-GATE-ZERO-DAEMON-AND-SARIF-SSOT'
acceptance_criteria:
  - 'AC-1: SARIF 2.1.0 output, Markdown PR comment, JSON payload, and deterministic exit-code matrix pass table-driven integration tests.'
status: planned
subtasks:
  - subtask_ref: shared-sarif-formatter
    title: "Implement single-owner OASIS SARIF 2.1.0 formatter in crates/acdd/src/format/ and wire --format sarif in acdd lint"
  - subtask_ref: stateless-ci-pr-gate-cli
    title: "Implement acdd ci pr-gate --base <ref> --format json|markdown|sarif over CodeProviderClient diff lint and score delta with deterministic exit-code tests"
```

### task: ci-actions-template-docs-and-website

```yaml
task_ref: ci-actions-template-docs-and-website
target: "Ship reference GitHub Actions PR gate workflow template (SARIF upload + PR summary comment) and synchronize docs/reference/, skills/acdd/, and website/"
max_net_loc: 180
contract_revision: 1
depends_on:
  - shared-sarif-formatter-and-pr-gate-cli
tags:
  - default
scope:
  - docs/reference/
  - skills/acdd/
  - website/
invariants:
  - 'INV-CI-GATE-ZERO-DAEMON-AND-SARIF-SSOT'
acceptance_criteria:
  - 'AC-2: acdd validate, acdd docs check, and ./website/build.sh --check pass cleanly.'
status: planned
subtasks:
  - subtask_ref: actions-template-and-docs-sync
    title: "Add reference GitHub Actions PR gate template and update docs/reference/, skills/acdd/, and website/"
```
