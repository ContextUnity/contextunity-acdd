---
id: STATE-013-active-supervisor-mem-journal-and-context-capsule
title: "Active Lvl2 Supervisor Engine (System 0/1/2), mem://* semantic journal extension, and clean-room Context Capsule assembly"
spec: contract
status: planned
track: state
binary: acdd
release: "backlog"
supersedes: []
depends_on:
  - STATE-012-declarative-policy-envelope-and-access-manifest
guidance:
  hitl: pro
owners:
  - crates/acdd/src/
  - crates/acdd/tests/state_integration/
  - docs/reference/tasks.md
  - ROADMAP.md
invariants:
  - 'INV-SUPERVISOR-ZERO-DAEMON-WAKEUP: `System 0` enforces reflexes and dynamic capabilities at `< 2 ms` and 0 tokens; optional `System 1` acts strictly as a read-only classifier (`ignore | record | wake_supervisor`); strong `System 2` wakes only on unhandled escalated signals via `STATE-003` `inbox`/`acdd tick`, may invoke read-only inspection tools, and emits typed Class 2A control actions within YAML bounds.'
  - 'INV-CLEAN-ROOM-EPHEMERAL-CONTEXT: Ephemeral workers start with zero residual chat history and receive a bounded `Context Capsule` (`cas://blake3:...`) assembled by `Lens` + `acdd-cas` from the `mem://*` semantic journal (`VerifiedFact`, `Decision`, `FailedHypothesis`, `ArtifactCheckpoint`, `Intervention`).'
acceptance_criteria:
  - 'AC-1: GIVEN a worker triggering a declared anomaly in `STATE-003` `inbox`, WHEN `acdd tick` drains the queue, THEN `System 0` deduplicates and records configured `mem://*` entries at 0 tokens, optional `System 1` classifies read-only without side effects, and `System 2` wakes strictly on escalated signals.'
  - 'AC-2: GIVEN a `System 2` `steer` or `capability_change` command, WHEN the target worker runs under ACP or an external harness (`PreToolUse`/`PostToolUse`), THEN dynamic capability updates take effect in `< 2 ms` via `active-claim.json` and `steer` directives deliver in 1 RTT.'
  - 'AC-3: GIVEN a `kill_and_respawn` trigger (spin loop, phase boundary, attention cliff, or model switch), WHEN the supervisor rotates the worker, THEN the replacement worker starts clean-room with a `cas://` `Context Capsule` carrying curated `FailedHypothesis` records and zero raw transcript bloat.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# STATE-013: Active Lvl2 Supervisor Engine (`Djinn`), `mem://*` semantic journal, and `Context Capsule` (`v0.11+` Backlog)

`STATE-013` implements the domain-agnostic Class 2A `supervisor` control loop, the `mem://*` semantic journal extension (zero parallel journal DB), and clean-room `Context Capsule` worker rotation specified in [ADR 0024](../../adr/0024-domain-agnostic-territory-graph-slicing-and-active-supervisor-engine.md).

## Tasks in this milestone

### task: mem-semantic-journal-and-context-capsule

```yaml
task_ref: mem-semantic-journal-and-context-capsule
target: "Extend mem://* with typed semantic journal records (VerifiedFact, Decision, FailedHypothesis, ArtifactCheckpoint, Intervention), declarative System 0 event-recording hooks, and Lens + acdd-cas clean-room Context Capsule assembly"
max_net_loc: 420
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd/src/
  - crates/acdd/tests/state_integration/
invariants:
  - 'INV-CLEAN-ROOM-EPHEMERAL-CONTEXT'
acceptance_criteria:
  - 'AC-3: Clean-room worker respawn packs contract + scoped instructions + curated `mem://*` journal entries into a bounded `cas://` `Context Capsule`.'
status: planned
```

### task: supervisor-system012-and-dynamic-hook-actuators

```yaml
task_ref: supervisor-system012-and-dynamic-hook-actuators
target: "Implement Class 2A Supervisor Engine over STATE-003 inbox/acdd tick (System 0 reflexes, optional read-only System 1 classifier, strong System 2 with read-only tools, InterventionLedger, steer/capability_change/kill_and_respawn/escalate_model/abort_and_split actuators via ACP and <2ms hooks)"
max_net_loc: 460
contract_revision: 1
depends_on:
  - mem-semantic-journal-and-context-capsule
tags:
  - default
scope:
  - crates/acdd/src/
  - crates/acdd/tests/state_integration/
  - docs/reference/tasks.md
invariants:
  - 'INV-SUPERVISOR-ZERO-DAEMON-WAKEUP'
acceptance_criteria:
  - 'AC-1: Zero-token `System 0`, read-only `System 1`, and event-driven `System 2` pass end-to-end anomaly wakeup and circuit-breaker tests.'
  - 'AC-2: Dynamic capability changes and `steer` directives propagate cleanly over both ACP and `< 2 ms` `active-claim.json` hooks.'
status: planned
```
