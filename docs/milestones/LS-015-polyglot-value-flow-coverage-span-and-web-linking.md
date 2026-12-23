---
id: LS-015-polyglot-value-flow-coverage-span-and-web-linking
title: "Polyglot value-flow, coverage span storage seam, lexical type-only scoping, and web declarative linking"
spec: contract
status: planned
depends_on:
  - LS-013-cross-repo-indexer-accuracy-and-lint-guards
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/config/constants.rs
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/semantic/
  - crates/acdd-index/src/typed_facts/
  - tests/commitment_integrity/disk_index.rs
  - tests/core/
  - tests/incremental/
  - tests/languages/python/frameworks/import_provenance.rs
  - tests/linker/
  - tests/mcp/tool_evolution/mcp_boundaries/sql_and_analyze/surface_and_state.rs
  - tests/receivers/
  - docs/architecture/
  - docs/milestones/LS-015-polyglot-value-flow-coverage-span-and-web-linking.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-EXTERNAL-PROVENANCE-FAIL-CLOSED: External type provenance propagates deterministically through CommonJS `require(...)`, constructors, `await`/method chains, external-receiver callbacks, unwrapped qualifier fields (`ClassVar`/`Final`/`Readonly`), and open-MRO external bases without fabricating workspace links.'
  - 'INV-TYPE-SLOT-CONFINED: Type-reference walkers stay confined to type slots while preserving value-expression callable walks inside metadata (`Annotated[T, Depends(fn)]`, `typer.Option(callback=...)`), rule prose never enters `coverage_expressions`, and same-span `(path_id, line, span, expression_id)` dedup is backed by a persisted `span` column in `resolution_coverage`.'
  - 'INV-LEXICAL-TYPE-ONLY-SCOPED: Runtime `else:` branches and inner local imports shadow outer `type_only_import` bindings, `TYPE_CHECKING`/local imports stay excluded from `cycles.scc`, deferred annotations validate cleanly, and `lazy_exports` wire into package export tables.'
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Rooted document pointers, CSS bundle-aggregator sibling propagation, relative template loaders, and JS object-literal `this.<prop>` operate through shared declarative linker capabilities.'
acceptance_criteria:
  - 'AC-1: `resolution_coverage` persists an occurrence `span` column across schema, writer, and reader so same-span dedup never hides distinct unresolved expressions on the same line.'
  - 'AC-2: `TypeOrigin::External` propagates across CommonJS `require(...)`/`module.exports`, constructors, `await`/method chains, and external-receiver callbacks; generic field qualifiers (`ClassVar[T]`, `Final[T]`, `Readonly<T>`, including `objects: ClassVar` under `TYPE_CHECKING`) unwrap preserving provenance; and open-MRO external bases classify unoverridden members as `external`.'
  - 'AC-3: Module-level `const`/object-literal value-namespace nodes own member callables; `kind="type"` aliases persist structured `aliased_type` `TypeExpr` (including PEP 604 unions); `TypeGuard`/`TypeIs`/`x is T` narrow receivers; generic `Type[T](...)` constructors, wrapper passthrough, callable aliases/re-exports, and convergent ternary initializers resolve.'
  - 'AC-4: Higher-order callable value arguments emit `possible_calls` edges (including `ParamSpec`/fn-type params and `super().__init__`); type walkers skip metadata type-slot noise while keeping value walks for callables inside `Annotated[...]` (`Depends(fn)`, `typer.Option(callback=...)`); rule prose stays out of `coverage_expressions`; and resolved `(path_id, line, span, expression_id)` suppresses duplicate phantom `unresolved` rows.'
  - 'AC-5: Runtime `else:` and inner imports shadow `type_only_import`; `TYPE_CHECKING`/local imports are excluded from `cycles.scc`; PEP 563 and TypeScript `import type` positions validate cleanly; PEP 562 `lazy_exports` wire into package exports; rooted document pointers (`#/$defs/*`, `#/components/*`), cross-stylesheet CSS `:root`/`@import` `var(--*)`, relative template loaders, dynamic HTMX URLs, JS object-literal `this.<prop>`, IIFEs, and non-module JS globals/inline `onclick`/`@click` link cleanly.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# LS-015: Polyglot value-flow, coverage span seam, and web declarative linking

Extracted from former `LS-013` (`AC-4..AC-8`) during the 3-auditor synthesis (`neon-high-master-architecture-plan.md`), adding the required `resolution_coverage.span` storage prerequisite (`F13`) before same-span deduplication (`AC-4`).

## Tasks in this milestone

### task: occurrence-identity-and-coverage-span-seam

```yaml
task_ref: occurrence-identity-and-coverage-span-seam
target: "Persist an occurrence `span` column in `resolution_coverage` (schema, writer, reader) so downstream same-span deduplication never hides distinct unresolved expressions on the same line"
contract_revision: 3
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/config/constants.rs
  - crates/acdd-index/src/db/schema.rs
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/commitments/
  - crates/acdd-index/src/db/facade/overlay.rs
  - crates/acdd-index/src/db/lint/eval.rs
  - crates/acdd-index/src/db/lint/edit_pulse/rules.rs
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/linker/model/compact.rs
  - crates/acdd-index/src/linker/resolution/
  - crates/acdd-index/src/linker/framework/framework_relations.rs
  - crates/acdd-index/src/linker/facts/projections.rs
  - crates/acdd-index/src/linker/facts/semantic.rs
  - crates/acdd-index/src/linker/html/relations.rs
  - crates/acdd-index/src/linker/rust/resolution.rs
  - crates/acdd-index/src/linker/rust/trait_object_calls.rs
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/semantic/
  - crates/acdd-index/src/typed_facts/
  - tests/commitment_integrity/disk_index.rs
  - tests/core/
  - tests/incremental/resolution_identity.rs
  - tests/languages/python/frameworks/import_provenance.rs
  - tests/mcp/tool_evolution/mcp_boundaries/sql_and_analyze/surface_and_state.rs
invariants:
  - 'INV-TYPE-SLOT-CONFINED: Deduplication keys strictly on `(path_id, line, span, expression_id)` backed by persisted occurrence identity.'
acceptance_criteria:
  - 'AC-1: `resolution_coverage` stores `span` across cold and delta builds, with schema bump and tests verifying two distinct expressions on the same line keep separate rows.'
status: planned
subtasks:
  - subtask_ref: persist-resolution-coverage-span
    title: "Add span column to resolution_coverage schema, writer, and reader with schema version bump"
  - subtask_ref: same-line-occurrence-identity-tests
    title: "Add contract tests proving distinct same-line expressions remain distinguishable across cold and delta builds"
```

### task: external-provenance-qualifiers-and-open-mro

```yaml
task_ref: external-provenance-qualifiers-and-open-mro
target: "Propagate `TypeOrigin::External` across CommonJS `require(...)`/constructors/`await`/method chains/callbacks, unwrap `LanguageProfile` generic field qualifiers (`ClassVar[T]`/`Final[T]`/`Readonly<T>`, including `objects: ClassVar` under `TYPE_CHECKING`), and apply open-MRO external base classification"
contract_revision: 2
depends_on:
  - occurrence-identity-and-coverage-span-seam
tags:
  - default
scope:
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/types/type_syntax.rs
  - crates/acdd-index/src/languages/programming/python/mod.rs
  - crates/acdd-index/src/languages/programming/python/value_flow/
  - crates/acdd-index/src/languages/programming/typescript/commonjs.rs
  - crates/acdd-index/src/languages/programming/typescript/mod.rs
  - crates/acdd-index/src/linker/value_flow/
  - crates/acdd-index/src/linker/resolution/context.rs
  - crates/acdd-index/src/linker/resolution/value_flow_phase/
  - crates/acdd-index/src/linker/rust/cli_dispatch.rs
  - crates/acdd-index/src/linker/semantic_context/
  - crates/acdd-index/src/linker/python/
  - crates/acdd-index/src/linker/typescript/members.rs
  - crates/acdd-index/src/linker/typescript/profile_linker.rs
  - tests/linker/receivers/inherited.rs
  - tests/receivers/
invariants:
  - 'INV-EXTERNAL-PROVENANCE-FAIL-CLOSED: External provenance propagation, qualifier unwrapping, and open-MRO fallback reserve `no_verified_method` strictly for closed workspace hierarchies.'
acceptance_criteria:
  - 'AC-2: External bindings, CommonJS `require`/`module.exports`, constructors, `await`/method chains, and external-receiver callbacks classify as `external_unindexed`; `ClassVar`/`Final`/`Readonly` unwrap preserving provenance (including `TYPE_CHECKING` class body `objects: ClassVar`); and open-MRO external-base members classify as `external`.'
status: planned
subtasks:
  - subtask_ref: external-provenance-and-commonjs-flow
    title: "Propagate TypeOrigin::External through constructors, await/method chains, callbacks, and CommonJS require/module.exports"
  - subtask_ref: qualifier-unwrapping-and-open-mro
    title: "Unwrap ClassVar/Final/Readonly qualifiers (including TYPE_CHECKING class bodies) and classify open-MRO external-base members as external"
```

### task: value-namespaces-type-aliases-and-narrowing

```yaml
task_ref: value-namespaces-type-aliases-and-narrowing
target: "Extract module-level `const`/object-literal value-namespace nodes owning member callables, persist structured `aliased_type` `TypeExpr` (including PEP 604 unions), propagate `TypeGuard`/`x is T` narrowing, resolve generic `Type[T](...)` constructors, wrapper passthrough, callable aliases/re-exports, and convergent ternary initializers"
contract_revision: 4
depends_on:
  - external-provenance-qualifiers-and-open-mro
tags:
  - default
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/semantic/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/languages/types/type_syntax.rs
  - crates/acdd-index/src/languages/programming/python/value_flow/mod.rs
  - crates/acdd-index/src/languages/programming/python/value_flow/branches.rs
  - crates/acdd-index/src/languages/programming/python/value_flow/expr.rs
  - crates/acdd-index/src/languages/programming/typescript/dom/
  - crates/acdd-index/src/languages/programming/typescript/grammar.rs
  - crates/acdd-index/src/languages/programming/typescript/metadata.rs
  - crates/acdd-index/src/languages/programming/typescript/mod.rs
  - crates/acdd-index/src/languages/programming/typescript/projections/
  - crates/acdd-index/src/languages/programming/typescript/value_flow/
  - crates/acdd-index/src/languages/programming/typescript/visibility.rs
  - crates/acdd-index/src/linker/typescript/imports.rs
  - crates/acdd-index/src/linker/typescript/package_exports.rs
  - crates/acdd-index/src/linker/typescript/required_facts.rs
  - crates/acdd-index/src/linker/typescript/resolution.rs
  - crates/acdd-index/src/linker/typescript/semantic_context.rs
  - crates/acdd-index/src/linker/value_flow/
  - crates/acdd-index/src/linker/resolution/value_flow_phase/
  - crates/acdd-index/src/linker/python/
  - tests/receivers/
  - tests/linker/callback_contracts.rs
  - tests/linker/early_interning_and_compact_facts.rs
  - tests/linker/method_semantics/
  - tests/linker/method_semantics.rs
  - tests/linker/optimizations.rs
  - tests/linker/overload_disambiguation.rs
  - tests/linker/public_output.rs
  - tests/linker/receivers/persistence.rs
  - tests/linker/receivers/typed.rs
  - tests/linker/value_flow.rs
invariants:
  - 'INV-NO-HEURISTIC-FALSE-LINKS: Namespace bindings, alias unwrapping, narrowing, generic constructors, and ternaries resolve only when statically proven.'
acceptance_criteria:
  - 'AC-3: Exported `const`/object-literal value namespaces own member callables; `kind="type"` aliases persist `aliased_type` `TypeExpr` (including PEP 604 unions); `TypeGuard`/`TypeIs`/`x is T` narrow receivers; generic `Type[T](...)` constructors, wrapper passthrough, callable aliases/re-exports, and convergent ternaries resolve.'
status: planned
subtasks:
  - subtask_ref: value-namespace-nodes-and-aliased-types
    title: "Extract module-level const/object-literal value-namespace nodes and persist structured aliased_type TypeExpr"
  - subtask_ref: type-guard-narrowing-generics-and-ternaries
    title: "Propagate TypeGuard/x-is-T narrowing, generic constructors, wrapper passthrough, callable aliases/re-exports, and convergent ternaries"
```

### task: higher-order-callable-args-and-type-slot-confinement

```yaml
task_ref: higher-order-callable-args-and-type-slot-confinement
target: "Emit `possible_calls` for non-invoked callable value arguments (including `ParamSpec`/fn-type params and `super().__init__`), confine type walkers to type slots while keeping value walks for callables inside `Annotated[...]` (`Depends(fn)`, `typer.Option(callback=...)`), block rule prose from `coverage_expressions`, and deduplicate resolved `(path_id, line, span, expression_id)` rows"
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
  - tests/linker/callback_contracts.rs
  - tests/linker/early_interning_and_compact_facts.rs
  - tests/linker/method_semantics/
  - tests/linker/method_semantics.rs
  - tests/linker/optimizations.rs
  - tests/linker/overload_disambiguation.rs
  - tests/linker/public_output.rs
  - tests/linker/receivers/persistence.rs
  - tests/linker/receivers/typed.rs
  - tests/linker/value_flow.rs
  - tests/languages/profiles/baseline.rs
invariants:
  - 'INV-TYPE-SLOT-CONFINED: Value-expression metadata arguments never emit phantom type-reference diagnostics while preserving callable value edges, rule prose never enters `coverage_expressions`, and resolved spans suppress duplicate phantom `unresolved` rows.'
acceptance_criteria:
  - 'AC-4: Non-invoked `fn`/`mod.fn` value args (`asyncio.to_thread`, `CommandHandler`, `lifespan=fn`, `arr.map`, `spawn_blocking`, `ParamSpec`, `super().__init__`) emit `possible_calls`; type walkers skip metadata type-slot noise while preserving `Depends(fn)`/`typer.Option(callback=...)` value edges; rule prose never leaks into `coverage_expressions`; and same-span `(path_id, line, span, expression_id)` dedup works cleanly.'
status: planned
subtasks:
  - subtask_ref: higher-order-callable-value-args
    title: "Extract bare/qualified callable value args (including ParamSpec and super().__init__) as possible_calls edges"
  - subtask_ref: type-slot-confinement-and-span-dedup
    title: "Confine type walkers while keeping Annotated callable value edges, block rule prose, and deduplicate by persisted span"
```

### task: type-only-scoping-css-templates-and-js-scripts

```yaml
task_ref: type-only-scoping-css-templates-and-js-scripts
target: "Shadow `type_only_import` in runtime `else:`/inner scopes, exclude `TYPE_CHECKING`/local imports from `cycles.scc`, validate PEP 563/TS `import type` positions, wire PEP 562 `lazy_exports`, resolve rooted document pointers (`#/$defs/*`, `#/components/*`), cross-stylesheet CSS `:root`/`@import` `var(--*)`, relative template loaders, dynamic HTMX URLs, JS object-literal `this.<prop>`, IIFEs, and non-module JS globals/inline event handlers"
contract_revision: 2
depends_on:
  - higher-order-callable-args-and-type-slot-confinement
tags:
  - default
scope:
  - crates/acdd-index/src/languages/markup/
  - crates/acdd-index/src/languages/programming/python/lazy_exports.rs
  - crates/acdd-index/src/languages/programming/python/template_loaders.rs
  - crates/acdd-index/src/languages/programming/python/value_flow/type_imports.rs
  - crates/acdd-index/src/languages/programming/typescript/commonjs.rs
  - crates/acdd-index/src/languages/programming/typescript/deferred.rs
  - crates/acdd-index/src/languages/programming/typescript/imports.rs
  - crates/acdd-index/src/languages/programming/typescript/mutations.rs
  - crates/acdd-index/src/languages/programming/typescript/prototypes.rs
  - crates/acdd-index/src/languages/programming/typescript/runner_detection.rs
  - crates/acdd-index/src/languages/programming/typescript/scope_facts.rs
  - crates/acdd-index/src/languages/programming/typescript/types.rs
  - crates/acdd-index/src/linker/html/expression_registry.rs
  - crates/acdd-index/src/linker/html/mod.rs
  - crates/acdd-index/src/linker/html/reference_phase.rs
  - crates/acdd-index/src/linker/html/reference_state.rs
  - crates/acdd-index/src/linker/html/render_context.rs
  - crates/acdd-index/src/linker/html/scripts.rs
  - crates/acdd-index/src/linker/html/template_roots.rs
  - crates/acdd-index/src/linker/html/templates.rs
  - crates/acdd-index/src/linker/javascript/
  - crates/acdd-index/src/linker/python/
  - crates/acdd-index/src/linker/typescript/
  - crates/acdd-index/src/linker/resolution/context.rs
  - crates/acdd-index/src/linker/resolution/imports.rs
  - crates/acdd-index/src/db/traversal/cycles.rs
  - crates/acdd-index/src/pipeline/delta_frontiers/
  - crates/acdd-index/src/languages/programming/typescript/grammar.rs
  - tests/linker/
  - tests/receivers/
invariants:
  - 'INV-LEXICAL-TYPE-ONLY-SCOPED: Inner runtime imports and `else:` branches clear outer `type_only` status, `TYPE_CHECKING`/local imports never create false `cycles.scc`, and declarative web linking uses shared linker capabilities.'
acceptance_criteria:
  - 'AC-5: Runtime `else:`/inner imports shadow `type_only_import`; `TYPE_CHECKING`/local imports stay out of `cycles.scc`; PEP 563 and TypeScript `import type` validate cleanly; PEP 562 `lazy_exports` wire into package exports; rooted document pointers, cross-stylesheet CSS `:root`/`@import` `var(--*)`, relative template loaders, dynamic HTMX URLs (`dynamic_callee`), JS object-literal `this.<prop>`, IIFEs, and non-module JS globals/inline `onclick`/`@click` all resolve.'
status: planned
subtasks:
  - subtask_ref: lexical-type-only-cycles-and-lazy-exports
    title: "Support lexical type_only_import shadowing, exclude TYPE_CHECKING/local imports from cycles.scc, validate deferred annotations, and wire lazy_exports"
  - subtask_ref: web-pointers-css-templates-and-js-scripts
    title: "Resolve rooted pointers, CSS :root/@import vars, relative template loaders, dynamic HTMX URLs, JS object-literal this.<prop>, IIFEs, and inline script handlers"
```
