---
id: CODE-005-contract-fidelity-effect-purity-and-smart-rule-synthesis
title: "Zero-config contract fidelity & ambient effect-purity built-in lints, Cleanliness Score integration, and smart rule synthesis"
spec: contract
status: planned
track: code
binary: acdd-code
release: "v0.10"
supersedes: []
depends_on:
  - CODE-004-closed-world-lint-precision-security-sinks-and-corpus-ratchet
  - "GW-003-warm-code-epitaxy-memory-bus-and-webhooks:acdd-code-gw-warm-worker-mode"
  - CORE-005-wave4-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-code/AGENTS.md
  - crates/acdd-code/src/cli/
  - crates/acdd-code/src/languages/
  - crates/acdd-code/src/ast/visitor/
  - crates/acdd-code/src/lint_contract/
  - crates/acdd-code/src/spectrum/lint/
  - crates/acdd-code/src/spectrum/analyze/score/
  - crates/acdd-code/src/spectrum/analyze/score_suggest.rs
  - crates/acdd-code/tests/
  - scripts/live-corpus/manifest.json
  - docs/reference/lint-rule-recipes.md
  - docs/reference/acdd.md
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: All 8 new built-in contract-fidelity and effect-purity rules (`arch.contract.{dynamic_boundary,opaque_error_boundary,primitive_obsession,repeated_string_parse}`, `arch.purity.{ambient_effect_scatter,nested_root_load}`, `arch.hygiene.{compat_shim_rot,magic_path_scatter}`) consume declarative `ContractPurityProfile` tables in `languages/profile/contract_purity.rs`, single-pass `ast/visitor/contract_facts.rs` facts, and `spectrum/csr.rs` `CsrGraph` traversals with zero hardcoded language or framework names in evaluators.'
  - 'INV-ZERO-NOISE-CONTRACT-GUARDRAILS: All 8 rules default to `severity: warn` (promotable to `error` via `.acdd/lint/settings.yaml`) with fail-open guardrails: `dynamic_boundary` exempts wire/codec deserialization boundaries (`from_value`/`json.loads`/`JSON.parse`), FFI, and tests; `opaque_error_boundary` and `ambient_effect_scatter` exempt `FileRole::Entrypoint`, `Test`, and `BuildScript`; and scatter rules activate only when `prod_files >= 10` across `>= 3` distinct modules (`>= 4` for `magic_path_scatter`).'
  - 'INV-SCORE-AND-SMART-SUGGEST-PARITY: All 8 rules map cleanly onto existing 7-axis `ScoreAxisId` buckets (`ApiEncapsulation` for contract fidelity and compat shims, `ModularityCohesion` for effect purity and magic path scatter — preserving `ScoreAxisId` enum and `ScoreDelta` compatibility), while `score_suggest.rs` synthesizes valid, ready-to-lock `.acdd/lint/` YAML drafts (`forbid_external_symbols` with inferred `owner_paths` and `forbid_calls` for diamond root-loaders) passing `ArchRuleSpec::validate`.'
acceptance_criteria:
  - 'AC-1: GIVEN multi-language fixtures (Rust, Python, TypeScript, Go) with untyped `Value`/`Any`/`any` domain APIs, library `anyhow::Error`/bare `Exception` returns, `Option<bool>` / `match enum.as_str()` / repeated `.split_once(''.'')`, scattered `std::env::var`/`Utc::now()`/`Command::new`, diamond `load_config()` reloads, `#[serde(alias)]`/non-macro `#[doc(hidden)]`, and repeated `".acdd"` literals vs legitimate wire parsers, CLI `main` entrypoints, and tiny scripts, WHEN `acdd-code lint --categories all` and `acdd-code lint eval` run, THEN all 8 rules pass `fail`/`pass`/`skip` fixtures with `0` false positives on exempted boundaries.'
  - 'AC-2: GIVEN a workspace exhibiting scattered ambient `env`/`clock`/`process` calls or diamond root-loaders, WHEN `acdd-code query analyze --mode score --suggest-rules` runs, THEN the 7-axis `Scorecard` reflects contract-fidelity and effect-purity penalties and `--suggest-rules` emits schema-valid `.acdd/lint/` `forbid_external_symbols` / `forbid_calls` / `settings:` proposals naming the highest-concentration canonical owner.'
  - 'AC-3: GIVEN the completed `CODE-005` engine, WHEN `./scripts/verify-live-corpus.sh` runs across all 7 pinned control repositories plus `contextunity-acdd`, THEN `contextunity-acdd` maintains `100.00 / Grade A`, all 7 control repositories pass with zero engine-induced false-positive spikes and updated `scripts/live-corpus/manifest.json` bounds, and `acdd-code lint eval`, `acdd docs check`, and `acdd validate` exit `0`.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# CODE-005: Zero-config contract fidelity & ambient effect-purity built-in lints, Cleanliness Score integration, and smart rule synthesis

`CODE-005` turns recurring untyped-contract, ambient-effect, and compatibility-shim defects into **zero-config built-in rules, Cleanliness Score signals, and automated `.acdd/lint/` rule suggestions** inside `crates/acdd-code/` ([ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)). It runs in **Wave 5** after `CODE-004` (`CsrGraph`, unified `Liveness`, and `ClosedWorldPrecondition`) with a write scope 100% disjoint from `STATE-005`.

## Directory & `wide_directory` Hygiene

- `crates/acdd-code/src/spectrum/lint/` and `crates/acdd-code/src/spectrum/lint/hygiene/` sit at `15/15` after `CODE-004`; `CODE-005` adds zero entries to either directory.
- New evaluators live inside nested domain modules `crates/acdd-code/src/spectrum/lint/design_depth/contracts/` and `crates/acdd-code/src/spectrum/lint/design_depth/purity/` (`design_depth/` grows `4 -> 6/15`).
- Eval fixtures live in one file `crates/acdd-code/src/spectrum/lint/catalog/contract_purity_examples.rs` (`catalog/` reaches exact `15/15`).
- Declarative language capability tables live in `crates/acdd-code/src/languages/profile/contract_purity.rs` (`profile/` grows `10 -> 11/15`), and AST fact extraction lives in `crates/acdd-code/src/ast/visitor/contract_facts.rs` (`visitor/` grows `9 -> 10/15`).

## Quantified Baseline and Target

| Capability | Post-`CODE-004` Baseline | `CODE-005` Target |
|---|---|---|
| Untyped dynamic contracts (`Value`/`Any`/`any`), opaque library errors, `Option<bool>`/`as_str()` dispatch, compat shims | Requires manual repo-specific `.acdd/lint/` YAML rules | **4 zero-config `default: warn` rules** (`arch.contract.{dynamic_boundary,opaque_error_boundary,primitive_obsession}`, `arch.hygiene.compat_shim_rot`) across 21+ languages via `ContractPurityProfile` |
| Scattered ambient OS effects (`env`/`clock`/`process`/`fs_write`/`raw_db_open`), diamond root-loaders, repeated delimiter parsing, magic path literals | Undetected without custom YAML | **4 zero-config `CsrGraph`/corpus rules** (`arch.purity.{ambient_effect_scatter,nested_root_load}`, `arch.contract.repeated_string_parse`, `arch.hygiene.magic_path_scatter`) gated by repo size and entrypoint immunity |
| `acdd score --suggest-rules` synthesis | Emits `settings:` + 2 hardcoded `DEBLOAT-*` rules (`cycles`, `docs.`) | **Synthesizes validated `forbid_external_symbols` (with inferred `owner_paths`) & `forbid_calls` YAML drafts** directly from observed scatter findings |

## Tasks in this milestone

### task: language-profile-contract-tables-and-type-fidelity-rules

```yaml
task_ref: language-profile-contract-tables-and-type-fidelity-rules
target: "Add declarative ContractPurityProfile tables in languages/profile/contract_purity.rs, migrate remaining `match LanguageId::` tables out of spectrum/lint/arch/perf_io.rs and languages/manifests/{syntax_validation,semantic,projections}.rs onto declarative LanguageProfile metadata, add single-pass AST extraction in ast/visitor/contract_facts.rs, and register 4 built-in contract-fidelity & compat-shim rules under spectrum/lint/design_depth/contracts/ via CODE-004's single-point LintPass + LintRegistry::register(...)"
max_net_loc: 420
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/languages/profile/
  - crates/acdd-code/src/languages/programming/
  - crates/acdd-code/src/languages/manifests/
  - crates/acdd-code/src/ast/visitor/mod.rs
  - crates/acdd-code/src/ast/visitor/contract_facts.rs
  - crates/acdd-code/src/lint_contract/
  - crates/acdd-code/src/spectrum/lint/arch/perf_io.rs
  - crates/acdd-code/src/spectrum/lint/design_depth/mod.rs
  - crates/acdd-code/src/spectrum/lint/design_depth/contracts/
  - crates/acdd-code/src/spectrum/lint/runner/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Dynamic types (`Value`/`dyn Any`/`Any`/`any`/`unknown`/`interface{}`/`Object`), opaque error types, wire-codec deserializers, compat-shim attributes, and ambient capability tables live strictly in `ContractPurityProfile` per language pack.'
  - 'INV-ZERO-NOISE-CONTRACT-GUARDRAILS: `dynamic_boundary` exempts wire/codec deserialization functions, FFI, and tests; `opaque_error_boundary` exempts `FileRole::Entrypoint`, `Test`, and `BuildScript`; all 4 rules default to `severity: warn`.'
acceptance_criteria:
  - 'AC-1: `arch.contract.dynamic_boundary`, `arch.contract.opaque_error_boundary`, `arch.contract.primitive_obsession`, and `arch.hygiene.compat_shim_rot` register in `BuiltinRuleId`, evaluate cleanly over `AtomFacts` + `ContractPurityProfile`, and pass targeted unit tests with zero false positives on wire codecs and entrypoints.'
status: planned
subtasks:
  - subtask_ref: add-contract-purity-language-profiles-and-ast-facts
    title: "Add ContractPurityProfile tables across language packs and single-pass ast/visitor/contract_facts.rs extraction"
  - subtask_ref: implement-four-contract-fidelity-evaluators
    title: "Implement dynamic_boundary, opaque_error_boundary, primitive_obsession, and compat_shim_rot under spectrum/lint/design_depth/contracts/"
```

### task: csr-graph-effect-purity-and-scatter-rules

```yaml
task_ref: csr-graph-effect-purity-and-scatter-rules
target: "Implement 4 graph- and corpus-scoped purity/scatter built-in rules (ambient_effect_scatter, nested_root_load, repeated_string_parse, magic_path_scatter) over spectrum/csr.rs CsrGraph under spectrum/lint/design_depth/purity/ with repo-size and entrypoint fail-open guardrails"
max_net_loc: 380
contract_revision: 1
depends_on:
  - language-profile-contract-tables-and-type-fidelity-rules
tags:
  - default
scope:
  - crates/acdd-code/src/lint_contract/
  - crates/acdd-code/src/spectrum/lint/design_depth/mod.rs
  - crates/acdd-code/src/spectrum/lint/design_depth/purity/
  - crates/acdd-code/src/spectrum/lint/registry.rs
invariants:
  - 'INV-ZERO-NOISE-CONTRACT-GUARDRAILS: `ambient_effect_scatter`, `repeated_string_parse`, and `magic_path_scatter` activate only when `prod_files >= 10` across `>= 3` distinct modules (`>= 4` for magic paths) while exempting `FileRole::Entrypoint`, `Test`, and `BuildScript`; `nested_root_load` fires strictly on proven diamond-reload paths in `CsrGraph`.'
acceptance_criteria:
  - 'AC-1: All 4 purity/scatter rules evaluate over `CsrGraph` and persisted AST facts without re-parsing source text, flag multi-module ambient `env`/`clock`/`process`/`fs_write`/`raw_db_open` scatter and diamond config reloads, and produce zero findings on entrypoints and small (<10 file) repositories.'
status: planned
subtasks:
  - subtask_ref: implement-ambient-scatter-and-diamond-loader-rules
    title: "Implement ambient_effect_scatter and nested_root_load over CsrGraph in spectrum/lint/design_depth/purity/"
  - subtask_ref: implement-repeated-string-parse-and-magic-path-scatter
    title: "Implement repeated_string_parse and magic_path_scatter with module-count thresholds and canonical-constant exemptions"
```

### task: score-integration-and-smart-rule-synthesis

```yaml
task_ref: score-integration-and-smart-rule-synthesis
target: "Map the 8 new built-in rules onto existing 7-axis ScoreAxisId buckets, expose score cleanly as a Spectrum DomainProvider extension requiring [code, lint] (score.gate, score.delta, score.suggest_rules per ADR 0023), extend score_suggest.rs to synthesize validated forbid_external_symbols/forbid_calls YAML drafts with inferred owner_paths, and add full fail/pass/skip eval fixtures in catalog/contract_purity_examples.rs (exact 15/15 cap) plus integration tests"
max_net_loc: 340
contract_revision: 1
depends_on:
  - csr-graph-effect-purity-and-scatter-rules
tags:
  - default
scope:
  - crates/acdd-code/src/spectrum/analyze/score/
  - crates/acdd-code/src/spectrum/analyze/score_suggest.rs
  - crates/acdd-code/src/spectrum/lint/catalog/mod.rs
  - crates/acdd-code/src/spectrum/lint/catalog/embedded_examples.rs
  - crates/acdd-code/src/spectrum/lint/catalog/contract_purity_examples.rs
  - crates/acdd-code/tests/query_context.rs
  - crates/acdd-code/tests/query_context/contract_purity/
invariants:
  - 'INV-SCORE-AND-SMART-SUGGEST-PARITY: Existing 7-axis `ScoreAxisId` enum and `ScoreDelta` compatibility remain intact; every synthesized `ArchRuleSpec` passes `ArchRuleSpec::validate` and names the highest-concentration module as candidate `owner_paths`.'
acceptance_criteria:
  - 'AC-1: `acdd-code lint eval` passes `fail`/`pass`/`skip` fixtures for all 8 rules across Rust, Python, TypeScript, and Go.'
  - 'AC-2: `acdd-code query analyze --mode score --suggest-rules` reflects contract/purity penalties in `Scorecard` and emits validated `forbid_external_symbols` / `forbid_calls` / `settings:` proposals in table-driven integration tests.'
status: planned
subtasks:
  - subtask_ref: wire-score-axes-and-smart-rule-synthesis
    title: "Map all 8 rules onto 7-axis Scorecard buckets and synthesize validated forbid_external_symbols/forbid_calls drafts in score_suggest.rs, including >=97.5% near-pure asymmetric layer/module laws and deviant call-site proposals"
  - subtask_ref: add-eval-fixtures-and-contract-purity-tests
    title: "Add multi-language fail/pass/skip eval fixtures in catalog/contract_purity_examples.rs and query_context integration matrices"
```

### task: control-corpus-zero-noise-calibration-and-docs

```yaml
task_ref: control-corpus-zero-noise-calibration-and-docs
target: "Append the score extension (requires: [code, lint]; score.gate, score.delta, score.suggest_rules + score: config_schema) into acdd-code describe-manifest BinaryManifestBundle ([code, lint, map, score] in crates/acdd-code/src/cli/) per ADR 0023, calibrate thresholds across all 7+1 control repositories in scripts/live-corpus/manifest.json proving zero false-positive spikes, rewrite crates/acdd-code/AGENTS.md under final 6-stage Optical Crystallography + ADR 0023 Class 3 BinaryManifestBundle, and update docs/reference/{lint-rule-recipes,acdd}.md"
max_net_loc: 200
contract_revision: 2
depends_on:
  - score-integration-and-smart-rule-synthesis
tags:
  - default
scope:
  - crates/acdd-code/AGENTS.md
  - crates/acdd-code/src/cli/
  - scripts/live-corpus/manifest.json
  - docs/reference/lint-rule-recipes.md
  - docs/reference/acdd.md
invariants:
  - 'INV-ZERO-NOISE-CONTRACT-GUARDRAILS: Control-repository verification confirms zero engine-induced false-positive spikes and preserves `100.00 / Grade A` on `contextunity-acdd`.'
acceptance_criteria:
  - 'AC-3: `./scripts/verify-live-corpus.sh`, `acdd-code lint eval`, `acdd docs check`, and `acdd validate` all pass with updated `scripts/live-corpus/manifest.json` bounds and synchronized rule-catalog documentation.'
status: planned
subtasks:
  - subtask_ref: calibrate-and-ratchet-corpus-with-contract-purity-rules
    title: "Run ./scripts/verify-live-corpus.sh across all 7+1 control repos and update scripts/live-corpus/manifest.json bounds"
  - subtask_ref: document-contract-purity-rules-and-smart-suggest
    title: "Document all 8 built-in contract/purity rules and smart --suggest-rules synthesis in docs/reference/{lint-rule-recipes,acdd}.md"
```
