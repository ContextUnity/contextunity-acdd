---
id: STATE-005-fold-acdd-state-into-root-control-plane
title: "Symmetric consolidation of root src/ and crates/acdd-state/ into crates/acdd/ with pure virtual [workspace] root Cargo.toml and transitional glob retirement"
spec: contract
status: planned
track: state
binary: acdd
release: "v0.10"
supersedes: []
depends_on:
  - STATE-002-mcp-split-declarative-hooks-and-native-plugin
  - STATE-003-reactive-zero-daemon-core-and-child-runs
  - STATE-004-acp-harness-connector
  - CODE-001-standalone-acdd-code-extraction-and-linter-unification
  - GW-003-warm-code-epitaxy-memory-bus-and-webhooks
guidance:
  hitl: pro
owners:
  - Cargo.toml
  - Cargo.lock
  - acdd.yaml
  - crates/acdd-core/src/platform/telemetry/
  - crates/acdd/Cargo.toml
  - crates/acdd/AGENTS.md
  - crates/acdd/src/
  - crates/acdd/tests/
  - crates/acdd-state/Cargo.toml
  - crates/acdd-state/AGENTS.md
  - crates/acdd-state/src/
  - crates/acdd-state/tests/
  - src/
  - tests/
  - .acdd/lint/allow.yaml
  - .acdd/lint/settings.yaml
  - .acdd/lint/zones.yaml
  - .acdd/lint/rules.yaml
  - .acdd/lint/rules-state.yaml
  - .acdd/lint/rules-v010-migration.yaml
  - .acdd/workflows/default.yaml
  - .acdd/workflows/release.yaml
  - .github/workflows/ci.yml
  - .github/workflows/pages.yml
  - scripts/check-full-repo.sh
  - scripts/test-macos-ssh.sh
  - website/sync-docs.py
  - website/pages/gates_builtin_code_intro.md.in
  - website/pages/next_release.md.in
  - docs/adr/0001-crate-dag-and-layer-boundaries.md
  - docs/adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md
  - AGENTS.md
  - TESTS.md
  - ROADMAP.md
invariants:
  - 'INV-SIX-CRATE-CONTROL-PLANE: Once `STATE-002`, `STATE-003`, `STATE-004`, `CODE-001`, and `GW-003` complete, transitional root `src/` relocates into `crates/acdd/src/` and `crates/acdd-state/src/*` nests cohesively under `crates/acdd/src/state/` (keeping BOTH `crates/acdd/src/` at `11/15` and `crates/acdd/src/state/` at `11/15` under `wide_directory <= 15`), remaining root `tests/*` + `crates/acdd-state/tests/*` relocate into `crates/acdd/tests/`, `crates/acdd/Cargo.toml` defines `[lib]` + `[[bin]] acdd` (`doc = false`, default feature `store-sqlite = ["dep:rusqlite"]`, `test-support`, `failpoints`), and root `Cargo.toml` becomes a pure virtual `[workspace]` manifest (`default-members = ["crates/acdd"]`, zero `.rs` files at root) with exactly 6 symmetric crates under `crates/` (`acdd-core`, `acdd`, `acdd-code`, `acdd-cas`, `acdd-gw`, `acdd-ui`).'
  - 'INV-STATE-PURE-MACHINE: Relocated `crates/acdd/src/state/machine/` remains free of filesystem, process, network, and DB driver dependencies, while `crates/acdd/src/state/store/sqlite/` confines `rusqlite` behind `store-sqlite` (`INV-STATE-STORE-CONFINED`, `--no-default-features` compiling cleanly without `rusqlite`) as enforced by `.acdd/lint/{zones,rules,rules-state}.yaml` and `crates/acdd/tests/commitment_integrity/`.'
acceptance_criteria:
  - 'AC-1: GIVEN root `src/`, `crates/acdd-state/src/` (nested under `crates/acdd/src/state/`), remaining root `tests/*` (code-plane tests already moved to `crates/acdd-code/tests/` in `CODE-001`), and `crates/acdd-state/tests/*` relocated into `crates/acdd/{src,tests}/`, `crates/acdd/Cargo.toml` created (`[lib]` + `[[bin]] acdd`, `doc = false`, `store-sqlite`, `test-support`, `failpoints`), `crates/acdd-state/` removed, and root `Cargo.toml` converted to a pure virtual `[workspace]` manifest (`default-members = ["crates/acdd"]`, zero `.rs` files at root), WHEN `cargo test --package acdd --tests --features test-support,failpoints`, `cargo check --package acdd --no-default-features`, and `cargo tree -p acdd` run, THEN all control-plane and state integration tests execute and pass with non-zero counts, `--no-default-features` compiles with zero `rusqlite` types, and `acdd` carries zero `acdd-code` or `tree-sitter*` edges.'
  - 'AC-2: GIVEN updated `.acdd/lint/{allow,settings,zones,rules,rules-state,rules-v010-migration}.yaml` (`settings.yaml` `crates/acdd/tests/common`), `.acdd/workflows/{default,release}.yaml`, `.github/workflows/{ci,pages}.yml` (verifying `feature-cells` uses `-p acdd-code`, control-plane tests use `-p acdd --features test-support,failpoints`, and `cargo check -p acdd --no-default-features` stays CI-gated), `scripts/{check-full-repo,test-macos-ssh}.sh`, `website/{sync-docs.py,pages/gates_builtin_code_intro.md.in,pages/next_release.md.in}`, `acdd.yaml` (`roots: [crates]`), `crates/acdd/tests/commitment_integrity/{spec_boundaries.rs,state_boundaries/}`, `crates/acdd/tests/AGENTS.md`, `docs/adr/{0001,0018}-*.md`, `AGENTS.md`, `TESTS.md`, and `ROADMAP.md`, WHEN `acdd lint --categories all`, `acdd lint eval`, `cargo test --package acdd --test commitment_integrity --features test-support`, `acdd docs check`, `acdd validate`, and `./website/build.sh --check` run, THEN zero transitional `src/**`, `tests/**`, `crates/acdd-state/**`, `crates/acdd-index/**`, or `crates/acdd-lint/**` globs remain and all architectural fences pass with zero errors.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# STATE-005: Symmetric consolidation of root `src/` and `crates/acdd-state/` into `crates/acdd/` with pure virtual `[workspace]` root `Cargo.toml` and transitional glob retirement

`STATE-005` executes the final **Wave 5** symmetric control-plane consolidation ([ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md)) after every Wave 1–4 spec touching `src/`, `tests/`, or `crates/acdd-state/` (`STATE-001..004`, `CODE-001`, `GW-003`) has landed. Nesting the former `crates/acdd-state/src/*` modules cohesively under `crates/acdd/src/state/` keeps both `crates/acdd/src/` (`11/15`) and `crates/acdd/src/state/` (`11/15`) well below the `wide_directory <= 15` ceiling while producing a pure virtual `[workspace]` root `Cargo.toml` (zero `.rs` files at repository root) and six symmetric crates under `crates/`.

## Quantified Baseline and Target

| Surface | Pre-Fold Baseline (Post Wave 4) | `STATE-005` Target |
|---|---|---|
| Workspace layout & crate count | `7` crates (`src/` at root + separate `crates/acdd-state`) | **Pure virtual `[workspace]` root `Cargo.toml` (0 root `.rs` files, `default-members = ["crates/acdd"]`) + `6` symmetric crates under `crates/`** (`acdd-core`, `acdd`, `acdd-code`, `acdd-cas`, `acdd-gw`, `acdd-ui`) |
| Control-plane source & test location | Root `src/` + `tests/` and `crates/acdd-state/{src,tests}/` | **`crates/acdd/src/` (`11/15`) + `crates/acdd/src/state/` (`11/15`)** + **`crates/acdd/tests/`** (`crates/acdd/Cargo.toml` with `doc = false` on `[[bin]] acdd`, `store-sqlite`, `test-support`, `failpoints`); `src/`, `tests/`, and `crates/acdd-state/` removed |
| Transitional lint/workflow/CI globs | Double globs (`src/**`, `tests/**`, `crates/acdd-state/**`, `crates/acdd-index/**`) across `.acdd/lint/`, `.acdd/workflows/`, `.github/workflows/`, `scripts/`, `website/sync-docs.py`, `acdd.yaml`, `commitment_integrity` | **Single canonical symmetric globs** (`crates/acdd/src/**`, `crates/acdd/src/state/**`, `crates/acdd/tests/**`, `roots: [crates]`) |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0001](../../adr/0001-crate-dag-and-layer-boundaries.md) | Updated to document the final 6-crate pure virtual workspace DAG (`crates/acdd` owning `state/` machine, workflow engine, usecases, runner, feature-gated `store-sqlite`, ACP client, and CLI/MCP surfaces directly). |
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | Enforces `INV-SIX-CRATE-CONTROL-PLANE` without breaking `INV-STATE-PURE-MACHINE` (`crates/acdd/src/state/machine/`), `INV-STATE-STORE-CONFINED` (`crates/acdd/src/state/store/sqlite/` behind `store-sqlite`), or `wide_directory <= 15`. |

## Tasks in this milestone

### task: consolidate-control-plane-into-crates-acdd

```yaml
task_ref: consolidate-control-plane-into-crates-acdd
target: "Relocate root src/ into crates/acdd/src/ and crates/acdd-state/src/* under crates/acdd/src/state/ (keeping both <= 15 under wide_directory), relocate remaining root tests/* (incl. tests/AGENTS.md -> crates/acdd/tests/AGENTS.md) and crates/acdd-state/tests/* into crates/acdd/tests/, create crates/acdd/Cargo.toml ([lib] + [[bin]] acdd with doc = false and store-sqlite/test-support/failpoints features), convert root Cargo.toml into a pure virtual [workspace] manifest (default-members = [\"crates/acdd\"], zero root .rs files), unify StateMetricsSnapshot single-struct re-export across crates/acdd-core/src/platform/telemetry/ and crates/acdd/src/state/observability/, and eliminate the final 3 deferred host anyhow::bail! sites (crates/acdd/src/{state_bridge/worktree_db.rs,state_bridge/lint_domain/check.rs,cli/dispatch_state/lifecycle.rs}) so ARCH-V010-HOST-NO-STRING-ERROR-BAIL reaches 0"
max_net_loc: 460
contract_revision: 3
depends_on: []
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-core/src/platform/telemetry/
  - crates/acdd/Cargo.toml
  - crates/acdd/AGENTS.md
  - crates/acdd/src/
  - crates/acdd/tests/
  - crates/acdd-state/Cargo.toml
  - crates/acdd-state/AGENTS.md
  - crates/acdd-state/src/
  - crates/acdd-state/tests/
  - src/
  - tests/
invariants:
  - 'INV-SIX-CRATE-CONTROL-PLANE: `crates/acdd` symmetrically owns all control-plane modules (`src/` `11/15` + `src/state/` `11/15`) and integration tests (`[lib]` + `[[bin]] acdd`, `doc = false`, `store-sqlite = ["dep:rusqlite"]`, `test-support`, `failpoints`), root `Cargo.toml` is a pure virtual `[workspace]` manifest with `default-members = ["crates/acdd"]`, and `Cargo.lock` stays locked and consistent.'
acceptance_criteria:
  - 'AC-1: Root `src/`, root `tests/`, and `crates/acdd-state/` are removed; `cargo test --package acdd --tests --features test-support,failpoints` runs and passes all suites; `cargo check --package acdd --no-default-features` compiles with zero `rusqlite` types; and `cargo tree -p acdd` contains zero `acdd-code` or `tree-sitter*` dependencies.'
status: planned
subtasks:
  - subtask_ref: relocate-root-and-state-into-crates-acdd
    title: "Move root src/ into crates/acdd/src/, nest crates/acdd-state/src/* under crates/acdd/src/state/, merge src/AGENTS.md + crates/acdd-state/AGENTS.md into crates/acdd/AGENTS.md, and move remaining root tests/* + crates/acdd-state/tests/* into crates/acdd/tests/"
  - subtask_ref: create-crates-acdd-manifest-and-virtual-root
    title: "Create crates/acdd/Cargo.toml (doc = false, store-sqlite/test-support/failpoints features), convert root Cargo.toml to a pure virtual [workspace] with default-members = [\"crates/acdd\"], and rewire imports/Cargo.lock"
```

### task: retire-transitional-zones-fences-and-workflow-patterns

```yaml
task_ref: retire-transitional-zones-fences-and-workflow-patterns
target: "Retire transitional src/**, tests/**, crates/acdd-state/**, crates/acdd-index/**, and crates/acdd-lint/** globs across acdd.yaml, .acdd/lint/{allow,settings,zones,rules,rules-state,rules-v010-migration}.yaml (updating settings.yaml tests/common -> crates/acdd/tests/common and promoting/retiring zero-violation ARCH-V010-* rules), .acdd/workflows/{default,release}.yaml (retiring transitional scope_args/protected_paths globs), .github/workflows/{ci,pages}.yml (keeping feature-cells on -p acdd-code and gating cargo check -p acdd --no-default-features), scripts/{check-full-repo,test-macos-ssh}.sh, website/{sync-docs.py,pages/gates_builtin_code_intro.md.in,pages/next_release.md.in}, and crates/acdd/tests/commitment_integrity/{spec_boundaries.rs,state_boundaries/}, and update ADR-0001, ADR-0018 (fixing Wave 5 STATE-005 and GW-003 warm --gw wave notes), AGENTS.md (pointing to crates/acdd/tests/AGENTS.md), TESTS.md, and ROADMAP.md"
max_net_loc: 460
contract_revision: 4
depends_on:
  - consolidate-control-plane-into-crates-acdd
tags:
  - default
scope:
  - acdd.yaml
  - .acdd/lint/allow.yaml
  - .acdd/lint/settings.yaml
  - .acdd/lint/zones.yaml
  - .acdd/lint/rules.yaml
  - .acdd/lint/rules-state.yaml
  - .acdd/lint/rules-v010-migration.yaml
  - .acdd/workflows/default.yaml
  - .acdd/workflows/release.yaml
  - .github/workflows/ci.yml
  - .github/workflows/pages.yml
  - scripts/check-full-repo.sh
  - scripts/test-macos-ssh.sh
  - website/sync-docs.py
  - website/pages/gates_builtin_code_intro.md.in
  - website/pages/next_release.md.in
  - crates/acdd/tests/commitment_integrity/spec_boundaries.rs
  - crates/acdd/tests/commitment_integrity/state_boundaries/
  - docs/adr/0001-crate-dag-and-layer-boundaries.md
  - docs/adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md
  - AGENTS.md
  - TESTS.md
  - ROADMAP.md
invariants:
  - 'INV-STATE-PURE-MACHINE: `.acdd/lint/` rules, CI/Pages workflows, `website/sync-docs.py`, verification scripts, and `commitment_integrity` fences enforce pure-machine (`crates/acdd/src/state/machine/`), driver-confined (`crates/acdd/src/state/store/sqlite/`), and zero-`rusqlite` `gw`/`ui` boundaries with zero transitional globs.'
acceptance_criteria:
  - 'AC-2: `acdd lint --categories all`, `acdd lint eval`, `cargo test --package acdd --test commitment_integrity --features test-support`, `acdd docs check`, `acdd validate`, and `./website/build.sh --check` pass with zero errors and zero leftover `src/**`, `tests/**`, `crates/acdd-state/**`, or `crates/acdd-index/**` transitional globs.'
status: planned
subtasks:
  - subtask_ref: tighten-lint-zones-fences-ci-and-scripts
    title: "Retire transitional globs from acdd.yaml (roots: [crates]), .acdd/lint/{zones,rules,rules-state,rules-v010-migration}.yaml, .acdd/workflows/{default,release}.yaml, .github/workflows/{ci,pages}.yml, scripts/, website/sync-docs.py, and commitment_integrity/{spec_boundaries.rs,state_boundaries/}"
  - subtask_ref: update-adrs-agents-tests-and-roadmap
    title: "Update docs/adr/{0001,0018}-*.md, AGENTS.md, TESTS.md, and ROADMAP.md for the pure virtual 6-crate workspace"
```
