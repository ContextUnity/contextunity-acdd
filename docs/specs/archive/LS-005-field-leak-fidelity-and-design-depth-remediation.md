---
id: LS-005-field-leak-fidelity-and-design-depth-remediation
title: Cross-type field_leak indexer fidelity and design-depth baseline remediation
doc_type: contract
status: completed
depends_on:
- LN-003-rule-evals-builtin-pack-and-rule-catalog
- LN-004-file-domain-analysis-and-complexity-ceiling
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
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
- docs/milestones/LS-005-field-leak-fidelity-and-design-depth-remediation.md
- ROADMAP.md
- CHANGELOG.md
- Cargo.toml
- Cargo.lock
- crates/acdd-index/Cargo.toml
invariants:
- 'INV-FIELD-LEAK-CROSS-TYPE-FIDELITY: Cross-type field writes, mutable borrows, and indexed/interior-mutability mutations emit `EdgeKind::Mutates` edges in `crates/acdd-index`, and Rust functions passed as values (function-pointer arguments) emit reference edges, so `arch.design_depth.field_leak` and `dead_tails` reflect real code across workspaces.'
- 'INV-ZERO-ALLOW-BASELINE: After `LS-005` remediation, `.acdd/lint/allow.yaml` holds only the owner-accepted `crates/acdd-index/src/languages` wide_directory entry (follow-up: profiles subdirectory plus a rename-aware baseline) and the owner-accepted residual `shallow_module` list (blackboard decision, 2026-12-11), each entry with a reason and owned by `AR-009` task `deepen-shallow-modules`, which only shrinks; `acdd lint --categories all` reports zero errors; the only remaining structural warnings are the oversized `oversized_callables` files deferred to `LS-007`, the oversized `cohesive` files, and cognitive-complexity warnings owned by `LS-007`, plus the residual `arch.design_depth.pass_through` and `arch.design_depth.field_leak` warnings owned by `AR-009`, each listed in a task receipt.'
- 'INV-TEMPDIR-OWNERSHIP-COMPLETE: All non-owner `ScopedTempDir` test uses are relocated to canonical `tests/` integration binaries, and `ARCH-TEMPDIR-SINGLE-OWNER` forbids `ScopedTempDir` in `crates/**/src` and host `src/` except the test-support owner and the production users named as explicit exclusions.'
acceptance_criteria:
- 'AC-01: GIVEN fixtures in Rust, Python, and TypeScript where an external function writes, mutably borrows, or mutates a struct/class field, WHEN `acdd build` and `acdd lint --categories arch` run, THEN `EdgeKind::Mutates` edges are emitted and `arch.design_depth.field_leak` flags external mutations while excluding own-type methods.'
- 'AC-02: GIVEN the 3 baselined `tangle` SCCs (the `value` SCC in `crates/acdd-index/src/languages/rust/value_flow/expr.rs` is owned by `binding-aware-mutation-and-value-flow`, which removes its allow entry), 4 baselined `wide_directory` folders plus the unbaselined `crates/acdd-index/src/db/lint`, 36 `dead_tails` (19 `unreachable`, 17 `phantom_tested`), and 8 `duplicates` (5 `reuse_hint`, 3 `similar`) warnings, WHEN `remediate-tangles-wide-dirs-and-dead-tails` completes, THEN all four categories report 0 violations across the workspace apart from the `value` SCC entry handed to `binding-aware-mutation-and-value-flow` and the owner-accepted `crates/acdd-index/src/languages` `wide_directory` entry.'
- 'AC-06: GIVEN Rust, Python, and TypeScript fixtures that write fields through accessor projections (`a.items.get_mut(0).unwrap().name = v`), local aliases of accessor results, iterator element bindings (`for x in a.items.iter_mut() { x.name = v }`), and names rebound mid-callable or inside nested scopes and match guards, plus non-storing look-alikes (bare reborrows, a user `or_insert(&self)` that is not an `Entry`, a loop variable rebound to an unrelated place, const-generic turbofish arguments), WHEN `binding-aware-mutation-and-value-flow` completes, THEN persisted `Mutates` edges and `field_leak` match the real writes exactly, writable places resolve through per-language binding and projection facts rather than text or method-name matching in shared code, the Rust value-flow evaluator has no `tangle` SCC, and `.acdd/lint/allow.yaml` holds no `tangle` entry.'
- 'AC-03: GIVEN the 90 live baselined `shallow_module` entries (plus 1 stale entry for `crates/acdd-index/src/db/lint/rules.rs`), 60 `syntax.file_prod_lines_exceeded` warnings at the 1000-line threshold (38 files above the 1200-line error ceiling), 12 `syntax.intra_crate_type_homonym` warnings, and 32 non-owner files using `ScopedTempDir` (7 in `acdd-core`, 9 in `acdd-index`, 8 in `acdd-state`, 9 in host `src/`; at least 7 are production users, not tests), WHEN `remediate-shallow-modules-and-homonyms` and `split-multi-domain-files-and-tempdir` complete, THEN every file that LN-004 classifies `multi_domain` is split along its reported clusters and is below 1000 lines, every file classified `oversized_callables` is listed in the task receipt and deferred to LS-007 rather than split by line count, every oversized file classified `cohesive` is listed in the receipt as a remaining warning rather than split by line count, test uses of `ScopedTempDir` move into canonical `tests/` binaries while its production users are named as explicit rule exclusions, no split introduces `shallow_module`, `pass_through`, or `wide_directory` warnings, `shallow_module` counts only callables and every stale entry is removed, `.acdd/lint/allow.yaml` holds only the owner-accepted `crates/acdd-index/src/languages` `wide_directory` entry plus the residual `shallow_module` list with one reason per entry handed to `AR-009` task `deepen-shallow-modules`, `acdd lint --categories all` passes with 0 errors, and the `ARCH-TEMPDIR-SINGLE-OWNER` rule family (the `std::env::temp_dir()` rule plus sibling rules for short and qualified `ScopedTempDir` construction, sharing its production-owner exclusions, until `LN-005` combinators merge them into one rule) matches `ScopedTempDir` as well as `std::env::temp_dir()` and passes workspace-wide.'
- 'AC-04: GIVEN the 374 `arch.design_depth.pass_through` and 1 `arch.design_depth.test_only_param` warnings produced by the `LN-003` built-in rule pack, plus the new `arch.design_depth.field_leak` warnings surfaced by `cross-type-field-leak-mutates-extraction`, WHEN `triage-and-remediate-pass-through` completes, THEN legitimate seams (trait-implementation members, cross-package boundary facades, and non-exported fields mutated inside their own file) are excluded by language-agnostic rule refinements proven by real-index lint test rows (built-in-rule `acdd lint eval` support is deferred to `LN-005` `builtin-rule-eval-fixtures`; this milestone proves the refinements with real-index lint test rows), `test_only_param` reports 0, the remaining `pass_through` and `field_leak` warnings are listed per crate in a task receipt and handed to `AR-009` for inlining, deepening, and encapsulation (owner decision 2026-12-11), restricted-visibility resolution for fields declared in out-of-line Rust module files is handed to `LS-006` `type-and-path-facts` (owner decision 2026-12-12, blackboard #1274), and no `allow.yaml` entry is added for either rule.'
- 'AC-05: GIVEN the rule audit on `dev` after `LN-003` (37 `ARCH-PROOF-KIND-EXECUTION-ONLY-*` / `ARCH-STATE-CONTEXT-*` rules guarding deleted symbols, the dead `src/state_bridge/spec_domain/**` zone glob, the catalog id `duplicates.ast_clone` that no emitter produces while `duplicates.{exact,block,similar}` are absent, `docs.*` ids absent from the catalog, the missed qualified `regex::Regex::new` call, the unenforced `INV-WORKSPACE-SERVICES-SINGLE-OWNER` and `INV-DELTA-NO-SOURCE-IO`, the `test_only_param` false positive on `pub(super)`, and the `pass_through` invariant mismatch), WHEN `rule-catalog-hygiene-and-enforcement-gaps` completes, THEN every catalog id is emitted and every emitted id is catalogued, no repo rule guards a symbol or glob that no longer exists, the new rules ship with `fix:` hints and pass/fail `examples:` proven by `acdd lint eval`, and `--rule` help text matches its exact-rule-id behavior.'
required_skills:
- acdd
- contract-planning
- code-quality
- test-suite-rules
- agent-instructions
closure:
  status: completed
  closed_at: 2026-12-12T11:25:42.598Z
  target_base: dev
  target_base_commit: f7dd25b4003ab1d9d6d1345d5957051cae62dd1b
  task_receipts:
    binding-aware-mutation-and-value-flow:
      run_id: LS-005-field-leak-fi-20261210112103-998830-1
      node_cursor: root:binding-aware-mutation-and-value-flow.deliver
      gate_id: deliver
      worker_id: deliver-codex-ls005-w3
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 785dfedc46c2969597b430dd4e84818ae85c624c
      committed_oid: ea3eae265da5266a384bc59cb66e3e5c612c1e87
      accepted_at: 2026-12-11T08:08:02.974Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
        review_summary: Bind Mutates extraction to scoped places and evaluate Rust value flow child-first
    cross-type-field-leak-mutates-extraction:
      run_id: LS-005-field-leak-fi-20261210112103-998830-1
      node_cursor: root:cross-type-field-leak-mutates-extraction.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-opus-ls005-w0
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 64de25ca656a946fccc0be51f008616df6faf163
      committed_oid: 945d1b8459fcfa3d01494046d2cd1fe2cc68c6d1
      accepted_at: 2026-12-10T12:54:07.079Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    remediate-shallow-modules-and-homonyms:
      run_id: LS-005-field-leak-fi-20261210112103-998830-1
      node_cursor: root:remediate-shallow-modules-and-homonyms.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-codex-ls005-w4
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 87e3fdd29dd1c2b7fb9e7b6760c7679aa3c58d3a
      committed_oid: 34674c9cd0d887c70bf24944b5df66c19281e31c
      accepted_at: 2026-12-11T13:18:44.354Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    remediate-tangles-wide-dirs-and-dead-tails:
      run_id: LS-005-field-leak-fi-20261210112103-998830-1
      node_cursor: root:remediate-tangles-wide-dirs-and-dead-tails.deliver
      gate_id: deliver
      worker_id: deliver-codex-ls005-w2
      claim_revision: 1
      contract_revision: 1
      candidate_tree: badb11c7b6e1422ce3aa4668a675e1cf2f80f03a
      committed_oid: 5c7bffc9f96cbaf29c0333945337786f667b4280
      accepted_at: 2026-12-10T21:54:23.481Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
        review_summary: The delivery claim tree matches the trees accepted by implementation and architecture review.
    rule-catalog-hygiene-and-enforcement-gaps:
      run_id: LS-005-field-leak-fi-20261210112103-998830-1
      node_cursor: root:rule-catalog-hygiene-and-enforcement-gaps.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-grok-ls005-w1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: b48e607fd673e2726cef9c4ab30ec9c23cdb4d65
      committed_oid: 1b8375cd99384b9933b108fc557c7a89901d6b03
      accepted_at: 2026-12-10T16:01:08.607Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    split-multi-domain-files-and-tempdir:
      run_id: LS-005-field-leak-fi-20261210112103-998830-1
      node_cursor: root:split-multi-domain-files-and-tempdir.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-codex-ls005-w5
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 5468a2a46b6e13ef733a145f0371f5f8e07a5854
      committed_oid: 1476b529c974bb134007490be94e77f8ad24d33e
      accepted_at: 2026-12-11T18:45:33.703Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    triage-and-remediate-pass-through:
      run_id: LS-005-field-leak-fi-20261210112103-998830-1
      node_cursor: root:triage-and-remediate-pass-through.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-codex-ls005-w6
      claim_revision: 1
      contract_revision: 1
      candidate_tree: cf5d90ba4bc8bb0db430853bb184c07b92c4aa5a
      committed_oid: c43fc6696f753b173788afd23f71b390b790f28c
      accepted_at: 2026-12-12T10:26:39.678Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - 'LS-005 blueprint decision (architect-opus-ls005). Live re-measure on f7dd25b4 (post LN-004): 523 warnings/0 errors (+97 suppressed). pass_through 374 (spec 373); test_only_param 1 (the pub(super) ''super'' param FP); file_prod_lines 60 at 1000 (spec 63), 38 >1200 (matches); LN-004 file_domains: 14 multi_domain, 41 oversized_callables, 5 cohesive (profile.rs 2396, manifests/syntax.rs 1609, languages/types.rs 1276, core ports.rs 1062, typed_facts/binary.rs 1015 -- not covered by AC-03); homonyms 12 (8 are fn-local serde Repr/MapRepr/Helper in acdd-state workflow/schema); dead_tails 19 unreachable (all acdd-state store/sqlite/row_decode.rs) + 17 phantom_tested (15 acdd-index, 2 src/mcp/server/types.rs); duplicates 5 reuse_hint + 3 similar (2 reuse_hints in src/state_bridge, 1 cross-crate acdd-state->acdd-index hint that INV-STATE-NO-INDEX forbids acting on); allow.yaml 98 = 91 shallow (90 live + 1 stale rules.rs) + 4 wide_dir + 3 tangle; NEW live unbaselined wide_directory crates/acdd-index/src/db/lint (16 entries) -> 5 wide dirs total; cognitive ceiling 31 warnings (LS-006, untouched); ScopedTempDir non-owner files 32 (7/9/8/9 counting core config files; spec says 6 core) of which >=7 are PRODUCTION users (core git.rs delta, index db/reader/open.rs, state git_ops/{commit,exec,integrate,snapshot}.rs, usecases/queries.rs) plus acdd-state harness.rs (designated test-support owner); stale rule family ARCH-PROOF-KIND-EXECUTION-ONLY-*/ARCH-STATE-CONTEXT-* has 37 ids (spec 31); mutates edges today: 21, all own-type self.field compound writes. DESIGN: (1) Mutates extraction stays in the canonical language extractors (extract_mutations hooks + mutations kind lists) and the value_flow_phase receiver resolver in linker/resolution; field_leak consumer in db/lint/design_depth is unchanged except own-type exclusion -- rejected alternative: a lint-side AST re-scan for field writes (parallel parser, violates extend-upstream rule). (2) ARCH-TEMPDIR-SINGLE-OWNER extension: match ScopedTempDir construction with production consumers + harness named as exclusions and their inline tests relocated -- rejected alternative: new tests_only rule-schema flag in acdd-core (public config schema change, needs escalation). (3) tangles: single-module recursive-descent SCCs (rust value_flow expr/types) may be resolved by a tangle-rule refinement proven by examples or by restructuring; cross-module SCC (semantic_context context.rs<->type_resolution.rs) must be broken structurally. OWNER DECISIONS: (a) wave-1 tasks remediate-tangles / remediate-shallow / rule-catalog have overlapping write scopes (crates/acdd-index/src, .acdd/lint, src/, tests/) -- recommend serial order rule-catalog -> tangles -> shallow, and add rule-catalog to triage-and-remediate-pass-through depends_on (both edit pass_through/test_only_param rule code); (b) remediate-tangles scope lacks src/ but 2 phantom_tested (src/mcp/server/types.rs) and 2 reuse_hints (src/state_bridge) live there -- extend scope to src/mcp/server/ and src/state_bridge/; (c) remediate-shallow is oversized in change surface (90 shallow + 14 multi_domain splits + 12 homonyms + 32 tempdir files + rule) though net LOC fits 500 -- recommend splitting into shallow+allow.yaml+homonyms vs multi_domain splits+tempdir relocation+rule; (d) 5 cohesive oversized files: accept as remaining warnings listed in receipt (INV forbids line-count splits) or admit them explicitly; (e) multi_domain/oversized classification must be re-run after wave 0 because file_domains clusters over mutates edges.'
    - 'Owner decisions on #1131 (2026-12-10), spec synced: (a) wave-1 tasks run sequentially: rule-catalog-hygiene-and-enforcement-gaps -> remediate-tangles-wide-dirs-and-dead-tails -> remediate-shallow-modules-and-homonyms -> split-multi-domain-files-and-tempdir -> triage-and-remediate-pass-through (which also depends on rule-catalog). (b) tangles task scope adds src/mcp/server/, src/state_bridge/ and .acdd/lint/. (c) remediate-shallow-modules-syntax-and-tempdir is split into remediate-shallow-modules-and-homonyms (shallow modules, empty allow.yaml, homonyms; ~250 LOC) and split-multi-domain-files-and-tempdir (multi_domain splits, ScopedTempDir relocation, ARCH-TEMPDIR-SINGLE-OWNER with production users as exclusions; ~250 LOC). (d) oversized cohesive files are listed in the receipt as remaining warnings, not split by line count. (e) spec counts corrected: 37 stale-rule candidates, 5 wide_directory folders, at least 7 production ScopedTempDir users. (f) writer/delta.rs is not admitted; INV-DELTA-NO-SOURCE-IO is preventive.'
    - 'Addendum to #1131 after owner decisions #1132 (architect-opus-ls005). Blueprint resubmitted for the sequential chain: W0 cross-type-field-leak-mutates-extraction (450) -> W1 rule-catalog-hygiene-and-enforcement-gaps (300) -> W2 remediate-tangles-wide-dirs-and-dead-tails (500; scope +src/mcp/server/, src/state_bridge/, .acdd/lint/) -> W3 remediate-shallow-modules-and-homonyms (250: 90 shallow + stale rules.rs entry -> empty allow.yaml; 12 homonyms incl. 8 fn-local serde types via rename or rule refinement with lint eval) -> W4 split-multi-domain-files-and-tempdir (250: re-run file_domains post-W0, split 14 multi_domain along clusters, receipt lists 41 oversized_callables -> LS-006 and 5 cohesive as remaining warnings; ScopedTempDir test uses -> tests/ binaries, ARCH-TEMPDIR-SINGLE-OWNER widened with the 7 production users + harness.rs as exclude_paths, no tests_only schema field) -> W5 triage-and-remediate-pass-through (500). Seams re-wired 1:1 with depends_on. delta.rs not admitted; INV-DELTA-NO-SOURCE-IO rule preventive. Residual spec-text nits (non-blocking): AC-03 still says 63 file_prod_lines (live 60), AC-04 says 373 pass_through (live 374).'
    - 'Owner response to #1134 (spec synced): F1 — admitted docs/adr/, docs/architecture/, docs/reference/, crates/acdd-{core,index,spec,state}/AGENTS.md and src/AGENTS.md into owners and into the scopes of tangles, shallow, split and pass-through; wave 0 scope adds docs/architecture/indexing.md and crates/acdd-index/AGENTS.md. Every task that moves files updates the links in the same change. F2 — INV-ZERO-ALLOW-BASELINE reworded: empty allow.yaml and zero errors; remaining warnings are only oversized_callables (LS-006), cohesive oversized files, and cognitive-complexity (LS-006), listed in receipts. INV-TEMPDIR-OWNERSHIP-COMPLETE reworded to cover crates/**/src and host src/ with the test-support owner and named production users excluded. INV-FIELD-LEAK-CROSS-TYPE-FIDELITY now also covers function-as-value reference edges. Map each invariant to one owning task. F3 — the row_decode fix is a Rust function-passed-as-value reference fix in the canonical extractor/linker, owned by wave 0 (cross-type-field-leak-mutates-extraction), budget raised to ~500 (+50), with a tests/languages or tests/linker fixture; deleting the decode helpers is forbidden.'
    - 'Addendum 2 (architect-opus-ls005) closing review #1134 per owner #1135. F1: every file-moving task (tangles, shallow, split, pass-through) lists doc/AGENTS.md link consumers (docs/adr citation-only, docs/architecture, docs/reference, crates/*/AGENTS.md, src/AGENTS.md) and updates them in the same change; acdd docs check is in each verification seam; global negative boundary added. F2: INV-FIELD-LEAK-CROSS-TYPE-FIDELITY -> cross-type-field-leak-mutates-extraction; INV-ZERO-ALLOW-BASELINE -> remediate-shallow-modules-and-homonyms (final emptier + receipt of remaining oversized_callables/cohesive/LS-006 complexity warnings; later tasks must preserve it); INV-TEMPDIR-OWNERSHIP-COMPLETE -> split-multi-domain-files-and-tempdir. F3: wave 0 (budget 500) owns Rust function-item-as-value reference edges in languages/rust + linker/rust; fixture in tests/languages or tests/linker; dead_tails row_decode 19 -> 0; deleting helpers or dead_tails-side whitelists forbidden; tangles task only confirms 0.'
    - 'Post-merge grok audit of LN-004 (scratchpad grok-ln004-audit.md) found: HIGH file_domains.rs:120/189 size-1 contracted components dropped (two type+impl domains linked only by a facade classify cohesive); MEDIUM db/lint/eval.rs:238 baseline_files paths not normalized (./a.py or a\\b.py treated as new); LOW overlapping units double-counted in cluster lines (#1120). Owner decision: fixed inside split-multi-domain-files-and-tempdir before any split (contract_revision 4, budget ~310).'
    - 'Post-delivery grok audit of wave 0 (scratchpad grok-ls005-w0-audit.md) found 7 defects: HIGH shadowing local binds typed parameter type (Rust/Python/TS); MEDIUM written_member drops self.items[i].name and whitespace chains; MEDIUM non-storing Rust methods iter_mut/values_mut/first_mut/last_mut/get_mut/as_mut/entry listed as writes; MEDIUM glob imports unresolved and lowercase type aliases become calls edges; MEDIUM turbofish in scoped paths and generic_function in mutating_access; LOW *self.slot, Python annotation-only, TS delete; LOW shorthand struct field function values. Reopening wave 0 would cascade-stale wave 1, so owner folds the fixes into remediate-tangles-wide-dirs-and-dead-tails (contract_revision 4, budget ~600), to land before any tangle work and before wave 5 field_leak triage.'
    - 'ESCALATION (builder-sonnet-ls005-w2, remediate-tangles-wide-dirs-and-dead-tails): (1) crates/acdd-index/src/languages wide_directory (33 entries) cannot be regrouped inside the admitted scope: crates/acdd-index/build.rs generate_profiles() scans only top-level src/languages entries for lang-<name> profile modules (feature-gated, #[path]-included), so the 19 profile files/dirs must stay top-level unless build.rs scans a profiles/ subdirectory. build.rs is outside owners (extend-scope refused OUT_OF_SCOPE_CHANGES). Request: admit crates/acdd-index/build.rs (one-line directory change) or accept languages as the single remaining wide_directory allow.yaml entry. I kept that one entry; core/db/db-lint/linker are regrouped and their entries removed. (2) Design findings: dead_tails/uses of ACDD''s Rust linker resolve modules by file path, so ''pub use module'' re-export shims for moved modules produce 200+ false dead_tails/unused_public_api errors and violate INV-NO-DEAD-CODE-SHIMS; every moved module therefore had its callers rewritten to the new real path (no shims). (3) The git baseline is path-keyed: moving files re-keys their pre-existing warnings as ''new'' (+18 syntax warnings: complexity and file_prod_lines debt in moved facts/framework/html/javascript/vue/catalog/facade/schema files) and any moved file above the 1200 ceiling becomes a new ERROR, so files above 1200 prod lines (linker/{rust,python,typescript}, db/lint/unused_public_api.rs) were deliberately NOT moved; this leaves linker/db/lint at exactly 15 entries. (4) tangle rule refined (breaks_at_one_node: intra-module SCC that one dispatcher symbol breaks is recursion, not a tangle; query_context design_depth_lints_matrix pass/fail rows); semantic_context cycle broken structurally via caller-supplied CallableResolver. (5) dead_tails: #[doc(hidden)] callables are treated as deliberate support seams (roots) instead of phantom_tested; PipelineTestHooks constructors replaced by Default + pub fields; Server::with_session_fingerprint/SymbolCatalog::from_facts/LinkerInterner::lookup_symbol_prehashed/LanguageContext::syntax_rules_for_signals deleted and tests rebound. (6) Additive acdd-core helpers (SchemaDef::{non_empty_string,non_empty_array,closed_object}, AcddError::ensure_not_blank, path_policy::resolve_relative_path) replace duplicated builders; acdd-core public module paths moved to acdd_core::{platform,contracts}::* (callers rewritten, no shims).'
    - 'Owner decisions (2026-12-10) on #1169/#1170: (1) #[doc(hidden)] dead_tails root rejected; revert it and fix the six test-only pub APIs properly. (2) New public paths acdd_core::{platform,contracts}::* accepted under INV-SURFACE-COMPATIBILITY (no shims). (3) crates/acdd-index/src/languages wide_directory allow entry accepted for LS-005; INV-ZERO-ALLOW-BASELINE amended; follow-up: profiles subdirectory with build.rs scan plus rename-aware lint baseline.'
    - 'Round-3 build decisions (builder-sonnet-ls005-w2b): (1) dead_tails doc(hidden) root reverted entirely. The six test-only pub probes (CodeMapReader::{attach_table_read_counter,count_executed_statements,set_busy_timeout_ms,busy_timeout_ms}, cache::idle_reader_registration_count, Server::reader_registration_count) are now #[cfg(any(test, feature = "test-support"))] like acdd-state, via a new acdd-index test-support feature (crates/acdd-index/Cargo.toml +1 line) and a root test-support feature plus self dev-dependency (Cargo.toml +2 lines). These are protected-path edits: flagging for owner confirmation. No name- or attribute-based dead_tails suppression remains. (2) Tangles: breaks_at_one_node removed (unsound: eight-function ring). The semantic_context cycle is now intra-module (resolve_symbol, resolve_symbol_raw, named_member, named_target co-located in semantic_context/symbol_resolution.rs; CallableResolver reverted, shadowing.rs kept). type_expr_inner SCC restructured (iterator_item_node leaf). The value SCC in rust/value_flow/expr.rs (12 symbols; recursive descent whose peers also chain through closure_projection_expr/eval_closure_projection_body) is restored as a reviewed allow.yaml baseline entry as at HEAD; the rule has no refinement. Ring is a fail row in design_depth_lints_matrix. (3) Regroup: linker keeps html/javascript/vue/python/rust/typescript on one level, shared model in linker/model/{compact,contracts,traits,types}; db/lint/hygiene now holds cycles, dead_tails, weakened_assertions and unused_public_api/{mod,facts,emit} (split along load vs liveness seam so no moved file crosses the 1200 ceiling).'
    - 'Owner decisions on #1174/#1175 (wave 2 round 3): (1) APPROVED: test-support feature in root Cargo.toml (feature + self dev-dependency), crates/acdd-index/Cargo.toml, and Cargo.lock; admitted in wave-2 scope and spec owners. Test-only probes/constructors/setters go behind cfg(any(test, feature="test-support")) with production field visibility restored (no pub widening of Server.session_fingerprint or PipelineTestHooks fields). (2) value tangle SCC in languages/rust/value_flow/expr.rs: allow entry stays temporarily; new task binding-aware-mutation-and-value-flow (wave 3) restructures the evaluator child-first and removes the entry (AC-02 amended, AC-06 added). (3) Mutates fidelity defects from #1175 items 1-4 (accessor projections, local aliases, iterator element places, Entry verbs, scope-aware shadowing in Python/TS/Rust match guards, const-generic turbofish) move to binding-aware-mutation-and-value-flow, to be solved via per-language binding/projection facts, not text or method-name matching in shared code. Wave 2 keeps only: tangles except value, wide dirs, dead_tails, duplicates, test-support gating, traits.rs allow path fix, no new shallow module from unused_public_api/facts.rs.'
    - 'Blueprint amendment r3 (owner #1171, #1177; findings #1174, #1175). Delivered wave 0 and wave 1 are not re-planned. WAVE 2 (remediate-tangles-wide-dirs-and-dead-tails, contract_revision 5, budget 600): the scope is now narrower. It keeps the 7 wave-0 audit fixes, the tangles other than the value SCC, the 5 wide dirs (the languages entry stays per #1171(3)), the 36 dead_tails and 8 duplicates, and test-support gating. Probes, constructors and setters move behind cfg(any(test, feature=test-support)), and production field visibility is restored. The root and acdd-index Cargo.toml and Cargo.lock edits are owner-approved by #1177(1). It also fixes the traits.rs allow path and adds no new shallow module (unused_public_api/facts.rs). The heuristics added in round 3 (local_shadows/scope_binds/borrowed_place/loop_element_place in rust/mutations.rs, rebound_in_callable in ast/syntax.rs, textual strip_turbofish) are frozen: they are not extended and wave 3 replaces them. NEW WAVE 3 (binding-aware-mutation-and-value-flow, budget 500). Design A was rejected: growing MutationShape with more per-language fn hooks (shadowed, borrowed_place) that re-walk parents and match method names. It duplicates the binder knowledge the per-language value-flow collectors and pattern binders already own, and it cannot see scope or position. Design B is chosen: typed, language-neutral place facts. Each language profile emits two kinds of fact from its AST. (1) A writable-place fact for every write, borrow or mutating call: a root binding occurrence (name plus position) and an ordered projection list (field, element, accessor-result, iterator-element). (2) Lexically scoped binding sites with start position and scope span, and an origin of parameter/self, alias-of-place, or opaque. These come from the canonical per-language binders (rust patterns::bindings, and the Python/TS value-flow collectors'' binding sites) and add no second binder. Projection semantics are profile-declared vocabulary: which accessors yield an element or the whole place, which verbs store only on an Entry accessor result, and which adapters pass the iterator element through. A shared emitter in acdd-index ast/ contains no node-kind or method-name literals. It resolves each place root to the nearest live binding by position and scope, splices alias origins, drops opaque rebinding, and emits the Mutates reference path in the existing root.seg.[].seg form, so the linker contract is unchanged. The member_segments/member_parts node-kind literals move into profile vocabulary. Turbofish normalization uses the Rust parser''s generic-argument spans. The Rust value evaluator (value_flow/expr.rs value/value_depth/closure_projection_expr) becomes child-first: per-kind handlers combine already-evaluated children, and projection members become Rust profile facts in place of is_known_projection_member. This removes the 12-to-14-symbol value SCC and its allow.yaml tangle entry without callback edge hiding. Facts stay extraction-time and transient: no persisted schema, DTO or linker contract change. The downstream waves shift: shallow is wave 4, split is wave 5 and triage is wave 6. INV-ZERO-ALLOW-BASELINE now leaves only the languages wide_directory entry.'
    - |-
      REARCHITECT decision (architect-opus-ls005-w3-rearch) for binding-aware-mutation-and-value-flow after #1186 (impl, architectural_drift) and #1187 (arch). Route: build. No split and no AC descope: the corrections are estimated at +150..+250 net prod LOC on top of the current +167, so about 320..420 of the 500 budget, well under 2x.

      DIAGNOSIS. The shared place model is the right shape. The drift is in who owns binding state and when a binding identity is decided: (1) A thread-local PlaceScopes with a byte-offset "new file" heuristic (last/until plus a Param window) replaced the extractor's own per-tree and per-callable lifecycle, so facts depend on file order and worker scheduling (F1 reproduction, #1186 item 1). (2) Resolution renders the alias origin's root spelling and then lets the linker re-resolve that name at the write position inside the write's owner, so a binding identity is lost across callable and shadowing boundaries (#1186 item 2). (3) Origin classification is syntactic: every place-shaped initializer counts as an alias (Rust copy/move), root reassignment is not a binding event, Entry/element classes are checked on the syntactic receiver before alias resolution, and iterator values are treated as element places (#1186 items 3 and 4). (4) Some per-language scope data is wrong (Python annotation-only, TS var) and the TS binder kinds are hand-mirrored (#1186 item 5, #1187 F3).
      Rebuttal, partial, to "derive lifetimes from the value-flow collectors": the canonical BindingFacts carry no block reach for ordinary TS let/const (Scoped only in try blocks), have no borrow-versus-copy distinction, and complete only at callable exit. Routing through them would require changing persisted value-flow facts, which the blueprint forbids (transient facts, no contract change). Binding NAMES therefore keep coming from the canonical binders (syntax::binding_names, rust patterns), and binding SCOPE comes from profile-declared binder data. What changes is the ownership and the identity model.

      SEAM CORRECTIONS (must do):
      S1 State ownership. Delete thread_local SCOPES, PlaceScopes.last/until and the Role::Param window reset. Place state is per tree, owned by SinglePassExtractor::visit (the single per-tree entry reached from ast/parse.rs extract_tree_with_language_context, Vue/HTML islands included), and segmented by the visitor's existing callable ScopeFrame push/pop. Each frame owns its sites, indexed by name (no reverse scan per alias hop), and capture lookup walks the frame stack outward. The visitor dispatches the shared emitter: LanguageProfile exposes its MutationShape as data (one accessor in languages/profile.rs), and visit_event/emit_node_references calls relations::mutation with &mut access to the frame place state. Profile extract_mutations keeps only non-place extras (the Rust field_declaration details). No RefCell/thread-local in LanguageFileState, no SyntaxContext growth, and languages/types.rs stays at or below its baseline.
      S2 Binding identity. Sites get identities (frame + ordinal). Origin::Alias stores the origin place plus the origin root's resolved site identity at alias creation. At a write, splice only when re-resolving the origin root at the write position (the linker resolves names there, in the write's owner) yields the same site identity, or when the root is a parameter of the write's own frame. Otherwise drop conservatively. Never render an origin spelling that the linker would bind to a different declaration. Closure/lambda params are Param-role sites scoped to their body: keep the write rendered as spelled ONLY if the language collector records that typed param as a positional binding the linker honours (builder verifies with the Rust typed-closure probe; expected Local.cell). If it does not, drop and record a deferral. Never emit the outer Account.cell.
      S3 Origin semantics as profile facts. Add a profile flag for whether a bare place initializer aliases: Python/TS reference semantics = alias. Rust = owned copy/move = opaque Value. In Rust, only &mut borrows, ref/ref mut patterns, and declared borrowing accessor results (get_mut/as_mut/iter_mut element/entry value plus passthrough unwrap/expect) alias. Root reassignment (assignment whose LHS is a bare root with no deref or projection) records a new site for that root from the assignment end and emits no write. `*x = v` stays a store through the pointee.
      S4 Accessor classes after resolution. Build the unresolved Place with class segs, resolve the root (alias splice) first, then validate: entry_values store only when the RESOLVED last seg is Entry (fixes `let e = a.counts.entry(1); e.or_insert(2)`). Add an iterator class: iterator-producing accessors (iter_mut, values_mut and the like) yield an Iter seg that is not a place. Only a loop or iterator binder (and indexed adapters at the declared position) turns Iter into Element. Adapters keep Iter. A mutating-method name on an Iter-terminated place emits nothing (fixes iter_mut().take(1) yielding an Account.rows occurrence).
      S5 Per-language scope data. Python annotation-only `a: T` (no value) is not a binding site. TS `var` reaches its callable frame, let/const/class/function declarations reach their block, and for-in/of and catch bindings reach their bodies. Keep each binder's Reach as profile data, but no binder may reach past its owning callable frame (S1 makes that structural).
      S6 Turbofish. Build the callee lookup key from parsed path components (scoped_identifier path/name, generic_type type field), never from source text slicing or trim_end_matches. Whitespace and newline around `::` and `<...>` cannot leak into the key.
      S7 F3 SSOT. typescript/mutations.rs declares KINDS (the JS/TS field difference stays data) and is consumed by TS_SPEC.mutations, JS_SPEC.mutations and the routing gate. Every profile's vocabulary test asserts that each PlaceVocab binder kind, assignment kind and call kind is in its KINDS. typescript/mod.rs must end smaller than the run-branch base (S1 removes its extract_mutations place dispatch).
      KEEP from candidate: the ast/places.rs Place/Seg/PlaceVocab vocabulary (no node-kind or method literals in shared code); per-profile mutations.rs vocab and binder tables; the child-first Rust evaluator (value_depth driver + value_children + combine, PROJECTION_MEMBERS) and deletion of the value tangle allow.yaml entry; all deleted heuristics (local_shadows, scope_binds, borrowed_place, loop_element_place, rebound_in_callable, textual strip_turbofish, MutationShape fn hooks); the type_arguments-span turbofish; the Rust/Python KINDS routing.
      DEFERRED (accepted, not AC rows): (d1) user types that mimic the std Entry API with &self (FakeMap.entry().or_insert). Telling them apart needs receiver types, which extraction-time facts do not have, so this goes to triage. The bare ReadOnlyMap.or_insert control stays quiet as AC-06 requires. (d2) A captured alias written inside an inner callable that shadows the origin root yields NO edge rather than the outer Account.first, because emitting under the outer owner would misattribute the mutation and needs a linker capture contract. (d3) Python with/except-as and TS for-in key binders, unless S5 covers them cheaply.

      REGRESSION ROWS the rebuild must add. Extend the existing matrices in tests/languages/extractors.rs and tests/query_context/selector_ergonomics.rs; no new binaries. Assert exact (path, line) occurrences without dedup that would hide leaks, plus persisted Mutates target ids and exact field_leak targets:
      R1 Order independence: on one thread, in memory, extract a predecessor source (`let SHARED = wrong` and the F1 padding variants) and then the probe. The probe's mutates must equal its isolated extraction. Add Vue and HTML island controls.
      R2 Rust guard/scoped/before_after: inner guard and arm writes use DISTINCT fields from the outer writes, so their absence on the outer type is asserted (#1187 F2).
      R3 Python and TS: x = a (a: Account), then an inner callable declaring a: Other writes x.first. Expect no Other.first and no false field_leak. Rust typed closure param |a: &mut Local| a.cell.set(1) inside fn(a: &mut Account) emits Local.cell or nothing, never Account.cell.
      R4 Rust: owned_copy (let local = a.row; local.name = 1) gives no CopyRow edge. Reassignment (x = &mut detached; x.name = 1) gives no Account.rows and no Item.name on the original place. `*x = v` through a get_mut alias still emits.
      R5 Entry: the alias `let e = a.counts.entry(1); e.or_insert(2)` emits a.counts. Bare ReadOnlyMap.or_insert stays quiet. iter_mut().take(1) inside a for loop with x.name store gives exactly one Item.name occurrence and no Account.rows.
      R6 Python annotation_only (a: Other then a.first = 1 with a: Account param) keeps Account.first. TS var_block (var a = other inside a block) drops later writes for the rest of the function. TS let in a block keeps post-block writes. Python/TS element alias and iterator rows over typed Row collections link a.rows.[].name.
      R7 Turbofish: consume(ConstGen:: <{4 >> 1}> ::shift_parse) and the newline variant link shift_parse, next to the existing fn-pointer and const controls.
      Gate hygiene unchanged: duplicates/dead_tails/lint 0, tangle 0 with no value entry, strict clippy, scoped tests.
    - 'Owner decision on impl rejection #1209 (2026-12-11): fix only item 2 (deref copy `let mut copied = *reference` and similar by-value copies must not alias — false Mutates edges) in this task. Items 1 (`Some(mut row)` / mutable iterator bindings losing real writes) and 3 (typed Option::as_mut / HashMap::get_mut stores missing destination) need receiver/type facts and are deferred to LS-007 (language facts layer) and recorded for wave-6 triage; reviewers must treat them as out of scope. TS static-initializer limitation #1210 deferred as well.'
    - 'Owner decision (2026-12-11) on the w4 shallow_module blocker: option A. Refine shallow_module to measure behavior, not type API: methods of types declared in the same file and trait implementations do not count as shown behavior; count free functions (language-agnostic, from AST/profile facts, no language literals in shared lint code), with lint-eval/test examples. Then remediate what remains and remove the corresponding allow.yaml entries, plus row_decode.rs. If the residual remediation cannot fit the task budget, stop and report the residual list with a proposal (wave-6 triage or AR-008) instead of overrunning or adding allow entries.'
    - 'Owner decision 2026-12-11 (LS-005 wave 4, option A): after shallow_module counts only callables, 57 findings remain (53 baselined + 4 newly measured: languages/rust/registrations.rs, reader/search.rs, acdd-state store/sqlite/reader.rs, store/sqlite/row_decode.rs). They stay in .acdd/lint/allow.yaml as a shrinking list, one reason per entry, owned by new AR-008 task deepen-shallow-modules (AC-05), which also makes the rule measure depth. LS-005 AC-03 and INV-ZERO-ALLOW-BASELINE amended accordingly (task contract_revision 5).'
    - 'Owner decision 2026-12-11 (LS-005 wave 4, #1233): the refined intra_crate_type_homonym rule is proven by the real-index test rows in tests/core/arch_lint.rs, not lint eval. lint eval support for built-in rules (one evaluator registry replacing the cognitive-complexity rule-id special cases, plus eval examples for intra_crate_type_homonym and shallow_module) moves to LN-008 task builtin-rule-eval-fixtures (AC-04). Task target amended, contract_revision 6. #1233 is closed by this decision.'
    - 'split-multi-domain build (w5): (1) LN-004 file_domains fixed in classify_files: a contracted multi-symbol unit (type+impl) now counts as a cluster/hub side when >=15% of lines; component lines are measured as one union; lint-eval baseline_files paths go through normalize_rel_path. Live classification after the fix: 22 multi_domain files above 1000 lines (pre-fix list had 14; newly multi_domain: manifests/syntax.rs, languages/types.rs, ingest.rs, manifests/semantic.rs, python profile_linker, ts dom, context/markdown.rs, registrations.rs, seam.rs). All split; workspace now has 0 multi_domain files above 1000 lines. (2) ScopedTempDir rule: a rule holds one ast pattern, so ARCH-TEMPDIR-SINGLE-OWNER keeps env::temp_dir() and two sibling rules ARCH-SCOPED-TEMPDIR-SINGLE-OWNER (bare create) and ARCH-SCOPED-TEMPDIR-SINGLE-OWNER-QUALIFIED (path-prefixed create) enforce the widened invariant with named production exclusions; eval fail/pass/skip examples pass. (3) Net production LOC overhead of the 22 splits is about +370 (imports, module decls, visibility) vs max_net_loc 250; no BUDGET_OVERRIDE requested, owner to accept.'
    - '{"approved_max_net_loc": 400, "reason": "Coordinator one-time budget raise for split-multi-domain-files-and-tempdir (1.48x of 250): the LN-004 file_domains fix raised multi_domain files above 1000 lines from 14 to 22, and the overrun is module declarations, imports and visibility from domain-seam splits, not new logic. Reviewers must still reject duplicated or speculative code."}'
    - 'Owner decision 2026-12-11 (#1238): add test-support = [] to crates/acdd-core/Cargo.toml (owner-approved protected-path edit for this task only) so the platform/sys.rs CgroupFixture test moves into tests/core; no test-only ScopedTempDir exclusions may remain. Root workspace Cargo.toml may enable acdd-core/test-support for the test binaries if needed (same approval).'
    - 'ESCALATION (net LOC, w5b rework): measured net production LOC is about 496 against the approved 400 (#1239): reviewed candidate b9e38946 measured +400, this rework adds about +96 prod lines (git numstat of non-test Rust/TOML paths between b9e38946 and the rework tree: +123/-27 outside inline-test deletions; the html gating, visitor.rs and typescript/mod.rs no longer grow). The overage is entirely the narrow cfg(any(test, feature=test-support)) seams that findings #1240/#1242 and owner decision #1244 require so that no test-only ScopedTempDir use or exclusion remains: acdd-core fs::test_support + sys probe (+35), acdd-state write_exclusive_registration probe (+11), Server::with_extra_domain_providers (+10), reload test_support (+17), cli::run_argv_with_writer (+7, restores the portable failing-writer coverage), DependencyRegistry::framework_scope_projection plus pub ManifestSource seam (+15, restores source-vs-disk parity), routes facade re-exports (+5, keeps visitor.rs from growing), html feature gates (+4), Cargo features (+2). Already deleted: the speculative collect_from_source_inventories builder, a second reload wrapper, a third fs wrapper and all typescript facade re-exports. Options: (a) owner accepts about +96 as test seam code (no new subsystem, no logic), (b) drop the cli/dependency_registry restorations (not acceptable: weakens test strength). I proceed with (a) and submit; reviewers must still reject duplicated or speculative code. No BUDGET_OVERRIDE requested.'
    - 'Correction to #1246: the numstat sentence is imprecise. Exact figures: git numstat of non-test Rust/TOML paths between reviewed tree b9e38946 and the rework tree adds 133 lines; about 37 of the deleted lines are production (visitor/typescript/hooks/registry gating and wrapper cleanups), the remaining deletions are inline test bodies moved to tests/. Net production delta versus b9e38946 is about +96, so the total versus the pre-wave base is about 496 (reviewer-measured +400 at b9e38946). Everything else in #1246 stands.'
    - '{"approved_max_net_loc": 500, "reason": "Owner approval 2026-12-11 (second raise, under 2x of 250): the ~96 lines above 400 are the cfg(any(test, feature = \"test-support\")) seams required by #1242/#1244 to move ScopedTempDir tests into tests/. Reviewers still reject duplicated or speculative code."}'
    - 'Decision 2026-12-11 (LS-005 wave 5, #1249 item 1), following owner precedent #1234: the rule engine allows one ast_pattern per rule, and any-of combinators are LN-008. AC-03 now names the ARCH-TEMPDIR-SINGLE-OWNER rule family (temp_dir rule plus the short and qualified ScopedTempDir sibling rules with shared production-owner exclusions); LN-008 ast-pattern-combinators-and-rule-merge merges them. Task contract_revision 5. #1249 item 1 is closed by this amendment; items 2 (CLI adapter fallback return-value assertions) and 3 (receipt corrections) remain for the builder.'
    - 'Owner decision 2026-12-11 (LS-005 wave 6): accept the language-agnostic pass_through/field_leak rule refinements (trait-impl members, cross-package boundary facades, non-exported fields mutated in their own file) proven by real-index lint test rows; lint eval for built-in rules stays LN-008. The residual 203 pass_through and 388 field_leak warnings move to new milestone AR-010-pass-through-and-field-leak-remediation (per-crate tasks). AC-04, INV-ZERO-ALLOW-BASELINE and the task target are amended (task contract_revision 4). The builder posts a per-crate receipt of the residual warnings and submits; no allow.yaml entries.'
    - 'Owner decision 2026-12-11 (LS-005 wave 6 escalation, #1265/#1267): reopen triage-and-remediate-pass-through.build; further review cycles are allowed as needed for this task. Fix only: Rust field visibility from the visibility_modifier node (no modifier = private, plain pub = public, any pub(...) = restricted/not persisted; robust to whitespace and comments), plus collect_field_leaks cognitive complexity <= 20.'
    - '{"decision":"Owner decision 2026-12-12 on #1272: the restricted-visibility miss for out-of-line Rust module files (pub(in crate::x)/pub(super) fields written from src/x/y.rs; linker compares src.lib.x with src.x.y) is pre-existing module-path resolution debt, also missed by the predecessor; it is handed to LS-007 type-and-path-facts (profile-owned module-root-file and relative-root rules). It does not block triage-and-remediate-pass-through. Also accepted: ast/visitor.rs and linker/rust/linker_impl.rs end the task at unchanged size (arch review cf5d90ba); their splits stay with LS-006/AR-010.","refs":[1272]}'
    deferred_findings:
    - 'Non-blocking note from the blueprint re-review: rule-catalog-hygiene-and-enforcement-gaps lists ''docs/architecture/modularity.md or docs/adr/0001'' as the home for the INV-WORKSPACE-SERVICES-SINGLE-OWNER acdd-rule blocks. Its scope admits docs/architecture/ but not docs/adr/, so the builder should place the rule blocks in docs/architecture/ or request extend-scope for docs/adr/0001.'
    - 'Product finding (not blocking LS-005 wave 0; owner already admitted relations.rs): scope admission paths disagree. Builder''s explicit extend-scope for crates/acdd-index/src/ast/relations.rs was refused with TASK_SCOPE_CONFLICT (plan_extend_scope_with_obs runs within_owners + check_task_scope_overlap), yet acdd verify silently admitted the same path as extended_scope reason auto:lazy_scope (crates/acdd-state/src/machine/scope.rs plan_auto_admit_lazy_scope, called from usecases/verify.rs:295). Lazy mode is documented as protected_paths-only for worktree-isolated tasks, so this is by design for writes, but plan_auto_admit_lazy_scope skips both the spec owners confinement and the cross-task reservation check that manual extend_scope enforces. Result: a path another open task reserves can be auto-admitted without any signal. Suggested fix: have plan_auto_admit_lazy_scope apply the same check_task_scope_overlap / within_owners policy (fail with TASK_SCOPE_CONFLICT or at least emit a diagnostic), or relax manual extend_scope to match Lazy semantics, so both paths share one policy owner.'
    - 'Arch review round 2 (arch-reviewer-opus-ls005-w1b), rule-catalog-hygiene-and-enforcement-gaps: PASS. Deferred, non-blocking: (1) the design-depth invariant default is still written twice as an unwrap_or(DEFAULT_INVARIANT), once in rules.rs embedded_universal_rules and once in design_depth/mod.rs collect_design_depth_violations. Both use the one shared const and the matrix 1b plus a zero-config scratch repro prove parity, but a single fn (effective design-depth invariant) would make it structural. A rules.yaml override of an embedded dd rule''s invariant is not reflected on the disk path. (2) db/lint wide_directory grew 16->17 entries with engine_catalog.rs. Coordinate with the tangles/regroup task. (3) src/state_bridge/common.rs prod line 1028->1029 (1-line defect fix, warn band 1000-1200). Split it along a domain seam when it is next touched. (4) #1147 (b)-(e) remain follow-ups: route code_tools.rs and guide.rs through WorkspaceServices, document the validate.rs primary fallback, and use shared consts for duplicates.* and docs.* ids. (5) rule_catalog --rule no longer matches invariant ids. This is consistent with run_lint_with_diff and documented in cli.md, inputs.rs and lint.rs help, and it is a user-visible change worth a CHANGELOG line.'
    - 'arch_review round 6 (arch-reviewer-opus-ls005-w1f) PASS, non-blocking follow-ups: (1) typescript/params.rs slot(): for a JS assignment_pattern whose left side is a destructuring pattern, identifier_name() picks the first identifier child, which is the default value, so the slot is misnamed. Probe: ''function wrapDef({ a } = defaults, c)'' gives params ["defaults","c"]. The slot count is preserved, and pass_through/test_only_param only use slot count, positional index and Python keyword names, so lint output does not change. Fix: prefer the ''left'' pattern text when left is not an identifier. (2) rust/value_flow/types.rs extract_callable_signature and value_flow/collector.rs init_function_parameter still detect only bare self_parameter. They do not reuse params::is_receiver, and this is pre-existing and out of scope. (3) The call-site scan_paren_args lexer remains in the generic layer, as deferred in #1159(a); it needs a per-language call-argument fact. (4) No docs mention the details.params dependency of pass_through/test_only_param, and no profile-matrix test asserts params (#1159 b/d). (5) src/state_bridge/common.rs grows 1027 -> 1029 prod lines (file > 1000) with a one-line worktree override fix, and relations.rs/dispatch.rs carry rustfmt-only churn.'
    - 'impl_review pass note (non-blocking): Rust params for ''ref mut x'' are stored as ''mut x'' (strip removes only one leading mut/ref prefix). Positional Rust calls are unaffected, so pass_through and test_only_param do not change. Not a reject.'
    - 'arch_review w2d deferred (non-blocking): (a) path-keyed lint baseline re-keys moved files: cognitive_complexity 31->54 ''new'' while --no-baseline values are identical (519=519); rename-aware baseline follow-up per #1171(3). (b) resolve_inferred_receiver_member complexity 34->37 from wave-0 chained_write; wave 3 should absorb. (c) new pass_through: SchemaDef::non_empty_array, html has_attribute, rust mutations binds/binds_let -> pass_through triage wave. (d) 2 stale shallow_module allow entries (93 entries, 91 suppressed) -> remediate-shallow-modules-and-homonyms. (e) unused_public_api/mod.rs ''use facts::*'' glob import. (f) doc path drift -> handoff docs scan.'
    - 'Non-blocking deferrals from arch_review w3b (for shallow/split/triage waves). (e1) ast::relations::MutationShape went from pub(crate) to pub because it is now the type of the pub SyntaxGrammarSpec.mutations field. Its fields stay pub(crate), so it is an opaque new public type name. An impl Default for &''static MutationShape exists only to keep #[derive(Default)] on SyntaxGrammarSpec. Consider dropping the derive when types.rs is split. (e2) syntax::binding_names now treats closure_parameters as a binding list, so BindingCollector params for Rust closures change for scope analysis beyond mutates (a fidelity improvement, not separately measured on call edges). (e3) The candidate''s own code adds 2 field_leak warnings (places.rs Place.segs written from PlaceVocab, visitor ScopeTraversal.places) and 2 pass_through (places.rs assigned, typescript/mutations.rs const fn callable). These are offset by the removal of binds and binds_let, so pass_through nets 0. (e4) visitor.rs (1803 lines) grows +13 for the S1 dispatch, which #1188 mandated. The split belongs to the split wave. (e5) PlaceFrames is a parallel stack kept in lockstep with ScopeTraversal.frames. Embedding FrameSites in ScopeFrame would make the pairing structural. (e6) shadows_param still scans Param sites regardless of position (#1187 deferred b). (e7) The extraction row owned_copy still emits a local.name reference. The persisted graph has no CopyRow field_leak only because the linker leaves the copy untyped, so the guarantee lives in the linker rather than the extractor. (e8) path_without_generics now allocates for every scoped_identifier, where before it borrowed when there was no turbofish. Check hot-path cost with a release timing in the perf wave.'
    - 'Non-blocking deferrals from arch_review w3c (candidate tree 5f83d882). (f1) languages::mutation_shape is a second crate-private id switch next to ProfileLinker::linker. It is justified because it keeps the public SyntaxGrammarSpec/LanguageProfile surface unchanged (#1190 F3), follows the existing precedent, lives in the languages facade rather than in shared linker or lint code, and the routing test binds the kinds to the shape. When profile.rs is split, fold both switches into one crate-private profile-internals dispatch so there is one id-to-owner table. (f2) PlaceFrames::record picks the frame depth from Role: a non-Param binder on a frame-opening node records one frame up. That is right for the TS class name, but Rust closure_expression params (Role::Local) also land in the enclosing frame. Results stay correct because Reach::Node bounds them by position, but the rule should be explicit binder data (for example a names-enclosing flag), not inferred from Role. (f3) TypeTarget::collection and sequence_base are an inherent impl on a value_flow type placed in semantic_context/mod.rs to satisfy the types.rs ratchet. They would read better as private free fns beside their only consumer, type_resolution.rs. (f4) PythonReceivers.build extends assigned_members with declared class-body bindings, so the name no longer matches the content (declared_or_assigned). (f5) This round adds one field_leak to its own code: visit_event mutates ScopeTraversal.places, the same case as #1193 e3/e5. Embedding FrameSites in ScopeFrame would remove both the lockstep stack and this leak. Earlier #1188 d1-d3 and #1193 e6-e8 still stand.'
    - '{"owner":"binding-aware-mutation-and-value-flow","candidate":"0eb57747f3456ab8c4fbcb0bd00a54ff1ddc192b","note":"Non-blocking test-strength follow-up. The exact persisted matrix distinguishes source and target paths, and enum_take uses a compiler-valid `i += 1`. The shared emitter drops bare-root LHS writes before alias resolution, so that negative row would stay quiet if the index alone wrongly acquired the element origin. A tested rustc-valid control uses `for (i, row)`, `let mut saved = i; let _ = &mut saved; row.n = 1;`. The scratch CLI index persists only Row.n at the last line. If the index acquired the element origin, the moved-alias and mutable-borrow path would surface an extra Account.rows occurrence. Fixture: `.acdd/tmp/ls005-w3b-r5/enum-check/probe.rs`."}'
    - 'Non-blocking deferrals from arch_review w3d (candidate tree 0eb57747). (g1) rustfmt gives up silently on 11 binder/vocab rows longer than 100 columns in languages/{rust,python,typescript}/mutations.rs and ast/places.rs (for example the Python named_expression row at 112 columns). fmt --check passes, so this is cosmetic, but local consts (like NAME/ASSIGNED) would keep the rows formattable. (g2) #1201 lists single-pass gaps that docs/architecture/indexing.md does not name: Python except-as (grammar 0.21 has no field), global/nonlocal, TS for (var a of ...) and for (a of ...) without a declaration, and named function expressions. The doc names only hoisting and comprehension variables. Add them in the docs scan. (g3) The routing test exempts kinds by profile.id()=="javascript" plus grammar absence (id_for_node_kind==0). This is acceptable because it is test-only, sits in the languages facade, and only skips kinds the JS grammar does not have. If a second shared-shape dialect appears, make it a per-spec dialect fact instead of an id literal. (g4) PlaceVocab::origin treats a bare root (empty segs) as a ''moved'' candidate. It aliases only when the root already resolves to an Alias site, so Rust owned copies stay Value. Keep a negative row with an owned by-value rebinding of a non-alias local when the matrix is next touched. Earlier #1188 d1-d3, #1193 e5-e8 and #1198 f1/f3-f5 still stand. #1198 f2 is closed by Role::Declared.'
    - '{"owner":"binding-aware-mutation-and-value-flow","candidate":"56459e0ff9b5b48c71a81654b22ed30414bc2e2c","note":"Non-blocking resolver follow-up from the #1208 TypeScript smoke sweep. In sweep.ts:9, `class Scope { static { var a = new Other(); a.second = 6; } }` correctly emits no enclosing Account.second and the post-class Account.third persists. The graph also has no Other.second for the static initializer write itself, because the index has a class node and no callable node for its static block. The current AC-06 callable-owned write contract does not require a separate static-initializer owner. Related function/method/generator controls all resolve their own parameter targets. Evidence: .acdd/tmp/ls005-w3b-r6/sweep/sweep.ts and exact-occurrences.tsv."}'
    - 'Non-blocking deferrals from arch_review w3e (candidate tree 56459e0f). (h1) ast/syntax.rs callable_scope_kind is a pre-existing cross-language node-kind table. Adding generator_function and generator_function_declaration extends that existing owner of BindingCollector scopes, so it is not a parallel list and is acceptable. But the TS callable fact now lives in three places: callable_scope_kind, the SyntaxGrammarSpec declaration/scope lists, and typescript/mutations.rs CALLABLES/KINDS. When profile.rs/types.rs are split, derive callable_scope_kind from per-spec scope data so a new callable kind is declared once. (h2) Rust adds match_pattern to PlaceVocab.transparent, which is also the expression-unwrap list used by place(). This is harmless because patterns never reach place(), but pattern wrappers and expression wrappers are different concepts. Split them if a grammar ever has a kind that is both. (h3) The payloads rule (one variant layer, one sub-pattern) does not check that the value is an accessor result. Any alias matched by a single-name tuple_struct_pattern binds through. This is sound under Rust default binding modes for references, but indexing.md describes it narrowly as over a borrowing accessor. (h4) The routing test now skips grammar-absent kinds for every profile and asserts only that each kind exists in some grammar. A kind placed in the wrong profile''s vocabulary that exists in another grammar would pass. This is an acceptable test-only trade for removing the javascript id literal (#1204 g3 closed). #1204 g1/g2/g4 are closed. Earlier #1188 d1-d3, #1193 e5-e8 and #1198 f1/f3-f5 still stand.'
    - '{"owner":"binding-aware-mutation-and-value-flow","candidate":"785dfedc46c2969597b430dd4e84818ae85c624c","note":"Non-blocking follow-up. A Rust reference move with a comment immediately after the opening parenthesis (`let moved = (/* comment */ reference);`) loses a real Row.n write. The rustc runtime probe changes the field, but the CLI index persists zero Mutates occurrences. Both the pre-fix recursion and current bare() select the first named child, so this is the existing comment-trivia behavior. The previously verified comment-free wrapped reference move still emits Row.n. Fixture: .acdd/tmp/ls005-w3b-r8/comment/src/lib.rs."}'
    - '{"owner":"AR-008 deepen-shallow-modules","note":"Non-blocking (arch_review w4). shallow_module now filters on NodeKind::Function only, so ALL methods drop out of both shown and hidden counts, including inherent methods whose type is declared in another file and private methods that represent hidden depth. Owner decision #1224 scoped the exclusion to methods of same-file types and trait impls. Acceptable as interim measurement per #1226; AR-008 should revisit (count methods whose owner type is declared elsewhere; credit private methods as hidden depth). Also: allow.yaml reasons are one identical boilerplate comment per entry; AR-008 may refine per-module reasons as entries are worked."}'
    - '{"owner":"AR-008 / LN rule-engine hygiene","note":"Non-blocking (arch_review w4b). collect_type_homonym_violations still spells the edge kind as the literal contains while the same query uses NodeKind constants; switch to EdgeKind::Contains.as_str() when the file is next touched. Homonym lint-eval proof (#1227 item 2): eval dispatch only supports cognitive_complexity rule-yaml fixtures; extending eval to built-in multi-file syntax rules belongs to LN-008 rule-engine expressiveness, not this task."}'
    - 'Deferred (owner decision needed): 5 inline tests still construct ScopedTempDir because no public seam exists without widening visibility or adding test-only API, so their files are named temporary exclusions in both ScopedTempDir rules: acdd-core platform/sys.rs (cgroup fixture), acdd-index pipeline/tests.rs (delta rollback matrix needs cfg(test) PipelineTestHooks), acdd-state store/sqlite/notify.rs (write_exclusive_registration symlink test), src/cli/reload.rs (private macOS helpers), src/mcp/tools/mod.rs (needs cfg(test) extra_domain_providers). Options: tempfile dev-dependency (protected Cargo.toml), test-support gate for hooks, or accept exclusions. Also: source_registry_scope_parity_matrix lost its cfg(test) source-vs-disk equality when relocated (concrete scope assertions kept). oversized_callables files deferred to LS-006; cohesive warnings remain.'
    - '{"owner":"LS-005 triage-and-remediate-pass-through / AR-008","note":"Non-blocking (arch_review w5). (1) ARCH-SCOPED-TEMPDIR-SINGLE-OWNER and -QUALIFIED repeat the same 16-entry exclude list. If the rules loader accepts YAML anchors, share one list with an anchor, or have LN-008 support several patterns in one rule. (2) eval.rs falls back to the raw path when normalize_rel_path returns None. An invalid fixture path should fail rather than score under the raw path. (3) src/format keeps presentation_{budget,page_tails,uris}.rs as siblings of presentation.rs while other splits use directory modules. Consider presentation/ when the file is next touched."}'
    - 'AR-010 receipt (triage-and-remediate-pass-through, w6, on ab5296a6 + refinements). Remaining 203 pass_through: acdd-index 140 (semantic/types.rs push_* 12, languages/profile.rs 8, languages/support/value_flow_core.rs with_* 7, typed_facts/binary.rs 6, ast/syntax.rs 6, db/writer/ingest.rs, linker/semantic_context, linker/value_flow/lookup.rs), host src 33 (src/mcp/tools/mod.rs 17, state_tools.rs 3, inputs.rs 2, response.rs 2, state_bridge 3, format 3, cli 1, telemetry 1, server/worktree 1), acdd-state 13, acdd-core 10 (format.rs sha256 helpers, fs.rs, git.rs, path_policy.rs, config/paths.rs; intra-crate callers only), acdd-spec 7. Remaining 388 field_leak: acdd-index 221 (languages/html/javascript.rs 15, typed_facts/catalog.rs 12, ast/visitor.rs ~30, linker/resolution/imports.rs 11, db/writer, unused_public_api), acdd-state 139 (workflow/inherit.rs 65, context/budget.rs 13, machine/submit/swarm_transitions.rs 12), acdd-spec 19 (roadmap/graph.rs 19), host src 7 (mcp/tools/inputs.rs 6, cli/lint.rs 1), acdd-core 2. Top owner types: Facts 127, GateDef 37, TransitionPlan 26, ClaimResp 19, ResolvedWorkflow 18, DependencyGraphData 18, Node 13, FileResolver 12, Reference 10, ImportContext 10. Totals: lint 660 warnings/0 errors (arch 591, syntax 69); pass_through 412->203, field_leak 528->388.'
  metrics_summary:
    decisions_count: 27
    deferred_findings_count: 18
    failed_traces: 1
    passed_traces: 83
    task_receipts_count: 7
    tasks_cancelled: 1
    tasks_completed: 7
    tasks_total: 8
    total_claims: 114
    total_review_cycles: 6
    total_traces: 84
---

# LS-005: Cross-type `field_leak` indexer fidelity and design-depth baseline remediation

Promotes the post-`LN-002` remediation plan into an execution milestone after [LN-004](LN-004-file-domain-analysis-and-complexity-ceiling.md) in the `v0.9.1` lint-debt release: first complete cross-type `EdgeKind::Mutates` extraction in `crates/acdd-index`, then burn down all `allow.yaml` baseline entries, structural warnings, and `LN-001` `ScopedTempDir` carry-overs across the workspace, then triage the warnings reported by the `LN-003` built-in rule pack, and repair the rule catalog. Oversized files are split along domain seams using the [LN-004](LN-004-file-domain-analysis-and-complexity-ceiling.md) classification (`INV-SPLIT-ALONG-DOMAIN-SEAMS`); cognitive-complexity debt belongs to `LS-007`.

Baseline measured on `dev` after `LN-003` with `acdd lint --categories all` and the file-size warning threshold at 800 lines: 0 errors and 522 warnings (97 more suppressed by `.acdd/lint/allow.yaml`, which holds 91 `shallow_module`, 4 `wide_directory`, and 3 `tangle` entries).

| Rule | Warnings | Task |
|---|---:|---|
| `arch.design_depth.pass_through` | 373 | `triage-and-remediate-pass-through` |
| `syntax.file_prod_lines_exceeded` | 92 at 800 lines; 63 at the new 1000-line threshold (38 above 1200) | `split-multi-domain-files-and-tempdir` |
| `dead_tails.unreachable` / `dead_tails.phantom_tested` | 19 / 17 | `remediate-tangles-wide-dirs-and-dead-tails` |
| `syntax.intra_crate_type_homonym` | 12 | `remediate-shallow-modules-and-homonyms` |
| `duplicates.reuse_hint` / `duplicates.similar` | 5 / 3 | `remediate-tangles-wide-dirs-and-dead-tails` |
| `arch.design_depth.test_only_param` | 1 | `triage-and-remediate-pass-through` |
| `arch.design_depth.field_leak` | 0 today; new warnings appear once Wave 0 emits `Mutates` edges | `triage-and-remediate-pass-through` |
| `syntax.cognitive_complexity_exceeded` | 0 reported; 521 hidden by the Git-baseline ratchet | LN-004 (ceiling), LS-007 (remediation) |

The rule audit also found catalog and enforcement defects that report no warnings: 37 repo rules (re-measured on `dev` after LN-004; each must be checked against live symbols) guard deleted symbols, the `duplicates` catalog id does not match the emitted ids, and two architecture invariants have no enforcing rule. `rule-catalog-hygiene-and-enforcement-gaps` owns them.

## Tasks in this milestone

### task: cross-type-field-leak-mutates-extraction

```yaml
task_ref: cross-type-field-leak-mutates-extraction
target: Emit EdgeKind::Mutates edges for cross-type field writes, &mut field borrows, and indexed/interior-mutability mutations across crates/acdd-index/src/languages/ and linker/ so arch.design_depth.field_leak enforces real encapsulation, and emit reference edges for Rust functions passed as values (function-pointer arguments such as the decode_*_row helpers in acdd-state row_decode.rs) so dead_tails stops reporting them as unreachable; never delete those helpers
scope:
- crates/acdd-index/src/languages/
- crates/acdd-index/src/ast/relations.rs
- crates/acdd-index/src/linker/
- crates/acdd-index/src/db/lint/design_depth/
- tests/languages/
- tests/linker/
- tests/query_context/
- docs/architecture/indexing.md
- crates/acdd-index/AGENTS.md
extended_scope:
- path: crates/acdd-index/src/ast/relations.rs
  reason: auto:lazy_scope
tags:
- default
contract_revision: 3
status: completed
receipt:
  run_id: LS-005-field-leak-fi-20261210112103-998830-1
  node_cursor: root:cross-type-field-leak-mutates-extraction.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-opus-ls005-w0
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 64de25ca656a946fccc0be51f008616df6faf163
  committed_oid: 945d1b8459fcfa3d01494046d2cd1fe2cc68c6d1
  accepted_at: 2026-12-10T12:54:07.079Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~500` net prod LOC (450 for Mutates extraction plus ~50 for function-as-value references, with a tests/languages or tests/linker fixture).

### task: remediate-tangles-wide-dirs-and-dead-tails

```yaml
task_ref: remediate-tangles-wide-dirs-and-dead-tails
target: First fix the 7 wave-0 Mutates/function-value defects from the post-delivery audit (a later local that shadows a typed parameter must not bind the parameter type; written_member must keep index-then-field stores like self.items[i].name and whitespace-broken chains; drop the non-storing Rust methods iter_mut, values_mut, first_mut, last_mut, get_mut, as_mut and bare entry; resolve glob-imported functions and emit calls edges only to functions or methods, never to lowercase type aliases; strip turbofish segments in scoped paths and unwrap generic_function in mutating_access; handle *self.slot = x, Python annotation-only assignments as non-writes, TS delete a.x; scan shorthand struct field function values), each with a regression fixture, then break the 3 tangle SCCs except the value SCC in languages/rust/value_flow/expr.rs (its allow entry stays until binding-aware-mutation-and-value-flow removes it), reorganize the 5 wide_directory folders (4 baselined plus crates/acdd-index/src/db/lint), and resolve all 36 dead_tails and 8 duplicates warnings; gate test-only probes, constructors, and setters behind cfg(any(test, feature = "test-support")) with production field visibility unchanged (owner-approved test-support feature in the root and acdd-index manifests). Accessor-projection, local-alias, iterator-element, and scope-aware shadowing fidelity of Mutates belongs to binding-aware-mutation-and-value-flow, not this task
scope:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-state/src/
- src/mcp/server/
- src/state_bridge/
- Cargo.toml
- Cargo.lock
- crates/acdd-index/Cargo.toml
- .acdd/lint/
- tests/
- docs/adr/
- docs/architecture/
- docs/reference/
- crates/acdd-core/AGENTS.md
- crates/acdd-index/AGENTS.md
- crates/acdd-spec/AGENTS.md
- crates/acdd-state/AGENTS.md
- src/AGENTS.md
extended_scope:
- path: crates/acdd-spec/src/deps.rs
  reason: auto:lazy_scope
- path: crates/acdd-spec/src/draft.rs
  reason: auto:lazy_scope
- path: crates/acdd-spec/src/overlay.rs
  reason: auto:lazy_scope
- path: crates/acdd-spec/src/roadmap/discovery.rs
  reason: auto:lazy_scope
- path: crates/acdd-spec/src/roadmap/graph.rs
  reason: auto:lazy_scope
- path: crates/acdd-spec/src/roadmap/render.rs
  reason: auto:lazy_scope
- path: crates/acdd-spec/src/roadmap/types.rs
  reason: auto:lazy_scope
- path: crates/acdd-spec/src/schema.rs
  reason: auto:lazy_scope
- path: crates/acdd-spec/src/spec.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/common.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/git_ops.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/machine/helpers.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/machine/reopen_sync.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/machine/schedule_claim_verify.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/machine/submit.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/profile.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/roadmap_query_waves.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/runner.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/sqlite.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/usecases_e2e.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/usecases_queries_lifecycle.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/tests/state_integration/validate.rs
  reason: auto:lazy_scope
- path: src/cli/dispatch_code.rs
  reason: auto:lazy_scope
- path: src/cli/dispatch_state.rs
  reason: auto:lazy_scope
- path: src/cli/mod.rs
  reason: auto:lazy_scope
- path: src/format/lifecycle.rs
  reason: auto:lazy_scope
- path: src/mcp/tools/code_tools.rs
  reason: auto:lazy_scope
- path: src/mcp/tools/dispatch.rs
  reason: auto:lazy_scope
- path: src/mcp/tools/inputs.rs
  reason: auto:lazy_scope
- path: src/mcp/tools/mod.rs
  reason: auto:lazy_scope
- path: src/telemetry.rs
  reason: auto:lazy_scope
- path: Cargo.lock
  reason: auto:lazy_scope
- path: Cargo.toml
  reason: auto:lazy_scope
- path: crates/acdd-index/Cargo.toml
  reason: auto:lazy_scope
depends_on:
- rule-catalog-hygiene-and-enforcement-gaps
tags:
- default
contract_revision: 5
status: completed
receipt:
  run_id: LS-005-field-leak-fi-20261210112103-998830-1
  node_cursor: root:remediate-tangles-wide-dirs-and-dead-tails.deliver
  gate_id: deliver
  worker_id: deliver-codex-ls005-w2
  claim_revision: 1
  contract_revision: 1
  candidate_tree: badb11c7b6e1422ce3aa4668a675e1cf2f80f03a
  committed_oid: 5c7bffc9f96cbaf29c0333945337786f667b4280
  accepted_at: 2026-12-10T21:54:23.481Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    review_summary: The delivery claim tree matches the trees accepted by implementation and architecture review.
```

- **Wave**: `2` | **Budget**: `~600` net prod LOC (+100 for the wave-0 audit fixes, which must land first). Runs after `rule-catalog-hygiene-and-enforcement-gaps`: the wave-1 remediation tasks share `crates/acdd-index/src/`, `.acdd/lint/`, and `tests/`, so they run sequentially instead of concurrently.

### task: binding-aware-mutation-and-value-flow

```yaml
task_ref: binding-aware-mutation-and-value-flow
target: 'Resolve writable places from per-language binding and projection facts instead of text and method-name matching in shared code: each language profile emits, from its AST, the root binding of a written place with its projection segments (field, index, accessor result, iterator element) and lexically scoped binding sites with positions (Rust let/if-let/while-let/match arms and guards/for/closure params, Python and TS reassignments and block scopes), and the shared Mutates emitter consumes only those facts. Close the #1175 defects with regression rows: stores through accessor projections, local aliases of accessor results, and iterator element bindings are emitted; loop variables rebound to unrelated places, enumerate indices, and non-Entry or_insert methods are not; Python and TS rebinding drops only later writes and keeps writes outside the rebinding block; Rust match-guard bindings never take the outer type; turbofish stripping uses parser generic-argument spans so const-generic expressions cannot escape. Restructure the Rust value-flow evaluator into child-first evaluation so per-kind handlers combine already-evaluated children instead of recursing, with projection methods (map, and_then and the like) declared as profile facts rather than compared as strings, which removes the value tangle SCC and its .acdd/lint/allow.yaml entry'
scope:
- crates/acdd-index/src/languages/
- crates/acdd-index/src/ast/
- crates/acdd-index/src/linker/
- crates/acdd-index/src/db/lint/design_depth/
- .acdd/lint/
- tests/languages/
- tests/linker/
- tests/query_context/
- docs/architecture/indexing.md
- crates/acdd-index/AGENTS.md
depends_on:
- remediate-tangles-wide-dirs-and-dead-tails
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LS-005-field-leak-fi-20261210112103-998830-1
  node_cursor: root:binding-aware-mutation-and-value-flow.deliver
  gate_id: deliver
  worker_id: deliver-codex-ls005-w3
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 785dfedc46c2969597b430dd4e84818ae85c624c
  committed_oid: ea3eae265da5266a384bc59cb66e3e5c612c1e87
  accepted_at: 2026-12-11T08:08:02.974Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    review_summary: Bind Mutates extraction to scoped places and evaluate Rust value flow child-first
```

- **Wave**: `3` | **Budget**: `~500` net prod LOC (binding/projection facts and their per-language emitters plus the evaluator restructure, which is mostly moved code). Re-measure `mutates` edges and `field_leak` with full paging before and after and post the delta: `triage-and-remediate-pass-through` triages the resulting `field_leak` set.

### task: remediate-shallow-modules-and-homonyms

```yaml
task_ref: remediate-shallow-modules-and-homonyms
target: Make shallow_module count only callables, remove stale baseline entries, record the residual shallow_module list in .acdd/lint/allow.yaml with one reason per entry for AR-009 deepen-shallow-modules, and disambiguate the intra-crate type homonyms (rename types or refine the rule for function-local types at any nesting depth, proven with real-index lint test rows; lint eval support for built-in rules is LN-005 builtin-rule-eval-fixtures)
scope:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- .acdd/lint/
- tests/
- docs/adr/
- docs/architecture/
- docs/reference/
- crates/acdd-core/AGENTS.md
- crates/acdd-index/AGENTS.md
- crates/acdd-spec/AGENTS.md
- crates/acdd-state/AGENTS.md
- src/AGENTS.md
depends_on:
- binding-aware-mutation-and-value-flow
tags:
- default
contract_revision: 6
status: completed
receipt:
  run_id: LS-005-field-leak-fi-20261210112103-998830-1
  node_cursor: root:remediate-shallow-modules-and-homonyms.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-codex-ls005-w4
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 87e3fdd29dd1c2b7fb9e7b6760c7679aa3c58d3a
  committed_oid: 34674c9cd0d887c70bf24944b5df66c19281e31c
  accepted_at: 2026-12-11T13:18:44.354Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `4` | **Budget**: `~250` net prod LOC. Owner decision 2026-12-11: after the rule refinement 57 `shallow_module` findings remain (53 baselined, 4 newly measured); they stay in `allow.yaml` as a shrinking list owned by `AR-009` `deepen-shallow-modules` instead of being deepened here.

### task: split-multi-domain-files-and-tempdir

```yaml
task_ref: split-multi-domain-files-and-tempdir
target: First fix the LN-004 file_domains defects found by the post-merge audit (size-1 contracted units such as a type plus its impl must count as clusters and as hub sides when they pass the line-share test; overlapping units in one component are measured as one union, never double-counted; lint eval normalizes baseline_files paths with normalize_rel_path before scoring), each with a regression fixture, then split every multi_domain file along its LN-004 clusters below 1000 lines, list oversized_callables files (deferred to LS-007) and cohesive files (remaining warnings) in the receipt, move test uses of ScopedTempDir into canonical tests/ binaries, and extend ARCH-TEMPDIR-SINGLE-OWNER to ScopedTempDir with the production users named as exclusions
scope:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- .acdd/lint/
- tests/
- docs/adr/
- docs/architecture/
- docs/reference/
- crates/acdd-core/AGENTS.md
- crates/acdd-index/AGENTS.md
- crates/acdd-spec/AGENTS.md
- crates/acdd-state/AGENTS.md
- src/AGENTS.md
extended_scope:
- path: crates/acdd-state/tests/state_integration/sqlite.rs
  reason: auto:lazy_scope
- path: docs/memories/mcp-cli-and-surfaces.md
  reason: auto:lazy_scope
- path: docs/memories/tests-and-hygiene.md
  reason: auto:lazy_scope
- path: Cargo.toml
  reason: auto:lazy_scope
- path: crates/acdd-core/Cargo.toml
  reason: auto:lazy_scope
depends_on:
- remediate-shallow-modules-and-homonyms
tags:
- default
contract_revision: 5
status: completed
receipt:
  run_id: LS-005-field-leak-fi-20261210112103-998830-1
  node_cursor: root:split-multi-domain-files-and-tempdir.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-codex-ls005-w5
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 5468a2a46b6e13ef733a145f0371f5f8e07a5854
  committed_oid: 1476b529c974bb134007490be94e77f8ad24d33e
  accepted_at: 2026-12-11T18:45:33.703Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `5` | **Budget**: `~310` net prod LOC (+60 for the LN-004 file_domains and eval fixes, which must land before any split). Re-run `acdd query analyze --mode file_domains` before splitting: the `Mutates` edges from Wave 0 can change the clusters.


### task: triage-and-remediate-pass-through

```yaml
task_ref: triage-and-remediate-pass-through
target: 'Triage the arch.design_depth.pass_through, field_leak, and test_only_param warnings: exclude legitimate seams with language-agnostic rule refinements proven by real-index lint test rows, keep test_only_param at zero, and post a per-crate receipt of the remaining pass_through and field_leak warnings for AR-009, without allow.yaml entries'
scope:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-spec/src/
- crates/acdd-state/src/
- src/
- .acdd/lint/
- tests/
- docs/adr/
- docs/architecture/
- docs/reference/
- crates/acdd-core/AGENTS.md
- crates/acdd-index/AGENTS.md
- crates/acdd-spec/AGENTS.md
- crates/acdd-state/AGENTS.md
- src/AGENTS.md
depends_on:
- split-multi-domain-files-and-tempdir
- rule-catalog-hygiene-and-enforcement-gaps
tags:
- default
contract_revision: 4
status: completed
receipt:
  run_id: LS-005-field-leak-fi-20261210112103-998830-1
  node_cursor: root:triage-and-remediate-pass-through.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-codex-ls005-w6
  claim_revision: 1
  contract_revision: 1
  candidate_tree: cf5d90ba4bc8bb0db430853bb184c07b92c4aa5a
  committed_oid: c43fc6696f753b173788afd23f71b390b790f28c
  accepted_at: 2026-12-12T10:26:39.678Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `6` | **Budget**: `~500` net prod LOC (rule refinement stays small). Owner decision 2026-12-11: after the refinements 219 `pass_through` and 419 `field_leak` (receipt #1264) warnings remain (thin facades and public-field records mutated by sibling builders); reaching zero needs about 590 edits across four crates, so that remediation moves to `AR-009`.

### task: rule-catalog-hygiene-and-enforcement-gaps

```yaml
task_ref: rule-catalog-hygiene-and-enforcement-gaps
target: Align the rule catalog with emitted ids (duplicates.*, docs.*), delete the repo rules (37 candidates) guarding deleted review symbols and the dead spec_domain zone glob, add a qualified-path variant to ARCH-L2-HOTPATH-NO-REGEX-NEW, add rules for INV-WORKSPACE-SERVICES-SINGLE-OWNER and INV-DELTA-NO-SOURCE-IO and remediate their violations, fix the test_only_param pub(super) false positive and the pass_through invariant binding, link rules to their invariants, and add field_leak fail examples
scope:
- crates/acdd-index/src/db/lint/
- crates/acdd-index/src/languages/types.rs
- crates/acdd-index/src/languages/python/mod.rs
- crates/acdd-index/src/languages/typescript/mod.rs
- crates/acdd-index/src/languages/typescript/params.rs
- crates/acdd-index/src/languages/rust/mod.rs
- crates/acdd-index/src/languages/rust/params.rs
- crates/acdd-index/src/models/details.rs
- crates/acdd-index/src/ast/visitor.rs
- crates/acdd-index/src/languages/manifests/
- crates/acdd-index/src/reader/
- src/state_bridge/
- src/engine/
- src/mcp/server/
- src/cli/
- .acdd/lint/
- docs/reference/
- docs/architecture/
- tests/
extended_scope:
- path: src/mcp/tools/inputs.rs
  reason: auto:lazy_scope
- path: website/pages/lint_writing_docs_and_rules.md.in
  reason: auto:lazy_scope
- path: crates/acdd-index/src/ast/relations.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/linker/resolution/value_flow_phase/dispatch.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/ast/visitor.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/languages/rust/params.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/languages/typescript/params.rs
  reason: auto:lazy_scope
depends_on:
- cross-type-field-leak-mutates-extraction
tags:
- default
contract_revision: 4
status: completed
receipt:
  run_id: LS-005-field-leak-fi-20261210112103-998830-1
  node_cursor: root:rule-catalog-hygiene-and-enforcement-gaps.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-grok-ls005-w1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: b48e607fd673e2726cef9c4ab30ec9c23cdb4d65
  committed_oid: 1b8375cd99384b9933b108fc557c7a89901d6b03
  accepted_at: 2026-12-10T16:01:08.607Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~300` net prod LOC (deleting the stale rules is net-negative).
