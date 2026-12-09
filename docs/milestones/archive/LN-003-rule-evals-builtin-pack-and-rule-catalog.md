---
id: LN-003-rule-evals-builtin-pack-and-rule-catalog
title: Lint rule evals, a built-in language-agnostic rule pack, diff-scoped lint, and a documented rule catalog
doc_type: contract
status: completed
depends_on:
- LN-002-design-depth-lints-and-seam-deferral
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/lint.rs
- crates/acdd-core/src/config/
- crates/acdd-index/src/db/lint/
- crates/acdd-index/src/docs.rs
- crates/acdd-index/src/languages/
- crates/acdd-index/src/scanner/
- src/cli/
- src/mcp/
- src/format/lint.rs
- src/engine/guide.rs
- src/state_bridge/code_domain/lint.rs
- src/state_bridge/code_domain/mod.rs
- src/state_bridge/common.rs
- .acdd/lint/
- tests/core/
- tests/query_context/
- tests/acdd/
- tests/languages/
- tests/framework_manifests/
- tests/mcp/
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
closure:
  status: completed
  closed_at: 2026-12-09T07:55:45.854Z
  target_base: dev
  target_base_commit: cd47a57e60b06f865e101d059150ca8629cb752d
  task_receipts:
    builtin-universal-rule-pack:
      run_id: LN-003-rule-evals-bu-20261208224509-3201920-1
      node_cursor: root:builtin-universal-rule-pack.deliver
      gate_id: deliver
      worker_id: deliver-ln003-pack
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 51ed37f32893bf11976d08910b9dfaa953d8f04f
      committed_oid: cfa74cb55ce8ffc0baa89f8dd596c3a4a24bc4b9
      accepted_at: 2026-12-09T04:13:51.568Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    dead-tails-public-contract-and-planned-seams:
      run_id: LN-003-rule-evals-bu-20261208224509-3201920-1
      node_cursor: root:dead-tails-public-contract-and-planned-seams.deliver
      gate_id: deliver
      worker_id: deliver-ln003-deadtails
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 4cfb3f69d1079608a203f29a6974d25ca1af1d19
      committed_oid: 496745b5ac4f5d59090354c9c1a60f56cd008787
      accepted_at: 2026-12-09T04:11:43.812Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    diff-scoped-lint:
      run_id: LN-003-rule-evals-bu-20261208224509-3201920-1
      node_cursor: root:diff-scoped-lint.deliver
      gate_id: deliver
      worker_id: deliver-ln003-diff
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 1b018ff491544590613f2921d4b2892c72240b60
      committed_oid: ac42ead3f57ac4e7f09bb6a08a85166c26bb59fb
      accepted_at: 2026-12-09T04:17:44.513Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    rule-catalog-and-docs:
      run_id: LN-003-rule-evals-bu-20261208224509-3201920-1
      node_cursor: root:rule-catalog-and-docs.deliver
      gate_id: deliver
      worker_id: deliver-ln003-w2
      claim_revision: 1
      contract_revision: 2
      candidate_tree: d3bd53a9ae75c95890df97d19da9c421a90ced82
      committed_oid: 90e3cd3a88e2d9d41700b9cf60c61388c5cd53ed
      accepted_at: 2026-12-09T05:07:52.851Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    rule-evals-and-rule-hygiene:
      run_id: LN-003-rule-evals-bu-20261208224509-3201920-1
      node_cursor: root:rule-evals-and-rule-hygiene.deliver
      gate_id: deliver
      worker_id: deliver-ln003-w0
      claim_revision: 1
      contract_revision: 1
      candidate_tree: a9ebd64802f8fc8d9048c954a339b051582a67f9
      committed_oid: 06d5c6a75c3f0595efe58d63d88024c20f4b9adf
      accepted_at: 2026-12-09T03:27:48.216Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - 'LN-003 architectural decision: (1) Canonical owners: crates/acdd-core/src/lint.rs (ArchRuleSpec fix+examples, BuiltinRuleConfig, LintCategory) under INV-CORE-LEAF; crates/acdd-index/src/db/lint/ (eval runner, builtin pack evaluators in design_depth/syntax/rules/arch, diff-scoped filtering & weakened assertions in mod.rs/duplicates, dead_tails exports/planned_seams, docs_lint catalog checks, unified rule catalog); crates/acdd-index/src/languages/manifests/framework.rs (subclass_entrypoints, test_context_paths); src/state_bridge/code_domain/lint.rs (gate baseline/LintDiffContext); src/cli, src/mcp/tools, src/format/lint.rs, src/engine/guide.rs, website/sync-docs.py (thin transport/renderers over single catalog). (2) Rejected alternative: separate rule registry in guide.rs/website or standalone eval harness outside acdd-index, which would duplicate selector/linker semantics and drift from docs check. (3) Amended LN-003 spec owners & Wave 1 scopes (disjoint submodules in db/lint/ + disjoint test paths; added tests/query_context/live_edit_pulse.rs to Wave 0 and src/cli, src/mcp, tests/mcp to Wave 2).'
    - '{"approved_max_net_loc": 900, "reason": "Operator approved 900 net prod LOC for rule-evals-and-rule-hygiene: covers in-memory eval.rs (364 LOC), RuleExamples/fix schema + inline tests (183 LOC), rules.yaml fixtures (81 LOC), unmatched selector warnings (71 LOC), and CLI/format rendering."}'
    - '{"approved_max_net_loc": 1000, "reason": "Updated ceiling from 900 to 1000 to cover review-requested doc_sections/NodeKind::Document in-memory eval fidelity (#1081) and cargo fmt."}'
    - '{"approved_max_net_loc": 780, "reason": "Within <2x ceiling (751 vs 400): covers 7 embedded universal rules with fail/pass/skip fixtures, pass_through + test_only_param evaluators, lazy git-baseline cognitive complexity ratchet, and generated/stub exclusions."}'
    - '{"approved_max_net_loc": 450, "reason": "Within <2x ceiling (427 vs 350): covers declarative subclass_entrypoints/test_context_paths manifests, EdgeKind::Exports + package.json entrypoints, planned-spec referenced_symbols seams, and Python property/setter/lambda classification."}'
    - 'Rearchitect diff-scoped-lint (#1091/#1092): Added src/state_bridge/code_domain/mod.rs and src/state_bridge/common.rs to LN-003 owners and diff-scoped-lint scope (synced). Builder should: (1) add staged (--cached) support in src/state_bridge/common.rs reusing collect_git_diff_paths_raw/collect_active_diff_paths; (2) place the shared CLI/gate diff-path & baseline resolver in src/state_bridge/code_domain/lint.rs delegating to state_bridge::common; (3) re-export it via pub(crate) use lint::... in src/state_bridge/code_domain/mod.rs; (4) remove duplicate collect_nul_git_paths / resolve_cli_lint_diff git-diff parsing from src/cli/dispatch_code.rs and call the shared state_bridge::code_domain owner.'
    - '{"approved_max_net_loc": 680, "reason": "Coordinator approved 680 net prod LOC for rule-catalog-and-docs: covers canonical rule_catalog projection in rules.rs, docs_lint/docs.rs catalog validation, CLI --list-rules, MCP code_map_lint(list_rules), guide lint topic, and format/lint.rs render_catalog."}'
  metrics_summary:
    decisions_count: 7
    deferred_findings_count: 0
    failed_traces: 9
    passed_traces: 17
    task_receipts_count: 5
    tasks_cancelled: 0
    tasks_completed: 5
    tasks_total: 5
    total_claims: 35
    total_review_cycles: 3
    total_traces: 28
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
target: 'Add per-rule example fixtures with expected fail/pass/skip, an acdd lint eval command, a fix: field on rules printed with each finding, and a validate warning for rules whose selectors match no indexed file'
scope:
- crates/acdd-core/src/lint.rs
- crates/acdd-index/src/db/lint/
- src/cli/
- src/format/lint.rs
- .acdd/lint/
- tests/core/
- tests/query_context/live_edit_pulse.rs
- docs/reference/
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-003-rule-evals-bu-20261208224509-3201920-1
  node_cursor: root:rule-evals-and-rule-hygiene.deliver
  gate_id: deliver
  worker_id: deliver-ln003-w0
  claim_revision: 1
  contract_revision: 1
  candidate_tree: a9ebd64802f8fc8d9048c954a339b051582a67f9
  committed_oid: 06d5c6a75c3f0595efe58d63d88024c20f4b9adf
  accepted_at: 2026-12-09T03:27:48.216Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~300` net prod LOC.

### task: builtin-universal-rule-pack

```yaml
task_ref: builtin-universal-rule-pack
target: Embed a language-agnostic rule pack (pass-through functions, per-function complexity ratchet over stored cognitive complexity, test-only production parameters, LN-002 design-depth lints with generated-file/stub exclusion for wide_directory and shallow_module) with default thresholds, overridable or disabled by id in .acdd/lint
scope:
- crates/acdd-core/src/lint.rs
- crates/acdd-core/src/config/
- crates/acdd-index/src/db/lint/design_depth/
- crates/acdd-index/src/db/lint/syntax.rs
- crates/acdd-index/src/db/lint/rules.rs
- crates/acdd-index/src/db/lint/arch.rs
- tests/query_context/selector_ergonomics.rs
- docs/architecture/modularity.md
depends_on:
- rule-evals-and-rule-hygiene
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-003-rule-evals-bu-20261208224509-3201920-1
  node_cursor: root:builtin-universal-rule-pack.deliver
  gate_id: deliver
  worker_id: deliver-ln003-pack
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 51ed37f32893bf11976d08910b9dfaa953d8f04f
  committed_oid: cfa74cb55ce8ffc0baa89f8dd596c3a4a24bc4b9
  accepted_at: 2026-12-09T04:13:51.568Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC; each embedded rule ships with fixtures from the first task.

### task: diff-scoped-lint

```yaml
task_ref: diff-scoped-lint
target: Add acdd lint --staged, --changed, and --base <ref> reusing the gate baseline owner, plus a weakened-assertion category over changed test files and cross-crate semantic duplicate reuse hints
scope:
- src/cli/
- src/state_bridge/code_domain/lint.rs
- src/state_bridge/code_domain/mod.rs
- src/state_bridge/common.rs
- crates/acdd-index/src/db/lint/mod.rs
- crates/acdd-index/src/db/lint/duplicates/
- tests/acdd/
- docs/reference/cli.md
depends_on:
- rule-evals-and-rule-hygiene
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-003-rule-evals-bu-20261208224509-3201920-1
  node_cursor: root:diff-scoped-lint.deliver
  gate_id: deliver
  worker_id: deliver-ln003-diff
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 1b018ff491544590613f2921d4b2892c72240b60
  committed_oid: ac42ead3f57ac4e7f09bb6a08a85166c26bb59fb
  accepted_at: 2026-12-09T04:17:44.513Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` (disjoint from `builtin-universal-rule-pack` except `crates/acdd-index/src/db/lint/`, split by submodule) | **Budget**: `~300` net prod LOC.

### task: dead-tails-public-contract-and-planned-seams

```yaml
task_ref: dead-tails-public-contract-and-planned-seams
target: 'Make dead_tails language-universal and non-fragile: add declarative subclass_entrypoints and test_context_paths to .acdd/frameworks/ manifests, treat EdgeKind::Exports/package-manifest entrypoints and planned-spec referenced_symbols as live/planned_seams, and classify @property/setter/inline-lambda callables accurately'
scope:
- crates/acdd-index/src/languages/
- crates/acdd-index/src/db/lint/dead_tails.rs
- crates/acdd-index/src/scanner/
- tests/framework_manifests/
- tests/languages/
- docs/reference/framework-manifests.md
depends_on:
- rule-evals-and-rule-hygiene
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-003-rule-evals-bu-20261208224509-3201920-1
  node_cursor: root:dead-tails-public-contract-and-planned-seams.deliver
  gate_id: deliver
  worker_id: deliver-ln003-deadtails
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 4cfb3f69d1079608a203f29a6974d25ca1af1d19
  committed_oid: 496745b5ac4f5d59090354c9c1a60f56cd008787
  accepted_at: 2026-12-09T04:11:43.812Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~350` net prod LOC.

### task: rule-catalog-and-docs

```yaml
task_ref: rule-catalog-and-docs
target: Expose one rule catalog (acdd lint --list-rules, acdd guide lint, MCP code_map_lint list mode) with origin and fix text, make docs check verify acdd-rule and INV references against it, and generate the website rules page from it
scope:
- src/cli/
- src/mcp/
- src/engine/guide.rs
- src/format/lint.rs
- crates/acdd-index/src/docs.rs
- crates/acdd-index/src/db/lint/rules.rs
- crates/acdd-index/src/db/lint/docs_lint.rs
- skills/acdd/
- website/
- docs/reference/
- tests/mcp/
- CHANGELOG.md
extended_scope:
- path: crates/acdd-index/src/db/lint/mod.rs
  reason: Re-export rule_catalog and collect_doc_catalog_errors from private db::lint::{rules, docs_lint} submodules
- path: crates/acdd-core/src/lint.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/db/lint/arch.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/db/lint/design_depth/mod.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/db/lint/design_depth/universal.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/db/lint/syntax.rs
  reason: auto:lazy_scope
- path: tests/query_context/selector_ergonomics.rs
  reason: auto:lazy_scope
depends_on:
- builtin-universal-rule-pack
- diff-scoped-lint
- dead-tails-public-contract-and-planned-seams
tags:
- default
- docs
contract_revision: 1
status: completed
receipt:
  run_id: LN-003-rule-evals-bu-20261208224509-3201920-1
  node_cursor: root:rule-catalog-and-docs.deliver
  gate_id: deliver
  worker_id: deliver-ln003-w2
  claim_revision: 1
  contract_revision: 2
  candidate_tree: d3bd53a9ae75c95890df97d19da9c421a90ced82
  committed_oid: 90e3cd3a88e2d9d41700b9cf60c61388c5cd53ed
  accepted_at: 2026-12-09T05:07:52.851Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | **Budget**: `~250` net prod LOC.
