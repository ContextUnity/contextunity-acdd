---
id: SEC-001-guard-pdp-taint-and-process-sandbox
title: "Pure GuardVerdict & TaintClass PDP in acdd-core, guard.diff hidden-Unicode & skill scans, and fail-closed Landlock/Seatbelt process sandbox in crates/acdd-gw"
spec: contract
status: planned
track: sec
binary: acdd-gw
release: "v0.10"
supersedes:
  - SC-001-guard-pdp-policy-diff-and-provenance
  - SC-002-process-sandbox-spi-and-l7-egress-proxy
depends_on:
  - CORE-001-core-seams-spec-absorption-and-cutover
guidance:
  hitl: pro
owners:
  - crates/acdd-core/AGENTS.md
  - crates/acdd-core/src/contracts/mod.rs
  - crates/acdd-core/src/contracts/guard/
  - crates/acdd-core/src/fs/walk.rs
  - crates/acdd-core/tests/
  - crates/acdd-gw/AGENTS.md
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/cli/
  - crates/acdd-gw/src/sandbox/
  - crates/acdd-gw/src/exec/
  - crates/acdd-gw/src/main.rs
  - crates/acdd-gw/tests/
  - docs/architecture/sandbox.md
invariants:
  - 'INV-GUARD-PDP-PURE-CORE: `GuardVerdict` (`Allow`, `Ask`, `Deny`), `GuardEffect`, and `TaintClass` (`Trusted`, `UntrustedWorkspace`, `UntrustedExternal`) live under `crates/acdd-core/src/contracts/guard/` (keeping `crates/acdd-core/src/` at `<= 15` entries), evaluate deterministically inside pure-Rust `acdd-core` with floor-rule precedence and zero OS/C/SQLite dependencies, and are consumed live by `crates/acdd-gw` (zero `unused_public_api`).'
  - 'INV-GUARD-DIFF-CONTROL-PLANE: Byte-level hidden-Unicode scanning (`U+E0000` tags, bidirectional controls, zero-width characters) and control-plane/skill diff checks (`skills/**/SKILL.md`, script obfuscation, `ACDD_HOOKS=off`, hidden HTML comments) execute in `acdd_core::contracts::guard` and run live inside `acdd-gw exec --oneshot` and `acdd-gw guard diff` without `acdd-code` (host `src/state_bridge/guard_domain.rs` registration lands in Wave 2 `STATE-002` so Wave 1 stays 100% disjoint from `CODE-001`).'
  - 'INV-SANDBOX-NO-HOST-FALLBACK: When `enforcement: required` is configured and kernel isolation prerequisites fail capability probing, sandbox execution fails closed with `ErrorCode::GuardIsolationUnavailable` (`GUARD_ISOLATION_UNAVAILABLE` in `crates/acdd-core/src/errors.rs`) and never falls back to a bare host subprocess.'
  - 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: Sandboxed oneshot execution hides `~/.acdd/`, `.acdd/state.sqlite`, `.env*`, SSH keys, and model API keys, keeps `.git` free of hooks/remotes, confines writes to admitted worktree and local `target/` paths under `net: none`, caps stdout/stderr, kills the full process tree on timeout/cancel, cleans up unconditionally, and submits changes strictly via host-verified `TreeOid` diff.'
acceptance_criteria:
  - 'AC-1: GIVEN untrusted external/workspace inputs and candidate diffs containing `U+E0000` tag characters, Trojan-Source bidirectional/zero-width Unicode, `.acdd/workflows/` edits, hidden HTML comments, obfuscated blobs, or `ACDD_HOOKS=off` bypasses in `skills/**/SKILL.md` / scripts, WHEN `acdd_core::contracts::guard` PDP and `acdd-gw guard diff` / `exec --oneshot` execute, THEN floor rules take precedence over allow rules and hazardous diffs fail closed with typed diagnostics.'
  - 'AC-2: GIVEN `acdd-gw exec --oneshot`, `acdd-gw sandbox probe`, and `acdd-gw guard diff` on Linux (Landlock FS/TCP ABI v1–v4, probed `CLONE_NEWNET` user namespaces, seccomp, rlimits) and macOS (Seatbelt), WHEN prerequisites are absent under `enforcement: required` (including Ubuntu 24.04 AppArmor-restricted userns), THEN launch fails closed with `GUARD_ISOLATION_UNAVAILABLE`; WHEN active isolation runs, `~/.acdd/`, `.acdd/state.sqlite`, `.env*`, SSH keys, outside writes, and outbound network sockets are denied by the OS kernel while local `target/` builds succeed within output byte caps, full process-tree kill, unconditional cleanup, and host-verified `TreeOid` reporting.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# SEC-001: Pure `GuardVerdict` & `TaintClass` PDP in `acdd-core`, `guard.diff` hidden-Unicode & skill scans, and fail-closed Landlock/Seatbelt process sandbox in `crates/acdd-gw`

`SEC-001` delivers the pure-Rust policy decision point, control-plane `guard.diff` security scanner, and zero-daemon `acdd-gw exec --oneshot` / `acdd-gw sandbox probe` / `acdd-gw guard diff` process sandbox under [ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md) and [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md). Workspace manifests (including frozen Linux `landlock` dep), `crates/acdd-gw` scaffolding, `.acdd/lint/zones.yaml`, and `.acdd/lint/rules.yaml` (`ARCH-UNSAFE-CONFINED` and `ARCH-SUBPROCESS-CONFINED` allowlists for `crates/acdd-gw/src/{sandbox,exec}/**`) land upstream in `CORE-001`, allowing `SEC-001` to run in Wave 1 with **zero overlap** against `CODE-001`, `STATE-001`, and `CAS-001`.

## Quantified Baseline and Target

| Surface | Baseline | Target after `SEC-001` |
|---|---|---|
| Pure guard PDP & floor precedence | No `GuardVerdict`/`GuardEffect`/`TaintClass` PDP evaluator in `acdd-core` | Pure deterministic `Allow` / `Ask` / `Deny` evaluator (`evaluate_guard`) with `GuardEffect` and floor-rule precedence in `crates/acdd-core/src/contracts/guard/` (`crates/acdd-core/src/` stays `15/15`) |
| Diff & skill security checks | Zero byte-level `U+E0000` / bidi / zero-width or `skills/**/SKILL.md` obfuscation / bypass checks | Pure scanner (`scan_guard_diff`) in `acdd_core::contracts::guard` wired live in `acdd-gw guard diff` and `acdd-gw exec --oneshot` (host `src/state_bridge/guard_domain.rs` registration follows in Wave 2 `STATE-002`) |
| Process sandbox confinement & kernel probing | No `SandboxProvider` OS backends, capability probe, `GUARD_ISOLATION_UNAVAILABLE` error code, or `acdd-gw exec --oneshot` | `enforcement: required \| advisory` (`SandboxPolicy::build`, `SandboxPolicy::validate_against`), runtime probe (`probe_host_sandbox`) for Ubuntu 24.04 AppArmor userns / Landlock ABI v1–v4 / Seatbelt, Linux + macOS backends isolating `.git` (dir or linked gitfile), output byte caps, tree kill, unconditional cleanup, and host-verified `TreeOid` |

## Supersedes

| Legacy Specification | Disposition in `SEC-001` and Follow-On Specs |
|---|---|
| `SC-001-guard-pdp-policy-diff-and-provenance` | PDP evaluator, `Allow`/`Ask`/`Deny` + `GuardEffect` floor precedence, `U+E0000`/bidi/zero-width Unicode scan, and `skills/**/SKILL.md` + script checks absorbed here (`guard-verdict-pdp-and-effect-floor`, `guard-hidden-unicode-and-control-plane-diff-scan`). Host `guard.diff` `DomainProvider` wiring lands in `STATE-002`, output provenance spotlighting hooks on `acdd_read`/`acdd_search` land in `CODE-001` (`src/format/`), and `Membrane` `UntrustedExternal` quarantine enforcement moves to `SEC-010` (`backlog`). |
| `SC-002-process-sandbox-spi-and-l7-egress-proxy` | `enforcement: required \| advisory`, `INV-SANDBOX-NO-HOST-FALLBACK`, secret/.git exclusion (`INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS`), Linux Landlock/namespaces/seccomp/rlimits, macOS Seatbelt, operator probe, output byte caps, tree kill, unconditional cleanup, and `TreeOid` oneshot execution absorbed here. Full daemonized runner wiring lands in `GW-001`/`GW-002`, while the host L7 HTTP/TLS egress proxy moves to `SEC-010` (`backlog`). |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| Control-plane `guard.diff` ownership (revises legacy `SC-001` `INV-GUARD-DIFF-LINT-OWNER`) | Byte-level hidden-Unicode (`U+E0000` tags, bidi controls, zero-width chars), control-plane diff, and `skills/**` scanning live in pure-Rust `acdd_core::contracts::guard` (never depending on optional `crates/acdd-code/`), invoked live by `acdd-gw` in Wave 1 and registered in `acdd` `src/state_bridge/guard_domain.rs` in Wave 2 (`STATE-002`). |
| `INV-SANDBOX-NO-HOST-FALLBACK` ([ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md)) | `enforcement: required` fails closed with `GUARD_ISOLATION_UNAVAILABLE` when isolation prerequisites are missing and never falls back to an unconfined host subprocess. |
| Kernel capability matrix & `CLONE_NEWNET` probing | Ubuntu 24.04 AppArmor unprivileged user-namespace restrictions, rootless containers, and Landlock ABI v1–v4 (`v4` required for TCP rules on Linux 6.7+; UDP not restricted by Landlock) are probed explicitly via `sandbox/probe.rs` and surfaced via `acdd-gw sandbox probe`. |
| Apple Seatbelt (`sandbox-exec`) deprecation | macOS confinement uses generated Seatbelt profiles in `v0.10`, documenting the deprecation status and review condition for replacing `sandbox-exec` in `docs/architecture/sandbox.md`. |
| Negative boundaries (`v0.10` `SEC-001` scope) | `SEC-001` keeps `net: none` strictly networkless; host L7 egress proxy, taint quarantine enforcement inside `Membrane`, instruction/MCP tool-description hash pinning, and optional `libkrun` MicroVM backends belong to `GW-001`/`GW-002` and `SEC-010` (`backlog`). |

## Tasks in this milestone

### task: guard-verdict-pdp-and-effect-floor

```yaml
task_ref: guard-verdict-pdp-and-effect-floor
target: "Implement deterministic TaintClass, GuardVerdict (Allow, Ask, Deny), GuardEffect, and PDP floor-rule precedence evaluator in crates/acdd-core/src/contracts/guard/ (using ErrorCode::GuardIsolationUnavailable added in CORE-001), export via contracts/mod.rs, and establish upfront submodule ownership maps in crates/acdd-core/AGENTS.md and crates/acdd-gw/AGENTS.md so all subsequent Wave 1-3 builders and arch_review gates receive them via paths.instructions"
max_net_loc: 340
contract_revision: 4
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/AGENTS.md
  - crates/acdd-core/src/contracts/mod.rs
  - crates/acdd-core/src/contracts/guard/mod.rs
  - crates/acdd-core/src/contracts/guard/verdict.rs
  - crates/acdd-core/src/contracts/guard/effect.rs
  - crates/acdd-core/tests/guard_pdp.rs
  - crates/acdd-gw/AGENTS.md
invariants:
  - 'INV-GUARD-PDP-PURE-CORE: PDP evaluation is 100% deterministic in pure-Rust `acdd-core` under `contracts/guard/` (`crates/acdd-core/src/` stays `<= 15`), with zero syscalls, network I/O, or SQLite dependencies, and floor rules always dominate permissive allow rules.'
acceptance_criteria:
  - 'AC-1: Table-driven matrix tests in `crates/acdd-core/tests/guard_pdp.rs` verify `Allow`, `Ask`, and `Deny` outcomes, `GuardEffect` attribution, split `Trusted`/`UntrustedWorkspace`/`UntrustedExternal` taint propagation, floor-rule precedence, and `ErrorCode::GuardIsolationUnavailable` serialization; `crates/acdd-core/AGENTS.md` and `crates/acdd-gw/AGENTS.md` declare the live submodule ownership maps.'
status: planned
subtasks:
  - subtask_ref: guard-verdict-and-effect-types
    title: "Implement TaintClass, GuardVerdict, and GuardEffect in crates/acdd-core/src/contracts/guard/ (using ErrorCode::GuardIsolationUnavailable from CORE-001), export via contracts/mod.rs, and document submodule ownership maps in crates/acdd-core/AGENTS.md and crates/acdd-gw/AGENTS.md"
  - subtask_ref: guard-pdp-floor-precedence-matrix
    title: "Implement deterministic floor-rule precedence evaluator and verify full taint/effect matrix in crates/acdd-core/tests/guard_pdp.rs"
```

### task: guard-hidden-unicode-and-control-plane-diff-scan

```yaml
task_ref: guard-hidden-unicode-and-control-plane-diff-scan
target: "Implement hidden-Unicode (bidi, zero-width, U+E0000 tags), control-plane diff, and skills/**/SKILL.md + script scanner (obfuscation, ACDD_HOOKS=off bypasses, hidden HTML comments) in crates/acdd-core/src/contracts/guard/{unicode,diff}.rs and verify pure-core fixtures in crates/acdd-core/tests/guard_diff.rs"
max_net_loc: 380
contract_revision: 3
depends_on:
  - guard-verdict-pdp-and-effect-floor
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/guard/mod.rs
  - crates/acdd-core/src/contracts/guard/unicode.rs
  - crates/acdd-core/src/contracts/guard/diff.rs
  - crates/acdd-core/tests/guard_diff.rs
  - crates/acdd-core/AGENTS.md
invariants:
  - 'INV-GUARD-DIFF-CONTROL-PLANE: Hidden Unicode, unauthorized control-plane diffs, and hazardous `skills/**` patterns fail closed inside pure-Rust `acdd_core::contracts::guard` without requiring `acdd-code` or host `src/` (`crates/acdd-core/AGENTS.md` documents the `guard` PDP and `Membrane` binding per ADR 0023).'
acceptance_criteria:
  - 'AC-1: `crates/acdd-core/tests/guard_diff.rs` proves detection of bidi overrides, zero-width joiners, `U+E0000` tag characters, hidden HTML comments, obfuscated blobs, and `ACDD_HOOKS=off` bypasses in diffs and `skills/**/SKILL.md`/scripts via `acdd_core::contracts::guard`.'
status: planned
subtasks:
  - subtask_ref: unicode-and-skill-diff-scanner
    title: "Implement pure-Rust hidden-Unicode (bidi, zero-width, U+E0000 tags), control-plane diff, and skills/** scanner in crates/acdd-core/src/contracts/guard/{unicode,diff}.rs"
  - subtask_ref: guard-diff-adversarial-matrix
    title: "Export unicode/diff from contracts/guard/mod.rs and verify adversarial fixtures in crates/acdd-core/tests/guard_diff.rs"
```

### task: sandbox-policy-model-probe-and-no-host-fallback

```yaml
task_ref: sandbox-policy-model-probe-and-no-host-fallback
target: "Land vertical Wave 1 slice in crates/acdd-gw: SandboxProvider SPI, SandboxPolicy (enforcement: required | advisory, full <worktree>/.git dir/gitfile and ~/.acdd/.env*/SSH/API-key exclusions), kernel capability probe (Ubuntu 24.04 AppArmor userns, Landlock ABI v1-v4, Seatbelt deprecation status), fail-closed GUARD_ISOLATION_UNAVAILABLE contract, minimal fail-closed LinuxSandboxBackend/SeatbeltSandboxBackend SandboxProvider impls (zero todo!()), and live CLI shell in lib.rs, main.rs, cli/{mod,sandbox,exec}.rs wiring acdd-gw sandbox probe and initial acdd-gw exec --oneshot from main() so Waves 1-3 compile with zero dead_code and zero #[expect(dead_code)]"
max_net_loc: 480
contract_revision: 4
depends_on:
  - guard-verdict-pdp-and-effect-floor
tags:
  - default
scope:
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/main.rs
  - crates/acdd-gw/src/cli/mod.rs
  - crates/acdd-gw/src/cli/sandbox.rs
  - crates/acdd-gw/src/cli/exec.rs
  - crates/acdd-gw/src/sandbox/mod.rs
  - crates/acdd-gw/src/sandbox/policy.rs
  - crates/acdd-gw/src/sandbox/probe.rs
  - crates/acdd-gw/src/sandbox/linux/mod.rs
  - crates/acdd-gw/src/sandbox/macos/mod.rs
  - crates/acdd-core/src/fs/walk.rs
  - crates/acdd-gw/tests/sandbox_policy.rs
invariants:
  - 'INV-SANDBOX-NO-HOST-FALLBACK: `enforcement: required` rejects missing kernel isolation with `GUARD_ISOLATION_UNAVAILABLE` and never degrades to an unconfined subprocess.'
  - 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: Policy construction isolates `<worktree>/.git` (primary directory or linked-worktree gitfile) and strips `.env*`, SSH keys, model API keys, `~/.acdd/`, and `.acdd/state.sqlite` from sandbox visibility.'
acceptance_criteria:
  - 'AC-2: Policy builder, capability probe, and live `acdd-gw sandbox probe` / initial `exec` CLI shell accurately detect Landlock ABI v1–v4, unprivileged userns availability, and Seatbelt availability, failing closed with `GUARD_ISOLATION_UNAVAILABLE` under `enforcement: required` and enforcing secret/`.git` exclusions with zero `dead_code` warnings.'
status: planned
subtasks:
  - subtask_ref: sandbox-policy-and-secret-exclusions
    title: "Define SandboxProvider SPI, enforcement: required | advisory policy schema, <worktree>/.git + ~/.acdd/.env*/SSH/API-key exclusion rules, and minimal fail-closed linux/macos SandboxProvider impls"
  - subtask_ref: kernel-capability-probe-and-cli-shell
    title: "Implement kernel capability probe (AppArmor userns, Landlock ABI v1-v4, Seatbelt) and wire live main.rs + cli/{mod,sandbox,exec}.rs vertical slice"
```

### task: landlock-namespace-sandbox-backend

```yaml
task_ref: landlock-namespace-sandbox-backend
target: "Implement Linux process sandbox backend in crates/acdd-gw/src/sandbox/linux/ using Landlock FS/TCP (ABI v1-v4), probed CLONE_NEWUSER|CLONE_NEWNET|CLONE_NEWNS namespaces isolating <worktree>/.git (directory or linked-worktree gitfile) and secrets, seccomp syscall filtering, and rlimits (with cross-OS pure builders gated #[cfg(any(target_os = \"linux\", test))])"
max_net_loc: 460
contract_revision: 4
depends_on:
  - sandbox-policy-model-probe-and-no-host-fallback
tags:
  - default
scope:
  - crates/acdd-gw/src/sandbox/linux/
invariants:
  - 'INV-SANDBOX-NO-HOST-FALLBACK: Linux backend enforces read-only root, confined worktree + local `target/` writes, hidden/read-only `<worktree>/.git` (directory or linked gitfile), `net: none`, seccomp, and rlimits, failing closed if probed isolation primitives cannot activate.'
acceptance_criteria:
  - 'AC-2: Linux backend blocks reads of `~/.acdd/`, `.acdd/state.sqlite`, `.env*`, and SSH keys, isolates `<worktree>/.git` (directory or linked gitfile), blocks outside writes and outbound sockets under `net: none`, and permits local `target/` Rust builds.'
status: planned
subtasks:
  - subtask_ref: linux-landlock-and-userns-confinement
    title: "Implement Landlock FS/TCP ruleset application and probed CLONE_NEWUSER|CLONE_NEWNET|CLONE_NEWNS isolation with secret and <worktree>/.git over-mounts in crates/acdd-gw/src/sandbox/linux/"
  - subtask_ref: linux-seccomp-and-rlimits
    title: "Apply architecture-checked seccomp-BPF syscall filter and process rlimits before execve on Linux"
```

### task: seatbelt-sandbox-backend

```yaml
task_ref: seatbelt-sandbox-backend
target: "Implement macOS Seatbelt process sandbox backend in crates/acdd-gw/src/sandbox/macos/ with read-only root, confined worktree + local target/ writes, <worktree>/.git (dir or linked gitfile) and secret hiding, and net: none (with pure SBPL profile generator gated #[cfg(any(target_os = \"macos\", test))])"
max_net_loc: 380
contract_revision: 4
depends_on:
  - sandbox-policy-model-probe-and-no-host-fallback
tags:
  - default
scope:
  - crates/acdd-gw/src/sandbox/macos/
invariants:
  - 'INV-SANDBOX-NO-HOST-FALLBACK: macOS Seatbelt backend confines filesystem and network access strictly to policy bounds, isolates `<worktree>/.git` (directory or linked gitfile), and never runs unconfined when `enforcement: required`.'
acceptance_criteria:
  - 'AC-2: macOS Seatbelt backend (`./scripts/test-macos-ssh.sh --target "--package acdd-gw"`) denies `~/.acdd/`, `.acdd/state.sqlite`, `.env*`, SSH keys, `<worktree>/.git` tampering, outside writes, and outbound network sockets while permitting local `target/` builds.'
status: planned
subtasks:
  - subtask_ref: macos-seatbelt-profile-generator
    title: "Generate deterministic escaped Seatbelt (SBPL) profiles confining reads/writes, hiding secrets and <worktree>/.git, and denying ambient network under net: none"
  - subtask_ref: macos-seatbelt-process-runner
    title: "Implement macOS /usr/bin/sandbox-exec invocation and error mapping in crates/acdd-gw/src/sandbox/macos/"
```

### task: guard-diff-cli-and-tree-snapshot

```yaml
task_ref: guard-diff-cli-and-tree-snapshot
target: "Implement host TreeOid snapshot and candidate/control-plane diff collector in crates/acdd-gw/src/exec/{mod,tree_snapshot}.rs (including .acdd/hooks.yaml and .git/hooks/** alongside is_candidate_included paths so no control-plane hazard is silently dropped) and wire acdd-gw guard diff live in crates/acdd-gw/src/{lib.rs,cli/mod.rs,cli/guard.rs} consuming every acdd_core::contracts::guard diff export"
max_net_loc: 360
contract_revision: 1
depends_on:
  - guard-hidden-unicode-and-control-plane-diff-scan
  - sandbox-policy-model-probe-and-no-host-fallback
tags:
  - default
scope:
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/cli/mod.rs
  - crates/acdd-gw/src/cli/guard.rs
  - crates/acdd-gw/src/exec/mod.rs
  - crates/acdd-gw/src/exec/tree_snapshot.rs
invariants:
  - 'INV-GUARD-DIFF-CONTROL-PLANE: `acdd-gw guard diff` captures host `TreeOid` without mutating `.git/index` or `.git/objects`, feeds both `is_candidate_included` paths and `.acdd/hooks.yaml`/`.git/hooks/**` into `acdd_core::contracts::guard::scan_guard_diff`, and fails closed on hazardous diffs.'
acceptance_criteria:
  - 'AC-1: `acdd-gw guard diff` computes deterministic `TreeOid` and detects hidden Unicode, `.acdd/workflows/` and `.acdd/hooks.yaml` edits, `.git/hooks/**` edits, hidden HTML comments, obfuscated blobs, and `ACDD_HOOKS=off` bypasses in live worktrees.'
status: planned
subtasks:
  - subtask_ref: host-tree-snapshot-and-control-plane-collector
    title: "Implement isolated-index TreeOid capture and candidate + control-plane (.acdd/hooks.yaml, .git/hooks/**) diff collection in crates/acdd-gw/src/exec/{mod,tree_snapshot}.rs"
  - subtask_ref: guard-diff-cli-command
    title: "Wire pub(crate) mod exec in lib.rs and acdd-gw guard diff subcommand in crates/acdd-gw/src/cli/{mod,guard}.rs"
```

### task: oneshot-exec-treeoid-output-caps-and-tree-kill

```yaml
task_ref: oneshot-exec-treeoid-output-caps-and-tree-kill
target: "Implement full oneshot sandbox execution in crates/acdd-gw/src/exec/{mod,oneshot,process_tree}.rs and crates/acdd-gw/src/cli/exec.rs with stdout/stderr byte caps, full process-group/tree kill on timeout/cancel, confined RAII ephemeral scratch cleanup (obeying ARCH-READ-DIR-WALK-SINGLE-OWNER and zero raw temp_dir/remove_dir_all), pre-exec GuardPolicy PDP + post-exec host-verified TreeOid & guard diff verification, end-to-end Linux + macOS SSH tests in crates/acdd-gw/tests/sandbox_oneshot.rs, final crates/acdd-gw/AGENTS.md, and docs/architecture/sandbox.md"
max_net_loc: 460
contract_revision: 5
depends_on:
  - guard-diff-cli-and-tree-snapshot
  - landlock-namespace-sandbox-backend
  - seatbelt-sandbox-backend
tags:
  - default
scope:
  - crates/acdd-gw/src/cli/exec.rs
  - crates/acdd-gw/src/exec/mod.rs
  - crates/acdd-gw/src/exec/oneshot.rs
  - crates/acdd-gw/src/exec/process_tree.rs
  - crates/acdd-gw/tests/sandbox_oneshot.rs
  - crates/acdd-gw/AGENTS.md
  - docs/architecture/sandbox.md
invariants:
  - 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: `acdd-gw exec --oneshot` caps stdout/stderr bytes, terminates the full process tree on timeout or cancellation, cleans up ephemeral sandbox state unconditionally (via `acdd-core::fs` confined helpers, zero raw `temp_dir`, zero stack-driven `read_dir` loop), evaluates `GuardVerdict` PDP and post-exec `TreeOid` diffs through `acdd_core::contracts::guard`, and satisfies `ARCH-CLAP-SINGLE-OWNER` (`crates/acdd-gw/src/cli/**`) and zero `unused_public_api`.'
acceptance_criteria:
  - 'AC-2: `crates/acdd-gw/tests/sandbox_oneshot.rs` (plus macOS SSH verification via `./scripts/test-macos-ssh.sh --target "--package acdd-gw"`) passes tests for `acdd-gw sandbox probe`, `acdd-gw guard diff`, `GUARD_ISOLATION_UNAVAILABLE`, `~/.acdd/` + `.acdd/state.sqlite` + `.env*` + SSH key + `<worktree>/.git` (dir and linked gitfile) hiding, outside-write denial, `net: none`, local `target/` build, output byte caps, full process-tree kill, unconditional cleanup, and `TreeOid` + control-plane diff verification; `crates/acdd-gw/AGENTS.md` and `docs/architecture/sandbox.md` document the kernel capability matrix and Seatbelt deprecation policy.'
status: planned
subtasks:
  - subtask_ref: oneshot-runner-caps-treekill-and-treeoid
    title: "Implement crates/acdd-gw/src/exec/{mod,oneshot,process_tree}.rs and cli/exec.rs with stdout/stderr byte caps, process-group tree kill, unconditional confined cleanup, and post-exec TreeOid / guard PDP & diff verification"
  - subtask_ref: sandbox-oneshot-e2e-tests-and-docs
    title: "Add cross-platform confinement tests in crates/acdd-gw/tests/sandbox_oneshot.rs (Linux + macOS SSH) and finalize crates/acdd-gw/AGENTS.md + docs/architecture/sandbox.md"
```
