---
id: STATE-014-domain-agnostic-wishlist-and-territory-slice-engine
title: "Domain-agnostic wishlist (Class 2B) and Lvl2 Territory Graph Slice & TTL Lease Engine (Class 2A) with autonomous_slice exit_wall"
spec: contract
status: planned
track: state
binary: acdd
release: "backlog"
supersedes: []
depends_on:
  - STATE-012-declarative-policy-envelope-and-access-manifest
  - STATE-013-active-supervisor-mem-journal-and-context-capsule
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/ports/
  - crates/acdd/src/
  - crates/acdd/tests/state_integration/
  - docs/reference/tasks.md
  - ROADMAP.md
invariants:
  - 'INV-LVL2-DOMAIN-AGNOSTIC-ENGINES: `wishlist` mounts as a pure Class 2B domain and `slice` mounts as a Class 2A lease/decomposition engine consuming any domain `TerritoryGraphCapability` via `ExtensionManifest` with zero code-specific coupling.'
  - 'INV-TERRITORY-GRAPH-INTENT: Active slices hold TTL leases over `exclusive` territories and optional `additive_seams`, declare `NodeIntent` (`internal | evolve_contract | deprecate | remove`), automatically unlock disjoint subgraphs, and close exclusively through a standard `GateDef` `exit_wall` verifying actual deltas against declared intents.'
acceptance_criteria:
  - 'AC-1: GIVEN a `wishlist` collection and any registered `TerritoryGraphCapability` provider, WHEN `acdd slice propose` projects wishlist items onto the domain graph, THEN overlapping items batch into cohesive territory slices and disjoint subgraphs surface as `Available` concurrently.'
  - 'AC-2: GIVEN an active `evolve_contract` or `remove` lease, WHEN downstream dependents query availability, THEN impacted nodes report `BlockedByContract(node -> lease_id)` while unrelated territories remain claimable and `< 2 ms` `PreToolUse` hooks block unauthorized edits into leased territories.'
  - 'AC-3: GIVEN a worker completing an `autonomous_slice` run, WHEN `exit_wall` executes via standard `GateDef` (`checks:` + `call:`), THEN undeclared `ContractDelta` mutations fail closed while passing slices atomically release leases and close satisfied `wishlist` items.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# STATE-014: Domain-agnostic `wishlist` & `slice` Territory Lease Engine (`v0.11+` Backlog)

`STATE-014` delivers the `wishlist` (Class 2B) and `slice` (Class 2A) half of the `Djinn` Lvl2 orchestration plane ([ADR 0024](../../adr/0024-domain-agnostic-territory-graph-slicing-and-active-supervisor-engine.md)), enabling any domain with a `TerritoryGraphCapability` provider to decompose work into disjoint parallel subgraphs gated by standard `GateDef` `exit_wall` checks.

## Tasks in this milestone

### task: wishlist-domain-and-territory-graph-port

```yaml
task_ref: wishlist-domain-and-territory-graph-port
target: "Define TerritoryGraphCapability port (ResourceNode, DependencyEdge, Internal | ContractDelta | Remove, availability projection, intent verification) in acdd-core and mount Class 2B wishlist domain via ExtensionManifest"
max_net_loc: 380
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/ports/
  - crates/acdd/src/
invariants:
  - 'INV-LVL2-DOMAIN-AGNOSTIC-ENGINES'
acceptance_criteria:
  - 'AC-1: `wishlist` validates via `acdd validate` and projects items through a mock/domain `TerritoryGraphCapability` with zero code-specific imports.'
status: planned
```

### task: slice-lease-manager-and-autonomous-exit-wall

```yaml
task_ref: slice-lease-manager-and-autonomous-exit-wall
target: "Implement Class 2A Territory Lease Manager over StateBackend MVCC CAS (exclusive + additive_seams, TTL reclamation, active-claim.json export) and embedded slice.yaml autonomous_slice profile gated by standard GateDef exit_wall"
max_net_loc: 440
contract_revision: 1
depends_on:
  - wishlist-domain-and-territory-graph-port
tags:
  - default
scope:
  - crates/acdd/src/
  - crates/acdd/tests/state_integration/
  - docs/reference/tasks.md
invariants:
  - 'INV-TERRITORY-GRAPH-INTENT'
acceptance_criteria:
  - 'AC-2: Concurrent slice claims serialize conflicting `exclusive` territories and `BlockedByContract` dependents while allowing parallel disjoint leases.'
  - 'AC-3: `exit_wall` rejects undeclared `ContractDelta` changes and atomically releases leases plus closes `wishlist` items on pass.'
status: planned
```
