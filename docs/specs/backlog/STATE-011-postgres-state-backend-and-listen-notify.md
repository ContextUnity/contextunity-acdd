---
id: STATE-011-postgres-state-backend-and-listen-notify
title: "Optional store-postgres StateBackend driver (MVCC FOR UPDATE SKIP LOCKED, atomic inbox upserts) and PostgreSQL LISTEN/NOTIFY StateNotifier for multi-host swarm state"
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
  - Cargo.toml
  - Cargo.lock
  - crates/acdd/Cargo.toml
  - crates/acdd/src/store/
  - crates/acdd/tests/state_integration/
  - .acdd/lint/rules-state.yaml
  - docs/reference/configuration.md
  - docs/runbooks/postgres-state-store.md
  - ROADMAP.md
invariants:
  - 'INV-STATE-STORE-CONFINED: The optional `store-postgres` Cargo feature confines all PostgreSQL driver imports strictly inside `crates/acdd/src/store/postgres/**`, leaving `acdd-core`, `acdd-code`, `acdd-cas`, `acdd-gw`, `acdd-ui`, and default `store-sqlite` builds untouched and compiling with zero Postgres dependencies when disabled.'
  - 'INV-POSTGRES-MVCC-PARITY: Every `StateBackend`, `StateTx`, and `StateNotifier` contract (`claim`, `claim_next_ready`, lease reclamation, `inbox` `dedup_key`/`coalesce_window` upserts, `outbox`, `blackboard`, `run_tombstones`) passes the identical behavioral test matrix across `InMemoryStore`, `store-sqlite`, and `store-postgres` using MVCC `FOR UPDATE SKIP LOCKED` and explicit atomic CAS/upsert predicates.'
  - 'INV-POSTGRES-NO-CREDENTIAL-IN-CONFIG: Connection credentials resolve strictly via `ACDD_STATE_STORE_URL` or OS Keyring references; tracked `acdd.yaml` `state_store` values reject embedded passwords fail-closed.'
acceptance_criteria:
  - 'AC-1: GIVEN `crates/acdd` compiled with `--features store-postgres` and `ACDD_STATE_STORE_URL=postgres://...`, WHEN the shared `StateBackend` contract matrix executes concurrently across multiple workers, THEN `claim`, `claim_next_ready` (`FOR UPDATE SKIP LOCKED`), lease reclamation, and `inbox` `dedup_key`/`coalesce_window` upserts behave identically to `store-sqlite` and `InMemoryStore` with zero serialization races or double-claims.'
  - 'AC-2: GIVEN PostgreSQL `LISTEN/NOTIFY` wired through `StateNotifier`, WHEN one host commits a claim, blackboard `@mention`, or `inbox` event, THEN remote `acdd swarm wait` / `acdd blackboard --action wait` callers wake in `< 50 ms` without busy polling while `< 2 ms` local `acdd hook pre-tool` continues reading `.acdd/run/active-claim.json` with zero network round-trips.'
  - 'AC-3: GIVEN default `cargo build --workspace` (without `store-postgres`), WHEN `cargo tree` and `acdd lint --categories all` run, THEN zero PostgreSQL driver crates appear in default builds, `acdd-gw` and `acdd-ui` remain free of DB drivers, and `acdd validate` rejects embedded credentials in `acdd.yaml`.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# STATE-011: Optional `store-postgres` `StateBackend` driver and `LISTEN/NOTIFY` `StateNotifier` (`v0.11+` Backlog)

`STATE-011` activates the Postgres-ready `StateBackend` and `StateNotifier` seam laid down during `v0.10` (`CORE-001`, `STATE-001`, `STATE-003`, `STATE-005`) inside `crates/acdd/src/store/postgres/` without introducing an extra crate or touching `acdd-gw` / `acdd-ui` ([ADR 0003](../../adr/0003-unified-profile-graph-and-state-machine.md), [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0020](../../adr/0020-local-swarm-authority-and-three-tier-memory-bus.md)).

## Tasks in this milestone

### task: postgres-schema-migrations-and-cas-tx-driver

```yaml
task_ref: postgres-schema-migrations-and-cas-tx-driver
target: "Add optional Cargo feature store-postgres and crates/acdd/src/store/postgres/ implementing StateBackend and StateTx with canonical v7+ Postgres DDL, FOR UPDATE SKIP LOCKED claim_next_ready, atomic CAS claim/reclamation predicates, and inbox dedup_key/coalesce_window ON CONFLICT upserts"
max_net_loc: 460
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd/Cargo.toml
  - crates/acdd/src/store/mod.rs
  - crates/acdd/src/store/postgres/
  - .acdd/lint/rules-state.yaml
invariants:
  - 'INV-STATE-STORE-CONFINED: All PostgreSQL driver imports stay confined under `crates/acdd/src/store/postgres/**` behind optional feature `store-postgres`.'
acceptance_criteria:
  - 'AC-1: `store-postgres` passes the shared `StateBackend` CAS/upsert contract suite identically to `InMemoryStore` and `store-sqlite`, while default builds omit Postgres crates.'
status: planned
subtasks:
  - subtask_ref: postgres-ddl-and-state-tx-impl
    title: "Implement Postgres schema, migrations, and StateTx atomic CAS/SKIP LOCKED/upsert operations under crates/acdd/src/store/postgres/"
  - subtask_ref: wire-uri-dispatch-and-credential-guard
    title: "Wire postgres:// URI dispatch in store/mod.rs with fail-closed rejection of embedded passwords in tracked acdd.yaml"
```

### task: postgres-listen-notify-driver-and-concurrency-suite

```yaml
task_ref: postgres-listen-notify-driver-and-concurrency-suite
target: "Implement PostgreSQL LISTEN/NOTIFY StateNotifier driver with reconnect/backoff, run multi-worker concurrency integration tests, and add docs/runbooks/postgres-state-store.md"
max_net_loc: 380
contract_revision: 1
depends_on:
  - postgres-schema-migrations-and-cas-tx-driver
tags:
  - default
scope:
  - crates/acdd/src/store/postgres/notify.rs
  - crates/acdd/tests/state_integration/
  - docs/reference/configuration.md
  - docs/runbooks/postgres-state-store.md
  - ROADMAP.md
invariants:
  - 'INV-POSTGRES-MVCC-PARITY: Remote `StateNotifier` wakeups deliver without polling while local `< 2 ms` hooks continue reading `.acdd/run/active-claim.json` with zero DB/network I/O.'
acceptance_criteria:
  - 'AC-2: Multi-worker Postgres concurrency and `LISTEN/NOTIFY` wakeup tests pass cleanly and `docs/runbooks/postgres-state-store.md` passes `acdd docs check`.'
status: planned
subtasks:
  - subtask_ref: listen-notify-notifier-and-reconnect
    title: "Implement LISTEN/NOTIFY StateNotifier with channel scoping and bounded reconnect in store/postgres/notify.rs"
  - subtask_ref: multi-worker-postgres-suite-and-runbook
    title: "Add Postgres concurrency/wakeup integration tests and document setup in configuration.md and docs/runbooks/postgres-state-store.md"
```
