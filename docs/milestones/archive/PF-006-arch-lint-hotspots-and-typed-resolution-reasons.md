---
id: PF-006-arch-lint-hotspots-and-typed-resolution-reasons
title: Arch-lint precompiled selectors, hotspots join fix, typed resolution reasons, and shared code-command layer
doc_type: contract
status: completed
depends_on:
- LS-009-strict-lint-zero-debt-and-error-enforcement
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-lint/src/
- crates/acdd-index/src/
- crates/acdd-state/src/
- src/
- .acdd/lint/
- tests/
- docs/architecture/
- docs/reference/
- docs/milestones/PF-006-arch-lint-hotspots-and-typed-resolution-reasons.md
- ROADMAP.md
- CHANGELOG.md
invariants:
- 'INV-ARCH-LINT-PRECOMPILED-SELECTORS: Architecture YAML rules precompile path/zone selectors once per run into a file-to-selector membership table owned by the arch evaluator (`db/lint/arch/`) and evaluate over distinct file pairs instead of running uncompiled glob matching per edge; `acdd lint --categories all` completes in < 2s on this workspace and single-file lint in < 200ms.'
- 'INV-HOTPATH-NO-UNCOMPILED-GLOB-OR-QUADRATIC-JOIN: Repository lint rules ban calling uncompiled glob matching or regex compilation inside per-edge/hot-loop evaluators (`ARCH-L2-HOTPATH-NO-GLOB-MATCH`), and `analyze --mode hotspots` completes across the full workspace well within the 2s `QueryBudget`.'
- 'INV-RESOLUTION-REASON-TYPED-ENUM: The linker writes a closed `UnresolvedReason` enum id (never English prose round-tripped by string matching in the reader), deduplicating coverage evidence storage and preventing silent `unknown` label loss.'
- 'INV-CODE-COMMAND-SINGLE-OWNER: CLI and MCP code/lint/query tools dispatch through one typed `CodeCommand` operation layer in `src/state_bridge/` and `ToolId` enum with unified error/budget-exhaustion formatting.'
acceptance_criteria:
- 'AC-01: GIVEN this indexed workspace, WHEN `acdd lint --categories all` and single-file `acdd lint <file>` run, THEN results are byte-for-byte equivalent to the baseline while wall time drops from ~22s to < 2s (and single-file from ~2.7s to < 200ms), paginated MCP/CLI lint reads reuse a generation-keyed typed `LintReport` instead of re-evaluating per page, and a new lint rule rejects uncompiled glob matching inside per-edge lint loops.'
- 'AC-02: GIVEN this indexed workspace, WHEN `acdd query analyze --mode hotspots` runs without a path filter, THEN it completes cleanly inside the 2s `QueryBudget` (zero `interrupted` failures) after rewriting the quadratic `covered JOIN json_each(?1)` in `db/symbols/test_discovery.rs`.'
- 'AC-03: GIVEN the linker and strict reader, WHEN unresolved references are persisted and queried, THEN `UnresolvedReason` is stored as a typed enum id with zero English-prose string matching in `db/reader/diagnostics.rs`, coverage evidence deduplicates structured parameters instead of raw sentences, and unresolved calls to names absent from workspace callables are classified as external (lifting resolution health without false links).'
- 'AC-04: GIVEN CLI and MCP code/lint/query invocations, WHEN requests execute or hit a query budget, THEN both transports dispatch through `CodeCommand` in `src/state_bridge/` with identical index-refresh, diff-flag, and error/hint formatting behavior, and parallel duplicate helpers (`run_git_raw`, `load_adapter`) are consolidated onto their single canonical owners.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
closure:
  status: completed
  closed_at: 2026-12-18T14:24:14.147Z
  target_base: dev
  target_base_commit: 411bae66bdb4cf86b02b761b937f947e996d4c38
  task_receipts:
    arch-lint-precompiled-selectors-and-typed-report:
      run_id: PF-006-arch-lint-hot-20261218062901-2899391-1
      node_cursor: root:arch-lint-precompiled-selectors-and-typed-report.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-t1-pf006
      claim_revision: 1
      contract_revision: 1
      candidate_tree: e08356167517660a516c73188edc6bef7665f24d
      committed_oid: 1ebf1b5dbd3d6e2cd84560a1095e0dba6b2c6ccd
      accepted_at: 2026-12-18T08:13:04.081Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    hotspots-join-and-typed-resolution-reasons:
      run_id: PF-006-arch-lint-hot-20261218062901-2899391-1
      node_cursor: root:hotspots-join-and-typed-resolution-reasons.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-t2-pf006
      claim_revision: 1
      contract_revision: 3
      candidate_tree: c817363a5bb89b28bf85bee6c5e6127d120b03d1
      committed_oid: c45be1b9867044f84b9db4be0834af0eae3fd4ad
      accepted_at: 2026-12-18T09:59:40.359Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    shared-code-command-layer-and-parallel-owners:
      run_id: PF-006-arch-lint-hot-20261218062901-2899391-1
      node_cursor: root:shared-code-command-layer-and-parallel-owners.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-t3-pf006
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 27be928fbfc6ba53dd3fcd0f00ddfc60a4f27335
      committed_oid: 37d32449fab42979f23c851c48c7e642526e80ea
      accepted_at: 2026-12-18T11:34:26.067Z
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
      PF-006 blueprint decision (architect-pf006)

      1. Wave 0 parallel conflict, fixed by spec amendment and `acdd sync`. In the original spec, task 2 had `crates/acdd-index/src/db/` (which contains task 1's `db/lint/`), `crates/acdd-core/src/` (which contains `path_policy.rs`), `tests/`, and `docs/architecture/`. A hidden file collision: `db/lint/types.rs` (`ensure_external` + `extract_external_module_from_evidence`) parses the external-evidence prose that task 2 retypes. Resolution: all scopes are now file-level disjoint.
         - T1 owns `path_policy.rs`, `acdd-lint/src/selector.rs`, `db/lint/{mod,allow,ast_pattern}.rs`, `db/lint/{arch,catalog}/`, `db/facade/codemap.rs`, `src/cli/lint.rs`, `src/state_bridge/lint_domain/`, `.acdd/lint/`, lint test files, and `docs/architecture/indexing.md`.
         - T2 owns `acdd-core` `contracts/facts.rs` + `config/constants.rs`, `models/`, `linker/`, `db/{schema.rs,writer,commitments,reader,symbols,traversal/duplicates}`, `db/lint/types.rs`, `db/lint/eval.rs`, `src/format/discovery/overview.rs`, coverage/diagnostics/linker tests, `docs/architecture/performance.md`, and `docs/reference/mcp-markdown-contracts.md`.
         - T3 (Wave 1) narrows `acdd-core` to `subsystems.rs`, `git/`, and `config/loader.rs`, and adds `src/engine/` because the `ToolId` consumer is `src/engine/guide.rs`.
      2. E1: put the membership table in the arch evaluator, not in `LintIndexData`. Option A was a field on `LintIndexData` (`types.rs`). Option B is a per-run table owned by `db/lint/arch/`. Chose B: only arch evaluation uses this knowledge, and it keeps T1 off `types.rs`. The compiled selector form lives with its owner, `ZoneSelector` (acdd-lint), on top of a compiled glob owned by `path_policy` (`ARCH-PATH-NORMALIZE-SINGLE-OWNER`). Evaluation runs over distinct (src_file, dst_file) pairs and only descends to node facts for pairs that pass. AST-pattern files are read and digest-verified before a rayon section (`Connection` is `!Sync`). `LintScope` is applied before evaluation.
      3. E7: `LintReport` is evaluated once and then paged. A reader-scoped cache inside `CodeMapReader` is keyed by (generation, request minus page, diff context). The MCP server already reuses its cached reader, so MCP paging hits the cache with no MCP code change. CLI `--write-allow` uses the typed report once, and `allow` consumes typed `LintViolation`. The facade `run_lint_with_diff` keeps its paged-Value contract.
      4. `ARCH-L2-HOTPATH-NO-GLOB-MATCH` goes in `.acdd/lint/rules.yaml` as an `ast_pattern` rule. It bans uncompiled `glob_matches`, `matches_path`, and `is_excluded` calls under `db/lint/arch/**`; the membership builder is the only exempt owner.
      5. E3/E4/E10: one closed `UnresolvedReason` wire enum, built with the existing `closed_wire_enum!` in `acdd-core` `contracts/facts.rs`. It goes in core because `src/format` (`ARCH-FORMAT-LEAF`) renders its labels and `db/` cannot see `linker/` (`ARCH-INDEX-DB-ISOLATION`).
         - Schema: a `resolution_coverage.reason_id` column, with `ENGINE_SCHEMA_VERSION` 15→16, so the existing strict-reader mismatch forces a cold rebuild. No in-place migration.
         - The evidence column holds only the structured subject (module, symbol, or method). Sentences are rendered at read time from the enum.
         - `resolution_cause_sql`, `diagnostic_reason`, the `LIKE 'analysis gap:%'` match, the provenance prefix parse, and the `extract_external_module_from_evidence` prefix parse all become reason-id reads.
         - E4 (`NoWorkspaceMethod` → External) is decided in the linker's external-origin decision, using the workspace callable-name set the linker already has.
         - Edge evidence/confidence (`edges` table) stays byte-stable.
         - Schema bump = DB migration under `hitl: pro`. Flagged for owner visibility; it is a version-gated cold rebuild with no data loss.
      6. E6/E9/E11 (T3): `CodeCommand` in `src/state_bridge/code_domain/`, beside `StateCommand`; `ToolId` closed enum beside `SubsystemId`. Budget exhaustion is mapped once from `IndexError::OperationInterrupted` into a shared host formatter used by the CLI error exit and `src/mcp/response.rs`.
         - `run_git_raw`: the acdd-core owner is canonical; the acdd-state `pub(super)` twin is removed in favor of its `run_git_checked*` error adapters.
         - `load_adapter`: core keeps config parsing; the 1-line `scanner::load_adapter` delegate is removed (callers use `load_workspace`); `Server::load_adapter` routes through `WorkspaceServices` (`INV-WORKSPACE-SERVICES-SINGLE-OWNER`).
    - 'PF-006 blueprint decision (R2 content, resubmitted R3 to close F4 #2020 with a real decision id). No ADR, no new crates/crate edges, protected paths untouched. Three tasks: (1) arch-lint-precompiled-selectors-and-typed-report [AC-01, max_net_loc 350]: compiled glob in acdd_core::path_policy (single matching algorithm), compiled ZoneSelector in acdd-lint, per-run file-pair membership table in db/lint/arch, rayon AST-pattern section after digest verification, early LintScope, typed LintReport evaluated once and paged by one owner, CodeMapReader-scoped cache keyed by (paging::generation, request minus page incl. live request.architecture digest, diff), single evaluation for --write-allow, new ARCH-L2-HOTPATH-NO-GLOB-MATCH rule; output byte-identical. (2) hotspots-join-and-typed-resolution-reasons [AC-02/03, 400]: covered-set membership replaces covered JOIN json_each in db/symbols/test_discovery.rs; closed UnresolvedReason wire enum in acdd-core contracts/facts.rs; resolution_coverage.reason_id + subject-only evidence; ENGINE_SCHEMA_VERSION 15->16 via strict-reader cold rebuild (no migration); prose parsers in reader/diagnostics, symbols/inspect, duplicates/provenance, lint/types retired; linker NoWorkspaceMethod external classification with no new resolved edges and edit-pulse external findings unchanged. (3) shared-code-command-layer-and-parallel-owners [AC-04, 400]: CodeCommand in src/state_bridge/code_domain shared by CLI+MCP, ToolId beside SubsystemId in acdd-core, shared budget-exhaustion formatter from IndexError::OperationInterrupted, single run_git_raw in acdd-core git/exec, Server::load_adapter removed in favor of WorkspaceServices, scanner::load_adapter retained as single zone-bound loader. Wave 0 = tasks 1+2 (file-disjoint: task1 excludes db/lint/types.rs, eval.rs, edit_pulse/); task 3 consumes LintReport + UnresolvedReason seams.'
    - '{"decision": "Keep compact subject-only coverage_evidence + typed UnresolvedReason reason_id (zero legacy prose bloat). Extended T2 test scope cleanly via acdd sync (disjoint from T1) so all failing tests across languages, linker, core, mcp, query_context, commitment_integrity, incremental, receivers, and framework_manifests can be migrated cleanly to assert on typed reason_id / compact subject. Note max_net_loc counts production LOC only (currently +159/400)."}'
    - 'BLOCKED on verify: TASK_SCOPE_CONFLICT. Required 1-line edit in tests/core/compact_schema.rs (INSERT INTO resolution_coverage needs the new reason_id column value: ...,''resolved'',1,0) is reserved by pending task shared-code-command-layer-and-parallel-owners, so extend-scope is refused. Everything else is green: all 15 test binaries pass, lint 0/0, duplicates 0, dead_tails 0, rustfmt, clippy -D warnings, validate ok. Need coordinator ruling: grant this exact file to T2 (or amend T3''s reservation). Edit is already in the worktree; no production workaround possible (schema v16 column is mandatory).'
    - '{"approved_max_net_loc": 430, "reason": "Allow +30 net prod LOC headroom above 400 to add CodeCommand::Impact for CLI+MCP parity per #2060"}'
    deferred_findings:
    - 'T1 arch_review deferred (non-blocking): (1) ZoneSelector::admits_path memoizes includes from the FIRST zones map and ignores later zones args; sound today (all callers pass arch.zones, path_list_selector has no zones), but the pub signature invites misuse - consider binding zones at compile time instead of per call. (2) PathMatcher.admitted table lives for the ArchitectureConfig lifetime, not per run (spec said membership table in db/lint/arch); pure fn of path+zones so no staleness. (3) LintReportCache key is generation-based; ast_pattern/doc source digest staleness is frozen per cached report within one generation - mitigated by MCP check_rebuild_needed bumping generation. (4) ARCH-L2-HOTPATH-NO-GLOB-MATCH lives as an acdd-rule fence in docs/architecture/indexing.md next to NO-REGEX-NEW rather than .acdd/lint/rules.yaml; loaded (105 rules) and 4/4 fixtures pass.'
    - 'T1 arch_review R2 deferred (non-blocking): (1) predicates.rs check_single_owner_edge_violation / check_external_rule_violation build PathMembership::for_globs(owner_paths) per call (per surviving edge / per external occurrence) - cost-equivalent to the old glob_matches and out of the new rule''s AST reach; the graph-path owner check is already redundant after the pair gate. Proper fix (pass precompiled owners) needs an edit_pulse/rules.rs signature change, which is sibling-owned in Wave 0 -> fold into a follow-up once edit_pulse is free. (2) CodeMapReader::run_lint_once is a single-caller cache-bypass twin of run_lint_with_diff (state_bridge check.rs one-shot uses the cached path); consider dropping it and letting the CLI use run_lint_with_diff. (3) eval_ast_patterns_batched compiles rules once globally only to get files_by_group, then again per rayon chunk. (4) Node predicates (selector_matches_node via acdd-lint ZoneSelector glob_matches) still run uncompiled per surviving edge by design.'
    - 'arch_review R3 deferred (non-blocking): two external producers still write a constant untyped label via the legacy writer with reason Unclassified: linker/html/relations.rs:155 (push_coverage ''remote HTTP endpoint'') and linker/framework/framework_relations.rs:219 (reference_coverage external ''remote HTTP endpoint''). Live workspace has 0 such rows (external reason_id=0 count 0), evidence is a fixed interned label, no reader parses it. Follow-up: add an append-only RemoteEndpoint reason (or route through push_coverage_reason) and extend the push_coverage_reason debug_assert to external+Unclassified so the external invariant is enforced, not workspace-dependent. Also: marker literals ''trait_object_dispatch''/''macro_expansion_not_analyzed'' are duplicated between linker producers and db readers (inspect.rs, provenance.rs) — candidate for a shared acdd-core constant.'
    - 'arch_review R2 deferred (not blocking): (1) WorkspaceServices::open_fresh_codemap falls back to open_or_rebuild_codemap under cfg(not(feature="lint")) because ensure_fresh_worktree_index lives in feature-gated lint_domain although it has no lint dependencies. In --no-default-features builds CLI query/analyze still read a stale index while MCP admission refreshes. Before this change CLI query never refreshed in any build, so this is not a regression. Follow-up: move ensure_fresh_worktree_index to an ungated state_bridge owner and drop the cfg split. (2) PresentationKey keeps CLI-only presentation titles in acdd-core/subsystems.rs. They spell the same strings as ports::RETIRED_MCP_TOOLS and mcp dispatch retired_tool_redirect. A follow-up could make RETIRED_MCP_TOOLS derive from PresentationKey. (3) tests/mcp/lint_tools.rs: the two new tests repeat the ARCH-NO-UNWRAP rules.yaml literal and the paths closure. Hoisting them into one fixture would shrink the tests.'
    - 'PF-006 IR R2 deferred (non-blocking): (1) ADR 0006 amendment says lint sidecars are written through the db/cache.rs writer, but the owner is db/writer/lint_reports.rs (it only borrows cache::suffix); fix the wording. (2) Cold single-file lint is ~1.2s on release; <200ms holds only on a persisted-report hit (each request shape has its own exact key). (3) The 4 first-byte key slots can evict each other between alternating request shapes (full vs single-file); consider more slots or keying the slot by target.'
  metrics_summary:
    decisions_count: 5
    deferred_findings_count: 5
    failed_traces: 0
    passed_traces: 29
    task_receipts_count: 3
    tasks_cancelled: 0
    tasks_completed: 3
    tasks_total: 3
    total_claims: 49
    total_review_cycles: 4
    total_traces: 32
---

# PF-006: Arch-lint precompiled selectors, hotspots join fix, typed resolution reasons, and shared code-command layer

Grounded in the post-`AR-010` architecture audit (`acdd-deep-architecture-research.md`), this milestone eliminates the highest-leverage performance bottlenecks and structural drift in the engine before `LS-006`, `LN-006`, and `AC-007`:
- **22s → <2s arch lint:** precompile file→selector membership once per arch evaluation, evaluate over distinct file pairs (~14.5K pairs vs 116K edges), cache typed `LintReport` per generation for pagination, and add a lint rule banning per-edge uncompiled glob matching.
- **Workspace `analyze --mode hotspots` fix:** replace quadratic `covered JOIN json_each(?1)` in `db/symbols/test_discovery.rs` (`1.6s @ 2k → 0.09s @ 30k`).
- **Typed `UnresolvedReason`:** eliminate prose round-tripping across 15,340 dropped `unknown` rows, cut ~36 MB of un-deduplicated coverage strings, and classify external unresolved method calls.
- **Shared `CodeCommand` + `ToolId`:** converge CLI and MCP code/lint/query dispatch, unify budget-exhaustion hints, and collapse parallel owners (`run_git_raw`, `load_adapter`).

## Tasks in this milestone

### task: arch-lint-precompiled-selectors-and-typed-report

```yaml
task_ref: arch-lint-precompiled-selectors-and-typed-report
target: Build a per-run file-to-selector membership table once per arch evaluation, evaluate YAML arch rules over distinct file pairs with parallel AST-pattern evaluation, return a typed LintReport cached by index generation for paged CLI/MCP reads, and add an ARCH-L2-HOTPATH-NO-GLOB-MATCH lint rule banning uncompiled glob matching inside per-edge lint loops
scope:
- crates/acdd-core/src/path_policy.rs
- crates/acdd-lint/src/selector.rs
- crates/acdd-index/src/db/lint/mod.rs
- crates/acdd-index/src/db/lint/allow.rs
- crates/acdd-index/src/db/lint/ast_pattern.rs
- crates/acdd-index/src/db/lint/arch/
- crates/acdd-index/src/db/lint/catalog/
- crates/acdd-index/src/db/facade/codemap.rs
- src/cli/lint.rs
- src/state_bridge/lint_domain/
- .acdd/lint/
- tests/core/arch_lint.rs
- tests/core/arch_lint/
- tests/acdd/diff_scoped_lint.rs
- tests/acdd/allow_baseline_and_seam_deferral.rs
- tests/mcp/lint_tools.rs
- tests/mcp/lint_surface.rs
- docs/architecture/indexing.md
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: PF-006-arch-lint-hot-20261218062901-2899391-1
  node_cursor: root:arch-lint-precompiled-selectors-and-typed-report.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-t1-pf006
  claim_revision: 1
  contract_revision: 1
  candidate_tree: e08356167517660a516c73188edc6bef7665f24d
  committed_oid: 1ebf1b5dbd3d6e2cd84560a1095e0dba6b2c6ccd
  accepted_at: 2026-12-18T08:13:04.081Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~350` net prod LOC. The per-run file-to-selector membership table is owned by `db/lint/arch/` (built once per arch evaluation); `db/lint/types.rs` (`LintIndexData`, external occurrences) and `db/lint/edit_pulse/rules.rs` belong to the sibling Wave 0 task. The `CodeMapReader` `LintReport` cache key includes a fingerprint of the live `request.architecture` lint config (index generation alone does not change on `.acdd/lint/` edits), so editing rules without reindexing never returns a stale cached report (AR-010 AC-03 live semantics).

### task: hotspots-join-and-typed-resolution-reasons

```yaml
task_ref: hotspots-join-and-typed-resolution-reasons
target: Rewrite the quadratic covered JOIN json_each(?1) in crates/acdd-index/src/db/symbols/test_discovery.rs so workspace analyze --mode hotspots completes well under the 2s budget, introduce a closed UnresolvedReason enum stored as a typed id (replacing English-prose matching in db/reader/diagnostics.rs and deduplicating coverage evidence), and classify unresolved method calls targeting non-workspace names as external
scope:
- crates/acdd-core/src/contracts/facts.rs
- crates/acdd-core/src/config/constants.rs
- crates/acdd-index/src/models/
- crates/acdd-index/src/linker/
- crates/acdd-index/src/db/schema.rs
- crates/acdd-index/src/db/writer/
- crates/acdd-index/src/db/commitments/
- crates/acdd-index/src/db/reader/
- crates/acdd-index/src/db/symbols/
- crates/acdd-index/src/db/traversal/duplicates/
- crates/acdd-index/src/db/lint/types.rs
- crates/acdd-index/src/db/lint/eval.rs
- crates/acdd-index/src/db/lint/edit_pulse/rules.rs
- crates/acdd-index/src/languages/profile/imports.rs
- crates/acdd-index/src/languages/profile/references.rs
- src/format/discovery/overview.rs
- tests/core/coverage_diagnostics.rs
- tests/core/compact_schema.rs
- tests/core/reader_row_limits.rs
- tests/core/schema_and_storage.rs
- tests/core/typed_signals.rs
- tests/core/index_integrity.rs
- tests/languages/
- tests/linker/
- tests/incremental/
- tests/receivers/
- tests/framework_manifests/
- tests/mcp/context/
- tests/mcp/tool_evolution/
- tests/mcp/freshness/
- tests/query_context/
- tests/commitment_integrity/
- docs/architecture/performance.md
- docs/reference/mcp-markdown-contracts.md
extended_scope:
- path: crates/acdd-index/src/languages/profile/imports.rs
  reason: remove ImportLinker::preserves_external_import_line, dead once external-import evidence is typed (module subject only)
- path: crates/acdd-index/src/languages/profile/references.rs
  reason: remove ProfileLinker::framework_member_label, dead once framework member coverage is typed (module subject)
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: PF-006-arch-lint-hot-20261218062901-2899391-1
  node_cursor: root:hotspots-join-and-typed-resolution-reasons.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-t2-pf006
  claim_revision: 1
  contract_revision: 3
  candidate_tree: c817363a5bb89b28bf85bee6c5e6127d120b03d1
  committed_oid: c45be1b9867044f84b9db4be0834af0eae3fd4ad
  accepted_at: 2026-12-18T09:59:40.359Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~400` net prod LOC. Parallel with `arch-lint-precompiled-selectors-and-typed-report`; file-disjoint from it (this task owns `db/lint/types.rs`, `db/lint/eval.rs`, and `db/lint/edit_pulse/rules.rs` — the live external-coverage consumer of `CompactCoverage` — while the sibling owns every other touched `db/lint/` path). Retyping must leave live edit-pulse external findings unchanged: import-backed externals keep their module subject and `NoWorkspaceMethod` external rows produce no new external-symbol findings.

### task: shared-code-command-layer-and-parallel-owners

```yaml
task_ref: shared-code-command-layer-and-parallel-owners
target: Introduce a shared CodeCommand request enum in src/state_bridge/ and ToolId enum beside SubsystemId so CLI and MCP code/lint/query surfaces share dispatch, index refresh, diff flags, and unified error/budget-exhaustion formatting, and consolidate parallel duplicate helpers (run_git_raw, load_adapter) onto single canonical owners
scope:
- crates/acdd-core/src/subsystems.rs
- crates/acdd-core/src/git/
- crates/acdd-core/src/config/loader.rs
- crates/acdd-index/src/scanner/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/languages/dependency_registry/collect.rs
- crates/acdd-index/src/reader/hints.rs
- src/engine/
- crates/acdd-state/src/git_ops/
- src/cli/
- src/mcp/
- src/state_bridge/
- src/format/
- tests/
- docs/reference/
- ROADMAP.md
- CHANGELOG.md
depends_on:
- arch-lint-precompiled-selectors-and-typed-report
- hotspots-join-and-typed-resolution-reasons
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: PF-006-arch-lint-hot-20261218062901-2899391-1
  node_cursor: root:shared-code-command-layer-and-parallel-owners.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-t3-pf006
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 27be928fbfc6ba53dd3fcd0f00ddfc60a4f27335
  committed_oid: 37d32449fab42979f23c851c48c7e642526e80ea
  accepted_at: 2026-12-18T11:34:26.067Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC. Adapter-loading owners: `acdd_core::config::loader::load_adapter` parses config; `acdd_index::scanner::load_adapter` stays the single zone-bound adapter loader used by `pipeline/`, `dependency_registry/collect.rs`, and host callers (not smeared into `load_workspace(..)` call sites); the genuine parallel twin `Server::load_adapter` (`src/mcp/server/types.rs`) is removed in favor of `WorkspaceServices`. `ToolId` replaces tool-name literals in `src/` and `acdd-index` `reader/hints.rs`; only registration tables spell names.
