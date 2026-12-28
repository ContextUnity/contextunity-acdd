---
title: "ADR 0021: Operator UI Separation, Dual-Plane Telemetry, and Organ-Scoped docs/specs/ Layout"
doc_type: adr
status: accepted
---

# ADR 0021: Operator UI Separation, Dual-Plane Telemetry, and Organ-Scoped `docs/specs/` Layout

## Status

Accepted for the `v0.10` architecture. Amends documentation collection layout conventions in [ADR 0014](0014-declarative-spec-schemas-and-items.md).

## Context

1. Embedding interactive browser dashboards, Wayland desktop tray dependencies, and VAPID push endpoints inside the headless gateway (`acdd-gw`) bloats CI and build servers.
2. Allowing every `acdd` CLI/MCP process to bind `/metrics` or re-export peer metrics causes port collisions and Prometheus double counting across shared `~/.acdd/cas/` and worktrees.
3. Flat `docs/milestones/` and `docs/plans/` directories mix 25+ active and deferred items across six distinct architectural organs (`core`, `code`, `state`, `cas`, `gw`, `ui`), obscuring ownership and critical-path waves.

## Decision

### 1. Strict Human UI (`acdd-ui`) vs. Machine HTTP (`acdd-gw`) Separation

- **`acdd-gw` stays 100% headless**: Its HTTP surface serves machine telemetry and ingress exclusively (`GET /metrics`, W3C OTLP span shipping, `--incoming` HMAC webhooks, and optional streamable HTTP MCP).
- **`acdd-ui` owns all human operator surfaces (`INV-UI-HEADLESS-SEPARATION`)**: Terminal dashboard (`ratatui` TUI), Linux Wayland Tray (`#[cfg(target_os = "linux")]` `ksni` + `notify-rust` with interactive Approve/Reject and native `acdd-ui` peer attestation dialogs — without requiring a system Polkit daemon), zero-framework Desktop Web UI (`127.0.0.1` by default: Live Gate Board, 3-view Canvas Architecture Map over `acdd-code` `Spectrum`, confined `--no-ext-diff --no-textconv` Task Diff Viewer, Span Waterfall), and Mobile PWA (metadata-redacted VAPID ECDSA P-256 Web Push + 60-second `acdd-ui pair` QR session exchange).
- `acdd-ui` links **zero `rusqlite` or SQL crates** and never opens `.acdd/state.sqlite` or `.acdd/code-map.sqlite` directly. It connects as an L4/IPC client to `acdd-gw` when available, or operates in zero-daemon local mode by reading `.acdd/state-snapshot.json` (atomically emitted by `TelemetryTap` under `.acdd/state-snapshot.lock` with monotonic `WriteSeq` ordering), tailing `live.log` / `traces.jsonl` chunks via `acdd-cas`, and delegating point queries and mutations (`acdd status|show|roadmap --format json`, `acdd approve|reject --claim-revision N`, and `acdd-code` `Spectrum` map projections) over subprocess/IPC.

### 2. Dual-Plane Host Prometheus Telemetry Without Double Counting or SQLite Coupling

When `acdd-gw` is enabled (`gw: true | { ... }`) on a host, it links **zero `rusqlite` or SQL crates**, subscribes `gw.metrics` / `gw.otlp` onto the Class 1 `Impulse` telemetry bus ([ADR 0023](0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)), and exposes **one** `GET /metrics` endpoint serving bounded-cardinality metrics (zero `run_id`, blob hash, or file-path labels) across two strictly local planes:

1. **Per-Workspace Plane (`acdd_*`, label `{workspace="<id>", workflow, gate}`)**: Read on scrape via confined `O_NOFOLLOW` regular-file reads of `.acdd/state-metrics.json` (atomically updated on state commits by `acdd` `TelemetryTap` under monotonic `WriteSeq` guard) and `.acdd/codemap-metrics.json` (atomically updated on cold build / delta publication by `acdd-code`), never creating missing files and folding linked worktrees under their primary workspace ID so switching `acdd` from SQLite to Postgres requires zero changes in `acdd-gw`.
2. **Per-Host Infrastructure Plane (`acdd_gw_*`, `acdd_cas_*`, `acdd_code_worker_*`, label `{host="<node_id>"}` + `{caller_workspace="<id>"}`)**: Reports local `~/.acdd/cas/` storage, pooled tool/code worker counters, and L4 peer traffic exactly once per host, never re-exporting remote peer metrics.

### 3. Organ-Scoped Specification Hierarchy (`docs/specs/`)

Repository specifications move from `docs/milestones/` and `docs/plans/` into organ-owned collections under `docs/specs/` configured in `acdd.yaml`:

- Active roadmap organs (`roadmap: true`):
  - `docs/specs/core/` (`CORE-NNN`, `SEC-NNN`)
  - `docs/specs/code/` (`CODE-NNN`)
  - `docs/specs/state/` (`STATE-NNN`)
  - `docs/specs/cas/` (`CAS-NNN`)
  - `docs/specs/gw/` (`GW-NNN`)
  - `docs/specs/ui/` (`UI-NNN`)
- Non-roadmap collections (`roadmap: false`, still validated by `acdd validate` and `acdd docs check`):
  - `docs/specs/backlog/` (`CODE-010+`, `STATE-010+`, `SEC-010+`, `ADAPT-NNN`, `PLAN-NNN`) for deferred capabilities and research studies (numbered `010+` on shared prefixes to avoid `acdd draft` collisions).
  - `docs/specs/archive/` (bound transitionally to `specs.history` until `STATE-002` activates `roadmap.archive_dirs` under [ADR 0023](0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)) holding all closed `v0.1..v0.9.5` contracts plus `docs/specs/archive/superseded/` preserving cancelled pre-cutover `v0.9.x` planned contracts verbatim; active organ specs archive into `docs/specs/<organ>/archive/` upon terminal `handoff`.

## Consequences

- Headless servers and CI runners carry zero GUI/Web-UI dependencies.
- Multi-repo hosts expose one collision-free `/metrics` scrape target with zero double counting.
- `acdd roadmap` presents a clean, organ-aligned DAG for `v0.10` while keeping backlog studies and historical receipts validated and searchable.
