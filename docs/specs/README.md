---
title: "Component Specifications (docs/specs/)"
doc_type: guide
---

# Component Specifications (`docs/specs/`)

Organ-scoped `SpecDocument` commitments in `docs/specs/` define the `v0.10` parallel execution DAG across all six workspace crates and five UNIX binaries ([ADR 0018](../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0021](../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md), [ADR 0022](../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md), [ADR 0023](../adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)).

## Cutover Baseline & Parallel Multi-Track Topology (`v0.9.5` -> `v0.10.0`)

- Closed monolithic-era milestones (`010..056`, `AC-*`, `AR-*`, `PF-*`, `LS-*`, `LN-*`, `UX-*`, `IN-*`) and completed plans reside in [archive/](archive/README.md); pre-cutover `v0.9.x` planned contracts superseded by the `v0.10` organ split are preserved verbatim in `docs/specs/archive/superseded/` (`status: cancelled`).
- After the Wave 0 foundation ([CORE-001](core/archive/CORE-001-core-seams-spec-absorption-and-cutover.md), which pre-scaffolds workspace crates, CLI family delegation, dual-glob lint zones, and per-organ rule files), **all organ tracks execute in parallel** across **18 specifications (126 fan-out/diamond tasks; Wave 0 `CORE-001` completed & archived)** in 6 parallel-safe waves (`Wave 0 -> Wave 5`).
- Deferred post-`v0.10.0` capabilities (`CODE-010..014`, `STATE-010..014`, `SEC-010`, `ADAPT-001..002`) and exploratory studies (`PLAN-001..004`) live in [backlog/](backlog/README.md) (`roadmap: false`, continuously schema- and link-validated by `acdd validate` and `acdd docs check`).

## Organ Collections, Tracks, and Active `v0.10` Specifications

| Collection | Directory | Prefixes | Binary / Crate | Active `v0.10` Specs | Scope & Responsibilities |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`core`** | `docs/specs/core/` | `CORE`, `SEC` | `crates/acdd-core`, `crates/acdd-gw` sandbox | `CORE-001`, `SEC-001` | Pure virtual workspace pre-scaffolding (`crates/acdd/` target globs), CLI command-family split + `roadmap --current`, `CanonicalPath`, pure-Rust `.gitignore`/walk/Markdown-link seams, `state_store` URI / `ACDD_STATE_STORE_URL`, absorbed `acdd_core::spec`, cross-crate `anyhow` removal, pure `GuardVerdict`/`TaintClass`/`guard.diff` (`contracts/guard/`), and Landlock/Seatbelt `acdd-gw exec --oneshot` |
| **`code`** | `docs/specs/code/` | `CODE` | `crates/acdd-code` (`acdd-code`) | `CODE-001..005` | Priority Wave-1 extraction of unified AST indexer & 110+ rule linter + Tree-sitter `0.25` (`BestEffort` parse-gap fidelity) + `.acdd/codemap-metrics.json` emission, `ValenceShell`/`CoreBody` two-plane fact store & `#!` `languages::detect`, scoped `DeltaSymbolDiff` & FS-agnostic LRU-2 overlays, kernel staging, unified 4-state `Bond` linker, `ClosedWorldPrecondition` + `Deserialize`-only `unread_field`, zero-config contract-fidelity & effect-purity lints + smart `--suggest-rules` synthesis, and 7+1 live-corpus gates (`code-engine.yaml`) |
| **`state`** | `docs/specs/state/` | `STATE` | `crates/acdd` (`acdd`) | `STATE-001..005` | `Impulse` transition bus (`TelemetryTap` writing `.acdd/state-metrics.json`, `.acdd/state-snapshot.json`, `.acdd/run/active-claim.json`), feature-gated Postgres-ready `StateBackend` (`store-sqlite` default, MVCC CAS/upsert, `StateNotifier`), 4 gate optics, `PreparedSubmit`, `retry: failed_only`, thin `stdio acdd mcp`, `< 2 ms` cached `hooks.yaml` + 6-harness `acdd-plugin`, `v7` reactive queues, Zed ACP client, and Wave-5 symmetric consolidation into `crates/acdd/` with pure virtual root `Cargo.toml` |
| **`cas`** | `docs/specs/cas/` | `CAS` | `crates/acdd-cas` (`acdd-cas`) | `CAS-001` | Lock-free BLAKE3 (over scrubbed plaintext) + Zstandard blob & chunked stream store (`Stream \| Opaque`), `acdd.gate_receipt.v1`, `lease-dir` with heartbeat, dedup-touch grace-TTL GC, `shred` |
| **`gw`** | `docs/specs/gw/` | `GW` | `crates/acdd-gw` (`acdd-gw`) | `GW-000..003` | Local `acdd-gw serve` NDJSON channel supervisor + `SecretRef` injection + filtered MCP `tool_packs` proxy (`GW-000`), zero-`rusqlite` L4 `Noise_IK` framing & `CAS_HAVE/WANT`, `workspaces.yaml`, OS Keyring + `PR_SET_DUMPABLE=0`/`PT_DENY_ATTACH`, rate-limited HTTP perimeter, `socketpair` worker identity, pooled tools & `services:`/`acdd up`, JSON-snapshot dual-plane `/metrics` & OTLP, warm `acdd-code --gw`, 3-tier `mem://*` + ContextUnity episodes, and `--incoming` HMAC / token-bound HTTP MCP |
| **`ui`** | `docs/specs/ui/` | `UI` | `crates/acdd-ui` (`acdd-ui`) | `UI-001..002` | Zero-`rusqlite` client-only operator plane: local `.acdd/state-snapshot.json` + CAS + subprocess/IPC `ratatui` TUI, Web Live Gate Board, 3-view Canvas Architecture Map, Task Diff Viewer & Span Waterfall (`UI-001`), plus L4 gateway client, Linux Wayland `ksni` Tray + attestation prompts, 60s QR pairing, and Mobile PWA + VAPID Web Push (`UI-002`) |
| **`backlog`** | `docs/specs/backlog/` | `CORE`, `CODE`, `STATE`, `SEC`, `ADAPT`, `PLAN` | Cross-organ (`roadmap: false`) | `CORE-010`, `CODE-010..014`, `STATE-010..014`, `SEC-010`, `ADAPT-001..002`, `PLAN-001..004` | Windows native & case-insensitive FS parity, Lua/QML profiles, structured OpenAPI/SQL/Proto/Glossary linking, `bumpalo`/Salsa `Durability`/sharded-table/kill-criterion `Scope Graphs`, L4–L5 lineage & anomaly discovery, `Djinn` Lvl2 orchestration (`STATE-012..014`, `CODE-014` — declarative policy/envelope/`SecretRef`, active `System 0/1/2` supervisor + `mem://*` journal + `Context Capsule`, domain-agnostic `wishlist`/`slice` + `TerritoryGraphCapability`), incident ledger & CI SARIF PR gate, optional `store-postgres` + `LISTEN/NOTIFY`, L7 TLS/registry proxy + instruction pinning + `libkrun` microVM, voice/messaging adapters, remote MCP stdio/HTTP bridge with CAS spill, and research studies |
| **`audits`** | `docs/specs/audit/` | `AUD` | Cross-organ (`roadmap: false`) | `AUD-001..005` | First-class codebase audit scopes (`audit.yaml` spec & workflow, [ADR 0023](../adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)) with mandatory `lint_guard`, `affected_paths` matching (`audit.relevant_findings`), `integration_review` closure (`audit.closure`), and native archival to `docs/specs/audit/archive/` |

## Parallel DAG & Lifecycle Commands

Follow [AGENTS.md](AGENTS.md) for strict `SpecDocument` frontmatter (`track`, `binary`, `release`, `supersedes`), task-level `max_net_loc`, `<spec_id>:<task_ref>` cross-spec task dependencies, and parallel-safe scope rules.

- View parallel waves and track badges: `acdd roadmap [--tasks] [--group-by track] [--spec <organ>] [--ready]`
- Filter by track or binary: `acdd roadmap --field track=gw --tasks` / `acdd roadmap --field binary=acdd-ui --tasks`
- Validate schemas, `protected_paths`, and DAG integrity: `acdd validate`
- Start an admitted specification (`max_concurrency: 4` parallel task worktrees): `acdd start <spec_path> --worktree`
