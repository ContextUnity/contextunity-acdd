---
id: AUD-004
title: "v0.10 Audit — Typed Contracts, Centralized Errors, Wire Framing & Redaction"
spec: audits
status: active
audit_date: "2026-12-28"
baseline_ref: "b29139ce4"
target_release: "v0.10"
audit_scope: "contracts-and-errors"
---

# AUD-004: Typed Contracts, Centralized Errors, Wire Framing & Redaction

## Findings

### finding: decentralized-errors-and-process-exit-drop-bypass

```yaml
finding_id: AUD-004-01
category: architecture
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-005-fold-acdd-state-into-root-control-plane
owner_task: type-diag-codes-and-validation-diagnostics
affected_paths:
  - crates/acdd-core/src/errors.rs
  - src/main.rs
  - src/cli/
  - crates/acdd-core/src/spec/types.rs
locations:
  - crates/acdd-core/src/errors.rs
  - src/main.rs
  - src/cli/
  - crates/acdd-spec/src/types.rs
summary: "Errors tunnel through anyhow::bail!, AcddError::from_anyhow, and Result<_, String>; CLI calls std::process::exit() (bypassing SpanGuard::drop); ValidateDiagnostic.status is a raw String; and --format json commands emit duplicate stdout+stderr error noise."
remediation: "Phased closure with zero Wave 1/2 conflicts: add ErrorCode::StorageError in STATE-001; land host ErrorCode variants + ErrorCode::{http_status,is_retryable,to_wire_envelope} + core_host acdd_core::platform::sys::render_cli_error -> ExitCode (single JSON ErrorEnvelope on --format json) in STATE-002; and execute the atomic cross-crate DiagCode / DiagnosticStatus / ValidateWarning cutover in STATE-005."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-FOUNDATION-NO-ANYHOW
    - ARCH-V010-HOST-NO-STRING-ERROR-BAIL
    - ARCH-V010-NO-PROCESS-EXIT-IN-CLI
  detail: "Three active ratchet rules forbid anyhow in foundation/state, string-prefixed anyhow::bail!/from_anyhow, and std::process::exit() in CLI entrypoints."
```

### finding: raw-json-in-hooks-protocol-and-antigravity-gemini-clobber

```yaml
finding_id: AUD-004-02
category: correctness
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-002-mcp-split-declarative-hooks-and-native-plugin
owner_task: hooks-yaml-policy-and-git-shell-guards
affected_paths:
  - src/cli/hooks/protocol.rs
locations:
  - src/cli/hooks/protocol.rs:241-289
summary: "All 10 PreTool/PostTool hook verdicts assemble raw serde_json::json!; when --harness is omitted, Antigravity's decision: \"allow\" overwrites Gemini's decision key during raw map merging."
remediation: "Replace all 10 raw json! hook verdicts with typed Serialize harness envelope structs and fix the --harness-omitted Antigravity/Gemini merge bug."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-RAW-JSON-MACRO-IN-ENGINE-AND-HOOKS
  detail: "Directly bans serde_json::json! / json! in src/cli/hooks/protocol.rs; harness verdict matrices verify non-clobbering serialization."
```

### finding: unredacted-debug-log-entry-and-future-dsn-leak

```yaml
finding_id: AUD-004-03
category: security
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-002-mcp-split-declarative-hooks-and-native-plugin
owner_task: prometheus-and-otlp-pure-serializers
affected_paths:
  - src/telemetry.rs
  - src/cli/mod.rs
  - src/mcp/tools/dispatch.rs
locations:
  - src/telemetry.rs:265
  - src/telemetry.rs:533-552
  - src/telemetry.rs:653-696
  - src/cli/mod.rs:160-168
  - src/mcp/tools/dispatch.rs:948-951
summary: "DebugLogEntry docstrings claim arguments and outputs are redacted, yet log_cli and prepare_mcp_debug_log write raw std::env::args(), parameters, and outputs verbatim into .acdd/command-log-debug--*.jsonl; traces.jsonl spans also use raw json! without schema_version."
remediation: "Implement real secret/token/DSN redaction in log_cli and prepare_mcp_debug_log, type SpanRecord & DebugLogEntry with schema_version: 1, and wrap StateStoreUrl in a custom userinfo-redacting Debug/Display."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-RAW-JSON-MACRO-IN-ENGINE-AND-HOOKS
  detail: "Bans raw json! in src/telemetry.rs; secret/DSN redaction fidelity in DebugLogEntry and StateStoreUrl Debug/Display is verified by telemetry unit tests."
```

### finding: raw-json-state-artifacts-and-dropped-trace-row-id

```yaml
finding_id: AUD-004-04
category: contracts
severity: high
status: completed
verified_in: STATE-001-impulse-bus-and-gate-optics
discovered_at: "2026-12-28"
owner_spec: STATE-001-impulse-bus-and-gate-optics
owner_task: state-store-factory-clock-and-typed-contracts
affected_paths:
  - crates/acdd-state/src/observability/digest.rs
  - crates/acdd-state/src/usecases/submit/post_save.rs
  - crates/acdd-state/src/machine/submit/parallel/findings.rs
  - crates/acdd-state/src/machine/submit/proofs.rs
  - crates/acdd-state/src/usecases/archive_notes.rs
  - crates/acdd-state/src/usecases/commands/run_ops.rs
  - crates/acdd-state/src/machine/graph.rs
locations:
  - crates/acdd-state/src/observability/digest.rs:76
  - crates/acdd-state/src/observability/digest.rs:127
  - crates/acdd-state/src/usecases/submit/post_save.rs:601
  - crates/acdd-state/src/machine/submit/parallel/findings.rs:35-104
  - crates/acdd-state/src/machine/submit/proofs.rs:144
  - crates/acdd-state/src/usecases/archive_notes.rs:50
  - crates/acdd-state/src/usecases/commands/run_ops.rs:403
summary: "State persistence artifacts (GateReportArtifact, RunTombstoneSummary, FindingsArtifact, AcceptedSnapshotArtifact, ArchiveMetricsSummary) are assembled via raw json! and mutated as Value, and findings.rs drops trace_row_id on deserialization."
remediation: "Replace all raw json! state artifacts with derived schema_version: 1 #[serde(deny_unknown_fields)] structs and fix dropped trace_row_id; remaining ClaimResp/gate IO Value fields split to AUD-004-08 (STATE-003)."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS
  detail: "Promoted to error at 0 violations and widened to include run_ops.rs and machine/graph.rs; ARCH-V010-NO-VALUE-IN-GATE-IO (14 sites) moved to AUD-004-08 (STATE-003)."
```

### finding: untyped-value-in-gate-io-and-claim-resp

```yaml
finding_id: AUD-004-08
category: contracts
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-003-reactive-zero-daemon-core-and-child-runs
owner_task: sqlite-v7-reactive-schema-and-lease-stamp
affected_paths:
  - crates/acdd-state/src/context/types.rs
  - crates/acdd-state/src/usecases/lifecycle/io.rs
locations:
  - crates/acdd-state/src/context/types.rs
  - crates/acdd-state/src/usecases/lifecycle/io.rs
summary: "Split from AUD-004-04 during STATE-001 reconcile: 14 remaining ARCH-V010-NO-VALUE-IN-GATE-IO sites across ClaimResp/ShowResp and gate IO awaiting STATE-003 typed DTO cutover."
remediation: "Replace remaining serde_json::Value fields/parameters on ClaimResp/ShowResp and gate IO with typed ClaimContract/GuidanceBlock/BlackboardEntryDto/ContextLensSection/ClaimBrief structs in STATE-003."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-VALUE-IN-GATE-IO
  detail: "Tracks all 14 remaining Value-in-gate-IO sites until STATE-003 burns the rule to 0."
```

### finding: raw-json-in-engine-state-bridge-docs-check-and-mcp

```yaml
finding_id: AUD-004-05
category: contracts
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-002-mcp-split-declarative-hooks-and-native-plugin
owner_task: thin-stdio-mcp-split-from-serve
affected_paths:
  - src/engine/
  - src/state_bridge/
  - src/cli/docs_check.rs
  - src/cli/mod.rs
  - src/mcp/
  - src/format/
locations:
  - src/engine/guide.rs
  - src/engine/init.rs
  - src/state_bridge/
  - src/cli/docs_check.rs:27-34
  - src/cli/mod.rs:443
  - src/mcp/
summary: "CODE-001 completed the typed CodeProviderClient and code_domain RPC cutover; remaining untyped Value/json! sites across src/engine/, src/cli/hooks/, src/mcp/, src/format/, and untagged bridges remain tracked under STATE-002."
remediation: "Replace remaining untyped Value/json! surfaces with typed GuideTopicResp, InitResp, DocsCheckReport, ValidateResp (with compiled_out), ReloadReport, ToolEnvelope<T>, DedupResponse, and typed format DTOs in STATE-002."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-RAW-JSON-MACRO-IN-ENGINE-AND-HOOKS
    - ARCH-V010-NO-VALUE-IN-MCP-RESPONSES
    - ARCH-V010-NO-VALUE-IN-FORMAT
    - ARCH-V010-NO-UNTAGGED-JSON-BRIDGE
  detail: "Four active ratchet rules guard remaining engine/hooks, MCP responses, formatters, and untagged JSON bridges until STATE-002 burns them to 0; CODE-005 generalizes Value-boundary detection as a built-in rule."
```

### finding: unversioned-config-wire-and-sqlite-json-contracts

```yaml
finding_id: AUD-004-06
category: contracts
severity: medium
status: completed
verified_in: CODE-001-standalone-acdd-code-extraction-and-linter-unification
discovered_at: "2026-12-28"
owner_spec: CODE-001-standalone-acdd-code-extraction-and-linter-unification
owner_task: code-provider-server-entrypoints-and-spectrum-map
affected_paths:
  - crates/acdd-core/src/ports/code_client.rs
  - crates/acdd-core/src/ports/code_client/
  - crates/acdd-code/src/cli/provider/
locations:
  - crates/acdd-core/src/ports/code_client.rs
  - crates/acdd-code/src/cli/provider/
summary: "CodeProviderClient wire contracts lacked closed typed enums, integer ENGINE_SCHEMA_VERSION handshakes, #[serde(deny_unknown_fields)], and MAX_CODE_RPC_FRAME_BYTES NDJSON framing."
remediation: "Shipped closed typed CodeRequest/CodeResponse enums with ENGINE_SCHEMA_VERSION=23 fail-closed handshake, #[serde(deny_unknown_fields)], and MAX_CODE_RPC_FRAME_BYTES framing in CODE-001; remaining config/wire/SQLite alias and adapter-codec residue split to AUD-004-09 (CODE-002)."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-VALUE-IN-CODE-PROVIDER
    - ARCH-V010-PORTS-CAPABILITIES-NO-VALUE-SCHEMA
  detail: "Both rules enforced at error severity with 0 violations; remaining ARCH-V010-NO-SERDE-ALIAS-OR-SKIP-WIRE and ARCH-V010-CORE-NO-VALUE-ADAPTER-CODEC sites split to AUD-004-09."
```

### finding: residual-serde-alias-and-unversioned-disk-contracts

```yaml
finding_id: AUD-004-09
category: contracts
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
owner_task: valence-shell-codec-and-universal-catalog-packing
affected_paths:
  - crates/acdd-core/src/config/
  - crates/acdd-code/src/lint_contract/settings/common.rs
  - crates/acdd-code/src/store/reader/
locations:
  - crates/acdd-core/src/config/
  - crates/acdd-code/src/lint_contract/settings/common.rs
  - crates/acdd-code/src/store/reader/
summary: "Split from AUD-004-06 during CODE-001 polish: remaining ARCH-V010-NO-SERDE-ALIAS-OR-SKIP-WIRE (34) and ARCH-V010-CORE-NO-VALUE-ADAPTER-CODEC (1) sites plus non-CODE-001 disk/SQLite contracts (workspaces.yaml, gw.yaml, OtlpCursorFile, .acdd/mesh/, .acdd/waiters/*.json, inbox/outbox/timers, CHECK (json_valid(...)))."
remediation: "Retire remaining serde aliases and untyped Adapter codec Value sites and enforce explicit schema_version / CHECK (json_valid(...)) across CODE-002, STATE-003, and GW-001..003."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-SERDE-ALIAS-OR-SKIP-WIRE
    - ARCH-V010-CORE-NO-VALUE-ADAPTER-CODEC
  detail: "Tracks the 34 serde-alias/skip-wire warnings and 1 core adapter-codec warning remaining after CODE-001."
```

### finding: legacy-index-json-and-binary-hydration-cruft

```yaml
finding_id: AUD-004-07
category: hygiene
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
owner_task: valence-shell-codec-and-universal-catalog-packing
affected_paths:
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/linker/model/contracts.rs
  - crates/acdd-index/src/pipeline/
locations:
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/linker/model/contracts.rs
  - crates/acdd-index/src/pipeline/
summary: "Legacy binary v1 decoders, 135 Node.details json! sites across languages/ast/models, 81 Value hits in linker/model/contracts.rs, NodeDocumentation Option<Value>, ENTRYPOINT_ORIGINAL_JSON, and raw json! pipeline reports stack debt over typed ValenceShell/CoreBody."
remediation: "Delete all legacy binary/JSON shims on the v0.10 schema bump and replace with typed ValenceShell, CoreBody, ContractDigest, and BuildReport/DeltaReport structs."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-LEGACY-BINARY-DECODERS
    - ARCH-V010-NO-JSON-VALUE-IN-NODE-DOCS
    - ARCH-V010-CODE-NO-VALUE-RETURNS
    - ARCH-V010-CODE-NO-ENUM-AS-STR-MATCH
    - ARCH-V010-CODE-NO-DOC-HIDDEN-PLUMBING
  detail: "Five active ratchet rules track legacy binary decoders, Value in NodeDocumentation/ContractProjector, Value returns, .as_str() enum matching, and #[doc(hidden)] plumbing."
```
