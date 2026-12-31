# `acdd-gw` — Crate Router

Read [root instructions](../../AGENTS.md), [ADR 0001](../../docs/adr/0001-crate-dag-and-layer-boundaries.md), [ADR 0013](../../docs/adr/0013-workspace-topology-transport-security-and-anti-impersonation.md), and [ADR 0018](../../docs/adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) before editing this crate.

## Local Rules & Ownership

- Keep `acdd-gw` strictly free of `rusqlite` and SQL dependencies.
- Depend on `acdd-core`, `acdd-cas`, and frozen gateway dependencies; never pull `acdd-state`, `acdd-index`, or `tree-sitter`.
- Confine `unsafe` to `src/{sandbox,keyring,exec,service}/**` and `src/net/peercred.rs`.
- Confine subprocess spawning to `src/{sandbox,exec,tool,service,daemon}/**`.
- Confine `rmcp` protocol types to `src/ingress/http_mcp.rs` and `clap` parsing to `src/cli/**`.

## Submodule Ownership Map (`SEC-001` & `GW-000`)

- `src/lib.rs` & `src/main.rs`: narrow `pub mod cli`, `pub mod config`, `pub mod exec`, `pub mod secrets`, and `pub(crate) mod sandbox` exports; `main()` dispatches live CLI returning `std::process::ExitCode` (zero `std::process::exit()` in `src/cli/`; cancellation exit `128 + sig` lives in `src/exec/oneshot.rs`).
- `src/cli/`: sole `clap` surface (`mod.rs`, `sandbox.rs`, `exec.rs`, `guard.rs`, `secret.rs`; Wave 1–2 add `serve.rs` and `mcp.rs`).
- `src/config/`: strict typed `gw.yaml` schema (`GwConfig`, `ChannelConfig`, `RunnerConfig`, `ScheduleConfig`, `McpUpstreamConfig`, `ToolPackConfig`, `RouteConfig`) with `deny_unknown_fields` and fail-closed cross-reference + schedule-bound validation (`mod.rs`).
- `src/secrets/`: closed `SecretRef` URI parser (`keyring://`, `systemd-cred://`, prefix-confined `gopass://`, `0600` non-symlink `file://`) and in-memory `Zeroizing<String>` `SecretBroker` (`mod.rs`) with bounded reads and zero host-env mutation.
- `src/sandbox/`: `SandboxProvider` SPI, `SandboxPolicy` (`enforcement: required | advisory`, `<worktree>/.git` dir/gitfile and secret exclusions), and kernel capability probe (`mod.rs`, `policy.rs`, `probe.rs`).
  - `src/sandbox/linux/`: Linux Landlock ABI v1–v4, probed `CLONE_NEWUSER|CLONE_NEWNET|CLONE_NEWNS|CLONE_NEWPID` over-mounts, seccomp-BPF, and rlimits (`#[cfg(any(target_os = "linux", test))]` for cross-OS pure plans).
  - `src/sandbox/macos/`: Seatbelt SBPL profile generator and `/usr/bin/sandbox-exec` backend (`#[cfg(any(target_os = "macos", test))]` for cross-OS pure profile builder).
- `src/exec/`: single confined secret-env subprocess launcher (`spawn.rs`: `spawn_with_secrets` with `StdioMode::Inherited | Piped`, `env_clear` + allowlist, `setpgid`), host isolated-index `TreeOid` snapshot + control-plane diff collector (`tree_snapshot.rs`), oneshot runner with guard PDP, output byte caps, and confined RAII scratch cleanup (`oneshot.rs`), and full process-tree kill across `setpgid` boundaries (`process_tree.rs`).
- Planned `GW-000` Wave 1–3 owners: `src/channels/` (`mod.rs`, `router.rs`, `scheduler.rs` for `acdd-gw serve` NDJSON supervisor, route dispatch, and `schedules:` heartbeats) and `src/mcp_proxy/` (bounded JSON-RPC 2.0 stdio MCP `tool_packs` proxy without `rmcp`).
- `tests/sandbox_oneshot.rs` & `tests/config_and_secrets.rs`: cross-platform confinement, config schema, `SecretRef`, and child-only env injection tests.
- `docs/architecture/sandbox.md`: kernel capability matrix and Apple Seatbelt deprecation policy.

## Verification

```bash
cargo clippy -p acdd-gw --all-targets -- -D warnings
cargo test -p acdd-gw
cargo test --test commitment_integrity
```
