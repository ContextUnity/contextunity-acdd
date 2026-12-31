# `acdd-state` — Crate Router

Read [root instructions](../../AGENTS.md), [source router](../../src/AGENTS.md), [ADR 0001](../../docs/adr/0001-crate-dag-and-layer-boundaries.md), [ADR 0003](../../docs/adr/0003-unified-profile-graph-and-state-machine.md), [ADR 0023](../../docs/adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md), [cross-platform](../../docs/architecture/cross-platform.md), and [state reference](../../docs/reference/tasks.md) before editing.

## Architecture: Control Tower, Impulse Bus & Four Gate Optics

`acdd-state` is a Class 1 domain-agnostic workflow core ([ADR 0023](../../docs/adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)) organized around one pure event reducer (`Impulse`), four pure gate optics (`Lens`, `Membrane`, `Resonator`, `Prism`), feature-gated storage drivers (`store-sqlite`), and two-phase `PreparedSubmit` orchestration.

| Submodule | Single Owner Responsibility |
|---|---|
| `src/machine/impulse/` | Single deterministic `TransitionEvent` reducer (`reduce_events`, `INV-STATE-IMPULSE-SINGLE-REDUCER`). Pure, zero I/O. |
| `src/machine/gate/lens.rs` | `Lens` gate optic: 6-tier `ClaimResp` budgeting, byte ceilings, and agent-reuse evaluation. |
| `src/machine/gate/membrane.rs` | `Membrane` gate optic: worktree binding, scope contention, `extend_scope`, `protected_paths`, spec `owners`, `handoff.allowed_scope`, and `ScopeBarrierPolicy`. |
| `src/machine/gate/resonator.rs` | `Resonator` gate optic: target-node freshness, verification trace matching, `need:` tree checks, and proof `max_net_loc` validation. |
| `src/machine/gate/prism.rs` | `Prism` gate optic: unified `AttemptLedger`, exhaustion routing, cumulative review-cycle accounting (`INV-CUMULATIVE-REVIEW-LOOP`), and parallel `retry: failed_only` shard selection. |
| `src/usecases/submit/mod.rs` | Two-phase `PreparedSubmit` orchestration only (delegates rules to `machine/` and Git mechanics to `post_save.rs`). |
| `src/usecases/submit/post_save.rs` | `SavePolicy::{Commit, Handoff, Snapshot}` Git save, `handoff.allowed_scope` admission/rollback, `submit_commit_after_git` recovery, and blackboard cleanup. |
| `src/store/` | `StateStoreFactory`, redacting `StateStoreUrl`, `StateBackend` / `StateReader` / `StateTx` traits, and feature-gated drivers (`store-sqlite`, `src/store/sqlite/`). |
| `src/observability/` | `TelemetryTap` and `OutboxTap` passive snapshots (`traces.jsonl`, atomic monotonic state snapshots). |
| `src/git_ops/` | Sole Git / worktree adapter inside `acdd-state` (`INV-GIT-SINGLE-OWNER`). |

## Local Rules & Ownership

- Enforce `INV-STATE-NO-INDEX`, `INV-STATE-PURE-MACHINE`, `INV-STATE-IMPULSE-SINGLE-REDUCER`, `INV-STATE-STORE-CONFINED`, `INV-STATE-SQLITE-CONFINED`, and `INV-STATE-SINGLE-VALIDATOR`:
  - Depend only on `acdd-core`. Never depend on `acdd-code`, including dev-dependencies.
  - Keep `src/machine/` free of filesystem, SQLite, Git, clock, and subprocess calls.
  - Keep `store-sqlite` as the optional Cargo feature seam (`INV-STATE-STORE-CONFINED`): `--no-default-features` must compile cleanly without `rusqlite`, returning `ErrorCode::FeatureDisabled` from `StateStoreFactory`.
  - Confine `rusqlite` strictly to `src/store/sqlite/` (`INV-STATE-SQLITE-CONFINED`).
  - Route persistence through `&dyn StateBackend` (`exec_tx_dyn`) and `StateStoreFactory`.
- Reuse `acdd_core::{config, errors, path_policy, fs, git, format, platform::{lock, sys, telemetry}, spec}` (`INV-SINGLE-OWNER`, `INV-GIT-SINGLE-OWNER`).
- Keep validation in `validate.rs` + `usecases/deps/`. Keep `when:` in `workflow/when.rs`. Keep `retry: all | failed_only` validation in `workflow/validate/retry.rs`.
- Preload query snapshots in `roadmap/`/`deps/`/`validate.rs` without `N+1` archive fallbacks.
- Pass DB/worktree paths through `confined_database_open_path`, `canonicalize_macos_var`, and `check_ancestors_no_symlinks`.
- Keep `open_read_only_if_exists` strictly read-only. It never creates missing DB files.
- Keep integration suites in `crates/acdd-state/tests/state_integration.rs` (including `parallel_retry/`, `impulse/`, `submit_two_phase/`). Use `test-support` / `RunHarness::in_memory()`.
- Escalate new subsystems or `~80-100`+ net LOC defect fixes via `acdd_blackboard`.

## Verification

```bash
cargo check -p acdd-state --no-default-features
cargo clippy -p acdd-state --all-targets --all-features -- -D warnings
cargo test -p acdd-state --features test-support,failpoints
cargo test --test acdd
```
