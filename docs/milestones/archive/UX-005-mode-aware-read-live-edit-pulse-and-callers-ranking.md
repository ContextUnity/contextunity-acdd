---
id: UX-005-mode-aware-read-live-edit-pulse-and-callers-ranking
title: Mode-aware acdd_read pre-edit shields, read-only <25ms acdd lint --live-edit & code.edit_pulse overlay, and inbound_callers search ranking
doc_type: contract
status: completed
depends_on:
- AC-006-universal-repository-memory-synthesis
- UX-004-mcp-tool-surface-consolidation
- AC-011-governance-enforcement-and-review-loop-integrity
- LN-001-canonical-owner-lint-rules
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/ports.rs
- crates/acdd-index/src/typed_facts/skeletons.rs
- crates/acdd-index/src/db/lint/
- crates/acdd-index/src/db/symbols/
- crates/acdd-index/src/db/reader/
- src/engine/reader.rs
- src/state_bridge/code_domain/
- src/cli/
- src/format/
- src/mcp/tools/
- skills/acdd/
- docs/adr/0006-budgeted-gate-context-and-dual-surface-parity.md
- docs/reference/
- website/
- tests/query_context/
- tests/mcp/
- tests/acdd/
- ROADMAP.md
- CHANGELOG.md
- docs/milestones/UX-005-mode-aware-read-live-edit-pulse-and-callers-ranking.md
invariants:
- 'INV-READONLY-LIVE-EDIT-OVERLAY: evaluate_edit_pulse opens code-map.sqlite strictly SQLITE_OPEN_READ_ONLY with a short bounded busy-timeout (zero exclusive flock, zero WAL checkpoints, zero FileIdentity invalidation of concurrent swarm readers) and parses confined in-scope edited files in memory via ast::extract_typed, completing 1-3 file checks in <= 30ms without decoding 10MB local_facts blobs and falling back cleanly (never hanging or erroring) when code-map.sqlite is missing, locked, or pre-UX-005.'
- 'INV-ADVISORY-HALF-EDITED-SAFE: Post-edit feedback (acdd lint --live-edit, acdd_read mode="delta", and code.edit_pulse) is strictly advisory (always exit 0, zero stdout bytes when clean) and suppresses half-edited multi-file reachability noise (dead_tails, phantom_tested, unused_public_api, dangling_calls, raw unresolved, forbid_cycles, must_implement, deep boundary_entry), evaluating only selector-filtered AstPattern, direct lexical ForbidDependency / AllowOnlyDependencies / SingleOwner imports/calls, syntax rules, #[cfg(test)]/test-excluded asymmetric clones + top-2 reuse_hints, broken doc anchors, and baseline-diffed signature_changed -> external_callers + covering_tests.'
- 'INV-MODE-AWARE-READ-SURFACES: acdd_read tailors graph_pulse and governance hints strictly over code-map.sqlite + Adapter architecture config (respecting ARCH-INDEX-SPEC-ENTRY / AR-007 readiness with zero direct acdd-spec memory loading in reader.rs, leaving specs.memories to acdd context / StateBridge): outline surfaces zones + matching ARCH-* IDs + INV-* summaries + caller radius; snippet surfaces exact INV-* rules + concrete --test targets + trait siblings; lines surfaces protected_paths/archive/doc tags + file ARCH-* rules; search adds batched enclosing_symbol + [prod]/[test] markers; delta surfaces compact edit_pulse; code_map_query(search) and unified acdd_search compute batched inbound_callers counts, and consolidating code_map_search + search_docs into acdd_search reduces BUILTIN_MCP_TOOLS from 18 to 17.'
- 'INV-COMPACT-READ-AND-LENS-BUDGET: Pre-edit governance hints in graph_pulse stay <= 250 bytes (UTF-8 is_char_boundary safe) within ADR 0006 acdd_read inline caps (<= 9,000 B), MCP Server deduplicates repeated/sequential acdd_read calls on an unchanged (path, sha256) strictly within a 60-second TTL window (omitting repeated governance/suggested_calls metadata, shortening identical slice repeats, and adding a 1-line tip on >= 2 sequential slices before auto-expiring after 60s), --live-edit caps output at <= 6 deterministic priority-ordered lines (error/clone -> signature_changed -> reuse_hints -> docs), and empty code.edit_pulse lenses omit cleanly with zero tokens on ClaimResp / acdd context.'
acceptance_criteria:
- 'AC-01: GIVEN a workspace indexed with code-map.sqlite and versioned sidecar statement_skeletons storing compact (hash, skeleton_hash, token_count, line, end_line) tuples, WHEN evaluate_edit_pulse inspects 1-3 confined paths (covering literal-differing clones, #[cfg(test)] isolation, temporary Tree-sitter parse errors, ARCH-CORE-PURE-NO-IO import violations, baseline pub signature changes including unborn HEAD/untracked new files, broken documented symbols, and cold/missing/pre-UX-005 fallback DBs), THEN it executes strictly read-only with zero SQLite write locks, avoids decoding local_facts when versioned skeletons exist, emits deterministic <= 6-line priority-ordered advisory findings (or skips deleted/ignored/symlink-escaping/clean files silently), and omits dead_tails/dangling_calls/cycles.'
- 'AC-02: GIVEN a source file governed by INV-* invariants, ARCH-* lint rules, protected_paths, and covering tests, WHEN acdd_read runs in outline, snippet, lines, search (including directory/glob paths), and delta modes over CLI and MCP, THEN each mode emits its tailored pre-edit or post-edit governance hints within ADR 0006 UTF-8-safe byte caps using zero N+1 DB queries, code_map_query(search) and unified MCP acdd_search (replacing code_map_search + search_docs, reducing BUILTIN_MCP_TOOLS from 18 to 17) include batched inbound_callers counts per hit and support scope="all"|"code"|"docs"|"rules"|"config" federated categorized search, and code_map_overview reports applicable directory lint zones and active lint rules without violating ARCH-INDEX-SPEC-ENTRY.'
- 'AC-03: GIVEN PostToolUse hook execution of acdd lint --live-edit <paths...> (including worktree root-DB fallback, multi-file batches, and unindexed/non-code paths), top-level CLI acdd search <query> [--scope all|code|docs|rules|config], actionable schema/flag hints on acdd submit / acdd blackboard errors, and active-run acdd context with code.edit_pulse (including memory-owner overlap surfaced at the bridge tier), WHEN no findings trigger, THEN CLI --live-edit emits zero stdout bytes with exit 0 and empty code.edit_pulse omits cleanly; WHEN findings exist, THEN CLI --live-edit emits <= 6 priority-ranked advisory lines (exit 0), acdd search returns compact categorized hits across symbols/docs/rules/config, invalid submit/blackboard invocations emit actionable schema hints, and code.edit_pulse renders within budget preserving the 17-tool MCP surface.'
- 'AC-04: GIVEN completed UX-005 tests inside existing canonical matrices (tests/query_context/, tests/mcp/, tests/acdd/, zero inline FS/tempdir crate tests) plus reconciled ADR 0006, reference docs, skills/acdd/, website/, ROADMAP.md, and CHANGELOG.md, WHEN acdd lint --categories all, acdd validate, acdd docs check (touched pages), ./website/build.sh --check, and workspace test suites run, THEN all pass with zero regressions and zero new Cargo dependencies.'
required_skills:
- acdd
- contract-planning
- code-quality
- test-suite-rules
- agent-instructions
closure:
  status: completed
  closed_at: 2026-12-05T19:27:42.617Z
  target_base: dev
  target_base_commit: 884adee5c266718a476ce9e49ed3c2c00f024278
  task_receipts:
    cli-submit-blackboard-error-hints:
      run_id: UX-005-mode-aware-re-20261201221732-3483787-1
      node_cursor: root:cli-submit-blackboard-error-hints.deliver
      gate_id: deliver
      worker_id: deliver-wave0b-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 14fb89c6f6f2d34f6485e91e33a11d55226ded98
      committed_oid: 50c845eab83c5fbe2af30bd42dfd39901ea1a3fc
      accepted_at: 2026-12-02T04:52:53.413Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    docs-skills-and-website-reconciliation:
      run_id: UX-005-mode-aware-re-20261201221732-3483787-1
      node_cursor: root:docs-skills-and-website-reconciliation.deliver
      gate_id: deliver
      worker_id: deliver-wave4-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 16532d6dd3506a13fd4370a04755a856a7ce301a
      committed_oid: bba60f95afc64bcaa4d9e8e9bb47132362a17ad6
      accepted_at: 2026-12-05T18:57:16.949Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
        review_summary: 'docs(skills,website): reconcile UX-005 acdd_search, pre_edit_shield, and live-edit docs'
    governance-and-search-callers-queries:
      run_id: UX-005-mode-aware-re-20261201221732-3483787-1
      node_cursor: root:governance-and-search-callers-queries.deliver
      gate_id: deliver
      worker_id: deliver-wave1-1
      claim_revision: 1
      contract_revision: 5
      candidate_tree: 69ad7785229baf3b767d24fbd0e162ac2ca87b4b
      committed_oid: 707eaf3912bcfd5a12a97606e91f2892152adbdc
      accepted_at: 2026-12-02T13:23:07.559Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    live-edit-cli-search-and-context-lens:
      run_id: UX-005-mode-aware-re-20261201221732-3483787-1
      node_cursor: root:live-edit-cli-search-and-context-lens.deliver
      gate_id: deliver
      worker_id: deliver-wave3-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 2f2453f3f91839fba704171f7c5059bab91cd9c7
      committed_oid: 2c387f064b11e906c353560346c179216ba77a85
      accepted_at: 2026-12-05T18:43:22.228Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
        review_summary: 'feat(cli,bridge): add acdd lint --live-edit, federated acdd search, and code.edit_pulse lens'
    mode-aware-reader-and-search-format:
      run_id: UX-005-mode-aware-re-20261201221732-3483787-1
      node_cursor: root:mode-aware-reader-and-search-format.deliver
      gate_id: deliver
      worker_id: deliver-wave2-1
      claim_revision: 1
      contract_revision: 6
      candidate_tree: b29afcae76426cc73191f4869530a44963f93589
      committed_oid: 0f6862f9285451f6727a131cfa62b8a704f44368
      accepted_at: 2026-12-05T18:23:13.058Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
        review_summary: 'feat(reader,mcp): mode-aware acdd_read shields and unified acdd_search formatting'
    readonly-edit-pulse-and-compact-skeletons:
      run_id: UX-005-mode-aware-re-20261201221732-3483787-1
      node_cursor: root:readonly-edit-pulse-and-compact-skeletons.deliver
      gate_id: deliver
      worker_id: deliver-wave0a-1
      claim_revision: 1
      contract_revision: 4
      candidate_tree: 12af566e52013d3ff5edef79661a20cadb1d258a
      committed_oid: ea7b7326a68ab6750085f5132c4f5b41853a0d39
      accepted_at: 2026-12-02T11:43:36.031Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - |-
      UX-005 Blueprint Architecture Decisions:
      1. Canonical Owners (INV-SINGLE-OWNER):
         - Compact skeletons & cache: bump STATEMENT_SKELETONS_MAGIC to 0x02 storing (hash, skeleton_hash, token_count, line, end_line) in db-free codec + preserve decode_statement_skeletons compatibility + add full-tuple decoder; bump ExtractionCache to MAGIC_V7 to regenerate v2 skeletons; duplicates/similarity.rs prefers v2 skeletons and falls back to local_facts for missing/v1 rows.
         - Read-only edit pulse: evaluate_edit_pulse in crates/acdd-index/src/db/lint/ owns all post-edit advisories (<= 6 priority lines, SQLITE_OPEN_READ_ONLY + short busy timeout + primary-root fallback, AST-only fallback when no DB, RAM extract_typed with parse-error tolerance, checked_child + WorkspacePathPolicy confinement, prod/#[cfg(test)] isolation, single-file selector rules only, batched Git baseline via read_git_blobs_at_paths_batch handling unborn HEAD/untracked files, top-5 external_callers + top-3 covering_tests on pub signature changes, broken doc links; omits dead_tails/phantom_tested/unused_public_api/dangling_calls/cycles/must_implement/boundary_entry).
         - Pre-edit reader/search: db/reader/ owns ARCH-*/INV-* governance summaries, lint-zone/active-rule overview data (via MetadataKey::Adapter + indexed acdd-rule docs), and batched enclosing_symbol range lookup; db/symbols/ owns batched json_each inbound_callers across both search_results_with_navigation and search_with_options, plus federated search (code/docs/rules/config).
      2. Strict Layer & Isolation Fences:
         - Keep 18 BUILTIN_MCP_TOOLS unchanged; no new Cargo deps.
         - ARCH-INDEX-SPEC-ENTRY & AR-007 readiness: src/engine/reader.rs and crates/acdd-index/ stay free of acdd-spec memory discovery; CodeDomainProvider (bridge_code) implements code.edit_pulse + memory-owner overlap without importing bridge_docs/bridge_spec (ARCH-BRIDGE-CODE-ISOLATION).
         - Keep MCP 60s-TTL session dedup cache on Server (src/mcp/server/types.rs + src/mcp/tools/), keeping src/engine/reader.rs (ARCH-ENGINE-PURE) free of rmcp/async state.
      3. Disjoint Scopes & Autonomous extend-scope Plan:
         - Wave 0 extend-scope: crates/acdd-index/src/{typed_facts/mod.rs,db/writer/cache.rs,db/writer/cache/tests.rs}, tests/acdd/mod.rs (registering Wave 1 module). Budget set to 450 net prod LOC across the 4 acdd-index sub-seams (reusing collect_symbol_duplicates & governing_invariants_for_scope).
         - Wave 1A extend-scope (disjoint from 1B): src/mcp/server/types.rs (for Server-owned dedup cache) and optionally src/format/presentation.rs (if render_acdd_read header customizes graph_pulse); overview uses Wave 0 db/reader fields so src/state_bridge/overview.rs stays untouched.
         - Wave 1B (--live-edit / acdd search / CLI hints / code.edit_pulse): strictly disjoint from 1A; --live-edit bypasses ensure_fresh_worktree_index and exits 0 with 0 stdout bytes when clean; acdd search delegates to Wave 0 federated search (Wave 1B tests verify JSON buckets + DiscoveryKind::Search while Wave 1A updates DiscoveryKind::Search markdown); .acdd/workflows/default.yaml remains protected (global gates_patch wiring deferred to polish or coordinator authorization).
    - |-
      UX-005 Revised Architectural Decision (closing #721 F1-F6 after synced 6-task DAG + Option A opt-in activation):
      1. Strict Read-Only Snapshot Admission & Transport Bypass (F1): Add a confined strict read-only snapshot admission helper in crates/acdd-index/src/db/reader/open.rs using only SQLITE_OPEN_READ_ONLY | NOFOLLOW (or ?immutable=1 when WAL is absent/empty), short bounded busy_timeout, zero SQLITE_OPEN_READ_WRITE fallback, and workspace/schema identity validation; expose a worktree-plus-primary fallback wrapper in src/state_bridge/common.rs. Route CLI live-edit lint, CLI delta read (bypassing open_locked), MCP acdd_read delta mode (bypassing server.read_with_adapter refresh/lock admission), and code.edit_pulse through this strict seam before any lock/refresh/rebuild.
      2. Independent AC/DAG Partitioning (F2, F3, F6):
         - Wave 0A (readonly-edit-pulse-and-compact-skeletons, AC-01): statement_skeletons v2 compact tuples + ExtractionCache bump + skeleton-first duplicate loader with local_facts fallback + strict open.rs snapshot admission + read-only evaluate_edit_pulse in db/lint/, co-evolving docs/architecture/{performance,cross-platform}.md and verified in tests/query_context/live_edit_pulse.rs on a pipeline::build production index (F5: <= 25ms typical target under <= 30ms hard invariant ceiling, proving v2 sidecar production, local_facts bypass, and v1/cold fallback discrimination).
         - Wave 0B (cli-submit-blackboard-error-hints, AC-03 diagnostics): independent actionable schema/flag hints in src/cli/dispatch_state.rs + tests/acdd/submit_blackboard_hints.rs.
         - Wave 1 (governance-and-search-callers-queries, AC-02 DB producers): db/reader/{mod,inspect,search,types}.rs governance/zones/batched enclosing_symbol + db/symbols/ batched inbound_callers + federated search, co-evolving docs/architecture/indexing.md and registering tests/mcp/mode_aware_read.rs.
         - Wave 2 (mode-aware-reader-and-search-format, AC-02 engine/MCP/formatters): src/engine/reader.rs ReadMode shields & delta pulse, MCP delta non-rebuild bypass in src/mcp/tools/, Server 60s dedup cache in src/mcp/server/types.rs, overview zones/rules & DiscoveryKind::Search categorized Markdown/JSON buckets (even with empty symbol nodes) in src/format/discovery.rs, co-evolving ADR 0006 & docs/reference/mcp-tools.md.
         - Wave 3 (live-edit-cli-search-and-context-lens, AC-03): sequenced after Wave 2 so CLI acdd_read delta, federated CLI search Markdown+JSON (bucket-only docs/rules/config proof), and live-edit consume upstream formatters/readers cleanly. Extracts pure specs.memories overlap helper from src/state_bridge/docs_domain/ into src/state_bridge/common.rs (bridge_common) so CodeDomainProvider consumes existing memory-owner overlap facts without violating ARCH-BRIDGE-CODE-ISOLATION (F4). Preserves protected .acdd/workflows/default.yaml under Option A: activates code.edit_pulse as an opt-in workflow context lens tested via explicit --workflow in tests/acdd/live_edit_cli_and_context.rs and documented in docs/reference/{cli,workflows}.md.
         - Wave 4 (docs-skills-and-website-reconciliation, AC-04): reconciles skills/acdd/, website/, ROADMAP.md, CHANGELOG.md and runs full workspace verification gates.
    - |-
      UX-005 Final Architectural Decision (closing #724 findings 1-3 + preserving #721 closures):
      1. Strict Non-Mutating, Stable SQLite Snapshot Admission (closing #724 F1):
         - Remove all `?immutable=1` URI opening on live/mutable workspace DBs (avoids bypassing locking/change detection) and keep zero `SQLITE_OPEN_READ_WRITE` fallback.
         - Confined snapshot admission in `crates/acdd-index/src/db/reader/open.rs` checks header/journal state upfront, admits only non-WAL rollback (`DELETE`) mode snapshots (zero sidecar creation even in writable directories) using plain `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NOFOLLOW`, `PRAGMA query_only = ON`, `PRAGMA trusted_schema = OFF`, short bounded `busy_timeout`, `BEGIN DEFERRED`, `validate_workspace`, metadata validation, and pre/post `FileIdentity` verification.
         - Any WAL-mode DB, inaccessible WAL/SHM candidate, locked DB past bounded timeout, or identity-drifted/foreign DB declines admission cleanly without mutating or creating sidecars and falls back via `src/state_bridge/common.rs` to primary-root or RAM-only AST analysis.
         - `tests/query_context/live_edit_pulse.rs` verifies writable-directory missing-sidecar WAL preservation, read-only inaccessible WAL/SHM fallback, concurrent atomic publication identity stability, and zero SQLite sidecar/write side effects.
      2. Co-Evolved Submit/Blackboard CLI Docs (closing #724 F2):
         - `cli-submit-blackboard-error-hints` (Wave 0B) now owns the submit/blackboard diagnostics update in `docs/reference/cli.md` alongside `src/cli/dispatch_state.rs`; `live-edit-cli-search-and-context-lens` (Wave 3) depends on Wave 0B and updates its own sections of `docs/reference/cli.md` afterward without conflict.
      3. Outline vs Bridge Memory-Overlap Alignment (closing #724 F3):
         - Spec Goal 1 now aligns 1:1 with `INV-MODE-AWARE-READ-SURFACES` and Boundary Matrix: `acdd_read` `outline` surfaces only `code-map.sqlite` + `Adapter` zones/`ARCH-*`/`INV-*` summaries + caller radius (`ARCH-INDEX-SPEC-ENTRY`), while `specs.memories` overlap stays strictly at the `StateBridge` (`code.edit_pulse` via `src/state_bridge/common.rs`) tier under Option A opt-in workflow activation.
    - |-
      UX-005 Architectural Decision (closing #726 TOCTOU race on live delta rollback-to-WAL switch):
      - Verified in `crates/acdd-index/src/db/writer/delta.rs:222-237,463-478`, `src/engine/pipeline/delta.rs:131`, and `src/engine/pipeline/cold.rs:669` that both production index writers acquire and hold the exclusive flock on `<db>.lock` (`cache::exclusive_lock`) across `PRAGMA journal_mode=WAL`, commit, checkpoint, and return to `DELETE` (or atomic cold publication).
      - Close the TOCTOU window in `crates/acdd-index/src/db/reader/open.rs` at the existing strict read-only snapshot admission seam:
        1. Attempt a non-blocking shared flock (`try_lock_shared()` on `<db>.lock` via zero-timeout shared lock / non-mutating check without acquiring exclusive locks or blocking) BEFORE inspecting headers or sidecars.
        2. If `WouldBlock` (writer active and may be switching to WAL) or lock/media access cannot establish safety cleanly, immediately decline DB admission with zero SQLite opens and zero WAL/SHM creation, routing to primary-root or RAM-only AST fallback.
        3. Hold the shared `FileLockGuard` continuously inside `LockedConnection` across header/rollback-mode verification, absent WAL/SHM sidecar checks, `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NOFOLLOW`, `PRAGMA query_only`, `BEGIN DEFERRED`, SQLite's first real transaction read (`metadata`/`validate_workspace`), pre/post `FileIdentity` check, and the entire read-only query scope — preventing any writer from entering `persist_delta` rollback-to-WAL transition until the read completes (while retaining zero `?immutable=1` and zero `READ_WRITE` fallback).
      - Extend `tests/query_context/live_edit_pulse.rs` with the in-place DELETE-to-WAL transition / exclusive `.lock` contention test proving immediate non-blocking fallback and zero WAL/SHM sidecar creation.
    - 'USER_APPROVED Variant A: Consolidate MCP code_map_search + search_docs into unified acdd_search (scope: all|code|docs|rules|config), reducing BUILTIN_MCP_TOOLS from 18 to 17. Owned by Wave 2 (mode-aware-reader-and-search-format, including crates/acdd-core/src/ports.rs) and reconciled in Wave 4 (AGENTS.md, skills/acdd/, website/, ROADMAP.md, CHANGELOG.md). Wave 0A and Wave 0B are unaffected.'
    - 'BUDGET_OVERRIDE: readonly-edit-pulse-and-compact-skeletons (+501 net prod LOC vs 280 blueprint estimate) approved by coordinator. Breakdown is clean, zero-clone, zero-dead-tail shared foundation: edit_pulse.rs (~276 LOC), strict read-only snapshot admission with #726 TOCTOU try_lock_shared guard in reader/open.rs (~130 LOC), v2 skeletons + similarity + cache (~80 LOC), and minimal acdd lint --live-edit CLI wiring (~20 LOC) to satisfy dead_tails.unused_public_api without shims.'
    - |-
      UX-005 Wave 0A Architectural Repair Decision (closing #735 F1-F8; extended scope cr3 admits crates/acdd-core/src/{lock,fs}.rs, crates/acdd-index/src/db/cache.rs, crates/acdd-index/src/{docs,linker/resolution/documentation}.rs):

      1. Live Probe vs Workspace Clones & Priority Order (F1 - edit_pulse.rs, duplicates/similarity.rs, duplicates/baseline.rs):
         - Extend collect_symbol_duplicates (accepting conn: Option<&Connection> and live TypedFacts probe files) as the single canonical similarity/reuse matcher (INV-SINGLE-OWNER). Suppress DB nodes and statement_skeletons/local_facts loads for paths in the live overlay, injecting live Function/Method candidates, live statement_fingerprints, live Impl->contains impl_trait, and live test_line_spans (n.is_test || NodeDetailFlags::from_value(&n.details).has_cfg_test) so edited/new/removed clones are scored against v2 skeletons in DB + each other in RAM (including RAM-only conn: None fallback).
         - Skip clean input: when git_baseline is Some and baseline blob == live source, skip that file cleanly; on dirty baseline-tracked files, compare live callables against base_typed using duplicates/baseline.rs semantics so unchanged pre-existing callables do not act as probes.
         - Enforce priority order per INV-COMPACT-READ-AND-LENS-BUDGET: 0=syntax & Error arch rule, 1=clone, 2=Warn arch rule, 3=signature_changed, 4=reuse_hint (top 2), 5=doc_link, capped at <= 6 lines.

      2. Single-File Governance & Syntax Recovery (F2 - edit_pulse.rs, db/lint/{rules,arch}.rs):
         - Resolve rules via rules::resolve_architecture(conn, request.architecture) + rules::load_all_rules(conn, &arch) when conn is Some (falling back to request.architecture rules when conn is None) so indexed acdd-rule blocks and acdd.yaml/.acdd/lint/ rules both apply.
         - Filter files/nodes with rules::selector_matches_file / selector_matches_node (zones, paths, exclude_paths, languages, symbols, decorators, include_tests against live test_line_spans).
         - AstPattern: delegate to canonical ast::search::PreparedAstMatcher + search_matchers_in_source (respecting include_tests and live test_line_spans) instead of literal substring checks.
         - Single-file ForbidDependency / AllowOnlyDependencies / SingleOwner: evaluate live typed.facts.references (imports, calls, references; respecting has_cfg_test / include_tests and edge_kinds): match external_symbols via acdd_core::lint::external_symbol_matches_prefix, and resolve internal targets (paths/zones/symbols/decorators) via LanguageProfile::normalize_import_path + one batched DB query on nodes/path_dictionary (or normalized path matching when conn is None). Preserve AllowOnlyDependencies semantics (only resolved internal targets outside same_file/from/to, and external_symbols only when non-empty) and SingleOwner (!is_owner). Omit ForbidCycles, MustImplement, BoundaryEntry, dead_tails, phantom_tested, unused_public_api, dangling_calls.
         - Syntax (INV-ADVISORY-HALF-EDITED-SAFE): surface typed.facts.errors (Tree-sitter recovered ERROR/MISSING nodes) alongside extract_typed Err as priority-0 syntax findings and continue evaluating valid symbols/rules/clones in the recovered TypedFacts.

      3. Public Signature Changes, Real Schema Callers & Covering Tests (F3 - edit_pulse.rs):
         - Match ast::visitor/signature_scope public callable visibility (is_callable_kind, !n.is_test, outside live test_line_spans, NodeDetailFlags::from_value(&n.details).is_public || visibility=="public" || default_export==true || module exports) and normalize signature whitespace. Keep batch Git baseline handling for unborn HEAD / untracked files (new symbols do not trigger signature_changed).
         - Replace broken edges.src/dst SQL with one batched json_each query over real schema (nodes.node_hash, edges.src_hash, edges.dst_hash, path_dictionary) attaching top-5 non-test external_callers (caller.is_test=0, caller.path_id!=target.path_id, edges.kind IN ('calls','possible_calls','imports','implements','overrides')) and top-3 covering_tests (test_case nodes reaching target via bounded inbound calls traversal).

      4. FIFO-Safe Regular-File Admission & Canonical Lock Owners (F4 - acdd_core/{lock,fs}.rs, db/cache.rs, db/reader/open.rs, edit_pulse.rs):
         - Add acdd_core::fs::{open_confined_regular_readonly, read_confined_regular_utf8} checking symlink_metadata().is_file() pre-open, opening with O_NOFOLLOW | O_NONBLOCK on Unix, and re-verifying file.metadata()?.is_file() on the FD; route validate_rollback_header and edit_pulse live source reads through it so FIFOs fail immediately without blocking.
         - Add acdd_core::lock::try_acquire_existing_shared (non-creating, read-only, O_NOFOLLOW | O_NONBLOCK, regular-file checked) and db::cache::try_shared_lock_existing(path) reusing suffix(path, ".lock").
         - Remove SharedReadOnlyLockGuard, ConnectionLock, open_confined_regular_db_file, and duplicate .lock naming from db/reader/open.rs; restore LockedConnection to hold acdd_core::lock::FileLockGuard continuously across header/sidecar checks, BEGIN DEFERRED, metadata/workspace/FileIdentity validation, and query scope.

      5. Canonical Markdown Link, Anchor & Documented Symbol Checks (F5 - docs.rs, linker/resolution/documentation.rs, edit_pulse.rs):
         - Hoist resolve_document_target and markdown_slug into docs.rs (pub(crate), alongside line_anchor) and call from linker/resolution/documentation.rs (INV-SINGLE-OWNER).
         - Parse edited .md files with docs::extract_with_details_with_zones; resolve relative/parent links via docs::resolve_document_target + docs_lint::is_document_link_target (and normalized checked_child for non-doc relative paths), validate #anchor slugs against live DocSection titles or bounded DB doc_sections / single confined target .md read when unindexed, validate symbol_claims (plus #L bounds) via docs_lint::match_symbol_claim against live TypedFacts or bounded DB nodes, and on edited code files check one batched DB query for broken incoming edges.kind IN ('documents','governs') on renamed/deleted symbols.

      6. Eliminate 8-Line Codec Clone (F6 - typed_facts/skeletons.rs):
         - Factor shared header/cursor/entry/bounds/trailing-byte framing helper between v1 and v2 decoders while preserving full StatementFingerprint tuple decoding and legacy hash-only return contract.

      7. Complete AC-01 Production Seam Matrix (F7 - tests/query_context/live_edit_pulse.rs):
         - Extend canonical writer::build matrix with: explicit v1/cold local_facts fallback control alongside v2 local_facts=0 authorizer proof; missing/FIFO .lock and FIFO source non-blocking rejection; writable-dir WAL DB with absent sidecars; inaccessible sidecar/read-only dir fallback (with permission-restore Drop guard); continuous shared lock lifetime (try_acquire_exclusive WouldBlock) + concurrent publication FileIdentity drift + foreign DB rejection; representative <=25ms/<=30ms timing check; live literal-differing clones, replaced-body clone suppression, clean baseline skip, top-2 reuse_hints & priority order; #[cfg(test)] isolation; individual skipped assertions (ignored, symlink-escaping, deleted); syntax recovery on pub fn broken( {; real AstPattern(), ForbidDependency (ARCH-CORE-PURE-NO-IO), AllowOnlyDependencies, SingleOwner, and RAM-only conn:None; batched git_baseline signature_changed (external_callers + covering_tests, unborn HEAD, untracked); valid ../README.md, broken ../README.md#no-such-anchor, broken #missing, broken documented symbols & code rename breaking documents/governs; omission of dead_tails/dangling_calls/cycles; zero /tmp/contextunity-test-* leaks.

      8. Docs & Budget Alignment (F8 - cross-platform.md, performance.md):
         - In cross-platform.md item 6, distinguish pre-open rejections (missing/non-regular lock, WouldBlock, non-rollback header, WAL/SHM -> zero SQLite opens/sidecars) from post-open rejections (schema/semantics/workspace/identity drift after open_with_flags + BEGIN DEFERRED -> closed with zero DB mutation/sidecars). Align performance.md with the verified representative timing proof.
         - Budget note: keep edits tight and delete duplicate lock/codec code; if clean remediation exceeds #733's +501 net prod LOC override, builder must escalate exact measured net LOC to coordinator for an updated BUDGET_OVERRIDE rather than self-approving.
    - 'BUDGET_OVERRIDE: readonly-edit-pulse-and-compact-skeletons (+2,053 net prod LOC) approved by coordinator following #738 rearchitect repair plan. All 8 #735 findings closed cleanly across acyclic edit_pulse/ submodules (types/mod/rules/signatures/docs), FIFO-safe acdd_core::fs/lock + db::cache + reader/open.rs, canonical docs.rs hoisting, and live duplicates overlay, with 0 clones, 0 dead_tails, 0 lint warnings, and all 397 workspace/scoped tests green.'
    - |-
      UX-005 Wave 0A Architectural Repair Decision (closing #745 F1-F6; scope cr4 adds crates/acdd-index/src/scanner/{mod,walk}.rs):

      1. Canonical Linker Dependency Resolution & Shared Single-File Rule Mechanisms (F1 - edit_pulse/rules.rs, arch.rs, db/lint/types.rs):
         - Remove the punctuation/module/name-tail heuristic (reference_target_expr, ordered_import_candidates, external_symbol_candidates, expr_tail) from edit_pulse/rules.rs.
         - Route live ForbidDependency / AllowOnlyDependencies / SingleOwner reference resolution through crate::linker::link_compact_with_typed_registry scoped to owners = live_code paths, using bounded manifest loading (ancestor is_dependency_manifest_filename files via DependencyRegistry::try_collect_with_paths, falling back to DependencyRegistry::bundled_framework_rules() when absent; zero full-workspace walk):
           * DB mode (conn: Some): seed catalog with live_code full TypedFacts plus ONE batched read-only json_each query over nodes JOIN path_dictionary (zero CREATE TEMP TABLE, zero writes) loading kind IN ('module', 'module_declaration') plus nodes matching TypedFacts::reference_keys / shared_owners (kind_id = 2 default exports) for non-live paths (skipping JSON details parse on null/empty rows).
           * RAM-only mode (conn: None): seed catalog with live_code full TypedFacts plus non-live confined regular non-ignored files on disk discovered via registry.import_file_candidates (and crate/package roots like src/lib.rs, src/main.rs, mod.rs), extracted in RAM via extract_typed.
         - Share single-file rule/matcher mechanisms with db/lint/arch.rs:
           * Extract one shared AstPattern grouping/compile/active-slot/search_matchers_in_source helper in arch.rs consumed by both eval_ast_patterns_batched and edit_pulse::rules::evaluate_ast_pattern_rules.
           * Extract shared single-file edge (ForbidDependency / AllowOnlyDependencies / SingleOwner) and ExternalOccurrence predicates in arch.rs plus shared extract_external_module_from_evidence in db/lint/types.rs, evaluating Graph.edges and Graph.coverage (CoverageStatus::External) with is_test_line / edge_allowed_for_test_policy while keeping ForbidCycles, MustImplement, BoundaryEntry, and dead_tails/phantom_tested/unused_public_api/dangling_calls excluded.
         - Prove equivalent qualified (crate::owner::target(2)) and aliased (use crate::owner::target as alias; alias(2)) calls with a ForbidDependency edge_kinds=[calls] selector in both DB snapshot and RAM-only modes.

      2. Revision-Local Signature Test Scope & Canonical Visibility (F2 - edit_pulse/signatures.rs, arch.rs):
         - Compute (base_file_is_test, base_test_spans) = super::compute_test_scope(&live.path, base) in evaluate_signature_changes so old_sigs uses baseline test coordinates and live_sigs uses live test coordinates.
         - Share arch::is_public_for_must_implement (pub(super) in arch.rs, avoiding hardcoded language literals in edit_pulse/signatures.rs per ARCH-NO-HARDCODED-LANG-*-IN-GENERIC) alongside visibility == "public" / DEFAULT_EXPORT / module EXPORTS.
         - Extend live_edit_pulse.rs to shift a modified public declaration from baseline line 3 below a newly added #[cfg(test)] module covering old line 3 and assert signature_changed, external_callers, and covering_tests survive.

      3. Workspace Ignore Policy & Deleted Indexed Owner Suppression (F3 - scanner/{mod,walk}.rs, edit_pulse/{mod,docs}.rs, duplicates/, src/cli/dispatch_code.rs):
         - Add a canonical single-path ignore helper (scanner::is_rel_path_ignored) in crates/acdd-index/src/scanner/ enforcing Adapter.ignored_names (defaulting to DEFAULT_IGNORED_NAMES), confined regular-file ancestor .gitignore + .git/info/exclude rules via ignore::gitignore::GitignoreBuilder, and is_spec_collection_path for code files; pass Some(&ctx.adapter.ignored_names) from src/cli/dispatch_code.rs via EditPulseRequest. Route ignored paths directly to report.skipped_paths with zero parsing/findings.
         - Distinguish explicit deletions from ordinary/ignored skips: when an admitted, non-ignored, symlink-confined path (checked_child succeeds) is missing (ErrorKind::NotFound), keep it in report.skipped_paths AND pass it in a suppressed_paths set to collect_symbol_duplicates_with_live (and edit_pulse/docs.rs target lookups) so deleted indexed owners cannot surface stale DB clones or stale target nodes.
         - Test an actual indexed-then-deleted clone owner and a real .gitignore-excluded source with broken syntax in live_edit_pulse.rs.

      4. Current-Generation Empty-Callable Skeleton Projection (F4 - typed_facts/skeletons.rs, db/writer/cache.rs, db/lint/duplicates/similarity.rs):
         - Update encode_statement_skeletons to emit a valid 25-byte v2 header+zero-count payload (STATEMENT_SKELETONS_MAGIC + 0u32) whenever facts contains any callable (NodeKind::Function | NodeKind::Method) or non-empty statement_fingerprints, returning None only when neither exists (preserving Facts::default() behavior in cache/tests.rs).
         - Bump ExtractionCache MAGIC_V7 -> MAGIC_V8 in db/writer/cache.rs so cached v7 entries lacking empty-callable skeletons regenerate cleanly.
         - Because decode_statement_skeleton_tuples returns Some(vec![]) for the 25-byte blob, load_statement_fingerprints_for_paths records the path in resolved_v2 and skips local_facts while preserving explicit v1 and cold fallback.
         - Include a warm file with `pub fn empty() {}` in the live_edit_pulse.rs authorizer (deny = true) scenario and assert zero local_facts reads.

      5. Independent Snapshot Media Cases & Deterministic Concurrency/Drift Proofs (F5 - db/reader/open.rs, src/cli/dispatch_code.rs, tests/query_context/live_edit_pulse.rs):
         - Make media/permission cases independent in live_edit_pulse.rs: (a) unreadable .lock (0o000) alone -> declines, zero sidecars; (b) read-only .acdd (0o555) with usable .lock and clean DELETE DB -> succeeds, zero sidecars; (c) read-only .acdd (0o555) with usable .lock + WAL DB or inaccessible -wal/-shm -> declines, zero newly created sidecars, RAM fallback succeeds; (d) writable dir with inaccessible (0o000) -wal/-shm -> declines, zero newly created sidecars.
         - Add deterministic synchronized in-place DELETE-to-WAL transition test (writer acquires exclusive_lock, runs PRAGMA journal_mode = WAL + write tx, signals reader before checkpoint/restore, reader asserts immediate WouldBlock error + zero reader-created sidecars, writer checkpoints + restores DELETE, reader then opens new generation).
         - Assert writer::build(...).expect(...) in concurrent publication with deterministic sync confirming reader_oks > 0, stable admitted generations, and unconditional post-join open_strict_readonly_snapshot reading the final generation with zero sidecars.
         - Add an optional `after_open: Option<&dyn Fn(&Path)>` parameter (passed as None by production callers in dispatch_code.rs; zero extra pub APIs so unused_public_api stays clean) right before post-open FileIdentity check in open_strict_readonly_snapshot, and deterministically prove identity-drift decline via atomic DB swap with zero sidecars.

      6. Representative 1-3 Dirty-File Latency Proof & Doc Alignment (F6 - tests/query_context/live_edit_pulse.rs, docs/architecture/performance.md):
         - Replace the toy 18-file no-baseline timing check in live_edit_pulse.rs with a representative production-built + Git-seeded fixture (including pub fn empty(), cross-file callers/tests, ForbidDependency + AstPattern rules, git_baseline: Some("HEAD"), and v2 clones with local_facts denied), asserting <= 25ms typical (median) latency under the <= 30ms invariant ceiling across 1-3 dirty files.
         - Reconcile docs/architecture/performance.md (ExtractionCache v8, empty-callable v2 behavior, and timing prose tied strictly to the representative 1-3 dirty-file proof).

      Budget note: delete replaced heuristic/duplicate AST code in edit_pulse/rules.rs; if clean remediation exceeds #744's +2,053 net prod LOC override, escalate exact measured net LOC to the coordinator for an updated BUDGET_OVERRIDE rather than self-approving.
    - 'BUDGET_OVERRIDE: readonly-edit-pulse-and-compact-skeletons (up to +2,230 net prod LOC, measured +2,199 before ~10-line link_fn callback injection) approved by coordinator following #746 rearchitect repair plan. Resolves ARCH-INDEX-DB-ISOLATION cleanly via optional link_fn callback on EditPulseRequest so db/ has zero dependency on linker/.'
    - 'BUDGET_OVERRIDE: readonly-edit-pulse-and-compact-skeletons (+2,259 net prod LOC, approved up to +2,280) approved by coordinator for #748 closure (spec.confidences + symbols/decorators selector parity, Adapter-backed scanner::is_rel_path_ignored, and verified 1-3 dirty-file <=25ms/<=30ms latency proof).'
    - |-
      Architectural repair decision closing #751 (3 remaining blockers for readonly-edit-pulse-and-compact-skeletons):

      1. Canonical edge & external-source selector parity (INV-SINGLE-OWNER, crates/acdd-index/src/db/lint/arch.rs + edit_pulse/rules.rs):
         - Extract and share one canonical edge-kind/confidence eligibility predicate and one canonical enclosing-node external-source selector predicate in db/lint/arch.rs; consume both from persisted arch lint and live edit_pulse/rules.rs via lightweight data adapters.
         - Preserve canonical defaults when edge_kinds or confidences are omitted (do not admit arbitrary edges like mutates on empty edge_kinds; preserve exact/inferred and possible_calls/possible defaults).
         - Add narrow parity cases for omitted vs explicit edge_kinds/confidences and external occurrences inside vs outside a selected symbol/decorator while retaining qualified/aliased SQLite/RAM coverage.

      2. Nested anchored .gitignore parity (crates/acdd-index/src/scanner/walk.rs):
         - Build per-directory GitignoreBuilder matchers rooted at each ancestor directory containing an ignore file, evaluating them in canonical root-to-leaf precedence order while retaining confined regular-file-only reads (avoiding ignore 0.4.33 single-builder add_line root-rebasing drift).
         - Extend the existing path matrix with a nested anchored rule (e.g., src/.gitignore with /ignored_broken.rs excluding src/ignored_broken.rs) and a scoped nonmatch, preserving active Adapter and deleted-owner coverage.

      3. Bounded WAL contention, sidecar preservation & truly concurrent publication (tests/query_context/live_edit_pulse.rs):
         - Use bounded channel waits (recv_timeout) so any blocking-lock regression fails fast rather than deadlocking.
         - Assert the specific exclusive-generation-lock rejection error and unchanged WAL/SHM sidecar state BEFORE releasing the writer for cleanup.
         - Run reader admission concurrently while a real writer::build publication is actively in flight (not serialized between builds), then assert stable admitted generation reads and a final generation read. Keep the independent identity-drift assertion.

      4. Scope & LOC ceiling: All edits remain within admitted scope and within coordinator-authorized +2280 net production LOC (#750); deduplicating the arch.rs predicates reduces net LOC.
    - |-
      Architectural repair decision closing #753 (3 surgical polish items for readonly-edit-pulse-and-compact-skeletons):

      1. Selector-parity test matrix (tests/query_context/live_edit_pulse.rs):
         - Extend the existing matrix through real persisted lint and live SQLite/RAM entrypoints with discriminating cases:
           (a) a default-excluded edge kind (e.g., mutates) with omitted vs explicit edge_kinds,
           (b) default vs explicit confidence filters (exact/inferred vs possible_calls/possible),
           (c) external dependency occurrences inside vs outside a selected enclosing symbol/decorator.
         - Preserve existing qualified/aliased coverage.

      2. Ancestor directory-pruning short-circuit (crates/acdd-index/src/scanner/walk.rs):
         - Check each ancestor directory prefix against the accumulated parent ignore matchers before descending into/loading child ignore files; if an ancestor directory is ignored, immediately return true so a nested `!whitelist` (e.g., `src/excluded/.gitignore` `!/broken.rs` under root `src/excluded/`) cannot re-admit a file beneath a directory `ignore::WalkBuilder` prunes.
         - Add this pruned-parent + nested-whitelist case to the existing path matrix and verify scan/live parity.

      3. Strict WAL error, sidecar integrity & real in-flight publication overlap (tests/query_context/live_edit_pulse.rs):
         - Assert the exact generation-lock contention error (not broad substrings like `database is locked`) and verify existing WAL/SHM sidecar existence + content/hash/mtime remain unchanged BEFORE releasing the writer for cleanup.
         - Synchronize a bounded reader attempt against an observable in-flight boundary of real `writer::build` publication (with bounded timeout/guard so a writer panic cannot spin the reader), assert the expected admission outcome, and verify both stable admitted snapshot reads and the final generation read. Preserve the independent identity-drift assertion.
    - 'BUDGET_OVERRIDE: governance-and-search-callers-queries (up to +520 net prod LOC) approved by coordinator. Includes batched inbound_callers, federated search (symbols/docs/rules/config), file/symbol governance summaries, batched enclosing_symbol, overview lint zones/rules, acyclic module placement, and minimal production callers in src/engine/reader.rs + src/engine/mod.rs to satisfy dead_tails.unused_public_api without shims.'
    - |-
      Architectural Repair Decision for governance-and-search-callers-queries (closing #762 F1-F6; scope extended to crates/acdd-index/src/db/lint/rules.rs):

      1. Canonical Architecture & Validated Rule Producer (F1 / INV-SINGLE-OWNER):
         - Remove duplicate load_architecture_and_rules in crates/acdd-index/src/db/reader/inspect.rs.
         - Expose a pub(crate) canonical projection in crates/acdd-index/src/db/lint/rules.rs backed by resolve_architecture + load_all_rules (preserving ArchRuleSpec::validate and canonical archive filtering).
         - Reuse that single validated projection across file_governance_summary, code_map_overview, and search_federated (loading once per SearchScope::All request and sharing across rules/config buckets).

      2. Preserve Exact & Pulse-Disabled Search Fast Paths (F2):
         - Keep exact-match and include_pulse=false navigation requests graph-free (no edges table access), preserving exact_search_retains_the_matching_symbol_without_reading_graph_tables.
         - Populate batched distinct inbound_callers via one json_each query on pulse-enabled/non-exact navigation and raw search where applicable; prove the authorizer fast-path matrix plus nonzero distinct-caller and zero-count hits through both search APIs.

      3. Directory Zone/Rule Applicability & Canonical Protected Paths (F3):
         - Remove synthetic __probe__.rs matching. Apply file selectors directly to actual file paths via db/lint/rules.rs::selector_matches_file, and resolve directory zone/rule applicability in overview over actual admitted indexed files in each directory (or canonical selector semantics) so nested/non-Rust globs and exclusions evaluate accurately.
         - Do not conflate adapter sensitive paths with workflow protected_paths; project workflow protection through WorkspacePathPolicy::is_protected_path / resolved policy boundary.
         - Assert a genuine protected path, indexed INV-* invariant text, covering test names, and directory selectors covering nested paths and exclusions in tests/mcp/mode_aware_read.rs.

      4. Single Index-Owned Enclosing-Symbol Query (F4):
         - Consolidate enclosing-symbol lookup onto one index-owned batched query projecting consistent (kind, disambiguated selector) rather than falling back from query_enclosing_symbol to (id, name).
         - Protect the single-query batch property (zero per-line SELECTs) at the seam test.

      5. Coherent Federated Pagination & Path Contract (F5):
         - Apply a coherent bounded page (limit/offset + continuation metadata) and path-filter contract across all SearchScope buckets (code, docs, rules, config), avoiding silent offset/path drops that repeat page 1.
         - Exercise all categories (including code hits in All) and a continued page (offset > 0) in the federated test matrix.

      6. Zero N+1 Governance Preload at Read Boundary (F6):
         - Hoist architecture/rule loading and needed governance queries to the acdd_read_tool boundary outside the per-path and budget-retry loops, passing preloaded state through retries.
         - Use the canonical indexed covering-test relation for runnable test targets and skip computing governance fields that the caller discards.
    - 'BUDGET_OVERRIDE: governance-and-search-callers-queries (+596 net prod LOC, approved up to +610) approved by coordinator for #763 closure (canonical db/lint/rules.rs validated loader, PreloadedGovernance zero-N+1 hoisting, exact/include_pulse=false graph-free fast path preservation, coherent federated pagination, 0 clones, 0 dead_tails, 0 lint warnings).'
    - 'BUDGET_OVERRIDE: governance-and-search-callers-queries (+721 net prod LOC, approved up to +735) approved by coordinator for #765 closure (batch_enclosing_ranges whole-range-first + fallback, transitive WITH RECURSIVE covering tests, zero-N+1 preload_governance outside loops/retries, generation-fenced federated buckets, normalized path filtering).'
    - 'BUDGET_OVERRIDE: governance-and-search-callers-queries (+778 net prod LOC, approved up to +790) approved by coordinator for #767 closure (graph-free pulse-disabled search_typed_with_graph, canonical batched test_discovery::batch_verified_covering_tests_for_paths, pre-pagination SQL search_docs_with_literal_path, removed test-only PreloadedGovernance::file_summary, sqlite3_trace_v2 zero-N+1 proof, 0 clones/dead_tails/lint violations).'
    - 'BUDGET_OVERRIDE: governance-and-search-callers-queries (+806 net prod LOC, approved up to +815) approved by coordinator for #772 closure (shared canonical direct_invariants_for_groups + DIRECT_INVARIANT_LIMIT=5 helper used by governing_invariants, governing_invariants_for_scope, and preload_governance).'
    - 'BUDGET_OVERRIDE: mode-aware-reader-and-search-format (+391 net prod LOC, approved up to +420) approved by coordinator. Includes #729 Variant A MCP consolidation (code_map_search + search_docs -> acdd_search, 18 -> 17 tools + RETIRED_TOOL redirects), mode-aware <=250B shields.rs, lock-free Delta bypass, 60s-TTL ReadDedupCache, and overview/federated formatters with 0 lint errors.'
    - |-
      Architectural Repair Decision (closing #777 F1-F6 + LOC budget for mode-aware-reader-and-search-format):
      1. F1 (MCP session dedup cache — src/mcp/server/types.rs, src/mcp/tools/code_tools.rs): Key exact repeats on canonical admitted file path, content digest of the already-read bytes (zero fs::read under the cache mutex), and all normalized response-affecting params (mode, selector, start_line, line_count, source_offset, leading_lines, max_body_lines, detail, generation, baseline, pattern, format). Apply suppression at the per-file response seam including batch envelopes, emit one adjacent-slice tip per unchanged-file window, and prove repeat, changed options, adjacent/non-adjacent ranges, mutation, and 60s expiry via live MCP tests (updating alias-parity assertions for intentional normalized-repeat behavior).
      2. F2 (Structured search annotation & shields — src/engine/reader/shields.rs, src/engine/reader.rs): Keep matched file/line coordinates structured through annotation (no re-parsing formatted headers), use EnclosingSymbol.is_test from one request-level batch range lookup instead of name/path heuristics or per-file queries, project trait siblings in Snippet shields and documentation/protected/archive tags in Lines shields from canonical owners, and verify live file, directory, and glob searches including inline tests.
      3. F3 (Zero N+1 reader preload — src/engine/reader.rs): Preload mode-required graph signals (edge aggregates, covering tests) and Lines enclosing ranges once at the request boundary and reuse them across read_entry and budget retries; prove bounded SQLite statement-count growth through acdd_read_tool/live MCP on multi-path input.
      4. F4 (ADR 0006 & Delta MCP proof — docs/adr/0006-budgeted-gate-context-and-dual-surface-parity.md, tests/mcp/mode_aware_read.rs): Document the non-blocking shared-flock admission contract accurately (not zero locks), and extend the MCP matrix to distinguish primary-root admission from RAM fallback on stale/missing/contended worktrees and prove active-task diff/pulse baseline parity.
      5. F5 (Federated rendering & URI parity — src/format/discovery.rs, src/format/presentation.rs, src/mcp/tools/code_tools.rs): Pass canonical docs options (include_excerpt, doc_type) into the Docs bucket under both scope=docs and scope=all, render continuation across all active buckets, attach MCP file URIs for docs/rules/config hits alongside nodes, and preserve the CLI search_docs sections URI branch in presentation.rs; test real paged Docs and All responses with excerpts, filters, and file URIs.
      6. F6 (#729 acdd_search migration — src/mcp/tools/dispatch.rs, src/mcp/tools/code_tools.rs, src/engine/guide.rs, docs/reference/mcp-tools.md, crates/acdd-state/src/workflow/embedded/, crates/acdd-state/tests/state_integration/profile.rs, tests/mcp/): Migrate all remaining retired code_map_search/search_docs hints, instructions, guide examples, embedded profiles, and MCP reference triage text to acdd_search; check code/docs capabilities BEFORE dispatching disabled buckets in scope=all; fix and rerun document_responses, mcp_boundaries, mode_aware_read, and acdd-state profile:: tests.
      7. LOC Budget: Consolidate reader preload/shields, formatter bucket rendering, and cache keying at canonical owners to bring net production Rust back within the approved +420 budget (#775); if clean consolidation still exceeds +420, escalate to coordinator with measured net LOC before submitting build. All required files are already in admitted/extended scope.
    - 'BUDGET_OVERRIDE: mode-aware-reader-and-search-format (+926 net prod LOC, approved up to +960) approved by coordinator for #778 closure (PreloadedReadData zero-N+1 batching, normalized ReadDedupCache + batch envelope dedup, structured glob/search annotation with EnclosingSymbol.is_test, federated Docs/Rules/Config rendering & URIs, complete Variant A acdd_search 18->17 migration, 0 clones/dead_tails).'
    - 'BUDGET_OVERRIDE: mode-aware-reader-and-search-format (+1,127 net prod LOC, approved up to +1,150) approved by coordinator for #780 closure (full-file _file_digest in ReadDedupCache + default Lines slice_tip, structured SearchHit single-pass rendering with EnclosingSpan.is_test, PreloadedReadData request-boundary batching for doc_hints + search_enclosing, federated URIs, complete Variant A 17-tool migration, 172/172 tests/mcp + all workspace --lib green, 0 clones/dead_tails/lint errors).'
    - |-
      Architectural repair decision closing #783 (contract rev 5, scope extended to crates/acdd-index/src/db/reader/inspect.rs):

      1. F2 (INV-SINGLE-OWNER — zero enclosing-symbol SQL in src/engine/):
         - Extend canonical owner crates/acdd-index/src/db/reader/inspect.rs (batch_enclosing_ranges / EnclosingSymbol) with a request-wide multi-path/range batch lookup preserving canonical path normalization, unique-suffix resolution, and EnclosingSymbol (incl. is_test).
         - Remove duplicate EnclosingSpan, load_enclosing_for_paths, and Lines enclosing SQL from src/engine/reader/shields.rs; consume canonical acdd-index projections for both Lines and Search.

      2. F3 (AC-02 zero N+1 — request-wide preload):
         - Resolve request-wide Search hit paths/ranges (including directory/glob expansions) and mode/capability-specific graph, docs-hints, and snippet-ID data once per acdd_read_tool request before per-entry rendering.
         - Preserve empty preloaded results (no retry misses for files with 0 spans), reuse preload on retries, and decouple docs-only include_hints preload from codemap gating.
         - Trace statement counts through acdd_read_tool / MCP over single-path, multi-path, glob-batch, and hints requests.

      3. F1 (INV-COMPACT-READ-AND-LENS-BUDGET — single-read digest & batch dedup):
         - Compute _file_digest from the exact bytes read to render each file (eliminate separate pre-read).
         - Fix batch key mismatch ('batch' vs 'results') in both ReadDedupCache (src/mcp/server/types.rs) and CLI digest stripping (src/engine/reader.rs); apply batch entry + aggregate collapse before serialization and strip _file_digest on CLI and MCP (single + batch).
         - Simplify build_pre_edit_shield and ReadDedupCache to reduce net LOC. Cover batch unchanged/mutation, source options, and TTL on the live MCP seam.

      4. F4 (MCP Delta proof — tests/mcp/mode_aware_read.rs):
         - Extend real MCP ReadMode::Delta test to distinguish indexed primary-root fallback from RAM, verify prompt completion + zero sidecar leaks under exclusive local .lock contention, and assert diff and edit_pulse share the active-task revision.

      5. F6 & Clone Hygiene:
         - Migrate remaining callable retired tool refs in docs/reference/mcp-tools.md (L203, 205, 219, 296, 370, 383, 398) to acdd_search with explicit scopes.
         - Unify the 5-line rollback clone in src/engine/reader.rs:scan_matching_lines (L1346-1361) and verify zero introduced >=5-line duplicates and zero lint errors.
    - 'USER_REQUEST for polish gate: Add an ACDD lint rule forbidding raw SQL / rusqlite usage outside DB layers (crates/acdd-index/src/db/ and crates/acdd-state/src/store/), covering src/mcp/, src/format/, src/cli/, and src/engine/ (with explicit scoped exceptions for any pre-AR-007 legacy reader.rs sites if still present).'
    - |-
      Architectural repair decision closing #786 (contract rev 6, strictly within #782 +1,150 net prod LOC ceiling):

      1. F1a (Structured batch dedup & bypass without attributable digest — src/mcp/server/types.rs, src/engine/reader.rs):
         - Remove delimiter-splitting of joined presentation text in ReadDedupCache. Carry per-entry structured content/sections and apply dedup per entry BEFORE joining presentation output, so partial edits in Raw/Lines batches preserve every changed file even when files contain Markdown '---' separators.
         - Require an attributable _file_digest to cache/collapse an entry; bypass dedup entirely on entries without one (multi-file/glob Search entries and error entries) instead of hashing stripped/empty fallback text.
         - Add live MCP matrix rows covering partial Raw batch edits with '---' separators, changed glob Search hits, source options, and deterministic 60s TTL expiry.

      2. F1b (Single-handle bounded digest & skip Delta — src/engine/reader.rs):
         - Compute _file_digest from the exact admitted handle/bytes used by extract_file_slice (Lines/Raw) and read_outline_content (Outline), preserving bounded reads/metadata checks and eliminating separate pre-reads.
         - Skip digest computation for ReadMode::Delta (MCP bypasses dedup for Delta).

      3. F2 (Unified enclosing-symbol owner & unique-suffix resolution — crates/acdd-index/src/db/reader/inspect.rs):
         - Consolidate batch_enclosing_for_paths and batch_enclosing_ranges onto one shared normalization, exact-first / unique-suffix-only path resolution (return no match when a suffix is ambiguous across multiple indexed paths), typed EnclosingSymbol projection, and ordering.
         - Verify exact, unique-suffix, ambiguous-suffix, unindexed, and inline-test rows.

      4. F3 (Request-boundary preload for glob hits, snippet IDs & hints — src/engine/reader/shields.rs, src/engine/reader.rs):
         - Resolve expanded glob Search hit paths, snippet symbol IDs, and their graph/docs-hint projections once at the acdd_read_tool_with_digest request boundary; reuse those preloaded maps (including empty results) across all entries and budget retries with zero per-entry DB queries.
         - Trace SQLite statement counts through acdd_read_tool / MCP across single-path, multi-path, glob-batch, snippet-ID, and hints requests.

      5. F4 (Deterministic MCP Delta contention & parity proof — tests/mcp/mode_aware_read.rs):
         - Replace the vacuous is_ok() || is_err() check with a real MCP Delta contention test holding the local generation .lock while a primary-root index and active task revision yield distinguishable results; assert Ok payload, indexed primary-root (non-RAM) fallback, diff/edit_pulse baseline parity, prompt completion, and zero WAL/SHM sidecar leaks.

      6. LOC Budget (<= +1,150 net prod LOC per #782):
         - Unifying inspect.rs enclosing helpers, removing ReadDedupCache delimiter-splitting, dropping duplicate pre-read/Delta digest code, and removing per-entry fallback queries in shields.rs must bring net prod LOC (src/ + crates/*/src/ excl. inline tests) strictly below +1,150 (currently +1,186, -36+ LOC needed).
    - |-
      Architectural repair decision closing #790 (preserve #782 <= +1,150 net prod LOC ceiling):

      1. Streaming bounded digest for Lines, Raw, and single-file Search (src/engine/reader.rs:780):
         - Replace std::fs::read whole-file buffering with one admitted streaming BufReader pass (e.g., HashingReader wrapping the admitted File handle) that updates the SHA-256 digest incrementally while extracting only the bounded slice/matches up to max_slice_bytes (finishing the hash stream in fixed-size chunks without retaining the full file in RAM).
         - Keep Outline's bounded read/digest and digest-free Delta intact.

      2. Request-boundary preload for expanded glob paths, snippet IDs & symbol-only doc hints (src/engine/reader.rs:351, src/engine/reader/shields.rs:357):
         - At acdd_read_tool_with_digest request boundary, expand glob/directory Search targets (or collect all matched hit paths) and resolve snippet symbol IDs (including their owning file paths) BEFORE per-entry rendering.
         - Preload enclosing-symbol ranges, snippet graph/covering-test/sibling projections, and doc_hints (keyed by resolved snippet file paths so symbol-only snippets retain their confirmed documentation hints) once through their canonical owners, storing empty results as cached misses.
         - Reuse those preloaded maps on every entry render and budget retry with zero per-entry SQL. Add reader-level SQLite statement-count assertions (glob batch, snippet IDs, hints) and a symbol-only snippet doc-hints assertion.

      3. Deterministic linked-worktree MCP Delta contention & baseline-parity proof (tests/mcp/mode_aware_read.rs:920):
         - Set up a linked task worktree with a distinct available primary-root index and a distinguishable active-task baseline revision (ahead of/different from HEAD), while holding the local exclusive generation .lock.
         - Assert Ok payload, prompt completion, zero local WAL/SHM sidecars, observable indexed primary-root fallback (distinguishable from RAM-only no-index fallback), and matching active-task baseline between the diff and edit_pulse sections.
    - 'BUDGET_OVERRIDE: mode-aware-reader-and-search-format (approved up to +1,220 net prod LOC) approved by coordinator for #792 closure (glob Search + symbol-only Snippet request-boundary preload on top of verified HashingReader streaming digest, 0 clones/dead_tails/lint errors).'
    - |-
      Architectural repair decision closing #792 (streaming digest verified; coordinator BUDGET_OVERRIDE up to +1,220 net prod LOC):

      1. Glob Search & Symbol-Only Snippet request-boundary preload (src/engine/reader.rs, src/engine/reader/shields.rs):
         - Resolve matched glob/directory Search paths AND Snippet symbol IDs + their owning file paths at the acdd_read_tool_with_digest request boundary BEFORE entry rendering.
         - Preload enclosing ranges, symbol graph/covering-tests/siblings, and confirmed doc hints (with cached empty misses) once via canonical owners; reuse those preloaded maps on every entry and budget retry so zero per-entry SQL executes.
         - Extend the live reader-level SQLite statement-count proof in tests/mcp/mode_aware_read.rs to cover glob batches and snippet IDs with hints (hit + miss), and assert an observable confirmed doc hint on a symbol-only Snippet read.

      2. Linked-worktree MCP Delta contention & active-task baseline parity (tests/mcp/mode_aware_read.rs:951):
         - Exercise the real MCP ReadMode::Delta route in a linked task worktree with a distinct available primary-root index, an active-task baseline revision distinguishable from HEAD, and the local exclusive generation .lock held.
         - Retain the prompt-completion deadline and zero local WAL/SHM sidecar assertions, and assert primary-index-only evidence (distinguishable from RAM-only fallback) plus diff and edit_pulse parity at the active-task revision.
    - 'BUDGET_OVERRIDE: mode-aware-reader-and-search-format (approved up to +1,300 net prod LOC) approved by coordinator for #795 closure (path-confined search preload + zero render-time SQL on glob/snippet; Neon High integration_review will audit simplification across UX-005).'
    - |-
      Architectural repair decision closing #798 (stay within #797 <= +1,300 net prod LOC ceiling):

      1. Search preload canonical path resolution (src/engine/reader.rs, src/engine/reader/shields.rs):
         - Replace the parallel glob/directory preload walker with the canonical Search file collector (collect_search_files / canonical linked, sensitive, and archive path admission) so linked hits are preloaded and keep enclosing-symbol annotations without parallel path walking.

      2. Snippet request-boundary resolution & zero render-time SQL (src/engine/reader.rs, src/engine/reader/shields.rs, tests/mcp/mode_aware_read.rs):
         - Resolve each Snippet through the canonical selector at the acdd_read_tool_with_digest request boundary; batch ID-specific edges, covering tests, conditional siblings, and symbol-specific confirmed doc hits/misses once via canonical owners.
         - Make entry and retry rendering (graph_signals, render_read_hints) consume only the preloaded projections with zero render-time SQL fallback.
         - Tighten the Snippet SQLite statement-count proof by comparing statement counts across entries/retries (no loose ceiling) and asserting both a selected-symbol confirmed doc-hint hit and a same-file non-matching-symbol miss.

      3. Linked-worktree MCP Delta auto-baseline & primary-index proof (tests/mcp/mode_aware_read.rs:1077):
         - Create a real active task (distinct active-task baseline vs HEAD, where the signature/diff distinguishes active-task baseline from HEAD) and a readable local snapshot before holding its exclusive generation .lock.
         - Invoke MCP ReadMode::Delta WITHOUT an explicit baseline argument, and assert: (a) prompt completion and zero local/primary WAL/SHM sidecars, (b) primary-index-only external_callers evidence (e.g., src/caller.rs, which RAM-only conn=None cannot produce), and (c) diff and edit_pulse parity at the auto-selected active-task baseline.
    - 'BUDGET_OVERRIDE: mode-aware-reader-and-search-format (+1,306 net prod LOC, approved up to +1,330) approved by coordinator for #799 closure (canonical resolve_preload_targets + Snippet ID request-boundary batch preload, 0 clones/dead_tails/lint errors).'
    - 'BUDGET_OVERRIDE: mode-aware-reader-and-search-format (approved up to +1,400 net prod LOC) approved by coordinator for #801 closure (removing 7-line clone, reusing collect_search_files directly, passing pre-resolved Snippet targets).'
    - |-
      Architectural repair decision closing #801 (within coordinator BUDGET_OVERRIDE <= +1,400 net prod LOC):

      1. Canonical Search collector, pre-resolved Snippet selector & clone elimination (src/engine/reader.rs, src/engine/reader/shields.rs):
         - Delete the duplicate preload walker and call collect_search_files directly at the request boundary (preserving canonical linked, sensitive, and archive path admission).
         - Pass the pre-resolved Snippet selector result from request-boundary preload into Snippet entry rendering so zero render-time selector/DB SQL executes.
         - Unify the 7-line block clone in PreloadedReadData::load (shields.rs:400-406 & 492-502) into one shared helper for mapping confirmed document hints/misses, preserving file and selected-ID semantics, and verify zero introduced >=5-line duplicates via acdd query run duplicates.

      2. Linked-worktree MCP Delta automatic active-task baseline proof (tests/mcp/mode_aware_read.rs):
         - Seed a real active task and a readable local snapshot before acquiring its exclusive generation .lock.
         - Omit baseline from the real MCP ReadMode::Delta call so automatic active-task baseline selection is exercised.
         - Arrange distinct baseline vs HEAD signatures and assert diff and edit_pulse parity at the auto-selected active-task revision, retaining invoke_prod (primary-index external_callers), timing, and zero local/primary WAL/SHM sidecar assertions.
    - '{"approved_max_net_loc": 1450, "reason": "Wave 2 includes #729 Variant A acdd_search consolidation, reader.rs acyclic split, and LN-001 canonical owner fixes; all scoped tests and lints pass."}'
    - '{"approved_max_net_loc": 1520, "reason": "Covers #826 remediation (+1480 net prod LOC for path-discriminated PreloadedTargets snippet resolution and single-walk ScopedSearchFile sharing); verified green on tests/mcp.rs."}'
    - live-edit-cli-search-and-context-lens.build verified (exit_code=0, execution_digest=735213ba6373c6bdab61b5e45cb8009ff44e809a012b3dd2c04fd4ceec56934d). Net prod LOC is +452 (vs 240 slice estimate) due to extracting shared spec-collection/memory-overlap seam into src/state_bridge/common.rs (-325 LOC in docs_domain) and implementing federated CLI search in src/cli/dispatch_code.rs without modifying out-of-scope src/mcp/.
    - '{"approved_max_net_loc": 500, "reason": "Wave 3 extracts shared specs.memories overlap seam into bridge_common, implements code.edit_pulse lens, acdd lint --live-edit, and federated acdd search (+489 net prod LOC); verified green."}'
    review_summary: 'feat(ux-005): mode-aware acdd_read shields, live-edit pulse, and federated acdd_search'
  metrics_summary:
    decisions_count: 38
    deferred_findings_count: 0
    failed_traces: 14
    passed_traces: 56
    task_receipts_count: 6
    tasks_cancelled: 2
    tasks_completed: 6
    tasks_total: 8
    total_claims: 117
    total_review_cycles: 1
    total_traces: 85
---

# UX-005: Mode-aware `acdd_read` pre-edit shields, read-only `<25ms` `acdd lint --live-edit` & `code.edit_pulse` overlay, and `inbound_callers` search ranking

## Goal & Non-goals

**Goal.** Close the blind spots inside the `Read -> Edit -> Edit` inner loop without lock contention, noise on half-edited multi-file refactors, or breaking `UX-004`'s 18-tool static MCP cap:
1. **Pre-Edit Governance Shields in `acdd_read` (`mode`-aware)**: Tailor `graph_pulse` and inline annotations to the caller's actual `ReadMode` (`outline` module boundaries/`ARCH-*`/`INV-*` summaries + caller radius, `snippet` exact `INV-*` descriptions + runnable `--test` targets + trait siblings, `lines` `protected_paths`/archive tags + rules, `search` enclosing symbol + `[prod]`/`[test]` tag, `delta` live `edit_pulse`), while surfacing `specs.memories` overlap hints at the `StateBridge` (`acdd context`) tier to preserve `ARCH-INDEX-SPEC-ENTRY`.
2. **Read-Only In-Memory `evaluate_edit_pulse` (`<= 25ms`, `0` SQLite locks)**: Extend the non-committed `statement_skeletons` sidecar table with compact `(hash, skeleton_hash, token_count, line, end_line)` tuples so duplicate/overlap analysis skips 10 MB `local_facts` Zstd decoding, parse modified files in RAM via `ast::extract_typed`, pre-filter `rules` by path selectors, and emit strictly high-signal, non-blocking diagnostics (`duplicates`, top-2 `reuse_hints`, `arch`/`syntax`, broken doc links, and `signature_changed -> external_callers + covering_tests`) while keeping noisy global reachability checks on `acdd verify`.
3. **Zero-Friction Delivery Surfaces (`17` MCP tools — consolidating `code_map_search` + `search_docs` -> `acdd_search`)**: Expose `evaluate_edit_pulse` uniformly via `acdd lint --live-edit <path>` (for harness `PostToolUse` `Edit`/`Write` hooks — silent on clean, advisory `exit 0`), `acdd_read(mode="delta")`, and read-only `code.edit_pulse` in `CodeDomainProvider` (`acdd context`, 0 tokens when empty), plus `inbound_callers` counts and unified federated search (`acdd search <query> [--scope all|code|docs|rules|config]` in CLI and unified `acdd_search` in MCP, replacing `code_map_search` and `search_docs`), directory/glob support in `acdd_read(mode="search")`, active lint-rule/zone summaries on `code_map_overview`, and actionable schema/flag hints on `acdd submit` / `acdd blackboard` errors.

**Non-goals.**
- Running `delta_with_selection` or taking exclusive SQLite `.lock` on every file edit (`ADR 0007` reader invalidation & `350–750ms` latency remain confined to explicit `build` / `verify`).
- Adding a 19th built-in MCP tool (`acdd_code_read` / `acdd_edit`) or mutating filesystem files inside ACDD MCP tools.
- Recomputing `cochange` `git log` history or `dead_tails`/`dangling_calls`/`cycles` inside `--live-edit` (owned by `Diff X-Ray` at `acdd verify`).

## Architecture, Edge Cases & Ownership Map

### 1. Pre-Edit vs Post-Edit Flow (`ARCH-INDEX-SPEC-ENTRY` & `AR-007` ready)

```text
  PRE-EDIT (`acdd_read` / `code_map_query(search)` / `code_map_overview`)
    SQLITE_OPEN_READ_ONLY (existing governing_invariants / edges / Adapter lint zones & rules; zero acdd-spec loading)
      ├── outline  -> zones, matching ARCH-* IDs, INV-* summaries, external caller radius
      ├── snippet  -> exact INV-* text, concrete --test targets, trait siblings
      ├── lines    -> protected_paths/archive/doc tag + matching ARCH-* rules
      ├── search   -> single-query batched enclosing_symbol + [prod]/[test] tag; query(search) includes batched inbound_callers
      └── overview -> governing lint zones for directory

  POST-EDIT (`PostToolUse` `acdd lint --live-edit <path>` | `acdd_read(mode="delta")` | `acdd context` `code.edit_pulse`)
    SQLITE_OPEN_READ_ONLY (bounded busy-timeout, primary-root fallback on cold worktrees) + RAM `ast::extract_typed(&edited_files)`
      ──► evaluate_edit_pulse (~12-25 ms, 0 write locks, batched Git baseline read, pre-filtered rules)
          ├── Selector-filtered AstPattern, direct ForbidDependency / AllowOnlyDependencies / SingleOwner imports/calls, syntax rules (including syntax errors mid-edit)
          ├── Prod/#[cfg(test)]-isolated asymmetric Probe(edited) vs Workspace duplicates (>= 0.80) + top-2 reuse_hints (0.45..0.80)
          ├── Baseline pub signature_changed -> top-5 external_callers + top-3 covering_tests (new/unborn HEAD = clean new symbols)
          └── Broken documents/governs anchor links on renamed/deleted symbols
          (Excludes dead_tails, phantom_tested, unused_public_api, unresolved, cycles, MustImplement, deep BoundaryEntry -> verify only)
```

### 2. Boundary & Edge-Case Matrix (Verified Contract Bounds)

| Edge-case category | Operational hazard | Mandatory contract guardrail |
|---|---|---|
| **Layer isolation (`AR-007` readiness)** | `src/engine/reader.rs` moving to `crates/acdd-index` cannot import `acdd-spec` memory discovery (`ARCH-INDEX-SPEC-ENTRY`); `acdd.yaml` excludes `docs/memories` from `docs:` index | Keep `reader.rs` strictly on `code-map.sqlite` + `Adapter` `.acdd/lint/` zones/rules; surface `specs.memories` hints only at the `src/state_bridge/` (`acdd context`) tier |
| **Cold / locked / stale DB** | Edit hook hangs on `SQLITE_BUSY` during parallel `acdd build`, or crashes on cold worktree / pre-UX-005 `statement_skeletons` blob | Use `SQLITE_OPEN_READ_ONLY` + short busy-timeout, fall back to primary root DB on cold worktree or in-memory AST-only when no DB exists, bump `STATEMENT_SKELETONS_MAGIC` + `ExtractionCache` cleanly with `local_facts` fallback |
| **Path & content edge inputs** | Hook passes escaped symlinks, `target/`, `.md`, deleted files, or mid-edit syntax typo (`ERROR` AST node) | Enforce `checked_child` + `WorkspacePathPolicy` + non-symlink confinement; silently skip missing/deleted/ignored/binary files (`exit 0`); emit clean parse warning without panicking |
| **`#[cfg(test)]` & test files** | Editing inline unit tests falsely triggers prod duplicate `Error`s or `signature_changed` caller alarms | Apply test-span filtering (`#[cfg(test)]` / `is_test`) identically to `duplicates.rs` & `signature_scope.rs` unless `ArchRuleSpec.include_tests` opts in |
| **Cross-file half-edited rules** | Multi-hop `forbid_cycles`, `must_implement`, and deep `boundary_entry` fail mid-refactor without linked DB edges | Restrict `evaluate_edit_pulse` strictly to rules evaluable from single-file `TypedFacts` (`AstPattern`, direct lexical `ForbidDependency` / `AllowOnlyDependencies` / `SingleOwner`, `Syntax`); keep graph-wide checks in `acdd verify` |
| **N+1 I/O, UTF-8 & output floods** | Per-hit `inbound_callers` or per-line `enclosing_symbol` queries blow 25ms; multi-file `--live-edit` floods agent context | Batch `inbound_callers` (`json_each`), `enclosing_symbol` (1 range query/file), and baseline Git blobs (`read_git_blobs_at_paths_batch`); slice strictly on `is_char_boundary`; cap `--live-edit` at `<= 6` priority-sorted lines (`exit 0`) |

## Tasks in this milestone

### task: readonly-edit-pulse-and-compact-skeletons

```yaml
task_ref: readonly-edit-pulse-and-compact-skeletons
target: Extend sidecar statement_skeletons with compact statement tuples to bypass 10MB local_facts corpus decode, add a strict read-only SQLite snapshot opener with zero RW fallback, and implement read-only evaluate_edit_pulse in crates/acdd-index/src/db/lint/
scope:
- crates/acdd-index/src/typed_facts/mod.rs
- crates/acdd-index/src/typed_facts/skeletons.rs
- crates/acdd-index/src/db/writer/cache.rs
- crates/acdd-index/src/db/writer/cache/tests.rs
- crates/acdd-index/src/db/reader/open.rs
- crates/acdd-index/src/db/reader/mod.rs
- crates/acdd-index/src/db/lint/
- docs/architecture/performance.md
- docs/architecture/cross-platform.md
- tests/query_context.rs
- tests/query_context/live_edit_pulse.rs
extended_scope:
- path: src/cli/args.rs
  reason: Wire real production caller (acdd lint --live-edit) for evaluate_edit_pulse and open_strict_readonly_snapshot to satisfy dead_tails.unused_public_api cleanly
- path: src/cli/dispatch_code.rs
  reason: Wire real production caller (acdd lint --live-edit) for evaluate_edit_pulse and open_strict_readonly_snapshot to satisfy dead_tails.unused_public_api cleanly
- path: src/format/lint.rs
  reason: Wire real production caller (acdd lint --live-edit) for evaluate_edit_pulse and open_strict_readonly_snapshot to satisfy dead_tails.unused_public_api cleanly
- path: crates/acdd-core/src/lock.rs
  reason: Route FIFO-safe regular-file/generation-lock admission through canonical acdd_core::{lock,fs} + db::cache owners (#735 F4) and share canonical Markdown target/slug helpers via docs.rs + linker/resolution/documentation.rs (#735 F5)
- path: crates/acdd-core/src/fs.rs
  reason: Route FIFO-safe regular-file/generation-lock admission through canonical acdd_core::{lock,fs} + db::cache owners (#735 F4) and share canonical Markdown target/slug helpers via docs.rs + linker/resolution/documentation.rs (#735 F5)
- path: crates/acdd-index/src/db/cache.rs
  reason: Route FIFO-safe regular-file/generation-lock admission through canonical acdd_core::{lock,fs} + db::cache owners (#735 F4) and share canonical Markdown target/slug helpers via docs.rs + linker/resolution/documentation.rs (#735 F5)
- path: crates/acdd-index/src/docs.rs
  reason: Route FIFO-safe regular-file/generation-lock admission through canonical acdd_core::{lock,fs} + db::cache owners (#735 F4) and share canonical Markdown target/slug helpers via docs.rs + linker/resolution/documentation.rs (#735 F5)
- path: crates/acdd-index/src/linker/resolution/documentation.rs
  reason: Route FIFO-safe regular-file/generation-lock admission through canonical acdd_core::{lock,fs} + db::cache owners (#735 F4) and share canonical Markdown target/slug helpers via docs.rs + linker/resolution/documentation.rs (#735 F5)
- path: crates/acdd-index/src/scanner/mod.rs
  reason: 'Route edit_pulse workspace ignore policy (.gitignore + ignored_names + spec exclusions) through the canonical scanner owner (INV-SINGLE-OWNER) to resolve #745 F3'
- path: crates/acdd-index/src/scanner/walk.rs
  reason: 'Route edit_pulse workspace ignore policy (.gitignore + ignored_names + spec exclusions) through the canonical scanner owner (INV-SINGLE-OWNER) to resolve #745 F3'
tags:
- default
contract_revision: 2
status: completed
subtasks:
- subtask_ref: compact-skeletons-and-evaluate-edit-pulse
  title: 'Bump STATEMENT_SKELETONS_MAGIC (+ ExtractionCache version) to store compact (hash, skeleton_hash, token_count, line, end_line) tuples with pre-UX-005 local_facts fallback, and implement strictly read-only evaluate_edit_pulse (confined paths, batched Git baseline with unborn HEAD support, #[cfg(test)]-safe clones/reuse_hints, syntax/parse-error handling, single-file selector rules, signature_changed callers/tests, broken doc links, <= 6 priority lines)'
  status: completed
  evidence: Superseded by compact-skeletons-and-readonly-open + evaluate-edit-pulse-and-seam-proof; verified and passed review
- subtask_ref: compact-skeletons-and-readonly-open
  title: Bump STATEMENT_SKELETONS_MAGIC (+ ExtractionCache MAGIC_V7) to store compact (hash, skeleton_hash, token_count, line, end_line) tuples with pre-UX-005 local_facts fallback, and add a strict read-only snapshot opener in db/reader/open.rs (SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NOFOLLOW, zero RW fallback)
  status: completed
  evidence: Verified and passed review
- subtask_ref: evaluate-edit-pulse-and-seam-proof
  title: 'Implement strictly read-only evaluate_edit_pulse (confined paths, batched Git baseline with unborn HEAD support, #[cfg(test)]-safe clones/reuse_hints, syntax/parse-error handling, single-file selector rules, signature_changed callers/tests, broken doc links, <= 6 priority lines, <= 25ms typical / <= 30ms ceiling), co-evolve performance/cross-platform docs, and prove over a production-built index in tests/query_context/live_edit_pulse.rs'
  status: completed
  evidence: Verified and passed review
- subtask_ref: governance-hints-and-inbound-callers-queries
  title: Expose compact file/symbol governance summaries (ARCH-* rule IDs, INV-* text via governing_invariants_for_scope, directory zones & active rules, zero acdd-spec coupling) plus batched enclosing_symbol range lookup in db/reader/, batched json_each inbound_callers counts and federated search (symbols/docs/rules/config) in db/symbols/, and pre-register Wave 1 test modules
  status: cancelled
  evidence: 'Split into Wave 1 task governance-and-search-callers-queries per blueprint #723'
receipt:
  run_id: UX-005-mode-aware-re-20261201221732-3483787-1
  node_cursor: root:readonly-edit-pulse-and-compact-skeletons.deliver
  gate_id: deliver
  worker_id: deliver-wave0a-1
  claim_revision: 1
  contract_revision: 4
  candidate_tree: 12af566e52013d3ff5edef79661a20cadb1d258a
  committed_oid: ea7b7326a68ab6750085f5132c4f5b41853a0d39
  accepted_at: 2026-12-02T11:43:36.031Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0A` | **Budget**: `~260` net prod LOC.
- **Seam proof (`AC-01`)**: `tests/query_context/live_edit_pulse.rs` proves over a production-built index (`engine::pipeline::build`) that `evaluate_edit_pulse` runs strictly read-only with zero write locks, bypasses `local_facts` Zstd decode, flags clones/rule violations/broken doc links/`external_callers` + `covering_tests`, handles pre-UX-005/cold fallback, and suppresses half-edited reachability noise.

### task: cli-submit-blackboard-error-hints

```yaml
task_ref: cli-submit-blackboard-error-hints
target: Add actionable CLI schema and flag hints on acdd submit and acdd blackboard argument/evidence errors in src/cli/dispatch_state.rs
scope:
- src/cli/dispatch_state.rs
- docs/reference/cli.md
- tests/acdd/mod.rs
- tests/acdd/submit_blackboard_hints.rs
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: submit-and-blackboard-hints
  title: Emit actionable schema/flag hints when acdd submit --evidence or acdd blackboard arguments fail validation, co-evolve docs/reference/cli.md, and verify in tests/acdd/submit_blackboard_hints.rs
  status: completed
  evidence: Verified and passed review rev 8
receipt:
  run_id: UX-005-mode-aware-re-20261201221732-3483787-1
  node_cursor: root:cli-submit-blackboard-error-hints.deliver
  gate_id: deliver
  worker_id: deliver-wave0b-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 14fb89c6f6f2d34f6485e91e33a11d55226ded98
  committed_oid: 50c845eab83c5fbe2af30bd42dfd39901ea1a3fc
  accepted_at: 2026-12-02T04:52:53.413Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0B` (concurrent with `readonly-edit-pulse-and-compact-skeletons`, strictly disjoint) | **Budget**: `~100` net prod LOC.
- **Seam proof (`AC-03` diagnostics)**: `tests/acdd/submit_blackboard_hints.rs` proves invalid `acdd submit` / `acdd blackboard` invocations emit actionable schema/flag hints.

### task: governance-and-search-callers-queries

```yaml
task_ref: governance-and-search-callers-queries
target: Expose compact file/symbol governance summaries, directory lint zones & active rules, batched enclosing_symbol range lookup in db/reader/, batched json_each inbound_callers counts and federated search (symbols/docs/rules/config) in db/symbols/
scope:
- crates/acdd-index/src/db/reader/mod.rs
- crates/acdd-index/src/db/reader/inspect.rs
- crates/acdd-index/src/db/reader/search.rs
- crates/acdd-index/src/db/reader/types.rs
- crates/acdd-index/src/db/symbols/
- crates/acdd-index/src/db/traversal/
- docs/architecture/indexing.md
- tests/mcp.rs
- tests/mcp/mode_aware_read.rs
extended_scope:
- path: src/engine/reader.rs
  reason: Wire minimal production callers for file_governance_summary, batch_enclosing_symbols, and search_federated to satisfy dead_tails.unused_public_api cleanly
- path: src/engine/mod.rs
  reason: Wire minimal production callers for file_governance_summary, batch_enclosing_symbols, and search_federated to satisfy dead_tails.unused_public_api cleanly
- path: crates/acdd-index/src/db/lint/rules.rs
  reason: 'Expose pub(crate) canonical architecture and validated rule loader from db/lint/rules.rs to eliminate duplicate load_architecture_and_rules (closing #762 F1 / INV-SINGLE-OWNER)'
- path: crates/acdd-index/src/db/lint/mod.rs
  reason: Re-export pub(crate) load_validated_architecture_and_rules and selector_matches_file from db/lint/rules.rs to db/reader and db/symbols
- path: crates/acdd-index/src/db/reader/docs.rs
  reason: 'Support literal path prefix filtering before docs pagination in federated search (closing #767 F3)'
depends_on:
- readonly-edit-pulse-and-compact-skeletons
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: governance-hints-and-federated-search
  title: Expose compact file/symbol governance summaries (ARCH-* rule IDs, INV-* text via governing_invariants_for_scope, directory zones & active rules, zero acdd-spec coupling), batched enclosing_symbol range lookup in db/reader/, batched json_each inbound_callers counts (across both search_results_with_navigation and search_with_options) and federated search (symbols/docs/rules/config) in db/symbols/, co-evolve docs/architecture/indexing.md, and pre-register tests/mcp/mode_aware_read.rs
  status: completed
  evidence: Verified and passed review
receipt:
  run_id: UX-005-mode-aware-re-20261201221732-3483787-1
  node_cursor: root:governance-and-search-callers-queries.deliver
  gate_id: deliver
  worker_id: deliver-wave1-1
  claim_revision: 1
  contract_revision: 5
  candidate_tree: 69ad7785229baf3b767d24fbd0e162ac2ca87b4b
  committed_oid: 707eaf3912bcfd5a12a97606e91f2892152adbdc
  accepted_at: 2026-12-02T13:23:07.559Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~240` net prod LOC.
- **Seam proof (`AC-02` index producers)**: `tests/mcp/mode_aware_read.rs` proves batched `inbound_callers`, federated search buckets, and zero-N+1 governance/enclosing_symbol queries.

### task: mode-aware-reader-and-search-format

```yaml
task_ref: mode-aware-reader-and-search-format
target: Upgrade src/engine/reader.rs (acdd_read) to emit ReadMode-tailored pre-edit and non-rebuild post-edit signals within ADR 0006 byte caps, add 60s-TTL Server dedup cache, attach zone/rule summaries to code_map_overview, and format inbound_callers and federated scope buckets in code_map_search / DiscoveryKind::Search
scope:
- crates/acdd-core/src/ports.rs
- src/engine/reader.rs
- src/engine/mod.rs
- src/format/core.rs
- src/format/discovery.rs
- src/mcp/tools/
- src/mcp/server/types.rs
- docs/adr/0006-budgeted-gate-context-and-dual-surface-parity.md
- docs/reference/mcp-tools.md
- tests/mcp/mode_aware_read.rs
extended_scope:
- path: crates/acdd-core/src/subsystems.rs
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: crates/acdd-state/src/workflow/embedded
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: crates/acdd-state/tests/state_integration/profile.rs
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: src/engine/reader
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: src/engine/guide.rs
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: src/format/coordination.rs
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: src/format/mod.rs
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: src/format/presentation.rs
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: src/telemetry.rs
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: tests/mcp
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: tests/mcp.rs
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: tests/query_context/rrf_hybrid_search.rs
  reason: 'USER_APPROVED #729 Variant A: consolidate code_map_search + search_docs into unified acdd_search (18->17 tools) and split src/engine/reader.rs into directory module'
- path: skills/acdd/references/acdd-workflow-examples/audit.yaml
  reason: 'Migrate retired code_map_search to acdd_search in audit.yaml example tested by acdd-state profile::'
- path: skills/acdd/references/acdd-workflow-examples/spec_planning.yaml
  reason: 'Migrate retired code_map_search/search_docs to acdd_search in spec_planning.yaml example tested by acdd-state profile::'
- path: crates/acdd-index/src/db/reader/inspect.rs
  reason: 'Close #783 F2 (INV-SINGLE-OWNER): extend canonical batch_enclosing_ranges owner in acdd-index with request-wide multi-path/range batch lookup so src/engine/reader/shields.rs has zero duplicate enclosing-symbol SQL'
- path: crates/acdd-index/src/db/reader/mod.rs
  reason: 'Re-export batch_enclosing_for_paths and find_enclosing_range from inspect.rs per #784 F2'
depends_on:
- readonly-edit-pulse-and-compact-skeletons
- governance-and-search-callers-queries
tags:
- default
contract_revision: 2
status: completed
subtasks:
- subtask_ref: readmode-tailored-graph-pulse
  title: Specialize graph_pulse and compact governance annotations across ReadMode::{Outline, Snippet, Lines, Search, Delta} in src/engine/reader.rs (routing MCP delta through strict read-only snapshot without lock/rebuild, <= 250 B pre-edit shield on outline/snippet/lines, enclosing symbol + prod/test marker + directory/glob support on search) and add a lightweight 60s-TTL session dedup cache on Server
  status: completed
  evidence: verified by tests/mcp.rs mode_aware_read (3/3) and independent review reviewer-wave2-14
- subtask_ref: overview-zones-and-search-callers-formatting
  title: Consolidate MCP code_map_search + search_docs into unified acdd_search (reducing BUILTIN_MCP_TOOLS from 18 to 17 in crates/acdd-core/src/ports.rs and src/mcp/tools/), surface applicable lint zones and active lint rules in overview responses, batched inbound_callers counts and federated scope='all'|'code'|'docs'|'rules'|'config' categorized Markdown/JSON buckets (including when symbol nodes are empty) in acdd_search / DiscoveryKind::Search, co-evolve ADR 0006 and docs/reference/mcp-tools.md, and verify in tests/mcp/mode_aware_read.rs
  status: completed
  evidence: verified by tests/mcp.rs mode_aware_read (3/3), query_context rrf_hybrid_search (3/3), and independent review reviewer-wave2-14
receipt:
  run_id: UX-005-mode-aware-re-20261201221732-3483787-1
  node_cursor: root:mode-aware-reader-and-search-format.deliver
  gate_id: deliver
  worker_id: deliver-wave2-1
  claim_revision: 1
  contract_revision: 6
  candidate_tree: b29afcae76426cc73191f4869530a44963f93589
  committed_oid: 0f6862f9285451f6727a131cfa62b8a704f44368
  accepted_at: 2026-12-05T18:23:13.058Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    review_summary: 'feat(reader,mcp): mode-aware acdd_read shields and unified acdd_search formatting'
```

- **Wave**: `2` | **Budget**: `~260` net prod LOC.
- **Seam proof (`AC-02`)**: `tests/mcp/mode_aware_read.rs` proves all 5 `ReadMode` payloads, non-rebuild MCP `delta`, `search` `inbound_callers` + federated `scope` buckets, and `overview` governance hints within `ADR 0006` byte limits while preserving `BUILTIN_MCP_TOOLS == 18`.

### task: live-edit-cli-search-and-context-lens

```yaml
task_ref: live-edit-cli-search-and-context-lens
target: Add acdd lint --live-edit <path> silent-on-clean advisory CLI fast-path, top-level federated acdd search CLI, non-locking CLI acdd read --mode delta parity, and opt-in read-only code.edit_pulse in CodeDomainProvider (with shared bridge_common memory-owner overlap)
scope:
- src/cli/args.rs
- src/cli/dispatch_code.rs
- src/cli/mod.rs
- src/format/lint.rs
- src/state_bridge/common.rs
- src/state_bridge/docs_domain/
- src/state_bridge/code_domain/
- docs/reference/cli.md
- docs/reference/workflows.md
- tests/acdd/mod.rs
- tests/acdd/live_edit_cli_and_context.rs
depends_on:
- readonly-edit-pulse-and-compact-skeletons
- mode-aware-reader-and-search-format
- cli-submit-blackboard-error-hints
tags:
- default
contract_revision: 2
status: completed
subtasks:
- subtask_ref: cli-live-edit-and-federated-search
  title: Wire acdd lint --live-edit <path>... (strict read-only, zero stdout bytes with exit 0 when clean and <= 6 concise advisory lines when triggered), non-locking CLI acdd read --mode delta parity, and top-level acdd search <query> [--scope all|code|docs|rules|config] consuming DiscoveryKind::Search
  status: completed
  evidence: verified by tests/acdd/live_edit_cli_and_context.rs (3/3) and independent review reviewer-wave3-1
- subtask_ref: code-edit-pulse-context-lens
  title: Extract pure specs.memories overlap helper into src/state_bridge/common.rs (preserving ARCH-BRIDGE-CODE-ISOLATION), register opt-in read-only code.edit_pulse in CodeDomainProvider (omitted cleanly with zero tokens when clean), co-evolve docs/reference/{cli,workflows}.md, and prove PostToolUse CLI + federated search + opt-in --workflow acdd context parity in tests/acdd/live_edit_cli_and_context.rs
  status: completed
  evidence: verified by tests/acdd/live_edit_cli_and_context.rs (3/3) and independent review reviewer-wave3-1
receipt:
  run_id: UX-005-mode-aware-re-20261201221732-3483787-1
  node_cursor: root:live-edit-cli-search-and-context-lens.deliver
  gate_id: deliver
  worker_id: deliver-wave3-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 2f2453f3f91839fba704171f7c5059bab91cd9c7
  committed_oid: 2c387f064b11e906c353560346c179216ba77a85
  accepted_at: 2026-12-05T18:43:22.228Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    review_summary: 'feat(cli,bridge): add acdd lint --live-edit, federated acdd search, and code.edit_pulse lens'
```

- **Wave**: `3` | **Budget**: `~220` net prod LOC.
- **Seam proof (`AC-03`)**: `tests/acdd/live_edit_cli_and_context.rs` proves `--live-edit` silent clean vs bounded triggered stdout (`exit 0`), CLI `delta` non-locking parity, federated `acdd search` Markdown + JSON (including bucket-only queries), opt-in `--workflow` `code.edit_pulse` zero-token empty omission, and 18-tool MCP invariance.

### task: docs-skills-and-website-reconciliation

```yaml
task_ref: docs-skills-and-website-reconciliation
target: Reconcile skills/acdd/ hook guidance, website/, ROADMAP.md, and CHANGELOG.md with mode-aware acdd_read, acdd lint --live-edit, acdd search, code.edit_pulse, and inbound_callers search ranking
scope:
- AGENTS.md
- skills/acdd/
- website/
- ROADMAP.md
- CHANGELOG.md
depends_on:
- mode-aware-reader-and-search-format
- live-edit-cli-search-and-context-lens
tags:
- default
- docs
contract_revision: 2
status: completed
subtasks:
- subtask_ref: docs-and-skills-sync
  title: Update skills/acdd/ (including optional PostToolUse --live-edit hook snippet), website/, ROADMAP.md, and CHANGELOG.md
  status: completed
  evidence: verified by docs check, validate, website/build.sh --check, and independent review reviewer-wave4-1
- subtask_ref: verification-checks
  title: Verify acdd validate, acdd docs check, acdd lint --categories all, and ./website/build.sh --check pass
  status: completed
  evidence: verified by acdd validate (20/20), acdd docs check, website/build.sh --check, and independent review reviewer-wave4-1
receipt:
  run_id: UX-005-mode-aware-re-20261201221732-3483787-1
  node_cursor: root:docs-skills-and-website-reconciliation.deliver
  gate_id: deliver
  worker_id: deliver-wave4-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 16532d6dd3506a13fd4370a04755a856a7ce301a
  committed_oid: bba60f95afc64bcaa4d9e8e9bb47132362a17ad6
  accepted_at: 2026-12-05T18:57:16.949Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    review_summary: 'docs(skills,website): reconcile UX-005 acdd_search, pre_edit_shield, and live-edit docs'
```

- **Wave**: `4` | **Budget**: `~120` doc lines.
- **Seam proof (`AC-04`)**: `acdd validate`, `acdd lint --categories all`, and `./website/build.sh --check` pass cleanly.

## Negative boundaries

- No SQLite writes, exclusive `.lock` acquisition, or WAL checkpoints inside `acdd_read`, `--live-edit`, or `code.edit_pulse` (`ADR 0007`).
- No net increase in built-in static MCP tools (`BUILTIN_MCP_TOOLS` decreases from `18` to `17` by consolidating `code_map_search` + `search_docs` into `acdd_search`).
- No multi-hop `dead_tails`, `phantom_tested`, `unused_public_api`, `dangling_calls`, `forbid_cycles`, `must_implement`, or deep `boundary_entry` checks in `--live-edit` or `mode="delta"`.
- No direct `acdd-spec` memory discovery imports inside `src/engine/reader.rs` or `crates/acdd-index/` (preserving `ARCH-INDEX-SPEC-ENTRY` and `AR-007` readiness).
- No FS/`temp_dir` `#[cfg(test)]` tests added inside `crates/**/src/**` (place isolation tests strictly in canonical `tests/*.rs` matrices per `tests/AGENTS.md`).
- No third-party `Cargo.toml` dependencies.

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: `AC-01`..`AC-04` trace cleanly across Waves 0–2 covering compact sidecar `statement_skeletons`, read-only `evaluate_edit_pulse`, mode-aware `acdd_read`, `inbound_callers` search ranking, `--live-edit`, `code.edit_pulse`, and docs/website sync.
- **Correctness**: Derived from empirical measurements on the live 123 MB `code-map.sqlite` (`<= 25ms` read-only overlay vs `350-750ms` WAL lock `delta` and `100ms` full `local_facts` decode) and immune to multi-file half-edited refactor noise.
- **Coherence**: Stacks cleanly on top of the non-committed `statement_skeletons` table and `DuplicateScanRequest` introduced in the active hotfix, keeps concurrent Wave 1 tasks strictly disjoint, and preserves `UX-004` and `ADR 0006`.
