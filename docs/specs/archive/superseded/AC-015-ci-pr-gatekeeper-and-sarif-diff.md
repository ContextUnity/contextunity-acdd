---
id: AC-015-ci-pr-gatekeeper-and-sarif-diff
title: "CI PR gatekeeper: blast-radius summary, security diff, and SARIF 2.1.0 reporting"
doc_type: contract
status: cancelled
cancellation_reason: "superseded by STATE-010"
depends_on:
  - AR-010-lint-crate-and-subsystem-registry
  - AC-014-graph-anchored-incident-ledger
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - src/cli/
  - src/format/
  - src/state_bridge/
  - tests/acdd/
  - tests/query_context/
  - docs/reference/
  - skills/acdd/
  - website/
  - ROADMAP.md
  - CHANGELOG.md
  - docs/milestones/AC-015-ci-pr-gatekeeper-and-sarif-diff.md
invariants:
  - 'INV-CI-GATE-ZERO-DAEMON: `acdd ci pr-gate --base <ref>` executes deterministically as a single stateless CLI invocation with zero background daemons, zero LLM calls, and zero repository mutations.'
  - 'INV-CI-GATE-DIFF-SCOPED: Lint findings, generic `reachability` path deltas (`--from-tag` / `--to-tag`), and blast-radius projections are strictly scoped to symbols and files changed relative to `--base <ref>`, never reporting unrelated pre-existing repository debt as new PR failures.'
  - 'INV-CI-GATE-SINGLE-SARIF-OWNER: Both `acdd ci pr-gate --format sarif`, `acdd lint --format sarif`, and `acdd incidents export --format sarif` emit SARIF 2.1.0 through one shared formatter in `src/format/` with zero new external crate dependencies.'
acceptance_criteria:
  - 'AC-01: GIVEN a Git branch with modified production files relative to `--base <ref>`, WHEN `acdd ci pr-gate --base <ref> --format json` runs, THEN it returns a bounded blast-radius report listing impacted entrypoints, touched `INV-*` invariants, open `INC-NNN` incidents on changed files/symbols, and affected `linked_workspaces` consumers.'
  - 'AC-02: GIVEN a PR diff that introduces a new unguarded `source -> target` call path (for example `entrypoint -> sink`) not present on `--base <ref>`, WHEN `acdd ci pr-gate --base <ref>` runs, THEN the generic `reachability` diff section flags the newly introduced path while omitting pre-existing baseline paths.'
  - 'AC-03: GIVEN `--format sarif` and `--format markdown`, WHEN `acdd ci pr-gate --base <ref>` runs in CI, THEN `--format sarif` emits valid SARIF 2.1.0 consumable by GitHub Code Scanning, `--format markdown` emits a concise PR comment summary, and non-zero exit status is controlled strictly by error-severity findings or newly introduced critical/high security paths.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
---

# AC-015: CI PR gatekeeper — blast-radius summary, security diff, and SARIF 2.1.0 reporting

ACDD already computes diff-scoped lints (`acdd lint --base`), caller/impact graphs (`code_map_impact`), `INV-*` governance links, generic `reachability` source-to-target call paths (`AC-014`), and anchored open incidents (`INC-NNN`). This milestone composes those existing signals into one fast, deterministic, domain-agnostic CI command (`acdd ci pr-gate --base <ref>`) that works for both human-authored and agent-authored Pull Requests without requiring an LLM.

## Tasks in this milestone

### task: pr-blast-radius-and-reachability-diff

```yaml
task_ref: pr-blast-radius-and-reachability-diff
target: "Compute diff-scoped PR blast-radius (impacted entrypoints, touched INV-* invariants, open INC-NNN incidents, and linked_workspaces consumers) and newly introduced `reachability` call paths relative to --base <ref> in acdd-index"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - tests/query_context/
status: planned
```

- **Wave**: `0` | **Budget**: `~350` net prod LOC. Reuses existing Git diff resolution in `acdd-core`, `code_map_impact`, and `AC-014`'s generic `reachability` / `open_incidents` queries without introducing a second Git or graph walker.

### task: ci-pr-gate-cli-sarif-and-actions-template

```yaml
task_ref: ci-pr-gate-cli-sarif-and-actions-template
target: "Expose `acdd ci pr-gate --base <ref> [--format json|markdown|sarif]` combining blast-radius, reachability path diff, and diff-scoped lint delta through the shared SARIF 2.1.0 formatter in src/format/, ship a reference GitHub Actions PR gate workflow template, and document CI setup in docs/reference/ and website/"
contract_revision: 1
depends_on:
  - pr-blast-radius-and-reachability-diff
tags: [default]
scope:
  - src/cli/
  - src/format/
  - src/state_bridge/
  - tests/acdd/
  - docs/reference/
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `1` | **Budget**: `~300` net prod LOC. Ensures deterministic exit codes (fail only on error-severity diff lints or newly introduced high/critical security paths) and validates SARIF 2.1.0 output shape in table-driven CLI tests.
