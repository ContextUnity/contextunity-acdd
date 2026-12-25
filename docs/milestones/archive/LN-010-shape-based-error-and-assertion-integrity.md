---
id: LN-010-shape-based-error-and-assertion-integrity
title: Shape-based callback error handlers and assertion callee patterns
spec: contract
status: completed
depends_on:
- LN-008-clean-linter-architecture-and-engine-hardening
- LS-017-import-specifier-identity-and-runtime-phase
guidance:
  hitl: pro
owners:
- crates/acdd-index/src/languages/types/integrity_facts.rs
- crates/acdd-index/src/ast/visitor/error_handling.rs
- crates/acdd-index/src/ast/visitor/integrity_facts.rs
- crates/acdd-index/src/languages/programming/typescript/grammar.rs
- crates/acdd-index/src/languages/programming/python/syntax_operations/grammar.rs
- crates/acdd-index/src/db/lint/hygiene/test_strength.rs
- crates/acdd-index/src/db/lint/hygiene/integrity_rules.rs
- crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs
- crates/acdd-index/src/db/lint/catalog/error_handling_examples.rs
- crates/acdd-index/src/db/lint/catalog/test_strength_examples.rs
- tests/core/arch_lint/primitives_and_hygiene.rs
- docs/reference/languages.md
- ROADMAP.md
- docs/milestones/LN-010-shape-based-error-and-assertion-integrity.md
invariants:
- 'INV-ERROR-CALLBACK-DECLARATIVE: Callback-based error handlers (`ErrorCallback { method, argument_index }`), expression no-ops, bare-return / `void` no-op forms, and constrained logging receivers are declared in `ErrorHandlingSpec` with zero language names in generic `error_handling.rs`, reusing `ErrorHandlerSite` and existing `// allow-discard:` / `// ignore-error:` directives anchored at the callback call line.'
- 'INV-ASSERTION-SHAPE-NO-PROD-BYPASS: Prefix-based assertion patterns in `TestFactSpec` (`assert*` / `_assert*`) emit candidate assertion facts (`callee`, `line`) and grant assertion credit ONLY when the callee is external or unresolved (never for a workspace production callable, and never bypassing transitive body verification for resolved local test helpers in `test_strength.rs`).'
acceptance_criteria:
- 'AC-1: GIVEN TS/JS fixtures with `.catch(function () {})`, `.catch(() => { return; })`, `.catch(() => undefined)`, `.catch(() => void 0)`, `.catch((err) => { console.error(err); })`, `.catch(console.error)`, `.then(onOk, () => {})`, and `catch (e) { ; }`, WHEN `syntax.swallowed_error` runs, THEN all 8 are reported with finding lines anchored at `.catch`/`.then`/`catch`; GIVEN `.catch((err) => { cache = null; throw err; })`, `.catch((err) => { console.error(err); failCallback(); })`, `.catch(() => fallbackValue)`, `.catch(() => [])`, `.catch((err) => subscriber.error(err))`, `.then(onOk)`, `.then(onOk, undefined)`, `.catch(customHandler)`, and `// allow-discard: best-effort prefetch` above `.catch(() => {})`, THEN all 9 give 0 findings. Proof: `acdd lint eval` examples and `tests/core/arch_lint/primitives_and_hygiene.rs` test.'
- 'AC-2: GIVEN Python tests asserting via external `unittest.mock` (`mock.assert_called_once_with(...)`, `mock.assert_called_with(make_order())` where an argument is a resolved local call on the same line, `assert_not_called()`, `assert_has_calls(...)`) or Django/unittest `assert*` methods, AND TS/JS tests using `expect(x).<matcher>(...)` or `expect(x).not.<matcher>(...)` (including custom/library matchers like `toBeVisible`), WHEN `syntax.test_strength` runs, THEN each gives 0 findings; GIVEN a test that calls a production function named `assert_valid()` with no real assertion, OR a test calling an empty local helper `def _assert_ok(): pass`, OR a test with no assertion at all, THEN `syntax.test_strength` still reports it; GIVEN `syntax.weakened_assertion` on a baseline revision (AST-only, no resolved edges), THEN baseline and head compute assertion counts consistently without false regressions; GIVEN `syntax.special_case`, THEN existing strict vs presence assertion classification stays intact. Proof: `acdd lint eval` and `tests/core/arch_lint/primitives_and_hygiene.rs` tests.'
- 'AC-3: GIVEN updated `docs/reference/languages.md`, WHEN `acdd docs check`, `acdd validate`, `acdd lint --categories all`, and `acdd lint eval` run, THEN all pass. Proof: documentation and lint gates.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-25T11:27:06.971Z
  target_base: dev
  target_base_commit: 5c0d7e7530f3acf5b38db224d2cf0ef4aa9431df
  task_receipts:
    assertion-callee-patterns:
      run_id: LN-010-shape-based-e-20261225082329-2349943-1
      node_cursor: root:assertion-callee-patterns.deliver
      gate_id: deliver
      worker_id: ln010-t2-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: ed5d19578c742beef21c4d0246be6b4658a8d3e9
      committed_oid: e5d43f6997f6213da8c8d364adce6406b0aee25e
      accepted_at: 2026-12-25T10:10:12.861Z
      need_proofs:
        assertion-callee-patterns.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/ast/visitor/error_handling.rs'' relates to ''crates/acdd-index/src/ast/visitor/integrity_facts.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax/cognitive.rs'' relates to ''crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/arch_lint/complexity_and_rules.rs'' relates to ''tests/core/arch_lint/primitives_and_hygiene.rs'' (9 shared commits/callees)'
            execution_digest_salt: index_generation=70d7c6d8431abbde0e52693c5ff2d19f2ca16f17d527dc08f55501e2da6cf3eb;live_files_digest=5a5202553de08adb6247bdd47dcbbb829068d80961e535142a6066a196e4c703
      rollup:
        verified_invariants:
          applicable:
          - 'INV-ASSERTION-SHAPE-NO-PROD-BYPASS: A prefix-matched `assert*` candidate grants credit only when the callee is external or unresolved (zero resolved workspace target), preserving transitive helper verification and rejecting production `assert_valid()` and empty local `_assert_ok(): pass`.'
          verified: []
        review_summary: 'feat(lint): add shape-based assertion callee patterns with external-only gating'
    callback-error-handlers:
      run_id: LN-010-shape-based-e-20261225082329-2349943-1
      node_cursor: root:callback-error-handlers.deliver
      gate_id: deliver
      worker_id: ln010-t1-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 56ca17b199375500ed4c6cefcedea07f6f1ec51d
      committed_oid: a8b6f8965fc697359179f1b552328841efcec320
      accepted_at: 2026-12-25T09:21:23.250Z
      need_proofs:
        callback-error-handlers.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/ast/visitor/integrity_facts.rs'' relates to ''crates/acdd-index/src/ast/visitor/error_handling.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/fact_persistence.rs'' relates to ''tests/core/arch_lint/primitives_and_hygiene.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/ast/fingerprints.rs'' relates to ''crates/acdd-index/src/ast/visitor/error_handling.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=e8f350cd5f9bc50a3e6026ddf51d451fa677362ca05bb0dba5f94a7ae0397fa8;live_files_digest=10ce27b9ff819f38ae45e578374a8d21c5e1a090f557507dd28ff66445d9a64a
      rollup:
        verified_invariants:
          applicable:
          - 'INV-ERROR-CALLBACK-DECLARATIVE: Generic `error_handling.rs` reads `ErrorHandlingSpec::callback_handlers` with zero language-specific branches, separating block bodies from expression bodies and constraining log-only receivers.'
          verified: []
        review_summary: 'feat(lint): detect swallowed Promise callback error handlers declaratively'
  rollup:
    verified_invariants:
      applicable:
      - 'INV-ERROR-CALLBACK-DECLARATIVE: Generic `error_handling.rs` reads `ErrorHandlingSpec::callback_handlers` with zero language-specific branches, separating block bodies from expression bodies and constraining log-only receivers.'
      - 'INV-ASSERTION-SHAPE-NO-PROD-BYPASS: A prefix-matched `assert*` candidate grants credit only when the callee is external or unresolved (zero resolved workspace target), preserving transitive helper verification and rejecting production `assert_valid()` and empty local `_assert_ok(): pass`.'
      verified: []
    decisions:
    - |-
      LN-010 Architectural Blueprint Decision:
      1. Scope & Layering: Confined to crates/acdd-index (Layer 2 grammar specs, AST visitor, DB lint hygiene/catalog), tests/core/arch_lint/primitives_and_hygiene.rs, and docs/reference/languages.md. Zero ADR edits, zero crate-DAG changes, zero SQLite schema version bump (TEST_FACTS and ERROR_HANDLING_FACTS are already stripped from linker resolution_digest).
      2. Wave 0 (callback-error-handlers, max_net_loc: 320): Extend ErrorHandlingSpec (ErrorCallback, bare_return_kinds, void_unary_operators, noop_identifiers, log_receivers; all 3 existing profiles use ..ErrorHandlingSpec::NONE) and JS_TS_ERROR_HANDLING (adding closure_kinds, noop_statements: empty_statement, callback_handlers, bare_return_kinds, void_unary_operators, noop_identifiers, log_receivers). Generic ast/visitor/error_handling.rs classifies callback arguments with zero language-specific branches (block via KindFlag::SignatureBody with bare return as noop vs value-returning return as propagate; expression body checking noop_identifiers/void/log-only while preserving fallback values; direct callee reference constrained by log_receivers + log_callees; anchored at .catch/.then property line so chained allow-discard comments bind accurately). db/lint/hygiene/error_handling.rs already consumes ErrorHandlingFacts.handlers unchanged.
      3. Wave 1 (assertion-callee-patterns, depends_on callback-error-handlers, max_net_loc: 340): Extend TestFactSpec (assertion_callee_prefixes, fluent_assertion_roots; all 6 existing profiles use ..TestFactSpec::NONE), populate PYTHON_TEST_FACTS and JS_TS_TEST_FACTS, and extend TestFacts with bounded AssertionCandidate { callee, line } (included in is_empty and deterministic absorb, excluded from credit and AST-only weakened_assertion diff). Fluent root matching runs after strict_assertions/presence_assertions/assertions (preserving syntax.special_case and strict/presence semantics) and requires depth >= 1 member access over a fluent root call (bare expect(x) gives 0 credit). db/lint/hygiene/test_strength.rs reuses LintIndexData::ensure_call_occurrences (one batched edge_occurrences load for Calls/PossibleCalls) and verifies candidates per owning node (owner_hash, line, dst.name) before/during transitive helper credit, decomposing collect_test_strength_violations (currently at CC=20 ceiling) into domain phases. db/lint/hygiene/integrity_rules.rs keeps syntax.weakened_assertion symmetric across AST-only baseline and head (excluding unverified prefix candidates on both sides including removed-test checks).
      4. Quantified Ceilings & Scope Notes:
      - tests/core/arch_lint/primitives_and_hygiene.rs is at 1368/1500 lines (syntax.test_file_lines_exceeded error ceiling 1500): Task 1 <= 55 lines, Task 2 <= 65 lines via compact table-driven matrices.
      - max_net_loc re-estimated honestly (320 / 340) to include db/lint/catalog/*_examples.rs (production LOC under crates/acdd-index/src/) and rustfmt --edition 2021 expansion on include!-ed language modules.
      - db/lint/catalog/diff_integrity_examples.rs is outside spec Owners:; weakened_assertion baseline symmetry regression lives in tests/core/arch_lint/primitives_and_hygiene.rs (in scope).
      - Secondary docs outside task Owners: (docs/architecture/indexing.md, docs/reference/mcp-tools.md, docs/reference/cli.md, website/pages/*.md.in) are deferred to the pre-handoff documentation scan.
    - |-
      LN-010 Blueprint Revision (remediating #3206, acknowledging #3207):
      1. Remediates finding #3206: `crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs` is now admitted in spec `owners:` and `assertion-callee-patterns.scope:` (contract_revision: 2). Update `by_facts` (lines 155-170) to project line-independent `TestFacts` (stripping `AssertionCandidate.line` and `sleep_lines` coordinates, mirroring how `by_facts` already strips `Suppression.line` to `(marker, reason)`), so renamed and line-shifted tests carrying mock/prefix candidates retain move credit in `syntax.weakened_assertion`.
      2. Add an edge case and compact persisted regression row in `tests/core/arch_lint/primitives_and_hygiene.rs`: a renamed and line-shifted Python test mixing a direct assertion with `mock.assert_called_once_with(...)` produces `0` `syntax.weakened_assertion` findings (while keeping `primitives_and_hygiene.rs` strictly `< 1500` lines).
      3. Update `assertion-callee-patterns.max_net_loc` from `340` to `350` to cover the `revision_scopes.rs` `by_facts` change. All other Task 1 and Task 2 seams from #3205 remain unchanged.
      4. Deferred note #3207 (aliased production imports such as `from app.prod import assert_valid as assert_ok`): acknowledged as a known static boundary under the spec's `(owner, line, callee)` matching contract; no uncontracted scope added during blueprint repair.
    deferred_findings:
    - 'Non-blocking, for the task 2 builder/architect: matching resolved calls by dst.name misses import aliases. Probe: "from app.prod import assert_valid as assert_ok; assert_ok(1)" yields a resolved calls edge to dst.name=assert_valid on that line, while the candidate callee is assert_ok, so (owner, line, dst.name) grants credit despite a resolved workspace target. The spec prescribes callee matching, so this is not a rejection reason; consider it against INV-ASSERTION-SHAPE-NO-PROD-BYPASS.'
    - 'Non-blocking: (1) closure_ignores_error (error_handling.rs:254) has the same pre-existing args.named_child(0) comment shift for the Rust closure-discard path; it predates this task. (2) The "value" fallback in member_receiver and the "field" anchor fallback are unreachable for current profiles, because only JS/TS declares log_receivers and callback_handlers.'
    - |-
      Non-blocking, LN-010 task 1:
      1. Existing catch_clause detection narrowed: `catch (e) { log(e); }` (bare call, no receiver) was reported by the installed baseline and now gives 0 findings, because callee_is_log_only requires a member receiver when log_receivers is non-empty. `winston.error(e)` is also no longer reported, which follows from the closed receiver list. The contract does not state what a receiver-less log call should do, so this is an owner/architect choice, not a rejection reason.
      2. `.catch(() => { return undefined; })` gives 0 findings; the contract covers only operand-less returns.
      3. Slice edge cases correct in my probes but without a fixture: parenthesized `(undefined)`/`(void 0)`, `{ return fallback; }`, `.then(onOk, null)`, and callback rethrow.
    - 'Non-blocking residual of the comment-shift class: stmt_is_log_only (error_handling.rs:540) still unwraps wrapper expressions with named_child(0). Probe: p.catch((e) => (/* c */ console.error(e))) gives 0 findings; without the comment it is reported. False negative only, on a rare form; the unwrap line predates this task. #3210/#3213 named the argument selection and is_noop_expr, and both are fixed. Suggested follow-up: use nth_non_comment_child(node, 0, syntax) there. By code reading only (not probed), call_expr_callee (:320) and classify_catch_all_arm (:418) have the same pre-existing unwrap on the Rust discard path.'
    - |-
      Non-blocking, LN-010 task 2 (candidate ed5d1957, probed with target/debug/acdd in a scratch workspace):
      1. Linker gap, not a line-key bug: a Python member call split across lines, for example (prod\n .assert_valid(1)) or (s\n .assert_ready()), gets no calls/possible_calls occurrence at all. The candidate is therefore "unresolved" and is credited, although the target is a workspace callable. The single-line forms are reported correctly. The owner is Python call resolution in the linker, not test_strength.rs.
      2. #3207 confirmed: "from app.prod import assert_valid as assert_ok; assert_ok(1)" is credited, for module-level and function-local imports. This is the boundary accepted in #3208.
      3. expect.soft(x).toBeVisible() is reported as "no assertions": the fluent root name is "soft", not "expect". AC-2 names only expect(...). A follow-up can extend the declarative roots.
    - |-
      Non-blocking, LN-010 task 2:
      1. MAX_CANDIDATES = 32 is applied before edge gating (ast/visitor/integrity_facts.rs add_candidate). Probe: a Python test with 33 resolved production assert_valid() calls followed by mock.assert_called_once_with(1) is reported as "no assertions", because the mock candidate is dropped. False positive only, on a rare shape; the cap is contracted.
      2. Playwright expect.soft(x).toBeVisible() earns no credit (probed): the chain root resolves to "soft", which is not in fluent_assertion_roots. expect.poll(...) should behave the same by code reading (not probed). The contract covers only expect(...).<matcher>. Follow-up candidate: declare these roots in JS_TS_TEST_FACTS.
      3. Multi-line production calls that the linker leaves unresolved (prod\n.assert_valid(1), Checker()\n.step()\n.assert_state()) are credited, as the external-or-unresolved contract states. The gap is in Python receiver resolution, not in this gate.
      4. tests/core/arch_lint/primitives_and_hygiene.rs is now 1495 lines against the 1500 error ceiling (77 lines added; the slice asked for <= 65). The next addition needs a split along a domain seam.
    review_summary: 'chore(LN-010): handoff shape-based callback error handlers and assertion callee patterns'
  metrics_summary:
    decisions_count: 2
    deferred_findings_count: 6
    failed_traces: 3
    passed_traces: 6
    task_receipts_count: 2
    tasks_cancelled: 0
    tasks_completed: 2
    tasks_total: 2
    total_claims: 18
    total_review_cycles: 2
    total_traces: 9
---

# LN-010: Shape-based callback error handlers and assertion callee patterns

Two integrity rules currently rely on closed lists of node kinds or method names instead of syntactic shapes, missing real bugs and creating whack-a-mole maintenance:

1. **Silent Promise rejection callbacks missed by `syntax.swallowed_error`**: `JS_TS_ERROR_HANDLING` (`typescript/grammar.rs`) lists only `handler_kinds: &["catch_clause"]` (and empty `noop_statements`). In `grid-view-spec`, real swallowed errors `.catch(function () {})`, `.catch(() => undefined)`, and log-only `.catch((err) => { console.error(...); })` passed `syntax.swallowed_error` silently.
2. **Closed assertion name lists in `TestFactSpec`**: `PYTHON_TEST_FACTS` and `JS_TS_TEST_FACTS` enumerate assertion method names one by one. Every testing library extension (`unittest.mock`'s `assert_called_once_with` in `traverse-pim`, Playwright's `toBeVisible`, Django's `assertContains`) causes false `syntax.test_strength` findings until manually added to a static array.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0011](../../adr/0011-language-linkers-and-framework-manifests.md) | Error-handler shapes and assertion callee shapes belong in `ErrorHandlingSpec` and `TestFactSpec`, never hardcoded in generic evaluators. |
| [LS-017](LS-017-import-specifier-identity-and-runtime-phase.md) | Runs before `LN-010` so `tests/core/arch_lint/primitives_and_hygiene.rs` and `docs/reference/languages.md` have linear edits. |
| [LS-016](../LS-016-value-position-references-and-unified-liveness.md) | Runs after `LN-010` so grammar and `hygiene/` edits never collide. |

This milestone changes no ADR text and requires no SQLite schema version bump.

## Design decision

1. **Declarative `ErrorCallback` with explicit block vs expression classification**:
   - Add `callback_handlers: &'static [ErrorCallback]` (`{ method, argument_index }`), `noop_identifiers` (`undefined`), `void_unary_operators` (`void`), `bare_return_kinds` (`return_statement` with zero value child — distinct from `return expr` in `propagate_statements`), `log_receivers` (`console`, `logger`, `log`), and `empty_statement` in `JS_TS_ERROR_HANDLING.noop_statements`.
   - Split callback argument handling into two explicit branches in `ast/visitor/error_handling.rs`:
     - **Block body** (`() => { ... }`, `function () { ... }`): route to `classify_handler_body`, treating bare `return;` (no value child) as a no-op statement rather than a value-propagating return.
     - **Expression body** (`() => expr`): check against `noop_identifiers` (`undefined`), unary `void` (`void 0`), or log-only call expression; any other expression (`() => fallbackValue`, `() => []`, `() => null`) returns a real fallback value and is NEVER classified as `EmptyHandler`.
     - **Direct callee reference** (`.catch(console.error)`): classify as `LogOnlyHandler` only when receiver matches `log_receivers` + `log_callees`; `.catch(err => subscriber.error(err))` and `.catch(customHandler)` are NOT flagged.
     - Anchor finding line and `// allow-discard:` / `// ignore-error:` directive lookup at the `.catch`/`.then` property/call line, not the start of an upstream chained expression.
2. **Candidate assertion facts + external/unresolved-only prefix gate**:
   - Extend `TestFacts` (`ast/visitor/integrity_facts.rs`) with a compact candidate list (`AssertionCandidate { callee, line }`) and deterministic merge rule alongside existing counters, plus fluent chain-root matching (`expect(...).<matcher>` / `expect(...).not.<matcher>`).
   - In `db/lint/hygiene/test_strength.rs`, prefix-matched `assert*` / `_assert*` candidates grant assertion credit ONLY when the call matching `(owner, line, callee)` has NO resolved workspace edge (i.e. external or unresolved callee such as `unittest.mock` or Django `TestCase.assertContains`, matching by `callee` as well as `(owner, line)` so a nested local call on the same line like `mock.assert_called_with(make_order())` does not suppress the mock assertion). Resolved calls to workspace production callables (`assert_valid()`) get 0 credit; resolved calls to workspace test helpers (`_assert_summary()`) continue through the existing transitive body-credit path in `test_strength.rs` (so an empty `def _assert_ok(): pass` gets 0 credit while a real helper containing an assertion passes).
   - For `syntax.weakened_assertion` (`db/lint/hygiene/integrity_rules.rs`), which parses baseline source via AST without resolved edges: evaluate both baseline and head consistently on the same AST-verifiable assertion set (direct assertions + fluent `expect(...).<matcher>` chains; exclude unverified prefix candidates on both sides during baseline diff so baseline-vs-head comparison cannot spuriously fire or silently weaken).

Rejected alternatives:

- Route arrow expression bodies directly into `classify_handler_body`: causes false `EmptyHandler` findings on `() => fallbackValue` and `() => []`.
- Represent `return;` and `void 0` purely as node kinds in `noop_statements`: collides with `return expr` in `propagate_statements` and `unary_expression` for `!x`/`-1`.
- Grant `assert*` prefix credit unconditionally at AST time: lets production `assert_valid()` and empty local `_assert_ok(): pass` bypass `syntax.test_strength`.

## Non-goals

- Web HTTP client status-code semantics (e.g. checking `res.ok` on `fetch()` responses).
- Changing `strict_assertions` semantics for `syntax.special_case`.

## Tasks in this milestone

Task 2 depends on Task 1 because both extend `integrity_facts.rs` and `typescript/grammar.rs`.

### task: callback-error-handlers

```yaml
task_ref: callback-error-handlers
target: Add declarative ErrorCallback, bare-return, void-unary, noop-identifier, and log-receiver fields to ErrorHandlingSpec, populate JS_TS_ERROR_HANDLING (including empty_statement), and classify block, expression, and direct-callee callback arguments in ast/visitor/error_handling.rs
scope:
- crates/acdd-index/src/languages/types/integrity_facts.rs
- crates/acdd-index/src/ast/visitor/error_handling.rs
- crates/acdd-index/src/languages/programming/typescript/grammar.rs
- crates/acdd-index/src/db/lint/catalog/error_handling_examples.rs
- tests/core/arch_lint/primitives_and_hygiene.rs
- docs/reference/languages.md
tags:
- default
invariants:
- 'INV-ERROR-CALLBACK-DECLARATIVE: Generic `error_handling.rs` reads `ErrorHandlingSpec::callback_handlers` with zero language-specific branches, separating block bodies from expression bodies and constraining log-only receivers.'
acceptance_criteria:
- 'AC-1: GIVEN `.catch(function () {})`, `.catch(() => { return; })`, `.catch(() => undefined)`, `.catch(() => void 0)`, `.catch((err) => { console.error(err); })`, `.catch(console.error)`, `.then(onOk, () => {})`, and `catch (e) { ; }`, THEN all 8 are reported by `syntax.swallowed_error` anchored at `.catch`/`.then`/`catch`; GIVEN recovery/rethrow/fallback (`() => fallbackValue`, `() => []`), `.catch((err) => subscriber.error(err))`, `.then(onOk)`, `.then(onOk, undefined)`, `.catch(customHandler)`, and reasoned `// allow-discard:` above `.catch(() => {})`, THEN all 9 give 0 findings.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: error-callback-spec-and-visitor
  title: Add ErrorCallback, bare-return, void-unary, noop-identifier, and log-receiver fields to ErrorHandlingSpec, populate JS_TS_ERROR_HANDLING, and classify block/expression/callee callback arguments in error_handling.rs
  status: completed
  evidence: Added ErrorCallback, bare_return_kinds, void_unary_operators, noop_identifiers, log_receivers to ErrorHandlingSpec; populated JS_TS_ERROR_HANDLING (with empty_statement); implemented generic block/expression/callee callback classification in ast/visitor/error_handling.rs (max CC=11). Verified via acdd-index unit tests and tests/core swallowed_error_callback_anchor_and_suppression_matrix.
- subtask_ref: error-callback-eval-and-docs
  title: Add fail/pass eval fixtures, arch_lint tests, and document callback error handlers in docs/reference/languages.md
  status: completed
  evidence: Added TS/JS fail and pass eval fixtures in error_handling_examples.rs, compact table-driven persisted test in primitives_and_hygiene.rs (+52 lines, 1420/1500), and documented callback error handlers in docs/reference/languages.md. Verified via declared_builtin_examples_run_through_one_registry_for_every_rule_and_family_matrix and acdd docs check.
receipt:
  run_id: LN-010-shape-based-e-20261225082329-2349943-1
  node_cursor: root:callback-error-handlers.deliver
  gate_id: deliver
  worker_id: ln010-t1-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 56ca17b199375500ed4c6cefcedea07f6f1ec51d
  committed_oid: a8b6f8965fc697359179f1b552328841efcec320
  accepted_at: 2026-12-25T09:21:23.250Z
  need_proofs:
    callback-error-handlers.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/ast/visitor/integrity_facts.rs'' relates to ''crates/acdd-index/src/ast/visitor/error_handling.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/fact_persistence.rs'' relates to ''tests/core/arch_lint/primitives_and_hygiene.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/ast/fingerprints.rs'' relates to ''crates/acdd-index/src/ast/visitor/error_handling.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=e8f350cd5f9bc50a3e6026ddf51d451fa677362ca05bb0dba5f94a7ae0397fa8;live_files_digest=10ce27b9ff819f38ae45e578374a8d21c5e1a090f557507dd28ff66445d9a64a
  rollup:
    verified_invariants:
      applicable:
      - 'INV-ERROR-CALLBACK-DECLARATIVE: Generic `error_handling.rs` reads `ErrorHandlingSpec::callback_handlers` with zero language-specific branches, separating block bodies from expression bodies and constraining log-only receivers.'
      verified: []
    review_summary: 'feat(lint): detect swallowed Promise callback error handlers declaratively'
```

- **Wave**: `0` | **Budget**: `~110` net production LOC.
- **Edge cases**: `.catch(() => null)` / `.catch(() => [])` / `.catch(() => fallbackValue)` returns a real fallback value -> NOT flagged; `.catch(() => { return; })` (bare return with no value) -> flagged as `EmptyHandler`, while `.catch(() => { return fallback; })` -> NOT flagged; `.catch(() => void 0)` -> flagged; `.catch(console.error)` -> `LogOnlyHandler`; `.catch(err => subscriber.error(err))` -> NOT flagged (non-log receiver); `.then(onOk, undefined)` -> NOT flagged (no rejection handler function); `// allow-discard: <reason>` on the `.catch` line or standalone line above -> suppressed; chained `a().then(...).catch(() => {})` -> finding line points to `.catch`.
- **Mutation to catch**: routing expression bodies through block `classify_handler_body`; flagging `.catch(() => fallbackValue)` or `.catch(err => subscriber.error(err))`; treating `return;` as propagation; hardcoding `"catch"` in `error_handling.rs`.

### task: assertion-callee-patterns

```yaml
task_ref: assertion-callee-patterns
target: Add shape-based assertion callee patterns (external/unresolved assert* prefixes via AssertionCandidate facts and fluent expect(...).<matcher> chains) to TestFactSpec, test_strength.rs, and integrity_rules.rs with baseline weakened_assertion parity
scope:
- crates/acdd-index/src/languages/types/integrity_facts.rs
- crates/acdd-index/src/ast/visitor/integrity_facts.rs
- crates/acdd-index/src/languages/programming/python/syntax_operations/grammar.rs
- crates/acdd-index/src/languages/programming/typescript/grammar.rs
- crates/acdd-index/src/db/lint/hygiene/test_strength.rs
- crates/acdd-index/src/db/lint/hygiene/integrity_rules.rs
- crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs
- crates/acdd-index/src/db/lint/catalog/test_strength_examples.rs
- tests/core/arch_lint/primitives_and_hygiene.rs
- docs/reference/languages.md
depends_on:
- callback-error-handlers
tags:
- default
invariants:
- 'INV-ASSERTION-SHAPE-NO-PROD-BYPASS: A prefix-matched `assert*` candidate grants credit only when the callee is external or unresolved (zero resolved workspace target), preserving transitive helper verification and rejecting production `assert_valid()` and empty local `_assert_ok(): pass`.'
acceptance_criteria:
- 'AC-2: GIVEN Python `unittest.mock` (`assert_called_once_with`, `mock.assert_called_with(make_order())` with a resolved local call on the same line, `assert_not_called`, `assert_has_calls`) and Django `assert*`, plus TS `expect(x).toBeVisible()` / `expect(x).not.toBeVisible()`, THEN `syntax.test_strength` gives 0 findings; GIVEN a test calling a production `assert_valid()` with no real assertion, OR an empty local `def _assert_ok(): pass`, OR a test with no assertion, THEN `syntax.test_strength` reports it; GIVEN `syntax.weakened_assertion` baseline diff, THEN baseline and head stay consistent; `syntax.special_case` stays unchanged.'
- 'AC-3: GIVEN updated `docs/reference/languages.md`, WHEN `acdd docs check` and `acdd lint eval` run, THEN all pass.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: assertion-shape-spec-and-candidates
  title: Add assertion callee prefix and fluent root patterns to TestFactSpec and extract/merge AssertionCandidate(callee, line) facts in integrity_facts.rs
  status: completed
  evidence: Added assertion_callee_prefixes and fluent_assertion_roots to TestFactSpec, populated PYTHON_TEST_FACTS and JS_TS_TEST_FACTS, and extracted/merged bounded AssertionCandidate facts and fluent chains in ast/visitor/integrity_facts.rs
- subtask_ref: external-only-gate-and-weakened-parity
  title: Gate prefix candidates to external/unresolved callees in test_strength.rs and keep syntax.weakened_assertion baseline diff symmetric in integrity_rules.rs
  status: completed
  evidence: Gated prefix candidates per owner hash via ensure_call_occurrences in test_strength.rs, decomposed collect_test_strength_violations, used has_ast_facts in integrity_rules.rs, and stripped candidate/sleep line numbers in revision_scopes.rs::by_facts
- subtask_ref: assertion-shape-tests-and-docs
  title: Add fail/pass eval examples (including production assert_valid(), empty local _assert_ok(), and weakened_assertion baseline fixture) and document in docs/reference/languages.md
  status: completed
  evidence: Added fail/pass eval fixtures in test_strength_examples.rs, persisted+baseline-diff matrix test in primitives_and_hygiene.rs (1495/1500 lines), and documented in docs/reference/languages.md; cargo test and acdd docs check passed
receipt:
  run_id: LN-010-shape-based-e-20261225082329-2349943-1
  node_cursor: root:assertion-callee-patterns.deliver
  gate_id: deliver
  worker_id: ln010-t2-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: ed5d19578c742beef21c4d0246be6b4658a8d3e9
  committed_oid: e5d43f6997f6213da8c8d364adce6406b0aee25e
  accepted_at: 2026-12-25T10:10:12.861Z
  need_proofs:
    assertion-callee-patterns.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/ast/visitor/error_handling.rs'' relates to ''crates/acdd-index/src/ast/visitor/integrity_facts.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax/cognitive.rs'' relates to ''crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/arch_lint/complexity_and_rules.rs'' relates to ''tests/core/arch_lint/primitives_and_hygiene.rs'' (9 shared commits/callees)'
        execution_digest_salt: index_generation=70d7c6d8431abbde0e52693c5ff2d19f2ca16f17d527dc08f55501e2da6cf3eb;live_files_digest=5a5202553de08adb6247bdd47dcbbb829068d80961e535142a6066a196e4c703
  rollup:
    verified_invariants:
      applicable:
      - 'INV-ASSERTION-SHAPE-NO-PROD-BYPASS: A prefix-matched `assert*` candidate grants credit only when the callee is external or unresolved (zero resolved workspace target), preserving transitive helper verification and rejecting production `assert_valid()` and empty local `_assert_ok(): pass`.'
      verified: []
    review_summary: 'feat(lint): add shape-based assertion callee patterns with external-only gating'
```

- **Wave**: `1` | **Budget**: `~120` net production LOC.
- **Edge cases**: `assert_valid()` defined in production and called in a test -> resolved local edge matching `(owner, line, callee)` -> NOT counted; `mock.assert_called_with(make_order())` where `make_order` is a resolved local call on the same line -> `callee` differs from `make_order` -> counted as an assertion; empty `def _assert_ok(): pass` in test file -> resolved local edge -> enters existing transitive helper check -> 0 assertions -> NOT counted; real `def _assert_summary(x): assert x.ok` in test file -> existing transitive helper credit -> counted; `mock.assert_called_once_with(...)` (external/unresolved) -> counted; `expect(page.locator("x")).toBeVisible()` and `expect(x).not.toHaveText("a")` -> counted; `syntax.weakened_assertion` comparing AST-only baseline against head -> symmetric on both sides; `strict_assertions` for `syntax.special_case` untouched.
- **Mutation to catch**: accepting production `assert_valid()` or empty local `_assert_ok(): pass`; breaking `syntax.weakened_assertion` when head filters candidates against resolved edges while baseline cannot; dropping `strict_assertions` distinction.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, plus `cargo test --workspace --all-targets`.

## Risks

| Risk | Control |
|---|---|
| `assert*` prefix matches a production helper or empty local test stub. | `INV-ASSERTION-SHAPE-NO-PROD-BYPASS`: grant prefix credit only when no resolved workspace edge matches `(owner, line, callee)`; covered by fail fixtures for `assert_valid()` and empty `_assert_ok()` plus pass fixture `mock.assert_called_with(make_order())`. |
| `syntax.weakened_assertion` diverges between AST-only baseline and index-backed head. | Evaluate baseline diff on the symmetric AST-verifiable assertion set and add a baseline regression fixture in `primitives_and_hygiene.rs`. |
| `ErrorCallback` flags legitimate `.catch(() => defaultValue)` or `.catch(err => subscriber.error(err))`. | Separate expression-body branch and constrain `log_receivers`; pass fixtures prove 0 false positives. |
