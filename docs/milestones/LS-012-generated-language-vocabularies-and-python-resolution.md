---
id: LS-012-generated-language-vocabularies-and-python-resolution
title: "Generated language vocabularies, deep Python value-flow resolution, and workspace import roots"
spec: contract
status: planned
depends_on:
  - LS-006-language-facts-layer-and-tier2-parity
guidance:
  hitl: pro
owners:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/build.rs
  - crates/acdd-index/build_vocabularies.rs
  - crates/acdd-index/vocabularies/
  - scripts/
  - tests/receivers/
  - tests/languages/
  - tests/linker/
  - tests/framework_manifests/
  - docs/architecture/
  - docs/reference/
  - docs/milestones/LS-012-generated-language-vocabularies-and-python-resolution.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-GENERATED-LANGUAGE-VOCAB-SSOT: Builtin symbols, standard-library modules, builtin type members, and stdlib class-hierarchy members are generated from authoritative upstream language declarations (e.g. `typeshed`, TypeScript `lib.*.d.ts`, Go `api/go*.txt`, Rust std) into one deterministic compile-time table per language—never duplicated across separate hand-maintained match arms and TOML manifests.'
  - 'INV-WORKSPACE-IMPORT-ROOTS-ACCURATE: Python workspace import resolution honors configured and tool-declared import roots (`pyproject.toml`, `pyrightconfig.json`, `pytest` `pythonpath`, `acdd.yaml`) so internal test-support modules never fall into `external_unindexed` or `missing_indexed_import`.'
  - 'INV-NO-HEURISTIC-FALSE-LINKS: Value-flow improvements (`self.a.b`, `a().b()`, bound-method variables, `**kwargs`/`*args`, `cls`/`super()`, type aliases) resolve only when statically proven by local/imported bindings and fail closed otherwise.'
acceptance_criteria:
  - 'AC-1: A reproducible codegen script and checked-in generated vocabularies replace hand-maintained builtin/stdlib lists across Python, TypeScript/JS, and Tier-1/2 languages as one SSOT feeding `is_builtin`, `builtin_member`, `is_stdlib_module`, and stdlib external-base inheritance.'
  - 'AC-2: Python value-flow resolves chained instance field reads/calls (`self.a.b`), return-type call chains (`a().b()`), module-level bound-method variables (`get_core_config = _registry.get`), module-level type aliases (`Alias = mod.Type`), `**kwargs: dict` / `*args: tuple`, `@classmethod` `cls(...)`, and `super().method()` without introducing false links.'
  - 'AC-3: Workspace import-root discovery reads `pytest` `pythonpath`, `pyrightconfig.json` `extraPaths`, and `pyproject.toml` source/test roots so internal test-support imports resolve to workspace nodes instead of `external`, and re-exports of external symbols classify as `external_unindexed` rather than `alias_target_missing`.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# LS-012: Generated language vocabularies, deep Python value-flow resolution, and workspace import roots

Auditing resolution coverage on real multi-package Python repositories (`contextunity`: 87.4% health, 12,227 unresolved, 78,863 external) revealed systemic gaps that go beyond localized hotfixes:
1. Hand-maintained builtin and stdlib `match` tables (`python/builtins.rs` 669 LOC, `typescript/builtins.rs` 336 LOC, etc.) drift behind new language versions and desynchronize from class-hierarchy manifests.
2. Deep Python value-flow patterns account for thousands of remaining `unresolved` references: chained attribute lookups (`self.a.b`), chained calls (`a().b()`), module-level bound-method variables (`get_core_config = _registry.get`), module-level type aliases (`ContextUnit = contextunit_pb2.ContextUnit`), implicit `**kwargs: dict` / `*args: tuple`, and `@classmethod` `cls(...)`.
3. ~300+ internal test-support imports (`models.provider_test_support`, `unit.*`, `split_parity.*`, `support.*`) are misclassified as `external_unindexed` / `missing_indexed_import` because `pytest` `pythonpath` and `pyrightconfig.json` `extraPaths` are not admitted as Python import roots, while workspace re-exports of external symbols report `alias_target_missing`.

This milestone opens **`v0.9.4`** to deliver a principled, cross-language resolution foundation before `v0.10.0` (Local Web UI & Architecture Map Canvas). Optional `.venv`/`.pyi` and `node_modules`/`.d.ts` third-party stub extraction may follow as `LS-013`.

## Tasks in this milestone

### task: generated-language-vocabularies-ssot

```yaml
task_ref: generated-language-vocabularies-ssot
target: "Replace hand-maintained builtin, stdlib, and stdlib-member match tables with a reproducible generated language vocabulary SSOT sourced from official language declarations (typeshed, lib.*.d.ts, Go api, Rust std)"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - scripts/
  - crates/acdd-index/build.rs
  - crates/acdd-index/build_vocabularies.rs
  - crates/acdd-index/vocabularies/
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/programming/python/builtins.rs
  - crates/acdd-index/src/languages/programming/python/mod.rs
  - crates/acdd-index/src/languages/programming/typescript/builtins.rs
  - crates/acdd-index/src/languages/programming/typescript/mod.rs
  - crates/acdd-index/src/languages/programming/typescript/dom/
  - crates/acdd-index/src/languages/programming/bash.rs
  - crates/acdd-index/src/languages/programming/go.rs
  - crates/acdd-index/src/languages/programming/rust/mod.rs
  - crates/acdd-index/src/languages/markup/html/
  - crates/acdd-index/src/linker/html/templates.rs
  - crates/acdd-index/src/linker/python/semantic_context.rs
  - crates/acdd-index/src/linker/python/base_resolution.rs
  - tests/languages/
  - docs/architecture/indexing.md
invariants:
  - 'INV-GENERATED-LANGUAGE-VOCAB-SSOT: Builtin/stdlib tables are generated from pinned upstream language declarations with zero runtime interpreter/SDK dependencies.'
acceptance_criteria:
  - 'AC-1: Generated tables cover Python 3.8–3.14 (`typeshed`), TS/JS/Node/DOM (`lib.*.d.ts`), Go/Rust std, POSIX/Bash CLI builtins, and standard template-engine filters (Django/Jinja) as one SSOT with parity tests confirming zero regressions and complete builtin coverage.'
status: planned
subtasks:
  - subtask_ref: vocab-generator-pipeline
    title: "Implement deterministic vocabulary generator from pinned typeshed/lib.d.ts/Go api declarations"
  - subtask_ref: wire-generated-vocab-profiles
    title: "Wire generated vocabularies into LanguageProfile builtin/stdlib/member lookups"
```

### task: python-chained-value-flow-and-bound-methods

```yaml
task_ref: python-chained-value-flow-and-bound-methods
target: "Resolve Python chained self.a.b field lookups, a().b() return-type chains, module-level bound-method variables, type aliases, **kwargs/*args, cls(), and super().method()"
contract_revision: 1
depends_on:
  - generated-language-vocabularies-ssot
tags:
  - default
scope:
  - crates/acdd-index/src/languages/programming/python/value_flow/
  - crates/acdd-index/src/linker/python/value_flow.rs
  - crates/acdd-index/src/linker/python/receivers.rs
  - crates/acdd-index/src/linker/python/resolution.rs
  - crates/acdd-index/src/linker/python/semantic_context.rs
  - crates/acdd-index/src/linker/python/profile_linker.rs
  - crates/acdd-index/src/linker/resolution/value_flow_phase/
  - crates/acdd-index/src/linker/value_flow/
  - tests/receivers/python/
  - tests/linker/
invariants:
  - 'INV-NO-HEURISTIC-FALSE-LINKS: Every resolved chain or bound-method edge is statically proven from typed declarations, constructors, or single-provider assignments.'
acceptance_criteria:
  - 'AC-2: Contract matrices prove static resolution and fail-closed rejection for `self.a.b`, `a().b()`, `fn = obj.method`, `Alias = mod.Type`, `**kwargs` (`dict`), `*args` (`tuple`), `cls()`, and `super().method()`.'
status: planned
subtasks:
  - subtask_ref: chained-fields-and-call-returns
    title: "Propagate typed field chains (self.a.b) and chained call return types (a().b()) in Python value flow"
  - subtask_ref: bound-methods-aliases-and-implicit-params
    title: "Resolve module-level bound-method variables, imported type aliases, **kwargs/*args, cls(), and super()"
```

### task: workspace-import-roots-and-external-reexports

```yaml
task_ref: workspace-import-roots-and-external-reexports
target: "Discover Python import roots from pytest pythonpath and pyrightconfig.json extraPaths, and classify re-exported external symbols accurately"
contract_revision: 1
depends_on:
  - python-chained-value-flow-and-bound-methods
tags:
  - default
scope:
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/languages/mod.rs
  - crates/acdd-index/src/linker/python/package_exports.rs
  - crates/acdd-index/src/linker/python/profile_linker.rs
  - crates/acdd-index/src/linker/resolution/imports.rs
  - tests/framework_manifests/
  - tests/linker/
  - docs/reference/
invariants:
  - 'INV-WORKSPACE-IMPORT-ROOTS-ACCURATE: Internal modules reachable via configured pytest/pyright/pyproject import roots resolve to workspace nodes rather than external diagnostics.'
acceptance_criteria:
  - 'AC-3: Test-support imports resolved via `pyproject.toml` `[tool.pytest.ini_options].pythonpath` or `pyrightconfig.json` `extraPaths` link to workspace modules, and workspace re-exports of external packages report `external_unindexed` instead of `alias_target_missing`.'
status: planned
subtasks:
  - subtask_ref: python-tool-import-roots
    title: "Parse pytest pythonpath and pyrightconfig extraPaths in DependencyRegistry import-root discovery"
  - subtask_ref: external-reexport-classification
    title: "Classify workspace alias re-exports targeting external packages as external_unindexed"
```
