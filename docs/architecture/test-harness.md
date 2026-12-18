---
title: "Test Harness and Production Seam Architecture"
doc_type: architecture
---

# Test Harness and Production Seam Architecture

Integration and contract tests drive real production seams. Shared setup lives in
helpers; the `#[test]` owns the scenario mutation and every assertion.

Placement rules live in `tests/AGENTS.md`. This page states only durable boundaries.

## Mental model

```text
#[test] scenario
  -> domain / shared harness (setup + verbs, >= 2 callers)
    -> production engine / store / MCP handler / extractor
```

> [!IMPORTANT]
> Invariant: Tests prove observable production behavior. Helpers must not replace
> the production pipeline with mockist doubles, and must not swallow contract
> assertions.
> - INV-TEST-SEAM-PRESERVING-DECOMPOSITION: Split scenarios without replacing production collaborators with fakes inside the claimed boundary, and author compiling passing seam tests directly in `build`. [`validate_workspace`](../../crates/acdd-state/src/validate.rs)
> - INV-TEST-HARNESS-BOUNDARY: Keep shared Git, SQLite, workspace, transport, and default evidence construction in harness or `tests/common` code (`>= 2` callers) while the `#[test]` states preconditions, triggers, and assertions. [`execute_on`](../../crates/acdd-state/src/usecases/mod.rs)
> - INV-TEST-IN-MEMORY-FIRST: Drive pure DAG scheduling, dependency readiness, gate transitions, AST extraction, and blackboard routing in-memory (`RunHarness::in_memory()`, `ExtractorHarness`) without tempdirs, Git worktrees, or child processes unless physical isolation is under test. [`execute_snapshot_readonly`](../../crates/acdd-state/src/usecases/mod.rs)
> - INV-TEST-BINARY-BUDGET: Register test suites inside the canonical domain binaries (`tests/{acdd,core,languages,linker,mcp,query_context,commitment_integrity}.rs`) or `crates/acdd-state/tests/state_integration.rs` without adding new top-level `tests/<name>.rs` binaries. [`execute_on_dyn`](../../crates/acdd-state/src/usecases/mod.rs)
> - INV-TEST-ZERO-LEAK-TEARDOWN: Clean up temporary test workspaces and `.acdd/cold-*` artifacts (`!tmp_path.exists()` in parallel unit/integration tests and `BEFORE == AFTER` for `/tmp/contextunity-test-*` at run level), never store `Workspace`, `TempDir`, or `ScopedTempDir` in `OnceLock`/`LazyLock` statics, never mutate process-global cwd or environment (`std::env::set_current_dir`/`set_var`/`remove_var`), and build indexes in tests via `pipeline::build_with_cache_dir(.., &isolated_cache_dir)` rather than `pipeline::build`, which always writes to the shared default extraction cache (enforced by lint rules `TEST-NO-STATIC-TEMP-WORKSPACE`, `TEST-NO-PROCESS-GLOBAL-ENV-MUTATION`, `TEST-ISOLATED-EXTRACTION-CACHE`). [`ScopedTempDir`](../../crates/acdd-core/src/fs/temp.rs)
> - INV-TEST-PROFILE-DRIVEN-LIFECYCLE: Drive task lifecycle tests dynamically from the active `ResolvedWorkflow` rather than hardcoding private gate lists, and enforce `TASK_REVIEW_NOT_INDEPENDENT` across independent review gates. [`validate_tasks_against_profile`](../../crates/acdd-state/src/validate.rs)

## Layers

| Layer | Owns | Must not own |
| --- | --- | --- |
| Shared substrate (`tests/common`) | `Workspace` (tempdir + Git + build/delta helpers), `sqlite` query primitives, in-process `McpTestHarness` transport, shared in-process CLI runner (`tests/common/cli.rs` via `run_argv_with_writer`, falling back to `CARGO_BIN_EXE_acdd` only when ambient env vars are set) | Domain assertions, one-off scenario mutations, suite-specific business logic |
| Domain harness (`*Harness`, local support) | Stateful domain verbs used by ≥2 tests in that suite (`claim_gate`, `advance_to`, `complete_task`, `handoff`, `seal`) | `assert!` on the contract under test; single-caller helpers; static functions unrelated to the harness state |
| Scenario (`#[test]`) | Case table or single mutation, direct composition of harness verbs, every assertion | Repeated low-level Git/SQL/tempdir plumbing, 100-line IIFE blocks returning one-off `*Observation` structs |

## Rules

1. **Harness returns values.** Prefer `Result`, receipts, and reusable domain snapshots.
   Put `assert!` / `assert_eq!` in the test.
2. **Two-caller rule without IIFE dumping.** One caller ⇒ express the scenario in the
   test by composing multi-caller primitives (`Workspace`, `sqlite::query_rows`,
   domain harness verbs). Never inline a 100-line procedural helper as a
   `(|| -> Result<_> { ... })()` IIFE block returning a single-use `*Observation`
   struct, and never leave zero-method `*Observation` struct shells in `harness.rs`
   or empty submodules.
3. **Cohesive harness methods (no static namespace dumping).** Every method on
   `<Domain>Harness` must construct or operate on that harness's domain state
   (`&self` / `&mut self`). Do not dump static Git commands, unrelated SQL queries,
   or file utilities onto `McpTestHarness` or `RunHarness` merely to avoid raw calls
   in a test file; place shared workspace/Git helpers on `Workspace` and shared SQL
   helpers in `tests/common/sqlite.rs`.
4. **Canonical harness names (no type aliasing).** Never alias a harness type
   (`use McpTestHarness as Client`, `type Mcp = McpTestHarness`). Type aliases break
   static symbol/call-graph indexing and obscure harness ownership.
5. **Anti-mirror.** Name harness methods as domain operations (`advance_to`,
   `handoff`, `claim_gate`), never as `test_foo_helper`.
6. **Parameterize shared operations.** Prefer `complete_task(mode)` over N near-
   copies that differ by one flag.
7. **Shared seed, one mutation, bounded loop checks.** Rejection matrices build
   expensive state once, then change one field per row:
   - Never run full-database table dumps (`persisted_state`) or full cold index
     rebuilds inside N-iteration loops when lightweight invariants (`PRAGMA data_version`
     + `output_root`, bracketed by a full check before and after the loop) prove
     non-mutation.
   - Batch independent file-pair additions before running `delta` + cold parity
     checks instead of triggering $O(N^2)$ sequential cold rebuilds.
   - Clean up temporary `.acdd/cold-*` databases and reuse extraction caches when
     testing linker/database parity rather than parser cold-cache misses.
8. **Real lifetime caching and shared `OnceLock` fixtures.** Do not cache `Weak<Workspace>`
   when the caller drops the only `Arc<Workspace>` at the end of the test. Share
   immutable read-only indexed corpora via module-scoped `std::sync::OnceLock`
   whenever `>= 2` query, search, or linker tests inspect the exact same file set
   without mutating disk or SQLite state; otherwise build a local `Workspace` directly.
9. **Fail-loud fixture builders.** Happy-path fixture builders (`fixture_integration_evidence`,
   `observe_fixture_evidence`) must fail immediately on unexpected setup errors.
   Never silently fall back to `"unavailable"` digests or swallow non-contract command
   failures; provide separate explicit constructors for malformed-input tests.
10. **In-process default & in-memory when sufficient.** Call engine/state/MCP/CLI APIs
    in-process and use in-memory SQLite (`RunHarness::in_memory()` / `:memory:`) or AST
    fixtures for DAG ordering, blocking, gate transitions, and blackboard rules.
    Reserve full Git/process `RunHarness::on_disk()` or runner subprocesses strictly for process,
    signal, recovery, or concurrent worktree isolation behavior.
11. **Zero new root binaries & no meta-test bloat.** Register new suites in
    canonical domain binaries instead of adding top-level `tests/<name>.rs` binaries;
    never author multi-hundred-line meta-test suites for test-only helpers
    (`SeedGitTemplate`, `FixtureSnapshot`, `McpTestHarness`), tautological
    struct/enum echoes, or brittle `Cargo.toml`/CI YAML substring assertions.
12. **Split by domain cohesion, not arbitrary line counts.** Decompose multi-subsystem
    monoliths (>= 1,500 lines mixing unrelated contracts) into focused domain submodules
    such as `tests/acdd/{lifecycle_and_state,profiles_and_inheritance,runner_and_waves,fixtures_matrix}.rs`, `tests/acdd/{swarm,verification_and_git}/`, `tests/core/arch_lint/`, `tests/commitment_integrity/state_boundaries/`, `tests/linker/method_semantics/`, `tests/mcp/{installer,test_read,tool_evolution/mcp_boundaries/sql_and_analyze}/`, and `tests/query_context/{diagnostics_and_source,live_edit_pulse,ranking_and_coverage}/`. Never
    mechanically split a single cohesive domain file (e.g., 800–1,499 lines testing
    one tool or language surface) or hide test assertions in harness helpers just to
    hit an arbitrary 500/800-line ceiling.

## External agent processes

External agent fixtures substitute for an unavailable language model. They consume
production `ClaimResp` stdin guidance and submit through ACDD; the engine still owns
identity, state transitions, validation, and command observations. Mechanical
gates run verification and submit without invented command results. Malformed
scenario controls remain explicit and must not repair a broken emitted template.
Disk-backed harnesses obtain claim-bound context from `acdd claim` / `StateCommand::Claim`.
Tests that intentionally submit malformed evidence keep their mutations explicit.

Role runner tests exercise [`support.rs`](../../tests/acdd/support.rs) and
[`runner_and_waves.rs`](../../tests/acdd/runner_and_waves.rs) against the compiled
`acdd` binary (`CARGO_BIN_EXE_acdd`) with real `acdd claim`, `acdd verify`,
`acdd submit`, and `acdd validate` execution, verifying `ACDD_AGENT_SESSION_ID`,
`reuse: on_reject`, process-group timeout termination, and fail-closed
`RUNNER_NO_SUBMISSION` enforcement.

## Existing harnesses

Use the harness already owned by the suite. Do not invent a parallel framework or
cross-mount another suite's private files via `#[path = "../..."]`.

| Harness | Suite | Role |
| --- | --- | --- |
| `RunHarness` | `#[cfg(any(test, feature = "test-support"))]`-gated `crates/acdd-state/src/harness.rs` + `crates/acdd-state/tests/state_integration.rs` + `tests/acdd/` | Unified in-memory (`:memory:`) and disk-backed `StateEngine` / `StateQueryEngine` lifecycle, git ops, waves, and blackboard testing |
| `McpTestHarness` | `tests/common/mcp_harness.rs` + `tests/mcp` | In-process MCP requests/tools (transport + session only) |
| `CommitmentHarness` | `tests/commitment_integrity` | In-memory/disk commitment sealing, verification, and savepoint tamper probes |
| Language / framework support | `tests/languages`, `tests/framework_manifests` | In-memory extract/index helpers (`VirtualWorkspace::index_in_memory`) and shared-cache cold parity checks |
| SQLite probes | `#[cfg(any(test, feature = "test-support"))]` `CodeMapReader::{attach_table_read_counter, count_executed_statements, set_busy_timeout_ms, busy_timeout_ms}`, `db::cache::idle_reader_registration_count`, `SymbolCatalog::references`, and `Server::reader_registration_count` (the `test-support` feature of `acdd-index` and the root crate is enabled only by the root dev-dependency) + `tests/mcp`, `tests/query_context` | Statement-count, table-read and reader-registration assertions on the production connection; the probes are absent from production builds |

Filesystem seams for tests that need real directories live in canonical `tests/` binaries through narrow `#[cfg(any(test, feature = "test-support"))]` probes: `acdd_core::fs::test_support`, `acdd_core::platform::sys::available_memory_from_sources_probe` (the `test-support` feature of `acdd-core`, enabled by the root crate's `test-support` feature), `PipelineTestHooks` delta fault injection with `pipeline::delta_with_test_hooks`, `acdd_state::store::sqlite::write_exclusive_registration`, `Server::with_extra_domain_providers`, `cli::reload::test_support`, `cli::run_argv_with_writer`, and `DependencyRegistry::{collect_from_source_inventories, framework_scope_projection}`. Inline crate tests never construct `ScopedTempDir`.

God-object growth, static utility dumping, and orphaned `*Observation` struct
modules in domain harnesses are defects. Prefer small, composable primitives on the
owning type over scenario-specific wrappers.
