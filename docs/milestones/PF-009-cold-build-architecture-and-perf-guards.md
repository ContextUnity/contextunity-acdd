---
id: PF-009-cold-build-architecture-and-perf-guards
title: "Cold-build throughput architecture, storage diet (schema v21), memory-safe trim audit, and performance/correctness lint guards"
spec: contract
status: planned
depends_on:
  - PF-008-no-io-in-loop-score-coverage-and-log-retention
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/config/
  - crates/acdd-core/src/platform/sys.rs
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/interner.rs
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/semantic/types/
  - crates/acdd-index/src/typed_facts/
  - .acdd/lint/rules.yaml
  - tests/commitment_integrity/
  - tests/core/
  - tests/framework_manifests/
  - tests/languages/
  - tests/linker/
  - tests/query_context/
  - docs/architecture/performance.md
  - docs/reference/configuration.md
  - docs/milestones/PF-009-cold-build-architecture-and-perf-guards.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-SINGLE-OWNER: Every optimization reuses the canonical owner (`dictionary.rs`, `graph_persistence`, `fts5_fastpath.rs`, `languages/programming/rust/`, and existing `ReceiverHint::TypedCallResult`) with zero speculative wrappers or duplicate abstractions.'
  - 'INV-DETERMINISTIC-INDEX-PARITY: Every parallelization or reordering (`P6` sorted cold dictionary IDs vs. delta, `RustForwarding`, `RustMembers`, `LinkerInterner`, `semantic_context::Context`, `ValueFlowIndex::build_parallel`, and `P1` persist/link overlap) preserves bit-for-bit `output_root` parity against serial/baseline execution.'
  - 'INV-MEMORY-BUDGET-SAFE-TRIM: One shared budget-gated predicate in `crates/acdd-core/src/platform/sys.rs` governs both intermediate `trim_allocator()` calls (`linker/mod.rs:837,859,881`, `pipeline/cold.rs:281`, `pipeline/cold_extraction.rs:251`) and `GraphPart::Packed` (`B-L3`) under constrained memory budgets, while keeping the final post-build trim (`db/writer/mod.rs:498`) unconditional; verified by peak-RSS measurement, predicate unit tests, and post-`W5` RSS re-check.'
  - 'INV-NON-FALLBACK-FAST-PATH: FTS5 single-segment digest (`fts5_fastpath.rs`), sorted `WITHOUT ROWID` bulk inserts, and build-fingerprint-keyed same-workspace `local_facts` reuse are proved by production-seam tests asserting the fast path executes on real `pipeline::build` output without silent slow-path fallback.'
  - 'INV-PERF-LINT-ZERO-FALSE-POSITIVES: Every new `.acdd/lint/rules.yaml` performance and correctness guard ships with `acdd lint eval` fail/pass/skip fixtures and produces 0 errors and 0 warnings across `contextunity-acdd`.'
acceptance_criteria:
  - 'AC-1: `LinkerInterner` is instrumented before the first profiler mark (`L5`), one user-approved baseline profile (`ACDD_PROFILE_LINKER=1` + `perf record -g`) empirically orders `W3`/`W4`, dead duplicate `.then_with(|| left.2.cmp(&right.2))` in `db/commitments/coverage_leaves.rs:16-17` (`left.1` is already `span`) is removed (`R3`), double `PRAGMA journal_mode = DELETE` across `writer/mod.rs:526` and `pipeline_session.rs:85` and `docs/architecture/performance.md` WAL/DELETE drift are reconciled, and `writer/mod.rs:532` timer labels accurately reflect `occurrences`.'
  - 'AC-2: Cold persist (`W1`, no schema bump) sorts `WITHOUT ROWID` `edges` (`B-P3`) and `shared_keys` (`B-P1`) by PK order with `debug_assert!` ordering checks, batches `persist_file_owners` and removes dead `ingest/mod.rs:399` `par_sort_unstable`, parallelizes `PreparedCoverage::new` + `PreparedGraph::new` via `rayon::join` with timing and parallel `dependencies` sort (`B-P4`, optional minor `without_phantom_rows` cleanup in `db/writer/graph_persistence/coverage.rs:26-45`), scales cold `sqlite_cache_size_kib` above the 32 MiB clamp (`P7`), and overlaps FTS5 digest with `CREATE INDEX` (`P3`) using `PRAGMA cache_spill = OFF` on `conn`, `busy_timeout`, and a single `BEGIN DEFERRED` snapshot transaction per FTS reader connection.'
  - 'AC-3: `W2a` consolidates cold `node_search` FTS5 to one segment proving `fts5_fastpath.rs` single-segment execution (`P2`) and defers `coverage_{expressions,evidence}` `UNIQUE` index creation with sorted cold dictionary IDs (`B-P2`, `P6`) verified by explicit cold-vs-delta `output_root` parity; `W2b` isolates `schema_version = 21` (with overlay invalidation check and `CHANGELOG.md` entry), drops `idx_coverage_external` (~4.9 MiB saved, `P5`) in favor of `coverage_language_counts` with verified count semantics, conditionally retires external/unresolved `dependencies` rows (`P4`, ~9 MiB) ONLY if blueprint verification proves `dependencies.kind` and `ordinal` (PK `(owner_id, ordinal)`) are derivable from `resolution_coverage ⨝ coverage_expressions` (otherwise drops `P4` cleanly), and adds a deterministic `WITHOUT ROWID` PK-order contract test in `tests/core/compact_schema.rs`.'
  - 'AC-4: Rust linker throughput (`W3a` + `W3b`) deletes `ReceiverHint::CallResult { callee: "value:{json}" }` (`strip_prefix("value:")` in `call_result_hints.rs:90`), widens `call_result_hints.rs:61` beyond `ValueExpr::Call`, updates `linker/rust/receiver_fallback.rs:21` and `linker/rust/trait_object_calls.rs:317` (keeping `macro_invocation` unchanged), evaluates `call_result_hints` in parallel using existing `ReceiverHint::TypedCallResult` (`L1`), replaces linear `languages::by_id` scans and memoizes `resolve_symbol` (`L3`), introduces one shared budget-gated predicate in `crates/acdd-core/src/platform/sys.rs` governing the 5 intermediate `trim_allocator()` sites and `GraphPart::Packed` (`L4`, `B-L3`) while keeping final post-build `db/writer/mod.rs:498` unconditional (removing triple `Arc<str>` interning and `clear_pools()` churn), eliminates `RustForwarding` double resolution / `use super::*` copying (`L2`), and parallelizes `RustForwarding`, `RustMembers`, `LinkerInterner` (deterministic file-order merge), and `semantic_context::Context` (`B-L2`) with `output_root` parity.'
  - 'AC-5: Extraction CPU (`W4`) removes `O(chain^2)` `.parent()` walks and `serde_json::to_string` on chained calls (`E1`), reuses the visitor `ancestors` stack in `collector.rs` (`E2`), caches `node.kind()` and stops broadcasting every node to all open frames in `ast/visitor/mod.rs` (`E3`), stamps file-local macro expansions at extraction time so `project_cross_module_macros` skips non-cross-module files without double `local_facts` writes (`R2`), and accounts explicitly for `INDEX_SEMANTICS_VERSION` (`models/types.rs`) / `build.rs` digest coverage.'
  - 'AC-6: Cold pipeline (`W5`) overlaps graph-independent persistence (`files`, `shared_*`, `doc_sections`, FTS5) concurrently with `link` by borrowing `&streamed.catalog.files` read-only and keeping `nodes` insertion + `NodeDomain` hashing post-link (`P1`, ~90% overlap without `UPDATE nodes` surgery) with post-`W5` peak-RSS re-check; `W6a` adds build-fingerprint-keyed same-workspace `local_facts` reuse (`R1`) and audits/shards `ValueFlowIndex::build_parallel` (`B-L1`) strictly where language-hook purity and `output_root` parity are proved.'
  - 'AC-7: Concrete `.acdd/lint/rules.yaml` rules enforce (1) duplicate `.then_with` (`kind: ast_pattern`: `$CHAIN.then_with($CMP).then_with($CMP)`, 0 FP across 122 calls), (2) `serde_json::{from_str,to_string,from_slice,to_vec}` ban in `crates/acdd-index/src/linker/**` and `crates/acdd-index/src/languages/programming/**` (0 FP after `L1`), (3) `.parent()` guard scoped strictly to `crates/acdd-index/src/languages/programming/rust/**` extending/complementing existing `PERF-AST-NO-CTX-NODE-PARENT` (`docs/architecture/performance.md:457`), and (4) `kind: table_single_writer` confining `shared_keys`, `edges`, `resolution_coverage`, `dependencies` mutations + `trim_allocator()` sites; all rules pass `acdd lint eval` with 0 errors and 0 warnings on `contextunity-acdd`.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# PF-009: Cold-build throughput architecture, storage diet (`schema_version = 21`), memory-safe trim audit, and performance/correctness lint guards

Joint cold-build audit on `dev @ 6173296ff` (Gemini Carbon + Claude Fable) measured a release cold `acdd build` of **`9.58s`** (`schema_version = 20`, `1,616` files, `46,374` nodes, `164,908` edges, **`177 MiB`** SQLite DB) vs. post-`PF-008` `9.28s` (`schema 18`), `LN-008` `9.57s`, `LS-014` `9.35s`, `LS-013` `9.87s`, and Commerce (`4,276` files) `11.29s` (`link_ms: 2.47s`). Debug `persist_ms` (`3.90s`) nearly equals release (`3.82s`) because `Cargo.toml:161-162` sets `[profile.dev.package."*"] opt-level = 3`. **Static pre-`W0` estimates** project first cold build at **`~4.3–5.0s`** (`<4s` only if `B-L1` value-flow sharding proves deterministic; repeat cold builds save an estimated **`~1.2s`** via `R1`; `E1–E3` statically account for `~6–12s` of `22.8s` extraction CPU) — all estimates will be calibrated empirically by the `W0` baseline profile before `W3`/`W4` execution order is finalized.

## Consolidated Audit Findings (Carbon + Fable)

### Storage Footprint Breakdown (`177 MiB` DB, `dbstat`)
No single table dominates; **54% (`~95 MiB`) is graph bookkeeping**:
- `resolution_coverage` + dictionaries: `32 MiB`; `edges` + `occurrences`: `27 MiB`; `shared_*`: `22 MiB`; `dependencies`: `15 MiB`.
- Remaining: `nodes`: `23.5 MiB`; `local_facts`: `21 MiB`; FTS5: `12 MiB`.
- Primary bloat driver: **`175,816` external references** are duplicated three times across `resolution_coverage`, partial index `idx_coverage_external` (`4.9 MiB`), and `dependencies` (`107k` of `165k` rows have `target_hash NULL` + full symbol text, `~9 MiB`).

### Regressions & Bottlenecks Reconciled Across Both Audits

| ID | Source | Location | Mechanism & Cross-Audit Clarification | Target Wave |
| :--- | :--- | :--- | :--- | :--- |
| **`R1`** | Carbon + Fable | `pipeline/cold_extraction.rs`, `pipeline/cold.rs`, `db/reader/linked_facts.rs` | `PF-007` (`bf165d67a`) retired `~/.cache/contextunity-acdd/extractions` without same-workspace `local_facts` reuse (`linked_facts_hits` only counts linked workspaces; `+1.25–1.35s` on repeat `acdd build`). **Fable nuance**: cache key must include build-fingerprint so dev binaries never reuse stale facts. | W6a |
| **`R2`** | Carbon + Fable | `languages/programming/rust/macros/mod.rs:517-558`, `languages/programming/rust/mod.rs:441-444`, `db/writer/mod.rs:155-217` | `project_cross_module_macros` iterates all 1,616 files allocating `json!`, stamps file-local macro expansions post-extraction (`rust/mod.rs:441-444` leaves an empty stamp), and forces double `local_facts` writes. **Fable nuance**: `restore_payload_ms` (`10.7 -> 224–285 ms`) is summed inside `into_par_iter` (CPU, ~20–50 ms wall), but root cause is confirmed. | W4 |
| **`R3`** | Carbon + Fable | `db/commitments/coverage_leaves.rs:16-17`, `db/writer/graph_persistence/coverage.rs:26-45` | `LS-015` (`16a749c16` / `5d10d717b`) widened `resolution_coverage` PK to 7 cols with `span`. `cmp_coverage_prefix` takes `(line, span, expression, status, evidence)`: `left.1` IS ALREADY `span`, so line 17 is simply a dead duplicate `left.2` (`expression`) comparator (not a missing-`span` bug). `without_phantom_rows` lives at `db/writer/graph_persistence/coverage.rs:26-45` (optional minor cleanup in `W1`). | W0 / W1 |
| **Doc / Timer** | Carbon | `docs/architecture/performance.md:166,336`, `db/writer/mod.rs:526,532`, `db/writer/pipeline_session.rs:85` | `performance.md` claims cold builds restore `journal_mode = WAL`, while `writer/mod.rs:526` and `pipeline_session.rs:85` execute `PRAGMA journal_mode = DELETE` twice; `writer/mod.rs:532` mislabels `graph_timings.occurrences` as `"occurrences_and_dependencies"`. | W0 |
| **`B-P1`** | Carbon + Fable | `db/writer/dictionary.rs:80-178`, `db/writer/ingest/mod.rs:399` | `shared_keys` writes random-hash `WITHOUT ROWID` PK in first-seen order; dual `Arc<str>` caches; `persist_file_owners` drains per file; `par_sort_unstable` at `ingest/mod.rs:399` is dead. **Fable nuance**: `SqlValue` is not heap-boxed (negligible). | W1 |
| **`B-P2`** | Carbon + Fable | `db/writer/seal.rs`, `db/writer/batch.rs`, `db/writer/dictionary.rs` | Inline `UNIQUE` on `coverage_expressions` and `coverage_evidence` maintained live during unsorted inserts (`281 ms` on 130k rows; minor on 46k `nodes`). | W2a |
| **`B-P3`** | Carbon + Fable | `db/writer/graph_persistence/mod.rs:424-455` | Cold `persist_unique_edges_phase` inserts 133k rows in random `src_hash` order into `WITHOUT ROWID` `edges` (delta branch sorts; static est. `~-100 ms`). | W1 |
| **`B-P4`** | Carbon + Fable | `db/writer/mod.rs:434-435`, `db/writer/graph_persistence/mod.rs:242` | Sequential untimed `PreparedCoverage::new` + `PreparedGraph::new`; serial `dependencies.sort_unstable()` with string comparisons. **Fable nuance**: `MAX_MULTI_VALUE_BATCH_ROWS = 500` is not a bottleneck. | W1 |
| **`P1`** | Fable | `pipeline/cold.rs:274-302`, `db/writer/ingest/`, `db/writer/node_domain.rs`, `db/writer/entrypoints.rs` | `files`, `shared_*`, `doc_sections`, and both FTS5 tables do not depend on graph linking; borrowing `&streamed.catalog.files` read-only and keeping `nodes` insertion + `NodeDomain` hashing post-link achieves ~90% overlap without `UPDATE nodes` surgery (static est. `-0.9..1.2s` wall). | W5 |
| **`P2`** | Fable | `db/commitments/fts5_fastpath.rs:371-372,840`, `db/writer/ingest/node_search.rs`, `db/writer/seal.rs` | Default FTS5 config produces 11 segments across 4 levels in `node_search`, forcing slow-path per-(term, doc) HashSet dedup and full serial posting re-sort (static est. `-150..250 ms`). | W2a |
| **`P3`** | Fable | `db/writer/mod.rs:512-515`, `db/commitments/snapshot.rs` | FTS5 digest (`334 ms`) runs after `CREATE INDEX` (`474 ms`) despite reading on separate connections; overlap requires `PRAGMA cache_spill = OFF` on `conn`, `busy_timeout`, and a single `BEGIN DEFERRED` snapshot transaction per FTS reader connection (static est. `-300 ms`). | W1 |
| **`P4`** | Fable | `db/writer/graph_persistence/mod.rs:199-209`, 5 readers (`boundary.rs`, `lint/types`, `unused_public_api`, `dead_tails/reachability`, `duplicates/provenance`) | 107k of 165k `dependencies` rows are external/unresolved (`target_hash NULL` + symbol text, `~9 MiB`). **Conditional**: `dependencies` has `kind` and `ordinal` (PK `(owner_id, ordinal)`) which `resolution_coverage` lacks — proceed only if blueprint verification proves `kind`/`ordinal` derivability, else drop `P4` and keep `P5`. | W2b (conditional) |
| **`P5`** | Fable | `db/schema.rs:213`, `db/reader/search.rs:196,365` | `idx_coverage_external` (`175k` entries, `4.9 MiB`) serves only overview `count(*)`; replaceable by `coverage_language_counts` once language-less row semantics match (static est. `-50 ms`, `-5 MiB`). | W2b |
| **`P6`** | Fable | `db/writer/dictionary.rs:180-218`, `db/commitments/domain_leaves.rs` | Assigning cold dictionary IDs in sorted text order makes both `UNIQUE` index creation and `resolution_coverage` writes sequential; requires explicit cold-vs-delta `output_root` parity proof (static est. `-100..150 ms`). | W2a |
| **`P7`** | Fable + Carbon | `db/writer/mod.rs:86-89` | `sqlite_cache_size_kib` clamped to `32 MiB` (`1,024` 32-KiB pages) on a `177 MiB` DB (static est. `-50..150 ms`). | W1 |
| **`B-L1`** | Carbon + Fable | `linker/value_flow/initialize.rs:98-102,121-150` | `ValueFlowIndex::build_parallel` is >85% single-threaded (`121-150`, up to 8 Gauss-Seidel rounds). **Fable nuance**: naive `par_iter` breaks determinism; requires per-file sharding audit + `output_root` parity test. | W6a |
| **`B-L2`** | Carbon + Fable | `linker/rust/`, `linker/mod.rs`, `linker/semantic_context/`, `interner.rs`, `linker/model/`, `linker/resolution/mod.rs` | `RustForwarding::build`, `RustMembers::build`, `LinkerInterner`, and `semantic_context::Context::build` are single-threaded. **Fable nuance**: `SymbolId` is a dense first-seen sort key, so parallel interning requires deterministic file-order merge. | W3b |
| **`B-L3`** | Carbon + Fable | `linker/mod.rs`, `crates/acdd-core/src/platform/sys.rs` | Redundant `GraphPart::Packed` Zstd compress/decompress + triple `Arc<str>` interning + `clear_pools()`. **Fable nuance**: always triggered for Rust because `occurrences.is_some()` is always `true`; share budget-gated predicate with `L4`. | W3a |
| **`L1`** | Fable | `languages/programming/rust/mod.rs:179-182`, `linker/value_flow/call_result_hints.rs:20-48,61,90-100`, `linker/rust/receiver_fallback.rs:21`, `linker/rust/trait_object_calls.rs:317` | Receiver hints serialized to JSON (`"value:{json}"`) during extraction and parsed serially in linker per reference; delete `ReceiverHint::CallResult { callee: "value:{json}" }` (`strip_prefix("value:")`), widen `call_result_hints.rs:61` beyond `ValueExpr::Call`, keep `macro_invocation` unchanged, and use existing `ReceiverHint::TypedCallResult` (static est. `-300..900 ms`). | W3a |
| **`L2`** | Fable | `linker/rust/forwarding/mod.rs:169-210,490-565` | Every visible module name resolved twice; `use super::*` copies parent names (static est. `-200..600 ms`; needs `output_root` parity test). | W3b |
| **`L3`** | Fable | `linker/semantic_context/symbol_resolution.rs:13-26`, `languages/mod.rs:86-88` | `languages::by_id` linear string scan across 147 linker call sites; `resolve_symbol` unmemoized (static est. `-100..300 ms`). | W3a |
| **`L4`** | Fable + User | **6** `trim_allocator()` sites: `linker/mod.rs:837,859,881`, `pipeline/cold.rs:281`, `pipeline/cold_extraction.rs:251`, `db/writer/mod.rs:498` | Six `trim_allocator()` sites (`linker/mod.rs:881` is NOT back-to-back with `cold.rs:281` — `merge_compact_graph_parts` runs between them). Gate the 5 intermediate trims via ONE shared budget-gated predicate in `crates/acdd-core/src/platform/sys.rs` (shared with `B-L3`), keep final post-build `db/writer/mod.rs:498` unconditional, and verify peak RSS + re-check after `W5`. | W3a |
| **`L5`** | Fable | `linker/mod.rs:399-406` | `LinkerInterner` runs before the first profiler mark, leaving interning invisible to `ACDD_PROFILE_LINKER=1`. | W0 |
| **`E1`** | Fable | `languages/programming/rust/mod.rs:139-202`, `languages/programming/rust/value_flow/macros.rs:459-501` | Each chained call performs two root-ward walks (`O(chain^2)` — in `tree-sitter 0.22.6`, `.parent()` descends from root) plus `serde_json::to_string` (static est. `2–6s` CPU). | W4 |
| **`E2`** | Fable | `languages/programming/rust/value_flow/collector.rs:42-48,766-794` | Four `.parent()` chains per declaration frame even though the visitor already tracks `ancestors` (static est. `0.5–2s` CPU). | W4 |
| **`E3`** | Fable | `ast/visitor/mod.rs:386-392` | Every AST node broadcasts to all open frames; `node.kind()` recomputed 3+2 times (static est. `1–2.5s` CPU). | W4 |

## Wave DAG Overview

```text
W0: w0-profile-instrumentation-and-correctness-fixes (L5, R3 dead duplicate, WAL/DELETE doc & timer fix)
 ├──► W1: w1-persist-ordering-cache-and-parallel-prep (B-P3, B-P1, B-P4, P7, P3) [no schema bump]
 │     └──► W2a: w2a-fts5-single-segment-and-sorted-dictionaries (P2, B-P2, P6 + cold/delta parity)
 │           └──► W2b: w2b-schema-v21-external-deps-and-index-diet (schema 21, conditional P4, P5)
 └──► W3a: w3a-typed-call-hints-lang-lookup-and-memory-trim (L1, L3, L4 6-site RSS predicate, B-L3)
       └──► W3b: w3b-forwarding-dedup-and-parallel-linker-builders (L2, B-L2 + output_root parity)
             └──► W4: w4-extract-cpu-and-macro-stamp-elimination (E1, E2, E3, R2)
                   └──► W5: w5-overlap-persist-with-link (P1; depends on W2b + W3b + W4)
                         ├──► W6a: w6a-local-facts-reuse-and-value-flow-sharding (R1, B-L1)
                         └──► W6b: w6b-perf-and-correctness-lint-guards (lint rules + performance.md)
```

## Tasks in this milestone

### task: w0-profile-instrumentation-and-correctness-fixes

```yaml
task_ref: w0-profile-instrumentation-and-correctness-fixes
target: "Instrument LinkerInterner (L5), run one user-approved baseline profile to order W3/W4, remove dead duplicate left.2 comparator in coverage_leaves.rs:16-17 (R3), and reconcile WAL/DELETE pragmas, performance.md, and occurrences timer label"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/db/commitments/coverage_leaves.rs
  - crates/acdd-index/src/db/writer/mod.rs
  - crates/acdd-index/src/db/writer/pipeline_session.rs
  - crates/acdd-index/src/linker/mod.rs
  - docs/architecture/performance.md
invariants:
  - 'INV-SINGLE-OWNER: Journal-mode restoration executes once through one canonical writer/session boundary and matches `docs/architecture/performance.md`.'
acceptance_criteria:
  - 'AC-1: `LinkerInterner` timing is captured inside `ACDD_PROFILE_LINKER=1` (`linker/mod.rs:399-406`); after explicit user approval for benchmarking, one `ACDD_PROFILE_LINKER=1` + `perf record -g` profile is recorded on blackboard to empirically calibrate `W3`/`W4`; dead duplicate `.then_with(|| left.2.cmp(&right.2))` in `coverage_leaves.rs:16-17` (`left.1` is already `span`) is removed (`R3`); duplicate `PRAGMA journal_mode = DELETE` across `writer/mod.rs:526` and `pipeline_session.rs:85` is deduplicated and documented accurately in `docs/architecture/performance.md`; and `writer/mod.rs:532` labels `graph_timings.occurrences` accurately.'
status: planned
subtasks:
  - subtask_ref: instrument-linker-interner-and-baseline-profile
    title: "Add LinkerInterner profiler mark in linker/mod.rs and record user-approved baseline profile (ACDD_PROFILE_LINKER=1 + perf record -g)"
  - subtask_ref: remove-dead-duplicate-coverage-comparator
    title: "Remove dead duplicate left.2 (expression) .then_with line in coverage_leaves.rs:16-17"
  - subtask_ref: reconcile-journal-mode-pragma-and-timer-label
    title: "Deduplicate PRAGMA journal_mode = DELETE between writer/mod.rs and pipeline_session.rs, fix occurrences timer label, and align docs/architecture/performance.md"
```

### task: w1-persist-ordering-cache-and-parallel-prep

```yaml
task_ref: w1-persist-ordering-cache-and-parallel-prep
target: "Eliminate random-order WITHOUT ROWID cold inserts with debug_assert! guards (B-P3, B-P1), parallelize PreparedCoverage/PreparedGraph and dependencies sorting (B-P4), scale SQLite cold cache size (P7), and overlap FTS5 digest with CREATE INDEX under cache_spill=OFF and BEGIN DEFERRED snapshot guards (P3)"
contract_revision: 1
depends_on:
  - w0-profile-instrumentation-and-correctness-fixes
tags:
  - default
scope:
  - crates/acdd-index/src/db/writer/mod.rs
  - crates/acdd-index/src/db/writer/dictionary.rs
  - crates/acdd-index/src/db/writer/ingest/mod.rs
  - crates/acdd-index/src/db/writer/graph_persistence/mod.rs
  - crates/acdd-index/src/db/writer/graph_persistence/coverage.rs
  - crates/acdd-index/src/db/commitments/fts5_fastpath.rs
  - crates/acdd-index/src/db/commitments/snapshot.rs
  - tests/core/storage_batches/
  - tests/core/database_guard.rs
invariants:
  - 'INV-SINGLE-OWNER: Dictionary key sorting, edge PK ordering, and cache sizing remain confined to `dictionary.rs`, `graph_persistence/mod.rs`, and `writer/mod.rs`.'
  - 'INV-NON-FALLBACK-FAST-PATH: Overlapping FTS5 digest with `CREATE INDEX` sets `PRAGMA cache_spill = OFF` on `conn`, configures `busy_timeout`, and opens a single `BEGIN DEFERRED` snapshot transaction per FTS reader connection, verified under rollback-journal contention tests.'
acceptance_criteria:
  - 'AC-2: Cold `persist_unique_edges_phase` (`graph_persistence/mod.rs:424-455`) sorts edges in `WITHOUT ROWID` PK order with `debug_assert!` ordering check; `shared_keys` flushes in sorted `key_hash` PK order (`dictionary.rs:80-178`) with unified `Arc<str>` caching, batched `persist_file_owners`, and dead `ingest/mod.rs:399` `par_sort_unstable` removed; `PreparedCoverage::new` and `PreparedGraph::new` (`writer/mod.rs:434-435`) run via `rayon::join` with timing, parallel `dependencies` sorting (`graph_persistence/mod.rs:242`), and optional minor `without_phantom_rows` cleanup (`coverage.rs:26-45`); cold `sqlite_cache_size_kib` scales above 32 MiB within memory budget (`writer/mod.rs:86-89`); and FTS5 digest overlaps `CREATE INDEX` (`writer/mod.rs:512-515`, `snapshot.rs`) under `PRAGMA cache_spill = OFF`, `busy_timeout`, and single `BEGIN DEFERRED` reader snapshots.'
status: planned
subtasks:
  - subtask_ref: sort-cold-edges-and-shared-keys-flush
    title: "Sort cold persist_unique_edges_phase and shared_keys flushes in WITHOUT ROWID PK order with debug_assert! checks, unify Arc<str> cache, batch persist_file_owners, and remove dead par_sort_unstable"
  - subtask_ref: parallel-prepared-graph-coverage-and-cache-sizing
    title: "Run PreparedCoverage::new and PreparedGraph::new via rayon::join with timing, parallelize dependencies sort, evaluate optional without_phantom_rows cleanup in coverage.rs, and scale cold sqlite_cache_size_kib"
  - subtask_ref: overlap-fts5-digest-with-create-index
    title: "Overlap FTS5 digest generation with CREATE INDEX using PRAGMA cache_spill = OFF on conn, busy_timeout, and single BEGIN DEFERRED snapshot transactions per reader connection"
```

### task: w2a-fts5-single-segment-and-sorted-dictionaries

```yaml
task_ref: w2a-fts5-single-segment-and-sorted-dictionaries
target: "Consolidate cold node_search FTS5 to one segment proving single-segment fast-path execution (P2) and defer coverage_{expressions,evidence} UNIQUE index creation with sorted cold dictionary IDs verified by cold-vs-delta output_root parity (B-P2, P6)"
contract_revision: 1
depends_on:
  - w1-persist-ordering-cache-and-parallel-prep
tags:
  - default
scope:
  - crates/acdd-index/src/db/schema.rs
  - crates/acdd-index/src/db/writer/mod.rs
  - crates/acdd-index/src/db/writer/dictionary.rs
  - crates/acdd-index/src/db/writer/seal.rs
  - crates/acdd-index/src/db/writer/batch.rs
  - crates/acdd-index/src/db/writer/ingest/node_search.rs
  - crates/acdd-index/src/db/commitments/fts5_fastpath.rs
  - crates/acdd-index/src/db/commitments/domain_leaves.rs
  - crates/acdd-index/src/db/commitments/tests.rs
  - tests/commitment_integrity/disk_index.rs
  - tests/commitment_integrity/parallel_sealing.rs
  - tests/core/build_query_roundtrip.rs
invariants:
  - 'INV-NON-FALLBACK-FAST-PATH: Production-seam test over real `pipeline::build` output asserts `node_search` has 1 FTS5 segment and executes `fts5_fastpath.rs` single-segment digest without HashSet dedup fallback.'
  - 'INV-DETERMINISTIC-INDEX-PARITY: Cold builds with sorted dictionary IDs (`P6`) and subsequent delta updates produce bit-for-bit identical `output_root`.'
acceptance_criteria:
  - 'AC-3: Cold `node_search` FTS5 builds a single segment (`hashsize` / `optimize`) proving the `fts5_fastpath.rs` fast path (`P2`); cold `coverage_expressions` and `coverage_evidence` defer `UNIQUE` index creation until after sorted-text ID assignment (`B-P2`, `P6`, updating first-seen order tests); and `tests/commitment_integrity/disk_index.rs` proves cold-vs-delta `output_root` parity.'
status: planned
subtasks:
  - subtask_ref: single-segment-fts5-and-fastpath-proof
    title: "Consolidate cold node_search FTS5 to one segment and add non-fallback fast-path production-seam test"
  - subtask_ref: deferred-unique-sorted-dictionary-ids-and-parity
    title: "Defer coverage_{expressions,evidence} UNIQUE index creation, assign cold dictionary IDs in sorted text order, and prove cold-vs-delta output_root parity"
```

### task: w2b-schema-v21-external-deps-and-index-diet

```yaml
task_ref: w2b-schema-v21-external-deps-and-index-diet
target: "Isolate schema_version = 21 bump with overlay invalidation check, drop idx_coverage_external in favor of coverage_language_counts (P5), conditionally derive external dependencies view if kind/ordinal derivability holds (P4), and add WITHOUT ROWID PK-order contract test"
contract_revision: 1
depends_on:
  - w2a-fts5-single-segment-and-sorted-dictionaries
tags:
  - default
scope:
  - crates/acdd-core/src/config/constants.rs
  - crates/acdd-index/src/db/schema.rs
  - crates/acdd-index/src/db/writer/graph_persistence/mod.rs
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/analyze/boundary.rs
  - crates/acdd-index/src/db/lint/types/mod.rs
  - crates/acdd-index/src/db/lint/hygiene/unused_public_api/mod.rs
  - crates/acdd-index/src/db/traversal/dead_tails/reachability.rs
  - crates/acdd-index/src/db/traversal/duplicates/provenance.rs
  - tests/core/compact_schema.rs
  - tests/core/arch_lint/registry_and_examples.rs
  - tests/languages/features.rs
  - tests/languages/profiles/forwarding/mod.rs
  - tests/framework_manifests/finite_operations/support.rs
  - tests/query_context/diagnostics_and_source/overview_and_pagerank.rs
  - tests/query_context/impact_context.rs
  - CHANGELOG.md
invariants:
  - 'INV-SINGLE-OWNER: If `P4` passes blueprint derivability verification, external/unresolved dependency reads across all 5 consumers share one canonical view/reader seam backed by `resolution_coverage ⨝ coverage_expressions`.'
acceptance_criteria:
  - 'AC-3: `schema_version` increments cleanly from `20` to `21` (with worktree overlay invalidation verified and `CHANGELOG.md` updated); `idx_coverage_external` is dropped with `db/reader/search.rs:196,365` served from `coverage_language_counts` after verifying exact count semantics including language-less rows (`P5`); `P4` executes ONLY if blueprint verification proves `dependencies.kind` and `ordinal` (PK `(owner_id, ordinal)`) are derivable from `resolution_coverage ⨝ coverage_expressions` across all 5 readers (`boundary.rs`, `lint/types/mod.rs`, `unused_public_api/mod.rs`, `dead_tails/reachability.rs`, `duplicates/provenance.rs`), otherwise `P4` is dropped cleanly while keeping `P5`; and `tests/core/compact_schema.rs` enforces deterministic `WITHOUT ROWID` PK-order bulk-insert contracts.'
status: planned
subtasks:
  - subtask_ref: schema-v21-bump-and-drop-idx-coverage-external
    title: "Bump schema_version to 21 with overlay invalidation check, drop idx_coverage_external in favor of coverage_language_counts (P5), and update CHANGELOG.md"
  - subtask_ref: conditional-p4-external-dependencies-and-compact-schema-guard
    title: "Verify P4 kind/ordinal derivability (migrate 5 readers if proved, else document drop) and add WITHOUT ROWID PK-order contract test in tests/core/compact_schema.rs"
```

### task: w3a-typed-call-hints-lang-lookup-and-memory-trim

```yaml
task_ref: w3a-typed-call-hints-lang-lookup-and-memory-trim
target: "Retire JSON call-result receiver hints for existing ReceiverHint::TypedCallResult with parallel evaluation (L1), replace linear languages::by_id + memoize resolve_symbol (L3), and unify intermediate trim_allocator() (5 of 6 sites) and GraphPart::Packed (B-L3) behind one shared budget-gated predicate in sys.rs (L4)"
contract_revision: 1
depends_on:
  - w0-profile-instrumentation-and-correctness-fixes
tags:
  - default
scope:
  - crates/acdd-core/src/platform/sys.rs
  - crates/acdd-index/src/languages/mod.rs
  - crates/acdd-index/src/languages/programming/rust/mod.rs
  - crates/acdd-index/src/linker/mod.rs
  - crates/acdd-index/src/linker/model/compact.rs
  - crates/acdd-index/src/linker/resolution/mod.rs
  - crates/acdd-index/src/linker/rust/receiver_fallback.rs
  - crates/acdd-index/src/linker/rust/trait_object_calls.rs
  - crates/acdd-index/src/linker/semantic_context/context.rs
  - crates/acdd-index/src/linker/semantic_context/preparation.rs
  - crates/acdd-index/src/linker/semantic_context/symbol_resolution.rs
  - crates/acdd-index/src/linker/value_flow/call_result_hints.rs
  - crates/acdd-index/src/linker/value_flow/initialize.rs
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/pipeline/cold.rs
  - crates/acdd-index/src/pipeline/cold_extraction.rs
  - crates/acdd-index/src/semantic/types/
  - crates/acdd-index/src/typed_facts/
  - tests/linker/optimizations.rs
  - tests/core/platform_memory.rs
invariants:
  - 'INV-SINGLE-OWNER: Call-result receiver hints use the existing `ReceiverHint::TypedCallResult` variant directly with zero JSON string round-tripping (`ReceiverHint::CallResult { callee: "value:{json}" }` deleted).'
  - 'INV-MEMORY-BUDGET-SAFE-TRIM: One shared budget-gated predicate in `crates/acdd-core/src/platform/sys.rs` gates all 5 intermediate `trim_allocator()` sites (`linker/mod.rs:837,859,881`, `cold.rs:281`, `cold_extraction.rs:251`) and `GraphPart::Packed` (`B-L3`), while keeping final post-build `db/writer/mod.rs:498` unconditional.'
acceptance_criteria:
  - 'AC-4: `ReceiverHint::CallResult { callee: "value:{json}" }` (`strip_prefix("value:")` in `call_result_hints.rs:90`) is deleted, `call_result_hints.rs:61` is widened beyond `ValueExpr::Call`, `linker/rust/receiver_fallback.rs:21` and `linker/rust/trait_object_calls.rs:317` are updated (`macro_invocation` stays unchanged), `INDEX_SEMANTICS_VERSION` (`models/types.rs`) is bumped, and `call_result_hints` evaluates in parallel (`L1`); `languages::by_id` uses O(1) lookup and `resolve_symbol` is memoized (`L3`); one shared budget-gated predicate in `sys.rs` governs the 5 intermediate `trim_allocator()` sites and `GraphPart::Packed` (`L4`, `B-L3`) with peak-RSS measurement + unit tests in `tests/core/platform_memory.rs`, eliminating triple `Arc<str>` interning and `clear_pools()` churn while keeping `db/writer/mod.rs:498` unconditional.'
status: planned
subtasks:
  - subtask_ref: typed-call-result-hints-and-o1-lang-lookup
    title: "Delete value:{json} CallResult path, widen call_result_hints.rs:61, update receiver_fallback.rs and trait_object_calls.rs, parallelize call_result_hints (L1), replace linear languages::by_id, and memoize resolve_symbol (L3)"
  - subtask_ref: shared-memory-budget-predicate-for-trim-and-packing
    title: "Add shared budget-gated predicate in crates/acdd-core/src/platform/sys.rs for the 5 intermediate trim_allocator() sites and GraphPart::Packed (L4, B-L3), remove triple Arc<str> interning, and add RSS/predicate tests"
```

### task: w3b-forwarding-dedup-and-parallel-linker-builders

```yaml
task_ref: w3b-forwarding-dedup-and-parallel-linker-builders
target: "Eliminate RustForwarding double resolution and use super::* parent copying (L2) and parallelize RustForwarding, RustMembers, LinkerInterner (deterministic file-order merge), and semantic_context::Context (B-L2) with output_root parity"
contract_revision: 1
depends_on:
  - w3a-typed-call-hints-lang-lookup-and-memory-trim
tags:
  - default
scope:
  - crates/acdd-core/src/config/memory_budget.rs
  - crates/acdd-core/src/config/schema.rs
  - crates/acdd-core/src/platform/sys.rs
  - crates/acdd-index/src/interner.rs
  - crates/acdd-index/src/linker/mod.rs
  - crates/acdd-index/src/linker/model/
  - crates/acdd-index/src/linker/resolution/mod.rs
  - crates/acdd-index/src/linker/rust/
  - crates/acdd-index/src/linker/semantic_context/
  - docs/reference/configuration.md
  - tests/core/platform_memory.rs
  - tests/linker/early_interning_and_compact_facts.rs
invariants:
  - 'INV-DETERMINISTIC-INDEX-PARITY: `RustForwarding` dedup (`L2`) and parallel `RustForwarding`/`RustMembers`/`LinkerInterner`/`semantic_context::Context` (`B-L2`) preserve dense first-seen file-order `SymbolId` sort keys and bit-for-bit `output_root` parity.'
acceptance_criteria:
  - 'AC-4: `linker/rust/forwarding/mod.rs:169-210,490-565` resolves each visible module name once without `use super::*` parent copying (`L2`); `RustForwarding::build`, `RustMembers::build`, `LinkerInterner` (parallel per-file extraction + deterministic file-order merge), and `semantic_context::Context::build` run in parallel (`B-L2`), verified by `output_root` parity tests in `tests/linker/early_interning_and_compact_facts.rs`.'
status: planned
subtasks:
  - subtask_ref: deduplicate-rust-forwarding-and-super-glob
    title: "Eliminate double module-name resolution and use super::* parent copying in linker/rust/forwarding/mod.rs (L2)"
  - subtask_ref: parallelize-linker-builders-with-file-order-merge
    title: "Parallelize RustForwarding, RustMembers, LinkerInterner (deterministic file-order merge), and semantic_context::Context (B-L2) with output_root parity tests"
```

### task: w4-extract-cpu-and-macro-stamp-elimination

```yaml
task_ref: w4-extract-cpu-and-macro-stamp-elimination
target: "Cut extraction CPU by removing O(chain^2) tree-sitter .parent() walks (E1, E2), visitor broadcast/kind recomputation (E3), and post-extraction macro re-stamping / double local_facts writes (R2)"
contract_revision: 1
depends_on:
  - w3b-forwarding-dedup-and-parallel-linker-builders
tags:
  - default
scope:
  - crates/acdd-index/src/languages/programming/rust/mod.rs
  - crates/acdd-index/src/languages/programming/rust/macros/mod.rs
  - crates/acdd-index/src/languages/programming/rust/value_flow/collector.rs
  - crates/acdd-index/src/languages/programming/rust/value_flow/macros.rs
  - crates/acdd-index/src/ast/visitor/mod.rs
  - crates/acdd-index/src/models/types.rs
  - tests/languages/rust/
  - tests/core/ast_contracts.rs
invariants:
  - 'INV-DETERMINISTIC-INDEX-PARITY: Ancestor-stack reuse, visitor dispatch specialization, and extraction-time macro stamping produce identical extracted nodes, edges, and macro expansions.'
acceptance_criteria:
  - 'AC-5: `languages/programming/rust/mod.rs:139-202` and `value_flow/macros.rs:459-501` eliminate `O(chain^2)` `.parent()` root-ward walks and `serde_json::to_string` on chained calls (`E1`); `value_flow/collector.rs:42-48,766-794` reads the visitor `ancestors` stack instead of 4 `.parent()` chains per declaration frame (`E2`); `ast/visitor/mod.rs:386-392` caches `node.kind()` once per node and stops broadcasting every node to all open frames (`E3`); `rust/mod.rs:441-444` stamps file-local macro expansions during extraction so `project_cross_module_macros` (`rust/macros/mod.rs:517-558`) skips files without cross-module invocations and eliminates double `local_facts` writes (`R2`); and `INDEX_SEMANTICS_VERSION` (`models/types.rs`) / `build.rs` digest coverage is explicitly updated/verified if extraction output format changes.'
status: planned
subtasks:
  - subtask_ref: eliminate-rust-extractor-parent-walks-and-json
    title: "Remove O(chain^2) .parent() traversals and serde_json::to_string in rust/mod.rs and value_flow/macros.rs (E1) and reuse ancestors stack in collector.rs (E2)"
  - subtask_ref: optimize-ast-visitor-dispatch-and-kind-cache
    title: "Cache node.kind() once per node and narrow open-frame dispatch in ast/visitor/mod.rs (E3)"
  - subtask_ref: stamp-local-macros-at-extraction-time
    title: "Stamp file-local macro expansions in rust/mod.rs:441-444, skip non-cross-module files in project_cross_module_macros (R2), and verify INDEX_SEMANTICS_VERSION / build.rs digest coverage"
```

### task: w5-overlap-persist-with-link

```yaml
task_ref: w5-overlap-persist-with-link
target: "Overlap graph-independent cold persistence (files, shared_*, doc_sections, FTS5) concurrently with link by borrowing &streamed.catalog.files read-only and keeping nodes insertion + NodeDomain hashing post-link (P1), with post-W5 peak-RSS re-check"
contract_revision: 1
depends_on:
  - w2b-schema-v21-external-deps-and-index-diet
  - w3b-forwarding-dedup-and-parallel-linker-builders
  - w4-extract-cpu-and-macro-stamp-elimination
tags:
  - default
scope:
  - crates/acdd-index/src/pipeline/cold.rs
  - crates/acdd-index/src/db/writer/mod.rs
  - crates/acdd-index/src/db/writer/entrypoints.rs
  - crates/acdd-index/src/db/writer/ingest/
  - crates/acdd-index/src/db/writer/node_domain.rs
  - tests/core/fact_persistence.rs
invariants:
  - 'INV-DETERMINISTIC-INDEX-PARITY: Overlapping graph-independent persistence with `link` yields identical SQLite rows, `nodes.details` for `handles` targets, `cold_ranks`, and `output_root`.'
  - 'INV-MEMORY-BUDGET-SAFE-TRIM: Peak RSS is re-checked after `W5` overlap to confirm concurrent persist + link stays within configured memory budgets.'
acceptance_criteria:
  - 'AC-6: `pipeline/cold.rs:274-302` borrows `&streamed.catalog.files` read-only to persist `files`, `shared_*`, `doc_sections`, and both FTS5 tables concurrently with `link`, keeping `nodes` insertion + `NodeDomain` hashing post-link (~90% overlap without `UPDATE nodes` surgery); `tests/core/fact_persistence.rs` verifies identical DB state and clean rollback on mid-link failure; and peak RSS is re-checked under the shared `sys.rs` budget predicate.'
status: planned
subtasks:
  - subtask_ref: split-graph-independent-and-post-link-persist
    title: "Borrow &streamed.catalog.files read-only to persist files, shared_*, doc_sections, and FTS5 concurrently with link while keeping nodes + NodeDomain hashing post-link"
  - subtask_ref: verify-overlap-parity-rollback-and-peak-rss
    title: "Add parity and mid-link rollback tests in tests/core/fact_persistence.rs and re-check peak RSS post-W5"
```

### task: w6a-local-facts-reuse-and-value-flow-sharding

```yaml
task_ref: w6a-local-facts-reuse-and-value-flow-sharding
target: "Restore build-fingerprint-keyed same-workspace local_facts reuse for repeat cold builds (R1) and audit/shard ValueFlowIndex::build_parallel per file with output_root determinism proof (B-L1)"
contract_revision: 1
depends_on:
  - w5-overlap-persist-with-link
tags:
  - default
scope:
  - crates/acdd-index/src/pipeline/cold.rs
  - crates/acdd-index/src/pipeline/cold_extraction.rs
  - crates/acdd-index/src/db/reader/linked_facts.rs
  - crates/acdd-index/src/linker/value_flow/initialize.rs
  - tests/linker/value_flow.rs
  - tests/core/delta_rollback.rs
invariants:
  - 'INV-NON-FALLBACK-FAST-PATH: Same-workspace `local_facts` reuse key includes build-fingerprint (binary/semantics/schema identity) so unchanged files hit cache on repeat `acdd build` while dev rebuilds always invalidate stale facts.'
  - 'INV-DETERMINISTIC-INDEX-PARITY: Any parallel sharding of `ValueFlowIndex::build_parallel` (`initialize.rs:121-150`) is gated by a language-hook purity audit and bit-for-bit `output_root` parity test against serial Gauss-Seidel execution.'
acceptance_criteria:
  - 'AC-6: Repeat cold `acdd build` reuses same-workspace `local_facts` keyed by file digest + build-fingerprint (`R1`, proved by fast-path hit test and fingerprint-invalidation test in `tests/core/delta_rollback.rs`); `ValueFlowIndex::build_parallel` language hooks are audited and parallelized per file only where deterministic (`B-L1`), verified by an `output_root` parity test in `tests/linker/value_flow.rs`.'
status: planned
subtasks:
  - subtask_ref: build-fingerprint-local-facts-reuse
    title: "Implement build-fingerprint-keyed same-workspace local_facts reuse across cold.rs, cold_extraction.rs, and linked_facts.rs with hit and invalidation tests (R1)"
  - subtask_ref: audit-and-shard-value-flow-initialize
    title: "Audit language hooks in ValueFlowIndex::build_parallel (initialize.rs:121-150), shard deterministic phases per file, and prove bit-for-bit output_root parity (B-L1)"
```

### task: w6b-perf-and-correctness-lint-guards

```yaml
task_ref: w6b-perf-and-correctness-lint-guards
target: "Author and validate concrete .acdd/lint/rules.yaml guards (duplicate .then_with, linker/extractor serde_json ban, Rust-scoped .parent() extending PERF-AST-NO-CTX-NODE-PARENT, table_single_writer for WITHOUT ROWID tables + trim_allocator) with 0 false positives, and finalize docs/architecture/performance.md"
contract_revision: 1
depends_on:
  - w5-overlap-persist-with-link
tags:
  - default
scope:
  - .acdd/lint/rules.yaml
  - tests/core/arch_lint/
  - docs/architecture/performance.md
invariants:
  - 'INV-PERF-LINT-ZERO-FALSE-POSITIVES: Every rule added in `.acdd/lint/rules.yaml` passes `acdd lint eval` on fail/pass/skip fixtures and reports 0 errors and 0 warnings across `contextunity-acdd`.'
acceptance_criteria:
  - 'AC-7: `.acdd/lint/rules.yaml` enforces (1) duplicate `.then_with` (`kind: ast_pattern`: `$CHAIN.then_with($CMP).then_with($CMP)`, 0 FP across 122 calls), (2) `serde_json::{from_str,to_string,from_slice,to_vec}` ban in `crates/acdd-index/src/linker/**` and `crates/acdd-index/src/languages/programming/**` (0 FP after `L1`), (3) `.parent()` guard scoped strictly to `crates/acdd-index/src/languages/programming/rust/**` extending/complementing existing `PERF-AST-NO-CTX-NODE-PARENT` (`docs/architecture/performance.md:457`), and (4) `kind: table_single_writer` confining `shared_keys`, `edges`, `resolution_coverage`, `dependencies` mutations + `trim_allocator()` sites; `acdd lint eval` and `acdd lint --categories all` pass with 0 errors and 0 warnings; and `docs/architecture/performance.md` records the post-`PF-009` architecture, shared memory-budget trim policy, and verified timings.'
status: planned
subtasks:
  - subtask_ref: author-perf-and-correctness-lint-rules
    title: "Add duplicate .then_with, linker/extractor serde_json ban, Rust-scoped .parent(), and table_single_writer rules to .acdd/lint/rules.yaml with fail/pass/skip eval fixtures"
  - subtask_ref: verify-zero-false-positives-and-update-perf-doc
    title: "Verify 0 errors / 0 warnings on contextunity-acdd via acdd lint eval + acdd lint --categories all and update docs/architecture/performance.md"
```
