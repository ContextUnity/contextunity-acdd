---
id: LS-020-python-stdlib-receiver-inference-and-coverage-fidelity
title: "Python builtin/stdlib receiver inference, script-dir imports, external superclasses, WebIDL JS parity, CSS custom properties, and declarative fragment packages"
spec: contract
status: cancelled
cancellation_reason: "superseded by CODE-003"
depends_on:
  - LS-018-structural-interface-and-protocol-satisfaction
  - LS-019-parser-runtime-ffi-modules-guarded-imports-and-entrypoints
guidance:
  hitl: pro
owners:
  - crates/acdd-index/src/languages/manifests/python/
  - crates/acdd-index/src/languages/manifests/web/web.toml
  - crates/acdd-index/src/languages/manifests/syntax.rs
  - crates/acdd-index/src/languages/manifests/syntax/
  - crates/acdd-index/src/languages/manifests/syntax_validation.rs
  - crates/acdd-index/src/languages/markup/css.rs
  - crates/acdd-index/src/languages/mod.rs
  - crates/acdd-index/src/languages/programming/python/
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/linker/html/
  - crates/acdd-index/src/linker/python/
  - crates/acdd-index/src/linker/value_flow/
  - crates/acdd-index/src/linker/resolution/
  - crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs
  - scripts/
  - tests/languages/
  - tests/linker/
  - tests/framework_manifests/
  - tests/incremental/
  - docs/reference/framework-manifests.md
  - docs/reference/languages.md
  - ROADMAP.md
  - docs/milestones/LS-020-python-stdlib-receiver-inference-and-coverage-fidelity.md
invariants:
  - 'INV-BUILTIN-RECEIVER-COLLISION-FREE: When value flow proves a Python receiver originates from a builtin literal/constructor (`{}`, `dict()`, `[]`, `list()`, `set()`, `str`, `bytes`) or stdlib factory (`sqlite3.connect`, `open`, `Path`, `threading.Condition`, `random.Random`, `datetime.now`) — including through `self.<attr>` field bindings — member calls such as `.get()`, `.execute()`, `.append()`, `.add()`, `.close()`, `.write()`, `.isoformat()`, `.exists()`, and `.notify_all()` classify as `External` even when an unrelated workspace class declares a method with the same name, while genuinely untyped workspace receivers remain honestly unresolved.'
  - 'INV-EXTERNAL-REQUIRES-NO-WORKSPACE-CANDIDATE: In a Python script belonging to no package, an absolute import resolves first against the importing script directory (`sys.path[0]`) through one shared resolver used by both the linker and `arch.unresolved_import` (so `import configure` with sibling `configure.py` resolves locally instead of classifying as `External`, while preserving `sibling subproject helper does not leak` and `manifestless siblings do not leak`).'
  - 'INV-EXTERNAL-SUPERCLASS-HONEST: When a local class inherits from a verified external/stdlib superclass (e.g. `http.server.BaseHTTPRequestHandler`), unresolved `self.<member>` calls matching no workspace ancestor classify via bundled `class_hierarchy_receivers` or `External(FrameworkMember)` instead of `Unresolved(NoVerifiedMethod)`, without masking typoed calls on classes with purely local inheritance.'
  - 'INV-WEBIDL-JS-TS-PARITY: Bundled WebIDL DOM `receiver_type` rules (`Document`, `Element`, `HTMLElement`, `HTMLInputElement`/`HTMLSelectElement` value properties) apply consistently to both `javascript` and `typescript`, so `document.getElementById(...).value` in `.js` files resolves identically to `.ts`.'
  - 'INV-CSS-CUSTOM-PROP-CROSS-SHEET: CSS `var(--token)` references resolve against custom property declarations (`--token: ...`) in the same stylesheet or sibling/imported stylesheets within the project (including class-scoped theme containers, not only `:root`), without leaking CSS symbols into non-CSS languages.'
  - 'INV-FRAGMENT-PACKAGE-DECLARATIVE: Python packages that load sibling `.py` fragments into package `globals()` via `exec()` are modeled strictly through a declarative, opt-in `.acdd/frameworks/*.yaml` `syntax_rules` operation (`package_fragments`) rather than hardcoded `exec()` heuristics (`INV-FRAMEWORK-DATA-BOUNDARY`), projecting fragment declarations into package exports and shared package-level lexical scope fail-closed with cold/delta parity.'
acceptance_criteria:
  - 'AC-1: GIVEN a Python workspace defining classes with `.get()`, `.execute()`, `.append()`, `.add()`, and `.close()` alongside functions and methods using `{}`, `[]`, `set()`, `sqlite3.connect()`, `open()`, `Path()`, `threading.Condition()`, `random.Random()`, and `self._cfg = {}`, WHEN indexed, THEN builtin/stdlib receiver calls classify as `External` (0 `unresolved_receiver_type` / `no_verified_method` / `analysis_gap` for proven builtin/stdlib receivers), while untyped `col.get()` / `backend.close()` calls on unknown parameters stay `unresolved_receiver_type`. Proof: Python value-flow & coverage regression matrix.'
  - 'AC-2: GIVEN a non-package Python script `plain/typing_setup.py` importing sibling `import configure as setup` (`plain/configure.py` defining `wait_ready`), PLUS existing `manifest_coordinates.rs` negative cases (`sibling subproject helper does not leak`, `manifestless siblings do not leak`), WHEN indexed and checked by `dead_tails` and `arch.unresolved_import`, THEN `setup.wait_ready()` resolves locally (0 `phantom_tested` and 0 false `External`) while both sibling-leak negative fixtures remain reported. Proof: Python script-directory import & liveness tests.'
  - 'AC-3: GIVEN Python classes inheriting from `http.server.BaseHTTPRequestHandler` (calling `self.send_response`, `self.send_header`, `self.end_headers`) vs a purely local class calling nonexistent `self.missing_method()`, AND a `.js` file calling `document.getElementById("wing").value`, WHEN indexed, THEN external-superclass `self.*` calls and `.js` DOM calls resolve/classify as `External` with 0 `no_verified_method`, while `self.missing_method()` on the local class stays `no_verified_method`. Proof: Python superclass & WebIDL JS parity tests.'
  - 'AC-4: GIVEN two stylesheets where `theme.css` declares `--prism` and `--rule` inside `.app-theme { ... }` or `:root { ... }` and `landing.css` references `var(--prism)` and `var(--rule)` alongside undefined `var(--missing-token)`, AND a Python fragment package with opt-in `.acdd/frameworks/<pack>.yaml` `package_fragments`, WHEN indexed cold and via `acdd delta`, THEN `--prism`/`--rule` resolve (`--missing-token` stays `unresolved`) and `package_fragments` resolves external `from pkg import helper` and cross-fragment calls with cold/delta parity and clean fail-closed removal. Proof: CSS custom property and `package_fragments` tests.'
  - 'AC-5: GIVEN updated `docs/reference/{framework-manifests,languages}.md` and live-corpus verification on pinned `mempalace @ 2b8b2a3199b35f569d161aab4f83e057a9d9c3b5`, `omarchy @ 28a6604f0537141304416775c67f97e2240bd0c8`, sibling repos, and `contextunity-acdd`, WHEN run, THEN MemPalace `unresolved_receiver_type` drops by `>= 45%`, CSS `unresolved` drops to `~0`, Omarchy `configure.py:wait_ready` `phantom_tested` drops `1 -> 0`, Omarchy plain-JS DOM and CSS `var(--*)` resolve cleanly, and `contextunity-acdd` stays at 0 findings. Proof: live-corpus verification report and full workspace gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LS-020: Python builtin/stdlib receiver inference, script-dir imports, external superclasses, WebIDL JS parity, CSS custom properties, and declarative fragment packages

Real-world `resolution_coverage` audits on `mempalace` (baseline re-measured on pinned `2b8b2a3199b35f569d161aab4f83e057a9d9c3b5` via `verify-live-corpus.sh`; earlier exploratory snapshot on `8815db88` showed 918 files, 55,578 non-external references, 68.9% Resolution Health) and `omarchy` isolated six concrete, systemic resolution gaps distinct from `LS-019` and `LN-012`:

1. **Method-name collisions on Python builtin/stdlib receivers**: Declaring `.get()`, `.execute()`, `.append()`, `.add()`, or `.close()` on any workspace class breaks every untyped `dict.get()`, `sqlite3.Connection.execute()`, `list.append()`, `set.add()`, and `file.close()` call (47.4% of MemPalace's `unresolved_receiver_type`) because builtin literal/stdlib factory receiver origins are not inferred or propagated onto `self.<attr>`.
2. **Python script-directory sibling imports (`sys.path[0]`)**: In non-package script directories (such as Omarchy `default/input-methods/typing_setup.py` doing `import configure as setup`), the linker classifies `configure` as `External(MissingIndexedImport)` while `arch.unresolved_import` accepts it — causing `configure.py:wait_ready` to fire as `dead_tails.phantom_tested` and artificially inflating Resolution Health.
3. **External superclass `self.<member>` calls**: Subclasses of stdlib/external classes (`http.server.BaseHTTPRequestHandler`) report `self.send_response` / `self.send_header` / `self.end_headers` as `no_verified_method`.
4. **WebIDL JS vs TS asymmetry (`web.toml`)**: Bundled DOM `receiver_type` rules apply only to `language = "typescript"`, leaving plain `.js` DOM calls (`document.getElementById(...).value`) as `no_verified_method` in both MemPalace sidecars and Omarchy.
5. **Cross-stylesheet & class-scoped CSS custom properties**: `var(--token)` fails as `no_lexical_candidate` when declared in class-scoped theme containers or sibling stylesheets (`181` rows in Omarchy, `237` in MemPalace).
6. **Declarative opt-in Python `package_fragments`**: Packages loading sibling `.py` fragments into package `globals()` via `exec()` (`847` `alias_target_missing` in MemPalace) are modeled cleanly via an explicit opt-in `.acdd/frameworks/*.yaml` `package_fragments` rule (`INV-FRAMEWORK-DATA-BOUNDARY`), testable inside Git worktrees via `PF-012`'s standalone `--db` bypass.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../../../adr/0001-crate-dag-and-layer-boundaries.md) | All resolver, value-flow, and manifest changes remain strictly inside `crates/acdd-index`. |
| [ADR 0011](../../../adr/0011-language-linkers-and-framework-manifests.md) | Stdlib/WebIDL receiver catalogs and opt-in `package_fragments` live declaratively in framework manifests (`INV-FRAMEWORK-DATA-BOUNDARY`). |
| [LS-012](../LS-012-generated-language-vocabularies-and-python-resolution.md) | Extends existing generated vocabularies and Python value-flow infrastructure rather than introducing parallel name tables. |
| [LS-018](../LS-018-structural-interface-and-protocol-satisfaction.md) | Runs before `LS-020` so `linker/python/` has linear, conflict-free edits. |

## Tasks in this milestone

### task: python-builtin-and-stdlib-receiver-inference

```yaml
task_ref: python-builtin-and-stdlib-receiver-inference
target: "Infer Python builtin literal/constructor and stdlib factory receiver origins (including self.<attr> field propagation) so proven builtin/stdlib calls classify as External even under workspace method-name collisions"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/linker/value_flow/
  - crates/acdd-index/src/linker/python/
  - crates/acdd-index/src/linker/resolution/value_flow_phase/
  - tests/linker/
invariants:
  - 'INV-BUILTIN-RECEIVER-COLLISION-FREE: Proven Python builtin/stdlib receivers classify as `External` regardless of workspace method-name collisions, while unknown receivers remain honestly unresolved.'
acceptance_criteria:
  - 'AC-1: Builtin container/primitive literals, stdlib constructors, and `self.<attr>` bindings resolve `.get`/`.execute`/`.append`/`.add`/`.close`/`.write`/`.isoformat`/`.exists`/`.notify_all` as `External` while untyped workspace params remain `unresolved_receiver_type`.'
status: planned
subtasks:
  - subtask_ref: literal-constructor-and-self-field-origins
    title: "Track TypeOrigin::External builtin/stdlib types from Python literals, comprehensions, stdlib constructors, and self.<attr> assignments"
  - subtask_ref: collision-free-external-classification-tests
    title: "Short-circuit proven builtin/stdlib receivers to External before workspace method-name collision fallback and add matrix tests"
```

- **Wave**: `0` | **Budget**: `~260` net production LOC. Escalate before `~360`.

### task: python-script-directory-import-root

```yaml
task_ref: python-script-directory-import-root
target: "Resolve absolute Python imports in non-package script directories against the importing file's own directory (sys.path[0]) through one shared resolver used by both linker and arch.unresolved_import"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/languages/mod.rs
  - crates/acdd-index/src/languages/programming/python/
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/linker/resolution/imports.rs
  - crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs
  - tests/framework_manifests/
  - tests/languages/
invariants:
  - 'INV-EXTERNAL-REQUIRES-NO-WORKSPACE-CANDIDATE: Non-package Python sibling imports resolve locally through one shared owner without weakening sibling-subproject or manifestless-sibling leak checks.'
acceptance_criteria:
  - 'AC-2: GIVEN `plain/typing_setup.py` importing sibling `import configure as setup` and calling `setup.wait_ready()`, PLUS existing `manifest_coordinates.rs` negative cases, THEN `setup.wait_ready()` resolves locally (0 `phantom_tested`) and negative cases stay reported.'
status: planned
subtasks:
  - subtask_ref: unify-script-dir-import-resolver
    title: "Resolve non-package Python owner_dir sibling imports in linker and unify with unresolved_imports provenance"
  - subtask_ref: script-dir-import-tests
    title: "Add positive script-directory sibling import/liveness tests and retain manifestless-sibling negative fixtures"
```

- **Wave**: `0` | **Budget**: `~180` net production LOC. Escalate before `~260`.

### task: external-superclass-and-webidl-js-parity

```yaml
task_ref: external-superclass-and-webidl-js-parity
target: "Classify unresolved self.<member> calls on verified external-superclass subclasses honestly and bring bundled python-stdlib manifest rules and web.toml WebIDL rules to full Python/JS/TS parity"
contract_revision: 1
depends_on:
  - python-builtin-and-stdlib-receiver-inference
  - python-script-directory-import-root
tags:
  - default
scope:
  - crates/acdd-index/src/languages/manifests/python/
  - crates/acdd-index/src/languages/manifests/web/web.toml
  - crates/acdd-index/src/linker/python/
  - tests/languages/
  - tests/framework_manifests/
invariants:
  - 'INV-EXTERNAL-SUPERCLASS-HONEST: Subclasses of verified external bases classify unknown inherited `self.<member>` calls as `External(FrameworkMember)` without masking local-class typos.'
  - 'INV-WEBIDL-JS-TS-PARITY: WebIDL DOM receiver rules apply identically to JavaScript and TypeScript.'
acceptance_criteria:
  - 'AC-3: GIVEN `BaseHTTPRequestHandler` `self.send_*` calls, a purely local class calling `self.missing_method()`, and plain `.js` `document.getElementById("wing").value`, THEN external-superclass and JS DOM calls resolve with 0 `no_verified_method` while `self.missing_method()` stays `no_verified_method`.'
status: planned
subtasks:
  - subtask_ref: stdlib-manifest-and-external-superclass
    title: "Add bundled Python stdlib class_hierarchy_receivers and route verified external-superclass self.<member> to External(FrameworkMember)"
  - subtask_ref: webidl-js-parity-tests
    title: "Mirror WebIDL DOM receiver_type rules in web.toml for javascript alongside typescript and add parity tests"
```

- **Wave**: `1` | **Budget**: `~220` net production LOC. Escalate before `~320`.

### task: css-custom-properties-fragment-packages-and-corpus-gate

```yaml
task_ref: css-custom-properties-fragment-packages-and-corpus-gate
target: "Resolve cross-stylesheet and class-scoped CSS custom properties (fixing linker/html/scripts.rs:80-114 share_imported_custom_properties), add opt-in declarative package_fragments syntax rule for Python exec-loaded packages with cold/delta parity, update docs, and run live-corpus verification"
contract_revision: 1
depends_on:
  - external-superclass-and-webidl-js-parity
tags:
  - default
scope:
  - crates/acdd-index/src/languages/markup/css.rs
  - crates/acdd-index/src/languages/manifests/syntax.rs
  - crates/acdd-index/src/languages/manifests/syntax/
  - crates/acdd-index/src/languages/manifests/syntax_validation.rs
  - crates/acdd-index/src/linker/html/
  - crates/acdd-index/src/linker/python/
  - crates/acdd-index/src/linker/resolution/
  - scripts/
  - tests/languages/
  - tests/framework_manifests/
  - tests/incremental/
  - docs/reference/framework-manifests.md
  - docs/reference/languages.md
  - ROADMAP.md
invariants:
  - 'INV-CSS-CUSTOM-PROP-CROSS-SHEET: CSS `var(--token)` resolves across same-project and imported stylesheets (including scoped containers in `linker/html/scripts.rs::share_imported_custom_properties`, not only `:root`) while undefined `--tokens` remain unresolved.'
  - 'INV-FRAGMENT-PACKAGE-DECLARATIVE: Python `exec`-loaded package fragments project strictly via opt-in `.acdd/frameworks/*.yaml` `package_fragments` with cold/delta parity.'
acceptance_criteria:
  - 'AC-4: GIVEN scoped/cross-file CSS `--tokens` (`--missing-token` negative) and opt-in `package_fragments` (with fail-closed removal and cold/delta parity), THEN all resolve cleanly.'
  - 'AC-5: GIVEN updated docs and live-corpus run on pinned `mempalace @ 2b8b2a31`, `omarchy @ 28a6604f0`, sibling repos, and `contextunity-acdd`, THEN all targets pass.'
status: planned
subtasks:
  - subtask_ref: css-custom-props-and-package-fragments
    title: "Resolve scoped/cross-sheet CSS custom properties in linker/html/scripts.rs + css.rs and implement validated declarative package_fragments projection with cold/delta parity"
  - subtask_ref: docs-and-ls020-corpus-run
    title: "Update docs/reference/{framework-manifests,languages}.md and record LS-020 live-corpus verification metrics"
```

- **Wave**: `2` | **Budget**: `~290` net production LOC. Escalate before `~400`.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, `cargo test --workspace --all-targets`, plus `./scripts/verify-live-corpus.sh --milestone LS-020`.
