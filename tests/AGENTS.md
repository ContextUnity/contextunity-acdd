# Tests — Invariants and Test Creation Boundaries

These rules cover how to place, create, refactor, and maintain tests in `acdd`.
Load the `test-suite-rules` skill before you author, review, or refactor any test.

## 1. Positive contract specifications

- Prove observable positive contracts, valid boundaries, and real fail-closed errors.
- Verify defect fixes through existing domain seams.
- Structure tests around permanent specifications, not transient incidents.
- Prove admitted milestone requirements. Do not invent uncontracted requirements
  to justify a new subsystem.
<!-- acdd:test-invariants:start -->
- **Canonical invariants (`INV-TEST-*`)**: [Test harness architecture](../docs/architecture/test-harness.md) and [TESTS.md](../TESTS.md) canonically declare all durable test invariants. The invariants cover test-seam, harness, in-memory-first, binary-budget, zero-leak (`/tmp/contextunity-test-*` `BEFORE == AFTER`), and profile-driven lifecycle rules.
- **Table matrices & zero review-fix bloat**:
  - Consolidate homogeneous variations into one table-driven `#[test]` that builds shared base state once.
  - During `review -> build` remediation, fix the underlying mechanism. Add at most one row to an existing matrix (zero net new `#[test]` functions).
- **In-process & zero-disk defaults**:
  - Drive state/MCP/AST tests through `RunHarness::in_memory()`, `McpTestHarness` in-process handlers, and `ExtractorHarness`.
  - Do not use disk tempdirs, `Workspace::new()`, raw `Command::new("git")`, or `Command::new(env!("CARGO_BIN_EXE_..."))`.
  - Exception: dedicated isolation/CLI smoke tests.
- **Fixtures & hygiene**:
  - Use `tests/acdd/fixtures/` / `MilestoneFixtureBuilder`. Do not write raw multiline spec heredocs.
  - Use `OnceLock<PersistedSnapshot>` for shared read-only SQLite corpora. Never use static `Workspace`/`TempDir`.
  - Use `tempfile::TempDir`, not custom `TempDirDrop`.
  - Remove clones, `phantom_tested`, `dead_tails`, and `dangling_calls` before submit.
<!-- acdd:test-invariants:end -->
- For semantic receiver evidence, cover exact resolution separately from
  possible targets through the linker and persisted query seam.

## 2. Domain modules and binary budget

Every `.rs` file directly under `tests/` is a separate Cargo test binary.

- Do NOT create new top-level `tests/<name>.rs` binaries.
- Register new host test modules under one of the four root domain binaries (`acdd.rs`, `core.rs`, `mcp.rs`, `commitment_integrity.rs`).
- Place code-plane integration suites in `crates/acdd-code/tests/` (`core.rs`, `languages.rs`, `linker.rs`, `query_context.rs`, `commitment_integrity.rs`; `cargo test -p acdd-code --features test-support`).
- Place `acdd-state` integration suites in crate-local `crates/acdd-state/tests/state_integration.rs` (`cargo test -p acdd-state --features test-support,failpoints`).

Use coherent domain modules:

- `crates/acdd-state/tests/state_integration.rs`: `acdd-state` integration suite (profile resolution, machine transitions, git ops, runner, and usecases E2E). The Git failpoint crash-recovery matrix runs when passing `--features test-support,failpoints` (or `--all-features`).
- `crates/acdd-code/tests/{core,languages,linker,query_context,commitment_integrity}.rs`: code-plane storage/delta/provider RPC parity, language extraction and framework manifests, cross-file linker and receivers, query/impact/search context, and Merkle commitment integrity (`cargo test -p acdd-code --features test-support`).
- `tests/acdd.rs` (`tests/acdd/`): unified CLI/bridge `acdd-state` + `acdd-core` `RunHarness` suite (`< 15s`: fixtures matrix, profiles/inheritance, lifecycle/state, blackboard, verification/Git, runner/waves)
- `tests/core.rs` (`tests/core/`): host adapters, `acdd_core::git` worktree helpers, docs checks, and release packaging
- `tests/mcp.rs` (`tests/mcp/`): MCP protocol, CLI roots, and tools
- `tests/commitment_integrity.rs`: host/workspace boundary and commitment integrity fences
- `tests/common/`: shared workspace and MCP harness substrate

Subtree `AGENTS.md` files own local partitioning:

- [`tests/acdd/AGENTS.md`](acdd/AGENTS.md)
- [`crates/acdd-code/tests/framework_manifests/AGENTS.md`](../crates/acdd-code/tests/framework_manifests/AGENTS.md)
- [`crates/acdd-code/tests/languages/html/AGENTS.md`](../crates/acdd-code/tests/languages/html/AGENTS.md)
- [`crates/acdd-code/tests/languages/profiles/AGENTS.md`](../crates/acdd-code/tests/languages/profiles/AGENTS.md)
- [`crates/acdd-code/tests/languages/python/frameworks/AGENTS.md`](../crates/acdd-code/tests/languages/python/frameworks/AGENTS.md)
- [`crates/acdd-code/tests/languages/rust/AGENTS.md`](../crates/acdd-code/tests/languages/rust/AGENTS.md)
- [`crates/acdd-code/tests/languages/typescript/dom/AGENTS.md`](../crates/acdd-code/tests/languages/typescript/dom/AGENTS.md)
- [`crates/acdd-code/tests/languages/typescript/frameworks/AGENTS.md`](../crates/acdd-code/tests/languages/typescript/frameworks/AGENTS.md)
- [`crates/acdd-code/tests/receivers/AGENTS.md`](../crates/acdd-code/tests/receivers/AGENTS.md)
- [`crates/acdd-code/tests/receivers/rust/AGENTS.md`](../crates/acdd-code/tests/receivers/rust/AGENTS.md)
- [`crates/acdd-code/tests/receivers/python/AGENTS.md`](../crates/acdd-code/tests/receivers/python/AGENTS.md)

Focused commands:

```bash
cargo test -p acdd-code --test languages --features test-support manifests::<module>::
cargo test -p acdd-code --test languages --features test-support html::<module>::
cargo test -p acdd-code --test languages --features test-support typescript::frameworks::<module>::
cargo test -p acdd-code --test linker --features test-support rust::
cargo test -p acdd-code --test linker --features test-support python::
cargo test -p acdd-code --test linker --features test-support value_flow::
```

Use tables for permutations. Put shared setup in `tests/common/` or the suite
harness. Split files on real domain boundaries, not by line count.

## 3. Suite moves

When you move, rename, split, or remove a suite file, update this file and
`TESTS.md` in the same change.

## 4. Authoring patterns

Read [test harness architecture](../docs/architecture/test-harness.md). These archived plans give background:

- [test-suite-debloat-and-contract-consolidation.md](../docs/specs/archive/test-suite-debloat-and-contract-consolidation.md): debloat and contract consolidation. It builds on the two plans below.
- [decomposition plan](../docs/specs/archive/test-suite-decomposition-and-shared-fixtures.md)
- [reality-reset plan](../docs/specs/archive/test-suite-diet-and-fixture-hardening.md)

1. **Extend a capability**: Add a table row or a single harness mutation. Do not
   copy a 100-line test to flip one field.
2. **New contract**: Add a new descriptively named `#[test]` in the owning module.
   Drive the real seam through the existing harness.
3. **Split by domain cohesion, keep every test file `< 1,500` lines**:
   - Decompose multi-subsystem monoliths into focused domain submodules. A monolith has >= 1,500 lines
     and mixes unrelated contracts, such as `tests/mcp/context/` or
     `tests/mcp/tool_evolution/mcp_boundaries/`.
   - Decompose shared infrastructure (`tests/acdd/support.rs`) in the same way.
   - Do NOT mechanically chop a cohesive single-domain test file (e.g., 800–1,499 lines testing
     one tool or language surface).
   - Do NOT hide test assertions in harness helpers just to hit an arbitrary line count.
   - Keep every test file strictly `< 1,500` lines.
   - Keep `tests/commitment_integrity/*` under `< 500` lines. Its submodules are
     already organized by domain.
4. **New consumer**: Extend the existing harness once the production consumer
   exists. Prove the real connection. Do not mock both sides.
5. **Return a one-caller helper cleanly**: Compose shared primitives (`Workspace`,
   `sqlite::query_rows`, domain harness methods) directly in the test. Delete
   any one-off `*Observation` struct shell.

Treat ~50 lines per `#[test]` as a review prompt, not a reason to hide assertions
inside a 1-caller wrapper. Delete duplicates instead of extracting them into god-harnesses.

## 5. Benchmarking isolation

Place latency benchmarks and stress probes under `benchmarks/`.
`benchmarks/run_benchmarks.py` manages them.
