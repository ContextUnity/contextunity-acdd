---
id: PF-007-extraction-cache-eviction-and-build-diet
title: "Bounded extraction cache eviction, node details diet, and cold/delta build throughput"
spec: contract
status: planned
depends_on: []
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/pipeline/
  - src/cli/
  - tests/core/
  - tests/incremental/
  - docs/architecture/
  - docs/reference/
  - docs/milestones/PF-007-extraction-cache-eviction-and-build-diet.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-EXTRACTION-CACHE-BOUNDED: `ExtractionCache` enforces a deterministic size and entry-count ceiling via LRU/mtime eviction without ever breaking extraction correctness or leaking temporary `.cache-*.tmp` files across concurrent workers.'
  - 'INV-NODE-DETAILS-BOUNDED: Persisted `nodes.details` metadata (including multiline decorators such as `@pytest.mark.parametrize`) is bounded per entry so FTS5 and SQLite `nodes` table size scales with symbol count rather than raw test-matrix payloads, while preserving decorator identities needed by framework rules and lints.'
  - 'INV-PERF-DETERMINISTIC-MERKLE-SEALING: Build throughput optimizations in `value_flow` and `persist_graph` preserve bit-for-bit deterministic `output_root` Merkle commitments and graph equivalence.'
acceptance_criteria:
  - 'AC-1: `ExtractionCache` bounds on-disk cache size and entry count (configurable ceiling with sensible default, e.g. 512 MiB / max entries) with safe atomic eviction, and `acdd cache stats` / `acdd cache prune` expose deterministic cache inspection and cleanup.'
  - 'AC-2: Multiline/oversized decorator text stored in `nodes.details` is normalized/bounded at extraction while preserving decorator callee identity, framework registration hooks, and test-marker detection (`@pytest.mark.*`, `@unittest.skip`), measurably reducing `nodes` and `node_search_data` SQLite footprint and `persist_files_ms` / `seal_fts_ms`.'
  - 'AC-3: Linker `value_flow` and `persist_graph` hot paths are profiled and optimized without semantic regressions, verified with `--release` timing deltas on large multi-package workspaces and full determinism/commitment-integrity tests.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# PF-007: Bounded extraction cache eviction, node details diet, and cold/delta build throughput

Profiling `acdd build` on large multi-package Python workspaces (~2,300 files, 38k nodes, 120 MiB `code-map.sqlite`) exposed three concrete throughput and storage bottlenecks:
1. `ExtractionCache` (`crates/acdd-index/src/db/writer/cache.rs`) has no size/TTL eviction; long-running workspaces and test runs accumulate tens of gigabytes and >1M files across 256 hash buckets, stalling cold cache-miss writes (`extract_ms` spiking from ~18s to >60s CPU-time).
2. `nodes` (25.5 MiB) and `node_search_data` (8.4 MiB) bloat because full multiline decorator bodies (e.g. `@pytest.mark.parametrize(...)` up to 7.7 KiB per test function) are serialized verbatim into `nodes.details` JSON and indexed into FTS5.
3. Even on 100% warm extraction-cache hits, `persist_ms` (~2.2–3.0s) and linker `value_flow` (~490ms, 46% of `link_ms`) dominate rebuild latency.

## Tasks in this milestone

### task: extraction-cache-eviction-and-cli

```yaml
task_ref: extraction-cache-eviction-and-cli
target: "Add bounded size/entry eviction to ExtractionCache with concurrent-safe pruning and expose acdd cache stats/prune subcommands"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/db/writer/cache.rs
  - src/cli/
  - tests/incremental/
  - docs/reference/cli.md
invariants:
  - 'INV-EXTRACTION-CACHE-BOUNDED: Cache stays within configured byte and file ceilings without breaking concurrent readers/writers or failing builds on eviction errors.'
acceptance_criteria:
  - 'AC-1: Exceeding the configured byte/entry budget triggers deterministic oldest-first pruning while preserving recently used entries; `acdd cache stats` and `acdd cache prune` report accurate counts and bytes.'
status: planned
subtasks:
  - subtask_ref: bounded-cache-eviction
    title: "Implement bounded size/entry eviction and stale .tmp sweep in ExtractionCache"
  - subtask_ref: cache-cli-commands
    title: "Add acdd cache stats and acdd cache prune commands with contract tests"
```

### task: node-details-decorator-diet

```yaml
task_ref: node-details-decorator-diet
target: "Bound oversized decorator payloads in nodes.details while preserving decorator identities, framework registrations, and test markers"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/db/writer/
  - tests/core/
  - docs/architecture/performance.md
invariants:
  - 'INV-NODE-DETAILS-BOUNDED: Decorator entries in `nodes.details` preserve callee/marker identity while bounding raw argument payload length.'
acceptance_criteria:
  - 'AC-2: Large multiline decorators (e.g. `@pytest.mark.parametrize(...)`) are stored compactly in `nodes.details` without breaking framework syntax rules, `TestVocabulary` markers, or FTS symbol search.'
status: planned
subtasks:
  - subtask_ref: compact-decorator-metadata
    title: "Bound decorator argument text during extraction while retaining full decorator head and markers"
  - subtask_ref: sqlite-footprint-verification
    title: "Add contract tests verifying decorator preservation and bounded details byte length"
```

### task: value-flow-and-persist-hotpath

```yaml
task_ref: value-flow-and-persist-hotpath
target: "Optimize linker value_flow and SQLite persist_graph hot paths while preserving deterministic Merkle commitments"
contract_revision: 1
depends_on:
  - node-details-decorator-diet
tags:
  - default
scope:
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/pipeline/
  - tests/core/
  - docs/architecture/performance.md
invariants:
  - 'INV-PERF-DETERMINISTIC-MERKLE-SEALING: Optimized linking and persistence produce identical graph edges, coverage rows, and Merkle `output_root`.'
acceptance_criteria:
  - 'AC-3: Profiled hot spots in `value_flow` and `persist_graph` show measurable release-build latency reduction with zero commitment or coverage regressions.'
status: planned
subtasks:
  - subtask_ref: value-flow-hotpath-tuning
    title: "Eliminate redundant allocations and lookups in linker value_flow phase"
  - subtask_ref: persist-graph-batching
    title: "Optimize coverage/edge persistence batching and verify Merkle determinism"
```
