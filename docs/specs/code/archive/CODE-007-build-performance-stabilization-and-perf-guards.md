---
id: CODE-007-build-performance-stabilization-and-perf-guards
title: Build performance stabilization, typed build telemetry, bulk schema/PK/commitment fast-paths, parallel value-flow wavefront, up-to-date/zero-recode reuse, and perf lint/corpus guards
spec: contract
status: completed
track: code
binary: acdd-code
release: v0.10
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
closure:
  status: completed
  closed_at: 2027-01-01T03:32:54.315Z
  target_base: dev
  target_base_commit: d8764eb79dc481c0d07133c359ca49eaad6b52ed
  task_receipts:
    core-write-durability-and-typed-build-wire:
      run_id: CODE-007-build-perfo-20261231181652-2489417-1
      node_cursor: root:core-write-durability-and-typed-build-wire.deliver
      gate_id: deliver
      worker_id: deliverer-code007-t1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 1c18c7b5670142a062d07d86f5dd89dbbb4b78ba
      committed_oid: 4208c1c3675a34e668eb104b97b6ca44900c366a
      accepted_at: 2026-12-31T20:51:23.106Z
      rollup:
        verified_invariants:
          applicable:
          - INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE
          - INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
          verified: []
        review_summary: 'feat(core,wire): add WriteDurability and typed sub-phase BuildReportView'
    linker-parallel-value-flow-wavefront:
      run_id: CODE-007-build-perfo-20261231181652-2489417-1
      node_cursor: root:linker-parallel-value-flow-wavefront.deliver
      gate_id: deliver
      worker_id: deliverer-code007-t3
      claim_revision: 1
      contract_revision: 1
      candidate_tree: d90f7c69bf933be628f10ab98b0d0e3b13e2c014
      committed_oid: 05f7eb74d703842d4c1e6e3cac6ead1cc76411f5
      accepted_at: 2026-12-31T20:47:34.329Z
      need_proofs:
        linker-parallel-value-flow-wavefront.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 190/200 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=1760da6f81aa6f0d5f2cbc8a99d9554c67ff5684;candidate=d90f7c69bf933be628f10ab98b0d0e3b13e2c014;max=200;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (4 warning(s), 193 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/linker/model/compact.rs'' relates to ''crates/acdd-code/src/models/compact_graph.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/linker/resolution/value_flow_phase/candidates.rs'' relates to ''crates/acdd-code/src/models/compact_graph.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/tests/core/storage_batches/catalog_semantics.rs'' relates to ''crates/acdd-code/tests/linker/value_flow.rs'' (9 shared commits/callees)'
            execution_digest_salt: index_generation=0273aebc72a2a36f0168b13588da7058573b82d89e33042d7f3937bcaea77cda;live_files_digest=96e6fd41e97072a802dd6b25908b9dca874adbda8452aa9659f72ca612e9b13e
      rollup:
        verified_invariants:
          applicable:
          - INV-VALUE-FLOW-DETERMINISTIC-WAVEFRONT
          - INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
          verified: []
        review_summary: 'perf(linker): parallelize ValueFlowIndex with deterministic Jacobi wavefront and LinkerTimings'
    perf-lint-guards-corpus-budgets-and-benchmark-revival:
      run_id: CODE-007-build-perfo-20261231181652-2489417-1
      node_cursor: root:perf-lint-guards-corpus-budgets-and-benchmark-revival.deliver
      gate_id: deliver
      worker_id: deliverer-code007-t5
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 7732e047fe0bbb6b4a6a17ecbe9ff17546bc8d68
      committed_oid: 12458d9d7b2436ff3caf96362e5d3bc58b167914
      accepted_at: 2027-01-01T00:39:32.058Z
      rollup:
        verified_invariants:
          applicable:
          - INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS
          - INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
          verified: []
        review_summary: 'Deliver CODE-007 Wave 3 / T5: perf lint guards, corpus perf budgets, benchmark revival, and build_query_roundtrip matrix'
    pipeline-publish-fastpath-uptodate-and-zero-recode-reuse:
      run_id: CODE-007-build-perfo-20261231181652-2489417-1
      node_cursor: root:pipeline-publish-fastpath-uptodate-and-zero-recode-reuse.deliver
      gate_id: deliver
      worker_id: deliverer-code007-t4
      claim_revision: 1
      contract_revision: 4
      candidate_tree: c8b21ee4331b152c70f64599eebe5076eae70de3
      committed_oid: c89026cb7771d7bea2c340225293bd5401802f38
      accepted_at: 2026-12-31T23:32:48.793Z
      rollup:
        verified_invariants:
          applicable:
          - INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS
          - INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE
          - INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
          verified: []
        review_summary: 'Deliver CODE-007 Wave 2 / T4: publish fast-path, AtomicRename sidecars, typed BuildReportView telemetry, BuildMode::UpToDate no-op + --full, zero-recode blob passthrough, mtime Markdown hydration, and conservative 1..=5-file delta delegation'
    store-bulk-schema-pk-order-and-commitment-fastpath:
      run_id: CODE-007-build-perfo-20261231181652-2489417-1
      node_cursor: root:store-bulk-schema-pk-order-and-commitment-fastpath.deliver
      gate_id: deliver
      worker_id: deliverer-code007-t2
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 194f4010340a170fa67ca3ba678c9044da447a3f
      committed_oid: d3230e9c0795f2e7d72776fca48e8776750811fe
      accepted_at: 2026-12-31T21:16:03.356Z
      rollup:
        verified_invariants:
          applicable:
          - INV-BULK-INDEX-PK-ORDER-AND-COMMITMENT-FASTPATH
          - INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
          verified: []
        review_summary: 'Delivered CODE-007 Wave 1 / T2 (store-bulk-schema-pk-order-and-commitment-fastpath): deferred bulk DDL/UNIQUE indexes, 256 MiB bulk cache with <=32 MiB post-seal shrink, typed PopulateReport, PK-ordered coverage insertion, single-preload zero-JSON-reparse commitments, and try_lock_exclusive orphan overlay pruning.'
  rollup:
    verified_invariants:
      applicable:
      - INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE
      - INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
      - INV-BULK-INDEX-PK-ORDER-AND-COMMITMENT-FASTPATH
      - INV-VALUE-FLOW-DETERMINISTIC-WAVEFRONT
      - INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS
      verified: []
    decisions:
    - |-
      Architectural decision for CODE-007 (5 tasks, 3 waves; zero ENGINE_SCHEMA_VERSION bump at v23; zero Cargo.toml edits; bit-identical 17-domain Merkle output_root):

      1. Canonical Owners & Wave-1 Parallel Compilation Seams (T1 || T2 || T3):
         - T1 (core_host::fs + core_pure::ports::code_client + code_cli + host_cli/state_bridge): Adds closed `WriteDurability::{Durable, AtomicRename}` (default `Durable`) in `acdd-core::fs::{atomic,confined_dir}` without altering existing durable callers; bumps `CODE_PROVIDER_PROTOCOL_VERSION` (1 -> 2) and deduplicates `CodeResponse::Build(Box<BuildReportView>)` with typed `BuildModeView`, `BuildPersistenceBreakdownView`, `BuildLinkerBreakdownView`, `edges`, `doc_sections`, and full-rebuild request option across all 12 workspace callers (`src/cli/lint.rs` verified unaffected).
         - T2 (code_store): Splits `SCHEMA_TABLES_DDL` and deferred `SCHEMA_INDEXES_DDL` while keeping `SCHEMA_DDL` composed for 18 existing consumers; scales bulk SQLite cache (16..=256 MiB, post-seal shrink <= 32 MiB); bypasses Rayon on pure `InMemory` chunks; replaces `serde_json::Value` in `populate_owned` with typed `PopulateReport` while retaining a Wave-1 `pipeline_facade::populate_owned_session` JSON bridge until T4 cuts over cleanly; sorts coverage tuples by primary key before batch insert while preserving `PreparedCoverage` Merkle order; preloads `path_dictionary` once across all 13 domains with zero `serde_json::from_str` in `store/commitments`; extends orphan overlay pruning via std `File::try_lock`.
         - T3 (code_models + code_linker): Parallelizes value-flow initialization by file group (`owners.len() >= 1024`) and runs synchronous Jacobi fixed-point rounds with per-item local `ReadTrace` and deterministic sorted-owner merge; attaches typed `LinkerTimings` directly onto `CompactGraph` so `link_compact_catalog_within_budget` keeps its Wave-1 signature with zero unused-API dead tails.

      2. Wave 2 (T4) & Wave 3 (T5) Seams & Refinements:
         - T4 (code_store + code_pipeline + code_cli + host_cli): Switches advisory sidecars (`codemap-metrics.json`, `.verified.json`) to `WriteDurability::AtomicRename`; drops redundant YAML adapter reload under `generation_lock`; records post-publish `publish_ms`/`elapsed_ms`; wires `PopulateReport` and `CompactGraph.timings` directly into `BuildReportView` (removing `serde_json::Value` from `pipeline_facade.rs` and `cold.rs`); adds fail-closed `BuildMode::UpToDate` short-circuit (bypassed on full-rebuild flag, `test_hooks`, or `before_publish`), zero-recode same-workspace blob passthrough, `mtime`-checked same-workspace Markdown doc hydration (linked docs stay fail-closed), and conservative 1..=5-file delta delegation.
         - Scope refinement flagged (within admitted spec `owners:`): T4 requires `crates/acdd-code/src/pipeline/mod.rs` (via `extend-scope`) because `mod cold` is private and `cli/provider/handlers.rs` must invoke the options-bearing cold build entrypoint without breaking 3-arg `pipeline::build` callers. Optional T2 cleanup refinement: `crates/acdd-code/src/store/writer/seal.rs` (within `owners: crates/acdd-code/src/store/writer/`) to expose typed `ProjectionTimings` fields directly and delete `ProjectionTimings::report()`.
         - T5 (lint rules + live-corpus + benchmark + contract matrix): Adds `PERF-SIDECAR-NO-DURABLE-FSYNC`, `PERF-COMMITMENTS-NO-JSON-REPARSE`, `PERF-PUBLISH-NO-ADAPTER-RELOAD` and tightens `PERF-RAYON-CONFINED`; adds release latency/noop/publish/telemetry/orphan-overlay budgets to `verify-live-corpus.sh` + `manifest.json`; revives `cold_build_benchmark.py` for standalone `acdd-code` directly without touching out-of-scope `benchmark_profile.py`; locks telemetry/no-op/doc-reuse matrix structurally in `build_query_roundtrip.rs` (zero wall-clock asserts in seam tests).

      3. Audit Spec & Negative Boundaries:
         - Audited `docs/specs/audit/AUD-*.md`: zero active findings assigned to `CODE-007`; overlapping `AUD-001-07` and `AUD-001-09` remain assigned to `CODE-002`.
         - `CODE-002` (`shared_owners` diet, LRU-2/CoW overlays, `< 25%` auto-delta, `journal_mode=OFF` candidate staging) and `CODE-003` (Tarjan SCC over `ValenceShell`) remain strictly untouched.
    - 'Amendment to decision #4239 resolving review finding #4240 (T3/T4 LinkerTimings seam): Keep `CompactGraph` struct fields unchanged (preventing E0063 on out-of-owner exhaustive literals in `linker/model/compact.rs:207`, `linker/framework/framework_relations.rs:384`, and `linker/resolution/context.rs:312`). In T3, define `LinkerTimings` in `models/compact_graph.rs` and expose `link_compact_catalog_within_budget_with_timings(...) -> (CompactGraph, LinkerTimings)` in `linker/mod.rs` with Wave-1 `link_compact_catalog_within_budget` delegating `.0`; in Wave-2 T4, switch `pipeline/cold.rs` to `..._with_timings`, extend scope to `crates/acdd-code/src/linker/mod.rs` (admitted owner) to update `link_compact_catalog_with_registry` and delete the retired Wave-1 bridge, and call `publish_codemap_metrics` directly from `cold.rs` (retaining `emit_metrics_from_report` for `delta_persist.rs`). Also noted T1 `wire.rs` (<1000 LOC ceiling, currently 984 LOC) and T2 standard `extend-scope` to `store/writer/seal.rs`.'
    - '{"approved_max_net_loc":540,"reason":"Justified F1-F5 remediation for #4253 (durable_rename in acdd-core, delta/post-commit error distinction, generation-fenced DeltaExecution counts & real receipt bool, canonical component_graph predicate deleting component_assignment_is_noop). Verified zero parallel walkers/shims; ~40 LOC are in-file #[cfg(test)]/test-support blocks."}'
  metrics_summary:
    decisions_count: 3
    deferred_findings_count: 0
    failed_traces: 6
    passed_traces: 35
    schema_version: 1
    task_receipts_count: 5
    tasks_cancelled: 0
    tasks_completed: 5
    tasks_total: 5
    total_claims: 57
    total_review_cycles: 7
    total_traces: 42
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
| [ADR 0001](../../../adr/0001-crate-dag-and-layer-boundaries.md) | Keeps `acdd-core` a pure-Rust leaf (`WriteDurability` and closed wire types live in `acdd-core`; SQLite/Rayon stay confined to `acdd-code`). |
| [ADR 0008](../../../adr/0008-merkle-commitments-and-compressed-fact-storage.md) | Guarantees bit-identical 17-domain `acdd-owner-sha256-v2` `output_root` digests across deferred index creation, PK-ordered coverage inserts, parallel value-flow wavefronts, and up-to-date/delta reuse. |
| [ADR 0018](../../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | Keeps `CodeProviderClient` strictly typed with deduplicated `CodeResponse::Build(Box<BuildReportView>)` and zero `Cargo.toml` dependency additions. |

## Negative Boundaries

- **`shared_owners` token-bag diet, LRU-2 + CoW overlays, `< 25%` auto-delta, and `journal_mode=OFF` candidate staging** remain strictly in [CODE-002](../CODE-002-two-plane-facts-valence-delta-and-kernel-staging.md).
- **Tarjan SCC summary over `ValenceShell`** remains strictly in [CODE-003](../CODE-003-unified-bond-linker-imports-receivers-and-entrypoints.md).
- **Zero `ENGINE_SCHEMA_VERSION` bump (`v23`)** and **zero `Cargo.toml` / `Cargo.lock` edits** across all five tasks.

## Tasks in this milestone

### task: core-write-durability-and-typed-build-wire

```yaml
task_ref: core-write-durability-and-typed-build-wire
target: Add WriteDurability::{Durable, AtomicRename} in acdd-core::fs (Durable default; AtomicRename skips file+dir sync_all strictly for advisory sidecars), add typed BuildModeView, BuildPersistenceBreakdownView, BuildLinkerBreakdownView, edges, doc_sections, and full flag on CodeRequest::Build in code_client/wire.rs, bump CODE_PROVIDER_PROTOCOL_VERSION (zero ENGINE_SCHEMA_VERSION bump), and deduplicate CodeResponse::Build onto Box<BuildReportView> across provider handlers, host CLI, state_bridge, and MCP harness callers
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
tags:
- default
invariants:
- INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE
- INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
acceptance_criteria:
- 'AC-1: WriteDurability defaults to Durable, AtomicRename skips file+dir sync_all only for explicit advisory sidecars, CodeResponse::Build wraps Box<BuildReportView> with typed BuildModeView/BuildPersistenceBreakdownView/BuildLinkerBreakdownView/edges/doc_sections, and all host/provider/harness callers compile and round-trip cleanly with zero ENGINE_SCHEMA_VERSION bump.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: add-write-durability-to-acdd-core-fs
  title: Implement WriteDurability::{Durable, AtomicRename} in atomic.rs and confined_dir.rs with Durable default and unit tests
  status: completed
  evidence: Verified in build, arch_review, and impl_review on tree 1c18c7b5670142a062d07d86f5dd89dbbb4b78ba
- subtask_ref: type-build-wire-and-deduplicate-response
  title: Add typed BuildModeView, BuildPersistenceBreakdownView, BuildLinkerBreakdownView, edges, doc_sections, and Box<BuildReportView> on CodeResponse::Build across wire.rs, versions.rs, provider handlers, CLI, and state_bridge
  status: completed
  evidence: Verified in build, arch_review, and impl_review on tree 1c18c7b5670142a062d07d86f5dd89dbbb4b78ba
receipt:
  run_id: CODE-007-build-perfo-20261231181652-2489417-1
  node_cursor: root:core-write-durability-and-typed-build-wire.deliver
  gate_id: deliver
  worker_id: deliverer-code007-t1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 1c18c7b5670142a062d07d86f5dd89dbbb4b78ba
  committed_oid: 4208c1c3675a34e668eb104b97b6ca44900c366a
  accepted_at: 2026-12-31T20:51:23.106Z
  rollup:
    verified_invariants:
      applicable:
      - INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE
      - INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
      verified: []
    review_summary: 'feat(core,wire): add WriteDurability and typed sub-phase BuildReportView'
```

### task: store-bulk-schema-pk-order-and-commitment-fastpath

```yaml
task_ref: store-bulk-schema-pk-order-and-commitment-fastpath
target: Split SCHEMA_TABLES_DDL and deferred SCHEMA_INDEXES_DDL (moving inline UNIQUE on files(path_hash), nodes(id), and nodes(node_hash) to deferred CREATE UNIQUE INDEX IF NOT EXISTS), scale sqlite_cache_size_kib to (memory_budget/4/1024).clamp(16_384, 262_144) with <= 32 MiB post-seal shrink, skip into_par_iter() for pure InMemory chunks in load_staged_catalog_chunk, replace Value with typed PopulateReport in store/writer/mod.rs, PK-sort coverage tuples before batch insert while preserving PreparedCoverage Merkle order, preload path_dictionary once across all 13 commitment domains with zero serde_json::from_str in install_snapshot, and prune orphan overlay tmp/journal/lint-report/unlocked-lock artifacts via try_lock_exclusive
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
extended_scope:
- path: crates/acdd-code/src/store/writer/seal.rs
  reason: 'Expose ProjectionTimings fields directly to PopulateReport and delete ProjectionTimings::report() serde_json::Map bridge per blueprint #4239/#4241'
tags:
- default
invariants:
- INV-BULK-INDEX-PK-ORDER-AND-COMMITMENT-FASTPATH
- INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
acceptance_criteria:
- 'AC-2: Deferred UNIQUE/secondary index creation, 256 MiB bulk cache with <= 32 MiB post-seal shrink, typed PopulateReport, PK-ordered coverage insertion, single-preload zero-JSON-reparse install_snapshot, and try_lock_exclusive orphan overlay pruning preserve bit-identical 17-domain Merkle output_root under cargo test --test commitment_integrity.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: split-bulk-ddl-cache-sizing-and-typed-populate-report
  title: Split SCHEMA_TABLES_DDL/SCHEMA_INDEXES_DDL, clamp sqlite_cache_size_kib up to 256 MiB with <= 32 MiB post-seal shrink, avoid par_iter on InMemory chunks, and return typed PopulateReport
  status: completed
  evidence: Split SCHEMA_TABLES_DDL/SCHEMA_INDEXES_DDL (composed SCHEMA_DDL), clamped sqlite_cache_size_kib 16_384..=262_144 with <=32_768 post-seal shrink, skipped Rayon on pure InMemory chunks, returned typed PopulateReport with Wave-1 pipeline_facade Value bridge; verified via store::, fact_persistence, catalog_semantics, and Clippy.
- subtask_ref: pk-order-coverage-single-preload-commitments-and-orphan-pruning
  title: Sort coverage PK tuples before batch insert preserving Merkle order, preload path_dictionary once without serde_json::from_str in install_snapshot, and prune orphan overlay artifacts safely via try_lock_exclusive
  status: completed
  evidence: PK-sorted resolution_coverage and coverage_owner_language tuples without mutating PreparedCoverage, preloaded path_dictionary once across all 13 commitment domains with zero serde_json::from_str in store/commitments, and pruned orphan overlay tmp/journal/wal/shm/lint-report/unlocked-lock artifacts safely via File::try_lock while skipping git worktree list when no primary overlays exist; verified via commitment_integrity, store::, and linked_overlay_parity.
receipt:
  run_id: CODE-007-build-perfo-20261231181652-2489417-1
  node_cursor: root:store-bulk-schema-pk-order-and-commitment-fastpath.deliver
  gate_id: deliver
  worker_id: deliverer-code007-t2
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 194f4010340a170fa67ca3ba678c9044da447a3f
  committed_oid: d3230e9c0795f2e7d72776fca48e8776750811fe
  accepted_at: 2026-12-31T21:16:03.356Z
  rollup:
    verified_invariants:
      applicable:
      - INV-BULK-INDEX-PK-ORDER-AND-COMMITMENT-FASTPATH
      - INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
      verified: []
    review_summary: 'Delivered CODE-007 Wave 1 / T2 (store-bulk-schema-pk-order-and-commitment-fastpath): deferred bulk DDL/UNIQUE indexes, 256 MiB bulk cache with <=32 MiB post-seal shrink, typed PopulateReport, PK-ordered coverage insertion, single-preload zero-JSON-reparse commitments, and try_lock_exclusive orphan overlay pruning.'
```

### task: linker-parallel-value-flow-wavefront

```yaml
task_ref: linker-parallel-value-flow-wavefront
target: Parallelize value-flow initialization by file group when owners.len() >= 1024 and execute synchronous Jacobi fixed-point rounds with deterministic sorted-owner merge, returning typed LinkerTimings (value_flow_ms, resolve_ms, and sub-stage breakdowns) with 1-thread == 4-thread and shuffled-file-order parity tests
scope:
- crates/acdd-code/src/models/compact_graph.rs
- crates/acdd-code/src/linker/mod.rs
- crates/acdd-code/src/linker/value_flow/initialize.rs
- crates/acdd-code/src/linker/value_flow/types.rs
- crates/acdd-code/tests/linker/
tags:
- default
invariants:
- INV-VALUE-FLOW-DETERMINISTIC-WAVEFRONT
- INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
acceptance_criteria:
- 'AC-2: Parallel value-flow wavefront (owners.len() >= 1024) and synchronous Jacobi fixed-point merge produce bit-identical CompactGraph edges/coverage across 1-thread, 4-thread, and shuffled-file-order runs while reporting typed LinkerTimings.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: parallel-value-flow-jacobi-wavefront
  title: Implement file-grouped par_iter initialization (owners.len() >= 1024) and synchronous Jacobi fixed-point with deterministic sorted-owner merge in value_flow/{initialize,types}.rs
  status: completed
  evidence: Verified in build/quick_fix/arch_review/impl_review (tree d90f7c69bf933be628f10ab98b0d0e3b13e2c014)
- subtask_ref: expose-linker-timings-and-determinism-tests
  title: Emit LinkerTimings (value_flow_ms, resolve_ms, etc.) from linker/mod.rs and add 1-thread == 4-thread + shuffled-file-order parity tests in tests/linker/
  status: completed
  evidence: Verified in build/quick_fix/arch_review/impl_review (tree d90f7c69bf933be628f10ab98b0d0e3b13e2c014)
receipt:
  run_id: CODE-007-build-perfo-20261231181652-2489417-1
  node_cursor: root:linker-parallel-value-flow-wavefront.deliver
  gate_id: deliver
  worker_id: deliverer-code007-t3
  claim_revision: 1
  contract_revision: 1
  candidate_tree: d90f7c69bf933be628f10ab98b0d0e3b13e2c014
  committed_oid: 05f7eb74d703842d4c1e6e3cac6ead1cc76411f5
  accepted_at: 2026-12-31T20:47:34.329Z
  need_proofs:
    linker-parallel-value-flow-wavefront.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 190/200 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=1760da6f81aa6f0d5f2cbc8a99d9554c67ff5684;candidate=d90f7c69bf933be628f10ab98b0d0e3b13e2c014;max=200;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (4 warning(s), 193 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/linker/model/compact.rs'' relates to ''crates/acdd-code/src/models/compact_graph.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/linker/resolution/value_flow_phase/candidates.rs'' relates to ''crates/acdd-code/src/models/compact_graph.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/tests/core/storage_batches/catalog_semantics.rs'' relates to ''crates/acdd-code/tests/linker/value_flow.rs'' (9 shared commits/callees)'
        execution_digest_salt: index_generation=0273aebc72a2a36f0168b13588da7058573b82d89e33042d7f3937bcaea77cda;live_files_digest=96e6fd41e97072a802dd6b25908b9dca874adbda8452aa9659f72ca612e9b13e
  rollup:
    verified_invariants:
      applicable:
      - INV-VALUE-FLOW-DETERMINISTIC-WAVEFRONT
      - INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
      verified: []
    review_summary: 'perf(linker): parallelize ValueFlowIndex with deterministic Jacobi wavefront and LinkerTimings'
```

### task: pipeline-publish-fastpath-uptodate-and-zero-recode-reuse

```yaml
task_ref: pipeline-publish-fastpath-uptodate-and-zero-recode-reuse
target: Use WriteDurability::AtomicRename for codemap-metrics.json and .verified.json, measure publish_ms and elapsed_ms after publish, drop redundant validate_code_map_target YAML re-parse under generation_lock, wire PopulateReport and LinkerTimings directly into BuildReportView, add BuildMode::UpToDate no-op short-circuit (<= 250 ms) with --full CLI flag, enable zero-recode blob passthrough and fail-closed mtime-checked same-workspace Markdown doc hydration (keeping linked docs fail-closed), and delegate conservative 1..=5-file edits to delta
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
extended_scope:
- path: crates/acdd-code/src/pipeline/mod.rs
  reason: 'Expose options-bearing cold build entrypoint from private mod cold in pipeline/mod.rs and delete retired Wave-1 link_compact_catalog_within_budget bridge in linker/mod.rs per decisions #4239 and #4241'
- path: crates/acdd-code/src/linker/mod.rs
  reason: 'Expose options-bearing cold build entrypoint from private mod cold in pipeline/mod.rs and delete retired Wave-1 link_compact_catalog_within_budget bridge in linker/mod.rs per decisions #4239 and #4241'
- path: crates/acdd-code/tests/linker/value_flow.rs
  reason: auto:lazy_scope
- path: crates/acdd-code/tests/linker.rs
  reason: Split Wave-1 T3 parallel wavefront tests out of oversized crates/acdd-code/tests/linker/value_flow.rs (1570 > 1500 LOC) into sibling crates/acdd-code/tests/linker/value_flow_parallel.rs per coordinator Option A decision to unblock lint.lint
- path: crates/acdd-code/tests/linker/value_flow_parallel.rs
  reason: Split Wave-1 T3 parallel wavefront tests out of oversized crates/acdd-code/tests/linker/value_flow.rs (1570 > 1500 LOC) into sibling crates/acdd-code/tests/linker/value_flow_parallel.rs per coordinator Option A decision to unblock lint.lint
- path: crates/acdd-core/src/fs/atomic.rs
  reason: 'Remediate T4 impl_review rev 1 findings #4253 (F1 durable_rename in acdd-core/fs/atomic.rs + confined_dir.rs proof; F2/F3 generation-bound delta fastpath in pipeline/delta.rs, delta_persist.rs, hooks.rs, store/writer/delta.rs; F4 canonical component change-detection in pipeline/component_graph.rs)'
- path: crates/acdd-core/src/fs/confined_dir.rs
  reason: 'Remediate T4 impl_review rev 1 findings #4253 (F1 durable_rename in acdd-core/fs/atomic.rs + confined_dir.rs proof; F2/F3 generation-bound delta fastpath in pipeline/delta.rs, delta_persist.rs, hooks.rs, store/writer/delta.rs; F4 canonical component change-detection in pipeline/component_graph.rs)'
- path: crates/acdd-code/src/pipeline/component_graph.rs
  reason: 'Remediate T4 impl_review rev 1 findings #4253 (F1 durable_rename in acdd-core/fs/atomic.rs + confined_dir.rs proof; F2/F3 generation-bound delta fastpath in pipeline/delta.rs, delta_persist.rs, hooks.rs, store/writer/delta.rs; F4 canonical component change-detection in pipeline/component_graph.rs)'
- path: crates/acdd-code/src/pipeline/delta.rs
  reason: 'Remediate T4 impl_review rev 1 findings #4253 (F1 durable_rename in acdd-core/fs/atomic.rs + confined_dir.rs proof; F2/F3 generation-bound delta fastpath in pipeline/delta.rs, delta_persist.rs, hooks.rs, store/writer/delta.rs; F4 canonical component change-detection in pipeline/component_graph.rs)'
- path: crates/acdd-code/src/pipeline/delta_persist.rs
  reason: 'Remediate T4 impl_review rev 1 findings #4253 (F1 durable_rename in acdd-core/fs/atomic.rs + confined_dir.rs proof; F2/F3 generation-bound delta fastpath in pipeline/delta.rs, delta_persist.rs, hooks.rs, store/writer/delta.rs; F4 canonical component change-detection in pipeline/component_graph.rs)'
- path: crates/acdd-code/src/pipeline/hooks.rs
  reason: 'Remediate T4 impl_review rev 1 findings #4253 (F1 durable_rename in acdd-core/fs/atomic.rs + confined_dir.rs proof; F2/F3 generation-bound delta fastpath in pipeline/delta.rs, delta_persist.rs, hooks.rs, store/writer/delta.rs; F4 canonical component change-detection in pipeline/component_graph.rs)'
- path: crates/acdd-code/src/store/writer/delta.rs
  reason: 'Remediate T4 impl_review rev 1 findings #4253 (F1 durable_rename in acdd-core/fs/atomic.rs + confined_dir.rs proof; F2/F3 generation-bound delta fastpath in pipeline/delta.rs, delta_persist.rs, hooks.rs, store/writer/delta.rs; F4 canonical component change-detection in pipeline/component_graph.rs)'
depends_on:
- core-write-durability-and-typed-build-wire
- store-bulk-schema-pk-order-and-commitment-fastpath
- linker-parallel-value-flow-wavefront
tags:
- default
invariants:
- INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS
- INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE
- INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
acceptance_criteria:
- 'AC-3: Advisory sidecars write with AtomicRename, publish_ms and elapsed_ms reflect post-publish wall time, unchanged workspaces return BuildMode::UpToDate in <= 250 ms unless --full is set, unchanged persisted blobs pass through without re-encoding, same-workspace Markdown docs hydrate via mtime while linked docs remain fail-closed, and 1..=5-file edits delegate conservatively to delta with bit-identical Merkle output_root.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: publish-fastpath-sidecar-durability-and-typed-telemetry
  title: Switch codemap-metrics.json/.verified.json to AtomicRename, drop redundant YAML re-parse under generation_lock, record post-publish publish_ms/elapsed_ms, and map PopulateReport/LinkerTimings onto BuildReportView
  status: completed
  evidence: Switched codemap-metrics.json and .verified.json to WriteDurability::AtomicRename, dropped redundant validate_code_map_target YAML re-parse under generation_lock, recorded post-publish publish_ms/elapsed_ms, retired Wave-1 link_compact_catalog_within_budget bridge, and mapped PopulateReport and LinkerTimings directly onto BuildReportView with zero serde_json::Value in pipeline_facade.rs and cold.rs
- subtask_ref: uptodate-noop-full-flag-zero-recode-and-small-delta
  title: Implement BuildMode::UpToDate short-circuit, --full flag on acdd-code/acdd build, zero-recode blob passthrough, fail-closed mtime Markdown hydration, and conservative 1..=5-file delta delegation
  status: completed
  evidence: Implemented fail-closed BuildMode::UpToDate short-circuit, --full flag on acdd-code and host acdd build wired via pipeline::build_with_options, zero-recode same-workspace blob passthrough, fail-closed mtime-checked same-workspace Markdown doc hydration (keeping linked docs fail-closed), and conservative 1..=5-file delta delegation verified by build_query_roundtrip and commitment_integrity
receipt:
  run_id: CODE-007-build-perfo-20261231181652-2489417-1
  node_cursor: root:pipeline-publish-fastpath-uptodate-and-zero-recode-reuse.deliver
  gate_id: deliver
  worker_id: deliverer-code007-t4
  claim_revision: 1
  contract_revision: 4
  candidate_tree: c8b21ee4331b152c70f64599eebe5076eae70de3
  committed_oid: c89026cb7771d7bea2c340225293bd5401802f38
  accepted_at: 2026-12-31T23:32:48.793Z
  rollup:
    verified_invariants:
      applicable:
      - INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS
      - INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE
      - INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
      verified: []
    review_summary: 'Deliver CODE-007 Wave 2 / T4: publish fast-path, AtomicRename sidecars, typed BuildReportView telemetry, BuildMode::UpToDate no-op + --full, zero-recode blob passthrough, mtime Markdown hydration, and conservative 1..=5-file delta delegation'
```

### task: perf-lint-guards-corpus-budgets-and-benchmark-revival

```yaml
task_ref: perf-lint-guards-corpus-budgets-and-benchmark-revival
target: Add PERF-SIDECAR-NO-DURABLE-FSYNC, PERF-COMMITMENTS-NO-JSON-REPARSE, and PERF-PUBLISH-NO-ADAPTER-RELOAD while tightening PERF-RAYON-CONFINED in .acdd/lint/{rules-code,rules}.yaml, enforce max_cold_build_ms, max_warm_noop_ms, max_publish_ms, 2nd warm no-op build, telemetry parity, and 0 orphan overlays in scripts/verify-live-corpus.sh and scripts/live-corpus/manifest.json, revive benchmarks/cold_build_benchmark.py for acdd-code build [--full] (retiring --profile code), and lock the telemetry/no-op/doc-reuse contract matrix in build_query_roundtrip.rs
scope:
- .acdd/lint/rules-code.yaml
- .acdd/lint/rules.yaml
- scripts/verify-live-corpus.sh
- scripts/live-corpus/manifest.json
- benchmarks/cold_build_benchmark.py
- crates/acdd-code/tests/core/build_query_roundtrip.rs
depends_on:
- pipeline-publish-fastpath-uptodate-and-zero-recode-reuse
tags:
- default
invariants:
- INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS
- INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
acceptance_criteria:
- 'AC-4: New and tightened perf lint rules pass acdd lint eval and workspace acdd lint with zero violations, scripts/verify-live-corpus.sh enforces cold/warm-noop/publish budgets, 2nd warm no-op build, telemetry parity, and 0 orphan overlays across pinned repositories, benchmarks/cold_build_benchmark.py runs cleanly against acdd-code build [--full], and build_query_roundtrip.rs locks the telemetry/no-op/doc-reuse matrix.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: add-perf-lint-rules-and-tighten-rayon
  title: Author PERF-SIDECAR-NO-DURABLE-FSYNC, PERF-COMMITMENTS-NO-JSON-REPARSE, PERF-PUBLISH-NO-ADAPTER-RELOAD, and tightened PERF-RAYON-CONFINED with passing eval fixtures
  status: completed
  evidence: Passed build rev 3, arch_review rev 3, and impl_review rev 3; perf lint rules and eval fixtures verified.
- subtask_ref: enforce-corpus-perf-budgets-benchmark-and-matrix-tests
  title: Add cold/warm-noop/publish/telemetry/orphan-overlay checks to verify-live-corpus.sh + manifest.json, update cold_build_benchmark.py, and expand build_query_roundtrip.rs matrix
  status: completed
  evidence: Passed build rev 3, arch_review rev 3, and impl_review rev 3; corpus perf budgets, benchmark revival, and build_query_roundtrip matrix verified.
receipt:
  run_id: CODE-007-build-perfo-20261231181652-2489417-1
  node_cursor: root:perf-lint-guards-corpus-budgets-and-benchmark-revival.deliver
  gate_id: deliver
  worker_id: deliverer-code007-t5
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 7732e047fe0bbb6b4a6a17ecbe9ff17546bc8d68
  committed_oid: 12458d9d7b2436ff3caf96362e5d3bc58b167914
  accepted_at: 2027-01-01T00:39:32.058Z
  rollup:
    verified_invariants:
      applicable:
      - INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS
      - INV-BUILD-ZERO-SCHEMA-BUMP-MERKLE-PARITY
      verified: []
    review_summary: 'Deliver CODE-007 Wave 3 / T5: perf lint guards, corpus perf budgets, benchmark revival, and build_query_roundtrip matrix'
```
