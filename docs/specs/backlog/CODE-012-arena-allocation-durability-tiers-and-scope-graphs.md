---
id: CODE-012-arena-allocation-durability-tiers-and-scope-graphs
title: "Phase-scoped bumpalo arenas, Salsa Durability tiers, persistent u32 symbol interning, Mold-style sharded symbol tables, and kill-criterion-gated Scope Graphs"
spec: contract
status: planned
track: code
binary: acdd-code
release: "backlog"
supersedes: []
depends_on:
  - CODE-004-closed-world-lint-precision-security-sinks-and-corpus-ratchet
guidance:
  hitl: pro
owners:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-code/Cargo.toml
  - crates/acdd-code/src/
  - crates/acdd-code/tests/
  - docs/architecture/performance.md
  - ROADMAP.md
invariants:
  - 'INV-BENCHMARK-AND-KILL-CRITERION-GATED: Every optimization track in `CODE-012` (`bumpalo` phase arenas, Salsa `Durability` tiers, persistent `u32` interner, 256-shard parallel symbol tables, and experimental `Scope Graphs`) starts from post-`CODE-004` `--release` benchmarks on `contextunity-acdd` and `~/Projects/linux` and requires bit-identical 17-domain Merkle `output_root` parity.'
  - 'INV-SCOPE-GRAPHS-KILL-CRITERION: Experimental `Scope Graphs` (`stack-graphs`) exploration must remain isolated behind a kill criterion proving measurable precision and throughput gains across dynamic languages without regressing 21-language coverage, framework manifests (Django/Vue/WebIDL), or `max_net_loc` maintainability before replacing any `Bond` linker path.'
acceptance_criteria:
  - 'AC-1: GIVEN phase-scoped `bumpalo` arenas in `Atom` extraction and persistent `u32` symbol interning across `ValenceShell` / `Bond`, WHEN benchmarked on `contextunity-acdd` and `~/Projects/linux` (`--release --features all-languages`), THEN peak RSS drops `>= 25%` and cold build latency improves `>= 20%` with bit-identical 17-domain Merkle `output_root`.'
  - 'AC-2: GIVEN Salsa-style `Durability` tiers (`High` vendored/stdlib, `Medium` workspace modules, `Low` actively edited files) and Mold-style 256-shard parallel symbol table merging, WHEN incremental deltas and large cold builds run, THEN `Low`-durability edits skip `High`-durability re-validation in `O(1)` and multi-core linking scales linearly without lock contention.'
  - 'AC-3: GIVEN a bounded prototype of `Scope Graphs` on one static and one dynamic language evaluated against `scripts/live-corpus/manifest.json`, WHEN measured against the kill criterion, THEN either a written ADR records promotion with zero framework-pack regressions or the spike closes cleanly without shipping dead abstractions.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# CODE-012: Phase-scoped `bumpalo` arenas, Salsa `Durability` tiers, persistent `u32` interning, sharded symbol tables, and kill-criterion-gated `Scope Graphs` (`v0.11+` Backlog)

`CODE-012` captures post-`v0.10` throughput and compiler-architecture investments for `crates/acdd-code` once `CODE-001..CODE-004` establish the clean `ValenceShell`/`CoreBody`, `CsrGraph`, Salsa early-cutoff, and 7+1 control-repository baselines ([ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)).

## Tasks in this milestone

### task: bumpalo-phase-arenas-and-persistent-u32-interner

```yaml
task_ref: bumpalo-phase-arenas-and-persistent-u32-interner
target: "Introduce phase-scoped bumpalo arenas during per-file Atom extraction and persistent u32 symbol interning across ValenceShell/Bond while proving bit-identical Merkle output_root parity"
max_net_loc: 420
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-code/Cargo.toml
  - crates/acdd-code/src/ast/
  - crates/acdd-code/src/interner.rs
  - crates/acdd-code/src/models/
invariants:
  - 'INV-BENCHMARK-AND-KILL-CRITERION-GATED: Per-file `bumpalo` arenas drop immediately after `ValenceShell`/`CoreBody` encoding and persistent `u32` interned IDs preserve bit-identical Merkle commitments.'
acceptance_criteria:
  - 'AC-1: `--release` benchmarks on `contextunity-acdd` and `~/Projects/linux` record `>= 25%` peak RSS reduction and bit-identical 17-domain Merkle `output_root`.'
status: planned
subtasks:
  - subtask_ref: phase-scoped-atom-bumpalo-arenas
    title: "Allocate transient per-file Atom extraction structures inside phase-scoped bumpalo arenas"
  - subtask_ref: persistent-u32-symbol-interner
    title: "Introduce persistent u32 symbol interner across ValenceShell/Bond and verify Merkle parity"
```

### task: salsa-durability-tiers-and-sharded-symbol-tables

```yaml
task_ref: salsa-durability-tiers-and-sharded-symbol-tables
target: "Add Salsa-style Durability tiers (High/Medium/Low) for delta fast-paths and Mold-style 256-shard lock-free parallel symbol table merging for kernel-scale builds"
max_net_loc: 420
contract_revision: 1
depends_on:
  - bumpalo-phase-arenas-and-persistent-u32-interner
tags:
  - default
scope:
  - crates/acdd-code/src/pipeline/
  - crates/acdd-code/src/linker/
  - crates/acdd-code/src/store/writer/
  - docs/architecture/performance.md
invariants:
  - 'INV-BENCHMARK-AND-KILL-CRITERION-GATED: `Durability` tier skips and 256-shard parallel symbol table merges preserve deterministic `cold == delta_chain == composed` Merkle parity.'
acceptance_criteria:
  - 'AC-2: `Low`-durability edits bypass `High`-durability validation in `O(1)` and 256-shard merging eliminates parallel linker lock contention with deterministic Merkle parity.'
status: planned
subtasks:
  - subtask_ref: durability-tiers-delta-fast-path
    title: "Classify High/Medium/Low Durability tiers in pipeline/delta to skip immutable dependency re-checks"
  - subtask_ref: mold-style-256-shard-symbol-table
    title: "Implement 256-shard lock-free parallel symbol table merging in linker/ and update docs/architecture/performance.md"
```

### task: scope-graphs-kill-criterion-spike

```yaml
task_ref: scope-graphs-kill-criterion-spike
target: "Execute a bounded kill-criterion evaluation of Scope Graphs (stack-graphs) against the post-CODE-004 Bond linker across one static and one dynamic language without shipping unvalidated abstractions"
max_net_loc: 300
contract_revision: 1
depends_on:
  - salsa-durability-tiers-and-sharded-symbol-tables
tags:
  - default
scope:
  - crates/acdd-code/tests/
  - ROADMAP.md
invariants:
  - 'INV-SCOPE-GRAPHS-KILL-CRITERION: `Scope Graphs` never replaces `Bond` without beating current precision/throughput across dynamic frameworks and preserving 21-language maintainability.'
acceptance_criteria:
  - 'AC-3: Recorded benchmark and precision comparison resolves the `Scope Graphs` go/no-go decision cleanly with zero dead production abstractions.'
status: planned
subtasks:
  - subtask_ref: evaluate-scope-graphs-against-kill-criteria
    title: "Benchmark Scope Graphs prototype against post-CODE-004 Bond linker on static + dynamic fixtures and record go/no-go evidence"
```
