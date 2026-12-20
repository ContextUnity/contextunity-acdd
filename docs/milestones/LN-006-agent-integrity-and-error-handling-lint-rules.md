---
id: LN-006-agent-integrity-and-error-handling-lint-rules
title: "Agent-integrity and error-handling lint rules"
doc_type: contract
status: planned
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

Non-goals: no exception-flow analysis across calls, no auto-fix, and no Clippy lint configuration (owned by [AR-009](archive/AR-009-design-depth-remediation-and-compiler-lint-enforcement.md)).

## Tasks in this milestone

### task: test-weakening-and-suppression-growth

```yaml
task_ref: test-weakening-and-suppression-growth
target: "Have profiles declare assertion calls, skip and ignore markers, and suppression markers with their reason syntax, replace the token-based weakened_assertion rule with a fact-based test-weakening rule, and add the suppression-growth rule, both diff-scoped and skipped explicitly without a base, with catalog entries, fix hints, and pass/fail examples in at least two languages"
contract_revision: 1
depends_on: []
tags: [default]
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
status: planned
```

- **Wave**: `0` | **Budget**: `~450` net prod LOC.

### task: special-case-and-production-path-rules

```yaml
task_ref: special-case-and-production-path-rules
target: "Add the special-case rule (production reads of profile-declared test-environment flags or test-only guards, and production decision literals equal to the expected literal of a strict assertion in a test that reaches that callable; no general string-literal overlap table) and the test-without-production-path rule, with catalog entries, fix hints, and pass/fail examples in at least two languages"
contract_revision: 1
depends_on:
  - test-weakening-and-suppression-growth
tags: [default]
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
status: planned
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC. AC-02 is narrowed to strict-assertion expected literals of tests that reach the production callable (owner removal of general literal heuristics, `243496a8`); test input/fixture literals are not candidates. Note from RETRO-005 (LS-005) and RETRO-008 (LN-005): flagging tree-sitter node source-text comparisons used to identify syntax instead of structural fields (`child_by_field_name` / `kind()`) cannot be expressed precisely via `ast_pattern` without false positives on legitimate identifier/literal slicing in `crates/acdd-index/src/languages/**`, so it requires typed AST/grammar-token classifier support in the lint engine if added here.

### task: reachable-stub-and-equality-rules

```yaml
task_ref: reachable-stub-and-equality-rules
target: "Add the reachable-stub rule (profile stub markers and constant bodies reachable from production entrypoints) and the always-true-equality rule, with catalog entries, fix hints, and pass/fail examples, then run all six rules on this repository and record the baseline per rule in the receipt"
contract_revision: 1
depends_on:
  - special-case-and-production-path-rules
tags: [default]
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
status: planned
```

- **Wave**: `2` | **Budget**: `~350` net prod LOC. Extend live-edit (`edit_pulse`) and eval parity fixtures for registration-derived entrypoint categories (e.g., FastAPI `http_route` registration) and add an eval fixture where a single node carries both an intrinsic entrypoint category and a graph registration to pin their precedence (LN-005 blackboard #1423, #1424, #1429, #1435, #1497).

### task: error-handling-facts-and-rule

```yaml
task_ref: error-handling-facts-and-rule
target: "Have Rust, Python, and TypeScript profiles declare fallibility (from return-type facts), discard forms, explicit-discard forms with reasons, cleanup callees, and handler shapes, extract per-callable discard facts, and ship the swallowed-error rule with catalog entry, fix hint, and pass/fail examples in all three languages"
contract_revision: 1
depends_on:
  - reachable-stub-and-equality-rules
tags: [default]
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
status: planned
```

- **Wave**: `3` | **Budget**: `~450` net prod LOC.

### task: swallowed-error-remediation

```yaml
task_ref: swallowed-error-remediation
target: "Fix every production swallowed error the rule reports: propagate it, surface it through the existing diagnostics or degraded-result channel, or make it an explicit discard with a reason, starting with the state-machine, transaction, trace, documentation-domain, workflow-load, preview, and writer-session cases"
contract_revision: 1
depends_on:
  - error-handling-facts-and-rule
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - tests/
  - crates/acdd-state/tests/
  - CHANGELOG.md
status: planned
```

- **Wave**: `4` | **Budget**: `~400` net prod LOC. `AR-009` already enforced `let_underscore_must_use` across the workspace, so this task remediates only the remaining non-`#[must_use]` swallowed errors reported by the new rule. A changed error path that becomes visible to CLI or MCP callers is recorded in `CHANGELOG.md`.

### task: test-strength-rule

```yaml
task_ref: test-strength-rule
target: "Have profiles declare assertion, presence-check, and sleep calls, ship the test-strength rule (presence-only assertions, no assertions, sleeps) with catalog entry, fix hint, and examples, replace every remaining test sleep in the repository with a deterministic wait, and record the remaining presence-only findings in the receipt"
contract_revision: 1
depends_on:
  - swallowed-error-remediation
tags: [default]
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
status: planned
```

- **Wave**: `5` | **Budget**: `~300` net prod LOC.

### task: loop-call-and-type-pattern-selectors

```yaml
task_ref: loop-call-and-type-pattern-selectors
target: "Persist an in_loop fact on Calls edges inside profile-declared loop/iteration constructs, add in_loop edge filtering and field/parameter/return_type type_patterns selectors (plus nominal-type consistency across parameters and declarative table_single_writer beside single_owner) to the declarative YAML rule engine, and ship repository rules for N+1 I/O-in-loop (PERF-NO-IO-IN-LOOP), hot-loop glob/regex compilation or matching (PERF-NO-HOTLOOP-RECOMPILE), error-type outliers on return_type, and typed domain IDs outside transport DTO zones with multi-language pass/fail acdd lint eval examples"
contract_revision: 1
depends_on:
  - test-strength-rule
tags: [default]
scope:
  - crates/acdd-lint/src/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/db/lint/
  - .acdd/lint/
  - tests/
  - docs/reference/
status: planned
```

- **Wave**: `6` | **Budget**: `~450` net prod LOC. In-loop call facts ride on the existing per-callable call-site facts and reach `Calls` edges through the ADR 0017 site/occurrence join, so the edge and occurrence tables and their commitments are unchanged. The built-in hardening items that previously shared this task moved to `builtin-rule-hardening-and-anti-gaming-hints` (blueprint split: their honest estimate doubled this task past the per-task cap).

### task: builtin-rule-hardening-and-anti-gaming-hints

```yaml
task_ref: builtin-rule-hardening-and-anti-gaming-hints
target: "Add shared edge.confidence gating for built-in graph rules, preserve occurrence_count on IndexedEdge, ship duplicates.signature_homonym, diff-scoped arch.design_depth.extracted_state_carrier with remediation of the worst existing complexity-ceiling smears such as evaluate_pass, docs.invariant_without_test_reach via dead-tails reachability, and actionable anti-gaming fix hints on every built-in rule, with catalog entries and pass/fail eval examples"
contract_revision: 1
depends_on:
  - loop-call-and-type-pattern-selectors
tags: [default]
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
status: planned
```

- **Wave**: `7` | **Budget**: `~450` net prod LOC. Adds shared `edge.confidence` gating for builtins and preserves `occurrence_count` on `IndexedEdge`, enabling `duplicates.signature_homonym` (identical free-function name + params across files), diff-scoped `arch.design_depth.extracted_state_carrier` (ceiling-hugging complexity-smearing detector — configurable `min_params` excluding receiver `self`/`this` and configurable `ceiling_margin` in `decl.rs`, firing on newly added same-file single-caller private helpers when the caller's complexity drops across the ceiling; `Warn` default globally, enforced as `severity: error` on new diff-scoped smears in this repository's `.acdd/lint/`, plus remediation of the worst existing complexity-20 smears such as `evaluate_pass`), `docs.invariant_without_test_reach` (via dead-tails reachability), and upgraded actionable anti-gaming `fix_hint` remediation guidance on every built-in rule in `crates/acdd-lint/src/settings/decl.rs` (explicitly steering agents away from mechanical state-carrier helpers, line-count splits, setter wrappers, and re-export shims).

### task: agent-claim-provenance-and-held-quarantine

```yaml
task_ref: agent-claim-provenance-and-held-quarantine
target: "Ship one universal, collection-agnostic ClaimGrounder enforcing deterministic proof-before-output verification across any schema-declared SpecDocument collection (memories, milestones, incidents, adrs, custom acdd.yaml collections) and custom_evidence review contours: verify every cited file, line span, symbol, or commit against code-map.sqlite and the candidate tree, routing unverified claims into an explicit held quarantine state with a diagnostic reason"
contract_revision: 1
depends_on:
  - builtin-rule-hardening-and-anti-gaming-hints
tags: [default]
scope:
  - crates/acdd-spec/src/
  - crates/acdd-core/src/
  - crates/acdd-state/src/
  - crates/acdd-index/src/db/lint/
  - src/state_bridge/
  - tests/
  - crates/acdd-state/tests/
  - docs/reference/
status: planned
```

- **Wave**: `8` | **Budget**: `~300` net prod LOC. Driven by collection schema declarations (never hardcoded to `docs/memories/`); extends `verify_memory_spec_evidence` (`usecases/verify`) and `custom_evidence` grounding at submit (`usecases/submit`, which already holds the `CompositeDomainProvider`; `machine/submit/` stays pure) through the same `ClaimGrounder` owner. A held claim reuses `DomainCheckOutcome::Failed` on the existing `CheckResultRecord` channel with one new closed `ErrorCode` variant for the held reason; no new outcome variant or `SpecStatus`.
- **Non-goal (deferred):** Secret-leak screening on admitted `docs/memories/*.md` writes is out of scope here (`ClaimGrounder` checks cited files/symbols/commits only) and belongs in a follow-up milestone.
