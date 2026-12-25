---
id: LS-019-parser-runtime-ffi-modules-guarded-imports-and-entrypoints
title: "Parser runtime upgrade, cross-language FFI modules, guarded imports, and CLI/entrypoint fidelity"
spec: contract
status: planned
depends_on:
  - LS-016-value-position-references-and-unified-liveness
  - LS-017-import-specifier-identity-and-runtime-phase
  - LN-009-framework-convention-facts-for-lint-rules
guidance:
  hitl: pro
owners:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-lint/src/settings/
  - crates/acdd-index/Cargo.toml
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
  - crates/acdd-index/src/db/lint/hygiene/production_paths.rs
  - scripts/generate_vocabularies.py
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
  - 'INV-PARSER-GRAMMAR-CURRENT: Tree-sitter core (`0.25`) and bundled grammar crates (including `tree-sitter-python`, `tree-sitter-css`, `tree-sitter-bash`, and `tree-sitter-kotlin-ng` replacing ABI-capped `tree-sitter-kotlin`) compile cleanly under default and `--all-features` and parse Python 3.10+ soft-keyword `match[i][m]`, CSS `@keyframes` comma-separated percentage selectors, and Bash multiline `$(...)` / `${1:-{\}}` with zero `syntax.parse` false positives.'
  - 'INV-IMPORT-GUARD-PROVEN: Only imports physically inside the `try` body of a profile-declared import-failure guard (Python `try:` with `except` handling `ImportError`/`ModuleNotFoundError`/`Exception` or bare `except`, excluding imports in `except`/`else`/`finally` blocks or nested functions unless separately guarded; JS/TS `try { ... } catch`) carry a typed `optional` flag on `Reference` (persisted via `LOCAL_FACTS_BINARY_MAGIC` bump in `typed_facts/mod.rs`) and emit `UnresolvedReason::OptionalImportGuard` in `resolution_coverage` (zero SQLite DDL schema bump), checked BEFORE per-file deduplication (`seen.insert`) so a guarded import never hides a later unguarded import of the same module in the same file.'
  - 'INV-FOREIGN-MODULE-SINGLE-OWNER: Cross-language native extension framework definitions (PyO3, napi-rs, wasm-bindgen, pybind11) live declaratively in bundled framework manifests (`INV-FRAMEWORK-DATA-BOUNDARY`), emitting foreign-module exports (satisfying cross-ecosystem `arch.unresolved_import` inside the same workspace) and rooting ONLY explicit exported entrypoints (`#[pymodule]`, `#[pyfunction]`, `#[pymethods]` members — never plain non-exported `impl` methods on a `#[pyclass]`).'
  - 'INV-CONSTRUCTOR-INSTANTIATION-GATED: OO construction expressions (`new Foo(...)`) emit explicit instantiation edges to the target class, and unified `Liveness` propagates liveness to profile-identified constructor members (`constructor`, `__init__`, etc.) strictly from incoming instantiation/reference edges (NOT blanket `DataOwner` rooting), so live classes keep their constructors alive while uninstantiated dead classes and their constructors remain dead.'
  - 'INV-CARGO-BIN-PROVEN-EDGE: Rust `env!("CARGO_BIN_EXE_<bin>")` (and framework-declared `assert_cmd` `cargo_bin("<bin>")`) resolve against Cargo `[[bin]]` / auto-discovered `src/bin/*.rs` / `src/bin/*/main.rs` (respecting `autobins = false`) to real graph edges targeting the workspace binary `main` node; dynamic-exec / CLI subprocess fail-open in `production_paths.rs` uses a language-filtered profile hook requiring explicit workspace target evidence (never leaking `exec` across languages or masking `exec("x=1")` / `Command::new("true")`).'
acceptance_criteria:
  - 'AC-1: GIVEN valid Python 3.10+ `match[i][m] = True`, CSS `@keyframes` `0%, 100% { ... }` / `25%, 40% { ... }`, and Bash multiline `$(python3 -c "... \" ...")` plus `"${1:-{\}}"` fixtures alongside genuinely broken syntax in each language AND all `--all-features` language profiles (including Kotlin on `tree-sitter-kotlin-ng`), WHEN compiled and linted, THEN valid fixtures produce 0 `syntax.parse` errors, broken fixtures still error, and `cargo check --workspace --all-features` passes. Proof: parser and language regression tests.'
  - 'AC-2: GIVEN Python cross-platform C-extension stdlib imports (`_winapi`, `_overlapped`, `_msi`, `nt`, `ntpath`), guarded imports in a `try` body (`PIL`, `agent.memory_provider`) vs unguarded imports in `except`/`else`/`finally` or later in the same file, PyPI distribution aliases (`python-dateutil -> dateutil`, `Pillow -> PIL`), opt-in `ambient_modules` for host-injected plugin modules (`sidecar_sdk`), AND the existing manifestless-sibling test (`manifest_coordinates.rs:502`), WHEN `arch.unresolved_import` runs, THEN guarded/stdlib/aliased/ambient imports emit 0 findings while unguarded imports, post-guard duplicate unguarded imports, and manifestless sibling leaks stay reported, AND `scripts/generate_vocabularies.py --check` passes. Proof: `unresolved_imports` matrix and vocabulary check.'
  - 'AC-3: GIVEN Rust PyO3 `#[pymodule] fn native_ext` + `#[pymethods]` + `#[pyfunction]` + plain non-exported `impl` method on `#[pyclass]` (plus `#[napi]` / `#[wasm_bindgen]`, and C++ `PYBIND11_MODULE` verified under `--all-features` since `lang-cpp` is optional) declared in framework manifests, AND `pyproject.toml` `[project.scripts]`/`[project.gui-scripts]`/`[project.entry-points.*]`/`[tool.poetry.scripts|plugins]`/`setup.cfg` `[options.entry_points]` (function, class, and re-exported package targets), WHEN indexed and checked by `arch.unresolved_import` and `dead_tails`, THEN `native_ext` resolves from Python, exported FFI items and manifest entrypoints (including class targets) are rooted, AND plain non-exported `impl` methods on `#[pyclass]` and uncalled functions stay reported. Proof: FFI manifest and entrypoint corpus tests.'
  - 'AC-4: GIVEN a JS/TS (and OO) class `TranscriptLog` instantiated via `new TranscriptLog(...)` alongside an uninstantiated dead class `UnusedLog` with `constructor(...)`, WHEN indexed and checked by `dead_tails`, THEN `TranscriptLog.constructor` is live via instantiation edge propagation AND `UnusedLog.constructor` stays reported as dead. Proof: constructor instantiation and liveness tests.'
  - 'AC-5: GIVEN Rust `Command::new(env!("CARGO_BIN_EXE_<bin>"))` (covering `src/main.rs`, `[[bin]]`, `src/bin/*.rs`, `src/bin/*/main.rs`, and `autobins = false`), framework-declared `cargo_bin("<bin>")`, Python CLI subprocess tests targeting workspace package/scripts, Python `exec()` fragment packages, AND negative fixtures (`exec("x=1")`, JS `child_process.exec("echo hi")`, Rust `Command::new("true")`, `assert_eq!(1, 1)`), WHEN checked by `syntax.test_without_production_path` and `code_map_impact`, THEN workspace binary/CLI/exec tests pass (Rust binary tests link directly to `main`), AND all negative fixtures stay reported. Proof: Rust binary linker and `production_paths` tests.'
  - 'AC-6: GIVEN updated `docs/reference/{languages,configuration,acdd,mcp-tools}.md`, WHEN `acdd docs check`, `acdd validate`, `acdd lint --categories all`, `acdd lint eval`, and `cargo test --workspace --all-targets` run, THEN all pass. Proof: full repository verification gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LS-019: Parser runtime upgrade, cross-language FFI modules, guarded imports, and CLI/entrypoint fidelity

Real-world audits on polyglot Python + Rust + JS/CSS/Bash repositories (`mempalace`) exposed five structural extraction, linking, and liveness gaps in `crates/acdd-index`:

1. **Outdated Tree-sitter runtime & grammars (`crates/acdd-index/Cargo.toml`)**: `tree-sitter = 0.22`, `tree-sitter-python = 0.21.0`, `tree-sitter-css = 0.21.1`, and `tree-sitter-bash = 0.21.0` fail on valid syntax fixed in `tree-sitter 0.25`-era grammars (Python 3.10+ soft-keyword `match[i][m]`, CSS `@keyframes` multi-percentage selectors, and Bash multiline `$(...)` / `${1:-{\}}`). Upgrading to `tree-sitter 0.25` also requires replacing `tree-sitter-kotlin 0.3.8` (capped at `< 0.23`) with `tree-sitter-kotlin-ng 1.1.0`.
2. **Incomplete Python stdlib C-extensions, unmodeled optional import guards, missing PyPI aliases, and host-injected runtime modules**:
   - `scripts/generate_vocabularies.py` already includes `fcntl`, `msvcrt`, and `winreg`, but omits CPython platform/internal C-extension stdlib modules such as `_winapi`, `_overlapped`, `_msi`, `nt`, and `ntpath`.
   - `Reference` (`models/types/reference.rs`, binary-encoded in `typed_facts/binary.rs`) and `resolution_coverage` / `ExternalOccurrence` carry no optional-import guard fact, so `arch.unresolved_import` flags imports intentionally guarded inside a `try:` body with `except ImportError` (or JS/TS `try { require(...) } catch`).
   - `PYPI_IMPORT_ALIASES` omits common distributions (`python-dateutil -> dateutil`, `Pillow -> PIL`).
   - Standalone host-injected runtime modules (`sidecar_sdk` in a plugin sidecar) need an explicit opt-in `ambient_modules` setting on `arch.unresolved_import` without weakening existing `manifestless siblings do not leak` (`tests/framework_manifests/manifest_coordinates.rs:502`).
3. **Cross-language FFI exports & complete Python manifest entrypoints**:
   - Native extension frameworks (PyO3, napi-rs, wasm-bindgen, pybind11) belong in bundled framework manifests (`INV-FRAMEWORK-DATA-BOUNDARY`), declaring foreign-module exports (resolving cross-ecosystem imports like Python `import mempalace_core_rs` against workspace Rust `#[pymodule]`) and rooting explicit exported items (`#[pymodule]`, `#[pyfunction]`, `#[pymethods]` members — NOT plain unexported `impl` methods on a `#[pyclass]`).
   - `parsers/python.rs` parses only `[project.scripts]`, missing `[project.gui-scripts]`, `[project.entry-points.*]`, `[tool.poetry.scripts]`, `[tool.poetry.plugins.*]`, and `setup.cfg` `[options.entry_points]`; `seed_colon_manifest_entrypoint` misses re-exported package entrypoints and class-target entrypoints (e.g., `pkg.mod:ChromaBackend`).
4. **Missing instantiation edges & constructor liveness**:
   - JS/TS `new Foo(...)` emits no instantiation edge to `Foo`, JS/Java/C# constructors are indexed as `NodeKind::Method` (not `DeclarationRole::Constructor`), and top-level classes are rooted as `DataOwner` (`liveness/graph.rs:268`). Propagating liveness from `DataOwner` would falsely revive dead constructors; instead, instantiation expressions must emit edges to the class, and `Liveness` must propagate liveness to profile-identified constructor methods strictly from incoming instantiation/reference edges.
5. **Unlinked Rust CLI binaries & language-scoped subprocess/exec boundaries**:
   - Rust `env!("CARGO_BIN_EXE_<bin>")` (and manifest-declared `assert_cmd` `cargo_bin`) has no graph edge to workspace Cargo binary `main` nodes (missing `[[bin]]`, `src/bin/*.rs`, `src/bin/*/main.rs`, and `autobins = false`).
   - Putting `exec` into global `dynamic_loader_callees` would leak across languages (matching JS `child_process.exec`) and mask trivial `exec("x=1")` tests; subprocess/exec fail-open must be language-filtered and require workspace target evidence.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../adr/0001-crate-dag-and-layer-boundaries.md) | `acdd-core` stays a strict leaf; parser/linker/liveness changes stay inside `crates/acdd-index`; new lint settings live in `crates/acdd-lint/src/settings/`. |
| [ADR 0011](../adr/0011-language-linkers-and-framework-manifests.md) | Framework names (PyO3, napi, wasm-bindgen, pybind11, `assert_cmd`) live in bundled framework manifests, never hardcoded in language profiles (`INV-FRAMEWORK-DATA-BOUNDARY`). |
| [LS-016](archive/LS-016-value-position-references-and-unified-liveness.md) | Unified `Liveness` (`db/traversal/liveness/`) owns entrypoint rooting and instantiation-gated constructor propagation. |
| [LS-017](archive/LS-017-import-specifier-identity-and-runtime-phase.md) | Raw specifier identity and `manifestless siblings do not leak` stay intact; opt-in `ambient_modules` handles host-injected runtime modules cleanly. |
| [LN-009](LN-009-framework-convention-facts-for-lint-rules.md) | Runs before `LS-019` so `Liveness`, `DependencyRegistry`, and framework manifest conventions have one clean sequential owner. |

Protected-path authorization: Task 1 explicitly modifies `Cargo.toml`, `crates/acdd-index/Cargo.toml`, and `Cargo.lock` to upgrade `tree-sitter` to `0.25` and align grammar crates (including swapping `tree-sitter-kotlin` -> `tree-sitter-kotlin-ng`). Task 2 bumps `LOCAL_FACTS_BINARY_MAGIC` (`crates/acdd-index/src/typed_facts/mod.rs:23`) for the new `Reference.optional` field and adds `UnresolvedReason::OptionalImportGuard` in `crates/acdd-core/src/contracts/facts.rs` using the existing `resolution_coverage.reason_id` column (zero SQLite DDL schema version bump required).

## Design decision

1. **Task 1 (`tree-sitter-runtime-upgrade`)**: Upgrade `tree-sitter` to `0.25`, `tree-sitter-python` / `tree-sitter-css` / `tree-sitter-bash` (and aligned sibling grammars) to `0.25`-compatible versions, swapping `tree-sitter-kotlin 0.3.8` for `tree-sitter-kotlin-ng 1.1.0`. Adapt any grammar node-kind changes inside the affected profiles (including `linker/rust/` if Rust node kinds shift) and verify default + `--all-features` compilation and corpus tests.
2. **Task 2 (`stdlib-vocab-and-guarded-imports`)**:
   - Expand `PYTHON_STDLIB` in `scripts/generate_vocabularies.py` with missing cross-platform C-extension stdlib modules (`_winapi`, `_overlapped`, `_msi`, `nt`, `ntpath`, etc.) and expand `PYPI_IMPORT_ALIASES` (`python_dateutil -> dateutil`, `pillow -> PIL`, etc.).
   - Add declarative `ImportGuardSyntax` on `languages/types/` so extractors mark `Reference.optional` (`models/types/reference.rs`, bumping `LOCAL_FACTS_BINARY_MAGIC` in `typed_facts/mod.rs:23`) ONLY for imports inside a `try` body guarded by an import-failure handler (Python `except ImportError|ModuleNotFoundError|Exception` / tuple containing them / bare `except`, excluding `except`/`else`/`finally` bodies and inner function bodies unless separately guarded; JS/TS `try { ... } catch`).
   - Emit `UnresolvedReason::OptionalImportGuard` (`crates/acdd-core/src/contracts/facts.rs`) in `linker/resolution/imports.rs` via the existing `resolution_coverage.reason_id` column (zero SQLite DDL bump), carry it through `ExternalOccurrence` (`db/lint/types/`), and check it in `unresolved_imports.rs` BEFORE `seen.insert((path, module))` so a guarded import never shadows a later unguarded import of the same module in the same file.
   - Add opt-in `RuleOption::AmbientModules` (default empty) in `crates/acdd-lint/src/settings/` for host-injected runtime modules (`sidecar_sdk`), preserving `manifestless siblings do not leak` unchanged.
3. **Task 3 (`ffi-manifests-and-python-entrypoints`)**:
   - Extend bundled framework manifest schema (`languages/manifests/`) to declare foreign-module export attributes/macros (PyO3, napi-rs, wasm-bindgen, pybind11) mapping exported module names to target ecosystems, plus explicit exported item/member attributes (`#[pymodule]`, `#[pyfunction]`, `#[pymethods]` — never plain `impl` blocks on a `#[pyclass]`). Feed workspace foreign modules into `unresolved_imports.rs` and `Liveness` (`RootReason::Entrypoint`).
   - Parse `[project.gui-scripts]`, `[project.entry-points.*]`, `[tool.poetry.scripts]`, `[tool.poetry.plugins.*]`, and `setup.cfg` `[options.entry_points]` in `parsers/python.rs`. Enhance `seed_colon_manifest_entrypoint` to follow package `Exports` re-exports and root class targets plus their public methods.
4. **Task 4 (`constructor-instantiation-and-liveness`)**:
   - Emit explicit instantiation edges from `new Foo(...)` (`CallForm::Constructor` / `new_expression`) to the resolved class node across OO languages (JS/TS, Java, C#, Kotlin, PHP, C++, Ruby, Python class calls where applicable).
   - Add a `LanguageProfile` hook identifying constructor member declarations (`constructor` in JS/TS, `__init__` in Python, same-name constructors in Java/C#/C++, `__construct` in PHP, `initialize` in Ruby).
   - In unified `Liveness`, propagate liveness to a class's constructor members ONLY when the class receives an incoming live instantiation/call/reference edge (never from `DataOwner` alone), keeping constructors of uninstantiated dead classes reported as dead.
5. **Task 5 (`cargo-bin-and-subprocess-test-edges`)**:
   - Extend `parsers/cargo.rs` and `DependencyRegistry` to discover Cargo binary targets from explicit `[[bin]]`, default `src/main.rs`, and auto-discovered `src/bin/*.rs` / `src/bin/*/main.rs` (honoring `autobins = false`).
   - Link Rust `env!("CARGO_BIN_EXE_<bin>")` (and manifest-declared `assert_cmd` `cargo_bin("<bin>")`) directly to the workspace binary target's `main` node in `linker/rust/`.
   - Introduce a language-filtered opaque-execution hook (`LanguageProfile`) separate from global `dynamic_loader_callees`, requiring explicit workspace target evidence (workspace binary, console script, package module, or package fragment path) before `production_paths.rs` fails open on `exec` or subprocess CLI tests — so JS `child_process.exec("echo hi")`, Python `exec("x=1")`, and Rust `Command::new("true")` remain flagged.

## Non-goals

- Executing or statically simulating arbitrary Python `exec()` into `globals()` to reconstruct intra-package call graphs.
- Lint rule precision fixes owned by [LN-012](LN-012-lint-precision-bench-style-visibility-and-polymorphic-guards.md) (`FileRole::Bench`, CSS `intra_crate_type_homonym`, `over_wide_visibility`, `pass_through`, `test_only_param`).

## Tasks in this milestone

### task: tree-sitter-runtime-upgrade

```yaml
task_ref: tree-sitter-runtime-upgrade
target: "Upgrade tree-sitter runtime to 0.25 and align bundled grammar crates (python, css, bash, swapping tree-sitter-kotlin to tree-sitter-kotlin-ng 1.1.0, and updating any shifted node kinds across profiles) so modern Python match subscripting, CSS @keyframes percentage lists, and Bash multiline command substitutions / brace expansions parse with zero syntax.parse false positives"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-index/Cargo.toml
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/linker/rust/
  - tests/languages/
invariants:
  - 'INV-PARSER-GRAMMAR-CURRENT: Default and `--all-features` grammars (including Kotlin via `tree-sitter-kotlin-ng`) compile cleanly against `tree-sitter 0.25` and parse Python `match[i][m]`, CSS `@keyframes 0%, 100%`, and Bash multiline `$(...)` / `${1:-{\}}` with 0 syntax errors.'
acceptance_criteria:
  - 'AC-1: GIVEN valid Python `match[i][m] = True`, CSS `0%, 100% { ... }` / `25%, 40% { ... }`, and Bash multiline `$(python3 -c "... \" ...")` / `"${1:-{\}}"` fixtures plus genuinely broken syntax fixtures per language, WHEN indexed and linted, THEN valid fixtures emit 0 `syntax.parse` errors, broken fixtures still error, and `cargo check --workspace --all-features` passes.'
status: planned
subtasks:
  - subtask_ref: upgrade-tree-sitter-025-and-kotlin-ng
    title: "Upgrade tree-sitter to 0.25, align all grammar crates, and swap tree-sitter-kotlin 0.3.8 to tree-sitter-kotlin-ng 1.1.0"
  - subtask_ref: adapt-grammar-node-kinds-and-tests
    title: "Adapt any shifted AST node kinds in profiles/linker and add syntax.parse regression tests for Python match, CSS @keyframes, Bash quoting/braces, and Kotlin"
```

- **Wave**: `0` | **Budget**: `~220` net production LOC (excluding `Cargo.lock`). Escalate before `~340`.

### task: stdlib-vocab-and-guarded-imports

```yaml
task_ref: stdlib-vocab-and-guarded-imports
target: "Add missing cross-platform PythonStdlib C-extension modules, expand PyPI aliases, propagate typed optional-import guards from try-body extraction through Reference/typed_facts/resolution_coverage/ExternalOccurrence (checked before seen.insert), and add opt-in ambient_modules on arch.unresolved_import while preserving manifestless-sibling detection"
contract_revision: 1
depends_on:
  - tree-sitter-runtime-upgrade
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
  - crates/acdd-index/src/linker/resolution/imports.rs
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
  - 'INV-IMPORT-GUARD-PROVEN: Only `try`-body imports guarded by an import-failure handler are skipped in `arch.unresolved_import` (checked before `seen.insert`); `except`/`else`/`finally`, nested unguarded functions, and manifestless sibling leaks stay reported.'
acceptance_criteria:
  - 'AC-2: GIVEN `_winapi`/`_overlapped`/`nt` stdlib imports, guarded `try`-body vs unguarded `except`/`else`/`finally`/same-file-later imports, `python-dateutil`/`Pillow` PyPI aliases, opt-in `ambient_modules` (`sidecar_sdk`), AND existing `manifestless siblings do not leak`, THEN all behave per contract and `scripts/generate_vocabularies.py --check` passes.'
status: planned
subtasks:
  - subtask_ref: stdlib-pypi-and-ambient-option
    title: "Add cross-platform Python C-extension stdlib modules, expand PYPI_IMPORT_ALIASES, and add opt-in RuleOption::AmbientModules in acdd-lint"
  - subtask_ref: optional-import-guard-pipeline
    title: "Add declarative try-body import-guard extraction on Reference (with binary codec magic bump), propagate through linker/coverage/ExternalOccurrence, check before seen.insert in unresolved_imports.rs, and update tests and docs"
```

- **Wave**: `1` | **Budget**: `~290` net production LOC. Escalate before `~400`.

### task: ffi-manifests-and-python-entrypoints

```yaml
task_ref: ffi-manifests-and-python-entrypoints
target: "Declare cross-language FFI extension exports (PyO3, napi-rs, wasm-bindgen, pybind11) in bundled framework manifests feeding unresolved_import and Liveness (rooting only exported items and pymethods), and parse PEP 621/Poetry/setup.cfg entry-points with class-target and re-export rooting"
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
  - 'AC-3: GIVEN PyO3 `#[pymodule]`/`#[pymethods]`/`#[pyfunction]` + plain unexported `impl` on `#[pyclass]` (plus `#[napi]`/`#[wasm_bindgen]`/`PYBIND11_MODULE`), Python importing the native module, and PEP 621/Poetry/`setup.cfg` entrypoints (function, class, and re-exported targets), THEN valid exports and entrypoints pass while plain unexported `#[pyclass]` `impl` methods and uncalled helpers stay reported.'
status: planned
subtasks:
  - subtask_ref: manifest-ffi-exports-and-liveness
    title: "Add foreign-module and FFI-entrypoint manifest fields (PyO3, napi, wasm-bindgen, pybind11) and wire into unresolved_imports.rs and Liveness"
  - subtask_ref: python-manifest-entrypoints-and-reexports
    title: "Parse [project.gui-scripts], [project.entry-points.*], Poetry scripts/plugins, and setup.cfg entry_points, root class targets and re-exports in seed_colon_manifest_entrypoint, and add tests"
```

- **Wave**: `2` | **Budget**: `~260` net production LOC. Escalate before `~360`.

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
  - 'AC-4: GIVEN a live JS/TS (and OO) class instantiated with `new TranscriptLog(...)` and an uninstantiated dead class `UnusedLog` with `constructor(...)`, WHEN `dead_tails` runs, THEN `TranscriptLog.constructor` is live and `UnusedLog.constructor` stays reported as dead.'
status: planned
subtasks:
  - subtask_ref: oo-instantiation-edges
    title: "Emit instantiation edges from constructor expressions (`new Foo(...)`) to target classes in extractor/linker"
  - subtask_ref: profile-constructor-hook-and-liveness
    title: "Add LanguageProfile constructor-member hook, propagate instantiation-gated liveness in Liveness, and add live-vs-dead constructor tests"
```

- **Wave**: `3` | **Budget**: `~220` net production LOC. Escalate before `~320`.

### task: cargo-bin-and-subprocess-test-edges

```yaml
task_ref: cargo-bin-and-subprocess-test-edges
target: "Discover all Cargo binary targets ([[bin]], src/main.rs, src/bin/*.rs, src/bin/*/main.rs, respecting autobins = false), link Rust env!(CARGO_BIN_EXE_*) and manifest-declared cargo_bin() to workspace binary main nodes, add language-filtered workspace-gated exec/subprocess CLI boundaries in production_paths.rs, and update docs/reference/languages.md"
contract_revision: 1
depends_on:
  - constructor-instantiation-and-liveness
tags:
  - default
scope:
  - crates/acdd-index/src/languages/manifests/
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/programming/rust/
  - crates/acdd-index/src/languages/programming/python/
  - crates/acdd-index/src/languages/programming/typescript/
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/linker/rust/
  - crates/acdd-index/src/db/traversal/liveness/
  - crates/acdd-index/src/db/lint/hygiene/production_paths.rs
  - tests/languages/
  - tests/query_context/
  - docs/reference/languages.md
invariants:
  - 'INV-CARGO-BIN-PROVEN-EDGE: Rust `CARGO_BIN_EXE_<bin>` / manifest-declared `cargo_bin` emits real graph edges to the target binary `main`; language-filtered `exec`/subprocess fail-open requires workspace target evidence and never masks `exec("x=1")`, JS `child_process.exec("echo hi")`, or `Command::new("true")`.'
acceptance_criteria:
  - 'AC-5: GIVEN Rust `CARGO_BIN_EXE_*` / `cargo_bin` tests (covering `[[bin]]`, `src/bin/`, `autobins = false`), Python CLI subprocess tests, Python `exec()` fragment tests, AND negative fixtures (`exec("x=1")`, JS `child_process.exec("echo hi")`, `Command::new("true")`), THEN workspace tests pass and all negative fixtures stay reported.'
  - 'AC-6: GIVEN updated `docs/reference/languages.md`, WHEN `acdd docs check`, `acdd validate`, `acdd lint --categories all`, and `acdd lint eval` run, THEN all pass.'
status: planned
subtasks:
  - subtask_ref: cargo-bin-discovery-and-linker
    title: "Discover explicit and auto-discovered Cargo [[bin]] targets (honoring autobins = false) and link env!(CARGO_BIN_EXE_*) / manifest cargo_bin to binary main nodes"
  - subtask_ref: language-scoped-subprocess-and-exec-boundaries
    title: "Add language-filtered workspace-gated exec/subprocess boundary hook in production_paths.rs, add positive/negative tests, and update docs/reference/languages.md"
```

- **Wave**: `4` | **Budget**: `~250` net production LOC. Escalate before `~350`.

## Verification

`python3 scripts/generate_vocabularies.py --check && acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, plus `cargo test --workspace --all-targets` and `cargo check --workspace --all-features`.

## Risks

| Risk | Control |
|---|---|
| `tree-sitter 0.25` + `tree-sitter-kotlin-ng 1.1.0` shift minor node kinds in optional languages. | Task 1 runs `cargo check --workspace --all-features` and language tests across all profiles. |
| Adding a field to binary-encoded `Reference` breaks stale local/linked `local_facts` caches. | Task 2 bumps `LOCAL_FACTS_BINARY_MAGIC` in `typed_facts/mod.rs:23` and uses existing `resolution_coverage.reason_id` (`UnresolvedReason::OptionalImportGuard`), invalidating stale fact caches cleanly with zero DDL bump. |
| Broadening `exec` or constructor propagation weakens `dead_tails` or `test_without_production_path`. | Language-filtered workspace-evidence gate + instantiation-only propagation + mandatory negative fixtures (`UnusedLog.constructor`, `exec("x=1")`, JS `child_process.exec`, `Command::new("true")`). |
