---
id: UI-001-local-tui-architecture-map-and-diff-viewer
title: "Local crates/acdd-ui ([[bin]] acdd-ui): ratatui TUI, offline Web Live Gate Board, Architecture Map Canvas, Roadmap/Docs, and loopback Task Diff Viewer"
spec: contract
status: planned
track: ui
binary: acdd-ui
release: "v0.10"
supersedes:
  - AC-007-webui-board
  - UX-007-webui-architecture-map-and-diff-viewer
depends_on:
  - CAS-001-chunked-stream-store-and-scrubbing
  - STATE-003-reactive-zero-daemon-core-and-child-runs
  - "CODE-001-standalone-acdd-code-extraction-and-linter-unification:code-provider-server-entrypoints-and-spectrum-map"
  - CORE-003-wave2-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-ui/AGENTS.md
  - crates/acdd-ui/src/lib.rs
  - crates/acdd-ui/src/main.rs
  - crates/acdd-ui/src/cli/
  - crates/acdd-ui/src/client/mod.rs
  - crates/acdd-ui/src/client/state.rs
  - crates/acdd-ui/src/client/cas_tail.rs
  - crates/acdd-ui/src/client/dispatch.rs
  - crates/acdd-ui/src/model/
  - crates/acdd-ui/src/tui/
  - crates/acdd-ui/src/web/mod.rs
  - crates/acdd-ui/src/web/server/
  - crates/acdd-ui/src/web/api/
  - crates/acdd-ui/src/web/board/
  - crates/acdd-ui/src/web/map/
  - crates/acdd-ui/src/web/diff/
  - crates/acdd-ui/src/web/spans/
  - crates/acdd-ui/src/assets/mod.rs
  - crates/acdd-ui/src/assets/board/
  - crates/acdd-ui/src/assets/map/
  - crates/acdd-ui/src/assets/diff/
  - crates/acdd-ui/tests/local_ui_matrix.rs
  - docs/reference/cli-acdd-ui.md
invariants:
  - 'INV-UI-HEADLESS-SEPARATION: `crates/acdd-ui` links zero `rusqlite`, `acdd-cas`, `blake3`, or `zstd` crates (enforced by `.acdd/lint/rules-ui.yaml` and `CORE-001` frozen deps) and never opens `.acdd/state.sqlite` or `.acdd/code-map.sqlite` directly; local zero-daemon views read confined `.acdd/state-snapshot.json` and plain `live.log`/`traces.jsonl` via `acdd_core::fs::open_confined` (never creating missing files), shell out to `acdd-cas` CLI (permitted under `ARCH-SUBPROCESS-CONFINED` `crates/acdd-ui/src/client/**`) for chunk materialization, and delegate point queries/commands (`acdd status|show|roadmap --format json`, `acdd approve|reject --claim-revision N`, and `acdd-code` `Spectrum` map projections) over subprocess/IPC (`INV-LOCAL-SWARM-SINGLE-WRITER`).'
  - 'INV-ZERO-FRAMEWORK-DEPS: Local TUI (`ratatui`) and offline Desktop Web UI (`acdd-ui web` bound to `127.0.0.1` by default) embed 100% of HTML/CSS/JS/Canvas/SVG locally with zero external CDNs, NPM packages, `rusqlite`, or `tree-sitter` crates.'
  - 'INV-LOCAL-WEB-READONLY-CONFINEMENT: `acdd-ui web` rejects `POST`/`PUT`/`DELETE` mutations with `405`, malformed cursors with `400`, serves `/api/docs` strictly over `acdd.yaml`-admitted Markdown via `open_confined` + `WorkspacePathPolicy` (`403`/`404` on raw code, `.env`, `.acdd/*.sqlite`, or `../`), and serves `/api/diff` strictly on loopback `127.0.0.1` with loopback `Host`/`Origin` checks, task `scope` confinement, `--no-ext-diff --no-textconv`, and byte/line caps.'
acceptance_criteria:
  - 'AC-1: GIVEN `acdd-ui tui` on a local workspace without `acdd-gw` running, WHEN active runs, CAS `live.log` tails, and parked `mode: manual` gates are inspected, THEN `cargo tree -p acdd-ui` shows zero `rusqlite` edges, `.acdd/state-snapshot.json` reads cleanly via confined `O_NOFOLLOW` without creating missing files, CAS tailing streams smoothly, point queries delegate to `acdd status|show|roadmap --format json` / `acdd-code`, and Approve/Reject executes via `acdd approve|reject --claim-revision N` with CAS safety.'
  - 'AC-2: GIVEN `acdd-ui web` on `127.0.0.1`, WHEN the Live Gate Board, click-on-gate Node Inspector (`linear | parallel | swarm` DAG, `context_tokens`/`reuse_count`/`session_action`, node-filtered `@mention` SSE with lag recovery, verify logs), Architecture Map (`communities | files | symbols` zoom caps, PageRank, complexity, coupling, Kosaraju cycles, `dead_tails`, Planned-Specs Blast-Radius, Live Agent Lens, GraphML/JSON parity with `acdd query export`), `/api/roadmap`, `/api/docs`, Span Waterfall, and `/api/diff` are queried, THEN `POST` routes return `405`, bad cursors return `400`, sensitive/unadmitted paths return `403`/`404`, and non-loopback `--bind` disables `/api/diff` with `403`.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# UI-001: Local `crates/acdd-ui` (`[[bin]] acdd-ui`): `ratatui` TUI, offline Web Live Gate Board, Architecture Map Canvas, Roadmap/Docs, and loopback Task Diff Viewer

`UI-001` delivers the local zero-daemon operator console of **Track `ui` in Wave 3** ([ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md), absorbing `AC-007`'s Web UI board and `UX-007`'s Architecture Map, Roadmap/Docs viewer, and loopback Diff Viewer). Because `UI-001` links zero `rusqlite` — reading local `.acdd/state-snapshot.json`, reading `live.log`/`traces.jsonl` via `open_confined` or `acdd-cas` CLI, and delegating point queries/commands to `acdd` and `CODE-001`'s `Spectrum` map projection over subprocess/IPC (without needing `GW-001` or `GW-002`) — it runs in Wave 3 in parallel with `GW-002`, `CODE-003`, and `STATE-004` across strictly disjoint `crates/acdd-ui/` paths.

## Quantified Baseline and Target

| Surface | Measured Baseline (`v0.9.5`) | `UI-001` Target |
|---|---|---|
| Local TUI & zero-daemon Web UI | CLI text output only | **`ratatui` dashboard** + **offline single-binary `acdd-ui web`** (`127.0.0.1` default, `405` on mutations) |
| Live Gate Board & Node Inspector | No DAG or live `@mention` UI | **`linear \| parallel \| swarm` DAG**, **AG-UI-compatible** SSE `/events` (`RUN_STARTED`/`STEP_*`/`STATE_*`/`CUSTOM`) + **A2UI** Trusted Catalog JSON payloads (zero HTML/JS) with lag recovery, `context_tokens`/CAS tail/waterfall |
| Architecture Map & Graph Export | Raw JSON `analyze` only | **3 zoom tiers (`communities \| files \| symbols`)** with node/edge caps, 6 overlays, **`GraphML`/`JSON` parity** |
| Roadmap, Confined Docs & Task Diff | Manual CLI / `git diff` | **`/api/roadmap`**, `open_confined` **`/api/docs`**, loopback task-scoped **`/api/diff`** (`--no-ext-diff`, byte/line caps) |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | `crates/acdd-ui` carries zero `tree-sitter*` or `rusqlite` dependencies; manifests and `install.sh` are owned by `CORE-001`. |
| [ADR 0020](../../adr/0020-local-swarm-authority-and-three-tier-memory-bus.md) | Zero-daemon queries and approvals read `.acdd/state-snapshot.json` and invoke `acdd status\|show\|roadmap --format json` / `acdd approve\|reject --claim-revision N` via subprocess/IPC rather than opening `.acdd/state.sqlite` directly. |
| [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md) | All human UI views live in `crates/acdd-ui`; `acdd-gw` remains 100% headless. |

## Tasks in this milestone

### task: ui-readonly-state-reader-and-command-dispatch

```yaml
task_ref: ui-readonly-state-reader-and-command-dispatch
target: "Implement zero-rusqlite local .acdd/state-snapshot.json reader (confined O_NOFOLLOW regular-file read validating schema_version via SchemaVersionRegistry), plain live.log/traces.jsonl confined tailer + acdd-cas CLI chunk reader (under ARCH-SUBPROCESS-CONFINED client/** via acdd_core::platform::sys::SiblingBinary, zero acdd-cas Cargo dep), and subprocess/IPC query + command dispatcher (acdd status|show|roadmap --format json, acdd approve|reject --claim-revision N, and acdd-code Spectrum map projections via SiblingBinary + Charon/Styx graceful shutdown) in crates/acdd-ui/src/{client,model}/ (Tasks 1-5 keep internal items pub(crate) until ui-local-e2e-and-cli-docs wires cli/ and main.rs so unused_public_api = 0)"
contract_revision: 2
depends_on: []
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-ui/src/lib.rs
  - crates/acdd-ui/src/client/mod.rs
  - crates/acdd-ui/src/client/state.rs
  - crates/acdd-ui/src/client/cas_tail.rs
  - crates/acdd-ui/src/client/dispatch.rs
  - crates/acdd-ui/src/model/
invariants:
  - 'INV-UI-HEADLESS-SEPARATION: Links zero `rusqlite` and never opens `.acdd/*.sqlite` or creates missing snapshot files; reads `.acdd/state-snapshot.json` via confined `O_NOFOLLOW` and delegates point queries/commands via subprocess/IPC.'
acceptance_criteria:
  - 'AC-1: Missing `.acdd/state-snapshot.json` yields empty state without creating files, CAS tailing tracks `live.log`/`traces.jsonl` chunk offsets cleanly, `acdd status|show|roadmap --format json` and `acdd-code` `Spectrum` projections parse deterministically, and `claim_revision` mismatches fail closed.'
status: planned
subtasks:
  - subtask_ref: snapshot-reader-and-cas-tail-clients
    title: "Implement confined O_NOFOLLOW .acdd/state-snapshot.json reader and CAS-001 live.log/traces.jsonl chunk tailer"
  - subtask_ref: subprocess-query-and-approve-dispatcher
    title: "Implement subprocess/IPC dispatcher for acdd status|show|roadmap --format json, acdd approve|reject --claim-revision N, and acdd-code Spectrum projections"
```

### task: ratatui-multi-workspace-dashboard

```yaml
task_ref: ratatui-multi-workspace-dashboard
target: "Implement ratatui terminal dashboard (acdd-ui tui) rendering multi-workspace run status, gate/claim inspector, live.log/CAS chunk streaming, @mention thread view, and keyboard-driven CAS-safe approve/reject"
contract_revision: 1
depends_on:
  - ui-readonly-state-reader-and-command-dispatch
tags:
  - default
max_net_loc: 420
scope:
  - crates/acdd-ui/src/lib.rs
  - crates/acdd-ui/src/tui/
invariants:
  - 'INV-ZERO-FRAMEWORK-DEPS: Renders interactively over `ratatui` using strictly read-only client state and `dispatch.rs` commands.'
acceptance_criteria:
  - 'AC-1: Headless terminal buffer tests verify workspace switching, live CAS log tail scrolling, `@mention` filtering, and `claim_revision` approval dispatch.'
status: planned
subtasks:
  - subtask_ref: tui-layout-workspace-and-log-panes
    title: "Build ratatui multi-workspace summary, gate list, and scrolling CAS live.log tail panes"
  - subtask_ref: tui-mention-and-manual-approval-actions
    title: "Add keyboard-driven @mention stream inspection and claim_revision-guarded Approve/Reject dialogs"
```

### task: embedded-web-server-live-gate-board-and-sse

```yaml
task_ref: embedded-web-server-live-gate-board-and-sse
target: "Implement loopback-default HTTP/SSE server (127.0.0.1, 405 on mutations, 400 on bad cursors, AG-UI-compatible SSE /events envelope with Last-Event-ID lag recovery), Live Gate Board + Node Inspector, and confined /api/roadmap + /api/docs endpoints in crates/acdd-ui/src/{web/server,web/api,web/board,assets/board}/"
contract_revision: 2
depends_on:
  - ratatui-multi-workspace-dashboard
tags:
  - default
max_net_loc: 440
scope:
  - crates/acdd-ui/src/lib.rs
  - crates/acdd-ui/src/web/mod.rs
  - crates/acdd-ui/src/web/server/
  - crates/acdd-ui/src/web/api/
  - crates/acdd-ui/src/web/board/
  - crates/acdd-ui/src/assets/mod.rs
  - crates/acdd-ui/src/assets/board/
invariants:
  - 'INV-LOCAL-WEB-READONLY-CONFINEMENT: `acdd-ui web` binds `127.0.0.1` by default, returns `405` for non-GET/HEAD routes, and confines `/api/docs` strictly to `acdd.yaml`-admitted Markdown via `open_confined`.'
acceptance_criteria:
  - 'AC-2: `POST` returns `405`, malformed cursors return `400`, `/api/docs` rejects `src/main.rs`/`.env`/`../` with `403`/`404`, SSE `/events` emits AG-UI-compatible event envelopes (`RUN_STARTED`/`STEP_STARTED`/`STEP_FINISHED`/`STATE_SNAPSHOT`/`STATE_DELTA`/`CUSTOM`) carrying declarative A2UI Trusted Catalog JSON cards (zero executable HTML/JS) and recovers cleanly on slow-client lag, and the Live Gate Board renders `linear | parallel | swarm` DAGs + Node Inspector.'
status: planned
subtasks:
  - subtask_ref: loopback-http-sse-server-roadmap-and-docs-api
    title: "Implement 127.0.0.1 HTTP router, bounded AG-UI-compatible SSE /events with lag recovery, GET /api/roadmap, and confined GET /api/docs"
  - subtask_ref: live-gate-board-and-node-inspector-ui
    title: "Build zero-dependency Live Gate Board (linear/parallel/swarm DAG) and click-on-gate Node Inspector UI with bounded live log tail (<= 32 KiB)"
```

### task: canvas-architecture-map-and-graph-export

```yaml
task_ref: canvas-architecture-map-and-graph-export
target: "Implement interactive HTML5 Canvas/SVG Architecture Map (communities|files|symbols zoom caps, PageRank, complexity, coupling, Kosaraju cycles, dead_tails, Planned-Specs Blast-Radius, Live Agent Lens, bidirectional Map<->Docs) and GraphML/JSON export parity with acdd query export"
contract_revision: 1
depends_on:
  - embedded-web-server-live-gate-board-and-sse
tags:
  - default
max_net_loc: 420
scope:
  - crates/acdd-ui/src/web/mod.rs
  - crates/acdd-ui/src/web/map/
  - crates/acdd-ui/src/assets/mod.rs
  - crates/acdd-ui/src/assets/map/
invariants:
  - 'INV-ZERO-FRAMEWORK-DEPS: Renders 3-tier `Spectrum` projections with per-zoom node/edge caps and zero external JS/NPM dependencies while filtering sensitive paths via `WorkspacePathPolicy`.'
acceptance_criteria:
  - 'AC-2: `GET /api/map` enforces per-zoom node/edge limits, omits sensitive paths and raw code, supports all 6 overlays + Live Agent Lens SSE pulses, and `GET /api/map?format=graphml` matches `acdd query export` output.'
status: planned
subtasks:
  - subtask_ref: spectrum-map-api-and-graphml-route
    title: "Implement GET /api/map?view=communities|files|symbols&format=json|graphml with zoom caps and WorkspacePathPolicy filtering"
  - subtask_ref: canvas-map-overlays-and-live-lens
    title: "Build zero-dependency Canvas/SVG map renderer with PageRank, complexity, cycles, dead_tails, Planned-Specs Blast-Radius, and Live Agent Lens"
```

### task: task-diff-viewer-and-span-waterfall

```yaml
task_ref: task-diff-viewer-and-span-waterfall
target: "Implement loopback-only task-scoped GET /api/diff (Host/Origin loopback guard, fail-closed on non-loopback --bind, task scope confinement via canonical acdd_core::git::GitWorktree::diff_hunks (single diff owner, --no-ext-diff --no-textconv and byte/line caps) and W3C traces.jsonl Span Waterfall drawer"
contract_revision: 1
depends_on:
  - canvas-architecture-map-and-graph-export
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-ui/src/web/mod.rs
  - crates/acdd-ui/src/web/diff/
  - crates/acdd-ui/src/web/spans/
  - crates/acdd-ui/src/assets/mod.rs
  - crates/acdd-ui/src/assets/diff/
invariants:
  - 'INV-LOCAL-WEB-READONLY-CONFINEMENT: `/api/diff` rejects non-loopback `--bind` or bad `Host`/`Origin` with `403`, filters strictly to task admitted `scope` + `WorkspacePathPolicy`, and enforces `--no-ext-diff --no-textconv` and byte/line caps.'
acceptance_criteria:
  - 'AC-2: Out-of-scope files never appear in `/api/diff`, oversized/binary patches truncate cleanly, non-loopback `--bind` returns `403`, and Span Waterfall renders `traces.jsonl` hierarchies in the Node Inspector.'
status: planned
subtasks:
  - subtask_ref: loopback-task-scoped-diff-endpoint
    title: "Implement loopback-only GET /api/diff?run=...&task=... with scope confinement, --no-ext-diff --no-textconv, and byte/line caps"
  - subtask_ref: span-waterfall-and-diff-drawer-ui
    title: "Build W3C Span Waterfall endpoint/UI and unified Task Diff drawer wired into Node Inspector and Map Changed overlay"
```

### task: ui-local-e2e-and-cli-docs

```yaml
task_ref: ui-local-e2e-and-cli-docs
target: "Wire acdd-ui [[bin]] CLI (tui, web --bind, describe-manifest publishing the Class 3 BinaryManifestBundle ExtensionManifest for ui + binary-gated ui: config_schema per ADR 0023) under crates/acdd-ui/src/{cli/,lib.rs,main.rs} (matching ARCH-CLAP-SINGLE-OWNER, returning std::process::ExitCode from main.rs via acdd_core::platform::sys::render_cli_error with zero std::process::exit(), and zero unused_public_api), add crates/acdd-ui/tests/local_ui_matrix.rs covering TUI, confined O_NOFOLLOW state-snapshot.json reads (zero rusqlite), subprocess query/approve dispatch, 405/400/403 security guards, Map/GraphML, Docs confinement, SSE lag recovery, and loopback Diff scoping, and rewrite crates/acdd-ui/AGENTS.md (Client-Only Operator Plane + ADR 0021/0023) + docs/reference/cli-acdd-ui.md"
contract_revision: 2
depends_on:
  - ratatui-multi-workspace-dashboard
  - canvas-architecture-map-and-graph-export
  - task-diff-viewer-and-span-waterfall
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-ui/AGENTS.md
  - crates/acdd-ui/src/lib.rs
  - crates/acdd-ui/src/main.rs
  - crates/acdd-ui/src/cli/
  - crates/acdd-ui/tests/local_ui_matrix.rs
  - docs/reference/cli-acdd-ui.md
invariants:
  - 'INV-LOCAL-WEB-READONLY-CONFINEMENT: Every negative security bound (`405` mutation, `403` non-loopback diff, `403`/`404` docs escape, missing snapshot non-creation) has an automated matrix test.'
acceptance_criteria:
  - 'AC-1, AC-2: All `local_ui_matrix` suites and `acdd docs check` pass with zero `/tmp` leaks.'
status: planned
subtasks:
  - subtask_ref: local-ui-security-and-rendering-matrix
    title: "Author crates/acdd-ui/tests/local_ui_matrix.rs and synthetic --demo / ACDD_UI_DEMO=1 generator covering TUI, Board, Map/GraphML, Docs, Diff, and SSE lag recovery without live daemons"
  - subtask_ref: cli-acdd-ui-reference-doc
    title: "Author docs/reference/cli-acdd-ui.md documenting acdd-ui tui and local acdd-ui web flags and views"
```

## Negative boundaries

- Zero `rusqlite` or SQL dependencies and zero direct opens of `.acdd/state.sqlite` or `.acdd/code-map.sqlite` inside `crates/acdd-ui` (and zero missing-snapshot file creation).
- No `POST`/`PUT`/`DELETE` state mutations or mobile PWA/VAPID/QR pairing in `UI-001` (strictly `405` here; remote authenticated controls belong to `UI-002`).
- No `INSTALL.md` or `Cargo.toml` edits in `UI-001` (owned by `CORE-001`).
- No external JS/CSS/NPM/CDN assets, `tree-sitter*` crates, or Linux-only `ksni` Tray dependencies in `UI-001` (ensuring seamless cross-platform Wave 3 builds on Linux and macOS).

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: Covers local TUI, zero-daemon `.acdd/state-snapshot.json` + CAS + subprocess/IPC dispatch, offline Web Live Gate Board + Node Inspector, Architecture Map (3 tiers, 6 overlays, Live Agent Lens, GraphML parity), `/api/roadmap`, confined `/api/docs`, Span Waterfall, loopback `/api/diff`, integration tests, and CLI reference across 6 tasks in 4 waves (width 2).
- **Correctness**: Preserves every `AC-007` and `UX-007` security bound (`405`/`400`/`403`/`404`, SSE lag recovery, zoom caps, `--no-ext-diff --no-textconv`, byte/line caps, `open_confined`, confined `O_NOFOLLOW` snapshot reads with zero `rusqlite`).
- **Coherence**: Runs cleanly in Wave 3 disjoint from `GW-002`, `CODE-003`, and `STATE-004`, preparing the exact local Web/client foundation extended in Wave 4 by `UI-002`.
