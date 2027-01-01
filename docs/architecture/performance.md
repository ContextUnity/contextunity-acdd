---
id: arch-performance-guidance
title: "Performance Guidance, Search Architecture, and Storage Compaction"
doc_type: architecture
status: active
owners:
  - crates/acdd-code/src/semantic/
  - crates/acdd-code/src/semantic/typed_facts/
  - crates/acdd-code/src/store/writer/
  - crates/acdd-code/src/store/writer/payload_store.rs
  - crates/acdd-code/src/store/writer/seal.rs
  - crates/acdd-code/src/ast/mod.rs
  - crates/acdd-code/src/languages/routes/
  - crates/acdd-code/src/ast/visitor/
  - crates/acdd-code/src/languages/dependency_registry/mod.rs
  - crates/acdd-code/src/languages/mod.rs
  - crates/acdd-code/src/languages/programming/python/projections.rs
  - crates/acdd-code/src/languages/programming/python/syntax_operations/mod.rs
  - crates/acdd-code/src/languages/programming/typescript/projections/
  - crates/acdd-code/src/linker/mod.rs
  - crates/acdd-code/src/linker/resolution/mod.rs
  - crates/acdd-code/src/linker/resolution/value_flow_phase/
  - crates/acdd-code/src/linker/semantic_context/
  - crates/acdd-code/src/pipeline/
invariants:
  - INV-PERF-CATALOG-FACT-STRIPPING
  - INV-PERF-BOUNDED-STAGING-AND-TRIM
  - INV-PERF-FLAT-TREE-CURSOR-WALK
  - INV-PERF-SINGLE-PASS-AST-EXTRACTION
  - INV-PERF-TYPED-SIDECAR-FACTS
  - INV-PERF-SHARED-RULE-CONTEXT-AND-DISPATCH
  - INV-PERF-ZERO-ALLOC-PROJECTION-PROOFS
  - INV-PERF-LANGUAGE-GATED-LINKER-RESOLUTION
  - INV-PERF-RELEASE-SINGLE-CGU
  - INV-PERF-SQLITE-INGESTION-PRAGMAS
  - INV-PERF-DETERMINISTIC-MERKLE-SEALING
  - INV-PERF-CACHE-KEY-BINDING
  - INV-PERF-STAGE-PAYLOAD-SPOOLING
  - INV-PERF-ZERO-CLONE-BATCHED-NODES
  - INV-PERF-DEFERRED-TRANSIENT-NODE-PATHS
  - INV-PERF-OCCURRENCE-ENDPOINT-HASH-REUSE
  - INV-PERF-IN-MEMORY-FILE-LANGUAGE-FALLBACK
  - INV-PERF-COMPACT-EDGE-COVERAGE-MODELS
  - INV-PERF-COMPACT-GRAPH-PATH-POOLING
  - INV-PERF-NORMALIZED-NODE-BINDING-VECTORS
  - INV-PERF-BORROWED-MAP-KEY-EXPORT-INDEXING
  - INV-PERF-ZERO-CLONE-PARALLEL-MODULE-NAME
  - INV-PERF-BORROWED-PATH-DICTIONARY-BULK-INSERT
  - INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE
  - INV-BULK-INDEX-PK-ORDER-AND-COMMITMENT-FASTPATH
  - INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS
---

# Performance Guidance, Search Architecture, and Storage Compaction

## Performance Objectives and Recommended Values

These values are recommendations for profiling and product planning, not repository-wide acceptance gates. Milestone 030 is the sole current contract that admits performance budgets. On the Commerce reference repository, a cold build around 10 seconds is a preferred aspiration.

| Operation / Tool | Recommended median / p95 | Architectural Mechanism |
| :--- | :--- | :--- |
| **Tool Response Baseline** | about 10 / 30 ms | Inventory admission caching and connection reuse |
| **`code_map_search`** | about 30 / 30 ms | SQLite FTS5 BM25 index + exact prefix matching |
| **`ast_grep_search`** | about 30 / 30 ms | Indexed selection for declaration-name queries; bounded source scans for general structural patterns |
| **`code_map_query(operation="tests")`** | about 50 / 50 ms | Bounded graph traversal + lexical fallback |
| **`code_map_query(operation="prove_removal")`** | about 30 / 30 ms | Target-scoped dependency evaluation |

## Cold Build Streaming and Memory Budget

`db::writer::build` overlaps file discovery from `scanner::stream_for_build`, source acquisition and extraction, and SQLite `source_inventory` ingestion. A bounded producer queue applies backpressure while a shared byte budget accounts for queued and active extraction items. Each item's estimate is its scanned source size multiplied by the extraction expansion factor, with saturating arithmetic. A single item larger than the configured budget proceeds only when no other item holds a permit.

The SQLite consumer releases an item's permit after its source inventory row has been inserted. Extracted `TypedFacts` remain available for the cross-file linker and component pass. After global route and component composition, the build encodes each file's canonical facts once in parallel. The final persistence transaction clears provisional source inventory rows, then `persist_files` writes canonical rows in sorted path order, preserving deterministic row order and uniqueness. Scan, worker, or SQLite errors cancel the pipeline, wake blocked stages, join workers, discard the staged database, and leave the previously published database intact.

The build report's `pipeline` object exposes `budget_bytes`, `peak_in_flight_bytes`, `max_item_bytes`, `oversized_admissions`, `extracted_files`, and `ingested_files`. Byte metrics describe the extraction estimate held by permits; they do not represent process RSS. Top-level `scan_ms` measures producer wall time, including time spent waiting for backpressure. `extract_ms` sums worker service time, `sqlite_ingest_ms` measures consumer service time, and `encode_facts_ms` measures the one-time parallel canonical encoding after the composition barrier. Scan, extraction, and SQLite ingestion overlap; encoding follows the semantic barrier.

## Key Architectural Systems

### 1. MCP Admission Inventory Scan Debouncing
By default, ACDD verifies workspace freshness before executing tool requests. Full filesystem walks (`source_inventory`) can add measurable overhead on large workspaces.
- **Debounced Scan Window**: `Server` caches a successful inventory admission for five seconds. Its read boundary reports `inventory_scan_ms: 0.0` on cached admission and retains the timestamp of the last scan. Adapter loading and database identity checks still occur before the cache can be used. MCP responses omit internal timing fields.
- **Invalidation**: Database identity, workspace root, and adapter changes invalidate the cached admission. After the TTL expires, `scan_reusing` checks the full admitted inventory and detects additions, deletions, and edits.

### 2. Hybrid RRF Search (Structural + FTS5 BM25 + Bounded Graph Degree)
`code_map_search` combines structural tier matching, FTS5 BM25 lexical ranking, and bounded non-containment graph-degree centrality via weighted Reciprocal Rank Fusion (`k = 60`):
- **Weighted RRF (`k = 60`).** Ranked search can fuse structural tier rank (`exact_name`, `name_prefix`, `exact_qualified_name`, `name_fragment`), FTS5 BM25 lexical rank, and multi-term AND rank for natural-language queries. The graph signal uses non-containment edge degree (`edges.dst_hash` + `edges.src_hash`, excluding `contains`/`documents`/`references_doc`) over the top 50 pre-ranked candidates. Ties break deterministically by `(rrf_score DESC, match_rank ASC, pd.path ASC, n.line ASC, n.id ASC)`.
- **Candidate caps and count horizon.** `node_search` indexes names, qualified names, paths, docstrings, parameter types, return types, decorators, and distinct module reference expressions. General fuzzy search uses fixed 500-hit FTS and structural shortlists for RRF. All matches remain eligible for pagination. Matches outside the scoring shortlist have zero RRF score. Module `indexed_text` hits sort after concrete matches in both the graph ranking window and the final ordering. A 1,001-row FTS probe determines whether to report the exact total, including on empty continuation pages.
- **Graph reads.** `exact: true` skips reads of `edges` and `shared_owners` during search and navigation. Prefix wildcards such as `dispatch*` use bounded graph degree in RRF ranking. Type filters and arbitrary wildcards such as `*dispatch*` skip graph ranking. `include_pulse: false` skips navigation pulse reads independently of ranking.
- **Documentation and grouping**: Code search excludes Markdown by default. `include_docs` admits documentation; `group_by_file` places each file path once around its returned symbols.

### AST and test discovery
`tests_paged_with_path` bounds graph traversal at depth four and uses lexical test-name matching when the graph has no inbound tests. `ast_grep_search` parses declaration names through the extraction language profile and selects matching symbols through the name index and `files`. Other structural patterns scan the bounded set of indexed files for the requested language and path; `node_search` omits arbitrary function-body literals, so it cannot safely exclude files from general AST searches. The matcher verifies each source digest before matching with tree-sitter and reports its computation limit explicitly.

### 3. Localized Removal Proof
`code_map_query(operation="prove_removal")` evaluates safety strictly within the target's dependency subgraph:
- **Target-Scoped Evaluation**: Checks unresolved calls and references only where the referenced expression matches the target or exists within modules directly depending on the target.
- **Independent Safety Flag**: Returns `safe_to_remove: bool` from the selected nodes' incoming dependencies and target-scoped unresolved references and parse errors. It does not include unrelated workspace-wide diagnostics.

### Linker lookup storage

Per-file import maps borrow scope and alias names instead of cloning them for each import. Qualified symbol lookup reuses local scratch strings across lexical scope walks and imported member candidates; delta top-level checks compare a stripped module prefix without constructing a qualified name.

Delta streams each admitted non-component resolution identity tuple into a truncated SHA-256 digest and compares sorted fixed-size digest sets. This avoids materializing JSON strings for every node during the comparison. Import-frontier facts are cached by owner path and reused during the delta; direct importers are refreshed, while later hops expand only when indexed exports or return contracts prove exposure, with unavailable or ambiguous facts handled conservatively.

Value-flow scopes borrow binding names from typed facts or the original node details when flows are decoded locally. A single write stays inline in `BindingList::One`; a second write promotes the history to `Many` while preserving source order and reaching-write behavior. Compact coverage borrows static diagnostic literals with `Cow<'static, str>`. Conversion to the public graph retains its owned evidence strings and serialization format.

The linker regression seam counts successful allocations of selected name and scope sizes during linking in a private one-thread Rayon pool. Parsing, pool setup, warmup, serialization, and assertions are outside the measured operation. This verifies the specific lookup storage changes without setting a whole-linker allocation or latency budget.

### 4. Database Storage Compaction and Density Guidance
Around 45 KiB per source file or 3 KiB per node are useful reference values when comparing candidates. These are not general acceptance gates; milestone 030 owns its storage gate.
- **Zstandard Compression**: `local_facts` stores complete AST and analysis facts as buffered streaming level-1 Zstd frames. A ratio around 3.5:1 and compressed fact storage around 15 KiB per source file are recommended references. Under `INV-NODE-DETAILS-BOUNDED`, persisted `nodes.details` omits transient linker blobs (`call_sites`, `call_sites_truncated`, `call_sites_unrecorded`, `bindings`, `rebindings`, `assignment_events`), stores compact `{"text": ...}` projections without `expr` AST JSON for `param_types`, `return_type`, `receiver_type`, `field_type`, and `alias_target` (intentionally retaining `impl_trait` intact for duplicate provenance `$.impl_trait.expr.segments`), and bounds multiline/oversized decorator argument payloads while preserving complete callee/marker identity; lint call-site and `TypeExpr` consumers share cached, strictly decoded `LintIndexData::local_facts` (`crates/acdd-code/src/spectrum/lint/types/local_facts.rs`), and delta resolution hydrates complete facts directly from `local_facts`.
- **Compact Statement Skeleton Tuples (v2) & Live Edit Pulse**: `statement_skeletons` (`STATEMENT_SKELETONS_MAGIC` v2) persists compact `(hash, skeleton_hash, token_count, line, end_line)` tuples — including a 25-byte zero-count v2 header for files with empty callables — so duplicate/similarity scans and [`evaluate_edit_pulse`](../../crates/acdd-code/src/reader/codemap/facade.rs) bypass Zstd `local_facts` decompression on warm indexes (falling back to `local_facts` only for cold or pre-UX-005 v1 rows). Representative Git-seeded seam verification on a production-built index with cross-file callers/tests, rules, and `HEAD` baseline confirms `<= 25ms` typical (median) latency under the `<= 30ms` invariant ceiling for 1–3 dirty files.
- **Indexed Edge Persistence**: Bidirectional node traversal uses indexed `edges` (`src_hash`, `dst_hash`). Directory boundary queries start with the indexed path dictionary range, join its nodes, and follow incoming and outgoing edge indexes. Query work depends on the directory's nodes and incident edges, as well as SQLite aggregation and ordering. Ingestion hot paths stream batches without ad-hoc per-edge heap allocations.
- **Index Compaction**: Use SQLite `WITHOUT ROWID` tables for junction tables (`edge_occurrences`, `dependencies`, `shared_owners`).
- **Dictionary Storage**: `nodes` stores path and owner IDs from `path_dictionary`. File and directory filters use the dictionary's indexed text paths and join node rows through `path_id`; lexical path ranges apply to dictionary text. Graph evidence and confidence share `coverage_evidence`. `shared_keys` references node qualified names by node ID; node mutation materializes the original key before its source changes. Readers query canonical tables directly, and commitment hashers resolve dictionary IDs through preloaded maps.
- **Commitment Storage**: `domain_commitments` stores a domain, owner path ID, and 32-byte digest. Cold builds commit imported rows, checkpoint, and create ordinary indexes before sealing. File candidates with at least 8,192 nodes and multiple available Rayon threads compute the four FTS domains on 2–4 scoped workers, bounded by the Rayon thread count. Each worker opens its own read-only connection to the committed stage-private candidate and creates only TEMP vocabulary tables. All workers join before errors propagate, commitments are installed, or publication begins; one transaction installs commitments and the root. Small, in-memory, and single-thread builds compute FTS digests serially. Delta sealing retains its transaction boundary.
- **Phase Timing**: see [Cold-build phase timing and overlap](#cold-build-phase-timing-and-overlap).

### 5. Serialization and Throughput Guidance (ADR 0008)
See [ADR 0008: Merkle Commitments and Compressed Fact Storage](../adr/0008-merkle-commitments-and-compressed-fact-storage.md):
- **Lean Node Details**: Restrict `nodes.details` to selected navigation fields, including `signature`, `doc`, `receiver_name`, explicit decorators, parameter types and declared return types. Report `rows_ms` according to its actual phase scope; it includes broader persistence work rather than only node insertion.
- **Bulk SQLite Ingestion Pragmas**: Cold indexing uses `PRAGMA synchronous = OFF; PRAGMA journal_mode = MEMORY;` on an isolated candidate database. It seals and commits the candidate, finalizes it once in `DELETE` journal mode, and verifies SQLite integrity before atomic publication.
- **Bounded cold fact writes**: Cold builds serialize each complete `local_facts` payload in parallel chunks instead of retaining a workspace-wide second map of compressed payloads. The writer holds at most 500 compressed facts per chunk and inserts each row batch in the existing write transaction, bounded by SQLite's live parameter limit; secondary indexes are created after the bulk load. `sqlite_ingestion` reports the active mode, deferred-index behavior, and effective row-batch size. Graph endpoint caching shares one path allocation across nodes in the same file, avoiding per-node path string copies.
- **Shared coverage preparation**: [`PreparedCoverage`](../../crates/acdd-code/src/store/writer/graph_persistence/coverage.rs) sorts and deduplicates borrowed coverage rows once after retained facts are ready. SQL persistence and logical commitment projection share its module/file language fallback, ambiguous HTML reference ownership, and JavaScript island decisions. Each consumer streams its existing SQL rows or canonical commitment bytes. Delta uses the same preparation through the compatible `persist_graph` entry point and retains its database language fallback and transaction boundary.
- **Cold-build phase timing**: `encode_facts_ms` totals the per-file serialization and compression time performed while `local_facts` rows are batched. `batch_rows` reports the effective local-facts row cap, not the size of every other table's row batch.
- **Throughput Recommendation**: Around 400 files/sec end-to-end and 800 files/sec for extraction are useful initial comparison values. The 10-second Commerce cold-build aspiration helps prioritize phase-level work; it is a gate only where a milestone explicitly admits it.

## Cold Indexing Throughput and Memory Optimizations (Milestone 031)

Milestone 031 (`m-cold-indexing-throughput-and-memory-optimization`) addressed cold-build latency, peak memory spikes, and CPU load on large codebases (demonstrated on the Commerce reference repository of 3,990 files and 130,079 resolved edges). The following architectural mechanisms were delivered:

### 1. Staged Producer-Consumer Pipeline and Byte-Budget Backpressure
- **Pipeline Architecture**: `acdd_code::scanner::stream_for_build` (`crates/acdd-code/src/scanner/mod.rs`) and `acdd_code::pipeline::cold_extraction::run_cold_pipeline` (`crates/acdd-code/src/pipeline/cold_extraction.rs`) overlap filesystem discovery, Rayon worker extraction, and SQLite `source_inventory` ingestion.
- **Byte Accounting**: Ingestion queue bounds operate on dynamic estimated byte budgets derived from `ScannerLimits.memory_budget_mb` (`crates/acdd-core/src/config/`) or the `ACDD_MEMORY_BUDGET_MB` environment variable (`MemoryPermit` in `crates/acdd-code/src/store/writer/`). Each file's permit accounts for its scanned file size multiplied by the extraction expansion factor. A single oversized item is admitted only when no other item holds an active permit, preventing memory exhaustion on massive generated or bundled files while guaranteeing progress without deadlocks.

### 2. Lean SymbolCatalog Decomposition and Streaming Storage Payloads
- **Decoupled Linking State**: Historically, `TypedFacts` retained full AST details (`value_flow`, `bindings`, `rebindings`, `param_types`, and span details) in a workspace-wide map during global cross-file linking. Milestone 031 replaced this with `SymbolCatalog` (`crates/acdd-code/src/semantic/typed_facts/catalog.rs`, `crates/acdd-code/src/linker/model/compact.rs`, `crates/acdd-code/src/linker/mod.rs`).
- **Catalog Admission**: Workers invoke `SymbolCatalog::insert_typed(...)` to omit storage-only detail fields and duplicate storage payloads. The linking catalog retains native binding metadata and typed flows needed for resolution.
- **Precomputed Staged Storage**: Heavyweight storage rows are precomputed during extraction and Zstd-compressed into `PreparedCatalogStorage` within `StagedFilePayload` (`crates/acdd-code/src/store/writer/`).
- **Bounded Chunk Hydration**: In `populate_owned` (`crates/acdd-code/src/store/writer/mod.rs`, `crates/acdd-code/src/store/writer/ingest/mod.rs`), `LoadedCatalogFile` structures are loaded and persisted in bounded parallel chunks of up to 500 files (`MAX_MULTI_VALUE_BATCH_ROWS = 500`). Each payload chunk is dropped immediately after SQLite insertion, preventing simultaneous coexistence of raw ASTs and database rows.

### 3. Allocator Arena Trimming

The ten direct allocator trims delivered in milestone 031 remain at their
indexing batch boundaries. MCP dispatch adds no per-request trim or duplicate
trim after a completed cold build or delta.

`malloc_trim(0)` attempts to release whole free pages; it does not free live
objects or guarantee a reduction in RSS. It is thread-safe but traverses arenas
under allocator locks and can issue `madvise`/`sbrk` calls. Reusing released pages
can require additional kernel work. These costs follow from the
[glibc implementation](https://github.com/bminor/glibc/blob/master/malloc/malloc.c)
and the [API contract](https://man7.org/linux/man-pages/man3/malloc_trim.3.html).
These costs keep trimming at batch boundaries; a lower RSS alone does not prove
better request latency.

- **Glibc Arena Reclamation**: Multi-threaded Rayon workloads cause glibc thread arenas to retain fragmented memory long after transient ASTs and serialization buffers are freed.
- **Explicit Trimming**: `trim_allocator` (`libc::malloc_trim(0)`) is invoked at indexing batch boundaries. In milestone 031 this dropped Commerce peak RSS from `~1,503.5 MB` to `766–785 MB`.
- **Budget-gated trimming (PF-009)**: every intermediate trim goes through [`trim_allocator_over_budget`](../../crates/acdd-core/src/platform/sys.rs), which trims only when [`exceeds_memory_budget`](../../crates/acdd-core/src/platform/sys.rs) holds. The same predicate decides whether the linker packs `GraphPart`s; [`resolve`](../../crates/acdd-code/src/linker/resolution/mod.rs) samples it every 64 files and latches the result. The single unconditional trim is the post-commit one in [`populate_owned`](../../crates/acdd-code/src/store/writer/mod.rs).
- **Memory budget**: `memory_budget_mb` (or `ACDD_MEMORY_BUDGET_MB`) sets the budget; `-1` lifts it, so no intermediate trim or packing runs. Without a configured value the budget is one third of available memory, clamped to 64 MiB..1.5 GiB. An unreadable resident set, including every non-Linux host, counts as over budget. The 1.5 GiB value is a fallback ceiling, not a peak-RSS target.

### 4. SQLite Turbo-Ingestion Mode
- **Isolated Staged PRAGMAs**: `prepare_pipeline_schema` (`crates/acdd-code/src/store/writer/`) configures candidate SQLite databases with:
  ```sql
  PRAGMA journal_mode = MEMORY;
  PRAGMA synchronous = OFF;
  PRAGMA temp_store = MEMORY;
  PRAGMA cache_size = -<cache_kb>;
  PRAGMA cache_spill = ON;
  ```
  where `cache_kb` is bounded by memory limits (`sqlite_cache_size_kib`).
- **Deferred Secondary Indexes (`deferred-index-batched`)**: Secondary table indexes (`idx_nodes_path_id`, `idx_nodes_kind`, `idx_nodes_canonical`, `idx_edges_src_hash`, `idx_edges_dst_hash`, etc.) are created only *after* bulk rows have been inserted via multi-value batches.
- **Journal Finalization**: After indexing and sealing, `populate_owned` restores `PRAGMA synchronous = NORMAL;`. `PipelineDbSession::finalize_and_close` then checkpoints, switches the candidate to `PRAGMA journal_mode = DELETE;` once, confirms the mode, and closes the handle, so the published database is a self-contained file without `-wal`/`-shm` sidecars.

### 5. Hybrid In-Memory Merkle Commitment Sealing
- **In-Memory Leaf Hashing**: [`file_domain_leaves`](../../crates/acdd-code/src/store/writer/seal.rs) and [`logical_domain_leaves`](../../crates/acdd-code/src/store/writer/seal.rs) hash logical records from in-memory projections and persistence buffers.
- **13 Logical Domains**: Commitments for `files`, `source_inventory`, `nodes`, `edges`, `edge_occurrences`, `dependencies`, `resolution_coverage`, `coverage_language_counts`, `coverage_owner_language`, `doc_sections`, `shared_owners`, `errors`, and `local_facts` are computed directly from in-memory projections and streaming buffers. This cut `seal_ms` from `~1,012 ms` down to `~75–112 ms`.
- **Four independent FTS domains**: [`fts_commitment_digests`](../../crates/acdd-code/src/store/commitments/snapshot.rs) uses the existing FTS domain list for `node_search_postings`, `node_search_config`, `doc_search_postings`, and `doc_search_config`. Posting digests retain the canonical vocabulary streaming or sorted fallback encoding and document-size/owner validation. Config digests retain their canonical SQL encoding.
- **Independent FTS Sealing Scaling**: [`fts_commitment_digests`](../../crates/acdd-code/src/store/commitments/snapshot.rs) evaluates the four independent FTS domains (`node_search_postings`, `node_search_config`, `doc_search_postings`, and `doc_search_config`) concurrently via bounded stage-private read-only SQLite connections on committed databases with >=8,192 nodes. This eliminates serial SQLite virtual table scan bottlenecks and achieves sub-second commitment sealing (`index_and_seal_ms < 1,000 ms`) while preserving 100% bit-identical Merkle roots.
- **Unified Coverage Preparation**: [`PreparedCoverage`](../../crates/acdd-code/src/store/writer/graph_persistence/coverage.rs) shares borrowed deduplicated coverage facts between SQL persistence and in-memory logical commitment projection, avoiding duplicate sorting passes and allocations.
- **Correctness evidence**: `parallel_owner_sealing_matches_serial_encoding_and_thread_counts` in `tests/commitment_integrity.rs` compares every persisted domain and owner digest across one, two, and four threads and against the SQL sealing oracle. Its SQLite authorizer observes stage-private read-only FTS access and verifies that a reader failure preserves the published database.

### 6. Binary Local-Facts Reuse and Worktree Delta Overlays (Replacing `ExtractionCache`)
- **Retired `ExtractionCache`**: The standalone `~/.cache/contextunity-acdd/extractions` disk mirror (`db/writer/cache.rs`) was retired in `PF-007` in favor of two canonical SQLite-backed reuse paths: compatible linked-workspace `local_facts` reuse ([`LinkedLocalFactsIndex`](../../crates/acdd-code/src/store/reader/linked_facts.rs), which also reuses a repeat cold build's own previous rows when the build fingerprint matches) and per-worktree delta overlays anchored to `base_tree_oid` (`crates/acdd-code/src/store/facade/overlay.rs`). Hydration restores statement skeleton hashes from `statement_skeletons`, because `local_facts` does not encode them; a missing or mismatched row falls back to extraction.
- **Reuse Key Identity**: Reuse checks bind source SHA-256 digest, grammar/schema compatibility, `INDEX_SEMANTICS_VERSION`, and ruleset/manifest digest (including bundled framework manifests via `build.rs` and `crates/acdd-code/src/languages/dependency_registry/mod.rs`), plus `base_tree_oid` for linked Git worktree overlays.
- **Direct Binary Codecs**: [`BinaryEncode`](../../crates/acdd-code/src/semantic/typed_facts/binary.rs) and [`BinaryDecode`](../../crates/acdd-code/src/semantic/typed_facts/binary.rs) encode borrowed record fields without intermediate cloned DTOs into canonical `ACDD-LOCAL-FACTS\0\x07` payloads persisted inside SQLite `local_facts` and staged via [`PreparedCatalogStorage`](../../crates/acdd-code/src/store/writer/payload_store.rs).

### 7. Single-Pass AST Extraction and Native Typed Sidecar Facts
- **Incremental Lexical Route Binding**: [`RouteContextBuilder`](../../crates/acdd-code/src/languages/routes/bindings.rs) and [`SinglePassExtractor`](../../crates/acdd-code/src/ast/visitor/model.rs) collect lexical bindings, string/list/dict tables, and Python write assignments directly inside the primary `visitor::walk` pass instead of running a standalone `collect_lexical_bindings` pre-pass or recursive subtree walks per file.
- **Native Typed Fact Stores**: [`SemanticStore`](../../crates/acdd-code/src/semantic/typed_facts/semantic_store.rs) and [`FlowStore`](../../crates/acdd-code/src/semantic/typed_facts/flow_store.rs) hold [`SemanticFact`](../../crates/acdd-code/src/semantic/relations.rs) and [`ValueFlowFacts`](../../crates/acdd-code/src/semantic/types/model.rs) in native Rust structs (`TypedFacts`) during extraction and [`SymbolCatalog`](../../crates/acdd-code/src/semantic/typed_facts/catalog.rs) linking. Persisted `local_facts` rows store typed facts directly in their binary frame (`ACDD-LOCAL-FACTS\0\x07`); public JSON projection remains a separate storage boundary.
- **Optional Scope Storage**: [`FrameworkScopeFacts`](../../crates/acdd-code/src/semantic/types/model.rs) groups less common framework, template and collection vectors in an optional box. [`NodeSemanticEntry`](../../crates/acdd-code/src/models/semantic.rs) holds admitted bindings, rebindings and parameter types natively. Public JSON remains flat, retains parameter order and preserves malformed raw metadata.
- **Single-Pass Linker Post-Processing**: [`link_compact_with_typed_registry`](../../crates/acdd-code/src/linker/mod.rs) fuses value-flow propagation, uncertainty collection, and fault aggregation into a single pass over `all.values()`.

### 8. Shared Rule-IR Dispatch and Zero-Allocation Proof Lookups
- **Workspace-Scoped `Arc<LanguageContext>`**: [`DependencyRegistry`](../../crates/acdd-code/src/languages/dependency_registry/registry.rs) builds [`LanguageContext`](../../crates/acdd-code/src/languages/context.rs) per effective workspace/manifest scope and shares it via `Arc` across files without cloning `Vec<SyntaxRule>` per file. Python [`prepare_file`](../../crates/acdd-code/src/languages/programming/python/syntax_operations/mod.rs) prepares per-file render/import candidates while borrowing that shared context.
- **Grammar-Sized Tables**: [`CompiledSyntaxGrammar`](../../crates/acdd-code/src/languages/types/grammar.rs) and [`CompiledRuleIR`](../../crates/acdd-code/src/languages/context.rs) dispatch by numeric kind ID through vectors sized by the actual grammar's node-kind count. Warm parser reuse also covers Vue script islands and HTML JavaScript fragment import scans through [`with_warm_parser`](../../crates/acdd-code/src/languages/types/mod.rs).
- **Indexed AST Kind & Callee Dispatch**: [`extract_projections`](../../crates/acdd-code/src/languages/programming/typescript/projections/mod.rs) and [`extract_with_frontier`](../../crates/acdd-code/src/languages/programming/python/projections.rs) pre-index declarative projection rules by AST node `kind` (`call_expression`, `jsx_Element`, `pair`, `decorator`) and callee/member name instead of scanning all rules linearly on every AST node.
- **Zero-Allocation Proof Maps**: Python projection proofs in [`observe_import`](../../crates/acdd-code/src/languages/programming/python/projections.rs) and [`Proof`](../../crates/acdd-code/src/languages/programming/python/projections.rs) store imported statement lines and constructors in borrowed-key memo maps (`ImportProofMemo`) so per-call and per-attribute `Proof::imported` / `Proof::api` checks query borrowed `&str` keys without allocating `String`s on the heap.

### 9. Language-Gated Linker Resolution and Semantic Context Memoization
- **Per-File Language Context Binding**: [`resolve`](../../crates/acdd-code/src/linker/resolution/mod.rs) binds `file_language_context = dependency_registry.language_context_for_path(path)` once at the top of the per-file `all.par_iter()` closure and reuses it across all candidate resolutions in that file.
- **Strict Language Profile Gating**: HTML template rule vectors and builtin template evidence construction in [`phase_value_flow`](../../crates/acdd-code/src/linker/resolution/value_flow_phase/mod.rs) are gated on the active HTML profile so non-HTML files and non-HTML references incur no template-rule preparation or evidence formatting.
- **Shared Semantic Context Rule Tables**: [`Context`](../../crates/acdd-code/src/linker/semantic_context/context.rs) memoizes `Arc<ReceiverTypes>`, `Arc<ArgumentFactories>`, and `implicit_builtins` (`Arc<ImplicitBuiltinMap>`) per `(Arc::as_ptr(&rules), language)` key and Python `hierarchy_results` per `Arc::as_ptr(&rules)` (retaining pinned `Arc<LanguageContext>` clones for the pass lifetime to prevent ABA pointer reuse) instead of rescanning `syntax_rules` and cloning `HashMap<String, String>` for every file path in the workspace.
- **Single Codegen Unit Release Profile**: `Cargo.toml` configures `[profile.release]` with `codegen-units = 1` and `lto = "thin"` so hot loops across `ast`, `languages`, and `linker` inline across module boundaries.

### 10. Pipeline Hot-Path and Peak-RSS Optimizations
- **Zero-Allocation Route Mismatch Matching**: `has_client_route_mismatch` in `crates/acdd-code/src/linker/html/relations.rs` traverses URL paths using parallel iterators without heap vector allocations, verifying segment counts and parameter boundaries inline.
- **Segment-Length Route Candidate Pre-Filtering**: `RouteIndex` in `crates/acdd-code/src/linker/framework/routes.rs` indexes routes by segment count (`entries_by_len`), allowing `matching_routes_in_context` to filter candidate evaluations to matching lengths immediately and eliminating duplicate candidate scans in `match_request_route`.
- **Pre-Indexed HTML Rule Operation Dispatch**: HTML extraction in `crates/acdd-code/src/languages/markup/html/mod.rs` pre-indexes `HtmlRequestAttributes` and `TemplateNamedRoute` rule families once per file context, avoiding linear syntax ruleset scans on every HTML tag and template directive.
- **Direct Borrowed Storage Node Serialization**: `prepare_catalog_storage_with_facts` in `crates/acdd-code/src/store/writer/` serializes storage nodes directly from borrowed `TypedFacts.nodes` without cloning intermediate `Node` records or heap strings.
- **Bounded Owner-Group Scratch Buffer for Dependency Sealing**: `project_dependency_domain` in `crates/acdd-code/src/store/writer/seal.rs` processes contiguous owner slices from sorted dependencies using a single reusable scratch row buffer, bounding peak auxiliary RSS to $O(\text{largest owner group})$.
- **Batch SQL Statement Shape Reuse**: `insert_multi_value_batch` in `crates/acdd-code/src/store/writer/batch.rs` uses `prepare_cached` to reuse compiled SQLite statement shapes across manual node/fact flush paths.

### 11. PF-009 Cold-Build Architecture (schema 21)

- **Sorted bulk inserts**: cold `edges` and `shared_keys` rows are written in `WITHOUT ROWID` primary-key order. Coverage dictionary IDs follow sorted text, their `UNIQUE` indexes are created after the load, and `node_search` is optimized to one FTS5 segment inside the ingest transaction.
- **Storage diet**: schema 21 drops `idx_coverage_external` (counts come from `coverage_language_counts`) and stores only resolved rows in `dependencies`; external and unresolved dependencies are derived from `resolution_coverage`.
- **Parallel linking**: typed `ReceiverHint` call results replace the encoded sentinel, forwarding resolves each visible module name once, and the linker builders run in parallel with deterministic merge order.
- **Extraction**: Rust value-flow scope facts are keyed by byte range, so consumers do not re-walk ancestors per node.

#### Cold-build phase timing and overlap

Cold `populate_owned` runs the linker on its own thread while the main thread writes graph-independent rows (`files`, `shared_*`, `doc_sections`, FTS5) inside the same transaction; `nodes` and graph rows follow the linked graph. After the commit, FTS5 commitment digests run on reader connections while `CREATE INDEX` runs on the writer.

| Report key | Measures |
| :--- | :--- |
| `link_ms` | Linker wall time; overlaps the graph-independent writes. |
| `rows_ms` | Row transaction wall time, excluding the wait for a slower linker. |
| `indexes_ms` | Deferred `CREATE INDEX` wall time. |
| `seal_fts_ms` | FTS digest wall time beyond index creation (the overlapped part is not counted). |
| `seal_ms` | Projection seal and commitment installation after the digests. |
| `index_and_seal_ms` | Wall time from the start of index creation through sealing. |
| `persist_ms` | Writer wall time from transaction start through sealing, excluding the link wait. |

Phase values overlap, so their sum exceeds elapsed time. Compare new measurements against the same host profile; see [benchmarks](../../benchmarks/README.md).

#### Measured release build of this repository

The baseline is schema 20 before PF-009; the result is a schema 21 release build on the same host.

| Measurement | Baseline | PF-009 |
| :--- | ---: | ---: |
| Cold build | 9,583 ms | 6,565 ms (-31.5%) |
| Repeat build with local-facts reuse (1,397 `local_facts_hits`, identical `output_root`) | - | 5,010 ms (-47.7% against the baseline cold build) |
| `link_ms` | 3,946 ms | 2,589 ms |
| `value_flow` | 2,335 ms | 1,520 ms |
| `namespace+exports` | 422 ms | 241 ms |
| `semantic+members` | 262 ms | 115 ms |
| `merge+sort` | 223 ms | 110 ms |
| `interner` | 140 ms | 97 ms |
| `persist_ms` | 3,817 ms | 3,060 ms |
| `persist_files` | 1,196 ms | 768 ms |
| `coverage_dictionaries` | 281 ms | 109 ms |
| `seal_fts_ms` | 334 ms | 9.6 ms |
| `index_and_seal_ms` | 839 ms | 532 ms |
| `extract_cpu_ms` | 22,842 ms | 20,356 ms |
| `extract_wall_ms` (repeat build) | 1,537 ms | 297 ms |
| `restore_payload_ms` | ~245 ms | 102 ms |
| Database size | 185 MB | 159 MB (-14.1%) |
| Default memory budget (`memory_budget_bytes`; `-1` lifts it) | 4.71 GB | 1.50 GiB fallback cap |

#### Regression guards

The rules live in [`.acdd/lint/rules.yaml`](../../.acdd/lint/rules.yaml) with fail/pass fixtures (`acdd lint eval`).

| Rule | Guards |
| :--- | :--- |
| `PERF-NO-DUPLICATE-THEN-WITH` | A comparator chain never repeats a `.then_with` step. |
| `PERF-NO-SERDE-JSON-HOT-PATH` | No `serde_json` codec calls in the linker or programming-language extractors. |
| `PERF-NO-ENCODED-RECEIVER-SENTINEL` | No `"value:{json}"` call-receiver sentinel. |
| `PERF-TABLE-SINGLE-WRITER-{SHARED-KEYS,EDGES,COVERAGE,DEPENDENCIES}` | Each table keeps its fixed writer modules. |
| `PERF-JOURNAL-MODE-SINGLE-OWNER` | `journal_mode=DELETE` stays in the pipeline and delta sessions. |
| `PERF-RAW-TRIM-CONFINED` | Raw `trim_allocator()` only in `sys.rs` and `db/writer/mod.rs`. |
| `PERF-NO-RSS-PROBE-IN-RESOLUTION` | Per-file resolution does not read `/proc/self/status` unsampled. |
| `PERF-AST-NO-ANCESTOR-FACT-LOOKUP` | No `parent()` ancestor walks in `ast/` or `languages/` that look up scope facts by node ID. |
| `PERF-AST-NO-MANUAL-CURSOR-DESCENT` | Manual `TreeCursor` descent stays confined to `ast/walk.rs` and existing bounded helpers. |
| `PERF-RAYON-CONFINED` | `rayon` usage stays confined to top-level parallel owners in `crates/acdd-code/src` (including only live parallel linker owners; never inside `ast/` or `languages/`). |
| `PERF-SIDECAR-NO-DURABLE-FSYNC` | Advisory sidecar writers (`store/cache.rs`, `store/metrics.rs`) use `WriteDurability::AtomicRename` and never call durable `atomic_write`/`atomic_write_if` or `WriteDurability::Durable`. |
| `PERF-COMMITMENTS-NO-JSON-REPARSE` | Commitment snapshotting and hashing (`store/commitments/**`) never re-parse JSON via `serde_json::from_str` or `serde_json::from_slice`. |
| `PERF-PUBLISH-NO-ADAPTER-RELOAD` | `publish_staged_generation` never reloads YAML adapters (`load_adapter_with_lint`) or re-runs `validate_code_map_target` under `generation_lock`. |

Contract tests cover what rules cannot read from source: `WITHOUT ROWID` keys, absent inline `UNIQUE`, absent `idx_coverage_external`, and no `dependencies` rows without a target (`crates/acdd-code/tests/core/compact_schema.rs`), plus the single FTS5 segment (`crates/acdd-code/tests/commitment_integrity/parallel_sealing.rs`). The table rules resolve a table by its unique SQL name, so a second indexed `CREATE TABLE` with the same name disables them; keep fixture table names distinct.

---

## Empirically Evaluated and Rejected Optimizations

During Milestone 031, multiple plausible optimization hypotheses were empirically evaluated on the control repository (`commerce-release-update`, 3,990 files, 3.3M AST nodes) using hardware `perf record`, paired repeat benchmarks, and GNU `time -v`. The following approaches were definitively rejected based on measured regressions or invariant violations:

| Candidate Optimization | Evaluated Scope / Symbol | Measured Result | Rejection Rationale |
| :--- | :--- | :--- | :--- |
| **Uncompressed In-Memory `PreparedCatalogStorage` (`direct-rows`)** | `StagedFilePayload` in `crates/acdd-code/src/store/writer/` | Wall: `9.907s`, Peak RSS: **`869.5 MB`** | Violated strict `< 800 MB` memory ceiling (+85 MB overshoot). Zstd frame compression on staged rows is mandatory. |
| **Length-Prefixed Binary Packing (`packed-rows`)** | `prepare_catalog_storage` & `LoadedCatalogFile` | Paired user CPU: **`+1.38%`**, CPU load: **`+2.02%`** | Manual `u32` packing and scalar node cloning from `SymbolCatalog` increased allocation and slicing overhead compared to direct JSON serialization. |
| **Temporary SQLite Staging Table (`catalog_payloads`)** | Intermediate table in staged SQLite candidate | Wall time regressed by **`+6.2%`** | SQLite B-tree write and deserialize overhead exceeded in-memory compressed chunk queuing. |
| **Concurrent Merkle Leaf Hashing with SQLite Index Creation** | `seal::logical_domain_leaves` overlapped with `CREATE INDEX` | Wall time regressed by **`+3.8%`** | Parallel Rayon CPU hashing and SQLite B-tree sort contended for memory bandwidth and allocator mutexes. |
| **Parallel Posting Sorting (`par_sort_unstable_by_key`) & Removal of `term_map` in FTS Sealing** | `crates/acdd-code/src/store/commitments/mod.rs` | Deterministic root mismatch (`INV-DETERMINISTIC-MERKLE` failed) | FTS5 C-API emits tokens in document order. Monotonic dictionary sorting `(term, docid, col, pos)` is required for `acdd-owner-sha256-v2` bit identity. |
| **Tree-Sitter `QueryCursor` (S-Expression byte-code engine)** | Historical `QueryCursor` probe (`benchmarks/`), `tree_sitter::QueryCursor` | **`2.90x slower`** (`5.18s` vs `1.78s` for 3.3M nodes) | General AST queries (`"(_) @node"`) incur heavy query-state machine allocations and capture tracking compared to flat cursor iteration. |
| **Leaf-Count Pre-check Guard (`named_child_count() == 0`)** | `crates/acdd-code/src/ast/visitor/mod.rs` (`walk`) | **`5.89% slower`** (`1.89s` vs `1.78s`) | Calling `ts_node_named_child_count` before `goto_first_child` adds a redundant C FFI transition per node. |
| **Lazy `symbol_name` Parent Node Lookup** | `crates/acdd-code/src/ast/mod.rs` | Wall: **`+1.47%`**, User CPU: **`+2.33%`** | Deferring parent lookup via `or_else` did not eliminate AST traversal and disrupted branch prediction in extraction hot loops. |
| **Filtering Python Initializers (`__init__.py`) or Config Files** | `crates/acdd-code/src/scanner/mod.rs` | Broken re-exports and Merkle root divergence | Commerce contains 202 `__init__.py` files containing package exports and module docstrings; skipping them breaks 130,079 graph edges. |
| **Parallelizing Initial `evaluate` in `ValueFlowIndex`** | `crates/acdd-code/src/linker/value_flow/initialize.rs` | Order-dependent state divergence & non-deterministic resolution | Later bindings observe earlier writes and parent scope mutations in source order, and update shared state (`collection_elements`). The subsequent epoch reducer has a bounded iteration limit and cannot recover altered initial evaluation states. |

---

## Model and Agent Invariants (Immutable Guidelines)

Autonomous agents, builders, and language models modifying ACDD indexing or storage components must strictly adhere to the following invariants. These rules are tied directly to concrete code symbols and protected by compiler checks and regression seams:

> [!IMPORTANT]
> Invariant: Symbol Catalog Fact Stripping
>
> In `crates/acdd-code/src/pipeline/cold_extraction.rs` (`run_cold_pipeline`) and `crates/acdd-code/src/semantic/typed_facts/catalog.rs` (`SymbolCatalog::insert_typed`), encode full storage facts into compressed `PreparedCatalogStorage` within extraction workers. Call `insert_typed` (`retain_storage = false`) for cold catalog admission to remove storage-only details and omit duplicate storage payloads. Preserve native binding metadata and typed flows required for linking; retain no additional workspace-wide full-facts copy.

- INV-PERF-CATALOG-FACT-STRIPPING: Remove storage-only details and duplicate storage payloads during cold catalog admission while retaining typed resolution facts. [`run_cold_pipeline`](../../crates/acdd-code/src/pipeline/cold_extraction.rs) [`SymbolCatalog`](../../crates/acdd-code/src/semantic/typed_facts/catalog.rs).

> [!IMPORTANT]
> Invariant: Bounded Chunk Persistence and Allocator Trimming
>
> In `crates/acdd-code/src/store/writer/mod.rs` (`populate_owned`), keep `StagedFilePayload.storage_rows` Zstandard-compressed during staging; `prepare_catalog_storage` uses compression level -3. Ingestion must process files in bounded batches of at most 500 rows (`MAX_MULTI_VALUE_BATCH_ROWS = 500`), removing payloads from memory prior to database insertion. Keep the budget-gated `trim_allocator_over_budget` calls at intermediate boundaries and the unconditional `trim_allocator` after the row commit.

- INV-PERF-BOUNDED-STAGING-AND-TRIM: Keep staged file rows Zstandard-compressed, drain payloads in bounded batches, trim at intermediate boundaries only over the memory budget, and trim once unconditionally after the row commit. [`StagedFilePayload`](../../crates/acdd-code/src/store/writer/mod.rs) [`populate_owned`](../../crates/acdd-code/src/store/writer/mod.rs).

> [!IMPORTANT]
> Invariant: Tree-Sitter AST Traversal Loop Integrity
>
> In `crates/acdd-code/src/ast/visitor/mod.rs` (`walk`), tree traversal must remain a flat iterative loop over `tree_sitter::TreeCursor` (`goto_first_child`, `goto_next_sibling`, `goto_parent`). Agents must not replace `walk()` with `tree_sitter::QueryCursor` or introduce per-node FFI guards like `named_child_count() == 0`. The traversal must yield balanced `(node, entering)` events required by `SinglePassExtractor` and `ScopeAnalysis`.

- INV-PERF-FLAT-TREE-CURSOR-WALK: Traverse syntax trees with a flat iterative `TreeCursor` loop yielding balanced `(node, entering)` events without `QueryCursor` state machines or per-node `named_child_count` FFI pre-checks. [`walk_in_order`](../../crates/acdd-code/src/ast/walk.rs) [`SinglePassExtractor`](../../crates/acdd-code/src/ast/visitor/model.rs).

> [!IMPORTANT]
> Invariant: Single-Pass AST Extraction Without Pre-Pass Walks
>
> In `crates/acdd-code/src/ast/visitor/model.rs` (`SinglePassExtractor`) and `crates/acdd-code/src/languages/routes/bindings.rs` (`RouteContextBuilder`, `RouteContext`), lexical route bindings, string/list/dict tables, and local write targets must be accumulated incrementally during the primary `visitor::walk` pass and finalized on exit via `RouteContextBuilder::finish`. Agents must never introduce standalone full-file AST pre-passes or recursive subtree walks per file or per node.

- INV-PERF-SINGLE-PASS-AST-EXTRACTION: Accumulate lexical route bindings and local write targets incrementally inside `SinglePassExtractor` via `RouteContextBuilder` during `walk_in_order_with_ancestors`; never run standalone full-tree AST pre-passes or secondary `TreeCursor` subtree walks outside `ast/walk.rs` and existing bounded helpers (`PERF-AST-NO-MANUAL-CURSOR-DESCENT`). [`walk_in_order_with_ancestors`](../../crates/acdd-code/src/ast/walk.rs) [`SinglePassExtractor`](../../crates/acdd-code/src/ast/visitor/model.rs) [`RouteContextBuilder`](../../crates/acdd-code/src/languages/routes/bindings.rs) [`RouteContext`](../../crates/acdd-code/src/languages/routes/bindings.rs).

> [!IMPORTANT]
> Invariant: Native Typed Sidecar Facts Without Intermediate JSON
>
> In `crates/acdd-code/src/semantic/typed_facts/mod.rs` (`SemanticStore`, `FlowStore`, `TypedFacts`), keep semantic and value-flow facts in native typed stores during extraction and linking. Preserve binary `local_facts` codec compatibility in `crates/acdd-code/src/semantic/typed_facts/{mod,binary}.rs` and hydrate typed stores when loading; `crates/acdd-code/src/store/writer/payload_store.rs` separately owns prepared catalog staging spools. Public and legacy compatibility views retain their existing serialization and malformed-evidence behavior.

- INV-PERF-TYPED-SIDECAR-FACTS: Use native typed stores for in-memory extraction and linking, preserving typed `local_facts` codec and public compatibility boundaries. [`encode_facts`](../../crates/acdd-code/src/semantic/typed_facts/mod.rs) [`decode_facts`](../../crates/acdd-code/src/semantic/typed_facts/mod.rs) [`SemanticStore`](../../crates/acdd-code/src/semantic/typed_facts/semantic_store.rs) [`FlowStore`](../../crates/acdd-code/src/semantic/typed_facts/flow_store.rs) [`TypedFacts`](../../crates/acdd-code/src/semantic/typed_facts/bundle.rs).

> [!IMPORTANT]
> Invariant: Shared Workspace Rule-IR Context and Indexed AST Dispatch
>
> Share effective rule tables through `Arc<LanguageContext>` per workspace/manifest scope and index declarative candidates by AST kind and callee/member name. Keep source-dependent render/import preparation per file through `prepare_file`. Reuse the shared rule vectors rather than cloning `Vec<SyntaxRule>` per file or scanning all rules on every AST node.

- INV-PERF-SHARED-RULE-CONTEXT-AND-DISPATCH: Share compiled rule tables via `Arc<LanguageContext>` per workspace scope and index declarative projection rules by AST node kind and callee/member name instead of scanning all rules per node. [`DependencyRegistry`](../../crates/acdd-code/src/languages/dependency_registry/registry.rs) [`LanguageContext`](../../crates/acdd-code/src/languages/context.rs) [`extract_projections`](../../crates/acdd-code/src/languages/programming/typescript/projections/mod.rs).

> [!IMPORTANT]
> Invariant: Zero-Allocation Projection Proof Lookups
>
> In `crates/acdd-code/src/languages/programming/python/projections.rs` (`observe_import`, `Proof`), per-call and per-attribute projection proofs (`Proof::imported`, `Proof::api`) must query borrowed-key memo maps (`ImportProofMemo`) and pre-indexed import heads without allocating owned `String` keys inside per-node or per-reference proof predicates.

- INV-PERF-ZERO-ALLOC-PROJECTION-PROOFS: Query borrowed-key memo maps in extractor proof predicates without allocating owned `String` keys per call or reference. [`observe_import`](../../crates/acdd-code/src/languages/programming/python/projections.rs) [`Proof`](../../crates/acdd-code/src/languages/programming/python/projections.rs).

> [!IMPORTANT]
> Invariant: Language-Gated Linker Resolution and Memoized Semantic Context
>
> In `crates/acdd-code/src/linker/resolution/mod.rs` (`resolve`) and `resolution/value_flow_phase/` (`phase_value_flow`), `crates/acdd-code/src/languages/dependency_registry/registry.rs` (`language_context_for_path`), `crates/acdd-code/src/linker/semantic_context/` (`Context`), and `crates/acdd-code/src/linker/mod.rs` (`link_compact_with_typed_registry`), the registry and linker must memoize `language_context_for_path` per directory scope, bind contexts once per file, avoid reconstructing package-scope keys per reference, gate language-specific template rules and evidence builders behind the active language profile, memoize `ReceiverTypes`, `ArgumentFactories`, and `implicit_builtins` per shared `Arc<LanguageContext>` (retaining pinned `Arc<LanguageContext>` clones for the pass lifetime), and fuse post-resolution `all.values()` passes.

- INV-PERF-LANGUAGE-GATED-LINKER-RESOLUTION: Memoize `language_context_for_path` per directory scope in `DependencyRegistry`, bind contexts once per file in `resolve`, gate HTML template rule vectors and `template_evidence` behind active HTML guards, memoize `Context` rule tables per pinned `Arc<LanguageContext>`, and fuse post-resolution `all.values()` passes in `link_compact_with_typed_registry`. [`DependencyRegistry`](../../crates/acdd-code/src/languages/dependency_registry/registry.rs) [`resolve`](../../crates/acdd-code/src/linker/resolution/mod.rs) [`phase_value_flow`](../../crates/acdd-code/src/linker/resolution/value_flow_phase/mod.rs) [`Context`](../../crates/acdd-code/src/linker/semantic_context/context.rs) [`link_compact_with_typed_registry`](../../crates/acdd-code/src/linker/mod.rs).

> [!IMPORTANT]
> Invariant: Single Codegen Unit Release Optimization
>
> In `Cargo.toml` (`[profile.release]`), production builds must keep `codegen-units = 1` and `lto = "thin"` enabled so cross-module hot paths in `SinglePassExtractor`, `DependencyRegistry`, and `resolution::resolve` inline fully. Increasing `codegen-units` degrades cold-build indexing throughput and inflates CPU cycles across AST and linker loops.

- INV-PERF-RELEASE-SINGLE-CGU: Keep `codegen-units = 1` and `lto = "thin"` in `[profile.release]` so cross-module AST extraction and linker resolution loops inline in release binaries. [`run_cold_pipeline`](../../crates/acdd-code/src/pipeline/cold_extraction.rs) [`resolve`](../../crates/acdd-code/src/linker/resolution/mod.rs).

> [!IMPORTANT]
> Invariant: SQLite Ingestion PRAGMAs and Journal Finalization Order
>
> In `crates/acdd-code/src/store/writer/mod.rs` (`prepare_pipeline_schema` and `populate_owned`), cold-indexing candidate databases must initialize with `journal_mode = MEMORY; synchronous = OFF; temp_store = MEMORY; cache_spill = ON;` and defer secondary index creation until after row ingestion (`sqlite_ingestion.mode = deferred-index-batched`). Before atomic publication, `populate_owned` must restore `synchronous = NORMAL`, and `PipelineDbSession::finalize_and_close` (`db/writer/pipeline_session.rs`), the single cold-build journal-mode owner, must checkpoint and switch to `journal_mode = DELETE`. Changing pragma ordering or omitting this finalization publishes a candidate without its required self-contained journal state.

- INV-PERF-SQLITE-INGESTION-PRAGMAS: Initialize staged SQLite databases with in-memory journal and deferred secondary indexes during bulk ingestion, then finalize once in `DELETE` journal mode before atomic publication. [`prepare_pipeline_schema`](../../crates/acdd-code/src/store/writer/mod.rs) [`populate_owned`](../../crates/acdd-code/src/store/writer/mod.rs) [`finalize_and_close`](../../crates/acdd-code/src/store/writer/pipeline_session.rs).

> [!IMPORTANT]
> Invariant: Deterministic 17-Domain Merkle Commitments
>
> In-memory leaf hashing for the 13 logical domains and SQLite FTS hashing for the four search domains must yield bit-identical digests matching canonical SQL sealing (`acdd-owner-sha256-v2`). Parallel workers preserve the existing posting and configuration encodings and validation failures. Any modification must pass `cargo test --test commitment_integrity`.

- INV-PERF-DETERMINISTIC-MERKLE-SEALING: Preserve canonical logical and FTS encodings across serial and parallel execution. [`file_domain_leaves`](../../crates/acdd-code/src/store/writer/seal.rs) [`logical_domain_leaves`](../../crates/acdd-code/src/store/writer/seal.rs) [`fts_commitment_digests`](../../crates/acdd-code/src/store/commitments/snapshot.rs).

> [!IMPORTANT]
> Invariant: Strict Extraction Cache Key Binding
>
> In `crates/acdd-code/src/languages/dependency_registry/mod.rs` (`DependencyRegistry`), linked-workspace `local_facts` reuse (`crates/acdd-code/src/store/reader/linked_facts.rs`), and worktree overlay anchoring (`crates/acdd-code/src/store/facade/overlay.rs`), reuse keys must strictly bind source SHA-256 digest, grammar/schema compatibility, `INDEX_SEMANTICS_VERSION`, and ruleset/manifest digest (plus `base_tree_oid` for linked Git worktree overlays). Agents must never omit ruleset/manifest or schema identity from reuse keys, as doing so leads to stale, invalid facts across manifest or grammar upgrades.

- INV-PERF-CACHE-KEY-BINDING: Bind linked-workspace `local_facts` reuse and worktree overlay anchoring to source SHA-256, `INDEX_SEMANTICS_VERSION`, ruleset/manifest digest, and `base_tree_oid`. [`DependencyRegistry`](../../crates/acdd-code/src/languages/dependency_registry/registry.rs) [`LinkedLocalFactsIndex`](../../crates/acdd-code/src/store/reader/linked_facts.rs).

> [!IMPORTANT]
> Invariant: Interned Linker Keys Preserve Semantic Proof
>
> Build one borrowed `LinkerInterner` per linking pass. Use its `SymbolId` and `PathId` keys in prepared semantic tables and restore canonical strings when emitting graph results. Preserve declared-package activation and lexical import proof; file-import presence does not replace dependency activation.

- INV-PERF-INTERNER-KEYS: Preserve canonical graph identities and semantic proof while interning prepared linker keys. [`intern_symbol`](../../crates/acdd-code/src/models/interner.rs) [`prehash_symbol`](../../crates/acdd-code/src/models/interner.rs) [`LinkerInterner`](../../crates/acdd-code/src/models/interner.rs).

> [!IMPORTANT]
> Invariant: Binary Catalog Storage and Reference Occurrences Without JSON Round-Trips
>
> In `crates/acdd-code/src/store/writer/` (`PreparedCatalogStorage`) and `crates/acdd-code/src/semantic/typed_facts/catalog.rs` (`SymbolCatalog::insert_typed`, `decode_catalog_references`), persisted catalog payloads and reference occurrence blobs must use compact binary encoding (`encode_references` / `decode_references`) compressed with Zstd rather than `serde_json::to_vec` / `serde_json::from_slice`.

- INV-PERF-BINARY-CATALOG-STORAGE: Encode `PreparedCatalogStorage` and `SymbolCatalog` reference occurrences in binary format before Zstd compression instead of round-tripping through `serde_json`. [`SymbolCatalog`](../../crates/acdd-code/src/semantic/typed_facts/catalog.rs) [`encode_references`](../../crates/acdd-code/src/semantic/typed_facts/binary.rs) [`decode_catalog_references`](../../crates/acdd-code/src/semantic/typed_facts/catalog.rs).

> [!IMPORTANT]
> Invariant: Bounded Rust Receiver and Module Proof
>
> Resolve Rust receivers and module imports through indexed declarations, visible imports and bounded value flow. Explicit standard-wrapper projections and proven nominal `Deref::Target` implementations retain their own contracts. Missing, ambiguous, cyclic, inaccessible or exhausted proofs remain uncertain; imports and receiver names alone do not establish exact edges.

- INV-PERF-BOUNDED-RUST-PROOF: Preserve visibility, uniqueness and exhaustion boundaries for Rust receiver and module resolution. [`RustMembers`](../../crates/acdd-code/src/linker/rust/profile_linker/mod.rs) [`resolve_type`](../../crates/acdd-code/src/linker/rust/profile_linker/name_resolution.rs).

> [!IMPORTANT]
> Invariant: No Nested Parallel Iterators Inside Chunked Pipelines
>
> In `crates/acdd-code/src/store/writer/mod.rs` (`prepare_catalog_rows`), file chunks are already dispatched across Rayon worker threads. Agents must never nest Rayon parallel iterators (`.par_iter()`) inside individual chunk workers. Inner loops must use standard sequential iteration (`.iter()`) to avoid thread pool starvation, thread parking, futex contention, and massive system CPU spikes.

- INV-PERF-NO-NESTED-PAR-ITER: Never nest Rayon `.par_iter()` inside already parallelized pipeline chunks; use sequential `.iter()` within worker tasks. [`prepare_catalog_storage_with_facts`](../../crates/acdd-code/src/store/writer/prepare.rs) [`persist_files`](../../crates/acdd-code/src/store/writer/ingest/mod.rs).

> [!IMPORTANT]
> Invariant: Zero-Clone Ingestion for Navigation Details
>
> In `crates/acdd-code/src/store/writer/ingest/mod.rs` (`persist_files_impl`), database batch writes must never clone `Node` instances or allocate intermediate JSON maps to strip transient fields (`"doc"`, `"docstring"`). Filter fields on-the-fly during serialization through borrowed adapters (`NavigationDetails`) directly referencing source nodes.

- INV-PERF-ZERO-NODE-CLONES-ON-INGEST: Filter navigation details during serialization through borrowed wrappers without cloning `Node` instances in batch write loops. [`persist_files_impl`](../../crates/acdd-code/src/store/writer/ingest/mod.rs) [`NavigationDetails`](../../crates/acdd-code/src/models/navigation.rs).

> [!IMPORTANT]
> Invariant: Manifest Syntax Rule Interning
>
> In `crates/acdd-code/src/models/interner.rs` (`LinkerInterner`) and `crates/acdd-code/src/linker/mod.rs`, declarative framework manifest rules must be interned once per language context rather than re-evaluating or cloning rules on every file path in the workspace.

- INV-PERF-MANIFEST-SYNTAX-INTERNING: Intern manifest syntax rules at language context scope instead of re-evaluating or allocating rules per file. [`intern_owned_symbol`](../../crates/acdd-code/src/models/interner.rs) [`LinkerInterner`](../../crates/acdd-code/src/models/interner.rs).

> [!IMPORTANT]
> Invariant: Host Performance Profile and Governor Precondition
>
> Benchmarks and cold-build latency measurements reflect real algorithmic performance only when the host OS operates in `performance` platform profile (`powerprofilesctl set performance`, `energy_performance_preference: performance`). Running benchmarks under `power-saver` caps CPU clocks to low base frequencies (e.g. 400 MHz – 1.9 GHz instead of 4.5 GHz boost) and artificially inflates wall-clock and persistence timings by 1.8x–2.0x.

- INV-PERF-HOST-POWER-GOVERNOR-FOR-BENCHMARKS: Benchmark runs require verification that the host platform profile is not set to `power-saver` before attributing measured wall-clock regressions to code changes. [benchmarks/README.md](../../benchmarks/README.md) [`available_memory_bytes`](../../crates/acdd-core/src/platform/sys.rs).

> [!IMPORTANT]
> Invariant: Stage Payload Disk Spooling
>
> In `crates/acdd-code/src/pipeline/staging.rs` (`consume_pipeline_results`) and `crates/acdd-code/src/store/writer/mod.rs` (`populate_owned`), cold-build extraction payloads (`encoded_facts` and `storage_rows`) must be spooled directly to stage-private temporary disk storage (`payloads.bin` under `.acdd-stage-*`) during consumer ingestion rather than accumulated in heap memory as raw byte vectors (`StagedFilePayload`). `StagedFilePayload` retains only lightweight offset/length references (`StagedPayloadBlob`), releasing 50–60 MB of heap memory during the cross-file linker phase. The final persistence pass reads blobs sequentially in bounded 500-file chunks, preserving route composition invalidation, Merkle leaf commitments, and atomic stage cleanup.

- INV-PERF-STAGE-PAYLOAD-SPOOLING: Spool extraction payload blobs to stage-private disk storage during consumer ingestion and read by chunk during persistence to keep heap memory bounded during linking. [`consume_pipeline_results`](../../crates/acdd-code/src/pipeline/staging.rs) [`populate_owned`](../../crates/acdd-code/src/store/writer/mod.rs).

> [!IMPORTANT]
> Invariant: Zero-Clone Ingestion for Batched Node Attributes
>
> In `crates/acdd-code/src/store/writer/ingest/mod.rs` (`persist_files_impl`), `node_batch` rows must borrow string attributes (`id`, `kind`, `name`, `qualname`, `language`) as `&str` (`BorrowedSqlValue::Text`) directly from the active loaded chunk rather than allocating owned `String`s (`BorrowedSqlValue::OwnedText`). The lifetime of `node_batch` is strictly bounded by the loaded chunk, flushing before the chunk is dropped to eliminate hundreds of thousands of heap string clones while keeping dynamic details in `BorrowedSqlValue::OwnedJsonText`.

- INV-PERF-ZERO-CLONE-BATCHED-NODES: Borrow node string attributes directly from loaded file chunks in batch insertion loops without heap-cloning strings. [`persist_files_impl`](../../crates/acdd-code/src/store/writer/ingest/mod.rs) [`BorrowedSqlValue`](../../crates/acdd-code/src/store/writer/batch.rs).

> [!IMPORTANT]
> Invariant: Deferred Transient Node Paths Cache
>
> In `crates/acdd-code/src/store/writer/mod.rs` (`populate_owned`) and `crates/acdd-code/src/store/writer/delta.rs` (`persist_delta`), the `node_paths` lookup cache must be constructed immediately before `persist_graph` using `Cow<'a, str>` borrowed keys from in-memory facts rather than cloning owning `String` node IDs across the entire workspace. The cache must be explicitly dropped immediately after graph persistence to reclaim memory before index and Merkle sealing.

- INV-PERF-DEFERRED-TRANSIENT-NODE-PATHS: Construct the `node_paths` cache immediately before graph persistence with borrowed `Cow<'a, str>` keys and drop it immediately after use. [`populate_owned`](../../crates/acdd-code/src/store/writer/mod.rs) [`persist_graph`](../../crates/acdd-code/src/store/writer/graph_persistence/mod.rs).

> [!IMPORTANT]
> Invariant: Edge Occurrence Endpoint Hash Reuse
>
> In `crates/acdd-code/src/store/writer/graph_persistence/mod.rs` (`persist_graph`, `persist_dependencies`), resolved endpoint hashes `(src_target, dst_target)` computed during the occurrence pass must be retained in an occurrence-aligned vector (`resolved_edge_paths`) and forwarded directly to `persist_dependencies`. Dependencies must reuse these pre-resolved endpoint path hashes rather than repeating `graph_endpoint_hashes` lookups or executing redundant SQLite queries.

- INV-PERF-OCCURRENCE-ENDPOINT-HASH-REUSE: Reuse resolved endpoint hashes from edge occurrence passes in dependency persistence to eliminate redundant hash-map lookups. [`persist_graph`](../../crates/acdd-code/src/store/writer/graph_persistence/mod.rs) [`persist_dependencies`](../../crates/acdd-code/src/store/writer/graph_persistence/mod.rs).

> [!IMPORTANT]
> Invariant: In-Memory File Language Fallback for Coverage
>
> In `crates/acdd-code/src/store/writer/graph_persistence/mod.rs` (`persist_graph`), resolution coverage owner languages must be resolved from known in-memory file entries (`known_file_entries`) before falling back to SQLite queries. Cold builds must avoid round-tripping missing owners through JSON serialization and SQLite `json_each(?1)` subqueries whenever file metadata is available in memory.

- INV-PERF-IN-MEMORY-FILE-LANGUAGE-FALLBACK: Resolve coverage owner languages from in-memory file entries to eliminate JSON-encoded SQLite subqueries. [`persist_graph`](../../crates/acdd-code/src/store/writer/graph_persistence/mod.rs).

> [!IMPORTANT]
> Invariant: Compact Edge and Coverage Models with Shared Paths and Tags
>
> In `crates/acdd-code/src/models/compact_graph.rs`, internal `CompactEdge` and `CompactCoverage` graph models must store file paths as shared `Arc<str>` handles and evidence as `CompactTag` (with static strings for recurring diagnostics such as `"exact"`, `"inferred"`, `"references"`). Graph construction must share a single `path_arc` across all edges and coverage generated within each file resolver to eliminate millions of redundant heap string allocations while preserving public model representations, sort ordering, and bit-for-bit Merkle commitments.

- INV-PERF-COMPACT-EDGE-COVERAGE-MODELS: Compact internal edge and coverage models with shared `Arc<str>` paths and `CompactTag` evidence. [`CompactEdge`](../../crates/acdd-code/src/models/compact_graph.rs) [`CompactCoverage`](../../crates/acdd-code/src/models/compact_graph.rs).

> [!IMPORTANT]
> Invariant: Content-Keyed Path Pooling during Compact Graph Restoration
>
> In `crates/acdd-code/src/linker/model/compact.rs` (`GraphPart::into_graph`), restoring packed compressed graph parts must use a local content-keyed path pool (`HashMap<&str, Arc<str>>`) to reconstruct shared `Arc<str>` handles without re-allocating duplicate path strings across decoded edge and coverage records.

- INV-PERF-COMPACT-GRAPH-PATH-POOLING: Pool restored path strings into shared `Arc<str>` handles when unpacking compressed graph parts. [`GraphPart::into_graph`](../../crates/acdd-code/src/linker/model/compact.rs).

> [!IMPORTANT]
> Invariant: Normalized Vector Storage for Node Binding Indexes
>
> In `crates/acdd-code/src/linker/mod.rs` and downstream resolution modules, `NodeBindingIndex` must store per-node symbol identifiers in a sorted, deduplicated `Vec<SymbolId>` rather than separate heap hash tables (`hashbrown::HashSet<SymbolId>`). Membership checks must perform binary searches (`binary_search(&id).is_ok()`). Normalization (`sort_unstable()` and `dedup()`) must occur once after collecting declarations, Python flow bindings, and branch joins before publishing immutable indexes.

- INV-PERF-NORMALIZED-NODE-BINDING-VECTORS: Store per-node binding identifiers in sorted, deduplicated vectors with binary search membership checks. [`NodeBindingIndex`](../../crates/acdd-code/src/linker/model/types.rs) [`has_indexed_symbol_id`](../../crates/acdd-code/src/linker/indexing.rs).

> [!IMPORTANT]
> Invariant: Borrowed Map Keys in Package Export Indexing
>
> In `crates/acdd-code/src/linker/profile/imports.rs` (`ImportLinker::package_exports`, a `LanguageLinker` supertrait) and `crates/acdd-code/src/linker/indexing.rs`, package export indexing across language linkers must accept borrowed map references (`&BTreeMap<&'a str, &'a Facts>`), eliminating redundant cloning of all workspace file paths into temporary maps.

- INV-PERF-BORROWED-MAP-KEY-EXPORT-INDEXING: Accept borrowed map keys in borrowed package export indexing to avoid workspace path string cloning. [`ImportLinker::package_exports`](../../crates/acdd-code/src/linker/profile/imports.rs) [`package_exports`](../../crates/acdd-code/src/linker/indexing.rs).

> [!IMPORTANT]
> Invariant: Zero-Clone Parallel File Module Resolution
>
> In `crates/acdd-code/src/linker/resolution/mod.rs`, extracting file module qualified names for `FileResolver` must borrow `&'a str` directly (`Cow::Borrowed`) when a `"module"` node is present, allocating an owned string (`Cow::Owned`) only in dynamic fallback branches.

- INV-PERF-ZERO-CLONE-PARALLEL-MODULE-NAME: Borrow module names directly from module nodes without heap allocation during parallel file resolution. [`resolve`](../../crates/acdd-code/src/linker/resolution/mod.rs).

> [!IMPORTANT]
> Invariant: Zero-Clone Dictionary Bulk Ingestion
>
> In `crates/acdd-code/src/store/writer/dictionary.rs`, `PathDictionaryCache::bulk_insert` must accept `impl IntoIterator<Item = &'a str>` and push `BorrowedSqlValue::Text(path_ref)` into multi-value insertion batches, cloning strings only once for the in-memory dictionary cache.

- INV-PERF-BORROWED-PATH-DICTIONARY-BULK-INSERT: Borrow path string references in dictionary bulk insertion batches to avoid duplicate SQL string cloning. [`PathDictionaryCache::bulk_insert`](../../crates/acdd-code/src/store/writer/dictionary.rs).

> [!IMPORTANT]
> Invariant: Superset Multi-Slice Lint Report Cache (`PF-007`)
>
> In `crates/acdd-code/src/spectrum/lint/runner/mod.rs` (`LintReportCache`) and `crates/acdd-code/src/store/writer/lint_reports.rs`, the unfiltered full 6-category workspace report is cached in its own dedicated in-memory and `.lint-report-superset.json` sidecar slot keyed by `generation`, baseline OID, live `ArchitectureConfig`, workspace root, and engine build. Narrower `--rule`, category-subset, `minimum_severity`, and non-`duplicates` `TARGET` queries slice the cached superset in memory without overwriting it. Scoped `duplicates` queries evaluate directly so cross-file duplicate group representatives remain exact.

- INV-LINT-CACHE-SUPERSET-SLICING: Narrower `--rule`, `TARGET`, and category-subset lint queries filter an existing cached full workspace report in memory without overwriting the superset cache slot. [`LintReportCache`](../../crates/acdd-code/src/spectrum/lint/runner/mod.rs) [`sidecar_superset`](../../crates/acdd-code/src/store/writer/lint_reports.rs).

PF-007 hot-path optimizations also cache the compiled JS/TS/TSX `SyntaxGrammarSpec` in static `OnceLock` slots (`typescript/grammar.rs::compiled_for_language`) to avoid per-declaration TLS cache lookups, avoid redundant string allocations in `value_flow_phase/dispatch.rs::normalize_reference_expression` and `value_flow/initialize.rs::record_collection_return`, and cache consecutive `path_id` lookups plus sort `hashbrown`-aggregated `coverage_language_counts` in `db/writer/graph_persistence/mod.rs` under deterministic Merkle sealing (`INV-PERF-DETERMINISTIC-MERKLE-SEALING`).

> [!IMPORTANT]
> Invariant: Advisory Sidecar Durability and Typed Build Wire (`CODE-007`)
>
> Authoritative writes keep `WriteDurability::Durable` as the default (and authoritative generation publication uses `durable_rename` to own its destination directory durability fence), while advisory sidecars (`codemap-metrics.json` and `.verified.json` in `store/metrics.rs` and `store/cache.rs`) must use `WriteDurability::AtomicRename` (`PERF-SIDECAR-NO-DURABLE-FSYNC`) while preserving the parent `O_NOFOLLOW` probe. Build reports travel over typed `CodeResponse::Build(Box<BuildReportView>)` with post-publish `publish_ms`/`elapsed_ms` and typed `persistence`/`linker` breakdowns.

- INV-SIDECAR-DURABILITY-AND-TYPED-BUILD-WIRE: Confine `WriteDurability::AtomicRename` to advisory sidecar writers (`PERF-SIDECAR-NO-DURABLE-FSYNC`), keep authoritative publication durable via `durable_rename`, and emit typed build telemetry over `BuildReportView`. [`WriteDurability`](../../crates/acdd-core/src/fs/atomic.rs) [`BuildReportView`](../../crates/acdd-core/src/ports/code_client/wire.rs).

> [!IMPORTANT]
> Invariant: Bulk Index, PK-Ordered Coverage, and Commitment Fast-Path (`CODE-007`)
>
> Bulk SQLite ingestion defers secondary index creation via `SCHEMA_TABLES_DDL` + `SCHEMA_INDEXES_DDL`, scales bulk cache (`16..=256 MiB`, shrinking to `<= 32 MiB` post-seal), sorts coverage rows in PK order before batch insertion while preserving deterministic Merkle order, and installs 13-domain commitments with a single preloaded `PathDictionaryCache` and zero `serde_json::from_{str,slice}` re-parsing (`PERF-COMMITMENTS-NO-JSON-REPARSE`).

- INV-BULK-INDEX-PK-ORDER-AND-COMMITMENT-FASTPATH: Defer secondary indexes during bulk ingestion, shrink post-seal SQLite cache, insert coverage in PK order, and install commitments with zero JSON re-parsing (`PERF-COMMITMENTS-NO-JSON-REPARSE`). [`PopulateReport`](../../crates/acdd-code/src/store/writer/mod.rs) [`install_snapshot`](../../crates/acdd-code/src/store/commitments/snapshot.rs).

> [!IMPORTANT]
> Invariant: Up-To-Date Fast-Path, Zero-Recode Reuse, and Publication Guards (`CODE-007`)
>
> Unchanged workspaces short-circuit via `BuildMode::UpToDate` (bypassed by `--full`), unchanged blobs pass through without re-encoding, `1..=5`-file edits delegate conservatively to delta with bit-identical Merkle parity, and `publish_staged_generation` never reloads YAML adapters or re-validates targets under `generation_lock` (`PERF-PUBLISH-NO-ADAPTER-RELOAD`).

- INV-BUILD-UPTODATE-FASTPATH-AND-PERF-GUARDS: Short-circuit unchanged builds via `BuildMode::UpToDate`, pass unchanged blobs through without re-encoding, and forbid YAML adapter reload or target re-validation under `generation_lock` (`PERF-PUBLISH-NO-ADAPTER-RELOAD`). [`BuildMode`](../../crates/acdd-code/src/pipeline/shared.rs) [`validate_code_map_target`](../../crates/acdd-code/src/pipeline/cold.rs).

---

## Executable Performance and Memory Rules

```acdd-rule
- id: PERF-AST-NO-CTX-NODE-PARENT
  invariant: INV-PERF-FLAT-TREE-CURSOR-WALK
  severity: error
  kind: ast_pattern
  from:
    paths: ["crates/acdd-code/src/languages/**"]
    languages: ["rust"]
  ast_pattern: "ctx.node.parent()"
  include_tests: false
  message: "Use cached ctx.parent() / ctx.ancestor(depth) instead of raw tree-sitter FFI ctx.node.parent()"

- id: PERF-AST-NO-RAW-WALK-IN-ORDER
  invariant: INV-PERF-FLAT-TREE-CURSOR-WALK
  severity: error
  kind: ast_pattern
  from:
    paths: ["crates/acdd-code/src/ast/visitor/**"]
    languages: ["rust"]
  ast_pattern: "walk_in_order($$$)"
  include_tests: false
  message: "Use walk_in_order_with_ancestors in visitor/ to avoid per-node parent() FFI walks"

- id: PERF-RSS-TRIM-SINGLE-OWNER
  invariant: INV-PERF-BOUNDED-STAGING-AND-TRIM
  severity: error
  kind: ast_pattern
  from:
    paths: ["src/**", "crates/**"]
    exclude_paths:
      - "crates/acdd-core/src/platform/sys.rs"
    languages: ["rust"]
  ast_pattern: "libc::malloc_trim($N)"
  include_tests: false
  message: "Call acdd_core::platform::sys::trim_allocator() instead of raw libc::malloc_trim"
```

### `perf.no_io_in_loop` Enforcement Policy (`PF-008`, `LN-008`)

`perf.no_io_in_loop` is a built-in rule (`warn` by default, active in every repository, charging the `Performance` score axis through its rule metadata). It reports a loop-body call that reaches an I/O sink within `max_hops` calls (default `3`, at most `4`): the I/O sinks are the `io_sinks` symbols of the bundled and local framework manifests (a list of external symbols matched on `::`, `.`, and `/` segments, merged across bundled and local packs and masked by `enabled = false`; bundled: Rust `std::fs`/`File`/`OpenOptions`/`Command`, Python `open`/`subprocess`/`requests`, Node `fs`/`child_process`), so the rule carries no language branches. The reach is a memoized breadth-first search over confident call edges from each callee, so cycles terminate and every helper is searched once; the finding names the loop-owning `caller`, the first helper in `via`, and the sink. A call site whose loop context is unknown (ambiguous, unrecorded, or truncated call-site facts) and that reaches a sink is never counted as clean: the run lists `perf.no_io_in_loop` under `skipped_rules` with the number of such sites (partial coverage), and `analyze --mode score` marks the `Performance` axis partial. `acdd lint --live-edit` evaluates the same rule over the edited buffers. This repository sets `severity: error` in `.acdd/lint/zones.yaml`, so new N+1 filesystem or subprocess I/O inside loops fails lint immediately, and `.acdd/lint/allow.yaml` records strictly the 12 irreducible bounded loops below. Each entry is scoped to its loop-owning `caller` and carries a `reason`, so a new loop in the same file still errors and the entry costs `0.0` in `analyze --mode score` (an entry without `caller` or `reason` is legacy and costs `0.5` `lint.allow_override`; an entry matching no finding on a full run warns `lint.stale_allow_entry`):

| File | Caller / Mechanism | Target | Rationale |
| :--- | :--- | :--- | :--- |
| `crates/acdd-core/src/git/mod.rs` | `list_owned_worktrees_info` -> `verify_owned_worktree_registration` | `std::fs::read` | Validates `.git` gitdir pointer per registered linked worktree |
| `crates/acdd-core/src/platform/sys.rs` | `cgroup_v2_available_memory_bytes` -> `cgroup_v2_headroom_at` | `fs::read_to_string` | Walks ancestor cgroup v2 sysfs files (`memory.max`, `memory.current`) |
| `crates/acdd-code/build.rs`, `crates/acdd-code/build_vocabularies.rs` | `emit_language_profile_digest`, `generate_vocabularies_to` | `std::fs::read`, `std::fs::read_to_string` | Build scripts reading their fixed input lists once |
| `crates/acdd-code/src/reader/mod.rs` | `read_batch` -> `acdd_read_single` | `File::open` | One bounded batch of distinct caller-selected files |
| `crates/acdd-code/src/reader/search.rs` | `search_directory_or_glob` -> `is_binary_prefix` | `File::open` | One scan over the admitted candidate files |
| `crates/acdd-state/src/git_ops/task_snapshot.rs` | `rollback_snapshot_restore` -> `rollback_snapshot_path` | `fs::read` | Restores each recorded snapshot path once |
| `crates/acdd-state/src/runner/command.rs` | `execute_gate_commands` -> `shell_command` | `Command::new` | Independent ordered gate commands whose exit status gates the next |
| `crates/acdd-state/src/store/sqlite/notify.rs` | `notify_unix_disk_waiters` -> `load_matching_waiter_sock` | `std::fs::read` | One record file per waiter socket |
| `src/cli/reload.rs` | `matching_servers` -> `linux_matching_server_pid` | `std::fs::read` | Scans per-PID Linux `/proc/<pid>/cmdline` entries |
| `src/state_bridge/docs_domain/walk.rs` | `compute_docs_digest` | `fs::read` | Hashes each admitted documentation file once |
| `src/state_bridge/lint_domain/check.rs` | `hash_scoped_lint_sources` -> `hash_file_or_marker` | `fs::read` | Hashes each scoped lint source file once |

> [!IMPORTANT]
> Invariant: Zero-Warning `perf.no_io_in_loop` Baseline
>
> `perf.no_io_in_loop` enforces `severity: error` workspace-wide with 0 errors, 0 warnings, and strictly the 12 narrow caller-scoped entries above in `.acdd/lint/allow.yaml`. Never suppress real N+1 loops in `.acdd/lint/allow.yaml`.

- INV-NO-IO-IN-LOOP-ZERO-WARNINGS: Enforce `perf.no_io_in_loop` at `severity: error` with 0 errors, 0 warnings, and strictly 12 irreducible caller-scoped baseline entries in `.acdd/lint/allow.yaml`. [`list_owned_worktrees_info`](../../crates/acdd-core/src/git/mod.rs) [`cgroup_v2_available_memory_bytes`](../../crates/acdd-core/src/platform/sys.rs) [`matching_servers`](../../src/cli/reload.rs) [`read_batch`](../../crates/acdd-code/src/reader/mod.rs) [`execute_gate_commands`](../../crates/acdd-state/src/runner/command.rs).
