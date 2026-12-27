---
id: LS-019-parser-runtime-ffi-modules-guarded-imports-and-entrypoints
title: "Guarded imports, cross-language FFI manifests, PEP 621 entrypoints, constructor liveness, and Cargo binary edges"
spec: contract
status: cancelled
cancellation_reason: "superseded by CODE-003"
depends_on:
  - LS-016-value-position-references-and-unified-liveness
  - LS-017-import-specifier-identity-and-runtime-phase
  - LN-009-framework-convention-facts-for-lint-rules
  - LS-021-parser-runtime-025-and-grammar-fidelity
  - LS-023-program-units-entry-roots-and-escaping-callables
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-lint/src/settings/
  - crates/acdd-index/vocabularies/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/traversal/liveness/
  - crates/acdd-index/src/db/lint/types/
  - crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs
  - scripts/
  - tests/framework_manifests/
  - tests/languages/
  - tests/query_context/
  - docs/reference/languages.md
  - docs/reference/configuration.md
  - docs/reference/acdd.md
  - docs/reference/mcp-tools.md
  - ROADMAP.md
  - docs/milestones/LS-019-parser-runtime-ffi-modules-guarded-imports-and-entrypoints.md
invariants:
  - 'INV-IMPORT-GUARD-PROVEN: Only imports physically inside the `try` body of a profile-declared import-failure guard (Python `try:` with `except` handling `ImportError`/`ModuleNotFoundError`/`Exception` or bare `except`, excluding imports in `except`/`else`/`finally` blocks or nested functions unless separately guarded; JS/TS `try { ... } catch`) carry a typed `optional` flag on `Reference` (persisted via `LOCAL_FACTS_BINARY_MAGIC` in `typed_facts/mod.rs`) and emit `UnresolvedReason::OptionalImportGuard` in `resolution_coverage` (zero SQLite DDL schema bump), checked BEFORE per-file deduplication (`seen.insert`) so a guarded import never hides a later unguarded import of the same module in the same file.'
  - 'INV-FOREIGN-MODULE-SINGLE-OWNER: Cross-language native extension framework definitions (PyO3, napi-rs, wasm-bindgen, pybind11) live declaratively in bundled framework manifests (`INV-FRAMEWORK-DATA-BOUNDARY`), emitting foreign-module exports (satisfying cross-ecosystem `arch.unresolved_import` inside the same workspace) and rooting ONLY explicit exported entrypoints (`#[pymodule]`, `#[pyfunction]`, `#[pymethods]` members — never plain non-exported `impl` methods on a `#[pyclass]`). Manifest entrypoints feed the `LS-023` `ProgramUnitLinkage` owner rather than adding a parallel rooting path.'
  - 'INV-CONSTRUCTOR-INSTANTIATION-GATED: OO construction expressions (`new Foo(...)`) emit explicit instantiation edges to the target class, and unified `Liveness` propagates liveness to profile-identified constructor members (`constructor`, `__init__`, etc.) strictly from incoming instantiation/reference edges (NOT blanket `DataOwner` rooting), so live classes keep their constructors alive while uninstantiated dead classes and their constructors remain dead.'
  - 'INV-CARGO-BIN-PROVEN-EDGE: Rust `env!("CARGO_BIN_EXE_<bin>")` (and framework-declared `assert_cmd` `cargo_bin("<bin>")`) resolve against Cargo `[[bin]]`, default `src/main.rs`, and auto-discovered `src/bin/*.rs` / `src/bin/*/main.rs` (respecting `autobins = false`) to real graph edges targeting the workspace binary `main` node, feeding the `LS-023` `ProgramUnitLinkage` owner.'
acceptance_criteria:
  - 'AC-1: GIVEN Python cross-platform C-extension stdlib imports (`_winapi`, `_overlapped`, `_msi`, `nt`, `ntpath`), guarded imports in a `try` body (`PIL`, `agent.memory_provider`) vs unguarded imports in `except`/`else`/`finally` or later in the same file, PyPI distribution aliases (`python-dateutil -> dateutil`, `Pillow -> PIL`), opt-in `ambient_modules` for host-injected plugin modules (`sidecar_sdk`), AND existing `manifestless siblings do not leak` (`manifest_coordinates.rs:502`), WHEN `arch.unresolved_import` runs, THEN guarded/stdlib/aliased/ambient imports emit 0 findings while unguarded imports, post-guard duplicate unguarded imports, and manifestless sibling leaks stay reported, AND `scripts/generate_vocabularies.py --check` passes. Proof: `unresolved_imports` matrix and vocabulary check.'
  - 'AC-2: GIVEN Rust PyO3 `#[pymodule] fn native_ext` + `#[pymethods]` + `#[pyfunction]` + plain non-exported `impl` method on `#[pyclass]` (plus `#[napi]` / `#[wasm_bindgen]`, and C++ `PYBIND11_MODULE` verified under `--all-features` since `lang-cpp` is optional) declared in framework manifests, AND `pyproject.toml` `[project.scripts]`/`[project.gui-scripts]`/`[project.entry-points.*]`/`[tool.poetry.scripts|plugins]`/`setup.cfg` `[options.entry_points]` (function, class, and re-exported package targets), WHEN indexed and checked by `arch.unresolved_import` and `dead_tails`, THEN `native_ext` resolves from Python, exported FFI items and manifest entrypoints (including class targets) are rooted through `ProgramUnitLinkage`, AND plain non-exported `impl` methods on `#[pyclass]` and uncalled functions stay reported. Proof: FFI manifest and entrypoint corpus tests.'
  - 'AC-3: GIVEN a JS/TS (and OO) class `TranscriptLog` instantiated via `new TranscriptLog(...)` alongside an uninstantiated dead class `UnusedLog` with `constructor(...)`, WHEN indexed and checked by `dead_tails`, THEN `TranscriptLog.constructor` is live via instantiation edge propagation AND `UnusedLog.constructor` stays reported as dead. Proof: constructor instantiation and liveness tests.'
  - 'AC-4: GIVEN Rust `Command::new(env!("CARGO_BIN_EXE_<bin>"))` (covering `src/main.rs`, `[[bin]]`, `src/bin/*.rs`, `src/bin/*/main.rs`, and `autobins = false`) and framework-declared `cargo_bin("<bin>")`, WHEN indexed and checked by `syntax.test_without_production_path` and `code_map_impact`, THEN tests link directly to workspace binary `main` nodes (0 `test_without_production_path` findings and visible in `impact`/`tests`), while `Command::new("true")` stays reported. Proof: Rust Cargo binary linker tests.'
  - 'AC-5: GIVEN updated `docs/reference/{languages,configuration,acdd,mcp-tools}.md` and live-corpus verification on pinned `mempalace @ 2b8b2a3199b35f569d161aab4f83e057a9d9c3b5`, `omarchy @ 28a6604f0537141304416775c67f97e2240bd0c8`, sibling repos, and `contextunity-acdd`, WHEN run, THEN MemPalace guarded/stdlib/PyO3 `unresolved_import` drops to `0` (with `ambient_modules: ["sidecar_sdk"]`), PyO3/PEP 621/JS `constructor` `dead_tails` FPs clear, Rust `CARGO_BIN_EXE_*` tests link to `main`, and `contextunity-acdd` stays at 0 findings. Proof: live-corpus report and full workspace gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LS-019: Guarded imports, cross-language FFI manifests, PEP 621 entrypoints, constructor liveness, and Cargo binary edges

Re-scoped cleanly alongside `LS-021` (which now owns the `tree-sitter 0.25` runtime upgrade and `GrammarFidelity` policy), `LS-023` (which owns `ProgramUnitLinkage`), and `LS-025` (which owns general path-expression resolution for shell/subprocess/`exec` file targets), `LS-019` focuses strictly on four cohesive resolution and liveness capabilities proven on `mempalace`:

1. **Cross-platform Python stdlib C-extensions, `try`-body optional import guards (`UnresolvedReason::OptionalImportGuard`), PyPI aliases, and opt-in `ambient_modules`** (preserving `manifestless siblings do not leak` unchanged).
2. **Manifest-driven cross-language FFI exports (PyO3, napi-rs, wasm-bindgen, pybind11) & full Python PEP 621/Poetry/`setup.cfg` entrypoints** feeding `LS-023` `ProgramUnitLinkage`.
3. **OO `new Foo(...)` instantiation edges & instantiation-gated constructor liveness** (never reviving constructors of dead classes via `DataOwner`).
4. **Cargo `[[bin]]` / `src/bin/` discovery (respecting `autobins = false`) & Rust `env!("CARGO_BIN_EXE_*")` / manifest `cargo_bin` binary linking** feeding `ProgramUnitLinkage`.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../../../adr/0001-crate-dag-and-layer-boundaries.md) | `acdd-core` stays a strict leaf; new lint option `ambient_modules` lives in `crates/acdd-lint/src/settings/`. |
| [ADR 0011](../../../adr/0011-language-linkers-and-framework-manifests.md) | Framework names (PyO3, napi, wasm-bindgen, pybind11, `assert_cmd`) live in bundled framework manifests (`INV-FRAMEWORK-DATA-BOUNDARY`). |
| [LS-021](LS-021-parser-runtime-025-and-grammar-fidelity.md) | Owns `tree-sitter 0.25` upgrade + `GrammarFidelity` (runs before `LS-019`). |
| [LS-023](LS-023-program-units-entry-roots-and-escaping-callables.md) | Owns `ProgramUnitLinkage` (manifest and Cargo entrypoints emit this fact; `LOCAL_FACTS_BINARY_MAGIC` bump coordinated in the same release line). |
| [LS-025](LS-025-shell-semantics-and-workspace-file-references.md) | Owns general path-expression subprocess/`exec`/dynamic-loader file targets. |

## Tasks in this milestone

### task: stdlib-vocab-and-guarded-imports

```yaml
task_ref: stdlib-vocab-and-guarded-imports
target: "Add missing cross-platform PythonStdlib C-extension modules, expand PyPI aliases, propagate typed try-body optional-import guards through Reference (LOCAL_FACTS_BINARY_MAGIC in typed_facts/mod.rs) and UnresolvedReason::OptionalImportGuard (checked before seen.insert), and add opt-in ambient_modules on arch.unresolved_import preserving manifestless-sibling detection"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - scripts/generate_vocabularies.py
  - crates/acdd-index/vocabularies/
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-lint/src/settings/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/lint/types/
  - crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs
  - crates/acdd-index/src/pipeline/
  - tests/framework_manifests/
  - tests/languages/
  - tests/query_context/
  - docs/reference/configuration.md
  - docs/reference/acdd.md
  - docs/reference/mcp-tools.md
invariants:
  - 'INV-IMPORT-GUARD-PROVEN: Only `try`-body imports guarded by an import-failure handler emit `UnresolvedReason::OptionalImportGuard` and are skipped before `seen.insert` in `arch.unresolved_import`.'
acceptance_criteria:
  - 'AC-1: GIVEN `_winapi`/`_overlapped`/`nt` stdlib imports, guarded `try`-body vs unguarded `except`/`else`/`finally`/same-file-later imports, `python-dateutil`/`Pillow` aliases, opt-in `ambient_modules`, AND `manifestless siblings do not leak`, THEN all behave per contract and `scripts/generate_vocabularies.py --check` passes.'
status: planned
subtasks:
  - subtask_ref: stdlib-pypi-and-ambient-option
    title: "Add cross-platform Python C-extension stdlib modules, expand PYPI_IMPORT_ALIASES, and add opt-in RuleOption::AmbientModules"
  - subtask_ref: optional-import-guard-pipeline
    title: "Add declarative try-body import-guard extraction on Reference, emit UnresolvedReason::OptionalImportGuard, check before seen.insert in unresolved_imports.rs, and update tests and docs"
```

- **Wave**: `0` | **Budget**: `~280` net production LOC. Escalate before `~380`.

### task: ffi-manifests-and-python-entrypoints

```yaml
task_ref: ffi-manifests-and-python-entrypoints
target: "Declare cross-language FFI extension exports (PyO3, napi-rs, wasm-bindgen, pybind11) in bundled framework manifests feeding unresolved_import and Liveness (rooting only exported items and pymethods), and parse PEP 621/Poetry/setup.cfg entry-points feeding LS-023 ProgramUnitLinkage with class-target and re-export rooting"
contract_revision: 1
depends_on:
  - stdlib-vocab-and-guarded-imports
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-index/src/models/details.rs
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/manifests/
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/programming/cpp.rs
  - crates/acdd-index/src/db/traversal/liveness/
  - crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs
  - tests/framework_manifests/
  - tests/languages/
  - tests/query_context/
invariants:
  - 'INV-FOREIGN-MODULE-SINGLE-OWNER: FFI module/item export semantics are manifest-driven (`INV-FRAMEWORK-DATA-BOUNDARY`), resolving workspace foreign imports and rooting only explicitly exported FFI items/methods.'
acceptance_criteria:
  - 'AC-2: GIVEN PyO3 `#[pymodule]`/`#[pymethods]`/`#[pyfunction]` + plain unexported `impl` on `#[pyclass]` (plus `#[napi]`/`#[wasm_bindgen]`, and C++ `PYBIND11_MODULE` under `--all-features`), Python importing the native module, and PEP 621/Poetry/`setup.cfg` entrypoints, THEN valid exports and entrypoints pass while plain unexported `#[pyclass]` `impl` methods stay reported.'
status: planned
subtasks:
  - subtask_ref: manifest-ffi-exports-and-liveness
    title: "Add foreign-module and FFI-entrypoint manifest fields (PyO3, napi, wasm-bindgen, pybind11) and wire into unresolved_imports.rs and Liveness"
  - subtask_ref: python-manifest-entrypoints-and-reexports
    title: "Parse [project.gui-scripts], [project.entry-points.*], Poetry scripts/plugins, and setup.cfg entry_points feeding ProgramUnitLinkage with class-target and re-export rooting"
```

- **Wave**: `1` | **Budget**: `~260` net production LOC. Escalate before `~360`.

### task: constructor-instantiation-and-liveness

```yaml
task_ref: constructor-instantiation-and-liveness
target: "Emit instantiation edges from OO construction expressions (new Foo(...)) to target classes, add a LanguageProfile constructor-member hook, and propagate class instantiation liveness to constructors in unified Liveness without reviving constructors of dead classes"
contract_revision: 1
depends_on:
  - ffi-manifests-and-python-entrypoints
tags:
  - default
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/programming/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/traversal/liveness/
  - tests/languages/
  - tests/query_context/
invariants:
  - 'INV-CONSTRUCTOR-INSTANTIATION-GATED: Constructors become live strictly via incoming live instantiation/reference edges to their owning class, never from blanket `DataOwner` rooting.'
acceptance_criteria:
  - 'AC-3: GIVEN a live JS/TS (and OO) class instantiated with `new TranscriptLog(...)` and an uninstantiated dead class `UnusedLog` with `constructor(...)`, WHEN `dead_tails` runs, THEN `TranscriptLog.constructor` is live and `UnusedLog.constructor` stays reported as dead.'
status: planned
subtasks:
  - subtask_ref: oo-instantiation-edges
    title: "Emit instantiation edges from constructor expressions (`new Foo(...)`) to target classes in extractor/linker"
  - subtask_ref: profile-constructor-hook-and-liveness
    title: "Add LanguageProfile constructor-member hook, propagate instantiation-gated liveness in Liveness, and add live-vs-dead constructor tests"
```

- **Wave**: `2` | **Budget**: `~220` net production LOC. Escalate before `~320`.

### task: cargo-bin-discovery-and-live-corpus-gate

```yaml
task_ref: cargo-bin-discovery-and-live-corpus-gate
target: "Discover all Cargo binary targets ([[bin]], src/main.rs, src/bin/*.rs, src/bin/*/main.rs, respecting autobins = false) feeding ProgramUnitLinkage, link Rust env!(CARGO_BIN_EXE_*) and manifest-declared assert_cmd cargo_bin() to binary main nodes, update docs/reference/languages.md, and run live-corpus verification"
contract_revision: 1
depends_on:
  - constructor-instantiation-and-liveness
tags:
  - default
scope:
  - crates/acdd-index/src/languages/manifests/
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/linker/rust/
  - scripts/
  - tests/languages/
  - tests/query_context/
  - docs/reference/languages.md
  - ROADMAP.md
invariants:
  - 'INV-CARGO-BIN-PROVEN-EDGE: `CARGO_BIN_EXE_<bin>` and manifest-declared `cargo_bin("<bin>")` emit proven graph edges to the target Cargo binary `main` node without masking `Command::new("true")`.'
acceptance_criteria:
  - 'AC-4: GIVEN Rust `CARGO_BIN_EXE_*` / `cargo_bin` tests covering `[[bin]]`, `src/bin/`, and `autobins = false`, THEN workspace binary tests link to `main` while `Command::new("true")` stays flagged.'
  - 'AC-5: GIVEN updated `docs/reference/languages.md` and live-corpus run on pinned `mempalace @ 2b8b2a31`, `omarchy @ 28a6604f0`, sibling repos, and `contextunity-acdd`, THEN all metrics pass.'
status: planned
subtasks:
  - subtask_ref: cargo-bin-discovery-and-rust-linker
    title: "Discover explicit and auto-discovered Cargo [[bin]] targets (honoring autobins = false) and link env!(CARGO_BIN_EXE_*) / manifest cargo_bin to binary main nodes"
  - subtask_ref: docs-and-ls019-corpus-run
    title: "Update docs/reference/languages.md and record LS-019 live-corpus verification metrics across pinned repos + contextunity-acdd"
```

- **Wave**: `3` | **Budget**: `~160` net production LOC. Escalate before `~240`.

## Verification

`python3 scripts/generate_vocabularies.py --check && acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, `cargo test --workspace --all-targets`, `cargo test --workspace --all-features --test languages`, plus `./scripts/verify-live-corpus.sh --milestone LS-019`.
