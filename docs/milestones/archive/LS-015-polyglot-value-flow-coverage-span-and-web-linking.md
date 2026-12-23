---
id: LS-015-polyglot-value-flow-coverage-span-and-web-linking
title: Polyglot value-flow, coverage span storage seam, lexical type-only scoping, and web declarative linking
spec: contract
status: completed
depends_on:
- LS-013-cross-repo-indexer-accuracy-and-lint-guards
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/config/constants.rs
- crates/acdd-index/src/ast/
- crates/acdd-index/src/db/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/linker/
- crates/acdd-index/src/models/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/semantic/
- crates/acdd-index/src/typed_facts/
- tests/commitment_integrity/disk_index.rs
- tests/core/
- tests/incremental/
- tests/languages/python/frameworks/import_provenance.rs
- tests/linker/
- tests/mcp/tool_evolution/mcp_boundaries/sql_and_analyze/surface_and_state.rs
- tests/receivers/
- docs/architecture/
- docs/milestones/LS-015-polyglot-value-flow-coverage-span-and-web-linking.md
- ROADMAP.md
- CHANGELOG.md
invariants:
- 'INV-EXTERNAL-PROVENANCE-FAIL-CLOSED: External type provenance propagates deterministically through CommonJS `require(...)`, constructors, `await`/method chains, external-receiver callbacks, unwrapped qualifier fields (`ClassVar`/`Final`/`Readonly`), and open-MRO external bases without fabricating workspace links.'
- 'INV-TYPE-SLOT-CONFINED: Type-reference walkers stay confined to type slots while preserving value-expression callable walks inside metadata (`Annotated[T, Depends(fn)]`, `typer.Option(callback=...)`), rule prose never enters `coverage_expressions`, and same-span `(path_id, line, span, expression_id)` dedup is backed by a persisted `span` column in `resolution_coverage`.'
- 'INV-LEXICAL-TYPE-ONLY-SCOPED: Runtime `else:` branches and inner local imports shadow outer `type_only_import` bindings, `TYPE_CHECKING`/local imports stay excluded from `cycles.scc`, deferred annotations validate cleanly, and `lazy_exports` wire into package export tables.'
- 'INV-SHARED-CODE-LANGUAGE-FREE: Rooted document pointers, CSS bundle-aggregator sibling propagation, relative template loaders, and JS object-literal `this.<prop>` operate through shared declarative linker capabilities.'
acceptance_criteria:
- 'AC-1: `resolution_coverage` persists an occurrence `span` column across schema, writer, and reader so same-span dedup never hides distinct unresolved expressions on the same line.'
- 'AC-2: `TypeOrigin::External` propagates across CommonJS `require(...)`/`module.exports`, constructors, `await`/method chains, and external-receiver callbacks; generic field qualifiers (`ClassVar[T]`, `Final[T]`, `Readonly<T>`, including `objects: ClassVar` under `TYPE_CHECKING`) unwrap preserving provenance; and open-MRO external bases classify unoverridden members as `external`.'
- 'AC-3: Module-level `const`/object-literal value-namespace nodes own member callables; `kind="type"` aliases persist structured `aliased_type` `TypeExpr` (including PEP 604 unions); `TypeGuard`/`TypeIs`/`x is T` narrow receivers; generic `Type[T](...)` constructors, wrapper passthrough, callable aliases/re-exports, and convergent ternary initializers resolve.'
- 'AC-4: Higher-order callable value arguments emit `possible_calls` edges (including `ParamSpec`/fn-type params and `super().__init__`); type walkers skip metadata type-slot noise while keeping value walks for callables inside `Annotated[...]` (`Depends(fn)`, `typer.Option(callback=...)`); rule prose stays out of `coverage_expressions`; and resolved `(path_id, line, span, expression_id)` suppresses duplicate phantom `unresolved` rows.'
- 'AC-5: Runtime `else:` and inner imports shadow `type_only_import`; `TYPE_CHECKING`/local imports are excluded from `cycles.scc`; PEP 563 and TypeScript `import type` positions validate cleanly; PEP 562 `lazy_exports` wire into package exports; rooted document pointers (`#/$defs/*`, `#/components/*`), cross-stylesheet CSS `:root`/`@import` `var(--*)`, relative template loaders, dynamic HTMX URLs, JS object-literal `this.<prop>`, IIFEs, and non-module JS globals/inline `onclick`/`@click` link cleanly.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-23T06:16:33.090Z
  target_base: dev
  target_base_commit: 5fe0372a3adb1eb85497181f05c42fba074935c7
  task_receipts:
    external-provenance-qualifiers-and-open-mro:
      run_id: LS-015-polyglot-valu-20261222220513-1388983-1
      node_cursor: root:external-provenance-qualifiers-and-open-mro.deliver
      gate_id: deliver
      worker_id: deliver-ls015-extprov-r3
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 9963785ae0996f72ab1177b674ad314a9b539904
      committed_oid: a8f98518b8ee90c29f9dc87261815230ee0fbc70
      accepted_at: 2026-12-23T00:47:35.768Z
      need_proofs:
        external-provenance-qualifiers-and-open-mro.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (7 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.file_growth] crates/acdd-index/src/linker/semantic_context/context.rs:972 — production lines 970 -> 972 (limit 800)'
            - '[edit_pulse.file_growth] crates/acdd-index/src/linker/semantic_context/preparation.rs:889 — production lines 855 -> 889 (limit 800)'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/python/value_flow/assignments.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/linker/value_flow/callback_params.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/support/value_flow_core.rs'' relates to ''crates/acdd-index/src/languages/programming/python/value_flow/mod.rs'' (24 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/value_flow/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/value_flow/mod.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/value_flow/collector.rs'' relates to ''crates/acdd-index/src/languages/programming/python/value_flow/mod.rs'' (19 shared commits/callees)'
            execution_digest_salt: index_generation=6555b302db0b2d4e1b3143c1aeadb6abf6cf2c15df5f8ac4fd827223af575ddd;live_files_digest=09c878da56936c092ee0305fa256c0930e5d14b28bfc51fbe5b53b9269a4b1a6
      rollup:
        verified_invariants:
          applicable:
          - 'INV-EXTERNAL-PROVENANCE-FAIL-CLOSED: External provenance propagation, qualifier unwrapping, and open-MRO fallback reserve `no_verified_method` strictly for closed workspace hierarchies.'
          verified: []
    higher-order-callable-args-and-type-slot-confinement:
      run_id: LS-015-polyglot-valu-20261222220513-1388983-1
      node_cursor: root:higher-order-callable-args-and-type-slot-confinement.deliver
      gate_id: deliver
      worker_id: deliver-ls015-higherorder-r2
      claim_revision: 1
      contract_revision: 5
      candidate_tree: 968865f890a836986c9516160791cc9aa9881860
      committed_oid: 9130f2385e81ac37c0eaa90c25e39adbf5df1c51
      accepted_at: 2026-12-23T03:55:43.325Z
      need_proofs:
        higher-order-callable-args-and-type-slot-confinement.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/decorated_registration.rs'' relates to ''crates/acdd-index/src/languages/routes/registration.rs'' (9 shared commits/callees)'
            execution_digest_salt: index_generation=f50c0547590328dc9f086f234fe78a07a327994249674a50fe475a62f86239a1;live_files_digest=4bfc51ad6f6193c0a96e18ab240592e86a7d12a8373c01f9979bc6c3179a9d06
      rollup:
        verified_invariants:
          applicable:
          - 'INV-TYPE-SLOT-CONFINED: Value-expression metadata arguments never emit phantom type-reference diagnostics while preserving callable value edges, rule prose never enters `coverage_expressions`, and resolved spans suppress duplicate phantom `unresolved` rows.'
          verified: []
    occurrence-identity-and-coverage-span-seam:
      run_id: LS-015-polyglot-valu-20261222220513-1388983-1
      node_cursor: root:occurrence-identity-and-coverage-span-seam.deliver
      gate_id: deliver
      worker_id: deliver-ls015-span-r1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: dafe96ebddba0528c426d8854f21a0c0dcd843f6
      committed_oid: 3a0a238eae8a02c1ee62889c23d0b87db1381bda
      accepted_at: 2026-12-22T22:43:05.510Z
      need_proofs:
        occurrence-identity-and-coverage-span-seam.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/facade/overlay/graph_copy.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/graph_persistence/coverage.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/graph_persistence/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/models/types/graph.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/models/types/reference.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' relates to ''crates/acdd-index/src/db/lint/eval.rs'' (17 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/writer/delta.rs'' relates to ''crates/acdd-index/src/db/facade/overlay.rs'' (15 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/rust/semantic_context.rs'' relates to ''crates/acdd-index/src/linker/rust/resolution.rs'' (13 shared commits/callees)'
            execution_digest_salt: index_generation=7c87f6a6082d8725208998f10b0cdfc712859f619b38616ef6a84736cfdae349;live_files_digest=bec4c0eb4bf53ddf5ba0f7228a0943aea91be9df458357434bb7f6b8c4a8c803
      rollup:
        verified_invariants:
          applicable:
          - 'INV-TYPE-SLOT-CONFINED: Deduplication keys strictly on `(path_id, line, span, expression_id)` backed by persisted occurrence identity.'
          verified: []
    type-only-scoping-css-templates-and-js-scripts:
      run_id: LS-015-polyglot-valu-20261222220513-1388983-1
      node_cursor: root:type-only-scoping-css-templates-and-js-scripts.deliver
      gate_id: deliver
      worker_id: deliver-ls015-web-r3
      claim_revision: 1
      contract_revision: 5
      candidate_tree: b5c0e767553a7fadc4e61f9eedbd93b8b2474060
      committed_oid: bf647086f73da098e1094db4e2bd84402d65dcf0
      accepted_at: 2026-12-23T05:56:08.524Z
      need_proofs:
        type-only-scoping-css-templates-and-js-scripts.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (2 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/markup/html/handlers.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/markup/html/linker.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/python/template_loaders/bindings.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/python/template_loaders/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/python/template_loaders/static_path.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/pipeline/delta_frontiers/page_globals.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta_frontiers/template.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers/mod.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/resolution/value_flow_phase/inferred.rs'' relates to ''crates/acdd-index/src/linker/typescript/resolution.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/linker/lexical_and_web_links.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=d6d61c1033ef979c0b4e03ebcab7af99b1f50dfb1ecde81c4edd4b3455debc33;live_files_digest=47dea52baa685ec14a61a9c36144fd2cacf42616cff811e09a3007ee7213952b
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LEXICAL-TYPE-ONLY-SCOPED: Inner runtime imports and `else:` branches clear outer `type_only` status, `TYPE_CHECKING`/local imports never create false `cycles.scc`, and declarative web linking uses shared linker capabilities.'
          verified: []
    value-namespaces-type-aliases-and-narrowing:
      run_id: LS-015-polyglot-valu-20261222220513-1388983-1
      node_cursor: root:value-namespaces-type-aliases-and-narrowing.deliver
      gate_id: deliver
      worker_id: deliver-ls015-namespaces-r3
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 980eaf2497d1bf3abfed7c6875675db172df038c
      committed_oid: 437f0e6092f3e3397432652ff032c065fabc39db
      accepted_at: 2026-12-23T02:58:19.367Z
      need_proofs:
        value-namespaces-type-aliases-and-narrowing.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (5 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.file_growth] crates/acdd-index/src/languages/types/mod.rs:1000 — production lines 998 -> 1000 (limit 800)'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/typescript/value_flow/namespaces.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/typescript/value_flow/returns.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/linker/value_flow/evaluate/generics.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/linker/value_flow/evaluate/joins.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/linker/value_flow/evaluate/objects.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/support/value_flow_core.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/value_flow/mod.rs'' (23 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/typed_facts/string_table.rs'' relates to ''crates/acdd-index/src/typed_facts/binary.rs'' (21 shared commits/callees)'
            execution_digest_salt: index_generation=f1e3b8e1eede949bcc850313980001eeef99aaee4eba1dd4a5c69bb9bb0f3521;live_files_digest=37f15bbb2ce70a945ccdceadcea8ab595dca099dfc9ee0d6f7d3d6d7e41f933b
      rollup:
        verified_invariants:
          applicable:
          - 'INV-NO-HEURISTIC-FALSE-LINKS: Namespace bindings, alias unwrapping, narrowing, generic constructors, and ternaries resolve only when statically proven.'
          verified: []
  rollup:
    verified_invariants:
      applicable:
      - 'INV-TYPE-SLOT-CONFINED: Deduplication keys strictly on `(path_id, line, span, expression_id)` backed by persisted occurrence identity.'
      - 'INV-EXTERNAL-PROVENANCE-FAIL-CLOSED: External provenance propagation, qualifier unwrapping, and open-MRO fallback reserve `no_verified_method` strictly for closed workspace hierarchies.'
      - 'INV-NO-HEURISTIC-FALSE-LINKS: Namespace bindings, alias unwrapping, narrowing, generic constructors, and ternaries resolve only when statically proven.'
      - 'INV-TYPE-SLOT-CONFINED: Value-expression metadata arguments never emit phantom type-reference diagnostics while preserving callable value edges, rule prose never enters `coverage_expressions`, and resolved spans suppress duplicate phantom `unresolved` rows.'
      - 'INV-LEXICAL-TYPE-ONLY-SCOPED: Inner runtime imports and `else:` branches clear outer `type_only` status, `TYPE_CHECKING`/local imports never create false `cycles.scc`, and declarative web linking uses shared linker capabilities.'
      verified: []
    decisions:
    - |-
      LS-015 Architectural Blueprint Decision:
      1. Wave plan: 5 strictly linear tasks (Wave 1: occurrence-identity-and-coverage-span-seam [AC-1] -> Wave 2: external-provenance-qualifiers-and-open-mro [AC-2] -> Wave 3: value-namespaces-type-aliases-and-narrowing [AC-3] -> Wave 4: higher-order-callable-args-and-type-slot-confinement [AC-4] -> Wave 5: type-only-scoping-css-templates-and-js-scripts [AC-5]). Zero concurrent wave overlap.
      2. Schema bump & full consumer census (Task 1): Adding occurrence span to resolution_coverage requires bumping ENGINE_SCHEMA_VERSION 19 -> 20 in crates/acdd-core/src/config/constants.rs and updating crates/acdd-index/src/db/schema.rs, db/commitments/coverage_leaves.rs + tests.rs, db/facade/overlay.rs, models/types.rs, models/compact_graph.rs (CompactCoverage), linker/model/compact.rs (GraphPart), db/writer/*, db/reader/*, linker/resolution/*, linker/framework/framework_relations.rs, and db/lint/edit_pulse/rules.rs. Builders must use extend-scope for files outside initial task globs (constants.rs, db/schema.rs, db/commitments/, db/facade/overlay.rs, models/, linker/model/compact.rs, linker/resolution/, db/lint/edit_pulse/rules.rs; and in Task 5: db/traversal/cycles.rs [not cycles/], python/template_loaders.rs, python/value_flow/type_imports.rs). No protected_paths modified; adr_required=false.
      3. Split guards (INV-SPLIT-ALONG-DOMAIN-SEAMS): Split along domain seams before adding logic to files >=800 LOC (especially >1000 LOC: languages/support/value_flow_core.rs 1146, models/types.rs 1030; and >=800 LOC: semantic_context/context.rs 970, linker/python/profile_linker.rs 964, value_flow/types.rs 951, html/mod.rs 939, ts/dom/receivers.rs 899, py/value_flow/mod.rs 896, graph_persistence.rs 884, value_flow/evaluate.rs 874, ts/projections/mod.rs 862, preparation.rs 855, value_flow/initialize.rs 840, integrity_facts.rs 833, html/javascript.rs 830, overlay.rs 817, ts/value_flow/mod.rs 816, vue/mod.rs 805, type_resolution.rs 801, template_loaders.rs 800). Note dir_entries 15/15 limit in languages/programming/typescript/ and languages/programming/python/ (use directory modules when splitting).
      4. RETRO-023 follow-up disposition: Fold atexit.register(exit_hook) (#2991) into Task 4 (possible_calls value arg) and JS index.js re-export resolution into Task 3 (callable aliases/re-exports); keep all other 6 RETRO-023 follow-ups out of LS-015 scope.
      5. Worktree binary discipline: After Task 1 bumps ENGINE_SCHEMA_VERSION to 20, builders must run ./target/debug/acdd (not stale ~/.local/bin/acdd) for lint --changed including warnings.
    - '{"approved_max_net_loc": 650, "reason": "Wave 3 R2 remediation of #3028 (F1-F4) + #3029 (parenthesized TS ternaries, semantic/types/model.rs + typed_facts/ for generic Type[T] constructors & wrapper passthrough)."}'
    - '{"approved_max_net_loc": 950, "reason": "Wave 3 R2 implements F1-F4 (incl. generic Type[T] constructors & wrapper passthrough across Python+TS via semantic/types/ + typed_facts/), parenthesized TS ternaries, neutral guard marker, and clean splits. 0 lint/dup/dead_tails, all 4 test suites green, acdd verify PASS."}'
    - '{"approved_max_net_loc": 990, "reason": "Wave 3 R3 headroom for rustfmt + G1-G3 fixes from Opus #3033 (currently 943/950)."}'
    - '{"approved_max_net_loc": 700, "reason": "Wave 5 R2 closes all blocking findings from #3043 (Neon) and #3044 (Opus) incl. cycles.rs both directions, delta_frontiers/page_globals.rs, html/{handlers,linker}.rs split (<800 LOC, 0/0 lint), template_loaders/{bindings,static_path}.rs, os.path loaders, Jinja ./x, this.<prop> function forms. 0 duplicates/dead_tails, all 6 test suites green, acdd verify PASS."}'
    deferred_findings:
    - Non-blocking notes from impl_review r1 (span seam). (1) crates/acdd-index/src/db/commitments/coverage_leaves.rs:16-17 cmp_coverage_prefix compares left.2 twice; the second comparison is a redundant no-op introduced by this diff, order and digests are unaffected. Delete one line when the file is next touched. (2) Overlay copy of a non-zero span was verified live but no automated test asserts it; an assertion in the existing linked_worktree_overlay_parity test would cover it. (3) Readers that do not project span (compact coverage, symbols/inspect.rs analysis_gaps) can now return textually identical rows for repeated same-line occurrences, and unresolved/external counts count occurrences (about +1% rows on this repo).
    - 'Non-blocking notes from arch_review R2 (extprov). (1) The instance export is encoded as a magic module suffix "#instance": written by languages/programming/typescript/commonjs.rs exported_instance_module, parsed by strip_suffix in language-neutral linker/semantic_context/preparation.rs instance_export. The literal is duplicated and persisted in ExportBinding.module. A typed field on ExportBinding would be cleaner. (2) const c = new Client(); module.exports = c, module.exports = { shared: new Client() } and exports.shared = new Client() stay unresolved/no_lexical_candidate at the consumer (fail-closed). (3) self.s = ext.Session() assigned outside __init__ leaves self.s.on() as unresolved/no_verified_method; same on the pre-task binary. (4) lint --changed --categories all was interrupted by the SQLite budget twice; the six categories run separately all completed.'
    - 'Non-blocking notes from impl_review r1 (value namespaces; owner: coordinator). All fail closed unless stated. (1) Parenthesized TS initializers `(c ? new Foo() : new Foo())` stay unresolved; `(new Foo())` does too and did before this task, so typescript/value_flow/expressions.rs `value` lacks a parenthesized_expression arm (Python handles it). (2) Python optional union aliases (`Opt: TypeAlias = Foo | None`) stay unresolved while the direct annotation and the TS alias `Foo | null` resolve; changing it means changing the existing factories.rs assertion. (3) `export const x = {...} as const`, `Object.freeze({...})` and access through `import * as ns` (`ns.api.load()`) are not namespaces cross-file. (4) Same-file nested `svc.inner.deep()` is unresolved while the cross-file call resolves. (5) TS `value` recurses into ternaries without the depth bound used elsewhere: a synthetic chain of 3000 ternaries with `new Foo()` arms overflowed the stack and aborted the debug indexer (exit 134; baseline exit 0); chains of 400 pass. Cheap to bound when the file is next touched. (6) The task test asserts TS aliases only through resolution, not the persisted union TypeExpr.'
    - |-
      Non-blocking notes from impl_review R2 (value namespaces; owner: coordinator).
      (1) Less direct member replacements still link from an importer, unresolved in the baseline: `(api as any).load = other`, `delete (api as any).load`, `Object.assign(api, other)`, `[api.load] = [other]`, and `api.load = mock` written in the importing file. Same-file calls after the cast write or Object.assign also link, and did before this task.
      (2) Fail-closed gaps: instance-method passthrough (`K().ident(Foo())`), a staticmethod whose first parameter is named `cls`, bounded PEP 695 parameters (`def f[U: Foo](x: U) -> U`), keyword arguments, omitted optional T parameters, nested generic calls (`ident(create(Foo))`).
      (3) StaticArgument::Value names are not visited by semantic/types/reference_keys.rs. Delta matched cold builds in the probes (imports supply the keys), so no defect was shown.
    - 'Non-blocking notes from impl_review R1 (web linking). (1) PEP 562 getters that map names through a dict (`import_module(_LAZY[name])`) or return `import_module(".impl", __name__).Gamma` stay unresolved, and one unrecognised branch such as `from . import impl; return impl.helper` drops the other branches of the same getter; unchanged from the pre-task binary. (2) `if TYPE_CHECKING: from m import T / else: T = None`, and locals or parameters named like a type-only import, still report type_only_import; only imports shadow. (3) Stylesheets joined only by HTML <link> tags do not share :root tokens. (4) share_imported_custom_properties walks a bundle per root: a debug build took 0.7 s for a 100-sheet @import chain and 17 s for 300; a flat 300-sheet aggregator took 0.6 s. (5) Nested `#/$defs/A/$defs/B`, `#/properties/x` and percent-encoded pointers stay unresolved. (6) hx-get URLs with `${}` or `<%= %>` remain analysis_gap. (7) A module script calling a classic global stays unresolved.'
    - 'Non-blocking notes from impl_review R2 (web linking). (1) Object literals declared with `var` or `let` get no this.<member> and no page-global members, because object ownership is const-only in typescript/value_flow/namespaces.rs (outside this task scope). `var app = { init: function () { this.bind(); } }` is the most common classic-script shape, so this deserves its own task, together with window.X = function. (2) Script order: an inline script before a <script src> cannot see its globals even from a function body that runs later; external scripts ignore order. Fails closed. (3) An x-data member with the same name as a page global gives `ambiguous` instead of the x-data member; no edge is created. (4) Members of an outer x-data are not visible in a nested x-data. (5) Loader roots with `import os.path` stay unresolved although static_path.rs lists that form; `import os` works. (6) this.<member> stays unresolved in function-local literals and literals nested in another literal, and for data members and getters. (7) `this.stop = other` inside a method does not invalidate this.stop.'
  metrics_summary:
    decisions_count: 5
    deferred_findings_count: 6
    failed_traces: 1
    passed_traces: 23
    task_receipts_count: 5
    tasks_cancelled: 0
    tasks_completed: 5
    tasks_total: 5
    total_claims: 46
    total_review_cycles: 3
    total_traces: 24
---

# LS-015: Polyglot value-flow, coverage span seam, and web declarative linking

Extracted from former `LS-013` (`AC-4..AC-8`) during the 3-auditor synthesis (`neon-high-master-architecture-plan.md`), adding the required `resolution_coverage.span` storage prerequisite (`F13`) before same-span deduplication (`AC-4`).

## Tasks in this milestone

### task: occurrence-identity-and-coverage-span-seam

```yaml
task_ref: occurrence-identity-and-coverage-span-seam
target: Persist an occurrence `span` column in `resolution_coverage` (schema, writer, reader) so downstream same-span deduplication never hides distinct unresolved expressions on the same line
scope:
- crates/acdd-core/src/config/constants.rs
- crates/acdd-index/src/db/schema.rs
- crates/acdd-index/src/db/writer/
- crates/acdd-index/src/db/reader/
- crates/acdd-index/src/db/commitments/
- crates/acdd-index/src/db/facade/overlay.rs
- crates/acdd-index/src/db/lint/eval.rs
- crates/acdd-index/src/db/lint/edit_pulse/rules.rs
- crates/acdd-index/src/models/
- crates/acdd-index/src/linker/model/compact.rs
- crates/acdd-index/src/linker/resolution/
- crates/acdd-index/src/linker/framework/framework_relations.rs
- crates/acdd-index/src/linker/facts/projections.rs
- crates/acdd-index/src/linker/facts/semantic.rs
- crates/acdd-index/src/linker/html/relations.rs
- crates/acdd-index/src/linker/rust/resolution.rs
- crates/acdd-index/src/linker/rust/trait_object_calls.rs
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/semantic/
- crates/acdd-index/src/typed_facts/
- tests/commitment_integrity/disk_index.rs
- tests/core/
- tests/incremental/resolution_identity.rs
- tests/languages/python/frameworks/import_provenance.rs
- tests/mcp/tool_evolution/mcp_boundaries/sql_and_analyze/surface_and_state.rs
extended_scope:
- path: docs/architecture/performance.md
  reason: graph_persistence.rs became a directory module (LOC split, writer dir at 15/15); repair doc links
- path: crates/acdd-index/src/db/facade/overlay/graph_copy.rs
  reason: auto:lazy_scope
tags:
- default
invariants:
- 'INV-TYPE-SLOT-CONFINED: Deduplication keys strictly on `(path_id, line, span, expression_id)` backed by persisted occurrence identity.'
acceptance_criteria:
- 'AC-1: `resolution_coverage` stores `span` across cold and delta builds, with schema bump and tests verifying two distinct expressions on the same line keep separate rows.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: persist-resolution-coverage-span
  title: Add span column to resolution_coverage schema, writer, and reader with schema version bump
  status: completed
  evidence: 'Verified by Opus R1 impl_review and Neon R1 arch_review: ENGINE_SCHEMA_VERSION=20, span PK column in resolution_coverage & coverage_owner_language, propagated across models/linker/cold/delta/overlay/eval/commitments/readers, 3 splits clean, 108/420 LOC'
- subtask_ref: same-line-occurrence-identity-tests
  title: Add contract tests proving distinct same-line expressions remain distinguishable across cold and delta builds
  status: completed
  evidence: 'Verified by Opus R1 impl_review and Neon R1 arch_review: same_line_occurrences_keep_separate_coverage_rows_across_cold_and_delta_builds + all 8 test suites green, lint --changed 0/0, duplicates/dead_tails 0/0'
receipt:
  run_id: LS-015-polyglot-valu-20261222220513-1388983-1
  node_cursor: root:occurrence-identity-and-coverage-span-seam.deliver
  gate_id: deliver
  worker_id: deliver-ls015-span-r1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: dafe96ebddba0528c426d8854f21a0c0dcd843f6
  committed_oid: 3a0a238eae8a02c1ee62889c23d0b87db1381bda
  accepted_at: 2026-12-22T22:43:05.510Z
  need_proofs:
    occurrence-identity-and-coverage-span-seam.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/facade/overlay/graph_copy.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/graph_persistence/coverage.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/graph_persistence/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/models/types/graph.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/models/types/reference.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' relates to ''crates/acdd-index/src/db/lint/eval.rs'' (17 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/writer/delta.rs'' relates to ''crates/acdd-index/src/db/facade/overlay.rs'' (15 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/rust/semantic_context.rs'' relates to ''crates/acdd-index/src/linker/rust/resolution.rs'' (13 shared commits/callees)'
        execution_digest_salt: index_generation=7c87f6a6082d8725208998f10b0cdfc712859f619b38616ef6a84736cfdae349;live_files_digest=bec4c0eb4bf53ddf5ba0f7228a0943aea91be9df458357434bb7f6b8c4a8c803
  rollup:
    verified_invariants:
      applicable:
      - 'INV-TYPE-SLOT-CONFINED: Deduplication keys strictly on `(path_id, line, span, expression_id)` backed by persisted occurrence identity.'
      verified: []
```

### task: external-provenance-qualifiers-and-open-mro

```yaml
task_ref: external-provenance-qualifiers-and-open-mro
target: 'Propagate `TypeOrigin::External` across CommonJS `require(...)`/constructors/`await`/method chains/callbacks, unwrap `LanguageProfile` generic field qualifiers (`ClassVar[T]`/`Final[T]`/`Readonly<T>`, including `objects: ClassVar` under `TYPE_CHECKING`), and apply open-MRO external base classification'
scope:
- crates/acdd-index/src/languages/profile/
- crates/acdd-index/src/languages/types/type_syntax.rs
- crates/acdd-index/src/languages/programming/python/mod.rs
- crates/acdd-index/src/languages/programming/python/value_flow/
- crates/acdd-index/src/languages/programming/typescript/commonjs.rs
- crates/acdd-index/src/languages/programming/typescript/mod.rs
- crates/acdd-index/src/linker/value_flow/
- crates/acdd-index/src/linker/resolution/context.rs
- crates/acdd-index/src/linker/resolution/value_flow_phase/
- crates/acdd-index/src/linker/rust/cli_dispatch.rs
- crates/acdd-index/src/linker/semantic_context/
- crates/acdd-index/src/linker/python/
- crates/acdd-index/src/linker/typescript/members.rs
- crates/acdd-index/src/linker/typescript/profile_linker.rs
- tests/linker/receivers/inherited.rs
- tests/receivers/
depends_on:
- occurrence-identity-and-coverage-span-seam
tags:
- default
invariants:
- 'INV-EXTERNAL-PROVENANCE-FAIL-CLOSED: External provenance propagation, qualifier unwrapping, and open-MRO fallback reserve `no_verified_method` strictly for closed workspace hierarchies.'
acceptance_criteria:
- 'AC-2: External bindings, CommonJS `require`/`module.exports`, constructors, `await`/method chains, and external-receiver callbacks classify as `external_unindexed`; `ClassVar`/`Final`/`Readonly` unwrap preserving provenance (including `TYPE_CHECKING` class body `objects: ClassVar`); and open-MRO external-base members classify as `external`.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: external-provenance-and-commonjs-flow
  title: Propagate TypeOrigin::External through constructors, await/method chains, callbacks, and CommonJS require/module.exports
  status: completed
  evidence: 'Verified by Neon R3 arch_review and Grok 4.7 high R3 impl_review: CommonJS module.exports = new Client(), lib.create().use(), Python lambda/multi-arg/enclosing-scope callback_call_scope, 362/450 LOC'
- subtask_ref: qualifier-unwrapping-and-open-mro
  title: Unwrap ClassVar/Final/Readonly qualifiers (including TYPE_CHECKING class bodies) and classify open-MRO external-base members as external
  status: completed
  evidence: 'Verified by Neon R3 arch_review and Grok 4.7 high R3 impl_review: ClassVar/Final/Readonly unwrapping (incl TYPE_CHECKING objects: ClassVar), has_python_members per-class open-MRO, ShadowOpen & ShadowStdlib external/no_workspace_method, LoggerAdapter no_verified_method, 0 errors/dups/dead_tails'
receipt:
  run_id: LS-015-polyglot-valu-20261222220513-1388983-1
  node_cursor: root:external-provenance-qualifiers-and-open-mro.deliver
  gate_id: deliver
  worker_id: deliver-ls015-extprov-r3
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 9963785ae0996f72ab1177b674ad314a9b539904
  committed_oid: a8f98518b8ee90c29f9dc87261815230ee0fbc70
  accepted_at: 2026-12-23T00:47:35.768Z
  need_proofs:
    external-provenance-qualifiers-and-open-mro.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (7 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.file_growth] crates/acdd-index/src/linker/semantic_context/context.rs:972 — production lines 970 -> 972 (limit 800)'
        - '[edit_pulse.file_growth] crates/acdd-index/src/linker/semantic_context/preparation.rs:889 — production lines 855 -> 889 (limit 800)'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/python/value_flow/assignments.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/linker/value_flow/callback_params.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/support/value_flow_core.rs'' relates to ''crates/acdd-index/src/languages/programming/python/value_flow/mod.rs'' (24 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/value_flow/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/value_flow/mod.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/value_flow/collector.rs'' relates to ''crates/acdd-index/src/languages/programming/python/value_flow/mod.rs'' (19 shared commits/callees)'
        execution_digest_salt: index_generation=6555b302db0b2d4e1b3143c1aeadb6abf6cf2c15df5f8ac4fd827223af575ddd;live_files_digest=09c878da56936c092ee0305fa256c0930e5d14b28bfc51fbe5b53b9269a4b1a6
  rollup:
    verified_invariants:
      applicable:
      - 'INV-EXTERNAL-PROVENANCE-FAIL-CLOSED: External provenance propagation, qualifier unwrapping, and open-MRO fallback reserve `no_verified_method` strictly for closed workspace hierarchies.'
      verified: []
```

### task: value-namespaces-type-aliases-and-narrowing

```yaml
task_ref: value-namespaces-type-aliases-and-narrowing
target: Extract module-level `const`/object-literal value-namespace nodes owning member callables, persist structured `aliased_type` `TypeExpr` (including PEP 604 unions), propagate `TypeGuard`/`x is T` narrowing, resolve generic `Type[T](...)` constructors, wrapper passthrough, callable aliases/re-exports, and convergent ternary initializers
scope:
- crates/acdd-index/src/ast/
- crates/acdd-index/src/semantic/
- crates/acdd-index/src/typed_facts/
- crates/acdd-index/src/languages/types/type_syntax.rs
- crates/acdd-index/src/languages/programming/python/value_flow/mod.rs
- crates/acdd-index/src/languages/programming/python/value_flow/branches.rs
- crates/acdd-index/src/languages/programming/python/value_flow/expr.rs
- crates/acdd-index/src/languages/programming/typescript/dom/
- crates/acdd-index/src/languages/programming/typescript/grammar.rs
- crates/acdd-index/src/languages/programming/typescript/metadata.rs
- crates/acdd-index/src/languages/programming/typescript/mod.rs
- crates/acdd-index/src/languages/programming/typescript/projections/
- crates/acdd-index/src/languages/programming/typescript/value_flow/
- crates/acdd-index/src/languages/programming/typescript/visibility.rs
- crates/acdd-index/src/linker/typescript/imports.rs
- crates/acdd-index/src/linker/typescript/package_exports.rs
- crates/acdd-index/src/linker/typescript/required_facts.rs
- crates/acdd-index/src/linker/typescript/resolution.rs
- crates/acdd-index/src/linker/typescript/semantic_context.rs
- crates/acdd-index/src/linker/value_flow/
- crates/acdd-index/src/linker/resolution/value_flow_phase/
- crates/acdd-index/src/linker/python/
- tests/receivers/
- tests/linker/callback_contracts.rs
- tests/linker/early_interning_and_compact_facts.rs
- tests/linker/method_semantics/
- tests/linker/method_semantics.rs
- tests/linker/optimizations.rs
- tests/linker/overload_disambiguation.rs
- tests/linker/public_output.rs
- tests/linker/receivers/persistence.rs
- tests/linker/receivers/typed.rs
- tests/linker/value_flow.rs
extended_scope:
- path: crates/acdd-index/src/languages/programming/python/value_flow/signature.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/languages/types/mod.rs
  reason: TypeScriptFileState holds the per-file value-namespace set so ownership is computed once, top-down (G1 linear indexing)
depends_on:
- external-provenance-qualifiers-and-open-mro
tags:
- default
invariants:
- 'INV-NO-HEURISTIC-FALSE-LINKS: Namespace bindings, alias unwrapping, narrowing, generic constructors, and ternaries resolve only when statically proven.'
acceptance_criteria:
- 'AC-3: Exported `const`/object-literal value namespaces own member callables; `kind="type"` aliases persist `aliased_type` `TypeExpr` (including PEP 604 unions); `TypeGuard`/`TypeIs`/`x is T` narrow receivers; generic `Type[T](...)` constructors, wrapper passthrough, callable aliases/re-exports, and convergent ternaries resolve.'
contract_revision: 4
status: completed
subtasks:
- subtask_ref: value-namespace-nodes-and-aliased-types
  title: Extract module-level const/object-literal value-namespace nodes and persist structured aliased_type TypeExpr
  status: completed
  evidence: 'Verified by Neon R3 arch_review and Grok 4.7 high R3 impl_review: linear top-down value namespaces (namespaces.rs, 4k keys 288ms / 16k 0.78s), multi-declarator write invalidation, structured aliased_type TypeExpr, 983/990 LOC'
- subtask_ref: type-guard-narrowing-generics-and-ternaries
  title: Propagate TypeGuard/x-is-T narrowing, generic constructors, wrapper passthrough, callable aliases/re-exports, and convergent ternaries
  status: completed
  evidence: 'Verified by Neon R3 arch_review and Grok 4.7 high R3 impl_review: GuardProof narrowing (F1/F2), neutral TypeMarker, fail-closed generic T binding (G2), parenthesized TS ternaries, callable aliases & JS index.js re-export, rustfmt/lint/dup/dead_tails 0'
receipt:
  run_id: LS-015-polyglot-valu-20261222220513-1388983-1
  node_cursor: root:value-namespaces-type-aliases-and-narrowing.deliver
  gate_id: deliver
  worker_id: deliver-ls015-namespaces-r3
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 980eaf2497d1bf3abfed7c6875675db172df038c
  committed_oid: 437f0e6092f3e3397432652ff032c065fabc39db
  accepted_at: 2026-12-23T02:58:19.367Z
  need_proofs:
    value-namespaces-type-aliases-and-narrowing.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (5 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.file_growth] crates/acdd-index/src/languages/types/mod.rs:1000 — production lines 998 -> 1000 (limit 800)'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/typescript/value_flow/namespaces.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/typescript/value_flow/returns.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/linker/value_flow/evaluate/generics.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/linker/value_flow/evaluate/joins.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/linker/value_flow/evaluate/objects.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/support/value_flow_core.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/value_flow/mod.rs'' (23 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/typed_facts/string_table.rs'' relates to ''crates/acdd-index/src/typed_facts/binary.rs'' (21 shared commits/callees)'
        execution_digest_salt: index_generation=f1e3b8e1eede949bcc850313980001eeef99aaee4eba1dd4a5c69bb9bb0f3521;live_files_digest=37f15bbb2ce70a945ccdceadcea8ab595dca099dfc9ee0d6f7d3d6d7e41f933b
  rollup:
    verified_invariants:
      applicable:
      - 'INV-NO-HEURISTIC-FALSE-LINKS: Namespace bindings, alias unwrapping, narrowing, generic constructors, and ternaries resolve only when statically proven.'
      verified: []
```

### task: higher-order-callable-args-and-type-slot-confinement

```yaml
task_ref: higher-order-callable-args-and-type-slot-confinement
target: Emit `possible_calls` for non-invoked callable value arguments (including `ParamSpec`/fn-type params and `super().__init__`), confine type walkers to type slots while keeping value walks for callables inside `Annotated[...]` (`Depends(fn)`, `typer.Option(callback=...)`), block rule prose from `coverage_expressions`, and deduplicate resolved `(path_id, line, span, expression_id)` rows
scope:
- crates/acdd-index/src/ast/
- crates/acdd-index/src/languages/programming/python/syntax_operations/
- crates/acdd-index/src/languages/support/
- crates/acdd-index/src/linker/framework/
- crates/acdd-index/src/linker/resolution/value_flow_phase/
- tests/receivers/
- tests/linker/callback_contracts.rs
- tests/linker/early_interning_and_compact_facts.rs
- tests/linker/method_semantics/
- tests/linker/method_semantics.rs
- tests/linker/optimizations.rs
- tests/linker/overload_disambiguation.rs
- tests/linker/public_output.rs
- tests/linker/receivers/persistence.rs
- tests/linker/receivers/typed.rs
- tests/linker/value_flow.rs
- tests/languages/profiles/baseline.rs
extended_scope:
- path: crates/acdd-index/src/languages/programming/python/value_references.rs
  reason: 'Canonical owner: callable value-argument extraction / persisted-span dedup (AC-4)'
- path: crates/acdd-index/src/languages/programming/typescript/mod.rs
  reason: 'Canonical owner: callable value-argument extraction / persisted-span dedup (AC-4)'
- path: crates/acdd-index/src/db/writer/graph_persistence/coverage.rs
  reason: 'Canonical owner: callable value-argument extraction / persisted-span dedup (AC-4)'
- path: crates/acdd-index/src/languages/routes/registration.rs
  reason: Route handler references must carry the handler's occurrence column so same-span coverage dedup matches
depends_on:
- value-namespaces-type-aliases-and-narrowing
tags:
- default
invariants:
- 'INV-TYPE-SLOT-CONFINED: Value-expression metadata arguments never emit phantom type-reference diagnostics while preserving callable value edges, rule prose never enters `coverage_expressions`, and resolved spans suppress duplicate phantom `unresolved` rows.'
acceptance_criteria:
- 'AC-4: Non-invoked `fn`/`mod.fn` value args (`asyncio.to_thread`, `CommandHandler`, `lifespan=fn`, `arr.map`, `spawn_blocking`, `ParamSpec`, `super().__init__`) emit `possible_calls`; type walkers skip metadata type-slot noise while preserving `Depends(fn)`/`typer.Option(callback=...)` value edges; rule prose never leaks into `coverage_expressions`; and same-span `(path_id, line, span, expression_id)` dedup works cleanly.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: higher-order-callable-value-args
  title: Extract bare/qualified callable value args (including ParamSpec and super().__init__) as possible_calls edges
  status: completed
  evidence: callback_contracts::callable_value_arguments_are_possible_calls_and_type_slots_skip_metadata passes; acdd verify build passed
- subtask_ref: type-slot-confinement-and-span-dedup
  title: Confine type walkers while keeping Annotated callable value edges, block rule prose, and deduplicate by persisted span
  status: completed
  evidence: coverage.rs only_bare_rows_of_the_same_occurrence_are_phantom, fastapi rebound and cross_pack tests pass; metadata names leave no coverage
receipt:
  run_id: LS-015-polyglot-valu-20261222220513-1388983-1
  node_cursor: root:higher-order-callable-args-and-type-slot-confinement.deliver
  gate_id: deliver
  worker_id: deliver-ls015-higherorder-r2
  claim_revision: 1
  contract_revision: 5
  candidate_tree: 968865f890a836986c9516160791cc9aa9881860
  committed_oid: 9130f2385e81ac37c0eaa90c25e39adbf5df1c51
  accepted_at: 2026-12-23T03:55:43.325Z
  need_proofs:
    higher-order-callable-args-and-type-slot-confinement.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/decorated_registration.rs'' relates to ''crates/acdd-index/src/languages/routes/registration.rs'' (9 shared commits/callees)'
        execution_digest_salt: index_generation=f50c0547590328dc9f086f234fe78a07a327994249674a50fe475a62f86239a1;live_files_digest=4bfc51ad6f6193c0a96e18ab240592e86a7d12a8373c01f9979bc6c3179a9d06
  rollup:
    verified_invariants:
      applicable:
      - 'INV-TYPE-SLOT-CONFINED: Value-expression metadata arguments never emit phantom type-reference diagnostics while preserving callable value edges, rule prose never enters `coverage_expressions`, and resolved spans suppress duplicate phantom `unresolved` rows.'
      verified: []
```

### task: type-only-scoping-css-templates-and-js-scripts

```yaml
task_ref: type-only-scoping-css-templates-and-js-scripts
target: Shadow `type_only_import` in runtime `else:`/inner scopes, exclude `TYPE_CHECKING`/local imports from `cycles.scc`, validate PEP 563/TS `import type` positions, wire PEP 562 `lazy_exports`, resolve rooted document pointers (`#/$defs/*`, `#/components/*`), cross-stylesheet CSS `:root`/`@import` `var(--*)`, relative template loaders, dynamic HTMX URLs, JS object-literal `this.<prop>`, IIFEs, and non-module JS globals/inline event handlers
scope:
- crates/acdd-index/src/languages/markup/
- crates/acdd-index/src/languages/programming/python/lazy_exports.rs
- crates/acdd-index/src/languages/programming/python/template_loaders.rs
- crates/acdd-index/src/languages/programming/python/value_flow/type_imports.rs
- crates/acdd-index/src/languages/programming/typescript/commonjs.rs
- crates/acdd-index/src/languages/programming/typescript/deferred.rs
- crates/acdd-index/src/languages/programming/typescript/imports.rs
- crates/acdd-index/src/languages/programming/typescript/mutations.rs
- crates/acdd-index/src/languages/programming/typescript/prototypes.rs
- crates/acdd-index/src/languages/programming/typescript/runner_detection.rs
- crates/acdd-index/src/languages/programming/typescript/scope_facts.rs
- crates/acdd-index/src/languages/programming/typescript/types.rs
- crates/acdd-index/src/linker/html/expression_registry.rs
- crates/acdd-index/src/linker/html/mod.rs
- crates/acdd-index/src/linker/html/reference_phase.rs
- crates/acdd-index/src/linker/html/reference_state.rs
- crates/acdd-index/src/linker/html/render_context.rs
- crates/acdd-index/src/linker/html/scripts.rs
- crates/acdd-index/src/linker/html/template_roots.rs
- crates/acdd-index/src/linker/html/templates.rs
- crates/acdd-index/src/linker/javascript/
- crates/acdd-index/src/linker/python/
- crates/acdd-index/src/linker/typescript/
- crates/acdd-index/src/linker/resolution/context.rs
- crates/acdd-index/src/linker/resolution/imports.rs
- crates/acdd-index/src/db/traversal/cycles.rs
- crates/acdd-index/src/pipeline/delta_frontiers/
- crates/acdd-index/src/languages/programming/typescript/grammar.rs
- tests/linker/
- tests/receivers/
extended_scope:
- path: crates/acdd-index/src/linker/resolution/value_flow_phase/context.rs
  reason: AC-5 inner runtime import must stop the type_only alias scope walk
- path: crates/acdd-index/src/linker/html/relations.rs
  reason: AC-5 dynamic HTMX URLs classify as dynamic_callee at the request-route emitter
- path: crates/acdd-index/src/linker/resolution/value_flow_phase/candidates.rs
  reason: AC-5 page and stylesheet-bundle globals also answer value references
- path: crates/acdd-index/src/languages/programming/python/template_loaders
  reason: 'impl_review F5: os.path static loader roots; template_loaders.rs is at 800 LOC and python/ at 15 entries, so split the static path evaluator into a directory module'
depends_on:
- higher-order-callable-args-and-type-slot-confinement
tags:
- default
invariants:
- 'INV-LEXICAL-TYPE-ONLY-SCOPED: Inner runtime imports and `else:` branches clear outer `type_only` status, `TYPE_CHECKING`/local imports never create false `cycles.scc`, and declarative web linking uses shared linker capabilities.'
acceptance_criteria:
- 'AC-5: Runtime `else:`/inner imports shadow `type_only_import`; `TYPE_CHECKING`/local imports stay out of `cycles.scc`; PEP 563 and TypeScript `import type` validate cleanly; PEP 562 `lazy_exports` wire into package exports; rooted document pointers, cross-stylesheet CSS `:root`/`@import` `var(--*)`, relative template loaders, dynamic HTMX URLs (`dynamic_callee`), JS object-literal `this.<prop>`, IIFEs, and non-module JS globals/inline `onclick`/`@click` all resolve.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: lexical-type-only-cycles-and-lazy-exports
  title: Support lexical type_only_import shadowing, exclude TYPE_CHECKING/local imports from cycles.scc, validate deferred annotations, and wire lazy_exports
  status: completed
  evidence: Type-only alias shadowing, inferred type-only import edges excluded from cycles.scc, inline-set/msg/submodule lazy getters; matrix tests/linker/lexical_and_web_links.rs green; PEP 563 and TS import type already validated in probes
- subtask_ref: web-pointers-css-templates-and-js-scripts
  title: Resolve rooted pointers, CSS :root/@import vars, relative template loaders, dynamic HTMX URLs, JS object-literal this.<prop>, IIFEs, and inline script handlers
  status: completed
  evidence: JSON/YAML rooted pointers, CSS bundle :root tokens, ./ ../ template includes, dynamic_callee URLs, object-literal this.<method>, classic-script page globals; matrix tests/linker/lexical_and_web_links.rs green
receipt:
  run_id: LS-015-polyglot-valu-20261222220513-1388983-1
  node_cursor: root:type-only-scoping-css-templates-and-js-scripts.deliver
  gate_id: deliver
  worker_id: deliver-ls015-web-r3
  claim_revision: 1
  contract_revision: 5
  candidate_tree: b5c0e767553a7fadc4e61f9eedbd93b8b2474060
  committed_oid: bf647086f73da098e1094db4e2bd84402d65dcf0
  accepted_at: 2026-12-23T05:56:08.524Z
  need_proofs:
    type-only-scoping-css-templates-and-js-scripts.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (2 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/markup/html/handlers.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/markup/html/linker.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/python/template_loaders/bindings.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/python/template_loaders/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/programming/python/template_loaders/static_path.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/pipeline/delta_frontiers/page_globals.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta_frontiers/template.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers/mod.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/resolution/value_flow_phase/inferred.rs'' relates to ''crates/acdd-index/src/linker/typescript/resolution.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/linker/lexical_and_web_links.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=d6d61c1033ef979c0b4e03ebcab7af99b1f50dfb1ecde81c4edd4b3455debc33;live_files_digest=47dea52baa685ec14a61a9c36144fd2cacf42616cff811e09a3007ee7213952b
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LEXICAL-TYPE-ONLY-SCOPED: Inner runtime imports and `else:` branches clear outer `type_only` status, `TYPE_CHECKING`/local imports never create false `cycles.scc`, and declarative web linking uses shared linker capabilities.'
      verified: []
```
