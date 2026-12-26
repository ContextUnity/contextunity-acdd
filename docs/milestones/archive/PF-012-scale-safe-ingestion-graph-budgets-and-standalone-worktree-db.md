---
id: PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db
title: Scale-safe ingestion, graph budgets, standalone worktree --db bypass, and live-corpus verification
spec: contract
status: completed
depends_on: []
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/config/
- crates/acdd-core/src/contracts/facts.rs
- crates/acdd-core/src/contracts/limits.rs
- crates/acdd-core/src/file_roles.rs
- crates/acdd-core/src/path_policy.rs
- crates/acdd-index/src/scanner/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/docs/
- crates/acdd-index/src/db/facade/
- crates/acdd-index/src/db/analyze/
- crates/acdd-index/src/db/lint/
- crates/acdd-index/src/db/writer/
- crates/acdd-index/src/db/reader/
- crates/acdd-index/src/db/source.rs
- crates/acdd-index/src/db/symbols/search/mod.rs
- crates/acdd-index/src/db/test_scope.rs
- crates/acdd-index/src/db/traversal/change_impact/snapshot.rs
- crates/acdd-index/src/db/traversal/duplicates/mod.rs
- src/cli/ctx.rs
- src/cli/dispatch_code.rs
- src/cli/docs_check.rs
- src/cli/mod.rs
- src/format/discovery/
- src/mcp/server/admission.rs
- src/mcp/server/types.rs
- src/mcp/tools/code_tools/mod.rs
- src/mcp/tools/dispatch.rs
- src/mcp/tools/state_tools.rs
- src/state_bridge/lint_domain/check.rs
- src/state_bridge/services.rs
- src/state_bridge/worktree_db.rs
- scripts/
- tests/core/
- tests/framework_manifests/support/virtual_workspace.rs
- tests/query_context/
- tests/acdd/
- docs/reference/configuration.md
- docs/reference/cli.md
- docs/reference/mcp-tools.md
- docs/runbooks/limits-and-freshness.md
- ROADMAP.md
- docs/milestones/PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db.md
invariants:
- 'INV-ADMISSION-SINGLE-OWNER: One file-admission owner in `crates/acdd-index/src/scanner/` returns `Admit | Skip(AdmissionSkipReason)` (`Oversized`, `Unreadable`, `Binary`) across both cold and delta paths (deleting the three duplicated `max_file_bytes` hard-fail checks), persists a non-indexed `files.status` row surfaced in `code_map_overview`, and keeps `max_total_bytes` as a hard machine-protection stop.'
- 'INV-RESOLVED-ADAPTER-THREADED: `acdd --config <path> docs check` and `docs/links.rs` consume the already-resolved `Adapter` without reloading the checkout default `acdd.yaml`, and `scanner/traverse.rs` precompiles ignore globs once per walk (`CompiledGlob`) instead of recompiling per entry.'
- 'INV-BUDGET-DEGRADES-NOT-ABORTS: Large `CONFIG_DATA` files exceeding the per-file data fact budget keep their module node without inflating the graph (`syntax.fact_budget_exceeded`); content-shape heuristics classify minified bundles (`*.min.{js,css}` and extreme line density) as `FileRole::Generated` (overridable via `file_roles:`); PageRank collapses isolated zero-edge nodes into a closed-form scalar and degrades `acdd score` gracefully above the remaining cap; full-workspace lint slices `WorkspaceScan` per rule so any slow rule reports in `partial_rules` while remaining rules complete.'
- 'INV-STANDALONE-WORKTREE-DB-DIRECT: When `--db <path>` points to a valid standalone worktree `code-map.sqlite` (or the worktree owns a fresh standalone DB matching its `workspace_root`, `adapter.digest`, and `manifest_digest`), read-only query and lint open that DB directly without false `OVERLAY_POLICY_DRIFT`, while `<primary>/.acdd/overlays/*.sqlite` delta overlays remain strictly fail-closed.'
- 'INV-BUILD-PHASES-SUM: Build telemetry reports `link_wait_ms` alongside extraction, linking, and persistence phases so reported phases reconcile against `elapsed_ms`, and CI leak guards (`scripts/check-full-repo.sh`, `scripts/test-macos-ssh.sh`) monitor both `contextunity-test-*` and `acdd-*` temp prefixes.'
acceptance_criteria:
- 'AC-1: GIVEN a workspace containing a 6 MiB `translation-manifest.json` (`> max_file_bytes`) and a minified `three.min.js`, WHEN default `acdd build`, `acdd query overview`, and `acdd lint` run without custom `max_file_bytes`, THEN `acdd build` succeeds (recording `translation-manifest.json` as skipped and reporting skipped count/largest files in `overview`), `three.min.js` is classified as `FileRole::Generated` (overridable via `file_roles.production`), and `acdd --config alt.yaml docs check` honors `alt.yaml` `ignore:` patterns identically to `acdd.yaml`. Proof: scanner admission, generated shape, and docs-check tests.'
- 'AC-2: GIVEN a workspace with 100k+ `CONFIG_DATA` JSON keys (e.g. 50 locale files) and source files, WHEN indexed and evaluated by `acdd score` and `acdd lint --categories all`, THEN over-budget `CONFIG_DATA` files keep module nodes without 100k key bloat, PageRank collapses isolated nodes without aborting `acdd score`, source-reading lint rules (`production_paths` with shared reachability memoization so `test_without_production_path` avoids 37.7 s recomputation and stays out of `partial_rules`, and `cognitive`) iterate one role-filtered file set, and per-rule budgets route any single over-budget rule to `partial_rules` rather than aborting the whole lint run. Proof: data-budget, PageRank, and lint-budget tests.'
- 'AC-3: GIVEN a linked Git worktree adding a new `.acdd/frameworks/custom.yaml` pack and running `acdd -C <worktree> build`, WHEN `acdd -C <worktree> query overview --db <worktree>/.acdd/code-map.sqlite` and `acdd -C <worktree> lint --db <worktree>/.acdd/code-map.sqlite` run, THEN both succeed directly against the standalone worktree DB with 0 `OVERLAY_POLICY_DRIFT` errors, while delta overlay updates against a drifted primary index remain strictly fail-closed with `OVERLAY_POLICY_DRIFT`. Proof: worktree standalone `--db` integration test.'
- 'AC-4: GIVEN a cold `acdd build`, WHEN build timings and hotspot profiles are inspected, THEN `link_wait_ms` is reported and phase sums reconcile with `elapsed_ms` within tolerance, docs FTS and slow per-file extraction hotspots are profiled without weakening ADR 0008 sealing, AND `scripts/check-full-repo.sh` / `scripts/test-macos-ssh.sh` enforce `BEFORE == AFTER` on both `contextunity-test-*` and `acdd-*` prefixes inside isolated `TMPDIR`. Proof: telemetry reconciliation test, recorded profiling note, and CI script check.'
- 'AC-5: GIVEN the new shared live-corpus verification script and pin manifest covering 7 real repositories (`omarchy @ 28a6604f0537141304416775c67f97e2240bd0c8`, `mempalace @ 2b8b2a3199b35f569d161aab4f83e057a9d9c3b5`, `contextunity-erp @ 4a4ebc3c24dbb1c8c2a5741ab083da2f68aef3d1`, `grid-view-spec @ a302d404ef4b2c0ee08f6236e5199f976c831cef`, `contextunity @ 277308f2da6ad52cfc68d4e369b8eacd3cf28015`, `traverse-pim @ 0d8079b4d78211b199ab6d82124027822ab3bf71`, `contextunity-ext-commerce @ 3ac27a195bca5efea1c850930f0b7781506b159b`) plus `contextunity-acdd` self-check, WHEN executed via layout-preserving read-only `git archive` exports with manifest-embedded test configs (including Omarchy clean config) and explicit pass/fail diff, retained-defect, and tolerance rules, THEN Omarchy zero-config `acdd build`, `acdd score`, full-index `acdd lint --categories all`, and `--config docs check` succeed with zero `/tmp` leaks and `contextunity-acdd` stays at 0 findings. Proof: recorded live-corpus verification report and full workspace gates.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-26T08:41:44.473Z
  target_base: dev
  target_base_commit: 56cbef1a9df0d3d968ca0675cd391ba5614d8f96
  task_receipts:
    admission-outcomes-and-graceful-skip:
      run_id: PF-012-scale-safe-in-20261225233531-2168662-1
      node_cursor: root:admission-outcomes-and-graceful-skip.deliver
      gate_id: deliver
      worker_id: pf012-t3-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 1211dfc6a07ee42a22f19c4e10b55b0d0ff02ee5
      committed_oid: e079d67ab4c41097f3ec2820c4dc23418929d1f3
      accepted_at: 2026-12-26T03:59:21.556Z
      need_proofs:
        admission-outcomes-and-graceful-skip.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/facts.rs:190 — new public callable `skip_reason`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/facts.rs:211 — new public callable `into_status`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/codemap.rs:216 — new public callable `skipped_files`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/writer/pipeline_session.rs:65 — new public callable `skipped_files`'
            - '[edit_pulse.new_file] crates/acdd-index/src/scanner/admission.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/scanner/admission.rs:69 — new public callable `status`'
            - '[xray.cochange] untouched sibling ''src/state_bridge/services.rs'' relates to ''src/state_bridge/worktree_db.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/adapters/adapter_source_boundary.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/scope.rs'' relates to ''tests/core/fact_persistence.rs'' (12 shared commits/callees)'
            execution_digest_salt: index_generation=446a9f0764f09b258f70c39b613720f726060d094a5171a65ba1973107c60ecc;live_files_digest=8fd9b3cdabe4a0c28f594545a0dafcb03871ea64a4c9f3a667d6f5a8640a43fc
      rollup:
        verified_invariants:
          applicable:
          - 'INV-ADMISSION-SINGLE-OWNER: Both cold and delta paths call one scanner admission function; oversized files skip with recorded status (filtered cleanly from duplicates, score axes, lint/test readers, and freshness/Merkle verification) while `max_total_bytes` stays a hard stop.'
          verified: []
    content-shape-role-and-data-fact-budget:
      run_id: PF-012-scale-safe-in-20261225233531-2168662-1
      node_cursor: root:content-shape-role-and-data-fact-budget.deliver
      gate_id: deliver
      worker_id: pf012-t4-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 37037762bb85503d06516d2184ea197f81e8d4cb
      committed_oid: 79cf6fd4caaeff41b5672dedf74732988b5ad599
      accepted_at: 2026-12-26T04:52:23.144Z
      need_proofs:
        content-shape-role-and-data-fact-budget.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/types/mod.rs'' relates to ''crates/acdd-index/src/db/lint/syntax/mod.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/perf_io.rs'' relates to ''crates/acdd-index/src/db/lint/syntax/mod.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/design_depth/universal.rs'' relates to ''crates/acdd-index/src/db/lint/syntax/mod.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=22c7a108c508e464126d1a5ab61a61de14371cf5e933d61b769360c47523d626;live_files_digest=21b211d3d64d514b5bd6fdd3dc79656634d0bf06dcb2f44816696336a746797f
      rollup:
        verified_invariants:
          applicable:
          - 'INV-BUDGET-DEGRADES-NOT-ABORTS: Minified files classify as `FileRole::Generated` (overridable via `file_roles:`) and bulk `CONFIG_DATA` files above the per-file fact budget keep module nodes without key-node explosion.'
          verified: []
    graph-budget-degradation-and-telemetry:
      run_id: PF-012-scale-safe-in-20261225233531-2168662-1
      node_cursor: root:graph-budget-degradation-and-telemetry.deliver
      gate_id: deliver
      worker_id: pf012-t5-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 13921efa10d647ea6d5be81c3917fd0a0a261f08
      committed_oid: f101e40b7862f54b8a4a266fe2069e1b7f7fd8aa
      accepted_at: 2026-12-26T06:37:02.088Z
      need_proofs:
        graph-budget-degradation-and-telemetry.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/analyze/hotspots.rs:64 — new public callable `score_for`'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/scope.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/violation.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta.rs'' relates to ''crates/acdd-index/src/pipeline/cold.rs'' (14 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/eval.rs'' relates to ''crates/acdd-index/src/db/lint/mod.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs'' relates to ''crates/acdd-index/src/db/lint/syntax/cognitive.rs'' (10 shared commits/callees)'
            execution_digest_salt: index_generation=66772f093faf7e598c4f71b2a603931385786bf290dc5a11d15d9ec267827765;live_files_digest=0181d0cce4b3d2d3d9c31d0bfa5a7d68a97c0275b21385884ca8f7d543cca413
      rollup:
        verified_invariants:
          applicable:
          - 'INV-BUDGET-DEGRADES-NOT-ABORTS: PageRank never aborts `acdd score`, and a single slow lint rule degrades into `partial_rules` without timing out remaining rules.'
          - 'INV-BUILD-PHASES-SUM: Build stats expose `link_wait_ms` and reconcile against `elapsed_ms`; CI leak checks watch both `contextunity-test-*` and `acdd-*`.'
          verified: []
    live-corpus-gate-and-docs:
      run_id: PF-012-scale-safe-in-20261225233531-2168662-1
      node_cursor: root:live-corpus-gate-and-docs.deliver
      gate_id: deliver
      worker_id: pf012-t6-deliver-1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: d7e41656f7cc61bcd0f776c2dd58df8b5a7df120
      committed_oid: 4cf3eb10f7024d31f2ea92f12e28cdf821ca8cea
      accepted_at: 2026-12-26T08:03:14.991Z
      need_proofs:
        live-corpus-gate-and-docs.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] scripts/live-corpus/configs/omarchy.yaml:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] scripts/live-corpus/manifest.json:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] scripts/verify-live-corpus.sh:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] scripts/verify-live-corpus.sh:17 — new public callable `usage`'
            - '[edit_pulse.new_public_symbol] scripts/verify-live-corpus.sh:61 — new public callable `is_uint`'
            - '[edit_pulse.new_public_symbol] scripts/verify-live-corpus.sh:62 — new public callable `is_num`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/registry.rs'' relates to ''docs/reference/mcp-tools.md'' (7 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/commitment_integrity/state_boundaries/host_isolation_fences.rs'' relates to ''tests/core/reader_row_limits.rs'' (7 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/coverage_diagnostics.rs'' relates to ''tests/core/reader_row_limits.rs'' (7 shared commits/callees)'
            execution_digest_salt: index_generation=d182f55b14425d2059eb88ae1a503c0678273c3fc7ed76ada16a17cb8b952c57;live_files_digest=04e516044a8d9a89c63ba04a8405fa180c363ceede340a32b938f55e3d922a0d
      rollup:
        verified_invariants:
          applicable:
          - 'INV-ADMISSION-SINGLE-OWNER: Live-corpus verification exports pinned commits read-only via layout-preserving `git archive` into scoped temp directories with manifest-embedded configs, explicit pass/fail diff/tolerance rules, and `BEFORE == AFTER` cleanup.'
          verified: []
    resolved-adapter-threading-and-compiled-ignores:
      run_id: PF-012-scale-safe-in-20261225233531-2168662-1
      node_cursor: root:resolved-adapter-threading-and-compiled-ignores.deliver
      gate_id: deliver
      worker_id: pf012-t1-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: d09ce849d98731c4db2bba1ce16d818cf18ee57d
      committed_oid: 5894cef32aaca1443b8775235ac1d1e2fcced72e
      accepted_at: 2026-12-26T00:54:10.031Z
      need_proofs:
        resolved-adapter-threading-and-compiled-ignores.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/docs/links.rs:649 — new public callable `collect_link_errors_with_adapter`'
            - '[xray.cochange] untouched sibling ''src/state_bridge/services.rs'' relates to ''src/cli/mod.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/mcp/tools/dispatch.rs'' relates to ''src/cli/mod.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/scanner/mod.rs'' relates to ''crates/acdd-index/src/scanner/walk.rs'' (7 shared commits/callees)'
            execution_digest_salt: index_generation=71d06bfdf6e47efbfbbcc53a6f12c8fe93852295beb4397def289c3981978a8b;live_files_digest=7a25f2c64f21a0403aaac8a36544100aaaa30550817e850edf52009b60741c15
      rollup:
        verified_invariants:
          applicable:
          - 'INV-RESOLVED-ADAPTER-THREADED: `acdd --config <file> docs check` never reloads checkout default `acdd.yaml`; ignore globs compile once per walk.'
          verified: []
        review_summary: 'feat(PF-012): thread resolved Adapter into docs check and precompile walk ignore globs'
    standalone-worktree-db-overlay-bypass:
      run_id: PF-012-scale-safe-in-20261225233531-2168662-1
      node_cursor: root:standalone-worktree-db-overlay-bypass.deliver
      gate_id: deliver
      worker_id: pf012-t2-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: dcb2eb589e8e6e96a6ffdff0755093a90e80205e
      committed_oid: 1f9d3edfce9d506e4c2892ea43ea877da70443e3
      accepted_at: 2026-12-26T01:29:46.075Z
      need_proofs:
        standalone-worktree-db-overlay-bypass.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/facade/standalone.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/writer/delta.rs'' relates to ''crates/acdd-index/src/db/facade/overlay.rs'' (15 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/adapters/adapter_source_boundary.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/mcp/harness_contract.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=9628c0040e6300da2e2b8a2286c203e0aeb8e8743839fa25ed12c807add0aa29;live_files_digest=5b2308215e8189cfc7ad991826f39f5f0884e9eb86a62f6123e63e2eb206daee
      rollup:
        verified_invariants:
          applicable:
          - 'INV-STANDALONE-WORKTREE-DB-DIRECT: Explicit `--db` or valid worktree-local standalone DB matching worktree root and digests reads directly; `<primary>/.acdd/overlays/*.sqlite` remains strictly fail-closed on drift.'
          verified: []
        review_summary: 'feat(PF-012): bypass overlay drift on explicit or matching standalone worktree DB while keeping delta overlays fail-closed'
  rollup:
    verified_invariants:
      applicable:
      - 'INV-RESOLVED-ADAPTER-THREADED: `acdd --config <file> docs check` never reloads checkout default `acdd.yaml`; ignore globs compile once per walk.'
      - 'INV-STANDALONE-WORKTREE-DB-DIRECT: Explicit `--db` or valid worktree-local standalone DB matching worktree root and digests reads directly; `<primary>/.acdd/overlays/*.sqlite` remains strictly fail-closed on drift.'
      - 'INV-ADMISSION-SINGLE-OWNER: Both cold and delta paths call one scanner admission function; oversized files skip with recorded status (filtered cleanly from duplicates, score axes, lint/test readers, and freshness/Merkle verification) while `max_total_bytes` stays a hard stop.'
      - 'INV-BUDGET-DEGRADES-NOT-ABORTS: Minified files classify as `FileRole::Generated` (overridable via `file_roles:`) and bulk `CONFIG_DATA` files above the per-file fact budget keep module nodes without key-node explosion.'
      - 'INV-BUDGET-DEGRADES-NOT-ABORTS: PageRank never aborts `acdd score`, and a single slow lint rule degrades into `partial_rules` without timing out remaining rules.'
      - 'INV-BUILD-PHASES-SUM: Build stats expose `link_wait_ms` and reconcile against `elapsed_ms`; CI leak checks watch both `contextunity-test-*` and `acdd-*`.'
      - 'INV-ADMISSION-SINGLE-OWNER: Live-corpus verification exports pinned commits read-only via layout-preserving `git archive` into scoped temp directories with manifest-embedded configs, explicit pass/fail diff/tolerance rules, and `BEFORE == AFTER` cleanup.'
      verified: []
    decisions:
    - |-
      PF-012 Architectural Blueprint Decision (Scale-Safe Ingestion, Graph Budgets, Standalone Worktree --db Bypass, and Live-Corpus Verification):

      1. Layer & Single-Owner Placement (ADR 0001, INV-CORE-LEAF, INV-SINGLE-OWNER, INV-LIMITS-SINGLE-OWNER):
         - Leaf contracts (`acdd-core`): closed `FileStatus` / `AdmissionSkipReason` wire enum in `contracts/facts.rs`; centralized minified-shape thresholds, per-file `CONFIG_DATA` fact cap, PageRank connected caps, and per-rule lint pass budget in `contracts/limits.rs`; `GeneratedEvidence::MinifiedShape` + `.min.{js,css}` suffixes in `file_roles.rs` (preserving `file_roles.production` precedence).
         - Index (`acdd-index`): precompiled walk ignore matcher in `scanner/traverse.rs` (reused by `scanner/walk.rs`); single scanner admission owner (`AdmissionOutcome`) in new `scanner/admission.rs` (`scanner/` 5/15) carrying a typed `SkippedFile` list separate from admitted `FileEntry` slices so downstream extraction/linking cannot accidentally ingest skipped files; resolved `&Adapter` threading via `docs/links.rs::collect_link_errors_with_adapter` (keeping checkout-resolving `collect_link_errors` as a non-pass-through boundary); standalone worktree DB verification inside `db/facade/overlay.rs::boundary_entry` (fast-path zero-I/O when `<wt>/.acdd/code-map.sqlite` is absent, strictly preserving fail-closed `OVERLAY_POLICY_DRIFT` in overlay mode); `CONFIG_DATA` non-module fact cap enforced via `ProfileFlags::CONFIG_DATA` in `pipeline/shared.rs` keeping the `module` node with `FACT_LIMIT_EXCEEDED = true`, surfaced by `db/lint/syntax/mod.rs::collect_fact_budget_violations` (extended to inspect module nodes alongside callables); exact isolated-node collapse in `db/analyze/hotspots.rs` with graceful uniform-centrality degradation in `db/analyze/score/`; shared O(|V|+|E|) reverse-BFS reachability in `db/lint/hygiene/production_paths.rs`; single role-filtered source file set on `LintIndexData`; per-rule pass budget slices routed to `LintReport.partial_rules` in `db/lint/registry.rs`; `link_wait_ms` emitted from `db/writer/mod.rs::populate_owned` and reconciled in `pipeline/cold.rs` without weakening ADR 0008 sealing.
         - Host (`src/`): `src/cli/docs_check.rs` receives pre-resolved `(&Adapter, &LintConfig)` from `src/cli/mod.rs`; `src/state_bridge/{services.rs,worktree_db.rs}` honor explicit `--db` and matching standalone worktree DBs directly; `src/format/discovery/overview.rs` renders skipped counts/largest skipped files and tracked-file top-level directory share (computed read-only via `acdd_core::git::run_git_raw` on overview read without polluting Merkle commitments).

      2. Directory-Width & File-Size Guardrails Verified Against Live Code:
         - Directories already at 15/15 (`wide_directory` ceiling — add ZERO new top-level files): `crates/acdd-index/src/pipeline/`, `crates/acdd-index/src/db/writer/`, `crates/acdd-index/src/db/reader/`, `crates/acdd-index/src/db/lint/`.
         - Oversized file requiring mandatory domain split (`INV-SPLIT-ALONG-DOMAIN-SEAMS`): `crates/acdd-index/src/db/lint/types/mod.rs` is at 1017/1000 prod LOC (`types/` dir is 2/15) — Task 5 MUST extract a cohesive domain submodule (e.g. `types/scope.rs` or `types/violation.rs`) to bring `types/mod.rs` below 800 prod LOC.
         - Near-warning files to keep < 800 prod LOC: `crates/acdd-index/src/db/facade/overlay.rs` (744/1000, `facade/` 11/15), `crates/acdd-core/src/path_policy.rs` (732/1000, `acdd-core/src/` 14/15), `crates/acdd-index/src/db/writer/mod.rs` (761/1000), `crates/acdd-index/src/db/lint/mod.rs` (872/1000 — do not grow).

      3. Consumer-Scope Extensions Required at Task Claim (`acdd extend-scope`):
         - Task 1 (`resolved-adapter-threading-and-compiled-ignores`): admit `crates/acdd-index/src/scanner/walk.rs` (~10 LOC) so cold/delta `walk_non_symlinked` shares the precompiled ignore matcher alongside `traverse.rs`.
         - Task 2 (`standalone-worktree-db-overlay-bypass`): optional 1-file extension `src/state_bridge/lint_domain/check.rs` (~5 LOC) if explicit `--db` stale-rebuild propagation is needed on `open_fresh_codemap`; matching standalone DBs are already routed cleanly through `overlay.rs::boundary_entry`.
         - Task 3 (`admission-outcomes-and-graceful-skip`): MUST admit `crates/acdd-index/src/db/writer/seal.rs`, `crates/acdd-index/src/db/writer/mod.rs`, `crates/acdd-index/src/db/writer/delta.rs` (to project/reconcile skipped `files`/`source_inventory` rows deterministically under ADR 0008 cold==delta Merkle parity) plus `status = 'indexed'` SQL filters in `crates/acdd-index/src/db/test_scope.rs` and `crates/acdd-index/src/db/lint/{types/mod.rs,syntax/mod.rs,hygiene/production_paths.rs}` so skipped rows never corrupt lint/score queries.

      4. Key Rejected Alternatives:
         - Mixing skipped files into `Vec<FileEntry>` (rejected: leaks unextracted entries across 10+ pipeline/linker/overlay consumers vs separate `SkippedFile` list that defines the bug class out of existence).
         - Disabling `OVERLAY_POLICY_DRIFT` globally for all linked worktrees (rejected: breaks PF-007 fail-closed overlay soundness).
         - Raising PageRank `max_nodes` or silently dropping isolated nodes from denominator `N` (rejected: changes mathematical centrality distribution vs exact closed-form isolated-node collapse).
         - Ad-hoc SQLite WAL/cache overrides or weakening ADR 0008 FTS/DELETE sealing (rejected: violates ADR 0007/0008 and PF-009).
    - |-
      PF-012 Round 2 Architectural Blueprint Decision (supersedes #3391, resolves #3397 F1/F2/F3 + advisory):

      1. Zero runtime extend-scope across all 6 tasks: PF-012 spec amended (750a33f7, d7630df2) and synced so all canonical owners and affected consumers live directly in owners: and per-task scope:. Wave 0 (Tasks 1 & 2) remains 100% disjoint; Task 3 runs alone in Wave 1 after Wave 0 Task 2 and before Wave 3 Task 5.
      2. Standalone worktree DB bypass (Task 2): src/state_bridge/lint_domain/check.rs and crates/acdd-index/src/db/facade/ are first-class in Task 2 scope so explicit database overrides and verified worktree-local standalone DBs bypass primary overlay checks uniformly across CLI, lint freshness, and MCP while keeping delta overlays strictly fail-closed on OVERLAY_POLICY_DRIFT.
      3. Exhaustive files/source_inventory/inventory_snapshot audit (Task 3): Every non-join reader of files across crates/acdd-index/src/ is explicitly filtered to indexed status (db/reader/{search,governance,selectors,diagnostics,batch}.rs, db/test_scope.rs, db/traversal/duplicates/mod.rs [outer + subquery eliminating empty-digest false duplicate groups], db/analyze/score/axes.rs, db/analyze/common.rs, db/lint/{types/mod.rs,syntax/mod.rs,hygiene/production_paths.rs,catalog/rules.rs,docs_lint.rs}, db/facade/codemap.rs, db/source.rs, db/traversal/change_impact/snapshot.rs, db/symbols/search/mod.rs). Readers already filtering indexed status (db/ast_search.rs, db/facade/hook_facts.rs), readers joined strictly to dependent tables with zero skipped rows (nodes/edges/errors/local_facts/coverage/dependencies), and ADR 0008 commitment leaf hashers (db/commitments/) require no guard.
      4. Single-owner skip-only freshness & overlay parity (Task 3): Preserve schema_version=22, existing MetadataKey set, and Vec<FileEntry> inventory_snapshot compatibility. Expose CodeMapReader::skipped_files() reading persisted non-indexed rows from files, propagate skipped rows through db/facade/overlay.rs (persist/anchored-baseline/compose), consolidate the 3 duplicated inventory-diff loops in src/mcp/server/admission.rs (preserving INV-XPLAT-ADMISSION-ORDER), src/state_bridge/lint_domain/check.rs, and src/state_bridge/worktree_db.rs into one shared acdd-index::scanner helper that diffs both admitted entries and skipped rows and excludes skipped paths from exact_unresolved cold-rebuild fallback, and update pipeline/delta.rs::validate_delta_inventory to admit skip transitions and detect unlisted skip-only drift. Recalibrated Task 3 max_net_loc = 390 (within 420 spec escalate ceiling and <=400-500 blueprint cap).
      5. File-size wording precision (Task 5): crates/acdd-index/src/db/lint/types/mod.rs (1017 prod LOC) exceeds the 1000-LOC warning threshold (error ceiling is 1200) and splits along a domain seam under db/lint/types/ (2/15 -> 3/15) below 800 prod LOC before adding LintIndexData role-filtering methods. All 15/15 wide_directory caps (pipeline/, db/writer/, db/reader/, db/lint/) remain strictly respected.
    - |-
      PF-012 Round 3 Architectural Blueprint Decision (supersedes #3398, resolves #3399 F4 + both advisories):

      1. F4 resolved with exhaustive repo-wide struct-literal census (production + tests/ + benchmarks/): Every construction site for PopulateOwnedParams/BuildInputs (pipeline/cold.rs, db/writer/payload_store.rs, tests/core/fact_persistence.rs, and tests/framework_manifests/support/virtual_workspace.rs:108 [compiled in tests/languages, now in owners: + Task 3 scope: via f79077fb]), DeltaPersistenceInputs (pipeline/delta_persist.rs, tests/core/storage_batches/catalog_semantics.rs), ColdScanResult (scanner/mod.rs, pipeline/cold.rs, tests/core/scanner_guard_limits.rs), OverlayWriteInputs (pipeline/delta.rs), ScanReport (scanner/mod.rs), DeltaAdmission (pipeline/delta*.rs), GeneratedEvidence (file_roles.rs, pipeline/shared.rs, tests/core/file_roles.rs), and PageRankResult (db/analyze/hotspots.rs) is 100% verified inside its task scope with zero remaining out-of-scope literal constructors or runtime extend-scope paths.
      2. Advisory 1 resolved: docs/reference/mcp-tools.md (now in owners: + Task 6 scope: via f79077fb) is added to sad_updates and Task 6 (live-corpus-gate-and-docs) to document the additive code_map_overview skipped-files and tracked-directory coverage fields alongside docs/reference/{configuration,cli}.md.
      3. Advisory 2 resolved: Task 3 explicitly names pipeline/shared.rs::open_and_read_verified_source (extraction-time max_file_bytes TOCTOU guard raising SourceSnapshotMismatch) alongside the 3 scanner/mod.rs hard-fail checks and notes tests/core/scanner_guard_limits.rs hard-fail test updates.
      All Round 2 architecture, waves (Wave 0 100% disjoint), budgets (Task 3 max_net_loc = 390), SQL reader census, skip-only freshness design, and file-size/directory-width invariants remain intact.
    - 'Budget escalation for admission-outcomes-and-graceful-skip.build: verified net_loc is 678 vs max_net_loc 390 (remaining -288) because the full #3398/#3400 blueprint scope includes new scanner/admission.rs (260 LOC), FileStatus/AdmissionSkipReason closed wire enums (+44), cold/delta/overlay persistence + ADR 0008 Merkle projection (+90), 15+ status=''indexed'' reader guards (+15), skipped_files + Git directory_coverage in db/reader/search.rs (+160), overview Markdown rendering (+49), and 3 host diff_inventory_paths consolidations (-16). Requesting approved_max_net_loc=700 to submit (acdd verify already passed with exit_code=0, execution_digest=eb4a27ca9ce5951217735dc636356261f5438ccfab49aa427bfe1d031776f143, lint 0 errors / 110 rules, commitment_integrity 15/15, scanner_guard_limits 11/11).'
    - '{"approved_max_net_loc": 700, "reason": "Verified 40-file diff implementing #3400 exhaustive reader/writer/overlay/freshness/overview census (0 errors, 0 duplicates, 0 dead tails, 1.74x < 2x ceiling)"}'
    - |-
      PF-012 Task 3 (admission-outcomes-and-graceful-skip) Rearchitect Decision (resolves #3436 & #3438 F1-F4; zero spec amendment, zero extend-scope):

      1. F1 — Single Admission Owner & Cold==Delta Parity (INV-ADMISSION-SINGLE-OWNER, ADR 0008):
         - Export admit_file publicly from crates/acdd-index/src/scanner/admission.rs.
         - Extract one canonical confined open/read/UTF-8/NUL classifier inside scanner/admission.rs shared by BOTH delta/freshness (admit_file) and cold extraction (pipeline/shared.rs + pipeline/cold_extraction.rs), keeping zero double-read on cold builds (rejected calling full admit_file during cold_candidate_from_path to avoid 2x file I/O in cold streaming).
         - Walk-time cold_candidate_from_path keeps fast metadata early-reject for Oversized (> max_file_bytes) and symlink_metadata PermissionDenied (Unreadable) so oversized files never enter extraction channels or byte budgets.
         - Cold extraction calls the shared classifier on its single open/read: open/stat/read PermissionDenied -> Skip(Unreadable) with candidate byte size; NUL byte or invalid UTF-8 -> Skip(Binary) after verifying byte count and metadata identity so concurrent TOCTOU growth/mutation STILL fails closed with SourceSnapshotMismatch. Delta hydration (pipeline/hydration.rs) retains strict SourceSnapshotMismatch on post-scan change.
         - Thread extraction-discovered skips through the existing cold pipeline channel via a closed Indexed | Skipped outcome enum into PipelineConsumerOutput, merge with walk-time scan.skipped (sorted by path) in pipeline/cold.rs::atomic_build, and pass the merged slice to populate_owned_session.
         - Simplify pipeline/cold.rs::scan_cold_candidates to preserve skipped rows on docs-only cold builds (eliminating the stream_for_build branch that hardcoded skipped: Vec::new(), skipping only dependency-manifest collection when SubsystemId::Code is disabled).

      2. F2 — Linked-Worktree Overlay Skipped-File Parity (INV-SINGLE-OWNER):
         - Update crates/acdd-index/src/db/facade/overlay.rs::overlay_inventory_if_anchored_locked to return one canonical anchored baseline containing (entries, skipped, manifest_digest), computing skipped via the exact apply_overlay_to_copy set algebra: (primary_skipped \ ov.overlay_tombstones) U ov.skipped (sorted by path). Update all 3 callers (all inside Task 3 scope: src/state_bridge/worktree_db.rs::read_overlay_baseline, crates/acdd-index/src/pipeline/delta.rs::validate_overlay_modified_hints, tests/core/compact_schema.rs).
         - Return the same 3-part baseline from worktree_db.rs::read_overlay_baseline (composed overlay when anchored, primary when absent) and remove the primary-only previous_skipped read in try_refresh_linked_overlay.
         - Consolidate watched-path construction into one shared scanner::admission helper taking (entries, skipped, extra) and use it across worktree_db.rs::scan_or_reuse_inventory, pipeline/delta.rs::{delta_linked_worktree_overlay,admit_delta_generation}, mcp/server/admission.rs, and lint_domain/check.rs.
         - Update pipeline/delta.rs::validate_overlay_modified_hints to accept scan.skipped and merged previous_skipped (falling back to primary prev_skipped when unanchored), admitting any hint present in {inventory, scan.skipped, validation_prev, validation_prev_skipped} and failing closed otherwise.
         - Include deterministic changed_skipped fields (path, status, bytes, language, role; excluding unstable mtime_ns/identity) in overlay_generation inside db/facade/overlay.rs::write_overlay_temp so resizing or reclassifying an overlaid skipped file invalidates composed overlay caches.

      3. F3 — Single-Owner is_doc Predicate (INV-SINGLE-OWNER):
         - Expose one canonical is_doc_language(language) owner in crates/acdd-index/src/scanner/walk.rs (true iff language == 'markdown', matching walk::language's md|mdx rule; verified no programming profile uses 'markdown').
         - Replace FileRole::classify_path(&path).is_doc() in crates/acdd-index/src/db/reader/search.rs::skipped_files_from with this owner so docs/big.json (is_doc=false) and docs/archive/big.md (is_doc=true) satisfy SkippedFile::same_observation across DB reads and scans.

      4. F4 — Completeness & Verification Seams:
         - Replace remaining hardcoded 'indexed' literals with FileStatus::Indexed.as_str() in db/writer/{ingest/mod.rs,seal.rs,pipeline_session.rs}.
         - Generalize workspace_skipped_summary in db/reader/search.rs into one shared scoped helper used by both overview_with_options (workspace-wide) and overview_for_path (path-scoped, omitted when 0 skipped in scope; format/discovery/overview.rs::render_overview already renders skipped_files for both).
         - Intersect indexed paths with the git ls-files -z tracked set in db/reader/search.rs::workspace_directory_coverage so untracked indexed files never inflate tracked directory share (removing the indexed.min(tracked) clamp mask).
         - Add one shared pure skip-only delta fast-path predicate in pipeline/delta.rs (used by delta_inner and delta_linked_worktree_overlay): when every path in admission.modified is absent from both admission.previous and admission.inventory, bypass compute_delta_frontiers and hydrate_and_link_delta and pass an empty DeltaHydrationAndLink with replace_files = admission.modified directly to persistence/overlay writing (preserving ADR 0008 Merkle re-sealing and zero FTS rebuild).
         - Fold missing verification cases into existing canonical matrices (zero standalone review-fix test bloat):
           * tests/core/scanner_guard_limits.rs: cold+delta parity for Binary (NUL valid-UTF-8 and invalid UTF-8) and Unreadable (unix chmod 000 with restore on cleanup); docs-only cold build skipped preservation; indexed->skipped cold==delta Merkle parity; docs/big.json & docs/archive/big.md is_doc freshness stability; pure skip-only delta fast-path structural proof (loaded_fact_files==0, affected_owners==0, reparsed_files==0, cold==delta Merkle root); score axes, lint, file_digest, VerifiedSourceCache, and change_impact with skipped files.
           * tests/query_context/ (linked_workspaces.rs & overview/ranking matrices): linked-worktree overlay skip-only add, repeat-read no-op, resize (overlay_generation change), and delete lifecycle via CLI/services; primary CLI & MCP skip-only freshness without cold rebuild; path-scoped overview_for_path skipped_files; Git vs non-Git workspace_directory_coverage with untracked indexed files; Markdown overview rendering.

      5. Scope, Guardrails & Budget Assessment:
         - Every touched file is already inside Task 3's admitted scope (zero spec amendment, zero extend-scope, zero new files in 15/15 directories, overlay.rs stays < 800/1000 LOC, db/lint/types/mod.rs untouched).
         - Round 1 prod net_loc is 684/700 (#3433; blueprint cap 390, 2x ceiling 780). Consolidating open_and_read_verified_source -> scanner::admission, scan_cold_candidates, and watched_paths offsets ~45-50 LOC of ~80-85 gross LOC for F1-F4 (~710-735 projected prod net_loc, strictly < 2x ceiling 780). Builder should target <= 700 via those consolidations first; if verified prod net_loc lands in 701-760, request a numeric approved_max_net_loc decision (--node task:admission-outcomes-and-graceful-skip) rather than splitting or descoping.
    - 'Round 2 budget escalation for admission-outcomes-and-graceful-skip.build: verified net_loc is 902 vs approved 700 (remaining -202) after implementing every #3441 seam (F1 shared confined read_classified_source + ColdPipelineItem::Skipped channel + docs-only skip preservation + deepened admission.rs; F2 composed OverlayBaseline algebra + shared watched_paths + changed_skipped in overlay_generation + pure skip-only delta fast path; F3 canonical is_doc_language; F4 FileStatus::Indexed.as_str() + scoped overview_for_path skipped_files + tracked-intersection directory_coverage + full cold/delta/overlay test coverage). All checks passed (exit_code=0, execution_digest=e7161ccb062cb4e9c1636fdaf3cb8057093d2230245b82b2965efe4812395181, lint 0 errors / 110 rules, scanner_guard_limits 11/11, linked_worktree_overlay_skip_only_lifecycle_and_directory_coverage 1/1, rustfmt clean). Requesting approved_max_net_loc=920 to submit.'
    - '{"approved_max_net_loc": 920, "reason": "operator approved raising ceiling from 700 to 920 after #3441 rearchitect; reviews will verify no unnecessary bloat"}'
    - |-
      PF-012 Task 3 Supervisor Decision (Round 3 Recovery; resolves escalated review #3457 & #3458 without rearchitect or budget raise):

      1. Diagnosis: All 4 blocking defects across impl_review (#3457) and arch_review (#3458) are localized surgical defects inside the accepted #3441 seams (zero architectural drift, zero spec amendment, zero scope extension). Preserve the #3441 architecture, strict mod -> admission -> walk DAG, and hygiene (0 lint errors, 0 duplicates, 0 dead_tails).

      2. Mandatory Round 3 Fixes (close all 4; Review Cycle 3/3):
         - D1 [critical | db/writer/delta.rs, db/facade/overlay.rs]: Move `commitment_owners.extend(replace_files.iter().cloned())` into shared `prepare_delta_tables` and remove the duplicate caller-only line in `persist_delta` so composed skip-only overlays (`apply_overlay_to_copy`) seal `files`/`source_inventory` Merkle leaves and pass full `commitments::verify`.
         - D2 [critical | pipeline/{cold.rs,delta.rs,delta_persist.rs}]: Enforce `INV-FILE-ROLE-SINGLE-OWNER` & ADR 0008 cold==delta parity for `SkippedFile.role` under configured `file_roles:`: stamp `super::shared::file_role_classifier(adapter, &dependencies).classify(&s.path)` onto walk-time `skipped` in `cold.rs::atomic_build` and onto `scan.skipped` in `delta.rs::scan_and_classify_delta` (serving primary + overlay delta). Update `delta_persist.rs:140-141` so `latest.skipped` comparison against classified `scan.skipped` is role-consistent (stamp the same classifier onto `latest.skipped` or compare observation + mtime/identity) and does not falsely trigger `SourceSnapshotMismatch` when `file_roles:` is configured.
         - D3 [high | pipeline/{shared.rs,cold_extraction.rs}, scanner/admission.rs]: In `shared.rs::open_and_read_classified_source`, map `read_classified_source == Ok(None)` (O_NOFOLLOW symlink swap / non-regular file) to `Err(SourceSnapshotMismatch)` instead of `Skip(Unreadable)` (keep `PermissionDenied` as `Skip(Unreadable)`). In `cold_extraction.rs::extract_candidate`, fail closed with `SourceSnapshotMismatch` when `symlink_metadata` returns `Err` or mismatches `candidate` in the `Binary` branch. Export `pub fn admit_file` in `scanner/admission.rs`.
         - D4 [high | tests/core/scanner_guard_limits.rs, tests/query_context/]: Fold all missing #3441 §4 / slice verification-seam cases into existing matrices (zero standalone review-fix bloat): full `commitments::verify` on composed overlay DB after skip-only refresh; configured `file_roles:` cold==delta Merkle parity for skipped files; delta parity for Binary (NUL + invalid UTF-8) and Unreadable (`chmod 000` with cleanup restore); score axes denominators, lint, `file_digest`, `VerifiedSourceCache::read`, and `change_impact` with skipped files; path-scoped `overview_for_path` `skipped_files`; primary CLI & MCP (`Server::admit`) skip-only freshness without cold rebuild; non-Git workspace cleanly omitting `directory_coverage`. Set `commit.gpgsign=false` in `tests/query_context/linked_workspaces.rs` fixture Git commits.

      3. Budget Ceiling Stays at 920 (#3451): Current verified net prod LOC is 902/920. Do NOT request a budget increase. Fold in the #3457 bloat cleanups while touching those files so net prod LOC falls comfortably below 920:
         - Match `CandidateExtraction` directly in `cold_extraction.rs::extraction_worker` (remove `(Option, Option, bool)` flattening and unreachable else branch).
         - Remove unused `_reserve_bytes` from `shared.rs::open_and_read_verified_source` (and fix `open_and_read_classified_source` doc comment).
         - Remove unread `BuildStreamReport.skipped` in `scanner/mod.rs`.
         - Deduplicate `skipped_unreadable_without_meta` via `CandidateMeta::into_skipped` and reuse `metadata_matches` in `admit_cached_entry` (`scanner/admission.rs`); restore `language()` doc comment above `language()` in `scanner/walk.rs`.

      4. Reopening `admission-outcomes-and-graceful-skip.build` for Round 3 builder execution. Verify D1-D4, `cargo fmt`, `acdd lint`, `duplicates`, `dead_tails`, zero `/tmp/contextunity-test-*` leaks, and `acdd verify` before submitting.
    - |-
      PF-012 Task 3 Supervisor Decision (Intervention 2; resolves escalated review #3469 without rearchitect, scope change, or production edits):

      1. Diagnosis: `arch_review` R3 PASSED and `impl_review` R3 (#3469) verified D1-D4, #3457 cleanups, and all hygiene/budget gates (854 <= 920 net prod LOC per #3451). Zero production code changes are needed. The sole blocking defect (F1) is a stale test fixture in `tests/core/storage_batches/storage_persistence.rs` (already inside admitted `tests/core/` scope): lines 21 and 27 write literal `\0` into all 502 generated fixture files, which the approved #3441 NUL-skip rule now classifies as `Skip(Binary)`, causing `cold_build_preserves_extracted_storage_across_full_and_remainder_batches` to index 0 files (panicking at line 195: left 0, right 502).

      2. Approved Remediation (test-fixture-only; 0 production LOC delta):
         - In `tests/core/storage_batches/storage_persistence.rs` lines 21 and 27, replace the two literal `\0` fixture characters with `\u{1}` to preserve control-character escaping coverage.
         - Keep all production code, the #3441 NUL-skip rule, and all test assertions unchanged.
         - Verify with `cargo test --test core storage_batches` alongside required `acdd verify` / `acdd lint` / hygiene checks.

      3. Action: Reopening `admission-outcomes-and-graceful-skip.build` so a builder can apply the 2-character fixture fix immediately.
    - '{"approved_max_net_loc": 360, "reason": "tiny +20 bump (356/340) covering clean types/mod.rs domain split (1017 -> 750 LOC) and #3498 CONFIG_DATA module guard"}'
    - '{"approved_max_net_loc": 460, "reason": "headroom for #3515/#3518 R2 fixes: typed OnceLock error/interrupt propagation without poisoning, stale_allow_entry suppression on partial rules, exact build_reverse_edges parity with Liveness, and is_pagerank_degradable outer budget check"}'
    - 'Budget escalation for live-corpus-gate-and-docs.build: acdd verify PASSED (exit_code=0, lint.lint 0 warnings / 110 rules, execution_digest=ba7684fa11b7af459dad039a469c283573a40d056448f80faf040da70409946c), but net_loc=417 vs max_net_loc=180 (remaining=-237) because scripts/verify-live-corpus.sh + scripts/live-corpus/manifest.json (8 repos + tolerances) + scripts/live-corpus/configs/omarchy.yaml + docs/reference/* (+6/-5) + tests/core/reader_row_limits.rs (+9/-11) total 417 lines (0 Rust production lines). Requesting approved_max_net_loc=450 on node task:live-corpus-gate-and-docs so submit succeeds.'
    - '{"approved_max_net_loc": 450, "reason": "0 Rust production LOC changed; 417 lines are the new scripts/verify-live-corpus.sh + scripts/live-corpus/manifest.json + scripts/live-corpus/configs/omarchy.yaml"}'
    - '{"approved_max_net_loc": 560, "reason": "0 Rust production LOC changed; headroom for #3543/#3545 R2 fixes in scripts/verify-live-corpus.sh, scripts/live-corpus/manifest.json, and docs/reference/cli.md"}'
    - |-
      Supervisor decision for PF-012 T6 (`task:live-corpus-gate-and-docs`, escalated after R2 #3547/#3549):

      Approved remediation — data-only update in `scripts/live-corpus/manifest.json` (zero Rust changes, zero `scripts/verify-live-corpus.sh` logic changes, zero doc changes; no budget bump needed at 497/560 net prod LOC):
      1. Recalibrate `scripts/live-corpus/manifest.json` ceilings tightly to the verified AC-5 pin counts from #3549 (in particular `mempalace` @ `2b8b2a31`: `e=24`, `w=3356` -> e.g. `max_errors: 30`, `max_warnings: 3450`; tighten `contextunity-erp` from 230 near observed `w=113`, and tighten `grid-view-spec` near observed `w=242`, plus verify all other entries remain tightly bounded).
      2. Populate non-empty, stable `retained_defects` (`rule_id` or `rule_id:path`) in `manifest.json` for external repos with findings so the verified retained-defect check in `verify-live-corpus.sh` actively guards real findings.
      3. Run full `scripts/verify-live-corpus.sh` (without `--only`), confirm 8/8 pass (`exit 0`, 0 base/inner temp leaks), and post the refreshed 8-repo AC-5 baseline note on blackboard superseding #3537.

      Reopening `live-corpus-gate-and-docs.build` for immediate execution.
    deferred_findings:
    - 'Optional, non-blocking: skips_rel_path (crates/acdd-index/src/scanner/traverse.rs) compiles the path globs on every call, and gitignored_root_rels (src/state_bridge/specs_digest.rs:188) calls it once per gitignored file. This is not a walk and is already cheaper than before (once per call instead of once per path prefix), and specs_digest.rs is outside Task 1 scope. A later change could let that caller reuse one compiled matcher.'
    - 'Non-blocking (arch R2): the MCP check ''server DB differs from resolve_code_db_path(root, None)'' is repeated in server/types.rs, tools/code_tools/mod.rs, tools/dispatch.rs and tools/state_tools.rs; a single Server accessor could own it. Consequence of path comparison: ''serve --db <worktree default path>'' is treated as implicit, so a stale standalone DB there fails closed with OVERLAY_POLICY_DRIFT instead of refreshing. The runbook sentence on --db does not mention this MCP case.'
    - 'Non-blocking: SkippedFile::same_observation ignores mtime/identity, so a same-size skipped rewrite is invisible to freshness. Edge-case catalog lists add/delete/resize/reason change.'
    - 'acdd verify vacuous pass: build digest 93784bce (admission-outcomes-and-graceful-skip.build rev6) passed although its test filter matched 0 tests in every filtered binary, including tests/core.rs (0 passed, 188 filtered out); only commitment_integrity executed. The storage_batches fix was therefore unproven by the gate; reviewer ran it separately (6/6 pass). Suggested follow-up: verify should fail closed when the requested filter matches zero tests across all targets. Not blocking this task.'
    - 'Non-blocking documentation follow-up, outside this task''s scope: (1) docs/reference/mcp-tools.md:389, docs/architecture/modularity.md:125 and the rule text in crates/acdd-lint/src/settings/decl.rs:240 describe syntax.fact_budget_exceeded as callable-only; it now also reports CONFIG_DATA files above 1000 non-module nodes. (2) docs/reference/configuration.md:63 omits *.min.js, *.min.css and minified content shape from the built-in generated conventions. Handle in the pre-handoff documentation scan.'
    - 'Non-blocking (arch_review R1): (1) In crates/acdd-index/src/db/lint/syntax/mod.rs::collect_fact_budget_violations, the new n.kind=''module'' FACT_LIMIT_EXCEEDED branch emits the CONFIG_DATA message unconditionally without checking ProfileFlags::CONFIG_DATA on preloaded index.files.get(path); if a non-CONFIG_DATA module ever trips ast/visitor/publication.rs:508 ValueFlow overflow, it would be mislabeled as a CONFIG_DATA data file (INV-BUDGET-DIAGNOSTIC-HONEST). Owner: graph-budget-degradation-and-telemetry (already touches db/lint/ and consumes the module FACT_LIMIT_EXCEEDED seam). (2) In crates/acdd-index/src/pipeline/shared.rs::enforce_config_data_fact_budget, prefer Facts::retain_edges(|_| false) / retain_references(|_| false) over direct typed.facts.{edges,references}.clear() per INV-FIELDS-CHANGED-BY-OWNER.'
    - 'Optional, non-blocking (impl_review R1): (1) types/mod.rs: the doc line "Persisted role of `path`; unindexed live paths..." now sits on is_config_data_path instead of file_role. (2) score/collect.rs::is_pagerank_degradable matches cap errors by message text ("node budget"/"edge budget"); a typed cap error is safer. (3) load_file_centrality gives PageRank the full WorkspaceScan duration, so by code reading a PageRank timeout also exhausts the outer score budget and the next budget.check() fails; only cap breaches degrade in practice. The caps bound this cost. (4) proven_reached_good marks calls/references edges with Possible confidence or a missing dst as reached, while Liveness ignores them; this index has 0 such edges, so there is no observed difference.'
    - |-
      impl_review R2, optional and non-blocking. The behavior was verified live; these are coverage and robustness gaps.
      (1) tests/query_context/lint_guards.rs::role_filtered_lint_skips_generated_and_doc_sources cannot fail: with is_lintable_source_path forced to `true` it still passes, because its fixture yields no finding even for a normal file. A discriminating fixture: app/label.py returns "special", a strict test asserts it, and app/labels.generated.yaml (or an over-budget labels.yaml) holds the same literal. The candidate reports syntax.special_case; without the filter there is no finding.
      (2) No automated test reaches the uniform-centrality fallback in load_file_centrality. Only is_pagerank_degradable and outer expiry are tested. Making the PageRank config a parameter would allow a small-graph test.
      (3) LintReportCache::store_report persists a report whose partial_rules come from a slice expiry. Reproduced: after one run with a 300 ms slice, a default `acdd lint --categories all` still showed 18 partial rules, and `acdd score` read coverage "partial", until the index changes or --no-cache is used. It is labelled honestly, but a one-time slow run sticks. Consider not storing reports with slice-expired rules.
      (4) types/mod.rs::liveness and ::local_facts say "at most once per lint run", but get() followed by load lets two lanes load at the same time. The result is correct; the work can be duplicated.
      (5) is_pagerank_degradable still matches cap errors by message text (see #3519).
    - 'Non-blocking for live-corpus-gate-and-docs: (1) ROADMAP.md:78 has no delivered status or baseline summary, although the slice consumers list it; record it in this fix round or at the pre-handoff doc scan. (2) omarchy allow_partial_rules=true accepts any partial rule, although the slice expects 0 partial_rules for test_without_production_path; consider naming only the permitted rules. (3) #3493 leftovers stay with the pre-handoff doc scan.'
    - 'Non-blocking for live-corpus-gate-and-docs R2: (1) The slice names a finding-set diff, but the harness uses count ceilings (allowed by the #3545 F3 remediation), so findings that swap at an equal count are not detected. (2) ROADMAP.md still has no PF-012 delivered status or baseline summary; record it at the pre-handoff doc scan.'
  metrics_summary:
    decisions_count: 16
    deferred_findings_count: 10
    failed_traces: 9
    passed_traces: 22
    task_receipts_count: 6
    tasks_cancelled: 0
    tasks_completed: 6
    tasks_total: 6
    total_claims: 56
    total_review_cycles: 4
    total_traces: 38
---

# PF-012: Scale-safe ingestion, graph budgets, standalone worktree `--db` bypass, and live-corpus verification

Real-world indexing of large content-heavy and multi-worktree repositories (`omarchy`, `mempalace`, and local framework-pack testing in Git worktrees) uncovered six operational reliability and scale defects that are completely independent of in-flight language milestones (`LS-018`, `LN-009`):

1. **Single oversized file hard-fails `acdd build` and all MCP tools**: `scanner/mod.rs` (`entry_with_rel` and `stream_for_build_with_manifests`) duplicates three `max_file_bytes` hard-fail errors (`5 MiB`), killing indexing and every MCP tool on a single `5.6 MiB` `translation-manifest.json` despite comments claiming unindexable files are skipped.
2. **Minified bundles and bulk i18n JSON pollute the graph**: Vendored minified assets (`three.min.js`, 4,477 nodes) lack content-shape `FileRole::Generated` detection, and 50 flat i18n JSON files generate 109,664 `CONFIG_DATA` `field` nodes (71.4% of the graph) that crash PageRank's `100k` node cap (`db/analyze/hotspots.rs`) and push `acdd lint` past the 60 s `WorkspaceScan` budget (`test_without_production_path` 37.7 s + `cognitive_complexity_exceeded` 21.2 s).
3. **`acdd --config <file> docs check` ignores `--config` & ignore globs recompile per entry**: `src/cli/docs_check.rs` drops the resolved `Adapter` and `docs/links.rs` reloads the checkout default `acdd.yaml` three times; `scanner/traverse.rs::skips_entry` calls `glob_matches` (recompiling `CompiledGlob` per entry x pattern, adding ~1 s on 55 ignore globs).
4. **Build telemetry hides `link_wait_ms` & leak check misses `acdd-*`**: `db/writer/mod.rs::populate_owned` subtracts `link_wait_ms` from `persist_ms` without reporting `link_wait_ms`, leaving a 1.4–5 s unexplained gap in build summaries; CI leak guards watch only `contextunity-test-*` and miss leaked `acdd-*` temp paths.
5. **Standalone worktree `--db` hits false `OVERLAY_POLICY_DRIFT`** (folding [worktree-standalone-db-overlay-bypass.md](../../plans/archive/worktree-standalone-db-overlay-bypass.md)): `db/facade/overlay.rs` and `src/state_bridge/services.rs` force overlay drift checks against `<primary>/.acdd/code-map.sqlite` even when `--db <worktree>/.acdd/code-map.sqlite` points to a fresh standalone cold build inside the worktree, blocking `.acdd/frameworks/*.yaml` iteration in worktrees.
6. **No shared live-repository verification runner**: Every upcoming milestone needs reproducible, read-only before/after graph verification against pinned commits of real production repositories plus `contextunity-acdd` itself without mutating consumer checkouts.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../../adr/0001-crate-dag-and-layer-boundaries.md) | Centralized shape/budget limits live in `crates/acdd-core/src/contracts/limits.rs` (`PF-011` SSOT). |
| [ADR 0008](../../adr/0008-merkle-commitments-and-compressed-fact-storage.md) | Documentation FTS measurement MUST NOT weaken deterministic Merkle sealing (`INV-PERF-DETERMINISTIC-MERKLE-SEALING`). |
| [PF-007](PF-007-worktree-delta-overlays-build-diet-and-throughput.md) | Delta overlays under `<primary>/.acdd/overlays/*.sqlite` stay strictly fail-closed on policy drift; only explicit standalone `--db` / fresh standalone worktree DBs bypass primary overlay checks. |
| [PF-011](PF-011-centralized-operational-limits-and-query-budgets.md) | All new limits (shape thresholds, data fact budget, per-rule lint budget) register in `contracts/limits.rs`. |

## Design decision

1. **Single scanner admission owner (`scanner/`)**: Unify the three size/read checks into one `AdmissionOutcome::{Admit, Skip(AdmissionSkipReason)}` (`Oversized`, `Unreadable`, `Binary`), persisting skipped `files.status` rows via `db/writer/ingest/mod.rs` and `db/writer/pipeline_session.rs` and summarizing skipped count + top skipped paths + tracked-file indexed share by top-level directory in `db/reader/` and `src/format/discovery/overview.rs`. Keep `max_total_bytes` as a hard stop.
2. **Resolved adapter threading & precompiled ignore globs**: Pass `&Adapter` through `src/cli/docs_check.rs` and `docs/links.rs` so `--config` and `ignore:` behave identically; compile ignore globs once per walk in `scanner/traverse.rs` via `acdd_core::path_policy::CompiledGlob`.
3. **Content-shape `FileRole::Generated` & `CONFIG_DATA` fact budget**: Compute byte-level shape stats (max line length, mean line length, whitespace ratio, `*.min.{js,css}`) during the admission read against named thresholds in `contracts/limits.rs` to classify minified bundles as `FileRole::Generated` (overridable by `file_roles.production`). Cap per-file `CONFIG_DATA` non-module nodes at a centralized budget in `contracts/limits.rs`, keeping the module node and reporting `syntax.fact_budget_exceeded`.
4. **Graceful PageRank, per-rule lint budgets, shared reachability memo, role-filtered lint scans, and honest telemetry**:
   - In `db/analyze/hotspots.rs::pagerank_centrality`, collapse zero-edge isolated nodes into one closed-form scalar class so iteration cost scales only with connected nodes; if connected nodes still exceed budget, `acdd score` degrades centrality to uniform weights with a recorded note instead of aborting.
   - In `db/lint/`, provide one role-filtered source file set on `LintIndexData` (skipping `Generated`, `Documentation`, and over-budget `CONFIG_DATA` files in `production_paths.rs` and `cognitive.rs`), add shared reachability memoization in `production_paths.rs` so `test_without_production_path` drops from 37.7 s well below budget (never falling into `partial_rules` on Omarchy/MemPalace), and enforce per-rule slices of `WorkspaceScan` routing any single over-budget rule to `LintReport.partial_rules`.
   - Expose `link_wait_ms` in `db/writer/mod.rs` and `pipeline/cold.rs` (`elapsed_ms`), and record profiling data for docs FTS and slow per-file extraction hotspots without weakening ADR 0008 sealing. Explicitly deferred/rejected from scope: ad-hoc SQLite cache/WAL mode overrides and splitting `finalize_ms`/`publish_ms` (already governed by `PF-009` dynamic cache sizing and `ADR 0008` `DELETE`-mode sealing). Update `scripts/check-full-repo.sh` and `scripts/test-macos-ssh.sh` to check both `contextunity-test-*` and `acdd-*` temp prefixes.
5. **Standalone worktree `--db` bypass**: In `db/facade/overlay.rs`, `pipeline/delta.rs`, and `src/state_bridge/{services.rs,worktree_db.rs}`, honor explicit `--db <path>` (or a standalone worktree-local `code-map.sqlite` whose persisted `workspace_root`, `adapter.digest`, and `manifest_digest` match the target worktree) directly without primary overlay drift checks, keeping overlay mode strictly fail-closed.
6. **Shared live-corpus verification harness (`scripts/`)**: Add one read-only verification script and pin manifest covering 7 pinned real repositories (`omarchy`, `mempalace`, `contextunity-erp`, `grid-view-spec`, `contextunity`, `traverse-pim`, and `contextunity-ext-commerce` required by `traverse-pim` `linked_workspaces`) plus `contextunity-acdd` self-check. Export pinned commits via `git archive` into a layout-preserving scoped temp tree (preserving relative `linked_workspaces` paths such as `../contextunity` and `../../contextunity`), embed repository test configs (including Omarchy clean config) inside the pin manifest directory so untracked checkout files are never required, enforce explicit pass/fail rules (finding-set diff against pinned milestone baseline, retained-defect assertion list, and numeric metric tolerances), and verify `BEFORE == AFTER` temp cleanup (skipping unavailable external checkouts with explicit `not_run` status so CI never breaks).

## Tasks in this milestone

### task: resolved-adapter-threading-and-compiled-ignores

```yaml
task_ref: resolved-adapter-threading-and-compiled-ignores
target: 'Thread the already-resolved Adapter through src/cli/docs_check.rs and crates/acdd-index/src/docs/links.rs so --config and ignore: behave identically, and precompile ignore globs once per walk in scanner/traverse.rs'
scope:
- crates/acdd-core/src/path_policy.rs
- crates/acdd-index/src/scanner/traverse.rs
- crates/acdd-index/src/scanner/walk.rs
- crates/acdd-index/src/docs/
- src/cli/docs_check.rs
- src/cli/mod.rs
- tests/acdd/
tags:
- default
invariants:
- 'INV-RESOLVED-ADAPTER-THREADED: `acdd --config <file> docs check` never reloads checkout default `acdd.yaml`; ignore globs compile once per walk.'
acceptance_criteria:
- 'AC-1: GIVEN `alt.yaml` ignoring `manual/uk/**`, WHEN `acdd --config alt.yaml docs check` runs, THEN ignored directories produce 0 link errors identically to `acdd.yaml`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: thread-adapter-to-docs-check
  title: Pass resolved Adapter into docs_check and docs/links.rs removing redundant default adapter reloads
  status: completed
  evidence: Added collect_link_errors_with_adapter in crates/acdd-index/src/docs/links.rs and threaded resolved &Adapter/&LintConfig through src/cli/mod.rs and src/cli/docs_check.rs; lint.lint passed (0 warnings, 110 rules).
- subtask_ref: precompile-ignore-globs
  title: Precompile ignore globs once per walk in scanner/traverse.rs and add --config docs check regression tests
  status: completed
  evidence: Added CompiledWalkIgnore in crates/acdd-index/src/scanner/traverse.rs reusing acdd_core::path_policy::CompiledGlob once per walk in both traverse.rs and walk.rs; unit and --config docs check regression tests passed under acdd verify (digest bbb6223f5866a3105ced54fc61ccc2657f599de4801d373dc18193a504226c4e).
receipt:
  run_id: PF-012-scale-safe-in-20261225233531-2168662-1
  node_cursor: root:resolved-adapter-threading-and-compiled-ignores.deliver
  gate_id: deliver
  worker_id: pf012-t1-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: d09ce849d98731c4db2bba1ce16d818cf18ee57d
  committed_oid: 5894cef32aaca1443b8775235ac1d1e2fcced72e
  accepted_at: 2026-12-26T00:54:10.031Z
  need_proofs:
    resolved-adapter-threading-and-compiled-ignores.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/docs/links.rs:649 — new public callable `collect_link_errors_with_adapter`'
        - '[xray.cochange] untouched sibling ''src/state_bridge/services.rs'' relates to ''src/cli/mod.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/mcp/tools/dispatch.rs'' relates to ''src/cli/mod.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/scanner/mod.rs'' relates to ''crates/acdd-index/src/scanner/walk.rs'' (7 shared commits/callees)'
        execution_digest_salt: index_generation=71d06bfdf6e47efbfbbcc53a6f12c8fe93852295beb4397def289c3981978a8b;live_files_digest=7a25f2c64f21a0403aaac8a36544100aaaa30550817e850edf52009b60741c15
  rollup:
    verified_invariants:
      applicable:
      - 'INV-RESOLVED-ADAPTER-THREADED: `acdd --config <file> docs check` never reloads checkout default `acdd.yaml`; ignore globs compile once per walk.'
      verified: []
    review_summary: 'feat(PF-012): thread resolved Adapter into docs check and precompile walk ignore globs'
```

- **Wave**: `0` | **Budget**: `~110` net production LOC. Escalate before `~180`.

### task: standalone-worktree-db-overlay-bypass

```yaml
task_ref: standalone-worktree-db-overlay-bypass
target: Allow explicit --db and valid fresh standalone worktree code-map.sqlite databases to serve read-only query and lint directly without false OVERLAY_POLICY_DRIFT while keeping delta overlays strictly fail-closed
scope:
- crates/acdd-index/src/db/facade/
- crates/acdd-index/src/pipeline/delta.rs
- src/cli/ctx.rs
- src/cli/dispatch_code.rs
- src/cli/mod.rs
- src/mcp/server/types.rs
- src/mcp/tools/code_tools/mod.rs
- src/mcp/tools/dispatch.rs
- src/mcp/tools/state_tools.rs
- src/state_bridge/lint_domain/check.rs
- src/state_bridge/services.rs
- src/state_bridge/worktree_db.rs
- tests/query_context/
- docs/runbooks/limits-and-freshness.md
tags:
- default
invariants:
- 'INV-STANDALONE-WORKTREE-DB-DIRECT: Explicit `--db` or valid worktree-local standalone DB matching worktree root and digests reads directly; `<primary>/.acdd/overlays/*.sqlite` remains strictly fail-closed on drift.'
acceptance_criteria:
- 'AC-3: GIVEN a linked Git worktree adding `.acdd/frameworks/custom.yaml` and running `acdd -C <worktree> build`, WHEN `query overview --db` and `lint --db` run, THEN both succeed with 0 `OVERLAY_POLICY_DRIFT`, while overlay mode against a drifted primary still returns `OVERLAY_POLICY_DRIFT`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: direct-standalone-db-open
  title: Honor explicit --db and valid standalone worktree DBs in overlay.rs, delta.rs, services.rs, and worktree_db.rs
  status: completed
  evidence: Added db/facade/standalone.rs::is_matching_standalone_worktree_db (zero-IO missing fast path, NOFOLLOW/confinement, workspace_root canonicalize_macos_var, schema/semantics/capability, adapter & manifest digest verification), wired into overlay::boundary_entry, and propagated explicit code_db override through services.rs, worktree_db.rs, and lint_domain/check.rs while keeping delta overlays fail-closed.
- subtask_ref: worktree-framework-pack-db-test
  title: Add Git worktree integration test adding .acdd/frameworks/*.yaml, running build, and querying/linting via --db, and update limits-and-freshness.md
  status: completed
  evidence: Added linked_workspaces::standalone_worktree_db_bypasses_overlay_drift_while_overlay_stays_fail_closed (passing in 1.70s) covering custom .acdd/frameworks/*.yaml cold build, standalone DB bypass/overview/delta, OVERLAY_POLICY_DRIFT on drifted overlay, stale DB fallback, DB_WORKSPACE_ROOT_MISMATCH, symlink refusal, and PRIMARY_INDEX_MISSING; updated docs/runbooks/limits-and-freshness.md.
receipt:
  run_id: PF-012-scale-safe-in-20261225233531-2168662-1
  node_cursor: root:standalone-worktree-db-overlay-bypass.deliver
  gate_id: deliver
  worker_id: pf012-t2-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: dcb2eb589e8e6e96a6ffdff0755093a90e80205e
  committed_oid: 1f9d3edfce9d506e4c2892ea43ea877da70443e3
  accepted_at: 2026-12-26T01:29:46.075Z
  need_proofs:
    standalone-worktree-db-overlay-bypass.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/facade/standalone.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/writer/delta.rs'' relates to ''crates/acdd-index/src/db/facade/overlay.rs'' (15 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/adapters/adapter_source_boundary.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/mcp/harness_contract.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=9628c0040e6300da2e2b8a2286c203e0aeb8e8743839fa25ed12c807add0aa29;live_files_digest=5b2308215e8189cfc7ad991826f39f5f0884e9eb86a62f6123e63e2eb206daee
  rollup:
    verified_invariants:
      applicable:
      - 'INV-STANDALONE-WORKTREE-DB-DIRECT: Explicit `--db` or valid worktree-local standalone DB matching worktree root and digests reads directly; `<primary>/.acdd/overlays/*.sqlite` remains strictly fail-closed on drift.'
      verified: []
    review_summary: 'feat(PF-012): bypass overlay drift on explicit or matching standalone worktree DB while keeping delta overlays fail-closed'
```

- **Wave**: `0` | **Budget**: `~160` net production LOC. Escalate before `~240`.

### task: admission-outcomes-and-graceful-skip

```yaml
task_ref: admission-outcomes-and-graceful-skip
target: Replace the three duplicated max_file_bytes hard-fail checks in scanner with one AdmissionOutcome (Admit | Skip(Oversized | Unreadable | Binary)), persist non-indexed status rows via ingest/pipeline writers, and surface skipped files and tracked-file directory coverage in code_map_overview
scope:
- crates/acdd-core/src/contracts/facts.rs
- crates/acdd-index/src/scanner/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/db/facade/codemap.rs
- crates/acdd-index/src/db/facade/overlay.rs
- crates/acdd-index/src/db/writer/
- crates/acdd-index/src/db/reader/
- crates/acdd-index/src/db/source.rs
- crates/acdd-index/src/db/symbols/search/mod.rs
- crates/acdd-index/src/db/test_scope.rs
- crates/acdd-index/src/db/traversal/change_impact/snapshot.rs
- crates/acdd-index/src/db/traversal/duplicates/mod.rs
- crates/acdd-index/src/db/analyze/common.rs
- crates/acdd-index/src/db/analyze/score/axes.rs
- crates/acdd-index/src/db/lint/catalog/rules.rs
- crates/acdd-index/src/db/lint/docs_lint.rs
- crates/acdd-index/src/db/lint/types/mod.rs
- crates/acdd-index/src/db/lint/syntax/mod.rs
- crates/acdd-index/src/db/lint/hygiene/production_paths.rs
- src/format/discovery/
- src/mcp/server/admission.rs
- src/state_bridge/lint_domain/check.rs
- src/state_bridge/worktree_db.rs
- tests/core/
- tests/framework_manifests/support/virtual_workspace.rs
- tests/query_context/
depends_on:
- resolved-adapter-threading-and-compiled-ignores
- standalone-worktree-db-overlay-bypass
tags:
- default
invariants:
- 'INV-ADMISSION-SINGLE-OWNER: Both cold and delta paths call one scanner admission function; oversized files skip with recorded status (filtered cleanly from duplicates, score axes, lint/test readers, and freshness/Merkle verification) while `max_total_bytes` stays a hard stop.'
acceptance_criteria:
- 'AC-1: GIVEN a file exceeding `max_file_bytes`, WHEN default `acdd build` and `acdd query overview` run, THEN build succeeds, the oversized file is recorded as skipped and surfaced in overview, skipped files produce zero false file-duplicates or score distortion, freshness catches skipped-file edits, and `max_total_bytes` still fails closed.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: single-admission-owner
  title: Consolidate cold and delta size/read checks into one AdmissionOutcome function persisting skipped status rows in ingest/pipeline_session
  status: completed
  evidence: Unified scanner admission owner in crates/acdd-index/src/scanner/admission.rs with FileStatus/AdmissionSkipReason closed wire enums, persisted skipped rows across cold/delta/overlay writers and ADR 0008 Merkle projection, guarded all non-join files readers to status='indexed', and consolidated the 3 host inventory-diff loops.
- subtask_ref: overview-skipped-and-coverage-summary
  title: Surface skipped files and tracked-file indexed share by top-level directory in db/reader and format/discovery/overview.rs with tests
  status: completed
  evidence: Added skipped_files summary and read-only Git tracked directory_coverage in db/reader/search.rs and Markdown rendering in src/format/discovery/overview.rs; verified via scanner_guard_limits (11/11 pass) including cold==delta Merkle parity, 0 false file duplicates, overview skipped reporting, and max_total_bytes hard stop.
receipt:
  run_id: PF-012-scale-safe-in-20261225233531-2168662-1
  node_cursor: root:admission-outcomes-and-graceful-skip.deliver
  gate_id: deliver
  worker_id: pf012-t3-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 1211dfc6a07ee42a22f19c4e10b55b0d0ff02ee5
  committed_oid: e079d67ab4c41097f3ec2820c4dc23418929d1f3
  accepted_at: 2026-12-26T03:59:21.556Z
  need_proofs:
    admission-outcomes-and-graceful-skip.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/facts.rs:190 — new public callable `skip_reason`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/facts.rs:211 — new public callable `into_status`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/codemap.rs:216 — new public callable `skipped_files`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/writer/pipeline_session.rs:65 — new public callable `skipped_files`'
        - '[edit_pulse.new_file] crates/acdd-index/src/scanner/admission.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/scanner/admission.rs:69 — new public callable `status`'
        - '[xray.cochange] untouched sibling ''src/state_bridge/services.rs'' relates to ''src/state_bridge/worktree_db.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/adapters/adapter_source_boundary.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/scope.rs'' relates to ''tests/core/fact_persistence.rs'' (12 shared commits/callees)'
        execution_digest_salt: index_generation=446a9f0764f09b258f70c39b613720f726060d094a5171a65ba1973107c60ecc;live_files_digest=8fd9b3cdabe4a0c28f594545a0dafcb03871ea64a4c9f3a667d6f5a8640a43fc
  rollup:
    verified_invariants:
      applicable:
      - 'INV-ADMISSION-SINGLE-OWNER: Both cold and delta paths call one scanner admission function; oversized files skip with recorded status (filtered cleanly from duplicates, score axes, lint/test readers, and freshness/Merkle verification) while `max_total_bytes` stays a hard stop.'
      verified: []
```

- **Wave**: `1` | **Budget**: `~310` net production LOC. Escalate before `~420`.

### task: content-shape-role-and-data-fact-budget

```yaml
task_ref: content-shape-role-and-data-fact-budget
target: Classify minified bundles (*.min.{js,css} and extreme line-density content shape) as FileRole::Generated using centralized limits (overridable via file_roles:), and cap per-file CONFIG_DATA non-module fact inflation keeping module nodes and reporting syntax.fact_budget_exceeded
scope:
- crates/acdd-core/src/contracts/limits.rs
- crates/acdd-core/src/file_roles.rs
- crates/acdd-index/src/scanner/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/db/lint/syntax/
- tests/core/
- tests/query_context/
depends_on:
- admission-outcomes-and-graceful-skip
tags:
- default
invariants:
- 'INV-BUDGET-DEGRADES-NOT-ABORTS: Minified files classify as `FileRole::Generated` (overridable via `file_roles:`) and bulk `CONFIG_DATA` files above the per-file fact budget keep module nodes without key-node explosion.'
acceptance_criteria:
- 'AC-1: GIVEN `three.min.js` (or dense single-line JS) and an explicit `file_roles.production` override, THEN default classifies as `Generated` and override restores `Production`.'
- 'AC-2: GIVEN a 10k-key JSON locale file, THEN extraction caps non-module facts cleanly, keeps the module node, and reports `syntax.fact_budget_exceeded`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: content-shape-generated-role
  title: Add centralized minified/content-shape thresholds in limits.rs and wire GeneratedEvidence::MinifiedShape into FileRoleClassifier
  status: completed
  evidence: limits::ingestion thresholds and GeneratedEvidence::MinifiedShape in crates/acdd-core/src/file_roles.rs; covered by tests/core/file_roles.rs classifier matrix. Accepted by impl_review (pf012-t4-impl-rev-r1-opus) and arch_review (pf012-t4-arch-rev-r1-neon) on tree 37037762bb85503d06516d2184ea197f81e8d4cb. Status recorded at deliver by pf012-t4-deliver-1.
- subtask_ref: config-data-fact-budget
  title: Enforce per-file CONFIG_DATA fact cap keeping module nodes with unit and integration tests
  status: completed
  evidence: enforce_config_data_fact_budget in crates/acdd-index/src/pipeline/shared.rs and syntax.fact_budget_exceeded reporting; covered by tests/query_context/lint_guards.rs. Accepted by impl_review (pf012-t4-impl-rev-r1-opus) and arch_review (pf012-t4-arch-rev-r1-neon) on tree 37037762bb85503d06516d2184ea197f81e8d4cb. Status recorded at deliver by pf012-t4-deliver-1.
receipt:
  run_id: PF-012-scale-safe-in-20261225233531-2168662-1
  node_cursor: root:content-shape-role-and-data-fact-budget.deliver
  gate_id: deliver
  worker_id: pf012-t4-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 37037762bb85503d06516d2184ea197f81e8d4cb
  committed_oid: 79cf6fd4caaeff41b5672dedf74732988b5ad599
  accepted_at: 2026-12-26T04:52:23.144Z
  need_proofs:
    content-shape-role-and-data-fact-budget.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/types/mod.rs'' relates to ''crates/acdd-index/src/db/lint/syntax/mod.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/perf_io.rs'' relates to ''crates/acdd-index/src/db/lint/syntax/mod.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/design_depth/universal.rs'' relates to ''crates/acdd-index/src/db/lint/syntax/mod.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=22c7a108c508e464126d1a5ab61a61de14371cf5e933d61b769360c47523d626;live_files_digest=21b211d3d64d514b5bd6fdd3dc79656634d0bf06dcb2f44816696336a746797f
  rollup:
    verified_invariants:
      applicable:
      - 'INV-BUDGET-DEGRADES-NOT-ABORTS: Minified files classify as `FileRole::Generated` (overridable via `file_roles:`) and bulk `CONFIG_DATA` files above the per-file fact budget keep module nodes without key-node explosion.'
      verified: []
```

- **Wave**: `2` | **Budget**: `~210` net production LOC. Escalate before `~300`.

### task: graph-budget-degradation-and-telemetry

```yaml
task_ref: graph-budget-degradation-and-telemetry
target: Collapse zero-edge isolated nodes in PageRank and degrade acdd score gracefully above cap, add shared reachability memoization for test_without_production_path, per-rule lint budget slices into partial_rules and role-filtered lint source iteration, expose link_wait_ms in build telemetry (including pipeline/cold.rs), profile docs FTS and slow extraction hotspots, and watch both contextunity-test-* and acdd-* temp prefixes in CI scripts
scope:
- crates/acdd-core/src/contracts/limits.rs
- crates/acdd-index/src/pipeline/cold.rs
- crates/acdd-index/src/db/analyze/
- crates/acdd-index/src/db/lint/
- crates/acdd-index/src/db/writer/mod.rs
- scripts/check-full-repo.sh
- scripts/test-macos-ssh.sh
- tests/query_context/
- tests/acdd/
depends_on:
- content-shape-role-and-data-fact-budget
tags:
- default
invariants:
- 'INV-BUDGET-DEGRADES-NOT-ABORTS: PageRank never aborts `acdd score`, and a single slow lint rule degrades into `partial_rules` without timing out remaining rules.'
- 'INV-BUILD-PHASES-SUM: Build stats expose `link_wait_ms` and reconcile against `elapsed_ms`; CI leak checks watch both `contextunity-test-*` and `acdd-*`.'
acceptance_criteria:
- 'AC-2: GIVEN a graph with >100k isolated nodes, THEN PageRank completes via closed-form isolated collapse (and degrades cleanly above connected cap) and lint skips Generated/Documentation/over-budget data files in source-reading rules with shared production_paths memoization and per-rule partial_rules budgets.'
- 'AC-4: GIVEN a cold build, THEN `link_wait_ms` is emitted and phase sums reconcile with `elapsed_ms`, docs FTS and slow extraction profiles are recorded, and CI scripts verify zero leaks on both `contextunity-test-*` and `acdd-*`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: pagerank-memo-and-lint-budgets
  title: Implement exact isolated-node collapse in PageRank, score degradation, shared production_paths memoization, per-rule lint budgets into partial_rules, and role-filtered source iteration
  status: completed
  evidence: 'PageRank isolated-node collapse & uniform score fallback (acdd-index --lib 2/2, query_context pagerank 8/8), types/mod.rs split 1017->750, #3498 CONFIG_DATA module guard (query_context 1/1), O(|V|+|E|) reverse-BFS in production_paths, per-rule budget slices in registry.rs, role-filtered lint hydration'
- subtask_ref: build-telemetry-profiling-and-tmp-leak-guard
  title: Expose link_wait_ms in writer/cold.rs build stats, profile docs FTS and slow extraction, expand CI temp-leak checks to acdd-* alongside contextunity-test-*, and add tests
  status: completed
  evidence: link_wait_ms emitted from db/writer/mod.rs and publish_ms from pipeline/cold.rs reconciling with elapsed_ms, CI leak guards watch both contextunity-test-* and acdd-* without run_tmp self-collision (tests/acdd 1/1, commitment_integrity 15/15)
receipt:
  run_id: PF-012-scale-safe-in-20261225233531-2168662-1
  node_cursor: root:graph-budget-degradation-and-telemetry.deliver
  gate_id: deliver
  worker_id: pf012-t5-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 13921efa10d647ea6d5be81c3917fd0a0a261f08
  committed_oid: f101e40b7862f54b8a4a266fe2069e1b7f7fd8aa
  accepted_at: 2026-12-26T06:37:02.088Z
  need_proofs:
    graph-budget-degradation-and-telemetry.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/analyze/hotspots.rs:64 — new public callable `score_for`'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/scope.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/violation.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta.rs'' relates to ''crates/acdd-index/src/pipeline/cold.rs'' (14 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/eval.rs'' relates to ''crates/acdd-index/src/db/lint/mod.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs'' relates to ''crates/acdd-index/src/db/lint/syntax/cognitive.rs'' (10 shared commits/callees)'
        execution_digest_salt: index_generation=66772f093faf7e598c4f71b2a603931385786bf290dc5a11d15d9ec267827765;live_files_digest=0181d0cce4b3d2d3d9c31d0bfa5a7d68a97c0275b21385884ca8f7d543cca413
  rollup:
    verified_invariants:
      applicable:
      - 'INV-BUDGET-DEGRADES-NOT-ABORTS: PageRank never aborts `acdd score`, and a single slow lint rule degrades into `partial_rules` without timing out remaining rules.'
      - 'INV-BUILD-PHASES-SUM: Build stats expose `link_wait_ms` and reconcile against `elapsed_ms`; CI leak checks watch both `contextunity-test-*` and `acdd-*`.'
      verified: []
```

- **Wave**: `3` | **Budget**: `~280` net production LOC. Escalate before `~380`.

### task: live-corpus-gate-and-docs

```yaml
task_ref: live-corpus-gate-and-docs
target: Create the shared read-only layout-preserving live-repository verification script, pin manifest (7 real repos including contextunity-ext-commerce plus contextunity-acdd), manifest-embedded repo configs, and explicit pass/fail diff/tolerance rules, update CLI/config docs, and record the PF-012 baseline verification report
scope:
- scripts/
- docs/reference/configuration.md
- docs/reference/cli.md
- docs/reference/mcp-tools.md
- ROADMAP.md
extended_scope:
- path: tests/core/reader_row_limits.rs
  reason: update stale Task 5 assertion expecting 60s WorkspaceScan when per-rule pass slice is 15s PER_RULE_PASS_BUDGET (#3540)
depends_on:
- graph-budget-degradation-and-telemetry
tags:
- default
invariants:
- 'INV-ADMISSION-SINGLE-OWNER: Live-corpus verification exports pinned commits read-only via layout-preserving `git archive` into scoped temp directories with manifest-embedded configs, explicit pass/fail diff/tolerance rules, and `BEFORE == AFTER` cleanup.'
acceptance_criteria:
- 'AC-5: GIVEN the live-corpus verification script and pin manifest, WHEN run across available pinned checkouts plus `contextunity-acdd`, THEN Omarchy zero-config build, score, full lint, and `--config docs check` succeed with zero temp leaks, explicit pass/fail baseline rules pass, and `contextunity-acdd` remains at 0 findings.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: live-corpus-script-and-pins
  title: Add scripts/verify-live-corpus.sh, 7-repo pin manifest with embedded clean configs, layout-preserving linked_workspaces export, and pass/fail diff/tolerance rules
  status: completed
  evidence: Added scripts/verify-live-corpus.sh, scripts/live-corpus/manifest.json (7 pinned repos + contextunity-acdd), and scripts/live-corpus/configs/omarchy.yaml; verified read-only git archive export, confined --config docs check, and BEFORE==AFTER temp cleanup (0 leaks).
- subtask_ref: docs-and-pf012-corpus-baseline
  title: Update docs/reference/{configuration,cli}.md and capture verified PF-012 live-corpus baseline across all 7 real repos + contextunity-acdd
  status: completed
  evidence: 'Updated docs/reference/{configuration,cli,mcp-tools}.md per #3493/#3400; captured verified PF-012 baseline across all 7 real repos + contextunity-acdd (score=100.0, errors=0, warnings=0, partial=0, docs_rc=0; omarchy docs_rc=0, partial=0).'
receipt:
  run_id: PF-012-scale-safe-in-20261225233531-2168662-1
  node_cursor: root:live-corpus-gate-and-docs.deliver
  gate_id: deliver
  worker_id: pf012-t6-deliver-1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: d7e41656f7cc61bcd0f776c2dd58df8b5a7df120
  committed_oid: 4cf3eb10f7024d31f2ea92f12e28cdf821ca8cea
  accepted_at: 2026-12-26T08:03:14.991Z
  need_proofs:
    live-corpus-gate-and-docs.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] scripts/live-corpus/configs/omarchy.yaml:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] scripts/live-corpus/manifest.json:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] scripts/verify-live-corpus.sh:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] scripts/verify-live-corpus.sh:17 — new public callable `usage`'
        - '[edit_pulse.new_public_symbol] scripts/verify-live-corpus.sh:61 — new public callable `is_uint`'
        - '[edit_pulse.new_public_symbol] scripts/verify-live-corpus.sh:62 — new public callable `is_num`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/registry.rs'' relates to ''docs/reference/mcp-tools.md'' (7 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/commitment_integrity/state_boundaries/host_isolation_fences.rs'' relates to ''tests/core/reader_row_limits.rs'' (7 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/coverage_diagnostics.rs'' relates to ''tests/core/reader_row_limits.rs'' (7 shared commits/callees)'
        execution_digest_salt: index_generation=d182f55b14425d2059eb88ae1a503c0678273c3fc7ed76ada16a17cb8b952c57;live_files_digest=04e516044a8d9a89c63ba04a8405fa180c363ceede340a32b938f55e3d922a0d
  rollup:
    verified_invariants:
      applicable:
      - 'INV-ADMISSION-SINGLE-OWNER: Live-corpus verification exports pinned commits read-only via layout-preserving `git archive` into scoped temp directories with manifest-embedded configs, explicit pass/fail diff/tolerance rules, and `BEFORE == AFTER` cleanup.'
      verified: []
```

- **Wave**: `4` | **Budget**: `~110` net production LOC (script + docs). Escalate before `~180`.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, `cargo test --workspace --all-targets`, plus `./scripts/verify-live-corpus.sh --milestone PF-012` (7 pinned real repos + `contextunity-acdd` self-check).

## Risks

| Risk | Control |
|---|---|
| Content-shape `FileRole::Generated` misclassifies compact hand-written data files. | Centralize thresholds in `contracts/limits.rs`, record explicit reason, and preserve `file_roles.production` override precedence. |
| Standalone worktree `--db` bypass weakens `OVERLAY_POLICY_DRIFT` for real delta overlays. | Gate bypass strictly on explicit standalone DB matching the worktree's own `workspace_root`, `adapter.digest`, and `manifest_digest`; retain negative test asserting drifted overlay mode still fails closed. |
| Changing documentation FTS sealing violates ADR 0008. | Measure and profile docs FTS only; make zero weakening changes to deterministic Merkle sealing. |
