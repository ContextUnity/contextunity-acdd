---
id: LN-004-file-domain-analysis-and-complexity-ceiling
title: "File-domain cohesion analysis and an absolute cognitive-complexity ceiling"
doc_type: contract
status: planned
depends_on:
  - LN-003-rule-evals-builtin-pack-and-rule-catalog
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/lint/
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/db/analyze/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/codemap.rs
  - src/cli/
  - src/mcp/
  - src/format/
  - src/state_bridge/
  - src/engine/guide.rs
  - .acdd/lint/
  - tests/
  - docs/reference/
  - docs/architecture/modularity.md
  - skills/acdd/
  - website/
  - ROADMAP.md
  - CHANGELOG.md
  - docs/milestones/LN-004-file-domain-analysis-and-complexity-ceiling.md
invariants:
  - 'INV-FILE-DOMAIN-ANALYSIS: For any indexed production file, ACDD partitions its production symbols into domain clusters over intra-file graph edges (`calls`, `references`, `contains`, `implements`, `mutates`) after discounting hub symbols that would merge unrelated clusters. It classifies an oversized file as `multi_domain` (two or more non-trivial clusters, each a candidate module) or `oversized_callables` (one cluster whose size comes from callables above the cognitive complexity limit); any other oversized file is `cohesive` (no domain seam found), never a third split outcome. The result is deterministic for a given index generation.'
  - 'INV-COMPLEXITY-ABSOLUTE-CEILING: `syntax.cognitive_complexity_exceeded` reports every production callable above a configurable absolute ceiling regardless of the Git baseline, while callables between the limit and the ceiling keep the existing growth-only ratchet. The full complexity debt is listable without a Git baseline.'
acceptance_criteria:
  - 'AC-01: GIVEN `src/format/presentation.rs` (one rendering core and separate DTO families) and `crates/acdd-index/src/linker/rust/value_flow.rs` (one cluster made of a few very complex callables) plus synthetic Rust, Python, and TypeScript fixtures, WHEN the file-domain analysis runs through CLI and MCP with identical results, THEN the first is classified `multi_domain` with its clusters listed as a split plan, the second is classified `oversized_callables` with its top callables by complexity, and a facade that calls every cluster does not merge them.'
  - 'AC-02: GIVEN a file above `max_file_prod_lines`, WHEN `acdd lint` reports `syntax.file_prod_lines_exceeded`, THEN the diagnostic carries the classification and its `fix` names the clusters to extract or the callables to simplify.'
  - 'AC-03: GIVEN an absolute ceiling of 60 in `.acdd/lint/zones.yaml`, WHEN `acdd lint --categories all` runs on `dev`, THEN all 31 production callables above 60 are reported regardless of the Git baseline, callables between 21 and 60 report only growth, the full list of 521 callables above 20 can be obtained without a Git baseline, and `acdd lint eval` proves the ceiling with pass/fail fixtures.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
---

# LN-004: File-domain cohesion analysis and an absolute cognitive-complexity ceiling

Adds the tooling that `INV-SPLIT-ALONG-DOMAIN-SEAMS` ([modularity](../architecture/modularity.md#single-owner-and-modularity-invariants)) needs. It runs before [LS-005](LS-005-field-leak-fidelity-and-design-depth-remediation.md), which splits oversized files, and [LS-006](LS-006-cognitive-complexity-staged-remediation.md), which pays down complexity debt.

Problem measured on `dev` after `LN-003`:

- `syntax.file_prod_lines_exceeded` reports 63 files above 1000 lines (38 above the 1200 error ceiling) but gives no hint where the domain seams are. A prototype of connected components over intra-file edges found 11 clusters in `src/format/presentation.rs`, but a single cluster in `crates/acdd-index/src/linker/rust/value_flow.rs` (3240 lines, 43 symbols). That file is large because of its callables, not because it mixes domains. Plain connected components also merge domains through facade symbols, so the analysis must discount hubs.
- `syntax.cognitive_complexity_exceeded` flags only growth against the Git baseline, so 521 production callables above the limit of 20 (120 above 40, 31 above 60, max 155) report nothing.

## Tasks in this milestone

### task: file-domain-clusters

```yaml
task_ref: file-domain-clusters
target: "Add deterministic file-domain clustering with hub discounting and multi_domain / oversized_callables classification as an analyze mode with CLI/MCP parity, and attach the classification and split plan to syntax.file_prod_lines_exceeded diagnostics"
contract_revision: 2
depends_on: []
tags: [default]
scope:
  - crates/acdd-index/src/db/analyze/
  - crates/acdd-index/src/db/lint/syntax.rs
  - src/cli/
  - src/mcp/tools/
  - src/format/analyze.rs
  - src/format/core.rs
  - src/engine/guide.rs
  - src/state_bridge/
  - tests/
  - docs/reference/
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `0` | **Budget**: `~450` net prod LOC (owner-approved 2026-12-10: CLI/MCP/format parity and the guide derived from the mode enums). Reuse the existing graph readers in `crates/acdd-index/src/db/analyze/`; add no new subsystem.

### task: complexity-absolute-ceiling

```yaml
task_ref: complexity-absolute-ceiling
target: "Add an absolute cognitive-complexity ceiling reported regardless of the Git baseline, keep the growth-only ratchet between limit and ceiling, make the full debt listable without a baseline, set the ceiling to 60, and prove it with lint eval fixtures"
contract_revision: 3
depends_on:
  - file-domain-clusters
tags: [default]
scope:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/lint/
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/codemap.rs
  - src/cli/
  - src/mcp/tools/
  - .acdd/lint/
  - tests/
  - docs/reference/
  - docs/architecture/modularity.md
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `1` | **Budget**: `~200` net prod LOC (owner-approved 2026-12-10: `baseline_files` eval fixtures for AC-03 and CLI/MCP `no_baseline` parity).
