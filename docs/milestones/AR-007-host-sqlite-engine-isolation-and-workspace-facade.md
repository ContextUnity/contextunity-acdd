---
id: AR-007-host-sqlite-engine-isolation-and-workspace-facade
title: "Confine host SQLite/Tree-sitter access inside acdd-index and unify CLI/MCP/HTTP runtime wiring behind WorkspaceServices"
doc_type: contract
status: planned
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
---

# AR-007: Confine host SQLite/Tree-sitter access inside `acdd-index` and unify CLI/MCP/HTTP runtime wiring behind `WorkspaceServices`

## Goal & Non-goals

**Goal.** Eliminate host-layer leakage of `rusqlite`, `tree-sitter`, and `pulldown-cmark` across `src/` (~20 files spanning `src/engine/`, `src/state_bridge/`, `src/cli/`, and `src/mcp/`), move low-level indexing pipeline and AST search internals into `crates/acdd-index`, and consolidate duplicated CLI/MCP workspace wiring behind one canonical `WorkspaceServices` facade in `src/state_bridge/`. Executed strictly after [AC-005](archive/AC-005-unified-swarm-gates-and-peer-board-coordination.md) and immediately before [AC-007](AC-007-unified-observability-board-otlp-and-metrics.md) so `acdd mcp` and read-only `acdd serve` mount on a clean, SQLite-free host transport layer with zero duplicated runtime wiring.

**Non-goals.**
- Introducing HTTP serving, Web UI, SSE, Prometheus `/metrics`, or OTLP trace export (all owned by [AC-007](AC-007-unified-observability-board-otlp-and-metrics.md)).
- Multi-project `WorkspaceRegistry` or authenticated ingress (deferred to [AC-009](AC-009-authenticated-ingress-interactive-webui-and-http-mcp.md)).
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
target: "Confine remaining rusqlite SQL in crates/acdd-index/src/db/, relocate src/engine/{ast,docs_check,reader,pipeline} into crates/acdd-index/src/{ast/,reader/,pipeline/} and crates/acdd-index/src/docs_check.rs, update .acdd/lint/ path rules, and rewire src/ + tests/ imports off crate::engine"
contract_revision: 1
depends_on: []
tags:
  - default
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
status: planned
subtasks:
  - subtask_ref: isolate-db-and-relocate-engine-modules
    title: "Wire existing workspace deps (regex, schemars) in crates/acdd-index/Cargo.toml, push remaining rusqlite SQL from engine/{ast,reader,pipeline} into crates/acdd-index/src/db/, convert std::fs::read_to_string (including pipeline/cold.rs) to read_confined_utf8, replace raw details[...] in pipeline/invalidation.rs with typed NodeDetailKey accessors, and relocate ast, docs_check.rs, reader/, and pipeline/ into crates/acdd-index/src/ (keeping existing docs.rs intact)"
  - subtask_ref: rewire-host-and-test-imports-and-lint-paths
    title: "Update crate::engine::{ast,docs_check,reader,pipeline} imports across src/{cli,mcp,state_bridge}/ and tests/** (including tests/mcp.rs and tests/commitment_integrity/{disk_index,parallel_sealing,cold_sealing}.rs), update .acdd/lint/{rules,zones}.yaml paths, and slim src/engine/ to guide.rs + init.rs"
```

- **Wave**: `0` | **Budget**: `~350` net prod LOC (file moves + `db/` SQL extraction + import updates).
- **Seam & mutation proof (`AC-01`)**: `tests/core/`, `tests/query_context/`, `tests/languages/`, `tests/linker/`, and `tests/mcp/` pass with zero regressions and `acdd lint crates/acdd-index --categories arch` + `acdd lint src --categories arch` pass (`ARCH-INDEX-SQLITE-CONFINED`, `ARCH-L2-NO-RAW-NODE-DETAILS-INDEX`, `ARCH-PIPELINE-BOUNDARY-ENTRY`, `ARCH-WALKDIR-SINGLE-OWNER`).

### task: codemap-reader-facade-and-bridge-migration

```yaml
task_ref: codemap-reader-facade-and-bridge-migration
target: "Introduce typed CodeMapReader / CodeMapStore and IndexError interrupt helpers in crates/acdd-index/src/db/ and migrate all src/state_bridge/ consumers onto CodeMapReader in the same vertical slice"
contract_revision: 1
depends_on:
  - relocate-ast-docs-pipeline-into-acdd-index
tags:
  - default
scope:
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/reader/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/lib.rs
  - src/state_bridge/
  - tests/query_context/
  - tests/mcp/
status: planned
subtasks:
  - subtask_ref: typed-codemap-reader-and-error-surface
    title: "Add typed CodeMapReader, LockedCodeMapSession, and IndexError SQLite interrupt/limit classifiers strictly inside crates/acdd-index/src/db/ (zero upward imports to reader/ or pipeline/), and host reader/store entrypoints on reader/ and pipeline/ above db/"
  - subtask_ref: migrate-state-bridge-to-codemap-reader
    title: "Migrate internal SQL queries in src/state_bridge/{common,overview}.rs, code_domain/*, and docs_domain/{invariants,ranking}.rs onto typed CodeMapReader calls while preserving CLI/MCP-facing &Connection signatures until Task 3"
```

- **Wave**: `1` | **Budget**: `~450` net prod LOC.
- **Seam & mutation proof (`AC-02`)**: `tests/query_context/` and `tests/mcp/` prove internal bridge code-map, doc, and seam queries run through `CodeMapReader` with zero raw SQL in `src/state_bridge/` internal query modules and `acdd lint crates/acdd-index --categories arch` + `acdd lint src --categories arch` pass.

### task: workspace-services-and-cli-mcp-unification

```yaml
task_ref: workspace-services-and-cli-mcp-unification
target: "Add read-only state query and trace-retention usecases in crates/acdd-state/src/usecases/, implement canonical WorkspaceServices in src/state_bridge/services.rs, and migrate src/cli/, src/mcp/, src/telemetry.rs, acdd_read_tool*, overview/dispatch_analyze, and EditPulseRequest onto WorkspaceServices + CodeMapReader with zero rusqlite or SqliteStateReader in src/"
contract_revision: 1
depends_on:
  - codemap-reader-facade-and-bridge-migration
tags:
  - default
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
status: planned
subtasks:
  - subtask_ref: workspace-services-and-state-usecase-migration
    title: "Add read-only state query and trace-retention usecases in crates/acdd-state/src/usecases/ (eliminating SqliteStateReader::new in src/state_bridge/mod.rs, src/state_bridge/docs_domain/mod.rs, and src/telemetry.rs) and implement WorkspaceServices in src/state_bridge/services.rs"
  - subtask_ref: unify-cli-mcp-and-telemetry-contexts
    title: "Migrate acdd_read_tool*, state_bridge::{overview,dispatch_analyze,open_strict_readonly_code_snapshot}, EditPulseRequest, CliStateCtx, dispatch_code, dispatch_state, validate, MCP CachedConnection/admission/response/tools, and telemetry onto WorkspaceServices and CodeMapReader (IndexError) with zero rusqlite in src/"
```

- **Wave**: `2` | **Budget**: `~450` net prod LOC.
- **Seam & mutation proof (`AC-03`)**: `tests/mcp/` (including `mode_aware_read.rs` and freshness/admission suites), `tests/acdd/`, and `tests/core/` prove CLI, MCP, and telemetry dispatch through canonical owners with zero raw `rusqlite` or `SqliteStateReader` in `src/` (`acdd lint crates/acdd-index --categories arch` + `acdd lint src --categories arch`).

### task: enforce-host-isolation-lint-and-deps

```yaml
task_ref: enforce-host-isolation-lint-and-deps
target: "Drop direct rusqlite, tree-sitter, and pulldown-cmark from root Cargo.toml [dependencies] (keeping test-only rusqlite/tree-sitter in [dev-dependencies] if needed), add ARCH-HOST-SQLITE-CONFINED and ARCH-HOST-PARSER-FREE to .acdd/lint/rules.yaml, and add commitment_integrity host boundary fences"
contract_revision: 1
depends_on:
  - workspace-services-and-cli-mcp-unification
tags:
  - default
scope:
  - Cargo.toml
  - crates/acdd-index/Cargo.toml
  - .acdd/lint/
  - tests/commitment_integrity/state_boundaries.rs
  - tests/commitment_integrity/spec_boundaries.rs
status: planned
subtasks:
  - subtask_ref: drop-root-sqlite-and-parser-deps
    title: "Remove rusqlite, tree-sitter, and pulldown-cmark from root Cargo.toml [dependencies] (retaining test-only dev-dependencies where tests require them) and verify cargo check --workspace --all-targets"
  - subtask_ref: add-arch-rules-and-boundary-tests
    title: "Add ARCH-HOST-SQLITE-CONFINED and ARCH-HOST-PARSER-FREE rules in .acdd/lint/rules.yaml and add compiler/lint boundary assertions in tests/commitment_integrity/"
```

- **Wave**: `3` | **Budget**: `~200` net prod LOC.
- **Seam & mutation proof (`AC-04`)**: `acdd lint crates/acdd-index --categories arch`, `acdd lint src --categories arch`, and `cargo test --test commitment_integrity` pass and fail closed if any host `src/**` file adds a `rusqlite`, `tree_sitter`, or `pulldown_cmark` import.

### task: docs-adr-and-roadmap-reconciliation

```yaml
task_ref: docs-adr-and-roadmap-reconciliation
target: "Reconcile ADR 0001, docs/architecture/, src/AGENTS.md, crates/acdd-index/AGENTS.md, ROADMAP.md, and CHANGELOG.md with the SQLite/parser-free host boundary and WorkspaceServices facade"
contract_revision: 1
depends_on:
  - enforce-host-isolation-lint-and-deps
tags:
  - docs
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
status: planned
subtasks:
  - subtask_ref: update-adr0001-and-routers
    title: "Update ADR 0001 layer diagram/invariants, docs/architecture/indexing.md + concurrency.md, src/AGENTS.md, crates/acdd-index/AGENTS.md, ROADMAP.md, and CHANGELOG.md"
  - subtask_ref: verify-docs-lint-and-workspace-suite
    title: "Verify acdd docs check, acdd validate, acdd lint --categories arch,docs, and cargo test --workspace --all-targets pass with zero errors"
```

- **Wave**: `4` | **Budget**: `~250` net prod LOC.
- **Seam & mutation proof (`AC-05`)**: `acdd docs check`, `acdd validate`, `acdd lint --categories arch,docs`, and `cargo test --workspace --all-targets` pass with zero errors.

## Negative boundaries

- No new third-party dependencies in any `Cargo.toml`.
- No HTTP server, SSE, Prometheus `/metrics`, OTLP shipper, or Web UI code inside `AR-007` (strictly owned by [AC-007](AC-007-unified-observability-board-otlp-and-metrics.md)).
- No SQLite schema changes or CLI/MCP wire-contract regressions.
- No `pub use rusqlite::*` re-exports from `crates/acdd-index` or `crates/acdd-state` to bypass `ARCH-HOST-SQLITE-CONFINED`.
- No `acdd-state` imports inside `crates/acdd-index` (`INV-STATE-NO-INDEX`).

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: `AC-01`..`AC-05` map 1:1 across Waves 0–4 covering AST/docs/reader/pipeline relocation into `crates/acdd-index` with `db/` SQL confinement, typed `CodeMapReader` bridge migration, `WorkspaceServices` + state usecases unification across CLI/MCP/telemetry, root `Cargo.toml` cleanup + `.acdd/lint/` rules, and ADR/router reconciliation.
- **Correctness**: Every `AC-*` names concrete fail-closed architectural rules (`ARCH-HOST-SQLITE-CONFINED`, `ARCH-HOST-PARSER-FREE`, `ARCH-INDEX-SQLITE-CONFINED`) and real seam suites (`tests/core/`, `tests/mcp/`, `tests/acdd/`, `tests/query_context/`, `tests/languages/`, `tests/linker/`, `tests/commitment_integrity/`).
- **Coherence**: Sequences strictly after [AC-005](archive/AC-005-unified-swarm-gates-and-peer-board-coordination.md) and immediately before [AC-007](AC-007-unified-observability-board-otlp-and-metrics.md), keeps every wave compilation-safe and vertically sliced (`<= 450` net prod LOC), and prepares a clean multi-transport host for `AC-007` and `AC-009`.
