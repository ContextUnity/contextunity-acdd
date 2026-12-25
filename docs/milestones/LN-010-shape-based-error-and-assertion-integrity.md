---
id: LN-010-shape-based-error-and-assertion-integrity
title: "Shape-based callback error handlers and assertion callee patterns"
spec: contract
status: planned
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
---

# LN-010: Shape-based callback error handlers and assertion callee patterns

Two integrity rules currently rely on closed lists of node kinds or method names instead of syntactic shapes, missing real bugs and creating whack-a-mole maintenance:

1. **Silent Promise rejection callbacks missed by `syntax.swallowed_error`**: `JS_TS_ERROR_HANDLING` (`typescript/grammar.rs`) lists only `handler_kinds: &["catch_clause"]` (and empty `noop_statements`). In `grid-view-spec`, real swallowed errors `.catch(function () {})`, `.catch(() => undefined)`, and log-only `.catch((err) => { console.error(...); })` passed `syntax.swallowed_error` silently.
2. **Closed assertion name lists in `TestFactSpec`**: `PYTHON_TEST_FACTS` and `JS_TS_TEST_FACTS` enumerate assertion method names one by one. Every testing library extension (`unittest.mock`'s `assert_called_once_with` in `traverse-pim`, Playwright's `toBeVisible`, Django's `assertContains`) causes false `syntax.test_strength` findings until manually added to a static array.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0011](../adr/0011-language-linkers-and-framework-manifests.md) | Error-handler shapes and assertion callee shapes belong in `ErrorHandlingSpec` and `TestFactSpec`, never hardcoded in generic evaluators. |
| [LS-017](archive/LS-017-import-specifier-identity-and-runtime-phase.md) | Runs before `LN-010` so `tests/core/arch_lint/primitives_and_hygiene.rs` and `docs/reference/languages.md` have linear edits. |
| [LS-016](LS-016-value-position-references-and-unified-liveness.md) | Runs after `LN-010` so grammar and `hygiene/` edits never collide. |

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
target: "Add declarative ErrorCallback, bare-return, void-unary, noop-identifier, and log-receiver fields to ErrorHandlingSpec, populate JS_TS_ERROR_HANDLING (including empty_statement), and classify block, expression, and direct-callee callback arguments in ast/visitor/error_handling.rs"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/languages/types/integrity_facts.rs
  - crates/acdd-index/src/ast/visitor/error_handling.rs
  - crates/acdd-index/src/languages/programming/typescript/grammar.rs
  - crates/acdd-index/src/db/lint/catalog/error_handling_examples.rs
  - tests/core/arch_lint/primitives_and_hygiene.rs
  - docs/reference/languages.md
invariants:
  - 'INV-ERROR-CALLBACK-DECLARATIVE: Generic `error_handling.rs` reads `ErrorHandlingSpec::callback_handlers` with zero language-specific branches, separating block bodies from expression bodies and constraining log-only receivers.'
acceptance_criteria:
  - 'AC-1: GIVEN `.catch(function () {})`, `.catch(() => { return; })`, `.catch(() => undefined)`, `.catch(() => void 0)`, `.catch((err) => { console.error(err); })`, `.catch(console.error)`, `.then(onOk, () => {})`, and `catch (e) { ; }`, THEN all 8 are reported by `syntax.swallowed_error` anchored at `.catch`/`.then`/`catch`; GIVEN recovery/rethrow/fallback (`() => fallbackValue`, `() => []`), `.catch((err) => subscriber.error(err))`, `.then(onOk)`, `.then(onOk, undefined)`, `.catch(customHandler)`, and reasoned `// allow-discard:` above `.catch(() => {})`, THEN all 9 give 0 findings.'
status: planned
subtasks:
  - subtask_ref: error-callback-spec-and-visitor
    title: "Add ErrorCallback, bare-return, void-unary, noop-identifier, and log-receiver fields to ErrorHandlingSpec, populate JS_TS_ERROR_HANDLING, and classify block/expression/callee callback arguments in error_handling.rs"
  - subtask_ref: error-callback-eval-and-docs
    title: "Add fail/pass eval fixtures, arch_lint tests, and document callback error handlers in docs/reference/languages.md"
```

- **Wave**: `0` | **Budget**: `~110` net production LOC.
- **Edge cases**: `.catch(() => null)` / `.catch(() => [])` / `.catch(() => fallbackValue)` returns a real fallback value -> NOT flagged; `.catch(() => { return; })` (bare return with no value) -> flagged as `EmptyHandler`, while `.catch(() => { return fallback; })` -> NOT flagged; `.catch(() => void 0)` -> flagged; `.catch(console.error)` -> `LogOnlyHandler`; `.catch(err => subscriber.error(err))` -> NOT flagged (non-log receiver); `.then(onOk, undefined)` -> NOT flagged (no rejection handler function); `// allow-discard: <reason>` on the `.catch` line or standalone line above -> suppressed; chained `a().then(...).catch(() => {})` -> finding line points to `.catch`.
- **Mutation to catch**: routing expression bodies through block `classify_handler_body`; flagging `.catch(() => fallbackValue)` or `.catch(err => subscriber.error(err))`; treating `return;` as propagation; hardcoding `"catch"` in `error_handling.rs`.

### task: assertion-callee-patterns

```yaml
task_ref: assertion-callee-patterns
target: "Add shape-based assertion callee patterns (external/unresolved assert* prefixes via AssertionCandidate facts and fluent expect(...).<matcher> chains) to TestFactSpec, test_strength.rs, and integrity_rules.rs with baseline weakened_assertion parity"
contract_revision: 2
depends_on:
  - callback-error-handlers
tags:
  - default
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
invariants:
  - 'INV-ASSERTION-SHAPE-NO-PROD-BYPASS: A prefix-matched `assert*` candidate grants credit only when the callee is external or unresolved (zero resolved workspace target), preserving transitive helper verification and rejecting production `assert_valid()` and empty local `_assert_ok(): pass`.'
acceptance_criteria:
  - 'AC-2: GIVEN Python `unittest.mock` (`assert_called_once_with`, `mock.assert_called_with(make_order())` with a resolved local call on the same line, `assert_not_called`, `assert_has_calls`) and Django `assert*`, plus TS `expect(x).toBeVisible()` / `expect(x).not.toBeVisible()`, THEN `syntax.test_strength` gives 0 findings; GIVEN a test calling a production `assert_valid()` with no real assertion, OR an empty local `def _assert_ok(): pass`, OR a test with no assertion, THEN `syntax.test_strength` reports it; GIVEN `syntax.weakened_assertion` baseline diff, THEN baseline and head stay consistent; `syntax.special_case` stays unchanged.'
  - 'AC-3: GIVEN updated `docs/reference/languages.md`, WHEN `acdd docs check` and `acdd lint eval` run, THEN all pass.'
status: planned
subtasks:
  - subtask_ref: assertion-shape-spec-and-candidates
    title: "Add assertion callee prefix and fluent root patterns to TestFactSpec and extract/merge AssertionCandidate(callee, line) facts in integrity_facts.rs"
  - subtask_ref: external-only-gate-and-weakened-parity
    title: "Gate prefix candidates to external/unresolved callees in test_strength.rs and keep syntax.weakened_assertion baseline diff symmetric in integrity_rules.rs"
  - subtask_ref: assertion-shape-tests-and-docs
    title: "Add fail/pass eval examples (including production assert_valid(), empty local _assert_ok(), and weakened_assertion baseline fixture) and document in docs/reference/languages.md"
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
