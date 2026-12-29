---
id: CORE-003-wave2-post-landing-audit
title: "Wave 2 Post-Landing Architectural & Anti-Slop Audit (STATE-002, STATE-003, GW-001, CODE-002)"
spec: contract
status: planned
workflow: audit
track: core
binary: acdd
release: "v0.10"
depends_on:
  - STATE-002-mcp-split-declarative-hooks-and-native-plugin
  - STATE-003-reactive-zero-daemon-core-and-child-runs
  - GW-001-l4-noise-transport-topology-and-keyring
  - CODE-002-two-plane-facts-valence-delta-and-kernel-staging
guidance:
  hitl: pro
owners:
  - docs/specs/audit/
invariants:
  - 'INV-WAVE-AUDIT-CHECKPOINT: Cross-spec seams landed in Wave 2 (`ExtensionRegistry`, `OutputDetail`, `acdd-plugin`, `v7` reactive queues, L4 `Noise_IK`, two-plane `ValenceShell`/`CoreBody`) pass an independent `audit` workflow pass before Wave 3 opens, recording confirmed defects in `docs/specs/audit/AUD-*.md` with mandatory `affected_paths` and `lint_guard`.'
---

# CORE-003: Wave 2 Post-Landing Architectural & Anti-Slop Audit

Intentional `workflow: audit` roadmap checkpoint executed after Wave 2 (`STATE-002`, `STATE-003`, `GW-001`, `CODE-002`) lands on `dev`, before Wave 3 (`GW-002`, `CODE-003`, `UI-001`, `STATE-004`) starts.

## Scope & Execution

- Launch via `acdd start docs/specs/core/CORE-003-wave2-post-landing-audit.md` (automatically selects `.acdd/workflows/audit.yaml`).
- Audit extension manifest contracts, binary-gated config inversion, reactive `v7` queue invariants, L4 transport perimeter, and two-plane fact storage seams.
- Route confirmed findings into `docs/specs/audit/AUD-*.md` with `owner_spec` targeting Wave 3+ milestones.
