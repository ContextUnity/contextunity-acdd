---
id: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
title: "Two-plane fact storage (ValenceShell / CoreBody), single-handle file identity SSOT, scoped DeltaSymbolDiff overlays, and kernel-scale bounded staging"
spec: contract
status: planned
track: code
binary: acdd-code
release: "v0.10"
supersedes:
  - PF-013-overlay-cache-bounds-hygiene-and-delta-frontier-precision
  - PF-014-single-pass-extraction-kernel-scale-indexing-and-invariant-guards
  - LS-022-file-identity-and-shebang-detection
depends_on:
  - "CODE-001-standalone-acdd-code-extraction-and-linter-unification:tree-sitter-025-grammar-fidelity-and-parse-gap"
  - "CAS-001-chunked-stream-store-and-scrubbing:cas-layout-atomic-blob-store-and-content-class"
  - "STATE-001-impulse-bus-and-gate-optics:feature-gated-store-sqlite-and-mvcc-cas-seam"
  - CORE-002-wave1-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/contracts/limits.rs
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-core/src/config/constants.rs
  - crates/acdd-core/src/git/
  - crates/acdd-code/AGENTS.md
  - crates/acdd-code/src/
  - crates/acdd-code/tests/
  - .acdd/lint/rules.yaml
  - .acdd/lint/rules-code.yaml
  - .acdd/lint/rules-v010-migration.yaml
  - .acdd/lint/settings.yaml
  - scripts/live-corpus/manifest.json
  - docs/architecture/indexing.md
  - docs/architecture/performance.md
  - docs/runbooks/limits-and-freshness.md
  - docs/reference/languages.md
  - docs/reference/configuration.md
invariants:
  - 'INV-PERSISTED-LANGUAGE-SSOT: Single-handle `languages::detect` (override -> extension -> claims -> filenames -> `#!`/`env -S`) classifies every file once at admission, symlink swaps fail closed with `SourceSnapshotMismatch`, same-size binary->UTF-8 replacements invalidate via `mtime_ns`/`identity`, and indexed consumers read persisted `files.language` with `for_path` confined.'
  - 'INV-CODE-TWO-PLANE-FACTS: Single-pass `TreeCursor` extraction produces position-independent `ValenceShell` contracts (`ProgramUnitLinkage::{Importable, Executable, Embedded, Sourced}`, typed `NodeHash`/`DbPathId`/`SymbolKeyHash`/`IndexGeneration`/`OverlayGen` newtypes, position-independent `SymbolKeyHash` edge keys with `start_line`/`end_line` stored strictly as `nodes` attributes, promoted first-class typed `nodes` columns for `entrypoint`/`is_public`/`test_role`/`cognitive_complexity`/`has_cfg_test` + 1-byte `EdgeConfidence` retiring `coverage_evidence` FK abuse and `json_extract(n.details, ...)` / `ENTRYPOINT_ORIGINAL_JSON`, reconciled closed `ReferenceKind` fixing singular/plural drift, complete `NodeDetailKey` retiring dead `syntax_tree`/`occurrence_token_spans`, O(1) `LanguageId`/`NodeKind` dispatch eliminating `.kind.as_str()`/`.language.as_str()` matches, promoted hidden-valence straight-line `ReturnContract`s and constructor instance-field assignments in Python/JS/TS, typed Django `compose_route_includes` without `:included:`) and universally Zstd-packed `CoreBody` occurrences (closed `RefOp` enum, retaining body `PathExpr` occurrences), deleting legacy binary decoders (`STATEMENT_SKELETONS_MAGIC_V1`, `V1SkeletonMap`, un-tabled `TypedFacts::decode`, JSON fallback in `decode_catalog_references`, `NodeSemanticEntry::ingest`, `NodeSemanticMeta`, `FlowState::Invalid(Value)`, `SemanticState::{Valid.original, Invalid}`, empty HTML-scope `deserialize_for_scope`, 3 dead `ReceiverHint::Vue*` variants, 5 dead `LanguageProfile` route hooks, `#[doc(hidden)]` plumbing, 236-line drifted `reference_keys_from_value` JSON shadow-walker, `NodeDocumentation` `Option<Value>`, and `decode_param_types_lenient`).'
  - 'INV-DELTA-VALENCE-SCOPED: `DeltaSymbolDiff(old_shell, new_shell)` retires token-bag `shared_owners` pollution (`363K -> <= 160K` rows) while retaining typed structural contract-interface method keys (Python `Protocol` / TS `interface`) for `PossibleCalls`, applies Salsa-style early cutoff on transitive barrel re-exports (`pub use`, `__init__.py`, `index.ts`) and `MacroProjectionExport` rules (halting waves immediately when intermediate exported digests match), keeps body-only edits and pure line-anchor shifts `O(1)` (`0` neighbor hydrations and `0` caller edge rewrites via `LogicalSymbolKey -> SymbolKeyHash(i64)` while updating non-valence `line`/`end_line`/`byte_start`/`byte_end` columns on `nodes` in `O(N_file)`), cuts multi-file `affected_owners` to `< 10%`, and passes a metamorphic incremental oracle proving file-order permutation invariance and multi-step `cold == delta_chain == composed` Merkle `output_root` across all 21+ languages.'
  - 'INV-OVERLAY-CACHE-BOUNDED-FS-AGNOSTIC: Worktree overlay composition runs single-pass row transfer with matched `32 KiB` `page_size`, FTS + skip-only parity, CoW `clone_or_copy_confined` fast-path, stale `.lock`/dead-worktree pruning, and a lock-safe LRU cap of 2 `.composed.sqlite` files enforceable on `ext4` and `tmpfs` without relying on reflinks; unpublished candidate staging uses `journal_mode=OFF` -> verified `DELETE`, chunked `GraphPart::Packed`, lazy wildcard C/C++ `#include` lookup, and degraded `LintReport` cache exclusion.'
acceptance_criteria:
  - 'AC-1: GIVEN single-handle `languages::detect` (override -> extension -> claims -> filenames -> `#!`/`env -S`, symlink-swap `SourceSnapshotMismatch`, same-size binary->UTF-8 `mtime_ns`/`identity`) over the `tree-sitter 0.25` runtime established in `CODE-001`, WHEN verified on Omarchy and extensionless scripts, THEN `>= 791/792` Omarchy scripts classify cleanly across `read`/`inspect`/`lint`/`seam`, `for_path` is confined by `.acdd/lint/rules-code.yaml`, and `0` duplicate interpreter tables remain in `scanner/`.'
  - 'AC-2: GIVEN body-only edits, line-shift edits, signature edits, and 4+ concurrent worktree overlays (with 1 locked reader on `ext4`/`tmpfs`), WHEN `acdd-code delta` and overlay compose run, THEN body-only edits hydrate `0` neighbor files, multi-file edits cut `affected_owners` to `< 10%`, `shared_owners` drops `>= 55%`, `.composed.sqlite` stays `<= 2` idle files, and `cold == delta == composed` 17-domain Merkle `output_root` matches bit-for-bit.'
  - 'AC-3: GIVEN `--release --features all-languages` builds on `contextunity-acdd` and `~/Projects/linux` (`75,287` files, `1.50 GiB`) plus injected staging faults and slice-expired lint runs, WHEN verified, THEN injected `journal_mode=OFF` failures invoke `cleanup_stage_dir` leaving the published DB intact, `~/Projects/linux` finishes `exit 0` with zero OOM/`-EIO` via chunked `GraphPart::Packed` and lazy wildcard `#include` lookup, `contextunity-acdd` cold build finishes `< 6.5 s`, degraded `LintReport` runs never write `.lint-report-*.json`, `--features all-languages` tests pass, and `./scripts/verify-live-corpus.sh` passes across all 7+1 control repositories.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# CODE-002: Two-plane fact storage (`ValenceShell` / `CoreBody`), single-handle file identity SSOT, scoped `DeltaSymbolDiff` overlays, and kernel-scale bounded staging

`CODE-002` implements the two-plane storage, single-pass extraction, file identity, and delta invalidation architecture ([ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)) inside `crates/acdd-code` in **Wave 2** (depending on `CODE-001`'s `tree-sitter 0.25` baseline and `CAS-001`'s `clone_or_copy_confined` helper), superseding `PF-013`, `PF-014`, and `LS-022` with a 5-way internal Wave-0 fan-out and zero Cargo manifest edits.

## Supersedes

| Retired Spec ID | Disposition in `CODE-002` |
|---|---|
| `PF-013-overlay-cache-bounds-hygiene-and-delta-frontier-precision` | FS-agnostic LRU-2 overlay cap (`<= 2` idle files on `ext4`/`tmpfs`), CoW fast-path, single-pass `32 KiB` compose, orphan/lock pruning, and scoped `DeltaSymbolDiff` |
| `PF-014-single-pass-extraction-kernel-scale-indexing-and-invariant-guards` | Single-pass `TreeCursor` value-position stack, `journal_mode=OFF` staging with fault cleanup, chunked `GraphPart::Packed`, lazy wildcard C/C++ `#include` memory fix, and degraded `LintReport` guard |
| `LS-022-file-identity-and-shebang-detection` | Single-handle `languages::detect` (`#!`/`env -S`), `SkippedFile` `mtime_ns`/`identity`, and `for_path` migration to persisted `files.language` |

## Quantified Baseline and Target

| Metric / Defect Surface | Measured Baseline | `CODE-002` Target |
|---|---|---|
| Omarchy extensionless `#!` scripts indexed | `0 / 792` (`0.0%`) | **`>= 791 / 792` (`>= 99.8%`)**, `0` unapproved `for_path` sites |
| `contextunity-acdd` `shared_owners` rows (`1,683` files) | `363,215` rows (`"str"`, `"new"`, `"0"`, `"unwrap"`) | **`<= 160,000` rows (`>= 55%` reduction)**; zero token-bag pollution |
| Multi-file delta `affected_owners` fan-out | `89.2–89.7%` (`1,481 / 1,651` files), `24.4 s` compose | **`0` neighbor files** on body-only edits; **`< 10%`** on localized multi-file edits |
| Idle `.composed.sqlite` & orphan `.acdd/overlays/` | `1.5 GiB` (`~995 MiB` composed + `~609 MiB` orphan sidecars) | **LRU cap `2` idle `.composed.sqlite`** on any FS + stale `.lock`/dead-worktree pruning |
| `contextunity-acdd` cold build / `~/Projects/linux` (`75,287` files) | `8.03 s` cold / `5.56 s` warm `--full` (`persist_ms = 4.50–4.68 s`: `persist_files 1.11 s`, `persist_graph 1.09 s`, `fts+doc_fts 0.93–1.28 s`, `indexes 0.77 s`); OOM / `-EIO` on `~/Projects/linux` | **`<= 5.0 s` cold / `<= 2.5 s` warm `--full` self** (`persist_ms <= 2.0 s`); **`~/Projects/linux` `exit 0`** with verified seal |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0008](../../adr/0008-merkle-commitments-and-compressed-fact-storage.md) | Preserves deterministic 17-domain `acdd-owner-sha256-v2` `output_root` parity and verified `journal_mode=DELETE` published databases. |
| [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md) | Uses `acdd_core::fs::clone_or_copy_confined` as CoW fast-path while enforcing FS-agnostic LRU-2 bounds on `ext4` and `tmpfs`. |
| [ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md) | Separates position-independent `ValenceShell` (`ProgramUnitLinkage`, logical `SymbolKey`) from Zstd-packed `CoreBody` (including body `PathExpr` occurrences), with one schema-bump owner per milestone. |
| [ADR 0024](../../adr/0024-domain-agnostic-territory-graph-slicing-and-active-supervisor-engine.md) | `DeltaSymbolDiff` emits typed per-symbol surface impact (`CoreBodyOnly`, `ValenceShellChanged`, `Removed`) as the forward-compatible seam for `code` `TerritoryGraphCapability`. |

## Tasks in this milestone

### task: cow-single-pass-overlay-compose-and-lru-cap

```yaml
task_ref: cow-single-pass-overlay-compose-and-lru-cap
target: "Implement FS-agnostic lock-safe LRU-2 cap for .composed.sqlite on ext4/tmpfs using LockRank::Overlay with WAL-safe clone_or_copy_confined CoW fast-path (explicitly verifying both Linux FICLONE and macOS APFS clonefile, locking primary_db and verifying absent/empty -wal via checkpoint or falling back to SQLite Online Backup API so overlay copy never produces a torn/stale DB while delta.rs uses WAL, and enforcing PRAGMA trusted_schema = OFF + busy_timeout on overlay temp/copy connections), single-pass row transfer at matched 32 KiB page_size, FTS + skip-only overlay parity, stale .lock/dead-worktree pruning, and add read_staged_blobs_batch on crates/acdd-core/src/git/ alongside migrating spectrum/traversal/change_impact/snapshot.rs onto acdd_core::git::GitWorktree::{diff_hunks, read_staged_blobs_batch} (eliminating up to 201 N+1 per-file git diff/show :0: subprocesses per call; store/cache.rs migrates to acdd_core::platform::sys::current_euid() in Wave 3 CODE-003 after STATE-002 lands)"
max_net_loc: 440
contract_revision: 2
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/git/blobs.rs
  - crates/acdd-code/src/store/cache.rs
  - crates/acdd-code/src/store/facade/overlay.rs
  - crates/acdd-code/src/store/facade/overlay/graph_copy.rs
  - crates/acdd-code/src/store/writer/delta.rs
  - crates/acdd-code/src/spectrum/traversal/change_impact/snapshot.rs
  - crates/acdd-core/src/contracts/limits.rs
  - crates/acdd-code/tests/core.rs
  - crates/acdd-code/tests/incremental/overlay/
invariants:
  - 'INV-OVERLAY-CACHE-BOUNDED-FS-AGNOSTIC: Overlay eviction caps idle `.composed.sqlite` caches at `<= 2` on `ext4` and `tmpfs` without relying on reflinks, skips locked active readers across 4+ overlays, transfers rows in one pass at `32 KiB` `page_size`, and preserves FTS and skip-only parity.'
acceptance_criteria:
  - 'AC-2: A fixture with 4+ overlays and 1 locked reader on `ext4`/`tmpfs` keeps idle caches `<= 2`, prunes stale `.lock` and dead-worktree artifacts, matches `32 KiB` `page_size`, passes FTS and skip-only parity, and matches `cold == composed` Merkle `output_root`.'
status: planned
subtasks:
  - subtask_ref: implement-fs-agnostic-lru2-and-lock-pruning
    title: "Add lock-safe LRU-2 eviction, stale .lock/dead-worktree cleanup, and clone_or_copy_confined CoW fast-path in overlay.rs"
  - subtask_ref: single-pass-row-transfer-and-fts-parity
    title: "Implement single-pass delta row transfer at matched 32 KiB page_size with FTS and skip-only overlay parity tests"
```

### task: disk-safe-candidate-staging-and-chunked-graph-merge

```yaml
task_ref: disk-safe-candidate-staging-and-chunked-graph-merge
target: "Switch unpublished candidate SQLite staging to journal_mode=OFF + disk temp_store finalizing to verified DELETE (keeping pipeline_session.rs as sole PRAGMA journal_mode=DELETE owner under PERF-JOURNAL-MODE-SINGLE-OWNER, enforcing PRAGMA trusted_schema = OFF + busy_timeout in pipeline_session.rs, confining cleanup_stage_dir remove_dir_all in pipeline/cold.rs via ConfinedDir, and removing #[doc(hidden)] plumbing in store/writer/mod.rs, with fault-injected cleanup_stage_dir proof), replace NodeDocumentation Option<serde_json::Value> with typed Option<String> in payload_store.rs, stream chunked GraphPart::Packed merge with edge occurrence_count/first-witness dedup, and add lazy wildcard C/C++ #include lookup"
max_net_loc: 450
contract_revision: 2
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/store/writer/mod.rs
  - crates/acdd-code/src/store/writer/pipeline_session.rs
  - crates/acdd-code/src/store/writer/prepare.rs
  - crates/acdd-code/src/store/writer/seal.rs
  - crates/acdd-code/src/store/writer/payload_store.rs
  - crates/acdd-code/src/store/writer/ingest/
  - crates/acdd-code/src/store/writer/graph_persistence/
  - crates/acdd-code/src/models/navigation.rs
  - crates/acdd-code/src/pipeline/cold.rs
  - crates/acdd-code/src/linker/model/compact.rs
  - crates/acdd-code/src/linker/mod.rs
  - crates/acdd-code/tests/core/storage_batches/
invariants:
  - 'INV-OVERLAY-CACHE-BOUNDED-FS-AGNOSTIC: Candidate staging uses `journal_mode=OFF` and disk `temp_store` inside an isolated stage dir, verifies a clean `DELETE` header with zero `-wal`/`-shm`/`-journal` sidecars before publish, cleans up on failure (`cleanup_stage_dir`), and streams chunked `GraphPart::Packed` + lazy C/C++ wildcard `#include` lookup.'
acceptance_criteria:
  - 'AC-3: Injected staging failures invoke `cleanup_stage_dir` leaving the published DB untouched; published DBs report `DELETE` header; cross-chunk duplicate edges merge deterministically (`occurrence_count`, first-witness); low-budget packed builds match unlimited `output_root`; and lazy wildcard `#include` lookup eliminates ~1.5M kernel symbol clones.'
status: planned
subtasks:
  - subtask_ref: disk-safe-journal-off-staging-and-fault-cleanup
    title: "Switch candidate SQLite staging to journal_mode=OFF + disk temp_store, explicitly drop ephemeral linker scratch state before SQLite persist to bound peak RSS, verify DELETE header, and test injected-fault cleanup_stage_dir"
  - subtask_ref: chunked-graph-part-dedup-and-lazy-wildcard-include
    title: "Stream chunked GraphPart::Packed merge with occurrence_count/first-witness dedup and replace eager C/C++ wildcard #include cloning with lazy lookup"
```

### task: degraded-lint-report-cache-guard

```yaml
task_ref: degraded-lint-report-cache-guard
target: "Return degraded slice-expired LintReports immediately without polluting .lint-report-*.json while caching non-degraded supersets safely"
max_net_loc: 220
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/spectrum/lint/runner/mod.rs
  - crates/acdd-code/src/spectrum/lint/runner/cache.rs
  - crates/acdd-code/src/store/writer/lint_reports.rs
  - crates/acdd-code/tests/query_context/lint_guards.rs
invariants:
  - 'INV-OVERLAY-CACHE-BOUNDED-FS-AGNOSTIC: Degraded or slice-expired `LintReport` evaluations bypass `.lint-report-*.json` writes while non-degraded supersets populate the cache.'
acceptance_criteria:
  - 'AC-3: Slice-expired runs return immediately without creating or overwriting `.lint-report-*.json`, while subsequent non-degraded runs write and reuse cached superset reports.'
status: planned
subtasks:
  - subtask_ref: guard-lint-report-cache-against-degraded-slices
    title: "Bypass .lint-report-*.json persistence on degraded/slice-expired LintReport runs while caching non-degraded supersets"
  - subtask_ref: add-lint-guard-regression-matrix
    title: "Add degraded vs non-degraded superset cache tests in tests/query_context/lint_guards.rs"
```

### task: single-handle-detect-and-persisted-language-ssot

```yaml
task_ref: single-handle-detect-and-persisted-language-ssot
target: "Consolidate single-handle languages::detect (override -> extension -> claims -> filenames -> #!/env -S), enforce symlink-swap SourceSnapshotMismatch and same-size binary->UTF-8 mtime_ns/identity checks, recover cleanly from poisoned Mutex in scanner/walk.rs (no .unwrap()), shard store/reader/idle.rs READERS mutex per canonical db_path so publication of one workspace never blocks unrelated workspaces in multi-workspace acdd-code --gw, wire ShutdownToken cancellation and fallible spawn (no .expect()) on BudgetWatchdog in store/paging.rs, enforce RegexBuilder::size_limit/dfa_size_limit caps in reader/search.rs, add list_tracked_files on crates/acdd-core/src/git/ and migrate store/reader/search.rs off raw run_git_raw(\"ls-files\", \"-z\") onto acdd_core::git::GitWorktree::list_tracked_files (burning ARCH-V010-NO-RAW-GIT-IN-USECASES in crates/acdd-code/ to 0) and replace raw serde_json::Value parsing of metadata['adapter_linked_workspaces'] with typed Vec<LinkedWorkspace>, remove #[doc(hidden)] plumbing and legacy route hooks in languages/{mod.rs,profile/}, migrate 3-way for_path callers (excluding ast/visitor/) to persisted files.language, and add for_path confinement rule"
max_net_loc: 420
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/git/repo.rs
  - crates/acdd-code/src/scanner/
  - crates/acdd-code/src/languages/mod.rs
  - crates/acdd-code/src/languages/detect.rs
  - crates/acdd-code/src/languages/profile/
  - crates/acdd-code/src/languages/dependency_registry/registry.rs
  - crates/acdd-code/src/languages/types/path_any.rs
  - crates/acdd-code/src/store/symbols/
  - crates/acdd-code/src/store/source.rs
  - crates/acdd-code/src/store/ast_search.rs
  - crates/acdd-code/src/store/paging.rs
  - crates/acdd-code/src/store/reader/
  - crates/acdd-code/src/spectrum/traversal/duplicates/
  - crates/acdd-code/src/spectrum/lint/design_depth/universal.rs
  - crates/acdd-code/src/reader/edit_pulse/
  - crates/acdd-code/src/reader/eval.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/production_paths.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/revision_scopes.rs
  - crates/acdd-code/src/spectrum/lint/syntax/cognitive.rs
  - crates/acdd-code/src/spectrum/lint/syntax/file_lines.rs
  - crates/acdd-code/src/linker/resolution/
  - crates/acdd-code/src/linker/framework/
  - crates/acdd-code/src/linker/semantic_context/
  - crates/acdd-code/src/docs/mod.rs
  - crates/acdd-code/src/reader/mod.rs
  - crates/acdd-code/src/reader/search.rs
  - crates/acdd-code/src/ast/walk.rs
  - .acdd/lint/rules-code.yaml
  - crates/acdd-code/tests/core/scanner_guard_limits.rs
invariants:
  - 'INV-PERSISTED-LANGUAGE-SSOT: `languages::detect` owns override -> extension -> claims -> filenames -> `#!`/`env -S` classification with zero duplicate interpreter tables in `scanner/`; indexed readers consume persisted `files.language`; and symlink swaps fail closed with `SourceSnapshotMismatch`.'
acceptance_criteria:
  - 'AC-1: `>= 791/792` Omarchy extensionless scripts classify consistently across `acdd_read`, `code_map_inspect`, lint, and `seam`; symlink swaps raise `SourceSnapshotMismatch`; same-size binary->UTF-8 replacements invalidate via `mtime_ns`/`identity`; and `.acdd/lint/rules-code.yaml` confines `for_path`.'
status: planned
subtasks:
  - subtask_ref: single-handle-detect-shebang-and-snapshot-guards
    title: "Implement single-handle languages::detect (override -> extension -> claims -> filenames -> #!/env -S), symlink-swap SourceSnapshotMismatch, and mtime_ns/identity SkippedFile checks"
  - subtask_ref: three-way-for-path-migration-and-extensionless-parity
    title: "Migrate indexed, live-reader, and docs/mod.rs for_path sites (excluding ast/visitor/) to persisted files.language, add for_path rule in rules-code.yaml, and test extensionless script parity"
```

### task: single-pass-value-position-cursor

```yaml
task_ref: single-pass-value-position-cursor
target: "Replace recursive ValuePositionSyntax walks and dom_scope_chain re-walks with a single-pass TreeCursor ancestor stack organized behind a file/phase-level FactExtractor registry (zero per-AST-node dynamic dispatch; each extractor declares its target Atom/Valence output plane), retire the last two `thread_local! RefCell` caches in `languages/types/{mod.rs,grammar.rs}` (`SYNTAX_GRAMMAR_CACHE` -> process-shared `OnceLock<RwLock<...>>`, `THREAD_LOCAL_PARSERS` -> rayon worker-lane init ahead of `GW-003` warm daemon mode), clean up ast/visitor/ for_path calls, and verify the TS/JS/Python/Rust/C value-position matrix"
max_net_loc: 400
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/ast/visitor/
  - crates/acdd-code/src/languages/types/mod.rs
  - crates/acdd-code/src/languages/types/grammar.rs
  - crates/acdd-code/src/languages/support/value_flow_core.rs
  - crates/acdd-code/src/languages/programming/typescript/scope_facts.rs
  - crates/acdd-code/tests/languages/value_position.rs
invariants:
  - 'INV-CODE-TWO-PLANE-FACTS: `ast/visitor/` performs zero secondary `node.walk()` subtree traversals or `dom_scope_chain` parent re-walks, filtering non-callable shadowed locals lexically.'
acceptance_criteria:
  - 'AC-2: Nested literals, block-tail expressions, shadowed locals, and spread arguments across TS/JS/Python/Rust/C pass `tests/languages/value_position.rs`; `dom_scope_chain` and `ast/visitor/` `for_path` calls are removed; and `contextunity-acdd` cold-build speed recovers.'
status: planned
subtasks:
  - subtask_ref: replace-value-position-and-dom-scope-rewalks
    title: "Implement single-pass TreeCursor stack in ast/visitor/ and value_flow_core.rs, remove dom_scope_chain from scope_facts.rs, and migrate ast/visitor/ for_path sites"
  - subtask_ref: verify-five-language-value-position-matrix
    title: "Add TS/JS/Python/Rust/C matrix tests for nested literals, block-tail, shadowed locals, and spread expressions"
```

### task: valence-shell-codec-and-universal-catalog-packing

```yaml
task_ref: valence-shell-codec-and-universal-catalog-packing
target: "Sole CODE-002 schema/magic-bump owner: split position-independent ValenceShell (all 4 ProgramUnitLinkage variants, typed NodeHash/DbPathId/SymbolKeyHash/IndexGeneration/OverlayGen wired live into store/facade/overlay.rs so unused_public_api = 0, position-independent LogicalSymbolKey -> SymbolKeyHash(i64) edge keys with non-valence line/end_line/byte_start/byte_end attributes on nodes eliminating preview.rs re-parses and retiring permanent LINE_FTS thread_local! :memory: SQLite connection in store/symbols/preview.rs, promoted typed nodes columns & 1-byte EdgeConfidence retiring writer-side ENTRYPOINT_ORIGINAL_JSON and the 135 raw json! Node.details sites across languages/ast/models while full read-side coverage_evidence/json_extract migration finishes in CODE-003/CODE-004, reconciled ReferenceKind + complete NodeDetailKey, O(1) NodeKind/LanguageId enum dispatch on touched modules, promoted hidden-valence body ReturnContracts & constructor self.<field> assignments, typed Django compose_route_includes) from Zstd-packed CoreBody (closed RefOp enum, retaining PathExpr), eliminate the 10 thread_local! side-channels in languages/ (fixing TS_SCRATCH same-path stale-state bug via explicit &mut ExtractionScratch under ARCH-V010-LANG-MCP-NO-THREAD-LOCAL, recovering cleanly from poisoned RwLock in languages/context.rs instead of .expect(), and replacing production panic!() in ast/mod.rs with fallible CodeError) and consolidate all 3 duplicate zstd pools (incl. linker/model/compact.rs) into 1 canonical owner enforcing bounded .take(MAX_FACT_DECOMPRESS_BYTES) decompression caps, buffer shrink_to ceilings, and fallible CodeError::CorruptPayload (eliminating .expect() panics on corrupt blobs), retire IndexError::from_anyhow in store/facade/codemap_handle.rs into typed CodeError implementing From<CodeError> for AcddError (acdd-code main.rs adopts shared acdd_core::platform::sys::render_cli_error in Wave 3 CODE-003 after STATE-002 lands), fix Kotlin/C#/Ruby metadata() visibility contradicting SIG.visibility_words + drop 5 legacy syntax::bindings overrides bypassing SPEC.bindings + fix C++ O(N^2) qualified_owner + deduplicate scanner/discovery/ecosystems.rs manifest parsing, and delete legacy binary decoders (updating all 8 direct callers across similarity.rs, linker/{facts/semantic,value_flow/{scope_init,evaluate},rust/profile_linker/deref_targets,html/templates}.rs, tests/languages.rs, and tests/linker/callback_contracts.rs), dead ReceiverHint::Vue* variants, remaining dead LanguageProfile/context/ts/py route hooks and #[doc(hidden)] plumbing, and reference_keys_from_value JSON shadow-walker"
max_net_loc: 460
contract_revision: 4
depends_on:
  - cow-single-pass-overlay-compose-and-lru-cap
  - disk-safe-candidate-staging-and-chunked-graph-merge
  - single-handle-detect-and-persisted-language-ssot
  - single-pass-value-position-cursor
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-core/src/config/constants.rs
  - crates/acdd-code/AGENTS.md
  - crates/acdd-code/src/main.rs
  - crates/acdd-code/src/store/schema.rs
  - crates/acdd-code/src/store/facade/codemap_handle.rs
  - crates/acdd-code/src/store/cache.rs
  - crates/acdd-code/src/store/facade/overlay.rs
  - crates/acdd-code/src/store/symbols/preview.rs
  - crates/acdd-code/src/store/writer/ingest/node_rows.rs
  - crates/acdd-code/src/store/writer/graph_persistence/mod.rs
  - crates/acdd-code/src/store/writer/delta.rs
  - crates/acdd-code/src/store/writer/entrypoints.rs
  - crates/acdd-code/src/models/
  - crates/acdd-code/src/semantic/
  - crates/acdd-code/src/scanner/discovery/
  - crates/acdd-code/src/ast/mod.rs
  - crates/acdd-code/src/ast/route_includes.rs
  - crates/acdd-code/src/ast/visitor/publication.rs
  - crates/acdd-code/src/languages/context.rs
  - crates/acdd-code/src/languages/dependency_registry/
  - crates/acdd-code/src/languages/routes/bindings.rs
  - crates/acdd-code/src/languages/markup/vue/mod.rs
  - crates/acdd-code/src/languages/programming/
  - crates/acdd-code/src/linker/facts/semantic.rs
  - crates/acdd-code/src/linker/model/compact.rs
  - crates/acdd-code/src/linker/html/templates.rs
  - crates/acdd-code/src/linker/rust/profile_linker/deref_targets.rs
  - crates/acdd-code/src/linker/semantic_context/type_resolution.rs
  - crates/acdd-code/src/linker/value_flow/scope_init.rs
  - crates/acdd-code/src/linker/value_flow/evaluate.rs
  - crates/acdd-code/src/spectrum/traversal/duplicates/similarity.rs
  - crates/acdd-code/src/spectrum/lint/types/local_facts.rs
  - crates/acdd-code/src/spectrum/lint/types/records.rs
  - crates/acdd-code/tests/languages.rs
  - crates/acdd-code/tests/linker/callback_contracts.rs
invariants:
  - 'INV-CODE-TWO-PLANE-FACTS: `ValenceShell` encodes all 4 `ProgramUnitLinkage` variants, keys `edges`/`edge_occurrences` on position-independent `SymbolKeyHash` (`path + qualname + kind + disambiguator`, keeping `start_line`/`end_line` strictly on `nodes`), promotes straight-line inferred Python/JS/TS `ReturnContract`s and constructor instance-field assignments during `Atom`, keeps body `PathExpr` occurrences inside Zstd-packed `CoreBody` (closed `RefOp` enum), wires `OverlayGen` live in `store/facade/overlay.rs` (`unused_public_api = 0`), and deletes legacy decoders (`STATEMENT_SKELETONS_MAGIC_V1`, un-tabled `TypedFacts::decode`, `NodeSemanticEntry::ingest`, `FlowState::Invalid(Value)`, empty HTML-scope slot shims, `decode_param_types_lenient`).'
acceptance_criteria:
  - 'AC-2: Inserting comments at line 1 leaves `SymbolKeyHash` and `symbol_valence_digest` unchanged (`0` caller edge rewrites); mutating an unannotated Python/JS/TS `return` or `__init__` `self.<field>` assignment updates `symbol_valence_digest` and triggers exact neighbor relinking; Django `compose_route_includes` preserves full route parity without `:included:`; `SymbolCatalog` packs Zstd payloads universally; and `ARCH-V010-NO-LEGACY-BINARY-DECODERS`, `ARCH-V010-CODE-NO-LEGACY-ROUTE-OR-CACHE-SHIMS`, and `ARCH-V010-CODE-NO-DOC-HIDDEN-PLUMBING` reach `0` violations (`ARCH-V010-NO-JSON-VALUE-IN-NODE-DOCS` finishes in `delta-symbol-diff`; remaining linker `.as_str()` and read-side `coverage_evidence`/`json_extract` migrations complete across `delta-symbol-diff`, `CODE-003`, and `CODE-004`).'
status: planned
subtasks:
  - subtask_ref: implement-valence-shell-symbol-key-and-hidden-valence
    title: "Define ValenceShell (SymbolKeyHash edge keys in store/schema.rs, promoted body ReturnContracts & constructor field assignments, typed compose_route_includes) and CoreBody (closed RefOp, retaining PathExpr)"
  - subtask_ref: zstd-catalog-packing-and-delete-legacy-decoders
    title: "Generalize Zstd SymbolCatalog packing and delete legacy V1 skeleton, un-tabled TypedFacts, NodeSemanticEntry::ingest, FlowState::Invalid, empty HTML-slot, and lenient JSON decoders"
```

### task: delta-symbol-diff-and-shared-owners-retirement

```yaml
task_ref: delta-symbol-diff-and-shared-owners-retirement
target: "Replace resolution_digest (migrating 81 Value hits & FlowState::Invalid in linker/model/contracts.rs to typed ContractDigest so ARCH-V010-NO-JSON-VALUE-IN-NODE-DOCS reaches 0, and retiring raw json! pipeline reports onto typed BuildReport/DeltaReport DTOs) and token-bag shared_owners pollution (filtering numeric/keyword/HTTP/raw-ty.text noise while walking Rust TypeExpr::Path segments and retaining typed Protocol/TS-interface contract method keys for PossibleCalls) with DeltaSymbolDiff(old_shell, new_shell) invalidation (relocating pipeline/delta.rs -> pipeline/delta/mod.rs, folding delta_{frontiers,hydration,persist}.rs + invalidation.rs into pipeline/delta/ with zero E0761 collision so pipeline/ drops <= 15 entries under wide_directory, and updating ARCH-PIPELINE-BOUNDARY-ENTRY in .acdd/lint/rules.yaml atomically) and Salsa-style early cutoff on barrel re-exports (pub use, __init__.py, index.ts) & MacroProjectionExport rules, and add a metamorphic incremental oracle registered in crates/acdd-code/tests/core.rs proving file-order permutation invariance and multi-step cold == delta_chain == composed Merkle parity"
max_net_loc: 450
contract_revision: 4
depends_on:
  - valence-shell-codec-and-universal-catalog-packing
tags:
  - default
scope:
  - .acdd/lint/rules.yaml
  - crates/acdd-code/src/pipeline/mod.rs
  - crates/acdd-code/src/pipeline/delta.rs
  - crates/acdd-code/src/pipeline/delta/
  - crates/acdd-code/src/pipeline/delta_frontiers/
  - crates/acdd-code/src/pipeline/delta_hydration.rs
  - crates/acdd-code/src/pipeline/delta_persist.rs
  - crates/acdd-code/src/pipeline/invalidation.rs
  - crates/acdd-code/src/pipeline/hydration.rs
  - crates/acdd-code/src/pipeline/shared.rs
  - crates/acdd-code/src/linker/model/contracts.rs
  - crates/acdd-code/src/store/writer/frontier_batch.rs
  - crates/acdd-code/src/store/writer/pipeline_session.rs
  - crates/acdd-code/tests/core.rs
  - crates/acdd-code/tests/incremental/delta/
invariants:
  - 'INV-DELTA-VALENCE-SCOPED: `DeltaSymbolDiff` hydrates 0 neighbors and rewrites 0 caller edges on body-only edits and line-1 comment shifts (`LogicalSymbolKey -> SymbolKeyHash`), halts transitive barrel re-export (`pub use`, `__init__.py`, `index.ts`) and `MacroProjectionExport` waves via Salsa-style early cutoff when intermediate digests match, retains typed structural `Protocol`/TS `interface` method keys in cleaned `shared_owners`, cuts `shared_owners` by `>= 55%`, and passes a metamorphic oracle verifying cold-build file-order permutation invariance and multi-step `cold == delta_chain == composed` Merkle `output_root`.'
acceptance_criteria:
  - 'AC-2: Body-only deltas and line-1 comment shifts hydrate `0` neighbors (`0` caller edge rewrites), unchanged barrel re-exports stop transitive invalidation via early cutoff, Python/JS/TS hidden-valence edits and new structurally conforming `Protocol`/TS `interface` classes relink accurately, the deterministic metamorphic oracle proves file-order permutation invariance and multi-step `cold == delta_chain == composed` Merkle `output_root` parity, localized multi-file edits keep `affected_owners < 10%`, and `shared_owners` drops from `363,215` to `<= 160,000` rows on `contextunity-acdd`.'
status: planned
subtasks:
  - subtask_ref: implement-delta-symbol-diff-and-clean-shared-owners
    title: "Implement DeltaSymbolDiff(old_shell, new_shell) with typed surface classification (CoreBodyOnly | ValenceShellChanged | Removed per ADR 0024), retire token-bag shared_owners pollution while keeping Protocol/interface contract keys, and scope Rust macro re-projection"
  - subtask_ref: verify-delta-fanout-and-merkle-parity
    title: "Prove 0-neighbor body/line-shift deltas, hidden-valence + Protocol structural-polymorphism parity, < 10% fan-out, and cold == delta == composed Merkle output_root parity in tests/incremental/delta/"
```

### task: deferred-fts-bulk-ingest-and-file-persist-fastpath

```yaml
task_ref: deferred-fts-bulk-ingest-and-file-persist-fastpath
target: "Eliminate the dominant post-CODE-007 SQLite persist bottleneck (persist_ms = 4.50–4.68 s, 56% of cold / 84% of warm --full): batch and defer FTS5/doc-FTS writes (fts_insert_ms 663–831 ms, doc_fts_insert_ms 271–447 ms) with optimal bulk merge/insert ordering and zero per-row overhead, streamline persist_files_ms (994–1114 ms) by removing redundant hashing/serialization/per-row SQL work in store/writer/ingest/, and verify bit-identical 17-domain Merkle output_root plus full BM25/FTS5 search parity"
max_net_loc: 380
contract_revision: 1
depends_on:
  - disk-safe-candidate-staging-and-chunked-graph-merge
tags:
  - default
scope:
  - crates/acdd-code/src/store/writer/ingest/
  - crates/acdd-code/src/store/writer/mod.rs
  - crates/acdd-code/src/store/writer/prepare.rs
  - crates/acdd-code/src/store/writer/seal.rs
  - crates/acdd-code/src/store/writer/graph_persistence/
  - crates/acdd-code/src/store/schema.rs
  - crates/acdd-code/tests/core/storage_batches/
  - crates/acdd-code/tests/core/build_query_roundtrip.rs
invariants:
  - 'INV-OVERLAY-CACHE-BOUNDED-FS-AGNOSTIC: Deferred/batched FTS5 and file-ingest fast-paths run inside the unpublished candidate staging DB, leave zero orphaned temp tables/triggers, keep BM25 search rankings and all 17 Merkle commitment domains bit-identical to eager insert, and reduce persist_ms to <= 2.0 s on contextunity-acdd (--release).'
acceptance_criteria:
  - 'AC-3: Cold --full finishes <= 5.0 s and warm --full <= 2.5 s on contextunity-acdd (--release) with persist_ms <= 2.0 s (cutting fts_insert_ms + doc_fts_insert_ms and persist_files_ms); FTS5/BM25 code and doc search parity passes 100%; and output_root matches bit-for-bit.'
status: planned
subtasks:
  - subtask_ref: batch-defer-fts-and-doc-fts-ingest
    title: "Batch and defer FTS5 + doc-FTS population inside candidate staging, verify BM25/search parity and zero trigger/temp residue"
  - subtask_ref: streamline-persist-files-and-graph-writes
    title: "Eliminate redundant per-row work in persist_files and persist_graph ingest paths (store/writer/ingest/, graph_persistence/) and prove bit-identical Merkle output_root"
```

### task: all-languages-drift-live-corpus-and-kernel-gate

```yaml
task_ref: all-languages-drift-live-corpus-and-kernel-gate
target: "Reconcile --features all-languages test parity, drop stale dom_scope_chain exclude_paths and sync max_cognitive_complexity_ceiling, update crates/acdd-code/AGENTS.md (ValenceShell/CoreBody, LogicalSymbolKey, FileSpanTable, DeltaSymbolDiff early cutoff per ADR 0022 + ADR 0023) and architecture/reference docs, ratchet manifest.json, and verify 7+1 control repos plus ~/Projects/linux under --release --features all-languages"
max_net_loc: 280
contract_revision: 1
depends_on:
  - cow-single-pass-overlay-compose-and-lru-cap
  - disk-safe-candidate-staging-and-chunked-graph-merge
  - deferred-fts-bulk-ingest-and-file-persist-fastpath
  - degraded-lint-report-cache-guard
  - delta-symbol-diff-and-shared-owners-retirement
tags:
  - default
scope:
  - .acdd/lint/rules.yaml
  - .acdd/lint/rules-code.yaml
  - .acdd/lint/rules-v010-migration.yaml
  - .acdd/lint/settings.yaml
  - scripts/live-corpus/manifest.json
  - docs/architecture/indexing.md
  - docs/architecture/performance.md
  - docs/runbooks/limits-and-freshness.md
  - docs/reference/languages.md
  - docs/reference/configuration.md
  - crates/acdd-code/AGENTS.md
  - crates/acdd-code/tests/languages/profiles/call_site_facts.rs
invariants:
  - 'INV-OVERLAY-CACHE-BOUNDED-FS-AGNOSTIC: All default and `--features all-languages` test suites, 7+1 control repositories, and `~/Projects/linux` (`--release --features all-languages`) pass with zero leaks and verified Merkle commitments.'
acceptance_criteria:
  - 'AC-3: `--features all-languages` tests pass (`call_site_facts.rs` positive `Production` assert and `max_cognitive_complexity_ceiling` aligned), stale `dom_scope_chain` `exclude_paths` is removed from `.acdd/lint/rules.yaml`, zero-violation `ARCH-V010-*` rules promote `warn -> error` in `.acdd/lint/rules-v010-migration.yaml`, `~/Projects/linux` exits `0`, `contextunity-acdd` cold build is `< 6.5 s`, and `./scripts/verify-live-corpus.sh` passes.'
status: planned
subtasks:
  - subtask_ref: sync-all-languages-lint-settings-and-docs
    title: "Align --features all-languages tests, remove dom_scope_chain exclude_paths, sync max_cognitive_complexity_ceiling, and update architecture/reference docs"
  - subtask_ref: execute-corpus-and-linux-kernel-release-gate
    title: "Ratchet scripts/live-corpus/manifest.json and verify 7+1 control repos plus ~/Projects/linux under --release --features all-languages"
```
