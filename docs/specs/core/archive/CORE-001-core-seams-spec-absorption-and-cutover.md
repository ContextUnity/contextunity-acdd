---
id: CORE-001-core-seams-spec-absorption-and-cutover
title: Leaf acdd-core pure-Rust seams, workspace parallel scaffolding, CLI family split, acdd-spec absorption, and package rename to acdd
spec: contract
status: completed
track: core
binary: acdd-core
release: v0.10
supersedes: []
depends_on: []
guidance:
  hitl: pro
owners:
- Cargo.toml
- Cargo.lock
- crates/acdd-core/
- crates/acdd-cas/
- crates/acdd-gw/
- crates/acdd-ui/
- crates/acdd-spec/
- crates/acdd-index/
- crates/acdd-state/
- src/
- tests/
- docs/
- scripts/
- .acdd/lint/
- .acdd/workflows/
- .github/workflows/ci.yml
- install.sh
- INSTALL.md
- AGENTS.md
invariants:
- 'INV-CORE-LEAF: `crates/acdd-core` remains a zero-C-source, zero-SQLite, zero-Tree-sitter, zero-async, zero-`anyhow` pure-Rust leaf split into pure `core_pure` (vocabulary, `DiagCode`, `DepTaskTarget`, `DomainProvider` returning `Result<_, AcddError>`, pure `acdd_core::spec` models) and confined `core_host` (`fs/`, `git/` returning typed `GitError`, `platform/`, `config/loader`), while staying within `wide_directory <= 15` (`crates/acdd-core/src/` has 15 top-level entries after absorbing `spec/`).'
- 'INV-WORKSPACE-NO-SELF-DEV-CYCLE: No workspace crate declares a cyclic `path = "."` self `dev-dependency`; shared test harnesses activate strictly via `required-features = ["test-support"]` with explicit `--features test-support` / `--all-features` wiring in CI, workflows, and verification scripts so no integration test is silently skipped.'
- 'INV-CORE-PORTS-MODULAR: `crates/acdd-core/src/ports/`, `config/`, and `spec/` decompose along cohesive domain seams below configured file-size ceilings (`<= 600` prod LOC) with zero producer-only dead `pub` APIs (`dead_tails.unused_public_api` = 0).'
acceptance_criteria:
- 'AC-1: GIVEN pre-scaffolded `crates/acdd-{cas,gw,ui}` (`--version` via `std::env::args()`, frozen `Cargo.lock` external dependencies with zero `rusqlite` in `gw`/`ui`, Linux `cfg(target_os = "linux")` tray dependencies, `ignore`/`walkdir` for pure `acdd-core` walk), dual-glob `.acdd/lint/zones.yaml` (pre-declaring target `crates/acdd/{src,tests}/**`, `crates/acdd-code/src/{store,spectrum}/**`, `ports/wire/**`, and `contracts/guard/**` alongside transitional globs), updated `.acdd/lint/rules.yaml` (`ARCH-CLAP-SINGLE-OWNER`, `ARCH-SUBPROCESS-CONFINED`, `ARCH-WALK-SINGLE-OWNER`, `ARCH-READ-DIR-WALK-SINGLE-OWNER`), per-organ `.acdd/lint/rules-{code,state,cas,gw,ui}.yaml`, and data-driven `install.sh` / scripts / `spec_boundaries.rs`, WHEN `acdd validate`, `cargo metadata --locked`, and `cargo test --test commitment_integrity` run, THEN all workspace crates compile cleanly with 0 validation errors.'
- 'AC-2: GIVEN pure-Rust `.gitignore`/walk/sensitive-path/Markdown-link helpers in `acdd-core` (`fs/` + `markdown.rs`), split `src/cli/commands/` preserving all existing CLI parsing parity with git-style sibling binary delegation (`SIBLING_BINARY_MISSING`) and `acdd roadmap --current`, modular `ports/` (zero `RETIRED_MCP_TOOLS`), and split `config/` (`state_store` URI defaulting to `sqlite://...` with `state_db`, `DEBUG`, and `SpecConfig.path` compatibility plus `ACDD_STATE_STORE_URL` env override) + `ResolvedSubsystems(u16)`, WHEN pure walk/link checks (`walk.rs`, `specs_digest.rs`, `spec_collection.rs`, `docs_domain/mod.rs`, `docs_check.rs`) execute, THEN they import zero `acdd_index::scanner` or `acdd_index::docs::links` symbols and compile skip-globs once outside the walk loop (remaining `CodeMapReader`/`LintConfig`/`SymbolSelector` decoupling in `docs_domain` completes under `CODE-001`).'
- 'AC-3: GIVEN absorption of `crates/acdd-spec` into `crates/acdd-core/src/spec/` (updating `zones.yaml`, `rules.yaml`, `ADR 0001`, and `spec_boundaries.rs`), cross-crate `anyhow` removal & typed `DomainProvider`/`DepTaskTarget`/`GitError` migration, split `spec/deps/` and `spec/roadmap/`, removal of cyclic self `dev-dependencies` (with `--features test-support` wired in scripts/workflows/CI), and transitional root package rename to `acdd` (`doc = false` on `[[bin]] acdd` preserving `contextunity-acdd` release assets), WHEN `cargo test --test commitment_integrity`, `acdd lint --categories all`, `acdd docs check`, and `acdd validate` run, THEN all checks pass with 0 errors.'
required_skills:
- acdd
- contract-planning
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-28T03:35:06.863Z
  target_base: dev
  target_base_commit: b29139ce41fdaa288e5f72b9d8c02e5a76f2dd98
  task_receipts:
    absorb-acdd-spec-into-core:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:absorb-acdd-spec-into-core.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w2-spec
      claim_revision: 1
      contract_revision: 1
      candidate_tree: b6a8fdff7604038ff88a62a59c9a837c56581ea8
      committed_oid: 0a63c568e5cea8fa4e6b207f0cb8b0541bf2e441
      accepted_at: 2026-12-27T21:11:32.534Z
      need_proofs:
        absorb-acdd-spec-into-core.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 6/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=4203370b4d29b73a6b52c1668ce4911f78d66e4a;candidate=b6a8fdff7604038ff88a62a59c9a837c56581ea8;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1576 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.file_growth] crates/acdd-core/src/spec/deps.rs:1003 — production lines 998 -> 1003 (limit 1000)'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/spec/overlay.rs:115 — new public callable `max_spec_number`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/spec/overlay.rs:123 — new public callable `active_task_statuses_for_spec`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/spec/overlay.rs:133 — new public callable `resolve_active_run_dep`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/spec/overlay.rs:145 — new public callable `resolve_tombstone_dep`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/spec/overlay.rs:160 — new public callable `load_roadmap_active_runs`'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/roadmap_query_waves/multi_run_and_next.rs'' relates to ''crates/acdd-state/tests/state_integration/roadmap_query_waves/worktree_and_sync.rs'' (30 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/draft_and_start.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_e2e/claim_verify_archive.rs'' (30 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/roadmap_query_waves/overlay_and_dedup.rs'' relates to ''crates/acdd-state/tests/state_integration/roadmap_query_waves/worktree_and_sync.rs'' (29 shared commits/callees)'
            execution_digest_salt: index_generation=efb1e5a568977d04bede53aa5723d14ffc38505f6a17d8a4d7d04517c354c327;live_files_digest=83645e771a8cb49fb4325fcd3bb1d5894d1436dd510652922427962e01e18b46
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CORE-LEAF: `acdd_core::spec` owns frontmatter, `SpecDocument`, static validation, and roadmap DAG inside pure-Rust `acdd-core`; `crates/acdd-spec` is deleted; `.acdd/lint/{zones,rules}.yaml` fold `spec` cleanly into `core` (resolving `ARCH-ZONE-DAG-ACYCLIC` and updating `ARCH-INDEX-SPEC-ENTRY`, `ARCH-READ-DIR-WALK-SINGLE-OWNER`, and `ARCH-NO-HARDCODED-COLLECTION-NAMES`); and `crates/acdd-core/src/` remains `<= 15` entries.'
          verified:
          - INV-CORE-LEAF
        review_summary: 'refactor(core): absorb acdd-spec into acdd_core::spec and retire spec zone'
    cli-command-family-split-and-sibling-delegation:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:cli-command-family-split-and-sibling-delegation.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w1-cli
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 61e6ab3d8e5dc60f49336e414a57441fb9b5def8
      committed_oid: ae6d5b655f48c9c44fa4330805ef55d6c1948e44
      accepted_at: 2026-12-27T20:24:16.528Z
      need_proofs:
        cli-command-family-split-and-sibling-delegation.arch_review:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (6 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] src/cli/commands/code.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] src/cli/commands/delegate.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] src/cli/commands/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] src/cli/commands/present.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] src/cli/commands/state/args.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] src/cli/commands/state/mod.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''src/mcp/tools/code_tools/mod.rs'' relates to ''src/cli/dispatch_code.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/state_bridge/services.rs'' relates to ''src/cli/mod.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''src/cli/dispatch_state/gates.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=b512ad52de807ad058aec0481e4838757f7c33fde7b2a52a36a6a5035e8b1c59;live_files_digest=00d97ddcb51dbc6e04e7ba829fb8598e626a10c5b4a375d0463da31e175b83eb
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: `src/cli/mod.rs` and `src/cli/args.rs` decompose into cohesive command-family modules under `src/cli/commands/` below 600 prod LOC (`src/cli/` stays `<= 15` top-level entries) with unchanged CLI parsing parity.'
          verified:
          - INV-SPLIT-ALONG-DOMAIN-SEAMS
        review_summary: 'refactor(cli): split CLI command families and add sibling binary delegation'
    config-schema-split-and-subsystems-bitmask:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:config-schema-split-and-subsystems-bitmask.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w1-config
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 9bf9a85d82caa0e3aea3fa079cce20f6c2b84eaf
      committed_oid: f40f14d96898410ff1b96b6f53210713ba5ef5b5
      accepted_at: 2026-12-27T20:08:16.727Z
      need_proofs:
        config-schema-split-and-subsystems-bitmask.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 25/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=33830bd314d2f1643eef59a284201f20e0a649ef;candidate=9bf9a85d82caa0e3aea3fa079cce20f6c2b84eaf;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (28 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-core/src/config/limits.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/config/paths.rs:44 — new public callable `resolve_state_store_and_db`'
            - '[edit_pulse.new_file] crates/acdd-core/src/config/specs.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''tests/acdd/allow_baseline_and_seam_deferral.rs'' relates to ''tests/core/config_adapters.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/config_adapters.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/refs.rs'' relates to ''crates/acdd-core/src/config/specs.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=10b82ca2c59d98268cbd14ab24c07f50a650b9bed38cd4a8b82f4c0fe6c85ed0;live_files_digest=2be20fb2b6711085eaec4cb3b7aace167c6567b01ab353bb6ba96680cc7f55d9
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CORE-PORTS-MODULAR: `crates/acdd-core/src/config/` modules stay below 600 prod LOC, preserve live `acdd.yaml` keys (`DEBUG`, `specs.<col>.path`, `state_db`), wire `state_store` URI / `ACDD_STATE_STORE_URL` directly through `config/loader.rs` keeping remote credentials out of tracked `acdd.yaml`, and preserve `ResolvedSubsystems(u16)` preset parity.'
          verified:
          - INV-CORE-PORTS-MODULAR
        review_summary: 'refactor(core): split config/schema.rs, wire state_store URI, and widen ResolvedSubsystems(u16)'
    core-compiled-globs-and-confined-dir:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:core-compiled-globs-and-confined-dir.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w35-globs
      claim_revision: 1
      contract_revision: 1
      candidate_tree: fe5995e16bffb580c65011d6491fd3ae93802854
      committed_oid: e25136bc45790afe936ca53daeff323af8aaed32
      accepted_at: 2026-12-27T23:39:26.935Z
      need_proofs:
        core-compiled-globs-and-confined-dir.arch_review:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (28 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-core/src/fs/confined_dir.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:20 — new public callable `open`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:33 — new public callable `open_ro`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:38 — new public callable `read_utf8`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:43 — new public callable `read_bytes`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:76 — new public callable `nested_files_ignoring_for_globs`'
            - '[xray.cochange] untouched sibling ''src/state_bridge/spec_domain.rs'' relates to ''src/state_bridge/docs_domain/mod.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/typed_signals.rs'' relates to ''tests/core/docs_check.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/scope.rs'' relates to ''crates/acdd-core/src/path_policy.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=a8eff1b9c4f0cdc5957d93b5a1c2ffd8563f3f4978e12797dc3c6c725fb511e0;live_files_digest=0932e0f551935a79244494a6e2c3ac7b5d693486124091096236633aa5491c89
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CORE-PURE-FS-SEAMS: `CompiledGlobSet` in `crates/acdd-core/src/path_policy.rs` is the sole canonical owner of glob matching and directory-prefix probes (zero `any_glob_matches` / `any_spec_glob_matches` clones), and `ConfinedDir(CanonicalPath)` in `crates/acdd-core/src/fs/` binds confined reads to a canonical root with zero `unused_public_api` or `dead_tails`.'
          verified:
          - INV-CORE-PURE-FS-SEAMS
        review_summary: 'refactor(core): add CompiledGlobSet with walk pruning and ConfinedDir read facade'
    core-env-layout-and-config-typing:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:core-env-layout-and-config-typing.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w35-env
      claim_revision: 1
      contract_revision: 1
      candidate_tree: ed2f48db5fc9162a1b63ef8b0fb2f5132a81dbe3
      committed_oid: d29800a2ba5a6168f41369b98dbd9eba83ee5024
      accepted_at: 2026-12-27T23:30:09.367Z
      need_proofs:
        core-env-layout-and-config-typing.arch_review:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (15 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-core/src/config/env.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/config/env.rs:39 — new public callable `from_process`'
            - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/memory.rs'' relates to ''tests/acdd/spec_schemas/acceptance.rs'' (15 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/verification_and_git/quick_fix_reconcile.rs'' relates to ''tests/acdd/spec_schemas/acceptance.rs'' (15 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/allow_baseline_and_seam_deferral.rs'' relates to ''tests/acdd/spec_schemas/acceptance.rs'' (14 shared commits/callees)'
            execution_digest_salt: index_generation=18c40c10f654784cead3bdf238e9a6780d1fb67c77112b39d139b7ef3e205cc4;live_files_digest=a18ca8d210f9bc47ee72d7b3d6e69c8141ab2d819b5b54cf2de58380dca1bc29
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CORE-PORTS-MODULAR: Environment access in `crates/acdd-core/src/config/`, `src/telemetry.rs`, and `src/cli/hooks/mod.rs` flows through constructor-injected `AcddEnv`, layout paths derive from canonical `config/constants.rs` (`DEFAULT_FRAMEWORKS_DIR` + `Adapter.frameworks_dirs`), `adapter_version` and `RoadmapDisplayConfig.{badges,group_by}` are strictly typed, and dead `AdapterFile.workspaces` is deleted with zero `unused_public_api` or `over_wide_visibility`.'
          verified:
          - INV-CORE-PORTS-MODULAR
        review_summary: 'refactor(core): add AcddEnv, frameworks_dirs, and typed roadmap/adapter config'
    core-fs-cow-and-pure-doc-walk-seams:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:core-fs-cow-and-pure-doc-walk-seams.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w1-fs
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 6726f48e2fbc9fa1bcc82b8ec6ed1a8ce5a6c8b2
      committed_oid: 529f9f9c3e93f1849889fb1043e2e9ae5aad4720
      accepted_at: 2026-12-27T20:15:15.573Z
      need_proofs:
        core-fs-cow-and-pure-doc-walk-seams.arch_review:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (60 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-core/src/fs/walk.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:117 — new public callable `new`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:126 — new public callable `ignored_names`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:131 — new public callable `skips_entry`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:150 — new public callable `skips_rel_path`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:191 — new public callable `workspace_walk`'
            - '[xray.cochange] untouched sibling ''tests/core/typed_signals.rs'' relates to ''tests/core/docs_check.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/scope.rs'' relates to ''crates/acdd-core/src/path_policy.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/state_bridge/docs_domain/specs_check.rs'' relates to ''src/state_bridge/spec_collection.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=eda05129e85255a2b54007a0503c4c789ae2adc99d556185771f59a64ab4417b;live_files_digest=efdaf349bbcde6cfeb66812f26af212671992df359b10ca25270079c1185fe32
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CORE-PURE-FS-SEAMS: `.gitignore`-aware confined walking, sensitive-path checks, and pure Markdown link validation live in `acdd-core` with zero C sources or SQLite dependencies and zero unused public APIs (`clone_or_copy_confined` lands with its first production consumer in `CAS-001`).'
          verified:
          - INV-CORE-PURE-FS-SEAMS
        review_summary: 'refactor(core): move pure gitignore walk, sensitive-path, and Markdown link seams into acdd-core'
    core-git-worktree-and-clock-seams:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:core-git-worktree-and-clock-seams.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w35-git-clock
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 8e0c505163178148a21250ccd5ee92ef12bbca53
      committed_oid: 9df8fbe52173e3871da4649576501349f754085c
      accepted_at: 2026-12-27T23:29:34.952Z
      need_proofs:
        core-git-worktree-and-clock-seams.arch_review:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (16 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/git/mod.rs:32 — new public callable `list_owned_worktrees_info`'
            - '[edit_pulse.new_file] crates/acdd-core/src/git/worktree.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/git/worktree.rs:18 — new public callable `new`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/git/worktree.rs:23 — new public callable `head_oid`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/git/worktree.rs:30 — new public callable `resolve_commit`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/git/worktree.rs:36 — new public callable `resolve_tree`'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/verify/mod.rs'' relates to ''crates/acdd-state/src/usecases/commands/claim.rs'' (25 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/mod.rs'' relates to ''crates/acdd-state/src/usecases/commands/claim.rs'' (22 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/queries.rs'' relates to ''crates/acdd-state/src/usecases/commands/claim.rs'' (20 shared commits/callees)'
            execution_digest_salt: index_generation=cab91847e6b4070df7aa87e4a488e29171dfb0c53ab29544088ec0e8b0928956;live_files_digest=5a4edb4f8c64e0ef8af3ddd9634dbcd77c67ace89a78cd3482ab4d190504778b
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CORE-LEAF: `GitWorktree` in `crates/acdd-core/src/git/` provides typed `CommitOid`/`TreeOid`/`GitError` operations consumed live by `crates/acdd-state/src/git_ops/` and `src/mcp/server/worktree.rs`, and `Clock`/`SystemClock`/`FakeClock` in `crates/acdd-core/src/platform/clock.rs` replaces ambient wall-clock reads in `crates/acdd-state/src/usecases/commands/` with zero `unused_public_api`.'
          verified:
          - INV-CORE-LEAF
        review_summary: 'refactor(core): add typed GitWorktree facade and injected Clock seam'
    core-pure-typing-and-anyhow-removal:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:core-pure-typing-and-anyhow-removal.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w3-typing
      claim_revision: 1
      contract_revision: 3
      candidate_tree: fa750086d52baf49e7b4f03bf4a88b91cabb9457
      committed_oid: b5fbcacc4aae2bd0868e3ff250626ff2934b7386
      accepted_at: 2026-12-27T22:27:55.443Z
      need_proofs:
        core-pure-typing-and-anyhow-removal.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 23/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=5e7d549d681dd7985125ba6100ad8a6aaf74fc73;candidate=fa750086d52baf49e7b4f03bf4a88b91cabb9457;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (405 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/ids.rs:187 — new public callable `parse`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/ids.rs:197 — new public callable `as_str`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/ids.rs:205 — new public callable `task_ref`'
            - '[edit_pulse.new_file] crates/acdd-core/src/git/error.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/verify/mod.rs'' relates to ''crates/acdd-state/src/usecases/submit/freshness.rs'' (30 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/draft_and_start.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_e2e/claim_verify_archive.rs'' (30 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/cleanup_and_context.rs'' (29 shared commits/callees)'
            execution_digest_salt: index_generation=635f07079385e2df34836784e1836f7b71c918bf3ebd1342f08faae680db4e74;live_files_digest=0f062e62b9e0462e318805134f6403b7093f1727435909b248098fc4244b4167
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CORE-LEAF: `crates/acdd-core` has zero `anyhow` dependency or imports (`ARCH-V010-FOUNDATION-NO-ANYHOW`), zero manual 40/64-hex OID checks (`ARCH-V010-NO-MANUAL-HEX-OID-CHECK`), and zero `TaskRef::WHOLE_SPEC` / `CommandId::from_persisted` sentinels across the workspace.'
          verified:
          - INV-CORE-LEAF
        review_summary: 'refactor(core): drop anyhow from acdd-core/acdd-state, type DomainProvider/DepTaskTarget, and promote v0.10 ratchets'
    ports-domain-seam-split-and-wire-contracts:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:ports-domain-seam-split-and-wire-contracts.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w1-ports
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 0aa3b75c1b6d7c8924e79279cd36d5454f4b435f
      committed_oid: 894d4317b68c1ec745e05c12e0802d2f1a19645e
      accepted_at: 2026-12-27T19:56:39.011Z
      need_proofs:
        ports-domain-seam-split-and-wire-contracts.arch_review:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (17 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-core/src/ports/composite.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-core/src/ports/domain.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/items.rs'' relates to ''crates/acdd-core/src/ports/mod.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/common.rs'' relates to ''crates/acdd-core/src/ports/mod.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/lint_gate_and_docs_profile.rs'' relates to ''crates/acdd-core/src/ports/mod.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=38653aa666da713ffb886cb26004f15af83574d8b6ee7ea9c816beb660508a5a;live_files_digest=033db61d3a3eb18f02685168aa597b7fd1fcae10eb98129cc2fce5026fa6229a
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CORE-PORTS-MODULAR: Each module under `crates/acdd-core/src/ports/` owns one cohesive boundary below 600 prod LOC preserving existing re-exports with zero `RETIRED_MCP_TOOLS` shims and zero unused public APIs.'
          verified:
          - INV-CORE-PORTS-MODULAR
        review_summary: 'refactor(core): split ports/mod.rs by domain seam and remove RETIRED_MCP_TOOLS'
    remove-self-dev-cycles-and-rename-root-package:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:remove-self-dev-cycles-and-rename-root-package.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w4-rename
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 32e63e2ac5dc53949fd24f5454b965f7d080359c
      committed_oid: 0a77c607ac8900f3040148a2212a56a5d7528e03
      accepted_at: 2026-12-28T01:25:13.384Z
      need_proofs:
        remove-self-dev-cycles-and-rename-root-package.arch_review:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (18 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''tests/acdd/swarm/blackboard_and_ops.rs'' relates to ''tests/acdd/swarm/schema_and_storage.rs'' (23 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/swarm/concurrency_and_contention.rs'' relates to ''tests/acdd/swarm/handoff_and_worktrees.rs'' (23 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/git_ops/binary_and_failpoint.rs'' relates to ''tests/acdd/swarm/handoff_and_worktrees.rs'' (19 shared commits/callees)'
            execution_digest_salt: index_generation=08ebd2847ff2dcc25d221723a7e106391e27503afc1ece85effc1df40de1fc16;live_files_digest=6722cea1c093a4d62d6c6bc6edb34c744126c281b2c9448756d32be1bb7cc9a5
      rollup:
        verified_invariants:
          applicable:
          - 'INV-WORKSPACE-NO-SELF-DEV-CYCLE: Zero workspace manifests declare cyclic `path = "."` self `dev-dependencies`; `scripts/check-full-repo.sh`, `scripts/test-macos-ssh.sh`, `.acdd/workflows/default.yaml`, and `.github/workflows/ci.yml` pass `--features test-support` (and `failpoints` where needed) so no integration test is silently skipped; `cargo doc` builds cleanly without `acdd` lib/bin name collisions; and `src/` stays unmoved through Waves 1–3 ahead of `STATE-005` virtual-workspace conversion.'
          verified:
          - INV-WORKSPACE-NO-SELF-DEV-CYCLE
        review_summary: 'refactor(workspace): remove self dev-dependencies, wire test-support features, and rename root package to acdd'
    split-spec-deps-and-roadmap-render:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:split-spec-deps-and-roadmap-render.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w4-spec-split
      claim_revision: 1
      contract_revision: 1
      candidate_tree: a437884582d53cc54d05bbbe7f21d7ddee627224
      committed_oid: d8088b03fd24f138afba38fbd041a555fb63f65b
      accepted_at: 2026-12-28T00:40:40.885Z
      need_proofs:
        split-spec-deps-and-roadmap-render.arch_review:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-core/src/spec/deps/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-core/src/spec/deps/resolution.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-core/src/spec/deps/resolver.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-core/src/spec/deps/validation.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-core/src/spec/roadmap/render/fields.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-core/src/spec/roadmap/render/mod.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/spec/roadmap/graph.rs'' relates to ''crates/acdd-core/src/spec/roadmap/types.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/deps/external.rs'' relates to ''crates/acdd-core/src/spec/deps/resolver.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/deps/syntax.rs'' relates to ''crates/acdd-core/src/spec/deps/resolver.rs'' (6 shared commits/callees)'
            execution_digest_salt: index_generation=b35c04074b0aacc24cd795bab4096e83a0bd701b3833313fc0a236664a77fb22;live_files_digest=62cddc464ffa5dd49d12b0a0cc97a40d0f4578f87f2249d10b454c9ecdeebf2e
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CORE-PORTS-MODULAR: `spec/deps/` and `spec/roadmap/` decompose along cohesive `file_domains` seams below 600 prod LOC, and `roadmap/discovery` treats `archive/superseded/` `SpecStatus::Cancelled` tombstones as higher lifecycle precedence than stale `SpecStatus::Planned` copies in sibling worktrees.'
          verified:
          - INV-CORE-PORTS-MODULAR
        review_summary: 'refactor(spec): split deps/render by domain seam and type ArchivePlacement/SpecCopyOrigin'
    workspace-scaffold-and-parallel-seams:
      run_id: CORE-001-core-seams--20261227145616-1772730-1
      node_cursor: root:workspace-scaffold-and-parallel-seams.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w0-scaffold
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 7d95ccd2b403f2caf759e96e2b7c2e497caa8339
      committed_oid: 784edfcf291c8d19699d03493fcc2048f60f4a0b
      accepted_at: 2026-12-27T19:26:33.401Z
      need_proofs:
        workspace-scaffold-and-parallel-seams.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 15/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=ff214442a0da5c258fdc252767606268420a9faa;candidate=7d95ccd2b403f2caf759e96e2b7c2e497caa8339;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 144 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-cas/Cargo.toml:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-cas/src/lib.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-cas/src/main.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-gw/Cargo.toml:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-gw/src/lib.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-gw/src/main.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''docs/reference/mcp-tools.md'' relates to ''docs/reference/cli.md'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/validate.rs'' relates to ''tests/commitment_integrity/spec_boundaries.rs'' (6 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/catalog/embedded_examples.rs'' relates to ''docs/reference/cli.md'' (4 shared commits/callees)'
            execution_digest_salt: index_generation=0dcd33b36d798e6fbcb1dde885a08822838a114c96037d21237ddb7ad425d4f7;live_files_digest=d1211f6f0c769e9728186bd87cc6d6869f8cbc6ba57bba72e2c171466fd8b6fc
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CORE-LEAF: `crates/acdd-core/Cargo.toml` admits only pure-Rust leaf dependencies (`ignore`/`walkdir`/`pulldown-cmark` for pure walking & Markdown links, and `rustix`/`libc` strictly for confined CoW reflinks); `crates/acdd-gw` and `crates/acdd-ui` declare zero `rusqlite` or SQL dependencies; `.acdd/lint/rules.yaml` pre-admits pure-FS walking in `crates/acdd-core/src/fs/**`, sibling delegation in `src/cli/commands/delegate.rs`, and sibling binary `cli/**` owners under `ARCH-CLAP-SINGLE-OWNER`; and `.acdd/lint/rules-*.yaml` enforces leaf, DAG, `INV-STATE-STORE-CONFINED`, and zero-`rusqlite` `gw`/`ui` boundary checks.'
          verified:
          - INV-CORE-LEAF
        review_summary: 'chore(workspace): scaffold acdd-{cas,gw,ui}, frozen deps, and lint/install seams'
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-LEAF: `crates/acdd-core/Cargo.toml` admits only pure-Rust leaf dependencies (`ignore`/`walkdir`/`pulldown-cmark` for pure walking & Markdown links, and `rustix`/`libc` strictly for confined CoW reflinks); `crates/acdd-gw` and `crates/acdd-ui` declare zero `rusqlite` or SQL dependencies; `.acdd/lint/rules.yaml` pre-admits pure-FS walking in `crates/acdd-core/src/fs/**`, sibling delegation in `src/cli/commands/delegate.rs`, and sibling binary `cli/**` owners under `ARCH-CLAP-SINGLE-OWNER`; and `.acdd/lint/rules-*.yaml` enforces leaf, DAG, `INV-STATE-STORE-CONFINED`, and zero-`rusqlite` `gw`/`ui` boundary checks.'
      - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: `src/cli/mod.rs` and `src/cli/args.rs` decompose into cohesive command-family modules under `src/cli/commands/` below 600 prod LOC (`src/cli/` stays `<= 15` top-level entries) with unchanged CLI parsing parity.'
      - 'INV-CORE-PURE-FS-SEAMS: `.gitignore`-aware confined walking, sensitive-path checks, and pure Markdown link validation live in `acdd-core` with zero C sources or SQLite dependencies and zero unused public APIs (`clone_or_copy_confined` lands with its first production consumer in `CAS-001`).'
      - 'INV-CORE-PORTS-MODULAR: Each module under `crates/acdd-core/src/ports/` owns one cohesive boundary below 600 prod LOC preserving existing re-exports with zero `RETIRED_MCP_TOOLS` shims and zero unused public APIs.'
      - 'INV-CORE-PORTS-MODULAR: `crates/acdd-core/src/config/` modules stay below 600 prod LOC, preserve live `acdd.yaml` keys (`DEBUG`, `specs.<col>.path`, `state_db`), wire `state_store` URI / `ACDD_STATE_STORE_URL` directly through `config/loader.rs` keeping remote credentials out of tracked `acdd.yaml`, and preserve `ResolvedSubsystems(u16)` preset parity.'
      - 'INV-CORE-LEAF: `acdd_core::spec` owns frontmatter, `SpecDocument`, static validation, and roadmap DAG inside pure-Rust `acdd-core`; `crates/acdd-spec` is deleted; `.acdd/lint/{zones,rules}.yaml` fold `spec` cleanly into `core` (resolving `ARCH-ZONE-DAG-ACYCLIC` and updating `ARCH-INDEX-SPEC-ENTRY`, `ARCH-READ-DIR-WALK-SINGLE-OWNER`, and `ARCH-NO-HARDCODED-COLLECTION-NAMES`); and `crates/acdd-core/src/` remains `<= 15` entries.'
      - 'INV-CORE-LEAF: `crates/acdd-core` has zero `anyhow` dependency or imports (`ARCH-V010-FOUNDATION-NO-ANYHOW`), zero manual 40/64-hex OID checks (`ARCH-V010-NO-MANUAL-HEX-OID-CHECK`), and zero `TaskRef::WHOLE_SPEC` / `CommandId::from_persisted` sentinels across the workspace.'
      - 'INV-CORE-PURE-FS-SEAMS: `CompiledGlobSet` in `crates/acdd-core/src/path_policy.rs` is the sole canonical owner of glob matching and directory-prefix probes (zero `any_glob_matches` / `any_spec_glob_matches` clones), and `ConfinedDir(CanonicalPath)` in `crates/acdd-core/src/fs/` binds confined reads to a canonical root with zero `unused_public_api` or `dead_tails`.'
      - 'INV-CORE-PORTS-MODULAR: Environment access in `crates/acdd-core/src/config/`, `src/telemetry.rs`, and `src/cli/hooks/mod.rs` flows through constructor-injected `AcddEnv`, layout paths derive from canonical `config/constants.rs` (`DEFAULT_FRAMEWORKS_DIR` + `Adapter.frameworks_dirs`), `adapter_version` and `RoadmapDisplayConfig.{badges,group_by}` are strictly typed, and dead `AdapterFile.workspaces` is deleted with zero `unused_public_api` or `over_wide_visibility`.'
      - 'INV-CORE-LEAF: `GitWorktree` in `crates/acdd-core/src/git/` provides typed `CommitOid`/`TreeOid`/`GitError` operations consumed live by `crates/acdd-state/src/git_ops/` and `src/mcp/server/worktree.rs`, and `Clock`/`SystemClock`/`FakeClock` in `crates/acdd-core/src/platform/clock.rs` replaces ambient wall-clock reads in `crates/acdd-state/src/usecases/commands/` with zero `unused_public_api`.'
      - 'INV-CORE-PORTS-MODULAR: `spec/deps/` and `spec/roadmap/` decompose along cohesive `file_domains` seams below 600 prod LOC, and `roadmap/discovery` treats `archive/superseded/` `SpecStatus::Cancelled` tombstones as higher lifecycle precedence than stale `SpecStatus::Planned` copies in sibling worktrees.'
      - 'INV-WORKSPACE-NO-SELF-DEV-CYCLE: Zero workspace manifests declare cyclic `path = "."` self `dev-dependencies`; `scripts/check-full-repo.sh`, `scripts/test-macos-ssh.sh`, `.acdd/workflows/default.yaml`, and `.github/workflows/ci.yml` pass `--features test-support` (and `failpoints` where needed) so no integration test is silently skipped; `cargo doc` builds cleanly without `acdd` lib/bin name collisions; and `src/` stays unmoved through Waves 1–3 ahead of `STATE-005` virtual-workspace conversion.'
      verified:
      - INV-CORE-LEAF
      - INV-SPLIT-ALONG-DOMAIN-SEAMS
      - INV-CORE-PURE-FS-SEAMS
      - INV-CORE-PORTS-MODULAR
      - INV-WORKSPACE-NO-SELF-DEV-CYCLE
    decisions:
    - |-
      ARCHITECTURAL DECISION — CORE-001 Blueprint (Generation 3, 9 tasks across 5 strictly disjoint waves):

      All 8 pre-blueprint blockers (#3630) are resolved in CORE-001 rev 3:
      1. Wave 0 (`workspace-scaffold-and-parallel-seams`) lands alone as the workspace/lint/manifest authority seam: scaffolds `crates/acdd-{cas,gw,ui}` (`--version` via `std::env::args()`, zero `rusqlite` in `gw`/`ui`, Linux-cfg `landlock`/`ksni`/`notify-rust`), freezes external `Cargo.lock` deps (incl. pure-Rust `ignore`/`walkdir`/`pulldown-cmark` + CoW `rustix`/`libc` in `acdd-core` and default `store-sqlite = ["dep:rusqlite"]` in `acdd-state`), updates `.acdd/lint/{zones,rules}.yaml` + per-organ `rules-{code,state,cas,gw,ui}.yaml`, updates `ADR 0001` and `spec_boundaries.rs`, and makes `install.sh` (incl. macOS ad-hoc codesign across 5 binaries) and verification scripts data-driven.
      2. Wave 1 fans out across 4 strictly disjoint tasks:
         - `cli-command-family-split-and-sibling-delegation`: folds `src/cli/args.rs` into `src/cli/commands/` (keeping `src/cli/` <= 14/15 entries), flattens `State(state::StateCommand)` for downstream `STATE-002`/`STATE-003` disjointness, preserves 100% CLI parsing parity, wires `acdd roadmap --current`, adds typed `ErrorCode` variants (`SiblingBinaryMissing`, `GuardIsolationUnavailable`, `CodeProviderVersionSkew`, `AmbiguousSelector`), and delegates sibling binaries via `src/cli/commands/delegate.rs`.
         - `core-fs-cow-and-pure-doc-walk-seams`: moves `.gitignore` walk, sensitive-path policy, and pure Markdown link validation into `acdd_core::{fs,path_policy,file_roles,markdown}`, delegates `acdd-index/{scanner,docs::links,db/source}`, and removes `acdd_index::{scanner,docs::links}` from the 5 host files with precompiled skip-globs in `specs_digest.rs` (leaving `CodeMapReader`/`LintConfig`/`SymbolSelector` decoupling to `CODE-001`).
         - `ports-domain-seam-split-and-wire-contracts`: splits `crates/acdd-core/src/ports/mod.rs` (<= 600 prod LOC/file) preserving re-exports and deletes dead `RETIRED_MCP_TOOLS`.
         - `config-schema-split-and-subsystems-bitmask`: splits `crates/acdd-core/src/config/schema.rs` (incl. `config/limits.rs`), preserves `DEBUG`, `SpecConfig.path`, and `checkout_only`, wires `state_store` URI (`sqlite://` default, `state_db` compat) + `ACDD_STATE_STORE_URL`, deletes `SubsystemId::Memory`, and widens `ResolvedSubsystems` to `u16`.
      3. Wave 2 (`absorb-acdd-spec-into-core`) absorbs `crates/acdd-spec` into `crates/acdd-core/src/spec/` (landing `crates/acdd-core/src/` at exactly 15/15 entries; `ports/wire/**` and `contracts/guard/**` remain nested), narrows `SpecRuntimeOverlay` into role ports, and atomically folds `spec` into `core` across `zones.yaml`, `rules.yaml`, `rules-v010-migration.yaml`, `default.yaml`, `ADR 0001`, and `spec_boundaries.rs`.
      4. Wave 3 (`core-pure-typing-and-anyhow-removal`) removes `anyhow` from `acdd-core` and `acdd-state`, migrates `DomainProvider` to `Result<_, AcddError>`, replaces `TaskRef::WHOLE_SPEC` with `DepTaskTarget`, deletes `CommandId::from_persisted` and `AcddError::from_anyhow`, retires legacy `eligible_roots`/`doc_roots`/`excluded_*_names` aliases, replaces manual hex OID checks in `git/{blobs,history,mod}.rs`, and promotes `ARCH-V010-NO-MANUAL-HEX-OID-CHECK` to `error`. Note for Wave 3 builder: `crates/acdd-index/src/db/cache.rs:72-95` (`busy_on_timeout(anyhow::Error)`) consumes `platform::lock::acquire_{exclusive,shared}_bounded`; extend scope cleanly to that 1 file inside `owners: crates/acdd-index/` (zero sibling tasks in Wave 3).
      5. Wave 4 fans out across 2 disjoint tasks: `split-spec-deps-and-roadmap-render` (splits `deps.rs` and `roadmap/render.rs` along `file_domains` clusters and ranks `archive/superseded` `SpecStatus::Cancelled` tombstones above sibling `Planned` copies) and `remove-self-dev-cycles-and-rename-root-package` (drops `path = "."` self dev-deps with `required-features = ["test-support"]` + `--features test-support`/`failpoints` wired in scripts, `default.yaml`, and `ci.yml`, and renames root package to `acdd` with `doc = false` on bin `acdd` while preserving `contextunity-acdd` release assets).
      6. Consumer-first seam discipline: zero producer-only `pub` APIs (`dead_tails.unused_public_api` = 0); `clone_or_copy_confined` (`CAS-001`), `CodeRequest`/`CodeResponse`/`ENGINE_SCHEMA_VERSION`/`policy()`/`Adapter.{milestones,plans}` (`CODE-001`), `SymbolKeyHash`/`OverlayGen` (`CODE-002`), `ClaimRev`/`WriteSeq`/`StateNotifier`/snapshot DTOs (`STATE-001..003`), `contracts/guard/` (`SEC-001`), and `ports/wire/` (`GW-001`) land with their first live consumers.
    - '{"approved_max_net_loc": 4100, "reason": "Verified Cargo.lock accounts for ~3632 net lines from approved v0.10 workspace frozen dependencies; non-Cargo.lock production/scaffold changes are ~415 net LOC (within 460 budget), zero parallel walkers or duplicated owners."}'
    - 'Re #3651 (crates/acdd-core/src/errors.rs:451): strengthened the test body to exercise both default effective_diag_code() == "COMMAND_UNBOUND" AND .with_diag_code("CUSTOM_DIAG") -> effective_diag_code() == "CUSTOM_DIAG" alongside Display and exit_code(). However, renaming the test function to acdd_error_display_and_diag_code_override causes acdd verify (lint.lint) to fail closed with: [syntax.weakened_assertion] crates/acdd-core/src/errors.rs:457: test ''crates.acdd-core.src.errors.tests.acdd_error_display_and_anyhow_downcast'' weakened vs 0a63c568e5cea8fa4e6b207f0cb8b0541bf2e441 (test removed). Retained the original test symbol name to satisfy syntax.weakened_assertion (0 errors) while closing the tautological assertion defect; renaming the symbol can be done in a follow-up once this task''s baseline advances.'
    - 'Wave 3.5 blueprint decision addendum @ b5fbcacc4 (supersedes blocker #3656, extends decision #3631): All 3 new parallel Wave 3.5 tasks (core-compiled-globs-and-confined-dir [420 LOC], core-env-layout-and-config-typing [460 LOC], core-git-worktree-and-clock-seams [440 LOC]) are verified strictly disjoint, wide_directory-safe (crates/acdd-core/src stays 15/15; fs 11->12, config 12->13, git 6->7, platform 5->6), and zero unused_public_api / over_wide_visibility. Key seams: (3.5A) pure CompiledGlobSet in core_pure path_policy.rs + ConfinedDir(CanonicalPath) in fs/ consumed live by docs_domain/specs_digest/docs_check while retaining fs::atomic::atomic_write for 11 out-of-scope callers; (3.5B) constructor-injected AcddEnv in config/env.rs wired live into config/{loader,memory_budget,paths}.rs plus cross-crate consumers src/telemetry.rs & src/cli/hooks/mod.rs, pub(crate) DEFAULT_FRAMEWORKS_DIR + pub Adapter.frameworks_dirs, scalar-to-string deserialize_with for adapter_version Option<String> preserving integer YAML fixtures, typed RoadmapDisplayConfig.{badges,group_by} propagated cleanly through spec/types.rs, spec/roadmap/, src/format/roadmap.rs, src/cli/dispatch_state/lifecycle.rs, and spec_schemas/{roadmap,config,acceptance}.rs, deleting only dead AdapterFile.workspaces while preserving live Adapter.{owners,aliases}; (3.5C) typed GitWorktree facade in git/ consumed live by acdd-state/src/git_ops/ + src/mcp/server/worktree.rs migrating off manual git worktree list onto list_owned_worktrees_info, and Clock/SystemClock/cfg(test-support) FakeClock held on StateEngine in acdd-state/src/usecases/mod.rs and threaded into commands/{start,task_ops,claim,run_ops}.rs.'
    - '{"decision": "Strike Finding 2 of #3668 (graph.rs 824 LOC & discovery.rs 770 LOC split) as out of task target scope: CORE-001 task target explicitly scopes only deps.rs (998 LOC) and roadmap/render.rs (862 LOC) splits under max_net_loc=380. Finding 1 of #3668 (archive/superseded/ files skipped by archive collector before copy_priority_key) is a real HIGH defect and MUST be fixed end-to-end with a real discovery/roadmap test (extend scope to crates/acdd-core/src/config/specs.rs if needed)."}'
    - '{"decision": "On #3675: Wave 4B MUST fix all 6 in-scope findings (AGENTS.md:68 broken acdd-spec link + --all-features doc updates, default.yaml mapping for crates/acdd-state/Cargo.toml -> state_integration, commitment_integrity test enforcing zero path=\".\" self dev-dependencies killing Mutation #4, unit test for eval_cfg_is_test_only feature=\"test-support\" killing Mutation #5, rustfmt on all 33 changed test files, and tests/AGENTS.md:43). Pre-existing out-of-scope docs/ and crates/acdd-{state,index,lint}/AGENTS.md links remain owned by reconcile (#3637, #3644, #3649)."}'
    deferred_findings:
    - |-
      DEFERRED (owner: reconcile / pre-handoff documentation scan) from task:ports-domain-seam-split-and-wire-contracts:arch_review: Splitting crates/acdd-core/src/ports/mod.rs into domain.rs and composite.rs (and deleting RETIRED_MCP_TOOLS) leaves 8 workspace-wide docs.broken_symbol_claim lint errors and 2 stale RETIRED_MCP_TOOLS prose references in out-of-scope docs (diff-scoped lint passes 0 errors, and task Negative Boundaries prohibit touching docs/):
      - docs/adr/0004-domain-provider-spi-and-plugin-tools.md:22,28,34 -> update [DomainProvider]/[DomainContextReq]/[DomainTaskScope] links to ports/domain.rs, [CompositeDomainProvider] to ports/composite.rs; line 35 remove RETIRED_MCP_TOOLS prose.
      - docs/architecture/domain-extensions.md:8,30,177 -> update [DomainProvider] links to ports/domain.rs, [is_builtin_mcp_tool] to ports/composite.rs; line 177 remove RETIRED_MCP_TOOLS prose.
      - docs/reference/tasks.md:14 -> update [DomainProvider] link to ports/domain.rs.
      - Optional prose alignment: docs/reference/workflows.md:255 and docs/adr/0015-retrospective-memory-and-diff-aware-context.md:68 mention ports/mod.rs.
      Must be reconciled before workspace-wide acdd lint --categories all at run_tests.
    - |-
      DEFERRED (owner: reconcile / Wave 3 protected lint config update) from task:config-schema-split-and-subsystems-bitmask:arch_review:
      Splitting `crates/acdd-core/src/config/schema.rs` moved pure schema types into `crates/acdd-core/src/config/limits.rs` and `crates/acdd-core/src/config/specs.rs`. Both new files are 100% pure (zero I/O), but `.acdd/lint/zones.yaml` (protected path outside Wave 1 scope) only lists `crates/acdd-core/src/config/schema.rs` under `core_pure`. Add `crates/acdd-core/src/config/limits.rs` and `crates/acdd-core/src/config/specs.rs` to `core_pure` in `.acdd/lint/zones.yaml` so `ARCH-CORE-PURE-NO-IO` continues enforcing purity on all split config schema modules.
    - |-
      DEFERRED (owner: reconcile / pre-handoff documentation scan; downstream CODE-001 for shim retirement) from task:core-fs-cow-and-pure-doc-walk-seams:arch_review:
      1. Out-of-scope workspace-wide `ARCH-DOCS-INTEGRITY-STRICT` stale symbol links (4 errors on unfiltered `acdd lint --categories all`, 0 errors on diff-scoped lint) caused by moving walk and Markdown link owners from `acdd-index` to `acdd-core` (`docs/` is outside this Wave 1 task scope):
         - `docs/adr/0001-crate-dag-and-layer-boundaries.md:62`: update `[collect_link_errors]` link target from `crates/acdd-index/src/docs/links.rs` to `crates/acdd-core/src/markdown.rs` and update `INV-HOST-PARSER-FREE` prose ("Markdown link verification lives in `crates/acdd-core`").
         - `docs/architecture/modularity.md:119`: update `[workspace_files_ignoring]`, `[workspace_files]`, and `[PathPatterns]` link targets from `crates/acdd-index/src/scanner/traverse.rs` to `crates/acdd-core/src/fs/walk.rs` and update `INV-CANONICAL-WALK-OWNER` prose to name `acdd_core::fs::walk` alongside `acdd_index::scanner`.
      2. Out-of-scope router/lint-text alignment for `reconcile`:
         - `crates/acdd-core/AGENTS.md` and `crates/acdd-index/AGENTS.md` (and `src/AGENTS.md:32`): update crate routers to reflect `acdd_core::{fs::walk, markdown}` ownership and moved `docs/links.rs`.
         - `.acdd/lint/rules.yaml:93-94,139-140`: refresh `ARCH-WALK-SINGLE-OWNER` / `ARCH-READ-DIR-WALK-SINGLE-OWNER` message/fix text from `acdd_index::scanner` to `acdd_core::fs::walk`.
      3. Out-of-scope re-export/stub retirement for `CODE-001` (currently required for out-of-scope callers `src/state_bridge/worktree_scope.rs`, `tests/core/scanner_guard_limits.rs`, `tests/query_context/diagnostics_and_source/analyze_modes.rs`, and `crates/acdd-index/src/docs/mod.rs:1` `pub mod links;`):
         - Delete empty stub `crates/acdd-index/src/docs/links.rs` + `pub mod links;` in `crates/acdd-index/src/docs/mod.rs:1`, remove thin `crates/acdd-index/src/scanner/traverse.rs` and `pub use` re-exports in `crates/acdd-index/src/scanner/mod.rs:28` / `crates/acdd-index/src/db/source.rs:6` once all out-of-scope callers migrate directly to `acdd_core::fs::walk`.
    - 'Non-blocking arch_review follow-ups: (1) tests/core/git_worktrees.rs:595 - replace the c1-or-is_some check with equality against wt.head_oid(); c1 is no longer HEAD. (2) Wave 4: remove unused chrono from crates/acdd-state/Cargo.toml:20. (3) 12 workspace docs symbol-claim lint errors (ADR 0004, domain-extensions.md, modularity.md, reference/cli.md, reference/tasks.md) need an owner before run_tests; not caused by files in this task. (4) list_owned_worktrees_info runs several Git probes per worktree on MCP name lookup; batch in that owner if measurable.'
    - 'Non-blocking arch_review notes (3.5B): (1) schema.rs deserialize_optional_scalar_string visit_f64 uses f64::to_string, so adapter_version: 1.0 is stored as "1" (installed binary: "1.0"); 1 and 1.0 become indistinguishable. Fix: format through serde_json::Number, or reject floats. (2) tests/core/config_adapters.rs ends with an assertion-free AcddEnv::from_process() call; drop it or assert on a constructed AcddEnv. (3) AcddEnv.run/workspace_root/hostname have no reader yet; acdd-state usecases/lifecycle/io.rs:42 still reads HOSTNAME directly (outside this scope). (4) docs/reference/configuration.md needs frameworks_dirs in the documentation scan.'
    - 'Optional, non-blocking, from code reading only (not reproduced). visit_archived_specs (crates/acdd-core/src/spec/discovery/archive.rs:399) sorts disk entries by placement per collection, while the Git path sorts across all collections. The lazy resolve_archived_dep path (archived_specs: None, crates/acdd-state/src/usecases/deps/external.rs:592) stops at the first ID match, so in a non-Git workspace a superseded tombstone in an earlier collection could win over a direct archive with the same ID in a later collection. collect_archived_specs consumers are not affected. Also for polish: cargo fmt --all --check reports diffs in contracts/ids.rs and git/{blobs,history,repo}.rs, untouched by this task.'
    - 'For reconcile (same class as TESTS.md in #3675 finding 6): commands without feature flags remain at tests/AGENTS.md:39 and tests/acdd/AGENTS.md:12 (''cargo test -p acdd-state'' silently skips state_integration; add --features test-support,failpoints) and tests/AGENTS.md:70-75 (''cargo test --test languages|linker'' errors; add --features test-support). Also: this run''s profile.resolved.yaml predates the default.yaml mapping for crates/acdd-state/Cargo.toml, so its build logs do not run state_integration; it was run by hand (172 passed).'
  metrics_summary:
    decisions_count: 6
    deferred_findings_count: 7
    failed_traces: 16
    passed_traces: 40
    task_receipts_count: 12
    tasks_cancelled: 0
    tasks_completed: 12
    tasks_total: 12
    total_claims: 94
    total_review_cycles: 11
    total_traces: 70
---

# CORE-001: Leaf `acdd-core` pure-Rust seams, workspace parallel scaffolding, CLI family split, `acdd-spec` absorption, and package rename to `acdd`

`CORE-001` establishes the Wave 0 pure-Rust leaf foundation and parallel-safety scaffold ([ADR 0013](../../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md), [ADR 0018](../../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0019](../../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md), [ADR 0021](../../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md)) so downstream `CODE`, `STATE`, `CAS`, `SEC`, `GW`, and `UI` tracks execute concurrently without `Cargo.toml`, `zones.yaml`, `rules*.yaml`, `src/cli/`, or `install.sh` collisions.

## Quantified Baseline and Target

| Surface | Baseline | Target after `CORE-001` |
|---|---|---|
| Workspace crates & `Cargo.lock` churn | 5 pre-cutover crates (`acdd-core`, `acdd-spec`, `acdd-lint`, `acdd-index`, `acdd-state`, `.`); 9 downstream specs mutate `Cargo.toml` / `Cargo.lock` | `crates/acdd-{cas,gw,ui}` pre-scaffolded (`--version`), `Cargo.lock` stabilized in Wave 0, and `crates/acdd-spec` absorbed into `crates/acdd-core/src/spec/` (`-1` intermediate crate, `crates/acdd-core/src/` at `15/15`) |
| Root `src/` pure-FS walk & Markdown link coupling | `5` host files import `acdd_index::scanner` or `acdd_index::docs::links` (`docs_domain/{mod,walk}.rs`, `spec_collection.rs`, `specs_digest.rs`, `docs_check.rs`) | `0` `acdd_index::scanner` / `acdd_index::docs::links` imports (routed through `acdd-core`, with precompiled skip-globs in `specs_digest.rs`; remaining `CodeMapReader`/`LintConfig`/`SymbolSelector` decoupling finishes in `CODE-001`) |
| Oversized monoliths (`src/cli/`, `acdd-core`, `acdd-spec`) | `ports/mod.rs` (`1,492` LOC), `src/cli/mod.rs` (`1,113` LOC), `config/schema.rs` (`1,043` LOC), `deps.rs` (`998` LOC), `src/cli/args.rs` (`986` LOC), `roadmap/render.rs` (`862` LOC) | All decomposed modules `<= 600` prod LOC along cohesive domain seams; `crates/acdd-core` free of `anyhow` (`0` hits) |
| Cyclic self `dev-dependencies` & root package name | Root + `acdd-state` declare `path = "."` self `dev-dependencies`; root package is `contextunity-acdd` | `0` cyclic self `dev-dependencies` (with `--features test-support` wired in scripts/workflows/CI); root package builds as `acdd` (`doc = false` on bin `acdd`) with `contextunity-acdd` release assets preserved |

## Consumer-First Seam Ownership (Zero `unused_public_api`)

To satisfy `dead_tails.unused_public_api` and `arch.design_depth.over_wide_visibility` (`severity: error`), `CORE-001` does **not** add producer-only `pub` types without a live cross-crate caller in Wave 0. Those seams land alongside their first real production consumers:

- `clone_or_copy_confined` (`crates/acdd-core/src/fs/cow.rs`) -> `CAS-001` (`CODE-002` consumes `clone_or_copy_confined` in Wave 2 via dependency on `CAS-001`), while `CasDigest` lives inside `crates/acdd-cas/src/` (keeping `crates/acdd-core/src/contracts/` owned solely by `SEC-001` in Wave 1).
- `CodeRequest` / `CodeResponse` closed RPC enums, integer `ENGINE_SCHEMA_VERSION`, `PersistedAdapterPolicy` (`policy()`), and `Adapter.{milestones,plans}` cleanup -> `CODE-001`.
- `SymbolKeyHash` / `OverlayGen` -> `CODE-002`.
- `ClaimRev` / `WriteSeq`, `StateNotifier`, and JSON snapshot / active-claim DTOs -> `STATE-001` (`crates/acdd-state/src/observability/`) / `STATE-002` / `STATE-003`.
- `TaintClass` / `GuardVerdict` / `GuardEffect` (`crates/acdd-core/src/contracts/guard/`) -> `SEC-001`.
- L4 binary `wire/` framing (`crates/acdd-core/src/ports/wire/`) -> `GW-001`.

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0018](../../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | `acdd-core` absorbs `acdd-spec` as `acdd_core::spec`, remains pure Rust (zero compiled C, zero SQLite, zero async, zero Tree-sitter), removes cyclic self `dev-dependencies`, pre-scaffolds `crates/acdd-{cas,gw,ui}` (with zero `rusqlite` in `gw`/`ui`), pre-declares `crates/acdd/{src,tests}/**` target globs alongside transitional globs (leaving `src/` unmoved through Waves 1–3), and renames the transitional root package to `acdd` (`doc = false` on `[[bin]] acdd`, retaining `contextunity-acdd` release assets) ready for `STATE-005` virtual-workspace consolidation into `crates/acdd/`. |
| [ADR 0019](../../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md) | Freezes CoW syscall dependencies (`rustix`/`libc`) in `Cargo.lock` so `CAS-001` lands `acdd_core::fs::clone_or_copy_confined` without lockfile churn. |
| [ADR 0013](../../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md) | Reserves `crates/acdd-core/src/ports/wire/**` (owned by `GW-001`) and `crates/acdd-core/src/contracts/guard/**` (owned by `SEC-001`) inside `core_pure` in `zones.yaml` so `crates/acdd-core/src/` never exceeds `wide_directory <= 15`. |
| [ADR 0021](../../../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md) | `docs/specs/` organ collections validate cleanly through `acdd_core::spec`, and `install.sh` / verification scripts handle all five UNIX binaries via data-driven iteration. |

## Tasks in this milestone

### task: workspace-scaffold-and-parallel-seams

```yaml
task_ref: workspace-scaffold-and-parallel-seams
target: Pre-create compilable crates/acdd-{cas,gw,ui} (--version via std::env::args, incl. lib.rs for all three) with frozen Cargo.lock external deps (zero rusqlite in gw/ui; pre-declare default feature store-sqlite = ["dep:rusqlite"] in crates/acdd-state/Cargo.toml so STATE-001 needs zero Cargo.toml/Cargo.lock edits in Wave 1; ignore/walkdir/pulldown-cmark + CoW rustix/libc for acdd-core; acdd-core/blake3/zstd/clap/serde/serde_json + dev tempfile for acdd-cas; acdd-core/acdd-cas/clap/serde/serde_json/serde_yaml/blake3/zstd/snow/axum/keyring/subtle/zeroize/rand/hmac/reqwest/rmcp/tokio-stream/sha2/hex/libc + tokio rt-multi-thread/macros/sync/signal/fs/net/time/io-util/process + Linux-cfg landlock + dev tempfile for acdd-gw; acdd-core/clap/serde/serde_json/ratatui/crossterm/axum/axum-server(tls-rustls)/tokio-stream/snow/qrcode/p256/pure-rust-web-push(no-openssl)/reqwest/rustls/tokio-rustls/rustls-pemfile/rand/subtle/zeroize/sha2/hex/base64 + tokio rt-multi-thread/macros/sync/signal/net/time/io-util/process + Linux-cfg ksni/notify-rust + dev tempfile for acdd-ui; agent-client-protocol + tokio process/io-util/time for root acdd), pre-declare crates/acdd/{src,tests}/** (incl. crates/acdd/src/state/**), crates/acdd-code/src/{store,spectrum}/**, ports/wire/**, contracts/guard/**, and src/acp/** in zones.yaml/default.yaml/spec_boundaries.rs + docs/adr/0001 (admitting pure-Rust pulldown-cmark in acdd-core), update rules.yaml allowlists (ARCH-CLAP-SINGLE-OWNER explicitly listing src/cli/**, crates/acdd/src/cli/**, crates/acdd-{code,cas,gw,ui}/src/cli/**, ARCH-RMCP-SINGLE-OWNER incl. crates/acdd/src/mcp/** and crates/acdd-gw/src/ingress/http_mcp.rs, ARCH-SUBPROCESS-CONFINED incl. delegate.rs, code_domain, src/acp, acdd-ui/src/client, and acdd-gw/{sandbox,exec,tool,service,daemon}, ARCH-UNSAFE-CONFINED incl. acdd-gw/{sandbox,keyring,exec,service,net/peercred.rs}, ARCH-WALK-SINGLE-OWNER, ARCH-READ-DIR-WALK-SINGLE-OWNER), add per-organ lint rules, data-driven install/scripts, and per-binary CLI docs stubs
scope:
- Cargo.toml
- Cargo.lock
- crates/acdd-core/Cargo.toml
- crates/acdd-state/Cargo.toml
- crates/acdd-cas/Cargo.toml
- crates/acdd-cas/AGENTS.md
- crates/acdd-cas/src/lib.rs
- crates/acdd-cas/src/main.rs
- crates/acdd-gw/Cargo.toml
- crates/acdd-gw/AGENTS.md
- crates/acdd-gw/src/lib.rs
- crates/acdd-gw/src/main.rs
- crates/acdd-ui/Cargo.toml
- crates/acdd-ui/AGENTS.md
- crates/acdd-ui/src/lib.rs
- crates/acdd-ui/src/main.rs
- .acdd/lint/zones.yaml
- .acdd/lint/rules.yaml
- .acdd/lint/rules-code.yaml
- .acdd/lint/rules-state.yaml
- .acdd/lint/rules-cas.yaml
- .acdd/lint/rules-gw.yaml
- .acdd/lint/rules-ui.yaml
- .acdd/workflows/default.yaml
- .acdd/workflows/code-engine.yaml
- install.sh
- scripts/check-full-repo.sh
- scripts/test-macos-ssh.sh
- scripts/verify-live-corpus.sh
- tests/commitment_integrity/spec_boundaries.rs
- docs/adr/0001-crate-dag-and-layer-boundaries.md
- docs/reference/cli.md
- docs/reference/cli-acdd-code.md
- docs/reference/cli-acdd-cas.md
- docs/reference/cli-acdd-gw.md
- docs/reference/cli-acdd-ui.md
tags:
- default
invariants:
- 'INV-CORE-LEAF: `crates/acdd-core/Cargo.toml` admits only pure-Rust leaf dependencies (`ignore`/`walkdir`/`pulldown-cmark` for pure walking & Markdown links, and `rustix`/`libc` strictly for confined CoW reflinks); `crates/acdd-gw` and `crates/acdd-ui` declare zero `rusqlite` or SQL dependencies; `.acdd/lint/rules.yaml` pre-admits pure-FS walking in `crates/acdd-core/src/fs/**`, sibling delegation in `src/cli/commands/delegate.rs`, and sibling binary `cli/**` owners under `ARCH-CLAP-SINGLE-OWNER`; and `.acdd/lint/rules-*.yaml` enforces leaf, DAG, `INV-STATE-STORE-CONFINED`, and zero-`rusqlite` `gw`/`ui` boundary checks.'
acceptance_criteria:
- 'AC-1: `crates/acdd-{cas,gw,ui}` compile with live `--version` binaries + `lib.rs` (zero `todo!` placeholders, zero `clap` usage until their organ specs) and frozen `Cargo.lock` external dependencies (`ignore`/`walkdir`/`pulldown-cmark` in `acdd-core`, `blake3`/`zstd`/`clap`/`serde`/`serde_json` + dev `tempfile` for `acdd-cas`, `acdd-cas`/`clap`/`serde`/`serde_json`/`serde_yaml`/`blake3`/`zstd`/`snow`/`axum`/`keyring`/`subtle`/`zeroize`/`rand`/`hmac`/`reqwest`/`rmcp`/`tokio-stream`/`sha2`/`hex`/`libc` + `tokio/{rt-multi-thread,macros,sync,signal,fs,net,time,io-util,process}` + Linux-cfg `landlock` + dev `tempfile` for `acdd-gw`, `clap`/`serde`/`serde_json`/`ratatui`/`crossterm`/`axum`/`axum-server(tls-rustls)`/`tokio-stream`/`snow`/`qrcode`/`p256`/pure-Rust Web Push (zero OpenSSL)/`reqwest`/`rustls`/`tokio-rustls`/`rustls-pemfile`/`rand`/`subtle`/`zeroize`/`sha2`/`hex`/`base64` + `tokio/{rt-multi-thread,macros,sync,signal,net,time,io-util,process}` + Linux-cfg `ksni`/`notify-rust` + dev `tempfile` for `acdd-ui`, `agent-client-protocol` + `tokio/{process,io-util,time}` for `acdd`, zero `rusqlite` in `gw`/`ui`); `zones.yaml` and `default.yaml` pre-declare `crates/acdd/{src,tests}/**` (incl. `crates/acdd/src/state/**`), `crates/acdd-code/src/{store,spectrum}/**`, `crates/acdd-core/src/ports/wire/**`, `crates/acdd-core/src/contracts/guard/**`, and `src/acp/**` alongside transitional globs; `.acdd/lint/rules.yaml` admits `crates/acdd-core/src/fs/**` in walk rules, `src/cli/commands/delegate.rs`, `src/state_bridge/code_domain/**`, `src/acp/**`, `crates/acdd/src/acp/**`, `crates/acdd-ui/src/client/**`, and `crates/acdd-gw/src/{sandbox,exec,tool,service,daemon}/**` in `ARCH-SUBPROCESS-CONFINED`, `crates/acdd-gw/src/{sandbox,keyring,exec,service}/**` + `crates/acdd-gw/src/net/peercred.rs` in `ARCH-UNSAFE-CONFINED`, `crates/acdd/src/mcp/**` + `crates/acdd-gw/src/ingress/http_mcp.rs` in `ARCH-RMCP-SINGLE-OWNER`, and explicit `src/cli/**`, `crates/acdd/src/cli/**`, `crates/acdd-{code,cas,gw,ui}/src/cli/**` in `ARCH-CLAP-SINGLE-OWNER`; per-organ `rules-{code,state,cas,gw,ui}.yaml` forbid `rusqlite` in `gw`/`ui` and confine state DB drivers to `store/<driver>/**`; `install.sh` (including macOS `codesign --force -s -` across all 5 binaries), `check-full-repo.sh`, `test-macos-ssh.sh`, `verify-live-corpus.sh`, `docs/adr/0001`, and `spec_boundaries.rs` execute cleanly; and `cli.md` links all four per-binary stubs.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: scaffold-member-crates-and-frozen-lock
  title: Add compilable crates/acdd-{cas,gw,ui} (--version) with initial crate AGENTS.md routers, freeze external workspace deps (zero rusqlite in gw/ui, Linux-cfg tray deps, rustix/libc CoW deps) in Cargo.toml / Cargo.lock, and add per-binary CLI doc stubs
  status: completed
  evidence: Verified crates/acdd-{cas,gw,ui} (Cargo.toml, AGENTS.md, src/lib.rs, src/main.rs --version without clap/todo!), frozen Cargo.lock & workspace deps (zero rusqlite in gw/ui, Linux-cfg landlock/ksni/notify-rust, pure-Rust ignore/walkdir/pulldown-cmark + CoW rustix/libc in acdd-core, default store-sqlite feature in acdd-state), and CLI doc stubs linked from docs/reference/cli.md; cargo metadata --locked, build_check, impl_review, quick_fix, acdd validate, acdd docs check (316 files ok), and 0 duplicates/dead_tails passed.
- subtask_ref: dual-glob-zones-organ-rules-and-scripts
  title: Pre-declare crates/acdd/{src,tests}/** and crates/acdd-code/src/{store,spectrum}/** in zones.yaml/default.yaml/spec_boundaries.rs; author rules-{code,state,cas,gw,ui}.yaml; and update install.sh (with macOS ad-hoc codesign for all 5 binaries) and scripts
  status: completed
  evidence: 'Verified dual-glob zones.yaml, rules.yaml allowlists (PERF-RAYON-CONFINED restored in quick_fix resolving #3635 finding 1), per-organ rules-{code,state,cas,gw,ui}.yaml, default.yaml acdd-ui main/lib scope args, ADR 0001, spec_boundaries.rs, and install.sh (post-tar conditional sibling destination check, tracked sib_stage cleanup, and macOS ad-hoc codesign resolving #3635 finding 2); sh -n install.sh, acdd lint --categories all (0 errors across 144 rules), and acdd lint eval (574/574) passed.'
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:workspace-scaffold-and-parallel-seams.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w0-scaffold
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 7d95ccd2b403f2caf759e96e2b7c2e497caa8339
  committed_oid: 784edfcf291c8d19699d03493fcc2048f60f4a0b
  accepted_at: 2026-12-27T19:26:33.401Z
  need_proofs:
    workspace-scaffold-and-parallel-seams.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 15/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=ff214442a0da5c258fdc252767606268420a9faa;candidate=7d95ccd2b403f2caf759e96e2b7c2e497caa8339;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-cas/Cargo.toml:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-cas/src/lib.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-cas/src/main.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-gw/Cargo.toml:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-gw/src/lib.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-gw/src/main.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''docs/reference/mcp-tools.md'' relates to ''docs/reference/cli.md'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/validate.rs'' relates to ''tests/commitment_integrity/spec_boundaries.rs'' (6 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/catalog/embedded_examples.rs'' relates to ''docs/reference/cli.md'' (4 shared commits/callees)'
        execution_digest_salt: index_generation=0dcd33b36d798e6fbcb1dde885a08822838a114c96037d21237ddb7ad425d4f7;live_files_digest=d1211f6f0c769e9728186bd87cc6d6869f8cbc6ba57bba72e2c171466fd8b6fc
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-LEAF: `crates/acdd-core/Cargo.toml` admits only pure-Rust leaf dependencies (`ignore`/`walkdir`/`pulldown-cmark` for pure walking & Markdown links, and `rustix`/`libc` strictly for confined CoW reflinks); `crates/acdd-gw` and `crates/acdd-ui` declare zero `rusqlite` or SQL dependencies; `.acdd/lint/rules.yaml` pre-admits pure-FS walking in `crates/acdd-core/src/fs/**`, sibling delegation in `src/cli/commands/delegate.rs`, and sibling binary `cli/**` owners under `ARCH-CLAP-SINGLE-OWNER`; and `.acdd/lint/rules-*.yaml` enforces leaf, DAG, `INV-STATE-STORE-CONFINED`, and zero-`rusqlite` `gw`/`ui` boundary checks.'
      verified:
      - INV-CORE-LEAF
    review_summary: 'chore(workspace): scaffold acdd-{cas,gw,ui}, frozen deps, and lint/install seams'
```

### task: cli-command-family-split-and-sibling-delegation

```yaml
task_ref: cli-command-family-split-and-sibling-delegation
target: 'Split src/cli/mod.rs (1113 LOC) and fold src/cli/args.rs (986 LOC) into src/cli/commands/ families (keeping src/cli/ <= 14 entries) using #[command(flatten)] State(state::StateCommand) + state::dispatch(cmd) in src/cli/commands/mod.rs and src/cli/mod.rs (so Wave 2 STATE-003 can add tick/event/approve/reject inside src/cli/commands/state/ without touching commands/mod.rs owned by STATE-002), preserving 100% existing CLI parsing parity (keeping --regenerate-allow, --adapter, and Snapshot --delete intact), wire --current (RoadmapReq.current_only = true) in src/cli/dispatch_state/lifecycle.rs, add typed ErrorCode::{SiblingBinaryMissing, GuardIsolationUnavailable, CodeProviderVersionSkew, AmbiguousSelector} in crates/acdd-core/src/errors.rs, and add a git-style sibling binary delegation table in src/cli/commands/delegate.rs'
scope:
- src/cli/mod.rs
- src/cli/args.rs
- src/cli/commands/
- src/cli/dispatch_code.rs
- src/cli/span_policy.rs
- src/cli/dispatch_state/mod.rs
- src/cli/dispatch_state/gates.rs
- src/cli/dispatch_state/lifecycle.rs
- src/cli/reload.rs
- crates/acdd-core/src/errors.rs
- tests/mcp/cli_commands.rs
depends_on:
- workspace-scaffold-and-parallel-seams
tags:
- default
invariants:
- 'INV-SPLIT-ALONG-DOMAIN-SEAMS: `src/cli/mod.rs` and `src/cli/args.rs` decompose into cohesive command-family modules under `src/cli/commands/` below 600 prod LOC (`src/cli/` stays `<= 15` top-level entries) with unchanged CLI parsing parity.'
acceptance_criteria:
- 'AC-2: Every existing `acdd` CLI subcommand retains identical argument parsing and exit codes, `acdd roadmap --current` scopes discovery strictly to the active checkout (`RoadmapReq.current_only = true` in `dispatch_state/lifecycle.rs`), and delegating `cas` (`acdd-cas`), `gw|up|workspace|memory` (`acdd-gw`), or `ui` (`acdd-ui`) resolves sibling executables via `src/cli/commands/delegate.rs` and fails closed with `SIBLING_BINARY_MISSING` when missing, verified in `tests/mcp/cli_commands.rs`.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: split-cli-mod-and-args-by-family
  title: Decompose src/cli/mod.rs and src/cli/args.rs into cohesive modules under src/cli/commands/ and wire --current on acdd roadmap
  status: completed
  evidence: 'Folded src/cli/args.rs and split src/cli/mod.rs into src/cli/commands/{mod,code,present,state/mod}.rs (14 entries in src/cli/, all <=600 prod LOC), flattened StateCommand, wired RoadmapReq.current_only=true; verified by cli:: unit tests, tests/mcp cli_commands (12/12), commitment_integrity (15/15), and acdd lint (0 errors).'
- subtask_ref: add-sibling-binary-delegation-table
  title: Add git-style sibling binary dispatch table (cas, gw|up|workspace|memory, ui) with typed SIBLING_BINARY_MISSING diagnostics
  status: completed
  evidence: 'Added ErrorCode::{SiblingBinaryMissing,GuardIsolationUnavailable,CodeProviderVersionSkew,AmbiguousSelector} in crates/acdd-core/src/errors.rs and DELEGATION_TABLE in src/cli/commands/delegate.rs (cas->acdd-cas, gw|up|workspace|memory->acdd-gw, ui->acdd-ui); verified by errors:: tests (2/2) and sibling_delegation_resolves_table_and_fails_closed_when_missing.'
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:cli-command-family-split-and-sibling-delegation.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w1-cli
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 61e6ab3d8e5dc60f49336e414a57441fb9b5def8
  committed_oid: ae6d5b655f48c9c44fa4330805ef55d6c1948e44
  accepted_at: 2026-12-27T20:24:16.528Z
  need_proofs:
    cli-command-family-split-and-sibling-delegation.arch_review:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (6 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] src/cli/commands/code.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] src/cli/commands/delegate.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] src/cli/commands/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] src/cli/commands/present.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] src/cli/commands/state/args.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] src/cli/commands/state/mod.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''src/mcp/tools/code_tools/mod.rs'' relates to ''src/cli/dispatch_code.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/state_bridge/services.rs'' relates to ''src/cli/mod.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''src/cli/dispatch_state/gates.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=b512ad52de807ad058aec0481e4838757f7c33fde7b2a52a36a6a5035e8b1c59;live_files_digest=00d97ddcb51dbc6e04e7ba829fb8598e626a10c5b4a375d0463da31e175b83eb
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: `src/cli/mod.rs` and `src/cli/args.rs` decompose into cohesive command-family modules under `src/cli/commands/` below 600 prod LOC (`src/cli/` stays `<= 15` top-level entries) with unchanged CLI parsing parity.'
      verified:
      - INV-SPLIT-ALONG-DOMAIN-SEAMS
    review_summary: 'refactor(cli): split CLI command families and add sibling binary delegation'
```

### task: core-fs-cow-and-pure-doc-walk-seams

```yaml
task_ref: core-fs-cow-and-pure-doc-walk-seams
target: Move pure-Rust gitignore walk (nested_files_ignoring, skips_rel_path, WalkOptions), sensitive-path checks, and pure Markdown link validation into crates/acdd-core/src/{fs/,path_policy.rs,file_roles.rs,markdown.rs}, delegate acdd-index scanner/docs::links to acdd-core, rewire src/state_bridge/{docs_domain/walk.rs,docs_domain/mod.rs,spec_collection.rs,specs_digest.rs} (precompiled skip-globs outside walk loop) and src/cli/docs_check.rs off acdd_index::{scanner,docs::links}, and verify via tests/core/{fs_confinement,docs_check}.rs
scope:
- crates/acdd-core/src/fs/
- crates/acdd-core/src/path_policy.rs
- crates/acdd-core/src/file_roles.rs
- crates/acdd-core/src/markdown.rs
- crates/acdd-index/src/docs/links.rs
- crates/acdd-index/src/scanner/
- crates/acdd-index/src/db/source.rs
- src/state_bridge/docs_domain/walk.rs
- src/state_bridge/docs_domain/mod.rs
- src/state_bridge/spec_collection.rs
- src/state_bridge/specs_digest.rs
- src/cli/docs_check.rs
- tests/core/fs_confinement.rs
- tests/core/docs_check.rs
depends_on:
- workspace-scaffold-and-parallel-seams
tags:
- default
invariants:
- 'INV-CORE-PURE-FS-SEAMS: `.gitignore`-aware confined walking, sensitive-path checks, and pure Markdown link validation live in `acdd-core` with zero C sources or SQLite dependencies and zero unused public APIs (`clone_or_copy_confined` lands with its first production consumer in `CAS-001`).'
acceptance_criteria:
- 'AC-2: `src/state_bridge/{docs_domain/walk.rs,docs_domain/mod.rs,spec_collection.rs,specs_digest.rs}` and `src/cli/docs_check.rs` compile with zero `acdd_index::scanner` or `acdd_index::docs::links` imports; `specs_digest.rs` compiles skip-globs once before the traversal loop; `crates/acdd-index` delegates pure walking and Markdown link checks to `acdd-core`; and `tests/core/{fs_confinement,docs_check}.rs` pass.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: cow-clone-or-copy-confined
  title: Implement clone_or_copy_confined (Linux FICLONE, macOS clonefile, confined O_NOFOLLOW copy fallback) in crates/acdd-core/src/fs/
  status: cancelled
  evidence: 'Deferred to CAS-001 per blackboard decision #3631 and INV-CORE-PURE-FS-SEAMS (zero producer-only unused_public_api in CORE-001).'
- subtask_ref: pure-walk-and-sensitive-path-seams
  title: Move pure-Rust gitignore walk and sensitive-path helpers into crates/acdd-core/src/{fs/,path_policy.rs,file_roles.rs} and delegate acdd-index/src/scanner/ and db/source.rs
  status: completed
  evidence: Moved WalkOptions, CompiledWalkIgnore (with skips_rel_path), workspace_files, workspace_files_ignoring, nested_files_ignoring, try_workspace_files_ignoring, workspace_walk, PathPatterns, and check_sensitive_path_with_case into crates/acdd-core/src/fs/walk.rs and pub(crate) BUILTIN_SENSITIVE_PATTERNS into path_policy.rs; delegated crates/acdd-index/src/{scanner/traverse.rs,scanner/mod.rs,db/source.rs}; tests passed.
- subtask_ref: pure-markdown-links-and-bridge-rewire
  title: Move pure Markdown link validation into crates/acdd-core/src/markdown.rs, rewire docs_domain/spec_collection/specs_digest/docs_check with precompiled skip-globs, and verify in fs_confinement.rs and docs_check.rs
  status: completed
  evidence: Moved collect_link_errors and collect_link_errors_with_adapter into crates/acdd-core/src/markdown.rs; delegated crates/acdd-index/src/docs/links.rs; rewired src/state_bridge/{docs_domain/walk.rs,docs_domain/mod.rs,spec_collection.rs,specs_digest.rs} (precompiled CompiledWalkIgnore before filter loop) and src/cli/docs_check.rs; tests/core/{fs_confinement,docs_check}.rs and commitment_integrity passed.
- subtask_ref: pure-walk-sensitive-and-markdown-links
  title: Move pure-Rust gitignore walk, sensitive-path check, and Markdown link validation into acdd-core, rewire docs_domain/spec_collection/specs_digest with precompiled skip-globs, and verify in fs_confinement.rs and docs_check.rs
  status: completed
  evidence: Consolidated pure walk, sensitive-path, and Markdown link seams in acdd-core with zero acdd_index::{scanner,docs::links} imports in the 5 host files, 0 duplicates, 0 dead tails, and 0 test failures.
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:core-fs-cow-and-pure-doc-walk-seams.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w1-fs
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 6726f48e2fbc9fa1bcc82b8ec6ed1a8ce5a6c8b2
  committed_oid: 529f9f9c3e93f1849889fb1043e2e9ae5aad4720
  accepted_at: 2026-12-27T20:15:15.573Z
  need_proofs:
    core-fs-cow-and-pure-doc-walk-seams.arch_review:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (60 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-core/src/fs/walk.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:117 — new public callable `new`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:126 — new public callable `ignored_names`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:131 — new public callable `skips_entry`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:150 — new public callable `skips_rel_path`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:191 — new public callable `workspace_walk`'
        - '[xray.cochange] untouched sibling ''tests/core/typed_signals.rs'' relates to ''tests/core/docs_check.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/scope.rs'' relates to ''crates/acdd-core/src/path_policy.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/state_bridge/docs_domain/specs_check.rs'' relates to ''src/state_bridge/spec_collection.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=eda05129e85255a2b54007a0503c4c789ae2adc99d556185771f59a64ab4417b;live_files_digest=efdaf349bbcde6cfeb66812f26af212671992df359b10ca25270079c1185fe32
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-PURE-FS-SEAMS: `.gitignore`-aware confined walking, sensitive-path checks, and pure Markdown link validation live in `acdd-core` with zero C sources or SQLite dependencies and zero unused public APIs (`clone_or_copy_confined` lands with its first production consumer in `CAS-001`).'
      verified:
      - INV-CORE-PURE-FS-SEAMS
    review_summary: 'refactor(core): move pure gitignore walk, sensitive-path, and Markdown link seams into acdd-core'
```

### task: ports-domain-seam-split-and-wire-contracts

```yaml
task_ref: ports-domain-seam-split-and-wire-contracts
target: Split crates/acdd-core/src/ports/mod.rs (1492 LOC) into cohesive domain submodules below 600 prod LOC preserving acdd_core::ports::* re-exports and delete dead RETIRED_MCP_TOOLS (deferring producer-only CodeRequest/CodeResponse, StateNotifier, wire/, CasDigest, and guard DTOs to their first consuming specs and cross-crate anyhow/DomainProvider changes to core-pure-typing-and-anyhow-removal)
scope:
- crates/acdd-core/src/ports/
depends_on:
- workspace-scaffold-and-parallel-seams
tags:
- default
invariants:
- 'INV-CORE-PORTS-MODULAR: Each module under `crates/acdd-core/src/ports/` owns one cohesive boundary below 600 prod LOC preserving existing re-exports with zero `RETIRED_MCP_TOOLS` shims and zero unused public APIs.'
acceptance_criteria:
- 'AC-2: `crates/acdd-core/src/ports/mod.rs` decomposes cleanly into domain submodules (`<= 600` prod LOC each) preserving all live re-exports, deletes `RETIRED_MCP_TOOLS`, and compiles with zero `dead_tails.unused_public_api` or `over_wide_visibility` findings.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: split-ports-and-add-code-cas-contracts
  title: Split ports/mod.rs (delete RETIRED_MCP_TOOLS, add closed CodeRequest/CodeResponse enums and StateNotifier), add CasDigest/SymbolKeyHash/OverlayGen/ClaimRev/WriteSeq Newtypes, and define JSON snapshot/active-claim and pure guard DTOs
  status: cancelled
  evidence: 'Superseded by blueprint decision #3631: producer-only CodeRequest/CodeResponse, StateNotifier, CasDigest, and guard DTOs deferred to their first consuming specs (CODE-001, CODE-002, STATE-001..003, SEC-001).'
- subtask_ref: split-ports-by-domain-seam
  title: Decompose crates/acdd-core/src/ports/mod.rs into cohesive domain submodules preserving re-exports and delete dead RETIRED_MCP_TOOLS
  status: completed
  evidence: Split crates/acdd-core/src/ports/mod.rs (1492 LOC) into mod.rs (21 LOC facade), domain.rs (363 LOC), composite.rs (488 LOC), and tests.rs (620 LOC); deleted RETIRED_MCP_TOOLS (0 live refs); cargo test -p acdd-core ports 5/5 passed, cargo clippy -p acdd-core --all-targets -- -D warnings passed (0 code warnings), cargo fmt --all --check passed, duplicates=0, dead_tails=0, acdd lint errors=0 (only 17 deferred Wave-3 ARCH-V010-FOUNDATION-NO-ANYHOW warnings).
- subtask_ref: add-l4-wire-frame-and-envelope-header
  title: Implement L4 binary frame codec ([4B len][1B flags][4B req_id]), EnvelopeHeader, and CALL/SEND/CAST/BLOB verbs in crates/acdd-core/src/wire/ and export via lib.rs
  status: cancelled
  evidence: 'Superseded by blueprint decision #3631: L4 binary framing in crates/acdd-core/src/wire/ deferred to its first consuming spec (GW-001).'
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:ports-domain-seam-split-and-wire-contracts.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w1-ports
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 0aa3b75c1b6d7c8924e79279cd36d5454f4b435f
  committed_oid: 894d4317b68c1ec745e05c12e0802d2f1a19645e
  accepted_at: 2026-12-27T19:56:39.011Z
  need_proofs:
    ports-domain-seam-split-and-wire-contracts.arch_review:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (17 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-core/src/ports/composite.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-core/src/ports/domain.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/items.rs'' relates to ''crates/acdd-core/src/ports/mod.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/common.rs'' relates to ''crates/acdd-core/src/ports/mod.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/lint_gate_and_docs_profile.rs'' relates to ''crates/acdd-core/src/ports/mod.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=38653aa666da713ffb886cb26004f15af83574d8b6ee7ea9c816beb660508a5a;live_files_digest=033db61d3a3eb18f02685168aa597b7fd1fcae10eb98129cc2fce5026fa6229a
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-PORTS-MODULAR: Each module under `crates/acdd-core/src/ports/` owns one cohesive boundary below 600 prod LOC preserving existing re-exports with zero `RETIRED_MCP_TOOLS` shims and zero unused public APIs.'
      verified:
      - INV-CORE-PORTS-MODULAR
    review_summary: 'refactor(core): split ports/mod.rs by domain seam and remove RETIRED_MCP_TOOLS'
```

### task: config-schema-split-and-subsystems-bitmask

```yaml
task_ref: config-schema-split-and-subsystems-bitmask
target: Split crates/acdd-core/src/config/schema.rs (1043 LOC) along domain seams (including config/limits.rs exported via config/mod.rs and re-exported in config/schema.rs for ScannerLimits callers) preserving DEBUG, SpecConfig.path, checkout_only cross-checkout tolerance (used by tests/acdd/spec_schemas/roadmap.rs), and live test-fixture compatibility (eligible_roots/doc_roots/excluded_*_names removal moves cleanly to core-pure-typing-and-anyhow-removal where tests/ & src/engine/guide.rs are scoped), delete dead SubsystemId::Memory, add state_store URI (sqlite:// default with state_db compat) + ACDD_STATE_STORE_URL env override wired live in config/loader.rs, and widen ResolvedSubsystems to u16 in subsystems.rs
scope:
- crates/acdd-core/src/config/
- crates/acdd-core/src/subsystems.rs
- tests/core/config_adapters.rs
depends_on:
- workspace-scaffold-and-parallel-seams
tags:
- default
invariants:
- 'INV-CORE-PORTS-MODULAR: `crates/acdd-core/src/config/` modules stay below 600 prod LOC, preserve live `acdd.yaml` keys (`DEBUG`, `specs.<col>.path`, `state_db`), wire `state_store` URI / `ACDD_STATE_STORE_URL` directly through `config/loader.rs` keeping remote credentials out of tracked `acdd.yaml`, and preserve `ResolvedSubsystems(u16)` preset parity.'
acceptance_criteria:
- 'AC-2: `config/schema.rs` splits cleanly along domain seams (including `config/limits.rs` with `ScannerLimits` re-export) preserving `acdd_core::config` re-exports; dead `SubsystemId::Memory` is deleted while root `acdd.yaml` (`DEBUG`, `specs.<col>.path`) and cross-checkout `checkout_only` tolerance validate cleanly; `state_store` URI + `ACDD_STATE_STORE_URL` resolves in `config/loader.rs` and is tested in `tests/core/config_adapters.rs`; and `ResolvedSubsystems(u16)` matches every existing preset (`eligible_roots`/`doc_roots`/`excluded_*_names` drop in `core-pure-typing-and-anyhow-removal`, while `ENGINE_SCHEMA_VERSION`, `policy()`, and `Adapter.{milestones,plans}` migrate in `CODE-001`).'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: split-config-schema-and-state-store-uri
  title: Decompose crates/acdd-core/src/config/schema.rs along domain seams and add state_store URI (sqlite://... default, state_db compat) + ACDD_STATE_STORE_URL env override
  status: completed
  evidence: Split schema.rs (1043 LOC) into limits.rs (146 LOC), specs.rs (578 LOC), schema.rs (349 LOC) preserving re-exports and DEBUG/SpecConfig.path/checkout_only; config/ dir 12/15 entries; wired state_store URI + ACDD_STATE_STORE_URL precedence in constants/paths/loader.rs; 0 duplicates, 0 dead_tails, 0 lint errors; tests/core config_adapters 7/7 passed.
- subtask_ref: implement-resolved-subsystems-bitmask
  title: Add ResolvedSubsystems(u16) bitmask type and wire it into subsystem resolution in crates/acdd-core/src/subsystems.rs
  status: completed
  evidence: ResolvedSubsystems(u16) bitmask wired in crates/acdd-core/src/subsystems.rs with u16 bit() helper and preset parity verified by acdd-core --lib 40/40 passed.
- subtask_ref: widen-resolved-subsystems-bitmask
  title: Widen ResolvedSubsystems to u16 and delete dead SubsystemId::Memory in crates/acdd-core/src/subsystems.rs
  status: completed
  evidence: Widened ResolvedSubsystems to u16 (size_of asserted) and deleted dead SubsystemId::Memory from enum, SUBSYSTEMS[6], ALL[6], and test expectations; 0 duplicates, 0 dead_tails, 0 lint errors; acdd-core --lib 40/40 passed.
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:config-schema-split-and-subsystems-bitmask.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w1-config
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 9bf9a85d82caa0e3aea3fa079cce20f6c2b84eaf
  committed_oid: f40f14d96898410ff1b96b6f53210713ba5ef5b5
  accepted_at: 2026-12-27T20:08:16.727Z
  need_proofs:
    config-schema-split-and-subsystems-bitmask.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 25/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=33830bd314d2f1643eef59a284201f20e0a649ef;candidate=9bf9a85d82caa0e3aea3fa079cce20f6c2b84eaf;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (28 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-core/src/config/limits.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/config/paths.rs:44 — new public callable `resolve_state_store_and_db`'
        - '[edit_pulse.new_file] crates/acdd-core/src/config/specs.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''tests/acdd/allow_baseline_and_seam_deferral.rs'' relates to ''tests/core/config_adapters.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/config_adapters.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/refs.rs'' relates to ''crates/acdd-core/src/config/specs.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=10b82ca2c59d98268cbd14ab24c07f50a650b9bed38cd4a8b82f4c0fe6c85ed0;live_files_digest=2be20fb2b6711085eaec4cb3b7aace167c6567b01ab353bb6ba96680cc7f55d9
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-PORTS-MODULAR: `crates/acdd-core/src/config/` modules stay below 600 prod LOC, preserve live `acdd.yaml` keys (`DEBUG`, `specs.<col>.path`, `state_db`), wire `state_store` URI / `ACDD_STATE_STORE_URL` directly through `config/loader.rs` keeping remote credentials out of tracked `acdd.yaml`, and preserve `ResolvedSubsystems(u16)` preset parity.'
      verified:
      - INV-CORE-PORTS-MODULAR
    review_summary: 'refactor(core): split config/schema.rs, wire state_store URI, and widen ResolvedSubsystems(u16)'
```

### task: absorb-acdd-spec-into-core

```yaml
task_ref: absorb-acdd-spec-into-core
target: Relocate crates/acdd-spec/src/ into crates/acdd-core/src/spec/ (keeping crates/acdd-core/src/ at 15/15 entries), narrow SpecRuntimeOverlay into role ports, update workspace imports to acdd_core::spec, remove crates/acdd-spec from Cargo.toml/Cargo.lock, and reconcile .acdd/lint/{zones,rules,rules-v010-migration}.yaml, .acdd/workflows/default.yaml, docs/adr/0001, and tests/commitment_integrity/spec_boundaries.rs
scope:
- Cargo.toml
- Cargo.lock
- crates/acdd-spec/Cargo.toml
- crates/acdd-spec/AGENTS.md
- crates/acdd-spec/src/
- crates/acdd-core/src/spec/
- crates/acdd-core/src/lib.rs
- crates/acdd-core/AGENTS.md
- crates/acdd-state/Cargo.toml
- crates/acdd-state/src/
- crates/acdd-state/tests/
- crates/acdd-index/Cargo.toml
- crates/acdd-index/src/
- src/
- tests/
- .acdd/lint/zones.yaml
- .acdd/lint/rules.yaml
- .acdd/lint/rules-v010-migration.yaml
- .acdd/workflows/default.yaml
- docs/adr/0001-crate-dag-and-layer-boundaries.md
depends_on:
- cli-command-family-split-and-sibling-delegation
- core-fs-cow-and-pure-doc-walk-seams
- ports-domain-seam-split-and-wire-contracts
- config-schema-split-and-subsystems-bitmask
tags:
- default
invariants:
- 'INV-CORE-LEAF: `acdd_core::spec` owns frontmatter, `SpecDocument`, static validation, and roadmap DAG inside pure-Rust `acdd-core`; `crates/acdd-spec` is deleted; `.acdd/lint/{zones,rules}.yaml` fold `spec` cleanly into `core` (resolving `ARCH-ZONE-DAG-ACYCLIC` and updating `ARCH-INDEX-SPEC-ENTRY`, `ARCH-READ-DIR-WALK-SINGLE-OWNER`, and `ARCH-NO-HARDCODED-COLLECTION-NAMES`); and `crates/acdd-core/src/` remains `<= 15` entries.'
acceptance_criteria:
- 'AC-3: `crates/acdd-spec` is deleted from workspace members and `Cargo.toml`/`Cargo.lock`, all callers compile against `acdd_core::spec`, `acdd lint --categories all` passes with zero `ARCH-ZONE-DAG-ACYCLIC` / `wide_directory` errors, `cargo test --test commitment_integrity` passes, and `acdd validate`, `acdd roadmap`, and `acdd draft` preserve identical behavior.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: relocate-acdd-spec-into-core
  title: Move crates/acdd-spec/src/ into crates/acdd-core/src/spec/, simplify SpecRuntimeOverlay now that spec types live in acdd-core, export pub mod spec in lib.rs, and update crates/acdd-core/AGENTS.md
  status: completed
  evidence: Moved crates/acdd-spec/src/ to crates/acdd-core/src/spec/ (15/15 entries in crates/acdd-core/src/, 13/15 in spec/), renamed spec::spec to spec::document to satisfy clippy::module_inception, narrowed SpecRuntimeOverlay into SpecNumberSource/DepRuntimeLookup/RoadmapRuntimeReader (+ blanket SpecRuntimeOverlay), exported pub mod spec in lib.rs, updated crates/acdd-core/AGENTS.md and src/AGENTS.md; acdd-core --lib 46 passed.
- subtask_ref: rewire-callers-and-delete-acdd-spec
  title: Update all acdd_spec imports across crates/acdd-{state,index}, src/, and tests/, and delete crates/acdd-spec from Cargo.toml and Cargo.lock
  status: completed
  evidence: 'Rewrote all workspace acdd_spec:: imports to acdd_core::spec:: across crates/acdd-{state,index}, src/, and tests/; removed crates/acdd-spec from Cargo.toml, member manifests, Cargo.lock, and disk; cargo clippy --workspace --all-targets -- -D warnings passed.'
- subtask_ref: rewire-callers-lint-and-delete-acdd-spec
  title: Update all acdd_spec imports across crates/acdd-{state,index}, src/, and tests/, update zones.yaml/rules.yaml/default.yaml/ADR-0001/spec_boundaries.rs, and delete crates/acdd-spec
  status: completed
  evidence: Reconciled .acdd/lint/{zones,rules,rules-v010-migration}.yaml (retired spec zone into core), .acdd/workflows/default.yaml, docs/adr/0001-crate-dag-and-layer-boundaries.md (all 4 acdd-rule blocks + collect_link_errors link), and tests/commitment_integrity/spec_boundaries.rs; acdd lint eval 574/574 passed; commitment_integrity 15 passed; duplicates/dead_tails 0 on crates/acdd-core/src/spec.
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:absorb-acdd-spec-into-core.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w2-spec
  claim_revision: 1
  contract_revision: 1
  candidate_tree: b6a8fdff7604038ff88a62a59c9a837c56581ea8
  committed_oid: 0a63c568e5cea8fa4e6b207f0cb8b0541bf2e441
  accepted_at: 2026-12-27T21:11:32.534Z
  need_proofs:
    absorb-acdd-spec-into-core.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 6/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=4203370b4d29b73a6b52c1668ce4911f78d66e4a;candidate=b6a8fdff7604038ff88a62a59c9a837c56581ea8;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1576 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.file_growth] crates/acdd-core/src/spec/deps.rs:1003 — production lines 998 -> 1003 (limit 1000)'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/spec/overlay.rs:115 — new public callable `max_spec_number`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/spec/overlay.rs:123 — new public callable `active_task_statuses_for_spec`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/spec/overlay.rs:133 — new public callable `resolve_active_run_dep`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/spec/overlay.rs:145 — new public callable `resolve_tombstone_dep`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/spec/overlay.rs:160 — new public callable `load_roadmap_active_runs`'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/roadmap_query_waves/multi_run_and_next.rs'' relates to ''crates/acdd-state/tests/state_integration/roadmap_query_waves/worktree_and_sync.rs'' (30 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/draft_and_start.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_e2e/claim_verify_archive.rs'' (30 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/roadmap_query_waves/overlay_and_dedup.rs'' relates to ''crates/acdd-state/tests/state_integration/roadmap_query_waves/worktree_and_sync.rs'' (29 shared commits/callees)'
        execution_digest_salt: index_generation=efb1e5a568977d04bede53aa5723d14ffc38505f6a17d8a4d7d04517c354c327;live_files_digest=83645e771a8cb49fb4325fcd3bb1d5894d1436dd510652922427962e01e18b46
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-LEAF: `acdd_core::spec` owns frontmatter, `SpecDocument`, static validation, and roadmap DAG inside pure-Rust `acdd-core`; `crates/acdd-spec` is deleted; `.acdd/lint/{zones,rules}.yaml` fold `spec` cleanly into `core` (resolving `ARCH-ZONE-DAG-ACYCLIC` and updating `ARCH-INDEX-SPEC-ENTRY`, `ARCH-READ-DIR-WALK-SINGLE-OWNER`, and `ARCH-NO-HARDCODED-COLLECTION-NAMES`); and `crates/acdd-core/src/` remains `<= 15` entries.'
      verified:
      - INV-CORE-LEAF
    review_summary: 'refactor(core): absorb acdd-spec into acdd_core::spec and retire spec zone'
```

### task: core-pure-typing-and-anyhow-removal

```yaml
task_ref: core-pure-typing-and-anyhow-removal
target: Eliminate anyhow from crates/acdd-core (typed GitError, std::io::Result in fs/lock, AcddError across all 17 core files) and crates/acdd-state (budget.rs, task_snapshot.rs, verify/{action,checks}.rs, dropping anyhow from crates/acdd-state/Cargo.toml so STATE-001 needs zero Cargo.toml/Cargo.lock mutations in Wave 1), remove AcddError::from_anyhow (updating acdd-state/src/context/tiers.rs, src/cli/, src/mcp/tools/dispatch.rs, and the 2 anyhow tail-expression callers in crates/acdd-index/src/db/{reader/open.rs,lint/mod.rs}), migrate DomainProvider to Result<_, AcddError>, replace TaskRef::WHOLE_SPEC with DepTaskTarget, remove CommandId::from_persisted (updating row_decode.rs), delete legacy eligible_roots/doc_roots/excluded_*_names config aliases (updating src/engine/guide.rs and the 5 tests/ fixtures), and eliminate manual 40/64-hex OID checks in crates/acdd-core/src/git/{blobs,history,mod}.rs
scope:
- Cargo.toml
- Cargo.lock
- crates/acdd-core/Cargo.toml
- crates/acdd-core/src/
- crates/acdd-state/Cargo.toml
- crates/acdd-state/src/
- crates/acdd-state/tests/
- crates/acdd-index/src/db/reader/open.rs
- crates/acdd-index/src/db/lint/mod.rs
- src/state_bridge/
- src/cli/
- src/mcp/
- src/engine/guide.rs
- tests/
- .acdd/lint/rules-v010-migration.yaml
extended_scope:
- path: crates/acdd-index/src/db/cache.rs
  reason: 'Update lock error consumer for typed acdd_core::platform::lock per blueprint #3631'
- path: crates/acdd-index/src/db/symbols/search/navigation.rs
  reason: Update error-type coercions after removing anyhow from acdd-core (Wave 3 has no sibling tasks)
- path: crates/acdd-index/src/db/writer/pipeline_session.rs
  reason: Update error-type coercions after removing anyhow from acdd-core (Wave 3 has no sibling tasks)
- path: crates/acdd-index/src/reader/search.rs
  reason: Update error-type coercions after removing anyhow from acdd-core (Wave 3 has no sibling tasks)
depends_on:
- absorb-acdd-spec-into-core
tags:
- default
invariants:
- 'INV-CORE-LEAF: `crates/acdd-core` has zero `anyhow` dependency or imports (`ARCH-V010-FOUNDATION-NO-ANYHOW`), zero manual 40/64-hex OID checks (`ARCH-V010-NO-MANUAL-HEX-OID-CHECK`), and zero `TaskRef::WHOLE_SPEC` / `CommandId::from_persisted` sentinels across the workspace.'
acceptance_criteria:
- 'AC-3: `crates/acdd-core/Cargo.toml` drops `anyhow`, `DomainProvider` returns `Result<_, AcddError>`, `DepTaskTarget` replaces `TaskRef::WHOLE_SPEC`, `CommandId::from_persisted` is deleted, `git/{blobs,history,mod}.rs` use validated OID constructors, `ARCH-V010-NO-MANUAL-HEX-OID-CHECK` reaches 0 violations and is promoted to `error`, and all workspace tests compile and pass.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: remove-anyhow-and-typed-domain-provider
  title: Drop anyhow from crates/acdd-core (typed GitError/io::Error/AcddError), delete AcddError::from_anyhow, and migrate DomainProvider and its callers in acdd-state, src/state_bridge, and tests
  status: completed
  evidence: 'Dropped anyhow from acdd-core and acdd-state Cargo.toml (0 anyhow refs left); added leaf acdd_core::git::error::GitError; migrated fs/lock to std::io::Result; deleted AcddError::from_anyhow; migrated DomainProvider/CompositeDomainProvider to Result<_, AcddError>; updated all impls/callers across src/state_bridge/, crates/acdd-state/, crates/acdd-index/src/, src/{cli,mcp}/, and tests/; narrowed suggest_similar_key and DIAG_SPEC_CONFINEMENT to pub(crate) per #3648. Clippy -D warnings exit 0, acdd-core/acdd-state/commitment_integrity/busy_on_timeout tests pass.'
- subtask_ref: replace-whole-spec-from-persisted-and-hex-checks
  title: Replace TaskRef::WHOLE_SPEC with DepTaskTarget, remove CommandId::from_persisted across acdd-core/acdd-state/tests, and replace manual hex OID checks in git/{blobs,history,mod}.rs
  status: completed
  evidence: Replaced TaskRef::WHOLE_SPEC with closed DepTaskTarget enum across acdd-core/acdd-state/tests; deleted CommandId::from_persisted; removed legacy eligible_roots/doc_roots/excluded_*_names config aliases and updated src/engine/guide.rs + 5 test fixtures; replaced all 3 manual 40/64-hex OID checks in git/{blobs,history,mod}.rs with GitOid::new; promoted ARCH-V010-NO-MANUAL-HEX-OID-CHECK to error (0 violations).
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:core-pure-typing-and-anyhow-removal.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w3-typing
  claim_revision: 1
  contract_revision: 3
  candidate_tree: fa750086d52baf49e7b4f03bf4a88b91cabb9457
  committed_oid: b5fbcacc4aae2bd0868e3ff250626ff2934b7386
  accepted_at: 2026-12-27T22:27:55.443Z
  need_proofs:
    core-pure-typing-and-anyhow-removal.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 23/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=5e7d549d681dd7985125ba6100ad8a6aaf74fc73;candidate=fa750086d52baf49e7b4f03bf4a88b91cabb9457;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (405 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/ids.rs:187 — new public callable `parse`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/ids.rs:197 — new public callable `as_str`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/ids.rs:205 — new public callable `task_ref`'
        - '[edit_pulse.new_file] crates/acdd-core/src/git/error.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/verify/mod.rs'' relates to ''crates/acdd-state/src/usecases/submit/freshness.rs'' (30 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/draft_and_start.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_e2e/claim_verify_archive.rs'' (30 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/cleanup_and_context.rs'' (29 shared commits/callees)'
        execution_digest_salt: index_generation=635f07079385e2df34836784e1836f7b71c918bf3ebd1342f08faae680db4e74;live_files_digest=0f062e62b9e0462e318805134f6403b7093f1727435909b248098fc4244b4167
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-LEAF: `crates/acdd-core` has zero `anyhow` dependency or imports (`ARCH-V010-FOUNDATION-NO-ANYHOW`), zero manual 40/64-hex OID checks (`ARCH-V010-NO-MANUAL-HEX-OID-CHECK`), and zero `TaskRef::WHOLE_SPEC` / `CommandId::from_persisted` sentinels across the workspace.'
      verified:
      - INV-CORE-LEAF
    review_summary: 'refactor(core): drop anyhow from acdd-core/acdd-state, type DomainProvider/DepTaskTarget, and promote v0.10 ratchets'
```

### task: core-compiled-globs-and-confined-dir

```yaml
task_ref: core-compiled-globs-and-confined-dir
target: Add compiled CompiledGlobSet (with matches and matches_dir_prefix wired live in docs_domain/walk.rs) in crates/acdd-core/src/path_policy.rs deleting duplicated any_glob_matches / any_spec_glob_matches clones in src/state_bridge/{docs_domain/{ranking,invariants,mod}.rs,spec_collection.rs}, introduce a typed ConfinedDir(CanonicalPath) facade in crates/acdd-core/src/fs/ with live-consumed confined read operations (open_ro backing read_utf8 — consumed live by docs_domain/spec_collection/specs_digest so unused_public_api and dead_tails = 0; write/dir/lock methods deferred to their first consuming specs), and verify via tests/core/{fs_confinement,docs_check}.rs
scope:
- crates/acdd-core/src/path_policy.rs
- crates/acdd-core/src/fs/
- src/state_bridge/docs_domain/mod.rs
- src/state_bridge/docs_domain/ranking.rs
- src/state_bridge/docs_domain/invariants.rs
- src/state_bridge/docs_domain/walk.rs
- src/state_bridge/spec_collection.rs
- src/state_bridge/specs_digest.rs
- src/cli/docs_check.rs
- tests/core/fs_confinement.rs
- tests/core/docs_check.rs
depends_on:
- core-pure-typing-and-anyhow-removal
tags:
- default
invariants:
- 'INV-CORE-PURE-FS-SEAMS: `CompiledGlobSet` in `crates/acdd-core/src/path_policy.rs` is the sole canonical owner of glob matching and directory-prefix probes (zero `any_glob_matches` / `any_spec_glob_matches` clones), and `ConfinedDir(CanonicalPath)` in `crates/acdd-core/src/fs/` binds confined reads to a canonical root with zero `unused_public_api` or `dead_tails`.'
acceptance_criteria:
- 'AC-2: `CompiledGlobSet` replaces `any_glob_matches` and `any_spec_glob_matches` (with `matches_dir_prefix` wired live in `docs_domain/walk.rs`), `ConfinedDir` (`open_ro`/`read_utf8`) is consumed live by `docs_domain`/`spec_collection`/`specs_digest`, `crates/acdd-core/src/` remains at 15/15 entries, and `tests/core/{fs_confinement,docs_check}.rs` + `acdd lint` pass with 0 errors.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: compiled-glob-set-and-clone-removal
  title: Add CompiledGlobSet (with matches_dir_prefix) in crates/acdd-core/src/path_policy.rs and delete any_glob_matches / any_spec_glob_matches clones in src/state_bridge
  status: completed
  evidence: Added pure CompiledGlobSet (new, matches, matches_dir_prefix) in crates/acdd-core/src/path_policy.rs; deleted any_glob_matches (docs_domain/ranking.rs) and any_spec_glob_matches (spec_collection.rs); wired matches_dir_prefix live in docs_domain/walk.rs and CompiledGlobSet in docs_domain/{mod,invariants,walk}.rs and spec_collection.rs; rg confirms 0 leftover clones in src/; tests/core docs_check::compiled_glob_set_matches_and_dir_prefix_matrix passed (8/8), acdd lint/duplicates/dead_tails 0 errors.
- subtask_ref: confined-dir-facade-and-live-consumers
  title: Add ConfinedDir(CanonicalPath) facade in crates/acdd-core/src/fs/ and wire live consumers in docs_domain, specs_digest, and docs_check
  status: completed
  evidence: Added ConfinedDir(CanonicalPath) read facade (open, open_ro, read_utf8, read_bytes) in crates/acdd-core/src/fs/confined_dir.rs re-exported from fs/mod.rs (acdd-core/src 15/15, fs/ 12/15; atomic_write untouched); wired live consumers in docs_domain/{mod,invariants,walk}.rs, spec_collection.rs, and specs_digest.rs with explicit allow-discard reasons; tests/core fs_confinement::confined_dir_reads_confined_files_and_rejects_escapes passed (7/7), commitment_integrity (15/15), clippy -D warnings, and acdd lint/duplicates/dead_tails 0 errors.
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:core-compiled-globs-and-confined-dir.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w35-globs
  claim_revision: 1
  contract_revision: 1
  candidate_tree: fe5995e16bffb580c65011d6491fd3ae93802854
  committed_oid: e25136bc45790afe936ca53daeff323af8aaed32
  accepted_at: 2026-12-27T23:39:26.935Z
  need_proofs:
    core-compiled-globs-and-confined-dir.arch_review:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (28 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-core/src/fs/confined_dir.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:20 — new public callable `open`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:33 — new public callable `open_ro`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:38 — new public callable `read_utf8`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:43 — new public callable `read_bytes`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/walk.rs:76 — new public callable `nested_files_ignoring_for_globs`'
        - '[xray.cochange] untouched sibling ''src/state_bridge/spec_domain.rs'' relates to ''src/state_bridge/docs_domain/mod.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/typed_signals.rs'' relates to ''tests/core/docs_check.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/scope.rs'' relates to ''crates/acdd-core/src/path_policy.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=a8eff1b9c4f0cdc5957d93b5a1c2ffd8563f3f4978e12797dc3c6c725fb511e0;live_files_digest=0932e0f551935a79244494a6e2c3ac7b5d693486124091096236633aa5491c89
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-PURE-FS-SEAMS: `CompiledGlobSet` in `crates/acdd-core/src/path_policy.rs` is the sole canonical owner of glob matching and directory-prefix probes (zero `any_glob_matches` / `any_spec_glob_matches` clones), and `ConfinedDir(CanonicalPath)` in `crates/acdd-core/src/fs/` binds confined reads to a canonical root with zero `unused_public_api` or `dead_tails`.'
      verified:
      - INV-CORE-PURE-FS-SEAMS
    review_summary: 'refactor(core): add CompiledGlobSet with walk pruning and ConfinedDir read facade'
```

### task: core-env-layout-and-config-typing

```yaml
task_ref: core-env-layout-and-config-typing
target: Introduce constructor-injected AcddEnv (AcddEnv::from_process() in crates/acdd-core/src/config/env.rs consolidating ACDD_DEBUG/DEBUG, ACDD_MEMORY_BUDGET_MB, ACDD_ALLOW_BROAD_ROOT, ACDD_STATE_STORE_URL, ACDD_HOOKS, ACDD_RUN, ACDD_WORKSPACE_ROOT, TRACEPARENT, HOSTNAME and wired live into config/{loader,memory_budget,paths}.rs plus cross-crate consumers src/telemetry.rs and src/cli/hooks/mod.rs so unused_public_api and over_wide_visibility = 0), add pub(crate) DEFAULT_FRAMEWORKS_DIR + Adapter.frameworks_dirs (canonical layout constants in config/constants.rs), replace adapter_version Option<Value> -> Option<String> (with scalar-to-string deserialize_with for integer YAML compat), type RoadmapDisplayConfig.{badges,group_by} (updating spec/types.rs, spec/roadmap/, src/format/roadmap.rs, src/cli/dispatch_state/lifecycle.rs, and tests), and delete dead AdapterFile.workspaces (preserving live Adapter.{owners,aliases} used by acdd-index docs reader)
scope:
- crates/acdd-core/src/config/
- crates/acdd-core/src/spec/types.rs
- crates/acdd-core/src/spec/roadmap/
- src/format/roadmap.rs
- src/telemetry.rs
- src/cli/hooks/mod.rs
- src/cli/dispatch_state/lifecycle.rs
- tests/core/config_adapters.rs
- tests/acdd/spec_schemas/roadmap.rs
- tests/acdd/spec_schemas/config.rs
- tests/acdd/spec_schemas/acceptance.rs
depends_on:
- core-pure-typing-and-anyhow-removal
tags:
- default
invariants:
- 'INV-CORE-PORTS-MODULAR: Environment access in `crates/acdd-core/src/config/`, `src/telemetry.rs`, and `src/cli/hooks/mod.rs` flows through constructor-injected `AcddEnv`, layout paths derive from canonical `config/constants.rs` (`DEFAULT_FRAMEWORKS_DIR` + `Adapter.frameworks_dirs`), `adapter_version` and `RoadmapDisplayConfig.{badges,group_by}` are strictly typed, and dead `AdapterFile.workspaces` is deleted with zero `unused_public_api` or `over_wide_visibility`.'
acceptance_criteria:
- 'AC-3: `AcddEnv::from_process()` is wired live into `config/{loader,memory_budget,paths}.rs`, `src/telemetry.rs`, and `src/cli/hooks/mod.rs`; `Adapter.frameworks_dirs` + `DEFAULT_FRAMEWORKS_DIR` + typed `adapter_version` / `RoadmapDisplayConfig` + dead `AdapterFile.workspaces` removal compile and pass `tests/core/config_adapters.rs` and `tests/acdd/spec_schemas/{roadmap,config,acceptance}.rs` with 0 lint errors.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: acdd-env-and-layout-constants
  title: Add AcddEnv in crates/acdd-core/src/config/env.rs wired into config/{loader,memory_budget,paths}.rs and add DEFAULT_FRAMEWORKS_DIR + Adapter.frameworks_dirs
  status: completed
  evidence: 'Added AcddEnv::from_process() in crates/acdd-core/src/config/env.rs wired live into config/{loader,memory_budget,paths}.rs, src/telemetry.rs, and src/cli/hooks/mod.rs, plus pub(crate) DEFAULT_FRAMEWORKS_DIR and pub Adapter.frameworks_dirs; verified 0 lint errors, 0 duplicates, 0 dead_tails, clippy -D warnings, and passing config_adapters/config:: tests.'
- subtask_ref: type-adapter-version-roadmap-display-and-drop-dead-fields
  title: Replace AdapterFile.adapter_version Option<Value> -> Option<String>, type RoadmapDisplayConfig.{badges,group_by}, and delete dead Adapter.{owners,aliases,workspaces}
  status: completed
  evidence: 'Replaced AdapterFile.adapter_version with Option<String> via scalar-to-string serde::de::Visitor, added typed RoadmapBadgeKey and RoadmapGroupBy on RoadmapDisplayConfig/RoadmapReq/RoadmapResp/RoadmapRenderOptions across spec/types.rs, spec/roadmap/, src/format/roadmap.rs, src/cli/dispatch_state/lifecycle.rs, and spec_schemas tests, and deleted dead AdapterFile.workspaces while preserving live Adapter.{owners,aliases} per #3657; verified clippy -D warnings and passing core/acdd/commitment_integrity/roadmap tests.'
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:core-env-layout-and-config-typing.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w35-env
  claim_revision: 1
  contract_revision: 1
  candidate_tree: ed2f48db5fc9162a1b63ef8b0fb2f5132a81dbe3
  committed_oid: d29800a2ba5a6168f41369b98dbd9eba83ee5024
  accepted_at: 2026-12-27T23:30:09.367Z
  need_proofs:
    core-env-layout-and-config-typing.arch_review:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (15 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-core/src/config/env.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/config/env.rs:39 — new public callable `from_process`'
        - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/memory.rs'' relates to ''tests/acdd/spec_schemas/acceptance.rs'' (15 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/verification_and_git/quick_fix_reconcile.rs'' relates to ''tests/acdd/spec_schemas/acceptance.rs'' (15 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/allow_baseline_and_seam_deferral.rs'' relates to ''tests/acdd/spec_schemas/acceptance.rs'' (14 shared commits/callees)'
        execution_digest_salt: index_generation=18c40c10f654784cead3bdf238e9a6780d1fb67c77112b39d139b7ef3e205cc4;live_files_digest=a18ca8d210f9bc47ee72d7b3d6e69c8141ab2d819b5b54cf2de58380dca1bc29
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-PORTS-MODULAR: Environment access in `crates/acdd-core/src/config/`, `src/telemetry.rs`, and `src/cli/hooks/mod.rs` flows through constructor-injected `AcddEnv`, layout paths derive from canonical `config/constants.rs` (`DEFAULT_FRAMEWORKS_DIR` + `Adapter.frameworks_dirs`), `adapter_version` and `RoadmapDisplayConfig.{badges,group_by}` are strictly typed, and dead `AdapterFile.workspaces` is deleted with zero `unused_public_api` or `over_wide_visibility`.'
      verified:
      - INV-CORE-PORTS-MODULAR
    review_summary: 'refactor(core): add AcddEnv, frameworks_dirs, and typed roadmap/adapter config'
```

### task: core-git-worktree-and-clock-seams

```yaml
task_ref: core-git-worktree-and-clock-seams
target: Introduce a lightweight typed GitWorktree facade in crates/acdd-core/src/git/ with live-consumed CommitOid/TreeOid/GitError methods (head_oid, resolve_commit, resolve_tree, diff_z, plus list_owned_worktrees_info; consumed live by crates/acdd-state/src/git_ops/ and migrating src/mcp/server/worktree.rs off manual git worktree list --porcelain -z so unused_public_api and dead_tails = 0; is_tracked/last_commit_for_path deferred to first consumers) and a constructor-injected Clock trait (SystemClock + cfg(any(test, feature = "test-support")) FakeClock in crates/acdd-core/src/platform/clock.rs, held on StateEngine in acdd-state/src/usecases/mod.rs via StateEngine::open preserving 4-arg execute_on compat for harness.rs and cfg-gating test-only clock constructors, wired live into acdd-state/src/usecases/{run.rs,commands/{start,task_ops,claim,run_ops}.rs} so ambient wall-clock reads are eliminated in state commands)
scope:
- crates/acdd-core/src/git/
- crates/acdd-core/src/platform/
- crates/acdd-state/src/git_ops/
- crates/acdd-state/src/usecases/mod.rs
- crates/acdd-state/src/usecases/run.rs
- crates/acdd-state/src/usecases/commands/start.rs
- crates/acdd-state/src/usecases/commands/task_ops.rs
- crates/acdd-state/src/usecases/commands/claim.rs
- crates/acdd-state/src/usecases/commands/run_ops.rs
- src/mcp/server/worktree.rs
- tests/core/git_worktrees.rs
depends_on:
- core-pure-typing-and-anyhow-removal
tags:
- default
invariants:
- 'INV-CORE-LEAF: `GitWorktree` in `crates/acdd-core/src/git/` provides typed `CommitOid`/`TreeOid`/`GitError` operations consumed live by `crates/acdd-state/src/git_ops/` and `src/mcp/server/worktree.rs`, and `Clock`/`SystemClock`/`FakeClock` in `crates/acdd-core/src/platform/clock.rs` replaces ambient wall-clock reads in `crates/acdd-state/src/usecases/commands/` with zero `unused_public_api`.'
acceptance_criteria:
- 'AC-3: `GitWorktree` is consumed live by `crates/acdd-state/src/git_ops/`, `src/mcp/server/worktree.rs` uses `list_owned_worktrees_info` with zero manual `git worktree list`, `Clock` (`SystemClock` + `FakeClock`) is wired live into `crates/acdd-state/src/usecases/commands/`, and `tests/core/git_worktrees.rs` + `acdd-state` tests + `acdd lint` pass with 0 errors.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: git-worktree-facade-and-mcp-migration
  title: Add typed GitWorktree facade in crates/acdd-core/src/git/, wire into crates/acdd-state/src/git_ops/, and migrate src/mcp/server/worktree.rs onto list_owned_worktrees_info
  status: completed
  evidence: GitWorktree facade added in crates/acdd-core/src/git/worktree.rs (re-exported via git/mod.rs; git/ 7/15, src/ 15/15) with live-consumed head_oid/resolve_commit/resolve_tree/diff_z/list_owned_worktrees_info; consumed live by crates/acdd-state/src/git_ops/{commit,task_snapshot,snapshot,integrate}.rs and src/mcp/server/worktree.rs (migrated off manual git worktree list --porcelain -z). Verified via core::git_worktrees (3/3), acdd-state --lib, commitment_integrity (15/15), clippy -D warnings, and acdd lint/duplicates/dead_tails (0 errors/clones/dead tails).
- subtask_ref: clock-trait-and-state-command-wiring
  title: Add Clock/SystemClock/FakeClock in crates/acdd-core/src/platform/clock.rs and wire live into crates/acdd-state/src/usecases/commands/
  status: completed
  evidence: Pure-Rust Clock/SystemClock/cfg(test-support) FakeClock added in crates/acdd-core/src/platform/clock.rs (platform/ 6/15) reusing civil_parts_from_unix_ms from telemetry.rs; held as Arc<dyn Clock> on StateEngine in crates/acdd-state/src/usecases/mod.rs (4-arg execute_on preserved) and threaded live through usecases/run.rs and commands/{start,claim,run_ops,task_ops}.rs eliminating all ambient wall-clock reads there. Verified via acdd-core --lib, acdd-state --lib, core::git_worktrees (3/3), commitment_integrity (15/15), clippy -D warnings, and acdd lint/duplicates/dead_tails (0 errors/clones/dead tails).
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:core-git-worktree-and-clock-seams.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w35-git-clock
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 8e0c505163178148a21250ccd5ee92ef12bbca53
  committed_oid: 9df8fbe52173e3871da4649576501349f754085c
  accepted_at: 2026-12-27T23:29:34.952Z
  need_proofs:
    core-git-worktree-and-clock-seams.arch_review:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (16 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/git/mod.rs:32 — new public callable `list_owned_worktrees_info`'
        - '[edit_pulse.new_file] crates/acdd-core/src/git/worktree.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/git/worktree.rs:18 — new public callable `new`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/git/worktree.rs:23 — new public callable `head_oid`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/git/worktree.rs:30 — new public callable `resolve_commit`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/git/worktree.rs:36 — new public callable `resolve_tree`'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/verify/mod.rs'' relates to ''crates/acdd-state/src/usecases/commands/claim.rs'' (25 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/mod.rs'' relates to ''crates/acdd-state/src/usecases/commands/claim.rs'' (22 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/queries.rs'' relates to ''crates/acdd-state/src/usecases/commands/claim.rs'' (20 shared commits/callees)'
        execution_digest_salt: index_generation=cab91847e6b4070df7aa87e4a488e29171dfb0c53ab29544088ec0e8b0928956;live_files_digest=5a4edb4f8c64e0ef8af3ddd9634dbcd77c67ace89a78cd3482ab4d190504778b
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-LEAF: `GitWorktree` in `crates/acdd-core/src/git/` provides typed `CommitOid`/`TreeOid`/`GitError` operations consumed live by `crates/acdd-state/src/git_ops/` and `src/mcp/server/worktree.rs`, and `Clock`/`SystemClock`/`FakeClock` in `crates/acdd-core/src/platform/clock.rs` replaces ambient wall-clock reads in `crates/acdd-state/src/usecases/commands/` with zero `unused_public_api`.'
      verified:
      - INV-CORE-LEAF
    review_summary: 'refactor(core): add typed GitWorktree facade and injected Clock seam'
```

### task: split-spec-deps-and-roadmap-render

```yaml
task_ref: split-spec-deps-and-roadmap-render
target: Split absorbed crates/acdd-core/src/spec/deps.rs (998 LOC) and roadmap/render.rs (862 LOC) along file_domains seams below 600 prod LOC, and rank archive/superseded SpecStatus::Cancelled tombstones above sibling-worktree SpecStatus::Planned copies in roadmap discovery
scope:
- crates/acdd-core/src/spec/deps.rs
- crates/acdd-core/src/spec/deps/
- crates/acdd-core/src/spec/discovery/
- crates/acdd-core/src/spec/roadmap/
depends_on:
- core-compiled-globs-and-confined-dir
- core-env-layout-and-config-typing
- core-git-worktree-and-clock-seams
tags:
- default
invariants:
- 'INV-CORE-PORTS-MODULAR: `spec/deps/` and `spec/roadmap/` decompose along cohesive `file_domains` seams below 600 prod LOC, and `roadmap/discovery` treats `archive/superseded/` `SpecStatus::Cancelled` tombstones as higher lifecycle precedence than stale `SpecStatus::Planned` copies in sibling worktrees.'
acceptance_criteria:
- 'AC-3: `spec/deps/` and `spec/roadmap/` pass `acdd lint --categories all` with zero oversized-file or multi-domain warnings, and `acdd roadmap` suppresses phantom overlaps from superseded specs still present as `planned` in unmerged sibling worktrees.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: split-spec-deps-by-domain
  title: Split crates/acdd-core/src/spec/deps.rs into cohesive submodules under crates/acdd-core/src/spec/deps/
  status: completed
  evidence: 'Split crates/acdd-core/src/spec/deps.rs (1003 LOC) into acyclic submodules mod.rs (11 LOC), resolution.rs (424 LOC), resolver.rs (263 LOC), and validation.rs (341 LOC) preserving all public re-exports and spec/ at 13 entries; fixed stale DepRuntimeLookup doc comments; verified 0 lint errors/warnings, 0 cycles, 0 duplicates, 0 dead_tails, acdd-core --lib spec:: 6/6, commitment_integrity 15/15, workspace clippy -D warnings exit 0.'
- subtask_ref: split-roadmap-render-and-cancelled-tombstone-precedence
  title: Split crates/acdd-core/src/spec/roadmap/render.rs along file_domains seams and rank archive/superseded SpecStatus::Cancelled above sibling Planned copies
  status: completed
  evidence: Split crates/acdd-core/src/spec/roadmap/render.rs (863 LOC) into mod.rs (416 LOC), fields.rs (283 LOC), and task_entries.rs (191 LOC) keeping roadmap/ at 6 entries and render/ at 3 entries with zero shallow_module/oversized/multi-domain lint violations; updated copy_priority_key in roadmap/discovery.rs with is_superseded_cancelled_tombstone so archive/superseded SpecStatus::Cancelled tombstones outrank stale sibling-worktree SpecStatus::Planned copies while preserving Active/Completed/non-superseded Cancelled precedence; added table-driven unit test copy_priority_key_ranks_superseded_cancelled_above_sibling_planned (6/6 passed).
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:split-spec-deps-and-roadmap-render.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w4-spec-split
  claim_revision: 1
  contract_revision: 1
  candidate_tree: a437884582d53cc54d05bbbe7f21d7ddee627224
  committed_oid: d8088b03fd24f138afba38fbd041a555fb63f65b
  accepted_at: 2026-12-28T00:40:40.885Z
  need_proofs:
    split-spec-deps-and-roadmap-render.arch_review:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-core/src/spec/deps/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-core/src/spec/deps/resolution.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-core/src/spec/deps/resolver.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-core/src/spec/deps/validation.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-core/src/spec/roadmap/render/fields.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-core/src/spec/roadmap/render/mod.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/spec/roadmap/graph.rs'' relates to ''crates/acdd-core/src/spec/roadmap/types.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/deps/external.rs'' relates to ''crates/acdd-core/src/spec/deps/resolver.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/deps/syntax.rs'' relates to ''crates/acdd-core/src/spec/deps/resolver.rs'' (6 shared commits/callees)'
        execution_digest_salt: index_generation=b35c04074b0aacc24cd795bab4096e83a0bd701b3833313fc0a236664a77fb22;live_files_digest=62cddc464ffa5dd49d12b0a0cc97a40d0f4578f87f2249d10b454c9ecdeebf2e
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-PORTS-MODULAR: `spec/deps/` and `spec/roadmap/` decompose along cohesive `file_domains` seams below 600 prod LOC, and `roadmap/discovery` treats `archive/superseded/` `SpecStatus::Cancelled` tombstones as higher lifecycle precedence than stale `SpecStatus::Planned` copies in sibling worktrees.'
      verified:
      - INV-CORE-PORTS-MODULAR
    review_summary: 'refactor(spec): split deps/render by domain seam and type ArchivePlacement/SpecCopyOrigin'
```

### task: remove-self-dev-cycles-and-rename-root-package

```yaml
task_ref: remove-self-dev-cycles-and-rename-root-package
target: Eliminate cyclic path = "." self dev-dependencies via required-features = ["test-support"] while wiring --features test-support / --all-features into scripts/check-full-repo.sh, scripts/test-macos-ssh.sh, .acdd/workflows/default.yaml, and .github/workflows/ci.yml so zero integration tests are skipped; rename transitional root package contextunity-acdd to acdd (doc = false on [[bin]] acdd, preserving contextunity-acdd release assets while keeping src/ unmoved until STATE-005); and update tests, ADR 0001, modularity.md, AGENTS.md, and INSTALL.md
scope:
- Cargo.toml
- Cargo.lock
- crates/acdd-state/Cargo.toml
- src/lib.rs
- src/main.rs
- tests/
- scripts/check-full-repo.sh
- scripts/test-macos-ssh.sh
- .acdd/workflows/default.yaml
- .github/workflows/ci.yml
- docs/adr/0001-crate-dag-and-layer-boundaries.md
- docs/architecture/modularity.md
- AGENTS.md
- INSTALL.md
extended_scope:
- path: src/mcp/server/types.rs
  reason: Gate reader_registration_count on feature = test-support instead of any(test, feature = test-support) because acdd_index::db::reader::idle::idle_reader_registration_count requires test-support; fixes cargo test --lib without cyclic self dev-dependency
- path: crates/acdd-index/src/languages/programming/rust/macros/attributes.rs
  reason: Recognize cfg(feature = "test-support") as test-only in eval_cfg_is_test_only so dead_tails.unreachable does not false-positive on src/mcp/server/types.rs::reader_registration_count
depends_on:
- core-compiled-globs-and-confined-dir
- core-env-layout-and-config-typing
- core-git-worktree-and-clock-seams
tags:
- default
invariants:
- 'INV-WORKSPACE-NO-SELF-DEV-CYCLE: Zero workspace manifests declare cyclic `path = "."` self `dev-dependencies`; `scripts/check-full-repo.sh`, `scripts/test-macos-ssh.sh`, `.acdd/workflows/default.yaml`, and `.github/workflows/ci.yml` pass `--features test-support` (and `failpoints` where needed) so no integration test is silently skipped; `cargo doc` builds cleanly without `acdd` lib/bin name collisions; and `src/` stays unmoved through Waves 1–3 ahead of `STATE-005` virtual-workspace conversion.'
acceptance_criteria:
- 'AC-3: Transitional root package builds as `acdd` (`doc = false` on `[[bin]] name = "acdd"`), `tests/` compiles against `acdd::`, `INSTALL.md` retains `contextunity-acdd` release asset names, `check-full-repo.sh`/`test-macos-ssh.sh`/`default.yaml`/`ci.yml` run every `required-features = ["test-support"]` test binary with non-zero executed test counts, and `cargo test --test commitment_integrity`, `acdd lint --categories all`, `acdd docs check`, and `acdd validate` pass with 0 errors.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: drop-self-dev-cycles-and-rename-acdd
  title: Remove path = "." self dev-dependencies via required-features = ["test-support"], rename transitional root package to acdd (doc = false on bin, keeping src/ unmoved for Wave 1-3), and migrate src/{lib,main}.rs + tests/ imports
  status: completed
  evidence: 'Removed cyclic path="." self dev-dependencies from Cargo.toml and crates/acdd-state/Cargo.toml via required-features=["test-support"] (6 root tests: core, mcp, acdd, query_context, languages, linker) and ["test-support", "failpoints"] (state_integration). Renamed root package/lib to acdd with doc=false on [[bin]] acdd; migrated src/main.rs and all tests/ imports from contextunity_acdd:: to acdd:: (0 remaining); gated tests/common/{cli,mcp_client,mcp_harness,link_catalog} under test-support. Kept chrono in acdd-state (used by start.rs:32). Verified cargo doc --no-deps --workspace, cargo clippy --workspace --all-targets --all-features -- -D warnings, cargo test --tests --features test-support --no-run, cargo test --package acdd-state --test state_integration --features test-support,failpoints --no-run, and cargo test --test commitment_integrity (15/15).'
- subtask_ref: drop-self-dev-cycles-and-wire-test-features
  title: Remove path = "." self dev-dependencies via required-features = ["test-support"], wire --features test-support/failpoints in check-full-repo.sh, test-macos-ssh.sh, default.yaml, and ci.yml, and rename transitional root package to acdd (doc = false on bin, updating src/{lib,main}.rs and tests/)
  status: completed
  evidence: Wired --all-features into scripts/check-full-repo.sh (Phase 2), scripts/test-macos-ssh.sh (workspace + targeted --features test-support / test-support,failpoints), and .github/workflows/ci.yml (test job); wired --features test-support and test-support,failpoints into .acdd/workflows/default.yaml rust-check-and-test by_pattern entries. Verified cargo test --test linker --features test-support -- --list reports 114 tests and cargo run -q -- validate exits 0.
- subtask_ref: update-adr-0001-modularity-and-install-docs
  title: Update docs/adr/0001-crate-dag-and-layer-boundaries.md, docs/architecture/modularity.md, AGENTS.md, and INSTALL.md (preserving contextunity-acdd release assets)
  status: completed
  evidence: 'Updated docs/adr/0001-crate-dag-and-layer-boundaries.md (acdd host crate name, doc=false, required-features, no self dev-dependencies) and docs/architecture/modularity.md (no cyclic self dev-dependencies bullet). Preserved contextunity-acdd release assets in INSTALL.md and non-package identifiers in src/mcp/tools/dispatch.rs and tests/. Verified acdd lint --categories all --severity error: 0 errors on ADR 0001, 0 new errors on modularity.md (live-edit), 0 errors on src/main.rs.'
receipt:
  run_id: CORE-001-core-seams--20261227145616-1772730-1
  node_cursor: root:remove-self-dev-cycles-and-rename-root-package.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w4-rename
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 32e63e2ac5dc53949fd24f5454b965f7d080359c
  committed_oid: 0a77c607ac8900f3040148a2212a56a5d7528e03
  accepted_at: 2026-12-28T01:25:13.384Z
  need_proofs:
    remove-self-dev-cycles-and-rename-root-package.arch_review:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (18 warning(s), 144 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''tests/acdd/swarm/blackboard_and_ops.rs'' relates to ''tests/acdd/swarm/schema_and_storage.rs'' (23 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/swarm/concurrency_and_contention.rs'' relates to ''tests/acdd/swarm/handoff_and_worktrees.rs'' (23 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/git_ops/binary_and_failpoint.rs'' relates to ''tests/acdd/swarm/handoff_and_worktrees.rs'' (19 shared commits/callees)'
        execution_digest_salt: index_generation=08ebd2847ff2dcc25d221723a7e106391e27503afc1ece85effc1df40de1fc16;live_files_digest=6722cea1c093a4d62d6c6bc6edb34c744126c281b2c9448756d32be1bb7cc9a5
  rollup:
    verified_invariants:
      applicable:
      - 'INV-WORKSPACE-NO-SELF-DEV-CYCLE: Zero workspace manifests declare cyclic `path = "."` self `dev-dependencies`; `scripts/check-full-repo.sh`, `scripts/test-macos-ssh.sh`, `.acdd/workflows/default.yaml`, and `.github/workflows/ci.yml` pass `--features test-support` (and `failpoints` where needed) so no integration test is silently skipped; `cargo doc` builds cleanly without `acdd` lib/bin name collisions; and `src/` stays unmoved through Waves 1–3 ahead of `STATE-005` virtual-workspace conversion.'
      verified:
      - INV-WORKSPACE-NO-SELF-DEV-CYCLE
    review_summary: 'refactor(workspace): remove self dev-dependencies, wire test-support features, and rename root package to acdd'
```
