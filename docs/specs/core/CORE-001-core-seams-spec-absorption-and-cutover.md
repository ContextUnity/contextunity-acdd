---
id: CORE-001-core-seams-spec-absorption-and-cutover
title: "Leaf acdd-core pure-Rust seams, workspace parallel scaffolding, CLI family split, acdd-spec absorption, and package rename to acdd"
spec: contract
status: planned
track: core
binary: acdd-core
release: "v0.10"
supersedes: []
depends_on: []
guidance:
  hitl: pro
owners:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-core/
  - crates/acdd-cas/
  - crates/acdd-gw/
  - crates/acdd-ui/
  - crates/acdd-spec/
  - crates/acdd-index/
  - crates/acdd-state/
  - src/
  - tests/
  - docs/
  - scripts/
  - .acdd/lint/
  - .acdd/workflows/
  - .github/workflows/ci.yml
  - install.sh
  - INSTALL.md
  - AGENTS.md
invariants:
  - 'INV-CORE-LEAF: `crates/acdd-core` remains a zero-C-source, zero-SQLite, zero-Tree-sitter, zero-async, zero-`anyhow` pure-Rust leaf split into pure `core_pure` (vocabulary, `DiagCode`, `DepTaskTarget`, `DomainProvider` returning `Result<_, AcddError>`, pure `acdd_core::spec` models) and confined `core_host` (`fs/`, `git/` returning typed `GitError`, `platform/`, `config/loader`), while staying within `wide_directory <= 15` (`crates/acdd-core/src/` has 15 top-level entries after absorbing `spec/`).'
  - 'INV-WORKSPACE-NO-SELF-DEV-CYCLE: No workspace crate declares a cyclic `path = "."` self `dev-dependency`; shared test harnesses activate strictly via `required-features = ["test-support"]` with explicit `--features test-support` / `--all-features` wiring in CI, workflows, and verification scripts so no integration test is silently skipped.'
  - 'INV-CORE-PORTS-MODULAR: `crates/acdd-core/src/ports/`, `config/`, and `spec/` decompose along cohesive domain seams below configured file-size ceilings (`<= 600` prod LOC) with zero producer-only dead `pub` APIs (`dead_tails.unused_public_api` = 0).'
acceptance_criteria:
  - 'AC-1: GIVEN pre-scaffolded `crates/acdd-{cas,gw,ui}` (`--version` via `std::env::args()`, frozen `Cargo.lock` external dependencies with zero `rusqlite` in `gw`/`ui`, Linux `cfg(target_os = "linux")` tray dependencies, `ignore`/`walkdir` for pure `acdd-core` walk), dual-glob `.acdd/lint/zones.yaml` (pre-declaring target `crates/acdd/{src,tests}/**`, `crates/acdd-code/src/{store,spectrum}/**`, `ports/wire/**`, and `contracts/guard/**` alongside transitional globs), updated `.acdd/lint/rules.yaml` (`ARCH-CLAP-SINGLE-OWNER`, `ARCH-SUBPROCESS-CONFINED`, `ARCH-WALK-SINGLE-OWNER`, `ARCH-READ-DIR-WALK-SINGLE-OWNER`), per-organ `.acdd/lint/rules-{code,state,cas,gw,ui}.yaml`, and data-driven `install.sh` / scripts / `spec_boundaries.rs`, WHEN `acdd validate`, `cargo metadata --locked`, and `cargo test --test commitment_integrity` run, THEN all workspace crates compile cleanly with 0 validation errors.'
  - 'AC-2: GIVEN pure-Rust `.gitignore`/walk/sensitive-path/Markdown-link helpers in `acdd-core` (`fs/` + `markdown.rs`), split `src/cli/commands/` preserving all existing CLI parsing parity with git-style sibling binary delegation (`SIBLING_BINARY_MISSING`) and `acdd roadmap --current`, modular `ports/` (zero `RETIRED_MCP_TOOLS`), and split `config/` (`state_store` URI defaulting to `sqlite://...` with `state_db`, `DEBUG`, and `SpecConfig.path` compatibility plus `ACDD_STATE_STORE_URL` env override) + `ResolvedSubsystems(u16)`, WHEN pure walk/link checks (`walk.rs`, `specs_digest.rs`, `spec_collection.rs`, `docs_domain/mod.rs`, `docs_check.rs`) execute, THEN they import zero `acdd_index::scanner` or `acdd_index::docs::links` symbols and compile skip-globs once outside the walk loop (remaining `CodeMapReader`/`LintConfig`/`SymbolSelector` decoupling in `docs_domain` completes under `CODE-001`).'
  - 'AC-3: GIVEN absorption of `crates/acdd-spec` into `crates/acdd-core/src/spec/` (updating `zones.yaml`, `rules.yaml`, `ADR 0001`, and `spec_boundaries.rs`), cross-crate `anyhow` removal & typed `DomainProvider`/`DepTaskTarget`/`GitError` migration, split `spec/deps/` and `spec/roadmap/`, removal of cyclic self `dev-dependencies` (with `--features test-support` wired in scripts/workflows/CI), and transitional root package rename to `acdd` (`doc = false` on `[[bin]] acdd` preserving `contextunity-acdd` release assets), WHEN `cargo test --test commitment_integrity`, `acdd lint --categories all`, `acdd docs check`, and `acdd validate` run, THEN all checks pass with 0 errors.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# CORE-001: Leaf `acdd-core` pure-Rust seams, workspace parallel scaffolding, CLI family split, `acdd-spec` absorption, and package rename to `acdd`

`CORE-001` establishes the Wave 0 pure-Rust leaf foundation and parallel-safety scaffold ([ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md), [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md), [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md)) so downstream `CODE`, `STATE`, `CAS`, `SEC`, `GW`, and `UI` tracks execute concurrently without `Cargo.toml`, `zones.yaml`, `rules*.yaml`, `src/cli/`, or `install.sh` collisions.

## Quantified Baseline and Target

| Surface | Baseline | Target after `CORE-001` |
|---|---|---|
| Workspace crates & `Cargo.lock` churn | 5 pre-cutover crates (`acdd-core`, `acdd-spec`, `acdd-lint`, `acdd-index`, `acdd-state`, `.`); 9 downstream specs mutate `Cargo.toml` / `Cargo.lock` | `crates/acdd-{cas,gw,ui}` pre-scaffolded (`--version`), `Cargo.lock` stabilized in Wave 0, and `crates/acdd-spec` absorbed into `crates/acdd-core/src/spec/` (`-1` intermediate crate, `crates/acdd-core/src/` at `15/15`) |
| Root `src/` pure-FS walk & Markdown link coupling | `5` host files import `acdd_index::scanner` or `acdd_index::docs::links` (`docs_domain/{mod,walk}.rs`, `spec_collection.rs`, `specs_digest.rs`, `docs_check.rs`) | `0` `acdd_index::scanner` / `acdd_index::docs::links` imports (routed through `acdd-core`, with precompiled skip-globs in `specs_digest.rs`; remaining `CodeMapReader`/`LintConfig`/`SymbolSelector` decoupling finishes in `CODE-001`) |
| Oversized monoliths (`src/cli/`, `acdd-core`, `acdd-spec`) | `ports/mod.rs` (`1,492` LOC), `src/cli/mod.rs` (`1,113` LOC), `config/schema.rs` (`1,043` LOC), `deps.rs` (`998` LOC), `src/cli/args.rs` (`986` LOC), `roadmap/render.rs` (`862` LOC) | All decomposed modules `<= 600` prod LOC along cohesive domain seams; `crates/acdd-core` free of `anyhow` (`0` hits) |
| Cyclic self `dev-dependencies` & root package name | Root + `acdd-state` declare `path = "."` self `dev-dependencies`; root package is `contextunity-acdd` | `0` cyclic self `dev-dependencies` (with `--features test-support` wired in scripts/workflows/CI); root package builds as `acdd` (`doc = false` on bin `acdd`) with `contextunity-acdd` release assets preserved |

## Consumer-First Seam Ownership (Zero `unused_public_api`)

To satisfy `dead_tails.unused_public_api` and `arch.design_depth.over_wide_visibility` (`severity: error`), `CORE-001` does **not** add producer-only `pub` types without a live cross-crate caller in Wave 0. Those seams land alongside their first real production consumers:

- `clone_or_copy_confined` (`crates/acdd-core/src/fs/cow.rs`) -> `CAS-001` (`CODE-002` consumes `clone_or_copy_confined` in Wave 2 via dependency on `CAS-001`), while `CasDigest` lives inside `crates/acdd-cas/src/` (keeping `crates/acdd-core/src/contracts/` owned solely by `SEC-001` in Wave 1).
- `CodeRequest` / `CodeResponse` closed RPC enums, integer `ENGINE_SCHEMA_VERSION`, `PersistedAdapterPolicy` (`policy()`), and `Adapter.{milestones,plans}` cleanup -> `CODE-001`.
- `SymbolKeyHash` / `OverlayGen` -> `CODE-002`.
- `ClaimRev` / `WriteSeq`, `StateNotifier`, and JSON snapshot / active-claim DTOs -> `STATE-001` (`crates/acdd-state/src/observability/`) / `STATE-002` / `STATE-003`.
- `TaintClass` / `GuardVerdict` / `GuardEffect` (`crates/acdd-core/src/contracts/guard/`) -> `SEC-001`.
- L4 binary `wire/` framing (`crates/acdd-core/src/ports/wire/`) -> `GW-001`.

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | `acdd-core` absorbs `acdd-spec` as `acdd_core::spec`, remains pure Rust (zero compiled C, zero SQLite, zero async, zero Tree-sitter), removes cyclic self `dev-dependencies`, pre-scaffolds `crates/acdd-{cas,gw,ui}` (with zero `rusqlite` in `gw`/`ui`), pre-declares `crates/acdd/{src,tests}/**` target globs alongside transitional globs (leaving `src/` unmoved through Waves 1–3), and renames the transitional root package to `acdd` (`doc = false` on `[[bin]] acdd`, retaining `contextunity-acdd` release assets) ready for `STATE-005` virtual-workspace consolidation into `crates/acdd/`. |
| [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md) | Freezes CoW syscall dependencies (`rustix`/`libc`) in `Cargo.lock` so `CAS-001` lands `acdd_core::fs::clone_or_copy_confined` without lockfile churn. |
| [ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md) | Reserves `crates/acdd-core/src/ports/wire/**` (owned by `GW-001`) and `crates/acdd-core/src/contracts/guard/**` (owned by `SEC-001`) inside `core_pure` in `zones.yaml` so `crates/acdd-core/src/` never exceeds `wide_directory <= 15`. |
| [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md) | `docs/specs/` organ collections validate cleanly through `acdd_core::spec`, and `install.sh` / verification scripts handle all five UNIX binaries via data-driven iteration. |

## Tasks in this milestone

### task: workspace-scaffold-and-parallel-seams

```yaml
task_ref: workspace-scaffold-and-parallel-seams
target: "Pre-create compilable crates/acdd-{cas,gw,ui} (--version via std::env::args, incl. lib.rs for all three) with frozen Cargo.lock external deps (zero rusqlite in gw/ui; pre-declare default feature store-sqlite = [\"dep:rusqlite\"] in crates/acdd-state/Cargo.toml so STATE-001 needs zero Cargo.toml/Cargo.lock edits in Wave 1; ignore/walkdir/pulldown-cmark + CoW rustix/libc for acdd-core; acdd-core/blake3/zstd/clap/serde/serde_json + dev tempfile for acdd-cas; acdd-core/acdd-cas/clap/serde/serde_json/serde_yaml/blake3/zstd/snow/axum/keyring/subtle/zeroize/rand/hmac/reqwest/rmcp/tokio-stream/sha2/hex/libc + tokio rt-multi-thread/macros/sync/signal/fs/net/time/io-util/process + Linux-cfg landlock + dev tempfile for acdd-gw; acdd-core/clap/serde/serde_json/ratatui/crossterm/axum/axum-server(tls-rustls)/tokio-stream/snow/qrcode/p256/pure-rust-web-push(no-openssl)/reqwest/rustls/tokio-rustls/rustls-pemfile/rand/subtle/zeroize/sha2/hex/base64 + tokio rt-multi-thread/macros/sync/signal/net/time/io-util/process + Linux-cfg ksni/notify-rust + dev tempfile for acdd-ui; agent-client-protocol + tokio process/io-util/time for root acdd), pre-declare crates/acdd/{src,tests}/** (incl. crates/acdd/src/state/**), crates/acdd-code/src/{store,spectrum}/**, ports/wire/**, contracts/guard/**, and src/acp/** in zones.yaml/default.yaml/spec_boundaries.rs + docs/adr/0001 (admitting pure-Rust pulldown-cmark in acdd-core), update rules.yaml allowlists (ARCH-CLAP-SINGLE-OWNER explicitly listing src/cli/**, crates/acdd/src/cli/**, crates/acdd-{code,cas,gw,ui}/src/cli/**, ARCH-RMCP-SINGLE-OWNER incl. crates/acdd/src/mcp/** and crates/acdd-gw/src/ingress/http_mcp.rs, ARCH-SUBPROCESS-CONFINED incl. delegate.rs, code_domain, src/acp, acdd-ui/src/client, and acdd-gw/{sandbox,exec,tool,service,daemon}, ARCH-UNSAFE-CONFINED incl. acdd-gw/{sandbox,keyring,exec,service,net/peercred.rs}, ARCH-WALK-SINGLE-OWNER, ARCH-READ-DIR-WALK-SINGLE-OWNER), add per-organ lint rules, data-driven install/scripts, and per-binary CLI docs stubs"
max_net_loc: 460
contract_revision: 3
depends_on: []
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-core/Cargo.toml
  - crates/acdd-state/Cargo.toml
  - crates/acdd-cas/Cargo.toml
  - crates/acdd-cas/AGENTS.md
  - crates/acdd-cas/src/lib.rs
  - crates/acdd-cas/src/main.rs
  - crates/acdd-gw/Cargo.toml
  - crates/acdd-gw/AGENTS.md
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/main.rs
  - crates/acdd-ui/Cargo.toml
  - crates/acdd-ui/AGENTS.md
  - crates/acdd-ui/src/lib.rs
  - crates/acdd-ui/src/main.rs
  - .acdd/lint/zones.yaml
  - .acdd/lint/rules.yaml
  - .acdd/lint/rules-code.yaml
  - .acdd/lint/rules-state.yaml
  - .acdd/lint/rules-cas.yaml
  - .acdd/lint/rules-gw.yaml
  - .acdd/lint/rules-ui.yaml
  - .acdd/workflows/default.yaml
  - .acdd/workflows/code-engine.yaml
  - install.sh
  - scripts/check-full-repo.sh
  - scripts/test-macos-ssh.sh
  - scripts/verify-live-corpus.sh
  - tests/commitment_integrity/spec_boundaries.rs
  - docs/adr/0001-crate-dag-and-layer-boundaries.md
  - docs/reference/cli.md
  - docs/reference/cli-acdd-code.md
  - docs/reference/cli-acdd-cas.md
  - docs/reference/cli-acdd-gw.md
  - docs/reference/cli-acdd-ui.md
invariants:
  - 'INV-CORE-LEAF: `crates/acdd-core/Cargo.toml` admits only pure-Rust leaf dependencies (`ignore`/`walkdir`/`pulldown-cmark` for pure walking & Markdown links, and `rustix`/`libc` strictly for confined CoW reflinks); `crates/acdd-gw` and `crates/acdd-ui` declare zero `rusqlite` or SQL dependencies; `.acdd/lint/rules.yaml` pre-admits pure-FS walking in `crates/acdd-core/src/fs/**`, sibling delegation in `src/cli/commands/delegate.rs`, and sibling binary `cli/**` owners under `ARCH-CLAP-SINGLE-OWNER`; and `.acdd/lint/rules-*.yaml` enforces leaf, DAG, `INV-STATE-STORE-CONFINED`, and zero-`rusqlite` `gw`/`ui` boundary checks.'
acceptance_criteria:
  - 'AC-1: `crates/acdd-{cas,gw,ui}` compile with live `--version` binaries + `lib.rs` (zero `todo!` placeholders, zero `clap` usage until their organ specs) and frozen `Cargo.lock` external dependencies (`ignore`/`walkdir`/`pulldown-cmark` in `acdd-core`, `blake3`/`zstd`/`clap`/`serde`/`serde_json` + dev `tempfile` for `acdd-cas`, `acdd-cas`/`clap`/`serde`/`serde_json`/`serde_yaml`/`blake3`/`zstd`/`snow`/`axum`/`keyring`/`subtle`/`zeroize`/`rand`/`hmac`/`reqwest`/`rmcp`/`tokio-stream`/`sha2`/`hex`/`libc` + `tokio/{rt-multi-thread,macros,sync,signal,fs,net,time,io-util,process}` + Linux-cfg `landlock` + dev `tempfile` for `acdd-gw`, `clap`/`serde`/`serde_json`/`ratatui`/`crossterm`/`axum`/`axum-server(tls-rustls)`/`tokio-stream`/`snow`/`qrcode`/`p256`/pure-Rust Web Push (zero OpenSSL)/`reqwest`/`rustls`/`tokio-rustls`/`rustls-pemfile`/`rand`/`subtle`/`zeroize`/`sha2`/`hex`/`base64` + `tokio/{rt-multi-thread,macros,sync,signal,net,time,io-util,process}` + Linux-cfg `ksni`/`notify-rust` + dev `tempfile` for `acdd-ui`, `agent-client-protocol` + `tokio/{process,io-util,time}` for `acdd`, zero `rusqlite` in `gw`/`ui`); `zones.yaml` and `default.yaml` pre-declare `crates/acdd/{src,tests}/**` (incl. `crates/acdd/src/state/**`), `crates/acdd-code/src/{store,spectrum}/**`, `crates/acdd-core/src/ports/wire/**`, `crates/acdd-core/src/contracts/guard/**`, and `src/acp/**` alongside transitional globs; `.acdd/lint/rules.yaml` admits `crates/acdd-core/src/fs/**` in walk rules, `src/cli/commands/delegate.rs`, `src/state_bridge/code_domain/**`, `src/acp/**`, `crates/acdd/src/acp/**`, `crates/acdd-ui/src/client/**`, and `crates/acdd-gw/src/{sandbox,exec,tool,service,daemon}/**` in `ARCH-SUBPROCESS-CONFINED`, `crates/acdd-gw/src/{sandbox,keyring,exec,service}/**` + `crates/acdd-gw/src/net/peercred.rs` in `ARCH-UNSAFE-CONFINED`, `crates/acdd/src/mcp/**` + `crates/acdd-gw/src/ingress/http_mcp.rs` in `ARCH-RMCP-SINGLE-OWNER`, and explicit `src/cli/**`, `crates/acdd/src/cli/**`, `crates/acdd-{code,cas,gw,ui}/src/cli/**` in `ARCH-CLAP-SINGLE-OWNER`; per-organ `rules-{code,state,cas,gw,ui}.yaml` forbid `rusqlite` in `gw`/`ui` and confine state DB drivers to `store/<driver>/**`; `install.sh` (including macOS `codesign --force -s -` across all 5 binaries), `check-full-repo.sh`, `test-macos-ssh.sh`, `verify-live-corpus.sh`, `docs/adr/0001`, and `spec_boundaries.rs` execute cleanly; and `cli.md` links all four per-binary stubs.'
status: planned
subtasks:
  - subtask_ref: scaffold-member-crates-and-frozen-lock
    title: "Add compilable crates/acdd-{cas,gw,ui} (--version) with initial crate AGENTS.md routers, freeze external workspace deps (zero rusqlite in gw/ui, Linux-cfg tray deps, ignore/walkdir & rustix/libc) in Cargo.toml / Cargo.lock, and add per-binary CLI doc stubs"
  - subtask_ref: dual-glob-zones-organ-rules-and-scripts
    title: "Update zones.yaml, rules.yaml allowlists, default.yaml, and spec_boundaries.rs; author rules-{code,state,cas,gw,ui}.yaml; and update install.sh (with macOS ad-hoc codesign for all 5 binaries) and scripts"
```

### task: cli-command-family-split-and-sibling-delegation

```yaml
task_ref: cli-command-family-split-and-sibling-delegation
target: "Split src/cli/mod.rs (1113 LOC) and fold src/cli/args.rs (986 LOC) into src/cli/commands/ families (keeping src/cli/ <= 14 entries) using #[command(flatten)] State(state::StateCommand) + state::dispatch(cmd) in src/cli/commands/mod.rs and src/cli/mod.rs (so Wave 2 STATE-003 can add tick/event/approve/reject inside src/cli/commands/state/ without touching commands/mod.rs owned by STATE-002), preserving 100% existing CLI parsing parity (keeping --regenerate-allow, --adapter, and Snapshot --delete intact), wire --current (RoadmapReq.current_only = true) in src/cli/dispatch_state/lifecycle.rs, add typed ErrorCode::{SiblingBinaryMissing, GuardIsolationUnavailable, CodeProviderVersionSkew, AmbiguousSelector} in crates/acdd-core/src/errors.rs, and add a git-style sibling binary delegation table in src/cli/commands/delegate.rs"
max_net_loc: 380
contract_revision: 2
depends_on:
  - workspace-scaffold-and-parallel-seams
tags:
  - default
scope:
  - src/cli/mod.rs
  - src/cli/args.rs
  - src/cli/commands/
  - src/cli/dispatch_code.rs
  - src/cli/span_policy.rs
  - src/cli/dispatch_state/mod.rs
  - src/cli/dispatch_state/gates.rs
  - src/cli/dispatch_state/lifecycle.rs
  - src/cli/reload.rs
  - crates/acdd-core/src/errors.rs
  - tests/mcp/cli_commands.rs
invariants:
  - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: `src/cli/mod.rs` and `src/cli/args.rs` decompose into cohesive command-family modules under `src/cli/commands/` below 600 prod LOC (`src/cli/` stays `<= 15` top-level entries) with unchanged CLI parsing parity.'
acceptance_criteria:
  - 'AC-2: Every existing `acdd` CLI subcommand retains identical argument parsing and exit codes, `acdd roadmap --current` scopes discovery strictly to the active checkout (`RoadmapReq.current_only = true` in `dispatch_state/lifecycle.rs`), and delegating `cas` (`acdd-cas`), `gw|up|workspace|memory` (`acdd-gw`), or `ui` (`acdd-ui`) resolves sibling executables via `src/cli/commands/delegate.rs` and fails closed with `SIBLING_BINARY_MISSING` when missing, verified in `tests/mcp/cli_commands.rs`.'
status: planned
subtasks:
  - subtask_ref: split-cli-mod-and-args-by-family
    title: "Decompose src/cli/mod.rs and src/cli/args.rs into cohesive modules under src/cli/commands/ preserving existing flags/aliases and wire --current on acdd roadmap in dispatch_state/lifecycle.rs"
  - subtask_ref: add-sibling-binary-delegation-table
    title: "Add SIBLING_BINARY_MISSING in crates/acdd-core/src/errors.rs, implement sibling binary dispatch table in src/cli/commands/delegate.rs, and verify in tests/mcp/cli_commands.rs"
```

### task: core-fs-cow-and-pure-doc-walk-seams

```yaml
task_ref: core-fs-cow-and-pure-doc-walk-seams
target: "Move pure-Rust gitignore walk (nested_files_ignoring, skips_rel_path, WalkOptions), sensitive-path checks, and pure Markdown link validation into crates/acdd-core/src/{fs/,path_policy.rs,file_roles.rs,markdown.rs}, delegate acdd-index scanner/docs::links to acdd-core, rewire src/state_bridge/{docs_domain/walk.rs,docs_domain/mod.rs,spec_collection.rs,specs_digest.rs} (precompiled skip-globs outside walk loop) and src/cli/docs_check.rs off acdd_index::{scanner,docs::links}, and verify via tests/core/{fs_confinement,docs_check}.rs"
max_net_loc: 420
contract_revision: 2
depends_on:
  - workspace-scaffold-and-parallel-seams
tags:
  - default
scope:
  - crates/acdd-core/src/fs/
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-core/src/markdown.rs
  - crates/acdd-index/src/docs/links.rs
  - crates/acdd-index/src/scanner/
  - crates/acdd-index/src/db/source.rs
  - src/state_bridge/docs_domain/walk.rs
  - src/state_bridge/docs_domain/mod.rs
  - src/state_bridge/spec_collection.rs
  - src/state_bridge/specs_digest.rs
  - src/cli/docs_check.rs
  - tests/core/fs_confinement.rs
  - tests/core/docs_check.rs
invariants:
  - 'INV-CORE-PURE-FS-SEAMS: `.gitignore`-aware confined walking, sensitive-path checks, and pure Markdown link validation live in `acdd-core` with zero C sources or SQLite dependencies and zero unused public APIs (`clone_or_copy_confined` lands with its first production consumer in `CAS-001`).'
acceptance_criteria:
  - 'AC-2: `src/state_bridge/{docs_domain/walk.rs,docs_domain/mod.rs,spec_collection.rs,specs_digest.rs}` and `src/cli/docs_check.rs` compile with zero `acdd_index::scanner` or `acdd_index::docs::links` imports; `specs_digest.rs` compiles skip-globs once before the traversal loop; `crates/acdd-index` delegates pure walking and Markdown link checks to `acdd-core`; and `tests/core/{fs_confinement,docs_check}.rs` pass.'
status: planned
subtasks:
  - subtask_ref: pure-walk-and-sensitive-path-seams
    title: "Move pure-Rust gitignore walk and sensitive-path helpers into crates/acdd-core/src/{fs/,path_policy.rs,file_roles.rs} and delegate acdd-index/src/scanner/ and db/source.rs"
  - subtask_ref: pure-markdown-links-and-bridge-rewire
    title: "Move pure Markdown link validation into crates/acdd-core/src/markdown.rs, rewire docs_domain/spec_collection/specs_digest/docs_check with precompiled skip-globs, and verify in fs_confinement.rs and docs_check.rs"
```

### task: ports-domain-seam-split-and-wire-contracts

```yaml
task_ref: ports-domain-seam-split-and-wire-contracts
target: "Split crates/acdd-core/src/ports/mod.rs (1492 LOC) into cohesive domain submodules below 600 prod LOC preserving acdd_core::ports::* re-exports and delete dead RETIRED_MCP_TOOLS (deferring producer-only CodeRequest/CodeResponse, StateNotifier, wire/, CasDigest, and guard DTOs to their first consuming specs and cross-crate anyhow/DomainProvider changes to core-pure-typing-and-anyhow-removal)"
max_net_loc: 320
contract_revision: 2
depends_on:
  - workspace-scaffold-and-parallel-seams
tags:
  - default
scope:
  - crates/acdd-core/src/ports/
invariants:
  - 'INV-CORE-PORTS-MODULAR: Each module under `crates/acdd-core/src/ports/` owns one cohesive boundary below 600 prod LOC preserving existing re-exports with zero `RETIRED_MCP_TOOLS` shims and zero unused public APIs.'
acceptance_criteria:
  - 'AC-2: `crates/acdd-core/src/ports/mod.rs` decomposes cleanly into domain submodules (`<= 600` prod LOC each) preserving all live re-exports, deletes `RETIRED_MCP_TOOLS`, and compiles with zero `dead_tails.unused_public_api` or `over_wide_visibility` findings.'
status: planned
subtasks:
  - subtask_ref: split-ports-by-domain-seam
    title: "Decompose crates/acdd-core/src/ports/mod.rs into cohesive domain submodules preserving re-exports and delete dead RETIRED_MCP_TOOLS"
```

### task: config-schema-split-and-subsystems-bitmask

```yaml
task_ref: config-schema-split-and-subsystems-bitmask
target: "Split crates/acdd-core/src/config/schema.rs (1043 LOC) along domain seams (including config/limits.rs exported via config/mod.rs and re-exported in config/schema.rs for ScannerLimits callers) preserving DEBUG, SpecConfig.path, checkout_only cross-checkout tolerance (used by tests/acdd/spec_schemas/roadmap.rs), and live test-fixture compatibility (eligible_roots/doc_roots/excluded_*_names removal moves cleanly to core-pure-typing-and-anyhow-removal where tests/ & src/engine/guide.rs are scoped), delete dead SubsystemId::Memory, add state_store URI (sqlite:// default with state_db compat) + ACDD_STATE_STORE_URL env override wired live in config/loader.rs, and widen ResolvedSubsystems to u16 in subsystems.rs"
max_net_loc: 380
contract_revision: 2
depends_on:
  - workspace-scaffold-and-parallel-seams
tags:
  - default
scope:
  - crates/acdd-core/src/config/
  - crates/acdd-core/src/subsystems.rs
  - tests/core/config_adapters.rs
invariants:
  - 'INV-CORE-PORTS-MODULAR: `crates/acdd-core/src/config/` modules stay below 600 prod LOC, preserve live `acdd.yaml` keys (`DEBUG`, `specs.<col>.path`, `state_db`), wire `state_store` URI / `ACDD_STATE_STORE_URL` directly through `config/loader.rs` keeping remote credentials out of tracked `acdd.yaml`, and preserve `ResolvedSubsystems(u16)` preset parity.'
acceptance_criteria:
  - 'AC-2: `config/schema.rs` splits cleanly along domain seams (including `config/limits.rs` with `ScannerLimits` re-export) preserving `acdd_core::config` re-exports; dead `SubsystemId::Memory` is deleted while root `acdd.yaml` (`DEBUG`, `specs.<col>.path`) and cross-checkout `checkout_only` tolerance validate cleanly; `state_store` URI + `ACDD_STATE_STORE_URL` resolves in `config/loader.rs` and is tested in `tests/core/config_adapters.rs`; and `ResolvedSubsystems(u16)` matches every existing preset (`eligible_roots`/`doc_roots`/`excluded_*_names` drop in `core-pure-typing-and-anyhow-removal`, while `ENGINE_SCHEMA_VERSION`, `policy()`, and `Adapter.{milestones,plans}` migrate in `CODE-001`).'
status: planned
subtasks:
  - subtask_ref: split-config-schema-and-state-store-uri
    title: "Decompose crates/acdd-core/src/config/schema.rs, remove dead internal config aliases, and wire state_store URI + ACDD_STATE_STORE_URL in config/loader.rs with tests in config_adapters.rs"
  - subtask_ref: widen-resolved-subsystems-bitmask
    title: "Widen ResolvedSubsystems to u16 and delete dead SubsystemId::Memory in crates/acdd-core/src/subsystems.rs"
```

### task: absorb-acdd-spec-into-core

```yaml
task_ref: absorb-acdd-spec-into-core
target: "Relocate crates/acdd-spec/src/ into crates/acdd-core/src/spec/ (keeping crates/acdd-core/src/ at 15/15 entries), narrow SpecRuntimeOverlay into role ports, update workspace imports to acdd_core::spec, remove crates/acdd-spec from Cargo.toml/Cargo.lock, and reconcile .acdd/lint/{zones,rules,rules-v010-migration}.yaml, .acdd/workflows/default.yaml, docs/adr/0001, and tests/commitment_integrity/spec_boundaries.rs"
max_net_loc: 380
contract_revision: 2
depends_on:
  - cli-command-family-split-and-sibling-delegation
  - core-fs-cow-and-pure-doc-walk-seams
  - ports-domain-seam-split-and-wire-contracts
  - config-schema-split-and-subsystems-bitmask
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-spec/Cargo.toml
  - crates/acdd-spec/AGENTS.md
  - crates/acdd-spec/src/
  - crates/acdd-core/src/spec/
  - crates/acdd-core/src/lib.rs
  - crates/acdd-core/AGENTS.md
  - crates/acdd-state/Cargo.toml
  - crates/acdd-state/src/
  - crates/acdd-state/tests/
  - crates/acdd-index/Cargo.toml
  - crates/acdd-index/src/
  - src/
  - tests/
  - .acdd/lint/zones.yaml
  - .acdd/lint/rules.yaml
  - .acdd/lint/rules-v010-migration.yaml
  - .acdd/workflows/default.yaml
  - docs/adr/0001-crate-dag-and-layer-boundaries.md
invariants:
  - 'INV-CORE-LEAF: `acdd_core::spec` owns frontmatter, `SpecDocument`, static validation, and roadmap DAG inside pure-Rust `acdd-core`; `crates/acdd-spec` is deleted; `.acdd/lint/{zones,rules}.yaml` fold `spec` cleanly into `core` (resolving `ARCH-ZONE-DAG-ACYCLIC` and updating `ARCH-INDEX-SPEC-ENTRY`, `ARCH-READ-DIR-WALK-SINGLE-OWNER`, and `ARCH-NO-HARDCODED-COLLECTION-NAMES`); and `crates/acdd-core/src/` remains `<= 15` entries.'
acceptance_criteria:
  - 'AC-3: `crates/acdd-spec` is deleted from workspace members and `Cargo.toml`/`Cargo.lock`, all callers compile against `acdd_core::spec`, `acdd lint --categories all` passes with zero `ARCH-ZONE-DAG-ACYCLIC` / `wide_directory` errors, `cargo test --test commitment_integrity` passes, and `acdd validate`, `acdd roadmap`, and `acdd draft` preserve identical behavior.'
status: planned
subtasks:
  - subtask_ref: relocate-acdd-spec-into-core
    title: "Move crates/acdd-spec/src/ into crates/acdd-core/src/spec/, narrow SpecRuntimeOverlay, export pub mod spec in lib.rs, and update crates/acdd-core/AGENTS.md"
  - subtask_ref: rewire-callers-lint-and-delete-acdd-spec
    title: "Update all acdd_spec imports across crates/acdd-{state,index}, src/, and tests/, update zones.yaml/rules.yaml/default.yaml/ADR-0001/spec_boundaries.rs, and delete crates/acdd-spec"
```

### task: core-pure-typing-and-anyhow-removal

```yaml
task_ref: core-pure-typing-and-anyhow-removal
target: "Eliminate anyhow from crates/acdd-core (typed GitError, std::io::Result in fs/lock, AcddError across all 17 core files) and crates/acdd-state (budget.rs, task_snapshot.rs, verify/{action,checks}.rs, dropping anyhow from crates/acdd-state/Cargo.toml so STATE-001 needs zero Cargo.toml/Cargo.lock mutations in Wave 1), remove AcddError::from_anyhow (updating acdd-state/src/context/tiers.rs, src/cli/, src/mcp/tools/dispatch.rs, and the 2 anyhow tail-expression callers in crates/acdd-index/src/db/{reader/open.rs,lint/mod.rs}), migrate DomainProvider to Result<_, AcddError>, replace TaskRef::WHOLE_SPEC with DepTaskTarget, remove CommandId::from_persisted (updating row_decode.rs), delete legacy eligible_roots/doc_roots/excluded_*_names config aliases (updating src/engine/guide.rs and the 5 tests/ fixtures), and eliminate manual 40/64-hex OID checks in crates/acdd-core/src/git/{blobs,history,mod}.rs"
max_net_loc: 460
contract_revision: 3
depends_on:
  - absorb-acdd-spec-into-core
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-core/Cargo.toml
  - crates/acdd-core/src/
  - crates/acdd-state/Cargo.toml
  - crates/acdd-state/src/
  - crates/acdd-state/tests/
  - crates/acdd-index/src/db/reader/open.rs
  - crates/acdd-index/src/db/lint/mod.rs
  - src/state_bridge/
  - src/cli/
  - src/mcp/
  - src/engine/guide.rs
  - tests/
  - .acdd/lint/rules-v010-migration.yaml
invariants:
  - 'INV-CORE-LEAF: `crates/acdd-core` has zero `anyhow` dependency or imports (`ARCH-V010-FOUNDATION-NO-ANYHOW`), zero manual 40/64-hex OID checks (`ARCH-V010-NO-MANUAL-HEX-OID-CHECK`), and zero `TaskRef::WHOLE_SPEC` / `CommandId::from_persisted` sentinels across the workspace.'
acceptance_criteria:
  - 'AC-3: `crates/acdd-core/Cargo.toml` drops `anyhow`, `DomainProvider` returns `Result<_, AcddError>`, `DepTaskTarget` replaces `TaskRef::WHOLE_SPEC`, `CommandId::from_persisted` is deleted, `git/{blobs,history,mod}.rs` use validated OID constructors, `ARCH-V010-NO-MANUAL-HEX-OID-CHECK` reaches 0 violations and is promoted to `error`, and all workspace tests compile and pass.'
status: planned
subtasks:
  - subtask_ref: remove-anyhow-and-typed-domain-provider
    title: "Drop anyhow from crates/acdd-core (typed GitError/io::Error/AcddError), delete AcddError::from_anyhow, and migrate DomainProvider and its callers in acdd-state, src/state_bridge, and tests"
  - subtask_ref: replace-whole-spec-from-persisted-and-hex-checks
    title: "Replace TaskRef::WHOLE_SPEC with DepTaskTarget, remove CommandId::from_persisted across acdd-core/acdd-state/tests, and replace manual hex OID checks in git/{blobs,history,mod}.rs"
```

### task: core-compiled-globs-and-confined-dir

```yaml
task_ref: core-compiled-globs-and-confined-dir
target: "Add compiled CompiledGlobSet (with matches and matches_dir_prefix wired live in docs_domain/walk.rs) in crates/acdd-core/src/path_policy.rs deleting duplicated any_glob_matches / any_spec_glob_matches clones in src/state_bridge/{docs_domain/{ranking,invariants,mod}.rs,spec_collection.rs}, introduce a typed ConfinedDir(CanonicalPath) facade in crates/acdd-core/src/fs/ with live-consumed confined read operations (open_ro backing read_utf8 — consumed live by docs_domain/spec_collection/specs_digest so unused_public_api and dead_tails = 0; write/dir/lock methods deferred to their first consuming specs), and verify via tests/core/{fs_confinement,docs_check}.rs"
max_net_loc: 420
contract_revision: 2
depends_on:
  - core-pure-typing-and-anyhow-removal
tags:
  - default
scope:
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd-core/src/fs/
  - src/state_bridge/docs_domain/mod.rs
  - src/state_bridge/docs_domain/ranking.rs
  - src/state_bridge/docs_domain/invariants.rs
  - src/state_bridge/docs_domain/walk.rs
  - src/state_bridge/spec_collection.rs
  - src/state_bridge/specs_digest.rs
  - src/cli/docs_check.rs
  - tests/core/fs_confinement.rs
  - tests/core/docs_check.rs
invariants:
  - 'INV-CORE-PURE-FS-SEAMS: `CompiledGlobSet` in `crates/acdd-core/src/path_policy.rs` is the sole canonical owner of glob matching and directory-prefix probes (zero `any_glob_matches` / `any_spec_glob_matches` clones), and `ConfinedDir(CanonicalPath)` in `crates/acdd-core/src/fs/` binds confined reads to a canonical root with zero `unused_public_api` or `dead_tails`.'
acceptance_criteria:
  - 'AC-2: `CompiledGlobSet` replaces `any_glob_matches` and `any_spec_glob_matches` (with `matches_dir_prefix` wired live in `docs_domain/walk.rs`), `ConfinedDir` (`open_ro`/`read_utf8`) is consumed live by `docs_domain`/`spec_collection`/`specs_digest`, `crates/acdd-core/src/` remains at 15/15 entries, and `tests/core/{fs_confinement,docs_check}.rs` + `acdd lint` pass with 0 errors.'
status: planned
subtasks:
  - subtask_ref: compiled-glob-set-and-clone-removal
    title: "Add CompiledGlobSet (with matches_dir_prefix) in crates/acdd-core/src/path_policy.rs and delete any_glob_matches / any_spec_glob_matches clones in src/state_bridge"
  - subtask_ref: confined-dir-facade-and-live-consumers
    title: "Add ConfinedDir(CanonicalPath) read facade (open_ro, read_utf8) in crates/acdd-core/src/fs/ and wire live consumers in docs_domain, spec_collection, and specs_digest"
```

### task: core-env-layout-and-config-typing

```yaml
task_ref: core-env-layout-and-config-typing
target: "Introduce constructor-injected AcddEnv (AcddEnv::from_process() in crates/acdd-core/src/config/env.rs consolidating ACDD_DEBUG/DEBUG, ACDD_MEMORY_BUDGET_MB, ACDD_ALLOW_BROAD_ROOT, ACDD_STATE_STORE_URL, ACDD_HOOKS, ACDD_RUN, ACDD_WORKSPACE_ROOT, TRACEPARENT, HOSTNAME and wired live into config/{loader,memory_budget,paths}.rs plus cross-crate consumers src/telemetry.rs and src/cli/hooks/mod.rs so unused_public_api and over_wide_visibility = 0), add pub(crate) DEFAULT_FRAMEWORKS_DIR + Adapter.frameworks_dirs (canonical layout constants in config/constants.rs), replace adapter_version Option<Value> -> Option<String> (with scalar-to-string deserialize_with for integer YAML compat), type RoadmapDisplayConfig.{badges,group_by} (updating spec/types.rs, spec/roadmap/, src/format/roadmap.rs, src/cli/dispatch_state/lifecycle.rs, and tests), and delete dead AdapterFile.workspaces (preserving live Adapter.{owners,aliases} used by acdd-index docs reader)"
max_net_loc: 460
contract_revision: 2
depends_on:
  - core-pure-typing-and-anyhow-removal
tags:
  - default
scope:
  - crates/acdd-core/src/config/
  - crates/acdd-core/src/spec/types.rs
  - crates/acdd-core/src/spec/roadmap/
  - src/format/roadmap.rs
  - src/telemetry.rs
  - src/cli/hooks/mod.rs
  - src/cli/dispatch_state/lifecycle.rs
  - tests/core/config_adapters.rs
  - tests/acdd/spec_schemas/roadmap.rs
  - tests/acdd/spec_schemas/config.rs
  - tests/acdd/spec_schemas/acceptance.rs
invariants:
  - 'INV-CORE-PORTS-MODULAR: Environment access in `crates/acdd-core/src/config/`, `src/telemetry.rs`, and `src/cli/hooks/mod.rs` flows through constructor-injected `AcddEnv`, layout paths derive from canonical `config/constants.rs` (`DEFAULT_FRAMEWORKS_DIR` + `Adapter.frameworks_dirs`), `adapter_version` and `RoadmapDisplayConfig.{badges,group_by}` are strictly typed, and dead `AdapterFile.workspaces` is deleted with zero `unused_public_api` or `over_wide_visibility`.'
acceptance_criteria:
  - 'AC-3: `AcddEnv::from_process()` is wired live into `config/{loader,memory_budget,paths}.rs`, `src/telemetry.rs`, and `src/cli/hooks/mod.rs`; `Adapter.frameworks_dirs` + `DEFAULT_FRAMEWORKS_DIR` + typed `adapter_version` / `RoadmapDisplayConfig` + dead `AdapterFile.workspaces` removal compile and pass `tests/core/config_adapters.rs` and `tests/acdd/spec_schemas/{roadmap,config,acceptance}.rs` with 0 lint errors.'
status: planned
subtasks:
  - subtask_ref: acdd-env-and-layout-constants
    title: "Add AcddEnv in crates/acdd-core/src/config/env.rs wired into config/{loader,memory_budget,paths}.rs, src/telemetry.rs, and src/cli/hooks/mod.rs, plus DEFAULT_FRAMEWORKS_DIR + Adapter.frameworks_dirs"
  - subtask_ref: type-adapter-version-roadmap-display-and-drop-dead-fields
    title: "Replace AdapterFile.adapter_version Option<Value> -> Option<String>, type RoadmapDisplayConfig.{badges,group_by} across consumers, and delete dead AdapterFile.workspaces"
```

### task: core-git-worktree-and-clock-seams

```yaml
task_ref: core-git-worktree-and-clock-seams
target: "Introduce a lightweight typed GitWorktree facade in crates/acdd-core/src/git/ with live-consumed CommitOid/TreeOid/GitError methods (head_oid, resolve_commit, resolve_tree, diff_z, plus list_owned_worktrees_info; consumed live by crates/acdd-state/src/git_ops/ and migrating src/mcp/server/worktree.rs off manual git worktree list --porcelain -z so unused_public_api and dead_tails = 0; is_tracked/last_commit_for_path deferred to first consumers) and a constructor-injected Clock trait (SystemClock + cfg(any(test, feature = \"test-support\")) FakeClock in crates/acdd-core/src/platform/clock.rs, held on StateEngine in acdd-state/src/usecases/mod.rs via StateEngine::open preserving 4-arg execute_on compat for harness.rs and cfg-gating test-only clock constructors, wired live into acdd-state/src/usecases/{run.rs,commands/{start,task_ops,claim,run_ops}.rs} so ambient wall-clock reads are eliminated in state commands)"
max_net_loc: 440
contract_revision: 3
depends_on:
  - core-pure-typing-and-anyhow-removal
tags:
  - default
scope:
  - crates/acdd-core/src/git/
  - crates/acdd-core/src/platform/
  - crates/acdd-state/src/git_ops/
  - crates/acdd-state/src/usecases/mod.rs
  - crates/acdd-state/src/usecases/run.rs
  - crates/acdd-state/src/usecases/commands/start.rs
  - crates/acdd-state/src/usecases/commands/task_ops.rs
  - crates/acdd-state/src/usecases/commands/claim.rs
  - crates/acdd-state/src/usecases/commands/run_ops.rs
  - src/mcp/server/worktree.rs
  - tests/core/git_worktrees.rs
invariants:
  - 'INV-CORE-LEAF: `GitWorktree` in `crates/acdd-core/src/git/` provides typed `CommitOid`/`TreeOid`/`GitError` operations consumed live by `crates/acdd-state/src/git_ops/` and `src/mcp/server/worktree.rs`, and `Clock`/`SystemClock`/`FakeClock` in `crates/acdd-core/src/platform/clock.rs` replaces ambient wall-clock reads in `crates/acdd-state/src/usecases/commands/` with zero `unused_public_api`.'
acceptance_criteria:
  - 'AC-3: `GitWorktree` is consumed live by `crates/acdd-state/src/git_ops/`, `src/mcp/server/worktree.rs` uses `list_owned_worktrees_info` with zero manual `git worktree list`, `Clock` (`SystemClock` + `FakeClock`) is wired live into `crates/acdd-state/src/usecases/commands/`, and `tests/core/git_worktrees.rs` + `acdd-state` tests + `acdd lint` pass with 0 errors.'
status: planned
subtasks:
  - subtask_ref: git-worktree-facade-and-mcp-migration
    title: "Add typed GitWorktree facade in crates/acdd-core/src/git/, wire into crates/acdd-state/src/git_ops/, and migrate src/mcp/server/worktree.rs onto list_owned_worktrees_info"
  - subtask_ref: clock-trait-and-state-command-wiring
    title: "Add Clock/SystemClock/FakeClock in crates/acdd-core/src/platform/clock.rs and wire live into crates/acdd-state/src/usecases/commands/"
```

### task: split-spec-deps-and-roadmap-render

```yaml
task_ref: split-spec-deps-and-roadmap-render
target: "Split absorbed crates/acdd-core/src/spec/deps.rs (998 LOC) and roadmap/render.rs (862 LOC) along file_domains seams below 600 prod LOC, and rank archive/superseded SpecStatus::Cancelled tombstones above sibling-worktree SpecStatus::Planned copies in roadmap discovery"
max_net_loc: 380
contract_revision: 2
depends_on:
  - core-compiled-globs-and-confined-dir
  - core-env-layout-and-config-typing
  - core-git-worktree-and-clock-seams
tags:
  - default
scope:
  - crates/acdd-core/src/spec/deps.rs
  - crates/acdd-core/src/spec/deps/
  - crates/acdd-core/src/spec/discovery/
  - crates/acdd-core/src/spec/roadmap/
invariants:
  - 'INV-CORE-PORTS-MODULAR: `spec/deps/` and `spec/roadmap/` decompose along cohesive `file_domains` seams below 600 prod LOC, and `roadmap/discovery` treats `archive/superseded/` `SpecStatus::Cancelled` tombstones as higher lifecycle precedence than stale `SpecStatus::Planned` copies in sibling worktrees.'
acceptance_criteria:
  - 'AC-3: `spec/deps/` and `spec/roadmap/` pass `acdd lint --categories all` with zero oversized-file or multi-domain warnings, and `acdd roadmap` suppresses phantom overlaps from superseded specs still present as `planned` in unmerged sibling worktrees.'
status: planned
subtasks:
  - subtask_ref: split-spec-deps-by-domain
    title: "Split crates/acdd-core/src/spec/deps.rs into cohesive submodules under crates/acdd-core/src/spec/deps/"
  - subtask_ref: split-roadmap-render-and-cancelled-tombstone-precedence
    title: "Split crates/acdd-core/src/spec/roadmap/render.rs along file_domains seams and rank archive/superseded SpecStatus::Cancelled above sibling Planned copies"
```

### task: remove-self-dev-cycles-and-rename-root-package

```yaml
task_ref: remove-self-dev-cycles-and-rename-root-package
target: "Eliminate cyclic path = \".\" self dev-dependencies via required-features = [\"test-support\"] while wiring --features test-support / --all-features into scripts/check-full-repo.sh, scripts/test-macos-ssh.sh, .acdd/workflows/default.yaml, and .github/workflows/ci.yml so zero integration tests are skipped; rename transitional root package contextunity-acdd to acdd (doc = false on [[bin]] acdd, preserving contextunity-acdd release assets while keeping src/ unmoved until STATE-005); and update tests, ADR 0001, modularity.md, AGENTS.md, and INSTALL.md"
max_net_loc: 380
contract_revision: 2
depends_on:
  - core-compiled-globs-and-confined-dir
  - core-env-layout-and-config-typing
  - core-git-worktree-and-clock-seams
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-state/Cargo.toml
  - src/lib.rs
  - src/main.rs
  - tests/
  - scripts/check-full-repo.sh
  - scripts/test-macos-ssh.sh
  - .acdd/workflows/default.yaml
  - .github/workflows/ci.yml
  - docs/adr/0001-crate-dag-and-layer-boundaries.md
  - docs/architecture/modularity.md
  - AGENTS.md
  - INSTALL.md
invariants:
  - 'INV-WORKSPACE-NO-SELF-DEV-CYCLE: Zero workspace manifests declare cyclic `path = "."` self `dev-dependencies`; `scripts/check-full-repo.sh`, `scripts/test-macos-ssh.sh`, `.acdd/workflows/default.yaml`, and `.github/workflows/ci.yml` pass `--features test-support` (and `failpoints` where needed) so no integration test is silently skipped; `cargo doc` builds cleanly without `acdd` lib/bin name collisions; and `src/` stays unmoved through Waves 1–3 ahead of `STATE-005` virtual-workspace conversion.'
acceptance_criteria:
  - 'AC-3: Transitional root package builds as `acdd` (`doc = false` on `[[bin]] name = "acdd"`), `tests/` compiles against `acdd::`, `INSTALL.md` retains `contextunity-acdd` release asset names, `check-full-repo.sh`/`test-macos-ssh.sh`/`default.yaml`/`ci.yml` run every `required-features = ["test-support"]` test binary with non-zero executed test counts, and `cargo test --test commitment_integrity`, `acdd lint --categories all`, `acdd docs check`, and `acdd validate` pass with 0 errors.'
status: planned
subtasks:
  - subtask_ref: drop-self-dev-cycles-and-wire-test-features
    title: "Remove path = \".\" self dev-dependencies via required-features = [\"test-support\"], wire --features test-support/failpoints in check-full-repo.sh, test-macos-ssh.sh, default.yaml, and ci.yml, and rename transitional root package to acdd (doc = false on bin, updating src/{lib,main}.rs and tests/)"
  - subtask_ref: update-adr-0001-modularity-and-install-docs
    title: "Update docs/adr/0001-crate-dag-and-layer-boundaries.md, docs/architecture/modularity.md, AGENTS.md, and INSTALL.md (preserving contextunity-acdd release assets)"
```
