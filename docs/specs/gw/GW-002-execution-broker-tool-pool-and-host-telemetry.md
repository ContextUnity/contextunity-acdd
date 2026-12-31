---
id: GW-002-execution-broker-tool-pool-and-host-telemetry
title: "Headless acdd-gw execution broker (socketpair identity, peercred attestation, pooled tools, services supervisor) and dual-plane host telemetry"
spec: contract
status: planned
track: gw
binary: acdd-gw
release: "v0.10"
supersedes:
  - AR-012-broker
  - AC-007-telemetry
  - AC-009-services-up
depends_on:
  - GW-001-l4-noise-transport-topology-and-keyring
  - SEC-001-guard-pdp-taint-and-process-sandbox
  - STATE-002-mcp-split-declarative-hooks-and-native-plugin
  - STATE-003-reactive-zero-daemon-core-and-child-runs
  - CORE-003-wave2-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-gw/AGENTS.md
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/cli/
  - crates/acdd-gw/src/config/mod.rs
  - crates/acdd-gw/src/config/gw_yaml.rs
  - crates/acdd-gw/src/exec/mod.rs
  - crates/acdd-gw/src/exec/identity.rs
  - crates/acdd-gw/src/exec/process_tree.rs
  - crates/acdd-gw/src/exec/runner.rs
  - crates/acdd-gw/src/net/mod.rs
  - crates/acdd-gw/src/net/peercred.rs
  - crates/acdd-gw/src/net/router.rs
  - crates/acdd-gw/src/tool/
  - crates/acdd-gw/src/service/
  - crates/acdd-gw/src/telemetry/
  - crates/acdd-gw/src/http/mod.rs
  - crates/acdd-gw/src/http/routes/mod.rs
  - crates/acdd-gw/src/http/routes/metrics.rs
  - crates/acdd-gw/src/daemon/mod.rs
  - crates/acdd-gw/src/daemon/up.rs
  - crates/acdd-gw/tests/broker_matrix.rs
  - docs/reference/cli-acdd-gw.md
  - docs/runbooks/gateway-broker-and-metrics.md
invariants:
  - 'INV-GW-SOCKETPAIR-IDENTITY: Each spawned worker receives an anonymous `socketpair(AF_UNIX)` fd pinned immutably in gateway memory to `(workspace, run_id, worker_id, role)`; unmanaged `gw.sock` peers are attested via `SO_PEERPIDFD`/`SO_PEERCRED` (Linux) or `LOCAL_PEERCRED` (macOS) with zero TOCTOU PID-reuse blind trust and default strictly to read-only queries unless interactively confirmed via `acdd-ui`.'
  - 'INV-GW-SANDBOXED-FIXED-ARGV: `gw.yaml` `runners:` and remote `commands:` execute fixed `argv` arrays (never `sh -c`) inside `net: none` `acdd-cas` `lease-dir` sandboxes with environment variables stripped outside `env_allowlist`; companion `services:` stay strictly separate from `agents:`, pass `ready_check`, and shut down via `SIGTERM -> timeout -> SIGKILL` when the enclosing gate/group closes.'
  - 'INV-METRICS-SINGLE-HOST-NO-DOUBLE-COUNT: `crates/acdd-gw` links zero `rusqlite` or SQL dependencies (enforced by `.acdd/lint/rules-gw.yaml`); `GET /metrics` reads `.acdd/state-metrics.json` and `.acdd/codemap-metrics.json` via confined `O_NOFOLLOW` regular-file reads (never creating missing files, folding linked worktrees under their primary workspace ID), enforces the bounded 15-metric catalog and 10-label allowlist (zero `run_id`, `task_ref`, hash, or path labels), reports host `acdd_gw_*`/`acdd_cas_*` counters once without re-exporting remote peers, and OTLP ships `traces.jsonl` via persisted byte-offset cursors with content-off redaction.'
acceptance_criteria:
  - 'AC-1: GIVEN a spawned worker on an anonymous `socketpair` and an unmanaged local process connecting to `gw.sock`, WHEN the worker attempts header spoofing (`from` / `worker_id` / `workspace`) or the unmanaged process requests a privileged action without `acdd-ui` confirmation, THEN both fail closed while valid worker calls, `pool_size: 1` tool multiplexing, and `gw.yaml` fixed-`argv` `lease-dir` commands succeed.'
  - 'AC-2: GIVEN workflow-declared companion `services:` (`ready_check`, `env_allowlist`, scoped `gw.sock`/HTTP token) and `acdd up` supervisor across registered workspaces, WHEN a gate/group runs and closes, THEN `services:` pass readiness checks before gate start, terminate via `SIGTERM -> timeout -> SIGKILL` on close, and `acdd up` drives due timers via interruptible `sleep_until(next_timer)` without busy-polling or direct SQLite opens.'
  - 'AC-3: GIVEN multiple local workspaces, linked worktrees, `.acdd/{state,codemap}-metrics.json`, and `.acdd/run/<run_id>/traces.jsonl`, WHEN `GET /metrics` is scraped and the OTLP shipper pushes batches, THEN `cargo tree -p acdd-gw` contains zero `rusqlite` edges, missing metrics JSON files are never created, Prometheus Text 0.0.4 exposes bounded cardinality without worktree/host double counting, and OTLP resumes from persisted byte offsets with zero duplicates, bounded offline backoff, `null` for missing usage/cost, and redacted content/exceptions.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# GW-002: Headless `acdd-gw` execution broker (`socketpair` identity, `peercred` attestation, pooled tools, `services` supervisor) and dual-plane host telemetry

`GW-002` delivers the execution broker, companion service supervisor, `acdd up` loop, and dual-plane host telemetry of **Track `gw` in Wave 3** ([ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md), [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md), absorbing `AC-007` telemetry and `AC-009` `services:`/`acdd up`). Its internal tasks target disjoint files so the telemetry plane and broker primitives execute concurrently with zero overlap against `CODE-003`, `STATE-004`, and `UI-001` (and ahead of Wave 4 `GW-003`).

## Quantified Baseline and Target

| Surface | Measured Baseline (`v0.9.5`) | `GW-002` Target |
|---|---|---|
| Worker & `gw.sock` identity | Ambient same-UID trust | **Immutable `socketpair` `(workspace, run_id, worker_id, role)`** + **`SO_PEERPIDFD`/`LOCAL_PEERCRED`** read-only gate |
| Remote execution & tool multiplexing | Unbounded ad-hoc process spawns | **Fixed `argv` `gw.yaml` slots** in `net: none` `lease-dir` + **`pool_size: 1` tool multiplexer** + **`services:` `SIGTERM->SIGKILL`** |
| Multi-workspace `/metrics` & OTLP | Per-process scrapes / unpersisted traces | **1 host `GET /metrics`** (zero `rusqlite`; 15 metrics, 10-label allowlist, confined `O_NOFOLLOW` reads of `.acdd/{state,codemap}-metrics.json`) + **persisted byte-offset OTLP** |
| Daemon timer loop (`acdd up`) | None (`acdd tick` manual only) | **Interruptible `sleep_until(next_timer)`** across registered workspaces (`0` busy-polling) + **`schedules:` Manual Handoff / Resume** on auth-expiry |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md) | `socketpair(AF_UNIX)` binds spawned workers; `SO_PEERCRED`/`LOCAL_PEERCRED` gates unmanaged `gw.sock` clients; `gw.yaml` exposes fixed `argv` slots inside `net: none` `lease-dir` sandboxes. |
| [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md) | `GET /metrics` links zero `rusqlite` and exposes bounded per-workspace (confined `O_NOFOLLOW` JSON reads of `.acdd/{state,codemap}-metrics.json`) + once-per-host infrastructure counters without re-exporting peer hosts. |

## Tasks in this milestone

### task: socketpair-worker-identity-pinning

```yaml
task_ref: socketpair-worker-identity-pinning
target: "Declare private module stubs (mod tool; mod service; mod telemetry;) in crates/acdd-gw/src/lib.rs so Wave 1 parallel tasks compile and test live during their own build gates (keeping internal items pub(crate) until acdd-up-supervisor-and-timer-driver wires cli/ and daemon/up.rs so unused_public_api = 0), and implement anonymous socketpair(AF_UNIX) channel allocation and immutable (workspace, run_id, worker_id, role) identity pinning in crates/acdd-gw/src/exec/identity.rs rejecting any header spoofing"
contract_revision: 2
depends_on: []
tags:
  - default
max_net_loc: 280
scope:
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/exec/mod.rs
  - crates/acdd-gw/src/exec/identity.rs
  - crates/acdd-gw/src/tool/mod.rs
  - crates/acdd-gw/src/service/mod.rs
  - crates/acdd-gw/src/telemetry/mod.rs
invariants:
  - 'INV-GW-SOCKETPAIR-IDENTITY: Gateway overwrites/rejects mismatched worker identity headers against the pinned `socketpair` descriptor tuple before dispatch.'
acceptance_criteria:
  - 'AC-1: Spoofed `worker_id`, `run_id`, `workspace`, or `role` frames arriving on a pinned `socketpair` fail closed with anti-impersonation errors.'
status: planned
subtasks:
  - subtask_ref: socketpair-channel-allocator
    title: "Allocate cloexec AF_UNIX socketpair descriptors bound to immutable WorkerIdentity records"
  - subtask_ref: anti-spoof-envelope-enforcer
    title: "Reject mismatched worker/workspace/role envelope claims before gateway dispatch"
```

### task: peercred-unmanaged-attestation-readonly-gate

```yaml
task_ref: peercred-unmanaged-attestation-readonly-gate
target: "Implement OS peer attestation in crates/acdd-gw/src/net/peercred.rs using SO_PEERPIDFD/SO_PEERCRED (Linux) and LOCAL_PEERCRED (macOS, zero /proc dependency) defaulting unmanaged gw.sock clients to read-only unless confirmed via a unified ApprovalRequest/ApprovalDecision envelope (reused across acdd-ui attestation prompts, mutating tool_packs calls, and interactive acdd-gw channel inline buttons)"
contract_revision: 2
depends_on: []
tags:
  - default
max_net_loc: 280
scope:
  - crates/acdd-gw/src/net/mod.rs
  - crates/acdd-gw/src/net/peercred.rs
invariants:
  - 'INV-GW-SOCKETPAIR-IDENTITY: Unmanaged `gw.sock` clients default strictly to read-only queries (`code.*`, `lint.*`, `status`) and fail closed on privileged actions without `acdd-ui` confirmation.'
acceptance_criteria:
  - 'AC-1: Linux `SO_PEERPIDFD`/`SO_PEERCRED` and macOS `LOCAL_PEERCRED` attestation reject mismatched UIDs and unconfirmed privilege escalations cleanly.'
status: planned
subtasks:
  - subtask_ref: platform-peercred-and-pidfd-probe
    title: "Extract OS UID/PID/pidfd credentials via SO_PEERPIDFD/SO_PEERCRED (Linux) and LOCAL_PEERCRED (macOS)"
  - subtask_ref: unmanaged-readonly-capability-gate
    title: "Enforce read-only default capability set and unified fail-closed ApprovalRequest/ApprovalDecision challenge for unmanaged gw.sock clients and mutating tool/channel actions"
```

### task: pooled-mcp-cli-tool-broker

```yaml
task_ref: pooled-mcp-cli-tool-broker
target: "Implement pooled external MCP and CLI tool broker in crates/acdd-gw/src/tool/ (pub(crate) until acdd-up wiring) behind a clean ToolUpstream port (catalog, invoke, health; canonical ToolUri peer/upstream/name) enforcing pool_size caps, env_allowlist scrubbing, optional net_egress_only sandbox profile (no $HOME/~/.acdd/~/.ssh), health probes, and timeout teardown"
contract_revision: 2
depends_on:
  - socketpair-worker-identity-pinning
tags:
  - default
max_net_loc: 340
scope:
  - crates/acdd-gw/src/tool/
invariants:
  - 'INV-GW-SANDBOXED-FIXED-ARGV: Tool pools enforce `pool_size` queueing without concurrent corruption, strip non-allowlisted secrets, and bound request execution times.'
acceptance_criteria:
  - 'AC-1: Concurrent callers targeting a `pool_size: 1` tool serialize cleanly without dropping calls, and unhealthy or timed-out pool workers restart cleanly.'
status: planned
subtasks:
  - subtask_ref: tool-pool-queue-and-lifecycle
    title: "Implement bounded semaphore pool (pool_size >= 1), worker spawn with env_allowlist, and idle/error recycling"
  - subtask_ref: mcp-and-cli-tool-request-multiplexer
    title: "Route workspace-authorized tool calls over stdio MCP and fixed-argv CLI adapters with bounded timeouts"
```

### task: services-supervisor-ready-check-and-teardown

```yaml
task_ref: services-supervisor-ready-check-and-teardown
target: "Implement workflow companion services: supervisor in crates/acdd-gw/src/service/ (pub(crate) until acdd-up wiring; strictly separated from agents:, ready_check probes, env_allowlist scrubbing, scoped gw.sock/HTTP tokens, and SIGTERM -> timeout -> SIGKILL teardown) sharing one cross-platform ProcessTreeGuard port in crates/acdd-gw/src/exec/process_tree.rs (Unix pgid today; Windows JobObject KILL_ON_JOB_CLOSE ready)"
contract_revision: 2
depends_on:
  - socketpair-worker-identity-pinning
tags:
  - default
max_net_loc: 360
scope:
  - crates/acdd-gw/src/service/
  - crates/acdd-gw/src/exec/process_tree.rs
invariants:
  - 'INV-GW-SANDBOXED-FIXED-ARGV: Companion `services:` start only after `ready_check` succeeds, receive scrubbed environments + scoped API tokens, and terminate via a single cross-platform `ProcessTreeGuard` (`SIGTERM -> timeout -> SIGKILL` on Unix `pgid`; ready for Windows `JobObject`) on container close.'
acceptance_criteria:
  - 'AC-2: Services failing `ready_check` abort gate launch cleanly, and container closure terminates the entire process tree via the shared `ProcessTreeGuard` (`SIGTERM` followed by `SIGKILL` after grace timeout) with zero orphan processes.'
status: planned
subtasks:
  - subtask_ref: service-spec-launch-and-ready-check
    title: "Launch companion services: with env_allowlist, scoped tokens, and HTTP/TCP/command ready_check polling"
  - subtask_ref: sigterm-to-sigkill-graceful-teardown
    title: "Unify cross-platform ProcessTreeGuard in exec/process_tree.rs and enforce deterministic SIGTERM -> grace timeout -> SIGKILL shutdown on gate/group close"
```

### task: dual-plane-metrics-endpoint

```yaml
task_ref: dual-plane-metrics-endpoint
target: "Implement zero-rusqlite dual-plane GET /metrics handler (crates/acdd-gw/src/http/routes/metrics.rs + crates/acdd-gw/src/telemetry/metrics.rs, pub(crate) until acdd-up wiring) reading local .acdd/state-metrics.json and .acdd/codemap-metrics.json via confined O_NOFOLLOW regular-file reads plus once-per-host CAS/pool/gw counters using STATE-002 pure Prometheus serializers"
contract_revision: 2
depends_on:
  - socketpair-worker-identity-pinning
  - "STATE-002-mcp-split-declarative-hooks-and-native-plugin:prometheus-and-otlp-pure-serializers"
tags:
  - default
max_net_loc: 340
scope:
  - crates/acdd-gw/src/telemetry/mod.rs
  - crates/acdd-gw/src/telemetry/metrics.rs
  - crates/acdd-gw/src/http/routes/mod.rs
  - crates/acdd-gw/src/http/routes/metrics.rs
invariants:
  - 'INV-METRICS-SINGLE-HOST-NO-DOUBLE-COUNT: `crates/acdd-gw` links zero `rusqlite`; scrape reads `.acdd/state-metrics.json` and `.acdd/codemap-metrics.json` via confined `O_NOFOLLOW` regular-file reads (never creating missing files), folds linked worktrees under their primary workspace ID, and never re-exports remote peers.'
acceptance_criteria:
  - 'AC-3: Multi-workspace + multi-worktree `/metrics` output validates as Prometheus Text 0.0.4 with zero `rusqlite` dependency, emits zero high-cardinality labels, ignores absent JSON snapshot files without creating files, and reports host CAS/gateway metrics once.'
status: planned
subtasks:
  - subtask_ref: confined-json-metrics-snapshot-reader
    title: "Aggregate per-workspace metrics across registered roots via confined O_NOFOLLOW reads of .acdd/state-metrics.json and .acdd/codemap-metrics.json"
  - subtask_ref: host-plane-counters-and-metrics-route
    title: "Combine once-per-host CAS/tool/L4 counters via STATE-002 Prometheus serializers on GET /metrics"
```

### task: otlp-shipper-byte-offset-cursors

```yaml
task_ref: otlp-shipper-byte-offset-cursors
target: "Implement incremental W3C OTLP/HTTP JSON trace shipper in crates/acdd-gw/src/telemetry/otlp.rs with typed OtlpCursorFile (schema_version: 1, #[serde(deny_unknown_fields)]) persisted byte-offset cursors, zero duplicates, bounded offline backoff, content-off redaction, null-for-missing usage, and instruction/memory hashes"
contract_revision: 1
depends_on:
  - dual-plane-metrics-endpoint
  - "STATE-002-mcp-split-declarative-hooks-and-native-plugin:prometheus-and-otlp-pure-serializers"
tags:
  - default
max_net_loc: 360
scope:
  - crates/acdd-gw/src/telemetry/mod.rs
  - crates/acdd-gw/src/telemetry/otlp.rs
invariants:
  - 'INV-METRICS-SINGLE-HOST-NO-DOUBLE-COUNT: Content stays off by default (redacting inputs, outputs, and exception stack traces while keeping error code/type), missing usage/cost emits `null` (never `0`), and token usage emits strictly on leaf claim/model spans.'
acceptance_criteria:
  - 'AC-3: Resuming across restarts reads from persisted byte-offset cursors with zero duplicate spans, backs off boundedly when collector is offline, preserves leaf numeric GenAI counts, and stamps instruction/memory hashes.'
status: planned
subtasks:
  - subtask_ref: persisted-byte-offset-traces-tailer
    title: "Tail .acdd/run/<run_id>/traces.jsonl and GW-001 SecretRef access audit JSONL incrementally using atomic persisted byte-offset cursors"
  - subtask_ref: redacted-otlp-batch-push-and-backoff
    title: "Encode OTLP JSON via STATE-002 serializers with content-off/stack redaction, null missing usage, and bounded HTTP retry backoff"
```

### task: gw-yaml-fixed-argv-runners-in-sandboxed-lease-dir

```yaml
task_ref: gw-yaml-fixed-argv-runners-in-sandboxed-lease-dir
target: "Implement version: 1 #[serde(deny_unknown_fields)] ~/.acdd/gw.yaml loader (rejecting unknown schema versions fail-closed with SchemaVersionSkew; runners, fixed-argv commands, timeout, fallback policy) and sandboxed execution runner inside net: none acdd-cas lease-dir sandboxes bound to socketpair identity"
contract_revision: 1
depends_on:
  - socketpair-worker-identity-pinning
  - peercred-unmanaged-attestation-readonly-gate
tags:
  - default
max_net_loc: 360
scope:
  - crates/acdd-gw/src/config/mod.rs
  - crates/acdd-gw/src/config/gw_yaml.rs
  - crates/acdd-gw/src/exec/mod.rs
  - crates/acdd-gw/src/exec/runner.rs
  - crates/acdd-gw/src/net/mod.rs
  - crates/acdd-gw/src/net/router.rs
invariants:
  - 'INV-GW-SANDBOXED-FIXED-ARGV: Remote/brokered `commands:` resolve strictly to static `gw.yaml` `argv` slots inside `SEC-001` `net: none` `lease-dir` sandboxes with zero shell interpolation.'
acceptance_criteria:
  - 'AC-1: Unknown command slots fail closed, valid fixed-`argv` slots execute inside `lease-dir` under `net: none` with `env_allowlist` scrubbing, and spawned workers receive pinned `socketpair` fds.'
status: planned
subtasks:
  - subtask_ref: gw-yaml-schema-and-slot-resolver
    title: "Parse ~/.acdd/gw.yaml runners, fixed-argv commands, timeouts, and env_allowlist policy"
  - subtask_ref: sandboxed-lease-dir-slot-executor
    title: "Execute named argv slots inside acdd-cas lease-dir via SEC-001 SandboxProvider with socketpair binding"
```

### task: acdd-up-supervisor-and-timer-driver

```yaml
task_ref: acdd-up-supervisor-and-timer-driver
target: "Implement acdd up supervisor driver in crates/acdd-gw/src/daemon/{mod,up}.rs composing configured listeners, services:, schedules: (with Manual Handoff / Resume pause-and-alert state on auth-expiry exit codes to prevent blind retry storms), OTLP shipper, GET /metrics route mounting (http/{mod,routes/mod}.rs), CLI acdd-gw up wiring + acdd-gw describe-manifest update (declaring gw.dispatch_remote and Impulse telemetry export gw.metrics/gw.otlp in BinaryManifestBundle per ADR 0023 inside cli/, lib.rs), Charon/Styx SIGINT/SIGTERM/SIGHUP graceful drain + ConfigEpoch hot-reload + SiblingBinary spawning, and interruptible sleep_until(next_timer) multi-workspace tick dispatch"
contract_revision: 3
depends_on:
  - services-supervisor-ready-check-and-teardown
  - pooled-mcp-cli-tool-broker
  - dual-plane-metrics-endpoint
  - otlp-shipper-byte-offset-cursors
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/cli/
  - crates/acdd-gw/src/http/mod.rs
  - crates/acdd-gw/src/http/routes/mod.rs
  - crates/acdd-gw/src/daemon/mod.rs
  - crates/acdd-gw/src/daemon/up.rs
invariants:
  - 'INV-LOCAL-SWARM-SINGLE-WRITER: `acdd up` reads earliest `next_timer` from confined `.acdd/state-snapshot.json` (or `acdd status --format json`) and delegates timer/inbox pulses to workspace-owning `acdd tick` without linking `rusqlite` or opening `.acdd/state.sqlite`, sleeping interruptibly until `next_timer` (zero busy-polling).'
acceptance_criteria:
  - 'AC-2: `acdd up` wakes immediately on socket/inbox signals or next scheduled timer deadline, dispatches `acdd tick`, transitions `schedules:` heartbeats into `needs_human_auth` Manual Handoff (pausing retries and alerting the operator until explicit `Resume`) on auth-expiry exit codes, and tears down all services cleanly on `SIGINT`/`SIGTERM`.'
status: planned
subtasks:
  - subtask_ref: sleep-until-next-timer-scheduler
    title: "Compute earliest next_timer across registered workspaces and await interruptible sleep_until(next_timer)"
  - subtask_ref: unified-up-supervision-coordinator
    title: "Compose HTTP, L4, gw.sock, services:, and OTLP tasks with coordinated SIGINT/SIGTERM shutdown"
```

### task: gw-broker-e2e-runbooks-and-operations-docs

```yaml
task_ref: gw-broker-e2e-runbooks-and-operations-docs
target: "Add execution broker, tool-pool, services:, acdd up, acdd-gw describe-manifest (gw.dispatch_remote + gw.metrics/gw.otlp BinaryManifestBundle), and dual-plane metrics/OTLP integration suites in crates/acdd-gw/tests/broker_matrix.rs, rewrite crates/acdd-gw/AGENTS.md under L4 Switchboard + ADR 0023, and update docs/reference/cli-acdd-gw.md and docs/runbooks/gateway-broker-and-metrics.md"
contract_revision: 2
depends_on:
  - gw-yaml-fixed-argv-runners-in-sandboxed-lease-dir
  - acdd-up-supervisor-and-timer-driver
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-gw/AGENTS.md
  - crates/acdd-gw/tests/broker_matrix.rs
  - docs/reference/cli-acdd-gw.md
  - docs/runbooks/gateway-broker-and-metrics.md
invariants:
  - 'INV-METRICS-SINGLE-HOST-NO-DOUBLE-COUNT: Integration verification covers anti-impersonation, unmanaged `gw.sock` denial, `services:` teardown, `sleep_until`, bounded `/metrics`, and OTLP cursor recovery.'
acceptance_criteria:
  - 'AC-1, AC-2, AC-3: All `crates/acdd-gw/tests/broker_matrix.rs` matrices pass with zero `/tmp` leaks and `acdd docs check` passes.'
status: planned
subtasks:
  - subtask_ref: broker-services-and-telemetry-e2e-matrix
    title: "Author crates/acdd-gw/tests/broker_matrix.rs covering identity, pools, services, up, metrics, and OTLP"
  - subtask_ref: gateway-broker-and-metrics-runbook
    title: "Author docs/runbooks/gateway-broker-and-metrics.md covering gw.yaml, services:, Prometheus/Grafana scraping, and OTLP setup"
```

## Negative boundaries

- Zero `rusqlite` or SQL dependencies and zero direct opens of `.acdd/state.sqlite` or `.acdd/code-map.sqlite` inside `crates/acdd-gw`.
- No `sh -c` arbitrary command strings in `gw.yaml` `commands:`; only fixed `argv` arrays inside `net: none` `lease-dir` sandboxes.
- No high-cardinality labels (`run_id`, `task_ref`, `worker_id`, `session_id`, `commit_sha`, file paths) in `/metrics`, and no peer metric re-exporting.
- No busy-polling timer loops in `acdd up`, and no `GW-003` webhook/HTTP-MCP/`mem://*` routes inside `GW-002`.

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: Covers `socketpair` identity, `SO_PEERPIDFD`/`LOCAL_PEERCRED` attestation, `gw.yaml` fixed-`argv` sandboxed runners, pooled tools, `services:` supervision, `acdd up`, zero-SQLite dual-plane `/metrics`, OTLP shipper, tests, and runbook across 9 tasks in 3 waves (width 6).
- **Correctness**: Closes all Fable §4.7 and `AC-007`/`AC-009` gaps (`SO_PEERPIDFD`, macOS `LOCAL_PEERCRED`, persisted OTLP byte offsets, confined `O_NOFOLLOW` JSON metrics reads with zero `rusqlite`, missing-file non-creation, `null` missing usage, `SIGTERM -> SIGKILL` teardown).
- **Coherence**: Strictly disjoint from Wave 3 siblings (`CODE-003`, `STATE-004`, `UI-001`) by file path and owns the exact `GW-002` route (`http/routes/metrics.rs`) atop `GW-001`'s perimeter ahead of Wave 4 `GW-003`.
