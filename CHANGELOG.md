# Changelog

All notable changes to this project are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.9.5] - 2026-12-27

### Added

- **Worktree primary-anchored linked paths & lock-free idle linked-repo cleanup ([PF-010](docs/milestones/archive/PF-010-worktree-linked-workspace-primary-anchor.md))**: Resolves relative `linked_workspaces[].path` entries against the primary worktree root inside linked Git worktrees so `acdd validate` and `PF-007` overlays compose without false `OVERLAY_POLICY_DRIFT` (keeping confinement and real drift fail-closed), and pre-checks secondary linked repositories lock-free during ref cleanup (with bounded retry via `acquire_exclusive_bounded` only when matching refs exist).
- **Centralized operational limits & inherited SQLite query budgets ([PF-011](docs/milestones/archive/PF-011-centralized-operational-limits-and-query-budgets.md))**: Consolidates SQLite query budgets, AST deadlines, `PRAGMA busy_timeout`, and file-lock timeouts into `crates/acdd-core/src/contracts/limits.rs` (`QueryBudgetClass`), replaces hardcoded 2-second clamping with `QueryBudget::inherit_or` so full-workspace `acdd lint` runs under `WorkspaceScan` (`60s`) while interactive queries stay at `2s`, reports active budget durations in diagnostics, and locks the SSOT with a `commitment_integrity` fence.
- **Scale-safe ingestion, graph budgets, standalone worktree `--db` bypass & live-corpus verification ([PF-012](docs/milestones/archive/PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db.md))**: Replaces duplicated `max_file_bytes` hard-fails with `AdmissionOutcome::Skip(Oversized|Unreadable|Binary)` surfaced in `overview`, threads the resolved `Adapter` into `docs check`, precompiles walk ignore globs, adds content-shape `FileRole::Generated` and per-file `CONFIG_DATA` fact caps, collapses isolated nodes in PageRank with graceful `acdd score` degradation, memoizes `test_without_production_path`, slices per-rule lint `WorkspaceScan` budgets into `partial_rules`, exposes `link_wait_ms`, bypasses overlay drift checks on explicit standalone worktree `--db` builds, and adds a read-only `git archive` live-corpus verification runner.
- **Raw import specifier identity & shared runtime-import phase ([LS-017](docs/milestones/archive/LS-017-import-specifier-identity-and-runtime-phase.md))**: Preserves unquoted, angle-bracket-stripped raw `Reference.module` specifiers through `MissingIndexedImport` evidence, a canonical manifest prefix matcher, and backslash-aware `normalize_external_symbol_segments`, and shares one preloaded `runtime_import_edges` owner between `cycles.scc` and `kind: forbid_cycles` (ignoring `if TYPE_CHECKING:`, `import type`, and function-local deferred imports).
- **Shape-based callback error handlers & assertion callee patterns ([LN-010](docs/milestones/archive/LN-010-shape-based-error-and-assertion-integrity.md))**: Adds declarative `ErrorCallback` rules to `ErrorHandlingSpec` (catching swallowed Promise `.catch(...)` and two-arg `.then(_, onRejected)` handlers) and candidate-backed shape assertion patterns (`assert*` gated to external/unresolved callees, `expect(...).<matcher>`, with `weakened_assertion` baseline parity) to `TestFactSpec`.
- **Declarative value-position references & unified typed liveness graph ([LS-016](docs/milestones/archive/LS-016-value-position-references-and-unified-liveness.md))**: Replaces ad-hoc callable-as-value encodings and `dead_tails`'s shadow callback linker with declarative `ValuePositionSyntax` tables and `ReceiverHint::ValuePosition` across all programming languages, consolidating `dead_tails`, `unused_public_api`, `production_paths`, `stub_and_equality`, `docs_lint`, and `score/collect.rs` onto one cached `Liveness` graph (`LintIndexData`) with typed roots and fail-open data owners (`INV-DATA-OWNER-FAIL-OPEN`).
- **Structural interface & Protocol satisfaction ([LS-018](docs/milestones/archive/LS-018-structural-interface-and-protocol-satisfaction.md))**: Replaces substring Python `Protocol`/`ABC` checks with a resolved `Base::External` and `ReferenceKind::Metaclass` classifier, closes TypeScript nominal `implementors` transitively, adds `ImplementorSet { nominal, structural }` overflow handling and union dispatch, extracts the nominal polymorphic delta frontier into `pipeline/delta_frontiers/polymorphic.rs`, and introduces an inverted-index structural matcher for Python `typing.Protocol` and TypeScript `interface`.
- **Context-owned registry, canonical callable roles & framework convention facts ([LN-009](docs/milestones/archive/LN-009-framework-convention-facts-for-lint-rules.md))**: Binds `DependencyRegistry` once on `LintIndexData` with per-workspace framework pack resolution, introduces a canonical `CallableRole` owner (`.proto`/interface contracts, `Implements`/`Overrides`, Python hooks & static `__all__` visibility, TS `export interface`/`type` visibility, hardened `pass_through`), splits the lint types module, and bundles convention data for 17 frameworks.
- **Declarative `on_exhausted` routing, bounded `quick_fix` delivery, universal `reconcile` gate & auto-commit subjects ([AC-016](docs/milestones/archive/AC-016-parallel-failed-only-retry-exhaustion-routing-and-quick-fix-delivery.md))**: Adds gate-level `on_exhausted: <target>` routing (`max_attempts` -> `rearchitect`), `any_of` selector groups in `need:`, `allow_protected_paths` with narrowed non-wildcard static `task.scope`, parameterized `code.diff_bounds` (`against_gate`, `max_changed_lines`, `allow_new_files`), `minor_defect -> quick_fix -> deliver` routing, a universal `reconcile` gate (`tasks -> reconcile -> run_tests`) in embedded `code.yaml`, and distinct automatic conventional commit subjects in `commit_message.rs`/`run.rs`.
- **Lint & workflow upgrades**: Added AST/rayon/role lint guards, sequential `impl_review -> arch_review` workflow sequencing with layered blueprint SSOT guidance in `code.yaml` and `skills/acdd/`, skipped separate `arch_review` in the `hotfix` workflow, and upgraded `debloat` and `audit` workflows to parallel 4-lens review with triage and parallel reject reactivation fix.

### Changed

- **Canonical path identity single owner (`CanonicalPath`)**: Unified macOS and Linux path canonicalization behind `crates/acdd-core/src/fs/path_identity.rs` and enforced it with the `ARCH-PATH-IDENTITY-SINGLE-OWNER` lint guard.
- **Structural `Protocol`/`interface` `PossibleCalls` DIP exemption**: Exempted structural `Protocol` and `interface` `PossibleCalls` edges from architecture boundary violations in `crates/acdd-index/src/db/lint/arch/edges.rs`.
- **MCP tool schema compaction**: Compacted MCP tool JSON schemas and hid legacy alias fields from the public schema surface to reduce per-session tool-definition token overhead.
- **Engine, runner & verify hardening**: Lifted the scope invariant cap, hardened `verify`/`trace`/`show` degradation and telemetry error codes, unified liveness reverse reach, re-ran domain checks on `verify` when index freshness refreshes on an unchanged tree, removed the hardcoded `--test` path heuristic in the runner in favor of a 0-test execution guard, classified Python `AssertionError` assertions and bare mock presence checks in lint, and replaced the racy `find /tmp` CI leak check with `nullglob` and isolated `TMPDIR`.
- **Website & CI**: Migrated the site to shared `contextunity-theme/templates/zola`, trimmed `site.scss`, embedded the 2-minute walkthrough film with optimized WebP backdrop, and updated `.github/workflows/pages.yml` to check out `ContextUnity/contextunity-theme` before running `./website/build.sh check`.

## [0.9.4] - 2026-12-23

### Added

- **Generated language vocabularies, deep Python value-flow & workspace import roots ([LS-012](docs/milestones/archive/LS-012-generated-language-vocabularies-and-python-resolution.md))**: Replaced hand-maintained builtin/stdlib match lists with reproducible compile-time vocabularies generated from official language declarations (`typeshed`, `lib.*.d.ts`, Go `api/`, Rust std) as one SSOT feeding `is_builtin`, `builtin_member`, `is_stdlib_module`, and stdlib base inheritance. Extended Python value flow (`self.a.b`, `a().b()`, bound-method variables, imported type aliases, `**kwargs`/`*args`, `cls()`, `super()`) and added `pytest` `pythonpath` / `pyrightconfig.json` `extraPaths` import-root discovery.
- **Worktree delta overlays, `performance` score axis & superset lint cache ([PF-007](docs/milestones/archive/PF-007-worktree-delta-overlays-build-diet-and-throughput.md))**: Replaced per-worktree full `code-map.sqlite` copies with one canonical `<primary>/.acdd/overlays/<worktree>.sqlite` delta store anchored to `base_tree_oid`, added linked-workspace `local_facts` reuse on cold builds, upgraded `LintReportCache` to slice a single cached full workspace report in memory for `acdd score`, `--rule`, `TARGET`, and category-subset queries, added a `coverage_reasons` SQLite lookup table, and separated `PERF-*` rules onto a dedicated 7th `performance` score axis.
- **Cross-repo indexer accuracy, `VisibilityModel` & polyglot lint guards ([LS-013](docs/milestones/archive/LS-013-cross-repo-indexer-accuracy-and-lint-guards.md))**: Added `VisibilityModel` (`PackageScoped` vs `FileAndBarrel`) for `over_wide_visibility`, language-conventional `test_*` prefix rules, `conftest.py` and `.pyi`/`.d.ts` stub file roles, PyPI distribution-to-import lockfile aliases independent of source `exclude`, `framework_magic` references, nested `Parent.Inner` homonyms, `duplicates.block` subsumption, and `acdd validate` scope warnings.
- **Rust self-indexing accuracy & canonical coverage reasons ([LS-014](docs/milestones/archive/LS-014-rust-self-indexing-and-coverage-parity.md))**: Extended cross-module `macro_rules!` projection across crates, added `#[path = "..."] mod`, integration-test `crate::` roots, `#[cfg(test)] pub use` re-exports, primitive assoc consts, `impl Trait for Primitive`, `trait_object_dispatch` `possible_calls`, canonical `UnresolvedReceiverType` / `DynamicCallback` coverage reasons, and language-agnostic closure/iterator/chain receiver inference.
- **Polyglot value-flow, coverage span identity & web declarative linking ([LS-015](docs/milestones/archive/LS-015-polyglot-value-flow-coverage-span-and-web-linking.md))**: Persisted `resolution_coverage.span` occurrence identity before same-span dedup, propagated `TypeOrigin::External` / CommonJS / qualifiers / open-MRO, added value-namespace nodes, `aliased_type` unions, `TypeGuard` narrowing, higher-order callable args (`ParamSpec`/`super().__init__`), type-slot confinement preserving `Annotated` callable edges, lexical `type_only_import` shadowing, `TYPE_CHECKING` cycle exclusions, `lazy_exports`, and web declarative linking (cross-stylesheet CSS `:root`/`@import` vars, relative template loaders, dynamic HTMX URLs, JS object-literal `this.<prop>`, IIFEs, and inline script handlers).
- **Built-in `perf.no_io_in_loop` & `Reference.in_loop` (`schema_version` `22`) ([PF-008](docs/milestones/archive/PF-008-no-io-in-loop-score-coverage-and-log-retention.md), [LN-008](docs/milestones/archive/LN-008-clean-linter-architecture-and-engine-hardening.md))**: Promoted language-agnostic `perf.no_io_in_loop` (memoized N-hop BFS over manifest `io_sinks`) to a built-in rule (`severity: error` in this repository with all 29 workspace N+1 warnings remediated), persisted `Reference.in_loop` (`edges.in_loop` / `edge_occurrences.in_loop`, `schema_version` `22`) for complete loop-context coverage, separated `partial_rules` from `skipped_rules` in lint output, returned `coverage: "unavailable"` for `ScoreAxisId::Performance` when 0 `PERF-*` rules are evaluated, and added bounded retention/size pruning for `.acdd/command-log-debug--*.jsonl`.

### Changed

- **Cold-build throughput architecture & storage diet (`schema_version` `21` -> `22`) ([PF-009](docs/milestones/archive/PF-009-cold-build-architecture-and-perf-guards.md))**: Cut cold-build latency on this repository from `9.58 s` to `~6.5–7.0 s` (`~5.0 s` repeat build with build-fingerprint-keyed same-workspace `local_facts` reuse), `seal_fts_ms` to `~10–11 ms` via single-segment FTS5 `'optimize'`, and index DB size from `185 MB` to `159 MB` (`-14.1%`) with a `1.50 GiB` default fallback memory cap. The `dependencies` table now stores resolved targets only (unresolved, ambiguous, and external references are read from `resolution_coverage` joined with `coverage_expressions`), `idx_coverage_external` is removed (counts come from `coverage_language_counts`), `edges`/`shared_keys` write in `WITHOUT ROWID` PK order, linker builders run in parallel with typed `ReceiverHint::TypedCallResult` and concurrent persist/link overlap, intermediate `trim_allocator_over_budget` calls share one budget predicate, and `.acdd/lint/rules.yaml` locks 11 perf/correctness regression guards. Indexes built by an older schema rebuild automatically on the next build, and linked-worktree overlays are ignored until rewritten.
- **Clean linter architecture, rule consolidation & four-file `.acdd/lint/` layout ([LN-008](docs/milestones/archive/LN-008-clean-linter-architecture-and-engine-hardening.md))**: Added `LintViolation.caller`, `RuleMetadata.axis`, `DominanceRank`, and a unified two-tier `SuppressionPipeline` (`0.0` score penalty for `caller + reason`, `0.5` legacy), repaired and promoted `syntax.weakened_assertion` to `error`, added `forbid_external_symbols` to `allow_only_dependencies`, folded duplicate repository rule families into a four-file `.acdd/lint/` layout (`zones.yaml`, `settings.yaml`, `rules.yaml`, `allow.yaml`), split `src/cli/dispatch_state.rs` along domain seams (`context.rs`, `gates.rs`, `lifecycle.rs`), and calibrated `max_file_prod_lines` to `1000` (warn) / `1200` (error). This repository achieves a **100.00 / 100 (Grade A)** Cleanliness Score (`AI-Slop Index 0.00`, `7 / 7` axes, `0` errors / `0` warnings / `0` partial across `110` rules).

### Removed

- **Retired `ExtractionCache` disk mirror (`PF-007` Wave 7)**: Deleted `crates/acdd-index/src/db/writer/cache.rs` and removed `ExtractionCache` read/write plumbing from cold and delta indexing pipelines (`pipeline/{cold,cold_extraction,hydration,runtime,delta_frontiers}.rs`), consolidating `PreparedCatalogStorage` / `PackedStrings` in `crates/acdd-index/src/db/writer/payload_store.rs`. Linked workspaces reuse compatible `local_facts` directly, and linked Git worktrees persist delta frontiers in `<primary>/.acdd/overlays/<worktree>.sqlite`.
- **`pipeline::build_with_cache_dir`**: The retired-cache shim is deleted; call `pipeline::build` (`CodeMapStore::build` keeps its signature and ignores `cache_dir`).

## [0.9.3] - 2026-12-21

### Added

- **Architecture Cleanliness (AI-Slop) Index, `code.score` check, and embedded `debloat` workflow ([LN-007](docs/milestones/archive/LN-007-architecture-cleanliness-index-and-debloat-workflow.md))**: New `acdd score [--format markdown|json] [--base <ref>] [--top N] [--suggest-rules]` (and read-only `code_map_analyze(mode="score")`) computes a deterministic, size-normalized `0–100` Cleanliness Score (grade `A–F`, AI-Slop Index) across 6 axes with centrality-weighted hotspots, exact baseline deltas via confined tree materialization, and `acdd validate`-clean `.acdd/lint/` draft rule proposals. The new `code.score` domain check enforces `min_delta` non-regression against claim-time `baseline_ref` and records before/after scorecards in check receipts. The new embedded `debloat` workflow (`crates/acdd-state/src/workflow/embedded/debloat.yaml`) chains `audit -> plan -> remediate -> lock_rules -> verify_score -> handoff` using existing `WorkflowDef` v2 primitives.

- **Agent-integrity, error-handling, and anti-gaming lint rules ([LN-006](docs/milestones/archive/LN-006-agent-integrity-and-error-handling-lint-rules.md))**: Profiles declare assertion callees (strict and other), assertion statements, Rust-style macro assertions, skip callees and attributes, and suppression attributes, comment markers, reason syntax, and casts. The shared walk publishes per-scope `test_facts` and `suppressions` details (index semantics version `20`). `syntax.weakened_assertion` compares both revisions per test (strict or total assertions dropped, expected literal changed, skip added) and fires only when the same diff changes production callables, naming them; `syntax.suppression_growth` warns on suppressions added without a stated reason. Both run only against a baseline revision; otherwise the lint response lists them in the new additive `skipped_rules` field (rule id and reason), also rendered by the CLI and MCP. Kotlin has no assertion facts and reports nothing. LN-006 also adds `test_strength`, reachable-stub and always-true-equality checks, special-case and production-path rules, `in_loop` call-edge and `type_patterns` selectors, upgraded anti-gaming `fix_hint` guidance across built-in rules, and `ClaimGrounder` provenance verification with `held` quarantine.

- **Language facts layer, syntax-free shared code, and Tier-2 language parity ([LS-006](docs/milestones/archive/LS-006-language-facts-layer-and-tier2-parity.md))**: Moves call-site, signature, type-reference, path, receiver, attribute-role, keyword, and grammar node-kind knowledge into `LanguageProfile` facts so shared indexer, linker, lint, and host code carries no language syntax (`INV-SHARED-CODE-LANGUAGE-FREE`). Closes remaining type-dependent `Mutates` gaps, adds params, return types, explicit visibility, annotations, and test roles for Go, Java, C#, Kotlin, PHP, and Ruby (plus TypeScript decorator metadata), and introduces unresolved-import and parallel-helper rules.

- **Unified `release` workflow and release-parity contract**: Added `.acdd/workflows/release.yaml` (replacing `.acdd/workflows/website_update.yaml`) to coordinate version bumps, `CHANGELOG.md`, website/nightly sync, full repository verification, independent review, and handoff, backed by release-parity assertions in `tests/commitment_integrity/spec_boundaries.rs`.

- **PreToolUse enforcement hooks ([UX-006](docs/milestones/archive/UX-006-pre-tool-enforcement-hooks-and-harness-setup.md))**: New `acdd hook pre-tool [--mode block|advisory] [--surface mcp|cli] [--harness <h>]` reads one harness envelope from stdin. On indexed paths it redirects full-file reads, `Grep`/`Glob`, `rg`/`grep`/`cat`/`sed` shell calls, and `lean-ctx` wrappers to `acdd read`/`search`/`docs get`. With `hooks.scope_guard`, it blocks `Edit`/`Write` calls outside the active claim `scope:` or inside `protected_paths`. It opens the index read-only and allows silently on any failure. The new `hooks:` section of `acdd.yaml` (`enabled`, `mode`, `scope_guard`, `matchers`) configures it; `ACDD_HOOKS=off` disables it.
- **`acdd init --hooks <claude|codex|cursor|gemini|antigravity|all> [--mode] [--dry-run]`**: Registers the `PreToolUse` hook (`acdd hook pre-tool`) and the `PostToolUse` hook (`acdd lint --live-edit --harness <h>`) idempotently, without changing other hooks. Claude, Cursor, and Gemini settings files are merged in place and published atomically. Codex and Antigravity get a copyable snippet. Without paths, `acdd lint --live-edit` now reads a harness `PostToolUse` envelope from stdin and answers in that harness's native shape.
- **Pre-edit shield and claim context signals (UX-006)**: `pre_edit_shield` keeps only rules whose `from:` selector governs the file. It lists `inv=`/`callers=` first, then `lines=X/max`, `dir_entries=Y/max`, and active lint counts. `code_map_overview` and `ClaimResp` show a Canonical Owners list derived from `single_owner` rules. `ClaimResp` adds outlines for `pre_task_slice.reference_patterns`, a projected core slice instead of dropping an oversized slice, a live `budget`, `modified_existing_tests`, caller-ranked reuse symbols, and `foreign_scope_writes` hints. `acdd verify` reports `edit_pulse` ratchet findings (`file_growth`, `complexity_regression`, `new_public_symbol`, `new_file`) and co-change sibling hints.
- **`code_map_lint` diff-scoped parameters**: `staged`, `changed`, and `base` now behave exactly like `acdd lint --staged`/`--changed`/`--base`; CLI and MCP lint, query, and analyze dispatch through one shared `CodeCommand` layer.

### Changed

- **Swallowed-error remediation (LN-006)**: Zero production `syntax.swallowed_error` findings remain across `acdd-core`, `acdd-index`, `acdd-spec`, `acdd-state`, and `src/`. Key caller-visible error-path fixes:
  - `acdd-state`: `decode_machine_profile_from_run` now decodes `runs.profile_json` via `ResolvedWorkflow::from_persisted_json` and propagates corrupt/invalid workflow errors to schedule, query, and overlay callers; `resolve_enclosing_swarm_gate_def` and swarm-slot/pass-chain activation propagate gate-definition and missing-parent errors; `mark_trace_failed_if_contract_error` retains the original `AcddError` (code, `diag_code`, and `hint`) while appending secondary lock/trace/maintenance failures; post-commit trace append failures on `VerifyResp` and `SubmitResp` now surface in `warnings` without failing the committed transition; `current_head_commit_opt` distinguishes confirmed unborn `HEAD` from Git errors, and archive/rebase/repack rollbacks report secondary failures alongside the primary error.
  - `acdd-index`: `resolve_indexed_text_match` separates genuine FTS5 no-match results from SQLite errors; `ensure_temp_frontier_tables` propagates `PRAGMA temp_store = MEMORY;` failures; `load_git_blobs` treats only confirmed unborn `HEAD` as absent.
  - `src/state_bridge/docs_domain`: `check_required_specs` rejects malformed changed active spec files instead of matching the owning collection; `open_code_db_readonly_result` distinguishes absent optional code-map DBs from failed opens of existing candidates; `enforced_invariant_ids`, `rank_and_budget_candidates`, and `provide_workspace_config` propagate DB/spec errors.
  - Remaining non-propagating `Drop` cleanups and verified optional fallbacks carry specific `// allow-discard: <reason>` comments.

- **Required `rejected_alternatives` and `steelman_audit` in embedded `code` workflow (breaking for custom `code`-inheriting blueprint payloads)**: `proofs.blueprint` now requires `rejected_alternatives` (`minItems: 1`, each with `option`, `steelman_strength`, `killer_evidence`, and `revisit_when`), and `proofs.blueprint_review` now requires `steelman_audit: { verdict: pass }` alongside `spec_audit`. `task.review` guidance also requires rubric proof (file/symbol/AC/invariant reference) for every rejection. Migration: add at least one grounded `rejected_alternatives` entry to `blueprint_synthesis.synthesize` evidence and `steelman_audit: { verdict: "pass" }` to `blueprint_synthesis.review` evidence.
- **Larger shield and blackboard budgets (UX-006)**: `PRE_EDIT_SHIELD_MAX_BYTES` rises from `512` to `1024` and `MAX_BLACKBOARD_CHARS` from `600` to `1200`. This repository's `.acdd/workflows/default.yaml` now adds `code.review_signals` to `tasks.build` context, as the embedded `code` workflow does.
- **Typed `UnresolvedReason` (engine schema `16`, breaking index rebuild)**: Resolution coverage persists one typed `UnresolvedReason` per record (`resolution_coverage.reason_id`) instead of free-form reason strings; the first build after upgrading rebuilds the index. Live edit-pulse external findings are unchanged.
- **Arch lint hot path and typed report**: Arch rules compile their selector globs once per rule and match each distinct path once (`CompiledGlob`, `PathMembership`, `SelectorPaths`), external occurrences are gated once per run, the AST-pattern pass walks each file tree once for all matchers, dead-tail and public-surface fact blobs decode in parallel, and the typed lint report is cached per generation and request (`LintReportCache`), so repeated MCP pages and `--write-allow` do not re-evaluate. Findings are unchanged.
- **Parallel lint lanes and persisted lint reports**: Independent rule families (syntax and design depth, dead tails, duplicates/cycles/parse) run in parallel on their own read-only index connections pinned to the caller's generation, while arch rules run on the caller's connection; findings merge in sequential order. `acdd lint` and `code_map_lint` reuse a report an earlier process persisted beside the index (`.acdd/code-map.sqlite.lint-report-<n>.json`) for the same generation, request, Git baseline, live architecture config, and `acdd` build; `acdd lint --no-cache` re-evaluates and refreshes it. Gate checks never read it. Findings are unchanged.
- **Faster covered-symbol lookup**: `verified_calls_covered_hashes` (`db/symbols/test_discovery.rs`) computes the covered set once and filters candidates by hash probe instead of joining per candidate; hotspot and untested-surface results are unchanged.
- **Shared budget-exhaustion hint**: A graph query that exceeds the 2-second SQLite budget now reports the same recovery hint on the CLI (non-zero exit) as over MCP.
- **`ToolId` tool names and single owners ([PF-006](docs/milestones/archive/PF-006-arch-lint-hotspots-and-typed-resolution-reasons.md))**: Built-in MCP tool names come from the `acdd-core` `ToolId` enum; `acdd-state` no longer carries a duplicate `run_git_raw`, and `Server::load_adapter` is replaced by `WorkspaceServices::load_adapter`, which `acdd scan --adapter` now also uses (zone-bound, like the default adapter). New rules `ARCH-TRANSPORT-USE-CODE-COMMAND`, `ARCH-TRANSPORT-USE-WORKSPACE-LOAD-ADAPTER`, and `ARCH-NO-RAW-TOOL-NAME-LITERALS` enforce these owners.
- **`debloat` dogfood and workflow hardening**: Completed the first `debloat` workflow dogfood run (`goal-20261220231302-2251589-1`), remediating workspace findings and locking new `.acdd/lint/` rules in `hygiene.yaml`, `rules.yaml`, and `zones.yaml`. Persisted full claim payloads (`full_claim_path`) and prioritized root `AGENTS.md` in claim context, resolved 30 workspace `field_leak` errors using owner methods, and improved Python MRO/manifests (`grpc`, `psycopg`, `textual`, `typer`), CI feature cells, and archive link rewrites.

## [0.9.2] - 2026-12-18

### Added

- **`arch.design_depth.over_wide_visibility` and zero-debt strict lint ([LS-009](docs/milestones/archive/LS-009-strict-lint-zero-debt-and-error-enforcement.md))**: New built-in rule (default `warn`) flags public items (Rust, Python, TypeScript) consumed only inside their own package and shares the `dead_tails.unused_public_api` fact load. This repository narrowed every flagged item, emptied `.acdd/lint/allow.yaml` (`entries: []`), and promotes all structural, design-depth, hygiene, and duplicate rules to `severity: error` (`max_file_prod_lines_error: 1000`, `max_test_file_lines: 1500`, `max_test_function_lines: 500`) with `0` errors and `0` warnings from `acdd lint --categories all`.
- **Compile-time `lint` Cargo feature (default on)**: `cargo install --no-default-features --features lang-rust` builds a single-language binary without `acdd-lint`; add `lint` (`--features lang-rust,lint`) to keep it. Without the feature, presets leave `lint` off and `code_map_overview`, `acdd guide`, and `acdd validate` list it under `compiled_out`. Explicitly enabling or requiring it, or a workflow `lint.*` tool or check, fails with `FEATURE_NOT_COMPILED`. `acdd lint` stays in `--help` and `code_map_lint` stays callable; both return the new `FEATURE_NOT_COMPILED` error code (exit `2`). The code map records its `compiled_capability` (language profiles and compiled subsystems): the strict reader refuses a mismatched index and the writer rebuilds it, so the first build after switching binaries is a full rebuild. Single-language builds (`lang-rust`, `lang-python`) now compile; CI checks them with and without `lint`.
- **`skipped_categories` in Markdown lint output**: `acdd lint` and `code_map_lint` Markdown now list each skipped category and the reason (for example `docs` while `modules.docs` is off).

### Changed

- **Subsystem registry fails closed on a missing `state` (breaking)**: One `acdd-core` subsystem table now owns MCP tool listing, CLI command-group guards, and provider assembly. `modules: { blackboard: true, state: false }` (and any other enabled subsystem whose required subsystem is disabled) fails configuration loading closed naming the missing requirement instead of silently dropping the tool.
- **`lint` subsystem and provider domain (breaking: `code.lint` -> `lint.lint`, `code.edit_pulse` -> `lint.edit_pulse`)**: Lint is now its own subsystem (`lint`, requires `code`, enabled by the `full` and `index` presets) owning the `code_map_lint` MCP tool, the `acdd lint` command group, the `lint.lint` gate check, and the `lint.edit_pulse` context lens through a dedicated `LintDomainProvider`. Migration: rename `code.lint` to `lint.lint` and `code.edit_pulse` to `lint.edit_pulse` in repository and external workflows; no aliases are accepted, and a workflow that still names either fails at load with a hint naming the replacement. `modules: { lint: false }` disables `acdd lint` and `code_map_lint` (`FEATURE_DISABLED`) while code tools keep working; explicitly enabling `lint` with `code` disabled fails closed naming the `code` requirement. With `docs` disabled, lint skips the `docs` category and reports it in `skipped_categories` on both CLI and MCP output (requesting only `docs` fails with `FEATURE_DISABLED`). `acdd docs check` keeps reporting documentation-catalog errors.
- **`must_implement` unresolved-name fallback honors `decorators` and `languages`**: A name-only fallback for an unresolved implemented trait no longer satisfies a target that lists `decorators`, and a target listing `languages` is satisfied only when the implementing file's language matches.

- **Recalibrated context, reader, shield, and paging budgets**: Raised `CLAIM_DEFAULT_MAX_BYTES` (`10,000` → `24,576` / `24 KiB`), `CLAIM_FULL_MAX_BYTES` (`32,768` → `49,152` / `48 KiB`), Tier 5 blackboard limits (`MAX_BLACKBOARD_ITEMS` `6` → `8`, `MAX_BLACKBOARD_CHARS` `220` → `600`), subtask projection/evidence caps (`1,024` → `2,048` and `512` → `1,536`), `READ_DEFAULT_MAX_INLINE_BYTES` (`9,000` → `20,480` / `20 KiB`), `PRE_EDIT_SHIELD_MAX_BYTES` (`250` → `512`), and `ResponsePolicy` default `page_size` (`12` → `20`).
- **Tier 6 lens packing, `code.review_signals` priority, and numeric budget decision dedup**: Stopped Tier 6 context lens assembly from aborting subsequent smaller lenses when a single oversized lens cannot fit its slice (stopping early only when `remaining == 0` or `omit_context_lens` reclaims on cap exhaustion), moved `code.review_signals` ahead of heavy code lenses on `tasks.review` in the embedded `code` workflow, and extended Tier 5 blackboard deduplication to collapse repeated numeric `{"approved_max_net_loc": N}` / `approved_budget: N` decisions per task scope.

## [0.9.1] - 2026-12-16

### Added

- **Rebased run-branch target rebinding (`acdd sync --rebind-base`)**: Added `--rebind-base` to `acdd sync` and `rebind_base` to `acdd_state(action="sync")` to fail-closed verify (`git merge-base --is-ancestor`) and atomically rebind a run's `target_base_commit` after rebasing the run branch onto an updated base commit.
- **Declarative lint rule recipes & parallel subtask guidance**: Added repository lint rule authoring recipes (`docs/reference/lint-rule-recipes.md`, website docs, and `skills/acdd/references/lint-rules.md`) and sharpened disjoint-path parallel `subtasks` guidance in the embedded `code` workflow and `acdd` skill.

- **File-domain analysis**: Added `acdd query analyze --mode file_domains` and `code_map_analyze(mode="file_domains")`, which partition a file's production symbols into domain clusters (facade-hub-discounted) and classify it as `multi_domain` (with a split plan), `oversized_callables` (with its top cognitive-complexity callables), or `cohesive`. `syntax.file_prod_lines_exceeded` carries the classification in its message and the split plan or callables to simplify in its `fix`.
- **Absolute cognitive-complexity ceiling**: Added the `max_cognitive_complexity_ceiling` option of `syntax.cognitive_complexity_exceeded`. `syntax.cognitive_complexity_exceeded` always reports callables above the ceiling regardless of the Git baseline, while callables between the limit and the ceiling keep the growth-only ratchet.
- **`acdd lint --no-baseline` / `code_map_lint(no_baseline)`**: Lists every production callable above the complexity limit without Git baseline suppression; exclusive with diff-scoped lint, `--live-edit`, `--write-allow`, and `--list-rules`/`list_rules`.
- **Rule selectors on node facts and all edge kinds**: `from`/`to` selectors accept `node_kinds`, `visibility`, `test_roles`, and `entrypoint_categories` predicates, and `edge_kinds` accepts all 34 persisted edge kinds (table, route, template, injection, and documentation edges were not selectable before). Unknown values fail `acdd validate`, `.acdd/lint` loading, and `acdd-rule` block parsing alike, listing the valid values.
- **`baseline_files` rule fixtures**: `examples:` fixtures accept `baseline_files`, the in-memory baseline revision `acdd lint eval` uses to prove ratchet rules.

### Changed

- **Rename-aware complexity baseline & ceiling lowered to 20 (`LS-007`)**: The `syntax.cognitive_complexity_exceeded` Git ratchet now follows file renames and unambiguous 1:1 callable moves across module splits (using `acdd-core`'s canonical Git owner), and every production callable across `acdd-core`, `acdd-spec`, `acdd-index`, `acdd-state`, and `src/` has been decomposed along domain seams down to cognitive complexity `<= 20` (`.acdd/lint/zones.yaml` `max_cognitive_complexity_ceiling: 20`; all non-cohesive `oversized_callables` files shrunk below 1200 lines).
- **Canonical file roles (classification changes)**: One `acdd-core` classifier now decides every file's role, persisted as `files.file_role` (an index rebuild runs once; `INDEX_SEMANTICS_VERSION` is `19`). Observable changes: `src/foo_test.rs`/`src/foo_tests.rs` and `src/archive/**` code are production (lint, analysis, duplicates, and the submit budget no longer treat them as test or archived); only `archive` directories under documentation roots (`docs:` entries and spec collection paths) are archived, matched ASCII case-insensitively, so `src/archive/user-guide.md` is documentation and `docs/milestones/ARCHIVE` lookups find archived specs; `requirements.txt` is not documentation; `web/test/x.ts`, `__tests__/**`, `a_test.go`, and framework `test_context_paths` (across all workspaces) are test everywhere, and a framework test path now marks its symbols `nodes.is_test`; `benches`/`benchmarks` are bench; `*.gen.*`/`*.generated.*` are generated. New optional `file_roles:` section in `acdd.yaml` (`production`, `test`, `generated` pattern lists; `production` overrides the built-in conventions) lets a repository declare `src/protocol/test/encoder.rs` as production or a hand-written `config.gen.ts` as non-generated (TypeScript and Python test roles follow the effective role); unknown keys fail closed. Archived files under any configured documentation root emit no `documents`/`governs` edges, are skipped by the live edit pulse, and stay out of analysis and cycles, and a scoped duplicate search of a directory holding only test files (including framework test paths) reports their test pairs.
- **Content-bound submit budget**: The `max_net_loc` budget excludes inline `#[cfg(test)]`/`#[test]` lines (including their attributes) by judging added lines against the candidate blobs and deleted lines against the baseline blobs of the submitted tree, computed before `repo.lock` is taken and discarded when bound to another tree; whole-module test deletion is no longer credited to production, a declared production override keeps its inline-test exclusion, a user `diff.noprefix` setting no longer disables it, and the figure is stable across reindexing. `acdd context` `code.review_signals` round deltas use the same facts.
- **One walk skip policy (`AR-008`)**: The index scanner, `docs check`, workflow reference validation, spec discovery, and host walkers skip the same paths: the shared default names (`build`, `dist`, `.venv`, `.worktrees`, ...), configured `ignore` names and workspace-relative globs, and `.gitignore` (explicitly Git-ignored collection roots such as `docs/memories/.retro` stay readable, including from linked worktrees). `docs check` prunes `.acdd` directories before descending. New lint rules reject a `walkdir`/`ignore` walker outside the canonical owners; the unused `walkdir` dependency of `acdd-index` is removed. Spec collection paths that end in a file glob (`docs/memories/*.md`) resolve to their directory.
- **One symbol identity, selector matcher, and visibility accessor (`AR-008`)**: Node ids are built and parsed by one `NodeId` type (ids are `{prefix}:{path}:{line}:[{column}:]{name}`, where the numeric column appears only to disambiguate same-line collisions; JSON impact edges carry structured `name`/`src_name`/`dst_name` instead of re-parsed ids). Symbol selectors are escaped and segment-bounded everywhere (`_` and `%` are literals; `foo.bar` never matches `xfoo.bar`). Every language extractor writes explicit visibility (Go capitalization, Java modifiers, default export for visibility-less profiles), so tests-for-symbol, `dead_tails`, boundary analysis, and diagnostics agree on which symbols are public; reindex persisted databases. Host seam reachability and signature scope read live files through the index overlay and the single public-signature diff owner.
- **Cross-module Rust `macro_rules!` projection (`AR-008`)**: Items generated by a `#[macro_export]`, `#[macro_use]` (including inline parent modules), or crate-relative `crate::path::name!` macro defined in another module are projected into the invoking file; foreign-qualified invocations fail closed, and delta builds stay identical to cold builds.
- **Typed signals instead of rendered text (`AR-008`)**: Plugin disabled vs not registered, spec discovery confinement, SQLite unique constraints, graph/row budget overruns, long-line reads, and lock timeouts are classified by `ErrorCode`/typed variants rather than message text; the dead `not implemented yet` branch is removed. Linker rule evidence uses one `RuleProvenance` formatter. SQL mode of `acdd query run` and `code_map_query` is decided by one classifier (exactly one statement that SQLite prepares as read-only and as a subquery) and `analyze --mode summary` never executes SQL. Workflows declare `goal_scope: explicit | spec_planning` (the `spec_planning` skill template sets it) instead of a filename check. Markdown fence and ATX heading scanning has one owner in `acdd-core`, nested swarm paths fail closed on ambiguity, and the duplicate `min_lines`/similarity thresholds are named, validated options in `.acdd/lint/zones.yaml`.

- **Shared lint settings layer (breaking configuration change)**: Every built-in lint rule now declares its category, default `enabled`/`severity`/`invariant`, and named options in one closed set in `acdd-core`, configured only through one `settings:` mapping in `.acdd/lint/*.yaml` keyed by exact built-in rule id (common settings `enabled`, `severity`, `invariant` plus per-rule options with declared defaults and bounds). The resolver validates ids, options, types, bounds, constraints, and cross-file conflicts at configuration load, so `acdd validate` fails closed on bad settings; repository rules (`.acdd/lint/` entries and `acdd-rule` blocks) are configured in their own entry, which gained `enabled` (default `true`, honored by lint, the live edit pulse, and `acdd lint eval`). Integer options are bounded (`1..=1000000`, `1..=1000` for the cognitive complexity options), the common settings are one type decoded and validated the same way in `settings:`, `.acdd/lint` rule entries, and `acdd-rule` blocks (a `null` or wrong-typed value fails with the same message), and a repository rule id may not reuse a built-in id. The live edit pulse ranks syntax, clone, and reuse-hint findings by their resolved severity, and `acdd roadmap` and spec or state dependency resolution never load another checkout's `.acdd/lint`, so a pre-migration checkout cannot break the roadmap or mark a dependency invalid. `acdd lint --list-rules` and MCP `code_map_lint` `list_rules` show each embedded rule's effective `settings` (including `enabled`) with override sources and list each disabled rule in `disabled_rules` as `{id, source}`: a repository `.acdd/lint` rule carries its declaring `file:line`, a built-in disabled through a `settings:` override carries the lint file path, and a built-in that is disabled by default has no `source`, and documentation rule-reference checks derive the recognized rule-id namespaces from the same declarations. **Migration**: the top-level `complexity:`, `design_depth:`, `disabled_rules:`, and `unused_public_api:` keys were removed without aliases and now fail with a migration hint. Move `complexity.max_file_prod_lines`, `max_file_prod_lines_error` to `settings.syntax.file_prod_lines_exceeded` (now needs `enabled: true`), `complexity.max_cognitive_complexity`, `max_cognitive_complexity_ceiling` to `settings.syntax.cognitive_complexity_exceeded`, `design_depth.tangle_max_members`, `shallow_module_min_external_fns`, `wide_directory_max_entries`, `field_leak_guarded_types`, `pass_through_max_lines` to `max_members`, `min_external_fns`, `max_entries`, `guarded_types`, `max_lines` under the matching `settings.arch.design_depth.<rule>`, `complexity.severity`/`invariant` and `design_depth.severity`/`invariant` to each affected rule's own `severity`/`invariant`, `disabled_rules` entries (and the short or hyphenated `design_depth` spellings) to `enabled: false` on the exact rule id, and `unused_public_api: true` to `settings.dead_tails.unused_public_api.enabled: true`. A built-in rule's `invariant` now defaults to its declared value (for example `INV-DESIGN-DEPTH-LINTS` for the design-depth lints) and `acdd-core` replaces `ComplexityLimits`/`DesignDepthConfig` with `ArchitectureConfig::settings` (`RuleSettings::rule` resolves a rule's effective values).
- **One fact vocabulary (breaking for library consumers)**: `acdd-core` owns `acdd_core::contracts::facts::{EdgeKind, EdgeConfidence, NodeKind, TestRole, EntrypointCategory, Visibility}`; `acdd-index` uses them directly and `acdd_core::lint::{LintEdgeKind, LintEdgeConfidence}` are removed in favor of `EdgeKind` and `EdgeConfidence`. `ZoneSelector` lives in its own core lint module and stays re-exported from `acdd_core::lint`. Stored wire values are unchanged; no reindex is needed.
- **Lazy scope admission parity**: `ScopeMode::Lazy` auto-admission during `acdd verify` now runs the same admission policy as `acdd extend-scope` (spec `owners` confinement and reservations of every non-terminal task, including pending ones), failing closed with the same `OUT_OF_SCOPE_CHANGES` or `TASK_SCOPE_CONFLICT` error and hint instead of silently admitting a path another task reserves. Passing paths still admit without bumping `contract_revision`.

- **`mutates` extraction and `arch.design_depth.field_leak` fidelity**: `mutates` edges now run from the writing callable to the `Field` of the receiver's resolved type for any receiver (not only `self`/`this`/`cls`) across Rust, Python, and TypeScript/JavaScript: field writes, indexed writes through a field, `&mut` borrows, and mutating calls (closed per-language method lists), bound through scoped places so shadowed, rebound, and untyped receivers emit no edge and no unresolved-coverage row. `field_leak` exempts writes through own-type `self`/`this` and same-file writes to module-private fields; restricted visibility (`pub(crate)`, `pub(super)`, `pub(in path)`) counts as exported and is stored in `details.restricted_visibility`.
- **`pass_through`, `test_only_param`, `shallow_module`, and homonym precision**: `pass_through` excludes trait-impl members and exported callables with a production caller in another manifest package (package boundary facades). `pass_through` and `test_only_param` read `details.params`, which only the Rust, Python, and TypeScript/JavaScript profiles emit, so other languages are never reported. `shallow_module` counts free functions only, and `syntax.intra_crate_type_homonym` ignores function-local types. The `.acdd/lint/allow.yaml` baseline shrank accordingly.
- **Exact rule-id matching for `acdd lint --rule` and the rule catalog**: `acdd lint --rule`, `--list-rules`, `acdd lint eval --rule`, and the MCP `rule_catalog` filter match exact rule ids only; an invariant id such as `INV-CORE-LEAF` no longer selects rules by their `invariant:` field.
- **`shallow_module` measures depth (`AR-009`)**: The rule counts the externally called free functions and methods of types declared in other files as the module surface and every callable nothing outside calls (private methods included) as hidden depth; methods of a type declared in the module and declared entrypoints count as neither, and a module whose outside callers all sit in one other module is measured together with it. `.acdd/lint/allow.yaml` entries carry a non-blank `reason` that `acdd lint --write-allow` keeps for the same finding; the baseline only shrinks.
- **Budget approvals bind to the budget gate (`AR-009`)**: A numeric `approved_max_net_loc` decision posted to a target that is neither a budget-enforced gate nor its task container is rejected at post time with `WORKFLOW_SCHEMA_INVALID` instead of lapsing at submit.
- **Isolated `acdd` subprocesses in tests and a stricter lint policy (`AR-009`)**: The shared test harness removes ambient `ACDD_*` and `GIT_*` variables from every `acdd` subprocess, so tests started through `acdd exec` target their fixture workspace. The `[workspace.lints.clippy]` table additionally denies `allow_attributes(_without_reason)`, the `cast_*` truncation/sign lints, `let_underscore_must_use`, `unnecessary_wraps`, `unused_self`, `wildcard_imports`, and the excessive-bool lints for every crate; `acdd-index` compiles with `--no-default-features`.
- **`acdd validate` code-map fallback**: the `UNMATCHED_RULE_SELECTOR` check reads the target worktree's code map and falls back to the primary worktree's when the worktree has none.
- **`ARCH-SCOPED-TEMPDIR-SINGLE-OWNER` rule family**: `ScopedTempDir` construction is confined to its named production owners; tests use canonical `tests/` binaries.
- **Module regroup (breaking for library consumers)**: `acdd-core` moved `ids`, `model`, `schema`, `swarm` to `acdd_core::contracts::*` and `failpoint`, `lock`, `sys`, `telemetry` to `acdd_core::platform::*`; `acdd-index` grouped `db/` into `facade/`, `lint/{catalog,hygiene}`, and `traversal/`, and `linker/` into `facts/`, `framework/`, and `model/`. No re-export shims remain.

## [0.9.0] - 2026-12-10

### Added

- **Rule Evals, Embedded Universal Rule Pack, Diff-Scoped Lint & Unified Rule Catalog (`LN-003`)**: Added per-rule `fix:` guidance and `examples:` (`fail`/`pass`/`skip`) fixtures with in-memory `acdd lint eval`, embedded language-agnostic rules (`arch.design_depth.pass_through`, `arch.design_depth.test_only_param`, `syntax.cognitive_complexity_exceeded`, plus refined LN-002 design-depth exclusions), `--staged`/`--changed`/`--base` diff-scoped lint with `syntax.weakened_assertion` and `duplicates.reuse_hint`, declarative `FrameworkManifest` `subclass_entrypoints`/`test_context_paths` + `EdgeKind::Exports`/`planned_seams` dead-tails hardening, and a single canonical rule catalog exposed via `acdd lint --list-rules`, `acdd guide lint`, MCP `code_map_lint(list_rules=true)`, `acdd docs check` rule/invariant validation, and generated website rules docs.
- **Built-in design-depth lints & allow-file baseline (`LN-002`)**: Added language-agnostic `arch.design_depth.tangle`, `arch.design_depth.shallow_module`, `arch.design_depth.wide_directory`, and `mutates`-backed `arch.design_depth.field_leak` evaluators over indexed graph facts with configurable `.acdd/lint/*.yaml` `design_depth:` thresholds (`DesignDepthConfig`), operator-managed `.acdd/lint/allow.yaml` baselines (`acdd lint --write-allow`), `outgoing_seams` public-API deferral on task gates, and opt-in `linked_workspaces[].lint`.
- **Declarative `code.review_signals` context lens (`AC-012`)**: Added `DomainProvider::provide_context` lens dispatch with `code.review_signals` in `CodeDomainProvider` (reporting bounded per-round production net LOC deltas, modified existing test churn, and foreign-scope writes from domain-agnostic `DomainContextReq` metadata) and enforced domain-agnostic `acdd-state` context assembly via `.acdd/lint/rules.yaml`.
- **Read-only `<25ms` live-edit advisory pulse (`UX-005`)**: Added `acdd lint --live-edit <path>...` (backed by `evaluate_edit_pulse` and `open_strict_readonly_snapshot` with primary-worktree and RAM-only fallbacks, compact `statement_skeletons` `v2` tuples bypassing `local_facts` Zstd decoding, zero SQLite write locks or rebuilds, silent zero-byte stdout with exit `0` when clean, and `<= 6` priority lines with exit `0` when triggered) plus opt-in `code.edit_pulse` workflow context lens (`acdd context`).
- **Federated search (`acdd_search` / `acdd search`) & `inbound_callers` ranking (`UX-005`)**: Added unified federated search across `code`, `docs`, `rules`, `config`, and `all` scopes with `inbound_callers` ranking weights and counts on symbol hits, plus directory architecture zone and memory summaries in `code_map_overview`.
- **Mode-aware `acdd_read` pre-edit shields (`UX-005`)**: Specialized `pre_edit_shield` summaries per `ReadMode` (`outline`, `snippet`, `lines`, `search`, `delta`), routed `ReadMode::Delta` through non-blocking strict read-only snapshot admission, and added a 60s-TTL per-`Server` read dedup cache.
- **Actionable `acdd submit` & `acdd blackboard` CLI error hints (`UX-005`)**: Improved flag and schema validation hints on CLI `submit` and `blackboard` errors.
- **Unified swarm gates, `swarm:` executor, extended `when:`, operational `acdd swarm`, & peer blackboard (`AC-005`)**: Added first-class `swarm: { over, gates, max_concurrency?, supervisor? }` dynamic sharding, `mode: linear | parallel` containers with consolidated rejection barriers, `GateDef.coordinator` groups, `ClaimResp.inputs` propagation, extended boolean `when:` predicates (`tags`, `spec.*`, `input.*`, `<gate_id>.*`, `item.*`, `event.*`, `diff.*`) across root/container/shard gates, lock-free `save: none` SQLite CAS execution, operational `acdd swarm claim | pulse | wait` (`acdd_state` `swarm_claim | swarm_pulse | swarm_wait`) with `DomainProvider::swarm_health`, and `@mention` / `thread_id` / monotonic `seq` / zero-token `acdd blackboard --action wait` (`acdd_blackboard(action="wait")`) backed by SQLite `v5` migrations.

### Changed

- **File-size warning threshold and domain-seam splits**: Raised the repository `max_file_prod_lines` warning threshold from `800` to `1000` (the `1200` error ceiling is unchanged) and added `INV-SPLIT-ALONG-DOMAIN-SEAMS`: a change that touches an oversized file or an overly complex callable splits it along domain seams, never by line count. Agent guidance in `AGENTS.md`, `skills/`, and `.acdd/workflows/default.yaml` follows it, and `skills/` no longer reference repository-specific invariants.
- **Lint reference documentation**: Documented every built-in lint rule id, `code_map_lint` parameters, rule/selector/`examples:` fields, Git-baseline ratchets, and `disabled_rules` matching, and corrected the `docs`, `duplicates`, and `cycles` category descriptions in `README.md` and on the website.

- **Execution-only `ProofKind` & declarative `proofs.review` (`AC-012`)**: Retired `ProofKind::Review`, `ReviewEvidence`, `review_evidence`, and `weakened_assertions` with zero legacy shims; expressed structured review verdicts declaratively via `proofs.review` (`CustomSchema`) in `base.yaml`, `code.yaml`, `documentation.yaml`, and `.acdd/workflows/default.yaml`, unified CLI/MCP `custom_evidence` submission, and enforced execution-only `ProofKind` in `.acdd/lint/rules.yaml`.
- **Declarative `fail:` rejection routing (`AC-012`)**: Replaced hardcoded `fail_drift` and `RejectionKind` dispatch with scalar or priority-ordered `fail: { <kind>: <gate> | { to, reset_context? } }` maps validated statically against proof `rejection_kinds`, deterministic barrier resolution in `mode: parallel`, and explicit `reset_context` session rotation.
- **Enforced blueprint behavior contract (`AC-012`)**: Required non-empty `consumers`, `edge_cases`, and `reference_patterns` in `code.yaml` `proofs.blueprint` task slices, added declarative `proofs.blueprint_review` requiring `contours` and a `spec_audit` verdict on `blueprint_synthesis.review`, and replaced restated synthesis/review guidance prose with pointers to the enforced schemas and `contract-planning`.
- **Host SQLite/Parser Isolation & `WorkspaceServices` Facade (`AR-007`)**: Relocated AST pattern search (`db/ast_search.rs`), Markdown link verification (`docs_check.rs`), layered reader (`reader/`), and cold/delta indexing pipeline (`pipeline/` with `CodeMapStore`) into `crates/acdd-index`, confined all `rusqlite` code-map access inside `crates/acdd-index/src/db/` behind opaque `CodeMapReader`, `LockedCodeMapSession`, and `IndexError` facades, unified CLI/MCP runtime wiring under `src/state_bridge/services.rs::WorkspaceServices`, routed `src/telemetry.rs` through `acdd-state` trace-retention usecases, dropped `rusqlite`, `tree-sitter`, and `pulldown-cmark` from root `Cargo.toml` `[dependencies]` (keeping test-only `rusqlite`/`tree-sitter` in `[dev-dependencies]`), and enforced `ARCH-HOST-SQLITE-CONFINED` and `ARCH-HOST-PARSER-FREE` in `.acdd/lint/rules.yaml`.
- **Workflow schema cutover (`AC-005`)**: Replaced `- tasks:` and `receipt: true` with `swarm:` / `mode: linear | parallel` and mutually exclusive `save:` variants (`none | readonly | snapshot | commit | handoff` with `scope_mode` and worktree-only `repack`), and renamed `roles:` / `role:` to `agents:` / `agent:` with built-in `coordinator` and structured `AgentReusePolicy` (`never | on_reject | always`).
- **17-tool static MCP surface (`UX-005`)**: Consolidated `code_map_search` and `search_docs` into `acdd_search` (`18 -> 17` built-in static MCP tools in `BUILTIN_MCP_TOOLS`), keeping retired names reserved with explicit redirect hints.

### Fixed

- **Handoff `repack: by_task` untagged commits**: Commits without an `Acdd-Claim`/`Acdd-Integrated` task key (manual `chore(acdd)`, `acdd(polish)`, run-spec sync) no longer stay as separate commits; interior ones fold into the preceding task group and trailing ones collapse into one polish commit with final-tree equivalence preserved.

- **Parallel `acdd next` & sibling claim scope checks (`AC-012`)**: Updated `handle_next` to return all Ready leaf gates recursively inside nested `mode: parallel` containers, allowed non-mutating `save: readonly` / `save: none` parallel siblings to claim concurrently without `TASK_SCOPE_CONFLICT`, and preserved `TASK_SCOPE_CONFLICT` for overlapping workspace-mutating branches (including `in_place` runs where `save: commit` is commit-neutralized).

## [0.8.2] - 2026-12-03

### Changed (behavior)

- **Numeric budget approvals (`AC-011`)**: A task exceeding its blueprint `max_net_loc` passes only under a non-self numeric `decisions` item (`{"approved_max_net_loc": N}` or `approved_budget: N`) covering the measured net LOC. The latest approval governs; free-text `BUDGET_OVERRIDE:` lines and `{"budget_override": true}` no longer lift the budget.
- **Cumulative review-cycle limit (`AC-011`)**: Rejected build/review cycles are counted per task from persisted findings and escalate at `limits.max_review_cycles` (default `3`, configurable per workflow). `reopen`, `sync`, and `rearchitect` never reset the count; `ClaimResp`, `acdd status`, and `acdd show` report it.
- **Reserved task scopes (`AC-011`)**: `extend-scope` rejects paths declared by any other non-terminal task, including pending tasks and tasks in distinct worktrees (`TASK_SCOPE_CONFLICT`), and paths outside the spec `owners` roots (`OUT_OF_SCOPE_CHANGES`).
- **Run worktree spec as the single source (`AC-011`)**: Task worktrees copy the spec from the run worktree instead of the primary checkout; `acdd sync` in an ACDD-managed run worktree commits the amended spec to the run branch after the state update (live task worktrees stay untouched and claim again after rebasing onto the run branch); `claim` fails with `ACDD_SPEC_SCHEMA_INVALID` when the claimed worktree spec differs from the run digest.
- **Canonical owner lint rules (`LN-001`)**: Directory walks and gitignore/glob matching go through `acdd_index::scanner::traverse`, path normalization through `acdd_core::path_policy` (new `normalize_rel_path_or_root`; `./C:\...` drive prefixes are rejected), and FS/tempdir tests move out of `crates/**/src`. `ARCH-WALK-SINGLE-OWNER`, `ARCH-PATH-NORMALIZE-SINGLE-OWNER`, `ARCH-TEMPDIR-SINGLE-OWNER`, and `ARCH-TEMPFILE-SINGLE-OWNER` enforce this at `error`, replacing `ARCH-NO-PROD-TEMP-DIR`.
- **Gate guidance**: The embedded `code` workflow asks blueprints for a consumer census, edge-case catalog, reference patterns, and decomposition by hidden knowledge; review guidance checks them and reports `blueprint_gap` findings. Blueprint task slices accept and render optional `consumers`, `edge_cases`, and `reference_patterns`.

### Security

- **Read tools never write files**: `acdd_read` `output_file` and `acdd read --output-file` are removed; both surfaces reject them as unknown arguments. Large reads use `detail="full"` (`48 KiB`) and `next_start_line` / `next_path_index` continuations, and every reader error hint (`LINE_TOO_LONG`, `BATCH_ITEM_EXCEEDS_BUDGET`, `BATCH_EXCEEDS_BUDGET`) points there.
- **Default read denials**: Direct file and directory reads deny `.git`, `.env*`, `.acdd/*.sqlite*`, and `.acdd/command-log-debug--*` with `SENSITIVE_FILE` on CLI and MCP alike; configured `sensitive` patterns, including `!` negations, cannot re-allow them.

### Fixed

- **`seam_start_and_sync_owned_worktree_checkout_matrix`** failed since `v0.8.1` because its fixtures declared zero tasks under a workflow starting with a tasks block.
- **Failpoint crash-recovery matrix** runs in every `cargo test` build (`acdd-state` self dev-dependency enables `failpoints`).

### Migration

- Replace free-text `BUDGET_OVERRIDE:` decisions with `{"approved_max_net_loc": N, "reason": "..."}`.
- Repositories that relied on `extend-scope` into another task's declared scope must move that path through the task boundary (re-plan or `acdd sync`).
- `acdd_read` `output_file` and `acdd read --output-file` are removed: request `detail="full"` and follow `next_start_line` / `next_path_index`, or redirect CLI stdout (`acdd read <path> --detail full --format json > .acdd/tmp/out.json`). Configured `sensitive: [".env*"]` entries are now redundant.

## [0.8.1] - 2026-12-01

### Added

- **`linked_workspaces[].lint` configuration flag (default `false`)**: Linked workspaces remain indexed for `get_doc`, `search_docs`, `code_map_*`, and `acdd-rule` discovery while `acdd lint` suppresses diagnostics originating inside read-only linked workspaces unless `lint: true` is explicitly configured.

### Fixed

- **Zero-task `acdd start` guard**: Fail closed with `SpecSchemaInvalid` when starting a spec declaring `0 tasks` under a workflow that begins directly with a `tasks` block (e.g. `hotfix`) without a pre-task synthesis gate; documented in `docs/plans/README.md`.
- **CI & Pages workflows**: Updated `.github/workflows/ci.yml` and `.github/workflows/pages.yml`.
- **Rust & HTML indexer**: Fixed macro/value-flow resolution in `acdd-index` (`rust/` and `html/javascript.rs`).

## [0.8.0] - 2026-11-30

### Migration (breaking)

- `acdd.yaml` top-level `profile:` is replaced by `preset:` (`index` | `spec` | `state` | `full` | `minimal`).
- `.acdd/profile.yaml` and `.acdd/profiles/*.yaml` move to `.acdd/workflows/default.yaml` and `.acdd/workflows/*.yaml` (`workflows_dirs:`); CLI/MCP `--profile` / `profile` become `--workflow` / `workflow` (`--rebind-workflow`, `ACDD_WORKFLOW`).
- Inline `acdd.yaml` `architecture:` is no longer accepted; move zones and rules into `.acdd/lint/*.yaml` (`lint_dirs:`).
- Embedded workflows are trimmed to `base`, `code`, and `documentation`; copy `audit`, `spec_planning`, or `hotfix` from `skills/acdd/references/acdd-workflow-examples/` into `.acdd/workflows/` when needed.
- MCP `code_map_tests` and `code_map_prove_removal` are folded into `code_map_query(operation="tests" | "prove_removal")`; MCP `acdd_state` no longer accepts `roadmap` / `draft` (use CLI `acdd roadmap` / `acdd draft`).
- The `StateError` alias is removed; `AcddError` is the only structured error type.
- Existing `.acdd/code-map.sqlite` indexes are rebuilt automatically on first use (new index semantics).

### Added

- **Universal Specs, External `.acdd/lint/` Rules, Explicit Context Lenses, Multi-Spec Runs, Roadmap Customization & Repository Memory (`AC-006`, [ADR 0014](docs/adr/0014-declarative-spec-schemas-and-items.md))**:
  - Replaced inline `acdd.yaml` `architecture:` with symmetrical `lint_dirs:` (default `[".acdd/lint"]`) and `specs_dirs:` (default `[".acdd/specs"]`) loaded via one shared confined `<name> | <path>[:<sha256_prefix>]` resolver with deterministic fail-closed merge (zero legacy `architecture:` shim).
  - Generalized `acdd.yaml` `specs:` to support inline definitions, single-hop `base: contract | memory`, external `ref:` schemas, `SchemaDef` `fields:` and named `items:` (`### <item>: <ref>`), 3-step validation (core shape -> `SchemaDef` -> closed cross-Spec DAG), `roadmap: true | false`, and `spec_deltas` verified by `spec.deltas_applied`.
  - Extended `acdd start [SPEC ...]` to attach `0..N` input specs (`ClaimResp.contract.attached_specs[]`) with `docs.specs` validating `0..M` output specs, and replaced hardcoded `docs.instructions`/`docs.adrs` paths with explicit `specs.<name>` and workflow `paths.<name>` lenses ranked via 4-tier deterministic relevance (`ADR 0006` + `ADR 0014`).
  - Added `acdd.yaml` `roadmap:` display config (`color`, `badges`, `group_by`), ANSI CLI rendering (`--color`, `NO_COLOR`), and `acdd roadmap` `--all`, `--tag`, `--field`, and `--group-by` filters.
  - Added built-in `memory` Spec base (`items.rules`), opt-in single-role `gate_templates.memory_synthesis` (`scope: [specs.memories]`) in `code.yaml` and `documentation.yaml`, `context: [specs.memories]` delivery, and `skills/acdd/references/acdd-spec-examples/`.
- **`crates/acdd-spec` Extraction & Workspace Dependency SSOT (`AR-006`)**:
  - Consolidated `[workspace.package]` and `[workspace.dependencies]` in root `Cargo.toml` across all workspace crates (`acdd-core`, `acdd-spec`, `acdd-index`, `acdd-state`, `contextunity-acdd`) with zero new third-party dependencies.
  - Extracted `crates/acdd-spec` (`acdd-core` -> `acdd-spec`) owning canonical `split_frontmatter` (sole `acdd-index` entrypoint enforced by `ARCH-INDEX-SPEC-ENTRY`), `SpecDocument`, `draft`, `discovery`, static `deps`, `validate`, static `roadmap/` DAG construction, and the read-only `SpecRuntimeOverlay` trait (`NoopRuntimeOverlay` for stateless callers, SQLite `StateRuntimeOverlay` in `crates/acdd-state`).
- **Three-Layer Subsystem Presets (`preset: index | spec | state | full | minimal`) (`AR-006`)**:
  - Added `SubsystemId::Spec` and top-level `acdd.yaml` `preset:` (`index`, `spec`, `state`, `full`, `minimal`); `preset: spec` enables stateless CLI `acdd validate`, `acdd roadmap`, and `acdd draft` plus MCP `get_doc`, `search_docs`, `acdd_read`, and `acdd_guide` with `state` physically disabled and zero `.acdd/state.sqlite` creation.

### Changed

- **Canonical `AcddError` & `workflow` / `spec` Terminology Cutover (`AR-006`)**:
  - Removed the legacy `StateError` compatibility alias so `AcddError` is the sole structured error type across all workspace crates, splitting `ACDD_WORKFLOW_SCHEMA_INVALID` from `ACDD_SPEC_SCHEMA_INVALID`.
  - Cut over workspace and CLI/MCP surfaces from `profile`/`collection` to `workflow`/`spec` (`.acdd/workflows/default.yaml`, `workflows_dirs:`, `SpecConfig`, `specs.<name>.workflow`, `crates/acdd-state/src/workflow/`, `WorkflowDef` / `ResolvedWorkflow`, `--workflow`, `ACDD_WORKFLOW`, `--rebind-workflow`, `--spec`, `acdd draft <spec>`, MCP `workflow` / `rebind_workflow`, diagnostics `WORKFLOW_VALID`, registry-local `FEATURE_REQUIRED_BY_PRESET`, and workspace-level `DOMAIN_CAPABILITY_UNAVAILABLE`, plus aligned `DraftReq`/`DraftResp`/`ValidateReq`/`RoadmapReq`/`RoadmapSpecEntry`/`StartReq`/`SyncReq`/`SyncResp` fields — rejecting removed flags/keys cleanly via Clap and `serde(deny_unknown_fields)`). Also removed `code.seam` from repo `.acdd/workflows/default.yaml` `tasks.build.checks`.
  - Trimmed embedded binary workflows to `base`, `code`, and `documentation` while shipping `audit.yaml`, `spec_planning.yaml`, and `hotfix.yaml` templates under `skills/acdd/references/acdd-workflow-examples/`.
  - Reconciled `ADR 0001`, `ADR 0003`, `ADR 0004`, `ADR 0005`, `ADR 0006`, `docs/reference/workflows.md`, `docs/reference/configuration.md`, `skills/acdd/`, `AGENTS.md` routers, `ROADMAP.md`, `README.md`, `INSTALL.md`, and `TESTS.md`.
- **Read-Only `code_map_analyze` Graph, PageRank, Diff-Impact & Co-Change Modes (`UX-004`)**:
  - Extended `code_map_analyze` (`mode`, `to`, `base`) and CLI `acdd query analyze [--mode] [--to] [--base]` strictly over indexed SQLite facts (`crates/acdd-index/src/db/analyze/`): deterministic PageRank `hotspots` (`damping: 0.85`, bounded 2s budget), module `boundary`, shortest `path` (to destination selector `to`), `entrypoints`, Git `diff_impact` (delegating to canonical `change_impact.rs` with declaration-header `signature_touched`, verified `calls`-edge `uncovered_symbols`, governed `INV-*` `affected_docs`, and optional `base`), and bounded Git `cochange` (history via `crates/acdd-core/src/git.rs` filtered by `WorkspacePathPolicy`).
  - Added compact Markdown presentation for all 6 new `code_map_analyze` modes in `src/format/analyze.rs`.
- **Declarative Rust Entrypoint Packs, Cross-File `clap` Dispatch & Inline `mod` Exports (`LS-004`)**:
  - Reorganized built-in framework manifests under `crates/acdd-index/src/languages/manifests/{rust,python,typescript,web}/` with deterministic recursive discovery in `build_manifests.rs` and added declarative Rust packs (`rmcp.toml`, `axum.toml`, `actix.toml`) backed by generic `AttributeRegistration` and `RouteBuilderCall` syntax operations projecting `mcp_tool` and `http_route` entrypoints via `db/writer/entrypoints.rs`.
  - Replaced single-file thread-local `clap` detection with persisted declarative `CommandDispatch` metadata (`NodeDetailKey::{CLI_COMMAND_PARSER, CLI_COMMAND_SUBCOMMAND, CLI_COMMAND_DISPATCH}`) and cross-file linker resolution (`crates/acdd-index/src/linker/rust/cli_dispatch.rs` + `framework_relations.rs`) emitting exact `cli_command_registration -> handles` edges across split files on cold and delta builds while preserving shadow and inherent-override rejection.
  - Published visibility-aware named and wildcard `pub use` `EXPORTS` facts on scoped inline Rust `ModuleDeclaration` nodes (`ast/visitor.rs`, `languages/rust/mod.rs`, `NodeDetailKey::INLINE_MODULE`) and extended `RustForwarding` to resolve inline module re-exports from crate roots without regressing `dead_tails.unused_public_api`.
  - Added production vs. test Resolution Health splits in `code_map_overview` (`crates/acdd-index/src/db/reader/search.rs`, `src/format/discovery.rs`).

### Changed

- **Lean 18-Tool Static MCP Surface & Active-Run-Only `acdd_state` (`UX-004`)**:
  - Folded `code_map_tests` and `code_map_prove_removal` into `code_map_query(operation="tests" | "prove_removal")` (`20 -> 18` static built-in MCP tools synced across `Server::tool_router()` and `BUILTIN_MCP_TOOLS` in `crates/acdd-core/src/ports.rs`, keeping retired names reserved in `RETIRED_MCP_TOOLS` against plugin registration), while keeping CLI `acdd query tests` and `acdd query remove` unchanged.
  - Narrowed MCP `acdd_state` (`McpStateAction` / `StateInput`) to active-run lifecycle operations by removing `roadmap` and `draft` from MCP with fail-closed redirect hints to CLI `acdd roadmap` and `acdd draft`.
- **Compact Inline `acdd_claim` & `acdd_read` Budgets (`UX-004`)**:
  - Lowered default `ClaimResp` compact soft budget (`CLAIM_DEFAULT_MAX_BYTES`) to `10,000` bytes (reporting dropped optional tiers in `omitted_sections` within `ResponsePolicy.max_output_bytes`) with opt-in `detail="full"` up to `32 KiB` (`CLAIM_FULL_MAX_BYTES = 32_768`) across `acdd_claim` and `acdd claim --detail`, bounded Tier 5 blackboard to `MAX_BLACKBOARD_ITEMS = 6` / `MAX_BLACKBOARD_CHARS = 220`, stripped headings TOC bloat from `docs.instructions`, filtered derived/generated methods from `code.symbols`, deduplicated `code.tests` paths (top 8), and capped `code.external_callers` to top-5 plus overflow count.
  - Lowered default `acdd_read` / `acdd read` inline line-window ceiling (`READ_DEFAULT_MAX_INLINE_BYTES`) to `9,000` bytes with exact `next_start_line` and batch `next_path_index` / `remaining_count` continuation metadata (`detail="full"` or `output_file` retains the `48 KiB` slice ceiling).
- **Pragmatic ACDD-First Navigation Guidance**:
  - Removed the hard `.agents/read_file_guard.py` and `.agents/hooks.json` `read_file` block and updated `AGENTS.md`, `skills/acdd/`, ADRs, architecture docs, and references to recommend ACDD-first graph/symbol/doc navigation while keeping native reads available for unadmitted or large files.

### Fixed

- **Scoped Commit Staged-Rename Preservation (`UX-004`)**:
  - Included real worktree index entries (`list_stage_entries`) alongside `base_head` and untracked paths in `crates/acdd-state/src/git_ops/commit.rs::create_scoped_commit_with_expected` so `git mv`-staged renames commit cleanly without `TASK_CANDIDATE_MISMATCH`.
- **Language-Agnostic Local-Binding Mutation Resolution (`LS-004`)**:
  - Isolated local variable and parameter `EdgeKind::Mutates` references from callable `Calls`/`Handles` diagnostics in `crates/acdd-index/src/linker/resolution/value_flow_phase/dispatch.rs` across all languages, eliminating false unresolved `shadowed_binding` rows while preserving shadowed callable diagnostics and cross-symbol `Mutates` edges.
- **Relocated Workspace Index Auto-Rebuild**:
  - `code-map.sqlite` whose stored workspace root no longer matches the current checkout now raises `IndexRebuildRequired` so CLI, lint freshness, and MCP admission automatically rebuild it instead of failing with `database belongs to a different workspace`.

## [0.7.1] - 2026-11-26

### Added

- **0-1 Knapsack Context Packing, RRF Search, SQL Table External Callers & Path Overview (`UX-003`)**:
  - Added bounded deterministic 0-1 knapsack selection (`KnapsackItem`, `pack_knapsack_indices`) in `crates/acdd-core/src/response.rs` (re-exported at `acdd_core` root), consolidating serialized JSON lens byte accounting (`pack_json_lens` / `crates/acdd-state/src/context/budget.rs`) across `state_bridge` and Tier 6 lenses (`apply_tier6_context_lenses`) instead of truncating after the first oversized item.
  - Added `OverviewInput.path` scoped overview (`code_map_overview(path=...)` / `acdd query overview --path`) backed by canonical relative-path validation in `crates/acdd-index/src/db/reader/search.rs`, plus `GetDocInput.include_candidates` (`false` default) and `CodeMapSearchInput.include_pulse` (`true` default) controls.
  - Extended `code.external_callers` (`src/state_bridge/code_domain/{context,signature_scope}.rs`) to include active and baseline-deleted `.sql` `table` nodes across `defines_table`, `queries_table`, `mutates_table`, and `references_table` edges with canonical quote-aware `acdd_index::languages::sql::identifier_keys` fallback while keeping `code.signature_scope` callable-only.
- **Parallel Verification Runner (`scripts/check-full-repo.sh`) & `polish_check`**:
  - Added `.acdd/profile.yaml` `polish_check` (fast `commitment_integrity`, workspace Clippy `-D warnings`, `docs check`, and `validate` on `polish`), `./scripts/check-full-repo.sh` (fast sequential Phase 1 pre-checks followed by concurrent Linux `cargo test --workspace --all-targets` and `./scripts/test-macos-ssh.sh` using zero temporary files), and the explicit `repo.tests` rule prohibiting manual `cargo test --workspace` during task/polish iteration.
- **AST `PERF-*` Rules & `classification` Search Filter**:
  - Added `PERF-*` `ast_pattern` lint rules eliminating `ctx.node.parent()` hot-path scans, plus `classification` filtering (`production` / `test`) in `code_map_search` / `acdd query search` and multi-language `ast_grep_search` (`languages` list).

### Changed

- **Weighted RRF Search Ranking, Selector Resolution, `acdd_read` & `<4 KiB` Markdown Compaction (`UX-003`)**:
  - Replaced hardcoded additive scoring constants and binary `graph_group` partitioning in `crates/acdd-index/src/db/symbols/search.rs` with weighted Reciprocal Rank Fusion (`k = 60`) over structural tier, FTS5 BM25, and bounded non-containment graph-degree centrality, fixed 500-hit shortlist generation-stable paging across cutoffs, pre-slice demotion of snippetless `module` rows, and strict `exact: true` / `include_pulse: false` SQLite graph isolation before `search_graph_pulse`.
  - Tightened `crates/acdd-index/src/db/reader/selectors.rs` (`Type::method` `n.kind` fix, `#`/`.` suffix boundary fallback, canonical import/export-only 1-hop resolution), decoupled `get_doc` reference candidates onto `include_candidates`, switched `acdd_read` (`src/engine/reader.rs`) search default to `context = 0` with `## <path>` grouping, `**/archive/**` exclusion, and `line_count = 100`, and updated defaults (`ResponsePolicy::page_size = 12`, `max_body_lines = 100`, `file_uris = false`) while preserving ADR-0006 JSON field parity and compacting Markdown discovery/traversal/preview envelopes (`src/format/`).
- **AST Search Capture Hygiene, MCP Schema Compaction & CLI Parity (`plan-hotfix-ast-schema-cli-ergonomics`)**:
  - Dropped anonymous empty `""` wildcard captures in `structural_match`, excluded `yaml`/`json`/`toml` grammars when code grammars parse an `ast_grep_search` pattern without explicit `language`, defaulted MCP `ast_grep_search` `limit` to `15`, compacted repeated MCP JSON schema docstrings in `src/mcp/tools/inputs.rs`, added cross-tool `rejected_arguments` hints in `src/mcp/tools/dispatch.rs`, and aligned CLI `acdd read` / `acdd query inspect` defaults with MCP (`Detail` config + `include_coverage = false`).

### Fixed

- **Interactive Mechanical Verify Retry & Post-Delivery Trailer Integration (`fix-verify-integrated`, `fix-run-tests-retry`)**:
  - Updated `crates/acdd-state/src/git_ops/integrate.rs::verify_tasks_integrated` Rule (a) to recognize `Acdd-Claim: <run_id>/task:<task_ref>:deliver/<rev>` trailers (`rev: u32 > 0`) when `Acdd-Integrated:` is absent (preserving the anti-revert check) so manual `rebase-ff`, rebases onto `main`, and post-delivery polish pass cleanly.
  - Updated `crates/acdd-state/src/usecases/verify.rs::handle_verify_with_failure_return` so interactive CLI/MCP `acdd verify` failures record failed traces and keep mechanical gates (`run_tests`) `InProgress` at the same `claim_revision` for legal retry without bouncing to `polish`, while preserving `acdd run` (`execute_gate_node`) automatic `fail:` routing and explicit `submit --action reject`.

### Added (Earlier Unreleased Milestones)

- **Language-Agnostic Linker & Structural Lint Extensions (`AR-004`)**:
  - Added `ComplexityLimits` (`architecture.complexity`), opt-in `architecture.unused_public_api` (default `false`; enabled in `acdd.yaml`), and `ArchitectureConfig` validation in `crates/acdd-core/src/lint.rs`, plus `syntax.fact_budget_exceeded`, `syntax.intra_crate_type_homonym`, and `docs.unused_arch_zone` diagnostics in `crates/acdd-index/src/db/lint/`.
  - Added single-pass Tree-sitter AST statement fingerprinting (`StatementFingerprint`, Type-2 local-identifier normalization) and `cognitive_complexity` / `max_nesting_depth` telemetry in `crates/acdd-index/src/ast/fingerprints.rs` (bumping `LOCAL_FACTS_BINARY_MAGIC` to `ACDD-LOCAL-FACTS\0\x05`).
  - Added `ValueExpr::CallbackParam`, `CallableSignature`, `ReturnTypeSpec` compound generic wrappers on `ReceiverTypeRule.{member_returns,call_returns}`, and SQLite/linker-backed `dead_tails.unused_public_api` analysis in `crates/acdd-index/src/db/lint/unused_public_api.rs`.
  - Added executable `ExecutableIdentity` binary-drift detection and live Unix re-exec reload (`BINARY_DRIFT_RELOAD` / `BINARY_DRIFT_UNAVAILABLE`) for `acdd serve` (`crates/acdd-core/src/fs.rs`, `src/mcp/server.rs`, `src/cli/reload.rs`), plus `INV-SINGLE-OWNER-NO-INLINE-TEMP-DIR` and Layer 2/hot-path `acdd-rule` blocks across `docs/architecture/{modularity,indexing}.md`, `docs/adr/{0010,0011}.md`, and `acdd.yaml`.
- **Unified Architectural & Graph Linter (`acdd lint`, `code_map_lint`, `code.lint`)**:
  - Added pure leaf lint types (`LintCategory`, `LintSeverity`, `ArchRuleKind`, `ArchRuleSpec`, `ZoneSelector`, `ArchitectureConfig`), segment-normalized external symbol prefix matching, and optional `acdd.yaml` `architecture.{zones,rules}` in `crates/acdd-core/src/lint.rs`, registering `code_map_lint` as the 20th built-in static MCP tool (`BUILTIN_MCP_TOOLS`).
  - Added fenced ` ```acdd-rule ` YAML extraction in `crates/acdd-index/src/docs.rs` persisted on section `Node.details["arch_rules"]` (failing closed into `errors` under existing Merkle commitments while skipping fenced code blocks during `INV-*` scanning).
  - Unified `arch` (all 8 `ArchRuleKind` primitives), `duplicates`, `dead_tails`, `cycles`, `syntax`, and `docs` verification behind `crates/acdd-index/src/db/lint/`, delegating `db::traversal`, `db::cycles`, and `db::reader::diagnostics` callers without duplicate logic.
  - Exposed dual-surface `acdd lint` CLI, `code_map_lint` MCP tool, shared Markdown/JSON formatting in `src/format/lint.rs`, freshness-bound `CodeDomainProvider` check `code.lint`, and `[ENFORCED]` invariant badges in `DocsDomainProvider` + `ClaimResp`.
- **Embedded `documentation` GateProfile (`--profile documentation`)**:
  - Added `crates/acdd-state/src/profile/embedded/documentation.yaml` as the 4th embedded profile (`base`, `code`, `audit`, `documentation`) for compiler-free living documentation and `acdd-rule` governance gated on `docs.links` and `code.lint` (`[arch, docs]`), and wired `code_map_lint` + `code.lint` into `code.yaml`, `audit.yaml`, and `.acdd/profile.yaml`.
- **Default Bash, CSS, JSON Profiles & `.j2` Template Support (`LS-003`)**:
  - Enabled `lang-bash` (`tree-sitter-bash`: `.sh`, `.bash`, `.zsh`), `lang-css` (`tree-sitter-css`: `.css`), and `lang-json` (`tree-sitter-json`: `.json`) in `default` and `all-languages` features, registered `Bash`, `Css`, and `Json` in `LanguageId`, and added `.j2` template indexing to the HTML profile.
- **Modular `ManifestParser` Plugins, Two-Tier `ActivationCondition`, & Expanded Framework Packs (`LS-003`)**:
  - Split `dependency_registry.rs` into `crates/acdd-index/src/languages/dependency_registry/` (`mod.rs`, `parser.rs`, `framework_packs.rs`, `parsers/{cargo,npm,python,go,jvm,php,csharp,ruby,c_cpp}.rs`, `tests.rs`) with closed `Ecosystem` enums, `MANIFEST_PARSERS`, `ModulePrefix` extraction (`go.mod`, `composer.json` PSR-4, `*.csproj` `RootNamespace`), and `read_confined_manifest_string`.
  - Extended `ActivationCondition` in `manifests/semantic.rs` with `Package`, `SyntaxAttribute`, `SyntaxAttributePrefix`, `FileExtension`, and `Any` (bounded nesting depth `<= 4`), `SyntaxActivationKeys`, and persisted `FileActivationSignals` (`ACDD-LOCAL-FACTS\0\x04`) for syntax-activated rules (`alpinejs.toml`).
  - Added bundled `playwright.toml` and `web.toml` (DOM/WebIDL platform types), expanded `rust-std.toml`, `rust-cargo.toml`, `django.toml`, `unittest.toml`, and `nuxt.toml` (Pinia `defineStore` auto-imports), added `rust/declarative_macros.toml` + `rust/macros.rs` (`#[derive(...)]` and declarative struct/enum macros), and added `python/logging_factories.rs` and Proto `google/protobuf/*` stdlib recognition.

### Changed

- **Typed Graph Core, `LanguageLinker` Trait Inversion, Submit/Verify Isolation & Hygiene Closure (`AR-005`)**:
  - Migrated `Node.kind`, `Node.language`, and `CompactEdge` (`TryFrom<&PublicEdge>`) onto closed 1-byte `Copy` enums (`36`-variant `NodeKind`, `34`-variant `EdgeKind`, `22`-variant `ReferenceKind`, `LanguageId`, `EdgeConfidence`), migrated all `290` production raw `node.details[key]` accesses onto typed `NodeSemanticEntry` / `NodeDetailFlags` accessors (`ARCH-L2-NO-RAW-NODE-DETAILS-INDEX: error`), and replaced `ClassicFieldsFirstDto` / `ClassicBindingsFirstDto` shims and untyped `serde_json::Map` DB reader / formatter pipelines with typed DTOs and `ImpactDirection` / `TraversalMode` enums.
  - Completed `LanguageLinker` trait inversion behind crate-private `ProfileLinker::linker()` (removing all `#[allow(private_interfaces)]` escapes, per-language fields on `ImportContext` / `semantic_context::Context`, `__rust_*` string tags, and duplicate Rust path resolvers while wiring Tier-2 OO member indexing), unified `StateError` onto `AcddError` with single-pass `config/loader.rs`, decomposed `src/mcp/server.rs`, relocated `WorktreeSpanContext` to `acdd_core::telemetry`, removed `ComplexityLimitsWire` and dead threshold fields under strict `deny_unknown_fields`, fixed `docs_check` `EPIPE` panics, and removed unused root `Cargo.toml` dependencies (`petgraph`, `zstd`, `hashbrown`), `14` single-caller context-bag structs, and `98` mechanical doc stubs.
  - Hardened gate execution and test isolation: removed auto-verify fallback from `submit` (`ensure_fresh_trace` fails closed with `TASK_PROOF_UNOBSERVED`), moved `observe_freshness` in `verify::run_gate_checks` after all checks so post-mutation `index_generation` binds into `execution_digest`, scrubbed `ACDD_DB` / `ACDD_EXTRACTION_CACHE_DIR` and `ACDD_*`/`GIT_*` in child processes and test harnesses, and added directory-style matching in `shell_template::scope_entry_matches_path`.
  - Closed Rust call-graph / `dead_tails` gaps (combinator callbacks, `serde`/`schemars` string callable attributes, shadowed local calls such as `sql::tokens`, and `Context::with_flows` / `NamedBindings` chains), deleted unused `SyntaxActivationKeys::matches_attribute`, `DependencyRegistry::standard_manifests_digest`, and `PipelineTestHooks::overlap`, and eliminated remaining `>= 5`-line workspace duplicates.
- **Agnostic Value Flow, Rust Linker Precision & Workspace Cycle Breaking (`AR-004`)**:
  - Evaluated `ValueExpr::CallbackParam`, unified `ValueFlowCollectorCore` struct/tuple/variant destructuring, generalized `lookup_builtin_member`, element-wise `Tuple`/`RustTuple`/`Option`/`Result` `BranchJoin`, monotonic mutable reassignment typing, universal `ReceiverTypeRule.call_returns` and `external_aliases` propagation, and Tier-1 `SyntaxGrammarSpec` adoption (`python`, `typescript`, `javascript`, `vue`, `rust`), removing `__rust_fn_param` and hardcoded TypeScript WebIDL arms.
  - Resolved deterministic Rust gaps (`#[derive(clap::Parser)]` `Self`, `#[serde(...)]` callback references, `enum_variant` attribute skipping, `RustForwarding` external re-export aliases, `impl Trait for $ty` macros, generic-bounded inherent methods, and `<= 8` bounded `trait_object_dispatch` `resolved` coverage).
  - Switched `duplicates` to Type-2 AST-statement fingerprint windows with maximal-span coalescing and cross-name LCS/Jaccard similarity (`>= 0.80`, excluding tests by default), isolated `cycles.scc` to multi-node non-test/non-archive `imports` SCCs (`len >= 2`), promoted `dead_tails.dangling_call` to `error`, and hardened `ast_pattern` single-parse fail-closed evaluation and `docs_lint` out-of-bounds `#L` checks.
  - Broke all intra-crate module import SCCs across `acdd-core`, `acdd-index`, `acdd-state`, and `src/`, disambiguated `CompactGraph`/`CompactEdge`, decomposed high-complexity modules, eliminated verified clones and `dead_tails`, strengthened embedded `code` profile architectural-reuse and inline-test guards, and ratcheted `.acdd/profile.yaml` `check_full_repo` onto all 6 `acdd lint` categories.
- **Universal Declarative Language Engine & Tier-1/Tier-2 Resolution (`LS-003`)**:
  - Unified Layer 2 dispatch behind `LanguageProfile::linker()`, typed `LanguageFileState`, and `SyntaxGrammarSpec` (`DeclarationRole`, `ImportKind`, `CallForm`, `Visibility`) compiled into `CompiledSyntaxGrammar`.
  - Extracted shared `ScopeFrameFlags`, `ScopeState`, `ValueFlowCollectorCore`, and `GenericScopeAnalysis` into `crates/acdd-index/src/languages/support/value_flow_core.rs`, migrating Rust, Python, TypeScript/JavaScript, and all Tier-2 profiles (`go`, `java`, `kotlin`, `csharp`, `php`, `ruby`, `c`, `cpp`) onto the shared core and upgrading `GENERIC_LINKER` for multi-file packages, external import aliases, wildcard/static imports, and `ModulePrefix` normalization.
  - Expanded static resolution coverage across Rust (chained/literal/slice receivers, struct-field & `&T` propagation, `const`/`static`/`enum_variant`/`associated_type`), Python (`Callable`/`Protocol`, `type[T]`, union parameters, `with ... as`, `Path /`, f-strings/slices, `super().__init__`), and Web/Frontend (IIFE scopes, Vue `v-for` loop variables, DOM/WebIDL, Alpine syntax activation).
- **Canonical Invariant Consolidation (`**/AGENTS.md` $\to$ `docs/adr/` & `docs/architecture/`)**:
  - Consolidated architectural `INV-*` definitions and live self-hosting `acdd-rule` blocks (`INV-CORE-LEAF`, `INV-STATE-NO-INDEX`, `INV-STATE-BRIDGE-BOUNDARY`, `INV-STATE-PURE-MACHINE`, `INV-STATE-SQLITE-CONFINED`, `INV-GIT-SINGLE-OWNER`) into `docs/adr/{0001,0003}.md` and `docs/architecture/{modularity,test-harness}.md`, leaving root and subtree `AGENTS.md` files as concise routers.

## [0.7.0] - 2026-11-21

### Added

- **`acdd roadmap` CLI and MCP parity**: Read-only `acdd roadmap [spec_id] [--collection NAME] [--ready] [--active] [--tasks]` delegates to `StateQuery::Roadmap` via `execute_state_query`, renders compact Markdown through `src/format/roadmap.rs`, and exposes `acdd_state(action: "roadmap")` with matching JSON output.
- **Task Git checkpoints (`save.post: snapshot`)**:
  - `acdd snapshot save|restore|clear` and `acdd_state(action: "snapshot")` manage confined per-task refs under `refs/acdd/snapshots/<run_id>/<task_ref>/r<rev>` without moving `HEAD`.
  - Embedded `code` `build` gates auto-save checkpoints on pass; deliver, run `clear`, and `handoff` delete matching refs.
- **Coordinator Gate Dispatch Plans & Swarm Role Models**:
  - Added coordinator gate dispatch planning and swarm role model configuration across embedded `code` / `audit` profiles and `acdd-state` execution context.

### Changed

- **Cold & Delta Indexing Pipeline Acceleration and Memory Reduction (`PF-003`, `PF-004`)**:
  - Replaced duplicate cold walks and multi-pass encoders with single-walk streaming extraction, `PayloadStore` RAM/spool staging, `LocalFactsBatchWriter` direct SQLite streaming, and delta-only `PreparedCatalogStorage` with contiguous `PackedStrings` search texts.
  - Unified cold/delta SQLite ingest onto `MultiValueBatch` and shared `PreparedGraph` projections with Rayon-parallel domain hashing, typed `CompactGraph` (`CompactTag`, `NodeDetails`, `Arc<str>` interning pools), and thread-local Zstd graph scratch reuse/release.
  - Consolidated linker entry onto `link_compact_catalog_with_registry`, parallelized linker prep (`children_by_parent`, `PythonReceivers::build`), pruned persistent `FlowStore` facts early, centralized glibc page trimming in `acdd_core::sys::trim_allocator()`, and restored phase-boundary trims inside the linker.
  - Reorganized `src/engine/pipeline/` and `crates/acdd-index/src/db/writer/` into focused submodules with `TempTableGuard` lifetime management and early-drop cold FTS/verify fast-paths.
- **Roadmap & Dependency Resolution Hot-Path Consolidation (`PF-005`)**:
  - Batched multi-blob Git reads through single-subprocess `git cat-file --batch` inspection in `crates/acdd-core/src/git.rs` and removed redundant `git rev-parse` checks in `list_git_tree_entries` and `list_owned_worktrees`.
  - Consolidated `handle_roadmap` and `validate_spec_dependencies` to preload SQLite runs, tombstones, and archive summaries once per invocation instead of rescanning archives per edge across sibling worktrees.

### Fixed

- **FTS5 Fast-Path Signed Rowid Decoding & Delta Seal Hygiene (`PF-004`, `PF-003`)**:
  - Fixed signed `i64` rowid decoding and eliminated per-document buffer allocations in `crates/acdd-index/src/db/commitments/fts5_fastpath.rs`, and skipped no-op delta FTS5 mutations when file projections stay clean alongside `delta-seal` GC pruning.
- **State Checkout Isolation, Handoff Cleanup & `LoadedRunGraph` Unification**:
  - Isolated checkout path policy boundaries, hardened handoff and snapshot cleanup, and unified `LoadedRunGraph` handling in `crates/acdd-state`.
- **Roadmap Cross-Worktree and Archive Noise**:
  - Suppressed schema and worktree divergence warnings for archived specs in `acdd roadmap`.
  - Secondary worktrees now overlay onto `main` only for active runs (`status: active` or active run in SQLite), preventing unmerged/draft branch plans from polluting the root roadmap.

## [0.6.2] - 2026-11-18

This release streamlines the execution lifecycle onto `blueprint_synthesis -> tasks: build -> review -> deliver -> verify -> integration_review -> handoff`, embeds mandatory graph-hygiene checks (`dead_tails`, `duplicates`) and ACDD MCP tool rules into the `code` profile, unifies MCP DTO schemas via `schemars`, compresses Markdown formatting, isolates `RunHarness` behind `test-support`, and modernizes the `benchmarks/` suite.

### Added

- **Graph Hygiene (`dead_tails`), Taskless `--goal` & Audit/Report Pipeline**:
  - Added `code_map_query(operation="dead_tails")` and `acdd query run dead_tails` computing workspace-wide production liveness across entrypoints, trait impls, `#[tool]` handlers, nested `contains` chains, and same-file bare-identifier/const-table callbacks before reporting scoped `phantom_tested`, `dead_tails`, and `dangling_calls`.
  - Embedded `acdd.code_tools` across the `code` profile (`crates/acdd-state/src/profile/embedded/code.yaml`) so synthesis, build, polish, and review gates enforce ACDD MCP navigation, `duplicates`/`dead_tails` hygiene, and blast-radius checks.
  - Added `gates_patch:` profile inheritance overrides, taskless `--goal` runs (defaulting to `code` with `worktree` isolation unless `--in-place` or `--profile audit`), `ClaimResp.pre_task_slice.predecessor_proofs`, and `save.report` materialization strictly confined under `.acdd/reports/*.{md,json}`.

### Changed

- **Embedded Profile Consolidation (`base`, `code`, `audit`)**:
  - Consolidated embedded profiles to 3 (`base`, `code`, `audit`), replacing `default`, `in_place`, and `workspace` and removing `specs.<col>.isolation`.
- **Unified DTO Schemas, Format Compression & State Layout**:
  - Derived `schemars::JsonSchema` (`#[schemars(transparent)]`) on canonical wire IDs/cursors (`crates/acdd-core/src/ids.rs`) and `acdd-state` enums/inputs, replacing manual `Mcp*` clone structs, `From` converters in `src/mcp/tools/inputs.rs`, and `src/mcp/metadata.rs` with schema-derived MCP field validation.
  - Compressed `src/format/` (`lifecycle.rs`, `coordination.rs`, `discovery.rs`, `traversal.rs`, `mod.rs`), delegating `ClaimResp` Markdown rendering to `acdd_state::context::render_claim_prompt_markdown` and removing dead 0.5 formatters.
  - Gated `acdd_state::harness`, `store::memory`, and `InMemorySqliteStore` behind `#[cfg(any(test, feature = "test-support"))]`, split `usecases/{commands,submit}/` into directory modules, consolidated `acdd-index` module layout, relocated exhaustive `acdd-state` integration suites to `crates/acdd-state/tests/state_integration.rs`, and eliminated workspace-wide `duplicates` and confirmed `dead_tails`/`phantom_tested` dead code.
  - Synchronized all workspace crates (`contextunity-acdd`, `acdd-core`, `acdd-index`, `acdd-state`) and documentation to `0.6.2`, and replaced legacy benchmark scripts/artifacts with a modernized `v0.6.2` `commerce-release-update` benchmark suite (`benchmarks/`).

### Removed

- **Legacy Profile, ErrorCode & VCS Surface Simplification**:
  - Removed runtime-red `proof: contract` / `expected_failure` / `contract_author` gates and regex command `output:` / `compile_errors:` stdout scrapers (`exit_code == 0` + `code.seam` + `max_net_loc` govern verification).
  - Removed `git_commit_notes`, `CommitMode` (`git.commit_mode`), `git.integrate`, and public `rollback` / `integrate` CLI commands and `acdd_state` actions (`acdd run` lands task branches internally via `rebase-ff` and terminal checks verify `TreeOid` parity via `verify_tasks_integrated`).
  - Removed `GIT_HOOK_REJECTED` and `GIT_HOOK_MUTATED_TREE` from `ErrorCode` (`30 -> 28` canonical variants), `src/mcp/metadata.rs`, and legacy `#![allow(dead_code, unused_imports)]` suppressions, `core`/`engine` module shims, and temporary deleted-symbol allowlists across `crates/` and `tests/commitment_integrity`.

## [0.6.1] - 2026-11-18

This maintenance and architectural hardening release enforces single-owner boundaries (`INV-SINGLE-OWNER`) across validation, glob matching, `WhenExpr` parsing, configuration loading, and process inspection, eliminates tautological verification paths, hardens SQLite read-only and schema `v2` handling, and unifies CI and release automation.

### Changed

- **Single-Owner Governance & Engine Unification (`INV-SINGLE-OWNER`)**:
  - Unified workspace, profile, spec, and cross-spec/cross-workspace dependency validation in `crates/acdd-state` (`validate` + `usecases::deps`), replacing the duplicate validator in `src/cli/validate.rs` with a thin adapter (`< 150` lines).
  - Consolidated brace-aware `{a,b}` glob expansion, path admission, and pattern/scope overlap matching into `acdd_core::path_policy` (`expand_glob_braces`, `glob_matches`, `patterns_overlap`, `scopes_overlap`, `WorkspacePathPolicy::from_workspace_config`), removing duplicate engines from `acdd-state/profile` and `acdd-state/machine/schedule`.
  - Consolidated `WhenExpr` parsing/evaluation in `acdd_state::profile::when` (reused by `machine/graph.rs`) and cross-platform `read_process_start_time` in `acdd_core::sys`.
  - Enforced strict `acdd.yaml` parsing (`#[serde(deny_unknown_fields)]`), explicit legacy `0.5.x` key rejection (`CONFIG_MIGRATION_REQUIRED`), linked-workspace path/name checks (`load_adapter_strict` / `load_adapter_report`), and pruned 3 dead `Migration*` variants from `ErrorCode` (`33 -> 30`).
- **Domain-Pure Embedded Profiles & Profile Inheritance**:
  - Removed hardcoded Rust/Unix exit codes (`101`, `134`) and `.acdd/frameworks` assumptions from embedded `default.yaml` (`expected_failure: {}` accepts runtime failures `1..=125` with `0` compile errors).
  - Fixed `inherit.rs` `tools: null`, `tools` + `tools_add`, `use_template` overrides, `profiles_dirs`, and top-level `scope_args_by_pattern` propagation.
- **Unified CI & Release Pipeline**:
  - Consolidated CI testing and multi-platform release packaging/publishing into [`.github/workflows/ci.yml`](.github/workflows/ci.yml).
- **Workspace Version `0.6.1`**:
  - Bumped all workspace crates (`contextunity-acdd`, `acdd-core`, `acdd-index`, `acdd-state`) and installation documentation to `0.6.1`.

### Fixed

- **Live `submit` Freshness, `code.seam`, `docs.links`, and Runner Expansion**:
  - Added `DomainProvider::observe_freshness` and `path_policy` propagation on `DomainCheckReq`/`DomainContextReq` so `acdd submit` verifies live freshness digests rather than trusting cached trace metadata, alongside container-scoped tree hashing and `{file_stem}` / `{path}` expansion in `runner/command.rs`.
  - Fixed `code.seam` to filter deleted files, support pure-deletion/test/type-only modules, honor `WorkspacePathPolicy`, and remove the 5-symbol truncation cap; fixed `docs.links` to pass when `admitted_scope` contains zero Markdown files.
  - Enforced physical `modules.code` / `modules.docs` disablement: index builds omit disabled sources (producing an empty index when `code: false` and `docs: false`), while `query` / `ast` / `docs` CLI commands and disabled MCP tools/read modes fail closed with `FEATURE_DISABLED`; fixed `extract_pre_task_slice` to pick the latest accepted blueprint revision, preserved `context:` lens YAML order without budget overflow, and prevented `sync_archive_to_primary` from committing directly on `main`.
- **`PF-002` `ast_grep_search` Local-Variable Recall**:
  - Restricted `nodes.name` SQL prefiltering in `ast_grep_search` / `acdd ast grep` strictly to top-level indexed declaration AST kinds so local bindings and assignments (`x = $EXPR`) keep 100% recall.
- **SQLite `READ_ONLY`-First, Schema `v2` (`runs.spec_id`), and Integration/Test Fixtures**:
  - Updated `StateReader` to open `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NOFOLLOW` first (with WAL `-shm` recovery without unintended writes), bumped state schema to `v2` adding `runs.spec_id`, hardened `git_ops/integrate.rs` blob-OID verification and crash-recovery cleanup manifests, added `INV-SINGLE-OWNER` architectural fences in `tests/commitment_integrity/state_boundaries.rs`, and updated stale `tasks_db` fixtures in `tests/mcp/**` to `state_db`.

## [0.6.0] - 2026-11-17

This release replaces the legacy task engine with a unified, domain-agnostic profile, workflow graph, and SQLite state engine (`crates/acdd-core` + `crates/acdd-state`), introduces pluggable `DomainProvider` extensions, flattens the CLI and MCP surface around `.acdd/state.sqlite`, consolidates ADRs to `0001..0012`, promotes `ROADMAP.md`, and documents manual `0.5 -> 0.6` upgrading.

### Added

- **Leaf SPI & Unified State Engine (`crates/acdd-core`, `crates/acdd-state`)**:
  - Consolidated pure validated IDs (`ids`), error codes (`errors`), normalized `WorkspacePathPolicy` predicates (`path_policy`), `SchemaDef` (`schema`), and `DomainProvider` SPI (`ports`) into the strict leaf crate `acdd-core`.
  - Introduced `acdd-state` with a 9-table `.acdd/state.sqlite` store, CAS precondition/versioning transitions, unified `git:` isolation & `save:` strategies, 6-tier budget context compiler, wave scheduler/runner, and deterministic failpoint recovery.
  - Wired host `src/state_bridge/` (`CodeDomainProvider` + `DocsDomainProvider`) with live worktree AST checks, `index_generation`/`live_files_digest` cache keying, and read-only SQLite query enforcement, plus the [domain extensions guide](docs/architecture/domain-extensions.md) for thin `crates/acdd-domain-*` shim-crates.
- **Flat CLI & 19+Plugin MCP Surface**:
  - Unified lifecycle CLI commands (`init`, `start`, `draft`, `status`, `list`, `show`, `next`, `claim`, `verify`, `submit`, `extend-scope`, `reopen`, `sync`, `subtask`, `blackboard`, `snapshot`, `rollback`, `integrate`, `clear`, `run`, `tool`, `validate`).
  - Exposed 19 built-in MCP tools (`acdd_state`, `acdd_claim`, `acdd_verify`, `acdd_submit`, `acdd_blackboard`, `acdd_guide`, `acdd_read`, plus code-map, AST, and doc tools) alongside dynamic `<domain>_<name>` plugin tools gated by `acdd.yaml` `modules:`.
- **Consolidated Architecture, Performance (`PF-002`, `AR-001`) & Roadmap (`0001..0012`)**:
  - Implemented and archived `PF-002` (`docs/milestones/archive/PF-002-indexing-delta-and-query-acceleration.md`): single-pass positioned `payloads.bin` spooling, expanded `CompactTag` + `ACDD-LOCAL-FACTS` binary string-table pooling, parallel `ExtractionCache` delta with batch Zstd hydration and `TEMP TABLE` frontier lookups, and 100%-recall literal-anchor AST prefiltering (`PreparedAstMatcher`).
  - Implemented and archived `AR-001` (`docs/milestones/archive/AR-001-borrowed-data-and-composable-execution.md`): borrowed surface dispatch and single `Adapter` reuse, in-place MCP payload compaction, moved cold-extraction candidates, borrowed runner role context, workspace-wide deduplication onto `acdd-core` (`format`, `fs`, `lock`, `git`, `telemetry`, `config`), de-monomorphized CLI (`&mut dyn Write`) and state (`&dyn StateBackend` `exec_tx_dyn`) dispatch, deterministic linker/directory ordering, and `code_map_inspect` `symbol`/`file_path` aliases plus single-language directory auto-inference on `ast_grep_search`.
  - Hardened macOS/APFS SQLite safety (`PRAGMA journal_mode = DELETE` on `state.bak.sqlite`, non-creating read-only WAL fallback, canonicalized `NOFOLLOW` paths).
  - Consolidated legacy ADRs into 12 accepted decisions (`docs/adr/0001..0012`) and promoted `ROADMAP.md` to the repository root.

### Changed

- **Workspace Version `0.6.0` & 3-Library-Crate DAG**: Bumped all workspace crates (`contextunity-acdd`, `acdd-core`, `acdd-index`, `acdd-state`) to `0.6.0`.

### Removed

- **Legacy Task Engine & Surface (`crates/acdd-tasks`)**: Decommissioned `crates/acdd-tasks`, `src/engine/tasks.rs`, legacy CLI groups (`milestone`, `plan`, `workflow`, `task`, `checkpoint`), and legacy MCP tools (`task_*`, `session_checkpoint`, `forge_guide`).

## [0.5.3] - 2026-11-15

This release completes the unified `contextunity-acdd` ecosystem transition (Milestone IN-002), brings extensive cross-platform macOS/Linux hardening (Milestone AR-001), strengthens orchestrator and multi-agent wave lifecycles, and resolves release publishing and test maintenance bottlenecks.

### Breaking changes

- **One-Pass Ecosystem Rename (`contextunity-acdd`)**:
  - Renamed the distribution to `contextunity-acdd`, the primary executable and companion skill to `acdd`, and the MCP single-shot reader to `acdd_read`.
  - Renamed workspace crates to `acdd-core`, `acdd-index`, and `acdd-tasks`.
  - Configuration and runtime stores now use `acdd.yaml` and `.acdd/` (with `.acdd/code-map.sqlite` and `.acdd/tasks.sqlite`).
  - Environment variables now use the `ACDD_` prefix (`ACDD_WORKSPACE_ROOT`, `ACDD_RELEASE_CHANNEL`, etc.).
  - Release archives are now published as `contextunity-acdd-<target>.tar.gz`.
  - Standardized managed marker comments across documentation and agent instructions to `<!-- acdd:<name>:start -->` / `<!-- acdd:<name>:end -->`.
  - All legacy aliases, shims, and fallback flags have been retired per `INV-ONE-PASS-IDENTITY`.

### Fixed

- **CI Rolling Nightly Publish**: Resolved HTTP 422 `Reference does not exist` during the `publish` stage in `.github/workflows/release.yml` by checking ref existence via GitHub API, using `POST` for missing refs and `PATCH` for existing ones, and decoupling initial release creation from rolling tag updates.
- **macOS & Cross-Platform Boundaries**:
  - Fixed path canonicalization, `/private/var/folders` symlink resolution, and case-insensitive filesystem boundaries on macOS (`crates/acdd-core/src/fs.rs`).
  - Confined SQLite database opening (`confined_database_open_path`) to prevent alias and symlink traversal escapes outside the workspace root.
  - Fixed process signaling and discovery (`SIGUSR1` / `SIGTERM`) in `acdd reload` across Darwin and Linux.
  - Hardened scanner limits and symlink cycle detection during deep directory traversal.
- **Orchestrator, Wave Concurrency & Workflow Parity**:
  - Fixed parallel execution races, role runner environment propagation, and dependency resolution in multi-agent wave dispatchers (`engine/orchestrator/waves.rs`, `spawner.rs`).
  - Hardened candidate snapshot verification and evidence compilation to prevent drift and enforce strict gate transition contracts.
  - Fixed worktree isolation tracking and candidate snapshot recovery in concurrent task workflows.
- **Test Invariant Hardening & Performance**:
  - Resolved SQLite WAL/SHM sidecar publication hazard in `src/engine/pipeline.rs::atomic_build` by checkpointing WAL (`TRUNCATE`), switching to `PRAGMA journal_mode=DELETE;`, and cleaning regular-file `-wal`/`-shm`/`-journal` sidecars under `exclusive_lock` before final publication (verified via `tests/core/database_guard.rs::output_sidecar_hazards_preserve_generation`).
  - Strengthened repository test-suite authoring invariants (shared read-only indexed fixtures, in-memory `TasksStore` vs `WaveHarness` subprocess separation, integration binary budget, and zero tautological/meta-test bloat) across `AGENTS.md`, `TESTS.md`, `tests/AGENTS.md`, `tests/acdd/AGENTS.md`, and `docs/architecture/test-harness.md`, while keeping shared skills (`skills/test-suite-refactor/SKILL.md`, `skills/test-contract-seam/SKILL.md`) repository-agnostic.
  - Expanded Milestone `AR-001` (`AR-001-borrowed-data-and-composable-execution.md`), authored Milestone `PF-002` (`PF-002-indexing-delta-and-query-acceleration.md`), and created `docs/plans/test-suite-decomposition-and-shared-fixtures.md`.
  - Cleaned up redundant and fragile test theater: eliminated tautological enum self-comparisons, struct setter echoes, test-harness meta-tests, repetitive Cargo.toml string assertions, and brittle CI YAML inspection tests.
  - Replaced cloned heavy test harnesses with table-driven test matrices across `incremental`, `mcp/freshness`, and `installer` test suites, drastically reducing test runtime and unnecessary subprocess spawns.
  - Hardened SQLite VM budget test (`compact_summary_call_counts_obey_vm_budget_and_reset_connection`) by expanding recursive fanout bounds from 10M to 50M rows, ensuring deterministic `QueryBudget` interrupt across ultra-fast Apple Silicon CPUs.
- **Documentation Clarification**: Cleaned up duplicated ACDD acronym definitions in `README.md` and `INSTALL.md` to reference the ACDD lifecycle cleanly.

## [0.5.2] - 2026-11-13

This release introduces reviewed pre-task `blueprint_synthesis` planning, recursive `inherit: default` profile overlays, conditional cross-task seam verification, and integrated post-task milestone closure (`verify` -> `polish` <-> `milestone_review` -> `handoff`). It also finalizes schema `v7` task-store alignment, removes legacy profile keywords, consolidates ACDD documentation under [`docs/reference/acdd.md`](docs/reference/acdd.md), and wires automated GitHub release notes from this file.

### Added

- **Reviewed `blueprint_synthesis` Pre-Task Gate**: Added the two-stage root `blueprint_synthesis` container (`synthesize` -> `review`) with reusable `proofs.blueprint` schema, grounded symbol/invariant citations, per-task slice fan-out into `gate_transitions` (`subject = <full_task_id>`), and automatic task-scoped injection on `task claim`.
- **Recursive Profile Inheritance (`inherit: default` vs `inherit: none`)**: Repository overlays now merge `gates:` recursively by gate `id` and `- tasks:` container onto `acdd.default.yaml` before normalization, allowing compact project-level command bindings.
- **Conditional Seam & Post-Task Closure Pipeline**: Added the language-neutral `seam` container (`when: seam`: `seam.integrate` -> `seam.review`) inside `- tasks:` and aligned post-task milestone closure on `verify` -> `polish` <-> `milestone_review` -> `handoff`.
- **Standalone Artifact Authoring Workflows**: Added taskless root-gate workflows (`author-milestone.workflow.yaml`, `author-plan.workflow.yaml`, `author-workflow.workflow.yaml`) under `docs/workflows/` (with portable copies in `skills/contextunity-forge/references/acdd-profile-examples/`).
- **ACDD Architecture & Walkthrough Documentation**: Added full documentation in [ACDD reference](docs/reference/acdd.md) and symlinked `docs/reference/acdd_profile.yaml.example` to the Forge skill reference.
- **Release Notes Automation**: Added `CHANGELOG.md` and automated release-notes extraction in `.github/workflows/release.yml` for `v*` tag releases.

### Changed

- **Version `0.5.2`**: Bumped workspace crates (`contextunity-forge-mcp`, `forge-core`, `forge-index`, `forge-tasks`), installation docs, and workspace contract tests to `0.5.2`.
- **Lean Repository Overlay**: Simplified `.forge/acdd/profile.yaml` to an `inherit: default` overlay binding local `commands` and `scope_args_by_pattern`.
- **Modularized Task Lifecycle Engine**: Split task lifecycle handling into `crates/forge-tasks/src/engine/lifecycle/` modules and standardized CLI guide gate lists and validation probes (`src/cli/guide.rs`, `src/cli/validate.rs`).
- **Canonical Documentation Alignment**: Shortened the `README.md` ACDD summary in favor of [docs/reference/acdd.md](docs/reference/acdd.md), deduplicated `docs/reference/profiles.md`, and unified canonical profile terminology (`save`, `fail`, `loop`, `need`, `absorb`) across docs and skills.

### Removed

- **Legacy Profile & Runtime Compatibility**: Removed legacy profile keywords (`contract_synthesis`, `persistence`, `reject_routing`, `reject_to`, `review_sources`, `receipt_review`, `sha_snapshot`, `absorb_working_tree`), unused `doc_writer` / `milestone.doc` defaults from `acdd.default.yaml`, pre-v7 SQLite runtime compatibility fallbacks, and duplicate `docs/future/references/acdd_profile.v2.yaml.example`.

## [0.5.1-alpha.2] - 2026-11-11

A targeted stabilization release hardening host environment isolation, non-Git workspace ignore handling, and CLI stdio transport behavior for CI and packaged installations.

### Fixed

- **CI, Host Isolation & Stdio Transport**: Fixed host environment isolation edge cases, added non-git workspace ignore handling, and resolved dash stdio transport handling in CLI tests.

## [0.5.1-alpha.1] - 2026-11-11

Introduced streamlined cross-platform distribution via `install.sh`, automated GitHub release artifacts with checksums, companion ACDD onboarding skills, and hardened SQLite checkpoint recovery.

### Added

- **Cross-Platform Installer & Release Channels**: Added `install.sh` with baked-in release channel support (`latest` / `--nightly`), CI/CD cross-compilation matrix (Linux x86_64/arm64, macOS x86_64/arm64), and `SHA256SUMS` verification.
- **ACDD Onboarding Skill**: Bundled ACDD onboarding guidance and domain profile examples in `skills/contextunity-forge/`.

### Fixed

- **Checkpoint Recovery & Lifecycle Segregation**: Improved `milestone db-recover` to restore active checkpoints while respecting task scopes, enforced fail-closed artifact ownership, and unified state clearing.

## [0.5.0-alpha.1] - 2026-11-10

Delivered the headless orchestrator and isolated role-runner architecture (`workflow run`, `plan run`, wave execution), explicit worker-ID separation without host session scraping, and matching documentation updates.

### Added

- **Headless Orchestrator & Role Runners**: Implemented headless task/wave execution (`workflow run`, `plan run`), milestone wave runner, isolated role process spawner, and worker separation independent of host session scraping.
- **Direct Symbol Read Alias & Guide Enhancements**: Added `symbol` selector alias on `forge_read` and exposed lifecycle gates and subtasks in `forge_guide`.

### Changed

- **Documentation & Delivery Alignment**: Aligned `README.md`, `INSTALL.md`, and reference docs with headless execution and autonomous delivery behavior.

## [0.4.1] - 2026-11-09

Added structural duplicate detection, explicit verification targets (`--test` / `--seam`), deeper Rust ecosystem/trait resolution, and modular decomposition across the task engine and test suite.

### Added

- **Structural Duplicate Detection**: Added `duplicates` operation to `code_map_query` and tightened clone/duplication detection across the codebase.
- **Explicit Scoped Verification Targets**: Added explicit `--test` and `--seam` target flags to `task verify`, removing brittle heuristic target guessing.
- **Rust Ecosystem Manifest & Trait Resolution**: Added Rust std/prelude/Cargo ecosystem packs, closure/tuple inference, chained receiver coverage, and faster cold SQLite/FTS persistence.

### Changed

- **Modular Task Engine & Domain Test Suite**: Decomposed the task engine, gate graph, and profile parsers, and refactored test suites into focused domain modules; repaired framework indexing regressions and optimized indexing/linking pipelines.

## [0.4.0] - 2026-10-31

Split the codebase into a four-crate Cargo workspace (`forge-core`, `forge-index`, `forge-tasks`, `contextunity-forge-mcp`) alongside hierarchical ACDD gate AST compilation, declarative multi-language framework packs, SQL/ORM schema indexing, and 96 KiB bounded MCP payloads.

### Added

- **Hierarchical ACDD Gates & Profiles**: Implemented the hierarchical ACDD gate AST, modular catalogs, command-proof execution traces, atomic SQLite checkpoints, and scoped Git candidate snapshots.
- **Declarative Framework Packs**: Added language/framework semantic packs for Django/ORM, FastAPI, Starlette, Nuxt/Vue/Pinia, HTMX, Alpine.js, GridViewSpec, and Rust.
- **SQL Schema Indexing & Topology Queries**: Added SQL/ORM schema extraction and table linking, entrypoint classification, directory boundary slicing, and hierarchy/test-gap traversals.
- **Bounded 96 KiB MCP Payloads & Handoff Pruning**: Enforced bounded MCP response budgets with graceful pagination and SQLite milestone handoff pruning with `milestone_tombstones`.

### Changed

- **Workspace Crate Split**: Split the monolithic crate into a four-crate Cargo workspace (`forge-core`, `forge-index`, `forge-tasks`, and `contextunity-forge-mcp`).

## [0.3.1] - 2026-10-19

A focused bug-fix release resolving workspace manifest discovery during MCP admission.

### Fixed

- **MCP Workspace Manifest Admission**: Fixed manifest discovery during MCP server startup and workspace admission.

## [0.3.0] - 2026-10-11

Introduced declarative ACDD governance profiles, the `task_blackboard` SQLite store, zero-downtime `SIGHUP` MCP server reload, serde-backed framework manifests, and single MIT licensing.

### Added

- **Declarative ACDD Profiles & Task Blackboard**: Introduced declarative profile loading, `task_blackboard` SQLite store and MCP/CLI tooling, subtask lifecycles, direct in-memory JSON proof submission, and milestone delivery rollups.
- **SIGHUP Zero-Downtime Hot-Reload & Compaction**: Added SIGHUP reload support for running MCP servers and compacted response payloads across search, removal proofs, tasks, and checkpoints.
- **Serde Framework Manifests**: Added declarative serde-backed framework manifest loading.

### Changed

- **MIT License & Documentation Scaffold**: Adopted single MIT license and reorganized reference, architecture, and skill documentation.

## [0.2.0] - 2026-09-26

Initial public release of the pure-Rust `contextunity-forge-mcp` MCP server and CLI, unifying Tree-sitter AST code graphs, living documentation indexing, deterministic Merkle commitments, and local task/milestone lifecycles in a single binary.

### Added

- **Initial Native Rust Forge Engine**: Released the standalone `contextunity-forge-mcp` MCP server and CLI featuring Tree-sitter AST indexing (`.forge/code-map.sqlite`), single-shot digest-verified symbol reads (`forge_read`), `ast_grep_search`, living documentation indexing, deterministic Merkle commitments, and SQLite task/milestone lifecycle management.

[Unreleased]: https://github.com/ContextUnity/contextunity-acdd/compare/v0.9.0...HEAD
[0.9.0]: https://github.com/ContextUnity/contextunity-acdd/compare/v0.8.2...v0.9.0
[0.8.2]: https://github.com/ContextUnity/contextunity-acdd/compare/v0.8.1...v0.8.2
[0.8.1]: https://github.com/ContextUnity/contextunity-acdd/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/ContextUnity/contextunity-acdd/compare/v0.7.1...v0.8.0
[0.7.1]: https://github.com/ContextUnity/contextunity-acdd/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/ContextUnity/contextunity-acdd/compare/v0.6.2...v0.7.0
[0.6.2]: https://github.com/ContextUnity/contextunity-acdd/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/ContextUnity/contextunity-acdd/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/ContextUnity/contextunity-acdd/compare/v0.5.3...v0.6.0
[0.5.3]: https://github.com/ContextUnity/contextunity-acdd/compare/v0.5.2...v0.5.3
[0.5.2]: https://github.com/ContextUnity/contextunity-forge-mcp/compare/v0.5.1-alpha.2...v0.5.2
[0.5.1-alpha.2]: https://github.com/ContextUnity/contextunity-forge-mcp/compare/v0.5.1-alpha.1...v0.5.1-alpha.2
[0.5.1-alpha.1]: https://github.com/ContextUnity/contextunity-forge-mcp/compare/v0.5.0-alpha.1...v0.5.1-alpha.1
[0.5.0-alpha.1]: https://github.com/ContextUnity/contextunity-forge-mcp/compare/a813f830c...v0.5.0-alpha.1
[0.4.1]: https://github.com/ContextUnity/contextunity-forge-mcp/compare/be3733967...a813f830c
[0.4.0]: https://github.com/ContextUnity/contextunity-forge-mcp/compare/1dc907d8c...be3733967
[0.3.1]: https://github.com/ContextUnity/contextunity-forge-mcp/compare/7762ff86c...1dc907d8c
[0.3.0]: https://github.com/ContextUnity/contextunity-forge-mcp/compare/f502c69dd...7762ff86c
[0.2.0]: https://github.com/ContextUnity/contextunity-forge-mcp/commit/f502c69dd
