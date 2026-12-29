---
id: CORE-006-wave5-final-release-audit
title: "Wave 5 Final Pre-Release Architectural & Anti-Slop Audit (STATE-005, CODE-005)"
spec: contract
status: planned
workflow: audit
track: core
binary: acdd
release: "v0.10"
depends_on:
  - STATE-005-fold-acdd-state-into-root-control-plane
  - CODE-005-contract-fidelity-effect-purity-and-smart-rule-synthesis
guidance:
  hitl: pro
owners:
  - docs/specs/audit/
invariants:
  - 'INV-WAVE-AUDIT-CHECKPOINT: Final consolidated 6-crate workspace (`crates/acdd`, `crates/acdd-core`, `crates/acdd-code`, `crates/acdd-cas`, `crates/acdd-gw`, `crates/acdd-ui`) passes a full workspace `audit` pass confirming 0 active `AUD-*` findings, 0 `ARCH-V010-*` warnings, and clean ADR/docs alignment before release.'
---

# CORE-006: Wave 5 Final Pre-Release Architectural & Anti-Slop Audit

Intentional `workflow: audit` roadmap checkpoint executed after Wave 5 (`STATE-005`, `CODE-005`) lands on `dev`, verifying zero open audit findings and full workspace architectural integrity before cutting the release.

## Scope & Execution

- Launch via `acdd start docs/specs/core/CORE-006-wave5-final-release-audit.md` (automatically selects `.acdd/workflows/audit.yaml`).
- Verify `0` active findings in `docs/specs/audit/AUD-*.md`, `0` remaining `ARCH-V010-*` migration rules, and clean ADR/crate `AGENTS.md` alignment across all 6 crates.
