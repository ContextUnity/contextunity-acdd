# `acdd-index` — Crate Router

Read [root instructions](../../AGENTS.md), [source router](../../src/AGENTS.md), [indexing architecture](../../docs/architecture/indexing.md), [performance](../../docs/architecture/performance.md), [cross-platform](../../docs/architecture/cross-platform.md), [ADR 0007](../../docs/adr/0007-sqlite-code-map-concurrency-and-staged-publication.md), and [ADR 0008](../../docs/adr/0008-merkle-commitments-and-compressed-fact-storage.md) before editing. Read [language extractors](src/languages/AGENTS.md) before modifying `src/languages/`.

## Local Rules & Ownership

### Dependencies and module ownership

- Depend only on `acdd-core` and `acdd-lint`:
  - `acdd-lint` supplies lint contracts and configuration (`INV-LINT-CONTRACT-CRATE`).
  - `acdd_core::spec::frontmatter` supplies frontmatter extraction via `ARCH-INDEX-SPEC-ENTRY`.
  - Never depend on `acdd-state` or `src/`.
- Reuse `acdd_core::{config, errors, file_roles, format, fs, git, markdown, path_policy, platform::{lock, sys, telemetry}}` (`INV-SINGLE-OWNER`, `INV-GIT-SINGLE-OWNER`).
- This crate owns these modules:
  - `ast/`, `languages/`, `linker/`, `scanner/`, `pipeline/` (`CodeMapStore`), `reader/` (`acdd_read_tool`), `docs/mod.rs` (link checking lives in `acdd_core::markdown`; `acdd_core::fs::walk` owns pure file walks), `models/`, `semantic/`, `typed_facts/`, `interner.rs`, and `commitments.rs`.
  - `db/{facade/{codemap_handle,codemap,read_facade,pipeline_facade},ast_search,reader,symbols,traversal/cycles,lint/{catalog,hygiene,design_depth},cache,commitments,paging,schema,source,writer,analyze}` (`CodeMapReader`, `LockedCodeMapSession`, `IndexError`).
- Confine all `rusqlite` usage strictly inside `db/` (`ARCH-INDEX-SQLITE-CONFINED`).

### File roles (`INV-FILE-ROLE-SINGLE-OWNER`)

- Ingest stamps `FileEntry.role` from the configured `FileRoleClassifier` and persists `files.file_role`.
- `nodes.is_test` is syntax evidence OR the file role. Extraction never decides it from the path.
- Indexed consumers read `files.file_role`/`nodes.is_test` (`LintIndexData::file_role`, `FileRoles::load`).
- Use `classify_path` only for live paths without a `files` row (`ast::extract_typed`, live-edit pulse, filesystem walks); enforced by `ARCH-FILE-ROLE-CLASSIFY-PATH-CONFINED`.
- Confine `rayon` to top-level parallel owners in `crates/acdd-index/src` (`PERF-RAYON-CONFINED`, never inside `ast/` or `languages/`), manual `TreeCursor` descent to `ast/walk.rs` and existing bounded helpers (`PERF-AST-NO-MANUAL-CURSOR-DESCENT`), and avoid `parent()` fact lookups in `ast/` and `languages/` (`PERF-AST-NO-ANCESTOR-FACT-LOOKUP`).

### Language-free shared code (`INV-SHARED-CODE-LANGUAGE-FREE`)

- Path syntax:
  - `LanguageProfile::type_syntax()` also declares separator, relative roots (`RelativeRoot`), module-root files, and package-root files.
  - The only reference-expression splitters are the segmenter methods on `TypeSyntax` and `languages::types::{syntax_for_language, syntax_for_file, dotted_any, last_any, head_any, split_last_any}`.
  - The host reads root files through `languages::{module_root_files, sibling_module_extensions}`.
  - Manifest package scoping goes through `DependencyRegistry::package_for_file`.
- Profile grammar tables:
  - Shared `ast/` extraction and `ast/search/` read node kinds only through `CompiledSyntaxGrammar` flags/rules.
  - Each profile's `SyntaxGrammarSpec`, `MetricsGrammarSpec`, and `BindingGrammarSpec` compile into these flags/rules. Grammar compilation validates anonymous `logical_ops` and verifies that `callable_scopes` is a subset of `scopes`.
  - Never add grammar node-kind literals or substring heuristics to shared `ast/` code.
- Type references:
  - Profiles declare `LanguageProfile::type_syntax()`. The shared `languages/support` parser normalises parameter, receiver, impl-trait, and alias-target annotations into `TypeExpr::Path` facts at extraction.
  - The facts are `TypeAnnotation {text, expr}` under `param_types`, `receiver_type`, `impl_trait`, `alias_target`.
  - Consumers read `expr`. Do not add a consumer-side type text cleaner.

### Layer 2 facade & shared value-flow owners

- `languages::LanguageProfile` (with `ProfileFlags` and capability hooks).
- Crate-private `languages::profile::profile_owners`: single id-to-owner table for `ProfileLinker::linker()`, `mutation_shape`, `ImportStateSlot`, embedded extractors, and optional single-pass `VisitHook`.
- `languages::LanguageFileState`.
- `languages::support::value_flow_core::{ScopeFrameFlags, ScopeState, ValueFlowCollectorCore, GenericScopeAnalysis}`.
- `languages::dependency_registry::parser::{ManifestParser, MANIFEST_PARSERS}`.
- `languages::manifests::semantic::{ActivationCondition, FileActivationSignals}` (`ACDD-LOCAL-FACTS\0\x07`).

Shared `ast/`, `pipeline/`, `db/`, `semantic/`, `typed_facts/`, `models/details.rs`, and non-language `linker/` modules contain:

- Zero hardcoded language-id literals (`ARCH-NO-HARDCODED-LANG-IN-GENERIC`).
- Zero direct feature-gated profile calls.

`mutates` edges cover any-receiver field writes, `&mut` borrows, and mutating calls. They come only from these sources:

- `ast::relations::{MutationShape, mutation}`.
- The language-neutral place resolver `ast::places` (no language syntax literals).
- Each profile's `mutations.rs` place, binder and method vocabulary.
- The value-flow receiver resolver.

Lints such as `field_leak` consume edges and never re-scan source.

### Record ownership and call layers

- Records change only through their owner (`INV-FIELDS-CHANGED-BY-OWNER`). No sibling module assigns, pushes into, or `&mut`-borrows their fields.
  - `Facts` exposes `push_node`/`push_deferred_node`/`push_edge`/`push_reference`/`retain_*`/`append_remapped`/`rows_mut`. Its slice-only element access keeps deferred node indexes valid.
  - `Node`, `Reference`, `DocSection`, `FileEntry`, `ParsedManifest`, `ImportContext`, `FileResolver`, `ValueFlowFacts`/`FrameworkScopeFacts` and the other records also expose owning methods.
- Callables are not pass-through layers (`INV-NO-PASS-THROUGH-LAYERS`). Inline them, or deepen them until they hide a decision. The `pass_through` rule exempts:
  - Trait-implementation members and trait/interface default hooks.
  - Declared entrypoints (`entrypoint` category, e.g. `#[tool]` handlers).
  - Cross-package boundary facades and adapters.
  - Facades that fix an argument of their delegate. A fixed argument is a `call_sites` argument that is not an identifier the wrapper's parameters bind (`param_bindings`). Forwarding into a delegate default fixes nothing.
- Recurring parameter clusters travel through the context type that owns their state (`INV-PARAMETER-CONTEXTS-ALONG-SEAMS`):
  - `linker::LinkerIndex` (lookup indexes embedded in `ResolutionInput` and `semantic_context::Context`).
  - `ReadEnv`/`SearchSink` in the reader.
  - `ImportContext`, `FileRelationContext`, and `SetupFactOutputs`.
- Do not add production `#[allow(clippy::too_many_arguments)]`. Delete dead parameters or extend the owning context.

### Rust `macro_rules!` projection

These rules apply to `languages/programming/rust/macros/{mod,derives,templates}.rs`:

- Extraction persists templates on macro nodes and unresolved module-level invocations on their module.
- `macros::project_cross_module_macros` is the only cross-module resolver.
- It runs pre-link beside `compose_route_includes` in cold and delta pipelines.
- It fails closed on ambiguity.
- It never runs in the extractor (`ARCH-L2-EXTRACTOR-NO-LINKER-RESOLUTION`).

### Performance and submission

- Preserve these properties:
  - `INV-PERF-DETERMINISTIC-MERKLE-SEALING`.
  - Zero `N+1` SQLite/disk/Git loops.
  - `verified_source` disk reads (ban raw `std::fs::read_to_string`).
  - `SQLITE_OPEN_NOFOLLOW` + `confined_database_open_path`.
  - `PayloadStore`/`TempTableGuard` and `acdd_core::format::sha256_serde_json`.
  - Non-fallback fast-path seam proofs and `--release` hot-path timing checks.
- Before submission, run `code_map_query(operation="duplicates", path="crates/acdd-index")`, `code_map_query(operation="dead_tails", path="crates/acdd-index")`, and `acdd lint` (plus `acdd lint eval` when editing `.acdd/lint/rules.yaml`).
- Run `rustfmt --edition 2021` on changed `.rs` and `include!` files, verify `--no-default-features` and `--all-features` when touching feature-gated code, and verify `--release` cold-build timing, row counts, and Merkle parity on hot-path edits.
- Keep extraction single-pass without speculative secondary tree walks (`INV-PERF-SINGLE-PASS-AST-EXTRACTION`).
- Escalate new subsystems or `~80-100`+ net LOC defect fixes via `acdd_blackboard`.

## Verification

```bash
cargo clippy -p acdd-index --all-targets --all-features -- -D warnings
cargo test -p acdd-index --lib
```
