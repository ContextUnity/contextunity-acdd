---
id: PF-013-overlay-cache-bounds-hygiene-and-delta-frontier-precision
title: "FS-agnostic overlay LRU cache bounds, single-pass compose, artifact hygiene, and delta frontier precision"
spec: contract
status: cancelled
cancellation_reason: "superseded by CODE-002"
depends_on:
  - PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db
guidance:
  hitl: pro
owners:
  - crates/acdd-index/src/db/facade/overlay.rs
  - crates/acdd-index/src/db/facade/overlay/
  - crates/acdd-index/src/pipeline/delta.rs
  - crates/acdd-index/src/pipeline/delta_frontiers/
  - crates/acdd-core/src/contracts/limits.rs
  - tests/query_context/
  - tests/incremental/
  - docs/runbooks/limits-and-freshness.md
  - ROADMAP.md
  - docs/milestones/PF-013-overlay-cache-bounds-hygiene-and-delta-frontier-precision.md
invariants:
  - 'INV-OVERLAY-CACHE-BOUNDED-FS-AGNOSTIC: Total retained `<overlay>.composed.sqlite` files under `.acdd/overlays/` are bounded by a centralized LRU cap (default `2`, skipping actively locked caches) on every filesystem without relying on CoW reflinks, and orphaned `.lint-report-*.json`, stale `.lock`, and dead worktree overlay artifacts are pruned safely.'
  - 'INV-OVERLAY-SINGLE-PASS-COMPOSE: Composing `<overlay>.composed.sqlite` transfers already-materialized delta rows from `overlay.sqlite` instead of decoding `local_facts` and re-running `persist_delta_files` from scratch, matches `primary_db` `page_size`, and preserves bit-identical `verify_delta_seal` and ADR 0008 Merkle parity.'
  - 'INV-DELTA-FRONTIER-PRECISION: Transitive `affected_owners` expansion in `compute_delta_frontiers` only invalidates owners genuinely dependent on changed symbols/contracts, never fanning out to ~90% of the repository on localized edits, while keeping 100% cold==delta Merkle parity.'
acceptance_criteria:
  - 'AC-1: GIVEN 4+ concurrent or historical linked-worktree overlays under `.acdd/overlays/` on any filesystem (including non-reflink ext4/tmpfs), WHEN a new `<overlay>.composed.sqlite` is published, THEN total idle `.composed.sqlite` files are evicted down to the configured LRU cap (never evicting an actively locked cache), and stale `*.composed.sqlite.lint-report-*.json` / orphan sidecars are pruned with zero impact on live overlays. Proof: overlay LRU eviction and orphan hygiene tests.'
  - 'AC-2: GIVEN an overlay delta rebuild in `apply_overlay_to_copy`, WHEN `overlay.sqlite` is composed onto the copy, THEN `persist_delta_files` is not executed twice for the same delta rows, `overlay.sqlite` uses the same `page_size` as `primary_db` (`32 KiB`), `inventory_snapshot` JSON is not redundantly duplicated on small deltas, and `commitments::verify` / `verify_delta_seal` match the single-pass baseline identically. Proof: overlay compose parity and timing/size assertions.'
  - 'AC-3: GIVEN a localized multi-file delta (comparable to the 70–72 changed-file worktree edits that previously fanned out to 1,472–1,481 / 1,651 owners = 89.2–89.7% and 53–54 MiB / 24.4 s rebuilds), WHEN `compute_delta_frontiers` runs, THEN unnecessary transitive fan-out is documented and eliminated (keeping genuine dependent owners invalidated), reducing both `overlay.sqlite` size and `apply_overlay_to_copy` latency significantly while maintaining bit-identical cold==delta Merkle roots. Proof: incremental frontier precision and cold==delta parity tests.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# PF-013: FS-agnostic overlay LRU cache bounds, single-pass compose, artifact hygiene, and delta frontier precision

## Context (empirical findings, 2026-12-26)

An empirical read-only benchmark against `.acdd/code-map.sqlite` (`163.28 MiB`, `32 KiB` pages, `1,651` files, `47,312` nodes, `136,660` edges) and live `.acdd/overlays/` (`1.5 GiB` total) rejected SQL `ATTACH` + `TEMP VIEW` two-layer read queries due to severe planner regressions (`WITH RECURSIVE` impact `1,336x–2,478x` slower, 4-view joins `8x` slower, FTS5 incompatible with views, BM25 IDF broken across layers).

The same investigation identified the real, **FS-agnostic** root causes behind overlay disk bloat and slow rebuilds:

1. **Unbounded `.composed.sqlite` accumulation (`163–170 MiB` each, `~995 MiB`+ active)** plus **`~609 MiB` of orphaned `.lint-report-*.json` / sidecar files** under `.acdd/overlays/`.
2. **Duplicate `persist_delta_files` work** (`overlay.rs:397` on write and `overlay.rs:671` on compose) plus `4 KiB` vs `32 KiB` page size mismatch and uncompressed `0.44 MiB` `inventory_snapshot` JSON inside even tiny `0.8 MiB` overlays (`55–56%` of total file size).
3. **Massive `affected_owners` fan-out (`compute_delta_frontiers` in `pipeline/delta.rs:438`)**: 70–72 changed files (`PF-012`, `LN-009`) expanded to **1,472–1,481 / 1,651 owners (`89.2–89.7%`)**, duplicating `96–100%` of all 5 graph/coverage tables (`~47 MiB` of `54 MiB` overlay) and driving **`24.4 s`** SQL-only `apply_overlay_to_copy` rebuilds.

*Note on future work*: A custom read-only **page-level CoW SQLite VFS** (`<overlay>.pages` sparse dirty-page patch over `mmap`'d `primary_db`) remains the preferred follow-up only if true zero-copy storage is still needed on non-reflink filesystems after `PF-013`.

## Tasks

### task: overlay-lru-and-artifact-hygiene

```yaml
task_ref: overlay-lru-and-artifact-hygiene
target: "Add a centralized FS-agnostic LRU eviction cap for .composed.sqlite caches (skipping actively locked entries) and prune orphaned lint-report/lock/dead-worktree overlay artifacts under .acdd/overlays/"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/limits.rs
  - crates/acdd-index/src/db/facade/overlay.rs
  - crates/acdd-index/src/db/facade/overlay/
  - tests/query_context/
invariants:
  - 'INV-OVERLAY-CACHE-BOUNDED-FS-AGNOSTIC: Idle `.composed.sqlite` files are evicted down to the configured LRU cap without breaking concurrent locked readers.'
acceptance_criteria:
  - 'AC-1: GIVEN multiple `.composed.sqlite` caches exceeding the LRU cap (with one locked by an active reader) and stale `.lint-report-*.json` / orphan sidecars, WHEN a new composed cache is published, THEN only idle oldest caches are evicted down to the cap and orphan sidecars are pruned cleanly.'
status: planned
subtasks:
  - subtask_ref: overlay-lru-cap-constant
    title: "Register default composed-overlay LRU cap in crates/acdd-core/src/contracts/limits.rs"
  - subtask_ref: overlay-lru-eviction-and-hygiene
    title: "Implement lock-safe LRU eviction and orphan lint-report/sidecar pruning in overlay cache publication"
  - subtask_ref: overlay-lru-tests
    title: "Add unit/integration tests covering LRU eviction order, locked-cache skip, and orphan cleanup"
```

- **Wave**: `0` | **Budget**: `~120` net production LOC.

### task: overlay-single-pass-compose

```yaml
task_ref: overlay-single-pass-compose
target: "Eliminate duplicate persist_delta_files in apply_overlay_to_copy by transferring pre-persisted delta rows from overlay.sqlite, match primary_db page_size, and trim redundant snapshot metadata overhead"
contract_revision: 1
depends_on:
  - overlay-lru-and-artifact-hygiene
tags:
  - default
scope:
  - crates/acdd-index/src/db/facade/overlay.rs
  - crates/acdd-index/src/db/facade/overlay/
  - tests/query_context/
invariants:
  - 'INV-OVERLAY-SINGLE-PASS-COMPOSE: Composed cache builds preserve exact verify_delta_seal and ADR 0008 parity without re-running persist_delta_files on decoded local_facts.'
acceptance_criteria:
  - 'AC-2: GIVEN an overlay.sqlite built by write_overlay_temp, WHEN apply_overlay_to_copy composes it onto the copy, THEN pre-persisted delta rows (nodes, files, doc_sections, FTS) are copied directly, overlay page_size matches primary_db, and verify_delta_seal / commitments::verify pass identically.'
status: planned
subtasks:
  - subtask_ref: reuse-persisted-delta-rows
    title: "Transfer persisted delta tables from ov instead of decoding local_facts and re-running persist_delta_files"
  - subtask_ref: align-overlay-page-size-and-metadata
    title: "Match overlay.sqlite page_size to primary_db and avoid redundant uncompressed inventory_snapshot storage"
  - subtask_ref: single-pass-compose-parity-tests
    title: "Verify cold==composed Merkle seal, FTS search parity, and skip-only overlay parity"
```

- **Wave**: `1` | **Budget**: `~140` net production LOC.

### task: delta-frontier-fanout-diagnosis-and-tightening

```yaml
task_ref: delta-frontier-fanout-diagnosis-and-tightening
target: "Diagnose and eliminate excessive transitive affected_owners fan-out in compute_delta_frontiers while keeping bit-identical cold==delta Merkle parity and updating limits-and-freshness docs"
contract_revision: 1
depends_on:
  - overlay-lru-and-artifact-hygiene
tags:
  - default
scope:
  - crates/acdd-index/src/pipeline/delta.rs
  - crates/acdd-index/src/pipeline/delta_frontiers/
  - tests/incremental/
  - docs/runbooks/limits-and-freshness.md
invariants:
  - 'INV-DELTA-FRONTIER-PRECISION: compute_delta_frontiers invalidates only genuinely dependent owners with zero false-negative Merkle drift against cold builds.'
acceptance_criteria:
  - 'AC-3: GIVEN realistic localized multi-file edits (incl. shared-module edits), WHEN compute_delta_frontiers computes affected_owners, THEN spurious repo-wide fan-out is removed and cold==delta Merkle parity holds across all incremental regression fixtures.'
status: planned
subtasks:
  - subtask_ref: diagnose-and-tighten-frontier-fanout
    title: "Trace and tighten the transitive expansion source causing ~90% affected_owners fan-out"
  - subtask_ref: frontier-precision-parity-tests
    title: "Add bounded affected_owners assertions and cold==delta Merkle parity tests"
  - subtask_ref: overlay-limits-runbook
    title: "Document overlay LRU cap, orphan pruning, and frontier diagnostics in docs/runbooks/limits-and-freshness.md"
```

- **Wave**: `1` | **Budget**: `~160` net production LOC.
