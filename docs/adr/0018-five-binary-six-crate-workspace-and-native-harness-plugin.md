---
title: "ADR 0018: Five-Binary, Six-Crate Workspace Architecture, Priority acdd-code Extraction, and Native Harness Plugin"
doc_type: adr
status: accepted
---

# ADR 0018: Five-Binary, Six-Crate Workspace Architecture, Priority `acdd-code` Extraction, and Native Harness Plugin

## Status

Accepted as the `v0.10` target workspace architecture. Governs the phased transition from the `v0.9.5` layout recorded in [ADR 0001](0001-crate-dag-and-layer-boundaries.md) and [ADR 0016](0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md).

## Context

Statically linking the control-plane state machine, 21+ C/C++ Tree-sitter grammars, architectural lint evaluators, SQLite code-map engine, and upcoming gateway/UI surfaces into one monolithic binary creates three operational bottlenecks:

1. Every external harness session (`acdd mcp`) and synchronous hook invocation (`acdd hook pre-tool` `< 10 ms` target, `acdd lint --live-edit` `<= 25 ms` target) loads a heavy binary carrying all grammar tables.
2. Splitting lint contracts (`acdd-lint`) and spec contracts (`acdd-spec`) into separate intermediate crates while keeping lint evaluators inside `acdd-index` adds cross-crate ceremony without isolating heavy parser/SQLite dependencies from the control plane.
3. Injecting 17+ MCP JSON tool schemas into every LLM turn burns thousands of context tokens when modern harnesses (Claude Code, Codex, Cursor, Gemini CLI, OpenCode) support zero-schema native plugin bundles (`SKILL.md` + hooks + subagent profiles + CLI delegation).

## Decision

### 1. Five UNIX Binaries Across Six Symmetric Workspace Crates (Pure Virtual Root)

The `v0.10` target workspace uses a **pure virtual `[workspace]` `Cargo.toml` at the repository root** (zero `.rs` files at root) with **one pure leaf library crate** and **five binary component crates** living symmetrically under `crates/` (eliminating intermediate wrapper crates and cyclic self `dev-dependencies` via `required-features = ["test-support"]`):

```text
                    crates/acdd-ui ([[bin]] acdd-ui)
                    (Zero rusqlite / zero direct SQLite;
                     reads state-snapshot.json + CAS + IPC)
                           │
        ┌──────────────────┼──────────────────┐
        ▼                  ▼                  ▼
  crates/acdd       crates/acdd-code   crates/acdd-gw
  [lib] + [[bin]]   [lib] + [[bin]]    [lib] + [[bin]]
  (Control Plane,   (Unified AST       (L4 Noise Router,
   Impulse Bus,      Indexer, Linker    OS Keyring, Runners,
   feature-gated     & 110+ Rule        Landlock/Seatbelt
   store-sqlite,     Linter Engine;     Sandbox; zero rusqlite;
   Hooks < 2 ms,     writes codemap-    reads JSON metrics)
   acdd-plugin,      metrics.json)            │
   thin stdio MCP,         │                  │
   Zed ACP client)         │                  │
        │                  ▼                  │
        └─────────► crates/acdd-cas ◄─────────┘
                    [lib] + [[bin]]
                    (BLAKE3 + zstd Chunked Stream Store & lease-dir;
                     optional/late-bound for local zero-daemon acdd-code)
                           │
                           ▼
                    crates/acdd-core ([lib])
                    (Strict leaf: CanonicalPath,
                     clone_or_copy_confined, pure-Rust path/gitignore
                     & Markdown link seams, ports + StateNotifier,
                     L4 wire EnvelopeHeader, GuardVerdict/TaintClass/guard.diff,
                     and acdd_core::spec)
```

1. **`crates/acdd-core` (`[lib]`)**: Strict pure-Rust leaf crate without C, SQLite, parser, or async dependencies. Absorbs `crates/acdd-spec` as `acdd_core::spec` (YAML frontmatter, `SpecDocument`, static validation, simplified `SpecRuntimeOverlay`, and roadmap DAG) alongside `CanonicalPath`, CoW `clone_or_copy_confined`, `ResolvedSubsystems(u16)`, `state_store` URI / `ACDD_STATE_STORE_URL` configuration, pure-Rust `.gitignore`/sensitive-path/Markdown-link helpers, validated Newtype identifiers (`TreeOid`, `SymbolKeyHash`, `OverlayGen`, `ClaimRev`, `WriteSeq`), and strictly typed extension ports (`DomainProvider`, closed `CodeRequest`/`CodeResponse` enums on `CodeProviderClient` with zero untyped `serde_json::Value` RPC bags, `SandboxProvider`, `MemoryProvider`, `StateNotifier`).
2. **`crates/acdd` (`[lib]` + `[[bin]] acdd`, `doc = false`)**: Synchronous control plane formed in Wave 5 (`STATE-005`) by consolidating transitional root `src/` and `crates/acdd-state/` symmetrically into `crates/acdd/` (converting root `Cargo.toml` into a pure virtual `[workspace]` manifest without Wave 1–4 rebase friction, while enforcing `INV-STATE-NO-INDEX` by crate graph and keeping `tokio` runtime initialization strictly inside `mcp/` and `acp/` — removing eager `#[tokio::main]` from `main.rs` so synchronous hooks incur zero async boot overhead): `WorkflowDef` (`version: 2`) state machine, `Impulse` transition bus, four gate optics (`Lens`, `Membrane`, `Resonator`, `Prism` with unified `AttemptLedger` replacing the 4 legacy counters), Postgres-ready `StateBackend` with `rusqlite` gated behind default feature `store-sqlite = ["dep:rusqlite"]` (`INV-STATE-STORE-CONFINED`, `--no-default-features` compiling `machine/`, `usecases/`, and `InMemoryStore` without `rusqlite`), MVCC-safe atomic CAS/upsert predicates, `StateNotifier` wakeup port, `flock` + monotonic `WriteSeq`-guarded `.acdd/state-metrics.json` / `.acdd/state-snapshot.json` / `.acdd/run/active-claim.json` emitters, typed DTO formatters (retiring `serde_json::Value` smuggling in `format/`), CLI facade (`git`-style delegation to `acdd-code`, `acdd-cas`, `acdd-gw`, `acdd-ui` with explicit `use 'acdd mcp'` on bare invocation), `< 2 ms` digest-cached synchronous hooks reading `.acdd/run/active-claim.json` without DB round-trips, `acdd plugin export|install`, thin `stdio acdd mcp` (`~10–15 MiB` RSS with lazy idle-expiring `acdd-code` child and zero `RETIRED_MCP_TOOLS` shims), and built-in Zed ACP client (`acp/`). Contains **zero** `tree-sitter*`, `petgraph`, or code-map SQLite dependencies (`INV-SLIM-ACDD-ZERO-TREESITTER`).
3. **`crates/acdd-code` (`[lib]` + `[[bin]] acdd-code`)**: Unified code-graph indexer, linker, layered code/doc reader, and architectural linter (absorbing `crates/acdd-index` and `crates/acdd-lint`, keeping `#![forbid(unsafe_code)]` on lint contract and evaluator modules, physically separating `store/` for SQLite/overlays/Merkle sealing from `spectrum/` for `Liveness`/`CallableRoles`/clones/cycles/`map.rs`/lint rules, reading spec metadata exclusively through `acdd_core::spec::frontmatter`, and atomically updating `.acdd/codemap-metrics.json` on cold build / delta publication). Runs either as a zero-daemon one-shot subprocess (`acdd-code stdio-oneshot` / CLI subcommands / `hook-probe`, ad-hoc `codesign --force -s -` signed on macOS to avoid `syspolicyd` cold-start penalties) freeing RAM immediately, or as a shared warm L4 provider (`acdd-code --gw`).
4. **`crates/acdd-cas` (`[lib]` + `[[bin]] acdd-cas`)**: Lock-free BLAKE3 + Zstandard content-addressed blob and chunked stream store (`~/.acdd/cas/`) with managed `lease-dir` directories ([ADR 0019](0019-chunked-stream-cas-cow-overlays-and-gc-leases.md)).
5. **`crates/acdd-gw` (`[lib]` + `[[bin]] acdd-gw`)**: Headless execution, context, tool-pool, process-sandbox (Landlock/Seatbelt + `acdd-gw exec --oneshot`), L4 Noise switchboard (`src/net/`), `mem://*` router, and machine telemetry gateway ([ADR 0013](0013-workspace-topology-transport-security-and-anti-impersonation.md), [ADR 0021](0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md)). Carries **zero `rusqlite` or SQL dependencies**: `GET /metrics` reads `.acdd/state-metrics.json` and `.acdd/codemap-metrics.json` via confined `O_NOFOLLOW` regular-file reads.
6. **`crates/acdd-ui` (`[[bin]] acdd-ui`)**: Client-only human operator plane (TUI, Wayland Tray, Desktop Web Architecture Map, Mobile PWA with VAPID Web Push) ([ADR 0021](0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md)). Carries **zero `rusqlite` or SQL dependencies**: local zero-daemon views read `.acdd/state-snapshot.json`, tail `acdd-cas` streams, and delegate point queries/commands over subprocess/IPC.

### 2. Priority Sequencing: Immediate `acdd-code` Extraction Before Linker/Linter Overhaul

- Extracting `crates/acdd-code` (`CODE-001`) executes immediately in **Wave 1** right after the `CORE-001` leaf seam — **without** waiting on `acdd-cas` or `acdd-gw`. Local zero-daemon `acdd-code` requires only `acdd-core`; `acdd-cas` integration (`DirtyOverlayFrame`) attaches later when `GW-003` introduces remote warm `--gw` overlays.
- Pure-filesystem `acdd read` (`lines`, `raw`, `search`), `DocsDomainProvider` (`paths.*`, `specs.*`, `docs.links`, `docs.specs`, filesystem `docs.invariants`), and `SpecDomainProvider` run in-process inside slim `acdd` via `acdd-core` even when `code-map.sqlite` or `acdd-code` is absent.
- All two-plane fact storage, delta invalidation, linker resolution, and closed-world lint precision refactors (`CODE-002..CODE-004`, [ADR 0022](0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)) execute directly inside the isolated `crates/acdd-code` crate with mandatory live-corpus verification across all pinned control repositories.

### 3. Internal Engine Contours: Impulse Gate Optics (`acdd`) and Monotonic 4-Stage Pipeline (`acdd-code`)

- **Control Plane (`crates/acdd` state machine & Postgres-ready `StateBackend`)**:
  - Single-pass `Impulse` event bus (`TransitionEvent`) reducing deterministically into `TransitionPlan` for `StateTx` while feeding passive `TelemetryTap` (emitting confined `.acdd/state-metrics.json`, `.acdd/state-snapshot.json`, and `.acdd/run/active-claim.json` snapshots) and `OutboxTap` observers, paired with two-phase `PreparedSubmit -> finalize_with_commit_oid` (eliminating double `evaluate_submit` execution and ad-hoc `TransitionPlan` construction in `usecases/`).
  - Four orthogonal gate optics under `machine/gate/`: `Lens` (6-tier `ClaimResp` budgeter), `Membrane` (single owner of `ScopeBarrierPolicy`, `ScopeMode`, `protected_paths`, `allow_protected_paths`, `extend_scope`, `independent_from`), `Resonator` (target-node `TreeOid` + `execution_digest_salt` + `need:`/`any_of` + `max_net_loc` + proof schema verification), and `Prism` (pass/fail routing, unified `AttemptLedger` across mechanical and review failures, `on_exhausted`, and parallel `retry: all | failed_only`).
  - Driver-agnostic persistence inside `crates/acdd` without adding a 7th crate: `rusqlite` sits behind default feature `store-sqlite = ["dep:rusqlite"]` (`INV-STATE-STORE-CONFINED`), `state_store` URI (`sqlite://...` default, backwards-compatible with `state_db`) + `ACDD_STATE_STORE_URL` select the backend, `StateBackend`/`StateTx` enforce MVCC-safe atomic CAS/upsert predicates (mapping 1:1 to Postgres `FOR UPDATE SKIP LOCKED`), and `StateNotifier` abstracts wait/wakeup signals (local Unix socket for SQLite; `LISTEN/NOTIFY` for future Postgres).
- **Code & Lint Engine (`crates/acdd-code`)**:
  - Four strictly unidirectional stages ([ADR 0022](0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)) separated physically at the crate root: `Atom` (`ast/` + `languages/` + `scanner/` -> `ValenceShell` + `CoreBody`) -> `Bond` (`linker/`: 4-state cross-file linker) -> `Lattice & Epitaxy` (`store/`: SQLite `code-map.sqlite`, CoW/LRU `.composed.sqlite` overlays, and Merkle sealing) -> `Spectrum` (`spectrum/`: cached `Liveness`, `CallableRoles`, clones, cycles, `map.rs`, `ClosedWorldPrecondition`, 110+ rules, `Cleanliness Score`, and `EditPulse` consuming injected `AtomFacts` without invoking raw Tree-sitter parsers).

### 4. Dual-Mode Harness Integration (`acdd-plugin` Primary, Thin `stdio acdd mcp` Universal)

- Primary integration ships one multi-harness native `acdd-plugin` bundle across **six** harnesses (`.claude-plugin/`, `.codex-plugin/`, `.cursor-plugin/`, `gemini-extension.json`, `opencode/index.ts`, and `.agents/hooks.json` for **Antigravity**, plus lazy `skills/`, role-restricted `agents/` including read-only `acdd-independent-reviewer`, slash `commands/`, and `hooks/hooks.json`) imposing zero upfront MCP schema token tax, auto-allowing safe read-only `acdd` CLI commands in `PreToolUse` (`< 2 ms` cached, `< 10 ms` cold), blocking agent self-approval (`acdd approve|reject`), and piggybacking unread `@mention` board notifications onto `PostToolUse`.
- Thin `stdio acdd mcp` remains supported for Zed ACP orchestration and generic MCP-only clients without loading Tree-sitter into the MCP server process.

## Consequences

- `acdd` stays under `~10–15 MiB` RSS with `< 2 ms` pure-Rust hook checks while preserving 100% CLI backwards compatibility (`acdd init`, `acdd build`, `acdd lint`, `acdd start`).
- `crates/acdd-code` evolves its parser, two-plane fact store, linker, and 110+ lint rules independently of control-plane state/gateway code.
- Crate versions stay strictly synchronized across all six workspace manifests; crates.io library publishing remains deferred until post-`v0.10` stabilization.
