---
id: ADAPT-001-external-voice-and-messaging-inbox-adapters
title: "External event adapters over acdd-cas and deduplicated inbox: local whisper.cpp/TTS voice bridge, Signal, Telegram, and ntfy"
spec: contract
status: planned
track: gw
binary: acdd-gw
release: "backlog"
supersedes: []
depends_on:
  - GW-003-warm-code-epitaxy-memory-bus-and-webhooks
  - UI-002-l4-gateway-client-wayland-tray-and-mobile-pwa
guidance:
  hitl: pro
owners:
  - crates/acdd-gw/
  - docs/runbooks/
invariants:
  - 'INV-EXTERNAL-ADAPTERS-TAINTED-CAS: External voice and messaging adapters store raw payloads in `acdd-cas`, enqueue normalized events into `inbox` with `TaintClass::UntrustedExternal`, and require CAS `claim_revision` verification on any approval action.'
acceptance_criteria:
  - 'AC-1: Voice/messaging bridges operate strictly as external `acdd-gw` ingress/outbox adapters without adding messenger/audio dependencies to `acdd-core`, `acdd`, `acdd-code`, or `acdd-ui`.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# ADAPT-001: External event adapters over `acdd-cas` and deduplicated `inbox`: local `whisper.cpp`/TTS voice bridge, Signal, Telegram, and `ntfy`

Conserves optional voice and messaging channels in the backlog as decoupled external `acdd-gw` event adapters ([ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md)).

## Tasks in this milestone

### task: voice-and-messaging-gateway-adapters

```yaml
task_ref: voice-and-messaging-gateway-adapters
target: "Design and implement pluggable external outbox/webhook adapters for ntfy, Telegram, Signal, and local whisper.cpp STT/TTS storing raw media in acdd-cas and delivering UntrustedExternal inbox commands with claim_revision CAS checks"
contract_revision: 1
depends_on: []
tags:
  - default
max_net_loc: 420
scope:
  - crates/acdd-gw/src/
  - docs/runbooks/
invariants:
  - 'INV-EXTERNAL-ADAPTERS-TAINTED-CAS: Every external adapter message carries `TaintClass::UntrustedExternal` and honors `claim_revision` CAS checks.'
acceptance_criteria:
  - 'AC-1: Adapter ingress/outbox round-trips, CAS audio blob sealing, taint stamping, and stale `claim_revision` rejection pass.'
status: planned
subtasks:
  - subtask_ref: messaging-outbox-and-inbox-adapters
    title: "Implement ntfy/Telegram/Signal outbox notifier and signed/authenticated inbox command adapter"
  - subtask_ref: local-voice-cas-stt-bridge
    title: "Implement optional local STT/TTS bridge sealing audio chunks into acdd-cas before inbox submission"
```
