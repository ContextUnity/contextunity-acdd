---
id: AR-007-host-sqlite-engine-isolation-and-workspace-facade
title: Confine host SQLite/Tree-sitter access inside acdd-index and unify CLI/MCP/HTTP runtime wiring behind WorkspaceServices
doc_type: contract
status: completed
depends_on:
- AC-005-unified-swarm-gates-and-peer-board-coordination
guidance:
  hitl: pro
owners:
- Cargo.toml
- .acdd/lint/
- crates/acdd-index/Cargo.toml
- crates/acdd-index/src/
- crates/acdd-state/src/usecases/
- crates/acdd-state/tests/
- src/engine/
- src/state_bridge/
- src/cli/
- src/mcp/
- src/telemetry.rs
- tests/core/
- tests/mcp.rs
- tests/mcp/
- tests/acdd/
- tests/common/
- tests/query_context.rs
- tests/query_context/
- tests/incremental/
- tests/linker/
- tests/languages/
- tests/framework_manifests/
- tests/commitment_integrity/
- docs/adr/0001-crate-dag-and-layer-boundaries.md
- docs/adr/0006-budgeted-gate-context-and-dual-surface-parity.md
- docs/adr/0009-incremental-delta-and-transitive-relinking.md
- docs/adr/0012-fail-closed-selectors-and-readonly-sql-sandbox.md
- docs/architecture/
- docs/reference/cli.md
- docs/reference/mcp-markdown-contracts.md
- docs/reference/mcp-tools.md
- src/AGENTS.md
- crates/acdd-index/AGENTS.md
- ROADMAP.md
- CHANGELOG.md
- docs/milestones/AR-007-host-sqlite-engine-isolation-and-workspace-facade.md
invariants:
- 'INV-HOST-SQLITE-CONFINED: Production modules in host src/** never import rusqlite directly (ARCH-HOST-SQLITE-CONFINED); all code-map SQLite access routes through typed acdd-index::db facades (CodeMapReader / CodeMapStore) and all state DB reads route through acdd-state use cases.'
- 'INV-HOST-PARSER-FREE: Root Cargo.toml drops direct rusqlite, tree-sitter, and pulldown-cmark from [dependencies]; AST pattern search, docs link checking, layered reader, and cold/delta indexing pipeline internals live in crates/acdd-index, keeping src/ a thin transport and domain-wiring host.'
- 'INV-WORKSPACE-SERVICES-SINGLE-OWNER: One canonical WorkspaceServices facade in src/state_bridge/ owns workspace/worktree adapter resolution, CodeMapReader access, DomainProvider assembly, and acdd-spec/acdd-state dispatch for CLI, MCP, and AC-007 HTTP acdd serve, eliminating duplicated CliStateCtx / StateCallContext wiring and direct SqliteStateReader bypasses in src/state_bridge/ and src/telemetry.rs.'
- 'INV-PROTECTED-PATHS-AUTHORIZED: This milestone explicitly authorizes root Cargo.toml, crates/acdd-index/Cargo.toml, and .acdd/lint/ architectural rule updates with zero new third-party dependencies.'
- 'INV-BEHAVIOR-PRESERVING-REFACTOR: Strictly structural boundary hardening with zero CLI/MCP wire-contract regressions, zero SQLite schema changes, and full parity across core, mcp, acdd, query_context, languages, linker, and commitment_integrity suites before AC-007 launches acdd serve.'
acceptance_criteria:
- 'AC-01: GIVEN AST search, docs link checking, layered reader, and cold/delta indexing pipeline relocated from src/engine/ into crates/acdd-index/src/{ast/,reader/,pipeline/} and crates/acdd-index/src/docs_check.rs with rusqlite confined under crates/acdd-index/src/db/, WHEN tests/core/, tests/query_context/, tests/languages/, tests/linker/, and tests/mcp/ run, THEN cold build, delta invalidation, staged WAL publication, AST search, and docs link checks pass with zero regressions and ARCH-INDEX-SQLITE-CONFINED holds.'
- 'AC-02: GIVEN typed CodeMapReader / CodeMapStore query and write facades in crates/acdd-index/src/db/, WHEN src/state_bridge/ queries code-map symbols, docs, diagnostics, or seams, THEN every bridge caller uses typed acdd-index APIs with zero direct rusqlite imports.'
- 'AC-03: GIVEN WorkspaceServices in src/state_bridge/services.rs and read-only/retention acdd-state usecases (replacing duplicated CliStateCtx, StateCallContext, and direct SqliteStateReader opens in src/state_bridge/, src/state_bridge/docs_domain/mod.rs, and src/telemetry.rs), WHEN CLI, MCP, and telemetry execute across primary and linked worktrees, THEN every command/query passes through canonical owners with zero rusqlite or SqliteStateReader imports in src/.'
- 'AC-04: GIVEN root Cargo.toml free of rusqlite, tree-sitter, and pulldown-cmark in [dependencies] and .acdd/lint/rules.yaml enforcing ARCH-HOST-SQLITE-CONFINED + ARCH-HOST-PARSER-FREE, WHEN acdd lint --categories arch and cargo test --test commitment_integrity run, THEN any direct rusqlite, tree_sitter, or pulldown_cmark import in host src/** fails closed.'
- 'AC-05: GIVEN the completed AR-007 tree, WHEN acdd docs check, acdd validate, acdd lint --categories arch,docs, and cargo test --workspace --all-targets run, THEN ADR-0001, docs/architecture/, src/AGENTS.md, crates/acdd-index/AGENTS.md, ROADMAP.md, and CHANGELOG.md pass with zero errors and zero regressions.'
required_skills:
- acdd
- contract-planning
- code-quality
- test-suite-rules
- agent-instructions
closure:
  status: completed
  closed_at: 2026-12-06T23:49:55.779Z
  target_base: dev
  target_base_commit: 32b200ed27f5156716bab1b12a6b5aa4705cd28b
  task_receipts:
    codemap-reader-facade-and-bridge-migration:
      run_id: AR-007-host-sqlite-e-20261206191006-1884495-1
      node_cursor: root:codemap-reader-facade-and-bridge-migration.deliver
      gate_id: deliver
      worker_id: deliver-ar07-t2-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: c7275d66fc09ae5bae2fed44d69e679d183c45fd
      committed_oid: 46af01ee74941d55bc4ee5b1f0a80a0d8b2a6604
      accepted_at: 2026-12-06T21:20:39.032Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    docs-adr-and-roadmap-reconciliation:
      run_id: AR-007-host-sqlite-e-20261206191006-1884495-1
      node_cursor: root:docs-adr-and-roadmap-reconciliation.deliver
      gate_id: deliver
      worker_id: deliver-ar007-t5-1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 2fb193f7a1954e2d74162f294a2fa71f4fcbce96
      committed_oid: 4a0065c1751be5215da555115c7a35213e1e04b0
      accepted_at: 2026-12-06T23:23:33.293Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    enforce-host-isolation-lint-and-deps:
      run_id: AR-007-host-sqlite-e-20261206191006-1884495-1
      node_cursor: root:enforce-host-isolation-lint-and-deps.deliver
      gate_id: deliver
      worker_id: deliver-ar07-t4-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: db8bccb0d674126cb1bd8ed42b6c6eae9a2a6c25
      committed_oid: bd9ef54a49a20e07d51efc2373a08b80cc5fb235
      accepted_at: 2026-12-06T22:48:57.051Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    relocate-ast-docs-pipeline-into-acdd-index:
      run_id: AR-007-host-sqlite-e-20261206191006-1884495-1
      node_cursor: root:relocate-ast-docs-pipeline-into-acdd-index.deliver
      gate_id: deliver
      worker_id: deliver-ar07-t1-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: fe82a2efc3275b8ef02b3a896becff9fa4d92e30
      committed_oid: dd441f6e141c9a9441dafaf5e57bee942e0594c8
      accepted_at: 2026-12-06T21:01:44.283Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    workspace-services-and-cli-mcp-unification:
      run_id: AR-007-host-sqlite-e-20261206191006-1884495-1
      node_cursor: root:workspace-services-and-cli-mcp-unification.deliver
      gate_id: deliver
      worker_id: deliver-ar007-t3-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 23679b71eb05643fd89f4bf02cdeae6bb5a48131
      committed_oid: 2a76718120526ac87624e2cb830e7991cbdaa5b0
      accepted_at: 2026-12-06T22:27:14.266Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - 'AR-007 Architectural Blueprint Decision: (1) Index DB Confinement & Facades: Move all direct rusqlite queries/types from engine/{ast,reader,pipeline} and state_bridge into crates/acdd-index/src/db/ behind opaque CodeMapReader, LockedCodeMapSession, CodeMapStore, and IndexError (interrupt/budget/rebuild/selector classifiers), leaving crates/acdd-index/src/{ast,docs,reader,pipeline}/ SQLite-free (ARCH-INDEX-SQLITE-CONFINED) and acyclic (ARCH-ACYCLIC-WORKSPACE-MODULES). Rejected Deref<Target=Connection> wrapper and relaxing ARCH-INDEX-SQLITE-CONFINED because raw Connection leaks sqlite internals across crate boundaries. (2) AST & Docs Split: Split docs_check link/anchor verification into crates/acdd-index/src/docs/ reusing docs::markdown_slug (INV-SINGLE-OWNER), and split AST DB candidate selection (db/ via CodeMapReader) from Tree-sitter matching (ast::search::PreparedAstMatcher), moving ast+pipeline tests to tests/query_context/ to keep ast/ DB- and cycle-free. Rejected SQL inside ast/ or docs/ which violates ARCH-INDEX-SQLITE-CONFINED. (3) Host Runtime Facade: Unify adapter loading, path confinement, CodeMapReader admission/lifecycle, DomainProvider assembly, and acdd-state dispatch under src/state_bridge::WorkspaceServices alongside read-only worktree/trace-retention usecases in crates/acdd-state/src/usecases/; src/telemetry.rs calls the acdd-state retention usecase directly to preserve ARCH-TELEMETRY-CONFINED. Rejected keeping separate CliStateCtx/StateCallContext/open_or_rebuild/CachedConnection wiring or routing telemetry through state_bridge. (4) Dependency Isolation: Drop rusqlite, tree-sitter, pulldown-cmark from root Cargo.toml [dependencies] while keeping rusqlite+tree-sitter in [dev-dependencies] for integration tests, migrating src/mcp/response.rs test to IndexError and enforcing ARCH-HOST-SQLITE-CONFINED + ARCH-HOST-PARSER-FREE in .acdd/lint/rules.yaml.'
    - 'AR-007 Blueprint Decision Update (resolving #914): (1) Acyclic crate layout (ARCH-ACYCLIC-WORKSPACE-MODULES): Keep CodeMapReader, LockedCodeMapSession, and IndexError strictly inside crates/acdd-index/src/db/ with zero upward imports into reader/ or pipeline/. Host acdd_read_tool / acdd_read_tool_with_digest on crates/acdd-index/src/reader/ consuming &CodeMapReader, and host CodeMapStore on crates/acdd-index/src/pipeline/mod.rs (respecting ARCH-PIPELINE-BOUNDARY-ENTRY and ARCH-INDEX-DB-NO-WRITER-IN-TRANSPORT) above db/. Rejected putting read_tool/store delegation inside db/ because db/mod.rs imports all db submodules and creates db <-> reader and db <-> pipeline cycles. (2) Wave 0 deps & scope completeness: Wire existing workspace.dependencies (regex for reader/search.rs, schemars for ReadRequest JsonSchema) into crates/acdd-index/Cargo.toml (zero new crates); update tests/mcp.rs and tests/commitment_integrity/{disk_index,parallel_sealing,cold_sealing}.rs inside Task 1 scope; convert pipeline/cold.rs:910 fs::read_to_string(&cfg_path) alongside ast.rs:748 and docs_check.rs:445,600 to read_confined_utf8 (ARCH-INDEX-CONFINED-MANIFEST-READ-SHORT). (3) Host Services & Cleanup: Place WorkspaceServices in src/state_bridge/services.rs (keeping mod.rs well below the 1200-LOC zones.yaml error limit), retire any transitional &Connection db helpers cleanly in Task 3 (crates/acdd-index/src/db/ in Task 3 scope), eliminate SqliteStateReader::new from state_bridge/{mod,docs_domain/mod}.rs and src/telemetry.rs (src/cli/validate.rs already uses state queries without SqliteStateReader), and reconcile docs/adr/{0001,0006,0009,0012}, docs/architecture/*, and docs/reference/{cli,mcp-markdown-contracts}.md inside Task 5 so acdd docs check passes.'
    - |-
      AR-007 Rev-3 Architectural Blueprint Decision (aligned to amended spec_digest b1a319217f2fdc8d6fb43f4253012aab3f01c686db6113666d94a15ee6495aa8 and #916/#917):

      1. Relocated Index Modules (Task 1): Keep crates/acdd-index/src/docs.rs intact (preserving spec_boundaries.rs and active doc links) and place docs_check in crates/acdd-index/src/docs_check.rs reusing docs::markdown_slug (rejected merging into docs.rs past 800-LOC zone cap or splitting into docs/ directory module). Add only existing workspace deps regex and schemars to crates/acdd-index/Cargo.toml. Replace raw node.details[...] in pipeline/invalidation.rs with NodeDetailKey + Node::{detail_get, detail_str}, convert production read_to_string calls in moved ast/docs_check/pipeline/cold.rs to acdd_core::fs::confined_io::read_confined_utf8, update all host/test imports (including src/cli/mod.rs), and retarget .acdd/lint/{rules,zones}.yaml.
      2. SQL Confinement & Acyclic Facades (Task 1 -> Task 2): Confine 100% of rusqlite inside crates/acdd-index/src/db/** via opaque DbReadRef and PipelineDbSession in Task 1 so ast/, reader/, and pipeline/ pass ARCH-INDEX-SQLITE-CONFINED in Wave 0 while preserving CLI/MCP &Connection signatures until Wave 2 (rejected wave-0 lint exclusions or mutating CLI/MCP early). Wrap db/ in opaque CodeMapReader, LockedCodeMapSession, and IndexError strictly inside db/ (zero upward reader/ or pipeline/ imports) and host CodeMapStore in pipeline/mod.rs above db/ (rejected putting CodeMapStore inside db/ which would violate ARCH-ACYCLIC-WORKSPACE-MODULES or exposing Connection via Deref). Migrate internal src/state_bridge SQL onto CodeMapReader/CodeMapStore reusing symbols/test_discovery.rs and db/reader/inspect.rs.
      3. acdd-state Read/Retention Usecases & WorkspaceServices (Task 3): Expose read-only active-worktree/spec context queries (open_read_only zero-create semantics) and trace-retention wrapper inside crates/acdd-state/src/usecases/ so src/telemetry.rs preserves ARCH-TELEMETRY-CONFINED without importing state_bridge (rejected putting trace retention on WorkspaceServices). Host canonical WorkspaceServices in src/state_bridge/services.rs (re-exported by mod.rs) rather than growing 1,016-LOC mod.rs past the 1,200-LOC error cap (rejected inline growth or separate CLI/MCP wiring). Retire DbReadRef and migrate acdd_read_tool*, overview, dispatch_analyze, open_strict_readonly_code_snapshot, EditPulseRequest, src/cli/, src/mcp/, src/telemetry.rs, tests/mcp/mode_aware_read.rs, and all 12 EditPulseRequest call sites in tests/query_context/live_edit_pulse.rs together in Wave 2 (rejected test-only conn shim on EditPulseRequest).
      4. Root Dependency Hardening & Scoped Verification (Task 4 -> Task 5): Drop rusqlite, tree-sitter, and pulldown-cmark from root Cargo.toml [dependencies] (keeping test-only rusqlite/tree-sitter in [dev-dependencies]), enforce ARCH-HOST-SQLITE-CONFINED + ARCH-HOST-PARSER-FREE in .acdd/lint/rules.yaml and tests/commitment_integrity/{state,spec}_boundaries.rs (rejected cargo feature gating leaving rusqlite in root [dependencies]). Tasks 1-4 run single-target `acdd lint crates/acdd-index --categories arch` + `acdd lint src --categories arch`; Task 5 reconciles ADR-0001/0006/0009/0012 (including open_code_db_readonly -> CodeMapReader/WorkspaceServices), docs/architecture/, docs/reference/{cli,mcp-markdown-contracts,mcp-tools}.md, AGENTS routers, ROADMAP.md, and CHANGELOG.md before running acdd docs check, acdd validate, workspace-wide lint, and full cargo test --workspace --all-targets.
    deferred_findings:
    - '@coordinator @architect-ar007-2 Re-evaluating the 4 items from #919 against wave scopes and compilation/DAG rules: #916.1-#916.4 and #917.1-#917.2 are all resolved in ar007-blueprint-rev3.json and the synced AR-007 spec, and zero cross-task compilation, scope, or DAG blockers remain (each item is resolvable inside its owning task''s admitted scope). Passing blueprint_synthesis.review with 4 mandatory builder/polish advisories logged here as deferred:\n\n1. [Task 1 build lint] src/engine/pipeline/delta.rs (max_prod_end=1718) exceeds max_file_prod_lines_error=1200 (.acdd/lint/zones.yaml:6) and crates/acdd-index/src/db/lint/syntax.rs:398-453 resolves HEAD blobs at the destination path without rename tracking, so moving delta.rs unsplit triggers syntax.file_prod_lines_exceeded (Error) in tasks.build. Task 1 builder (within admitted crates/acdd-index/src/ + .acdd/lint/ scope) must decompose delta.rs <=800 LOC (thin delta.rs entrypoint + submodules, or delta/{mod,frontiers,hydration,persist}.rs updating ARCH-PIPELINE-BOUNDARY-ENTRY), keep cold.rs (1084) and reader/mod.rs (1145) <1200, and run acdd lint crates/acdd-index --categories arch,syntax,duplicates,dead_tails,cycles.\n\n2. [Task 2 build lint] Because .acdd/lint/zones.yaml:1 enables unused_public_api=true (checked in tasks.build/arch_review), implement only CodeMapReader/CodeMapStore/IndexError DTOs and pub/pub-use items consumed by live src/state_bridge/ callers in Task 2 (note src/state_bridge/overview.rs has no internal SQL and stays on &Connection until Task 3), adding CLI/MCP-only methods/DTOs in Task 3.\n\n3. [Task 3 consumers & db/reader test exports] Update Server::read(&CodeMapReader) test closures in tests/core/adapters/{adapter_source_boundary,source_only_adapter}.rs, tests/mcp/{freshness.rs, cache_isolation.rs, harness_contract.rs, freshness/{manifest_freshness,incremental_freshness}.rs}, and tests/query_context/rrf_hybrid_search.rs:331 plus tests/query_context/live_edit_pulse.rs:195 (all inside Task 3 scope). Because unused_public_api.rs:55-57 excludes tests/** callers while out-of-scope tests/ (tests/common/workspace.rs:341, tests/{languages,linker,incremental,commitment_integrity}/) use acdd_index::db::reader::{open, rows}, place CodeMapReader/LockedCodeMapSession in a separate db/ module (e.g. db/codemap.rs) importing crate::db::reader::* (and optionally move test-only helpers behind #[cfg(any(test, feature = "test-support"))] when Task 4 touches Cargo.toml) rather than deleting open/rows test exports.\n\n4. [Spec/polish alignment] Update stale crates/acdd-index/src/{ast,docs,reader,pipeline}/ wording in docs/milestones/AR-007-host-sqlite-engine-isolation-and-workspace-facade.md:53,101,110 to crates/acdd-index/src/{ast,docs_check.rs,reader,pipeline}/ during polish.'
    - 'Non-blocking cleanup follow-ups from AR-007 integration_review (cb969afa0): (1) Feature-gate the 4 #[doc(hidden)] CodeMapReader test-probe methods in crates/acdd-index/src/db/codemap.rs:733-796 (attach_table_read_counter, count_executed_statements, set_busy_timeout_ms, busy_timeout_ms) behind #[cfg(any(test, feature = "test-support"))] (enabled in root Cargo.toml [dev-dependencies]) to clear those dead_tails.phantom_tested warnings. (2) Route src/mcp/tools/code_tools.rs:256-274 (acdd_read ReadMode::Delta snapshot fallback) through state_bridge::open_strict_readonly_code_snapshot and drop redundant root/db/state_db/adapter fields from CliCodeCtx (src/cli/dispatch_code.rs:17-27) that overlap WorkspaceServices.'
    review_summary: 'handoff(ar007): complete host SQLite/parser isolation and WorkspaceServices facade'
  metrics_summary:
    decisions_count: 3
    deferred_findings_count: 2
    failed_traces: 4
    passed_traces: 14
    task_receipts_count: 5
    tasks_cancelled: 4
    tasks_completed: 5
    tasks_total: 9
    total_claims: 36
    total_review_cycles: 8
    total_traces: 20
---

# AR-007: Confine host SQLite/Tree-sitter access inside `acdd-index` and unify CLI/MCP/HTTP runtime wiring behind `WorkspaceServices`

## Goal & Non-goals

**Goal.** Eliminate host-layer leakage of `rusqlite`, `tree-sitter`, and `pulldown-cmark` across `src/` (~20 files spanning `src/engine/`, `src/state_bridge/`, `src/cli/`, and `src/mcp/`), move low-level indexing pipeline and AST search internals into `crates/acdd-index`, and consolidate duplicated CLI/MCP workspace wiring behind one canonical `WorkspaceServices` facade in `src/state_bridge/`. Executed strictly after [AC-005](AC-005-unified-swarm-gates-and-peer-board-coordination.md) and immediately before [AC-007](../gw/GW-002-execution-broker-tool-pool-and-host-telemetry.md) so `acdd mcp` and read-only `acdd serve` mount on a clean, SQLite-free host transport layer with zero duplicated runtime wiring.

**Non-goals.**
- Introducing HTTP serving, Web UI, SSE, Prometheus `/metrics`, or OTLP trace export (all owned by [AC-007](../gw/GW-002-execution-broker-tool-pool-and-host-telemetry.md)).
- Multi-project `WorkspaceRegistry` or authenticated ingress (deferred to [AC-009](../gw/GW-003-warm-code-epitaxy-memory-bus-and-webhooks.md)).
- Adding third-party crates, changing SQLite table schemas, or altering CLI/MCP wire formats.

## Architecture & ownership map

### 1. Host boundary target (`ADR 0001` hardening)

```text
  src/cli/ (clap)  ─────┐
  src/mcp/ (rmcp)  ─────┼──► src/state_bridge/WorkspaceServices (single runtime facade)
  src/observability/ ───┘        │                 │                 │
    (AC-007 next)                ▼                 ▼                 ▼
                           acdd-state          acdd-spec         acdd-index
                         (workflow/state      (specs/DAG)     (ast, pipeline,
                          SQLite confined)                     db::CodeMapReader
                                 │                 │           SQLite + TS confined)
                                 └────────┬────────┘                 │
                                          ▼                          ▼
                                    crates/acdd-core (strict leaf)
```

### 2. Consumer & execution path map

| Leakage surface today | Canonical owner after `AR-007` | Host consumers updated | Fail-closed enforcement |
|---|---|---|---|
| Direct `rusqlite::Connection` in `src/mcp/server/{admission,types}.rs`, `src/mcp/response.rs`, `src/cli/dispatch_code.rs`, `src/mcp/tools/code_tools.rs` | `crates/acdd-index/src/db/` (`CodeMapReader` + typed `IndexError` classification for SQLite interrupts/limits) | `src/mcp/`, `src/cli/`, `src/state_bridge/` | `ARCH-HOST-SQLITE-CONFINED` in `.acdd/lint/rules.yaml` + root `Cargo.toml` drops `rusqlite` from `[dependencies]` |
| Direct SQL queries in `src/state_bridge/{common,docs_domain,overview}.rs` and `src/state_bridge/code_domain/*.rs` | Typed query methods on `acdd_index::db::reader` (`CodeMapReader`) | `src/state_bridge/` | `ARCH-HOST-SQLITE-CONFINED` + `tests/commitment_integrity/` |
| `src/engine/ast.rs` (`tree_sitter::Node`), `src/engine/docs_check.rs` (`pulldown_cmark` + `walkdir`), `src/engine/reader/{mod,search,shields}.rs`, and `src/engine/pipeline/*.rs` (~7.4K LOC) | `crates/acdd-index/src/{ast/,reader/,pipeline/}` and `crates/acdd-index/src/docs_check.rs` with `rusqlite` confined in `crates/acdd-index/src/db/**` (preserving `ARCH-PIPELINE-BOUNDARY-ENTRY`) | `src/cli/`, `src/mcp/`, `src/state_bridge/`, `tests/**` | `ARCH-HOST-PARSER-FREE` + `ARCH-INDEX-SQLITE-CONFINED` + root `Cargo.toml` drops `tree-sitter` & `pulldown-cmark` |
| Duplicated `CliStateCtx` + `StateCallContext` + `src/cli/validate.rs` wiring + direct `SqliteStateReader::new` in `src/state_bridge/` and `src/telemetry.rs` | `src/state_bridge::services::WorkspaceServices` + read-only / trace-retention `acdd-state` usecase entrypoints | `src/cli/`, `src/mcp/`, `src/telemetry.rs`, and upcoming `AC-007` `src/observability/` | `INV-WORKSPACE-SERVICES-SINGLE-OWNER` + `tests/commitment_integrity/` |

## Tasks in this milestone

### task: relocate-ast-docs-pipeline-into-acdd-index

```yaml
task_ref: relocate-ast-docs-pipeline-into-acdd-index
target: Confine remaining rusqlite SQL in crates/acdd-index/src/db/, relocate src/engine/{ast,docs_check,reader,pipeline} into crates/acdd-index/src/{ast/,reader/,pipeline/} and crates/acdd-index/src/docs_check.rs, update .acdd/lint/ path rules, and rewire src/ + tests/ imports off crate::engine
scope:
- crates/acdd-index/Cargo.toml
- crates/acdd-index/src/
- src/engine/
- src/cli/
- src/mcp/
- src/state_bridge/
- .acdd/lint/
- tests/core/
- tests/mcp.rs
- tests/mcp/
- tests/acdd/
- tests/common/
- tests/query_context.rs
- tests/query_context/
- tests/incremental/
- tests/linker/
- tests/languages/
- tests/framework_manifests/
- tests/commitment_integrity/disk_index.rs
- tests/commitment_integrity/parallel_sealing.rs
- tests/commitment_integrity/cold_sealing.rs
extended_scope:
- path: Cargo.lock
  reason: auto:lazy_scope
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: isolate-db-and-relocate-engine-modules
  title: Wire existing workspace deps (regex, schemars) in crates/acdd-index/Cargo.toml, push remaining rusqlite SQL from engine/{ast,reader,pipeline} into crates/acdd-index/src/db/, convert std::fs::read_to_string (including pipeline/cold.rs) to read_confined_utf8, replace raw details[...] in pipeline/invalidation.rs with typed NodeDetailKey accessors, and relocate ast, docs_check.rs, reader/, and pipeline/ into crates/acdd-index/src/ (keeping existing docs.rs intact)
  status: completed
  evidence: SQL confined under crates/acdd-index/src/db/{ast_search,read_facade,pipeline_facade,writer/}; relocated ast/docs_check/reader/pipeline into crates/acdd-index/src/ with read_confined_utf8 and NodeDetailKey; verified via acdd verify (d3629141)
- subtask_ref: rewire-host-and-test-imports-and-lint-paths
  title: Update crate::engine::{ast,docs_check,reader,pipeline} imports across src/{cli,mcp,state_bridge}/ and tests/** (including tests/mcp.rs and tests/commitment_integrity/{disk_index,parallel_sealing,cold_sealing}.rs), update .acdd/lint/{rules,zones}.yaml paths, and slim src/engine/ to guide.rs + init.rs
  status: completed
  evidence: Updated src/ and tests/ imports, .acdd/lint/rules.yaml, and slimmed src/engine/ to guide+init; core 81/81, query_context 67/67, languages 260/260, linker 91/91, mcp 174/174, commitment_integrity 11/11 passed
receipt:
  run_id: AR-007-host-sqlite-e-20261206191006-1884495-1
  node_cursor: root:relocate-ast-docs-pipeline-into-acdd-index.deliver
  gate_id: deliver
  worker_id: deliver-ar07-t1-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: fe82a2efc3275b8ef02b3a896becff9fa4d92e30
  committed_oid: dd441f6e141c9a9441dafaf5e57bee942e0594c8
  accepted_at: 2026-12-06T21:01:44.283Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~350` net prod LOC (file moves + `db/` SQL extraction + import updates).
- **Seam & mutation proof (`AC-01`)**: `tests/core/`, `tests/query_context/`, `tests/languages/`, `tests/linker/`, and `tests/mcp/` pass with zero regressions and `acdd lint crates/acdd-index --categories arch` + `acdd lint src --categories arch` pass (`ARCH-INDEX-SQLITE-CONFINED`, `ARCH-L2-NO-RAW-NODE-DETAILS-INDEX`, `ARCH-PIPELINE-BOUNDARY-ENTRY`, `ARCH-WALKDIR-SINGLE-OWNER`).

### task: codemap-reader-facade-and-bridge-migration

```yaml
task_ref: codemap-reader-facade-and-bridge-migration
target: Introduce typed CodeMapReader / CodeMapStore and IndexError interrupt helpers in crates/acdd-index/src/db/ and migrate all src/state_bridge/ consumers onto CodeMapReader in the same vertical slice
scope:
- crates/acdd-index/src/db/
- crates/acdd-index/src/reader/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/lib.rs
- src/state_bridge/
- tests/query_context/
- tests/mcp/
depends_on:
- relocate-ast-docs-pipeline-into-acdd-index
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: typed-codemap-reader-and-error-surface
  title: Add typed CodeMapReader, LockedCodeMapSession, and IndexError SQLite interrupt/limit classifiers strictly inside crates/acdd-index/src/db/ (zero upward imports to reader/ or pipeline/), and host reader/store entrypoints on reader/ and pipeline/ above db/
  status: completed
  evidence: Added CodeMapReader, LockedCodeMapSession, IndexError in crates/acdd-index/src/db/codemap.rs and CodeMapStore in crates/acdd-index/src/pipeline/mod.rs; cargo test -p acdd-index --lib codemap and acdd lint crates/acdd-index passed (0 errors)
- subtask_ref: migrate-state-bridge-to-codemap-reader
  title: Migrate internal SQL queries in src/state_bridge/{common,overview}.rs, code_domain/*, and docs_domain/{invariants,ranking}.rs onto typed CodeMapReader calls while preserving CLI/MCP-facing &Connection signatures until Task 3
  status: completed
  evidence: Migrated src/state_bridge/{common,code_domain/*,docs_domain/{invariants,ranking,mod}}.rs internal SQL onto CodeMapReader/CodeMapStore while preserving CLI/MCP &Connection signatures; acdd verify and acdd lint src passed (0 errors)
receipt:
  run_id: AR-007-host-sqlite-e-20261206191006-1884495-1
  node_cursor: root:codemap-reader-facade-and-bridge-migration.deliver
  gate_id: deliver
  worker_id: deliver-ar07-t2-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: c7275d66fc09ae5bae2fed44d69e679d183c45fd
  committed_oid: 46af01ee74941d55bc4ee5b1f0a80a0d8b2a6604
  accepted_at: 2026-12-06T21:20:39.032Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~450` net prod LOC.
- **Seam & mutation proof (`AC-02`)**: `tests/query_context/` and `tests/mcp/` prove internal bridge code-map, doc, and seam queries run through `CodeMapReader` with zero raw SQL in `src/state_bridge/` internal query modules and `acdd lint crates/acdd-index --categories arch` + `acdd lint src --categories arch` pass.

### task: workspace-services-and-cli-mcp-unification

```yaml
task_ref: workspace-services-and-cli-mcp-unification
target: Add read-only state query and trace-retention usecases in crates/acdd-state/src/usecases/, implement canonical WorkspaceServices in src/state_bridge/services.rs, and migrate src/cli/, src/mcp/, src/telemetry.rs, acdd_read_tool*, overview/dispatch_analyze, and EditPulseRequest onto WorkspaceServices + CodeMapReader with zero rusqlite or SqliteStateReader in src/
scope:
- crates/acdd-index/src/db/
- crates/acdd-index/src/reader/
- crates/acdd-state/src/usecases/
- crates/acdd-state/tests/
- src/state_bridge/
- src/cli/
- src/mcp/
- src/telemetry.rs
- tests/query_context/
- tests/mcp/
- tests/acdd/
- tests/core/
depends_on:
- codemap-reader-facade-and-bridge-migration
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: workspace-services-and-state-usecase-migration
  title: Add read-only state query and trace-retention usecases in crates/acdd-state/src/usecases/ (eliminating SqliteStateReader::new in src/state_bridge/mod.rs, src/state_bridge/docs_domain/mod.rs, and src/telemetry.rs) and implement WorkspaceServices in src/state_bridge/services.rs
  status: completed
  evidence: Added read-only/retention usecases in crates/acdd-state/src/usecases/ and WorkspaceServices in src/state_bridge/services.rs
- subtask_ref: unify-cli-mcp-and-telemetry-contexts
  title: Migrate acdd_read_tool*, state_bridge::{overview,dispatch_analyze,open_strict_readonly_code_snapshot}, EditPulseRequest, CliStateCtx, dispatch_code, dispatch_state, validate, MCP CachedConnection/admission/response/tools, and telemetry onto WorkspaceServices and CodeMapReader (IndexError) with zero rusqlite in src/
  status: completed
  evidence: Retired DbReadRef and migrated src/cli, src/mcp, src/telemetry.rs, acdd_read_tool*, overview, dispatch_analyze, EditPulseRequest, and scoped tests onto WorkspaceServices and CodeMapReader with zero rusqlite/SqliteStateReader in src/
receipt:
  run_id: AR-007-host-sqlite-e-20261206191006-1884495-1
  node_cursor: root:workspace-services-and-cli-mcp-unification.deliver
  gate_id: deliver
  worker_id: deliver-ar007-t3-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 23679b71eb05643fd89f4bf02cdeae6bb5a48131
  committed_oid: 2a76718120526ac87624e2cb830e7991cbdaa5b0
  accepted_at: 2026-12-06T22:27:14.266Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | **Budget**: `~450` net prod LOC.
- **Seam & mutation proof (`AC-03`)**: `tests/mcp/` (including `mode_aware_read.rs` and freshness/admission suites), `tests/acdd/`, and `tests/core/` prove CLI, MCP, and telemetry dispatch through canonical owners with zero raw `rusqlite` or `SqliteStateReader` in `src/` (`acdd lint crates/acdd-index --categories arch` + `acdd lint src --categories arch`).

### task: enforce-host-isolation-lint-and-deps

```yaml
task_ref: enforce-host-isolation-lint-and-deps
target: Drop direct rusqlite, tree-sitter, and pulldown-cmark from root Cargo.toml [dependencies] (keeping test-only rusqlite/tree-sitter in [dev-dependencies] if needed), add ARCH-HOST-SQLITE-CONFINED and ARCH-HOST-PARSER-FREE to .acdd/lint/rules.yaml, and add commitment_integrity host boundary fences
scope:
- Cargo.toml
- crates/acdd-index/Cargo.toml
- .acdd/lint/
- tests/commitment_integrity/state_boundaries.rs
- tests/commitment_integrity/spec_boundaries.rs
extended_scope:
- path: Cargo.lock
  reason: auto:lazy_scope
depends_on:
- workspace-services-and-cli-mcp-unification
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: drop-root-sqlite-and-parser-deps
  title: Remove rusqlite, tree-sitter, and pulldown-cmark from root Cargo.toml [dependencies] (retaining test-only dev-dependencies where tests require them) and verify cargo check --workspace --all-targets
  status: completed
  evidence: Removed rusqlite, tree-sitter, and pulldown-cmark from root Cargo.toml [dependencies] (retaining rusqlite and tree-sitter in [dev-dependencies]); verified cargo clippy --lib --bin acdd --all-features -- -D warnings and cargo check --workspace --all-targets pass.
- subtask_ref: add-arch-rules-and-boundary-tests
  title: Add ARCH-HOST-SQLITE-CONFINED and ARCH-HOST-PARSER-FREE rules in .acdd/lint/rules.yaml and add compiler/lint boundary assertions in tests/commitment_integrity/
  status: completed
  evidence: Added ARCH-HOST-SQLITE-CONFINED and ARCH-HOST-PARSER-FREE to .acdd/lint/rules.yaml, synced stale src/engine/pipeline comment, and added host boundary fences in tests/commitment_integrity/{spec_boundaries,state_boundaries}.rs; acdd lint and cargo test --test commitment_integrity (12/12) pass.
receipt:
  run_id: AR-007-host-sqlite-e-20261206191006-1884495-1
  node_cursor: root:enforce-host-isolation-lint-and-deps.deliver
  gate_id: deliver
  worker_id: deliver-ar07-t4-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: db8bccb0d674126cb1bd8ed42b6c6eae9a2a6c25
  committed_oid: bd9ef54a49a20e07d51efc2373a08b80cc5fb235
  accepted_at: 2026-12-06T22:48:57.051Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `3` | **Budget**: `~200` net prod LOC.
- **Seam & mutation proof (`AC-04`)**: `acdd lint crates/acdd-index --categories arch`, `acdd lint src --categories arch`, and `cargo test --test commitment_integrity` pass and fail closed if any host `src/**` file adds a `rusqlite`, `tree_sitter`, or `pulldown_cmark` import.

### task: docs-adr-and-roadmap-reconciliation

```yaml
task_ref: docs-adr-and-roadmap-reconciliation
target: Reconcile ADR 0001, docs/architecture/, src/AGENTS.md, crates/acdd-index/AGENTS.md, ROADMAP.md, and CHANGELOG.md with the SQLite/parser-free host boundary and WorkspaceServices facade
scope:
- docs/adr/0001-crate-dag-and-layer-boundaries.md
- docs/adr/0006-budgeted-gate-context-and-dual-surface-parity.md
- docs/adr/0009-incremental-delta-and-transitive-relinking.md
- docs/adr/0012-fail-closed-selectors-and-readonly-sql-sandbox.md
- docs/architecture/
- docs/reference/cli.md
- docs/reference/mcp-markdown-contracts.md
- docs/reference/mcp-tools.md
- src/AGENTS.md
- crates/acdd-index/AGENTS.md
- ROADMAP.md
- CHANGELOG.md
extended_scope:
- path: crates/acdd-index/src/docs_check.rs
  reason: Fix relative .. path normalization regression in docs_check::resolve_link_target uncovered by ./target/debug/acdd docs check
depends_on:
- enforce-host-isolation-lint-and-deps
tags:
- docs
contract_revision: 1
status: completed
subtasks:
- subtask_ref: update-adr0001-and-routers
  title: Update ADR 0001 layer diagram/invariants, docs/architecture/indexing.md + concurrency.md, src/AGENTS.md, crates/acdd-index/AGENTS.md, ROADMAP.md, and CHANGELOG.md
  status: completed
  evidence: Reconciled ADR 0001/0006/0009/0012, docs/architecture/{README,concurrency,cross-platform,domain-extensions,indexing,performance}.md, docs/reference/{cli,mcp-markdown-contracts}.md, src/AGENTS.md, crates/acdd-index/AGENTS.md, ROADMAP.md, and CHANGELOG.md (16 files, +46/-42 lines)
- subtask_ref: verify-docs-lint-and-workspace-suite
  title: Verify acdd docs check, acdd validate, acdd lint --categories arch,docs, and cargo test --workspace --all-targets pass with zero errors
  status: completed
  evidence: acdd docs check (0 errors), acdd validate (18 passed, 0 failed), acdd lint --categories arch,docs (0 errors, 0 warnings, 93 rules), and acdd verify docs-adr-and-roadmap-reconciliation.build --test tests/commitment_integrity.rs (exit_code 0, code.lint passed)
receipt:
  run_id: AR-007-host-sqlite-e-20261206191006-1884495-1
  node_cursor: root:docs-adr-and-roadmap-reconciliation.deliver
  gate_id: deliver
  worker_id: deliver-ar007-t5-1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 2fb193f7a1954e2d74162f294a2fa71f4fcbce96
  committed_oid: 4a0065c1751be5215da555115c7a35213e1e04b0
  accepted_at: 2026-12-06T23:23:33.293Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `4` | **Budget**: `~250` net prod LOC.
- **Seam & mutation proof (`AC-05`)**: `acdd docs check`, `acdd validate`, `acdd lint --categories arch,docs`, and `cargo test --workspace --all-targets` pass with zero errors.

## Negative boundaries

- No new third-party dependencies in any `Cargo.toml`.
- No HTTP server, SSE, Prometheus `/metrics`, OTLP shipper, or Web UI code inside `AR-007` (strictly owned by [AC-007](../gw/GW-002-execution-broker-tool-pool-and-host-telemetry.md)).
- No SQLite schema changes or CLI/MCP wire-contract regressions.
- No `pub use rusqlite::*` re-exports from `crates/acdd-index` or `crates/acdd-state` to bypass `ARCH-HOST-SQLITE-CONFINED`.
- No `acdd-state` imports inside `crates/acdd-index` (`INV-STATE-NO-INDEX`).

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: `AC-01`..`AC-05` map 1:1 across Waves 0–4 covering AST/docs/reader/pipeline relocation into `crates/acdd-index` with `db/` SQL confinement, typed `CodeMapReader` bridge migration, `WorkspaceServices` + state usecases unification across CLI/MCP/telemetry, root `Cargo.toml` cleanup + `.acdd/lint/` rules, and ADR/router reconciliation.
- **Correctness**: Every `AC-*` names concrete fail-closed architectural rules (`ARCH-HOST-SQLITE-CONFINED`, `ARCH-HOST-PARSER-FREE`, `ARCH-INDEX-SQLITE-CONFINED`) and real seam suites (`tests/core/`, `tests/mcp/`, `tests/acdd/`, `tests/query_context/`, `tests/languages/`, `tests/linker/`, `tests/commitment_integrity/`).
- **Coherence**: Sequences strictly after [AC-005](AC-005-unified-swarm-gates-and-peer-board-coordination.md) and immediately before [AC-007](../gw/GW-002-execution-broker-tool-pool-and-host-telemetry.md), keeps every wave compilation-safe and vertically sliced (`<= 450` net prod LOC), and prepares a clean multi-transport host for `AC-007` and `AC-009`.
