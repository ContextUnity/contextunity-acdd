---
title: "Architecture index"
doc_type: architecture
---

# Architecture

## Trust Hierarchy & Crate Metaphors

System boundaries follow a three-level trust hierarchy ([ADR 0023](../adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)):

1. **Level 1 — Core & Law (Control Plane)**: `acdd-core`, `acdd-state`, and `acdd`. Owns immutable contracts, the pure state machine, policy decisions, and proof verification. Never executes untrusted field work directly.
2. **Level 2 — Institutions (Trusted Binaries & Plane 1 Domains)**: `acdd-code`, `acdd-cas`, `acdd-gw`, `acdd-ui`, and built-in domain extensions. Narrow-mandate standalone organs communicating with Level 1 over typed contracts.
3. **Level 3 — External Contractors (Untrusted Plane)**: AI agents, Plane 2 external plugins, and third-party CLIs. Execute inside the sandbox under explicit contracts; outputs are accepted only by verified evidence.

Inside each crate, one cohesive domain metaphor anchors internal module ownership while external ports and CLI surfaces use plain engineering names (`SandboxProvider`, `ExtensionRegistry`, `GuardVerdict`, `StateStore`):

| Crate | Level | Internal Metaphor | Core Role & Boundary |
|---|---|---|---|
| `acdd-core` | 1 | **Constitution & Border** | Supreme immutable contracts/policies (`core_pure`: `contracts/`, `config/`, `spec/`) vs confined OS/FS/Git boundary (`core_host`: `fs/`, `git/`, `platform/`). |
| `acdd-state` | 1 | **Gate Optics & Impulse** | Pure transition machine (`Impulse`, `Lens`, `Membrane`, `Resonator`, `Prism`) over `StateStore`. |
| `acdd` | 1 | **Control Tower** | Thin CLI/MCP host, workflow router, and `ExtensionRegistry` (zero `tree-sitter` or raw index coupling). |
| `acdd-code` | 2 | **Optical Crystallography** | Acyclic code pipeline (`models -> ast -> linker -> pipeline -> store/Lattice -> spectrum -> reader`). |
| `acdd-cas` | 2 | **Vault** | Content-addressed evidence/log store (`Vault`, `Sealer`, `Pin`, `GateReceipt`) with pre-hash secret scrubbing. |
| `acdd-gw` | 2 | **Customs & Sandbox** | Fail-closed OS sandbox (`SandboxProvider`), process isolation, guard diff checks, and ingress gateway. |
| `acdd-ui` | 2 | **Observatory / Console** | Read-only TUI/web observation and operator controls without owning workflow state. |

## Architecture Guides

The architecture documentation describes verified system structure, contracts, and recommended performance values:

- [Specification, design, and verification lifecycle](specification-and-design-lifecycle.md): Specify/Clarify (`AC-*`), SAD/ADR + C1–C2 boundaries vs. live indexed C3–C4 graph, and S/M/L cadence across `WorkflowDef` and `Run` lifecycles.
- [Indexing and resolution](indexing.md): Scanner, AST fact extraction, symbol linking, and storage boundaries.
- [SQLite concurrency and isolation](concurrency.md): Reader isolation, generation locking, RAII guards, and WAL mode pragmas.
- [Cross-platform and macOS boundaries](cross-platform.md): Canonical root and URI boundaries, volume-dependent case and Unicode spelling, SQLite WAL/`Identity` lifecycle, BSD socket portability, and fail-loud diagnostics.
- [Engine modularity and traits](modularity.md): `LanguageProfile`, `TemplateMasker`, and `LanguageLinker` extensibility contracts.
- [Three-class extension architecture & config contract](domain-extensions.md): Class 1 Core, Class 2 built-in domains/adapters, Class 3 binary-gated extensions via `ExtensionManifest` (`describe-manifest`), the complete `acdd.yaml` config contract, seven gate extension windows, and `handoff.allowed_scope` ([ADR 0023](../adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)).
- [Test harness and seam architecture](test-harness.md): Declarative `<Domain>Harness` contracts, `RunHarness` in-memory lifecycle stepping, session isolation, and test-suite decomposition.
- [Performance guidance and compaction](performance.md): Recommended latency values, FTS5 BM25 hybrid search, inventory debouncing, and Zstd storage compaction.
- [Response presentation](../reference/mcp-markdown-contracts.md): Pure formatting and operation-aware compaction in `src/format/` (delegating `ClaimResp` prompt rendering to `acdd_state::context::render_claim_prompt_markdown`); CLI and MCP adapters own resolved coordinates, transport framing, and existing response budgets under [ADR 0006](../adr/0006-budgeted-gate-context-and-dual-surface-parity.md).

Related architectural decisions are recorded in [Architectural Decisions](../adr/README.md).
