---
id: AC-014-graph-anchored-incident-ledger
title: "Graph-anchored incident ledger, pre-edit warnings, and hotfix bridge"
doc_type: contract
status: planned
depends_on:
  - AR-010-lint-crate-and-subsystem-registry
guidance:
  hitl: pro
owners:
  - .acdd/specs/
  - crates/acdd-core/src/
  - crates/acdd-spec/src/
  - crates/acdd-index/src/
  - crates/acdd-state/src/
  - src/
  - tests/
  - docs/incidents/
  - docs/reference/
  - docs/AGENTS.md
  - skills/acdd/
  - website/
  - acdd.yaml
  - ROADMAP.md
  - CHANGELOG.md
  - docs/milestones/AC-014-graph-anchored-incident-ledger.md
invariants:
  - 'INV-INCIDENT-SELF-CONTAINED: Every incident document under `docs/incidents/` carries its own symptom, minimal reproduction, `origin_commit_sha`, and optional `origin_run_id` inline; it never relies on ephemeral `blackboard` row IDs that are pruned on `handoff` (`ON DELETE CASCADE`).'
  - 'INV-INCIDENT-GRAPH-ANCHORED: `affected_paths`, `affected_symbols`, and optional `broken_invariant` on open incidents resolve through the `acdd-index` code map and document linker so `pre_edit_shield` surfaces open incidents on touched files/symbols and `acdd docs check` flags stale anchors whose symbols changed or disappeared.'
  - 'INV-INCIDENT-CAPTURE-DECOUPLED: Filing an incident never requires assigning a destination milestone or task (`routed_to` is optional at capture); closing an incident records a typed `prevention` disposition (`regression_test | lint_rule | invariant | memory | none`) and archives the file under `docs/incidents/archive/`.'
acceptance_criteria:
  - 'AC-01: GIVEN `.acdd/specs/incident.yaml` and `specs.incidents` configured in `acdd.yaml`, WHEN a developer or agent runs `acdd draft incidents <slug>` and `acdd validate`, THEN a schema-valid `INC-NNN-<slug>.md` document is created under `docs/incidents/` with self-contained fields (`severity`, `status`, `origin_source`, `origin_commit_sha`, `affected_paths`, `affected_symbols`, `broken_invariant`, `routed_to`, `prevention`) and zero references to pruned blackboard IDs.'
  - 'AC-02: GIVEN an open incident anchored to a file or symbol in `docs/incidents/`, WHEN any agent invokes `acdd_read` or `code_map_inspect` on that file or symbol, THEN `pre_edit_shield` includes `open_incidents=INC-NNN (...)` in its response; WHEN the anchored symbol is deleted or renamed without updating the incident, THEN `acdd docs check` reports a stale-anchor diagnostic.'
  - 'AC-03: GIVEN an open `INC-NNN` document, WHEN `acdd start --incident INC-NNN --workflow hotfix` runs, THEN ACDD initializes a scoped hotfix run pre-populated from `affected_paths` and the incident reproduction context, and `handoff` automatically archives the incident into `docs/incidents/archive/` with the fixing commit SHA and required `prevention` disposition.'
  - 'AC-04: GIVEN a run with unresolved `findings` or `deferred` blackboard items before `integration_review`, WHEN `findings_triage` evaluates the run, THEN it blocks handoff until every open item is either closed with evidence, promoted to a self-contained `INC-NNN` file or milestone task, or explicitly dropped with a reason.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
---

# AC-014: Graph-anchored incident ledger, pre-edit warnings, and hotfix bridge

Because `archive_and_prune_run` deletes active `runs` rows on `handoff` (`ON DELETE CASCADE`), `blackboard` messages are ephemeral by design. Storing deferred bugs only on the blackboard loses them between runs, while dumping every unplanned bug into a single monolith backlog file creates merge conflicts across parallel worktrees and misses bugs discovered outside active runs (manual CLI use, CI failures, or external webhooks).

This milestone turns bugs and deferred defects into first-class, code-graph-anchored repository artifacts (`docs/incidents/INC-NNN-*.md`) validated by `acdd-spec`, surfaced automatically by `acdd-index` when an agent prepares to edit affected code, and directly executable via `hotfix` workflows.

## Tasks in this milestone

### task: incident-spec-schema-and-draft

```yaml
task_ref: incident-spec-schema-and-draft
target: "Author the reusable .acdd/specs/incident.yaml universal spec schema, register specs.incidents in acdd.yaml, and prove acdd draft incidents and acdd validate reject missing self-contained origin/repro fields or invalid prevention dispositions on close"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - .acdd/specs/
  - acdd.yaml
  - docs/incidents/
  - docs/reference/
  - tests/acdd/
  - website/
status: planned
```

- **Wave**: `0` | **Budget**: `~150` net prod LOC (primarily schema, tests, and documentation). Keeps `roadmap: false` and archives closed incidents under `docs/incidents/archive/` so `docs/incidents/` contains only open items.

### task: incident-graph-anchors-and-shield

```yaml
task_ref: incident-graph-anchors-and-shield
target: "Index open incident affected_paths, affected_symbols, and broken_invariant anchors in acdd-index so pre_edit_shield and code_map_inspect surface open_incidents for touched files/symbols and acdd docs check flags stale anchors when symbols are renamed or removed"
contract_revision: 1
depends_on:
  - incident-spec-schema-and-draft
tags: [default]
scope:
  - crates/acdd-index/src/
  - crates/acdd-core/src/
  - src/state_bridge/
  - tests/query_context/
  - tests/core/
  - docs/reference/
status: planned
```

- **Wave**: `1` | **Budget**: `~350` net prod LOC. Reuses existing document-symbol linking in `acdd-index` without adding a parallel parser or ad-hoc file walker.

### task: incident-hotfix-bridge-and-triage-gate

```yaml
task_ref: incident-hotfix-bridge-and-triage-gate
target: "Add acdd start --incident INC-NNN to launch scoped runs directly from an incident document with automatic archival on handoff, and add a declarative findings_triage check ensuring no open blackboard findings or deferrals remain unaddressed before integration_review"
contract_revision: 1
depends_on:
  - incident-graph-anchors-and-shield
tags: [default]
scope:
  - crates/acdd-state/src/
  - crates/acdd-spec/src/
  - src/cli/
  - src/mcp/
  - src/state_bridge/
  - tests/acdd/
  - crates/acdd-state/tests/
  - docs/reference/
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `2` | **Budget**: `~400` net prod LOC. Preserves `INV-STATE-NO-INDEX` by passing resolved incident metadata through the existing `acdd-spec` / `state_bridge` boundary.
