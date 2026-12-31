---
title: "ADR 0009: Incremental Delta and Transitive Relinking"
doc_type: adr
status: accepted
date: 2026-11-17
---

# ADR 0009: Incremental Delta and Transitive Relinking

## Status

Accepted.

## Context

Re-indexing an entire repository after editing a handful of files wastes CPU and I/O, while naively re-parsing only directly modified files leaves cross-file symbol edges, importer bindings, and reverse-dependency callers stale. Sequential Zstd hydration and repeated `json_each` SQLite frontier scans also bottleneck medium-to-large delta refreshes.

## Decision

### 1. Scoped Invalidation Perimeter & Transitive Export Dirtying

When files change or are deleted, the delta pipeline identifies a closed invalidation perimeter:

1. Directly modified or deleted files.
2. Files importing changed public symbols or module exports.
3. Reverse dependencies affected by signature, type, or export changes.

Unaffected files retain their cached nodes, edges, compressed `local_facts`, and leaf digests, while files inside the dirty perimeter are relinked selectively to match a fresh cold build identically.

### 2. Parallel `ExtractionCache` Delta, Batch Hydration & `TEMP TABLE` Frontier (`PF-002`)

Within [`delta_inner`](../../crates/acdd-code/src/pipeline/delta.rs), [`crates/acdd-code/src/store/writer/delta.rs`](../../crates/acdd-code/src/store/writer/delta.rs), and archived [PF-002](../specs/archive/PF-002-indexing-delta-and-query-acceleration.md):

- **Parallel extraction**: Modified files extract concurrently via Rayon directly from verified source files (`PF-007` retired the historical `ExtractionCache` disk mirror `ACDD-EXTRACTION-FACTS\0\x04` in favor of linked-workspace `local_facts` reuse and primary worktree delta overlays).
- **Batch Zstd hydration**: Persisted `local_facts.facts_blob` rows for transitive frontier neighbors are batch-fetched from SQLite and decoded/hydrated in parallel rather than row-by-row.
- **Connection-scoped `TEMP TABLE` frontier**: Read-side frontier lookups on the `admitted` snapshot connection in `delta_inner` populate in-memory `TEMP TABLE`s (`delta_modified_paths`, `delta_changed_resolution`, `delta_frontier_text`, `delta_frontier_text_2`, `delta_frontier_int`, toggling `PRAGMA query_only = OFF` strictly during temp-table writes via an RAII guard that unconditionally restores `PRAGMA query_only = ON` before `SELECT`s), while write-side delta persistence in `crates/acdd-code/src/store/writer/delta.rs` uses `changed_edge_keys` and `replaced_nodes` `TEMP TABLE`s without staging full catalog tables or repeating `json_each(?1)` frontier scans.

### 3. Linker Preparation and Hydration

At `PARALLEL_LINKER_PREP_MIN_NODES` (2,048 nodes), independent linker lookup and binding maps are prepared concurrently while retaining node order; at `PARALLEL_LINKER_PREP_MIN_FILES` (32 files), import normalization runs in parallel alongside namespace indexing. Documentation suffix lookup indexes only names in `wanted_suffixes`, collected from active document references and symbol claims. These thresholds do not change symbol assignment or emitted graph order.

Persisted node details retain bindings, rebindings, parameter types, signatures, and visibility for delta hydration and search. Flushed ingest batches release their detail buffers after insertion.

### 4. Atomic Delta Publication

Delta mutations commit in one fenced SQLite transaction and publish updated graph tables alongside the recomputed `acdd-owner-sha256-v2` Merkle `output_root`. Cached MCP readers observe the updated database identity on post-query verification and refresh automatically.

## Consequences

- Incremental delta updates maintain 100% `output_root` and graph-edge parity with full cold rebuilds.
- Parallel extraction, batch Zstd hydration, and `TEMP TABLE` frontier joins accelerate multi-file delta refreshes without compromising transactional isolation.

### 3. Primary-Anchored Linked-Worktree Delta Overlays (`PF-007`)

Linked Git worktrees detected via [`primary_worktree_root`](../../crates/acdd-core/src/git/mod.rs) do not create duplicate full `code-map.sqlite` files. Instead, `CodeMapStore::delta` persists changed/added/deleted file frontiers, `overlay_tombstones`, and transitively relinked rows in `<primary>/.acdd/overlays/<slug>-<hash>.sqlite` anchored to `overlay_meta.base_tree_oid` (the primary DB's `metadata.output_root`) via [`overlay_path_for_worktree`](../../crates/acdd-code/src/store/facade/overlay.rs).

- **Fail-closed anchor & missing-primary checks**: Missing primary `code-map.sqlite` returns `PRIMARY_INDEX_MISSING`; a rebuilt primary index advancing `output_root` triggers `OVERLAY_STALE_ANCHOR` rather than serving mixed-generation edges.
- **Read-only composition**: [`open_composed_readonly_locked`](../../crates/acdd-code/src/store/facade/overlay.rs) composes `base ∪ overlay − tombstones` into a generation-fenced composed cache through canonical `writer::delta` reuse (`INV-OVERLAY-TRANSITIVE-PARITY`).
- **Automatic pruning**: [`prune_stale_overlays_locked`](../../crates/acdd-code/src/store/facade/overlay.rs) removes orphaned overlays and composed caches under the primary `generation_lock` for worktrees no longer listed by [`list_owned_worktrees_info`](../../crates/acdd-core/src/git/mod.rs) (`INV-GIT-SINGLE-OWNER`).
