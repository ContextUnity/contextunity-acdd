---
id: LN-007-architecture-cleanliness-index-and-debloat-workflow
title: "Architecture cleanliness (AI-slop) index, repository scorecard command, and built-in debloat workflow"
doc_type: contract
status: planned
depends_on:
  - LN-006-agent-integrity-and-error-handling-lint-rules
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-index/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/reference/
  - docs/milestones/LN-007-architecture-cleanliness-index-and-debloat-workflow.md
  - ROADMAP.md
  - CHANGELOG.md
  - website/
invariants:
  - 'INV-SCORE-DETERMINISTIC-AND-SIZE-NORMALIZED: The Architecture Cleanliness Score (0–100, grade A–F) and complementary AI-Slop Index (100 - score) are computed 100% deterministically from persisted `code-map.sqlite` and lint facts with zero LLM calls, normalized by codebase size (KLOC / symbol count / file count) so repositories of different sizes are comparable.'
  - 'INV-SINGLE-OWNER-SCORE-METRICS: Every metric axis reads directly from existing lint evaluators, `db/traversal/{duplicates,dead_tails}`, and `db/analyze` facts without parallel AST scanners or duplicated heuristics.'
  - 'INV-DEBLOAT-LOCKS-IN-GAINS: The built-in `debloat` workflow uses existing `WorkflowDef` v2 primitives with zero new state-machine primitives, pairs every remediation wave with generated/tightened `.acdd/lint/` rules that prevent regression, and proves `score_after >= score_before` at verification.'
acceptance_criteria:
  - 'AC-01: GIVEN an indexed workspace, WHEN `acdd score [--format markdown|json] [--top N]` runs, THEN it returns a deterministic 0–100 Cleanliness Score (and AI-Slop Index), letter grade A–F, a 6-axis breakdown (modularity/cohesion, API/encapsulation depth, duplication/dead-weight, agent-integrity/error-handling, test signal/isolation, boundary/doc alignment) with raw counts and size-normalized densities, and Top-N highest-ROI remediation hotspots ranked by score impact and centrality.'
  - 'AC-02: GIVEN a repository with a baseline ref or commit, WHEN `acdd score --base <ref>` runs, THEN it computes the exact before/after score delta per axis and flags newly introduced slop regressions.'
  - 'AC-03: GIVEN a repository with recurring structural smells, cross-module leaks, or repeated patterns, WHEN `acdd score --suggest-rules` runs, THEN it deterministically synthesizes concrete, `acdd validate`-clean draft `.acdd/lint/` rule and threshold proposals targeting the highest-density findings.'
  - 'AC-04: GIVEN a repository starting `acdd start --workflow debloat`, WHEN the embedded `debloat.yaml` workflow runs through `audit` -> `plan` -> `remediate` -> `lock_rules` -> `verify_score` -> `handoff`, THEN it executes bounded remediation tasks, installs regression-preventing lint rules, verifies non-regressing tests and improved cleanliness score, and records a before/after scorecard in the handoff receipt.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
---

# LN-007: Architecture cleanliness (AI-slop) index, repository scorecard command, and built-in debloat workflow

ACDD already computes every low-level structural, design-depth, duplication, dead-code, error-handling, and agent-integrity signal in `code-map.sqlite`. What is missing is a single, comparable, executive-and-agent-readable **Architecture Cleanliness / AI-Slop Index** that scores any repository deterministically, ranks the highest-ROI cleanups, proposes regression-locking lint rules, and drives end-to-end remediation through a built-in `debloat` workflow.

## Metric Model (6 Normalized Axes -> 0–100 Score)

| Axis | Signals (from existing `acdd-index` + `acdd-lint` owners) | Normalization |
|---|---|---|
| 1. Modularity & Cohesion | Oversized prod files (`>1000` LOC), cognitive complexity (`>20`), `wide_directory`, `cycles.scc`, `tangle` | per 100 files / per 1000 callables |
| 2. API & Encapsulation Depth | `shallow_module`, `pass_through`, `field_leak`, `over_wide_visibility` | ratio over public symbols & modules |
| 3. Duplication & Dead Weight | `duplicates.{exact,similar,block}` duplicated LOC, `reuse_hint`, `dead_tails`, `unused_public_api`, `phantom_tested` | ratio over prod LOC / symbols |
| 4. Agent Integrity & Error Hygiene | Swallowed errors, reachable stubs, always-true equality, suppression density, test-env leaks (`LN-006`) | per KLOC / per fallible call |
| 5. Test Signal & Isolation | Presence-only / assertionless tests, sleeps, oversized test files/functions, test duplicates, tests without prod path | ratio over test callables |
| 6. Boundary & Doc Alignment | Architecture zone/layer violations, broken doc/symbol citations, `.acdd/lint/allow.yaml` override debt | per 100 files / per rule |

## Tasks in this milestone

### task: cleanliness-score-engine-and-hotspots

```yaml
task_ref: cleanliness-score-engine-and-hotspots
target: "Implement deterministic 6-axis Architecture Cleanliness / AI-Slop Index scoring (0-100, grade A-F, size-normalized densities, and centrality-weighted Top-N highest-ROI remediation hotspots) in crates/acdd-index/src/db/analyze/score.rs reusing existing lint, duplicates, dead_tails, and map-centrality owners (with explicit partial-coverage metadata when built without feature='lint'), plus a pure compute_score_delta(before, after) function over two scorecards"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/db/analyze/
  - crates/acdd-index/src/db/
  - tests/
  - docs/architecture/
status: planned
```

- **Wave**: `0` | **Budget**: `~420` net prod LOC. Pure deterministic aggregation over existing graph & lint outputs (`INV-SINGLE-OWNER-SCORE-METRICS`).

### task: score-cli-mcp-and-rule-suggestions

```yaml
task_ref: score-cli-mcp-and-rule-suggestions
target: "Implement confined host-side baseline snapshot materialization/indexing (src/state_bridge/code_domain/score_baseline.rs) and the code.score host domain check (DomainCheckReq.baseline_ref, with.min_delta, freshness, CheckResultRecord before/after scorecard), expose acdd score [--format markdown|json] [--base <ref>] [--top N] [--suggest-rules] on CLI (and read-only code_map_analyze mode='score' on MCP without adding a new MCP tool), plus single-owner deterministic candidate .acdd/lint/ rule synthesis in crates/acdd-index/src/db/analyze/score_suggest.rs validated via acdd-lint read-only validators"
contract_revision: 1
depends_on:
  - cleanliness-score-engine-and-hotspots
tags: [default]
scope:
  - crates/acdd-lint/src/
  - crates/acdd-index/src/db/analyze/
  - src/state_bridge/
  - src/cli/
  - src/mcp/
  - src/format/
  - tests/
  - docs/reference/
status: planned
```

- **Wave**: `1` | **Budget**: `~440` net prod LOC. Zero new MCP tools (uses `code_map_analyze(mode="score")`).

### task: builtin-debloat-workflow

```yaml
task_ref: builtin-debloat-workflow
target: "Ship embedded crates/acdd-state/src/workflow/embedded/debloat.yaml (audit -> plan -> remediate -> lock_rules [lint.lint] -> verify_score [code.score + verify_all] -> handoff receipt with before/after scorecard), update workflow catalog/docs/website, and prove end-to-end debloat run on a synthetic bloated fixture repository"
contract_revision: 1
depends_on:
  - score-cli-mcp-and-rule-suggestions
tags: [default]
scope:
  - crates/acdd-state/src/workflow/
  - crates/acdd-state/tests/
  - tests/
  - docs/reference/
  - ROADMAP.md
  - CHANGELOG.md
  - website/
status: planned
```

- **Wave**: `2` | **Budget**: `~300` net prod LOC. Uses existing `WorkflowDef` v2 gates and proof checks (`INV-DEBLOAT-LOCKS-IN-GAINS`).
