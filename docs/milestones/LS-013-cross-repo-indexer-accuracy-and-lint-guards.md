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
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/pipeline/
  - src/cli/
  - tests/languages/
  - tests/linker/
  - tests/framework_manifests/
  - tests/core/
  - docs/reference/
  - docs/milestones/LS-013-cross-repo-indexer-accuracy-and-lint-guards.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: All visibility-tier, homonym, pass-through, and duplicate-entropy guards derive from `LanguageProfile` capabilities rather than hardcoded language-name branches.'
  - 'INV-MANIFEST-COORDINATE-EXACT: Dependency lookup preserves raw package coordinates (`@scope/pkg`), normalizes distribution-to-import names via lockfiles, and discovers workspace-root manifests without losing `executionEnvironments`.'
  - 'INV-TYPE-SLOT-CONFINED: Type-reference walkers never treat value-expression metadata arguments (e.g. `Annotated[T, Depends(...)]`) as type references.'
acceptance_criteria:
  - 'AC-1: `LanguageProfile` declares `VisibilityModel` (`PackageScoped` vs `FileAndBarrel`); `over_wide_visibility` only flags single-file-only symbols or unused barrel exports in 2-tier languages (Python/TS/JS), eliminating ~2,400 false positives across the 5 audited repos.'
  - 'AC-2: `intra_crate_type_homonym`, `pass_through`, and `duplicates.block` respect profile capabilities (excluding nested inner types, framework entrypoints like `BaseCommand`/`Migration`/`Protocol`, CSS selectors, TS ambient merging, `__enter__`/`__exit__`/`__init__`, `anonymous@` closures, and low-entropy guard loops).'
  - 'AC-3: `DependencyRegistry` resolves distribution-to-import mappings via lockfiles (`uv.lock`, `Cargo.lock`, `pnpm-lock.yaml`, `package-lock.json`, `go.sum`), preserves `@scope/pkg` coordinates, reads `pyrightconfig.json` `executionEnvironments[].extraPaths`, and links cross-`linked_workspaces` template tags (`{% load ... %}`).'
  - 'AC-4: Value-flow unwraps `kind="type"` `aliased_type: TypeExpr`, propagates `TypeGuard[T]`/`x is T` narrowing, resolves generic `Type[T](...)` constructors and convergent ternary initializers, skips `Annotated[T, meta...]` value args in type walkers, links cross-file CSS `--*` custom properties, binds JS object-literal `this.<prop>`, and fixes `TYPE_CHECKING` mixin base clobbering.'
  - 'AC-5: `check_configured_state_db_collision` threads explicit `--config`/`--adapter` overrides, and `acdd lint --severity warning` is accepted as an alias for `warn`.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# LS-013: Cross-repo indexer accuracy, polyglot lint guards, and CLI/config ergonomics

Follow-up to the 5-repository `Gemini Carbon (High)` read-only indexer audit (`contextunity`, `contextunity-ext-kb`, `contextunity-ext-commerce`, `grid-view-spec`, `traverse-pim`). All 5 repos parsed with `0` parse errors and `0` lint errors, while exposing recurring universal gaps across `LanguageProfile` visibility modeling, `DependencyRegistry`, built-in structural lint rules, and polyglot value-flow/linking.

## Tasks in this milestone

### task: visibility-model-and-structural-lint-guards

```yaml
task_ref: visibility-model-and-structural-lint-guards
target: "Add `VisibilityModel` (`PackageScoped` vs `FileAndBarrel`) to `LanguageProfile` and add universal capability guards to `over_wide_visibility`, `intra_crate_type_homonym`, `pass_through`, and `duplicates.block`"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/db/lint/
  - tests/core/
  - tests/languages/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Built-in lint applicability is driven by `LanguageProfile` capability flags.'
acceptance_criteria:
  - 'AC-1: `over_wide_visibility` respects `FileAndBarrel` languages (Python/TS/JS) without advising impossible `pub(crate)` visibility.'
  - 'AC-2: `intra_crate_type_homonym`, `pass_through`, and `duplicates.block` skip nested inner types, mandatory framework entrypoints, CSS selectors, TS ambient merging, lifecycle hooks, `anonymous@` closures, and low-entropy guard loops.'
status: planned
subtasks:
  - subtask_ref: profile-visibility-model
    title: "Declare VisibilityModel on LanguageProfile and update over_wide_visibility"
  - subtask_ref: structural-lint-capability-guards
    title: "Add capability and entropy guards for homonym, pass_through, and block duplicates, plus framework validator/admin entrypoints and dynamic-import test harnesses"
```

### task: lockfile-import-coords-and-cross-workspace-templates

```yaml
task_ref: lockfile-import-coords-and-cross-workspace-templates
target: "Resolve distribution-to-import names via lockfiles, preserve `@scope/pkg` coordinates, read `pyrightconfig.json` `executionEnvironments[].extraPaths`, and stitch cross-`linked_workspaces` template libraries"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/linker/
  - tests/framework_manifests/
  - tests/linker/
invariants:
  - 'INV-MANIFEST-COORDINATE-EXACT: Raw package coordinates and lockfile graphs are preserved before module normalization.'
acceptance_criteria:
  - 'AC-3: Distribution-vs-import mismatches (`grpcio->grpc`, `PyYAML->yaml`, `python-telegram-bot->telegram`, `django-treebeard->treebeard`, `python-dotenv->dotenv`), `@eslint/js`, `executionEnvironments[].extraPaths`, and cross-workspace `{% load ... %}` resolve accurately.'
status: planned
subtasks:
  - subtask_ref: lockfile-dist-import-maps
    title: "Parse lockfiles and preserve @scope/pkg coordinates in DependencyRegistry"
  - subtask_ref: execution-envs-and-linked-templates
    title: "Support executionEnvironments extraPaths and cross-workspace template tag linking"
```

### task: polyglot-value-flow-narrowing-and-css-js-linking

```yaml
task_ref: polyglot-value-flow-narrowing-and-css-js-linking
target: "Persist `aliased_type: TypeExpr` on `kind=\"type\"` nodes, propagate `TypeGuard[T]`/`x is T` narrowing, resolve generic `Type[T](...)` and convergent ternary initializers, confine type walkers off `Annotated[T, meta...]` value args, link cross-file CSS `--*` custom properties, and bind JS object-literal `this.<prop>`"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - tests/receivers/
  - tests/linker/
invariants:
  - 'INV-TYPE-SLOT-CONFINED: Value-expression metadata arguments never emit phantom type-reference diagnostics.'
acceptance_criteria:
  - 'AC-4: Type aliases unwrap to container/struct methods, `TypeGuard`/`x is T` narrows receivers, generic constructors and convergent ternary initializers preserve types, `Annotated` value args do not leak into type walkers, `TYPE_CHECKING` mixin bases are preserved, CSS `var(--*)` links cross-file, and Alpine/JS object-literal `this.<prop>` resolves.'
status: planned
subtasks:
  - subtask_ref: type-aliases-narrowing-and-type-slots
    title: "Persist aliased_type TypeExpr, add TypeGuard/x-is-T narrowing, generic/ternary typing, and confine type walkers"
  - subtask_ref: css-custom-props-and-js-object-this
    title: "Link cross-stylesheet CSS custom properties and bind JS object-literal this.<prop>"
```

### task: config-collision-override-and-severity-alias

```yaml
task_ref: config-collision-override-and-severity-alias
target: "Thread explicit `--config`/`--adapter` through `check_configured_state_db_collision` and accept `--severity warning` as an alias for `warn` on CLI/lint parsing"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/pipeline/cold.rs
  - crates/acdd-lint/src/
  - src/cli/
  - tests/core/
  - tests/acdd/
invariants:
  - 'INV-CONFIG-OVERRIDE-RESPECTED: Explicit `--config`/`--adapter` overrides apply consistently to collision checks.'
acceptance_criteria:
  - 'AC-5: `acdd --config <valid.yaml> --db <out.sqlite> build` succeeds even when `<root>/acdd.yaml` has unrelated stale workflow keys, and `acdd lint --severity warning` behaves identically to `--severity warn`.'
status: planned
subtasks:
  - subtask_ref: thread-adapter-collision-check
    title: "Forward explicit adapter_path into check_configured_state_db_collision"
  - subtask_ref: lint-severity-warning-alias
    title: "Accept warning as an alias for warn in LintSeverity parsing"
```
