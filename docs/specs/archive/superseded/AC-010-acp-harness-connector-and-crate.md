---
id: AC-010-acp-harness-connector-and-crate
title: "ACP harness connector crate (crates/acdd-acp): AgentExecutor seam, Zed agent-client-protocol SDK client, auto-injected acdd mcp, session reuse, and scope-guarded permissions"
doc_type: contract
status: cancelled
cancellation_reason: "superseded by STATE-004"
depends_on:
  - AC-005-unified-swarm-gates-and-peer-board-coordination
  - AC-007-unified-observability-board-otlp-and-metrics
guidance:
  hitl: pro
owners:
  - Cargo.toml
  - crates/acdd-acp/
  - crates/acdd-state/src/runner/
  - crates/acdd-state/src/workflow/
  - crates/acdd-state/src/usecases/
  - src/cli/
  - tests/acdd/
  - tests/commitment_integrity/
  - .acdd/lint/
  - docs/adr/0001-crate-dag-and-layer-boundaries.md
  - docs/adr/0003-unified-profile-graph-and-state-machine.md
  - docs/architecture/
  - docs/reference/
  - docs/runbooks/
  - skills/acdd/
  - ROADMAP.md
  - CHANGELOG.md
  - docs/milestones/AC-010-acp-harness-connector-and-crate.md
invariants:
  - 'INV-ACP-CRATE-BOUNDARY: crates/acdd-acp depends strictly on acdd-core, acdd-state, and async/ACP transport crates (agent-client-protocol, tokio); it never depends on acdd-index or host src/, and crates/acdd-state remains 100% synchronous without tokio or agent-client-protocol (preserving INV-CORE-LEAF and INV-STATE-NO-INDEX).'
  - 'INV-EXECUTOR-SEAM-COMPAT: crates/acdd-state/src/runner/ defines one canonical synchronous AgentExecutor trait with ShellAgentExecutor as the built-in default so all existing string runner: commands behave identically with zero regression.'
  - 'INV-ACP-SCOPE-GUARDRAILS: AcpPermissionPolicy enforces WorkspacePathPolicy, ClaimResp.scope, protected_paths, and forbidden destructive Git commands fail-closed across session/request_permission and worktree-confined fs/* and terminal/* handlers before any out-of-scope mutation occurs.'
  - 'INV-ACP-CAPABILITY-FALLBACK: AcpAgentExecutor negotiates agentCapabilities on initialize, using session/load for AC-005 AgentReusePolicy and mcpServers auto-injection of acdd mcp when advertised, and degrading deterministically to fresh session/new (with unresolved_findings prompt context) or PATH/env CLI fallback when unsupported.'
  - 'INV-ACP-STRUCTURED-OBSERVABILITY: Every ACP session streams session/update events into bounded .acdd/run/<run_id>/logs/ JSONL traces, propagates gen_ai.usage.* and acdd.session.* telemetry attributes into AC-007 spans, feeds measured token counts back into AC-005 last_context_tokens reuse resets, and issues graceful session/cancel before process-group termination on timeout or signal.'
  - 'INV-DOCS-AND-EXAMPLES-COEVOLUTION: AC-010 ships in the same milestone with updated ADR-0001 (5th library crate acdd-acp and acdd-rule boundary), ADR-0003, architecture/reference/runbook docs, executable ACP workflow examples in skills/acdd/references/acdd-workflow-examples/, ROADMAP.md, and CHANGELOG.md passing acdd docs check, acdd validate, and commitment_integrity.'
acceptance_criteria:
  - 'AC-1: GIVEN a v2 WorkflowDef declaring mixed shell (runner: "...") and ACP (runner: { kind: acp, command: [...], inject_acdd_mcp, permissions }) agents under agents:, WHEN parsed and validated, THEN legacy string shell runners remain 100% compatible, typed ACP configs validate strictly with deny_unknown_fields (rejecting empty commands or unknown keys with ACDD_WORKFLOW_SCHEMA_INVALID), and crates/acdd-state compiles without tokio or agent-client-protocol.'
  - 'AC-2: GIVEN an ACP-configured agent invoked by acdd run against a real stdio ACP mock/harness, WHEN the executor runs, THEN it performs initialize handshake, passes acdd mcp (--worktree, --state-db) in session/new mcpServers when inject_acdd_mcp is enabled, maps AgentDef.models to ACP model/config options, delivers render_claim_prompt_markdown via session/prompt, writes bounded JSONL logs, and sends session/cancel cleanly on timeout.'
  - 'AC-3: GIVEN a rejected gate with AC-005 reuse policy and a persisted last_session_id, WHEN the harness advertises loadSession, THEN AcpAgentExecutor resumes via session/load and feeds measured token usage into last_context_tokens (auto-resetting to session/new once max_reuses or max_context_tokens is exceeded); WHEN loadSession is not advertised, THEN it falls back cleanly to session/new with unresolved_findings.'
  - 'AC-4: GIVEN an ACP harness requesting session/request_permission or invoking client fs/* / terminal/* handlers, WHEN the target path is inside ClaimResp.scope (and not protected), THEN scope_guarded policy approves automatically; WHEN the target touches protected_paths, escapes ClaimResp.worktree, or runs forbidden destructive git commands (git push, git reset --hard), THEN AcpPermissionPolicy rejects fail-closed and logs the blocked action.'
  - 'AC-5: GIVEN the completed AC-010 tree, WHEN verified, THEN ADR-0001 (including INV-ACP-CRATE-BOUNDARY acdd-rule), ADR-0003, docs/architecture/, docs/reference/{workflows,cli,configuration}.md, docs/runbooks/, ACP workflow examples (Claude Code, Codex, Gemini CLI, OpenCode), ROADMAP.md, and CHANGELOG.md pass acdd docs check, acdd validate, and commitment_integrity with zero errors.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
---

# AC-010: ACP harness connector crate (`crates/acdd-acp`)

## Goal & Non-goals

**Goal.** Introduce `crates/acdd-acp` built on Zed's official `agent-client-protocol` Rust SDK so `acdd run` acts as a first-class **ACP Client** capable of driving any ACP-compatible external coding harness (Claude Code, Codex, Gemini CLI, OpenCode, Goose, etc.) per workflow agent role—with automatic `acdd mcp` injection, native `session/load` reuse aligned with [AC-005](../AC-005-unified-swarm-gates-and-peer-board-coordination.md), `gen_ai.usage.*` observability aligned with [AC-007](AC-007-unified-observability-board-otlp-and-metrics.md), and real-time `scope:`/`protected_paths` permission guardrails—while structuring `crates/acdd-acp` cleanly so future **ACP Agent** mode (`acdd acp serve` for Zed/JetBrains/Neovim) can be added in the same crate without duplicating transport, SDK, or policy code.

**Non-goals.**
- Implementing the reverse **ACP Agent** server (`acdd acp serve`) in this milestone (intentionally deferred to a compact follow-up once `AC-010` client mode and `AC-009` host services stabilize; `crates/acdd-acp` keeps client/policy/mapping modules cleanly separated so adding `src/agent/` later is additive).
- Adding `tokio` or `agent-client-protocol` to `crates/acdd-core`, `crates/acdd-spec`, `crates/acdd-state`, or `crates/acdd-index` (`INV-ACP-CRATE-BOUNDARY`, `INV-STATE-NO-INDEX`).
- Replacing existing shell `runner:` commands or breaking `mode: subagent` manual orchestration.
- Network/HTTP ACP transports or remote multi-host harness orchestration (stdio NDJSON local process transport only in `AC-010`).

## Agreed contracts

### 1. Crate DAG & Sync/Async Boundary

- `crates/acdd-state/src/runner/` exposes a synchronous `AgentExecutor` trait (`execute(&self, req: &RoleSpawnBorrow<'_>, ...) -> Result<RoleSpawnOutcome, AcddError>`), with `ShellAgentExecutor` wrapping the existing `spawner.rs` subprocess path.
- `crates/acdd-acp` depends strictly on `acdd-core`, `acdd-state`, `agent-client-protocol`, and `tokio`.
- `AcpAgentExecutor` bridges synchronous `acdd-state` worker threads to Zed's `!Send`/`LocalSet` ACP SDK via a per-invocation `tokio::runtime::Builder::new_current_thread()` + `tokio::task::LocalSet`, scaling safely with `acdd run --jobs N` without leaking async runtimes into `acdd-state`.

### 2. Workflow Schema (`AgentDef.runner`)

- Extends `AgentDef.runner` (post-`AC-005`) via `#[serde(untagged)]`:
  - Legacy string form: `runner: "codex exec ..."` → `AgentRunnerConfig::Shell(String)`.
  - Typed ACP form:
    ```yaml
    agents:
      builder:
        mode: subagent
        reuse: { policy: on_reject, max_reuses: 1, max_context_tokens: 100000 }
        models: ["gpt-5.3-codex:high"]
        runner:
          kind: acp
          command: ["codex-acp"]
          inject_acdd_mcp: true
          permissions: scope_guarded   # scope_guarded | auto_approve | strict
    ```

### 3. ACP Client Lifecycle & Guardrails

1. **Handshake**: Spawn child process in `ClaimResp.worktree` (scrubbing git env + applying `env_allowlist` hygiene), run `initialize`, inspect `agentCapabilities`.
2. **Session setup / reuse**:
   - If `AC-005` reuse state supplies `last_session_id` within `max_reuses`/`max_context_tokens` and `agentCapabilities.loadSession == true`, call `session/load`.
   - Otherwise call `session/new` with `cwd: worktree` and `mcpServers: [acdd mcp --worktree <wt> --state-db <db>]` (when `inject_acdd_mcp: true`), then apply `AgentDef.models` via ACP model/config options.
3. **Prompt & streaming**: Send `render_claim_prompt_markdown(...)` via `session/prompt`; record `session/update` events to bounded `.acdd/run/<run_id>/logs/<slug>-rev<N>-acp.jsonl`, emit `gen_ai.usage.*` / `acdd.session.*` spans, and send `session/cancel` on timeout/interrupt before falling back to process-group kill.
4. **Permission & FS/Terminal policy**: Evaluate `session/request_permission`, `fs/*`, and `terminal/*` through `AcpPermissionPolicy` backed by `acdd_core::path_policy::WorkspacePathPolicy`, `ClaimResp.scope`, and `protected_paths`.

## Tasks in this milestone

### task: executor-seam-and-acdd-acp-crate-scaffold

```yaml
task_ref: executor-seam-and-acdd-acp-crate-scaffold
target: "Introduce the synchronous AgentExecutor trait in acdd-state, add typed ACP AgentRunnerConfig schema parsing, and scaffold crates/acdd-acp with Zed agent-client-protocol SDK and ADR-0001 boundary enforcement"
subtasks:
  - subtask_ref: acdd-state-agent-executor-trait
    title: "Extract synchronous AgentExecutor trait in crates/acdd-state/src/runner/ with ShellAgentExecutor as default and inject it into usecases/run.rs"
  - subtask_ref: workflow-acp-runner-schema
    title: "Extend AgentDef.runner in crates/acdd-state/src/workflow/schema.rs with untagged Shell | Acp (AcpRunnerConfig) parsing, validation, and inheritance"
  - subtask_ref: acdd-acp-crate-and-test-registration
    title: "Add crates/acdd-acp to Cargo.toml with agent-client-protocol and tokio dependencies, register tests/acdd/acp_runner.rs, and enforce INV-ACP-CRATE-BOUNDARY in .acdd/lint/ and commitment_integrity"
contract_revision: 1
tags:
  - default
depends_on: []
scope:
  - Cargo.toml
  - crates/acdd-acp/Cargo.toml
  - crates/acdd-acp/src/lib.rs
  - crates/acdd-state/src/runner/
  - crates/acdd-state/src/workflow/
  - crates/acdd-state/src/usecases/run.rs
  - .acdd/lint/
  - tests/acdd.rs
  - tests/acdd/acp_runner.rs
  - tests/commitment_integrity/
status: planned
```

- **Wave**: `0` | **Budget**: `~350` net LOC.
- **Seam & mutation proof (`AC-1`)**: `tests/acdd/acp_runner.rs` and `commitment_integrity` prove legacy string `runner:` configs parse identically, typed `kind: acp` configs validate strictly (`ACDD_WORKFLOW_SCHEMA_INVALID` on empty command/unknown fields), and `crates/acdd-state` retains zero `tokio` or `agent-client-protocol` dependencies.

### task: acp-client-lifecycle-mcp-injection-and-session-reuse

```yaml
task_ref: acp-client-lifecycle-mcp-injection-and-session-reuse
target: "Implement AcpAgentExecutor in crates/acdd-acp/src/client/ with LocalSet sync/async bridge, initialize handshake, automatic acdd mcp injection, capability-gated session/load reuse, bounded JSONL tracing, gen_ai.usage telemetry, and graceful session/cancel"
subtasks:
  - subtask_ref: acp-client-connection-and-mcp-injection
    title: "Implement stdio ClientSideConnection lifecycle (initialize, session/new with auto-injected acdd mcp, model/config option mapping, session/prompt, and graceful session/cancel on timeout)"
  - subtask_ref: acp-session-reuse-and-telemetry-bridge
    title: "Integrate AC-005 last_session_id/max_reuses/max_context_tokens with capability-gated session/load fallback and stream session/update into bounded JSONL logs plus AC-007 gen_ai.usage.* spans"
contract_revision: 1
tags:
  - default
depends_on:
  - executor-seam-and-acdd-acp-crate-scaffold
scope:
  - crates/acdd-acp/src/lib.rs
  - crates/acdd-acp/src/client/
  - crates/acdd-state/src/runner/
  - crates/acdd-state/src/usecases/run.rs
  - tests/acdd/acp_runner.rs
status: planned
```

- **Wave**: `1` | **Budget**: `~500` net LOC.
- **Seam & mutation proof (`AC-2`, `AC-3`)**: `tests/acdd/acp_runner.rs` runs an end-to-end stdio mock ACP agent proving `initialize` → `session/new` (verifying `acdd mcp` server entry) → `session/prompt`, `session/load` reuse vs. automatic fallback when `loadSession: false`, token-budget session reset, and `session/cancel` on timeout.

### task: acp-scope-guardrails-and-cli-wiring

```yaml
task_ref: acp-scope-guardrails-and-cli-wiring
target: "Implement fail-closed AcpPermissionPolicy and worktree-confined fs/terminal handlers in crates/acdd-acp/src/policy/ and wire AcpAgentExecutor into acdd run for mixed shell/ACP workflows"
subtasks:
  - subtask_ref: acp-permission-policy-and-confined-handlers
    title: "Implement AcpPermissionPolicy (scope_guarded | auto_approve | strict) enforcing ClaimResp.scope, protected_paths, WorkspacePathPolicy, and destructive git command blocks across session/request_permission, fs/*, and terminal/*"
  - subtask_ref: cli-run-acp-executor-wiring
    title: "Wire CompositeExecutor (Shell + AcpAgentExecutor) into src/cli/ for acdd run so workflows mix shell and ACP harnesses per agent role"
contract_revision: 1
tags:
  - default
depends_on:
  - acp-client-lifecycle-mcp-injection-and-session-reuse
scope:
  - crates/acdd-acp/src/lib.rs
  - crates/acdd-acp/src/policy/
  - crates/acdd-acp/src/client/
  - src/cli/
  - tests/acdd/acp_runner.rs
status: planned
```

- **Wave**: `2` | **Budget**: `~420` net LOC.
- **Seam & mutation proof (`AC-4`)**: `tests/acdd/acp_runner.rs` proves in-scope edits auto-approve under `scope_guarded`, while writes to `protected_paths`, `../` worktree escapes, and `git push`/`git reset --hard` fail closed and log denial diagnostics; mixed shell + ACP workflow executes end-to-end through `acdd run`.

### task: acp-adr-docs-examples-and-verification

```yaml
task_ref: acp-adr-docs-examples-and-verification
target: "Update ADR-0001, ADR-0003, architecture/reference/runbook docs, executable ACP workflow examples (Claude Code, Codex, Gemini CLI, OpenCode), ROADMAP.md, and CHANGELOG.md and pass all repository verification gates"
subtasks:
  - subtask_ref: acp-adr-and-reference-docs
    title: "Document crates/acdd-acp in ADR-0001 (including INV-ACP-CRATE-BOUNDARY acdd-rule), ADR-0003, docs/architecture/, docs/reference/{workflows,cli,configuration}.md, and docs/runbooks/"
  - subtask_ref: acp-workflow-examples-and-roadmap-sync
    title: "Add validated ACP workflow examples under skills/acdd/references/acdd-workflow-examples/ and reconcile ROADMAP.md and CHANGELOG.md; pass acdd docs check and acdd validate"
contract_revision: 1
tags:
  - docs
  - default
depends_on:
  - acp-scope-guardrails-and-cli-wiring
scope:
  - docs/adr/0001-crate-dag-and-layer-boundaries.md
  - docs/adr/0003-unified-profile-graph-and-state-machine.md
  - docs/architecture/
  - docs/reference/workflows.md
  - docs/reference/cli.md
  - docs/reference/configuration.md
  - docs/runbooks/
  - skills/acdd/SKILL.md
  - skills/acdd/references/acdd-workflow-examples/
  - ROADMAP.md
  - CHANGELOG.md
status: planned
```

- **Wave**: `3` | **Budget**: `~300` net LOC (docs & examples).
- **Seam & mutation proof (`AC-5`)**: `acdd docs check`, `acdd validate`, and `cargo test --test commitment_integrity` pass with zero errors on the updated ADR, reference docs, and ACP workflow examples.

## Negative boundaries

- No `tokio` or `agent-client-protocol` dependency in `crates/acdd-core`, `crates/acdd-spec`, `crates/acdd-state`, or `crates/acdd-index`.
- No `acdd-index` or `src/` imports in `crates/acdd-acp`.
- No dead `agent/` stub modules or unused ACP server traits in `AC-010` (`INV-NO-DEAD-CODE-SHIMS`; `acdd acp serve` ships in its own dedicated follow-up milestone).
- No silent fallback that bypasses `protected_paths` or worktree confinement in `AcpPermissionPolicy`.

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: `AC-1`..`AC-5` map 1:1 across Waves 0–3 to `tests/acdd/acp_runner.rs`, `commitment_integrity`, and co-evolved ADR/reference/example deliverables.
- **Correctness**: Every `AC-*` verifies real stdio JSON-RPC protocol exchange against an ACP mock harness, capability-gated fallback, fail-closed permission denial, and compiler/lint-enforced crate boundaries.
- **Coherence**: Sequences cleanly after `AC-005` (`AgentDef` + persisted `last_session_id`/`last_context_tokens`) and `AC-007` (explicit `acdd mcp` subcommand + `gen_ai.usage.*` telemetry), aligning `crates/acdd-acp` as the 5th library crate in [ADR 0001](../../../adr/0001-crate-dag-and-layer-boundaries.md) ready for future `acdd acp serve` agent mode.
