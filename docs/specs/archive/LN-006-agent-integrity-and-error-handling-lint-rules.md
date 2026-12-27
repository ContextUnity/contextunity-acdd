---
id: LN-006-agent-integrity-and-error-handling-lint-rules
title: Agent-integrity and error-handling lint rules
doc_type: contract
status: completed
depends_on:
- LN-005-rule-engine-and-heuristic-detection-rules
- LS-006-language-facts-layer-and-tier2-parity
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-lint/src/
- crates/acdd-index/src/
- .acdd/lint/
- tests/
- crates/acdd-state/tests/
- docs/architecture/
- docs/reference/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- crates/acdd-index/AGENTS.md
- docs/milestones/LN-006-agent-integrity-and-error-handling-lint-rules.md
- ROADMAP.md
- CHANGELOG.md
- website/
invariants:
- 'INV-AGENT-INTEGRITY-RULES-LANGUAGE-AGNOSTIC: The agent-integrity rules run in shared lint code on persisted facts (test and production roles, call and reference edges, assertion and skip markers, suppression markers, literals, entrypoint reachability) that each language profile supplies; a language without a fact reports nothing rather than guessing.'
- 'INV-DIFF-RULES-NEED-BASE: Rules that judge a change (test weakening, suppression growth) run only when `acdd lint --changed`, `--staged`, or `--base` supplies a base, and report against that base; a full-workspace run without a base skips them explicitly instead of reporting the whole history.'
- 'INV-ERROR-DISCARD-EXPLICIT: A fallible result is either propagated, handled with its error used, or discarded through a profile-declared explicit-discard form with a stated reason; the swallowed-error rule reports every other discard, and a language whose profile declares no fallibility facts reports nothing.'
- 'INV-TESTS-ASSERT-BEHAVIOR: Tests assert observable values; a test whose only assertions check presence or success (`is_ok`, `is_some`, truthiness), that contains no assertion, or that waits on wall-clock sleeps is reported by the test-strength rule.'
- 'INV-AGENT-CLAIMS-GROUNDED: Every agent-authored claim in any schema-declared `SpecDocument` collection (such as `memories`, `milestones`, `incidents`, `adrs`, or custom `acdd.yaml` collections) and in `custom_evidence` review contours that cites a file, line span, symbol, or commit is deterministically verified by one universal `ClaimGrounder` against the indexed code-map and candidate tree; unverified claims are quarantined into an explicit `held` status with a diagnostic reason rather than silently accepted.'
acceptance_criteria:
- 'AC-01: GIVEN a change against a base where production code changed and, in the same change, a test lost assertions, changed an expected literal, or gained a skip or ignore marker, WHEN `acdd lint --base <ref>` runs, THEN it reports a test-weakening finding that names the test and the production symbols changed with it, and a change that only adds tests, or changes a test without touching production code, reports nothing.'
- 'AC-02: GIVEN production code whose return value or branch condition (comparison operand, match arm) uses a literal equal to the expected literal of a strict assertion in a test that reaches that code, or that reads a test-environment flag declared by the profile, WHEN `acdd lint` runs, THEN it reports a special-case finding naming the literal, the test it came from, and the production branch; literals shared with configuration, constants used by both sides through one owner, and test code itself report nothing.'
- 'AC-03: GIVEN tests with no call or reference path to any production symbol, stubs (`todo`-style markers, not-implemented errors, constant-returning bodies declared by the profile) reachable from a production entrypoint, and equality implementations that return a constant or never read the other operand, WHEN `acdd lint` runs, THEN each is reported once with its path to the entrypoint or the missing production path, and stubs only reachable from tests or behind a declared feature gate report nothing.'
- 'AC-04: GIVEN a change that adds a linter or type-checker suppression (profile-declared markers such as `#[allow]`, `@ts-ignore`, `# type: ignore`, `any` casts) next to modified code, WHEN `acdd lint --base <ref>` runs, THEN it reports a suppression-growth finding; a suppression that carries a stated reason where the language supports one, or one that only moves with unchanged code, reports nothing.'
- 'AC-05: GIVEN Rust, Python, and TypeScript fixtures that discard a fallible result (`let _ =` or `.ok()` on a `Result`, `unwrap_or_default` or `unwrap_or_else(|_| ...)` on a `Result`, `if let Ok` with no else, a catch-all `Err(_)`, `except: pass`, an empty `catch`, a handler that only logs) next to legitimate forms (cleanup calls declared by the profile such as file removal or process kill, discards on non-fallible values, `Option` defaults, propagation), WHEN `acdd lint` runs, THEN only the swallowed cases are reported, each naming the fallible callee, and the profile-declared explicit-discard form with a reason reports nothing.'
- 'AC-06: GIVEN the swallowed errors found on the `LS-005` run branch (dropped transaction and trace results in `acdd-state` verify and submit, DB and parse errors turned into empty results in the host documentation domain, stored workflow JSON turned into `None`, gate-definition errors dropped in the state machine, insert errors ignored in symbol preview, PRAGMA results ignored in the writer session), WHEN `swallowed-error-remediation` completes, THEN each either propagates its error, reports it through the existing diagnostics or degraded-result channel, or carries an explicit discard with a reason, and the rule reports zero findings in production code.'
- 'AC-07: GIVEN tests whose only assertions are presence or success checks, tests with no assertions, and tests that sleep, WHEN `acdd lint` runs, THEN the test-strength rule reports each with its file and line, tests that assert values next to a presence check report nothing, and this repository''s findings (311 presence-only assertions and 16 sleeps measured on the run branch) are listed in the receipt with the sleeps replaced by deterministic waits.'
- 'AC-08: GIVEN call edges emitted inside profile-declared loop constructs (`in_loop: true`) and persisted field/parameter type facts (`type_patterns` selector in `.acdd/lint` and `acdd-rule` blocks), WHEN `acdd lint` runs declarative N+1 loop-I/O and primitive-ID rules, THEN production calls inside loops reaching I/O, DB, parser, or subprocess zones (direct or 1-hop) and raw `String` domain-ID fields (`*_id`, `*_oid`, `node_cursor`) outside wire-DTO zones (`cli`, `mcp`) are reported with pass/fail eval fixtures.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
closure:
  status: completed
  closed_at: 2026-12-20T14:43:07.309Z
  target_base: dev
  target_base_commit: 78423d72fd97c0802cf0930788ce76612b8f6ded
  task_receipts:
    agent-claim-provenance-and-held-quarantine:
      run_id: LN-006-agent-integri-20261219212311-1510643-1
      node_cursor: root:agent-claim-provenance-and-held-quarantine.deliver
      gate_id: deliver
      worker_id: ln006-t9-deliver
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 8258fc4aa2e4e0f0992a15233ee8966665dfbb3f
      committed_oid: 62405498910a37d988519659d91a7663792f6bd0
      accepted_at: 2026-12-20T12:11:30.723Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    builtin-rule-hardening-and-anti-gaming-hints:
      run_id: LN-006-agent-integri-20261219212311-1510643-1
      node_cursor: root:builtin-rule-hardening-and-anti-gaming-hints.deliver
      gate_id: deliver
      worker_id: ln006-t8-deliver
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 5c188dc8de7ecf1f8dcdfcb938489dd814341951
      committed_oid: d853bad80be6c7fd02542fd1f110a7f144eefdaf
      accepted_at: 2026-12-20T10:48:35.594Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    error-handling-facts-and-rule:
      run_id: LN-006-agent-integri-20261219212311-1510643-1
      node_cursor: root:error-handling-facts-and-rule.deliver
      gate_id: deliver
      worker_id: ln006-t4-deliver
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 20fa53210e709c696b29e05331455032b63e86be
      committed_oid: 5b394daff947d567f7e4b12b494ed2a7164cba82
      accepted_at: 2026-12-20T05:02:40.673Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    loop-call-and-type-pattern-selectors:
      run_id: LN-006-agent-integri-20261219212311-1510643-1
      node_cursor: root:loop-call-and-type-pattern-selectors.deliver
      gate_id: deliver
      worker_id: ln006-t7-deliver
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 2d789a48292bdec19a1cf8088d913432d40bc87c
      committed_oid: 2000cc3c78344a89a236e92d8f046d0f7bdc6c7f
      accepted_at: 2026-12-20T09:31:30.792Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    reachable-stub-and-equality-rules:
      run_id: LN-006-agent-integri-20261219212311-1510643-1
      node_cursor: root:reachable-stub-and-equality-rules.deliver
      gate_id: deliver
      worker_id: ln006-t3-deliver-reviewer
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 49fc1fe9d7879558d6a8148d26582d5f030f6100
      committed_oid: 784a87cea652d888e4fa47df4bf5306cdb6f3ac2
      accepted_at: 2026-12-20T03:53:50.815Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    special-case-and-production-path-rules:
      run_id: LN-006-agent-integri-20261219212311-1510643-1
      node_cursor: root:special-case-and-production-path-rules.deliver
      gate_id: deliver
      worker_id: ln006-t2-deliver-reviewer
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 1c8f908e8eaa6dc3313736187532dfe24e5b73e5
      committed_oid: 62e3be4f19928381ea0cf33d81d2ec26b2d7d5e0
      accepted_at: 2026-12-20T02:20:38.933Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    swallowed-error-remediation:
      run_id: LN-006-agent-integri-20261219212311-1510643-1
      node_cursor: root:swallowed-error-remediation.deliver
      gate_id: deliver
      worker_id: ln006-t5-deliver
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 9a63e01fb1470d1d53425ed15789b77b469031c5
      committed_oid: c34b1e1a78a550d3fd6c68ba346bb7faaa67549a
      accepted_at: 2026-12-20T07:09:32.840Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    test-strength-rule:
      run_id: LN-006-agent-integri-20261219212311-1510643-1
      node_cursor: root:test-strength-rule.deliver
      gate_id: deliver
      worker_id: ln006-t6-deliver
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 3562daa6a6d34abb833db4c7eca8a669c6e3dac0
      committed_oid: d77733a34c7475e760cf2ca4e27f0b76db1f21e8
      accepted_at: 2026-12-20T08:10:47.510Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    test-weakening-and-suppression-growth:
      run_id: LN-006-agent-integri-20261219212311-1510643-1
      node_cursor: root:test-weakening-and-suppression-growth.deliver
      gate_id: deliver
      worker_id: ln006-t1-deliver-reviewer
      claim_revision: 1
      contract_revision: 1
      candidate_tree: e3901c36dfa957d6633f6febffa1d5cb5bc3f3e8
      committed_oid: d238659657186c6fdab154678d627b4c0f311379
      accepted_at: 2026-12-20T00:00:33.253Z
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
      LN-006 blueprint decision (ln006-architect).
      1. One fact owner per concern, extended upstream (no lint-time text scanning): the shared single-pass walk (CallableMetricsTracker) publishes bounded per-callable node details driven only by profile-declared tables in SyntaxGrammarSpec / LanguageProfile: test-assertion facts (assertion calls by role strict/presence/other, decoded expected literals of strict assertions, skip markers, sleep calls), suppression facts (marker + has_reason), stub/constant-body + parameter-read facts, discard/handler facts, and an in_loop flag on call sites. TestVocabulary text substrings and AssertionStats/weakened_helpers token counting are deleted, not wrapped.
      2. Diff rules (syntax.weakened_assertion kept as the rule id, now fact-based; new suppression growth) compare baseline vs current per (path, qualname) by extracting BOTH revisions of changed files through ast::extract_typed (the cognitive-complexity baseline pattern) with credit_moves for moved code. Without a base they are listed in a new additive LintReport skipped-rules list with reason (INV-DIFF-RULES-NEED-BASE) - additive CLI/MCP output field, flagged for owner visibility.
      3. Graph rules reuse existing owners: test-without-production-path on LintIndexData edges + test roles; reachable stub via the dead-tails entrypoint reachability owner (db/traversal) with a witness path; swallowed-error fallibility from persisted return_type facts joined to call sites via edge_occurrences (ADR 0017 join).
      4. Special-case (AC-02) stays narrow per the owner's removal of noisy literal heuristics (243496a8): a production decision literal is reported only when it equals a strict-assertion expected literal of a test that reaches that callable, and it is absent from config-role files and other production owners; candidate production files are prefiltered by those literals as anchors and matched through the shared PreparedAstMatcher with profile-declared decision/test-env patterns. No persisted general literal table.
      5. in_loop rides on call_sites (no edges/edge_occurrences schema or commitment change). New rules stay in existing categories; no new LintCategory.
      6. ClaimGrounder = one acdd-state usecase; claim extraction from schema-declared citation fields in acdd-spec; symbol/span grounding through the code DomainProvider check port (INV-STATE-NO-INDEX); 'held' is a closed verification outcome on the existing check-result channel that fails the gate closed with a reason - no new SpecStatus.
      Spec amended + synced (b4be6d89): task scopes fixed (stale crates/acdd-core/src/lint.rs -> crates/acdd-lint/src/; ast/ + models/ admitted where facts are published), loop-call task split: built-in hardening items -> new task builtin-rule-hardening-and-anti-gaming-hints (wave 7, ~450), ClaimGrounder moved to wave 8.
    - 'LN-006 blueprint round 2 (closes #2298, extends #2297). (1) Tasks 1/3/4 scope += crates/acdd-core/src/ (NodeDetailKey in contracts/facts.rs) and crates/acdd-index/src/linker/ (body-only lint details stripped from resolution digests, linker/model/contracts.rs); recorded in consumers. (2) Task 5 scope += crates/acdd-state/tests/ and CHANGELOG.md. (3) Task 9 scope += crates/acdd-core/src/ and crates/acdd-state/tests/; custom_evidence grounding runs in usecases/submit (already holds CompositeDomainProvider), memory grounding in usecases/verify, machine/submit stays pure; held = existing DomainCheckOutcome::Failed on CheckResultRecord + one new closed ErrorCode variant (no new outcome variant, no SpecStatus). (4) canonical_owners populated for Tasks 5 (swallowed-error evaluator, existing Result/ErrorCode, existing diagnostics/degraded channels, explicit-discard form) and 6 (Task 1 test-fact table, CallableMetricsTracker detail, LintIndexData helper credit, tests/common waits). (5) Task 1: LintReportCache + GatedCategories::annotate/render_skipped_categories added to consumers/reference_patterns; edge case: cached LintReport without skipped_rules deserializes via serde default or is invalidated by the cache key. (6) AC-02 narrowed to strict-assertion expected literals of tests reaching the callable (owner decision 243496a8); stale ''literal facts from LN-005'' and ''after LS-008'' wording removed.'
    - '{"approved_max_net_loc": 650, "reason": "Task 1 atomically deletes TestVocabulary/AssertionStats (~-450 LOC) and adds profile-declared assertion/suppression/skip facts, two diff evaluators, skipped_rules across LintReport/cache/CLI/MCP, and catalog examples. Approved 650 ceiling so Task 1 stays atomic without splitting. Also approved: profile-declared macro-invocation assertion form for Rust assert!/assert_eq! (zero language-id branches in shared ast/)."}'
    - '{"approved_max_net_loc": 780, "reason": "Task 1 R2 cleanly fixed all 6 high + 1 medium #2304 defects (staged vs unstaged, unresolvable --base skipped_rules, parse error exclusion, move/rename credit, signature-only prod changes, expected_operands, strict suppression reason parsing) + Rust catalog pass example. Actual verified net_loc is 766; lint 0 errors, duplicates/dead_tails 0, clippy clean."}'
    - '{"approved_max_net_loc": 800, "reason": "Task 1 R3 fixed all 4 #2307 defects (--staged reads Git index blob, unreadable baseline blob excluded, word-boundary check for noqa_extra, 4 regression rows). Actual verified net_loc is 784 (+4 over 780)."}'
    - '{"decision": "Defer staged-snapshot helper graph linking", "reason": "Helper call edges (test_callees) come from the indexed SQLite graph (worktree index); linking staged blobs in-memory is out of Task 1 scope. Core --staged index blob read (rev_path_spec :./path + batched read_git_blobs_at_paths_batch) and positive staged controls are fixed in R4 (net_loc 793/800)."}'
    - '{"decision":"approve_max_net_loc","approved_max_net_loc":450,"node_id":"task:special-case-and-production-path-rules","reason":"T2 special-case-and-production-path-rules verified cleanly with net_loc 431 vs budget 420 (+11 LOC)."}'
    - '{"decision":"approve_max_net_loc","approved_max_net_loc":650,"node_id":"task:special-case-and-production-path-rules","reason":"T2 R2 added structural AST special_case.rs (satisfying ARCH-TREE-SITTER-CONFINED and wide_directory), YAML/TOML config tables, References edges, and resolution_coverage uncertainty to close #2324 and #2325; net_loc 632 verified with 0 lint errors and 0 duplicates."}'
    - '{"decision":"approve_max_net_loc","approved_max_net_loc":920,"node_id":"task:special-case-and-production-path-rules","reason":"T2 R3 resolved all findings from #2327 and #2328: INV-SHARED-CODE-LANGUAGE-FREE, canonical ArchSourceProvider + staged snapshot isolation, anchor prefilter (12.8s -> 3.35s debug), canonical YAML/TOML StringLiteralSpec decoding, role-filtered non-decision second-owner scan (15 -> 2 repo findings), call-site-only uncertainty, component-aware harness_roots, 30/30 eval passed, 0 lint errors/duplicates/dead_tails. Approved net_loc 899/920."}'
    - '{"decision":"approve_max_net_loc","approved_max_net_loc":1100,"node_id":"task:special-case-and-production-path-rules","reason":"T2 R4 closed every finding from #2336 and #2337: canonical matchers_satisfy_anchors with StringLiteralSpec escapes + adjacent fragments, macro-arg uncertainty vs same-line import exclusion (test_without_production_path 9 -> 2), value_wrappers/tail_containers (special_case 2 -> 1), search_matchers_in_tree + 10k horizon, staged ast::extract_typed snapshot seam, cli.md docs, 38/38 eval passed, 0 lint errors/duplicates/dead_tails, only 3 warnings across 130 rules. Approved net_loc 1071/1100."}'
    - '{"decision":"staged_reachability_deferral","node_id":"task:special-case-and-production-path-rules","reason":"Per #2314, full in-memory staged workspace graph linking is out of scope for LN-006. For Task 2 R5, keep staged source & assertion extraction, and when a staged file differs from the live index (unstaged edits on a staged file), fail quiet (treat reachability as unknown / skip) so neither direction emits a false finding from working-copy calls."}'
    - '{"decision":"approve_max_net_loc","approved_max_net_loc":1120,"node_id":"task:special-case-and-production-path-rules","reason":"T2 R5 closed all 6 items from #2341 and #2342 (per #2345): structural is_bare_wrapper, canonical last_any, full unescape_into escape coverage, module-scope env reads, collect_literals dedup, fail-quiet diverged staged files. 39/39 eval passed, 0 lint errors/duplicates, only 2 warnings across 130 rules. Approved net_loc 1114/1120."}'
    - '{"decision":"approve_max_net_loc","approved_max_net_loc":600,"node_id":"task:reachable-stub-and-equality-rules","reason":"T3 reachable-stub-and-equality-rules implemented single-pass StubFact+ParamReadFact across Rust/Python/TS, DeadTailsReport::witness_path, both rules + catalog + 72 lines of embedded examples, verified 0 lint errors across 132 rules and 0 duplicates/dead_tails. Approved net_loc 575/600."}'
    - '{"decision":"approve_max_net_loc","approved_max_net_loc":950,"node_id":"task:reachable-stub-and-equality-rules","reason":"T3 R2 closed #2373 and #2374 cleanly: reachable_stub dropped 88 -> 3 real hits, always_true_equality 0, 17/17 eval passed, 0 lint errors/duplicates/dead_tails across 132 rules. Budget raised to 950 to also include witness_path unit tests and FastAPI registration parity/precedence fixture (#2374 #6)."}'
    - '{"decision":"approve_max_net_loc","approved_max_net_loc":1120,"node_id":"task:reachable-stub-and-equality-rules","reason":"T3 R4 runs cargo fmt on task-owned files (+117 lines vs hand-packed 943 -> ~1060), uses NodeDetailKey::RECEIVER_NAME, and adds cli.md rule rows per #2379 and #2380. All behavioral checks already passed by both Opus and Grok."}'
    - '{"approved_max_net_loc": 800, "reason": "Honest rustfmt-formatted implementation of profile-driven ErrorHandlingSpec, AST visitor facts extraction, syntax.swallowed_error rule, eval examples, and docs updates measures 773 net .rs LOC across Rust/Python/TS with 14/14 eval pass and 0 errors."}'
    - '{"approved_max_net_loc": 1050, "reason": "R2 fixes for #2388 and #2389 (propagation stop, closure_discard_methods, wrapper_expr_kinds, unique occurrence join + multiline call_line, fail-closed JSON decode, 29/29 eval fixtures, docs/architecture/indexing.md) plus domain split visitor/error_handling.rs to clear 1000-line ceiling measure 1006 net .rs LOC with 0 lint errors and 46 false positives eliminated."}'
    - '{"decision": "t4-python-ts-handler-only-amendment", "reason": "Per AC-05 and #2391/#2392, Python and TS/JS syntax.swallowed_error coverage in T4 is handler-only (empty/log-only except/catch). Do NOT invent unsound Python/TS return-type heuristics; remove unused cleanup_callees tables from Python/TS/JS ErrorHandlingSpec profiles so there are zero dead config tables (or apply them only if a profile actually reads them). Rust keeps Result return-type discard checks matched structurally via parsed return_type expr and TypeSyntax."}'
    - '{"approved_max_net_loc": 1120, "reason": "Surgical R4 fixes for all 5 findings in #2397 (reads_param reuse on _-prefixed closure bindings, Result provenance for Err(_) arms, unique recorded call_site join, 5 new eval fixtures reaching 36/36, accurate indexing.md/cli.md/mcp-tools.md) measure ~1102 non-blank/non-comment .rs LOC (incl. ~90 lines of rustfmt-only diff on sibling special_case.rs)."}'
    - '{"approved_max_net_loc": 460, "reason": "Allow tiny headroom above 400 for formatting pre-existing production_paths.rs drift (#2410 R3-A1 / #2409 R3-02) plus surgical R3-01 (barrier.rs:457-459 is_shard_root guard / propagate) and R3-03 tests (FTS/PRAGMA error propagation)."}'
    - '{"approved_max_net_loc": 500, "reason": "Allow 500 net .rs LOC (actual 484) to cover rustfmt expansion of pre-existing hand-packed production_paths.rs (#2410 R3-A1 / #2409 R3-02), surgical barrier.rs R3-01 fixes, and R3-03 inline FTS/temp_store PRAGMA tests. Post-format syntax.swallowed_error is 0 prod warnings."}'
    - '{"approved_max_net_loc": 560, "reason": "Allow small headroom above 500 (current 484) for surgical R5 fix of #2415 R4-01 (propagating resolve_gate_def_in_snapshot in linear/helpers/sync/claim routing helpers plus precompleted-sibling test row)."}'
    - '{"approved_max_net_loc": 640, "reason": "Allow small headroom above 560 (current 558) for surgical R6 closure of #2419 (R5-01, R5-02) and #2420 (AR5-01) remaining machine/ routing sites."}'
    - '{"approved_max_net_loc": 360, "decision": "t6-polling-loop-and-inactivity-sleep", "reason": "Approve 360 net .rs LOC (actual 304 prod / 331 total) for R2 fixes (#2430, #2432). Confirm polling-loop sleep exemption (reusing CallableMetricsTracker KindFlag::BranchAndNest, reducing live sleep hits 23 -> 1) and accept the single remaining genuine inactivity-timeout test sleep at tests/mcp/transport.rs:276 (run_parent_loss_case, 1500ms) rather than deleting or faking the inactivity test."}'
    - '{"approved_max_net_loc": 400, "reason": "Bump approved budget from 360 to 400 to cover raw git diff .rs count (362 incl. eval fixtures) plus the 3-LOC R4 fix for #2437 (MacroCallSyntax open delimiter and Ruby while_modifier/until_modifier)."}'
    - '{"approved_max_net_loc": 800, "reason": "Approve 800 net .rs LOC (current 702 + room for 3 focused seam tests) for CallSite.in_loop, InLoopIndex (ADR 0017), TypePatterns/TableSingleWriter/TypeContract, consistent_param_types, 4 repo rules (14/14 eval), and rustfmt-clean code reusing T6 KindFlag::Loop."}'
    - '{"approved_max_net_loc": 900, "reason": "Engine measured production net LOC delta +857 (incl. inline seam tests and .acdd/lint/rules.yaml). Verify passed (exit_code 0, 138 rules evaluated), rustfmt clean. Approve 900 so submit can proceed."}'
    - '{"approved_max_net_loc": 1020, "reason": "R2 resolves all #2446/#2447 findings cleanly (shared CallSiteFacts/load_call_site_facts + ensure_call_occurrences, typed field_type/TypeAnnotation upstream, zero text parsing in shared db/lint, broadened ARCH-TYPED-DOMAIN-ID, narrowed PERF-NO-IO-IN-LOOP, configuration.md, 22/22 eval pass, 0 lint errors, 0 duplicates/dead_tails). Engine measures 999 (.rs-only 852)."}'
    - '{"approved_max_net_loc": 1180, "reason": "Allow modest headroom above 999 for R3 consolidation of ADR 0017 call_sites loaders (deleting duplicate SQL/decode in error_handling.rs and design_depth/universal.rs), consistent_param_types test, 1-hop/live-edit loop fixes, and TS/Python field_type or RegExp cleanup (#2449, #2450)."}'
    - '{"approved_max_net_loc": 560, "reason": "Allow headroom above 450 (current 444) for R2 fixes of #2460 and #2462 (reusing dead-tails reachability walker, gating test_strength/production_paths/test_callees with is_confident, updating arch_lint test matrices, fixtures for receiver/trait/invariant_without_test_reach, docs/reference updates, and rustfmt)."}'
    - '{"approved_max_net_loc": 590, "reason": "Small headroom above 560 (Grok measured 558) for the 2-LOC F12 fix (#2469: include LintDiffContext.staged in report_key) plus 1 cache-isolation test assertion."}'
    - '{"approved_max_net_loc": 560, "reason": "Approve 560 net prod LOC (actual ~495) for ErrorCode::ClaimHeld, schema-declared citation_fields, code.claims provider, universal ClaimGrounder, generalized verify_memory_spec_evidence (-9 net), submit custom_evidence grounding, and docs/reference/tasks.md. All tests, lint, docs check, and hygiene green."}'
    - '{"approved_max_net_loc": 640, "reason": "Small headroom above 560 (current 526) for R2 fixes of #2476/#2478 (real blackboard/spec maps in ground_custom_evidence, exact diagnostic matching, bare-symbol staleness check, single SubmitPreflight + revision check before grounding, deduped file/commit lookups, non-Option provider/check_req, and verify-level non-memory citation_fields test)."}'
    - '{"approved_max_net_loc": 680, "reason": "Allow 680 net prod LOC (actual 654, +14 over 640) for complete R2 closure of #2476/#2478 F1-F7 (preload_citation_sources, exact [claim:{idx}] matching, bare-symbol staleness check, shared build_check_req + single SubmitPreflight + revision check before grounding, deduped file/commit caches, non-Option provider/check_req, verify-level non-memory citation_fields matrix). Verify passed."}'
    - '{"approved_max_net_loc": 760, "reason": "Allow headroom above 680 (current 654) for R3 fixes of #2482 (R2-01 task-item citations, R2-02 malformed/mistyped citations failing closed, remaining F2-F5 and F7 polish)."}'
    - '{"approved_max_net_loc": 860, "reason": "Approve 860 net prod LOC (actual 838) for R3 closure of all #2482 findings (git_commits_in_head_ancestry batching, extract_declared_citations covering tasks in acdd-spec, CitationKeyKind fail-closed validation, defining-path freshness check, single SubmitPreflight, exact prefix [claim:{idx}] matching). Verify passed (exit_code 0)."}'
    - '{"decision": "t9-f5-defer-batch-codemapreader-symbol-api", "reason": "T9 already batches git ancestry (git_commits_in_head_ancestry) and caches per-file digest/overlay + per-symbol InspectCache in run_claims_check. Adding a batch symbol-lookup API to CodeMapReader touches crates/acdd-index/src/db/{facade,symbols}/ which is outside T9 admitted scope and is deferred as a non-blocking follow-up."}'
    deferred_findings:
    - 'Non-blocking arch notes (R2 arch_review): (1) resolve_cli_lint_diff now treats an unresolvable --base as HEAD-scoped for every rule, not only the two diff-integrity rules; a typo''d ref no longer fails loudly (GIT_BASE_INVALID) and docs/reference/cli.md does not state the fallback. Consider documenting or limiting it to the diff-integrity skip. (2) states_reason matches the literal ''='' token in shared visitor code; could move to SuppressionSpec beside attribute_reason_key. (3) by_facts move key is a Debug-format string; a typed key would be cleaner. (4) BaselineSource::unavailable resolves the ref via git per call (evaluator + skipped_rules).'
    - 'LN-006 T1 (non-blocking perf): registry.rs DiffIntegrity staged current() calls read_git_blobs_at_paths_batch per path with a 1-element slice, and Revisions::load calls current() twice per path (retain + scope loop) => ~2N git spawns under --staged. Preload selected paths in one batch call.'
    - '{"kind":"deferred","path":"crates/acdd-index/src/db/lint/hygiene/production_paths.rs","message":"In staged mode, SourceReader scans the staged blob of production and config files, but enclosing() still resolves callables from live-index line spans. #2345 fail-quiet only skips diverged test files. When a production file has unstaged edits, a decision literal could be attributed to a shifted callable span. This is rare because the literal must also match that callable s reached-test candidate literals.","suggestion":"Extend the load_staged_tests divergence check to production paths in special_case and skip diverged production files (fail quiet). Alternatively, fold this into the future staged-graph linking work (#2314)."}'
    - '{"kind":"deferred","path":"crates/acdd-index/src/db/lint/hygiene/production_paths.rs","message":"(1) record_test_literals ignores Closure.unknown, so in staged mode a non-diverged test whose closure passes through a diverged helper still seeds special_case candidates from live-only helper edges. This is a rare false-positive path: the non-diverged target must also return the same literal. (2) staged_diverged reads the staged blob and the disk copy of every indexed path. It is batched, so there is no N+1 subprocess, but it is O(repo) per staged lint.","suggestion":"(1) Seed candidates only from closures without diverged nodes, or fold this into staged-graph linking (#2314). (2) Use a single git diff-files owner in acdd_core::git to list unstaged paths instead of comparing full contents."}'
    - 'T3 arch_review R2 deferred (non-blocking, proportional): (1) compute_prod_live 0-1 BFS marks visited at discovery, so a node first reached via a cost-1 edge keeps that parent even if a zero-cost sibling hop later offers a shorter route; witness is display-only, findings unaffected. (2) collect_dead_tails_with_root now runs the BFS twice for every dead_tails consumer although entry_live/entry_parents are read only by syntax.reachable_stub; consider computing the entry BFS lazily in the lint. (3) Remaining 3 reachable_stub hits are CSharp/Java/Kotlin.sibling_accessible(&self,_a,_b)->true trait-impl policy overrides with intentionally unused params; a profile-declared intentionally-unused-param marker could exempt them. (4) is_feature_gated checks only the callable''s own attributes, not an enclosing cfg-gated mod/impl. (5) reads_param_walk member-field triple (attribute|property|field) repeats fingerprints.rs MemberExclude; a shared grammar-owned accessor would remove both literals.'
    - 'T4 arch_review r3 non-blocking (for pre-handoff doc scan / swallowed-error-remediation): (1) docs/architecture/indexing.md error_handling paragraph names a non-persisted ''reasoned_discard_lines'' field, omits wildcard_pattern_kinds/ignored_binding_prefix, does not name call_sites_unrecorded explicitly, and does not state Python/TS/JS are handler-only (#2395). (2) ErrorHandlingSpec::kinds() does not validate wildcard_pattern_kinds against the grammar. (3) check_discard tests cleanup_callees on the hint and resolve_fallible_callee re-tests it on the same name; one check suffices. (4) Rust sites with #[expect(clippy::let_underscore_must_use, reason=...)] (e.g. acdd-state runner/process.rs:401) are still reported; remediation may want the profile to accept that native reasoned form.'
    - 'test-strength-rule arch_review R1 deferred (non-blocking): (a) Python assertTrue/Java assertTrue/JS ok/Go True now count as presence even when the argument is a comparison (assertTrue(a == b)), while Rust analyzes the assert! condition; cross-language precision asymmetry, consider profile-declared condition-argument analysis for callee-style truthiness assertions. (b) TestFactSpec.presence_assertions carries two meanings keyed on macro_call (callee vs predicate method inside a macro condition); consider splitting into presence_callees / presence_predicates for clarity. (c) Sleeps in Drop impls (tests/common/workspace.rs:529) are unreachable via call edges and not reported. (d) Helper sleeps are reported in helper files outside a diff scope when an in-scope test reaches them.'
    - 'T6 arch_review R2 non-blocking (deferred, polish/doc-scan): (D1) The polling-loop sleep exemption reuses KindFlag::BranchAndNest per #2434. That table is broader than loops: it also includes Rust match_expression, TS/Java switch/catch/ternary, Python match/except_clause/conditional_expression, and Ruby rescue (Ruby declares no loop kinds). So a sleep in a match arm, catch, except, or ternary is silently exempt, while Ruby loop sleeps are still reported. If precision matters later, add a profile-declared loop subset and leave BranchAndNest as is. (D2) The catalog description (decl.rs syntax.test_strength) and the docs/reference/mcp-tools.md row do not mention the loop-backoff exemption, and no eval pass fixture (e.g. rust_sleep_in_polling_loop) proves it. Add one pass row and one docs clause during polish or the pre-handoff doc scan.'
    - 'T7 arch R3 non-blocking: (1) ''field_type'' is a raw detail-key string at 5 sites (ast/mutation.rs:47, visitor/declaration.rs:59, db/lint/types.rs:859, rust/mod.rs:836-837); add NodeDetailKey::FIELD_TYPE in acdd-core contracts/facts.rs (out of this task''s scope) beside RETURN_TYPE/PARAM_TYPES. (2) load_call_site_facts runs a full nodes scan separately for pass_through, test_only_param, error_handling and InLoopIndex; consider caching on LintIndexData. (3) check_one_hop_loop_violation rescans all rule externals per in-loop edge (O(edges x externals)); index externals by path. (4) Python/TS profiles declare no loop_callbacks (forEach/map callbacks are not in_loop). (5) PERF-NO-HOTLOOP-RECOMPILE rust_regex_new_outside_loop pass row lacks ''use regex::Regex'', so it passes without resolution.'
    - T8 R1 arch_review non-blocking notes. (a) duplicates.signature_homonym groups by param names only and gives 63 live warnings. Many are per-language profile conventions such as kind(kind) x5 and extract(node, source) x3. Adding the persisted PARAM_TYPES to the group key would raise precision. (b) collect_signature_homonym_violations re-derives trait_members with raw 'trait'|'interface' kind literals, mirroring design_depth/universal.rs:144-150. Prefer NodeKind::Trait/Interface.as_str() or one shared predicate. (c) docs_lint::evaluate_doc_integrity_rule skips f.kind == "invariant_without_test_reach" by string. Compare against BuiltinRuleId instead. (d) IndexedEdge.is_confident's occurrence_count > 0 is always true on the live index (no zero-occurrence edges), and Calls edges are never heuristic, so the gate currently only filters implements|heuristic edges.
    - 'T8 R2 arch_review non-blocking: (1) design_depth::with_graph clones every confident IndexedEdge (incl. path String) on each design-depth evaluator call; cache a confident-edge view on LintIndexData or filter by reference. (2) IndexedNode.params (new) and design_depth::load_callable_sig_info both decode NodeDetailKey::PARAMS; extracted_state_carrier could read helper.params instead of sig_info.params, and long term one loader should own params. (3) record_test_reachable switches between a local and a global seen set depending on the filter. It is correct (callers_of keys only for the None path), but a short comment would help. (4) Pre-existing base failures (also red on 2000cc3, per #2462): arch_lint::primitives_and_hygiene::structural_complexity_homonym_unused_zone_and_enforced_invariant_contract_matrix (unreachable!() types.rs:136 via production_paths) and docs_acdd_rule_extraction_and_cold_cache_delta_merkle_parity (primitives_and_hygiene.rs:110). Route them to a milestone task before run_tests. (5) R1 #2461 (b) and (c) still open: trait/interface kind literals and the docs_lint f.kind string compare.'
    - 'Nit (non-blocking, R3 arch review): hygiene/revision_scopes.rs scope_of reads detail(node, "cognitive_complexity") while NodeDetailKey::COGNITIVE_COMPLEXITY exists (acdd-core facts.rs:239); same pre-existing literal at design_depth/universal.rs:47. Switch both to the constant in a later polish.'
    - 'Deferred from arch review R1 (#2476): custom_evidence citation keys are a hardcoded list (cited_symbols, citations, commits, cited_files, file_spans) that overlaps with context/tiers.rs CITATION_KEYS. Free-text review-contour evidence strings are not grounded. Consider a schema-declared proof citation_fields setting that mirrors SpecItemConfig.citation_fields, and batch commit-ancestry checks (currently one git subprocess per commit claim).'
    - 'Deferred from arch review R2 (non-blocking): (a) ground_submit_custom_evidence (submit/mod.rs) repeats the 6-line claim-currency predicate from inspect_submit_preflight (freshness.rs:203-211); extract one shared predicate. (b) code.claims runs one inspect query per symbol and ClaimGrounder::check_commit one git merge-base per distinct OID (deduped, not batched). (c) preload_citation_sources loads workspace spec items whenever any non-blackboard citation exists, including pure sym:/commit: claims; narrow needs_specs to spec-shaped citations.'
    - 'arch_review R3 non-blocking: (1) git_commits_in_head_ancestry streams the full ''rev-list HEAD'' history once per grounding call (bounded subprocess count, but cost scales with history size); consider a bounded ancestry primitive later. (2) code.claims still resolves each distinct symbol through inspect_with_path_options and reads the presentation field node.path; CodeMapReader has no batch/structural selector resolver, and adding one would mean extending scope into acdd-index db/reader (impl-review F5 owns this call). (3) The commit OID shape predicate (4..=40 hex) appears in both claims.rs and acdd_core::git::repo; a later pass could expose one predicate from the git owner.'
    - 'Non-blocking (integration_review): after the compute_schedule shim removal, compute_schedule_with_specs / decode_machine_profile_from_run_with_specs take Option<&BTreeMap<..SpecConfig>> where every production caller passes Some(&config.spec_collections) and only tests pass None; consider a non-Option &BTreeMap parameter (tests pass an empty map) and dropping the _with_specs suffix now that no unsuffixed variant exists. tests/mcp/lint_surface.rs max_output_bytes 2048->2560 accepted as proportional to the six new rule ids in the governance summary.'
  metrics_summary:
    decisions_count: 37
    deferred_findings_count: 16
    failed_traces: 22
    passed_traces: 81
    task_receipts_count: 9
    tasks_cancelled: 0
    tasks_completed: 9
    tasks_total: 9
    total_claims: 159
    total_review_cycles: 2
    total_traces: 111
---

# LN-006: Agent-integrity and error-handling lint rules

Coding agents fail in a recognisable way: when a test fails they weaken the test, special-case the expected answer, suppress the warning, or leave a stub that looks finished. Published evaluations show this is the main cheating route for current models (for example ImpossibleBench, arXiv 2510.20270, where test edits made up most cheats; the METR reward-hacking report; model system cards). Generic linters cannot see it because they lack test and production roles, call graphs, and a base to compare against. ACDD has all three.

| Rule | Detects | Facts |
|---|---|---|
| test weakening (diff) | a test loses assertions, changes an expected literal, or gains a skip while production code changes in the same diff | test roles, profile assertion and skip markers, diff base |
| special-case | a production branch or return uses a literal equal to the expected literal of a strict assertion in a test that reaches it, or reads a test-environment flag | strict-assertion expected-literal facts, profile test-environment flags, test roles, call reach |
| test without production path | a test that reaches no production symbol | call and reference edges, test roles |
| reachable stub | a stub marker or constant body reachable from a production entrypoint | profile stub markers, entrypoint reachability |
| always-true equality | an equality implementation returning a constant or ignoring the other operand | profile equality-method declarations, AST |
| suppression growth (diff) | a new suppression marker next to modified code | profile suppression markers, diff base |

The existing `syntax.weakened_assertion` rule is diff-scoped but matches text tokens; this milestone replaces it with the fact-based test-weakening rule instead of adding a second rule.

Non-goals: no runtime detection, no blocking of test edits (read-only tests are a workflow decision), and no security taint analysis.

### Error-handling and test-strength rules

Swallowed errors are the most common harmful pattern in LLM-written code (one study of ChatGPT Java code found incomplete exception handling in 88% of sampled cases, arXiv 2309.15606), and this repository has them too. A sweep of the `LS-005` run branch found about 60 `let _ =` on real fallible operations (transactions, trace writes, git, child processes), about 250 `.ok()` conversions, `unwrap_or_default` turning DB errors into empty sets, and `if let Ok` with no else on a code-map open. The weak-test side shows 311 tests whose only assertions are `is_ok`/`is_some` and 16 sleeps in tests, including two 5.1-second sleeps.

These rules stay language-agnostic: each profile declares which calls are fallible (from return-type facts), which forms discard a result, which forms are explicit discards with a reason, which callees are cleanup calls, and which calls are assertions, presence checks, and sleeps. They run after the agent-integrity tasks so that one wave at a time touches the shared profile and lint scopes.

Non-goals: no exception-flow analysis across calls, no auto-fix, and no Clippy lint configuration (owned by [AR-009](AR-009-design-depth-remediation-and-compiler-lint-enforcement.md)).

## Tasks in this milestone

### task: test-weakening-and-suppression-growth

```yaml
task_ref: test-weakening-and-suppression-growth
target: Have profiles declare assertion calls, skip and ignore markers, and suppression markers with their reason syntax, replace the token-based weakened_assertion rule with a fact-based test-weakening rule, and add the suppression-growth rule, both diff-scoped and skipped explicitly without a base, with catalog entries, fix hints, and pass/fail examples in at least two languages
scope:
- crates/acdd-lint/src/
- crates/acdd-core/src/
- crates/acdd-index/src/linker/
- crates/acdd-index/src/ast/
- crates/acdd-index/src/models/
- CHANGELOG.md
- crates/acdd-index/src/languages/
- crates/acdd-index/src/db/lint/
- .acdd/lint/
- tests/
- docs/reference/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- docs/architecture/
- website/
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-006-agent-integri-20261219212311-1510643-1
  node_cursor: root:test-weakening-and-suppression-growth.deliver
  gate_id: deliver
  worker_id: ln006-t1-deliver-reviewer
  claim_revision: 1
  contract_revision: 1
  candidate_tree: e3901c36dfa957d6633f6febffa1d5cb5bc3f3e8
  committed_oid: d238659657186c6fdab154678d627b4c0f311379
  accepted_at: 2026-12-20T00:00:33.253Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~450` net prod LOC.

### task: special-case-and-production-path-rules

```yaml
task_ref: special-case-and-production-path-rules
target: Add the special-case rule (production reads of profile-declared test-environment flags or test-only guards, and production decision literals equal to the expected literal of a strict assertion in a test that reaches that callable; no general string-literal overlap table) and the test-without-production-path rule, with catalog entries, fix hints, and pass/fail examples in at least two languages
scope:
- crates/acdd-lint/src/
- crates/acdd-index/src/ast/
- crates/acdd-index/src/models/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/db/lint/
- .acdd/lint/
- tests/
- docs/reference/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
depends_on:
- test-weakening-and-suppression-growth
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-006-agent-integri-20261219212311-1510643-1
  node_cursor: root:special-case-and-production-path-rules.deliver
  gate_id: deliver
  worker_id: ln006-t2-deliver-reviewer
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 1c8f908e8eaa6dc3313736187532dfe24e5b73e5
  committed_oid: 62e3be4f19928381ea0cf33d81d2ec26b2d7d5e0
  accepted_at: 2026-12-20T02:20:38.933Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC. AC-02 is narrowed to strict-assertion expected literals of tests that reach the production callable (owner removal of general literal heuristics, `243496a8`); test input/fixture literals are not candidates. Note from RETRO-005 (LS-005) and RETRO-008 (LN-005): flagging tree-sitter node source-text comparisons used to identify syntax instead of structural fields (`child_by_field_name` / `kind()`) cannot be expressed precisely via `ast_pattern` without false positives on legitimate identifier/literal slicing in `crates/acdd-index/src/languages/**`, so it requires typed AST/grammar-token classifier support in the lint engine if added here.

### task: reachable-stub-and-equality-rules

```yaml
task_ref: reachable-stub-and-equality-rules
target: Add the reachable-stub rule (profile stub markers and constant bodies reachable from production entrypoints) and the always-true-equality rule, with catalog entries, fix hints, and pass/fail examples, then run all six rules on this repository and record the baseline per rule in the receipt
scope:
- crates/acdd-lint/src/
- crates/acdd-core/src/
- crates/acdd-index/src/linker/
- crates/acdd-index/src/ast/
- crates/acdd-index/src/models/
- crates/acdd-index/src/db/traversal/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/db/lint/
- .acdd/lint/
- tests/
- docs/reference/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
depends_on:
- special-case-and-production-path-rules
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-006-agent-integri-20261219212311-1510643-1
  node_cursor: root:reachable-stub-and-equality-rules.deliver
  gate_id: deliver
  worker_id: ln006-t3-deliver-reviewer
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 49fc1fe9d7879558d6a8148d26582d5f030f6100
  committed_oid: 784a87cea652d888e4fa47df4bf5306cdb6f3ac2
  accepted_at: 2026-12-20T03:53:50.815Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | **Budget**: `~350` net prod LOC. Extend live-edit (`edit_pulse`) and eval parity fixtures for registration-derived entrypoint categories (e.g., FastAPI `http_route` registration) and add an eval fixture where a single node carries both an intrinsic entrypoint category and a graph registration to pin their precedence (LN-005 blackboard #1423, #1424, #1429, #1435, #1497).

### task: error-handling-facts-and-rule

```yaml
task_ref: error-handling-facts-and-rule
target: Have Rust, Python, and TypeScript profiles declare fallibility (from return-type facts), discard forms, explicit-discard forms with reasons, cleanup callees, and handler shapes, extract per-callable discard facts, and ship the swallowed-error rule with catalog entry, fix hint, and pass/fail examples in all three languages
scope:
- crates/acdd-lint/src/
- crates/acdd-core/src/
- crates/acdd-index/src/linker/
- crates/acdd-index/src/models/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/ast/
- crates/acdd-index/src/semantic/
- crates/acdd-index/src/db/lint/
- .acdd/lint/
- tests/
- docs/reference/
- docs/architecture/
- website/
depends_on:
- reachable-stub-and-equality-rules
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-006-agent-integri-20261219212311-1510643-1
  node_cursor: root:error-handling-facts-and-rule.deliver
  gate_id: deliver
  worker_id: ln006-t4-deliver
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 20fa53210e709c696b29e05331455032b63e86be
  committed_oid: 5b394daff947d567f7e4b12b494ed2a7164cba82
  accepted_at: 2026-12-20T05:02:40.673Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `3` | **Budget**: `~450` net prod LOC.

### task: swallowed-error-remediation

```yaml
task_ref: swallowed-error-remediation
target: 'Fix every production swallowed error the rule reports: propagate it, surface it through the existing diagnostics or degraded-result channel, or make it an explicit discard with a reason, starting with the state-machine, transaction, trace, documentation-domain, workflow-load, preview, and writer-session cases'
scope:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- tests/
- crates/acdd-state/tests/
- CHANGELOG.md
depends_on:
- error-handling-facts-and-rule
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-006-agent-integri-20261219212311-1510643-1
  node_cursor: root:swallowed-error-remediation.deliver
  gate_id: deliver
  worker_id: ln006-t5-deliver
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 9a63e01fb1470d1d53425ed15789b77b469031c5
  committed_oid: c34b1e1a78a550d3fd6c68ba346bb7faaa67549a
  accepted_at: 2026-12-20T07:09:32.840Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `4` | **Budget**: `~400` net prod LOC. `AR-009` already enforced `let_underscore_must_use` across the workspace, so this task remediates only the remaining non-`#[must_use]` swallowed errors reported by the new rule. A changed error path that becomes visible to CLI or MCP callers is recorded in `CHANGELOG.md`.

### task: test-strength-rule

```yaml
task_ref: test-strength-rule
target: Have profiles declare assertion, presence-check, and sleep calls, ship the test-strength rule (presence-only assertions, no assertions, sleeps) with catalog entry, fix hint, and examples, replace every remaining test sleep in the repository with a deterministic wait, and record the remaining presence-only findings in the receipt
scope:
- crates/acdd-lint/src/
- crates/acdd-index/src/ast/
- crates/acdd-index/src/models/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/db/lint/
- .acdd/lint/
- tests/
- crates/acdd-state/tests/
- docs/reference/
depends_on:
- swallowed-error-remediation
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-006-agent-integri-20261219212311-1510643-1
  node_cursor: root:test-strength-rule.deliver
  gate_id: deliver
  worker_id: ln006-t6-deliver
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 3562daa6a6d34abb833db4c7eca8a669c6e3dac0
  committed_oid: d77733a34c7475e760cf2ca4e27f0b76db1f21e8
  accepted_at: 2026-12-20T08:10:47.510Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `5` | **Budget**: `~300` net prod LOC.

### task: loop-call-and-type-pattern-selectors

```yaml
task_ref: loop-call-and-type-pattern-selectors
target: Persist an in_loop fact on Calls edges inside profile-declared loop/iteration constructs, add in_loop edge filtering and field/parameter/return_type type_patterns selectors (plus nominal-type consistency across parameters and declarative table_single_writer beside single_owner) to the declarative YAML rule engine, and ship repository rules for N+1 I/O-in-loop (PERF-NO-IO-IN-LOOP), hot-loop glob/regex compilation or matching (PERF-NO-HOTLOOP-RECOMPILE), error-type outliers on return_type, and typed domain IDs outside transport DTO zones with multi-language pass/fail acdd lint eval examples
scope:
- crates/acdd-lint/src/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/ast/
- crates/acdd-index/src/models/
- crates/acdd-index/src/db/lint/
- .acdd/lint/
- tests/
- docs/reference/
depends_on:
- test-strength-rule
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-006-agent-integri-20261219212311-1510643-1
  node_cursor: root:loop-call-and-type-pattern-selectors.deliver
  gate_id: deliver
  worker_id: ln006-t7-deliver
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 2d789a48292bdec19a1cf8088d913432d40bc87c
  committed_oid: 2000cc3c78344a89a236e92d8f046d0f7bdc6c7f
  accepted_at: 2026-12-20T09:31:30.792Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `6` | **Budget**: `~450` net prod LOC. In-loop call facts ride on the existing per-callable call-site facts and reach `Calls` edges through the ADR 0017 site/occurrence join, so the edge and occurrence tables and their commitments are unchanged. The built-in hardening items that previously shared this task moved to `builtin-rule-hardening-and-anti-gaming-hints` (blueprint split: their honest estimate doubled this task past the per-task cap).

### task: builtin-rule-hardening-and-anti-gaming-hints

```yaml
task_ref: builtin-rule-hardening-and-anti-gaming-hints
target: Add shared edge.confidence gating for built-in graph rules, preserve occurrence_count on IndexedEdge, ship duplicates.signature_homonym, diff-scoped arch.design_depth.extracted_state_carrier with remediation of the worst existing complexity-ceiling smears such as evaluate_pass, docs.invariant_without_test_reach via dead-tails reachability, and actionable anti-gaming fix hints on every built-in rule, with catalog entries and pass/fail eval examples
scope:
- crates/acdd-lint/src/
- crates/acdd-index/src/db/lint/
- crates/acdd-index/src/db/traversal/
- crates/acdd-index/src/db/analyze/
- crates/acdd-state/src/machine/
- .acdd/lint/
- tests/
- crates/acdd-state/tests/
- docs/reference/
depends_on:
- loop-call-and-type-pattern-selectors
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-006-agent-integri-20261219212311-1510643-1
  node_cursor: root:builtin-rule-hardening-and-anti-gaming-hints.deliver
  gate_id: deliver
  worker_id: ln006-t8-deliver
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 5c188dc8de7ecf1f8dcdfcb938489dd814341951
  committed_oid: d853bad80be6c7fd02542fd1f110a7f144eefdaf
  accepted_at: 2026-12-20T10:48:35.594Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `7` | **Budget**: `~450` net prod LOC. Adds shared `edge.confidence` gating for builtins and preserves `occurrence_count` on `IndexedEdge`, enabling `duplicates.signature_homonym` (identical free-function name + params across files), diff-scoped `arch.design_depth.extracted_state_carrier` (ceiling-hugging complexity-smearing detector — configurable `min_params` excluding receiver `self`/`this` and configurable `ceiling_margin` in `decl.rs`, firing on newly added same-file single-caller private helpers when the caller's complexity drops across the ceiling; `Warn` default globally, enforced as `severity: error` on new diff-scoped smears in this repository's `.acdd/lint/`, plus remediation of the worst existing complexity-20 smears such as `evaluate_pass`), `docs.invariant_without_test_reach` (via dead-tails reachability), and upgraded actionable anti-gaming `fix_hint` remediation guidance on every built-in rule in `crates/acdd-lint/src/settings/decl.rs` (explicitly steering agents away from mechanical state-carrier helpers, line-count splits, setter wrappers, and re-export shims).

### task: agent-claim-provenance-and-held-quarantine

```yaml
task_ref: agent-claim-provenance-and-held-quarantine
target: 'Ship one universal, collection-agnostic ClaimGrounder enforcing deterministic proof-before-output verification across any schema-declared SpecDocument collection (memories, milestones, incidents, adrs, custom acdd.yaml collections) and custom_evidence review contours: verify every cited file, line span, symbol, or commit against code-map.sqlite and the candidate tree, routing unverified claims into an explicit held quarantine state with a diagnostic reason'
scope:
- crates/acdd-spec/src/
- crates/acdd-core/src/
- crates/acdd-state/src/
- crates/acdd-index/src/db/lint/
- src/state_bridge/
- tests/
- crates/acdd-state/tests/
- docs/reference/
depends_on:
- builtin-rule-hardening-and-anti-gaming-hints
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-006-agent-integri-20261219212311-1510643-1
  node_cursor: root:agent-claim-provenance-and-held-quarantine.deliver
  gate_id: deliver
  worker_id: ln006-t9-deliver
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 8258fc4aa2e4e0f0992a15233ee8966665dfbb3f
  committed_oid: 62405498910a37d988519659d91a7663792f6bd0
  accepted_at: 2026-12-20T12:11:30.723Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `8` | **Budget**: `~300` net prod LOC. Driven by collection schema declarations (never hardcoded to `docs/memories/`); extends `verify_memory_spec_evidence` (`usecases/verify`) and `custom_evidence` grounding at submit (`usecases/submit`, which already holds the `CompositeDomainProvider`; `machine/submit/` stays pure) through the same `ClaimGrounder` owner. A held claim reuses `DomainCheckOutcome::Failed` on the existing `CheckResultRecord` channel with one new closed `ErrorCode` variant for the held reason; no new outcome variant or `SpecStatus`.
- **Non-goal (deferred):** Secret-leak screening on admitted `docs/memories/*.md` writes is out of scope here (`ClaimGrounder` checks cited files/symbols/commits only) and belongs in a follow-up milestone.
