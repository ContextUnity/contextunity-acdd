---
id: CORE-005-wave4-post-landing-audit
title: "Wave 4 Post-Landing Architectural & Anti-Slop Audit (GW-003, CODE-004, UI-002)"
spec: contract
status: planned
workflow: audit
track: core
binary: acdd
release: "v0.10"
depends_on:
  - GW-003-warm-code-epitaxy-memory-bus-and-webhooks
  - CODE-004-closed-world-lint-precision-security-sinks-and-corpus-ratchet
  - UI-002-l4-gateway-client-wayland-tray-and-mobile-pwa
guidance:
  hitl: pro
owners:
  - docs/specs/audit/
invariants:
  - 'INV-WAVE-AUDIT-CHECKPOINT: Cross-spec seams landed in Wave 4 (warm `acdd-code --gw`, `mem://*` bus, `ClosedWorldPrecondition`, remote `acdd-ui` PWA/tray) pass an independent `audit` workflow pass before Wave 5 consolidation opens, recording confirmed defects in `docs/specs/audit/AUD-*.md` with mandatory `affected_paths` and `lint_guard`.'
---

# CORE-005: Wave 4 Post-Landing Architectural & Anti-Slop Audit

Intentional `workflow: audit` roadmap checkpoint executed after Wave 4 (`GW-003`, `CODE-004`, `UI-002`) lands on `dev`, before Wave 5 (`STATE-005`, `CODE-005`) starts.

## Scope & Execution

- Launch via `acdd start docs/specs/core/CORE-005-wave4-post-landing-audit.md` (automatically selects `.acdd/workflows/audit.yaml`).
- Audit warm epitaxy overlays, `mem://*` bus boundaries, closed-world lint precision, and remote gateway/UI security surfaces prior to final consolidation.
- Route confirmed findings into `docs/specs/audit/AUD-*.md` with `owner_spec` targeting Wave 5 (`STATE-005` / `CODE-005`).
