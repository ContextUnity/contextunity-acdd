---
id: STATE-010-incident-ledger-and-ci-pr-gatekeeper
title: "Graph-anchored incident ledger (docs/incidents/INC-NNN-*.md), 6-contour security scanner workflow, --mode reachability, and stateless CI PR SARIF 2.1.0 gatekeeper"
spec: contract
status: planned
track: state
binary: acdd
release: "backlog"
supersedes:
  - AC-014-graph-anchored-incident-ledger
  - AC-015-ci-pr-gatekeeper-and-sarif-diff
depends_on:
  - STATE-005-fold-acdd-state-into-root-control-plane
  - CODE-004-closed-world-lint-precision-security-sinks-and-corpus-ratchet
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-code/src/
  - crates/acdd-code/tests/
  - crates/acdd/src/
  - crates/acdd/tests/
  - docs/incidents/
  - docs/reference/
  - skills/acdd/
  - website/
  - acdd.yaml
  - ROADMAP.md
invariants:
  - 'INV-INCIDENT-SELF-CONTAINED: Every incident under `docs/incidents/` uses the embedded `incident` spec schema (`crates/acdd-core/src/spec/embedded/incident.yaml`) with typed `kind` (`bug | security | performance | reliability | architecture`), optional `security:` block (`contour`, `cwe`, `attack_path`, `poc_verified`), `severity`, `status`, `origin_source`, `origin_commit_sha`, `origin_run_id`, inline symptom and reproduction, optional `routed_to`, and closing `prevention` (`regression_test | lint_rule | invariant | memory | none`), archiving to `docs/incidents/archive/` without referencing pruned blackboard IDs.'
  - 'INV-INCIDENT-GRAPH-ANCHORED: `affected_paths`, `affected_symbols`, and optional `broken_invariant` on open incidents resolve through `crates/acdd-code` so `pre_edit_shield` surfaces `open_incidents=INC-NNN (<kind>/<severity>)`, `acdd docs check` flags stale anchors, and `L1` memory promotion works cleanly.'
  - 'INV-SECURITY-SCANNER-EVIDENCE-BOUND: Embedded declarative `security` workflow (`crates/acdd/src/workflow/embedded/security.yaml`: `recon -> analyze -> triage` across `injection`, `authz`, `secrets`, `path_traversal`, `deserialization`, `concurrency`) backs findings with generic `--mode reachability --from-tag <src> --to-tag <dst>` call chains or reproducible PoCs and deduplicates `INC-NNN` on `(kind, affected_symbol, dedup_key)`.'
  - 'INV-CI-GATE-ZERO-DAEMON-AND-SARIF-SSOT: `acdd ci pr-gate --base <ref>` executes deterministically as a stateless CLI invocation scoped strictly to files/symbols changed relative to `--base <ref>`, and `acdd ci pr-gate --format sarif`, `acdd lint --format sarif`, and `acdd incidents export --format sarif` share one OASIS SARIF 2.1.0 formatter in `crates/acdd/src/format/` with zero new crates.'
acceptance_criteria:
  - 'AC-1: GIVEN embedded `incident` schema (`specs.incidents` with `base: incident` in `acdd.yaml`), WHEN `acdd draft incidents <slug>` and `acdd validate` run, THEN schema-valid `docs/incidents/INC-NNN-<slug>.md` documents are created, deduplicated on `(kind, affected_symbol, dedup_key)`, anchored to live symbols/zones in `pre_edit_shield`, and flagged by `acdd docs check` if anchors go stale.'
  - 'AC-2: GIVEN embedded 6-contour `security` workflow and `acdd-code query analyze --mode reachability --from-tag <src> --to-tag <dst>`, WHEN executed, THEN `reachability` returns shortest `source -> target` call chains with guard annotations, `security` executes `recon -> analyze -> triage` filing verified `kind: security` `INC-NNN` documents, and `acdd incidents export --format sarif [--kind <kind>]` emits valid SARIF 2.1.0.'
  - 'AC-3: GIVEN an open `INC-NNN`, WHEN `acdd start --incident INC-NNN --workflow hotfix` runs and completes `handoff`, THEN ACDD pre-populates `affected_paths` and reproduction context, auto-archives the incident to `docs/incidents/archive/` with commit SHA and `prevention`, and `findings_triage` blocks `integration_review` when blackboard findings/deferrals remain unaddressed.'
  - 'AC-4: GIVEN a PR branch relative to `--base <ref>`, WHEN `acdd ci pr-gate --base <ref> --format json|markdown|sarif` runs, THEN it emits diff-scoped blast-radius (impacted entrypoints, touched `INV-*`, open `INC-NNN`, `linked_workspaces`), newly introduced `reachability` paths, diff-scoped lint delta, valid SARIF 2.1.0, and deterministic exit status (non-zero strictly on error-severity findings or newly introduced critical/high security paths), accompanied by a GitHub Actions workflow template.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# STATE-010: Graph-anchored incident ledger (`docs/incidents/INC-NNN-*.md`), 6-contour `security` workflow, `--mode reachability`, and CI PR SARIF `2.1.0` gatekeeper

`STATE-010` consolidates and restores deferred milestones [`AC-014`](../archive/superseded/AC-014-graph-anchored-incident-ledger.md) and [`AC-015`](../archive/superseded/AC-015-ci-pr-gatekeeper-and-sarif-diff.md) onto the folded `v0.10` `acdd` control plane (`STATE-005`) and `crates/acdd-code` (`CODE-004`) ([ADR 0014](../../adr/0014-declarative-spec-schemas-and-items.md), [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0020](../../adr/0020-local-swarm-authority-and-three-tier-memory-bus.md)).

## Supersedes Mapping (`AC-014` + `AC-015` -> `STATE-010`)

| Former Task (`AC-014` / `AC-015`) | Consolidated `STATE-010` Task | Wave |
|---|---|---|
| `AC-014/embedded-incident-schema-and-security-workflow` | `embedded-incident-schema-and-security-workflow` | `0` |
| `AC-014/incident-graph-anchors-and-shield` + `AC-015/pr-blast-radius-and-reachability-diff` | `incident-graph-anchors-reachability-and-shield` | `1` (parallel) |
| `AC-014/incident-hotfix-bridge-and-triage-gate` | `incident-hotfix-bridge-and-findings-triage` | `1` (parallel) |
| `AC-015/ci-pr-gate-cli-sarif-and-actions-template` | `ci-pr-gate-sarif-and-actions-template` | `2` |

## Tasks in this milestone

### task: embedded-incident-schema-and-security-workflow

```yaml
task_ref: embedded-incident-schema-and-security-workflow
target: "Embed universal incident spec schema (crates/acdd-core/src/spec/embedded/incident.yaml, base: incident) and declarative 6-contour security scanner workflow (src/workflow/embedded/security.yaml: recon -> analyze -> triage across injection, authz, secrets, path_traversal, deserialization, and concurrency), register specs.incidents in acdd.yaml, and prove acdd draft incidents, acdd validate, and --workflow security"
contract_revision: 1
depends_on: []
tags:
  - default
max_net_loc: 300
scope:
  - crates/acdd-core/src/spec/
  - crates/acdd/src/workflow/embedded/
  - crates/acdd/src/workflow/inherit.rs
  - acdd.yaml
  - docs/incidents/
  - crates/acdd/tests/acdd/
invariants:
  - 'INV-INCIDENT-SELF-CONTAINED: `incident.yaml` captures self-contained `kind`, optional `security:` block, `origin_commit_sha`, `affected_paths`/`affected_symbols`, and `prevention` without ephemeral blackboard IDs.'
  - 'INV-SECURITY-SCANNER-EVIDENCE-BOUND: `security.yaml` runs strictly declaratively (`save: none`) across the 6 contours.'
acceptance_criteria:
  - 'AC-1: `acdd draft incidents <slug>` and `acdd validate` produce valid `docs/incidents/INC-NNN-<slug>.md` artifacts.'
  - 'AC-2: `acdd validate --workflow security` and `acdd start --goal "<scope>" --workflow security` materialize the 6-contour `recon -> analyze -> triage` graph cleanly.'
status: planned
subtasks:
  - subtask_ref: embedded-incident-spec-schema
    title: "Add embedded incident.yaml schema in crates/acdd-core/src/spec/ and register specs.incidents in acdd.yaml"
  - subtask_ref: embedded-security-scanner-workflow
    title: "Author declarative 6-contour security.yaml workflow in src/workflow/embedded/ and register in inherit.rs"
```

### task: incident-graph-anchors-reachability-and-shield

```yaml
task_ref: incident-graph-anchors-reachability-and-shield
target: "Index open INC-NNN affected_paths/affected_symbols/broken_invariant anchors in crates/acdd-code so pre_edit_shield and code_map_inspect surface open_incidents=INC-NNN (<kind>/<severity>), flag stale anchors in acdd docs check, implement generic --mode reachability --from-tag <src> --to-tag <dst> call chains with guard annotations and --base <ref> diff computation, compute PR blast-radius (entrypoints, INV-*, open INC-NNN, linked_workspaces), and deduplicate acdd draft incidents on (kind, affected_symbol, dedup_key)"
contract_revision: 1
depends_on:
  - embedded-incident-schema-and-security-workflow
tags:
  - default
max_net_loc: 440
scope:
  - crates/acdd-core/src/ports/
  - crates/acdd-code/src/store/
  - crates/acdd-code/src/spectrum/
  - crates/acdd-code/src/reader/
  - crates/acdd-code/src/docs/
  - crates/acdd-code/tests/query_context/
  - crates/acdd-code/tests/core/
invariants:
  - 'INV-INCIDENT-GRAPH-ANCHORED: `pre_edit_shield` surfaces open incidents on touched symbols/zones and `acdd docs check` flags stale anchors.'
  - 'INV-CI-GATE-ZERO-DAEMON-AND-SARIF-SSOT: Reachability diff and PR blast-radius stay strictly scoped to `--base <ref>` changes.'
acceptance_criteria:
  - 'AC-1: `pre_edit_shield` emits `open_incidents=INC-NNN (<kind>/<severity>)`, stale anchors fail `acdd docs check`, and `acdd draft incidents` deduplicates on `(kind, affected_symbol, dedup_key)`.'
  - 'AC-2: `--mode reachability --from-tag <src> --to-tag <dst>` emits shortest chains + guard annotations and computes newly introduced paths vs `--base <ref>`.'
status: planned
subtasks:
  - subtask_ref: incident-anchors-shield-and-dedup
    title: "Index incident anchors into pre_edit_shield/docs check and add (kind, affected_symbol, dedup_key) deduplication"
  - subtask_ref: reachability-mode-and-pr-blast-radius
    title: "Implement generic --mode reachability, --base <ref> reachability path diff, and PR blast-radius DTOs in crates/acdd-code"
```

### task: incident-hotfix-bridge-and-findings-triage

```yaml
task_ref: incident-hotfix-bridge-and-findings-triage
target: "Add acdd start --incident INC-NNN to launch scoped hotfix runs pre-populated from affected_paths/reproduction with automatic archival to docs/incidents/archive/ (fixing SHA + prevention disposition) on handoff, and add declarative findings_triage check blocking integration_review until open blackboard findings/deferrals are closed, promoted to INC-NNN/task, or dropped with a reason"
contract_revision: 1
depends_on:
  - embedded-incident-schema-and-security-workflow
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd/src/usecases/
  - crates/acdd/src/machine/
  - crates/acdd/src/state_bridge/
  - crates/acdd/src/mcp/
  - crates/acdd/tests/acdd/
invariants:
  - 'INV-INCIDENT-SELF-CONTAINED: Closing an incident via `handoff` records fixing commit SHA and `prevention` disposition before archiving to `docs/incidents/archive/`.'
acceptance_criteria:
  - 'AC-3: `acdd start --incident INC-NNN --workflow hotfix` pre-populates scope and auto-archives on `handoff`; `findings_triage` blocks `integration_review` when unresolved blackboard findings/deferrals remain.'
status: planned
subtasks:
  - subtask_ref: start-incident-hotfix-and-archive
    title: "Implement acdd start --incident INC-NNN scoping and automatic handoff archival with prevention disposition"
  - subtask_ref: declarative-findings-triage-gate
    title: "Add declarative findings_triage check preventing unaddressed blackboard findings/deferrals before integration_review"
```

### task: ci-pr-gate-sarif-and-actions-template

```yaml
task_ref: ci-pr-gate-sarif-and-actions-template
target: "Implement one shared OASIS SARIF 2.1.0 formatter in src/format/ (used by acdd ci pr-gate --format sarif, acdd lint --format sarif, and acdd incidents export --format sarif [--kind <kind>]), expose stateless acdd ci pr-gate --base <ref> --format json|markdown|sarif with deterministic exit-code policy, ship reference GitHub Actions PR gate template, and update docs, skill, and website"
contract_revision: 1
depends_on:
  - incident-graph-anchors-reachability-and-shield
  - incident-hotfix-bridge-and-findings-triage
tags:
  - default
max_net_loc: 340
scope:
  - crates/acdd/src/cli/
  - crates/acdd/src/format/
  - docs/reference/
  - skills/acdd/
  - website/
  - crates/acdd/tests/acdd/
invariants:
  - 'INV-CI-GATE-ZERO-DAEMON-AND-SARIF-SSOT: `acdd ci pr-gate`, `acdd lint`, and `acdd incidents export` emit SARIF 2.1.0 through one shared `src/format/` owner with zero new crates.'
acceptance_criteria:
  - 'AC-4: `acdd ci pr-gate --base <ref> --format json|markdown|sarif` passes schema, Markdown PR comment, and deterministic exit-code matrix tests (failing strictly on error-severity diff lints or new critical/high security paths), and `./website/build.sh --check` passes.'
status: planned
subtasks:
  - subtask_ref: shared-sarif-formatter-and-pr-gate-cli
    title: "Implement shared SARIF 2.1.0 formatter in src/format/, acdd ci pr-gate, and acdd incidents export CLI/exit-code policy"
  - subtask_ref: actions-template-docs-and-website
    title: "Add reference GitHub Actions PR gate template and update docs/reference/, skills/acdd/, and website/"
```
