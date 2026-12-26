---
id: LN-009-framework-convention-facts-for-lint-rules
title: "Context-owned registry, canonical callable roles, and framework convention facts"
spec: contract
status: planned
depends_on:
  - LN-008-clean-linter-architecture-and-engine-hardening
  - LS-013-cross-repo-indexer-accuracy-and-lint-guards
  - LS-016-value-position-references-and-unified-liveness
guidance:
  hitl: pro
owners:
  - crates/acdd-lint/src/settings/
  - crates/acdd-index/src/languages/manifests/
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/languages/programming/
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/linker/python/value_flow.rs
  - crates/acdd-index/src/models/details.rs
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/lint/
  - tests/framework_manifests/
  - tests/languages/
  - tests/query_context/
  - docs/reference/
  - docs/runbooks/
  - docs/architecture/
  - skills/acdd/references/frameworks/
  - website/
  - ROADMAP.md
  - docs/milestones/LN-009-framework-convention-facts-for-lint-rules.md
invariants:
  - 'INV-REGISTRY-CONTEXT-OWNED: `LintIndexData` binds `workspace_root` once at construction (no per-call `Option<&Path>` or `preload_dependency_registry` whitelist); `load_dead_tails_graph` / `Liveness` takes `&DependencyRegistry` (with metadata fallback for CLI queries), and framework packs always resolve per workspace (`workspace_path(&node.path).0`).'
  - 'INV-CALLABLE-ROLE-SINGLE-OWNER: One `CallableRole` owner in `db/traversal/` classifies `ContractDeclaration` (`Trait | Interface | Service`, including `.proto` RPCs), `ContractImplementation` (`impl Trait`, `Implements` edges, `has_trait_default`, and transitive contract-ancestor overrides), `WorkspaceOverride` (cycle-safe transitive ancestor walk over `Inherits | Bases | Implements | Extends` + `Contains` + direct `Overrides` edges), `LanguageHook` (profile-declared dunders and PEP 562 `__getattr__`/`__dir__`), `ExternalOverride` (`ClassAncestry` + `is_open_override`), and `FrameworkInvoked`. No rule duplicates `trait_members` or `override_members`.'
  - 'INV-CONVENTION-FACT-SINGLE-OWNER: Every rule needing framework facts (data carrier, per-file type name, invoked override, exported entrypoint, test driver) queries one resolver (`ClassAncestry` + `FrameworkConventions`) over effective per-workspace packs. No rule and no language profile holds framework base names (`INV-SINGLE-OWNER`, `INV-FRAMEWORK-DATA-BOUNDARY`).'
  - 'INV-CONVENTION-PROVEN-MATCH: A class convention applies only when `ClassAncestry` proves the base against per-file import bindings and transitive `inherits` edges. A matching class name, method name, or file name alone never silences a finding.'
  - 'INV-CONVENTION-KEEPS-DEFECTS: Every rule that reads convention facts keeps at least one failing example using the same framework, so a wider exemption breaks `acdd lint eval` or the corpus test.'
  - 'INV-CONVENTION-LOCAL-OVERRIDE: New framework-pack fields follow existing merge, `replace: true`, `enabled = false`, and strict parsing of `.acdd/frameworks/<id>.{toml,yaml,yml}` consistently across `acdd query dead_tails`, full lint, and isolated `--rule` runs. Lint-only rule options (`public_surface_roots` in `.acdd/lint/settings.yaml`) pass into `Liveness` as plain `&[String]` from lint settings while `acdd query dead_tails` runs without lint settings (preserving ADR 0016 `no-lint` compilation).'
acceptance_criteria:
  - 'AC-1: GIVEN `acdd query dead_tails`, full `acdd lint`, and isolated `acdd lint --rule <id>` with local `.acdd/frameworks/*.toml` in primary and linked workspaces, WHEN they run, THEN all three resolve the exact same per-workspace `DependencyRegistry` without `OnceLock` order sensitivity. Proof: registry ownership tests.'
  - 'AC-2: GIVEN `.proto` `service`/`rpc` declarations, `Interface`/`Trait` members, Python dunders (`__init__`, `__enter__`, `__exit__`, `__aenter__`, `__aexit__`), Python PEP 562 `__getattr__`/`__dir__`, stdlib overrides (`HTMLParser.handle_startendtag`, `ast.NodeVisitor.visit_*`), and callables with `Mutates` edges or external calls alongside a delegation call, WHEN `dead_tails`, `arch.design_depth.pass_through`, and `duplicates.signature_homonym` run, THEN none are falsely flagged, AND a genuine pass-through wrapper or non-hook duplicate signature stays reported. Proof: callable-role corpus and eval tests.'
  - 'AC-3: GIVEN non-exported vs exported TypeScript `interface` declarations (verified via `typescript/visibility.rs` fixing `is_public` for `type_only` exports, with explicit `unused_public_api` coverage for `export type` tracking) and module-private `_`-prefixed Python classes (respecting `__all__`, and using the enclosing module-level owner visibility for nested `Parent.Inner` classes) vs public Python classes, WHEN `syntax.intra_crate_type_homonym` runs using `VisibilityModel::FileAndBarrel` + `is_public`, THEN private types give 0 findings and exported/public `interface`/class/nested `Parent.Inner` homonyms stay reported; GIVEN Django `Migration` and `Command` with proven bases, THEN they give 0 findings while unproven `Migration`/`Command` stay reported. Proof: homonym and `unused_public_api` corpus and eval tests.'
  - 'AC-4: GIVEN Django/Pydantic/SQLAlchemy/SQLModel/attrs/msgspec models behind intermediate abstract bases (including aliased imports), WHEN `arch.design_depth.field_leak` runs, THEN they give 0 findings while plain-class outside mutations stay reported, AND Python profile holds 0 hard-coded framework base names. Proof: carrier corpus and eval tests.'
  - 'AC-5: GIVEN all 17 bundled framework packs (Django/DRF, Pydantic, SQLAlchemy, SQLModel, attrs, msgspec, Celery, Flask, FastAPI, Starlette, Typer, Click, Textual, Alembic, GridViewSpec, Next.js, Storybook) covering overrides, callbacks, attribute-form imported decorators (`@admin.action`), exports, and `test_drivers` (`TestClient`, `CliRunner.invoke`, Flask `client`, Django `call_command`/`run_checks`/`get_app_config`), WHEN `dead_tails`, `unused_public_api`, `signature_homonym`, `test_without_production_path`, and `docs.invariant_without_test_reach` (including `acdd-rule`-enforced invariants) run over LS-016 `Liveness`, THEN each declared convention gives 0 findings while each retained defect stays reported; GIVEN opt-in `public_surface_roots` (`RootReason::PublicSurface`) set in `.acdd/lint/settings.yaml` for a library package, THEN declared public exports are rooted while internal dead code stays reported (default unset = unchanged strict behavior). Proof: multi-framework corpus and eval tests.'
  - 'AC-6: GIVEN the pinned Django reference package (`contextunity-erp` @ `4a4ebc3`, unchanged lint config), WHEN `acdd lint --categories all` runs immediately before and after LN-009 (re-baselined after LS-016, LN-010, and LS-018 if scheduled earlier), THEN all 23 convention false positives (12 `intra_crate_type_homonym`, 3 `field_leak`, 6 `test_without_production_path`, 2 `docs.invariant_without_test_reach`) are eliminated while real defects remain reported, AND this repository stays at 0 findings. Proof: recorded before/after finding-list diff in Task 5.'
  - 'AC-7: GIVEN updated reference docs, skill pack examples, and website pages, WHEN `acdd docs check`, `acdd validate`, `acdd lint eval`, and `./website/build.sh --check` run, THEN all pass. Proof: documentation and website gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LN-009: Context-owned registry, canonical callable roles, and framework convention facts

Audit across four production repositories (`contextunity-erp`, `grid-view-spec`, `traverse-pim`, `contextunity`) showed that framework false positives and cross-rule drift stem from three structural gaps:

1. **Split `DependencyRegistry` ownership**: `LintIndexData::dependency_registry(conn, Option<&Path>)` lets the first caller poison a shared `OnceLock` (patched by a stale `preload_dependency_registry` whitelist in `lint/registry.rs`); `dead_tails_paged` ignores local `.acdd/frameworks/*`; and `dead_tails_manifest_rules("")` ignores linked workspaces.
2. **Duplicated callable-role classification**: "Contract member" (`trait_members`) is duplicated across `dead_tails/graph.rs`, `design_depth/universal.rs`, and `duplicates.rs` (`dead_tails/graph.rs` misses `Interface` and `.proto` `service`, causing 57 false `.proto` `unreachable` findings), while `arch/edges.rs` (`InterfaceDispatchIndex`) tracks overlapping contract declarations separately; `override_members` in `design_depth/universal.rs` owns a local transitive ancestor walk (`Inherits | Bases | Implements | Extends`) that should live once in `CallableRole` (since linker `emit_inherited_method_edges` only emits `Overrides` against direct bases); language hooks (Python dunders, PEP 562 `__getattr__`/`__dir__`) and external-base overrides (`HTMLParser.handle_startendtag`, `ast.NodeVisitor.visit_*`) have no single owner; and `typescript/visibility.rs` marks `export interface`/`export type` as `is_public = false` because it filters `!export.type_only`.
3. **Missing pack convention facts & `ClassAncestry`**: Framework packs cannot express `data_carrier`, `per_file_name`, exact `overrides`, `data_carrier_decorators`, `exported_entrypoints`, or `test_drivers`; modeling a base in a pack currently *removes* its open-override root in `dead_tails`; and `Python::attribute_roles` hardcodes `BaseModel` and `models.Model` against `INV-FRAMEWORK-DATA-BOUNDARY`.

## Problem statement (pinned Django reference audit)

Reference package: `contextunity-erp` at commit `4a4ebc3` (Django 5.2, Python 3.13, unchanged config). Pre-`LS-016`/`LN-010` audit baseline reported 112 warnings, 0 errors (exact pre-LN-009 counts will be re-captured after `LS-016`/`LN-010` land, and AC-6 compares exact eliminated/retained finding lists rather than raw totals alone):

| Rule | Pre-LS-016 audit | Convention / engine gap | Expected delta | What stays |
|---|---:|---:|---:|---|
| `syntax.intra_crate_type_homonym` | 12 | 12 | -12 (0) | |
| `arch.design_depth.field_leak` | 3 | 3 | -3 (0) | |
| `syntax.test_without_production_path` | 15 | 6 | -6 | 3 need consumer `harness_roots`; 6 test literals/files with no production callable |
| `docs.invariant_without_test_reach` | 2 | 2 | -2 (0) | |
| `dead_tails.phantom_tested` | 69 | 0 | 0 | Uncalled library services (opt-in `public_surface_roots` unset in unchanged config) |
| `duplicates.reuse_hint` | 3 | 0 | 0 | Advisory similar bodies (D2) |
| `arch.design_depth.pass_through` | 1 | 0 | 0 | Real one-call wrapper |
| `duplicates.parallel_helper`, `duplicates.block` | 2 | 0 | 0 | Real duplicates |
| `lint.stale_allow_entry` | 5 | 0 | 0 | Consumer allow file cleanup |
| **Total** | **112** | **23** | **-23** | |

Additional verified evidence from `grid-view-spec`, `traverse-pim`, and `contextunity`:
- `.proto` `service`/`rpc`: 57 false `dead_tails.unreachable` in `contextunity`.
- Python PEP 562 `__getattr__(name)`: 8 false `duplicates.signature_homonym` in `contextunity`.
- `pass_through`: false findings on `__init__`, `__exit__`, `__aexit__`, `HTMLParser.handle_startendtag`, `ast.NodeVisitor.visit_*`, and functions with `Mutates` or external calls (`_parse`, `order.status = ...; order.save()`).
- `intra_crate_type_homonym`: non-exported TS `interface Props` and Python `_Page(Protocol)`.
- `test_without_production_path`: Starlette/FastAPI `TestClient` (10 in `contextunity`), Typer/Click `CliRunner.invoke` (19 in `contextunity`), Flask `client`.
- Bundled packs: `typer-callback` (currently duplicated in `contextunity.toml`), Textual `overrides`, GridViewSpec `GridViewHost`/`XlsxBackend`/`PdfBackend` `overrides`, plus SQLAlchemy, SQLModel, attrs, msgspec, Celery, Flask, FastAPI, Alembic, Next.js, and Storybook.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0011](../adr/0011-language-linkers-and-framework-manifests.md) | Framework behavior is typed, strictly parsed pack data; manifests do not depend on `db` or `linker/resolution` (`ARCH-MANIFEST-NO-DB-OR-LINKER-RES`). |
| [ADR 0016](../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | `CallableRole`, `ClassAncestry`, and `FrameworkConventions` live in `db/traversal/` (outside `lint`-gated `db/lint/`). Rule options (`public_surface_roots`) live in `crates/acdd-lint/src/settings/` and enter `db/traversal/` as plain `&[String]`. |
| [Framework data boundary](../architecture/modularity.md#framework-data-boundary) | `INV-FRAMEWORK-DATA-BOUNDARY`: `BaseModel` and `models.Model` leave `Python::attribute_roles` for packs. |
| [LS-016](archive/LS-016-value-position-references-and-unified-liveness.md) | Provides the single cached `Liveness` graph with typed `RootReason` consumed by `dead_tails`, `unused_public_api`, `production_paths`, and `docs_lint`. |

This milestone changes no ADR text and requires no SQLite schema version bump.

## Resolved decisions

| Id | Decision | Rationale |
|---|---|---|
| D1 | Opt-in `public_surface_roots` in `.acdd/lint/settings.yaml` (default empty), passed as `&[String]` into `Liveness` as `RootReason::PublicSurface` during lint runs (`acdd query dead_tails` passes empty to keep ADR 0016 `no-lint` isolation). | Keeps strict `phantom_tested` for apps and `contextunity-erp` (default unset), while allowing libraries like `grid-view-spec` (274 findings) to root declared public exports without hiding internal dead code. |
| D2 | Keep `duplicates.reuse_hint` unchanged (`min_similar_percent`). | Advisory and accurate. |
| D3 | Reuse existing `VisibilityModel::FileAndBarrel` + `is_public` in `intra_crate_type_homonym` (after fixing `typescript/visibility.rs` so `export interface`/`export type` get `is_public = true`, adding Python `__all__` visibility handling, and checking the enclosing module-level owner's `is_public` for nested Python `Parent.Inner` classes). Document `unused_public_api` tracking of newly public `export type` declarations. | Zero new `LanguageProfile` method; does not affect Rust `PackageScoped` (`pub(crate)`) types; preserves nested `Parent.Inner` homonym checks. |
| D4 | Bundle all 17 new/extended packs in the binary (`attrs`, `msgspec`, `sqlmodel`, `flask`, `alembic`, `next`, `storybook`, plus updates to `django`, `pydantic`, `sqlalchemy`, `celery`, `fastapi`, `starlette`, `typer`, `click`, `textual`, `gridviewspec`). | Auto-discovered by `build_manifests.rs`; zero-config accuracy for consumers. |

## Design decision

1. **Registry owned by context**: Bind `workspace_root` once inside `LintIndexData` (deleting `Option<&Path>` from `dependency_registry` across all callers and deleting `preload_dependency_registry`). Pass `&DependencyRegistry` into `Liveness`/`dead_tails` (with `workspace_dependency_registry` fallback in `acdd query dead_tails`), and resolve manifests per workspace (`workspace_path(&node.path).0`).
2. **One `CallableRole` resolver (`db/traversal/callable_roles.rs`)**: Classifies `ContractDeclaration` (`Trait | Interface | Service`), `ContractImplementation` (`impl Trait`, `Implements` edges, `has_trait_default`, and transitive contract-ancestor overrides), `WorkspaceOverride` (cycle-safe transitive ancestor walk over `Inherits | Bases | Implements | Extends` + `Contains` unioned with direct `Overrides` edges), `LanguageHook` (one `LanguageProfile` method covering Python dunders and PEP 562 `__getattr__`/`__dir__`), `ExternalOverride` (`ClassAncestry` + `is_open_override`), and `FrameworkInvoked`. Replaces duplicate `trait_members` loops and `override_members`, and feeds contract-declaration checks in `arch/edges.rs` (`InterfaceDispatchIndex`).
3. **One `ClassAncestry` + `FrameworkConventions` resolver (`db/traversal/framework_conventions.rs`)**: Proves transitive external bases once via on-demand `local_facts` import bindings and `inherits` edges; serves `data_carrier`, `per_file_name`, `overrides` (refining rather than deleting open-override roots), `data_carrier_decorators`, `exported_entrypoints`, and `test_drivers`. Because `production_paths` and `docs_lint` already consume LS-016's single `Liveness` graph, adding `test_drivers` + ORM class-receiver + `inherits` edges in one place fixes both rules simultaneously.

## Non-goals

- Structural subtyping for Python `typing.Protocol` / TypeScript `interface` implementations without explicit inheritance ([LS-018](archive/LS-018-structural-interface-and-protocol-satisfaction.md)).
- String-referenced callables in settings (`MIDDLEWARE`, `context_processors`); consumers may list them via local `exported_entrypoints`.
- Raw database cursor calls in tests (still reported: cursor proves no target model).
- Distribution-to-import package aliases (`arch.unresolved_import`).
- Changes in consumer repositories (`harness_roots`, `public_surface_roots`, stale allow entries).

## Tasks in this milestone

Tasks run in sequence in 5 bounded steps (each well below the 400–500 LOC ceiling) so each layer builds cleanly on the previous owner.

### task: registry-context-owner

```yaml
task_ref: registry-context-owner
target: "Bind workspace_root once on LintIndexData, delete Option<&Path> from dependency_registry across all lint/eval/edit-pulse callers, remove preload_dependency_registry, pass &DependencyRegistry into Liveness/dead_tails with metadata fallback for CLI queries, and resolve framework packs per workspace"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/languages/dependency_registry/language_context.rs
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/lint/types/
  - crates/acdd-index/src/db/lint/registry.rs
  - crates/acdd-index/src/db/lint/mod.rs
  - crates/acdd-index/src/db/lint/eval.rs
  - crates/acdd-index/src/db/lint/edit_pulse/rules.rs
  - crates/acdd-index/src/db/lint/arch/perf_io.rs
  - crates/acdd-index/src/db/lint/design_depth/universal.rs
  - crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs
  - crates/acdd-index/src/db/lint/hygiene/dead_tails.rs
  - crates/acdd-index/src/db/lint/hygiene/production_paths.rs
  - crates/acdd-index/src/db/lint/hygiene/stub_and_equality.rs
  - crates/acdd-index/src/db/lint/hygiene/unused_public_api/mod.rs
  - crates/acdd-index/src/db/lint/docs_lint.rs
  - crates/acdd-index/src/db/lint/syntax/mod.rs
  - tests/query_context/
invariants:
  - 'INV-REGISTRY-CONTEXT-OWNED: `LintIndexData::dependency_registry(conn)` takes no root argument; `dead_tails` queries, full lint, isolated `--rule` runs, `eval`, and `edit_pulse` resolve identical per-workspace manifests.'
acceptance_criteria:
  - 'AC-1: GIVEN primary and linked workspaces with local `.acdd/frameworks/*.toml`, WHEN `acdd query dead_tails`, full `acdd lint`, and isolated `acdd lint --rule <id>` run in any order, THEN all resolve the same per-workspace registry.'
status: planned
subtasks:
  - subtask_ref: lint-index-owns-root
    title: "Store workspace_root on LintIndexData, remove Option<&Path> from dependency_registry across all lint/eval/edit_pulse callers, and delete preload_dependency_registry"
  - subtask_ref: dead-tails-per-workspace-registry
    title: "Pass &DependencyRegistry into Liveness/dead_tails (with workspace_dependency_registry fallback for CLI queries) and resolve packs by workspace_path(&node.path).0"
  - subtask_ref: registry-ownership-tests
    title: "Add tests proving query dead_tails, full lint, and isolated --rule runs agree on primary and linked-workspace packs"
```

- **Wave**: `0` | **Budget**: `max_net_loc: 80` (`~25` expected / near 0 net deletion; headroom covers `db/lint/types/mod.rs` split module headers & per-workspace lookup).
- **Mutation to catch**: passing `None` into `OnceLock` before `Some(root)`; hardcoding `""` workspace in `dead_tails_manifest_rules`; `dead_tails_paged` ignoring local `.acdd/frameworks/*`.

### task: callable-role-owner

```yaml
task_ref: callable-role-owner
target: "Introduce one CallableRole owner in db/traversal/ (ContractDeclaration incl. Interface/Service/.proto RPC, ContractImplementation and WorkspaceOverride via transitive ancestor walk + Implements/Overrides edges, LanguageHook via LanguageProfile, ExternalOverride), delete duplicate trait_members and override_members, harden pass_through for Mutates and external calls, fix TypeScript type_only export visibility (with unused_public_api coverage for export type), and respect Python __all__ and nested owner visibility in intra_crate_type_homonym"
contract_revision: 1
depends_on:
  - registry-context-owner
tags:
  - default
scope:
  - crates/acdd-index/src/languages/profile/language_profile.rs
  - crates/acdd-index/src/languages/programming/python/
  - crates/acdd-index/src/languages/programming/typescript/visibility.rs
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/lint/design_depth/
  - crates/acdd-index/src/db/lint/duplicates.rs
  - crates/acdd-index/src/db/lint/syntax/mod.rs
  - crates/acdd-index/src/db/lint/arch/edges.rs
  - crates/acdd-index/src/db/lint/hygiene/unused_public_api/
  - crates/acdd-index/src/db/lint/catalog/
  - tests/framework_manifests/
  - tests/languages/
  - tests/query_context/
invariants:
  - 'INV-CALLABLE-ROLE-SINGLE-OWNER: `dead_tails`, `pass_through`, `signature_homonym`, and contract-declaration classification in `arch/edges.rs` query one `CallableRole` owner with zero duplicate `trait_members` or `override_members`.'
acceptance_criteria:
  - 'AC-2: GIVEN `.proto` `service`/`rpc` declarations, `Interface`/`Trait` methods, Python dunders (`__init__`, `__enter__`, `__exit__`, `__aenter__`, `__aexit__`), PEP 562 `__getattr__`/`__dir__`, `HTMLParser.handle_startendtag`, `ast.NodeVisitor.visit_*`, and callables with `Mutates` or external calls (`logger.info`, `tree.feed`), WHEN `dead_tails`, `pass_through`, and `signature_homonym` run, THEN none are falsely flagged, while genuine pass-through wrappers and duplicate free functions stay reported.'
  - 'AC-3: GIVEN exported vs non-exported TS `interface` (`export interface Props` and `export { Props }`) and public vs `_`-prefixed Python classes (respecting `__all__`, and deriving nested `Parent.Inner` visibility from the enclosing module-level owner), WHEN `syntax.intra_crate_type_homonym` runs via `VisibilityModel::FileAndBarrel` + `is_public`, THEN private types give 0 findings and exported/public `interface`, class, and nested `Parent.Inner` homonyms stay reported; GIVEN `export type` now marked `is_public = true`, THEN `unused_public_api` tracks unused `export type` consistently with existing public-type semantics.'
status: planned
subtasks:
  - subtask_ref: callable-role-module
    title: "Add db/traversal/callable_roles.rs and one LanguageProfile::is_language_hook method (Python dunders + PEP 562)"
  - subtask_ref: migrate-consumers-and-pass-through
    title: "Replace duplicate trait_members copies and override_members with CallableRole, feed arch/edges.rs contract classification from it, and check Mutates + external_occurrences in pass_through"
  - subtask_ref: visibility-file-and-barrel-homonym
    title: "Fix typescript/visibility.rs is_public for exported interface/type declarations, add Python __all__ visibility support, check enclosing owner visibility for nested Python classes in intra_crate_type_homonym, and verify unused_public_api on export type"
  - subtask_ref: callable-role-tests
    title: "Add corpus and eval tests for .proto RPC, PEP 562, dunders, external overrides, Mutates/external pass_through, TS/Python homonym visibility (incl. Parent.Inner and __all__), and TS export type unused_public_api"
```

- **Wave**: `1` | **Budget**: `~290` net production LOC (includes new Python `__all__` parsing). Escalate before `~390`.
- **Edge cases**: `export interface Foo` AND `interface Foo {}; export { Foo };` -> `is_public = true` in TS; `export type Bar = ...` -> `is_public = true` (tracked by `unused_public_api`, NOT selected by `intra_crate_type_homonym` which queries `class/struct/enum/trait/interface`); Python `_Helper` listed in `__all__` -> `is_public = true`; Python `Public` omitted from explicit `__all__` -> `is_public = false`; Python nested `class Parent: class Inner:` -> inherits `Parent`'s module-level `is_public` so `Parent.Inner` stays checked while `_Private.Inner` is skipped; Rust `pub(crate)` struct (`VisibilityModel::PackageScoped`) -> still checked by `intra_crate_type_homonym`; `.proto` `service` `rpc` (`kind = "function"` inside `kind = "service"`) -> `ContractDeclaration` -> 0 `dead_tails.unreachable`.
- **Mutation to catch**: dropping `export interface` `is_public` in TS; hiding nested Python `Parent.Inner` because `Inner` has non-module scope; ignoring `unused_public_api` impact on `export type`; leaving `Interface` or `Service` out of `ContractDeclaration`; forgetting `external_occurrences` in `pass_through`.

### task: pack-schema-and-class-ancestry

```yaml
task_ref: pack-schema-and-class-ancestry
target: "Add class convention fields (data_carrier, per_file_name, overrides, data_carrier_decorators, exported_entrypoints, test_drivers) to FrameworkManifest and opt-in RuleOption::PublicSurfaceRoots to acdd-lint, and implement ClassAncestry and FrameworkConventions in db/traversal/framework_conventions.rs"
contract_revision: 1
depends_on:
  - callable-role-owner
tags:
  - default
scope:
  - crates/acdd-lint/src/settings/
  - crates/acdd-index/src/languages/manifests/framework.rs
  - crates/acdd-index/src/languages/dependency_registry/language_context.rs
  - crates/acdd-index/src/linker/python/value_flow.rs
  - crates/acdd-index/src/db/traversal/
  - tests/framework_manifests/
  - tests/languages/rust/syntax.rs
invariants:
  - 'INV-CONVENTION-PROVEN-MATCH: `ClassAncestry` proves external bases against per-file import bindings (on-demand `local_facts`) and transitive `inherits` edges; modeling a base in a pack refines `overrides` without deleting open-override roots.'
  - 'INV-CONVENTION-LOCAL-OVERRIDE: New pack fields merge, replace, disable, and validate strictly (allowing empty `members` on convention-only classes).'
acceptance_criteria:
  - 'AC-4: GIVEN unit fixtures with transitive bases (`Order(TenantModel)` -> `TenantModel(m.Model)` via `import django.db.models as m`), aliased imports, inheritance cycles, and local unimported shadowing (`class Model`), WHEN `ClassAncestry` and `FrameworkConventions` run, THEN proven bases match and unproven local classes never match.'
  - 'AC-5: GIVEN `FrameworkManifest` TOML/YAML with the 6 new fields plus local `replace: true` / `enabled = false` overrides and `RuleOption::PublicSurfaceRoots` in `.acdd/lint/settings.yaml`, THEN strict validation accepts valid configs and rejects invalid configs (such as `exported_entrypoints` without package activation).'
status: planned
subtasks:
  - subtask_ref: pack-schema-and-public-surface-option
    title: "Add and strictly validate the 6 pack fields in FrameworkManifest (allowing empty members) and RuleOption::PublicSurfaceRoots in acdd-lint"
  - subtask_ref: class-ancestry-and-conventions-resolver
    title: "Implement ClassAncestry (import-binding proven transitive bases) and FrameworkConventions in db/traversal/framework_conventions.rs"
  - subtask_ref: schema-and-resolver-tests
    title: "Add unit tests for ClassAncestry (aliased imports, transitive bases, cycles, local shadowing) and pack merge/replace/disable validation"
```

- **Wave**: `2` | **Budget**: `~220` net production LOC. Escalate before `~320`.
- **Edge cases**: aliased `import django.db.models as m` -> proven; local `class Model` -> not matched; `exported_entrypoints` without package activation -> validation error; `clean_*` matches `clean_status` not `clean`; inheritance cycle -> terminates; `public_surface_roots` unset -> empty slice default.
- **Mutation to catch**: matching bases by bare text without file import proof; rejecting convention-only `[[class_hierarchy]]` entries with empty `members`; looping on cyclic `inherits`.

### task: wire-conventions-into-rules

```yaml
task_ref: wire-conventions-into-rules
target: "Wire ClassAncestry, FrameworkConventions, and public_surface_roots into field_leak, intra_crate_type_homonym, signature_homonym, Liveness (overrides, exports, test_drivers, ORM/inherits, RootReason::PublicSurface), and docs_lint (acdd-rule), add attribute-form imported decorators in Python, and delete hard-coded framework base names from Python::attribute_roles"
contract_revision: 1
depends_on:
  - pack-schema-and-class-ancestry
tags:
  - default
scope:
  - crates/acdd-index/src/languages/programming/python/mod.rs
  - crates/acdd-index/src/languages/programming/python/decorated_registration.rs
  - crates/acdd-index/src/languages/manifests/python/django.toml
  - crates/acdd-index/src/languages/manifests/python/pydantic.toml
  - crates/acdd-index/src/languages/manifests/python/sqlalchemy.toml
  - crates/acdd-index/src/models/details.rs
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/lint/types/
  - crates/acdd-index/src/db/lint/mod.rs
  - crates/acdd-index/src/db/lint/eval.rs
  - crates/acdd-index/src/db/lint/design_depth/field_leak.rs
  - crates/acdd-index/src/db/lint/syntax/mod.rs
  - crates/acdd-index/src/db/lint/duplicates.rs
  - crates/acdd-index/src/db/lint/hygiene/
  - crates/acdd-index/src/db/lint/docs_lint.rs
  - crates/acdd-index/src/db/lint/catalog/
  - tests/framework_manifests/
invariants:
  - 'INV-CONVENTION-FACT-SINGLE-OWNER: Python profile holds no Django/Pydantic base names; all rules consume `ClassAncestry` + `FrameworkConventions`.'
  - 'INV-CONVENTION-KEEPS-DEFECTS: Every wired rule has both passing convention eval fixtures and failing defect fixtures using the same framework.'
acceptance_criteria:
  - 'AC-3: GIVEN Django `Migration`/`Command` with proven bases vs unproven local classes, THEN `intra_crate_type_homonym` reports only unproven classes.'
  - 'AC-4: GIVEN Django/Pydantic/SQLAlchemy models behind intermediate abstract bases, THEN `field_leak` gives 0 findings while plain-class mutations give 1, AND `Python::attribute_roles` contains 0 framework base names.'
  - 'AC-5: GIVEN `overrides`, `exported_entrypoints`, `test_drivers`, attribute-form decorators (`@admin.action`), ORM/inherited test reach in unified `Liveness`, `acdd-rule`-enforced invariants in `docs_lint`, and opt-in `public_surface_roots` (`RootReason::PublicSurface`), THEN all positive conventions pass and all negative/retained defects fail.'
status: planned
subtasks:
  - subtask_ref: wire-rules-and-attribute-decorators
    title: "Wire field_leak, homonym, signature_homonym, Liveness (overrides, exports, test_drivers, ORM/inherits, PublicSurface), docs_lint (acdd-rule), and Python attribute-form imported decorators; remove Python::attribute_roles framework hardcode"
  - subtask_ref: wired-rule-eval-tests
    title: "Add eval examples and integration tests proving positive conventions and retained defects across all wired rules"
```

- **Wave**: `3` | **Budget**: `~220` engine Rust (escalate before `~280` Rust) + `~120` embedded catalog examples & minimal vertical-slice TOML = `~340` total scoped non-test LOC (`max_net_loc: 360`).
- **Edge cases**: `test_drivers` shadowed by workspace function -> workspace function wins; `acdd-rule` naming a different invariant -> no effect; `public_surface_roots` unset -> strict default; `public_surface_roots` set -> roots declared public exports without rooting private helpers; Rust `#[derive(Serialize)]` and Python `@dataclass` stay in profiles; modeling a base in a pack refines `overrides` without deleting open-override roots.
- **Mutation to catch**: making all members of a modeled base live; skipping all invariants when any `acdd-rule` exists; letting `public_surface_roots` root private helpers; leaving `BaseModel`/`models.Model` in `python/mod.rs`.

### task: framework-pack-data-and-regression

```yaml
task_ref: framework-pack-data-and-regression
target: "Populate bundled framework pack data for all 17 frameworks (Django/DRF, Pydantic, SQLAlchemy, SQLModel, attrs, msgspec, Celery, Flask, FastAPI, Starlette, Typer, Click, Textual, Alembic, GridViewSpec, Next.js, Storybook), add the multi-framework corpus with retained defects, document all fields and options, sync website, and verify pinned-commit regression diffs"
contract_revision: 1
depends_on:
  - wire-conventions-into-rules
tags:
  - default
scope:
  - crates/acdd-index/src/languages/manifests/python/
  - crates/acdd-index/src/languages/manifests/typescript/
  - crates/acdd-index/src/languages/manifests/mod.rs
  - tests/framework_manifests/
  - docs/reference/
  - docs/runbooks/framework-packs.md
  - docs/architecture/modularity.md
  - skills/acdd/references/frameworks/
  - website/
invariants:
  - 'INV-CONVENTION-KEEPS-DEFECTS: Every framework fixture asserts exact finding lists including at least one retained real defect.'
  - 'INV-CONVENTION-FACT-SINGLE-OWNER: Pack data only (zero Rust framework branches); `docs/reference/framework-manifests.md` owns pack field semantics and `docs/reference/configuration.md` owns `public_surface_roots` (including its lint-only scope vs `acdd query dead_tails`).'
acceptance_criteria:
  - 'AC-5: GIVEN fixtures for all 17 frameworks (Django/DRF, Pydantic, SQLAlchemy, SQLModel, attrs, msgspec, Celery, Flask, FastAPI, Starlette, Typer, Click, Textual, Alembic, GridViewSpec, Next.js, Storybook), WHEN rules run, THEN declared conventions give 0 findings and every retained defect stays reported.'
  - 'AC-6: GIVEN `contextunity-erp` at commit `4a4ebc3` with unchanged config, WHEN `acdd lint --categories all` runs immediately before and after LN-009, THEN all 23 targeted convention false positives are eliminated while real defects remain reported, AND this repository stays at 0 findings.'
  - 'AC-7: GIVEN updated docs, skill examples, and website, WHEN `acdd docs check`, `acdd validate`, `acdd lint eval`, and `./website/build.sh --check` run, THEN all pass.'
status: planned
subtasks:
  - subtask_ref: bundled-pack-data
    title: "Add/update bundled TOML packs for all 17 frameworks (Django/DRF, Pydantic, SQLAlchemy, SQLModel, attrs, msgspec, Celery, Flask, FastAPI, Starlette, Typer, Click, Textual, Alembic, GridViewSpec, Next.js, Storybook)"
  - subtask_ref: multi-framework-corpus
    title: "Add tests/framework_manifests/convention_corpus.rs asserting exact finding lists and retained defects per framework"
  - subtask_ref: docs-website-and-regression
    title: "Update reference docs, runbooks, skill examples, and website; record before/after finding diffs on pinned contextunity-erp @ 4a4ebc3 and this repository"
```

- **Wave**: `4` | **Budget**: `~0..20` engine Rust (`<= 50` Rust) + `~220` TOML pack data + `~150` docs/examples/website = `~380` total scoped non-test LOC (`max_net_loc: 420`).
- **New pack files**: `attrs.toml`, `msgspec.toml`, `sqlmodel.toml`, `flask.toml`, `alembic.toml` in `manifests/python/`; `next.toml`, `storybook.toml` in `manifests/typescript/` (auto-bundled by `build_manifests.rs`).
- **Regression procedure**: export pinned commit `4a4ebc3` of `contextunity-erp` to a temp dir (never use consumer working tree), point linked workspaces at existing checkouts, capture the exact pre-LN-009 baseline (after `LS-016`/`LN-010`) and post-LN-009 finding lists per rule, and verify every eliminated finding is one of the 23 convention gaps while real defects stay reported.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval && ./website/build.sh --check`, plus full repository verification gate (`cargo test --workspace --all-targets`).

## Risks

| Risk | Control |
|---|---|
| Broad pack exemptions hide real dead code. | `INV-CONVENTION-KEEPS-DEFECTS`, exact finding lists per framework, and member-level `overrides` instead of `subclass_entrypoints`. |
| Reading `local_facts` for import bindings in `ClassAncestry` slows lint. | Build resolver once per lint run and decode `local_facts` only for files declaring classes with external base text. |
| Fixing `export type` visibility in TS surfaces previously ignored unused `export type` items in `unused_public_api`. | Document explicitly in D3 and verify existing TS tests + dedicated `unused_public_api` fixture in Task 2. |
| Disabling/replacing Django or Pydantic pack locally changes carrier results. | Intended behavior of `INV-CONVENTION-LOCAL-OVERRIDE`; document clearly in `framework-manifests.md`. |
