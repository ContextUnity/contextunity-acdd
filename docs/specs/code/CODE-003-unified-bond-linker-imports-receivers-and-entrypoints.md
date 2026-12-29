---
id: CODE-003-unified-bond-linker-imports-receivers-and-entrypoints
title: "Unified Bond linker: single import & PathExpr resolver, collision-free TypeOrigin receivers, and language-free ProgramUnitLinkage / FFI / constructor / closure liveness"
spec: contract
status: planned
track: code
binary: acdd-code
release: "v0.10"
supersedes:
  - LS-019-parser-runtime-ffi-modules-guarded-imports-and-entrypoints
  - LS-020-python-stdlib-receiver-inference-and-coverage-fidelity
  - LS-023-program-units-entry-roots-and-escaping-callables
  - LS-025-shell-semantics-and-workspace-file-references
depends_on:
  - CODE-002-two-plane-facts-valence-delta-and-kernel-staging
  - CORE-003-wave2-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-code/AGENTS.md
  - crates/acdd-code/build_manifests.rs
  - crates/acdd-code/src/linker/
  - crates/acdd-code/src/languages/
  - crates/acdd-code/src/spectrum/
  - crates/acdd-code/src/lint_contract/
  - crates/acdd-code/vocabularies/
  - crates/acdd-code/tests/
  - scripts/generate_vocabularies.py
  - scripts/live-corpus/manifest.json
  - docs/reference/configuration.md
  - docs/reference/acdd.md
  - docs/reference/mcp-tools.md
  - docs/reference/languages.md
  - docs/reference/framework-manifests.md
invariants:
  - 'INV-IMPORT-RESOLVER-SINGLE-OWNER: One shared import and `PathExpr` resolver in `crates/acdd-code/src/linker/` enforces `INV-EXTERNAL-REQUIRES-NO-WORKSPACE-CANDIDATE` across C/C++ `<...>` include roots (`include/`, `arch/*/include/`, `tools/include/`), Python `sys.path[0]` sibling imports, `try`-guarded `OptionalImportGuard` (excluding `except`/`else`/`finally` and nested functions), cross-platform stdlib/PyPI aliases, opt-in `ambient_modules` / `package_fragments` (`syntax_rules`), Bash transitive `source` closures, and dynamic loader/subprocess file targets.'
  - 'INV-BUILTIN-RECEIVER-COLLISION-FREE: Intra-file return/type transfers evaluate bottom-up as compact summaries over condensed Tarjan SCCs (single pass on acyclic SCCs, bounded `<= 8` fail-closed widening inside cyclic SCCs, cross-file reads strictly via published `ValenceShell` `ReturnContract`s); proven `TypeOrigin::External` / `Builtin` receivers (Python literals, comprehensions, stdlib constructors/factories, `self.<attr>` propagation, verified external superclasses, and JS+TS WebIDL DOM rules) short-circuit to `External` before workspace method-name lookup while untyped parameters stay `UnresolvedReceiverType`.'
  - 'INV-CONSTRUCTOR-INSTANTIATION-GATED: Constructors require an incoming live `Instantiates` edge (`new Foo(...)`) and stay dead when the owning class is never instantiated.'
  - 'INV-INLINE-CALLABLE-OWNER-LIVENESS: Escaping value-position closures, event callbacks, returned callables, and `is_iife_callee` targets inherit lexical-owner liveness while `ProgramUnitLinkage`, FFI manifests (`PyO3` `#[pymodule]/#[pyfunction]/#[pymethods]`, `napi-rs`, `wasm-bindgen`, `pybind11`), PEP 621/Poetry/`setup.cfg`, and Cargo `[[bin]]`/`CARGO_BIN_EXE_*` root `Liveness` with zero Rust path or `"<lambda>"` literals in `store/` or `spectrum/`.'
acceptance_criteria:
  - 'AC-1: GIVEN C kernel `<linux/foo.h>` vs `<stdio.h>` vs ambiguous `<asm/types.h>`, Python `sys.path[0]` sibling imports (`import configure as setup`), `try`-guarded imports, `_overlapped`/`_msi`/`ntpath`/`Pillow->PIL`, `generate_vocabularies.py --check`, opt-in `package_fragments`, Bash `source "$(dirname "$0")/..."` + `PathExpr` (`PathAnchor::{ScriptDir, Unknown}`, `sudo/jq/systemctl/pacman`, kill-criterion-gated heredocs), and Python `SourceFileLoader`/subprocess tests, WHEN linked and linted, THEN `Bond` and `arch.unresolved_import` agree 1:1, Omarchy `fail`/`pass` unresolved drops from `11,803` to `0` (`>= 90%` Bash Resolution Health), and negative fixtures (`manifestless siblings`, `Command::new("true")`, `exec("x=1")`, `--missing-token`) stay flagged.'
  - 'AC-2: GIVEN workspace classes defining `.get`/`.execute`/`.append`/`.close`, subclasses of `BaseHTTPRequestHandler`, plain `.js` WebIDL DOM calls, and scoped/cross-stylesheet CSS `var(--token)`, WHEN linked, THEN proven builtin/stdlib/external-superclass/JS-DOM receivers resolve as `External` (`0` collision rows, MemPalace `unresolved_receiver_type` `< 15%`, `col.get()` and `backend.close()` retained unresolved), CSS tokens resolve without symbol leakage, and cold == delta Merkle parity holds.'
  - 'AC-3: GIVEN `ProgramUnitLinkage`, FFI/PEP 621/Cargo `[[bin]]` (`autobins = false`, test -> `main` edges visible in `impact`/`tests`), `edit_pulse/rules.rs` root files (`name == "main"`, bare `main.rs`), live `new TranscriptLog()` vs dead `UnusedLog`, and JS/HTML `addEventListener` callbacks & IIFEs vs dead `const unused = () => {}`, WHEN `Liveness` and `./scripts/verify-live-corpus.sh` run across all 7+1 control repositories, THEN zero Rust path/`"<lambda>"` hardcodes remain in `store/` or `spectrum/` and ratcheted live-corpus bounds pass.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# CODE-003: Unified `Bond` linker: single import & `PathExpr` resolver, collision-free `TypeOrigin` receivers, and language-free `ProgramUnitLinkage` / FFI / constructor / closure liveness

Building on `CODE-002`'s `ValenceShell` / `CoreBody` plane split ([ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)), `CODE-003` unifies cross-file and intra-file resolution inside `crates/acdd-code` (superseding `LS-019`, `LS-020`, `LS-023`, and `LS-025`) with strictly non-overlapping `cli/provider/` boundaries reserved for `GW-003`.

## Supersedes

| Retired Spec ID | Disposition in `CODE-003` |
|---|---|
| `LS-019-parser-runtime-ffi-modules-guarded-imports-and-entrypoints` | Shared `try`-body `OptionalImportGuard`, `_overlapped`/`_msi`/`ntpath`/`Pillow->PIL`, `generate_vocabularies.py --check`, `PyO3` / `napi-rs` / `wasm-bindgen` / `pybind11` FFI manifests, PEP 621/Poetry/`setup.cfg`, and Cargo `[[bin]]` test->`main` edges |
| `LS-020-python-stdlib-receiver-inference-and-coverage-fidelity` | `TypeOrigin::External` short-circuit (`sqlite3.connect`, `open`, `Path`, `threading.Condition`, `BaseHTTPRequestHandler`), JS+TS WebIDL parity, CSS `var(--token)`, and declarative `package_fragments` |
| `LS-023-program-units-entry-roots-and-escaping-callables` | `ProgramUnitLinkage` rooting, `edit_pulse/rules.rs` root migration, instantiation-gated constructors, and `is_iife_callee` + escaping closure liveness removing `"<lambda>"` and Rust path hardcodes from `store/` and `spectrum/` |
| `LS-025-shell-semantics-and-workspace-file-references` | `PathExprSpec` (`PathAnchor::{ScriptDir, Unknown}`), single-step constant propagation, Bash transitive `source` closures, `sudo/jq/systemctl/pacman` precedence, loader/subprocess targets, and kill-criterion-gated heredocs |

## Quantified Baseline and Target

| Linker / Liveness Defect Class | Measured Baseline | `CODE-003` Target |
|---|---|---|
| Omarchy Bash `no_lexical_candidate` (`source "$..."/base-test.sh`) | `17,973` unresolved (`11,803` `fail`/`pass` alone) | **`0` `fail`/`pass` unresolved**, Bash Resolution Health **`>= 90%`** |
| MemPalace `unresolved_receiver_type` from workspace method collisions | `47.4%` collision share of `unresolved_receiver_type` | **`0` collision rows**; total `unresolved_receiver_type` **`< 15%`** |
| MemPalace & Omarchy `test_without_production_path` cross-artifact FPs | `161` false positives + `test_captive_dns.py` FP | **`0` false positives** on workspace `PathExpr` targets; negative fixtures retained |
| Non-package Python `sys.path[0]` sibling imports (`typing_setup.py -> configure.py`) | Linker `External` vs lint -> false `phantom_tested` | **100% shared import resolver**; `0` false `phantom_tested` |
| Hardcoded Rust entry paths & `"<lambda>"` in `store/`/`spectrum/` + HTML/JS IIFE FPs | Hardcoded `src/main.rs`/`build.rs`/`"<lambda>"`; `vibes-studio.html` IIFE dead | **`0` language hardcodes in `store/`/`spectrum/`**; **`0` escaping callback/IIFE false `dead_tails`** |
| C/C++ `<linux/...>` workspace headers vs stdlib `<stdio.h>` | Unresolved workspace `<...>` headers | **Include-root `<...>` resolution**, `<stdio.h>` `External`, ambiguous `<asm/types.h>` fail-closed |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0010](../../adr/0010-static-value-flow-and-receiver-resolution.md) | Preserves bounded static data-flow (`2..=8` `Orbital` `possible_calls`, fail-closed `> 8` widening, zero dynamic execution). |
| [ADR 0011](../../adr/0011-language-linkers-and-framework-manifests.md) | Framework FFI rules, `assert_cmd` `cargo_bin`, stdlib hierarchies, WebIDL JS/TS rules, and `package_fragments` live declaratively in manifests. |
| [ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md) | Keeps `CodeProviderClient` / `crates/acdd-code/src/cli/provider/` untouched in Wave 3 and routes import/`PathExpr` facts through single owners with `cold == delta` Merkle parity. |

## Tasks in this milestone

### task: shared-import-resolver-python-guards-and-fragments

```yaml
task_ref: shared-import-resolver-python-guards-and-fragments
target: "Unify Bond and arch.unresolved_import behind one import resolver and a named BondPass linker stage registry (ImportsPass -> TypeResolutionPass -> ReceiverPass -> ValueFlowPass -> EntrypointPass with explicit input/output contracts) enforcing INV-EXTERNAL-REQUIRES-NO-WORKSPACE-CANDIDATE, Python sys.path[0] siblings, try-body OptionalImportGuard, cross-platform vocabularies (_overlapped/_msi/ntpath, Pillow->PIL, generate_vocabularies.py --check), ambient_modules, and declarative package_fragments"
max_net_loc: 450
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/linker/resolution/imports.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/unresolved_imports.rs
  - crates/acdd-code/src/languages/manifests/syntax.rs
  - crates/acdd-code/src/languages/manifests/syntax_validation.rs
  - crates/acdd-code/src/languages/programming/python/
  - crates/acdd-code/src/languages/programming/typescript/imports.rs
  - crates/acdd-code/vocabularies/
  - scripts/generate_vocabularies.py
  - crates/acdd-code/src/lint_contract/settings/
  - crates/acdd-code/tests/linker.rs
  - crates/acdd-code/tests/linker/imports/
  - docs/reference/configuration.md
  - docs/reference/acdd.md
  - docs/reference/mcp-tools.md
invariants:
  - 'INV-IMPORT-RESOLVER-SINGLE-OWNER: `Bond` and `arch.unresolved_import` share one resolver enforcing `INV-EXTERNAL-REQUIRES-NO-WORKSPACE-CANDIDATE`; `OptionalImportGuard` excludes `except`/`else`/`finally` and nested functions; and `package_fragments` loads as declarative `syntax_rules` with fail-closed removal.'
acceptance_criteria:
  - 'AC-1: `sys.path[0]` sibling imports resolve while manifestless non-siblings fail; `_overlapped`/`_msi`/`ntpath`/`Pillow->PIL` pass `scripts/generate_vocabularies.py --check`; JS `try/catch` and Python `try`-body guards check before `seen.insert`; and opt-in `ambient_modules` + `package_fragments` preserve `cold == delta` parity.'
status: planned
subtasks:
  - subtask_ref: unify-import-resolver-and-python-siblings-guards
    title: "Share import resolver across Bond and unresolved_imports.rs, add sys.path[0] siblings, and enforce try-body OptionalImportGuard rules"
  - subtask_ref: sync-vocabularies-ambient-modules-and-fragments
    title: "Update C-extension/PyPI vocabularies (verified by generate_vocabularies.py --check), opt-in ambient_modules, and declarative package_fragments"
```

### task: python-typeorigin-receivers-and-external-superclasses

```yaml
task_ref: python-typeorigin-receivers-and-external-superclasses
target: "Evaluate intra-file return/type transfers bottom-up as compact summaries over condensed Tarjan SCCs (bounded <= 8 fail-closed widening inside cyclic SCCs, reading cross-file returns from published ValenceShell ReturnContracts), propagate TypeOrigin::External across Python literals, comprehensions, stdlib factories (sqlite3.connect, open, Path, threading.Condition), self.<attr>, and verified external superclasses (BaseHTTPRequestHandler) short-circuiting before workspace collisions, harden structural polymorphism (transitive ContractKind for aliased/re-exported/subclassed Protocol, transitive ABC, and TS abstract class; @staticmethod symmetry; excluding Python __slots__/__doc__/ClassVar/_private from MemberRequirement::Data; blocking non-property methods from satisfying Data requirements; and explicit PolymorphicDispatch::StructuralOverflow diagnostic instead of silent target drops), split 976-LOC linker/python/profile_linker.rs along domain seams below 650 prod LOC, remove ACDD_PROFILE_LINKER eprintln! from linker/mod.rs, and replace linker interner .expect() panics with typed CodeError returns"
max_net_loc: 440
contract_revision: 2
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/linker/mod.rs
  - crates/acdd-code/src/linker/facts/
  - crates/acdd-code/src/linker/model/structural.rs
  - crates/acdd-code/src/linker/typescript/members.rs
  - crates/acdd-code/src/linker/value_flow/
  - crates/acdd-code/src/linker/python/
  - crates/acdd-code/src/linker/resolution/value_flow_phase/
  - crates/acdd-code/tests/receivers/python/
invariants:
  - 'INV-BUILTIN-RECEIVER-COLLISION-FREE: Proven builtin/stdlib and verified external-superclass receivers resolve `External` regardless of workspace method-name homonyms while untyped `col.get()` and `backend.close()` stay unresolved.'
acceptance_criteria:
  - 'AC-2: Python builtin/stdlib `.get`/`.execute`/`.append`/`.close` calls under workspace homonyms and `BaseHTTPRequestHandler` `self.send_*` resolve as `External`, MemPalace collision rows drop to `0`, aliased/subclassed `Protocol` / transitive `ABC` / `@staticmethod` / TS `abstract class` structural polymorphism contracts resolve accurately without silent cap drops or `(Data, Callable)` false matches, and negative fixtures `col.get()` / `backend.close()` stay flagged.'
status: planned
subtasks:
  - subtask_ref: propagate-external-and-stdlib-factory-type-origins
    title: "Track TypeOrigin::External on Python literals, comprehensions, sqlite3.connect/open/Path/threading.Condition, and self.<attr>"
  - subtask_ref: external-superclass-short-circuit-and-negatives
    title: "Short-circuit verified external-superclass self.<member> calls ahead of workspace collisions and test col.get()/backend.close() negatives"
```

### task: webidl-js-parity-and-css-custom-properties

```yaml
task_ref: webidl-js-parity-and-css-custom-properties
target: "Bring web.toml WebIDL DOM rules to JS/TS parity and resolve scoped and cross-stylesheet CSS var(--token) references without symbol leakage"
max_net_loc: 380
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/linker/html/
  - crates/acdd-code/src/languages/markup/css.rs
  - crates/acdd-code/src/languages/manifests/web/
  - crates/acdd-code/tests/framework_manifests/mod.rs
  - crates/acdd-code/tests/framework_manifests/web/
invariants:
  - 'INV-BUILTIN-RECEIVER-COLLISION-FREE: WebIDL DOM rules apply identically to `.js` and `.ts`, and CSS `var(--token)` resolves across imported and class-scoped sheets with zero symbol leakage.'
acceptance_criteria:
  - 'AC-2: Plain `.js` WebIDL DOM calls and scoped/cross-sheet CSS `var(--token)` pass positive and cold/delta parity tests, while `--missing-token` remains unresolved with zero leaked CSS symbols.'
status: planned
subtasks:
  - subtask_ref: enable-webidl-js-parity-and-css-var-resolution
    title: "Enable JS parity in web.toml and resolve scoped/cross-sheet CSS var(--token) in css.rs and linker/html/scripts.rs"
  - subtask_ref: verify-webidl-css-and-missing-token-negatives
    title: "Add positive, --missing-token negative, and cold/delta parity tests under tests/framework_manifests/web/"
```

### task: instantiation-gated-constructors-and-escaping-closures

```yaml
task_ref: instantiation-gated-constructors-and-escaping-closures
target: "Gate OO constructor liveness on live Instantiates edges (new Foo(...)) and propagate lexical-owner liveness to escaping value-position closures and is_iife_callee targets while deleting hardcoded '<lambda>' literals"
max_net_loc: 360
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/languages/programming/typescript/mod.rs
  - crates/acdd-code/src/spectrum/traversal/liveness/graph.rs
  - crates/acdd-code/tests/query_context.rs
  - crates/acdd-code/tests/query_context/liveness_closures/
invariants:
  - 'INV-CONSTRUCTOR-INSTANTIATION-GATED: Constructors become live solely via incoming live `Instantiates` edges.'
  - 'INV-INLINE-CALLABLE-OWNER-LIVENESS: Escaping closures, event callbacks, and `is_iife_callee` targets inherit lexical-owner liveness with zero `"<lambda>"` string hardcodes in `store/` or `spectrum/`.'
acceptance_criteria:
  - 'AC-3: Live `new TranscriptLog()` and JS/HTML `addEventListener` callbacks / IIFEs stay live, uninstantiated `UnusedLog` and `const unused = () => {}` stay dead, and zero `"<lambda>"` literals remain in `store/` or `spectrum/`.'
status: planned
subtasks:
  - subtask_ref: gate-constructors-and-wire-iife-escaping-closures
    title: "Wire Instantiates constructor gating and value-position/is_iife_callee escaping closure edges in liveness/graph.rs and typescript/mod.rs"
  - subtask_ref: remove-lambda-hardcode-and-test-closure-matrix
    title: "Remove '<lambda>' and main-path hardcodes from spectrum/traversal/liveness/graph.rs and test positive/negative constructor and closure liveness matrices"
```

### task: c-include-roots-and-stdlib-headers

```yaml
task_ref: c-include-roots-and-stdlib-headers
target: "Resolve C/C++ <...> workspace include roots (include/, arch/*/include/, tools/include/), classify <stdio.h> as External, and fail closed on ambiguous <asm/types.h> matches"
max_net_loc: 320
contract_revision: 1
depends_on:
  - shared-import-resolver-python-guards-and-fragments
tags:
  - default
scope:
  - crates/acdd-code/src/linker/resolution/imports.rs
  - crates/acdd-code/src/languages/support/c_family.rs
  - crates/acdd-code/src/languages/programming/c.rs
  - crates/acdd-code/src/languages/programming/cpp.rs
  - crates/acdd-code/tests/linker.rs
  - crates/acdd-code/tests/linker/c_includes/
invariants:
  - 'INV-IMPORT-RESOLVER-SINGLE-OWNER: Workspace `<...>` header resolution checks declared include roots (`include/`, `arch/*/include/`, `tools/include/`), emits `External` only when zero workspace candidates match (`<stdio.h>`), and fails closed on ambiguous multi-arch matches (`<asm/types.h>`).'
acceptance_criteria:
  - 'AC-1: `<linux/foo.h>` resolves deterministically across kernel include roots, `<stdio.h>` resolves as `External`, and ambiguous `<asm/types.h>` stays fail-closed.'
status: planned
subtasks:
  - subtask_ref: resolve-c-include-roots-and-ambiguity-bounds
    title: "Add include/, arch/*/include/, and tools/include/ resolution and fail-closed ambiguity handling in c_family.rs, c.rs, and cpp.rs"
  - subtask_ref: verify-c-include-positive-external-and-ambiguous-cases
    title: "Add fixture coverage for <linux/foo.h>, <stdio.h>, and ambiguous <asm/types.h> in tests/linker/c_includes/"
```

### task: declarative-pathexpr-shell-closure-and-heredoc-regions

```yaml
task_ref: declarative-pathexpr-shell-closure-and-heredoc-regions
target: "Implement declarative PathExpr (PathAnchor::{ScriptDir, Unknown}, single-step constant propagation, Unresolved(DynamicPath); zero language literals or unsampled RSS probes in linker/resolution/path_expr.rs under ARCH-NO-HARDCODED-LANG-IN-GENERIC & PERF-NO-RSS-PROBE-IN-RESOLUTION), Bash transitive source closures + workspace Executable/command matrix (sudo/jq/systemctl/pacman), Python Path(__file__)/loader/subprocess extraction (editing existing files only since languages/programming/{python,typescript}/ and linker/ sit at 15/15 wide_directory cap), loader/subprocess targets in production_paths.rs, and kill-criterion-gated heredoc EmbeddedRegions"
max_net_loc: 450
contract_revision: 2
depends_on:
  - c-include-roots-and-stdlib-headers
tags:
  - default
scope:
  - crates/acdd-code/src/linker/resolution/mod.rs
  - crates/acdd-code/src/linker/resolution/path_expr.rs
  - crates/acdd-code/src/languages/programming/bash.rs
  - crates/acdd-code/src/languages/programming/python/
  - crates/acdd-code/src/languages/programming/typescript/imports.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/production_paths.rs
  - crates/acdd-code/tests/linker.rs
  - crates/acdd-code/tests/linker/path_expr/
invariants:
  - 'INV-IMPORT-RESOLVER-SINGLE-OWNER: Dynamic Bash `source` paths with `$` stay represented via `PathExpr` (`PathAnchor::{ScriptDir, Unknown}`), unique workspace `Executable` commands resolve ahead of `External`, and heredoc `EmbeddedRegion` extraction enforces its parser-overhead kill criterion.'
acceptance_criteria:
  - 'AC-1: `$(dirname "$0")`, `ROOT=...`, `Path(__file__).parents[1]`, `path.join(__dirname, ...)`, `sudo/jq/systemctl/pacman`, Omarchy `fail`/`pass` (`11,803 -> 0`), MemPalace loader/subprocess tests (`161 -> 0` FPs), and kill-criterion-gated heredoc fixtures pass while `Command::new("true")` and `exec("x=1")` stay flagged.'
status: planned
subtasks:
  - subtask_ref: resolve-pathexpr-anchors-and-bash-source-closure
    title: "Resolve PathAnchor::{ScriptDir, Unknown}, single-step constant propagation, Bash transitive source closures, and sudo/jq/systemctl/pacman command precedence"
  - subtask_ref: connect-loader-targets-and-heredoc-embedded-regions
    title: "Connect SourceFileLoader/subprocess PathExpr targets in production_paths.rs and add kill-criterion-gated heredoc EmbeddedRegion extraction in bash.rs"
```

### task: program-unit-linkage-ffi-and-entrypoint-roots

```yaml
task_ref: program-unit-linkage-ffi-and-entrypoint-roots
target: "Root Liveness via ProgramUnitLinkage::Executable, FFI manifests (PyO3 #[pymodule]/#[pyfunction]/#[pymethods] leaving plain #[pyclass] impls unrooted, napi-rs, wasm-bindgen, pybind11 under languages/manifests/{rust,python,typescript}/ keeping manifests/ <= 15 entries), PEP 621/Poetry/setup.cfg entrypoints, and Cargo [[bin]]/CARGO_BIN_EXE_* test->main edges while removing remaining Rust path hardcodes from spectrum/"
max_net_loc: 450
contract_revision: 2
depends_on:
  - shared-import-resolver-python-guards-and-fragments
  - instantiation-gated-constructors-and-escaping-closures
tags:
  - default
scope:
  - crates/acdd-code/build_manifests.rs
  - crates/acdd-code/src/languages/dependency_registry/
  - crates/acdd-code/src/languages/profile/
  - crates/acdd-code/src/languages/manifests/build_manifest.rs
  - crates/acdd-code/src/languages/manifests/rust/
  - crates/acdd-code/src/languages/manifests/python/
  - crates/acdd-code/src/languages/manifests/typescript/
  - crates/acdd-code/src/linker/rust/
  - crates/acdd-code/src/spectrum/traversal/liveness/nodes.rs
  - crates/acdd-code/src/spectrum/traversal/liveness/roots.rs
  - crates/acdd-code/src/spectrum/traversal/liveness/reachability.rs
  - crates/acdd-code/src/spectrum/traversal/liveness/test_drivers.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/unused_public_api/
  - crates/acdd-code/src/reader/edit_pulse/rules.rs
  - crates/acdd-code/tests/query_context.rs
  - crates/acdd-code/tests/query_context/entrypoints/
invariants:
  - 'INV-INLINE-CALLABLE-OWNER-LIVENESS: Generic `store/` and `spectrum/` modules contain zero `src/main.rs`, `src/bin/`, or `build.rs` hardcodes; `ProgramUnitLinkage`, FFI manifests, PEP 621/Poetry/`setup.cfg`, and Cargo `[[bin]]` targets drive `Liveness` and `edit_pulse/rules.rs` declaratively.'
acceptance_criteria:
  - 'AC-3: PyO3 exports root while plain `#[pyclass]` `impl` blocks stay reported; PEP 621/Poetry/`setup.cfg` function/class/re-export targets root cleanly; Cargo `[[bin]]` (`autobins = false`) + `CARGO_BIN_EXE_*` emit real test -> `main` edges visible in `impact`/`tests`; and `edit_pulse/rules.rs` checks `name == "main"` and bare `main.rs` via declared root metadata.'
status: planned
subtasks:
  - subtask_ref: wire-ffi-pep621-and-cargo-bin-entrypoints
    title: "Add FFI manifests (PyO3, napi-rs, wasm-bindgen, pybind11), PEP 621/Poetry/setup.cfg entrypoints, and Cargo [[bin]] test->main edges"
  - subtask_ref: migrate-liveness-roots-and-edit-pulse-root-files
    title: "Drive Liveness roots and edit_pulse/rules.rs from ProgramUnitLinkage and manifest root metadata with zero Rust path literals in store/ or spectrum/"
```

### task: bond-live-corpus-ratchet-and-docs

```yaml
task_ref: bond-live-corpus-ratchet-and-docs
target: "Verify all 7+1 control repositories across the unified Bond linker, ratchet scripts/live-corpus/manifest.json bounds, rewrite crates/acdd-code/AGENTS.md for the unified Bond linker (TypeOrigin, ProgramUnitLinkage, FFI/constructor/closure liveness) per ADR 0022 + ADR 0023, and update language and framework-manifest reference docs"
max_net_loc: 220
contract_revision: 1
depends_on:
  - python-typeorigin-receivers-and-external-superclasses
  - webidl-js-parity-and-css-custom-properties
  - instantiation-gated-constructors-and-escaping-closures
  - c-include-roots-and-stdlib-headers
  - declarative-pathexpr-shell-closure-and-heredoc-regions
  - program-unit-linkage-ffi-and-entrypoint-roots
tags:
  - default
scope:
  - crates/acdd-code/AGENTS.md
  - scripts/live-corpus/manifest.json
  - docs/reference/languages.md
  - docs/reference/framework-manifests.md
invariants:
  - 'INV-IMPORT-RESOLVER-SINGLE-OWNER: All 7+1 control repositories pass `./scripts/verify-live-corpus.sh` with ratcheted resolution coverage and zero `store/`/`spectrum/` language hardcodes.'
acceptance_criteria:
  - 'AC-3: Omarchy Bash Resolution Health reaches `>= 90%` (`0` `fail`/`pass` unresolved), MemPalace `unresolved_receiver_type` drops to `< 15%` (`0` collisions), `cold == delta` Merkle parity holds, and `acdd docs check` + `acdd validate` pass.'
status: planned
subtasks:
  - subtask_ref: update-languages-and-manifest-reference-docs
    title: "Update docs/reference/languages.md and docs/reference/framework-manifests.md for Bond import, receiver, PathExpr, and FFI semantics"
  - subtask_ref: ratchet-live-corpus-bond-thresholds
    title: "Run ./scripts/verify-live-corpus.sh across all 7+1 control repos and ratchet scripts/live-corpus/manifest.json"
```
