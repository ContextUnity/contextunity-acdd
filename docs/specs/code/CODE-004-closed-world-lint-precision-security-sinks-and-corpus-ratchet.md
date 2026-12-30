---
id: CODE-004-closed-world-lint-precision-security-sinks-and-corpus-ratchet
title: "Unified ClosedWorldPrecondition lint precision, structural field-read liveness, Type-2 constant/sibling clones, template security sinks, and full control-repository audit ratchet"
spec: contract
status: planned
track: code
binary: acdd-code
release: "v0.10"
supersedes:
  - LN-011-unread-config-fields-constant-clones-and-template-security-lint
  - LN-012-lint-precision-bench-style-visibility-and-polymorphic-guards
depends_on:
  - CODE-003-unified-bond-linker-imports-receivers-and-entrypoints
  - CORE-004-wave3-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-code/AGENTS.md
  - crates/acdd-code/src/ast/visitor/
  - crates/acdd-code/src/languages/
  - crates/acdd-code/src/lint_contract/
  - crates/acdd-code/src/store/symbols/inspect.rs
  - crates/acdd-code/src/store/reader/inspect.rs
  - crates/acdd-code/src/spectrum/lint/
  - crates/acdd-code/src/spectrum/traversal/
  - crates/acdd-code/tests/
  - scripts/verify-live-corpus.sh
  - scripts/live-corpus/manifest.json
  - docs/reference/lint-rule-recipes.md
  - docs/reference/languages.md
  - docs/reference/acdd.md
  - docs/reference/configuration.md
  - website/
invariants:
  - 'INV-CLOSED-WORLD-PRECONDITIONS: All eight closed-world rules (`unused_public_api`, `over_wide_visibility`, `dead_tails`, `signature_homonym`, `intra_crate_type_homonym`, `pass_through`, `test_only_param`, `test_without_production_path`) evaluate one shared `ClosedWorldPrecondition` contract (defined in `lint_contract/`/`semantic/` so `store/` never imports `spectrum/` upward, honoring the local/1-hop `Poisoned / AnalysisGap` bit from `BestEffort` parse-gap spans, opaque unexpanded macros, and `FlowOverflowSummary` without transitive call-graph poisoning, `ProgramUnitLinkage::Importable`, shareable link namespaces, `ProfileFlags::NO_TYPE_NAMESPACE`, and `FileRole::is_test_only()` / `!is_bench()`) and emit typed top-level skip reasons in `store/symbols/inspect.rs` and `store/reader/inspect.rs` (preserved by `CompactRootDto` `#[serde(flatten)]` and rendered via `src/format/traversal.rs::render_explain`''s `render_markdown_fields` fallback, yielding identical JSON and Markdown output without modifying root `src/`).'
  - 'INV-DESIGN-DEPTH-AND-LIVENESS-PRECISION: `over_wide_visibility` distinguishes unreachable cross-boundary callers consistently with `code_map_explain`, Python `is_language_hook` covers the closed Data Model dunder table (keeping `__not_a_dunder__` flagged), `pass_through` fails open on unresolved sibling calls, `test_only_param` fails open per parameter via `CallSite::passes` on `UnresolvedReceiverType`/`Ambiguous` prod calls while exempting `CallableRole::ContractImplementation` and `CallableRole::ExternalOverride`, and structural field-read edges feed `unread_field` and `unused_param` with destructuring, outbound `Serialize`/ORM serialization, and contract-override exemptions (explicitly distinguishing outbound `Serialize` external reads from `Deserialize`-only inbound config/input structs where deserialization is a write and unread fields remain flagged).'
  - 'INV-CLONE-AND-TEMPLATE-SECURITY-DECLARATIVE: `duplicates` extends one Type-2 alpha-normalized structural fingerprint engine to non-callable literal containers and sibling callables (leaving isolated HTML `duplicates.*` unchanged), while `syntax.inline_template_script` (server-rendered templates proven by syntax/profile/`template_roots`, `on*=`, and `javascript:` triggers, exempting `application/json`) and `syntax.unescaped_html_sink` (`FrameworkManifest` `raw_html_sinks`) carry zero hardcoded framework names in Rust.'
acceptance_criteria:
  - 'AC-1: GIVEN `FileRole::Bench`, inline `#[cfg(test)]` in `Production`, CSS/HTML/YAML/TOML/JSON vs `.proto`/Vue `<script>`, standalone scripts, isolated HTML `<script>` apps, dead cross-file callers, Python dunders vs `__not_a_dunder__`, `ContractImplementation`/`ExternalOverride`, and `ChromaCollection.get` polymorphic calls, WHEN linted and inspected via `code_map_explain`, THEN false positives drop to `0`, all 8 closed-world rules emit identical skip reasons in JSON and Markdown, and true/retained defects stay flagged.'
  - 'AC-2: GIVEN unread struct/config fields (including `Deserialize`-only inbound config/DTO structs whose fields are written by deserialization but never read) and non-contract parameters (vs destructured/outbound-`Serialize`/ORM/override fields), duplicated `Constant`/`Variable` literal tables and alpha-renamed sibling callables, static HTML games vs server-rendered templates, and non-literal arguments reaching `raw_html_sinks`, WHEN `acdd-code lint --categories all` and `acdd-code lint eval` run, THEN every rule passes its `fail` / `pass` / `skip` fixtures with `0` findings on static HTML, `CONFIG_DATA`, `Generated`, and outbound-DTO/contract exemptions while flagging unread `Deserialize`-only config fields.'
  - 'AC-3: GIVEN the completed `CODE-001..CODE-004` engine, WHEN `./scripts/verify-live-corpus.sh` runs across all 7 pinned control repositories (`contextunity`, `grid-view-spec`, `contextunity-ext-commerce`, `contextunity-erp`, `traverse-pim`, `mempalace`, `omarchy`) plus `contextunity-acdd`, THEN every repository passes with `0` engine-induced false positives, `100%` `retained_defects` canary survival, tightly ratcheted `scripts/live-corpus/manifest.json` bounds, and green `acdd docs check`, `acdd validate`, and `./website/build.sh --check`.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# CODE-004: Unified `ClosedWorldPrecondition` lint precision, structural field-read liveness, Type-2 constant/sibling clones, template security sinks, and full control-repository audit ratchet

`CODE-004` completes the prioritized `acdd-code` refactor spine ([ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md), superseding `LN-011` and `LN-012`) cleanly inside `crates/acdd-core/src/`, `crates/acdd-code/` (disjoint from `GW-003`'s `cli/provider/`), `scripts/`, targeted `docs/reference/` pages, and `website/` so Wave 4 runs cleanly in parallel with `GW-003` and `UI-002`.

## Supersedes

| Retired Spec ID | Disposition in `CODE-004` |
|---|---|
| `LN-011-unread-config-fields-constant-clones-and-template-security-lint` | Structural field-read liveness (`unread_field`, `unused_param`), Type-2 alpha-normalized container/sibling clones, and declarative `syntax.inline_template_script` / `syntax.unescaped_html_sink` |
| `LN-012-lint-precision-bench-style-visibility-and-polymorphic-guards` | `FileRole::is_test_only()` / `is_bench()`, `ProfileFlags::NO_TYPE_NAMESPACE`, `ClosedWorldPrecondition` + `code_map_explain` parity, `over_wide_visibility` clarity, Python dunders, and per-param `CallSite::passes` fail-open |

## Quantified Baseline and Target

- Omarchy standalone-script `over_wide_visibility` (`~188` FPs), MemPalace script `over_wide_visibility` (`~113` FPs), Omarchy isolated HTML `<script>` `signature_homonym` (`137+` FPs), CSS `:root`/pseudo-element `intra_crate_type_homonym` FPs, and `benchmarks/` test-rule FPs: **`0` false positives** via `ClosedWorldPrecondition`.
- Built-in rule eval coverage (`acdd-code lint eval`): **100% of built-in rules** verified on `fail` / `pass` / `skip` multi-file fixtures.
- Control-repository verification (`scripts/live-corpus/manifest.json`): all 7 pinned repos + `contextunity-acdd` (`100.00 / Grade A`, `0` errors, `0` warnings, `0` partial rules) ratcheted to tight post-refactor ceilings with `100%` `retained_defects` survival.

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0017](../../adr/0017-call-site-facts-from-profile-declared-syntax.md) | `pass_through` and `test_only_param` join persisted `call_sites` and `edge_occurrences` without re-reading raw source text. |
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | Lint contracts, evaluators, and explain DTOs stay inside `crates/acdd-code`; `CODE-004` keeps root `src/` untouched during Wave 4. |
| [ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md) | Closed-world lints consume `ValenceShell` `ProgramUnitLinkage`, `errors.end_line` parse-gap spans, and shared `ClosedWorldPrecondition` contracts surfaced identically in `code_map_explain`. |

## Tasks in this milestone

### task: lint-pass-registry-and-domain-split

```yaml
task_ref: lint-pass-registry-and-domain-split
target: "Introduce a single-point `LintPass` trait (`descriptor`, `required_inputs: LintInputs`, `run(&self, cx: &mut LintCx)`) and `LintRegistry::register(...)` extension entry point in `crates/acdd-code/src/spectrum/lint/runner/` (compatible with ADR 0023 Plane-1/Plane-2 extensions without modifying `BuiltinRuleId` for external passes), add `STALE_LINT_RULE_PATH` validation in `lint_contract/` / `acdd-code lint eval` flagging non-wildcard literal file paths (`path/to/foo.rs`) in `.acdd/lint/*.yaml` `from.paths` that no longer exist on disk when a sibling directory module (`path/to/foo/`) exists (ignoring reserved future-crate prefixes whose crate root does not exist yet), and reorganize `spectrum/lint/hygiene/` into data-domain submodules (`ast/`, `graph/`, `diff/`, alongside `arch/` and `docs/`)"
max_net_loc: 380
contract_revision: 2
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/AGENTS.md
  - crates/acdd-code/src/lint_contract/
  - crates/acdd-code/src/spectrum/lint/
  - crates/acdd-code/tests/core/
invariants:
  - 'INV-LINT-PASS-SINGLE-REGISTRATION: Built-in and extension lint passes register through one `LintPass` + `LintRegistry::register(...)` seam declaring `LintInputs` preconditions, `lint_contract/` / `acdd-code lint eval` fails closed with `STALE_LINT_RULE_PATH` on literal `foo.rs` rule paths superseded by a `foo/` directory module, and `spectrum/lint/` is organized by data domain (`ast/`, `graph/`, `diff/`, `arch/`, `docs/`) with zero `hygiene/` dumping-ground spillover.'
acceptance_criteria:
  - 'AC-0: Adding or registering a custom `LintPass` via `LintRegistry::register(...)` runs through the same live lint and `acdd-code lint eval` pipeline as built-in passes, declares its `LintInputs`, detects stale literal `foo.rs -> foo/` paths in `.acdd/lint/*.yaml` via `STALE_LINT_RULE_PATH` without false positives on uncreated future crates, and passes all existing built-in lint tests with zero behavioral regressions.'
status: planned
subtasks:
  - subtask_ref: define-lint-pass-trait-and-registry-register
    title: "Define LintPass trait, LintInputs preconditions, LintRegistry::register(...), and STALE_LINT_RULE_PATH directory-split guard in lint_contract/ and spectrum/lint/runner/"
  - subtask_ref: reorganize-hygiene-into-ast-graph-diff-domains
    title: "Reorganize spectrum/lint/hygiene/ into ast/, graph/, and diff/ data-domain modules and update crates/acdd-code/AGENTS.md"
```

### task: file-role-bench-and-closed-world-precondition-contract

```yaml
task_ref: file-role-bench-and-closed-world-precondition-contract
target: "Add FileRole::is_test_only()/is_bench() helpers (alongside existing FileRole::Bench in crates/acdd-core/src/contracts/facts.rs) and ProfileFlags::NO_TYPE_NAMESPACE, migrate test-rule evaluators (ast/graph/diff evaluators and design_depth/common.rs; syntax/mod.rs finishes in Task 4), wire the local/1-hop Poisoned/AnalysisGap bit (never transitively across callers) into unified ClosedWorldPrecondition across closed-world rules and code_map_explain DTOs in store/{symbols,reader}/inspect.rs (rendered via CompactRootDto flatten fallback without modifying root src/), and clarify unreachable cross-boundary over_wide_visibility messages"
max_net_loc: 420
contract_revision: 2
depends_on:
  - lint-pass-registry-and-domain-split
tags:
  - default
scope:
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-code/src/languages/profile/language_profile.rs
  - crates/acdd-code/src/languages/markup/
  - crates/acdd-code/src/lint_contract/mod.rs
  - crates/acdd-code/src/lint_contract/precondition.rs
  - crates/acdd-code/src/store/symbols/inspect.rs
  - crates/acdd-code/src/store/reader/inspect.rs
  - crates/acdd-code/src/spectrum/lint/types/mod.rs
  - crates/acdd-code/src/spectrum/lint/design_depth/common.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/unused_public_api/
  - crates/acdd-code/src/spectrum/lint/hygiene/dead_tails.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/production_paths.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/test_strength.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/unresolved_imports.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/integrity_rules.rs
  - crates/acdd-code/src/spectrum/lint/catalog/hardening_examples.rs
  - crates/acdd-code/tests/query_context.rs
  - crates/acdd-code/tests/query_context/closed_world/
invariants:
  - 'INV-CLOSED-WORLD-PRECONDITIONS: All closed-world hygiene evaluators and `store/{symbols,reader}/inspect.rs` read one Stage-0 `ClosedWorldPrecondition` contract in `crates/acdd-code/src/lint_contract/precondition.rs` (zero upward `store -> spectrum` imports; keeping `spectrum/lint/` and `spectrum/lint/hygiene/` `<= 15`) and emit identical typed skip reasons in `code_map_explain` JSON and Markdown.'
acceptance_criteria:
  - 'AC-1: `FileRole::Bench` never triggers test rules while inline `#[cfg(test)]` in `Production` remains checked; `production_paths.rs` recognizes `CARGO_BIN_EXE_*` / `Command::new` subprocess invocations in binary-only Cargo crates without false `test_without_production_path` hits; CSS/HTML/YAML/TOML/JSON homonyms, standalone scripts, and isolated HTML `<script>` pages emit `0` FPs; `over_wide_visibility` matches `code_map_explain`; and all skip reasons agree in JSON and Markdown.'
status: planned
subtasks:
  - subtask_ref: implement-bench-role-no-type-namespace-and-precondition
    title: "Add FileRole::is_test_only()/is_bench(), ProfileFlags::NO_TYPE_NAMESPACE, binary-crate CARGO_BIN_EXE_*/Command::new recognition in production_paths.rs, and Stage-0 ClosedWorldPrecondition in lint_contract/precondition.rs"
  - subtask_ref: wire-explain-parity-and-over-wide-visibility-messages
    title: "Surface typed ClosedWorldPrecondition skip reasons in store/symbols/inspect.rs and store/reader/inspect.rs and align over_wide_visibility diagnostics"
```

### task: type2-container-and-sibling-clone-fingerprints

```yaml
task_ref: type2-container-and-sibling-clone-fingerprints
target: "Extend spectrum/traversal/duplicates/ with Type-2 alpha-normalized structural fingerprints covering non-callable literal containers and alpha-renamed sibling callables while keeping isolated HTML duplicates.* unchanged"
max_net_loc: 380
contract_revision: 1
depends_on:
  - file-role-bench-and-closed-world-precondition-contract
tags:
  - default
scope:
  - crates/acdd-code/src/spectrum/traversal/duplicates/
  - crates/acdd-code/src/spectrum/lint/duplicates.rs
  - crates/acdd-code/tests/query_context.rs
  - crates/acdd-code/tests/query_context/duplicates/
invariants:
  - 'INV-CLONE-AND-TEMPLATE-SECURITY-DECLARATIVE: One Type-2 alpha-normalized structural fingerprint engine covers literal containers and sibling callables without mutating isolated HTML `duplicates.*` behavior.'
acceptance_criteria:
  - 'AC-2: Duplicated `Constant`/`Variable` literal tables and alpha-renamed sibling callables trigger cleanly while `CONFIG_DATA`, `Generated`, `FileRole::Bench`, isolated HTML pages, `duplicates.similar` pairs over incompatible external parameter types (e.g. `serde_json::Value` vs `serde_yaml::Value`), and `< 15`-line local helpers across separate Cargo `tests/*.rs` binaries emit `0` false positives.'
status: planned
subtasks:
  - subtask_ref: extend-type2-fingerprints-to-containers-and-siblings
    title: "Extend alpha-normalized Type-2 fingerprinting in spectrum/traversal/duplicates/ and duplicates.rs to literal containers and sibling callables, guarding incompatible external parameter types, FileRole::Bench, and <15-line cross-binary test helpers"
  - subtask_ref: verify-clone-exemptions-and-html-stability
    title: "Add CONFIG_DATA, Generated, FileRole::Bench, incompatible-external-type, cross-binary test-helper, and isolated HTML preservation tests in tests/query_context/duplicates/"
```

### task: declarative-template-security-sinks

```yaml
task_ref: declarative-template-security-sinks
target: "Add declarative raw_html_sinks and template_roots in languages/manifests/ (edit existing files only — manifests/ sits at 15/15 wide_directory cap) plus single-pass template_sinks extraction and syntax.inline_template_script / syntax.unescaped_html_sink rules"
max_net_loc: 400
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/lint_contract/closed_enums.rs
  - crates/acdd-code/src/lint_contract/metadata.rs
  - crates/acdd-code/src/lint_contract/settings/decl.rs
  - crates/acdd-code/src/ast/visitor/template_sinks.rs
  - crates/acdd-code/src/ast/visitor/mod.rs
  - crates/acdd-code/src/languages/manifests/
  - crates/acdd-code/src/spectrum/lint/syntax/
  - crates/acdd-code/src/spectrum/lint/registry.rs
  - crates/acdd-code/src/spectrum/lint/catalog/mod.rs
  - crates/acdd-code/src/spectrum/lint/catalog/embedded_examples.rs
  - crates/acdd-code/src/spectrum/lint/catalog/security_examples.rs
  - crates/acdd-code/tests/languages.rs
  - crates/acdd-code/tests/languages/template_sinks/
invariants:
  - 'INV-CLONE-AND-TEMPLATE-SECURITY-DECLARATIVE: `syntax.inline_template_script` (server-rendered templates proven by syntax/profile/`template_roots`, `on*=`, and `javascript:`, exempting `application/json`) and `syntax.unescaped_html_sink` (`raw_html_sinks`) contain zero hardcoded framework names in Rust.'
acceptance_criteria:
  - 'AC-2: Both rules pass `acdd-code lint eval` (`fail`/`pass`/`skip`), emit `0` findings on static HTML apps, `Generated` files, and `application/json` script tags, and fire on server-rendered inline scripts, `on*=`/`javascript:`, and non-literal raw HTML sinks.'
status: planned
subtasks:
  - subtask_ref: extract-template-sinks-and-declare-manifest-roots
    title: "Declare raw_html_sinks and template_roots in languages/manifests/ and extract sink facts in ast/visitor/template_sinks.rs"
  - subtask_ref: implement-inline-script-and-html-sink-rules
    title: "Add syntax.inline_template_script and syntax.unescaped_html_sink with fail/pass/skip eval fixtures"
```

### task: python-dunders-pass-through-and-per-param-fail-open

```yaml
task_ref: python-dunders-pass-through-and-per-param-fail-open
target: "Wire ClosedWorldPrecondition into signature_homonym and intra_crate_type_homonym, complete closed Python Data Model dunders in languages/programming/python/ (edit existing files only — python/ sits at 15/15 wide_directory cap; retaining __not_a_dunder__ negatives), finish FileRole::is_test_only() in syntax/mod.rs, add unresolved-sibling pass_through fail-open, and implement per-parameter CallSite::passes fail-open in test_only_param"
max_net_loc: 380
contract_revision: 1
depends_on:
  - file-role-bench-and-closed-world-precondition-contract
  - type2-container-and-sibling-clone-fingerprints
  - declarative-template-security-sinks
tags:
  - default
scope:
  - crates/acdd-code/src/languages/programming/python/
  - crates/acdd-code/src/spectrum/lint/design_depth/
  - crates/acdd-code/src/spectrum/lint/duplicates.rs
  - crates/acdd-code/src/spectrum/lint/syntax/mod.rs
  - crates/acdd-code/tests/languages.rs
  - crates/acdd-code/tests/languages/python_dunders/
invariants:
  - 'INV-DESIGN-DEPTH-AND-LIVENESS-PRECISION: `test_only_param` exempts `CallableRole::ContractImplementation` / `ExternalOverride` and suppresses only parameters passed (or with unknown args) by an unresolved/ambiguous prod call; `__not_a_dunder__` remains flagged.'
acceptance_criteria:
  - 'AC-1: Python Data Model dunder fixtures and retained negatives pass; `pass_through` fails open on unresolved sibling calls; `ChromaCollection.get` per-parameter fail-open suppresses only polymorphic-passed params; and `signature_homonym` + `intra_crate_type_homonym` honor `ClosedWorldPrecondition`.'
status: planned
subtasks:
  - subtask_ref: wire-homonym-preconditions-and-python-dunders
    title: "Wire ClosedWorldPrecondition into signature_homonym/intra_crate_type_homonym and complete Python Data Model dunders"
  - subtask_ref: implement-pass-through-and-per-param-test-only-fail-open
    title: "Add unresolved-sibling pass_through fail-open and per-parameter CallSite::passes / ContractImplementation fail-open in test_only_param"
```

### task: structural-field-read-liveness-and-unread-rules

```yaml
task_ref: structural-field-read-liveness-and-unread-rules
target: "Extract single-pass structural field-read edges into unified Liveness executed over spectrum/csr.rs CsrGraph and add unread_field and unused_param rules (reaching exact 15/15 wide_directory cap in spectrum/lint/hygiene/) with destructuring, outbound Serialize/ORM serialization (flagging unread Deserialize-only config/input fields where deserialization is a write, not a read), CallableRole, FrameworkManifest, and Protocol/interface fail-open exemptions"
max_net_loc: 420
contract_revision: 1
depends_on:
  - type2-container-and-sibling-clone-fingerprints
  - declarative-template-security-sinks
tags:
  - default
scope:
  - crates/acdd-code/src/lint_contract/
  - crates/acdd-code/src/ast/visitor/mod.rs
  - crates/acdd-code/src/ast/visitor/field_reads.rs
  - crates/acdd-code/src/ast/visitor/integrity_facts.rs
  - crates/acdd-code/src/spectrum/traversal/liveness/
  - crates/acdd-code/src/spectrum/lint/hygiene/unread_field.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/unused_param.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/mod.rs
  - crates/acdd-code/src/spectrum/lint/registry.rs
  - crates/acdd-code/src/spectrum/lint/catalog/mod.rs
  - crates/acdd-code/src/spectrum/lint/catalog/embedded_examples.rs
  - crates/acdd-code/src/spectrum/lint/catalog/unread_examples.rs
  - crates/acdd-code/tests/query_context.rs
  - crates/acdd-code/tests/query_context/unread_surfaces/
invariants:
  - 'INV-DESIGN-DEPTH-AND-LIVENESS-PRECISION: `unread_field` and `unused_param` consume unified `Liveness` structural field-read edges, fail open on destructuring, outbound `Serialize`/ORM serialization, `CallableRole` / `FrameworkManifest`, and `Protocol`/`interface` overrides, and flag unread fields on `Deserialize`-only inbound config/input structs where deserialization writes without reading.'
acceptance_criteria:
  - 'AC-2: `unread_field` and `unused_param` pass `acdd-code lint eval` (`fail`/`pass`/`skip`) with `0` false positives on destructured, outbound-`Serialize` DTO, ORM, or interface-overridden items while flagging unread `Deserialize`-only config fields.'
status: planned
subtasks:
  - subtask_ref: emit-structural-field-read-liveness-edges
    title: "Extract field_reads facts in ast/visitor/field_reads.rs and propagate structural field-read edges in spectrum/traversal/liveness/ over CsrGraph"
  - subtask_ref: implement-unread-field-and-unused-param-rules
    title: "Add unread_field and unused_param evaluators with destructuring, serde/ORM, and contract-override exemptions plus eval fixtures"
```

### task: multihop-loop-lock-io-hazards-and-sink-manifests

```yaml
task_ref: multihop-loop-lock-io-hazards-and-sink-manifests
target: "Extend perf.no_io_in_loop to 2..=6 hop transitive call chains from loops and lock guards into I/O/DB/HTTP sinks over CsrGraph and expand declarative ORM/HTTP/queue I/O sink tables in framework manifests"
max_net_loc: 260
contract_revision: 1
depends_on:
  - lint-pass-registry-and-domain-split
tags:
  - default
scope:
  - crates/acdd-code/src/spectrum/lint/
  - crates/acdd-code/src/languages/manifests/
  - crates/acdd-code/tests/query_context.rs
invariants:
  - 'INV-CLOSED-WORLD-SINGLE-PRECONDITION: Transitive loop/lock I/O detection bounds traversal to 2..=6 hops over CsrGraph and fails open cleanly on Poisoned/AnalysisGap call sites.'
acceptance_criteria:
  - 'AC-2: Multi-hop loop/lock I/O hazards pass acdd-code lint eval (fail/pass/skip) across Rust, Python, TypeScript, and Go.'
status: planned
subtasks:
  - subtask_ref: extend-multihop-loop-lock-io-and-sink-manifests
    title: "Add 2..=6 hop transitive loop/lock-guard I/O traversal over CsrGraph and expand declarative ORM/HTTP/queue sink tables in manifests/"
```

### task: control-repo-comprehensive-verification-and-ratchet

```yaml
task_ref: control-repo-comprehensive-verification-and-ratchet
target: "Audit all 7+1 control repositories across the completed CODE-001..CODE-004 engine, ratchet scripts/live-corpus/manifest.json bounds, rewrite crates/acdd-code/AGENTS.md for ClosedWorldPrecondition, Poisoned/AnalysisGap, and CsrGraph liveness per ADR 0022 + ADR 0023, and synchronize docs/reference/ and website/"
max_net_loc: 200
contract_revision: 1
depends_on:
  - type2-container-and-sibling-clone-fingerprints
  - python-dunders-pass-through-and-per-param-fail-open
  - structural-field-read-liveness-and-unread-rules
  - multihop-loop-lock-io-hazards-and-sink-manifests
tags:
  - default
scope:
  - crates/acdd-code/AGENTS.md
  - scripts/verify-live-corpus.sh
  - scripts/live-corpus/manifest.json
  - docs/reference/lint-rule-recipes.md
  - docs/reference/languages.md
  - docs/reference/acdd.md
  - docs/reference/configuration.md
  - website/
invariants:
  - 'INV-LIVE-CORPUS-VERIFIED-RATCHET: `scripts/live-corpus/manifest.json` enforces tightened `max_errors`, `max_warnings`, `min_score`, resolution-health, and `0` `partial_rules` across all 7+1 control repositories while preserving 100% of `retained_defects` canaries.'
acceptance_criteria:
  - 'AC-3: `./scripts/verify-live-corpus.sh` passes across all 7 pinned control repositories + `contextunity-acdd` (`100.00 / Grade A`, `0` errors, `0` warnings) with `/tmp` `BEFORE == AFTER`, and `acdd-code lint eval`, `acdd docs check`, `acdd validate`, and `./website/build.sh --check` pass.'
status: planned
subtasks:
  - subtask_ref: audit-and-ratchet-control-corpus
    title: "Verify zero engine-induced FPs and 100% canary survival across all 7+1 control repos and ratchet scripts/live-corpus/manifest.json"
  - subtask_ref: reconcile-rule-catalog-docs-and-website
    title: "Update docs/reference/ rule catalog, configuration, and website/ pages and verify ./website/build.sh --check"
```
