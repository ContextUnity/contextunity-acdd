---
id: UI-002-l4-gateway-client-wayland-tray-and-mobile-pwa
title: "Remote crates/acdd-ui ([[bin]] acdd-ui): L4 gateway client, Wayland ksni tray, 60s QR pairing, and Mobile PWA with VAPID Web Push"
spec: contract
status: planned
track: ui
binary: acdd-ui
release: "v0.10"
supersedes:
  - AR-013-tray-pwa
  - AC-009-interactive-approvals
depends_on:
  - UI-001-local-tui-architecture-map-and-diff-viewer
  - GW-002-execution-broker-tool-pool-and-host-telemetry
  - CORE-004-wave3-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-ui/AGENTS.md
  - crates/acdd-ui/src/lib.rs
  - crates/acdd-ui/src/main.rs
  - crates/acdd-ui/src/cli/
  - crates/acdd-ui/src/client/mod.rs
  - crates/acdd-ui/src/client/gw.rs
  - crates/acdd-ui/src/web/mod.rs
  - crates/acdd-ui/src/web/server/
  - crates/acdd-ui/src/web/diff/
  - crates/acdd-ui/src/web/auth/
  - crates/acdd-ui/src/state/mod.rs
  - crates/acdd-ui/src/state/sessions.rs
  - crates/acdd-ui/src/tray/
  - crates/acdd-ui/src/web/pwa/
  - crates/acdd-ui/src/push/
  - crates/acdd-ui/src/assets/mod.rs
  - crates/acdd-ui/src/assets/pwa/
  - crates/acdd-ui/tests/remote_ui_matrix.rs
  - docs/reference/cli-acdd-ui.md
  - docs/runbooks/operator-ui.md
invariants:
  - 'INV-UI-HEADLESS-SEPARATION: Remote approvals, `@mention` steering, and unmanaged `gw.sock` peer attestation prompts execute over L4/`gw.sock` with `claim_revision` CAS validation and `acdd-ui`''s own confirmation dialog (never OS Polkit D-Bus policy/agent files); Linux `ksni` + `notify-rust` tray code is strictly gated under `#[cfg(target_os = "linux")]` with a clean non-Linux stub so macOS builds and tests succeed.'
  - 'INV-UI-PAIRING-AND-ATTESTATION-SAFE: `acdd-ui pair --scope read,approve` issues single-use 60-second QR tokens exchanging into `HttpOnly; SameSite=Strict` scoped sessions stored as SHA-256 hashes alongside VAPID ECDSA P-256 keys inside `~/.acdd/ui/` (`0700` dir, `0600` files) with session revocation and key rotation.'
  - 'INV-UI-REMOTE-DIFF-AND-PUSH-POLICY: Non-loopback Web UI serving (`--bind <tailscale-ip>`) requires TLS/HTTPS for Service Worker + VAPID Web Push, enforces CSRF + `Host`/`Origin` + task-scope + `WorkspacePathPolicy` + `--no-ext-diff --no-textconv` byte/line caps on remote `/api/diff` (`403` otherwise), and restricts Web Push payloads strictly to opaque alert metadata (`workspace_slug`, `gate_id`, `action_kind`, `opaque_prompt_id`) with zero raw secrets, source paths, or diffs.'
acceptance_criteria:
  - 'AC-1: GIVEN `acdd-ui` connected to `acdd-gw` over L4/`gw.sock` with an unmanaged peer requesting a privileged action, WHEN the prompt arrives, THEN `acdd-ui` presents its own confirmation dialog (and Linux `ksni` tray action under `#[cfg(target_os = "linux")]`), rejects unconfirmed requests fail-closed, and compiles/tests cleanly on macOS with the non-Linux tray stub.'
  - 'AC-2: GIVEN `acdd-ui web --bind <ip>` (HTTPS/Tailscale) and `acdd-ui pair --scope read,approve`, WHEN a mobile client exchanges a 60s single-use QR token, inspects portfolio/gate/scoped-diff views, submits CAS-checked Approve/Reject or `@mention`, or receives VAPID Web Push alerts, THEN expired/reused QR tokens fail closed, CSRF/cross-scope requests return `403`, remote `/api/diff` stays confined to task scope, and push payloads carry zero raw secrets or sensitive metadata.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# UI-002: Remote `crates/acdd-ui` (`[[bin]] acdd-ui`): L4 gateway client, Wayland `ksni` tray, 60s QR pairing, and Mobile PWA with VAPID Web Push

`UI-002` completes **Track `ui` in Wave 4** ([ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md), [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md), absorbing `AR-013` and `AC-009` interactive web/attestation controls). It layers remote L4 gateway connectivity, portfolio switching, 60-second QR pairing, Wayland tray notifications, and encrypted VAPID Web Push cleanly onto `UI-001`'s local UI foundation without bloating headless `acdd-gw` or breaking macOS SSH builds.

## Quantified Baseline and Target

| Surface | Measured Baseline (`UI-001` local) | `UI-002` Target |
|---|---|---|
| Remote host & multi-project control | Local CWD read-only only | **L4/`gw.sock` client** + **Portfolio switcher** + **`acdd-ui` peer attestation & AG-UI/A2UI Trusted Catalog Approval Cards** |
| Desktop notifications & tray | None | **`#[cfg(target_os = "linux")]` `ksni` + `notify-rust` tray** + clean macOS compile stub |
| Mobile pairing & session state | Loopback `127.0.0.1` only | **Single-use 60s QR -> `HttpOnly; SameSite=Strict` session** stored hashed in `~/.acdd/ui/` (`0700`/`0600`) |
| Background approval alerts | Manual polling | **Opt-in VAPID ECDSA P-256 Web Push** over HTTPS with strict opaque-metadata payload policy |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0013](../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md) | Unmanaged `gw.sock` privilege escalations require interactive confirmation from `acdd-ui`; `acdd-gw` holds keys non-dumpably while `acdd-ui` holds only client session credentials. |
| [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md) | All human tray, interactive approval, QR pairing, and Web Push logic lives strictly inside `crates/acdd-ui`. |

## Tasks in this milestone

### task: gw-l4-client-and-attestation-prompt-protocol

```yaml
task_ref: gw-l4-client-and-attestation-prompt-protocol
target: "Declare private module stubs in crates/acdd-ui/src/{lib.rs,client/mod.rs,web/mod.rs,assets/mod.rs} (mod state; mod tray; mod push;, mod gw;, mod auth; mod pwa;, mod pwa; keeping Task 1-4 items pub(crate) until ui-remote-e2e-and-operator-runbook wires cli/main.rs/web/server so every task compiles/tests live with zero unused_public_api) and implement L4 and gw.sock client in crates/acdd-ui/src/client/gw.rs supporting multi-project portfolio queries, CAS-checked remote approve/reject/@mention dispatch, and unified interactive peer-attestation + Approval Card protocol (custom dialog + AG-UI-compatible interrupt/resume framing, never OS Polkit)"
contract_revision: 3
depends_on: []
tags:
  - default
max_net_loc: 340
scope:
  - crates/acdd-ui/src/lib.rs
  - crates/acdd-ui/src/client/mod.rs
  - crates/acdd-ui/src/client/gw.rs
  - crates/acdd-ui/src/web/mod.rs
  - crates/acdd-ui/src/assets/mod.rs
  - crates/acdd-ui/src/state/mod.rs
  - crates/acdd-ui/src/tray/mod.rs
  - crates/acdd-ui/src/push/mod.rs
  - crates/acdd-ui/src/web/auth/mod.rs
  - crates/acdd-ui/src/web/pwa/mod.rs
  - crates/acdd-ui/src/assets/pwa/mod.rs
invariants:
  - 'INV-UI-HEADLESS-SEPARATION: Uses `acdd-ui`''s own attestation confirmation protocol (never OS Polkit D-Bus agents/files) and forwards `claim_revision` on every approval mutation.'
acceptance_criteria:
  - 'AC-1: Client dispatches remote approvals with `claim_revision`, handles peer-attestation challenges over `gw.sock`/L4, and degrades gracefully when `acdd-gw` is offline.'
status: planned
subtasks:
  - subtask_ref: l4-and-gw-sock-rpc-client
    title: "Implement L4 Noise/gw.sock client for portfolio status, remote approvals, and @mention steering"
  - subtask_ref: peer-attestation-confirmation-protocol
    title: "Implement interactive unmanaged-peer challenge and AG-UI/A2UI Trusted Catalog Approval Card (`ApprovalCard`, `AuthHandoff`, `GateDecision`) confirm/deny/resume protocol in client/gw.rs"
```

### task: qr-pairing-scoped-sessions-and-csrf

```yaml
task_ref: qr-pairing-scoped-sessions-and-csrf
target: "Implement 60-second single-use QR pairing (acdd-ui pair --scope read,approve), HttpOnly SameSite=Strict scoped sessions, CSRF/Host/Origin enforcement, interactive Approve/Reject/@mention + scoped remote /api/diff guards, and ~/.acdd/ui/ (0700/0600) session store with revoke/rotate (pub(crate) until final CLI/server wiring)"
contract_revision: 2
depends_on:
  - gw-l4-client-and-attestation-prompt-protocol
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-ui/src/web/auth/
  - crates/acdd-ui/src/web/diff/
  - crates/acdd-ui/src/state/mod.rs
  - crates/acdd-ui/src/state/sessions.rs
invariants:
  - 'INV-UI-PAIRING-AND-ATTESTATION-SAFE: QR pairing tokens expire in 60s and burn on first use; session tokens store only SHA-256 hashes under `~/.acdd/ui/` (`0700`/`0600`); remote `/api/diff` requires authenticated paired session and enforces task scope + `WorkspacePathPolicy` + `--no-ext-diff` + byte/line caps.'
acceptance_criteria:
  - 'AC-2: Reused or expired QR tokens fail closed (`401`), `read`-only sessions fail `403` on approvals, CSRF/`Origin` mismatches return `403`, remote `/api/diff` enforces task scope, and `session list|revoke` invalidates active cookies immediately.'
status: planned
subtasks:
  - subtask_ref: internal-ui-state-and-session-store
    title: "Implement ~/.acdd/ui/ (0700/0600) SHA-256 session store, rotation, and acdd-ui session list|revoke [--all]"
  - subtask_ref: qr-exchange-csrf-and-remote-diff-guard
    title: "Implement 60s single-use QR exchange, HttpOnly SameSite=Strict middleware, CSRF checks, atomic claim_revision CAS on Tap-to-Answer approvals (STALE_CLAIM_REVISION), and paired-session /api/diff scope guard"
```

### task: wayland-ksni-tray-and-notifications

```yaml
task_ref: wayland-ksni-tray-and-notifications
target: "Implement Wayland StatusNotifierItem tray (ksni + notify-rust) under #[cfg(target_os = \"linux\")] with Approve/Reject actions and unmanaged-peer confirmation prompts, plus clean non-Linux stub for macOS compilation parity"
contract_revision: 1
depends_on:
  - gw-l4-client-and-attestation-prompt-protocol
tags:
  - default
max_net_loc: 360
scope:
  - crates/acdd-ui/src/tray/
invariants:
  - 'INV-UI-HEADLESS-SEPARATION: Linux `ksni`/`notify-rust` compiles strictly behind `#[cfg(target_os = "linux")]` while non-Linux platforms emit explicit `unsupported on this OS` diagnostics without failing workspace builds.'
acceptance_criteria:
  - 'AC-1: Linux tray renders status menu, desktop notifications, and peer-attestation actions; macOS `cargo build --package acdd-ui` and tests pass cleanly via the non-Linux stub.'
status: planned
subtasks:
  - subtask_ref: linux-ksni-tray-and-notify-rust
    title: "Implement #[cfg(target_os = \"linux\")] ksni StatusNotifierItem menu, notify-rust alerts, and attestation dialogs"
  - subtask_ref: non-linux-tray-stub
    title: "Provide clean non-Linux cfg stub so macOS SSH verification compiles and tests acdd-ui cleanly"
```

### task: mobile-pwa-deck-and-vapid-web-push

```yaml
task_ref: mobile-pwa-deck-and-vapid-web-push
target: "Implement Mobile PWA Deck (Portfolio switcher, capability-gated Approve/Reject, @mention reply, scoped diff drawer, Service Worker requiring TLS/HTTPS via axum-server tls-rustls on non-loopback bind with zero unsafe) and opt-in pure-Rust VAPID ECDSA P-256 (p256 + rustls Web Push, zero OpenSSL) with opaque-metadata payload policy"
contract_revision: 1
depends_on:
  - qr-pairing-scoped-sessions-and-csrf
  - gw-l4-client-and-attestation-prompt-protocol
tags:
  - default
max_net_loc: 420
scope:
  - crates/acdd-ui/src/web/pwa/
  - crates/acdd-ui/src/push/
  - crates/acdd-ui/src/assets/pwa/
invariants:
  - 'INV-UI-REMOTE-DIFF-AND-PUSH-POLICY: Non-loopback `--bind` requires explicit TLS/HTTPS cert for Service Worker + push; VAPID push payloads contain strictly `{workspace_slug, gate_id, action_kind, opaque_prompt_id}` and zero raw secrets, source paths, or diffs.'
acceptance_criteria:
  - 'AC-2: Mobile PWA assets embed offline with zero CDNs, HTTPS requirement enforces cleanly when `--push` or non-loopback `--bind` runs, and encrypted VAPID P-256 payloads pass content-policy assertions.'
status: planned
subtasks:
  - subtask_ref: vapid-p256-push-encryptor-and-policy
    title: "Implement ~/.acdd/ui/ VAPID P-256 key generation/rotation, RFC 8291 payload encryption, and opaque-metadata content guard"
  - subtask_ref: mobile-pwa-deck-and-https-bind-guard
    title: "Build offline Mobile PWA Deck (folded single-line turn stream, <= 32 KiB bounded live tail, Tap-to-Answer cards), Service Worker, Portfolio switcher, and non-loopback TLS/HTTPS enforcement"
```

### task: ui-remote-e2e-and-operator-runbook

```yaml
task_ref: ui-remote-e2e-and-operator-runbook
target: "Wire state/, tray/, push/, client/gw.rs, web/{auth,pwa}/, TLS/HTTPS non-loopback --bind, and acdd-ui pair|session CLI into crates/acdd-ui/src/{lib.rs,main.rs,cli/,client/mod.rs,web/{mod.rs,server/},assets/mod.rs} (zero unused_public_api), add crates/acdd-ui/tests/remote_ui_matrix.rs, and update crates/acdd-ui/AGENTS.md, docs/reference/cli-acdd-ui.md, and docs/runbooks/operator-ui.md"
contract_revision: 2
depends_on:
  - wayland-ksni-tray-and-notifications
  - mobile-pwa-deck-and-vapid-web-push
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-ui/AGENTS.md
  - crates/acdd-ui/src/lib.rs
  - crates/acdd-ui/src/main.rs
  - crates/acdd-ui/src/cli/
  - crates/acdd-ui/src/client/mod.rs
  - crates/acdd-ui/src/web/mod.rs
  - crates/acdd-ui/src/web/server/
  - crates/acdd-ui/src/assets/mod.rs
  - crates/acdd-ui/tests/remote_ui_matrix.rs
  - docs/reference/cli-acdd-ui.md
  - docs/runbooks/operator-ui.md
invariants:
  - 'INV-UI-PAIRING-AND-ATTESTATION-SAFE: Integration matrices cover QR replay/expiry, `read` vs `approve` token scoping, remote diff confinement, opaque push payloads, and macOS build parity.'
acceptance_criteria:
  - 'AC-1, AC-2: All `remote_ui_matrix` tests and `acdd docs check` pass on both Linux and macOS.'
status: planned
subtasks:
  - subtask_ref: remote-ui-security-and-push-matrix
    title: "Author crates/acdd-ui/tests/remote_ui_matrix.rs covering L4 client, QR pairing, CSRF, remote diff, VAPID policy, and tray cfg"
  - subtask_ref: operator-ui-runbook
    title: "Author docs/runbooks/operator-ui.md covering Tailscale HTTPS setup, QR pairing, session revocation, VAPID push, and Wayland tray"
```

## Negative boundaries

- No OS Polkit D-Bus policy files or Polkit authentication agents (`acdd-ui` uses its own confirmation protocol).
- No raw secrets, source filenames, spec titles, or diff hunks inside outbound VAPID Web Push payloads.
- No unauthenticated non-loopback `--bind` or plaintext HTTP Service Worker/Web Push serving.
- No unconditional Linux-only `ksni` compilation breaking macOS workspace checks.

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: Covers L4/`gw.sock` client, custom peer-attestation protocol, 60s QR pairing, `~/.acdd/ui/` hashed session store & revocation, `#[cfg(target_os = "linux")]` `ksni` tray + macOS stub, Mobile PWA Deck, VAPID P-256 push with opaque metadata policy, tests, and operator runbook across 5 tasks in 3 waves (width 2).
- **Correctness**: Closes every P1 gap from Fable §4.8 (macOS `ksni` gating, own dialog vs Polkit, remote `/api/diff` scope + path policy + `--no-ext-diff` + caps, explicit `--bind` + TLS/HTTPS requirement, opaque Web Push metadata policy, `~/.acdd/ui/` permissions/rotation/revocation).
- **Coherence**: Extends `UI-001` cleanly in Wave 4 alongside `GW-002` with zero overlap against any upstream or sibling track.
