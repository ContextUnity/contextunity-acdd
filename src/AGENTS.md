---
title: "Source Code Architecture — Router and Operational Guards"
doc_type: guide
---

# Source Code Architecture — Router and Operational Guards

Read [root instructions](../AGENTS.md), [ADR 0001](../docs/adr/0001-crate-dag-and-layer-boundaries.md), [ADR 0003](../docs/adr/0003-unified-profile-graph-and-state-machine.md), [modularity](../docs/architecture/modularity.md), [performance](../docs/architecture/performance.md), and [cross-platform](../docs/architecture/cross-platform.md) for canonical invariants (`INV-*`) and live `acdd-rule` boundaries.

## Layer Topology & Crate Routers

```text
  src/cli (clap) ─────────┐
  src/mcp (17 static      ├──► src/state_bridge (WorkspaceServices, CodeDomainProvider, DocsDomainProvider)
       + plugin tools)    │        │                          │
  src/format              │        ▼                          ▼
  src/engine (guide, init)└──► crates/acdd-state          crates/acdd-index
                                   │                          │
                                   └──────────┬───────────────┘
                                              ▼
                       crates/acdd-lint (via acdd-index)
                                              │
                                              ▼
                                 crates/acdd-core (incl. spec/)
```

- [`crates/acdd-core/AGENTS.md`](../crates/acdd-core/AGENTS.md): Leaf contracts (`config`, `errors` with canonical `AcddError`, `path_policy`, `ports`, `fs`, `git`, `lock`, `sys`, `format`, `subsystems` with `SubsystemPreset`, `telemetry`, and `spec/` covering `frontmatter`, `SpecDocument`, `draft`, `discovery`, static `deps`, `validate`, `roadmap/`, and narrowed `SpecRuntimeOverlay` role ports).
- [`crates/acdd-lint/AGENTS.md`](../crates/acdd-lint/AGENTS.md): Lint contracts and configuration (rule, selector, settings, allow file, `.acdd/lint` loading, `acdd-rule` validation, position scanner). It depends only on `acdd-core`.
- [`crates/acdd-index/AGENTS.md`](../crates/acdd-index/AGENTS.md):
  - AST extraction and search (`ast/`), language profiles/manifests, and linker.
  - `pipeline/` (`CodeMapStore`), `reader/` (`acdd_read_tool`), and `docs/mod.rs` (`acdd_core::spec::frontmatter`; link checks live in `acdd_core::markdown` and pure file walks live in `acdd_core::fs::walk`).
  - Merkle commitments and `db/` (`CodeMapReader`, `LockedCodeMapSession`, `IndexError`, `lint`, `reader`, `symbols`, `traversal`, `writer`, `analyze`).
- [`crates/acdd-state/AGENTS.md`](../crates/acdd-state/AGENTS.md): `WorkflowDef` / `ResolvedWorkflow` (`v2`, `workflow/`), pure `machine/`, `validate`, `usecases/`, `store/`, `git_ops/`, `runner/`, `context/`, and `harness`.
- `src/state_bridge`: Host `WorkspaceServices` composition root (`services.rs`).
  - It owns `CodeDomainProvider` (`code.seam`, `code.signature_scope`, `code.symbols`, `code.tests`, `code.external_callers`), `LintDomainProvider` (`lint.lint`, `lint.edit_pulse`), and `DocsDomainProvider`.
  - Never import `src/state_bridge` from `src/engine/` or `crates/*`.
- `src/engine`, `src/format`, `src/mcp`, `src/cli`:
  - Host `guide` and `init` (`src/engine/`) and shared Markdown/JSON formatting.
  - `17` static + plugin MCP server. `preset: spec` exposes `get_doc`, `acdd_search`, `acdd_read`, `acdd_guide`.
  - Flat CLI (`acdd lint`, `--workflow`, `--rebind-workflow`, `--spec`, `acdd draft <spec>`).
- Production code in `src/` is SQLite- and parser-free (`ARCH-HOST-SQLITE-CONFINED`, `ARCH-HOST-PARSER-FREE`).

## Operational Rules

- **Canonical single owners (`INV-SINGLE-OWNER`, `INV-GIT-SINGLE-OWNER`)**:
  - Search `acdd_core`, `acdd_index`, `acdd_state`, and `src/` before you author helpers.
  - Route all Git subprocesses through `acdd_core::git`.
  - Route all validation through `acdd_state::{validate, usecases::deps}`.
- **Live worktree reads & seam reachability (`INV-SINGLE-OWNER`)**:
  - `code_domain` reads and parses live worktree files only through `acdd_index::db::LiveSourceOverlay` (confined, size-capped, sensitive-path-checked, digest-bound).
  - `code_domain` walks seams only through `acdd_index::db::traversal::evaluate_seam_reachability`.
  - Never use raw `std::fs` reads or a host-side BFS.
- **Module layout & `build.rs`**: Use directory modules (`<name>/mod.rs` + sibling submodules) when responsibilities diverge. Keep `#[path = "..."]` strictly for `crates/acdd-index/build.rs` generated registrations (`OUT_DIR/language_profiles.rs`).
- **De-monomorphization & determinism**: Pass `&dyn StateBackend`, `&mut dyn std::io::Write`, `&Adapter`, and `&Path`/`&str` to non-generic inner functions. Sort directory entries and map keys (`BTreeMap`/`BTreeSet`) before ID assignment or commitment hashing.
- **Zero shims, clones, or mirror DTOs (`INV-SURFACE-COMPATIBILITY`, `INV-NO-DEAD-CODE-SHIMS`)**: Keep active CLI/MCP wire, DTO, and `ErrorCode` contracts intact. Do not add these items:
  - `#![allow(dead_code, unused_imports)]`.
  - `src/core/*`/`src/db/*` proxy shims.
  - Unused or test-only `pub`/`pub use` compat shims across internal workspace crates.
  - `Mcp*` clone structs or duplicate `ClaimResp` Markdown renderers.
  - `>= 5`-line clones, `phantom_tested`, `dead_tails`, `dangling_calls`, and `unused_public_api` violations.
- **No silenced lints (`INV-NO-SILENCED-LINTS`)**:
  - `[workspace.lints.clippy]` in `Cargo.toml` applies to every crate and target. It denies `allow_attributes`, `allow_attributes_without_reason`, the `cast_possible_truncation` / `cast_possible_wrap` / `cast_sign_loss` casts, `let_underscore_must_use`, `unused_self`, `unnecessary_wraps`, `wildcard_imports`, and the struct/fn-params excessive-bools lints.
  - **Rule**: Fix the finding (`TryFrom`, propagated or handled results, enums or options structs, named imports, plain return types). Never write `#[allow]`.
  - **Exception**: Use `#[expect(<lint>, reason = "...")]` on the narrowest item or statement only when the behavior is intended (best-effort cleanup or telemetry, `Drop`, independent CLI/MCP wire flags).
  - **Rule**: Delete unused parameters and values. Do not use `let _ = x;` or `_` prefixes.
  - **Exception**: Trait impls, externally fixed callbacks, and `cfg`-gated platform or feature stubs.
  - See [CONTRIBUTING.md](../CONTRIBUTING.md#quality-and-verification-standards).
- **Complexity escalation**: Escalate via `acdd_blackboard` (`topic: decisions` / `--action escalate`) before you add a new subsystem or exceed `~80-100` net production LOC for a defect fix.

## Verification

Run scoped task proof + strict Clippy during iteration ([TESTS.md](../TESTS.md)). Verify `acdd lint`:

```bash
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --test commitment_integrity
cargo run -q -- lint
```
