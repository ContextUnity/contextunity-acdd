---
title: "ADR 0004: DomainProvider SPI and Plugin Tools"
doc_type: adr
status: accepted
date: 2026-11-17
---

# ADR 0004: `DomainProvider` SPI and Plugin Tools

## Status

Accepted. Extended for `v0.10` by [ADR 0018](0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) (typed `CodeProviderClient`, retirement of `RETIRED_MCP_TOOLS`) and [ADR 0023](0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md) (three-class extension architecture, `ExtensionManifest` / `BinaryManifestBundle`, binary-gated config, seven gate extension windows).

## Context

Hardcoding AST seam checks, documentation link checks, or language-specific heuristics directly inside `crates/acdd-state` couples the state machine to `crates/acdd-index` and forces engine edits whenever a new verification domain (OpenAPI diffs, SQL migration lints, policy checks) is added. The state engine needs a narrow, fail-closed Service Provider Interface (SPI) in `acdd-core` that supports gate checks, context injection, in-process actions, and optional MCP/CLI plugin tools.

## Decision

### 1. `DomainProvider` Trait (`crates/acdd-core/src/ports/domain.rs`)

[`DomainProvider`](../../crates/acdd-core/src/ports/domain.rs) (`Send + Sync`) defines the canonical domain boundary:

- `domain_id(&self) -> &str`
- `capabilities(&self) -> DomainCapabilities` (`actions: Vec<ActionCapability>`, `checks: Vec<CheckCapability>` (`name`, `input_schema`, `observes_changed_paths`), `context: Vec<ContextCapability>`, `tools: Vec<DomainToolDef>`, plus `requires` / `ExtensionManifest` fields in `v0.10` per [ADR 0023](0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md))
- `execute_action(&self, action: &str, params: &Value, idempotency_key: &str, req: &DomainActionReq) -> Result<DomainActionResult>` (with optional `lookup_action_result` for crash recovery when `supports_result_lookup: true`)
- `run_check(&self, check: &str, params: &Value, req: &DomainCheckReq) -> Result<DomainCheckOutcome>`
- `provide_context(&self, lens: &str, req: &DomainContextReq) -> Result<Value>` (receiving strictly domain-agnostic graph metadata in [`DomainContextReq`](../../crates/acdd-core/src/ports/domain.rs): `admitted_scope`, `max_bytes`, `path_policy`, shard-root `baseline_ref` fallback, `candidate_tree`, `rejected_claim_trees`, `reserved_task_scopes` via [`DomainTaskScope`](../../crates/acdd-core/src/ports/domain.rs), `lens_globs`, `citation_text`, and validated `with:` `params`)
- `validate_config(&self, scope: &ConfigScope<'_>) -> Result<Option<ConfigValidation>>` (optional, default `Ok(None)`): validates only configuration the provider owns, either one workspace-relative YAML file (`ConfigScope::File`) or workspace-level advisories (`ConfigScope::Workspace`). `CompositeDomainProvider::validate_config` routes a file to the first enabled provider that owns it, merges workspace findings, and reports a provider error as a failing diagnostic (never swallowed), so the CLI `acdd validate` (through `acdd_state::validate`) reports every provider finding from one path. Workflows, specs, and `acdd.yaml` stay validated by `acdd-state` / `acdd-spec`; the `code` provider owns `lint_dirs` files and unmatched rule-selector warnings.
- `call_tool(&self, tool: &str, args: &Value, req: &DomainToolReq) -> Result<DomainToolOutput>` (`Markdown(String)` | `Json(Value)`)

### 2. Fail-Closed Capability Dispatch (`CompositeDomainProvider`)

- [`CompositeDomainProvider`](../../crates/acdd-core/src/ports/composite.rs) registers all providers at startup (honoring `modules.domains.<id>` flags via `with_module_flags`).
- Registration fails closed (`WorkflowSchemaInvalid`) on invalid component names, duplicate `domain_id`, duplicate `<domain>_<name>` plugin tool names, invalid `SchemaDef` capability schemas, or any collision with the **17 built-in static MCP tools** (declared once in the `SUBSYSTEMS` table in `acdd-core` `subsystems.rs`; every built-in tool has exactly one owning subsystem or is an always-on core tool).
- **`run_check` has zero `NotApplicable` fallback**: `DomainCheckOutcome` admits strictly `Passed { summary, execution_digest_salt }` or `Failed { summary, diagnostics }`. Optional `execution_digest_salt` (such as code-map generation + live file digests) binds check freshness into `execution_digest`.
- Referencing an unregistered or disabled `call:`, `checks:`, `context:`, or `<domain>_<name>` tool fails closed with `ErrorCode::DomainCapabilityUnavailable`.

### 3. Host Providers and Thin Shim-Crate Extensions

- **Host providers ([`src/state_bridge/services.rs`](../../src/state_bridge/services.rs))**: `build_domain_providers` registers `CodeDomainProvider` (`domain_id = "code"`), `LintDomainProvider` (`domain_id = "lint"`; requires `code`), `DocsDomainProvider` (`domain_id = "docs"`), and `SpecDomainProvider` (`domain_id = "spec"`), all with `tools: []`. In `v0.10`, [ADR 0023](0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md) generalizes this contract into a uniform **three-class architecture** (Class 1 Core, Class 2 built-in domains/adapters in `acdd`, Class 3 binary-gated external binaries `acdd-{code,cas,gw,ui}` and `acdd-domain-*`) publishing typed `ExtensionManifest` entries (via `<bin> describe-manifest` `BinaryManifestBundle` cached on disk by `ExecutableIdentity`) across seven gate extension windows (`when:`, `context:`, `checks:`, `call:` normalized to `GateDef.calls: Vec<CallRef>`, `executor:`, `guidance:`, and `ExtensionSurface` CLI+MCP).
  - Replacing legacy default-blocking signature-scope heuristics, `code.external_callers` surfaces modified-signature callers non-blockingly via `ClaimResp.context_lenses`, while `code.signature_scope` remains available as an opt-in `checks:` rule.
  - Domain-specific claim context signals (`code.review_signals`, `lint.edit_pulse`, `code.external_callers`, `docs.invariants`) are declared on gates via `context: [<domain>.<lens>]` and computed strictly inside the owning `DomainProvider::provide_context` using only domain-agnostic graph metadata in `DomainContextReq`; `acdd-state` core context assembly never hardcodes code/test/review signal logic.
- **External extensions (`crates/acdd-domain-<name>` / `acdd-domain-<name>`)**: New verification domains depend solely on `acdd-core` plus an existing Rust ecosystem library (never `acdd-state` or `acdd-code`) and mount through `ExtensionManifest` under their own binary-gated `<ext>:` config block (`v0.10`; transitional `modules.domains.<name>` in `v0.9.5`). See the [Three-Class Extension & Config Architecture](../architecture/domain-extensions.md).

## Consequences

- `acdd-state` remains 100% domain-agnostic with zero dependency on `acdd-index` or external domain libraries.
- The 17 static MCP tools retain compile-time `#[tool]` schemas while `<domain>_<name>` plugin tools scale cleanly through `acdd tool <domain>_<name>` and MCP `list_tools` / `call_tool`.
- Every workflow reference to `call:`, `checks:`, `context:`, and plugin tools is verified fail-closed by `acdd validate`.
