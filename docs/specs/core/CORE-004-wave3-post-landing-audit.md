---
id: CORE-004-wave3-post-landing-audit
title: "Wave 3 Post-Landing Architectural & Anti-Slop Audit (GW-002, CODE-003, UI-001, STATE-004)"
spec: contract
status: planned
workflow: audit
track: core
binary: acdd
release: "v0.10"
depends_on:
  - GW-002-execution-broker-tool-pool-and-host-telemetry
  - CODE-003-unified-bond-linker-imports-receivers-and-entrypoints
  - UI-001-local-tui-architecture-map-and-diff-viewer
  - STATE-004-acp-harness-connector
guidance:
  hitl: pro
owners:
  - docs/specs/audit/
invariants:
  - 'INV-WAVE-AUDIT-CHECKPOINT: Cross-spec seams landed in Wave 3 (`AgentExecutor`/ACP, `socketpair` broker + dual-plane telemetry, Bond linker, zero-SQLite `acdd-ui`) pass an independent `audit` workflow pass before Wave 4 opens, recording confirmed defects in `docs/specs/audit/AUD-*.md` with mandatory `affected_paths` and `lint_guard`.'
---

# CORE-004: Wave 3 Post-Landing Architectural & Anti-Slop Audit

Intentional `workflow: audit` roadmap checkpoint executed after Wave 3 (`GW-002`, `CODE-003`, `UI-001`, `STATE-004`) lands on `dev`, before Wave 4 (`GW-003`, `CODE-004`, `UI-002`) starts.

## Scope & Execution

- Launch via `acdd start docs/specs/core/CORE-004-wave3-post-landing-audit.md` (automatically selects `.acdd/workflows/audit.yaml`).
- Audit ACP `Membrane` guardrails, execution broker identity binding, Bond linker invariants, and `acdd-ui` zero-SQLite boundaries.
- Route confirmed findings into `docs/specs/audit/AUD-*.md` with `owner_spec` targeting Wave 4–5 milestones.
