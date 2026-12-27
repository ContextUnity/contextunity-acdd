---
id: LN-008-clean-linter-architecture-and-engine-hardening
title: Clean linter architecture, caller-scoped allow policy, dominance, read-only isolation, and rule consolidation
spec: contract
status: completed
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
closure:
  status: completed
  closed_at: 2026-12-22T04:53:11.305Z
  target_base: dev
  target_base_commit: 7aca7e92c48e87f7d240b3d36530efa7d4d14529
  task_receipts:
    ast-combinator-v2-wildcard-fix-and-typestate-guards:
      run_id: LN-008-clean-linter--20261221231558-1423626-1
      node_cursor: root:ast-combinator-v2-wildcard-fix-and-typestate-guards.deliver
      gate_id: deliver
      worker_id: deliver-ln008-t3
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 03577ee93410f564234550c2fdf623fe9e5ea071
      committed_oid: 09bd02ee7c18f24903e1658be87e6bcb9c482054
      accepted_at: 2026-12-22T02:08:07.643Z
      need_proofs:
        ast-combinator-v2-wildcard-fix-and-typestate-guards.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/facade/deferred_tx.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/deferred_tx.rs:17 — new public callable `end`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/deferred_tx.rs:39 — new public callable `opened`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/deferred_tx.rs:44 — new public callable `idle`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/deferred_tx.rs:49 — new public callable `activate`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/deferred_tx.rs:60 — new public callable `deactivate`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/writer/delta.rs'' relates to ''crates/acdd-index/src/db/facade/overlay.rs'' (15 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/cold.rs'' relates to ''crates/acdd-index/src/pipeline/delta.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/mcp/freshness/incremental_freshness.rs'' relates to ''tests/incremental/directory_slice.rs'' (12 shared commits/callees)'
            execution_digest_salt: index_generation=c9852ce9c8d2f4f43d0aee5a8cb88702c868a04c213552dc3950a044ff6cb748;live_files_digest=aaaf3578225b4f6d94063b1fdc05444f32892b1dfaf8841f7194c7a3f3bb41d8
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LINT-CONTRACT-CRATE: `AstMatch` and `AstCombinator` v2 remain pure contract logic in `crates/acdd-lint` without `tree-sitter` or `rusqlite`.'
          verified: []
    builtin-perf-io-in-loop-and-weakened-assertion:
      run_id: LN-008-clean-linter--20261221231558-1423626-1
      node_cursor: root:builtin-perf-io-in-loop-and-weakened-assertion.deliver
      gate_id: deliver
      worker_id: deliver-ln008-t4
      claim_revision: 1
      contract_revision: 1
      candidate_tree: a3bf487d7225b9959fbc2253d0889cc5dbd0f3fc
      committed_oid: 928bc3f8ad3b225e3f5d15919c9af335306398aa
      accepted_at: 2026-12-22T03:33:10.553Z
      need_proofs:
        builtin-perf-io-in-loop-and-weakened-assertion.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/arch/perf_io.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/catalog/diff_integrity_examples.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/catalog/perf_examples.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/python-stdlib.toml:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/typescript/node-stdlib.toml:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''tests/query_context/live_edit_pulse/snapshot_and_fast_path.rs'' relates to ''tests/query_context/live_edit_pulse/arch_rules_and_signatures.rs'' (19 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax.rs'' relates to ''crates/acdd-index/src/db/lint/types/mod.rs'' (14 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/contracts.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
            execution_digest_salt: index_generation=fd8170bfe3e407fc0bc9f60ca5edd9668a9e07920d06f164728a7cb50a817d8f;live_files_digest=1cb917863e5fdcd0df44a15424a0a5d3825b1edaffca979b65365756f9cb5c50
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SHARED-CODE-LANGUAGE-FREE: Built-in `perf.no_io_in_loop` reads I/O sinks from `LanguageProfile` and framework manifests rather than hardcoded language branches, and unknown `in_loop` sites emit partial coverage instead of passing silently.'
          verified: []
    readonly-isolation-batch-correctness-and-oncelock:
      run_id: LN-008-clean-linter--20261221231558-1423626-1
      node_cursor: root:readonly-isolation-batch-correctness-and-oncelock.deliver
      gate_id: deliver
      worker_id: deliver-ln008-t1
      claim_revision: 1
      contract_revision: 3
      candidate_tree: e3190f34e3742100e99305ac1d73c635773dc0f3
      committed_oid: 12db3cf961d70574e2ee2688ca4f9de76770d926
      accepted_at: 2026-12-22T01:01:58.084Z
      need_proofs:
        readonly-isolation-batch-correctness-and-oncelock.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 141 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/batch_facade.rs:23 — new public callable `ensure_workspace_identity`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/reader/open.rs:417 — new public callable `ensure_workspace_identity`'
            - '[edit_pulse.new_file] src/cli/span_policy.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] src/state_bridge/services.rs:540 — new public callable `ensure_explicit_db_identity`'
            - '[xray.cochange] untouched sibling ''src/mcp/tools/code_tools.rs'' relates to ''src/cli/dispatch_code.rs'' (18 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/state_bridge/worktree_db.rs'' relates to ''src/state_bridge/services.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/state_bridge/lint_domain/check.rs'' relates to ''src/state_bridge/services.rs'' (10 shared commits/callees)'
            execution_digest_salt: index_generation=201c73ce593e6ed7314a13742bce1e58c127e07dff070dc4d05e620fad75f9a5;live_files_digest=6331a29969be7c0dca40b53289c3ad0a61330d2d1715c4d9c3693ba7347e63ea
      rollup:
        verified_invariants:
          applicable:
          - 'INV-READ-SURFACES-RESPONSE-ONLY: Read-only queries never rebuild foreign SQLite databases and never append spans to an unrelated active run trace file.'
          verified: []
    rule-consolidation-and-four-file-lint-layout:
      run_id: LN-008-clean-linter--20261221231558-1423626-1
      node_cursor: root:rule-consolidation-and-four-file-lint-layout.deliver
      gate_id: deliver
      worker_id: deliver-ln008-t5
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 6c85512e08ebc9e211ba95a8b61c97df569f70ca
      committed_oid: f059017fb53cf8f406ce00eb1f72800ea73f3948
      accepted_at: 2026-12-22T04:20:29.215Z
      need_proofs:
        rule-consolidation-and-four-file-lint-layout.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''src/mcp/tools/code_tools.rs'' relates to ''src/cli/dispatch_code.rs'' (18 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/deltas.rs'' relates to ''tests/acdd/spec_schemas/memory.rs'' (18 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/items.rs'' relates to ''tests/acdd/spec_schemas/memory.rs'' (18 shared commits/callees)'
            execution_digest_salt: index_generation=6c8ad07427c7e3118cd5e0d4756ef2b1569a246e03a467146b6ad6172fb281b6;live_files_digest=7d4c293fa053e3e4a836111e04556033d926b8e678d8d6b77f19a2c79ffb1e70
      rollup:
        verified_invariants:
          applicable:
          - 'INV-NO-DEAD-CODE-SHIMS: `ARCH-ACYCLIC-HOST-MODULES`, `TEST-ISOLATED-EXTRACTION-CACHE`, and `pipeline::cold::build_with_cache_dir` are deleted cleanly.'
          - 'INV-SINGLE-OWNER: `.acdd/lint/` keeps exactly four canonical files (`zones.yaml`, `settings.yaml`, `rules.yaml`, `allow.yaml`) while the filename-agnostic `lint_dirs` loader keeps legacy `hygiene.yaml`/`design_depth.yaml` layouts in other repos loading with zero filename-specific compatibility code.'
          verified: []
    violation-caller-allow-policy-dominance-and-score:
      run_id: LN-008-clean-linter--20261221231558-1423626-1
      node_cursor: root:violation-caller-allow-policy-dominance-and-score.deliver
      gate_id: deliver
      worker_id: deliver-ln008-t2
      claim_revision: 1
      contract_revision: 2
      candidate_tree: d4694de55711dffa4d0e5f11ce76c762ab6623f4
      committed_oid: b1814947d5d24e8511dab82cb009f82a0ce68dfd
      accepted_at: 2026-12-22T01:18:43.069Z
      need_proofs:
        violation-caller-allow-policy-dominance-and-score.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 141 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/analyze/score/axes.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/analyze/score/collect.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/analyze/score/delta.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/analyze/score/model.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/lint/mod.rs:259 — new public callable `partition`'
            - '[edit_pulse.new_public_symbol] crates/acdd-lint/src/allow.rs:48 — new public callable `covers_caller`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/contracts.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/design_depth/universal.rs'' relates to ''crates/acdd-index/src/db/lint/syntax.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/type_contract.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=11f83b70119629ad393e0f4acc331bd1328dc1e3ce7c213d4e31b41ab3a405c3;live_files_digest=e7764163278553cb65c51fcfef71b4454f5970cbbed84f7c59d63673eb5b7cae
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SINGLE-OWNER: `RuleMetadata`, `LintViolation.caller`, and `SuppressionPipeline` are the sole owners of axis routing, dominance suppression, allow matching, and score projection.'
          - 'INV-SCORE-NO-DOUBLE-PENALTY: Suppressed findings never penalize primary axes; documented `caller + reason` exceptions cost `0.0` while legacy omissions cost `0.5` `lint.allow_override`.'
          verified: []
  rollup:
    verified_invariants:
      applicable:
      - 'INV-READ-SURFACES-RESPONSE-ONLY: Read-only queries never rebuild foreign SQLite databases and never append spans to an unrelated active run trace file.'
      - 'INV-SINGLE-OWNER: `RuleMetadata`, `LintViolation.caller`, and `SuppressionPipeline` are the sole owners of axis routing, dominance suppression, allow matching, and score projection.'
      - 'INV-SCORE-NO-DOUBLE-PENALTY: Suppressed findings never penalize primary axes; documented `caller + reason` exceptions cost `0.0` while legacy omissions cost `0.5` `lint.allow_override`.'
      - 'INV-LINT-CONTRACT-CRATE: `AstMatch` and `AstCombinator` v2 remain pure contract logic in `crates/acdd-lint` without `tree-sitter` or `rusqlite`.'
      - 'INV-SHARED-CODE-LANGUAGE-FREE: Built-in `perf.no_io_in_loop` reads I/O sinks from `LanguageProfile` and framework manifests rather than hardcoded language branches, and unknown `in_loop` sites emit partial coverage instead of passing silently.'
      - 'INV-NO-DEAD-CODE-SHIMS: `ARCH-ACYCLIC-HOST-MODULES`, `TEST-ISOLATED-EXTRACTION-CACHE`, and `pipeline::cold::build_with_cache_dir` are deleted cleanly.'
      - 'INV-SINGLE-OWNER: `.acdd/lint/` keeps exactly four canonical files (`zones.yaml`, `settings.yaml`, `rules.yaml`, `allow.yaml`) while the filename-agnostic `lint_dirs` loader keeps legacy `hygiene.yaml`/`design_depth.yaml` layouts in other repos loading with zero filename-specific compatibility code.'
      verified: []
    decisions:
    - |-
      LN-008 blueprint decision (architect-ln008-r1).
      1) DAG re-sequenced to fix live scope conflicts in the original spec: every W0 pair collided (T1/T3 on src/state_bridge/services.rs + tests/core|mcp; T2/T3 on src/state_bridge/lint_domain/check.rs, the only host consumer of LintAllowEntry; T1/T2 on db/lint/registry.rs). New waves: W0 = readonly-isolation (T1) || violation-caller-allow-dominance-score (T2); W1 = ast-combinator-v2-typestate (T3, depends T1+T2); W2 = builtin-perf+weakened-assertion (T4); W3 = rule-consolidation (T5). The OnceLock registry fix moves T1 -> T2 (registry.rs owner); milestone AC-1 unchanged.
      2) Scope repairs (synced at 83721e1d): non-existent paths replaced with live owners (acdd-lint settings/, rule.rs, lint_file.rs, architecture.rs instead of builtin/, config.rs, rules.rs; score.rs + score/ + score_suggest.rs for the split); pipeline/delta.rs added (the 11th linked_worktree_primary site); acdd-core errors.rs added for DB_WORKSPACE_ROOT_MISMATCH; owners widened to tests/ (build_with_cache_dir has ~46 test callers across 17 test dirs) and docs/runbooks/limits-and-freshness.md.
      3) Owners: ScoreAxisId + DominanceRank + RuleMetadata live in pure acdd-lint (metadata.rs); the builtin catalog (settings/decl.rs) and YAML rules (rule.rs, optional axis) both project into RuleMetadata; score.rs ID-prefix routing is deleted, not wrapped. SuppressionPipeline (raw -> visible/suppressed/stale + dominance) is the single post-evaluation owner in acdd-index db/lint, consumed by CLI, MCP, lint.lint and analyze --mode score. Overlay routing: linked_worktree_primary becomes private to db/facade/overlay.rs behind one public boundary router; DeferredCodeMapTx typestate lives in a facade sibling module (codemap.rs is 999 LOC). perf.no_io_in_loop sinks are data in languages/manifests TOML, evaluated in db/lint reusing the ADR 0017 in_loop site index.
      4) Legacy hygiene.yaml/design_depth.yaml compatibility needs zero code: load_architecture already merges every YAML under lint_dirs regardless of filename. T5 invariant reworded accordingly (INV-NO-DEAD-CODE-SHIMS).
      5) HITL pro: additive public surfaces are admitted by spec ACs — new ErrorCode DB_WORKSPACE_ROOT_MISMATCH, additive LintViolation JSON fields, optional allow.yaml caller, forbid_external_symbols rule field, builtin ids perf.no_io_in_loop and lint.stale_allow_entry, weakened_assertion severity warn->error. No crate dependency or protected_paths changes; no new ADR (fits ADR 0016/0017); architecture docs co-evolve in task scope.
    - '{"reason":"Resolution for #2813: ensure_workspace_identity should only return DB_WORKSPACE_ROOT_MISMATCH when the DB opens cleanly and carries a conflicting workspace_root; unreadable/open errors must fall through to the existing unreadable-DB mapper so database_target_guard_matrix passes (TASK_DATABASE_COLLISION). Reopening build for a minimal fix + test verification."}'
    deferred_findings:
    - 'LN-008 blueprint review (non-blocking): (1) acdd-rule doc blocks also live in README.md, CHANGELOG.md (outside T5 scope); if the 2 doc-pair merges touch them, use extend-scope. (2) T2 max_net_loc 420 is tight given caller population across all LintViolation constructors + SuppressionPipeline + stale entries + YAML axis; escalate with --node-id task:violation-caller-allow-policy-dominance-and-score rather than smearing. (3) Moving max_file_prod_lines to 800 warn will surface new warnings for 800-1000 LOC files; T5 should baseline them, not suppress.'
    - 'T2 arch_review deferred (non-blocking): (1) allow::enrich populates caller only for repository-rule findings, so an allow entry with caller on a built-in rule never matches (surfaces as visible finding + stale warning) and --write-allow cannot emit documented built-in entries; populate caller for built-ins or document the repo-rule-only scope (T5). (2) enrich''s inline innermost-callable lookup mirrors hygiene/production_paths.rs::enclosing; hoist one owner onto LintIndexData when next touched. (3) design_depth/universal.rs still calls dependency_registry(conn, None); safe because evaluate_lint preloads from cx.sources.root(), but fragile for future entry points. (4) Dominance is computed on the superset report, so a category slice can hide a visibility/shape finding whose dead_tails dominator is outside the slice.'
    - 'arch_review r1 deferred (non-blocking): (1) Directory ast grep language skip is already provided by index-driven language resolution (resolve_ast_languages + per-language SQL targets); live probe on crates/acdd-lint (AGENTS.md, Cargo.toml, .rs) returned only the Rust match with no error, but no explicit language-skip row was added to tests/query_context/ast_search.rs. (2) DeferredCodeMapTx Derefs to CodeMapReader, which still exposes pub rollback(); a caller could end the tx out-of-band and leave ReaderTx::Active stale (deactivate would then error and drop the slot, so it fails closed). Narrowing rollback visibility would close this. (3) DeferredCodeMapTx::execute is a single-caller helper that could be inlined into ReaderTx::activate.'
    - 'T4 arch_review R2 (non-blocking): (1) edit_pulse/rules.rs::with_text_only_neighbor_annotations strips persisted-neighbor type annotations before populate_eval_db; a future cleanup could have build_live_link_catalog decode persisted text-only annotations into canonical TypeAnnotation at load, removing the per-edit catalog clone. (2) Perf partial coverage rides SkippedRule (''Skipped rule: perf.no_io_in_loop (partial coverage...)'') while the rule still reports violations and Performance axis reads Full; consider a distinct partial-coverage channel and AxisCoverage::Partial in score.'
    - 'T5 arch review deferred (non-blocking): remaining no-op cache_dir surface (CodeMapStore::build/delta _cache_dir, state_bridge services/check/worktree_db cache_dir params, CLI ctx.cache_dir, MCP extraction_cache_dir/with_cache_dir, session.rs ''let _ = cache_dir'') should be deleted end-to-end in a follow-up milestone task per INV-NO-DEAD-CODE-SHIMS; AGENTS.md builder-discipline line could cite 800 warn alongside 1000 error.'
    - 'LN-008 integration_review r2 non-blocking notes: (1) analyze --mode score at 50fcdc27 = 88.75/B, not 100/A: Modularity axis carries the 82 syntax.file_prod_lines_exceeded warn-band findings created by AC-5''s 800 warn threshold (baselined per #2806). Allowlisted findings cost 0.0 (Boundary axis 100, 0 findings), so INV-SCORE-NO-DOUBLE-PENALTY holds; T2''s ''100.00/A'' AC predates T5''s threshold change. Follow-up: split warn-band files or note the expected grade in the spec. (2) db/lint/mod.rs prod lines 840->841 (rustfmt re-indent from the partial-coverage tuple); the blueprint''s ''1096 prod LOC'' was the total line count, real prod is ~841 (warn band). (3) score_suggest.rs:148 keeps a pre-existing starts_with("docs.") match for suggestion kind, not axis routing; could read RuleMetadata.axis instead. (4) perf.no_io_in_loop partial coverage (7 unknown sites) is shown under ''Skipped rule'' although violations are still emitted; a separate ''partial'' label would be clearer. (5) Env: the 06:46 polish binary changed ACDD_LANGUAGE_PROFILE_DIGEST, so the primary index needed rebuilding (overlay boundary_entry routes linked-worktree reads to the primary DB even with an explicit default --db). I rebuilt the primary and worktree indexes with ./target/debug/acdd.'
  metrics_summary:
    decisions_count: 2
    deferred_findings_count: 6
    failed_traces: 1
    passed_traces: 21
    task_receipts_count: 5
    tasks_cancelled: 0
    tasks_completed: 5
    tasks_total: 5
    total_claims: 45
    total_review_cycles: 3
    total_traces: 24
---

# LN-008: Clean linter architecture, evidence contracts, and engine hardening

Establishes a clean, non-overlapping linter architecture under ADR 0016/0017 while closing all P0/P1 read-only safety defects and all 6 deferred leftovers from `PF-008` (`#2786`, `#2791`, `#2800`, unused `resolve_symbol_defining_paths_batch` params, telemetry `load_adapter` caching, and `allow.yaml` caller scoping). Synthesized and live-verified from the 3-auditor 6-repository review (`neon-high-master-architecture-plan.md`).

## Tasks in this milestone

### task: readonly-isolation-batch-correctness-and-oncelock

```yaml
task_ref: readonly-isolation-batch-correctness-and-oncelock
target: 'Fail closed on foreign `--db` workspace mismatches, stop read-only CLI queries from writing active-run `traces.jsonl`, cache `load_adapter` in `write_entry_sync`, propagate typed errors in `batch.rs` (`PF-008 #2786`), and remove unused parameters from `resolve_symbol_defining_paths_batch`'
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
extended_scope:
- path: src/cli/span_policy.rs
  reason: New focused module for CLI span-persistence classification; src/cli/args.rs (986 prod LOC) and src/cli/mod.rs (1104) cannot host it without crossing the file-size ratchet
- path: crates/acdd-index/src/db/reader/mod.rs
  reason: Re-export ensure_workspace_identity from the reader open module
- path: src/cli/dispatch_code.rs
  reason: auto:lazy_scope
- path: src/cli/lint.rs
  reason: auto:lazy_scope
tags:
- default
invariants:
- 'INV-READ-SURFACES-RESPONSE-ONLY: Read-only queries never rebuild foreign SQLite databases and never append spans to an unrelated active run trace file.'
acceptance_criteria:
- 'AC-1: Passing `--db <foreign.sqlite>` returns `DB_WORKSPACE_ROOT_MISMATCH` without cold rebuild; read-only CLI commands write `traces.jsonl` only for lifecycle commands or explicit `--run`/`ACDD_RUN`/`TRACEPARENT`; `write_entry_sync` caches `load_adapter`; `file_digests`, `preload_previous_end_lines`, and `expand_inbound_wave` propagate typed SQL errors instead of returning empty `Ok(...)` while negative/qualified batch selectors remain bounded (`PF-008 #2786`); and unused `root`/`_opts` are removed from `resolve_symbol_defining_paths_batch`. (The `preload_dependency_registry` `OnceLock` fix lives in `violation-caller-allow-policy-dominance-and-score`, which owns `db/lint/registry.rs`.)'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: readonly-db-mismatch-and-traces-gating
  title: Enforce fail-closed DB_WORKSPACE_ROOT_MISMATCH on foreign --db and gate traces.jsonl appends to lifecycle commands or explicit run selectors
  status: completed
  evidence: ensure_workspace_identity in reader/open.rs fails closed with DB_WORKSPACE_ROOT_MISMATCH (errors.rs); src/cli/span_policy.rs gates traces.jsonl persistence; tests in tests/core/database_guard.rs and tests/mcp; review accepted tree e3190f34
- subtask_ref: telemetry-cache-and-batch-typed-errors
  title: Cache load_adapter in write_entry_sync, type batch.rs errors (#2786), and drop unused params in batch_facade.rs
  status: completed
  evidence: telemetry.rs write_entry_sync caches load_adapter via OnceLock<Mutex<HashMap>>; batch.rs file_digests/preload_previous_end_lines/expand_inbound_wave return Result; resolve_symbol_defining_paths_batch drops root/_opts; review accepted tree e3190f34
- subtask_ref: telemetry-cache-oncelock-and-batch-typed-errors
  title: Cache load_adapter in write_entry_sync, fix OnceLock workspace_root poisoning in registry.rs, type batch.rs errors (#2786), and drop unused params in batch_facade.rs
  status: cancelled
  evidence: Superseded by telemetry-cache-and-batch-typed-errors at contract rev 3; preload_dependency_registry OnceLock fix moved to violation-caller-allow-policy-dominance-and-score (owns db/lint/registry.rs)
receipt:
  run_id: LN-008-clean-linter--20261221231558-1423626-1
  node_cursor: root:readonly-isolation-batch-correctness-and-oncelock.deliver
  gate_id: deliver
  worker_id: deliver-ln008-t1
  claim_revision: 1
  contract_revision: 3
  candidate_tree: e3190f34e3742100e99305ac1d73c635773dc0f3
  committed_oid: 12db3cf961d70574e2ee2688ca4f9de76770d926
  accepted_at: 2026-12-22T01:01:58.084Z
  need_proofs:
    readonly-isolation-batch-correctness-and-oncelock.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 141 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/batch_facade.rs:23 — new public callable `ensure_workspace_identity`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/reader/open.rs:417 — new public callable `ensure_workspace_identity`'
        - '[edit_pulse.new_file] src/cli/span_policy.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] src/state_bridge/services.rs:540 — new public callable `ensure_explicit_db_identity`'
        - '[xray.cochange] untouched sibling ''src/mcp/tools/code_tools.rs'' relates to ''src/cli/dispatch_code.rs'' (18 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/state_bridge/worktree_db.rs'' relates to ''src/state_bridge/services.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/state_bridge/lint_domain/check.rs'' relates to ''src/state_bridge/services.rs'' (10 shared commits/callees)'
        execution_digest_salt: index_generation=201c73ce593e6ed7314a13742bce1e58c127e07dff070dc4d05e620fad75f9a5;live_files_digest=6331a29969be7c0dca40b53289c3ad0a61330d2d1715c4d9c3693ba7347e63ea
  rollup:
    verified_invariants:
      applicable:
      - 'INV-READ-SURFACES-RESPONSE-ONLY: Read-only queries never rebuild foreign SQLite databases and never append spans to an unrelated active run trace file.'
      verified: []
```

### task: violation-caller-allow-policy-dominance-and-score

```yaml
task_ref: violation-caller-allow-policy-dominance-and-score
target: 'Add `LintViolation.caller`, `RuleMetadata.axis`, and `DominanceRank` (`dead_tails > visibility > shape`), unify `SuppressionPipeline` (`raw -> visible/suppressed/stale`) with two-tier `allow.yaml` scoring (`0.0` for `caller + reason`, `0.5` legacy `lint.allow_override`, `lint.stale_allow_entry`), narrow all 6 `.acdd/lint/allow.yaml` entries to true loop-owner callers, split `score.rs` (985 LOC), render `hotspots` with `symbol` and `unavailable` as `—`, and fix `PF-008 #2800`'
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
extended_scope:
- path: crates/acdd-core/src/contracts/facts.rs
  reason: ScoreAxisId must compile without the lint feature (acdd-index --no-default-features, CI-checked), so the single enum lives in acdd-core contracts and is re-exported by acdd-lint RuleMetadata
tags:
- default
invariants:
- 'INV-SINGLE-OWNER: `RuleMetadata`, `LintViolation.caller`, and `SuppressionPipeline` are the sole owners of axis routing, dominance suppression, allow matching, and score projection.'
- 'INV-SCORE-NO-DOUBLE-PENALTY: Suppressed findings never penalize primary axes; documented `caller + reason` exceptions cost `0.0` while legacy omissions cost `0.5` `lint.allow_override`.'
acceptance_criteria:
- 'AC-2: `LintViolation` populates `caller` (enclosing callable/loop owner), `axis` (from `RuleMetadata`), `via`, `allow_status`, and `suppressed_by_dominance`; `DominanceRank` suppresses lower-rank duplicate findings on the same `(path, owner_symbol)`; all 6 `.acdd/lint/allow.yaml` entries bind to true loop-owner callers (`list_owned_worktrees_info`, `cgroup_v2_available_memory_bytes`, `matching_servers`, `drive_task_gates`, `Server::admit` x2) so a new loop in the same file still errors; clean allowlisted workspace scores `100.00 / A` with `0.0` double penalty while legacy un-scoped allow fixtures still incur `0.5` `lint.allow_override` and dead entries warn `lint.stale_allow_entry`; `score.rs` is split below 1000 LOC; Markdown `hotspots` display `path :: symbol [top_signals]` and `unavailable` axes render as `—`; and `docs/architecture/performance.md` fixes `#2800` wording; and `preload_dependency_registry` never poisons its `OnceLock` with `workspace_root = None` (always seeded from `cx.sources.root()`, AC-1 item owned here with `registry.rs`).'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: lint-violation-caller-rule-metadata-and-dominance
  title: Add LintViolation.caller/via/allow_status, RuleMetadata.axis, and DominanceRank pass
  status: completed
  evidence: 'Verified in candidate tree d4694de5 (review accepted): LintViolation.caller/allow_status/suppressed_by_dominance in acdd-index lint/types/mod.rs; RuleMetadata + DominanceRank in acdd-lint/src/metadata.rs; ScoreAxisId in acdd-core contracts/facts.rs'
- subtask_ref: suppression-pipeline-caller-allow-and-score-split
  title: 'Implement unified SuppressionPipeline with two-tier allow scoring, narrow all 6 allow.yaml entries to loop owners, split score.rs, fix hotspots format, and fix #2800'
  status: completed
  evidence: 'Verified in candidate tree d4694de5 (review accepted): two-tier allow scoring (lint.allow_override/lint.stale_allow_entry) in lint/allow.rs + score/collect.rs; all 6 allow.yaml entries caller-scoped to loop owners; score.rs split to 98 LOC + score/{axes,collect,delta,model}.rs; hotspots/unavailable rendering in src/format/analyze.rs; performance.md #2800 wording fixed'
receipt:
  run_id: LN-008-clean-linter--20261221231558-1423626-1
  node_cursor: root:violation-caller-allow-policy-dominance-and-score.deliver
  gate_id: deliver
  worker_id: deliver-ln008-t2
  claim_revision: 1
  contract_revision: 2
  candidate_tree: d4694de55711dffa4d0e5f11ce76c762ab6623f4
  committed_oid: b1814947d5d24e8511dab82cb009f82a0ce68dfd
  accepted_at: 2026-12-22T01:18:43.069Z
  need_proofs:
    violation-caller-allow-policy-dominance-and-score.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 141 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/analyze/score/axes.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/analyze/score/collect.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/analyze/score/delta.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/analyze/score/model.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/lint/mod.rs:259 — new public callable `partition`'
        - '[edit_pulse.new_public_symbol] crates/acdd-lint/src/allow.rs:48 — new public callable `covers_caller`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/contracts.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/design_depth/universal.rs'' relates to ''crates/acdd-index/src/db/lint/syntax.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/type_contract.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=11f83b70119629ad393e0f4acc331bd1328dc1e3ce7c213d4e31b41ab3a405c3;live_files_digest=e7764163278553cb65c51fcfef71b4454f5970cbbed84f7c59d63673eb5b7cae
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SINGLE-OWNER: `RuleMetadata`, `LintViolation.caller`, and `SuppressionPipeline` are the sole owners of axis routing, dominance suppression, allow matching, and score projection.'
      - 'INV-SCORE-NO-DOUBLE-PENALTY: Suppressed findings never penalize primary axes; documented `caller + reason` exceptions cost `0.0` while legacy omissions cost `0.5` `lint.allow_override`.'
      verified: []
```

### task: ast-combinator-v2-wildcard-fix-and-typestate-guards

```yaml
task_ref: ast-combinator-v2-wildcard-fix-and-typestate-guards
target: 'Fix multiline `$$$X` wildcard matching and unsupported-language directory skipping in `ast grep`, add `AstMatch` (`bindings` + `precedes`/`follows`) metavar unification to `AstCombinator` v2 in `acdd-lint` (`PF-008 #2791`), and supersede `ARCH-NO-DOUBLE-BEGIN-DEFERRED` and `ARCH-WORKTREE-DB-DEFAULT-CHECK` with typestate `DeferredCodeMapTx` and a single private `linked_worktree_primary` overlay router'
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
extended_scope:
- path: tests/incremental/directory_slice.rs
  reason: Update 2 call sites of privatized overlay::linked_worktree_primary to boundary_entry(&root, None) per AC-3 (#2825).
- path: tests/languages/ast_patterns.rs
  reason: Add 1724303$ wildcard regression rows per AC-3.
- path: crates/acdd-index/src/ast/visitor/special_case.rs
  reason: auto:lazy_scope
- path: crates/acdd-lint/src/lib.rs
  reason: auto:lazy_scope
- path: src/mcp/server/types.rs
  reason: auto:lazy_scope
depends_on:
- readonly-isolation-batch-correctness-and-oncelock
- violation-caller-allow-policy-dominance-and-score
tags:
- default
invariants:
- 'INV-LINT-CONTRACT-CRATE: `AstMatch` and `AstCombinator` v2 remain pure contract logic in `crates/acdd-lint` without `tree-sitter` or `rusqlite`.'
acceptance_criteria:
- 'AC-3: Multiline `$$$X` matches only leaf wildcard nodes (zero match-everything `block` false positives) and directory `ast grep` skips unsupported languages; `AstCombinator` v2 unifies `$VAR` bindings across `pattern`/`inside`/`has` and supports `precedes`/`follows` with negative-binding eval fixtures; `DeferredCodeMapTx` prevents double `begin_deferred()` at compile time across all `admission.rs` sites; and a single private `linked_worktree_primary` router (`boundary_entry`) covers all 11 call sites, allowing removal of the two fragile AST YAML rules.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: ast-search-wildcard-fix-and-combinator-v2
  title: Fix multiline $$$X leaf-wildcard check, skip unsupported languages in directory search, and implement AstMatch binding unification plus precedes/follows in AstCombinator v2
  status: completed
  evidence: 'Verified in candidate tree 03577ee9 (review accepted): AstMatch with bindings + precedes/follows in crates/acdd-lint/src/ast_pattern.rs; multiline $$$X leaf-wildcard fix + unsupported-language skip in crates/acdd-index/src/ast/search/mod.rs; regression rows in tests/languages/ast_patterns.rs.'
- subtask_ref: deferred-tx-typestate-and-overlay-router
  title: Introduce DeferredCodeMapTx typestate and private linked_worktree_primary overlay router covering all 11 call sites, removing the 2 fragile AST rules
  status: completed
  evidence: 'Verified in candidate tree 03577ee9 (review accepted): typestate in crates/acdd-index/src/db/facade/deferred_tx.rs used by src/mcp/server/admission.rs; linked_worktree_primary is private behind pub boundary_entry in overlay.rs; ARCH-NO-DOUBLE-BEGIN-DEFERRED and ARCH-WORKTREE-DB-DEFAULT-CHECK removed from .acdd/lint/rules.yaml.'
receipt:
  run_id: LN-008-clean-linter--20261221231558-1423626-1
  node_cursor: root:ast-combinator-v2-wildcard-fix-and-typestate-guards.deliver
  gate_id: deliver
  worker_id: deliver-ln008-t3
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 03577ee93410f564234550c2fdf623fe9e5ea071
  committed_oid: 09bd02ee7c18f24903e1658be87e6bcb9c482054
  accepted_at: 2026-12-22T02:08:07.643Z
  need_proofs:
    ast-combinator-v2-wildcard-fix-and-typestate-guards.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/facade/deferred_tx.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/deferred_tx.rs:17 — new public callable `end`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/deferred_tx.rs:39 — new public callable `opened`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/deferred_tx.rs:44 — new public callable `idle`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/deferred_tx.rs:49 — new public callable `activate`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/db/facade/deferred_tx.rs:60 — new public callable `deactivate`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/writer/delta.rs'' relates to ''crates/acdd-index/src/db/facade/overlay.rs'' (15 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/cold.rs'' relates to ''crates/acdd-index/src/pipeline/delta.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/mcp/freshness/incremental_freshness.rs'' relates to ''tests/incremental/directory_slice.rs'' (12 shared commits/callees)'
        execution_digest_salt: index_generation=c9852ce9c8d2f4f43d0aee5a8cb88702c868a04c213552dc3950a044ff6cb748;live_files_digest=aaaf3578225b4f6d94063b1fdc05444f32892b1dfaf8841f7194c7a3f3bb41d8
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LINT-CONTRACT-CRATE: `AstMatch` and `AstCombinator` v2 remain pure contract logic in `crates/acdd-lint` without `tree-sitter` or `rusqlite`.'
      verified: []
```

### task: builtin-perf-io-in-loop-and-weakened-assertion

```yaml
task_ref: builtin-perf-io-in-loop-and-weakened-assertion
target: 'Promote `PERF-NO-IO-IN-LOOP` into built-in `perf.no_io_in_loop` driven by `LanguageProfile`/manifest I/O sinks with memoized N-hop BFS (depth 3–4), exact enclosing `node_hash`, unknown-site partial coverage, and live-edit parity; and fix the 3 semantic bugs in `syntax.weakened_assertion` before promoting it to `severity: error` matching `ROADMAP.md`'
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
extended_scope:
- path: crates/acdd-lint/src/metadata.rs
  reason: auto:lazy_scope
depends_on:
- violation-caller-allow-policy-dominance-and-score
- ast-combinator-v2-wildcard-fix-and-typestate-guards
tags:
- default
invariants:
- 'INV-SHARED-CODE-LANGUAGE-FREE: Built-in `perf.no_io_in_loop` reads I/O sinks from `LanguageProfile` and framework manifests rather than hardcoded language branches, and unknown `in_loop` sites emit partial coverage instead of passing silently.'
acceptance_criteria:
- 'AC-4: Built-in `perf.no_io_in_loop` (`warn` default, `error` override in the `acdd` repository lint settings, which `rule-consolidation-and-four-file-lint-layout` relocates into `settings.yaml`) detects direct and transitive (up to 3–4 hop) I/O sinks including `fs::read`, `fs::write`, `OpenOptions::open`, and unprefixed `Command::new` across Rust/Python/TS with live-edit parity and activates the `Performance` axis in product repos; and `syntax.weakened_assertion` removes its `all_prod` fallback, credits transitive helpers, distinguishes neutral expected-literal edits from weakening, supports test-only diffs, and passes as `severity: error`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: builtin-perf-no-io-in-loop-nhop-bfs
  title: Implement built-in perf.no_io_in_loop with manifest/profile I/O sinks, memoized N-hop BFS, unknown-site partial coverage, and live-edit parity
  status: completed
  evidence: 'Verified at accepted tree a3bf487d (impl_review + arch_review completed): crates/acdd-index/src/db/lint/arch/perf_io.rs implements built-in perf.no_io_in_loop (decl.rs Warn default, zones.yaml override) with manifest io_sinks (rust-std/python-stdlib/node-stdlib), memoized N-hop BFS, unknown-site partial coverage, live-edit parity tests in tests/query_context/live_edit_pulse.'
- subtask_ref: repair-and-promote-weakened-assertion
  title: Remove all_prod fallback, add transitive helper credit, separate expected-literal changes, support test-only diffs, and promote syntax.weakened_assertion to error
  status: completed
  evidence: 'Verified at accepted tree a3bf487d (impl_review + arch_review completed): integrity_rules.rs removes all_prod fallback, credits transitive helpers, treats expected-literal replacement as neutral, supports test-only diffs; .acdd/lint/zones.yaml sets syntax.weakened_assertion severity: error; covered in tests/acdd/diff_scoped_lint.rs.'
receipt:
  run_id: LN-008-clean-linter--20261221231558-1423626-1
  node_cursor: root:builtin-perf-io-in-loop-and-weakened-assertion.deliver
  gate_id: deliver
  worker_id: deliver-ln008-t4
  claim_revision: 1
  contract_revision: 1
  candidate_tree: a3bf487d7225b9959fbc2253d0889cc5dbd0f3fc
  committed_oid: 928bc3f8ad3b225e3f5d15919c9af335306398aa
  accepted_at: 2026-12-22T03:33:10.553Z
  need_proofs:
    builtin-perf-io-in-loop-and-weakened-assertion.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 139 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/arch/perf_io.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/catalog/diff_integrity_examples.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/catalog/perf_examples.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/python-stdlib.toml:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/typescript/node-stdlib.toml:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''tests/query_context/live_edit_pulse/snapshot_and_fast_path.rs'' relates to ''tests/query_context/live_edit_pulse/arch_rules_and_signatures.rs'' (19 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/syntax.rs'' relates to ''crates/acdd-index/src/db/lint/types/mod.rs'' (14 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/contracts.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
        execution_digest_salt: index_generation=fd8170bfe3e407fc0bc9f60ca5edd9668a9e07920d06f164728a7cb50a817d8f;live_files_digest=1cb917863e5fdcd0df44a15424a0a5d3825b1edaffca979b65365756f9cb5c50
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SHARED-CODE-LANGUAGE-FREE: Built-in `perf.no_io_in_loop` reads I/O sinks from `LanguageProfile` and framework manifests rather than hardcoded language branches, and unknown `in_loop` sites emit partial coverage instead of passing silently.'
      verified: []
```

### task: rule-consolidation-and-four-file-lint-layout

```yaml
task_ref: rule-consolidation-and-four-file-lint-layout
target: Consolidate repository rules from `122` (`84` YAML + `38` docs) to `~76–79` without coverage loss, add `forbid_external_symbols` to `allow_only_dependencies` and `ARCH-NO-HARDCODED-FRAMEWORK-IN-GENERIC`, retire `TEST-ISOLATED-EXTRACTION-CACHE` + dead `build_with_cache_dir`, unify `.acdd/lint/` into 4 files (`zones.yaml`, `settings.yaml`, `rules.yaml`, `allow.yaml`), and align `800/1000` prod-file LOC limits across `settings.yaml`, `AGENTS.md`, and `docs/architecture/modularity.md`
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
extended_scope:
- path: CHANGELOG.md
  reason: auto:lazy_scope
- path: crates/acdd-index/src/db/analyze/score_suggest.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/db/lint/catalog/fixtures.rs
  reason: auto:lazy_scope
- path: crates/acdd-lint/src/lib.rs
  reason: auto:lazy_scope
- path: src/cli/dispatch_code.rs
  reason: auto:lazy_scope
- path: tests/languages/html/relation_support.rs
  reason: auto:lazy_scope
- path: tests/query_context/live_edit_pulse.rs
  reason: auto:lazy_scope
depends_on:
- ast-combinator-v2-wildcard-fix-and-typestate-guards
- builtin-perf-io-in-loop-and-weakened-assertion
tags:
- default
invariants:
- 'INV-NO-DEAD-CODE-SHIMS: `ARCH-ACYCLIC-HOST-MODULES`, `TEST-ISOLATED-EXTRACTION-CACHE`, and `pipeline::cold::build_with_cache_dir` are deleted cleanly.'
- 'INV-SINGLE-OWNER: `.acdd/lint/` keeps exactly four canonical files (`zones.yaml`, `settings.yaml`, `rules.yaml`, `allow.yaml`) while the filename-agnostic `lint_dirs` loader keeps legacy `hygiene.yaml`/`design_depth.yaml` layouts in other repos loading with zero filename-specific compatibility code.'
acceptance_criteria:
- 'AC-5: Repository rule count drops from `122` to `~76–79` (`22->1` lang, `8->1` read-surface, `3->1` collections, `4->2` state-context, `2->1` walk/temp/set_current_dir, `5` DAG pairs via `forbid_external_symbols`, `2` doc-pairs, `ARCH-ACYCLIC-HOST-MODULES` removed, `TEST-ISOLATED-EXTRACTION-CACHE` + `build_with_cache_dir` removed, `ARCH-NO-HARDCODED-FRAMEWORK-IN-GENERIC` added); `pre_edit_shield` no longer overflows on `crates/acdd-index/**`; `.acdd/lint/` uses 4 files; and `800` warn / `1000` error file-LOC limits match across `settings.yaml`, `AGENTS.md`, and `docs/architecture/modularity.md`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: consolidate-rules-and-retire-dead-cache-shim
  title: Add forbid_external_symbols, fold duplicate YAML/doc rule families (122 -> ~77), add ARCH-NO-HARDCODED-FRAMEWORK-IN-GENERIC, and delete ARCH-ACYCLIC-HOST-MODULES, TEST-ISOLATED-EXTRACTION-CACHE, and build_with_cache_dir
  status: completed
  evidence: forbid_external_symbols added (rule.rs, predicates.rs, edges.rs, mod.rs) with schema + dead_tails_and_soundness matrix rows; 119->79 repository rules, lint eval 391/391; build_with_cache_dir and its callers removed
- subtask_ref: four-file-lint-layout-and-loc-ceiling-parity
  title: Unify .acdd/lint/ into zones/settings/rules/allow (with legacy loader fallback) and synchronize 800/1000 LOC limits in AGENTS.md and modularity.md
  status: completed
  evidence: .acdd/lint is zones/settings/rules/allow; 800 warn/1000 error limits aligned in settings.yaml, AGENTS.md, modularity.md, configuration.md
receipt:
  run_id: LN-008-clean-linter--20261221231558-1423626-1
  node_cursor: root:rule-consolidation-and-four-file-lint-layout.deliver
  gate_id: deliver
  worker_id: deliver-ln008-t5
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 6c85512e08ebc9e211ba95a8b61c97df569f70ca
  committed_oid: f059017fb53cf8f406ce00eb1f72800ea73f3948
  accepted_at: 2026-12-22T04:20:29.215Z
  need_proofs:
    rule-consolidation-and-four-file-lint-layout.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''src/mcp/tools/code_tools.rs'' relates to ''src/cli/dispatch_code.rs'' (18 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/deltas.rs'' relates to ''tests/acdd/spec_schemas/memory.rs'' (18 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/items.rs'' relates to ''tests/acdd/spec_schemas/memory.rs'' (18 shared commits/callees)'
        execution_digest_salt: index_generation=6c8ad07427c7e3118cd5e0d4756ef2b1569a246e03a467146b6ad6172fb281b6;live_files_digest=7d4c293fa053e3e4a836111e04556033d926b8e678d8d6b77f19a2c79ffb1e70
  rollup:
    verified_invariants:
      applicable:
      - 'INV-NO-DEAD-CODE-SHIMS: `ARCH-ACYCLIC-HOST-MODULES`, `TEST-ISOLATED-EXTRACTION-CACHE`, and `pipeline::cold::build_with_cache_dir` are deleted cleanly.'
      - 'INV-SINGLE-OWNER: `.acdd/lint/` keeps exactly four canonical files (`zones.yaml`, `settings.yaml`, `rules.yaml`, `allow.yaml`) while the filename-agnostic `lint_dirs` loader keeps legacy `hygiene.yaml`/`design_depth.yaml` layouts in other repos loading with zero filename-specific compatibility code.'
      verified: []
```
