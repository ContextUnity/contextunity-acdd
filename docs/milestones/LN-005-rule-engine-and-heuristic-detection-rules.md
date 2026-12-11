---
id: LN-005-rule-engine-and-heuristic-detection-rules
title: "Lint rule engine and heuristic detection rules"
doc_type: contract
status: planned
depends_on:
  - LS-005-field-leak-fidelity-and-design-depth-remediation
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - .acdd/lint/
  - tests/
  - docs/
  - docs/architecture/
  - docs/reference/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
  - skills/acdd/
  - docs/milestones/LN-005-rule-engine-and-heuristic-detection-rules.md
  - ROADMAP.md
  - CHANGELOG.md
  - website/
invariants:
  - 'INV-HEURISTIC-RULES-LANGUAGE-AGNOSTIC: The heuristic rules run in shared lint code on facts that each language profile supplies (which calls are string tests, which conversions render an error as text, which literals are grammar node kinds, keywords, language ids, or syntax tokens); the rules themselves contain no language syntax, and a language without those profile facts reports nothing rather than guessing.'
  - 'INV-HEURISTIC-RULES-PROVEN: Every heuristic rule ships in the built-in rule pack with a `fix:` hint, catalog entry, and pass/fail `examples:` in at least two languages proven by `acdd lint eval`, and stays a warning until a remediation milestone enables it as an error for a declared zone.'
  - 'INV-RULE-SELECTORS-COVER-FACTS: A YAML rule can select every persisted node kind, edge kind, test role, entrypoint category, and visibility, and every catalog entry reports the file and line where its rule is declared.'
  - 'INV-ONE-RULE-PER-INTENT: Alternatives of one structural intent (short and qualified call forms, `std` and crate paths) are expressed in one rule through pattern combinators, not as parallel rule ids.'
acceptance_criteria:
  - 'AC-01: GIVEN Rust, Python, and TypeScript fixtures with a callable that decides a classification through several string-literal prefix, suffix, or substring tests (for example a test-path or archive-path classifier), a branch that tests rendered error text for a substring, and two callables in different modules that test overlapping literal sets, WHEN `acdd lint --categories all` runs, THEN it reports a text-classifier finding, an error-text-match finding, and a duplicate-classifier finding naming both callables, and a callable with a single literal test, a test-code callable, or a classifier that reads configuration reports nothing.'
  - 'AC-02: GIVEN a zone declared language-agnostic in `.acdd/lint/zones.yaml` containing string literals that equal a loaded grammar node kind, a language keyword or language id, or a profile-declared syntax token (for example a path separator or an attribute opener), WHEN `acdd lint` runs, THEN each such literal is reported with the matching language and kind of knowledge, the same literals inside a language profile zone are not reported, and the rule reports nothing when no zone is declared.'
  - 'AC-03: GIVEN this repository after `LS-005`, WHEN the rules run with the shared indexer modules declared language-agnostic, THEN the receipt lists the findings per rule and zone as the measured baseline that `AR-008` and `LS-006` remediate, without adding `allow.yaml` entries.'
  - 'AC-04: GIVEN rules that select by node kind, visibility, test role, entrypoint category, a `details` key, and each of the 34 edge kinds (including table, route, template, injection, and documentation edges), WHEN `acdd lint` and `acdd lint eval` run, THEN each selector matches exactly the intended facts, an unknown kind or key fails validation with the valid values listed, and `acdd lint --list-rules` shows each repository rule with its real declaring file and line.'
  - 'AC-05: GIVEN `ast_pattern` rules using any-of, not, inside, and has combinators and a symbol-scoped `from` selector, WHEN they run on Rust, Python, and TypeScript fixtures, THEN they match the same cases the current `-SHORT`/`-QUALIFIED`/`-FS`/`-STD` rule pairs match, the pairs are merged into single rules with their examples, and the match limit and timeout still fail closed in strict mode.'
  - 'AC-06: GIVEN built-in rules with numeric thresholds, WHEN a repository overrides a threshold by rule id in `.acdd/lint/`, THEN the override applies, invalid values fail validation, and the catalog shows the effective value; the dead `routes_to`, `dispatches`, and `listens_to` edge kinds are removed from entrypoint and `dead_tails` queries.'
  - 'AC-07: GIVEN built-in rules implemented in code (`syntax.intra_crate_type_homonym`, `shallow_module`, `pass_through`, `syntax.cognitive_complexity_exceeded`, and the rest of the built-in catalog), WHEN a repository declares multi-file `fail` / `pass` / `skip` examples for them by rule id and runs `acdd lint eval`, THEN each built-in rule runs on the in-memory fixture index through one registry of built-in evaluators, no evaluator is selected by a hardcoded rule-id branch in `eval` or the config loader, and an example for an unknown rule id fails validation.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
---

# LN-005: Lint rule engine and heuristic detection rules

The `AR-008` and `LS-006` surveys found heuristics by hand: four disagreeing test-path classifiers, ten branches on rendered error text, and dozens of language tokens and grammar node kinds in shared code. Nothing stops new ones from appearing, and other repositories using ACDD have the same class of problem. This milestone has two parts: language-agnostic heuristic lint rules, in the same way `LN-004` made oversized files measurable before the remediation milestones, and the rule-engine extensions that let YAML rules say what the index already knows.

### Heuristic detection rules

| Rule | What it detects | Facts it needs |
|---|---|---|
| text classifier | a callable whose decisions rest on several string-literal prefix, suffix, substring, or equality tests | per-call string-test fact with the literal argument, supplied by each profile's list of string-test calls and operators |
| error text match | a string test applied to an error rendered as text | profile list of error-to-text conversions, plus the string-test fact |
| duplicate classifier | callables in different modules whose tested literal sets overlap strongly | the string-test facts, compared across callables |
| language hardcode | literals in a language-agnostic zone that equal a grammar node kind, keyword, language id, or profile-declared syntax token | grammar node-kind and keyword sets from the loaded profiles, profile syntax-token sets, and a zone flag in `.acdd/lint/zones.yaml` |

Non-goals of the heuristic rules: no auto-fix, no detection of numeric magic thresholds (too noisy without a zone model; revisit after `AR-008` names threshold owners), and no remediation of the findings, which `AR-008` and `LS-006` own.

### Rule engine expressiveness

The YAML rule engine cannot say much of what the index knows. A survey of the catalog (92 rules) found:

- `ZoneSelector` selects paths, symbols, external symbols, decorators, and languages, but not node kind, visibility, test role, entrypoint, or `details` keys.
- `LintEdgeKind` covers 17 of the 34 persisted edge kinds; table, route, template, injection, and documentation edges cannot be selected.
- `ast_pattern` has `$VAR` and `$$$` captures but no any-of, not, inside, or has, and ignores symbol selectors, so 35 repository rules come in `-SHORT`/`-QUALIFIED`/`-FS`/`-STD` pairs.
- Every repository rule reports its source as `acdd.yaml:1`.
- Built-in thresholds are constants in code.
- Entrypoint and `dead_tails` SQL reference edge kinds (`routes_to`, `dispatches`, `listens_to`) that no extractor emits.

Non-goals of the engine work: no new rule kinds beyond the selector and combinator extensions, no regex matching inside AST patterns, and no type-aware matching (that needs per-language type facts and belongs after `LS-006`).

## Tasks in this milestone

### task: string-test-facts-and-classifier-rules

```yaml
task_ref: string-test-facts-and-classifier-rules
target: "Have each supported language profile declare its string-test calls and operators and its error-to-text conversions, extract per-callable string-test facts with their literal arguments, and ship the text-classifier, error-text-match, and duplicate-classifier rules in the built-in rule pack with catalog entries, fix hints, and pass/fail examples in at least two languages proven by acdd lint eval"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/semantic/
  - crates/acdd-index/src/db/lint/
  - .acdd/lint/
  - tests/languages/
  - tests/query_context/
  - docs/reference/
  - docs/
  - docs/architecture/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
  - skills/acdd/
status: planned
```

- **Wave**: `0` | **Budget**: `~450` net prod LOC. Thresholds (minimum literal tests per callable, literal-set overlap) are named rule options with defaults in the rule pack, not inline constants.

### task: language-hardcode-rule

```yaml
task_ref: language-hardcode-rule
target: "Add a language-agnostic zone flag to .acdd/lint/zones.yaml and a language-hardcode rule that reports string literals in those zones equal to a loaded grammar node kind, keyword, language id, or profile-declared syntax token, with catalog entry, fix hint, and pass/fail examples; declare the shared indexer modules language-agnostic in this repository and record the per-rule baseline of all four heuristic rules in the receipt"
contract_revision: 1
depends_on:
  - string-test-facts-and-classifier-rules
tags: [default]
scope:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/db/lint/
  - .acdd/lint/
  - tests/
  - docs/reference/
  - docs/
  - docs/architecture/
  - website/
status: planned
```

- **Wave**: `1` | **Budget**: `~350` net prod LOC. The zone flag is a configuration schema change: update `docs/reference/` and the website in this task.

### task: selectors-edge-kinds-and-sources

```yaml
task_ref: selectors-edge-kinds-and-sources
target: "Extend rule selectors with node kind, visibility, test role, entrypoint category, and details-key predicates, expose all persisted edge kinds to rules, record each repository rule's declaring file and line in the catalog, and remove the dead edge kinds from entrypoint and dead_tails queries"
contract_revision: 1
depends_on:
  - language-hardcode-rule
tags: [default]
scope:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/writer/entrypoints.rs
  - .acdd/lint/
  - tests/
  - docs/reference/
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `2` | **Budget**: `~400` net prod LOC. Lint queries name edge kinds through the edge-kind type instead of string literals (the `contains` literal in the homonym query, blackboard #1231); emitted `duplicates.*` and `docs.*` rule ids come from the same constants the catalog lists, so "every emitted id is catalogued" holds by construction; and the design-depth invariant default is computed by one function used by both the catalog and the evaluator (blackboard #1147, #1149).

### task: ast-pattern-combinators-and-rule-merge

```yaml
task_ref: ast-pattern-combinators-and-rule-merge
target: "Add any-of, not, inside, and has combinators and symbol-scoped selection to ast_pattern rules, merge the paired repository rules (including the ARCH-TEMPDIR-SINGLE-OWNER family and its ScopedTempDir siblings from LS-005) into single rules with their examples proven by acdd lint eval, and make built-in rule thresholds overridable by rule id with validation"
contract_revision: 1
depends_on:
  - selectors-edge-kinds-and-sources
tags: [default]
scope:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-index/src/ast/search.rs
  - crates/acdd-index/src/db/lint/
  - .acdd/lint/
  - docs/
  - tests/
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `3` | **Budget**: `~450` net prod LOC (merging the paired rules shrinks `.acdd/lint/rules.yaml`). The merged tempdir rule keeps one production-owner exclusion list instead of the copy each sibling rule repeats today (blackboard #1241).

### task: builtin-rule-eval-fixtures

```yaml
task_ref: builtin-rule-eval-fixtures
target: "Give every built-in lint rule an entry in one registry of built-in evaluators so acdd lint eval runs repository-declared multi-file examples for it on the in-memory fixture index, replace the cognitive-complexity rule-id special cases in eval and the config loader with that registry, and add eval examples for the rules LS-005 refined (intra_crate_type_homonym, shallow_module)"
contract_revision: 1
depends_on:
  - ast-pattern-combinators-and-rule-merge
tags: [default]
scope:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/lint/
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/db/lint/
  - .acdd/lint/
  - docs/
  - tests/
  - skills/acdd/
status: planned
```

- **Wave**: `4` | **Budget**: `~350` net prod LOC. Owner decision 2026-12-11 (`LS-005` wave 4, blackboard #1231, #1233): `LS-005` proves its refined `intra_crate_type_homonym` and `shallow_module` rules with real-index test matrices because `acdd lint eval` cannot run built-in rules other than cognitive complexity; this task adds that capability and the eval examples for both rules (also #1227, #1230). A fixture path that fails normalization fails validation instead of being scored under its raw spelling (blackboard #1241).
