---
id: SC-004-optional-microvm-backend-and-acp-isolation
title: "Optional MicroVM Backend (libkrun) and ACP/Services Isolation"
spec: contract
status: cancelled
cancellation_reason: "superseded by SEC-010"
depends_on:
  - SC-003-taint-quarantine-gates-pinning-and-hook-pep
  - AC-009-authenticated-ingress-interactive-webui-and-http-mcp
  - AC-010-acp-harness-connector-and-crate
guidance:
  hitl: pro
owners:
  - crates/acdd-sandbox/
  - crates/acdd-core/src/ports/
  - crates/acdd-state/src/runner/
  - src/cli/
  - tests/
  - docs/reference/
invariants:
  - 'INV-MICROVM-OPT-IN: libkrun/VMM dependencies stay behind an optional feature or helper binary so base acdd remains portable and statically linked.'
  - 'INV-MICROVM-LOCAL-TARGET: MicroVM runs mount an ephemeral local overlay for /tmp and CARGO_TARGET_DIR instead of building target/ across virtio-fs.'
  - 'INV-MICROVM-HOST-WIRING: acdd-acp and acdd-state never depend on acdd-sandbox (preserving INV-ACP-CRATE-BOUNDARY and INV-STATE-NO-INDEX); host src/cli/ wires the SandboxProvider port.'
acceptance_criteria:
  - 'AC-1: Spike validates libkrun startup, vsock L7 proxy connectivity, cargo build I/O, and packaging on Linux (KVM) and macOS (HVF).'
  - 'AC-2: VmBackend implements SandboxProvider with pinned OCI images, vsock-only egress, and optional Lima/WSL2 fallback path for Windows.'
  - 'AC-3: ACP sessions and AC-009 companion services run through the host-wired SandboxProvider port without leaking host credentials.'
required_skills:
  - acdd
  - agent-instructions
repositories: []
linked_to: []
---

# `SC-004`: Optional MicroVM Backend (`libkrun`) and ACP/Services Isolation

Adds an opt-in hardware-virtualized `microvm` backend under the existing `SC-002` `SandboxProvider` port for fully untrusted third-party code, multi-tenant CI, and isolated ACP/`AC-009` companion services.

### task: libkrun-spike-and-vm-backend

```yaml
task_ref: libkrun-spike-and-vm-backend
target: "Run Linux/macOS libkrun spike and implement optional VmBackend behind SandboxProvider with local ephemeral target/ overlay"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-sandbox/
  - tests/core.rs
  - docs/reference/configuration.md
invariants:
  - 'INV-MICROVM-OPT-IN'
  - 'INV-MICROVM-LOCAL-TARGET'
acceptance_criteria:
  - 'AC-1: Spike records startup latency, cargo build throughput, and packaging feasibility on Linux KVM and macOS HVF.'
  - 'AC-2: Opt-in microvm backend enforces pinned signed OCI images, vsock-only egress, and local /tmp + CARGO_TARGET_DIR overlay.'
status: planned
subtasks:
  - subtask_ref: libkrun-feasibility-spike
    title: "Measure libkrun startup, vsock proxy, I/O, and packaging across Linux KVM and macOS HVF"
  - subtask_ref: optional-vm-backend-impl
    title: "Implement feature-gated VmBackend under SandboxProvider with optional Lima/WSL2 fallback seam"
```

### task: acp-and-services-sandbox-wiring

```yaml
task_ref: acp-and-services-sandbox-wiring
target: "Wire ACP harness sessions and AC-009 companion services through host src/cli/ SandboxProvider port with host-held credentials"
contract_revision: 1
depends_on:
  - libkrun-spike-and-vm-backend
tags:
  - default
scope:
  - crates/acdd-core/src/ports/
  - crates/acdd-state/src/runner/
  - crates/acdd-sandbox/
  - src/cli/
  - tests/acdd.rs
  - docs/reference/workflows.md
invariants:
  - 'INV-MICROVM-OPT-IN'
  - 'INV-MICROVM-HOST-WIRING'
acceptance_criteria:
  - 'AC-3: ACP sessions and AC-009 companion services honor SandboxProvider policy through host wiring and keep host credentials outside the sandbox.'
status: planned
subtasks:
  - subtask_ref: acp-sandbox-session-wiring
    title: "Bind ACP execution via host SandboxProvider port without adding acdd-acp -> acdd-sandbox dependency"
  - subtask_ref: services-sandbox-isolation
    title: "Run AC-009 companion services inside sandbox boundaries with vsock/socket proxy egress"
```
