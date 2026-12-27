---
id: LS-018-structural-interface-and-protocol-satisfaction
title: Structural interface and Protocol satisfaction with bounded polymorphic dispatch
spec: contract
status: completed
depends_on:
- LS-016-value-position-references-and-unified-liveness
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/contracts/facts.rs
- crates/acdd-index/src/ast/mod.rs
- crates/acdd-index/src/ast/declarations.rs
- crates/acdd-index/src/ast/mutation.rs
- crates/acdd-index/src/models/tags.rs
- crates/acdd-index/src/languages/types/mod.rs
- crates/acdd-index/src/languages/profile/member_index.rs
- crates/acdd-index/src/languages/profile/references.rs
- crates/acdd-index/src/languages/programming/python/mod.rs
- crates/acdd-index/src/languages/programming/python/mutations.rs
- crates/acdd-index/src/languages/programming/rust/mutations.rs
- crates/acdd-index/src/languages/programming/typescript/grammar.rs
- crates/acdd-index/src/languages/programming/typescript/metadata.rs
- crates/acdd-index/src/languages/programming/typescript/mutations.rs
- crates/acdd-index/src/linker/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/db/writer/pipeline_session.rs
- tests/languages/
- tests/query_context/
- tests/incremental/
- docs/reference/languages.md
- ROADMAP.md
- docs/milestones/LS-018-structural-interface-and-protocol-satisfaction.md
invariants:
- 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: One language-agnostic inverted-index structural matcher in `crates/acdd-index/src/linker/` computes concrete structural implementors for structural contracts (Python `typing.Protocol`, TypeScript `interface`); no language duplicates set-intersection matching, and non-structural abstract bases (`abc.ABC`, `metaclass=abc.ABCMeta`) never participate in structural matching.'
- 'INV-PROTOCOL-BASE-RESOLVED: Python `Protocol` and `ABC` classification resolves imported base targets (`Base::External("typing.Protocol" | "typing_extensions.Protocol" | "abc.ABC")` plus `metaclass=abc.ABCMeta` handled separately) and shares that single classifier across `PythonMembers`, `value_flow_phase/candidates.rs`, `relation_edges.rs`, and `linker/python/typing_applied.rs` — zero `bases.contains("Protocol")` / `contains("ABC")` substring checks remain.'
- 'INV-STRUCTURAL-OVERFLOW-NON-REGRESSIVE: `LanguageMemberIndex::implementors` returns separate `nominal` and `structural` slices (`ImplementorSet`) after transitive nominal closure (TS + Python), production-vs-test filtering (`!caller.is_test` excludes `is_test` candidates), and `method.id` deduplication before counting against `MAX_CANDIDATE_BRANCH_JOINS` (`8`). Nominal overflow keeps `unresolved (AnalysisGap)`; structural overflow emits valid nominal `PossibleCalls` and skips structural fan-out without downgrading coverage to `unresolved`.'
- 'INV-STRUCTURAL-CALLSITE-GATED: Structural satisfaction emits `EdgeKind::PossibleCalls` (`EdgeConfidence::Possible`) only at actual contract call sites (never blanket `Implements` roots), so methods of a structurally satisfied protocol/interface stay dead when the contract method is never called.'
- 'INV-POLYMORPHIC-DELTA-PARITY: Adding, modifying, or removing a nominal or structural implementor (or a contract method) produces identical `PossibleCalls` edges under `acdd delta` and cold `acdd build`.'
acceptance_criteria:
- 'AC-1: GIVEN a Python `Protocol` (`class ChannelProtocol(Protocol): def open_snapshot(self): ...`, including `import typing as t; class P(t.Protocol):`, `typing_extensions.Protocol`, `Protocol[T]`, `class SubProto(ChannelProtocol, Protocol):`, and Protocols declaring `@property` / annotated attributes) AND a concrete class `HoroshopChannel` implementing all required members WITHOUT inheriting from `ChannelProtocol` AND a caller `Commerce` invoking `channel.open_snapshot()` on `channel: ChannelProtocol`, WHEN indexed, THEN `Commerce` emits `Inferred` `calls` to `ChannelProtocol.open_snapshot` AND `Possible` `possible_calls` to `HoroshopChannel.open_snapshot`, making `HoroshopChannel.open_snapshot` live in `dead_tails` and visible to `code_map_impact` / `code_map_explain` / `prove_removal`; GIVEN `from asyncio import Protocol`, THEN it is NOT classified as a typing Protocol; GIVEN an explicit concrete subclass `class SubChannel(ChannelProtocol):` (and `class Leaf(SubChannel):`), THEN `SubChannel` is a nominal implementor of `ChannelProtocol` and `Leaf -> SubChannel` emits `Overrides` (not `Implements`); GIVEN an uncalled protocol method or a partial implementor missing a required member, THEN 0 `possible_calls` edges are emitted. Proof: Python linker and `dead_tails` seam tests.'
- 'AC-2: GIVEN an empty marker `Protocol`, a non-structural `class Base(ABC):` / `metaclass=ABCMeta`, 9 subclasses inheriting one shared `Shared.close` method (dedupes to 1 target `method.id`), 1 production `RealChannel` + 8 test `FakeChannel` classes (production caller ignores `is_test` fakes), and a 1-method `Protocol` with >`MAX_CANDIDATE_BRANCH_JOINS` structural matches (including existing `overflow.py` + `app.py` `Handler`/`ManyHandler` parity), WHEN indexed, THEN marker Protocols and `ABC` produce 0 structural matches, inherited-method dedupe and prod-vs-test filtering prevent spurious overflow, genuine nominal overflow stays `unresolved (AnalysisGap)`, and structural overflow never degrades coverage to `unresolved` or drops nominal `PossibleCalls`. Proof: `tests/languages/python/semantics.rs` parity and new matrix.'
- 'AC-3: GIVEN a Python union-typed receiver (`HoroshopChannel | ChannelProtocol`) calling a contract method in `resolve_candidate_join`, WHEN indexed, THEN coverage status stays determined by declared union members, expanded unique targets obey `MAX_CANDIDATE_BRANCH_JOINS` + `member_visible_at`, and concrete implementors receive bounded `PossibleCalls` edges (with nominal overflow inside a union documented and tested). Proof: Python union dispatch seam tests.'
- 'AC-4: GIVEN a TypeScript `interface Channel { openSnapshot(): Snapshot; label?: string; opts: { nested: string; deep(): void }; }` (including transitive nominal `X implements Sub`, `Sub extends Base`, `Y extends X`) AND a concrete class `class HoroshopChannel { openSnapshot() {} opts = ... }` WITHOUT `implements Channel`, WHEN a caller invokes `channel.openSnapshot()` on `channel: Channel`, THEN `PossibleCalls` links to `HoroshopChannel.openSnapshot` (ignoring optional `?` members, nested object-type fields inside `opts`, empty/all-optional marker interfaces, contracts with unmodeled call/construct/index signatures, and `private` class methods) and `dead_tails` reports 0 false `unreachable`; GIVEN a class missing a required member or an uncalled interface method, THEN 0 `possible_calls` edges are emitted. Proof: TypeScript linker and `dead_tails` seam tests.'
- 'AC-5: GIVEN cold `acdd build` and incremental `acdd delta` when adding a file with a new nominal or structural implementor, removing a required method from an implementor, or editing only the caller (Python and TypeScript), WHEN both run, THEN they produce identical `PossibleCalls` edges (`INV-POLYMORPHIC-DELTA-PARITY`); GIVEN updated `docs/reference/languages.md`, WHEN `acdd docs check`, `acdd validate`, and `acdd lint --categories all` run, THEN all pass. Proof: `tests/incremental/` cold/delta parity tests and documentation gates.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-26T07:49:18.385Z
  target_base: dev
  target_base_commit: 640d131791176a939b38753da6cf8b7055719645
  task_receipts:
    polymorphic-delta-frontier:
      run_id: LS-018-structural-in-20261225214340-900332-1
      node_cursor: root:polymorphic-delta-frontier.deliver
      gate_id: deliver
      worker_id: ls018-t2-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 3f3dc32b843b62d36dd24abe526d9e9bbb5482d5
      committed_oid: d385373a83abd5c2282a987253fa982415371b82
      accepted_at: 2026-12-26T02:44:14.264Z
      need_proofs:
        polymorphic-delta-frontier.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/pipeline/delta_frontiers/polymorphic.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta_frontiers/template.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers/mod.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/fact_persistence.rs'' relates to ''tests/incremental/scope.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/incremental/scope.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=e96ad923f8a5832572cf2709cc566aa88b65b3638e936048be6fe2362bb06061;live_files_digest=5d5a1683704934deba1db9de65fa71b87974cff013070412ba8269e71d91ae28
      rollup:
        verified_invariants:
          applicable:
          - 'INV-POLYMORPHIC-DELTA-PARITY: For Python and TypeScript contracts, `acdd delta` separates nominal (`inherits`/`implements`) from language-owned structural (`Protocol`/`interface`) delta frontiers so delta edges equal cold build edges while preserving `O(affected)` scaling on non-contract edits.'
          verified: []
        review_summary: 'feat(LS-018): extract nominal polymorphic delta frontier into pipeline/delta_frontiers/polymorphic.rs'
    protocol-classification-and-nominal-hardening:
      run_id: LS-018-structural-in-20261225214340-900332-1
      node_cursor: root:protocol-classification-and-nominal-hardening.deliver
      gate_id: deliver
      worker_id: ls018-t1-deliver-1
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 829941eeb2f9571f2551591aa1e9de6b2a141fd1
      committed_oid: 94a012e3ea890d90d7704e2e6a3cbb7d68dc5b1b
      accepted_at: 2026-12-26T00:57:02.065Z
      need_proofs:
        protocol-classification-and-nominal-hardening.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/linker/python/protocols.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/linker/semantic_context/polymorphism.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/semantic_context/type_resolution.rs'' relates to ''crates/acdd-index/src/linker/semantic_context/context.rs'' (18 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/ast/parse.rs'' relates to ''crates/acdd-index/src/ast/mod.rs'' (16 shared commits/callees)'
            execution_digest_salt: index_generation=5232631f49d496b5dd79c11486292f4a24fa6e2cc699b3627187bc10905a65f9;live_files_digest=4e68611a768f4bca06df7128bd98c89393ac440156b84246bf6f60bbc6eaa2cd
      rollup:
        verified_invariants:
          applicable:
          - 'INV-PROTOCOL-BASE-RESOLVED: Zero `bases.contains("Protocol")` or `contains("ABC")` checks remain; `typing.Protocol`, `typing_extensions.Protocol`, `abc.ABC`, and `metaclass=abc.ABCMeta` classify via resolved base facts across all four consumers.'
          - 'INV-STRUCTURAL-OVERFLOW-NON-REGRESSIVE: `ImplementorSet` separates nominal and structural slices, filters `is_test` candidates for production callers, and dedupes by `method.id` before counting against `MAX_CANDIDATE_BRANCH_JOINS`.'
          verified: []
        review_summary: 'feat(LS-018): resolve Python Protocol/ABC via Base::External and ReferenceKind::Metaclass, harden nominal ImplementorSet and union dispatch'
    structural-matcher-and-python-protocol:
      run_id: LS-018-structural-in-20261225214340-900332-1
      node_cursor: root:structural-matcher-and-python-protocol.deliver
      gate_id: deliver
      worker_id: ls018-t3-deliver-1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: f9d0e9980961573bf8a4facd99c580be87beae90
      committed_oid: 6fcbe01ccaab0dcef2cbab221ce9679a11e120a7
      accepted_at: 2026-12-26T04:55:52.510Z
      need_proofs:
        structural-matcher-and-python-protocol.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/linker/model/structural.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''tests/core/fact_persistence.rs'' relates to ''tests/incremental/scope.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/incremental/scope.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/rust/linker_impl/imports.rs'' relates to ''crates/acdd-index/src/linker/python/profile_linker.rs'' (10 shared commits/callees)'
            execution_digest_salt: index_generation=81db1daf0dffa9c38be7ea0687a50665ced80790eec9e8c604a82272f6526b45;live_files_digest=b094b80ae6c18180f1ef11b17b077b8407a4edc2acdf223909c364b62e13d873
      rollup:
        verified_invariants:
          applicable:
          - 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: Inverted-index structural set intersection and `Callable | Data` compatibility live once in `linker/model/structural.rs`.'
          - 'INV-STRUCTURAL-CALLSITE-GATED: Structural matches emit `PossibleCalls` only at contract call sites, never blanket `Implements` roots.'
          verified: []
    typescript-structural-interfaces-and-docs:
      run_id: LS-018-structural-in-20261225214340-900332-1
      node_cursor: root:typescript-structural-interfaces-and-docs.deliver
      gate_id: deliver
      worker_id: ls018-t4-deliver-1
      claim_revision: 1
      contract_revision: 3
      candidate_tree: b9fca8d9e4ac4326ba54c6dcc3442889519485e0
      committed_oid: f79bbdf2fbf8cd0a648b39e7daae1ea494a0204e
      accepted_at: 2026-12-26T06:56:18.715Z
      need_proofs:
        typescript-structural-interfaces-and-docs.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''tests/core/fact_persistence.rs'' relates to ''tests/incremental/directory_slice.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/doc_parity.rs'' relates to ''tests/incremental/directory_slice.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/scope.rs'' relates to ''tests/incremental/directory_slice.rs'' (12 shared commits/callees)'
            execution_digest_salt: index_generation=a9ac13478b3253a1c2ca11ce275986c3fd108e47da6bc4949fef6cc5f650b9e0;live_files_digest=78cbef8bf49737f623be7fa6c628545c542bd4653c301caa76e7907a8c2a848a
      rollup:
        verified_invariants:
          applicable:
          - 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: `TypeScriptMembers::build` delegates structural matching to `linker/model/structural.rs` with zero duplicated set-intersection logic.'
          - 'INV-STRUCTURAL-CALLSITE-GATED: Uncalled TypeScript interface methods, partial implementors, and private/static concrete methods emit 0 structural `PossibleCalls` edges.'
          verified: []
  rollup:
    verified_invariants:
      applicable:
      - 'INV-PROTOCOL-BASE-RESOLVED: Zero `bases.contains("Protocol")` or `contains("ABC")` checks remain; `typing.Protocol`, `typing_extensions.Protocol`, `abc.ABC`, and `metaclass=abc.ABCMeta` classify via resolved base facts across all four consumers.'
      - 'INV-STRUCTURAL-OVERFLOW-NON-REGRESSIVE: `ImplementorSet` separates nominal and structural slices, filters `is_test` candidates for production callers, and dedupes by `method.id` before counting against `MAX_CANDIDATE_BRANCH_JOINS`.'
      - 'INV-POLYMORPHIC-DELTA-PARITY: For Python and TypeScript contracts, `acdd delta` separates nominal (`inherits`/`implements`) from language-owned structural (`Protocol`/`interface`) delta frontiers so delta edges equal cold build edges while preserving `O(affected)` scaling on non-contract edits.'
      - 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: Inverted-index structural set intersection and `Callable | Data` compatibility live once in `linker/model/structural.rs`.'
      - 'INV-STRUCTURAL-CALLSITE-GATED: Structural matches emit `PossibleCalls` only at contract call sites, never blanket `Implements` roots.'
      - 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: `TypeScriptMembers::build` delegates structural matching to `linker/model/structural.rs` with zero duplicated set-intersection logic.'
      - 'INV-STRUCTURAL-CALLSITE-GATED: Uncalled TypeScript interface methods, partial implementors, and private/static concrete methods emit 0 structural `PossibleCalls` edges.'
      verified: []
    decisions:
    - Amended LS-018 owners and Task 1 / Task 4 scope to add crates/acdd-index/src/languages/profile/references.rs, crates/acdd-index/src/linker/semantic_context/, crates/acdd-index/src/languages/programming/typescript/grammar.rs, crates/acdd-index/src/languages/programming/python/mutations.rs, and crates/acdd-index/src/languages/programming/rust/mutations.rs; ran acdd sync. Ready for blueprint_synthesis.synthesize submission.
    - 'LS-018 Architectural Blueprint Decision: (1) Single resolved Python contract classifier in PythonMembers (linker/python/{protocols,receivers,base_resolution}.rs) resolving typing.Protocol, typing_extensions.Protocol, abc.ABC, typing.Generic, and metaclass=abc.ABCMeta via resolved import/base facts, surfaced on LanguageMemberIndex (is_abstract_contract, is_subscriptable_generic) and removing obsolete ReferenceLinker::has_protocol_or_abc_base across candidates.rs, relation_edges.rs, typing_applied.rs, and profile/references.rs. (2) Upgrade LanguageMemberIndex::implementors to ImplementorSet { nominal, structural }, close TS nominal implementors transitively with cycle guard, extract Context polymorphic resolution into linker/semantic_context/polymorphism.rs (keeping 973-LOC context.rs under 1000 LOC) with prod-vs-test filtering and method.id dedupe before MAX_CANDIDATE_BRANCH_JOINS (8), preserve non-regressive structural overflow in emit_resolved_with_polymorphism, and add bounded polymorphic expansion in resolve_candidate_join. (3) Achieve INV-POLYMORPHIC-DELTA-PARITY without hardcoded language literals (ARCH-NO-HARDCODED-LANG-IN-GENERIC) by generalizing persisted_possible_call_owners, seeding affected contract callers from old U new class/interface member deltas with upward contract-inheritance traversal, and batch-hydrating candidate implementor files (with reverse inheritance traversal and convergence-loop base import loading) via indexed TEMP TABLE queries in db/writer/pipeline_session.rs. (4) Place one language-agnostic inverted-index structural matcher (rarest-member-first intersection, explicit Callable|Data compatibility, zero Open/External proof) in linker/structural.rs, consumed by PythonMembers (Wave 2) and TypeScriptMembers (Wave 3) with call-site-only PossibleCalls edges (validated against live LS-016 Liveness). (5) Add NodeDetailKey::{IS_OPTIONAL, HAS_UNMODELED_SIGNATURES} in acdd-core/src/contracts/facts.rs through SymbolMetadata (languages/types/mod.rs stays <=991/1000 LOC), declarative MutationShape container/optional/private markers in ast/mutation.rs + {typescript,python,rust}/mutations.rs, and direct interface_body method_signature admission in typescript/grammar.rs; update docs/reference/languages.md (no ADR or SQLite schema bump required).'
    - 'Reconciled LS-018 spec for #3362: relocated structural matcher from linker/structural.rs to linker/model/structural.rs (linker/ is at 15/15 wide_directory ceiling; linker/model/ is 5/15), updated Task 3 scope to linker/model/, added ROADMAP.md to Task 4 scope, and clarified TS nested object_type exclusion preserving declare class / overload / type Alias members. Ran acdd sync.'
    - 'LS-018 Architectural Blueprint Decision (Round 2, resolving #3362 and aligned with #3366): Supersedes #3359 on two seams while preserving all other approved seams unchanged. (1) Structural matcher placement (arch.design_depth.wide_directory <= 15): place the single language-agnostic inverted-index matcher at crates/acdd-index/src/linker/model/structural.rs (registered in linker/model/mod.rs; linker/model/ moves 5->6/15, linker/ stays at 15/15, linker/python/ 10->11/15, linker/semantic_context/ 11->12/15, pipeline/ and db/writer/ add 0 new files). Update ROADMAP.md LS-018 summary path in Task 4. (2) TypeScript member attribution seam (Task 4): do NOT use an interface_body-only allowlist for method_signature/property_signature; instead exclude strictly signatures inside an object_type nested within a member of an enclosing interface or class (e.g. opts: { nested: string; deep(): void }), preserving unchanged extraction of direct interface_body members, class_body signatures (declare class Ambient { run(): void } and class overload signatures Over.go), and top-level type_alias_declaration object_type members (type Alias = { size: number; run(): void }), with declarative MutationShape rules (INV-SHARED-CODE-LANGUAGE-FREE) and regression rows for all three preserved cases.'
    - |-
      LS-018 Task 1 Rearchitect Decision (resolving #3381, #3382, #3383; supersedes Round 1 Task 1 slice on the four seams below while keeping all other approved seams and max_net_loc=300 unchanged):

      1. Configured FileRole Stamping (INV-FILE-ROLE-SINGLE-OWNER, INV-STRUCTURAL-OVERFLOW-NON-REGRESSIVE, AC-2):
         - Single canonical owner: crates/acdd-index/src/ast/mod.rs::extract_typed_with_registry (which already accepts effective file_role: FileRole from every caller without calling classify_path).
         - Move the existing `if role.is_test()` Node::mark_test stamp from ast::extract_typed_with_role into ast::extract_typed_with_registry across BOTH the trivial-source early return and full return (including the initial module_node). Keep extract_typed_with_role as a fixed-arg facade calling extract_typed_with_registry(..., &DependencyRegistry::bundled_framework_rules()) inline so it does not trigger arch.design_depth.pass_through.
         - Delete is_test_node and the classify_path fallback from crates/acdd-index/src/linker/semantic_context/polymorphism.rs (and its re-export in semantic_context/mod.rs); read owner.is_test and implementor.is_test directly in polymorphism.rs, inferred.rs, and members.rs.
         - Cold/delta/live/test parity: cold_extraction.rs and delta hydration.rs both route through pipeline/shared.rs::extract_typed_source_with_digest -> extract_typed_with_registry(..., file.role, ...), stamping Node.is_test BEFORE encode_facts and linking; delta unmodified files decode stamped local_facts blobs or persisted nodes.is_test; acdd.yaml file_roles edits invalidate adapter_digest and force cold rebuild; db::test_scope::source_test_spans passes FileRole::Production (unchanged); VirtualWorkspace::index_in_memory inherits uniform stamping automatically; db/writer/ingest/node_rows.rs::persisted_is_test remains unchanged as defense-in-depth.
         - Rejected alternative: stamping in pipeline/shared.rs (creates a 3rd duplicate loop alongside ast::extract_typed_with_role and tests/common/mod.rs, breaks VirtualWorkspace::index_in_memory, and collides with Task 2's reserved crates/acdd-index/src/pipeline/ scope).
         - Regression seam: add a configured acdd.yaml `file_roles: { test: [qa_support/**], production: [app/tests/**] }` test via PersistedWorkspaceHarness in tests/languages/python/semantics.rs proving declared production implementors in app/tests/prod.py are kept, 8 declared-test fakes in qa_support/fakes.py are excluded for production callers (no false overflow), test callers see test fakes, and cold/delta stamping matches.

      2. Python metaclass= Typed Fact (INV-PROTOCOL-BASE-RESOLVED, INV-SINGLE-OWNER, AC-1):
         - Single canonical producer: crates/acdd-index/src/languages/programming/python/mod.rs::extract_relations + closed 1-byte wire tag ReferenceKind::Metaclass ("metaclass") in crates/acdd-index/src/models/tags.rs (updating ReferenceKind::ALL.len() test 22->23).
         - In Python extract_relations while walking superclasses named_children: skip `comment` nodes; on `keyword_argument` with name == "metaclass", extract the AST `value` expression (unwrapping parenthesized_expression if present) and emit a Reference with kind ReferenceKind::Metaclass.
         - In crates/acdd-index/src/linker/python/receivers.rs::PythonMembers::build: collect ReferenceKind::Metaclass references alongside "inherits", resolve each through the existing resolve_python_base closure, and pass resolved metaclasses into classify_python_classes.
         - Delete extract_metaclass_expr and parse_metaclass_arg from crates/acdd-index/src/linker/python/protocols.rs (zero raw-text BASES scanning for metaclass).
         - Downstream safety: is_tracked_reference_kind omits "metaclass" (zero bogus inherits edges or coverage rows); typed_facts binary codec and collect_reference_keys handle Reference records automatically; python/mod.rs stays ~812/1000 prod LOC and languages/programming/python/ stays at 15/15 entries (wide_directory clean).
         - Rejected alternative: NodeDetailKey::METACLASS + SymbolMetadata.metaclass (collides with Task 4's reserved scope across acdd-core/src/contracts/facts.rs, ast/declarations.rs, and 985-LOC languages/types/mod.rs, and splits class-header base facts across two channels when inherits already travels via facts.references).
         - Regression seam: fold multiline `metaclass=abc.ABCMeta  # abstract` and a preceding comment containing an unmatched `(` into protocols.py in tests/languages/python/semantics.rs, asserting identical `implements` classification.

      3. Union Coverage Status in resolve_candidate_join (AC-3):
         - Owner: crates/acdd-index/src/linker/resolution/value_flow_phase/members.rs.
         - Track the unique method.id count of declared union members separately from the polymorphically expanded nominal/structural target sets.
         - Derive coverage status strictly from declared union completeness (`!member_complete`), expanded nominal overflow (`nominal.len() > MAX_CANDIDATE_BRANCH_JOINS` -> unresolved/AnalysisGap with 0 PossibleCalls), and `declared_unique_count > 1` (ambiguous/Unclassified vs unresolved/NoVerifiedMethod). Never let undeclared polymorphic subclasses flip unresolved/NoVerifiedMethod to ambiguous/Unclassified.
         - Regression seam: tighten the existing use_union assertion in tests/languages/python/semantics.rs from `>= 3` to the exact target qualname set and exact coverage status (`ambiguous`), and add the `u: A | B` (sharing Base.go) + undeclared `A2(A)` override case asserting coverage stays `unresolved / NoVerifiedMethod` while bounded PossibleCalls includes the expanded targets.

      4. Formatting & Deferred Scope (#3382, #3383 F3, #3384):
         - Run `rustfmt --edition 2021` on all modified `.rs` files (explicitly including crates/acdd-index/src/linker/typescript/members.rs and build-script included crates/acdd-index/src/languages/programming/python/mod.rs).
         - #3384 (multi-binding try/except ImportError, sys.version_info, star imports returning Base::Unknown in resolve_python_base) stays deferred out of LS-018 Task 1 scope.

      5. Required LS-018 Spec Amendment before Round 2 build (strictly disjoint from Tasks 2, 3, and 4):
         - Add 3 exact files to LS-018 `owners:` and Task 1 `scope:` (then run `acdd sync`):
           1. crates/acdd-index/src/ast/mod.rs
           2. crates/acdd-index/src/models/tags.rs
           3. crates/acdd-index/src/languages/programming/python/mod.rs
         - Supersede Task 1 negative boundary "Do not touch ast/" strictly for crates/acdd-index/src/ast/mod.rs; pipeline/, db/, acdd-core, and Task 2-4 scopes remain untouched. Estimated Task 1 final net prod LOC: ~261 <= 300 (no budget override needed).
    - 'Amended LS-018 owners and Task 1 scope to add crates/acdd-index/src/ast/mod.rs, crates/acdd-index/src/models/tags.rs, and crates/acdd-index/src/languages/programming/python/mod.rs per rearchitect decision #3386; ran acdd sync. Ready for Round 2 build.'
    - '{"approved_max_net_loc": 420, "reason": "Systemic nominal vs structural delta frontier split via ReferenceLinker hooks resolving #3429/#3430 without tuple-soup shortcuts (amended scope in 454934f5)"}'
    - '{"approved_max_net_loc": 450, "reason": "covers +106 prod LOC of structural-contract delta hooks deferred from Task 2 Option 1 (references.rs, profile_linker.rs, pipeline_session.rs, polymorphic.rs)"}'
    - '{"request":"approved_max_net_loc_bump","current_approved":450,"measured_net_loc":738,"requested_approved_max_net_loc":750,"reason":"Round 2 fixes for #3467 and #3468 are complete and verified green (acdd verify exit_code=0, lint 0/0, duplicates 0, dead_tails 0, clippy -D warnings clean, commitment_integrity 15/15, all 3 scoped test suites + structural_matcher unit test passing). Net prod LOC grew from 436 to 738 due to replacing raw details.contains(\"Protocol\") with idx_shared_owners_key prefilter + Facts-level classify_contract + dunder filtering, rarest-callable-member selection + bidirectional inherits/implements closure, @property+setter preservation, derived @staticmethod shadowing, and cognitive-complexity splits. Per-file prod diff: structural.rs (+209 total incl tests), protocols.rs (+311/-1), receivers.rs (+37/-63), polymorphic.rs (+159/-4), pipeline_session.rs (+134), references.rs (+29), profile_linker.rs (+16), model/mod.rs (+1).","execution_digest":"eb840438ed8726ca4715cf5bfed4ab908f4f124efe517b7f85de75186cae72a3"}'
    - '{"approved_max_net_loc": 750, "reason": "covers deferred Task 2 Option 1 structural delta hooks plus #3467/#3468 fixes (shared_owners prefilter, resolved contract check, rarest-member hydration, bidirectional inheritance closure, property+setter, staticmethod shadowing); reviews will verify no bloat"}'
    - '{"approved_max_net_loc": 790, "decision": "reopen_build", "escalated_node": "task:structural-matcher-and-python-protocol:review", "target_node": "structural-matcher-and-python-protocol.build", "findings_reviewed": [3482, 3483], "classification": "localized_defect_fix", "rationale": "Both arch_review (#3482) and impl_review (#3483) confirmed core structural matcher, Python Protocol wiring, prefilter/classify_contract hooks, and query_context tests are clean (0/0/0 lint/duplicates/dead_tails) and rejected R2 strictly on 4 localized AC-5 structural delta defects (~25-35 net prod LOC total) in pipeline_session.rs and polymorphic.rs. Raising approved_max_net_loc from 750 (#3478; 738/750 used) to 790 provides bounded headroom for R3 without architectural drift.", "required_fixes": ["pipeline_session.rs::load_structural_candidate_files: split undirected cand(h) CTE into directed down(h) -> up(h) phases to preserve O(frontier) hydration under shared bases (#3482-1, #3483-4)", "pipeline_session.rs::load_structural_contract_candidates: return u.h (not c.node_hash/u.orig) so callers of inherited SubProto(BaseProto, Protocol) methods are seeded (#3482-2, #3483-1)", "polymorphic.rs::collect_contract_member_sets: resolve contract bases by identity (persisted inherits edges or file imports/resolve_base_refs) instead of unqualified by_name suffix lookup, fixing both aliased bases (BaseMixin as BM) and same-name Base collisions (#3482-3, #3483-2)", "polymorphic.rs::polymorphic_caller_owners: when a type header/base list changes (e.g. H(B) -> H(B, M)), include member names of its old and new resolved ancestors in changed_members (#3483-3)"], "test_requirements": "Fold regression coverage for all 4 cases into tests/incremental/scope.rs (shared-base scaling noise, isolated invoke_sub caller file, aliased + same-name base collision, and H(B)->H(B,M) base-list edit).", "reason": "Supervisor reopen of structural-matcher-and-python-protocol.build for R3 localized AC-5 delta fixes (#3482, #3483); raises approved_max_net_loc from 750 to 790 (738/750 used)."}'
    - '{"request":"approved_max_net_loc_bump","current_approved":790,"measured_net_loc":817,"requested_approved_max_net_loc":825,"reason":"Round 3 fixes for #3482 and #3483 are complete and acdd verify passed (exit_code=0, lint 0/0, duplicates 0, dead_tails 0, commitment_integrity 15/15, python_structural_protocol_add_and_remove_match_cold_builds 1 passed). Measured net prod LOC is 817 vs approved 790 (+27 over) due to directed down-then-up CTE, load_ancestor_member_names, identity-based contract base binding with BaseRefMap alias, and cognitive-complexity helper splits (load_base_hashes, collect_side_change, bind_contract_bases) required to satisfy lint cc<=20 and clippy -D warnings.","execution_digest":"f28dcd457c8c1c695b8ffcde8af9a6bd5af1514f75745a84f8038a6895456ea4"}'
    - '{"approved_max_net_loc": 825, "reason": "small +35 bump over #3486 (790 -> 825) for R3 clean helper splits covering #3482/#3483: directed down->up CTE, u.h sub-protocol seeding, BaseRefMap identity binding, and load_ancestor_member_names for H(B)->H(B,M)"}'
    - '{"approved_max_net_loc": 840, "decision": "reopen_build", "escalated_node": "task:structural-matcher-and-python-protocol:review", "target_node": "structural-matcher-and-python-protocol.build", "findings_reviewed": [3492], "classification": "localized_defect_fix", "rationale": "arch_review R3 passed on edf1ac99; impl_review R3 (#3492) confirmed all prior #3482/#3483 reproductions match cold builds and rejected solely for 1 localized ~5-LOC AC-5 defect in polymorphic.rs::collect_side_change (same-file bases omitted on header change H(B) -> H(B, M)). Raising approved_max_net_loc from 825 (#3491; 817/825 used) to 840 provides bounded headroom for the fix without architectural drift.", "required_fixes": ["crates/acdd-index/src/pipeline/delta_frontiers/polymorphic.rs::collect_side_change: when hdr is true (class header/base-list change such as H(B) -> H(B, M)), include same-file base hashes/refs alongside imported bases so load_ancestor_member_names seeds same-file bases and their ancestors"], "test_requirements": "Do not add a new test function; fold B and M into impl.py in the existing H(B) -> H(B, M) step of python_structural_protocol_add_and_remove_match_cold_builds in tests/incremental/scope.rs.", "reason": "Supervisor reopen of structural-matcher-and-python-protocol.build for sole #3492 same-file header-base fix (~5 LOC); raises approved_max_net_loc from 825 to 840 (817/825 used)."}'
    - '{"approved_max_net_loc": 300, "reason": "rustfmt adds +29 lines to 231 (260/260) plus ~20 LOC for #3514/#3516 fixes (private/protected field visibility, open interface exclusion, optional member rarest-member exclusion)"}'
    - '{"approved_max_net_loc": 340, "reason": "small +40 bump over #3517 (300 -> 340) for rustfmt formatting + #3514/#3516 fixes (declarative field visibility, open interface exclusion, optional member rarest-member exclusion, cognitive-complexity helper splits)"}'
    deferred_findings:
    - 'Non-blocking wording note for LS-018 Task 4: the spec target and subtask ts-optional-and-direct-interface-members still say ''direct interface_body children''. The builder must follow the design decision and blueprint #3371: exclude only signatures nested in a member''s object_type; keep class_body, overload and top-level type Alias signatures. The ROADMAP.md LS-018 summary has the same old wording and the old linker/structural.rs path; fix both in Task 4.'
    - 'Non-blocking test note: tests/languages/python/semantics.rs asserts union_possible >= 3 for use_union; an exact target set would also prove the AC-3 bound and method.id dedupe. Tighten it if the matrix is touched during rework.'
    - 'Non-blocking (owner: coordinator, candidate for a milestone task). The resolved Protocol/ABC classifier fails closed when the base name has several import bindings or a star import: `try: from typing import Protocol / except ImportError: from typing_extensions import Protocol`, `if sys.version_info ...: / else:` variants, and `from typing import *` / `from abc import *`. resolve_python_base returns Base::Unknown there, so such contracts are no longer abstract and implementors emit inherits/overrides. The old substring check emitted implements. Reproduced on the candidate binary against the installed acdd. Not a rejection reason: the LS-018 spec and blueprint do not list these forms, and the behavior comes from the existing resolver. LS-019 guarded imports covers the optional-import flag, not this classification.'
    - 'Optional follow-ups for Task 3/4 when extending pipeline/delta_frontiers/polymorphic.rs with structural-contract delta hooks: (1) Include normalized imports for referenced bases in PolyTypeShape identity (mirroring rust_impl_shapes) so an import-only retarget (from a import Sender -> from b import Sender without touching the class body) also seeds the new contract callers. (2) In resolve_base_refs, consider resolving same-file unchanged base classes when a newly added subclass inherits from an unchanged class in the same file that had no prior possible_calls edges.'
    - 'Non-blocking (owner: coordinator, candidate for a milestone task). TypeScript constructor parameter properties are not extracted as class fields. Reproduced on the candidate: for interface Need { go(): void; label: string }, class ParamUse { constructor(private label: string) { this.label = ''b''; } go() {} } emits PossibleCalls useNeed -> ParamUse.go, because the constructor assignment creates the field without visibility. Without the assignment (class ParamProp) the class has no label field, so by the same cause a public parameter property is expected not to satisfy a data requirement (inferred, not run). Not a rejection reason: the LS-018 spec and this task contract do not list this form and the extraction gap is outside the diff. Suggested owner: TypeScript field extraction, using the same accessibility_modifier marker.'
  metrics_summary:
    decisions_count: 16
    deferred_findings_count: 5
    failed_traces: 11
    passed_traces: 20
    task_receipts_count: 4
    tasks_cancelled: 0
    tasks_completed: 4
    tasks_total: 4
    total_claims: 49
    total_review_cycles: 3
    total_traces: 34
---

# LS-018: Structural interface and Protocol satisfaction with bounded polymorphic dispatch

Polymorphic contract dispatch in `crates/acdd-index/src/linker/` already emits bounded `EdgeKind::PossibleCalls` (`EdgeConfidence::Possible`) via `emit_resolved_with_polymorphism` (`resolution/value_flow_phase/inferred.rs:53-104`) and `Context::polymorphic_implementors` (`semantic_context/context.rs:517-545`), but audit of the live linker and delta pipeline exposed six interconnected root defects:

1. **Substring Python `Protocol`/`ABC` checks (`linker/python/receivers.rs:656-660`, `linker/python/typing_applied.rs:83`)**: `bases.contains("Protocol") || bases.contains("ABC")` misclassifies concrete subclasses whose base name contains `"Protocol"` or `"ABC"` (e.g., `class HoroshopChannel(ChannelProtocol):`), misclassifies `from asyncio import Protocol`, and would break `import typing as t` under naive token checks. Fixing it by resolved `Base::External` also corrects `Leaf(Concrete(ChannelProtocol))` from false `Implements` to `Overrides` (which surfaces genuinely dead leaf overrides) and recovers previously skipped nominal subclasses.
2. **Non-transitive TS nominal implementors, missing `method.id` dedupe, and test-fake pollution**: `TypeScriptMembers` (`typescript/members.rs:315-345`) does not close nominal `implements`/`extends` transitively (`X implements Sub`, `Sub extends Base`, `Y extends X`). `Context::polymorphic_implementors` (`context.rs:525-544`) counts classes before deduplicating by `method.id` (9 subclasses inheriting 1 `Shared.close` trigger false `unresolved` overflow) and admits `is_test` fakes for production callers (8 test `FakeChannel` classes displace 1 real `HoroshopChannel`).
3. **Broken cold/delta parity for Python and TypeScript polymorphic dispatch (`pipeline/delta_frontiers/mod.rs`, `db/writer/pipeline_session.rs:426`)**: Even for existing explicit nominal implementations, `acdd delta` already diverges from cold `acdd build` when an implementor file is added, a class loses a method, or only a caller is edited, because delta frontiers only re-link callers for macro-projection languages (Rust) and hydration fetches imported files + name-matched nodes without complete candidate class methods.
4. **Nominal-only `implementors` & flat overflow slice**: `PythonMembers` and `TypeScriptMembers` only populate nominal implementors, leaving PEP 544 `typing.Protocol` and TypeScript `interface` structural implementors (`HoroshopChannel.open_snapshot()` called through `ChannelProtocol` in `traverse-pim`) with zero `PossibleCalls` edges; meanwhile a flat `&[&Node]` slice causes structural matches > `8` to downgrade coverage to `unresolved (AnalysisGap)` and drop valid nominal implementors.
5. **TypeScript interface member fidelity**: `property_signature` (`ast/mutation.rs:29`, `typescript/mutations.rs`) and `method_signature` (`languages/types/mod.rs`, `ast/declarations.rs`) do not record `IS_OPTIONAL`, and nested object-type fields inside an interface (`opts: { nested: string; deep(): void }`) are currently recorded as direct members of the enclosing interface (`Base.nested`, `Base.deep`).
6. **Python union polymorphic dispatch (`resolution/value_flow_phase/members.rs:161-238`)**: `resolve_candidate_join` stops at the contract method when a `Protocol` or `ABC` appears in a Python union receiver (`HoroshopChannel | ChannelProtocol`) without bounded polymorphic expansion.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0009](../../adr/0009-incremental-delta-and-transitive-relinking.md) | `acdd delta` must match cold `acdd build` identically (`INV-POLYMORPHIC-DELTA-PARITY`). |
| [ADR 0010](../../adr/0010-static-value-flow-and-receiver-resolution.md) | Candidate fan-out stays strictly bounded by `MAX_CANDIDATE_BRANCH_JOINS` (`8`) with deterministic ordering. |
| [ADR 0011](../../adr/0011-language-linkers-and-framework-manifests.md) | Structural satisfaction is language-level typing in `linker/` (zero framework pack entries, zero hardcoded language checks in generic traversal). |
| [LS-016](LS-016-value-position-references-and-unified-liveness.md) | Runs before `LS-018` so `linker/` and `docs/reference/languages.md` have linear edits and structural `PossibleCalls` tests run directly on unified `Liveness`. |

This milestone changes no ADR text and requires no SQLite schema version bump. Adding `NodeDetailKey::IS_OPTIONAL` in `acdd-core` affects freshly extracted facts; require `acdd build` (or bump `ENGINE_SCHEMA_VERSION` if full delta auto-invalidation of pre-existing TS interfaces is needed — verified in Task 4).

## Design decision

1. **Resolved Python `Protocol` / `ABC` classifier**: Classify Python contracts in `PythonMembers` from resolved `Base::External` (`typing.Protocol`, `typing_extensions.Protocol`, `abc.ABC`) plus `metaclass=abc.ABCMeta` handled separately (never raw string `.contains`), following PEP 544 (`class Sub(ChannelProtocol, Protocol):` is a Protocol; `class HoroshopChannel(ChannelProtocol):` is concrete). Share this classifier across `PythonMembers`, `value_flow_phase/candidates.rs:405`, `relation_edges.rs:29`, and `linker/python/typing_applied.rs:83`.
2. **Transitive nominal closure, `method.id` dedupe, test-fake filtering & `ImplementorSet`**:
   - Close TS nominal `implementors` transitively over `implements` and `extends` before structural matching.
   - Upgrade `LanguageMemberIndex::implementors` to `ImplementorSet<'a> { nominal, structural }`.
   - In `Context::polymorphic_implementors`, exclude `is_test` candidate classes when `!caller.is_test`, resolve each implementor's member, and dedupe by `method.id` (across nominal and between nominal/structural) BEFORE checking `MAX_CANDIDATE_BRANCH_JOINS` (`8`).
   - In `emit_resolved_with_polymorphism`: nominal unique targets > `8` -> keep `unresolved (AnalysisGap)` + inferred contract edge; otherwise emit `PossibleCalls` for nominal targets, and emit `PossibleCalls` for structural targets iff `nominal_unique + structural_unique <= 8` (on structural overflow, skip structural fan-out without downgrading coverage or dropping nominal targets).
   - In `resolve_candidate_join` (Python unions): compute coverage status from declared union members, check `member_visible_at` on expanded targets, and bound unique expanded targets by `MAX_CANDIDATE_BRANCH_JOINS` (propagating nominal overflow cleanly).
3. **Polymorphic delta frontier & full candidate hydration (`pipeline/delta_frontiers/mod.rs`, `db/writer/pipeline_session.rs`)**:
   - When a file changes class members (old ∪ new member names) or contract declarations, seed `affected` with owners of calls to same-named contract methods (Python & TS) and hydrate complete file facts for all candidate classes of those contracts so `acdd delta` computes the exact same implementor sets and cap decisions as cold `acdd build`.
4. **One language-agnostic inverted-index matcher (`linker/model/structural.rs`) + explicit `Callable | Data` compatibility**:
   - Build inverted index `member_name -> Vec<candidate_idx>` in $O(\sum |M(C)|)$, intersecting from the rarest required member, excluding empty/marker contracts, incomplete contracts (external/unindexed base chain or TS unmodeled call/construct/index signatures), and already-nominal implementors.
   - Explicit member compatibility matrix:

     | Contract requirement | Concrete candidate member | Satisfies? |
     |---|---|---|
     | `Data` (`@property`, annotated class attr, TS `property_signature`) | Any proven member (`Local` method/property/field, class binding, `self.attr` mutation) | Yes |
     | `Callable` (Protocol method, TS `method_signature`) | Callable member (`function` / `method`, non-`private` in TS, `is_static == false`) | Yes |
     | `Callable` | Non-callable data field / non-callable attr | No |
     | Either | `Open` / `External` / unindexed base claim | No (never proves satisfaction) |

   - Python Protocol required members: own + inherited Protocol methods (including default methods) and annotated class attributes / `@property`, EXCLUDING `__init__`, undeclared `object` dunders, and `self._attr = ...` mutations inside default method bodies.
   - TypeScript interface required members: direct `interface_body` children only (ignoring nested `object_type` members inside `opts: { ... }` while preserving `declare class`, overload `method_signature`, and top-level `type Alias = { ... }` members), excluding `IS_OPTIONAL` (`?`) members and static/private concrete members.

Rejected alternatives:

- Emit `EdgeKind::Implements` edges for structural matches: blindly roots uncalled protocol methods in `dead_tails`.
- Mix structural implementors into a flat `&[&Node]` slice: breaks existing `semantics.rs` (`app.py` + `overflow.py`) and degrades coverage to `unresolved`.
- Route `chained_member_fallback` (`inferred.rs:346`) through polymorphism: passes multi-segment `"dep.go"` which cannot match dotless member keys (`self.channel.handle()` already resolves through normal member dispatch).
- Include Go `interface` or TS `abstract_class_declaration` indexing in this milestone: separate language-linker capabilities (`Non-goals`).

## Non-goals

- Go `interface` structural dispatch (requires a Go `LanguageMemberIndex` and value-flow receiver linker first; `linker/model/structural.rs` is ready once Go gets one).
- TypeScript `abstract_class_declaration` indexing (`IS_ABSTRACT` extraction), TypeScript parameter-property field extraction (`constructor(private dep: Base)`), TypeScript union `Base | X` receiver resolution, and TypeScript `type Alias = { ... }` object-type aliases.
- Python runtime `ABC.register(Cls)` virtual subclass registration and parameter-type variance checking.
- Emitting `EdgeKind::Implements` edges for structural matches.

## Tasks in this milestone

Tasks run in sequence across 4 bounded steps: Task 1 hardens classification, nominal closure, dedupe, and overflow; Task 2 fixes polymorphic cold/delta parity; Task 3 builds the shared structural matcher and Python `Protocol` wiring; Task 4 adds TS `IS_OPTIONAL`/direct-member fidelity, TS structural interfaces, and docs.

### task: protocol-classification-and-nominal-hardening

```yaml
task_ref: protocol-classification-and-nominal-hardening
target: Replace substring Protocol/ABC checks with one resolved classifier across PythonMembers, candidates.rs, relation_edges.rs, and typing_applied.rs, make TS nominal implementors transitive, upgrade LanguageMemberIndex::implementors to ImplementorSet(nominal, structural) with method.id deduplication and prod-vs-test filtering, and expand bounded polymorphism in Python union resolve_candidate_join
scope:
- crates/acdd-index/src/ast/mod.rs
- crates/acdd-index/src/models/tags.rs
- crates/acdd-index/src/languages/profile/member_index.rs
- crates/acdd-index/src/languages/profile/references.rs
- crates/acdd-index/src/languages/programming/python/mod.rs
- crates/acdd-index/src/linker/python/
- crates/acdd-index/src/linker/typescript/members.rs
- crates/acdd-index/src/linker/semantic_context/
- crates/acdd-index/src/linker/resolution/value_flow_phase/inferred.rs
- crates/acdd-index/src/linker/resolution/value_flow_phase/members.rs
- crates/acdd-index/src/linker/resolution/value_flow_phase/candidates.rs
- crates/acdd-index/src/linker/resolution/value_flow_phase/relation_edges.rs
- tests/languages/
extended_scope:
- path: crates/acdd-index/src/linker/indexing.rs
  reason: 'Fix Round 2 review findings #3392/#3393: exclude only nested inline test modules inside non-test files when file_role.is_test() is stamped upstream on Module nodes'
- path: crates/acdd-index/src/linker/rust/import_anchors.rs
  reason: 'Fix Round 2 review findings #3392/#3393: exclude only nested inline test modules inside non-test files when file_role.is_test() is stamped upstream on Module nodes'
- path: crates/acdd-index/src/linker/rust/forwarding/alias_resolver.rs
  reason: 'Fix #3401 RustForwarding self::qux resolution unmasked by test-file inline mod indexing'
tags:
- default
invariants:
- 'INV-PROTOCOL-BASE-RESOLVED: Zero `bases.contains("Protocol")` or `contains("ABC")` checks remain; `typing.Protocol`, `typing_extensions.Protocol`, `abc.ABC`, and `metaclass=abc.ABCMeta` classify via resolved base facts across all four consumers.'
- 'INV-STRUCTURAL-OVERFLOW-NON-REGRESSIVE: `ImplementorSet` separates nominal and structural slices, filters `is_test` candidates for production callers, and dedupes by `method.id` before counting against `MAX_CANDIDATE_BRANCH_JOINS`.'
acceptance_criteria:
- 'AC-1: GIVEN `import typing as t; class P(t.Protocol):`, `class Sub(ChannelProtocol):`, `class Leaf(Sub):`, and `from asyncio import Protocol`, THEN `t.Protocol` is a Protocol, `asyncio.Protocol` is not, `Sub` is a nominal implementor, and `Leaf -> Sub` emits `Overrides` (not `Implements`).'
- 'AC-2: GIVEN 9 subclasses inheriting 1 `Shared.close`, 1 prod `RealChannel` + 8 test `FakeChannel`, and existing `semantics.rs` `app.py` + `overflow.py`, THEN dedupe and prod-vs-test filtering prevent false overflow while genuine >8 nominal distinct methods stay `unresolved (AnalysisGap)`.'
- 'AC-3: GIVEN Python union receiver `HoroshopChannel | ChannelProtocol` calling a contract method, THEN `resolve_candidate_join` computes coverage on declared union members, applies `member_visible_at` and cap 8 to unique expanded targets, and emits bounded `PossibleCalls`.'
- 'AC-4: GIVEN TS `X implements Sub`, `Sub extends Base`, `Y extends X`, THEN calls through `Base` emit nominal `PossibleCalls` to `X` and `Y`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: resolved-python-protocol-classifier
  title: Classify Python Protocol/ABC via resolved Base::External and metaclass=ABCMeta across PythonMembers, candidates.rs, relation_edges.rs, and typing_applied.rs
  status: completed
  evidence: Resolved Protocol/ABC/Generic via ReferenceKind::Metaclass and PythonMembers; zero raw BASES substring checks remain; Python semantics matrix passing including commented/parenthesized metaclass.
- subtask_ref: transitive-ts-nominal-and-implementor-set
  title: Close TS nominal implementors transitively, introduce ImplementorSet(nominal, structural), and add method.id dedupe + prod-vs-test filtering in polymorphic_implementors
  status: completed
  evidence: ImplementorSet(nominal, structural) on LanguageMemberIndex, transitive TS nominal closure with depth-128 cycle guard, method.id dedupe and effective FileRole::is_test() stamped upstream in ast/mod.rs with Rust inline test-file module preservation.
- subtask_ref: union-dispatch-and-hardening-tests
  title: Apply bounded polymorphic expansion in Python resolve_candidate_join and add regression fixtures (incl. Leaf(Sub(ChannelProtocol)), 9 inherited Shared.close, 8 test fakes, and TS transitive nominal)
  status: completed
  evidence: Bounded polymorphic expansion in Python resolve_candidate_join using declared_count for ambiguity, plus regression matrices across Python, TS, and Rust inline test-file imports.
receipt:
  run_id: LS-018-structural-in-20261225214340-900332-1
  node_cursor: root:protocol-classification-and-nominal-hardening.deliver
  gate_id: deliver
  worker_id: ls018-t1-deliver-1
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 829941eeb2f9571f2551591aa1e9de6b2a141fd1
  committed_oid: 94a012e3ea890d90d7704e2e6a3cbb7d68dc5b1b
  accepted_at: 2026-12-26T00:57:02.065Z
  need_proofs:
    protocol-classification-and-nominal-hardening.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/linker/python/protocols.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/linker/semantic_context/polymorphism.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/semantic_context/type_resolution.rs'' relates to ''crates/acdd-index/src/linker/semantic_context/context.rs'' (18 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/ast/parse.rs'' relates to ''crates/acdd-index/src/ast/mod.rs'' (16 shared commits/callees)'
        execution_digest_salt: index_generation=5232631f49d496b5dd79c11486292f4a24fa6e2cc699b3627187bc10905a65f9;live_files_digest=4e68611a768f4bca06df7128bd98c89393ac440156b84246bf6f60bbc6eaa2cd
  rollup:
    verified_invariants:
      applicable:
      - 'INV-PROTOCOL-BASE-RESOLVED: Zero `bases.contains("Protocol")` or `contains("ABC")` checks remain; `typing.Protocol`, `typing_extensions.Protocol`, `abc.ABC`, and `metaclass=abc.ABCMeta` classify via resolved base facts across all four consumers.'
      - 'INV-STRUCTURAL-OVERFLOW-NON-REGRESSIVE: `ImplementorSet` separates nominal and structural slices, filters `is_test` candidates for production callers, and dedupes by `method.id` before counting against `MAX_CANDIDATE_BRANCH_JOINS`.'
      verified: []
    review_summary: 'feat(LS-018): resolve Python Protocol/ABC via Base::External and ReferenceKind::Metaclass, harden nominal ImplementorSet and union dispatch'
```

- **Wave**: `0` | **Budget**: `~220` net production LOC. Escalate before `~320`.
- **Edge cases**: `import typing as t; class P(t.Protocol):` -> Protocol; `from asyncio import Protocol` -> NOT typing Protocol; `class A(metaclass=abc.ABCMeta):` -> ABC (nominal only); `class Leaf(Concrete(ChannelProtocol)):` -> `Leaf.go` gets `Overrides` (not `Implements`, so uncalled `Leaf.go` is no longer blindly rooted); newly recovered nominal subclasses exceeding 8 distinct `method.id`s -> legitimately trigger nominal `unresolved (AnalysisGap)` (verified in dedicated fixture); test caller calling a contract -> MAY see `is_test` fakes, while production caller excludes `is_test` candidates.
- **Mutation to catch**: leaving `typing_applied.rs:83` on `.contains("Protocol")`; counting classes instead of unique `method.id`s; allowing 8 test fakes to displace 1 production implementor; breaking `semantics.rs` `app.py` + `overflow.py`.

### task: polymorphic-delta-frontier

```yaml
task_ref: polymorphic-delta-frontier
target: Extend incremental delta frontiers and candidate hydration so adding, modifying, or removing a Python or TypeScript nominal/structural implementor or contract method produces identical PossibleCalls edges under acdd delta and cold acdd build
scope:
- crates/acdd-index/src/languages/profile/references.rs
- crates/acdd-index/src/linker/python/base_resolution.rs
- crates/acdd-index/src/linker/python/package_exports.rs
- crates/acdd-index/src/linker/python/profile_linker.rs
- crates/acdd-index/src/linker/python/protocols.rs
- crates/acdd-index/src/linker/typescript/profile_linker.rs
- crates/acdd-index/src/linker/typescript/required_facts.rs
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/db/writer/pipeline_session.rs
- tests/incremental/
depends_on:
- protocol-classification-and-nominal-hardening
tags:
- default
invariants:
- 'INV-POLYMORPHIC-DELTA-PARITY: For Python and TypeScript contracts, `acdd delta` separates nominal (`inherits`/`implements`) from language-owned structural (`Protocol`/`interface`) delta frontiers so delta edges equal cold build edges while preserving `O(affected)` scaling on non-contract edits.'
acceptance_criteria:
- 'AC-5: GIVEN Python and TypeScript workspaces where (a) a new file adds an implementor, (b) an implementor loses a method, or (c) only a caller file is edited, WHEN `acdd delta` runs vs cold `acdd build`, THEN both produce identical `PossibleCalls` and coverage rows.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: polymorphic-affected-seed-and-hydration
  title: Seed affected owners of calls to same-named contract methods for changed class members (old union new) and hydrate full candidate class files in delta
  status: completed
  evidence: Generalized persisted_possible_call_owners across all changed_resolution paths, added changed_polymorphic_member_names + load_polymorphic_contract_caller_owners for old union new member/base/upward contract seeding, and added polymorphic_candidate_files + load_polymorphic_candidate_files inside delta_hydration convergence loop with deleted/modified filtering.
- subtask_ref: polymorphic-delta-parity-tests
  title: Add Python and TypeScript cold-vs-delta parity tests in tests/incremental/ mirroring dyn_trait_dispatch_add_change_and_remove_impls_match_cold_builds
  status: completed
  evidence: Added python_protocol_dispatch_delta_matches_cold_builds and typescript_interface_dispatch_delta_matches_cold_builds in tests/incremental/scope.rs covering add, caller-only edit, method removal, deletion, 9->8 overflow transition, unrelated helper edit, and base-class edit; all 3 parity tests pass.
receipt:
  run_id: LS-018-structural-in-20261225214340-900332-1
  node_cursor: root:polymorphic-delta-frontier.deliver
  gate_id: deliver
  worker_id: ls018-t2-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 3f3dc32b843b62d36dd24abe526d9e9bbb5482d5
  committed_oid: d385373a83abd5c2282a987253fa982415371b82
  accepted_at: 2026-12-26T02:44:14.264Z
  need_proofs:
    polymorphic-delta-frontier.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/pipeline/delta_frontiers/polymorphic.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/pipeline/delta_frontiers/template.rs'' relates to ''crates/acdd-index/src/pipeline/delta_frontiers/mod.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/fact_persistence.rs'' relates to ''tests/incremental/scope.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/incremental/scope.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=e96ad923f8a5832572cf2709cc566aa88b65b3638e936048be6fe2362bb06061;live_files_digest=5d5a1683704934deba1db9de65fa71b87974cff013070412ba8269e71d91ae28
  rollup:
    verified_invariants:
      applicable:
      - 'INV-POLYMORPHIC-DELTA-PARITY: For Python and TypeScript contracts, `acdd delta` separates nominal (`inherits`/`implements`) from language-owned structural (`Protocol`/`interface`) delta frontiers so delta edges equal cold build edges while preserving `O(affected)` scaling on non-contract edits.'
      verified: []
    review_summary: 'feat(LS-018): extract nominal polymorphic delta frontier into pipeline/delta_frontiers/polymorphic.rs'
```

- **Wave**: `1` | **Budget**: `~375` net production LOC. Escalate before `~420`.
- **Reference pattern**: `dyn_trait_dispatch_add_change_and_remove_impls_match_cold_builds` (`tests/incremental/scope.rs:676`).
- **Edge cases**: caller does not import the implementor file -> still re-linked when implementor gains/loses a matching method; editing only the caller file -> candidate implementor files are hydrated with their full methods so existing `PossibleCalls` edges are preserved (never dropped to 0); deleting an implementor file -> stale `PossibleCalls` removed while remaining implementors stay intact.
- **Mutation to catch**: hydrating only bare class nodes without their methods (breaking matcher and cap 8); forgetting old member names when a method is deleted from an implementor; dropping all sibling edges when one implementor loses a method.

### task: structural-matcher-and-python-protocol

```yaml
task_ref: structural-matcher-and-python-protocol
target: Implement one inverted-index structural matcher in linker/model/structural.rs with explicit Callable|Data compatibility and wire Python typing.Protocol structural satisfaction in PythonMembers::finish with dead_tails, impact, and delta parity tests
scope:
- crates/acdd-index/src/linker/model/
- crates/acdd-index/src/linker/python/
- tests/languages/
- tests/query_context/
- tests/incremental/
extended_scope:
- path: crates/acdd-index/src/pipeline/delta_frontiers/polymorphic.rs
  reason: AC-5 structural-contract delta hooks deferred from Task 2 (add/remove structural Python implementor under acdd delta must match cold build)
- path: crates/acdd-index/src/db/writer/pipeline_session.rs
  reason: AC-5 structural-contract delta hooks deferred from Task 2 (add/remove structural Python implementor under acdd delta must match cold build)
- path: crates/acdd-index/src/languages/profile/references.rs
  reason: AC-5 structural-contract delta hooks deferred from Task 2 (add/remove structural Python implementor under acdd delta must match cold build)
depends_on:
- polymorphic-delta-frontier
tags:
- default
invariants:
- 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: Inverted-index structural set intersection and `Callable | Data` compatibility live once in `linker/model/structural.rs`.'
- 'INV-STRUCTURAL-CALLSITE-GATED: Structural matches emit `PossibleCalls` only at contract call sites, never blanket `Implements` roots.'
acceptance_criteria:
- 'AC-1: GIVEN `ChannelProtocol(Protocol)` (incl. `t.Protocol`, `Protocol[T]`, inherited `SubProto(ChannelProtocol, Protocol)`, `@property`, annotated class attrs, and default methods) and concrete `HoroshopChannel` without inheritance, WHEN `Commerce` calls `channel.open_snapshot()`, THEN `PossibleCalls` links `Commerce -> HoroshopChannel.open_snapshot` and `dead_tails` reports 0 false `unreachable`; GIVEN a partial implementor, an uncalled protocol method, or a Protocol with an unindexed external base, THEN 0 structural `possible_calls` are emitted.'
- 'AC-2: GIVEN marker Protocols, `ABC`, >8 structural matches, and existing `app.py` + `overflow.py`, THEN structural overflow never degrades coverage to `unresolved` or drops nominal `PossibleCalls`.'
- 'AC-5: GIVEN adding/removing a structural Python implementor under `acdd delta`, THEN delta matches cold build.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: shared-structural-matcher
  title: Implement inverted-index structural matcher and Callable|Data compatibility table in linker/structural.rs
  status: completed
  evidence: 'linker/model/structural.rs: match_structural_implementors (inverted posting index, rarest-member intersection, marker and nominal exclusion) and MemberRequirement::satisfied_by Callable|Data table, with unit matrix structural_matcher_compatibility_marker_and_nominal_exclusion_matrix. Recorded at deliver by ls018-t3-deliver-1 from source inspection of accepted tree f9d0e998 (build r6, impl_review r4, arch_review r5 passed).'
- subtask_ref: python-protocol-structural-wiring
  title: Extract required Protocol members (excluding default-method self.* mutations, __init__, and incomplete base chains) and populate PythonMembers structural implementors
  status: completed
  evidence: 'linker/python/protocols.rs: collect_protocol_requirements excludes implicit dunders incl. __init__ and returns None on external/unknown bases; compute_python_structural_implementors is wired in PythonMembers::finish and exposed via ImplementorSet.structural. Recorded at deliver by ls018-t3-deliver-1 from source inspection of accepted tree f9d0e998 (build r6, impl_review r4, arch_review r5 passed).'
- subtask_ref: python-structural-corpus-and-liveness
  title: Add Python structural Protocol, @property/self.attr compatibility, overflow, dead_tails/impact, and cold/delta parity tests
  status: completed
  evidence: 'Tests present: python_structural_protocol_satisfaction_and_overflow (semantics.rs), dead_tails_and_impact_track_python_structural_protocol_dispatch (impact_context.rs), python_structural_protocol_add_and_remove_match_cold_builds (scope.rs; impl_review r4 records 1 passed with cold parity). Recorded at deliver by ls018-t3-deliver-1 from source inspection of accepted tree f9d0e998 (build r6, impl_review r4, arch_review r5 passed).'
receipt:
  run_id: LS-018-structural-in-20261225214340-900332-1
  node_cursor: root:structural-matcher-and-python-protocol.deliver
  gate_id: deliver
  worker_id: ls018-t3-deliver-1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: f9d0e9980961573bf8a4facd99c580be87beae90
  committed_oid: 6fcbe01ccaab0dcef2cbab221ce9679a11e120a7
  accepted_at: 2026-12-26T04:55:52.510Z
  need_proofs:
    structural-matcher-and-python-protocol.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/linker/model/structural.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''tests/core/fact_persistence.rs'' relates to ''tests/incremental/scope.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/incremental/scope.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/rust/linker_impl/imports.rs'' relates to ''crates/acdd-index/src/linker/python/profile_linker.rs'' (10 shared commits/callees)'
        execution_digest_salt: index_generation=81db1daf0dffa9c38be7ea0687a50665ced80790eec9e8c604a82272f6526b45;live_files_digest=b094b80ae6c18180f1ef11b17b077b8407a4edc2acdf223909c364b62e13d873
  rollup:
    verified_invariants:
      applicable:
      - 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: Inverted-index structural set intersection and `Callable | Data` compatibility live once in `linker/model/structural.rs`.'
      - 'INV-STRUCTURAL-CALLSITE-GATED: Structural matches emit `PossibleCalls` only at contract call sites, never blanket `Implements` roots.'
      verified: []
```

- **Wave**: `2` | **Budget**: `~200` net production LOC. Escalate before `~290`.
- **Edge cases**: Protocol default method body assigning `self._cache = {}` -> `_cache` is NOT a required Protocol member; Protocol declaring `def __init__(self, ...)` -> excluded from required members; Protocol declaring `@property def code(self)` (`Data`) -> satisfied by `self.code = ...` in `__init__`, `code: str`, or `@property def code(self)`; Protocol declaring `def open_snapshot(self)` (`Callable`) -> NOT satisfied by a plain data attribute `open_snapshot: int`; Protocol inheriting an unindexed external base -> excluded as incomplete contract; `Open`/`External` base on concrete class -> never proves missing members.
- **Mutation to catch**: requiring `self._cache` from default method bodies; matching `Callable` requirement against a non-callable data attribute; failing to satisfy `@property` with `self.code = ...`; matching incomplete contracts with unresolved bases.

### task: typescript-structural-interfaces-and-docs

```yaml
task_ref: typescript-structural-interfaces-and-docs
target: Record NodeDetailKey::IS_OPTIONAL on TypeScript optional interface method/property signatures, restrict interface member extraction to direct interface_body children, wire TypeScript interface structural satisfaction through linker/model/structural.rs, verify cold/delta parity, and document structural satisfaction in docs/reference/languages.md
scope:
- crates/acdd-core/src/contracts/facts.rs
- crates/acdd-index/src/ast/declarations.rs
- crates/acdd-index/src/ast/mutation.rs
- crates/acdd-index/src/languages/types/mod.rs
- crates/acdd-index/src/languages/programming/python/mutations.rs
- crates/acdd-index/src/languages/programming/rust/mutations.rs
- crates/acdd-index/src/languages/programming/typescript/grammar.rs
- crates/acdd-index/src/languages/programming/typescript/metadata.rs
- crates/acdd-index/src/languages/programming/typescript/mutations.rs
- crates/acdd-index/src/linker/typescript/members.rs
- tests/languages/
- tests/query_context/
- tests/incremental/
- docs/reference/languages.md
- ROADMAP.md
extended_scope:
- path: crates/acdd-index/src/linker/typescript/profile_linker.rs
  reason: AC-5 TS cold/delta parity requires TypeScriptLinker to implement structural_contract_prefilter and is_structural_contract
- path: crates/acdd-index/src/pipeline/delta_frontiers/polymorphic.rs
  reason: AC-5 delta parity when toggling IS_OPTIONAL or HAS_UNMODELED_SIGNATURES on a TS interface
depends_on:
- structural-matcher-and-python-protocol
tags:
- default
invariants:
- 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: `TypeScriptMembers::build` delegates structural matching to `linker/model/structural.rs` with zero duplicated set-intersection logic.'
- 'INV-STRUCTURAL-CALLSITE-GATED: Uncalled TypeScript interface methods, partial implementors, and private/static concrete methods emit 0 structural `PossibleCalls` edges.'
acceptance_criteria:
- 'AC-4: GIVEN a TypeScript `interface Channel { openSnapshot(): Snapshot; label?: string; opts: { nested: string; deep(): void }; }` (including `interface Sub extends Base`) and concrete `class HoroshopChannel { openSnapshot() {} opts = ... }` without `implements`, WHEN called via `channel: Channel`, THEN `PossibleCalls` links to `HoroshopChannel.openSnapshot` and `dead_tails` reports 0 false `unreachable`; GIVEN nested object-type fields, optional `?` members, empty/all-optional interfaces, interfaces with call/construct/index signatures (`(x): void`), or `private openSnapshot()` on a class, THEN each behaves per contract.'
- 'AC-5: GIVEN cold and delta builds adding/removing a structural TS implementor or required member, THEN both produce identical edges; GIVEN updated `docs/reference/languages.md`, THEN `acdd docs check`, `acdd validate`, and `acdd lint --categories all` pass.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: ts-optional-and-direct-interface-members
  title: Add NodeDetailKey::IS_OPTIONAL in acdd-core, wire optionality through SymbolMetadata/declarations.rs and ast/mutation.rs/typescript/mutations.rs, and restrict interface members to direct interface_body children
  status: completed
  evidence: Added NodeDetailKey::{IS_OPTIONAL,HAS_UNMODELED_SIGNATURES}, SymbolMetadata fields, declarative MutationShape optional/nested-object-type rules, and TS restricted_visibility preservation
- subtask_ref: ts-structural-interface-wiring
  title: Wire TypeScript interface structural satisfaction in TypeScriptMembers::build via linker/structural.rs (excluding private/static concrete members and interfaces with unmodeled call/construct/index signatures)
  status: completed
  evidence: Wired TypeScriptMembers::build through linker/model/structural.rs, implemented TypeScriptLinker structural prefilter/predicate, and extended polymorphic delta keys
- subtask_ref: ts-structural-tests-and-docs
  title: Add TS structural interface, optional member, nested opts object, private-method negative, call-signature negative, dead_tails, and cold/delta parity tests, and document in docs/reference/languages.md
  status: completed
  evidence: 'Added TS structural matrix (AC-4 + preserved #3371/#3374 cases + dead_tails) and cold/delta parity test (AC-5); updated docs/reference/languages.md and ROADMAP.md'
receipt:
  run_id: LS-018-structural-in-20261225214340-900332-1
  node_cursor: root:typescript-structural-interfaces-and-docs.deliver
  gate_id: deliver
  worker_id: ls018-t4-deliver-1
  claim_revision: 1
  contract_revision: 3
  candidate_tree: b9fca8d9e4ac4326ba54c6dcc3442889519485e0
  committed_oid: f79bbdf2fbf8cd0a648b39e7daae1ea494a0204e
  accepted_at: 2026-12-26T06:56:18.715Z
  need_proofs:
    typescript-structural-interfaces-and-docs.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''tests/core/fact_persistence.rs'' relates to ''tests/incremental/directory_slice.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/doc_parity.rs'' relates to ''tests/incremental/directory_slice.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/scope.rs'' relates to ''tests/incremental/directory_slice.rs'' (12 shared commits/callees)'
        execution_digest_salt: index_generation=a9ac13478b3253a1c2ca11ce275986c3fd108e47da6bc4949fef6cc5f650b9e0;live_files_digest=78cbef8bf49737f623be7fa6c628545c542bd4653c301caa76e7907a8c2a848a
  rollup:
    verified_invariants:
      applicable:
      - 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: `TypeScriptMembers::build` delegates structural matching to `linker/model/structural.rs` with zero duplicated set-intersection logic.'
      - 'INV-STRUCTURAL-CALLSITE-GATED: Uncalled TypeScript interface methods, partial implementors, and private/static concrete methods emit 0 structural `PossibleCalls` edges.'
      verified: []
```

- **Wave**: `3` | **Budget**: `~190` net production LOC. Escalate before `~280`.
- **Edge cases**: `interface Base { run(): void; opts: { nested: string; deep(): void }; }` -> only `run` and `opts` are direct members of `Base` (`nested`/`deep` are NOT required on implementing classes); `opts?: { nested: string }` -> optional, not required; `interface Callable { (x: number): void; label: string; }` -> has unmodeled call signature -> excluded as incomplete contract; `interface AllOptional { a?: number; }` -> 0 required members -> 0 structural matches; `class Impl { private run() {} }` or `static run() {}` -> does NOT satisfy `interface { run(): void }`; pre-existing index before `IS_OPTIONAL` -> note full `acdd build` rebuild in release/docs (no schema version bump required unless `ENGINE_SCHEMA_VERSION` is bumped).
- **Mutation to catch**: collecting nested object-type properties as direct interface members; failing to emit `IS_OPTIONAL` on `property_signature` through `ast/mutation.rs`; matching `private` or `static` TS methods against interface contracts; matching interfaces containing call signatures on `label` alone.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, plus `cargo test --workspace --all-targets` (specifically `tests/languages/python/semantics.rs`, TypeScript linker tests, `tests/incremental/` cold/delta parity, `dead_tails`, and `commitment_integrity`).

## Risks

| Risk | Control |
|---|---|
| Fixing Python substring `Protocol` check changes `Leaf(Concrete(ChannelProtocol))` from `Implements` to `Overrides` and may surface real dead overrides or genuine >8 nominal overflow. | Explicitly tested in Task 1 fixtures and documented in AC-1/AC-2; re-baseline `LN-009` AC-6 if `LS-018` lands before `LN-009`. |
| Ubiquitous 1-method structural contracts (`close()`, `run()`) or test fakes cause fan-out overflow. | `INV-STRUCTURAL-OVERFLOW-NON-REGRESSIVE`: exclude `is_test` fakes for prod callers, dedupe by `method.id`, and cap structural fan-out at `MAX_CANDIDATE_BRANCH_JOINS` without downgrading coverage to `unresolved`. |
| Delta builds diverge from cold builds when an unimported implementor file changes. | Dedicated Task 2 (`polymorphic-delta-frontier`) fixes both nominal and structural delta frontiers with cold-vs-delta parity tests in `tests/incremental/`. |
| Large workspaces incur $O(P \times C)$ linker slowdown. | Inverted index `member_name -> Vec<candidate_idx>` intersecting from the rarest required member keeps work proportional to the smallest posting list. |
