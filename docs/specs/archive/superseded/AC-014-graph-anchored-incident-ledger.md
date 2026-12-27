---
id: AC-014-graph-anchored-incident-ledger
title: "Embedded incident schema, built-in security scanner workflow, graph anchors, and hotfix bridge"
doc_type: contract
status: cancelled
cancellation_reason: "superseded by STATE-010"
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
  - crates/acdd-state/tests/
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
  - 'INV-INCIDENT-SELF-CONTAINED: Every incident document under `docs/incidents/` uses the universal embedded `incident` spec schema (`crates/acdd-spec/src/embedded/incident.yaml`) with a typed `kind` (`bug | security | performance | reliability | architecture`), an optional kind-specific `security:` block (`contour`, `cwe`, `attack_path`, `poc_verified`) when `kind: security`, and inline symptom, minimal reproduction, `origin_commit_sha`, and optional `origin_run_id`; it never relies on ephemeral `blackboard` row IDs that are pruned on `handoff` (`ON DELETE CASCADE`).'
  - 'INV-INCIDENT-GRAPH-ANCHORED: `affected_paths`, `affected_symbols`, and optional `broken_invariant` on open incidents resolve through the `acdd-index` code map and document linker so `pre_edit_shield` surfaces open incidents on touched files/symbols and `acdd docs check` flags stale anchors whose symbols changed or disappeared.'
  - 'INV-INCIDENT-CAPTURE-DECOUPLED: Filing an incident never requires assigning a destination milestone or task (`routed_to` is optional at capture); closing an incident records a typed `prevention` disposition (`regression_test | lint_rule | invariant | memory | none`) and archives the file under `docs/incidents/archive/`.'
  - 'INV-SECURITY-SCANNER-EVIDENCE-BOUND: The embedded `security` workflow (`crates/acdd-state/src/workflow/embedded/security.yaml`) is strictly declarative YAML (zero security-specific logic in `acdd-state`) and checks code through ACDD code-map contours (`injection`, `authz`, `secrets`, `path_traversal`, `deserialization`, `concurrency`) backed by the generic `reachability` graph query (`--from-tag entrypoint --to-tag sink`) and an independent `triage` reviewer; it files a `kind: security` `INC-NNN` incident only for findings backed by a verified static symbol chain or reproducible PoC check, deduplicating against existing open incidents on `(kind, affected_symbol, dedup_key)`.'
acceptance_criteria:
  - 'AC-01: GIVEN the universal embedded `incident` schema in `crates/acdd-spec/src/embedded/incident.yaml` and `specs.incidents` configured with `base: incident` in `acdd.yaml`, WHEN a developer or agent runs `acdd draft incidents <slug>` and `acdd validate`, THEN a schema-valid `INC-NNN-<slug>.md` document is created under `docs/incidents/` with self-contained fields (`kind`, `severity`, `status`, `origin_source`, `origin_commit_sha`, `affected_paths`, `affected_symbols`, `broken_invariant`, optional `security:` block when `kind: security`, `routed_to`, `prevention`) and zero references to pruned blackboard IDs.'
  - 'AC-02: GIVEN the embedded `security` workflow in `crates/acdd-state/src/workflow/embedded/security.yaml` and the domain-agnostic `reachability` graph-analysis mode in `acdd-index` (`acdd query analyze --mode reachability --from-tag <src> --to-tag <dst>`), WHEN a repository runs `reachability` (for example `--from-tag entrypoint --to-tag sink`) or `acdd start --goal "<scope>" --workflow security` without copying local workflow templates, THEN `reachability` returns shortest `source -> target` call chains with guard annotations, the workflow executes `recon` -> `analyze` -> `triage` across the security contours, confirmed findings are recorded as valid `kind: security` `INC-NNN` documents under `docs/incidents/` (deduplicating against existing open incidents on `(kind, affected_symbol, dedup_key)`), and `acdd incidents export --format sarif [--kind <kind>]` emits valid SARIF 2.1.0 output.'
  - 'AC-03: GIVEN an open incident anchored to a file or symbol in `docs/incidents/`, WHEN any agent invokes `acdd_read` or `code_map_inspect` on that file or symbol, THEN `pre_edit_shield` includes `open_incidents=INC-NNN (<kind>/<severity>)` in its response; WHEN the anchored symbol is deleted or renamed without updating the incident, THEN `acdd docs check` reports a stale-anchor diagnostic.'
  - 'AC-04: GIVEN an open `INC-NNN` document, WHEN `acdd start --incident INC-NNN --workflow hotfix` runs, THEN ACDD initializes a scoped hotfix run pre-populated from `affected_paths` and the incident reproduction context, and `handoff` automatically archives the incident into `docs/incidents/archive/` with the fixing commit SHA and required `prevention` disposition.'
  - 'AC-05: GIVEN a run with unresolved `findings` or `deferred` blackboard items before `integration_review`, WHEN `findings_triage` evaluates the run, THEN it blocks handoff until every open item is either closed with evidence, promoted to a self-contained `INC-NNN` file or milestone task, or explicitly dropped with a reason.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
---

# AC-014: Graph-anchored incident ledger, pre-edit warnings, and hotfix bridge

Because `archive_and_prune_run` deletes active `runs` rows on `handoff` (`ON DELETE CASCADE`), `blackboard` messages are ephemeral by design. Storing deferred bugs only on the blackboard loses them between runs, while dumping every unplanned bug into a single monolith backlog file creates merge conflicts across parallel worktrees and misses bugs discovered outside active runs (manual CLI use, CI failures, or external webhooks).

This milestone ships an embedded `incident` spec schema (`crates/acdd-spec/src/embedded/incident.yaml`) and an embedded code-security scanner workflow (`crates/acdd-state/src/workflow/embedded/security.yaml`) in the binary, anchors open incidents (`docs/incidents/INC-NNN-*.md`) to code-map symbols so `acdd-index` surfaces them automatically before edits, and connects confirmed findings directly to `hotfix` workflows.

## Tasks in this milestone

### task: embedded-incident-schema-and-security-workflow

```yaml
task_ref: embedded-incident-schema-and-security-workflow
target: "Embed the reusable incident spec schema (crates/acdd-spec/src/embedded/incident.yaml, base: incident) and the baseline code-security scanner workflow (crates/acdd-state/src/workflow/embedded/security.yaml: recon -> analyze -> triage across injection, authz, secrets, path_traversal, deserialization, and concurrency contours filing confirmed INC-NNN incidents), register specs.incidents in acdd.yaml, and prove acdd draft incidents, acdd validate, and --workflow security end-to-end"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-spec/src/embedded/
  - crates/acdd-spec/src/schema.rs
  - crates/acdd-state/src/workflow/embedded/
  - crates/acdd-state/src/workflow/
  - acdd.yaml
  - docs/incidents/
  - docs/reference/
  - tests/acdd/
  - crates/acdd-state/tests/
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `0` | **Budget**: `~300` net prod LOC (embedded YAML schemas, registration, tests, and docs/website wiring). Keeps `roadmap: false` on `incident` and archives closed incidents under `docs/incidents/archive/` so `docs/incidents/` contains only open items. `security.yaml` runs in-place (`save: none`) and uses existing ACDD code-map/AST tools without requiring external runtime sandboxes.

### task: incident-graph-anchors-and-shield

```yaml
task_ref: incident-graph-anchors-and-shield
target: "Index open incident affected_paths, affected_symbols, and broken_invariant anchors in acdd-index so pre_edit_shield and code_map_inspect surface open_incidents=INC-NNN (<kind>/<severity>) for touched files/symbols, acdd docs check flags stale anchors when symbols are renamed or removed, acdd query analyze --mode reachability --from-tag <src> --to-tag <dst> emits shortest source-to-target paths over the call graph for any tag pair, acdd draft incidents deduplicates against open incidents on (kind, affected_symbol, dedup_key), and src/format/ supports SARIF 2.1.0 export with optional --kind filtering"
contract_revision: 1
depends_on:
  - embedded-incident-schema-and-security-workflow
tags: [default]
scope:
  - crates/acdd-index/src/
  - crates/acdd-core/src/
  - src/format/
  - src/state_bridge/
  - tests/query_context/
  - tests/core/
  - docs/reference/
status: planned
```

- **Wave**: `1` | **Budget**: `~450` net prod LOC. Reuses existing entrypoints, call-graph edges, and document-symbol linking in `acdd-index` without adding a parallel parser or ad-hoc file walker; SARIF 2.1.0 formatting lives in `src/format/` with zero new crate dependencies.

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
