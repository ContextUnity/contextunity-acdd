---
title: "Three-Class Extension Architecture, Config Contract, and Gate Extension Windows"
doc_type: architecture
---

# Three-Class Extension Architecture, Config Contract, and Gate Extension Windows

ContextUnity ACDD separates the domain-agnostic control plane from built-in actions, I/O adapters, and external binary capabilities through a **three-class architecture** and a single typed **`ExtensionManifest`** contract governed by [ADR 0004](../adr/0004-domain-provider-spi-and-plugin-tools.md) and [ADR 0023](../adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md).

## 1. Three Architectural Classes

| Class | Role & Process Boundary | Concrete Components |
|---|---|---|
| **Class 1 — Core** | Domain-agnostic kernel (`acdd-core` + `Prism` / `Impulse` / `Membrane` / `Resonator` / `Lens` / `Control Tower` / `ExtensionRegistry`). Owns zero business-domain rules. | Kernel ports (`StateBackend`/`StateTx`, `StateNotifier`, `GitWorktree`, `CommandRunnerPort`, `Styx`/`Charon`, `LockRank`, `SiblingBinary`, `Clock`, `AcddEnv`, `ConfinedDir`), `ImpulseTap` observers (`TelemetryTap`, `OutboxTap`), root `acdd.yaml` envelope, and gate graph mechanics. |
| **Class 2 — Built-in Action & Adapter Layer** | In-process inside `acdd` (zero IPC), organized into **four orthogonal clusters** by contract and Core seam (Section 1.1). | **2A Execution/Coordination/VCS** (`state` + `swarm` + `blackboard` + `tick`, `workflow`, `vcs`)<br>**2B Pure `ExtensionManifest` Domains** (`spec`, `docs`, `roadmap`, `audit`, `memory`, `guard`)<br>**2C Federated Read Facades** (`read`, `search`, `guide`)<br>**2D Host Shell, Ingress & Executor Adapters** (`init`/`validate`/`reload`/`tool`/`exec`; `hooks`/`mcp`/`plugin`; `shell`/`acp`) |
| **Class 3 — External Capability Layer** | Sibling UNIX binaries (`acdd-{code,cas,gw,ui}`) and third-party `acdd-domain-*` executables/crates. Discovered via `SiblingBinary` + `describe-manifest`. | `code` (plus dependent `lint`, `score`, `map` inside `acdd-code`), `cas` (`acdd-cas`), `gw` (`acdd-gw`), `ui` (`acdd-ui`), and external `acdd-domain-*` providers. |

Workflows never branch on whether a capability runs in-process (Class 2) or across a sibling binary boundary (Class 3): both publish the exact same `ExtensionManifest` contract.

### 1.1 Class 2 Four-Cluster Decomposition (Inputs, Outputs & Core Seams)

- **Cluster 2A — Execution, Coordination & VCS Plane** *(binds directly to Class 1 `Prism`, `Impulse`, `Membrane`, `Resonator`, `Lens`, `StateTx`, `StateNotifier`, `GitWorktree`)*:
  - **`state`** (`start..run`, `swarm`, `blackboard`, `tick`, `event`, `approve|reject`; config `state:`): executes graph transitions, reactive queues, and intra-run coordination. `blackboard` accepts typed `post` (`topic: draft|notes|findings|blockers|decisions|deferred`, `recipient: BlackboardRecipient`, structured payload), `read`, and `wait` (`StateNotifier`), returning `BlackboardPage` and wiring into **three live gate seams**: `Lens` (`ClaimResp` budget injection), `Resonator` (`reject` `blackboard_message_id` and non-self `approved_max_net_loc` decisions), and `PostToolUse` (`@mention` 1-RTT piggyback).
  - **`workflow`** (config `workflow:`): compiles `.acdd/workflows/*.yaml` into `ResolvedWorkflow` across three gate forms (`leaf`, `gates:`/`swarm:`, nested `workflow: <name>` with explicit `limits.max_depth`) and `pass: <gate_id> | workflow:<name>`, validating all extension bindings fail-closed.
  - **`vcs`** (config `vcs:`): owns Git plumbing (`TreeOid`, `Acdd-Claim` / `Acdd-Integrated`, `allowed_scope` rollback on failed `Closure`), exposes `when:` (`vcs.has_changes`), `call:` (`vcs.deliver_commit`, `vcs.rebase_ff`, `vcs.commit_handoff`), and publishes `snapshot` via `ExtensionSurface` (`aliases: [TopLevel("snapshot")]`).
- **Cluster 2B — Pure Knowledge & Policy Domains** *(mounts strictly via `ExtensionManifest` / `DomainProvider` with zero direct `StateTx` access)*:
  - **`spec`** (`spec:`): validates collections, publishes `draft` (`DraftReq -> DraftResp`, `aliases: [TopLevel("draft")]`), `checks:` (`spec.validate`), `call:` `Closure` (`spec.archive`), and `SearchCapability("specs")`.
  - **`docs`** (`docs:`): pure-FS Markdown links/walk/invariants (zero SQLite/Tree-sitter), `docs` / `get_doc`, `checks:` (`docs.links`, `docs.specs`), `context:` (`docs.invariants`, `paths.*`), and `SearchCapability("docs")`.
  - **`roadmap`** (`roadmap:`, `requires: [spec]`): live wave DAG + `archive_dirs`, `checks:` (`roadmap.dag_clean`, `roadmap.scope_disjoint`), `context:` (`roadmap.dependents`).
  - **`audit`** (`audit:`, `requires: [spec]`): embedded `audit.yaml` spec & workflow, `context:` (`audit.relevant_findings`), `checks:` (`audit.closure`, `audit.lint_guards_valid`), `call:` `Closure` (`audit.close_verified`).
  - **`memory`** (`memory:`, `requires: [spec]`): `docs/memories/` & `.retro/`, `context:` (`memory.relevant`), `checks:` (`memory.evidence`), embedded `memory_optimize.yaml`.
  - **`guard`** (`guard:`): registers taint/sandbox PDP rules on `Membrane` and `checks:` (`guard.diff`).
- **Cluster 2C — Federated Read & Discovery Facades** *(read-only; autonomous on pure FS, automatically enriched when Class 3 `code` / `gw` is active)*:
  - **`read`** (`acdd read` / `acdd_read`): `{ path|selector, mode: lines|outline|delta|search, max_bytes } -> ReadResp` under `Membrane` `sensitive` and `response:`; delegates `selector`/`outline`/`pre_edit_shield` enrichment to Class 3 `code` when enabled.
  - **`search`** (`acdd search` / `acdd_search`): `{ query, scope?, limit } -> Vec<SearchHit>` via deterministic RRF fusion across all active `SearchCapability` providers (2B + Class 3) with `linked_refs`.
  - **`guide`** (`acdd guide` / `acdd_guide`): `{ topic? }` merging Class 1 core topics with `ExtensionManifest.guidance` fragments from active extensions.
- **Cluster 2D — Host Shell, Ingress & Executor Adapters** *(zero domain logic — bridges external world to Classes 1, 2A–2C, and 3)*:
  - **Host shell**: `init` (scaffolds `acdd.yaml` + `.gitignore` from `ExtensionManifest.storage`), `validate` (fail-closed registry, config, storage, DAG, spec & 7-window validator), `reload` (`Styx`/`Charon` + `ConfigEpoch` & manifest cache refresh), `tool` (universal `ExtensionSurface` command runner), `exec` (confined worktree command runner).
  - **Ingress adapters**: `hooks` (direct fast-path `PreToolUse`/`PostToolUse`), `mcp` (`acdd mcp`, retiring `serve`, stdio `ExtensionSurface` projection), `plugin` (`acdd plugin export|install` for 6 IDEs).
  - **Executor adapters (`executor:` window under `Membrane`)**: `shell` (`CommandRunnerPort -> TestExecutionObservation`), `acp` (Zed ACP stdio client -> `GateReceipt v1`).

## 2. Unified Composable Contract Schemas (`acdd-core::ports::capabilities`)

Every Class 2B and Class 3 extension publishes one typed `ExtensionManifest` (`#[serde(deny_unknown_fields)]`, zero `serde_json::Value` schema fields). All schemas interlock end-to-end without ad-hoc CLI shims or untyped RPC bags:

```rust
pub struct BinaryManifestBundle {
    pub schema_version: u32,
    pub binary_name: String,
    pub binary_version: String,
    pub extensions: Vec<ExtensionManifest>,
}

pub struct ExtensionManifest {
    pub domain_id: DomainId,                  // ^[a-z0-9][a-z0-9_-]{0,63}$
    pub requires: Vec<DomainId>,              // acyclic DAG checked fail-closed at startup
    pub config_schema: SchemaDef,             // validates <ext>: block in acdd.yaml
    pub storage: Vec<StorageSlot>,            // RepoTracked | RepoRuntime | UserData | UserCache
    pub core_bindings: CoreBindings,          // inherits_core_policy, Impulse, metrics, Membrane
    pub predicates: Vec<PredicateCapability>, // Gate window 1: when: (pure bool, <= 50 ms)
    pub context: Vec<ContextCapability>,      // Gate window 2: context: (Lens tier 1..=6)
    pub checks: Vec<CheckCapability>,         // Gate window 3: checks: (Resonator Passed|Failed)
    pub actions: Vec<ActionCapability>,       // Gate window 4: call: (ReadOnly|Mutating|Closure)
    pub executors: Vec<ExecutorCapability>,   // Gate window 5: executor: (under Membrane)
    pub guidance: Vec<GuidanceFragment>,      // Gate window 6: guidance: + `acdd guide`
    pub search: Vec<SearchCapability>,        // Cluster 2C `search`: scope -> Vec<SearchHit>
    pub surface: ExtensionSurface,            // Gate window 7: CLI + aliases + optional MCP
    pub embedded_specs: Vec<EmbeddedSpecRef>,
    pub embedded_workflows: Vec<EmbeddedWorkflowRef>,
}

pub struct StorageSlot {
    pub id: String,
    pub kind: StorageKind,                    // File | Dir
    pub scope: StorageScope,                  // RepoTracked | RepoRuntime | UserData | UserCache
    pub default_path: String,
    pub config_override_key: Option<String>,
}

pub struct ExtensionSurface {
    pub commands: Vec<DomainCommandDef>,      // canonical `acdd <domain> <name>`
}

pub struct DomainCommandDef {
    pub name: String,
    pub description: String,
    pub args_schema: SchemaDef,               // strict deny_unknown_fields input
    pub output_schema: SchemaDef,             // strict typed output DTO
    pub aliases: Vec<CommandAlias>,           // e.g. TopLevel("draft" | "snapshot" | "lint" | "up")
    pub exposure: SurfaceExposure,            // CliOnly | CliAndMcp { tool_name?, read_only }
}
```

- **Declarative Commands & Top-Level Aliases (Zero Hardcoded CLI Shims)**: No extension command (`draft`, `snapshot`, `build`, `lint`, `score`, `query`, `ast`, `up`) is hardcoded as a special case in the host CLI. Each extension declares its canonical `acdd <domain> <name>` command plus optional `aliases: [TopLevel("<alias>")]` in `DomainCommandDef`. `ExtensionRegistry` validates global uniqueness of every `alias`, `tool_name`, and `StorageSlot` path against reserved host commands (`init`, `validate`, `guide`, `reload`, `tool`, `exec`, `hook`, `mcp`, `plugin`, `help`) and across all enabled extensions fail-closed (`ErrorCode::WorkflowSchemaInvalid` / `ErrorCode::ConfigCollectionOverlap`).

### Class 3 Discovery (`<bin> describe-manifest` -> `BinaryManifestBundle` + `ExecutableIdentity` Cache)

- Each Class 3 binary (`acdd-code`, `acdd-cas`, `acdd-gw`, `acdd-ui`, `acdd-domain-*`) implements `<bin> describe-manifest` emitting a typed `BinaryManifestBundle { schema_version: u32, binary_name: String, binary_version: String, extensions: Vec<ExtensionManifest> }` (`#[serde(deny_unknown_fields)]`). Single-domain binaries emit a 1-element `extensions` vector; `acdd-code` publishes `[code, lint, map, score]` from one binary.
- `ExecutableIdentity` (`(canonical_path, size, mtime_ns)`) canonicalizes symlinks before key construction, so symlink retargeting or binary upgrades invalidate cached bundles immediately. `acdd` stores validated bundles by default under `UserData` (`~/.acdd/cache/manifests/<blake3>.json`, configurable to OS `UserCache` via `acdd.yaml`) keyed by `(host_acdd_version, manifest_schema_version, ExecutableIdentity)` and folds active `ExecutableIdentity` digests into `ConfigEpoch`.
- Corrupt, truncated, or unknown-field cache files evict immediately and trigger a bounded `<bin> describe-manifest` probe via `SiblingBinary` (`<= 2 s` timeout, `256 KiB` stdout cap, `AcddEnv`-scrubbed, `ShutdownToken`-governed). Single-domain CLI commands probe lazily for only the targeted binary; multi-domain commands (`acdd validate`, `acdd --help`, `acdd mcp` under `preset: full`) probe cold-cache misses in parallel (`std::thread::scope`) so rebuilding all workspace binaries never stacks sequential probe latency. Non-zero exit, timeout, invalid JSON, or version skew (`binary_version != host_acdd_version` on first-party workspace binaries or unsupported `schema_version`) fails closed with `ErrorCode::SchemaVersionSkew`, `ErrorCode::CodeProviderVersionSkew`, or `ErrorCode::SiblingBinaryMissing` and never caches failed output.
- `acdd hook ...` executes through a dedicated minimal entrypoint without assembling full CLI/MCP surface trees for unrelated extensions.

## 3. Complete `acdd.yaml` Configuration Contract

Configuration obeys **Extension-Owned Configuration Inversion (`INV-EXTENSION-CONFIG-INVERSION`)** and **Binary-Gated Config Activation** (no binary -> no config keys):

### 3.1 Class 1 Root Envelope (`acdd-core`)

`acdd-core` defines strictly workspace-global envelope keys:

| Key | Purpose | Replaces Legacy Keys |
|---|---|---|
| `version` | Typed config schema version (`u32`, `2` in `v0.10` cutover) | `adapter_version: Option<Value>` |
| `debug` | Diagnostic logging toggle (`bool`) | `DEBUG` / `debug` alias |
| `workspaces` | Linked secondary workspaces | Duplicate `linked_workspaces` + `workspaces` |
| `ignore` | Canonical workspace ignore patterns inherited by all extensions | `ignore` + `excluded_directory_names` + `excluded_file_names` |
| `sensitive` | Immutable reader/guard blocklist (extensions may narrow, never weaken) | `sensitive` |
| `response` | Global output format and byte budget (`detail`, `page_size`, `max_output_bytes`, `source_context`) | `response` |
| `preset` | Default activation intent (`full \| code \| spec \| state \| minimal`); auto-activates discovered Class 3 binaries without breaking single-binary `acdd` installs | `preset` (`modules:` retired) |

### 3.2 Class 2 & Class 3 Own Namespaces

Every extension owns strictly its own `<ext>:` namespace and cannot introduce top-level keys outside it:

- **Class 2 domain namespaces**:
  - `spec:` — `dirs` (external `.acdd/specs/*.yaml`, replaces `specs_dirs`), `collections` (schema definitions and paths, replaces root `specs`).
  - `docs:` — `roots` (replaces root `docs` / `doc_roots`).
  - `roadmap:` — `collections` entering the live DAG, `archive_dirs` (for example `["docs/specs/archive"]`, retiring `specs.history` + its 13-item `ignore:` list), `badges`, `group_by`, `color`.
  - `audit:` — `path`, `archive_dir`, `workflow`, `require_lint_guard`.
  - `workflow:` — `dirs` (replaces root `workflows_dirs`), `default`.
  - `state:` — `store` URI (`sqlite://...` default, env override `ACDD_STATE_STORE_URL`, replacing `state_store` / `state_db`), `retain_traces`, `claim_ttl_seconds`, `snapshot` settings.
  - `vcs:`, `guard:`, `memory:` (`path`, `retro_path`).
- **Class 2 adapter namespaces**:
  - `hooks:` (`enabled`, `mode`, `scope_guard`, `matchers`), `acp:` (Zed ACP executor settings), `plugin:` (IDE harness targets).
- **Class 3 binary-gated namespaces** (`code:`, `lint:`, `score:`, `map:`, `cas:`, `gw:`, `ui:`, `<ext>:`):
  - Mounted via either shorthand `<ext>: true` (default sibling lookup + default config) or `<ext>: { enabled?: bool, path?: Path, ...own_keys }`.
  - `code:` owns `roots` (retiring `eligible_roots`), `frameworks_dirs` (target `version: 2` default `[".acdd/code/frameworks"]`), `file_roles`, `limits`, `owners`, `aliases`; `lint:` (`requires: [code]`) owns `dirs` (target `version: 2` default `[".acdd/code/lint"]`, with `.acdd/lint/` remaining transitional until `STATE-005`).
  - **`preset:` vs explicit binary requirement**: Under `preset: full` or `preset: code`, Class 3 sibling binaries activate automatically when discovered via `SiblingBinary` and remain inactive when absent so minimal `acdd`-only installs run `spec`/`docs`/`state` commands cleanly. Explicitly writing `<ext>: true` or `<ext>: { ... }` in `acdd.yaml` (unless `enabled: false` with zero domain keys) or listing `<ext>` in workflow `extensions.required` makes the binary mandatory and fails closed with `ErrorCode::SiblingBinaryMissing` or `ErrorCode::ExtensionNotEnabled`.
  - **Staged cutover (`version: 2`)**: `STATE-002` introduces additive extension blocks while preserving `v0.9.5` `acdd.yaml` compatibility across parallel Waves 2–4 and immediately rejects simultaneous presence of a legacy flat key and its corresponding `<ext>:` block for the same domain in one file (`ErrorCode::ConfigInvalid`, keeping `ConfigEpoch` unambiguous); `STATE-005` cuts `acdd.yaml` over atomically to `version: 2` and rejects legacy `version: 1` flat keys with a migration hint.

### 3.3 Five Permitted Bindings from Class 2 & 3 onto Class 1

1. **`inherits_core_policy`**: Read `ignore`, `sensitive`, `workspaces`, and `response` from Class 1; extensions may tighten local exclusions but never relax `sensitive`.
2. **`Impulse` & Telemetry Bus (`metrics`)**: `metrics` is a subscription onto the Class 1 `Impulse` bus, not a standalone domain. Class 2 (`state`) and Class 3 (`code`, `cas`) emit confined JSON metric snapshots (`.acdd/{state,codemap}-metrics.json`), while `gw.metrics` / `gw.otlp` (Class 3) enables external Prometheus `/metrics` and OTLP shipping strictly when `gw` is mounted.
3. **`Membrane` guard predicates**: `guard` and `hooks` register taint, sandbox, and tool-interception policies onto `Membrane`.
4. **Four-tier `ExtensionManifest.storage` (`StorageScope`)**: Every extension declares its file/directory slots with explicit scope (overridable via `<ext>:` config):
   - **`RepoTracked`** (Git-tracked under `.acdd/`): `.acdd/code/{lint,frameworks}`, `.acdd/workflows/`, `.acdd/specs/`, `.acdd/hooks.yaml` (transitional `.acdd/lint/` moves to `.acdd/code/lint/` in `STATE-005` `version: 2` cutover).
   - **`RepoRuntime`** (gitignored per-repo/worktree): `.acdd/state.sqlite*`, `.acdd/code-map.sqlite*`, `.acdd/overlays/`, `.acdd/run/`, `.acdd/waiters/`, `.acdd/*-{metrics,snapshot}.json`.
   - **`UserData`** (host-level persistent `~/.acdd/`, `0700`/`0600`, hidden from sandboxes per [ADR 0013](../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md)): `~/.acdd/cas/`, `~/.acdd/workspaces.yaml`, `~/.acdd/gw.yaml`, `~/.acdd/gw.sock`, `~/.acdd/ui/`, default manifest cache `~/.acdd/cache/manifests/`.
   - **`UserCache`** (disposable OS cache `$XDG_CACHE_HOME/acdd/` or `~/Library/Caches/acdd/`): optional target for regenerable caches such as `manifests/` when configured.
5. **Extension dependency DAG (`requires`)**: Validated acyclically at startup and `acdd validate`; overlapping collection paths or CLI/MCP namespaces fail closed (`CONFIG_COLLECTION_OVERLAP` / `WorkflowSchemaInvalid`).

## 4. Seven Gate & Workflow Extension Windows

Inside `WorkflowDef`, every [`GateDef`](../../crates/acdd-state/src/workflow/schema/gates.rs) preserves fixed Class 1 structural mechanics (`id`, `mode`, `gates`, `swarm`, `max_concurrency`, `pass`, `fail`, `on_exhausted`, `max_attempts`, `independent_from`, `need`, `scope`, `allow_protected_paths`, `save`, `proof`) and opens **seven typed windows** for enabled Class 2 and Class 3 capabilities (`<ext>.<name>`):

| # | Window | Class 1 Owner | Capability Contract | Examples |
|---|---|---|---|---|
| 1 | `when:` | `Prism` | `PredicateCapability` (pure, deterministic, side-effect-free `bool`, `<= 50 ms`, typed `input_schema: SchemaDef`) | `vcs.has_changes`, `audit.has_open_assigned`, `code.has_delta` |
| 2 | `context:` | `Lens` | `ContextCapability` (read-only, `req.max_bytes`-bounded payload, explicit `priority_tier` `1..=6`, `supports_collection_context`) | `code.file_map`, `audit.relevant_findings`, `docs.invariants`, `memory.relevant` |
| 3 | `checks:` | `Resonator` | `CheckCapability` (`Passed { summary, execution_digest_salt } \| Failed { summary, diagnostics }`, `observes_changed_paths`) | `lint.lint`, `code.seam`, `audit.closure`, `docs.links`, `spec.validate` |
| 4 | `call:` | `Control Tower` | `ActionCapability` (scalar `call:` or ordered list `call: [...]` -> `GateDef.calls: Vec<CallRef>`, sequential per-index idempotency key, `ActionSideEffect::{ReadOnly, Mutating, Closure}`, `closure_paths`) | `vcs.deliver_commit`, `vcs.rebase_ff`, `audit.close_verified`, `spec.archive`, `cas.seal_receipt` |
| 5 | `executor:` | `Control Tower` + `Membrane` | `ExecutorCapability` (`GateDef.executor: Option<ExecutorRef>` confined under `Membrane`, emitting `ExecutionOutcome` + optional `GateReceipt v1`) | `acp.run`, `shell.run`, `gw.dispatch_remote` |
| 6 | `guidance:` | `Lens` | `GuidanceFragment` (static UTF-8 Markdown criteria blocks published in `ExtensionManifest`) | `audit.playbook`, `code.hygiene_checklist` |
| 7 | Surface & Templates | `ExtensionRegistry` | `ExtensionSurface` (`DomainCommandDef` with `SurfaceExposure::{CliOnly, CliAndMcp}`) + `embedded_specs` / `embedded_workflows` | `acdd audit ...`, `acdd code ...`, `acdd roadmap ...`, `acdd gw ...` |

### Composable Non-Terminal `handoff.allowed_scope` and Workflow Chaining

`SavePolicy::Handoff` is a composable persistence/closure operation, **not** an implicit workflow terminator: it may live on any gate, while termination occurs strictly when a gate has no outgoing `pass:` edge. A gate node in `Prism` is one of three uniform forms — a leaf gate, a `gates:` / `swarm:` container, or a nested `workflow: <name>` node (whose nesting depth limit is declared explicitly in gate `limits.max_depth` / `WorkflowDef.limits`) — and `pass:` routes either to any sibling gate (`pass: <gate_id>`, including looping back to an earlier gate under gate/workflow `limits`) or tail-chains to another workflow (`pass: workflow:<workflow_name>`, closing the current run and launching the next without growing the call stack). `SavePolicy::Handoff` carries a generic `allowed_scope: Vec<String>` with zero hardcoded domain flags:

```yaml
extensions:
  required: [vcs, code, lint, audit, workflow]
  optional: [score]

gates:
  - id: integration_review
    context: [audit.relevant_findings, code.review_signals]
    checks: [lint.lint, audit.closure]
  - id: handoff
    call:
      - audit.close_verified
      - spec.archive
      - vcs.commit_handoff
    save:
      handoff:
        immutable: true
        allowed_scope:
          - "docs/specs/audit/**"
          - "docs/specs/**/archive/**"
    pass: workflow:audit            # optional: chain another workflow or loop via pass: <gate_id>
```

Under `immutable: true`, `Closure` actions execute inside `Membrane` confined to `action.closure_paths ∩ handoff.allowed_scope`, and `diff_tree_paths(T_accepted, T_handoff)` over candidate-included tracked paths verifies that every changed, added, or deleted path matches `CompiledGlobSet(handoff.allowed_scope)` (`ErrorCode::TaskCandidateMismatch` on any outside drift; gitignored `docs/memories/.retro/` never mutates `TreeOid`). If any action inside a `Closure` `call: [...]` chain fails before terminal commit finalization, the engine restores all modified or created paths inside `handoff.allowed_scope` back to `T_accepted` (via `GitWorktree` / `ConfinedDir`) before returning the error so `handoff` retries remain strictly idempotent.

### Fail-Closed Static Validation (`acdd validate`)

1. Every extension listed in `extensions.required` and its transitive `requires` DAG is enabled in `acdd.yaml`, and every required Class 3 binary is present (`ErrorCode::ExtensionNotEnabled` / `ErrorCode::SiblingBinaryMissing`).
2. Every `<ext>.<name>` referenced in `when:`, `context:`, `checks:`, `call:` (`GateDef.calls`), `executor:`, or `guidance:` exists in the owning extension's active `ExtensionManifest` (`ErrorCode::DomainCapabilityUnavailable`).
3. Every `with:` parameter object satisfies the capability's `input_schema: SchemaDef` (list-form `call: [...]` forbids a separate top-level `GateDef.with`).
4. Every `Closure`-class action declares non-empty `closure_paths` and appears strictly on a gate whose `allowed_scope` covers `action.closure_paths`; overlapping collection paths fail closed with `ErrorCode::ConfigCollectionOverlap`.

## 5. Extension Surface & Alias Mapping (Zero Hardcoded CLI Shims)

Every CLI subcommand and MCP tool resolves deterministically through either the minimal host shell (Cluster 2A/2C/2D) or an extension's `ExtensionSurface` (`DomainCommandDef` + `CommandAlias` + `SurfaceExposure`):

| Cluster / Binary | Canonical Namespace | Published Top-Level Aliases (`CommandAlias`) | MCP Tools (`SurfaceExposure`) |
|---|---|---|---|
| **2D Host Shell & Adapters** | `init`, `validate`, `guide`, `reload`, `tool`, `exec`, `hook`, `mcp`, `plugin`, `help` | *(reserved host commands — never shadowed)* | `acdd_guide` (+ dynamic `<ext>_<name>`) |
| **2A `state`** | `acdd state <op>` | `start`, `status`, `list`, `show`, `context`, `next`, `claim`, `verify`, `submit`, `extend-scope`, `reopen`, `sync`, `subtask`, `clear`, `run`, `swarm`, `blackboard`, `tick`, `event`, `approve`, `reject` | `acdd_state`, `acdd_claim`, `acdd_verify`, `acdd_submit`, `acdd_blackboard` (`approve`/`reject` `CliOnly`) |
| **2A `vcs`** | `acdd vcs <op>` | `snapshot` | — |
| **2B `spec` / `docs` / `roadmap` / `audit` / `memory` / `guard`** | `acdd <ext> <op>` | `draft` (`spec.draft`), `docs`, `roadmap`, `audit`, `memory`, `guard` | `get_doc` (`docs`) + declared `CliAndMcp` tools |
| **2C Read Facades** | `read`, `search`, `guide` | *(first-class read-only facades)* | `acdd_read`, `acdd_search`, `acdd_guide` |
| **Class 3 `acdd-code`** (`code`, `lint`, `score`, `map`) | `acdd code\|lint\|score\|map <op>` | `build`, `scan`, `delta`, `query`, `ast`, `lint`, `score` | `code_map_*`, `ast_grep_search`, `code_map_lint` |
| **Class 3 `acdd-cas` / `acdd-gw` / `acdd-ui`** | `acdd cas\|gw\|ui <op>` | `up` (`gw.up`) | Optional Streamable HTTP MCP (`gw`) |

## 6. Implementing a Custom Extension (`DomainProvider`)

A custom Rust extension crate (`crates/acdd-domain-<name>` or external binary `acdd-domain-<name>`) depends solely on `acdd-core` plus its domain library (never `acdd-state`, `acdd-code`, `rusqlite`, `tree-sitter`, `rmcp`, or `clap`), returns `AcddError`, and implements [`DomainProvider`](../../crates/acdd-core/src/ports/domain.rs):

- `domain_id(&self) -> &str`
- `capabilities(&self) -> DomainCapabilities` (including `requires`, `config_schema`, `predicates`, `context`, `checks`, `actions`, `surface`)
- `validate_config(&self, scope: &ConfigScope<'_>) -> Result<Option<ConfigValidation>, AcddError>`
- `run_check` + `observe_freshness` (`Passed` | `Failed`, zero `NotApplicable` fallback)
- `provide_context` (bounded by `req.max_bytes`)
- `execute_action` (+ `lookup_action_result` for crash-recoverable mutating actions)
- `call_tool` / `call_command` (serving `ExtensionSurface` CLI and optional MCP tools)

See [ACDD Workflows Reference](../reference/workflows.md) and [ADR 0023](../adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md) for full lifecycle and governance rules.
