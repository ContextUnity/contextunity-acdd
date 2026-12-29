# Process Sandbox Architecture (`acdd-gw`)

`acdd-gw` provides a fail-closed, zero-daemon process sandbox for `acdd-gw exec --oneshot` and a capability probe at `acdd-gw sandbox probe`. The pure-Rust policy decision point (PDP) and hidden-Unicode/control-plane diff scanner live in `acdd_core::contracts::guard`.

## Kernel Capability Matrix

| Platform | Mechanism | Filesystem Isolation | Network Isolation | Secret / `.git` Hiding | Fallback under `enforcement: required` |
|---|---|---|---|---|---|
| Linux 6.7+ | Landlock ABI v4 + `CLONE_NEWUSER\|CLONE_NEWNET\|CLONE_NEWNS\|CLONE_NEWPID` + seccomp-BPF (all `socket()` + x32 deny) + rlimits | Read-only toolchain prefixes, read-write worktree & scratch | Unprivileged `CLONE_NEWNET` + Landlock TCP deny + seccomp (all `socket()` families denied incl. `AF_UNIX`/`AF_VSOCK`; `socketpair()` restricted to `AF_UNIX` + `SOCK_STREAM\|SOCK_SEQPACKET`, denying `SOCK_DGRAM`) | Bounded (`<= 256`) mount-namespace over-mounts for `~/.acdd`, `.acdd/state.sqlite*`, `.env*`, `~/.ssh`, `.git` (dir or linked gitfile) | Fails closed with `GUARD_ISOLATION_UNAVAILABLE` |
| Linux 5.13–6.6 | Landlock ABI v1–v3 + `CLONE_NEWUSER\|CLONE_NEWNET\|CLONE_NEWNS\|CLONE_NEWPID` + seccomp-BPF (all `socket()` + x32 deny) + rlimits | Read-only toolchain prefixes, read-write worktree & scratch | `CLONE_NEWNET` + seccomp (all `socket()` families denied incl. `AF_UNIX`/`AF_VSOCK`; `socketpair()` restricted to `AF_UNIX` + `SOCK_STREAM\|SOCK_SEQPACKET`, denying `SOCK_DGRAM`) | Same bounded mount-namespace over-mounts | Fails closed if userns or seccomp is absent |
| Ubuntu 24.04 (AppArmor) | `apparmor_restrict_unprivileged_userns=1` blocks unprivileged userns | Landlock alone cannot hide over-mounted paths | Unavailable without userns | Incomplete | Fails closed with `GUARD_ISOLATION_UNAVAILABLE` and remediation hint |
| macOS | Apple Seatbelt (`/usr/bin/sandbox-exec -f <profile.sb>`) | SBPL allow-list for worktree, scratch, toolchain; deny-default outside writes | `(deny network*)` | Explicit SBPL `(deny file-read* file-write* ...)` rules | Fails closed if `/usr/bin/sandbox-exec` is unusable |
| Other OS | Unsupported | None | None | None | Fails closed with `GUARD_ISOLATION_UNAVAILABLE` |

## Two-Exit & Confinement Contract

- **Pre-exec PDP**: `evaluate_exec_guard` evaluates `GuardEffect::ProcessExec` against `GuardPolicy::default()` with monotonic `TaintClass` and floor-over-allow precedence.
- **Scrubbed environment & ephemeral scratch**: `scrub_env` is a true allowlist: only safe POSIX/locale/terminal/toolchain variables (plus any explicit `env_allowlist` entries) survive, dropping arbitrary host vars such as database URLs, `XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`, and token variables. `HOME` and `TMPDIR` point to a confined `EphemeralScratchDir` under `<worktree>/.acdd/tmp/gw-scratch-*` with depth-bounded, symlink-safe RAII cleanup.
- **Bounded output & tree kill**: `exec::oneshot` caps retained stdout/stderr bytes while draining pipes within the execution deadline. The `--sandbox-child` wrapper ignores `SIGTERM` while child `pre_exec` restores `SIG_DFL` so graceful `SIGTERM` reaches normal commands and `trap '' TERM` commands escalate to `SIGKILL`. On Linux, `CLONE_NEWPID` runs in the wrapper before spawning PID 1 with `PR_SET_PDEATHSIG(SIGKILL)`, so normal exit, timeout, or wrapper `SIGKILL` triggers kernel `zap_pid_ns_processes` against respawning `setsid` fork-loops. On macOS (no PID namespace or subreaper, so `setsid` orphans are outside `killpg`) and degraded Linux/timeout/cancel paths, `exec::process_tree` discovers descendants via `/bin/ps`, escalates `SIGTERM -> SIGSTOP -> SIGKILL`, reaps zombies, and fails closed if any target remains alive or `/bin/ps` fails. The wrapper reports `OK:<code>` or `ERR:<msg>` over an `FD_CLOEXEC`-sealed `--error-fd` pipe; EOF or abnormal wrapper death fails closed with `GUARD_ISOLATION_UNAVAILABLE`.
- **Host-verified `TreeOid`**: After child exit, `exec::tree_snapshot::capture_working_tree_and_diff` computes an isolated-index `TreeOid` (never mutating `.git/index` or `.git/objects`) and runs `scan_guard_diff` over candidate paths plus `.acdd/hooks.yaml` and `.git/hooks/**`.

## Apple Seatbelt Deprecation Policy

Apple marks `/usr/bin/sandbox-exec` and SBPL profiles as deprecated. `acdd-gw` keeps Seatbelt strictly confined to `crates/acdd-gw/src/sandbox/macos/` behind the `SandboxProvider` SPI:

1. No host fallback: if a future macOS release removes or disables `/usr/bin/sandbox-exec`, `acdd-gw` fails closed with `GUARD_ISOLATION_UNAVAILABLE` under `enforcement: required` and refuses unconfined execution under `enforcement: advisory`.
2. Migration trigger: when Apple provides a non-deprecated CLI/API equivalent for arbitrary child-process sandboxing, implement it as a sibling `SandboxProvider` backend without changing `exec::oneshot` or `acdd_core::contracts::guard`.
