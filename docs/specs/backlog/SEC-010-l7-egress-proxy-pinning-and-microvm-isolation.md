---
id: SEC-010-l7-egress-proxy-pinning-and-microvm-isolation
title: "L7 TLS package-registry egress proxy, base-commit instruction & MCP tool pinning (Hook PEP), split taint quarantine floors, and kill-criterion-gated libkrun MicroVM backend"
spec: contract
status: planned
track: sec
binary: acdd-gw
release: "backlog"
supersedes:
  - SC-002-l7-proxy
  - SC-003-taint-quarantine-gates-pinning-and-hook-pep
  - SC-004-optional-microvm-backend-and-acp-isolation
depends_on:
  - SEC-001-guard-pdp-taint-and-process-sandbox
  - GW-002-execution-broker-tool-pool-and-host-telemetry
  - STATE-005-fold-acdd-state-into-root-control-plane
guidance:
  hitl: pro
owners:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-gw/Cargo.toml
  - crates/acdd-core/src/
  - crates/acdd-gw/src/
  - crates/acdd/src/
  - crates/acdd/tests/
  - docs/architecture/
  - docs/reference/
invariants:
  - 'INV-GUARD-QUARANTINE-FLOOR: Gates with `pkg`, `net:write`, or `vcs.push` effects reject own `TaintClass::UntrustedExternal` taint over typed JSON proofs; `UntrustedWorkspace` edits remain allowed for build/test.'
  - 'INV-GUARD-PINNED-INSTRUCTIONS: Agents execute `AGENTS.md`, full skill bundles (`SKILL.md`, `scripts/`, `references/`), guidance, workflows, and MCP tool descriptions pinned by hash to the base commit; mid-run drift or rug-pull changes stay inactive and trigger `ask` escalation.'
  - 'INV-HOOKS-FAIL-CLOSED-REQUIRED-ONLY: `pre_tool` hooks delegate policy verdicts to host `guard` PDP and fail closed on deny-class verdicts under `enforcement: required` sandboxes while advisory interactive hooks stay read-only/fail-open, `post_tool` records `UntrustedExternal` taint, and `session_start` injects base-commit pinned policy (zero `Stop` hook).'
  - 'INV-SANDBOX-L7-PROXY-AND-NO-SECRETS: Sandboxed workers never hold upstream API keys or raw env/SSH secrets; host L7 HTTP/TLS proxy over unix socket terminates TLS with a sandbox-only CA, enforces host/path/method allowlists, request-body caps, and package-registry SHA-256/age/lockfile policy, injects API keys only for allowed hosts, and logs every request to `acdd-cas`-anchored audit.'
  - 'INV-MICROVM-OPT-IN-LOCAL-TARGET: Optional `libkrun` `VmBackend` implements `SandboxProvider` behind a feature flag/helper binary (gated by Linux KVM / macOS HVF kill-criterion spike), enforces pinned signed OCI images and vsock-only egress, and mounts an ephemeral local overlay for `/tmp` and `CARGO_TARGET_DIR` instead of building `target/` over `virtio-fs`.'
acceptance_criteria:
  - 'AC-1: GIVEN persisted `UntrustedExternal` vs `UntrustedWorkspace` taint, base-commit hashes for `AGENTS.md` + full skill bundles (`SKILL.md`, `scripts/`, `references/`) + workflows, and MCP tool-description hashes, WHEN a privileged gate runs with `UntrustedExternal` or a skill/tool mutates mid-run, THEN quarantine floors block `pkg`/`net:write`/`vcs.push`, mid-run drift triggers `ask`, and optional on-demand host-side read-only proxy GET compares declared upstream SHA-256 and diff.'
  - 'AC-2: GIVEN host L7 HTTP/TLS proxy over unix socket with sandbox-only CA, WHEN sandboxed processes make outbound requests or package-registry installs, THEN host/path/method allowlists, method asymmetry / body caps, package name/version/minimum-age/SHA-256/lockfile checks, per-host credential injection, and `acdd-cas`-backed egress audit logging are enforced with zero secrets inside the worker.'
  - 'AC-3: GIVEN `pre_tool`, `post_tool`, and `session_start` hooks delegated to host `guard` PDP, WHEN invoked under `enforcement: required` vs `advisory`, THEN deny-class `pre_tool` fails closed only under `required`, `post_tool` taints external reads, `session_start` injects pinned policy, and no `Stop` hook is registered.'
  - 'AC-4: GIVEN the Linux KVM / macOS HVF `libkrun` spike passing startup/vsock/I/O thresholds, WHEN feature-gated `VmBackend` executes ACP sessions and companion services behind `SandboxProvider`, THEN pinned signed OCI images, vsock-only L7 proxy egress, `/tmp` + `CARGO_TARGET_DIR` ephemeral overlays (plus optional Lima/WSL2 fallback seam) isolate execution without leaking host credentials.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# SEC-010: L7 TLS package-registry egress proxy, base-commit instruction & MCP tool pinning (`Hook PEP`), split taint quarantine floors, and optional `libkrun` MicroVM backend

`SEC-010` consolidates and restores deferred milestones [`SC-002`](../archive/superseded/SC-002-process-sandbox-spi-and-l7-egress-proxy.md) (L7 egress proxy), [`SC-003`](../archive/superseded/SC-003-taint-quarantine-gates-pinning-and-hook-pep.md), and [`SC-004`](../archive/superseded/SC-004-optional-microvm-backend-and-acp-isolation.md) on top of `SEC-001`, `GW-002`, and `STATE-004` ([ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md), [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md)).

## Supersedes Mapping (`SC-002` L7 + `SC-003` + `SC-004` -> `SEC-010`)

| Former Task (`SC-002`..`SC-004`) | Consolidated `SEC-010` Task | Wave |
|---|---|---|
| `SC-003/split-taint-and-quarantine-floor` + `SC-003/instruction-and-mcp-pinning` | `taint-quarantine-floor-and-instruction-pinning` | `0` (parallel) |
| `SC-002/host-l7-egress-proxy` + `SC-003/package-registry-policy` | `l7-egress-proxy-and-registry-policy` | `0` (parallel) |
| `SC-003/hooks-guard-pdp-wiring` | `hook-pep-guard-pdp-and-session-start` | `1` (parallel) |
| `SC-004/libkrun-spike-and-vm-backend` + `SC-004/acp-and-services-sandbox-wiring` | `optional-libkrun-microvm-and-acp-isolation` | `1` (parallel) |

## Tasks in this milestone

### task: taint-quarantine-floor-and-instruction-pinning

```yaml
task_ref: taint-quarantine-floor-and-instruction-pinning
target: "Persist split UntrustedExternal vs UntrustedWorkspace taint + held memory provenance, enforce INV-GUARD-QUARANTINE-FLOOR (pkg, net:write, vcs.push) over typed JSON proofs, pin AGENTS.md + full skill bundles (SKILL.md, scripts/, references/) + workflows + MCP tool descriptions by base-commit hash with ask escalation on drift, and add optional on-demand host-side read-only proxy GET upstream SHA-256 verification"
contract_revision: 1
depends_on: []
tags:
  - default
max_net_loc: 420
scope:
  - crates/acdd-core/src/guard/
  - crates/acdd/src/machine/
  - crates/acdd/src/store/
  - crates/acdd/src/usecases/
  - crates/acdd/src/mcp/
  - crates/acdd/tests/core/
  - crates/acdd/tests/mcp/
invariants:
  - 'INV-GUARD-QUARANTINE-FLOOR: `pkg`, `net:write`, and `vcs.push` reject own `UntrustedExternal` taint while `UntrustedWorkspace` builds/tests remain permitted.'
  - 'INV-GUARD-PINNED-INSTRUCTIONS: Full skill-bundle and MCP tool-description hashes trigger `ask` on mid-run change.'
acceptance_criteria:
  - 'AC-1: Split taint quarantine floors, reader-gate typed JSON proofs, base-commit instruction/skill-bundle pinning, MCP tool-description hash drift escalation, and optional upstream SHA-256/diff check pass unit and MCP tests.'
status: planned
subtasks:
  - subtask_ref: split-taint-and-quarantine-floor
    title: "Persist UntrustedExternal vs UntrustedWorkspace taint and enforce pkg/net:write/vcs.push quarantine floor"
  - subtask_ref: full-skill-bundle-and-mcp-pinning
    title: "Pin AGENTS.md, full skill bundles (SKILL.md/scripts/references), workflows, and MCP tool descriptions with on-demand upstream SHA-256 check"
```

### task: l7-egress-proxy-and-registry-policy

```yaml
task_ref: l7-egress-proxy-and-registry-policy
target: "Implement host L7 HTTP/TLS egress proxy over unix socket in crates/acdd-gw with sandbox-only CA termination, host/path/method allowlists, request-body caps, host-held API key injection, acdd-cas egress audit entries, and package-registry allowlist/version/minimum-age/SHA-256/lockfile filtering"
contract_revision: 1
depends_on: []
tags:
  - default
max_net_loc: 450
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-gw/Cargo.toml
  - crates/acdd-gw/src/proxy/
  - crates/acdd-gw/src/net/
  - crates/acdd/tests/acdd/
invariants:
  - 'INV-SANDBOX-L7-PROXY-AND-NO-SECRETS: Worker processes hold zero raw API keys; L7 proxy injects credentials per allowed host, filters unvetted registry packages, and audits every request via `acdd-cas`.'
acceptance_criteria:
  - 'AC-2: Sandbox-only CA TLS proxy enforces host/path/method allowlists, POST body caps, API key injection, registry age/version/SHA-256/lockfile policy, and structured CAS egress audit logging.'
status: planned
subtasks:
  - subtask_ref: sandbox-ca-l7-proxy-and-cas-audit
    title: "Implement sandbox-only CA TLS termination, allowlists, body caps, credential injection, and CAS egress audit in crates/acdd-gw/src/proxy/"
  - subtask_ref: package-registry-sha256-age-lockfile
    title: "Add package-registry name, version, minimum-age, SHA-256, and lockfile verification with ask escalation"
```

### task: hook-pep-guard-pdp-and-session-start

```yaml
task_ref: hook-pep-guard-pdp-and-session-start
target: "Delegate pre_tool, post_tool, and session_start hooks in src/cli/hooks/ to host guard PDP (fail-closed deny under enforcement: required, advisory read-only/fail-open, post_tool UntrustedExternal taint, session_start pinned policy injection, preserving zero Stop hook) and update workflow/MCP reference docs"
contract_revision: 1
depends_on:
  - taint-quarantine-floor-and-instruction-pinning
tags:
  - default
max_net_loc: 280
scope:
  - crates/acdd/src/cli/hooks/
  - docs/reference/workflows.md
  - docs/reference/mcp-tools.md
  - crates/acdd/tests/acdd/
invariants:
  - 'INV-HOOKS-FAIL-CLOSED-REQUIRED-ONLY: `pre_tool` fails closed only under `enforcement: required`; advisory mode stays read-only/fail-open with zero `Stop` hook.'
acceptance_criteria:
  - 'AC-3: Hook->PDP delegation passes `required` vs `advisory` mode matrix, `post_tool` taint recording, and `session_start` pinned-policy injection tests.'
status: planned
subtasks:
  - subtask_ref: hooks-pdp-and-session-start
    title: "Wire pre_tool/post_tool/session_start to host guard PDP and update workflows.md and mcp-tools.md"
```

### task: optional-libkrun-microvm-and-acp-isolation

```yaml
task_ref: optional-libkrun-microvm-and-acp-isolation
target: "Execute Linux KVM / macOS HVF libkrun kill-criterion spike and implement feature-gated VmBackend under SandboxProvider in crates/acdd-gw (pinned signed OCI images, vsock-only L7 proxy egress, ephemeral local /tmp + CARGO_TARGET_DIR overlay, optional Lima/WSL2 fallback seam) wired to ACP sessions and companion services without leaking host credentials"
contract_revision: 1
depends_on:
  - l7-egress-proxy-and-registry-policy
tags:
  - default
max_net_loc: 420
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-gw/Cargo.toml
  - crates/acdd-gw/src/vm/
  - crates/acdd-gw/src/exec/
  - crates/acdd-core/src/ports/
  - crates/acdd/src/acp/
  - docs/architecture/
  - docs/reference/configuration.md
  - crates/acdd/tests/core/
invariants:
  - 'INV-MICROVM-OPT-IN-LOCAL-TARGET: `libkrun` stays feature-gated behind `SandboxProvider`, enforces pinned signed OCI images + vsock-only egress, and mounts local ephemeral `/tmp` + `CARGO_TARGET_DIR` overlays.'
acceptance_criteria:
  - 'AC-4: Kill-criterion spike records Linux KVM / macOS HVF startup, vsock proxy, cargo build I/O, and packaging feasibility; feature-gated `VmBackend` passes `SandboxProvider` parity, `/tmp` + `CARGO_TARGET_DIR` overlay, vsock-only egress, and ACP/companion-service credential-isolation tests.'
status: planned
subtasks:
  - subtask_ref: libkrun-spike-and-vm-backend
    title: "Run Linux KVM / macOS HVF libkrun kill-criterion spike and implement feature-gated VmBackend with local /tmp + CARGO_TARGET_DIR overlay"
  - subtask_ref: acp-and-services-vm-isolation
    title: "Wire ACP harness sessions and companion services through SandboxProvider with vsock L7 proxy egress and docs"
```
