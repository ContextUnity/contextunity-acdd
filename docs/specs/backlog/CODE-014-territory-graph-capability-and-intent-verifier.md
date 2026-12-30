---
id: CODE-014-territory-graph-capability-and-intent-verifier
title: "TerritoryGraphCapability provider for acdd-code (and docs): territory availability overlay and DeltaSymbolDiff intent verification"
spec: contract
status: planned
track: code
binary: acdd-code
release: "backlog"
supersedes: []
depends_on:
  - CODE-003-unified-bond-linker-imports-receivers-and-entrypoints
  - STATE-014-domain-agnostic-wishlist-and-territory-slice-engine
guidance:
  hitl: pro
owners:
  - crates/acdd-code/src/
  - crates/acdd-code/tests/
  - docs/reference/cli.md
  - docs/reference/mcp-tools.md
  - ROADMAP.md
invariants:
  - 'INV-TERRITORY-GRAPH-INTENT: `acdd-code` publishes `code.territory_map` (`context:`), `code.territory_free` (`when:`), and `code.verify_intent` (`checks:`) via `ExtensionManifest`, mapping `CoreBodyOnly -> Internal`, `ValenceShellChanged -> ContractDelta`, and `Removed -> Remove` directly from `CODE-002` `DeltaSymbolDiff` and `CODE-003` `Bond` impact.'
acceptance_criteria:
  - 'AC-1: GIVEN active `TerritoryLease` declarations, WHEN `code.territory_map` and `code.territory_free` evaluate over the live `Bond` graph, THEN `Occupied`, `BlockedByContract(symbol -> lease_id)`, and `Available` clusters compute deterministically within bounded query budgets.'
  - 'AC-2: GIVEN a slice declaring `internal` intent on a module, WHEN the candidate diff mutates a `ValenceShell` export or leaves dangling callers on a `remove` intent, THEN `code.verify_intent` fails closed in `exit_wall` with exact symbol diagnostics.'
  - 'AC-3: GIVEN a body-only edit (`CoreBodyOnly`), WHEN `code.verify_intent` runs, THEN verification passes with zero false contract-drift failures and downstream callers remain unblocked.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# CODE-014: `TerritoryGraphCapability` provider & intent verifier for `acdd-code` (`v0.11+` Backlog)

`CODE-014` connects `acdd-code`'s `ValenceShell`/`CoreBody` `DeltaSymbolDiff` (`CODE-002`) and unified `Bond` impact graph (`CODE-003`) to the domain-agnostic `TerritoryGraphCapability` port introduced in `STATE-014` ([ADR 0024](../../adr/0024-domain-agnostic-territory-graph-slicing-and-active-supervisor-engine.md)).

## Tasks in this milestone

### task: code-territory-availability-and-intent-verifier

```yaml
task_ref: code-territory-availability-and-intent-verifier
target: "Implement code.territory_map (Lens context), code.territory_free (Prism predicate), and code.verify_intent (Resonator check over DeltaSymbolDiff CoreBodyOnly | ValenceShellChanged | Removed + Bond impact) and publish them in acdd-code ExtensionManifest"
max_net_loc: 420
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/
  - crates/acdd-code/tests/
  - docs/reference/cli.md
  - docs/reference/mcp-tools.md
invariants:
  - 'INV-TERRITORY-GRAPH-INTENT'
acceptance_criteria:
  - 'AC-1: `code.territory_map` and `code.territory_free` compute `Occupied`, `BlockedByContract`, and `Available` clusters deterministically.'
  - 'AC-2: `code.verify_intent` rejects undeclared `ValenceShellChanged` mutations and unresolved `Removed` callers fail-closed.'
  - 'AC-3: `CoreBodyOnly` edits pass `internal` intent checks with zero false positives.'
status: planned
```
