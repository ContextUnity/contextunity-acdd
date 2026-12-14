# `acdd-index` — Crate Router

Read [root instructions](../../AGENTS.md), [source router](../../src/AGENTS.md), [indexing architecture](../../docs/architecture/indexing.md), [performance](../../docs/architecture/performance.md), [cross-platform](../../docs/architecture/cross-platform.md), [ADR 0007](../../docs/adr/0007-sqlite-code-map-concurrency-and-staged-publication.md), and [ADR 0008](../../docs/adr/0008-merkle-commitments-and-compressed-fact-storage.md) before editing. Read [language extractors](src/languages/AGENTS.md) before modifying `src/languages/`.

## Local Rules & Ownership

- Depend only on `acdd-core` and `acdd-spec` (`acdd_spec::frontmatter` via `ARCH-INDEX-SPEC-ENTRY`, never `acdd-state` or `src/`); reuse `acdd_core::{config, errors, file_roles, format, fs, git, lint, path_policy, platform::{lock, sys, telemetry}}` (`INV-SINGLE-OWNER`, `INV-GIT-SINGLE-OWNER`).
- File roles (`INV-FILE-ROLE-SINGLE-OWNER`): ingest stamps `FileEntry.role` from the configured `FileRoleClassifier` and persists `files.file_role`; `nodes.is_test` is syntax evidence OR the file role (extraction never decides it from the path). Indexed consumers read `files.file_role`/`nodes.is_test` (`LintIndexData::file_role`, `load_file_roles`); `classify_path` is only for live paths without a `files` row (`ast::extract_typed`, live-edit pulse, filesystem walks).
- Owns `ast/`, `languages/`, `linker/`, `scanner/`, `pipeline/` (`CodeMapStore`), `reader/` (`acdd_read_tool`), `docs.rs`, `docs_check.rs`, `models/`, `semantic/`, `typed_facts/`, `interner.rs`, `commitments.rs`, and `db/{facade/{codemap_handle,codemap,read_facade,pipeline_facade},ast_search,reader,symbols,traversal/cycles,lint/{catalog,hygiene,design_depth},cache,commitments,paging,schema,source,writer,analyze}` (`CodeMapReader`, `LockedCodeMapSession`, `IndexError`). Confine all `rusqlite` usage strictly inside `db/` (`ARCH-INDEX-SQLITE-CONFINED`).
- Layer 2 facade & shared value-flow owners: `languages::LanguageProfile`, crate-private `languages::profile::ProfileLinker::linker()` & `languages::LanguageFileState`, `languages::support::value_flow_core::{ScopeFrameFlags, ScopeState, ValueFlowCollectorCore, GenericScopeAnalysis}`, `languages::dependency_registry::parser::{ManifestParser, MANIFEST_PARSERS}`, and `languages::manifests::semantic::{ActivationCondition, FileActivationSignals}` (`ACDD-LOCAL-FACTS\0\x07`). `mutates` edges (any-receiver field writes, `&mut` borrows, mutating calls) come only from `ast::relations::{MutationShape, mutation}` and the language-neutral place resolver `ast::places` (no language syntax literals) plus each profile's `mutations.rs` place, binder and method vocabulary and the value-flow receiver resolver; lints such as `field_leak` consume edges and never re-scan source.
- Rust `macro_rules!` projection (`languages/rust/macros/{mod,derives,templates}.rs`): extraction persists templates on macro nodes and unresolved module-level invocations on their module; `macros::project_cross_module_macros` is the only cross-module resolver, run pre-link beside `compose_route_includes` in cold and delta pipelines, fails closed on ambiguity, and never runs in the extractor (`ARCH-L2-EXTRACTOR-NO-LINKER-RESOLUTION`).
- Preserve `INV-PERF-DETERMINISTIC-MERKLE-SEALING`, zero `N+1` SQLite/disk/Git loops, `verified_source` disk reads (ban raw `std::fs::read_to_string`), `SQLITE_OPEN_NOFOLLOW` + `confined_database_open_path`, `PayloadStore`/`TempTableGuard`, `acdd_core::format::sha256_serde_json`, non-fallback fast-path seam proofs, and `--release` hot-path timing checks.
- Run `code_map_query(operation="duplicates", path="crates/acdd-index")` and `code_map_query(operation="dead_tails", path="crates/acdd-index")` before submission; escalate new subsystems or `~80-100`+ net LOC defect fixes via `acdd_blackboard`.

## Verification

```bash
cargo clippy -p acdd-index --all-targets --all-features -- -D warnings
cargo test -p acdd-index --lib
```
