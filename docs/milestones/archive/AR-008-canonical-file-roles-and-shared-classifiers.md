---
id: AR-008-canonical-file-roles-and-shared-classifiers
title: Canonical file roles, symbol identity, and shared classifiers
doc_type: contract
status: completed
depends_on:
- LS-005-field-leak-fidelity-and-design-depth-remediation
- LN-005-rule-engine-and-heuristic-detection-rules
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- crates/acdd-state/tests/
- src/
- .acdd/lint/
- tests/
- docs/architecture/
- docs/reference/
- docs/adr/
- crates/acdd-core/AGENTS.md
- crates/acdd-index/AGENTS.md
- crates/acdd-spec/AGENTS.md
- crates/acdd-state/AGENTS.md
- src/AGENTS.md
- docs/milestones/AR-008-canonical-file-roles-and-shared-classifiers.md
- ROADMAP.md
- CHANGELOG.md
invariants:
- 'INV-FILE-ROLE-SINGLE-OWNER: One classifier in `acdd-core` decides whether a workspace path is test, bench, archive, generated, or documentation, using configured inputs (framework `test_context_paths`, `ignore`, documentation roots, generated-file patterns). The index persists the role at ingest, and every lint, analysis, reader, state, and host consumer reads the persisted role or calls that classifier; no other module matches path substrings to decide a role.'
- 'INV-SINGLE-WALK-POLICY: Every filesystem walk in the workspace applies one skip policy that honours the configured `ignore` set and `.gitignore`; `ARCH`-level lint rules forbid `walkdir`, `ignore`, and recursive `read_dir` walkers outside the canonical walk owners.'
- 'INV-SYMBOL-IDENTITY-SINGLE-OWNER: Node ids are built and parsed by one type, user-supplied symbol selectors are matched by one matcher with escaped, segment-bounded semantics on every surface (CLI, MCP, host bridges), and every extracted symbol carries an explicit visibility read through one accessor, so no consumer assigns a meaning to a missing flag.'
- 'INV-TYPED-SIGNALS: Control flow never branches on rendered error messages, free-text evidence, or command text; it branches on `ErrorCode`, typed error variants, structured evidence fields, or declared capabilities.'
acceptance_criteria:
- 'AC-01: GIVEN fixture paths that the current classifiers disagree on (`src/foo_test.rs`, `__tests__/a.ts`, `web/test/x.ts`, `a_test.go`, `benches/x.rs`, `src/protocol/test/encoder.rs` declared production, a framework `test_context_paths` entry, a real `src/archive/` module, `requirements.txt`, a hand-written `config.gen.ts`), WHEN the index is built and `acdd lint --categories all`, `acdd query analyze`, the submit net-LOC budget, and host review signals run, THEN every surface reports the same role for each path, configured inputs override built-in conventions, and the test-line spans used by lints come from one provider.'
- 'AC-02: GIVEN a workspace with `build/`, `dist/`, `.venv/`, `.worktrees/` trees and a configured `ignore` entry, WHEN the scanner, docs walk, workflow reference validation, spec discovery, and host walkers run, THEN all of them skip the same paths, and the lint rules reject a new `walkdir`/`ignore`/recursive `read_dir` walker outside the canonical owners.'
- 'AC-03: GIVEN node ids with column collision suffixes and anonymous names, symbol selectors containing `_`, `%`, and a shared tail (`foo.bar` vs `xfoo.bar`), and Go/Java symbols without an explicit visibility flag, WHEN tests-for-symbol, seam resolution, diff-symbol matching, `dead_tails`, boundary/entrypoint analysis, `edit_pulse`, and diagnostics run, THEN ids round-trip through one parser, selectors never match across a segment boundary or treat `_`/`%` as wildcards, and every surface agrees on which symbols are public.'
- 'AC-04: GIVEN the error paths and evidence producers that consumers currently classify by text (plugin disabled vs not registered, spec discovery confinement, SQLite unique-constraint violations, graph/row budget overruns, long-line reads, lock timeouts, linker provenance evidence), WHEN their producer text is reworded in a test, THEN every consumer still classifies them correctly because it reads codes, typed variants, or structured fields, and the dead `not implemented yet` branch is removed.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
closure:
  status: completed
  closed_at: 2026-12-14T13:59:03.898Z
  target_base: dev
  target_base_commit: 883f7db2d5409cabc43bf51f74a34f8b71435c5f
  task_receipts:
    cross-module-rust-macro-projection:
      run_id: AR-008-canonical-fil-20261213212925-2027813-1
      node_cursor: root:cross-module-rust-macro-projection.deliver
      gate_id: deliver
      worker_id: grok-deliver-ar008-macros
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 6ece44d9ab3270a2e3bee23a4d6bf9ae2116e140
      committed_oid: 91520cd4e768416cd0685e54148a5a1d8f0f08ec
      accepted_at: 2026-12-14T07:17:11.745Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    file-roles-and-test-spans:
      run_id: AR-008-canonical-fil-20261213212925-2027813-1
      node_cursor: root:file-roles-and-test-spans.deliver
      gate_id: deliver
      worker_id: codex-deliver-ar008-w0
      claim_revision: 1
      contract_revision: 1
      candidate_tree: e7f3096b786a23787c37095edf479c80cb6684ce
      committed_oid: ca9050ce04b12b77d3bb3b1d03889ed3455ba1f7
      accepted_at: 2026-12-14T00:52:38.004Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    host-live-overlay-and-seam-reachability:
      run_id: AR-008-canonical-fil-20261213212925-2027813-1
      node_cursor: root:host-live-overlay-and-seam-reachability.deliver
      gate_id: deliver
      worker_id: grok-deliver-ar008-overlay
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 8a356aed2d45899fb3e6b153f3c9d6f9641baaf8
      committed_oid: aa2b7fd14cf122821299341ae6c8eb8a01ba99d8
      accepted_at: 2026-12-14T06:57:12.112Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    symbol-identity-visibility-and-selectors:
      run_id: AR-008-canonical-fil-20261213212925-2027813-1
      node_cursor: root:symbol-identity-visibility-and-selectors.deliver
      gate_id: deliver
      worker_id: codex-deliver-ar008-w2
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 29f31ae73d91edb83b40ec1a3fce129b526f721d
      committed_oid: 427ea4011ed20454e4b1c77e8e987b43cd8df3dd
      accepted_at: 2026-12-14T05:31:29.591Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    typed-signals-and-structured-evidence:
      run_id: AR-008-canonical-fil-20261213212925-2027813-1
      node_cursor: root:typed-signals-and-structured-evidence.deliver
      gate_id: deliver
      worker_id: grok-deliver-ar008-w3
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 2242c2279448c5e9a41fca3c9efcb55d8d78edc3
      committed_oid: dcb4ad551e52da74d24d1843f285f81ad77ce8a9
      accepted_at: 2026-12-14T12:30:00.148Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    walk-policy-and-registries:
      run_id: AR-008-canonical-fil-20261213212925-2027813-1
      node_cursor: root:walk-policy-and-registries.deliver
      gate_id: deliver
      worker_id: codex-deliver-ar008-w1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: f0408c1e2477e3279f9086039569a26ffb44a47d
      committed_oid: 623526eff46ce7594054e83aee8cdff776a9a999
      accepted_at: 2026-12-14T03:00:04.875Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - |-
      AR-008 Architectural Blueprint Decision: Consolidate all 11 divergence-table concepts and all 4 task items onto single canonical owners with zero new CLI/MCP tools, zero new crate dependencies, and zero protected-path edits (Cargo.toml, crates/*/Cargo.toml, .acdd/workflows/**). Out-of-scope boundaries preserved per spec: tool/rule-id lists -> AR-010; language-specific facts -> LS-006.

      1. file-roles-and-test-spans (Wave 0, max_net_loc: 420): Canonical FileRole/FileRoleClassifier in crates/acdd-core/src/file_roles.rs (rejected extending path_policy.rs inline because path_policy.rs is already 1109 LOC including tests and mixes glob/scope policy with role classification). Persists file_role at ingest (bumping INDEX_SEMANTICS_VERSION 18->19, no SQLite migration). Routes all 4 test classifiers, is_archived_path + 5 inline /archive/ checks, is_generated_path, is_doc_path, review_signals, and context.rs (typed TestRole::TestCase) to the canonical classifier/persisted role, deleting replaced copies and interim ARCH-NO-PROD-SUFFIX-TESTS-RS. Consolidates 3 test-line span computations into one acdd-index TestLineSpans provider, bridged to acdd-state submit/budget.rs via a narrow DomainProvider method in acdd-core::ports (preserving INV-STATE-NO-INDEX).

      2. walk-policy-and-registries (Wave 1, max_net_loc: 380): Single walk skip policy (configured ignore + .gitignore + canonical DEFAULT_IGNORED_NAMES) owned by acdd-core::path_policy + acdd-index::scanner::traverse; routes docs_check, docs_domain/walk, acdd-spec discovery, and acdd-state walkers to canonical owners; extends ARCH-WALK-SINGLE-OWNER/ARCH-WALKDIR-SINGLE-OWNER + adds recursive read_dir guard in .acdd/lint/rules.yaml. Replaces scattered manifest lists (MANIFEST_PARSERS), source extensions (LanguageProfile::extensions()), and acdd.yaml literals (ACDD_CONFIG_FILE). Routes src/mcp/tools/code_tools.rs and src/engine/guide.rs through WorkspaceServices (removing modularity.md exclusions), unifies open_or_rebuild_codemap/open_locked_codemap resolution policy, adds nested-worktree regression in worktree_code_db_candidate, and collects DependencyRegistry once per lint run across syntax and arch families.

      3. symbol-identity-visibility-and-selectors (Wave 2, max_net_loc: 480): Canonical NodeId build/parse type in crates/acdd-index/src/models/node_id.rs (rejected keeping free functions in 955+ LOC models/types.rs) eliminating 5 ad-hoc builders and formatter rsplit parsing. Canonical escaped, segment-bounded SymbolSelector matcher in crates/acdd-index/src/db/reader/selector_matcher.rs (rejected duplicating SQL ESCAPE logic in query.rs/codemap.rs and host matchers) emitting both SQL and in-memory predicates. Every language extractor writes explicit visibility read through one accessor (folding exports-set logic and deleting is_public_by_language_default). Single public-signature diff owner in acdd-index exposed to src/state_bridge/code_domain/signature_scope.rs. Host live parsing and seam reachability in seam.rs routed through acdd-index verified-source overlay and traversal owners. Cross-module Rust macro_rules! template resolution in languages/rust/macros.rs (#[macro_use] / pub(crate) use re-exports).

      4. typed-signals-and-structured-evidence (Wave 3, max_net_loc: 440): Replace all ~10 rendered-text error branches with ErrorCode/typed variants (plugin disabled vs not registered, spec discovery confinement, SQLite extended constraint codes, graph/row budget overruns, ReaderError::LineTooLong, LockError::Timeout) and delete dead "not implemented yet" branch. Structured RuleProvenance fields for linker evidence instead of re-parsed prose. Explicit QueryMode enum for CLI and MCP instead of SQL sniffing. Declared workflow capability instead of spec_planning filename check. Pure zero-dep Markdown fence/heading structure owner in crates/acdd-core/src/markdown.rs (rejected adding pulldown-cmark to protected Cargo.toml files or keeping divergent fence scanners in acdd-spec and acdd-state). Ambiguity fails closed instead of find_swarm_path_fallback first-match. Named single-owner duplicate min_lines and similarity thresholds configurable in .acdd/lint/zones.yaml.
    - |-
      AR-008 Architectural Blueprint Decision (Round 2, supersedes #1562; addresses all 5 findings in #1563): Consolidate all 11 divergence-table concepts and all 4 task items onto single canonical owners with zero new CLI/MCP tools, zero new crate dependencies, and zero protected-path edits (Cargo.toml, crates/*/Cargo.toml, .acdd/workflows/**). Out-of-scope boundaries preserved per spec: tool/rule-id lists -> AR-010; language-specific facts -> LS-006.

      Simpler-design simplifications (Finding 2):
      - Drop DomainProvider::test_line_spans SPI method (keeps 13-impl plugin SPI untouched); pass optional precomputed per-file test-line spans via SubmitReq/ValidatedObservations populated by host state_bridge into enforce_blueprint_max_net_loc.
      - Drop new test_spans.rs/TestLineSpans wrapper; promote existing load_test_line_spans in crates/acdd-index/src/db/lint/types.rs + small is_test_line helper and delete the 2 copies (edit_pulse/types.rs, dead_tails).
      - Drop WalkSkipPolicy struct; extend existing should_skip_walk_dir in crates/acdd-core/src/path_policy.rs to accept configured ignore entries alongside DEFAULT_IGNORED_NAMES.
      - Drop new selector_matcher.rs; put canonical escaped, segment-bounded SymbolSelector directly in existing crates/acdd-index/src/db/reader/selectors.rs.
      - Retained new modules (each with one-line rationale): crates/acdd-core/src/file_roles.rs (path_policy.rs is already 1109 LOC over the 1000-LOC ceiling and owns glob/scope confinement, distinct from file-role classification); crates/acdd-index/src/models/node_id.rs (models/types.rs is already 1023 LOC over ceiling and owns general schema/row types, distinct from NodeId identity round-trip); crates/acdd-core/src/markdown.rs (acdd-core has no Markdown module and both acdd-spec and acdd-state need a zero-dep fence/heading scanner without touching protected Cargo.toml).

      Wave-by-wave plan, domain-seam splits (Finding 3), full consumer census (Findings 1 & 4), and honest tightened budgets (Finding 5):
      1. file-roles-and-test-spans (Wave 0, max_net_loc: 300; honest ~220 = +180 file_roles +40 inline tests +55 ingest/schema +20 types.rs spans +65 observations/budget +20 dead_tails split +30 consumer wiring -190 deleted copies): Includes all 9 previously missed archive/doc-role sites (6 SQL filters reading persisted file_role in catalog/rules.rs, docs_lint.rs, edit_pulse/docs.rs, reader/search.rs, traversal/change_impact.rs, traversal/impact.rs; host ranking.rs is_archived_doc_rel; core config/refs.rs & config/schema.rs). Splits dead_tails.rs (1181 LOC) into dead_tails/{mod.rs,graph.rs,reachability.rs}.
      2. walk-policy-and-registries (Wave 1, max_net_loc: 220; honest ~110 = +35 path_policy +20 core manifest markers +75 walker wiring +55 WorkspaceServices/common +30 shared DependencyRegistry +30 lint rules -135 deleted walkers/lists/openers): Extends should_skip_walk_dir, unifies walkers + ARCH rules, canonicalizes manifests/extensions/ACDD_CONFIG_FILE, routes code_tools/guide through WorkspaceServices, shares DependencyRegistry per lint run.
      3. symbol-identity-visibility-and-selectors (Wave 2, max_net_loc: 260; honest ~90-150 = +95 node_id +85 selectors.rs +110 explicit visibility +130 macros split & cross-module linker projection +70 signatures/seam exposure -400 deleted builders/matchers/fallbacks/dup diff/local BFS): Splits languages/rust/macros.rs (1237 LOC) into macros/{mod.rs,derives.rs,templates.rs}; cross-module macro_rules! seam persists MacroTemplate metadata on NodeKind::Macro details + unresolved invocation payloads during per-file extraction (preserving ARCH-L2-EXTRACTOR-NO-LINKER-RESOLUTION), collected crate-wide and projected in crates/acdd-index/src/linker/rust/ (profile_linker.rs/macro_lookup.rs) using existing resolve_visible_macro/crate_exported_macros visibility rules.
      4. typed-signals-and-structured-evidence (Wave 3, max_net_loc: 280; honest ~165 = +95 typed error codes/downcasts +55 structured RuleProvenance +45 QueryMode +25 workflow capability +115 markdown.rs +25 spec.rs split +20 swarm ambiguity +50 zones.yaml duplicate thresholds -265 deleted text branches/fence loops/fallback/sniffers): Names exact consumer sites for every AC-04 path (dispatch.rs:892 plugin disabled; roadmap/discovery.rs:599 & scanner/mod.rs:224 confinement/symlink; tx_ops.rs:23-26 SQLite unique; codemap_handle.rs:36-41 graph/row budget; reader/mod.rs:392 LINE_TOO_LONG; cache.rs:152 lock timeout from platform/lock.rs:82; queries.rs:497 dead 'not implemented yet' removal; 7 linker provenance producers -> structured RuleProvenance). Splits spec.rs (1572 LOC) into spec/{mod.rs,parse.rs,render.rs}, and splits git_ops/commit.rs (984 LOC) into commit/{mod.rs,archive.rs} if it grows past 1000 LOC.
    - '{"approved_max_net_loc":450,"reason":"Honest re-estimate for full file-roles-and-test-spans slice (~330-380 net LOC: +125 FileRole/file_roles.rs, +60 ingest/schema/pipeline stamping net of deletions, +10 across 20+ consumer rewires net of deleted classifiers/checks, -30 test-span consolidation, +110 SubmitReq/ValidatedObservations test-span carrier + budget filtering, +55 dead_tails.rs split headers, +50 buffer) fits the spec 450 cap without splitting once production_paths is dropped, scanner signatures stay untouched, and new matrix tests live in tests/core/.","decision":"Resolving blueprint_gap #1566 for task:file-roles-and-test-spans (no new acdd.yaml keys, no task split):\n1. Config inputs: framework test_context_paths from existing FrameworkManifest.test_context_paths via DependencyRegistry (expose test_context_paths(&self, workspace) alongside dead_tails_manifest_rules in crates/acdd-index/src/languages/dependency_registry/framework_packs.rs); ignore stays in Adapter.ignored_names + acdd-core::path_policy (applied before classification, not duplicated in FileRoleConfig); documentation_roots from existing Adapter.docs (default [\"docs\"] when no Adapter); generated-file patterns from built-in constants in crates/acdd-core/src/file_roles.rs (moved to profiles in LS-006) plus optional in-memory FileRoleConfig.generated_paths (default empty). Drop production_paths — not in spec, and built-in rules already classify src/foo_tests.rs and src/archive/mod.rs as Production.\n2. Framework test_context_paths at ingest: keep all 7 scanner entrypoints untouched (entry_with_rel and BuildCandidate::into_entry set default path-convention FileEntry.role with #[serde(default)]). Add one helper in crates/acdd-index/src/pipeline/shared.rs building FileRoleClassifier from Adapter.docs + DependencyRegistry::test_context_paths and stamp FileEntry.role at the two existing post-manifest pipeline boundaries where DependencyRegistry already exists: (a) cold build in crates/acdd-index/src/pipeline/cold_extraction.rs::extract_candidate (called from pipeline/cold.rs::atomic_build after build_inner_with_cache collects DependencyRegistry), right after BuildCandidate::into_entry; (b) delta build in crates/acdd-index/src/pipeline/delta.rs::admit_delta_generation immediately after DependencyRegistry::try_collect_with_paths, stamping inventory_owned (manifest changes already force RebuildCold). Delete DependencyRegistry::matches_test_context_path.\n3. Persistence: add #[serde(default)] pub role: FileRole to FileEntry (models/types.rs) and file_role TEXT NOT NULL DEFAULT ''production'' to files (db/schema.rs); bump INDEX_SEMANTICS_VERSION (18->19) in models/types.rs (and ENGINE_SCHEMA_VERSION if probe_schema_and_adapter gates cold rebuild before semantics version). Replace all writer is_test(&file.path) calls (db/writer/ingest.rs::persist_file_record, db/writer/mod.rs::local_facts_leaf, db/writer/seal.rs::project_file_domains) with file.role / file.role.is_test(), deriving files.is_test, local_facts.is_test, and file-level nodes.is_test from file.role.is_test(), and delete models::is_test.\n4. Budget/split: keep as one task with approved_max_net_loc=450 (matching spec budget). Move new contract matrix tests (including file_roles matrix) from inline #[cfg(test)] into tests/core/ per tests/AGENTS.md."}'
    - '{"approved_max_net_loc":620,"reason":"Honest Round-2 re-estimate for task:file-roles-and-test-spans (~545-582 net prod LOC = ~310-347 current + 75 persisted file_role/nodes.is_test across all DB consumers + 95 content-bound baseline/candidate budget spans outside repo.lock + 40 acdd.yaml file_roles overrides + 25 archive/doc/.txt parity; +40-75 buffer). New tests live in tests/ and crates/acdd-state/tests/.","decision":"Binding Round-2 Remediation Decision for task:file-roles-and-test-spans (supersedes #1567 on config overrides and budget; resolves arch #1568 and impl #1570 with zero deferred spec items):\n\n1. Single source for test role & persisted file_role: Stamp file.role with the configured FileRoleClassifier (Adapter + DependencyRegistry test_context_paths across all discovered workspaces, not only empty workspace) right after BuildCandidate::into_entry in pipeline/cold_extraction.rs and right after DependencyRegistry::try_collect_with_paths in pipeline/delta.rs. Remove path-only classify_path(path).is_test() from ast/mod.rs, ast/visitor.rs, and languages/{html/common,vue/mod,vue/template,sql}.rs so extraction records only syntax-intrinsic test evidence on node.is_test. Persist nodes.is_test = n.is_test || file.role.is_test() in both db/writer/ingest.rs and db/writer/seal.rs (keeping SQLite and commitment hashes identical). Route every indexed DB consumer to persisted files.file_role (and nodes.is_test): db/traversal/cycles.rs, db/analyze/common.rs, db/lint/duplicates/{mod.rs,similarity.rs}, db/lint/hygiene/unused_public_api/{mod.rs,facts.rs} (including unresolved-dependency caller paths), db/lint/types.rs (LintIndexData::load_base loads files.file_role and exposes file_role(path) used by arch.rs, ast_pattern.rs, syntax.rs, heuristics/language_hardcode.rs, design_depth/mod.rs, weakened_assertions.rs), db/reader/search.rs (workspace_coverage_totals via LEFT JOIN files), db/lint/edit_pulse/mod.rs, and src/state_bridge/code_domain/review_signals.rs. Fall back to FileRoleClassifier/classify_path only for live/unindexed paths without a files row. Document this rule in INV-FILE-ROLE-SINGLE-OWNER in docs/architecture/modularity.md, crates/acdd-index/AGENTS.md, and crates/acdd-core/src/file_roles.rs.\n\n2. Content-bound submit budget spans outside repo.lock: Define a narrow BudgetTestFacts carrier (candidate_tree, baseline_spans, candidate_spans, test_files) and a 1-method BudgetSpansProvider trait in crates/acdd-core/src/ports.rs, registered once on CompositeDomainProvider by src/state_bridge/mod.rs (leaving the 13 DomainProvider impls untouched, removing hardcoded code.test_spans from acdd-state, and deleting the code.test_spans lens). Compute BudgetTestFacts in Phase 2 of handle_submit_dyn (outside repo.lock) from (target_worktree, baseline_commit, pf.current_tree, admitted_scope, policy) and carry pub budget_test_facts: Option<BudgetTestFacts> on ValidatedObservations, verifying facts.candidate_tree == *current_tree in Phase 3 enforce_blueprint_max_net_loc (explicit empty-span + classify_path fallback when absent or mismatched). In src/state_bridge/code_domain/, compute baseline_spans, candidate_spans, and configured test_files directly from the exact Git blob bytes of each changed scoped file at baseline and candidate_tree (honoring alt_object_dir) via one canonical acdd-index source-span helper (sharing the test-node rule with load_test_line_spans) and the workspace FileRoleClassifier; route review_signals.rs through this same helper so acdd context and acdd submit never drift on stale SQLite. In crates/acdd-state/src/usecases/submit/budget.rs::inline_test_net, apply baseline_spans to old-side deleted line ranges and candidate_spans to new-side added line ranges so whole-module test deletion is never credited to production. Scope addition needed: crates/acdd-state/tests/ (to update ValidatedObservations literal in crates/acdd-state/tests/state_integration/machine/helpers.rs).\n\n3. Configured file-role overrides (resolves impl #3 vs #1567): Supersede #1567 by adding one optional file_roles section to acdd.yaml (AdapterFile/Adapter in crates/acdd-core/src/config/{schema.rs,loader.rs} with production, test, generated pattern lists, serde(default), serde(deny_unknown_fields), included in policy() digest so config edits trigger cold rebuild). Precedence in FileRoleClassifier::classify: explicit file_roles.production overrides win over built-in test/generated/bench conventions (resolving AC-01 src/protocol/test/encoder.rs declared production and hand-written config.gen.ts while preserving web/test/x.ts as Test and un-overridden *.gen.* as Generated); file_roles.generated and file_roles.test + framework test_context_paths layer over built-in conventions. Document file_roles in docs/reference/.\n\n4. Archive/doc parity (impl #4) and arch #2 leftovers: (a) Restrict FileRole::Archive in file_roles.rs to paths under configured documentation_roots (adapter.docs + configured spec roots, default [\"docs\"]) that contain an ARCHIVE_DIR directory segment; doc-extension files outside documentation_roots (e.g. src/archive/user-guide.md) classify as FileRole::Documentation so docs search does not hide them. (b) Add ASCII case-insensitive has_archive_segment(rel) in crates/acdd-core/src/file_roles.rs and route db/reader/docs.rs (replacing the inline archive check so mixed-case docs/milestones/ARCHIVE lookup works), config/{refs.rs,schema.rs}, and docs_check.rs through it. (c) Admit plain-text doc files (.txt/.rst/.adoc/.markdown) in scanner when under configured documentation_roots (leaving root requirements.txt unadmitted), persisting a files row with is_doc=1, file_role=documentation/archive, language=text (skipping Markdown parsing for non-Markdown text docs), and select stored doc errors in db/lint/docs_lint.rs by f.file_role alone without requiring f.language=markdown. (d) Keep languages/dependency_registry/registry.rs::is_rust_sibling_target_path as Cargo-specific target layout (src/main.rs, src/bin/, tests/, examples/, benches/ — do not route through classify_path, which would misclassify src/tests.rs as a sibling Cargo target crate) with a brief doc comment.\n\n5. CHANGELOG.md: Add CHANGELOG.md to task:file-roles-and-test-spans scope now and record Wave 0 observable file-role classification changes under [Unreleased].\n\n6. Budget: Raised from 450 to approved_max_net_loc=620 in this decision."}'
    - 'Coordinator amendment to #1572: (a) scope extended — crates/acdd-state/tests/ and CHANGELOG.md added to task file-roles-and-test-spans (spec synced). (b) #1572 item 4 sub-point ''admit plain-text doc files (.txt/.rst/.adoc/.markdown) in scanner'' is STRUCK: AC-01 only requires that requirements.txt is not documentation; adding new indexed file types is not in the spec. is_doc classification for such paths stays in the classifier, no scanner admission change. All other #1572 items stand; budget 620 per #1572.'
    - |-
      Supervisor Round-2 Triage — CLOSED Remediation List for Final Build Round (task:file-roles-and-test-spans; triaging arch #1574/#1575 and impl #1576/#1577):

      KEPT (A) — Real defects / AC-01 contract violations (MUST FIX):
      A1. Production-override files zeroed in submit budget & review signals (#1574 #1, #1577 #1):
        - Fix direction: In crates/acdd-index/src/db/lint/types.rs::source_test_spans, stop calling ast::extract_typed (which re-applies default classify_path(path).is_test() to the whole-file Module node). Extract syntax-intrinsic test spans via extract_typed_with_registry using effective FileRole::Production (callers already classified the file with the workspace FileRoleClassifier).
        - Regression seam: Extend the content-bound budget matrix in tests/acdd/verification_and_git.rs with an AC-01 file_roles.production override on src/protocol/test/encoder.rs containing both production lines and an inline #[cfg(test)] block; assert production lines count toward net_loc while inline test lines are excluded.

      A2. Production-overridden TypeScript/Python files still persisted with nodes.is_test=1 and test_role=test_helper (#1577 #4; decided (A), NOT LS-006):
        - Rationale: AC-01 requires configured inputs to override built-in path conventions on persisted file and symbol facts. LS-006 owns runner-specific syntax recognition, not path-based role gating.
        - Fix direction: Carry the effective FileRole on FileContext (populated from the workspace FileRoleClassifier during cold/delta extraction, defaulting to classify_path only for live unindexed extraction and FileRole::Production in source_test_spans) and gate LanguageProfile::test_role in crates/acdd-index/src/languages/typescript/mod.rs and python/mod.rs on file.file_role.is_test() instead of classify_path(path).is_test(). Keep runner-specific syntax detection unchanged.
        - Regression seam: Extend tests/core/file_roles.rs with TypeScript and Python files under a test-named directory overridden in acdd.yaml file_roles.production (asserting files.file_role=production, nodes.is_test=0, no test_role) plus a framework test_context_paths TS/Python file (asserting nodes.is_test=1).

      A3. Scoped file-duplicate & symbol-similarity queries hide framework-declared test pairs (#1577 #5):
        - Fix direction: In crates/acdd-index/src/db/lint/duplicates/mod.rs::collect_file_duplicates and similarity.rs::collect_symbol_duplicates_with_live, derive include_tests for a non-empty scope from persisted files rows under that scope (true when indexed files matching the scope are all persisted test files, falling back to classify_path(scope).is_test() only when no indexed files match). Preserve unscoped workspace-wide test exclusion.
        - Regression seam: Extend tests/core/file_roles.rs with identical file pairs under a framework-declared fixtures/helpers directory and assert --path fixtures/helpers matches --path tests/helpers while unscoped search excludes both.

      A4. Archived files/docs under custom docs: roots still emit linker edges, trigger live edit pulse, and appear in Analyze/cycles (#1577 #3):
        - Fix direction: (a) Linker (crates/acdd-index/src/linker/resolution/documentation.rs): skip archived docs using the already-classified FileRole (expose file_role on FactsLookup / ResolutionInput from stamped FileEntry roles) instead of default classify_path(path).is_archive(); (b) Live edit pulse (crates/acdd-index/src/db/lint/edit_pulse/mod.rs): classify with FileRoleClassifier::from_adapter(request.adapter) instead of default classify_path; (c) Analyze & cycles (crates/acdd-index/src/db/traversal/cycles.rs, crates/acdd-index/src/db/analyze/common.rs): exclude persisted files.file_role=archive alongside is_test.
        - Regression seam: Extend tests/core/file_roles.rs with docs: [docs, handbook] containing handbook/archive/archived.md (symbol/invariant claims) and handbook/archive/archived.rs; assert zero Documents/Governs edges, skipped in live edit pulse, excluded from cycles/Analyze, while src/archive/mod.rs remains production and visible.

      KEPT (B) — Proportional hardening (cheap, bounded):
      B1. Git diff.noprefix=true breaks inline_test_net header parsing (#1577 #2 second half):
        - Fix direction: Pass -c diff.noprefix=false in git_stdout (or explicit --src-prefix=a/ --dst-prefix=b/ in git_diff_z) in crates/acdd-state/src/usecases/submit/budget.rs.
        - Regression seam: Add a diff.noprefix=true fixture case to the budget seam test in tests/acdd/verification_and_git.rs verifying inline #[cfg(test)] lines remain excluded.

      B2. N+1 per-file git cat-file blob subprocesses in budget_facts.rs (#1577 #6):
        - Fix direction: Add optional alt_object_dir support to canonical acdd_core::git::read_git_blobs_at_paths_batch (e.g., a thin _with_alt helper sharing read_git_blob_specs_batch), replace the per-file git_blob_utf8 loop in src/state_bridge/code_domain/budget_facts.rs with one batched read for baseline and candidate_tree blobs, and delete unused git_blob_utf8 in crates/acdd-state/src/usecases/submit/budget.rs. Keep reads outside repo.lock.
        - Regression seam: Existing content-bound budget seam in tests/acdd/verification_and_git.rs (baseline/candidate spans, whole-module deletion, alt_object_dir) plus unit coverage on the batch alt-object-dir helper.

      STRUCK (C) — Deferred (do NOT implement in this round; recorded on topic deferred):
      - C1: Proof-less (proof: none) gate fallback skipping BudgetTestFacts (#1577 #2 first half, #1575).
      - C2: guide/inputs sql_schema display string omitting files.file_role (#1571, #1576).
      - C3: Cargo is_rust_sibling_target_path (closed under #1572 4d) and Go extractor unavailability (#1576).

      BUDGET RE-CHECK:
      - Current approved_max_net_loc: 620 (#1572). Measured: 479 (raw Rust diff 516); headroom: 141 LOC.
      - Line-item estimate for A1-A4 + B1-B2: A1 +2, A2 +20, A3 +15, A4 +30, B1 +1, B2 +15 net = ~+83 net prod LOC (projected ~562 <= 620; new tests go in external tests/ binaries).
      - Decision: Budget stays at 620; no increase approved.
    - |-
      Supervisor Round-3 Triage — Final CLOSED Remediation List (task:file-roles-and-test-spans; triaging arch #1583/#1584 and impl #1585; all six Round-2 items A1-A4 and B1-B2 accepted):

      KEPT (A) — Exactly two verified defects (MUST FIX):
      1. raw.file_roles omitted from adapter_index_identity (#1583; INV-PERF-CACHE-KEY-BINDING & Decision #1572 #3):
         - Verified: crates/acdd-core/src/config/loader.rs::adapter_index_identity omits raw.file_roles, so adapter.digest and effective_ruleset_hash remain unchanged after acdd.yaml file_roles edits; delta.rs::admit_delta_generation skips RebuildCold and warm ExtractionCache serves stale TypedFacts (nodes.is_test / test_role).
         - Fix direction: Include non-empty raw.file_roles in adapter_index_identity() in crates/acdd-core/src/config/loader.rs while preserving the empty-digest fast path when file_roles is unset/empty.
         - Regression seam: Extend tests/core/file_roles.rs to assert that editing acdd.yaml file_roles changes adapter.digest, triggers a delta cold rebuild, and invalidates a warm ExtractionCache for a previously extracted file (e.g. web/test/production.ts).

      2. code.review_signals drops modified existing tests outside admitted task scope (#1585; regression vs target base 883f7db2):
         - Verified: src/state_bridge/code_domain/review_signals.rs::provide_review_signals checks candidate_facts.test_files (populated in budget_facts_with only for req.scope) instead of classifying the --name-status stream with the workspace classifier already loaded by the provider, silently dropping 7 of 8 modified existing test files.
         - Fix direction: Classify the --name-status stream in provide_review_signals using the provider's workspace FileRoleClassifier (falling back to classify_path only when the classifier is unavailable), keeping budget_facts_with scoped for net-LOC/span accounting and preserving path display, deleted-test, and workspace path-policy behavior.
         - Regression seam: Existing tests/acdd/verification_and_git.rs::code_review_signals_real_git_multi_round_and_budget_matrix (all 8 modified existing test entries reported) alongside the override-budget seam.

      DEFERRED (C): #1584 items remain deferred; do NOT implement.

      BUDGET:
      - Approved max_net_loc remains 620 (no increase). Measured Round-3 ACDD net prod LOC: 578 (raw Rust prod delta: 616). Estimated delta for both fixes: ~+3 net prod LOC (projected ~581 ACDD / ~619 raw <= 620).
    - 'Coordinator: CHANGELOG.md is not in the W1 task scope. The W1 user-visible changes (shared skip policy for docs/workflow/spec/scanner walks incl. .worktrees, configured ignore, .gitignore; PHP/Ruby/Java/C++ root detection; docs check honouring .gitignore and default build/dist/vendor skips) are recorded in CHANGELOG [Unreleased] by the coordinator in the run polish before integration_review. Reviewers: do not reject W1 for the missing CHANGELOG entry. The now-unused walkdir dependency in crates/acdd-index/Cargo.toml is a protected-path change routed to the owner at polish.'
    - |-
      CLOSED Remediation List for task:walk-policy-and-registries (Round 2; resolves arch_review #1594 and impl_review #1596; no other scope admitted):

      1. [A - MUST FIX] Host walkers in src/state_bridge/common.rs (#1594 #1, #1596 #2)
         - Fix direction: Add optional `max_depth: Option<usize>` (default None) to `WalkOptions` in `crates/acdd-index/src/scanner/traverse.rs` forwarded to `WalkBuilder::max_depth` (do NOT add an ignore-file disable toggle). Thread `&adapter.ignored_names` into `collect_profile_dir_files` (both callers — `compute_specs_digest` and `src/state_bridge/docs_domain/mod.rs::provide_workspace_config` — already have the checkout `Adapter`) and route all three walkers (`collect_profile_dir_files`, `compute_specs_digest`, and the worktree walk in `collect_matching_spec_files`) through `acdd_index::scanner::workspace_files_ignoring`, preserving `max_depth`, collection-level ignore/active filters, and glob predicates. For the primary-checkout gitignored-untracked spec fallback in `collect_spec_collection_entries` (when `workspace_root != worktree`), stop re-walking `workspace_root`: filter `acdd_core::git::collect_gitignored_untracked_files(workspace_root)` directly by spec globs, `is_active_spec`, rejecting paths with any ancestor skipped by `should_skip_walk_dir` against `worktree_adapter.ignored_names`, and confirming regular non-symlink file via `checked_child` + `symlink_metadata`. Remove `walkdir::WalkDir` from `src/state_bridge/common.rs`, remove `"src/state_bridge/common.rs"` from `ARCH-WALKDIR-SINGLE-OWNER` `owner_paths` in `.acdd/lint/rules.yaml`, and update `INV-CANONICAL-WALK-OWNER` in `docs/architecture/modularity.md` to reference `workspace_files_ignoring`, `should_skip_walk_dir`, `ARCH-WALKDIR-SINGLE-OWNER`, and `ARCH-READ-DIR-WALK-SINGLE-OWNER`.
         - Regression seam: Extend walk-policy parity tests in `tests/acdd/` (or `tests/core/`) to exercise the host `state_bridge` collection/digest paths against `build/`, `dist/`, `.venv/`, `.worktrees/`, configured `ignore` entries, and `.gitignore`, plus a linked-worktree case confirming a deliberately gitignored-untracked primary spec still resolves through the fallback.

      2. [A - MUST FIX] .gitignore parity in acdd-spec discovery and acdd-state workflow refs (#1596 #1)
         - Binding decision: Route `.gitignore` lookup through existing `acdd-core::git` (`INV-GIT-SINGLE-OWNER`), reachable from both `acdd-spec` and `acdd-state` with zero `Cargo.toml` changes, zero crate-DAG violations, and zero host-plumbing signature churn.
         - Fix direction: Add a shared helper in `crates/acdd-core/src/git.rs` (sharing NUL-delimited parsing with `collect_gitignored_untracked_files`) that invokes `git ls-files --others --ignored --exclude-standard --directory -z` once against `root` (~5 ms; `--directory` collapses ignored subtrees without descending) and returns a small typed set of gitignored directory and file rel-paths (empty outside Git repos). Call it once per `collect_workspace_specs_cached_inner` in `crates/acdd-spec/src/discovery.rs` (carried on `SpecWalkCtx`) and once per `collect_workflow_glob_warnings` in `crates/acdd-state/src/workflow/validate/refs.rs`; prune gitignored child dirs before recursing and skip gitignored files while preserving explicit depth-0 walk roots and collection-specific exclusions.
         - Regression seam: Extend `tests/acdd/spec_schemas/paths.rs::walk_policy_prunes_default_and_configured_ignores_in_spec_and_workflow_walks` with an initialized Git repo, `.gitignore` containing `ignored/`, invalid spec `docs/milestones/ignored/bad.md`, and workflow lens `paths.ignored_only`, asserting spec discovery/validate/roadmap exclude `bad.md` and workflow validation emits `EMPTY_GLOB_MATCH` for `paths.ignored_only`.

      3. [A - MUST FIX] docs check path-glob exclusions and traversal error propagation regressions (#1596 #4)
         - Fix direction: In `crates/acdd-index/src/scanner/traverse.rs`, extend `skips_entry` (and its sole sibling caller `scanner/walk.rs`) to also prune workspace-relative glob/path entries in `ignored_names` (containing `/`, `*`, `?`, or `{`) via `acdd_core::path_policy::glob_matches` before descending. Add a fallible companion `try_workspace_files_ignoring` (with `workspace_files_ignoring` delegating to it via `.filter_map(Result::ok)`) and route `crates/acdd-index/src/docs_check.rs::collect_doc_files` through it so traversal errors on unreadable non-ignored directories propagate while intentionally ignored directories are pruned without error.
         - Regression seam: Add regression cases in `tests/core/docs_check.rs` at `collect_link_errors`: (a) `ignore: ["nested/generated/**"]` prunes a broken link under `nested/generated/`; (b) on Unix (skipped if root), `chmod 000` on a non-ignored `docs/private` directory causes `collect_link_errors` to fail with `Err`, while `chmod 000` on an ignored directory is pruned without error (restoring mode before cleanup).

      STRUCK [C - DEFERRED]: ARCH-READ-DIR-WALK-SINGLE-OWNER self-recursive read_dir detection (#1596 #3, #1595)
         - Reason: Verified in `crates/acdd-core/src/lint/ast_pattern.rs` and `crates/acdd-index/src/db/lint/ast_pattern.rs`: `AstPatternSpec` evaluates leaves independently into byte spans with range-containment combinators only (no cross-leaf metavariable binding), and single-leaf `ast-grep` patterns cannot match arbitrary-depth descendant self-calls (`fn $F($$$) { $$$ $F($$$) $$$ }` is rejected as `unsupported_ast_pattern`; `$$$` matches only same-block siblings). Looser `read_dir` + `is_dir()` heuristics false-positive on legitimate single-directory helpers (`crates/acdd-core/src/config/paths.rs::count_git_subdirs_in`, `has_multiple_git_subdirs`, `crates/acdd-state/src/usecases/lifecycle/io.rs`, `src/mcp/server/worktree.rs`). Keep the stack-driven rule as-is; defer self-recursive `read_dir` detection to AR-010 lint engine work.

      BUDGET: Keep `max_net_loc: 220` (no override needed). Measured Round 1 = +56 net prod LOC; projected Round 2 delta = ~+70 (-15 Item 1, +52 Item 2, +33 Item 3, 0 struck) -> projected total ~+126 net prod LOC <= 220.
    - |-
      CLOSED Remediation List for task:walk-policy-and-registries (Round 3 — FINAL; resolves arch_review #1599 and impl_review #1601; no other scope admitted):

      1. [A - MUST FIX] Host collection and digest unconditionally re-inject ordinary gitignored specs (#1599, #1601-1)
         - Fix direction: In src/state_bridge/common.rs, query acdd_core::git::collect_gitignored_paths(root) once per checkout and determine which resolved collection roots are themselves gitignored (the collection root rel-path or an ancestor prefix is in the gitignored set, e.g., docs/memories/.retro or .acdd/memories). Only admit gitignored_walkable_rels entries under those explicitly gitignored collection roots in compute_specs_digest, collect_matching_spec_files, and the linked-worktree primary fallback in collect_spec_collection_entries (resolving collection roots and collect_gitignored_paths against workspace_root for the primary fallback). Do not re-inject ordinary gitignored specs under non-gitignored roots (e.g., docs/milestones/ignored/bad.md or docs/memories/ignored/note.md).
         - Regression seam: Extend the host state_bridge parity test in tests/acdd/spec_schemas/memory.rs to assert both compute_specs_digest and collect_spec_collection_entries exclude build/, dist/, .venv/, .worktrees/, configured ignore entries, and ordinary .gitignore subdirectories while still resolving explicitly gitignored collection roots (docs/memories/.retro, .acdd/memories) and the linked-worktree primary fallback.

      2. [A - MUST FIX] Configured workspace-relative ignore globs missed when walking nested roots (#1601-2)
         - Fix direction: In crates/acdd-index/src/scanner/traverse.rs, support matching ignored_names path globs against the workspace root (checkout-relative coordinates) rather than the nested walk root when walking below the workspace (keeping WalkOptions Copy and existing root-level callers clean). Share the canonical workspace-relative ignored-glob predicate across all three nested host walkers in src/state_bridge/common.rs (collect_profile_dir_files, compute_specs_digest, collect_matching_spec_files) and gitignored_walkable_rels so configured workspace-relative globs prune both normal walks and the gitignored-root overlay.
         - Regression seam: Extend the host state_bridge parity test in tests/acdd/spec_schemas/memory.rs with configured workspace-relative ignore globs (e.g., docs/milestones/globbed/** and .acdd/workflows/globbed/**), asserting collect_profile_dir_files / docs.workspace_config, compute_specs_digest, collect_spec_collection_entries, and the gitignored-root overlay exclude matching entries.

      3. [A - MUST FIX] docs check regresses by descending into .acdd directories (#1601-3)
         - Fix direction: Restore pre-descent entry-admission pruning of .acdd directories (both top-level .acdd and nested **/.acdd) for docs_check through the shared walker in crates/acdd-index/src/scanner/traverse.rs (e.g., an opt-in WalkOptions flag or entry-level pruning hook) while preserving should_skip_walk_dir's enterable .acdd policy for all other consumers. Remove the post-traversal acdd_dir prefix check in crates/acdd-index/src/docs_check.rs::collect_doc_files.
         - Regression seam: Extend tests/core/docs_check.rs at collect_link_errors to assert a broken link in nested/.acdd/internal.md is ignored and (on non-root Unix) chmod 000 on .acdd/private is pruned without error while chmod 000 on non-ignored docs/private still returns Err.

      STRUCK [C - DEFERRED] (do NOT implement in Round 3):
      - crates/acdd-index/src/scanner/walk.rs::is_rel_path_ignored incremental single-path glob parity (#1600).
      - ARCH-READ-DIR-WALK-SINGLE-OWNER direct self-recursive read_dir lint detection (#1598, #1602; deferred to AR-010).
      - Already-tracked files later matched by .gitignore boundary between git ls-files --others and ignore::Walk (#1602).
      - Configured workspace-relative path globs in acdd-spec / acdd-state name-only walkers (#1602).
      - Extra linked-worktree retrospective test beyond existing matrix (#1602).

      BUDGET: Keep max_net_loc: 220 (no override). Measured Round 2 = +125 net prod LOC (#1603; headroom 95). Round 3 line-item estimate: Item 1 ~+20, Item 2 ~+18, Item 3 ~+6 = ~+44 net prod LOC -> projected ~+169 <= 220 (tests in external tests/ binaries).
    - |-
      CLOSED Remediation List for task:walk-policy-and-registries (Round 4 — FINAL; resolves impl_review finding #1608 / evidence #1609; arch_review PASSED; no other scope admitted):

      1. [A - MUST FIX] Tracked scaffold inside a gitignored collection root hides untracked memories (#1608 / #1609)
         - Root cause: src/state_bridge/common.rs::gitignored_root_rels classifies whether a collection root is gitignored via acdd_core::git::collect_gitignored_paths(root) (git ls-files --others --ignored --exclude-standard -z --directory). When a gitignored collection root (e.g. .acdd/memories/) contains a tracked file such as .gitkeep, Git cannot collapse the directory under --directory and omits the root directory from the listing, causing gitignored_root_rels to drop valid untracked memories below that root.
         - Fix direction: Add a canonical batched check-ignore helper in crates/acdd-core/src/git.rs (using git check-ignore --stdin -z --no-index over the candidate collection directory paths, handling trailing-slash directory rules and treating exit codes 0/1 as valid and non-Git directories as empty) and have src/state_bridge/common.rs::gitignored_root_rels decide whether each resolved collection root is gitignored through that canonical acdd-core Git owner instead of collect_gitignored_paths (--directory). Keep filtering collect_gitignored_untracked_files(root) under the confirmed gitignored roots while preserving skips_rel_path, regular non-symlink checks, and exclusion of ordinary gitignored files under non-gitignored roots.
         - Regression seam: Extend the existing linked-worktree section (h) of retrospective_ignore_and_diff_aware_memory_ranking_matrix in tests/acdd/spec_schemas/memory.rs with a tracked .acdd/memories/.gitkeep in the primary checkout (git add -f + commit) while /.acdd/memories/ stays in .gitignore and .acdd/memories/local.md stays untracked; assert compute_specs_digest and specs.local still surface local.md both locally and through the linked-worktree primary fallback while pruned and ordinary-ignored entries remain excluded.

      BUDGET: Keep max_net_loc: 220 (no override). Measured Round 3 = +191 net prod LOC (headroom 29); expected Round 4 delta ~+10..+15 net prod LOC (tests live in external tests/ binary).
    - |-
      PROPORTIONALITY GATE — STRIKE Round-4 impl_review rejection (#1613 / evidence #1614) for task:walk-policy-and-registries:

      - Round-4 arch_review PASSED and Round-4 impl_review confirmed the sole closed Round-4 remediation item (#1611 / #1608 tracked scaffold inside a gitignored collection root) is FIXED and passes its probe.
      - Both new findings in #1613 are classified [C - EXOTIC SYNTHETIC INPUTS / DEFERRED] with no realistic trigger in real repositories:
        1. [C - DEFERRED] Pathspec-magic collection directory name (`:(glob)spare`) in crates/acdd-core/src/git.rs::filter_gitignored_dirs: real repositories do not name configured spec/doc collection directories with leading Git pathspec magic syntax. Cheap hardening (passing `--literal-pathspecs` / `GIT_LITERAL_PATHSPECS=1` or `./` prefix in filter_gitignored_dirs) is deferred as a non-blocking polish note.
        2. [C - DEFERRED] Gitignored directory with trailing space (`ignored /`) in crates/acdd-core/src/git.rs::git_rel_paths vs collect_workflow_glob_warnings: directories whose literal names end in ASCII whitespace paired with a gitignored workflow glob are synthetic edge cases (invalid on Windows, non-existent in normal repos). Cheap hardening (stripping trailing `/` before `normalize_rel_path` in git_rel_paths) is deferred as a non-blocking polish note.
      - Supervisor action: Reopen ONLY `task:walk-policy-and-registries:review.impl_review` (preserving `build` and `review.arch_review` as Completed on the current candidate without a 5th build round) so impl_review can re-run against the current candidate with #1613 struck and advance the task to `deliver`. Both cheap hardening items may be picked up during run polish.
    - |-
      AR-008 W2 Split & Architectural Design Decision (resolves #1620; supersedes W2 portion of #1564):

      A. Host live parsing and seam reachability (new task: host-live-overlay-and-seam-reachability):
      - Verified-source live overlay owner: LiveSourceOverlay in crates/acdd-index/src/db/source.rs (re-exported via acdd_index::db). Reuses existing read_confined_source_bytes (confined open_confined, Adapter path resolution, config::MAX_FILE_BYTES cap, sensitive-path checks), computes SHA-256 via commitments::hash, caches extract_typed Facts + digests, and exposes matches_indexed_digest(&CodeMapReader, rel_path). Replaces src/state_bridge/code_domain/common.rs::load_live_facts and raw worktree fs::read_to_string + extract_typed in seam.rs, context.rs::scoped_code_snapshot, and signature_scope.rs (Git HEAD blob reads stay on in-memory bytes).
      - Hybrid seam reachability owner: crates/acdd-index/src/db/traversal/seam.rs (re-exported via acdd_index::db::traversal) exposing hydrate_modified_db_targets and evaluate_seam_reachability taking (&LiveSourceOverlay, pre-linked &Graph, Option<&CodeMapReader>, &WorkspacePathPolicy, test_starts, admitted_scope, target_symbol). Owns MAX_SEAM_HOPS and shares SEAM_EDGE_KINDS with CodeMapReader::seam_edges in db/facade/codemap.rs. Preserves ARCH-INDEX-DB-ISOLATION (zero crate::linker import inside db/) and ARCH-HOST-SQLITE-CONFINED. Deletes src/state_bridge/code_domain/seam/reachability.rs (~325 LOC) and seam.rs::hydrate_modified_db_targets.
      - Why simpler alternatives were rejected: (1) Making VerifiedSourceCache pub violates ARCH-HOST-SQLITE-CONFINED (&rusqlite::Connection parameter), rejects unsaved worktree edits whenever on-disk bytes differ from files.digest, and does not extract Facts. (2) Pure SQL traversal (impact.rs/slice.rs) cannot walk uncommitted edits or unindexed workspaces, and forcing a full reindex breaks fast live build verification.

      B. Cross-module Rust macro_rules! projection + macros.rs split (new task: cross-module-rust-macro-projection):
      - Domain-seam split: Split 1237-LOC crates/acdd-index/src/languages/rust/macros.rs (>1200 ceiling) into macros/{mod.rs,derives.rs,templates.rs} (mod.rs: coordinator, SyntheticOwner, prepare/clear, project_macro_invocation, shared apply_macro_template_projection, crate-wide project_cross_module_macros; derives.rs: #[derive] parsing + synthetic method/const emitters; templates.rs: Serialize/Deserialize MacroTemplate types, rule parsing, invocation extraction).
      - Per-file extraction (respects ARCH-L2-EXTRACTOR-NO-LINKER-RESOLUTION): Persist parsed MacroTemplate metadata on NodeKind::Macro details (NodeDetailKey::RUST_MACRO_TEMPLATE), record #[macro_use] on mod declarations (NodeDetailKey::RUST_MACRO_USE), keep same-file immediate projection via apply_macro_template_projection, and on same-file miss store a structured PendingMacroInvocation on the enclosing module (NodeDetailKey::RUST_PENDING_MACRO_INVOCATIONS) alongside existing rust_macro_type_invocations.
      - Crate-wide pre-link projection seam: Wire project_cross_module_macros(&mut BTreeMap<String, TypedFacts>, &DependencyRegistry) -> BTreeSet<String> into the existing pre-link cross-file projection seam alongside ast::route_includes::compose_route_includes: (1) pipeline/cold.rs::atomic_build (invalidating staged_payloads[path].storage_rows.take() for returned paths), (2) pipeline/delta_hydration.rs::hydrate_and_link_delta (adding returned paths to affected and replace_files), and (3) extend linker/rust/profile_linker.rs::required_full_facts to hydrate workspace Rust files when modified files carry macro templates or pending invocations. Strip prior cross-module-projected nodes on re-entry for delta idempotency; resolve visible templates across #[macro_export] (IS_PUBLIC), #[macro_use] module ancestry, and use/pub(crate) use/qualified-path re-exports (fail-closed on ambiguity: project only on unique match); project via shared apply_macro_template_projection using canonical NodeId and (qualname, kind)/id dedup.
      - Why this beats a linker node-insertion seam: Mutating TypedFacts pre-link before linker::link_compact_* and populate_owned_session gives automatic caller/method/variant linking (eliminating false dead_tails.unused_public_api), canonical NodeId uniqueness, and identical SQLite persistence + deterministic Merkle sealing (INV-PERF-DETERMINISTIC-MERKLE-SEALING) without double-linking or mutating FactsLookup.

      C. Task structure, budgets, scopes, and sync status:
      - task:symbol-identity-visibility-and-selectors (Wave 2, budget stays max_net_loc=260; currently +110 net prod LOC and green): Narrowed to completed core (NodeId, SymbolSelector, explicit visibility, single public-signature diff owner).
      - task:host-live-overlay-and-seam-reachability (Wave 2b, depends_on: [symbol-identity-visibility-and-selectors], max_net_loc=150; honest ~0..+80 net after deleting ~428 LOC of host reachability/load_live_facts): scope [crates/acdd-index/src/db/, src/state_bridge/code_domain/, tests/acdd/, src/AGENTS.md].
      - task:cross-module-rust-macro-projection (Wave 2b, depends_on: [symbol-identity-visibility-and-selectors], max_net_loc=320; honest ~250..270 net): scope [crates/acdd-index/src/languages/rust/, crates/acdd-index/src/models/details.rs, crates/acdd-index/src/pipeline/, crates/acdd-index/src/linker/rust/, tests/languages/, tests/core/, crates/acdd-index/AGENTS.md].
      - Both Wave 2b scopes are 100% disjoint (parallelizable). task:typed-signals-and-structured-evidence depends_on updated to [host-live-overlay-and-seam-reachability, cross-module-rust-macro-projection].
      - Spec amended in run worktree (docs/milestones/AR-008-canonical-file-roles-and-shared-classifiers.md) and materialized blueprint slices written to .acdd/tmp/ar008_w2_split_slices.json.
      - Engine refusal on acdd sync: PRE_TASK_ARTIFACT_STALE: cannot add new tasks after pre-task root gate already recorded a 'tasks:' fan-out artifact (hint: run 'acdd reopen <pre_task_gate>' before syncing new tasks). Stopped without claiming or reopening any gate; coordinator must reopen root:blueprint_synthesis.synthesize, run acdd sync, and re-materialize proof.tasks before the two new nodes appear.

      D. INDEX_SEMANTICS_VERSION:
      - Covered by W0's single 18->19 bump per release (crates/acdd-index/src/models/types.rs:24; target base dev @ 883f7db2 is on 18, and no released binary ever wrote 19). No second bump is required for W2 (is_public, :col{n} collision ids) or W2c (macro template/pending details). Any unreleased local code.db or ExtractionCache built at 19 during W0/W1 in this run should be rebuilt once (acdd build) after W2/W2c land.
    - 'Re-materialized AR-008 blueprint proof.tasks per decision #1621 after reopening blueprint_synthesis.synthesize and syncing the spec: preserved completed W0 (file-roles-and-test-spans) and W1 (walk-policy-and-registries) slices verbatim; narrowed W2 (symbol-identity-visibility-and-selectors, max_net_loc=260) to the completed NodeId, SymbolSelector, explicit visibility, and single public-signature diff core; added parallel Wave 2b slices host-live-overlay-and-seam-reachability (max_net_loc=150) and cross-module-rust-macro-projection (max_net_loc=320) with disjoint write scopes, canonical owners, negative boundaries, and closed regression edge-case catalogs; and updated W3 (typed-signals-and-structured-evidence, max_net_loc=280) incoming_seams for its new Wave 2b dependencies. Zero protected-path edits and zero new crate dependencies.'
    - |-
      CLOSED Remediation List for task:symbol-identity-visibility-and-selectors (Round 3 — FINAL; triages impl_review #1631; arch_review PASSED; no other scope admitted):

      1. [B - CHEAP FIX] Project stored row columns instead of re-parsing NodeId in preview and traversal (#1631-1)
         - Fix direction: In crates/acdd-index/src/db/traversal/{types.rs,impact.rs,change_impact.rs}, project the stored predecessor node name from SQLite nodes rows into ViaPredecessorDto instead of calling NodeId::parse(&id) for display. In crates/acdd-index/src/db/symbols/preview.rs::symbol_range, extract the optional collision column from the already-available (id, path, start, name) row fields via a small NodeId helper rather than blind first-:{digits}: parsing. Do NOT redesign the NodeId wire format.
         - Regression seam: Extend the existing symbol-preview and depth-2 traversal tests with a timestamped directory path (e.g. captures/2025-04-30T12:34:56/...) asserting exact collision-column preview selection and uncorrupted Via predecessor display name.

      2. [A - MUST FIX] Lint rule symbol selector diverges from SymbolSelector on :: spelling (#1631-2)
         - Fix direction: In crates/acdd-index/src/db/lint/catalog/rules.rs::node_matches_symbols, route internal name/qualname/suffix matching through SymbolSelector::new(sym).matches(&node.name, &node.qualname) while preserving existing node.id exact match and external_symbol_matches_prefix handling.
         - Regression seam: Extend the existing lint forbid_dependency / symbol-selector contract matrix with both api.Foo and api::Foo rules against a Rust module, asserting identical findings.

      3. [A - MUST FIX] C++ private out-of-line methods and private inline member templates reported public (#1631-3)
         - Fix direction: In crates/acdd-index/src/languages/cpp.rs, unwrap enclosing template_declaration in enclosing_class_name and member_is_public so inline member templates inherit class access labels (class=private, struct=public default). For out-of-line method definitions (out_of_line_method_parts), resolve visibility from the owning class member declaration in the same translation unit instead of unconditionally returning SymbolMetadata::exported(), leaving visibility non-public/unset when no matching public declaration is found.
         - Regression seam: Extend the existing C++ visibility matrix with private and public class declarations paired with out-of-line definitions plus private and public inline member templates, asserting private definitions/templates are not persisted public or reported as public_root.

      4. [A - MUST FIX] Simultaneous edit of multiple overloads collapses into one edit-pulse finding (#1631-5)
         - Fix direction: In crates/acdd-index/src/db/lint/edit_pulse/signatures.rs::changed_public_signatures, pair each unmatched baseline overload with a distinct report line (matching unmatched live overloads 1-to-1, e.g. same-line first then remaining unmatched live lines, falling back to the baseline overload line) rather than reusing the first unmatched live line for every removed signature in the group so edit_pulse/mod.rs dedup preserves every changed overload.
         - Regression seam: Add a simultaneous multi-overload edit case to the existing signature matrix in tests/query_context/live_edit_pulse.rs asserting both changed overloads emit findings at their distinct lines.

      STRUCK [C - DEFERRED] (do NOT implement in Round 3; recorded on topic deferred):
      - NodeId::parse wire-format redesign for arbitrary Unix-only colon directories containing :{digits}: (#1631-1 wire encoding portion; consumer symptoms fixed via item 1 above).
      - Java private interface method with inline block comment directly between adjacent modifier tokens (private/*comment*/static) in crates/acdd-index/src/languages/java.rs (#1631-4).
      - Round-2 non-blocking follow-ups already tracked in #1630 (reader dispatch and host external-caller reporting).

      BUDGET: Keep max_net_loc: 260 (no override). Measured Round 2 = +154 net prod LOC (headroom 106). Round 3 line-item estimate: Item 1 ~+18, Item 2 ~+1, Item 3 ~+25, Item 4 ~+10 = ~+54 net prod LOC -> projected ~+208 <= 260 (place new regression cases in external tests/ binaries).
    - |-
      CLOSED Remediation List for task:symbol-identity-visibility-and-selectors (Round 4 — FINAL; triages impl_review #1634; arch_review PASSED; all four #1632 probes passed; no other scope admitted):

      1. [A - MUST FIX] C++ namespace-qualified out-of-line methods and namespace-qualified free functions lose public-root status (#1634-2)
         - Fix direction: In crates/acdd-index/src/languages/cpp.rs, unwrap nested qualified_identifier declarators in out_of_line_method_parts (and its callers) so the leaf method/function name and enclosing qualifier chain are separated accurately instead of splitting at the outermost namespace. Resolve same-TU member access against the matching class/struct (respecting enclosing namespace qualifiers when present); when the qualifier resolves to a namespace_definition rather than a class/struct, treat the definition as a namespace-scope free function and preserve its normal public visibility (not as a class method).
         - Regression seam: Extend the existing C++ visibility matrix with a same-file namespaced class/struct public out-of-line definition (e.g., namespace open_api { struct Widget { void run(); }; } + void open_api::Widget::run() {}) and a namespace-qualified free function (e.g., namespace api { void run(); } + void api::run() {}), asserting both persist public and classify as public_root.

      2. [B - CHEAP FIX] C++ private out-of-line overload marked public when a same-named overload in the same class is public (#1634-1)
         - Fix direction: In crates/acdd-index/src/languages/cpp.rs::declared_member_is_public, match the out-of-line definition against same-named member declarations in the owning class body by normalized parameter signature (parameter_list text) rather than taking any public match by name alone. When no exact parameter-list match is found, fall back conservatively (public only if all same-named declarations in that class are public; non-public/false when access is mixed).
         - Regression seam: Extend the existing C++ visibility matrix with a single class declaring a public overload and a private overload of the same name paired with both out-of-line definitions in the same file, asserting the public definition persists public (public_root) and the private definition stays non-public (not public_root).

      3. [B - CHEAP FIX] Edit-pulse overload replacement moving onto a deleted overload's baseline line collapses two findings (#1634-3)
         - Fix direction: In crates/acdd-index/src/db/lint/edit_pulse/signatures.rs::changed_public_signatures, pair removed overloads with unmatched live overload lines in two passes: match exact same-line pairs first so remaining removed baseline lines and remaining unmatched live lines are disjoint, then pair remaining removed overloads with remaining unmatched live lines in order (falling back to each overload's own baseline line). This guarantees distinct report lines without greedy cross-line theft before edit_pulse/mod.rs dedup.
         - Regression seam: Extend the existing signature matrix in tests/query_context/live_edit_pulse.rs with a replacement-plus-removal case where the replacement overload moves onto the deleted overload's former line, asserting live edit pulse emits both signature_changed findings at distinct lines.

      STRUCK [C - DEFERRED] (do NOT implement in Round 4; recorded on topic deferred):
      - Cross-translation-unit C++ header/source class-declaration lookup (.h/.cpp split) and semantic C++ typedef/using alias equivalence across overload parameter lists (same-TU normalized parameter-list matching + conservative mixed-access fallback is sufficient).
      - Multiple distinct overloads declared on the exact same physical source line in a single file.
      - Pre-existing #1628 language-hardcode failure noted in #1634 claims contour (outside this task).

      BUDGET: Keep max_net_loc: 260 (no override). Measured Round 3 = +177 net prod LOC (headroom 83). Round 4 line-item estimate: Item 1 ~+14, Item 2 ~+12, Item 3 ~+6 = ~+32 net prod LOC -> projected ~+209 <= 260 (place all new regression cases in external tests/ binaries).
    - |-
      Round 5 CLOSED triage list for #1639 (task:symbol-identity-visibility-and-selectors; strict proportionality / no over-engineering):

      KEPT (CLOSED — implement ONLY these 2 minimal fixes in crates/acdd-index/src/languages/cpp.rs; do NOT broaden scope):

      1. [A - KEEP] C++17 nested namespace definitions (`namespace a::b { ... }`) lose public_root on out-of-line methods and namespace-qualified free functions (#1639-1a)
         - Fix direction: Minimal extension of `qualified_owner` in `crates/acdd-index/src/languages/cpp.rs`. Treat the `nested_namespace_specifier` (or `name` text split on `"::"` and trimmed) on a `namespace_definition` as its ordered qualifier segment chain rather than a single opaque string, and match the out-of-line qualifier segments against the flattened segment chain of the candidate scope and its enclosing scopes. Do NOT implement lexical/relative name lookup or enclosing-namespace scoping rules.
         - Regression seam: Extend the existing external C++ visibility test matrix with a same-file C++17 `namespace project::api { struct Widget { void run(); }; void publish(); }` paired with `void project::api::Widget::run() {}` and `void project::api::publish() {}`, asserting both persist `is_public = 1` and classify as `public_root`.

      2. [B - CHEAP FIX] Private `const` overload reported public when a public sibling shares the same parameter list (#1639-2)
         - Fix direction: Minimal extension of `declared_member_is_public` in `crates/acdd-index/src/languages/cpp.rs`. Include whether `function_declarator` carries a trailing `const` `type_qualifier` alongside the normalized `parameter_list` in the compared signature, and when multiple exact matches tie, fold conservatively (`all` public rather than `.find()` first-match wins). Do NOT build a general C++ member-qualifier / signature-equivalence engine.
         - Regression seam: Extend the existing external C++ visibility test matrix with a class declaring public `void run(int value);` and private `void run(int value) const;` paired with both out-of-line definitions in the same file, asserting the public definition persists public (`public_root`) and the private `const` definition stays non-public (not `public_root`).

      STRUCK [C - DEFERRED] (do NOT implement in Round 5; recorded on topic `deferred`):
      - Relative class qualifier resolving to a same-named class in a different namespace (`lexical_namespace.cpp`, #1639-1b): requires C++ lexical/qualified name lookup (enclosing namespace walk, global `::` vs relative qualifiers, reopened/inline namespaces, `using` directives) -> deferred to LS-006 language-facts work.
      - Non-`const` C++ member qualifiers (`volatile`, `&`/`&&` ref-qualifiers, `noexcept`, etc.) in overload disambiguation -> out of scope; conservative tie fold prevents false-positive `public_root`.

      BUDGET: Approved small increase `max_net_loc: 260 -> 280` (+20 LOC) in separate JSON decision message (measured +252/260, headroom 8; Round 5 line-item estimate +12..20 prod LOC -> projected +264..272 <= 280). Place all new tests in external `tests/` binaries.
    - '{"approved_max_net_loc":280,"reason":"Round 5 triage of #1639 starts at +252/260 net prod LOC (8 LOC headroom). Line-item estimate: (1) C++17 nested_namespace_specifier segment chain in cpp.rs::qualified_owner (+6..10 LOC), (2) trailing const type_qualifier + conservative tie fold in cpp.rs::declared_member_is_public (+6..10 LOC), (3) rustfmt margin (+8 LOC) -> projected +264..272 <= 280 (+20 over 260). All new regression tests stay in external tests/ binaries."}'
    - |-
      {
        "approved_max_net_loc": 380,
        "reason": "Current engine-measured scoped prod net LOC is ~356 (pure-move 1237 lines of macros.rs already cancel in added-deleted across macros/{mod,derives,templates}.rs = +313; zero inline #[cfg(test)] lines in diff; plus +43 across details.rs, pipeline/{cold,delta_frontiers,delta_hydration}.rs, rust/mod.rs, AGENTS.md). L2 fix removes ~15 LOC in macros/mod.rs and adds ~2 LOC in linker/rust/resolution.rs (~-13 net); L1 fix adds ~10 LOC in delta_hydration.rs (+~3 LOC shared is_macro_use_module helper) (~+13 net). Projected final net prod LOC is ~356; approving 380 gives a modest ~24 LOC margin over the original 320 budget.",
        "defects_A_must_fix": {
          "L1_third_file_caller_not_relinked_on_delta": {
            "classification": "A (breaks delta/cold parity)",
            "root_cause": "delta_frontiers.rs::macro_projection_owners already loads every Rust file in affected workspaces into load_owners (hydrated into facts in delta_hydration.rs:60-67, with reference keys already included in tokens at lines 139-148), but delta_hydration.rs:129-135 only adds project_cross_module_macros returned changed paths (invoker files) to affected and replace_files. Unmodified caller files in facts are never added to affected, so linker::link_compact_with_typed_registry(&facts, Some(&affected), ...) skips re-linking their outgoing calls/coverage to added/renamed/removed projected items.",
            "minimal_fix": "In crates/acdd-index/src/pipeline/delta_hydration.rs, capture macro_changed from project_cross_module_macros(&mut facts); when !macro_changed.is_empty(), extend affected (NOT replace_files) with every Rust file already in facts (checked via inventory) whose languages::workspace_path(path).0 matches any path in macro_changed. Also share an is_macro_use_module(node) helper in models/details.rs between MacroIndex::collect and carries_macro_projection_state so toggling #[macro_use] on mod declarations triggers delta projection.",
            "regression_seam": "Extend tests/core/fact_persistence.rs::cross_module_macro_projection_keeps_delta_builds_identical_to_cold_builds: add a third file src/caller.rs that only calls the projected method (e.g. crate::consumer::Widget::build()/make()) without invoking the macro, include edges in snapshot(), and assert delta == cold across macro edit, export removal, and deletion."
          },
          "L2_rust_macro_projected_never_cleared_on_delta": {
            "classification": "A (breaks delta/cold parity)",
            "root_cause": "NodeDetailKey::RUST_MACRO_PROJECTED IS still needed by crates/acdd-index/src/linker/rust/resolution.rs::macro_analysis_gap (suppresses macro_expansion_not_analyzed coverage gap; tested in tests/linker/method_semantics.rs:985), so it cannot be deleted globally. However, project_cross_module_macros sets RUST_MACRO_PROJECTED=true on the macro-defining node on cold/delta without clearing it when the last invoker is removed, causing stale nodes.details and domain_commitments mismatch vs cold.",
            "minimal_fix": "Stop mutating RUST_MACRO_PROJECTED on the macro-defining file inside project_cross_module_macros (remove projected_macros tracking and the mark_macro_projected loop in crates/acdd-index/src/languages/rust/macros/mod.rs; ~-15 LOC), and update crates/acdd-index/src/linker/rust/resolution.rs::macro_analysis_gap (already in task scope) to also treat a NodeKind::Macro with detail_get(RUST_MACRO_TEMPLATE).is_some() as projected (+2 LOC). Macro-defining files remain a pure function of their own source (cold == delta always, including when same-file and cross-module invocations coexist).",
            "regression_seam": "Extend tests/core/fact_persistence.rs::cross_module_macro_projection_keeps_delta_builds_identical_to_cold_builds with a step removing the last macro invocation from src/consumer.rs (ws.write + ws.delta) and asserting delta == cold."
          }
        },
        "deviations": {
          "detail_keys_in_models_details_rs": "ACCEPTED — crates/acdd-core/src/contracts/facts.rs is outside task scope and reserved by W3 typed-signals-and-structured-evidence; keeping pub(crate) const RUST_MACRO_TEMPLATE and RUST_PENDING_MACRO_INVOCATIONS in crates/acdd-index/src/models/details.rs is clean and avoids cross-wave conflict. Posted note for W3 to fold both into NodeDetailKey.",
          "rust_macro_use_not_persisted": "ACCEPTED — #[macro_use] is already persisted on NodeKind::ModuleDeclaration in NodeDetailKey::DECORATORS; reading it there avoids redundant storage.",
          "macro_projection_owners_in_delta_frontiers_rs": "ACCEPTED — strictly more accurate than linker::rust::profile_linker::required_full_facts because delta_frontiers sees old_modified_facts and deleted-file facts when a macro or invocation is removed."
        }
      }
    - |-
      {
        "approved_max_net_loc": 450,
        "reason": "Current measured net prod LOC is 370 of 380 (10 LOC headroom). Round-2 closed list requires ~45-64 net prod LOC across 4 kept items: (1) #1653-1 delta workspace guard (+10-14 LOC across pipeline/delta_frontiers.rs and pipeline/delta_hydration.rs); (2) #1658 diff-checked changed set in project_cross_module_macros (+12-16 LOC in languages/rust/macros/mod.rs); (3) #1653-2a foreign-qualifier fail-closed guard + crate-relative module-path match (+15-22 LOC in languages/rust/macros/mod.rs); (4) #1653-3a #[macro_use] inline parent module ancestry (+8-12 LOC in languages/rust/macros/mod.rs). Projected total ~415-434 LOC; approving 450 provides ~16-35 LOC margin while staying under the 500-LOC blueprint ceiling.",
        "round": 2,
        "closed_list": [
          {
            "id": "#1653-1",
            "classification": "A",
            "title": "Delta/cold parity on ordinary helper edits",
            "fix_direction": "Propagate the set of workspaces whose full Rust macro visibility context was hydrated from delta_frontiers to delta_hydration, and restrict delta project_cross_module_macros to only those workspaces so partially-hydrated invokers preserve their unchanged persisted projections instead of stripping them against missing macro inputs.",
            "regression_seam": "Extend tests/core/fact_persistence.rs::cross_module_macro_projection_keeps_delta_builds_identical_to_cold_builds with an ordinary helper file imported by consumer.rs; edit only the helper's signature (e.g. fn one() {} -> fn one() -> u8 { 1 }), run delta, and assert exact node/edge/Merkle-root parity with cold build and that the projected item remains present."
          },
          {
            "id": "#1658",
            "classification": "B",
            "title": "Report changed files in project_cross_module_macros only when projected nodes/edges differ",
            "fix_direction": "In crates/acdd-index/src/languages/rust/macros/mod.rs::project_cross_module_macros, compare the projected nodes and edges matching is_projection_of before stripping against those produced after re-projection, and insert path into changed only when the projected nodes or edges actually differ.",
            "regression_seam": "Add assertions in tests/languages/rust/macros.rs verifying project_cross_module_macros returns an empty changed set on an unchanged second pass and for unmatched module-level invocations (such as thread_local!)."
          },
          {
            "id": "#1653-2a",
            "classification": "A",
            "title": "Fail closed on foreign/dependency-qualified macro invocations and match full crate-relative module paths",
            "fix_direction": "In crates/acdd-index/src/languages/rust/macros/mod.rs, store each MacroDef's crate-relative module path instead of only its final segment; for qualified invocations, fail closed unless the leading segment is crate, self, super, or a local module (never projecting a crate-local #[macro_export] macro for foreign::emit!), and match crate::<mod_path>::<name> against the full crate-relative module path so same-named sibling modules do not collide.",
            "regression_seam": "Extend the visibility matrix in tests/languages/rust/macros.rs with foreign::emit!(Widget) alongside a local #[macro_export] emit (assert no projection) and crate::left::macros::emit!(Widget) alongside a sibling right::macros re-export (assert unique left-hand projection)."
          },
          {
            "id": "#1653-3a",
            "classification": "B",
            "title": "Honor #[macro_use] declarations inside inline parent modules",
            "fix_direction": "In crates/acdd-index/src/languages/rust/macros/mod.rs::MacroIndex, derive each #[macro_use] declaration's scope directory from scope_dir(declaring) plus any inline parent module segments between the file's root Module qualname and the ModuleDeclaration's qualname, bounding visibility to that parent scope and its descendants.",
            "regression_seam": "Extend the visibility matrix in tests/languages/rust/macros.rs with pub mod parent { #[macro_use] mod macro_defs; pub mod child; } (src/parent/macro_defs.rs defining emit, src/parent/child.rs invoking emit!(Widget)) and assert Widget is projected in child and not leaked outside parent."
          }
        ],
        "struck_as_deferred": [
          "#1653-2b aliased macro imports (use crate::emit as generate)",
          "#1653-2c multi-hop forwarding re-exports (pub(crate) use inner::emit)",
          "#1653-3b spaced attribute spelling (#[ macro_use ]) — raw unnormalized decorator text in rust/mod.rs",
          "#1655 two macro_rules! definitions on one physical line",
          "#1659 arch_review non-blocking polish (is_macro_use_module allocation, persist_definition re-parse)"
        ]
      }
    - 'Coordinator: arch #1662 and impl #1663 report the same single A finding (indexed external-caller path find_external_callers_in_index drops a symlinked caller and leaves an empty caller set, bypassing the fallback). CLOSED list for round 4, one item: share one relative-path existence helper (symlink_metadata-based, metadata only, no second content read) between find_external_callers_in_index and the find_external_callers fallback so an existing-but-overlay-refused caller is reported as ''<path> (live source unverifiable)'' in both paths; regression: indexed (after pipeline::build) symlinked-caller assertion in tests/acdd/code_seam_live_worktree.rs. Nothing else. Budget 150.'
    - 'Owner decision on #1675 QueryMode: no keyword sniffing. SQL mode is selected by the real parser: SQLite prepares the text as a single statement and it must report readonly(); otherwise Named. No new dependency. Provenance and workflow capability: architect decides at rearchitect with the simplest design that fully resolves #1675; nothing deferred. Codex architecture opinions are advisory; real bugs (indented code example parsed as task, nested swarm fallback ambiguity, incomplete duplicate thresholds, missing regression tests) are mandatory.'
    - |-
      AR-008 W3 Rearchitect Decision (resolves #1675 & enforces owner decision #1676; nothing deferred; zero new crate dependencies; zero protected-path edits):

      1. QueryMode — Real SQLite Parser, Zero Keyword Sniffing (#1675-1, Owner #1676):
         - Delete QueryMode::is_statement/select keyword sniffing in src/format/core.rs (keep closed enum QueryMode { Named, Sql } + operation_kind()) and delete the hand-rolled SQL lexer/sniffer (classify_read_only_sql, first_sql_keyword, sql_statement_end, skip_sql_trivia, skip_sql_quoted, write-keyword array) in crates/acdd-index/src/db/reader/diagnostics.rs (~-100 LOC).
         - Single canonical SQL classifier in crates/acdd-index/src/db/reader/diagnostics.rs exposed via CodeMapReader (preserving ARCH-HOST-SQLITE-CONFINED): prepare the trimmed text with rusqlite Connection::prepare(text) as a single statement: Ok(stmt) with stmt.readonly() => ReadOnly; Ok(stmt) with !stmt.readonly() => Mutating; Err(rusqlite::Error::MultipleStatement) => MultipleStatements; empty or Err(_) => NotSql.
         - Single typed query-request resolver shared by CLI (src/cli/dispatch_code.rs) and MCP (src/mcp/tools/code_tools.rs): explicit operation=="sql" or sql.is_some() selects QueryMode::Sql (executing conn.prepare directly so schema/syntax errors return sql_schema_hint and never fall back to Named; conflicting operation+sql or sql+different selector fail closed identically on CLI and MCP). Implicit bare text (no explicit sql, operation!="sql") asks CodeMapReader::classify_sql: ReadOnly with no conflicting selector => QueryMode::Sql; ReadOnly with conflicting selector => fail closed identically on CLI and MCP; Mutating / MultipleStatements => fail closed; NotSql => QueryMode::Named.
         - analyze_summary_paged takes explicit allow_sql (true only when no explicit mode is set; false for CLI --mode summary and MCP mode: Some(...)) and uses the same SQLite classify_sql owner so query analyze --mode summary never executes SQL.
         - Remove keyword sniffing from src/mcp/tools/state_tools.rs::operation_kind (pre-DB dispatch only treats explicit operation=="sql" or sql arg as Sql; code_map_query / code_map_analyze set final OperationKind from the resolved QueryMode once the reader is open).
         - Regression seam: CLI + MCP parity matrix proving explicit SQL, comment-prefixed SQL, named ops, legacy bare readonly SQL, mutating/multi-statement rejection, conflicting selector/sql errors matching across CLI and MCP, and analyze --mode summary refusing SQL.

      2. Structured Linker Provenance (#1675-2):
         - Promote owned RuleProvenance { pub pack: String, pub rule: String } (with Display for backward-compatible "; rule:pack:rule" prose) into crates/acdd-index/src/models/types.rs (re-exported by syntax.rs).
         - Add #[serde(default, skip_serializing_if = "Option::is_none")] pub provenance: Option<RuleProvenance> to Edge and Coverage (models/types.rs) and CompactEdge and CompactCoverage (models/compact_graph.rs), with push_edge_with_provenance / push_coverage_with_provenance on CompactGraph. Wire all 7 linker producer modules (html/{expression_registry,reference_phase,templates}.rs, resolution/value_flow_phase/candidates.rs, semantic_context/components.rs, typescript/profile_linker.rs, vue/resolution.rs) to pass structured Option<RuleProvenance> while preserving existing evidence prose compatibility.
         - Persist structured provenance in existing interned coverage_evidence table (crates/acdd-index/src/db/schema.rs): add rule_pack TEXT NOT NULL DEFAULT "" and rule_id TEXT NOT NULL DEFAULT "" with UNIQUE(evidence, rule_pack, rule_id) — zero schema changes to edges, edge_occurrences, resolution_coverage, or coverage_owner_language, and full compatibility with existing INSERT INTO coverage_evidence(evidence_id, evidence) fixtures. Update db/writer/{dictionary,batch,graph_persistence}.rs and db/commitments/{domain_leaves,coverage_leaves}.rs to intern/commit (evidence, rule_pack, rule_id). Bump INDEX_SEMANTICS_VERSION 19->20 so local code.db rebuilds cleanly.
         - Update persisted read projections (db/reader/{inspect,search}.rs, db/symbols/inspect.rs, traversal edge/coverage projections) to read rule_pack/rule_id directly from coverage_evidence and emit structured fields when non-empty without parsing evidence prose.
         - Regression seam: Persisted linker + index test proving rule_pack and rule_id survive reworded evidence prose (without "; rule:...") through Edge/Coverage, coverage_evidence, and CodeMapReader projections.

      3. Declared Workflow Capability (#1675-3):
         - Delete SPEC_PLANNING_PROOF heuristic in crates/acdd-state/src/usecases/commands/start.rs.
         - Add closed enum GoalScopePolicy { #[default] Explicit, SpecPlanning } (#[serde(rename_all = "snake_case")]) in crates/acdd-state/src/workflow/schema/mod.rs; add #[serde(default)] pub goal_scope: Option<GoalScopePolicy> to WorkflowDef and #[serde(default)] pub goal_scope: GoalScopePolicy to ResolvedWorkflow; propagate override in crates/acdd-state/src/workflow/resolve.rs; check resolved.goal_scope == GoalScopePolicy::SpecPlanning in start.rs.
         - Declare goal_scope: spec_planning in skills/acdd/references/acdd-workflow-examples/spec_planning.yaml (admitted via extend-scope; zero edits to protected .acdd/workflows/**).
         - Regression seam: Extend goal_scope_follows_declared_spec_plan_capability_not_workflow_filename in crates/acdd-state/tests/state_integration/usecases_e2e.rs to prove (a) renamed workflow with goal_scope: spec_planning derives scope, (b) spec_planning.yaml without goal_scope does not, and (c) unrelated proof named spec_plan without goal_scope does not.

      4. Ambiguous Nested Swarm Fallback (#1675-4 — mandatory bug):
         - In crates/acdd-state/src/machine/tree.rs::collect_swarm_path_matches, always recurse into &sw.gates even after a direct find_root_gate_def match so an outer swarm match + nested swarm match collects both candidates and fails closed with ErrorCode::WorkflowSchemaInvalid. Preserve unambiguous resolution via recorded ancestry.
         - Regression seam: Call resolve_gate_def_in_snapshot directly (place new cases in crates/acdd-state/tests/state_integration/ to avoid inline prod-LOC bloat) proving unambiguous ancestry, ambiguous sibling swarms, and ambiguous nested swarm behind a direct outer match all return WorkflowSchemaInvalid on ambiguity.

      5. Spec Parser Canonical Markdown Heading Classification (#1675-5 — mandatory bug):
         - Add pub fn parse_atx_heading(line: &str) -> Option<(u8, &str)> in crates/acdd-core/src/markdown.rs (shared by heading_level) and pass the original un-trimmed line through it in crates/acdd-spec/src/spec/parse.rs::parse_item_heading_candidate (requiring level == 3), rejecting 4-space-indented Markdown code blocks ("    ### task: example").
         - Regression seam: Shared fence+heading matrix in tests/core/markdown_structure.rs covering both acdd_spec::parse_spec and acdd_state::git_ops::commit::process_markdown_links, including 4-space-indented "    ### task: example" followed by a YAML fence (must not parse as a task).

      6. Complete Duplicate Thresholds & 0% Boundary (#1675-6 — mandatory bug):
         - Add OptionKind::Percent(usize) accepting 0..=100 in crates/acdd-core/src/lint/settings.rs for duplicate similarity percentages (accepts 0%, rejects <0 and >100; min_lines rejects 0).
         - In crates/acdd-index/src/db/lint/duplicates/similarity.rs, eliminate the hardcoded 40% overlap (line 653) and 60% length-ratio (line 672) gates that overrode lower configured thresholds; bound candidate prefiltering soundly by the active configured min_ratio = similar_ratio.min(hint_ratio) so configured thresholds govern the live decision across 0..=100.
         - Regression seam: Update tests/core/typed_signals.rs to accept 0% and reject >100/<0/min_lines=0, plus a persisted duplicate lint test proving changing min_lines and min_similar_percent in .acdd/lint/zones.yaml changes live emitted findings.

      7. Required Error-Path & Message-Rewording Regression Verification (#1675-7 — mandatory):
         - Add narrow real-seam regression tests in external tests/ binaries (0 prod LOC) for: (a) queries.rs::build_show_context_preview error propagation, (b) MCP plugin dispatch message-rewording invariance (PluginDisabled vs PluginNotRegistered + control), (c) roadmap discovery confinement message-rewording invariance, (d) cache.rs::generation_lock timeout message-rewording invariance + non-timeout control, and (e) production graph-budget producer (OperationInterrupted / RowBudgetExceeded) message-rewording invariance.
    - '{"approved_max_net_loc":380,"reason":"Rearchitect resolution of #1675 + owner decision #1676 starts from +267 net prod LOC. Line-item delta: (1) QueryMode SQLite prepare()+readonly() replacing hand-rolled SQL lexer/sniffer (~-40 LOC), (2) structured RuleProvenance on Edge/CompactEdge/Coverage/CompactCoverage + coverage_evidence(rule_pack, rule_id) + reader projection (~+85 LOC), (3) GoalScopePolicy on WorkflowDef/ResolvedWorkflow + start.rs + spec_planning.yaml (~+20 LOC), (4) nested swarm fallback fix in tree.rs (~-1 LOC), (5) parse_atx_heading in markdown.rs + spec/parse.rs (~+5 LOC), (6) OptionKind::Percent + sound prefilter in similarity.rs (~+15 LOC), (7) all new regression tests in external tests/ binaries (0 prod LOC). Projected final net prod LOC ~351 <= 380 (well below 2x blueprint budget 560)."}'
    - 'Scope clarification for #1677 item 3: skills/ is outside AR-008 spec owners roots, so do NOT edit skills/acdd/references/acdd-workflow-examples/spec_planning.yaml in this task (update that template during the pre-handoff docs/skills scan). Document goal_scope: spec_planning in docs/reference/workflows.md (already admitted under docs/reference/).'
    - 'Owner override of #1677 item 2 (provenance): keep it simple. Typed RuleProvenance value rendered by one formatter only. NO new DB columns/tables, NO INDEX_SEMANTICS_VERSION bump, NO Merkle commitment changes, NO read-boundary projection — nothing reads it. All other #1677-#1679 items stand.'
    - 'Owner polish item: add to task.rearchitect criteria in crates/acdd-state/src/workflow/embedded/code.yaml: "Treat reviewer architecture suggestions as optional: keep only real defects. Cut persistence, schema/version bumps, new fields and projections that no production consumer reads."'
    - 'Owner polish item: add goal_scope: spec_planning to the skills spec_planning.yaml workflow template (W3 moved the capability from the proof name to WorkflowDef.goal_scope; copies of the template otherwise lose derived scope).'
    - 'Owner approval: polish may edit protected crates/acdd-index/Cargo.toml solely to remove the unused walkdir dependency (and the matching Cargo.lock change).'
    - 'Owner clarification of #1676 vs finding #1685: #1685 is struck, not a defect. SQL mode = SQLite prepares exactly one statement, readonly() is true AND it prepares as a subquery. The subquery check stays: sqlite3_stmt_readonly() is also true for ATTACH/DETACH/BEGIN and connection-state PRAGMAs, so readonly() alone would let ATTACH open arbitrary files (path confinement escape). PRAGMA/EXPLAIN were never accepted (old mode required SELECT/WITH) and are not added. Builder: keep the candidate code; only make sure a CLI+MCP regression test proves ATTACH, BEGIN and PRAGMA fail closed, then verify and resubmit.'
    - '{"triage_of":"#1687","supervisor":"neon-super-ar008-w3","task":"task:typed-signals-and-structured-evidence","budget_note":"Approved max_net_loc=380 (#1678) stands (~+3 prod LOC; new tests in external tests/ binaries).","closed_list":[{"id":"#1687-1","classification":"A","path":"src/state_bridge/mod.rs","title":"Validate analyze options before implicit SQL dispatch","fix_direction":"Move the existing input.include_cycles, input.to, and input.base anyhow::ensure! guards in dispatch_analyze ahead of the if input.mode.is_none() && parses_as_sql(reader, input.target) early return (0 net prod LOC). Keep bare SQL success and owner decision #1686 intact.","regression_seam":"Extend the CLI/MCP query-mode parity matrix in external tests/ to assert implicit SQL combined with --to/to or --base/base fails closed identically on CLI and MCP while bare SQL continues to succeed."},{"id":"#1687-2","classification":"A","path":"crates/acdd-index/src/db/lint/duplicates/similarity.rs","title":"Use sound upper bound accounting for capped (>64) posting lists in duplicate prefilter","fix_direction":"In collect_symbol_duplicates_with_live, count statements in rep_stmts whose stmt_index posting list exceeded 64 (skipped_common) and prune overlap_counts with (shared + skipped_common) as f64 >= min_ratio * max_len as f64 (~+3 prod LOC). Both lcs/max_len and statement jaccard are upper-bounded by (shared + skipped_common) / max_len for discovered pairs.","regression_seam":"Extend the persisted .acdd/lint/zones.yaml duplicate matrix in external tests/ with a qualifying (>=70%) pair sharing statements across >64 other functions, asserting duplicates.similar remains reported when only the hint threshold changes from 40% to 45%."}],"struck":[],"scope_rule":"CLOSED list of 2 real defects only. Do not touch unrelated code or revisit settled decisions (#1676-#1680, #1686)."}'
    - 'Polish closed list (coordinator): (1) cargo fmt across the workspace (#1694 plus edit_pulse/signatures.rs and tests/core/ast_contracts.rs drift). (2) CHANGELOG [Unreleased] entries for all six AR-008 tasks (file roles + INDEX_SEMANTICS_VERSION 19, walk policy/gitignore, symbol identity/selectors/visibility, live overlay + seam reachability, cross-module rust macros, typed signals/QueryMode via SQLite/goal_scope/markdown/duplicate thresholds). (3) Fix failing tests: tests/mcp ast_and_search::mcp_search_ast_boundaries, tests/acdd live_edit_cli_and_context::opt_in_code_edit_pulse_surfaces_memory_overlap_omits_when_clean_and_preserves_mcp_cap, and heuristic_language_hardcode_live_lint_matrix under --all-features (lang-php) — fix the root cause, do not weaken assertions. (4) Remove unused walkdir from crates/acdd-index/Cargo.toml + Cargo.lock (owner-approved). (5) task.rearchitect criterion in crates/acdd-state/src/workflow/embedded/code.yaml (owner item). (6) goal_scope: spec_planning in the skills spec_planning.yaml template (owner item). Extend scope as needed for (4)-(6).'
    deferred_findings:
    - |-
      Deferred (C) notes from arch_review Round 1:
      - pipeline/shared.rs:29 passes "" to dependencies.test_context_paths(""); in monorepos with nested workspace framework manifests, collecting across all discovered workspaces or per-file workspace would be cleaner.
      - CHANGELOG.md is outside task:file-roles-and-test-spans admitted scope and should be updated during milestone polish / pre-handoff documentation scan to record the observable file-role classification changes per AR-008 spec.
      - dead_tails/graph.rs:639-651 builds path_test_spans in memory from already-loaded DeadTailsNode rows and calls shared is_test_line; acceptable optimization avoiding a duplicate nodes table scan.
      - Verified passing: dead_tails split along domain seams (mod.rs 158, types.rs 50, graph.rs 817, reachability.rs 168), crate DAG intact (zero protected-path edits), zero lint/duplicate/dead_tail violations on scope, and net prod LOC within the approved 450 budget.
    - '{"owner":"file-roles-and-test-spans","item":"The guide/inputs sql_schema strings omit files.file_role although the query schema diagnostic and reference document list it. This is a documentation/diagnostic polish item; SQL reads the field successfully. is_rust_sibling_target_path legitimately models exact Cargo target layout (including examples, src/bin, src/main.rs) for implicit self-library imports, so its unchanged behavior needs no remediation."}'
    - |-
      Deferred (C) residual risks & verified closures from arch_review Round 2:
      - [C] crates/acdd-index/src/linker/resolution/documentation.rs:148 uses default classify_path(path).is_archive() (default docs root); custom non-docs/ archive roots may still emit Documents/ReferencesDoc edges at link time, though all SQL read/lint queries already filter by persisted files.file_role via not_archived_sql. Deferred because threading FileRole/Adapter into link_graph is out of proportion for this wave.
      - [C] crates/acdd-index/src/languages/python/mod.rs:512 and crates/acdd-index/src/languages/typescript/mod.rs:558 gate LanguageProfile::test_role on default classify_path(path).is_test(). Aligned with #1572 scope and LS-006 language-facts ownership; note that a file_roles.production override on a Python/TS file under a test-named directory would still receive TestRole::TestHelper and nodes.is_test=1 until LS-006 threads FileRole into language facts.
      - [C] Proof-less gate fallback in crates/acdd-state/src/usecases/submit/freshness.rs:173-180: inspect_submit_preflight returns Ok(None) when needs_trace is false, so enforce_blueprint_max_net_loc falls back to classify_path with no inline test exclusion. Acceptable because real build gates declare checks/proof, and the fallback is explicit, conservative, and preserves Phase 2/Phase 3 repo.lock separation.
      - Verified closed per #1572/#1573: persisted files.file_role + nodes.is_test parity across ingest/seal and all DB consumers; minimal BudgetSpansProvider port in acdd-core::ports (ADR 0001 DAG, INV-STATE-NO-INDEX, INV-STATE-PURE-MACHINE intact, code.test_spans lens deleted, computed outside repo.lock); acdd.yaml file_roles section (minimal, deny_unknown_fields, in policy digest, documented); Archive restricted to documentation roots via ASCII case-insensitive has_archive_segment; registry.rs Cargo target layout retained with justification; CHANGELOG.md updated; net LOC ~479/516 within 620 budget; 0 lint errors, 0 duplicates, 0 dead_tails.
    - '{"owner":"file-roles-and-test-spans","classification":"C","items":["Carry #1571 forward for guide/inputs SQL schema display. The SQL query and MCP reference already expose files.file_role.","Cargo sibling-target detection is closed under #1572 item 4(d). Its exact Cargo layout remains purpose-specific.","Go has no extractor in the supplied binary. The a_test.go test-role convention passed in the classifier matrix."]}'
    - 'Supervisor Round-2 struck (C) items for task:file-roles-and-test-spans: (1) Proof-less (proof: none) gate fallback in crates/acdd-state/src/usecases/submit/freshness.rs skipping BudgetTestFacts — real build gates declare proof/checks and conservative classify_path fallback preserves Phase 2/Phase 3 repo.lock separation; (2) guide/inputs sql_schema display string omitting files.file_role (carried from #1571/#1576) — cosmetic diagnostic polish only.'
    - |-
      Deferred (C) notes & verified closures from arch_review Round 3:
      - [C] crates/acdd-index/src/linker/resolution/documentation.rs:149 reads details["archived"] == true stamped at ingest from file.role.is_archive() (pipeline/shared.rs:188). Assessed as acceptable single-source design (not a second classifier; same derivation pattern as files.is_test / nodes.is_test, avoiding over-engineering FactsLookup/LinkStore). Extracting a NodeDetailKey constant is cosmetic/deferred.
      - [C] crates/acdd-index/src/db/lint/edit_pulse/mod.rs:49 (compute_test_scope) still calls classify_path(rel).is_test() on live files; outside closed acceptance list, deferred.
      - Verified closed in Round 3: A1 (source_test_spans uses FileRole::Production), A2 (FileContext.file_role + LanguageProfile::test_role drops _path + classification before extraction via BuildCandidate::into_entry(digest, role)), A3 (scope_is_test shared by file/symbol duplicates), A4 (linker, edit_pulse, analyze/common, reader/diagnostics, cycles), FileRoleConfig::from_adapter single builder, B1 (-c diff.noprefix=false), B2 (env parameter on read_git_blobs_at_paths_batch + thin git_blobs_at_paths in acdd-state, git_blob_utf8 deleted, ADR 0001 & INV-STATE-* intact). Hygiene: 0 lint errors (code.lint passed), 0 duplicates, 0 dead_tails/phantom_tested/dangling_calls; net prod LOC +616 <= 620.
    - |-
      Deferred (C) notes from arch_review Round 1 (task:walk-policy-and-registries):
      - hygiene/dead_tails/graph.rs:376 and hygiene/unused_public_api/mod.rs:674 still call DependencyRegistry::collect directly during acdd lint --categories all (they also serve standalone dead_tails queries); sharing LintIndexData::dependency_registry into the dead_tails family is a follow-up optimization (W1 spec/blueprint scoped sharing to syntax and arch rule families, which is verified passing via std::ptr::eq).
      - ARCH-READ-DIR-WALK-SINGLE-OWNER in .acdd/lint/rules.yaml matches stack-driven while-let-pop loops containing read_dir and does not catch self-recursive fn walk(...) helpers calling read_dir; acceptable given ast-grep constraints to avoid false positives on single-directory read_dir helpers.
      - Verified passing: extended should_skip_walk_dir (no new WalkSkipPolicy struct), acdd-spec/acdd-state read_dir exclusions justified by ADR 0001 crate DAG, WORKSPACE_MANIFEST_NAMES parity-tested against MANIFEST_PARSERS (preserving INV-CORE-LEAF), LanguageProfile::extensions() in selectors.rs/docs.rs, ACDD_CONFIG_FILE sweep (0 remaining prod literals), WorkspaceServices routing of code_tools.rs & guide.rs + unified code_db_path() + nested-worktree regression + modularity.md exclusion removal, single DependencyRegistry across syntax and arch families, 0 lint/duplicate/dead_tail issues, and net prod LOC 56 <= 220.
    - |-
      Deferred (C) notes from arch_review Round 2 (task:walk-policy-and-registries):
      - Item 3 (skips_entry glob pruning applied to indexing scans): Acceptable and desirable — unifying acdd.yaml ignore path-glob pruning in skips_entry aligns docs_check and scanner/walk.rs under one policy with a zero-allocation fast path when no glob metacharacters are present. Follow-up note: crates/acdd-index/src/scanner/walk.rs::is_rel_path_ignored (used for incremental single-path checks) still matches active.ignored_names by path component name only, not workspace-relative path globs; bringing is_rel_path_ignored into glob parity is a clean follow-up.
      - Verified passing in Round 2: WalkOptions max_depth only (no ignore-file toggle), walkdir removed from src/state_bridge/common.rs, ARCH-WALKDIR-SINGLE-OWNER narrowed to scanner/**, INV-CANONICAL-WALK-OWNER updated in docs/architecture/modularity.md; acdd_core::git::collect_gitignored_paths sharing list_ignored_untracked with collect_gitignored_untracked_files and called once per walk in acdd-spec/discovery.rs and acdd-state/workflow/validate/refs.rs (INV-GIT-SINGLE-OWNER, ADR 0001 DAG, zero Cargo.toml changes); try_workspace_files_ignoring + docs_check error propagation and glob pruning; 0 lint errors (100 rules), 0 duplicates, 0 dead_tails, net prod LOC +113 Rust (+157 with rules.yaml) <= 220 budget.
    - 'Round 2 category C. The existing retrospective matrix already verifies same-checkout resolution, linked primary Git-ignored fallback and evidence validation inside a managed worktree. Another linked-worktree test is optional. Direct self-recursive read_dir lint remains deferred to AR-010 per #1598. The approved Git ls-files --others helper has a different tracked-file boundary from ignore::Walk: an already tracked file later matched by .gitignore remained visible to spec and workflow validation while scan excluded it. The approved item 2 fixture targets untracked files. Configured path globs were also still treated as names in spec and workflow validation while the index now honors them; host path-glob admission is covered in #1601. Record wider parity policy separately if needed.'
    - '{"owner":"host-live-overlay-and-seam-reachability","note":"Consider constructing SymbolSelector once per request when moving the seam walk. The current path-qualified live candidate loop and both reachability branches construct it per candidate or edge. This is a non-blocking allocation concern."}'
    - 'Round-2 arch_review [C - DEFERRED] notes (non-blocking): (1) Document new canonical owners (NodeId, SymbolSelector, NodeDetailFlags::is_public via compact_node_details, edit_pulse::signatures::changed_public_signatures) in docs/architecture/modularity.md and crates/acdd-index/AGENTS.md / src/AGENTS.md during pre-handoff docs pass. (2) Optional polish: crates/acdd-index/src/db/lint/catalog/rules.rs::node_matches_symbols suffix branch could reuse SymbolSelector, and src/state_bridge/code_domain/context.rs::provide_external_callers ranking hint could optionally share overload-aware signature diffing when touched in Wave 2b.'
    - '{"owner":"host-live-overlay-and-seam-reachability","notes":["Retain #1627 for hoisting selector construction from live per-edge/per-candidate loops during the overlay work.","The existing code.external_callers report in context.rs uses the shared callable predicate and normalization but still has its own qualname-level signature_changed flag. Baseline-last/current-first overload selection can mark an unchanged overload set as changed. The admitted W2 parity seam is edit pulse plus code.signature_scope. Evaluate the reporting flag during the host snapshot follow-up, keeping SQL table caller behavior in view.","Reader suffix fallback, path-qualified and imported branches carry ID/path/import dispatch and ''#'' compatibility. The exact-reader probes agreed for dotted/Rust-qualified selectors, case, literal wildcard spellings and bounded tails. Shared-predicate consolidation of those branches is deferred absent a reproduced divergence in this slice."]}'
    - |-
      Deferred items struck under PROPORTIONALITY GATE from impl_review #1631 (Round 3 — task:symbol-identity-visibility-and-selectors):
      1. [C - DEFERRED] NodeId::parse wire-format redesign for Unix-only directory segments containing :{digits}: (e.g. captures/2025-04-30T12:34:56/...): colons in directory names are illegal on Windows and rare on Unix; live preview and traversal symptoms are fixed cheaply in Round 3 by projecting stored row columns instead of re-parsing IDs.
      2. [C - DEFERRED] Java private interface method with a zero-space inline block comment separating modifier tokens (private/* legal comment */static void helper()) in crates/acdd-index/src/languages/java.rs: synthetic formatting edge case; future cleanup can inspect child syntax tokens of modifiers instead of split_whitespace().
    - 'Deferred items struck under Proportionality Gate during #1634 triage (Round 4): (1) Cross-TU C++ header/source class-declaration lookup and semantic typedef/using equivalence in overload parameter matching (same-TU normalized parameter_list + conservative mixed-access fallback suffices for #1634-1); (2) Multiple distinct overloads declared on the exact same physical source line in edit-pulse signature diff; (3) Pre-existing #1628 language-hardcode failure outside this task.'
    - |-
      Deferred items struck under Proportionality Gate during #1639 triage (Round 5 — task:symbol-identity-visibility-and-selectors):
      1. [C - DEFERRED to LS-006 language-facts] Relative C++ class qualifier resolving to a same-named class in a different namespace (`lexical_namespace.cpp`, #1639-1b): resolving relative vs globally-qualified (`::`) out-of-line names across enclosing namespaces, reopened/inline namespaces, and `using` directives is genuinely C++ language-semantic name-lookup depth outside single-file AST extraction (`ARCH-L2-EXTRACTOR-NO-LINKER-RESOLUTION`) and belongs to LS-006 language-facts work.
      2. [C - STRUCK / OUT OF SCOPE] Exotic C++ member qualifiers beyond trailing `const` (`volatile`, `&`/`&&` ref-qualifiers, `noexcept`, trailing return types) in same-TU overload disambiguation: conservative tie folding in `declared_member_is_public` already prevents false-positive `public_root` without implementing a full C++ signature comparator.
    - 'Round-1 arch_review [C - DEFERRED] non-blocking polish notes (candidate 28e7296a9536ebe66b72026b5600ff1810b9647a): (1) crates/acdd-index/src/db/traversal/seam.rs:154 (Walk::step): hoist Option<SymbolSelector> onto Walk once per request instead of constructing SymbolSelector::new(sym) per edge step (carries #1627). (2) src/state_bridge/code_domain/context.rs:243-283 (scoped_code_snapshot): on cache miss, files are read once for live_digests via overlay.read(rel) and a second time via overlay.load(rel); could reuse the already-read LiveSource. (3) crates/acdd-index/src/db/source.rs:336 (LiveSourceOverlay::is_file): emits a single non-blocking warn (arch.design_depth.pass_through); could also check check_sensitive_path_with_case to match read/load sensitive-path policy.'
    - 'C / compact formatting follow-up, outside the blocking catalog. Two macro_rules! definitions on one physical line compile. persist_definition matches the first Macro node by line, so the second template can overwrite the first node''s detail. The independent multi fixture shows emit''s template attached to first. Match the definition owner if this case is taken up. Kept separate from #1653.'
    - 'C-level deferred notes from arch_review (non-blocking): (1) crates/acdd-index/src/models/details.rs::is_macro_use_module uses .to_string().contains("\"#[macro_use]\"") which allocates and triggers arch.language_hardcode warn; checking .as_array().is_some_and(|a| a.iter().any(|v| v.as_str() == Some("#[macro_use]"))) avoids allocation. (2) persist_definition re-parses parse_macro_definition even though prepare already populated FILE_MACRO_TEMPLATES.'
    - |-
      Deferred (C) items struck under PROPORTIONALITY GATE for task:cross-module-rust-macro-projection (Round 1 impl_review #1653/#1655 and arch_review #1659):
      1. [C - DEFERRED] #1653-2b Aliased macro imports (`use crate::emit as generate; generate!(Widget)`): missed projection is fail-closed (no false facts); supporting alias remapping safely without introducing foreign-import false positives belongs to full Rust name resolution (LS-006/W3), not an ad-hoc pre-link matcher.
      2. [C - DEFERRED] #1653-2c Forwarding macro re-exports (`pub(crate) use inner::emit;` -> `crate::emit!(Widget)`): missed projection is fail-closed (no false facts); multi-hop re-export chasing is an unbounded name-resolution engine outside AR-008 proportionality.
      3. [C - DEFERRED] #1653-3b Spaced `#[ macro_use ]` attribute spelling: verified `crates/acdd-index/src/languages/rust/mod.rs:1191-1194` stores raw unnormalized attribute text in `decorators`; exotic whitespace formatting inside `#[...]` is struck as C.
      4. [C - DEFERRED] #1655 Two `macro_rules!` definitions on a single physical line: already non-blocking C in impl_review.
      5. [C - DEFERRED] #1659 Non-blocking arch_review polish (`is_macro_use_module` allocation / `arch.language_hardcode` warn; `persist_definition` re-parsing `parse_macro_definition`).
    - '{"candidate_tree":"0baad39bf6719ffc81c380cc3b3e88680a0109b8","items":[{"path":"CHANGELOG.md","message":"Carry forward the prior review''s documentation note from #1697. The changelog calls the NodeId collision component `:col{n}`; the implementation emits a numeric column between the line and symbol name (`{prefix}:{path}:{line}:{column}:{name}`). Reconcile that wording in the documentation scan."},{"path":"TESTS.md","message":"The accepted run_tests revision 4 passed and reported tests/acdd at 21.55 s on Linux and 30.08 s on macOS versus the 15 s guidance. The focused changed docs-lens test took 0.02 s. The repository suite was run in parallel across platforms; available evidence does not isolate an AR-008 runtime regression."}]}'
  metrics_summary:
    decisions_count: 32
    deferred_findings_count: 20
    failed_traces: 7
    passed_traces: 81
    task_receipts_count: 6
    tasks_cancelled: 0
    tasks_completed: 6
    tasks_total: 6
    total_claims: 97
    total_review_cycles: 3
    total_traces: 90
---

# AR-008: Canonical file roles, symbol identity, and shared classifiers

Several conventions are implemented more than once, and the copies disagree. A read-only survey of `dev` after `LS-005` wave 2 found:

| Concept | Implementations | Observable divergence |
|---|---|---|
| Is this path test code? | 4 hardcoded (`models/types.rs` `is_test`, `db/traversal/cycles.rs` `is_test_context_path`, `acdd-state` `submit/budget.rs` `is_test_path`, Rust target layout in `dependency_registry/registry.rs`) plus framework `test_context_paths`, which only `dead_tails` honours | `src/foo_test.rs` is test for the submit budget but production in the index; `web/test/x.ts` is production for `unused_public_api`, `dead_tails`, and `duplicates` while `nodes.is_test=1`; any `test/` directory marks production code as test |
| Lines inside test code | 3 (`load_test_line_spans`, `edit_pulse` `is_test_line`, `dead_tails` `path_test_nodes`) | different spans per lint |
| Archive path | 1 shared function plus 5 inline copies plus 2 in core config | a real `src/archive/` module is skipped by lint, cycles, and docs |
| Generated file / documentation file | path heuristics only (`is_generated_path`, `is_doc_path`) | `requirements.txt` counts as documentation; a hand-written `config.gen.ts` is excluded |
| Skip directories during walks | configured `DEFAULT_IGNORED_NAMES` plus 3 hardcoded lists; `walkdir` and `read_dir` walkers outside `scanner` | user `ignore` is not honoured by the docs walk and workflow reference validation |
| Is this symbol public? | 4 meanings (`is_public_by_language_default`, `NodeDetailFlags.is_public`, SQL `json_extract`, exports-set logic in two copies) | a Go or Java method without the flag is public for `must_implement` and `edit_pulse` but private for `dead_tails` and boundary analysis |
| Public-signature diff | 2 (host `signature_scope.rs`, index `edit_pulse/signatures.rs`) | different public and test filters |
| Symbol selector matching | SQL `LIKE '%'||dotted` vs dot-bounded host matchers, mixed in one seam flow | `foo.bar` matches `xfoo.bar`; `_` acts as a wildcard |
| Node id format | built in 5 places, parsed with `rsplit(':')` | colliding and anonymous ids render as a column number |
| Error classification | `contains(...)` on rendered messages in 10 places | rewording a message silently changes routing; one branch matches a string nobody produces |
| Lists of tools, rule ids, manifest file names, extensions | repeated outside `BUILTIN_MCP_TOOLS`, the rule catalog, `MANIFEST_PARSERS`, `LanguageProfile::extensions()`, `ACDD_CONFIG_FILE` | retired tools match a prefix; PHP/Ruby repos fail root detection |

The fix gives each concept one owner and makes the copies call it. The tool and rule-id lists in the last row belong to [AR-010](../AR-010-lint-crate-and-subsystem-registry.md), which runs in the next release wave after `v0.9.1` remediation. Language-specific knowledge in shared code (type-name syntax, `::` paths, attributes, node kinds) belongs to [LS-006](../LS-006-language-facts-layer-and-tier2-parity.md); this milestone keeps conventions that are not tied to one programming language, and any language-specific defaults it needs (for example generated-file suffixes) are declared as configuration that LS-006 later moves into language profiles.

Non-goals: no new languages, no new CLI/MCP tools, and no change to rule semantics other than the corrected classifications. Changed outputs (corrected test roles, selector matching, public-symbol sets) are recorded in `CHANGELOG.md`.

## Tasks in this milestone

### task: file-roles-and-test-spans

```yaml
task_ref: file-roles-and-test-spans
target: Introduce one file-role classifier in acdd-core (test, bench, archive, generated, documentation; one case policy; configured framework test_context_paths, ignore, documentation roots, and generated-file patterns as inputs), persist the role at ingest, route every lint, analysis, reader, acdd-state budget, and host consumer to the persisted role or the classifier, replace the three test-line span computations with one provider, and delete the replaced classifiers and inline archive checks
scope:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-state/src/
- crates/acdd-state/tests/
- CHANGELOG.md
- src/state_bridge/
- .acdd/lint/
- tests/
- docs/architecture/
- docs/reference/
- crates/acdd-core/AGENTS.md
- crates/acdd-index/AGENTS.md
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-008-canonical-fil-20261213212925-2027813-1
  node_cursor: root:file-roles-and-test-spans.deliver
  gate_id: deliver
  worker_id: codex-deliver-ar008-w0
  claim_revision: 1
  contract_revision: 1
  candidate_tree: e7f3096b786a23787c37095edf479c80cb6684ce
  committed_oid: ca9050ce04b12b77d3bb3b1d03889ed3455ba1f7
  accepted_at: 2026-12-14T00:52:38.004Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~450` net prod LOC (expected near zero or negative after deleting the copies). The code map is a rebuildable cache: a persisted role column bumps the index semantics version instead of migrating. Host test-role consumers adopt the closed `acdd-core` test-role vocabulary that `LN-005` introduces: the `test_role == "test_case"` string comparison in `src/state_bridge/code_domain/context.rs` reads the typed role instead (LN-005 blackboard #1311 G5). Edge case from LN-005 blackboard #1352: the `acdd-state` budget filter (`usecases/submit/budget.rs` `is_test_path`) and `src/state_bridge/code_domain/review_signals.rs` classify any `*_tests.rs` as test code, so production modules with that suffix escape `max_net_loc`; both must use the shared role, and a production file with a test-like name counts as production (`.acdd/lint/rules.yaml` carries an interim `ARCH-NO-PROD-SUFFIX-TESTS-RS` guard from RETRO-008 until this task lands). The same budget gate also counts inline `#[cfg(test)]` modules inside production files as production lines (LN-005 blackboard #1458: 90 test lines counted in W6), so `max_net_loc` must use the shared test-span provider this task introduces.

### task: walk-policy-and-registries

```yaml
task_ref: walk-policy-and-registries
target: 'Apply one skip policy (configured ignore plus .gitignore) to every filesystem walk, route host, acdd-spec, and acdd-state walkers to the canonical walk owners, extend the canonical-walk lint rules to walkdir and recursive read_dir walkers, and replace scattered lists with their registries: manifest file names from MANIFEST_PARSERS, source extensions from LanguageProfile::extensions(), and the acdd.yaml literal from ACDD_CONFIG_FILE'
scope:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- .acdd/lint/
- tests/
- docs/architecture/
- docs/reference/
depends_on:
- file-roles-and-test-spans
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-008-canonical-fil-20261213212925-2027813-1
  node_cursor: root:walk-policy-and-registries.deliver
  gate_id: deliver
  worker_id: codex-deliver-ar008-w1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: f0408c1e2477e3279f9086039569a26ffb44a47d
  committed_oid: 623526eff46ce7594054e83aee8cdff776a9a999
  accepted_at: 2026-12-14T03:00:04.875Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC. History: owner decision D-6 (2026-12-12, blackboard #1318) moved the registry clauses "tool groupings from `BUILTIN_MCP_TOOLS`" and "rule ids from one catalog owner reachable from `acdd-core`" to [AR-010](../AR-010-lint-crate-and-subsystem-registry.md) (`subsystem-registry` and `lint-subsystem-and-provider`), which owns the subsystem registry and the `acdd-lint` built-in rule declarations; this task keeps the walk policy, manifest file names, source extensions, and `ACDD_CONFIG_FILE`. Route the two remaining direct code-map openers through the `WorkspaceServices` owner (the MCP delta read in `src/mcp/tools/code_tools.rs` stops re-implementing the primary-worktree fallback, and `src/engine/guide.rs` takes its reader from its caller) and remove them from the `INV-WORKSPACE-SERVICES-SINGLE-OWNER` rule exclusions, give `open_or_rebuild_codemap` and `open_locked_codemap` one code-map resolution policy, and add a regression row for a worktree nested under the primary checkout in `worktree_code_db_candidate` (blackboard #1147, #1149). Collect the workspace dependency registry once per lint run and share it between the syntax and arch rule families instead of rebuilding it per family (LS-005 wave 6 arch review).

### task: symbol-identity-visibility-and-selectors

```yaml
task_ref: symbol-identity-visibility-and-selectors
target: Give node ids one build/parse type and stop formatters from parsing ids, give symbol selectors one escaped, segment-bounded matcher that produces both the SQL predicate and the in-memory predicate, make every language extractor write an explicit visibility read through one accessor (folding the exports-set logic into it), and keep one public-signature diff owner exposed to the host
scope:
- crates/acdd-index/src/
- src/state_bridge/
- src/format/
- .acdd/lint/
- tests/
- docs/architecture/
- docs/reference/
- crates/acdd-index/AGENTS.md
- src/AGENTS.md
depends_on:
- walk-policy-and-registries
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-008-canonical-fil-20261213212925-2027813-1
  node_cursor: root:symbol-identity-visibility-and-selectors.deliver
  gate_id: deliver
  worker_id: codex-deliver-ar008-w2
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 29f31ae73d91edb83b40ec1a3fce129b526f721d
  committed_oid: 427ea4011ed20454e4b1c77e8e987b43cd8df3dd
  accepted_at: 2026-12-14T05:31:29.591Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | **Budget**: `~260` net prod LOC. Narrowed to the self-contained node-id, symbol-selector, explicit-visibility, and public-signature-diff core; host live-overlay/seam-reachability and cross-module Rust `macro_rules!` projection are split into parallel Wave 2b follow-up tasks (`host-live-overlay-and-seam-reachability` and `cross-module-rust-macro-projection`).

### task: host-live-overlay-and-seam-reachability

```yaml
task_ref: host-live-overlay-and-seam-reachability
target: Add an index-owned verified-source live overlay (LiveSourceOverlay in crates/acdd-index/src/db/source.rs) and hybrid live-overlay plus DB seam reachability traversal owner (crates/acdd-index/src/db/traversal/seam.rs) sharing SEAM_EDGE_KINDS with CodeMapReader::seam_edges, and route host code_domain live worktree parsing and seam reachability through them while deleting load_live_facts and src/state_bridge/code_domain/seam/reachability.rs
scope:
- crates/acdd-index/src/db/
- src/state_bridge/code_domain/
- tests/acdd/
- src/AGENTS.md
depends_on:
- symbol-identity-visibility-and-selectors
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-008-canonical-fil-20261213212925-2027813-1
  node_cursor: root:host-live-overlay-and-seam-reachability.deliver
  gate_id: deliver
  worker_id: grok-deliver-ar008-overlay
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 8a356aed2d45899fb3e6b153f3c9d6f9641baaf8
  committed_oid: aa2b7fd14cf122821299341ae6c8eb8a01ba99d8
  accepted_at: 2026-12-14T06:57:12.112Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2b` | **Budget**: `~150` net prod LOC (honest estimate ~0..+80 net after deleting ~428 LOC of host reachability BFS and raw read/parse boilerplate). Preserves `ARCH-INDEX-DB-ISOLATION` (the `db/traversal/seam.rs` owner accepts the already-linked `&Graph` and `Option<&CodeMapReader>` without importing `crate::linker`) and `ARCH-HOST-SQLITE-CONFINED`. Disjoint in write scope from `cross-module-rust-macro-projection`.

### task: cross-module-rust-macro-projection

```yaml
task_ref: cross-module-rust-macro-projection
target: 'Split crates/acdd-index/src/languages/rust/macros.rs along domain seams into macros/{mod.rs,derives.rs,templates.rs}, persist parsed MacroTemplate metadata on macro nodes plus pending cross-module invocation payloads and #[macro_use] flags during per-file extraction (preserving ARCH-L2-EXTRACTOR-NO-LINKER-RESOLUTION), and add a crate-wide pre-link projection pass wired into cold and delta pipelines so macro_rules! items projected across modules (#[macro_export], #[macro_use], pub(crate) use re-exports) are persisted, deterministically hashed, and linked with their callers'
scope:
- crates/acdd-index/src/languages/rust/
- crates/acdd-index/src/models/details.rs
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/linker/rust/
- tests/languages/
- tests/core/
- crates/acdd-index/AGENTS.md
depends_on:
- symbol-identity-visibility-and-selectors
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-008-canonical-fil-20261213212925-2027813-1
  node_cursor: root:cross-module-rust-macro-projection.deliver
  gate_id: deliver
  worker_id: grok-deliver-ar008-macros
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 6ece44d9ab3270a2e3bee23a4d6bf9ae2116e140
  committed_oid: 91520cd4e768416cd0685e54148a5a1d8f0f08ec
  accepted_at: 2026-12-14T07:17:11.745Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2b` | **Budget**: `~320` net prod LOC (honest estimate ~250..270 net prod LOC). Resolves the LN-005 blackboard #1419 edge case: crate-wide `macro_rules!` templates are projected in a pre-link pass alongside `compose_route_includes` (in both `pipeline/cold.rs` and `pipeline/delta_hydration.rs`), reusing the shared template-projection helper so projected items/methods/variants get canonical `NodeId`s, deterministic commitment hashes (`INV-PERF-DETERMINISTIC-MERKLE-SEALING`), and normal linker caller edges without adding a linker node-insertion seam. Disjoint in write scope from `host-live-overlay-and-seam-reachability`.

### task: typed-signals-and-structured-evidence

```yaml
task_ref: typed-signals-and-structured-evidence
target: 'Replace every branch on rendered text with a typed signal: distinct error codes or typed variants for plugin disabled vs not registered, spec discovery confinement, SQLite constraint kinds, graph and row budget overruns, long-line reads, and lock timeouts; structured evidence fields for linker provenance instead of re-parsed evidence prose; an explicit query mode instead of SQL sniffing (one owner for CLI and MCP); a declared workflow capability instead of the spec_planning file-name check; one Markdown structure owner instead of hand-rolled fence and heading scanners; ambiguity failing closed instead of first-match swarm path fallback; and named, single-owner thresholds with the lint-firing ones (duplicate min_lines and similarity ratios) configurable in .acdd/lint/zones.yaml'
scope:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- .acdd/lint/
- tests/
- docs/reference/
- docs/architecture/
extended_scope:
- path: crates/acdd-state/tests/state_integration/usecases_e2e.rs
  reason: auto:lazy_scope
depends_on:
- host-live-overlay-and-seam-reachability
- cross-module-rust-macro-projection
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-008-canonical-fil-20261213212925-2027813-1
  node_cursor: root:typed-signals-and-structured-evidence.deliver
  gate_id: deliver
  worker_id: grok-deliver-ar008-w3
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 2242c2279448c5e9a41fca3c9efcb55d8d78edc3
  committed_oid: dcb4ad551e52da74d24d1843f285f81ad77ce8a9
  accepted_at: 2026-12-14T12:30:00.148Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `3` | **Budget**: `~450` net prod LOC. A new crate dependency for the Markdown owner touches protected `Cargo.toml` files and needs owner approval at blueprint time; prefer reusing the existing Markdown owner across the crate DAG.
