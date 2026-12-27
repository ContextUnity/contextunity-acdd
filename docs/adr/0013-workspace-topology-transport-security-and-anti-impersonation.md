---
title: "ADR 0013: Workspace Topology, Transport Security, OS Keyring, and Confused-Deputy Protection"
doc_type: adr
status: accepted
---

# ADR 0013: Workspace Topology, Transport Security, OS Keyring, and Confused-Deputy Protection

## Status

Accepted for the `v0.10` five-binary architecture (`acdd`, `acdd-code`, `acdd-cas`, `acdd-gw`, `acdd-ui`). Complements [ADR 0002](0002-workspace-confinement-and-path-policy.md), [ADR 0018](0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), and [ADR 0021](0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md).

## Context

Scaling local-first workflows across multiple repositories, linked Git worktrees, and peer machines (such as an operator workstation delegating indexing or test execution to a build server) introduces four security boundaries under the same OS user ID:

1. Scattering peer keys, tokens, and workspace mappings across multiple files under `~/.acdd/` causes configuration drift and credential leakage.
2. Storing raw X25519 host private keys on disk or allowing same-UID `ptrace`/core-dump reads exposes peer authentication to any compromised local process.
3. Trusting `OS UID` alone on a shared `~/.acdd/gw.sock` socket permits a prompt-injected worker agent to impersonate another `(workspace, run_id, worker_id, role)` or approve privileged gates (Confused Deputy).
4. Passing arbitrary shell strings over peer connections turns any client compromise into remote code execution on build peers.

## Decision

### 1. Single Topology SSOT (`~/.acdd/workspaces.yaml`) vs. Execution Catalog (`~/.acdd/gw.yaml`)

- **`~/.acdd/workspaces.yaml`** is the sole host topology configuration: it declares the local host ID, Unix/L4 listen addresses, `key_source` (`os-keyring` or `systemd-cred`), Noise L4 peers (`public_key: "x25519:..."` plus static `allow: { workspaces, verbs, ops }` ACLs), and registered local workspace paths with their `code_provider` target (`local` or `peer:<id>`).
- **`~/.acdd/gw.yaml`** declares logical execution aliases only: `runners`, `commands` (fixed `argv` arrays, timeouts, and fallback policy), pooled external `tools`, and `memory.mounts`. Neither file stores secret tokens on disk; external API and HMAC secrets enter strictly via environment variables on `acdd-gw` and are stripped from child environments outside each runner's explicit `env_allowlist`.
- Keyless peer transport over an existing authenticated SSH channel runs via `ssh <host> acdd gw bridge` (`stdio`).
- Machine HTTP endpoints on `acdd-gw` (`GET /metrics`, `--incoming` webhook listeners, and optional Streamable HTTP MCP) bind `127.0.0.1` by default and enforce `Host`/`Origin` validation, constant-time scoped Bearer verification (`read`, `approve`, `worker:<role>`, `ingest`, `projects:<slug>`), body size caps, pre-handler rate limiting (`401/403/413/429`), `Mcp-Session-Id` <-> worker-role identity binding (`INV-WORKER-IDENTITY-BINDING`), and per-source `X-Hub-Signature-256` HMAC-SHA256 replay-window validation.
- Pure-Rust policy decision (`GuardVerdict`: `Allow | Ask | Deny`, `GuardEffect`, split `TaintClass`) and byte-level hidden-Unicode (`U+202A..U+202E`, `U+2066..U+2069`, zero-width, `U+E0000` tag characters) + control-plane/skill diff scanning (`guard.diff`) execute inside `crates/acdd-core/src/contracts/guard/` so security checks never disappear when optional `acdd-code` is absent.

### 2. Host Key in OS Keyring and Non-Dumpable Gateway Memory

- Host X25519 private keys reside exclusively in the OS credential store (Linux Secret Service, macOS Keychain, or `systemd-creds` on headless servers), never in plaintext key files under `~/.acdd/`.
- Only `acdd-gw` loads the private key into memory, immediately setting `prctl(PR_SET_DUMPABLE, 0)` on Linux (and `PT_DENY_ATTACH` on macOS) to block same-UID `ptrace` attachment and core-dump extraction.
- The L4 transport module (`crates/acdd-gw/src/net/`) frames messages as `[4B len][1B flags][4B req_id][payload]` (`<= 64 KiB` control envelope, `<= 16 MiB` CAS chunk), authenticates peers via `Noise_IK`, validates `EnvelopeHeader` ACLs before payload decompression, and never invokes `Command::spawn` (`INV-NET-NO-SPAWN`).

### 3. `socketpair` Worker Identity Binding and Unmanaged Peer Attestation

- When `acdd` or `acdd-gw` spawns an agent worker, the `acdd-gw` process sandbox (Linux Landlock + namespaces + seccomp + rlimits; macOS Seatbelt with explicit kernel capability probing and fail-closed `GUARD_ISOLATION_UNAVAILABLE` under `enforcement: required`, `INV-SANDBOX-NO-HOST-FALLBACK`) hides `~/.acdd/`, `.acdd/state.sqlite`, `.env*`, SSH/model credentials, and `.git/hooks` from the worker's filesystem view.
- Instead of connecting to shared `~/.acdd/gw.sock`, each spawned worker receives one end of an anonymous `socketpair(AF_UNIX)` file descriptor whose `(workspace, run_id, worker_id, role)` identity tuple is pinned immutably in gateway memory (`INV-GW-SOCKETPAIR-IDENTITY`). A worker cannot forge `from` headers or access sibling session descriptors.
- Unmanaged same-UID processes connecting to `~/.acdd/gw.sock` (`0600`) are attested via `SO_PEERPIDFD`/`SO_PEERCRED` (Linux) or `LOCAL_PEERCRED` (macOS) and default strictly to read-only query capabilities (`code.*`, `lint.*`, `status`). High-risk actions from unmanaged clients (`manual` gate approvals, remote runner dispatch, instruction-pinning drift overrides) require interactive human presence confirmation through `acdd-ui`'s native attestation dialog; unconfirmed requests fail closed.

### 4. Fixed-Slot Remote Execution Inside Networkless `lease-dir` Sandboxes

- Peer calls reference named static slots in the target host's local `gw.yaml` (`argv` arrays only, never `sh -c`).
- Remote build and test slots operating on a `DirtyOverlayFrame` execute inside an ephemeral `acdd-cas` `lease-dir` under the `acdd-gw` process sandbox (Linux Landlock/namespaces, macOS Seatbelt) with `net: none`, read-only root filesystem, and scrubbed server environment variables.
- Cross-host and webhook ingress payloads receive an immutable `TaintClass::UntrustedExternal` stamp before entering any workspace queue.

## Consequences

- Same-UID agent workers cannot steal host keys, spoof peer/worker identities, or self-approve manual/security gates.
- Compromising a client workstation cannot trigger arbitrary remote command execution or exfiltrate server secrets on a build peer.
- Operators manage zero raw token or private-key files on disk.
