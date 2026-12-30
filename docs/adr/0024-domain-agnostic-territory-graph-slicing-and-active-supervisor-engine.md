---
title: "ADR 0024: Domain-Agnostic Territory Graph Slicing and Active Lvl2 Supervisor Engine"
doc_type: adr
status: accepted
date: 2026-12-30
---

# ADR 0024: Domain-Agnostic Territory Graph Slicing and Active Lvl2 Supervisor Engine

## Status

Accepted (`v0.10` non-disruptive seams + `v0.11` Lvl2 orchestration engines; extends [ADR 0003](0003-unified-profile-graph-and-state-machine.md), [ADR 0013](0013-workspace-topology-transport-security-and-anti-impersonation.md), [ADR 0014](0014-declarative-spec-schemas-and-items.md), [ADR 0019](0019-chunked-stream-cas-cow-overlays-and-gc-leases.md), [ADR 0020](0020-local-swarm-authority-and-three-tier-memory-bus.md), [ADR 0022](0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md), and [ADR 0023](0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)).

## Context

`ADR 0023` establishes the three-class architecture (`Class 1 Core`, `Class 2` built-in adapters/domains, `Class 3` external capabilities), seven typed `GateDef` extension windows, and `STATE-003` introduces a zero-daemon reactive core (`timers`, deduplicated `inbox`, `outbox`, `lease_expires_at`, `acdd tick`, `pause-and-spawn`).

Three orchestration limitations remain when scaling autonomous agents across arbitrary domains (code, documentation, infrastructure, operational processes):

1. **Feature-vertical static specs restrict parallelism and hide contract boundaries**: Static `scope:` globs and hand-authored `depends_on:` edges cannot distinguish internal edits from public-contract changes or derive disjoint parallel work directly from a domain's live dependency graph.
2. **Step-micromanaged gate loops cannot intervene during live execution**: Synchronous gate transitions (`build -> review -> quick_fix`) inspect work only after a worker submits, while a worker drifting in context, violating tool policies, or exploding scope burns tokens unchecked.
3. **Unbounded chat sessions poison context and inflate token cost**: Long-lived interactive agent threads accumulate failed hypotheses, stale logs, and bloated harness preambles, causing anchoring on flawed approaches instead of clean-room restarts with curated context.

## Decision

### 1. Placement in the Three-Class Architecture (`INV-LVL2-DOMAIN-AGNOSTIC-ENGINES`)

Territory graph slicing and active supervision are **domain-agnostic Class 2 subsystems**, not new workflow gates and not code-specific features. Following [ADR 0023](0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md), the Lvl2 meta-orchestration plane uses **`Djinn`** as its internal architectural metaphor (fulfilling `wishlist` desires within the laws of `Constitution` and the exit walls of `Control Tower`), while all external ports, CLI commands, and YAML keys remain plain engineering names (`wishlist`, `slice`, `supervisor`). Class 1 (`acdd-core`, `Prism`, `Impulse`, `Membrane`, `Resonator`, `Lens`) remains free of application-domain rules:

| Subsystem | ADR 0023 Class | Responsibility |
|---|---|---|
| **`wishlist`** | **Class 2B** *(Pure Knowledge & Policy)* | Domain-agnostic backlog of desired outcomes (`WishlistItem`), mounted via `ExtensionManifest` / `DomainProvider` with zero `StateTx` access (same plane as `spec`, `audit`, `memory`). |
| **`slice`** *(Territory Graph & Lease Engine)* | **Class 2A** *(Execution & Coordination)* | Lvl2 graph-decomposition and TTL lease engine binding to `StateTx`, `lease_expires_at`, `GitWorktree`, and `active-claim.json`. Projects `WishlistItem` entries onto disjoint domain subgraphs and enforces exit quality through existing `GateDef` mechanics (`exit_wall`). |
| **`supervisor`** *(Active Meta-Orchestrator)* | **Class 2A** *(Execution & Coordination)* | Domain-agnostic reactive meta-orchestrator participating as a peer in a federated swarm over `acdd-gw` + `acdd-cas`. Consumes typed signals from any Class 1/2/3 or external source and controls live workers through declarative policies, dynamic capability grants, and pluggable hooks (`Class 2D`). |
| **Domain Graph Providers** *(e.g. `code`, `docs`, `acdd-domain-*`)* | **Class 2B / Class 3** | Publish domain resource graphs, impact queries, and change-surface verifiers through a uniform `TerritoryGraphCapability` port in `ExtensionManifest`. |

### 2. Universal Territory Graph Slicing & Node Intents (`INV-TERRITORY-GRAPH-INTENT`)

Any domain models its editable artifact space as a dependency graph exposed via `TerritoryGraphCapability`:

- **Nodes & Edges**: Domain-defined `ResourceNode` identifiers (for example: modules/symbols in `code`, documents/sections/anchors in `docs`, services/resources in infrastructure) connected by directed dependency edges (`depends_on` / `impact`).
- **Two-Surface Change Model**: Every node delta classifies into one of three universal surface impacts:
  - `Internal` — implementation or body change with unchanged external contract (in `code`: `CoreBodyOnly`; in `docs`: prose without anchor/invariant change). Downstream dependents remain unlocked for parallel slices.
  - `ContractDelta` — external interface, DTO, signature, or anchor change (in `code`: `ValenceShellChanged`). Impacted dependents become `BlockedByContract(node -> lease_id)` until the contract slice closes.
  - `Remove` — node deletion or deprecation. Blocks new dependents and surfaces remaining callers for migration.
- **Disjoint Slicing & Lease Semantics**:
  - A `GraphSlice` binds one or more `WishlistItem` references targeting the same territory, declares `exclusive` territories, optional `additive_seams` (append-only registration points that do not serialize sibling slices), `node_intents`, and a `lease_ttl`.
  - Taking a lease updates `active-claim.json` and recomputes graph availability (`Occupied`, `BlockedByContract`, `Available`) so all non-overlapping subgraphs unlock automatically for concurrent workers.
- **Flexible Interior, Hard Exit Wall**:
  - Inside an active slice, the worker freely coordinates its own internal loop (subagents, tests, self-checks) without state-machine micromanagement.
  - Closing the slice and releasing its lease requires passing a standard `GateDef` **`exit_wall`** composed through ADR 0023 windows (`checks:` including `<domain>.verify_intent` against declared `node_intents`, domain lints/tests, independent verification; `call:` releasing leases, closing satisfied wishlist items, and sealing `GateReceipt v1`).

### 3. Federated Supervisor Swarm, Hooks as Control Channel, and `System 0 / 1 / 2` (`INV-SUPERVISOR-ZERO-DAEMON-WAKEUP`)

The `supervisor` subsystem is a domain-agnostic meta-orchestrator, **never a workflow gate**:

- **Federated Swarm over `acdd-gw` + `acdd-cas`**: Supervisors are peer participants working across distinct tasks, slices, or hosts rather than a single monolithic workspace controller. Inter-supervisor coordination runs over a typed bus on `acdd-gw` (L4 `Noise_IK` + `mem://*`, [ADR 0020](0020-local-swarm-authority-and-three-tier-memory-bus.md)), passing heavy artifacts, receipts, and context capsules strictly by `cas://blake3:...` digest ([ADR 0019](0019-chunked-stream-cas-cow-overlays-and-gc-leases.md)).
- **Hooks as Sensory/Motor Channel & Dynamic Capabilities**: `PreToolUse`/`PostToolUse` hooks (`STATE-002`) and `Membrane` (`STATE-004`) act as the supervisor's unified ingress and control channel rather than a static standalone wall. Within declarative YAML policy bounds, a supervisor can dynamically narrow, block, or temporarily grant worker tool/resource capabilities in real time (reflected immediately in `active-claim.json` and ACP sessions).
- **Three-Tier Reaction Loop (`System 0 -> optional System 1 -> System 2`)**:
  1. **System 0 — Deterministic Reflexes (Rust, 0 tokens, `< 2 ms`)**: Enforces active leases and dynamic capability grants on every tool call, aggregates counters (`STATE-003` `inbox` with `dedup_key` + `coalesce_window`), executes declarative event-to-journal rules, and wakes higher tiers only on threshold breach or unhandled signal.
  2. **System 1 — Optional Fast Classifier ("Fast `if`", read-only)**: An optional lightweight/local model whose sole role is **read-only classification/routing** over incoming signals or event excerpts (returning a typed verdict such as `ignore | record | wake_supervisor(reason)`). It performs zero mutations, zero worker steering, and zero context rewriting.
  3. **System 2 — Strong Supervisor (event-driven wakeup only)**: Wakes via `acdd tick` / `StateNotifier` strictly on unhandled escalated signals, receives a compact `SignalBrief` plus prior intervention history, may invoke **read-only** inspection tools to verify facts before acting, and emits typed Class 2A control actions within declarative YAML permissions:
     - `steer` — deliver a corrective directive (direct ACP push or 1-RTT `PreToolUse`/`PostToolUse` hook piggyback);
     - `capability_change` — dynamically block, narrow, or grant worker tool/scope access;
     - `kill_and_respawn` — terminate a poisoned/stalled worker and spawn a fresh clean-room worker from a curated `Context Capsule`;
     - `escalate_model` — switch execution model tier in a clean context without discarding the workspace;
     - `abort_and_split` / `notify_peer` — halt work, release leases, return the slice for re-slicing, or coordinate with peer supervisors / human operators.

### 4. Clean-Room Ephemeral Workers, `Context Capsule`, and `mem://*` Semantic Journal (`INV-CLEAN-ROOM-EPHEMERAL-CONTEXT`)

Long-lived unbounded chat history is replaced by granular, ephemeral worker execution:

- **Zero-History Clean-Room Spawn**: Managed workers (`STATE-004` ACP / `AgentExecutor`) start with zero residual chat history and without bloated harness preambles. Each worker receives a bounded **`Context Capsule`** (`cas://blake3:...`) assembled by `Lens` + `acdd-cas`, containing only: (1) the active slice/gate contract, (2) scope-matched instructions, and (3) a curated slice of the semantic journal (verified facts, current artifact checkpoint, and failed hypotheses to avoid repeating).
- **Declarative Kill & Respawn Policy**: Triggers for resetting context and rotating workers (anchoring/spin loops, phase boundaries, attention/token cliffs, model switches) are declared in YAML rather than hardcoded.
- **Two-Layer Journal Extending `mem://*`**:
  - **Cold Audit Layer (`acdd-cas`)**: Full raw transcripts, tool outputs, and diffs sealed as immutable `GateReceipt v1` / chunked CAS streams; never loaded wholesale into worker prompts.
  - **Semantic Journal (extension of `mem://*` / `memory` domain)**: Structured, domain-agnostic episode entries (`VerifiedFact`, `Decision`, `FailedHypothesis`, `ArtifactCheckpoint`, `Intervention`) stored on the existing `mem://*` plane ([ADR 0020](0020-local-swarm-authority-and-three-tier-memory-bus.md)) with zero parallel journal database. **Zero hardcoded event-to-journal mapping**: what gets recorded for each universal event is governed by an optional declarative rulebook in configuration and/or explicit writes by the `System 2` supervisor.

### 5. Universal Declarative Trigger, Access & Control Manifest (`INV-SUPERVISOR-MANIFEST-UNIVERSAL`)

All supervisor boundaries — autonomy limits (auto vs approval-gated actions), signal subscriptions, `System 0/1/2` routing rules, hook attachment points, dynamic capability bounds, event-to-`mem://*` recording rules, and `kill_and_respawn` policies — are **100% declarative in YAML** following `INV-EXTENSION-CONFIG-INVERSION` ([ADR 0023](0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)):

- Any built-in or external extension publishes typed **signal sources**, **trigger predicates**, and **control/output hook bindings** in its `ExtensionManifest` without modifying Class 1 or Class 2A supervisor code.
- **Explicit Deferral of the Configuration & Access Layer**: The concrete YAML configuration schema, access-control matrix, declarative event-recording rulebook, and runtime policy tooling are tracked as a **dedicated follow-up specification** so `v0.10` delivers only minimal forward-compatible seams.

### 6. Unified Cross-Subsystem Message Contract (`INV-UNIFIED-BUS-ENVELOPE`)

All four physical layers (Foundation/Storage, Domain Providers & Hooks/Executors, Class 1/2A Orchestration, and Gateway/UI Federation) interoperate through **one domain-agnostic message envelope** riding over existing transports (`Impulse` in-process, `STATE-003` SQLite `inbox`/`outbox` + `STATE-002` `active-claim.json` locally, and `acdd-gw` L4 `Noise_IK` across hosts) rather than introducing a separate broker daemon:

- **Envelope & Payload Discipline**: Every message carries `causation_id`/`correlation_id`, `origin`, `target`, `verb`, `capability` (`<ext>.<name>` validated by `ExtensionManifest` `SchemaDef`), `trust` (`L1_Core | L2_Institution | L3_Contractor`), and `payload` (`Inline <= 16 KiB` or `CasRef("cas://blake3:...")`). Heavy payloads (transcripts, diffs, graphs, `Context Capsule`) always travel by `CasRef`.
- **Four Primitive Verbs**:
  1. `SIGNAL` *(async, deduplicated)* — facts/events flowing upward (`tool_called`, `test_failed`, `lease_expiring`, external webhooks).
  2. `QUERY` *(read-only, bounded timeout)* — sideways/downward fact lookups (`code.file_map` / `code.territory_map` into `Lens`, `code.verify_intent` into `Resonator`, `mem.recall`, `cas.get`).
  3. `COMMAND` *(mutating, idempotent, ACL-checked)* — downward/peer control actions (`slice.claim_lease`, `supervisor.steer`, `capability_change`, `mem.record`, `kill_and_respawn`, `gate.submit`).
  4. `VERDICT` *(sync hot-path, `< 2 ms`)* — inline `PreToolUse` / `Membrane` interception (`Allow | Deny | Steer`).
- **Unidirectional Control Rule**: Lower trust levels emit only `SIGNAL` upward and never issue `COMMAND` to higher levels; `GateDef` / `Lens` / `Resonator` / `Membrane` / `Prism` remain unchanged as the Class 1 execution optics reused by both `WorkflowDef` and `slice` `exit_wall`.

### 7. Zero-`.env` Secret Brokering (`INV-SECRET-BROKER-BOUNDARY`)

Raw secrets belong exclusively to **`acdd-gw`** (hardened with OS Keyring, `PR_SET_DUMPABLE=0`/`PT_DENY_ATTACH`, `socketpair` worker identity, and `Landlock`/`Seatbelt` sandboxing per [ADR 0013](0013-workspace-topology-transport-security-and-anti-impersonation.md)). Core crates (`acdd-core`, `acdd`), YAML policies, workers, and supervisors hold only symbolic **`SecretRef`** identifiers (`secret://<namespace>/<name>`) and access rules — never raw secret material and never `.env` files:

1. **L7 Proxy Credential Injection** *(HTTP/API/LLM/Git)*: Workers receive a scoped ephemeral session handle pointing to `acdd-gw`. `acdd-gw` verifies worker identity + YAML `allowed_hosts` policy, injects the real credential from OS Keyring on egress, and scrubs responses before returning them.
2. **Brokered Tool Execution** *(CLI tools)*: Workers invoke typed tools via `acdd-gw`, which injects secrets exclusively into a short-lived isolated child process (`env_allowlist` / `memfd`, never on disk) and scrubs `stdout`/`stderr` using the `acdd-cas` secret scrubber.
3. **Zero-Replication Distributed Model**: Raw secrets never replicate across hosts and never enter `acdd-cas`, `mem://*`, or `StateBackend`. Remote workers execute secret-bearing actions via `Noise_IK` `tool_rpc` on the host owning the secret, receiving only scrubbed results (or, where supported by upstream IAM/STS, short-lived tokens bounded to `lease_ttl`).
4. **Supervisor Boundary**: `System 2` supervisors never read raw secret values; within declarative YAML limits, they may dynamically grant or immediately revoke `SecretRef` access for a worker (including automatic revocation on `kill_and_respawn`).

### 8. `v0.10` Non-Disruptive Seams vs `v0.11` Delivery

`v0.10` specifications remain focused on architectural rails and introduce only three forward-compatible seams:

1. **`CODE-002`** ([CODE-002](../specs/code/CODE-002-two-plane-facts-valence-delta-and-kernel-staging.md)): `DeltaSymbolDiff` emits typed per-symbol surface classification (`CoreBodyOnly | ValenceShellChanged | Removed`) to feed future `code` `TerritoryGraphCapability`.
2. **`STATE-002`** ([STATE-002](../specs/state/STATE-002-mcp-split-declarative-hooks-and-native-plugin.md)): `active-claim.json` + `< 2 ms` hooks separate `PreToolUse` policy/capability enforcement from a generic `PostToolUse` 1-RTT directive/mention piggyback envelope so future `supervisor` `steer` directives and dynamic capability bounds reuse the hook path without protocol churn.
3. **`STATE-003`** ([STATE-003](../specs/state/STATE-003-reactive-zero-daemon-core-and-child-runs.md)): `inbox` / `acdd event` records typed `source` and `signal_kind` metadata, `acdd tick` exposes a clean post-drain dispatch seam for Lvl2 `supervisor` wakeup, and `spawner-env-allowlist-scrubbing` enforces zero host-secret inheritance in worker processes.

Full Lvl2 engines (`slice`, `wishlist`, federated `supervisor`, `mem://*` semantic journal, `Context Capsule` assembly, `TerritoryGraphCapability` for `code`/`docs`, the dedicated declarative trigger/access configuration layer, and `acdd-gw` L7/tool `SecretRef` brokering extending `GW-002` / `SEC-010`) are delivered in dedicated post-`v0.10` specifications.

## Non-Goals

- Replacing `WorkflowDef` or `GateDef` for linear or compliance-driven workflows; `slice` + `supervisor` is an orthogonal Lvl2 coordination plane that reuses `GateDef` as its exit wall.
- Coupling `supervisor`, `wishlist`, `slice`, or the `mem://*` semantic journal to `acdd-code`, Tree-sitter, or source-code-only concepts.
- Hardcoding autonomy limits, trigger thresholds, or event-recording rules in engine Rust code.
- Granting `System 1` classifiers any write, steering, or execution-control authority.
- Introducing a mandatory always-on background daemon; local supervision operates zero-daemon via `STATE-003` `acdd tick` and hook pulses, with optional `acdd-gw` scheduling and peer federation.

## Consequences

- **Domain generality & zero hardcode**: Code, documentation, infrastructure, and third-party `acdd-domain-*` plugins share one territory-slicing engine, one federated supervisor plane, and one `mem://*` semantic journal driven entirely by declarative YAML manifests.
- **Higher safe concurrency**: Contract-level vs internal-level surface classification replaces coarse glob locking and lets disjoint subgraphs execute in parallel while protecting callers against silent contract drift.
- **Clean-room context hygiene**: Ephemeral zero-history workers fed by curated `Context Capsule` packages eliminate chat context poisoning and quadratic token burn.
- **Zero idle token tax**: `System 0` handles steady-state reflexes at zero token cost; optional `System 1` acts strictly as a cheap read-only `if`; strong `System 2` wakes only on real anomalies.
- **Zero-`.env` secret safety**: Workers and supervisors never see raw secrets; `acdd-gw` brokers credentials locally per host via OS Keyring, L7 proxy injection, and scrubbed brokered tool execution.
