---
id: LS-009-strict-lint-zero-debt-and-error-enforcement
title: Strict lint zero-debt remediation and error-level enforcement
doc_type: contract
status: completed
depends_on:
- AR-010-lint-crate-and-subsystem-registry
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-lint/src/
- crates/acdd-spec/src/
- crates/acdd-index/
- crates/acdd-state/src/
- crates/acdd-state/tests/
- src/
- tests/
- .acdd/lint/
- docs/
- ROADMAP.md
- CHANGELOG.md
- docs/milestones/LS-009-strict-lint-zero-debt-and-error-enforcement.md
invariants:
- 'INV-ZERO-LINT-DEBT: After this milestone closes, `acdd lint --categories all` reports 0 errors and 0 warnings across the entire workspace, `.acdd/lint/allow.yaml` holds `entries: []`, and no ratchet exemption or `severity: warn` downgrade masks a strict lint rule.'
- 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every oversized file or directory decomposition splits along cohesive domain seams without introducing pass-through wrappers, helper shredding, or compatibility re-export shims.'
acceptance_criteria:
- 'AC-01: GIVEN the 59 `arch.design_depth.field_leak` warnings, 1 `arch.design_depth.tangle`, 1 `syntax.cognitive_complexity_exceeded` (`crates/acdd-index/build.rs`), and remaining `arch.design_depth.wide_directory` warnings after `AR-010`, WHEN `remediate-field-leaks-tangle-and-dirs` completes, THEN all four rules report 0 warnings workspace-wide without adding `allow.yaml` entries.'
- 'AC-02: GIVEN the 23 `syntax.file_prod_lines_exceeded` files (>1000 prod LOC), 5 `duplicates.reuse_hint` warnings, and unpoliced `file_role = test` monoliths/clones, WHEN `remediate-oversized-files-and-test-hygiene` completes, THEN every production file sits at `<= 1000` prod LOC along domain seams, `duplicates.reuse_hint` reports 0 warnings, and built-in `syntax.test_file_lines_exceeded` (`<= 1500` lines) plus block-level `duplicates` on `file_role = test` report 0 violations.'
- 'AC-03: GIVEN ~176 over-exposed `pub` items in `crates/*/src/` with zero cross-crate callers, the 30 `.acdd/lint/allow.yaml` baseline entries (`29` `shallow_module`, `1` `wide_directory`), and warn-level / ratchet settings in `.acdd/lint/{design_depth,zones}.yaml`, WHEN `over-wide-visibility-and-strict-error-enforcement` completes, THEN built-in `arch.design_depth.over_wide_visibility` narrows intra-package/intra-module symbols to `pub(crate)`/private with 0 warnings, `.acdd/lint/allow.yaml` has `entries: []`, all strict design-depth and structural rules are enforced at `severity: error` (`max_file_prod_lines_error: 1000`, `max_test_file_lines: 1500`, `max_test_function_lines: 500`, `max_cognitive_complexity_ceiling: 20`), and `acdd lint --categories all` reports `0` errors and `0` warnings.'
- 'AC-04: GIVEN test callables of unbounded length and `syntax.weakened_assertion` still at `warn`, WHEN `remediate-oversized-files-and-test-hygiene` and `over-wide-visibility-and-strict-error-enforcement` complete, THEN built-in `syntax.test_function_lines_exceeded` (default ceiling `500` lines; `end_line - start_line` over indexed callables with `classification = test`; language-agnostic, no control-flow regex heuristics) reports 0 violations and `syntax.weakened_assertion` is promoted to `severity: error` under strict mode with 0 violations.'
required_skills:
- acdd
- code-quality
closure:
  status: completed
  closed_at: 2026-12-18T01:12:05.042Z
  target_base: dev
  target_base_commit: 85dea282645bbf806ae8dc45ce8a0c9915dba5dc
  task_receipts:
    over-wide-visibility-and-strict-error-enforcement:
      run_id: LS-009-strict-lint-z-20261217174915-1477327-1
      node_cursor: root:over-wide-visibility-and-strict-error-enforcement.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w2-ls009
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 0b023f61cfd54c3909640643f2098d90c13a89f1
      committed_oid: c25a7cf11d986b6e218a0906023c2a9f111cdaaa
      accepted_at: 2026-12-17T22:58:38.428Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    remediate-field-leaks-tangle-and-dirs:
      run_id: LS-009-strict-lint-z-20261217174915-1477327-1
      node_cursor: root:remediate-field-leaks-tangle-and-dirs.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w0-ls009
      claim_revision: 1
      contract_revision: 1
      candidate_tree: a5af7099d73e9ac9aad84e73bc8040ab9e639f53
      committed_oid: f63912755e69990c584ce42804b872f44f5df58c
      accepted_at: 2026-12-17T19:03:54.025Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    remediate-oversized-files-and-test-hygiene:
      run_id: LS-009-strict-lint-z-20261217174915-1477327-1
      node_cursor: root:remediate-oversized-files-and-test-hygiene.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w1-ls009
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 3b7deea0b7ed4a50f051bde11d60fd44c00f4eb0
      committed_oid: a727fb45a6e24068d1b86c3d280950c4e9b2b7a2
      accepted_at: 2026-12-17T21:10:11.496Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - 'LS-009 blueprint decision (architect-ls009). LIVE BASELINE (acdd lint --categories all, post-AR-010): 0 errors / 95 warnings = field_leak 59 (19 files), file_prod_lines_exceeded 22 (index 15, state 4, src 3), reuse_hint 5, wide_directory 3 (acdd-index/src 16, languages/python 17, languages/typescript 17), tangle 1 (linker/value_flow/evaluate.rs, 8-symbol SCC), cognitive_complexity 1 (acdd-index/build.rs::generate_profiles=25), NEW post-AR-010 drift: intra_crate_type_homonym 2 (ValidatedArchitectureRules re-export in db/reader/inspect.rs), shallow_module 1 (acdd-state workflow/validate/refs.rs), pass_through 1 (src/cli/lint.rs::run). allow.yaml 30 entries (29 shallow_module: core 3+paths symbol, index 16, state 8, spec 1, src 2; 1 wide_directory crates/acdd-index/src/languages, 35 entries). New-rule baselines: Rust test-role files >1500 lines = 0 (max 1383; JSON fixture tests/languages/fixtures/three_tier/pre_refactor.json 25590 lines must be out of scope: data languages are not measured), test callables >500 lines = 1 (tests/incremental/directory_slice.rs, 507), symbol-level test duplicates in tests/ and crates/acdd-state/tests = 0 groups. TARGET: every count = 0, allow.yaml entries: []. DECISIONS: (1) Ownership unchanged: declarations/options/severity defaults in acdd-lint settings/decl.rs (BuiltinRuleId/RuleOption/BUILTIN_RULES); evaluators in acdd-index db/lint (registry Evaluator dispatch); test-role duplicate pool in db/traversal/duplicates (include_tests path), no parallel scanner. (2) over_wide_visibility: weighed (A) new design_depth evaluator re-deriving public items + package scope from raw edges vs (B) reuse the public-surface facts already owned by hygiene/unused_public_api (should_track_public_item, EdgeEvidence, pkg_scope_for_path, export metas) lifted to a shared fact loader consumed by both rules. Chose B (INV-SINGLE-OWNER; one public-surface fact pass, loaded once when either rule is enabled). Flags only items with >=1 inbound edge where every consumer is inside the declaring package''s source root; zero-consumer items stay with dead_tails.unused_public_api; entrypoints, package facades/re-exports, trait/interface members, items reachable from cross-package signatures, and items consumed by out-of-root test files (integration tests) are exempt. (3) reuse_hint fidelity: the 45% cross-package hint scope_facts.rs::nearest_binding_scope -> acdd-state machine/tree.rs::resolve_relative_gate_target is a false positive (acdd-index may not depend on acdd-state); fix in canonical duplicate scan by suppressing hints whose owner package is not a declared dependency of the probe package (DependencyRegistry manifest facts), never by threshold edits or code contortion. Other 4 hints are real reuse. (4) Strictness is repository policy: promote via settings severity: error in .acdd/lint/{design_depth,zones}.yaml (incl. syntax.weakened_assertion, max_file_prod_lines_error 1000, new max_test_file_lines 1500 / max_test_function_lines 500, ceiling 20); built-in Warn defaults stay for other workspaces; new rules ship enabled with declared defaults. (5) Task 1 additionally clears homonym, refs.rs shallow_module, crates/acdd-index/src + languages/ wide_directory (languages/ allow entry deleted in task 3); task 2 also clears src/cli/lint.rs pass_through. Splits/regroupings must not introduce new shallow_module/pass_through/wide_directory/homonym findings and must not keep compatibility re-exports (INV-NO-DEAD-CODE-SHIMS). Parallel disjoint subtasks: T2 = {index ast+reader+semantic, index languages, index linker, state, host src, lint-engine rules}; T3 = {rule, per-crate narrowing+shallow remediation x5, strict config+docs}.'
    - 'LS-009 blueprint R2 (architect-ls009), closes #1989. [high] Wave 0 remediate-field-leaks-tangle-and-dirs: subtask index-languages-linker now owns src/state_bridge/, src/mcp/server/admission.rs, tests/, docs/{architecture,adr,reference,memories}/, and .acdd/lint/{rules,allow}.yaml. Callers of moved acdd-index modules move to the new canonical paths with no re-exports (INV-NO-DEAD-CODE-SHIMS). In .acdd/lint, only the path selectors of moved files are rebound 1:1: no new or deleted allow entries, no threshold, severity, or guarded_types changes (wave 2 still owns the deletions). Archived milestones and plans stay historical. Wave 0 subtask budgets 40+100+70+50 = 260 = task max_net_loc. [low] Wave 1: lint-engine 260 -> 250, so subtasks sum to 450 = task max_net_loc. [low] Wave 2: narrow-index is the only owner of narrowing acdd-index items, including those in db/lint/, after the rule subtask lands. Subtask budgets were rebalanced to 210+30+60+20+15+15 = 350 = task max_net_loc.'
    - 'LS-009 blueprint R3 (architect-ls009), closes #1991. F4: crates/acdd-index/build.rs + build_manifests.rs now have one owner, index-languages-linker, which also owns src/languages/. It handles both the generate_profiles complexity cut (25 -> <=20) and the new discovery: a profile can sit directly under languages/ or one level down in a family directory, and the manifests root follows manifests/. index-ast-reader-db drops build.rs (budget 100 -> 90; index-languages-linker 70 -> 120; task 260 -> 300). The byte-identical requirement is replaced by an invariant: feature gates, AVAILABLE/ENABLED_LANGUAGE_FEATURES, PROFILE_GROUPS order (by name), and lang-<name> names stay the same, and the duplicate-name assertion applies across families. F5: crates/acdd-index/AGENTS.md is added to index-languages-linker scope for 1:1 path rebinding. src 16 -> 15: docs_check.rs (0 in-crate callers) moves to docs/links.rs and docs.rs becomes docs/mod.rs, so acdd_index::docs is unchanged. The 3 external docs_check callers rebind with no re-export: src/state_bridge/docs_domain/mod.rs, src/cli/docs_check.rs (added to scope), and tests/core/docs_check.rs. Docs path refs are rebound in rules.yaml:704, docs/architecture/indexing.md, docs/reference/mcp-markdown-contracts.md, docs/memories/indexing-and-linker.md, specification-and-design-lifecycle.md link, and the spec_boundaries.rs path read. ast/, reader/, db/ are untouched by the move.'
    - '{"approved_max_net_loc": 1000, "decisions": {"profile_rs": "Split LanguageLinker into cohesive domain supertraits inside crates/acdd-index/src/languages/profile/ (all files < 1000 prod LOC) with pub trait LanguageLinker: <Supertraits> so &dyn LanguageLinker callers remain unchanged and zero shallow_module/cycles.scc are introduced.", "split_fallout": "Fix all 7 cycles.scc errors, remove all pub use re-export shims (INV-NO-DEAD-CODE-SHIMS) migrating callers to canonical paths, and fix all 11 field_leak and 5 shallow_module findings to 0.", "reuse_hint": "Add visibility reachability gating in duplicates.reuse_hint (do not suggest private or pub(super) candidates to unreachable modules, eliminating the 2 impossible require_is_shadowed hints structurally) and unify the 3 genuine reuse hints (strip_outer_parentheses, nearest_binding_scope, has_completed_or_cancelled_ancestor).", "test_duplicates": "Consolidate the ~40 repeated test boilerplate blocks in tests/ into shared helpers (tests/common/ or local table-driven helpers) so duplicates.block on test files is 0.", "test_fn_lines": "Keep inclusive end_line - start_line + 1 (500 passes, 501 fails)."}}'
    - '{"approved_max_net_loc": 600, "reason": "arch.design_depth.over_wide_visibility + shared public-surface fact loader (~150 prod LOC) plus structural splits eliminating all 29 shallow_module allow.yaml entries without shims (~395 prod LOC across 5 crates) account for +545 net prod LOC."}'
    - 'BUDGET REQUEST over-wide-visibility-and-strict-error-enforcement.build R2: all 3 findings fixed and verified (verify passed), but net prod LOC is +645 vs approved 600 (submit blocked GATE_VERIFICATION_FAILED). Overage is Rust/Python/TS embedded lint-eval examples (F1) offset by dedup of signature loads (F3). Please post {"approved_max_net_loc": 650} with node_id task:over-wide-visibility-and-strict-error-enforcement, then I resubmit.'
    - '{"approved_max_net_loc": 660, "reason": "10 new multi-language embedded lint eval fixtures for over_wide_visibility (Rust, Python, TypeScript) requested by #2008/#2009 add ~100 LOC (total +645 net prod LOC)."}'
    deferred_findings:
    - 'LS-009 blueprint R3 review nit (non-blocking): src/AGENTS.md:30 prose cites crates/acdd-index docs.rs & docs_check.rs; after wave-0 fold to docs/{mod,links}.rs rebind it in the pre-handoff documentation scan (not in index-languages-linker scope).'
    - 'integration_review R2 deferred (non-blocking): weakened_helpers::helper_credit computes BASELINE credit using CURRENT-graph Calls edges plus unique method-name matches. A baseline helper call that the current file no longer makes (e.g. crate::shared::old_check() -> new_check() with fewer asserts) therefore gets no baseline credit. Probe: old_check (4x assert_eq!) + 1 local assert_eq! replaced by new_check (1x assert!) is still FLAGGED via the strict count 1->0, but the total count reads 1->1. If both helpers used only assert!, the swap would pass. This is narrower than the pre-helper raw rule and not a regression on the R1 #2016 repro, which is now flagged. Possible hardening: resolve baseline call_sites by name against all indexed test helpers, not only current edges. Also still open from #2016 N2: helper_stats repeats current(path) reads per helper (only on the drop path), and docs/reference/cli.md does not describe the helper credit.'
  metrics_summary:
    decisions_count: 7
    deferred_findings_count: 2
    failed_traces: 5
    passed_traces: 13
    task_receipts_count: 3
    tasks_cancelled: 0
    tasks_completed: 3
    tasks_total: 3
    total_claims: 34
    total_review_cycles: 6
    total_traces: 19
---

# LS-009: Strict lint zero-debt remediation and error-level enforcement

After `v0.9.1` (`LN-004`, `LS-005`, `LN-005`, `AR-008`, `AR-009`, `LS-007`) and `AR-010`, the workspace sits at `0` lint errors, `92` warnings (59 `field_leak`, 23 `file_prod_lines_exceeded`, 5 `reuse_hint`, 3 `wide_directory` of which `acdd-core/src` clears in `AR-010`, 1 `tangle`, 1 `build.rs` cognitive complexity), and `30` `.acdd/lint/allow.yaml` baseline entries (`29` `shallow_module`, `1` `wide_directory`). This milestone burns every remaining warning, ratchet exemption, and allow-list entry to zero and promotes all strict structural and design-depth rules to `severity: error`.

## Tasks in this milestone

### task: remediate-field-leaks-tangle-and-dirs

```yaml
task_ref: remediate-field-leaks-tangle-and-dirs
target: Encapsulate all remaining arch.design_depth.field_leak mutations behind owning struct methods/builders across 19 files, break the 4-function tangle in crates/acdd-index/src/linker/value_flow/evaluate.rs, decompose crates/acdd-index/build.rs::generate_profiles below cognitive complexity 20, and group crates/acdd-index/src/languages/{python,typescript} below the 15-entry wide_directory limit
scope:
- crates/acdd-core/src/
- crates/acdd-spec/src/
- crates/acdd-index/
- crates/acdd-state/src/
- src/
- .acdd/lint/
- docs/
- tests/
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-009-strict-lint-z-20261217174915-1477327-1
  node_cursor: root:remediate-field-leaks-tangle-and-dirs.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w0-ls009
  claim_revision: 1
  contract_revision: 1
  candidate_tree: a5af7099d73e9ac9aad84e73bc8040ab9e639f53
  committed_oid: f63912755e69990c584ce42804b872f44f5df58c
  accepted_at: 2026-12-17T19:03:54.025Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | Partition across disjoint crate/module subtasks when touching >15 files.

### task: remediate-oversized-files-and-test-hygiene

```yaml
task_ref: remediate-oversized-files-and-test-hygiene
target: Decompose all remaining >1000 prod-LOC files (crates/acdd-core/src/fs.rs is already split into crates/acdd-core/src/fs/{mod,executable_identity,path_primitives}.rs at <1000 prod LOC; including crates/acdd-index/src/languages/profile.rs, and multi_domain modules) below 1000 prod LOC along cohesive domain seams, resolve all 5 duplicates.reuse_hint warnings, and add built-in syntax.test_file_lines_exceeded (default 1500), syntax.test_function_lines_exceeded (default 500; end_line - start_line ceiling on classification = test callables), plus block-level duplicate checks across file_role = test with 0 violations
scope:
- crates/acdd-core/src/
- crates/acdd-lint/src/
- crates/acdd-index/src/
- crates/acdd-state/src/
- crates/acdd-state/tests/
- src/
- .acdd/lint/
- docs/
- tests/
depends_on:
- remediate-field-leaks-tangle-and-dirs
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-009-strict-lint-z-20261217174915-1477327-1
  node_cursor: root:remediate-oversized-files-and-test-hygiene.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w1-ls009
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 3b7deea0b7ed4a50f051bde11d60fd44c00f4eb0
  committed_oid: a727fb45a6e24068d1b86c3d280950c4e9b2b7a2
  accepted_at: 2026-12-17T21:10:11.496Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | Partition across disjoint crate/module subtasks when touching >15 files; sweep `acdd-rule` blocks and doc links after any module split.

### task: over-wide-visibility-and-strict-error-enforcement

```yaml
task_ref: over-wide-visibility-and-strict-error-enforcement
target: 'Ship language-agnostic arch.design_depth.over_wide_visibility (flagging non-entrypoint, non-package-facade public symbols whose inbound graph edges stay within the same file or package) and narrow all ~176 over-exposed pub items in crates/*/src/, eliminate all 30 .acdd/lint/allow.yaml entries to entries: [], remove remaining warn-band ratchets (max_file_prod_lines_error: 1000, max_test_file_lines: 1500, max_test_function_lines: 500, max_cognitive_complexity_ceiling: 20), and promote all strict design-depth and structural rules to severity: error with 0 errors and 0 warnings across acdd lint --categories all'
scope:
- crates/acdd-core/src/
- crates/acdd-lint/src/
- crates/acdd-spec/src/
- crates/acdd-index/src/
- crates/acdd-state/src/
- src/
- .acdd/lint/
- docs/
- tests/
- ROADMAP.md
- CHANGELOG.md
extended_scope:
- path: crates/acdd-state/tests/state_integration/git_ops/mod.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/profile/inherit_commands_and_docs.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/roadmap_query_waves/multi_run_and_next.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/usecases_e2e/audit_and_wave1.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/snapshots_and_queries.rs
  reason: auto:lazy_scope
depends_on:
- remediate-oversized-files-and-test-hygiene
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-009-strict-lint-z-20261217174915-1477327-1
  node_cursor: root:over-wide-visibility-and-strict-error-enforcement.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w2-ls009
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 0b023f61cfd54c3909640643f2098d90c13a89f1
  committed_oid: c25a7cf11d986b6e218a0906023c2a9f111cdaaa
  accepted_at: 2026-12-17T22:58:38.428Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | Ends with `acdd lint --categories all` reporting `0` errors, `0` warnings, and `.acdd/lint/allow.yaml` containing `entries: []`.
