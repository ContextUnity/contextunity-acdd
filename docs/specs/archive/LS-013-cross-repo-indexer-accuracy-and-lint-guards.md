---
id: LS-013-cross-repo-indexer-accuracy-and-lint-guards
title: Cross-repo config decoupling, file roles, manifest discovery, and structural lint precision
spec: contract
status: completed
depends_on:
- LS-012-generated-language-vocabularies-and-python-resolution
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-lint/src/
- crates/acdd-state/src/machine/
- crates/acdd-state/src/validate.rs
- crates/acdd-index/src/ast/visitor/integrity_facts.rs
- crates/acdd-index/src/db/
- crates/acdd-index/src/languages/
- crates/acdd-index/src/linker/
- crates/acdd-index/src/pipeline/
- crates/acdd-index/src/scanner/
- src/cli/
- src/mcp/
- src/state_bridge/services.rs
- .acdd/lint/
- tests/acdd/
- tests/core/
- tests/framework_manifests/
- tests/languages/
- tests/query_context/
- docs/architecture/
- docs/reference/
- docs/milestones/LS-013-cross-repo-indexer-accuracy-and-lint-guards.md
- ROADMAP.md
- CHANGELOG.md
invariants:
- 'INV-CONFIG-OVERRIDE-RESPECTED: Explicit `--config`/`--adapter` overrides thread into `check_configured_state_db_collision`, pure `acdd-index` commands are decoupled from state-engine `specs:` workflow schema drift (with rename hints for `profile -> workflow`), `acdd validate` checks nonexistent `scope` paths and `scope` outside `owners`, `--severity warning` aliases `warn`, and explicit `--rule <cat>.*` auto-enables its owning lint category.'
- 'INV-FILE-ROLE-GENERATED-SYNC: `files.generated` and `nodes.generated` derive exclusively from `FileRoleClassifier` (`INV-FILE-ROLE-SINGLE-OWNER`), `test_*` prefix classification outside test directories is language-conventional (so Rust `test_*.rs` production modules are never masked as `is_test = 1`), `conftest.py` classifies as `Test`, and companion declaration files (`.pyi`, `.d.ts`) merge into their sibling runtime module symbol table via `LanguageProfile` (feature-gated profiles such as C/Ruby/Go stay opt-in).'
- 'INV-MANIFEST-COORDINATE-EXACT: `DependencyRegistry` preserves raw `@scope/pkg` coordinates, resolves PyPI distribution-to-import aliases and lockfile transitive workspace dependencies independently of source `exclude` rules, includes linked-workspace roots even when `include_linked_lint: false`, discovers root PEP 621 manifests and `executionEnvironments[].extraPaths`, surfaces out-of-root subproject discovery diagnostics, and removes unsafe workspace-global name exemptions.'
- 'INV-SHARED-CODE-LANGUAGE-FREE: All visibility-tier (`VisibilityModel`), homonym, pass-through, duplicate-entropy, framework-magic reference, and reachability behaviors derive from `LanguageProfile` capabilities and framework manifests rather than hardcoded language branches.'
acceptance_criteria:
- 'AC-1: Explicit `--config`/`--adapter` overrides apply to `check_configured_state_db_collision`; pure `acdd build`/`query`/`lint` succeed when unrelated `specs:` keys drift while state commands emit targeted rename hints (`profile` to `workflow`); `acdd validate` warns on nonexistent `scope` paths and `scope` outside `owners`; `acdd lint --severity warning` aliases `warn`; and CLI/MCP auto-enable owning categories for `--rule <cat>.*`.'
- 'AC-2: `test_*` prefix outside test directories is language-conventional in `crates/acdd-core/src/file_roles.rs` (unmasking Rust `test_discovery.rs`, `test_scope.rs`, `test_strength.rs`, `test_strength_examples.rs`, removing `"**/test_*.rs"` from `rules.yaml`, and splitting the 3 exposed `CC > 20` functions: `39`, `31`, `25`), `conftest.py` classifies as `FileRole::Test`, `files.generated`/`nodes.generated` sync from `FileRoleClassifier` using extraction evidence (no FS I/O in `acdd-core`) excluding generated/ambient-stub files from health denominators and hygiene lints, and compiled companion stubs (`.pyi`, `.d.ts`) merge into sibling runtime module symbol tables without duplicate qualnames.'
- 'AC-3: `DependencyRegistry` resolves PyPI distribution-to-import aliases (`python-dotenv->dotenv`, `psycopg2-binary->psycopg2`, `PyYAML->yaml`, `grpcio->grpc`, `protobuf->google.protobuf`, `beautifulsoup4->bs4`, `python-telegram-bot->telegram`, `python-jose->jose`, `argon2-cffi->argon2`, `ag-ui-protocol->ag_ui`, `psycopg[pool]->psycopg_pool`, `django-treebeard->treebeard`), workspace/root-dev transitive deps via lockfiles (`uv.lock`, `Cargo.lock`, `package-lock.json`, `pnpm-lock.yaml`, and feature-gated `go.sum`) independently of source `exclude` rules, preserves `@scope/pkg`, includes linked-workspace roots even with `include_linked_lint: false`, replaces unsafe workspace-global name exemptions with scoped provenance, discovers root PEP 621 manifests and `executionEnvironments[].extraPaths`, emits out-of-root subproject diagnostics, and stitches cross-workspace `{% load ... %}`.'
- 'AC-4: `LanguageProfile` declares `VisibilityModel` (`PackageScoped` vs `FileAndBarrel`) with separate visibility and export-reachability capabilities; `framework_magic` emits `EdgeKind::References` on workspace `ReceiverType` (`CliConfig.model_validate`) and locally imported argument objects (`CliRunner().invoke(app)`); `dead_tails` reports only outer dead roots (eliminating nested-function inflation) and credits them in `phantom_tested`; and bare decorators, external-base overrides, bodyless overload/Protocol defs, alias/subscript/return-closure references, declarative admin/ORM/URL callbacks, and `importlib.util.spec_from_file_location` harnesses are recognized.'
- 'AC-5: `intra_crate_type_homonym` keys nested inner types as `Parent.Inner` (excluding `Model.Meta`/`Config` false positives inside the same package); `duplicates.block` performs cross-bucket subsumption (`>= 80%` overlap); `field_leak` exempts ORM/data-carrier models (`models.Model`/`@dataclass`/`BaseModel`); `test_only_param` exempts public library optional-default kwargs; `test_strength` recognizes `sleep(0)` yield and `assert_outcomes`/`fail`; `reuse_hint` guards sync/async parity and wording; and `pass_through`/`signature_homonym` respect protocol/lifecycle overrides, `anonymous@` closures, standalone CLI `main`, and low-entropy guard loops.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-22T21:40:21.276Z
  target_base: dev
  target_base_commit: 945e62cf2419a2aa50a7f3295b435259359356db
  task_receipts:
    config-decoupling-validation-and-cli-ergonomics:
      run_id: LS-013-cross-repo-in-20261222131854-3532387-1
      node_cursor: root:config-decoupling-validation-and-cli-ergonomics.deliver
      gate_id: deliver
      worker_id: deliver-ls013-config-r3
      claim_revision: 1
      contract_revision: 12
      candidate_tree: 6419a0bb35b58492962655cb9a1a00d8131acba8
      committed_oid: 5dd16914e1052e79d47aa1f43796d9a80344bc3d
      accepted_at: 2026-12-22T20:50:21.588Z
      need_proofs:
        config-decoupling-validation-and-cli-ergonomics.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (5 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/config/loader.rs:165 — new public callable `load_adapter_index_only`'
            - '[edit_pulse.new_public_symbol] crates/acdd-lint/src/closed_enums.rs:63 — new public callable `with_rule_owners`'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/swarm/task_match.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] src/mcp/tools/code_tools/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] src/mcp/tools/code_tools/read.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] src/mcp/tools/code_tools/search.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''tests/acdd/allow_baseline_and_seam_deferral.rs'' relates to ''tests/acdd/lint_gate_and_docs_profile.rs'' (26 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/claim_knapsack_and_sql_callers.rs'' relates to ''tests/acdd/spec_schemas/paths.rs'' (20 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/items.rs'' relates to ''tests/acdd/lint_gate_and_docs_profile.rs'' (20 shared commits/callees)'
            execution_digest_salt: index_generation=0bd4ea2f7ef0e214fc0e2cf7f8ddabdb6497fb5f06949a33a0221ec8a01649c1;live_files_digest=858090b4e5bbdd668afde80774419e61505d3357a21911a21c5396824de8a903
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CONFIG-OVERRIDE-RESPECTED: Explicit overrides apply consistently and pure index commands never fail closed on unrelated state-engine `specs:` workflow schema drift.'
          verified: []
    file-roles-generated-stubs-and-rust-test-prefix:
      run_id: LS-013-cross-repo-in-20261222131854-3532387-1
      node_cursor: root:file-roles-generated-stubs-and-rust-test-prefix.deliver
      gate_id: deliver
      worker_id: deliver-ls013-fileroles-r3
      claim_revision: 1
      contract_revision: 27
      candidate_tree: 4c6d831d059634982785de3f12f45a904456c1c3
      committed_oid: db3eaf39f22f45b9a80d76581e7757e77f8ba74d
      accepted_at: 2026-12-22T16:35:13.773Z
      need_proofs:
        file-roles-generated-stubs-and-rust-test-prefix.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (4 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/file_roles.rs:45 — new public callable `from_source`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/file_roles.rs:174 — new public callable `classify_with`'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/ingest/local_facts.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/ingest/node_search.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/profile/dependency_classification.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/profile/language_profile.rs:71 — new public callable `is_declaration_file`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (14 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/arch_lint/complexity_and_rules.rs'' relates to ''tests/core/arch_lint/registry_and_examples.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/traversal/impact.rs'' relates to ''crates/acdd-index/src/db/symbols/test_discovery.rs'' (10 shared commits/callees)'
            execution_digest_salt: index_generation=f9cc3acb3f8f97be861cfd353349cadbea08f6cf865de91018fed2de0eaea4d4;live_files_digest=8ed0cf677a16a8a527805f8bc743cd8ace4dbc19d66143a068022368ab4f179a
      rollup:
        verified_invariants:
          applicable:
          - 'INV-FILE-ROLE-GENERATED-SYNC: `files.generated`, `nodes.generated`, and `test_*` role classification derive solely from `FileRoleClassifier` without FS I/O in `acdd-core`.'
          verified: []
    lockfile-coords-manifests-and-cross-workspace-discovery:
      run_id: LS-013-cross-repo-in-20261222131854-3532387-1
      node_cursor: root:lockfile-coords-manifests-and-cross-workspace-discovery.deliver
      gate_id: deliver
      worker_id: deliver-ls013-manifests-r3
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 52f536d31f9db09b0b14603e728878c0de77f4ad
      committed_oid: defe2288a039c6ad96ff3a72b1a288824852fa8a
      accepted_at: 2026-12-22T15:36:27.973Z
      need_proofs:
        lockfile-coords-manifests-and-cross-workspace-discovery.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/dependency_registry/language_context.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/languages/dependency_registry/provenance.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/scanner/discovery/ecosystems.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/scanner/discovery/model.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/mod.rs'' relates to ''crates/acdd-index/src/languages/dependency_registry/language_context.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/design_depth/universal.rs'' relates to ''crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs'' (7 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/html/render_context.rs'' relates to ''crates/acdd-index/src/linker/html/templates.rs'' (7 shared commits/callees)'
            execution_digest_salt: index_generation=29c0c95589b2ef8abe11fec35d42b709ebd2c40ddff1b3ce33feda886b138b53;live_files_digest=439e917273103cc9f714b80883559d07ecc80539e55c4d10d4b37f73384c1856
      rollup:
        verified_invariants:
          applicable:
          - 'INV-MANIFEST-COORDINATE-EXACT: Raw package coordinates, lockfile dependency graphs, linked-workspace roots, and scoped import provenance remain exact without workspace-global name exemptions.'
          verified: []
    structural-lint-guards-homonyms-and-block-duplicates:
      run_id: LS-013-cross-repo-in-20261222131854-3532387-1
      node_cursor: root:structural-lint-guards-homonyms-and-block-duplicates.deliver
      gate_id: deliver
      worker_id: deliver-ls013-lintguards-r3
      claim_revision: 1
      contract_revision: 8
      candidate_tree: a46974ee515fe3fe9f7d1b86a24c41c90475e9ee
      committed_oid: f8585a35ba04827ffce06b1e5d8229c6a5c910ac
      accepted_at: 2026-12-22T18:17:54.061Z
      need_proofs:
        structural-lint-guards-homonyms-and-block-duplicates.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/design_depth/field_leak.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/syntax/cognitive.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/syntax/file_lines.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/syntax/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/syntax/node_scan.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/duplicates/similarity/blocks.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (14 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/types/mod.rs'' relates to ''crates/acdd-index/src/db/lint/syntax/mod.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=fc720605303ffc1c2108a42acbe7031dad3fe8764e6e5c74df024f12ed3f63ce;live_files_digest=2883c00c35178e348903381f1ef7a57e487b8f723dfcf39b54dac0539b6185bb
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SHARED-CODE-LANGUAGE-FREE: Structural lint guards use profile capabilities, nesting keys, and entropy thresholds rather than hardcoded language branches.'
          verified: []
    visibility-model-and-framework-reachability:
      run_id: LS-013-cross-repo-in-20261222131854-3532387-1
      node_cursor: root:visibility-model-and-framework-reachability.deliver
      gate_id: deliver
      worker_id: deliver-ls013-visibility-r3
      claim_revision: 1
      contract_revision: 8
      candidate_tree: ae7f53ae3e6d2698a7859c21e03e6dbcce00ff32
      committed_oid: fce576cd1a848bfcc2ce5de3f406b366d2c196e8
      accepted_at: 2026-12-22T19:40:41.343Z
      need_proofs:
        visibility-model-and-framework-reachability.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (15 warning(s), 99 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.file_growth] crates/acdd-index/src/db/lint/catalog/embedded_examples.rs:942 — production lines 936 -> 942 (limit 800)'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/dead_tails/nodes.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/dead_tails/roots.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/profile/language_profile.rs:97 — new public callable `visibility_model`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/profile/language_profile.rs:101 — new public callable `dynamic_loader_callees`'
            - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/profile/language_profile.rs:105 — new public callable `is_open_override`'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (14 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/rust/forwarding/mod.rs'' relates to ''crates/acdd-index/src/linker/rust/linker_impl/imports.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/syntax_operations/routes.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=08da4d95a8107994e7216449079d340e416455656d5aae7eca2e9fbd6915867b;live_files_digest=1b87bc784cd831b51f4d758f96c4a7af26722f5666ffde53e38bdccf46b8bcdc
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SHARED-CODE-LANGUAGE-FREE: Visibility tiers, framework-magic reference edges, and dead-tail entrypoint recognition come from `LanguageProfile` and manifests.'
          verified: []
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CONFIG-OVERRIDE-RESPECTED: Explicit overrides apply consistently and pure index commands never fail closed on unrelated state-engine `specs:` workflow schema drift.'
      - 'INV-FILE-ROLE-GENERATED-SYNC: `files.generated`, `nodes.generated`, and `test_*` role classification derive solely from `FileRoleClassifier` without FS I/O in `acdd-core`.'
      - 'INV-MANIFEST-COORDINATE-EXACT: Raw package coordinates, lockfile dependency graphs, linked-workspace roots, and scoped import provenance remain exact without workspace-global name exemptions.'
      - 'INV-SHARED-CODE-LANGUAGE-FREE: Visibility tiers, framework-magic reference edges, and dead-tail entrypoint recognition come from `LanguageProfile` and manifests.'
      - 'INV-SHARED-CODE-LANGUAGE-FREE: Structural lint guards use profile capabilities, nesting keys, and entropy thresholds rather than hardcoded language branches.'
      verified: []
    decisions:
    - |-
      LS-013 Architectural Blueprint Decision:
      1. Canonical Owners & Layer Boundaries: Keep leaf crates pure (INV-CORE-LEAF, INV-STATE-NO-INDEX, INV-LINT-CONTRACT-CRATE, INV-SHARED-CODE-LANGUAGE-FREE). Adapter loading uses a closed AdapterLoadMode enum (IndexOnly vs FullState) in acdd-core::config::loader; LintSeverity::from_str ('warning'->Warn) and LintCategory::from_rule_id live canonically in acdd-lint::closed_enums; acdd validate scope/owner warnings live in acdd-state::validate (INV-STATE-SINGLE-VALIDATOR). FileRoleClassifier in acdd-core::file_roles stays FS-free via extraction-supplied GeneratedEvidence + language-conventional TestPrefixConvention; companion stubs (.pyi/.d.ts) merge via LanguageProfile::is_declaration_only + linker::indexing. DependencyRegistry owns PyPI alias table, lockfile parsing independent of source exclude, @scope/pkg preservation, and closed ImportProvenance replacing workspace-global exemptions. LanguageProfile declares closed VisibilityModel (PackageScoped vs FileAndBarrel) consumed by unused_public_api::over_wide.
      2. Wave Disjointness & Scope Reconciliation: Wave 1 (T1, T2, T3) is 100% disjoint. Wave 2 (T4, T5) is made strictly disjoint by pinning over_wide_visibility to its live owner unused_public_api/over_wide.rs (removing nonexistent design_depth/over_wide.rs from T4) and assigning T4 -> tests/languages/ vs T5 -> tests/query_context/. Flagged live-path scope extensions needed at build time: T1 -> crates/acdd-state/src/validate.rs (827 LOC, split along domain seams); T5 -> crates/acdd-index/src/db/lint/syntax.rs (894 LOC, split into syntax/ module), crates/acdd-index/src/ast/visitor/integrity_facts.rs, and crates/acdd-index/src/languages/programming/python/syntax_operations/grammar.rs (all disjoint from T4).
      3. File-Size Split Guards (INV-SPLIT-ALONG-DOMAIN-SEAMS): Any touched file >= 800 prod LOC (validate.rs 827, delta_frontiers.rs 990, ingest.rs 935, lint/types/mod.rs 959, language_profile.rs 810, dependency_registry/registry.rs 992, scanner/discovery.rs 890, dead_tails/graph.rs 912, python/profile_linker.rs 970, typescript/profile_linker.rs 873, duplicates/similarity.rs 962, design_depth/mod.rs 917, lint/syntax.rs 894) must be split along domain seams in the task that touches it.
      4. No new ADR required (adr_required=false): all changes operate inside ADRs 0001, 0003, 0011, 0014, 0016, 0017.
    - '{"approved_max_net_loc": 560, "reason": "All #2946/#2947 root-cause fixes cleanly implemented (1.28x blueprint 430, measured 549); all touched prod files <800 LOC (max 658), verify/Clippy/duplicates/dead_tails all clean."}'
    - |-
      Rearchitecture Decision for lockfile-coords-manifests-and-cross-workspace-discovery (eliminating all #2951 & #2952 high/medium root causes):

      1. dependency_registry/registry.rs (992 LOC) split & single lockfile/prefix owner (INV-SPLIT-ALONG-DOMAIN-SEAMS, INV-SINGLE-OWNER):
         - Split registry.rs along its domain seam: keep core DependencyRegistry struct, manifest/scope/package recording, and package/scope/entrypoint queries in registry.rs (~460 LOC); extract LanguageContext & framework-manifest compilation/queries (lines 480-946: DirectoryContextEntry, StoredExportName, build_language_context, prepare_language_contexts, hierarchy/named-scope queries, named_binding_project) into dependency_registry/language_context.rs (~460 LOC, dir_entries 10/15, zero public API path changes).
         - Unify lockfile identity: preferred_manifest in registry.rs MUST call super::collect::is_lockfile_filename (rank 0 for lockfiles, 1 for manifests) and delete its hardcoded 3-name list so uv.lock/Cargo.lock/go.sum never displace pyproject.toml/Cargo.toml/go.mod.
         - Keep one canonical longest-prefix coordinate matcher in dependency_registry/ (provenance.rs/registry.rs); defer consolidating languages/profile/language_profile.rs:761,805 onto it to Wave 2 (visibility-model-and-framework-reachability owns languages/profile/).

      2. collect.rs + scanner/walk.rs canonical walk & bounded live-edit (INV-SINGLE-OWNER, project_isolation):
         - Replace the copied 6-dir skip list in collect.rs::lockfile_paths (and walked_manifest_paths) with scanner::workspace_files_ignoring(root, WalkOptions::default(), BTreeSet::new()) filtered by is_lockfile_filename so canonical acdd_core::path_policy::should_skip_walk_dir excludes .worktrees and .acdd/{run,tmp,extraction-cache} while bypassing source exclude/ignored_names.
         - In collect.rs::scanner_manifest_paths, exempt is_lockfile_filename(filename) from ignored_names filtering.
         - Collect confined lockfiles for primary root + linked_workspaces inside scanner/walk.rs::walk_candidate_paths (already in extended scope) when code_enabled is true; in collect.rs::try_collect, chain lockfile_paths(&root) ONLY when discovered_manifests.is_none(). This keeps load_bounded_dependency_registry (edit_pulse/rules.rs) strictly O(ancestor_depth) without full tree walks and requires zero edits outside scope.

      3. unresolved_imports.rs + provenance.rs exact module/package coordinates:
         - Delete arbitrary parent-directory aliasing (unresolved_imports.rs:38-48) and head-only matching (provenance.rs:65-90).
         - Pass non-test, non-generated module definitions with profile-derived canonical coordinates. For a valid import root base_dir (importer nearest manifest scope, manifestless importer dir chain, selected Python import root, or linked-workspace source root for primary importers), compute the definition relative module coordinate via profile.module_name(rel_under_base_dir) (and exact coordinate for non-file module_declaration/namespace nodes).
         - Admit an import ONLY when rel_module == normalized_import or rel_module starts with "{normalized_import}." (package directory directly under base_dir). Never match an arbitrary nested directory (nested/deeper/Widget/util.py cannot exempt Widget) and never allow a shorter parent module (pkg) to exempt a nonexistent dotted submodule (pkg.missing).

      4. python_roots.rs lossless executionEnvironments selection:
         - Replace flat HashMap<String, Vec<String>> with structured per-config-scope PythonConfigRoots { base_roots: Vec<String>, execution_environments: Vec<PythonExecutionEnvironment { root, extra_paths }> } preserving TOML/JSON declaration order.
         - Reject missing or non-string executionEnvironments[].root (inspect raw TOML/JSON Value; non-string or invalid path drops the environment instead of widening to "").
         - In python_import_roots_for_path, for a config scope select at most the FIRST matching executionEnvironment in declaration order whose root is an ancestor of path — never union overlapping environments.

      5. linker/html/templates.rs O(N+M) batch indexing & ownership reconciliation:
         - In required_full_facts, replace per-template linked-catalog Vec copying/scanning with a one-time batch index keyed by file stem (by_scope_and_stem + linked_by_stem) so each template load checks only O(1) stem-matching candidates against template_library_name(path, directory).
         - Ownership boundary: lockfile-coords-manifests-and-cross-workspace-discovery is the sole Wave 0 owner of crates/acdd-index/src/linker/html/templates.rs; coordinator must narrow/exclude templates.rs from Wave 2 task visibility-model-and-framework-reachability (still Pending, AC-4 has no templates.rs work).

      6. scanner/discovery.rs symlink-prefix glob confinement:
         - In member_escapes_workspace, extract the literal non-glob prefix of member (components before first *, ?, [, {) and canonicalize the longest existing prefix under base.join(component_root) against canonicalized base so globs under escaping symlinks (e.g. link/*) cannot bypass containment via ENOENT.

      7. Minimal matrix rows in tests/framework_manifests/manifest_coordinates.rs:
         - Colocated manifest + lockfile (pyproject.toml+uv.lock, go.mod+go.sum under lang-go) asserting named manifest is never the lockfile.
         - .worktrees/x/uv.lock edit negative proving manifest_digest stability.
         - Real build + lint path with admitted sources and separately excluded lockfiles across uv, Cargo, npm, pnpm, and feature-gated go.sum (proving source exclusion + persisted transitive provenance + ancestor lockfile across ecosystems).
         - Same-name nested directory (nested/deeper/Widget/util.py) + missing dotted submodule (pkg.missing local & linked) negatives.
         - Overlapping executionEnvironments (first-match only, no union) + non-string root rejection (TOML & JSON).
         - Escaping symlink glob (link/*) out_of_root_subproject diagnostic.
         - Exact template load + tag (shout) destination assertions for unique linked, local-precedence, and ambiguous linked collision.

      8. Scope & Budget:
         - Zero new scope extensions required (all target files already in admitted + extended scope).
         - Recommend approved_max_net_loc: 630 (current 549, registry split ~0 net, fixes ~+50-70 net; well below 2x blueprint 430).
    - '{"approved_max_net_loc": 630, "reason": "Re-architected R3 per Neon #2955 (+549 current, ~0 net for registry.rs split, ~+50-70 net for canonical walk/provenance/python_roots/templates/discovery fixes).", "templates_rs_owner": "lockfile-coords-manifests-and-cross-workspace-discovery (exclusive; excluded from visibility-model-and-framework-reachability)"}'
    - |-
      Rearchitecture Decision for file-roles-generated-stubs-and-rust-test-prefix (closing all #2960 Opus R2 findings via single-owner seams):

      1. Single Declaration-File Owner (INV-SINGLE-OWNER, Blueprint #2941):
         - Keep `LanguageProfile::is_declaration_file(&self, path: &str) -> bool` (default `false`, no linker delegation) in `crates/acdd-index/src/languages/profile/language_profile/mod.rs` as the SOLE owner.
         - Implement `is_declaration_file` on `TypeScript` (`.d.ts`/`.d.mts`/`.d.cts`, already present) and `Python` (`.pyi`, in `crates/acdd-index/src/languages/programming/python/mod.rs`).
         - Delete `ImportLinker::is_declaration_only` from `crates/acdd-index/src/languages/profile/imports.rs` and its override from `crates/acdd-index/src/linker/python/profile_linker.rs` (-6 LOC, leaves 970-LOC file strictly smaller).
         - Update `crates/acdd-index/src/linker/resolution/value_flow_phase/candidates.rs:288` to query `crate::languages::by_id(&candidate.language).is_some_and(|p| p.is_declaration_file(&candidate.path))`.

      2. TypeScript + Python Language-Neutral Companion-Stub Merge (AC-2 / INV-FILE-ROLE-GENERATED-SYNC / INV-SHARED-CODE-LANGUAGE-FREE):
         - `TypeScript::module_name` (`crates/acdd-index/src/languages/programming/typescript/mod.rs`): strip `.d.ts`/`.d.mts`/`.d.cts` before `module_stem` (and `.trim_end_matches("/index").replace("/", ".")`), so `web/bar.d.ts` and `web/bar/index.d.ts` share the canonical runtime module identity (`web.bar`) and orphan `web/orphan.d.ts` resolves as `web.orphan`.
         - `crates/acdd-index/src/linker/indexing.rs` (already in scope): add the single language-neutral `pub(crate) fn prefer_runtime_module<'a>(modules: &mut Vec<&'a Node>) -> Option<&'a Node>` using `LanguageProfile::is_declaration_file` + `workspace_path` + `profile.module_name` equality (0 language-specific suffix checks). Delete Python's private duplicate in `crates/acdd-index/src/linker/python/package_exports.rs` (-23 LOC) and route both Python callers (`python/package_exports.rs::export_provider`, `python/profile_linker.rs::resolve_import`) and both TypeScript callers (`typescript/package_exports.rs::provider`, `typescript/profile_linker.rs::resolve_import` -> `typescript/imports.rs`) through it.
         - TypeScript companion fallback (`crates/acdd-index/src/linker/typescript/imports.rs`, called from `TypeScriptLinker::resolve_import`): call `prefer_runtime_module(context.modules)` before `resolve_default_import(context)` to retain the runtime module and capture `paired_stub`. Runtime exports win on overlap; when `context.candidates.is_empty()` and `paired_stub` is `Some(stub)`, resolve the imported member from `stub` via `package_exports::target` (and `direct_type_export` fallback for `type`/`interface` when `typescript_source`), setting `result.paired_stub = Some(stub)` and `result.stub_symbol = !context.candidates.is_empty()`. Orphan `.d.ts` (`modules.len() == 1`) resolves directly as the module itself.

      3. Domain-Seam Splits of All Touched >800 LOC Files (INV-SPLIT-ALONG-DOMAIN-SEAMS, 0 net parent dir entries, no cycles):
         - `crates/acdd-index/src/languages/profile/language_profile.rs` (817 LOC) -> `language_profile/{mod.rs (~720 LOC), dependency_classification.rs (~95 LOC: impl DependencyRegistry + declares_module)}`. Parent `languages/profile/` stays 8/15 (0 net entries).
         - `crates/acdd-index/src/languages/programming/typescript/mod.rs` (957 LOC) -> extract import/require/default-export extraction cluster (lines 706-954, ~248 LOC) into `crates/acdd-index/src/languages/programming/typescript/imports.rs` (`mod.rs` drops to ~715 LOC; `typescript/` 15/15 <= limit, 0 net entries in `languages/programming/`).
         - `crates/acdd-index/src/languages/programming/python/mod.rs` (977 LOC) -> extract `call_to_file` + route extraction (~185 LOC) into existing subdir `crates/acdd-index/src/languages/programming/python/syntax_operations/routes.rs` (`mod.rs` drops to ~795 LOC; `python/` stays 14/15, 0 net entries).
         - `crates/acdd-index/src/linker/typescript/profile_linker.rs` (873 LOC) -> extract `component_module_paths`, `configured_component_modules`, and `resolve_import` body (~155 LOC) into `crates/acdd-index/src/linker/typescript/imports.rs` (`profile_linker.rs` drops to ~735 LOC; `linker/typescript/` 8/15, 0 net entries in `linker/`).
         - `crates/acdd-index/src/linker/python/profile_linker.rs` (970 LOC) shrinks by 6 LOC (deletion of `is_declaration_only`); full split remains with Wave 2 `visibility-model-and-framework-reachability` per #2941.

      4. Scope Reconciliation (Wave 1 vs Pending Wave 2):
         - Coordinator: extend `file-roles-generated-stubs-and-rust-test-prefix` scope (reconciling against Pending dependent `visibility-model-and-framework-reachability`, which lands strictly after Wave 1) with exact paths:
           - `crates/acdd-index/src/languages/programming/python/mod.rs`
           - `crates/acdd-index/src/languages/programming/python/syntax_operations/routes.rs`
           - `crates/acdd-index/src/languages/programming/typescript/imports.rs`
           - `crates/acdd-index/src/linker/resolution/value_flow_phase/candidates.rs`
           - `crates/acdd-index/src/linker/python/package_exports.rs`
           - `crates/acdd-index/src/linker/python/profile_linker.rs`
           - `crates/acdd-index/src/linker/typescript/package_exports.rs`
           - `crates/acdd-index/src/linker/typescript/profile_linker.rs`
           - `crates/acdd-index/src/linker/typescript/imports.rs`
         - Defer `visibility-model-and-framework-reachability` until `file-roles-generated-stubs-and-rust-test-prefix` lands (already enforced by `depends_on`), so Wave 2 branches on top of these clean splits with zero merge conflict.

      5. Contract Matrix & Doc Sync:
         - `tests/core/file_roles.rs`: assert (a) TS `foo.js` + `foo.d.ts` where runtime `foo` resolves to `foo.js` and stub-only `Opts` (`interface`) + `Stubbed` (`class`) resolve to `foo.d.ts` through `import { foo, Opts, Stubbed } from "./foo"`, with `foo.d.ts` module `qualname = "web.foo"` and `generated = 1` (remove reliance on `generated = 0` masking); (b) Python `mod.py` + `mod.pyi` where `m` resolves to `mod.py` and stub-only `only_stub`/`StubOnly` resolve to `mod.pyi`; (c) orphan `orphan.d.ts` import resolves to `orphan.d.ts` while remaining `file_role = generated`, `files.generated = 1`, `nodes.generated = 1`.
         - `docs/architecture/indexing.md`: correct the companion-stub sentence to document unified `LanguageProfile::is_declaration_file` + `linker::indexing::prefer_runtime_module` pairing.

      6. Budget (`approved_max_net_loc`):
         - Current ~214 + R3 delta ~+62 = ~276 net prod LOC, well within existing 440 budget. No `approved_max_net_loc` increase required (keep 440).
    - '{"approved_max_net_loc": 550, "reason": "R2 remediation of #2982/#2983 + #2958 Rust scoped imports (539 prod net LOC; all tests/clippy/lint/dup/dead_tails clean)."}'
    deferred_findings:
    - |-
      R3 arch_review advice on #2958/#2959 (neither blocks this task).
      (1) #2958 Rust scoped imports -> Wave 2, visibility-model-and-framework-reachability, owner linker/rust. Confirmed live: installed 0.9.3 reports 10 arch.unresolved_import errors on this repo, the candidate reports 46; all 46 are in files this task does not touch, and the 10 old ones are included. The old global name bag only masked the missing resolution; AC-3 and #2955 item 3 require its removal, and a lint-side name exemption would be a second resolver (INV-SINGLE-OWNER). ACTION: AC-4 does not mention this, so add an explicit Wave 2 criterion: a Rust use path whose head is bound in the file's lexical scope resolves (use LintCategory::{..}, use manifests::syntax::X, use PresentationKey), with live acceptance that the 36 new findings are gone. This must be done before run integration_review/handoff and before the new binary replaces ~/.local/bin/acdd, because the rule has error severity here.
      (2) #2959 Python sibling script -> deferred, not a regression against 0.9.3. Reproduced with root pyproject.toml, scripts/main.py (import util) and scripts/util.py: both the installed 0.9.3 and the candidate report util. The old bag hid it only when some type or module happened to share the name. It is still a real false positive for directly run scripts. Owner is dependency_registry/provenance.rs: also admit the importer's own directory as an exact root for Python; siblings in other directories stay unexplained.
      (3) The milestone text still reserves crates/acdd-index/src/linker/ for Wave 2. #2956 excludes linker/html/templates.rs; repeat that exclusion in the Wave 2 worker claim or spec.
      (4) language_profile.rs prefix-matcher consolidation stays deferred to Wave 2 as #2955 item 1 states.
    - 'Non-blocking (R3 arch_review): a same-file Python function passed to a bare module-level call, e.g. atexit.register(exit_hook), is still reported by dead_tails. value_references.rs::is_declarative requires an assignment parent, so expression-statement calls credit imported names only. Outside the AC-4 admin/ORM/URL list; candidate for a later milestone task.'
    - 'Non-blocking (R2 arch_review, follow-up to #2996): (1) Slice edge case still open: a task scope glob matching zero files under an existing directory gives no acdd validate warning. Reuse the walker in crates/acdd-state/src/workflow/validate/glob_warnings.rs. (2) crates/acdd-index/src/docs/links.rs:477 and :645 use load_checkout_adapter (FullState); under specs.<name>.profile drift they silently fall back to default ignored_names and file roles instead of the configured ones. (3) src/mcp/tools/code_tools.rs is 906 LOC (warning, below the 1000 ceiling); split along a domain seam when next reworked. Candidates for milestone tasks.'
    - 'Non-blocking (R3 arch_review): (1) docs/architecture/modularity.md:164 still names src/mcp/tools/code_tools.rs; the MCP delta-read snapshot now lives in src/mcp/tools/code_tools/read.rs. Fix in the pre-handoff documentation scan. (2) src/cli/mod.rs is over the 800 production-line warning; this task changed one argument there and did not grow it. Split it when next reworked.'
  metrics_summary:
    decisions_count: 6
    deferred_findings_count: 4
    failed_traces: 4
    passed_traces: 26
    task_receipts_count: 5
    tasks_cancelled: 0
    tasks_completed: 5
    tasks_total: 5
    total_claims: 60
    total_review_cycles: 2
    total_traces: 40
---

# LS-013: Cross-repo config decoupling, file roles, manifest discovery, and structural lint precision

Reshaped into **5 cohesive tasks across 2 waves** after the 3-auditor 6-repository synthesis (`neon-high-master-architecture-plan.md`):
- Old `AC-10` moved to **`LN-008`** (`violation-caller-allow-policy-dominance-and-score`).
- Old `AC-4..AC-8` (value-flow, `resolution_coverage.span` seam, and web/CSS/template linking) extracted to **`LS-015`**.
- Uncompiled feature-gated profiles (C/Ruby/Go `.h`, `.rbi`, `go.sum`) are explicitly treated as feature-gated rather than unconditional requirements.

## Tasks in this milestone

### task: config-decoupling-validation-and-cli-ergonomics

```yaml
task_ref: config-decoupling-validation-and-cli-ergonomics
target: Thread explicit `--config`/`--adapter` through `check_configured_state_db_collision`, decouple pure `acdd-index` commands from `specs:` workflow schema drift with `profile -> workflow` hints, validate nonexistent `scope` paths and `scope` outside `owners` in `acdd validate`, alias `--severity warning` to `warn`, and auto-enable owning categories for `--rule <cat>.*`
scope:
- crates/acdd-core/src/config/
- crates/acdd-state/src/machine/scope.rs
- crates/acdd-index/src/pipeline/cold.rs
- crates/acdd-lint/src/closed_enums.rs
- src/cli/
- src/mcp/
- src/state_bridge/services.rs
- tests/acdd/
- docs/reference/cli.md
extended_scope:
- path: crates/acdd-index/src/pipeline/delta.rs
  reason: 'LS-013 blueprint review: canonical validate.rs & validate_code_map_target callers'
- path: crates/acdd-index/src/pipeline/mod.rs
  reason: 'LS-013 blueprint review: canonical validate.rs & validate_code_map_target callers'
- path: crates/acdd-state/src/validate.rs
  reason: 'LS-013 blueprint review: canonical acdd validate owner'
- path: crates/acdd-index/src/scanner/mod.rs
  reason: single index/lint adapter loader load_workspace must use IndexOnly mode
- path: tests/core/database_guard.rs
  reason: 'Unblock #2943: update sole test caller of validate_code_map_target with new adapter_path param'
- path: crates/acdd-state/src/machine/swarm/mod.rs
  reason: auto:lazy_scope
- path: crates/acdd-state/src/machine/swarm/task_match.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/db/lint/hygiene/unused_public_api
  reason: 'Fix pre-existing #2995 false positive blocking config lint.lint: dead_tails.unused_public_api misses consumers of Rust pub use re-exports like src/mcp/server/mod.rs:9'
- path: tests/core/arch_lint/dead_tails_and_soundness.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/db/analyze/cochange.rs
  reason: 'Grok #2996: switch index-only reader to load_adapter_index_only'
- path: crates/acdd-index/src/db/traversal/change_impact/snapshot.rs
  reason: 'Grok #2996: switch index-only reader to load_adapter_index_only'
- path: crates/acdd-index/src/db/source.rs
  reason: 'Grok #2996: switch index-only reader to load_adapter_index_only'
- path: .acdd/lint/rules.yaml
  reason: 'code_tools.rs becomes directory module: ARCH-READ-SURFACE-NO-WRITE path must follow (#2998 split)'
tags:
- default
invariants:
- 'INV-CONFIG-OVERRIDE-RESPECTED: Explicit overrides apply consistently and pure index commands never fail closed on unrelated state-engine `specs:` workflow schema drift.'
acceptance_criteria:
- 'AC-1: `--config`/`--adapter` forwards into `check_configured_state_db_collision`; pure index/lint commands ignore unrelated `specs:` drift while state commands emit `profile -> workflow` rename hints; `acdd validate` warns on nonexistent `scope` paths and `scope` outside `owners`; `--severity warning` aliases `warn`; and CLI/MCP `--rule <cat>.*` auto-enables non-default categories (`cycles`, `duplicates`, `dead_tails`).'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: thread-adapter-and-decouple-specs-schema
  title: 'Forward explicit adapter_path into check_configured_state_db_collision, decouple index config loading from specs: workflow schema validation, and add profile->workflow rename hints'
  status: completed
  evidence: AdapterLoadMode + load_adapter_index_only; adapter_path threaded through validate_code_map_target
- subtask_ref: validate-scope-warnings-and-rule-category-auto-enable
  title: Warn on nonexistent/out-of-owner task scope paths in acdd validate, alias --severity warning to warn, and auto-enable owning categories for --rule <cat>.*
  status: completed
  evidence: Implemented; cargo test --test acdd (lint_severity_alias_and_rule_owner_categories_matrix, spec_schemas paths scope warnings) green. Gate still blocked by pre-existing Server lint, see blockers.
receipt:
  run_id: LS-013-cross-repo-in-20261222131854-3532387-1
  node_cursor: root:config-decoupling-validation-and-cli-ergonomics.deliver
  gate_id: deliver
  worker_id: deliver-ls013-config-r3
  claim_revision: 1
  contract_revision: 12
  candidate_tree: 6419a0bb35b58492962655cb9a1a00d8131acba8
  committed_oid: 5dd16914e1052e79d47aa1f43796d9a80344bc3d
  accepted_at: 2026-12-22T20:50:21.588Z
  need_proofs:
    config-decoupling-validation-and-cli-ergonomics.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (5 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/config/loader.rs:165 — new public callable `load_adapter_index_only`'
        - '[edit_pulse.new_public_symbol] crates/acdd-lint/src/closed_enums.rs:63 — new public callable `with_rule_owners`'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/swarm/task_match.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] src/mcp/tools/code_tools/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] src/mcp/tools/code_tools/read.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] src/mcp/tools/code_tools/search.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''tests/acdd/allow_baseline_and_seam_deferral.rs'' relates to ''tests/acdd/lint_gate_and_docs_profile.rs'' (26 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/claim_knapsack_and_sql_callers.rs'' relates to ''tests/acdd/spec_schemas/paths.rs'' (20 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/items.rs'' relates to ''tests/acdd/lint_gate_and_docs_profile.rs'' (20 shared commits/callees)'
        execution_digest_salt: index_generation=0bd4ea2f7ef0e214fc0e2cf7f8ddabdb6497fb5f06949a33a0221ec8a01649c1;live_files_digest=858090b4e5bbdd668afde80774419e61505d3357a21911a21c5396824de8a903
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CONFIG-OVERRIDE-RESPECTED: Explicit overrides apply consistently and pure index commands never fail closed on unrelated state-engine `specs:` workflow schema drift.'
      verified: []
```

### task: file-roles-generated-stubs-and-rust-test-prefix

```yaml
task_ref: file-roles-generated-stubs-and-rust-test-prefix
target: Make `test_*` prefix outside test directories language-conventional (fixing 4 Rust prod files masked as `is_test = 1` and splitting their 3 exposed `CC > 20` functions), classify `conftest.py` as `Test`, sync `files.generated`/`nodes.generated` from `FileRoleClassifier` using extraction evidence, and merge compiled companion stubs (`.pyi`, `.d.ts`) into sibling runtime modules
scope:
- crates/acdd-core/src/file_roles.rs
- crates/acdd-index/src/languages/profile/
- crates/acdd-index/src/pipeline/cold_extraction.rs
- crates/acdd-index/src/pipeline/delta_frontiers.rs
- crates/acdd-index/src/db/writer/ingest.rs
- crates/acdd-index/src/db/reader/
- crates/acdd-index/src/db/symbols/test_discovery.rs
- crates/acdd-index/src/db/lint/hygiene/test_strength.rs
- crates/acdd-index/src/db/lint/types/
- crates/acdd-index/src/db/traversal/dead_tails/
- crates/acdd-index/src/db/traversal/duplicates/
- crates/acdd-index/src/linker/indexing.rs
- .acdd/lint/rules.yaml
- tests/core/
- docs/architecture/indexing.md
extended_scope:
- path: crates/acdd-index/src/pipeline/shared.rs
  reason: single extraction owner shared by cold/delta/hydration; marks generated evidence on facts
- path: crates/acdd-index/src/db/writer/node_search.rs
  reason: ingest split + generated flag plumbing
- path: crates/acdd-index/src/db/writer/mod.rs
  reason: ingest split + generated flag plumbing
- path: crates/acdd-index/src/db/writer/prepare.rs
  reason: ingest split + generated flag plumbing
- path: crates/acdd-index/src/db/writer/delta.rs
  reason: ingest split + generated flag plumbing
- path: crates/acdd-index/src/pipeline/delta_template_frontiers.rs
  reason: ingest split + generated flag plumbing
- path: crates/acdd-index/src/pipeline/runtime.rs
  reason: ingest split + generated flag plumbing
- path: crates/acdd-index/src/pipeline/staging.rs
  reason: ingest split + generated flag plumbing
- path: crates/acdd-index/src/pipeline/delta_frontiers/template.rs
  reason: child module of delta_frontiers split
- path: crates/acdd-index/src/db/writer/ingest/**
  reason: directory-module split of oversized touched monolith along domain seams (INV-SPLIT-ALONG-DOMAIN-SEAMS), zero net parent entries
- path: crates/acdd-index/src/pipeline/delta_frontiers/**
  reason: directory-module split of oversized touched monolith along domain seams (INV-SPLIT-ALONG-DOMAIN-SEAMS), zero net parent entries
- path: docs/architecture/performance.md
  reason: relink three ingest.rs references to ingest/mod.rs after the directory-module split
- path: crates/acdd-index/src/languages/programming/typescript/mod.rs
  reason: TypeScript profile declares compiled .d.ts/.d.mts/.d.cts declaration-file suffixes
- path: crates/acdd-index/src/languages/programming/python/mod.rs
  reason: 'Neon #2962: Python is_declaration_file + split routes.rs'
- path: crates/acdd-index/src/languages/programming/python/syntax_operations/routes.rs
  reason: 'Neon #2962: split python/mod.rs below 800 LOC'
- path: crates/acdd-index/src/languages/programming/typescript/imports.rs
  reason: 'Neon #2962: split typescript/mod.rs below 800 LOC'
- path: crates/acdd-index/src/linker/resolution/value_flow_phase/candidates.rs
  reason: 'Neon #2962: single declaration-file owner'
- path: crates/acdd-index/src/linker/python/package_exports.rs
  reason: 'Neon #2962: delete private prefer_runtime_module'
- path: crates/acdd-index/src/linker/python/profile_linker.rs
  reason: 'Neon #2962: delete duplicate is_declaration_only'
- path: crates/acdd-index/src/linker/typescript/package_exports.rs
  reason: 'Neon #2962: TS companion stub fallback'
- path: crates/acdd-index/src/linker/typescript/profile_linker.rs
  reason: 'Neon #2962: TS companion stub fallback + split imports.rs'
- path: crates/acdd-index/src/linker/typescript/imports.rs
  reason: 'Neon #2962: split linker/typescript/profile_linker.rs below 800 LOC'
- path: crates/acdd-index/src/languages/programming/typescript/commonjs.rs
  reason: 'Declaration-file module identity must match in every JS/TS specifier and path-alias derivation (blueprint_gap to #2962 item 2); relink the acdd-rule path after the language_profile.rs directory split'
- path: crates/acdd-index/src/languages/registries/javascript_packages.rs
  reason: 'Declaration-file module identity must match in every JS/TS specifier and path-alias derivation (blueprint_gap to #2962 item 2); relink the acdd-rule path after the language_profile.rs directory split'
- path: crates/acdd-index/src/languages/registries/typescript_paths.rs
  reason: 'Declaration-file module identity must match in every JS/TS specifier and path-alias derivation (blueprint_gap to #2962 item 2); relink the acdd-rule path after the language_profile.rs directory split'
- path: docs/architecture/modularity.md
  reason: 'Declaration-file module identity must match in every JS/TS specifier and path-alias derivation (blueprint_gap to #2962 item 2); relink the acdd-rule path after the language_profile.rs directory split'
- path: crates/acdd-index/src/linker/typescript/mod.rs
  reason: 'Module declarations for the #2962 splits linker/typescript/imports.rs and python/syntax_operations/routes.rs'
- path: crates/acdd-index/src/languages/programming/python/syntax_operations/mod.rs
  reason: 'Module declarations for the #2962 splits linker/typescript/imports.rs and python/syntax_operations/routes.rs'
- path: crates/acdd-index/src/languages/programming/typescript/value_flow/module_exports.rs
  reason: 'Stub-only classes in .d.ts (#2962 item 5a): export bindings skip declarations wrapped in ambient_declaration (export declare class ...), so they never reach the package-export table'
- path: crates/acdd-index/src/db/writer/seal.rs
  reason: Commitment leaves for files/local_facts hash the path-only role and a literal generated=0; they must use the same persisted_role as the rows, or every index with a stub fails verification
- path: crates/acdd-index/src/db/writer/node_domain.rs
  reason: Commitment leaves for files/local_facts hash the path-only role and a literal generated=0; they must use the same persisted_role as the rows, or every index with a stub fails verification
tags:
- default
invariants:
- 'INV-FILE-ROLE-GENERATED-SYNC: `files.generated`, `nodes.generated`, and `test_*` role classification derive solely from `FileRoleClassifier` without FS I/O in `acdd-core`.'
acceptance_criteria:
- 'AC-2: Rust production modules `test_discovery.rs`, `test_scope.rs`, `test_strength.rs`, and `test_strength_examples.rs` index as `is_test = 0`, `"**/test_*.rs"` is removed from `rules.yaml`, and the 3 exposed `CC > 20` functions (`tests_paged_with_path`, `call_paths`, `collect_test_strength_violations`) are split below ceiling 20; `conftest.py` classifies as `Test`; generated files (`_pb2*.py*`, `.g.ts`, `@generated`/`DO NOT EDIT` headers via extraction evidence) persist `generated = 1` and are excluded from health denominators and hygiene lints; and compiled `.pyi`/`.d.ts` companion stubs merge into sibling runtime modules.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: rust-test-prefix-role-and-cc-splits
  title: Make test_* outside test dirs language-conventional in file_roles.rs, classify conftest.py as Test, remove '**/test_*.rs' mask, and split the 3 exposed CC > 20 functions
  status: completed
  evidence: test_ prefix excludes rs, conftest.py Test, rules.yaml masks removed, 3 CC fns split, matrix rows in tests/core/file_roles
- subtask_ref: sync-generated-role-and-companion-stubs
  title: Sync files.generated/nodes.generated from FileRoleClassifier via extraction evidence and merge compiled .pyi/.d.ts companion stubs
  status: completed
  evidence: GeneratedEvidence classify_with, mark_generated in cold and delta, files nodes local_facts generated persisted, d.ts pyi stubs ambient, matrix rows
receipt:
  run_id: LS-013-cross-repo-in-20261222131854-3532387-1
  node_cursor: root:file-roles-generated-stubs-and-rust-test-prefix.deliver
  gate_id: deliver
  worker_id: deliver-ls013-fileroles-r3
  claim_revision: 1
  contract_revision: 27
  candidate_tree: 4c6d831d059634982785de3f12f45a904456c1c3
  committed_oid: db3eaf39f22f45b9a80d76581e7757e77f8ba74d
  accepted_at: 2026-12-22T16:35:13.773Z
  need_proofs:
    file-roles-generated-stubs-and-rust-test-prefix.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (4 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/file_roles.rs:45 — new public callable `from_source`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/file_roles.rs:174 — new public callable `classify_with`'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/ingest/local_facts.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/writer/ingest/node_search.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/profile/dependency_classification.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/profile/language_profile.rs:71 — new public callable `is_declaration_file`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (14 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/arch_lint/complexity_and_rules.rs'' relates to ''tests/core/arch_lint/registry_and_examples.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/traversal/impact.rs'' relates to ''crates/acdd-index/src/db/symbols/test_discovery.rs'' (10 shared commits/callees)'
        execution_digest_salt: index_generation=f9cc3acb3f8f97be861cfd353349cadbea08f6cf865de91018fed2de0eaea4d4;live_files_digest=8ed0cf677a16a8a527805f8bc743cd8ace4dbc19d66143a068022368ab4f179a
  rollup:
    verified_invariants:
      applicable:
      - 'INV-FILE-ROLE-GENERATED-SYNC: `files.generated`, `nodes.generated`, and `test_*` role classification derive solely from `FileRoleClassifier` without FS I/O in `acdd-core`.'
      verified: []
```

### task: lockfile-coords-manifests-and-cross-workspace-discovery

```yaml
task_ref: lockfile-coords-manifests-and-cross-workspace-discovery
target: 'Resolve PyPI distribution-to-import aliases and lockfile transitive workspace deps independently of source `exclude`, preserve `@scope/pkg`, include linked-workspace roots even when `include_linked_lint: false`, replace unsafe workspace-global name exemptions with scoped provenance, discover root PEP 621 manifests and `executionEnvironments[].extraPaths`, report out-of-root subprojects, and stitch cross-workspace `{% load ... %}`'
scope:
- crates/acdd-index/src/languages/dependency_registry/
- crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs
- crates/acdd-index/src/scanner/discovery.rs
- crates/acdd-index/src/linker/html/templates.rs
- tests/framework_manifests/
- docs/reference/acdd.md
extended_scope:
- path: crates/acdd-index/src/scanner/discovery/ecosystems.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/scanner/discovery/model.rs
  reason: auto:lazy_scope
- path: crates/acdd-index/src/scanner/walk.rs
  reason: 'Root manifest inventory owner collect_source_root_manifests must include the workspace root directory so discovery can drop its duplicate top_level_manifests scan (review #2947 split_owner)'
tags:
- default
invariants:
- 'INV-MANIFEST-COORDINATE-EXACT: Raw package coordinates, lockfile dependency graphs, linked-workspace roots, and scoped import provenance remain exact without workspace-global name exemptions.'
acceptance_criteria:
- 'AC-3: Distribution-to-import mismatches (`python-dotenv->dotenv`, `psycopg2-binary->psycopg2`, `PyYAML->yaml`, `grpcio->grpc`, `protobuf->google.protobuf`, `beautifulsoup4->bs4`, `python-telegram-bot->telegram`, `python-jose->jose`, `argon2-cffi->argon2`, `ag-ui-protocol->ag_ui`, `psycopg[pool]->psycopg_pool`, `django-treebeard->treebeard`), lockfiles (`uv.lock`, `Cargo.lock`, `package-lock.json`, `pnpm-lock.yaml`, feature-gated `go.sum`) read independently of source `exclude`, `@scope/pkg`, linked-workspace roots with `include_linked_lint: false`, scoped provenance (no workspace-global exemption), root PEP 621 manifests, `executionEnvironments[].extraPaths`, out-of-root subproject diagnostics, and cross-workspace `{% load ... %}` all pass contract matrices.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: lockfile-pypi-aliases-and-scoped-provenance
  title: Add PyPI distribution-to-import aliases, parse lockfiles independently of source exclude, preserve @scope/pkg, include linked-workspace roots, and remove workspace-global name exemptions
  status: completed
  evidence: 'Verified by Opus R3 arch_review (#2961) and Grok 4.7 high R3 impl_review: candidate 52f536d3, manifests:: 41/41, lang-go 5/5, Clippy -D warnings 0, lint/dup/dead_tails 0'
- subtask_ref: root-manifests-exec-envs-and-linked-exports
  title: Discover root PEP 621 manifests and out-of-root subproject diagnostics, support executionEnvironments[].extraPaths, and stitch cross-workspace template exports
  status: completed
  evidence: 'Verified by Opus R3 arch_review (#2961) and Grok 4.7 high R3 impl_review: candidate 52f536d3, registry.rs split (593+language_context.rs), executionEnvironments ordered, symlink glob checked, templates single-pass stem indexed'
receipt:
  run_id: LS-013-cross-repo-in-20261222131854-3532387-1
  node_cursor: root:lockfile-coords-manifests-and-cross-workspace-discovery.deliver
  gate_id: deliver
  worker_id: deliver-ls013-manifests-r3
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 52f536d31f9db09b0b14603e728878c0de77f4ad
  committed_oid: defe2288a039c6ad96ff3a72b1a288824852fa8a
  accepted_at: 2026-12-22T15:36:27.973Z
  need_proofs:
    lockfile-coords-manifests-and-cross-workspace-discovery.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/dependency_registry/language_context.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/languages/dependency_registry/provenance.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/scanner/discovery/ecosystems.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/scanner/discovery/model.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/mod.rs'' relates to ''crates/acdd-index/src/languages/dependency_registry/language_context.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/design_depth/universal.rs'' relates to ''crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs'' (7 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/html/render_context.rs'' relates to ''crates/acdd-index/src/linker/html/templates.rs'' (7 shared commits/callees)'
        execution_digest_salt: index_generation=29c0c95589b2ef8abe11fec35d42b709ebd2c40ddff1b3ce33feda886b138b53;live_files_digest=439e917273103cc9f714b80883559d07ecc80539e55c4d10d4b37f73384c1856
  rollup:
    verified_invariants:
      applicable:
      - 'INV-MANIFEST-COORDINATE-EXACT: Raw package coordinates, lockfile dependency graphs, linked-workspace roots, and scoped import provenance remain exact without workspace-global name exemptions.'
      verified: []
```

### task: visibility-model-and-framework-reachability

```yaml
task_ref: visibility-model-and-framework-reachability
target: Declare `VisibilityModel` (`PackageScoped` vs `FileAndBarrel`) with separate visibility and export-reachability capabilities, emit `EdgeKind::References` on workspace `ReceiverType` for `framework_magic` and locally imported argument objects, report only outer dead roots in `dead_tails` (credited in `phantom_tested`), and recognize declarative callbacks, bare decorators, external-base overrides, bodyless overload/Protocol defs, and dynamic-import test harnesses
scope:
- crates/acdd-index/src/languages/profile/
- crates/acdd-index/src/languages/manifests/
- crates/acdd-index/src/linker/rust/
- crates/acdd-index/src/linker/framework/
- crates/acdd-index/src/linker/facts/
- crates/acdd-index/src/linker/value_flow/
- crates/acdd-index/src/linker/semantic_context/
- crates/acdd-index/src/linker/resolution/mod.rs
- crates/acdd-index/src/db/lint/hygiene/dead_tails.rs
- crates/acdd-index/src/db/lint/hygiene/production_paths.rs
- crates/acdd-index/src/db/lint/hygiene/unused_public_api/
- crates/acdd-index/src/db/lint/design_depth/over_wide.rs
- crates/acdd-index/src/db/traversal/dead_tails/
- tests/languages/
extended_scope:
- path: crates/acdd-index/src/languages/programming/typescript
  reason: 'AC-4: VisibilityModel profile capability (language-free over_wide) and Python value/argument reference facts for framework_magic/argument objects and declarative callbacks; only extractors can produce them'
- path: crates/acdd-index/src/db/lint/catalog/embedded_examples.rs
  reason: AC-4 changes over_wide_visibility semantics for FileAndBarrel languages; the embedded python/typescript fail fixtures encode the old package-scoped behavior
- path: crates/acdd-index/src/languages/dependency_registry/language_context.rs
  reason: 'AC-4 external-base overrides: dead_tails must skip bases that framework manifests already model (class_hierarchy_receivers), which only the registry can list'
- path: crates/acdd-index/src/linker/resolution/imports.rs
  reason: 'AC-4 Rust scoped imports: re-exports of external crates reached through a workspace module are reported as missing_indexed_import; the coverage reason is chosen here'
- path: crates/acdd-index/src/languages/programming/python
  reason: 'Unblock AC-4 Python extractor items: CliRunner().invoke(app) References edge and dict/list callback references (TABLE/actions)'
- path: crates/acdd-index/src/languages/programming/javascript
  reason: 'Neon #2982 / Grok #2983: override LanguageProfile::visibility_model on JavaScript profile (INV-SHARED-CODE-LANGUAGE-FREE)'
- path: crates/acdd-index/src/languages/mod.rs
  reason: 'Opus #2986 / Grok #2987: break 11-module cycle by moving VisibilityModel lookup out of profile/visibility.rs to languages/mod.rs'
depends_on:
- file-roles-generated-stubs-and-rust-test-prefix
tags:
- default
invariants:
- 'INV-SHARED-CODE-LANGUAGE-FREE: Visibility tiers, framework-magic reference edges, and dead-tail entrypoint recognition come from `LanguageProfile` and manifests.'
acceptance_criteria:
- 'AC-4: `over_wide_visibility` checks only single-file-only symbols or unused barrel exports in `FileAndBarrel` languages without counting dead internal imports as live consumers; `framework_magic` emits `EdgeKind::References` for `CliConfig.model_validate` and `CliRunner().invoke(app)`; `dead_tails` reports only outer dead roots (stopping nested-function inflation) and names them in `phantom_tested`; bare decorators, external-base overrides, bodyless overload/Protocol defs, alias/subscript/return-closure references, declarative admin/ORM/URL callbacks, and `importlib.util.spec_from_file_location` harnesses are credited; and valid Rust scoped imports (e.g. `use LintCategory::{..}` unmasked by #2955 / #2958) resolve in `linker/rust/` with zero regression on `contextunity-acdd` (`arch.unresolved_import` back at <= 10).'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: profile-visibility-model-and-framework-refs
  title: Declare VisibilityModel on LanguageProfile, tighten over_wide_visibility, and emit References edges for framework_magic and argument objects
  status: completed
  evidence: 'Verified by Opus R3 arch_review and Grok 4.7 high R3 impl_review: VisibilityModel on LanguageProfile (enum-only visibility.rs), over_wide_visibility ignores dead internal imports/barrel re-exports, CliConfig.model_validate & CliRunner().invoke(app) emit References, arch.unresolved_import=0, visibility 7/7'
- subtask_ref: outer-dead-roots-and-declarative-entrypoints
  title: Emit only outer dead roots in dead_tails/phantom_tested and credit bare decorators, external-base overrides, bodyless defs, and dynamic-import harnesses
  status: completed
  evidence: 'Verified by Opus R3 arch_review and Grok 4.7 high R3 impl_review: outer dead roots + phantom_tested, from/import spec_from_file_location loaders, RowAdmin tuple_local & local_default callbacks, alias/subscript/return-closure, 0 errors/dups/dead_tails'
receipt:
  run_id: LS-013-cross-repo-in-20261222131854-3532387-1
  node_cursor: root:visibility-model-and-framework-reachability.deliver
  gate_id: deliver
  worker_id: deliver-ls013-visibility-r3
  claim_revision: 1
  contract_revision: 8
  candidate_tree: ae7f53ae3e6d2698a7859c21e03e6dbcce00ff32
  committed_oid: fce576cd1a848bfcc2ce5de3f406b366d2c196e8
  accepted_at: 2026-12-22T19:40:41.343Z
  need_proofs:
    visibility-model-and-framework-reachability.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (15 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.file_growth] crates/acdd-index/src/db/lint/catalog/embedded_examples.rs:942 — production lines 936 -> 942 (limit 800)'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/dead_tails/nodes.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/dead_tails/roots.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/profile/language_profile.rs:97 — new public callable `visibility_model`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/profile/language_profile.rs:101 — new public callable `dynamic_loader_callees`'
        - '[edit_pulse.new_public_symbol] crates/acdd-index/src/languages/profile/language_profile.rs:105 — new public callable `is_open_override`'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (14 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/linker/rust/forwarding/mod.rs'' relates to ''crates/acdd-index/src/linker/rust/linker_impl/imports.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/python/syntax_operations/routes.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=08da4d95a8107994e7216449079d340e416455656d5aae7eca2e9fbd6915867b;live_files_digest=1b87bc784cd831b51f4d758f96c4a7af26722f5666ffde53e38bdccf46b8bcdc
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SHARED-CODE-LANGUAGE-FREE: Visibility tiers, framework-magic reference edges, and dead-tail entrypoint recognition come from `LanguageProfile` and manifests.'
      verified: []
```

### task: structural-lint-guards-homonyms-and-block-duplicates

```yaml
task_ref: structural-lint-guards-homonyms-and-block-duplicates
target: Fix nested-type `intra_crate_type_homonym` (`Parent.Inner` for `class Meta`/`Config`), add cross-bucket subsumption (`>= 80%` overlap) to `duplicates.block`, add capability/entropy guards for `field_leak`, `test_only_param`, `pass_through`, and `signature_homonym`, recognize `sleep(0)`/`assert_outcomes`/`fail` in `test_strength`, and add sync/async parity + wording fix in `reuse_hint`
scope:
- crates/acdd-index/src/db/lint/syntax/
- crates/acdd-index/src/db/lint/design_depth/
- crates/acdd-index/src/db/lint/duplicates.rs
- crates/acdd-index/src/db/traversal/duplicates/similarity.rs
- crates/acdd-index/src/db/lint/hygiene/test_strength.rs
- crates/acdd-index/src/db/lint/hygiene/error_hygiene.rs
- tests/languages/
- tests/query_context/
extended_scope:
- path: crates/acdd-index/src/db/lint/syntax.rs
  reason: 'LS-013 blueprint review: split 894 LOC syntax.rs'
- path: crates/acdd-index/src/ast/visitor/integrity_facts.rs
  reason: 'LS-013 blueprint review: AC-5 integrity facts (820 LOC split guard)'
- path: crates/acdd-index/src/languages/programming/python/syntax_operations/grammar.rs
  reason: 'LS-013 blueprint review: AC-5 Python test_strength grammar'
- path: crates/acdd-index/src/languages/programming/python/mod.rs
  reason: 'AC-5: field_leak ORM exemption needs the Python profile attribute_roles to mark models.Model data carriers (profile capability, no language branch in db/lint)'
- path: crates/acdd-index/src/db/traversal/duplicates
  reason: 'AC-5: split 962-LOC similarity.rs along the block-window seam (INV-SPLIT-ALONG-DOMAIN-SEAMS) and carry async parity on DuplicateCandidate'
- path: crates/acdd-core/src/contracts/facts.rs
  reason: 'R2 finding #2974: declare the HAS_LOOP node-detail key so signature_homonym exempts only real guard loops'
- path: docs/architecture/modularity.md
  reason: syntax.rs -> syntax/ split moved two invariant source links
depends_on:
- file-roles-generated-stubs-and-rust-test-prefix
tags:
- default
invariants:
- 'INV-SHARED-CODE-LANGUAGE-FREE: Structural lint guards use profile capabilities, nesting keys, and entropy thresholds rather than hardcoded language branches.'
acceptance_criteria:
- 'AC-5: Nested inner types (`Model.Meta`, `Config`) key as `Parent.Inner` in `intra_crate_type_homonym`; `duplicates.block` subsumes overlapping sub-windows (`>= 80%` overlap across all members); `field_leak` exempts ORM/data-carrier models (`models.Model`/`@dataclass`/`BaseModel`); `test_only_param` exempts public library optional-default kwargs; `pass_through`/`signature_homonym` skip protocol/lifecycle overrides, `anonymous@` closures, standalone CLI `main`, and low-entropy 5–7 line guard loops; `test_strength` accepts `sleep(0)` yield and `assert_outcomes`/`fail`; and `reuse_hint` guards sync/async parity with corrected wording.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: homonym-nested-keys-and-block-subsumption
  title: Key nested inner types as Parent.Inner in intra_crate_type_homonym and add cross-bucket subsumption to duplicates.block
  status: completed
  evidence: 'Verified by Opus R3 arch_review and Grok 4.7 high R3 impl_review: nested Parent.Inner homonyms, >=80% block subsumption, syntax/ split (node_scan.rs/cognitive.rs/file_lines.rs), lint_guards 2/2, 0 findings on --changed'
- subtask_ref: capability-entropy-test-strength-and-reuse-hint-guards
  title: Add ORM/data-carrier, optional-kwarg, lifecycle/entropy guards, sleep(0)/assert_outcomes in test_strength, and sync/async guard in reuse_hint
  status: completed
  evidence: 'Verified by Opus R3 arch_review and Grok 4.7 high R3 impl_review: data-carrier field_leak, optional-kwarg test_only_param, override-only pass_through, has_loop guard loops, sleep(0)/assert_outcomes test_strength, sync/async reuse_hint'
receipt:
  run_id: LS-013-cross-repo-in-20261222131854-3532387-1
  node_cursor: root:structural-lint-guards-homonyms-and-block-duplicates.deliver
  gate_id: deliver
  worker_id: deliver-ls013-lintguards-r3
  claim_revision: 1
  contract_revision: 8
  candidate_tree: a46974ee515fe3fe9f7d1b86a24c41c90475e9ee
  committed_oid: f8585a35ba04827ffce06b1e5d8229c6a5c910ac
  accepted_at: 2026-12-22T18:17:54.061Z
  need_proofs:
    structural-lint-guards-homonyms-and-block-duplicates.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 99 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/design_depth/field_leak.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/syntax/cognitive.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/syntax/file_lines.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/syntax/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/lint/syntax/node_scan.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-index/src/db/traversal/duplicates/similarity/blocks.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/typescript/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/languages/programming/rust/mod.rs'' relates to ''crates/acdd-index/src/languages/programming/python/mod.rs'' (14 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/types/mod.rs'' relates to ''crates/acdd-index/src/db/lint/syntax/mod.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=fc720605303ffc1c2108a42acbe7031dad3fe8764e6e5c74df024f12ed3f63ce;live_files_digest=2883c00c35178e348903381f1ef7a57e487b8f723dfcf39b54dac0539b6185bb
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SHARED-CODE-LANGUAGE-FREE: Structural lint guards use profile capabilities, nesting keys, and entropy thresholds rather than hardcoded language branches.'
      verified: []
```
