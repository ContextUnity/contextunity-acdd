---
id: PF-014-single-pass-extraction-kernel-scale-indexing-and-invariant-guards
title: "Single-pass value-position extraction, universal compact catalog, kernel-scale streaming persistence, and lint cache hardening"
spec: contract
status: cancelled
cancellation_reason: "superseded by CODE-002"
depends_on:
  - PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db
  - LS-016-value-position-references-and-unified-liveness
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/fs/
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/programming/typescript/scope_facts.rs
  - crates/acdd-index/src/scanner/admission.rs
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/lint/mod.rs
  - crates/acdd-lint/src/settings/decl.rs
  - src/state_bridge/specs_digest.rs
  - .acdd/lint/rules.yaml
  - docs/architecture/performance.md
  - docs/architecture/modularity.md
  - tests/core/
  - tests/languages/
  - tests/framework_manifests/
  - tests/linker/
  - tests/commitment_integrity/
  - tests/query_context/
  - ROADMAP.md
  - docs/milestones/PF-014-single-pass-extraction-kernel-scale-indexing-and-invariant-guards.md
invariants:
  - 'INV-PERF-SINGLE-PASS-VALUE-POSITION: `ast/visitor/` tracks value-position slots on the single `TreeCursor` traversal stack without secondary `node.walk()` subtree cursors, filters proven non-callable local/parameter value identifiers before emitting `Reference` records, and `.acdd/lint/rules.yaml` enforces single-cursor visitor discipline.'
  - 'INV-PERF-UNIVERSAL-COMPACT-CATALOG: `SymbolCatalog` packs per-file plain and `ValuePosition` occurrences via language-neutral profile capability rules rather than `LanguageId::Python` checks, preserving Rust macro projection, HTML/Vue island coverage, and cold==delta Merkle parity.'
  - 'INV-PERF-KERNEL-SCALE-BOUNDED-STAGING: Unpublished candidate SQLite databases use bounded page caches and disk-safe journal/temp storage rather than unbounded in-memory rollback journals, chunked graph persistence avoids simultaneous full-workspace `CompactGraph` + `PreparedCoverage` + `PreparedGraph` duplication over budget, and published outputs remain `DELETE`-mode databases with bit-identical 17-domain Merkle roots.'
  - 'INV-LINT-CACHE-COMPLETE-ONLY: Degraded slice-expired `LintReport` runs are never persisted to the `.lint-report-*.json` sidecar cache as complete reusable reports, and `--features all-languages` builds pass full test and Linux-kernel indexing verification.'
acceptance_criteria:
  - 'AC-1: GIVEN TS/JS, Python, Rust, and C fixtures covering nested literals, block-tail branches, shadowed locals, `{ ...inner }` forwarding, inline callables, and local-variable call arguments, WHEN extracted and linked, THEN zero secondary subtree `Walker` traversals occur (`PERF-AST-VISITOR-NO-SUBTREE-WALK` enforced with `0` live findings), plain local-variable arguments/assignments emit zero `ValuePosition` `Reference` bloat, confined admission performs no duplicate per-file `canonicalize()`, `SkippedFile::same_observation` compares `mtime_ns` and `identity`, `specs_digest` precompiles skip globs outside file loops, and I/O errors include file path and pipeline phase.'
  - 'AC-2: GIVEN Rust, C/C++, TypeScript, Python, and HTML/Vue workspaces, WHEN `SymbolCatalog` packs occurrences and the linker resolves imports and calls, THEN plain and `ValuePosition` occurrences are Zstd-packed across all non-inline-script profiles, Rust cross-module macro stamps and HTML/Vue script-island coverage remain bit-identical, C/C++ `#include <linux/foo.h>` resolves to `include/linux/foo.h` (and `arch/*/include/`, `tools/include/`), wildcard `#include` avoids per-file symbol-table cloning and quadratic scans, and cold==delta `output_root` parity holds.'
  - 'AC-3: GIVEN both small in-budget builds and over-budget (`memory_budget_mb` / `test_hooks`) multi-part packed builds, WHEN `populate_owned` and `finalize_and_close` execute, THEN SQLite staging holds no unbounded in-memory rollback journal, over-budget packed `GraphPart` persistence keeps peak graph buffers bounded, spool/SQLite errors carry phase and offset/path context, `finalize_and_close` transitions cleanly to `journal_mode=DELETE` passing `verify_candidate_database`, and all 17 commitment domains match `commitment_integrity` bit-for-bit.'
  - 'AC-4: GIVEN slice-expired lint passes, role-filtered generated/doc sources, `--features all-languages` workspace tests, and `--release` cold builds on `contextunity-acdd` and `~/Projects/linux` (`75,287` files), WHEN verified, THEN degraded partial lint reports are never cached as complete sidecars, `all-languages` tests compile and pass cleanly, `contextunity-acdd` cold-build throughput recovers from the `LS-016`/`PF-012` regression, `~/Projects/linux` indexes cleanly without OOM or `EIO`, and `docs/architecture/{performance,modularity}.md` reflect the live contracts (`acdd docs check` and `acdd validate` pass).'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# PF-014: Single-pass value-position extraction, universal compact catalog, kernel-scale streaming persistence, and lint cache hardening

## Context and empirical root causes (2026-12-26)

> **Scope boundary**: ACDD orchestrator/engine bugs (`docs.invariants` 5-item cutoff, `acdd verify --test` 0-test pass & log overwrite, `SpanGuard` error attribution, `acdd show` overlay resilience) and immediate repository `.acdd/lint/` rules + `AGENTS.md` instruction hardening are delivered ahead of `PF-014` via dedicated hotfixes. `PF-014` owns **all indexer performance, kernel-scale memory/SQLite persistence, and linter cache/all-languages defects**.

Profiling `acdd 0.9.4` on `contextunity-acdd` (`8.97s` cold build vs `6.57s` in [PF-009](../PF-009-cold-build-architecture-and-perf-guards.md)) and on the full Linux kernel (`~/Projects/linux`, `65,558` C/C++ files = `1,436.7 MiB` + `9,729` non-C files = `67 MiB`, `75,287` indexed files total) together with deferred `PF-012` / `LS-016` findings exposed three coupled engineering problems:

1. **Cold-build regression (`6.57s -> 8.97s`, `+36.6%`), C/Rust reference bloat, and admission hot-loop waste**:
   - [LS-016](../LS-016-value-position-references-and-unified-liveness.md) added a 591-line recursive `Walker` in `crates/acdd-index/src/ast/visitor/value_position.rs` invoked on every `function_item`, `match_arm`, `let`/declarator, assignment, return, container, and `call_expression`, re-walking nested subtrees via `node.walk()` and emitting heap-allocated `Reference` (`ReceiverHint::ValuePosition`) records for every local variable and parameter before lexical filtering (`extract_cpu_ms` `20.36s -> 25.28s`, `link_ms` `2.59s -> 3.65s`, `persist_ms` `3.06s -> 4.14s`, `360,585` `shared_owners` rows).
   - `open_and_read_classified_source` calls `checked_child` (and `root.canonicalize()` + `target.canonicalize()`) twice per file (`~3.5M` VFS syscalls across `75,287` kernel files) and re-scans source bytes for `ContentShapeStats`; `SkippedFile::same_observation` omits `mtime_ns` and `identity` (missing same-size binary-to-text rewrites); and `gitignored_root_rels` in `src/state_bridge/specs_digest.rs` recompiles walk skip globs per file inside a filter loop.
2. **Linux kernel (`1.50 GiB`, `all-languages`) OOM / `-EIO` crash**:
   - `ByteBudget` drops `MemoryPermit` as soon as `consume_pipeline_results` pushes into `SymbolCatalog`, while `SymbolCatalog::insert_typed_inner` gates `Zstd` reference-occurrence packing on `node.language == LanguageId::Python` *and* retains all `receiver_hint.is_some()` (including tens of millions of `ValuePosition` references) uncompressed in RAM.
   - C `#include` emits `~1.5M` wildcard (`alias = "*"`) imports where `<linux/...>` headers fail to match `include/linux/...` modules and relative `"..."` headers eagerly clone target symbol tables and run quadratic import scans.
   - `merge_compact_graph_parts`, `PreparedCoverage` + `PreparedGraph`, and `PRAGMA journal_mode=MEMORY; temp_store=MEMORY;` hold multiple full-workspace graph copies plus multi-gigabyte SQLite rollback journals and temp sorters simultaneously in RAM (exhausting `30 GiB` RAM + `8 GiB` `zram0`, surfacing an unwrapped `Input/output error (os error 5)` followed by `SIGKILL 137` on auto-rebuild).
3. **Linter sidecar cache pollution on slice timeouts & `--features all-languages` test drift**:
   - When a per-rule lint slice expires under `PF-012` budget slicing, `crates/acdd-index/src/db/lint/mod.rs` can still write the degraded partial `LintReport` into `.lint-report-*.json`, serving incomplete findings on subsequent cached runs (`INV-LINT-CACHE-SUPERSET-SLICING`); `role_filtered_lint_skips_generated_and_doc_sources` lacks a positive `FileRole::Production` control assertion; `max_cognitive_complexity_ceiling` default prose drifted (`25` vs `30`); and `--features all-languages` has pre-existing test expectation drift in `tests/framework_manifests/popular.rs` and `tests/languages/call_site_facts.rs`.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0002](../../../adr/0002-workspace-confinement-and-path-policy.md) | Confined file opens reject symlinks (`O_NOFOLLOW`) and non-regular files at every path component without TOCTOU escape. |
| [ADR 0007](../../../adr/0007-sqlite-code-map-concurrency-and-staged-publication.md) | Stage-private candidate builds publish atomically only after integrity verification and `DELETE`-mode finalization. |
| [ADR 0008](../../../adr/0008-merkle-commitments-and-compressed-fact-storage.md) | Any staging pragma, catalog occurrence packing, or chunked graph persistence change must preserve bit-identical 17-domain `acdd-owner-sha256-v2` `output_root` commitments and `DELETE`-mode published databases. |
| [ADR 0011](../../../adr/0011-language-linkers-and-framework-manifests.md) | Generic catalog, pipeline, and linker code stays 100% language-name-free; C/C++ header root conventions live in `languages/support/c_family.rs` and profile hooks. |
| [PF-012](../PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db.md) | Preserves `AdmissionOutcome` (`Skip(Oversized|Unreadable|Binary)`), per-rule lint slice budgets, and operational limit ownership in `acdd-core/src/contracts/limits.rs`. |

## Tasks

### task: single-pass-value-position-and-confined-open

```yaml
task_ref: single-pass-value-position-and-confined-open
target: "Replace the recursive per-node ValuePositionSyntax Walker with single-pass TreeCursor stack tracking and lexical non-callable local filtering, enforce PERF-AST-VISITOR-NO-SUBTREE-WALK, eliminate double canonicalize() and hot-loop glob/byte-scan waste, fix SkippedFile::same_observation identity checks, and attach path+phase context to cold-pipeline I/O errors"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/fs/
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/programming/typescript/scope_facts.rs
  - crates/acdd-index/src/scanner/admission.rs
  - crates/acdd-index/src/pipeline/shared.rs
  - crates/acdd-index/src/pipeline/cold_extraction.rs
  - src/state_bridge/specs_digest.rs
  - .acdd/lint/rules.yaml
  - tests/languages/value_position.rs
  - tests/core/scanner_guard_limits.rs
  - tests/core/arch_lint/
invariants:
  - 'INV-PERF-SINGLE-PASS-VALUE-POSITION: `ast/visitor/` tracks value-position slots on the single `TreeCursor` traversal stack without secondary `node.walk()` subtree cursors, filters proven non-callable local/parameter value identifiers before emitting `Reference` records, and `.acdd/lint/rules.yaml` enforces single-cursor visitor discipline.'
acceptance_criteria:
  - 'AC-1: GIVEN TS/JS, Python, Rust, and C fixtures covering nested literals, block-tail branches, shadowed locals, `{ ...inner }` forwarding, inline callables, and local-variable call arguments, WHEN extracted and linked, THEN zero secondary subtree `Walker` traversals occur (`PERF-AST-VISITOR-NO-SUBTREE-WALK` enforced with `0` live findings and passing `acdd lint eval`), plain local-variable arguments/assignments emit zero `ValuePosition` `Reference` bloat, confined admission performs no duplicate per-file `canonicalize()`, `SkippedFile::same_observation` checks `mtime_ns` and `identity`, `specs_digest` precompiles skip globs outside file loops, and I/O errors include file path and pipeline phase.'
status: planned
subtasks:
  - subtask_ref: single-pass-value-position-stack-local-filter-and-lint-rule
    title: "Replace ValuePositionSyntax Walker with single-pass SinglePassExtractor stack tracking, filter non-callable local/parameter bindings before emitting Reference structs, eliminate dom_scope_chain parent re-walk in typescript/scope_facts.rs (removing its exclude_paths entry on PERF-AST-NO-ANCESTOR-FACT-LOOKUP), and add PERF-AST-VISITOR-NO-SUBTREE-WALK to .acdd/lint/rules.yaml"
  - subtask_ref: single-open-confined-admission-observation-and-glob-precompile
    title: "Eliminate duplicate checked_child/canonicalize calls on pre-validated roots, fuse content-shape stats with UTF-8/NUL classification, include mtime_ns/identity in SkippedFile::same_observation, precompile walk skip globs in specs_digest.rs, and wrap cold-pipeline file I/O errors with path+phase context"
  - subtask_ref: single-pass-and-admission-seam-tests
    title: "Verify zero local-variable Reference inflation, full polyglot value-position parity, same-size binary-to-text delta detection, symlink rejection, and contextualized I/O diagnostics"
```

- **Wave**: `0` | **Budget**: `~260` net production LOC (net reduction expected in `value_position.rs`).
- **Reference pattern**: `SinglePassExtractor` + `ScopeAnalysis` balanced `(node, entering)` event stack in `crates/acdd-index/src/ast/visitor/` and `open_confined_regular_readonly` in `crates/acdd-core/src/fs/confined_io.rs`.
- **Edge cases**: local variable shadowing a module-level function (`let f = 1; call(f)`) -> suppressed (`0` edges to `fn f`, `0` unresolved rows); local object/container variable forwarded via spread/return (`const inner = { fn }; export const out = { ...inner }`) -> container reachability preserved; block-tail `if`/`else`/`match` wrapped in `expression_statement` -> exact O(1) tail selection without scanning prior statements; >256 literal leaves before a callable -> callable still emitted (`1b031d4c7` parity); same-byte-length binary file overwritten with valid UTF-8 source -> `same_observation` returns `false` on `mtime_ns`/`identity` change and delta admits the file; symlink swap between cold metadata scan and extraction open -> fails closed with `SourceSnapshotMismatch` and path context.

### task: universal-compact-catalog-and-c-include-linking

```yaml
task_ref: universal-compact-catalog-and-c-include-linking
target: "Generalize Zstd binary reference-occurrence packing in SymbolCatalog across all non-inline-script languages (including ValuePosition occurrences and Rust macro-stamp compatibility), resolve C/C++ angle-bracket headers against workspace include roots, and replace eager wildcard-import cloning with lazy module lookup"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/languages/programming/rust/macros/
  - crates/acdd-index/src/languages/support/c_family.rs
  - crates/acdd-index/src/languages/programming/c.rs
  - crates/acdd-index/src/languages/programming/cpp.rs
  - crates/acdd-index/src/linker/resolution/
  - tests/linker/
  - tests/core/storage_batches/
invariants:
  - 'INV-PERF-UNIVERSAL-COMPACT-CATALOG: `SymbolCatalog` packs per-file plain and `ValuePosition` occurrences via language-neutral profile capability rules rather than `LanguageId::Python` checks, preserving Rust macro projection, HTML/Vue island coverage, and cold==delta Merkle parity.'
acceptance_criteria:
  - 'AC-2: GIVEN Rust, C/C++, TypeScript, Python, and HTML/Vue workspaces, WHEN `SymbolCatalog` packs occurrences and the linker resolves imports and calls, THEN plain and `ValuePosition` occurrences are Zstd-packed across all non-inline-script profiles, Rust cross-module macro stamps and HTML/Vue script-island coverage remain bit-identical, C/C++ `#include <linux/foo.h>` resolves to `include/linux/foo.h` (and `arch/*/include/`, `tools/include/`), wildcard `#include` avoids per-file symbol-table cloning and quadratic scans, and cold==delta `output_root` parity holds.'
status: planned
subtasks:
  - subtask_ref: language-neutral-catalog-occurrence-packing
    title: "Pack plain and ValuePosition occurrences in SymbolCatalog across all non-inline-script profiles while preserving Rust macro-invocation stamping and composed-route restoration"
  - subtask_ref: c-include-roots-and-lazy-wildcard-imports
    title: "Resolve C/C++ <...> headers against workspace include directories and replace eager wildcard symbol copying and O(imports^2) scans in linker/resolution/imports.rs with indexed lazy lookup"
  - subtask_ref: catalog-packing-and-c-include-seam-tests
    title: "Add cold==delta Merkle parity tests across Rust/TS/C/HTML, resident-reference reduction assertions on SymbolCatalog, and C kernel-style <linux/...> + wildcard header linking tests"
```

- **Wave**: `0` | **Budget**: `~260` net production LOC.
- **Reference pattern**: `encode_references` / `decode_catalog_references` in `crates/acdd-index/src/typed_facts/catalog.rs` and `LanguageLinker` hooks in `crates/acdd-index/src/languages/profile/imports.rs`.
- **Edge cases**: HTML/Vue files with `inline_script_language().is_some()` -> `PreparedCoverage::extract_html_coverage_owners` retains exact line/expression language attribution; Rust files with `project_cross_module_macros` invocations -> macro call stamps and invalidated staged payloads restore identically; Python Django `compose_route_includes` -> `:included:` references append without loss; C `#include <stdio.h>` stdlib header -> classified external (`is_stdlib`), never unresolved; C `#include <linux/slab.h>` when `include/linux/slab.h` exists -> resolved `imports` edge and O(1) symbol visibility without `O(headers * symbols)` alias map duplication; ambiguous `<asm/types.h>` across multiple `arch/*/include/asm/types.h` -> deterministic fail-closed ambiguity handling without arbitrary winner selection.

### task: streaming-graph-persistence-and-disk-backed-staging

```yaml
task_ref: streaming-graph-persistence-and-disk-backed-staging
target: "Switch unpublished candidate SQLite staging to disk-safe bounded-RAM journaling/temp storage, stream/chunk packed GraphPart persistence without simultaneous full-workspace graph copies on over-budget builds, and add spool/writer I/O error context"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/linker/mod.rs
  - crates/acdd-index/src/linker/model/compact.rs
  - crates/acdd-index/src/db/writer/
  - tests/commitment_integrity/
invariants:
  - 'INV-PERF-KERNEL-SCALE-BOUNDED-STAGING: Unpublished candidate SQLite databases use bounded page caches and disk-safe journal/temp storage rather than unbounded in-memory rollback journals, chunked graph persistence avoids simultaneous full-workspace `CompactGraph` + `PreparedCoverage` + `PreparedGraph` duplication over budget, and published outputs remain `DELETE`-mode databases with bit-identical 17-domain Merkle roots.'
acceptance_criteria:
  - 'AC-3: GIVEN both small in-budget builds and over-budget (`memory_budget_mb` / `test_hooks`) multi-part packed builds, WHEN `populate_owned` and `finalize_and_close` execute, THEN SQLite staging holds no unbounded in-memory rollback journal, over-budget packed `GraphPart` persistence keeps peak graph buffers bounded, spool/SQLite errors carry phase and offset/path context, `finalize_and_close` transitions cleanly to `journal_mode=DELETE` passing `verify_candidate_database`, and all 17 commitment domains match `commitment_integrity` bit-for-bit.'
status: planned
subtasks:
  - subtask_ref: disk-safe-candidate-sqlite-pragmas-and-spool-context
    title: "Configure unpublished candidate SQLite sessions with journal_mode=OFF and disk-backed temp_store (preserving finalize_and_close journal_mode=DELETE) and add descriptive context to payload_store spool reads/writes"
  - subtask_ref: bounded-chunk-graph-merge-and-persistence
    title: "Eliminate simultaneous full-workspace unpacked CompactGraph, PreparedGraph, and PreparedCoverage duplication when over memory budget while preserving PK-sorted WITHOUT ROWID writes and deterministic Merkle projection"
  - subtask_ref: commitment-and-over-budget-parity-tests
    title: "Prove bit-identical 17-domain output_root across forced-packed low-budget vs unlimited-budget builds and verify DELETE-mode finalization and clean stage rollback on injected failure"
```

- **Wave**: `0` | **Budget**: `~320` net production LOC.
- **Reference pattern**: `PipelineDbSession::finalize_and_close` (`PERF-JOURNAL-MODE-SINGLE-OWNER`), `GraphPart::Packed` in `crates/acdd-index/src/linker/model/compact.rs`, and `parallel_owner_sealing_matches_serial_encoding_and_thread_counts` in `tests/commitment_integrity/`.
- **Edge cases**: injected consumer or graph-persistence failure under `journal_mode=OFF` on stage-private `generation.sqlite` -> `cleanup_stage_dir` removes `.acdd-stage-*` completely while previously published `code-map.sqlite` stays untouched; `finalize_and_close` switching `OFF -> DELETE` before `verify_candidate_database` -> published DB header is `DELETE` with zero `-wal`/`-shm`/`-journal` sidecars and opens under `open_raw_confined_readonly`; duplicate `(src_hash, kind, dst_hash)` edges across chunks -> `occurrence_count` and deterministic first-witness `(path_id, line, evidence_id, confidence_id)` match monolithic `PreparedGraph` bit-for-bit; bare phantom `unresolved` coverage beside `resolved` at same `(path, line, span, expression)` -> `without_phantom_rows` deduplication remains identical.

### task: lint-slice-cache-all-languages-parity-and-kernel-benchmark

```yaml
task_ref: lint-slice-cache-all-languages-parity-and-kernel-benchmark
target: "Prevent degraded slice-expired partial LintReport runs from polluting the sidecar cache, harden role-filtered lint tests and ceiling doc sync, fix pre-existing --features all-languages test failures, and reconcile docs/architecture/performance.md with measured --release self + Linux-kernel benchmarks"
contract_revision: 1
depends_on:
  - single-pass-value-position-and-confined-open
  - universal-compact-catalog-and-c-include-linking
  - streaming-graph-persistence-and-disk-backed-staging
tags:
  - default
scope:
  - crates/acdd-index/src/db/lint/mod.rs
  - crates/acdd-lint/src/settings/decl.rs
  - docs/architecture/performance.md
  - docs/architecture/modularity.md
  - tests/query_context/lint_guards.rs
  - tests/framework_manifests/
  - tests/languages/
invariants:
  - 'INV-LINT-CACHE-COMPLETE-ONLY: Degraded slice-expired `LintReport` runs are never persisted to the `.lint-report-*.json` sidecar cache as complete reusable reports, and `--features all-languages` builds pass full test and Linux-kernel indexing verification.'
acceptance_criteria:
  - 'AC-4: GIVEN slice-expired lint passes, role-filtered generated/doc sources, `--features all-languages` workspace tests, and `--release` cold builds on `contextunity-acdd` and `~/Projects/linux` (`75,287` files), WHEN verified, THEN degraded partial lint reports are never cached as complete sidecars, `role_filtered_lint_skips_generated_and_doc_sources` proves positive `Production` firing alongside `Generated`/`Doc` suppression, `all-languages` tests compile and pass cleanly, `contextunity-acdd` cold-build throughput recovers from the `LS-016`/`PF-012` regression, `~/Projects/linux` indexes cleanly without OOM or `EIO`, and `docs/architecture/{performance,modularity}.md` reflect the live contracts (`acdd docs check` and `acdd validate` pass).'
status: planned
subtasks:
  - subtask_ref: lint-sidecar-cache-degraded-guard-and-doc-sync
    title: "Skip persisting degraded slice-expired LintReport outputs to the sidecar cache, add positive Production control assertion to role_filtered_lint_skips_generated_and_doc_sources, and sync max_cognitive_complexity_ceiling default prose in modularity.md and decl.rs"
  - subtask_ref: all-languages-feature-test-reconciliation
    title: "Fix pre-existing --features all-languages test expectation drift in tests/framework_manifests/popular.rs and tests/languages/call_site_facts.rs"
  - subtask_ref: release-self-and-kernel-benchmark-reconciliation
    title: "Run --release --features all-languages cold-build benchmarks on contextunity-acdd and ~/Projects/linux and update docs/architecture/performance.md"
```

- **Wave**: `1` | **Budget**: `~140` net production LOC.
- **Reference pattern**: `INV-LINT-CACHE-SUPERSET-SLICING` in `crates/acdd-index/src/db/lint/mod.rs` and Section 11 of [performance.md](../../../architecture/performance.md).
- **Edge cases**: slice-expired `LintReport` (`!degraded_rules.is_empty()`) -> returned immediately to the caller with honest degradation metadata, never written to `.lint-report-*.json` sidecar; non-degraded superset `LintReport` -> still cached and sliced normally under `INV-LINT-CACHE-SUPERSET-SLICING`; `--release --features all-languages` cold build on `~/Projects/linux` -> exits `0` with verified `commitments::verify` and bounded peak RSS.
