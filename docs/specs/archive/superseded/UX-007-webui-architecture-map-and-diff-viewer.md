---
id: UX-007-webui-architecture-map-and-diff-viewer
title: "Offline Web UI: Architecture Map Canvas, Live Agent Lens, Specs/Roadmap, Docs, and Task Diff Viewer"
doc_type: contract
status: cancelled
cancellation_reason: "superseded by CODE-001, UI-001"
depends_on:
  - AC-007-unified-observability-board-otlp-and-metrics
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/telemetry.rs
  - crates/acdd-index/src/db/mod.rs
  - crates/acdd-index/src/db/map.rs
  - crates/acdd-state/src/git_ops/
  - crates/acdd-state/src/observability/
  - src/observability/
  - src/cli/serve.rs
  - tests/acdd/
  - docs/reference/
  - ROADMAP.md
  - CHANGELOG.md
  - docs/milestones/UX-007-webui-architecture-map-and-diff-viewer.md
invariants:
  - 'INV-ZERO-FRAMEWORK-DEPS: Render the offline Architecture Map Canvas/SVG, Specs/Roadmap, Docs Reader, and Task Diff views in `src/observability/page.html` using standard library / existing workspace crates (`petgraph` in `acdd-index`) with zero new web, JS/NPM, or CDN dependencies.'
  - 'INV-SECURITY-LOOPBACK-AND-REDACTION: Enforce `WorkspacePathPolicy` / sensitive-path exclusion and `open_confined` checks on `/api/map` and `/api/docs` (admitting only configured `docs:` and `specs:` Markdown files); allow read-only `/api/diff` strictly on loopback `127.0.0.1` with `Host`/`Origin` loopback checks and scoped exclusively to the target task admitted scope (refusing non-loopback `--bind` without `AC-009` auth, oversized/binary patches, and arbitrary workspace files).'
  - 'INV-STATE-NO-INDEX: Host read-only code-map graph analytics in `crates/acdd-index/src/db/map.rs` and compose `acdd-index` + `acdd-state` projections strictly in `src/observability/http.rs`.'
acceptance_criteria:
  - 'AC-01: GIVEN an indexed workspace served by `acdd serve --webui`, WHEN `GET /api/map?view=communities|files|symbols` is queried, THEN it returns read-only PageRank centrality, deterministic AST complexity, fan-in/fan-out coupling, Kosaraju cycle flags, and `dead_tails` counts filtered through `WorkspacePathPolicy` (zero raw source snippets or sensitive paths), supports a Planned Specs Blast-Radius overlay, and `GET /events` streams Live Agent Lens pulses highlighting active task scopes and tool targets in the offline HTML5 Canvas/SVG map.'
  - 'AC-02: GIVEN a single workspace served by `acdd serve --webui`, WHEN `GET /api/roadmap` and `GET /api/docs` / `GET /api/docs/content?path=...` are queried, THEN `/api/roadmap` returns `StateQuery::Roadmap` waves/overlaps/task statuses and `/api/docs` serves strictly `acdd.yaml`-admitted Markdown via `open_confined` (rejecting raw code, sensitive paths, and `../` escapes with `403`/`404`); WHEN `GET /api/diff?run=<id>&task=<ref>` is queried on loopback `127.0.0.1` with loopback `Host`/`Origin`, THEN it returns bounded unified diff hunks strictly confined to that task scope (refusing non-loopback `--bind` without `AC-009` auth with `403`).'
  - 'AC-03: GIVEN an indexed workspace, WHEN `acdd query export --format json|graphml` or `GET /api/map?format=graphml` runs, THEN both serialize the exact same `crates/acdd-index/src/db/map.rs` projection (`INV-SINGLE-OWNER`) into valid Property Graph JSON or GraphML with node/edge metrics and `WorkspacePathPolicy` filtering (zero sensitive paths or raw source bodies).'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
---

# UX-007: Offline Web UI — Architecture Map Canvas, Live Agent Lens, Specs/Roadmap, Docs, and Task Diff Viewer

Extends the read-only loopback `acdd serve --webui` foundation delivered by [AC-007](AC-007-unified-observability-board-otlp-and-metrics.md) with rich interactive code-map, roadmap, confined docs, and task-scoped diff views without blocking `AC-010` (ACP connector) or `AC-008` (reactive core).

## Tasks in this milestone

### task: architecture-map-and-live-lens

```yaml
task_ref: architecture-map-and-live-lens
target: "Compute read-only PageRank centrality, deterministic AST complexity, coupling, cycle SCC, and dead-tail projections in crates/acdd-index/src/db/map.rs, expose GET /api/map and SSE live agent lens pulses in src/observability/http.rs, and render an interactive zoomable Architecture Map view in src/observability/page.html"
subtasks:
- subtask_ref: codemap-pagerank-and-complexity-aggregator
  title: "Add read-only module/community, file, and symbol map queries with power-iteration PageRank, AST branch complexity, fan-in/fan-out coupling, Kosaraju cycle flags, dead_tails counts, and WorkspacePathPolicy sensitive-path filtering without source snippets"
- subtask_ref: map-api-and-sse-live-lens
  title: "Expose GET /api/map?view=communities|files|symbols&module=...&signal=... in src/observability/http.rs composing acdd-index map analytics (including Planned Specs Blast-Radius via indexed spec doc_edges + owners/scope + impact traversal) with acdd-state active task scopes and traces.jsonl SSE lens pulses while preserving INV-STATE-NO-INDEX"
- subtask_ref: interactive-canvas-map-and-overlays
  title: "Add an offline zero-dependency HTML5 Canvas/SVG Architecture Map tab to src/observability/page.html supporting zoom drill-down, Complexity/PageRank/Dead/Cycles/Planned-Blast-Radius overlays (filterable by roadmap specs vs proposals), and live agent lens highlights with tests/acdd/observability.rs seams"
contract_revision: 1
tags:
- default
depends_on: []
scope:
- crates/acdd-core/src/telemetry.rs
- crates/acdd-index/src/db/mod.rs
- crates/acdd-index/src/db/map.rs
- src/observability/mod.rs
- src/observability/http.rs
- src/observability/page.html
- tests/acdd/observability.rs
status: planned
```

- **Wave**: `0` | **Budget**: `~500` net prod LOC. Proves `/api/map` ranks hub modules above leaves via deterministic PageRank, flags synthetic cycle/`dead_tail` fixtures, omits sensitive paths and raw source bodies, and emits SSE lens pulses on trace appends.

### task: readonly-graph-export

```yaml
task_ref: readonly-graph-export
target: "Add read-only Property Graph JSON and GraphML serializers over the canonical crates/acdd-index/src/db/map.rs projection and expose them via acdd query export --format json|graphml and GET /api/map?format=graphml with WorkspacePathPolicy filtering and zero raw source bodies"
contract_revision: 1
tags:
- default
depends_on:
- architecture-map-and-live-lens
scope:
- crates/acdd-index/src/db/map.rs
- src/cli/args.rs
- src/cli/dispatch_code.rs
- src/observability/http.rs
- tests/acdd/observability.rs
- docs/reference/
status: planned
```

- **Wave**: `1` | **Budget**: `~200` net prod LOC. Reuses the single `db/map.rs` projection (`INV-SINGLE-OWNER`) with zero new XML/graph crate dependencies; proves valid GraphML/JSON output and sensitive-path redaction.

### task: roadmap-docs-and-diff-viewer

```yaml
task_ref: roadmap-docs-and-diff-viewer
target: "Expose read-only GET /api/roadmap, confined GET /api/docs, and loopback-only task-scoped GET /api/diff in src/observability/http.rs (backed by StateQuery::Roadmap and crates/acdd-state/src/git_ops/), render the Specs, Roadmap, Docs Reader, and Task Diff views in src/observability/page.html, and update docs/reference/"
subtasks:
- subtask_ref: readonly-roadmap-and-admitted-docs-api
  title: "Add GET /api/roadmap (Wave 0..N DAG, scope overlaps, active/archived specs, task statuses) and strictly confined GET /api/docs + GET /api/docs/content?path=... (open_confined + WorkspacePathPolicy admitting only acdd.yaml docs and specs roots plus code-map doc citations, rejecting raw code and sensitive paths)"
- subtask_ref: task-scoped-diff-api-and-guard
  title: "Add read-only task-scoped diff helper in crates/acdd-state/src/git_ops/ and expose loopback-only GET /api/diff?run=...&task=... (Host/Origin loopback guard, fail closed on non-loopback --bind without auth, confined strictly to task container_scope + WorkspacePathPolicy between base_head and candidate/deliver commit with byte/line caps and --no-ext-diff)"
- subtask_ref: specs-roadmap-docs-and-diff-webui
  title: "Add offline Specs & Roadmap tab, Markdown Document Viewer with bidirectional Map <-> Docs navigation, and unified Task Diff drawer wired into the Live Gate Board Node Inspector and Map Changed overlay in src/observability/page.html with tests/acdd/observability.rs seams"
contract_revision: 1
tags:
- default
depends_on:
- architecture-map-and-live-lens
scope:
- crates/acdd-core/src/telemetry.rs
- crates/acdd-state/src/git_ops/
- crates/acdd-state/src/observability/
- src/observability/mod.rs
- src/observability/http.rs
- src/observability/page.html
- src/cli/serve.rs
- tests/acdd/observability.rs
- docs/reference/
status: planned
```

- **Wave**: `1` | **Budget**: `~500` net prod LOC. Proves `/api/docs` rejects `src/main.rs`, `.env`, and `../` escapes with `403`/`404`, `/api/diff` rejects non-loopback `--bind` or bad `Host`/`Origin` with `403`, and `/api/diff` omits any modified file outside the target task's admitted scope.
