---
id: SC-002-process-sandbox-spi-and-l7-egress-proxy
title: "Lightweight Process Sandbox SPI and L7 Egress Proxy"
spec: contract
status: cancelled
cancellation_reason: "superseded by SEC-001, GW-002, SEC-010"
depends_on:
  - SC-001-guard-pdp-policy-diff-and-provenance
guidance:
  hitl: pro
owners:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-core/src/ports/
  - crates/acdd-sandbox/
  - crates/acdd-state/src/runner/
  - crates/acdd-state/src/workflow/
  - crates/acdd-state/src/usecases/
  - crates/acdd-state/src/git_ops/
  - src/cli/
  - .acdd/lint/
  - tests/
  - docs/adr/
  - docs/reference/
invariants:
  - 'INV-SANDBOX-NO-HOST-FALLBACK: When enforcement: required is set and sandbox prerequisites are missing, launch fails closed with GUARD_ISOLATION_UNAVAILABLE and never falls back to a bare subprocess (stricter than advisory default; aligns with W-102 when required).'
  - 'INV-SANDBOX-TWO-EXITS: Sandboxed runs reach the outside world only through the host L7 proxy socket and gate-verified TreeOid diff.'
  - 'INV-SANDBOX-NO-SECRETS: Env files, SSH keys, and model API keys never enter sandbox env or filesystem; the proxy injects API keys per allowed host.'
  - 'INV-SANDBOX-PORT-BOUNDARY: acdd-state depends only on the SandboxProvider port in acdd-core/src/ports/ (preserving INV-STATE-NO-INDEX); host src/cli/ wires acdd-sandbox.'
acceptance_criteria:
  - 'AC-1: acdd-core/src/ports/ defines SandboxProvider (SandboxProfile, PreparedSandbox, SandboxResult, operator probe), and optional crates/acdd-sandbox implements it behind a Cargo feature.'
  - 'AC-2: Process backend uses read-only root, confines writes to scope and local target/, blocks ambient network, caps stdout/stderr output, kills the full process tree on timeout/cancel, and cleans up unconditionally on Linux (Landlock/namespaces/seccomp/rlimits) and macOS (Seatbelt).'
  - 'AC-3: Host L7 proxy terminates TLS with a sandbox-only CA, enforces host/path/method allowlists and body caps, injects API keys, and logs every request to audit.'
  - 'AC-4: Workflow/config schema defines enforcement: required | advisory, autonomous runs keep .git free of hooks/remotes, and host src/cli/ submits results strictly via verified TreeOid diff.'
required_skills:
  - acdd
  - agent-instructions
repositories: []
linked_to: []
---

# `SC-002`: Lightweight Process Sandbox SPI and L7 Egress Proxy

Implements the default lightweight `process` sandbox backend (contract-aligned with `W-102 Sandman`, which is Python-implemented) behind an engine-neutral `SandboxProvider` port in `acdd-core/src/ports/`, plus the host L7 egress proxy wired from `src/cli/`.

> [!NOTE]
> Explicitly authorizes `Cargo.toml` / `Cargo.lock` edits in Task 1 to register the optional `crates/acdd-sandbox` member and feature flag, alongside `ADR 0001` and `.acdd/lint/` crate-boundary rules. Sequence `SC-002` and `AC-010` cleanly when both touch `crates/acdd-state/src/runner/`.

### task: sandbox-provider-port-and-process-backend

```yaml
task_ref: sandbox-provider-port-and-process-backend
target: "Define SandboxProvider port in acdd-core/src/ports/, enforcement config schema, and optional crates/acdd-sandbox Linux/macOS process backends"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-core/src/ports/
  - crates/acdd-sandbox/
  - crates/acdd-state/src/workflow/
  - .acdd/lint/
  - tests/commitment_integrity.rs
  - docs/adr/0001-crate-dag-and-layer-boundaries.md
  - docs/reference/configuration.md
invariants:
  - 'INV-SANDBOX-NO-HOST-FALLBACK'
  - 'INV-SANDBOX-NO-SECRETS'
  - 'INV-SANDBOX-PORT-BOUNDARY'
acceptance_criteria:
  - 'AC-1: SandboxProvider port and optional crates/acdd-sandbox compile behind a Cargo feature without C/VMM dependencies in base acdd; ADR 0001 and .acdd/lint/ record crate boundaries.'
  - 'AC-2: Read-only root, write confinement, output caps, process-tree kill, rlimits, operator probe, unconditional cleanup, and fail-closed GUARD_ISOLATION_UNAVAILABLE pass contract tests.'
status: planned
subtasks:
  - subtask_ref: sandbox-port-and-enforcement-schema
    title: "Define SandboxProvider port in acdd-core/src/ports/ and enforcement: required | advisory schema in workflow/config"
  - subtask_ref: sandbox-crate-and-process-adapters
    title: "Register optional crates/acdd-sandbox and implement Linux (Landlock/namespaces/seccomp/rlimits) and macOS (Seatbelt) backends with operator probe and output caps"
```

### task: host-l7-egress-proxy

```yaml
task_ref: host-l7-egress-proxy
target: "Implement host L7 HTTP/TLS egress proxy over unix socket with allowlists, method asymmetry, body caps, credential injection, and audit logging"
contract_revision: 1
depends_on:
  - sandbox-provider-port-and-process-backend
tags:
  - default
scope:
  - crates/acdd-sandbox/
  - tests/core.rs
  - docs/reference/configuration.md
invariants:
  - 'INV-SANDBOX-TWO-EXITS'
  - 'INV-SANDBOX-NO-SECRETS'
acceptance_criteria:
  - 'AC-3: Proxy enforces host/path/method policy, injects API keys only for allowed hosts, blocks oversized POST exfiltration, and writes structured audit entries.'
status: planned
subtasks:
  - subtask_ref: proxy-tls-and-policy-enforcement
    title: "Add TLS termination (sandbox-only CA), host/path/method allowlists, and request-body caps"
  - subtask_ref: proxy-credential-injection-and-audit
    title: "Inject host-held API keys by target host and log every decision to audit"
```

### task: runner-sandbox-integration-and-diff-submit

```yaml
task_ref: runner-sandbox-integration-and-diff-submit
target: "Wire acdd run through SandboxProvider port in acdd-state and concrete acdd-sandbox in src/cli/ with host-verified TreeOid diff submission"
contract_revision: 1
depends_on:
  - host-l7-egress-proxy
tags:
  - default
scope:
  - crates/acdd-state/src/runner/
  - crates/acdd-state/src/usecases/run.rs
  - crates/acdd-state/src/usecases/submit/
  - crates/acdd-state/src/git_ops/
  - src/cli/
  - tests/acdd.rs
  - docs/reference/workflows.md
invariants:
  - 'INV-SANDBOX-NO-HOST-FALLBACK'
  - 'INV-SANDBOX-TWO-EXITS'
  - 'INV-SANDBOX-PORT-BOUNDARY'
acceptance_criteria:
  - 'AC-4: Sandboxed runs execute with no .git hooks/remotes, preserve local target/ speed, and submit solely via host-verified TreeOid diff and guard.diff checks.'
status: planned
subtasks:
  - subtask_ref: runner-port-and-cli-wiring
    title: "Route autonomous launches through SandboxProvider port with host src/cli/ wiring and GUARD_ISOLATION_UNAVAILABLE handling"
  - subtask_ref: host-side-diff-submission
    title: "Apply sandbox output strictly through host-verified TreeOid diff and guard.diff checks"
```
