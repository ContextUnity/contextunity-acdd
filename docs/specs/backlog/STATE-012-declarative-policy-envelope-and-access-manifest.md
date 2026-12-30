---
id: STATE-012-declarative-policy-envelope-and-access-manifest
title: "Declarative YAML policy, trigger/access manifest, unified BusEnvelope contract, and SecretRef schema for Lvl2 Djinn orchestration"
spec: contract
status: planned
track: state
binary: acdd
release: "backlog"
supersedes: []
depends_on:
  - STATE-005-fold-acdd-state-into-root-control-plane
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/contracts/
  - crates/acdd-core/src/config/
  - crates/acdd/src/
  - docs/reference/configuration.md
  - ROADMAP.md
invariants:
  - 'INV-SUPERVISOR-MANIFEST-UNIVERSAL: Every autonomy bound (auto vs approval-gated), signal subscription, `System 0/1/2` route, hook attachment, dynamic capability limit, `kill_and_respawn` trigger, and event-to-`mem://*` recording rule is declared in validated YAML (`deny_unknown_fields`) with zero hardcoded domain policies in Rust.'
  - 'INV-UNIFIED-BUS-ENVELOPE: Cross-subsystem messages share one typed `BusEnvelope` (`SIGNAL | QUERY | COMMAND | VERDICT`, `Inline <= 16 KiB` or `CasRef`) enforcing unidirectional trust flow across `Impulse`, `STATE-003` queues, `< 2 ms` hooks, and `acdd-gw`.'
  - 'INV-SECRET-BROKER-BOUNDARY: Core crates and YAML policies store only symbolic `SecretRef` identifiers (`secret://<namespace>/<name>`) and host/tool access bounds; raw secret material and `.env` injection are rejected fail-closed.'
acceptance_criteria:
  - 'AC-1: GIVEN a declarative supervisor/slice YAML policy manifest, WHEN `acdd validate` runs, THEN unknown fields, unregistered capability names, invalid `System 1` write permissions, and raw credential literals fail closed with typed diagnostics.'
  - 'AC-2: GIVEN `BusEnvelope` serialization and ACL verification in `crates/acdd-core`, WHEN lower-trust actors attempt `COMMAND` toward higher-trust actors or payloads exceed inline cap without `CasRef`, THEN dispatch fails closed.'
  - 'AC-3: GIVEN declarative event-to-`mem://*` recording rules and `SecretRef` capability grants, WHEN policy resolution runs for arbitrary non-code and code domains, THEN zero code-specific assumptions appear in core schemas.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# STATE-012: Declarative YAML policy, trigger/access manifest, `BusEnvelope`, and `SecretRef` (`v0.11+` Backlog)

`STATE-012` delivers the dedicated configuration, access-control, and unified message contract layer for [ADR 0024](../../adr/0024-domain-agnostic-territory-graph-slicing-and-active-supervisor-engine.md) (`Djinn` Lvl2 plane), keeping all trigger thresholds, capability grants, autonomy limits, and event-recording rules 100% declarative in YAML.

## Tasks in this milestone

### task: bus-envelope-and-secret-ref-contracts

```yaml
task_ref: bus-envelope-and-secret-ref-contracts
target: "Define typed BusEnvelope (SIGNAL | QUERY | COMMAND | VERDICT, Inline <= 16 KiB | CasRef, unidirectional trust ACL) and symbolic SecretRef policy types in crates/acdd-core/src/contracts/"
max_net_loc: 380
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/
  - crates/acdd-core/src/config/
invariants:
  - 'INV-UNIFIED-BUS-ENVELOPE'
  - 'INV-SECRET-BROKER-BOUNDARY'
acceptance_criteria:
  - 'AC-2: `BusEnvelope` and `SecretRef` enforce unidirectional trust rules, inline byte ceilings, and fail-closed raw-secret rejection.'
status: planned
```

### task: declarative-trigger-access-and-mem-rulebook-schema

```yaml
task_ref: declarative-trigger-access-and-mem-rulebook-schema
target: "Implement declarative YAML schema and acdd validate checks for autonomy boundaries, System 0/1/2 routing, dynamic capability policies, kill_and_respawn triggers, and event-to-mem://* recording rulebooks"
max_net_loc: 420
contract_revision: 1
depends_on:
  - bus-envelope-and-secret-ref-contracts
tags:
  - default
scope:
  - crates/acdd-core/src/config/
  - crates/acdd/src/
  - docs/reference/configuration.md
invariants:
  - 'INV-SUPERVISOR-MANIFEST-UNIVERSAL'
acceptance_criteria:
  - 'AC-1: `acdd validate` validates full trigger/access/mem-recording manifests fail-closed and rejects any `System 1` write/control permission.'
  - 'AC-3: Policy evaluation operates identically across arbitrary domain manifests without code-specific hardcoding.'
status: planned
```
