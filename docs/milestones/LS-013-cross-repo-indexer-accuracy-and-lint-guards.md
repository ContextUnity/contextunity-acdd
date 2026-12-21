---
id: LS-013-cross-repo-indexer-accuracy-and-lint-guards
title: "Cross-repo indexer accuracy, polyglot lint guards, and CLI/config ergonomics"
spec: contract
status: planned
depends_on:
  - LS-012-generated-language-vocabularies-and-python-resolution
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/scanner/
  - src/cli/
  - tests/acdd/
  - tests/core/
  - tests/framework_manifests/
  - tests/languages/
  - tests/linker/
  - tests/receivers/
  - docs/architecture/
  - docs/reference/
  - docs/milestones/LS-013-cross-repo-indexer-accuracy-and-lint-guards.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-FILE-ROLE-GENERATED-SYNC: `files.generated` and `nodes.generated` derive exclusively from `FileRoleClassifier` (`INV-FILE-ROLE-SINGLE-OWNER`, extended with generated stub suffixes and bounded header markers), excluding generated and ambient-stub files from primary resolution-health denominators and hygiene/structural lints, while companion declaration files (`.pyi`, `.d.ts`, `.rbi`, `.h`) merge into their sibling runtime module symbol table via `LanguageProfile` declarations.'
  - 'INV-SHARED-CODE-LANGUAGE-FREE: All visibility-tier (`VisibilityModel`), homonym, pass-through, duplicate-entropy, generic qualifier-unwrapping, and companion-stub behaviors derive from `LanguageProfile` capabilities and framework manifests rather than hardcoded language-name branches in shared code.'
  - 'INV-MANIFEST-COORDINATE-EXACT: `DependencyRegistry` and `manifest_components` preserve raw package coordinates (`@scope/pkg`), resolve distribution-to-import names and transitive workspace dependencies via lockfiles, discover root PEP 621 manifests and `executionEnvironments[].extraPaths`, surface out-of-root subproject discovery diagnostics, and stitch cross-`linked_workspaces` exports and template libraries.'
  - 'INV-EXTERNAL-PROVENANCE-FAIL-CLOSED: External type provenance propagates deterministically through CommonJS `require(...)`, external constructors, `await`/method chains, external-receiver callbacks, unwrapped qualifier fields (`ClassVar`/`Final`/`Readonly`), and open-MRO external bases without fabricating workspace links (`INV-NO-HEURISTIC-FALSE-LINKS`).'
  - 'INV-TYPE-SLOT-CONFINED: Type-reference walkers stay confined to type slots (skipping value-expression metadata arguments such as `Annotated[T, Depends(...)]`, TypeScript `typeof expr`, and Rust const-generics), rule prose literals never enter `coverage_expressions`, and resolved spans suppress duplicate same-span phantom `unresolved` records.'
  - 'INV-LEXICAL-TYPE-ONLY-SCOPED: Runtime `else:` branches and inner local imports shadow outer `type_only_import` bindings, static type-check base branches take precedence over `object`/`any` fallbacks, deferred/type-position annotations (PEP 563, TypeScript `import type`) validate cleanly, and PEP 562 `lazy_exports` wire into package export tables.'
  - 'INV-CONFIG-OVERRIDE-RESPECTED: Explicit `--config`/`--adapter` overrides thread into `check_configured_state_db_collision`, pure `acdd-index` commands are decoupled from state-engine `specs:` workflow schema drift (with targeted rename hints for deprecated keys such as `profile` to `workflow`), `--severity warning` aliases `warn` in `LintSeverity`, and explicit `--rule <cat>.*` auto-enables its owning lint category.'
acceptance_criteria:
  - 'AC-1: `files.generated` and `nodes.generated` stay synchronized with `FileRole::Generated` (including `_pb2*.pyi`, `.g.ts`, and bounded `@generated`/`DO NOT EDIT` header markers), generated and ambient-stub files are excluded from primary resolution-health denominators and hygiene/structural lints, and companion declaration/stub files (`.py`+`.pyi`, `.js`/`.ts`+`.d.ts`, `.rb`+`.rbi`, `.c`+`.h`) merge into their sibling runtime module symbol tables without duplicate module qualnames or false homonym warnings.'
  - 'AC-2: `LanguageProfile` declares `VisibilityModel` (`PackageScoped` vs `FileAndBarrel`) so `over_wide_visibility` flags only single-file-only symbols or unused barrel exports in 2-tier languages (Python/TS/JS); `intra_crate_type_homonym`, `pass_through`, `signature_homonym`, `duplicates.block`, `field_leak`, and `test_only_param` respect capability and entropy guards (skipping nested inner types like `Model.Meta`, module-private helpers, mandatory framework plugin classes like `BaseCommand`/`Migration`, CSS selectors, TypeScript ambient interface merging, protocol/lifecycle overrides like `__enter__`/`__exit__`/`__init__`, `anonymous@` closures, standalone CLI `main`, low-entropy guard loops, ORM/data-carrier models like Django `models.Model`/`@dataclass`/Pydantic `BaseModel` in `field_leak`, and public library functions with optional default kwargs in `test_only_param`); and framework validators, declarative string-dispatched admin/ORM/URL callbacks, and `importlib.util.spec_from_file_location` test harnesses are recognized in `dead_tails` and `test_without_production_path`.'
  - 'AC-3: `DependencyRegistry` resolves distribution-to-import mappings and workspace/root-dev transitive dependencies via lockfiles (`uv.lock`, `Cargo.lock`, `pnpm-lock.yaml`, `package-lock.json`, `go.sum`), preserves raw `@scope/pkg` coordinates before path normalization, reads `pyrightconfig.json` `executionEnvironments[].extraPaths`, discovers root PEP 621 `pyproject.toml` manifests (including `src/` layout package roots) even when `acdd.yaml` `roots` omits `.`, emits an overview discovery diagnostic when subproject manifests (e.g. `./ui/package.json`) sit outside configured `roots`, and stitches cross-`linked_workspaces` package and template-tag (`{% load ... %}`) exports.'
  - 'AC-4: Value-flow deterministically propagates external type provenance (`TypeOrigin::External`) across CommonJS `require(...)` bindings and `module.exports` helpers, external constructors (`Ext(...)`/`new Ext(...)`), `await`/method return chains on external receivers, and callback parameters passed to external receivers; unwraps `LanguageProfile`-declared generic field qualifiers (`ClassVar[T]`, `Final[T]`, `Readonly<T>`) while preserving external/framework provenance; and classifies unoverridden inherited members on open-MRO external-base hierarchies as `external`, reserving `no_verified_method` for closed workspace hierarchies.'
  - 'AC-5: Extractors materialize first-class module-level `const` / object-literal value-namespace nodes owning their member callables (e.g. TypeScript `export const i18n = { ... }`), persist structured `aliased_type` `TypeExpr` (including PEP 604 `A | B` unions) on `kind="type"` alias declarations so container/struct methods unwrap cleanly, propagate `TypeGuard[T]`/`TypeIs[T]`/`x is T` predicate narrowing, resolve parameterized generic `Type[T](...)` constructors and higher-order wrapper return passthrough, and unify convergent ternary field initializers (`cond ? A : B` when `A == B`).'
  - 'AC-6: Extractors and linker emit `possible_calls` edges for non-invoked callable value arguments (`fn` / `mod.fn`) passed to higher-order calls (`asyncio.to_thread(fn)`, `CommandHandler`, `lifespan=fn`, `arr.map(fn)`, `spawn_blocking(fn)`, `http.HandleFunc`), confine type-reference walkers strictly to type slots (skipping `Annotated[T, meta...]` metadata args `1..N`, TypeScript `typeof expr`, and Rust const-generics), prevent rule prose strings from entering `coverage_expressions`, and deduplicate same-span `(path_id, line, span, expression_id)` phantom `unresolved` entries when that span already resolved.'
  - 'AC-7: Runtime `else:` branches and inner function-local runtime imports shadow/clear outer `type_only_import` status, static `if TYPE_CHECKING:` superclass branches take precedence over `object`/`any` fallbacks for mixin base inheritance, deferred/type-position annotations (PEP 563 `from __future__ import annotations`, TypeScript `import type`) validate without runtime `type_only_import` errors, and PEP 562 `lazy_exports` (`__getattr__` barrels) plus module-attribute aliases wire into package export tables.'
  - 'AC-8: Generic declarative/template linking resolves rooted document pointers (`#/$defs/*`, `#/components/*`), links cross-stylesheet CSS custom properties (`var(--*)`) via `:root` token declarations and `@import` bundle-aggregator sibling propagation (including across `linked_workspaces`), resolves relative template includes/imports against enclosing template and loader directories, classifies pure-interpolation hypermedia attributes (`hx-get="{{ url }}"`) by linking the template expression and recording `dynamic_callee` instead of `analysis_gap`, and binds JavaScript object-literal `this.<prop>` to sibling properties (with framework magic members via manifest).'
  - 'AC-9: `check_configured_state_db_collision` threads explicit `--config`/`--adapter` overrides, pure `acdd-index` commands (`build`/`delta`/`query`/`lint`) decouple from state-engine `specs:` workflow schema drift while emitting targeted rename hints for deprecated keys (`profile` to `workflow`), `acdd lint --severity warning` is accepted as an alias for `warn`, and `acdd lint --rule <cat>.*` auto-enables non-default categories (`cycles`, `duplicates`, `dead_tails`) so `--rule cycles.scc` never silently returns 0.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# LS-013: Cross-repo indexer accuracy, polyglot lint guards, and CLI/config ergonomics

Reconciles every universal indexing, resolution, linker, lint, and CLI/config finding from the 5-repository read-only indexer audit (`contextunity`, `contextunity-ext-kb`, `contextunity-ext-commerce`, `grid-view-spec`, `traverse-pim`) not already delivered in `LS-012`. All 5 repositories parsed with `0` parse errors and `0` lint errors, while exposing recurring language-agnostic gaps across `FileRoleClassifier` generated/stub handling, `LanguageProfile` visibility and lint capability guards, `DependencyRegistry` lockfile and manifest discovery, external provenance and open-MRO value flow, value-namespace and higher-order call extraction, lexical `type_only_import` / lazy barrel semantics, declarative pointer/CSS/template/JS linking, and config decoupling.

## Tasks in this milestone

### task: generated-file-roles-and-companion-stubs

```yaml
task_ref: generated-file-roles-and-companion-stubs
target: "Synchronize `files.generated`/`nodes.generated` from `FileRoleClassifier` (including generated stub suffixes and bounded header detection), exclude generated/ambient-stub files from health denominators and hygiene lints, and merge companion declaration/stub files (`.py`+`.pyi`, `.js`/`.ts`+`.d.ts`, `.rb`+`.rbi`, `.c`+`.h`) into sibling runtime modules via `LanguageProfile`"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/pipeline/cold_extraction.rs
  - crates/acdd-index/src/pipeline/delta_frontiers.rs
  - crates/acdd-index/src/db/writer/ingest.rs
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/linker/indexing.rs
  - crates/acdd-index/src/db/lint/types.rs
  - crates/acdd-index/src/db/traversal/dead_tails/
  - crates/acdd-index/src/db/traversal/duplicates/
  - tests/core/
  - docs/architecture/indexing.md
invariants:
  - 'INV-FILE-ROLE-GENERATED-SYNC: `files.generated` and `nodes.generated` derive exclusively from `FileRoleClassifier` (`INV-FILE-ROLE-SINGLE-OWNER`), and companion declaration files merge into sibling runtime module symbol tables via `LanguageProfile`.'
acceptance_criteria:
  - 'AC-1: `_pb2.py`, `_pb2_grpc.py`, `_pb2.pyi`, `_pb2_grpc.pyi`, `.g.ts`, and bounded `@generated`/`DO NOT EDIT` files persist `generated = 1` on `files` and `nodes`, are excluded from primary resolution-health denominators and hygiene/structural lints, and companion declaration/stub files (`.pyi`, `.d.ts`, `.rbi`, `.h`) supply symbols to their sibling runtime module without duplicate qualnames.'
status: planned
subtasks:
  - subtask_ref: sync-generated-role-and-headers
    title: "Sync files.generated/nodes.generated from FileRoleClassifier, add generated stub suffixes and bounded header detection, and exclude generated/ambient-stub files from health denominators and hygiene lints"
  - subtask_ref: merge-companion-declaration-stubs
    title: "Declare companion stub extensions on LanguageProfile and merge sibling declaration files (.pyi, .d.ts, .rbi, .h) into runtime module symbol tables"
```

### task: lockfile-coords-manifests-and-cross-workspace-discovery

```yaml
task_ref: lockfile-coords-manifests-and-cross-workspace-discovery
target: "Resolve distribution-to-import names and workspace transitive dependencies via lockfiles, preserve `@scope/pkg` coordinates, discover root PEP 621 manifests and `executionEnvironments[].extraPaths`, report out-of-root subproject manifests in overview diagnostics, and stitch cross-`linked_workspaces` package and template-tag exports"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/scanner/discovery.rs
  - crates/acdd-index/src/linker/html/templates.rs
  - tests/framework_manifests/
  - docs/reference/acdd.md
invariants:
  - 'INV-MANIFEST-COORDINATE-EXACT: Raw package coordinates, lockfile dependency graphs, root manifests, and cross-workspace exports are preserved without lossy path normalization.'
acceptance_criteria:
  - 'AC-3: Distribution-vs-import mismatches (`grpcio->grpc`, `protobuf->google.protobuf`, `PyYAML->yaml`, `python-telegram-bot->telegram`, `python-jose->jose`, `argon2-cffi->argon2`, `ag-ui-protocol->ag_ui`, `python-dotenv->dotenv`, `psycopg[pool]->psycopg_pool`, `beautifulsoup4->bs4`, `psycopg2-binary->psycopg2`, `django-treebeard->treebeard`), workspace/root-dev transitive dependencies, `@eslint/js`, root PEP 621 `pyproject.toml` manifests (`src/` layout), `executionEnvironments[].extraPaths`, out-of-root subproject diagnostics (e.g. unindexed `./ui/package.json`), and cross-workspace `{% load ... %}` resolve accurately.'
status: planned
subtasks:
  - subtask_ref: lockfile-dist-import-and-scoped-coords
    title: "Parse lockfile graphs (uv.lock, Cargo.lock, package-lock.json, pnpm-lock.yaml, go.sum), map distribution-to-import namespaces, inherit workspace transitive deps, and preserve raw @scope/pkg coordinates"
  - subtask_ref: root-manifests-exec-envs-and-linked-exports
    title: "Discover root PEP 621 manifests and out-of-root subproject diagnostics, support pyright executionEnvironments[].extraPaths, and stitch cross-linked_workspaces package/template exports"
```

### task: config-decoupling-collision-override-and-severity-alias

```yaml
task_ref: config-decoupling-collision-override-and-severity-alias
target: "Thread explicit `--config`/`--adapter` through `check_configured_state_db_collision`, decouple pure `acdd-index` commands from `specs:` workflow schema drift with deprecated-key rename hints (`profile` to `workflow`), accept `--severity warning` as an alias for `warn`, and auto-enable non-default lint categories when `--rule <cat>.*` is explicitly specified"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/pipeline/cold.rs
  - crates/acdd-lint/src/closed_enums.rs
  - src/cli/
  - tests/acdd/
  - docs/reference/cli.md
invariants:
  - 'INV-CONFIG-OVERRIDE-RESPECTED: Explicit `--config`/`--adapter` overrides apply consistently to collision checks, and pure index operations never fail closed on unrelated state-engine `specs:` workflow schema drift.'
acceptance_criteria:
  - 'AC-9: `acdd --config <valid.yaml> --db <out.sqlite> build` forwards the explicit adapter path into `check_configured_state_db_collision`; pure `acdd build`/`query`/`lint` succeed when unrelated `specs:` keys drift while state commands emit targeted rename hints (`profile` to `workflow`); `acdd lint --severity warning` behaves identically to `--severity warn`; and `acdd lint --rule cycles.scc` (or `duplicates.*`/`dead_tails.*`) auto-enables its owning category instead of silently returning 0.'
status: planned
subtasks:
  - subtask_ref: thread-adapter-and-decouple-specs-schema
    title: "Forward explicit adapter_path into check_configured_state_db_collision, decouple index config loading from specs: workflow schema validation, and add profile->workflow rename hints"
  - subtask_ref: lint-severity-warning-alias-and-rule-category-auto-enable
    title: "Accept warning as a case-consistent alias for warn in LintSeverity and auto-enable owning lint categories (cycles, duplicates, dead_tails) when --rule <cat>.* is explicitly passed"
```

### task: visibility-model-and-structural-lint-guards

```yaml
task_ref: visibility-model-and-structural-lint-guards
target: "Declare `VisibilityModel` (`PackageScoped` vs `FileAndBarrel`) on `LanguageProfile`, add universal capability and entropy guards to `over_wide_visibility`, `intra_crate_type_homonym`, `pass_through`, `signature_homonym`, `duplicates.block`, `field_leak` (ORM/data-carrier models), and `test_only_param` (public library optional kwargs), and recognize framework validators, declarative string-dispatched admin/ORM/URL callbacks, and `importlib.util.spec_from_file_location` test harnesses"
contract_revision: 1
depends_on:
  - generated-file-roles-and-companion-stubs
tags:
  - default
scope:
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/manifests/
  - crates/acdd-index/src/db/lint/hygiene/
  - crates/acdd-index/src/db/lint/design_depth/
  - crates/acdd-index/src/db/lint/syntax.rs
  - crates/acdd-index/src/db/lint/duplicates.rs
  - crates/acdd-index/src/db/traversal/dead_tails/
  - tests/languages/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Built-in lint applicability, entrypoint recognition, and visibility tiers are driven by `LanguageProfile` capabilities and framework manifests.'
acceptance_criteria:
  - 'AC-2: `over_wide_visibility` checks only single-file-only symbols or unused barrel exports in `FileAndBarrel` languages (Python/TS/JS); `intra_crate_type_homonym`, `pass_through`, `signature_homonym`, `duplicates.block`, `field_leak`, and `test_only_param` skip nested inner types (`Model.Meta`), module-private symbols, mandatory framework plugin classes (`BaseCommand`/`Migration`), CSS selectors, TypeScript ambient merging, protocol/lifecycle overrides (`__enter__`/`__exit__`/`__init__`), `anonymous@` closures, standalone CLI `main`, low-entropy 5–7 line guard loops, ORM/data-carrier models (`models.Model`/`@dataclass`/`BaseModel`), and public library optional-default kwargs; and declarative validators, string-dispatched admin/ORM/URL callbacks, and dynamic-import test harnesses are credited in `dead_tails` and `test_without_production_path`.'
status: planned
subtasks:
  - subtask_ref: profile-visibility-model
    title: "Declare VisibilityModel on LanguageProfile and restrict over_wide_visibility in FileAndBarrel languages"
  - subtask_ref: structural-lint-capability-and-entropy-guards
    title: "Add capability and entropy guards for intra_crate_type_homonym, pass_through, signature_homonym, duplicates.block, field_leak (ORM/data-carrier models), and test_only_param (public library optional kwargs)"
  - subtask_ref: declarative-dispatch-and-dynamic-test-harnesses
    title: "Credit framework validator decorators, declarative string-dispatched admin/ORM/URL callbacks, and importlib.util.spec_from_file_location test harnesses"
```

### task: declarative-pointers-css-templates-and-js-object-this

```yaml
task_ref: declarative-pointers-css-templates-and-js-object-this
target: "Resolve rooted document pointers (`#/$defs/*`, `#/components/*`), link cross-stylesheet CSS custom properties (`:root` + `@import` bundle siblings), resolve relative template loader paths, classify pure-interpolation hypermedia attributes (`hx-get=\"{{ url }}\"`), and bind JavaScript object-literal `this.<prop>`"
contract_revision: 1
depends_on:
  - lockfile-coords-manifests-and-cross-workspace-discovery
tags:
  - default
scope:
  - crates/acdd-index/src/languages/markup/
  - crates/acdd-index/src/languages/programming/typescript/
  - crates/acdd-index/src/linker/html/
  - crates/acdd-index/src/linker/javascript/
  - crates/acdd-index/src/linker/typescript/
  - tests/linker/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Rooted document pointers, bundle-aggregator sibling propagation, and relative loader resolution operate through shared declarative linker capabilities.'
acceptance_criteria:
  - 'AC-8: JSON Schema/OpenAPI root-level `#/$defs/*` and `#/components/*` pointers resolve; CSS `var(--*)` links across `:root` declarations, `@import` bundles, and `linked_workspaces` (with external host-token handling); relative template includes/imports resolve against enclosing template and loader roots; pure-interpolation HTMX attributes (`hx-get="{{ url }}"`) link template expressions and classify dynamic URLs as `dynamic_callee`; and JavaScript/Alpine object-literal `this.<prop>` binds to sibling properties and manifest-declared framework magic members.'
status: planned
subtasks:
  - subtask_ref: rooted-pointers-css-and-relative-templates
    title: "Add rooted document-pointer resolution, cross-stylesheet CSS :root/@import custom-property linking, relative template loader paths, and dynamic HTMX URL classification"
  - subtask_ref: js-object-literal-this-binding
    title: "Bind JavaScript object-literal method `this.<prop>` to enclosing sibling properties and framework magic members"
```

### task: external-provenance-qualifiers-and-open-mro

```yaml
task_ref: external-provenance-qualifiers-and-open-mro
target: "Propagate `TypeOrigin::External` across CommonJS `require(...)`/constructors/`await`/method chains/callbacks, unwrap `LanguageProfile` generic field qualifiers (`ClassVar[T]`/`Final[T]`/`Readonly<T>`), and apply open-MRO external base inheritance classification"
contract_revision: 1
depends_on:
  - visibility-model-and-structural-lint-guards
  - declarative-pointers-css-templates-and-js-object-this
tags:
  - default
scope:
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/programming/typescript/commonjs.rs
  - crates/acdd-index/src/linker/value_flow/
  - crates/acdd-index/src/linker/resolution/value_flow_phase/
  - crates/acdd-index/src/linker/semantic_context/
  - crates/acdd-index/src/linker/python/
  - tests/receivers/
invariants:
  - 'INV-EXTERNAL-PROVENANCE-FAIL-CLOSED: External provenance propagation, qualifier unwrapping, and open-MRO fallback never fabricate workspace links and reserve `no_verified_method` for closed workspace hierarchies.'
acceptance_criteria:
  - 'AC-4: Bindings derived from external imports, CommonJS `require(...)` (plus `module.exports` helper resolution), `Ext(...)`/`new Ext(...)` constructors, `await`/method chains on external receivers, and external-receiver callbacks classify consistently as `external_unindexed`; `ClassVar[T]`/`Final[T]`/`Readonly<T>` fields unwrap to `T` preserving external/framework provenance (e.g. `objects: ClassVar[models.Manager[Self]]`); and unoverridden inherited members on classes with external bases classify as `external`.'
status: planned
subtasks:
  - subtask_ref: external-provenance-and-commonjs-flow
    title: "Propagate TypeOrigin::External through constructors, await/method chains, callback params, and CommonJS require/module.exports"
  - subtask_ref: qualifier-unwrapping-and-open-mro
    title: "Unwrap LanguageProfile generic field qualifiers (ClassVar/Final/Readonly) and classify open-MRO external-base members as external"
```

### task: value-namespaces-type-aliases-and-narrowing

```yaml
task_ref: value-namespaces-type-aliases-and-narrowing
target: "Extract first-class module-level `const`/object-literal value-namespace nodes owning member callables, persist structured `aliased_type` `TypeExpr` (including PEP 604 `A | B` unions) on `kind=\"type\"` nodes, propagate `TypeGuard[T]`/`x is T` narrowing, and resolve generic `Type[T](...)` constructors, wrapper passthrough, and convergent ternary field initializers"
contract_revision: 1
depends_on:
  - external-provenance-qualifiers-and-open-mro
tags:
  - default
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/programming/typescript/
  - crates/acdd-index/src/languages/programming/python/value_flow/
  - crates/acdd-index/src/linker/value_flow/
  - crates/acdd-index/src/linker/resolution/value_flow_phase/
  - crates/acdd-index/src/linker/python/
  - crates/acdd-index/src/linker/typescript/
  - tests/receivers/
  - tests/linker/
invariants:
  - 'INV-NO-HEURISTIC-FALSE-LINKS: Namespace bindings, alias unwrapping, type-guard narrowing, generic constructors, and convergent ternary initializers resolve only when statically proven.'
acceptance_criteria:
  - 'AC-5: Exported module-level `const` / object-literal value namespaces (e.g. `export const i18n = { initI18n, t }`) materialize as addressable nodes owning member callables; `kind="type"` alias declarations persist structured `aliased_type` `TypeExpr` (including PEP 604 unions) that unwrap to container/struct methods; `TypeGuard[T]`/`TypeIs[T]`/`x is T` narrow receivers across guarded branches; generic `Type[T](...)` constructors and higher-order wrapper return passthrough resolve; and convergent ternary field initializers (`cond ? A : B` where `A == B`) preserve field types.'
status: planned
subtasks:
  - subtask_ref: value-namespace-nodes-and-aliased-types
    title: "Extract module-level const/object-literal value-namespace nodes and persist structured aliased_type TypeExpr including PEP 604 unions"
  - subtask_ref: type-guard-narrowing-generics-and-ternaries
    title: "Propagate TypeGuard/x-is-T narrowing, parameterized generic Type[T](...) constructors, wrapper passthrough, and convergent ternary field initializers"
```

### task: higher-order-callable-args-and-type-slot-confinement

```yaml
task_ref: higher-order-callable-args-and-type-slot-confinement
target: "Emit `possible_calls` edges for non-invoked callable value arguments in higher-order calls, confine type-reference walkers strictly to type slots (`Annotated[T, meta...]`, TypeScript `typeof expr`, Rust const-generics), prevent rule prose leaks into `coverage_expressions`, and deduplicate same-span phantom `unresolved` coverage entries"
contract_revision: 1
depends_on:
  - value-namespaces-type-aliases-and-narrowing
tags:
  - default
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/programming/python/syntax_operations/
  - crates/acdd-index/src/languages/support/
  - crates/acdd-index/src/linker/framework/
  - crates/acdd-index/src/linker/resolution/value_flow_phase/
  - tests/receivers/
  - tests/linker/
invariants:
  - 'INV-TYPE-SLOT-CONFINED: Value-expression metadata arguments never emit phantom type-reference diagnostics, rule prose never enters `coverage_expressions`, and resolved spans suppress duplicate same-span unresolved entries.'
acceptance_criteria:
  - 'AC-6: Non-invoked `fn` / `mod.fn` value arguments in higher-order calls (`asyncio.to_thread(fn)`, `CommandHandler`, `lifespan=fn`, `arr.map(fn)`, `spawn_blocking(fn)`, `http.HandleFunc`) emit `possible_calls` edges when statically resolved to a workspace callable; `Annotated[T, Depends(fn)]` metadata args, TypeScript `typeof expr`, and Rust const-generics do not emit phantom type-reference failures; rule prose literals never leak into `coverage_expressions`; and an already-resolved `(path_id, line, span, expression_id)` suppresses duplicate fallback `unresolved` rows.'
status: planned
subtasks:
  - subtask_ref: higher-order-callable-value-args
    title: "Extract bare identifier and module.symbol callable value arguments at higher-order call sites as possible_calls edges"
  - subtask_ref: type-slot-confinement-and-span-dedup
    title: "Confine type walkers to type slots, block rule prose from coverage_expressions, and suppress same-span phantom unresolved duplicates"
```

### task: type-only-shadowing-deferred-annotations-and-lazy-barrels

```yaml
task_ref: type-only-shadowing-deferred-annotations-and-lazy-barrels
target: "Shadow outer `type_only_import` bindings in runtime `else:` and inner function scopes, preserve static `TYPE_CHECKING` mixin bases over `object`/`any` fallbacks, recognize PEP 563 deferred annotations and TypeScript `import type` positions, and wire PEP 562 `lazy_exports` plus module-attribute aliases into package export tables"
contract_revision: 1
depends_on:
  - higher-order-callable-args-and-type-slot-confinement
tags:
  - default
scope:
  - crates/acdd-index/src/languages/programming/python/lazy_exports.rs
  - crates/acdd-index/src/linker/resolution/context.rs
  - crates/acdd-index/src/linker/resolution/imports.rs
  - crates/acdd-index/src/linker/resolution/value_flow_phase/
  - crates/acdd-index/src/linker/python/
  - tests/linker/
  - tests/receivers/
invariants:
  - 'INV-LEXICAL-TYPE-ONLY-SCOPED: Inner runtime imports and `else:` branches clear outer `type_only` status, deferred type positions validate without false runtime errors, and static type-check bases plus `lazy_exports` barrels resolve deterministically.'
acceptance_criteria:
  - 'AC-7: Runtime `else:` branches and inner local imports clear/shadow outer `if TYPE_CHECKING:` `type_only_import` status; `if TYPE_CHECKING: ... else: _MixinBase = object` preserves static superclass resolution; `from __future__ import annotations` and TypeScript `import type` type-position references do not emit runtime `type_only_import` failures; and PEP 562 `lazy_exports` (`__getattr__` barrels) plus module-attribute re-exports resolve callers without `alias_target_missing`.'
status: planned
subtasks:
  - subtask_ref: lexical-type-only-shadowing-and-deferred-annotations
    title: "Support lexical shadowing of type_only_import in runtime else:/inner scopes and validate PEP 563 / TypeScript type-position annotations"
  - subtask_ref: type-checking-mixin-bases-and-lazy-exports
    title: "Prefer static TYPE_CHECKING base branches over object/any fallbacks and wire lazy_exports plus module-attribute aliases into package exports"
```
