---
id: PF-008-no-io-in-loop-score-coverage-and-log-retention
title: Eliminate PERF-NO-IO-IN-LOOP N+1 sites, promote rule to error, fix Performance score coverage, and cap debug log retention
spec: contract
status: completed
depends_on:
- PF-007-worktree-delta-overlays-build-diet-and-throughput
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-index/src/db/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/reader/
- crates/acdd-state/src/store/
- crates/acdd-state/src/usecases/
- src/cli/
- src/mcp/
- src/state_bridge/
- src/telemetry.rs
- .acdd/lint/rules.yaml
- .acdd/lint/allow.yaml
- tests/acdd/
- tests/core/
- tests/mcp/
- tests/query_context/
- crates/acdd-state/tests/state_integration/
- docs/architecture/
- docs/reference/
- docs/milestones/PF-008-no-io-in-loop-score-coverage-and-log-retention.md
- ROADMAP.md
- CHANGELOG.md
invariants:
- 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: Every workspace call path satisfies `PERF-NO-IO-IN-LOOP` at `severity: error` by batching real N+1 I/O, confining pure CPU and batch-sink helpers behind explicit rule seams, and limiting `.acdd/lint/allow.yaml` strictly to the 6 irreducible bounded/state-machine loops.'
- 'INV-SCORE-AXIS-HONEST-COVERAGE: `ScoreAxisId::Performance` reports `coverage: "unavailable"` and is excluded from weighted `overall_score` whenever zero `PERF-*` rules are evaluated in a repository.'
- 'INV-TELEMETRY-LOG-BOUNDED: `.acdd/command-log-debug--*.jsonl` files are pruned under explicit retention and size caps aligned with `retain_traces` and `max_retained_trace_mib` so `DEBUG: true` never grows `.acdd/` unboundedly.'
acceptance_criteria:
- 'AC-1: All 3 real N+1 sites in `delta_frontiers.rs` (`collect_changed_resolution_names` -> `load_previous_module_identities`, `expand_import_frontier` -> wave-batched `local_facts` + `import_edges`) and `cleanup.rs` (`cleanup_tombstone` -> single-transaction `mark_tombstones_cleaned`) execute batched DB I/O outside per-item loops.'
- 'AC-2: All 5 reader/bridge N+1 and trivial-loop sites (`shields.rs:295` `snippets_batch`, `claims.rs:146` `resolve_symbol_defining_paths_batch` + batched `file_digests`, `context.rs:53` & `seam.rs:621` shared `CodeMapReader::tests_inbound_batch` per `INV-SINGLE-OWNER`, and `worktree_db.rs:102` unrolled 2-candidate fallback) execute without per-item loop queries.'
- 'AC-3: All 15 false-positive / overbroad `PERF-NO-IO-IN-LOOP` sites across `cold_extraction.rs` (4), `build.rs`/`build_vocabularies.rs` (2), `staging.rs` (3), and `delta_frontiers.rs`/`delta_hydration.rs` (6) are cleanly separated into pure CPU (`db/writer/prepare.rs`), build-script, batch-sink (`db/writer/ingest.rs`/`payload_store.rs`), and wave-batch (`db/writer/frontier_batch.rs`) seams reflected in `.acdd/lint/rules.yaml`.'
- 'AC-4: Exactly the 6 irreducible sites (`admission.rs:222,228`, `run.rs:360`, `sys.rs:154`, `reload.rs:45`, `git/mod.rs:155`) are documented with narrow, justified entries in `.acdd/lint/allow.yaml`, and `PERF-NO-IO-IN-LOOP` is promoted to `severity: error` with 0 errors and 0 warnings across the workspace.'
- 'AC-5: `ScoreAxisId::Performance` emits `coverage: "unavailable"` (with weight excluded) when 0 `PERF-*` rules are evaluated, and `src/telemetry.rs` enforces retention/size pruning on `.acdd/command-log-debug--*.jsonl`.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-21T22:18:54.078Z
  target_base: dev
  target_base_commit: 78167d7cb5c2067c1e37adc3294ae3ee379c3de6
  task_receipts:
    batch-delta-and-state-io:
      run_id: PF-008-no-io-in-loop-20261221192155-772473-1
      node_cursor: root:batch-delta-and-state-io.deliver
      gate_id: deliver
      worker_id: deliver-pf008-delta-io
      claim_revision: 1
      contract_revision: 1
      candidate_tree: edc76707ebc756effac0d3c8abc628cce516cac3
      committed_oid: ed787430dcb85ae24707751d3dcb28ff2716eef9
      accepted_at: 2026-12-21T20:01:55.625Z
      need_proofs:
        batch-delta-and-state-io.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (5 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/frontier_batch.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/store/traits.rs:240 — new public callable `mark_tombstones_cleaned`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/mod.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/profile/docs_lifecycle_and_blueprint.rs'' relates to ''crates/acdd-state/tests/state_integration/harness_meta.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/store/sqlite/tx_run_rows.rs'' relates to ''crates/acdd-state/src/store/sqlite/tx.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=2caeef3f262825a23c4b50b6eafb62244287d168d82db91fea3f45af50aa7088;live_files_digest=ccf6e516e3d2d4edcc69ae9fb7fb9306ccab8865fcc5e9d6ea34649959c86922
      rollup:
        verified_invariants:
          applicable:
          - 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: Delta frontier identity/provider lookups and tombstone cleanup persistence execute in batched queries or a single transaction outside item loops.'
          verified: []
    batch-reader-and-bridge-queries:
      run_id: PF-008-no-io-in-loop-20261221192155-772473-1
      node_cursor: root:batch-reader-and-bridge-queries.deliver
      gate_id: deliver
      worker_id: deliver-pf008-reader
      claim_revision: 1
      contract_revision: 3
      candidate_tree: ad4581f3a655ab23ac0e06895badc9bd54bfbb70
      committed_oid: 71453b93dfec75e1ca63d457b655275b3f32ac8d
      accepted_at: 2026-12-21T20:49:59.334Z
      need_proofs:
        batch-reader-and-bridge-queries.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/facade/batch_facade.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/batch_facade.rs:19 — new public callable `file_digests`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/batch_facade.rs:73 — new public callable `resolve_symbol_defining_paths_batch`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/batch_facade.rs:91 — new public callable `tests_inbound_batch`'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/reader/batch.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''src/state_bridge/code_domain/signature_scope.rs'' relates to ''src/state_bridge/code_domain/context.rs'' (16 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/state_bridge/lint_domain/check.rs'' relates to ''src/state_bridge/worktree_db.rs'' (16 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/state_bridge/services.rs'' relates to ''src/state_bridge/worktree_db.rs'' (13 shared commits/callees)'
            execution_digest_salt: index_generation=1a2c47cf761890ec40fa739c23096843c32f8b47d57a0141079292d4e2b662a5;live_files_digest=ee7f972575fd22cee49d53a969464795f152d075e9484cd8f984322bf6039b7b
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SINGLE-OWNER: Inbound test discovery batching lives in one canonical `CodeMapReader::tests_inbound_batch` method shared by `context.rs` and `seam.rs`.'
          verified: []
    promote-no-io-in-loop-to-error:
      run_id: PF-008-no-io-in-loop-20261221192155-772473-1
      node_cursor: root:promote-no-io-in-loop-to-error.deliver
      gate_id: deliver
      worker_id: deliver-pf008-w2
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 17656a214031dfd249792767b1eabbfbb249e84c
      committed_oid: ad59212bf087b1aec98c5a59d9ea05da44e37f7a
      accepted_at: 2026-12-21T21:55:19.428Z
      need_proofs:
        promote-no-io-in-loop-to-error.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 141 rule(s) evaluated)
            diagnostics: []
            execution_digest_salt: index_generation=7ebf616d915f0ffa2a704bbf35c997e73f66d6564f11a5dab57f93fe5f48e116;live_files_digest=bfed5aec972d3e3b597be2721d49d79d7ccaf0ae307a7c142956c0c982f109e8
      rollup:
        verified_invariants:
          applicable:
          - 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: `PERF-NO-IO-IN-LOOP` enforces `severity: error` workspace-wide with 0 errors, 0 warnings, and exactly 6 narrow irreducible baseline entries.'
          verified: []
    score-perf-coverage-and-debug-log-retention:
      run_id: PF-008-no-io-in-loop-20261221192155-772473-1
      node_cursor: root:score-perf-coverage-and-debug-log-retention.deliver
      gate_id: deliver
      worker_id: deliver-pf008-score
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 459484b54f437ab2b67fe0563aa1e1d5b275ace9
      committed_oid: 491072d5e3dd6e1fcb74525183fc0ec5090c7ccf
      accepted_at: 2026-12-21T20:19:31.278Z
      need_proofs:
        score-perf-coverage-and-debug-log-retention.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/eval.rs'' relates to ''crates/acdd-index/src/db/lint/mod.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax.rs'' relates to ''crates/acdd-index/src/db/lint/mod.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/catalog/rules.rs'' relates to ''crates/acdd-index/src/db/lint/mod.rs'' (7 shared commits/callees)'
            execution_digest_salt: index_generation=42b38f452c1fbca182c090797f5543544c30cbb4f0da06a4ef8d870967d8c6d3;live_files_digest=6ae06749bfb2dc37b858de866f3b1018b7787d7f8cf0b6870feb0277023b8e65
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SCORE-AXIS-HONEST-COVERAGE: Unconfigured score axes never inflate `overall_score` with vacuous `100.0 / full` scores.'
          - 'INV-TELEMETRY-LOG-BOUNDED: Debug command logs obey deterministic retention and byte-size bounds alongside `.acdd/run/*` trace pruning.'
          verified: []
    separate-pure-and-batch-db-seams:
      run_id: PF-008-no-io-in-loop-20261221192155-772473-1
      node_cursor: root:separate-pure-and-batch-db-seams.deliver
      gate_id: deliver
      worker_id: deliver-pf008-w1
      claim_revision: 1
      contract_revision: 5
      candidate_tree: 0c6ffc3e5456275311ed017e33bc930296ec920b
      committed_oid: 41593479d647fccf293bd091895e8a8450a1d4dd
      accepted_at: 2026-12-21T21:42:33.186Z
      need_proofs:
        separate-pure-and-batch-db-seams.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 141 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/writer/frontier_batch.rs:48 — new public callable `populate_temp_frontier`'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/prepare.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/mod.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/writer/graph_persistence.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers.rs'' (7 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/semantic_context/preparation.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers.rs'' (7 shared commits/callees)'
            execution_digest_salt: index_generation=3382a04151ec366372ff8d07fea804276f69f5018b9a5a5c046da7ec95a0de29;live_files_digest=ada9f8104810e0e7c3641c7fcbbe4c94ec469f57b2f69df708bc8c5d01f0e4e4
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Pure CPU preparation, batch sinks, and wave-batched frontier loaders live in dedicated domain modules rather than broad wildcard suppressions.'
          verified: []
  rollup:
    verified_invariants:
      applicable:
      - 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: Delta frontier identity/provider lookups and tombstone cleanup persistence execute in batched queries or a single transaction outside item loops.'
      - 'INV-SINGLE-OWNER: Inbound test discovery batching lives in one canonical `CodeMapReader::tests_inbound_batch` method shared by `context.rs` and `seam.rs`.'
      - 'INV-SCORE-AXIS-HONEST-COVERAGE: Unconfigured score axes never inflate `overall_score` with vacuous `100.0 / full` scores.'
      - 'INV-TELEMETRY-LOG-BOUNDED: Debug command logs obey deterministic retention and byte-size bounds alongside `.acdd/run/*` trace pruning.'
      - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Pure CPU preparation, batch sinks, and wave-batched frontier loaders live in dedicated domain modules rather than broad wildcard suppressions.'
      - 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: `PERF-NO-IO-IN-LOOP` enforces `severity: error` workspace-wide with 0 errors, 0 warnings, and exactly 6 narrow irreducible baseline entries.'
      verified: []
    decisions:
    - 'PF-008 Architectural Decision: Baseline = 29 PERF-NO-IO-IN-LOOP warnings (0 errors): 8 real N+1/trivial-loop sites, 15 pure-CPU/build/batch-sink/wave-BFS seam sites, 6 irreducible loops. DAG: Wave 0 (strictly file-disjoint: batch-delta-and-state-io, batch-reader-and-bridge-queries, score-perf-coverage-and-debug-log-retention) -> Wave 1 (separate-pure-and-batch-db-seams) -> Wave 2 (promote-no-io-in-loop-to-error). Key seam decisions: (1) Place new wave-batched frontier loaders in db/writer/frontier_batch.rs (keeping pipeline_session.rs at 900/1000 LOC) and update invalidation.rs::module_exposes_provider_contract to pure preloaded evaluation so no phantom_tested dead code remains; (2) Add StateTx::mark_tombstones_cleaned in crates/acdd-state/src/store/traits.rs + SqliteTx single-tx batch; (3) Widen Task 2 facade scope to db/facade/ so batch CodeMapReader facades (snippets_batch, resolve_symbol_defining_paths_batch, tests_inbound_batch) keep codemap.rs under 1000 prod LOC (currently 928); (4) Keep score.rs under 1000 prod LOC (currently 974) with ~15-line PERF-* evaluated-rule check setting AxisCoverage::Unavailable; prune .acdd/command-log-debug--*.jsonl in src/telemetry.rs under retain_traces/max_retained_trace_mib caps; (5) Spec owners/scopes synced via acdd sync for traits.rs, invalidation.rs, pipeline/tests.rs, db/facade/, analyze_modes.rs, and telemetry_spans.rs (disjoint from Task 1 delta_rollback.rs).'
    - 'Requesting approved_max_net_loc: 420 for task:batch-reader-and-bridge-queries (currently 414 / 350, +64 net LOC). Genuine O(1) json_each batched SQL in db/reader/batch.rs + wave-batched BFS + canonical source_preview reuse (zero duplicated slicing, 100% parity) + all 5 callsite updates passed acdd verify (exit_code=0, lint.lint 0 warnings across 139 rules, execution_digest=393484630c47ad5d181727f537bfd06960174013fb21ed839d9af46391b8b458).'
    - '{"approved_max_net_loc":420,"reason":"R2 remediation of #2768 replaced facade loops with genuine batched SQL in db/reader/batch.rs (file_digests, resolve_batch_nodes, load_snippets_batch, wave-batched tests_inbound_batch) plus constant-SQL proof test; lint 0/0 and acdd verify passed at net_loc=414."}'
    - 'Requesting approved_max_net_loc: 540 for task:batch-reader-and-bridge-queries (currently 532 / 420 approved, +112 net LOC). R3 remediation of #2778 added preload_previous_end_lines (single json_each query) + SnippetSourceBatch (preloads file_digests + prev_ends, reuses VerifiedSourceCache::read_with_digest and pure source_preview_with_previous, cognitive complexity <20) + source=true constant-SQL test (n1 == n2 == n4). acdd verify passed (exit_code=0, lint.lint 0 warnings across 139 rules, execution_digest=fe9184a67fb78acd93cfdda5c361dda537d06301c1a2596f648a234818d4352c).'
    - '{"approved_max_net_loc":540,"reason":"R3 remediation of #2778 preloaded file_digests + prev_ends (SnippetSourceBatch) and extracted pure source_preview_with_previous so source-on snippets_batch is strictly O(1) SQL (sn2 == sn1 && sn4 == sn1 verified); lint 0/0 and acdd verify passed at net_loc=532."}'
    - 'Requesting approved_max_net_loc: 300 for task:separate-pure-and-batch-db-seams (currently net_loc=276 / max_net_loc=250, +26 net LOC). Overrun comes strictly from R2+R3 review-required genuine json_each batching: query_named_domain_owners (#2784), reference_outlines (#2784), and resolve_batch_nodes_checked path:symbol + missing-selector batching with typed error propagation (#2787). acdd verify passed (exit_code=0, lint.lint 0 warnings across 141 rules, PERF-NO-IO-IN-LOOP exact 6/29, duplicates/dead_tails 0/0).'
    - '{"approved_max_net_loc":300,"reason":"Round 3 resolve_batch_nodes_checked + custom_db_comparison eval fixture addressing #2787 and #2786 (+22 net LOC)."}'
    - |-
      Supervisor Architectural Decision (resolving #2786, #2787, #2790, #2792):
      1. Keep resolve_batch_nodes_checked returning Result<Vec<Result<BatchNodeHit, String>>> so non-SelectorError SQLite failures propagate in CodeMapReader::reference_outlines (#2786 item 1, #2787 error propagation).
      2. Restore INV-SINGLE-OWNER and 1:1 selector parity in crates/acdd-index/src/db/reader/batch.rs: revert the downstream rsplit_once(":") parser and the miss short-circuit (!t.is_empty() && !t.ends_with(".md") && !t.contains("#")). Pass raw (i, sel.trim(), path.unwrap_or("")) to the json_each exact-match fast path (rank 0 id, rank 1 module path, rank 2 name/qualname), restore the acceptance guard `best.len() == 1 && (best_rank == 0 || !sel.contains(":"))`, and route all misses, complex selectors (Type::method, path:line, ./path, file://, suffix paths, kind prefixes, imported symbols), and ambiguous ties directly to the single canonical owner `select_detail_with_path(conn, sel, path, Detail::Compact)` (mapping SelectorError -> Err(msg), propagating all other Err).
      3. Scope ruling on #2787/#2792 fallback SQL: accept `select_detail_with_path` as the bounded canonical fallback (consistent with Wave 0 batch-reader-and-bridge-queries). Do NOT reimplement selectors.rs grammar/disambiguation in batch.rs or rewrite selectors.rs in PF-008; defer any set-oriented selectors.rs batch engine as a separate follow-up.
      4. Tests: keep bounded-query + DB-error-propagation coverage for reference_outlines and add parity rows in tests/core/ asserting resolve_batch_nodes_checked matches select_detail_with_path for exact persisted ID (rs:path:line:sym), Type::method, path:line, ./path, path-suffix, ambiguous plain name, and genuine miss.
      5. Budget: reverting ad-hoc parsing reduces net LOC; existing approved_max_net_loc=300 (#2789) remains sufficient (no increase needed). Docs line 343 remains handed off to Wave 2 (#2785); AstCombinator sibling ordering remains deferred (#2791).
    deferred_findings:
    - 'PF-008 blueprint review (non-blocking notes): (1) db/writer/ has 13 entries; adding prepare.rs + frontier_batch.rs lands exactly at the arch.design_depth.wide_directory ceiling (15) — builders of Task 1/4 must not add any third new file there. (2) Excluding db/writer/frontier_batch.rs in PERF-NO-IO-IN-LOOP to.exclude_paths (spec AC-3 B4) means a future per-item (non-wave) call into a frontier_batch loader would not be flagged; acceptable since loaders are batch-shaped, revisit if lint gains per-symbol batch annotations. (3) Task 1 consumers list store/memory.rs as a StateTx implementor; only SqliteTx implements StateTx today — no scope impact. (4) AxisBucket::set_unavailable is cfg(not(feature=lint)); Task 3 must ungate it rather than add a parallel setter.'
    - 'Non-blocking arch notes (score-perf-coverage-and-debug-log-retention): (1) docs co-evolution for terminal doc scan: docs/reference/configuration.md#retain_traces should state it also caps .acdd/command-log-debug--*.jsonl count (byte cap = 128 MiB default), and docs/reference/acdd.md should note Performance axis reports coverage unavailable (weight excluded) when 0 PERF-* rules are evaluated. (2) score.rs perf_evaluated re-tests the ''PERF-'' prefix; classify_rule(&r.id) == ScoreAxisId::Performance would keep one owner. (3) write_entry_sync reloads acdd.yaml per debug write though callers (src/cli/mod.rs, gated by adapter.debug) already hold adapter.retain_traces; prepare_debug_log still hardcodes the command-log-debug-- literal instead of DEBUG_LOG_PREFIX/SUFFIX.'
    - 'Arch R2 non-blocking follow-ups: (1) context_facade.rs reference_outlines now maps every resolve_batch_nodes Err (incl. SQLite I/O errors) to {unresolved:true}; previously only SelectorError did, other errors propagated. The cause is the canonical batch.rs resolve_batch_nodes returning String errors and dropping prepare/query failures, which already affects its other 4 callers. Fix it in that owner with a typed error. (2) ARCH-NO-DOUBLE-BEGIN-DEFERRED: the rollback/Some($CONN) exemptions match anywhere in the block, and ''let mut conn'' bindings are not matched. (3) ARCH-WORKTREE-DB-DEFAULT-CHECK accepts any $DB==$DEFAULT guard without tying $DEFAULT to resolve_code_db_path. (4) frontier_batch.rs populate_temp_frontier_conn is a single-caller helper and could be inlined; populate_temp_frontier is pub while its siblings are pub(crate). (5) to.exclude_paths hook_facts.rs/codemap_handle.rs suppress only pure intra-file targets today, but they would hide future DB calls in those files.'
    - 'PF-008 R3: sibling precedes/follows ordering is outside the YAML rule task. ARCH-NO-DOUBLE-BEGIN-DEFERRED cannot distinguish rollback before begin from rollback after begin with its current same-block pattern. ARCH-WORKTREE-DB-DEFAULT-CHECK likewise cannot establish that the sibling early-return check precedes routing. Both rules have zero live violations. Preserve the ordering follow-up for the AST engine; no review rejection is based on this limitation.'
    - 'Non-blocking (C) wording: docs/architecture/performance.md says pure-CPU and batch-sink DB submodules "stay explicitly excluded from to.exclude_paths". Those modules (prepare.rs, ingest.rs, payload_store.rs, frontier_batch.rs, and the other pure helpers) are listed in to.exclude_paths. Rule YAML is unchanged except severity warn->error, so enforcement is not weakened. No AC-4 breach.'
    - 'Non-blocking (C) from integration_review: (1) CodeMapReader::resolve_symbol_defining_paths_batch (crates/acdd-index/src/db/facade/batch_facade.rs) keeps unused root and _opts params (let _ = root;) — drop them in a follow-up API tidy. (2) src/telemetry.rs write_entry_sync now calls load_adapter + read_dir(.acdd) on every debug log write; bounded per CLI command (not a loop), but could cache retain_traces once per process if command-log volume grows.'
  metrics_summary:
    decisions_count: 8
    deferred_findings_count: 6
    failed_traces: 4
    passed_traces: 31
    task_receipts_count: 5
    tasks_cancelled: 0
    tasks_completed: 5
    tasks_total: 5
    total_claims: 51
    total_review_cycles: 3
    total_traces: 41
---

# PF-008: Eliminate `PERF-NO-IO-IN-LOOP` N+1 sites, promote rule to `error`, fix Performance score coverage, and cap debug log retention

Closes all 29/29 `PERF-NO-IO-IN-LOOP` warnings in `contextunity-acdd` structurally (batching 8 real N+1 / trivial-loop sites, separating 15 pure CPU / build / batch-sink / wave-BFS seams, and narrowly documenting 6 irreducible loops before promoting `PERF-NO-IO-IN-LOOP` to `severity: error`) alongside two cross-repository performance and operational hygiene defects uncovered by the 6-repo audit (`ScoreAxisId::Performance` reporting fake `100.0 / full` without `PERF-*` rules, and unbounded `.acdd/command-log-debug--*.jsonl` growth under `DEBUG: true`).

## Tasks in this milestone

### task: batch-delta-and-state-io

```yaml
task_ref: batch-delta-and-state-io
target: Batch the 3 real N+1 SQLite I/O sites in delta frontier resolution (`delta_frontiers.rs:400,543`) and tombstone cleanup (`cleanup.rs:180`) so per-item loops perform zero row-by-row DB queries
scope:
- crates/acdd-index/src/pipeline/delta_frontiers.rs
- crates/acdd-index/src/pipeline/invalidation.rs
- crates/acdd-index/src/pipeline/tests.rs
- crates/acdd-index/src/db/writer/
- crates/acdd-state/src/usecases/lifecycle/cleanup.rs
- crates/acdd-state/src/store/
- crates/acdd-state/tests/state_integration/
- tests/core/delta_rollback.rs
tags:
- default
invariants:
- 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: Delta frontier identity/provider lookups and tombstone cleanup persistence execute in batched queries or a single transaction outside item loops.'
acceptance_criteria:
- 'AC-1: `delta_frontiers.rs:400` (`collect_changed_resolution_names`) uses batched `load_previous_module_identities`; `delta_frontiers.rs:543` (`expand_import_frontier`) uses wave-batched `local_facts` and `import_edges` lookups instead of per-module `module_exposes_provider_contract`; and `cleanup.rs:180` (`cleanup_tombstone`) persists via a single-transaction `mark_tombstones_cleaned` batch.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: batch-delta-frontier-identities-and-providers
  title: Replace per-path load_previous_module_identity and per-module module_exposes_provider_contract with batched DB lookups in delta_frontiers.rs
  status: completed
  evidence: 'Candidate tree edc76707: delta_frontiers.rs:400 collect_changed_resolution_names calls batched writer/frontier_batch.rs load_previous_module_identities; expand_import_frontier loads local_facts/import_edges per wave and passes them to pure module_exposes_provider_contract (no per-module DB query). Build gate completed (builder-pf008-delta-io-r1); impl_review and arch_review completed on edc76707.'
- subtask_ref: batch-tombstone-cleanup-transaction
  title: Replace per-tombstone mark_tombstone_cleaned calls in cleanup.rs with a single-transaction mark_tombstones_cleaned batch
  status: completed
  evidence: 'Candidate tree edc76707: cleanup.rs cleanup path collects cleaned run ids and persists once via exec_tx_with(tx.mark_tombstones_cleaned) (traits.rs:240, sqlite/tx.rs:741); covered by state_integration harness_meta mark_tombstones_cleaned_batches_dedupes_and_rejects_missing_rows. Build, impl_review, arch_review completed on edc76707.'
receipt:
  run_id: PF-008-no-io-in-loop-20261221192155-772473-1
  node_cursor: root:batch-delta-and-state-io.deliver
  gate_id: deliver
  worker_id: deliver-pf008-delta-io
  claim_revision: 1
  contract_revision: 1
  candidate_tree: edc76707ebc756effac0d3c8abc628cce516cac3
  committed_oid: ed787430dcb85ae24707751d3dcb28ff2716eef9
  accepted_at: 2026-12-21T20:01:55.625Z
  need_proofs:
    batch-delta-and-state-io.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (5 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/frontier_batch.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/store/traits.rs:240 — new public callable `mark_tombstones_cleaned`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/mod.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/profile/docs_lifecycle_and_blueprint.rs'' relates to ''crates/acdd-state/tests/state_integration/harness_meta.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/store/sqlite/tx_run_rows.rs'' relates to ''crates/acdd-state/src/store/sqlite/tx.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=2caeef3f262825a23c4b50b6eafb62244287d168d82db91fea3f45af50aa7088;live_files_digest=ccf6e516e3d2d4edcc69ae9fb7fb9306ccab8865fcc5e9d6ea34649959c86922
  rollup:
    verified_invariants:
      applicable:
      - 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: Delta frontier identity/provider lookups and tombstone cleanup persistence execute in batched queries or a single transaction outside item loops.'
      verified: []
```

### task: batch-reader-and-bridge-queries

```yaml
task_ref: batch-reader-and-bridge-queries
target: Eliminate the 5 real N+1 and trivial-loop query sites across `shields.rs:295`, `claims.rs:146`, `context.rs:53`, `seam.rs:621`, and `worktree_db.rs:102` using shared batched `CodeMapReader` seams (`INV-SINGLE-OWNER`)
scope:
- crates/acdd-index/src/reader/shields.rs
- crates/acdd-index/src/db/reader/
- crates/acdd-index/src/db/facade/
- src/state_bridge/code_domain/claims.rs
- src/state_bridge/code_domain/context.rs
- src/state_bridge/code_domain/seam.rs
- src/state_bridge/worktree_db.rs
- tests/mcp/
extended_scope:
- path: crates/acdd-index/src/db/symbols/preview.rs
  reason: Expose existing canonical source_preview as pub(crate) so load_snippets_batch reuses it per INV-SINGLE-OWNER instead of duplicating snippet slicing
- path: crates/acdd-index/src/db/symbols/mod.rs
  reason: Re-export canonical source_preview as pub(crate) for batch.rs per INV-SINGLE-OWNER
tags:
- default
invariants:
- 'INV-SINGLE-OWNER: Inbound test discovery batching lives in one canonical `CodeMapReader::tests_inbound_batch` method shared by `context.rs` and `seam.rs`.'
acceptance_criteria:
- 'AC-2: `shields.rs:295` preloads via `snippets_batch`; `claims.rs:146` uses `resolve_symbol_defining_paths_batch` plus batched `file_digests`; `context.rs:53` and `seam.rs:621` share `CodeMapReader::tests_inbound_batch`; and `worktree_db.rs:102` unrolls the 2-element `[wt_candidate, primary_candidate]` fallback without a loop.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: batch-snippets-and-claim-paths
  title: Add snippets_batch in shields.rs and resolve_symbol_defining_paths_batch + batched file_digests in claims.rs
  status: completed
  evidence: 'Candidate tree ad4581f3 (build completed, impl_review+arch_review completed): shields.rs:279 preloads via CodeMapReader::snippets_batch (batch::load_snippets_batch reusing canonical symbols::preview::source_preview); claims.rs:148 uses resolve_symbol_defining_paths_batch and claims.rs:123/157 batched file_digests (db/reader/batch.rs + facade/batch_facade.rs).'
- subtask_ref: shared-tests-inbound-batch-and-worktree-unroll
  title: Add canonical CodeMapReader::tests_inbound_batch for context.rs and seam.rs and unroll the 2-candidate fallback in worktree_db.rs
  status: completed
  evidence: 'Candidate tree ad4581f3 (build completed, impl_review+arch_review completed): canonical CodeMapReader::tests_inbound_batch (db/reader/batch.rs:351, facade/batch_facade.rs:91) shared by context.rs:54 and seam.rs:619; worktree_db.rs unrolls [wt_candidate, primary_candidate] loop into try_open(wt).or_else(try_open(primary)).'
receipt:
  run_id: PF-008-no-io-in-loop-20261221192155-772473-1
  node_cursor: root:batch-reader-and-bridge-queries.deliver
  gate_id: deliver
  worker_id: deliver-pf008-reader
  claim_revision: 1
  contract_revision: 3
  candidate_tree: ad4581f3a655ab23ac0e06895badc9bd54bfbb70
  committed_oid: 71453b93dfec75e1ca63d457b655275b3f32ac8d
  accepted_at: 2026-12-21T20:49:59.334Z
  need_proofs:
    batch-reader-and-bridge-queries.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/facade/batch_facade.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/batch_facade.rs:19 — new public callable `file_digests`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/batch_facade.rs:73 — new public callable `resolve_symbol_defining_paths_batch`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/batch_facade.rs:91 — new public callable `tests_inbound_batch`'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/reader/batch.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''src/state_bridge/code_domain/signature_scope.rs'' relates to ''src/state_bridge/code_domain/context.rs'' (16 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/state_bridge/lint_domain/check.rs'' relates to ''src/state_bridge/worktree_db.rs'' (16 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/state_bridge/services.rs'' relates to ''src/state_bridge/worktree_db.rs'' (13 shared commits/callees)'
        execution_digest_salt: index_generation=1a2c47cf761890ec40fa739c23096843c32f8b47d57a0141079292d4e2b662a5;live_files_digest=ee7f972575fd22cee49d53a969464795f152d075e9484cd8f984322bf6039b7b
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SINGLE-OWNER: Inbound test discovery batching lives in one canonical `CodeMapReader::tests_inbound_batch` method shared by `context.rs` and `seam.rs`.'
      verified: []
```

### task: score-perf-coverage-and-debug-log-retention

```yaml
task_ref: score-perf-coverage-and-debug-log-retention
target: 'Report `coverage: "unavailable"` (excluding weight) for `ScoreAxisId::Performance` when 0 `PERF-*` rules are evaluated, and enforce retention/size pruning on `.acdd/command-log-debug--*.jsonl` in `src/telemetry.rs`'
scope:
- crates/acdd-index/src/db/analyze/score.rs
- src/telemetry.rs
- tests/acdd/
- tests/core/telemetry_spans.rs
- tests/query_context/diagnostics_and_source/analyze_modes.rs
- docs/reference/acdd.md
extended_scope:
- path: crates/acdd-index/src/db/lint/mod.rs
  reason: Expose evaluated_rule_ids on LintReport so score.rs tracks clean indexed PERF-* doc rules without duplicating load_all_rules
tags:
- default
invariants:
- 'INV-SCORE-AXIS-HONEST-COVERAGE: Unconfigured score axes never inflate `overall_score` with vacuous `100.0 / full` scores.'
- 'INV-TELEMETRY-LOG-BOUNDED: Debug command logs obey deterministic retention and byte-size bounds alongside `.acdd/run/*` trace pruning.'
acceptance_criteria:
- 'AC-5: Repositories with 0 evaluated `PERF-*` rules report `ScoreAxisId::Performance` with `coverage: "unavailable"` and omit its weight from `overall_score`; `src/telemetry.rs` prunes old/oversized `.acdd/command-log-debug--*.jsonl` files under `retain_traces` / `max_retained_trace_mib` bounds with unit/integration coverage.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: honest-performance-axis-coverage
  title: 'Return coverage: unavailable and renormalize weights when zero PERF-* rules are evaluated in score.rs'
  status: completed
  evidence: score.rs marks ScoreAxisId::Performance unavailable ('no PERF-* rules evaluated') when LintReport.evaluated_rule_ids (lint/mod.rs, extended scope) contains no PERF-* id, excluding its weight from overall_score; covered in tests/query_context/diagnostics_and_source/analyze_modes.rs; build + impl_review + arch_review completed at candidate tree 459484b5.
- subtask_ref: debug-command-log-retention-pruning
  title: Add bounded retention and total-size pruning for .acdd/command-log-debug--*.jsonl in src/telemetry.rs
  status: completed
  evidence: src/telemetry.rs adds select_debug_logs_to_prune/decide_active_log_action/prune_old_debug_logs enforcing retain_traces count and max_retained_trace_mib byte caps on .acdd/command-log-debug--*.jsonl, with unit test select_debug_logs_to_prune_enforces_count_and_byte_caps and integration coverage in tests/core/telemetry_spans.rs; build + impl_review + arch_review completed at candidate tree 459484b5.
receipt:
  run_id: PF-008-no-io-in-loop-20261221192155-772473-1
  node_cursor: root:score-perf-coverage-and-debug-log-retention.deliver
  gate_id: deliver
  worker_id: deliver-pf008-score
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 459484b54f437ab2b67fe0563aa1e1d5b275ace9
  committed_oid: 491072d5e3dd6e1fcb74525183fc0ec5090c7ccf
  accepted_at: 2026-12-21T20:19:31.278Z
  need_proofs:
    score-perf-coverage-and-debug-log-retention.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/eval.rs'' relates to ''crates/acdd-index/src/db/lint/mod.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax.rs'' relates to ''crates/acdd-index/src/db/lint/mod.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/catalog/rules.rs'' relates to ''crates/acdd-index/src/db/lint/mod.rs'' (7 shared commits/callees)'
        execution_digest_salt: index_generation=42b38f452c1fbca182c090797f5543544c30cbb4f0da06a4ef8d870967d8c6d3;live_files_digest=6ae06749bfb2dc37b858de866f3b1018b7787d7f8cf0b6870feb0277023b8e65
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SCORE-AXIS-HONEST-COVERAGE: Unconfigured score axes never inflate `overall_score` with vacuous `100.0 / full` scores.'
      - 'INV-TELEMETRY-LOG-BOUNDED: Debug command logs obey deterministic retention and byte-size bounds alongside `.acdd/run/*` trace pruning.'
      verified: []
```

### task: separate-pure-and-batch-db-seams

```yaml
task_ref: separate-pure-and-batch-db-seams
target: Separate the 15 false-positive / overbroad `PERF-NO-IO-IN-LOOP` sites across pure CPU helpers (`cold_extraction.rs`), build scripts (`build.rs`/`build_vocabularies.rs`), batch sinks (`staging.rs`), and wave-batched frontier modules (`delta_frontiers.rs`/`delta_hydration.rs`) into explicit module seams and tighten `.acdd/lint/rules.yaml`
scope:
- crates/acdd-index/src/pipeline/cold_extraction.rs
- crates/acdd-index/src/pipeline/staging.rs
- crates/acdd-index/src/pipeline/delta_frontiers.rs
- crates/acdd-index/src/pipeline/delta_hydration.rs
- crates/acdd-index/src/db/writer/
- .acdd/lint/rules.yaml
- tests/core/
extended_scope:
- path: crates/acdd-index/src/db/facade/codemap.rs
  reason: 'Hoist let conn = self.conn(); before loop in external_caller_rows to eliminate PERF-NO-IO-IN-LOOP false positive after closing #2768 blind spot'
- path: crates/acdd-index/src/db/facade/context_facade.rs
  reason: 'Hoist let conn = self.conn(); before loop in reference_outlines to eliminate PERF-NO-IO-IN-LOOP false positive after closing #2768 blind spot'
- path: crates/acdd-index/src/pipeline/invalidation.rs
  reason: Unify populate_temp_text_frontier into single PipelineDbSession::populate_temp_frontier method to deepen frontier_batch.rs below shallow_module threshold
- path: crates/acdd-index/src/db/reader/batch.rs
  reason: 'Batch path-qualified and missing selectors in resolve_batch_nodes and preserve non-SelectorError failures for reference_outlines (#2787 #1)'
depends_on:
- batch-delta-and-state-io
- batch-reader-and-bridge-queries
tags:
- default
invariants:
- 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Pure CPU preparation, batch sinks, and wave-batched frontier loaders live in dedicated domain modules rather than broad wildcard suppressions.'
acceptance_criteria:
- 'AC-3: (B1) `cold_extraction.rs:186,311,314,317` pure helpers (`local_facts_leaf`, `prepare_catalog_storage_with_facts`) move to `db/writer/prepare.rs` with `prepare.rs` + `db/reader/linked_facts.rs` in `to.exclude_paths`; (B2) `**/build.rs` and `crates/acdd-index/build_*.rs` are excluded in `from.exclude_paths` (`build.rs:250`, `build_vocabularies.rs:160`); (B3) `staging.rs:61,63,65` (`MultiValueBatch::push`, `PayloadStore::stage_prepared`) are cleanly separated via `db/writer/ingest.rs` + `db/writer/payload_store.rs` exclusion or `db/writer/staging.rs`; (B4) `delta_frontiers.rs:533,710,755` and `delta_hydration.rs:86,108,112` wave-batched helpers move to `db/writer/frontier_batch.rs` excluded in `to.exclude_paths`; and (B5) narrow `PERF-NO-IO-IN-LOOP` `from.exclude_paths` so `crates/acdd-index/src/db/facade/**` stays checked (closing the #2768 blind spot), and add `ARCH-WORKTREE-DB-DEFAULT-CHECK` and `ARCH-NO-DOUBLE-BEGIN-DEFERRED` rules in `.acdd/lint/rules.yaml` with pass/fail examples.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: extract-pure-prepare-and-frontier-batch-modules
  title: Extract pure CPU helpers to db/writer/prepare.rs and wave-batched frontier loaders to db/writer/frontier_batch.rs
  status: completed
  evidence: 'Candidate tree 0c6ffc3e (impl_review + arch_review accepted): pure CPU helpers live in crates/acdd-index/src/db/writer/prepare.rs (cold_extraction.rs delegates); wave-batched frontier loaders consolidated in crates/acdd-index/src/db/writer/frontier_batch.rs (delta_frontiers.rs/delta_hydration.rs/invalidation.rs call PipelineDbSession frontier seam).'
- subtask_ref: tighten-no-io-in-loop-rule-seams
  title: Exclude build scripts, prepare.rs, linked_facts.rs, batch sinks (ingest.rs/payload_store.rs), and frontier_batch.rs in .acdd/lint/rules.yaml
  status: completed
  evidence: 'Candidate tree 0c6ffc3e (impl_review + arch_review accepted): .acdd/lint/rules.yaml PERF-NO-IO-IN-LOOP from.exclude_paths adds **/build.rs + crates/acdd-index/build_*.rs and no longer excludes db/facade/** (only facade/overlay.rs); to.exclude_paths adds writer/prepare.rs, reader/linked_facts.rs, writer/ingest.rs, writer/payload_store.rs, writer/frontier_batch.rs; ARCH-WORKTREE-DB-DEFAULT-CHECK and ARCH-NO-DOUBLE-BEGIN-DEFERRED rules added.'
receipt:
  run_id: PF-008-no-io-in-loop-20261221192155-772473-1
  node_cursor: root:separate-pure-and-batch-db-seams.deliver
  gate_id: deliver
  worker_id: deliver-pf008-w1
  claim_revision: 1
  contract_revision: 5
  candidate_tree: 0c6ffc3e5456275311ed017e33bc930296ec920b
  committed_oid: 41593479d647fccf293bd091895e8a8450a1d4dd
  accepted_at: 2026-12-21T21:42:33.186Z
  need_proofs:
    separate-pure-and-batch-db-seams.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 141 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/writer/frontier_batch.rs:48 — new public callable `populate_temp_frontier`'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/prepare.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/mod.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/writer/graph_persistence.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers.rs'' (7 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/semantic_context/preparation.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers.rs'' (7 shared commits/callees)'
        execution_digest_salt: index_generation=3382a04151ec366372ff8d07fea804276f69f5018b9a5a5c046da7ec95a0de29;live_files_digest=ada9f8104810e0e7c3641c7fcbbe4c94ec469f57b2f69df708bc8c5d01f0e4e4
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Pure CPU preparation, batch sinks, and wave-batched frontier loaders live in dedicated domain modules rather than broad wildcard suppressions.'
      verified: []
```

### task: promote-no-io-in-loop-to-error

```yaml
task_ref: promote-no-io-in-loop-to-error
target: 'Record the 6 irreducible `PERF-NO-IO-IN-LOOP` loops in `.acdd/lint/allow.yaml` with narrow symbol-scoped justifications and promote `PERF-NO-IO-IN-LOOP` to `severity: error`'
scope:
- .acdd/lint/rules.yaml
- .acdd/lint/allow.yaml
- docs/architecture/performance.md
depends_on:
- batch-delta-and-state-io
- batch-reader-and-bridge-queries
- separate-pure-and-batch-db-seams
- score-perf-coverage-and-debug-log-retention
tags:
- default
invariants:
- 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: `PERF-NO-IO-IN-LOOP` enforces `severity: error` workspace-wide with 0 errors, 0 warnings, and exactly 6 narrow irreducible baseline entries.'
acceptance_criteria:
- 'AC-4: `.acdd/lint/allow.yaml` documents strictly the 6 irreducible sites (`src/mcp/server/admission.rs:222,228` bounded CAS retry `0..5`, `crates/acdd-state/src/usecases/run.rs:360` `drive_task_gates` sequential state machine, `crates/acdd-core/src/platform/sys.rs:154` cgroup v2 sysfs probe, `src/cli/reload.rs:45` filtered `/proc/<pid>/cmdline`, and `crates/acdd-core/src/git/mod.rs:155` `verify_owned_worktree_registration`), `PERF-NO-IO-IN-LOOP` runs at `severity: error`, and `acdd lint --categories all` passes with 0 errors and 0 warnings.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: allowlist-six-irreducible-loops-and-promote-rule
  title: 'Add 6 narrow justified allow.yaml entries, promote PERF-NO-IO-IN-LOOP to severity: error in rules.yaml, and document the policy in docs/architecture/performance.md'
  status: completed
  evidence: 'rules.yaml PERF-NO-IO-IN-LOOP severity: error; allow.yaml has 6 narrow entries; performance.md documents policy; acdd lint --categories all: 0 errors, 0 warnings (141 rules)'
receipt:
  run_id: PF-008-no-io-in-loop-20261221192155-772473-1
  node_cursor: root:promote-no-io-in-loop-to-error.deliver
  gate_id: deliver
  worker_id: deliver-pf008-w2
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 17656a214031dfd249792767b1eabbfbb249e84c
  committed_oid: ad59212bf087b1aec98c5a59d9ea05da44e37f7a
  accepted_at: 2026-12-21T21:55:19.428Z
  need_proofs:
    promote-no-io-in-loop-to-error.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 141 rule(s) evaluated)
        diagnostics: []
        execution_digest_salt: index_generation=7ebf616d915f0ffa2a704bbf35c997e73f66d6564f11a5dab57f93fe5f48e116;live_files_digest=bfed5aec972d3e3b597be2721d49d79d7ccaf0ae307a7c142956c0c982f109e8
  rollup:
    verified_invariants:
      applicable:
      - 'INV-NO-IO-IN-LOOP-ZERO-WARNINGS: `PERF-NO-IO-IN-LOOP` enforces `severity: error` workspace-wide with 0 errors, 0 warnings, and exactly 6 narrow irreducible baseline entries.'
      verified: []
```
