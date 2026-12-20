---
id: LN-007-architecture-cleanliness-index-and-debloat-workflow
title: Architecture cleanliness (AI-slop) index, repository scorecard command, and built-in debloat workflow
doc_type: contract
status: completed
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
closure:
  status: completed
  closed_at: 2026-12-20T22:38:49.395Z
  target_base: dev
  target_base_commit: 45b2ef4d2695c8d192f0590fd2d0afc6c9b4c4ee
  task_receipts:
    builtin-debloat-workflow:
      run_id: LN-007-architecture--20261220182643-1383525-1
      node_cursor: root:builtin-debloat-workflow.deliver
      gate_id: deliver
      worker_id: ln007-w2-deliver
      claim_revision: 1
      contract_revision: 4
      candidate_tree: 78a693d8b591c955cdc800595b3ef0323b28740a
      committed_oid: b6feb77b8f71bd2ba0c4bf456b605dcf5d08c6ad
      accepted_at: 2026-12-20T22:11:00.873Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    cleanliness-score-engine-and-hotspots:
      run_id: LN-007-architecture--20261220182643-1383525-1
      node_cursor: root:cleanliness-score-engine-and-hotspots.deliver
      gate_id: deliver
      worker_id: ln007-w0-deliver
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 6eb65ea6b735c2c615a3a277f572c81c89e0eb61
      committed_oid: a9d75fa256e34710bdaaef8804da58c6bf6f43e0
      accepted_at: 2026-12-20T19:45:40.732Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    score-cli-mcp-and-rule-suggestions:
      run_id: LN-007-architecture--20261220182643-1383525-1
      node_cursor: root:score-cli-mcp-and-rule-suggestions.deliver
      gate_id: deliver
      worker_id: ln007-w1-deliver
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 35562196c4248bdcf55cbc47e31ddaa435a5d77d
      committed_oid: 917ddd79bc13839d8127269f42d33e4948b79fa6
      accepted_at: 2026-12-20T21:05:16.387Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - 'LN-007 Blueprint Decision: (1) Single canonical owner for deterministic 6-axis Architecture Cleanliness / AI-Slop Index scoring in crates/acdd-index/src/db/analyze/score.rs reading strictly from existing lint evaluators (db/lint/{arch,design_depth,hygiene,duplicates,docs_lint,allow}), db/traversal/{duplicates,dead_tails}, and db/analyze/hotspots (PageRank centrality), exposed via AnalyzeMode::Score without duplicating AST scanners or heuristics. (2) Zero new MCP tools: extend existing code_map_analyze with mode=''score'' alongside new CLI acdd score (new src/cli/score.rs to keep src/cli/args.rs under 1000 LOC) and deterministic .acdd/lint/ rule synthesis reusing acdd-lint schema owners. Consumer catch: src/state_bridge/code_domain/command.rs::dispatch_analyze must permit base for AnalyzeMode::Score. (3) Ship embedded crates/acdd-state/src/workflow/embedded/debloat.yaml registered in inherit.rs using existing WorkflowDef v2 primitives only (zero new state-machine primitives, zero acdd-index deps in acdd-state). (4) Protected paths (Cargo.toml, crates/*/Cargo.toml, .acdd/workflows/**) remain untouched. Disjoint sequential waves: W0 cleanliness-score-engine-and-hotspots (~400 LOC) -> W1 score-cli-mcp-and-rule-suggestions (~350 LOC) -> W2 builtin-debloat-workflow (~300 LOC).'
    - 'LN-007 Blueprint Decision R2 (revises #2519, resolves #2520 F1/F2/N1/N2): (1) F1 AC-02 baseline scorecard: Choose Option A. Host layer src/state_bridge/code_domain/score_baseline.rs (via WorkspaceServices and acdd_core::git) materializes <ref> into a confined RAII temp directory (symlink-rejected, zero worktree mutation, zero cross-project leakage; project_isolation invariant), indexes it with the existing acdd-index pipeline, and runs the same AnalyzeMode::Score. Wave 0 score.rs exposes a pure compute_score_delta(before, after) function over two scorecards rather than misusing pub(in crate::db::lint) BaselineSource/RevisionScope. (2) F2 AC-04 verify_score & debloat.yaml: Wire verify_score through a new host domain check code.score in src/state_bridge/code_domain/ (run_check + observe_freshness) consuming DomainCheckReq.baseline_ref and with: threshold (default min_delta=0.0), failing closed when baseline_ref is missing/unresolvable or score_after < score_before + min_delta, and emitting before/after scorecards + deltas into DomainCheckOutcome/CheckResultRecord for the handoff receipt. Map lock_rules to existing lint.lint and test non-regression to repo-bound verify_all. (3) N1 feature=''lint'': Keep AnalyzeMode::Score always present in AnalyzeMode; follow file_domains.rs:322 #[cfg(feature = ''lint'')] gating so non-lint builds explicitly report lint-backed axes as partial_coverage/unavailable rather than fabricating zero violations. (4) N2 scope & single owner: Sole canonical owner for deterministic rule suggestion synthesis is crates/acdd-index/src/db/analyze/score_suggest.rs, reusing acdd-lint ArchRuleSpec::validate / ArchitectureConfig::validate / RuleSettings::validate as read-only schema dependencies. Wave 1 explicitly requires src/state_bridge/ in task scope (already in LN-007 top-level owners:). Budgets: W0 420 / W1 440 / W2 300 prod LOC; protected_paths untouched.'
    - 'LN-007 Blueprint Decision R3 (resolves #2522 R2-F1): Updated docs/milestones/LN-007-architecture-cleanliness-index-and-debloat-workflow.md and ran acdd sync (updated_nodes=21, spec_digest=fb1ec165dbe008296e3af542a7fbcae75f64a662ca910fee2a5955261ff97b90): (a) moved src/state_bridge/ from builtin-debloat-workflow scope to score-cli-mcp-and-rule-suggestions scope; (b) added crates/acdd-state/tests/ to builtin-debloat-workflow scope; (c) synced W0/W1/W2 targets and budgets (~420/~440/~300) with R2; (d) noted ARCH-TEMPDIR-SINGLE-OWNER / ARCH-SCOPED-TEMPDIR-SINGLE-OWNER reuse requirement for score_baseline.rs. Disjoint task scopes verified, zero TASK_SCOPE_CONFLICT.'
    - '{"approved_max_net_loc": 900, "reason": "Full 6-axis Scorecard DTOs + dual cfg(feature=lint)/not(lint) collectors + zero field_leak/allow with cog-complexity <= 20 cleanly fits in ~800-870 LOC (<1000 ceiling). Move uncalled compute_score_delta/ScoreDelta/AxisDelta to Wave 1 where score_baseline.rs provides the first real production caller, avoiding fake callers and allow.yaml suppressions."}'
    - '{"approved_max_net_loc": 950, "approved_score_query_budget_secs": 60, "reason": "Full 6-category evaluate_lint takes 13-25s on a 1,526-file workspace in debug builds (hotspots alone is 0.4s). Authorize 60s QueryBudget strictly for AnalyzeMode::Score while keeping all other analyze modes at 2s, and raise net_loc cap from 900 to 950 for typed duplicate_lines field + is_public fix (keeping score.rs < 1000 LOC)."}'
    - 'Wave 1 build verified green (exit_code=0, lint 0 errors/139 rules, clippy -D warnings clean, duplicates 0, dead_tails 0, tests/acdd/score_contract.rs passed 0.47s). Scope note (blueprint_gap): extended scope to crates/acdd-core/src/ to register check("score") in SubsystemId::Code.decl().checks (subsystems.rs) and add materialize_git_tree in acdd_core::git::blobs (reusing ScopedTempDir + write_new_confined + cat-file --batch to satisfy ARCH-SCOPED-TEMPDIR-SINGLE-OWNER and INV-GIT-SINGLE-OWNER). Budget overrun escalation: measured net_loc=663 vs max_net_loc=440 (+223 LOC) across 14 files (core blobs.rs +60, score_suggest.rs 131, score_baseline.rs 296, cli/score.rs 64, format/analyze.rs +62, command/mod/args/mcp +45, tests/acdd/score_contract.rs ~170). Requesting coordinator review/decision on approved_max_net_loc=700 for task:score-cli-mcp-and-rule-suggestions before submit.'
    - '{"approved_max_net_loc": 700, "reason": "Includes compute_score_delta/ScoreDelta/AxisDelta deferred from Wave 0 (#2526/#2527), confined materialize_git_tree in acdd-core/src/git/blobs.rs reusing ScopedTempDir/write_new_confined, score_suggest.rs, code.score domain check, and thin CLI/format wiring (args.rs at 986 < 1000)."}'
    - 'R2 build fixes complete and verified green (acdd verify exit_code=0, lint 0 errors/139 rules, clippy -D warnings clean, duplicates 0, dead_tails 0, score_contract test passed 1.37s, live acdd score --suggest-rules verified emitting 6 enforcing settings: overrides). All R1 findings resolved (#2550 F1-F4, #2551 F1/F2/F3/F4/F5/F7). Measured net_loc=761 vs approved 700 (+61 LOC from enforcing settings: RuleOverride/RuleSettings::validate(), propose_for_signal complexity split, worktree-isolated helpers, typed BaselineScoreReport, fail-closed submodule/non-blob/missing-blob checks, and stronger F3 assertions). Requesting approved_max_net_loc=780 before submit.'
    - '{"approved_max_net_loc": 780, "reason": "R2 fixes for #2550 and #2551 added worktree isolation (open_code_db_readonly_result, resolve_worktree_config, index_generation), fail-closed submodule/blob rejection, enforcing RuleSettings overrides (zero builtin no-ops), typed BaselineScoreReport with 6-axis receipt deltas, and docs (+61 net LOC: 761 vs 700)."}'
    - 'R3 build fixes for #2555 (F2/F3/F4/F5/F8) complete and verified green (acdd verify exit_code=0, lint 0 errors/139 rules, clippy -D warnings clean, duplicates 0, dead_tails 0, score_contract passed 0.45s). Measured net_loc=848 vs approved 780 (+68 LOC from analyze_score_card/CodeMapReader::analyze_score typed path, metadata-driven threshold_options_for_builtin + OptionKind/OptionValue re-export, render_score_delta Markdown table, and submodule/receipt/lint-salt assertions). Requesting approved_max_net_loc=860 before submit.'
    - '{"approved_max_net_loc": 860, "reason": "R3 fixes for #2555 added typed CodeMapReader::analyze_score end-to-end (zero JSON round-trip), before/after scorecards in code.score receipt, metadata-driven OptionKind threshold proposals, Markdown per-axis delta table, and submodule/freshness/doc updates (+68 net LOC: 848 vs 780)."}'
    - 'R4 build fixes for #2558/#2559 complete and verified green (acdd verify exit_code=0, lint 0 errors/139 rules, clippy -D warnings clean, duplicates 0, dead_tails 0, tests/acdd passed 0.50s, tests/mcp cli_score_and_mcp_code_map_analyze_score_match_exactly passed 1.42s). Measured net_loc=869 vs approved 860 (+9 LOC from tightened threshold/severity proposals, direct typed analyze_score in cli/score.rs, and real MCP parity test). Requesting approved_max_net_loc=880 before submit.'
    - '{"approved_max_net_loc": 880, "reason": "R4 fixes for #2558/#2559 tightened score_suggest non-default thresholds/severity, added real MCP code_map_analyze(mode=score) parity test, updated MCP tool description, and removed Scorecard JSON round-trip in cli/score.rs (+9 net LOC: 869 vs 860)."}'
    - 'R5 build fixes for #2564/#2565 (R4-F1/F2/F3/F4) complete and verified green (acdd verify exit_code=0, lint 0 errors/139 rules, clippy -D warnings clean, tests/acdd passed 0.77s, tests/mcp passed 1.82s). Measured net_loc=909 vs approved 880 (+29 LOC from never-downgrade severity check, single-pass --suggest-rules, --top 0 support, concrete default-diff assertions, and MCP base=HEAD delta parity + --top 0 test). Requesting approved_max_net_loc=920 before submit.'
    - '{"approved_max_net_loc": 920, "reason": "R5 fixes for #2564/#2565 prevented Error->Warn downgrade in score_suggest, added concrete default-inequality test assertions, fixed --top 0, removed duplicate scorecard computation under --suggest-rules, and added base=HEAD delta parity + --top 0 assertions in MCP test (+29 net LOC: 909 vs 880)."}'
    - '{"approved_max_net_loc": 320, "reason": "R4 fixes for #2584 added resolve_target_base_and_commit reusing canonical resolve_git_commit for explicit --target-base + managed worktree (keeping cog-complexity <= 20) and tightened negative E2E assertions (+17 net LOC: 317 vs 300)."}'
    - '{"approved_max_net_loc": 330, "reason": "R5 unified creates_managed predicate + immutable worktree_base OID + ResolvedTargetBase alias for #2588 (+4 net LOC: 324 vs 320)."}'
    deferred_findings:
    - 'arch_review R4 non-blocking: (N1) analyze/mod.rs:111 still uses an inline Duration::from_secs(60) for AnalyzeMode::Score; value is approved by #2539 but AR3-F3 asked for a named score budget constant beside QueryBudget::new (paging.rs:213) - fold into W1 when touching the dispatcher. (N2) score.rs:857 rank_hotspots tie-breaks on finding_count before path/symbol; slice edge case says equal impact+centrality orders by canonical path/symbol. Deterministic either way; the R4 test only exercises finding_count==1 ties. Impl-review concern, not an architecture violation.'
    - 'arch_review R2 deferred (non-blocking): (1) score_contract.rs proves freshness-salt sensitivity via min_delta only; lint-config sensitivity holds by construction (resolve_worktree_config reloads worktree acdd.yaml/.acdd/lint and lint_config_digest hashes the ArchitectureConfig), but the fixture has no acdd.yaml so a lint-change salt assertion would hit the fallback path; consider adding a minimal acdd.yaml to the fixture in builtin-debloat-workflow. (2) RuleSuggestion.kind is a String (''settings''|''rule''); a closed serde enum would match the closed-type guidance. (3) run_score_with_baseline is a thin Value wrapper over the typed fn; could be inlined at dispatch_analyze.'
    - 'arch_review R1 (C) note: in debloat.yaml, lock_rules is the only non-initial gate without an explicit need: [remediate]. The pass chain orders it correctly, but adding need: would make it consistent with its sibling gates. Also #2575 (available_workflows in src/state_bridge/docs_domain/mod.rs:467 is missing ''debloat'') stays queued for polish; it is outside W2 scope.'
  metrics_summary:
    decisions_count: 17
    deferred_findings_count: 3
    failed_traces: 8
    passed_traces: 25
    task_receipts_count: 3
    tasks_cancelled: 0
    tasks_completed: 3
    tasks_total: 3
    total_claims: 60
    total_review_cycles: 2
    total_traces: 34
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
target: Implement deterministic 6-axis Architecture Cleanliness / AI-Slop Index scoring (0-100, grade A-F, size-normalized densities, and centrality-weighted Top-N highest-ROI remediation hotspots) in crates/acdd-index/src/db/analyze/score.rs reusing existing lint, duplicates, dead_tails, and map-centrality owners (with explicit partial-coverage metadata when built without feature='lint'), plus a pure compute_score_delta(before, after) function over two scorecards
scope:
- crates/acdd-core/src/
- crates/acdd-index/src/db/analyze/
- crates/acdd-index/src/db/
- tests/
- docs/architecture/
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-007-architecture--20261220182643-1383525-1
  node_cursor: root:cleanliness-score-engine-and-hotspots.deliver
  gate_id: deliver
  worker_id: ln007-w0-deliver
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 6eb65ea6b735c2c615a3a277f572c81c89e0eb61
  committed_oid: a9d75fa256e34710bdaaef8804da58c6bf6f43e0
  accepted_at: 2026-12-20T19:45:40.732Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~420` net prod LOC. Pure deterministic aggregation over existing graph & lint outputs (`INV-SINGLE-OWNER-SCORE-METRICS`).

### task: score-cli-mcp-and-rule-suggestions

```yaml
task_ref: score-cli-mcp-and-rule-suggestions
target: Implement confined host-side baseline snapshot materialization/indexing (src/state_bridge/code_domain/score_baseline.rs) and the code.score host domain check (DomainCheckReq.baseline_ref, with.min_delta, freshness, CheckResultRecord before/after scorecard), expose acdd score [--format markdown|json] [--base <ref>] [--top N] [--suggest-rules] on CLI (and read-only code_map_analyze mode='score' on MCP without adding a new MCP tool), plus single-owner deterministic candidate .acdd/lint/ rule synthesis in crates/acdd-index/src/db/analyze/score_suggest.rs validated via acdd-lint read-only validators
scope:
- crates/acdd-lint/src/
- crates/acdd-index/src/db/analyze/
- src/state_bridge/
- src/cli/
- src/mcp/
- src/format/
- tests/
- docs/reference/
extended_scope:
- path: crates/acdd-core/src
  reason: Register code.score in SubsystemId::Code.decl().checks (subsystems.rs) and add git tree materialization helper using ScopedTempDir under acdd_core::git to satisfy ARCH-SCOPED-TEMPDIR-SINGLE-OWNER and INV-GIT-SINGLE-OWNER
- path: crates/acdd-index/src/db/facade
  reason: Expose typed CodeMapReader::analyze_score to eliminate JSON serialize/deserialize round-trip in score_baseline.rs (impl_review R2 F2)
depends_on:
- cleanliness-score-engine-and-hotspots
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-007-architecture--20261220182643-1383525-1
  node_cursor: root:score-cli-mcp-and-rule-suggestions.deliver
  gate_id: deliver
  worker_id: ln007-w1-deliver
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 35562196c4248bdcf55cbc47e31ddaa435a5d77d
  committed_oid: 917ddd79bc13839d8127269f42d33e4948b79fa6
  accepted_at: 2026-12-20T21:05:16.387Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~440` net prod LOC. Zero new MCP tools (uses `code_map_analyze(mode="score")`).

### task: builtin-debloat-workflow

```yaml
task_ref: builtin-debloat-workflow
target: Ship embedded crates/acdd-state/src/workflow/embedded/debloat.yaml (audit -> plan -> remediate -> lock_rules [lint.lint] -> verify_score [code.score + verify_all] -> handoff receipt with before/after scorecard), update workflow catalog/docs/website, and prove end-to-end debloat run on a synthetic bloated fixture repository
scope:
- crates/acdd-state/src/workflow/
- crates/acdd-state/tests/
- tests/
- docs/reference/
- ROADMAP.md
- CHANGELOG.md
- website/
extended_scope:
- path: crates/acdd-state/src/context
  reason: Resolve root-gate baseline_ref from run target_base_commit for verify_score in worktree and in_place modes (R1-F1)
- path: crates/acdd-state/src/usecases
  reason: Populate Receipt.need_proofs from predecessor Passed trace check_results so handoff receipt preserves code.score scorecard (R1-F2)
- path: crates/acdd-state/src/types
  reason: Encapsulate receipt payload rewrite behind TransitionPlan/GateArtifactRecord methods to clear field_leak
depends_on:
- score-cli-mcp-and-rule-suggestions
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-007-architecture--20261220182643-1383525-1
  node_cursor: root:builtin-debloat-workflow.deliver
  gate_id: deliver
  worker_id: ln007-w2-deliver
  claim_revision: 1
  contract_revision: 4
  candidate_tree: 78a693d8b591c955cdc800595b3ef0323b28740a
  committed_oid: b6feb77b8f71bd2ba0c4bf456b605dcf5d08c6ad
  accepted_at: 2026-12-20T22:11:00.873Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | **Budget**: `~300` net prod LOC. Uses existing `WorkflowDef` v2 gates and proof checks (`INV-DEBLOAT-LOCKS-IN-GAINS`).
