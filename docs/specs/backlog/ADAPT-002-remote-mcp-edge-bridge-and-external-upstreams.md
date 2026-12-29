---
id: ADAPT-002-remote-mcp-edge-bridge-and-external-upstreams
title: "Domain-pure Remote MCP Stdio Bridge, External Streamable HTTP MCP Upstreams, L4 Tool RPC with CAS Spill, and Optional Web AI Connector Profiles"
spec: contract
status: planned
track: gw
binary: acdd-gw
release: "backlog"
supersedes: []
depends_on:
  - CAS-001-chunked-stream-store-and-scrubbing
  - SEC-001-guard-pdp-taint-and-process-sandbox
  - GW-001-l4-noise-transport-topology-and-keyring
  - GW-002-execution-broker-tool-pool-and-host-telemetry
  - GW-003-warm-code-epitaxy-memory-bus-and-webhooks
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/contracts/tool_plane.rs
  - crates/acdd-core/src/ports/wire/
  - crates/acdd-gw/src/tool/
  - crates/acdd-gw/src/ingress/
  - crates/acdd-gw/src/cli/
  - docs/reference/cli-acdd-gw.md
invariants:
  - 'INV-GW-STANDALONE-NO-ACDD-STATE: Remote MCP bridging runs standalone in any directory without `crates/acdd`, `.acdd/state.sqlite`, or a local Git repository, reusing `peers:` from `~/.acdd/workspaces.yaml` (`workspaces: []` optional) and `upstreams:`/`profiles:` from `~/.acdd/gw.yaml`.'
  - 'INV-MCP-AT-EDGES-ONLY: MCP JSON-RPC 2.0 framing (`initialize`, `tools/list`, `tools/call`, SSE, `Mcp-Session-Id`) terminates strictly at `acdd-gw` edges; internal routing and L4 peer RPC operate exclusively on canonical `acdd-core::contracts::tool_plane` DTOs.'
  - 'INV-UPSTREAM-CREDENTIAL-CONFINEMENT: Upstream MCP tokens (env / OS Keyring) stay confined to the `acdd-gw` host holding the upstream connection and never leak to client harnesses.'
  - 'INV-OUTPUT-TAINT-AND-CAS-SPILL: Remote/external MCP outputs pass `acdd-cas` pre-hash secret scrubbing, receive `TaintClass::UntrustedExternal`, and spill payloads above `inline_byte_cap` (default `32 KiB`) into `acdd-cas` with a read-only `gw__cas_read_slice` descriptor.'
  - 'INV-NAMESPACE-COLLISION-FREE: External tools mount under explicit collision-free prefixes (`<upstream>__<tool>` or `<peer>__<upstream>__<tool>`, matching `^[a-zA-Z0-9_-]{1,64}$`).'
acceptance_criteria:
  - 'AC-1: `acdd-gw mcp --profile <name>` (shared `gw.sock` or daemonless fallback) and `acdd-gw call <peer/upstream.tool>` route calls across local/remote `ToolUpstream` adapters (`McpStdioUpstream` from `GW-002` and `McpHttpUpstream`) with ETag catalog caching, SSRF guards, cancellation propagation, and `acdd-cas` spill.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# ADAPT-002: Domain-pure Remote MCP Stdio Bridge, External Streamable HTTP MCP Upstreams, and L4 Tool RPC with CAS Spill

Conserves the remote and external MCP bridge in the post-`v0.10` backlog, extending the `GW-001` `workspaces.yaml` peer topology (`INV-SINGLE-OWNER`, zero duplicate `peers:` config), the `GW-002` `ToolUpstream` pool (`crates/acdd-gw/src/tool/`), and the `GW-003` Streamable HTTP `/mcp` ingress ([ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md), [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md)).

## Tasks in this milestone

### task: core-tool-plane-dtos-and-l4-tool-rpc

```yaml
task_ref: core-tool-plane-dtos-and-l4-tool-rpc
target: "Promote canonical ToolUri, ToolSpec, ToolCallReq, ToolCallOut, and ToolContentBlock DTOs plus bijective MCP name mapper into crates/acdd-core/src/contracts/tool_plane.rs, add L4 Noise OP_TOOL_CATALOG_REQ/REP (ETag), OP_TOOL_CALL/REPLY/CANCEL frames in crates/acdd-core/src/ports/wire/, and wire acdd-cas secret-scrubbed spill (> inline_byte_cap) with gw__cas_read_slice"
contract_revision: 1
depends_on: []
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-core/src/contracts/tool_plane.rs
  - crates/acdd-core/src/ports/wire/
  - crates/acdd-gw/src/tool/
invariants:
  - 'INV-MCP-AT-EDGES-ONLY: L4 peer tool RPC carries strictly typed `tool_plane` DTOs and CAS blob refs without raw JSON-RPC envelopes.'
  - 'INV-OUTPUT-TAINT-AND-CAS-SPILL: Oversized external tool outputs spill to `acdd-cas` after secret scrubbing and carry `TaintClass::UntrustedExternal`.'
acceptance_criteria:
  - 'AC-1: Bijective MCP name mapping passes collision tests, ETag catalog caching returns 0 schema bytes on cache hit, cancellation propagates via `OP_TOOL_CANCEL`, and payloads > `inline_byte_cap` spill cleanly to `acdd-cas`.'
status: planned
subtasks:
  - subtask_ref: tool-plane-dtos-and-name-mapper
    title: "Define ToolUri/ToolSpec/ToolCallReq/ToolCallOut in acdd-core::contracts::tool_plane and collision-free MCP name bijective mapper"
  - subtask_ref: l4-tool-rpc-and-cas-spill
    title: "Wire L4 OP_TOOL_* routing, ETag catalog cache, cancellation, and acdd-cas spill + gw__cas_read_slice"
```

### task: external-http-mcp-upstream-and-stdio-bridge

```yaml
task_ref: external-http-mcp-upstream-and-stdio-bridge
target: "Implement McpHttpUpstream (Streamable HTTP POST + SSE, Mcp-Session-Id 404 re-init for read-only/idempotent calls, 16 MiB response cap, HTTPS + link-local/metadata SSRF guard, env/Keyring Bearer auth) in crates/acdd-gw/src/tool/mcp_http.rs, inbound acdd-gw mcp|tools|call|doctor bridge (shared gw.sock client with daemonless fallback) in crates/acdd-gw/src/ingress/mcp_stdio.rs, and optional restricted Web AI connector profiles over GW-003 /mcp"
contract_revision: 1
depends_on:
  - core-tool-plane-dtos-and-l4-tool-rpc
tags:
  - default
max_net_loc: 420
scope:
  - crates/acdd-gw/src/tool/
  - crates/acdd-gw/src/ingress/
  - crates/acdd-gw/src/cli/
  - docs/reference/cli-acdd-gw.md
invariants:
  - 'INV-UPSTREAM-CREDENTIAL-CONFINEMENT: Upstream tokens load exclusively from host env or OS Keyring and never cross `gw.sock` or L4 replies.'
  - 'INV-GW-STANDALONE-NO-ACDD-STATE: `acdd-gw mcp --profile <name>` and `acdd-gw call` run in both shared-socket and daemonless modes without requiring `.acdd/`.'
acceptance_criteria:
  - 'AC-1: `McpHttpUpstream` handles JSON and SSE streams, rejects SSRF/link-local targets fail-closed, re-initializes expired `Mcp-Session-Id` safely on read-only calls, and `acdd-gw mcp` exposes partial availability with `notifications/tools/list_changed`.'
status: planned
subtasks:
  - subtask_ref: mcp-http-upstream-adapter
    title: "Implement McpHttpUpstream with Streamable HTTP, SSE framing, SSRF guard, response cap, and env/Keyring Bearer auth"
  - subtask_ref: inbound-stdio-mcp-bridge-and-cli
    title: "Implement acdd-gw mcp|tools|call|doctor (gw.sock + daemonless) and restricted profile routing over GW-003 /mcp"
```
