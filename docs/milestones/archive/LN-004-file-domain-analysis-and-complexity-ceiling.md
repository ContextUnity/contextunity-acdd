---
id: LN-004-file-domain-analysis-and-complexity-ceiling
title: File-domain cohesion analysis and an absolute cognitive-complexity ceiling
doc_type: contract
status: completed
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
closure:
  status: completed
  closed_at: 2026-12-10T11:16:31.187Z
  target_base: dev
  target_base_commit: 2c9074b78e3959689ce1fffef5d252c210995680
  task_receipts:
    complexity-absolute-ceiling:
      run_id: LN-004-file-domain-a-20261210081606-625016-1
      node_cursor: root:complexity-absolute-ceiling.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-opus-2
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 50baab33acf01923c98b32a250260e673077d912
      committed_oid: d4942df9773911064b1079e798f988b455ad2495
      accepted_at: 2026-12-10T10:58:13.247Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    file-domain-clusters:
      run_id: LN-004-file-domain-a-20261210081606-625016-1
      node_cursor: root:file-domain-clusters.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-opus-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 4a56fd8a3bc1efda151f1c4d9b26598041c4b3b6
      committed_oid: 0c47a07230aeb4585fc042bf19c5eba642231f52
      accepted_at: 2026-12-10T10:09:01.632Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - |-
      LN-004 Architectural Decisions (Blueprint Synthesis):

      1. File-domain cohesion engine (file-domain-clusters):
         - Chosen: Single canonical owner crates/acdd-index/src/db/analyze/file_domains.rs wired into AnalyzeMode::FileDomains ('file_domains'), reusing db/analyze/common.rs loaders and shared lazily with db/lint/syntax.rs::collect_file_prod_lines_violations ONLY for files exceeding max_file_prod_lines / max_file_prod_lines_error. Contract containment/ownership edges (contains, implements, same-file type-to-impl binding) into atomic nominal units before hub discounting so high-field structs are never treated as hubs; discount facade/bridge hubs whose removal separates otherwise cohesive non-trivial clusters without shattering cohesive function webs (e.g. value_flow.rs) via shared leaf utilities; classify deterministically with closed enum FileDomainClassification (multi_domain, oversized_callables, cohesive). Derive MCP analyze_mode_schema directly from AnalyzeMode::ALL (INV-SINGLE-OWNER).
         - Rejected: Raw symbol-level Louvain/Label Propagation over uncontracted nodes (distorted by DTO field degrees, resolution-sensitive/order-dependent, and does not explicitly separate facade entrypoints from extractable domain modules).

      2. Diagnostic attachment for syntax.file_prod_lines_exceeded (AC-02):
         - Chosen: Keep LintViolation schema stable and populate message (appending classification while preserving existing 'error ratchet {err_limit}, {base_desc}' substring and allow.yaml (rule_id, path, symbol, target) keys) and LintViolation.fix (concrete clusters to extract or top callables to simplify) strictly inside crates/acdd-index/src/db/lint/syntax.rs. src/format/lint.rs and state_bridge::code_domain::lint already render message and fix.
         - Rejected: Adding a rule-specific classification field to LintViolation in db/lint/types.rs (would churn 14 constructors across 10 lint files including arch.rs at 1197 prod LOC and dead_tails.rs at 1187 prod LOC outside Task 1's syntax.rs scope).

      3. Cognitive-complexity absolute ceiling, baseline-free debt listing & in-memory eval (complexity-absolute-ceiling):
         - Chosen: Add ComplexityLimits.max_cognitive_complexity_ceiling: Option<usize> in crates/acdd-core/src/lint.rs (validated >= 1 and >= effective max_cognitive_complexity, allowing equality for LS-006; set to 60 in .acdd/lint/zones.yaml) reporting unconditionally at complexity.severity (warn on dev so LN-004 and LS-005 code.lint gates stay green while surfacing all 31 callables > 60, and skipping Git blob reads for ceiling breaches). Add no_baseline: bool (default false) to LintDiffContext in crates/acdd-index/src/db/lint/duplicates/types.rs (canonical owner of baseline_ref and bypass_allow, avoiding churn across 16+ LintRequest callers) exposed via CLI acdd lint --no-baseline (and MCP code_map_lint no_baseline for ADR 0006 parity). Add optional baseline_files: Vec<RuleExampleFile> to RuleExampleFixture so acdd lint eval proves both ceiling-overrides-baseline (fail) and between-limit-and-ceiling ratchet suppression (pass) strictly in memory, dynamically sized to configured (limit, ceiling) (handling ceiling == limit for LS-006 and ceiling == None defaults) without editing arch.rs (1197 prod LOC).
         - Rejected: (a) Separate rule ID syntax.cognitive_complexity_ceiling_exceeded (contradicts INV-COMPLEXITY-ABSOLUTE-CEILING and fragments --rule/disabled_rules/allow.yaml); (b) Hardcoded LintSeverity::Error on ceiling (would break dev code.lint with 31 errors before LS-006); (c) Adding no_baseline directly to LintRequest (churns state_bridge/code_domain/lint.rs and 16+ test call sites).

      4. Consumer census & scope notices for coordinator:
         - src/engine/guide.rs is OUTSIDE LN-004 owners: it hardcodes AnalyzeMode strings (lines 275, 276, 344, 368) and acdd lint CLI summary (line 347). Coordinator decision needed: either add src/engine/guide.rs to spec owners/scope via acdd sync, or defer static guide text to post-task polish (guide lint / acdd_guide(topic='lint') is already dynamic via rule_catalog).
         - Task 2 MCP/docs parity (src/mcp/tools/, skills/acdd/, website/) is inside spec owners: but omitted from Task 2 initial scope; Wave 1 has no concurrent sibling tasks, so Task 2 can extend scope via acdd extend-scope (or coordinator can add them via acdd sync).
         - Live LOC/CC guardrails: do not grow arch.rs (1197 prod LOC), dispatch (CC=51), run_lint_with_diff (CC=40), or ArchRuleSpec::validate (CC=21); place new tests in canonical tests/ binaries.
    - 'Addendum to #1111 (claim recovered after quota crash, re-verified on fresh index): all cited symbols and invariants resolve (INV-FILE-DOMAIN-ANALYSIS / INV-COMPLEXITY-ABSOLUTE-CEILING live in LN-004 spec front matter). Budget escalation: file-domain-clusters max_net_loc=450 (spec ~400; +50 covers CLI/MCP/format presentation and syntax.rs fix enrichment); complexity-absolute-ceiling max_net_loc=220 (spec ~150; +70 covers RuleExampleFixture.baseline_files schema + in-memory eval threading, required because AC-03 lint-eval pass fixture for the (limit, ceiling] band is unprovable without a baseline, plus CLI/MCP no_baseline parity). Coordinator: approve or trim. Added consumer: src/format/core.rs KNOWN_PAGE_FIELDS (task 1 extend-scope if file_domains adds a new paged key). Open items unchanged: src/engine/guide.rs outside owners (static analyze-mode/lint strings); MCP/skills/website parity for task 2 needs extend-scope. Note: index lists stale crates/acdd-domain-schema/src/lib.rs entries though that crate is absent in the worktree.'
    - 'Rework of blueprint after review #1113 (refines #1111/#1112). F1 non-growth (per-task non_growth_obligations): task1 shrinks src/mcp/tools/inputs.rs by deriving analyze_mode_schema from AnalyzeMode::ALL; args.rs help-text edit only (net <=0); dispatch_code.rs, run_lint_with_diff, acdd-core lint.rs untouched. task2: moves the Command::Lint field block (LintArgs) and the whole Command::Lint arm into new src/cli/lint.rs (args.rs and dispatch_code.rs shrink, dispatch CC strictly drops, LintDiffContext built in one place); run_lint_with_diff CC strictly drops by collapsing the syntax block (collect_syntax_violations + weakened-assertion branch) into one syntax.rs entry taking Option<&LintDiffContext>; inputs.rs no_baseline fits inside task1''s reduction (ends <=1081); acdd-core lint.rs shrinks by moving RuleExampleFile/RuleExampleFixture/RuleExamples (~110 LOC) to crates/acdd-core/src/lint/rule_examples.rs. SCOPE AMENDMENT NEEDED: crates/acdd-core/src/lint/ is outside spec owners/task scope; coordinator must admit via acdd sync before build, else escalate. rules.rs (930) must stay <1000. F2: file_domains has ONE batched entry point (file set -> per-file reports, graph loaded once); syntax.rs calls it once with all oversized files; analyze mode uses the same entry. MCP code_map_lint no_baseline: IN (parity), via extend-scope to src/mcp/tools/. Task2 eval fixtures: keep 3 static fixtures; add 2 ceiling fixtures (fail at ceiling+1, pass at limit+1, both with identical baseline_files) via the existing deep-nest generator only when a ceiling is configured. cohesive = explicit residual outside INV-FILE-DOMAIN-ANALYSIS''s two oversized outcomes. Budgets 450 / 200 pending owner approval.'
    - 'Owner decisions (2026-12-10), spec contract_revision 2, synced: (1) max_net_loc approved 450 for file-domain-clusters and 200 for complexity-absolute-ceiling. (2) Admitted crates/acdd-core/src/lint/ (owners + task 2 scope) for moving the rule-example types out of lint.rs into lint/rule_examples.rs. (3) Admitted src/engine/guide.rs (owners + task 1 scope): build the analyze mode and lint category lists in the guide from AnalyzeMode::ALL / LintCategory::ALL instead of hardcoded strings, within the 450 budget. (4) Task 2 scope now includes src/mcp/tools/, skills/acdd/ and website/ for no_baseline parity; task 1 scope includes src/format/core.rs.'
    deferred_findings:
    - 'file-domain-clusters arch_review round 2 (arch-reviewer-opus-2), non-blocking follow-ups for complexity-absolute-ceiling (which owns crates/acdd-core/src/lint.rs and db/lint/): (1) The effective limit expression max_cognitive_complexity.unwrap_or(DEFAULT_COGNITIVE_COMPLEXITY_LIMIT) now appears in two places: file_domains::classify_files and syntax::collect_cognitive_complexity_violations. Same semantics, so analyze and lint agree today. Task 2 touches ComplexityLimits for the ceiling anyway and could add one ComplexityLimits::effective_cognitive_limit() used by both. (2) analyze_file_domains gets the stored config through load_validated_architecture_and_rules, which also loads and validates every indexed doc rule that analyze does not need. resolve_architecture is pub(super) in db/lint/rules.rs, outside task 1 scope; widening it to pub(crate) would drop that extra work. (3) classify_files reports oversized callables even when syntax.cognitive_complexity_exceeded is listed in disabled_rules. That is acceptable for a split-planning diagnostic; just be aware of it.'
    - 'file-domain-clusters impl_review round 2 (impl-reviewer-opus-2), non-blocking: (1) Cluster lines are summed per unit after a per-unit interval union, so two different units whose ranges overlap in space (for example a nested fn indexed without a contains edge to its parent) would be counted twice. Not seen in practice: none of the 296 listed workspace files has cluster lines above prod_lines. (2) Net prod LOC is exactly 450 raw lines (file_domains.rs 391 + tracked +122/-63), so there is no headroom left for later polish on this task.'
    - 'complexity-absolute-ceiling arch_review (arch-reviewer-opus-4), non-blocking: (1) The 3-line schema_invalid copy in crates/acdd-core/src/lint/rule_examples.rs is accepted. It is below the 5-line clone threshold, and super::schema_invalid would create a lint.rs<->rule_examples cycle under ARCH-ACYCLIC-WORKSPACE-MODULES. The proper owner is acdd_core::errors (for example an AcddError::schema_invalid constructor), which would also absorb the same local helpers in crates/acdd-core/src/lint.rs, config/loader.rs:31 and config/schema.rs:654. That is out of task scope; owner: a later acdd-core hygiene pass. (2) MCP code_map_lint silently ignores no_baseline when list_rules=true, while the CLI rejects --no-baseline --list-rules. The MCP surface has no flag-conflict validation for list_rules generally. (3) report_cognitive_complexity: max_cognitive_complexity_ceiling.unwrap_or(limit) in the ceiling message is unreachable fallback (above_ceiling implies Some). (4) The complexity rule id is special-cased twice (design_depth::evaluate_builtin_rules continue + eval_single_fixture if). It could move to one dispatch if eval ever gains a second baseline-aware rule.'
    - 'complexity-absolute-ceiling impl_review round 2 (impl-reviewer-opus-4): PASS. Non-blocking follow-ups: (1) MCP code_map_lint no_baseline has no MCP-surface test, neither the listing nor the new ensure!(list_rules && no_baseline) rejection (reachable: both are plain serde bools). The core behavior is proven via run_lint_with_diff in selector_ergonomics and CLI live counts. A row in tests/mcp/lint_surface.rs would close ADR 0006 parity proof. (2) Stale run_lint references after the wrapper deletion, out of task write scope, for the documentation scan: docs/architecture/indexing.md:41 ''(run_lint)'', symbol anchors ''run_lint'' in docs/memories/indexing-and-linker.md:71,87 and docs/memories/mcp-cli-and-surfaces.md:101 (now dangling; should become run_lint_with_diff), plus comment-only mentions in tests/query_context/live_edit_pulse.rs:1291, tests/core/arch_lint.rs:2443, tests/commitment_integrity/state_boundaries.rs:727,789,839. (3) The schema_invalid copy in rule_examples.rs still emits an arch.design_depth.pass_through warn (as does the parent copy in lint.rs:16); accepted per #1124, owner is a later acdd_core::errors hygiene pass.'
  metrics_summary:
    decisions_count: 4
    deferred_findings_count: 4
    failed_traces: 0
    passed_traces: 17
    task_receipts_count: 2
    tasks_cancelled: 0
    tasks_completed: 2
    tasks_total: 2
    total_claims: 24
    total_review_cycles: 4
    total_traces: 17
---

# LN-004: File-domain cohesion analysis and an absolute cognitive-complexity ceiling

Adds the tooling that `INV-SPLIT-ALONG-DOMAIN-SEAMS` ([modularity](../../architecture/modularity.md#single-owner-and-modularity-invariants)) needs. It runs before [LS-005](../LS-005-field-leak-fidelity-and-design-depth-remediation.md), which splits oversized files, and [LS-006](../LS-006-cognitive-complexity-staged-remediation.md), which pays down complexity debt.

Problem measured on `dev` after `LN-003`:

- `syntax.file_prod_lines_exceeded` reports 63 files above 1000 lines (38 above the 1200 error ceiling) but gives no hint where the domain seams are. A prototype of connected components over intra-file edges found 11 clusters in `src/format/presentation.rs`, but a single cluster in `crates/acdd-index/src/linker/rust/value_flow.rs` (3240 lines, 43 symbols). That file is large because of its callables, not because it mixes domains. Plain connected components also merge domains through facade symbols, so the analysis must discount hubs.
- `syntax.cognitive_complexity_exceeded` flags only growth against the Git baseline, so 521 production callables above the limit of 20 (120 above 40, 31 above 60, max 155) report nothing.

## Tasks in this milestone

### task: file-domain-clusters

```yaml
task_ref: file-domain-clusters
target: Add deterministic file-domain clustering with hub discounting and multi_domain / oversized_callables classification as an analyze mode with CLI/MCP parity, and attach the classification and split plan to syntax.file_prod_lines_exceeded diagnostics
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
tags:
- default
contract_revision: 2
status: completed
receipt:
  run_id: LN-004-file-domain-a-20261210081606-625016-1
  node_cursor: root:file-domain-clusters.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-opus-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 4a56fd8a3bc1efda151f1c4d9b26598041c4b3b6
  committed_oid: 0c47a07230aeb4585fc042bf19c5eba642231f52
  accepted_at: 2026-12-10T10:09:01.632Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~450` net prod LOC (owner-approved 2026-12-10: CLI/MCP/format parity and the guide derived from the mode enums). Reuse the existing graph readers in `crates/acdd-index/src/db/analyze/`; add no new subsystem.

### task: complexity-absolute-ceiling

```yaml
task_ref: complexity-absolute-ceiling
target: Add an absolute cognitive-complexity ceiling reported regardless of the Git baseline, keep the growth-only ratchet between limit and ceiling, make the full debt listable without a baseline, set the ceiling to 60, and prove it with lint eval fixtures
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
extended_scope:
- path: crates/acdd-index/src/db/analyze/file_domains.rs
  reason: auto:lazy_scope
depends_on:
- file-domain-clusters
tags:
- default
contract_revision: 3
status: completed
receipt:
  run_id: LN-004-file-domain-a-20261210081606-625016-1
  node_cursor: root:complexity-absolute-ceiling.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-opus-2
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 50baab33acf01923c98b32a250260e673077d912
  committed_oid: d4942df9773911064b1079e798f988b455ad2495
  accepted_at: 2026-12-10T10:58:13.247Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~200` net prod LOC (owner-approved 2026-12-10: `baseline_files` eval fixtures for AC-03 and CLI/MCP `no_baseline` parity).
