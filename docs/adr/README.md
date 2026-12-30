---
title: "Architectural Decisions"
doc_type: guide
---

# Architectural Decisions

Accepted decisions live here as owner-approved ADR files with stable IDs, governing invariants, and links to affected architecture and code contracts. Consolidated architectural decisions are organized into three groups:

## Group I: System Architecture, Layering, Security & State Engine

1. [ADR 0001: Crate DAG and Layer Boundaries](0001-crate-dag-and-layer-boundaries.md)
2. [ADR 0002: Workspace Confinement and Path Policy](0002-workspace-confinement-and-path-policy.md)
3. [ADR 0003: Unified Profile Graph and State Machine](0003-unified-profile-graph-and-state-machine.md)
4. [ADR 0004: DomainProvider SPI and Plugin Tools](0004-domain-provider-spi-and-plugin-tools.md)
5. [ADR 0005: Content-Addressed Git Candidate Verification, Commits, and Integration](0005-content-addressed-git-snapshots-and-integration.md)
6. [ADR 0006: Budgeted Gate Context and Dual-Surface Parity](0006-budgeted-gate-context-and-dual-surface-parity.md)
13. [ADR 0013: Workspace Topology, Transport Security, OS Keyring, and Confused-Deputy Protection](0013-workspace-topology-transport-security-and-anti-impersonation.md)
14. [ADR 0014: Universal Specs in acdd.yaml, Named Items, and Workflows (.acdd/workflows/)](0014-declarative-spec-schemas-and-items.md)
15. [ADR 0015: Retrospective Memory Pipeline and Diff-Aware Gate Context](0015-retrospective-memory-and-diff-aware-context.md)
16. [ADR 0016: Lint Contract Crate and Five-Crate DAG](0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md)
17. [ADR 0017: Call-Site Facts from Profile-Declared Syntax](0017-call-site-facts-from-profile-declared-syntax.md)
18. [ADR 0018: Five-Binary, Six-Crate Workspace Architecture, Priority acdd-code Extraction, and Native Harness Plugin](0018-five-binary-six-crate-workspace-and-native-harness-plugin.md)
20. [ADR 0020: Single-Writer Local Swarm Authority and Pluggable Three-Tier Memory Bus](0020-local-swarm-authority-and-three-tier-memory-bus.md)
21. [ADR 0021: Operator UI Separation, Dual-Plane Telemetry, and Organ-Scoped docs/specs/ Layout](0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md)
23. [ADR 0023: Two-Plane Domain Extensions, First-Class Audit Subsystem, and Reconcile Governance Loop](0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)
24. [ADR 0024: Domain-Agnostic Territory Graph Slicing and Active Lvl2 Supervisor Engine](0024-domain-agnostic-territory-graph-slicing-and-active-supervisor-engine.md)

## Group II: Indexing, CAS Storage, Overlays & Concurrency

7. [ADR 0007: SQLite Code-Map Concurrency and Staged Publication](0007-sqlite-code-map-concurrency-and-staged-publication.md)
8. [ADR 0008: Merkle Commitments and Compressed Fact Storage](0008-merkle-commitments-and-compressed-fact-storage.md)
9. [ADR 0009: Incremental Delta and Transitive Relinking](0009-incremental-delta-and-transitive-relinking.md)
19. [ADR 0019: Chunked Stream CAS, Pre-Hash Secret Scrubbing, CoW Overlays, and GC Leases](0019-chunked-stream-cas-cow-overlays-and-gc-leases.md)
22. [ADR 0022: Two-Plane Fact Storage (ValenceShell / CoreBody), Scoped Symbol-Diff Delta, Unified Bond Linker, and Closed-World Lint Preconditions](0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)

## Group III: Language Semantics, Resolution & Safety

10. [ADR 0010: Static Value Flow and Receiver Resolution](0010-static-value-flow-and-receiver-resolution.md)
11. [ADR 0011: Language Linkers and Framework Manifests](0011-language-linkers-and-framework-manifests.md)
12. [ADR 0012: Fail-Closed Selectors and Read-Only SQL Sandbox](0012-fail-closed-selectors-and-readonly-sql-sandbox.md)

Decision amendments require explicit architectural admission. See [Architecture](../architecture/README.md) for living component topology and extension guides.
