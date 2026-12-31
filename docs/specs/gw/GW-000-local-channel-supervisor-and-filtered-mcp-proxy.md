---
id: GW-000-local-channel-supervisor-and-filtered-mcp-proxy
title: "Local acdd-gw serve channel supervisor (NDJSON stdio), Keyring SecretRef injection, filtered MCP tool_packs proxy, and bidirectional Telegram/Signal workflow bridge"
spec: contract
status: planned
track: gw
binary: acdd-gw
release: "v0.10"
supersedes: []
depends_on:
  - SEC-001-guard-pdp-taint-and-process-sandbox
guidance:
  hitl: pro
owners:
  - crates/acdd-gw/AGENTS.md
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/main.rs
  - crates/acdd-gw/src/cli/
  - crates/acdd-gw/src/config/
  - crates/acdd-gw/src/exec/
  - crates/acdd-gw/src/secrets/
  - crates/acdd-gw/src/channels/
  - crates/acdd-gw/src/mcp_proxy/
  - crates/acdd-gw/tests/
  - docs/reference/cli-acdd-gw.md
  - docs/runbooks/gateway-local-channels.md
invariants:
  - 'INV-GW-SECRET-REF-ISOLATION: `gw.yaml` stores only symbolic `SecretRef` handles (`keyring://...`, `systemd-cred://...`, `gopass://<allowed_prefix>/...`, `file://...`), never plaintext tokens. `gopass://` enforces a mandatory configured `gopass_allowed_prefix` (e.g. `agents/`) fail-closed. `acdd-gw` resolves secrets in memory and injects them exclusively into the designated channel, runner, or upstream MCP subprocess environment; agent/LLM processes never receive raw credentials.'
  - 'INV-GW-CHANNEL-NDJSON-CONTRACT: `acdd-gw serve` supervises language-agnostic channel subprocesses over bounded NDJSON stdio (`inbound` events out, `outbound` send directives in), enforces declarative `sender`/`chat_id` allow-list ACLs before any workflow or LLM dispatch, and terminates child process trees cleanly (`SIGTERM` -> `SIGKILL`).'
  - 'INV-GW-MCP-PACK-FAIL-CLOSED: `acdd-gw mcp --packs <pack,...>` exposes in `tools/list` and permits in `tools/call` strictly the union of tools declared by the selected `tool_packs` in `gw.yaml`, rejecting any out-of-pack tool call fail-closed with a structured error.'
acceptance_criteria:
  - 'AC-1: GIVEN `gw.yaml` with `channels:` (`command`, `args`, `secrets` map of 1..N `SecretRef`s, `allowed_senders`), `runners:` (`command`, `args`, `secrets` map of 1..N `SecretRef`s), `gopass_allowed_prefix`, and `routes:`, WHEN `acdd-gw serve` or `acdd-gw run <runner> [-- args...]` runs, THEN `acdd-gw` resolves all declared `SecretRef`s via `keyring://`, `systemd-cred://`, `gopass://` (confined strictly to `gopass_allowed_prefix`), or `0600` `file://`, injects them exclusively into the child process env, drops unauthorized channel senders before dispatch, and performs clean teardown on `SIGTERM`/`SIGINT`.'
  - 'AC-2: GIVEN `gw.yaml` defining upstream MCP servers (`mcp_upstreams:`) and named `tool_packs:` (5–10 curated tools per pack), WHEN an agent connects to `acdd-gw mcp --packs <p1,p2>`, THEN `tools/list` returns strictly the selected pack tools and `tools/call` forwards allowed calls while rejecting any non-admitted tool fail-closed.'
  - 'AC-3: GIVEN an inbound message from an authorized Telegram or Signal sender, WHEN `acdd-gw serve` matches its `route`, THEN it dispatches the configured workflow (classify -> select `tool_packs` -> invoke agent/CLI with filtered MCP), and delivers the workflow reply back through the originating channel subprocess in a verified 2-way E2E test.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# GW-000: Local `acdd-gw serve` channel supervisor, `SecretRef` injection, filtered MCP `tool_packs` proxy, and bidirectional Telegram/Signal workflow bridge

`GW-000` delivers an immediately runnable **local vertical slice** of `acdd-gw` ahead of the full distributed `GW-001..003` transport stack ([ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0024](../../adr/0024-domain-agnostic-territory-graph-slicing-and-active-supervisor-engine.md)). It runs as a single binary (`acdd-gw serve` in foreground or under `systemd --user` / `launchd`), has zero scope overlap with `CODE-001`, and establishes the exact `gw.yaml`, `SecretRef`, channel supervisor, and filtered MCP proxy seams reused by `GW-001..003`.

## Quantified Baseline and Target

| Surface | Baseline (`v0.9.5`) | `GW-000` Target |
|---|---|---|
| Local daemon & channel bridge | Oneshot `acdd-gw exec` only; no persistent channel switchboard | Single-binary `acdd-gw serve` supervising N language-agnostic NDJSON stdio channels + `systemd --user` unit template |
| Secret isolation | `.env` files readable by agents | Symbolic `SecretRef` (`keyring://` via `keyring = "3"`) injected per subprocess only; `0` secrets exposed to agent env |
| MCP tool context tax | All ~50–100 upstream tools exposed to every agent | `acdd-gw mcp --packs <list>` exposing strictly **5–10 scoped tools** per task with fail-closed `tools/call` enforcement |
| Bidirectional messaging | None | Verified 2-way E2E loop (Telegram long-polling & Signal `signal-cli` adapters -> workflow -> reply) |

## Tasks in this milestone

### task: gw-yaml-config-and-secret-ref-broker

```yaml
task_ref: gw-yaml-config-and-secret-ref-broker
target: "Define typed gw.yaml schema (channels, runners, schedules/heartbeats, mcp_upstreams, tool_packs, routes, gopass_allowed_prefix, multi-entry SecretRef maps) in crates/acdd-gw/src/config/ and implement OS Keyring + systemd-creds + prefix-confined gopass:// + 0600 file:// SecretRef resolver with `acdd-gw secret set|delete|check` and `acdd-gw run <runner> [-- args...]` CLI without writing plaintext secrets to repo files"
max_net_loc: 380
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-gw/AGENTS.md
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/main.rs
  - crates/acdd-gw/src/config/
  - crates/acdd-gw/src/exec/
  - crates/acdd-gw/src/secrets/
  - crates/acdd-gw/src/cli/mod.rs
  - crates/acdd-gw/src/cli/secret.rs
  - crates/acdd-gw/tests/config_and_secrets.rs
invariants:
  - 'INV-GW-SECRET-REF-ISOLATION'
acceptance_criteria:
  - 'AC-1: `gw.yaml` rejects unknown fields and plaintext inline secrets; `SecretRef` resolves `keyring://` and confined `file://` handles in memory and scrubs secret buffers on drop.'
status: planned
```

### task: gw-serve-ndjson-channel-supervisor

```yaml
task_ref: gw-serve-ndjson-channel-supervisor
target: "Implement `acdd-gw serve` foreground/daemon channel supervisor in crates/acdd-gw/src/channels/ that spawns declared channel subprocesses with per-child SecretRef env injection, exchanges bounded NDJSON inbound/outbound frames over stdio, enforces sender/chat_id ACLs before dispatch, and performs clean process-tree teardown on SIGTERM/SIGINT"
max_net_loc: 420
contract_revision: 1
depends_on:
  - gw-yaml-config-and-secret-ref-broker
tags:
  - default
scope:
  - crates/acdd-gw/src/channels/
  - crates/acdd-gw/src/cli/serve.rs
  - crates/acdd-gw/src/cli/mod.rs
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/tests/channel_supervisor.rs
invariants:
  - 'INV-GW-CHANNEL-NDJSON-CONTRACT'
  - 'INV-GW-SECRET-REF-ISOLATION'
acceptance_criteria:
  - 'AC-1: Mock NDJSON channel subprocess proves inbound ACL filtering, crash restart with bounded backoff, outbound reply routing, and zero child process leaks on shutdown.'
status: planned
```

### task: gw-filtered-mcp-tool-packs-proxy

```yaml
task_ref: gw-filtered-mcp-tool-packs-proxy
target: "Implement `acdd-gw mcp --packs <p1,p2>` stdio MCP proxy in crates/acdd-gw/src/mcp_proxy/ that connects to configured mcp_upstreams (injecting upstream-only SecretRefs), filters `tools/list` to the union of selected tool_packs, and enforces fail-closed `tools/call` rejection for any non-admitted tool"
max_net_loc: 420
contract_revision: 1
depends_on:
  - gw-yaml-config-and-secret-ref-broker
  - gw-serve-ndjson-channel-supervisor
tags:
  - default
scope:
  - crates/acdd-gw/src/mcp_proxy/
  - crates/acdd-gw/src/cli/mcp.rs
  - crates/acdd-gw/src/cli/mod.rs
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/tests/mcp_proxy.rs
invariants:
  - 'INV-GW-MCP-PACK-FAIL-CLOSED'
  - 'INV-GW-SECRET-REF-ISOLATION'
acceptance_criteria:
  - 'AC-2: Mock upstream MCP server exposing 20 tools proves `acdd-gw mcp --packs narrow` exposes only the 3 declared tools in `tools/list`, forwards allowed `tools/call`, and rejects unpermitted tool calls fail-closed.'
status: planned
```

### task: gw-inbound-workflow-bridge-and-tg-signal-runbook

```yaml
task_ref: gw-inbound-workflow-bridge-and-tg-signal-runbook
target: "Wire `acdd-gw serve` route dispatch (inbound message -> classify/workflow command or `acdd blackboard post` with selected `tool_packs` -> outbound reply frame to originating channel) plus universal periodic `schedules:` heartbeat runner (`every_secs`, `timeout_secs`, `on_failure` channel alert for session/cookie keepalive), ship systemd user service template, and operator runbook for Telegram/Signal"
max_net_loc: 420
contract_revision: 1
depends_on:
  - gw-serve-ndjson-channel-supervisor
  - gw-filtered-mcp-tool-packs-proxy
tags:
  - default
scope:
  - crates/acdd-gw/src/channels/mod.rs
  - crates/acdd-gw/src/channels/router.rs
  - crates/acdd-gw/src/channels/scheduler.rs
  - crates/acdd-gw/src/cli/serve.rs
  - crates/acdd-gw/tests/bidirectional_workflow_e2e.rs
  - docs/reference/cli-acdd-gw.md
  - docs/runbooks/gateway-local-channels.md
invariants:
  - 'INV-GW-CHANNEL-NDJSON-CONTRACT'
  - 'INV-GW-MCP-PACK-FAIL-CLOSED'
acceptance_criteria:
  - 'AC-3: Bidirectional E2E test proves inbound authorized message triggers route dispatch, selects narrow tool_packs, and emits correlated outbound reply back to the originating channel; runbook documents Telegram, Signal, Keyring setup, and `systemd --user` daemon startup.'
status: planned
```

## Negative boundaries

- No Noise_IK, SSH bridge, remote multi-host replication, OTLP shipping, or warm `acdd-code --gw` in `GW-000` (all remain in `GW-001..003`).
- Zero `rusqlite` dependency in `crates/acdd-gw` (`INV-GW-ZERO-SQLITE`).
- Zero plaintext tokens or `.env` files committed or read by default.
