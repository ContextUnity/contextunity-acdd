---
title: "ADR 0001: Crate DAG and Layer Boundaries"
doc_type: adr
status: accepted
date: 2026-11-17
---

# ADR 0001: Crate DAG and Layer Boundaries

## Status

Accepted for `v0.9.5`. Amended by [ADR 0016](0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) (`crates/acdd-lint`) and superseded for `v0.10` by [ADR 0018](0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) (five UNIX binaries across six symmetric workspace crates under a pure virtual root, absorbing `acdd-spec` into `acdd-core`, unifying `acdd-index` + `acdd-lint` into `acdd-code`, and consolidating `src/` + `acdd-state` into `crates/acdd`).

## Context

Coupling workflow state mechanics directly to AST parsing, SQLite code-map tables, CLI argument parsers, or MCP transport handlers creates cyclic build dependencies, bloats leaf crates with heavy C/async toolchains, and risks cross-layer leakage between pure state transitions and filesystem/SQLite side effects. The workspace requires an explicit, compiler-enforced unidirectional crate DAG and modular host boundaries.

## Decision

### 1. Five-Library-Crate Workspace DAG

The workspace is structured as **five library crates** plus **one root host binary/library crate** (`acdd` in `src/`, with `doc = false` on `[[bin]] name = "acdd"` and no cyclic `path = "."` self `dev-dependencies`):

```text
  src/cli (clap) ─────────┐
  src/mcp (17 static      ├──► src/state_bridge/ (WorkspaceServices, CodeDomainProvider, DocsDomainProvider)
       + plugin tools)    │        │                          │
  src/format/ (Markdown)  │        ▼                          ▼ (NDJSON CodeProviderClient)
  src/engine/ (guide,init)└──► crates/acdd-state          crates/acdd-code ([[bin]] acdd-code)
                                ├── machine/ (100% Pure)   ├── store/ (rusqlite confined: LatticeView)
                                ├── usecases/               ├── spectrum/ (analyze, lint, traversal, map)
                                ├── git_ops/, runner/       ├── reader/ (CodeMapReader, edit_pulse, eval)
                                └── store/sqlite/           └── ast/, docs/, linker/, languages/, lint_contract/, cli/
                                       │                      │
                                       └────┬────────┬────────┘
                                            ▼        ▼
                                      crates/acdd-core
                         (config, ids, errors, path_policy, schema, ports,
                          fs, git, lock, response, spec, subsystems, telemetry)
```

- **`crates/acdd-core`**: Strict leaf crate containing decoded identifier newtypes (`ids`), canonical `ErrorCode` / `AcddError` (`errors`), normalized `WorkspacePathPolicy` predicates (`path_policy`), self-contained `SchemaDef` (`schema`), `DomainProvider` SPI and closed typed `CodeProviderClient` wire DTOs (`ports`), workspace `Adapter` configuration (`config`), subsystem toggles (`subsystems`), response budgets (`response`), confined filesystem/lock/Git wrappers (`fs`, `lock`, `git`), pure-Rust walking and Markdown link parsing (`ignore`, `walkdir`, `pulldown-cmark`) plus confined CoW reflink primitives (`rustix`, `libc`), Linux cgroup memory calculation (`sys`), telemetry wire DTOs (`telemetry`), and canonical specification tooling (`spec/`: frontmatter, `SpecDocument`, drafting, discovery, static deps/validation, roadmap DAG, and narrowed runtime overlay role ports in [`overlay.rs`](../../crates/acdd-core/src/spec/overlay.rs)).
- **`crates/acdd-cas` / `crates/acdd-gw` / `crates/acdd-ui`**: Scaffolded sibling organ crates (ADR 0018/0019). `acdd-gw` and `acdd-ui` declare zero `rusqlite` or SQL dependencies, and `acdd-ui` uses pure-Rust Web Push without OpenSSL linkage.
- **`crates/acdd-code` (`[lib]` + `[[bin]] acdd-code`)**: Depends strictly on `acdd-core` (reading specifications exclusively via `crates/acdd-core/src/spec/frontmatter.rs`). Unifies AST extraction and structural AST search (`ast`), language profiles and declarative framework manifests (`languages`), cross-file linking (`linker`), documentation section/invariant extraction and link checking (`docs/{mod,links}.rs`), lint contracts (`lint_contract/` with `#![forbid(unsafe_code)]`, [ADR 0016](0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md)), compact graph/fact encoding (`models`, `semantic`), cold/delta indexing pipeline (`pipeline` exposing `CodeMapStore`), SQLite lattice and Merkle commitments (`store` confining all `rusqlite` usage), read-only analysis and unified linter (`spectrum`), layered reader and spectrometer (`reader` exposing `CodeMapReader`, `LockedCodeMapSession`, and `edit_pulse`), and standalone NDJSON provider CLI (`cli/`).
- **`crates/acdd-state`**: Depends on `acdd-core`. Owns `WorkflowDef` (`version: 2`), the pure state-transition core (`machine/`), application use cases (`usecases/`, supplying SQLite `StateRuntimeOverlay`, worktree resolution, and trace retention), budgeted `ClaimResp` assembly (`context`), Git snapshot/commit/integration operations (`git_ops/`), wave/runner execution (`runner/`), `StateBackend` persistence (`store/`), and `RunHarness` (`harness`).
- **`src/` (`acdd`)**: Slim host crate wiring `acdd-core` and `acdd-state` with zero `acdd-code`, `rusqlite`, `tree-sitter*`, `petgraph`, or `pulldown-cmark` dependencies (`INV-SLIM-ACDD-ZERO-TREESITTER`), delegating code-map and lint operations to sibling `acdd-code` over typed NDJSON `CodeProviderClient`. Owns `src/state_bridge/` (`WorkspaceServices` facade, `CodeDomainProvider`, `DocsDomainProvider`, `SpecDomainProvider`), `src/engine/` (`guide`, `init`), `src/format/` (pure Markdown/JSON presentation), `src/telemetry.rs`, `src/cli/`, and `src/mcp/`. Integration tests that require `test-support` declare `[[test]] required-features = ["test-support"]` (and `["test-support", "failpoints"]` for `acdd-state`'s `state_integration`), never cyclic `path = "."` self `dev-dependencies`.

### Core Leaf Isolation

> [!IMPORTANT]
> Invariant: `crates/acdd-core` (including `src/spec/`) is a strict leaf crate, `crates/acdd-state` remains isolated from `crates/acdd-code` and host `src/`, and host `src/` remains free of `acdd-code`, `rusqlite`, `tree-sitter`, and `pulldown-cmark`.
> - INV-CORE-LEAF: `crates/acdd-core` (including `src/spec/`) never depends on `acdd-code`, `acdd-state`, `rusqlite`, `tree-sitter`, `zstd`, `rayon`, `hashbrown`, `clap`, `rmcp`, or `tokio`. [`filter_subsystem_tools`](../../crates/acdd-core/src/subsystems.rs)
> - INV-SPEC-CRATE-BOUNDARY: `crates/acdd-core/src/spec/**` stays free of `acdd-code`, `acdd-state`, SQLite, regex, `walkdir`, `ignore`, `pulldown-cmark`, or async runtimes; `crates/acdd-code` enters `crates/acdd-core/src/spec/` exclusively through `crates/acdd-core/src/spec/frontmatter.rs`. [`SpecRuntimeOverlay`](../../crates/acdd-core/src/spec/overlay.rs)
> - INV-STATE-NO-INDEX: `crates/acdd-state` depends only on `acdd-core`, never on `acdd-code`, `src/`, `tree-sitter`, `clap`, `rmcp`, or `tokio`. [`execute_on_dyn`](../../crates/acdd-state/src/usecases/mod.rs)
> - INV-STATE-BRIDGE-BOUNDARY: `src/state_bridge/` is imported by `src/cli/` and `src/mcp/`, and never by `src/engine/` or any workspace library crate (`crates/*`); proxy re-export modules (`src/core/*`, `src/db/*`) are banned. [`build_domain_providers`](../../src/state_bridge/services.rs)
> - INV-HOST-SQLITE-CONFINED: Production code in `src/` never imports `rusqlite` or opens `SqliteStateReader` directly; code-map access goes through `CodeProviderClient` backed by [`CodeMapReader`](../../crates/acdd-code/src/reader/codemap/facade.rs) / `CodeMapStore` inside `acdd-code`, and state/trace access goes through `acdd-state::usecases`.
> - INV-HOST-PARSER-FREE: Production code in `src/` never depends on `tree-sitter` or `pulldown-cmark`; AST matching lives in `crates/acdd-code` and Markdown link verification lives in `crates/acdd-core`. [`PreparedAstMatcher`](../../crates/acdd-code/src/ast/search/mod.rs) [`collect_link_errors`](../../crates/acdd-core/src/markdown.rs)
> - INV-WORKSPACE-SERVICES-SINGLE-OWNER: [`WorkspaceServices`](../../src/state_bridge/services.rs) is the single host composition root for adapter loading, path confinement, `CodeProviderClient` lifecycle, `DomainProvider` assembly, and `acdd-state` dispatch across CLI and MCP.

```acdd-rule
id: INV-CORE-LEAF
invariant: INV-CORE-LEAF
severity: error
kind: forbid_dependency
from:
  zones: [core]
to:
  zones: [lint, index, state, host_format, host_engine, host_state_bridge, host_telemetry, host_cli, host_mcp]
  external_symbols: ["acdd_code", "acdd_lint", "acdd_index", "acdd_state", "rusqlite", "tree_sitter", "tokio", "rmcp", "clap", "rayon", "zstd", "hashbrown", "petgraph", "chrono"]
include_tests: true
```

```acdd-rule
id: INV-SPEC-CRATE-BOUNDARY
invariant: INV-SPEC-CRATE-BOUNDARY
severity: error
kind: forbid_dependency
from:
  paths: ["crates/acdd-core/src/spec/**"]
to:
  zones: [lint, index, state, host_format, host_engine, host_state_bridge, host_telemetry, host_cli, host_mcp]
  external_symbols: ["acdd_code", "acdd_index", "acdd_state", "rusqlite", "tree_sitter", "zstd", "rayon", "hashbrown", "petgraph", "pulldown_cmark", "walkdir", "ignore", "clap", "rmcp", "tokio", "libc", "regex"]
include_tests: true
```

```acdd-rule
id: INV-STATE-NO-INDEX
invariant: INV-STATE-NO-INDEX
severity: error
kind: allow_only_dependencies
from:
  zones: [state]
to:
  zones: [core]
forbid_external_symbols: ["acdd_code", "acdd_index", "acdd_lint", "tree_sitter", "tokio", "rmcp", "clap", "rayon", "zstd", "hashbrown", "petgraph"]
```

```acdd-rule
id: INV-STATE-BRIDGE-BOUNDARY
invariant: INV-STATE-BRIDGE-BOUNDARY
severity: error
kind: forbid_dependency
from:
  zones: [core, lint, index, state, host_engine, host_format]
to:
  zones: [host_state_bridge]
```

- Inside `crates/acdd-state`, `machine/` is a 100% pure functional core (`INV-STATE-PURE-MACHINE`), and direct `rusqlite` imports are confined to `crates/acdd-state/src/store/sqlite/` (`INV-STATE-SQLITE-CONFINED`); see [ADR 0003](0003-unified-profile-graph-and-state-machine.md).
- These dependency fences are also verified by [`state_boundaries.rs`](../../tests/commitment_integrity/state_boundaries.rs).

### 2. Subsystem Disablement (`preset:` & `modules:`)

[`SubsystemRegistry`](../../crates/acdd-core/src/subsystems.rs) governs runtime availability for `code`, `docs`, `spec`, `state`, `blackboard`, `memory`, and `domains.<id>` under top-level `preset:` (`full`, `index`, `spec`, `state`, `minimal`) or boolean overrides in `acdd.yaml`:

- Disabling `state` (`modules.state: false`, or `preset: index` / `preset: spec`) physically disables `blackboard`, prevents `.acdd/state.sqlite` creation or directory initialization, and removes state tools from MCP `list_tools`.
- `preset: spec` enables `spec` and `docs` (CLI `acdd validate`/`roadmap`/`draft` + MCP `get_doc`, `acdd_search`, `acdd_read`, `acdd_guide`) with zero `.acdd/state.sqlite` creation and zero new MCP tools.
- Disabling `code` or `docs` removes the corresponding MCP tools and fails closed on disabled tool/read-mode requests with `FEATURE_DISABLED`.
- Core tools `acdd_read` and `acdd_guide` remain available even under `preset: minimal`.

### 3. Balanced Modularity

Split modules strictly when responsibilities diverge (for example protocol ingress vs. business logic vs. persistence), never by arbitrary line-count caps. Cohesive multi-pass algorithms keep their linear structure in place; proven duplicate logic is extracted into a single canonical owner in `acdd-core` (`fs`, `git`, `lock`, `config`, `sys`).

### 4. Typed Graph Tags and Canonical Errors

- `acdd-core::errors::AcddError` is the sole canonical structured diagnostic type across all workspace crates (`StateError` is removed); `ErrorCode`, its wire names, and CLI exit-code mapping remain stable, with `ACDD_WORKFLOW_SCHEMA_INVALID` separated from `ACDD_SPEC_SCHEMA_INVALID`.
- `acdd-code::models::tags` owns the closed `Copy` enums for node kinds, language IDs, edge kinds, edge confidence, coverage status, and reference kinds. Each enum uses a one-byte representation and exposes its stable wire names through the existing parse and formatting helpers.
- Public edge tags remain strings at the compatibility boundary. Conversion into compact typed graph storage is fallible and rejects unknown tags instead of inventing enum values.

## Consequences

- External `DomainProvider` shim-crates compile against `acdd-core` alone without pulling `rusqlite`, `tree-sitter`, `rmcp`, or `clap`.
- Pure state-machine transitions run deterministically in-memory without filesystem, Git, or SQLite side effects.
- `tests/commitment_integrity/state_boundaries.rs` fails the build immediately if any forbidden cross-crate or pure-core dependency is introduced.
