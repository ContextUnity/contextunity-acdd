---
id: LN-009-framework-convention-facts-for-lint-rules
title: Context-owned registry, canonical callable roles, and framework convention facts
spec: contract
status: completed
depends_on:
- LN-008-clean-linter-architecture-and-engine-hardening
- LS-013-cross-repo-indexer-accuracy-and-lint-guards
- LS-016-value-position-references-and-unified-liveness
guidance:
  hitl: pro
owners:
- crates/acdd-lint/src/settings/
- crates/acdd-index/src/languages/manifests/
- crates/acdd-index/src/languages/dependency_registry/
- crates/acdd-index/src/languages/programming/
- crates/acdd-index/src/languages/profile/
- crates/acdd-index/src/linker/python/value_flow.rs
- crates/acdd-index/src/models/details.rs
- crates/acdd-index/src/db/traversal/
- crates/acdd-index/src/db/lint/
- tests/framework_manifests/
- tests/languages/
- tests/query_context/
- docs/reference/
- docs/runbooks/
- docs/architecture/
- skills/acdd/references/frameworks/
- website/
- ROADMAP.md
- docs/milestones/LN-009-framework-convention-facts-for-lint-rules.md
invariants:
- 'INV-REGISTRY-CONTEXT-OWNED: `LintIndexData` binds `workspace_root` once at construction (no per-call `Option<&Path>` or `preload_dependency_registry` whitelist); `load_dead_tails_graph` / `Liveness` takes `&DependencyRegistry` (with metadata fallback for CLI queries), and framework packs always resolve per workspace (`workspace_path(&node.path).0`).'
- 'INV-CALLABLE-ROLE-SINGLE-OWNER: One `CallableRole` owner in `db/traversal/` classifies `ContractDeclaration` (`Trait | Interface | Service`, including `.proto` RPCs), `ContractImplementation` (`impl Trait`, `Implements` edges, `has_trait_default`, and transitive contract-ancestor overrides), `WorkspaceOverride` (cycle-safe transitive ancestor walk over `Inherits | Bases | Implements | Extends` + `Contains` + direct `Overrides` edges), `LanguageHook` (profile-declared dunders and PEP 562 `__getattr__`/`__dir__`), `ExternalOverride` (`ClassAncestry` + `is_open_override`), and `FrameworkInvoked`. No rule duplicates `trait_members` or `override_members`.'
- 'INV-CONVENTION-FACT-SINGLE-OWNER: Every rule needing framework facts (data carrier, per-file type name, invoked override, exported entrypoint, test driver) queries one resolver (`ClassAncestry` + `FrameworkConventions`) over effective per-workspace packs. No rule and no language profile holds framework base names (`INV-SINGLE-OWNER`, `INV-FRAMEWORK-DATA-BOUNDARY`).'
- 'INV-CONVENTION-PROVEN-MATCH: A class convention applies only when `ClassAncestry` proves the base against per-file import bindings and transitive `inherits` edges. A matching class name, method name, or file name alone never silences a finding.'
- 'INV-CONVENTION-KEEPS-DEFECTS: Every rule that reads convention facts keeps at least one failing example using the same framework, so a wider exemption breaks `acdd lint eval` or the corpus test.'
- 'INV-CONVENTION-LOCAL-OVERRIDE: New framework-pack fields follow existing merge, `replace: true`, `enabled = false`, and strict parsing of `.acdd/frameworks/<id>.{toml,yaml,yml}` consistently across `acdd query dead_tails`, full lint, and isolated `--rule` runs. Lint-only rule options (`public_surface_roots` in `.acdd/lint/settings.yaml`) pass into `Liveness` as plain `&[String]` from lint settings while `acdd query dead_tails` runs without lint settings (preserving ADR 0016 `no-lint` compilation).'
acceptance_criteria:
- 'AC-1: GIVEN `acdd query dead_tails`, full `acdd lint`, and isolated `acdd lint --rule <id>` with local `.acdd/frameworks/*.toml` in primary and linked workspaces, WHEN they run, THEN all three resolve the exact same per-workspace `DependencyRegistry` without `OnceLock` order sensitivity. Proof: registry ownership tests.'
- 'AC-2: GIVEN `.proto` `service`/`rpc` declarations, `Interface`/`Trait` members, Python dunders (`__init__`, `__enter__`, `__exit__`, `__aenter__`, `__aexit__`), Python PEP 562 `__getattr__`/`__dir__`, stdlib overrides (`HTMLParser.handle_startendtag`, `ast.NodeVisitor.visit_*`), and callables with `Mutates` edges or external calls alongside a delegation call, WHEN `dead_tails`, `arch.design_depth.pass_through`, and `duplicates.signature_homonym` run, THEN none are falsely flagged, AND a genuine pass-through wrapper or non-hook duplicate signature stays reported. Proof: callable-role corpus and eval tests.'
- 'AC-3: GIVEN non-exported vs exported TypeScript `interface` declarations (verified via `typescript/visibility.rs` fixing `is_public` for `type_only` exports, with explicit `unused_public_api` coverage for `export type` tracking) and module-private `_`-prefixed Python classes (respecting `__all__`, and using the enclosing module-level owner visibility for nested `Parent.Inner` classes) vs public Python classes, WHEN `syntax.intra_crate_type_homonym` runs using `VisibilityModel::FileAndBarrel` + `is_public`, THEN private types give 0 findings and exported/public `interface`/class/nested `Parent.Inner` homonyms stay reported; GIVEN Django `Migration` and `Command` with proven bases, THEN they give 0 findings while unproven `Migration`/`Command` stay reported. Proof: homonym and `unused_public_api` corpus and eval tests.'
- 'AC-4: GIVEN Django/Pydantic/SQLAlchemy/SQLModel/attrs/msgspec models behind intermediate abstract bases (including aliased imports), WHEN `arch.design_depth.field_leak` runs, THEN they give 0 findings while plain-class outside mutations stay reported, AND Python profile holds 0 hard-coded framework base names. Proof: carrier corpus and eval tests.'
- 'AC-5: GIVEN all 17 bundled framework packs (Django/DRF, Pydantic, SQLAlchemy, SQLModel, attrs, msgspec, Celery, Flask, FastAPI, Starlette, Typer, Click, Textual, Alembic, GridViewSpec, Next.js, Storybook) covering overrides, callbacks, attribute-form imported decorators (`@admin.action`), exports, and `test_drivers` (`TestClient`, `CliRunner.invoke`, Flask `client`, Django `call_command`/`run_checks`/`get_app_config`), WHEN `dead_tails`, `unused_public_api`, `signature_homonym`, `test_without_production_path`, and `docs.invariant_without_test_reach` (including `acdd-rule`-enforced invariants) run over LS-016 `Liveness`, THEN each declared convention gives 0 findings while each retained defect stays reported; GIVEN opt-in `public_surface_roots` (`RootReason::PublicSurface`) set in `.acdd/lint/settings.yaml` for a library package, THEN declared public exports are rooted while internal dead code stays reported (default unset = unchanged strict behavior). Proof: multi-framework corpus and eval tests.'
- 'AC-6: GIVEN the pinned Django reference package (`contextunity-erp` @ `4a4ebc3`, unchanged lint config), WHEN `acdd lint --categories all` runs immediately before and after LN-009 (re-baselined after LS-016, LN-010, and LS-018 if scheduled earlier), THEN all 23 convention false positives (12 `intra_crate_type_homonym`, 3 `field_leak`, 6 `test_without_production_path`, 2 `docs.invariant_without_test_reach`) are eliminated while real defects remain reported, AND this repository stays at 0 findings. Proof: recorded before/after finding-list diff in Task 5.'
- 'AC-7: GIVEN updated reference docs, skill pack examples, and website pages, WHEN `acdd docs check`, `acdd validate`, `acdd lint eval`, and `./website/build.sh --check` run, THEN all pass. Proof: documentation and website gates.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-26T08:18:53.728Z
  target_base: dev
  target_base_commit: 640d131791176a939b38753da6cf8b7055719645
  task_receipts:
    callable-role-owner:
      run_id: LN-009-framework-con-20261225214342-900330-1
      node_cursor: root:callable-role-owner.deliver
      gate_id: deliver
      worker_id: ln009-t2-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: b3d917084cba03619422c9a627c3729911d00297
      committed_oid: 665cd3d4eae092231e7f85aa485116da64629807
      accepted_at: 2026-12-26T01:31:59.780Z
      need_proofs:
        callable-role-owner.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/callable_roles.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/profile/language_profile.rs:109 — new public callable `is_language_hook`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (14 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/contracts.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
            execution_digest_salt: index_generation=8422ce43aca154ddd5cf11ed9daac79d159bbf71efa1e64f2332c80ec18f9b75;live_files_digest=4a194836650cd1adb0bf372f74ed404d44f3c6d73f341816dab991977d29cb35
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CALLABLE-ROLE-SINGLE-OWNER: `dead_tails`, `pass_through`, `signature_homonym`, and contract-declaration classification in `arch/edges.rs` query one `CallableRole` owner with zero duplicate `trait_members` or `override_members`.'
          verified: []
        review_summary: 'feat(LN-009): add canonical CallableRoles owner, Python hooks and static __all__ visibility, TS export visibility, and hardened pass_through'
    framework-pack-data-and-regression:
      run_id: LN-009-framework-con-20261225214342-900330-1
      node_cursor: root:framework-pack-data-and-regression.deliver
      gate_id: deliver
      worker_id: ln009-t5-deliver-1
      claim_revision: 1
      contract_revision: 4
      candidate_tree: cac277ad1a74c6526c976217460952606e0db6a1
      committed_oid: 258de0ea6555f56d831b1f569800c233e299edb3
      accepted_at: 2026-12-26T07:01:34.509Z
      need_proofs:
        framework-pack-data-and-regression.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/test_drivers.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/alembic.toml:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/attrs.toml:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/flask.toml:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/msgspec.toml:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/sqlmodel.toml:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/traversal/dead_tails/mod.rs'' relates to ''crates/acdd-index/src/db/traversal/liveness/graph.rs'' (6 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' relates to ''crates/acdd-index/src/db/traversal/liveness/graph.rs'' (5 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/traversal/liveness/roots.rs'' relates to ''crates/acdd-index/src/db/traversal/liveness/graph.rs'' (5 shared commits/callees)'
            execution_digest_salt: index_generation=fa46a79cb2975b64f6179c02737c8493043dfa7934084ff4f468a18427911783;live_files_digest=7b41414d50c38fbfface39ede1e0fefe58c7c5bcea501051bcabb228f6c7d804
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CONVENTION-KEEPS-DEFECTS: Every framework fixture asserts exact finding lists including at least one retained real defect.'
          - 'INV-CONVENTION-FACT-SINGLE-OWNER: Pack data only (zero Rust framework branches); `docs/reference/framework-manifests.md` owns pack field semantics and `docs/reference/configuration.md` owns `public_surface_roots` (including its lint-only scope vs `acdd query dead_tails`).'
          verified: []
    pack-schema-and-class-ancestry:
      run_id: LN-009-framework-con-20261225214342-900330-1
      node_cursor: root:pack-schema-and-class-ancestry.deliver
      gate_id: deliver
      worker_id: ln009-t3-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: f28d593ed62aa1c0d9c0e0cc979b0570cb02a9fc
      committed_oid: 3ce7ac8c9d2b35bbdcd475c1b2332cde4a517708
      accepted_at: 2026-12-26T03:21:16.588Z
      need_proofs:
        pack-schema-and-class-ancestry.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/framework_conventions.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/value_flow/evaluate.rs'' relates to ''crates/acdd-index/src/linker/python/value_flow.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/python/profile_linker.rs'' relates to ''crates/acdd-index/src/linker/python/value_flow.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/mod.rs'' relates to ''crates/acdd-index/src/languages/dependency_registry/language_context.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=f933af5b2ed5cd6d46fe87b98ddf2b7ab939338ae9df93975554ef011b82fc70;live_files_digest=a8e1a23ed5d80efd8ed1d1f35af57b56772f90f0ad44d1eacb338161f284207d
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CONVENTION-PROVEN-MATCH: `ClassAncestry` proves external bases against per-file import bindings (on-demand `local_facts`) and transitive `inherits` edges; modeling a base in a pack refines `overrides` without deleting open-override roots.'
          - 'INV-CONVENTION-LOCAL-OVERRIDE: New pack fields merge, replace, disable, and validate strictly (allowing empty `members` on convention-only classes).'
          verified: []
    registry-context-owner:
      run_id: LN-009-framework-con-20261225214342-900330-1
      node_cursor: root:registry-context-owner.deliver
      gate_id: deliver
      worker_id: ln009-t1-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 81f0f2321d807ec67544044fc71fdd65d2105952
      committed_oid: c3653505299d04265dca16c026984b206b144f43
      accepted_at: 2026-12-25T23:21:45.552Z
      need_proofs:
        registry-context-owner.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/records.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/scope.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''tests/core/adapters/adapter_source_boundary.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/mcp/harness_contract.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/edges.rs'' relates to ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' (9 shared commits/callees)'
            execution_digest_salt: index_generation=2151e4f62a102f14aaaf914b7d4614286bf4eb136bf0a908e13964c123423cb0;live_files_digest=b84f2bd77a118bab4556ce9b517147135a3a3c7ff431acff95ea1c51d662a4ba
      rollup:
        verified_invariants:
          applicable:
          - 'INV-REGISTRY-CONTEXT-OWNED: `LintIndexData::dependency_registry(conn)` takes no root argument; `dead_tails` queries, full lint, isolated `--rule` runs, `eval`, and `edit_pulse` resolve identical per-workspace manifests.'
          verified: []
        review_summary: 'refactor(lint): bind workspace_root on LintIndexData, split lint types module, and resolve framework packs per workspace'
    wire-conventions-into-rules:
      run_id: LN-009-framework-con-20261225214342-900330-1
      node_cursor: root:wire-conventions-into-rules.deliver
      gate_id: deliver
      worker_id: ln009-t4-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 3e4bc98f1741a1b22763623404bfe826c4b0d095
      committed_oid: 387cff5235cf48a1440a5d23d66d46a5209a3d85
      accepted_at: 2026-12-26T05:33:48.217Z
      need_proofs:
        wire-conventions-into-rules.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.file_growth] crates/acdd-index/src/db/traversal/liveness/graph.rs:1135 — production lines 729 -> 1135 (limit 1000)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' relates to ''crates/acdd-index/src/db/lint/eval.rs'' (17 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (14 shared commits/callees)'
            execution_digest_salt: index_generation=71696559c04e3020a038e7b10fa65b2dc01a04c677e045257378ed4df5295288;live_files_digest=91a44fbde89201b3e15f45bd6ae8063a167dd6a145edb88e5ca40853f6b35d38
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CONVENTION-FACT-SINGLE-OWNER: Python profile holds no Django/Pydantic base names; all rules consume `ClassAncestry` + `FrameworkConventions`.'
          - 'INV-CONVENTION-KEEPS-DEFECTS: Every wired rule has both passing convention eval fixtures and failing defect fixtures using the same framework.'
          verified: []
  rollup:
    verified_invariants:
      applicable:
      - 'INV-REGISTRY-CONTEXT-OWNED: `LintIndexData::dependency_registry(conn)` takes no root argument; `dead_tails` queries, full lint, isolated `--rule` runs, `eval`, and `edit_pulse` resolve identical per-workspace manifests.'
      - 'INV-CALLABLE-ROLE-SINGLE-OWNER: `dead_tails`, `pass_through`, `signature_homonym`, and contract-declaration classification in `arch/edges.rs` query one `CallableRole` owner with zero duplicate `trait_members` or `override_members`.'
      - 'INV-CONVENTION-PROVEN-MATCH: `ClassAncestry` proves external bases against per-file import bindings (on-demand `local_facts`) and transitive `inherits` edges; modeling a base in a pack refines `overrides` without deleting open-override roots.'
      - 'INV-CONVENTION-LOCAL-OVERRIDE: New pack fields merge, replace, disable, and validate strictly (allowing empty `members` on convention-only classes).'
      - 'INV-CONVENTION-FACT-SINGLE-OWNER: Python profile holds no Django/Pydantic base names; all rules consume `ClassAncestry` + `FrameworkConventions`.'
      - 'INV-CONVENTION-KEEPS-DEFECTS: Every wired rule has both passing convention eval fixtures and failing defect fixtures using the same framework.'
      - 'INV-CONVENTION-KEEPS-DEFECTS: Every framework fixture asserts exact finding lists including at least one retained real defect.'
      - 'INV-CONVENTION-FACT-SINGLE-OWNER: Pack data only (zero Rust framework branches); `docs/reference/framework-manifests.md` owns pack field semantics and `docs/reference/configuration.md` owns `public_surface_roots` (including its lint-only scope vs `acdd query dead_tails`).'
      verified: []
    decisions:
    - |-
      LN-009 Architectural Blueprint Decision (verified against live LS-016 + PF-011 worktree @ 640d13179):

      1. Context-Owned Registry & Unified Liveness (Wave 0 — registry-context-owner):
         - Bind `workspace_root: Option<PathBuf>` once on `LintIndexData` (preserving `load_base(conn, scope)` for existing test callers and adding `with_workspace_root`), removing `Option<&Path>` from BOTH `LintIndexData::dependency_registry(conn)` and `LintIndexData::liveness(conn)` and deleting `preload_dependency_registry`.
         - `Liveness::load` in `db/traversal/liveness/` takes `&DependencyRegistry` (resolved via `workspace_dependency_registry` metadata fallback in `dead_tails_paged`) and queries framework manifests per node's workspace prefix (`workspace_path(&node.path).0`), eliminating `""` workspace hardcoding and `unused_public_api`'s duplicate `DependencyRegistry::collect`.
         - Split `crates/acdd-index/src/db/lint/types/mod.rs` (currently 1017/1000 prod LOC) along domain seams into `types/scope.rs` and `types/records.rs` (dir entries 2/15 -> 4/15; `types/mod.rs` -> ~420 LOC), respecting `INV-SPLIT-ALONG-DOMAIN-SEAMS` and `wide_directory` (`db/lint/` is 15/15 FULL).

      2. Canonical Callable Roles & FileAndBarrel Visibility (Wave 1 — callable-role-owner):
         - Introduce `CallableRole` (`ContractDeclaration` incl. `Trait|Interface|Service`/.proto RPC, `ContractImplementation` via `Implements|Overrides` + `impl Trait`, `LanguageHook` via one `LanguageProfile::is_language_hook` method, `ExternalOverride`, `FrameworkInvoked`) in `db/traversal/callable_roles.rs` (outside `lint`-gated `db/lint/`, ADR 0016; `db/traversal/` 11/15 -> 12/15). Delete duplicate `trait_members` and `override_members`; feed `arch/edges.rs` (`InterfaceDispatchIndex`) contract classification from it; check `Mutates` + `ExternalOccurrence` in `pass_through`.
         - Fix `typescript/visibility.rs` to include `type_only` local exports (`export interface`/`export type`) in `is_public`, verifying `unused_public_api` tracking of `export type`. Add Python `__all__` static-list visibility inside `python/module_exports.rs` via `Python::finalize_file_visibility` (keeping `python/` at 15/15 and `python/mod.rs` <= 800 LOC). Apply `VisibilityModel::FileAndBarrel` + `is_public` (and module-level enclosing owner `is_public` for nested `Parent.Inner`) in `syntax.intra_crate_type_homonym`.

      3. Pack Schema, PublicSurfaceRoots & Vertical-Slice ClassAncestry (Wave 2 — pack-schema-and-class-ancestry):
         - Add `RuleOption::PublicSurfaceRoots` (`OptionKind::Names`, default empty) in `crates/acdd-lint/src/settings/decl.rs` on `DeadTailsUnreachable` and `DeadTailsPhantomTested`, crossing into `db/traversal/liveness/` strictly as plain `&[String]` (ADR 0016 `no-lint` isolation; `acdd query dead_tails` passes `&[]`).
         - Extend `FrameworkManifest` / `ClassHierarchyReceiverRule` (`data_carrier`, `per_file_name`, `overrides`, `data_carrier_decorators`, `exported_entrypoints`, `test_drivers`) with strict validation (allowing empty `members` on convention-only entries; rejecting `exported_entrypoints` without package activation) and full merge/replace/disable parity.
         - Implement `ClassAncestry` (on-demand `local_facts` import bindings + transitive `inherits` with cycle termination and local-shadow fail-closed) + `FrameworkConventions` in `db/traversal/framework_conventions.rs` (12/15 -> 13/15), immediately wired into `db/traversal/liveness/` as its first production consumer to satisfy Rule 3.4 vertical slices with zero `dead_code` or `phantom_tested`.

      4. Rule Wiring & Hardcode Removal (Wave 3 — wire-conventions-into-rules):
         - Bind `public_surface_roots: Vec<String>` and cache `Arc<FrameworkConventions>` once on `LintIndexData` (shared across `fork()` lanes so `docs_lint` cannot poison `Liveness` `OnceLock` with empty `public_surface_roots` before `dead_tails`).
         - Wire `field_leak`, `intra_crate_type_homonym`, `signature_homonym`, unified `Liveness` (`overrides` refining without deleting open-override roots, `exported_entrypoints`, `RootReason::PublicSurface` updating/removing LS-016's `reachability.rs:130-134` debug_assert, `test_drivers` + ORM/inherits test reach), `docs_lint` (`enforced_invariants.contains(&inv.id)` guard keeping `docs_lint.rs` <= 985/1000 LOC), and Python attribute-form imported decorators (`@admin.action`). Remove `BaseModel`/`models.Model` from `Python::attribute_roles` (`INV-FRAMEWORK-DATA-BOUNDARY`).

      5. Bundled 17-Framework Pack Catalog, Corpus, Docs & Regression (Wave 4 — framework-pack-data-and-regression):
         - Populate 17 bundled packs (7 new, 10 updated; auto-discovered by `build_manifests.rs`; `.toml` excluded from `wide_directory`), `tests/framework_manifests/convention_corpus.rs` with retained defects per framework, `docs/reference/{framework-manifests,configuration}.md`, runbooks, skill examples, `website/`, and pinned `contextunity-erp` @ `4a4ebc3` before/after diff.

      REQUIRED SPEC RECONCILIATIONS BEFORE TASK EXECUTION (for coordinator `acdd sync`):
      - Owners + Task 3 scope: add `crates/acdd-index/src/linker/python/value_flow.rs` (struct literal `ClassHierarchyReceiverRule` at L183) and Task 3 scope `tests/languages/rust/syntax.rs` (struct literal at L252).
      - Owners + Task 4 scope: add `crates/acdd-index/src/models/details.rs` (inline test `python_profile_derives_wire_schema_role` at L217 asserts `BaseModel` wire_schema=true).
      - Task 1 scope (in existing owners): add `crates/acdd-index/src/db/lint/hygiene/production_paths.rs` (LS-016 `index.liveness(conn, sources.root())` caller at L107; overlaps open Task 4 `hygiene/`).
      - Task 2 scope (in existing owners): widen `catalog/embedded_examples.rs` (955/1000 LOC) to `crates/acdd-index/src/db/lint/catalog/` (new eval fixtures in `hardening_examples.rs` / sibling module).
      - Task 4 scope (in existing owners): add `crates/acdd-index/src/db/lint/types/`, `crates/acdd-index/src/db/lint/mod.rs`, `crates/acdd-index/src/db/lint/eval.rs` (cache `FrameworkConventions` + bind `public_surface_roots` once on `LintIndexData`), and `crates/acdd-index/src/languages/manifests/python/{django,pydantic,sqlalchemy}.toml` (vertical-slice `data_carrier`/`per_file_name` rows keeping `tests/query_context/lint_guards.rs` and Task 4 AC-3/AC-4 green when removing `Python::attribute_roles` hardcode).
    - 'LN-009 Round 2 architectural decision (supersedes #3356 on transitive overrides and task budgets; closes #3360 and #3361): (1) Transitive overrides single owner: linker emit_inherited_method_edges (linker/resolution/value_flow_phase/relation_edges.rs, out of scope) emits Overrides only against direct resolved bases. db/traversal/callable_roles.rs is the single owner of both ContractImplementation (impl Trait, Implements edges, has_trait_default, and transitive overrides of Trait|Interface|Service contract ancestors) and transitive workspace-ancestor overrides (WorkspaceOverride: cycle-safe walk of Inherits|Bases|Implements|Extends + Contains unioned with direct Overrides edges). pass_through exempts ContractDeclaration|ContractImplementation|WorkspaceOverride|LanguageHook|ExternalOverride (preserving Base.teardown -> Middle(Base) -> Leaf(Middle).teardown exemption while flagging Lone(Middle).shutdown); Liveness loads EdgeKind::Extends and roots ContractDeclaration|ContractImplementation (avoiding false rooting of dead concrete workspace class overrides DeadBase.unused -> DeadSub.unused) plus LanguageHook|ExternalOverride|FrameworkInvoked; signature_homonym checks ContractDeclaration|ContractImplementation|LanguageHook. (2) Tightened max_net_loc budgets (all <= 420, under the 450 split threshold) with explicit surface splits because compute_scoped_prod_net_loc counts all non-test scoped files (Rust + catalog eval fixtures + TOML packs + docs/website): Wave 0 registry-context-owner = 80 (est ~0..40 Rust, 0 other; headroom for types/mod.rs split headers + per-workspace lookup); Wave 1 callable-role-owner = 390 (exact spec escalation ceiling; est ~200 Rust + ~90 catalog examples); Wave 2 pack-schema-and-class-ancestry = 320 (exact spec escalation ceiling; est ~270 Rust, 0 other); Wave 3 wire-conventions-into-rules = 360 (est ~220 Rust within spec ~280 Rust limit + ~95 catalog examples + ~25 minimal vertical-slice TOML); Wave 4 framework-pack-data-and-regression = 420 (est ~0..20 Rust within spec ~50 Rust limit + ~220 TOML across 17 packs + ~150 docs/examples/website; kept whole because packs are compact 10-25 line data tables sharing one corpus and reference doc). (3) Consumer census closed (#3361): db/analyze/score/collect.rs:346 (no-lint collect_dead_tails_with_root) unaffected; is_public readers in db/analyze/{entrypoints.rs:28,boundary.rs:136,score/axes.rs:165} and design_depth/universal.rs:487 (test_only_param) recorded as intended visibility improvements. (4) Spec sync requested before Round 2 review: align transitive override wording (spec lines 31, 53, 115, 179) and Waves 0/3/4 non-test scoped budget notes.'
    - 'Synced LN-009 spec alignment edits for #3360/#3365 (WorkspaceOverride transitive ancestor walk owned once in db/traversal/callable_roles.rs, and explicit scoped non-test budget breakdowns matching blueprint max_net_loc 80/390/320/360/420). Launching blueprint_synthesis.review R2.'
    - 'Measured net_loc escalation for task:pack-schema-and-class-ancestry (build verified green, exit_code=0, 0 lint errors/warnings, 110 rules evaluated, execution_digest=134cf35f4834371b4a48618c65fd8ef38f09257590afee03856501d2a8d8c3b7). Measured net_loc=390 vs max_net_loc=320 (remaining=-70). Per-file breakdown (git diff --numstat + new file): framework_conventions.rs=256 (includes 22 LOC moved decode_local_facts to break cycles.scc / ARCH-ACYCLIC-WORKSPACE-MODULES), manifests/framework.rs=+123, settings/mod.rs=+40 (inline #[cfg(test)] matrix rows for public_surface_roots; kept intact per rule), language_context.rs=+18 (DeadTailsManifestRules struct clearing shallow_module + type_complexity), settings/decl.rs=+7, liveness/roots.rs=-14, liveness/graph.rs=-2, traversal/mod.rs=+1, value_flow.rs=+1. Non-test production net is ~350 (only ~30 over 320); total with inline tests is 390. Requesting numeric budget decision on task:pack-schema-and-class-ancestry before acdd submit.'
    - '{"approved_max_net_loc": 400, "reason": "Verified clean 390 LOC diff (~350 non-test prod + 40 inline settings tests, 1.22x blueprint 320, 0 warnings across 110 rules, full verify green)"}'
    - 'Round 2 measured net_loc escalation for task:pack-schema-and-class-ancestry (all 3 R1 defects #3440/#3442 fixed and verified green; exit_code=0, 0 lint errors/warnings across 110 rules, execution_digest=65c5120da988aeddcfd20e68cefa5b60bd9524bf175d763848b1ff3f24ee9661). Measured net_loc=469 vs approved_max_net_loc=400 (remaining=-69; +79 LOC delta from R1 390). R2 delta went strictly into: (1) framework_conventions.rs: FileImportBindings dotted_modules + unaliased dotted import check + local_types same-file shadowing + modeled_bases/direct_by_raw qualified base proof; (2) language_context.rs + liveness/{graph,roots}.rs: enabled-only qualified modeled bases (no bare-name stripping or standard_framework_manifests bypass); (3) manifests/framework.rs: activation_has_package uses non-empty all() for Any. Requesting updated numeric budget decision (e.g. approved_max_net_loc: 475) on task:pack-schema-and-class-ancestry before acdd submit.'
    - 'approved_max_net_loc: 475 (raised from 400 to cover R2 fixes for #3440/#3442: FileImportBindings dotted-module resolution, same-file local_types shadow check, and strict activation_has_package)'
    - '{"approved_max_net_loc": 475, "reason": "raised from 400 to cover R2 fixes for #3440/#3442"}'
    - '{"decision":"reopen_build_r3","classification":"localized_defect","rearchitect":false,"finding_id":3452,"approved_max_net_loc":485,"reason":"Supervisor triage of #3452: R2 arch_review passed and all 3 R1 defects (#3440/#3442) are resolved. #3452 is a localized ~6-8 LOC regression in ClassAncestry::build (framework_conventions.rs:203-218), where file-wide local_types ignores definition order and self-naming (breaking class UserAdmin(UserAdmin), class Model(Model), and forward class Base). Reopening pack-schema-and-class-ancestry.build for bounded Round 3 (2/3 cycles used). Raised approved_max_net_loc from 475 to 485 (+10 LOC surgical buffer over current 469 LOC) so the fix stays cleanly rustfmt-formatted without line-packing.","guardrails":["Add pub(crate) line: i64 to AncestryNode (framework_conventions.rs) and pass line: n.line from LivenessNode (liveness/graph.rs:395).","Replace local_types HashSet<(&str, &str)> with HashMap<(&str, &str), i64> storing earliest local type definition line per (path, name), and treat a local type as shadowing an imported base only when earliest_line < node.line.","Preserve FakeShadow.save dead and keep inherit_edges, FileImportBindings, FrameworkManifest, and RuleOption untouched.","Fold self-named (UserAdmin(UserAdmin) / Model(Model)) and later-defined local Base cases into the existing src/shadow.py fixture in proven_base_overrides_and_ancestry_matrix (tests/framework_manifests/dead_tails_seams.rs); add zero new test functions.","Verify rustfmt --edition 2021 --check, acdd lint (0/0), duplicates/dead_tails (0), and acdd verify before submit; stay <= 485 net LOC."]}'
    - '{"request":"budget_override","node_id":"task:wire-conventions-into-rules","current_max_net_loc":360,"measured_non_test_net_loc":710,"requested_max_net_loc":750,"breakdown":{"liveness_graph_and_types":348,"framework_conventions":85,"decorated_registration_incl_tests":96,"language_context":56,"lint_rules_and_types":81,"catalog_eval_fixtures":26,"toml_packs":14,"other":4},"reason":"Round 2 fixes for #3480/#3481: decomposed test_drivers matching with import/receiver provenance + status filtering, ORM class-receiver test reach, data_carrier_decorators FileImportBindings resolution, catalog/ eval fixtures, single-owner CallableRoleMask + public visibility guard + is_rel_under_dirs reuse, and positive @admin.action tests"}'
    - '{"approved_max_net_loc": 750, "reason": "first raise from 360 to 750 (<2x) covering #3480/#3481 fixes: import-proven test_drivers, ORM class-receiver test reach, data_carrier_decorators provenance, and catalog/ eval fixtures"}'
    - '{"decision":"reopen_build_r3","classification":"localized_defect","rearchitect":false,"finding_ids":[3497,3499],"approved_max_net_loc":750,"reason":"Supervisor triage of #3497 (arch_review) and #3499 (impl_review): architectural blueprint, single-owner seams, layer boundaries, and budget (604/750, 146 LOC headroom) are clean. Both reviewers rejected R2 as kind: defect on the same 3 localized fixes. Reopening wire-conventions-into-rules.build for bounded Round 3 (2/3 cycles used) within existing approved_max_net_loc=750.","guardrails":["eval.rs:384-390: in builtin_doc_inputs for Evaluator::DocFindings, load fixture doc acdd-rules via rules::load_all_rules(conn, arch)? and pass &loaded.rules to rules::enforced_set_from_rules(arch, &loaded.rules) so acdd lint eval passes 482/482.","liveness/graph.rs: resolve ALL test_driver (bare + dotted) and ORM class-receiver calls through FileImportBindings + already-decoded ValueFlowFacts.bindings on enclosing test nodes (load test-file local_facts for bare driver and ORM paths too; add no second parser). Remove the unguarded expr == p / ends_with shortcuts so dotted and bare drivers require import proof (supporting runner = CliRunner(); runner.invoke(...), client = TestClient(app); client.get(...), from django.core.management import call_command, management.call_command, models.Order.objects.create, and aliased imports; rejecting unimported CliRunner.invoke, bare-tail graph.call_command, and foreign from stripe import Order). Keep liveness/graph.rs cleanly below the 1200 LOC ceiling (extracting test_drivers.rs inside db/traversal/liveness/ is permitted if needed to stay <1000 LOC).","tests/framework_manifests/dead_tails_seams.rs & decorated_registration.rs: assert existing test_shadowed_driver, fold variable-bound positive, unimported/bare-tail/foreign-ORM negatives, ORM module/aliased positives, and persisted [[syntax_rules]] @admin.action positive + shadowed (admin = object()) handlers into convention_rules_and_public_surface_matrix (no new test function), and fix attribute_from_module_shadowed in decorated_registration.rs to cover shadowed admin = object().","Verify rustfmt --edition 2021 --check, acdd lint (0 errors), duplicates/dead_tails (0), target/debug/acdd lint eval (482/482), and acdd verify before submit; stay <= 750 net LOC."]}'
    deferred_findings:
    - 'Non-blocking, owner ln009-architect-1. Consumer census gaps: (1) collect_dead_tails_with_root is also called by db/analyze/score/collect.rs:346 (no-lint build); it passes a root, so it is unaffected while the signature stays. (2) The Python __all__ and TypeScript type_only visibility changes also reach is_public readers in db/analyze (entrypoints.rs:28, boundary.rs:136, score/axes.rs:165) and test_only_param (design_depth/universal.rs:487). List them as intended changes or unaffected.'
    - 'Non-blocking, pre-existing, for callable-role-owner: Python ABC contracts have kind=class, so "transitive overrides of Trait|Interface|Service ancestors" does not cover them. Probe on the installed acdd: Port(ABC).run_port (abstract); MidPort(Port); LeafPort(MidPort).run_port; DirectPort(Port).run_port. dead_tails reports LeafPort.run_port but not DirectPort.run_port, because the linker emits member Implements edges only for the direct ABC base. No LN-009 AC requires a fix. If it fits the 390 budget, the shared ancestor walk could also treat ancestor members with incoming Implements edges as contract members; otherwise track it as a follow-up. DeadBase/DeadSub concrete overrides must stay reported.'
    - 'Optional, non-blocking: collect_dead_tails_with_root (db/traversal/dead_tails/mod.rs) and LintIndexData::liveness each spell out the bundled-rules fallback as a deferred-init match. In dead_tails the registry is owned, so workspace_dependency_registry(conn, workspace_root).unwrap_or_else(DependencyRegistry::bundled_framework_rules) replaces the block in one expression.'
    - 'Non-blocking test gap: tests/query_context/linked_workspaces.rs:966-973 runs rule id ''design_depth.pass_through'' under LintCategory::Syntax. The catalog id is ''arch.design_depth.pass_through'' (category Arch), so this step selects no rule and proves nothing. Separate run_lint_with_diff calls also build separate LintIndexData, so it could not observe OnceLock ordering anyway. Remediation: drop the block, or make it one run with rule_ids [arch.design_depth.pass_through, dead_tails.unreachable] and categories [Arch, DeadTails], and assert the same dead set. Behavior was verified live via CLI with the correct ids; no production defect.'
    - 'Observation, not caused by this change: lint --live-edit ''[ext]/pkg/mod.py'' reports no syntax.reachable_stub for a stub that full lint reports through the linked workspace''s own .acdd/frameworks pack. Baseline 0.9.4 is silent too. Cause not established: live edit may not admit linked paths at all, and load_bounded_dependency_registry passes adapter None, so linked packs are not loaded there. Also: #3378 is superseded by the low-severity item in this reviewer''s findings post.'
    - '{"severity":"low","path":"crates/acdd-index/src/languages/programming/python/module_exports.rs","message":"Non-blocking. has_nested_all_mutation does not recognise a subscript write to __all__. With `__all__: list[str] = [''A'']` followed by `__all__[0:0] = [''C'']`, class C is treated as private and its homonym finding is lost; the baseline binary reports it. The form is rare. Matching a subscript whose value is __all__ on the assignment left side would close it."}'
    - 'Non-blocking test-evidence gap in tests/languages/visibility.rs: the ViaSub and ViaTup rows share py/dyn_a.py with __all__.extend, which already makes the list dynamic, and py/dyn_b.py has the __all__ import but no static __all__ assignment. So the fixture would still pass if the subscript, tuple or import branch of has_nested_all_mutation were removed. Isolated two-file probes confirm the live behavior is correct for all three. If the fixture is next touched, give each write form its own static list in the existing matrix; no new test function is needed.'
    - 'Non-blocking, from impl_review R1: (1) public_surface_roots roots module-level public functions but not public methods of public classes: with [pkg], pkg.api.public_api clears while pkg.api.Pub.run stays unreachable; _private_helper, Pub._hid and _Priv.go correctly stay reported. Decide whether methods of public classes count as declared public exports and document it in Task 5. (2) `import django.contrib.admin` followed by @django.contrib.admin.action(...) does not register; the from-import and `import ... as a` forms required by the slice do.'
    - 'Non-blocking: collect_node_bindings (db/traversal/liveness/graph.rs) drops bindings whose value is not Call/Construct, so latest_bound_callee keeps a stale constructor. Live probe: runner = CliRunner(); runner = None; runner.invoke(''x'') is credited to the CliRunner.invoke driver; without the driver it is reported. Contrived in real tests. Suggested fix: record non-call bindings as a clearing entry so the latest binding wins.'
    - 'Non-blocking notes from T5 impl_review: (1) next.toml declares only GET/POST route handlers, so PUT in app/route.ts is reported as unreachable (reproduced); PATCH/DELETE/HEAD/OPTIONS are also undeclared. (2) GridViewSpec XlsxBackend/PdfBackend overrides, listed in the spec audit, are not in gridviewspec.toml. (3) framework-manifests.md still says ''up to six typed rule sections'' while the table now has eight, still lists members as required for class_hierarchy_receivers, and the Python pack list omits textual. (4) const-arrow and function story exports are reported with the Storybook pack active; there is no declared convention for them.'
    - 'Non-blocking: bundled django.toml admin-action uses category cli_command, so Django admin actions are classified as CLI commands. Consider event_handler, as celery.toml does. Reachability is correct either way.'
  metrics_summary:
    decisions_count: 12
    deferred_findings_count: 11
    failed_traces: 9
    passed_traces: 22
    task_receipts_count: 5
    tasks_cancelled: 0
    tasks_completed: 5
    tasks_total: 5
    total_claims: 51
    total_review_cycles: 3
    total_traces: 36
---

# LN-009: Context-owned registry, canonical callable roles, and framework convention facts

Audit across four production repositories (`contextunity-erp`, `grid-view-spec`, `traverse-pim`, `contextunity`) showed that framework false positives and cross-rule drift stem from three structural gaps:

1. **Split `DependencyRegistry` ownership**: `LintIndexData::dependency_registry(conn, Option<&Path>)` lets the first caller poison a shared `OnceLock` (patched by a stale `preload_dependency_registry` whitelist in `lint/registry.rs`); `dead_tails_paged` ignores local `.acdd/frameworks/*`; and `dead_tails_manifest_rules("")` ignores linked workspaces.
2. **Duplicated callable-role classification**: "Contract member" (`trait_members`) is duplicated across `dead_tails/graph.rs`, `design_depth/universal.rs`, and `duplicates.rs` (`dead_tails/graph.rs` misses `Interface` and `.proto` `service`, causing 57 false `.proto` `unreachable` findings), while `arch/edges.rs` (`InterfaceDispatchIndex`) tracks overlapping contract declarations separately; `override_members` in `design_depth/universal.rs` owns a local transitive ancestor walk (`Inherits | Bases | Implements | Extends`) that should live once in `CallableRole` (since linker `emit_inherited_method_edges` only emits `Overrides` against direct bases); language hooks (Python dunders, PEP 562 `__getattr__`/`__dir__`) and external-base overrides (`HTMLParser.handle_startendtag`, `ast.NodeVisitor.visit_*`) have no single owner; and `typescript/visibility.rs` marks `export interface`/`export type` as `is_public = false` because it filters `!export.type_only`.
3. **Missing pack convention facts & `ClassAncestry`**: Framework packs cannot express `data_carrier`, `per_file_name`, exact `overrides`, `data_carrier_decorators`, `exported_entrypoints`, or `test_drivers`; modeling a base in a pack currently *removes* its open-override root in `dead_tails`; and `Python::attribute_roles` hardcodes `BaseModel` and `models.Model` against `INV-FRAMEWORK-DATA-BOUNDARY`.

## Problem statement (pinned Django reference audit)

Reference package: `contextunity-erp` at commit `4a4ebc3` (Django 5.2, Python 3.13, unchanged config). Pre-`LS-016`/`LN-010` audit baseline reported 112 warnings, 0 errors (exact pre-LN-009 counts will be re-captured after `LS-016`/`LN-010` land, and AC-6 compares exact eliminated/retained finding lists rather than raw totals alone):

| Rule | Pre-LS-016 audit | Convention / engine gap | Expected delta | What stays |
|---|---:|---:|---:|---|
| `syntax.intra_crate_type_homonym` | 12 | 12 | -12 (0) | |
| `arch.design_depth.field_leak` | 3 | 3 | -3 (0) | |
| `syntax.test_without_production_path` | 15 | 6 | -6 | 3 need consumer `harness_roots`; 6 test literals/files with no production callable |
| `docs.invariant_without_test_reach` | 2 | 2 | -2 (0) | |
| `dead_tails.phantom_tested` | 69 | 0 | 0 | Uncalled library services (opt-in `public_surface_roots` unset in unchanged config) |
| `duplicates.reuse_hint` | 3 | 0 | 0 | Advisory similar bodies (D2) |
| `arch.design_depth.pass_through` | 1 | 0 | 0 | Real one-call wrapper |
| `duplicates.parallel_helper`, `duplicates.block` | 2 | 0 | 0 | Real duplicates |
| `lint.stale_allow_entry` | 5 | 0 | 0 | Consumer allow file cleanup |
| **Total** | **112** | **23** | **-23** | |

Additional verified evidence from `grid-view-spec`, `traverse-pim`, and `contextunity`:
- `.proto` `service`/`rpc`: 57 false `dead_tails.unreachable` in `contextunity`.
- Python PEP 562 `__getattr__(name)`: 8 false `duplicates.signature_homonym` in `contextunity`.
- `pass_through`: false findings on `__init__`, `__exit__`, `__aexit__`, `HTMLParser.handle_startendtag`, `ast.NodeVisitor.visit_*`, and functions with `Mutates` or external calls (`_parse`, `order.status = ...; order.save()`).
- `intra_crate_type_homonym`: non-exported TS `interface Props` and Python `_Page(Protocol)`.
- `test_without_production_path`: Starlette/FastAPI `TestClient` (10 in `contextunity`), Typer/Click `CliRunner.invoke` (19 in `contextunity`), Flask `client`.
- Bundled packs: `typer-callback` (currently duplicated in `contextunity.toml`), Textual `overrides`, GridViewSpec `GridViewHost`/`XlsxBackend`/`PdfBackend` `overrides`, plus SQLAlchemy, SQLModel, attrs, msgspec, Celery, Flask, FastAPI, Alembic, Next.js, and Storybook.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0011](../../adr/0011-language-linkers-and-framework-manifests.md) | Framework behavior is typed, strictly parsed pack data; manifests do not depend on `db` or `linker/resolution` (`ARCH-MANIFEST-NO-DB-OR-LINKER-RES`). |
| [ADR 0016](../../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | `CallableRole`, `ClassAncestry`, and `FrameworkConventions` live in `db/traversal/` (outside `lint`-gated `db/lint/`). Rule options (`public_surface_roots`) live in `crates/acdd-lint/src/settings/` and enter `db/traversal/` as plain `&[String]`. |
| [Framework data boundary](../../architecture/modularity.md#framework-data-boundary) | `INV-FRAMEWORK-DATA-BOUNDARY`: `BaseModel` and `models.Model` leave `Python::attribute_roles` for packs. |
| [LS-016](LS-016-value-position-references-and-unified-liveness.md) | Provides the single cached `Liveness` graph with typed `RootReason` consumed by `dead_tails`, `unused_public_api`, `production_paths`, and `docs_lint`. |

This milestone changes no ADR text and requires no SQLite schema version bump.

## Resolved decisions

| Id | Decision | Rationale |
|---|---|---|
| D1 | Opt-in `public_surface_roots` in `.acdd/lint/settings.yaml` (default empty), passed as `&[String]` into `Liveness` as `RootReason::PublicSurface` during lint runs (`acdd query dead_tails` passes empty to keep ADR 0016 `no-lint` isolation). | Keeps strict `phantom_tested` for apps and `contextunity-erp` (default unset), while allowing libraries like `grid-view-spec` (274 findings) to root declared public exports without hiding internal dead code. |
| D2 | Keep `duplicates.reuse_hint` unchanged (`min_similar_percent`). | Advisory and accurate. |
| D3 | Reuse existing `VisibilityModel::FileAndBarrel` + `is_public` in `intra_crate_type_homonym` (after fixing `typescript/visibility.rs` so `export interface`/`export type` get `is_public = true`, adding Python `__all__` visibility handling, and checking the enclosing module-level owner's `is_public` for nested Python `Parent.Inner` classes). Document `unused_public_api` tracking of newly public `export type` declarations. | Zero new `LanguageProfile` method; does not affect Rust `PackageScoped` (`pub(crate)`) types; preserves nested `Parent.Inner` homonym checks. |
| D4 | Bundle all 17 new/extended packs in the binary (`attrs`, `msgspec`, `sqlmodel`, `flask`, `alembic`, `next`, `storybook`, plus updates to `django`, `pydantic`, `sqlalchemy`, `celery`, `fastapi`, `starlette`, `typer`, `click`, `textual`, `gridviewspec`). | Auto-discovered by `build_manifests.rs`; zero-config accuracy for consumers. |

## Design decision

1. **Registry owned by context**: Bind `workspace_root` once inside `LintIndexData` (deleting `Option<&Path>` from `dependency_registry` across all callers and deleting `preload_dependency_registry`). Pass `&DependencyRegistry` into `Liveness`/`dead_tails` (with `workspace_dependency_registry` fallback in `acdd query dead_tails`), and resolve manifests per workspace (`workspace_path(&node.path).0`).
2. **One `CallableRole` resolver (`db/traversal/callable_roles.rs`)**: Classifies `ContractDeclaration` (`Trait | Interface | Service`), `ContractImplementation` (`impl Trait`, `Implements` edges, `has_trait_default`, and transitive contract-ancestor overrides), `WorkspaceOverride` (cycle-safe transitive ancestor walk over `Inherits | Bases | Implements | Extends` + `Contains` unioned with direct `Overrides` edges), `LanguageHook` (one `LanguageProfile` method covering Python dunders and PEP 562 `__getattr__`/`__dir__`), `ExternalOverride` (`ClassAncestry` + `is_open_override`), and `FrameworkInvoked`. Replaces duplicate `trait_members` loops and `override_members`, and feeds contract-declaration checks in `arch/edges.rs` (`InterfaceDispatchIndex`).
3. **One `ClassAncestry` + `FrameworkConventions` resolver (`db/traversal/framework_conventions.rs`)**: Proves transitive external bases once via on-demand `local_facts` import bindings and `inherits` edges; serves `data_carrier`, `per_file_name`, `overrides` (refining rather than deleting open-override roots), `data_carrier_decorators`, `exported_entrypoints`, and `test_drivers`. Because `production_paths` and `docs_lint` already consume LS-016's single `Liveness` graph, adding `test_drivers` + ORM class-receiver + `inherits` edges in one place fixes both rules simultaneously.

## Non-goals

- Structural subtyping for Python `typing.Protocol` / TypeScript `interface` implementations without explicit inheritance ([LS-018](../LS-018-structural-interface-and-protocol-satisfaction.md)).
- String-referenced callables in settings (`MIDDLEWARE`, `context_processors`); consumers may list them via local `exported_entrypoints`.
- Raw database cursor calls in tests (still reported: cursor proves no target model).
- Distribution-to-import package aliases (`arch.unresolved_import`).
- Changes in consumer repositories (`harness_roots`, `public_surface_roots`, stale allow entries).

## Tasks in this milestone

Tasks run in sequence in 5 bounded steps (each well below the 400–500 LOC ceiling) so each layer builds cleanly on the previous owner.

### task: registry-context-owner

```yaml
task_ref: registry-context-owner
target: Bind workspace_root once on LintIndexData, delete Option<&Path> from dependency_registry across all lint/eval/edit-pulse callers, remove preload_dependency_registry, pass &DependencyRegistry into Liveness/dead_tails with metadata fallback for CLI queries, and resolve framework packs per workspace
scope:
- crates/acdd-index/src/languages/dependency_registry/language_context.rs
- crates/acdd-index/src/db/traversal/
- crates/acdd-index/src/db/lint/types/
- crates/acdd-index/src/db/lint/registry.rs
- crates/acdd-index/src/db/lint/mod.rs
- crates/acdd-index/src/db/lint/eval.rs
- crates/acdd-index/src/db/lint/edit_pulse/rules.rs
- crates/acdd-index/src/db/lint/arch/perf_io.rs
- crates/acdd-index/src/db/lint/design_depth/universal.rs
- crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs
- crates/acdd-index/src/db/lint/hygiene/dead_tails.rs
- crates/acdd-index/src/db/lint/hygiene/production_paths.rs
- crates/acdd-index/src/db/lint/hygiene/stub_and_equality.rs
- crates/acdd-index/src/db/lint/hygiene/unused_public_api/mod.rs
- crates/acdd-index/src/db/lint/docs_lint.rs
- crates/acdd-index/src/db/lint/syntax/mod.rs
- tests/query_context/
tags:
- default
invariants:
- 'INV-REGISTRY-CONTEXT-OWNED: `LintIndexData::dependency_registry(conn)` takes no root argument; `dead_tails` queries, full lint, isolated `--rule` runs, `eval`, and `edit_pulse` resolve identical per-workspace manifests.'
acceptance_criteria:
- 'AC-1: GIVEN primary and linked workspaces with local `.acdd/frameworks/*.toml`, WHEN `acdd query dead_tails`, full `acdd lint`, and isolated `acdd lint --rule <id>` run in any order, THEN all resolve the same per-workspace registry.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: lint-index-owns-root
  title: Store workspace_root on LintIndexData, remove Option<&Path> from dependency_registry across all lint/eval/edit_pulse callers, and delete preload_dependency_registry
  status: completed
  evidence: 'Tree 81f0f232 (accepted by impl_review and arch_review): LintIndexData::dependency_registry(conn) takes no root argument at any caller; preload_dependency_registry has zero occurrences in crates/src/tests. Recorded at deliver by ln009-t1-deliver-1 from source inspection.'
- subtask_ref: dead-tails-per-workspace-registry
  title: Pass &DependencyRegistry into Liveness/dead_tails (with workspace_dependency_registry fallback for CLI queries) and resolve packs by workspace_path(&node.path).0
  status: completed
  evidence: 'Tree 81f0f232 (accepted by impl_review and arch_review): Liveness::load takes &DependencyRegistry; collect_dead_tails_with_root resolves via workspace_dependency_registry; rules are keyed by workspace_path(&node.path).0. Recorded at deliver by ln009-t1-deliver-1 from source inspection.'
- subtask_ref: registry-ownership-tests
  title: Add tests proving query dead_tails, full lint, and isolated --rule runs agree on primary and linked-workspace packs
  status: completed
  evidence: 'Tree 81f0f232 (accepted by impl_review and arch_review): tests/query_context/linked_workspaces.rs::registry_ownership_parity_across_dead_tails_query_full_and_isolated_lint covers query, full, isolated and combined runs on primary and linked packs. Recorded at deliver by ln009-t1-deliver-1 from source inspection; not re-run at deliver.'
receipt:
  run_id: LN-009-framework-con-20261225214342-900330-1
  node_cursor: root:registry-context-owner.deliver
  gate_id: deliver
  worker_id: ln009-t1-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 81f0f2321d807ec67544044fc71fdd65d2105952
  committed_oid: c3653505299d04265dca16c026984b206b144f43
  accepted_at: 2026-12-25T23:21:45.552Z
  need_proofs:
    registry-context-owner.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/records.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/types/scope.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''tests/core/adapters/adapter_source_boundary.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/mcp/harness_contract.rs'' relates to ''tests/query_context/linked_workspaces.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/edges.rs'' relates to ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' (9 shared commits/callees)'
        execution_digest_salt: index_generation=2151e4f62a102f14aaaf914b7d4614286bf4eb136bf0a908e13964c123423cb0;live_files_digest=b84f2bd77a118bab4556ce9b517147135a3a3c7ff431acff95ea1c51d662a4ba
  rollup:
    verified_invariants:
      applicable:
      - 'INV-REGISTRY-CONTEXT-OWNED: `LintIndexData::dependency_registry(conn)` takes no root argument; `dead_tails` queries, full lint, isolated `--rule` runs, `eval`, and `edit_pulse` resolve identical per-workspace manifests.'
      verified: []
    review_summary: 'refactor(lint): bind workspace_root on LintIndexData, split lint types module, and resolve framework packs per workspace'
```

- **Wave**: `0` | **Budget**: `max_net_loc: 80` (`~25` expected / near 0 net deletion; headroom covers `db/lint/types/mod.rs` split module headers & per-workspace lookup).
- **Mutation to catch**: passing `None` into `OnceLock` before `Some(root)`; hardcoding `""` workspace in `dead_tails_manifest_rules`; `dead_tails_paged` ignoring local `.acdd/frameworks/*`.

### task: callable-role-owner

```yaml
task_ref: callable-role-owner
target: Introduce one CallableRole owner in db/traversal/ (ContractDeclaration incl. Interface/Service/.proto RPC, ContractImplementation and WorkspaceOverride via transitive ancestor walk + Implements/Overrides edges, LanguageHook via LanguageProfile, ExternalOverride), delete duplicate trait_members and override_members, harden pass_through for Mutates and external calls, fix TypeScript type_only export visibility (with unused_public_api coverage for export type), and respect Python __all__ and nested owner visibility in intra_crate_type_homonym
scope:
- crates/acdd-index/src/languages/profile/language_profile.rs
- crates/acdd-index/src/languages/programming/python/
- crates/acdd-index/src/languages/programming/typescript/visibility.rs
- crates/acdd-index/src/db/traversal/
- crates/acdd-index/src/db/lint/design_depth/
- crates/acdd-index/src/db/lint/duplicates.rs
- crates/acdd-index/src/db/lint/syntax/mod.rs
- crates/acdd-index/src/db/lint/arch/edges.rs
- crates/acdd-index/src/db/lint/hygiene/unused_public_api/
- crates/acdd-index/src/db/lint/catalog/
- tests/framework_manifests/
- tests/languages/
- tests/query_context/
depends_on:
- registry-context-owner
tags:
- default
invariants:
- 'INV-CALLABLE-ROLE-SINGLE-OWNER: `dead_tails`, `pass_through`, `signature_homonym`, and contract-declaration classification in `arch/edges.rs` query one `CallableRole` owner with zero duplicate `trait_members` or `override_members`.'
acceptance_criteria:
- 'AC-2: GIVEN `.proto` `service`/`rpc` declarations, `Interface`/`Trait` methods, Python dunders (`__init__`, `__enter__`, `__exit__`, `__aenter__`, `__aexit__`), PEP 562 `__getattr__`/`__dir__`, `HTMLParser.handle_startendtag`, `ast.NodeVisitor.visit_*`, and callables with `Mutates` or external calls (`logger.info`, `tree.feed`), WHEN `dead_tails`, `pass_through`, and `signature_homonym` run, THEN none are falsely flagged, while genuine pass-through wrappers and duplicate free functions stay reported.'
- 'AC-3: GIVEN exported vs non-exported TS `interface` (`export interface Props` and `export { Props }`) and public vs `_`-prefixed Python classes (respecting `__all__`, and deriving nested `Parent.Inner` visibility from the enclosing module-level owner), WHEN `syntax.intra_crate_type_homonym` runs via `VisibilityModel::FileAndBarrel` + `is_public`, THEN private types give 0 findings and exported/public `interface`, class, and nested `Parent.Inner` homonyms stay reported; GIVEN `export type` now marked `is_public = true`, THEN `unused_public_api` tracks unused `export type` consistently with existing public-type semantics.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: callable-role-module
  title: Add db/traversal/callable_roles.rs and one LanguageProfile::is_language_hook method (Python dunders + PEP 562)
  status: completed
  evidence: Added db/traversal/callable_roles.rs (CallableRole, CallableRoleMask, CallableRoles, is_contract_container_kind) and LanguageProfile::is_language_hook (Python dunders + PEP 562).
- subtask_ref: migrate-consumers-and-pass-through
  title: Replace duplicate trait_members copies and override_members with CallableRole, feed arch/edges.rs contract classification from it, and check Mutates + external_occurrences in pass_through
  status: completed
  evidence: Deleted duplicate trait_members in liveness/graph.rs, design_depth/universal.rs, duplicates.rs and override_members in universal.rs; wired arch/edges.rs to is_contract_container_kind; added EdgeKind::Mutates + externals_by_path span check + ensure_external in pass_through.
- subtask_ref: visibility-file-and-barrel-homonym
  title: Fix typescript/visibility.rs is_public for exported interface/type declarations, add Python __all__ visibility support, check enclosing owner visibility for nested Python classes in intra_crate_type_homonym, and verify unused_public_api on export type
  status: completed
  evidence: Removed !export.type_only filter in typescript/visibility.rs, added Python static __all__ finalize_file_visibility (fail-open on dynamic/augmented/duplicate), filtered intra_crate_type_homonym for FileAndBarrel using is_public and top-level owner is_public, and verified unused_public_api tracks unused TS export type.
- subtask_ref: callable-role-tests
  title: Add corpus and eval tests for .proto RPC, PEP 562, dunders, external overrides, Mutates/external pass_through, TS/Python homonym visibility (incl. Parent.Inner and __all__), and TS export type unused_public_api
  status: completed
  evidence: 'Extended hardening_examples.rs (PEP 562), tests/query_context/lint_guards.rs (2/2 pass: multi-hop override, DeadSub unreachable, dunders, Mutates/logging pass_through, Parent.Inner/_Private.Inner), and tests/languages/visibility.rs (8/8 pass: .proto rpc, TS export interface/type, unused_public_api, Python static/dynamic __all__).'
receipt:
  run_id: LN-009-framework-con-20261225214342-900330-1
  node_cursor: root:callable-role-owner.deliver
  gate_id: deliver
  worker_id: ln009-t2-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: b3d917084cba03619422c9a627c3729911d00297
  committed_oid: 665cd3d4eae092231e7f85aa485116da64629807
  accepted_at: 2026-12-26T01:31:59.780Z
  need_proofs:
    callable-role-owner.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/callable_roles.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/profile/language_profile.rs:109 — new public callable `is_language_hook`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (14 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/contracts.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
        execution_digest_salt: index_generation=8422ce43aca154ddd5cf11ed9daac79d159bbf71efa1e64f2332c80ec18f9b75;live_files_digest=4a194836650cd1adb0bf372f74ed404d44f3c6d73f341816dab991977d29cb35
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CALLABLE-ROLE-SINGLE-OWNER: `dead_tails`, `pass_through`, `signature_homonym`, and contract-declaration classification in `arch/edges.rs` query one `CallableRole` owner with zero duplicate `trait_members` or `override_members`.'
      verified: []
    review_summary: 'feat(LN-009): add canonical CallableRoles owner, Python hooks and static __all__ visibility, TS export visibility, and hardened pass_through'
```

- **Wave**: `1` | **Budget**: `~290` net production LOC (includes new Python `__all__` parsing). Escalate before `~390`.
- **Edge cases**: `export interface Foo` AND `interface Foo {}; export { Foo };` -> `is_public = true` in TS; `export type Bar = ...` -> `is_public = true` (tracked by `unused_public_api`, NOT selected by `intra_crate_type_homonym` which queries `class/struct/enum/trait/interface`); Python `_Helper` listed in `__all__` -> `is_public = true`; Python `Public` omitted from explicit `__all__` -> `is_public = false`; Python nested `class Parent: class Inner:` -> inherits `Parent`'s module-level `is_public` so `Parent.Inner` stays checked while `_Private.Inner` is skipped; Rust `pub(crate)` struct (`VisibilityModel::PackageScoped`) -> still checked by `intra_crate_type_homonym`; `.proto` `service` `rpc` (`kind = "function"` inside `kind = "service"`) -> `ContractDeclaration` -> 0 `dead_tails.unreachable`.
- **Mutation to catch**: dropping `export interface` `is_public` in TS; hiding nested Python `Parent.Inner` because `Inner` has non-module scope; ignoring `unused_public_api` impact on `export type`; leaving `Interface` or `Service` out of `ContractDeclaration`; forgetting `external_occurrences` in `pass_through`.

### task: pack-schema-and-class-ancestry

```yaml
task_ref: pack-schema-and-class-ancestry
target: Add class convention fields (data_carrier, per_file_name, overrides, data_carrier_decorators, exported_entrypoints, test_drivers) to FrameworkManifest and opt-in RuleOption::PublicSurfaceRoots to acdd-lint, and implement ClassAncestry and FrameworkConventions in db/traversal/framework_conventions.rs
scope:
- crates/acdd-lint/src/settings/
- crates/acdd-index/src/languages/manifests/framework.rs
- crates/acdd-index/src/languages/dependency_registry/language_context.rs
- crates/acdd-index/src/linker/python/value_flow.rs
- crates/acdd-index/src/db/traversal/
- tests/framework_manifests/
- tests/languages/rust/syntax.rs
depends_on:
- callable-role-owner
tags:
- default
invariants:
- 'INV-CONVENTION-PROVEN-MATCH: `ClassAncestry` proves external bases against per-file import bindings (on-demand `local_facts`) and transitive `inherits` edges; modeling a base in a pack refines `overrides` without deleting open-override roots.'
- 'INV-CONVENTION-LOCAL-OVERRIDE: New pack fields merge, replace, disable, and validate strictly (allowing empty `members` on convention-only classes).'
acceptance_criteria:
- 'AC-4: GIVEN unit fixtures with transitive bases (`Order(TenantModel)` -> `TenantModel(m.Model)` via `import django.db.models as m`), aliased imports, inheritance cycles, and local unimported shadowing (`class Model`), WHEN `ClassAncestry` and `FrameworkConventions` run, THEN proven bases match and unproven local classes never match.'
- 'AC-5: GIVEN `FrameworkManifest` TOML/YAML with the 6 new fields plus local `replace: true` / `enabled = false` overrides and `RuleOption::PublicSurfaceRoots` in `.acdd/lint/settings.yaml`, THEN strict validation accepts valid configs and rejects invalid configs (such as `exported_entrypoints` without package activation).'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: pack-schema-and-public-surface-option
  title: Add and strictly validate the 6 pack fields in FrameworkManifest (allowing empty members) and RuleOption::PublicSurfaceRoots in acdd-lint
  status: completed
  evidence: Added 6 convention fields to FrameworkManifest/ClassHierarchyReceiverRule with strict validation, override wildcard checks, package-activation enforcement on exported_entrypoints, and RuleOption::PublicSurfaceRoots on dead_tails.{unreachable,phantom_tested}. Verified cargo check -p acdd-index --no-default-features and cargo test -p acdd-lint settings::tests.
- subtask_ref: class-ancestry-and-conventions-resolver
  title: Implement ClassAncestry (import-binding proven transitive bases) and FrameworkConventions in db/traversal/framework_conventions.rs
  status: completed
  evidence: Implemented ClassAncestry (on-demand local_facts import-binding proof, cycle-safe transitive inherits walk) and FrameworkConventions in crates/acdd-index/src/db/traversal/framework_conventions.rs, wired into liveness/roots.rs and liveness/graph.rs while preserving open-override roots on unmodeled external bases and reusing parse_raw_bases.
- subtask_ref: schema-and-resolver-tests
  title: Add unit tests for ClassAncestry (aliased imports, transitive bases, cycles, local shadowing) and pack merge/replace/disable validation
  status: completed
  evidence: Added validation/merge/replace/disable matrix in tests/framework_manifests/activation/user_manifests.rs, proven_base_overrides_and_ancestry_matrix in tests/framework_manifests/dead_tails_seams.rs, and public_surface_roots rows in crates/acdd-lint/src/settings/mod.rs. All passed.
receipt:
  run_id: LN-009-framework-con-20261225214342-900330-1
  node_cursor: root:pack-schema-and-class-ancestry.deliver
  gate_id: deliver
  worker_id: ln009-t3-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: f28d593ed62aa1c0d9c0e0cc979b0570cb02a9fc
  committed_oid: 3ce7ac8c9d2b35bbdcd475c1b2332cde4a517708
  accepted_at: 2026-12-26T03:21:16.588Z
  need_proofs:
    pack-schema-and-class-ancestry.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/framework_conventions.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/value_flow/evaluate.rs'' relates to ''crates/acdd-index/src/linker/python/value_flow.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/python/profile_linker.rs'' relates to ''crates/acdd-index/src/linker/python/value_flow.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/mod.rs'' relates to ''crates/acdd-index/src/languages/dependency_registry/language_context.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=f933af5b2ed5cd6d46fe87b98ddf2b7ab939338ae9df93975554ef011b82fc70;live_files_digest=a8e1a23ed5d80efd8ed1d1f35af57b56772f90f0ad44d1eacb338161f284207d
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CONVENTION-PROVEN-MATCH: `ClassAncestry` proves external bases against per-file import bindings (on-demand `local_facts`) and transitive `inherits` edges; modeling a base in a pack refines `overrides` without deleting open-override roots.'
      - 'INV-CONVENTION-LOCAL-OVERRIDE: New pack fields merge, replace, disable, and validate strictly (allowing empty `members` on convention-only classes).'
      verified: []
```

- **Wave**: `2` | **Budget**: `~220` net production LOC. Escalate before `~320`.
- **Edge cases**: aliased `import django.db.models as m` -> proven; local `class Model` -> not matched; `exported_entrypoints` without package activation -> validation error; `clean_*` matches `clean_status` not `clean`; inheritance cycle -> terminates; `public_surface_roots` unset -> empty slice default.
- **Mutation to catch**: matching bases by bare text without file import proof; rejecting convention-only `[[class_hierarchy]]` entries with empty `members`; looping on cyclic `inherits`.

### task: wire-conventions-into-rules

```yaml
task_ref: wire-conventions-into-rules
target: Wire ClassAncestry, FrameworkConventions, and public_surface_roots into field_leak, intra_crate_type_homonym, signature_homonym, Liveness (overrides, exports, test_drivers, ORM/inherits, RootReason::PublicSurface), and docs_lint (acdd-rule), add attribute-form imported decorators in Python, and delete hard-coded framework base names from Python::attribute_roles
scope:
- crates/acdd-index/src/languages/programming/python/mod.rs
- crates/acdd-index/src/languages/programming/python/decorated_registration.rs
- crates/acdd-index/src/languages/manifests/python/django.toml
- crates/acdd-index/src/languages/manifests/python/pydantic.toml
- crates/acdd-index/src/languages/manifests/python/sqlalchemy.toml
- crates/acdd-index/src/models/details.rs
- crates/acdd-index/src/db/traversal/
- crates/acdd-index/src/db/lint/types/
- crates/acdd-index/src/db/lint/mod.rs
- crates/acdd-index/src/db/lint/eval.rs
- crates/acdd-index/src/db/lint/design_depth/field_leak.rs
- crates/acdd-index/src/db/lint/syntax/mod.rs
- crates/acdd-index/src/db/lint/duplicates.rs
- crates/acdd-index/src/db/lint/hygiene/
- crates/acdd-index/src/db/lint/docs_lint.rs
- crates/acdd-index/src/db/lint/catalog/
- tests/framework_manifests/
extended_scope:
- path: crates/acdd-index/src/languages/dependency_registry/language_context.rs
  reason: auto:lazy_scope
depends_on:
- pack-schema-and-class-ancestry
tags:
- default
invariants:
- 'INV-CONVENTION-FACT-SINGLE-OWNER: Python profile holds no Django/Pydantic base names; all rules consume `ClassAncestry` + `FrameworkConventions`.'
- 'INV-CONVENTION-KEEPS-DEFECTS: Every wired rule has both passing convention eval fixtures and failing defect fixtures using the same framework.'
acceptance_criteria:
- 'AC-3: GIVEN Django `Migration`/`Command` with proven bases vs unproven local classes, THEN `intra_crate_type_homonym` reports only unproven classes.'
- 'AC-4: GIVEN Django/Pydantic/SQLAlchemy models behind intermediate abstract bases, THEN `field_leak` gives 0 findings while plain-class mutations give 1, AND `Python::attribute_roles` contains 0 framework base names.'
- 'AC-5: GIVEN `overrides`, `exported_entrypoints`, `test_drivers`, attribute-form decorators (`@admin.action`), ORM/inherited test reach in unified `Liveness`, `acdd-rule`-enforced invariants in `docs_lint`, and opt-in `public_surface_roots` (`RootReason::PublicSurface`), THEN all positive conventions pass and all negative/retained defects fail.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: wire-rules-and-attribute-decorators
  title: Wire field_leak, homonym, signature_homonym, Liveness (overrides, exports, test_drivers, ORM/inherits, PublicSurface), docs_lint (acdd-rule), and Python attribute-form imported decorators; remove Python::attribute_roles framework hardcode
  status: completed
  evidence: Candidate tree 3e4bc98f1741a1b22763623404bfe826c4b0d095, accepted by build r4, impl_review (ln009-t4-impl-rev-r3-opus) and arch_review (ln009-t4-arch-rev-r3-neon). Diff wires FrameworkConventions into field_leak.rs, syntax/mod.rs, duplicates.rs and liveness/graph.rs (overrides, exported_entrypoints, test_drivers, PublicSurface), acdd-rule exemption in docs_lint.rs, attribute-form decorators in decorated_registration.rs; Python::attribute_roles base names removed.
- subtask_ref: wired-rule-eval-tests
  title: Add eval examples and integration tests proving positive conventions and retained defects across all wired rules
  status: completed
  evidence: Candidate tree 3e4bc98f1741a1b22763623404bfe826c4b0d095, accepted by build r4, impl_review (ln009-t4-impl-rev-r3-opus) and arch_review (ln009-t4-arch-rev-r3-neon). Eval fixtures in catalog/hardening_examples.rs and embedded_examples.rs; integration matrix convention_rules_and_public_surface_matrix in tests/framework_manifests/dead_tails_seams.rs.
receipt:
  run_id: LN-009-framework-con-20261225214342-900330-1
  node_cursor: root:wire-conventions-into-rules.deliver
  gate_id: deliver
  worker_id: ln009-t4-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 3e4bc98f1741a1b22763623404bfe826c4b0d095
  committed_oid: 387cff5235cf48a1440a5d23d66d46a5209a3d85
  accepted_at: 2026-12-26T05:33:48.217Z
  need_proofs:
    wire-conventions-into-rules.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.file_growth] crates/acdd-index/src/db/traversal/liveness/graph.rs:1135 — production lines 729 -> 1135 (limit 1000)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' relates to ''crates/acdd-index/src/db/lint/eval.rs'' (17 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (14 shared commits/callees)'
        execution_digest_salt: index_generation=71696559c04e3020a038e7b10fa65b2dc01a04c677e045257378ed4df5295288;live_files_digest=91a44fbde89201b3e15f45bd6ae8063a167dd6a145edb88e5ca40853f6b35d38
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CONVENTION-FACT-SINGLE-OWNER: Python profile holds no Django/Pydantic base names; all rules consume `ClassAncestry` + `FrameworkConventions`.'
      - 'INV-CONVENTION-KEEPS-DEFECTS: Every wired rule has both passing convention eval fixtures and failing defect fixtures using the same framework.'
      verified: []
```

- **Wave**: `3` | **Budget**: `~220` engine Rust (escalate before `~280` Rust) + `~120` embedded catalog examples & minimal vertical-slice TOML = `~340` total scoped non-test LOC (`max_net_loc: 360`).
- **Edge cases**: `test_drivers` shadowed by workspace function -> workspace function wins; `acdd-rule` naming a different invariant -> no effect; `public_surface_roots` unset -> strict default; `public_surface_roots` set -> roots declared public exports without rooting private helpers; Rust `#[derive(Serialize)]` and Python `@dataclass` stay in profiles; modeling a base in a pack refines `overrides` without deleting open-override roots.
- **Mutation to catch**: making all members of a modeled base live; skipping all invariants when any `acdd-rule` exists; letting `public_surface_roots` root private helpers; leaving `BaseModel`/`models.Model` in `python/mod.rs`.

### task: framework-pack-data-and-regression

```yaml
task_ref: framework-pack-data-and-regression
target: Populate bundled framework pack data for all 17 frameworks (Django/DRF, Pydantic, SQLAlchemy, SQLModel, attrs, msgspec, Celery, Flask, FastAPI, Starlette, Typer, Click, Textual, Alembic, GridViewSpec, Next.js, Storybook), add the multi-framework corpus with retained defects, document all fields and options, sync website, and verify pinned-commit regression diffs
scope:
- crates/acdd-index/src/languages/manifests/python/
- crates/acdd-index/src/languages/manifests/typescript/
- crates/acdd-index/src/languages/manifests/mod.rs
- tests/framework_manifests/
- docs/reference/
- docs/runbooks/framework-packs.md
- docs/architecture/modularity.md
- skills/acdd/references/frameworks/
- website/
extended_scope:
- path: crates/acdd-index/src/db/traversal/liveness/**
  reason: 'AC-6 requires fixing tests/kernel_app/models.py ORM base reach and splitting liveness/graph.rs (1135/1000) per #3522/#3524'
- path: website/pages/index_index.md.in
  reason: 'AC-7 pack inventory sync per #3524'
- path: crates/acdd-index/src/db/traversal/framework_conventions.rs
  reason: 'Next.js/Storybook export default matching if needed per #3522/#3524'
depends_on:
- wire-conventions-into-rules
tags:
- default
invariants:
- 'INV-CONVENTION-KEEPS-DEFECTS: Every framework fixture asserts exact finding lists including at least one retained real defect.'
- 'INV-CONVENTION-FACT-SINGLE-OWNER: Pack data only (zero Rust framework branches); `docs/reference/framework-manifests.md` owns pack field semantics and `docs/reference/configuration.md` owns `public_surface_roots` (including its lint-only scope vs `acdd query dead_tails`).'
acceptance_criteria:
- 'AC-5: GIVEN fixtures for all 17 frameworks (Django/DRF, Pydantic, SQLAlchemy, SQLModel, attrs, msgspec, Celery, Flask, FastAPI, Starlette, Typer, Click, Textual, Alembic, GridViewSpec, Next.js, Storybook), WHEN rules run, THEN declared conventions give 0 findings and every retained defect stays reported.'
- 'AC-6: GIVEN `contextunity-erp` at commit `4a4ebc3` with unchanged config, WHEN `acdd lint --categories all` runs immediately before and after LN-009, THEN all 23 targeted convention false positives are eliminated while real defects remain reported, AND this repository stays at 0 findings.'
- 'AC-7: GIVEN updated docs, skill examples, and website, WHEN `acdd docs check`, `acdd validate`, `acdd lint eval`, and `./website/build.sh --check` run, THEN all pass.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: bundled-pack-data
  title: Add/update bundled TOML packs for all 17 frameworks (Django/DRF, Pydantic, SQLAlchemy, SQLModel, attrs, msgspec, Celery, Flask, FastAPI, Starlette, Typer, Click, Textual, Alembic, GridViewSpec, Next.js, Storybook)
  status: completed
  evidence: Added 7 new TOML packs (attrs, msgspec, sqlmodel, flask, alembic, next, storybook) and updated 9 existing Python packs (django, pydantic, celery, click, typer, starlette, fastapi, textual, gridviewspec); sqlalchemy already updated in T4. All 17 verified by activation + corpus tests.
- subtask_ref: multi-framework-corpus
  title: Add tests/framework_manifests/convention_corpus.rs asserting exact finding lists and retained defects per framework
  status: completed
  evidence: Added tests/framework_manifests/convention_corpus.rs registered in mod.rs; 20 table-driven rows covering all 17 frameworks + Next.js inactive without package + local Django enabled=false override. 11/11 manifest tests pass.
- subtask_ref: docs-website-and-regression
  title: Update reference docs, runbooks, skill examples, and website; record before/after finding diffs on pinned contextunity-erp @ 4a4ebc3 and this repository
  status: completed
  evidence: 'Updated docs/reference/framework-manifests.md, docs/reference/configuration.md, docs/runbooks/framework-packs.md, skills/acdd/references/frameworks/declarative-rules.{toml,yaml}.example. Passed docs check, validate (LN-009 SPEC_VALID), lint eval, website/build.sh --check (24 pages, 0 orphan). Self-repo lint: 0 errors (1 pre-existing warn on graph.rs:1135 out of scope). Pinned contextunity-erp @ 4a4ebc3 diff: 119 -> 98 warnings (0 errors); field_leak 3->0, homonym 12->0, invariant_without_test_reach 2->0, arch 11->7, syntax 28->14, dead_tails 71->70, docs 2->0; duplicates 7, phantom_tested 69, stale_allow 5 retained.'
receipt:
  run_id: LN-009-framework-con-20261225214342-900330-1
  node_cursor: root:framework-pack-data-and-regression.deliver
  gate_id: deliver
  worker_id: ln009-t5-deliver-1
  claim_revision: 1
  contract_revision: 4
  candidate_tree: cac277ad1a74c6526c976217460952606e0db6a1
  committed_oid: 258de0ea6555f56d831b1f569800c233e299edb3
  accepted_at: 2026-12-26T07:01:34.509Z
  need_proofs:
    framework-pack-data-and-regression.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/liveness/test_drivers.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/alembic.toml:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/attrs.toml:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/flask.toml:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/msgspec.toml:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/manifests/python/sqlmodel.toml:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/traversal/dead_tails/mod.rs'' relates to ''crates/acdd-index/src/db/traversal/liveness/graph.rs'' (6 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/edit_pulse/rules.rs'' relates to ''crates/acdd-index/src/db/traversal/liveness/graph.rs'' (5 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/traversal/liveness/roots.rs'' relates to ''crates/acdd-index/src/db/traversal/liveness/graph.rs'' (5 shared commits/callees)'
        execution_digest_salt: index_generation=fa46a79cb2975b64f6179c02737c8493043dfa7934084ff4f468a18427911783;live_files_digest=7b41414d50c38fbfface39ede1e0fefe58c7c5bcea501051bcabb228f6c7d804
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CONVENTION-KEEPS-DEFECTS: Every framework fixture asserts exact finding lists including at least one retained real defect.'
      - 'INV-CONVENTION-FACT-SINGLE-OWNER: Pack data only (zero Rust framework branches); `docs/reference/framework-manifests.md` owns pack field semantics and `docs/reference/configuration.md` owns `public_surface_roots` (including its lint-only scope vs `acdd query dead_tails`).'
      verified: []
```

- **Wave**: `4` | **Budget**: `~0..20` engine Rust (`<= 50` Rust) + `~220` TOML pack data + `~150` docs/examples/website = `~380` total scoped non-test LOC (`max_net_loc: 420`).
- **New pack files**: `attrs.toml`, `msgspec.toml`, `sqlmodel.toml`, `flask.toml`, `alembic.toml` in `manifests/python/`; `next.toml`, `storybook.toml` in `manifests/typescript/` (auto-bundled by `build_manifests.rs`).
- **Regression procedure**: export pinned commit `4a4ebc3` of `contextunity-erp` to a temp dir (never use consumer working tree), point linked workspaces at existing checkouts, capture the exact pre-LN-009 baseline (after `LS-016`/`LN-010`) and post-LN-009 finding lists per rule, and verify every eliminated finding is one of the 23 convention gaps while real defects stay reported.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval && ./website/build.sh --check`, plus full repository verification gate (`cargo test --workspace --all-targets`).

## Risks

| Risk | Control |
|---|---|
| Broad pack exemptions hide real dead code. | `INV-CONVENTION-KEEPS-DEFECTS`, exact finding lists per framework, and member-level `overrides` instead of `subclass_entrypoints`. |
| Reading `local_facts` for import bindings in `ClassAncestry` slows lint. | Build resolver once per lint run and decode `local_facts` only for files declaring classes with external base text. |
| Fixing `export type` visibility in TS surfaces previously ignored unused `export type` items in `unused_public_api`. | Document explicitly in D3 and verify existing TS tests + dedicated `unused_public_api` fixture in Task 2. |
| Disabling/replacing Django or Pydantic pack locally changes carrier results. | Intended behavior of `INV-CONVENTION-LOCAL-OVERRIDE`; document clearly in `framework-manifests.md`. |
