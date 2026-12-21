---
id: PF-007-worktree-delta-overlays-build-diet-and-throughput
title: Worktree delta overlays, cross-worktree conflict slice, node details diet, build throughput, and ExtractionCache retirement
spec: contract
status: completed
depends_on: []
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-index/src/ast/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/models/
- crates/acdd-index/src/semantic/types/
- crates/acdd-index/src/db/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/linker/
- crates/acdd-index/src/typed_facts/
- src/cli/
- src/format/
- src/mcp/
- src/state_bridge/
- tests/acdd/
- tests/commitment_integrity/
- tests/core/
- tests/incremental/
- tests/languages/
- tests/mcp/
- tests/query_context/
- docs/architecture/
- docs/reference/
- docs/adr/
- docs/milestones/PF-007-worktree-delta-overlays-build-diet-and-throughput.md
- ROADMAP.md
- CHANGELOG.md
invariants:
- 'INV-NODE-DETAILS-BOUNDED: Persisted `nodes.details` holds strictly a compact query/UI projection (compact signature/type display text, terminal-callee pre-filtered `decorated_registrations`, bounded multiline decorators, and precomputed lightweight flags); transient linker arrays (`call_sites`, `bindings`, `rebindings`, `assignment_events`) and verbose `TypeExpr` AST JSON stay in binary `local_facts` (with `load_call_site_facts` lint consumers migrated cleanly), and unexported `anonymous@` closures fold into their enclosing named callable.'
- 'INV-PERF-DETERMINISTIC-MERKLE-SEALING: Build throughput optimizations in `value_flow` and `persist_graph` preserve bit-for-bit deterministic `output_root` Merkle commitments and graph equivalence.'
- 'INV-LINT-CACHE-SUPERSET-SLICING: Generation-keyed `LintReportCache` serves narrower `--rule`, `TARGET`, and category-subset queries in memory from a cached full workspace report without overwriting or invalidating the superset cache slot, preserving exact pagination and allow-baseline semantics.'
- 'INV-SQLITE-SELF-DESCRIBING-DIAGNOSTICS: Persisted `resolution_coverage.reason_id` codes are backed by a canonical `coverage_reasons(reason_id, name)` lookup table populated from `UnresolvedReason::ALL`, and build timing reports explicitly distinguish wall-clock stage duration from summed worker-thread CPU time.'
- 'INV-SINGLE-WORKTREE-DELTA-MODEL: Each active Git worktree stores only its changed-file frontier and tombstones in `<primary>/.acdd/overlays/<worktree>.sqlite` anchored to `base_tree_oid`; no duplicate full `code-map.sqlite` copies per worktree and no separate global `ExtractionCache` disk mirror remain once cutover completes.'
- 'INV-CROSS-WORKTREE-SLICE-READONLY: Cross-worktree symbol/caller overlap and conflict slices read primary `code-map.sqlite` + active `.acdd/overlays/*.sqlite` strictly read-only without mutating any worktree.'
- 'INV-OVERLAY-TRANSITIVE-PARITY: Resolving queries and lint against `base ∪ overlay − tombstones` preserves transitive relink semantics (ADR 0009) and matches a cold build of the same worktree tree.'
- 'INV-SCORE-AXIS-TRUTHFULNESS: `PERF-*` and `TEST-*` rules never distort `boundary_doc_alignment`; weights sum strictly to `1.00` (`modularity_cohesion: 0.15`, `api_encapsulation: 0.15`, `duplication_dead_weight: 0.20`, `agent_integrity_error_hygiene: 0.20`, `test_signal_isolation: 0.10`, `boundary_doc_alignment: 0.10`, `performance: 0.10`); uncategorized custom rules go to an explicit non-doc catch-all.'
- 'INV-LINKED-FACTS-PARITY: Reusing linked-workspace `local_facts` produces identical graph nodes, edges, and commitments as cold extraction and fails closed to extraction when missing or stale.'
acceptance_criteria:
- 'AC-1: `nodes.details` evicts transient linker arrays (`call_sites`, `bindings`, `rebindings`, `assignment_events`) into binary `local_facts` with `load_call_site_facts` lint consumers migrated seamlessly, pre-filters `decorated_registrations` by exact terminal callee/attribute matching, replaces duplicated verbose `TypeExpr` AST JSON trees with compact display strings, bounds multiline decorator payloads (`@pytest.mark.parametrize`) while preserving decorator identities/markers, and folds unexported `anonymous@` closures and local config-object literal keys into enclosing named callables — measurably cutting `nodes.details` by >60% and reducing `persist_files_ms` / `seal_fts_ms` with zero lint or resolution regressions.'
- 'AC-2: Linker `value_flow`, `persist_graph`, delta integrity verification (missing `.verified.json` sidecar), and `typescript/metadata.rs` `compile_cached` lookups are profiled and optimized without semantic regressions, and `LintReportCache` caches the full 6-category workspace report per generation while serving `--rule`, `TARGET`, and category-subset slices in memory without single-slot overwrite/re-evaluation, verified with `--release` timing deltas and full determinism/commitment-integrity tests.'
- 'AC-3: `acdd delta` inside any linked worktree writes only the changed/deleted file frontier and tombstones into `<primary>/.acdd/overlays/<worktree>.sqlite` anchored to `base_tree_oid`, with stale overlays pruned automatically when worktrees are removed.'
- 'AC-4: A cross-worktree slice query (`acdd analyze --mode worktree_diff` / MCP) reports touched symbols, impacted callers, and overlapping edits across all active worktrees from `<primary>/.acdd/overlays/*.sqlite` (reusable by `UX-007` Architecture Map).'
- 'AC-5: Legacy per-worktree full `code-map.sqlite` duplication, the separate `~/.cache/contextunity-acdd/extractions` `ExtractionCache`, and duplicate in-memory overlay paths are retired cleanly with zero dead shims (`INV-NO-DEAD-CODE-SHIMS`), while cold/delta query and lint results match full-build parity tests.'
- 'AC-6: `classify_rule` maps `PERF-` -> `Performance`, `TEST-` -> `TestSignalIsolation`, `ARCH-`/`docs.` -> `BoundaryDocAlignment`, and unknown rules to an explicit non-doc catch-all; the 4 `ARCH-L2-HOTPATH-*` rules in `docs/architecture/indexing.md` move to `PERF-L2-HOTPATH-*`; CLI/MCP formatting, parity tests, and reference docs are updated.'
- 'AC-7: Cold builds reuse compatible pre-indexed linked-workspace `local_facts` when index identity and content hashes match, cutting linked re-extraction without losing commitment parity.'
- 'AC-8: `code-map.sqlite` persists a `coverage_reasons(reason_id, name)` lookup table populated from `UnresolvedReason::ALL` (surfaced in SQL schema hints for `acdd query sql`), and `acdd build --format json` reports explicit wall-clock extraction duration alongside summed worker-thread CPU time.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-21T16:13:20.394Z
  target_base: dev
  target_base_commit: d73b57aa641a7d5c17e20848a21ed5ce54c547e5
  task_receipts:
    cross-worktree-conflict-slice:
      run_id: PF-007-worktree-delt-20261221071446-3325841-1
      node_cursor: root:cross-worktree-conflict-slice.deliver
      gate_id: deliver
      worker_id: deliver-pf007-w6
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 81d5e44c635c12bb0d76cb1aea33a91be9dd52a1
      committed_oid: a8098608645cf6d829c7b169bb6fdfdf14adf86b
      accepted_at: 2026-12-21T13:26:34.261Z
      need_proofs:
        cross-worktree-conflict-slice.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (3 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/analyze/worktree_diff.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''tests/query_context/live_edit_pulse/snapshot_and_fast_path.rs'' relates to ''tests/mcp/tool_evolution/mcp_boundaries/sql_and_analyze/surface_and_state.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/format/traversal.rs'' relates to ''src/format/analyze.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/query_context/live_edit_pulse/arch_rules_and_signatures.rs'' relates to ''tests/mcp/tool_evolution/mcp_boundaries/sql_and_analyze/surface_and_state.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=bcc3d25e7ee109a4f02d4c5586090403007909f9c00f1a553097903bde860000;live_files_digest=78d9a3af91d3d0aa60681a8693f1c4811d4ef896b3d2af5e35d1e2ab43a4b19b
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CROSS-WORKTREE-SLICE-READONLY: Cross-worktree inspection is strictly read-only and confined to active Git worktrees.'
          verified: []
    linked-workspace-local-facts-reuse:
      run_id: PF-007-worktree-delt-20261221071446-3325841-1
      node_cursor: root:linked-workspace-local-facts-reuse.deliver
      gate_id: deliver
      worker_id: deliver-pf007-linked
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 32cb95c2455cca31f71e9232cdecd09168eeacd2
      committed_oid: 7e9c3bcd6c1b968a95f291dbefb0b8210b3c2042
      accepted_at: 2026-12-21T11:12:44.285Z
      need_proofs:
        linked-workspace-local-facts-reuse.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (16 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/reader/linked_facts.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta.rs'' relates to ''crates/acdd-index/src/pipeline/cold.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/hydration.rs'' relates to ''crates/acdd-index/src/pipeline/cold_extraction.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/cli/dispatch_code.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (9 shared commits/callees)'
            execution_digest_salt: index_generation=9d2c5b6c50804e314e88c2bd9965e2bd019a465b97dab4cf3eb05d93f53c0360;live_files_digest=e2455f87c480e4bb86a892ef468bfb49be27eca854cceb5f9562254a070527f3
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LINKED-FACTS-PARITY: Reusing linked-workspace `local_facts` produces identical graph nodes, edges, and commitments as cold extraction and fails closed to extraction when missing or stale.'
          verified: []
    node-details-decorator-diet:
      run_id: PF-007-worktree-delt-20261221071446-3325841-1
      node_cursor: root:node-details-decorator-diet.deliver
      gate_id: deliver
      worker_id: deliver-pf007-diet
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 28863844f9c7791ab67fbfb27bc1652d2a31666a
      committed_oid: 6956d2e6b3b47137316940d36da2e8bc590b37a5
      accepted_at: 2026-12-21T09:19:34.092Z
      need_proofs:
        node-details-decorator-diet.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/local_facts.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/mod.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax.rs'' relates to ''crates/acdd-index/src/db/lint/types/mod.rs'' (14 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/contracts.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/storage_batches/storage_persistence.rs'' relates to ''tests/core/storage_batches/catalog_semantics.rs'' (12 shared commits/callees)'
            execution_digest_salt: index_generation=c64b250e14cca758051b6e2aed5518a70d1ee9cf06b9c42da68f757e1ac668ca;live_files_digest=1be14c2ed6aa84bc19eefd4c1aeae45a9239a4d65e5580d7e9a8724b2546fe62
      rollup:
        verified_invariants:
          applicable:
          - 'INV-NODE-DETAILS-BOUNDED: `nodes.details` stores strictly a compact query/UI projection while `local_facts` serves linker and lint call-site/type-AST consumers with zero semantic regressions.'
          verified: []
    primary-worktree-overlay-store:
      run_id: PF-007-worktree-delt-20261221071446-3325841-1
      node_cursor: root:primary-worktree-overlay-store.deliver
      gate_id: deliver
      worker_id: deliver-pf007-overlay
      claim_revision: 1
      contract_revision: 1
      candidate_tree: d6106d5ed339f405b0c96c32f72ebaf0563a5c47
      committed_oid: 0c832cd56d5a67cc1e0a7cf77fc30729e5ff88ef
      accepted_at: 2026-12-21T12:52:20.002Z
      need_proofs:
        primary-worktree-overlay-store.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (22 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/facade/overlay.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/overlay.rs:76 — new public callable `as_str`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/overlay.rs:115 — new public callable `linked_worktree_primary`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/overlay.rs:154 — new public callable `overlay_path_for_worktree`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/overlay.rs:255 — new public callable `overlay_inventory_if_anchored_locked`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/overlay.rs:784 — new public callable `open_with_overlay`'
            - '[xray.cochange] untouched sibling ''tests/mcp/freshness/incremental_freshness.rs'' relates to ''tests/incremental/directory_slice.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/cli/mod.rs'' relates to ''src/state_bridge/services.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/coverage_diagnostics.rs'' relates to ''tests/incremental/directory_slice.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=2437801b211a4bb9948c416df604484dc361df007f15665cf338984a4a469a71;live_files_digest=50242e22ae19c5c6a20d739af5b094283e1d69b9238467f33edec4121fd89bd9
      rollup:
        verified_invariants:
          applicable:
          - 'INV-OVERLAY-TRANSITIVE-PARITY: Overlay extraction + transitive relink produces graph edges and symbols identical to a cold build of the worktree.'
          verified: []
    retire-extraction-cache-and-legacy-overlays:
      run_id: PF-007-worktree-delt-20261221071446-3325841-1
      node_cursor: root:retire-extraction-cache-and-legacy-overlays.deliver
      gate_id: deliver
      worker_id: deliver-pf007-w7
      claim_revision: 1
      contract_revision: 7
      candidate_tree: e48d5b59758a7a85a31d8181e1ffa23a23738c27
      committed_oid: 2aad5a0d9c185d80e38fc726fe6cccf72a46394f
      accepted_at: 2026-12-21T14:54:56.437Z
      need_proofs:
        retire-extraction-cache-and-legacy-overlays.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (21 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/typed_facts/string_table.rs'' relates to ''crates/acdd-index/src/typed_facts/binary.rs'' (18 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/scope.rs'' relates to ''tests/core/fact_persistence.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''docs/reference/mcp-tools.md'' relates to ''docs/reference/cli.md'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=cd54297a94b193a57cdbba3cb93fda949262fe14e22222fcea7230e3e29c0566;live_files_digest=3d5daaef0279aca326f349c88a3305055cf1e691c60b2d7749f46cb93bb87264
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SINGLE-WORKTREE-DELTA-MODEL: Zero ExtractionCache disk mirror or duplicate worktree full-DB code paths remain.'
          verified: []
    score-axis-perf-classification:
      run_id: PF-007-worktree-delt-20261221071446-3325841-1
      node_cursor: root:score-axis-perf-classification.deliver
      gate_id: deliver
      worker_id: deliver-pf007-score
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 720a08cf7cf874621f79a619a1c2c05d1c88cc9f
      committed_oid: ef687e64268140c4f690a8280944d82b980e3ef5
      accepted_at: 2026-12-21T08:16:22.341Z
      need_proofs:
        score-axis-perf-classification.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''src/cli/args.rs'' relates to ''docs/reference/cli.md'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''docs/reference/configuration.md'' relates to ''docs/reference/mcp-tools.md'' (7 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/swarm/when_and_sessions.rs'' relates to ''tests/acdd/score_contract.rs'' (7 shared commits/callees)'
            execution_digest_salt: index_generation=d52514856eea1722d0db5924de995dcb186bc9e411cc938bc01b02aa7b634a4d;live_files_digest=50857da357375c846353e4cd278ba5c869c73b6e541861b51f678de2b68fffdc
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SCORE-AXIS-TRUTHFULNESS: `PERF-*` and `TEST-*` rules never distort `boundary_doc_alignment`; weights sum strictly to `1.00` (`modularity_cohesion: 0.15`, `api_encapsulation: 0.15`, `duplication_dead_weight: 0.20`, `agent_integrity_error_hygiene: 0.20`, `test_signal_isolation: 0.10`, `boundary_doc_alignment: 0.10`, `performance: 0.10`); uncategorized custom rules go to an explicit non-doc catch-all.'
          verified: []
    sqlite-coverage-reasons-and-timing-clarity:
      run_id: PF-007-worktree-delt-20261221071446-3325841-1
      node_cursor: root:sqlite-coverage-reasons-and-timing-clarity.deliver
      gate_id: deliver
      worker_id: deliver-pf007-reasons
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 2173089b96725c55a4f984e950a9ccf00de939f2
      committed_oid: 8ecbb2e0c2d4df55b9c7e6b96d33e0c66c618f37
      accepted_at: 2026-12-21T10:32:22.733Z
      need_proofs:
        sqlite-coverage-reasons-and-timing-clarity.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/platform/sys.rs:211 — new public callable `process_cpu_time_ms`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/reader/search.rs'' relates to ''crates/acdd-index/src/db/reader/diagnostics.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta.rs'' relates to ''crates/acdd-index/src/pipeline/cold.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/coverage_diagnostics.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=4a2b748a00e5dc3a160f14291600ea8896021107e79ffd5707c318e0365f2e7b;live_files_digest=160fad30aa22147f39aa5b851d62e26331de02000e8441949ea4cdecf7f6e435
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SQLITE-SELF-DESCRIBING-DIAGNOSTICS: `coverage_reasons` stays 1:1 with `UnresolvedReason::ALL`, and build JSON distinguishes wall-clock extraction duration from summed worker-thread CPU time.'
          verified: []
    value-flow-and-persist-hotpath:
      run_id: PF-007-worktree-delt-20261221071446-3325841-1
      node_cursor: root:value-flow-and-persist-hotpath.deliver
      gate_id: deliver
      worker_id: deliver-pf007-hotpath
      claim_revision: 1
      contract_revision: 1
      candidate_tree: ec847bc3323cb37615fd0992895b8b5819ed24f0
      committed_oid: 529568253871ff089de89c974b6ba90fbc8f600d
      accepted_at: 2026-12-21T10:08:43.164Z
      need_proofs:
        value-flow-and-persist-hotpath.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (16 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/resolution/value_flow_phase/inferred.rs'' relates to ''crates/acdd-index/src/linker/resolution/value_flow_phase/dispatch.rs'' (18 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/value_flow/evaluate.rs'' relates to ''crates/acdd-index/src/linker/value_flow/initialize.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/arch_lint/selectors_and_ast_patterns.rs'' relates to ''tests/core/arch_lint/complexity_and_rules.rs'' (13 shared commits/callees)'
            execution_digest_salt: index_generation=6b87ac957ce6cc963c0b74a33e31d48cd136b5d936a4c9a20b927721f2fc188d;live_files_digest=fb7249097e017400aed4446c4974d60254848573a9a5f3493499b5124b885180
      rollup:
        verified_invariants:
          applicable:
          - 'INV-PERF-DETERMINISTIC-MERKLE-SEALING: Optimized linking and persistence produce identical graph edges, coverage rows, and Merkle `output_root`.'
          - 'INV-LINT-CACHE-SUPERSET-SLICING: Narrower `--rule`, `TARGET`, and category-subset lint queries filter an existing cached full workspace report in memory without overwriting the superset cache slot.'
          verified: []
  rollup:
    verified_invariants:
      applicable:
      - 'INV-NODE-DETAILS-BOUNDED: `nodes.details` stores strictly a compact query/UI projection while `local_facts` serves linker and lint call-site/type-AST consumers with zero semantic regressions.'
      - 'INV-PERF-DETERMINISTIC-MERKLE-SEALING: Optimized linking and persistence produce identical graph edges, coverage rows, and Merkle `output_root`.'
      - 'INV-LINT-CACHE-SUPERSET-SLICING: Narrower `--rule`, `TARGET`, and category-subset lint queries filter an existing cached full workspace report in memory without overwriting the superset cache slot.'
      - 'INV-SQLITE-SELF-DESCRIBING-DIAGNOSTICS: `coverage_reasons` stays 1:1 with `UnresolvedReason::ALL`, and build JSON distinguishes wall-clock extraction duration from summed worker-thread CPU time.'
      - 'INV-OVERLAY-TRANSITIVE-PARITY: Overlay extraction + transitive relink produces graph edges and symbols identical to a cold build of the worktree.'
      - 'INV-CROSS-WORKTREE-SLICE-READONLY: Cross-worktree inspection is strictly read-only and confined to active Git worktrees.'
      - 'INV-SINGLE-WORKTREE-DELTA-MODEL: Zero ExtractionCache disk mirror or duplicate worktree full-DB code paths remain.'
      - 'INV-SCORE-AXIS-TRUTHFULNESS: `PERF-*` and `TEST-*` rules never distort `boundary_doc_alignment`; weights sum strictly to `1.00` (`modularity_cohesion: 0.15`, `api_encapsulation: 0.15`, `duplication_dead_weight: 0.20`, `agent_integrity_error_hygiene: 0.20`, `test_signal_isolation: 0.10`, `boundary_doc_alignment: 0.10`, `performance: 0.10`); uncategorized custom rules go to an explicit non-doc catch-all.'
      - 'INV-LINKED-FACTS-PARITY: Reusing linked-workspace `local_facts` produces identical graph nodes, edges, and commitments as cold extraction and fails closed to extraction when missing or stale.'
      verified: []
    decisions:
    - 'PF-007 Architectural Blueprint Decision: (1) Single-owner worktree overlay model anchored on acdd_core::git::{primary_worktree_root,list_owned_worktrees_info} with <primary>/.acdd/overlays/<worktree>.sqlite composed transparently inside CodeMapReader/CodeMapStore (zero pass-through in WorkspaceServices); (2) Directory/LOC ceilings enforced: db/ (15/15), db/writer/ (15/15), pipeline/ (16/15), linker/ (15/15), score.rs (954/1000) — new overlay modules live inside existing subdirectories (e.g. db/writer/delta/, pipeline/delta/) and score.rs splits cleanly if needed; (3) Decorator diet bounded at canonical extraction seam (ast::declarations::with_signature) preserving callee/marker identity; (4) Reuse existing db::writer::lint_reports::load_or_store for 6-category score caching; (5) Wave 1 concurrency (node-details-decorator-diet, score-axis-perf-classification, linked-workspace-local-facts-reuse) kept file-disjoint; (6) Scope notes flagged for builder extend-scope where needed: score-axis-perf-classification needs tests/query_context/diagnostics_and_source/analyze_modes.rs, cross-worktree-conflict-slice needs src/format/analyze.rs, value-flow-and-persist-hotpath needs db/analyze/mod.rs + db/lint/mod.rs for score budget/cache wiring, primary-worktree-overlay-store needs acdd-core/src/git/ only if a new helper is needed beyond existing primary_worktree_root/list_owned_worktrees_info.'
    - 'PF-007 R2 Architectural Blueprint Decision (8 tasks, synced to 5c2e96b3): (1) Wave 1 is now strictly disjoint across 2 parallel tasks: node-details-decorator-diet (AC-1: evict call_sites/bindings/rebindings/assignment_events + verbose TypeExpr AST JSON from nodes.details into local_facts, migrate all 4 load_call_site_facts callers across arch/edges.rs, design_depth/universal.rs, hygiene/error_handling.rs while keeping db/lint/types.rs <= 1000 LOC [959 LOC], pre-filter decorated_registrations by exact terminal callee, bound multiline decorators, fold anonymous@ closures) and score-axis-perf-classification (AC-6: 7th Performance axis 0.10, score.rs <= 1000 LOC [954 LOC], PERF-L2-HOTPATH-* re-prefix); (2) Wave 2 value-flow-and-persist-hotpath (AC-2) upgrades LintReportCache (db/lint/mod.rs) from single-slot to superset full-workspace caching with in-memory --rule/TARGET/category-subset slicing (INV-LINT-CACHE-SUPERSET-SLICING) reusing db::writer::lint_reports::load_or_store, plus value_flow/persist_graph/compile_cached/.verified.json optimizations; (3) Wave 3 sqlite-coverage-reasons-and-timing-clarity (AC-8, new 8th task) adds coverage_reasons(reason_id, name) populated from acdd_core::contracts::facts::UnresolvedReason::ALL in db/schema.rs + db/writer/dictionary.rs, surfaces it in SQL schema hints/diagnostics, and separates wall-clock vs summed worker-thread CPU extraction timing in pipeline/cold.rs; (4) Waves 4-7 serialize linked-workspace-local-facts-reuse (AC-7) -> primary-worktree-overlay-store (AC-3) -> cross-worktree-conflict-slice (AC-4) -> retire-extraction-cache-and-legacy-overlays (AC-5) with zero Wave 1 overlap and strict 15-entry dir / 1000-LOC ceilings.'
    - 'PF-007 R3 Architectural Blueprint Decision (remediating all 7 review findings F1-F7 from #2656): (F1) Reassign nodes.details projection canonical owner in node-details-decorator-diet to crates/acdd-index/src/models/navigation.rs (NavigationDetails/include_navigation_detail, INV-PERF-ZERO-NODE-CLONES-ON-INGEST) + models/types.rs::compact_details, keeping db/writer/ingest.rs as consumer; add crates/acdd-index/src/models/ and semantic/types/ to scope. (F2) Add db/symbols/search/query.rs::try_type_filter_search (json_each $.param_types .text) and db/lint/hygiene/error_handling.rs::load_error_rows as explicit param_types consumers with parity edge case and db/symbols/search/ in scope. (F3) Assign host-side linked-worktree code-map lifecycle (src/state_bridge/worktree_db.rs, src/state_bridge/services.rs::WorkspaceServices, src/state_bridge/lint_domain/check.rs::ensure_fresh_worktree_index, src/mcp/server/worktree.rs) to primary-worktree-overlay-store (routing linked worktrees to base+overlay via CodeMapReader/CodeMapStore) and retire-extraction-cache-and-legacy-overlays (deleting wt_candidate per-worktree DB fallback and full-rebuild path), and correct c2_boundary_impact accordingly. (F4) Add src/format/analyze.rs to cross-worktree-conflict-slice scope. (F5) Add crates/acdd-index/src/db/cache.rs, db/facade/codemap.rs (lint_cache), and db/analyze/mod.rs to value-flow-and-persist-hotpath scope. (F6) Repoint INV-PERF-CACHE-KEY-BINDING in docs/architecture/performance.md to surviving key owners (DependencyRegistry, local_facts reuse identity, and overlay ruleset/base_tree_oid binding) and add docs/architecture/indexing.md (line 39 ExtractionCache reference) to retire-extraction-cache-and-legacy-overlays scope. (F7) Add tests/query_context/diagnostics_and_source/analyze_modes.rs and docs/reference/mcp-markdown-contracts.md to score-axis-perf-classification scope (still strictly disjoint from Wave 1 peer).'
    - |-
      PF-007 Supervisor Ruling (Round 3 — task:node-details-decorator-diet, resolving #2665/#2666/#2667; approved_max_net_loc: 600):

      1. [MUST FIX] arch_lint 44/45 regression (SEL-11/SEL-12 details_keys):
         - Preserve AC-1 omission of bindings/rebindings/assignment_events/call_sites from persisted nodes.details (do NOT re-persist them in nodes.details).
         - Capture evicted non-empty semantic key presence (matching persisted_detail_keys blank-value semantics) in LocalFactsBundle during the single local_facts decode pass, and union those keys into IndexedNode.details.details_keys during hydration.
         - Verify `cargo test --test core arch_lint` passes 45/45 (including SEL-11 and SEL-12).

      2. [MUST FIX] AC-1 anonymous@ closure & local config-literal key folding (approved_max_net_loc: 600):
         - Implement the minimal clean seam in `crates/acdd-index/src/ast/visitor/declaration.rs` (already admitted scope) via `enter_declaration_node` + `ScopeFrame::fold_into`:
           (a) Fold unexported `anonymous@` closures nested inside an enclosing named callable into that callable frame (suppressing separate Node/contains rows while keeping top-level/exported/default-exported anonymous functions).
           (b) Fold local non-exported config/object-literal property keys nested inside a callable into the enclosing callable (keeping exported/module-level config objects and type keys).
         - Add focused matrix rows in `tests/core/compact_schema.rs` covering both pairs (nested vs exported anonymous function; local vs exported config/type keys) and reference/fact attribution.
         - Budget override: `approved_max_net_loc: 600` (up from 450; current ~300 prod LOC) to support clean formatting, types/ split, and folding without statement packing.

      3. [MUST FIX] Split local_facts out of db/lint/types.rs + cargo fmt --check:
         - CRITICAL DIR CEILING: `crates/acdd-index/src/db/lint/` is ALREADY at 15/15 entries. Do NOT add a new top-level `.rs` file directly under `db/lint/`.
         - Convert `crates/acdd-index/src/db/lint/types.rs` into a directory module `crates/acdd-index/src/db/lint/types/` (`mod.rs` + `local_facts.rs`), keeping `db/lint/` at 15/15 entries and `types/mod.rs` well under 1000 formatted LOC.
         - Move `CallSiteFacts`, `NodeTypeFacts`, `LocalFactsBundle`, `decode_param_types`, and `load_local_facts_bundle` (`pub(super)`) into `db/lint/types/local_facts.rs`.
         - Run `cargo fmt --all` and confirm `cargo fmt --all -- --check` exits 0 with zero statement packing.

      4. [MUST FIX] Shared local_facts cache reuse, strict decode, and zero-clone borrow:
         - Synchronize `LintIndexData::local_facts` with genuine init-once (`OnceLock<Result<LocalFactsBundle, String>>` or equivalent) so parallel lint lanes decode `local_facts` strictly once per run and propagate decode errors cleanly.
         - Propagate malformed TypeAnnotation decode errors inside `local_facts` instead of swallowing via `.ok()` (keep legacy fallback only when a file has no `local_facts` row).
         - Wire `collect_error_handling_violations` (`db/lint/hygiene/error_handling.rs`) to consume `cx.index.local_facts(conn)?` (updating `db/lint/registry.rs:247`). Call `acdd extend-scope` for `crates/acdd-index/src/db/lint/types/` and `crates/acdd-index/src/db/lint/registry.rs` first; if `TASK_SCOPE_CONFLICT` fires against pending Wave 4+ tasks, escalate immediately to coordinator rather than bypassing the cache or packing `types.rs`.
         - In `db/lint/arch/edges.rs`, borrow `&'a HashMap<i64, CallSiteFacts>` (or `&'a LocalFactsBundle`) in `InLoopIndex<'a>` instead of `.call_sites.clone()`.

      5. [EXPLICIT CALLS ON REMAINING #2666/#2667 ITEMS]:
         - `impl_trait` in `models/navigation.rs`: APPROVED EXCEPTION for PF-007 Wave 1 — retain `impl_trait` intact in persisted `nodes.details` (0.14% of details; >60% reduction already proven; `db/traversal/duplicates/provenance.rs` is out-of-scope / `TASK_SCOPE_CONFLICT` with downstream `db/` tasks). Document explicitly in `docs/architecture/performance.md`.
         - `compact_decorator` (`models/navigation.rs`): MUST FIX — separate complete callee head (up to and including `'('`) from bounded argument payload so a long callee head never truncates before `'('` or drops callee identity; cap only the argument payload on UTF-8 char boundaries. Add a focused long-head + multibyte payload test row.
         - Python `decorated_registration.rs` (#2667): MUST FIX — normalize attribute whitespace (`@cli . command`) during confirmation and avoid emitting imported-rule candidates for unrelated bare decorators when the binding is not an imported alias; add a focused registration seam test covering unrelated bare decorator, direct alias, and attribute whitespace.
         - `docs/architecture/performance.md` (#2666): MUST FIX — update line 107 to list exact compacted keys (`param_types`, `return_type`, `receiver_type`, `field_type`, `alias_target`), state `impl_trait` is intentionally retained for duplicate provenance, and reference `LintIndexData::local_facts` (`db/lint/types/local_facts.rs`) instead of removed `load_call_site_facts`/`load_node_type_facts`.
    - |-
      PF-007 Supervisor Ruling (Round 4 — task:node-details-decorator-diet, resolving #2672/#2673; approved_max_net_loc: 600):

      1. [REVERT + APPROVED DEFERRAL] AST-level folding in `crates/acdd-index/src/ast/visitor/declaration.rs`:
         - REVERT `crates/acdd-index/src/ast/visitor/declaration.rs` completely (zero diff vs baseline).
         - APPROVED CONTRACT DEFERRAL: Defer AST-level `anonymous@` closure and local config-literal key folding out of `PF-007` Wave 1 (`task:node-details-decorator-diet`) to a dedicated language-semantics follow-up (e.g., `LS-013`). The Round 3 `enter_declaration_node` fold predicate destroys load-bearing callback parameter scopes, returned-object members, and Vue/Pinia/Nuxt setup-store canonical targets, regressing 13 tests across `tests/languages` and `tests/framework_manifests`.
         - Core AC-1 (>60% `nodes.details` footprint reduction via evicting `call_sites`, `bindings`/`rebindings`/`assignment_events`, and verbose `TypeExpr` AST JSON into `local_facts`, plus bounded decorators) is already proven with zero regressions.
         - Consequence: Do NOT add anonymous/config-folding matrix rows to `tests/core/compact_schema.rs`; remove any unverified folding claims from `docs/architecture/performance.md` (if present) and subtask summary. Reviewers MUST NOT reject Round 4 for deferred AST-level folding.

      2. [MUST FIX] Migrate 2 stale persisted-reader tests to `INV-NODE-DETAILS-BOUNDED`:
         - `tests/core/storage_batches/catalog_semantics.rs:338` (`tests/core` 166/167 -> 167/167): assert `bindings` is absent from persisted `nodes.details` and decode `local_facts` for the canonical `bindings` assertion.
         - `tests/languages/profiles/type_reference_facts.rs:130` (`type_reference_matrix`): assert compact `{text}` projection (and absence of `*.expr`) in persisted `nodes.details`, and decode `local_facts` for the `TypeExpr` assertions. Do NOT re-persist evicted keys.
         - Scope note: `tests/core/` is already in task scope. `tests/languages/` is currently NOT in `PF-007` spec `owners:`; coordinator MUST add `tests/languages/` to `owners:` in `docs/milestones/PF-007-worktree-delta-overlays-build-diet-and-throughput.md` (synced to the task worktree) and builder runs `acdd extend-scope task:node-details-decorator-diet --path tests/languages/profiles/type_reference_facts.rs --reason "Migrate type_reference_matrix to read evicted TypeExpr AST from local_facts"`.

      3. [MUST FIX] Python `crates/acdd-index/src/languages/programming/python/decorated_registration.rs` (carryover from #2670 item 5):
         - Confirm qualified imported decorators using normalized receiver/terminal from `ParsedCallee` (not raw `callee_text.strip_suffix(".{constructor}")`) so whitespace around `.` (`@cli . command`) passes confirmation.
         - Gate imported-rule bare identifier candidates on canonical Python import/alias binding evidence before candidate publication so unrelated module-bound bare decorators (e.g., `@property` or local `@my_dec`) emit zero candidates while direct imported aliases remain valid.
         - Add focused seam tests covering: (a) unrelated module-bound bare decorator, (b) direct imported alias, and (c) attribute whitespace (`@cli . command`) — in unit tests inside `decorated_registration.rs` or in the existing Python registration seam test once `tests/languages/` is admitted.

      4. [APPROVED COLD-BUILD INVARIANT + TINY STRICTNESS FIX] `crates/acdd-index/src/db/lint/types/local_facts.rs` (#2672 item 3):
         - APPROVED COLD-BUILD INVARIANT (NO legacy `nodes.details` SQL fallback): `local_facts` is the sole canonical owner of evicted call-site and full `TypeExpr` facts; every indexed file in a built DB has a `local_facts` row. Do NOT add a legacy `nodes.details` SQL fallback scan in `load_local_facts_bundle` (avoids re-introducing `$.call_sites` SQL and dead shims).
         - MUST FIX (4-line strictness fix): In `decode_param_types_strict`, reject a present non-object `param_types` value (other than `Value::Null`) with an explicit error instead of silently returning `Ok(Vec::new())`.

      5. [BUDGET & VERIFICATION GATES]:
         - `approved_max_net_loc: 600` reaffirmed on `task:node-details-decorator-diet` (currently 445/600; reverting `declaration.rs` brings it to ~411/600, leaving ample headroom).
         - Required Round 4 green verification before submit: `cargo fmt --all -- --check`, `cargo check -p acdd-index --no-default-features`, `cargo test --test core` (167/167, including `arch_lint` 45/45 and `compact_schema`), `cargo test --test languages` (292/292, noting any pre-existing environmental symlink case if applicable), `cargo test --test framework_manifests`, `cargo test --test query_context symbol_context`, plus `acdd lint --changed --categories all` = 0 and zero clones/dead_tails.
    - '{"approved_max_net_loc":500,"reason":"Approved 479 net LOC for LinkedLocalFactsIndex: confined read-only SQLite hydration, WAL/symlink/budget guards, qualname/ID/flow/semantic rebasing, and 4-case bit-for-bit parity + fail-closed test matrix (acdd verify and lint/dups/dead_tails all green)."}'
    - 'BUDGET ESCALATION (primary-worktree-overlay-store.build): acdd verify passed (exit_code=0, lint.lint 0 errors across 139 rules / 6 categories, duplicates=0, dead_tails=0, commitment_integrity 13/13, linked_worktree_overlay_parity_tombstones_anchor_and_pruning PASS, acdd-index --no-default-features PASS), both subtasks closed. Measured net_loc=994 vs max_net_loc=480 (remaining -514). Breakdown: crates/acdd-index/src/db/facade/overlay.rs (~670 LOC incl. ~200-line SQLite base union overlay minus tombstones composition SQL across all 19 schema tables), crates/acdd-index/src/pipeline/delta.rs (~+145 LOC linked-worktree routing reusing scan_and_classify_delta), src/state_bridge/{worktree_db.rs,services.rs,lint_domain/check.rs} (~+140 LOC host routing reusing linked_worktree_overlay_paths and scan_or_reuse_inventory), docs (~+10 LOC), plus 2-line pub(crate) visibility tweaks in db/writer/*. Requesting coordinator approval for approved_max_net_loc >= 1020 on node_id=task:primary-worktree-overlay-store before submit.'
    - '{"approved_max_net_loc":1020,"reason":"Approved 994 net LOC for primary-worktree-overlay-store (AC-3 centerpiece): overlay SQLite schema + writer + anchor/pruning, in-memory base+overlay-tombstones composer across all tables and FTS5, delta + state_bridge host routing, ADR 0009 + indexing docs, and full parity/tombstone/stale-anchor/pruning tests. Verified 0 lint errors, 0 duplicates, 0 dead tails, 13/13 commitment_integrity."}'
    - 'BUDGET ESCALATION R2 (primary-worktree-overlay-store.build): Round 2 rework addressing #2710 and #2711 passed acdd verify (exit_code=0, lint.lint 0 errors across 139 rules / 6 categories, commitment_integrity 13/13, strengthened linked_worktree_overlay_parity_tombstones_anchor_and_pruning PASS, acdd-index --no-default-features PASS). Measured net_loc=1130 vs approved=1020 (remaining -110). Delta (+136 LOC) is the generation-fenced composed read cache (.composed.sqlite) with canonical append_node_search_text FTS keyed by node_hash, overlay_inventory_if_anchored freshness check, confinement from canonical primary_root, before_publish guard, equal-to-primary overlay clearing, and workflow-lint overlay session routing. Requesting approved_max_net_loc >= 1160 on node_id=task:primary-worktree-overlay-store before resubmit.'
    - '{"approved_max_net_loc":1160,"reason":"Approved 1130 net LOC for primary-worktree-overlay-store R2: addresses all #2710 and #2711 findings (node_hash + append_node_search_text incremental FTS5, O(1) generation-fenced composed cache, overlay_inventory_if_anchored freshness baseline, repeated-delta add+delete, confinement/generation_lock pruning, state_bridge host routing, and full parity/FTS/anchor/pruning tests). All checks green."}'
    - '{"approved_max_net_loc":1250,"reason":"Supervisor R3 architectural ruling resolving #2714 (Codex) and #2715 (Claude Opus) after R2 escalation on task:primary-worktree-overlay-store.","rulings":{"1_canonical_composition":"Replace hand-written SQL in patch_overlay_into_base and rebuild_overlay_node_fts with canonical writer::delta reuse (INV-SINGLE-OWNER, INV-OVERLAY-TRANSITIVE-PARITY). Persist two separate frontier tables in the overlay: overlay_tombstones (replace_files / deleted file-owned paths) and overlay_affected_owners (affected graph-owner paths), and pass materialize_edges: false in persist_worktree_overlay. In build_composed_cache on the copied base DB: (a) create changed_edge_keys (seeded from base edge_occurrences for affected + ov.edge_occurrences), replaced_nodes (for replace_files), candidate_orphan_evidence, and entrypoints::prepare_candidates; (b) run canonical writer::delta::purge_affected_delta_rows(affected, replace_files, dirty_fts); (c) decode ov.local_facts + ov.source_inventory for replace_files and run canonical persist_delta_files (restoring files, nodes, local_facts, doc_sections, statement_skeletons, errors, shared_keys/shared_owners with composed node_ids, and canonical node_search/doc_search FTS); (d) copy ONLY the 5 dictionary-keyed graph-owned tables (edge_occurrences, dependencies, resolution_coverage, coverage_owner_language, coverage_language_counts) from ov for affected owners; (e) run canonical writer::delta::reaggregate_delta_edges (re-aggregating edges over merged edge_occurrences, dangling-endpoint checks, orphan evidence cleanup, entrypoints::project, commitment_owners); (f) write metadata and run canonical commitments::seal_owners_with_dirty_fts + verify_delta_seal. Keep overlay.rs well under 1000 prod LOC.","2_concurrency_and_fencing":"(a) Fence open_composed_readonly under cache::shared_lock(primary_db) before reading base output_root, overlay_meta, or building the composed cache (LockedCodeMapSession passes its already-held lock; CodeMapReader::open_with_overlay acquires shared_lock during open/build). Bind cache keys strictly to snapshots read while locked. (b) On cache miss, acquire a per-overlay exclusive lock file (e.g. <overlay>.composed.lock) and double-check composed_cache_matches before copying. (c) Use a process+thread-unique temp filename (PID + AtomicU64 counter) in the same confined directory for both overlay publish and composed cache build, cleaning up on error before atomic rename. (d) Invoke before_publish immediately before remove_overlay_bundle on the equal-to-primary clear path too. (e) Fence public prune_stale_overlays with primary generation_lock (inner prune_stale_overlays_locked for callers already holding generation_lock).","3_reversion_hints_and_manifest_drift":"In pipeline/delta.rs::delta_linked_worktree_overlay, treat caller-supplied modified paths strictly as scan/validation hints (watched set + confinement check), NEVER as unconditionally persisted entries. Derive persisted all_modified strictly from the real diff between primary base inventory (prev_map) and live scan inventory (digest, language, is_doc, role, added, deleted) so host reversion hints clear the overlay cleanly when equal to primary. Also check effective manifest_digest and adapter/policy drift against primary/overlay so manifest changes refresh or fail closed consistently.","4_mcp_admission_and_missing_primary":"Extend Wave 5 scope via `acdd extend-scope task:primary-worktree-overlay-store --path src/mcp/server/admission.rs` (src/mcp/ is already an admitted spec owner) rather than deferring to Wave 7. Route linked-worktree MCP admission (Server::admit / open_or_resume_reader / check_rebuild_needed) and all state_bridge/WorkspaceServices ingresses through ONE overlay-aware freshness & open owner with a single uniform policy: when a linked worktree has no local code-map.sqlite and primary DB is missing, fail closed with PRIMARY_INDEX_MISSING everywhere (never silently create a per-worktree local code-map.sqlite); when primary exists and overlay is absent, refresh if linked contents diverge before opening; key MCP cache identity on (primary_db identity, overlay identity) and assert zero local code-map.sqlite creation.","5_stale_overlay_pruning_entrypoint":"Also call prune_stale_overlays_locked from the primary build (pipeline/cold.rs) and primary delta (pipeline/delta.rs) publication paths while holding the primary generation_lock, removing both <worktree>.sqlite and <worktree>.sqlite.composed.sqlite (and any lockfile).","6_verification_matrix":"Strengthen the existing tests/incremental/directory_slice.rs::linked_worktree_overlay_parity_tombstones_anchor_and_pruning test (no new bloat test) with: (a) provider signature change (e.g. def greet(name=None, *, extra=1):) placing unchanged pkg/consumer.py in affected-only and asserting files/nodes/edges/FTS parity against cold build; (b) shared edge key across affected + unaffected owners asserting raw occurrence_count, entrypoints, and domain_commitments/output_root parity; (c) doc_search FTS parity including edit + delete; (d) host-generated reversion hint clearing the overlay; (e) composed cache hit reuse + public host/MCP linked-worktree query asserting zero local code-map.sqlite creation; (f) automatic stale-overlay + composed-cache pruning driven via primary build/delta (not direct prune_stale_overlays call).","7_budget":"approved_max_net_loc raised to 1250 on task:primary-worktree-overlay-store (replacing ~155 LOC of hand-written SQL in overlay.rs offsets the admission.rs + locking + primary-prune additions)."}}'
    - 'BUDGET ESCALATION R3 (primary-worktree-overlay-store.build): All 6 items in supervisor ruling #2717 implemented and verified green (acdd verify claim rev 4 passed=true, exit_code=0, lint.lint 0 errors across 139 rules / 6 categories, duplicates=0, dead_tails=0, commitment_integrity 13/13, strengthened parity test PASS including bit-exact domain_commitments SHA-256 parity on non-mtime domains, doc_search edit/delete, MCP admission.rs routing, primary build/delta pruning, and concurrency locks). Measured net_loc=1329 vs approved=1250 (remaining -79, delta from rustfmt wrapping + admission.rs overlay routing + writer::delta canonical composition + locking/unique-temp + primary build/delta pruning). Requesting approved_max_net_loc >= 1350 on node_id=task:primary-worktree-overlay-store before resubmit.'
    - '{"approved_max_net_loc":1360,"reason":"Approved 1329 net LOC for primary-worktree-overlay-store R3 per supervisor ruling #2717: canonical writer::delta composition, full lock/fencing, reversion hint + OVERLAY_POLICY_DRIFT, MCP admission.rs uniform PRIMARY_INDEX_MISSING routing, primary build/delta stale-overlay pruning, and bit-exact domain_commitments SHA-256 parity test. All checks green."}'
    - 'BUDGET ESCALATION R4 (primary-worktree-overlay-store.build): Round 4 fixes addressing #2721 and #2722 passed acdd verify (claim rev 6, passed=true, exit_code=0, lint.lint 0 errors across 139 rules / 6 categories, cargo check --no-default-features PASS on both acdd-index and contextunity-acdd, tests/mcp sibling_worktrees PASS, tests/acdd lint_gate_task_scoping_enforced_badge_and_freshness_drift PASS, linked_worktree_overlay_parity_tombstones_anchor_and_pruning PASS, commitment_integrity 13/13 PASS). Measured net_loc=1426 vs approved=1360 (remaining -66, from shared worktree_db::try_refresh_linked_overlay below lint feature gate + TempFileGuard + locked overlay_inventory_if_anchored + active_db MCP admission tracking + explicit --db rebasing in mcp/server/worktree.rs + try_admit_linked_overlay/strip_override_rel). Note: tests/mcp/cache_isolation.rs is outside admitted scope (not touched). Requesting approved_max_net_loc >= 1450 on node_id=task:primary-worktree-overlay-store before resubmit.'
    - '{"approved_max_net_loc":1460,"reason":"Approved 1426 net LOC for primary-worktree-overlay-store R4: host --no-default-features, MCP admission explicit --db + active_db tracking, non-git child dir no-index, WorkspaceServices fail-closed, double-lock removal, TempFileGuard, fenced baseline, and adapter drift check all green."}'
    - 'BUDGET ESCALATION R5 (primary-worktree-overlay-store.build): Round 5 fixes addressing #2727 and #2728 passed acdd verify (claim rev 8, passed=true, exit_code=0, lint.lint 0 errors across 139 rules / 6 categories, cargo check --no-default-features PASS on both acdd-index and contextunity-acdd, linked_worktree_overlay_parity_tombstones_anchor_and_pruning PASS, cache_isolation 10/10 PASS, sibling_worktrees PASS, commitment_integrity 13/13 PASS). Measured net_loc=1481 vs approved=1460 (remaining -21, from shared DeltaTempTables/prepare_delta_tables + build_node_path_cache, before_publish guard parameter on try_refresh_linked_overlay, and Server::linked_overlay_primary_unchanged). Requesting approved_max_net_loc >= 1500 on node_id=task:primary-worktree-overlay-store before resubmit.'
    - '{"approved_max_net_loc":1500,"reason":"Approved 1481 net LOC for primary-worktree-overlay-store R5 (#2727/#2728): before_publish binary-drift guard in admission.rs, 2 shared writer::delta helpers extracted, MCP dual-DB identity check, strengthened parity test (mixed-owner edge + entrypoints + lockfile prune). All suites green."}'
    - 'BUDGET ESCALATION R6 (primary-worktree-overlay-store.build): Round 6 fixes addressing #2733 passed acdd verify (claim rev 10, passed=true, exit_code=0, lint.lint 0 errors across 139 rules / 6 categories, duplicates=0, dead_tails=0, linked_worktree_overlay_parity_tombstones_anchor_and_pruning PASS, cache_isolation 10/10 PASS). Measured net_loc=1523 vs approved=1500 (remaining -23, from dual-DB (primary_db, overlay) identity binding in admission.rs under primary shared_lock + overlay_inventory_if_anchored_locked keeping primary lock held across policy and inventory checks + deleted unused overlay_inventory_if_anchored wrapper). Requesting approved_max_net_loc >= 1540 on node_id=task:primary-worktree-overlay-store before resubmit.'
    - '{"approved_max_net_loc":1540,"reason":"Approved 1523 net LOC for primary-worktree-overlay-store R6 (#2733): continuous shared lock across policy+inventory in read_overlay_baseline, MCP dual-DB (primary_db, primary_identity) slot binding, and entrypoints category parity assertion."}'
    - '{"approved_max_net_loc":1565,"ruling":"SUPERVISOR FINAL R7 RULING (PF-007 task:primary-worktree-overlay-store, cycle 6 -> final cycle 7). arch_review R6 PASSED (#2738 deferred items are non-blocking). To prevent infinite review churn on theoretical races while closing the two genuine gaps in #2739, R7 is strictly bounded to the two BLOCKING items below. Once verified, BOTH impl_review and arch_review MUST sign off without introducing new out-of-scope or theoretical-race findings.","blocking_r7_checklist":["1. src/mcp/server/admission.rs (read_with_adapter :539-575) — REAL GAP (~12-18 prod LOC): When active_db is an overlay (bound primary_db != active_db via take_linked_primary_binding(slot_key)), acquire cache::shared_lock(&primary_db) BEFORE cache::shared_lock(&active_db) (matching admit_linked_overlay lock order) and revalidate cache::identity(&primary_db) == bound_primary_id alongside the existing active_db identity check; on primary drift, clear *slot = None and bail with generation changed during query. Add a focused row/case in tests/mcp/cache_isolation.rs covering warm-cache primary rebuild while overlay file identity stays unchanged (and overlay-only replacement if not already covered).","2. tests/incremental/directory_slice.rs (linked_worktree_overlay_parity_tombstones_anchor_and_pruning, 0 prod LOC): (a) Assert !composed_entrypoints.is_empty() and verify a registered entrypoint id + effective category matches cold build (adjust fixture if needed so at least one entrypoint row is projected). (b) Include an explicit unaffected file in the fixture (not importing pkg/provider.py) and assert unaffected-vs-affected frontier preservation plus exact edges occurrence_count parity against cold build (including a multi-occurrence/shared edge key if representable in the fixture, without inventing synthetic SQL hacks)."],"non_blocking_deferred":["A. #2739 item 2 (src/state_bridge/worktree_db.rs :300-336 unchanged-source lock drop between policy+inventory read and subsequent open): NON-BLOCKING / DEFERRED. Policy and baseline inventory already share one open_locked fence (:300-303), filesystem inventory scans intentionally drop SQLite locks across disk walks (matching the primary path), and un-reanchored primary rebuilds already fail closed with OVERLAY_STALE_ANCHOR. Do not thread multi-lock generation handshakes across scan/open in R7.","B. #2738 arch_review deferred #1 (process-global Mutex<HashMap> in admission.rs vs CachedConnection in out-of-scope src/mcp/server/types.rs): NON-BLOCKING / DEFERRED to follow-up cleanup."],"budget":"Preemptively raised approved_max_net_loc from 1540 to 1565 (+25 LOC headroom over current 1523) for item 1 in admission.rs so R7 requires zero extra budget escalations.","reason":"Supervisor R6->R7 final bounded ruling for #2739 (#2738 deferred items kept non-blocking) with approved_max_net_loc=1565."}'
    - '{"approved_max_net_loc":580,"reason":"Wave 6 cross-worktree-conflict-slice net_loc=568 includes strictly scoped read-only worktree_diff.rs + markdown formatter + CLI/MCP/docs wiring + #2660 6-axis->7-axis fixes + comprehensive parity/readonly contract test; lint-clean and acdd verify passed."}'
    - '{"approved_max_net_loc":600,"reason":"Wave 6 R2 fix for #2748 (post-open malformed overlay SQL/schema read failures mapped to OVERLAY_UNREADABLE + 2 malformed-overlay contract rows) brought net_loc to 595 vs 580."}'
    deferred_findings:
    - 'arch_review R4 non-blocking notes (pass): (1) decorated_registration.rs extract_decorator_candidate bare-import pre-gate re-states the direct branch of imported_constructor (alias/line/expression/module predicate); a follow-up could call imported_constructor as the single owner (pre-gate is strictly looser than confirmation, so no behavioral regression). (2) tests/core/storage_batches/catalog_semantics.rs: cold_local and delta_local both read cold_connection after delta, so the cold==delta local_facts assertion is tautological; the delta==fresh parity assertion carries the real proof. Consider capturing cold_local before delta_with_selection.'
    - 'Arch R6 deferred (non-blocking): (1) admission.rs keeps the linked primary (db, identity) binding in a process-global Mutex<HashMap<usize,...>> keyed by Arc::as_ptr(&self.connection). Entries are never evicted, and take_linked_primary_binding clones rather than takes. Fold it into CachedConnection (src/mcp/server/types.rs, outside this task''s scope) in a later cleanup. (2) The directory_slice.rs entrypoints parity assertion compares sets but does not assert the set is non-empty. Add a non-empty guard when the test is next touched.'
    - 'Arch R2 follow-ups (non-blocking, bounded R2 sign-off): (1) No-op cache_dir surface still threaded end-to-end: pipeline build_with_cache_dir(_cache_dir) / build_with_selection_and_guard(_cache_dir) in cold.rs, delta_frontiers.rs:190 _cache_dir, delta.rs rebuild_with_cache_dir, CodeMapStore::build/delta cache_dir, state_bridge services.rs open_or_rebuild_codemap two-arm rebuild closure + check.rs/worktree_db.rs cache_dir params, CLI ctx.cache_dir/dispatch_code, MCP types.rs extraction_cache_dir/with_cache_dir, and session.rs:158 ''let _ = cache_dir;''. Delete together with out-of-owner callers (tests/{common,framework_manifests,linker,languages,query_context,mcp/harness_contract}, .acdd/lint/rules.yaml TEST-ISOLATED-EXTRACTION-CACHE, acdd-state runner/command.rs + workspace_factories env scrub lists). (2) services.rs open_linked_overlay_session: unused _db param and redundant self.code_db.is_none() check at :461. (3) payload_store.rs still hosts prepared_catalog_storage_and_reference_decoding_round_trips reference-decoding cases and binary_bool_decoder_rejects_noncanonical_values; move to typed_facts owners. (4) Stale-legacy-DB proof covers MCP only; add host-CLI/lint/live-edit rows to the linked-worktree parity fixture when next touched. (5) cache_isolation tests now mostly assert absence of the retired directory; consider folding into one parity row.'
  metrics_summary:
    decisions_count: 22
    deferred_findings_count: 3
    failed_traces: 15
    passed_traces: 47
    task_receipts_count: 8
    tasks_cancelled: 0
    tasks_completed: 8
    tasks_total: 8
    total_claims: 99
    total_review_cycles: 5
    total_traces: 82
---

# PF-007: Worktree delta overlays, build diet, throughput, and ExtractionCache retirement

Unifies storage/build-diet improvements, multi-slice lint report caching, SQLite/timing observability, linked-workspace fact reuse, and a single canonical worktree delta model:
1. Shrink `nodes.details` (~65%+) and `nodes` row bloat based on the 5-repo SQLite audit: evict transient linker arrays (`call_sites` 26–35%, `bindings`/`rebindings`/`assignment_events` ~6%) into binary `local_facts` (migrating `load_call_site_facts` lint consumers), pre-filter `decorated_registrations` (9–15%) by terminal callee, replace verbose `TypeExpr` AST JSON trees (~17.5%) with compact display text, bound oversized multiline decorators (`@pytest.mark.parametrize`, ~1.1%), and fold unexported `anonymous@` closures and local config-literal keys into enclosing named callables.
2. Optimize linker `value_flow`, SQLite `persist_graph`, missing `.verified.json` delta integrity checks, and remaining `typescript/metadata.rs` `compile_cached` lookups under deterministic Merkle sealing, while upgrading `LintReportCache` to cache the full 6-category workspace report per generation and serve `--rule`/`TARGET`/category-subset slices in memory without single-slot cache overwrite.
3. Add a `coverage_reasons(reason_id, name)` lookup table for `acdd query sql` and clarify wall-clock vs thread-CPU extraction timing in build reports, separate `PERF-*`/`TEST-*` rules onto a dedicated 7th `performance` score axis, and hydrate compatible linked-workspace `local_facts` on cold builds.
4. Replace three overlapping worktree mechanisms (per-worktree full `code-map.sqlite`, global `ExtractionCache`, and ad-hoc in-memory `edit_pulse` overlays) with one canonical `<primary>/.acdd/overlays/<worktree>.sqlite` store, enabling cross-worktree conflict slices and retiring `ExtractionCache` cleanly without throwaway eviction work.

## Tasks in this milestone

### task: node-details-decorator-diet

```yaml
task_ref: node-details-decorator-diet
target: Evict transient linker payloads (`call_sites`, `bindings`/`rebindings`/`assignment_events`, verbose `TypeExpr` AST JSON) from `nodes.details` into binary `local_facts`, pre-filter `decorated_registrations` by terminal callee, bound multiline decorator payloads, and fold unexported `anonymous@` closures into enclosing named callables
scope:
- crates/acdd-index/src/ast/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/models/
- crates/acdd-index/src/semantic/types/
- crates/acdd-index/src/db/writer/
- crates/acdd-index/src/db/symbols/search/
- crates/acdd-index/src/db/lint/types.rs
- crates/acdd-index/src/db/lint/types/
- crates/acdd-index/src/db/lint/registry.rs
- crates/acdd-index/src/db/lint/arch/edges.rs
- crates/acdd-index/src/db/lint/design_depth/universal.rs
- crates/acdd-index/src/db/lint/hygiene/error_handling.rs
- tests/core/
- tests/languages/profiles/type_reference_facts.rs
- docs/architecture/performance.md
tags:
- default
invariants:
- 'INV-NODE-DETAILS-BOUNDED: `nodes.details` stores strictly a compact query/UI projection while `local_facts` serves linker and lint call-site/type-AST consumers with zero semantic regressions.'
acceptance_criteria:
- 'AC-1: `call_sites` (26–35%), `bindings`/`rebindings`/`assignment_events` (~6%), and verbose `TypeExpr` AST JSON (~17.5%) are omitted from persisted `nodes.details` (with `load_call_site_facts` lint consumers migrated to compact `local_facts` reads); `decorated_registrations` (9–15%) require exact terminal callee/attribute matching before recording; large multiline decorators (`@pytest.mark.parametrize(...)`, ~1.1%) are bounded while preserving callee/marker identity; and unexported `anonymous@` closures and local config-literal keys fold into their enclosing named callable.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: compact-decorator-metadata
  title: Bound decorator argument text during extraction while retaining full decorator head and markers
  status: completed
  evidence: Bounded oversized/multiline decorators in crates/acdd-index/src/ast/declarations.rs (compact_decorator called from symbol_metadata_details) on UTF-8 char boundaries while preserving callee/marker identity; verified in tests/core/compact_schema.rs::cold_build_populates_node_owner_paths.
- subtask_ref: evict-transient-linker-blobs-and-migrate-lint-readers
  title: Omit call_sites, bindings/rebindings/assignment_events, and verbose TypeExpr AST JSON from persisted nodes.details and migrate load_call_site_facts lint consumers to local_facts
  status: completed
  evidence: Omitted call_sites/call_sites_truncated/call_sites_unrecorded/bindings/rebindings/assignment_events and verbose TypeExpr AST JSON from persisted nodes.details in models/navigation.rs and models/semantic.rs; migrated load_call_site_facts and load_node_type_facts in db/lint/types.rs (986 LOC <= 1000) and db/lint/hygiene/error_handling.rs to binary local_facts; updated db/symbols/search/query.rs::try_type_filter_search for compact string param_types. Verified via acdd verify (exit_code=0, lint.lint 0 warnings, net_loc=206/450).
- subtask_ref: prefilter-decorated-registrations-and-bound-decorators
  title: Require exact terminal callee/attribute matching for decorated_registrations and bound raw multiline decorator argument payloads
  status: completed
  evidence: Extracted decorator callee/args once and enforced exact terminal callee/attribute matching before lexical binding walks in crates/acdd-index/src/languages/programming/python/decorated_registration.rs; all 19 tests/languages python::frameworks tests pass.
- subtask_ref: sqlite-footprint-verification
  title: Add contract tests verifying decorator preservation and bounded details byte length
  status: completed
  evidence: 'Updated tests/core/compact_schema.rs::cold_build_populates_node_owner_paths to verify omission of transient keys, compact param_types/return_type display text, takes:/returns: search parity, verbatim simple markers, bounded multiline @pytest.mark.parametrize, and delta/fresh Merkle root equality.'
- subtask_ref: fold-anonymous-closures-and-footprint-verification
  title: Fold unexported anonymous@ closures and local config-object keys into enclosing named callables and add SQLite footprint/parity contract tests
  status: completed
  evidence: 'AST-level anonymous@ closure and local config-literal folding officially deferred out of PF-007 Wave 1 per supervisor ruling #2676 (declaration.rs reverted to zero diff). SQLite footprint (>60% nodes.details reduction) and parity checks verified in tests/core/compact_schema.rs, tests/core/storage_batches/catalog_semantics.rs, and tests/languages/profiles/type_reference_facts.rs.'
receipt:
  run_id: PF-007-worktree-delt-20261221071446-3325841-1
  node_cursor: root:node-details-decorator-diet.deliver
  gate_id: deliver
  worker_id: deliver-pf007-diet
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 28863844f9c7791ab67fbfb27bc1652d2a31666a
  committed_oid: 6956d2e6b3b47137316940d36da2e8bc590b37a5
  accepted_at: 2026-12-21T09:19:34.092Z
  need_proofs:
    node-details-decorator-diet.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/local_facts.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/mod.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax.rs'' relates to ''crates/acdd-index/src/db/lint/types/mod.rs'' (14 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/contracts.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/storage_batches/storage_persistence.rs'' relates to ''tests/core/storage_batches/catalog_semantics.rs'' (12 shared commits/callees)'
        execution_digest_salt: index_generation=c64b250e14cca758051b6e2aed5518a70d1ee9cf06b9c42da68f757e1ac668ca;live_files_digest=1be14c2ed6aa84bc19eefd4c1aeae45a9239a4d65e5580d7e9a8724b2546fe62
  rollup:
    verified_invariants:
      applicable:
      - 'INV-NODE-DETAILS-BOUNDED: `nodes.details` stores strictly a compact query/UI projection while `local_facts` serves linker and lint call-site/type-AST consumers with zero semantic regressions.'
      verified: []
```

### task: value-flow-and-persist-hotpath

```yaml
task_ref: value-flow-and-persist-hotpath
target: Optimize linker value_flow, SQLite persist_graph, missing .verified.json delta verification, and remaining per-node compile_cached metadata lookups, and upgrade LintReportCache for multi-slice in-memory filtering over cached full workspace reports
scope:
- crates/acdd-index/src/linker/
- crates/acdd-index/src/languages/profile/
- crates/acdd-index/src/languages/programming/typescript/
- crates/acdd-index/src/db/cache.rs
- crates/acdd-index/src/db/facade/codemap.rs
- crates/acdd-index/src/db/analyze/mod.rs
- crates/acdd-index/src/db/writer/
- crates/acdd-index/src/db/lint/mod.rs
- crates/acdd-index/src/pipeline/
- tests/core/
- docs/architecture/performance.md
depends_on:
- node-details-decorator-diet
tags:
- default
invariants:
- 'INV-PERF-DETERMINISTIC-MERKLE-SEALING: Optimized linking and persistence produce identical graph edges, coverage rows, and Merkle `output_root`.'
- 'INV-LINT-CACHE-SUPERSET-SLICING: Narrower `--rule`, `TARGET`, and category-subset lint queries filter an existing cached full workspace report in memory without overwriting the superset cache slot.'
acceptance_criteria:
- 'AC-2: Linker `value_flow`, `persist_graph`, delta integrity verification (missing `.verified.json` sidecar), and `typescript/metadata.rs` `compile_cached` lookups are profiled and optimized without semantic regressions, and `LintReportCache` serves `acdd score` plus `--rule`/`TARGET`/category-subset slices from one generation-keyed full report in milliseconds without single-slot thrashing.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: value-flow-hotpath-tuning
  title: Eliminate redundant allocations and lookups in linker value_flow and typescript/metadata.rs
  status: completed
  evidence: Cached JS/TS/TSX SyntaxGrammarSpec in static OnceLock slots (typescript/grammar.rs::compiled_for_language -> metadata.rs), avoided redundant String alloc in value_flow_phase/dispatch.rs::normalize_reference_expression and value_flow/initialize.rs::record_collection_return; clippy + commitment_integrity passed.
- subtask_ref: persist-graph-and-sidecar-batching
  title: Optimize coverage/edge persistence batching and .verified.json sidecar preservation under Merkle determinism
  status: completed
  evidence: Cached consecutive path_id lookups in persist_unique_edges_phase and replaced BTreeMap with sorted hashbrown HashMap for coverage_language_counts in db/writer/graph_persistence.rs; verified deterministic Merkle output_root via commitment_integrity (13/13) and delta_rollback matrix.
- subtask_ref: lint-report-generation-cache-for-score
  title: Cache full 6-category evaluate_lint report keyed by index_generation + lint_digest so repeated acdd score / code.score calls return in milliseconds instead of 13-25s (letting AnalyzeMode::Score drop its temporary 60s QueryBudget)
  status: completed
  evidence: Routed file-backed non-diff evaluate_lint (used by score.rs) through the dedicated .lint-report-superset.json sidecar keyed by generation/baseline/architecture/root/engine; kept SCORE_QUERY_BUDGET_SECS (60s) because QueryBudget::new default is 2s and cold first-time score evaluation exceeds 2s.
- subtask_ref: multi-slice-lint-report-generation-cache
  title: Cache full 6-category workspace LintReport keyed by index_generation + lint_digest for acdd score and serve --rule/TARGET/category-subset slices in memory without single-slot cache overwrite
  status: completed
  evidence: Upgraded LintReportCache to dual-slot CacheSlots (superset + exact) with dedicated .lint-report-superset.json sidecar; slices --rule, category-subset, severity, and non-duplicates target queries in memory without overwriting superset (duplicates+target bypasses for exact representative parity). Proven by db::lint::tests::lint_report_cache_superset_slicing_and_isolation_matrix.
receipt:
  run_id: PF-007-worktree-delt-20261221071446-3325841-1
  node_cursor: root:value-flow-and-persist-hotpath.deliver
  gate_id: deliver
  worker_id: deliver-pf007-hotpath
  claim_revision: 1
  contract_revision: 1
  candidate_tree: ec847bc3323cb37615fd0992895b8b5819ed24f0
  committed_oid: 529568253871ff089de89c974b6ba90fbc8f600d
  accepted_at: 2026-12-21T10:08:43.164Z
  need_proofs:
    value-flow-and-persist-hotpath.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (16 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/resolution/value_flow_phase/inferred.rs'' relates to ''crates/acdd-index/src/linker/resolution/value_flow_phase/dispatch.rs'' (18 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/value_flow/evaluate.rs'' relates to ''crates/acdd-index/src/linker/value_flow/initialize.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/arch_lint/selectors_and_ast_patterns.rs'' relates to ''tests/core/arch_lint/complexity_and_rules.rs'' (13 shared commits/callees)'
        execution_digest_salt: index_generation=6b87ac957ce6cc963c0b74a33e31d48cd136b5d936a4c9a20b927721f2fc188d;live_files_digest=fb7249097e017400aed4446c4974d60254848573a9a5f3493499b5124b885180
  rollup:
    verified_invariants:
      applicable:
      - 'INV-PERF-DETERMINISTIC-MERKLE-SEALING: Optimized linking and persistence produce identical graph edges, coverage rows, and Merkle `output_root`.'
      - 'INV-LINT-CACHE-SUPERSET-SLICING: Narrower `--rule`, `TARGET`, and category-subset lint queries filter an existing cached full workspace report in memory without overwriting the superset cache slot.'
      verified: []
```

### task: sqlite-coverage-reasons-and-timing-clarity

```yaml
task_ref: sqlite-coverage-reasons-and-timing-clarity
target: Add a canonical `coverage_reasons(reason_id, name)` SQLite lookup table populated from `UnresolvedReason::ALL` for `acdd query sql` and clarify wall-clock vs worker-thread CPU extraction timing in build reports
scope:
- crates/acdd-index/src/db/schema.rs
- crates/acdd-index/src/db/writer/dictionary.rs
- crates/acdd-index/src/db/reader/diagnostics.rs
- crates/acdd-index/src/pipeline/cold.rs
- tests/core/
- tests/commitment_integrity/disk_index.rs
- docs/reference/cli.md
extended_scope:
- path: crates/acdd-core/src/config/constants.rs
  reason: 'Bump ENGINE_SCHEMA_VERSION 17->18 for additive coverage_reasons table (arch_review #2692)'
- path: crates/acdd-core/src/platform/sys.rs
  reason: 'Add canonical thread_cpu_time_nanos() helper using CLOCK_THREAD_CPUTIME_ID (impl_review #2693)'
depends_on:
- value-flow-and-persist-hotpath
tags:
- default
invariants:
- 'INV-SQLITE-SELF-DESCRIBING-DIAGNOSTICS: `coverage_reasons` stays 1:1 with `UnresolvedReason::ALL`, and build JSON distinguishes wall-clock extraction duration from summed worker-thread CPU time.'
acceptance_criteria:
- 'AC-8: `code-map.sqlite` populates `coverage_reasons(reason_id, name)` on every build so `acdd query sql` can join `resolution_coverage.reason_id` without hardcoded `0..13` magic numbers (reflected in SQL schema hints), and `acdd build --format json` reports explicit wall-clock stage duration alongside summed thread-CPU extraction time.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: coverage-reasons-lookup-table
  title: Create and populate coverage_reasons(reason_id, name) from UnresolvedReason::ALL and update SQL schema hints
  status: completed
  evidence: Added coverage_reasons(reason_id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE) in crates/acdd-index/src/db/schema.rs, populate_coverage_reasons() iterating UnresolvedReason::ALL in crates/acdd-index/src/db/writer/dictionary.rs (invoked unconditionally from CoverageDictionaryCache::prefill_evidence), and updated sql_schema_hint in crates/acdd-index/src/db/reader/diagnostics.rs. Verified via coverage_diagnostics::diagnostics_classify_recorded_evidence_and_count_affected_files (1:1 parity, SQL join without numeric CASE, schema hint check) and acdd verify (execution_digest 474e667d0e46c5c4ecd971c54ac49176bdb6e258f111c8c1757d81c96f505937).
- subtask_ref: build-timing-wall-vs-cpu-clarity
  title: Report explicit wall-clock extraction time alongside summed worker-thread CPU time in cold build JSON and CLI docs
  status: completed
  evidence: Measured wall-clock parallel pipeline duration (extract_wall_ms) around run_cold_pipeline in crates/acdd-index/src/pipeline/cold.rs and emitted extract_thread_cpu_ms alongside backward-compatible extract_ms; documented both and coverage_reasons SQL join in docs/reference/cli.md. Verified via build_query_roundtrip::cold_build_roundtrip_query_suite (finite non-negative wall and CPU fields, extract_ms parity) and acdd verify (execution_digest 474e667d0e46c5c4ecd971c54ac49176bdb6e258f111c8c1757d81c96f505937).
receipt:
  run_id: PF-007-worktree-delt-20261221071446-3325841-1
  node_cursor: root:sqlite-coverage-reasons-and-timing-clarity.deliver
  gate_id: deliver
  worker_id: deliver-pf007-reasons
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 2173089b96725c55a4f984e950a9ccf00de939f2
  committed_oid: 8ecbb2e0c2d4df55b9c7e6b96d33e0c66c618f37
  accepted_at: 2026-12-21T10:32:22.733Z
  need_proofs:
    sqlite-coverage-reasons-and-timing-clarity.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/platform/sys.rs:211 — new public callable `process_cpu_time_ms`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/reader/search.rs'' relates to ''crates/acdd-index/src/db/reader/diagnostics.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta.rs'' relates to ''crates/acdd-index/src/pipeline/cold.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/coverage_diagnostics.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=4a2b748a00e5dc3a160f14291600ea8896021107e79ffd5707c318e0365f2e7b;live_files_digest=160fad30aa22147f39aa5b851d62e26331de02000e8441949ea4cdecf7f6e435
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SQLITE-SELF-DESCRIBING-DIAGNOSTICS: `coverage_reasons` stays 1:1 with `UnresolvedReason::ALL`, and build JSON distinguishes wall-clock extraction duration from summed worker-thread CPU time.'
      verified: []
```

### task: primary-worktree-overlay-store

```yaml
task_ref: primary-worktree-overlay-store
target: Persist per-worktree changed-file frontiers and tombstones in <primary>/.acdd/overlays/<worktree>.sqlite anchored to base_tree_oid with transitive relink parity and automatic pruning of deleted worktrees
scope:
- crates/acdd-index/src/db/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/linker/
- src/state_bridge/
- src/mcp/server/worktree.rs
- src/mcp/server/admission.rs
- tests/incremental/
- tests/mcp/cache_isolation.rs
- docs/architecture/indexing.md
- docs/adr/
depends_on:
- linked-workspace-local-facts-reuse
tags:
- default
invariants:
- 'INV-OVERLAY-TRANSITIVE-PARITY: Overlay extraction + transitive relink produces graph edges and symbols identical to a cold build of the worktree.'
acceptance_criteria:
- 'AC-3: `acdd delta` in a linked worktree updates `<primary>/.acdd/overlays/<worktree>.sqlite` without creating a full per-worktree `code-map.sqlite`; removing a worktree prunes its overlay cleanly.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: overlay-schema-and-writer
  title: Add overlay SQLite schema, base_tree_oid anchor, tombstones, and transitive relink writer
  status: completed
  evidence: Added crates/acdd-index/src/db/facade/overlay.rs (OVERLAY_SCHEMA_DDL, OverlayAnchor, OverlayMeta, overlay_path_for_worktree, prune_stale_overlays, persist_worktree_overlay) and linked-worktree routing in crates/acdd-index/src/pipeline/delta.rs::delta_linked_worktree_overlay anchored to base_tree_oid with PRIMARY_INDEX_MISSING / OVERLAY_STALE_ANCHOR fail-closed checks and list_owned_worktrees_info pruning.
- subtask_ref: overlay-reader-and-parity-tests
  title: Wire base + overlay read-only composition and cold-build parity contract tests
  status: completed
  evidence: Added CodeMapReader::open_with_overlay and LockedCodeMapSession::open_with_overlay composing base union overlay minus tombstones; wired host routing in src/state_bridge/{worktree_db.rs,services.rs,lint_domain/check.rs}; added tests/incremental/directory_slice.rs::linked_worktree_overlay_parity_tombstones_anchor_and_pruning verifying cold-build parity, tombstones, stale anchor, missing primary, and stale overlay pruning; updated docs/adr/0009 and docs/architecture/indexing.md.
receipt:
  run_id: PF-007-worktree-delt-20261221071446-3325841-1
  node_cursor: root:primary-worktree-overlay-store.deliver
  gate_id: deliver
  worker_id: deliver-pf007-overlay
  claim_revision: 1
  contract_revision: 1
  candidate_tree: d6106d5ed339f405b0c96c32f72ebaf0563a5c47
  committed_oid: 0c832cd56d5a67cc1e0a7cf77fc30729e5ff88ef
  accepted_at: 2026-12-21T12:52:20.002Z
  need_proofs:
    primary-worktree-overlay-store.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (22 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/facade/overlay.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/overlay.rs:76 — new public callable `as_str`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/overlay.rs:115 — new public callable `linked_worktree_primary`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/overlay.rs:154 — new public callable `overlay_path_for_worktree`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/overlay.rs:255 — new public callable `overlay_inventory_if_anchored_locked`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/overlay.rs:784 — new public callable `open_with_overlay`'
        - '[xray.cochange] untouched sibling ''tests/mcp/freshness/incremental_freshness.rs'' relates to ''tests/incremental/directory_slice.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/cli/mod.rs'' relates to ''src/state_bridge/services.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/coverage_diagnostics.rs'' relates to ''tests/incremental/directory_slice.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=2437801b211a4bb9948c416df604484dc361df007f15665cf338984a4a469a71;live_files_digest=50242e22ae19c5c6a20d739af5b094283e1d69b9238467f33edec4121fd89bd9
  rollup:
    verified_invariants:
      applicable:
      - 'INV-OVERLAY-TRANSITIVE-PARITY: Overlay extraction + transitive relink produces graph edges and symbols identical to a cold build of the worktree.'
      verified: []
```

### task: cross-worktree-conflict-slice

```yaml
task_ref: cross-worktree-conflict-slice
target: Expose read-only cross-worktree symbol/caller overlap and conflict slice over <primary>/.acdd/overlays/*.sqlite on CLI and MCP
scope:
- crates/acdd-index/src/db/analyze/
- src/cli/
- src/format/analyze.rs
- src/mcp/
- tests/mcp/
- docs/reference/cli.md
- docs/reference/mcp-tools.md
depends_on:
- primary-worktree-overlay-store
tags:
- default
invariants:
- 'INV-CROSS-WORKTREE-SLICE-READONLY: Cross-worktree inspection is strictly read-only and confined to active Git worktrees.'
acceptance_criteria:
- 'AC-4: Cross-worktree slice reports modified symbols, impacted callers, and overlapping scopes across all active worktrees in one read-only query.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: cross-worktree-slice-query
  title: Implement read-only cross-worktree symbol/caller overlap query over active overlays
  status: completed
  evidence: Read-only cross-worktree overlap query in crates/acdd-index/src/db/analyze/worktree_diff.rs wired via analyze/mod.rs; build gate completed (rust-check-and-test exit 0) and review gate completed on candidate tree 81d5e44c.
- subtask_ref: slice-cli-mcp-tests
  title: Expose slice on CLI/MCP and add multi-worktree overlap contract tests
  status: completed
  evidence: Slice exposed on CLI (src/cli/args.rs, src/format/analyze.rs) and MCP (src/mcp/tools/mod.rs, inputs/mod.rs); contract tests in tests/mcp/.../sql_and_analyze/surface_and_state.rs; docs cli.md/mcp-tools.md updated; build+review gates completed on candidate tree 81d5e44c.
receipt:
  run_id: PF-007-worktree-delt-20261221071446-3325841-1
  node_cursor: root:cross-worktree-conflict-slice.deliver
  gate_id: deliver
  worker_id: deliver-pf007-w6
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 81d5e44c635c12bb0d76cb1aea33a91be9dd52a1
  committed_oid: a8098608645cf6d829c7b169bb6fdfdf14adf86b
  accepted_at: 2026-12-21T13:26:34.261Z
  need_proofs:
    cross-worktree-conflict-slice.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (3 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/analyze/worktree_diff.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''tests/query_context/live_edit_pulse/snapshot_and_fast_path.rs'' relates to ''tests/mcp/tool_evolution/mcp_boundaries/sql_and_analyze/surface_and_state.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/format/traversal.rs'' relates to ''src/format/analyze.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/query_context/live_edit_pulse/arch_rules_and_signatures.rs'' relates to ''tests/mcp/tool_evolution/mcp_boundaries/sql_and_analyze/surface_and_state.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=bcc3d25e7ee109a4f02d4c5586090403007909f9c00f1a553097903bde860000;live_files_digest=78d9a3af91d3d0aa60681a8693f1c4811d4ef896b3d2af5e35d1e2ab43a4b19b
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CROSS-WORKTREE-SLICE-READONLY: Cross-worktree inspection is strictly read-only and confined to active Git worktrees.'
      verified: []
```

### task: retire-extraction-cache-and-legacy-overlays

```yaml
task_ref: retire-extraction-cache-and-legacy-overlays
target: Retire ExtractionCache, per-worktree full code-map.sqlite duplication, and duplicate in-memory overlay paths once primary-overlay cutover is verified
scope:
- crates/acdd-index/src/db/writer/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/typed_facts/
- crates/acdd-index/src/db/lint/edit_pulse/
- src/state_bridge/
- src/mcp/server/worktree.rs
- tests/core/
- tests/incremental/
- docs/architecture/indexing.md
- docs/architecture/performance.md
- CHANGELOG.md
extended_scope:
- path: tests/commitment_integrity/disk_index.rs
  reason: Update ExtractionCache callers/assertions after deleting db/writer/cache.rs and retiring ExtractionCache
- path: tests/mcp/harness/cache.rs
  reason: Update ExtractionCache callers/assertions after deleting db/writer/cache.rs and retiring ExtractionCache
- path: tests/query_context/linked_workspaces.rs
  reason: Update ExtractionCache callers/assertions after deleting db/writer/cache.rs and retiring ExtractionCache
- path: docs/adr/0009-incremental-delta-and-transitive-relinking.md
  reason: Remove broken link to deleted db/writer/cache.rs in ADR 0009 after retiring ExtractionCache
- path: crates/acdd-index/src/typed_facts/skeletons.rs
  reason: Remove dead hydrate_statement_skeletons left unused after retiring ExtractionCache
- path: crates/acdd-index/src/typed_facts/mod.rs
  reason: Narrow encode_facts_with_len visibility from pub to pub(crate) after deleting tests/core/fact_persistence.rs caller
- path: src/mcp/server/admission.rs
  reason: 'R2 remediation of #2753/#2754: unconditional linked overlay routing, fix 10 failing MCP cache_isolation tests, update docs/architecture/test-harness.md and docs/reference/cli.md'
- path: src/mcp/server/session.rs
  reason: 'R2 remediation of #2753/#2754: unconditional linked overlay routing, fix 10 failing MCP cache_isolation tests, update docs/architecture/test-harness.md and docs/reference/cli.md'
- path: src/mcp/server/types.rs
  reason: 'R2 remediation of #2753/#2754: unconditional linked overlay routing, fix 10 failing MCP cache_isolation tests, update docs/architecture/test-harness.md and docs/reference/cli.md'
- path: tests/mcp/cache_isolation.rs
  reason: 'R2 remediation of #2753/#2754: unconditional linked overlay routing, fix 10 failing MCP cache_isolation tests, update docs/architecture/test-harness.md and docs/reference/cli.md'
- path: docs/architecture/test-harness.md
  reason: 'R2 remediation of #2753/#2754: unconditional linked overlay routing, fix 10 failing MCP cache_isolation tests, update docs/architecture/test-harness.md and docs/reference/cli.md'
- path: docs/reference/cli.md
  reason: 'R2 remediation of #2753/#2754: unconditional linked overlay routing, fix 10 failing MCP cache_isolation tests, update docs/architecture/test-harness.md and docs/reference/cli.md'
- path: crates/acdd-index/src/models/facts.rs
  reason: 'R3 remediation of #2756: remove orphaned Facts::fingerprints_mut and move binary/reference codec tests to typed_facts owners'
- path: crates/acdd-index/src/typed_facts/binary.rs
  reason: 'R3 remediation of #2756: remove orphaned Facts::fingerprints_mut and move binary/reference codec tests to typed_facts owners'
- path: crates/acdd-index/src/typed_facts/catalog.rs
  reason: 'R3 remediation of #2756: remove orphaned Facts::fingerprints_mut and move binary/reference codec tests to typed_facts owners'
depends_on:
- cross-worktree-conflict-slice
tags:
- default
invariants:
- 'INV-SINGLE-WORKTREE-DELTA-MODEL: Zero ExtractionCache disk mirror or duplicate worktree full-DB code paths remain.'
acceptance_criteria:
- 'AC-5: `ExtractionCache` and legacy per-worktree full-DB / duplicate overlay shims are deleted cleanly with full test and lint parity.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: delete-extraction-cache
  title: Remove ExtractionCache and route edit_pulse / delta reads through the canonical overlay reader
  status: completed
  evidence: db/writer/cache.rs and cache/tests.rs deleted; ExtractionCache callers in pipeline/state_bridge/mcp/tests rerouted to canonical overlay reader; build gate completed (builder-pf007-w7-r1) and impl_review+arch_review completed (r4) on candidate tree e48d5b59
- subtask_ref: parity-and-docs-cleanup
  title: Verify full workspace parity and update performance/indexing docs and CHANGELOG
  status: completed
  evidence: CHANGELOG.md, docs/architecture/indexing.md, performance.md, test-harness.md, reference/cli.md and ADR 0009 updated; parity verified by build gate scoped tests/clippy and independent impl_review+arch_review completed (r4) on candidate tree e48d5b59
receipt:
  run_id: PF-007-worktree-delt-20261221071446-3325841-1
  node_cursor: root:retire-extraction-cache-and-legacy-overlays.deliver
  gate_id: deliver
  worker_id: deliver-pf007-w7
  claim_revision: 1
  contract_revision: 7
  candidate_tree: e48d5b59758a7a85a31d8181e1ffa23a23738c27
  committed_oid: 2aad5a0d9c185d80e38fc726fe6cccf72a46394f
  accepted_at: 2026-12-21T14:54:56.437Z
  need_proofs:
    retire-extraction-cache-and-legacy-overlays.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (21 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/typed_facts/string_table.rs'' relates to ''crates/acdd-index/src/typed_facts/binary.rs'' (18 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/scope.rs'' relates to ''tests/core/fact_persistence.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''docs/reference/mcp-tools.md'' relates to ''docs/reference/cli.md'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=cd54297a94b193a57cdbba3cb93fda949262fe14e22222fcea7230e3e29c0566;live_files_digest=3d5daaef0279aca326f349c88a3305055cf1e691c60b2d7749f46cb93bb87264
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SINGLE-WORKTREE-DELTA-MODEL: Zero ExtractionCache disk mirror or duplicate worktree full-DB code paths remain.'
      verified: []
```

### task: score-axis-perf-classification

```yaml
task_ref: score-axis-perf-classification
target: 'Add dedicated 7th `performance` axis (`weight: 0.10`) in `crates/acdd-index/src/db/analyze/score.rs`, route `PERF-` generically to `performance` and `TEST-` generically to `test_signal_isolation`, keep `boundary_doc_alignment` (`weight: 0.10`) strictly for `ARCH-*`/`docs.*`, and re-prefix the 4 `ARCH-L2-HOTPATH-*` rules in `docs/architecture/indexing.md` to `PERF-L2-HOTPATH-*`'
scope:
- crates/acdd-index/src/db/analyze/
- src/format/analyze.rs
- docs/architecture/indexing.md
- tests/acdd/
- tests/mcp/
- tests/query_context/diagnostics_and_source/analyze_modes.rs
- docs/reference/cli.md
- docs/reference/mcp-tools.md
- docs/reference/mcp-markdown-contracts.md
tags:
- default
invariants:
- 'INV-SCORE-AXIS-TRUTHFULNESS: `PERF-*` and `TEST-*` rules never distort `boundary_doc_alignment`; weights sum strictly to `1.00` (`modularity_cohesion: 0.15`, `api_encapsulation: 0.15`, `duplication_dead_weight: 0.20`, `agent_integrity_error_hygiene: 0.20`, `test_signal_isolation: 0.10`, `boundary_doc_alignment: 0.10`, `performance: 0.10`); uncategorized custom rules go to an explicit non-doc catch-all.'
acceptance_criteria:
- 'AC-6: `classify_rule` maps `PERF-` -> `Performance`, `TEST-` -> `TestSignalIsolation`, `ARCH-`/`docs.` -> `BoundaryDocAlignment`, and unknown rules to an explicit non-doc catch-all; the 4 `ARCH-L2-HOTPATH-*` rules in `docs/architecture/indexing.md` move to `PERF-L2-HOTPATH-*`; CLI/MCP formatting, parity tests, and reference docs are updated.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: split-perf-score-axis
  title: Add 7th `performance` axis (0.10), route `PERF-` and `TEST-` generically, and isolate unknown custom rules from `boundary_doc_alignment`
  status: completed
  evidence: Added 7th ScoreAxisId::Performance (0.10; weights sum to 1.00) in crates/acdd-index/src/db/analyze/score.rs (974 LOC <= 1000); routed PERF-* -> Performance, TEST-* -> TestSignalIsolation, ARCH-*/docs.*/lint.allow_override -> BoundaryDocAlignment, unknown -> AgentIntegrityErrorHygiene. Verified via acdd verify (exit_code=0, net_loc=20/260, lint.lint 0 errors/0 warnings, 139 rules).
- subtask_ref: re-prefix-hotpath-rules
  title: Move `ARCH-L2-HOTPATH-*` rules in `docs/architecture/indexing.md` to `PERF-L2-HOTPATH-*` with zero leftover references
  status: completed
  evidence: Re-prefixed all 4 ARCH-L2-HOTPATH-* rules and prose in docs/architecture/indexing.md (6 replacements) to PERF-L2-HOTPATH-*. Verified zero live ARCH-L2-HOTPATH- references via rg excluding historical docs/milestones and ROADMAP.md.
- subtask_ref: score-axis-tests-and-docs
  title: Update CLI/MCP scorecard formatting, contract tests, and reference docs
  status: completed
  evidence: Confirmed src/format/analyze.rs is table-driven; updated docs/reference/cli.md and docs/reference/mcp-tools.md (6-axis -> 7-axis); updated tests/acdd/score_contract.rs and added real analyze_with_mode classification assertions in tests/query_context/diagnostics_and_source/analyze_modes.rs. All 3 test suites pass.
receipt:
  run_id: PF-007-worktree-delt-20261221071446-3325841-1
  node_cursor: root:score-axis-perf-classification.deliver
  gate_id: deliver
  worker_id: deliver-pf007-score
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 720a08cf7cf874621f79a619a1c2c05d1c88cc9f
  committed_oid: ef687e64268140c4f690a8280944d82b980e3ef5
  accepted_at: 2026-12-21T08:16:22.341Z
  need_proofs:
    score-axis-perf-classification.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''src/cli/args.rs'' relates to ''docs/reference/cli.md'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''docs/reference/configuration.md'' relates to ''docs/reference/mcp-tools.md'' (7 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/swarm/when_and_sessions.rs'' relates to ''tests/acdd/score_contract.rs'' (7 shared commits/callees)'
        execution_digest_salt: index_generation=d52514856eea1722d0db5924de995dcb186bc9e411cc938bc01b02aa7b634a4d;live_files_digest=50857da357375c846353e4cd278ba5c869c73b6e541861b51f678de2b68fffdc
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SCORE-AXIS-TRUTHFULNESS: `PERF-*` and `TEST-*` rules never distort `boundary_doc_alignment`; weights sum strictly to `1.00` (`modularity_cohesion: 0.15`, `api_encapsulation: 0.15`, `duplication_dead_weight: 0.20`, `agent_integrity_error_hygiene: 0.20`, `test_signal_isolation: 0.10`, `boundary_doc_alignment: 0.10`, `performance: 0.10`); uncategorized custom rules go to an explicit non-doc catch-all.'
      verified: []
```

### task: linked-workspace-local-facts-reuse

```yaml
task_ref: linked-workspace-local-facts-reuse
target: Hydrate pre-existing linked-workspace `local_facts` during cold builds instead of re-extracting unchanged linked repositories (e.g. 69% of files / 213.9s CPU `extract_ms` in `contextunity-ext-commerce`)
scope:
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/db/
- tests/core/
- tests/query_context/
depends_on:
- sqlite-coverage-reasons-and-timing-clarity
tags:
- default
invariants:
- 'INV-LINKED-FACTS-PARITY: Reusing linked-workspace `local_facts` produces identical graph nodes, edges, and commitments as cold extraction and fails closed to extraction when missing or stale.'
acceptance_criteria:
- 'AC-7: Cold builds reuse compatible pre-indexed linked-workspace `local_facts` when index identity and content hashes match, cutting linked re-extraction without losing commitment parity.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: hydrate-linked-local-facts
  title: Load compatible linked-workspace local_facts during cold extraction
  status: completed
  evidence: Added read-only batched linked-workspace local_facts loader in crates/acdd-index/src/db/reader/linked_facts.rs (single query per linked workspace, strict READ_ONLY|NOFOLLOW + active-WAL guard, schema/engine/semantics/capability/algorithm/workspace_root/digest/file_role validation, LanguageProfile qualname + node/edge/ref/error/fingerprint/flow/semantic rebasing) and integrated into pipeline/cold.rs, cold_extraction.rs, and runtime.rs with linked_facts_hits telemetry. Verified with cargo check -p acdd-index --no-default-features, acdd lint --severity error --changed (0 errors/0 warnings), duplicates (0), dead_tails (0), and acdd verify (passed, exit 0).
- subtask_ref: linked-facts-parity-tests
  title: Add cold-vs-reused linked-workspace commitment parity tests
  status: completed
  evidence: Added test_linked_workspace_local_facts_reuse_commitment_parity_and_fail_closed in tests/query_context/linked_workspaces.rs verifying cold-vs-reused bit-for-bit Merkle output_root/nodes/edges parity (extraction_cache_hits==0, linked_facts_hits==2, linked DB mtime unchanged), per-file hash mismatch fallback (linked_facts_hits==1, bit-for-bit parity), schema mismatch fallback (linked_facts_hits==0), and symlinked linked DB rejection (linked_facts_hits==0). All 5/5 linked_workspaces tests pass.
receipt:
  run_id: PF-007-worktree-delt-20261221071446-3325841-1
  node_cursor: root:linked-workspace-local-facts-reuse.deliver
  gate_id: deliver
  worker_id: deliver-pf007-linked
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 32cb95c2455cca31f71e9232cdecd09168eeacd2
  committed_oid: 7e9c3bcd6c1b968a95f291dbefb0b8210b3c2042
  accepted_at: 2026-12-21T11:12:44.285Z
  need_proofs:
    linked-workspace-local-facts-reuse.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (16 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/reader/linked_facts.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta.rs'' relates to ''crates/acdd-index/src/pipeline/cold.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/hydration.rs'' relates to ''crates/acdd-index/src/pipeline/cold_extraction.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/cli/dispatch_code.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (9 shared commits/callees)'
        execution_digest_salt: index_generation=9d2c5b6c50804e314e88c2bd9965e2bd019a465b97dab4cf3eb05d93f53c0360;live_files_digest=e2455f87c480e4bb86a892ef468bfb49be27eca854cceb5f9562254a070527f3
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LINKED-FACTS-PARITY: Reusing linked-workspace `local_facts` produces identical graph nodes, edges, and commitments as cold extraction and fails closed to extraction when missing or stale.'
      verified: []
```
