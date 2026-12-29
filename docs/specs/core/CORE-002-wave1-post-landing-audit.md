---
id: CORE-002-wave1-post-landing-audit
title: "Wave 1 Post-Landing Architectural & Anti-Slop Audit (STATE-001, CODE-001, CAS-001, SEC-001)"
spec: contract
status: planned
workflow: audit
track: core
binary: acdd
release: "v0.10"
depends_on:
  - STATE-001-impulse-bus-and-gate-optics
  - CODE-001-standalone-acdd-code-extraction-and-linter-unification
  - CAS-001-chunked-stream-store-and-scrubbing
  - SEC-001-guard-pdp-taint-and-process-sandbox
guidance:
  hitl: pro
owners:
  - docs/specs/audit/
invariants:
  - 'INV-WAVE-AUDIT-CHECKPOINT: Cross-spec seams landed in Wave 1 (`crates/acdd-core`, `crates/acdd-code`, `crates/acdd-cas`, `crates/acdd-gw`, `crates/acdd-state`) pass an independent `audit` workflow pass before Wave 2 opens, recording every confirmed defect in `docs/specs/audit/AUD-*.md` with mandatory `affected_paths` and `lint_guard`.'
---

# CORE-002: Wave 1 Post-Landing Architectural & Anti-Slop Audit

Intentional `workflow: audit` roadmap checkpoint executed after Wave 1 (`STATE-001`, `CODE-001`, `CAS-001`, `SEC-001`) lands on `dev`, before Wave 2 (`STATE-002`, `STATE-003`, `GW-001`, `CODE-002`) starts.

## Scope & Execution

- Launch via `acdd start docs/specs/core/CORE-002-wave1-post-landing-audit.md` (automatically selects `.acdd/workflows/audit.yaml`).
- Audit cross-spec boundaries, naming/typing cohesion, `ARCH-V010-*` burn-down progress, duplicate helpers, and lint rule gaps across the newly landed Wave 1 crates.
- Route confirmed findings into `docs/specs/audit/AUD-*.md` with `owner_spec` targeting Wave 2+ milestones so Wave 2 `blueprint_synthesis` absorbs them cleanly.
