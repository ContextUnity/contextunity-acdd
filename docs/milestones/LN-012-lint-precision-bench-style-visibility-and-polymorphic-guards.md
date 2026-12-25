---
id: LN-012-lint-precision-bench-style-visibility-and-polymorphic-guards
title: "Lint rule precision: bench/style guards, visibility diagnostics, and per-parameter polymorphic fail-open"
spec: contract
status: planned
depends_on:
  - LS-018-structural-interface-and-protocol-satisfaction
  - LN-009-framework-convention-facts-for-lint-rules
  - LS-019-parser-runtime-ffi-modules-guarded-imports-and-entrypoints
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-index/src/languages/profile/language_profile.rs
  - crates/acdd-index/src/languages/markup/
  - crates/acdd-index/src/languages/programming/python/
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/lint/syntax/
  - crates/acdd-index/src/db/lint/hygiene/unused_public_api/
  - crates/acdd-index/src/db/lint/hygiene/production_paths.rs
  - crates/acdd-index/src/db/lint/hygiene/test_strength.rs
  - crates/acdd-index/src/db/lint/hygiene/integrity_rules.rs
  - crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs
  - crates/acdd-index/src/db/lint/design_depth/
  - crates/acdd-index/src/db/lint/catalog/
  - tests/query_context/
  - tests/languages/
  - docs/reference/configuration.md
  - docs/reference/languages.md
  - ROADMAP.md
  - docs/milestones/LN-012-lint-precision-bench-style-visibility-and-polymorphic-guards.md
invariants:
  - 'INV-FILE-ROLE-BENCH-SEPARATE: Persisted node `is_test` stays unchanged (preserving production metrics and zero reindexing); file-level `syntax.test_file_lines_exceeded` checks `FileRole::is_test_only()` (`FileRole::Test`), while node-level test-suite rules (`syntax.test_function_lines_exceeded`, `syntax.test_without_production_path`, `syntax.test_without_assertion`, `syntax.weakened_assertion`) exclude `FileRole::Bench` (`role != FileRole::Bench`) so benchmark files never fire test-suite rules AND inline `#[cfg(test)]` tests inside `FileRole::Production` files (`src/lib.rs`) remain fully checked.'
  - 'INV-TYPE-HOMONYM-PROGRAMMING-ONLY: `syntax.intra_crate_type_homonym` checks only profiles without `ProfileFlags::NO_TYPE_NAMESPACE` (set on stylesheet/document/config profiles such as CSS, HTML, YAML, TOML, JSON — explicitly NOT on `.proto` or Vue `<script>` classes) with zero hardcoded language names in generic lint code (`INV-SHARED-CODE-LANGUAGE-FREE`).'
  - 'INV-OVER-WIDE-DIAGNOSTIC-HONEST: `arch.design_depth.over_wide_visibility` preserves its existing contract (`tests/languages/visibility.rs:81`: unreachable callers do not justify public visibility), AND distinguishes its diagnostic message when unreachable cross-file/cross-package callers exist (`"has no live consumer outside its own file/package"` vs `"is consumed only inside its own file/package"`), eliminating self-contradiction with `code_map_explain` without weakening detection.'
  - 'INV-DESIGN-DEPTH-PER-PARAM-FAIL-OPEN: `arch.design_depth.pass_through` fails open when unresolved sibling call sites accompany a resolved delegation (extending `LN-009` external/`Mutates` checks), and `arch.design_depth.test_only_param` exempts `CallableRole::ContractImplementation` / `ExternalOverride` methods and fails open PER PARAMETER only when a production `UnresolvedReceiverType` or `CoverageStatus::Ambiguous` same-name call site passes that parameter (`CallSite::passes(idx, name)`) or has unknown/unrecorded arguments.'
  - 'INV-PYTHON-DATA-MODEL-HOOKS-COMPLETE: `Python::is_language_hook` (introduced in `LN-009`) covers the complete closed standard Python Data Model dunder protocol table (including pickle/copy `__setstate__`/`__getstate__`/`__reduce__`/`__reduce_ex__`, descriptor `__set_name__`/`__get__`/`__set__`/`__delete__`, `__init_subclass__`/`__class_getitem__`, context/attribute/comparison/container hooks), excluding non-standard custom `__foo__` names.'
acceptance_criteria:
  - 'AC-1: GIVEN a >1500-line file under `benchmarks/` (`FileRole::Bench`, containing test-named functions or zero assertions) alongside a >1500-line file under `tests/` (`FileRole::Test`) AND an inline `#[cfg(test)] mod tests` test inside `src/lib.rs` (`FileRole::Production`), PLUS duplicate CSS `:root` / `::-webkit-scrollbar` selectors alongside duplicate `.proto` messages, Vue `<script>` classes, and Python/TS/Rust public classes, WHEN test-suite rules and `syntax.intra_crate_type_homonym` run, THEN `benchmarks/` and `.css` emit 0 findings while oversized `tests/`, inline `src/lib.rs` `#[cfg(test)]` defects, duplicate `.proto` messages, Vue `<script>` classes, and programming homonyms stay reported. Proof: file-role and homonym eval/integration tests.'
  - 'AC-2: GIVEN a public function `start_watchdog` in `a.py` with a `[proven call]` from unreachable code in `b.py` (mirroring `tests/languages/visibility.rs:81`) AND a public function `helper` called only inside `a.py`, WHEN `arch.design_depth.over_wide_visibility` runs, THEN `start_watchdog` still reports with an honest message stating it has no live consumer outside its file (never claiming `"consumed only inside its own file"`), while `helper` continues reporting `"consumed only inside its own file"`. Proof: `tests/languages/visibility.rs` and eval tests.'
  - 'AC-3: GIVEN a Python class implementing `__exit__` (with unresolved `self._conn.__exit__(*exc_info)` plus resolved `self.close()`), `__setstate__`, `__reduce__`, a 2-call function where one call is unresolved, a custom dead `__not_a_dunder__` method, AND a real 1-call pass-through wrapper, WHEN `arch.design_depth.pass_through` and `dead_tails` run, THEN standard dunders and unresolved-sibling callables emit 0 findings while custom `__not_a_dunder__` and the real 1-call pass-through stay reported. Proof: `pass_through` and `callable_roles` corpus tests.'
  - 'AC-4: GIVEN a polymorphic method `ChromaCollection.get(self, *, ids=None, limit=None, offset=None, where_document=None, test_only_flag=None)` where production calls `collection.get(limit=10, offset=0, where_document="x")` through an untyped receiver (`UnresolvedReceiverType` / `CoverageStatus::Ambiguous`) and tests pass all 5 kwargs directly, alongside a contract-implementing method and a plain function with `debug_hook=None`, WHEN `arch.design_depth.test_only_param` runs, THEN `limit`/`offset`/`where_document` and contract-implementing methods emit 0 findings while `test_only_flag` (never passed by any unresolved prod call) and `debug_hook` stay reported. Proof: per-parameter `test_only_param` eval and corpus tests.'
  - 'AC-5: GIVEN updated `docs/reference/{configuration,languages}.md`, WHEN `acdd lint eval`, `acdd docs check`, `acdd validate`, `acdd lint --categories all`, and `cargo test --workspace --all-targets` run, THEN all pass with 0 findings on this repository. Proof: full repository verification gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LN-012: Lint rule precision: bench/style guards, visibility diagnostics, and per-parameter polymorphic fail-open

Real-world audits on polyglot repositories (`mempalace`) surfaced five precision defects in built-in lint rules that remain cleanly separate from framework conventions (`LN-009`), structural Protocol/interface dispatch (`LS-018`), and parser/FFI/entrypoint resolution (`LS-019`):

1. **`FileRole::Bench` conflated with `FileRole::Test` across test-suite rules**: `FileRoleClassifier` classifies `benchmarks/` as `FileRole::Bench`, but `FileRole::is_test()` returns `Test | Bench` and persisted node `is_test` also sets `true` for bench files. As a result, `collect_test_lines_violations` (`db/lint/syntax/mod.rs:371`), `production_paths.rs`, `test_strength.rs`, `integrity_rules.rs`, and `revision_scopes.rs` treat benchmark scripts (`benchmarks/longmemeval_bench.py`) as test suites.
2. **Stylesheet selectors entering `syntax.intra_crate_type_homonym`**: `Css` maps `rule_set` to `NodeKind::Class`, and `collect_type_homonym_violations` filters no profile capability — reporting `:root` and `::-webkit-scrollbar*` across `.css` files as workspace type homonyms. By contrast, `.proto` (also under `languages/markup/`) declares genuine nominal message types and MUST remain checked, as must Vue `<script>` classes.
3. **`over_wide_visibility` misleading message contradicting `code_map_explain`**: `tests/languages/visibility.rs:81` intentionally enforces that calls from unreachable (`dead_consumers`) code do not justify public visibility. However, `over_wide.rs:106` prints `"consumed only inside its own file"` even when proven cross-file callers exist in the graph (`start_watchdog` called from `miner.py:2750`), directly contradicting `code_map_explain`. Keeping the rule while distinguishing `"has no live consumer outside its own file/package"` resolves the contradiction honestly without weakening detection.
4. **`pass_through` blind to unresolved sibling calls & incomplete Python Data Model hooks**: After `LN-009` adds external-call and `Mutates` checks to `pass_through` and introduces `Python::is_language_hook`, two gaps remain: (a) unresolved sibling calls (`self._conn.__exit__(*exc_info)` alongside resolved `self.close()`) still look like `outbound_calls.len() == 1`; (b) standard Python Data Model dunders beyond the initial lifecycle/context set (pickle `__setstate__`/`__getstate__`/`__reduce__`/`__reduce_ex__`, descriptors `__set_name__`/`__get__`/`__set__`/`__delete__`, etc.) are missing from `Python::is_language_hook`.
5. **`test_only_param` blind to contract implementations and `UnresolvedReceiverType` / `Ambiguous` production calls**: On duck-typed Python methods (`ChromaCollection.get`), production calls through untyped receivers (`collection.get(limit=10)`) are invisible to resolved `incoming` edges while direct test calls resolve — falsely flagging `limit`/`offset`/`where_document`. Blanket name-level silencing would weaken detection for ubiquitous names like `get`/`run`; instead, failing open PER PARAMETER using existing `CallSite::passes(idx, param_name)` (or unknown args) on unresolved/ambiguous same-name production calls preserves precision.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../adr/0001-crate-dag-and-layer-boundaries.md) | `FileRole::is_test_only()` lives in `acdd-core`; persisted `is_test` stays unchanged (zero SQLite reindex, zero production-metric regressions). |
| [ADR 0016](../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | `CallableRole` and `LanguageProfile` hooks stay outside lint-gated `db/lint/`. |
| [LN-009](LN-009-framework-convention-facts-for-lint-rules.md) | Provides `CallableRole` and `Python::is_language_hook`; Task 3 extends them rather than redefining them. |
| [LS-019](LS-019-parser-runtime-ffi-modules-guarded-imports-and-entrypoints.md) | Runs before `LN-012` so `production_paths.rs`, `language_profile.rs`, and the Python profile have linear, conflict-free edits. |

This milestone changes no ADR text and requires no SQLite schema version bump.

## Design decision

1. **Task 1 (`file-role-bench-and-style-guards`)**:
   - Add `FileRole::is_test_only(self) -> bool` (`matches!(self, Self::Test)`) and `FileRole::is_bench(self) -> bool` (`matches!(self, Self::Bench)`) in `acdd-core/src/contracts/facts.rs` while leaving persisted `is_test` and `FileRole::is_test()` intact for production-metric exclusions (`file_prod_lines_exceeded`, `dead_tails`, `unused_public_api`). Use `is_test_only()` strictly for file-level `syntax.test_file_lines_exceeded`, and filter `!role.is_bench()` on node-level test rules (`syntax/mod.rs` test functions, `production_paths.rs`, `test_strength.rs`, `integrity_rules.rs`, `revision_scopes.rs`) so `FileRole::Bench` is excluded while inline `#[cfg(test)]` tests inside `FileRole::Production` (`src/lib.rs`) remain fully enforced.
   - Add `ProfileFlags::NO_TYPE_NAMESPACE` on `LanguageProfile` and set it on non-nominal stylesheet/document/config profiles (`css`, `html`, `yaml`, `toml`, `json`), explicitly keeping `.proto` and Vue `<script>` classes enabled. Gate `collect_type_homonym_violations` on `!profile.flags().has(ProfileFlags::NO_TYPE_NAMESPACE)`.
2. **Task 2 (`over-wide-visibility-diagnostics`)**:
   - Preserve the existing rule semantics and `tests/languages/visibility.rs:81` contract (`dead_consumers` still does not justify public visibility), while recording whether a flagged item has any raw (unreachable) cross-file / cross-package consumer in the graph.
   - Emit `"public {kind} '{qn}' has no live consumer outside its own {scope} (referenced only by unreachable code outside its {scope})"` when unreachable cross-boundary consumers exist, and keep `"is consumed only inside its own {scope}"` strictly when all graph consumers truly lie inside the same file/package.
3. **Task 3 (`pass-through-dunders-and-per-param-fail-open`)**:
   - Extend `LN-009`'s `Python::is_language_hook` with the closed standard Python Data Model dunder protocol table (pickle/copy/descriptor/subclass/comparison/container/context hooks), explicitly excluding arbitrary non-standard `__custom__` names.
   - In `collect_pass_through_violations`, extend `LN-009`'s external-call/`Mutates` checks by also failing open when `node` has unresolved call sites in `resolution_coverage` or `call_sites.sites.len() > 1`.
   - In `collect_test_only_param_violations`, skip `CallableRole::{ContractDeclaration, ContractImplementation, LanguageHook, ExternalOverride}` methods, and for remaining methods collect production `Unresolved` (`UnresolvedReceiverType`) / `CoverageStatus::Ambiguous` call sites matching the method's terminal name from `local_facts` `CallSiteFacts`: suppress `param_name` at index `idx` ONLY if an unresolved/ambiguous production call site either satisfies `site.passes(idx, param_name)` or has unrecorded/truncated arguments — leaving truly test-only parameters on the same method reported!
   - Update `docs/reference/configuration.md` and `docs/reference/languages.md` with retained-defect eval/corpus fixtures.

## Non-goals

- Tree-sitter parser upgrades, cross-language FFI manifests, guarded `try/except ImportError` imports, constructor instantiation edges, or `CARGO_BIN_EXE_*` binary linking ([LS-019](LS-019-parser-runtime-ffi-modules-guarded-imports-and-entrypoints.md)).
- Suppressing `over_wide_visibility` when the only cross-file caller is dead code (preserves `tests/languages/visibility.rs:81` while making the diagnostic 100% honest against `code_map_explain`).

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
  - 'INV-FILE-ROLE-BENCH-SEPARATE: `FileRole::Bench` never triggers test-suite rules while inline `#[cfg(test)]` tests in `FileRole::Production` stay checked and persisted `is_test` stays unchanged.'
  - 'INV-TYPE-HOMONYM-PROGRAMMING-ONLY: `ProfileFlags::NO_TYPE_NAMESPACE` excludes stylesheet/document/config profiles while keeping `.proto` messages and Vue `<script>` classes checked.'
acceptance_criteria:
  - 'AC-1: GIVEN oversized `benchmarks/` files (`FileRole::Bench`), oversized `tests/` files (`FileRole::Test`), inline `#[cfg(test)]` tests in `src/lib.rs` (`FileRole::Production`), duplicate CSS `:root` / `::-webkit-scrollbar` selectors, duplicate `.proto` messages, Vue `<script>` classes, and Python/TS/Rust homonyms, THEN `benchmarks/` and `.css` produce 0 findings while `tests/`, inline `src/lib.rs` `#[cfg(test)]`, `.proto`, Vue `<script>`, and programming homonyms stay reported.'
status: planned
subtasks:
  - subtask_ref: bench-vs-test-only-rules
    title: "Add FileRole::is_test_only() and filter FileRole::Bench out of test-suite lint rules without changing persisted is_test"
  - subtask_ref: homonym-no-type-namespace-flag
    title: "Add ProfileFlags::NO_TYPE_NAMESPACE on CSS/HTML/YAML/TOML/JSON (preserving .proto and Vue script), gate collect_type_homonym_violations, and add eval/corpus tests"
```

- **Wave**: `0` | **Budget**: `~150` net production LOC. Escalate before `~240`.

### task: over-wide-visibility-diagnostics

```yaml
task_ref: over-wide-visibility-diagnostics
target: "Track raw unreachable cross-file/cross-package consumers alongside live consumers in unused_public_api so over_wide_visibility preserves tests/languages/visibility.rs:81 detection while emitting an honest diagnostic ('has no live consumer outside its own file/package') that never contradicts code_map_explain"
contract_revision: 1
depends_on:
  - file-role-bench-and-style-guards
tags:
  - default
scope:
  - crates/acdd-index/src/db/lint/hygiene/unused_public_api/
  - crates/acdd-index/src/db/lint/catalog/
  - tests/languages/
  - tests/query_context/
invariants:
  - 'INV-OVER-WIDE-DIAGNOSTIC-HONEST: `over_wide_visibility` never prints `"consumed only inside its own file/package"` when cross-file/cross-package graph edges exist; it keeps reporting items whose only external callers are unreachable with an explicit no-live-consumer message.'
acceptance_criteria:
  - 'AC-2: GIVEN a public function called from unreachable code in another file (`tests/languages/visibility.rs:81` and Python `start_watchdog` fixture) AND a public function called only inside its own file, THEN both report with accurate, non-contradictory diagnostics.'
status: planned
subtasks:
  - subtask_ref: honest-over-wide-message
    title: "Track unreachable cross-boundary consumers in unused_public_api and differentiate the over_wide_visibility diagnostic message"
  - subtask_ref: over-wide-diagnostic-tests
    title: "Update tests/languages/visibility.rs and eval fixtures verifying both honest diagnostic variants"
```

- **Wave**: `1` | **Budget**: `~80` net production LOC. Escalate before `~140`.

### task: pass-through-dunders-and-per-param-fail-open

```yaml
task_ref: pass-through-dunders-and-per-param-fail-open
target: "Extend LN-009 Python::is_language_hook with the complete closed Python Data Model dunder table, fail open in pass_through on unresolved sibling call sites, add CallableRole and per-parameter UnresolvedReceiverType/Ambiguous fail-open in test_only_param, add retained-defect corpus tests, and update configuration/languages reference docs"
contract_revision: 1
depends_on:
  - over-wide-visibility-diagnostics
tags:
  - default
scope:
  - crates/acdd-index/src/languages/programming/python/
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/lint/design_depth/
  - crates/acdd-index/src/db/lint/catalog/
  - tests/languages/
  - tests/query_context/
  - docs/reference/configuration.md
  - docs/reference/languages.md
invariants:
  - 'INV-DESIGN-DEPTH-PER-PARAM-FAIL-OPEN: `pass_through` fails open on unresolved sibling call sites, and `test_only_param` exempts `CallableRole` contracts/overrides and suppresses only parameters actually passed (or with unknown args) by an unresolved/ambiguous same-name production call.'
  - 'INV-PYTHON-DATA-MODEL-HOOKS-COMPLETE: Closed standard Python Data Model dunder table covers `__setstate__`, `__getstate__`, `__reduce__`, `__reduce_ex__`, `__set_name__`, descriptors, and context/container/comparison hooks while excluding arbitrary `__custom__` names.'
acceptance_criteria:
  - 'AC-3: GIVEN `__exit__` with unresolved `self._conn.__exit__(*exc_info)` + `self.close()`, `__setstate__`, `__reduce__`, custom dead `__not_a_dunder__`, and a genuine 1-call pass-through wrapper, THEN only custom `__not_a_dunder__` and the real pass-through wrapper are reported.'
  - 'AC-4: GIVEN `ChromaCollection.get` where unresolved prod `collection.get(limit=10, offset=0, where_document="x")` passes 3 kwargs while tests pass those 3 plus `test_only_flag=True`, alongside a contract method and a plain `debug_hook=None` function, THEN only `test_only_flag` and `debug_hook` are reported.'
  - 'AC-5: GIVEN updated `docs/reference/{configuration,languages}.md`, WHEN `acdd lint eval`, `acdd docs check`, `acdd validate`, `acdd lint --categories all`, and `cargo test --workspace --all-targets` run, THEN all pass.'
status: planned
subtasks:
  - subtask_ref: complete-python-dunders-and-pass-through-unresolved
    title: "Extend LN-009 Python::is_language_hook with the closed Python Data Model dunder table and fail open in pass_through on unresolved sibling calls"
  - subtask_ref: per-param-test-only-param-and-docs
    title: "Exempt CallableRole contracts/overrides and implement per-parameter CallSite::passes fail-open for UnresolvedReceiverType/Ambiguous prod calls in test_only_param, add retained-defect corpus tests, and update docs"
```

- **Wave**: `2` | **Budget**: `~220` net production LOC. Escalate before `~320`.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, plus `cargo test --workspace --all-targets`.

## Risks

| Risk | Control |
|---|---|
| Broad name-level silencing in `test_only_param` could hide real test-only params on common method names (`get`, `run`). | Fail open strictly PER PARAMETER via `CallSite::passes(idx, param_name)` (or unknown/truncated args) on matching unresolved/ambiguous prod calls; negative fixture asserts `test_only_flag` on the same `get()` method stays reported. |
| Broadening Python dunders could hide dead custom `__foo__` methods. | Use a closed table of documented Python Data Model dunders; negative fixture asserts `__not_a_dunder__` stays reported. |
| Setting `NO_TYPE_NAMESPACE` across `languages/markup/` would silence `.proto` message homonyms. | Set flag strictly on CSS/HTML/YAML/TOML/JSON; negative fixture asserts duplicate `.proto` messages and Vue `<script>` classes stay reported. |
