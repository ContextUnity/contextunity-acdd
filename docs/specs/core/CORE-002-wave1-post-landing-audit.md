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

## Priority Monolith & Lint-Ratchet Targets

Explicitly inspect these post-Wave-1 near-ceiling files/directories and record concrete split tasks + `lint_guard` ratchets in `docs/specs/audit/AUD-*.md`:

- **`crates/acdd-state`**: `usecases/verify/mod.rs` (1 066 prod LOC — active `syntax.file_prod_lines_exceeded` warn), `usecases/submit/post_save.rs` (982 prod LOC), `machine/submit/parallel/barrier.rs` (869 prod / 1 344 total LOC — split barrier vs re-entry routing), `machine/gate/membrane.rs` (892 prod / 1 106 total LOC), `context/slices.rs` (27 `serde_json::Value` sites — fold into `AUD-004-08` for `STATE-003`), and `usecases/` (15/15 `wide_directory`).
- **`crates/acdd-core`**: `path_policy.rs` (808 prod / 1 229 total LOC), `contracts/ids.rs` (818 prod / 1 146 total LOC), `subsystems.rs` (973 LOC), `spec/roadmap/discovery.rs` (971 LOC), and `crates/acdd-core/src/` (15/15 `wide_directory`).
- **`crates/acdd-cas`**: `scrub/mod.rs` (726 prod / 1 110 total LOC — split secret pattern table from streaming engine), `lease/mod.rs` (`persist_metadata`, `renew_heartbeat`, `set_referenced_digests` phantom-tested until `GW-001` consumes them), and `pin/mod.rs` (`reachable_digests` dead tail).
- **`crates/acdd-gw`**: 4 post-`SEC-001` `ARCH-V010-*` warnings (`run_git_raw` in `exec/tree_snapshot.rs` & `sandbox/policy.rs`, raw `fs::remove_dir_all` in `sandbox/macos/runner.rs`, `std::env::var` in `cli/exec.rs` & `sandbox/policy.rs`).
- **`crates/acdd-code`**: residual post-`CODE-001` monoliths (`languages/support/value_flow_core.rs`, `spectrum/lint/arch/edges.rs`, `languages/sql/mod.rs`, `store/commitments/fts5_fastpath.rs` + its 12 silent `.ok()` degradations, `store/writer/pipeline_session.rs`) and wide dirs (`pipeline/`, `languages/programming/rust/`, `languages/`).
- **Linter config & ceiling ratchet (`.acdd/lint/`)**: clean up unused `host_acp` / `host_tests` zones in `.acdd/lint/zones.yaml` (`docs.unused_arch_zone`), and once active >1 000 prod LOC files are split, tighten `syntax.file_prod_lines_exceeded` (`warn: 800`, `error: 1000`) and enforce `wide_directory` headroom so files cannot silently creep to 980–1 066 prod LOC.
