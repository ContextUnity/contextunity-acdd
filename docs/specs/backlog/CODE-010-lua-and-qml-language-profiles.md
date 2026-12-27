---
id: CODE-010-lua-and-qml-language-profiles
title: "Lua (default) and QML / QML-JS (all-languages) profiles with EmbeddedRegion directive preludes"
spec: contract
status: planned
track: code
binary: acdd-code
release: "backlog"
supersedes:
  - LS-024-lua-and-qml-language-profiles
depends_on:
  - CODE-004-closed-world-lint-precision-security-sinks-and-corpus-ratchet
guidance:
  hitl: pro
owners:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-code/Cargo.toml
  - crates/acdd-code/src/
  - crates/acdd-code/vocabularies/
  - scripts/
  - crates/acdd-code/tests/languages/
  - crates/acdd-code/tests/query_context/
  - README.md
  - INSTALL.md
  - docs/reference/
  - website/
  - ROADMAP.md
invariants:
  - 'INV-EMBEDDED-REGION-SINGLE-OWNER: Host/guest embedded source regions (HTML `<script>`, Vue `<script>`, QML-JS `.pragma`/`.import` directive preludes, and shell heredocs) share one byte-preserving `EmbeddedRegion` / prelude-masking owner so line and byte offsets never drift.'
  - 'INV-QML-EXPRESSIONS-REUSE-TS: QML inline JS/TS expression extraction delegates to the existing TypeScript expression owner (proven by Wave 0 parity spike; kill criterion triggers re-plan before Wave 1 if more than a thin adapter is needed) rather than duplicating an expression walker.'
  - 'INV-LUA-QML-TWO-PLANE-PARITY: `LanguageId::Lua` (`default`) and `LanguageId::Qml` (`all-languages`) emit standard `ValenceShell` and `CoreBody` facts, preserve `cold == delta == composed` Merkle `output_root` parity, and keep all syntax/builtins/resolution inside their profiles and linkers with zero hardcoded host globals (host-injected runtime globals such as Hyprland `o.*` remain honestly `Unresolved`).'
acceptance_criteria:
  - 'AC-1: GIVEN `lang-lua` (`tree-sitter-lua = "0.5.0"`) enabled in `default` Cargo features, WHEN `.lua` files and `#!/usr/bin/env lua` / `luajit` scripts using `function a.b()`, `local function`, `a:method()`, table-field functions, and `require("a.b")` (`a/b.lua`, `a/b/init.lua`) are indexed, THEN declarations, visibility (`local` vs returned-table export), and `require` edges resolve cleanly with `0` parse errors on `100/100` Omarchy `.lua` files.'
  - 'AC-2: GIVEN `lang-qml` (`tree-sitter-qmljs = "0.3.1"`, depending on `lang-typescript`) in `all-languages` (and included in official release binaries), WHEN `.qml` files with root components, `property`/`signal`/`function` members, `id:` bindings, uppercase `<Component> { }` instantiation, `import "X.js" as X`, `qmldir`, `pragma Singleton`, and `on<Signal>:` handlers are indexed, THEN `218/218` Omarchy `.qml` files parse with `0` errors and cross-file component/JS edges link cleanly.'
  - 'AC-3: GIVEN `.js` files starting with QML-JS `.pragma library` or `.import "Other.js" as Other` / `.import QtQuick 2.0 as Q` preludes, WHEN detected via dialect content claims and masked byte-for-byte via `EmbeddedRegion`, THEN all `11` Omarchy QML-JS files parse with `0` `syntax.parse` errors, `.import "Other.js" as Other` resolves `Other.fn()`, `.import QtQuick` classifies `External`, and `.pragma library` marks top-level functions exported without shifting line numbers.'
  - 'AC-4: GIVEN live-corpus verification on pinned `omarchy` (built with `--features all-languages`), sibling control repositories, and `contextunity-acdd`, WHEN run, THEN `100/100` `.lua` and `218/218` `.qml` files index cleanly, QML-JS parse errors = `0`, `shell/` indexed source share reaches `>= 95%`, `shell/**/*.js` `dead_tails` drops sharply, `contextunity-acdd` stays at `0` findings, and `./website/build.sh --check` passes.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# CODE-010: Lua (`default`) and QML / QML-JS (`all-languages`) profiles with `EmbeddedRegion` directive preludes

`CODE-010` restores and adapts deferred milestone [`LS-024`](../archive/superseded/LS-024-lua-and-qml-language-profiles.md) onto the `v0.10` `crates/acdd-code` two-plane (`ValenceShell` / `CoreBody`) architecture ([ADR 0011](../../adr/0011-language-linkers-and-framework-manifests.md), [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)) once `CODE-004` completes.

## Quantified Baseline and Target

| Surface | Measured Baseline | `CODE-010` Target |
|---|---|---|
| Omarchy `.lua` files (`tree-sitter-lua 0.5.0`, `default` feature, `< 0.2 MiB` overhead) | Unindexed (`0/100`) | **`100/100` `.lua` files indexed**, `0` parse errors, `a:method()` + `require` (`a/b.lua`, `a/b/init.lua`) resolved |
| Omarchy `.qml` files (`tree-sitter-qmljs 0.3.1`, `all-languages` feature, ~2 MiB TS tables) | Unindexed (`0/218`) | **`218/218` `.qml` files indexed**, `0` parse errors, `qmldir` + `pragma Singleton` + `on<Signal>:` linked |
| Omarchy QML-JS `.js` files (`.pragma library`, `.import "X.js" as X`) | `11` files fail under both `tree-sitter-javascript 0.25.0` and `tree-sitter-qmljs 0.3.1` | **`11/11` files parse with `0` `syntax.parse` errors**, `shell/` indexed source share **`>= 95%`** |

## Supersedes Mapping (`LS-024` -> `CODE-010`)

| Former `LS-024` Task | Consolidated `CODE-010` Task | Notes |
|---|---|---|
| `qml-grammar-parity-spike` | `qml-grammar-parity-spike` (Wave 0) | Preserves `INV-QML-EXPRESSIONS-REUSE-TS` kill-criterion spike before Wave 1 |
| `lua-language-profile` | `lua-language-profile` (Wave 1) | Parallel with QML-JS directive dialect inside `crates/acdd-code` |
| `qmljs-directive-dialect` | `qmljs-directive-dialect-and-embedded-region` (Wave 1) | Preserves byte-preserving `EmbeddedRegion` prelude masking |
| `qml-declarations-and-imports` + `qml-expressions-and-handlers` | `qml-components-expressions-and-handlers` (Wave 2) | Emits `ValenceShell` + `CoreBody` facts and `on<Signal>:` liveness |
| `docs-website-and-live-corpus-gate` | `docs-website-and-live-corpus-gate` (Wave 3) | Docs, `./website/build.sh --check`, and Omarchy `--features all-languages` gate |

## Tasks in this milestone

### task: qml-grammar-parity-spike

```yaml
task_ref: qml-grammar-parity-spike
target: "Add lang-qml feature (tree-sitter-qmljs 0.3.1, all-languages) in Cargo.toml / crates/acdd-code/Cargo.toml and run a bounded test-only parity spike verifying TypeScript expression node-kind compatibility before QML implementation"
contract_revision: 1
depends_on: []
tags:
  - default
max_net_loc: 40
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-code/Cargo.toml
  - crates/acdd-code/tests/languages/
invariants:
  - 'INV-QML-EXPRESSIONS-REUSE-TS: Spike confirms QML expression node kinds match TypeScript extraction (kill criterion: escalate and re-plan if delegation requires more than a thin adapter).'
acceptance_criteria:
  - 'AC-2: GIVEN `lang-qml` enabled under `--all-features`, THEN `tree-sitter-qmljs 0.3.1` compiles cleanly and parity spike test records exact expression node-kind alignment with TypeScript.'
status: planned
subtasks:
  - subtask_ref: add-qml-feature-and-spike-test
    title: "Wire lang-qml feature in Cargo.toml / crates/acdd-code/Cargo.toml and add expression node-kind parity spike test"
```

### task: lua-language-profile

```yaml
task_ref: lua-language-profile
target: "Add lang-lua (tree-sitter-lua 0.5.0) to default features, register LanguageId::Lua, add generated Lua builtins vocabulary, and implement declarative Lua profile (.lua + lua/luajit shebangs, function/local/method/table-field declarations, returned-table export visibility, and require a/b.lua + a/b/init.lua module linking)"
contract_revision: 1
depends_on:
  - qml-grammar-parity-spike
tags:
  - default
max_net_loc: 340
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-code/Cargo.toml
  - crates/acdd-code/vocabularies/
  - crates/acdd-code/src/models/tags.rs
  - crates/acdd-code/src/languages/programming/lua/
  - crates/acdd-code/src/linker/lua/
  - crates/acdd-code/tests/languages/
invariants:
  - 'INV-LUA-QML-TWO-PLANE-PARITY: Lua syntax, builtins vocabulary, `require("a.b")` -> `a/b.lua` / `a/b/init.lua` resolution, `a:method()` call resolution, and `local` vs returned-table visibility emit `ValenceShell`/`CoreBody` facts strictly inside the Lua profile and linker.'
acceptance_criteria:
  - 'AC-1: GIVEN `.lua` files and `lua`/`luajit` shebang scripts, THEN declarations, `local` visibility, `a:method()` calls, builtins, and `require` edges resolve cleanly with `0` parse errors on `100/100` Omarchy Lua fixtures.'
status: planned
subtasks:
  - subtask_ref: add-lua-feature-and-profile
    title: "Add lang-lua (tree-sitter-lua 0.5.0) in default features, LanguageId::Lua, generated Lua builtins vocabulary, and Lua LanguageProfile"
  - subtask_ref: lua-require-resolution-and-tests
    title: "Wire Lua require/init.lua and a:method() resolution and add Lua extraction, linking, and dead_tails tests"
```

### task: qmljs-directive-dialect-and-embedded-region

```yaml
task_ref: qmljs-directive-dialect-and-embedded-region
target: "Generalize byte-preserving EmbeddedRegion / prelude masking and add the QML-JS .js dialect claim (.pragma library / .import 'X.js' as X / .import QtQuick 2.0 as Q) producing 0 parse errors and namespace import/export edges"
contract_revision: 1
depends_on:
  - qml-grammar-parity-spike
tags:
  - default
max_net_loc: 240
scope:
  - crates/acdd-code/src/ast/
  - crates/acdd-code/src/languages/programming/typescript/
  - crates/acdd-code/src/linker/typescript/
  - crates/acdd-code/tests/query_context/
invariants:
  - 'INV-EMBEDDED-REGION-SINGLE-OWNER: Byte-preserving prelude masking preserves exact line/column offsets and reuses the single `EmbeddedRegion` owner across HTML/Vue `<script>` and QML-JS directives.'
acceptance_criteria:
  - 'AC-3: GIVEN `.js` files with `.pragma library` and `.import "Other.js" as Other` / `.import QtQuick 2.0 as Q`, THEN `0` parse errors occur, `Other.fn()` resolves to `Other.js`, `QtQuick` classifies `External`, `.pragma library` exports top-level functions, and line numbers stay exact.'
status: planned
subtasks:
  - subtask_ref: embedded-region-prelude-masker
    title: "Generalize byte-preserving EmbeddedRegion prelude masking and add QML-JS dialect claim + directive extraction"
  - subtask_ref: qmljs-dialect-liveness-tests
    title: "Add QML-JS parse, line-offset, namespace import, and liveness regression tests"
```

### task: qml-components-expressions-and-handlers

```yaml
task_ref: qml-components-expressions-and-handlers
target: "Register LanguageId::Qml (--features all-languages), implement QML declarations (root component, property/signal/function, id:), qmldir / pragma Singleton / uppercase <Component> {} / JS import linking, TypeScript expression delegation, on<Signal>: contract handlers, and binding value-position references"
contract_revision: 1
depends_on:
  - lua-language-profile
  - qmljs-directive-dialect-and-embedded-region
tags:
  - default
max_net_loc: 440
scope:
  - crates/acdd-code/src/models/tags.rs
  - crates/acdd-code/src/languages/markup/
  - crates/acdd-code/src/linker/qml/
  - crates/acdd-code/src/spectrum/traversal/liveness/
  - crates/acdd-code/tests/languages/
  - crates/acdd-code/tests/query_context/
invariants:
  - 'INV-QML-EXPRESSIONS-REUSE-TS: QML expression calls/references reuse TypeScript extraction without duplicating the expression walker.'
  - 'INV-LUA-QML-TWO-PLANE-PARITY: QML component declarations, `qmldir`, `pragma Singleton`, and `on<Signal>:` handlers live inside the QML profile and linker and preserve `cold == delta` Merkle parity.'
acceptance_criteria:
  - 'AC-2: GIVEN QML components, `qmldir`, `pragma Singleton`, `import "X.js" as X`, `<OtherComponent> {}` instantiation, `onClicked:` signal handlers, and property bindings, THEN declarations, cross-file edges, and liveness resolve cleanly under `--features all-languages` with `218/218` Omarchy `.qml` files at `0` errors.'
status: planned
subtasks:
  - subtask_ref: qml-profile-declarations-and-qmldir
    title: "Register LanguageId::Qml and implement QML component/property/signal/function/id: declarations plus qmldir, pragma Singleton, and JS import linking"
  - subtask_ref: qml-ts-expressions-and-signal-handlers
    title: "Delegate QML expressions to TypeScript helpers, mark on<Signal>: handlers runtime-invoked, and wire property-binding value-position references"
```

### task: docs-website-and-live-corpus-gate

```yaml
task_ref: docs-website-and-live-corpus-gate
target: "Update README.md, INSTALL.md, docs/reference/{acdd,languages,mcp-setup}.md, ROADMAP.md, and website/ language matrices for Lua (default) and QML/QML-JS (all-languages), and run live-corpus verification on pinned omarchy (--features all-languages), sibling repos, and contextunity-acdd"
contract_revision: 1
depends_on:
  - qml-components-expressions-and-handlers
tags:
  - default
max_net_loc: 50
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
  - 'INV-LUA-QML-TWO-PLANE-PARITY: Documentation, website sync, and live-corpus thresholds match shipped Lua (`default`) and QML (`all-languages`) profiles.'
acceptance_criteria:
  - 'AC-4: GIVEN live-corpus run on pinned `omarchy` (`--features all-languages`), sibling repos, and `contextunity-acdd`, THEN `100/100` `.lua` and `218/218` `.qml` index with `0` parse errors, QML-JS parse errors = `0`, `shell/` coverage >= `95%`, and `./website/build.sh --check` passes.'
status: planned
subtasks:
  - subtask_ref: docs-website-and-code010-corpus-run
    title: "Update docs/website language tables, run ./website/build.sh --check, and verify live-corpus metrics across pinned omarchy and sibling repos"
```
