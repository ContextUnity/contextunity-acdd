---
id: STATE-002-mcp-split-declarative-hooks-and-native-plugin
title: "Thin stdio acdd mcp split, pure 15-metric Prometheus/OTLP serializers, declarative hooks.yaml with fail-closed git.* guards, and 6-harness acdd-plugin"
spec: contract
status: planned
track: state
binary: acdd
release: "v0.10"
supersedes:
  - UX-008-declarative-hooks-policy-git-guards-and-custom-harnesses
depends_on:
  - STATE-001-impulse-bus-and-gate-optics
  - CODE-001-standalone-acdd-code-extraction-and-linter-unification
  - SEC-001-guard-pdp-taint-and-process-sandbox
  - CORE-002-wave1-post-landing-audit
guidance:
  hitl: pro
owners:
  - crates/acdd-core/AGENTS.md
  - crates/acdd-core/src/errors.rs
  - crates/acdd-core/src/ports/capabilities.rs
  - crates/acdd-core/src/platform/sys.rs
  - crates/acdd-core/src/platform/styx.rs
  - crates/acdd-core/src/platform/telemetry.rs
  - crates/acdd-core/src/platform/telemetry/
  - crates/acdd-core/src/config/hooks.rs
  - crates/acdd-core/src/config/schema.rs
  - crates/acdd-core/src/config/specs.rs
  - crates/acdd-core/src/ports/composite.rs
  - crates/acdd-core/src/spec/types.rs
  - crates/acdd-core/src/spec/schema.rs
  - crates/acdd-core/src/spec/discovery/archive.rs
  - crates/acdd-core/src/spec/validate.rs
  - crates/acdd-core/src/spec/embedded/audit.yaml
  - src/AGENTS.md
  - src/main.rs
  - src/format/mod.rs
  - src/format/analyze.rs
  - src/format/coordination.rs
  - src/format/core.rs
  - src/format/discovery/
  - src/format/fields.rs
  - src/format/lint.rs
  - src/format/presentation.rs
  - src/format/presentation_budget.rs
  - src/format/presentation_page_tails.rs
  - src/format/presentation_uris.rs
  - src/format/roadmap.rs
  - src/format/text.rs
  - src/format/traversal.rs
  - src/mcp/
  - src/plugin/
  - src/telemetry.rs
  - src/state_bridge/mod.rs
  - src/state_bridge/services.rs
  - src/state_bridge/code_domain/mod.rs
  - src/state_bridge/docs_domain/mod.rs
  - src/state_bridge/lint_domain/mod.rs
  - src/state_bridge/spec_domain.rs
  - src/state_bridge/guard_domain.rs
  - src/state_bridge/audit_domain.rs
  - src/state_bridge/roadmap_domain.rs
  - src/cli/mod.rs
  - src/cli/lint.rs
  - src/cli/reload.rs
  - src/cli/state_input.rs
  - src/cli/commands/mod.rs
  - src/cli/commands/delegate.rs
  - src/cli/commands/mcp.rs
  - src/cli/commands/plugin.rs
  - src/cli/hooks/
  - install.sh
  - scripts/check-full-repo.sh
  - .acdd/workflows/default.yaml
  - .acdd/workflows/audit.yaml
  - .acdd/workflows/release.yaml
  - skills/acdd/
  - tests/common/cli.rs
  - tests/common/mcp_client.rs
  - tests/mcp/
  - tests/acdd.rs
  - tests/acdd/mod.rs
  - tests/acdd/guard_domain/
  - tests/acdd/telemetry/
  - tests/acdd/hooks/
  - tests/acdd/plugin/
  - docs/reference/mcp-setup.md
  - docs/reference/mcp-tools.md
  - docs/reference/hooks-and-plugin.md
  - website/
invariants:
  - 'INV-STDIO-MCP-SEPARATION: Explicit `acdd mcp` serves session-scoped `stdio` MCP (`~10–15 MiB` RSS without starting `acdd-code`) over a Typed Control Tower (`transport/{cli,mcp,hooks}` -> unified `app/` `AppRequest`/`AppOutcome` -> `bridge/` -> pure typed `format/` with `TrimmablePage`), bare `acdd` with no subcommand returns a clear `use ''acdd mcp''` diagnostic (zero fragile `isatty(stdin)` heuristic), `src/main.rs` removes eager `#[tokio::main]` (`ARCH-V010-NO-TOKIO-MAIN-IN-CLI`, initializing `tokio` strictly inside `src/mcp/`), wire schemas delete `LEGACY_ALIAS_FIELDS`, `#[schemars(skip)]` mirror fields, `ARGUMENT_REDIRECTS`/`suggestions.rs`, `retired_tool_redirect`, `removed_state_action_redirect`, dead pre-0.6 `TasksPageDto`, `ast_legacy_error`, `shorten_metadata_hashes`, hidden `ReadDedupCache` `_file_digest`/`_sections` JSON keys, and the 38-field `StateInput` god-struct (replaced by tagged `McpStateRequest` with `#[serde(deny_unknown_fields)]`), host error boundaries return typed `AcddError` (eliminating 29 string-prefixed `anyhow::bail!` sites and lossy `RequestAdapter::Failed` flattening), `src/format/` renders typed DTOs without `serde_json::Value` smuggling (`ARCH-V010-NO-VALUE-IN-FORMAT`, `ARCH-V010-NO-UNTAGGED-JSON-BRIDGE`, `ARCH-V010-NO-RETIRED-MCP-SHIMS`, `ARCH-V010-NO-SERDE-ALIAS-OR-SKIP-WIRE`, `ARCH-V010-HOST-NO-STRING-ERROR-BAIL`), `approve`/`reject` stay unexposed over MCP, and `acdd serve --telemetry --once` remains a read-only snapshot dump.'
  - 'INV-PROMETHEUS-BOUNDED-CARDINALITY: Pure Prometheus `0.0.4` (`acdd_*`) and W3C OTLP JSON serializers in `crates/acdd-core/src/platform/telemetry/` (keeping `crates/acdd-core/src/` at `15/15`) emit only the 15-metric catalog across the 10-label allow-list (`workspace`, `spec`, `workflow`, `gate`, `agent`, `kind`, `tool`, `status`, `direction`, `reason`) with zero filesystem/network I/O.'
  - 'INV-HOOKS-FAST-DECLARATIVE: `acdd hook pre-tool` resolves digest-cached policies (`role > workflow > acdd.yaml > defaults`, working cleanly with no `hooks.yaml` present), reads the confined local worktree micro-cache `.acdd/run/active-claim.json` (zero DB connection opens or remote network round-trips) to evaluate admitted scope and `Membrane` guards, auto-allows safe read-only `acdd` CLI calls in `< 2 ms` (`--release` benchmark verified), denies `acdd approve|reject` in harness sessions, fails closed on unrecognized indirect `git` shell constructs (`eval`, `sh -c`, `git -c alias`, `GIT_DIR=`, `command git`, `xargs git`, subshells, heredocs), and adds zero `Stop` hooks.'
  - 'INV-PLUGIN-ZERO-MCP-TAX: `acdd plugin export|install` generates valid bundles for all 6 harnesses (Claude Code, Codex, Cursor, Gemini CLI, OpenCode, and Antigravity), custom YAML harness descriptors behave identically across `hook pre-tool`, `lint --live-edit`, and `init --hooks`, and `PostToolUse` piggybacks unread `@mention` messages.'
acceptance_criteria:
  - 'AC-1: GIVEN `acdd mcp` and pure serializers in `crates/acdd-core/src/platform/telemetry/`, WHEN `acdd mcp` handles stdio requests without `acdd-code`, THEN RSS stays `~10–15 MiB`, bare `acdd` fails closed with an explicit `use ''acdd mcp''` diagnostic (updating `src/cli/reload.rs`, `install.sh`, `tests/mcp/installer/reload_and_update.rs`, `tests/common/{cli,mcp_client}.rs`, and `tests/mcp/transport.rs`), `acdd serve --telemetry --once` dumps snapshot metrics, `approve`/`reject` are absent from MCP tools, and the 15-metric / 10-label Prometheus + W3C OTLP formatters reject high-cardinality labels.'
  - 'AC-2: GIVEN `hooks.yaml` (`#[serde(deny_unknown_fields)]`, `mode: block | advisory | allow`, unknown rule ID rejection) and `acdd hook pre-tool`, WHEN evaluated via `--release` benchmark and adversarial shell matrices, THEN cached pure-Rust `allow` paths finish in `< 2 ms`, indirect `git` shell wrappers (`eval`, `sh -c`, `git -c alias`, `GIT_DIR=`, `command git`, `xargs git`, subshells, heredocs) fail closed, `acdd approve|reject` is denied in harness sessions, and `acdd validate` rejects unknown rule IDs or malformed descriptors.'
  - 'AC-3: GIVEN custom YAML harness descriptors, `PostToolUse` `@mention` piggybacking, and `acdd plugin export|install`, WHEN tested across all 6 harnesses (including Antigravity `.agents/hooks.json`), THEN custom harnesses act identically across `pre-tool`, `live-edit`, and `init --hooks`, `PostToolUse` surfaces unread `@mention`s in 1 RTT, `skills/acdd/references/` examples pass `acdd validate`, and `./website/build.sh --check` passes.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# STATE-002: Thin `stdio acdd mcp` split, pure 15-metric Prometheus/OTLP serializers, declarative `hooks.yaml` with fail-closed `git.*` guards, and 6-harness `acdd-plugin`

`STATE-002` advances **Track `state` in Wave 2** ([ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md), absorbing `UX-008` and the MCP split + pure serializer slice of `AC-007`). Its write scopes stay strictly outside `crates/acdd-state/` and `src/cli/commands/reactive/` so it runs **in parallel with `STATE-003`, `CODE-002`, and `GW-001`**, leaving the symmetric consolidation into `crates/acdd/` to `STATE-005` in Wave 5.

## Quantified Baseline and Target

| Surface | Measured Baseline (`v0.9.5`) | `STATE-002` Target |
|---|---|---|
| `stdio` MCP coupling & session footprint | `stdio` MCP coupled in root `acdd` startup; 17 tool schemas injected in every session | **Explicit `acdd mcp` (`~10–15 MiB` RSS)** with zero `acdd-code` startup, safe bare-`acdd` transition, `0` schema tokens in plugin mode, and zero MCP `approve`/`reject` tools |
| Telemetry metrics & label cardinality | Minimal ad-hoc `observability/metrics.rs` without bounded 15-metric/10-label catalog | **15 Prometheus metrics + 10-label allow-list** + W3C OTLP JSON pure serializers in `crates/acdd-core/src/platform/telemetry/` (`acdd serve --telemetry --once` preserved) |
| `PreToolUse` latency & `git.*` shell guard coverage | Cold parse on every invocation; no `allow` on read-only `acdd` CLI; no `git.*` shell guard | **Digest-cached `< 2 ms` pure-Rust `--release` fast path**; fail-closed shell tokenizer covering `cd`/`git -C` and indirect wrappers (`eval`, `sh -c`, `git -c alias`, `GIT_DIR=`, `command git`, `xargs git`, subshells, heredocs) |
| Harness & plugin parity | 5 built-in harnesses (Codex/Antigravity `native: false`); no custom YAML descriptors | **All 6 harnesses (Claude, Codex, Cursor, Gemini CLI, OpenCode, Antigravity)** + uniform custom YAML descriptors across `pre-tool`, `live-edit`, `init --hooks` |
| `@mention` delivery without polling | Requires active MCP polling call | **1-RTT piggybacked `@mention` push** in `PostToolUse` |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | Root `acdd` owns `< 10 ms` declarative hooks, 6-harness `acdd-plugin` packaging, and thin `stdio acdd mcp` without spawning `acdd-code`. |
| [ADR 0021](../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md) | Pure 15-metric Prometheus `0.0.4` (`acdd_*`) and W3C OTLP JSON serializers live in `crates/acdd-core/src/platform/telemetry/` for reuse by both `acdd serve --telemetry --once` and `acdd-gw`. |
| [ADR 0024](../../adr/0024-domain-agnostic-territory-graph-slicing-and-active-supervisor-engine.md) | `active-claim.json` + `< 2 ms` hooks separate `PreToolUse` capability/policy enforcement from a generic `PostToolUse` 1-RTT directive/mention piggyback channel so future Lvl2 `supervisor` `steer` directives and dynamic capability bounds reuse the hook path without protocol churn. |

## Tasks in this milestone

### task: thin-stdio-mcp-split-from-serve

```yaml
task_ref: thin-stdio-mcp-split-from-serve
target: "Separate explicit stdio acdd mcp (without acdd-code startup or MCP approve/reject tools) from acdd serve --telemetry --once, land the host-consumed ErrorCode variants (InvalidInput, ConfigInvalid, ConfigCollectionOverlap, ExtensionNotEnabled, IndexUnavailable, QueryBudgetExceeded, SchemaVersionSkew, Unauthorized, Forbidden, PayloadTooLarge, RateLimited, NotFound) + ErrorCode::{http_status,is_retryable,to_wire_envelope} in crates/acdd-core/src/errors.rs (keeping core_pure free of std::process under ARCH-CORE-PURE-NO-IO), land core_host acdd_core::platform::sys::{render_cli_error, SiblingBinary, BoundedSubprocess, current_euid} (making `exceeds_memory_budget()` configurable via typed `limits.max_rss_mb` / `AcddEnv` `ACDD_MAX_RSS_MB` instead of hardcoded 1536 MiB `DEFAULT_MAX_MEMORY_BUDGET_BYTES`) and native macOS sysctl/proc_pidinfo (replacing ps subprocess and all 9 raw libc/Darwin unsafe FFI blocks in src/cli/reload.rs under existing ARCH-SUBPROCESS-CONFINED exclude_paths) plus Styx/Charon ReloadEpoch/DrainGuard/SignalGuard (SIGINT/SIGTERM/SIGHUP + SIGPIPE ignore) in crates/acdd-core/src/platform/styx.rs, remove eager #[tokio::main] from src/main.rs (confining tokio runtime creation to src/mcp/) and return std::process::ExitCode via acdd_core::platform::sys::render_cli_error (emitting a single JSON ErrorEnvelope when --format json is active to eliminate duplicate stdout+stderr error output in acdd validate --format json and acdd docs check --format json, eliminating std::process::exit() bypassing SpanGuard::drop under ARCH-V010-NO-PROCESS-EXIT-IN-CLI, and propagating Ok(Some(code)) in run_with_writer), emit explicit 'use acdd mcp' on bare acdd (zero isatty heuristic), split 972-LOC src/mcp/tools/dispatch.rs along domain seams below 600 prod LOC (moving blocking primary_workspace_root_for / try_resolve_effective_state_db Git+YAML I/O out of async call_tool into prepare_tool_call_blocking), fix src/mcp/server/admission.rs global pointer-keyed HashMap<usize,...> leak/ABA bug and remove ADMITTING_SLOT thread_local! (ARCH-V010-LANG-MCP-NO-THREAD-LOCAL), replace 38-field StateInput god-struct with tagged McpStateRequest (#[serde(deny_unknown_fields)]), replace untyped serde_json::Value MCP responses/mutations (run_state_blocking -> (String, Value), code_tools/{mod,search}.rs result[...] = json!(...), ReadDedupCache Map, src/mcp/response.rs Map, and src/cli/reload.rs -> typed schema_version: 1 #[serde(deny_unknown_fields)] ReloadReport + shared Command::is_daemon_server()) with typed ToolEnvelope<T>, DedupResponse, and RejectedArgumentsError (burning ARCH-V010-NO-VALUE-IN-MCP-RESPONSES to 0), cap @file payload reads in src/cli/state_input.rs with take(MAX), add additive schema_version: 1 + compiled_out: Option<Vec<SubsystemId>> on ValidateResp in crates/acdd-core/src/spec/types.rs (retiring result[\"compiled_out\"] = json!(...) mutation in src/cli/mod.rs; breaking ValidateDiagnostic.status / ValidateResp.warnings / AcddError.diag_code cross-crate cutover lands atomically in Wave 5 STATE-005 so Wave 2 stays 100% disjoint from STATE-003), inject &CompiledLintConfig into src/mcp/server/types.rs (retiring repeated load_lint_config), route src/mcp/server/session.rs through constructor-injected AcddEnv and Charon/Styx (retiring std::env::remove_var UB in async fn under ARCH-V010-NO-ENV-MUTATION-IN-PROD, offloading Server::new executable/process I/O into spawn_blocking, retiring std::process::exit(0) watchdog and mid-flight command.exec() in favor of DrainGuard + ReloadEpoch preserving --cache-dir across graceful SIGHUP/acdd reload, keying ReadDedupCache and CachedConnection on ConfigEpoch so .acdd/lint/*.yaml and .acdd/workflows/*.yaml edits invalidate stale pre_edit_shield caches), delete LEGACY_ALIAS_FIELDS / #[schemars(skip)] aliases / ARGUMENT_REDIRECTS / duplicate byte-level suggestions.rs (reusing acdd_core::contracts::schema::suggest_similar_key) / retired_tool_redirect / removed_state_action_redirect / dead pre-0.6 TasksPageDto / ast_legacy_error / ReadDedupCache hidden JSON keys / string-prefixed anyhow::bail! sites inside src/mcp/ and src/cli/commands/mcp.rs (remaining 3 host bail! sites in worktree_db/lint_domain/dispatch_state finish in STATE-005), route MCP and CLI dispatch as pure thin transport facades over ONE unified Action/Extension Registry (`ExtensionRegistry` + `ActionDescriptor` owning input/output schema, `OutputDetail`, `default_timeout_secs`, `AppRequest -> AppOutcome` handler, formatter, and surface visibility policy such as CLI-only `approve`/`reject`, eliminating 7-file shotgun surgery across `src/mcp/` and `src/cli/`), and complete typed DTO + `Presentable` trait (`render_markdown(detail: OutputDetail)` + `trim_to_budget` on `AppOutcome` DTOs so CLI and MCP share one rendering/budget contract without 4-file per-DTO wiring) + O(N) TrimmablePage migration in src/format/ (eliminating O(N^2) pop-1-item JSON ping-pong in presentation_budget.rs, fixing traversal::kind_for empty-duplicates duck-typing bug, and unifying CLI/MCP presentation budgets)"
max_net_loc: 460
contract_revision: 3
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/errors.rs
  - crates/acdd-core/src/platform/sys.rs
  - crates/acdd-core/src/platform/styx.rs
  - crates/acdd-core/src/spec/types.rs
  - src/state_bridge/docs_domain/mod.rs
  - src/AGENTS.md
  - src/main.rs
  - src/format/mod.rs
  - src/format/analyze.rs
  - src/format/coordination.rs
  - src/format/core.rs
  - src/format/discovery/
  - src/format/fields.rs
  - src/format/lint.rs
  - src/format/presentation.rs
  - src/format/presentation_budget.rs
  - src/format/presentation_page_tails.rs
  - src/format/presentation_uris.rs
  - src/format/roadmap.rs
  - src/format/text.rs
  - src/format/traversal.rs
  - src/mcp/
  - src/cli/mod.rs
  - src/cli/reload.rs
  - src/cli/state_input.rs
  - src/cli/commands/mod.rs
  - src/cli/commands/delegate.rs
  - src/cli/commands/mcp.rs
  - install.sh
  - tests/common/cli.rs
  - tests/common/mcp_client.rs
  - tests/mcp/
invariants:
  - 'INV-STDIO-MCP-SEPARATION: `acdd mcp` serves stdio MCP at `~10–15 MiB` RSS without starting `acdd-code`, bare `acdd` prints `use ''acdd mcp''` (no `isatty` heuristic), `src/main.rs` is synchronous (`ARCH-V010-NO-TOKIO-MAIN-IN-CLI`), `src/format/` consumes typed DTOs (`ARCH-V010-NO-VALUE-IN-FORMAT`), and `approve`/`reject` stay unexposed over MCP.'
acceptance_criteria:
  - 'AC-1: `tests/mcp/thin/` verifies stdio handshake without `acdd-code`, explicit `use ''acdd mcp''` diagnostic on bare `acdd`, synchronous CLI startup without `#[tokio::main]`, typed `src/format/` rendering with zero `serde_json::Value` smuggling, `acdd serve --telemetry --once` dump continuity, and absence of MCP approval mutations.'
status: planned
subtasks:
  - subtask_ref: explicit-acdd-mcp-command-and-sync-main
    title: "Add explicit acdd mcp entrypoint in src/cli/commands/mcp.rs, emit 'use acdd mcp' on bare acdd, and remove #[tokio::main] from src/main.rs"
  - subtask_ref: slim-mcp-session-typed-format-and-tests
    title: "Ensure src/mcp/ runs without starting acdd-code or approve/reject tools, finish typed DTO migration in src/format/, and add tests/mcp/thin/"
```

### task: prometheus-and-otlp-pure-serializers

```yaml
task_ref: prometheus-and-otlp-pure-serializers
target: "Relocate and delete flat crates/acdd-core/src/platform/telemetry.rs -> crates/acdd-core/src/platform/telemetry/mod.rs (zero Rust E0761 collision), implement pure 15-metric / 10-label bounded-cardinality Prometheus 0.0.4 (defining read-only wire-format StateMetricsSnapshot / CodemapMetricsSnapshot / TraceRecord serializer input DTOs matching STATE-001/CODE-001 JSON/JSONL schemas so Wave 2 stays disjoint; producer re-export unification finishes in STATE-005) and content-off W3C OTLP JSON span serializers, and wire into src/telemetry.rs via constructor-injected AcddEnv and TelemetryConfig { retain_traces } (typing SpanRecord with schema_version: 1 + #[serde(deny_unknown_fields)] to retire raw json!({ \"kind\": \"span\", ... }) in traces.jsonl, adding schema_version: 1 on DebugLogEntry for .acdd/command-log-debug--*.jsonl with real secret/token/DSN redaction in log_cli and prepare_mcp_debug_log matching its docstrings, eliminating the unbounded global OnceLock<Mutex<HashMap>> cached_retain_traces cache, and fixing SpanGuard::drop LockRank::Traces -> state.sqlite lock-order inversion by dropping traces.lock before enforce_trace_retention)"
max_net_loc: 420
contract_revision: 3
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/platform/telemetry.rs
  - crates/acdd-core/src/platform/telemetry/
  - src/telemetry.rs
  - tests/acdd/mod.rs
  - tests/acdd/telemetry/
invariants:
  - 'INV-PROMETHEUS-BOUNDED-CARDINALITY: Pure serializers consume `.acdd/state-metrics.json` and `.acdd/codemap-metrics.json` DTOs (zero SQLite dependency), admit only the 15 cataloged `acdd_*` metrics and 10 bounded label keys (`workspace`, `spec`, `workflow`, `gate`, `agent`, `kind`, `tool`, `status`, `direction`, `reason`), emit `null` for missing numeric usage, and keep span content off by default.'
acceptance_criteria:
  - 'AC-1: Contract tests in `tests/acdd/telemetry/` verify all 15 Prometheus `0.0.4` metrics from JSON snapshot DTOs, reject high-cardinality labels (`run_id`, `task_ref`, file paths), and validate redacted OTLP JSON payloads.'
status: planned
subtasks:
  - subtask_ref: pure-15-metric-prometheus-serializer
    title: "Implement pure Prometheus 0.0.4 catalog (15 metrics, 10 allowed label keys) over StateMetricsSnapshot/CodemapMetricsSnapshot in crates/acdd-core/src/platform/telemetry/"
  - subtask_ref: pure-otlp-span-serializer-and-telemetry-wire
    title: "Implement redacted content-off W3C OTLP JSON serializer and wire GenAI token/session fields in src/telemetry.rs"
```

### task: extension-manifest-cache-and-builtin-domains

```yaml
task_ref: extension-manifest-cache-and-builtin-domains
target: "Define the pure ADR 0023 ExtensionManifest & BinaryManifestBundle contract in crates/acdd-core/src/ports/capabilities.rs (#[serde(deny_unknown_fields)], schema_version: u32, DomainCapabilities.requires: Vec<DomainId> updating struct literals across src/state_bridge/{code_domain/mod,docs_domain/mod,lint_domain/mod,spec_domain}.rs, StorageSlot/StorageScope::{RepoTracked,RepoRuntime,UserData,UserCache}, CoreBindings, PredicateCapability, ActionSideEffect::{ReadOnly,Mutating,Closure} + closure_paths, ExecutorCapability, GuidanceFragment, SearchCapability/SearchHit, ExtensionSurface / DomainCommandDef { args_schema, output_schema, output_modes: OutputDetail::{Full, Compact, Quiet}, default_timeout_secs: Option<u64>, aliases: Vec<CommandAlias>, exposure } with strict stdout (structured Markdown/JSON only) vs stderr (errors/diagnostics; Quiet/-q emits 0 bytes on exit 0 and only Fail diagnostics on exit != 0, wired live on acdd validate and acdd lint eval) plus typed per-extension timeout overrides (`<ext>.timeouts` / handler-level deadline enforcement in ExtensionRegistry replacing hardcoded scan budgets) and zero serde_json::Value schema fields under ARCH-V010-PORTS-CAPABILITIES-NO-VALUE-SCHEMA; exposed via pub mod capabilities landed in Wave 1 CODE-001 so Wave 2 stays 100% disjoint from GW-001 on ports/mod.rs) and immediately consume it by evolving crates/acdd-core/src/ports/composite.rs into ExtensionRegistry (topological requires: Vec<DomainId> DAG, CommandAlias / tool_name, and StorageSlot collision validation, keeping a transitional `pub type CompositeDomainProvider = ExtensionRegistry` alias across Waves 2-4 until STATE-005 removes it so Wave 2 stays disjoint from STATE-003), implement ExecutableIdentity-keyed UserData ~/.acdd/cache/manifests/<blake3>.json disk cache (supporting all 4 StorageScope levels RepoTracked/RepoRuntime/UserData/UserCache with config override to OS UserCache) + SearchCapability federated search registration + bounded <bin> describe-manifest probing via acdd_core::platform::sys::SiblingBinary (<= 2 s, 256 KiB cap, lazy single-binary probe for domain-targeted CLI commands and parallel std::thread::scope probes on cold-cache misses for global commands under preset: full, ConfigEpoch coupling, fail-closed SchemaVersionSkew / CodeProviderVersionSkew / SiblingBinaryMissing) and migrate src/cli/commands/delegate.rs onto SiblingBinary + ExtensionSurface + ExitCode (retiring raw std::process::Command, DELEGATION_TABLE stubs, and anyhow::Result<i32> under ARCH-V010-DELEGATE-VIA-SIBLING-BINARY while keeping acdd hook on a direct minimal entrypoint), add additive v0.10 Extension-Owned Configuration Inversion blocks plus the universal 4-layer config resolver (`Defaults / ExtensionManifest.config_schema -> acdd.yaml -> AcddEnv (ACDD_* / ACDD_<SECTION>__<KEY>) -> CLI flags`, validating against each extension's `config_schema` with `deny_unknown_fields` so extensions never call `std::env::var` directly) (spec:, docs:, roadmap:, audit:, workflow:, state:, vcs:, guard:, memory:, hooks:, acp:, plugin:, plus binary-gated <ext>: bool | { enabled?, path?, ... } with preset: auto-discovery for Class 3 binaries vs fail-closed CONFIG_COLLECTION_OVERLAP / EXTENSION_NOT_ENABLED / SIBLING_BINARY_MISSING on explicit blocks, immediately rejecting simultaneous legacy flat key + new <ext>: block for the same domain in one file with ConfigInvalid to keep ConfigEpoch unambiguous) across crates/acdd-core/src/config/{schema,specs}.rs and crates/acdd-core/src/spec/{schema,discovery/archive,validate}.rs + embedded/audit.yaml (preserving v0.9.5 acdd.yaml compatibility across parallel Waves 2-4 until STATE-005 executes the atomic version: 2 cutover), and register SEC-001's GuardDomainProvider alongside AuditDomainProvider (audit.relevant_findings, audit.closure, audit.lint_guards_valid, audit.close_verified, plus DomainProvider::validate_config verifying via requires: [spec] that every active AUD-*.md owner_spec and owner_task exists in the live spec catalog and every lint_guard.rules entry resolves) and RoadmapDomainProvider (roadmap.dag_clean, roadmap.scope_disjoint, roadmap.dependents, typed BadgeColor enum on RoadmapBadge resolved from owning extension/workflow config such as audit.badge_color / <ext>.badge_color so src/format/roadmap.rs renders purely from BadgeColor and deletes the temporary hardcoded workflow_ansi_code string-match table, plus DomainProvider::validate_config surfacing same-wave owners: overlaps through topological ExtensionRegistry::validate_config (executed in requires order with zero hardcoded audit/roadmap logic in acdd validate) in src/state_bridge/{mod,services,guard_domain,audit_domain,roadmap_domain}.rs"
max_net_loc: 420
contract_revision: 1
depends_on:
  - thin-stdio-mcp-split-from-serve
  - prometheus-and-otlp-pure-serializers
tags:
  - default
scope:
  - crates/acdd-core/src/config/schema.rs
  - crates/acdd-core/src/config/specs.rs
  - crates/acdd-core/src/ports/capabilities.rs
  - crates/acdd-core/src/ports/composite.rs
  - crates/acdd-core/src/spec/types.rs
  - crates/acdd-core/src/spec/schema.rs
  - crates/acdd-core/src/spec/discovery/archive.rs
  - crates/acdd-core/src/spec/validate.rs
  - crates/acdd-core/src/spec/embedded/audit.yaml
  - src/cli/commands/delegate.rs
  - src/format/roadmap.rs
  - src/state_bridge/mod.rs
  - src/state_bridge/services.rs
  - src/state_bridge/code_domain/mod.rs
  - src/state_bridge/docs_domain/mod.rs
  - src/state_bridge/lint_domain/mod.rs
  - src/state_bridge/spec_domain.rs
  - src/state_bridge/guard_domain.rs
  - src/state_bridge/audit_domain.rs
  - src/state_bridge/roadmap_domain.rs
  - tests/acdd.rs
  - tests/acdd/mod.rs
  - tests/acdd/guard_domain/
invariants:
  - 'INV-STDIO-MCP-SEPARATION: Class 2 built-in domains (`guard`, `audit`, `roadmap`) and Class 3 `<bin> describe-manifest` `BinaryManifestBundle` caches validate fail-closed through `ExtensionRegistry` and `SiblingBinary` (`ARCH-V010-DELEGATE-VIA-SIBLING-BINARY`), while `acdd hook` bypasses unrelated surface assembly.'
acceptance_criteria:
  - 'AC-2: `ExtensionRegistry` rejects cyclic/missing `requires` edges, overlapping collections (`CONFIG_COLLECTION_OVERLAP`), and disabled/missing explicit Class 3 blocks (`EXTENSION_NOT_ENABLED` / `SIBLING_BINARY_MISSING`); `delegate.rs` routes exclusively via `SiblingBinary` + `ExecutableIdentity` manifest cache; and `GuardDomainProvider`, `AuditDomainProvider`, and `RoadmapDomainProvider` pass `tests/acdd/guard_domain/`.'
status: planned
subtasks:
  - subtask_ref: executable-identity-manifest-cache-and-config-blocks
    title: "Wire ExtensionRegistry requires DAG validation, ExecutableIdentity manifest cache + SiblingBinary delegation in delegate.rs, and additive v0.10 extension config blocks + embedded audit.yaml"
  - subtask_ref: builtin-guard-audit-and-roadmap-providers
    title: "Register GuardDomainProvider, AuditDomainProvider (incl. federated validate_config for AUD-* owner_spec/owner_task & lint_guard checks), and RoadmapDomainProvider (incl. federated validate_config for same-wave owners: disjointness) in src/state_bridge/ with contract matrices in tests/acdd/guard_domain/"
```

### task: hooks-yaml-policy-and-git-shell-guards

```yaml
task_ref: hooks-yaml-policy-and-git-shell-guards
target: "Extend hooks.rs schema (version: 1 hooks.yaml with deny_unknown_fields, mode: block|advisory|allow, unknown rule ID rejection, role precedence), cap hook stdin reads in src/cli/hooks/mod.rs via stdin.take(MAX_HOOK_STDIN_BYTES) before JSON parse (ARCH-V010-NO-UNBOUNDED-STDIN-READ), build ConfigEpoch-keyed digest-cached policy evaluator (< 2 ms --release) reading schema_version-validated local .acdd/run/active-claim.json via ConfinedDir + acdd_state::observability without DB round-trips, using LockRank::HooksInstall in install.rs, and reading ACDD_HOOKS via AcddEnv, deny acdd approve|reject in harness PreToolUse, add fail-closed git.* shell tokenizer fixing heredoc body leakage / '#' comments / bundled short flags (-ni, -n50) / env & sh -c wrappers in shell.rs, and replace all 10 raw json! PreTool/PostTool verdicts in src/cli/hooks/protocol.rs with typed Serialize harness envelope structs (fixing the --harness-omitted Antigravity/Gemini decision key-clobber bug and apply_patch payload key extraction for patch/input/diff alongside command, burning ARCH-V010-NO-RAW-JSON-MACRO-IN-ENGINE-AND-HOOKS to 0)"
max_net_loc: 380
contract_revision: 3
depends_on:
  - extension-manifest-cache-and-builtin-domains
tags:
  - default
scope:
  - crates/acdd-core/src/config/hooks.rs
  - src/cli/hooks/mod.rs
  - src/cli/hooks/context.rs
  - src/cli/hooks/guard.rs
  - src/cli/hooks/protocol.rs
  - src/cli/hooks/shell.rs
  - src/cli/hooks/policy.rs
  - tests/acdd/mod.rs
  - tests/acdd/hooks/git_guards/
invariants:
  - 'INV-HOOKS-FAST-DECLARATIVE: `hooks.yaml` validates strictly via `acdd validate` (zero requirement when absent), resolves `role > workflow > acdd.yaml > defaults` from a digest-keyed policy cache and `.acdd/run/active-claim.json` micro-cache (`< 2 ms` `--release`, zero DB opens/network round-trips), routes all hooks through the 3-stage `HookPipeline` (`ContextResolver` -> pluggable domain `HookDetector` -> `DebounceGuard`), denies `acdd approve|reject` in harness sessions, and fails closed on unrecognized indirect `git` shell forms.'
acceptance_criteria:
  - 'AC-2: `acdd validate` fails on unknown `hooks.yaml` fields or rule IDs; `pre-tool` evaluates admitted scope and `Membrane` guards from `.acdd/run/active-claim.json` without opening a DB connection; `HookPipeline` resolves worktree targets (including `.worktrees/<name>/...` paths and `cd` segments), degrades gracefully on overlay drift without noisy build prompts, and enforces declarative `DebounceGuard` policies (`cooldown_sec`, `every_n_hits`, `escalate_after`, `once_per_turn`, `bypass`) across all hook phases; adversarial shell tests verify `cd`/`git -C` tracking plus fail-closed `ask`/`deny` on `eval`, `sh -c`, `git -c alias`, `GIT_DIR=`, `command git`, `xargs git`, subshells, and heredocs; `--release` benchmark verifies `< 2 ms` cached evaluation.'
status: planned
subtasks:
  - subtask_ref: hooks-yaml-schema-cache-and-validate
    title: "Extend crates/acdd-core/src/config/hooks.rs for hooks.yaml validation, mode: block|advisory|allow, precedence, declarative debounce policies, extensible `security_fences:` (with `inherit:` over `builtin:security-fence` for blocked_programs/blocked_paths such as gopass, signal-cli, .gnupg), digest-keyed caching, and active-claim.json micro-cache reads"
  - subtask_ref: hook-pipeline-context-detectors-and-debounce-guard
    title: "Wire the 3-stage HookPipeline (ContextResolver for universal session_id + worktree resolution, pluggable typed domain HookDetectors, and shared DebounceGuard over .acdd/run/hook-guard/<session>.json) with graceful index-drift fallback across PreToolUse, PostToolUse, PreInvocation, and live-edit"
  - subtask_ref: fail-closed-git-shell-tokenizer-and-self-approve-deny
    title: "Implement cd/git -C and indirect-git fail-closed shell tokenization in shell.rs + policy.rs and deny acdd approve|reject in harness PreToolUse"
```

### task: post-tool-mention-piggyback

```yaml
task_ref: post-tool-mention-piggyback
target: "Piggyback unread blackboard @mention messages and extensible typed control directives (per ADR 0024) in 1-RTT on PostToolUse hook responses via active-claim.json without polling or MCP server overhead"
max_net_loc: 220
contract_revision: 1
depends_on:
  - hooks-yaml-policy-and-git-shell-guards
tags:
  - default
scope:
  - src/cli/hooks/mod.rs
  - src/cli/hooks/post_tool.rs
  - tests/acdd/mod.rs
  - tests/acdd/hooks/mentions/
invariants:
  - 'INV-PLUGIN-ZERO-MCP-TAX: `PostToolUse` delivers unread `@mention` items deterministically in 1 RTT without spawning `acdd-code` or introducing `Stop` hooks.'
acceptance_criteria:
  - 'AC-3: `tests/acdd/hooks/mentions/` proves unread `@mention` messages surface once on `PostToolUse` and stay silent when no unread mentions exist.'
status: planned
subtasks:
  - subtask_ref: post-tool-mention-envelope
    title: "Read unread node/worker @mentions and optional typed control directives in src/cli/hooks/post_tool.rs and attach compact piggyback context"
  - subtask_ref: universal-session-binding-and-rust-hook-migration
    title: "Normalize harness session_id (AGY/Claude/Codex/Cursor/OpenCode/omp/Kilo) into session->(run,node,worker,role) bindings with configurable auditIntervalMinutes + post-compact gate-context inject in src/cli/hooks/, retiring temporary .agents/hooks/*.sh bash prototypes"
  - subtask_ref: post-tool-mention-tests
    title: "Add 1-RTT PostToolUse @mention delivery and deduplication tests in tests/acdd/hooks/mentions/"
```

### task: custom-harness-descriptors-and-cli-auto-allow

```yaml
task_ref: custom-harness-descriptors-and-cli-auto-allow
target: "Support all 6 harnesses (including Antigravity) and YAML-declared custom harness descriptors uniformly across pre-tool, live-edit (src/cli/lint.rs), and init --hooks (src/cli/hooks/install.rs) plus decision.rs/matchers.rs, with cached < 2 ms read-only acdd CLI auto-allow"
max_net_loc: 420
contract_revision: 2
depends_on:
  - post-tool-mention-piggyback
tags:
  - default
scope:
  - src/cli/lint.rs
  - src/cli/hooks/mod.rs
  - src/cli/hooks/protocol.rs
  - src/cli/hooks/pre_tool.rs
  - src/cli/hooks/install.rs
  - src/cli/hooks/decision.rs
  - src/cli/hooks/matchers.rs
  - src/cli/hooks/harness/
  - tests/acdd/mod.rs
  - tests/acdd/hooks/harness/
invariants:
  - 'INV-HOOKS-FAST-DECLARATIVE: All 6 built-in harnesses and YAML custom harness descriptors share one descriptor resolution path across `hook pre-tool`, `lint --live-edit`, and `init --hooks`.'
acceptance_criteria:
  - 'AC-3: Custom YAML harness descriptors and all 6 built-in harnesses (Claude, Codex, Cursor, Gemini CLI, OpenCode, Antigravity) decode identically across `pre-tool`, `live-edit`, and `init --hooks`, and safe read-only `acdd` CLI commands auto-allow in `< 2 ms` (`--release`).'
status: planned
subtasks:
  - subtask_ref: six-harness-and-custom-descriptor-loader
    title: "Align protocol.rs and src/cli/hooks/harness/ for 6 harnesses (incl. Antigravity) + uniform YAML custom harness descriptors"
  - subtask_ref: cached-cli-auto-allow-and-harness-matrix
    title: "Wire digest-cached read-only acdd CLI auto-allow in pre_tool.rs and add 6-harness + custom-descriptor tests"
```

### task: multi-harness-plugin-export-install

```yaml
task_ref: multi-harness-plugin-export-install
target: "Implement acdd plugin export|install generating bundles for all 6 harnesses (incl. Antigravity) with read-only acdd-independent-reviewer profiles, harness-managed worktree opt-in (`ACDD_WORKTREES=external` / `git.worktrees: external` when the host harness isolates subagent workspaces natively), and lean-ctx non-interference"
max_net_loc: 440
contract_revision: 1
depends_on:
  - thin-stdio-mcp-split-from-serve
  - custom-harness-descriptors-and-cli-auto-allow
tags:
  - default
scope:
  - src/plugin/
  - src/cli/commands/mod.rs
  - src/cli/commands/plugin.rs
  - skills/acdd/
  - tests/acdd/mod.rs
  - tests/acdd/plugin/
invariants:
  - 'INV-PLUGIN-ZERO-MCP-TAX: Generated `acdd-plugin` bundles cover all 6 harnesses, keep `acdd-independent-reviewer` edit-disabled, and inject zero MCP schema tokens when `lean-ctx` or native hooks suffice.'
acceptance_criteria:
  - 'AC-3: `acdd plugin export|install` produces valid manifests for Claude Code, Codex, Cursor, Gemini CLI, OpenCode, and Antigravity, passes `lean-ctx` non-interference checks, and passes `tests/acdd/plugin/`.'
status: planned
subtasks:
  - subtask_ref: plugin-bundle-generator-six-harnesses
    title: "Build src/plugin/ and src/cli/commands/plugin.rs exporting manifests, role agents, and slash commands for all 6 harnesses"
  - subtask_ref: reviewer-profile-and-plugin-tests
    title: "Add edit-disabled acdd-independent-reviewer role bundle, lean-ctx guard, and tests/acdd/plugin/ matrix"
```

### task: workflow-examples-website-and-hooks-docs

```yaml
task_ref: workflow-examples-website-and-hooks-docs
target: "Repair skills/acdd/references/ workflow examples, replace temporary bash quiet-on-pass wrappers (`out=$(... 2>&1)`) in .acdd/workflows/{default,audit,release}.yaml and scripts/check-full-repo.sh with native `acdd validate -q` and `acdd lint eval -q`, rewrite crates/acdd-core/AGENTS.md and src/AGENTS.md under ADR 0023 (3-class model, ExtensionManifest + ExecutableIdentity cache, binary-gated config contract, 7 Gate Windows, OutputDetail + stdout/stderr contract, Class 2 hooks/mcp/plugin adapters), document acdd mcp, acdd plugin, hooks.yaml, git.* rules, and custom harnesses in docs/reference/ and website/, and verify acdd validate -q + ./website/build.sh --check"
max_net_loc: 380
contract_revision: 1
depends_on:
  - thin-stdio-mcp-split-from-serve
  - prometheus-and-otlp-pure-serializers
  - multi-harness-plugin-export-install
tags:
  - default
scope:
  - crates/acdd-core/AGENTS.md
  - src/AGENTS.md
  - .acdd/workflows/default.yaml
  - .acdd/workflows/audit.yaml
  - .acdd/workflows/release.yaml
  - scripts/check-full-repo.sh
  - skills/acdd/references/
  - docs/reference/mcp-setup.md
  - docs/reference/mcp-tools.md
  - docs/reference/hooks-and-plugin.md
  - website/
invariants:
  - 'INV-PLUGIN-ZERO-MCP-TAX: Reference docs, website pages, and workflow examples stay synchronized with live `acdd mcp`, `acdd plugin`, and `hooks.yaml` contracts.'
acceptance_criteria:
  - 'AC-3: All workflow examples in `skills/acdd/references/` pass `acdd validate`, `docs/reference/{mcp-setup,mcp-tools,hooks-and-plugin}.md` pass `acdd docs check`, and `./website/build.sh --check` exits `0`.'
status: planned
subtasks:
  - subtask_ref: fix-workflow-examples-and-reference-docs
    title: "Repair skills/acdd/references/ workflow examples and update mcp-setup.md, mcp-tools.md, and hooks-and-plugin.md"
  - subtask_ref: replace-workflow-bash-quiet-wrappers
    title: "Replace temporary bash quiet-on-pass wrappers in .acdd/workflows/{default,audit,release}.yaml and scripts/check-full-repo.sh with native acdd validate -q and acdd lint eval -q"
  - subtask_ref: update-website-hooks-and-plugin-pages
    title: "Update website/ pages for acdd mcp, hooks.yaml git.* rules, and 6-harness acdd-plugin and verify ./website/build.sh --check"
```
