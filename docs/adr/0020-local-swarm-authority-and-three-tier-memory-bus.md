---
title: "ADR 0020: Single-Writer Local Swarm Authority and Pluggable Three-Tier Memory Bus"
doc_type: adr
status: accepted
---

# ADR 0020: Single-Writer Local Swarm Authority and Pluggable Three-Tier Memory Bus

## Status

Accepted for the `v0.10` architecture. Extends [ADR 0003](0003-unified-profile-graph-and-state-machine.md) and [ADR 0015](0015-retrospective-memory-and-diff-aware-context.md).

## Context

Coordinating concurrent multi-agent runs across linked worktrees, delayed human approvals, cross-workflow child runs, and cross-project organizational memory risks either split-brain SQLite mutations across daemons or hard vendor coupling inside the state core.

## Decision

### 1. Single-Writer Local Swarm Authority & Postgres-Ready `StateBackend` in `acdd`

- Each workspace's state store (`state_store` URI defaulting to `sqlite://<primary>/.acdd/state.sqlite`, preserving backwards compatibility with `state_db` and supporting `ACDD_STATE_STORE_URL` env override so remote credentials never enter tracked `acdd.yaml`) has exactly **one** mutation owner: the `acdd` control-plane engine (`INV-SWARM-LOCAL-SINGLE-WRITER`). External binaries (`acdd-gw`, `acdd-ui`, remote peers) **never link `rusqlite` or open `.acdd/state.sqlite` directly**; they consume confined `.acdd/state-metrics.json` / `.acdd/state-snapshot.json` snapshots written atomically by `TelemetryTap` under a short advisory `flock` (`.acdd/state-snapshot.lock`) with a monotonic `WriteSeq` guard (skipping stale writes when parallel workers commit out of order) and deliver typed queries or commands carrying the observed `ClaimRev`, which `acdd` validates atomically via CAS (`STALE_CLAIM_REVISION` on race).
- Driver isolation and MVCC portability stay strictly inside `crates/acdd` (no 7th store crate):
  - `rusqlite` is gated behind default Cargo feature `store-sqlite = ["dep:rusqlite"]` (`INV-STATE-STORE-CONFINED` confining driver imports strictly to `store/<driver>/**`, with `--no-default-features` compiling `machine/`, `usecases/`, and `InMemoryStore` with zero `rusqlite` types).
  - Claim acquisition, `claim_next_ready`, lease reclamation, and `inbox` `(dedup_key, coalesce_window)` folding express explicit atomic CAS / upsert predicates in `StateBackend` / `StateTx` (never relying on SQLite-global `BEGIN IMMEDIATE` serialization, so Postgres MVCC + `FOR UPDATE SKIP LOCKED` maps 1:1).
  - Wait/wakeup notifications route through the `StateNotifier` port (local Unix socket for SQLite; `LISTEN/NOTIFY` for future Postgres), while `claim` / `extend-scope` / `submit` materialize a confined local worktree micro-cache `.acdd/run/active-claim.json` so synchronous `acdd hook pre-tool` evaluates scope and `Membrane` guards locally in `< 2 ms` with zero DB round-trips.
- State schema `v6 -> v7` adds reactive zero-daemon tables on top of `Impulse` transitions:
  - `timers` and one-shot `acdd tick` (zero idle RAM under `systemd.timer` / `launchd` / `cron`),
  - `lease_expires_at` claim TTL tracking,
  - `inbox` with `(dedup_key, coalesce_window)` deduplication (dispatching lock-free on `save: none` and taking `repo.lock` strictly when `save != none`),
  - idempotent `outbox`,
  - zero-token `AgentDef.mode: manual` sleep/resume (`acdd approve` / `acdd reject`),
  - nested `workflow: <name>` gates (`parent_run_id`, `waiting_on_run_id`, with nesting depth governed explicitly by the gate's `limits.max_depth` / `WorkflowDef.limits`), `pass: <gate_id>` loop edges, and tail-call `pass: workflow:<name>` chaining (including from non-terminal `save: handoff`, per [ADR 0023](0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)).

### 2. Three-Tier Pluggable Memory Bus (`mem://*`) Over Five Primitives

`MemoryProvider` in `acdd-core` and mount routing in `acdd-gw` (`gw.yaml` `memory.mounts`) expose five uniform operations (`post`, `ls`, `claim`, `ack`, `promote`) across three durability tiers:

1. **L0 — Operational Mesh Spool (`mem://local/*`, `mem://*/inbox/*`)**: Zero-daemon offline Maildir spool under `<workspace>/.acdd/mesh/` paired with `1–5 ms` `@mention` wake delivery over `gw.sock` or `PostToolUse` hook piggybacking.
2. **L1 — Repository-Versioned Contracts & Incidents**: `acdd memory promote` materializes verified findings into versioned repository specifications (`docs/specs/` or graph-anchored `docs/incidents/INC-NNN-*.md`) that feed `pre_edit_shield` directly.
3. **L2/L3 — Episodic & Organizational Memory (`mem://org/*`)**: Pluggable external mounts (such as **ContextUnity**) receive verified `Execution Episodes` streamed directly from `acdd-gw` upon gate closure without burning LLM tokens, stamping cross-host ingress with `TaintClass::UntrustedExternal`.

## Consequences

- Offline zero-daemon repositories retain full reactive timers, manual approvals, child runs, and local mesh messaging without running `acdd-gw`.
- Connecting `acdd-gw` to ContextUnity enables automatic cross-project episodic memory accumulation while keeping workspace state storage strictly backend-pluggable and vendor-neutral.
