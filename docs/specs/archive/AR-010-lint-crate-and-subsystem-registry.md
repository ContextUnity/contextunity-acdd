---
id: AR-010-lint-crate-and-subsystem-registry
title: Subsystem registry, lint contract crate, and compile-time lint feature
doc_type: contract
status: completed
depends_on:
- LN-005-rule-engine-and-heuristic-detection-rules
- LS-007-cognitive-complexity-staged-remediation
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-lint/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- crates/acdd-state/tests/
- src/
- tests/
- .acdd/lint/
- .acdd/workflows/
- .github/workflows/ci.yml
- scripts/check-full-repo.sh
- Cargo.toml
- Cargo.lock
- crates/acdd-core/Cargo.toml
- crates/acdd-index/Cargo.toml
- crates/acdd-state/Cargo.toml
- docs/adr/
- docs/architecture/
- docs/reference/
- docs/milestones/AGENTS.md
- docs/milestones/AR-010-lint-crate-and-subsystem-registry.md
- AGENTS.md
- src/AGENTS.md
- crates/acdd-core/AGENTS.md
- crates/acdd-index/AGENTS.md
- crates/acdd-state/AGENTS.md
- skills/acdd/
- website/
- INSTALL.md
- ROADMAP.md
- CHANGELOG.md
invariants:
- 'INV-SUBSYSTEM-REGISTRY-SINGLE-OWNER: Every built-in subsystem, its MCP tools, provider domain, CLI command groups, requirements, preset membership, and Cargo feature are declared once in the `acdd-core` subsystem registry; every enablement decision on every surface (MCP tool listing and dispatch, CLI command groups, built-in providers, index pipeline) reads typed subsystem ids from one resolved set, and no surface keeps its own tool list, prefix match, special case, or string-typed subsystem lookup.'
- 'INV-COMPILED-OUT-FAIL-CLOSED: A subsystem whose Cargo feature is absent is off. Explicit enablement in configuration or a workflow requirement for its checks fails with `FEATURE_NOT_COMPILED`; a preset default skips it and reports it as compiled out; a CLI or MCP call into it returns `FEATURE_NOT_COMPILED`. Code-map metadata records the compiled capability set (language profiles and compiled subsystems), and an index built with a different set is refused by the strict reader and rebuilt by the writer.'
- 'INV-LINT-CONTRACT-CRATE: `crates/acdd-lint` depends only on `acdd-core` and the serde/serde_json/serde_yaml/schemars family (plus a safe Rust YAML position/event parser if needed, with `#![forbid(unsafe_code)]` and zero `unsafe_libyaml` FFI); it is the single owner of rule, selector, built-in declaration, settings, lint-file, and `acdd-rule` YAML contracts (including the rule-entry position owner); it never depends on `acdd-spec`, `acdd-index`, `acdd-state`, rusqlite, tree-sitter, or pulldown-cmark. `acdd-core` owns no lint rule, selector, settings, or catalog contract and keeps only the graph fact vocabulary that index producers and lint selectors share; `acdd-state` never depends on `acdd-lint`.'
- 'INV-LINT-LIVE-CONFIG: Lint evaluators, governance summaries, and file-domain analysis receive the lint configuration from their caller and never read it from code-map metadata; the index identity includes lint zone definitions and excludes lint rules, settings, and allow lists.'
- 'INV-STATE-CHECKS-BY-CAPABILITY: `acdd-state` reaches every check, lint included, only through declared `DomainProvider` capabilities and contains no qualified check-name literal and no lint-file parsing.'
acceptance_criteria:
- 'AC-01: GIVEN configurations that enable and disable subsystems through presets and explicit `modules` entries, WHEN MCP `list_tools`, MCP tool calls, CLI command groups, built-in domain providers, and the index pipeline decide enablement, THEN all of them agree; every built-in MCP tool belongs to exactly one subsystem (or to the always-on core tools), a call to a disabled subsystem returns `FEATURE_DISABLED` naming it, enabling a subsystem whose required subsystem is off fails closed naming the requirement (generalizing today''s blackboard-requires-state rule), and adding a tool or provider to the registry is the only change needed for every surface to see it.'
- 'AC-02: GIVEN a gate check whose provider declares that it observes changed paths and one that does not, WHEN submit evaluates proof freshness, THEN the first is invalidated by changed paths exactly as `code.lint` is today and the second is not, and renaming or adding such a check requires no change in `acdd-state`.'
- 'AC-03: GIVEN an indexed workspace, WHEN only a lint rule, a `settings:` entry, or an allow entry changes, THEN the next index update is incremental (the index generation is not cold-rebuilt), the lint gate proof becomes stale, and `acdd lint`, search and inspect governance, and file-domain analysis report the new configuration immediately; WHEN a lint zone definition changes, THEN the index rebuilds as today; and no lint surface returns results from a configuration that differs from the live lint files.'
- 'AC-04: GIVEN an invalid `.acdd/lint/*.yaml` file and a rule whose selector matches nothing, WHEN `acdd validate` runs for the workspace or for that single file through every surface that runs validation, THEN every surface returns the same findings from one validation path, and no host code patches the validation summary after the fact.'
- 'AC-05: GIVEN this repository before and after the lint contracts move into `acdd-lint`, WHEN `acdd lint --categories all`, `acdd lint --list-rules`, `acdd lint eval`, `acdd validate`, and `acdd docs check` run, THEN they report identical results; the commitment fence rejects an `acdd-lint` dependency outside its allowed set and any `acdd-state` or `acdd-core` dependency on `acdd-lint`; the workspace configuration type carries no lint field; and no compatibility re-export of the old lint paths remains.'
- 'AC-06: GIVEN a workflow whose gate declares the former `code.lint` check or `code.edit_pulse` lens, WHEN the workflow is loaded or validated, THEN it fails closed with a migration hint naming the `lint` domain replacement (no alias); GIVEN `lint` disabled while `code` is enabled, WHEN `acdd lint` or `code_map_lint` is called, THEN it returns `FEATURE_DISABLED` while every code tool keeps working; GIVEN `lint` enabled with `code` disabled, THEN configuration loading fails closed naming the requirement; GIVEN `docs` disabled with `lint` enabled, THEN lint reports the skipped documentation categories instead of returning silently empty.'
- 'AC-07: GIVEN a binary built without the `lint` feature, WHEN configuration explicitly enables `lint` or a workflow requires a lint check, THEN loading or validation fails with `FEATURE_NOT_COMPILED`; WHEN a preset includes `lint`, THEN it is off and reported as compiled out by `code_map_overview`, `acdd guide`, and `acdd validate`; WHEN `acdd lint` or `code_map_lint` is called, THEN it returns `FEATURE_NOT_COMPILED`; and GIVEN a code map built by a binary with a different compiled language or subsystem set, WHEN the strict reader opens it, THEN it is refused, and the writer rebuilds it cold.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
closure:
  status: completed
  closed_at: 2026-12-17T17:43:51.276Z
  target_base: dev
  target_base_commit: ac349d91ac3b809027bcc5416a6ac9aca91d7a5c
  task_receipts:
    lint-contract-crate:
      run_id: AR-010-lint-crate-an-20261217111427-22467-1
      node_cursor: root:lint-contract-crate.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-crate
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 6e455016dbf8b59eb530a708494132a512b78068
      committed_oid: 431763069c8eeb08d7bee531bbc983f297cce419
      accepted_at: 2026-12-17T14:46:24.136Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    lint-feature-and-compiled-capability:
      run_id: AR-010-lint-crate-an-20261217111427-22467-1
      node_cursor: root:lint-feature-and-compiled-capability.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-feat
      claim_revision: 1
      contract_revision: 3
      candidate_tree: b9749546b19614fdfc5d5b39d106321b8b319c48
      committed_oid: 569c21f6ddd717ad8aceca1a63f2af081650be7d
      accepted_at: 2026-12-17T17:12:47.668Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    lint-subsystem-and-provider:
      run_id: AR-010-lint-crate-an-20261217111427-22467-1
      node_cursor: root:lint-subsystem-and-provider.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-lsp
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 480397467eac7db9742641ac6e4c35e464820d08
      committed_oid: eb5bbb5c171f8f09d0c1b92214312cf719e8fec1
      accepted_at: 2026-12-17T15:41:20.990Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    live-lint-config:
      run_id: AR-010-lint-crate-an-20261217111427-22467-1
      node_cursor: root:live-lint-config.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-llc
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 1f5f9bcd7b356cbf63f5d3e010efbe310541dee3
      committed_oid: c50dd6bee92d4d7811a27e4dc680611084fb6a0d
      accepted_at: 2026-12-17T13:36:17.301Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    subsystem-registry:
      run_id: AR-010-lint-crate-an-20261217111427-22467-1
      node_cursor: root:subsystem-registry.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-sr
      claim_revision: 1
      contract_revision: 1
      candidate_tree: a6d05d57e0d30a17d04b120a757a2a8fea9ac0c0
      committed_oid: e92b0ee17676b91dd5c206f7c3b586a2fafb67aa
      accepted_at: 2026-12-17T12:45:28.365Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    validate-config-hook:
      run_id: AR-010-lint-crate-an-20261217111427-22467-1
      node_cursor: root:validate-config-hook.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-vch
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 95d57e32d794ac2a53f94f3bddc02a795688776e
      committed_oid: ae2184114beb3e33474c201459bc745e26a85d2a
      accepted_at: 2026-12-17T13:33:37.929Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - 'AR-010 blueprint decisions. (1) Registry: one static per-subsystem declaration table in acdd-core subsystems.rs (id, aliases, preset membership, requires, MCP tools, provider domain + built-in check/lens names, CLI groups, cargo_feature slot); SubsystemRegistry (the modules: config DTO) resolves enablement over config x workflow requirements x compiled set (data; defaults to all declared until W4). Existing typed query + subsystem_id_for_tool signatures stay so out-of-scope acdd-state workflow callers are untouched; BUILTIN_MCP_TOOLS, prefix match, blackboard special case, and host provider-id list are derived from the table. Weighed: trait-object registry per subsystem (rejected: needs host types in core, breaks INV-CORE-LEAF) and keeping lists + parity test (rejected: P9 is exactly the parity drift). (2) acdd_search is an always-on core tool; per-scope FEATURE_DISABLED stays inside it. (3) Requirements: explicit enable (modules.enabled or workflow required) of a subsystem whose requirement is off fails closed naming the requirement; preset-implied subsystems with an off requirement resolve off and are reported. Blackboard explicit-enable with state off changes from silent-off to fail-closed (CHANGELOG note). (4) Submit freshness: CheckCapability gains a declared observes-changed-paths flag (ADR 0004); acdd-state reads it from provider capabilities, no check-name literal. (5) docs.* non-rule keys: built-in lens/check names declared in the registry; docs provider reads them in W0; acdd-lint is_non_rule_key reads them in W2. (6) Lint config enters acdd-index as caller data via db facade/eval entry points that already receive the adapter; persisted-metadata fallback deleted (readers found beyond P3: db/lint/mod.rs, eval.rs, edit_pulse/rules.rs, symbols/search/mod.rs, catalog enforced_invariant_ids). (7) Validation hook: optional validate_config capability on DomainProvider, composite routes by owned path; acdd-state keeps workflow/spec/acdd.yaml. (8) acdd-lint: pure crate on acdd-core + serde/serde_yaml/schemars only, hand-written safe position scanner (no new external dep), forbid(unsafe_code); zones reach index identity as caller data after the Adapter lint field is removed. (9) Live-path deltas vs spec scope: crates/acdd-core/src/ports.rs is now the directory module crates/acdd-core/src/ports/ -> subsystem-registry and validate-config-hook extend-scope to it; acdd_spec load_ws_adapter alias lives in crates/acdd-spec/src/roadmap/ and acdd-state tests use acdd_core::lint::lint_check_input_schema -> lint-contract-crate extend-scope to crates/acdd-spec/src/roadmap/ and crates/acdd-state/tests/ (fakes declare their own schema; no acdd-state dev-dep on acdd-lint). W0 scope overlap only on docs/reference/configuration.md (subsystem-registry owns the modules section, live-lint-config the lint/identity paragraphs). Protected paths per D-2 only.'
    - 'AR-010 blueprint R2 (closes #1917; supersedes #1916 where conflicting). (1) live-lint-config: CodeMapReader holds only a DB connection, so lint config is an explicit caller argument; host callers src/cli/dispatch_code.rs (inspect/search), src/state_bridge/mod.rs (dispatch_analyze file domains), src/state_bridge/overview.rs (overview governance), src/state_bridge/docs_domain/mod.rs (enforced_invariant_ids takes whole resolved config) are admitted via one extend-scope at claim and only pass config down. Sequencing: live-lint-config is dispatched only after subsystem-registry is delivered+integrated (wave 0b), so dispatch_code.rs, docs_domain/mod.rs and docs/reference/configuration.md are never edited concurrently; it may run in parallel with validate-config-hook (wave 1), which must not edit src/state_bridge/code_domain/lint.rs. (2) subsystem-registry: admit crates/acdd-state/src/usecases/verify/mod.rs (observe_scope -> save_none_verify_paths, ScopeObservation.lint_paths) via extend-scope; changed-path observation keyed on the provider CheckCapability flag on both submit and save:none verify paths, with a verify-freshness row. Budgets, owners, invariants unchanged.'
    - '{"approved_max_net_loc": 900, "reason": "Replacing unsafe_libyaml FFI with a safe #![forbid(unsafe_code)] YAML position scanner (~490 LOC) plus crates/acdd-lint module split and load_workspace wiring accounts for +834 net prod LOC; anticipated in blueprint #1916."}'
    - 'Clarification on #1954: AR-010 removes the direct unsafe-libyaml FFI dependency from Cargo.toml and crates/acdd-core/Cargo.toml and enforces #![forbid(unsafe_code)] on crates/acdd-lint. Replacing serde_yaml (which pulls transitive unsafe-libyaml in Cargo.lock) is explicitly out of scope per ADR 0016 (''no direct dependency'') and blueprint #1916. Candidate tree 6e455016 already passed arch_review (Opus).'
    - '{"approved_max_net_loc": 400, "reason": "New LintDomainProvider module scaffolding (~290 LOC), AC-06 docs-category gating + skip reporting, and arch/{mod,edges,predicates,contracts,cycles}.rs split headers (~57 LOC) account for +338 net prod LOC."}'
    - '{"approved_max_net_loc": 550, "decision": "Full optional acdd-lint feature (Option 1, preserving 100% of AC-07): (1) Move non-lint shared helpers out of db/lint/ (dead_tails, duplicates, normalize_sig/public_callable_nodes/changed_public_signatures/source_test_spans, document_diagnostics_paged) into non-lint db modules (~0 net LOC, pure moves). (2) Define a tiny cfg-gated type alias/stub LintConfig in acdd-index (#[cfg(feature = \"lint\")] pub type LintConfig = acdd_lint::ArchitectureConfig; #[cfg(not(feature = \"lint\"))] #[derive(Debug, Clone, Default)] pub struct LintConfig;) so non-lint callers (OverviewOptions, GraphQueryOptions, AnalyzeRequest, FederatedSearch, dispatch_code, code_tools, state_bridge) keep uniform Option<&LintConfig> signatures with near-zero #[cfg] churn. (3) Set default-features = false on root acdd-index dependency and wire lang-* + lint features cleanly so --no-default-features --features lang-rust genuinely excludes acdd-lint and unused language grammars."}'
    deferred_findings:
    - 'arch_review R2 deferred (non-blocking): (1) code/docs/spec providers still pick input_schema and lens scope_mode via match on table name strings with a wildcard fallback; a renamed table entry silently gets SchemaDef::object(). Consider a provider-side parity assertion or per-check schema binding. (2) SubsystemRegistry::is_subsystem_enabled recomputes resolve() per call (6-row table, trivial cost); a cached resolved set on Adapter load would make ''resolve once'' literal. (3) Out of scope: src/cli/validate.rs:38 still uses is_enabled(SubsystemId::Code.as_str()); src/cli/lint.rs lint group stays on SubsystemId::Code until lint-subsystem-and-provider. (4) Explicit blackboard:true with state:false now fails closed (user-visible behavior change) - route to CHANGELOG during the handoff docs scan.'
    - acdd-state/src/validate.rs:478 still sets LinkedWorkspace{lint:false} (struct literal; LinkedWorkspace has no Default, schema.rs reserved by live-lint-config). Remove when lint-contract-crate reshapes LinkedWorkspace / adds Default, to fully clear lint vocabulary from acdd-state.
    - 'lint-subsystem-and-provider arch_review PASS deferred (non-blocking): (1) src/state_bridge/code_domain/common.rs CodeDomainProvider doc comment still lists lint.lint as a code-provider check; (2) src/state_bridge/overview.rs active_runs assembles its own code/lint/docs provider list instead of reusing services::build_domain_providers (pre-existing pattern); (3) tests/mcp/lint_surface.rs lint:false row does not assert other code_map_* tools stay listed; (4) code_map_query lint flag and overview governance are not gated on SubsystemId::Lint; (5) markdown lint renderer does not print skipped_categories (src/format/lint.rs reserved for lint-feature-and-compiled-capability).'
    - 'lint-feature arch_review deferred (non-blocking, for milestone tasks): (1) crates/acdd-index/src/lib.rs crate-wide cfg_attr(not(lint), allow(dead_code)) contradicts workspace clippy allow_attributes=deny (CONTRIBUTING: narrow expect, never allow); fold into the single-language clippy blueprint_gap task from #1977 (cfg-gate lint-only facts or expect). (2) crates/acdd-index/src/db/reader/diagnostics.rs:238-241 duplicated comment + duplicated #[cfg(feature = "lint")] attribute (harmless, cosmetic). (3) acdd_core ResolvedSubsystems::compiled() falls back to all-declared when the host never calls install_compiled: correct for the acdd binary (run_from_env installs first; cfg(not(lint)) handlers still return FEATURE_NOT_COMPILED), but an embedder skipping run_from_env would see acdd-state workflow validation treat lint as compiled. (4) refs.rs ensure_compiled(domain) parses the provider-domain string as a SubsystemId (works since lint domain == id; mirrors pre-existing is_subsystem_effectively_enabled(domain)). (5) Error text renders ''FEATURE_NOT_COMPILED: ... FEATURE_NOT_COMPILED: ...'' (double prefix), same pre-existing pattern as FEATURE_DISABLED. (6) cargo check --no-default-features --features lang-rust --all-targets fails in integration tests that import acdd_lint; CI cells intentionally cover check + --lib only (ADR 0016 consequences).'
    - 'integration_review deferred (non-blocking): (1) MCP request path parses .acdd/lint twice per request: scanner::load_adapter -> load_workspace parses lint for zones then discards it, and McpServer::lint()/domain provider assembly reparses (src/mcp/server/types.rs). Return (Adapter, LintConfig) once at the request boundary. (2) acdd-state submit/freshness.rs + verify/mod.rs still name the changed-path vector ''lint''/''lint_paths'' (ScopeObservation.lint_paths); rename to observed_paths to finish clearing lint vocabulary from acdd-state. (3) Carry-over from #1979/#1984: crate-wide cfg_attr(not(lint), allow(dead_code)) in acdd-index and 14 pre-existing lang-rust-only warnings; run_tests node has no recorded proof (verified: [], accepted tree 0000) - this review re-ran ./scripts/check-full-repo.sh on HEAD dddb1445 tree: Linux+macOS exit 0, leaks 61=61 / 22=22.'
  metrics_summary:
    decisions_count: 6
    deferred_findings_count: 5
    failed_traces: 0
    passed_traces: 35
    task_receipts_count: 6
    tasks_cancelled: 0
    tasks_completed: 6
    tasks_total: 6
    total_claims: 61
    total_review_cycles: 4
    total_traces: 38
---

# AR-010: Subsystem registry, lint contract crate, and compile-time lint feature

Owner decisions 2026-12-12 (blackboard #1318 of run `LN-005-rule-engine-a-20261212175752-3163376-1`) approve the design that this milestone executes. A read-only survey of `dev` at `53d60e6b` plus the `LN-005` wave 0 candidate found:

| # | Problem | Where |
|---|---|---|
| P1 | Lint is a domain inside the leaf `acdd-core` crate, and every configuration load parses `.acdd/lint` into the workspace configuration type | `crates/acdd-core/src/lint.rs`, `crates/acdd-core/src/lint/`, `crates/acdd-core/src/config/loader.rs` |
| P2 | Lint configuration is part of the index identity, so editing a lint rule forces a cold reindex | identity digest in `crates/acdd-core/src/config/loader.rs`, consumed by `crates/acdd-index/src/pipeline/delta.rs` |
| P3 | Lint has two sources of truth: evaluators and reader governance fall back to the lint configuration persisted in code-map metadata | `crates/acdd-index/src/db/lint/catalog/rules.rs`, `db/reader/search.rs`, `db/reader/inspect.rs`, `db/symbols/search/`, `db/analyze/file_domains.rs` |
| P5 | Core mirrors index vocabularies (`LintEdgeKind`, `LintEdgeConfidence`) | `crates/acdd-core/src/lint.rs`; `LN-005` waves 4–5 replace the mirrors with one core fact vocabulary (owner decision D-4) |
| P6 | `acdd-state` knows lint by name: submit freshness matches the `code.lint` literal, and validation parses lint files | `crates/acdd-state/src/usecases/submit/freshness.rs`, `crates/acdd-state/src/validate.rs` |
| P7 | `acdd validate` is assembled in two places: the host CLI appends unmatched-selector warnings and patches the summary | `src/cli/validate.rs` |
| P8 | There is no `lint` subsystem: `code_map_lint` is owned by `code` through a name prefix, and documentation-category lint is not gated by `docs` | `crates/acdd-core/src/subsystems.rs`, `src/cli/lint.rs`, `src/cli/docs_check.rs` |
| P9 | Subsystem facts live in several hand-maintained places: `BUILTIN_MCP_TOOLS`, the tool-to-subsystem prefix match (which leaves `acdd_search` unowned), the blackboard special case, the built-in provider list, and string-typed `is_enabled` lookups next to typed ones | `crates/acdd-core/src/ports.rs`, `crates/acdd-core/src/subsystems.rs`, `src/state_bridge/common.rs`, `src/state_bridge/services.rs`, `crates/acdd-index/src/reader/mod.rs`, `crates/acdd-index/src/pipeline/`, `crates/acdd-index/src/scanner/` |
| P10 | The compiled capability (language profiles, features) is not part of the index identity, so a binary with fewer languages reads an index built by a full binary | code-map metadata keys in `crates/acdd-index/src/db/commitments/`, `crates/acdd-index/src/db/reader/open.rs` |
| P11 | The `acdd-rule` block contract is split: `docs.rs` owns both the Markdown fence discovery and the YAML rule validation | `crates/acdd-index/src/docs.rs` (`LN-005` wave 6 moves the rule-entry position owner into the core lint contract module) |

## Target shape

The crate DAG gains one pure library crate. `acdd-lint` holds the lint contracts and configuration layer: closed lint enums, rule and selector contracts, rule examples, the allow file, built-in rule declarations and the settings resolver, lint-file loading, and `acdd-rule` YAML validation. It depends only on `acdd-core`. The evaluators stay in `acdd-index/src/db/lint/` behind a `lint` Cargo feature, because they are SQL-confined fact queries over index internals (owner decision D-1). `acdd-core` keeps the graph fact vocabulary that index producers and lint selectors share (D-4). `acdd-state` keeps reaching lint only through `DomainProvider` capabilities.

One subsystem registry in `acdd-core` declares, per subsystem, its id, preset membership, requirements, MCP tools, provider domain, CLI command groups, and Cargo feature. The host resolves enablement once per adapter load from the configuration, the compiled subsystem set (passed in as data, so `acdd-core` stays feature-free), and workflow requirements. `lint` becomes a subsystem that requires `code`, with its own provider domain (D-3).

The design was weighed against a full lint crate over an index fact API (rejected: it needs either a SQLite leak or a wide pass-through port, and creates a cycle with reader governance), keeping lint in `acdd-core` with only feature gates (rejected by D-1: core keeps a growing domain and a lint field on the workspace configuration), moving lint contracts into `acdd-index` (rejected: validation would need the parser stack), and a plugin-process lint provider (rejected: lint needs snapshot-consistent in-process index access).

Non-goals: no move of the evaluators out of `acdd-index` (revisit after `LS-006` lands typed language facts, if evaluators then read only a narrow set of deep fact queries); no `docs` or `state` compile-time feature (D-7: the registry keeps a documented `cargo_feature` slot for them, and a later milestone decides after `lint` measures the binary-size effect); no change to rule semantics, lint output, or index content other than the identity and capability metadata; no aliases for renamed checks or lenses.

## Protected paths

Owner decision D-2 authorizes changes to the root `Cargo.toml`, `Cargo.lock`, `crates/*/Cargo.toml`, and `.acdd/workflows/**` for the tasks in this milestone that need them, and only for the purposes stated in each task: `lint-contract-crate` (new crate and dependency edges), `lint-subsystem-and-provider` (workflow check rename), and `lint-feature-and-compiled-capability` (Cargo features and CI cells). Every other task keeps these paths off-limits.

## Sequencing

Owner decision 2026-12-13 (supersedes D-8): this milestone runs in the next release wave, after `v0.9.1` ships (`LN-005` → `AR-008` → `AR-009` → `LS-007`). `AR-008` `walk-policy-and-registries` gave its MCP tool-grouping and rule-id registry clauses to this milestone (D-6). `AR-009` `core-and-spec-design-depth` therefore runs before `lint-contract-crate`; this task moves whatever lint wrappers remain in `acdd-core` at that point. `lint-contract-crate` is the only task that re-paths many files; schedule it when no other run has `crates/acdd-core/src/lint*` or `crates/acdd-index/src/db/lint/` in scope.

## Tasks in this milestone

### task: subsystem-registry

```yaml
task_ref: subsystem-registry
target: Replace BUILTIN_MCP_TOOLS, the tool-to-subsystem prefix match, the blackboard special case, the built-in provider id list, and string-typed subsystem lookups with one subsystem declaration table and one resolved enablement set in acdd-core, read through typed subsystem ids by MCP tool listing and dispatch, CLI command-group guards, built-in provider assembly, and the index pipeline; give every built-in MCP tool one owner; and replace the code.lint name match in acdd-state submit freshness with a declared changed-path capability on checks
scope:
- crates/acdd-core/src/subsystems.rs
- crates/acdd-core/src/ports/
- crates/acdd-core/src/lint/settings.rs
- crates/acdd-index/src/reader/mod.rs
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/scanner/
- crates/acdd-state/src/usecases/submit/
- crates/acdd-state/src/usecases/verify/mod.rs
- crates/acdd-state/tests/
- src/mcp/tools/dispatch.rs
- src/mcp/tools/mod.rs
- src/cli/mod.rs
- src/cli/dispatch_code.rs
- src/cli/dispatch_state.rs
- src/state_bridge/common.rs
- src/state_bridge/services.rs
- src/state_bridge/code_domain/mod.rs
- src/state_bridge/docs_domain/
- src/state_bridge/spec_domain.rs
- src/engine/
- tests/acdd/support.rs
- tests/mcp/
- docs/adr/0004-domain-provider-spi-and-plugin-tools.md
- docs/architecture/domain-extensions.md
- docs/reference/configuration.md
- docs/reference/mcp-tools.md
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-010-lint-crate-an-20261217111427-22467-1
  node_cursor: root:subsystem-registry.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-sr
  claim_revision: 1
  contract_revision: 1
  candidate_tree: a6d05d57e0d30a17d04b120a757a2a8fea9ac0c0
  committed_oid: e92b0ee17676b91dd5c206f7c3b586a2fafb67aa
  accepted_at: 2026-12-17T12:45:28.365Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~350` net prod LOC (mostly replacement of the scattered lists; about 25 files). Absorbs `AR-008` `walk-policy-and-registries` "tool groupings from `BUILTIN_MCP_TOOLS`" (D-6). No new subsystem yet; `acdd lint` keeps its current `code` gate in `src/cli/lint.rs` until `lint-subsystem-and-provider` moves it, which keeps this task's scope disjoint from `live-lint-config`. Record the changed-path check capability in ADR 0004. Reference pattern: the existing `FEATURE_DISABLED` error and hint shape and the blackboard-requires-state rule. Edge cases: an unknown subsystem id in configuration fails validation listing the declared ids; a plugin tool registered through `domains.<name>` keeps its current enablement; `acdd_search` gets an explicit owner (decide at blueprint whether it is a core tool or belongs to `code` and `docs`); the CLI keeps every subcommand registered so `--help` is stable, and only dispatch is guarded. Derive the `docs.*` non-rule exclusion list in core from this registry (or retire the shared `docs.` namespace) so lens/check names have one owner (LN-005 blackboard #1324 D2).

### task: live-lint-config

```yaml
task_ref: live-lint-config
target: Make lint evaluators, reader governance, and file-domain analysis take the lint configuration from their caller, delete the fallback to the configuration persisted in code-map metadata, and limit the lint part of the index identity to zone definitions so editing lint rules, settings, or allow entries no longer forces a cold reindex while the lint gate proof still goes stale
scope:
- crates/acdd-core/src/config/
- crates/acdd-index/src/db/
- crates/acdd-index/src/reader/mod.rs
- src/state_bridge/code_domain/lint.rs
- src/state_bridge/mod.rs
- src/state_bridge/overview.rs
- src/state_bridge/docs_domain/mod.rs
- src/cli/lint.rs
- src/cli/dispatch_code.rs
- src/mcp/tools/code_tools.rs
- tests/core/
- tests/core.rs
- tests/common/mod.rs
- tests/incremental/directory_slice.rs
- tests/languages/html/browser_templates/assets.rs
- tests/languages/python/frameworks/import_provenance.rs
- tests/mcp/mode_aware_read.rs
- tests/mcp/tool_evolution/mcp_boundaries/tasks_and_workspace.rs
- tests/mcp/cache_isolation.rs
- tests/mcp/harness_contract.rs
- tests/mcp/freshness.rs
- tests/mcp/freshness/incremental_freshness.rs
- tests/mcp/freshness/inventory_and_adapter_progression.rs
- tests/mcp/freshness/manifest_freshness.rs
- tests/mcp/context/entrypoints_and_delta.rs
- tests/query_context.rs
- tests/query_context/symbol_context.rs
- tests/query_context/diagnostics_and_source/analyze_modes.rs
- tests/query_context/diagnostics_and_source/overview_and_pagerank.rs
- tests/query_context/linked_workspaces.rs
- tests/query_context/selector_ergonomics.rs
- docs/architecture/indexing.md
- docs/reference/acdd.md
- docs/reference/configuration.md
depends_on:
- subsystem-registry
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-010-lint-crate-an-20261217111427-22467-1
  node_cursor: root:live-lint-config.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-llc
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 1f5f9bcd7b356cbf63f5d3e010efbe310541dee3
  committed_oid: c50dd6bee92d4d7811a27e4dc680611084fb6a0d
  accepted_at: 2026-12-17T13:36:17.301Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~250` net prod LOC (owner decision D-5). Reference pattern: the live lint digest in `src/state_bridge/code_domain/lint.rs`, which already hashes `acdd.yaml` and the lint files and remains the lint freshness source. Verify at blueprint whether any reader beyond those listed in P3 reads the persisted lint configuration. Edge cases: a lint-only edit leaves the index generation unchanged but invalidates the lint proof; a zone-definition edit rebuilds as today because extracted documentation stores zone names; a caller with no lint configuration (lint off) gets governance-free reader output, not stale persisted rules; an existing code map whose identity still includes lint rules is rebuilt once by the identity change, not migrated. After the metadata fallback is gone, `enforced_invariant_ids` takes the caller's whole resolved lint configuration instead of `config_rules` plus persisted settings (LN-005 blackboard #1324 D1). Document in `docs/reference/configuration.md` that the checkout adapter reader drops keys removed from the schema rather than failing (LN-005 blackboard #1330 E2). Optionally share one `VerifiedSourceCache` across `evaluate_arch_rules` and `collect_heuristic_violations` in `db/lint/mod.rs` (LN-005 blackboard #1402).

### task: validate-config-hook

```yaml
task_ref: validate-config-hook
target: Add one optional configuration-validation capability to the DomainProvider SPI, route lint-file validation and workspace unmatched-selector warnings through the lint provider so acdd validate returns the same findings on every surface from one path, and delete the lint-file handling in acdd-state validation and the summary patching in the host validate command
scope:
- crates/acdd-core/src/ports/
- crates/acdd-state/src/validate.rs
- crates/acdd-state/src/usecases/
- crates/acdd-state/tests/
- src/cli/validate.rs
- src/state_bridge/code_domain/
- src/mcp/tools/state_tools.rs
- tests/acdd/
- docs/adr/0004-domain-provider-spi-and-plugin-tools.md
- docs/reference/cli.md
- docs/reference/tasks.md
depends_on:
- subsystem-registry
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-010-lint-crate-an-20261217111427-22467-1
  node_cursor: root:validate-config-hook.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-vch
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 95d57e32d794ac2a53f94f3bddc02a795688776e
  committed_oid: ae2184114beb3e33474c201459bc745e26a85d2a
  accepted_at: 2026-12-17T13:33:37.929Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~150` net prod LOC. Amend ADR 0004 with the validation capability (a sibling of check and context capabilities, not a new subsystem). Workflows, specs, and `acdd.yaml` stay validated by `acdd-state` and `acdd-spec`; providers validate only the files they own. Reference pattern: the existing `run_check` / `provide_context` capability dispatch in the composite provider. Edge cases: single-file validation of a lint file and of a non-lint file; no provider registered for a file (no findings, no error); a provider validation failure is reported as a finding, not swallowed.

### task: lint-contract-crate

```yaml
task_ref: lint-contract-crate
target: Create crates/acdd-lint (#![forbid(unsafe_code)]) as the single owner of lint contracts and configuration (closed lint enums, rule and selector contracts, rule examples, allow file, built-in declarations and settings resolver split along domain seams, lint-file loading, acdd-rule YAML validation and a safe Rust rule-entry position scanner replacing unsafe_libyaml FFI), move them out of acdd-core and out of the docs.rs YAML validation, delete the lint field from the workspace configuration so WorkspaceServices loads lint configuration through acdd-lint, re-path every consumer without compatibility re-exports, remove any vocabulary-mirror leftovers that LN-005 did not delete, extend the commitment dependency fence, and record ADR 0016 amending ADR 0001
scope:
- Cargo.toml
- Cargo.lock
- crates/acdd-lint/
- crates/acdd-core/src/
- crates/acdd-core/Cargo.toml
- crates/acdd-core/AGENTS.md
- crates/acdd-index/src/
- crates/acdd-index/Cargo.toml
- crates/acdd-index/AGENTS.md
- crates/acdd-spec/src/
- crates/acdd-state/tests/
- src/
- tests/
- .acdd/lint/
- docs/adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md
- docs/adr/0001-crate-dag-and-layer-boundaries.md
- docs/adr/README.md
- docs/architecture/
- AGENTS.md
- src/AGENTS.md
- crates/acdd-state/AGENTS.md
extended_scope:
- path: crates/acdd-state/src/usecases/deps
  reason: 'acdd_spec::discovery::load_ws_adapter alias removal (slice: drop alias, call config owner directly) forces re-path of its acdd-state callers external.rs and syntax.rs'
depends_on:
- live-lint-config
- validate-config-hook
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-010-lint-crate-an-20261217111427-22467-1
  node_cursor: root:lint-contract-crate.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-crate
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 6e455016dbf8b59eb530a708494132a512b78068
  committed_oid: 431763069c8eeb08d7bee531bbc983f297cce419
  accepted_at: 2026-12-17T14:46:24.136Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | **Budget**: `~150` net new prod LOC, excluding moved lines (about 2.2k lines move; about 41 production files and 77 test references are re-pathed). **Protected paths** (root `Cargo.toml`, `Cargo.lock`, `crates/acdd-core/Cargo.toml`, `crates/acdd-index/Cargo.toml`): authorized by owner decision D-2 for the new crate and its dependency edges only. ADR 0016 records the five-crate DAG and the milestone invariants, amends `INV-CORE-LEAF` and `INV-STATE-NO-INDEX` (including their `acdd-rule` blocks) in ADR 0001, and adds lint configuration to the `INV-SINGLE-OWNER` list in `docs/architecture/modularity.md`. Add `crates/acdd-lint/AGENTS.md` and route it from root `AGENTS.md` and `src/AGENTS.md`. The `LN-005` fact vocabulary in `acdd-core` contracts stays in core (D-4); this task only deletes leftovers of the old mirrors. Keep the new crate's version in sync with the workspace. Run workspace-wide `duplicates` and `dead_tails` after the move. Edge cases: `acdd-rule` blocks in documentation keep their fence discovery in `docs.rs` and their YAML validation in `acdd-lint`, with identical error text and line numbers; a lint-file error reported by `acdd validate` is unchanged. Folded LN-005 W0 leftovers and layer cleanups: split `lint/settings.rs` (~739 prod LOC) along domain seams (`settings/` submodules: common settings, built-in rule options, validation/migration) during the move; remove `DerefMut` from `RuleSettings` so settings change only through validation; fold the id/option checks in `parse_settings` into the single `RuleSettings::validate`; keep one schema-error constructor (`config_schema_err` vs `schema_invalid`); move `config/lint_file.rs` under the lint contracts (LN-005 blackboard #1321 A3, #1324 D3). Drop the `acdd_spec::discovery::load_ws_adapter` re-export alias and call the config owner directly (LN-005 blackboard #1330 E3). Replace the hand-written `unsafe_libyaml` FFI parser in `lint/positions.rs` with a safe Rust YAML event/position scanner (`#![forbid(unsafe_code)]`, removing `unsafe_libyaml` from `acdd-core/Cargo.toml`), preserving shadowed scalar-anchor clearing with a regression row (LN-005 blackboard #1488, #1489). Moving the lint contracts out of `acdd-core` must leave `crates/acdd-core/src` below the `wide_directory` limit (AR-009 blackboard #1752).

### task: lint-subsystem-and-provider

```yaml
task_ref: lint-subsystem-and-provider
target: 'Add lint as a subsystem that requires code, owns code_map_lint and the acdd lint command group, and has its own provider domain: split the lint check, the edit-pulse lens, and the live lint digest out of the code provider into a lint provider, rename the workflow check and lens into the lint domain with a fail-closed migration hint for code.lint and code.edit_pulse and no aliases, gate documentation-category lint on docs with explicit skip reporting, and make host and index rule-id lists read the acdd-lint built-in declarations'
scope:
- crates/acdd-core/src/subsystems.rs
- crates/acdd-state/src/workflow/
- crates/acdd-state/tests/
- crates/acdd-index/src/db/lint/
- src/state_bridge/
- src/cli/
- src/mcp/tools/
- src/engine/guide.rs
- .acdd/workflows/
- tests/
- docs/reference/
- docs/architecture/specification-and-design-lifecycle.md
- docs/architecture/domain-extensions.md
- docs/adr/0004-domain-provider-spi-and-plugin-tools.md
- docs/milestones/AGENTS.md
- AGENTS.md
- src/AGENTS.md
- skills/acdd/
- website/
- INSTALL.md
- CHANGELOG.md
extended_scope:
- path: crates/acdd-core/src/ports/mod.rs
  reason: required by lint subsystem split
- path: crates/acdd-lint/src/check_input.rs
  reason: required by lint subsystem split
depends_on:
- subsystem-registry
- lint-contract-crate
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-010-lint-crate-an-20261217111427-22467-1
  node_cursor: root:lint-subsystem-and-provider.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-lsp
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 480397467eac7db9742641ac6e4c35e464820d08
  committed_oid: eb5bbb5c171f8f09d0c1b92214312cf719e8fec1
  accepted_at: 2026-12-17T15:41:20.990Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `3` | **Budget**: `~150` net new prod LOC (about 500 lines move from the code provider). Owner decision D-3: new `lint` domain, no aliases, consistent with the `LN-005` no-alias stance (#1309). **Protected paths** (`.acdd/workflows/**`): authorized by owner decision D-2 for the check and lens rename only; the embedded workflows under `crates/acdd-state/src/workflow/embedded/` change in the same task. Absorbs `AR-008` `walk-policy-and-registries` "rule ids from one catalog owner", now owned by the `acdd-lint` declarations (D-6). Presets `full` and `index` include `lint`. `CHANGELOG.md` carries the migration note. Run `rg -n` for `code.lint` and `code.edit_pulse` across `README.md`, `AGENTS.md`, `docs/`, `skills/`, `website/pages/*.md.in`, and `INSTALL.md`; archived milestones keep their historical text. Edge cases: a custom workflow outside the repository that still names `code.lint` fails at load with the hint; lint enabled while docs is disabled reports the skipped categories in both CLI and MCP output; `acdd docs check` keeps reporting documentation-catalog errors when lint is enabled. Split `crates/acdd-index/src/db/lint/arch.rs` (about 1.2k lines, at the error ceiling) along its domain seams before the provider move changes its behavior (`INV-SPLIT-ALONG-DOMAIN-SEAMS`; LN-005 blackboard #1330 E1), and confirm `crates/acdd-index/src/db/lint/hygiene/dead_tails.rs` is below the 1200-line ceiling if `LS-007` has not already decomposed it (LN-005 blackboard #1410). When splitting `arch.rs`, replace its raw `src.kind == "impl"` comparison with `NodeKind::Impl.as_str()` (LN-005 blackboard #1421), add a fixture covering whether the `must_implement` unresolved-name fallback honors target decorators and languages (LN-005 blackboard #1431, #1435), and in `db/lint/ast_pattern.rs` keep exact-span composition distinct from final finding deduplication if adding a same-line repeated-call occurrence-count fixture (LN-005 blackboard #1505). The provider move also groups `crates/acdd-index/src/db/lint` along its rule families so it passes `wide_directory` (AR-009 blackboard #1752).

### task: lint-feature-and-compiled-capability

```yaml
task_ref: lint-feature-and-compiled-capability
target: Add a lint Cargo feature (default on) that gates the acdd-lint dependency, the acdd-index lint evaluators, governance, edit pulse, and acdd-rule block validation, and the host lint provider, CLI, and MCP surfaces; feed the compiled subsystem set into subsystem resolution so explicit enablement or a workflow requirement of a compiled-out subsystem fails with a new FEATURE_NOT_COMPILED error code while presets skip it and report it as compiled out; record the compiled language and subsystem set in code-map metadata so a mismatched index is refused by the strict reader and rebuilt by the writer; and add no-default-features CI cells
scope:
- Cargo.toml
- Cargo.lock
- crates/acdd-index/Cargo.toml
- crates/acdd-core/src/subsystems.rs
- crates/acdd-core/src/errors.rs
- crates/acdd-index/src/
- src/
- tests/
- .github/workflows/ci.yml
- scripts/check-full-repo.sh
- .acdd/workflows/
- docs/adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md
- docs/reference/configuration.md
- docs/reference/cli.md
- docs/reference/mcp-tools.md
- docs/architecture/
- INSTALL.md
- website/
- CHANGELOG.md
extended_scope:
- path: crates/acdd-state/src/workflow/validate
  reason: 'AC-07: a workflow requirement or check of a compiled-out subsystem must fail with FEATURE_NOT_COMPILED (generic over subsystems via acdd_core::subsystems::not_compiled_error); acdd-state names no lint'
- path: docs/reference/tasks.md
  reason: Error-code exit table lists the new FEATURE_NOT_COMPILED code (AC-07)
- path: crates/acdd-core/src/config/loader.rs
  reason: auto:lazy_scope
depends_on:
- lint-contract-crate
- lint-subsystem-and-provider
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-010-lint-crate-an-20261217111427-22467-1
  node_cursor: root:lint-feature-and-compiled-capability.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-feat
  claim_revision: 1
  contract_revision: 3
  candidate_tree: b9749546b19614fdfc5d5b39d106321b8b319c48
  committed_oid: 569c21f6ddd717ad8aceca1a63f2af081650be7d
  accepted_at: 2026-12-17T17:12:47.668Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `4` | **Budget**: `~300` net prod LOC plus CI configuration. **Protected paths** (root `Cargo.toml`, `Cargo.lock`, `crates/acdd-index/Cargo.toml`, `.acdd/workflows/**`): authorized by owner decision D-2 for the `lint` feature and the CI cells only. The CI cells build without default features with one language, with and without `lint`. One test per compiled-out case proves `FEATURE_NOT_COMPILED` on explicit enablement and silent-off under a preset. Owner decision D-7: the registry keeps the `cargo_feature` slot for `docs` and `state`, and ADR 0016 documents it as the extension point for a later milestone; this task adds no `docs` or `state` feature. Record the binary-size difference with and without `lint` in the receipt so that decision has data. Edge cases: `acdd-rule` fences are not parsed without `lint`, and re-enabling `lint` rebuilds the index through the capability mismatch, so no partial rule rows survive; a code map built with more language profiles than the running binary is refused, not read with missing languages; a CLI subcommand of a compiled-out subsystem stays visible in `--help` and fails at dispatch. Make every single-language build compile: `lang-rust` and `lang-python` enable code that imports `tree_sitter_toml_ng`, which only `lang-toml` enables, so `--no-default-features --features lang-rust` (or `lang-python`) fails with `E0433`; declare the dependency on the features that use it and cover each single-language cell in CI (AR-009 blackboard #1811).
