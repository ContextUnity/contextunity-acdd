---
id: LN-008-clean-linter-architecture-and-engine-hardening
title: "Clean linter architecture, caller-scoped allow policy, dominance, read-only isolation, and rule consolidation"
spec: contract
status: planned
depends_on: []
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/languages/manifests/
  - crates/acdd-index/src/pipeline/
  - src/cli/
  - src/format/
  - src/mcp/
  - src/state_bridge/
  - src/telemetry.rs
  - .acdd/lint/
  - docs/adr/
  - docs/architecture/
  - docs/reference/
  - docs/runbooks/limits-and-freshness.md
  - docs/milestones/LN-008-clean-linter-architecture-and-engine-hardening.md
  - AGENTS.md
  - ROADMAP.md
  - CHANGELOG.md
  - tests/
invariants:
  - 'INV-READ-SURFACES-RESPONSE-ONLY: Explicit `--db <foreign>` mismatches fail closed with `DB_WORKSPACE_ROOT_MISMATCH` instead of triggering cold rebuilds, and read-only CLI queries never append spans to an unrelated active run `traces.jsonl`.'
  - 'INV-SINGLE-OWNER: `RuleMetadata` (`axis`, `dominance`), `LintViolation.caller`, and the single `SuppressionPipeline` (`raw -> visible/suppressed/stale`) own rule classification, allow matching, and score projection across CLI, MCP, `lint.lint`, and `analyze --mode score`.'
  - 'INV-SCORE-NO-DOUBLE-PENALTY: Suppressed findings never penalize primary rule axes; documented caller-scoped allow entries (`caller` + non-empty `reason`) incur `0.0` debt in `Boundary & Doc Alignment`, legacy entries without `caller` or `reason` incur `0.5` `lint.allow_override`, and unmatched entries emit `lint.stale_allow_entry`.'
  - 'INV-LINT-CONTRACT-CRATE: `AstMatch` (`span`, `parent_span`, `bindings`) and `AstCombinator` v2 (`precedes`/`follows`, metavar unification) live in pure `crates/acdd-lint` without `rusqlite` or `tree-sitter` (ADR 0016).'
  - 'INV-NO-DEAD-CODE-SHIMS: Retired `build_with_cache_dir`, `TEST-ISOLATED-EXTRACTION-CACHE`, duplicate `ARCH-ACYCLIC-HOST-MODULES`, and fragile AST rules superseded by typestate/single-owner APIs are removed cleanly.'
acceptance_criteria:
  - 'AC-1: Foreign `--db` fails closed with `DB_WORKSPACE_ROOT_MISMATCH`; read-only CLI queries skip active-run `traces.jsonl` unless `--run`/`ACDD_RUN`/`TRACEPARENT` or a lifecycle command is active; `write_entry_sync` caches `load_adapter`; `preload_dependency_registry` never poisons `OnceLock` with `workspace_root = None`; and `batch.rs` returns typed errors (zero SQL-error-to-empty-`Ok` in `file_digests`/`preload_previous_end_lines`/`expand_inbound_wave`), handles negative/qualified batch selectors with bounded queries (`PF-008 #2786`), and removes unused `root`/`_opts` parameters from `resolve_symbol_defining_paths_batch`.'
  - 'AC-2: `LintViolation` carries `caller`, `axis` (from `RuleMetadata`, replacing ID-prefix routing), `via`, `allow_status`, and `suppressed_by_dominance`; `DominanceRank` (`dead_tails > visibility > shape`) suppresses redundant child findings on the same `(path, owner_symbol)`; `SuppressionPipeline` enforces two-tier `allow.yaml` scoring (`0.0` for `caller + reason`, `0.5` legacy `lint.allow_override`, `lint.stale_allow_entry` for dead entries); all 6 `.acdd/lint/allow.yaml` entries bind to true loop-owner callers; `score.rs` is split along domain seams below 1000 LOC; Markdown `hotspots` print `path :: symbol [top_signals]` and `—` for `unavailable` axes; and `PF-008 #2800` prose in `docs/architecture/performance.md` is corrected.'
  - 'AC-3: `ast/search/mod.rs` checks leaf wildcard nodes strictly for multiline `$$$X` (no match-everything `block` prefix bug) and skips unsupported file languages during directory search; `AstCombinator` v2 unifies `$VAR` bindings across leaves and supports `precedes`/`follows` (`PF-008 #2791`); and `ARCH-NO-DOUBLE-BEGIN-DEFERRED` plus `ARCH-WORKTREE-DB-DEFAULT-CHECK` are superseded by typestate `DeferredCodeMapTx` and a single private `linked_worktree_primary` overlay router (`boundary_entry`) covering all 11 call sites.'
  - 'AC-4: Built-in `perf.no_io_in_loop` (`warn` default, `error` in `acdd` via `settings.yaml`) evaluates declarative I/O sinks from `LanguageProfile`/framework manifests (Rust/Python/TS) via memoized N-hop BFS (depth 3–4) with exact enclosing `node_hash`, partial-coverage telemetry for unknown call-sites, and live-edit parity (activating the `Performance` axis in product repos); and `syntax.weakened_assertion` removes its `all_prod` fallback, credits transitive helpers, separates neutral expected-literal edits from assertion weakening, supports test-only diffs, and is promoted to `severity: error` matching `ROADMAP.md`.'
  - 'AC-5: Repository rules consolidate from `122` (`84` YAML + `38` docs) to `~76–79` without coverage loss (`22->1` lang, `8->1` read-surface, `3->1` collections, `4->2` state-context, `2->1` walk/temp/set_current_dir, `5` DAG pairs via `forbid_external_symbols`, `2` doc-pairs, remove `ARCH-ACYCLIC-HOST-MODULES` and `TEST-ISOLATED-EXTRACTION-CACHE` + `build_with_cache_dir`, add `ARCH-NO-HARDCODED-FRAMEWORK-IN-GENERIC`), `.acdd/lint/` consolidates to 4 files (`zones.yaml`, `settings.yaml`, `rules.yaml`, `allow.yaml`), and `max_file_prod_lines` / `max_file_prod_lines_error` align at `800` warn / `1000` error across `settings.yaml`, `AGENTS.md`, and `docs/architecture/modularity.md`.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# LN-008: Clean linter architecture, evidence contracts, and engine hardening

Establishes a clean, non-overlapping linter architecture under ADR 0016/0017 while closing all P0/P1 read-only safety defects and all 6 deferred leftovers from `PF-008` (`#2786`, `#2791`, `#2800`, unused `resolve_symbol_defining_paths_batch` params, telemetry `load_adapter` caching, and `allow.yaml` caller scoping). Synthesized and live-verified from the 3-auditor 6-repository review (`neon-high-master-architecture-plan.md`).

## Tasks in this milestone

### task: readonly-isolation-batch-correctness-and-oncelock

```yaml
task_ref: readonly-isolation-batch-correctness-and-oncelock
target: "Fail closed on foreign `--db` workspace mismatches, stop read-only CLI queries from writing active-run `traces.jsonl`, cache `load_adapter` in `write_entry_sync`, propagate typed errors in `batch.rs` (`PF-008 #2786`), and remove unused parameters from `resolve_symbol_defining_paths_batch`"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/errors.rs
  - crates/acdd-index/src/db/reader/open.rs
  - crates/acdd-index/src/db/reader/batch.rs
  - crates/acdd-index/src/db/reader/selectors.rs
  - crates/acdd-index/src/db/facade/batch_facade.rs
  - src/state_bridge/services.rs
  - src/state_bridge/mod.rs
  - src/state_bridge/code_domain/claims.rs
  - src/cli/mod.rs
  - src/telemetry.rs
  - docs/reference/tasks.md
  - docs/runbooks/limits-and-freshness.md
  - tests/core/
  - tests/mcp/
invariants:
  - 'INV-READ-SURFACES-RESPONSE-ONLY: Read-only queries never rebuild foreign SQLite databases and never append spans to an unrelated active run trace file.'
acceptance_criteria:
  - 'AC-1: Passing `--db <foreign.sqlite>` returns `DB_WORKSPACE_ROOT_MISMATCH` without cold rebuild; read-only CLI commands write `traces.jsonl` only for lifecycle commands or explicit `--run`/`ACDD_RUN`/`TRACEPARENT`; `write_entry_sync` caches `load_adapter`; `file_digests`, `preload_previous_end_lines`, and `expand_inbound_wave` propagate typed SQL errors instead of returning empty `Ok(...)` while negative/qualified batch selectors remain bounded (`PF-008 #2786`); and unused `root`/`_opts` are removed from `resolve_symbol_defining_paths_batch`. (The `preload_dependency_registry` `OnceLock` fix lives in `violation-caller-allow-policy-dominance-and-score`, which owns `db/lint/registry.rs`.)'
status: planned
subtasks:
  - subtask_ref: readonly-db-mismatch-and-traces-gating
    title: "Enforce fail-closed DB_WORKSPACE_ROOT_MISMATCH on foreign --db and gate traces.jsonl appends to lifecycle commands or explicit run selectors"
  - subtask_ref: telemetry-cache-and-batch-typed-errors
    title: "Cache load_adapter in write_entry_sync, type batch.rs errors (#2786), and drop unused params in batch_facade.rs"
```

### task: violation-caller-allow-policy-dominance-and-score

```yaml
task_ref: violation-caller-allow-policy-dominance-and-score
target: "Add `LintViolation.caller`, `RuleMetadata.axis`, and `DominanceRank` (`dead_tails > visibility > shape`), unify `SuppressionPipeline` (`raw -> visible/suppressed/stale`) with two-tier `allow.yaml` scoring (`0.0` for `caller + reason`, `0.5` legacy `lint.allow_override`, `lint.stale_allow_entry`), narrow all 6 `.acdd/lint/allow.yaml` entries to true loop-owner callers, split `score.rs` (985 LOC), render `hotspots` with `symbol` and `unavailable` as `—`, and fix `PF-008 #2800`"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-lint/src/allow.rs
  - crates/acdd-lint/src/metadata.rs
  - crates/acdd-lint/src/lib.rs
  - crates/acdd-lint/src/rule.rs
  - crates/acdd-lint/src/settings/
  - crates/acdd-index/src/db/lint/types/
  - crates/acdd-index/src/db/lint/allow.rs
  - crates/acdd-index/src/db/lint/mod.rs
  - crates/acdd-index/src/db/lint/eval.rs
  - crates/acdd-index/src/db/lint/registry.rs
  - crates/acdd-index/src/db/lint/arch/
  - crates/acdd-index/src/db/lint/catalog/
  - crates/acdd-index/src/db/lint/design_depth/
  - crates/acdd-index/src/db/lint/hygiene/
  - crates/acdd-index/src/db/lint/edit_pulse/
  - crates/acdd-index/src/db/lint/duplicates.rs
  - crates/acdd-index/src/db/lint/syntax.rs
  - crates/acdd-index/src/db/lint/docs_lint.rs
  - crates/acdd-index/src/db/analyze/score.rs
  - crates/acdd-index/src/db/analyze/score/
  - crates/acdd-index/src/db/analyze/score_suggest.rs
  - src/format/analyze.rs
  - src/format/lint.rs
  - src/state_bridge/lint_domain/check.rs
  - .acdd/lint/allow.yaml
  - docs/architecture/performance.md
  - docs/reference/cli.md
  - docs/reference/mcp-tools.md
  - tests/acdd/
  - tests/query_context/diagnostics_and_source/
  - tests/query_context/selector_ergonomics.rs
invariants:
  - 'INV-SINGLE-OWNER: `RuleMetadata`, `LintViolation.caller`, and `SuppressionPipeline` are the sole owners of axis routing, dominance suppression, allow matching, and score projection.'
  - 'INV-SCORE-NO-DOUBLE-PENALTY: Suppressed findings never penalize primary axes; documented `caller + reason` exceptions cost `0.0` while legacy omissions cost `0.5` `lint.allow_override`.'
acceptance_criteria:
  - 'AC-2: `LintViolation` populates `caller` (enclosing callable/loop owner), `axis` (from `RuleMetadata`), `via`, `allow_status`, and `suppressed_by_dominance`; `DominanceRank` suppresses lower-rank duplicate findings on the same `(path, owner_symbol)`; all 6 `.acdd/lint/allow.yaml` entries bind to true loop-owner callers (`list_owned_worktrees_info`, `cgroup_v2_available_memory_bytes`, `matching_servers`, `drive_task_gates`, `Server::admit` x2) so a new loop in the same file still errors; clean allowlisted workspace scores `100.00 / A` with `0.0` double penalty while legacy un-scoped allow fixtures still incur `0.5` `lint.allow_override` and dead entries warn `lint.stale_allow_entry`; `score.rs` is split below 1000 LOC; Markdown `hotspots` display `path :: symbol [top_signals]` and `unavailable` axes render as `—`; and `docs/architecture/performance.md` fixes `#2800` wording; and `preload_dependency_registry` never poisons its `OnceLock` with `workspace_root = None` (always seeded from `cx.sources.root()`, AC-1 item owned here with `registry.rs`).'
status: planned
subtasks:
  - subtask_ref: lint-violation-caller-rule-metadata-and-dominance
    title: "Add LintViolation.caller/via/allow_status, RuleMetadata.axis, and DominanceRank pass"
  - subtask_ref: suppression-pipeline-caller-allow-and-score-split
    title: "Implement unified SuppressionPipeline with two-tier allow scoring, narrow all 6 allow.yaml entries to loop owners, split score.rs, fix hotspots format, fix #2800, and seed the dependency-registry OnceLock from cx.sources.root()"
```

### task: ast-combinator-v2-wildcard-fix-and-typestate-guards

```yaml
task_ref: ast-combinator-v2-wildcard-fix-and-typestate-guards
target: "Fix multiline `$$$X` wildcard matching and unsupported-language directory skipping in `ast grep`, add `AstMatch` (`bindings` + `precedes`/`follows`) metavar unification to `AstCombinator` v2 in `acdd-lint` (`PF-008 #2791`), and supersede `ARCH-NO-DOUBLE-BEGIN-DEFERRED` and `ARCH-WORKTREE-DB-DEFAULT-CHECK` with typestate `DeferredCodeMapTx` and a single private `linked_worktree_primary` overlay router"
contract_revision: 1
depends_on:
  - readonly-isolation-batch-correctness-and-oncelock
  - violation-caller-allow-policy-dominance-and-score
tags:
  - default
scope:
  - crates/acdd-lint/src/ast_pattern.rs
  - crates/acdd-index/src/ast/search/
  - crates/acdd-index/src/db/lint/ast_pattern.rs
  - crates/acdd-index/src/db/facade/
  - crates/acdd-index/src/pipeline/delta.rs
  - src/mcp/server/admission.rs
  - src/state_bridge/worktree_db.rs
  - src/state_bridge/services.rs
  - src/state_bridge/lint_domain/check.rs
  - .acdd/lint/rules.yaml
  - docs/reference/mcp-tools.md
  - docs/reference/cli.md
  - docs/architecture/cross-platform.md
  - tests/core/
  - tests/mcp/
  - tests/query_context/ast_search.rs
invariants:
  - 'INV-LINT-CONTRACT-CRATE: `AstMatch` and `AstCombinator` v2 remain pure contract logic in `crates/acdd-lint` without `tree-sitter` or `rusqlite`.'
acceptance_criteria:
  - 'AC-3: Multiline `$$$X` matches only leaf wildcard nodes (zero match-everything `block` false positives) and directory `ast grep` skips unsupported languages; `AstCombinator` v2 unifies `$VAR` bindings across `pattern`/`inside`/`has` and supports `precedes`/`follows` with negative-binding eval fixtures; `DeferredCodeMapTx` prevents double `begin_deferred()` at compile time across all `admission.rs` sites; and a single private `linked_worktree_primary` router (`boundary_entry`) covers all 11 call sites, allowing removal of the two fragile AST YAML rules.'
status: planned
subtasks:
  - subtask_ref: ast-search-wildcard-fix-and-combinator-v2
    title: "Fix multiline $$$X leaf-wildcard check, skip unsupported languages in directory search, and implement AstMatch binding unification plus precedes/follows in AstCombinator v2"
  - subtask_ref: deferred-tx-typestate-and-overlay-router
    title: "Introduce DeferredCodeMapTx typestate and private linked_worktree_primary overlay router covering all 11 call sites, removing the 2 fragile AST rules"
```

### task: builtin-perf-io-in-loop-and-weakened-assertion

```yaml
task_ref: builtin-perf-io-in-loop-and-weakened-assertion
target: "Promote `PERF-NO-IO-IN-LOOP` into built-in `perf.no_io_in_loop` driven by `LanguageProfile`/manifest I/O sinks with memoized N-hop BFS (depth 3–4), exact enclosing `node_hash`, unknown-site partial coverage, and live-edit parity; and fix the 3 semantic bugs in `syntax.weakened_assertion` before promoting it to `severity: error` matching `ROADMAP.md`"
contract_revision: 1
depends_on:
  - violation-caller-allow-policy-dominance-and-score
  - ast-combinator-v2-wildcard-fix-and-typestate-guards
tags:
  - default
scope:
  - crates/acdd-lint/src/settings/
  - crates/acdd-index/src/languages/dependency_registry/registry.rs
  - crates/acdd-index/src/languages/manifests/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/analyze/score/
  - .acdd/lint/rules.yaml
  - .acdd/lint/zones.yaml
  - .acdd/lint/hygiene.yaml
  - .acdd/lint/allow.yaml
  - ROADMAP.md
  - docs/architecture/performance.md
  - docs/reference/configuration.md
  - tests/query_context/
  - tests/acdd/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Built-in `perf.no_io_in_loop` reads I/O sinks from `LanguageProfile` and framework manifests rather than hardcoded language branches, and unknown `in_loop` sites emit partial coverage instead of passing silently.'
acceptance_criteria:
  - 'AC-4: Built-in `perf.no_io_in_loop` (`warn` default, `error` override in the `acdd` repository lint settings, which `rule-consolidation-and-four-file-lint-layout` relocates into `settings.yaml`) detects direct and transitive (up to 3–4 hop) I/O sinks including `fs::read`, `fs::write`, `OpenOptions::open`, and unprefixed `Command::new` across Rust/Python/TS with live-edit parity and activates the `Performance` axis in product repos; and `syntax.weakened_assertion` removes its `all_prod` fallback, credits transitive helpers, distinguishes neutral expected-literal edits from weakening, supports test-only diffs, and passes as `severity: error`.'
status: planned
subtasks:
  - subtask_ref: builtin-perf-no-io-in-loop-nhop-bfs
    title: "Implement built-in perf.no_io_in_loop with manifest/profile I/O sinks, memoized N-hop BFS, unknown-site partial coverage, and live-edit parity"
  - subtask_ref: repair-and-promote-weakened-assertion
    title: "Remove all_prod fallback, add transitive helper credit, separate expected-literal changes, support test-only diffs, and promote syntax.weakened_assertion to error"
```

### task: rule-consolidation-and-four-file-lint-layout

```yaml
task_ref: rule-consolidation-and-four-file-lint-layout
target: "Consolidate repository rules from `122` (`84` YAML + `38` docs) to `~76–79` without coverage loss, add `forbid_external_symbols` to `allow_only_dependencies` and `ARCH-NO-HARDCODED-FRAMEWORK-IN-GENERIC`, retire `TEST-ISOLATED-EXTRACTION-CACHE` + dead `build_with_cache_dir`, unify `.acdd/lint/` into 4 files (`zones.yaml`, `settings.yaml`, `rules.yaml`, `allow.yaml`), and align `800/1000` prod-file LOC limits across `settings.yaml`, `AGENTS.md`, and `docs/architecture/modularity.md`"
contract_revision: 1
depends_on:
  - ast-combinator-v2-wildcard-fix-and-typestate-guards
  - builtin-perf-io-in-loop-and-weakened-assertion
tags:
  - default
scope:
  - crates/acdd-lint/src/rule.rs
  - crates/acdd-lint/src/lint_file.rs
  - crates/acdd-lint/src/architecture.rs
  - crates/acdd-lint/src/settings/
  - crates/acdd-index/src/db/lint/arch/
  - crates/acdd-index/src/pipeline/
  - .acdd/lint/
  - docs/architecture/
  - docs/adr/
  - docs/reference/
  - AGENTS.md
  - tests/acdd/
  - tests/commitment_integrity/
  - tests/common/
  - tests/core/
  - tests/framework_manifests/
  - tests/languages/html/manifest_relations/configured/syntax_rules.rs
  - tests/languages/html/syntax.rs
  - tests/languages/support.rs
  - tests/linker/
  - tests/mcp/
  - tests/query_context/ast_search.rs
  - tests/query_context/linked_workspaces.rs
invariants:
  - 'INV-NO-DEAD-CODE-SHIMS: `ARCH-ACYCLIC-HOST-MODULES`, `TEST-ISOLATED-EXTRACTION-CACHE`, and `pipeline::cold::build_with_cache_dir` are deleted cleanly.'
  - 'INV-SINGLE-OWNER: `.acdd/lint/` keeps exactly four canonical files (`zones.yaml`, `settings.yaml`, `rules.yaml`, `allow.yaml`) while the filename-agnostic `lint_dirs` loader keeps legacy `hygiene.yaml`/`design_depth.yaml` layouts in other repos loading with zero filename-specific compatibility code.'
acceptance_criteria:
  - 'AC-5: Repository rule count drops from `122` to `~76–79` (`22->1` lang, `8->1` read-surface, `3->1` collections, `4->2` state-context, `2->1` walk/temp/set_current_dir, `5` DAG pairs via `forbid_external_symbols`, `2` doc-pairs, `ARCH-ACYCLIC-HOST-MODULES` removed, `TEST-ISOLATED-EXTRACTION-CACHE` + `build_with_cache_dir` removed, `ARCH-NO-HARDCODED-FRAMEWORK-IN-GENERIC` added); `pre_edit_shield` no longer overflows on `crates/acdd-index/**`; `.acdd/lint/` uses 4 files; and `800` warn / `1000` error file-LOC limits match across `settings.yaml`, `AGENTS.md`, and `docs/architecture/modularity.md`.'
status: planned
subtasks:
  - subtask_ref: consolidate-rules-and-retire-dead-cache-shim
    title: "Add forbid_external_symbols, fold duplicate YAML/doc rule families (122 -> ~77), add ARCH-NO-HARDCODED-FRAMEWORK-IN-GENERIC, and delete ARCH-ACYCLIC-HOST-MODULES, TEST-ISOLATED-EXTRACTION-CACHE, and build_with_cache_dir"
  - subtask_ref: four-file-lint-layout-and-loc-ceiling-parity
    title: "Unify .acdd/lint/ into zones/settings/rules/allow (legacy layouts keep loading through the filename-agnostic loader) and synchronize 800/1000 LOC limits in AGENTS.md and modularity.md"
```
