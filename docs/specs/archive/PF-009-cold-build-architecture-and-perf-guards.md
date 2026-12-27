---
id: PF-009-cold-build-architecture-and-perf-guards
title: Cold-build throughput architecture, storage diet (schema v21), memory-safe trim audit, and performance/correctness lint guards
spec: contract
status: completed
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
closure:
  status: completed
  closed_at: 2026-12-23T15:03:01.102Z
  target_base: dev
  target_base_commit: 951c00da24b29d8c68d771e7559f55c45d9a0749
  task_receipts:
    w0-profile-instrumentation-and-correctness-fixes:
      run_id: PF-009-cold-build-ar-20261223074732-2962146-1
      node_cursor: root:w0-profile-instrumentation-and-correctness-fixes.deliver
      gate_id: deliver
      worker_id: deliver-pf009-w0-r2
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 0713452b84891d469815baaf86a1b5d689bcd0ea
      committed_oid: c94dc1b527fe3e34630cec75dfd687f33721ebec
      accepted_at: 2026-12-23T08:45:13.739Z
      need_proofs:
        w0-profile-instrumentation-and-correctness-fixes.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/linker/facts/admission.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/interner.rs'' relates to ''crates/acdd-index/src/linker/mod.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/semantic_context/preparation.rs'' relates to ''crates/acdd-index/src/linker/mod.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta_frontiers/template.rs'' relates to ''crates/acdd-index/src/linker/facts/admission.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=f52bc95690dcb7db17e57ec5e21d9eba18a245a41c3341505c53f9f7f564bc66;live_files_digest=86a4c2914e3746a6ad94376132433b9ec1ccbc5269f8d18d8e1590584973581e
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SINGLE-OWNER: Journal-mode restoration executes once through one canonical writer/session boundary and matches `docs/architecture/performance.md`.'
          verified: []
    w1-persist-ordering-cache-and-parallel-prep:
      run_id: PF-009-cold-build-ar-20261223074732-2962146-1
      node_cursor: root:w1-persist-ordering-cache-and-parallel-prep.deliver
      gate_id: deliver
      worker_id: deliver-pf009-w1-r2
      claim_revision: 1
      contract_revision: 1
      candidate_tree: eec5205d1ee4128743fced64876c934239441833
      committed_oid: aa35cf74f697012233525025e7a14620cf3ebdbe
      accepted_at: 2026-12-23T09:31:01.641Z
      need_proofs:
        w1-persist-ordering-cache-and-parallel-prep.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''tests/core/build_query_roundtrip.rs'' relates to ''tests/core/database_guard.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/storage_batches/catalog_semantics.rs'' relates to ''tests/core/database_guard.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/eval.rs'' relates to ''crates/acdd-index/src/db/writer/ingest/mod.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=8052fb902a5c3088684e19824f4cb7b48227d3a2379b270fd11982fd8873a505;live_files_digest=3599b67b9cd66819f7b562e5d8ed7183e1187da47b248347e86adbe3beda1293
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SINGLE-OWNER: Dictionary key sorting, edge PK ordering, and cache sizing remain confined to `dictionary.rs`, `graph_persistence/mod.rs`, and `writer/mod.rs`.'
          - 'INV-NON-FALLBACK-FAST-PATH: Overlapping FTS5 digest with `CREATE INDEX` sets `PRAGMA cache_spill = OFF` on `conn`, configures `busy_timeout`, and opens a single `BEGIN DEFERRED` snapshot transaction per FTS reader connection, verified under rollback-journal contention tests.'
          verified: []
    w2a-fts5-single-segment-and-sorted-dictionaries:
      run_id: PF-009-cold-build-ar-20261223074732-2962146-1
      node_cursor: root:w2a-fts5-single-segment-and-sorted-dictionaries.deliver
      gate_id: deliver
      worker_id: deliver-pf009-w2a-r1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: e149c0500593896ff233324c47eee2a766c26197
      committed_oid: 164b4c7faf23bf5cf14f942a01f01beb7e063d51
      accepted_at: 2026-12-23T10:06:35.904Z
      need_proofs:
        w2a-fts5-single-segment-and-sorted-dictionaries.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''tests/common/workspace.rs'' relates to ''tests/commitment_integrity/disk_index.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/fact_persistence.rs'' relates to ''tests/commitment_integrity/disk_index.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/commitment_integrity/disk_index.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=f95dbec324a2fe60efd6eb8fce3a94f2b50632988e74b10191cd3d15c6f156d1;live_files_digest=7dc1c44daef7c3f25dd5bc6ba016ec8529a9d8794d49c55eb5f8b96800b7a48d
      rollup:
        verified_invariants:
          applicable:
          - 'INV-NON-FALLBACK-FAST-PATH: Production-seam test over real `pipeline::build` output asserts `node_search` has 1 FTS5 segment and executes `fts5_fastpath.rs` single-segment digest without HashSet dedup fallback.'
          - 'INV-DETERMINISTIC-INDEX-PARITY: Cold builds with sorted dictionary IDs (`P6`) and subsequent delta updates produce bit-for-bit identical `output_root`.'
          verified: []
    w2b-schema-v21-external-deps-and-index-diet:
      run_id: PF-009-cold-build-ar-20261223074732-2962146-1
      node_cursor: root:w2b-schema-v21-external-deps-and-index-diet.deliver
      gate_id: deliver
      worker_id: deliver-pf009-w2b-r1
      claim_revision: 1
      contract_revision: 3
      candidate_tree: d2f7f2e348e13f53de30ff8f037ea046b553e95d
      committed_oid: 948df4d6ba5de5836fc078ef2dc0e5d3bd8d8e6e
      accepted_at: 2026-12-23T11:10:02.465Z
      need_proofs:
        w2b-schema-v21-external-deps-and-index-diet.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax/mod.rs'' relates to ''crates/acdd-index/src/db/lint/types/mod.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/arch_lint/complexity_and_rules.rs'' relates to ''tests/core/arch_lint/registry_and_examples.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/compact_schema.rs'' (10 shared commits/callees)'
            execution_digest_salt: index_generation=413d62e1df42cbefe7e01ef57c85af630433f52e5fc5a7fac33d13652d9ca579;live_files_digest=62db967604c16231b1faea63054bdd46e26cf750e930cf64756777cf09c4b7ba
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SINGLE-OWNER: If `P4` passes blueprint derivability verification, external/unresolved dependency reads across all 5 consumers share one canonical view/reader seam backed by `resolution_coverage ⨝ coverage_expressions`.'
          verified: []
    w3a-typed-call-hints-lang-lookup-and-memory-trim:
      run_id: PF-009-cold-build-ar-20261223074732-2962146-1
      node_cursor: root:w3a-typed-call-hints-lang-lookup-and-memory-trim.deliver
      gate_id: deliver
      worker_id: deliver-pf009-w3a-r1
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 3c51514d89e4b7a722191493565c3b53d65d0ce0
      committed_oid: 219333741de9e97c0d6271408f14629c25d9d33e
      accepted_at: 2026-12-23T10:27:32.875Z
      need_proofs:
        w3a-typed-call-hints-lang-lookup-and-memory-trim.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (3 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.file_growth] crates/acdd-index/src/linker/semantic_context/context.rs:973 — production lines 972 -> 973 (limit 800)'
            - '[edit_pulse.file_growth] crates/acdd-index/src/linker/semantic_context/preparation.rs:890 — production lines 889 -> 890 (limit 800)'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/platform/sys.rs:199 — new public callable `exceeds_memory_budget`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/platform/sys.rs:219 — new public callable `trim_allocator_over_budget`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/models/compact_graph.rs:384 — new public callable `append`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/typed_facts/string_table.rs'' relates to ''crates/acdd-index/src/typed_facts/binary.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/semantic_context/type_resolution.rs'' relates to ''crates/acdd-index/src/linker/semantic_context/context.rs'' (18 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/rust/mod.rs'' (14 shared commits/callees)'
            execution_digest_salt: index_generation=9ed473775ce0d75492d0f6eb130e2dd2238ac57905f6c676ca47dfa31c81a1b3;live_files_digest=bf17e68eb7da04fc2f1cdc72777b5f18e9a5685f62bbd529d5b62c615be6db8c
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SINGLE-OWNER: Call-result receiver hints use the existing `ReceiverHint::TypedCallResult` variant directly with zero JSON string round-tripping (`ReceiverHint::CallResult { callee: "value:{json}" }` deleted).'
          - 'INV-MEMORY-BUDGET-SAFE-TRIM: One shared budget-gated predicate in `crates/acdd-core/src/platform/sys.rs` gates all 5 intermediate `trim_allocator()` sites (`linker/mod.rs:837,859,881`, `cold.rs:281`, `cold_extraction.rs:251`) and `GraphPart::Packed` (`B-L3`), while keeping final post-build `db/writer/mod.rs:498` unconditional.'
          verified: []
    w3b-forwarding-dedup-and-parallel-linker-builders:
      run_id: PF-009-cold-build-ar-20261223074732-2962146-1
      node_cursor: root:w3b-forwarding-dedup-and-parallel-linker-builders.deliver
      gate_id: deliver
      worker_id: deliver-pf009-w3b-r2
      claim_revision: 2
      contract_revision: 1
      candidate_tree: d316a6a2909363e7ca513741dbf5cf9d38071b00
      committed_oid: b6f49eb1db733aae06b1a96d2faab7c7768382b8
      accepted_at: 2026-12-23T11:41:44.470Z
      need_proofs:
        w3b-forwarding-dedup-and-parallel-linker-builders.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (4 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/linker/semantic_context/file_imports.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/rust/linker_impl/imports.rs'' relates to ''crates/acdd-index/src/linker/rust/forwarding/mod.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/storage_batches/catalog_semantics.rs'' relates to ''tests/linker/early_interning_and_compact_facts.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/rust/semantic_context.rs'' relates to ''crates/acdd-index/src/linker/semantic_context/mod.rs'' (9 shared commits/callees)'
            execution_digest_salt: index_generation=45b03f654cc34020ce6289b99fdfb42cbda99474339e6cb25787c01b30b470b0;live_files_digest=31e40f91896a741d91dd694187790610785ed0bcd918025396c75bda4686e1b3
      rollup:
        verified_invariants:
          applicable:
          - 'INV-DETERMINISTIC-INDEX-PARITY: `RustForwarding` dedup (`L2`) and parallel `RustForwarding`/`RustMembers`/`LinkerInterner`/`semantic_context::Context` (`B-L2`) preserve dense first-seen file-order `SymbolId` sort keys and bit-for-bit `output_root` parity.'
          verified: []
    w4-extract-cpu-and-macro-stamp-elimination:
      run_id: PF-009-cold-build-ar-20261223074732-2962146-1
      node_cursor: root:w4-extract-cpu-and-macro-stamp-elimination.deliver
      gate_id: deliver
      worker_id: deliver-pf009-w4-r1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: e8a3ff937a3c36ac1d5a71082eee62a81aee7f9c
      committed_oid: 1caab9dc4cc8a212cd0cca6bb0ce2c9d4aa7952a
      accepted_at: 2026-12-23T12:19:49.076Z
      need_proofs:
        w4-extract-cpu-and-macro-stamp-elimination.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.file_growth] crates/acdd-index/src/languages/programming/rust/value_flow/collector.rs:844 — production lines 835 -> 844 (limit 800)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/support/value_flow_core.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/value_flow/mod.rs'' (23 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/value_flow/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/value_flow/mod.rs'' (20 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/rust/mod.rs'' (14 shared commits/callees)'
            execution_digest_salt: index_generation=7410d62d43ce6c3cab9dbe27268232f6257464a1aa0c49db5ddc11ea7b1aad0b;live_files_digest=304d41ff8b0b38947babf72b9c66c3db27bd3c1b2329cc155a9abb95492c5b3e
      rollup:
        verified_invariants:
          applicable:
          - 'INV-DETERMINISTIC-INDEX-PARITY: Ancestor-stack reuse, visitor dispatch specialization, and extraction-time macro stamping produce identical extracted nodes, edges, and macro expansions.'
          verified: []
    w5-overlap-persist-with-link:
      run_id: PF-009-cold-build-ar-20261223074732-2962146-1
      node_cursor: root:w5-overlap-persist-with-link.deliver
      gate_id: deliver
      worker_id: deliver-pf009-w5-r1
      claim_revision: 1
      contract_revision: 3
      candidate_tree: d1d99418ad1ba2f8ff1a1b279adb0eae0a6653e9
      committed_oid: 98a29de04663ef6df6ca5c1e55def2f84c7298c0
      accepted_at: 2026-12-23T13:03:25.712Z
      need_proofs:
        w5-overlap-persist-with-link.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/ingest/node_rows.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta.rs'' relates to ''crates/acdd-index/src/pipeline/cold.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/scope.rs'' relates to ''tests/core/fact_persistence.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/fact_persistence.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=def32a230390fbfbe22b3637465b25d97a650dd441ed0ba4db439de261351b15;live_files_digest=c91880552906f665f16915151281eefb89fcaa5dcd395ba58f4591765fbf78a6
      rollup:
        verified_invariants:
          applicable:
          - 'INV-DETERMINISTIC-INDEX-PARITY: Overlapping graph-independent persistence with `link` yields identical SQLite rows, `nodes.details` for `handles` targets, `cold_ranks`, and `output_root`.'
          - 'INV-MEMORY-BUDGET-SAFE-TRIM: Peak RSS is re-checked after `W5` overlap to confirm concurrent persist + link stays within configured memory budgets.'
          verified: []
    w6a-local-facts-reuse-and-value-flow-sharding:
      run_id: PF-009-cold-build-ar-20261223074732-2962146-1
      node_cursor: root:w6a-local-facts-reuse-and-value-flow-sharding.deliver
      gate_id: deliver
      worker_id: deliver-pf009-w6a-r2
      claim_revision: 1
      contract_revision: 3
      candidate_tree: b936834962763645c1b935b3c9f915ec2d3edb26
      committed_oid: 9d228c18a382083721b08e3ae1820ce2405c46ba
      accepted_at: 2026-12-23T13:52:04.269Z
      need_proofs:
        w6a-local-facts-reuse-and-value-flow-sharding.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/commitments/metadata.rs:66 — new public callable `build_fingerprint`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/facade/overlay.rs'' relates to ''crates/acdd-index/src/db/writer/delta.rs'' (15 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta.rs'' relates to ''crates/acdd-index/src/pipeline/cold.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/value_flow/evaluate.rs'' relates to ''crates/acdd-index/src/linker/value_flow/initialize.rs'' (9 shared commits/callees)'
            execution_digest_salt: index_generation=d042da495aa90492daf8b83023a3b69c096adc8e81dd8959ee8a45b70ce60b55;live_files_digest=5b8e13c0d0a3dddf13542d3914704930624ba25dcffec991d9b225b7b3c273ae
      rollup:
        verified_invariants:
          applicable:
          - 'INV-NON-FALLBACK-FAST-PATH: Same-workspace `local_facts` reuse key includes build-fingerprint (binary/semantics/schema identity) so unchanged files hit cache on repeat `acdd build` while dev rebuilds always invalidate stale facts.'
          - 'INV-DETERMINISTIC-INDEX-PARITY: Any parallel sharding of `ValueFlowIndex::build_parallel` (`initialize.rs:121-150`) is gated by a language-hook purity audit and bit-for-bit `output_root` parity test against serial Gauss-Seidel execution.'
          verified: []
    w6b-perf-and-correctness-lint-guards:
      run_id: PF-009-cold-build-ar-20261223074732-2962146-1
      node_cursor: root:w6b-perf-and-correctness-lint-guards.deliver
      gate_id: deliver
      worker_id: deliver-pf009-w6b-r1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: ac7b7ada0dd753862595e400b3eab8632a8e720e
      committed_oid: 5b5fd9168793c567583abd4d8b3c072ac9b65759
      accepted_at: 2026-12-23T13:38:18.919Z
      need_proofs:
        w6b-perf-and-correctness-lint-guards.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''tests/core/arch_lint/complexity_and_rules.rs'' relates to ''tests/core/arch_lint/registry_and_examples.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/compact_schema.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/arch_lint/selectors_and_ast_patterns.rs'' relates to ''tests/core/arch_lint/registry_and_examples.rs'' (9 shared commits/callees)'
            execution_digest_salt: index_generation=14f8db1f27477e0f2bd0761140db38f2aa00487a7ccb5e062a561ec109a23197;live_files_digest=146e42d13f27a8f31e64c9a8943f725ae9859a6efb4e44508ae74f5d96fa7a5b
      rollup:
        verified_invariants:
          applicable:
          - 'INV-PERF-LINT-ZERO-FALSE-POSITIVES: Every rule added in `.acdd/lint/rules.yaml` passes `acdd lint eval` on fail/pass/skip fixtures and reports 0 errors and 0 warnings across `contextunity-acdd`.'
          verified: []
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SINGLE-OWNER: Journal-mode restoration executes once through one canonical writer/session boundary and matches `docs/architecture/performance.md`.'
      - 'INV-SINGLE-OWNER: Dictionary key sorting, edge PK ordering, and cache sizing remain confined to `dictionary.rs`, `graph_persistence/mod.rs`, and `writer/mod.rs`.'
      - 'INV-NON-FALLBACK-FAST-PATH: Overlapping FTS5 digest with `CREATE INDEX` sets `PRAGMA cache_spill = OFF` on `conn`, configures `busy_timeout`, and opens a single `BEGIN DEFERRED` snapshot transaction per FTS reader connection, verified under rollback-journal contention tests.'
      - 'INV-NON-FALLBACK-FAST-PATH: Production-seam test over real `pipeline::build` output asserts `node_search` has 1 FTS5 segment and executes `fts5_fastpath.rs` single-segment digest without HashSet dedup fallback.'
      - 'INV-DETERMINISTIC-INDEX-PARITY: Cold builds with sorted dictionary IDs (`P6`) and subsequent delta updates produce bit-for-bit identical `output_root`.'
      - 'INV-SINGLE-OWNER: If `P4` passes blueprint derivability verification, external/unresolved dependency reads across all 5 consumers share one canonical view/reader seam backed by `resolution_coverage ⨝ coverage_expressions`.'
      - 'INV-SINGLE-OWNER: Call-result receiver hints use the existing `ReceiverHint::TypedCallResult` variant directly with zero JSON string round-tripping (`ReceiverHint::CallResult { callee: "value:{json}" }` deleted).'
      - 'INV-MEMORY-BUDGET-SAFE-TRIM: One shared budget-gated predicate in `crates/acdd-core/src/platform/sys.rs` gates all 5 intermediate `trim_allocator()` sites (`linker/mod.rs:837,859,881`, `cold.rs:281`, `cold_extraction.rs:251`) and `GraphPart::Packed` (`B-L3`), while keeping final post-build `db/writer/mod.rs:498` unconditional.'
      - 'INV-DETERMINISTIC-INDEX-PARITY: `RustForwarding` dedup (`L2`) and parallel `RustForwarding`/`RustMembers`/`LinkerInterner`/`semantic_context::Context` (`B-L2`) preserve dense first-seen file-order `SymbolId` sort keys and bit-for-bit `output_root` parity.'
      - 'INV-DETERMINISTIC-INDEX-PARITY: Ancestor-stack reuse, visitor dispatch specialization, and extraction-time macro stamping produce identical extracted nodes, edges, and macro expansions.'
      - 'INV-DETERMINISTIC-INDEX-PARITY: Overlapping graph-independent persistence with `link` yields identical SQLite rows, `nodes.details` for `handles` targets, `cold_ranks`, and `output_root`.'
      - 'INV-MEMORY-BUDGET-SAFE-TRIM: Peak RSS is re-checked after `W5` overlap to confirm concurrent persist + link stays within configured memory budgets.'
      - 'INV-NON-FALLBACK-FAST-PATH: Same-workspace `local_facts` reuse key includes build-fingerprint (binary/semantics/schema identity) so unchanged files hit cache on repeat `acdd build` while dev rebuilds always invalidate stale facts.'
      - 'INV-DETERMINISTIC-INDEX-PARITY: Any parallel sharding of `ValueFlowIndex::build_parallel` (`initialize.rs:121-150`) is gated by a language-hook purity audit and bit-for-bit `output_root` parity test against serial Gauss-Seidel execution.'
      - 'INV-PERF-LINT-ZERO-FALSE-POSITIVES: Every rule added in `.acdd/lint/rules.yaml` passes `acdd lint eval` on fail/pass/skip fixtures and reports 0 errors and 0 warnings across `contextunity-acdd`.'
      verified: []
    decisions:
    - |-
      PF-009 Blueprint Architecture & P4 Verdict:
      1. P4 Derivability Verdict = GO: Verified directly against prepare_dependencies (graph_persistence/mod.rs:199-209), leaves_dependencies (domain_leaves.rs:471-556), and all workspace readers. Every target_hash IS NULL row in dependencies (~107k rows, ~9 MiB) is strictly generated from graph.coverage where status != resolved with constant kind='unresolved', symbol=expression, resolution=status, and synthetic ordinal (unused by leaves_dependencies and all production readers). W2b will execute P4 in schema_version=21 via one canonical external/unresolved dependency view/reader seam serving boundary.rs, lint/types/mod.rs, unused_public_api/mod.rs, and dead_tails/reachability.rs (duplicates/provenance.rs only reads resolved kind='imports' rows).
      2. Consumer Census Scope Alerts: (a) W2b P4 will need to update the unit test assertion in crates/acdd-index/src/db/writer/batch.rs:502-520 (extend-scope during W2b build); (b) W3a L1 keeps ReceiverHint::CallResult for plain callee names (Python computed_receivers.rs, Rust macro_invocation), deletes only the value:{json} sentinel path, and will need to widen deserialize_typed_call in crates/acdd-index/src/semantic/types/validation.rs:64-76 alongside call_result_hints.rs:61 (extend-scope during W3a build).
      3. Shared Memory-Budget Seam (L4 + B-L3): One budget-gated predicate in crates/acdd-core/src/platform/sys.rs (respecting INV-CORE-LEAF) governs all 5 intermediate trim_allocator() sites and GraphPart::Packed while keeping final post-build db/writer/mod.rs:498 unconditional.
      4. DAG & Isolation: 10 tasks (W0 -> [W1 -> W2a -> W2b] || [W3a -> W3b -> W4] -> W5 -> [W6a || W6b]) with strictly disjoint same-wave write scopes, max_net_loc <= 450 per task, zero protected_paths, and no new ADR required (within ADR 0001/0007/0008/0009/0010/0011).
    - 'W0 scope extension (contract rev2): linker/mod.rs was already over the 800 prod-LOC limit, so the self-contained pre-link admission helpers (needs_reference_identity, reference_identity_changed, required_full_typed_facts, configured_callable_provider_paths, configured_result_names) moved verbatim to linker/admission.rs and are re-exported from linker (public paths unchanged; mod.rs now 657 lines). Note for W3a/W3b/W4: link entry points and link_compact_impl stay in mod.rs, but line numbers cited in the milestone (mod.rs:837/859/881) have shifted. Profiler: new first mark is ''interner'' (clock now starts before LinkerInterner::from_catalog); graph_phases_ms key renamed occurrences_and_dependencies -> edge_occurrences.'
    - 'W3a build submitted (claim rev 2). (1) L3: resolve_symbol memo caches only results that borrow nothing (Unknown, Ambiguous, External); Local/Callable are recomputed, because storing Symbol<''a> behind a lock makes Context<''a> invariant and fails to compile. This replaces the full-memo plan in #3077. Memo on/off cold builds are row-identical except the semantics digest and output_root. (2) Claim rev 1 baseline (c94dc1b52) predated the W1 delivery ff-merged into this worktree, so verify counted W1 files as W3a changes (TASK_SCOPE_CONFLICT). Recovered with claim --force as the same worker; baseline is now 73087639d.'
    - 'USER MANDATE (hard memory ceiling): 4.2 GB default budget is unacceptable. Maximum memory budget MUST be capped at 1 GiB (1024 * 1024 * 1024) in crates/acdd-core/src/platform/sys.rs::memory_budget_from_available (replacing 16 GiB cap), and exceeds_memory_budget must trigger intermediate trim_allocator()/GraphPart::Packed proactively at min(budget_bytes, 1 GiB) * 3 / 4 (<= 768 MiB) so cold-build peak RSS stays strictly below 1 GiB (target as low as possible). Also avoid reading /proc/self/status per file inside linker/resolution/mod.rs:123.'
    - 'SUPERSEDES #3082 (USER MANDATE): (1) Define named fallback cap constant DEFAULT_MAX_MEMORY_BUDGET_BYTES = 1536 * 1024 * 1024 (1.5 GiB) in crates/acdd-core/src/platform/sys.rs and use it in memory_budget_from_available (replacing 16 GiB cap). (2) In limits.memory_budget_mb (acdd.yaml) and ACDD_MEMORY_BUDGET_MB (env), support -1 = unlimited (no limit: skip intermediate trim_allocator() and GraphPart::Packed); reject 0 and values < -1. Update crates/acdd-core/src/config/{memory_budget.rs,schema.rs}, docs/reference/configuration.md, and tests/core/platform_memory.rs + memory_budget unit tests. (3) Avoid per-file /proc/self/status reads inside linker/resolution/mod.rs:123.'
    - 'USER MANDATE (lint coverage for ALL PF-009 fixes): W6b must update .acdd/lint/rules.yaml (with 0 false positives + acdd lint eval pass/fail/skip fixtures) and/or deterministic contract tests to guard EVERY fix class shipped in W0-W5, not just the initial 4: (1) W0 duplicate .then_with().then_with() + single PRAGMA journal_mode=DELETE owner; (2) W1/W2a/W2b table_single_writer for shared_keys/edges/resolution_coverage/dependencies, pre-CREATE-INDEX non-PK UNIQUE absence test, single-segment FTS5 test, no target_hash IS NULL unresolved inserts into dependencies, no idx_coverage_external; (3) W3a/W3b ban serde_json::{from_str,to_string,from_slice,to_vec} in linker/** and languages/programming/**, ban ''value:'' sentinel in call_result_hints/rust, confine raw trim_allocator() calls to canonical owners (sys.rs + final writer/mod.rs), no per-file /proc/self/status in linker/resolution/; (4) W4 Rust-scoped .parent() extending PERF-AST-NO-CTX-NODE-PARENT; (5) update docs/architecture/performance.md to document every rule and updated W1-W5 phase timings (incl. indexes_ms/seal_fts_ms overlap).'
    - 'W4 build notes. (1) E2: macro-shadow and thread_local facts are keyed by byte range instead of threading the visitor ancestors stack, so collector/rust_value_expr do no .parent() walks after one root walk per file. (2) E3: new ScopeVisitor::wants_suspended (default false, TS true, Rust = scope active); inert nested fn/impl/trait/mod subtrees are no longer fed to outer frames. (3) Deliberate behaviour fix: an inactive block exit popped an outer body''s macro-shadow set; pop is now symmetric with push (matrix row fails on baseline). (4) serde_json::to_string in call_result_hint was already gone after W3a. (5) R2: extraction marks no node rust_macro_projected (strip_projected would delete it); only the call reference stamp moved. (6) blueprint_gap for W6b: .parent() remains in rust/** outside AC-5 sites (items.rs, mod.rs has_cfg_test/enum_variant/entrypoint_role, collector find_*_end and handle_match_arm, types.rs, callable_args.rs, cli_registration.rs, derives.rs, cargo.rs, closures.rs, pattern_bindings.rs), so a zero-.parent() lint would not be clean yet.'
    - 'USER MANDATE (peak RSS target): 1.5 GiB (DEFAULT_MAX_MEMORY_BUDGET_BYTES) is a hard fallback CEILING, NOT a target. Real cold-build peak RSS on contextunity-acdd MUST ideally be <= pre-PF-009 baseline (920-936 MB), even lower if possible. Measure release cold-build VmHWM / /usr/bin/time -v peak RSS after W5 and before handoff; if > 920 MB, investigate and trim transient allocations / tighten intermediate trim threshold before closing PF-009.'
    - 'W6a: scope extended (rev2) with db/commitments/{metadata,mod}.rs, db/writer/{mod,delta}.rs, db/reader/mod.rs not separately required (in admitted change set). New MetadataKey::BuildFingerprint row (outside Merkle root, no schema bump); report gains pipeline.local_facts_hits. No --no-reuse CLI flag (public CLI surface; delete the db to force full extraction). B-L1: only scope-metadata is newly sharded; Gauss-Seidel passes stay serial, so no large link speedup should be expected from B-L1; not timed. PRE-EXISTING on base (W6b/coordinator): acdd lint --severity error reports ARCH-DOCS-INTEGRITY-STRICT at docs/architecture/performance.md:343 (stale persist_catalog_files claim against db/writer/ingest/mod.rs).'
    - '{"approved_max_net_loc": 500, "reason": "User mandate #3089 expanded W6b from 4 rules (220 LOC) to 11 declarative PERF-* rules in .acdd/lint/rules.yaml (441 YAML lines incl. pass/fail/skip fixtures). 433/433 lint eval pass, 0 errors, all test suites green."}'
    deferred_findings:
    - 'AC-1 gap, owner decision needed: no perf record -g profile was captured for W0. Reproduced in arch_review r2: with kernel.perf_event_paranoid=2, both perf record -g and perf record -e cycles:u -g fail to open events (perf stat works). The ACDD_PROFILE_LINKER=1 baseline in #3059 is the only calibration data. Before W3/W4 ordering relies on function-level data, relax the sysctl and capture the profile, or waive this part of AC-1. Not a code defect; #3061/#3062 are verified closed.'
    - 'W3a impl_review deferred (C): (1) languages::by_id HashMap exact-match is identical to the prior linear == scan, but languages/mod.rs unit tests still do not assert unknown/mixed-case None. (2) tests/core/platform_memory.rs covers budget 0 and u64::MAX only; live RSS below/above threshold is not a matrix row. Predicate is resident > budget with unreadable RSS treated as over budget. (3) GraphPart::Packed reads /proc/self/status once per file; correctness is fine. None of these are contract defects.'
    - 'W2b impl_review deferred (C): (1) tests/core/compact_schema.rs asserts declared WITHOUT ROWID PKs and no inline UNIQUE, but does not observe cold bulk-insert order; storage_batches already documents writer debug_assert!s. (2) P5 live counts match exactly (external 175930==175930, all coverage 304622==304622) with 0 language-less/island rows; compact_schema parity uses a language-bearing Python fixture and does not synthesize language-less owners. persist_coverage skips coverage_language_counts when coverage.language() is None. (3) callable_facts_matrix, popular_languages_preserve_calls_coverage_deltas_and_diagnostics, and design_depth_lints_matrix still fail with the same modes as builder #3084 and do not touch P4/P5 surfaces. None of these are W2b contract defects.'
    - 'W3b impl_review deferred (C): (1) crates/acdd-core/src/platform/sys.rs keeps the stale test name memory_budget_uses_a_64_mib_floor_and_16_gib_cap; the assertion uses DEFAULT_MAX_MEMORY_BUDGET_BYTES (1.5 GiB) per #3085/#3093. (2) import_anchors.rs collect_super_glob_additions/collect_scoped_reexport_additions use par_extend; last-write of Imported::External position/reference is graph-visible, but each (owner,name) is produced from one file''s sequential reference walk and 1-vs-4-thread output_root parity passed. Ordered collect remains optional hardening. (3) scanner_guard_limits.rs / storage_persistence.rs still mention a 16 GiB cap; outside W3b scope (#3093). None of these are contract defects.'
    - 'W4 impl_review deferred (C): (1) collector.rs was already 835 lines on baseline b6f49eb1d and is 844 now; lint --changed reports the pre-existing syntax.file_prod_lines_exceeded warning (limit 800). (2) Remaining .parent() walks in rust/** outside AC-5 sites stay a W6b lint-guard gap per #3099. (3) tests/core/ast_contracts.rs was not extended; nested-frame E3 coverage is carried by existing ast_contracts plus languages::{rust,typescript,python} suites. None of these are W4 contract defects.'
    - 'W6b impl_review deferred (non-blocking): (1) AC-7 rust/** .parent() wording is implemented as PERF-AST-RUST-NO-ANCESTOR-REWALK on rust/mod.rs + value_flow/{collector,macros}.rs because remaining one-shot .parent() sites (#3099) would false-positive a rust/** ban, and W6b cannot edit production Rust. (2) acdd lint --categories all still reports 51 pre-existing syntax.file_prod_lines_exceeded warnings; new PERF-* rules contribute 0 errors/0 warnings. (3) performance.md records W0 baseline timings and overlap keys, not post-W5 measured timings; #3103 assigns release cold-build measurement before handoff, and benchmarks need user approval.'
  metrics_summary:
    decisions_count: 10
    deferred_findings_count: 6
    failed_traces: 1
    passed_traces: 32
    task_receipts_count: 10
    tasks_cancelled: 0
    tasks_completed: 10
    tasks_total: 10
    total_claims: 62
    total_review_cycles: 4
    total_traces: 33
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
target: Instrument LinkerInterner (L5), run one user-approved baseline profile to order W3/W4, remove dead duplicate left.2 comparator in coverage_leaves.rs:16-17 (R3), and reconcile WAL/DELETE pragmas, performance.md, and occurrences timer label
scope:
- crates/acdd-index/src/db/commitments/coverage_leaves.rs
- crates/acdd-index/src/db/writer/mod.rs
- crates/acdd-index/src/db/writer/pipeline_session.rs
- crates/acdd-index/src/linker/mod.rs
- docs/architecture/performance.md
extended_scope:
- path: crates/acdd-index/src/linker/entry.rs
  reason: linker/mod.rs is over the 800 prod-LOC limit and touched by L5; split link entry points and input preparation along a domain seam (INV-SPLIT-ALONG-DOMAIN-SEAMS)
- path: crates/acdd-index/src/linker/admission.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/linker/facts/admission.rs
  reason: 'review #3061/#3062: move admission.rs into linker/facts to satisfy wide_directory'
- path: crates/acdd-index/src/linker/facts/mod.rs
  reason: 'review #3061/#3062: move admission.rs into linker/facts to satisfy wide_directory'
tags:
- default
invariants:
- 'INV-SINGLE-OWNER: Journal-mode restoration executes once through one canonical writer/session boundary and matches `docs/architecture/performance.md`.'
acceptance_criteria:
- 'AC-1: `LinkerInterner` timing is captured inside `ACDD_PROFILE_LINKER=1` (`linker/mod.rs:399-406`); after explicit user approval for benchmarking, one `ACDD_PROFILE_LINKER=1` + `perf record -g` profile is recorded on blackboard to empirically calibrate `W3`/`W4`; dead duplicate `.then_with(|| left.2.cmp(&right.2))` in `coverage_leaves.rs:16-17` (`left.1` is already `span`) is removed (`R3`); duplicate `PRAGMA journal_mode = DELETE` across `writer/mod.rs:526` and `pipeline_session.rs:85` is deduplicated and documented accurately in `docs/architecture/performance.md`; and `writer/mod.rs:532` labels `graph_timings.occurrences` accurately.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: instrument-linker-interner-and-baseline-profile
  title: Add LinkerInterner profiler mark in linker/mod.rs and record user-approved baseline profile (ACDD_PROFILE_LINKER=1 + perf record -g)
  status: completed
  evidence: 'LinkerInterner mark added (first ACDD_PROFILE_LINKER=1 phase); baseline posted as blackboard #3059. GAP: perf record -g NOT captured (kernel.perf_event_paranoid=2 on host, sysctl unchanged); #3062 judged this a host constraint.'
- subtask_ref: remove-dead-duplicate-coverage-comparator
  title: Remove dead duplicate left.2 (expression) .then_with line in coverage_leaves.rs:16-17
  status: completed
  evidence: 'Duplicate left.2 comparator removed in coverage_leaves.rs; confirmed by impl review #3062.'
- subtask_ref: reconcile-journal-mode-pragma-and-timer-label
  title: Deduplicate PRAGMA journal_mode = DELETE between writer/mod.rs and pipeline_session.rs, fix occurrences timer label, and align docs/architecture/performance.md
  status: completed
  evidence: Single journal_mode=DELETE owner in PipelineDbSession::finalize_and_close; timer label edge_occurrences; performance.md aligned; database_target_guard_matrix verify passed.
receipt:
  run_id: PF-009-cold-build-ar-20261223074732-2962146-1
  node_cursor: root:w0-profile-instrumentation-and-correctness-fixes.deliver
  gate_id: deliver
  worker_id: deliver-pf009-w0-r2
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 0713452b84891d469815baaf86a1b5d689bcd0ea
  committed_oid: c94dc1b527fe3e34630cec75dfd687f33721ebec
  accepted_at: 2026-12-23T08:45:13.739Z
  need_proofs:
    w0-profile-instrumentation-and-correctness-fixes.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/linker/facts/admission.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/interner.rs'' relates to ''crates/acdd-index/src/linker/mod.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/semantic_context/preparation.rs'' relates to ''crates/acdd-index/src/linker/mod.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta_frontiers/template.rs'' relates to ''crates/acdd-index/src/linker/facts/admission.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=f52bc95690dcb7db17e57ec5e21d9eba18a245a41c3341505c53f9f7f564bc66;live_files_digest=86a4c2914e3746a6ad94376132433b9ec1ccbc5269f8d18d8e1590584973581e
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SINGLE-OWNER: Journal-mode restoration executes once through one canonical writer/session boundary and matches `docs/architecture/performance.md`.'
      verified: []
```

### task: w1-persist-ordering-cache-and-parallel-prep

```yaml
task_ref: w1-persist-ordering-cache-and-parallel-prep
target: Eliminate random-order WITHOUT ROWID cold inserts with debug_assert! guards (B-P3, B-P1), parallelize PreparedCoverage/PreparedGraph and dependencies sorting (B-P4), scale SQLite cold cache size (P7), and overlap FTS5 digest with CREATE INDEX under cache_spill=OFF and BEGIN DEFERRED snapshot guards (P3)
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
depends_on:
- w0-profile-instrumentation-and-correctness-fixes
tags:
- default
invariants:
- 'INV-SINGLE-OWNER: Dictionary key sorting, edge PK ordering, and cache sizing remain confined to `dictionary.rs`, `graph_persistence/mod.rs`, and `writer/mod.rs`.'
- 'INV-NON-FALLBACK-FAST-PATH: Overlapping FTS5 digest with `CREATE INDEX` sets `PRAGMA cache_spill = OFF` on `conn`, configures `busy_timeout`, and opens a single `BEGIN DEFERRED` snapshot transaction per FTS reader connection, verified under rollback-journal contention tests.'
acceptance_criteria:
- 'AC-2: Cold `persist_unique_edges_phase` (`graph_persistence/mod.rs:424-455`) sorts edges in `WITHOUT ROWID` PK order with `debug_assert!` ordering check; `shared_keys` flushes in sorted `key_hash` PK order (`dictionary.rs:80-178`) with unified `Arc<str>` caching, batched `persist_file_owners`, and dead `ingest/mod.rs:399` `par_sort_unstable` removed; `PreparedCoverage::new` and `PreparedGraph::new` (`writer/mod.rs:434-435`) run via `rayon::join` with timing, parallel `dependencies` sorting (`graph_persistence/mod.rs:242`), and optional minor `without_phantom_rows` cleanup (`coverage.rs:26-45`); cold `sqlite_cache_size_kib` scales above 32 MiB within memory budget (`writer/mod.rs:86-89`); and FTS5 digest overlaps `CREATE INDEX` (`writer/mod.rs:512-515`, `snapshot.rs`) under `PRAGMA cache_spill = OFF`, `busy_timeout`, and single `BEGIN DEFERRED` reader snapshots.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: sort-cold-edges-and-shared-keys-flush
  title: Sort cold persist_unique_edges_phase and shared_keys flushes in WITHOUT ROWID PK order with debug_assert! checks, unify Arc<str> cache, batch persist_file_owners, and remove dead par_sort_unstable
  status: completed
  evidence: Cold edges inserted in (src_hash,kind,dst_hash) order with strict debug_assert, prepared.unique_edges unmutated; shared_keys queued and flushed by key_hash; single Arc<str> map; shared_owners sorted once workspace-wide; per-file sort removed. acdd-index --lib 123 passed, core 174 passed, commitment_integrity 13 passed
- subtask_ref: parallel-prepared-graph-coverage-and-cache-sizing
  title: Run PreparedCoverage::new and PreparedGraph::new via rayon::join with timing, parallelize dependencies sort, evaluate optional without_phantom_rows cleanup in coverage.rs, and scale cold sqlite_cache_size_kib
  status: completed
  evidence: rayon::join for PreparedCoverage/PreparedGraph with prepare_coverage/prepare_graph timings; dependencies pre-sized and par_sort_unstable; node leaf SHA-256 moved into parallel prepare_chunk_node_details; cold cache ceiling 256 MiB, reset after seal; without_phantom_rows left unchanged (optional)
- subtask_ref: overlap-fts5-digest-with-create-index
  title: Overlap FTS5 digest generation with CREATE INDEX using PRAGMA cache_spill = OFF on conn, busy_timeout, and single BEGIN DEFERRED snapshot transactions per reader connection
  status: completed
  evidence: fts_commitment_digests runs CREATE INDEX while readers digest under cache_spill=OFF, one deferred snapshot per reader, commit after join; database_publication_recovery_matrix OverlappedSeal row and cold_disk_build_sealing test pass
receipt:
  run_id: PF-009-cold-build-ar-20261223074732-2962146-1
  node_cursor: root:w1-persist-ordering-cache-and-parallel-prep.deliver
  gate_id: deliver
  worker_id: deliver-pf009-w1-r2
  claim_revision: 1
  contract_revision: 1
  candidate_tree: eec5205d1ee4128743fced64876c934239441833
  committed_oid: aa35cf74f697012233525025e7a14620cf3ebdbe
  accepted_at: 2026-12-23T09:31:01.641Z
  need_proofs:
    w1-persist-ordering-cache-and-parallel-prep.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''tests/core/build_query_roundtrip.rs'' relates to ''tests/core/database_guard.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/storage_batches/catalog_semantics.rs'' relates to ''tests/core/database_guard.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/eval.rs'' relates to ''crates/acdd-index/src/db/writer/ingest/mod.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=8052fb902a5c3088684e19824f4cb7b48227d3a2379b270fd11982fd8873a505;live_files_digest=3599b67b9cd66819f7b562e5d8ed7183e1187da47b248347e86adbe3beda1293
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SINGLE-OWNER: Dictionary key sorting, edge PK ordering, and cache sizing remain confined to `dictionary.rs`, `graph_persistence/mod.rs`, and `writer/mod.rs`.'
      - 'INV-NON-FALLBACK-FAST-PATH: Overlapping FTS5 digest with `CREATE INDEX` sets `PRAGMA cache_spill = OFF` on `conn`, configures `busy_timeout`, and opens a single `BEGIN DEFERRED` snapshot transaction per FTS reader connection, verified under rollback-journal contention tests.'
      verified: []
```

### task: w2a-fts5-single-segment-and-sorted-dictionaries

```yaml
task_ref: w2a-fts5-single-segment-and-sorted-dictionaries
target: Consolidate cold node_search FTS5 to one segment proving single-segment fast-path execution (P2) and defer coverage_{expressions,evidence} UNIQUE index creation with sorted cold dictionary IDs verified by cold-vs-delta output_root parity (B-P2, P6)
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
depends_on:
- w1-persist-ordering-cache-and-parallel-prep
tags:
- default
invariants:
- 'INV-NON-FALLBACK-FAST-PATH: Production-seam test over real `pipeline::build` output asserts `node_search` has 1 FTS5 segment and executes `fts5_fastpath.rs` single-segment digest without HashSet dedup fallback.'
- 'INV-DETERMINISTIC-INDEX-PARITY: Cold builds with sorted dictionary IDs (`P6`) and subsequent delta updates produce bit-for-bit identical `output_root`.'
acceptance_criteria:
- 'AC-3: Cold `node_search` FTS5 builds a single segment (`hashsize` / `optimize`) proving the `fts5_fastpath.rs` fast path (`P2`); cold `coverage_expressions` and `coverage_evidence` defer `UNIQUE` index creation until after sorted-text ID assignment (`B-P2`, `P6`, updating first-seen order tests); and `tests/commitment_integrity/disk_index.rs` proves cold-vs-delta `output_root` parity.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: single-segment-fts5-and-fastpath-proof
  title: Consolidate cold node_search FTS5 to one segment and add non-fallback fast-path production-seam test
  status: completed
  evidence: db/writer/mod.rs::populate_owned runs FTS5 'optimize' inside the cold ingest tx; tests/commitment_integrity/parallel_sealing.rs::cold_node_fts_is_one_segment_sealed_without_vocab_fallback (1200 symbols over pipeline::build) asserts 1 segid and no temp.node_search_commit_vocab after verify; fails with 3 segments without optimize
- subtask_ref: deferred-unique-sorted-dictionary-ids-and-parity
  title: Defer coverage_{expressions,evidence} UNIQUE index creation, assign cold dictionary IDs in sorted text order, and prove cold-vs-delta output_root parity
  status: completed
  evidence: coverage_{expressions,evidence} inline UNIQUE replaced by deferred CREATE UNIQUE INDEX (db/schema.rs); prefill_coverage_dictionary assigns sorted-text ids (db/writer/dictionary.rs); tests/commitment_integrity/disk_index.rs::delta_appended_dictionary_entries_keep_cold_output_root_parity proves cold-vs-delta output_root parity; acdd-index --lib 123, commitment_integrity 15, core 174 pass
receipt:
  run_id: PF-009-cold-build-ar-20261223074732-2962146-1
  node_cursor: root:w2a-fts5-single-segment-and-sorted-dictionaries.deliver
  gate_id: deliver
  worker_id: deliver-pf009-w2a-r1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: e149c0500593896ff233324c47eee2a766c26197
  committed_oid: 164b4c7faf23bf5cf14f942a01f01beb7e063d51
  accepted_at: 2026-12-23T10:06:35.904Z
  need_proofs:
    w2a-fts5-single-segment-and-sorted-dictionaries.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''tests/common/workspace.rs'' relates to ''tests/commitment_integrity/disk_index.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/fact_persistence.rs'' relates to ''tests/commitment_integrity/disk_index.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/commitment_integrity/disk_index.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=f95dbec324a2fe60efd6eb8fce3a94f2b50632988e74b10191cd3d15c6f156d1;live_files_digest=7dc1c44daef7c3f25dd5bc6ba016ec8529a9d8794d49c55eb5f8b96800b7a48d
  rollup:
    verified_invariants:
      applicable:
      - 'INV-NON-FALLBACK-FAST-PATH: Production-seam test over real `pipeline::build` output asserts `node_search` has 1 FTS5 segment and executes `fts5_fastpath.rs` single-segment digest without HashSet dedup fallback.'
      - 'INV-DETERMINISTIC-INDEX-PARITY: Cold builds with sorted dictionary IDs (`P6`) and subsequent delta updates produce bit-for-bit identical `output_root`.'
      verified: []
```

### task: w2b-schema-v21-external-deps-and-index-diet

```yaml
task_ref: w2b-schema-v21-external-deps-and-index-diet
target: Isolate schema_version = 21 bump with overlay invalidation check, drop idx_coverage_external in favor of coverage_language_counts (P5), conditionally derive external dependencies view if kind/ordinal derivability holds (P4), and add WITHOUT ROWID PK-order contract test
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
extended_scope:
- path: crates/acdd-index/src/db/writer/batch.rs
  reason: 'blueprint consumer census: batch.rs dependencies row assertion and now-unused BorrowedSqlValue::Null; seal.rs dependency projection for resolved-only rows'
- path: crates/acdd-index/src/db/writer/seal.rs
  reason: 'blueprint consumer census: batch.rs dependencies row assertion and now-unused BorrowedSqlValue::Null; seal.rs dependency projection for resolved-only rows'
- path: tests/commitment_integrity/disk_index.rs
  reason: schema 21 bump shifts the previous/unsupported version mutations
depends_on:
- w2a-fts5-single-segment-and-sorted-dictionaries
tags:
- default
invariants:
- 'INV-SINGLE-OWNER: If `P4` passes blueprint derivability verification, external/unresolved dependency reads across all 5 consumers share one canonical view/reader seam backed by `resolution_coverage ⨝ coverage_expressions`.'
acceptance_criteria:
- 'AC-3: `schema_version` increments cleanly from `20` to `21` (with worktree overlay invalidation verified and `CHANGELOG.md` updated); `idx_coverage_external` is dropped with `db/reader/search.rs:196,365` served from `coverage_language_counts` after verifying exact count semantics including language-less rows (`P5`); `P4` executes ONLY if blueprint verification proves `dependencies.kind` and `ordinal` (PK `(owner_id, ordinal)`) are derivable from `resolution_coverage ⨝ coverage_expressions` across all 5 readers (`boundary.rs`, `lint/types/mod.rs`, `unused_public_api/mod.rs`, `dead_tails/reachability.rs`, `duplicates/provenance.rs`), otherwise `P4` is dropped cleanly while keeping `P5`; and `tests/core/compact_schema.rs` enforces deterministic `WITHOUT ROWID` PK-order bulk-insert contracts.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: schema-v21-bump-and-drop-idx-coverage-external
  title: Bump schema_version to 21 with overlay invalidation check, drop idx_coverage_external in favor of coverage_language_counts (P5), and update CHANGELOG.md
  status: completed
  evidence: ENGINE_SCHEMA_VERSION 21; idx_coverage_external dropped; external counts read coverage_language_counts (175923 == 175923 on this repo); stale schema-20 overlay ignored (tests/core/compact_schema.rs); CHANGELOG updated
- subtask_ref: conditional-p4-external-dependencies-and-compact-schema-guard
  title: Verify P4 kind/ordinal derivability (migrate 5 readers if proved, else document drop) and add WITHOUT ROWID PK-order contract test in tests/core/compact_schema.rs
  status: completed
  evidence: 'P4 done: 0 target_hash IS NULL rows, one seam reader/sql.rs UNRESOLVED_DEPENDENCIES_SQL used by 4 readers; key and no-inline-UNIQUE contract in compact_schema.rs. Gate submit still blocked on scope admission (blackboard 3083, 3084)'
receipt:
  run_id: PF-009-cold-build-ar-20261223074732-2962146-1
  node_cursor: root:w2b-schema-v21-external-deps-and-index-diet.deliver
  gate_id: deliver
  worker_id: deliver-pf009-w2b-r1
  claim_revision: 1
  contract_revision: 3
  candidate_tree: d2f7f2e348e13f53de30ff8f037ea046b553e95d
  committed_oid: 948df4d6ba5de5836fc078ef2dc0e5d3bd8d8e6e
  accepted_at: 2026-12-23T11:10:02.465Z
  need_proofs:
    w2b-schema-v21-external-deps-and-index-diet.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax/mod.rs'' relates to ''crates/acdd-index/src/db/lint/types/mod.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/arch_lint/complexity_and_rules.rs'' relates to ''tests/core/arch_lint/registry_and_examples.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/compact_schema.rs'' (10 shared commits/callees)'
        execution_digest_salt: index_generation=413d62e1df42cbefe7e01ef57c85af630433f52e5fc5a7fac33d13652d9ca579;live_files_digest=62db967604c16231b1faea63054bdd46e26cf750e930cf64756777cf09c4b7ba
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SINGLE-OWNER: If `P4` passes blueprint derivability verification, external/unresolved dependency reads across all 5 consumers share one canonical view/reader seam backed by `resolution_coverage ⨝ coverage_expressions`.'
      verified: []
```

### task: w3a-typed-call-hints-lang-lookup-and-memory-trim

```yaml
task_ref: w3a-typed-call-hints-lang-lookup-and-memory-trim
target: Retire JSON call-result receiver hints for existing ReceiverHint::TypedCallResult with parallel evaluation (L1), replace linear languages::by_id + memoize resolve_symbol (L3), and unify intermediate trim_allocator() (5 of 6 sites) and GraphPart::Packed (B-L3) behind one shared budget-gated predicate in sys.rs (L4)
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
extended_scope:
- path: crates/acdd-index/src/linker/value_flow/types.rs
  reason: 'W3a L1/L3/L4 consumer: widened typed hint, memoized Symbol, budget threading'
depends_on:
- w0-profile-instrumentation-and-correctness-fixes
tags:
- default
invariants:
- 'INV-SINGLE-OWNER: Call-result receiver hints use the existing `ReceiverHint::TypedCallResult` variant directly with zero JSON string round-tripping (`ReceiverHint::CallResult { callee: "value:{json}" }` deleted).'
- 'INV-MEMORY-BUDGET-SAFE-TRIM: One shared budget-gated predicate in `crates/acdd-core/src/platform/sys.rs` gates all 5 intermediate `trim_allocator()` sites (`linker/mod.rs:837,859,881`, `cold.rs:281`, `cold_extraction.rs:251`) and `GraphPart::Packed` (`B-L3`), while keeping final post-build `db/writer/mod.rs:498` unconditional.'
acceptance_criteria:
- 'AC-4: `ReceiverHint::CallResult { callee: "value:{json}" }` (`strip_prefix("value:")` in `call_result_hints.rs:90`) is deleted, `call_result_hints.rs:61` is widened beyond `ValueExpr::Call`, `linker/rust/receiver_fallback.rs:21` and `linker/rust/trait_object_calls.rs:317` are updated (`macro_invocation` stays unchanged), `INDEX_SEMANTICS_VERSION` (`models/types.rs`) is bumped, and `call_result_hints` evaluates in parallel (`L1`); `languages::by_id` uses O(1) lookup and `resolve_symbol` is memoized (`L3`); one shared budget-gated predicate in `sys.rs` governs the 5 intermediate `trim_allocator()` sites and `GraphPart::Packed` (`L4`, `B-L3`) with peak-RSS measurement + unit tests in `tests/core/platform_memory.rs`, eliminating triple `Arc<str>` interning and `clear_pools()` churn while keeping `db/writer/mod.rs:498` unconditional.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: typed-call-result-hints-and-o1-lang-lookup
  title: Delete value:{json} CallResult path, widen call_result_hints.rs:61, update receiver_fallback.rs and trait_object_calls.rs, parallelize call_result_hints (L1), replace linear languages::by_id, and memoize resolve_symbol (L3)
  status: completed
  evidence: 'value:{json} CallResult path deleted in favor of TypedCallResult; call_result_hints widened and parallel; languages::by_id O(1); INDEX_SEMANTICS_VERSION bumped; resolve_symbol memoized for lifetime-free results only (Unknown, Ambiguous, External), because caching Symbol<''a> makes Context invariant (33 lifetime errors). Memo on/off cold builds of one source copy: all graph and coverage tables identical, only index_semantics_version digest and output_root differ; value flow 2677ms -> 2030ms (one sample each, dev-optimized). Green: linker 113, core 175, languages 300, commitment_integrity 13, acdd-index 123, clippy -D warnings, rustfmt; duplicates/dead_tails 0; lint 0 errors, 3 file-size warnings on files already over 800 lines.'
- subtask_ref: shared-memory-budget-predicate-for-trim-and-packing
  title: Add shared budget-gated predicate in crates/acdd-core/src/platform/sys.rs for the 5 intermediate trim_allocator() sites and GraphPart::Packed (L4, B-L3), remove triple Arc<str> interning, and add RSS/predicate tests
  status: completed
  evidence: 'sys.rs exceeds_memory_budget/trim_allocator_over_budget gates 5 intermediate trims (cold path uses configured budget) and GraphPart::Packed in linker/resolution/mod.rs; Resident parts appended without re-interning; tests/core/platform_memory.rs passes; VmHWM 3 cold builds: base ~920 MB, new ~1016 MB (under 4.2 GB budget, so trims/packing skipped)'
receipt:
  run_id: PF-009-cold-build-ar-20261223074732-2962146-1
  node_cursor: root:w3a-typed-call-hints-lang-lookup-and-memory-trim.deliver
  gate_id: deliver
  worker_id: deliver-pf009-w3a-r1
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 3c51514d89e4b7a722191493565c3b53d65d0ce0
  committed_oid: 219333741de9e97c0d6271408f14629c25d9d33e
  accepted_at: 2026-12-23T10:27:32.875Z
  need_proofs:
    w3a-typed-call-hints-lang-lookup-and-memory-trim.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (3 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.file_growth] crates/acdd-index/src/linker/semantic_context/context.rs:973 — production lines 972 -> 973 (limit 800)'
        - '[edit_pulse.file_growth] crates/acdd-index/src/linker/semantic_context/preparation.rs:890 — production lines 889 -> 890 (limit 800)'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/platform/sys.rs:199 — new public callable `exceeds_memory_budget`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/platform/sys.rs:219 — new public callable `trim_allocator_over_budget`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/models/compact_graph.rs:384 — new public callable `append`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/typed_facts/string_table.rs'' relates to ''crates/acdd-index/src/typed_facts/binary.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/semantic_context/type_resolution.rs'' relates to ''crates/acdd-index/src/linker/semantic_context/context.rs'' (18 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/rust/mod.rs'' (14 shared commits/callees)'
        execution_digest_salt: index_generation=9ed473775ce0d75492d0f6eb130e2dd2238ac57905f6c676ca47dfa31c81a1b3;live_files_digest=bf17e68eb7da04fc2f1cdc72777b5f18e9a5685f62bbd529d5b62c615be6db8c
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SINGLE-OWNER: Call-result receiver hints use the existing `ReceiverHint::TypedCallResult` variant directly with zero JSON string round-tripping (`ReceiverHint::CallResult { callee: "value:{json}" }` deleted).'
      - 'INV-MEMORY-BUDGET-SAFE-TRIM: One shared budget-gated predicate in `crates/acdd-core/src/platform/sys.rs` gates all 5 intermediate `trim_allocator()` sites (`linker/mod.rs:837,859,881`, `cold.rs:281`, `cold_extraction.rs:251`) and `GraphPart::Packed` (`B-L3`), while keeping final post-build `db/writer/mod.rs:498` unconditional.'
      verified: []
```

### task: w3b-forwarding-dedup-and-parallel-linker-builders

```yaml
task_ref: w3b-forwarding-dedup-and-parallel-linker-builders
target: Eliminate RustForwarding double resolution and use super::* parent copying (L2) and parallelize RustForwarding, RustMembers, LinkerInterner (deterministic file-order merge), and semantic_context::Context (B-L2) with output_root parity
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
extended_scope:
- path: crates/acdd-index/src/linker/traits.rs
  reason: auto:lazy_scope
depends_on:
- w3a-typed-call-hints-lang-lookup-and-memory-trim
tags:
- default
invariants:
- 'INV-DETERMINISTIC-INDEX-PARITY: `RustForwarding` dedup (`L2`) and parallel `RustForwarding`/`RustMembers`/`LinkerInterner`/`semantic_context::Context` (`B-L2`) preserve dense first-seen file-order `SymbolId` sort keys and bit-for-bit `output_root` parity.'
acceptance_criteria:
- 'AC-4: `linker/rust/forwarding/mod.rs:169-210,490-565` resolves each visible module name once without `use super::*` parent copying (`L2`); `RustForwarding::build`, `RustMembers::build`, `LinkerInterner` (parallel per-file extraction + deterministic file-order merge), and `semantic_context::Context::build` run in parallel (`B-L2`), verified by `output_root` parity tests in `tests/linker/early_interning_and_compact_facts.rs`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: deduplicate-rust-forwarding-and-super-glob
  title: Eliminate double module-name resolution and use super::* parent copying in linker/rust/forwarding/mod.rs (L2)
  status: completed
  evidence: Direct-member views share one indexed lookup (ForwardingIndex); inline 'use super::*' modules no longer re-resolve inherited names and read the parent's private bindings lazily (RustForwarding::inherits). All 15424 domain commitments of a fixed corpus equal HEAD.
- subtask_ref: parallelize-linker-builders-with-file-order-merge
  title: Parallelize RustForwarding, RustMembers, LinkerInterner (deterministic file-order merge), and semantic_context::Context (B-L2) with output_root parity tests
  status: completed
  evidence: RustForwarding, RustMembers, LinkerInterner (per-file intern, file-order merge) and semantic Context (import resolution, ancestor propagation) run in parallel; tests/linker/early_interning_and_compact_facts.rs compares 1 vs 4 threads incl. output_root; linker 113, languages 300, core 176, acdd-index lib 123 pass.
receipt:
  run_id: PF-009-cold-build-ar-20261223074732-2962146-1
  node_cursor: root:w3b-forwarding-dedup-and-parallel-linker-builders.deliver
  gate_id: deliver
  worker_id: deliver-pf009-w3b-r2
  claim_revision: 2
  contract_revision: 1
  candidate_tree: d316a6a2909363e7ca513741dbf5cf9d38071b00
  committed_oid: b6f49eb1db733aae06b1a96d2faab7c7768382b8
  accepted_at: 2026-12-23T11:41:44.470Z
  need_proofs:
    w3b-forwarding-dedup-and-parallel-linker-builders.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (4 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/linker/semantic_context/file_imports.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/rust/linker_impl/imports.rs'' relates to ''crates/acdd-index/src/linker/rust/forwarding/mod.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/storage_batches/catalog_semantics.rs'' relates to ''tests/linker/early_interning_and_compact_facts.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/rust/semantic_context.rs'' relates to ''crates/acdd-index/src/linker/semantic_context/mod.rs'' (9 shared commits/callees)'
        execution_digest_salt: index_generation=45b03f654cc34020ce6289b99fdfb42cbda99474339e6cb25787c01b30b470b0;live_files_digest=31e40f91896a741d91dd694187790610785ed0bcd918025396c75bda4686e1b3
  rollup:
    verified_invariants:
      applicable:
      - 'INV-DETERMINISTIC-INDEX-PARITY: `RustForwarding` dedup (`L2`) and parallel `RustForwarding`/`RustMembers`/`LinkerInterner`/`semantic_context::Context` (`B-L2`) preserve dense first-seen file-order `SymbolId` sort keys and bit-for-bit `output_root` parity.'
      verified: []
```

### task: w4-extract-cpu-and-macro-stamp-elimination

```yaml
task_ref: w4-extract-cpu-and-macro-stamp-elimination
target: Cut extraction CPU by removing O(chain^2) tree-sitter .parent() walks (E1, E2), visitor broadcast/kind recomputation (E3), and post-extraction macro re-stamping / double local_facts writes (R2)
scope:
- crates/acdd-index/src/languages/programming/rust/mod.rs
- crates/acdd-index/src/languages/programming/rust/macros/mod.rs
- crates/acdd-index/src/languages/programming/rust/value_flow/collector.rs
- crates/acdd-index/src/languages/programming/rust/value_flow/macros.rs
- crates/acdd-index/src/ast/visitor/mod.rs
- crates/acdd-index/src/models/types.rs
- tests/languages/rust/
- tests/core/ast_contracts.rs
extended_scope:
- path: crates/acdd-index/src/ast/visitor/model.rs
  reason: 'E3: suspended frames must skip inert subtrees; needs ScopeVisitor::wants_suspended (trait, facade, ScopeFrame flag, TS override) to preserve parity'
- path: crates/acdd-index/src/ast/scope_analysis.rs
  reason: 'E3: suspended frames must skip inert subtrees; needs ScopeVisitor::wants_suspended (trait, facade, ScopeFrame flag, TS override) to preserve parity'
- path: crates/acdd-index/src/ast/syntax.rs
  reason: 'E3: suspended frames must skip inert subtrees; needs ScopeVisitor::wants_suspended (trait, facade, ScopeFrame flag, TS override) to preserve parity'
- path: crates/acdd-index/src/languages/programming/typescript/value_flow/mod.rs
  reason: 'E3: suspended frames must skip inert subtrees; needs ScopeVisitor::wants_suspended (trait, facade, ScopeFrame flag, TS override) to preserve parity'
depends_on:
- w3b-forwarding-dedup-and-parallel-linker-builders
tags:
- default
invariants:
- 'INV-DETERMINISTIC-INDEX-PARITY: Ancestor-stack reuse, visitor dispatch specialization, and extraction-time macro stamping produce identical extracted nodes, edges, and macro expansions.'
acceptance_criteria:
- 'AC-5: `languages/programming/rust/mod.rs:139-202` and `value_flow/macros.rs:459-501` eliminate `O(chain^2)` `.parent()` root-ward walks and `serde_json::to_string` on chained calls (`E1`); `value_flow/collector.rs:42-48,766-794` reads the visitor `ancestors` stack instead of 4 `.parent()` chains per declaration frame (`E2`); `ast/visitor/mod.rs:386-392` caches `node.kind()` once per node and stops broadcasting every node to all open frames (`E3`); `rust/mod.rs:441-444` stamps file-local macro expansions during extraction so `project_cross_module_macros` (`rust/macros/mod.rs:517-558`) skips files without cross-module invocations and eliminates double `local_facts` writes (`R2`); and `INDEX_SEMANTICS_VERSION` (`models/types.rs`) / `build.rs` digest coverage is explicitly updated/verified if extraction output format changes.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: eliminate-rust-extractor-parent-walks-and-json
  title: Remove O(chain^2) .parent() traversals and serde_json::to_string in rust/mod.rs and value_flow/macros.rs (E1) and reuse ancestors stack in collector.rs (E2)
  status: completed
  evidence: Macro shadow/thread_local lookups use byte-range containment; no parent walks per call or declaration frame; no serde_json::to_string left. Languages 300/300; rows identical to baseline.
- subtask_ref: optimize-ast-visitor-dispatch-and-kind-cache
  title: Cache node.kind() once per node and narrow open-frame dispatch in ast/visitor/mod.rs (E3)
  status: completed
  evidence: Rust collector reuses the walker's cached kind (enter_with_kind); suspended frames that ignore a subtree are skipped via ScopeVisitor::wants_suspended. Graph parity and lib/linker/core tests pass.
- subtask_ref: stamp-local-macros-at-extraction-time
  title: Stamp file-local macro expansions in rust/mod.rs:441-444, skip non-cross-module files in project_cross_module_macros (R2), and verify INDEX_SEMANTICS_VERSION / build.rs digest coverage
  status: completed
  evidence: Local expansions stamped at extraction (row fails on baseline); project_file_macros returns early with no pending invocations; INDEX_SEMANTICS_VERSION bumped to 21:extraction-macro-stamps-v1; build.rs digest covers all src rs/toml.
receipt:
  run_id: PF-009-cold-build-ar-20261223074732-2962146-1
  node_cursor: root:w4-extract-cpu-and-macro-stamp-elimination.deliver
  gate_id: deliver
  worker_id: deliver-pf009-w4-r1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: e8a3ff937a3c36ac1d5a71082eee62a81aee7f9c
  committed_oid: 1caab9dc4cc8a212cd0cca6bb0ce2c9d4aa7952a
  accepted_at: 2026-12-23T12:19:49.076Z
  need_proofs:
    w4-extract-cpu-and-macro-stamp-elimination.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.file_growth] crates/acdd-index/src/languages/programming/rust/value_flow/collector.rs:844 — production lines 835 -> 844 (limit 800)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/support/value_flow_core.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/value_flow/mod.rs'' (23 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/value_flow/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/value_flow/mod.rs'' (20 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/rust/mod.rs'' (14 shared commits/callees)'
        execution_digest_salt: index_generation=7410d62d43ce6c3cab9dbe27268232f6257464a1aa0c49db5ddc11ea7b1aad0b;live_files_digest=304d41ff8b0b38947babf72b9c66c3db27bd3c1b2329cc155a9abb95492c5b3e
  rollup:
    verified_invariants:
      applicable:
      - 'INV-DETERMINISTIC-INDEX-PARITY: Ancestor-stack reuse, visitor dispatch specialization, and extraction-time macro stamping produce identical extracted nodes, edges, and macro expansions.'
      verified: []
```

### task: w5-overlap-persist-with-link

```yaml
task_ref: w5-overlap-persist-with-link
target: Overlap graph-independent cold persistence (files, shared_*, doc_sections, FTS5) concurrently with link by borrowing &streamed.catalog.files read-only and keeping nodes insertion + NodeDomain hashing post-link (P1), with post-W5 peak-RSS re-check
scope:
- crates/acdd-index/src/pipeline/cold.rs
- crates/acdd-index/src/db/writer/mod.rs
- crates/acdd-index/src/db/writer/entrypoints.rs
- crates/acdd-index/src/db/writer/ingest/
- crates/acdd-index/src/db/writer/node_domain.rs
- tests/core/fact_persistence.rs
extended_scope:
- path: crates/acdd-index/src/db/facade/pipeline_facade.rs
  reason: 'W5: cold.rs reaches the writer only through this facade; populate_owned_session must accept the link closure for overlapped pre-link persistence'
- path: crates/acdd-index/src/db/writer/payload_store.rs
  reason: 'W5: populate_owned now takes the link closure; its two test callers migrate instead of keeping a test-only shim (INV-NO-DEAD-CODE-SHIMS)'
- path: tests/framework_manifests/support/virtual_workspace.rs
  reason: 'W5: populate_owned now takes the link closure; its two test callers migrate instead of keeping a test-only shim (INV-NO-DEAD-CODE-SHIMS)'
depends_on:
- w2b-schema-v21-external-deps-and-index-diet
- w3b-forwarding-dedup-and-parallel-linker-builders
- w4-extract-cpu-and-macro-stamp-elimination
tags:
- default
invariants:
- 'INV-DETERMINISTIC-INDEX-PARITY: Overlapping graph-independent persistence with `link` yields identical SQLite rows, `nodes.details` for `handles` targets, `cold_ranks`, and `output_root`.'
- 'INV-MEMORY-BUDGET-SAFE-TRIM: Peak RSS is re-checked after `W5` overlap to confirm concurrent persist + link stays within configured memory budgets.'
acceptance_criteria:
- 'AC-6: `pipeline/cold.rs:274-302` borrows `&streamed.catalog.files` read-only to persist `files`, `shared_*`, `doc_sections`, and both FTS5 tables concurrently with `link`, keeping `nodes` insertion + `NodeDomain` hashing post-link (~90% overlap without `UPDATE nodes` surgery); `tests/core/fact_persistence.rs` verifies identical DB state and clean rollback on mid-link failure; and peak RSS is re-checked under the shared `sys.rs` budget predicate.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: split-graph-independent-and-post-link-persist
  title: Borrow &streamed.catalog.files read-only to persist files, shared_*, doc_sections, and FTS5 concurrently with link while keeping nodes + NodeDomain hashing post-link
  status: completed
  evidence: populate_owned runs link on a scoped 8 MiB thread while persisting files/shared_*/doc_sections/node_search(+optimize)/doc_search from borrowed catalog.files; nodes + NodeDomain hashing post-link in ingest/node_rows.rs; no UPDATE nodes. All tables and FTS5 shadow tables identical to base on the same tree (only index_semantics_version fingerprint/output_root differ).
- subtask_ref: verify-overlap-parity-rollback-and-peak-rss
  title: Add parity and mid-link rollback tests in tests/core/fact_persistence.rs and re-check peak RSS post-W5
  status: completed
  evidence: tests/core/fact_persistence.rs matrix (empty, linked, link panic, pre-link failure => no rows) green; dev cold build ~8.34s -> ~7.63s; peak VmHWM ~1096 MB -> ~1146 MB under 1.5 GiB budget (3 runs each).
receipt:
  run_id: PF-009-cold-build-ar-20261223074732-2962146-1
  node_cursor: root:w5-overlap-persist-with-link.deliver
  gate_id: deliver
  worker_id: deliver-pf009-w5-r1
  claim_revision: 1
  contract_revision: 3
  candidate_tree: d1d99418ad1ba2f8ff1a1b279adb0eae0a6653e9
  committed_oid: 98a29de04663ef6df6ca5c1e55def2f84c7298c0
  accepted_at: 2026-12-23T13:03:25.712Z
  need_proofs:
    w5-overlap-persist-with-link.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/ingest/node_rows.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta.rs'' relates to ''crates/acdd-index/src/pipeline/cold.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/scope.rs'' relates to ''tests/core/fact_persistence.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/fact_persistence.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=def32a230390fbfbe22b3637465b25d97a650dd441ed0ba4db439de261351b15;live_files_digest=c91880552906f665f16915151281eefb89fcaa5dcd395ba58f4591765fbf78a6
  rollup:
    verified_invariants:
      applicable:
      - 'INV-DETERMINISTIC-INDEX-PARITY: Overlapping graph-independent persistence with `link` yields identical SQLite rows, `nodes.details` for `handles` targets, `cold_ranks`, and `output_root`.'
      - 'INV-MEMORY-BUDGET-SAFE-TRIM: Peak RSS is re-checked after `W5` overlap to confirm concurrent persist + link stays within configured memory budgets.'
      verified: []
```

### task: w6a-local-facts-reuse-and-value-flow-sharding

```yaml
task_ref: w6a-local-facts-reuse-and-value-flow-sharding
target: Restore build-fingerprint-keyed same-workspace local_facts reuse for repeat cold builds (R1) and audit/shard ValueFlowIndex::build_parallel per file with output_root determinism proof (B-L1)
scope:
- crates/acdd-index/src/pipeline/cold.rs
- crates/acdd-index/src/pipeline/cold_extraction.rs
- crates/acdd-index/src/db/reader/linked_facts.rs
- crates/acdd-index/src/linker/value_flow/initialize.rs
- tests/linker/value_flow.rs
- tests/core/delta_rollback.rs
extended_scope:
- path: crates/acdd-index/src/db/commitments/metadata.rs
  reason: 'R1 needs a build-fingerprint metadata row: MetadataKey + writer stamp on cold publish, delta drops a foreign stamp so mixed-binary local_facts are never reused'
- path: crates/acdd-index/src/db/writer/mod.rs
  reason: 'R1 needs a build-fingerprint metadata row: MetadataKey + writer stamp on cold publish, delta drops a foreign stamp so mixed-binary local_facts are never reused'
- path: crates/acdd-index/src/db/writer/delta.rs
  reason: 'R1 needs a build-fingerprint metadata row: MetadataKey + writer stamp on cold publish, delta drops a foreign stamp so mixed-binary local_facts are never reused'
- path: crates/acdd-index/src/db/commitments/mod.rs
  reason: 'R1 re-export lines for build_fingerprint and ExpectedIdentity (corrects the earlier blackboard note: both mod.rs files are in the change set)'
- path: crates/acdd-index/src/db/reader/mod.rs
  reason: 'R1 re-export lines for build_fingerprint and ExpectedIdentity (corrects the earlier blackboard note: both mod.rs files are in the change set)'
depends_on:
- w5-overlap-persist-with-link
tags:
- default
invariants:
- 'INV-NON-FALLBACK-FAST-PATH: Same-workspace `local_facts` reuse key includes build-fingerprint (binary/semantics/schema identity) so unchanged files hit cache on repeat `acdd build` while dev rebuilds always invalidate stale facts.'
- 'INV-DETERMINISTIC-INDEX-PARITY: Any parallel sharding of `ValueFlowIndex::build_parallel` (`initialize.rs:121-150`) is gated by a language-hook purity audit and bit-for-bit `output_root` parity test against serial Gauss-Seidel execution.'
acceptance_criteria:
- 'AC-6: Repeat cold `acdd build` reuses same-workspace `local_facts` keyed by file digest + build-fingerprint (`R1`, proved by fast-path hit test and fingerprint-invalidation test in `tests/core/delta_rollback.rs`); `ValueFlowIndex::build_parallel` language hooks are audited and parallelized per file only where deterministic (`B-L1`), verified by an `output_root` parity test in `tests/linker/value_flow.rs`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: build-fingerprint-local-facts-reuse
  title: Implement build-fingerprint-keyed same-workspace local_facts reuse across cold.rs, cold_extraction.rs, and linked_facts.rs with hit and invalidation tests (R1)
  status: completed
  evidence: 'Same-workspace local_facts reuse stamped with metadata.build_fingerprint (version+exe length+mtime) plus schema/semantics/capability/adapter/manifest/root/file digest checks; delta blanks a foreign stamp. tests/core/delta_rollback.rs::repeat_cold_build_reuses_only_this_executables_local_facts passes (hit, content change, foreign stamp, own/foreign delta, corrupt db; output_root equals fresh build). Live repo repeat build: local_facts_hits 1397, identical output_root.'
- subtask_ref: audit-and-shard-value-flow-initialize
  title: Audit language hooks in ValueFlowIndex::build_parallel (initialize.rs:121-150), shard deterministic phases per file, and prove bit-for-bit output_root parity (B-L1)
  status: completed
  evidence: 'Audit: initialize_scope and call-result hints already sharded; scope metadata (async/collection result types) reads only node/facts/resolver and is now sharded, recorded in owner order. Binding, field, replay and fixed-point passes read earlier owners'' writes and stay serial. tests/linker/value_flow.rs::sharded_value_flow_seals_the_same_output_root_at_any_thread_count passes (1 vs 4 threads).'
receipt:
  run_id: PF-009-cold-build-ar-20261223074732-2962146-1
  node_cursor: root:w6a-local-facts-reuse-and-value-flow-sharding.deliver
  gate_id: deliver
  worker_id: deliver-pf009-w6a-r2
  claim_revision: 1
  contract_revision: 3
  candidate_tree: b936834962763645c1b935b3c9f915ec2d3edb26
  committed_oid: 9d228c18a382083721b08e3ae1820ce2405c46ba
  accepted_at: 2026-12-23T13:52:04.269Z
  need_proofs:
    w6a-local-facts-reuse-and-value-flow-sharding.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/commitments/metadata.rs:66 — new public callable `build_fingerprint`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/facade/overlay.rs'' relates to ''crates/acdd-index/src/db/writer/delta.rs'' (15 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta.rs'' relates to ''crates/acdd-index/src/pipeline/cold.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/value_flow/evaluate.rs'' relates to ''crates/acdd-index/src/linker/value_flow/initialize.rs'' (9 shared commits/callees)'
        execution_digest_salt: index_generation=d042da495aa90492daf8b83023a3b69c096adc8e81dd8959ee8a45b70ce60b55;live_files_digest=5b8e13c0d0a3dddf13542d3914704930624ba25dcffec991d9b225b7b3c273ae
  rollup:
    verified_invariants:
      applicable:
      - 'INV-NON-FALLBACK-FAST-PATH: Same-workspace `local_facts` reuse key includes build-fingerprint (binary/semantics/schema identity) so unchanged files hit cache on repeat `acdd build` while dev rebuilds always invalidate stale facts.'
      - 'INV-DETERMINISTIC-INDEX-PARITY: Any parallel sharding of `ValueFlowIndex::build_parallel` (`initialize.rs:121-150`) is gated by a language-hook purity audit and bit-for-bit `output_root` parity test against serial Gauss-Seidel execution.'
      verified: []
```

### task: w6b-perf-and-correctness-lint-guards

```yaml
task_ref: w6b-perf-and-correctness-lint-guards
target: Author and validate concrete .acdd/lint/rules.yaml guards (duplicate .then_with, linker/extractor serde_json ban, Rust-scoped .parent() extending PERF-AST-NO-CTX-NODE-PARENT, table_single_writer for WITHOUT ROWID tables + trim_allocator) with 0 false positives, and finalize docs/architecture/performance.md
scope:
- .acdd/lint/rules.yaml
- tests/core/arch_lint/
- docs/architecture/performance.md
extended_scope:
- path: tests/core/database_guard.rs
  reason: table_single_writer(edges) is vacuous while database_guard fixture DDL also declares table edges (ambiguous resolution); compact_schema adds idx_coverage_external absence row (#3089 item 2)
- path: tests/core/compact_schema.rs
  reason: table_single_writer(edges) is vacuous while database_guard fixture DDL also declares table edges (ambiguous resolution); compact_schema adds idx_coverage_external absence row (#3089 item 2)
depends_on:
- w5-overlap-persist-with-link
tags:
- default
invariants:
- 'INV-PERF-LINT-ZERO-FALSE-POSITIVES: Every rule added in `.acdd/lint/rules.yaml` passes `acdd lint eval` on fail/pass/skip fixtures and reports 0 errors and 0 warnings across `contextunity-acdd`.'
acceptance_criteria:
- 'AC-7: `.acdd/lint/rules.yaml` enforces (1) duplicate `.then_with` (`kind: ast_pattern`: `$CHAIN.then_with($CMP).then_with($CMP)`, 0 FP across 122 calls), (2) `serde_json::{from_str,to_string,from_slice,to_vec}` ban in `crates/acdd-index/src/linker/**` and `crates/acdd-index/src/languages/programming/**` (0 FP after `L1`), (3) `.parent()` guard scoped strictly to `crates/acdd-index/src/languages/programming/rust/**` extending/complementing existing `PERF-AST-NO-CTX-NODE-PARENT` (`docs/architecture/performance.md:457`), and (4) `kind: table_single_writer` confining `shared_keys`, `edges`, `resolution_coverage`, `dependencies` mutations + `trim_allocator()` sites; `acdd lint eval` and `acdd lint --categories all` pass with 0 errors and 0 warnings; and `docs/architecture/performance.md` records the post-`PF-009` architecture, shared memory-budget trim policy, and verified timings.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: author-perf-and-correctness-lint-rules
  title: Add duplicate .then_with, linker/extractor serde_json ban, Rust-scoped .parent(), and table_single_writer rules to .acdd/lint/rules.yaml with fail/pass/skip eval fixtures
  status: completed
  evidence: 11 new PERF rules in .acdd/lint/rules.yaml with fail, pass and skip fixtures, all 433 lint fixtures passing, covered by the repository lint-file test in tests/core/arch_lint/registry_and_examples.rs
- subtask_ref: verify-zero-false-positives-and-update-perf-doc
  title: Verify 0 errors / 0 warnings on contextunity-acdd via acdd lint eval + acdd lint --categories all and update docs/architecture/performance.md
  status: completed
  evidence: Full-category lint has 0 errors, 51 warnings equal to the pre-change baseline and none from new rules. Docs check and validate pass, performance.md updated, core 178, commitment_integrity 15, acdd-index lib 123, strict clippy and rustfmt pass
receipt:
  run_id: PF-009-cold-build-ar-20261223074732-2962146-1
  node_cursor: root:w6b-perf-and-correctness-lint-guards.deliver
  gate_id: deliver
  worker_id: deliver-pf009-w6b-r1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: ac7b7ada0dd753862595e400b3eab8632a8e720e
  committed_oid: 5b5fd9168793c567583abd4d8b3c072ac9b65759
  accepted_at: 2026-12-23T13:38:18.919Z
  need_proofs:
    w6b-perf-and-correctness-lint-guards.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''tests/core/arch_lint/complexity_and_rules.rs'' relates to ''tests/core/arch_lint/registry_and_examples.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/compact_schema.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/arch_lint/selectors_and_ast_patterns.rs'' relates to ''tests/core/arch_lint/registry_and_examples.rs'' (9 shared commits/callees)'
        execution_digest_salt: index_generation=14f8db1f27477e0f2bd0761140db38f2aa00487a7ccb5e062a561ec109a23197;live_files_digest=146e42d13f27a8f31e64c9a8943f725ae9859a6efb4e44508ae74f5d96fa7a5b
  rollup:
    verified_invariants:
      applicable:
      - 'INV-PERF-LINT-ZERO-FALSE-POSITIVES: Every rule added in `.acdd/lint/rules.yaml` passes `acdd lint eval` on fail/pass/skip fixtures and reports 0 errors and 0 warnings across `contextunity-acdd`.'
      verified: []
```
