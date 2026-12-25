---
id: LS-016-value-position-references-and-unified-liveness
title: Declarative value-position references and a single typed liveness graph
spec: contract
status: completed
depends_on:
- LS-015-polyglot-value-flow-coverage-span-and-web-linking
- LN-010-shape-based-error-and-assertion-integrity
guidance:
  hitl: pro
owners:
- crates/acdd-index/src/models/types/reference.rs
- crates/acdd-index/src/typed_facts/binary.rs
- crates/acdd-index/src/ast/
- crates/acdd-index/src/languages/profile/language_profile.rs
- crates/acdd-index/src/languages/types/
- crates/acdd-index/src/languages/programming/
- crates/acdd-index/src/linker/resolution/
- crates/acdd-index/src/db/traversal/
- crates/acdd-index/src/db/analyze/score/collect.rs
- crates/acdd-index/src/db/lint/mod.rs
- crates/acdd-index/src/db/lint/registry.rs
- crates/acdd-index/src/db/lint/types/mod.rs
- crates/acdd-index/src/db/lint/hygiene/
- crates/acdd-index/src/db/lint/catalog/embedded_examples.rs
- crates/acdd-index/src/db/lint/edit_pulse/rules.rs
- crates/acdd-index/src/db/lint/docs_lint.rs
- tests/languages/
- tests/linker/value_flow.rs
- tests/query_context/
- docs/reference/languages.md
- docs/reference/mcp-tools.md
- ROADMAP.md
- docs/milestones/LS-016-value-position-references-and-unified-liveness.md
invariants:
- 'INV-VALUE-POSITION-SINGLE-FACT: A callable named in a value position (container literal, assignment, class field, return/export expression, branch/fallback expression, or call argument) is extracted by one declarative AST walker from `ValuePositionSyntax` and resolved by the linker via `ReceiverHint::ValuePosition` (binary tag 16). Traversal never resolves symbol names from `ValueFlowFacts` or per-language side channels.'
- 'INV-VALUE-POSITION-PROVEN-TARGET: A value-position candidate emits an edge only when its expression resolves to one indexed declaration through existing identifier resolution. Member keys, literals, shadowed locals, and non-declaration data identifiers emit neither an edge nor an `unresolved` coverage row.'
- 'INV-LIVENESS-SINGLE-GRAPH: `dead_tails`, `unused_public_api`, `syntax.test_without_production_path`, `syntax.special_case`, `docs.invariant_without_test_reach`, and `score/collect.rs` consume one cached `Liveness` graph (stored in `LintIndexData`, built once per lint pass) over all declarations with edge strength `Proven | Possible`, edge-kind provenance, and typed `RootReason` values.'
- 'INV-DATA-OWNER-FAIL-OPEN: A non-callable top-level container or data declaration is treated as dead only when `LanguageProfile::tracks_data_container_reads(&self) -> bool` (default `false`) is `true`; otherwise it stays live so unreachable-container pruning never creates false positives. A container literal inside a callable is owned by that enclosing callable (not a separate fail-open data root), so `dead() { return { fn }; }` keeps both `dead` and `fn` unreachable.'
acceptance_criteria:
- 'AC-1: GIVEN TS/JS modules naming functions in object literals (shorthand, property value, nested, spread, `Object.freeze`), array literals, `new Map`/`Set` literal arguments, assignments (`export const alias = fn`, `window.Foo = { fn }`), class fields (`handler = fn`), `return { fn }`, `export default { fn }`, and branches (`cond ? fnA : fnB`, `opt ?? fn`), AND Python modules naming functions in nested/local `dict`/`list`/`tuple`/`set` literals, `{**inner}`/`[*handlers]` unpackings, and `boolean_operator`/`conditional_expression` (`clock or _utc_now`, `fn1 if cond else fn2`), AND Rust modules naming functions in `struct_expression`, `array_expression`, and `tuple_expression` dispatch tables, WHEN the index is built, THEN each callable has a real `references` edge (or `possible_calls` for call arguments) from its owning declaration visible to `code_map_impact`, `code_map_explain`, `prove_removal`, and `dead_tails`, AND non-declaration data identifiers, member keys, and shadowed locals emit 0 edges and 0 `unresolved` coverage rows. Proof: language corpus tests.'
- 'AC-2: GIVEN the unified `Liveness` graph cached on `LintIndexData`, WHEN a callable is referenced only by an unreachable function (for example `function dead() { return { fn }; }`), THEN `dead_tails.unreachable` reports both `dead` and `fn`; WHEN a callable is referenced by a reachable owner or a fail-open top-level data owner (`INV-DATA-OWNER-FAIL-OPEN`), THEN `fn` is live; WHEN `unused_public_api`, `syntax.test_without_production_path`, `syntax.special_case`, `docs.invariant_without_test_reach`, and `score/collect.rs` run, THEN all read the single `Liveness` graph (built once per lint pass across forked lanes) with their exact existing contracts (`Export` filtered in `unused_public_api`; single-seed per-test closure filtered to `Calls | References` with `Possible` -> unknown in `production_paths` and `syntax.special_case`). Proof: liveness and consumer parity tests.'
- 'AC-3: GIVEN the remaining language profiles (Go, Java, Kotlin, C#, PHP, Ruby, C, C++), WHEN their `ValuePositionSyntax` tables are populated, THEN callables placed in their container/assignment/branch/argument positions emit proven `references` / `possible_calls` edges with 0 `unresolved` coverage noise and 0 language-specific walker code. Proof: multi-language corpus tests.'
- 'AC-4: GIVEN cold build and delta build on the same final sources (adding then removing a value-position reference), WHEN both run, THEN they produce identical edges and liveness results. Proof: existing cold/delta equality seam.'
- 'AC-5: GIVEN the delivered behavior, WHEN `acdd docs check`, `acdd validate`, and `acdd lint --categories all` run on this repository, THEN all pass with 0 findings and `docs/reference/languages.md` documents the unified value-position model. Proof: verification gates.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-25T21:40:42.289Z
  target_base: dev
  target_base_commit: 4f62af4b40600475b7f13d9ef483c80bf279b344
  task_receipts:
    reach-consumers:
      run_id: LS-016-value-positio-20261225112746-3878230-1
      node_cursor: root:reach-consumers.deliver
      gate_id: deliver
      worker_id: ls016-t3-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 0a68b074ce8a1e128ddb8682b680f1b90a763d3f
      committed_oid: 397ad0b18d6887c8b4d91dfd9a43eb1d5af9f8c1
      accepted_at: 2026-12-25T17:39:09.103Z
      need_proofs:
        reach-consumers.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/eval.rs'' relates to ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' (17 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax/mod.rs'' relates to ''crates/acdd-index/src/db/lint/types/mod.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/edges.rs'' relates to ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' (9 shared commits/callees)'
            execution_digest_salt: index_generation=213188389329119d93ffb8ffd2c9c6b5330df11c3b4431b2164a5c2afce2fdb1;live_files_digest=291307ce1cd8d592f16b73a4093647c57eec2a52638e50b3f6432954b11e13c9
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LIVENESS-SINGLE-GRAPH: `dead_tails`, `unused_public_api`, `production_paths` (`test_without_production_path` + `syntax.special_case`), `docs_lint`, and `score/collect.rs` share one cached `Liveness` graph on `LintIndexData` built once per lint pass.'
          verified: []
        review_summary: 'feat(lint): cache shared Liveness graph across lint lanes and migrate reach consumers'
    single-liveness-graph:
      run_id: LS-016-value-positio-20261225112746-3878230-1
      node_cursor: root:single-liveness-graph.deliver
      gate_id: deliver
      worker_id: ls016-t2-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: e2017a409ec4f74aff84c9f3c0a8aca1e8604917
      committed_oid: fde5d38d56079c2e128cd20c1692f1d688c17729
      accepted_at: 2026-12-25T16:45:26.748Z
      need_proofs:
        single-liveness-graph.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/graph.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/nodes.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/reachability.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/roots.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/types.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/profile/language_profile.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/markup/html/mod.rs'' relates to ''crates/acdd-index/src/languages/profile/language_profile.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/profile/language_profile.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=321892f73b605972555d126152dce4f79750f0299fc42b1b4f2190b6260f4ee6;live_files_digest=ee00b3086e15e66046bd121a712290076939245b915baced1a5a479addd6eb5a
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LIVENESS-SINGLE-GRAPH: Prod, test, and single-seed filtered reachability share one `Liveness` graph over all declarations with typed `RootReason` values, edge-kind provenance, and `Proven | Possible` edge strength.'
          - 'INV-DATA-OWNER-FAIL-OPEN: A top-level non-callable container or data declaration remains live unless `LanguageProfile::tracks_data_container_reads()` returns `true` (default `false`); container literals inside a callable inherit the enclosing callable owner.'
          verified: []
        review_summary: 'feat(traversal): consolidate liveness graph with typed roots and fail-open data owners'
    value-position-fact:
      run_id: LS-016-value-positio-20261225112746-3878230-1
      node_cursor: root:value-position-fact.deliver
      gate_id: deliver
      worker_id: ls016-t1-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: f847dd9c047e5271bf20f422e49a8a8b4a184a74
      committed_oid: 15c98bc2498e2276c32e7e755825f464bf45900a
      accepted_at: 2026-12-25T15:20:08.689Z
      need_proofs:
        value-position-fact.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/ast/visitor/value_position.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/types/value_position.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:11 — new public callable `new`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:24 — new public callable `new`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:37 — new public callable `all`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:41 — new public callable `fields`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/typed_facts/string_table.rs'' relates to ''crates/acdd-index/src/typed_facts/binary.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/resolution/value_flow_phase/inferred.rs'' relates to ''crates/acdd-index/src/linker/resolution/value_flow_phase/dispatch.rs'' (12 shared commits/callees)'
            execution_digest_salt: index_generation=6ce74af3ddf63aa1cfb33336bfcfca60b7e7b98ba32036429a59e357a145dade;live_files_digest=fbe3ed64b905736992ba86529bc54b29466be4863442865412af9aa370767e12
      rollup:
        verified_invariants:
          applicable:
          - 'INV-VALUE-POSITION-SINGLE-FACT: One generic AST walker and `ReceiverHint::ValuePosition` replace `CallableArg`, non-dynamic `Reads`, `extract_struct_expression_calls` value walk, `wire_value_expr_callbacks`, and value-name wiring in `wire_path_facts` (while `ENTRYPOINT_BASE` root seeding stays intact).'
          - 'INV-VALUE-POSITION-PROVEN-TARGET: Non-declaration data identifiers, member keys, literals, and shadowed locals emit 0 edges and 0 `unresolved` coverage rows.'
          verified: []
        review_summary: 'feat(index): add declarative ValuePositionSyntax walker and retire dead_tails shadow linker'
    value-position-remaining-languages:
      run_id: LS-016-value-positio-20261225112746-3878230-1
      node_cursor: root:value-position-remaining-languages.deliver
      gate_id: deliver
      worker_id: ls016-t4-deliver-1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 94bed0d63822c14a80dceeb63eb75e40d9e53d55
      committed_oid: 175197e0827657cc1fc6487e2960626e50cb8f12
      accepted_at: 2026-12-25T18:23:17.777Z
      need_proofs:
        value-position-remaining-languages.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:17 — new public callable `from_field`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:25 — new public callable `field_name`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:48 — new public callable `last`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:71 — new public callable `last`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:78 — new public callable `self_node`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:123 — new public callable `child_kinds`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/go.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/go.rs'' (7 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/types/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/php.rs'' (7 shared commits/callees)'
            execution_digest_salt: index_generation=be4515fa9e666142010269f2bffa694bb967431afc209803d9b2527aebf11b0c;live_files_digest=1d276faae5c90d7effb93e1c9969808799e33192a38d4ebdfb9372258acd5ed6
      rollup:
        verified_invariants:
          applicable:
          - 'INV-VALUE-POSITION-SINGLE-FACT: Remaining language profiles declare `ValuePositionSyntax` data only, with zero bespoke per-language walker code.'
          verified: []
        review_summary: 'feat(languages): add declarative ValuePositionSyntax tables and positional selectors across all remaining languages'
  rollup:
    verified_invariants:
      applicable:
      - 'INV-VALUE-POSITION-SINGLE-FACT: One generic AST walker and `ReceiverHint::ValuePosition` replace `CallableArg`, non-dynamic `Reads`, `extract_struct_expression_calls` value walk, `wire_value_expr_callbacks`, and value-name wiring in `wire_path_facts` (while `ENTRYPOINT_BASE` root seeding stays intact).'
      - 'INV-VALUE-POSITION-PROVEN-TARGET: Non-declaration data identifiers, member keys, literals, and shadowed locals emit 0 edges and 0 `unresolved` coverage rows.'
      - 'INV-LIVENESS-SINGLE-GRAPH: Prod, test, and single-seed filtered reachability share one `Liveness` graph over all declarations with typed `RootReason` values, edge-kind provenance, and `Proven | Possible` edge strength.'
      - 'INV-DATA-OWNER-FAIL-OPEN: A top-level non-callable container or data declaration remains live unless `LanguageProfile::tracks_data_container_reads()` returns `true` (default `false`); container literals inside a callable inherit the enclosing callable owner.'
      - 'INV-LIVENESS-SINGLE-GRAPH: `dead_tails`, `unused_public_api`, `production_paths` (`test_without_production_path` + `syntax.special_case`), `docs_lint`, and `score/collect.rs` share one cached `Liveness` graph on `LintIndexData` built once per lint pass.'
      - 'INV-VALUE-POSITION-SINGLE-FACT: Remaining language profiles declare `ValuePositionSyntax` data only, with zero bespoke per-language walker code.'
      verified: []
    decisions:
    - |-
      LS-016 Architectural Decision — Declarative Value-Position References & Unified Liveness Graph

      Baseline (this checkout, 4f62af4b4): 0 lint findings across all 6 categories (110 rules evaluated), 0 dead_tails/phantom_tested/dangling_calls, 0 symbol duplicates in db/traversal; 4 fragmented callable-as-value paths (python/value_references.rs non-dynamic Reads, rust/callable_args.rs, typescript/mod.rs callable_arguments, dead_tails/graph.rs wire_value_expr_callbacks + wire_path_facts) and 3 diverging reachability loaders (dead_tails::DeadTailsGraph loaded up to 3x across dead_tails, unused_public_api over_wide_visibility, stub_and_equality, and docs_lint; production_paths::ReachGraph rebuilt from LintIndexData edges).

      Canonical Architecture & Layer Placement:
      1. Declarative ValuePositionSyntax (Task 1, Wave 0): Place ValuePositionSyntax and grammar compilation in crates/acdd-index/src/languages/types/value_position.rs (avoiding 1000-LOC breaches on languages/types/mod.rs [1000/1000] and grammar.rs [987/1000]; reclaim headroom in languages/types/mod.rs by deleting now-dead RustFileState.declared_callables). Attach optional field with None default on SyntaxGrammarSpec::DEFAULT so all 19 other profiles compile cleanly without premature edits. Place the single language-free AST walker in crates/acdd-index/src/ast/visitor/value_position.rs (crates/acdd-index/src/ast/ is at 15/15 wide_directory ceiling; ast/visitor/ is 7/15). Rename ReceiverHint::CallableArg -> ValuePosition preserving binary tag 16 (zero SQLite schema bump). In linker value_flow_phase: emit PossibleCalls for kind=="calls" + ValuePosition, emit References for kind=="references" + ValuePosition (admitting callables plus value containers/bindings), suppress shadowed locals in handle_shadowed_reference for both calls and references, and strip non-resolved coverage rows so plain data/keys/shadowed locals produce 0 edges and 0 unresolved coverage. Delete wire_value_expr_callbacks, non-dynamic Reads/References name wiring in wire_path_facts, callable_arguments, non-dynamic python/value_references, and rust callable_args/array value walks while retaining ENTRYPOINT_BASE seeding, Python dynamic importlib Reads, Rust struct_expression type references, and Rust macro token helpers.
      2. Unified Liveness Graph (Task 2, Wave 1): Place Liveness in crates/acdd-index/src/db/traversal/liveness/ (outside #[cfg(feature = "lint")] per ADR 0016; db/traversal/ 10->11 entries). Model all declarations as vertices; edges carry EdgeStrength (Proven | Possible, derived natively from EdgeKind + EdgeConfidence + occurrence_count > 0 without importing db/lint) and LivenessEdgeKind (Calls | References | Contains | Other); roots carry a multi-reason RootReasons bitset over closed RootReason variants (Entrypoint, Export, PublicSurface, ContractMember, FrameworkInvoked, DynamicLoad, PlannedSeam, UnresolvedReceiver) so multi-reason nodes never lose Entrypoint/ContractMember when Export is filtered out. Add LanguageProfile::tracks_data_container_reads(&self) -> bool { false } for INV-DATA-OWNER-FAIL-OPEN: only non-callable data declarations NOT enclosed inside a callable via contains are fail-open roots when false; container literals or local consts inside a callable inherit their enclosing callable owner. Keep db/traversal/dead_tails/ as the thin report/paging/dangling-call projection over Liveness and update no-lint score/collect.rs.
      3. Single Cached Liveness Per Lint Pass (Task 3, Wave 2): Cache Arc<OnceLock<Result<Arc<Liveness>, String>>> on LintIndexData (db/lint/types/mod.rs is 973/1000 LOC: keep cache field/fork/accessor <= 20 lines) and share via Arc::clone in LintIndexData::fork() across Lane::Main, Lane::Index, and Lane::DeadTails. Route dead_tails, unused_public_api (filtering RootReason::Export without reloading graph), production_paths (single-seed Calls|References reach with Possible->unknown, retaining staged_diverged/unresolved_call_sites/truncation guards for test_without_production_path and syntax.special_case), stub_and_equality (entry_live + witness_path), and docs_lint (invariant_without_test_reach) through the single cached Liveness.
      4. Remaining 8 Languages & Docs (Task 4, Wave 3): Populate pure declarative ValuePositionSyntax tables for Go, Java, Kotlin, C#, PHP, Ruby, C, C++ (zero walker code; format touched language files with rustfmt --edition 2021) and update docs/reference/languages.md.

      Spec Scope Gap Flagged for Coordinator/Operator:
      - crates/acdd-index/src/db/lint/hygiene/stub_and_equality.rs (syntax.reachable_stub, in Task 3 scope) also calls collect_dead_tails_with_root during Lane::Index and must read cached LintIndexData::liveness to uphold AC-2's single-build-per-lint-pass guarantee. Its second caller, crates/acdd-index/src/db/lint/edit_pulse/rules.rs (evaluate_live_index_rules), sits outside spec owners and Task 3 scope. Either amend spec owners + Task 3 scope to include edit_pulse/rules.rs (cleanest: pass &LintIndexData from both callers, moving existing load_base 8 lines earlier in edit_pulse/rules.rs), or keep collect_stub_and_equality_violations computing Liveness for edit_pulse while registry.rs passes cached &Liveness into the shared evaluation core.
      - tests/languages/profiles/baseline.rs hardcodes serialized {"kind": "callable_arg"} and exact extracted reference baselines for three_tier fixtures; it is inside Task 1 scope (tests/languages/) and must be updated alongside the rename and new value-position references.
    - |-
      LS-016 Blueprint Round 2 (supersedes #3224, resolves review finding #3225 F1-F5 after spec contract_revision 2 sync):

      - F1 (value-position-fact): Admitted `tests/query_context/` in Task 1 scope and marked `tests/query_context/impact_context.rs` as a changed consumer; synthetic `b_cross_live` references to `decode_row` and `apply_v2` move from `local_facts`-only rows to real indexed `edges` rows matching the `ValuePosition` contract while the expected `dead_all` set remains unchanged.
      - F2 (single-liveness-graph): Preserved fail-open propagation from production generated declarations (`!is_test_ctx && generated`) to handwritten targets alongside top-level data owners by adding explicit typed `RootReason::DataOwner` (top-level non-callable data declarations not enclosed in a callable when `!profile.tracks_data_container_reads()`) and `RootReason::GeneratedOwner` (production generated declarations only; test-context owners never seed production liveness), plus a `tests/query_context/` seam test covering production vs test-context generated callers targeting handwritten callables.
      - F3 (single-liveness-graph + reach-consumers): Clarified that visibility (`pub`/`export`) or re-export (`pub use`) alone adds no production root; `RootReason::Export` is reserved with zero producers in LS-016 (manifest module exports stay `RootReason::Entrypoint`, and the producerless legacy `'exports'` edge literal in `dead_tails/graph.rs` is retired). `unused_public_api` / `over_wide_visibility` derives `dead_consumers` from cached `Liveness::prod_live_excluding(Export)` without reloading the graph — identical to prior `unreachable_hashes` today because `Export` has 0 producers in LS-016, while contract-safe for any future `Export` producer.
      - F4 (value-position-fact): Added all four `EdgeKind::References`/`PossibleCalls` readers to Task 1's consumer census with status and seam bindings (`db/lint/catalog/rules.rs`, `db/lint/design_depth/mod.rs`, `db/analyze/file_domains.rs` as intended accuracy gains requiring no code edit; `db/lint/arch/contracts.rs` as unaffected for callable targets / accurate for trait/type value refs).
      - F5 (reach-consumers): Committed unambiguously to admitting `crates/acdd-index/src/db/lint/edit_pulse/rules.rs` (synced into spec owners and Task 3 scope); both `registry.rs` and `edit_pulse/rules.rs` (hoisting `LintIndexData::load_base` above `check_stub`) pass `&LintIndexData` into `collect_stub_and_equality_violations` with zero wrapper duplication and strictly one `Liveness` build per pass.
    - 'User-approved carry-in for Task 3 (reach-consumers): export dynamic_loader_spellings() from db/traversal/dead_tails (or liveness) and include calls matching dynamic_loader_spellings() (e.g. importlib.util.spec_from_file_location) in production_paths.rs unknown_call_sites so tests dynamically loading source files by computed path are treated as unknown (not falsely flagged by syntax.test_without_production_path). Use explicit parentheses around (c.status IN (...) AND c.reason_id NOT IN (...)) in SQL. Add fail/pass fixtures (python_loader_in_another_test vs python_test_loads_source_by_computed_path) and update docs/reference/mcp-tools.md during Task 3 or pre-handoff doc scan.'
    - '{"approved_max_net_loc": 350, "reason": "Allow clean fix for B1/G1 (Rust tail expression_statement), B2 (leading :: in qualified_path_without_generics), and G2 (Self:: in RUST_VALUE_POSITION) within spec <=360 bound"}'
    - '{"approved_max_net_loc": 360, "reason": "Fix #3260 C1 (2-line linker guard: Calls+ValuePosition emits PossibleCalls strictly for callable targets, never Constant enum variants; unit/tuple variants are indistinguishable in the index so strict callable filtering matches baseline 1:1 and preserves syntax.test_without_production_path)"}'
    - '{"approved_max_net_loc": 380, "reason": "Fix final two tiny R4 regressions (#3275 D1 type-qualified S::m in struct/array not suppressed by unresolved plain reference; #3276 D1 reference_imported_symbols shadowing check for local/param names matching imported non-callable or Rust submodule)"}'
    - 'Measured net_loc overrun on single-liveness-graph.build (all checks green, stopping before submit per budget rule): net_loc=336 vs max_net_loc=240 (remaining=-96). Breakdown: ~+242 net prod LOC (moved 5 files dead_tails/->liveness/, added EdgeStrength/LivenessEdgeKind/RootReason/RootReasons/SeedClosure, DataOwner+GeneratedOwner+callable-enclosed tracking, prod_live_excluding/reach_from_seed/entry_live/witness_path, CC<=20 splits for seed_manifest_entrypoints/record_call_or_ref_edge/seed_non_callable_root/seed_callable_candidate_roots) + ~+94 net inline #[cfg(test)] LOC in liveness/reachability.rs (plus +85 LOC in tests/query_context/impact_context.rs). Verification: acdd verify single-liveness-graph.build passed (exit_code=0, lint.lint 0 errors/0 warnings over 110 rules, execution_digest=6ab80683251cae73ee4d1ffdf9036d96a70be8daf29f1b673716a09af74906b1); cargo check -p acdd-index --no-default-features, cargo clippy -p acdd-index --all-targets -- -D warnings, cargo fmt --check, duplicates=0, dead_tails=0, acdd-index lib liveness (2/2), query_context (112/112), languages visibility & dead_tails_seams (2/2), core arch_lint (50/50) all passed. All 3 subtasks completed. Awaiting numeric budget decision before submit.'
    - '{"approved_max_net_loc": 350, "reason": "Prod net LOC is ~242 (on target for 240 budget); +94 of the 336 net_loc is inline #[cfg(test)] in liveness/reachability.rs for single-seed edge-filtered reachability and RootReason tests"}'
    - '{"approved_max_net_loc": 370, "reason": "Small headroom above 336 for fixing R1 #3295/#3297 (A1/E1 Possible test reach, A2 fwd dedup, E2 fast test_callers_for)"}'
    - '{"decision":"approved_max_net_loc","approved_max_net_loc":95,"reason":"Cover R1 review fixes #3305 (Contains edge kind in propagate_nested_contains + single-load fork test) and #3307 (stop reach_from_seed at staged-diverged nodes + regression tests) while keeping lint/types/mod.rs <= 1000 LOC."}'
    - |-
      Rearchitect Decision for task:value-position-remaining-languages (resolves #3306 A1-A5 and #3310 F1-F4).

      Root-Cause Diagnosis:
      The pre-task slice froze ValuePositionSyntax and ast/visitor/value_position.rs under the assumption that all 8 remaining tree-sitter grammars expose named value fields and dotted call/reference forms. Ground-truth grammar inspection shows field-less positional pairs/declarators/arguments (Go keyed_element, PHP array_element_initializer/const_element/argument, C# variable_declarator/argument, Kotlin assignment/value_argument), field-less branch wrappers (Kotlin if_expression/when_expression/when_entry), field-less direct call argument lists (Kotlin value_arguments), and non-dotted positional callable references (Java method_reference, Kotlin callable_reference). The 185 net LOC budget also assumed unformatted single-line tables (#[rustfmt::skip]) and zero schema/walker changes.

      Admitted Scope Extensions (strictly disjoint from concurrent sibling task:reach-consumers):
      - crates/acdd-index/src/languages/types/value_position.rs (leaves types/mod.rs [985/1000] and types/grammar.rs [996/1000] untouched)
      - crates/acdd-index/src/ast/visitor/value_position.rs (adds zero files under ast/ [15/15])

      Architectural Seam Corrections (purely declarative, zero language branches, INV-SHARED-CODE-LANGUAGE-FREE & INV-VALUE-POSITION-SINGLE-FACT):
      1. Generic positional & direct child selection (A1/F2):
         - Extend ValuePairSyntax and ValueSlotSyntax internally with a closed child-selector enum (named field, all named children, last non-extra named child with minimum child count `min`, and self-node for direct call argument-list matching) while preserving existing const constructors for Task 1 compatibility.
         - Share one selection/match owner across walker descent, call-argument unwrapping, and is_owned_by_enclosing_walk dedup so walking and ownership checks cannot diverge.
         - Apply in language tables:
           * Go: keyed_element as pairs(last, min=2) -> skips keys (0 false edges on struct/map keys).
           * PHP: array_element_initializer as pairs(last, min=1) (handles both unkeyed 1-child [f] and keyed 2-child [K => v] with 0 key edges); const_element as value_slots(last, min=2) (0 const-name edges); argument as call_pairs(last, min=1) (skips PHP 8 named-arg labels and descends complex arg expressions).
           * C#: variable_declarator as value_slots(last, min=2) (skips declarator name and emits nothing when uninitialized with 1 child); argument as call_pairs(last, min=1) (skips named-arg labels and descends complex arg expressions).
           * Kotlin: assignment as value_slots(last, min=2) (skips LHS); value_arguments as calls(self-node) + value_argument as call_pairs(last, min=1) so Kotlin call arguments emit possible_calls uniformly across all 11 programming languages with 0 named-arg label edges.
      2. Wrapper child-kind filtering (A3/F2):
         - Extend ValueWrapperSyntax with a closed child-selection variant matching named children by declared tree-sitter kind list (validated in ValuePositionSyntax::kinds() and mirrored in is_transparent_step).
         - Kotlin declares if_expression -> [control_structure_body], when_expression -> [when_entry], when_entry -> [control_structure_body], and control_structure_body as transparent wrapper (removing when_entry from value_slots), plus statements in tail_blocks for braced expression branches. Conditions and subjects emit 0 edges.
         - Rejected alternative: promoting control_structure_body to a top-level value_slot would also traverse for/while loop bodies outside value positions; child-kind filtering keeps descent strictly inside value positions.
      3. Positional callable-reference normalization (A2/F1):
         - Add a grammar-validated CallableRefSyntax slice field (kind, separator, min_children) and ValuePositionSyntax::DEFAULT to ValuePositionSyntax.
         - Handle declared callable-ref kinds uniformly in both walk_expr ("references") and walk_call_arguments ("calls" -> possible_calls): single-pass non-extra named child scan collecting (count, first, last); skip when count < min_children or last child kind is not in spec.identifiers; emit bare member when count == 1; unwrap first through arg_wrappers (stripping generic type arguments) and join receiver + separator + member when count >= 2.
         - Java: move method_reference from qualified to callable_refs(separator=".", min_children=2) so D::f -> D.f, this::f -> this.f, O::other -> O.other, D::<T>f -> D.f, and D::new is skipped (count=1 < 2); add generic_type wrapper for Box<T>::of.
         - Kotlin: move callable_reference from qualified to callable_refs(separator=".", min_children=1) so ::f -> f, D::f -> D.f, and D::class / ::class are skipped (last child is not simple_identifier).
         - Rejected alternatives: (a) bare-identifier descent loses cross-class qualifiers (O::other) and this-receiver binding; (b) altering QualifiedPathSyntax churns rust/patterns.rs and cannot distinguish field_access/navigation_expression from method_reference/callable_reference.
         - Mechanical compatibility for Task 1 profiles: add `..ValuePositionSyntax::DEFAULT` (+4 lines across rust/grammar.rs, typescript/grammar.rs, python/syntax_operations/grammar.rs) with zero behavioral change (narrowly supersedes the original slice boundary against touching those files).
      4. Ruby returns (A4/F3):
         - Declare argument_list as a transparent wrapper in ruby.rs so `return target` emits a proven references edge.
      5. Formatting, Docs, Tests & Verification Seam (A5/F4 + #3306/#3310 feature-cell note):
         - Remove all 8 #[rustfmt::skip] attributes on *_VALUE_POSITION tables, use `..ValuePositionSyntax::DEFAULT` to drop empty boilerplate, and format all touched Rust files with `rustfmt --edition 2021`.
         - Remove the inaccurate Go/PHP/Kotlin "Grammar limits" sentence from docs/reference/languages.md; all 11 programming languages extract value-position references uniformly (0 key/name/condition edges; call arguments emit possible_calls).
         - Update existing Java and Kotlin fixtures in tests/languages/value_position.rs to valid compiling syntax (Dispatch::f, this::f, Other::f, ::f, Dispatch::f, plus non-callable Dispatch::new, Dispatch::class, and if (ready) negative assertions) and fold Go/PHP/C#/Ruby regression cases (Go struct key collision, PHP array key + const name collision, C# uninitialized + initialized declarator + named arg, Ruby return target) into the existing per-language matrix tests without adding extra test functions.
         - Feature-cell verification seam: verify `cargo check -p acdd-index --no-default-features --features <lang>` (and `lint,<lang>`) for all 8 languages, `cargo test --test languages value_position` (default features), and `cargo test --test languages --features all-languages value_position` (all 11 languages), plus docs check, validate, workspace lint, duplicates, and dead_tails. Pre-existing base-commit errors in tests/languages/extractors.rs:179 and out-of-scope tests/framework_manifests/dependency_discovery.rs:15 under lang-go-only test target are logged as deferred follow-ups.

      Budget Rationale (640 net prod LOC approved separately in JSON):
      - 8 rustfmt-formatted language tables using ..ValuePositionSyntax::DEFAULT (0 #[rustfmt::skip]): ~390-430 LOC
      - Task 1 mechanical ..ValuePositionSyntax::DEFAULT compatibility: +4 LOC
      - types/value_position.rs + ast/visitor/value_position.rs schema/walker extension: ~175-205 LOC
      - Task is intentionally NOT split in docs/milestones/LS-016-... to avoid SPEC_DIGEST_MISMATCH while sibling task:reach-consumers is concurrently active in build.
    - '{"decision":"approved_max_net_loc","approved_max_net_loc":640,"reason":"Honest rustfmt-formatted budget with zero #[rustfmt::skip] across 8 programming language ValuePositionSyntax tables using ..ValuePositionSyntax::DEFAULT (~410 LOC), mechanical ..DEFAULT in Task 1 tables (+4 LOC), and language-free positional/child-kind/callable-ref extensions in types/value_position.rs + ast/visitor/value_position.rs (~195 LOC). Task kept unsplit in spec to avoid SPEC_DIGEST_MISMATCH while sibling reach-consumers is concurrently active in build."}'
    deferred_findings:
    - '{"review":"value-position-fact.review.arch_review round 1","non_blocking":["TS_VALUE_POSITION and JS_VALUE_POSITION repeat about 30 identical lines; a shared const base with struct update would leave only the TS-specific entries.","The 256-reference / 1024-node cap truncates silently, so later handlers in a very large flat table can be reported dead with no truncation signal. The blueprint asked for deterministic truncation; a signal could be added with Liveness.","Uncovered value forms outside AC-1 that were already missed at baseline: TS default parameters, destructuring defaults, `||=`, JSX attribute handlers; Python lambda body and yield; Rust `as` casts and expression closures.","docs/memories/indexing-and-linker.md still names emit_callable_arg; reconcile in the pre-handoff documentation scan."]}'
    - 'Non-blocking. (1) has_existing_reference in value_flow_phase/mod.rs scans all file references for each references+ValuePosition fact. Single-run debug candidate vs installed old binary, one file of N one-entry dispatch objects: N=10000 2.96s vs 2.28s, N=20000 8.81s vs 5.84s. The builds use different profiles, so this only suggests a cost; a per-file (line, expression) index would remove the scan. (2) docs/memories/indexing-and-linker.md:38-39 still names the removed emit_callable_arg; fix in the pre-handoff doc scan.'
    - 'value-position-fact impl_review round 2, non-blocking. (1) `crate::m::f` values and direct calls to an inline `mod m` in src/main.rs resolve to no edge on baseline and candidate alike. The old dead_tails name wiring hid this for `[crate::m::f]`; that callable is now reported dead. The same path resolves in src/lib.rs with a file module, so this is a linker gap in binary roots. (2) The corpus does not prove spread on its own: fSpread and pSplat get their edges from the inner table, so removing spread support would leave the matrices green.'
    - 'Non-blocking notes from arch_review round 3: (1) Rust closure bodies are not a value slot (|c| if c { a } else { b }, || a), so those callables get no edge; baseline behaves the same and AC-1 does not list closures, while TS arrow bodies are covered. (2) The ignored_prefixes doc comment in languages/types/value_position.rs still names Self:: as an example, which no table uses now.'
    - |-
      value-position-fact.review.impl_review round 5, non-blocking (gate passes).
      N1: TS catch parameters are not lexical bindings for the linker. `import { Widget } from './a'; try {} catch (Widget) { reg(Widget) }` emits references to the imported class. The gap predates this task: the baseline also links `catch (fn1) { fn1() }` (calls) and `reg(fn1)` (possible_calls) to the import. Owner: the TypeScript lexical binding facts, not reference_imported_symbols.
      N2: the test matrix proves the #3276 shadow contract for a Rust submodule only. The TS and Python imported-name cases have no row. I verified them live on scratch workspaces: parameter, local, arrow, destructuring, for-of, lambda, comprehension, for and with targets emit 0 edges; the real imported class use keeps its edge.
    - 'Non-blocking, predates this task: cargo test --all-features --test languages fails 2 of 311 tests, callable_facts_matrix (src/a.rs call_sites is empty) and popular_languages_preserve_calls_coverage_deltas_and_diagnostics (csharp shadowed helper: Dynamic callbacks instead of Shadowed binding). Both fail with the same values on a clean export of base commit 617e070df. With default features the suite passes 305/305, so gates that use default features do not see them.'
    - |-
      single-liveness-graph arch_review, non-blocking follow-ups (owner: reach-consumers / LN-009 builder):
      D1 `pub mod liveness;` in db/traversal/mod.rs exposes only pub(crate) items; pub(crate) mod matches the sibling dead_tails.
      D2 Liveness::prod_live debug_asserts that no root carries Export or PublicSurface. That is correct while both have zero producers, but it will panic in debug builds when LN-009 adds a PublicSurface producer. Remove the assert in that change.
      D3 `cargo test -p acdd-index --no-default-features --lib` does not compile: crates/acdd-index/src/docs/mod.rs:766 uses acdd_lint in a test without a lint cfg. The file is unchanged by this task, so the slice's "no-lint lib tests" seam cannot currently run; cargo check does pass.
    - 'Non-blocking, owner: single-liveness-graph / reach-consumers. (1) Callables referenced only from an anonymous top-level callback or IIFE (`[() => ({ k: fn })]`, `(() => [fn])()`) are reported dead because the anonymous function itself is reported dead; the baseline already reported those anonymous functions, so the cause is their missing root. (2) traversal/mod.rs exposes `pub mod liveness` although every item is pub(crate); dead_tails uses pub(crate). (3) The assertion `!RootReasons::PUBLIC_SURFACE.is_empty()` is a tautology.'
    - 'single-liveness-graph arch_review round 2, non-blocking (owner: reach-consumers). F1 Liveness::test_callers_for has one caller and it always passes Some(&dead); the None branch with global_seen is unused and would credit each callable to only one test. Take &HashSet<i64> and drop the branch when migrating consumers. F2 graph.rs wire_dynamically_loaded_members lost the comment explaining why callee tails are expanded (a from-import records only a tail of the dotted callee); restore it. F3 path-scoped ''acdd lint crates/acdd-index/src/db/traversal'' for arch and syntax hit the SQLite time limit with a debug build at load average 18; workspace lint passed with 0 findings. Not compared with the baseline. #3296 D2 (prod_live debug_assert) and D3 still apply; D1 is fixed.'
    - 'Non-blocking, owner: reach-consumers. A callable referenced only from a const local to a test-only Rust function (fn tested() { const T: [fn() -> u8; 1] = [helper]; T[0]() }) is listed under dead_tails, not phantom_tested. Production traversal follows the callable''s Contains edge to T; test traversal uses Calls | References only, as AC-2 states. The helper has no production caller, so the finding is correct and only its category is imprecise. Local let, TypeScript and Python containers are credited correctly.'
    - reach-consumers impl_review round 1, non-blocking. D1 LintIndexData::liveness stores the load error as String (blueprint-specified, same as local_facts), so a SQLite interrupt in Liveness::load can no longer be downcast by IndexError::from_anyhow and would lose its OperationInterrupted type and budget hint. Found by reading, not reproduced. D2 Under --no-default-features --features lang-rust the crate compiles, but the lint-only re-exports LivenessEdgeKind and dynamic_loader_spellings add unused-import warnings to an already warning-heavy cell. D3 Full workspace lint hit the 2 s SQLite budget on 10 of 11 debug-binary attempts at load average about 25-35, then passed with 0 findings. Single-rule runs of special_case later passed 3/3 on both the installed and candidate binaries, so this looks like machine load; no same-base full-lint comparison was made.
    - 'Pre-existing out-of-scope feature-cell test compilation gap (observed on base commit by #3306/#3310): building the root `languages` test binary under `--no-default-features --features lint,lang-go` fails in tests/languages/extractors.rs:179 (E0283: Option<&str> inference when lang-html is disabled) and out-of-scope tests/framework_manifests/dependency_discovery.rs:15 (E0282: empty Case array when lang-python and lang-typescript are disabled). Not introduced by LS-016 Task 4; defer to a separate feature-cell test-harness cleanup.'
    - reach-consumers impl_review round 2, non-blocking, found by reading. D1 The staged stop is unit-tested only with a diverged seed; no automated test covers production_paths passing the diverged set (checked by hand with a --staged fixture). D2 into_nodes_and_fwd keeps only Calls|References, so dead_callees_count in the dead_tails query no longer counts nested callables that are only contained. D3 test_reachable_hashes now also follows Contains to non-callable items nested in a callable, so docs.invariant_without_test_reach can accept slightly more targets.
    - arch_review R2, non-blocking. N1 The stop_paths unit test covers only a stopped seed; the wiring of diverged files from production_paths into reach_from_seed has no regression test. I verified it live with a staged fixture (0 findings staged, 1 in the worktree run). N2 dead_callees_count in the dead_tails query no longer counts nested callables that are only contained, because into_nodes_and_fwd keeps Calls | References. This matches the field name; existing tests pass.
    - 'arch_review round 2, non-blocking. N1 Value slots not named by the slice emit no edge: C# auto-property initializers (static Action A { get; } = prop;), Kotlin expression bodies (fun pick(): () -> Unit = ::body), Java switch-expression arms. N2 The Go if_statement wrapper row has no effect: an if statement is not a value expression and its block is not descended; it can be deleted. N3 ValuePairSyntax::new(kind, "") builds AllNamed, which select_child turns into no value; no table uses it today.'
    - 'value-position-remaining-languages impl_review R2, non-blocking. N1 PHP match arms emit no edge: php.rs declares match_conditional_expression, but match_expression, match_block and match_default_expression are not descended, so that row has no effect. Bare function names are constants in PHP, so the practical impact is small. N2 Kotlin expression bodies (`fun f() = ::g`) and default parameter values (`cb: () -> Unit = ::g`) emit no edge.'
    - 'impl_review R3, non-blocking. N1 tests/languages with all-languages has 2 failures: callable_facts_matrix (call_site_facts.rs:522) and popular_languages_preserve_calls_coverage_deltas_and_diagnostics (popular.rs:292, csharp Dynamic callbacks vs Shadowed binding). Both fail with the same output on base a9a3b9667, so Task 4 did not cause them. That base already contains LS-016 Tasks 1-2; I did not test the commit before the run, so integration_review should check whether this run introduced them (see #3304). N2 Kotlin nested classes written on one line (class Outer { class Inner { fun f() {} } }) are indexed as Inner without Outer, so Outer.Inner::f does not resolve; the call Outer.Inner.f() fails the same way. This is declaration extraction, not value positions. N3 The #3319 and #3321 notes still stand.'
    - 'Non-blocking, same result on base 4f62af4b4 and candidate 0fbacb137: dead_tails.unreachable reports inline callables in these live TS holders: object with ''as const'' or ''satisfies'', array elements, export default { setup: () => ... }, new Map entries, an object argument of an unresolved wrapper call, (window as any).X = { ... }, a const object with a spread after the callable, and an arrow function in an instance class field. Not regressions of LS-016.'
    review_summary: 'feat(index): complete LS-016 declarative value-position references and single typed liveness graph'
  metrics_summary:
    decisions_count: 12
    deferred_findings_count: 18
    failed_traces: 5
    passed_traces: 32
    task_receipts_count: 4
    tasks_cancelled: 0
    tasks_completed: 4
    tasks_total: 4
    total_claims: 61
    total_review_cycles: 3
    total_traces: 40
---

# LS-016: Declarative value-position references and a single typed liveness graph

Audit across four production repositories (`contextunity-erp`, `grid-view-spec`, `traverse-pim`, `contextunity`) showed that "a callable is named as a value" currently has four incompatible encodings and three diverging reachability engines:

1. **Fragmented value-position extraction**:
   - Python `value_references.rs` emits `ReferenceKind::Reads` only for flat top-level `dict`/`list`/`tuple` assignments outside functions, missing nested containers, `set`, unpackings, function-local containers, `boolean_operator` (`clock or _utc_now`), and `conditional_expression`.
   - Rust `callable_args.rs` and TS `callable_arguments` emit `calls` + `ReceiverHint::CallableArg`, missing Rust `array_expression`/`tuple_expression` and TS object/array/spread/branch positions.
   - TS `value_flow` records `ValueExpr::Alias` / `Object` / `Call` for assignments and class fields, which ONLY `dead_tails/graph.rs` (`wire_value_expr_callbacks` / `wire_path_facts`) reads as a second, file-local shadow linker invisible to `code_map_impact`, `code_map_explain`, `prove_removal`, and `unused_public_api`.
   - Go, Java, Kotlin, C#, PHP, Ruby, C, and C++ have no value-position extraction at all.
2. **Fragmented liveness & unconditional reference rooting**:
   - `dead_tails/graph.rs` tracks only `Function | Method` as candidates and inserts EVERY production `EdgeKind::References` target into `non_test_ref_targets` -> `roots`, AND every non-callable production edge target into `non_callable_prod_targets` -> `roots` (so a reference inside a dead function or an unreachable container falsely roots its target).
   - `roots: HashSet<i64>` drops the reason a node is rooted, forcing `unused_public_api` to rebuild its own evidence graph and reload the graph a second time in the same lint pass (because `LintIndexData` does not cache a shared `Liveness` across forked lanes in `db/lint/registry.rs`), while `production_paths.rs` (`ReachGraph`, consumed by both `syntax.test_without_production_path` and `syntax.special_case`) and `dead_tails::test_reachable_hashes` compute test reachability independently and disagree.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0011](../../adr/0011-language-linkers-and-framework-manifests.md) | Language syntax belongs in `SyntaxGrammarSpec` and language profiles; framework packs carry no entry for language syntax. |
| [ADR 0016](../../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | `db/traversal/` compiles without the `lint` feature; the unified `Liveness` graph lives in `db/traversal/`, and `db/lint/` + `db/analyze/score/` consumers read it. |
| [LN-010](LN-010-shape-based-error-and-assertion-integrity.md) | Runs before `LS-016` so grammar files and `db/lint/hygiene/` have linear edits. |
| [LN-009](../LN-009-framework-convention-facts-for-lint-rules.md) | Builds `CallableRole`, `ClassAncestry`, and framework-pack `RootReason::FrameworkInvoked` / `RootReason::PublicSurface` directly on top of LS-016's `Liveness` graph. |

This milestone changes no ADR text and requires no SQLite schema version bump (renaming `ReceiverHint::CallableArg` -> `ValuePosition` preserves binary discriminant `16` in `typed_facts/binary.rs`).

## Design decision

1. **Declarative `ValuePositionSyntax` in `SyntaxGrammarSpec`**: Each language profile declares its container node kinds, pair value field, shorthand/spread kinds, transparent expression wrappers (`ternary`, `??`, `or`, `if-else`, `as`, `Object.freeze`, parens), and binding/field/return value slots. One generic walker in `ast/` extracts value-position candidates with zero language-kind hardcoding.
2. **Replace `CallableArg` with `ReceiverHint::ValuePosition` (binary tag `16`) and explicitly account for every retired `wire_path_facts` branch**:
   - In `linker/resolution/value_flow_phase/mod.rs`, `kind == "calls"` + `ValuePosition` emits `EdgeKind::PossibleCalls`, while `kind == "references"` + `ValuePosition` emits `EdgeKind::References`. Unresolved candidates emit no coverage row.
   - Branch-by-branch disposition of `dead_tails/graph.rs`:
     - `ValueExpr::Alias` and `ValueExpr::Object` member wiring in `wire_value_expr_callbacks` -> **deleted** (replaced by indexed `references` edges from `ValuePositionSyntax`).
     - `ValueExpr::Call` callee/receiver fallback in `wire_value_expr_callbacks` -> **deleted** (call targets and call-argument callbacks are emitted by call extraction + `ValuePositionSyntax`; verify zero regression in corpus tests before deleting).
     - `References` / `Reads` name-based wiring in `wire_path_facts` (lines 586–591) -> **deleted** (replaced by indexed `references` edges; Python's dynamic `importlib` loader path stays intact).
     - `ENTRYPOINT_BASE` seeding in `wire_path_facts` (lines 567–576) -> **retained** as `RootReason::Entrypoint` in `Liveness` (never deleted).
     - Delete `CallableArg`, non-dynamic `ReferenceKind::Reads`, and `extract_struct_expression_calls` value walk.
3. **Single cached `Liveness` graph in `db/traversal/`**:
   - Nodes span all declarations (findings still filter to callables). Edges carry strength `Proven | Possible` and edge-kind category (`Calls | References | Contains | Other`) so consumers can query either full liveness or a single-seed per-test closure restricted to `Calls | References` (exact parity for `production_paths.rs` and `syntax.special_case`).
   - Roots carry typed `RootReason` (`Entrypoint`, `Export`, `PublicSurface`, `ContractMember`, `FrameworkInvoked`, `DynamicLoad`, `PlannedSeam`, `UnresolvedReceiver`).
   - Add `fn tracks_data_container_reads(&self) -> bool { false }` to `LanguageProfile` (`crates/acdd-index/src/languages/profile/language_profile.rs`) to govern `INV-DATA-OWNER-FAIL-OPEN`. Container literals inside a callable attach their `references` edges to the enclosing callable (no standalone fail-open data node), so `dead() { return { fn }; }` leaves both `dead` and `fn` unreachable.
   - Cache the shared `Arc<Liveness>` on `LintIndexData` (`db/lint/types/mod.rs`, shared across `index.fork()` lanes in `db/lint/registry.rs`) so `dead_tails`, `unused_public_api`, `production_paths`, `syntax.special_case`, `docs_lint`, and `score/collect.rs` build the graph once per lint pass.

Rejected alternatives:

- Write separate ad-hoc container walkers in TypeScript, Python, and Rust while leaving `wire_path_facts` in `dead_tails`: stacks a fifth encoding and leaves 8 other languages broken.
- Drop `non_test_ref_targets` without unifying non-callable nodes in `Liveness`: targets still become roots through `non_callable_prod_targets` and `compute_prod_live` cannot traverse through data nodes.
- Keep `dead_tails`, `unused_public_api`, and `production_paths` on three separate graph loaders: duplicates memory/CPU and causes recurring drift.

## Non-goals

- Dynamic computed access (`Api[name]()`) and reflective registration (`Object.assign`).
- Framework conventions, `CallableRole`, and `ClassAncestry` ([LN-009](../LN-009-framework-convention-facts-for-lint-rules.md)).
- Import specifier identity and `forbid_cycles` parity ([LS-017](LS-017-import-specifier-identity-and-runtime-phase.md)).
- Shape-based error handlers and test assertions ([LN-010](LN-010-shape-based-error-and-assertion-integrity.md)).
- Structural subtyping for Python `typing.Protocol` / TypeScript `interface` ([LS-018](../LS-018-structural-interface-and-protocol-satisfaction.md)).

## Tasks in this milestone

Tasks run in sequence: Task 1 establishes the single extraction/linking fact, Task 2 builds the unified `Liveness` graph, Task 3 migrates all reach consumers and caches one `Liveness` per lint pass, and Task 4 populates `ValuePositionSyntax` for the remaining languages.

### task: value-position-fact

```yaml
task_ref: value-position-fact
target: Add declarative ValuePositionSyntax to SyntaxGrammarSpec and one generic AST walker, replace ReceiverHint::CallableArg with ValuePosition (preserving binary tag 16) in value_flow_phase, wire TS/JS, Python, and Rust profiles, and delete the shadow value-callback linker in dead_tails while retaining ENTRYPOINT_BASE seeding
scope:
- crates/acdd-index/src/models/types/reference.rs
- crates/acdd-index/src/typed_facts/binary.rs
- crates/acdd-index/src/ast/
- crates/acdd-index/src/languages/types/
- crates/acdd-index/src/languages/programming/typescript/
- crates/acdd-index/src/languages/programming/python/
- crates/acdd-index/src/languages/programming/rust/
- crates/acdd-index/src/linker/resolution/
- crates/acdd-index/src/db/traversal/dead_tails/
- tests/languages/
- tests/linker/value_flow.rs
- tests/query_context/
- docs/reference/languages.md
tags:
- default
invariants:
- 'INV-VALUE-POSITION-SINGLE-FACT: One generic AST walker and `ReceiverHint::ValuePosition` replace `CallableArg`, non-dynamic `Reads`, `extract_struct_expression_calls` value walk, `wire_value_expr_callbacks`, and value-name wiring in `wire_path_facts` (while `ENTRYPOINT_BASE` root seeding stays intact).'
- 'INV-VALUE-POSITION-PROVEN-TARGET: Non-declaration data identifiers, member keys, literals, and shadowed locals emit 0 edges and 0 `unresolved` coverage rows.'
acceptance_criteria:
- 'AC-1: GIVEN the TS/JS, Python, and Rust corpus covering object/array/dict/list/tuple/set literals, nested and spread/unpacking forms, `Object.freeze`, `new Map`/`Set`, assignments, class fields, returns/exports, `cond ? a : b`, `opt ?? fn`, `clock or _utc_now`, `fn1 if cond else fn2`, and Rust struct/array/tuple dispatch tables, WHEN indexed, THEN each callable has a real `references` edge from its owner (and `possible_calls` for call arguments), AND member keys, shadowed locals, and plain data variables emit 0 edges and 0 `unresolved` coverage rows.'
- 'AC-4: GIVEN cold and delta builds after adding and removing a value-position reference, THEN both produce identical edges.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: declarative-value-position-spec
  title: Add ValuePositionSyntax to SyntaxGrammarSpec and implement the single generic AST walker in ast/
  status: completed
  evidence: Added ValuePositionSyntax in crates/acdd-index/src/languages/types/value_position.rs and single language-free walker in crates/acdd-index/src/ast/visitor/value_position.rs with per-root budget cap test passing
- subtask_ref: value-position-linker-hint
  title: Rename CallableArg to ValuePosition (tag 16) and handle References + PossibleCalls with zero unresolved coverage noise in phase_value_flow
  status: completed
  evidence: Renamed ReceiverHint::CallableArg to ValuePosition (preserving binary tag 16); updated phase_value_flow, handle_shadowed_reference, reject_type_only_import, candidates, and reference_imported_symbols with zero unresolved noise
- subtask_ref: ts-python-rust-tables-and-cleanup
  title: Populate ValuePositionSyntax for TS/JS, Python, and Rust and delete wire_value_expr_callbacks and non-dynamic Reads/References value wiring (keeping ENTRYPOINT_BASE seeding)
  status: completed
  evidence: Populated TS/JS, Python, and Rust ValuePositionSyntax tables; deleted wire_value_expr_callbacks, non-ENTRYPOINT_BASE wire_path_facts, callable_arguments, non-dynamic python/value_references, and rust callable_args/declared_callables/RustFileState; retained ENTRYPOINT_BASE, dynamic importlib Reads, struct type refs, and macro token helpers
- subtask_ref: value-position-corpus
  title: Add TS/JS (.ts/.tsx/.js/.mjs/.jsx), Python, and Rust positive/negative/shadowed corpus tests and cold/delta parity checks
  status: completed
  evidence: Added tests/languages/value_position.rs covering TS/JS (.ts/.tsx/.js/.mjs/.jsx), Python, and Rust positive/negative/shadowed cases plus cold/delta parity; updated baseline.rs, rust/syntax.rs, and impact_context.rs; 305/305 languages, 111/111 query_context, and 126/126 acdd-index lib tests pass
receipt:
  run_id: LS-016-value-positio-20261225112746-3878230-1
  node_cursor: root:value-position-fact.deliver
  gate_id: deliver
  worker_id: ls016-t1-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: f847dd9c047e5271bf20f422e49a8a8b4a184a74
  committed_oid: 15c98bc2498e2276c32e7e755825f464bf45900a
  accepted_at: 2026-12-25T15:20:08.689Z
  need_proofs:
    value-position-fact.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/ast/visitor/value_position.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/types/value_position.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:11 — new public callable `new`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:24 — new public callable `new`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:37 — new public callable `all`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:41 — new public callable `fields`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/typed_facts/string_table.rs'' relates to ''crates/acdd-index/src/typed_facts/binary.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/resolution/value_flow_phase/inferred.rs'' relates to ''crates/acdd-index/src/linker/resolution/value_flow_phase/dispatch.rs'' (12 shared commits/callees)'
        execution_digest_salt: index_generation=6ce74af3ddf63aa1cfb33336bfcfca60b7e7b98ba32036429a59e357a145dade;live_files_digest=fbe3ed64b905736992ba86529bc54b29466be4863442865412af9aa370767e12
  rollup:
    verified_invariants:
      applicable:
      - 'INV-VALUE-POSITION-SINGLE-FACT: One generic AST walker and `ReceiverHint::ValuePosition` replace `CallableArg`, non-dynamic `Reads`, `extract_struct_expression_calls` value walk, `wire_value_expr_callbacks`, and value-name wiring in `wire_path_facts` (while `ENTRYPOINT_BASE` root seeding stays intact).'
      - 'INV-VALUE-POSITION-PROVEN-TARGET: Non-declaration data identifiers, member keys, literals, and shadowed locals emit 0 edges and 0 `unresolved` coverage rows.'
      verified: []
    review_summary: 'feat(index): add declarative ValuePositionSyntax walker and retire dead_tails shadow linker'
```

- **Wave**: `0` | **Budget**: `~260` net production LOC (net after deleting shadow wiring). Escalate on `acdd_blackboard` before exceeding `~360`.
- **Reference pattern**: `CallSyntax` / `SyntaxGrammarSpec` declarative tables (ADR 0017) and `ReceiverHint::CallableArg` zero-noise handling in `value_flow_phase/mod.rs`.
- **Edge cases**: TS `{ fn: "label" }` / `{ fn: other }` -> no edge to `fn`; TS local variable shadowing module function in `{ fn }` -> no edge; Python `a or b` where both are local variables -> 0 unresolved coverage; Python dynamic file loader (`importlib.util.spec_from_file_location`) stays intact; Rust `const`/`static` array/tuple of fn pointers -> edge from enclosing owner; spread `{ ...inner }` where `inner` is a local object -> connects reachability through `inner` or same-scope object binding without inventing edges across unresolved modules; `ENTRYPOINT_BASE` nodes stay rooted.
- **Mutation to catch**: matching member/dict keys instead of values; emitting `unresolved` coverage for plain data identifiers; accidentally deleting `ENTRYPOINT_BASE` seeding from `wire_path_facts`; keeping `wire_value_expr_callbacks` alive instead of real edges.

### task: single-liveness-graph

```yaml
task_ref: single-liveness-graph
target: Consolidate dead_tails traversal into a single Liveness graph over all declarations with Proven|Possible edge strength, edge-kind provenance, single-seed filtered reachability queries, typed RootReason values, and LanguageProfile::tracks_data_container_reads (INV-DATA-OWNER-FAIL-OPEN)
scope:
- crates/acdd-index/src/languages/profile/language_profile.rs
- crates/acdd-index/src/db/traversal/
- crates/acdd-index/src/db/analyze/score/collect.rs
- tests/query_context/
depends_on:
- value-position-fact
tags:
- default
invariants:
- 'INV-LIVENESS-SINGLE-GRAPH: Prod, test, and single-seed filtered reachability share one `Liveness` graph over all declarations with typed `RootReason` values, edge-kind provenance, and `Proven | Possible` edge strength.'
- 'INV-DATA-OWNER-FAIL-OPEN: A top-level non-callable container or data declaration remains live unless `LanguageProfile::tracks_data_container_reads()` returns `true` (default `false`); container literals inside a callable inherit the enclosing callable owner.'
acceptance_criteria:
- 'AC-2: GIVEN a callable referenced only inside an unreachable function `dead() { return { fn }; }`, WHEN `dead_tails` runs, THEN both `dead` and `fn` are reported unreachable; GIVEN a callable referenced by a reachable function or a fail-open top-level data owner, THEN `fn` is live; GIVEN single-seed per-test traversal restricted to `Calls | References`, THEN it matches `ReachGraph` semantics; GIVEN every existing `dead_tails` contract test and `score/collect.rs`, THEN all pass.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: typed-liveness-model
  title: Add LanguageProfile::tracks_data_container_reads (default false) and introduce Liveness graph with all-declaration vertices, Proven|Possible + edge-kind edges, single-seed filtered query, and typed RootReason
  status: completed
  evidence: 'Added LanguageProfile::tracks_data_container_reads (default false) and unified Liveness graph in crates/acdd-index/src/db/traversal/liveness/ (outside #[cfg(feature = "lint")]) with all-declaration vertices, EdgeStrength (Proven|Possible), LivenessEdgeKind, RootReasons bitset over closed RootReason variants (Export reserved with zero producers), and reach_from_seed/prod_live_excluding with production callers; cargo check -p acdd-index --no-default-features and strict clippy passed.'
- subtask_ref: owner-flow-and-fail-open
  title: Replace unconditional non_test_ref_targets / non_callable_prod_targets rooting with owner reachability and INV-DATA-OWNER-FAIL-OPEN, updating score/collect.rs if signature changes
  status: completed
  evidence: Replaced unconditional non_test_ref_targets/non_callable_prod_targets rooting with owner reachability, DataOwner fail-open (top-level non-callable non-registration production nodes when !tracks_data_container_reads, including Module callers), production-only GeneratedOwner, and Registration->Entrypoint; moved dead_tails core to liveness/ keeping dead_tails/mod.rs as thin report/paging/dangling projection; score/collect.rs compiles unchanged under --no-default-features.
- subtask_ref: liveness-seam-tests
  title: Add unit/integration tests for unreachable-owner references, fail-open top-level containers, single-seed edge-filtered reachability, RootReason classification, and prod/test parity
  status: completed
  evidence: Added unit tests in db/traversal/liveness/reachability.rs (non-callable chain, RootReason filtering, reach_from_seed edge mask & Possible flag, SQLite confidence & zero-occurrence exclusion) and integration test liveness_owner_flow_fail_open_and_generated_owners in tests/query_context/impact_context.rs; acdd-index lib liveness (2/2), query_context (112/112), languages visibility & dead_tails_seams (2/2), core arch_lint (50/50) passed.
receipt:
  run_id: LS-016-value-positio-20261225112746-3878230-1
  node_cursor: root:single-liveness-graph.deliver
  gate_id: deliver
  worker_id: ls016-t2-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: e2017a409ec4f74aff84c9f3c0a8aca1e8604917
  committed_oid: fde5d38d56079c2e128cd20c1692f1d688c17729
  accepted_at: 2026-12-25T16:45:26.748Z
  need_proofs:
    single-liveness-graph.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/graph.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/nodes.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/reachability.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/roots.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/types.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/profile/language_profile.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/markup/html/mod.rs'' relates to ''crates/acdd-index/src/languages/profile/language_profile.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/profile/language_profile.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=321892f73b605972555d126152dce4f79750f0299fc42b1b4f2190b6260f4ee6;live_files_digest=ee00b3086e15e66046bd121a712290076939245b915baced1a5a479addd6eb5a
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LIVENESS-SINGLE-GRAPH: Prod, test, and single-seed filtered reachability share one `Liveness` graph over all declarations with typed `RootReason` values, edge-kind provenance, and `Proven | Possible` edge strength.'
      - 'INV-DATA-OWNER-FAIL-OPEN: A top-level non-callable container or data declaration remains live unless `LanguageProfile::tracks_data_container_reads()` returns `true` (default `false`); container literals inside a callable inherit the enclosing callable owner.'
      verified: []
    review_summary: 'feat(traversal): consolidate liveness graph with typed roots and fail-open data owners'
```

- **Wave**: `1` | **Budget**: `~190` net production LOC. Escalate before `~290`.
- **Edge cases**: module-level exports and decorators stay rooted (`RootReason::Export` / `Entrypoint`); `UnresolvedReceiver` becomes an explicit `RootReason` (behavior preserved while making it observable); nested closures and container literals inside a callable attach to that enclosing callable (NOT fail-open top-level roots); top-level non-callable `object` / `constant` with `tracks_data_container_reads() == false` stays live (`INV-DATA-OWNER-FAIL-OPEN`).
- **Mutation to catch**: unconditionally adding every prod `References` target to `roots`; failing to traverse through non-callable declarations in `compute_prod_live`; flagging a callable held by a live registry object when `tracks_data_container_reads()` is `false`; treating a container literal inside `dead()` as a fail-open root.

### task: reach-consumers

```yaml
task_ref: reach-consumers
target: Cache one shared Liveness graph on LintIndexData across forked lint lanes, migrate dead_tails, unused_public_api, syntax.test_without_production_path, syntax.special_case, docs.invariant_without_test_reach, and score/collect.rs to read it once per lint pass, and fold dynamic_loader_spellings into production_paths unknown_call_sites (#3229)
scope:
- crates/acdd-index/src/db/traversal/
- crates/acdd-index/src/db/analyze/score/collect.rs
- crates/acdd-index/src/db/lint/mod.rs
- crates/acdd-index/src/db/lint/registry.rs
- crates/acdd-index/src/db/lint/types/mod.rs
- crates/acdd-index/src/db/lint/hygiene/
- crates/acdd-index/src/db/lint/catalog/embedded_examples.rs
- crates/acdd-index/src/db/lint/edit_pulse/rules.rs
- crates/acdd-index/src/db/lint/docs_lint.rs
- tests/query_context/
- docs/reference/mcp-tools.md
depends_on:
- single-liveness-graph
tags:
- default
invariants:
- 'INV-LIVENESS-SINGLE-GRAPH: `dead_tails`, `unused_public_api`, `production_paths` (`test_without_production_path` + `syntax.special_case`), `docs_lint`, and `score/collect.rs` share one cached `Liveness` graph on `LintIndexData` built once per lint pass.'
acceptance_criteria:
- 'AC-2: GIVEN `unused_public_api`, `syntax.test_without_production_path`, `syntax.special_case`, `docs.invariant_without_test_reach`, and `score/collect.rs` fixtures (including staged/diverged checks, single-seed `Calls | References` filtering, `Possible` -> unknown, and `Export` filtering), WHEN lint runs, THEN `Liveness` is built once across forked lanes and all consumer seam tests and this repository 0-finding baseline pass.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: lint-index-liveness-cache
  title: Cache Arc<Liveness> in LintIndexData (shared across index.fork() lanes in registry.rs) and route dead_tails and score/collect.rs through it
  status: completed
  evidence: 'Accepted tree 0a68b074: LintIndexData holds a shared OnceLock liveness slot, cloned via Arc in fork(); hygiene/dead_tails.rs reads index.liveness(); score/collect.rs needs no edit because its lint path goes through evaluate_lint. impl_review r2: unit test forks before first load and asserts Arc::ptr_eq.'
- subtask_ref: unused-public-api-on-liveness
  title: Consume cached Liveness (filtering Export root reason) in unused_public_api without reloading the graph
  status: completed
  evidence: 'Accepted tree 0a68b074: unused_public_api/mod.rs takes &Liveness and uses prod_live_excluding(RootReasons::EXPORT) with no graph reload. impl_review r2: core arch_lint 50/50, query_context 112/112.'
- subtask_ref: production-paths-special-case-and-docs
  title: Consume Liveness single-seed Calls|References reach (mapping Possible to unknown and keeping staged/unresolved-site checks) in production_paths.rs (test_without_production_path + syntax.special_case) and docs_lint.rs
  status: completed
  evidence: 'Accepted tree 0a68b074: production_paths.rs uses reach_from_seed with mask_calls_or_refs; docs_lint.rs reads index.liveness(). impl_review r2 re-ran the nested-containment and staged-diverged repros: both false positives gone.'
- subtask_ref: reach-consumer-parity-tests
  title: Verify single-load caching and all existing unused_public_api, production_paths, syntax.special_case, score, and docs_lint seam tests pass
  status: completed
  evidence: 'impl_review r2 on tree 0a68b074: acdd-index lib filter 22/22, core arch_lint 50/50, query_context 112/112; fork-sharing test present; workspace lint 0 findings, duplicates 0, dead_tails 0. Recorded by the deliver worker from review evidence; tests not re-run at delivery.'
receipt:
  run_id: LS-016-value-positio-20261225112746-3878230-1
  node_cursor: root:reach-consumers.deliver
  gate_id: deliver
  worker_id: ls016-t3-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 0a68b074ce8a1e128ddb8682b680f1b90a763d3f
  committed_oid: 397ad0b18d6887c8b4d91dfd9a43eb1d5af9f8c1
  accepted_at: 2026-12-25T17:39:09.103Z
  need_proofs:
    reach-consumers.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/eval.rs'' relates to ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' (17 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax/mod.rs'' relates to ''crates/acdd-index/src/db/lint/types/mod.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/edges.rs'' relates to ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' (9 shared commits/callees)'
        execution_digest_salt: index_generation=213188389329119d93ffb8ffd2c9c6b5330df11c3b4431b2164a5c2afce2fdb1;live_files_digest=291307ce1cd8d592f16b73a4093647c57eec2a52638e50b3f6432954b11e13c9
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LIVENESS-SINGLE-GRAPH: `dead_tails`, `unused_public_api`, `production_paths` (`test_without_production_path` + `syntax.special_case`), `docs_lint`, and `score/collect.rs` share one cached `Liveness` graph on `LintIndexData` built once per lint pass.'
      verified: []
    review_summary: 'feat(lint): cache shared Liveness graph across lint lanes and migrate reach consumers'
```

- **Wave**: `2` | **Budget**: `<= 60` net production LOC (expected net deletion). Escalate before `~160`.
- **Edge cases**: `production_paths.rs` and `syntax.special_case` must query single-seed closures per test over `Calls | References` only (never leaking `Contains` / `Implements` / other edges into per-test reach) and keep `staged_diverged`, `unresolved_call_sites`, `CallSitesTruncated`/`CallSitesUnrecorded`, and `Possible` -> `unknown` fail-open semantics; `unused_public_api` must not treat `RootReason::Export` as a production caller; `LintIndexData::fork()` must share the `OnceLock<Arc<Liveness>>` across rayon lanes so only one build occurs per lint pass.
- **Mutation to catch**: dropping `Export` filtering in `unused_public_api`; treating `Possible` edges as proven production reach in `test_without_production_path` or `syntax.special_case`; cloning a fresh unpopulated `OnceLock` in `index.fork()` so `Liveness` rebuilds per lane.

### task: value-position-remaining-languages

```yaml
task_ref: value-position-remaining-languages
target: Populate declarative ValuePositionSyntax tables for Go, Java, Kotlin, C#, PHP, Ruby, C, and C++ so container, assignment, branch, and argument callable values work uniformly across all programming languages, and document the model in docs/reference/languages.md
scope:
- crates/acdd-index/src/languages/programming/
- tests/languages/
- docs/reference/languages.md
extended_scope:
- path: crates/acdd-index/src/languages/types/value_position.rs
  reason: 'Admit canonical ValuePositionSyntax schema and language-free AST walker for generic positional child selection, wrapper child-kind filtering, direct call-argument-list matching, and positional callable-reference normalization (resolves #3306 A1/A2/A3 and #3310 F1/F2; strictly disjoint from sibling reach-consumers).'
- path: crates/acdd-index/src/ast/visitor/value_position.rs
  reason: 'Admit canonical ValuePositionSyntax schema and language-free AST walker for generic positional child selection, wrapper child-kind filtering, direct call-argument-list matching, and positional callable-reference normalization (resolves #3306 A1/A2/A3 and #3310 F1/F2; strictly disjoint from sibling reach-consumers).'
depends_on:
- value-position-fact
tags:
- default
invariants:
- 'INV-VALUE-POSITION-SINGLE-FACT: Remaining language profiles declare `ValuePositionSyntax` data only, with zero bespoke per-language walker code.'
acceptance_criteria:
- 'AC-3: GIVEN fixtures in Go, Java, Kotlin, C#, PHP, Ruby, C, and C++ placing functions in map/slice/array/struct/table literals, assignments, ternary/conditional branches, or call arguments, WHEN indexed, THEN each callable gets a proven edge with 0 `unresolved` coverage rows.'
- 'AC-5: GIVEN updated `docs/reference/languages.md`, WHEN `acdd docs check` and `acdd validate` run, THEN they pass.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: remaining-language-tables
  title: Declare ValuePositionSyntax tables in Go, Java, Kotlin, C#, PHP, Ruby, C, and C++ profiles
  status: completed
  evidence: 'ValuePositionSyntax tables for Go, Java, Kotlin, C#, PHP, Ruby, C, C++ accepted at candidate tree 94bed0d63822c14a80dceeb63eb75e40d9e53d55 by R3 reviews: impl_review rev 3 (ls016-t4-impl-reviewer-3) and arch_review rev 4 (ls016-t4-arch-reviewer-3); build rev 4 passed'
- subtask_ref: polyglot-value-position-corpus-and-docs
  title: Add polyglot corpus tests (respecting compile-time lang-* feature flags) and document ValuePositionSyntax in docs/reference/languages.md
  status: completed
  evidence: 'tests/languages/value_position.rs corpus and docs/reference/languages.md accepted at candidate tree 94bed0d63822c14a80dceeb63eb75e40d9e53d55 by R3 reviews: impl_review rev 3 (ls016-t4-impl-reviewer-3) and arch_review rev 4 (ls016-t4-arch-reviewer-3); build rev 4 passed'
receipt:
  run_id: LS-016-value-positio-20261225112746-3878230-1
  node_cursor: root:value-position-remaining-languages.deliver
  gate_id: deliver
  worker_id: ls016-t4-deliver-1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 94bed0d63822c14a80dceeb63eb75e40d9e53d55
  committed_oid: 175197e0827657cc1fc6487e2960626e50cb8f12
  accepted_at: 2026-12-25T18:23:17.777Z
  need_proofs:
    value-position-remaining-languages.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:17 — new public callable `from_field`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:25 — new public callable `field_name`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:48 — new public callable `last`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:71 — new public callable `last`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:78 — new public callable `self_node`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/types/value_position.rs:123 — new public callable `child_kinds`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/go.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/go.rs'' (7 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/types/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/php.rs'' (7 shared commits/callees)'
        execution_digest_salt: index_generation=be4515fa9e666142010269f2bffa694bb967431afc209803d9b2527aebf11b0c;live_files_digest=1d276faae5c90d7effb93e1c9969808799e33192a38d4ebdfb9372258acd5ed6
  rollup:
    verified_invariants:
      applicable:
      - 'INV-VALUE-POSITION-SINGLE-FACT: Remaining language profiles declare `ValuePositionSyntax` data only, with zero bespoke per-language walker code.'
      verified: []
    review_summary: 'feat(languages): add declarative ValuePositionSyntax tables and positional selectors across all remaining languages'
```

- **Wave**: `3` | **Budget**: `~140` net production LOC (pure declarative tables).
- **Edge cases**: compile-time feature gates (`--no-default-features --features lang-go` etc.); C/C++ function pointers in struct initializers and arrays (`handler_t ops[] = { handle_a }`); Go composite literals (`map[string]func(){"a": fn}`); Java/Kotlin/C# method references where grammar emits simple identifiers or member paths.
- **Mutation to catch**: adding language-specific branches to `ast/` instead of profile tables; emitting `unresolved` rows for non-callable literal values.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, plus `cargo test --workspace --all-targets` and feature-cell checks (`lang-go`, `no-lint`). Compare `dead_tails.unreachable` finding lists (not only totals) on pinned commits of `grid-view-spec` and `traverse-pim` before and after.

## Risks

| Risk | Control |
|---|---|
| Stopping unconditional rooting of `References` from dead functions surfaces previously hidden real dead code. | Compare exact finding lists (not only totals) on this repo and reference repos; verify every newly surfaced item is genuinely unreachable. |
| Pruning non-callable containers causes false positives in languages without tracked member reads. | Enforce `INV-DATA-OWNER-FAIL-OPEN`: top-level containers stay live unless `LanguageProfile::tracks_data_container_reads()` is `true` (default `false`). |
| `ValuePositionSyntax` emits too many candidates on large literals and slows builds. | Respect existing per-callable fact budgets and benchmark cold build time on this repo before and after. |
