---
title: "Deferred Backlog & Research Studies (docs/specs/backlog/)"
doc_type: guide
---

# Deferred Backlog & Research Studies (`docs/specs/backlog/`)

Specifications in this directory carry `roadmap: false` in `acdd.yaml` so they stay continuously schema- and link-validated (`acdd validate`, `acdd docs check`) without crowding the active `v0.10.0` organ execution DAG ([ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md)).

- **`CORE-010`**: Full Windows native parity (JobObject process isolation, `FILE_FLAG_BACKUP_SEMANTICS` + `MoveFileExW` atomic replace, reparse-point confinement, cross-platform `FileIdentity`) and APFS/NTFS case-insensitive path collision detection.
- **`CODE-010..013`**: Net-new language packs (`Lua`, `QML/QML-JS`), cross-language structured contract (`OpenAPI`, `JSON Schema`, `SQL/ORM`, `GraphQL`, `Protobuf`, `AsyncAPI`, `.env.example`) / domain-glossary indexing (`glossary_init`), post-`v0.10` turbo optimizations (`bumpalo` phase arenas, Salsa `Durability` tiers, persistent `u32` interner, 256-shard symbol tables, kill-criterion-gated `Scope Graphs`) scheduled after `CODE-001..004` stabilize `crates/acdd-code`, and deeper discovery/anomaly upgrades (`CODE-013`: L4–L5 service/queue/SQL table lineage with backward URL provenance, Leiden architectural impostors / missing peer checks, and kill-criterion-gated read-only graph-pattern DSL).
- **`STATE-010..011`**: Graph-anchored incident ledger (`INC-NNN`), 6-contour `security` scanner workflow (`--mode reachability`), and incident SARIF export/security-gate extensions over `STATE-006` (`STATE-010`), plus optional `store-postgres` `StateBackend` (`FOR UPDATE SKIP LOCKED`) + `LISTEN/NOTIFY` `StateNotifier` for multi-host shared swarm state (`STATE-011`).
- **`SEC-010`**: L7 TLS package-registry egress proxy (`SHA-256`/age/lockfile), full skill-bundle & MCP tool pinning (`Hook PEP`), split taint quarantine floors, and kill-criterion-gated `libkrun` MicroVM isolation.
- **`ADAPT-001..002`**: External voice (local `whisper.cpp`/TTS) and messaging (`Signal`, `Telegram`, `ntfy`) event adapters (`ADAPT-001`), plus standalone remote MCP stdio bridge (`acdd-gw mcp`/`call`), Streamable HTTP MCP upstreams, and L4 tool RPC with `acdd-cas` spill (`ADAPT-002`) under `TaintClass::UntrustedExternal`.
- **`PLAN-001..004`**: Exploratory architectural spikes and evaluation studies.
