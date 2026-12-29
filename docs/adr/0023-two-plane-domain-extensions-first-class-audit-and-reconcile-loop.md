---
title: "ADR 0023: Two-Plane Domain Extensions, First-Class Audit Subsystem, and Reconcile Governance Loop"
doc_type: adr
status: accepted
date: 2026-12-28
---

# ADR 0023: Two-Plane Domain Extensions, First-Class Audit Subsystem, and `reconcile` Governance Loop

## Status

Accepted (`v0.10` extension, audit, and governance baseline; extends [ADR 0004](0004-domain-provider-spi-and-plugin-tools.md), [ADR 0015](0015-retrospective-memory-and-diff-aware-context.md), [ADR 0018](0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), and [ADR 0022](0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)).

## Context

`v0.10` decomposes ContextUnity ACDD into five UNIX binaries across six symmetric workspace crates, introduces the `Impulse` event bus with four Gate Optics (`Lens`, `Membrane`, `Resonator`, `Prism`), and reorganizes `acdd-code` into a 6-stage Optical Crystallography pipeline.

During exhaustive architectural, Git, JSON-contract, systems, and ERP anti-slop audits, three structural gaps emerged:

1. **Inconsistent modularity across auxiliary domains**: `code`, `lint`, `docs`, and `spec` mounted through `DomainProvider` (`ADR 0004`), whereas `roadmap`, `score`, `map`, `memory`, `cas` receipts, and codebase audits were either hardcoded into core crates or scattered across CLI/bridge files — preventing workflows from composing them uniformly as gate `checks:`, `context:` lenses, or `validate_config` validators.
2. **Ad-hoc audit tracking vs closed-loop quality enforcement**: Finding defects during manual reviews without a schema-validated, workflow-integrated audit ledger caused confirmed findings (missing DB indexes, WAL torn copies, unredacted debug logs, raw `json!` bags, anti-slop fallbacks) to evaporate across runs — while allowing builders to dump bugs ad-hoc during normal `build`/`review` risks breeding endless deferred-bug chains instead of clean architectural fixes.
3. **Unclear boundary between `reconcile`, `AGENTS.md`, `.acdd/lint/`, `audit/`, and `docs/memories/`**: Without a structured rule-gap and instruction-gap check at `reconcile`, missing or ambiguous instructions recurred across tasks while `docs/memories/` risked overlapping with active instructions or defect ledgers.

## Decision

### 1. Canonical Metaphor Map Across All Six Workspace Crates

Every crate and runtime seam follows one coherent architectural metaphor enforced by lint zones and invariants:

| Crate / Plane | Canonical Metaphor | Core Abstractions |
|---|---|---|
| `crates/acdd-core` | **Lawbook (`core_pure`) & Customs Border (`core_host`)** | Typed IDs/DTOs, `AcddError`/`ErrorCode`/`DiagCode`/`DiagnosticStatus`, `SchemaVersionRegistry`, `ConfigEpoch`, `acdd_core::spec`, `ConfinedDir`/`CanonicalPath`, `GitWorktree`, `LockRank`, `SiblingBinary`, and **`Styx` & `Charon`** (process lifecycle, signal handling, graceful drain/reload) |
| `crates/acdd` | **Control Tower** | Pure `Impulse` transition bus + 4 Gate Optics (**`Lens`** budgeted context/knapsack, **`Membrane`** scope/protected-path barrier, **`Resonator`** target-node proof & `CommandRunnerPort`/`TestExecutionObservation`, **`Prism`** `AttemptLedger` & `retry: failed_only`) + `StateStoreFactory` + `DomainProvider` extension host |
| `crates/acdd-code` | **6-Stage Optical Crystallography** | **`Formula`** (`models`/`semantic`/`lint_contract`) → **`Atom`** (`scanner`/`docs`/`languages`/`ast`) → **`Bond`** (`linker`) → **`Lattice`/`Epitaxy`** (`pipeline`/`store`, 100% SQLite behind `LatticeView`) → **`Spectrum`** (`spectrum/`, zero `rusqlite`/Tree-sitter/`std::fs`) → **`Spectrometer & Assay Bench`** (`reader/`, running `eval`/`edit_pulse` over `InMemoryLattice`) → **`Instrument Interface`** (`cli/`) |
| `crates/acdd-cas` | **Content-Addressed Vault** | Lock-free BLAKE3 + Zstd chunked stream store, pre-hash secret scrubber, `GateReceipt v1`, TTL `lease-dir` |
| `crates/acdd-gw` | **L4 Switchboard & Execution Broker** | Zero-SQLite `Noise_IK` transport, OS Keyring, `socketpair`/`SO_PEERCRED` attestation, Landlock/Seatbelt sandbox, companion services, dual-plane JSON metrics, `mem://*` bus |
| `crates/acdd-ui` | **Client-Only Operator Plane** | Zero-SQLite `ratatui` TUI, offline Web Live Gate Board, Architecture Map Canvas, Task Diff Viewer, L4 remote PWA/tray |

### 2. Three-Class Architecture, Unified `ExtensionManifest`, Config Contract, and Seven Gate Windows (`INV-THREE-CLASS-EXTENSIONS`)

Every capability in ContextUnity ACDD belongs to exactly one of three architectural classes, connected by a single uniform extension contract (`ExtensionManifest`) without ad-hoc special cases in the state machine:

1. **Class 1 — Core (`acdd-core` + `Prism` / `Impulse` / `Membrane` / `Resonator` / `Lens` / `Control Tower` / `ExtensionRegistry`)**:
   - Owns zero application-domain rules. Owns only mandatory kernel ports (`StateBackend`/`StateTx`, `StateNotifier`, `GitWorktree`, `CommandRunnerPort`, `Styx`/`Charon`, `LockRank`, `SiblingBinary`, `Clock`, `AcddEnv`, `ConfinedDir`), passive `ImpulseTap` observers (`TelemetryTap`, `OutboxTap`, `ExecutionEpisode`), the minimal root `acdd.yaml` envelope, and the gate graph/budget/verification machinery.
2. **Class 2 — Built-in Action & Adapter Layer (in-process inside `acdd`, zero IPC, organized into four clusters — full typed I/O schemas in [Three-Class Extensions & Config Architecture](../architecture/domain-extensions.md))**:
   - **2A Execution, Coordination & VCS Plane** *(binds directly to Class 1 `Prism`/`Impulse`/`StateTx`/`StateNotifier`/`GitWorktree`)*: `state` (`start..run`, `swarm`, `blackboard` wired into `Lens`/`Resonator`/`PostToolUse`, `tick`, `event`, `approve|reject`), `workflow` (`WorkflowDef`, `gate`/`gates:`/`workflow: <name>`, `pass: <gate_id> | workflow:<name>`), `vcs` (Git plumbing, `SavePolicy`, `snapshot` alias).
   - **2B Pure Knowledge & Policy Domains** *(mounts strictly via `ExtensionManifest` / `DomainProvider`, zero `StateTx` access)*: `spec` (`draft` alias, collections), `docs` (pure-FS Markdown, zero SQLite/Tree-sitter), `roadmap` (`[spec]`), `audit` (`[spec]`), `memory` (`[spec]`), `guard` (`Membrane` PDP + `guard.diff`).
   - **2C Federated Read & Discovery Facades** *(read-only, autonomous on FS, optionally enriched by Class 3 `code`/`gw`)*: `read` (`acdd_read`), `search` (`acdd_search` RRF over `SearchCapability`), `guide` (`acdd_guide` over `ExtensionManifest.guidance`).
   - **2D Host Shell, Ingress & Executor Adapters** *(zero domain logic)*: host shell (`init`, `validate`, `reload`, `tool`, `exec`), ingress adapters (`hooks` direct fast-path, `mcp` retiring `serve`, `plugin` for 6 IDEs), executor adapters (`shell`, `acp`).
3. **Class 3 — External Capability Layer (sibling binaries `acdd-{code,cas,gw,ui}` and external `acdd-domain-*`)**:
   - `code` (plus dependent `lint`, `score`, `map` inside `acdd-code`), `cas` (`acdd-cas`), `gw` (`acdd-gw`), `ui` (`acdd-ui`), and third-party `acdd-domain-*` executables/crates.
   - **Uniform `ExtensionManifest` Publication (`<bin> describe-manifest` -> `BinaryManifestBundle`)**: Every Class 2 and Class 3 extension publishes the exact same typed `ExtensionManifest` (`#[serde(deny_unknown_fields)]`: `domain_id`, `requires`, `config_schema: SchemaDef`, `core_bindings`, `predicates`, `context`, `checks`, `actions`, `executors`, `guidance`, `surface`, `embedded_specs`, `embedded_workflows` — zero `serde_json::Value` schema fields). Class 3 binaries expose `<bin> describe-manifest` emitting a typed `BinaryManifestBundle { schema_version: u32, binary_name: String, binary_version: String, extensions: Vec<ExtensionManifest> }` (`#[serde(deny_unknown_fields)]`), allowing multi-extension `acdd-code` (`[code, lint, map, score]`) and single-extension binaries (`acdd-cas`, `acdd-gw`, `acdd-ui`, `acdd-domain-*`) to share one wire contract.
   - **`ExecutableIdentity` Cache Lifecycle & Fail-Closed Probe**: `acdd` resolves symlinks first via `ExecutableIdentity` (`(canonical_path, size, mtime_ns)`), caches validated bundles by default under `UserData` (`~/.acdd/cache/manifests/<blake3>.json`, configurable to OS `UserCache` via `acdd.yaml`) keyed by `(host_acdd_version, manifest_schema_version, ExecutableIdentity)`, and feeds active `ExecutableIdentity` digests into `ConfigEpoch`. Single-domain CLI commands probe lazily for only the targeted binary; multi-domain commands (`acdd validate`, `acdd --help`, `acdd mcp` under `preset: full`) run cold-cache `<bin> describe-manifest` probes in parallel (`std::thread::scope`) so workspace rebuilds never stack sequential startup latency. Corrupt or unknown-field cache entries evict immediately and trigger a bounded `<bin> describe-manifest` probe via `SiblingBinary` (`<= 2 s` timeout, `256 KiB` cap, `AcddEnv`-scrubbed, `ShutdownToken`-governed); non-zero exit, timeout, invalid JSON, or version skew fails closed (`SchemaVersionSkew` / `CodeProviderVersionSkew` / `SiblingBinaryMissing`) without caching failed output. `acdd hook ...` takes a direct minimal entrypoint without assembling unrelated CLI/MCP trees.

#### Extension Config Contract (`INV-EXTENSION-CONFIG-INVERSION` & Binary-Gated Config)

Configuration flows from the three classes rather than flattening every subsystem into root `acdd.yaml` keys or `specs:` + `roadmap: true/false` flags (full specification in [Three-Class Extensions & Config Architecture](../architecture/domain-extensions.md)):

- **Class 1 root envelope only**: `version: 2` (`u32`, retiring `adapter_version`), `debug` (`bool`, retiring `DEBUG`), `workspaces` (retiring `linked_workspaces`), `ignore` (unifying `ignore` + `excluded_directory_names` + `excluded_file_names`), `sensitive`, `response`, and optional `preset` macro. Flat `modules:` toggles and `specs.history` + 13-item `ignore:` bridges retire completely (additive extension blocks land in `STATE-002`, where the loader immediately rejects simultaneous presence of a legacy flat key and its corresponding `<ext>:` block for the same domain in one file with `ErrorCode::ConfigInvalid` to keep `ConfigEpoch` unambiguous; atomic `version: 2` cutover and `version: 1` rejection land in `STATE-005` with zero permanent dual-schema drift).
- **Class 2 own namespaces**: `spec:` (`dirs`, `collections`), `docs:` (`roots`), `roadmap:` (owning `collections`, `archive_dirs`, `badges`, `group_by`, `color`), `audit:` (`path`, `archive_dir`, `workflow`, `require_lint_guard`), `workflow:` (`dirs`, `default`), `state:` (`store` URI / `ACDD_STATE_STORE_URL`, `retain_traces`, `claim_ttl_seconds`, `snapshot`), `vcs:`, `guard:`, `memory:` (`path`, `retro_path`), plus adapter blocks `hooks:`, `acp:`, `plugin:`.
- **Class 3 binary-gated activation & `preset:` semantics (no binary -> no config keys)**: Each Class 3 extension mounts via `<ext>: true` or `<ext>: { enabled?: bool, path?: "...", ...own_keys }` (`code:` including `roots`, `frameworks_dirs`, `file_roles`, `limits`, `owners`, `aliases`; `lint:` `dirs`; `score:`; `map:`; `cas:`; `gw:`; `ui:`; `<ext>:`). `preset: full | code | spec | state | minimal` expresses default activation intent: Class 2 extensions in the preset activate unconditionally, while Class 3 sibling binaries in `preset: full` or `preset: code` auto-activate when discovered via `SiblingBinary` (preserving single-binary minimal `acdd` installs). By contrast, explicitly writing `<ext>: true` / `<ext>: { ... }` in `acdd.yaml` or listing `<ext>` in workflow `extensions.required` is a hard requirement that fails closed with `ErrorCode::SiblingBinaryMissing` when the binary is absent or `ErrorCode::ExtensionNotEnabled` when disabled.
- **`metrics` as an `Impulse` bus binding**: `metrics` is not a standalone domain. Class 1 `Impulse` + `TelemetryTap` define the telemetry bus; Class 2 (`state`) and Class 3 (`code`, `cas`) publish confined JSON snapshots (`.acdd/{state,codemap}-metrics.json`), while `gw.metrics` / `gw.otlp` (Class 3) grants external Prometheus/OTLP export permission strictly when `gw` is enabled.
- **Five permitted Core Bindings for Class 2 & 3**: (1) `inherits_core_policy` (inheriting `ignore`, `sensitive`, `workspaces`, `response` without ever weakening `sensitive`), (2) `Impulse` / telemetry bus subscriptions, (3) `Membrane` guard predicates, (4) **four-tier typed `ExtensionManifest.storage` (`StorageScope::{RepoTracked, RepoRuntime, UserData, UserCache}`)** — declaring every tracked config path (target `v0.10` `version: 2` layout: `.acdd/code/{lint,frameworks}`, `.acdd/workflows/`, `.acdd/specs/`, `.acdd/hooks.yaml`; `.acdd/lint/` remains transitional until `STATE-005`), gitignored repo runtime files (`.acdd/state.sqlite*`, `.acdd/code-map.sqlite*`, `.acdd/overlays/`, `.acdd/run/`, `.acdd/waiters/`, `.acdd/*-{metrics,snapshot}.json`), persistent user-global host data (`~/.acdd/{cas,workspaces.yaml,gw.yaml,gw.sock,ui,cache/manifests}` — hidden from sandboxes per [ADR 0013](0013-workspace-topology-transport-security-and-anti-impersonation.md)), and disposable OS user cache (`$XDG_CACHE_HOME/acdd/` / `~/Library/Caches/acdd/`, configurable for caches), and (5) `requires: Vec<DomainId>` dependency DAG (`lint -> [code]`, `score -> [code, lint]`, `map -> [code]`, `audit`/`roadmap`/`memory` -> `[spec]`). Two extensions claiming overlapping collection paths, storage slots, or CLI/MCP namespaces fail closed (`CONFIG_COLLECTION_OVERLAP` / `WorkflowSchemaInvalid`).

#### Seven Gate & Workflow Extension Windows (`GateDef` Constructor)

`GateDef` keeps Class 1 structural graph mechanics fixed (`id`, `mode`, `gates`, `swarm`, `max_concurrency`, `pass`, `fail`, `on_exhausted`, `max_attempts`, `independent_from`, `need`, `scope`, `allow_protected_paths`, `save`, `proof`) and exposes **seven typed extension windows** into which any enabled Class 2 or Class 3 extension mounts its published `<ext>.<name>` capabilities:

1. **`when:` (`PredicateCapability`, owned by `Prism`)** — pure, deterministic, side-effect-free read-only `bool` predicates (`<= 50 ms`, zero writes/network, `SchemaDef`-validated args; `vcs.has_changes`, `audit.has_open_assigned`, `code.has_delta`).
2. **`context:` (`ContextCapability`, owned by `Lens`)** — read-only, `req.max_bytes`-bounded context lenses with explicit packing `priority_tier` (`1..=6`), `ContextScopeMode`, and `supports_collection_context` (retiring hardcoded `domain == "docs"` checks; `code.file_map`, `audit.relevant_findings`, `docs.invariants`, `memory.relevant`).
3. **`checks:` (`CheckCapability`, owned by `Resonator`)** — read-only live freshness-salted verifiers (`Passed { summary, execution_digest_salt } | Failed { summary, diagnostics }`, zero `NotApplicable` fallback; `lint.lint`, `code.seam`, `audit.closure`, `docs.links`, `spec.validate`).
4. **`call:` (`ActionCapability`, owned by `Control Tower`)** — scalar `call: <ext>.<action>` or ordered list `call: [...]` normalizing into `GateDef.calls: Vec<CallRef>`, executed sequentially under per-index idempotency key `"{run_id}/{node_id}/{claim_rev}/{call_idx}:{domain}.{action}"`, typed by `side_effect: ActionSideEffect::{ReadOnly, Mutating, Closure}`, `closure_paths: Vec<String>` (required non-empty iff `Closure`), and `supports_result_lookup: bool` (`vcs.deliver_commit`, `vcs.rebase_ff`, `audit.close_verified`, `spec.archive`, `cas.seal_receipt`).
5. **`executor:` (`ExecutorCapability`, owned by `Control Tower` + `Membrane`)** — `GateDef.executor: Option<ExecutorRef>` running strictly under `Membrane` `ScopeBarrierPolicy` and emitting typed `ExecutionOutcome` + optional `GateReceipt v1` (`shell.run` default when `command:` is set, `acp.run`, `gw.dispatch_remote`).
6. **`guidance:` (`GuidanceFragment`, owned by `Lens`)** — static UTF-8 Markdown criteria blocks published in `ExtensionManifest` (`audit.playbook`, `code.hygiene_checklist`).
7. **Surface, Aliases, Output Modes, Timeouts, Search & Templates (`ExtensionSurface`, `OutputDetail`, `SearchCapability`, `embedded_specs` / `embedded_workflows`, owned by `ExtensionRegistry`)** — single `DomainCommandDef` constructor (`args_schema: SchemaDef`, `output_schema: SchemaDef`, `output_modes: OutputDetail::{Full, Compact, Quiet}` exposed uniformly as `--detail full|compact|quiet` / `-q`, `default_timeout_secs: Option<u64>` overridable per extension/command via typed `<ext>.timeouts` config and enforced at the `ExtensionRegistry` dispatch boundary with zero unconfigurable hardcoded budgets, `aliases: Vec<CommandAlias>` e.g. `TopLevel("draft" | "snapshot" | "lint" | "up")` checked fail-closed for collisions against reserved host commands and sibling extensions, `SurfaceExposure::{CliOnly, CliAndMcp { tool_name?, read_only }}`) auto-mounting CLI `acdd <ext> [subcommand]`, top-level aliases, and optional MCP tools (`<ext>_<name>`), with a strict `stdout`/`stderr` contract (`stdout` carries only structured Markdown/JSON output; `stderr` carries errors/diagnostics and single JSON `ErrorEnvelope` via `render_cli_error` when `--format json` is active; `Quiet` / `-q` emits `0` bytes on `exit 0` and emits only failing diagnostics on `exit != 0`), typed **`SearchCapability { scope, supports_cross_refs }`** returning unified `Vec<SearchHit>` for federated Class 2 `acdd search` RRF aggregation (`docs` provides pure-FS `scope: "docs"`; optional Class 3 `code` reads `docs:` (`roots`) to enrich `doc <-> symbol` cross-edges and FTS5 in `code-map.sqlite`), plus bundled spec/workflow catalogs.

Workflows declare `extensions: { required: [...], optional: [...] }` (replacing ad-hoc `modules:`). `acdd validate` checks fail-closed that every required extension and transitive `requires` dependency is enabled (`ErrorCode::ExtensionNotEnabled` / `ErrorCode::SiblingBinaryMissing`), every gate binding resolves in the active `ExtensionManifest` (`ErrorCode::DomainCapabilityUnavailable`), parameters satisfy `input_schema: SchemaDef`, collection/surface claims do not collide (`ErrorCode::ConfigCollectionOverlap` / `ErrorCode::WorkflowSchemaInvalid`), and `Closure`-class actions appear only on gates whose `allowed_scope` covers `action.closure_paths`.

#### Composable, Non-Terminal `handoff` Closure Scope (`SavePolicy::Handoff.allowed_scope`) & Workflow Chaining

`SavePolicy::Handoff` is a **composable persistence/closure operation, NOT workflow termination**: it may appear on any gate in the graph, while run termination is governed strictly by graph completion (`pass: None`). Structural gate composition in `Prism` stays uniform across three gate forms — a single leaf gate, a nested `gates:` / `swarm:` container, or a nested `workflow: <name>` node (whose call-stack nesting limit is declared explicitly on the gate's `limits.max_depth` / `WorkflowDef.limits`) — and `pass:` accepts either a sibling gate (`pass: <gate_id>`, including looping back to an earlier gate under gate/workflow `limits`) or a tail-call workflow target (`pass: workflow:<workflow_name>`, closing the current run and launching the next without growing the call stack). `SavePolicy::Handoff` never hardcodes domain flags such as `close_audits: true`. Instead, `handoff` declares a generic **`allowed_scope: Vec<String>`** (for example `["docs/specs/audit/**", "docs/specs/**/archive/**"]`; gitignored `docs/memories/.retro/` never mutates Git `TreeOid`): under `immutable: true`, `Closure` actions execute inside `Membrane` confined to `action.closure_paths ∩ handoff.allowed_scope`, and `diff_tree_paths(T_accepted, T_handoff)` over candidate-included tracked paths verifies that every changed, added, or deleted path matches `CompiledGlobSet(handoff.allowed_scope)` (`ErrorCode::TaskCandidateMismatch` on any outside drift). Before executing a `Closure` `call: [...]` chain, the engine snapshots/binds `T_accepted` and rolls back every modified or created path inside `handoff.allowed_scope` to `T_accepted` (via `GitWorktree` / `ConfinedDir`) if any mid-chain action fails before commit finalization, keeping `handoff` retries strictly idempotent.

| Class | Extension / Adapter | `requires` | Primary Published Capabilities |
|---|---|---|---|
| **Class 2 — Built-in Domains** *(in-process in `acdd`)* | `vcs` | `[]` | `acdd snapshot`, `vcs.has_changes`, `vcs.deliver_commit`, `vcs.rebase_ff`, `vcs.commit_handoff` |
| | `state` | `[]` | `start\|status\|list\|show\|context\|next\|claim\|verify\|submit\|extend-scope\|reopen\|sync\|subtask\|clear\|run`, `swarm`, `blackboard` (`acdd_blackboard`), `tick`, `event`, `approve\|reject`, `state:` config |
| | `spec` | `[]` | `acdd draft`, `spec.validate`, `spec.archive`, collection schemas (`spec:`), `SearchCapability("specs")` |
| | `docs` | `[]` | `acdd docs` (`get_doc`), `docs.links`, `docs.specs`, `docs.invariants`, `paths.*`, `documentation.yaml`, pure-FS `SearchCapability("docs")` |
| | `read` | `[]` | `acdd read` (`acdd_read`): pure-FS `lines`/`delta`/`search` under `Membrane` `sensitive`, optionally enriched by Class 3 `code` (`selector`/`outline`/`pre_edit_shield`) |
| | `search` | `[]` | Federated Class 2 `acdd search` (`acdd_search`) RRF router across all active `SearchCapability` providers |
| | `roadmap` | `[spec]` | `roadmap.dag_clean`, `roadmap.scope_disjoint`, `roadmap.dependents`, `archive_dirs` |
| | `audit` | `[spec]` | Embedded `audit.yaml` spec & workflow, `audit.has_open_assigned`, `audit.relevant_findings`, `audit.closure`, `audit.close_verified`, `audit.lint_guards_valid` |
| | `workflow` | `[]` | Workflow registry (`workflow:`), nested `workflow: <name>` gate / `pass: workflow:<name>` chaining, `base`/`code`/`hotfix`/`release` embedded workflows |
| | `guard` | `[]` | `guard.diff`, `guard.pdp`, `Membrane` taint/sandbox rules (`SEC-001` / `STATE-002`) |
| | `memory` | `[spec]` | `memory.evidence`, `memory.relevant`, `memory_optimize.yaml`, `retrospective.yaml` |
| **Class 2 — Host Commands & Adapters** *(in-process in `acdd`)* | `init`, `validate`, `guide`, `reload`, `tool`, `exec`, `hooks`, `mcp`, `plugin`, `acp`, `shell` | `[]` | Control-plane bootstrap/validation/help (`acdd_guide`)/`Styx` reload/dynamic tool dispatch/worktree exec; IDE `hook` direct entrypoint, stdio `acdd mcp` (retiring `serve`), 6-IDE `plugin`, `acp.run` & `shell.run` `ExecutorCapability` |
| **Class 3 — External Binaries** *(via `describe-manifest` + `ExecutableIdentity` cache)* | `code` (`acdd-code`) | `[]` | `code.has_delta`, `code.seam`, `code.signature_scope`, `code.claims`, `code.diff_bounds`, `code.symbols`, `code.tests`, `code.external_callers`, `code.review_signals`, `code:` config |
| | `lint` (`acdd-code`) | `[code]` | `lint.lint`, `lint.edit_pulse`, `lint:` config (`lint_dirs`) |
| | `score` (`acdd-code`) | `[code, lint]` | `score.gate`, `score.delta`, `score.suggest_rules`, `debloat.yaml` |
| | `map` (`acdd-code`) | `[code]` | `map.blast_radius`, `map.export` (JSON/GraphML) |
| | `cas` (`acdd-cas`) | `[]` | `cas.receipt_sealed`, `cas.seal_receipt`, `cas.tail_log`, `cas:` config |
| | `gw` (`acdd-gw`) | `[]` | `gw.dispatch_remote`, `gw.metrics` / `gw.otlp` (`Impulse` export), `mem://*`, `gw:` config |
| | `ui` (`acdd-ui`) | `[]` | `acdd ui` / TUI / Web / Tray surface, `ui:` config |

#### Mandatory Crate `AGENTS.md` Co-Evolution (`INV-CRATE-AGENTS-COEVOLUTION`)

Whenever a specification introduces, splits, folds, or refactors a crate's architecture or extension surface, that specification includes the owning crate's `AGENTS.md` (`crates/acdd-{core,code,cas,gw,ui}/AGENTS.md`, `crates/acdd/AGENTS.md`, transitional `crates/acdd-state/AGENTS.md`, `src/AGENTS.md`) inside its admitted `scope:` and rewrites it to match the live crate metaphor and ADR 0023 invariants.

### 3. First-Class Audit Subsystem (`INV-AUDIT-FIRST-CLASS-CLOSED-LOOP`)

- **Canonical location & archive**: Audit scopes live under `docs/specs/audit/` (`AUD-NNN-*.md`, `roadmap: false`) with native archival to `docs/specs/audit/archive/` once all findings are `completed` or `cancelled`.
- **Intentional runs only**: `docs/specs/audit/` is populated strictly through dedicated `audit` workflow runs (`.acdd/workflows/audit.yaml` — manual or scheduled via `acdd tick`), **never** by builders or reviewers dumping out-of-scope bugs during ordinary `build`/`review` gates.
- **Schema & mandatory `lint_guard` (`.acdd/specs/audit.yaml`)**: Every `### finding:` declares `finding_id`, `category`, `severity`, `discovered_at`, `affected_paths`, exact `locations`, `summary`, `remediation`, optional `owner_spec`/`owner_task` (omitted = unassigned `status: planned` backlog; present = `status: active` assigned finding), optional `verified_in`, and a **mandatory `lint_guard`**:
  - `kind: rule` + `rules: [...]`: backed by active `.acdd/lint/` rules/ratchets.
  - `kind: planned_rule`: backed by a rule scheduled in the owning `v0.10` spec.
  - `kind: not_lintable`: explicit technical justification why static lint cannot enforce it plus the test guard that replaces it.
- **Closed workflow integration**:
  - `blueprint_synthesis.synthesize` receives `audit.relevant_findings` (matching `owner_spec == <spec>` or `affected_paths ∩ scope`).
  - `integration_review` runs fail-closed `audit.closure` verifying that every `status: active` finding assigned to `<spec>` is verified fixed, passes its `lint_guard.rules` at `0` violations, and transitions to `status: completed` with `verified_in` before `handoff`.
- **Architectural & Anti-Slop Playbook**: `skills/acdd/references/architectural-audit.md` codifies the 6 defect classes (green-CI DB/scale traps, domain/accounting honesty, contracts/typing/errors, security/confinement/limits, concurrency/lifecycle/platform, UI/AI parity) consumed by `.acdd/workflows/audit.yaml`.

### 4. Structured Governance Feedback Loop (`INV-RECONCILE-RULE-AND-INSTRUCTION-LOOP`)

Four distinct knowledge surfaces stay strictly non-overlapping:

| Surface | Role | What Belongs Here |
|---|---|---|
| **Instructions** (`AGENTS.md`, crate `AGENTS.md`, `skills/`, `guidance`) | Active imperative rules | Concise current commands, boundaries, and procedures — zero historical essays |
| **Lint** (`.acdd/lint/`) | Executable structural checks | Zero-token AST, dependency, type-contract, and doc-integrity enforcement |
| **Audit** (`docs/specs/audit/`) | Active defect ledger | Code-grounded findings with `lint_guard` awaiting remediation and `audit.closure` |
| **Memories** (`docs/memories/` + `.retro/`) | Cross-run empirical evidence | Why a workaround/rule exists, non-obvious OS/tool traps, and `.retro/` run metrics feeding graduation to lint/instructions and pruning via `memory_optimize` |

At every milestone, **verified repository edits** and **terminal closure bookkeeping** split cleanly between two non-overlapping gates:

1. **`reconcile` (before `run_tests` & `integration_review`) — Verified Rule, Instruction & Doc Evolution**:
   - **Executable Rule-Gap Check**: For each defect class that caused task rejections or rework, add or tighten an `.acdd/lint/` rule (with eval fixtures) or record why it is `not_lintable`.
   - **Instruction & Guidance Sufficiency Check**: Explicitly evaluate whether existing `AGENTS.md`, crate `AGENTS.md`, `skills/`, and `ClaimResp.guidance` allowed clean attempt-1 execution, patching missing/ambiguous/noisy instructions inside `reconcile`'s admitted scope (`paths.instructions`, `skills/**`, `docs/`) — and promoting only domain-agnostic audit lessons into `skills/acdd/references/architectural-audit.md`.
   - Because `reconcile` runs ahead of `run_tests` and `integration_review`, every new lint rule, doc update, and instruction edit is verified before the immutable terminal tree is sealed.
2. **`handoff` (after `integration_review`) — Terminal Closure Bookkeeping Commit (`save: { handoff: { immutable: true, allowed_scope: [...] } }`)**:
   - Owns all post-review terminal bookkeeping inside its declared `allowed_scope` (verifying bit-for-bit `TreeOid` immutability on every file outside `allowed_scope`): executing bound `Closure`-class actions (`audit.close_verified` flipping `integration_review`-verified findings in `docs/specs/audit/AUD-*.md` to `status: completed` with `verified_in` and archiving fully closed audit specs to `docs/specs/audit/archive/`, `spec.archive` archiving the completed specification + writing its closure receipt, `.retro/` retrospective synthesis), and finalizing the VCS delivery commit (`archive`, `prune`, `repack: by_task`).

## Consequences

- `acdd` core stays domain-agnostic while Class 2 built-in domains/adapters and Class 3 sibling/external binaries compose identically through `ExtensionManifest` and the seven gate windows.
- `acdd.yaml` exposes config keys strictly for enabled extensions/binaries, retiring `modules:` toggles and `specs.history` workarounds.
- Audits graduate from one-off Markdown notes into a schema-validated, lint-backed, automatically closed engineering loop.
- `reconcile` turns every completed milestone into compounding rule and instruction quality instead of letting operational lessons vanish or bloat `docs/memories/`.
