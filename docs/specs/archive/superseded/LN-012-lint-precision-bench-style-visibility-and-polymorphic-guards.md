---
id: LN-012-lint-precision-bench-style-visibility-and-polymorphic-guards
title: "Lint rule precision: closed-world preconditions, bench/style guards, linkage-scoped visibility/homonyms, and per-parameter polymorphic fail-open"
spec: contract
status: cancelled
cancellation_reason: "superseded by CODE-004"
depends_on:
  - LS-018-structural-interface-and-protocol-satisfaction
  - LN-009-framework-convention-facts-for-lint-rules
  - LS-019-parser-runtime-ffi-modules-guarded-imports-and-entrypoints
  - LS-023-program-units-entry-roots-and-escaping-callables
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-lint/src/
  - crates/acdd-index/src/languages/profile/language_profile.rs
  - crates/acdd-index/src/languages/markup/
  - crates/acdd-index/src/languages/programming/python/
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/symbols/inspect.rs
  - crates/acdd-index/src/db/lint/syntax/
  - crates/acdd-index/src/db/lint/duplicates.rs
  - crates/acdd-index/src/db/lint/hygiene/dead_tails.rs
  - crates/acdd-index/src/db/lint/hygiene/unused_public_api/
  - crates/acdd-index/src/db/lint/hygiene/production_paths.rs
  - crates/acdd-index/src/db/lint/hygiene/test_strength.rs
  - crates/acdd-index/src/db/lint/hygiene/integrity_rules.rs
  - crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs
  - crates/acdd-index/src/db/lint/design_depth/
  - crates/acdd-index/src/db/lint/catalog/
  - src/format/
  - scripts/
  - tests/query_context/
  - tests/languages/
  - docs/reference/configuration.md
  - docs/reference/languages.md
  - ROADMAP.md
  - docs/milestones/LN-012-lint-precision-bench-style-visibility-and-polymorphic-guards.md
invariants:
  - 'INV-CLOSED-WORLD-PRECONDITIONS: All eight built-in rules asserting absence (`dead_tails`, `unused_public_api`, `over_wide_visibility`, `test_without_production_path`, `signature_homonym`, `intra_crate_type_homonym`, `pass_through`, `test_only_param`) declare their closed-world preconditions in a unified typed contract evaluated by one shared helper (absorbing `LS-021` parse-gap fail-open); unmet preconditions skip the symbol with a typed reason surfaced identically in `code_map_explain` (`db/symbols/inspect.rs` and `src/format/` Markdown rendering).'
  - 'INV-FILE-ROLE-BENCH-SEPARATE: Persisted node `is_test` stays unchanged (preserving production metrics and zero reindexing); file-level `syntax.test_file_lines_exceeded` checks `FileRole::is_test_only()` (`FileRole::Test`), while node-level test-suite rules (`syntax.test_function_lines_exceeded`, `syntax.test_without_production_path`, `syntax.test_without_assertion`, `syntax.weakened_assertion`) exclude `FileRole::Bench` (`!role.is_bench()`) so benchmark files never fire test-suite rules AND inline `#[cfg(test)]` tests inside `FileRole::Production` (`src/lib.rs`) remain fully checked.'
  - 'INV-TYPE-HOMONYM-PROGRAMMING-ONLY: `syntax.intra_crate_type_homonym` checks only profiles without `ProfileFlags::NO_TYPE_NAMESPACE` (set on CSS, HTML, YAML, TOML, JSON — explicitly NOT on `.proto` or Vue `<script>` classes) with zero hardcoded language names in generic lint code (`INV-SHARED-CODE-LANGUAGE-FREE`).'
  - 'INV-OVER-WIDE-DIAGNOSTIC-HONEST: `arch.design_depth.over_wide_visibility` and `unused_public_api` require `ProgramUnitLinkage::Importable` (building on `LS-023` to eliminate standalone script FPs across Python/Bash/JS), preserve `tests/languages/visibility.rs:81` on importable modules (`dead_consumers` does not justify public visibility), AND distinguish `"has no live consumer outside its own file/package"` when unreachable cross-boundary callers exist so diagnostics never contradict `code_map_explain`.'
  - 'INV-DESIGN-DEPTH-PER-PARAM-FAIL-OPEN: `arch.design_depth.pass_through` fails open when unresolved sibling call sites accompany a resolved delegation (extending `LN-009` external/`Mutates` checks), and `arch.design_depth.test_only_param` exempts `CallableRole::ContractImplementation` / `ExternalOverride` methods and fails open PER PARAMETER only when a production `UnresolvedReceiverType` or `CoverageStatus::Ambiguous` same-name call site passes that parameter (`CallSite::passes(idx, name)`) or has unknown/unrecorded arguments.'
  - 'INV-PYTHON-DATA-MODEL-HOOKS-COMPLETE: `Python::is_language_hook` (introduced in `LN-009`) covers the complete closed standard Python Data Model dunder protocol table (pickle/copy `__setstate__`/`__getstate__`/`__reduce__`/`__reduce_ex__`, descriptor `__set_name__`/`__get__`/`__set__`/`__delete__`, `__init_subclass__`/`__class_getitem__`, context/attribute/comparison/container hooks), excluding arbitrary custom `__foo__` names.'
acceptance_criteria:
  - 'AC-1: GIVEN oversized `benchmarks/` (`FileRole::Bench`), oversized `tests/` (`FileRole::Test`), inline `#[cfg(test)]` in `src/lib.rs` (`FileRole::Production`), duplicate CSS `:root`/`::-webkit-scrollbar`, duplicate `.proto` messages, Vue `<script>` classes, and Python/TS/Rust homonyms, THEN `benchmarks/` and `.css` emit 0 findings while `tests/`, inline `src/lib.rs` `#[cfg(test)]`, `.proto`, Vue `<script>`, and programming homonyms stay reported. Proof: file-role and homonym eval/integration tests.'
  - 'AC-2: GIVEN standalone `Executable` Python/Bash/JS scripts, independent `Embedded` HTML `<script>` apps (`default/games/vibes/*/index.html`), importable modules with a public function called only from unreachable code (`tests/languages/visibility.rs:81`), importable modules with a public function called only in its own file, AND two importable modules declaring the same free-function signature, THEN standalone scripts emit 0 `over_wide_visibility`, separate HTML `<script>` pages emit 0 `signature_homonym` (while `duplicates.{exact,similar,block,reuse_hint}` remain active), dead cross-file callers report `"has no live consumer outside its own file/package"`, and same-file-only functions + importable `signature_homonym` stay reported. Proof: linkage-scoped visibility/homonym tests.'
  - 'AC-3: GIVEN `__exit__` (unresolved `self._conn.__exit__(*exc_info)` + resolved `self.close()`), `__setstate__`, `__reduce__`, custom dead `__not_a_dunder__`, a genuine 1-call pass-through wrapper, AND `ChromaCollection.get` called in production via untyped receiver passing `limit`/`offset`/`where_document` while tests pass those 3 plus `test_only_flag=True`, THEN dunders, unresolved-sibling callables, contract methods, and prod-passed kwargs emit 0 findings while `__not_a_dunder__`, real pass-through, `test_only_flag`, and `debug_hook` stay reported, and `code_map_explain` surfaces closed-world skip preconditions consistently. Proof: precondition, `pass_through`, and `test_only_param` eval/corpus tests.'
  - 'AC-4: GIVEN live-corpus verification on pinned `omarchy @ 28a6604f0537141304416775c67f97e2240bd0c8`, `mempalace @ 2b8b2a3199b35f569d161aab4f83e057a9d9c3b5`, sibling repos, and `contextunity-acdd`, WHEN run, THEN Omarchy HTML `signature_homonym` (`137+ -> 0`) and standalone script `over_wide_visibility` (`~188 -> 0`) clear, MemPalace CSS `intra_crate_type_homonym` (`8 -> 0`), `benchmarks/` `test_file_lines_exceeded` (`-> 0`), standalone `over_wide_visibility`, dunder `pass_through`, and `ChromaCollection.get` `test_only_param` clear, and `contextunity-acdd` stays at 0 findings. Proof: live-corpus verification report and full workspace gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LN-012: Lint rule precision: closed-world preconditions, bench/style guards, linkage-scoped visibility/homonyms, and per-parameter polymorphic fail-open

Synthesizing findings across `mempalace` and `omarchy` showed that nearly every built-in lint false positive stems from closed-world rules asserting absence where their preconditions are unmet:

1. **`FileRole::Bench` vs `FileRole::Test` & inline `#[cfg(test)]`**: Benchmark scripts fail test-suite rules because `FileRole::is_test()` collapses `Test | Bench`, whereas inline Rust `#[cfg(test)]` lives in `FileRole::Production`.
2. **Stylesheet selectors in `intra_crate_type_homonym`**: CSS `:root` / `::-webkit-scrollbar*` lack a nominal type namespace (`ProfileFlags::NO_TYPE_NAMESPACE`), while `.proto` messages and Vue `<script>` classes must stay checked.
3. **Linkage-blind `over_wide_visibility` & `signature_homonym`**: `over_wide_visibility` fires ~188 times on Omarchy standalone scripts and ~113 times on MemPalace scripts because it lacks `ProgramUnitLinkage::Importable`, and prints a misleading `"consumed only inside its own file"` on unreachable cross-file callers (`start_watchdog`). Meanwhile `duplicates.signature_homonym` pairs free functions across unrelated standalone HTML `<script>` pages (`194` total findings across Omarchy: `95` in `default/games/vibes/*/index.html`, `42` across two other HTML apps, and the remainder elsewhere).
4. **Ad-hoc fail-open across `pass_through` & `test_only_param`**: Unifying closed-world preconditions (`INV-CLOSED-WORLD-PRECONDITIONS`) and surfacing skip reasons identically in `code_map_explain` replaces scattered rule-by-rule special cases while enabling exact per-parameter `CallSite::passes` fail-open on `UnresolvedReceiverType` / `CoverageStatus::Ambiguous` production calls and completing `LN-009`'s closed Python Data Model dunder set.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../../../adr/0001-crate-dag-and-layer-boundaries.md) | `FileRole::is_test_only()`/`is_bench()` live in `acdd-core`; closed-world precondition metadata lives in `acdd-lint`; persisted `is_test` stays unchanged. |
| [ADR 0016](../../../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | `CallableRole` and `LanguageProfile` hooks stay outside lint-gated `db/lint/`. |
| [LS-023](LS-023-program-units-entry-roots-and-escaping-callables.md) | Provides `ProgramUnitLinkage` consumed by `over_wide_visibility`, `unused_public_api`, and `signature_homonym`. |

## Tasks in this milestone

### task: file-role-bench-and-style-guards

```yaml
task_ref: file-role-bench-and-style-guards
target: "Add FileRole::is_test_only()/is_bench() keeping persisted is_test unchanged, use is_test_only() on file-level syntax.test_file_lines_exceeded and !is_bench() on node-level test-suite rules (preserving inline #[cfg(test)] in FileRole::Production), and gate syntax.intra_crate_type_homonym via ProfileFlags::NO_TYPE_NAMESPACE (CSS/HTML/YAML/TOML/JSON only; preserving .proto and Vue script classes)"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-index/src/languages/profile/language_profile.rs
  - crates/acdd-index/src/languages/markup/
  - crates/acdd-index/src/db/lint/syntax/
  - crates/acdd-index/src/db/lint/hygiene/production_paths.rs
  - crates/acdd-index/src/db/lint/hygiene/test_strength.rs
  - crates/acdd-index/src/db/lint/hygiene/integrity_rules.rs
  - crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs
  - crates/acdd-index/src/db/lint/catalog/
  - tests/query_context/
invariants:
  - 'INV-FILE-ROLE-BENCH-SEPARATE: `FileRole::Bench` never fires test-suite rules while inline `#[cfg(test)]` in `FileRole::Production` stays checked.'
  - 'INV-TYPE-HOMONYM-PROGRAMMING-ONLY: `ProfileFlags::NO_TYPE_NAMESPACE` excludes CSS/HTML/YAML/TOML/JSON while keeping `.proto` and Vue `<script>` classes checked.'
acceptance_criteria:
  - 'AC-1: GIVEN `benchmarks/` (`Bench`), `tests/` (`Test`), inline `src/lib.rs` `#[cfg(test)]`, CSS selectors, `.proto` messages, Vue `<script>` classes, and programming homonyms, THEN `benchmarks/` and `.css` produce 0 findings while all retained defects stay reported.'
status: planned
subtasks:
  - subtask_ref: bench-vs-test-only-rules
    title: "Add FileRole::is_test_only()/is_bench() and filter FileRole::Bench out of test-suite lint rules without changing persisted is_test"
  - subtask_ref: homonym-no-type-namespace-flag
    title: "Add ProfileFlags::NO_TYPE_NAMESPACE on CSS/HTML/YAML/TOML/JSON (preserving .proto and Vue script) and add eval/corpus tests"
```

- **Wave**: `0` | **Budget**: `~150` net production LOC. Escalate before `~240`.

### task: linkage-scoped-homonym-and-visibility

```yaml
task_ref: linkage-scoped-homonym-and-visibility
target: "Gate over_wide_visibility and unused_public_api on ProgramUnitLinkage::Importable, preserve tests/languages/visibility.rs:81 while differentiating 'has no live consumer outside its own file/package', and scope duplicates.signature_homonym to definitions that can share a link namespace (excluding isolated Embedded HTML <script> pages)"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/db/lint/hygiene/unused_public_api/
  - crates/acdd-index/src/db/lint/duplicates.rs
  - tests/languages/
invariants:
  - 'INV-OVER-WIDE-DIAGNOSTIC-HONEST: `over_wide_visibility` requires `Importable` linkage and never claims `"consumed only inside its own file/package"` when unreachable cross-boundary callers exist.'
acceptance_criteria:
  - 'AC-2: GIVEN standalone scripts, isolated HTML `<script>` pages, dead cross-file callers (`tests/languages/visibility.rs:81`), same-file-only public functions, and importable `signature_homonym` pairs, THEN all behave per contract.'
status: planned
subtasks:
  - subtask_ref: importable-visibility-and-honest-message
    title: "Require Importable linkage in unused_public_api/over_wide_visibility and differentiate unreachable cross-boundary caller diagnostics"
  - subtask_ref: namespace-scoped-signature-homonym
    title: "Restrict duplicates.signature_homonym to shareable link namespaces (excluding isolated Embedded HTML scripts) and add regression tests"
```

- **Wave**: `0` | **Budget**: `~180` net production LOC. Escalate before `~260`.

### task: closed-world-preconditions-contract

```yaml
task_ref: closed-world-preconditions-contract
target: "Introduce unified ClosedWorldPrecondition declarations across all eight closed-world rules (absorbing LS-021 parse-gap fail-open, incl. db/traversal/ dead_tails) and surface typed skip preconditions identically in code_map_explain (db/symbols/inspect.rs and src/format/)"
contract_revision: 1
depends_on:
  - file-role-bench-and-style-guards
  - linkage-scoped-homonym-and-visibility
tags:
  - default
scope:
  - crates/acdd-lint/src/
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/symbols/inspect.rs
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/lint/syntax/
  - crates/acdd-index/src/db/lint/duplicates.rs
  - crates/acdd-index/src/db/lint/hygiene/dead_tails.rs
  - crates/acdd-index/src/db/lint/hygiene/unused_public_api/
  - crates/acdd-index/src/db/lint/hygiene/production_paths.rs
  - crates/acdd-index/src/db/lint/design_depth/
  - crates/acdd-index/src/db/lint/catalog/
  - src/format/
  - tests/query_context/
invariants:
  - 'INV-CLOSED-WORLD-PRECONDITIONS: All eight closed-world rules declare and evaluate preconditions through one shared helper (absorbing `LS-021` parse-gap fail-open), and `code_map_explain` surfaces identical skip reasons across both JSON and Markdown (`src/format/`).'
acceptance_criteria:
  - 'AC-3: GIVEN symbols failing closed-world preconditions (parse gaps, non-importable units, no-type-namespace files, isolated embedded scripts), WHEN evaluated by any of the eight rules and inspected by `code_map_explain`, THEN both report identical typed skip reasons.'
status: planned
subtasks:
  - subtask_ref: closed-world-precondition-helper-and-rules
    title: "Declare ClosedWorldPrecondition in acdd-lint and migrate all 8 closed-world rules (incl. db/traversal/ dead_tails, absorbing LS-021 parse-gap fail-open) onto the shared evaluator"
  - subtask_ref: explain-precondition-parity-tests
    title: "Surface closed-world skip reasons in db/symbols/inspect.rs and src/format/ (code_map_explain) and add cross-rule parity tests"
```

- **Wave**: `1` | **Budget**: `~260` net production LOC. Escalate before `~360`.

### task: python-dunders-and-design-depth-fail-open

```yaml
task_ref: python-dunders-and-design-depth-fail-open
target: "Extend LN-009 Python::is_language_hook with the complete closed Python Data Model dunder protocol table, fail open in pass_through on unresolved sibling calls, and implement per-parameter CallSite::passes fail-open on UnresolvedReceiverType/Ambiguous prod calls in test_only_param"
contract_revision: 1
depends_on:
  - closed-world-preconditions-contract
tags:
  - default
scope:
  - crates/acdd-index/src/languages/programming/python/
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/lint/design_depth/
  - crates/acdd-index/src/db/lint/catalog/
  - tests/languages/
  - tests/query_context/
invariants:
  - 'INV-DESIGN-DEPTH-PER-PARAM-FAIL-OPEN: `pass_through` checks unresolved sibling call sites, and `test_only_param` exempts contracts/overrides and suppresses only parameters passed (or with unknown args) by an unresolved/ambiguous prod call.'
  - 'INV-PYTHON-DATA-MODEL-HOOKS-COMPLETE: Complete closed Python Data Model dunder table excludes arbitrary custom `__foo__` names.'
acceptance_criteria:
  - 'AC-3: GIVEN `__exit__`, `__setstate__`, `__reduce__`, custom `__not_a_dunder__`, real pass-through, and `ChromaCollection.get` with 3 prod-passed kwargs + 1 `test_only_flag`, THEN all behave per contract.'
status: planned
subtasks:
  - subtask_ref: dunders-pass-through-and-per-param-fail-open
    title: "Complete Python Data Model dunders, add unresolved-sibling guard in pass_through, and implement per-parameter CallSite::passes fail-open in test_only_param with corpus tests"
```

- **Wave**: `2` | **Budget**: `~220` net production LOC. Escalate before `~310`.

### task: docs-and-live-corpus-gate

```yaml
task_ref: docs-and-live-corpus-gate
target: "Update docs/reference/{configuration,languages}.md for closed-world preconditions and lint precision rules, and run live-corpus verification across all 7 pinned real repos plus contextunity-acdd"
contract_revision: 1
depends_on:
  - python-dunders-and-design-depth-fail-open
tags:
  - default
scope:
  - scripts/
  - docs/reference/configuration.md
  - docs/reference/languages.md
  - ROADMAP.md
invariants:
  - 'INV-CLOSED-WORLD-PRECONDITIONS: Documentation and live-corpus regression checks match shipped rule behavior with retained real defects verified.'
acceptance_criteria:
  - 'AC-4: GIVEN live-corpus run on pinned `omarchy`, `mempalace`, sibling repos, and `contextunity-acdd`, THEN all targeted FPs clear while retained defects remain and `contextunity-acdd` stays at 0 findings.'
status: planned
subtasks:
  - subtask_ref: docs-and-ln012-corpus-run
    title: "Update docs/reference/{configuration,languages}.md and record LN-012 live-corpus verification metrics"
```

- **Wave**: `3` | **Budget**: `~40` net production LOC. Escalate before `~90`.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, `cargo test --workspace --all-targets`, plus `./scripts/verify-live-corpus.sh --milestone LN-012`.
