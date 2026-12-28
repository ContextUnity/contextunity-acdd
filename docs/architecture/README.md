---
title: "Architecture index"
doc_type: architecture
---

# Architecture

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
