---
id: GW-003-warm-code-epitaxy-memory-bus-and-webhooks
title: "Warm L4 acdd-code --gw provider (DirtyOverlayFrame & NEED_BASE), three-tier mem://* memory bus with ContextUnity streaming, HMAC --incoming webhooks, and Streamable HTTP MCP"
spec: contract
status: planned
track: gw
binary: acdd-gw
release: "v0.10"
supersedes:
  - AC-009-webhooks-http-mcp
  - ADR-0020-memory-bus
depends_on:
  - GW-002-execution-broker-tool-pool-and-host-telemetry
  - CODE-002-two-plane-facts-valence-delta-and-kernel-staging
  - CORE-004-wave3-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/ports/mod.rs
  - crates/acdd-core/src/ports/memory.rs
  - crates/acdd-gw/AGENTS.md
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/cli/
  - crates/acdd-gw/src/exec/mod.rs
  - crates/acdd-gw/src/exec/acdd_cli.rs
  - crates/acdd-gw/src/exec/overlay_cas.rs
  - crates/acdd-gw/src/mem/
  - crates/acdd-gw/src/ingress/
  - crates/acdd-gw/src/http/mod.rs
  - crates/acdd-gw/src/http/routes/mod.rs
  - crates/acdd-gw/src/http/routes/incoming.rs
  - crates/acdd-gw/src/http/routes/mcp.rs
  - crates/acdd-code/src/cli/mod.rs
  - crates/acdd-code/src/cli/provider/mod.rs
  - crates/acdd-code/src/cli/provider/gw/
  - crates/acdd-code/src/cli/provider/overlay_frame.rs
  - src/state_bridge/code_domain/mod.rs
  - src/state_bridge/code_domain/gw_provider.rs
  - tests/acdd/mod.rs
  - tests/acdd/gw_warm_code/
  - docs/reference/cli-acdd-gw.md
  - docs/runbooks/gateway-memory-and-warm-code.md
invariants:
  - 'INV-WARM-CODE-DIGEST-SALT: `acdd-gw` (`exec/overlay_cas.rs`, owning `acdd-cas`) fetches `DirtyOverlayFrame` `CasContentClass::Opaque` blobs (with sensitive-path exclusion at frame build) and allocates per-`base_tree_oid` short-lived `acdd-cas` `lease-dir`s (dropping `flock` on rebase/eviction so `CAS-001` reaps stale packs automatically), passing the materialized local frame/object-dir path into `acdd-code --gw` (`overlay_frame.rs`, which links zero `acdd-cas`, calls `acdd_core::git::exec::run_git_raw` with `GIT_OBJECT_DIRECTORY` without mutating primary git refs, and calls existing `store/facade/overlay.rs` APIs) to compute `(base_tree_oid, overlay_generation)` (`INV-SINGLE-OWNER`) for `execution_digest_salt` verification.'
  - 'INV-MEMORY-BUS-TAINT-FLOOR: `mem://*` (`mem://local/*`, `mem://*/inbox/*`, `mem://org/*`) supports `post|ls|claim|ack|promote` offline via L0 `.acdd/mesh/` Maildir spools (`<= 5 ms`), restricts L1 `promote` to `docs/specs/` contracts (until incident schemas graduate from backlog), streams `ExecutionEpisode` batches to `ContextUnity` (`mem://org/*`) with bounded retry/backpressure and offline buffering, and stamps all cross-host/webhook ingress `TaintClass::UntrustedExternal`.'
  - 'INV-WORKER-IDENTITY-BINDING: Streamable HTTP MCP (`POST`/`GET /mcp` and `/p/{project_id}/mcp`) binds `Mcp-Session-Id` strictly to the authenticated Bearer token `worker:<role>` and `projects:` scopes, rejecting `worker_id` or cross-project impersonation with `403`, while `--incoming` verifies per-source HMAC-SHA256 `X-Hub-Signature-256` and replay windows before writing deduplicated `inbox` rows.'
acceptance_criteria:
  - 'AC-1: GIVEN `acdd` using `GwCodeProvider` against a local or remote `acdd-code --gw` warm worker, WHEN dirty worktree edits run `edit_pulse`, `query`, and `lint`, THEN `DirtyOverlayFrame`s replicate via `acdd-cas` (`Opaque`, excluding `.env`/keys), missing base trees recover via isolated `NEED_BASE` bundles, warm `edit_pulse` finishes in `< 25 ms`, and post-verify edits fail `submit` via `execution_digest_salt` mismatch.'
  - 'AC-2: GIVEN `memory.mounts` (`mem://local/*`, `mem://*/inbox/*`, `mem://org/*`), `--incoming` (`POST /events` and `/p/{project_id}/events`), and Streamable HTTP MCP (`/mcp` and `/p/{project_id}/mcp`), WHEN gates close, webhooks arrive, and HTTP MCP tools execute, THEN L0 Maildir pushes complete in `<= 5 ms`, L1 promotes to `docs/specs/`, L2/L3 `ExecutionEpisode`s stream with bounded offline buffering, forged/replayed HMAC webhooks return `401`, valid events enter `inbox` as `UntrustedExternal`, and spoofed `worker_id`/`project_id` MCP calls return `403`.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# GW-003: Warm L4 `acdd-code --gw` provider (`DirtyOverlayFrame` & `NEED_BASE`), three-tier `mem://*` memory bus with ContextUnity streaming, HMAC `--incoming` webhooks, and Streamable HTTP MCP

`GW-003` completes **Track `gw` in Wave 4** ([ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md), [ADR 0020](../../adr/0020-local-swarm-authority-and-three-tier-memory-bus.md), reshaping `AC-009`'s webhook, HTTP MCP, memory bus, and warm code capabilities). Depending on `GW-002` and `CODE-002`, it runs in parallel with `CODE-004` and `UI-002` with zero `acdd-gw` wiring conflicts and completes cleanly before `STATE-005` virtual-workspace consolidation.

## Quantified Baseline and Target

| Capability | Measured Baseline (`v0.9.5`) | `GW-003` Target |
|---|---|---|
| Multi-session / remote code-graph RAM | Separate cold/one-shot SQLite & AST loads per session | **1 shared warm `acdd-code --gw` worker** serving `< 25 ms` in-memory `edit_pulse` & `CAS` `DirtyOverlayFrame`s |
| Cross-project & org memory (`mem://*`) | Local `docs/memories/` only | **3-tier `mem://local/* \| mem://*/inbox/* \| mem://org/*`**: L0 Maildir (`<= 5 ms`), L1 `docs/specs/`, L2/L3 `ExecutionEpisode`s |
| External webhook, A2A & HTTP MCP ingress | No authenticated webhook, A2A, or HTTP MCP server | **HMAC-SHA256 `--incoming` + optional A2A edge (`/.well-known/agent-card.json`, `UntrustedExternal`)** + **`Mcp-Session-Id` bound HTTP MCP** (`403` on spoof) |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md) | `DirtyOverlayFrame`s use `ContentClass::Opaque` in `acdd-cas` (excluding sensitive files at capture); `acdd-code` owns `(base_tree_oid, overlay_generation)` computation for `execution_digest_salt`. |
| [ADR 0020](../../adr/0020-local-swarm-authority-and-three-tier-memory-bus.md) | `mem://*` implements `post\|ls\|claim\|ack\|promote` over offline L0 `.acdd/mesh/` Maildir, L1 `docs/specs/` promotion, and L2/L3 `ContextUnity` `ExecutionEpisode` streaming. |

## Tasks in this milestone

### task: mem-router-and-l0-maildir-spool

```yaml
task_ref: mem-router-and-l0-maildir-spool
target: "Declare private module stubs (mod mem; mod ingress; in crates/acdd-gw/src/lib.rs reaching exact 15/15 wide_directory cap, pub(crate) mod {incoming,mcp}; in http/routes/mod.rs, and pub(crate) mod {acdd_cli,overlay_cas}; in exec/mod.rs so all downstream Wave 1 parallel tasks compile/test live with zero unused_public_api), define MemoryProvider URI grammar (mem://local/*, mem://*/inbox/*, mem://org/*) and schema_version: 1 #[serde(deny_unknown_fields)] ExecutionEpisode schema in crates/acdd-core/src/ports/memory.rs (consumed live by crates/acdd-gw/src/mem/), and implement L0 offline Maildir spool (schema_version: 1 #[serde(deny_unknown_fields)] Maildir message envelopes under .acdd/mesh/) + router in crates/acdd-gw/src/mem/{router,maildir}.rs (keeping internal items pub(crate) until final CLI/HTTP wiring)"
contract_revision: 2
depends_on: []
tags:
  - default
max_net_loc: 340
scope:
  - crates/acdd-core/src/ports/mod.rs
  - crates/acdd-core/src/ports/memory.rs
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/exec/mod.rs
  - crates/acdd-gw/src/exec/acdd_cli.rs
  - crates/acdd-gw/src/exec/overlay_cas.rs
  - crates/acdd-gw/src/ingress/mod.rs
  - crates/acdd-gw/src/http/routes/mod.rs
  - crates/acdd-gw/src/http/routes/incoming.rs
  - crates/acdd-gw/src/http/routes/mcp.rs
  - crates/acdd-gw/src/mem/mod.rs
  - crates/acdd-gw/src/mem/router.rs
  - crates/acdd-gw/src/mem/maildir.rs
invariants:
  - 'INV-MEMORY-BUS-TAINT-FLOOR: Cross-host `mem://*` frames carry `TaintClass::UntrustedExternal` and L0 Maildir `post|ls|claim|ack` operates offline in `<= 5 ms`.'
acceptance_criteria:
  - 'AC-2: URI routing rejects malformed schemes, L0 `.acdd/mesh/` Maildir guarantees atomic `new->cur` claims without duplicate delivery, and round-trip latency stays `<= 5 ms`.'
status: planned
subtasks:
  - subtask_ref: memory-port-uri-and-episode-dto
    title: "Finalize mem://local|*/inbox|org URI parser and ExecutionEpisode schema in crates/acdd-core/src/ports/memory.rs"
  - subtask_ref: l0-maildir-spool-and-mount-router
    title: "Implement atomic zero-SQLite L0 .acdd/mesh/ Maildir spool (serving both mem://local/* and crash-safe FIFO queuing for busy/restarting inbound channel & webhook routes) and mount table router in crates/acdd-gw/src/mem/"
```

### task: incoming-hmac-webhook-ingress-to-inbox

```yaml
task_ref: incoming-hmac-webhook-ingress-to-inbox
target: "Implement --incoming POST /events and /p/{project_id}/events webhook ingress enforcing per-source HMAC-SHA256 X-Hub-Signature-256 + timestamp replay windows and writing UntrustedExternal events into STATE-003 deduplicated inbox via shared acdd CLI helper in crates/acdd-gw/src/exec/acdd_cli.rs (obeying ARCH-SUBPROCESS-CONFINED; zero direct Command::new inside ingress/)"
contract_revision: 2
depends_on:
  - mem-router-and-l0-maildir-spool
  - "STATE-003-reactive-zero-daemon-core-and-child-runs:inbox-dedup-coalesce-and-event-cli"
tags:
  - default
max_net_loc: 300
scope:
  - crates/acdd-gw/src/exec/acdd_cli.rs
  - crates/acdd-gw/src/ingress/mod.rs
  - crates/acdd-gw/src/ingress/webhook.rs
  - crates/acdd-gw/src/http/routes/incoming.rs
invariants:
  - 'INV-WORKER-IDENTITY-BINDING: Every `--incoming` payload passes `GW-001` HTTP perimeter + per-source HMAC-SHA256 + replay window verification and receives `TaintClass::UntrustedExternal` prior to inbox enqueue.'
acceptance_criteria:
  - 'AC-2: Forged signatures or expired replay timestamps fail with `401` leaving `inbox` untouched; valid webhooks and inbound channel messages write deduplicated `UntrustedExternal` events via `STATE-003` ingress and spool durably in L0 Maildir FIFO order when the target session/workspace is busy or restarting.'
status: planned
subtasks:
  - subtask_ref: hmac-sha256-and-replay-validator
    title: "Implement constant-time X-Hub-Signature-256 HMAC and timestamp replay-window verification"
  - subtask_ref: incoming-route-to-dedup-inbox
    title: "Mount POST /events, /p/{project_id}/events, and optional external A2A edge (/.well-known/agent-card.json + JSON-RPC task ingress, strictly separate from internal Noise_IK mesh and stdio channels) dispatching UntrustedExternal payloads into STATE-003 inbox / L0 Maildir FIFO"
```

### task: token-bound-streamable-http-mcp

```yaml
task_ref: token-bound-streamable-http-mcp
target: "Implement Streamable HTTP MCP (POST/GET /mcp and /p/{project_id}/mcp) binding Mcp-Session-Id strictly to authenticated Bearer worker:<role> and projects: scopes in crates/acdd-gw/src/{ingress/http_mcp.rs,http/routes/mcp.rs} and dispatching state mutations through crates/acdd-gw/src/exec/acdd_cli.rs (obeying ARCH-SUBPROCESS-CONFINED)"
contract_revision: 1
depends_on:
  - incoming-hmac-webhook-ingress-to-inbox
tags:
  - default
max_net_loc: 360
scope:
  - crates/acdd-gw/src/ingress/mod.rs
  - crates/acdd-gw/src/ingress/http_mcp.rs
  - crates/acdd-gw/src/http/routes/mcp.rs
invariants:
  - 'INV-WORKER-IDENTITY-BINDING: HTTP MCP sessions reject any `acdd_claim`, `acdd_submit`, or `acdd_blackboard` request whose `worker_id` or `project_id` escapes its bound `Mcp-Session-Id` token scope (`403`).'
acceptance_criteria:
  - 'AC-2: Valid Streamable HTTP MCP SSE/POST sessions multiplex cleanly, while spoofed `worker_id`, mismatched `Mcp-Session-Id`, or unauthorized `project_id` requests return `403`.'
status: planned
subtasks:
  - subtask_ref: mcp-session-token-binding-registry
    title: "Implement Mcp-Session-Id registry bound to Bearer worker:<role> and projects: scopes"
  - subtask_ref: streamable-http-mcp-sse-and-post-routes
    title: "Mount POST/GET /mcp and /p/{project_id}/mcp routes enforcing worker identity on dispatch"
```

### task: acdd-code-gw-warm-worker-mode

```yaml
task_ref: acdd-code-gw-warm-worker-mode
target: "Implement warm L4 acdd-code --gw worker mode inside crates/acdd-code/src/cli/provider/gw/ and wire acdd-code describe-manifest in crates/acdd-code/src/cli/mod.rs (publishing the Class 3 BinaryManifestBundle for code, lint [requires: [code]], and map [requires: [code]] + binary-gated code:/lint:/map: config_schema per ADR 0023 including typed `code.warm: { max_rss_mb, max_resident_workspaces, idle_evict_secs }` and `code.timeouts` ceilings ahead of Wave 5 CODE-005/STATE-005, keeping crates/acdd-code/src/ <= 15 and matching ARCH-CLAP-SINGLE-OWNER) while keeping code-map readers/extractors resident in memory for < 25 ms edit_pulse, query, and lint execution"
contract_revision: 3
depends_on: []
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-code/src/cli/mod.rs
  - crates/acdd-code/src/cli/provider/mod.rs
  - crates/acdd-code/src/cli/provider/gw/
invariants:
  - 'INV-WARM-CODE-DIGEST-SALT: Warm `acdd-code --gw` sessions isolate per-worktree state cleanly and reuse resident AST/SQLite state without cross-workspace contamination.'
acceptance_criteria:
  - 'AC-1: `acdd-code --gw` warms once and serves `edit_pulse`, `query`, and `lint` requests in `< 25 ms` across multiple sequential edits.'
status: planned
subtasks:
  - subtask_ref: resident-workspace-cache-in-provider-gw
    title: "Maintain resident per-workspace code-map handles and bounded warm LRU eviction in provider/gw/"
  - subtask_ref: l4-code-worker-dispatch-loop
    title: "Handle CodeProviderClient RPCs (edit_pulse, query, lint, map) over L4 framing inside acdd-code --gw"
```

### task: l1-promote-verified-findings-to-repo-specs

```yaml
task_ref: l1-promote-verified-findings-to-repo-specs
target: "Implement L1 memory promotion in crates/acdd-gw/src/mem/promote.rs materializing verified findings strictly into docs/specs/ contracts validated in-process via acdd_core::spec (zero subprocess spawn inside mem/ under ARCH-SUBPROCESS-CONFINED; deferring backlog incident formats) for pre_edit_shield visibility, publishing Class 3 gw mem://* mesh/promotion capabilities alongside acdd's Class 2 local memory extension (docs/memories/ and .retro/) per ADR 0023"
contract_revision: 2
depends_on:
  - mem-router-and-l0-maildir-spool
tags:
  - default
max_net_loc: 240
scope:
  - crates/acdd-gw/src/mem/mod.rs
  - crates/acdd-gw/src/mem/promote.rs
invariants:
  - 'INV-MEMORY-BUS-TAINT-FLOOR: L1 `promote` sanitizes untrusted sources and writes strictly valid `docs/specs/` artifacts without coupling to backlog incident schemas.'
acceptance_criteria:
  - 'AC-2: `acdd-gw mem promote` converts verified L0 memory findings into valid `docs/specs/` Markdown contracts passing `acdd validate`.'
status: planned
subtasks:
  - subtask_ref: promote-findings-to-docs-specs
    title: "Render promoted memory items into valid SpecDocument contracts under docs/specs/"
  - subtask_ref: promote-taint-and-schema-guard
    title: "Enforce taint clearance checks and spec schema validation prior to writing promoted artifacts"
```

### task: contextunity-execution-episode-streamer

```yaml
task_ref: contextunity-execution-episode-streamer
target: "Implement L2/L3 ContextUnity ExecutionEpisode streamer in crates/acdd-gw/src/mem/contextunity.rs with bounded queue backpressure, retry backoff, and offline local spooling on gate closure"
contract_revision: 1
depends_on:
  - l1-promote-verified-findings-to-repo-specs
tags:
  - default
max_net_loc: 320
scope:
  - crates/acdd-gw/src/mem/mod.rs
  - crates/acdd-gw/src/mem/contextunity.rs
invariants:
  - 'INV-MEMORY-BUS-TAINT-FLOOR: `ExecutionEpisode` streaming consumes zero LLM tokens, bounds memory via disk spooling when ContextUnity is offline, and redacts sensitive fields before L2/L3 transmission.'
acceptance_criteria:
  - 'AC-2: Gate closure emits structured `ExecutionEpisode`s to `mem://org/*`, buffers boundedly offline without blocking `submit`, and drains cleanly on reconnect.'
status: planned
subtasks:
  - subtask_ref: episode-builder-and-redaction
    title: "Assemble ExecutionEpisode payloads from sealed gate metadata at zero LLM token cost"
  - subtask_ref: bounded-backpressure-and-offline-spool
    title: "Implement bounded memory/disk ring queue with retry backoff for ContextUnity endpoint delivery"
```

### task: dirty-overlay-frame-cas-and-need-base-bundles

```yaml
task_ref: dirty-overlay-frame-cas-and-need-base-bundles
target: "Implement host-side Opaque CAS fetch + per-base_tree_oid short-lived acdd-cas lease-dir allocation in crates/acdd-gw/src/exec/overlay_cas.rs (owning acdd-cas) passing materialized local frame/object-dir paths to acdd-code --gw in crates/acdd-code/src/cli/provider/overlay_frame.rs (zero acdd-cas dep or subprocess in acdd-code; uses acdd_core::git::exec::run_git_raw with GIT_OBJECT_DIRECTORY and existing store/facade/overlay.rs APIs for isolated NEED_BASE recovery and canonical (base_tree_oid, overlay_generation, config_epoch) digest calculation so config/lint/workflow edits invalidate cached warm overlays and execution_digest_salt cleanly)"
contract_revision: 3
depends_on:
  - acdd-code-gw-warm-worker-mode
  - mem-router-and-l0-maildir-spool
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-gw/src/exec/overlay_cas.rs
  - crates/acdd-code/src/cli/provider/mod.rs
  - crates/acdd-code/src/cli/provider/overlay_frame.rs
invariants:
  - 'INV-WARM-CODE-DIGEST-SALT: `overlay_frame.rs` calls existing `store/facade/overlay.rs` public APIs, excludes sensitive files (`.env*`, keys) before `Opaque` CAS upload, places `candidate_object_dir` strictly inside a TTL-governed `acdd-cas` `lease-dir` so `CAS-001` reaps stale `NEED_BASE` packs after rebases, and is the sole producer of `(base_tree_oid, overlay_generation)`.'
acceptance_criteria:
  - 'AC-1: Remote/warm `acdd-code --gw` materializes `DirtyOverlayFrame`s, negotiates missing bases via `NEED_BASE` inside a TTL `acdd-cas` `lease-dir` without touching primary git refs or leaking orphaned packfiles, excludes `.env` secrets, and updates `overlay_generation` monotonically.'
status: planned
subtasks:
  - subtask_ref: dirty-overlay-frame-pack-and-unpack
    title: "Build sensitive-path-filtered DirtyOverlayFrame Opaque CAS packing and isolated materialization"
  - subtask_ref: need-base-isolated-git-bundle-and-salt
    title: "Resolve missing base trees via NEED_BASE inside a TTL-governed acdd-cas lease-dir candidate_object_dir and stamp (base_tree_oid, overlay_generation)"
```

### task: gw-code-provider-client-and-digest-salt

```yaml
task_ref: gw-code-provider-client-and-digest-salt
target: "Implement GwCodeProvider in src/state_bridge/code_domain/gw_provider.rs delegating to warm L4 acdd-code --gw with automatic local fallback and forwarding acdd-code's (base_tree_oid, overlay_generation) execution_digest_salt to Resonator"
contract_revision: 1
depends_on:
  - acdd-code-gw-warm-worker-mode
tags:
  - default
max_net_loc: 320
scope:
  - src/state_bridge/code_domain/mod.rs
  - src/state_bridge/code_domain/gw_provider.rs
  - tests/acdd/mod.rs
  - tests/acdd/gw_warm_code/mod.rs
invariants:
  - 'INV-WARM-CODE-DIGEST-SALT: `GwCodeProvider` forwards `(base_tree_oid, overlay_generation)` from `acdd-code` without re-deriving salts locally and falls back cleanly when warm `--gw` is unreachable.'
acceptance_criteria:
  - 'AC-1: `GwCodeProvider` executes `edit_pulse`, `query`, and `lint` over L4 with transparent local fallback, and post-verify dirty edits invalidate `execution_digest_salt` on `submit`.'
status: planned
subtasks:
  - subtask_ref: gw-code-provider-l4-client-and-fallback
    title: "Implement CodeProviderClient L4 client and automatic local SubprocessCodeProvider fallback in gw_provider.rs"
  - subtask_ref: stale-overlay-salt-rejection-harness
    title: "Register tests/acdd/gw_warm_code/mod.rs verifying post-verify overlay drift fails submit closed"
```

### task: gw-memory-and-warm-code-e2e-and-docs

```yaml
task_ref: gw-memory-and-warm-code-e2e-and-docs
target: "Wire mem/ and ingress/ modules (and update acdd-gw describe-manifest capabilities for mem://*, --incoming, and warm code routing per ADR 0023), HTTP /events and /mcp routes, and --incoming / acdd-gw mem promote CLI in crates/acdd-gw/src/{lib.rs,cli/,http/mod.rs,http/routes/mod.rs} (zero unused_public_api), add end-to-end tests in tests/acdd/{mod.rs,gw_warm_code/e2e.rs}, and rewrite crates/acdd-gw/AGENTS.md under ADR 0023, docs/reference/cli-acdd-gw.md, and docs/runbooks/gateway-memory-and-warm-code.md"
contract_revision: 2
depends_on:
  - incoming-hmac-webhook-ingress-to-inbox
  - token-bound-streamable-http-mcp
  - l1-promote-verified-findings-to-repo-specs
  - contextunity-execution-episode-streamer
  - dirty-overlay-frame-cas-and-need-base-bundles
  - gw-code-provider-client-and-digest-salt
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-gw/AGENTS.md
  - crates/acdd-gw/src/lib.rs
  - crates/acdd-gw/src/cli/
  - crates/acdd-gw/src/http/mod.rs
  - crates/acdd-gw/src/http/routes/mod.rs
  - tests/acdd/mod.rs
  - tests/acdd/gw_warm_code/mod.rs
  - tests/acdd/gw_warm_code/e2e.rs
  - docs/reference/cli-acdd-gw.md
  - docs/runbooks/gateway-memory-and-warm-code.md
invariants:
  - 'INV-MEMORY-BUS-TAINT-FLOOR: End-to-end suites verify `UntrustedExternal` taint preservation, HMAC replay denial, `Mcp-Session-Id` scoping, and `< 25 ms` warm `edit_pulse`.'
acceptance_criteria:
  - 'AC-1, AC-2: All `tests/acdd/gw_warm_code` suites and `acdd docs check` pass with zero `/tmp` leaks.'
status: planned
subtasks:
  - subtask_ref: warm-code-and-memory-e2e-suite
    title: "Author tests/acdd/gw_warm_code/e2e.rs covering NEED_BASE, salt drift, L0/L1/L2 memory bus, HMAC webhooks, and HTTP MCP"
  - subtask_ref: gateway-memory-and-warm-code-runbook
    title: "Author docs/runbooks/gateway-memory-and-warm-code.md documenting mem://*, ContextUnity, webhooks, and warm acdd-code --gw"
```

## Negative boundaries

- No direct edits to `crates/acdd-code/src/store/facade/overlay.rs` (owned by `CODE-002`; `overlay_frame.rs` calls its existing public API).
- No L1 promotion writing `docs/incidents/INC-NNN-*.md` formats while `STATE-010` remains deferred in `docs/specs/backlog/`.
- No duplicate `execution_digest_salt` derivation outside `crates/acdd-code` (`gw_provider.rs` consumes the returned tuple directly).
- No unauthenticated webhook or HTTP MCP routes, and no mutating primary git refs during `NEED_BASE` bundle resolution.

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: Covers `mem://*` (`local`, `*/inbox`, `org`), L0 Maildir, L1 `docs/specs/` promotion, L2/L3 `ContextUnity` `ExecutionEpisode` streaming, `--incoming` HMAC webhooks, `Mcp-Session-Id` Streamable HTTP MCP, warm `acdd-code --gw`, `DirtyOverlayFrame`, `NEED_BASE`, `GwCodeProvider`, and docs across 9 tasks in 3 waves (width 4).
- **Correctness**: Resolves every P1/P2 gap from Fable §4.7 (`mem://*` URI reconciliation, backlog decoupling of L1 promote, `ExecutionEpisode` backpressure/offline spool, single `execution_digest_salt` owner, `Mcp-Session-Id` worker identity binding).
- **Coherence**: Completely disjoint from Wave 3 siblings (`GW-002`, `CODE-003`, `STATE-004`, `UI-001`) while integrating cleanly with `GW-001` HTTP route hooks and `STATE-003` deduplicated `inbox`.
