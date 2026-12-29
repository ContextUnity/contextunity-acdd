---
id: AUD-005
title: "v0.10 Audit — Runtime Lifecycle, Signals, Locks, MCP Async, FFI & Cross-Platform"
spec: audits
status: active
audit_date: "2026-12-28"
baseline_ref: "b29139ce4"
target_release: "v0.10"
audit_scope: "runtime-platform-security"
---

# AUD-005: Runtime Lifecycle, Signals, Locks, MCP Async, FFI & Cross-Platform

## Findings

### finding: missing-signal-handling-and-graceful-drain

```yaml
finding_id: AUD-005-01
category: reliability
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-002-mcp-split-declarative-hooks-and-native-plugin
owner_task: thin-stdio-mcp-split-from-serve
affected_paths:
  - crates/acdd-core/src/platform/
  - src/mcp/server/session.rs
locations:
  - crates/acdd-core/src/platform/
  - src/mcp/server/session.rs:70
  - src/mcp/server/session.rs:159
summary: "Zero SIGINT/SIGTERM/SIGHUP handlers exist across the entire workspace; MCP reload calls std::process::exit(0) or mid-flight exec() without draining active requests, flushing SpanGuard, or tearing down child process groups."
remediation: "Introduce ShutdownToken in STATE-001 (crates/acdd-core/src/platform/styx.rs, live callers in runner/process.rs & git/exec.rs) and land ReloadEpoch/DrainGuard/SignalGuard + graceful drain/re-exec across CLI/MCP in STATE-002."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-PROCESS-EXIT-IN-CLI
  detail: "Bans direct std::process::exit() bypassing Drop guards; SIGINT/SIGTERM/SIGHUP drain and re-exec behavior are verified by signal integration tests."
```

### finding: unbounded-locks-and-lock-order-inversion

```yaml
finding_id: AUD-005-02
category: concurrency
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-002-mcp-split-declarative-hooks-and-native-plugin
owner_task: thin-stdio-mcp-split-from-serve
affected_paths:
  - crates/acdd-core/src/platform/lock.rs
  - src/telemetry.rs
  - src/cli/hooks/install.rs
  - crates/acdd-state/src/git_ops/ref_cleanup.rs
locations:
  - crates/acdd-core/src/platform/lock.rs:132
  - src/telemetry.rs:258
  - src/cli/hooks/install.rs:239
  - crates/acdd-state/src/git_ops/ref_cleanup.rs
summary: "LockRank/acquire_ranked and multi-repo lock sorting closed in STATE-001 (0 hits in crates/acdd-state); remaining 2 unbounded acquire_exclusive() sites are in src/cli/hooks/install.rs:239 and src/telemetry.rs:258 (STATE-002)."
remediation: "Introduce typed LockRank { Repo=1..Traces=6 } with bounded acquire_ranked(), drop traces.lock before enforce_trace_retention (STATE-002), and sort multi-repo locks by git_common_dir (STATE-001)."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-UNBOUNDED-LOCK
  detail: "Forbids unbounded acquire_exclusive() across state/index/host zones; lock-rank ordering and deadlock freedom are verified by concurrent lock tests."
```

### finding: env-remove-var-ub-and-tokio-blocking-io-in-mcp

```yaml
finding_id: AUD-005-03
category: concurrency
severity: critical
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-002-mcp-split-declarative-hooks-and-native-plugin
owner_task: thin-stdio-mcp-split-from-serve
affected_paths:
  - src/mcp/server/session.rs
  - src/mcp/tools/dispatch.rs
locations:
  - src/mcp/server/session.rs:14
  - src/mcp/server/session.rs:58
  - src/mcp/server/session.rs:90
  - src/mcp/tools/dispatch.rs:844-848
summary: "session.rs calls std::env::remove_var inside async fn (UB under multi-threaded runtimes / unsafe in Rust 2024) and runs Server::new executable hashing/proc scans on the Tokio thread; dispatch.rs runs synchronous Git worktree + YAML adapter I/O directly inside async call_tool on every MCP request."
remediation: "Retire std::env::remove_var via AcddEnv/Command::env_remove and offload Server::new and dispatch.rs lines 844-848 into spawn_blocking / prepare_tool_call_blocking."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-ENV-MUTATION-IN-PROD
    - ARCH-V010-NO-TOKIO-MAIN-IN-CLI
  detail: "Bans std::env::set_var/remove_var across all production code (2 live hits in session.rs) and keeps CLI main() synchronous; async blocking-I/O offload is verified by thin MCP tests."
```

### finding: unbounded-hook-stdin-read

```yaml
finding_id: AUD-005-04
category: security
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-002-mcp-split-declarative-hooks-and-native-plugin
owner_task: hooks-yaml-policy-and-git-shell-guards
affected_paths:
  - src/cli/hooks/mod.rs
locations:
  - src/cli/hooks/mod.rs:85
  - src/cli/hooks/mod.rs:245
summary: "acdd hook pre-tool and live-edit read all of stdin via unbounded io::read_to_string(io::stdin()), enabling OOM and violating the < 2 ms hook latency budget on huge PostToolUse payloads."
remediation: "Bound stdin reads with io::stdin().take(MAX_HOOK_STDIN_BYTES) before JSON deserialization."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-UNBOUNDED-STDIN-READ
  detail: "Catches unbounded io::read_to_string(io::stdin()) across all production zones (2 exact live hits in src/cli/hooks/mod.rs)."
```

### finding: scattered-unsafe-ffi-outside-core-platform

```yaml
finding_id: AUD-005-05
category: security
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-002-mcp-split-declarative-hooks-and-native-plugin
owner_task: thin-stdio-mcp-split-from-serve
affected_paths:
  - src/cli/reload.rs
  - crates/acdd-index/src/db/cache.rs
  - crates/acdd-index/src/languages/markup/proto.rs
  - crates/acdd-state/src/usecases/lifecycle/io.rs
  - crates/acdd-state/src/runner/process.rs
locations:
  - src/cli/reload.rs:9-266
  - crates/acdd-index/src/db/cache.rs:179
  - crates/acdd-index/src/languages/markup/proto.rs:9-15
  - crates/acdd-state/src/usecases/lifecycle/io.rs
  - crates/acdd-state/src/runner/process.rs:297-424
summary: "Raw libc/Darwin unsafe FFI blocks are scattered across src/cli/reload.rs (9 blocks), db/cache.rs (geteuid without // SAFETY:), proto.rs (without // SAFETY:), lifecycle/io.rs, and runner/process.rs instead of being confined to acdd-core::platform."
remediation: "Centralize current_euid(), process listing/signaling, and POSIX fd/wait helpers in crates/acdd-core/src/platform/sys.rs (STATE-001), migrate callers across STATE-001/STATE-002/CODE-002, add // SAFETY: comments, and tighten ARCH-UNSAFE-CONFINED in STATE-005."
lint_guard:
  kind: rule
  rules:
    - ARCH-UNSAFE-CONFINED
  detail: "Enforced by ARCH-UNSAFE-CONFINED in .acdd/lint/rules.yaml; STATE-005 removes reload.rs, runner/process.rs, io.rs, and store/cache.rs from its exclude_paths."
```

### finding: macos-rss-bug-ps-subprocess-and-codesign-latency

```yaml
finding_id: AUD-005-06
category: platform
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-002-mcp-split-declarative-hooks-and-native-plugin
owner_task: thin-stdio-mcp-split-from-serve
affected_paths:
  - crates/acdd-core/src/platform/sys.rs
  - install.sh
locations:
  - crates/acdd-core/src/platform/sys.rs:302
  - install.sh
summary: "exceeds_memory_budget() reads broken RSS on macOS, macos_ps_command spawns PATH-hijackable unqualified 'ps', and unsigned local binaries trigger 30-60 ms macOS syspolicyd cold-start stalls breaking <= 25 ms --live-edit."
remediation: "Use native Darwin task_info/rusage and sysctl/proc_pidinfo in platform/sys.rs (STATE-001), verify APFS clonefile CoW (CODE-002), and ad-hoc codesign all 5 binaries in install.sh (CODE-001)."
lint_guard:
  kind: not_lintable
  detail: "macOS Darwin syscall semantics (task_info/sysctl/APFS clonefile) and Gatekeeper codesigning latency are OS-level runtime properties; verified by ./scripts/test-macos-ssh.sh and CODE-001 cold-CLI benchmarks."
```

### finding: missing-single-sibling-binary-and-config-epoch-owners

```yaml
finding_id: AUD-005-07
category: architecture
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-002-mcp-split-declarative-hooks-and-native-plugin
owner_task: extension-manifest-cache-and-builtin-domains
affected_paths:
  - crates/acdd-core/src/platform/
  - crates/acdd-core/src/config/
  - src/telemetry.rs
  - src/mcp/server/types.rs
locations:
  - crates/acdd-core/src/platform/
  - crates/acdd-core/src/config/
  - src/telemetry.rs:572
  - src/mcp/server/types.rs:38
  - src/mcp/server/types.rs:183
summary: "No single owner existed for sibling binary discovery/spawn, composite config cache invalidation, or telemetry retain_traces (global OnceLock<Mutex<HashMap>> cached_retain_traces)."
remediation: "Add SiblingBinary/BoundedSubprocess in acdd-core::platform::sys (already in ARCH-SUBPROCESS-CONFINED exclude_paths, STATE-002), composite ConfigEpoch + SchemaVersionRegistry (CODE-001), and constructor-injected TelemetryConfig (STATE-002)."
lint_guard:
  kind: rule
  rules:
    - ARCH-SUBPROCESS-CONFINED
    - ARCH-V010-DELEGATE-VIA-SIBLING-BINARY
    - ARCH-V010-NO-SCATTERED-STD-ENV-VAR
    - ARCH-V010-NO-NESTED-LOAD-ADAPTER
  detail: "Subprocess spawning, SiblingBinary CLI delegation, env reads, and nested adapter reloads are guarded by 4 active lint rules; ConfigEpoch invalidation is verified by MCP/CAS integration tests."
```

### finding: windows-parity-and-global-spool-read-lock

```yaml
finding_id: AUD-005-08
category: platform
severity: low
status: planned
discovered_at: "2026-12-28"
owner_spec: CORE-010-windows-and-case-insensitive-fs-parity
owner_task: windows-jobobject-fs-confinement-and-case-parity
affected_paths:
  - crates/acdd-state/src/runner/process.rs
  - crates/acdd-core/src/fs/
  - crates/acdd-index/src/db/writer/payload_store.rs
locations:
  - crates/acdd-state/src/runner/process.rs
  - crates/acdd-core/src/fs/atomic.rs
  - crates/acdd-core/src/fs/confined_io.rs
  - crates/acdd-index/src/db/writer/payload_store.rs:309-316
summary: "Windows lacks JobObject teardown, MoveFileExW/reparse-point confinement, APFS/NTFS case-collision guardrails, and serializes all spool reads behind a global SPOOL_READ_LOCK mutex."
remediation: "Track full Windows native parity, FileExt::seek_read replacement for SPOOL_READ_LOCK, and case-collision detection in v0.11+ backlog spec CORE-010."
lint_guard:
  kind: not_lintable
  detail: "Cross-platform Windows Win32 API parity and APFS/NTFS case-insensitive filesystem behavior require OS-specific CI verification under windows-latest (CORE-010)."
```
