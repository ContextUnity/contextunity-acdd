---
id: PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db
title: "Scale-safe ingestion, graph budgets, standalone worktree --db bypass, and live-corpus verification"
spec: contract
status: planned
depends_on: []
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/config/
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-core/src/contracts/limits.rs
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd-index/src/scanner/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/docs/
  - crates/acdd-index/src/db/facade/
  - crates/acdd-index/src/db/analyze/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/source.rs
  - crates/acdd-index/src/db/symbols/search/mod.rs
  - crates/acdd-index/src/db/test_scope.rs
  - crates/acdd-index/src/db/traversal/change_impact/snapshot.rs
  - crates/acdd-index/src/db/traversal/duplicates/mod.rs
  - src/cli/ctx.rs
  - src/cli/dispatch_code.rs
  - src/cli/docs_check.rs
  - src/cli/mod.rs
  - src/format/discovery/
  - src/mcp/server/admission.rs
  - src/mcp/server/types.rs
  - src/mcp/tools/code_tools/mod.rs
  - src/mcp/tools/dispatch.rs
  - src/mcp/tools/state_tools.rs
  - src/state_bridge/lint_domain/check.rs
  - src/state_bridge/services.rs
  - src/state_bridge/worktree_db.rs
  - scripts/
  - tests/core/
  - tests/framework_manifests/support/virtual_workspace.rs
  - tests/query_context/
  - tests/acdd/
  - docs/reference/configuration.md
  - docs/reference/cli.md
  - docs/reference/mcp-tools.md
  - docs/runbooks/limits-and-freshness.md
  - ROADMAP.md
  - docs/milestones/PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db.md
invariants:
  - 'INV-ADMISSION-SINGLE-OWNER: One file-admission owner in `crates/acdd-index/src/scanner/` returns `Admit | Skip(AdmissionSkipReason)` (`Oversized`, `Unreadable`, `Binary`) across both cold and delta paths (deleting the three duplicated `max_file_bytes` hard-fail checks), persists a non-indexed `files.status` row surfaced in `code_map_overview`, and keeps `max_total_bytes` as a hard machine-protection stop.'
  - 'INV-RESOLVED-ADAPTER-THREADED: `acdd --config <path> docs check` and `docs/links.rs` consume the already-resolved `Adapter` without reloading the checkout default `acdd.yaml`, and `scanner/traverse.rs` precompiles ignore globs once per walk (`CompiledGlob`) instead of recompiling per entry.'
  - 'INV-BUDGET-DEGRADES-NOT-ABORTS: Large `CONFIG_DATA` files exceeding the per-file data fact budget keep their module node without inflating the graph (`syntax.fact_budget_exceeded`); content-shape heuristics classify minified bundles (`*.min.{js,css}` and extreme line density) as `FileRole::Generated` (overridable via `file_roles:`); PageRank collapses isolated zero-edge nodes into a closed-form scalar and degrades `acdd score` gracefully above the remaining cap; full-workspace lint slices `WorkspaceScan` per rule so any slow rule reports in `partial_rules` while remaining rules complete.'
  - 'INV-STANDALONE-WORKTREE-DB-DIRECT: When `--db <path>` points to a valid standalone worktree `code-map.sqlite` (or the worktree owns a fresh standalone DB matching its `workspace_root`, `adapter.digest`, and `manifest_digest`), read-only query and lint open that DB directly without false `OVERLAY_POLICY_DRIFT`, while `<primary>/.acdd/overlays/*.sqlite` delta overlays remain strictly fail-closed.'
  - 'INV-BUILD-PHASES-SUM: Build telemetry reports `link_wait_ms` alongside extraction, linking, and persistence phases so reported phases reconcile against `elapsed_ms`, and CI leak guards (`scripts/check-full-repo.sh`, `scripts/test-macos-ssh.sh`) monitor both `contextunity-test-*` and `acdd-*` temp prefixes.'
acceptance_criteria:
  - 'AC-1: GIVEN a workspace containing a 6 MiB `translation-manifest.json` (`> max_file_bytes`) and a minified `three.min.js`, WHEN default `acdd build`, `acdd query overview`, and `acdd lint` run without custom `max_file_bytes`, THEN `acdd build` succeeds (recording `translation-manifest.json` as skipped and reporting skipped count/largest files in `overview`), `three.min.js` is classified as `FileRole::Generated` (overridable via `file_roles.production`), and `acdd --config alt.yaml docs check` honors `alt.yaml` `ignore:` patterns identically to `acdd.yaml`. Proof: scanner admission, generated shape, and docs-check tests.'
  - 'AC-2: GIVEN a workspace with 100k+ `CONFIG_DATA` JSON keys (e.g. 50 locale files) and source files, WHEN indexed and evaluated by `acdd score` and `acdd lint --categories all`, THEN over-budget `CONFIG_DATA` files keep module nodes without 100k key bloat, PageRank collapses isolated nodes without aborting `acdd score`, source-reading lint rules (`production_paths` with shared reachability memoization so `test_without_production_path` avoids 37.7 s recomputation and stays out of `partial_rules`, and `cognitive`) iterate one role-filtered file set, and per-rule budgets route any single over-budget rule to `partial_rules` rather than aborting the whole lint run. Proof: data-budget, PageRank, and lint-budget tests.'
  - 'AC-3: GIVEN a linked Git worktree adding a new `.acdd/frameworks/custom.yaml` pack and running `acdd -C <worktree> build`, WHEN `acdd -C <worktree> query overview --db <worktree>/.acdd/code-map.sqlite` and `acdd -C <worktree> lint --db <worktree>/.acdd/code-map.sqlite` run, THEN both succeed directly against the standalone worktree DB with 0 `OVERLAY_POLICY_DRIFT` errors, while delta overlay updates against a drifted primary index remain strictly fail-closed with `OVERLAY_POLICY_DRIFT`. Proof: worktree standalone `--db` integration test.'
  - 'AC-4: GIVEN a cold `acdd build`, WHEN build timings and hotspot profiles are inspected, THEN `link_wait_ms` is reported and phase sums reconcile with `elapsed_ms` within tolerance, docs FTS and slow per-file extraction hotspots are profiled without weakening ADR 0008 sealing, AND `scripts/check-full-repo.sh` / `scripts/test-macos-ssh.sh` enforce `BEFORE == AFTER` on both `contextunity-test-*` and `acdd-*` prefixes inside isolated `TMPDIR`. Proof: telemetry reconciliation test, recorded profiling note, and CI script check.'
  - 'AC-5: GIVEN the new shared live-corpus verification script and pin manifest covering 7 real repositories (`omarchy @ 28a6604f0537141304416775c67f97e2240bd0c8`, `mempalace @ 2b8b2a3199b35f569d161aab4f83e057a9d9c3b5`, `contextunity-erp @ 4a4ebc3c24dbb1c8c2a5741ab083da2f68aef3d1`, `grid-view-spec @ a302d404ef4b2c0ee08f6236e5199f976c831cef`, `contextunity @ 277308f2da6ad52cfc68d4e369b8eacd3cf28015`, `traverse-pim @ 0d8079b4d78211b199ab6d82124027822ab3bf71`, `contextunity-ext-commerce @ 3ac27a195bca5efea1c850930f0b7781506b159b`) plus `contextunity-acdd` self-check, WHEN executed via layout-preserving read-only `git archive` exports with manifest-embedded test configs (including Omarchy clean config) and explicit pass/fail diff, retained-defect, and tolerance rules, THEN Omarchy zero-config `acdd build`, `acdd score`, full-index `acdd lint --categories all`, and `--config docs check` succeed with zero `/tmp` leaks and `contextunity-acdd` stays at 0 findings. Proof: recorded live-corpus verification report and full workspace gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# PF-012: Scale-safe ingestion, graph budgets, standalone worktree `--db` bypass, and live-corpus verification

Real-world indexing of large content-heavy and multi-worktree repositories (`omarchy`, `mempalace`, and local framework-pack testing in Git worktrees) uncovered six operational reliability and scale defects that are completely independent of in-flight language milestones (`LS-018`, `LN-009`):

1. **Single oversized file hard-fails `acdd build` and all MCP tools**: `scanner/mod.rs` (`entry_with_rel` and `stream_for_build_with_manifests`) duplicates three `max_file_bytes` hard-fail errors (`5 MiB`), killing indexing and every MCP tool on a single `5.6 MiB` `translation-manifest.json` despite comments claiming unindexable files are skipped.
2. **Minified bundles and bulk i18n JSON pollute the graph**: Vendored minified assets (`three.min.js`, 4,477 nodes) lack content-shape `FileRole::Generated` detection, and 50 flat i18n JSON files generate 109,664 `CONFIG_DATA` `field` nodes (71.4% of the graph) that crash PageRank's `100k` node cap (`db/analyze/hotspots.rs`) and push `acdd lint` past the 60 s `WorkspaceScan` budget (`test_without_production_path` 37.7 s + `cognitive_complexity_exceeded` 21.2 s).
3. **`acdd --config <file> docs check` ignores `--config` & ignore globs recompile per entry**: `src/cli/docs_check.rs` drops the resolved `Adapter` and `docs/links.rs` reloads the checkout default `acdd.yaml` three times; `scanner/traverse.rs::skips_entry` calls `glob_matches` (recompiling `CompiledGlob` per entry x pattern, adding ~1 s on 55 ignore globs).
4. **Build telemetry hides `link_wait_ms` & leak check misses `acdd-*`**: `db/writer/mod.rs::populate_owned` subtracts `link_wait_ms` from `persist_ms` without reporting `link_wait_ms`, leaving a 1.4–5 s unexplained gap in build summaries; CI leak guards watch only `contextunity-test-*` and miss leaked `acdd-*` temp paths.
5. **Standalone worktree `--db` hits false `OVERLAY_POLICY_DRIFT`** (folding [worktree-standalone-db-overlay-bypass.md](../plans/archive/worktree-standalone-db-overlay-bypass.md)): `db/facade/overlay.rs` and `src/state_bridge/services.rs` force overlay drift checks against `<primary>/.acdd/code-map.sqlite` even when `--db <worktree>/.acdd/code-map.sqlite` points to a fresh standalone cold build inside the worktree, blocking `.acdd/frameworks/*.yaml` iteration in worktrees.
6. **No shared live-repository verification runner**: Every upcoming milestone needs reproducible, read-only before/after graph verification against pinned commits of real production repositories plus `contextunity-acdd` itself without mutating consumer checkouts.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../adr/0001-crate-dag-and-layer-boundaries.md) | Centralized shape/budget limits live in `crates/acdd-core/src/contracts/limits.rs` (`PF-011` SSOT). |
| [ADR 0008](../adr/0008-merkle-commitments-and-compressed-fact-storage.md) | Documentation FTS measurement MUST NOT weaken deterministic Merkle sealing (`INV-PERF-DETERMINISTIC-MERKLE-SEALING`). |
| [PF-007](archive/PF-007-worktree-delta-overlays-build-diet-and-throughput.md) | Delta overlays under `<primary>/.acdd/overlays/*.sqlite` stay strictly fail-closed on policy drift; only explicit standalone `--db` / fresh standalone worktree DBs bypass primary overlay checks. |
| [PF-011](archive/PF-011-centralized-operational-limits-and-query-budgets.md) | All new limits (shape thresholds, data fact budget, per-rule lint budget) register in `contracts/limits.rs`. |

## Design decision

1. **Single scanner admission owner (`scanner/`)**: Unify the three size/read checks into one `AdmissionOutcome::{Admit, Skip(AdmissionSkipReason)}` (`Oversized`, `Unreadable`, `Binary`), persisting skipped `files.status` rows via `db/writer/ingest/mod.rs` and `db/writer/pipeline_session.rs` and summarizing skipped count + top skipped paths + tracked-file indexed share by top-level directory in `db/reader/` and `src/format/discovery/overview.rs`. Keep `max_total_bytes` as a hard stop.
2. **Resolved adapter threading & precompiled ignore globs**: Pass `&Adapter` through `src/cli/docs_check.rs` and `docs/links.rs` so `--config` and `ignore:` behave identically; compile ignore globs once per walk in `scanner/traverse.rs` via `acdd_core::path_policy::CompiledGlob`.
3. **Content-shape `FileRole::Generated` & `CONFIG_DATA` fact budget**: Compute byte-level shape stats (max line length, mean line length, whitespace ratio, `*.min.{js,css}`) during the admission read against named thresholds in `contracts/limits.rs` to classify minified bundles as `FileRole::Generated` (overridable by `file_roles.production`). Cap per-file `CONFIG_DATA` non-module nodes at a centralized budget in `contracts/limits.rs`, keeping the module node and reporting `syntax.fact_budget_exceeded`.
4. **Graceful PageRank, per-rule lint budgets, shared reachability memo, role-filtered lint scans, and honest telemetry**:
   - In `db/analyze/hotspots.rs::pagerank_centrality`, collapse zero-edge isolated nodes into one closed-form scalar class so iteration cost scales only with connected nodes; if connected nodes still exceed budget, `acdd score` degrades centrality to uniform weights with a recorded note instead of aborting.
   - In `db/lint/`, provide one role-filtered source file set on `LintIndexData` (skipping `Generated`, `Documentation`, and over-budget `CONFIG_DATA` files in `production_paths.rs` and `cognitive.rs`), add shared reachability memoization in `production_paths.rs` so `test_without_production_path` drops from 37.7 s well below budget (never falling into `partial_rules` on Omarchy/MemPalace), and enforce per-rule slices of `WorkspaceScan` routing any single over-budget rule to `LintReport.partial_rules`.
   - Expose `link_wait_ms` in `db/writer/mod.rs` and `pipeline/cold.rs` (`elapsed_ms`), and record profiling data for docs FTS and slow per-file extraction hotspots without weakening ADR 0008 sealing. Explicitly deferred/rejected from scope: ad-hoc SQLite cache/WAL mode overrides and splitting `finalize_ms`/`publish_ms` (already governed by `PF-009` dynamic cache sizing and `ADR 0008` `DELETE`-mode sealing). Update `scripts/check-full-repo.sh` and `scripts/test-macos-ssh.sh` to check both `contextunity-test-*` and `acdd-*` temp prefixes.
5. **Standalone worktree `--db` bypass**: In `db/facade/overlay.rs`, `pipeline/delta.rs`, and `src/state_bridge/{services.rs,worktree_db.rs}`, honor explicit `--db <path>` (or a standalone worktree-local `code-map.sqlite` whose persisted `workspace_root`, `adapter.digest`, and `manifest_digest` match the target worktree) directly without primary overlay drift checks, keeping overlay mode strictly fail-closed.
6. **Shared live-corpus verification harness (`scripts/`)**: Add one read-only verification script and pin manifest covering 7 pinned real repositories (`omarchy`, `mempalace`, `contextunity-erp`, `grid-view-spec`, `contextunity`, `traverse-pim`, and `contextunity-ext-commerce` required by `traverse-pim` `linked_workspaces`) plus `contextunity-acdd` self-check. Export pinned commits via `git archive` into a layout-preserving scoped temp tree (preserving relative `linked_workspaces` paths such as `../contextunity` and `../../contextunity`), embed repository test configs (including Omarchy clean config) inside the pin manifest directory so untracked checkout files are never required, enforce explicit pass/fail rules (finding-set diff against pinned milestone baseline, retained-defect assertion list, and numeric metric tolerances), and verify `BEFORE == AFTER` temp cleanup (skipping unavailable external checkouts with explicit `not_run` status so CI never breaks).

## Tasks in this milestone

### task: resolved-adapter-threading-and-compiled-ignores

```yaml
task_ref: resolved-adapter-threading-and-compiled-ignores
target: "Thread the already-resolved Adapter through src/cli/docs_check.rs and crates/acdd-index/src/docs/links.rs so --config and ignore: behave identically, and precompile ignore globs once per walk in scanner/traverse.rs"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd-index/src/scanner/traverse.rs
  - crates/acdd-index/src/scanner/walk.rs
  - crates/acdd-index/src/docs/
  - src/cli/docs_check.rs
  - src/cli/mod.rs
  - tests/acdd/
invariants:
  - 'INV-RESOLVED-ADAPTER-THREADED: `acdd --config <file> docs check` never reloads checkout default `acdd.yaml`; ignore globs compile once per walk.'
acceptance_criteria:
  - 'AC-1: GIVEN `alt.yaml` ignoring `manual/uk/**`, WHEN `acdd --config alt.yaml docs check` runs, THEN ignored directories produce 0 link errors identically to `acdd.yaml`.'
status: planned
subtasks:
  - subtask_ref: thread-adapter-to-docs-check
    title: "Pass resolved Adapter into docs_check and docs/links.rs removing redundant default adapter reloads"
  - subtask_ref: precompile-ignore-globs
    title: "Precompile ignore globs once per walk in scanner/traverse.rs and add --config docs check regression tests"
```

- **Wave**: `0` | **Budget**: `~110` net production LOC. Escalate before `~180`.

### task: standalone-worktree-db-overlay-bypass

```yaml
task_ref: standalone-worktree-db-overlay-bypass
target: "Allow explicit --db and valid fresh standalone worktree code-map.sqlite databases to serve read-only query and lint directly without false OVERLAY_POLICY_DRIFT while keeping delta overlays strictly fail-closed"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/db/facade/
  - crates/acdd-index/src/pipeline/delta.rs
  - src/cli/ctx.rs
  - src/cli/dispatch_code.rs
  - src/cli/mod.rs
  - src/mcp/server/types.rs
  - src/mcp/tools/code_tools/mod.rs
  - src/mcp/tools/dispatch.rs
  - src/mcp/tools/state_tools.rs
  - src/state_bridge/lint_domain/check.rs
  - src/state_bridge/services.rs
  - src/state_bridge/worktree_db.rs
  - tests/query_context/
  - docs/runbooks/limits-and-freshness.md
invariants:
  - 'INV-STANDALONE-WORKTREE-DB-DIRECT: Explicit `--db` or valid worktree-local standalone DB matching worktree root and digests reads directly; `<primary>/.acdd/overlays/*.sqlite` remains strictly fail-closed on drift.'
acceptance_criteria:
  - 'AC-3: GIVEN a linked Git worktree adding `.acdd/frameworks/custom.yaml` and running `acdd -C <worktree> build`, WHEN `query overview --db` and `lint --db` run, THEN both succeed with 0 `OVERLAY_POLICY_DRIFT`, while overlay mode against a drifted primary still returns `OVERLAY_POLICY_DRIFT`.'
status: planned
subtasks:
  - subtask_ref: direct-standalone-db-open
    title: "Honor explicit --db and valid standalone worktree DBs in overlay.rs, delta.rs, services.rs, and worktree_db.rs"
  - subtask_ref: worktree-framework-pack-db-test
    title: "Add Git worktree integration test adding .acdd/frameworks/*.yaml, running build, and querying/linting via --db, and update limits-and-freshness.md"
```

- **Wave**: `0` | **Budget**: `~160` net production LOC. Escalate before `~240`.

### task: admission-outcomes-and-graceful-skip

```yaml
task_ref: admission-outcomes-and-graceful-skip
target: "Replace the three duplicated max_file_bytes hard-fail checks in scanner with one AdmissionOutcome (Admit | Skip(Oversized | Unreadable | Binary)), persist non-indexed status rows via ingest/pipeline writers, and surface skipped files and tracked-file directory coverage in code_map_overview"
contract_revision: 1
depends_on:
  - resolved-adapter-threading-and-compiled-ignores
  - standalone-worktree-db-overlay-bypass
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-index/src/scanner/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/db/facade/codemap.rs
  - crates/acdd-index/src/db/facade/overlay.rs
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/source.rs
  - crates/acdd-index/src/db/symbols/search/mod.rs
  - crates/acdd-index/src/db/test_scope.rs
  - crates/acdd-index/src/db/traversal/change_impact/snapshot.rs
  - crates/acdd-index/src/db/traversal/duplicates/mod.rs
  - crates/acdd-index/src/db/analyze/common.rs
  - crates/acdd-index/src/db/analyze/score/axes.rs
  - crates/acdd-index/src/db/lint/catalog/rules.rs
  - crates/acdd-index/src/db/lint/docs_lint.rs
  - crates/acdd-index/src/db/lint/types/mod.rs
  - crates/acdd-index/src/db/lint/syntax/mod.rs
  - crates/acdd-index/src/db/lint/hygiene/production_paths.rs
  - src/format/discovery/
  - src/mcp/server/admission.rs
  - src/state_bridge/lint_domain/check.rs
  - src/state_bridge/worktree_db.rs
  - tests/core/
  - tests/framework_manifests/support/virtual_workspace.rs
  - tests/query_context/
invariants:
  - 'INV-ADMISSION-SINGLE-OWNER: Both cold and delta paths call one scanner admission function; oversized files skip with recorded status (filtered cleanly from duplicates, score axes, lint/test readers, and freshness/Merkle verification) while `max_total_bytes` stays a hard stop.'
acceptance_criteria:
  - 'AC-1: GIVEN a file exceeding `max_file_bytes`, WHEN default `acdd build` and `acdd query overview` run, THEN build succeeds, the oversized file is recorded as skipped and surfaced in overview, skipped files produce zero false file-duplicates or score distortion, freshness catches skipped-file edits, and `max_total_bytes` still fails closed.'
status: planned
subtasks:
  - subtask_ref: single-admission-owner
    title: "Consolidate cold and delta size/read checks into one AdmissionOutcome function persisting skipped status rows across ingest/pipeline_session/seal/delta and filtering skipped rows in readers/duplicates/score/freshness"
  - subtask_ref: overview-skipped-and-coverage-summary
    title: "Surface skipped files and tracked-file indexed share by top-level directory in db/reader and format/discovery/ with tests"
```

- **Wave**: `1` | **Budget**: `~310` net production LOC. Escalate before `~420`.

### task: content-shape-role-and-data-fact-budget

```yaml
task_ref: content-shape-role-and-data-fact-budget
target: "Classify minified bundles (*.min.{js,css} and extreme line-density content shape) as FileRole::Generated using centralized limits (overridable via file_roles:), and cap per-file CONFIG_DATA non-module fact inflation keeping module nodes and reporting syntax.fact_budget_exceeded"
contract_revision: 1
depends_on:
  - admission-outcomes-and-graceful-skip
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/limits.rs
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-index/src/scanner/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/db/lint/syntax/
  - tests/core/
  - tests/query_context/
invariants:
  - 'INV-BUDGET-DEGRADES-NOT-ABORTS: Minified files classify as `FileRole::Generated` (overridable via `file_roles:`) and bulk `CONFIG_DATA` files above the per-file fact budget keep module nodes without key-node explosion.'
acceptance_criteria:
  - 'AC-1: GIVEN `three.min.js` (or dense single-line JS) and an explicit `file_roles.production` override, THEN default classifies as `Generated` and override restores `Production`.'
  - 'AC-2: GIVEN a 10k-key JSON locale file, THEN extraction caps non-module facts cleanly, keeps the module node, and reports `syntax.fact_budget_exceeded`.'
status: planned
subtasks:
  - subtask_ref: content-shape-generated-role
    title: "Add centralized minified/content-shape thresholds in limits.rs and wire GeneratedEvidence::MinifiedShape into FileRoleClassifier"
  - subtask_ref: config-data-fact-budget
    title: "Enforce per-file CONFIG_DATA fact cap keeping module nodes with unit and integration tests"
```

- **Wave**: `2` | **Budget**: `~210` net production LOC. Escalate before `~300`.

### task: graph-budget-degradation-and-telemetry

```yaml
task_ref: graph-budget-degradation-and-telemetry
target: "Collapse zero-edge isolated nodes in PageRank and degrade acdd score gracefully above cap, add shared reachability memoization for test_without_production_path, per-rule lint budget slices into partial_rules and role-filtered lint source iteration, expose link_wait_ms in build telemetry (including pipeline/cold.rs), profile docs FTS and slow extraction hotspots, and watch both contextunity-test-* and acdd-* temp prefixes in CI scripts"
contract_revision: 1
depends_on:
  - content-shape-role-and-data-fact-budget
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/limits.rs
  - crates/acdd-index/src/pipeline/cold.rs
  - crates/acdd-index/src/db/analyze/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/writer/mod.rs
  - scripts/check-full-repo.sh
  - scripts/test-macos-ssh.sh
  - tests/query_context/
  - tests/acdd/
invariants:
  - 'INV-BUDGET-DEGRADES-NOT-ABORTS: PageRank never aborts `acdd score`, and a single slow lint rule degrades into `partial_rules` without timing out remaining rules.'
  - 'INV-BUILD-PHASES-SUM: Build stats expose `link_wait_ms` and reconcile against `elapsed_ms`; CI leak checks watch both `contextunity-test-*` and `acdd-*`.'
acceptance_criteria:
  - 'AC-2: GIVEN a graph with >100k isolated nodes, THEN PageRank completes via closed-form isolated collapse (and degrades cleanly above connected cap) and lint skips Generated/Documentation/over-budget data files in source-reading rules with shared production_paths memoization and per-rule partial_rules budgets.'
  - 'AC-4: GIVEN a cold build, THEN `link_wait_ms` is emitted and phase sums reconcile with `elapsed_ms`, docs FTS and slow extraction profiles are recorded, and CI scripts verify zero leaks on both `contextunity-test-*` and `acdd-*`.'
status: planned
subtasks:
  - subtask_ref: pagerank-memo-and-lint-budgets
    title: "Implement exact isolated-node collapse in PageRank, score degradation, shared production_paths memoization, per-rule lint budgets into partial_rules, and role-filtered source iteration"
  - subtask_ref: build-telemetry-profiling-and-tmp-leak-guard
    title: "Expose link_wait_ms in writer/cold.rs build stats, profile docs FTS and slow extraction, expand CI temp-leak checks to acdd-* alongside contextunity-test-*, and add tests"
```

- **Wave**: `3` | **Budget**: `~280` net production LOC. Escalate before `~380`.

### task: live-corpus-gate-and-docs

```yaml
task_ref: live-corpus-gate-and-docs
target: "Create the shared read-only layout-preserving live-repository verification script, pin manifest (7 real repos including contextunity-ext-commerce plus contextunity-acdd), manifest-embedded repo configs, and explicit pass/fail diff/tolerance rules, update CLI/config docs, and record the PF-012 baseline verification report"
contract_revision: 1
depends_on:
  - graph-budget-degradation-and-telemetry
tags:
  - default
scope:
  - scripts/
  - docs/reference/configuration.md
  - docs/reference/cli.md
  - docs/reference/mcp-tools.md
  - ROADMAP.md
invariants:
  - 'INV-ADMISSION-SINGLE-OWNER: Live-corpus verification exports pinned commits read-only via layout-preserving `git archive` into scoped temp directories with manifest-embedded configs, explicit pass/fail diff/tolerance rules, and `BEFORE == AFTER` cleanup.'
acceptance_criteria:
  - 'AC-5: GIVEN the live-corpus verification script and pin manifest, WHEN run across available pinned checkouts plus `contextunity-acdd`, THEN Omarchy zero-config build, score, full lint, and `--config docs check` succeed with zero temp leaks, explicit pass/fail baseline rules pass, and `contextunity-acdd` remains at 0 findings.'
status: planned
subtasks:
  - subtask_ref: live-corpus-script-and-pins
    title: "Add scripts/verify-live-corpus.sh, 7-repo pin manifest with embedded clean configs, layout-preserving linked_workspaces export, and pass/fail diff/tolerance rules"
  - subtask_ref: docs-and-pf012-corpus-baseline
    title: "Update docs/reference/{configuration,cli}.md and capture verified PF-012 live-corpus baseline across all 7 real repos + contextunity-acdd"
```

- **Wave**: `4` | **Budget**: `~110` net production LOC (script + docs). Escalate before `~180`.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, `cargo test --workspace --all-targets`, plus `./scripts/verify-live-corpus.sh --milestone PF-012` (7 pinned real repos + `contextunity-acdd` self-check).

## Risks

| Risk | Control |
|---|---|
| Content-shape `FileRole::Generated` misclassifies compact hand-written data files. | Centralize thresholds in `contracts/limits.rs`, record explicit reason, and preserve `file_roles.production` override precedence. |
| Standalone worktree `--db` bypass weakens `OVERLAY_POLICY_DRIFT` for real delta overlays. | Gate bypass strictly on explicit standalone DB matching the worktree's own `workspace_root`, `adapter.digest`, and `manifest_digest`; retain negative test asserting drifted overlay mode still fails closed. |
| Changing documentation FTS sealing violates ADR 0008. | Measure and profile docs FTS only; make zero weakening changes to deterministic Merkle sealing. |
