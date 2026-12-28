---
title: "Codebase Audit Specifications (docs/specs/audit/)"
doc_type: guide
---

# Codebase Audit Specifications (`docs/specs/audit/`)

This directory holds first-class, schema-validated codebase audit scopes (`AUD-NNN-*.md`) governed by `.acdd/specs/audit.yaml` (`acdd.yaml` `specs.audits`, `roadmap: false`) and produced by intentional `audit` workflow runs (`.acdd/workflows/audit.yaml`).

## Lifecycle & Governance

- **Intentional audit runs only**: Populated strictly through scheduled or manual runs of the `audit` workflow — never as an ad-hoc bug-dumping escape hatch during ordinary `build`/`review` gates.
- **Native archival**: Once every finding in an audit document reaches `status: completed` or `status: cancelled`, archive the completed audit spec into [`archive/`](archive/README.md) (`docs/specs/audit/archive/`, recognized natively as `FileRole::Archive`).
- **Assigned vs Backlog**:
  - `status: active` + `owner_spec` (+ optional `owner_task`) → scheduled for remediation and verified automatically at `integration_review` (`audit.closure`).
  - `status: planned` (without `owner_spec`) → unassigned audit backlog matched by `affected_paths` during spec planning and `blueprint_synthesis` (`audit.relevant_findings`).
  - `status: completed` + `verified_in` → verified closed in live code with `0` violations on backing `lint_guard.rules`.
  - `status: cancelled` + `resolution_note` → obsolete or explicitly won't-fix.
- **Mandatory `lint_guard`**: Every finding declares either active backing lint rules (`kind: rule` + `rules: [...]`), a scheduled rule (`kind: planned_rule`), or an explicit technical reason why static lint cannot enforce it (`kind: not_lintable`) alongside the test guard that replaces it.

## Active `v0.10` Baseline Audits (`2026-12-28`, Baseline `b29139ce4`)

| Audit Spec | Scope | Findings |
|---|---|---:|
| [AUD-001-indexer-linter-and-crystallography.md](AUD-001-indexer-linter-and-crystallography.md) | Indexer, linter, 6-stage Optical Crystallography, WAL/Zstd/UAF safety | 14 |
| [AUD-002-state-engine-gates-and-sqlite.md](AUD-002-state-engine-gates-and-sqlite.md) | State engine, gate capabilities, runner, SQLite hardening | 10 |
| [AUD-003-git-adapter-and-fs-confinement.md](AUD-003-git-adapter-and-fs-confinement.md) | Git adapter hygiene, N+1 subprocesses, FS confinement, Glob ReDoS | 7 |
| [AUD-004-typed-contracts-errors-and-wire-surfaces.md](AUD-004-typed-contracts-errors-and-wire-surfaces.md) | Centralized 5-binary errors, JSON/YAML/Wire contracts, redaction | 7 |
| [AUD-005-runtime-lifecycle-mcp-platform-and-security.md](AUD-005-runtime-lifecycle-mcp-platform-and-security.md) | Signals (`Styx`/`Charon`), locks, MCP async, `unsafe` FFI, macOS/Windows | 8 |
