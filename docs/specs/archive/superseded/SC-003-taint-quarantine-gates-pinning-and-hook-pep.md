---
id: SC-003-taint-quarantine-gates-pinning-and-hook-pep
title: "Split Taint, Quarantine Gates, Control-Plane Pinning, and Hook PEP"
spec: contract
status: cancelled
cancellation_reason: "superseded by SEC-010"
depends_on:
  - SC-002-process-sandbox-spi-and-l7-egress-proxy
  - AC-008-always-on-reactive-triggers-and-deferred-approvals
  - UX-008-declarative-hooks-policy-git-guards-and-custom-harnesses
guidance:
  hitl: pro
owners:
  - crates/acdd-state/src/
  - crates/acdd-sandbox/
  - src/cli/hooks/
  - tests/
  - docs/reference/
invariants:
  - 'INV-GUARD-QUARANTINE-FLOOR: Gates with pkg, net:write, or vcs.push effects reject own untrusted_external taint; untrusted_workspace edits do not trigger this floor.'
  - 'INV-GUARD-PINNED-INSTRUCTIONS: Agents execute AGENTS.md, SKILL.md, guidance, and workflow content pinned to the base commit hash; in-run edits stay inactive until approved.'
  - 'INV-HOOKS-FAIL-CLOSED-REQUIRED-ONLY: Deny-class pre_tool hooks fail closed under enforcement: required sandboxes while advisory interactive hooks stay read-only and fail open (preserving no Stop hook).'
acceptance_criteria:
  - 'AC-1: Run taint persists untrusted_external vs untrusted_workspace separately and enforces the quarantine-gate floor over typed JSON proofs.'
  - 'AC-2: Base-commit instruction and full skill-bundle (SKILL.md, scripts/, references/) pinning plus MCP tool-description hash pinning trigger ask on drift or rug-pull changes; optional on-demand host-side upstream verification compares pinned source SHA-256 and diff via read-only proxy GET (no arbitrary web search or automatic network calls).'
  - 'AC-3: Package registry proxy enforces name, version, and minimum-age policy with lockfile checks and ask escalation.'
  - 'AC-4: UX-008 hook mechanics delegate policy verdicts to host guard PDP, record post_tool taint, and add session_start pinned policy injection (coordinated with INV-HOOKS-NO-STOP-HOOK, keeping Stop absent).'
required_skills:
  - acdd
  - agent-instructions
repositories: []
linked_to: []
---

# `SC-003`: Split Taint, Quarantine Gates, Control-Plane Pinning, and Hook PEP

Completes the prompt-injection defense layers on top of the `SC-002` sandbox/proxy and integrates `UX-008` hook mechanics with `guard` PDP decisions.

### task: split-taint-and-quarantine-floor

```yaml
task_ref: split-taint-and-quarantine-floor
target: "Persist split untrusted_external vs untrusted_workspace taint in acdd-state and enforce the quarantine-gate floor over typed proofs"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-state/src/
  - tests/core.rs
  - docs/reference/workflows.md
invariants:
  - 'INV-GUARD-QUARANTINE-FLOOR'
acceptance_criteria:
  - 'AC-1: Privileged gates reject own untrusted_external taint, allow untrusted_workspace builds/tests, and accept reader-gate output only via typed JSON proofs.'
status: planned
subtasks:
  - subtask_ref: persisted-run-taint
    title: "Persist untrusted_external and untrusted_workspace taint plus held memory provenance in acdd-state"
  - subtask_ref: quarantine-floor-enforcement
    title: "Block pkg, net:write, and vcs.push gates carrying own untrusted_external taint"
```

### task: instruction-and-mcp-pinning

```yaml
task_ref: instruction-and-mcp-pinning
target: "Pin base-commit instruction files, full skill bundles, and MCP tool descriptions by hash, escalating drift or rug pulls with optional on-demand upstream source verification"
contract_revision: 1
depends_on:
  - split-taint-and-quarantine-floor
tags:
  - default
scope:
  - crates/acdd-state/src/
  - tests/mcp.rs
  - docs/reference/mcp-tools.md
invariants:
  - 'INV-GUARD-PINNED-INSTRUCTIONS'
acceptance_criteria:
  - 'AC-2: Mid-run instruction edits remain inactive until approved, full skill-bundle hashes (SKILL.md, scripts/, references/) and MCP tool description hashes return ask on change, and optional on-demand upstream verification compares declared source repo/commit/tag via host read-only GET without arbitrary web search.'
status: planned
subtasks:
  - subtask_ref: base-commit-instruction-pinning
    title: "Bind AGENTS.md, SKILL.md plus scripts/ and references/, guidance, and workflow hashes to the base commit"
  - subtask_ref: mcp-tool-description-and-upstream-skill-verify
    title: "Record MCP tool description hashes, escalate changes via ask, and add optional on-demand host-side SHA-256/diff check against declared skill upstream source"
```

### task: registry-proxy-and-hook-pep

```yaml
task_ref: registry-proxy-and-hook-pep
target: "Add package-registry age/version policy to the L7 proxy and wire UX-008 pre_tool, post_tool, and session_start hooks to host guard PDP"
contract_revision: 1
depends_on:
  - split-taint-and-quarantine-floor
tags:
  - default
scope:
  - crates/acdd-sandbox/
  - src/cli/hooks/
  - tests/acdd.rs
  - docs/reference/configuration.md
invariants:
  - 'INV-HOOKS-FAIL-CLOSED-REQUIRED-ONLY'
acceptance_criteria:
  - 'AC-3: Registry proxy enforces package allowlist, version, minimum age, and lockfile checks.'
  - 'AC-4: pre_tool fails closed on deny-class under enforcement: required, post_tool records untrusted_external taint, session_start injects base-commit pinned policy, and advisory mode stays read-only/fail-open (no Stop hook).'
status: planned
subtasks:
  - subtask_ref: package-registry-policy
    title: "Add package name/version/age filtering and lockfile verification to L7 proxy"
  - subtask_ref: hooks-guard-pdp-wiring
    title: "Delegate UX-008 pre_tool/post_tool verdicts to host guard PDP and add session_start pinned policy injection without adding a Stop hook"
```
