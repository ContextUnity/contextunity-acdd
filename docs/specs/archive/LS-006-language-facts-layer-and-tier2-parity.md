---
id: LS-006-language-facts-layer-and-tier2-parity
title: Language facts layer, syntax-free shared code, and tier-2 language parity
doc_type: contract
status: completed
depends_on:
- LS-005-field-leak-fidelity-and-design-depth-remediation
- AR-008-canonical-file-roles-and-shared-classifiers
- LN-005-rule-engine-and-heuristic-detection-rules
- AR-010-lint-crate-and-subsystem-registry
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-lint/src/settings/
- src/
- .acdd/lint/
- tests/
- docs/architecture/
- docs/reference/
- docs/adr/
- crates/acdd-index/AGENTS.md
- src/AGENTS.md
- docs/milestones/LS-006-language-facts-layer-and-tier2-parity.md
- ROADMAP.md
- CHANGELOG.md
- website/
invariants:
- 'INV-SHARED-CODE-LANGUAGE-FREE: Production code in the `crates/acdd-index/src/` shared zones (`ast/`, `pipeline/`, `db/`, `models/details.rs`, `semantic/`, `typed_facts/`, and `linker/` outside the per-language linkers `linker/{rust,python,typescript,javascript,vue,html}/`) contains no programming-language syntax tokens, grammar node-kind literals, language-id comparisons or branches, keyword or reserved-word tables, or method-name semantics; that knowledge comes from `LanguageProfile` / `ProfileLinker` facts, declared data, and hooks under `crates/acdd-index/src/languages/`. The `ARCH-NO-HARDCODED-LANG-*` rules in `.acdd/lint/rules.yaml`, widened to these zones and every supported language id, report zero findings without exclusion paths. The language-id registry (`models/tags.rs`) and the `acdd-core` file-role path conventions owned by `AR-008` (kept as the `acdd-state` budget fallback) are outside this invariant.'
- 'INV-FACTS-AT-EXTRACTION: Lints, the linker, the writer, and host bridges consume structured facts produced by the extractors (call sites, signatures and return types, type references, receivers, attribute roles, binding sites) and never re-parse signature, attribute, type, or source text to recover them.'
- 'INV-RULES-SEE-EVERY-SUPPORTED-LANGUAGE: Every language listed as supported in `docs/reference/languages.md` either supplies the facts a built-in rule needs (params, return type, explicit visibility, test role, decorators or annotations, imports resolved against its manifests) or is listed in that rule''s catalog entry as unsupported; no rule silently treats missing facts as a default.'
acceptance_criteria:
- 'AC-01: GIVEN Rust, Python, and TypeScript fixtures with multi-line calls, keyword arguments, nested generics and comparisons inside arguments, closures, lifetimes and char literals, and a Go/Kotlin signature with a trailing return type, WHEN the index is built and `pass_through`, `test_only_param`, and return-type consumers run, THEN argument counts, keyword names, and return types come from call-site and signature facts, no source file is re-read for them, and one unparsable call site no longer drops a whole callable from the check.'
- 'AC-02: GIVEN type annotations and reference paths in Rust (`&mut Foo<T>`, `crate::a::B`, `::root`), Python (`list[Foo]`, `pkg.mod.Cls`), and TypeScript (`Promise<Foo>`, namespaced paths), WHEN the linker, `arch` rules, `field_leak`, `duplicates` provenance, `dead_tails`, `unused_public_api`, and host seam resolution compare type and path names, THEN they use profile-normalised type references and path segments, the five divergent type-name cleaners and the shared `::`-splitting sites are removed, and Python/TypeScript qualified names match as reliably as Rust ones.'
- 'AC-03: GIVEN receivers not named `self`/`this`, test-only attributes and decorators, wire-schema derives and decorators, MCP tool attributes, skipped tests and assertion calls in each supported language, WHEN member access, test-scope detection, wire-schema checks, `weakened_assertions`, fingerprints, and AST search keyword handling run, THEN they read receiver facts, profile-computed attribute roles, and profile-declared keyword, skip-marker, assertion, and comment sets, and no shared module parses attribute or decorator text.'
- 'AC-04: GIVEN the shared `ast/` scope, binding, fingerprint, route, and visitor tables and the per-language branches in the visitor, delta frontiers, writer, and `arch` rules, WHEN they are moved behind profile capabilities, THEN adding a grammar needs no edit in shared modules, `INV-SHARED-CODE-LANGUAGE-FREE` holds with zero `ARCH-NO-HARDCODED-LANG-*` findings on the shared zones and zero grammar node-kind literals in their production code, and indexing output for the existing fixture corpora is unchanged except for the corrected cases listed in the receipts.'
- 'AC-05: GIVEN Go, Java, C#, Kotlin, PHP, and Ruby fixtures with public and private callables, parameters, return types, annotations or attributes, and test functions in each language''s conventional layout, WHEN the index is built, THEN params, return types, explicit visibility, decorators or annotations, and test roles are persisted for each, `pass_through`, `test_only_param`, and `dead_tails` report on them as they do for Rust, Python, and TypeScript, and a private unreachable callable is reported as `unreachable`.'
- 'AC-06: GIVEN TypeScript classes and methods with decorators, WHEN `decorators:` selectors and decorator-based exemptions run, THEN they see the decorators, as they already do for Python and Rust.'
- 'AC-07: GIVEN imports in each supported language that resolve to no workspace symbol and name no dependency declared in the nearest manifest, and callables whose callee sets strongly overlap, WHEN `acdd lint` runs, THEN an unresolved-import finding names the import and the manifest it was checked against, a standard-library import reports nothing, and a new callable whose callee set strongly overlaps an existing owner''s is reported as a parallel helper with both symbols named. Calls whose target resolves nowhere stay reported by the existing `dead_tails` dangling-call finding, unchanged by this milestone.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
closure:
  status: completed
  closed_at: 2026-12-19T18:56:41.968Z
  target_base: dev
  target_base_commit: 22a57684d05c058892b2efa21cdedec638c64bbb
  task_receipts:
    call-site-and-signature-facts:
      run_id: LS-006-language-fact-20261219004444-2163599-1
      node_cursor: root:call-site-and-signature-facts.deliver
      gate_id: deliver
      worker_id: ls006-w0-deliver-reviewer
      claim_revision: 1
      contract_revision: 1
      candidate_tree: a6fd9755260f80101aa8f70094fe8e9721c4d28a
      committed_oid: 7a8a1ac31914b8bb8e5fe090f59695fe8790c4ff
      accepted_at: 2026-12-19T03:25:44.847Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    path-syntax-facts:
      run_id: LS-006-language-fact-20261219004444-2163599-1
      node_cursor: root:path-syntax-facts.deliver
      gate_id: deliver
      worker_id: ls006-w2-deliver-reviewer
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 418daef14b790b0d4511853ad1ba5d06ffa24152
      committed_oid: bc04d799b3a0dec4268531560efd902b4616a1dc
      accepted_at: 2026-12-19T07:59:06.296Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    profile-language-branch-capabilities:
      run_id: LS-006-language-fact-20261219004444-2163599-1
      node_cursor: root:profile-language-branch-capabilities.deliver
      gate_id: deliver
      worker_id: ls006-w5-deliver-reviewer
      claim_revision: 1
      contract_revision: 1
      candidate_tree: f6196eefd9c8d219a54cd0ed63f4d04d51a52e41
      committed_oid: daec670987e85e111c421aaf14f14c4fec1b005a
      accepted_at: 2026-12-19T12:13:10.856Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    profile-owned-grammar-tables:
      run_id: LS-006-language-fact-20261219004444-2163599-1
      node_cursor: root:profile-owned-grammar-tables.deliver
      gate_id: deliver
      worker_id: ls006-w4-deliver-reviewer
      claim_revision: 1
      contract_revision: 1
      candidate_tree: cadfe0505e511bfc1ec380241ca2cfbbfe2321fd
      committed_oid: 6207fdb25938b62d772afa7bfaedde18bf707878
      accepted_at: 2026-12-19T11:31:39.406Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    receiver-attribute-and-marker-facts:
      run_id: LS-006-language-fact-20261219004444-2163599-1
      node_cursor: root:receiver-attribute-and-marker-facts.deliver
      gate_id: deliver
      worker_id: ls006-w3-deliver-reviewer
      claim_revision: 1
      contract_revision: 1
      candidate_tree: bbd83f153241ce980b60fd36a3a54669368723dc
      committed_oid: dd221198426ba266d5d6d4a9652d1923d74bd74a
      accepted_at: 2026-12-19T09:13:44.724Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    tier2-signature-and-visibility-facts:
      run_id: LS-006-language-fact-20261219004444-2163599-1
      node_cursor: root:tier2-signature-and-visibility-facts.deliver
      gate_id: deliver
      worker_id: ls006-w7-deliver-reviewer
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 88e7a7fbbc691a242147aa76338a80b9888b6bfa
      committed_oid: 520397a1fcd1f1aa53d88222587bf67fdce07062
      accepted_at: 2026-12-19T16:39:06.201Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    type-and-path-facts:
      run_id: LS-006-language-fact-20261219004444-2163599-1
      node_cursor: root:type-and-path-facts.deliver
      gate_id: deliver
      worker_id: ls006-w1-deliver-reviewer
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 2de887161a1301a466bdf9df7445a24ca5711984
      committed_oid: 6f704c8b499408a1fcf07f434f7e7a0e4b1bfd0f
      accepted_at: 2026-12-19T06:16:29.614Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    typed-mutation-binding-gaps:
      run_id: LS-006-language-fact-20261219004444-2163599-1
      node_cursor: root:typed-mutation-binding-gaps.deliver
      gate_id: deliver
      worker_id: ls006-w6-deliver-reviewer
      claim_revision: 1
      contract_revision: 1
      candidate_tree: fe997b31a8a0578de9b7f393c01e6ae1a3431ae4
      committed_oid: 442f28bfad00c16eeb8d16aab6ebc923e9a1d177
      accepted_at: 2026-12-19T15:08:10.826Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    unresolved-import-and-parallel-helper-rules:
      run_id: LS-006-language-fact-20261219004444-2163599-1
      node_cursor: root:unresolved-import-and-parallel-helper-rules.deliver
      gate_id: deliver
      worker_id: ls006-w8-deliver-reviewer
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 639bc25a47909b909eac8b50b24b268d4e9aae17
      committed_oid: 6e20b2232378be9c47fb5b11f55327b5a34d3c8e
      accepted_at: 2026-12-19T17:49:03.316Z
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
      LS-006 blueprint decision (ls006-architect).

      DAG (linear, shared crates/acdd-index/src scopes): W0 call-site-and-signature-facts(450) -> W1 type-and-path-facts(500) -> W2 receiver-attribute-and-marker-facts(450) -> W3 profile-owned-grammar-tables(500) -> W4 typed-mutation-binding-gaps(300) -> W5 tier2-signature-and-visibility-facts(450) -> W6 unresolved-import-and-parallel-helper-rules(400).

      Core design: LanguageProfile is the single owner of language syntax knowledge; shared code reads facts (persisted or profile-declared data), never source text. Two fact channels: (1) extraction-time facts persisted in the index (call-site arity/keywords/forwarded-identifier slots on call references; structured TypeExpr for return/param/receiver types with language-neutral path segments + reference/mutability flags; attribute roles as typed flags; reference path segments); (2) profile-declared static vocabularies (separators, relative roots, module-root files, std roots/prelude traits, reserved words, skip markers, assertion calls, comment prefixes, collection callbacks, node-kind tables, file-role suffixes). Grammar-backed profiles get signature facts through declarative SyntaxGrammarSpec tables + one generic extractor in languages/support (W0 return types for Go/Kotlin per AC-01; W5 params/visibility/annotations/test roles for all tier-2), not per-language imperative extractors.

      Live-code reconciliation vs spec text:
      - R1: arch.language_hardcode (LN-005) was removed by owner commit 243496a8 as noisy. AC-04 'zero LN-005 findings' is verified instead by (a) widening the existing ARCH-NO-HARDCODED-LANG-* ast_pattern rules to the shared zones (ast/, pipeline/, db/, shared linker dirs) and covering all supported language ids, and (b) a quantified zero target for grammar node-kind literals in the listed shared files (baseline: fingerprints.rs 107, visitor/ 53, relations.rs 17, ast/mod.rs 10, delta_frontiers 2 snake_case kind literals; language-id literals: visitor/mod 20, search/anchors 18, ast/search/mod 13, ast/mod 13, delta_frontiers 11, parse 8). The removed built-in rule is NOT reintroduced.
      - R2: parse_deferred_seams now lives in crates/acdd-lint/src/allow.rs (AR-010) and parses user-authored blueprint contract refs; per the spec's own AR-008 clause (a::b accepted as a.b is a UI convention) it stays out of scope.
      - R3: per-language profile subdirectory move and languages/ wide_directory are already done (languages/programming/, zero wide_directory findings, no allow.yaml entry); emits_visibility no longer exists; ast/syntax.rs has zero kind literals. W3 verifies, no rework.
      - R4: duplicates lives at db/traversal/duplicates, dead_tails at db/traversal/dead_tails, unused_public_api at db/lint/hygiene/unused_public_api.
      - R5: file-role language suffix tables (acdd-core file_roles GENERATED_SUFFIXES/TEST_FILE_SUFFIXES) move from W2 to W3 for budget; core keeps language-neutral conventions and receives profile conventions through FileRoleConfig; acdd-index owns the profile-backed classifier accessor.

      Scope extensions recorded for builders (extend-scope at claim): W2 src/state_bridge/code_domain/context.rs; W3 crates/acdd-core/src/file_roles.rs, src/state_bridge/code_domain/review_signals.rs, src/state_bridge/lint_domain/check.rs.

      OWNER APPROVAL NEEDED (W6 only, not blocking W0-W5): two new built-in rule ids require RuleDecl entries in crates/acdd-lint/src/settings/decl.rs, which is outside spec owners. Request: widen owners with crates/acdd-lint/src/settings/.
    - 'Coordinator decisions resolving Neon R1 (#2162) D1-D4 for LS-006 R2: D1=Approved to amend docs/milestones/LS-006-language-facts-layer-and-tier2-parity.md inside run worktree (reconcile AC-04/INV-SHARED-CODE-LANGUAGE-FREE to ARCH-NO-HARDCODED-LANG-*, clarify AC-07 vs dead_tails.dangling_call, replace stale deleted targets ast/literals.rs/acdd-core/src/lint.rs/db/lint/duplicates/mod.rs/is_public_by_language_default/emits_visibility, replace CallSiteEvidence mechanism wording in W0 with behavioral contract, add verified scope:/owners: paths). D2=Approved widening LS-006 owners: and W6 scope: with crates/acdd-lint/src/settings/. D3=Keep acdd-core::file_roles minimal fallback strictly for acdd-state budget.rs when facts is None (preserving INV-STATE-NO-INDEX without FileRoleConfig plumbing), while acdd-index layers profile conventions. D4=Record unsupported languages inside existing RuleCatalogEntry::description (preserving wire/JSON shape and leaving src/format/lint.rs unchanged). Proceed with R2 blueprint fixing all findings in #2162 and run acdd sync after amending the spec.'
    - |-
      LS-006 blueprint R2 decision (ls006-architect), resolving review #2162 under coordinator decisions #2163 (D1-D4).

      Spec amended in the run worktree (acdd validate pass, acdd sync: +14 nodes): owners += crates/acdd-lint/src/settings/ (D2); INV-SHARED-CODE-LANGUAGE-FREE and AC-04 now enforced by ARCH-NO-HARDCODED-LANG-* widened to named shared zones + zero node-kind literals (D1; LN-005 rule stays removed); AC-07 notes unresolved calls stay with dead_tails dangling calls; stale targets removed (acdd-core/src/lint.rs, ast/literals.rs, db/lint/duplicates/mod.rs, is_public_by_language_default, emits_visibility, done subdir/wide_directory work); W0 target is behavioral (no CallSiteEvidence).

      DAG (linear, 9 tasks, net prod LOC caps): call-site-and-signature-facts(300) -> type-and-path-facts(400, type refs only) -> path-syntax-facts(400, NEW split) -> receiver-attribute-and-marker-facts(450) -> profile-owned-grammar-tables(450, node-kind tables) -> profile-language-branch-capabilities(400, NEW split) -> typed-mutation-binding-gaps(300) -> tier2-signature-and-visibility-facts(450) -> unresolved-import-and-parallel-helper-rules(400).

      Key R2 design changes:
      1. W0 = Option B. The shared extraction walk (ast/fingerprints.rs CallableMetricsTracker, runs for every profile incl. tier-2) records per-callable call sites (callee name, line, arg count, keyword names, forwarded-parameter slots) from profile-declared SyntaxGrammarSpec call syntax, replacing hardcoded call_arity and NodeDetailKey::CALL_ARITY (one closed key swap in acdd-core contracts/facts.rs, bounded + FACT_LIMIT_EXCEEDED). Lints join sites to resolved calls through edge_occurrences lines (edges PK dedups pairs), so repeated calls keep their own facts. Option A (facts on Reference -> Edge) rejected: ~10 extra persistence/codec/linker files, edges PK drop risk. CallSiteReader + 3 text scanners + signature_return_annotation deleted; registry stops passing sources to test_only_param.
      2. Types vs paths split: type refs persisted structurally (structure lost in text); path segments come from profile-declared path syntax (separators/relative roots/module-root files) with one profile-owned segmenter, not persisted on Reference (separators are lossless lexical data; avoids Reference churn).
      3. D3: acdd-core file_roles path conventions are NOT moved (stay AR-008 owner and the acdd-state budget fallback); no FileRoleConfig plumbing; profiles add symbol-level test roles only. classify_path callers unaffected.
      4. W2 census fixed: assertion_stats.rs, weakened_helpers.rs, models/details.rs (cfg-test evaluator, schema derive, tool, is_macro_use_module, attribute_lines), one new closed NodeDetailKey for attribute roles, dead_tails/graph.rs .tests. check, context.rs in scope; #1410 recorded as already closed (string_literal.rs skips extras).
      5. W3 split: node-kind tables (fingerprints 107, bindings 110, declarations 29, visitor 53, relations 17, + mod/parse/search/delta 9 = 325 -> 0) and language branches (99 prod language-id lines in 14 shared files -> 0; exclusions syntax.rs, arch/**, unused_public_api/** dropped; models/tags.rs id registry and scanner component ecosystem labels outside the invariant).
      6. W5 (D4): unsupported languages go into existing RuleCatalogEntry.description; wire shape and src/format/lint.rs unchanged.
      7. W6 reuses LanguageProfile::is_stdlib, DependencyRegistry::{classification, declares_for_path, nearest_manifest_scope_for_path}, and persisted resolution_coverage external occurrences; RuleDecl/BuiltinRuleId/RuleOption in crates/acdd-lint/src/settings/decl.rs (D2); consumers include db/lint/eval.rs and tests/core/arch_lint/registry_and_examples.rs.
    - 'Coordinator decision resolving W1 blocker #2184 (option a): admitted the 8 sequential consumer/choke-point files (ast/declarations.rs, ast/visitor/declaration.rs, db/lint/types.rs, db/lint/catalog/tests.rs, db/lint/hygiene/unused_public_api/signatures.rs, db/symbols/inspect.rs, tests/core/storage_batches/catalog_semantics.rs, tests/receivers/rust/value_flow/binding_facts.rs) into type-and-path-facts scope in the run spec and synced onto the run branch; W1 worktree rebased cleanly. Note: decorated Python return_type mcp test failures and all-languages Java coverage failure from #2183(6) were reproduced pre-existing on W0 and will be tracked for remediation before run_tests (polish / follow-up).'
    - 'Coordinator decision resolving W1 R2 blocker: admitted crates/acdd-index/src/db/symbols/search/query.rs, crates/acdd-index/src/db/symbols/search/projection.rs, and crates/acdd-core/src/config/constants.rs (ENGINE_SCHEMA_VERSION bump if persisted shape changed) into type-and-path-facts scope in the run spec; synced and rebased W1 cleanly. Proceed with all #2186 and #2187 fixes.'
    - 'Coordinator decision: admitted tests/incremental/directory_slice.rs (use ENGINE_SCHEMA_VERSION constant) and tests/mcp/context/entrypoints_and_delta.rs (assert return_type text) into type-and-path-facts scope; synced and rebased W1 cleanly. Make both 1-line fixes, run acdd verify and submit --action pass.'
    - 'Coordinator decision: admitted final 3 remaining modified sequential files (ast/scope_analysis.rs, ast/visitor/model.rs, db/lint/registry.rs) into type-and-path-facts scope; synced and rebased W1 cleanly. Re-claim, verify, and submit.'
    - 'Coordinator decision: admitted tests/commitment_integrity/disk_index.rs (update UnsupportedSchemaVersion 17->18 and PreviousSchemaVersion 15->16 after ENGINE_SCHEMA_VERSION bump) into type-and-path-facts scope; synced and rebased W1 cleanly. Re-claim, update those 2 lines, run acdd verify and submit --action pass.'
    - 'Coordinator decision resolving W3 #2217/#2218 Python ''me'' receiver vs implicit_static_python: follow actual Python descriptor semantics — undecorated class methods with >=1 positional parameter bind their first parameter as the instance receiver (regardless of whether named self, me, or value); @classmethod binds its first parameter as class receiver; @staticmethod has no receiver. Reconcile the legacy implicit_static_python row in tests/linker/method_semantics/payload_and_dispatch.rs (is_static: true -> false) and add a me.x = v row. Keep budget within 450 net prod LOC (delete/simplify duplicates first; escalate with measured figure before submitting if over 450).'
    - 'BUDGET OVERAGE REQUEST for profile-owned-grammar-tables.build: exact post-rustfmt net production LOC is +1204 vs max_net_loc=450 (+754 over). Breakdown: tracked crates/ +1843/-891 (+952 net), untracked new files syntax_roles.rs (162) + python/syntax_operations/grammar.rs (135) (+297), minus inline test additions in crates/ (languages/mod.rs +38, ast/mod.rs +7) = +1204 net prod LOC (tests/languages/ +42 excluded). Cause: replacing 3 dense shared match tables with 15 rustfmt-formatted per-profile static MetricsGrammarSpec/BindingGrammarSpec/SyntaxGrammarSpec tables, typed schema/bitflags/validation in languages/types/{grammar,syntax_roles}.rs, and leaf-safe CompiledSyntaxGrammar caller threading. All touched files <= 1000 LOC (grammar.rs 938, python/mod.rs 925, rust/mod.rs 990, routes/bindings.rs 994), 0 production grammar node-kind literals remaining in target shared AST modules, 0 lint errors across all 6 touched scopes, 0 duplicates, 0 dead_tails. Holding acdd submit until approved_max_net_loc decision is posted.'
    - '{"approved_max_net_loc": 1200, "reason": "Verified legitimate 15-profile declarative table expansion: 307->0 grammar node-kind literals across fingerprints/bindings/declarations/relations/visitor, -891 shared lines deleted, +1834 rustfmt-formatted static MetricsGrammarSpec/BindingGrammarSpec/SyntaxGrammarSpec tables + 2 leaf modules (syntax_roles.rs 162, python grammar.rs 135). 0 lint errors, 0 duplicates, 0 dead_tails, 0 clippy warnings, all files <=1000 LOC, zero speculative layers."}'
    - 'BUDGET OVERAGE REQUEST (Round 2 fixes for #2228/#2229): exact post-rustfmt net production LOC is +1282 vs approved #2227 max 1200 (+82 delta). Breakdown: tracked crates/ +1982/-941 (+1041), new files syntax_roles.rs (166) + python/syntax_operations/grammar.rs (134) (+300), minus inline test lines in crates/ (languages/mod.rs +52, ast/mod.rs +7) = +1282 net prod LOC (tests/ and docs/ excluded). Delta (+87 over r1 1195) is strictly from closing #2228/#2229: ast/search Comment/StringSkeleton flags, html/toml/yaml SyntaxGrammarSpec tables replacing pattern_wrapper overrides, LanguageProfile::syntax_grammar_spec_for_language for Vue TS/TSX/JS parity without duplicating tables, Go fragment_probe + expression_wrappers + expression_list + callable_scopes, anonymous logical_ops validation, minus reverted metrics drift. All R2 checks green (clippy 0 warnings, lint 0 errors across all scopes, duplicates/dead_tails 0, ZERO_SUBSTRING_HEURISTICS in ast/, docs check OK, 295/295 languages tests excl. pre-existing PF-006 popular.rs, 5/5 ast_search, 2/2 core fingerprint, TMP 77==77). Holding acdd verify/submit pending updated approved_max_net_loc (e.g., 1290).'
    - '{"approved_max_net_loc": 1290, "reason": "W4 R2 fixes for #2228 and #2229 added +87 net prod LOC (Go expression_wrappers/expression_list, ast/search KindFlag, callable_scopes, logical_ops validation, html/toml/yaml declared specs). Actual net prod LOC is +1282."}'
    - '{"approved_max_net_loc": 1400, "reason": "W4 R3 fixes closing #2232 (restored base fingerprints.rs kinds for Java/Kotlin/C#/PHP/Ruby/C/C++ and PHP arrow_function scope boundary) and #2233 (KindFlag::SearchLiteral, exact Vue grammar wrapper routing, regression matrix, optional-feature guards). Actual net prod LOC is 1336 excl. inline tests (1395 raw incl. inline tests)."}'
    - '{"decision": "Resolve W4 impl_review #2249 as deferred non-blocking follow-ups", "items": ["typescript/metadata.rs compile_cached requires changing LanguageProfile::metadata signature to accept SyntaxContext (out of W4 scope; deferred to W5/polish)", "JS and TS share identical wrapper tables; Vue JS vs TS grammar routing error assertion is verified in tests/languages/profiles.rs", "arch_review R4/R6 Opus verified byte-identical 9-language statement skeletons & edges vs dd221198, commitment_integrity 13/13, languages 295/295 (excl. pre-existing PF-006 popular.rs:291), lint/duplicates/dead_tails all 0, #2245 dead doc_comment removed (-10 LOC, net_loc 1356/1400)."]}'
    - '{"approved_max_net_loc": 650, "reason": "W5 moves lang-python visitor logic into VisitHook + python/syntax_operations/visit.rs, adds ProfileFlags + unified profile_owners table, and removes all remaining shared-zone language-id literals across ast/ and db/. Actual net prod LOC is +610. For ARCH-NO-HARDCODED-LANG-SQL-IN-GENERIC homonym at db/traversal/types.rs:176 (GraphQueryOp::Sql), choose option (b) leaving db/traversal/ out of the sql rule scope without adding exclude_paths."}'
    - '{"approved_max_net_loc": 850, "reason": "ACDD verifier counts .acdd/lint/rules.yaml (+199 lines for the 18 new ARCH-NO-HARDCODED-LANG-* rules) in net_loc alongside crates/acdd-index/src/ (+629). Actual verified net_loc is 829; lint 0 warnings across 126 rules."}'
    - '{"decision": "Accept W6 with 2 deferred items", "deferred": ["Entry-API mimic (user type with entry(&self)): requires persisted entry fact format change across Rust/Python/TS linkers (architect decision)", "Captured alias with shadowed root (let x = a; |a: Row| x.name = 1): requires separate fix without regressing payload patterns over owned parameters"], "completed": ["Some(mut row) and for mut item bindings", "TypeScript class_static_block scope", "HashMap/BTreeMap get_mut and Option::as_mut typed stores", "Typed closure parameter linking", "Owned-copy extraction no-leak guarantee"], "net_loc": 73}'
    - '{"approved_max_net_loc": 500, "reason": "W7 adds clean typed signature_facts.rs and language_support.rs for 6 Tier-2 languages (Go, Java, Kotlin, C#, PHP, Ruby) with 0 lint warnings across 126 rules. Actual verified net_loc is 471 vs 450 (+21)."}'
    - '{"approved_max_net_loc": 580, "reason": "W7 R2 cleanly fixed all #2276 and #2277 findings (canonical decorator_kinds/decorator_containers, LanguageProfile::normalize_decorator, cached Ruby visibility sections, PHP test_classes, Kotlin Pick::After(\":\"), SQL catalog coverage, live Go/Java pass_through & TS decorators selector tests). Actual verified net_loc is 558."}'
    - '{"approved_max_net_loc": 520, "reason": "W8 R2 cleanly closed #2287 and #2288 (malformed manifest suppression, nearest-manifest precedence, C++ stdio.h fix, narrow workspace_names, parallel_helpers in_scope/owner count/empty diff_paths, eval_single_fixture manifest loading + 13/13 unresolved_import & 4/4 parallel_helper examples, RequiredFact::EcosystemManifest, website tables). Actual net prod LOC is ~468."}'
    - '{"decision": "Skip macOS SSH verification per user approval (host maxos 100.127.146.116:22 timed out)", "linux_head": "b81fb181", "linux_status": "green (clippy --workspace --all-targets -D warnings, rustfmt --edition 2021, docs check, validate, all workspace tests incl. mode_aware_read 1/1, tmp_leaks 77==77)"}'
    deferred_findings:
    - 'W1 non-blocking blueprint observations from #2183: actual reference/expression separator normalization in symbol_path_name and the expression-only callers of clean_type_name belongs to path-syntax-facts. The coverage expression spelling used in duplicates provenance is part of that follow-up seam. The requested Python/TypeScript dotted arch rows have no W1 IMPL_TRAIT producer. Bind those rows to the first real profile/arch ingress or correct the W1 blueprint fixture rather than seeding synthetic impl records. The already confirmed W0 decorated Python return_type and all-languages Java coverage failures carry forward under #2185.'
    - 'W1 arch_review R2 PASS (candidate c50a7839). Deferred (C): (1) AGENTS.md type-reference bullet + docs/architecture/indexing.md omit return_type from the {text, expr} list. R2 now persists it structurally, so fix this in the documentation scan. (2) ast/declarations.rs return_annotation strips the '':'' ''-'' ''>'' introducers. The vocabulary could become profile grammar (path-syntax-facts). (3) duplicates/provenance.rs keeps the self/super/crate roots and strip_trait_generics on coverage-expression text in db/ (pre-existing; path-syntax-facts). (4) The cfg(test) Node::apply_semantic_meta restores receiver_type with expr Unknown.'
    - 'W1 arch_review R3 PASS (2de88716). Deferred (C): (1) provenance.rs load_shadowed_paths arms 4 and 5 join every module/import/dependency row against every same-file impl node, a cross product that UNION dedupes. Prefer an EXISTS impl filter. (2) shadows_std_root''s profile-separator rsplit in db/ should fold into the path-syntax-facts reference-path segments. (3) self/super/crate and strip_trait_generics belong to path-syntax-facts (#2195). (4) The docs return_type {text, expr} omission belongs to the documentation scan.'
    - 'W2 arch_review R1 PASS (af21446c). Deferred (C): (1) Most shared sites use the cross-language helpers last_any/head_any/split_last_any/dotted_any (the union of compiled separators) even where the node language or path is known: dead_tails/graph.rs wire_reference_expression computes the syntax but takes the tail via last_any; design_depth/mod.rs, unused_public_api facts.rs/mod.rs, semantic_context preparation/return_projection/type_resolution. This matches today''s behavior because only rust/cpp declare ''::''. Add a member-access token to TypeSyntax so per-language segmentation can split ''self.x'' too, then keep the _any helpers only for docs/selectors/unknown-language text. (2) value_flow/types.rs keeps the old name with ''pub(in crate::linker) use dotted_any as import_path''. Import dotted_any directly at the 22 callers. (3) framework_relations.rs:130 ''let Some(macro_head) = Some(head_any(..)) else { continue }'' has a dead else branch. (4) DependencyRegistry::package_for_file reads the library name only for LanguageFamily("rust") via rust_package_for_path. Move it into a manifest-parsed package name per family. (5) unused_public_api facts.rs still hardcodes the Cargo target conventions build.rs, src/main.rs and src/bin/ in is_bin_or_build_path and collect_build_script_files (pre-existing). Route them through the DependencyRegistry sibling-target facts before profile-language-branch-capabilities drops the unused_public_api/** rule exclusion. (6) Rust patterns::path_without_generics remains. It is AST-backed inside the Rust profile, so INV-FACTS-AT-EXTRACTION holds. The slice''s ''replace by profile path facts'' wording is non-blocking. (7) RelativePath.{root,kind,depth} are read only by in-crate tests. (8) Coverage gaps for impl_review: tests/linker qualified-name rows, the inline-module pub(in) row, and the Go/Java no-root-file seam assertion (it currently checks only the absence of go.mod).'
    - '[C] #2186 dotted Python/TypeScript architecture rows do not exercise impl_node_satisfies_selector''s textual fallback because it requires a persisted impl_trait, which is Rust-only in this slice. No independent blocker for that missing row. Carry forward #2195/#2197 return_type documentation reconciliation and the existing provenance SQL cross-product cleanup as nonblocking follow-ups.'
    - 'W2 arch_review R2 PASS (50a011e3). Deferred (C): (1) duplicates/types.rs:122 still compares LanguageFamily("rust") in db/traversal to gate restriction_admits. Move restricted visibility to a profile-declared fact or capability (tier2-signature-and-visibility-facts or profile-language-branch-capabilities). (2) unused_public_api naming.rs keeps the ''/src/'' prefix fallback in pkg_scope_for_path and crate_ident_for_lib when no manifest scope exists (pre-existing, moved). Replace it with an explicit unknown-scope state when the unused_public_api rule exclusion is dropped. (3) The builder''s candid gaps: Mutates edges are not visibility-gated, so pub(in) legal writes are trivially kept. No persisted Mutates/field_leak row exists across the src/x.rs, src/x/mod.rs, and inline layouts; only the restriction_admits unit matrix covers it. Impl review should judge that coverage. reachability.rs keeps the contains(''.'') and NOT GLOB ''*.*'' filters as member-call exclusions, not splitting. (4) canonical_namespace collapses src.lib and src.main into one namespace. This can slightly widen admission between the bin and lib crates of one package (fail-open for hints only). (5) TypeSyntax::last hardcodes ''.'' as the member-access token. Fold it into a declared member-access token (see #2201 (1)). (6) package_for_file picks the min() of own_packages for non-Cargo scopes with several names.'
    - 'W2 arch_review R3 PASS (323b0c5a). Deferred (C): TypeSyntax::without_generics now enters its slow path for any ''/'' and reads ''/*'' and ''//'' as comment trivia. This is right for Rust, but duplicates/provenance.rs external_import_target also feeds non-Rust external import subjects through it, so a subject containing ''/*'' would be truncated (theoretical). Consider gating comment trivia on a profile-declared comment syntax (W3 profile-owned-grammar-tables).'
    - 'W3 arch_review R2 PASS (7ab66854). Deferred (C): (1) Python, TypeScript, Java and Kotlin normalize_decorator repeat the same ''@'' strip, and python is_static_decorator repeats it again. Use one shared helper or an ''@'' default. (2) The LanguageProfile::receiver default still lists self/this/cls. (3) The Rust linker callback_receiver keeps a Promise then/finally arm that repeats the TypeScriptLinker arm; move it out of Rust. (4) In shallow_module, has_receiver also treats Rust Type::m path calls as receiver calls, and the parent closure allocates a String on every comparison. (5) The attribute_roles list in indexing.md omits pass_through_exempt; route this to the docs scan. (6) The Python role test lives in models/details.rs. (7) The Python map_or/then lookalike row does not discriminate. (8) linker/html/templates.rs:340 still strips ''@'' from decorators.'
    - |-
      W4 arch_review R4 (ls006-w4-arch-reviewer-r4): PASS on candidate tree 8a8b809c. These follow-ups are non-blocking (C-class):
      1. Hot-path lookup, partly closed. ctx.syntax replaced the per-node compile_cached calls in the Python and Rust hooks. TS still resolves the grammar per call through grammar::syntax_for_language in extract_mutations (typescript/mod.rs:566, runs on every node), extract_relations and relate_signature_types (541/933, once per declaration), and the method branch of extract_routes_with_typed_projections (596). Each call is a thread-local cache hit. Proposed fix: TS overrides syntax_grammar_spec_for_language with spec_for_language so the visitor's ctx.syntax resolves to the exact JS/TS spec, then the hooks read ctx.syntax and grammar::syntax_for_language can go.
      2. Kotlin signature correction has no receipt. signature_bodies=[function_body] makes the generic SignatureBody fallback cut Kotlin top-level block-body function signatures. dd221198 stored the whole body (up to 512 chars) as the signature, for example "fun w(a: Int): Int {\n val local...". The candidate stores "fun w(a: Int): Int". This is a correction; the coordinator should receipt it as one under AC-04.
      3. Search-anchor literal residue. The dd221198 substring heuristic also excluded these kinds, which no profile declares and which are not under a declared container: Ruby string_array (%w[]), C# verbatim_string_literal/interpolated_string_expression, Java string_interpolation/template_expression, and Bash/PHP heredoc_start/heredoc_end delimiters. The only effect is a few extra required anchors, which can cause narrow false negatives on the pre-filter. Declare them as search_literal_kinds when these profiles are next touched. The sweep script is at .acdd/tmp/arch-r4-litsweep.sh.
      4. PHP binding inconsistency predates this task. At dd221198, `$f = fn($x) => $x ? 1 : 2;` did not bind $f, while `$f = fn($x) => $x;` did. The candidate binds $f in both cases, with the same rebindings. Neither PHP nor Ruby declares callable_values (arrow_function, lambda). Base nominally excluded lambda-valued LHS for them, but the observed outputs agree. Decide whether callable_values should be declared for PHP and Ruby.
      Parity evidence: dd221198 was rebuilt with --all-features. The 9-language fixture at .acdd/tmp/arch-r4-fx covers bash, cpp and/or with qualified ids, kotlin when and locals, python match, js switch default, ruby block, json, java, and php. statement_skeletons are byte-identical, the edges are identical, and node metrics are identical except items 2 and 4.
    - |-
      W5 arch_review (ls006-w5-arch-reviewer) PASS on candidate dfaeae08. Non-blocking follow-ups (outside the enumerated W5 consumers; blueprint gaps, not builder defects):
      1. crates/acdd-index/AGENTS.md now says shared zones contain 'zero direct feature-gated profile calls'. That overstates the live code. Direct cfg(lang-*) references to language modules remain in shared zones: ast/scope_analysis.rs (LanguageAnalysis Python/Rust/TypeScript collector variants, plus root.kind()=="module"), pipeline/cold.rs:247 and pipeline/delta_hydration.rs:131 (rust::macros::project_cross_module_macros), linker/mod.rs:739-820 and linker/indexing.rs (rust forwarding/members, typescript members), and linker/framework/framework_relations.rs:4-373 (lang-html registries). The documentation scan should narrow the wording to 'zero hardcoded language-id literals', or a later task should route these through profile_owners/VisitHook.
      2. Language branches through typed LanguageId variants are not caught by ARCH-NO-HARDCODED-LANG-*. They remain in pipeline/invalidation.rs:183/523/548 (Python), db/writer/graph_persistence.rs:411 (Python), typed_facts/catalog.rs:80 (Python), typed_facts/flow_store.rs:341 (Javascript), db/writer/mod.rs:635 (Html), ast/route_includes.rs:296 (Python) and pipeline/delta_hydration.rs:151 (Rust). All predate W5; W5 adds only two LanguageId::Markdown.as_str() swaps (db/facade/hook_facts.rs:78, db/lint/eval.rs:392). INV-SHARED-CODE-LANGUAGE-FREE is not complete until they become profile flags.
      3. LanguageProfile::match_manifest_entrypoint(&self, python: bool, ..) carries a language-named bool, inherited from the DependencyRegistry entrypoint DTO, into the generic trait. Rename it to a neutral role when that DTO is next touched.
      4. Test rows: the W5 matrix comment says 'TypeExpr display', but no TypeExpr assertion was added. The codec rows for tags 3/4/5 exist in typed_facts/binary.rs tests. The slice edge case 'adding a go literal in ast/ fails lint' relies on the live lint receipt; there is no tests/core/arch_lint row.
    - 'W6 arch_review (C, non-blocking): places.rs restating() compares the closure parameter''s raw declared type text with the outer parameter''s (o.ty == ty). ''&mut Acc'' vs ''&mut crate::Acc'' or a whitespace variant therefore won''t link. Comparing structured TypeExpr facts (type-and-path-facts seam) would be sturdier. Also, the captured_shadow source row in tests/languages/extractors.rs has no expected row; when #2262 item 2 lands, pin its attribution there.'
    - 'W6 arch_review r2 (C, non-blocking): (1) RustLinker::collection_item now yields V for RustDeref{HashMap|BTreeMap|IndexMap,(K,V)}; correct for the ELEMENT_SEGMENT store path (resolution/context.rs:159), but semantic_context/return_projection.rs:101 also uses it for a user method returning a bare ''Item'' on a map receiver (rare extension-trait case), which would now type V instead of (K,V). Consider a store-specific payload hook if that path ever matters. (2) places.rs Origin::Owned treats ''let mut c = a.f'' as an owned copy even when field f has a reference type (&mut T); the write is then dropped at extraction (false negative only, no misattribution). (3) restating() still compares raw type text (see earlier note).'
    - '{"owner":"coordinator / polish","items":["W5 pre-existing coverage SQL alias mismatch in crates/acdd-index/src/db/reader/{inspect,diagnostics}.rs: resolve the c.status/c.reason_id references against cov. Reproduced no such column: c.status in coverage_owner_attribution and rust_dynamic_callback_and_zero_false_shadowing_matrix. Rerun both at polish.","popular.rs:291 is pre-existing PF-006 68c6844f and is excluded from W6 review findings.","Carry forward #2262 Entry-API mimic and captured alias with a shadowed root."]}'
    - 'W6 arch_review r3 (non-blocking, for impl_review/polish): (1) tests/linker/value_flow.rs encodes direct_local (let mut o: Option<Item> = None; o.as_mut().unwrap().name = 1) as an exact-matrix NEGATIVE (no Item.name row), although the slice edge case ''typed Option<Foo> -> Mutates Foo.x'' reads as covering typed locals and #2267 listed it among missing edges; impl_review should confirm whether this is an accepted limitation or a remaining claim gap. (2) RefQuery::read_at treats Mutates column==0 as ''no column'' sentinel and reads bindings to end of line; a same-line later rebinding (x.a = 1; let x = y;) could be seen — bounded, acceptable. (3) rust typing::applied_path and python stored_python_type_expr share a Path->Named/Applied recursion shape (below the 5-line clone threshold, per-language hooks); fold into a shared TypeExpr helper if a third language needs it.'
    - 'Non-blocking deferred note (W8 impl_review R3): In tests/core/arch_lint/registry_and_examples.rs (parallel_helper_and_unresolved_import_report_by_scope_floor_and_manifest_matrix), the ''manifest-less language'' row uses src/main.cpp (#include "gone.h"), which stays silent because C/C++ quoted includes are internal and lang-cpp is not a default feature, whereas Ecosystem::from_family("cpp") is Some(Ecosystem::CCpp). Switching that row to a default-feature manifest-less language that emits imports (e.g., bash ''source missing.sh'' or proto ''import "missing.proto"'') would directly exercise the Ecosystem::from_family(family.0).is_none() branch in unresolved_imports.rs:69.'
    - 'Pre-existing (untouched by LS-006): crates/acdd-index/src/linker/mod.rs:754-758 inserts Rust forwarding package_exports under a cfg(feature=lang-rust) LanguageId::Rust key in the shared linker; candidate for a profile-owned package_exports capability in a future INV-SHARED-CODE-LANGUAGE-FREE follow-up. Non-blocking.'
  metrics_summary:
    decisions_count: 22
    deferred_findings_count: 16
    failed_traces: 13
    passed_traces: 73
    task_receipts_count: 9
    tasks_cancelled: 0
    tasks_completed: 9
    tasks_total: 9
    total_claims: 126
    total_review_cycles: 8
    total_traces: 91
---

# LS-006: Language facts layer, syntax-free shared code, and tier-2 language parity

The language profiles already parse the AST, but shared code then re-parses text and guesses syntax. A read-only survey of `dev` after `LS-005` wave 2 found these families outside `languages/<lang>/` and the per-language linkers:

| Family | Examples | What breaks |
|---|---|---|
| Call arguments | `db/lint/design_depth/universal.rs` `scan_paren_args`, `find_call_open_paren`, `parse_call_args_on_line` (source re-reads); `ast/fingerprints.rs` `call_arity` (hardcoded callee fields, fewest arity per name, straight-line callables only) | lifetimes and char literals open fake strings; `a < b` breaks bracket depth; multi-line calls return nothing; `kw=value` is a Python-only rule; one unreadable call drops the callable |
| Return types | `db/writer/ingest.rs` `signature_return_annotation` (`->`, `:` for TS/JS only, ` where `) | Go/Java/Kotlin/C# return types are never found, although `SymbolMetadata.return_type` exists |
| Type names and generics | `linker/model/types.rs` (`strip_trailing_generics`, `strip_rust_references` applied to every language, `receiver_type_name`), `db/lint/arch/edges.rs` `clean_type_head`, `db/lint/arch/contracts.rs` and `design_depth/mod.rs` `split('<')`, `duplicates/provenance.rs` (Rust std roots and prelude traits), `typed_facts/bundle.rs`, `value_flow_core.rs` `clean_type_name` | five cleaners with different results; Python/TS dotted names never match `arch` rules |
| Paths and separators | `::` splitting in `dead_tails`, `unused_public_api` (Rust-only package and local facts), `semantic_context`, `value_flow`, `resolution`, `framework`, `symbols/inspect.rs`, `arch/contracts.rs`, `design_depth/mod.rs`, `duplicates`, host `seam.rs` (module root files hardcoded for Rust/Python/JS) | Rust and C++ `::` collide; Go/Java module roots are missing |
| Receivers | `ast/relations.rs` `member_access` (`self.`/`this.`/`cls.` prefixes), `implicit_fields`, `member_segments`; type-reference skip lists; `fingerprints.rs` identifier lists | receivers not named `self`/`this` are missed although `receiver_name` exists |
| Attributes and test markers | `models/details.rs` (`#[cfg(test)]` evaluator, `#[derive(`/`#[serde(`/`#[clap(`, `#[tool`, `#[macro_use]`, attribute-line counting), `db/lint/hygiene/assertion_stats.rs` and `weakened_helpers.rs` (skip markers, assertion lists, comment prefixes), `.tests.` qualname check in `dead_tails` | Rust-only semantics for test scope and wire schemas; Java/Kotlin/C#/Ruby assertions unknown |
| Node kinds and language branches | `ast/fingerprints.rs` (107 kind literals), `ast/bindings.rs` (110), `ast/declarations.rs` (29), `ast/visitor/` (53 kind literals, 23 language-id lines and direct `lang-*` feature-gated profile calls), `ast/relations.rs` (17), `ast/mod.rs`, `ast/parse.rs`, `ast/search/anchors.rs`, `pipeline/delta_frontiers.rs` (19 language-id lines), `db/writer/graph_persistence.rs`, `db/lint/syntax.rs`, `linker/mod.rs`, Rust-only `TypeExpr` variants matched in shared code | every new grammar needs edits in shared modules |
| Method-name semantics | `linker/value_flow/evaluate.rs` `collection_callback` (Rust and JS names in one list), `map_or`/`then` fallbacks | a Python or Kotlin method with the same name is mistyped |

Existing facts to extend instead of re-deriving: `SymbolMetadata` (`params`, `param_types`, `return_type`, `receiver_name`, `receiver_type`, `decorators`, `is_public`), `CallableSignature`, the per-callable metrics walk in `ast/fingerprints.rs` (runs for every profile), `NodeDetailFlags`, `SyntaxGrammarSpec` declarative tables, `LanguageProfile::is_stdlib` with `DependencyRegistry` manifest dependencies, and the `LanguageProfile` / `ProfileLinker` hooks (`test_role`, `entrypoint_role`, `classification_for_path`, `normalize_import`, `callback_receiver`, `script_receiver_syntax`, …). `LS-005` task `binding-aware-mutation-and-value-flow` already moves writable-place, projection, and binding-site facts into the profiles; this milestone covers the rest.

Once shared code reads profile facts, the same layer extends to the other supported languages. Only Rust, Python, and TypeScript supply the facts most built-in rules need. Go, Java, C#, Kotlin, PHP, and Ruby run on the generic grammar engine and lack params, return types, explicit visibility, test roles, and decorators. As a result `pass_through`, `field_leak`, and `test_only_param` report nothing for them, and because a missing `is_public` counts as public for those languages, `dead_tails` roots every declaration and is effectively blind. TypeScript decorators become reference edges but never reach `metadata.decorators`, so `decorators:` selectors miss them. The same facts unlock two rules that catch common agent mistakes in every language: imports that resolve to nothing and are not declared in the manifest (hallucinated packages and APIs), and parallel helpers whose callee set duplicates an existing owner.

Non-goals: no new languages, no declarative `.scm` extraction engine (see the [declarative queries study](../backlog/PLAN-002-declarative-tree-sitter-queries-study.md); this milestone makes the profile the single owner that such an engine could later back), no CLI/MCP surface change, and no value-flow or mutation extraction for the tier-2 languages (those stay Rust, Python, and TypeScript, listed as unsupported in the affected catalog entries). Corrected lint results are recorded in `CHANGELOG.md`.

## Tasks in this milestone

The tasks run in one linear chain because each later task builds on the facts the earlier ones introduce. Owner decisions for this plan are recorded on the run blackboard (#2163): the `LN-005` language-hardcode rule stays removed and `ARCH-NO-HARDCODED-LANG-*` enforces the invariant (D1), `crates/acdd-lint/src/settings/` is admitted for the two new rules (D2), `acdd-core` file-role path conventions stay the `acdd-state` budget fallback and are not moved (D3), and unsupported languages are listed inside the existing catalog `description` text, so the catalog wire shape and `src/format/lint.rs` stay unchanged (D4).

### task: call-site-and-signature-facts

```yaml
task_ref: call-site-and-signature-facts
target: Record each call site of a callable (callee name, line, argument count, keyword names, and which arguments forward the caller's own parameters) during the shared extraction walk using profile-declared call syntax, replace the hardcoded call-arity fact, read return types only from typed signature facts, move pass_through, test_only_param, and the writer onto those facts, and delete scan_paren_args, find_call_open_paren, parse_call_args_on_line, the source-reading call-site reader, and the signature-text return-type scanner
scope:
- crates/acdd-core/src/contracts/facts.rs
- crates/acdd-index/src/languages/
- crates/acdd-index/src/semantic/
- crates/acdd-index/src/ast/
- crates/acdd-index/src/linker/model/contracts.rs
- crates/acdd-index/src/db/writer/
- crates/acdd-index/src/db/lint/
- tests/languages/
- tests/linker/
- tests/query_context/
- tests/core/arch_lint/
- docs/architecture/indexing.md
- docs/adr/
- docs/reference/
- crates/acdd-index/AGENTS.md
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-006-language-fact-20261219004444-2163599-1
  node_cursor: root:call-site-and-signature-facts.deliver
  gate_id: deliver
  worker_id: ls006-w0-deliver-reviewer
  claim_revision: 1
  contract_revision: 1
  candidate_tree: a6fd9755260f80101aa8f70094fe8e9721c4d28a
  committed_oid: 7a8a1ac31914b8bb8e5fe090f59695fe8790c4ff
  accepted_at: 2026-12-19T03:25:44.847Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~300` net prod LOC. Record the language facts layer in an ADR in this task. The `details.params` fact keeps one slot per formal parameter named by its own pattern: a JavaScript default-valued destructuring parameter (`{ a } = defaults`) is named by its pattern, not its default value, and a Rust `ref mut x` slot keeps its full pattern; a per-language row in an existing profile matrix asserts `params` (blackboard #1159, #1163, #1164). Moving `pass_through` onto call-site facts also closes the AR-009 integration edges deferred by owner decision (AR-009 blackboard #1808, #1809): fixed-argument detection must use the call site that resolved to the delegate, not any same-named call (a Python local-annotation call must not count), and `delegate(x, x)`, which only forwards `x`, is still a pass-through; add both as eval rows. Several calls from one caller to the same callee each keep their own facts.

### task: type-and-path-facts

```yaml
task_ref: type-and-path-facts
target: Have each profile emit normalised type references (base name, path segments, generic arguments, reference and mutability flags) for parameter, receiver, and return annotations, and replace the five type-name cleaners and the generic-stripping sites in the linker, arch rules, field_leak, duplicates provenance, typed facts, and value-flow core with those facts, with standard-library roots taken from LanguageProfile::is_stdlib
scope:
- crates/acdd-index/src/semantic/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/linker/
- crates/acdd-index/src/typed_facts/
- crates/acdd-index/src/models/
- crates/acdd-index/src/db/lint/arch/
- crates/acdd-index/src/db/lint/design_depth/
- crates/acdd-index/src/db/traversal/duplicates/
- crates/acdd-index/src/db/writer/
- crates/acdd-index/src/ast/declarations.rs
- crates/acdd-index/src/ast/scope_analysis.rs
- crates/acdd-index/src/ast/visitor/declaration.rs
- crates/acdd-index/src/ast/visitor/model.rs
- crates/acdd-index/src/db/lint/registry.rs
- crates/acdd-index/src/db/lint/types.rs
- crates/acdd-index/src/db/lint/catalog/tests.rs
- crates/acdd-index/src/db/lint/hygiene/unused_public_api/signatures.rs
- crates/acdd-index/src/db/symbols/inspect.rs
- crates/acdd-index/src/db/symbols/search/query.rs
- crates/acdd-index/src/db/symbols/search/projection.rs
- crates/acdd-core/src/config/constants.rs
- tests/languages/
- tests/linker/
- tests/query_context/
- tests/core/arch_lint/
- tests/core/storage_batches/catalog_semantics.rs
- tests/receivers/rust/value_flow/binding_facts.rs
- tests/incremental/directory_slice.rs
- tests/mcp/context/entrypoints_and_delta.rs
- tests/commitment_integrity/disk_index.rs
- docs/architecture/
- docs/reference/
- crates/acdd-index/AGENTS.md
depends_on:
- call-site-and-signature-facts
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-006-language-fact-20261219004444-2163599-1
  node_cursor: root:type-and-path-facts.deliver
  gate_id: deliver
  worker_id: ls006-w1-deliver-reviewer
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 2de887161a1301a466bdf9df7445a24ca5711984
  committed_oid: 6f704c8b499408a1fcf07f434f7e7a0e4b1bfd0f
  accepted_at: 2026-12-19T06:16:29.614Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC. The `LS-005` binding-aware `Mutates` gaps that need these type facts are delivered by `typed-mutation-binding-gaps`. The `TypeTarget` collection and sequence helpers move beside their only consumer in type resolution (blackboard #1198).

### task: path-syntax-facts

```yaml
task_ref: path-syntax-facts
target: Have each profile declare its path syntax (separators, relative roots, module-root files) as data with one profile-owned path segmenter, replace the shared separator-splitting sites in dead_tails, unused_public_api, semantic_context, value_flow, resolution, framework relations, symbols, arch contracts, design_depth, duplicates, and delta hydration, make unused_public_api and duplicates package scoping generic over manifest facts instead of Rust-only helpers, and have host seam resolution take module-root files from an acdd-index accessor
scope:
- crates/acdd-index/src/languages/
- crates/acdd-index/src/linker/
- crates/acdd-index/src/db/
- crates/acdd-index/src/pipeline/delta_hydration.rs
- crates/acdd-index/src/models/
- src/state_bridge/code_domain/seam.rs
- tests/
- docs/architecture/
- docs/reference/
- crates/acdd-index/AGENTS.md
depends_on:
- type-and-path-facts
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-006-language-fact-20261219004444-2163599-1
  node_cursor: root:path-syntax-facts.deliver
  gate_id: deliver
  worker_id: ls006-w2-deliver-reviewer
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 418daef14b790b0d4511853ad1ba5d06ffa24152
  committed_oid: bc04d799b3a0dec4268531560efd902b4616a1dc
  accepted_at: 2026-12-19T07:59:06.296Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | **Budget**: `~400` net prod LOC. User-facing selector and documentation code-claim spelling (`a::b` accepted as `a.b` in `db/reader/selectors.rs`, `db/reader/docs.rs`, `db/lint/docs_lint.rs`) and user-authored contract refs parsed by `acdd_lint::allow::parse_deferred_seams` stay UI conventions owned by `AR-008` / `AR-010`. Profile path facts replace the Rust `path_without_generics` text rebuild, which allocates for every scoped identifier (blackboard #1193). Rust restricted visibility (`pub(in path)`, `pub(super)`) resolves against the same module path the requester gets, for inline modules and out-of-line module files alike (`src/x.rs`, `src/x/mod.rs`, `src/x/y.rs`), so a legal write from `src/x/y.rs` to a `pub(in crate::x)` field is not dropped as `src.lib.x` versus `src.x.y` (LS-005 wave 6, blackboard #1272, #1274).

### task: receiver-attribute-and-marker-facts

```yaml
task_ref: receiver-attribute-and-marker-facts
target: Replace receiver-prefix matching with receiver facts, have profiles compute attribute and decorator roles (test scope, wire schema, tool entrypoint, macro-use module, attribute line count) into one persisted node-detail fact, and have profiles declare keyword, reserved-word, test-skip-marker, assertion-call, comment-prefix, and collection-callback sets consumed by relations, mutation, fingerprints, AST search, the weakened-assertion helpers, dead_tails test detection, and value-flow evaluation; delete the attribute-text parsers and mixed-language lists in shared code
scope:
- crates/acdd-core/src/contracts/facts.rs
- crates/acdd-index/src/
- src/state_bridge/code_domain/context.rs
- .acdd/lint/
- tests/
- docs/architecture/
- docs/reference/
- crates/acdd-index/AGENTS.md
depends_on:
- path-syntax-facts
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-006-language-fact-20261219004444-2163599-1
  node_cursor: root:receiver-attribute-and-marker-facts.deliver
  gate_id: deliver
  worker_id: ls006-w3-deliver-reviewer
  claim_revision: 1
  contract_revision: 1
  candidate_tree: bbd83f153241ce980b60fd36a3a54669368723dc
  committed_oid: dd221198426ba266d5d6d4a9652d1923d74bd74a
  accepted_at: 2026-12-19T09:13:44.724Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `3` | **Budget**: `~450` net prod LOC. Rust value-flow signature and parameter collection detect typed receivers (`self: Box<Self>`) through the same receiver fact as the params extractor (blackboard #1163); the Python receiver index names what it holds (declared or assigned members) (blackboard #1198); and place resolution skips profile-declared comment trivia when it unwraps transparent nodes, so `(/* c */ reference)` keeps its write (blackboard #1219). The doc-attribute comment case from LN-005 blackboard #1410 is already closed: the doc-attribute string role was removed with `ast/literals.rs`, and `ast/string_literal.rs` skips extra nodes. Replace the remaining signature-prefix visibility checks outside the Rust profile with the persisted `is_public` and `restricted_visibility` facts: `db/traversal/duplicates/mod.rs` and the host context-ranking export heuristic in `src/state_bridge/code_domain/context.rs` (LS-005 wave 6, blackboard #1270). Receiver facts also close the deferred AR-009 `shallow_module` edge (AR-009 blackboard #1808, #1809): calls on an unresolved receiver must not credit same-named methods of an unrelated class as hidden depth; nine unused methods named like such calls must not clear the warning (eval row). File-role generated and test path conventions stay in `acdd-core` (owner decision D3).

### task: profile-owned-grammar-tables

```yaml
task_ref: profile-owned-grammar-tables
target: Move the grammar node-kind tables of ast/fingerprints, ast/bindings, ast/declarations, ast/relations, ast/visitor, ast/mod, ast/parse, ast/search, and pipeline/delta_frontiers into profile-declared grammar data, derive callable_scope_kind from per-spec scope data, keep pattern and expression wrappers in separate profile lists, and make the routing test assert each declared kind exists in its own profile's grammar, reaching zero node-kind literals in the production code of those shared files
scope:
- crates/acdd-index/src/ast/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/pipeline/delta_frontiers.rs
- tests/languages/
- tests/core/
- docs/architecture/
- docs/reference/languages.md
- crates/acdd-index/AGENTS.md
depends_on:
- receiver-attribute-and-marker-facts
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-006-language-fact-20261219004444-2163599-1
  node_cursor: root:profile-owned-grammar-tables.deliver
  gate_id: deliver
  worker_id: ls006-w4-deliver-reviewer
  claim_revision: 1
  contract_revision: 1
  candidate_tree: cadfe0505e511bfc1ec380241ca2cfbbfe2321fd
  committed_oid: 6207fdb25938b62d772afa7bfaedde18bf707878
  accepted_at: 2026-12-19T11:31:39.406Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `4` | **Budget**: `~450` net prod LOC, mostly moved tables; shared files end smaller. Split into a follow-up task rather than exceeding the budget; any touched file above 1000 lines must end smaller (blackboard #1212).

### task: profile-language-branch-capabilities

```yaml
task_ref: profile-language-branch-capabilities
target: Replace the language-id branches and direct feature-gated profile calls in the visitor, parse, ast/mod, AST search anchors, delta frontiers, writer graph persistence, linker composition, symbol interning, framework relations, and syntax diagnostics with profile capabilities, fold the crate-private profile-id switches (mutation_shape, ProfileLinker::linker) into one id-to-owner table, decide per Rust-only TypeExpr variant whether it becomes a language-neutral node or a profile extension payload, and widen the ARCH-NO-HARDCODED-LANG-* rules to the shared zones and every supported language id with zero findings and no exclusion paths
scope:
- crates/acdd-index/src/
- .acdd/lint/rules.yaml
- tests/
- docs/architecture/
- docs/adr/
- docs/reference/languages.md
- crates/acdd-index/AGENTS.md
depends_on:
- profile-owned-grammar-tables
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-006-language-fact-20261219004444-2163599-1
  node_cursor: root:profile-language-branch-capabilities.deliver
  gate_id: deliver
  worker_id: ls006-w5-deliver-reviewer
  claim_revision: 1
  contract_revision: 1
  candidate_tree: f6196eefd9c8d219a54cd0ed63f4d04d51a52e41
  committed_oid: daec670987e85e111c421aaf14f14c4fec1b005a
  accepted_at: 2026-12-19T12:13:10.856Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `5` | **Budget**: `~400` net prod LOC. Fold the crate-private profile-id switches into one table (blackboard #1198). The per-language profile subdirectory move and the `languages` `wide_directory` cleanup from blackboard #1182 / #1171 / AR-009 #1752 are already done (`languages/programming/`), and `emits_visibility` / `is_public_by_language_default` no longer exist; this task verifies those and does no rework.

### task: typed-mutation-binding-gaps

```yaml
task_ref: typed-mutation-binding-gaps
target: 'Use the profile type and receiver facts to close the Mutates gaps LS-005 deferred: Rust mutable payload and iterator bindings (Some(mut row)) and stores through typed Option::as_mut and HashMap::get_mut results reach the destination field, typed closure parameters that restate the outer parameter type link to it, user types that mimic the Entry API with &self stay quiet, a captured alias written inside an inner callable that shadows the origin root is attributed without misattribution, TypeScript class static blocks own the writes inside them, and the owned-copy no-leak guarantee holds at extraction instead of relying on the linker leaving copies untyped'
scope:
- crates/acdd-index/src/ast/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/linker/
- tests/languages/
- tests/linker/
- tests/query_context/
- docs/architecture/indexing.md
depends_on:
- profile-language-branch-capabilities
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-006-language-fact-20261219004444-2163599-1
  node_cursor: root:typed-mutation-binding-gaps.deliver
  gate_id: deliver
  worker_id: ls006-w6-deliver-reviewer
  claim_revision: 1
  contract_revision: 1
  candidate_tree: fe997b31a8a0578de9b7f393c01e6ae1a3431ae4
  committed_oid: 442f28bfad00c16eeb8d16aab6ebc923e9a1d177
  accepted_at: 2026-12-19T15:08:10.826Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `6` | **Budget**: `~300` net prod LOC. Each gap gets a persisted `Mutates` row in the existing extractor and persisted matrices with a mutation check (blackboard #1209 and owner decision #1213; #1185, #1189 and its deferrals d1 and d2 from #1188; #1193 e7; #1210).

### task: tier2-signature-and-visibility-facts

```yaml
task_ref: tier2-signature-and-visibility-facts
target: Emit params, return types, explicit visibility with language defaults, annotations or attributes as decorators, and test roles for Go, Java, C#, Kotlin, PHP, and Ruby through profile-declared grammar data and the shared extraction walk, put TypeScript decorators into decorator metadata, and list each built-in rule's unsupported languages, derived from profile facts, inside its existing catalog description
scope:
- crates/acdd-index/src/languages/
- crates/acdd-index/src/ast/
- crates/acdd-index/src/db/lint/catalog/
- tests/languages/
- tests/query_context/
- tests/core/arch_lint/
- docs/reference/
- website/
extended_scope:
- path: crates/acdd-index/src/linker/value_flow/validation.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/pipeline/delta_frontiers.rs
  reason: auto:lazy_scope
depends_on:
- typed-mutation-binding-gaps
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-006-language-fact-20261219004444-2163599-1
  node_cursor: root:tier2-signature-and-visibility-facts.deliver
  gate_id: deliver
  worker_id: ls006-w7-deliver-reviewer
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 88e7a7fbbc691a242147aa76338a80b9888b6bfa
  committed_oid: 520397a1fcd1f1aa53d88222587bf67fdce07062
  accepted_at: 2026-12-19T16:39:06.201Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `7` | **Budget**: `~450` net prod LOC. Split per language family if the honest estimate exceeds the budget. Keep Tier-2 profiles focused on core structural facts (params, return types, visibility, decorators, test roles) and do not duplicate optional `LN-005` heuristic string-form/error-text boilerplate across Tier-2 languages unless a rule explicitly requires it.

### task: unresolved-import-and-parallel-helper-rules

```yaml
task_ref: unresolved-import-and-parallel-helper-rules
target: Add the unresolved-import rule (imports resolving to no workspace symbol and naming no dependency of the nearest manifest, standard libraries excluded through LanguageProfile::is_stdlib and dependencies read through DependencyRegistry) and the parallel-helper rule (new callables whose callee set strongly overlaps an existing owner), with rule declarations, catalog entries, fix hints, and pass/fail examples in at least two languages
scope:
- crates/acdd-lint/src/settings/
- crates/acdd-index/src/languages/dependency_registry/
- crates/acdd-index/src/db/lint/
- .acdd/lint/
- tests/
- docs/reference/
- website/
extended_scope:
- path: crates/acdd-index/src/db/reader/governance.rs
  reason: Fix 2 pre-existing field_leak errors on LintCounts in db/lint/mod.rs by adding LintCounts::record owner method
- path: crates/acdd-index/src/languages/profile/language_profile.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/ast/visitor/declaration.rs
  reason: auto:lazy_scope
depends_on:
- tier2-signature-and-visibility-facts
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-006-language-fact-20261219004444-2163599-1
  node_cursor: root:unresolved-import-and-parallel-helper-rules.deliver
  gate_id: deliver
  worker_id: ls006-w8-deliver-reviewer
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 639bc25a47909b909eac8b50b24b268d4e9aae17
  committed_oid: 6e20b2232378be9c47fb5b11f55327b5a34d3c8e
  accepted_at: 2026-12-19T17:49:03.316Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `8` | **Budget**: `~400` net prod LOC.
