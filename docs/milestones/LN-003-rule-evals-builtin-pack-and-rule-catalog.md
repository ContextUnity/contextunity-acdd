---
id: LN-003-rule-evals-builtin-pack-and-rule-catalog
title: "Lint rule evals, a built-in language-agnostic rule pack, diff-scoped lint, and a documented rule catalog"
doc_type: contract
status: planned
depends_on:
  - LN-002-design-depth-lints-and-seam-deferral
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/docs.rs
  - src/cli/
  - src/format/lint.rs
  - src/engine/guide.rs
  - .acdd/lint/
  - tests/core/
  - tests/query_context/
  - tests/acdd/
  - docs/reference/
  - docs/architecture/modularity.md
  - skills/acdd/
  - website/
  - CHANGELOG.md
  - docs/milestones/LN-003-rule-evals-builtin-pack-and-rule-catalog.md
invariants:
  - 'INV-PROVEN-RULES: Every lint rule may carry fail/pass/skip example fixtures (including near misses); acdd lint eval runs each rule over its fixtures and fails on any mismatch, and acdd validate warns when a rule selector matches no indexed file in the workspace.'
  - 'INV-BUILTIN-RULE-PACK: Language-agnostic rules (pass-through functions, per-function complexity ratchet, test-only parameters in production signatures, and the LN-002 design-depth lints) ship embedded in the binary with default thresholds; a repository disables or tunes each by id in .acdd/lint, and embedded rules carry the same ids, fixtures, and documentation as repository rules.'
  - 'INV-DIFF-SCOPED-LINT: acdd lint --staged | --changed | --base <ref> reports only findings located in the selected change set, using the same baseline owner as gate lint, and exits non-zero only on error-severity findings.'
  - 'INV-RULE-CATALOG: Every active rule (embedded or repository) is listable with id, kind, severity, selectors, invariant, origin, and fix text; each finding prints its rule fix text; acdd docs check fails on an acdd-rule block or INV reference that names a missing rule id or zone, and on an error-severity rule whose invariant has no documentation section.'
  - 'INV-NON-FRAGILE-DEAD-TAILS: dead_tails resolves framework subclass/protocol entrypoints and test_context_paths declaratively via .acdd/frameworks/ manifests across all languages, treats explicit package exports (EdgeKind::Exports / package manifest entrypoints) and referenced_symbols from status: planned specs as live contracts/planned_seams, and classifies property/setter/inline-lambda callables accurately.'
acceptance_criteria:
  - 'AC-01: GIVEN rules with example fixtures, WHEN acdd lint eval runs, THEN every rule reports matched/mismatched outcomes per fixture and the command exits 1 on any mismatch; GIVEN a rule whose selector matches no indexed file, WHEN acdd validate runs, THEN it warns naming the rule.'
  - 'AC-02: GIVEN a workspace without .acdd/lint, WHEN acdd lint runs on fixtures with a pass-through function, a function whose complexity grew past its baseline, and a production parameter only ever passed from tests, THEN the embedded rules report each; GIVEN .acdd/lint disabling one embedded id, THEN that rule is silent.'
  - 'AC-03: GIVEN staged, unstaged, and committed changes, WHEN acdd lint runs with --staged, --changed, and --base, THEN each reports only findings inside its change set and exits 0 when only warnings remain.'
  - 'AC-04: GIVEN repository and embedded rules, WHEN acdd lint --list-rules and acdd guide lint run, THEN both list every active rule with origin and fix text in Markdown and JSON; WHEN docs reference a missing rule id or an error rule lacks an invariant section, THEN acdd docs check fails; the website rules page is generated from the same catalog.'
  - 'AC-05: GIVEN fixtures with declarative subclass_entrypoints and test_context_paths in .acdd/frameworks/, explicit package exports (EdgeKind::Exports / package manifest entrypoints), a symbol referenced only by a status: planned milestone, and @property/setter/inline lambda, WHEN acdd lint --categories dead_tails runs, THEN none of them are flagged as dead_tails while unreferenced private helpers still fail.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
---

# LN-003: Rule evals, built-in rule pack, diff-scoped lint, and rule catalog

## Goal & Non-goals

**Goal.** Make lint rules trustworthy, portable, and discoverable. Adopt from [`agentests`](https://github.com/feuersteiner/agentests) the idea that every rule is proven on its own pass/fail/skip fixtures before it gates anything; ship the language-agnostic rules inside the binary so every repository gets them by default (like the embedded `base`/`code` workflows); add diff scopes for pre-commit hooks; and give rules one documented catalog that docs and website consume.

**Non-goals.**
- Model calls inside the lint engine. Semantic rules over prose invariants (deterministic candidate selection plus a yes/no question answered by the review gate) need gate design and belong to a separate milestone.
- Language-specific rule packs; per-language indexer fidelity work is planned from the indexer audit.

## Tasks in this milestone

### task: rule-evals-and-rule-hygiene

```yaml
task_ref: rule-evals-and-rule-hygiene
target: "Add per-rule example fixtures with expected fail/pass/skip, an acdd lint eval command, a fix: field on rules printed with each finding, and a validate warning for rules whose selectors match no indexed file"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-index/src/db/lint/
  - src/cli/
  - src/format/lint.rs
  - .acdd/lint/
  - tests/core/
  - docs/reference/
status: planned
```

- **Wave**: `0` | **Budget**: `~300` net prod LOC.

### task: builtin-universal-rule-pack

```yaml
task_ref: builtin-universal-rule-pack
target: "Embed a language-agnostic rule pack (pass-through functions, per-function complexity ratchet over stored cognitive complexity, test-only production parameters, LN-002 design-depth lints with generated-file/stub exclusion for wide_directory and shallow_module) with default thresholds, overridable or disabled by id in .acdd/lint"
contract_revision: 1
depends_on:
  - rule-evals-and-rule-hygiene
tags:
  - default
scope:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/db/lint/
  - tests/query_context/
  - docs/architecture/modularity.md
status: planned
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC; each embedded rule ships with fixtures from the first task.

### task: diff-scoped-lint

```yaml
task_ref: diff-scoped-lint
target: "Add acdd lint --staged, --changed, and --base <ref> reusing the gate baseline owner, plus a weakened-assertion category over changed test files and cross-crate semantic duplicate reuse hints"
contract_revision: 1
depends_on:
  - rule-evals-and-rule-hygiene
tags:
  - default
scope:
  - src/cli/
  - src/state_bridge/code_domain/lint.rs
  - crates/acdd-index/src/db/lint/duplicates/
  - tests/acdd/
  - docs/reference/cli.md
status: planned
```

- **Wave**: `1` (disjoint from `builtin-universal-rule-pack` except `crates/acdd-index/src/db/lint/`, split by submodule) | **Budget**: `~300` net prod LOC.

### task: dead-tails-public-contract-and-planned-seams

```yaml
task_ref: dead-tails-public-contract-and-planned-seams
target: "Make dead_tails language-universal and non-fragile: add declarative subclass_entrypoints and test_context_paths to .acdd/frameworks/ manifests, treat EdgeKind::Exports/package-manifest entrypoints and planned-spec referenced_symbols as live/planned_seams, and classify @property/setter/inline-lambda callables accurately"
contract_revision: 1
depends_on:
  - rule-evals-and-rule-hygiene
tags:
  - default
scope:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/db/lint/dead_tails.rs
  - crates/acdd-index/src/scanner/
  - tests/query_context/
  - tests/languages/
  - docs/reference/framework-manifests.md
status: planned
```

- **Wave**: `1` | **Budget**: `~350` net prod LOC.

### task: rule-catalog-and-docs

```yaml
task_ref: rule-catalog-and-docs
target: "Expose one rule catalog (acdd lint --list-rules, acdd guide lint, MCP code_map_lint list mode) with origin and fix text, make docs check verify acdd-rule and INV references against it, and generate the website rules page from it"
contract_revision: 1
depends_on:
  - builtin-universal-rule-pack
  - diff-scoped-lint
  - dead-tails-public-contract-and-planned-seams
tags:
  - default
  - docs
scope:
  - src/engine/guide.rs
  - src/format/lint.rs
  - crates/acdd-index/src/docs.rs
  - crates/acdd-index/src/db/lint/docs_lint.rs
  - skills/acdd/
  - website/
  - docs/reference/
  - CHANGELOG.md
status: planned
```

- **Wave**: `2` | **Budget**: `~250` net prod LOC.
