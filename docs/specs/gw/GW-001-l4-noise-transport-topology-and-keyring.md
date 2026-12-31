---
id: GW-001-l4-noise-transport-topology-and-keyring
title: "Headless acdd-gw L4 Noise_IK transport, workspaces.yaml topology, OS Keyring hardening, and machine HTTP perimeter"
spec: contract
status: planned
track: gw
binary: acdd-gw
release: "v0.10"
supersedes:
  - AR-012-transport
  - AC-009-perimeter
depends_on:
  - CAS-001-chunked-stream-store-and-scrubbing
  - SEC-001-guard-pdp-taint-and-process-sandbox
  - STATE-001-impulse-bus-and-gate-optics
  - CORE-002-wave1-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/ports/mod.rs
  - crates/acdd-core/src/ports/wire/
  - crates/acdd-gw/AGENTS.md
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/main.rs
  - crates/acdd-gw/src/config/mod.rs
  - crates/acdd-gw/src/config/workspaces.rs
  - crates/acdd-gw/src/cli/
  - crates/acdd-gw/src/keyring/
  - crates/acdd-gw/src/net/
  - crates/acdd-gw/src/http/
  - crates/acdd-gw/src/daemon/mod.rs
  - crates/acdd-gw/tests/transport_matrix.rs
  - .acdd/lint/rules-gw.yaml
  - docs/reference/cli-acdd-gw.md
  - docs/runbooks/gateway-transport.md
invariants:
  - 'INV-NET-NO-SPAWN: `crates/acdd-gw/src/net/` owns binary L4 framing (`<= 64 KiB` control envelope, `<= 16 MiB` CAS chunk), `Noise_IK` handshakes with session rekeying and replay-window protection, pre-decompression `EnvelopeHeader` ACL checks, and in-memory `CAS_HAVE`/`CAS_WANT` GC leases with zero `Command::spawn` calls (enforced by `.acdd/lint/rules-gw.yaml`).'
  - 'INV-KEYRING-NON-DUMPABLE: `acdd-gw` loads host X25519 keys exclusively from OS Keyring (Linux Secret Service / macOS Keychain) or `systemd-creds` on headless hosts, immediately setting `prctl(PR_SET_DUMPABLE, 0)` on Linux and `PT_DENY_ATTACH` on macOS with zero plaintext private key files on disk.'
  - 'INV-HTTP-PERIMETER-FAIL-CLOSED: `acdd-gw` binds machine HTTP listeners to `127.0.0.1` by default and validates `Host`/`Origin` (DNS-rebinding/CSRF protection), constant-time scoped Bearer tokens (`read`, `approve`, `worker:<role>`, `ingest`, `projects:`), request body caps, and bounded rate limits (`401`/`403`/`413`/`429`) before any route handler executes.'
acceptance_criteria:
  - 'AC-1: GIVEN `~/.acdd/workspaces.yaml` validated via `acdd-gw workspace add|remove|list` (symlink-free canonical roots, unique slugs, `acdd.yaml`/`.acdd/` verification) and two L4 `Noise_IK` peers (or `ssh ... acdd gw bridge`), WHEN envelopes and `CAS_HAVE`/`CAS_WANT` chunks transfer, THEN handshake timeouts, connection limits, rekeying, key rotation/revocation, replay windows, and pre-decompression ACLs reject violations fail-closed while CAS GC leases stay pinned.'
  - 'AC-2: GIVEN host key initialization under Linux Secret Service / `systemd-creds` and macOS Keychain, WHEN `acdd-gw` loads its X25519 key, THEN `PR_SET_DUMPABLE=0` (Linux) / `PT_DENY_ATTACH` (macOS) activates prior to L4 listening and zero key material touches `~/.acdd/` files.'
  - 'AC-3: GIVEN the composable machine HTTP perimeter (`crates/acdd-gw/src/http/`) on `127.0.0.1`, WHEN requests arrive with spoofed `Host`/`Origin`, invalid/out-of-scope Bearer tokens, oversized bodies, or burst excess rate, THEN middleware rejects with `401`/`403`/`413`/`429` prior to route dispatch while exposing clean route extension hooks for downstream `GW-002` and `GW-003`.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# GW-001: Headless `acdd-gw` L4 `Noise_IK` transport, `workspaces.yaml` topology, OS Keyring hardening, and machine HTTP perimeter

`GW-001` delivers the transport, host topology, credential hardening, and machine HTTP perimeter of **Track `gw` in Wave 2** ([ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md), [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md)). Depending on `CAS-001` and `SEC-001` (both Wave 1), `GW-001` runs cleanly in Wave 2 in parallel with `CODE-002`, `STATE-002`, and `STATE-003`, landing L4 binary framing in `crates/acdd-core/src/ports/wire/` (`crates/acdd-core/src/` stays `15/15`) and establishing clean extension seams for `GW-002` (`http/routes/metrics.rs`) and `GW-003` (`http/routes/{incoming,mcp}.rs`).

## Quantified Baseline and Target

| Surface | Measured Baseline (`v0.9.5`) | `GW-001` Target |
|---|---|---|
| Multi-repo host topology | Single-CWD commands only; no peer registry | **1 SSOT `~/.acdd/workspaces.yaml`** with canonicalized symlink-free roots & `acdd-gw workspace` CLI |
| Host X25519 key storage & memory | None | **OS Keyring / `systemd-creds` only** (`0` key files on disk) + **`PR_SET_DUMPABLE=0` / `PT_DENY_ATTACH`** |
| L4 wire framing & bounds | None | **`[4B len][1B flags][4B req_id][payload]`** (`<= 64 KiB` control, `<= 16 MiB` CAS chunk), `Noise_IK` rekey + replay window |
| Machine HTTP security perimeter | None | **`127.0.0.1` default bind**, `Host`/`Origin`, constant-time Bearer, body caps, rate limit (`401`/`403`/`413`/`429` pre-handler) |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md) | `~/.acdd/workspaces.yaml` owns topology; `crates/acdd-gw/src/net/` enforces `Noise_IK`, `[4B len][1B flags][4B req_id][payload]` framing (`<= 64 KiB` / `<= 16 MiB`), pre-decompression ACLs, and zero `Command::spawn`. |
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | Async runtime (`tokio`) stays confined inside `acdd-gw` (`net/`, `http/`, `daemon.rs`); `acdd-core` remains zero-async (enforced via `.acdd/lint/rules-gw.yaml`). |
| [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md) | `acdd-gw` remains 100% headless machine transport and telemetry; human operator UI stays exclusively in `acdd-ui`. |

## Tasks in this milestone

### task: workspaces-yaml-topology-and-registry

```yaml
task_ref: workspaces-yaml-topology-and-registry
target: "Declare private module stubs (mod config; mod keyring; mod net; mod http;) in crates/acdd-gw/src/lib.rs so Wave 1 parallel tasks compile and test live during their own build gates, implement version: 1 #[serde(deny_unknown_fields)] ~/.acdd/workspaces.yaml topology loader (rejecting unknown schema versions fail-closed with SchemaVersionSkew), and add acdd-gw workspace add|remove|list CLI validating symlink-free canonical roots, unique project_id slugs, acdd.yaml/.acdd/ presence, and local vs peer:<id> code_provider bindings"
contract_revision: 2
depends_on: []
tags:
  - default
max_net_loc: 320
scope:
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/config/mod.rs
  - crates/acdd-gw/src/config/workspaces.rs
  - crates/acdd-gw/src/cli/mod.rs
  - crates/acdd-gw/src/cli/workspace.rs
  - crates/acdd-gw/src/keyring/mod.rs
  - crates/acdd-gw/src/net/mod.rs
  - crates/acdd-gw/src/http/mod.rs
invariants:
  - 'INV-PROJECT-REGISTRY-CONFINEMENT: Registered workspace roots canonicalize at admission, reject symlinks or non-workspace directories, and enforce unique validated `project_id` slugs.'
acceptance_criteria:
  - 'AC-1: `acdd-gw workspace add|remove|list` and `workspaces.yaml` loading reject duplicate slugs, symlinked roots, and directories lacking `acdd.yaml`/`.acdd/` while resolving valid multi-repo topologies.'
status: planned
subtasks:
  - subtask_ref: workspaces-yaml-schema-and-confinement
    title: "Parse and validate ~/.acdd/workspaces.yaml (host_id, listen addresses, peers, ACLs, and optional #[serde(default)] canonicalized workspace entries so acdd-gw can run standalone without local .acdd/)"
  - subtask_ref: workspace-registry-cli-commands
    title: "Implement acdd-gw workspace add|remove|list subcommands with slug validation and error diagnostics"
```

### task: host-key-keyring-and-process-hardening

```yaml
task_ref: host-key-keyring-and-process-hardening
target: "Implement X25519 host key provisioning and lookup via OS Keyring (Linux Secret Service, macOS Keychain) and headless systemd-creds (reading $CREDENTIALS_DIRECTORY/<name> via acdd_core::fs::open_confined — never spawning systemd-creds subprocesses under ARCH-SUBPROCESS-CONFINED), emit value-free structured secret-access audit records (caller, runner/channel, SecretRef, outcome; strictly zero plaintext values) to append-only runtime JSONL (tailed by GW-002 OTLP shipper) and gate-scoped immutable acdd-cas blobs (alongside sandbox_egress_audit in GateReceiptV1), and enforce PR_SET_DUMPABLE=0 (Linux) and PT_DENY_ATTACH (macOS) process hardening"
contract_revision: 3
depends_on:
  - workspaces-yaml-topology-and-registry
tags:
  - default
max_net_loc: 300
scope:
  - crates/acdd-gw/src/keyring/
invariants:
  - 'INV-KEYRING-NON-DUMPABLE: Host private keys never touch plaintext disk files and `PR_SET_DUMPABLE=0` / `PT_DENY_ATTACH` activates before any key material is held across L4 sessions.'
acceptance_criteria:
  - 'AC-2: Keyring provider tests verify Secret Service/Keychain adapters, `systemd-creds` headless path, key rotation/revocation records, value-free `SecretRef` access audit events (zero plaintext leakage), and platform anti-dump/anti-ptrace hardening flags.'
status: planned
subtasks:
  - subtask_ref: os-keyring-and-systemd-creds-loader
    title: "Implement OS Keyring (Secret Service / Keychain) and headless systemd-creds X25519 key store adapters"
  - subtask_ref: platform-non-dumpable-process-hardening
    title: "Enforce prctl(PR_SET_DUMPABLE, 0) on Linux and PT_DENY_ATTACH on macOS prior to loading host private keys"
```

### task: noise-ik-session-and-frame-transport

```yaml
task_ref: noise-ik-session-and-frame-transport
target: "Implement pure L4 binary wire framing ([4B len][1B flags][4B req_id], EnvelopeHeader with protocol_version handshake negotiation rejecting incompatible versions fail-closed, CALL/SEND/CAST/BLOB) in crates/acdd-core/src/ports/wire/ consumed live by crates/acdd-gw/src/net/framing.rs (<= 64 KiB control / <= 16 MiB CAS chunk), Noise_IK handshake with timeouts, connection caps, session rekeying, key rotation/revocation checks, and monotonic replay-window defense, and extend .acdd/lint/rules-gw.yaml"
contract_revision: 3
depends_on:
  - workspaces-yaml-topology-and-registry
tags:
  - default
max_net_loc: 460
scope:
  - crates/acdd-core/src/ports/mod.rs
  - crates/acdd-core/src/ports/wire/
  - crates/acdd-gw/src/net/mod.rs
  - crates/acdd-gw/src/net/noise.rs
  - crates/acdd-gw/src/net/framing.rs
  - crates/acdd-gw/src/net/session.rs
  - .acdd/lint/rules-gw.yaml
invariants:
  - 'INV-NET-NO-SPAWN: `crates/acdd-gw/src/net/` contains zero `Command::spawn` calls and bounds async runtime usage strictly within `acdd-gw` (`rules-gw.yaml`).'
acceptance_criteria:
  - 'AC-1: Oversized frames (`> 64 KiB` control / `> 16 MiB` CAS), expired handshake deadlines, connection-cap overflows, revoked peer keys, and replayed envelope counters all fail closed; valid sessions rekey cleanly.'
status: planned
subtasks:
  - subtask_ref: binary-l4-framer-and-size-caps
    title: "Implement length-prefixed binary L4 framer enforcing <= 64 KiB control and <= 16 MiB CAS chunk caps"
  - subtask_ref: noise-ik-rekey-replay-and-lint-rules
    title: "Implement Noise_IK handshake timeouts, connection cap, rekeying, key revocation, replay window, and .acdd/lint/rules-gw.yaml"
```

### task: machine-http-perimeter-and-rate-limits

```yaml
task_ref: machine-http-perimeter-and-rate-limits
target: "Implement composable machine HTTP perimeter in crates/acdd-gw/src/http/ defaulting to 127.0.0.1 with strict Host/Origin validation, constant-time scoped Bearer verification, body byte caps, bounded rate limiting mapping all error responses through centralized acdd_core::errors::ErrorCode::http_status() and ErrorEnvelope (401/403/413/429/...), and a pub(crate) route registry mounting a live /healthz route in http/routes/mod.rs (zero unused_public_api; GW-002 and GW-003 mount metrics/incoming/mcp onto the same Router builder)"
contract_revision: 2
depends_on:
  - workspaces-yaml-topology-and-registry
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-gw/src/http/mod.rs
  - crates/acdd-gw/src/http/routes/mod.rs
  - crates/acdd-gw/src/http/perimeter.rs
  - crates/acdd-gw/src/http/auth.rs
  - crates/acdd-gw/src/http/rate_limit.rs
invariants:
  - 'INV-HTTP-PERIMETER-FAIL-CLOSED: All incoming HTTP requests pass Host/Origin, body-size, rate-limit, and constant-time Bearer token checks before reaching any route handler (`http/routes/*`).'
acceptance_criteria:
  - 'AC-3: Forged `Host`/`Origin` returns `403`, missing/wrong Bearer scope or project returns `401`/`403`, oversized bodies return `413`, burst traffic triggers `429`, and downstream route registration mounts cleanly.'
status: planned
subtasks:
  - subtask_ref: host-origin-bearer-and-body-cap-middleware
    title: "Implement loopback default bind, Host/Origin DNS-rebinding/CSRF guard, constant-time Bearer scope checker, and body byte cap"
  - subtask_ref: bounded-rate-limiter-and-route-hooks
    title: "Implement bounded per-source rate limiter (429) and composable route registry for GW-002 and GW-003"
```

### task: envelope-acl-pre-decompression-router

```yaml
task_ref: envelope-acl-pre-decompression-router
target: "Implement pre-decompression EnvelopeHeader ACL verification (workspaces, verbs, ops) and multiplexed request/response router in crates/acdd-gw/src/net/{acl,router}.rs"
contract_revision: 1
depends_on:
  - noise-ik-session-and-frame-transport
tags:
  - default
max_net_loc: 320
scope:
  - crates/acdd-gw/src/net/mod.rs
  - crates/acdd-gw/src/net/acl.rs
  - crates/acdd-gw/src/net/router.rs
invariants:
  - 'INV-NET-NO-SPAWN: Unauthorized peer workspaces, verbs, or ops reject on `EnvelopeHeader` prior to Zstd decompression or body deserialization.'
acceptance_criteria:
  - 'AC-1: Disallowed verbs/workspaces fail closed before decompression (verified via malformed compressed payload test) while permitted requests multiplex by `req_id`.'
status: planned
subtasks:
  - subtask_ref: pre-decompression-header-acl
    title: "Enforce peer allow.{workspaces,verbs,ops} policy strictly on EnvelopeHeader before body decompression"
  - subtask_ref: multiplexed-req-id-router
    title: "Implement bidirectional req_id envelope multiplexer and timeout cancellation inside crates/acdd-gw/src/net/router.rs"
```

### task: cas-have-want-replication-with-gc-leases

```yaml
task_ref: cas-have-want-replication-with-gc-leases
target: "Implement CAS_HAVE / CAS_WANT chunk replication protocol in crates/acdd-gw/src/net/cas_sync.rs holding in-memory acdd-cas GC leases across in-flight peer transfers"
contract_revision: 1
depends_on:
  - envelope-acl-pre-decompression-router
tags:
  - default
max_net_loc: 340
scope:
  - crates/acdd-gw/src/net/mod.rs
  - crates/acdd-gw/src/net/cas_sync.rs
invariants:
  - 'INV-NET-NO-SPAWN: In-flight `CAS_WANT` transfers hold active in-memory CAS GC leases until all `<= 16 MiB` chunks verify plaintext BLAKE3 digests on the receiver.'
acceptance_criteria:
  - 'AC-1: Cross-peer `CAS_HAVE`/`CAS_WANT` transfers deduplicate existing hashes, verify BLAKE3 integrity, and survive concurrent `acdd-cas gc` sweeps without premature blob eviction.'
status: planned
subtasks:
  - subtask_ref: cas-have-want-chunk-protocol
    title: "Implement CAS_HAVE bloom/digest negotiation and bounded <= 16 MiB CAS_WANT chunk streaming"
  - subtask_ref: inflight-gc-lease-pinning
    title: "Bind active CAS_WANT transfers to in-memory acdd-cas GC leases released only upon verified completion or cancellation"
```

### task: gw-sock-daemon-ssh-bridge-and-docs

```yaml
task_ref: gw-sock-daemon-ssh-bridge-and-docs
target: "Wire acdd-gw daemon loop (0600 ~/.acdd/gw.sock + L4 TCP listener + HTTP perimeter, returning std::process::ExitCode from main.rs with typed GwError -> AcddError and zero std::process::exit() (switching to shared acdd_core::platform::sys::render_cli_error in Wave 3 GW-002 after STATE-002 lands)), add acdd-gw describe-manifest (publishing the Class 3 BinaryManifestBundle ExtensionManifest for gw + binary-gated gw: config_schema per ADR 0023), keyless ssh <host> acdd gw bridge stdio tunnel, CLI integration, transport integration tests, rewrite crates/acdd-gw/AGENTS.md under L4 Switchboard + ADR 0023, and gateway transport docs/runbooks"
contract_revision: 1
depends_on:
  - workspaces-yaml-topology-and-registry
  - host-key-keyring-and-process-hardening
  - machine-http-perimeter-and-rate-limits
  - envelope-acl-pre-decompression-router
  - cas-have-want-replication-with-gc-leases
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-gw/AGENTS.md
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/main.rs
  - crates/acdd-gw/src/daemon/mod.rs
  - crates/acdd-gw/src/net/mod.rs
  - crates/acdd-gw/src/net/bridge.rs
  - crates/acdd-gw/src/cli/mod.rs
  - crates/acdd-gw/tests/transport_matrix.rs
  - docs/reference/cli-acdd-gw.md
  - docs/runbooks/gateway-transport.md
invariants:
  - 'INV-NET-NO-SPAWN: `ssh ... acdd gw bridge` frames L4 envelopes strictly over stdio without invoking child processes inside `net/`.'
acceptance_criteria:
  - 'AC-1, AC-2, AC-3: End-to-end loopback `Noise_IK`, `stdio` bridge, `0600` `gw.sock` bootstrap, HTTP perimeter matrix, and `acdd docs check` pass.'
status: planned
subtasks:
  - subtask_ref: gw-daemon-and-ssh-stdio-bridge
    title: "Implement acdd-gw daemon listener lifecycle (gw.sock 0600 + L4 + HTTP) and keyless ssh stdio bridge"
  - subtask_ref: transport-matrix-tests-and-docs
    title: "Add crates/acdd-gw/tests/transport_matrix.rs and author docs/reference/cli-acdd-gw.md and docs/runbooks/gateway-transport.md"
```

## Negative boundaries

- No `Command::spawn` calls anywhere inside `crates/acdd-gw/src/net/`.
- No plaintext X25519 private keys or raw Bearer/HMAC secrets stored in `~/.acdd/workspaces.yaml` or `~/.acdd/` key files.
- No non-loopback HTTP bind by default, and no route handler execution prior to `Host`/`Origin`/Bearer/body-cap/rate-limit verification.
- No process execution broker, `tools:`, `services:`, `/metrics`, or webhooks inside `GW-001` (owned strictly by `GW-002` and `GW-003`).

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: Covers `workspaces.yaml` + `workspace` CLI, OS Keyring + `systemd-creds` + `PR_SET_DUMPABLE`/`PT_DENY_ATTACH`, `Noise_IK` framing/rekey/rotation/replay, pre-decompression ACLs, `CAS_HAVE`/`CAS_WANT`, HTTP perimeter (`401`/`403`/`413`/`429`), `ssh` bridge, and docs across 7 tasks in 3 waves (width 4).
- **Correctness**: Explicitly closes every P1/P2 gap from Fable §4.7 (`<= 64 KiB` / `<= 16 MiB` caps, handshake timeouts, rekey, key revocation, replay window, macOS `PT_DENY_ATTACH`, `systemd-creds` test coverage, async confinement rule in `.acdd/lint/rules-gw.yaml`).
- **Coherence**: Runs in Wave 2 cleanly ahead of `GW-002` and `GW-003`, providing disjoint `http/routes/*` seams and zero overlap with `CAS-001`, `CODE-002`, `STATE-002`, or `STATE-003`.
