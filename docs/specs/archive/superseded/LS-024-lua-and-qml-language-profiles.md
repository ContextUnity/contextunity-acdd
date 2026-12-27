---
id: LS-024-lua-and-qml-language-profiles
title: "Lua (default) and QML / QML-JS (all-languages) profiles with embedded directive preludes"
spec: contract
status: cancelled
cancellation_reason: "superseded by CODE-010"
depends_on:
  - LS-021-parser-runtime-025-and-grammar-fidelity
  - LS-023-program-units-entry-roots-and-escaping-callables
guidance:
  hitl: pro
owners:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-index/Cargo.toml
  - crates/acdd-index/vocabularies/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/models/tags.rs
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/traversal/liveness/
  - scripts/
  - tests/languages/
  - tests/query_context/
  - README.md
  - INSTALL.md
  - docs/reference/acdd.md
  - docs/reference/languages.md
  - docs/reference/mcp-setup.md
  - website/
  - ROADMAP.md
  - docs/milestones/LS-024-lua-and-qml-language-profiles.md
invariants:
  - 'INV-EMBEDDED-REGION-SINGLE-OWNER: Host/guest embedded source regions (HTML `<script>`, Vue `<script>`, QML-JS `.pragma`/`.import` directive preludes, and future shell heredocs) share one byte-preserving `EmbeddedRegion` / prelude-masking owner so line and byte offsets never drift.'
  - 'INV-QML-EXPRESSIONS-REUSE-TS: QML inline JS/TS expression extraction delegates to the existing TypeScript expression owner (proven by Wave 0 parity spike; kill criterion triggers re-plan before Wave 1 if more than a thin adapter is needed) rather than duplicating an expression walker.'
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Lua and QML/QML-JS semantics (including `require`, `qmldir`, `on<Signal>:` handlers, `.pragma library`, and `.import`) live strictly inside their profiles and linkers with zero hardcoded host globals (host-injected runtime globals such as Hyprland `o.*` remain honestly `Unresolved`).'
acceptance_criteria:
  - 'AC-1: GIVEN `lang-lua` (`tree-sitter-lua = "0.5.0"`) enabled in `default` Cargo features, WHEN `.lua` files and `#!/usr/bin/env lua` / `luajit` scripts using `function a.b()`, `local function`, `a:method()`, table-field functions, and `require("a.b")` (`a/b.lua`, `a/b/init.lua`) are indexed, THEN declarations, visibility (`local` vs returned-table export), and `require` edges resolve cleanly with 0 parse errors on 100/100 Omarchy `.lua` files. Proof: Lua language corpus and live-corpus check.'
  - 'AC-2: GIVEN `lang-qml` (`tree-sitter-qmljs = "0.3.1"`, depending on `lang-typescript`) in `all-languages` (and included in installed release binaries), WHEN `.qml` files with root components, `property`/`signal`/`function` members, `id:` bindings, uppercase `<Component> { }` instantiation, `import "X.js" as X`, `qmldir`, `pragma Singleton`, and `on<Signal>:` handlers are indexed, THEN 218/218 Omarchy `.qml` files parse with 0 errors and cross-file component/JS edges link cleanly. Proof: QML parity spike, corpus tests, and live-corpus check.'
  - 'AC-3: GIVEN `.js` files starting with QML-JS `.pragma library` or `.import "Other.js" as Other` / `.import QtQuick 2.0 as Q` preludes, WHEN detected via `LS-022` dialect content claims and masked byte-for-byte via `EmbeddedRegion`, THEN all 11 Omarchy QML-JS files parse with 0 `syntax.parse` errors, `.import "Other.js" as Other` resolves `Other.fn()`, `.import QtQuick` classifies `External`, and `.pragma library` marks top-level functions exported without shifting line numbers. Proof: QML-JS dialect tests.'
  - 'AC-4: GIVEN live-corpus verification on pinned `omarchy @ 28a6604f0537141304416775c67f97e2240bd0c8` (built with `--features all-languages`), sibling repos, and `contextunity-acdd`, WHEN run, THEN 100/100 `.lua` and 218/218 `.qml` files index cleanly, QML-JS parse errors = 0, `shell/` indexed source share reaches `>= 95%`, `shell/**/*.js` `dead_tails` drops sharply, and `contextunity-acdd` stays at 0 findings. Proof: live-corpus verification report, updated `docs/reference/languages.md` + `website/`, and full workspace gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LS-024: Lua (`default`) and QML / QML-JS (`all-languages`) profiles with embedded directive preludes

Live probes on `omarchy` with `tree-sitter 0.25.10` proved that:
- `tree-sitter-lua 0.5.0` (ABI 15, `< 0.2 MiB` binary overhead) parses **100 / 100** Omarchy `.lua` files cleanly with zero `ERROR` nodes — fitting cleanly into `default` Cargo features for wide Lua/Neovim/Hyprland/scripting coverage.
- `tree-sitter-qmljs 0.3.1` (ABI 14, ~2 MiB TS-derived tables) parses **218 / 218** Omarchy `.qml` files cleanly — fitting cleanly into `all-languages` (and included in official release builds).
- All 11 Omarchy `shell/**/*.js` files using Qt `.pragma library` / `.import "X.js" as X` preludes fail under BOTH `tree-sitter-javascript 0.25.0` AND `tree-sitter-qmljs 0.3.1`, requiring a clean byte-length-preserving prelude masker on a generalized `EmbeddedRegion` owner.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../../../adr/0001-crate-dag-and-layer-boundaries.md) | New grammar crates stay confined to `crates/acdd-index`; feature flags propagate cleanly through root `Cargo.toml`. |
| [ADR 0011](../../../adr/0011-language-linkers-and-framework-manifests.md) | Lua and QML implement `LanguageProfile` declaratively; zero host-injected global names hardcoded in profiles. |
| [LS-021](LS-021-parser-runtime-025-and-grammar-fidelity.md) | Provides `tree-sitter 0.25` `LanguageFn` runtime required by `tree-sitter-lua 0.5.0` and `tree-sitter-qmljs 0.3.1`. |
| [LS-023](LS-023-program-units-entry-roots-and-escaping-callables.md) | Provides `ProgramUnitLinkage` (`Embedded` / `Executable` / `Importable`) and escaping-callable liveness consumed by QML bindings and handlers. |

Protected-path authorization: Task 1 (`qml-grammar-parity-spike`) and Task 2 (`lua-language-profile`) explicitly modify `Cargo.toml`, `crates/acdd-index/Cargo.toml`, and `Cargo.lock` to add `lang-qml` (`all-languages`) and `lang-lua` (`default`).

## Tasks in this milestone

### task: qml-grammar-parity-spike

```yaml
task_ref: qml-grammar-parity-spike
target: "Add lang-qml feature (tree-sitter-qmljs 0.3.1, all-languages) and run a bounded test-only parity spike verifying TypeScript expression node-kind compatibility before QML implementation"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-index/Cargo.toml
  - tests/languages/
invariants:
  - 'INV-QML-EXPRESSIONS-REUSE-TS: Spike confirms QML expression node kinds match TypeScript extraction (kill criterion: escalate and re-plan if delegation requires more than a thin adapter).'
acceptance_criteria:
  - 'AC-2: GIVEN `lang-qml` enabled under `--all-features`, THEN `tree-sitter-qmljs 0.3.1` compiles cleanly and parity spike test records exact expression node-kind alignment with TypeScript.'
status: planned
subtasks:
  - subtask_ref: add-qml-feature-and-spike-test
    title: "Wire lang-qml feature in Cargo.toml / acdd-index/Cargo.toml and add expression node-kind parity spike test"
```

- **Wave**: `0` | **Budget**: `~20` net production LOC (manifest + test-only spike). Escalate before `~60`.

### task: lua-language-profile

```yaml
task_ref: lua-language-profile
target: "Add lang-lua (tree-sitter-lua 0.5.0) to default features, register LanguageId::Lua, add Lua builtins vocabulary, and implement declarative Lua profile (.lua + lua/luajit shebangs, function/local/method/table-field declarations, returned-table export visibility, and require module linking)"
contract_revision: 1
depends_on:
  - qml-grammar-parity-spike
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-index/Cargo.toml
  - crates/acdd-index/vocabularies/
  - crates/acdd-index/src/models/tags.rs
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - tests/languages/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Lua syntax, builtins vocabulary, `require("a.b")` -> `a/b.lua` / `a/b/init.lua` resolution, and `local` vs returned-table visibility stay strictly inside the Lua profile.'
acceptance_criteria:
  - 'AC-1: GIVEN `.lua` files and `lua`/`luajit` shebang scripts, THEN declarations, `local` visibility, `a:b()` calls, builtins, and `require` edges resolve cleanly with 0 parse errors on Omarchy Lua fixtures.'
status: planned
subtasks:
  - subtask_ref: add-lua-feature-and-profile
    title: "Add lang-lua (tree-sitter-lua 0.5.0) in default features, LanguageId::Lua, Lua builtins vocabulary, and Lua LanguageProfile"
  - subtask_ref: lua-require-resolution-and-tests
    title: "Wire Lua require/init.lua resolution and add comprehensive Lua extraction/linking/dead_tails tests"
```

- **Wave**: `1` | **Budget**: `~310` net production LOC (excluding `Cargo.lock`). Escalate before `~420`.

### task: qml-declarations-and-imports

```yaml
task_ref: qml-declarations-and-imports
target: "Register LanguageId::Qml and implement QML LanguageProfile declarations (root component named by file, property/signal/function members, document-local id:) and cross-file imports (import 'X.js' as X, directory/qmldir imports, pragma Singleton, uppercase Component instantiation)"
contract_revision: 1
depends_on:
  - lua-language-profile
tags:
  - default
scope:
  - crates/acdd-index/src/models/tags.rs
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - tests/languages/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: QML component declarations, `qmldir` resolution, and JS namespace imports live strictly inside the QML profile and linker.'
acceptance_criteria:
  - 'AC-2: GIVEN QML components, `qmldir`, `import "X.js" as X`, and `<OtherComponent> {}` instantiation, THEN declarations and cross-file edges resolve cleanly under `--all-features`.'
status: planned
subtasks:
  - subtask_ref: qml-profile-and-component-declarations
    title: "Register LanguageId::Qml and implement QML component, property, signal, function, and id: extraction"
  - subtask_ref: qml-imports-qmldir-and-components
    title: "Resolve QML JS imports, directory/qmldir module imports, and uppercase component instantiation edges with tests"
```

- **Wave**: `2` | **Budget**: `~320` net production LOC. Escalate before `~430`.

### task: qml-expressions-and-handlers

```yaml
task_ref: qml-expressions-and-handlers
target: "Delegate QML inline expression extraction to TypeScript expression helpers, mark on<Signal>: handlers as runtime-invoked contract members, and wire property bindings as value-position references"
contract_revision: 1
depends_on:
  - qml-declarations-and-imports
tags:
  - default
scope:
  - crates/acdd-index/src/languages/markup/
  - crates/acdd-index/src/db/traversal/liveness/
  - tests/query_context/
invariants:
  - 'INV-QML-EXPRESSIONS-REUSE-TS: QML expression calls/references reuse TypeScript extraction without duplicating the expression walker.'
acceptance_criteria:
  - 'AC-2: GIVEN QML `onClicked:` signal handlers calling imported JS functions and property bindings referencing component properties, THEN handlers are runtime-invoked, called JS functions become live in `dead_tails`, and unreferenced QML helpers stay reported.'
status: planned
subtasks:
  - subtask_ref: delegate-qml-expressions-and-handlers
    title: "Wire QML expression delegation, on<Signal>: handler hooks, and binding references with liveness tests"
```

- **Wave**: `3` | **Budget**: `~250` net production LOC. Escalate before `~350`.

### task: qmljs-directive-dialect

```yaml
task_ref: qmljs-directive-dialect
target: "Generalize byte-preserving EmbeddedRegion / prelude masking and add the QML-JS .js dialect claim (.pragma library / .import 'X.js' as X) producing 0 parse errors and namespace import/export edges"
contract_revision: 1
depends_on:
  - qml-declarations-and-imports
tags:
  - default
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/programming/typescript/
  - crates/acdd-index/src/linker/typescript/
  - tests/languages/
invariants:
  - 'INV-EMBEDDED-REGION-SINGLE-OWNER: Byte-preserving prelude masking preserves exact line/column offsets and reuses the single `EmbeddedRegion` owner.'
acceptance_criteria:
  - 'AC-3: GIVEN `.js` files with `.pragma library` and `.import "Other.js" as Other` / `.import QtQuick 2.0 as Q`, THEN 0 parse errors occur, `Other.fn()` resolves to `Other.js`, `QtQuick` classifies `External`, and line numbers stay exact.'
status: planned
subtasks:
  - subtask_ref: embedded-region-prelude-masker
    title: "Generalize byte-preserving EmbeddedRegion prelude masking and add QML-JS dialect claim + directive extraction"
  - subtask_ref: qmljs-dialect-tests
    title: "Add QML-JS parse, line-offset, namespace import, and liveness tests"
```

- **Wave**: `3` | **Budget**: `~210` net production LOC. Escalate before `~300`.

### task: docs-website-and-live-corpus-gate

```yaml
task_ref: docs-website-and-live-corpus-gate
target: "Update README.md, INSTALL.md, docs/reference/{acdd,languages,mcp-setup}.md, and website language matrices for Lua and QML/QML-JS, and verify live-corpus metrics on pinned omarchy (--features all-languages), sibling repos, and contextunity-acdd"
contract_revision: 1
depends_on:
  - qml-expressions-and-handlers
  - qmljs-directive-dialect
tags:
  - default
scope:
  - scripts/
  - README.md
  - INSTALL.md
  - docs/reference/acdd.md
  - docs/reference/languages.md
  - docs/reference/mcp-setup.md
  - website/
  - ROADMAP.md
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Documentation, website sync, and live-corpus expectations match shipped Lua (`default`) and QML (`all-languages`) profiles.'
acceptance_criteria:
  - 'AC-4: GIVEN live-corpus run on pinned `omarchy` (`--features all-languages`), sibling repos, and `contextunity-acdd`, THEN 100/100 `.lua` and 218/218 `.qml` index with 0 parse errors, QML-JS parse errors = 0, `shell/` coverage >= 95%, and `./website/build.sh --check` passes.'
status: planned
subtasks:
  - subtask_ref: docs-website-and-ls024-corpus-run
    title: "Update README.md, INSTALL.md, docs/reference/{acdd,languages,mcp-setup}.md, and website/, run ./website/build.sh --check, and record LS-024 live-corpus verification metrics"
```

- **Wave**: `4` | **Budget**: `~40` net production LOC. Escalate before `~90`.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval && ./website/build.sh --check`, `cargo test --workspace --all-targets`, `cargo test --workspace --all-features --test languages`, plus `./scripts/verify-live-corpus.sh --milestone LS-024`.
