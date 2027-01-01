---
id: CODE-007-build-performance-stabilization-and-perf-guards
title: "Build performance stabilization, typed build telemetry, bulk schema/PK/commitment fast-paths, parallel value-flow wavefront, up-to-date/zero-recode reuse, and perf lint/corpus guards"
spec: contract
status: planned
track: code
binary: acdd-code
release: "v0.10"
supersedes: []
depends_on:
  - CODE-001-standalone-acdd-code-extraction-and-linter-unification
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/fs/atomic.rs
  - crates/acdd-core/src/fs/confined_dir.rs
  - crates/acdd-core/src/ports/code_client/wire.rs
  - crates/acdd-core/src/ports/code_client/mod.rs
  - crates/acdd-core/src/config/versions.rs
  - crates/acdd-code/src/models/compact_graph.rs
  - crates/acdd-code/src/linker/mod.rs
  - crates/acdd-code/src/linker/value_flow/
  - crates/acdd-code/src/store/schema.rs
  - crates/acdd-code/src/store/cache.rs
  - crates/acdd-code/src/store/metrics.rs
  - crates/acdd-code/src/store/writer/
  - crates/acdd-code/src/store/commitments/
  - crates/acdd-code/src/store/facade/
  - crates/acdd-code/src/store/reader/linked_facts.rs
  - crates/acdd-code/src/pipeline/
  - crates/acdd-code/src/cli/
  - crates/acdd-code/tests/
  - src/cli/
  - src/state_bridge/
  - tests/mcp/
  - .acdd/lint/rules-code.yaml
  - .acdd/lint/rules.yaml
  - scripts/verify-live-corpus.sh
  - scripts/live-corpus/manifest.json
  - benchmarks/cold_build_benchmark.py
  - benchmarks/run_benchmarks.py
  - benchmarks/README.md
invariants:
  - 'INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY: Every optimization in `CODE-007` preserves `ENGINE_SCHEMA_VERSION = 23` (zero schema bump), makes zero `Cargo.toml` edits, and produces bit-identical 17-domain `acdd-owner-sha256-v2` `output_root` digests across cold, parallel value-flow, up-to-date no-op, and incremental delta builds.'
  - 'INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE: `WriteDurability::Durable` remains the default for authoritative state and databases; `WriteDurability::AtomicRename` skips file and directory `sync_all` strictly for advisory sidecars (`codemap-metrics.json`, `.verified.json`); `CodeResponse::Build` deduplicates onto `Box<BuildReportView>` carrying typed `BuildModeView`, `BuildPersistenceBreakdownView`, `BuildLinkerBreakdownView`, `edges`, and `doc_sections`.'
  - 'INV-BULK-INDEX-PK-ORDER-AND-COMMITMENT-FASTPATH: Bulk SQLite ingestion separates `SCHEMA_TABLES_DDL` from deferred `SCHEMA_INDEXES_DDL` (including `UNIQUE` indexes on `files(path_hash)`, `nodes(id)`, and `nodes(node_hash)`), scales `sqlite_cache_size_kib` to `(memory_budget/4/1024).clamp(16_384, 262_144)` and shrinks post-seal to `<= 32 MiB`, skips Rayon overhead on pure `InMemory` catalog chunks, inserts coverage rows in primary-key order while preserving `PreparedCoverage` Merkle leaf order, preloads `path_dictionary` once across all 13 domains with zero `serde_json::from_str` in `install_snapshot`, and prunes orphan tmp/journal/lint-report/dead-unlocked-lock overlay artifacts via `try_lock_exclusive`.'
  - 'INV-VALUE-FLOW-DETERMINISTIC-WAVEFRONT: File-grouped parallel value-flow initialization (`owners.len() >= 1024`) and synchronous Jacobi fixed-point evaluation merge in deterministic sorted-owner order so 1-thread, 4-thread, and shuffled-file-order runs produce identical `CompactGraph` outputs and report `LinkerTimings`.'
  - 'INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS: Unchanged workspaces short-circuit via `BuildMode::UpToDate` (`<= 250 ms`) unless `--full` is requested, reuse persisted blobs with zero re-encoding and fail-closed `mtime`-checked same-workspace Markdown doc hydration (keeping linked docs fail-closed), delegate conservative `1..=5`-file edits to delta, measure `publish_ms` and `elapsed_ms` after publish, and enforce non-regressive perf lint rules and live-corpus budgets.'
acceptance_criteria:
  - 'AC-1: GIVEN `WriteDurability::{Durable, AtomicRename}` and deduplicated `CodeResponse::Build(Box<BuildReportView>)`, WHEN advisory sidecars (`codemap-metrics.json`, `.verified.json`) publish and `acdd-code` returns build reports over stdio RPC, THEN authoritative writes stay `Durable`, advisory sidecars use `AtomicRename`, `publish_ms` and `elapsed_ms` are measured post-publish, and typed persistence/linker breakdowns plus `edges`/`doc_sections` round-trip cleanly with zero `ENGINE_SCHEMA_VERSION` bump (`v23`).'
  - 'AC-2: GIVEN bulk SQLite ingestion, PK-ordered coverage persistence, single-preload 13-domain commitment installation, orphan overlay pruning, and parallel value-flow wavefront execution (`owners.len() >= 1024`), WHEN tested across 1-thread vs 4-thread runs, shuffled file order, and `cargo test --test commitment_integrity`, THEN 17-domain `output_root` digests match bit-for-bit, `install_snapshot` executes zero `serde_json::from_str`, post-seal SQLite cache shrinks to `<= 32 MiB`, and orphan `.*.tmp-*`, `*-journal`/`-wal`/`-shm`, `*.lint-report-*.json`, and unlocked dead `*.lock` files are pruned cleanly.'
  - 'AC-3: GIVEN an already-indexed workspace, a `1..=5`-file edit, and `--full`, WHEN `acdd-code build` runs, THEN unchanged workspaces return `BuildMode::UpToDate` in `<= 250 ms`, `--full` forces a cold rebuild, persisted blobs pass through with zero re-encoding, unchanged same-workspace Markdown docs hydrate via `mtime` check while linked docs stay fail-closed, and `1..=5`-file edits delegate conservatively to delta with bit-identical Merkle parity.'
  - 'AC-4: GIVEN `.acdd/lint/{rules-code,rules}.yaml`, `scripts/verify-live-corpus.sh`, `scripts/live-corpus/manifest.json`, and `benchmarks/cold_build_benchmark.py`, WHEN `acdd lint eval`, `acdd lint`, `./scripts/verify-live-corpus.sh`, and `cargo test --test commitment_integrity` run, THEN `PERF-SIDECAR-NO-DURABLE-FSYNC`, `PERF-COMMITMENTS-NO-JSON-REPARSE`, `PERF-PUBLISH-NO-ADAPTER-RELOAD`, and tightened `PERF-RAYON-CONFINED` pass with zero violations, all live-corpus latency/noop/publish/telemetry/orphan-overlay budgets pass, and `benchmarks/cold_build_benchmark.py` targets `acdd-code build [--full]` without `--profile code`.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# CODE-007: Build performance stabilization, typed telemetry, bulk/linker fast-paths, up-to-date reuse, and perf guards (`v0.10`)

`CODE-007` stabilizes cold, warm no-op, and small-edit build latency on standalone `crates/acdd-code` (`CODE-001`) across **5 disjoint tasks in 3 waves**, with **zero `ENGINE_SCHEMA_VERSION` bump (`v23`)**, **zero `Cargo.toml` edits**, and **bit-identical 17-domain Merkle `output_root` parity**.

## Quantified Baseline and Target

| Surface / Metric | Current Behavior | `CODE-007` Target |
|---|---|---|
| Schema version & manifest churn | `ENGINE_SCHEMA_VERSION = 23` | **`0` schema bump (`v23`)**, **`0` `Cargo.toml` edits**, bit-identical 17-domain `output_root` |
| Advisory sidecar publish (`codemap-metrics.json`, `.verified.json`) | Full `file + dir sync_all` + redundant `validate_code_map_target` YAML re-parse under `generation_lock`; `publish_ms` omitted/pre-publish | `WriteDurability::AtomicRename` for advisory sidecars only, zero redundant YAML re-parse under lock, accurate post-publish `publish_ms`/`elapsed_ms` |
| SQLite bulk ingest & commitments | Inline `UNIQUE` constraints active during bulk insert, static small cache, `Value` populate report, unsorted coverage PK inserts, repeated `path_dictionary` queries + `serde_json::from_str` in `install_snapshot` | Deferred `SCHEMA_INDEXES_DDL`, `sqlite_cache_size_kib` up to `256 MiB` (post-seal `<= 32 MiB`), typed `PopulateReport`, PK-ordered coverage insert, single `path_dictionary` preload, zero `serde_json::from_str` in `install_snapshot` |
| Linker value-flow evaluation | Sequential owner iteration without typed sub-stage timings | File-grouped `par_iter` (`owners.len() >= 1024`) + synchronous Jacobi fixed-point with deterministic sorted-owner merge and `LinkerTimings` |
| Warm unchanged & small-edit `build` | Full cold rebuild on every `acdd-code build` | `BuildMode::UpToDate` no-op (`<= 250 ms`), `--full` override, zero-recode blob passthrough, fail-closed `mtime` same-workspace Markdown hydration, conservative `1..=5`-file delta delegation |
| Regression guards | Legacy `--profile code` benchmark; no lint/corpus latency assertions | 3 new perf rules + tightened `PERF-RAYON-CONFINED`, live-corpus `max_cold_build_ms` / `max_warm_noop_ms` / `max_publish_ms` / 2nd warm no-op / telemetry parity / `0` orphan overlays, revived `cold_build_benchmark.py` |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0001](../../adr/0001-crate-dag-and-layer-boundaries.md) | Keeps `acdd-core` a pure-Rust leaf (`WriteDurability` and closed wire types live in `acdd-core`; SQLite/Rayon stay confined to `acdd-code`). |
| [ADR 0008](../../adr/0008-merkle-commitments-and-compressed-fact-storage.md) | Guarantees bit-identical 17-domain `acdd-owner-sha256-v2` `output_root` digests across deferred index creation, PK-ordered coverage inserts, parallel value-flow wavefronts, and up-to-date/delta reuse. |
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | Keeps `CodeProviderClient` strictly typed with deduplicated `CodeResponse::Build(Box<BuildReportView>)` and zero `Cargo.toml` dependency additions. |

## Negative Boundaries

- **`shared_owners` token-bag diet, LRU-2 + CoW overlays, `< 25%` auto-delta, and `journal_mode=OFF` candidate staging** remain strictly in [CODE-002](CODE-002-two-plane-facts-valence-delta-and-kernel-staging.md).
- **Tarjan SCC summary over `ValenceShell`** remains strictly in [CODE-003](CODE-003-unified-bond-linker-imports-receivers-and-entrypoints.md).
- **Zero `ENGINE_SCHEMA_VERSION` bump (`v23`)** and **zero `Cargo.toml` / `Cargo.lock` edits** across all five tasks.

## Tasks in this milestone

### task: core-write-durability-and-typed-build-wire

```yaml
task_ref: core-write-durability-and-typed-build-wire
target: "Add WriteDurability::{Durable, AtomicRename} in acdd-core::fs (Durable default; AtomicRename skips file+dir sync_all strictly for advisory sidecars), add typed BuildModeView, BuildPersistenceBreakdownView, BuildLinkerBreakdownView, edges, doc_sections, and full flag on CodeRequest::Build in code_client/wire.rs, bump CODE_PROVIDER_PROTOCOL_VERSION (zero ENGINE_SCHEMA_VERSION bump), and deduplicate CodeResponse::Build onto Box<BuildReportView> across provider handlers, host CLI, state_bridge, and MCP harness callers"
max_net_loc: 320
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/fs/atomic.rs
  - crates/acdd-core/src/fs/confined_dir.rs
  - crates/acdd-core/src/ports/code_client/wire.rs
  - crates/acdd-core/src/ports/code_client/mod.rs
  - crates/acdd-core/src/config/versions.rs
  - crates/acdd-code/src/cli/mod.rs
  - crates/acdd-code/src/cli/provider/handlers.rs
  - crates/acdd-code/src/pipeline/cold.rs
  - src/cli/dispatch_code.rs
  - src/cli/score.rs
  - src/cli/lint.rs
  - src/state_bridge/common.rs
  - src/state_bridge/docs_domain/mod.rs
  - src/state_bridge/code_domain/score_baseline.rs
  - tests/mcp/harness.rs
  - tests/mcp/harness_contract.rs
  - tests/mcp/test_read/selectors_and_modes.rs
invariants:
  - 'INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE'
  - 'INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY'
acceptance_criteria:
  - 'AC-1: WriteDurability defaults to Durable, AtomicRename skips file+dir sync_all only for explicit advisory sidecars, CodeResponse::Build wraps Box<BuildReportView> with typed BuildModeView/BuildPersistenceBreakdownView/BuildLinkerBreakdownView/edges/doc_sections, and all host/provider/harness callers compile and round-trip cleanly with zero ENGINE_SCHEMA_VERSION bump.'
status: planned
subtasks:
  - subtask_ref: add-write-durability-to-acdd-core-fs
    title: "Implement WriteDurability::{Durable, AtomicRename} in atomic.rs and confined_dir.rs with Durable default and unit tests"
  - subtask_ref: type-build-wire-and-deduplicate-response
    title: "Add typed BuildModeView, BuildPersistenceBreakdownView, BuildLinkerBreakdownView, edges, doc_sections, and Box<BuildReportView> on CodeResponse::Build across wire.rs, versions.rs, provider handlers, CLI, and state_bridge"
```

### task: store-bulk-schema-pk-order-and-commitment-fastpath

```yaml
task_ref: store-bulk-schema-pk-order-and-commitment-fastpath
target: "Split SCHEMA_TABLES_DDL and deferred SCHEMA_INDEXES_DDL (moving inline UNIQUE on files(path_hash), nodes(id), and nodes(node_hash) to deferred CREATE UNIQUE INDEX IF NOT EXISTS), scale sqlite_cache_size_kib to (memory_budget/4/1024).clamp(16_384, 262_144) with <= 32 MiB post-seal shrink, skip into_par_iter() for pure InMemory chunks in load_staged_catalog_chunk, replace Value with typed PopulateReport in store/writer/mod.rs, PK-sort coverage tuples before batch insert while preserving PreparedCoverage Merkle order, preload path_dictionary once across all 13 commitment domains with zero serde_json::from_str in install_snapshot, and prune orphan overlay tmp/journal/lint-report/unlocked-lock artifacts via try_lock_exclusive"
max_net_loc: 380
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/store/schema.rs
  - crates/acdd-code/src/store/writer/mod.rs
  - crates/acdd-code/src/store/writer/graph_persistence/coverage.rs
  - crates/acdd-code/src/store/writer/payload_store.rs
  - crates/acdd-code/src/store/commitments/snapshot.rs
  - crates/acdd-code/src/store/commitments/leaf_store.rs
  - crates/acdd-code/src/store/facade/overlay.rs
  - crates/acdd-code/src/store/facade/pipeline_facade.rs
  - crates/acdd-code/tests/core/storage_batches/
  - crates/acdd-code/tests/core/fact_persistence.rs
  - crates/acdd-code/tests/commitment_integrity.rs
  - crates/acdd-code/tests/commitment_integrity/
  - crates/acdd-code/tests/incremental/linked_overlay_parity.rs
  - crates/acdd-code/tests/framework_manifests/support/virtual_workspace.rs
invariants:
  - 'INV-BULK-INDEX-PK-ORDER-AND-COMMITMENT-FASTPATH'
  - 'INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY'
acceptance_criteria:
  - 'AC-2: Deferred UNIQUE/secondary index creation, 256 MiB bulk cache with <= 32 MiB post-seal shrink, typed PopulateReport, PK-ordered coverage insertion, single-preload zero-JSON-reparse install_snapshot, and try_lock_exclusive orphan overlay pruning preserve bit-identical 17-domain Merkle output_root under cargo test --test commitment_integrity.'
status: planned
subtasks:
  - subtask_ref: split-bulk-ddl-cache-sizing-and-typed-populate-report
    title: "Split SCHEMA_TABLES_DDL/SCHEMA_INDEXES_DDL, clamp sqlite_cache_size_kib up to 256 MiB with <= 32 MiB post-seal shrink, avoid par_iter on InMemory chunks, and return typed PopulateReport"
  - subtask_ref: pk-order-coverage-single-preload-commitments-and-orphan-pruning
    title: "Sort coverage PK tuples before batch insert preserving Merkle order, preload path_dictionary once without serde_json::from_str in install_snapshot, and prune orphan overlay artifacts safely via try_lock_exclusive"
```

### task: linker-parallel-value-flow-wavefront

```yaml
task_ref: linker-parallel-value-flow-wavefront
target: "Parallelize value-flow initialization by file group when owners.len() >= 1024 and execute synchronous Jacobi fixed-point rounds with deterministic sorted-owner merge, returning typed LinkerTimings (value_flow_ms, resolve_ms, and sub-stage breakdowns) with 1-thread == 4-thread and shuffled-file-order parity tests"
max_net_loc: 340
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/models/compact_graph.rs
  - crates/acdd-code/src/linker/mod.rs
  - crates/acdd-code/src/linker/value_flow/initialize.rs
  - crates/acdd-code/src/linker/value_flow/types.rs
  - crates/acdd-code/tests/linker/
invariants:
  - 'INV-VALUE-FLOW-DETERMINISTIC-WAVEFRONT'
  - 'INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY'
acceptance_criteria:
  - 'AC-2: Parallel value-flow wavefront (owners.len() >= 1024) and synchronous Jacobi fixed-point merge produce bit-identical CompactGraph edges/coverage across 1-thread, 4-thread, and shuffled-file-order runs while reporting typed LinkerTimings.'
status: planned
subtasks:
  - subtask_ref: parallel-value-flow-jacobi-wavefront
    title: "Implement file-grouped par_iter initialization (owners.len() >= 1024) and synchronous Jacobi fixed-point with deterministic sorted-owner merge in value_flow/{initialize,types}.rs"
  - subtask_ref: expose-linker-timings-and-determinism-tests
    title: "Emit LinkerTimings (value_flow_ms, resolve_ms, etc.) from linker/mod.rs and add 1-thread == 4-thread + shuffled-file-order parity tests in tests/linker/"
```

### task: pipeline-publish-fastpath-uptodate-and-zero-recode-reuse

```yaml
task_ref: pipeline-publish-fastpath-uptodate-and-zero-recode-reuse
target: "Use WriteDurability::AtomicRename for codemap-metrics.json and .verified.json, measure publish_ms and elapsed_ms after publish, drop redundant validate_code_map_target YAML re-parse under generation_lock, wire PopulateReport and LinkerTimings directly into BuildReportView, add BuildMode::UpToDate no-op short-circuit (<= 250 ms) with --full CLI flag, enable zero-recode blob passthrough and fail-closed mtime-checked same-workspace Markdown doc hydration (keeping linked docs fail-closed), and delegate conservative 1..=5-file edits to delta"
max_net_loc: 390
contract_revision: 1
depends_on:
  - core-write-durability-and-typed-build-wire
  - store-bulk-schema-pk-order-and-commitment-fastpath
  - linker-parallel-value-flow-wavefront
tags:
  - default
scope:
  - crates/acdd-code/src/store/cache.rs
  - crates/acdd-code/src/store/metrics.rs
  - crates/acdd-code/src/store/reader/linked_facts.rs
  - crates/acdd-code/src/store/facade/pipeline_facade.rs
  - crates/acdd-code/src/pipeline/cold.rs
  - crates/acdd-code/src/pipeline/cold_extraction.rs
  - crates/acdd-code/src/pipeline/staging.rs
  - crates/acdd-code/src/pipeline/runtime.rs
  - crates/acdd-code/src/pipeline/shared.rs
  - crates/acdd-code/src/cli/mod.rs
  - crates/acdd-code/src/cli/provider/handlers.rs
  - src/cli/commands/mod.rs
  - src/cli/dispatch_code.rs
  - crates/acdd-code/tests/core/build_query_roundtrip.rs
invariants:
  - 'INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS'
  - 'INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE'
  - 'INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY'
acceptance_criteria:
  - 'AC-3: Advisory sidecars write with AtomicRename, publish_ms and elapsed_ms reflect post-publish wall time, unchanged workspaces return BuildMode::UpToDate in <= 250 ms unless --full is set, unchanged persisted blobs pass through without re-encoding, same-workspace Markdown docs hydrate via mtime while linked docs remain fail-closed, and 1..=5-file edits delegate conservatively to delta with bit-identical Merkle output_root.'
status: planned
subtasks:
  - subtask_ref: publish-fastpath-sidecar-durability-and-typed-telemetry
    title: "Switch codemap-metrics.json/.verified.json to AtomicRename, drop redundant YAML re-parse under generation_lock, record post-publish publish_ms/elapsed_ms, and map PopulateReport/LinkerTimings onto BuildReportView"
  - subtask_ref: uptodate-noop-full-flag-zero-recode-and-small-delta
    title: "Implement BuildMode::UpToDate short-circuit, --full flag on acdd-code/acdd build, zero-recode blob passthrough, fail-closed mtime Markdown hydration, and conservative 1..=5-file delta delegation"
```

### task: perf-lint-guards-corpus-budgets-and-benchmark-revival

```yaml
task_ref: perf-lint-guards-corpus-budgets-and-benchmark-revival
target: "Add PERF-SIDECAR-NO-DURABLE-FSYNC, PERF-COMMITMENTS-NO-JSON-REPARSE, and PERF-PUBLISH-NO-ADAPTER-RELOAD while tightening PERF-RAYON-CONFINED in .acdd/lint/{rules-code,rules}.yaml, enforce max_cold_build_ms, max_warm_noop_ms, max_publish_ms, 2nd warm no-op build, telemetry parity, and 0 orphan overlays in scripts/verify-live-corpus.sh and scripts/live-corpus/manifest.json, revive benchmarks/cold_build_benchmark.py for acdd-code build [--full] (retiring --profile code), and lock the telemetry/no-op/doc-reuse contract matrix in build_query_roundtrip.rs"
max_net_loc: 300
contract_revision: 1
depends_on:
  - pipeline-publish-fastpath-uptodate-and-zero-recode-reuse
tags:
  - default
scope:
  - .acdd/lint/rules-code.yaml
  - .acdd/lint/rules.yaml
  - scripts/verify-live-corpus.sh
  - scripts/live-corpus/manifest.json
  - benchmarks/cold_build_benchmark.py
  - crates/acdd-code/tests/core/build_query_roundtrip.rs
invariants:
  - 'INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS'
  - 'INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY'
acceptance_criteria:
  - 'AC-4: New and tightened perf lint rules pass acdd lint eval and workspace acdd lint with zero violations, scripts/verify-live-corpus.sh enforces cold/warm-noop/publish budgets, 2nd warm no-op build, telemetry parity, and 0 orphan overlays across pinned repositories, benchmarks/cold_build_benchmark.py runs cleanly against acdd-code build [--full], and build_query_roundtrip.rs locks the telemetry/no-op/doc-reuse matrix.'
status: planned
subtasks:
  - subtask_ref: add-perf-lint-rules-and-tighten-rayon
    title: "Author PERF-SIDECAR-NO-DURABLE-FSYNC, PERF-COMMITMENTS-NO-JSON-REPARSE, PERF-PUBLISH-NO-ADAPTER-RELOAD, and tightened PERF-RAYON-CONFINED with passing eval fixtures"
  - subtask_ref: enforce-corpus-perf-budgets-benchmark-and-matrix-tests
    title: "Add cold/warm-noop/publish/telemetry/orphan-overlay checks to verify-live-corpus.sh + manifest.json, update cold_build_benchmark.py, and expand build_query_roundtrip.rs matrix"
```
