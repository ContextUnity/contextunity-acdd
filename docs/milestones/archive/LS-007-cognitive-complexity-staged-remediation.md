---
id: LS-007-cognitive-complexity-staged-remediation
title: Staged cognitive-complexity remediation down to the limit
doc_type: contract
status: completed
depends_on:
- LN-004-file-domain-analysis-and-complexity-ceiling
- LS-005-field-leak-fidelity-and-design-depth-remediation
- AR-009-design-depth-remediation-and-compiler-lint-enforcement
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- .acdd/lint/
- tests/
- docs/reference/
- ROADMAP.md
- CHANGELOG.md
- docs/milestones/LS-007-cognitive-complexity-staged-remediation.md
invariants:
- 'INV-COMPLEXITY-CEILING-ONLY-DESCENDS: Each task lowers the absolute cognitive-complexity ceiling in `.acdd/lint/zones.yaml` only after every production callable is at or below the new value, and no task raises it.'
- 'INV-BEHAVIOR-PRESERVING-REFACTOR: Remediation changes structure only. Existing tests pass unchanged, net production LOC stays near zero, and every decomposition follows `INV-SPLIT-ALONG-DOMAIN-SEAMS` without introducing `pass_through`, `shallow_module`, or `wide_directory` warnings.'
acceptance_criteria:
- 'AC-01: GIVEN the 31 production callables above 60 and the `oversized_callables` files deferred by LS-005, WHEN `reduce-complexity-above-60` completes, THEN no callable exceeds 40, those files are within 1200 lines, and the ceiling is 40.'
- 'AC-02: GIVEN the callables between 21 and 40, WHEN `reduce-complexity-above-20` completes, THEN no production callable exceeds 20, the ceiling equals the limit, and `syntax.cognitive_complexity_exceeded` reports 0 warnings without an `allow.yaml` entry.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
closure:
  status: completed
  closed_at: 2026-12-16T05:46:13.680Z
  target_base: dev
  target_base_commit: a5cef2a36018e68bc248fcd29d7391835dc71c66
  task_receipts:
    reduce-complexity-above-20:
      run_id: LS-007-cognitive-com-20261215153249-3017929-1
      node_cursor: root:reduce-complexity-above-20.deliver
      gate_id: deliver
      worker_id: agy-deliver-ls007-w2
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 6611ae1bc8874425f37620c6cdaef7252753593e
      committed_oid: 5e81bf0f24b8e3cd0359963c88005b96e18f78e1
      accepted_at: 2026-12-16T01:29:15.063Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    reduce-complexity-above-60:
      run_id: LS-007-cognitive-com-20261215153249-3017929-1
      node_cursor: root:reduce-complexity-above-60.deliver
      gate_id: deliver
      worker_id: agy-deliver-ls007-w1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 69ffeaba57852b6cae767b1f65fb3e063f8c2a50
      committed_oid: 1dd6d1205860b91c962313600e680bf4848b3b41
      accepted_at: 2026-12-16T00:30:16.029Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    rename-aware-lint-baseline:
      run_id: LS-007-cognitive-com-20261215153249-3017929-1
      node_cursor: root:rename-aware-lint-baseline.deliver
      gate_id: deliver
      worker_id: grok-deliver-ls007-w0
      claim_revision: 1
      contract_revision: 1
      candidate_tree: c0e31103355a9cfd623a523068db3a2bc2b975f2
      committed_oid: 6b4220eac5f3a271ba7b85c40473500518eaf092
      accepted_at: 2026-12-15T18:02:00.506Z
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
      LS-007 Architectural Decision (blueprint_synthesis):

      1. Rename- and split-aware complexity baseline (Wave 0: rename-aware-lint-baseline):
         - Weighed two designs:
           (A) Git -M/-C path-rename map only: rejected because multi-file domain splits (e.g. splitting a 1500-line file into 3-4 submodules where each extracted file is <50% of the original or untracked in the working tree) and cross-file moves between two modified files do not produce Git R/C entries, leaving moved callables falsely reported as 'new' (blackboard #1289), and it cannot cover in-memory BaselineSource::Files fixtures.
           (B) Two-tier baseline resolution via disappeared-baseline origin pool (SELECTED):
               Tier 1 keeps the fast exact (path, qualname) lookup against the baseline blob at the same path.
               Tier 2 runs lazily only when an in-band over-limit callable misses Tier 1: BaselineSource exposes changed/deleted/renamed baseline origin paths (via one canonical NUL-delimited Git diff helper in acdd_core::git, or all baseline_files for BaselineSource::Files), batch-reads those baseline blobs once via read_git_blobs_at_paths_batch, and matches missed callables only against baseline callables that no longer exist at their baseline (path, qualname) in the current index (eliminating false suppression when an unrelated modified file still owns a homonym). Prefer direct rename/same-parent-directory origin, fall back to unique same-language match, and fail closed (conservative minimum or 'new' on unresolvable ambiguity).
         - crates/acdd-core/src/git.rs (currently 1298 prod lines) MUST end strictly smaller than baseline in Wave 0 to respect INV-SPLIT-ALONG-DOMAIN-SEAMS and the file_prod_lines_exceeded error ratchet.

      2. Staged complexity & oversized_callables remediation (Waves 1 & 2):
         - Live inventory at baseline 2ed37521: 28 callables >60 (max 155), 84 callables in 41..60 (112 total >40), 380 callables in 21..40 (492 total >20); 14 non-cohesive production files >1200 prod lines (1 in acdd-core, 12 in acdd-index, 1 in src) plus 2 cohesive files (profile.rs, inputs.rs) kept as warnings per LS-005.
         - Wave 1 (reduce-complexity-above-60) decomposes all 112 callables >40 (prioritizing the 28 >60 and high-churn files), shrinks all non-cohesive >1200-line files below 1200 lines along domain seams, and lowers max_cognitive_complexity_ceiling from 60 to 40 in .acdd/lint/zones.yaml.
         - Wave 2 (reduce-complexity-above-20) decomposes all remaining 380 callables in 21..40 and lowers max_cognitive_complexity_ceiling to 20 (equal to the limit), achieving 0 syntax.cognitive_complexity_exceeded warnings without any allow.yaml entries.
         - Guardrails: pure behavior-preserving refactors only; zero new allow.yaml suppressions; zero shallow_module, pass_through, wide_directory, dead_tails, or >=5-line clone regressions; preserve INV-CORE-LEAF, INV-STATE-NO-INDEX, INV-STATE-PURE-MACHINE, INV-STATE-SQLITE-CONFINED, INV-GIT-SINGLE-OWNER, and INV-SURFACE-COMPATIBILITY.
    - 'Coordinator decision on #1818 (per owner directive: simplest design, no over-engineering): the rename ratchet credits a moved callable only via a Git rename edge or an unambiguous (language, file-relative name) 1:1 match. Ambiguous moves (several origins or destinations) report as new by design: fail-closed toward reporting, never hiding debt, no directory-proximity or score tie-breaking heuristics. #1818 (same-directory preference in an ambiguous pool) is a heuristic feature request, not a defect; do not reject on it.'
    - '{"approved_max_net_loc": 210, "reason": "Coordinator one-time raise 180->210 for #1827: origin and destination sets must be restricted to callables and include unscored baseline callables; round 4 is at ~179."}'
    - '{"approved_max_net_loc": 6600, "reason": "444 production callables decomposed across 274 files (~14.7 rustfmt-formatted signature/helper lines per callable); verified 0 duplicates, 0 dead_tails, 0 shallow_module/pass_through, 0 lint errors, 0 new subsystems. Blueprint 450 LOC (~1 line/callable) was physically infeasible."}'
    deferred_findings:
    - 'Non-blocking follow-ups from round-2 impl_review of reduce-complexity-above-60 (for reduce-complexity-above-20 or pre-run_tests polish): (1) crates/acdd-index/src/languages/python/value_flow/mod.rs:11-12,17-19 (reached via languages/mod.rs include!, so skipped by cargo fmt --all -- --check) has 2 rustfmt --edition 2021 import-order/wrap diffs that scripts/check-full-repo.sh:111 (git ls-files -z -- ''*.rs'' | xargs -0 rustfmt --edition 2021 --check --) will check once committed; (2) crates/acdd-core/src/git/mod.rs:13-17 re-exports GitLogSnapshot (whose public commits field uses GitLogCommit -> GitLogFileChange) without re-exporting GitLogCommit and GitLogFileChange from private mod history.'
  metrics_summary:
    decisions_count: 4
    deferred_findings_count: 1
    failed_traces: 9
    passed_traces: 20
    task_receipts_count: 3
    tasks_cancelled: 0
    tasks_completed: 3
    tasks_total: 3
    total_claims: 46
    total_review_cycles: 4
    total_traces: 30
---

# LS-007: Staged cognitive-complexity remediation down to the limit

Pays down the complexity debt made visible by [LN-004](LN-004-file-domain-analysis-and-complexity-ceiling.md). On `dev` after `LN-003`, 521 production callables exceed the limit of 20: 120 exceed 40, 31 exceed 60, and the maximum is 155.

The ceiling descends in stages so each step is reviewable and cannot regress. Prioritize callables in files with high change frequency (`code_map_analyze(mode="hotspots" | "cochange")`); a complex callable nobody touches pays off last.

## Tasks in this milestone

### task: rename-aware-lint-baseline

```yaml
task_ref: rename-aware-lint-baseline
target: Make the Git-baseline complexity ratchet follow file renames and moves, so a callable moved to another file keeps its baseline score and is not reported as new growth while its --no-baseline score is unchanged; prove it with a moved-file row in the existing lint matrix and document the behavior in the lint reference
scope:
- crates/acdd-core/src/git.rs
- crates/acdd-index/src/db/lint/
- tests/core/
- docs/reference/
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-007-cognitive-com-20261215153249-3017929-1
  node_cursor: root:rename-aware-lint-baseline.deliver
  gate_id: deliver
  worker_id: grok-deliver-ls007-w0
  claim_revision: 1
  contract_revision: 1
  candidate_tree: c0e31103355a9cfd623a523068db3a2bc2b975f2
  committed_oid: 6b4220eac5f3a271ba7b85c40473500518eaf092
  accepted_at: 2026-12-15T18:02:00.506Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~150` net prod LOC. Lands before the remediation tasks, whose domain-seam splits move callables between files (blackboard #1182, owner decision #1171). This includes callables moved into new files by a split, not only whole-file renames: the language-module format hotfix split `python/mod.rs`, `rust/value_flow/expr.rs`, and `typescript/mod.rs`, and ten unchanged callables (for example `call_field_expression_expr` at 52) now report as new (blackboard #1289). Any rename detection goes through the canonical Git owner, and `crates/acdd-core/src/git.rs` must end smaller if touched.

### task: reduce-complexity-above-60

```yaml
task_ref: reduce-complexity-above-60
target: Decompose the callables above cognitive complexity 40 into named domain steps, starting with the 31 above 60, shrink the oversized_callables files deferred by LS-005 below 1200 lines, and lower the ceiling to 40
scope:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- .acdd/lint/
- docs/architecture/
- docs/adr/
- docs/memories/
- docs/reference/
- tests/
depends_on:
- rename-aware-lint-baseline
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-007-cognitive-com-20261215153249-3017929-1
  node_cursor: root:reduce-complexity-above-60.deliver
  gate_id: deliver
  worker_id: agy-deliver-ls007-w1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 69ffeaba57852b6cae767b1f65fb3e063f8c2a50
  committed_oid: 1dd6d1205860b91c962313600e680bf4848b3b41
  accepted_at: 2026-12-16T00:30:16.029Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: refactor-only, net prod LOC near zero. Split into per-crate subtasks if one builder cannot finish it. The deferred file list is the `LS-005` split receipt (blackboard #1245 as corrected by #1251: 35 `oversized_callables` files, plus 3 `cohesive` files left as warnings); it includes `src/state_bridge/common.rs` and `ast/visitor.rs`, whose growth reviewers flagged (blackboard #1149, #1163, #1193), and `crates/acdd-index/src/db/lint/hygiene/dead_tails.rs` (~1,189 prod lines; `wire_indexed_callbacks_and_unresolved_receivers` cc=111, `load_dead_tails_graph` cc=59, `seed_manifest_entrypoints` cc=48) (LN-005 blackboard #1410).

### task: reduce-complexity-above-20

```yaml
task_ref: reduce-complexity-above-20
target: Decompose the remaining callables between cognitive complexity 21 and 40, then set the ceiling equal to the limit of 20
scope:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- .acdd/lint/
- docs/architecture/
- docs/adr/
- docs/memories/
- docs/reference/
- tests/
depends_on:
- reduce-complexity-above-60
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-007-cognitive-com-20261215153249-3017929-1
  node_cursor: root:reduce-complexity-above-20.deliver
  gate_id: deliver
  worker_id: agy-deliver-ls007-w2
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 6611ae1bc8874425f37620c6cdaef7252753593e
  committed_oid: 5e81bf0f24b8e3cd0359963c88005b96e18f78e1
  accepted_at: 2026-12-16T01:29:15.063Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | **Budget**: refactor-only, net prod LOC near zero. Split into per-crate subtasks. Includes `resolve_inferred_receiver_member`, which grew from 34 to 37 in `LS-005` (blackboard #1182).
