---
id: CODE-013-one-shot-context-pack-and-semantic-graph-discovery
title: "L4–L5 service and data-lineage semantics, structural anomaly detectors (Leiden impostors / missing peer checks), and bounded read-only graph-pattern DSL"
spec: contract
status: planned
track: code
binary: acdd-code
release: "backlog"
supersedes: []
depends_on:
  - CODE-005-contract-fidelity-effect-purity-and-smart-rule-synthesis
  - CODE-006-one-shot-context-pack-and-subtoken-search
guidance:
  hitl: pro
owners:
  - crates/acdd-code/src/
  - crates/acdd-code/tests/
  - docs/reference/cli.md
  - docs/reference/mcp-tools.md
  - ROADMAP.md
invariants:
  - 'INV-DISCOVERY-KILL-CRITERION: L4–L5 service/data-lineage passes, structural anomaly detectors, and any read-only graph-pattern DSL (`MATCH ... WHERE ... RETURN ...`) remain kill-criterion-gated against zero-spoiler benchmarks and local binary/DB footprint ceilings before promotion into default `acdd-code` builds.'
acceptance_criteria:
  - 'AC-1: GIVEN polyglot service repositories after `CODE-002..005` stabilize `ValenceShell`/`Bond`, WHEN L4–L5 semantic passes run, THEN canonical SQL/ORM table ownership, message-queue producer/consumer edges, cross-service HTTP/GraphQL contracts, and demand-driven backward URL/topic provenance (`MAX_SLICE_DEPTH <= 24`, `MAX_SLICE_STEPS <= 256`) resolve deterministically.'
  - 'AC-2: GIVEN `CsrGraph` call/scope graphs, WHEN optional structural anomaly detectors run, THEN Leiden community-vs-directory architectural impostors and 1-of-N structural twins missing a shared guard/check surface cleanly with zero false-positive noise on the control corpus.'
  - 'AC-3: GIVEN zero-spoiler discovery benchmarks on multi-module repositories, WHEN a bounded read-only graph-pattern DSL (Cypher subset) over `CsrGraph` is evaluated, THEN promotion requires measurable recall/turn reduction without exceeding local RSS, latency, or zero-daemon constraints.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# CODE-013: L4–L5 service/data-lineage semantics, structural anomaly detectors, and bounded graph-pattern DSL (`v0.11+` Backlog)

`CODE-013` tracks deeper search and architectural-discovery capabilities inspired by specialized code-graph engines (see [Related Systems & Acknowledgements](../../reference/related-systems.md#codeexplorer)). The lightweight `v0.10` quick wins (`camelCase`/`PascalCase` subtoken search + 3-gram rerank and standalone `<= 10 KiB` one-shot `context` pack with `allow.yaml` `legacy_traps`) were promoted to [`CODE-006`](../code/CODE-006-one-shot-context-pack-and-subtoken-search.md); Cyclic Tangle Surgery (MFAS), multi-hop loop/lock I/O hazards, and `>= 97.5%` near-pure architectural law synthesis were folded into [`CODE-004`](../code/CODE-004-closed-world-lint-precision-security-sinks-and-corpus-ratchet.md) and [`CODE-005`](../code/CODE-005-contract-fidelity-effect-purity-and-smart-rule-synthesis.md).

## Tasks in this milestone

### task: service-and-data-lineage-semantics

```yaml
task_ref: service-and-data-lineage-semantics
target: "Extend post-CODE-005 Bond/ValenceShell linking with canonical SQL/ORM table ownership, message-broker producer/consumer edges, cross-service HTTP/GraphQL routes, and bounded backward provenance for assembled URLs/topics"
max_net_loc: 450
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/
  - crates/acdd-code/tests/
invariants:
  - 'INV-DISCOVERY-KILL-CRITERION'
acceptance_criteria:
  - 'AC-1: Cross-service routes, queue flows, and canonical table owners distinguish domain owners from migrations/consumers deterministically.'
status: planned
```

### task: leiden-impostors-and-missing-peer-checks

```yaml
task_ref: leiden-impostors-and-missing-peer-checks
target: "Evaluate Leiden community-vs-directory architectural impostor detection, wormhole-facade relays, and Weisfeiler-Leman 1-of-N structural twins missing a shared guard/check over CsrGraph"
max_net_loc: 380
contract_revision: 1
depends_on:
  - service-and-data-lineage-semantics
tags:
  - default
scope:
  - crates/acdd-code/src/
  - crates/acdd-code/tests/
invariants:
  - 'INV-DISCOVERY-KILL-CRITERION'
acceptance_criteria:
  - 'AC-2: Structural anomaly detectors calibrate cleanly on the control corpus or close without dead code.'
status: planned
```

### task: bounded-graph-pattern-dsl

```yaml
task_ref: bounded-graph-pattern-dsl
target: "Evaluate a bounded read-only graph-pattern DSL (Cypher subset: MATCH ... WHERE ... RETURN ...) compiled over CsrGraph under explicit kill criteria"
max_net_loc: 420
contract_revision: 1
depends_on:
  - service-and-data-lineage-semantics
tags:
  - default
scope:
  - crates/acdd-code/src/
  - crates/acdd-code/tests/
invariants:
  - 'INV-DISCOVERY-KILL-CRITERION'
acceptance_criteria:
  - 'AC-3: Benchmark evidence either justifies promotion via ADR or closes the spike with zero dead abstractions.'
status: planned
```
