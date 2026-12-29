---
id: STATE-004-acp-harness-connector
title: "Synchronous AgentExecutor seam, built-in Zed ACP client (src/acp/) with Membrane guardrails, and GateReceipt v1 CAS transcript sealing"
spec: contract
status: planned
track: state
binary: acdd
release: "v0.10"
supersedes:
  - AC-010-acp-harness-connector-and-crate
depends_on:
  - STATE-001-impulse-bus-and-gate-optics
  - STATE-003-reactive-zero-daemon-core-and-child-runs
  - CAS-001-chunked-stream-store-and-scrubbing
  - "STATE-002-mcp-split-declarative-hooks-and-native-plugin:thin-stdio-mcp-split-from-serve"
  - "STATE-002-mcp-split-declarative-hooks-and-native-plugin:extension-manifest-cache-and-builtin-domains"
  - CORE-003-wave2-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-cas/AGENTS.md
  - crates/acdd-cas/src/cli/
  - crates/acdd-state/src/runner/
  - crates/acdd-state/src/workflow/schema/mod.rs
  - crates/acdd-state/src/workflow/schema/common.rs
  - crates/acdd-state/src/workflow/schema/agents.rs
  - crates/acdd-state/src/workflow/schema/runner.rs
  - crates/acdd-state/src/workflow/validate/mod.rs
  - crates/acdd-state/src/usecases/mod.rs
  - crates/acdd-state/src/usecases/run/
  - crates/acdd-state/src/usecases/submit/mod.rs
  - crates/acdd-state/src/usecases/submit/receipt.rs
  - crates/acdd-state/tests/state_integration/runner.rs
  - src/AGENTS.md
  - src/lib.rs
  - src/acp/
  - src/cli/commands/state/mod.rs
  - src/cli/dispatch_state/lifecycle.rs
  - .acdd/lint/rules-state.yaml
  - tests/acdd/mod.rs
  - tests/acdd/acp/
  - tests/acdd/receipts/
  - docs/reference/README.md
  - docs/reference/acp-harnesses.md
invariants:
  - 'INV-ACP-CONFINED-STREAMING: `crates/acdd-state/src/runner/` remains synchronous with `ShellAgentExecutor` as the built-in default (zero `tokio` or `agent-client-protocol` usage enforced via `.acdd/lint/rules-state.yaml`), while `src/acp/` drives Zed ACP harnesses over stdio (`initialize`, `session/new`, `session/load`, `session/cancel`) with `acdd mcp` auto-injection.'
  - 'INV-ACP-SCOPE-GUARDRAILS: `AcpPermissionPolicy` (`scope_guarded | auto_approve | strict`) enforces `Membrane` (`ClaimResp.scope`, `WorkspacePathPolicy`, `protected_paths`) and blocks `git push`, `git reset --hard`, and `../` worktree escapes fail-closed across `session/request_permission`, `fs/*`, and `terminal/*`.'
  - 'INV-GATE-RECEIPT-SINGLE-OWNER: `crates/acdd-state/src/usecases/submit/receipt.rs` (keeping `crates/acdd-state/src/usecases/` `<= 15`) orchestrates `acdd.gate_receipt.v1` URI persistence in `state.sqlite` by invoking `acdd-cas` (`CAS-001` owns pure blob/manifest sealing), while `src/acp/transcript.rs` streams scrubbed `session/update` chunks via `acdd-cas`.'
acceptance_criteria:
  - 'AC-1: GIVEN `runner: { kind: acp, command: [...], inject_acdd_mcp, permissions }` (`#[serde(deny_unknown_fields)]`) alongside legacy string `runner:` commands, WHEN parsed and executed via `AgentExecutor`, THEN `ShellAgentExecutor` executes legacy commands with zero regression, invalid ACP schemas fail with `ACDD_WORKFLOW_SCHEMA_INVALID`, and `.acdd/lint/rules-state.yaml` confines `tokio`/`agent-client-protocol` to `src/acp/` and `src/mcp/`.'
  - 'AC-2: GIVEN an ACP harness in `tests/acdd/acp/` and receipt sealing in `tests/acdd/receipts/`, WHEN a mixed shell + ACP run executes, THEN `initialize` negotiates `loadSession`, `session/new` injects `acdd mcp`, `session/load` reuses sessions within `max_reuses`/`max_context_tokens` (falling back cleanly to `session/new` + `unresolved_findings`), timeouts trigger `session/cancel` then process-group kill, out-of-scope permissions or `git push`/`reset --hard`/`../` fail closed, and `usecases/submit/receipt.rs` seals `acdd.gate_receipt.v1` with `gen_ai.usage.*` accounting.'
  - 'AC-3: GIVEN `docs/reference/acp-harnesses.md`, WHEN verified, THEN 4 concrete harness configs (Claude Code, Codex, Gemini CLI, OpenCode) and explicit stdio-only negative boundaries (no `acdd acp serve`) pass `acdd docs check` and `acdd validate`.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# STATE-004: Synchronous `AgentExecutor` seam, built-in Zed ACP client (`src/acp/`) with `Membrane` guardrails, and `GateReceipt v1` CAS transcript sealing

`STATE-004` completes **Track `state` in Wave 3** ([ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md), absorbing `AC-010` cleanly without adding another crate). It bridges `STATE-001`'s `Membrane` barrier, `STATE-002`'s thin `stdio acdd mcp`, and `CAS-001`'s streaming store while relying on pre-declared ACP workspace dependencies from `CORE-001` so it requires zero `Cargo.toml` edits in Wave 3.

## Quantified Baseline and Target

| Surface | Measured Baseline (`v0.9.5`) | `STATE-004` Target |
|---|---|---|
| Harness execution driver (`runner/`) | Shell runner strings only; `mode: subagent` throws `WORKFLOW_RUNNER_REQUIRED` without shell `runner:` | **Synchronous `AgentExecutor` trait** with `ShellAgentExecutor` default + **Zed ACP client (`runner: { kind: acp, ... }` in `src/acp/`)** |
| Async runtime confinement | Root workspace pulls `tokio` for `rmcp`; no lint zone confining async ACP usage | **`.acdd/lint/rules-state.yaml` confines `tokio`/`agent-client-protocol` strictly to `src/acp/` and `src/mcp/`** |
| Permission & FS/terminal isolation | Unconfined external harness processes | **`AcpPermissionPolicy` (`scope_guarded \| auto_approve \| strict`)** blocking `protected_paths`, `../`, `git push`, `git reset --hard` fail-closed |
| `GateReceipt v1` & transcript sealing | No `GateReceipt v1` sealing owner; local unchunked trace files | **Single owner `usecases/submit/receipt.rs`** sealing `live.log` CAS chunks, `verify_output`, `task_diff`, and `sandbox_egress_audit` URIs in `state.sqlite` |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | Keeps `src/acp/` inside root `acdd` so the workspace stays strictly at 6 crates, while `crates/acdd-state/src/runner/` stays synchronous behind `AgentExecutor`. |
| [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md) | `crates/acdd-state/src/usecases/submit/receipt.rs` seals compact `acdd.gate_receipt.v1` JSON manifests backed by pre-hash-scrubbed `acdd-cas` chunk streams and persists receipt URIs in `state.sqlite`. |

## Tasks in this milestone

### task: sync-agent-executor-seam-and-runner-schema

```yaml
task_ref: sync-agent-executor-seam-and-runner-schema
target: "Extract synchronous AgentExecutor trait with ShellAgentExecutor default in crates/acdd-state/src/runner/ (exporting narrow pub fn helpers for process-group termination under ARCH-UNSAFE-CONFINED and acdd-cas CLI sealing under ARCH-SUBPROCESS-CONFINED; fixing runner/process.rs descendant-FD full-timeout hang after child exit, eliminating yield_now() 100% CPU busy-spin, wiring Styx ShutdownToken + Charon SIGTERM-grace-before-SIGKILL teardown, wrapping Child in ManagedChild RAII before taking stdio handles, and removing .truncate(true) retry log overwrite in spawner.rs), thread &dyn AgentExecutor through usecases/{mod,run/}, add WorktreeLifecycle::External (`git.worktrees: external`, `acdd start --worktrees external`, `ACDD_WORKTREES=external`) so harness-managed workspaces (Antigravity `share`/`branch`, Claude Code `isolation: worktree`, ACP) auto-bind `claim` to the worker linked-worktree CWD, integrate linearly on `deliver` before harness teardown, and skip `git worktree remove` on `handoff`/`prune`, add declarative model_strategy: Priority | RoundRobin | Quota { max_claims_per_run } on AgentDef in workflow/schema/agents.rs producing deterministic ClaimResp.selected_model + ordered fallback models (advisory recommendation for acdd-plugin/subagent coordinators and active model selector with quota fallback for AgentExecutor), and add typed runner: { kind: acp, command, inject_acdd_mcp, permissions } schema + workflow/validate/mod.rs validation"
max_net_loc: 380
contract_revision: 2
depends_on: []
tags:
  - default
scope:
  - crates/acdd-state/src/runner/
  - crates/acdd-state/src/workflow/schema/mod.rs
  - crates/acdd-state/src/workflow/schema/common.rs
  - crates/acdd-state/src/workflow/schema/agents.rs
  - crates/acdd-state/src/workflow/schema/runner.rs
  - crates/acdd-state/src/workflow/validate/mod.rs
  - crates/acdd-state/src/usecases/mod.rs
  - crates/acdd-state/src/usecases/run/
  - crates/acdd-state/tests/state_integration/runner.rs
invariants:
  - 'INV-ACP-CONFINED-STREAMING: `ShellAgentExecutor` preserves 100% legacy string `runner:` parity and `runner/` compiles with zero async runtime dependencies.'
acceptance_criteria:
  - 'AC-1: `state_integration/runner.rs` verifies string shell runners behave identically, valid `kind: acp` configs parse cleanly, and empty `command` or unknown keys fail with `ACDD_WORKFLOW_SCHEMA_INVALID`.'
status: planned
subtasks:
  - subtask_ref: synchronous-agent-executor-trait
    title: "Define synchronous AgentExecutor trait and wrap spawner.rs in ShellAgentExecutor default"
  - subtask_ref: untagged-shell-and-acp-runner-schema
    title: "Add #[serde(untagged)] Shell | Acp schema with deny_unknown_fields in workflow/schema/runner.rs"
```

### task: acp-membrane-permission-fs-terminal-decisions

```yaml
task_ref: acp-membrane-permission-fs-terminal-decisions
target: "Declare mod acp in src/lib.rs (so Wave 0 guards compile and run tests live) and implement AcpPermissionPolicy (scope_guarded | auto_approve | strict) in src/acp/guards.rs enforcing Membrane scope, protected_paths, WorkspacePathPolicy, and destructive git blocks across permission, fs/*, and terminal/*"
max_net_loc: 380
contract_revision: 2
depends_on: []
tags:
  - default
scope:
  - src/lib.rs
  - src/acp/mod.rs
  - src/acp/guards.rs
invariants:
  - 'INV-ACP-SCOPE-GUARDRAILS: Out-of-scope edits, `protected_paths`, `../` escapes, and destructive git commands (`git push`, `git reset --hard`) fail closed before mutation.'
acceptance_criteria:
  - 'AC-2: Unit matrices in `src/acp/guards.rs` prove `scope_guarded` approves in-scope paths while rejecting `protected_paths`, `../` traversal, and `git push`/`git reset --hard`.'
status: planned
subtasks:
  - subtask_ref: acp-permission-policy-evaluator
    title: "Implement scope_guarded | auto_approve | strict decision engine backed by Membrane and WorkspacePathPolicy"
  - subtask_ref: confined-fs-and-terminal-handlers
    title: "Implement fail-closed fs/* path confinement and terminal/* destructive-git command filtering in src/acp/guards.rs"
```

### task: acp-client-session-lifecycle-and-capability-fallback

```yaml
task_ref: acp-client-session-lifecycle-and-capability-fallback
target: "Implement stdio Zed ACP client lifecycle (initialize, capability negotiation, session/new with acdd mcp injection, session/load fallback, session/cancel + process-group kill via acdd_state::runner::process safe helper under ARCH-UNSAFE-CONFINED), wire AcpAgentExecutor into StateCommand::Run in src/cli/commands/state/mod.rs + src/cli/dispatch_state/lifecycle.rs, and confine async imports in .acdd/lint/rules-state.yaml"
max_net_loc: 460
contract_revision: 3
depends_on:
  - sync-agent-executor-seam-and-runner-schema
  - acp-membrane-permission-fs-terminal-decisions
tags:
  - default
scope:
  - src/acp/mod.rs
  - src/acp/client.rs
  - src/acp/session.rs
  - src/acp/transport.rs
  - src/cli/commands/state/mod.rs
  - src/cli/dispatch_state/lifecycle.rs
  - .acdd/lint/rules-state.yaml
invariants:
  - 'INV-ACP-CONFINED-STREAMING: `.acdd/lint/rules-state.yaml` confines `tokio` and `agent-client-protocol` usage strictly to `src/acp/` and `src/mcp/`.'
acceptance_criteria:
  - 'AC-1: `acdd lint` enforces async confinement via `.acdd/lint/rules-state.yaml`, and ACP client tests prove `initialize`, `acdd mcp` injection, `session/load` fallback when `loadSession: false`, and `session/cancel` -> process-group kill.'
status: planned
subtasks:
  - subtask_ref: acp-stdio-client-and-session-reuse
    title: "Implement LocalSet stdio ACP client (initialize, session/new + acdd mcp, session/load fallback, session/cancel + process-group kill)"
  - subtask_ref: async-confinement-lint-rule
    title: "Add async/tokio confinement rule to .acdd/lint/rules-state.yaml restricting tokio and ACP SDK imports to src/acp/ and src/mcp/"
```

### task: gate-receipt-sealing-and-transcript-chunk-streaming

```yaml
task_ref: gate-receipt-sealing-and-transcript-chunk-streaming
target: "Establish crates/acdd-state/src/usecases/submit/receipt.rs (keeping usecases/ <= 15) as the state.sqlite GateReceipt v1 URI persistence owner (binding ConfigEpoch and TestExecutionObservation into acdd.gate_receipt.v1 and exposing CasDomainProvider cas.receipt_sealed check + cas.tail_log context lens + acdd-cas describe-manifest publishing the Class 3 BinaryManifestBundle for cas + cas: config_schema in crates/acdd-cas/src/cli/ per ADR 0023) invoking acdd-cas CLI strictly through acdd_state::runner (via acdd_core::platform::sys::SiblingBinary obeying ARCH-SUBPROCESS-CONFINED), update crates/acdd-cas/AGENTS.md, and stream scrubbed ACP session/update chunks in src/acp/transcript.rs"
max_net_loc: 440
contract_revision: 4
depends_on:
  - acp-client-session-lifecycle-and-capability-fallback
tags:
  - default
scope:
  - crates/acdd-cas/AGENTS.md
  - crates/acdd-cas/src/cli/
  - crates/acdd-state/src/usecases/submit/mod.rs
  - crates/acdd-state/src/usecases/submit/receipt.rs
  - src/acp/mod.rs
  - src/acp/transcript.rs
  - tests/acdd/mod.rs
  - tests/acdd/receipts/
invariants:
  - 'INV-GATE-RECEIPT-SINGLE-OWNER: Every gate completion seals one pre-hash-scrubbed `acdd.gate_receipt.v1` manifest via `usecases/submit/receipt.rs` and persists its CAS URI in `state.sqlite`.'
acceptance_criteria:
  - 'AC-2: `tests/acdd/receipts/` verifies `live.log` streaming chunks, `verify_output`, `task_diff`, and `sandbox_egress_audit` sealing into `acdd.gate_receipt.v1` (`compact` + `raw`) with CAS URI persistence.'
status: planned
subtasks:
  - subtask_ref: gate-receipt-v1-sealing-owner
    title: "Implement usecases/submit/receipt.rs assembling verify_output, task_diff, sandbox_egress_audit, and CAS URI persistence via runner's acdd-cas helper"
  - subtask_ref: acp-transcript-cas-streamer
    title: "Stream ACP session/update events through pre-hash-scrubbed acdd-cas chunks in src/acp/transcript.rs"
```

### task: acp-mixed-run-e2e-token-accounting-and-examples

```yaml
task_ref: acp-mixed-run-e2e-token-accounting-and-examples
target: "Verify mixed shell + ACP workflows end-to-end with gen_ai.usage.* token accounting, register acp as a Class 2 ExecutorCapability adapter (acp.run under Membrane + acp: config block) and update src/AGENTS.md per ADR 0023, and author docs/reference/acp-harnesses.md with 4 harness configs and stdio-only negative boundaries"
max_net_loc: 380
contract_revision: 1
depends_on:
  - acp-client-session-lifecycle-and-capability-fallback
  - gate-receipt-sealing-and-transcript-chunk-streaming
tags:
  - default
scope:
  - src/AGENTS.md
  - tests/acdd/mod.rs
  - tests/acdd/acp/
  - docs/reference/README.md
  - docs/reference/acp-harnesses.md
invariants:
  - 'INV-ACP-CONFINED-STREAMING: ACP runs operate strictly as a local stdio client (no `acdd acp serve` agent server) and record accurate `gen_ai.usage.*` counts on claims.'
acceptance_criteria:
  - 'AC-3: Mixed shell + ACP E2E tests in `tests/acdd/acp/` pass token-accounting and guardrail assertions, and `docs/reference/acp-harnesses.md` validates 4 harness configs (Claude Code, Codex, Gemini CLI, OpenCode) plus stdio-only boundaries.'
status: planned
subtasks:
  - subtask_ref: mixed-shell-acp-e2e-and-tokens
    title: "Add mixed shell + ACP E2E tests and gen_ai.usage.* token-accounting verification in tests/acdd/acp/"
  - subtask_ref: acp-harnesses-reference-doc
    title: "Author docs/reference/acp-harnesses.md covering 4 harness configs and stdio-only negative boundaries"
```
