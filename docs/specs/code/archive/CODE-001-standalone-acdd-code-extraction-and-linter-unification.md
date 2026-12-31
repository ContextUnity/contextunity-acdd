---
id: CODE-001-standalone-acdd-code-extraction-and-linter-unification
title: Priority extraction of unified crates/acdd-code ([[bin]] acdd-code) absorbing indexer and linter, zero-Tree-sitter slim acdd, CodeProviderClient seam, and Tree-sitter 0.25 grammar fidelity
spec: contract
status: completed
track: code
binary: acdd-code
release: v0.10
supersedes:
- AR-011-code-split
- UX-007-map-projection
- LS-021-parser-runtime-025-and-grammar-fidelity
depends_on:
- CORE-001-core-seams-spec-absorption-and-cutover
guidance:
  hitl: pro
owners:
- Cargo.toml
- Cargo.lock
- crates/acdd-core/src/contracts/facts.rs
- crates/acdd-core/src/markdown.rs
- crates/acdd-core/src/response.rs
- crates/acdd-core/src/ports/mod.rs
- crates/acdd-core/src/ports/domain.rs
- crates/acdd-core/src/ports/code_client.rs
- crates/acdd-core/src/ports/code_client/
- crates/acdd-core/src/config/
- crates/acdd-code/Cargo.toml
- crates/acdd-code/build.rs
- crates/acdd-code/build_manifests.rs
- crates/acdd-code/build_vocabularies.rs
- crates/acdd-code/AGENTS.md
- crates/acdd-code/src/
- crates/acdd-code/tests/
- crates/acdd-code/vocabularies/
- crates/acdd-code/vendor/
- crates/acdd-index/Cargo.toml
- crates/acdd-index/AGENTS.md
- crates/acdd-index/build.rs
- crates/acdd-index/build_manifests.rs
- crates/acdd-index/build_vocabularies.rs
- crates/acdd-index/src/
- crates/acdd-index/vendor/
- crates/acdd-index/vocabularies/
- crates/acdd-lint/Cargo.toml
- crates/acdd-lint/AGENTS.md
- crates/acdd-lint/src/
- .acdd/lint/allow.yaml
- .acdd/lint/rules.yaml
- .acdd/lint/zones.yaml
- .acdd/lint/rules-code.yaml
- .acdd/lint/rules-v010-migration.yaml
- .acdd/workflows/default.yaml
- crates/acdd-state/src/workflow/embedded/code.yaml
- crates/acdd-state/src/usecases/submit/budget.rs
- crates/acdd-state/src/usecases/submit/mod.rs
- .github/workflows/ci.yml
- scripts/check-full-repo.sh
- scripts/test-macos-ssh.sh
- src/lib.rs
- src/main.rs
- src/cli/
- src/mcp/
- src/engine/
- src/state_bridge/mod.rs
- src/state_bridge/code_domain/
- src/state_bridge/lint_domain/
- src/state_bridge/docs_domain/
- src/state_bridge/services.rs
- src/state_bridge/common.rs
- src/state_bridge/diff_paths.rs
- src/state_bridge/overview.rs
- src/state_bridge/spec_collection.rs
- src/state_bridge/specs_digest.rs
- src/state_bridge/worktree_db.rs
- src/state_bridge/worktree_scope.rs
- src/format/
- tests/
- scripts/generate_vocabularies.py
- scripts/verify-live-corpus.sh
- scripts/live-corpus/manifest.json
- TESTS.md
- AGENTS.md
- docs/adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md
- docs/architecture/indexing.md
- docs/architecture/modularity.md
- docs/reference/cli-acdd-code.md
- docs/reference/languages.md
- website/
invariants:
- 'INV-SLIM-ACDD-ZERO-TREESITTER: Root `acdd` (`Cargo.toml` normal and `[dev-dependencies]`, plus `src/`) carries zero direct or dev dependencies on `acdd-code`, `tree-sitter*`, `petgraph`, or code-map `rusqlite`; all indexed code, graph, and lint operations cross `CodeProviderClient` (`crates/acdd-core/src/ports/code_client.rs`) with protocol and integer `ENGINE_SCHEMA_VERSION` handshake enforcement (`CODE_PROVIDER_VERSION_SKEW`).'
- 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `crates/acdd-code` unifies AST indexing, linking, storage, and the 110+ rule linter (`crates/acdd-index` and `crates/acdd-lint` retired; Cargo `feature = "lint"` retired inside standalone `acdd-code` so 175 `#[cfg(feature = "lint")]` seams, `lint_config.rs` stub, duplicated threshold constants, and crate-wide `#![allow(dead_code)]` are deleted while `lang-*`/`all-languages` feature cells stay intact), folds top-level modules (`lint_config.rs` -> `lint_contract/`, `commitments.rs` -> `store/commitments/`, `interner.rs` -> `models/`, `typed_facts/` -> `semantic/`, `provider/` -> `cli/provider/`) so `crates/acdd-code/src/` stays `15/15` entries (`wide_directory`), enforces `#![forbid(unsafe_code)]` across `lint_contract/` and `spectrum/lint/`, and reads specifications exclusively via `acdd_core::spec::frontmatter`.'
- 'INV-CODE-FOUR-STAGE-PIPELINE: `crates/acdd-code/src/` follows the strictly acyclic Optical Crystallography DAG (`models -> semantic -> lint_contract -> syntax_primitives -> language_contracts -> ast_helpers -> profiles_and_discovery(languages,docs,scanner) -> ast_engine -> linker -> store -> (pipeline || spectrum) -> reader -> cli`), physically separating `store/` (Lattice: 100% of `rusqlite` confined here, store-level overlay handles in `store/facade/overlay.rs`, Merkle sealing, generic `Page<T>`, typed `StoreError` with zero `LAST_EXPIRED_BUDGET`/`LINE_FTS` thread-locals, and `LatticeView` implemented by `SqliteLattice` + `InMemoryLattice`) from `spectrum/` (Spectrum: zero `rusqlite`, zero Tree-sitter, zero `ACTIVE_LINT_CACHE` thread-local, zero raw `std::fs`; `CsrGraph`, `Liveness`, `CallableRoles`, clones, cycles, `map.rs`, `Score`, `ClosedWorldPrecondition`, 110+ rules over `&dyn LatticeView` + `&SpectrumContext`) and `reader/` (Spectrometer & Assay Bench: `CodeMapReader` and its facade impls in `reader/codemap/`, `governance`, `diagnostics`, `shields`, `reader/edit_pulse/`, and `reader/eval.rs` composing `Lattice + Spectrum + Atom` downward via `InMemoryLattice` with zero `:memory:` SQLite, zero `populate_eval_db`, and zero `store -> reader` or `store -> spectrum` upward edges), enforced in `.acdd/lint/zones.yaml` and `.acdd/lint/rules-code.yaml`.'
- 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: When `code-map.sqlite` or `acdd-code` is absent, `acdd read` (`lines`, `raw`, `search`), `DocsDomainProvider` (`paths.*`, `specs.*`, `docs.links`, `docs.specs`, filesystem `docs.invariants`), and `SpecDomainProvider` succeed in-process inside `acdd` with zero `acdd_code` imports.'
- 'INV-GRAMMAR-FIDELITY-025: All bundled grammars run on `tree-sitter 0.25` (`tree-sitter-kotlin-ng 1.1.0`); `Authoritative` parse errors stay `syntax.parse` (`error`), while `BestEffort` parse gaps emit `syntax.parse_gap` (`warn`) with persisted `errors.end_line` spans, report separately in `overview`/`diagnostics`/`impact`, exclude from cleanliness score, and keep closed-world rules fail-open inside gap spans.'
acceptance_criteria:
- 'AC-1: GIVEN the workspace after `CORE-001`, WHEN `crates/acdd-index` and `crates/acdd-lint` merge into `crates/acdd-code` (`[lib]` + `[[bin]] acdd-code`, `<= 15` top-level `src/` entries), `.acdd/lint/{rules,zones,rules-v010-migration}.yaml` and `tests/commitment_integrity/` update to `crates/acdd-code/src/{store,spectrum,reader}/**`, `config::loader::policy()` migrates to typed `PersistedAdapterSnapshot` (removing `Adapter.{milestones,plans}`), and code-plane + Merkle tests move into `crates/acdd-code/tests/`, THEN every 17-domain Merkle `output_root` across all 7+1 control repositories stays bit-identical on pure relocation prior to the `tree-sitter 0.25` upgrade, and root `acdd` shows zero `acdd-code` or `tree-sitter*` edges in `cargo tree -p acdd`.'
- 'AC-2: GIVEN `SubprocessCodeProvider` (`acdd-code stdio-oneshot` and `hook-probe` using closed typed `CodeRequest`/`CodeResponse` enums in `crates/acdd-core/src/ports/code_client.rs` with zero `serde_json::Value` RPC bags), `acdd mcp` lazy idle-expiring `acdd-code` child management, `StateEngine` (`CodeDomainProvider`, `LintDomainProvider`, `BudgetSpansProvider`, `DocsDomainProvider`, `worktree_db`/`worktree_scope`), `src/cli/` (`docs_check`, `dispatch_code`, `lint`, `score`, `paths`), and `src/format/` typed DTO rendering + provenance spotlighting hooks, WHEN invoked across CLI, MCP, and hooks, THEN pure-Rust CLI/git hook checks avoid spawning `acdd-code`, version mismatches fail closed with `CODE_PROVIDER_VERSION_SKEW`, `--release` cold-CLI `acdd lint --live-edit` (`spawn(acdd) -> spawn(acdd-code)`, ad-hoc `codesign`ed on macOS) satisfies `p50 <= 25 ms` and `p95 <= 25 ms`, and missing `acdd-code` degrades gracefully on pure-FS reads and docs.'
- 'AC-3: GIVEN physical root-module separation of `store/` and `spectrum/` (decomposing `spectrum/lint/mod.rs` 1,067 prod LOC and `languages/types/mod.rs` 989 prod LOC below 650 prod LOC, injecting `AtomFacts` into `spectrum/` diff/`--live-edit` paths, and adding `Spectrum` projections in `crates/acdd-code/src/spectrum/map.rs`) plus `tree-sitter 0.25` (`tree-sitter-kotlin-ng 1.1.0`) with integer `ENGINE_SCHEMA_VERSION` and `GrammarFidelity` (`Authoritative` vs `BestEffort` `syntax.parse_gap` + `errors.end_line`), WHEN verified across default and `--all-features` builds, THEN Omarchy CSS & Bash hard `parse_errors = 0` (`<= 22` `syntax.parse_gap` warnings), MemPalace preserves its defect canary, and `acdd-code lint --categories all`, `acdd-code lint eval`, `cargo test --workspace --all-targets --features test-support`, `acdd docs check`, `acdd validate`, `./website/build.sh --check`, and `./scripts/verify-live-corpus.sh` pass across all 7+1 control repositories.'
required_skills:
- acdd
- contract-planning
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-31T16:20:57.395Z
  target_base: dev
  target_base_commit: b350026dd49ffd9bb8b1e303133768e46d76eb24
  task_receipts:
    add-in-memory-lattice-and-migrate-assay:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:add-in-memory-lattice-and-migrate-assay.deliver
      gate_id: deliver
      worker_id: code001-w1d-deliver-helium
      claim_revision: 1
      contract_revision: 1
      candidate_tree: a8428f373a79437ec37e7d52363d95a985c05dee
      committed_oid: 1101810ebf73bf3975ce690c03f420e0abb04141
      accepted_at: 2026-12-29T16:12:19.168Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CODE-FOUR-STAGE-PIPELINE: `reader/eval.rs` and `reader/edit_pulse/` execute over pure-Rust `InMemoryLattice` with zero `:memory:` SQLite, zero `populate_eval_db`, zero `with_text_only_neighbor_annotations`, and zero direct `std::fs` calls (routed through canonical `WorkspaceSourcePort` in `crates/acdd-code/src/store/source.rs`); `ARCH-V010-LINT-NO-DIRECT-FS` enforces `error` at `0` violations.'
          verified: []
    build-scripts-docs-and-live-corpus-baseline-gate:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:build-scripts-docs-and-live-corpus-baseline-gate.deliver
      gate_id: deliver
      worker_id: deliverer-w7
      claim_revision: 1
      contract_revision: 1
      candidate_tree: fba9a058d4cd847fe15c6b8d7c3d4f268efa941e
      committed_oid: 550177fbb334b8622f3e4e2c0a00abafad569c95
      accepted_at: 2026-12-31T08:40:29.327Z
      need_proofs:
        build-scripts-docs-and-live-corpus-baseline-gate.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 1/200 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=ff923dd87d17197a5e6c87ac3bab45d5607888aa;candidate=fba9a058d4cd847fe15c6b8d7c3d4f268efa941e;max=200;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 192 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''ROADMAP.md'' relates to ''website/templates/index.html'' (5 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''website/pages/next_release.md.in'' relates to ''website/templates/index.html'' (5 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/languages/programming/typescript/grammar.rs'' relates to ''docs/reference/languages.md'' (4 shared commits/callees)'
            execution_digest_salt: index_generation=f51a1b8708be8fe3e3c99962f5b464cad3403c3174e4ebeccf56182e970ced40;live_files_digest=2501cd6b0e0b99cd618d2fb1d8c6d96aa165e039c82301e8cd3dcb9855f44c32
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CODE-FOUR-STAGE-PIPELINE: Documentation, verification gates, scripts, and live-corpus manifest reflect the `acdd` + `acdd-code` binary split and `tree-sitter 0.25` `GrammarFidelity` contract with zero stale `acdd-index`/`acdd-lint` references.'
          verified: []
        review_summary: 'docs(code-001): reconcile two-binary docs, website, verify-live-corpus.sh, and CODE-001 corpus baseline'
    cli-mcp-hooks-delegation-and-zero-treesitter-fence:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:cli-mcp-hooks-delegation-and-zero-treesitter-fence.deliver
      gate_id: deliver
      worker_id: deliverer-w5
      claim_revision: 1
      contract_revision: 4
      candidate_tree: c584afd7ee95196572fa5be5782369d378d806b6
      committed_oid: d053ae2ab7e4e16140d0b4a2ea32d5cf02ed6063
      accepted_at: 2026-12-30T21:39:11.737Z
      need_proofs:
        cli-mcp-hooks-delegation-and-zero-treesitter-fence.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 198/200 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=50cd7d876ef8b1514b8808055c89ec7ea9150bbd;candidate=c584afd7ee95196572fa5be5782369d378d806b6;max=200;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (875 warning(s), 192 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.file_growth] src/cli/dispatch_code.rs:1061 — production lines 749 -> 1061 (limit 1000)'
            - '[edit_pulse.file_growth] src/engine/guide.rs:1043 — production lines 565 -> 1043 (limit 1000)'
            - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/read_handlers.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-core/src/ports/code_client/discovery.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-core/src/ports/code_client/read_search.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] src/mcp/server/code_child.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''tests/acdd/swarm/blackboard_and_ops.rs'' relates to ''tests/acdd/swarm/schema_and_storage.rs'' (23 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/swarm/concurrency_and_contention.rs'' relates to ''tests/acdd/swarm/handoff_and_worktrees.rs'' (23 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''tests/acdd/swarm/handoff_and_worktrees.rs'' (20 shared commits/callees)'
            execution_digest_salt: index_generation=7f09823153cb8badaaa2da98bd2a01365f93b61ff6781df22fd2556c77d3bb12;live_files_digest=04022d2101785219a846192b71170118a70d0f9394e9417e56827ee167b07a76
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SLIM-ACDD-ZERO-TREESITTER: `cargo tree -p acdd` contains zero `acdd-code`, `tree-sitter*`, `petgraph`, or code-map `rusqlite` dependencies across normal and dev targets; root `src/` carries zero `acdd_code` imports (`ARCH-V010-HOST-NO-INDEX-COUPLING` = 0); and narrowed `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER` is promoted to `error` at `0` violations.'
          verified: []
        review_summary: 'feat(acdd): delegate CLI/MCP/hooks to acdd-code RPC and enforce zero-treesitter host fence'
    code-provider-graph-and-analyze-rpcs:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:code-provider-graph-and-analyze-rpcs.deliver
      gate_id: deliver
      worker_id: deliverer-w4c2
      claim_revision: 1
      contract_revision: 1
      candidate_tree: b3550adf7b5c76901422bed1524e863cf2ec9dba
      committed_oid: c692393226a6bb14b2b3d5222338067e7b8a1fa3
      accepted_at: 2026-12-30T03:41:07.359Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` carries closed typed wire DTOs (zero `serde_json::Value` RPC bags) for all graph query, inspect/explain/impact, export_map, full overview, all 10 `AnalyzeMode` payloads, score, and typed `AmbiguousSelector` candidates over `acdd-code stdio-oneshot` and `stdio-serve`.'
          verified: []
        review_summary: Add closed lossless graph/navigation/export/overview/analyze/score RPC DTOs and direct-decode handlers with dual-transport parity
    code-provider-protocol-cli-and-metrics:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:code-provider-protocol-cli-and-metrics.deliver
      gate_id: deliver
      worker_id: code001-w3-deliver-helium
      claim_revision: 1
      contract_revision: 2
      candidate_tree: d4eb456f969172370205445464aa58108398d981
      committed_oid: 5829de95278018b7ee4496e779747b5bbd1d9c54
      accepted_at: 2026-12-29T20:47:21.362Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `acdd-code` entrypoints under `crates/acdd-code/src/cli/` serve closed typed `CodeRequest`/`CodeResponse` enums (sharing `acdd_core::contracts::facts::AnalyzeMode` with zero `serde_json::Value` RPC bags) over `stdio-oneshot` and `hook-probe` with `CODE_PROVIDER_VERSION_SKEW` checking, return `std::process::ExitCode` with zero `std::process::exit()`, keep `crates/acdd-code/src/` at `15/15` entries, and emit `.acdd/codemap-metrics.json` atomically (`O_NOFOLLOW`) from cold build and delta publication with zero `unused_public_api`.'
          verified: []
    code-provider-stdio-serve-and-core-rpcs:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:code-provider-stdio-serve-and-core-rpcs.deliver
      gate_id: deliver
      worker_id: deliverer-w4c1
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 306ca7a33f561a95afccfe7681422780c870abf2
      committed_oid: 66497594886a126a329c16f0a3861de4b3c54a6f
      accepted_at: 2026-12-30T01:07:07.925Z
      need_proofs:
        code-provider-stdio-serve-and-core-rpcs.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 148/200 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=cea03f0cb87b346c1090e97d66f7a54fd3b1fcf4;candidate=306ca7a33f561a95afccfe7681422780c870abf2;max=200;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (37 warning(s), 192 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/codec.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/handlers.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/lint_handlers.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/search_handlers.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/store/facade/overlay.rs:296 — new public callable `read_validated_overlay_meta`'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/linker/rust/forwarding/alias_resolver.rs'' relates to ''crates/acdd-code/src/linker/rust/forwarding/mod.rs'' (16 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/store/writer/delta.rs'' relates to ''crates/acdd-code/src/store/facade/overlay.rs'' (16 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/pipeline/cold.rs'' relates to ''crates/acdd-code/src/pipeline/delta.rs'' (14 shared commits/callees)'
            execution_digest_salt: index_generation=ebcbde562a20f29763192294f9592905ed299136d8c3f1884ee1f4bf7f2f7769;live_files_digest=07984e4cb9d1b14279ac7e107d15663e2a34e9647363c2d7d9926eaa4d9e70b3
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` carries closed typed wire DTOs (zero `serde_json::Value` RPC bags) for core read/search/docs/lint/edit_pulse/shields/overlay_meta/delta operations over `acdd-code stdio-oneshot` and persistent `acdd-code stdio-serve`, `store/facade/overlay.rs` exposes typed `OverlayMeta`, and fresh-process `delta` initializes `ensure_profile_linker_dispatch()` without panicking.'
          verified: []
        review_summary: 'Add stdio-serve, closed typed core RPCs, OverlayMeta, and #4107/#4122 linker fixes'
    decouple-analyze-and-traversal-off-sqlite:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:decouple-analyze-and-traversal-off-sqlite.deliver
      gate_id: deliver
      worker_id: code001-w1c-deliver-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 54ecdbc983c032a059eca8710269eef4304c7dfd
      committed_oid: 18861eecf0d6c821cdc783f5ab2fa29634b33fd4
      accepted_at: 2026-12-29T14:19:45.497Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CODE-FOUR-STAGE-PIPELINE: `spectrum/` carries zero `rusqlite` imports and zero raw AST extractor calls across `spectrum/lint/`, `spectrum/analyze/`, and `spectrum/traversal/`; `SourceExtractor` + `AstSourceExtractor` live in `crates/acdd-code/src/ast/` (zero raw extractors in `store/` or `spectrum/`); `store/lattice/sqlite/analyze.rs` serves typed analyze reads and `OwnedSqliteLattice` with zero SQL string tunneling; and `ARCH-V010-SPECTRUM-NO-SQLITE` (`260 -> 0`) plus `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM` (`9 -> 0`) enforce `error`.'
          verified: []
    decouple-lint-analyze-and-in-memory-assay:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:decouple-lint-analyze-and-in-memory-assay.deliver
      gate_id: deliver
      worker_id: code001-w1b-deliver-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 07a88296b27b20cd314cc00372aefd7149bb9015
      committed_oid: dfa568873ab9aab212f2839f25c3c2fcec73af64
      accepted_at: 2026-12-29T11:51:24.657Z
      need_proofs:
        decouple-lint-analyze-and-in-memory-assay.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 63/200 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=190886254113fbc4df26af438e920d62baf5d1c0;candidate=07a88296b27b20cd314cc00372aefd7149bb9015;max=200;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (453 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/sqlite/lint.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/sqlite/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/sqlite/traversal.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/sqlite/types.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/store/lattice/sqlite/types.rs:35 — new public callable `open_pinned`'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/store/lattice/view.rs:238 — new public callable `lint_indexed_files`'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/reader/eval.rs'' relates to ''crates/acdd-code/src/reader/edit_pulse/rules.rs'' (16 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/store/writer/delta.rs'' relates to ''crates/acdd-code/src/store/facade/overlay.rs'' (16 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/pipeline/cold.rs'' relates to ''crates/acdd-code/src/pipeline/delta.rs'' (14 shared commits/callees)'
            execution_digest_salt: index_generation=8721d4a76ffd99e470043204ca77abc4fddd0ef6069e68f92c4cfaa5462e3086;live_files_digest=81b813a18384d9d29242f04c2025ee36f5d541dc7cc7bbc0e1d36aada8d0f2b4
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CODE-FOUR-STAGE-PIPELINE: 100% of `rusqlite` inside `crates/acdd-code` is confined to `store/` behind `LatticeView` (`SqliteLattice` + `InMemoryLattice`); `spectrum/` holds zero `rusqlite`, zero raw Tree-sitter, zero `std::fs`, and zero `thread_local!` sidechannels; `reader/eval.rs` and `reader/edit_pulse/` run over `InMemoryLattice` with zero `:memory:` SQLite or `populate_eval_db`; `delta_linked_worktree_overlay` auto-falls back to a local standalone cold build on `manifests_changed || adapter_changed`; and `ARCH-V010-SPECTRUM-NO-SQLITE`, `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM`, `ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS`, `ARCH-V010-LINT-NO-RAW-DB-OPEN`, and `ARCH-V010-LINT-NO-DIRECT-FS` are promoted to `error` at `0` violations.'
          verified: []
    introduce-lattice-view-and-decouple-spectrum:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:introduce-lattice-view-and-decouple-spectrum.deliver
      gate_id: deliver
      worker_id: code001-w1-deliver-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 8f4821372eced7a4423695b98252fcec49e5e45a
      committed_oid: 02e6f352929caf4b4f7c7dde78cfd053136ea4b9
      accepted_at: 2026-12-29T09:32:09.927Z
      need_proofs:
        introduce-lattice-view-and-decouple-spectrum.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 92/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=f7cdfd95a6b5dd9850e055f32616f895630705d8;candidate=8f4821372eced7a4423695b98252fcec49e5e45a;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (721 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/models/facts.rs:36 — new public callable `push_literal`'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/models/facts.rs:52 — new public callable `push_env_read`'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/models/facts.rs:56 — new public callable `mark_incomplete`'
            - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/sqlite.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/store/lattice/sqlite.rs:22 — new public callable `verified_calls_covered_cte`'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/spectrum/lint/registry.rs'' relates to ''crates/acdd-code/src/spectrum/lint/mod.rs'' (16 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/reader/eval.rs'' relates to ''crates/acdd-code/src/spectrum/lint/mod.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/ast/visitor/declaration.rs'' relates to ''crates/acdd-code/src/ast/visitor/mod.rs'' (10 shared commits/callees)'
            execution_digest_salt: index_generation=76043fb8151167a4cef5104c0ea654abde0ad19416562f5ad09ad1be4d860b2b;live_files_digest=94db8e2411eca343a0ab26ee9d3134485318ec7b9a7a0e226f8cdce06fcff6fd
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CODE-FOUR-STAGE-PIPELINE: 100% of `rusqlite` inside `crates/acdd-code` is confined to `store/` behind `LatticeView` (`SqliteLattice` + `InMemoryLattice`); `spectrum/` holds zero `rusqlite`, zero raw Tree-sitter, zero `std::fs`, and zero `thread_local!` sidechannels; `reader/eval.rs` and `reader/edit_pulse/` run over `InMemoryLattice` with zero `:memory:` SQLite or `populate_eval_db`; `ARCH-V010-SPECTRUM-NO-SQLITE`, `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM`, `ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS`, `ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE`, `ARCH-V010-LINT-NO-RAW-DB-OPEN`, and `ARCH-V010-LINT-NO-DIRECT-FS` are promoted to `error` at `0` violations.'
          verified: []
    merge-index-and-lint-into-acdd-code:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:merge-index-and-lint-into-acdd-code.deliver
      gate_id: deliver
      worker_id: code001-w0-deliver-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: d65d2e5eddc2a620962e39a87e16646aba901dfe
      committed_oid: 1598e8302fbef4bda8c367014187fb4c54cb3f9a
      accepted_at: 2026-12-29T06:09:32.826Z
      need_proofs:
        merge-index-and-lint-into-acdd-code.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 71/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=5da8a70b48aa0f0a7df6d7145d11068e33c57372;candidate=d65d2e5eddc2a620962e39a87e16646aba901dfe;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1633 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-code/src/lib.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/reader/codemap/facade.rs:927 — new public callable `open_with_overlay`'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/reader/codemap/facade.rs:941 — new public callable `open_with_overlay`'
            - '[edit_pulse.new_file] crates/acdd-code/src/reader/codemap/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/spectrum/lint/hygiene/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/spectrum/mod.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/deltas.rs'' relates to ''tests/acdd/spec_schemas/memory.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/verification_and_git/review_signals.rs'' relates to ''tests/acdd/verification_and_git/quick_fix_reconcile.rs'' (21 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/items.rs'' relates to ''tests/acdd/spec_schemas/memory.rs'' (20 shared commits/callees)'
            execution_digest_salt: index_generation=70e15445093c1372dbbf5876a18168a9246c2807e80fc672cda4528477a1d8ce;live_files_digest=289d3ae38e5552a09f045ef81a7574b008538051d79d1bdc5aabf80dddc01dbe
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `crates/acdd-code/src/` stays `<= 13/15` top-level entries in Wave 0 (`15/15` after Wave 3; `reader/` `<= 11/15`), `store/` carries zero upward imports to `reader/`, `spectrum/`, or `pipeline/`, `lint_contract/` and `spectrum/lint/` enforce `#![forbid(unsafe_code)]`, Cargo `feature = "lint"` is retired inside standalone `acdd-code` (deleting 175 `#[cfg]` gates, `lint_config.rs` stub, and crate-wide `allow(dead_code)` while keeping `lang-*` and `all-languages` feature cells intact), `crates/acdd-code/AGENTS.md` publishes the submodule ownership map while retired `acdd-{index,lint}/AGENTS.md` are deleted, `.acdd/lint/rules.yaml` updates all `acdd-index`/`acdd-lint` paths (including `ARCH-INDEX-DEPS` adding `exclude_paths: ["crates/acdd-code/src/cli/**"]`, `ARCH-TREE-SITTER-CONFINED`, `ARCH-INDEX-SQLITE-CONFINED`, `ARCH-SCOPED-TEMPDIR-SINGLE-OWNER` -> `store/reader/open.rs`, `ARCH-UNSAFE-CONFINED` -> `crates/acdd-code/src/{languages/markup/proto.rs,reader/codemap/**,store/cache.rs}`, and `PERF-TABLE-SINGLE-WRITER-*`), and all 4 `ENGINE_SCHEMA_VERSION` test callers (`disk_index.rs`, `directory_slice.rs`, `scanner_guard_limits.rs`, `coverage_diagnostics.rs`) relocate into `crates/acdd-code/tests/`.'
          verified: []
        review_summary: 'feat(acdd-code): merge acdd-index and acdd-lint into standalone acdd-code crate'
    migrate-remaining-state-bridges-off-acdd-code:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:migrate-remaining-state-bridges-off-acdd-code.deliver
      gate_id: deliver
      worker_id: deliverer-w4d
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 580b63becc92931b0a76dfb5a3234d22d60144d7
      committed_oid: 5bc2e277d9da85d76fc396dc769ded1ee66c362b
      accepted_at: 2026-12-30T12:13:15.453Z
      need_proofs:
        migrate-remaining-state-bridges-off-acdd-code.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 58/200 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=311fb42f8c15e64d7555ab8eae53ae94342c4906;candidate=580b63becc92931b0a76dfb5a3234d22d60144d7;max=200;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (99 warning(s), 192 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.file_growth] crates/acdd-code/src/reader/codemap/facade.rs:1096 — production lines 984 -> 1096 (limit 1000)'
            - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/domain/budget_and_validation.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/domain/code_checks_claims.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/domain/code_checks_seam.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/domain/code_checks_sig.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/domain/code_context.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/spectrum/traversal/impact.rs'' relates to ''crates/acdd-code/src/spectrum/traversal/change_impact.rs'' (18 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/state_bridge/services.rs'' relates to ''src/state_bridge/common.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/items.rs'' relates to ''crates/acdd-core/src/ports/mod.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=ec84261f15e3f62a68a8986ce853e101a25cc3aaa47e0a1179f7a1beea6474b6;live_files_digest=e4d6e35f3236a5ab517a87fcb90df7acc42ab55ed83d40eca2ad7198e7b48a29
      rollup:
        verified_invariants:
          applicable:
          - 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: Strictly 12 of the 18 migrated `src/state_bridge/` files carry zero `acdd_code` imports while strictly 6 thin zero-business-logic compile stubs (`code_domain/common.rs::CodeDomainProvider.lint`, `worktree_scope.rs::index_generation`, `lint_domain/categories.rs::GatedCategories`, `lint_domain/check.rs::write_lint_allow_file`, `lint_domain/common.rs::LintDomainProvider::with_code_db`, `docs_domain/mod.rs::DocsDomainProvider::with_code_db`) remain compiler-pinned for untouched W5 callers (`score_baseline.rs`/`command.rs`/`services.rs`/`overview.rs`) until W5 deletes them atomically; all indexed domain checks/lenses bind live `(base_tree_oid, overlay_generation)` into `execution_digest_salt` and route over live `SubprocessCodeProvider` via closed typed wire DTOs with full `JsonSchema` parity (zero `serde_json::Value` in `code_client` or `cli/provider/**`); and pure-FS `DocsDomainProvider` checks/lenses remain autonomous when `acdd-code` is absent.'
          verified: []
        review_summary: 'Migrate 18 state_bridge files to SubprocessCodeProvider (12 zero-import + 6 inert stubs), add closed domain RPCs, EffectiveAdapterWire, lock-free overlay salt, and #4104/#4169 fixes'
    spectrum-csr-graph-and-architecture-map:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:spectrum-csr-graph-and-architecture-map.deliver
      gate_id: deliver
      worker_id: code001-w4a-deliver-helium
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 80ef589c450e386160e985f050cc835b6d3f67a3
      committed_oid: 1df1596a3702a283b3e958eb05f17c9a4bf147f7
      accepted_at: 2026-12-29T22:09:43.158Z
      need_proofs:
        spectrum-csr-graph-and-architecture-map.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 58/200 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=d7bf8d07ca79aa4049fe0e77c4a0f91d1852724c;candidate=80ef589c450e386160e985f050cc835b6d3f67a3;max=200;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (40 warning(s), 192 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/reader/codemap/facade.rs:662 — new public callable `export_architecture_map`'
            - '[edit_pulse.new_file] crates/acdd-code/src/spectrum/csr.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/csr.rs:33 — new public callable `from_lattice`'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/csr.rs:99 — new public callable `out_neighbors`'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/csr.rs:105 — new public callable `in_neighbors`'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/csr.rs:110 — new public callable `find_node`'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/store/reader/open.rs'' relates to ''crates/acdd-code/src/reader/codemap/facade.rs'' (6 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/tests/core/reader_row_limits.rs'' relates to ''crates/acdd-code/src/reader/codemap/facade.rs'' (6 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/ports/code_client.rs'' relates to ''crates/acdd-code/src/cli/provider.rs'' (6 shared commits/callees)'
            execution_digest_salt: index_generation=5950917ce779f2ebaccf2855b3c58276ab4e5c5753a9a693a963f1c2e7d2c03d;live_files_digest=c37e3a09b27055bbb8a7c7665ef49fd089701a7cccf65ac3e845c7225c32558c
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CODE-FOUR-STAGE-PIPELINE: `spectrum/csr.rs` and `spectrum/map.rs` operate strictly over `&dyn LatticeView` with zero `rusqlite`, zero `petgraph` leaks outside `spectrum/`, strictly deterministic node/SCC/PageRank/GraphML output ordering, and live production callers via `acdd-code query export` (zero `unused_public_api`).'
          verified: []
    split-lint-and-types-monoliths-and-stage-rules:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:split-lint-and-types-monoliths-and-stage-rules.deliver
      gate_id: deliver
      worker_id: code001-w2-deliver-helium
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 8ecef2fb839ea41278688324dbf024101e311f61
      committed_oid: 955c8deaaf34c9a3be82d43727c1a01d1f4a1b43
      accepted_at: 2026-12-29T18:58:01.173Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CODE-FOUR-STAGE-PIPELINE: `.acdd/lint/zones.yaml` and `.acdd/lint/rules-code.yaml` define and enforce the strictly acyclic Optical Crystallography stage/sub-stage DAG (`code_models -> code_semantic -> code_lint_contract -> code_syntax_primitives -> code_language_contracts -> code_ast_helpers -> code_profiles_and_discovery -> code_ast_engine -> code_linker -> code_store -> (code_pipeline || code_spectrum) -> code_reader -> code_cli`) with `0` violations, zero `languages -> linker` or `languages <-> ast` cycles, `acdd_core::spec::frontmatter` as the sole spec parser inside `crates/acdd-code`, and all split modules `<= 650` prod LOC.'
          verified: []
    subprocess-code-provider-and-state-bridges:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:subprocess-code-provider-and-state-bridges.deliver
      gate_id: deliver
      worker_id: code001-w4b-deliver-helium
      claim_revision: 1
      contract_revision: 1
      candidate_tree: cc5516b392246d1f263c1d330dafa8c36ad4e582
      committed_oid: 5692b9c5fcc1e0a61cdc680ba1a0982ad61d1f1c
      accepted_at: 2026-12-29T21:42:14.929Z
      need_proofs:
        subprocess-code-provider-and-state-bridges.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 196/200 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=ab46f7624f8252c327af07905d222824374bc7d8;candidate=cc5516b392246d1f263c1d330dafa8c36ad4e582;max=200;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (202 warning(s), 192 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] src/state_bridge/code_domain/provider.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''src/state_bridge/worktree_db.rs'' relates to ''src/state_bridge/lint_domain/check.rs'' (19 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/state_bridge/code_domain/context.rs'' relates to ''src/state_bridge/code_domain/signature_scope.rs'' (17 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/cli/mod.rs'' relates to ''src/state_bridge/services.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=e2df2a52be98d875ce4ab97031ec5fea9c864fb106cf418a303f3f06b62b0b8b;live_files_digest=6bb8132453b65dde92c89a0cb421890242f0af1323597e63862827c562ead033
      rollup:
        verified_invariants:
          applicable:
          - 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: `DocsDomainProvider` (`paths.*`, `specs.*`, `docs.links`, `docs.specs`, filesystem `docs.invariants`) and `SpecDomainProvider` run in-process without `acdd-code` or `code-map.sqlite`, while all `DomainProvider` indexed checks bind `(base_tree_oid, overlay_generation)` into `execution_digest_salt` and route 100% of business logic through `SubprocessCodeProvider` (`CodeProviderClient`), leaving only the 6 thin transitional CLI/MCP compile-bridge signatures for Task 5 deletion.'
          verified: []
    tree-sitter-025-grammar-fidelity-and-parse-gap:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:tree-sitter-025-grammar-fidelity-and-parse-gap.deliver
      gate_id: deliver
      worker_id: deliverer-w6
      claim_revision: 1
      contract_revision: 6
      candidate_tree: b7f74313b53972e734f06d1f1b4b198eb50c8440
      committed_oid: b13c94b034d71b6353e741e00fbcb2cc62956134
      accepted_at: 2026-12-31T08:03:11.591Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-GRAMMAR-FIDELITY-025: `Authoritative` parse errors stay `syntax.parse` (`error`); `BestEffort` parse gaps emit `syntax.parse_gap` (`warn`) with `errors.end_line`, set a local/1-hop `Poisoned / AnalysisGap` bit on affected symbols and opaque unexpanded macros (never propagated transitively across callers), appear separately in `overview`/`diagnostics`/`impact`/`edit_pulse`/`docs_lint` and host `src/format/`, exclude cleanly from cleanliness score, and keep closed-world rules fail-open inside gap spans.'
          verified: []
        review_summary: 'feat(acdd-code): upgrade to tree-sitter 0.25, bump schema to v23, and add parse_gap with local AnalysisGapIndex'
    type-codemap-reader-and-retire-raw-shims:
      run_id: CODE-001-standalone--20261228230116-1498065-1
      node_cursor: root:type-codemap-reader-and-retire-raw-shims.deliver
      gate_id: deliver
      worker_id: deliverer-4133
      claim_revision: 1
      contract_revision: 7
      candidate_tree: 480652291fca0ab357bf770f9ca6ccaa3170122b
      committed_oid: 4b1c67cbcff22fec761ab90e61e3a40661149fbe
      accepted_at: 2026-12-31T04:11:30.691Z
      need_proofs:
        type-codemap-reader-and-retire-raw-shims.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 23/200 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=e1610777f01c783fa8a64c46b52e87100c3bd3e6;candidate=480652291fca0ab357bf770f9ca6ccaa3170122b;max=200;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (126 warning(s), 192 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.file_growth] crates/acdd-code/src/reader/codemap/facade.rs:1099 — production lines 1096 -> 1099 (limit 1000)'
            - '[edit_pulse.file_growth] src/cli/dispatch_code.rs:1086 — production lines 1061 -> 1086 (limit 1000)'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/reader/codemap/hook_facts.rs:11 — new public callable `hook_path_facts`'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/reader/codemap/hook_facts.rs:20 — new public callable `hook_symbol_matches`'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/analyze/score/model.rs:19 — new public callable `as_str`'
            - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/analyze/score/model.rs:54 — new public callable `as_str`'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/spectrum/lint/runner/mod.rs'' relates to ''crates/acdd-code/src/spectrum/lint/runner/response.rs'' (16 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/src/store/lattice/memory/lint.rs'' relates to ''crates/acdd-code/src/store/lattice/memory/mod.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-code/tests/core/fact_persistence.rs'' relates to ''crates/acdd-code/tests/incremental/scope.rs'' (12 shared commits/callees)'
            execution_digest_salt: index_generation=b64a3b4f7b0b95dc2d7bde60b38f7c036c1cbe2b44200cb1ef829d013416335c;live_files_digest=f294cb94faa0f42fb041abd44e5cfa2196aae17a7bb0433722043ef716801e64
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeMapReader` (`reader/`), `pipeline/`, `spectrum/{analyze,traversal,lint}/`, and `store/{reader,symbols}/` return closed typed `acdd_core::ports::code_client::*View` structs directly (zero `serde_json::Value` envelopes on the `cli/provider/` seam), and all transitional `Raw*` decoder structs in `crates/acdd-code/src/cli/provider/` are deleted.'
          verified: []
        review_summary: 'refactor(acdd-code): type CodeMapReader producers and retire transitional Raw* shims'
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `crates/acdd-code/src/` stays `<= 13/15` top-level entries in Wave 0 (`15/15` after Wave 3; `reader/` `<= 11/15`), `store/` carries zero upward imports to `reader/`, `spectrum/`, or `pipeline/`, `lint_contract/` and `spectrum/lint/` enforce `#![forbid(unsafe_code)]`, Cargo `feature = "lint"` is retired inside standalone `acdd-code` (deleting 175 `#[cfg]` gates, `lint_config.rs` stub, and crate-wide `allow(dead_code)` while keeping `lang-*` and `all-languages` feature cells intact), `crates/acdd-code/AGENTS.md` publishes the submodule ownership map while retired `acdd-{index,lint}/AGENTS.md` are deleted, `.acdd/lint/rules.yaml` updates all `acdd-index`/`acdd-lint` paths (including `ARCH-INDEX-DEPS` adding `exclude_paths: ["crates/acdd-code/src/cli/**"]`, `ARCH-TREE-SITTER-CONFINED`, `ARCH-INDEX-SQLITE-CONFINED`, `ARCH-SCOPED-TEMPDIR-SINGLE-OWNER` -> `store/reader/open.rs`, `ARCH-UNSAFE-CONFINED` -> `crates/acdd-code/src/{languages/markup/proto.rs,reader/codemap/**,store/cache.rs}`, and `PERF-TABLE-SINGLE-WRITER-*`), and all 4 `ENGINE_SCHEMA_VERSION` test callers (`disk_index.rs`, `directory_slice.rs`, `scanner_guard_limits.rs`, `coverage_diagnostics.rs`) relocate into `crates/acdd-code/tests/`.'
      - 'INV-CODE-FOUR-STAGE-PIPELINE: 100% of `rusqlite` inside `crates/acdd-code` is confined to `store/` behind `LatticeView` (`SqliteLattice` + `InMemoryLattice`); `spectrum/` holds zero `rusqlite`, zero raw Tree-sitter, zero `std::fs`, and zero `thread_local!` sidechannels; `reader/eval.rs` and `reader/edit_pulse/` run over `InMemoryLattice` with zero `:memory:` SQLite or `populate_eval_db`; `ARCH-V010-SPECTRUM-NO-SQLITE`, `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM`, `ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS`, `ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE`, `ARCH-V010-LINT-NO-RAW-DB-OPEN`, and `ARCH-V010-LINT-NO-DIRECT-FS` are promoted to `error` at `0` violations.'
      - 'INV-CODE-FOUR-STAGE-PIPELINE: 100% of `rusqlite` inside `crates/acdd-code` is confined to `store/` behind `LatticeView` (`SqliteLattice` + `InMemoryLattice`); `spectrum/` holds zero `rusqlite`, zero raw Tree-sitter, zero `std::fs`, and zero `thread_local!` sidechannels; `reader/eval.rs` and `reader/edit_pulse/` run over `InMemoryLattice` with zero `:memory:` SQLite or `populate_eval_db`; `delta_linked_worktree_overlay` auto-falls back to a local standalone cold build on `manifests_changed || adapter_changed`; and `ARCH-V010-SPECTRUM-NO-SQLITE`, `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM`, `ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS`, `ARCH-V010-LINT-NO-RAW-DB-OPEN`, and `ARCH-V010-LINT-NO-DIRECT-FS` are promoted to `error` at `0` violations.'
      - 'INV-CODE-FOUR-STAGE-PIPELINE: `spectrum/` carries zero `rusqlite` imports and zero raw AST extractor calls across `spectrum/lint/`, `spectrum/analyze/`, and `spectrum/traversal/`; `SourceExtractor` + `AstSourceExtractor` live in `crates/acdd-code/src/ast/` (zero raw extractors in `store/` or `spectrum/`); `store/lattice/sqlite/analyze.rs` serves typed analyze reads and `OwnedSqliteLattice` with zero SQL string tunneling; and `ARCH-V010-SPECTRUM-NO-SQLITE` (`260 -> 0`) plus `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM` (`9 -> 0`) enforce `error`.'
      - 'INV-CODE-FOUR-STAGE-PIPELINE: `reader/eval.rs` and `reader/edit_pulse/` execute over pure-Rust `InMemoryLattice` with zero `:memory:` SQLite, zero `populate_eval_db`, zero `with_text_only_neighbor_annotations`, and zero direct `std::fs` calls (routed through canonical `WorkspaceSourcePort` in `crates/acdd-code/src/store/source.rs`); `ARCH-V010-LINT-NO-DIRECT-FS` enforces `error` at `0` violations.'
      - 'INV-CODE-FOUR-STAGE-PIPELINE: `.acdd/lint/zones.yaml` and `.acdd/lint/rules-code.yaml` define and enforce the strictly acyclic Optical Crystallography stage/sub-stage DAG (`code_models -> code_semantic -> code_lint_contract -> code_syntax_primitives -> code_language_contracts -> code_ast_helpers -> code_profiles_and_discovery -> code_ast_engine -> code_linker -> code_store -> (code_pipeline || code_spectrum) -> code_reader -> code_cli`) with `0` violations, zero `languages -> linker` or `languages <-> ast` cycles, `acdd_core::spec::frontmatter` as the sole spec parser inside `crates/acdd-code`, and all split modules `<= 650` prod LOC.'
      - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `acdd-code` entrypoints under `crates/acdd-code/src/cli/` serve closed typed `CodeRequest`/`CodeResponse` enums (sharing `acdd_core::contracts::facts::AnalyzeMode` with zero `serde_json::Value` RPC bags) over `stdio-oneshot` and `hook-probe` with `CODE_PROVIDER_VERSION_SKEW` checking, return `std::process::ExitCode` with zero `std::process::exit()`, keep `crates/acdd-code/src/` at `15/15` entries, and emit `.acdd/codemap-metrics.json` atomically (`O_NOFOLLOW`) from cold build and delta publication with zero `unused_public_api`.'
      - 'INV-CODE-FOUR-STAGE-PIPELINE: `spectrum/csr.rs` and `spectrum/map.rs` operate strictly over `&dyn LatticeView` with zero `rusqlite`, zero `petgraph` leaks outside `spectrum/`, strictly deterministic node/SCC/PageRank/GraphML output ordering, and live production callers via `acdd-code query export` (zero `unused_public_api`).'
      - 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: `DocsDomainProvider` (`paths.*`, `specs.*`, `docs.links`, `docs.specs`, filesystem `docs.invariants`) and `SpecDomainProvider` run in-process without `acdd-code` or `code-map.sqlite`, while all `DomainProvider` indexed checks bind `(base_tree_oid, overlay_generation)` into `execution_digest_salt` and route 100% of business logic through `SubprocessCodeProvider` (`CodeProviderClient`), leaving only the 6 thin transitional CLI/MCP compile-bridge signatures for Task 5 deletion.'
      - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` carries closed typed wire DTOs (zero `serde_json::Value` RPC bags) for core read/search/docs/lint/edit_pulse/shields/overlay_meta/delta operations over `acdd-code stdio-oneshot` and persistent `acdd-code stdio-serve`, `store/facade/overlay.rs` exposes typed `OverlayMeta`, and fresh-process `delta` initializes `ensure_profile_linker_dispatch()` without panicking.'
      - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` carries closed typed wire DTOs (zero `serde_json::Value` RPC bags) for all graph query, inspect/explain/impact, export_map, full overview, all 10 `AnalyzeMode` payloads, score, and typed `AmbiguousSelector` candidates over `acdd-code stdio-oneshot` and `stdio-serve`.'
      - 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: Strictly 12 of the 18 migrated `src/state_bridge/` files carry zero `acdd_code` imports while strictly 6 thin zero-business-logic compile stubs (`code_domain/common.rs::CodeDomainProvider.lint`, `worktree_scope.rs::index_generation`, `lint_domain/categories.rs::GatedCategories`, `lint_domain/check.rs::write_lint_allow_file`, `lint_domain/common.rs::LintDomainProvider::with_code_db`, `docs_domain/mod.rs::DocsDomainProvider::with_code_db`) remain compiler-pinned for untouched W5 callers (`score_baseline.rs`/`command.rs`/`services.rs`/`overview.rs`) until W5 deletes them atomically; all indexed domain checks/lenses bind live `(base_tree_oid, overlay_generation)` into `execution_digest_salt` and route over live `SubprocessCodeProvider` via closed typed wire DTOs with full `JsonSchema` parity (zero `serde_json::Value` in `code_client` or `cli/provider/**`); and pure-FS `DocsDomainProvider` checks/lenses remain autonomous when `acdd-code` is absent.'
      - 'INV-SLIM-ACDD-ZERO-TREESITTER: `cargo tree -p acdd` contains zero `acdd-code`, `tree-sitter*`, `petgraph`, or code-map `rusqlite` dependencies across normal and dev targets; root `src/` carries zero `acdd_code` imports (`ARCH-V010-HOST-NO-INDEX-COUPLING` = 0); and narrowed `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER` is promoted to `error` at `0` violations.'
      - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeMapReader` (`reader/`), `pipeline/`, `spectrum/{analyze,traversal,lint}/`, and `store/{reader,symbols}/` return closed typed `acdd_core::ports::code_client::*View` structs directly (zero `serde_json::Value` envelopes on the `cli/provider/` seam), and all transitional `Raw*` decoder structs in `crates/acdd-code/src/cli/provider/` are deleted.'
      - 'INV-GRAMMAR-FIDELITY-025: `Authoritative` parse errors stay `syntax.parse` (`error`); `BestEffort` parse gaps emit `syntax.parse_gap` (`warn`) with `errors.end_line`, set a local/1-hop `Poisoned / AnalysisGap` bit on affected symbols and opaque unexpanded macros (never propagated transitively across callers), appear separately in `overview`/`diagnostics`/`impact`/`edit_pulse`/`docs_lint` and host `src/format/`, exclude cleanly from cleanliness score, and keep closed-world rules fail-open inside gap spans.'
      - 'INV-CODE-FOUR-STAGE-PIPELINE: Documentation, verification gates, scripts, and live-corpus manifest reflect the `acdd` + `acdd-code` binary split and `tree-sitter 0.25` `GrammarFidelity` contract with zero stale `acdd-index`/`acdd-lint` references.'
      - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` carries closed typed wire DTOs (zero `serde_json::Value` RPC bags) covering all CLI/MCP/domain code-plane operations over `acdd-code stdio-oneshot` and persistent `acdd-code stdio-serve`, `store/facade/overlay.rs` exposes typed `OverlayMeta`, and fresh-process `delta` initializes `ensure_profile_linker_dispatch()` without panicking.'
      - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `acdd-code` entrypoints under `crates/acdd-code/src/cli/` serve closed typed `CodeRequest`/`CodeResponse` enums (`ARCH-V010-NO-VALUE-IN-CODE-PROVIDER`) over `stdio-oneshot` and `hook-probe` with `CODE_PROVIDER_VERSION_SKEW` checking, emit `.acdd/codemap-metrics.json` atomically (`O_NOFOLLOW`), and compute deterministic `spectrum/map.rs` graph projections over `CsrGraph` with zero `unused_public_api`.'
      verified: []
    decisions:
    - |-
      CODE-001 Architectural Blueprint Decision:
      1. Unified crates/acdd-code (15/15 top-level src/ entries, reader/ <= 11/15) enforces the unidirectional 6-stage Optical Crystallography DAG (models -> semantic -> lint_contract -> scanner/docs/languages -> ast -> linker -> pipeline -> store -> spectrum -> reader -> cli), retires crates/acdd-index and crates/acdd-lint plus Cargo feature=lint inside acdd-code, preserves lang-*/all-languages feature cells, and authors crates/acdd-code/AGENTS.md (deleting retired index/lint crate routers) in Wave 0 / Task 1 so every subsequent builder and arch_review receives the live submodule ownership map.
      2. Wave 1 disjointness (parallel STATE-001, CAS-001, SEC-001): crates/acdd-core/src/{errors.rs,fs/,git/,platform/,path_policy.rs} and response.rs::pack_knapsack_indices remain untouched. SchemaVersionRegistry (crates/acdd-core/src/config/versions.rs) surfaces typed SchemaVersionSkew mapped onto existing ErrorCode::WorkflowSchemaInvalid with diagnostic code SCHEMA_VERSION_SKEW; RPC, missing-binary, and ambiguity boundaries use existing ErrorCode::{CodeProviderVersionSkew, SiblingBinaryMissing, AmbiguousSelector}.
      3. Task 4 -> Task 5 root-crate compile-clean transition: because src/state_bridge/, src/engine/, src/cli/, and src/mcp/ compile inside one root acdd crate prior to Task 5 dropping acdd-code from Cargo.toml, Task 4 migrates 100% of DomainProviders (CodeDomainProvider, LintDomainProvider, BudgetSpansProvider, DocsDomainProvider), SubprocessCodeProvider, spec_collection, specs_digest, worktree_scope, common, and engine/init onto CodeProviderClient + typed DTOs, and adds CodeProviderClient-backed entrypoints on WorkspaceServices, worktree_db, overview, code_domain/command, score_baseline, and engine/guide; the 6 narrow host-internal signatures still invoked by Task 5 unmigrated CLI/MCP callers (WorkspaceServices::{new,lint,open_or_rebuild_codemap,open_strict_readonly_codemap,active_node_context}, worktree_db::open_strict_readonly_code_snapshot, CodeCommand/CodeLint, run_score_with_baseline_typed, overview::overview, engine::guide::run_with_adapter*) remain compile-clean across Task 4 and are retired atomically in Task 5 via a narrow pre-authorized extend-scope on those 6 files (plus src/state_bridge/mod.rs if re-export changes) in the same commit that removes acdd-code and dev tree-sitter/rusqlite from root Cargo.toml.
      4. Audit ledger closure: every active CODE-001 finding maps to a task — AUD-001-06 (Task 1), AUD-001-02/04/05/08/12 (Task 2), AUD-004-06 (Tasks 1/2/3), AUD-004-05 (Tasks 4/5), plus CODE-001 sub-remediations of AUD-001-13 and AUD-005-07 (Task 1). Planned AUD-005-08 remains assigned to CORE-010 backlog; AUD-005-06 install.sh codesigning stays outside task scopes (benchmark binaries ad-hoc codesigned on macOS in Task 5).
      5. Quantified ARCH-V010 baseline -> target burn-down: SPECTRUM-NO-SQLITE 421->0 (error T2), NO-RAW-PARSER-IN-SPECTRUM 11->0 (error T2), CODE-NO-THREAD-LOCAL-SIDECHANNELS 3->0 (error T2), CODE-NO-CRATE-ALLOW-DEAD-CODE 1->0 (error T2), LINT-NO-RAW-DB-OPEN 1->0 (error T2), LINT-NO-DIRECT-FS 2->0 (error T2), LINT-NO-RAW-NODE-STRINGS 3->0 (T2), CODE-NO-AD-HOC-GLOB-MATCHES 6->0 (T2), NO-VALUE-IN-CODE-PROVIDER 75->0 (error T5), HOST-NO-INDEX-COUPLING 181->0 (T5), CORE-NO-LEGACY-CONFIG-OR-IDS 1->0 (T1), CORE-NO-VALUE-ADAPTER-CODEC 1->0 (T1).
    - |-
      CODE-001 Architectural Blueprint Repair (Revision 2, superseding #3788 and addressing #3794 F1-F6; synced spec commit 70cf4be52, 9 tasks / 8 waves, 100% Wave-1 disjoint from STATE-001/CAS-001/SEC-001):
      - F1 (Task 1 / W0): Move CodeMapReader + its 5 facade impls + overlay reader-openers into reader/codemap/ while store/facade/overlay.rs exposes store-level handles; hoist overview and lint-zone search enrichment out of store/ into reader/; move test_discovery.rs to spectrum/traversal/; inject WorkspaceConfig into store/source.rs breaking store->pipeline (0 store upward edges). Add crates/acdd-code/build_{manifests,vocabularies}.rs and scripts/test-macos-ssh.sh to owners: & Task 1 scope:. Unify naming on PersistedAdapterSnapshot.
      - F2 & F6.1 (Split Task 2 -> 2a W1 + 2b W2): Task 2a (introduce-lattice-view-and-decouple-spectrum, 460 LOC) adds store::LatticeView (SqliteLattice + InMemoryLattice), adds models/ to fold ast/visitor/special_case.rs into Atom facts, retires all 3 thread-locals (ACTIVE_LINT_CACHE, LAST_EXPIRED_BUDGET, store/symbols/preview.rs::LINE_FTS), wraps sqlite3_trace_v2 in RAII Drop, chunks IN clauses <= 900, precompiles globs, and promotes all 6 owned ARCH-V010-* rules to error at 0 violations. Task 2b (split-lint-and-types-monoliths-and-stage-rules, 460 LOC) splits spectrum/lint/mod.rs and languages/types/mod.rs <= 650 prod LOC, adds languages/markup/proto.rs // SAFETY:, hardens lint_contract/, breaks languages->linker (moving languages/profile/*, languages/import_context.rs, languages/markup/html/linker.rs into linker/), decouples ast/scope_analysis.rs onto Box<dyn ScopeVisitor> and docs/ via injected lookup, and encodes the verified acyclic Optical Crystallography zone DAG in .acdd/lint/{zones,rules-code}.yaml (models -> semantic -> lint_contract -> syntax_primitives[ast/{syntax,walk,scope_analysis}] -> language_contracts[languages/types] -> ast_helpers[ast/{bindings,declarations,fingerprints,mutation,places,relations,string_literal}] -> profiles_and_discovery[languages minus types, docs, scanner] -> ast_engine[ast/{mod,parse,route_includes,search,visitor}] -> linker -> store -> (pipeline || spectrum) -> reader -> cli) at 0 violations.
      - F3 & F6.1 (Split Task 3 -> 3a W3 + 3b W4): Task 3a (code-provider-protocol-cli-and-metrics, 460 LOC) moves AnalyzeMode into acdd-core/src/contracts/facts.rs (with spectrum/analyze/mod.rs in scope), adds clap + [[bin]] acdd-code to crates/acdd-code/Cargo.toml + Cargo.lock, defines closed typed CodeRequest/CodeResponse/CodeHandshake in ports/code_client.rs + exposes ports::capabilities, and wires atomic O_NOFOLLOW .acdd/codemap-metrics.json into pipeline/{cold,delta_persist}.rs + store/writer/mod.rs. Task 3b (spectrum-csr-graph-and-architecture-map, 420 LOC) adds CsrGraph, spectrum/map.rs projections, and acdd-code query export JSON/GraphML in Wave 4 concurrently and 100% disjointly with Task 4.
      - F4 (Tasks 4 W4 & 5 W5): Add src/state_bridge/mod.rs to owners: (zero Wave 1 sibling overlap). Task 4 spec AC-2 explicitly retains strictly the 6 thin transitional CLI/MCP compile-bridge signatures while migrating 100% of DomainProviders, SubprocessCodeProvider (src/state_bridge/code_domain/provider.rs), and engine/ business logic. Task 5 static scope: explicitly includes all 7 cleanup files (zero pre-planned extend-scope) and narrows ARCH-V010-NO-VALUE-IN-CODE-PROVIDER from.paths strictly to the CodeProviderClient RPC boundary (code_client.rs, cli/provider/**, code_domain/provider.rs) before promoting to error at 0 violations.
      - F5 (Task 6 W6, 480 LOC): Admits all missing producer/consumer paths for integer ENGINE_SCHEMA_VERSION, tree-sitter 0.25 (+ vendor/proto, build.rs, ast/visitor/, languages/** incl. routes/bindings.rs & manifests/toml_manifest.rs), errors.end_line (models/types.rs, pipeline/{delta,shared,cold_extraction}.rs, store/), and parse_gap separation across reader/{codemap/,diagnostics.rs,edit_pulse/}, spectrum/{lint/{syntax,hygiene,design_depth,docs},analyze,traversal/impact.rs}, ports/code_client.rs, cli/, state_bridge/{code_domain/,overview.rs}, and src/format/.
      - F6.2 (Task 7 W7, 300 LOC): Adds scripts/verify-live-corpus.sh to owners: & Task 7 scope: (retiring hardcoded PF-012 milestone default and checking sibling acdd-code binary).
    - |-
      CODE-001 W0 Supervisor Ruling (task:merge-index-and-lint-into-acdd-code — 13 lint.lint errors -> 0):

      1. Pre-existing relocated acdd-index items (2):
         - duplicates.reuse_hint (crates/acdd-code/src/languages/dependency_registry/language_context.rs:170 distinct_manifest_values vs spectrum/lint/types/mod.rs:93 collect_public_surface_roots): FIX IN CODE. Unrelated Stage-2 vs Stage-5 helpers (cross-stage reuse forbidden by Optical Crystallography DAG); allow.yaml would incur SuppressedLegacy (caller=None on builtins) score debt and stale_allow risk. Replace the O(n^2) Vec::contains loop in distinct_manifest_values with an order-preserving O(n) HashSet<&str> dedup (.filter(|v| seen.insert(v.as_str())).cloned().collect()) — bit-identical order, faster, 0 allow debt.
         - PERF-L2-HOTPATH-NO-REGEX-NEW-QUALIFIED (crates/acdd-code/src/reader/search.rs:73 SearchMatcher::new): DOCUMENTED ALLOW ENTRY in .acdd/lint/allow.yaml. Root cause: docs/architecture/indexing.md:255 still holds exclude_paths: ["crates/acdd-index/src/reader/search.rs"], and docs/architecture/indexing.md is reserved by pending Wave 7 task build-scripts-docs-and-live-corpus-baseline-gate (TASK_SCOPE_CONFLICT blocks extend-scope). Add a documented entry (rule_id: PERF-L2-HOTPATH-NO-REGEX-NEW-QUALIFIED, path: crates/acdd-code/src/reader/search.rs, caller: SearchMatcher::new, explicit reason; SuppressedDocumented = 0.0 score penalty). Wave 7 updates docs/architecture/indexing.md acdd-rule paths; reconcile removes this transitional allow entry before run_tests.

      2. Cross-wave crates/acdd-core/src/config/{epoch,versions}.rs items (11):
         Governance basis: AGENTS.md forbids temporary exclusion lists and requires every new inherent struct method/constructor to have a live non-test production caller in the same task; code.yaml forbids mechanical/early wiring; outgoing_seams (deferred_public_seams) neither parses `{versions.rs,epoch.rs}` brace syntax nor suppresses dead_tails.unreachable; allow.yaml on dead_tails.* would force SuppressedLegacy score penalties.
         - versions.rs (6 errors -> fix + clean W3 split, keep SchemaVersionRegistry + SchemaVersionSkew live in W0):
           a. LINT_ALLOW_SCHEMA_VERSION (:59): WIRE LIVE CALLER IN W0 — replace hardcoded `const VERSION: u32 = 1;` in crates/acdd-code/src/lint_contract/allow.rs:141 with `acdd_core::config::versions::SchemaVersionRegistry::LINT_ALLOW_SCHEMA_VERSION` (INV-SINGLE-OWNER + AUD-004-06; permitted by INV-LINT-CONTRACT-CRATE lint->core).
           b. ENGINE_SCHEMA_VERSION (:57): DELETE DUPLICATE — acdd_core::config::constants::ENGINE_SCHEMA_VERSION is sole owner (INV-SINGLE-OWNER); keeping `&str` copy in versions.rs would also break Wave 6 compilation when Task 6 promotes constants.rs::ENGINE_SCHEMA_VERSION to integer without versions.rs in scope.
           c. SCHEMA_VERSION_SKEW_DIAG_CODE (:6) & ADAPTER_SCHEMA_VERSION (:51): NARROW VISIBILITY to private `const` inside versions.rs (consumed internally by SchemaVersionSkew::{into_acdd_error,Display}, validate_adapter_version, and versions::tests; preserves external `"SCHEMA_VERSION_SKEW"` error contract with 0 unused_public_api and 0 over_wide_visibility).
           d. CODE_PROVIDER_PROTOCOL_VERSION (:53) & CODEMAP_METRICS_SCHEMA_VERSION (:55): DEFER TO WAVE 3 (code-provider-protocol-cli-and-metrics) where ports/code_client.rs and store/metrics.rs introduce their first live production callers.
         - epoch.rs (5 errors: ConfigEpoch unused_public_api, compute/collect_files_sorted/hash_entry unreachable, perf.no_io_in_loop): DEFER TO WAVE 3 (code-provider-protocol-cli-and-metrics). Remove crates/acdd-core/src/config/epoch.rs and `pub mod epoch;` in config/mod.rs from W0. Zero W0/W1/W2 tasks consume ConfigEpoch (and wiring into Adapter.digest or compute_lint_digest would violate Merkle/lint-freshness contracts). Wave 3 is the first live production caller (binding ConfigEpoch::compute into .acdd/codemap-metrics.json in store/metrics.rs) and completes inside CODE-001 before STATE-002 (AUD-005-07 preserved).

      3. Downstream handoffs (Coordinator + Wave 3 + Wave 7 + reconcile):
         - Before claiming Wave 3 (code-provider-protocol-cli-and-metrics): Coordinator adds `crates/acdd-core/src/config/mod.rs`, `crates/acdd-core/src/config/epoch.rs`, `crates/acdd-core/src/config/versions.rs`, and `.acdd/lint/allow.yaml` (all already in CODE-001 owners: and disjoint from all other open tasks; W6 touches only constants.rs) to Wave 3 static scope via spec update + `acdd sync`. Wave 3 lands ConfigEpoch (with live store/metrics.rs caller + documented perf.no_io_in_loop allow entry caller=ConfigEpoch::compute mirroring compute_docs_digest/hash_scoped_lint_sources) and CODE_PROVIDER_PROTOCOL_VERSION/CODEMAP_METRICS_SCHEMA_VERSION.
         - Wave 7 + reconcile: Wave 7 updates stale crates/acdd-index paths in docs/architecture/indexing.md (and companion acdd-rule docs); reconcile removes the transitional PERF-L2-HOTPATH-NO-REGEX-NEW-QUALIFIED allow.yaml entry before run_tests.
    - |-
      CODE-001 W0 Supervisor Ruling (task:merge-index-and-lint-into-acdd-code, rev 3 — binding resolution for #3923 R1, R2b, R2e):

      1. R1 (`crates/acdd-code/tests/`) — RELOCATE PURE CODE-PLANE SUITES + 3 MERKLE MODULES + ALL 4 `ENGINE_SCHEMA_VERSION` CALLERS IN W0; DEFER ONLY `acdd::` / `CARGO_BIN_EXE_acdd`-COUPLED HOST TESTS TO WAVE 5 (deferral to Wave 6 or Wave 7 is REJECTED):
         - Basis: Wave 5 (`cli-mcp-hooks-delegation-and-zero-treesitter-fence`) drops `acdd-code`, `rusqlite`, and `tree-sitter` from root `Cargo.toml` (`INV-SLIM-ACDD-ZERO-TREESITTER`) BEFORE Wave 6/7 run; Wave 6 (`tree-sitter-025-grammar-fidelity-and-parse-gap`) promotes `ENGINE_SCHEMA_VERSION` to integer with ONLY `crates/acdd-code/tests/` (not root `tests/`) in scope; W0 is the only task whose static scope covers both `tests/` and `crates/acdd-code/tests/`.
         - Zero-duplication `tests/common/` solution: Only `tests/common/{cli.rs,mcp_client.rs,mcp_harness.rs}` (already `#[cfg(feature = "test-support")]`) import `acdd::`. Move the pure code-plane harness (`workspace.rs`, `assertions.rs`, `sqlite.rs`, and the pure code-plane helpers from `tests/common/mod.rs`) into `crates/acdd-code/tests/common/` so `crates/acdd-code` is 100% self-contained. In root `tests/common/mod.rs`, keep `cli`/`mcp_client`/`mcp_harness`/`kill_and_reap`/`child_pid` and add a transitional W0-W4 re-export (`#[path = "../../crates/acdd-code/tests/common/mod.rs"] mod code_common; pub use code_common::*;`) — zero duplicated lines, zero clones, zero edits to the 73 callers in root `tests/{acdd,mcp}`.
         - `[dev-dependencies]`: `crates/acdd-code/Cargo.toml` already includes all crates needed by the pure code-plane suites (`acdd-core`, `rusqlite`, `tree-sitter`, `serde*`, `toml`, `sha2`, `hex`, `anyhow`, `regex`, `pulldown-cmark`, `libc`) plus `lang-*`/`all-languages`/`test-support` features; no new `[dev-dependencies]` are required (add `tempfile` only if a relocated pure test fails to compile).
         - Mandatory W0 relocations (matching `.acdd/workflows/default.yaml:83-90` target names verbatim):
           a. `crates/acdd-code/tests/common/` (canonical code-plane harness, transitionally re-exported from root `tests/common/mod.rs`).
           b. `crates/acdd-code/tests/commitment_integrity.rs`: `git mv` the 3 Merkle modules (`cold_sealing.rs`, `disk_index.rs` [`ENGINE_SCHEMA_VERSION` #1], `parallel_sealing.rs`) from `tests/commitment_integrity/`. Root `tests/commitment_integrity.rs` retains `spec_boundaries.rs`, `state_boundaries.rs`, and the root workspace hygiene test.
           c. `crates/acdd-code/tests/linker.rs`: `git mv` `tests/linker.rs`, `tests/linker/`, and `tests/receivers/` (0 `acdd::`, 0 `CARGO_BIN_EXE_acdd`, 0 `CARGO_MANIFEST_DIR`).
           d. `crates/acdd-code/tests/languages.rs`: `git mv` `tests/languages.rs`, `tests/languages/`, and `tests/framework_manifests/`. Update the 3 `CARGO_MANIFEST_DIR` paths (`framework_manifests/activation.rs:280,596` -> `Path::new(env!("CARGO_MANIFEST_DIR")).join("src/languages/manifests")`; `languages/rust/factory_receivers.rs:209` -> workspace root `.parent().unwrap().parent().unwrap()`). Move ONLY the single `env!("CARGO_BIN_EXE_acdd")` CLI-CWD test `explicit_root_is_independent_of_process_cwd` (`languages/rust/workspace_factories.rs:389-455`) verbatim (preserving exact fn name + assertions so `syntax.weakened_assertion` tracks it via `moved_scopes`) into root `tests/core/`.
           e. `crates/acdd-code/tests/core.rs`: `git mv` all 7 modules of `tests/incremental/` (incl. `directory_slice.rs` [`ENGINE_SCHEMA_VERSION` #2]) -> `crates/acdd-code/tests/incremental/`, and `git mv` the 15 pure code-plane modules of `tests/core/` (incl. `scanner_guard_limits.rs` [#3], `coverage_diagnostics.rs` [#4], `arch_lint.rs` + `arch_lint/` [updating `CARGO_MANIFEST_DIR` -> workspace root at `registry_and_examples.rs:492` & `primitives_and_hygiene.rs:505,1502`], `ast_contracts`, `build_query_roundtrip`, `compact_schema`, `config_adapters`, `delta_rollback`, `edge_aggregation`, `fact_persistence`, `file_locks`, `file_roles`, `reader_row_limits`, `storage_batches/catalog_semantics`, `typed_signals`, plus `LintQuery`) -> `crates/acdd-code/tests/core/`.
           f. Restore `.acdd/workflows/default.yaml:15-16` back to `--package acdd-code --test languages --test linker --features test-support {test_filter}`, and ensure `scripts/check-full-repo.sh` and `scripts/test-macos-ssh.sh` cover `crates/acdd-code/tests/`.
           g. Watchpoint: if `acdd lint` reports `syntax.test_without_production_path` solely because `.acdd/lint/settings.yaml:65` (`harness_roots: ["tests/common"]`) omits `crates/acdd-code/tests/common`, report it immediately to Coordinator for narrow `.acdd/lint/settings.yaml` extend-scope (or Wave 1/reconcile cleanup if non-firing).
         - Explicitly deferred ONLY to Wave 5 (`cli-mcp-hooks-delegation-and-zero-treesitter-fence`) — genuinely `acdd::`/`CARGO_BIN_EXE_acdd`-coupled modules that cannot compile inside `crates/acdd-code` until Wave 3 adds `[[bin]] acdd-code` and Wave 5 drops `acdd-code` from root `Cargo.toml`:
           - `tests/query_context.rs` + `tests/query_context/` (10 files import `acdd::format::*`, `acdd::mcp::server::Server`, or `common::{cli,mcp_harness}`): Wave 5 relocates pure code-plane modules (`ast_search`, `lint_guards`, `live_edit_pulse/*`, `selector_ergonomics`, `analyze_score_matrix`, `ranking`) to `crates/acdd-code/tests/query_context.rs` and migrates the host formatter/MCP tests onto `CodeProviderClient`/CLI/MCP.
           - Root `tests/core.rs` host-coupled & `CARGO_BIN_EXE_acdd` remainder (`adapters/*`, `database_guard`, `docs_check`, `debug_logging`, `storage_batches/storage_persistence`, `reload_executable`, `telemetry_spans`, `explicit_root_is_independent_of_process_cwd`, plus `acdd_core`/packaging modules `fs_confinement`, `git_worktrees`, `markdown_structure`, `platform_memory`, `release_packaging`).
           - Retiring the transitional `#[path = "../../crates/acdd-code/tests/common/mod.rs"]` bridge in root `tests/common/mod.rs`.
         - Coordinator handoff before Wave 5 claim: add `tests/common/`, `tests/core.rs`, `tests/core/`, `tests/query_context.rs`, `tests/query_context/`, and `crates/acdd-code/tests/` to Wave 5 static scope via spec update + `acdd sync` (all already in CODE-001 `owners:` and disjoint from Waves 1-4).

      2. R2b (`_cache_dir` retirement) — FIX IN W0 (MANDATORY, DO NOT DEFER):
         - Basis: Explicit W0 contract requirement; W0 is the ONLY task whose static scope covers `crates/acdd-code/src/pipeline/{mod,cold,delta}.rs`, `src/`, and `tests/` together (Wave 6 owns only `pipeline/delta.rs`, not `pipeline/{mod,cold}.rs`, `src/state_bridge/services.rs`, or root `tests/`). Removing dead parameters is strictly negative net LOC.
         - Required edits in W0:
           a. Remove `_cache_dir` / `cache_dir` from all 6 `crates/acdd-code/src/pipeline/` signatures: `pipeline/mod.rs` (`CodeMapStore::{build,delta}`), `pipeline/cold.rs` (`build_with_selection_and_guard`), and `pipeline/delta.rs` (`delta_with_selection`, `delta_with_selection_and_guard`, `delta_with_test_hooks`).
           b. Remove `_cache_dir` / `cache_dir` from `src/state_bridge/services.rs` (`open_fresh_codemap`, `open_or_rebuild_codemap`), `src/state_bridge/worktree_db.rs` (`apply_worktree_delta_with_guard`), and `src/state_bridge/lint_domain/check.rs` (`rebuild_index`, `ensure_fresh_worktree_index`).
           c. Update all callers in `src/cli/{dispatch_code,lint,score}.rs`, `src/mcp/server/admission.rs`, and `tests/` + `crates/acdd-code/tests/` (~34 mechanical arg removals).
           d. Keep `tests/mcp/cache_isolation.rs` test names and assertions intact (and keep `Server::with_cache_dir` / `CliCtx::cache_dir` untouched until Wave 5 MCP migration so zero test assertions weaken). Zero `_cache_dir` params may remain in `crates/acdd-code/src/pipeline/**` or `src/state_bridge/**`.

      3. R2e (7+1 control repo 17-domain Merkle `output_root` parity) — RUN AND RECORD IN W0 (MANDATORY, DO NOT DEFER TO WAVE 7):
         - Basis: Wave 6 intentionally upgrades `tree-sitter 0.22 -> 0.25`, promotes `ENGINE_SCHEMA_VERSION`, and changes parse diagnostics/errors, which legitimately changes `output_root` before Wave 7 runs. Wave 0 is the ONLY pre-0.25 point where pure-relocation Merkle parity against the pre-merge engine can be proven and catch relocation regressions. Wave 7's gate (`verify-live-corpus.sh` post-0.25 baseline) is a separate check.
         - All 8/8 (7+1) control repos are locally available on this host: the 7 repos at `scripts/live-corpus/manifest.json` default paths (`contextunity`, `grid-view-spec`, `contextunity-ext-commerce`, `traverse-pim`, `mempalace`, `omarchy`, `contextunity-acdd`) PLUS the 8th repo `contextunity-erp` @ pinned commit `4a4ebc3c24dbb1c8c2a5741ab083da2f68aef3d1` verified present at `~/ContextUnity/contextunity-ext-erp`.
         - Required W0 verification & recording:
           a. Build the W0 release binary (`cargo build --release --bin acdd` inside W0 worktree) and compare against pre-merge `/home/oleksii/.local/bin/acdd`.
           b. Export all 7 pinned commits via `git archive` (using `~/ContextUnity/contextunity-ext-erp` for `contextunity-erp`, preserving `layout_rel` + `archive_also` for `linked_workspaces`) plus `contextunity-acdd` at W0 baseline commit (`70cf4be52`) into a scoped temp dir (enforcing `BEFORE == AFTER` `/tmp` cleanup).
           c. Run `acdd build --format json --output <db>` with BOTH binaries on each snapshot and compare `output_root` (and if any repo differs, compare all 17 domain roots via `SELECT domain, CASE WHEN typeof(digest)='blob' THEN lower(hex(digest)) ELSE digest END FROM domain_commitments WHERE owner_id=0 ORDER BY domain`).
           d. All code/symbol/edge/file/ast/lint domains must match bit-for-bit across all 8 repos. If any repo differs SOLELY in a doc-link/framework domain due to an explicit W0 contract fix (R2c `markdown_slug` preserving `_` in doc anchors, or R2a loading `frameworks_dirs`), verify row-level attribution proving zero unintended drift and post the complete 8-repo `pre_merge_output_root` vs `w0_output_root` table + domain attribution as a blackboard `notes` message on `task:merge-index-and-lint-into-acdd-code` for `impl_review` round 3. If any unintended domain differs, fix the defect in W0 before submitting.
    - 'CODE-001 W0 Supervisor Ruling (scope amendment — R2c markdown_slug single-owner exposure): APPROVED adding `crates/acdd-core/src/markdown.rs` to `CODE-001` `owners:` and `task:merge-index-and-lint-into-acdd-code` `scope:` (do NOT revert R2c). Verified: (1) the W0 diff in `crates/acdd-core/src/markdown.rs` is strictly a 1-line visibility widening (`fn slug` -> `pub fn slug` + doc comment) consumed live by `crates/acdd-code/src/docs/mod.rs::markdown_slug`, closing #3923 R2c and `INV-SINGLE-OWNER` with zero unused_public_api; (2) zero other Wave 1 specs or worktrees (`STATE-001`, `CAS-001`, `SEC-001`) own or touch `crates/acdd-core/src/markdown.rs`, preserving 100% Wave 1 disjointness. Spec updated in run worktree and synced into active run `CODE-001-standalone--20261228230116-1498065-1`.'
    - |-
      CODE-001 W0 Supervisor Ruling (diagnosis & binding fix for `acdd verify` 60s `WorkspaceScan` timeout + 2 R1-exposed linker defects):

      Measured diagnosis against `$WT/.acdd/code-map.sqlite` (1,764 files, 1,054 diff entries: 486 `R100` exact renames + 424 `RM` + 133 `M`):
      - Without `--base`, `acdd lint --categories all` completes in **9.68s** (`cycles` 0.26s, `docs` 2.56s, `duplicates` 3.07s, `dead_tails` 3.85s).
      - With `--base 70cf4be52` (what `acdd verify` `lint.lint` executes), **`Revisions::load`** takes **17.0s** in `Family::Integrity` (`syntax.weakened_assertion` + `syntax.suppression_growth`) and **17.7s AGAIN** in `Family::ExtractedStateCarrier` (`arch.design_depth.extracted_state_carrier`), pushing `syntax --base` >35s and `arch --base` to 32.5s -> **~67s > 60s `QueryBudgetClass::WorkspaceScan`**, failing closed with `graph query exceeds 60s budget`.

      Three verified root causes (all inside W0 static scope; ~35-50 net prod LOC total):

      1. **ROOT CAUSE #1 — 60s Timeout (`DependencyRegistry::bundled_framework_rules()` uncached + `Revisions::load` double-parsing 486 pure renames twice)**:
         - `crates/acdd-code/src/languages/dependency_registry/collect.rs:19-24`: `bundled_framework_rules()` has no `OnceLock` and reparses/compiles all ~50 bundled framework TOML/YAML manifests on every call. `crates/acdd-code/src/ast/mod.rs:53` (`extract_typed_with_role`) calls it on every file; `revision_scopes.rs:213` (`scopes_of`) calls `extract_typed` sequentially on ~2,100 baseline+current files TWICE per `acdd verify` (~4,200 redundant manifest compilations on the main thread).
         - **Binding W0 Fix**:
           a. Cache `DependencyRegistry::bundled_framework_rules()` behind a process-wide immutable `static BUNDLED: std::sync::OnceLock<DependencyRegistry>` in `collect.rs` (returning `&'static Self`; update the ~9 internal call sites in `ast/mod.rs`, `ast/parse.rs`, `store/test_scope.rs`, `spectrum/lint/{types/mod.rs,arch/perf_io.rs}`, `spectrum/traversal/{liveness/reachability.rs,dead_tails/mod.rs}`, `pipeline/mod.rs`, `reader/edit_pulse/rules.rs`, and `.clone()` at `collect.rs:135` where owned `Self` is returned).
           b. In `crates/acdd-code/src/spectrum/lint/hygiene/revision_scopes.rs` (`Revisions::load`), skip `scopes_of` on both sides when `renamed_from.get(new) == Some(old)` and the baseline blob bytes equal the current source bytes (byte-identical `R100` renames cannot weaken assertions, grow suppressions, or introduce extracted state carriers).
           c. Optional if still >20s after (a)+(b): cache `Revisions` once per lint run on `Cx`/`LintIndexData` so `Family::Integrity` and `Family::ExtractedStateCarrier` share one load instead of parsing the diff twice.

      2. **ROOT CAUSE #2 — R1-Exposed Linker Bug Causing 558 False `dead_tails` Errors (`0` `src/ -> crates/acdd-code/src/` code edges vs `686` pre-merge)**:
         - Relocating `tests/languages/fixtures/three_tier/src/lib.rs` to `crates/acdd-code/tests/languages/fixtures/three_tier/src/lib.rs` placed a second `*/src/lib.rs` with no local `Cargo.toml` under `crates/acdd-code/Cargo.toml`.
         - In `crates/acdd-code/src/linker/rust/forwarding/crate_paths.rs:91-101` (`lookup_workspace_crate`), `rust_package_for_path` resolves BOTH `crates/acdd-code/src/lib.rs` AND `crates/acdd-code/tests/languages/fixtures/three_tier/src/lib.rs` to `(pkg_scope = "crates/acdd-code", lib_name = "acdd_code")`, tripping `if matches.next().is_some() { return WorkspaceCrateMatch::Isolated; }` and dropping all 686 cross-crate edges from `src/` -> `crates/acdd-code/src/`.
         - **Binding W0 Fix**: In `lookup_workspace_crate` (`crate_paths.rs:91-99`), require `candidate_path` to be the package's actual crate root `src/lib.rs` (`candidate_path.strip_suffix("/src/lib.rs").map_or(pkg_scope.is_empty(), |prefix| prefix == pkg_scope)`), so nested `tests/.../fixtures/.../src/lib.rs` files never shadow `<pkg>/src/lib.rs`. Add a focused regression test proving nested fixture `src/lib.rs` does not isolate a workspace crate.

      3. **ROOT CAUSE #3 — R1-Exposed `crate_namespace` Bug (2 false `syntax.test_strength` errors) + 1 test file line-limit overrun**:
         - `crates/acdd-code/src/languages/programming/rust/visibility.rs:129-141` (`crate_namespace`): only splits on `"/src/"` and falls back to `local.split('/').next()` (`"crates"`), breaking `crate::languages::harness::assert_*` resolution inside `crates/acdd-code/tests/` (causing 2 false `syntax.test_strength` errors on `expressions.rs` and `stubs.rs`).
         - **Binding W0 Fix**:
           a. In `visibility.rs:131`, add `else if let Some((prefix, _)) = local.split_once("/tests/") { format!("{}.tests", prefix.replace('/', ".")) }` so member-crate integration tests resolve `crate::` under `<pkg>.tests` just like root `tests/` resolves under `tests`.
           b. Move the newly added R4 guarding test `arch_no_hardcoded_lang_rule_covers_spectrum_and_relocated_readers` from `crates/acdd-code/tests/core/arch_lint/primitives_and_hygiene.rs` (1,528 lines > 1,500 limit, `syntax.test_file_lines_exceeded`) to `crates/acdd-code/tests/core/arch_lint/registry_and_examples.rs`.
           c. Rebuild `$WT/target/release/acdd`, rebuild `$WT/.acdd/code-map.sqlite` (`$WT/target/release/acdd -C "$WT" build`), verify `src/ -> crates/acdd-code/src/` edges are restored and check whether the 2 remaining pre-rebuild errors (`arch.design_depth.pass_through` at `reader/codemap/deferred_tx.rs:44` `ReaderTx::idle` and `duplicates.parallel_helper` at `spectrum/traversal/seam.rs:302` `hydrate_modified_db_targets`) still fire; if so, fix them in code (no temporary allow entries) and re-run `$WT/target/release/acdd verify merge-index-and-lint-into-acdd-code.build --run CODE-001-standalone--20261228230116-1498065-1`.

      Note: Because Fixes #2 and #3 improve linker edge accuracy on relocated crates, re-verify the `contextunity-acdd` row of `#3952` if needed (none of the external control repos change since none had nested fixture `src/lib.rs` under a workspace Cargo crate).
    - |-
      CODE-001 W1 Supervisor Ruling (binding resolution for #4002 — task:introduce-lattice-view-and-decouple-spectrum):

      1. **NO `approved_max_net_loc` rubber-stamp — SPLIT W1 CLEANLY INTO TWO SEQUENTIAL, BUDGET-COMPLIANT SLICES (`W1` -> `W1b` -> `W2`, each `max_net_loc: 460`)**:
         - Verified live footprint: `spectrum/` has 64 `rusqlite` files across 3 subtrees (`traversal/` 17 files / 244 SQL lines; `lint/` 35 files / 147 SQL lines; `analyze/` 12 files / 64 SQL lines), plus `eval.rs` (`populate_eval_db` 216 LOC), `edit_pulse/`, `special_case.rs` (373 LOC), 3 `thread_local!` blocks, 8 raw-parser files, and 125 external test callers in `tests/` (59) + `crates/acdd-code/tests/` (66) calling `acdd_code::spectrum::*` directly with `&rusqlite::Connection`.
         - Verified internal `spectrum/` dependency DAG: `spectrum/traversal/` is the pure leaf (0 imports from `lint/` or `analyze/`); `spectrum/lint/` depends on `spectrum/traversal/` + `spectrum/analyze/file_domains.rs`; `spectrum/analyze/` depends on `spectrum/traversal/` + `spectrum/lint/`.
         - Splitting bottom-up along that exact acyclic seam keeps BOTH tasks inside `max_net_loc: 460`, preserves 100% of W2 preconditions, and eliminates every transitional backdoor and `unused_public_api` risk.

      2. **KEY ARCHITECTURAL SEAM — Zero-breakage `impl LatticeView for rusqlite::Connection` inside `store/lattice/sqlite.rs`**:
         - Define `pub trait LatticeView` + `SqliteLattice<'a>` (with `<= 900` IN-clause chunking) + `impl LatticeView for rusqlite::Connection` inside `crates/acdd-code/src/store/lattice/` (keeps `store/` at 13/15 `wide_directory`, leaves room for Wave 3 `store/metrics.rs`).
         - Because `LatticeView` is a local trait in `acdd-code`, `impl LatticeView for rusqlite::Connection` lives 100% inside `store/` (0 `rusqlite` imports in `spectrum/`, does NOT re-export `rusqlite`/`Connection` from `lib.rs`), and lets all 125 existing `&Connection` callers in `tests/` + `crates/acdd-code/tests/` + `reader/` coerce automatically to `&dyn LatticeView` with ZERO out-of-scope edits!
         - **Anti-bloat rule**: Keep `LatticeView` narrow (~12-18 cohesive table/indexed-lookup primitives over `nodes`, `edges`, `edge_occurrences`, `files`, `doc_sections`, `doc_edges`, `file_roles`, `resolution_coverage`, `errors`, `metadata`, `local_facts`, `node_fingerprints`, plus `<= 900` chunked batch lookups) — do NOT build a 1-to-1 wrapper per SQL site.

      3. **BINDING TECHNICAL RULINGS ON THE TWO `thread_local!` QUESTIONS IN #4002**:
         - **`store/paging.rs` (`ACTIVE_BUDGETS` + `LAST_EXPIRED_BUDGET`)**: Retire the entire `thread_local!` block in W1. Move `ACTIVE_BUDGETS` into a process-scoped `OnceLock<Mutex<HashMap<usize, ActiveBudget>>>` (or into the existing `budget_watchdog()` `Mutex<WatchdogState>` in `store/paging.rs`) keyed by `conn_key`; move `LAST_EXPIRED_BUDGET` out of `thread_local!` (into `WatchdogState` / typed `StoreError` budget tracking read by `codemap_handle.rs:89`) with zero API breakage.
         - **`store/symbols/preview.rs` (`LINE_FTS`)**: Do NOT add `unicode-normalization` to `Cargo.toml`. `rusqlite::Connection` is `Send`; replace `thread_local! { static LINE_FTS: RefCell<Option<Connection>> }` with `static LINE_FTS: OnceLock<Mutex<Option<Connection>>>` using the exact same lazy `:memory:` FTS5 `unicode61 separators '._-/'` table + `DELETE FROM _line` cleanup. This preserves 100% bit-identical diacritic/case-folding parity (`cafe` == `café`, `preview.rs:641`), adds 0 Cargo deps, eliminates `thread_local!`, and is ~0 net LOC.

      4. **EXACT SLICE BOUNDARIES (W1 now; Coordinator adds W1b via spec update + `acdd sync` before W2)**:
         - **Slice 1 — W1 (`introduce-lattice-view-and-decouple-spectrum`, `max_net_loc: 460`, already claimed; all paths already in W1 static scope)**:
           1. Add `crates/acdd-code/src/store/lattice/{mod.rs, sqlite.rs}` (`LatticeView` trait + `SqliteLattice` with `<= 900` IN-clause chunking + `impl LatticeView for rusqlite::Connection`). Do NOT add `InMemoryLattice` in W1 (no live production caller until W1b `eval.rs`/`edit_pulse/`, avoiding `dead_tails.unused_public_api`).
           2. Migrate 100% of `crates/acdd-code/src/spectrum/traversal/` (17 files, 244 SQL lines) + `crates/acdd-code/src/spectrum/analyze/file_domains.rs` (leaf helper used by `lint/syntax/file_lines.rs`) onto `&dyn LatticeView` -> 0 `rusqlite` imports across `spectrum/traversal/**` and `analyze/file_domains.rs`.
           3. Fold `crates/acdd-code/src/ast/visitor/special_case.rs` (-373 LOC) into single-pass `models/facts.rs` Atom extraction (deleting hidden on-demand `tree_sitter::Parser::new()`).
           4. Retire `store/paging.rs` and `store/symbols/preview.rs` `thread_local!` blocks per item 3 above.
           5. Keep Builder's RAII `TraceGuard` Drop + `// SAFETY:` on `sqlite3_trace_v2` in `reader/codemap/facade.rs` (+14 LOC).
           6. Precompile globs via `CompiledGlobSet` in `lint_contract/selector.rs` and `reader/governance.rs`.
           7. Promote `ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE` from `warn` to `error` in `.acdd/lint/rules-v010-migration.yaml` (already 0 violations).
           - Honest estimated net prod LOC: ~+100 to +320 LOC (comfortably <= 460, zero override).

         - **Slice 2 — New Task W1b (`decouple-lint-analyze-and-in-memory-assay`, `max_net_loc: 460`, `depends_on: [introduce-lattice-view-and-decouple-spectrum]`)**:
           - Scope (all already in `CODE-001` `owners:`): `crates/acdd-code/src/store/`, `crates/acdd-code/src/spectrum/`, `crates/acdd-code/src/reader/`, `.acdd/lint/rules-v010-migration.yaml`.
           - Deliverables:
             1. Add `crates/acdd-code/src/store/lattice/memory.rs` (`InMemoryLattice`) + extend `LatticeView`/`SqliteLattice` for remaining lint/analyze queries and pinned worker-lane snapshot handles.
             2. Migrate 100% of `spectrum/lint/` (35 files) and remaining `spectrum/analyze/` (11 files, incl. `worktree_diff.rs`) off `rusqlite` and `open_raw_confined_readonly`.
             3. Migrate `reader/eval.rs` (deleting `populate_eval_db` -216 LOC) and `reader/edit_pulse/` (deleting `:memory:` SQLite & `with_text_only_neighbor_annotations`) onto `InMemoryLattice`.
             4. Retire `ACTIVE_LINT_CACHE` thread-local (`spectrum/lint/mod.rs` -> `SpectrumContext`), inject `WorkspaceSourcePort` (`allow.rs`, `reader/edit_pulse/rules.rs`) and `SourceExtractor` (all remaining `NO-RAW-PARSER-IN-SPECTRUM` hits in `spectrum/` + `store/`), type `IndexedNode.{kind: NodeKind, language: LanguageId}` & `IndexedFile.language` (`LINT-NO-RAW-NODE-STRINGS`), and precompile globs in `lint/types/scope.rs` + `lint/catalog/rules.rs` (`CODE-NO-AD-HOC-GLOB-MATCHES`).
             5. Promote the remaining 5 owned `ARCH-V010-*` rules to `error` at `0` violations (`SPECTRUM-NO-SQLITE`, `NO-RAW-PARSER-IN-SPECTRUM`, `CODE-NO-THREAD-LOCAL-SIDECHANNELS`, `LINT-NO-RAW-DB-OPEN`, `LINT-NO-DIRECT-FS`).
           - Update W2 (`split-lint-and-types-monoliths-and-stage-rules`) `depends_on` to `[decouple-lint-analyze-and-in-memory-assay]`.
           - Honest estimated net prod LOC: ~+100 to +320 LOC (comfortably <= 460, zero override).

      5. **Coordinator Action**: Update `.worktrees/CODE-001-standalone-acdd-code-extraction/docs/specs/code/CODE-001-standalone-acdd-code-extraction-and-linter-unification.md` to split W1 into `introduce-lattice-view-and-decouple-spectrum` (Slice 1) + `decouple-lint-analyze-and-in-memory-assay` (Slice 2, `depends_on: [introduce-lattice-view-and-decouple-spectrum]`) and point W2's `depends_on` at `decouple-lint-analyze-and-in-memory-assay`, then run `acdd sync --run CODE-001-standalone--20261228230116-1498065-1` (do not bump W1 `contract_revision` if avoiding re-claim, or follow standard sync). W1 Builder can proceed immediately with Slice 1 on its existing worktree and `facade.rs` edit.
    - |-
      {
        "approved_max_net_loc": 580,
        "reason": "Empirical audit of W1 live diff (+555 net prod LOC = 1.21x of 460): tracked files are strictly negative (-440 net LOC: +1002/-1442, deleting special_case.rs -373 and inline SQL across 17 spectrum/traversal/ files + analyze/file_domains.rs); untracked store/lattice/{mod,view,sqlite}.rs adds +995 LOC for LatticeView + SqliteLattice (<=900 IN chunking) + impl LatticeView for Connection. Verified zero parallel walker/pass duplicating SinglePassExtractor, ScopeAnalysis, CallableRoles, or Liveness.",
        "rulings": {
          "1_search_matchers_in_tree_dead_code": "DO NOT touch crates/acdd-code/src/ast/search/mod.rs or W2 scope. Fix inside W1's existing scope at crates/acdd-code/src/ast/visitor/mod.rs:613 (`populate_env_reads`): pass the already-parsed `tree: &tree_sitter::Tree` from `SinglePassExtractor::visit` into `populate_env_reads` and call `crate::ast::search::search_matchers_in_tree(&mut active, tree, src, path, ...)` instead of `search_matchers_in_source`. This simultaneously resolves the Clippy dead_code error on ast/search/mod.rs:525 with zero W2 TASK_SCOPE_CONFLICT AND eliminates the hidden second tree_sitter::Parser::new() re-parse inside `populate_env_reads`. Also verify `populate_special_case_facts` (ast/visitor/mod.rs:550-578) does not trip PERF-AST-NO-MANUAL-CURSOR-DESCENT (use `walk_in_order_with_ancestors` or fold into the existing visitor loop).",
          "2_traversal_mod_rs_two_sqlite_hits": "DEFER crates/acdd-code/src/spectrum/traversal/mod.rs:24,51 (`query_with_path_options`) to W1b (`decouple-lint-analyze-and-in-memory-assay`). `query_with_path_options` dispatches Overview/Doctor into `crate::reader::codemap::search::overview_with_options` (an upward spectrum->reader edge) and Inspect/Explain/Sql/Unused into store/symbols & paging — these are Spectrometer (`reader/`) operations, not graph traversals. W1b owns `reader/` + `spectrum/` + `store/` and promotes `ARCH-V010-SPECTRUM-NO-SQLITE` to error, so W1b will hoist `query_with_path_options` into `reader/codemap/` cleanly.",
          "3_budget_and_quality_guardrails": "Approved `approved_max_net_loc: 580` (1.26x of 460) on `task:introduce-lattice-view-and-decouple-spectrum`. Two polish/handoff notes: (a) before submitting W1, address #4004 minor note where `lint_contract/selector.rs` and `reader/governance.rs` construct `CompiledGlobSet::new(...)` inline per match call (precompile/cache outside per-file/per-node loops where feasible); (b) W1b guardrail: `LatticeView::{query_page_str,query_count_str,query_rows_str,query_opaque_page}` (view.rs:140-163) are SQLite-only recursive-CTE traversal paths unused by `eval.rs`/`edit_pulse/` — W1b must NOT tunnel new `spectrum/lint/` or `spectrum/analyze/` SQL strings through them and must keep `InMemoryLattice` pure-Rust without SQL execution."
        }
      }
    - '{"approved_max_net_loc": 680, "reason": "Verified live W1 rev 4 worktree diff (+668 net LOC vs 580 in #4005; 1.45x of base 460 < 2x). Tracked production files are -261 net (+1249/-1510) and untracked store/lattice/{mod,view,sqlite}.rs is +1028 lines (incl. unit tests). The +88 LOC delta over #4005 comes strictly from independent impl_review (#4007/#4009) remediation and guarding tests: (1) SQLite-filtered blob loads in store/lattice/sqlite.rs (+32 lines, #4009 F1); (2) may_contain_special_case_hits prefilter delegating to source_may_decode_literal + extract_typed and fail-closed SpecialCaseFacts::mark_incomplete in production_paths.rs (+77 net) and models/facts.rs (+27 lines, #4009 F2/F3); (3) BudgetScope deadline enforcement in cycles.rs/test_discovery.rs (#4009 F4); (4) verified_calls_covered_cte + governing_invariants deduplication (#4009 F6); and (5) #[cfg(test)] regression tests (14-hop CAST depth bound in traversal/mod.rs #4009 F5, ThreadId expiry isolation in paging.rs, FTS5 separators in preview.rs, TraceGuard unwind in facade.rs). Verified zero parallel walker/pass duplicating SinglePassExtractor, ScopeAnalysis, CallableRoles, or Liveness; duplicates=0, dead_tails=0, lint errors=0."}'
    - |-
      CODE-001 W1 Rearchitect Decision (remediating #4014 impl_review round 3 architectural_drift; preserves #4003/#4005/#4012 Slice 1 boundaries):

      1. F1 & F4 — Single-pass literal collection, terminal-literal parity, and per-path SpecialCaseFacts reuse (`crates/acdd-code/src/ast/visitor/mod.rs`, `crates/acdd-code/src/spectrum/lint/hygiene/production_paths.rs`):
         - Fold special-case literal collection directly into `SinglePassExtractor::visit`'s existing `walk_in_order_with_ancestors` loop and delete the second whole-tree walk in `populate_special_case_facts`.
         - Restore terminal-literal semantics on `StringRole::Literal | StringRole::Concat` via a `terminal_literal_root: Option<usize>` guard (set on entering when `None`, skip descendants while `Some(_)`, clear on exiting `root_id`) so Python `concatenated_string` fragments (`"needle" "suffix"`) are never emitted as standalone literals.
         - Cache `SpecialCaseFacts` per path across `scan_production_file` and `collect_exemptions` so each admitted production file is extracted once across both phases; keep literal and env-anchor prefilters before extraction so prefilter misses perform zero extraction.
         - Verification seam: add Python adjacent-string negative/positive exemption matrix rows and prove 1 extraction per admitted path across both phases and 0 extractions on a prefilter miss.

      2. F2 — Single governing-invariant projection below `spectrum` (`crates/acdd-code/src/store/lattice/`, `crates/acdd-code/src/reader/governance.rs`, `crates/acdd-code/src/spectrum/traversal/impact.rs`):
         - Collapse `governing_invariants_for_cte` and `governing_invariants_on` into one parameterized governing-invariant projection (parameterizing target selection [node hash vs scope paths], direct row cap, and `exclude_direct_from_transitive`).
         - Place the lattice query owner below `spectrum` (in `store/lattice/`, operating over `LatticeView`) so both `spectrum/traversal/impact.rs` and `reader/governance.rs` call downward, eliminating the upward `spectrum -> reader` edge and duplicate SQL/envelope assembly.
         - Verification seam: prove both symbol and scope governing-invariant policies (distinct caps and direct-exclusion behavior).

      3. F3 — Operation-scoped budget expiry (`crates/acdd-code/src/store/paging.rs`, `crates/acdd-code/src/store/facade/codemap_handle.rs`):
         - Delete the process-global `ThreadId`-keyed `BudgetRegistry.last_expired` map and `take_last_expired_budget()`.
         - Classify `rusqlite::ErrorCode::OperationInterrupted` directly at the `QueryBudget` / operation boundary while the guard is live (using the guard's own deadline, duration, and class to return typed `IndexError::OperationInterrupted`), so expiry state is strictly operation/connection-scoped and reclaimed on drop with zero cross-connection bleed on the same thread and zero leak when short-lived worker threads exit.
         - Verification seam: add regression cases for same-thread cross-connection cancellation and repeated short-lived workers returning typed budget errors with zero retained registry state.

      4. Budget: No additional `approved_max_net_loc` headroom is needed — these four replacements/deduplications are net-neutral to net-negative in production LOC and remain within the existing `#4012` cap (680).
    - '{"approved_max_net_loc":700,"reopened_gate":"task:introduce-lattice-view-and-decouple-spectrum:quick_fix","route":"quick_fix -> deliver","supersedes_budget":4012,"reason":"Supervisor ruling on #4019: round 4 impl_review (tree f7cdfd95) verified all #4014/#4015 production fixes and rejected solely as minor_defect at 5/5 review cycles (4 localized items: 3 test-only + 1 classify_err guard-owner wrapping). Reopened task:introduce-lattice-view-and-decouple-spectrum:quick_fix directly (build accepted_tree=f7cdfd95 and arch_review=Completed preserved; deliver needs any_of [impl_review, quick_fix]). Approved +20 prod LOC headroom over #4012 (680 -> 700, 1.52x of 460 base, zero parallel walkers/shadow logic) solely to cover F2 classify_err guard-owner wrapping on top of current 656 prod net LOC.","diff_bounds_guard":"CRITICAL: quick_fix enforces code.diff_bounds against build (f7cdfd95) with max_changed_lines=100 (add+del across ALL files incl. tests) and allow_new_files=false. Do NOT re-indent large function bodies inside closures; rename body fns in place (e.g. evaluate_lint_uncached_inner) with a thin classify_err wrapper or attach .map_err(|e| budget.classify_err(e.into())) directly to SQL/result expressions so total add+del stays <= 100.","quick_fix_items":["F1 (store/paging.rs:750, high): Update expired_budget_does_not_bleed_across_connections_on_same_thread and short_lived_workers_reclaim_budget_registry_on_drop to assert per-connection cleanup (active_budget_snapshot(&conn).is_none() after guard drop inside each worker) instead of process-global active.is_empty(); do not serialize the suite; verify across repeated parallel runs.","F2 (store/facade/codemap_handle.rs:88 + guard owners, medium): Apply budget.classify_err once at each operation guard owner without restoring global expiry state — spectrum/analyze/mod.rs (analyze_score_card, analyze_with_mode incl. pagerank_centrality), spectrum/lint/mod.rs (evaluate_lint_uncached), and standalone search/inspect/overview guards (store/symbols/search/{projection,query,navigation}.rs, store/symbols/inspect.rs, reader/codemap/search.rs). Add one regression test proving raw-SQL SQLITE_INTERRUPT under a timed budget preserves duration=Some(...) and class.","F3 (reader/governance.rs:490, medium): Extend existing governance test with one invariant governing both sym_hash and callee_hash; assert it is absent from scoped transitive output and present in per_symbol transitive output (kills inverted exclude_direct_from_transitive mutation).","F4 (spectrum/lint/hygiene/production_paths.rs:623, medium): Extend existing production_paths unit test so a path scanned by scan_production_file is served from cache in collect_exemptions and fails if re-extracted (kills removed cache.insert mutation)."]}'
    - |-
      CODE-001 Supervisor Decision (re: #4030 W1b escalation — DECLINE ~800-1,200 LOC override; SPLIT into 3 strictly bottom-up domain slices W1b -> W1c -> W1d):

      Why split (and why lint-first, not analyze-first):
      1. A ~800-1,200 net LOC single task breaches 2x of max_net_loc=460 across 47+ files and would create an unreviewable monolith.
      2. Live call-DAG ordering requires spectrum/lint/ to move onto LatticeView BEFORE both spectrum/analyze/ (analyze/score/collect.rs:142 calls spectrum::lint::evaluate_lint) and InMemoryLattice (reader/eval.rs and reader/edit_pulse/rules.rs both invoke spectrum::lint::{LintIndexData,LintScope,docs_lint,arch,registry}). Moving spectrum/lint/ first avoids every throwaway callback shim: analyze/score/collect.rs, eval.rs, and edit_pulse/ keep compiling untouched via impl LatticeView for rusqlite::Connection, and W1b preserves 100% of its already-green +41 LOC edits (pipeline/delta.rs, linked_overlay_parity.rs, lint/{catalog/rules,types/scope}.rs).

      Binding 3-Slice Vertical Split (zero overlap, zero throwaway adapters, every slice <= ~460 prod net LOC):

      1. W1b (current task: decouple-lint-analyze-and-in-memory-assay — narrowed to Slice 2a, keep max_net_loc=460 target, zero budget override):
         - Keep already-green pipeline/delta.rs auto-fallback + tests/incremental/linked_overlay_parity.rs and CompiledGlobSet in lint/{catalog/rules,types/scope}.rs (~+20 prod LOC).
         - Split store/lattice/sqlite.rs (877 prod LOC) into store/lattice/sqlite/{mod.rs,traversal.rs,lint.rs} below 1000 LOC (INV-SPLIT-ALONG-DOMAIN-SEAMS).
         - Extend store/lattice/ with typed lint read methods + pinned worker-lane snapshot handle (strictly enforcing #4005 Ruling 3: zero SQL string tunneling). Prefer clean trait segregation (e.g., LintLattice / traversal sub-trait separate from future AnalyzeLattice) so W1d InMemoryLattice implements 100% of the lint/assay surface with zero unimplemented analyze stubs; keep impl for SqliteLattice and rusqlite::Connection.
         - Migrate 100% of spectrum/lint/ (35 files: ~20 files / ~48 prod SQL calls + 15 pass-throughs) off rusqlite onto LatticeView/LintLattice.
         - Retire ACTIVE_LINT_CACHE thread-local (spectrum/lint/mod.rs:116 -> explicit SpectrumContext / cache param threaded from reader/codemap/).
         - Retire open_raw_confined_readonly in spectrum/lint/registry.rs:638 via pinned LatticeView handle.
         - Type IndexedNode.{kind: NodeKind, language: LanguageId} and IndexedFile.language (spectrum/lint/types/records.rs).
         - Clear spectrum/lint/ NO-RAW-PARSER hits (production_paths.rs, revision_scopes.rs, cognitive.rs, file_lines.rs) via injected SourceExtractor and spectrum/lint/allow.rs direct fs via WorkspaceSourcePort.
         - Promote the 4 rules that reach 0 violations in W1b from warn to error in .acdd/lint/rules-v010-migration.yaml: ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS, ARCH-V010-LINT-NO-RAW-DB-OPEN, ARCH-V010-CODE-NO-AD-HOC-GLOB-MATCHES, and ARCH-V010-LINT-NO-RAW-NODE-STRINGS.
         - Estimated net prod LOC: ~+420-450 (fits max_net_loc=460; if review hardening later requires minor headroom, measure actual diff before escalating).

      2. W1c (new sequential task: decouple-analyze-and-traversal-off-sqlite, depends_on: decouple-lint-analyze-and-in-memory-assay, max_net_loc: 380):
         - Add store/lattice/sqlite/analyze.rs (+ typed analyze methods on LatticeView/AnalyzeLattice, zero SQL tunneling).
         - Migrate spectrum/traversal/mod.rs:24,51 (query_with_path_options, deferred in #4005 Ruling 2) and 100% of spectrum/analyze/ (11 files, 27 prod SQL calls, incl. worktree_diff.rs off open_raw_confined_readonly and score/collect.rs onto already-migrated evaluate_lint(&dyn LatticeView)).
         - Clear remaining 3 ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM hits (spectrum/traversal/duplicates/baseline.rs, store/symbols/preview.rs, store/test_scope.rs).
         - Promote ARCH-V010-SPECTRUM-NO-SQLITE and ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM to error at 0 violations.
         - Estimated net prod LOC: ~+200-270 across ~16 files.

      3. W1d (new sequential task: add-in-memory-lattice-and-migrate-assay, depends_on: decouple-analyze-and-traversal-off-sqlite; W2 split-lint-and-types-monoliths-and-stage-rules depends_on: W1d, max_net_loc: 460):
         - Add pure-Rust store/lattice/memory.rs (InMemoryLattice, zero SQLite, zero SQL execution).
         - Migrate reader/eval.rs (deleting populate_eval_db, -216 LOC) and reader/edit_pulse/ (deleting :memory: SQLite and with_text_only_neighbor_annotations, -40 LOC; injecting WorkspaceSourcePort for edit_pulse/rules.rs:109,123).
         - Migrate spectrum/lint/arch/perf_io.rs tests off populate_eval_db and add InMemoryLattice vs SqliteLattice parity matrix.
         - Promote ARCH-V010-LINT-NO-DIRECT-FS to error at 0 violations (completing 100% of INV-CODE-FOUR-STAGE-PIPELINE).
         - Estimated net prod LOC: ~+190-300 across ~7 files.

      Execution Path (mirrors #4003 -> #4027, zero rebase churn):
      - Keep W1b's live claim/worktree and green +41 LOC edits intact; resume W1b Builder immediately on narrowed Slice 2a above (recording deferred W1c/W1d items in subtask evidence per this decision).
      - Immediately after W1b settles Completed, amend CODE-001 spec + acdd sync + blueprint delta to insert W1c and W1d between W1b and W2 (split-lint-and-types-monoliths-and-stage-rules).
    - '{"approved_max_net_loc":740,"reason":"Verified live W1b worktree diff against #4032: 38 modified files (-1,168 net LOC incl. deleting 953-LOC sqlite.rs and -215 net LOC from spectrum/lint/) plus 1,776 LOC across store/lattice/sqlite/{mod,traversal,lint,types}.rs (+608 raw LOC; 740/460 = 1.61x < 2x). Zero parallel walkers, zero shadow logic, zero Parser::new, and zero new SQL string tunneling (all 35 new LintLattice methods are typed projections; 3 ARCH-V010 rules already promoted to error at 0 violations). Headroom to 740 covers the remaining Slice 2a items (33 rusqlite signature/import cleanups, 7 lint NO-RAW-PARSER SourceExtractor injections, 3 LINT-NO-RAW-NODE-STRINGS typings + 4th rule promotion, and shallow_module cleanup).","builder_guidance":["Fix arch.design_depth.shallow_module on store/lattice/sqlite/traversal.rs cleanly at the root by placing impl LatticeView for SqliteLattice<_> directly in sqlite/traversal.rs and impl LintLattice for SqliteLattice<_> directly in sqlite/lint.rs (deleting the ~25 pub(super) forwarding wrappers in sqlite/mod.rs — this eliminates the lint error AND recovers ~120-160 LOC).","Ensure lint_line_callees (and any other slice-bound IN-clause query in sqlite/lint.rs) chunks inputs at <= SQL_IN_CHUNK_SIZE (900) so large workspaces never hit SQLite variable limits.","Finish clearing the 33 rusqlite::Connection signature/import lines in spectrum/lint/, 7 lint/ NO-RAW-PARSER hits via injected SourceExtractor, and 3 LINT-NO-RAW-NODE-STRINGS hits + promote ARCH-V010-LINT-NO-RAW-NODE-STRINGS to error at 0 violations; verify allow.rs direct fs is also routed via WorkspaceSourcePort before acdd verify + submit."]}'
    - |-
      CODE-001 W1b Rearchitect Decision (remediating #4035 impl_review round 1 architectural_drift; preserves #4031 Slice 2a split and #4033 approved_max_net_loc=740, currently 477/740 with 263 LOC headroom — zero scope extension and zero additional budget needed):

      1. F1 — Typed LintLattice queries for syntax_paged & LintScope, and WorkspaceSourcePort for allow.rs (crates/acdd-code/src/{store/lattice/,store/source.rs,spectrum/lint/syntax/mod.rs,spectrum/lint/types/scope.rs,spectrum/lint/allow.rs}):
         - Move the remaining 5 production SQL statements in spectrum/lint/ behind typed LintLattice methods (indexed file count for LintScope::from_request & syntax_paged; compiled-profile source count, per-language counts, and paged syntax diagnostics for syntax_paged). Preserve generation/budget checks, profile diagnostic_scope, Detail::Full vs 512-char truncation, exact JSON shape, and PATH_NOT_INDEXED behavior. Zero SQL string composition remains in spectrum/lint/.
         - Route allow.rs::resolve_confined_allow_rel's regular/non-symlink metadata check (allow.rs:55) through a confined read-only WorkspaceSourcePort / store/source.rs helper so spectrum/lint/ holds zero direct std::fs::symlink_metadata calls while preserving public signatures.

      2. F2 — Fail-closed query/row error propagation in design_depth and sqlite/traversal (crates/acdd-code/src/{spectrum/lint/design_depth/{mod,universal}.rs,store/lattice/sqlite/traversal.rs,store/lattice/}):
         - Return Result from load_generated_and_stub_exclusions (design_depth/mod.rs:43) and load_callable_sig_info (design_depth/universal.rs:31) and propagate ? through all callers (wide_directory, shallow_module, directory_entry_counts, pass_through, test_only_param, signature_homonym) so registry.rs:431-454 classifies OperationInterrupted as partial instead of reporting a false-clean complete pass. Keep optional per-row JSON fields distinct from failed SQL reads.
         - Propagate query/row errors in store/lattice/sqlite/traversal.rs:351-362 (unresolved_coverage_count -> Result<usize>, no .unwrap_or(0)) and :595-608 (statement_skeleton_blobs: never swallow query_map errors or drop failing rows via filter_map(Result::ok); if optional legacy table absence is tolerated, gate strictly on missing-table schema error, never on interruption or row decode failure).
         - Verification seam: add regression assertions for typed OperationInterrupted propagation and malformed-row error surfacing at the affected entry points.

      3. F3 — Explicit error on unknown persisted NodeKind (crates/acdd-code/src/{spectrum/lint/types/mod.rs,store/lattice/sqlite/lint.rs}):
         - Replace NodeKind::parse(&raw.kind).unwrap_or(NodeKind::Function) at types/mod.rs:343-347 by decoding NodeKind fail-closed (at the storage boundary or ensure_nodes) with an explicit conversion error naming the invalid kind and node identity, instead of manufacturing a callable.
         - Verification seam: add a regression test with an unrecognized persisted kind asserting an explicit error.

      4. F4 — Fallible overlay cleanup and complete policy-drift / rollback proof (crates/acdd-code/src/{store/facade/overlay.rs,pipeline/delta.rs}, crates/acdd-code/tests/incremental/linked_overlay_parity.rs):
         - Add a fallible overlay cleanup seam in store/facade/overlay.rs that ignores ErrorKind::NotFound but propagates non-NotFound unlink errors, and call it with ? at pipeline/delta.rs:478 before dropping admitted, _idle_readers_guard, and generation_lock.
         - Expand linked_worktree_overlay_parity_and_policy_drift_matrix (keeping test fn name stable): re-seed a real overlay bundle before every matrix row, add an isolated manifest-only drift row and a cold-publication failure row (via before_publish), and assert bundle/sidecar cleanup, valid or absent local DB, and primary lock availability at the cold publish seam.

      5. F5 — Precompile selector symbol globs once per prepared selector (crates/acdd-code/src/spectrum/lint/catalog/{membership.rs,rules.rs}):
         - Precompile selector symbol globs (Option<CompiledGlobSet>) and literal symbol selectors once when constructing SelectorPaths in catalog/membership.rs and pass the compiled matcher into node_matches_selector / node_matches_symbols instead of calling CompiledGlobSet::new per node visit at catalog/rules.rs:541-550. Preserve exact literal and wildcard matching semantics.

      6. Scope & Budget: All affected files are already inside W1b task scope (store/, spectrum/, reader/, pipeline/delta.rs, tests/incremental/linked_overlay_parity.rs). Zero scope extension and zero approved_max_net_loc increase beyond #4033 (740).
    - 'W1c (decouple-analyze-and-traversal-off-sqlite.build) verified green (exit_code=0, digest=816ad131e642fe466a96df2f4817328277e8e95b1af935d09eb34a89445514de) — HOLDING submit for approved_max_net_loc override: net_loc=605 vs max_net_loc=420 (remaining=-185). Breakdown: tracked files combined are +13 (+986/-973 across 57 files: spectrum/analyze/** + spectrum/traversal/mod.rs -333, store/lattice/view.rs +190, store/lattice/sqlite/lint.rs +58, ast/mod.rs +58, spectrum/lint/** ~+40); untracked store/lattice/sqlite/analyze.rs is 602 total lines (moved SQL + AnalyzeLattice impl + fwd_analyze_lattice! macro for Connection/OwnedSqliteLattice). Zero shadow walkers, zero SQL tunneling (#4005 Ruling 3), zero duplicates/dead_tails, 0 lint errors across 177 rules, 159/159 acdd-code lib tests pass, clippy -D warnings clean, fmt clean. Requesting approved_max_net_loc=620 (or 650) for task:decouple-analyze-and-traversal-off-sqlite.'
    - '{"approved_max_net_loc":640,"reason":"Audited live W1c worktree diff against #4046 (verified green, exit_code=0, digest=816ad131e642fe466a96df2f4817328277e8e95b1af935d09eb34a89445514de): 57 tracked modified files total +13 net LOC (+986/-973, with spectrum/analyze/** and traversal/mod.rs shrinking by -333 net LOC, ast/mod.rs +58 for canonical SourceExtractor, store/lattice/view.rs +190 for typed AnalyzeLattice, plus #4038/#4040 cleanup), and 1 untracked file store/lattice/sqlite/analyze.rs is 602 LOC (605 prod net LOC vs 420 base = 1.44x; approving 640 = 1.52x < 2x with minimal review-hardening headroom). Confirmed 0 non-test rusqlite hits across all of spectrum/, 0 parallel walkers/shadow logic, 0 new SQL string tunneling (#4005 Ruling 3), and both ARCH-V010-SPECTRUM-NO-SQLITE and ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM promoted to error at 0 violations.","note_for_reviewers":"store/lattice/sqlite/analyze.rs:485-543 (analyze_summary, query_overview, query_sql forwarding to crate::reader::*) is the planned pre-W2 bridge preserving &Connection test-caller coercion on query_with_path_options until W2 hoists reader/ dispatch out of spectrum/store into reader/codemap/ per #4028 F2."}'
    - |-
      CODE-001 W1c rearchitect decision for #4050 (impl_review round 2 R2-F1..R2-F4):

      1. R2-F1 (Unwired SQL tunneling — spectrum/traversal/mod.rs:103-129):
         - Owner seam: add a typed `unwired_paged(&self, options: &QueryOptions) -> Result<UnwiredPage>` (or `(Value, usize)`) operation on `LatticeView` (`store/lattice/view.rs`), forwarded via `fwd_lattice!` (`store/lattice/sqlite/mod.rs`) and implemented in `store/lattice/sqlite/traversal.rs`.
         - `SqliteLattice::unwired_paged` owns the candidate predicate (`Function`/`Method` without incoming `Calls`), excluded-entrypoint count query, and paged `projection::nodes_with_path` query. `spectrum/traversal/mod.rs` calls `conn.unwired_paged(options)?` and formats the existing `{nodes, summary: {excluded_entrypoints_count}, meaning}` envelope with zero `query_count_str`/`query_page_str` tunneling while preserving `&Connection` caller compatibility.

      2. R2-F2 (Raw parser call in store/source.rs:1,293 & lint rule gap):
         - Owner seam: extend `ast::SourceExtractor` + `AstSourceExtractor` (`crates/acdd-code/src/ast/mod.rs`) with `extract_typed_with_role(&self, path, language, source, role: FileRole) -> Result<TypedFacts>` preserving bundled `DependencyRegistry` and effective `FileRole`.
         - Route `SourceAccess::extract_typed` (`crates/acdd-code/src/store/source.rs`) through `SourceExtractor::extract_typed_with_role` (`&AstSourceExtractor`) and remove the direct `use crate::ast::extract_typed_with_role;` import.
         - Tighten `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM` in `.acdd/lint/rules-v010-migration.yaml` to match bare/imported `extract_typed_with_role($$$A)` (plus `extract_typed_with_registry($$$A)` and `find_symbol_byte_ranges($$$A)`) and add a fail example covering the bare imported call.

      3. R2-F3 (Dropped fallback QueryBudget — lint/types/mod.rs:137,333,406,431,456; lint/docs_lint.rs:695; analyze/cochange.rs:162-184):
         - Owner seam: keep the existing `LatticeView::with_budget(QueryBudgetClass::Interactive, ...)` guard active across the full read + processing scope of each operation (`load_base`, `ensure_nodes`, `ensure_edges`, `ensure_call_occurrences`, `ensure_external`, `collect_doc_findings`, and `collect_untouched_cochange_siblings` including `analyze_shared_callee_siblings`) rather than dropping it in check-only closures before SQLite reads.
         - Verification seam: add a focused test proving the fallback budget watchdog is active during a storage read entered without an outer `QueryBudget`.

      4. R2-F4 (Empty-scope Hotspots fast path — spectrum/analyze/hotspots.rs:234):
         - Owner seam: replace unconditional `conn.verified_covered_hashes()?` with the canonical `spectrum::traversal::test_discovery::verified_calls_covered_hashes(conn, Some(&candidate_hashes))?` using scoped candidate hashes, preserving the empty-scope no-read fast path.
         - Verification seam: add a focused test asserting empty-scope `analyze_hotspots` invokes zero coverage queries.

      5. Budget assessment:
         - Current W1c net prod LOC is 622 vs #4047 approved_max_net_loc=640 (18 remaining).
         - Estimated net prod LOC for R2-F1..R2-F4: ~+45..60 prod LOC (R2-F1 ~+10..14, R2-F2 ~+14..18, R2-F3 ~+18..25, R2-F4 ~+2..4; tests and YAML excluded from prod LOC) -> projected 667..682 net prod LOC.
         - Budget headroom IS needed beyond #4047 (640): recommend supervisor approval of approved_max_net_loc=700 (+60) for task:decouple-analyze-and-traversal-off-sqlite (pure typed lattice + trait seam + budget scoping, zero shadow walkers).
    - '{"approved_max_net_loc":700,"supersedes_budget":4047,"reason":"Audited #4050/#4051 and live W1c diff (current net_loc=622 vs #4047 cap 640; 18 remaining): all 4 rearchitect items in #4051 (R2-F1 typed unwired_paged eliminating SQL tunneling in traversal/mod.rs, R2-F2 routing store/source.rs through canonical ast::SourceExtractor + tightening ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM, R2-F3 keeping fallback QueryBudget active across full read scopes in lint/types/mod.rs, lint/docs_lint.rs, and analyze/cochange.rs, R2-F4 restoring hotspots empty-scope fast path via verified_calls_covered_hashes) are strictly canonical-owner hardening with zero shadow walkers or duplication. Projected +45..60 prod net LOC -> 667..682; approving 700 (700/420 = 1.67x < 2x) covers #4051 cleanly."}'
    - 'CODE-001 W1c rearchitect ruling for #4053 (R3-F1, R3-F2): Zero architectural redesign needed; both findings are localized fixes inside existing W1c scope. (1) R3-F1: extending scope to tests/acdd/lint_gate_and_docs_profile.rs hits TASK_SCOPE_CONFLICT with W5 (task:cli-mcp-hooks-delegation-and-zero-treesitter-fence), and the slice requires external test callers to stay source-compatible; instead, implement AnalyzeLattice for crate::store::reader::open::LockedConnection inside fwd_analyze_lattice! in crates/acdd-code/src/store/lattice/sqlite/analyze.rs (3 lines delegating to SqliteLattice(self)), keeping net prod LOC at 698 <= 700 (#4052 approved_max_net_loc) with zero scope expansion. (2) R3-F2: update the existing test fallback_budget_is_active_during_with_budget_and_load_base in crates/acdd-code/src/store/lattice/sqlite/mod.rs:213 (preserving its test name, 0 prod LOC) to directly exercise a real lint/types loader without an outer budget (verifying active fallback budget during reads) and empty-scope analyze_hotspots (proving zero coverage queries), killing both R2-F3 and R2-F4 mutations. Builder should also verify workspace compilation with test features and run lint_gate_and_docs_profile tests.'
    - 'BUDGET ESCALATION (holding build submit per max_net_loc=460; net_loc=1177, remaining=-717). All W1d deliverables are implemented and verified green (verify execution_digest=e2e5933ae7de158645c0ab01eb2e1129e49136986453ce0454ec55db93544dee, exit_code=0, lint.lint passed 0 errors / 177 rules, ARCH-V010-LINT-NO-DIRECT-FS promoted to error at 0 violations, cargo clippy -D warnings clean, 162/162 unit tests pass, duplicates=0, dead_tails=0). Why net_loc=1177: pure-Rust InMemoryLattice implements all 79 existing trait methods across LatticeView (40) and LintLattice (39) in store/lattice/memory/{types,mod,lint}.rs (zero rusqlite, zero SQL strings, zero shadow walkers; split along sqlite/ domain seams at 264/485/783 lines, all < 1000 LOC). Exact per-file breakdown: eval.rs (+25/-252, deleted populate_eval_db + intern_str_id), edit_pulse/rules.rs (+11/-54, deleted :memory: SQLite + with_text_only_neighbor_annotations + direct std::fs), perf_io.rs (+11/-15), source.rs (+42/-0, WorkspaceSourcePort + ConfinedWorkspaceSource), lattice/mod.rs (+2/-0), rules-v010-migration.yaml (+1/-1), memory/{types.rs=264, mod.rs=485, lint.rs=783} total=1532 (incl. ~110 test lines). Requesting supervisor approval of approved_max_net_loc=1200 for task:add-in-memory-lattice-and-migrate-assay so build can submit and unblock arch_review.'
    - '{"approved_max_net_loc":1260,"reason":"Audited #4057 on live W1d worktree (verified green, exit_code=0, digest=e2e5933ae7de158645c0ab01eb2e1129e49136986453ce0454ec55db93544dee; 162/162 lib tests, clippy -D warnings clean, duplicates=0, dead_tails=0, 0 lint errors / 177 rules, ARCH-V010-LINT-NO-DIRECT-FS promoted to error). Although 1177 exceeds 2x of the pre-W1b estimate (460), live audit confirms 0 parallel walkers, 0 shadow logic, 0 rusqlite, and 0 SQL strings: the 6 modified files are net -230 LOC (eval.rs +25/-252 deleting populate_eval_db, edit_pulse/rules.rs +11/-54 deleting :memory: SQLite and raw std::fs, perf_io.rs +11/-15, source.rs +42 for WorkspaceSourcePort/ConfinedWorkspaceSource), while store/lattice/memory/{types.rs 264, mod.rs ~385 prod + ~100 test, lint.rs 783} = ~1432 prod LOC implements all 79 typed LatticeView (40) + LintLattice (39) methods in pure Rust (1:1 parity with sqlite/{traversal,lint}.rs ~1430 LOC, irreducible after #4005 Ruling 3 banned SQL string tunneling). Splitting LatticeView into a narrower sub-trait would touch 30+ out-of-scope traversal/analyze files to save only ~40-70 LOC. Approving 1260 (+83 headroom over 1177) covers submit plus any minor parity fill-ins found during review.","note_for_builder_and_reviewers":"Before/during impl_review, verify full `acdd lint eval` passes on InMemoryLattice and check whether any of the empty-stub LatticeView methods in memory/mod.rs:177-274 (verified_covered_hashes, planned_doc_sections, shadowed_stdlib_paths, standard_mapper_candidates, unresolved_relative_deps) need pure-Rust parity over mem.nodes/edges/dependencies/coverage (the +83 LOC headroom in 1260 covers them cleanly if needed)."}'
    - 'BUDGET ESCALATION rev 2 (holding build submit: net_loc=1665 vs #4058 approved_max_net_loc=1260, remaining=-405). All #4060 F1-F4 findings are fixed and verified green: verify execution_digest=d924d8b52eb54023a5a85e3b1804de9e97140b0cd53894b62d109304de711872 (exit_code=0, lint.lint passed 0 errors / 177 rules), 17/17 live_edit_pulse tests pass (up from 13/17), 163/163 acdd-code lib tests pass, cargo clippy -D warnings clean, duplicates=0, dead_tails=0. Growth from 1177->1665 (+488 prod LOC) is strictly the #4060 F1-F4 pure-Rust parity implementations: from_catalog_with_owners (F1, zero clone/SQLite), cycle_edges/runtime_import_edges/unresolved_relative_deps/planned_doc_sections (F2), load_liveness_*/coverage_rows/unresolved_coverage_count/verified_covered_hashes/covering_tests_for_paths/indexed_duplicate_files/duplicate_candidates/shadowed_stdlib_paths/standard_mapper_candidates/file_domain_* (F3), edge dedup key (src,kind,dst) + MemEdge::record_occurrence, and comprehensive SqliteLattice parity matrix + ConfinedWorkspaceSource test (F4). Requesting supervisor approval of approved_max_net_loc=1700 for task:add-in-memory-lattice-and-migrate-assay so build rev 2 can submit.'
    - '{"approved_max_net_loc":1700,"supersedes_budget":4058,"reason":"Audited #4060/#4061 and live W1d worktree diff (verified green, exit_code=0, digest=d924d8b52eb54023a5a85e3b1804de9e97140b0cd53894b62d109304de711872; 17/17 live_edit_pulse pass up from 13/17, 163/163 acdd-code lib pass, clippy -D warnings clean, duplicates=0, dead_tails=0, 0 lint errors across 177 rules, ARCH-V010-LINT-NO-DIRECT-FS promoted to error). Growth from 1177->1665 (+488 prod net LOC) is strictly the required #4060 F1-F4 pure-Rust SQLite parity implementations: memory/types.rs (340 prod LOC, +76 for zero-clone from_catalog_with_owners, typed.facts.docs ingestion, and (src,kind,dst) edge aggregation), memory/mod.rs (788 prod LOC + 265 test LOC = 1053 total, well under 1000 prod LOC ceiling; +403 prod LOC implementing real pure-Rust parity for cycle_edges, runtime_import_edges, unresolved_relative_deps, planned_doc_sections, load_liveness_*, coverage_rows, unresolved_coverage_count, verified_covered_hashes, covering_tests_for_paths, indexed_duplicate_files, duplicate_candidates, shadowed_stdlib_paths, standard_mapper_candidates, file_domain_*, and node_hashes_in_scope), memory/lint.rs (784 prod LOC, +1), and -211 net LOC across the 6 modified files. Confirmed 0 rusqlite, 0 SQL in production code (INSERT statements confined to mod.rs:803-937 #[cfg(test)] parity fixture), 0 parallel AST walkers, and 0 duplicate owners; store/lattice/memory/ (1912 prod LOC) is a clean 1:1 pure-Rust mirror of store/lattice/sqlite/{mod,traversal,lint,types}.rs (~1776 prod LOC). Approving 1700 (+35 headroom) unblocks build rev 2 submit."}'
    - 'BUDGET ESCALATION rev 3 (holding build submit: net_loc=1766 vs #4062 approved_max_net_loc=1700, remaining=-66). All #4063 (1..4) items are fixed and verified green with WT/target/debug/acdd: verify execution_digest=6d5f74b7aae542fa5ba30a453a3be183d909d77d29a3e13cbd20da8268d819d9 (exit_code=0, lint.lint passed 0 errors / 177 rules), 163/163 lib tests, 17/17 live_edit_pulse, cargo clippy -D warnings clean, duplicates=0, dead_tails=0. Growth 1665->1766 (+101 prod LOC) is strictly the #4063 fixes: LintLattice::live_link_neighbors (moving raw SQL + rusqlite out of reader/edit_pulse/rules.rs into sqlite/lint.rs + memory/lint.rs), MemDep + collect_dep_shadow_rows for shadowed_stdlib_paths dependency-import arms, shared view::resolve_scope_with (eliminating reuse_hint between memory/mod.rs and sqlite/traversal.rs), and aligned node_hashes_in_scope. Requesting supervisor approval of approved_max_net_loc=1800 to submit rev 3.'
    - '{"approved_max_net_loc":1800,"supersedes_budget":4062,"reason":"Audited #4063/#4064 and live W1d rev 3 worktree diff (verified green with WT/target/debug/acdd, exit_code=0, digest=6d5f74b7aae542fa5ba30a453a3be183d909d77d29a3e13cbd20da8268d819d9; 163/163 lib pass, 17/17 live_edit_pulse pass, clippy -D warnings clean, duplicates=0, dead_tails=0, 0 lint errors / 177 rules). Growth 1665->1766 (+101 prod net LOC) is strictly from closing all 4 #4063 findings with canonical owners: (1) LintLattice::live_link_neighbors in view.rs/sqlite/lint.rs/memory/lint.rs removing rusqlite and SELECT completely from reader/edit_pulse/rules.rs (10 modified tracked files net -188 LOC); (2) MemDep populated via canonical store::writer::graph_persistence::prepare_dependencies + collect_dep_shadow_rows for shadowed_stdlib_paths dependency-import parity (memory/types.rs 368 prod LOC); (3) shared view::resolve_scope_with deduplicating scope resolution across sqlite/traversal.rs and memory/mod.rs plus aligned node_hashes_in_scope (memory/mod.rs 811 prod LOC + 403 test LOC = 1214 total, prod LOC well under 1000 ceiling; memory/lint.rs 817 prod LOC); (4) independent SQLite parity fixture and ConfinedWorkspaceSource rejection tests. Confirmed 0 rusqlite, 0 SQL, 0 parallel walkers, and 0 duplicate owners in store/lattice/memory/ production code. Approving 1800 (+34 headroom) unblocks build rev 3 submit."}'
    - |-
      W1d (`add-in-memory-lattice-and-migrate-assay`) rearchitect ruling for #4066: NO architectural drift or redesign. `rearchitect` triggered solely by `impl_review` rev 3 `on_exhausted` (3/3); #4063.1-3 production seams are closed (`163/163` lib, `17/17` `live_edit_pulse`, 0 lint/duplicates/dead_tails, `ARCH-V010-LINT-NO-DIRECT-FS` enforced at `error` / 0 violations). Approve minimal bounded remediation within existing `admitted_scope` and under #4065 `approved_max_net_loc=1800` (expected net LOC reduction ~30 prod LOC -> ~1736, plus net test LOC reduction):
      1. `crates/acdd-code/src/store/lattice/memory/mod.rs`: Delete `seed_sqlite(mem: &InMemoryLattice)` and hand-pushed `mem2` struct assertions. Build the SQLite parity oracle independently from the same `(files, catalog, graph)` inputs via canonical `pub(crate)` `store::writer::graph_persistence::persist_graph` (edges, occurrences, coverage, dependencies) plus catalog-seeded files/nodes/docs. Include in the shared fixture: a duplicate edge (proving `from_catalog` occurrence aggregation, killing M1), a `Governs` edge from an invariant, both `planned` and `completed` doc sections, a glob import, and an import in a file owning an `impl` (proving `prepare_dependencies` and both shadow-stdlib arms, killing M4/M5). Assert full sorted row equality across both backends (including `shadowed_stdlib_paths`, `duplicate_candidates`, `standard_mapper_candidates`, not `len()`).
      2. `crates/acdd-code/src/store/lattice/memory/lint.rs:784-816`: Replace unused, lossy `InMemoryLattice::live_link_neighbors` (missing `DefaultExport` / `shared_owners.kind_id = 2` arm; no production caller since `edit_pulse` queries SQLite) with fail-closed `bail!` matching unsupported `InMemoryLattice` methods (kills M6, removes ~30 prod LOC).
      3. `crates/acdd-code/src/store/source.rs`: Add one symlink rejection case (using a leak-free scoped tempdir) to `confined_workspace_source_admits_regular_file_and_rejects_dir`.
      No new files, no scope extension, no `store/writer/` edits, and no budget increase required. Route back to `build`.
    - |-
      W2 (split-lint-and-types-monoliths-and-stage-rules.build) ESCALATION — 3 TASK_SCOPE_CONFLICT paths block contract items:

      1. crates/acdd-code/src/spectrum/analyze/score_suggest.rs (conflicts with task:tree-sitter-025-grammar-fidelity-and-parse-gap): sole external caller of RuleSettings::from(BTreeMap<String, RuleOverride>). Required to key RuleSettings by BuiltinRuleId.
      2. crates/acdd-code/src/models/types.rs (conflicts with task:tree-sitter-025-grammar-fidelity-and-parse-gap): owns FileEntry, required for #[serde(deny_unknown_fields)]. (models/details.rs::AttributeRoles extended cleanly, contract_revision=2.)
      3. crates/acdd-code/tests/languages/profiles/baseline.rs (conflicts with task:code-provider-protocol-cli-and-metrics): line 647 implements LanguageProfile::scope_analysis<'source, 'tree>. Decoupling ast/scope_analysis.rs onto safe Box<dyn ScopeVisitor<'source, 'tree> + 'tree> (zero unsafe, zero languages/ imports) requires where 'source: 'tree on LanguageProfile::scope_analysis (only 1 prod caller: ast/visitor/model.rs passes ('a, 'a)).

      Progress already in worktree:
      - languages/markup/proto.rs: // SAFETY: comment added (AUD-001-02).
      - lint_contract/: legacy 'warning' alias removed; 5 serde_json::json! sites replaced with typed EffectiveSettingValue; optional version: 1 fail-closed check via SchemaVersionRegistry (SCHEMA_VERSION_SKEW) added.
      - #[serde(deny_unknown_fields)] added on LintReport, SkippedRule, LintViolation, AttributeRoles.
      - languages/types/mod.rs split into mod.rs (560) + context.rs (473); reference/type_name moved out of ast/relations.rs.
      - qualified_path_without_generics moved from ast/visitor/value_position.rs to languages/types/value_position.rs (breaks rust/patterns.rs -> ast_engine).
      - spectrum/lint/mod.rs split into mod.rs (290) + runner/{mod.rs (413), response.rs (517)}; docs_catalog.rs + docs_lint.rs folded into docs/{mod.rs (582), catalog.rs (157), invariants.rs (311)} (13 entries, all <= 650 prod LOC).
      - crates/acdd-code/AGENTS.md updated with Optical Crystallography zones, split paths, and #4048 F5 (dropped spectrum/ from rusqlite line).

      Remaining: (a) ruling on the 3 TASK_SCOPE_CONFLICT paths above (amend/allow or defer), (b) languages -> linker relocation into linker/ + .acdd/lint/{zones.yaml,rules-code.yaml} DAG rules (note: out-of-scope store/lattice/sqlite/analyze.rs still has pre-W2 reader/ bridge per #4047, and spectrum/lint/{mod.rs,catalog/rules.rs} reference reader::* — confirm whether rules-code.yaml should exclude those transitional bridge paths or hoist them). Holding submit pending Supervisor ruling.
    - |-
      CODE-001 W2 Supervisor Decision (re: #4069):

      1. All 3 TASK_SCOPE_CONFLICT paths APPROVED via spec amendment + `acdd sync` (run commit `043b586b3`, spec_digest `ccbca2fdba35329ec69efda6a225b7691e944af3d6dfecfedfaed1c29e3bfafc`; W2 remains InProgress, zero parallel writers since W3 and W6 are strictly sequential pending downstream waves):
         - Added to W2 `scope:` in `docs/specs/code/CODE-001-standalone-acdd-code-extraction-and-linter-unification.md`:
           * `crates/acdd-code/src/spectrum/analyze/score_suggest.rs` — migrate `BTreeMap<String, RuleOverride>` -> `BTreeMap<BuiltinRuleId, RuleOverride>` (3 lines) so `RuleSettings` keys strictly by `BuiltinRuleId` per W2 AC-3.
           * `crates/acdd-code/src/models/types.rs` — add `#[serde(deny_unknown_fields)]` on `FileEntry` per W2 target (`crates/acdd-code/src/models/details.rs` also synced into static spec `scope:`).
           * `crates/acdd-code/tests/languages/profiles/baseline.rs` — add 1-line `where 'source: 'tree` on test `impl LanguageProfile::scope_analysis` (line 647) so `ast/scope_analysis.rs` uses zero-unsafe `Box<dyn ScopeVisitor<'source, 'tree> + 'tree>`.
         - Rebase instruction: before `acdd verify` / `acdd submit`, rebase the W2 task worktree cleanly onto `run/CODE-001-standalone-acdd-code-extraction` (`043b586b3`) via `git stash push -u && git rebase run/CODE-001-standalone-acdd-code-extraction && git stash pop` (zero conflict since `043b586b3` edits only the spec).

      2. Ruling on `.acdd/lint/{zones.yaml,rules-code.yaml}` Optical Crystallography DAG & transitional `store/spectrum -> reader` bridges:
         - Enforce `severity: error` with ZERO exclusions across ALL Stages 0-2 and `code_linker -> code_store -> (code_pipeline || code_spectrum)` DAG rules, plus `acdd_core::spec::frontmatter`-only spec parsing (`0` violations).
         - For the `code_store`/`code_spectrum -> code_reader` rule (`severity: error`), use a tightly-scoped file-level `exclude_paths:` (zero directory wildcards, with an inline comment citing `#4047` and W5 `cli-mcp-hooks-delegation-and-zero-treesitter-fence` retirement) covering ONLY the 4 documented host-compatibility bridge files whose callers reside in out-of-scope `src/` or `reader/governance.rs`:
           1. `crates/acdd-code/src/store/lattice/sqlite/analyze.rs` (#4047 `&Connection` test bridge)
           2. `crates/acdd-code/src/spectrum/lint/mod.rs` (`pub use crate::reader::{edit_pulse::EditPulseRequest, eval::{eval_rules, RuleEvalRequest}}` for `src/cli/lint.rs` + `src/state_bridge/lint_domain/`)
           3. `crates/acdd-code/src/spectrum/lint/catalog/rules.rs` (`collect_unmatched_rule_selector_warnings` and `rule_catalog` taking `&CodeMapReader` for `src/state_bridge/` + `src/engine/guide.rs`)
           4. `crates/acdd-code/src/spectrum/lint/runner/mod.rs` (`crate::reader::governance::LintCounts`)
         - Do NOT expand scope into `src/` or `store/`; zero new `store/spectrum -> reader` edges are allowed.

      Builder is unblocked to complete W2, rebase onto `043b586b3`, verify, and submit.
    - |-
      W2 follow-up: 2 tiny test-only TASK_SCOPE_CONFLICT files (reserved by task:code-provider-protocol-cli-and-metrics) block compiling cargo test -p acdd-code --test core --features test-support after #4070:
      1. crates/acdd-code/tests/core/arch_lint/registry_and_examples.rs:530 — .get(rule) expects &BuiltinRuleId instead of &str (1 line: .get(&rule.parse().unwrap())).
      2. crates/acdd-code/tests/core/arch_lint/selectors_and_ast_patterns.rs:398,402 — expects EffectiveSettingValue::Count(20|40) instead of json!(20|40) (2 lines).
      All 165/165 acdd-code --lib tests pass, --no-default-features --features lang-rust and --all-features check clean, zero languages->linker/ast_engine/types->relations/ast_primitives->languages/frontmatter violations.
    - |-
      CODE-001 W2 Supervisor Decision (re: #4071):

      APPROVED & synced both test-only paths into W2 `scope:` via spec amendment + `acdd sync` (run commit `b2269df86`, spec_digest `d29e581e5a747d5fc62f9de8dd8b98c858ea22db1b6873de95013d3cfe24ec73`; W3 is strictly sequential pending downstream, zero parallel writers; swept `crates/acdd-code/tests/` + `tests/` confirming zero other `RuleSettings` / `EffectiveSettingValue` callers):
      - `crates/acdd-code/tests/core/arch_lint/registry_and_examples.rs` (line 530: `.get(&rule.parse().unwrap())`)
      - `crates/acdd-code/tests/core/arch_lint/selectors_and_ast_patterns.rs` (lines 398, 402: `EffectiveSettingValue::Count(20|40)`)

      Builder is unblocked: stash/rebase W2 task worktree cleanly onto `run/CODE-001-standalone-acdd-code-extraction` (`b2269df86`), apply the 3-line test updates, run `acdd verify` + `acdd submit`.
    - |-
      W2 (split-lint-and-types-monoliths-and-stage-rules.build) ESCALATION — ONLY remaining acdd verify lint.lint blocker is the 99-node linker/ SCC exposed by relocating languages/profile/* into linker/profile/:

      Verified GREEN:
      - cargo clippy --package acdd-code --all-targets --all-features -- -D warnings -> 0 errors/warnings
      - cargo check --no-default-features --features lang-rust & --all-features -> 0 errors
      - Tests: 165/165 acdd-code --lib, 311/311 languages, 114/114 linker, 155/155 core (745/745 PASS) + commitment_integrity PASS
      - duplicates=0, dead_tails=0, syntax=0, docs=0, ARCH-CODE-DAG-*=0, ARCH-CODE-SPEC-FRONTMATTER-SSOT=0, ARCH-INDEX-DB-ISOLATION=0, ARCH-NO-HARDCODED-LANG-IN-GENERIC=0, wide_directory=0 (linker/=15, spectrum/lint/=13, all split files <= 650 prod LOC)
      - net_loc well under max_net_loc=460

      ONLY remaining blocker (2 lint errors, same root cause):
      - [cycles.scc] & [ARCH-ACYCLIC-WORKSPACE-MODULES] crates/acdd-code/src/linker/facts/admission.rs (99-node SCC inside linker/).
      - Root cause (verified via SQL edges query): moving languages/profile/{imports,member_index,references,type_resolution,value_flow}.rs, languages/import_context.rs, and languages/markup/html/linker.rs into linker/profile/ surfaced the pre-existing mutual type/trait recursion between the 5 linker hook traits (taking &LinkerIndex, &Context, &ReferencePhase, &PreparedSemanticFacts, &dyn SemanticResolver, &TypeTarget, &Binding) and linker/{model,semantic_context,resolution,value_flow,facts,html,python,rust,typescript}. Breaking that 99-node SCC requires redesigning all 5 trait signatures across ~90 files (far beyond W2 scope/460 LOC budget).
      - Note: spectrum/lint/docs/claims.rs shallow_module is being fixed in 5 lines right now via collect_doc_claims_and_errors (drops exposed 8->6).

      Requesting Supervisor ruling: (a) allow-list the pre-existing linker/ SCC in .acdd/lint/allow.yaml (or defer breaking the 5 linker trait signatures to a follow-up task) so W2 can submit green, OR (b) rearchitect W2 to break linker/ trait recursion now.
    - |-
      CODE-001 W2 Supervisor Decision (re: #4073 — FIX AT ROOT inside existing `crates/acdd-code/src/linker/` scope; DECLINE `.acdd/lint/allow.yaml` exclusion):

      Empirical SQL graph audit of W2's live index proves the 99-node `linker/` SCC is NOT mutual trait recursion (`linker/model/types.rs` and `linker/value_flow/types.rs` have `0` outgoing `imports` edges inside `linker/`, and both `cycles.scc` and `ARCH-ACYCLIC-WORKSPACE-MODULES` evaluate `imports` edges only). No trait-signature redesign is required.

      The entire 99-node SCC is caused by 3 localized import/re-export cycles 100% inside W2's existing `crates/acdd-code/src/linker/` scope (~0 net LOC):

      1. Break the 25 internal `imports` edges pointing back into `crates/acdd-code/src/linker/mod.rs` (the facade hub declaring all 15 `linker/` submodules):
         - Exact 25 files verified by SQL: `facts/admission.rs`, `html/reference_phase.rs`, `indexing.rs`, `javascript/resolution.rs`, `profile/{imports,mod,traits}.rs`, `python/{base_resolution,package_exports,profile_linker,typing_applied}.rs`, `resolution/{context,imports,value_flow_phase/{context,inferred,lexical_candidates}}.rs`, `rust/{forwarding/mod,import_anchors,linker_impl/{imports,mod,typing}}.rs`, `semantic_context/file_imports.rs`, `typescript/{imports,package_exports,profile_linker}.rs`.
         - Inside `crates/acdd-code/src/linker/`, replace facade re-export imports (`crate::linker::traits`, `crate::linker::import_context`, `crate::linker::LinkerIndex`, etc.) with direct submodule imports (`crate::linker::profile::traits`, `crate::linker::profile::import_context` / `super::import_context` / `import_context`, `crate::linker::model::types::LinkerIndex`) so ZERO internal `linker/` files emit an `imports` edge into `linker/mod.rs`. Keep `pub use profile::traits;` and `pub use model::types::NodeBindingIndex;` on `linker/mod.rs` for external callers outside `linker/`.

      2. Break `linker/profile/mod.rs <-> linker/profile/dispatch.rs`:
         - Inline the 15-line `profile_linker_for_id` directly in `crates/acdd-code/src/linker/mod.rs` (next to line 404's `profile::register_profile_linker_dispatch(...)`) and delete `crates/acdd-code/src/linker/profile/dispatch.rs` (-20 LOC, keeps `linker/` at 15 entries).

      3. Break `linker/profile/mod.rs <-> linker/profile/traits.rs`:
         - Move `LanguageLinker`, `GenericLanguageLinker`, `GENERIC_LINKER`, `PROFILE_LINKER_DISPATCH`, `register_profile_linker_dispatch`, and `ProfileLinker` into a leaf submodule `crates/acdd-code/src/linker/profile/contract.rs` (importing downward only from `super::{import_context,imports,references,type_resolution,value_flow}`). Have both `linker/profile/mod.rs` (re-exporting) and `linker/profile/traits.rs` import downward from `super::contract` (and `super::import_context` instead of `crate::linker::import_context`).

      After applying (1)-(3) + the 5-line `docs/claims.rs` `shallow_module` fix, verify `cycles.scc = 0` and `ARCH-ACYCLIC-WORKSPACE-MODULES = 0` with `WT/target/debug/acdd`, then run `acdd verify` and submit `split-lint-and-types-monoliths-and-stage-rules:build`.
    - |-
      W2 rev 2 (#4075) ESCALATION — 2 TASK_SCOPE_CONFLICT paths (both reserved by task:tree-sitter-025-grammar-fidelity-and-parse-gap) block F2 and F5:

      1. F2 (6-node SCC): crates/acdd-code/src/reader/edit_pulse/docs.rs hits TASK_SCOPE_CONFLICT with tree-sitter-025 (needed to drop docs_lint alias in spectrum/lint/mod.rs and import real docs owner from both readers).
      2. F5 (ZERO Stage 0-2 exclusions): crates/acdd-code/src/languages/manifests/activation.rs hits TASK_SCOPE_CONFLICT with tree-sitter-025 (needed to move FileActivationSignals DTO down to models/ so ARCH-CODE-DAG-MODELS-SEMANTIC carries zero exclude_paths).

      Already fixed in W2 rev 2 worktree:
      - F1 + F4: deleted linker/profile/dispatch.rs; added LanguageLinker::matches_profile (implemented on HtmlLinker, PythonLinker, RustLinker, TypeScriptLinker); linker/mod.rs defines PROFILE_LINKERS + ensure_profile_linker_dispatch() (zero hardcoded lang strings, fails loudly via .expect() if unregistered, zero silent GENERIC_LINKER fallback); called in link_compact_impl and pipeline/delta_frontiers/polymorphic.rs.
      - F3: ARCH-CODE-SPEC-FRONTMATTER-SSOT updated to $X.strip_prefix / $X.split_once with failing+passing examples.
      - F5 (tidy): removed unauthorized reader/diagnostics.rs and reader/codemap/search.rs exclude_paths from ARCH-CODE-DAG-STORE-LOWER.
      - F6: added version: 0 row in lint_contract_hardening_matrix and FileEntry unknown-field rejection row in models/types.rs.

      Requesting Supervisor scope ruling on reader/edit_pulse/docs.rs (+ reader/eval.rs) for F2 and languages/manifests/activation.rs for F5 (or ruling to keep activation.rs excluded until tree-sitter-025).
    - |-
      CODE-001 W2 Supervisor Decision (re: #4076):

      APPROVED & synced all narrow F2 + F5 scope paths into W2 `scope:` via spec amendment + `acdd sync` (run commit `a4bd241c2`, spec_digest `d06bfe4b30e59755144b70b57dde04a3814292544c874bcf2081e157c58ea260`; `tree-sitter-025-grammar-fidelity-and-parse-gap` is strictly sequential pending downstream, zero parallel writers):

      1. F2 (drop `docs_lint` alias & break 6-node SCC with zero `allow.yaml` entries):
         - `crates/acdd-code/src/reader/edit_pulse/docs.rs`
         - `crates/acdd-code/src/reader/eval.rs`
         Import `crate::spectrum::lint::docs::*` directly and give shared lint request/report types a leaf owner below `runner/`.

      2. F5 (move `FileActivationSignals` down to `models/` so `ARCH-CODE-DAG-MODELS-SEMANTIC` has ZERO `exclude_paths` per #4070):
         - `crates/acdd-code/src/languages/manifests/activation.rs` (re-export `pub use crate::models::facts::FileActivationSignals;` so `languages/` callers stay source-compatible)
         - `crates/acdd-code/src/models/facts.rs` (canonical owner of `FileActivationSignals`)
         - `crates/acdd-code/src/semantic/typed_facts/binary.rs` (update `FileActivationSignals` import to `crate::models::facts`)
         - `crates/acdd-code/src/semantic/typed_facts/string_table.rs` (update `FileActivationSignals` import to `crate::models::facts`)
         - Also synced already-extended `crates/acdd-code/src/pipeline/delta_frontiers/polymorphic.rs` into static spec `scope:`.

      3. Preventative F1 check before rev 2 submit:
         - Ensure the `linker/mod.rs` re-exported `facts::admission` entrypoints (`configured_callable_provider_paths`, `configured_result_names`, `needs_reference_identity`, `reference_identity_changed`, `required_full_typed_facts`) also call `ensure_profile_linker_dispatch()` (wrapping in `linker/mod.rs` keeps zero cycle & zero extra scope) so a fresh process calling `pipeline/delta.rs -> admission` BEFORE `delta_frontiers/polymorphic.rs` can never panic or hit unregistered state, and verify with a fresh-process/unregistered delta parity test per #4075 F1.

      Rebase W2 task worktree cleanly onto `run/CODE-001-standalone-acdd-code-extraction` (`a4bd241c2`), finish F2 + F5, run `WT/target/debug/acdd verify`, and submit rev 2.
    - 'Rev 2 builder escalation: ALL #4075 findings (F1..F6) are fixed and verified green (745/745 tests, clippy -D warnings, cycles=0, duplicates=0, syntax=0, docs=0, ARCH-CODE-DAG-*=0, ARCH-CODE-SPEC-FRONTMATTER-SSOT eval PASS, fresh-process delta parity PASS). Only 1 verify blocker remains: dead_tails.unused_public_api on crates/acdd-code/src/languages/manifests/activation.rs:60 (`pub use crate::models::facts::FileActivationSignals;`). This transitive re-export is required only by crates/acdd-code/src/languages/manifests/semantic.rs:2 (cannot be narrowed to pub(crate) due to E0365). `acdd extend-scope` for semantic.rs failed with TASK_SCOPE_CONFLICT against non-terminal task:tree-sitter-025-grammar-fidelity-and-parse-gap. Requesting Supervisor authorization for the 1-line edit in crates/acdd-code/src/languages/manifests/semantic.rs:2 (`pub use crate::models::facts::FileActivationSignals;`) and dropping the re-export from activation.rs:60. Also noting unrelated pre-existing lint eval failures (3x PERF-L2-HOTPATH-NO-REGEX-NEW).'
    - 'CODE-001 W2 Supervisor Decision: APPROVED & synced `crates/acdd-code/src/languages/manifests/semantic.rs` into W2 `scope:` via spec amendment + `acdd sync` (run commit `ecb2c304e`, spec_digest `762334b1bd267f45d4c955f2567166dac137f9b6e83a0f2759dc7009e8512527`; `tree-sitter-025-grammar-fidelity-and-parse-gap` is strictly sequential pending downstream, zero parallel writers). Remove the `pub use` re-export of `FileActivationSignals` from `activation.rs` and re-export it as `pub(crate) use crate::models::facts::FileActivationSignals;` in `semantic.rs` so `dead_tails.unused_public_api = 0` while all crate-internal callers (`languages/context.rs`, `languages/mod.rs`, `linker/profile/{traits,references}.rs`) remain untouched. Rebase W2 onto `ecb2c304e`, verify, and submit rev 2.'
    - 'Holding `submit` for budget override: `acdd verify` PASSED (`execution_digest: ddcc29498b9c66b355375bd15e13bbdc00aeec68f5f311696af5c3017206b4d1`, `exit_code: 0`, `lint.lint passed`, `duplicates: 0`, `dead_tails: 0`, `cycles: 0`, `syntax: 0`, `docs: 0`, `ARCH-CODE-DAG-*: 0`), but `net_loc` is `471` vs `max_net_loc: 460` (`remaining: -11`). Growth vs rev 1 (`396`) is strictly `#4075` F1/F2/F5/F6 remediation (`ensure_profile_linker_dispatch` + `matches_profile` impls + `facts::admission` wrappers, `spectrum/lint/types/report.rs` header to break the 6-node SCC, `FileActivationSignals` move, and 2 mutation rows) — zero shadow logic or parallel walkers. Requesting `approved_max_net_loc: 480` on `task:split-lint-and-types-monoliths-and-stage-rules` so I can immediately `submit --action pass`.'
    - '{"approved_max_net_loc":480,"reason":"Audited #4080 and live W2 rev 2 worktree diff (verify passed, exit_code=0, digest=ddcc29498b9c66b355375bd15e13bbdc00aeec68f5f311696af5c3017206b4d1; duplicates=0, dead_tails=0, cycles=0, syntax=0, docs=0, ARCH-CODE-DAG-*=0; all split files <= 611 lines). Growth from rev 1 (396) to rev 2 (471 prod net LOC vs 460 base, +11 over = 1.02x) is strictly #4075 F1-F6 remediation (ensure_profile_linker_dispatch + matches_profile + facts::admission wrappers, 68-line spectrum/lint/types/report.rs leaf owner breaking the 6-node SCC, FileActivationSignals move to models/, and 2 regression rows) with zero shadow logic or parallel walkers. Approving 480 unblocks rev 2 submit."}'
    - |-
      BUILD HELD before submit (3 coordinator decisions needed; compilation, clippy -D warnings, fmt, duplicates=0, dead_tails=0, cli/ & versions.rs lint=0, and all 3 new seam test suites PASS):

      1. `max_net_loc` overrun (measured vs 460 budget):
         - Tracked diff (`git diff --shortstat`): +122/-74 (+48 net, incl. Cargo.lock & AnalyzeMode move -65 from spectrum/analyze/mod.rs).
         - Untracked new files: 810 LOC (`ports/code_client.rs` 241, `cli/provider.rs` 246, `cli/mod.rs` 127, `store/metrics.rs` 76, `config/epoch.rs` 70, `tests/core/codemap_metrics.rs` 43, `main.rs` 7).
         - Total net: +858 LOC (prod ~725 + tests ~133; 1.87x of 460). Zero duplicate clones, zero parallel walkers, zero serde_json::Value RPC bags, crates/acdd-code/src/ at exact 15/15 entries. Request numeric `approved_max_net_loc` decision on `node: task:code-provider-protocol-cli-and-metrics`.

      2. Protected `.acdd/lint/allow.yaml` entry per #3855:
         - `extend-scope` rejected `.acdd/lint/allow.yaml` (`OUT_OF_SCOPE_CHANGES: overlaps protected_paths`).
         - Sole error on `crates/acdd-core/src/config/epoch.rs:30`: `perf.no_io_in_loop` on `ConfigEpoch::compute` (`fs::read` in loop hashing sorted config files). Request Coordinator add documented allow entry per #3855.

      3. `dead_tails.unused_public_api` on declared Wave-4 outgoing seams:
         - `crates/acdd-core/src/ports/code_client.rs`: `MAX_CODE_RPC_FRAME_BYTES` (:13) and `CodeProviderClient` (:130) have no non-test cross-module caller until Wave 4 `subprocess-code-provider-and-state-bridges`.
         - `crates/acdd-code/src/store/metrics.rs`: `CODEMAP_METRICS_REL_PATH` (:13) and `publish_codemap_metrics` (:52) are imported by `tests/core/codemap_metrics.rs` (cold/delta call `pub(crate) emit_metrics_from_report`).

      Verification completed in WT (`/home/oleksii/ContextUnity/contextunity-acdd/.worktrees/CODE-001-standalone-acdd-code-extraction-code-provider-protocol-cli-and-metrics`):
      - `cargo clippy -p acdd-core -p acdd-code --lib --bins -- -D warnings`: PASS
      - `cargo test -q -p acdd-core --lib ports::code_client`: 1 passed
      - `cargo test -q -p acdd-code --lib cli::provider`: 1 passed
      - `cargo test -q -p acdd-code --features test-support --test core codemap_metrics`: 1 passed
      - `cargo build -p acdd -p acdd-code --bins`: PASS
      - `acdd build`: PASS (emitted `.acdd/codemap-metrics.json` mode `0600`, 258 bytes)
      - `acdd-code stdio-oneshot` handshake & `hook-probe` empty EOF smoke tests: PASS
      - `acdd lint --categories all --severity error`: `cli/` 0 errors, `versions.rs` 0 errors; `duplicates` 0, `dead_tails` 0 on `cli/`, `metrics.rs`, `code_client.rs`.
    - '{"approved_max_net_loc":900,"spec_sync_commit":"8a14c4398","spec_digest":"318265902815c42e8c7a3a2d5176e199476d34d42876a640f7a496eaccae0aa7","reason":"Audited #4086 and live W3 worktree diff: 12 tracked files (+122/-74 = +48 net incl. AnalyzeMode move -65/+76 and #3855 SchemaVersionRegistry +13) plus 7 new files (ports/code_client.rs 199 prod + 42 test, cli/mod.rs 127 prod, cli/provider.rs 203 prod + 43 test, main.rs 7 prod, store/metrics.rs 76 prod, #3855 carry-over config/epoch.rs 70 prod, tests/core/codemap_metrics.rs 43 test) = ~728 prod net LOC / 858 raw total (1.58x prod / 1.87x raw of 460 base; 900/460 = 1.96x < 2x). Verified zero clones (duplicates=0), zero parallel walkers, zero serde_json::Value RPC bags, zero std::process::exit(), and crates/acdd-code/src/ at exact 15/15 entries. Approving 900 covers current verified implementation (+83 prod LOC from #3855 carry-over) plus minor headroom.","item_2_allow_yaml":"APPROVED & synced .acdd/lint/allow.yaml (narrow non-wildcard protected path) + crates/acdd-core/src/config/{mod,versions,epoch}.rs into W3 scope (commit 8a14c4398, zero conflict). Add one documented perf.no_io_in_loop entry for crates/acdd-core/src/config/epoch.rs (caller: compute, symbol: fs::read, mirroring compute_docs_digest/hash_scoped_lint_sources since each distinct config file is hashed once with no batch read syscall). Preventative check: ensure collect_files_sorted skips symlinks via symlink_metadata or ConfinedDir so symlinks under .acdd/{lint,frameworks} cannot escape the workspace.","item_3_unused_public_api":["CodeProviderClient (ports/code_client.rs:130): Implement CodeProviderClient on LocalCodeProvider in crates/acdd-code/src/cli/provider.rs and have serve_one_frame dispatch through &dyn CodeProviderClient — real server-side port impl + test seam, zero unused_public_api.","MAX_CODE_RPC_FRAME_BYTES (ports/code_client.rs:13): Accept max_frame_bytes: usize in read_ndjson_frame/write_ndjson_frame and pass MAX_CODE_RPC_FRAME_BYTES from crates/acdd-code/src/cli/provider.rs (also lets unit tests exercise tiny frame caps without 8 MiB allocations) — live cross-crate production caller, zero unused_public_api.","CODEMAP_METRICS_REL_PATH & publish_codemap_metrics (store/metrics.rs:13,52): Narrow both (and CodemapMetrics::from_report if only called inside acdd-code) to pub(crate). Move direct publish_codemap_metrics unit tests (symlink/version-skew) into store/metrics.rs #[cfg(test)] while keeping tests/core/codemap_metrics.rs testing real build/delta publication of .acdd/codemap-metrics.json — zero unused_public_api per INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE.","Do NOT add temporary allow-list entries for unused_public_api. Rebase W3 worktree onto run/CODE-001-standalone-acdd-code-extraction (8a14c4398), apply items 2 & 3, run acdd verify + acdd submit."]}'
    - |-
      CODE-001 W3 Supervisor Decision (re: #4090):

      APPROVED & synced `.acdd/lint/rules.yaml` (narrow static protected path, zero conflict) into W3 `scope:` via spec amendment + `acdd sync` (run commit `f55e97dfa`, spec_digest `1470ff552c842b1267726cd6f29a120b7719807fe6b2b057f6db7b79fb6edf6f`; `#4087` `approved_max_net_loc: 900` remains intact):

      1. `.acdd/lint/rules.yaml:233` (`ARCH-INDEX-DEPS`): Add `"crates/acdd-code/src/main.rs"` to `exclude_paths` (matching `zones.yaml:65-66` where `code_cli` already owns both `cli/**` and `main.rs`). Do NOT exclude `crates/acdd-code/src/lib.rs`.
      2. Move `mod cli;` out of `crates/acdd-code/src/lib.rs` into `crates/acdd-code/src/main.rs` (changing `crate::` -> `acdd_code::` in `cli/provider.rs` and `cli::run_from_env()` in `main.rs`). This keeps `lib.rs` 100% pure library with zero CLI surface and zero `ARCH-INDEX-DEPS` violation on `lib.rs` (`cargo test -p acdd-code --bin acdd-code` continues running `cli::provider` tests).

      Rebase W3 worktree cleanly onto `run/CODE-001-standalone-acdd-code-extraction` (`f55e97dfa`), apply (1) + (2), run `acdd verify` + `acdd submit`.
    - |-
      CODE-001 W3 Rearchitect Decision (resolving #4094; keeps #4087 approved_max_net_loc=900 intact, expected +~20 LOC -> ~893 <= 900):

      1. Scope Ruling on AnalyzeSummary (#4093 item 2 / #4094 item 1):
         - W3 (task:code-provider-protocol-cli-and-metrics) explicitly retains scalar AnalyzeSummary { mode, target, generation, items: u64 } counts (zero serde_json::Value RPC bags, zero speculative unused public API).
         - Full typed mode-specific analyze payloads are explicitly deferred to W4 (task:subprocess-code-provider-and-state-bridges), when SubprocessCodeProvider introduces the live production consumers for per-mode projections.

      2. Minimal 2-Item Remediation for W3 build (crates/acdd-code/src/cli/provider.rs only):
         - Item 1 (provider.rs:245-249, extract_analyze_items): Align the 4 remaining canonical analyzer JSON keys (other 6 modes already verified green on generation 3422e925), keeping fail-closed ErrorCode::WorkflowSchemaInvalid when a required key is absent:
           * Summary -> value["total_unresolved"] (reader/diagnostics.rs:219; replaces unresolved.total)
           * Path -> value["total_paths"] (spectrum/analyze/path.rs:21; replaces top-level edges array)
           * WorktreeDiff -> value["summary"]["changed_files"] (spectrum/analyze/worktree_diff.rs:390; replaces top-level changed_files)
           * DiffImpact -> value["nodes"]["total"] (spectrum/traversal/change_impact.rs:289,750; replaces impacted.total)
           Add a compact table-driven test matrix covering all 10 AnalyzeMode canonical shapes + 1 genuinely missing required field error, and re-verify live provider vs canonical parity on one index generation.
         - Item 2 (provider.rs:227, M13 test gap): Add 1 regression case to the existing provider test matrix sending a valid CodeRequest::Lint request against an index with a known canonical error and asserting returned errors matches canonical summary (errors == 1), killing M13.
    - |-
      HOLDING submit for budget + overlay drift on spectrum-csr-graph-and-architecture-map.build:
      1. Budget overrun: measured prod net_loc=559 (csr.rs=149, map.rs=329, cli/mod.rs=+51/-1, cli/provider.rs=+19, reader/codemap/facade.rs=+10, spectrum/mod.rs=+2) + test net_loc=155 (tests/core/architecture_map.rs=153, tests/core.rs=+2) = 714 total vs max_net_loc=420. Zero speculative code, zero rusqlite/petgraph/std::fs/HashMap leaks in spectrum/{csr,map}.rs. Requesting numeric approved_max_net_loc decision (e.g. 560 prod / 720 total).
      2. Blocker on acdd verify: GATE_VERIFICATION_FAILED: OVERLAY_POLICY_DRIFT (linked worktree adapter/dependency manifest digest differs from primary index; rebuild primary index before updating overlay).
      3. Verified green in worktree:
      - cargo fmt -p acdd-code clean
      - cargo clippy -p acdd-code --features test-support --all-targets -- -D warnings: 0 warnings/errors
      - cargo test -p acdd-code --features test-support --test core architecture_map: 2/2 PASS (0.30s)
      - Both subtasks marked completed.
    - '{"approved_max_net_loc":600,"reason":"Audited #4099 and live W4a worktree diff: 5 tracked files (+81 prod / +2 test = +83 net across cli/{mod,provider}.rs, reader/codemap/facade.rs, spectrum/mod.rs, tests/core.rs) plus 2 new prod files (spectrum/csr.rs 149 prod LOC, spectrum/map.rs 329 prod LOC) and 1 test file (tests/core/architecture_map.rs 153 test LOC, excluded by classify_path). Measured prod net_loc is 559 vs 420 base (1.33x < 2x; approving 600 = 1.43x gives +41 LOC headroom for any review polish). Confirmed zero rusqlite, zero Parser::new, zero petgraph, zero shadow walkers, and zero duplicate owners — CsrGraph projects cleanly over &dyn LatticeView and map.rs implements deterministic PageRank, Kosaraju SCC, complexity/coupling, Blast-Radius, and JSON/GraphML export DTOs. Also verified clippy -D warnings clean and architecture_map 2/2 PASS.","overlay_drift_note":"To clear OVERLAY_POLICY_DRIFT before acdd verify, run WT/target/debug/acdd -C \"$WT\" build (using the worktree binary, which auto-falls back cleanly onto a local standalone index) and then run WT/target/debug/acdd verify + submit."}'
    - |-
      BUILD HELD (1 lint blocker — clean Supervisor ruling needed, zero shadow/fake callers added):

      All Task 4 in-scope deliverables are implemented, formatted, and green under `cargo clippy -p acdd --lib --bins -- -D warnings` (0 errors, 0 warnings), unit tests (8/8 pass in state_bridge + engine), `acdd-code stdio-oneshot` live handshake smoke test (`{"kind":"handshake","server":{"protocol_version":1,"engine_schema_version":22}}`), `duplicates=0`, and `192/192` lint rules at `0` errors on `provider.rs`, `code_domain/mod.rs`, `overview.rs` (typed `RunId`/`ProfileId`), `specs_digest.rs`, `spec_collection.rs` (`acdd_core::spec::frontmatter::split_frontmatter`), `engine/init.rs` (typed `InitResp`, v0.10 template, `AcddError`), and `engine/guide.rs` (18->17 tools & `query`->`pattern`). Both subtasks are marked `completed`. Budget: 7 tracked files `+153/-71` (+82 net) + `provider.rs` 301 LOC = ~383 <= `max_net_loc: 440`.

      SOLE BLOCKER in `acdd verify`:
      `[dead_tails.unreachable] src/state_bridge/services.rs:313: dead_tail unreachable production callable 'src.state_bridge.services.WorkspaceServices.code_provider' (5 lines)`.
      Why:
      - Without `WorkspaceServices::code_provider`: `cargo clippy -D warnings` fails on `unused_imports` + `dead_code` across all of `src/state_bridge/code_domain/provider.rs` (8 warnings).
      - With `WorkspaceServices::code_provider`: `clippy -D warnings` passes 0 errors, and `dead_tails.unreachable` flags `services.rs:313` because all callers of `SubprocessCodeProvider` (`src/cli/*`, `src/mcp/*`) are outside Task 4's scope (owned by Task 5) and all 6 current `CodeRequest` variants return scalar summaries (#4098) insufficient for existing `overview`/`lint`/`score` checks.

      Requesting Supervisor ruling on how to close this single W4->W5 outgoing-seam liveness catch without fake callers or out-of-scope edits (e.g., (a) approve moving `WorkspaceServices::code_provider` + 1 real call site into scope, (b) documented W4-only `allow.yaml` entry for `dead_tails.unreachable` on `services.rs:313` cleared in Task 5, or (c) confirm merging/deferring `SubprocessCodeProvider` wiring into Task 5).
    - |-
      CODE-001 Supervisor Binding Decision on #4101 & #4098 (task:subprocess-code-provider-and-state-bridges / W4b):

      1. Resolution for #4101 ([dead_tails.unreachable] src/state_bridge/services.rs:313 WorkspaceServices::code_provider):
         - REJECTED: extending W4b scope into src/cli/* or src/mcp/* (violates W5 ownership / TASK_SCOPE_CONFLICT and ClaimResp.guidance), adding a temporary .acdd/lint/allow.yaml entry (banned by AGENTS.md + protected_path), or wiring any fake/no-op caller.
         - APPROVED: Gate WorkspaceServices::code_provider (src/state_bridge/services.rs:313), pub use provider::SubprocessCodeProvider (src/state_bridge/code_domain/mod.rs), and SubprocessCodeProvider + its subprocess-only helpers/imports/impls in src/state_bridge/code_domain/provider.rs behind #[cfg(any(test, feature = "test-support"))] (keep pub(crate) fn execution_digest_salt unconditional in production).
         - Why this is clean: acdd-code classifies #[cfg(any(test, feature = "test-support"))] callables as role=test (eliminating dead_tails.unreachable, dead_tails.phantom_tested, and dead_tails.unused_public_api without exclusions or fake callers), and keeps both `cargo clippy -p acdd --lib --bins -- -D warnings` and `cargo clippy -p acdd --all-targets --features test-support -- -D warnings` at 0 warnings.
         - Add a concise unit test exercising WorkspaceServices::code_provider + SubprocessCodeProvider construction/error paths (and keep existing execution_digest_salt + handshake/error-mapping assertions).
         - W5 (or post-W4a RPC expansion) removes #[cfg(any(test, feature = "test-support"))] atomically in the exact commit that wires the live src/cli/* and src/mcp/* production callers.

      2. Single-Owner Polish & Accurate Scope Accounting (prevents review reject):
         - Route src/state_bridge/lint_domain/check.rs:320,360,471 execution_digest_salt formatting through code_domain::execution_digest_salt(&index_gen, &live_digest, None, None) (pub(crate) re-export from code_domain/mod.rs) so execution_digest_salt has one owner across code_domain and lint_domain (~0 net LOC).
         - Note on src/engine/guide.rs: live diff updates 18->17 tools & query->pattern while retaining its 31 static-help json! literals (init.rs retired json! into InitResp). Retiring guide.rs's 31 static-help json! literals into typed GuideTopicResp is explicitly deferred to W5 (which already owns src/engine/guide.rs to retire run_with_adapter*) so W4b stays cleanly inside max_net_loc=440 without budget overrun. Do not claim guide.rs retired json! in build/review notes.

      3. Disposition of #4098 (blueprint_gap — scalar CodeRequest/CodeResponse & private OverlayMeta):
         - CONFIRMED genuine upstream gap: crates/acdd-core/src/ports/code_client.rs and crates/acdd-code/src/cli/provider.rs currently ship only the 6 scalar-summary RPC variants (Handshake, HookProbe, Build, Overview, Analyze, Lint) per W3 decision #4095, and OverlayMeta (base_tree_oid, overlay_generation) in crates/acdd-code/src/store/facade/overlay.rs:86 is private — both crates are outside W4b's disjoint parallel scope while W4a owns crates/acdd-code/.
         - W4b stays strictly inside its disjoint scope (zero edits to crates/acdd-core, crates/acdd-code, src/cli/*, src/mcp/*, Cargo.toml, or .acdd/lint/allow.yaml). Retaining existing acdd_code-backed DomainProviders and passing (None, None) for (base_tree_oid, overlay_generation) where unavailable is explicitly authorized for W4b.
         - Full CodeRequest/CodeResponse domain-payload expansion (LiveSourceOverlay, seam, signature_scope, claims, budget_facts, review_signals, edit_pulse, full lint/analyze/query, docs invariants/ranking, public OverlayMeta exposure) + switching DomainProviders off acdd_code + lifting the #[cfg(any(test, feature = "test-support"))] gate on SubprocessCodeProvider/WorkspaceServices::code_provider will be planned cleanly once W4a+W4b land (pre-W5 RPC-expansion slice or amended W5 scope).

      4. Verification before submit (stay within max_net_loc=440, no budget override needed):
         - cargo fmt --all --check
         - cargo clippy -p acdd --lib --bins -- -D warnings (0 warnings)
         - cargo clippy -p acdd --all-targets --features test-support -- -D warnings (0 warnings)
         - WT/target/debug/acdd -C "$WT" build (refresh local worktree index)
         - WT/target/debug/acdd verify subprocess-code-provider-and-state-bridges.build --run CODE-001-standalone--20261228230116-1498065-1 (exit_code=0, dead_tails=0, duplicates=0).
    - |-
      BUDGET ESCALATION (HOLDING quick_fix submit per instructions: net_loc=626 > max_net_loc=440, no budget override approved yet):

      All 3 findings from #4103 are fixed, formatted, clippy-clean, and passing unit tests:
      - F1 (high) src/state_bridge/code_domain/provider.rs: Added single-deadline timeout (`DEFAULT_PROVIDER_TIMEOUT=30s`, `with_timeout` in `#[cfg(test)]`), concurrent stderr draining thread (retaining up to `MAX_STDERR_BYTES=4096` and sinking remainder to prevent pipe deadlock), stdout reader thread polled with `child.try_wait()` against deadline, and `reap_and_stderr` (kill + wait + join stderr) on every exit/error/timeout path (no zombie children, preserves stderr diagnostic on early write failure).
      - F2 (medium) src/state_bridge/code_domain/provider.rs: Added 7-case table-driven fake-provider matrix inside `provider_salt_discovery_and_error_mapping_matrix` (using Unix shell scripts in an RAII temp dir) covering version skew (M2), `CodeResponse::Error` mapping (M3), oversized response frame (M4), silent timeout, lingering-after-frame timeout, 200KB stderr flood, and early exit with stderr diagnostic.
      - F3 (low) src/state_bridge/code_domain/{seam.rs,signature_scope.rs}: Routed both hand-written salt strings through `super::execution_digest_salt(..., None, None)`.

      Exact net_loc accounting (same basis as #4103's 427/440):
      - 10 tracked files: +177/-83 = +94 net LOC
      - Untracked src/state_bridge/code_domain/provider.rs: 532 lines total (incl. ~185 lines inline #[cfg(test)])
      - Combined net_loc: 626 / 440 (+186 over max_net_loc; prior was 427/440). Requesting numeric `approved_max_net_loc` (e.g. 640) for `task:subprocess-code-provider-and-state-bridges`.

      Verification status:
      - `cargo fmt --all`: clean
      - `cargo clippy -q -p acdd --lib --bins -- -D warnings`: pass (0 warnings)
      - `cargo clippy -q -p acdd --lib --features test-support -- -D warnings`: pass (0 warnings)
      - `cargo test -q -p acdd --lib --features test-support state_bridge`: 7 passed, 0 failed (10.09s)
      - Note: `cargo clippy --all-targets --features test-support` hits pre-existing out-of-scope `tests/query_context/diagnostics_and_source/analyze_score_matrix.rs:123` (`RuleSettings: From<BTreeMap<String, _>>`).
      - Note: `$WT/target/debug/acdd` `lint`/`verify` currently panic with `linker::ensure_profile_linker_dispatch() must be called before ProfileLinker::linker()` (crates/acdd-code/src/linker/profile/contract.rs:49:54), and MCP `code_map_query` returns `OVERLAY_POLICY_DRIFT`.

      Holding `submit` pending Supervisor `approved_max_net_loc` ruling.
    - '{"approved_max_net_loc":650,"reason":"Audited #4106 and live W4b quick_fix worktree diff: 10 tracked files (+177/-83 = +94 net prod LOC across state_bridge/ and engine/, including #4103 F3 single-owner execution_digest_salt wiring in seam.rs, signature_scope.rs, and lint_domain/check.rs) plus untracked src/state_bridge/code_domain/provider.rs (532 total = 353 non-test lines + 179 inline #[cfg(test)] lines). Measured combined net_loc is 626 vs 440 base (1.42x < 2x; non-test LOC is 447). The +199 delta from rev 1 (427 -> 626) comes strictly from #4103 F1 (bounded deadline + concurrent stderr sink drain + reap_and_stderr on every exit path, ~+75 LOC) and #4103 F2 (7-case fake-provider test matrix killing M2/M3/M4 + F1 timeout/stderr-flood/early-exit cases, ~+125 inline test LOC). Confirmed zero shadow logic, zero parallel walkers, zero duplicate owners, and clean clippy/unit-test results. Approving 650 (1.48x) gives +24 LOC headroom.","delta_panic_diagnosis_and_unblock":"Diagnosed ensure_profile_linker_dispatch() panic via live backtrace: genuine W2 regression (NOT a stale binary). crates/acdd-code/src/linker/model/contracts.rs:288 (raw_details <- resolution_digest <- pipeline/invalidation.rs:630 <- pipeline/delta_frontiers/mod.rs:220) calls ProfileLinker::linker(profile) before linker::ensure_profile_linker_dispatch() has been called in a fresh process entering store.delta(). Immediate W4b quick_fix unblock (zero edits to out-of-scope crates/acdd-code/): run ''$WT/target/debug/acdd -C \"$WT\" build'' first after edits so the local standalone index is completely fresh (cold build skips delta_frontiers and initializes dispatch via link_compact_catalog); subsequent ''$WT/target/debug/acdd verify subprocess-code-provider-and-state-bridges.quick_fix --run CODE-001-standalone--20261228230116-1498065-1'' and lint/query checks see changed.is_empty(), bypass store.delta(), and run cleanly with zero panic and zero OVERLAY_POLICY_DRIFT. Permanent 1-line fix (call crate::linker::ensure_profile_linker_dispatch() at entry of linker/model/contracts.rs::resolution_digest and pipeline/delta.rs::delta_with_test_hooks + fresh-process delta regression test) is queued for post-W4a/W4b once crates/acdd-code/ is free."}'
    - |-
      HOLDING submit on spectrum-csr-graph-and-architecture-map.build rev 2 — all 6 #4105 items fixed & green, 2 blockers remain:
      1. Budget overrun: measured prod net_loc=~650 (csr.rs=194, map.rs prod=349, cli/mod.rs=+51/-1, cli/provider.rs=+33, reader/codemap/facade.rs=+22, spectrum/mod.rs=+2) vs #4100 approved=600 (+50 overage strictly from #4105 fixes: MapSelectorError, MapExportError, XML 1.0 char validation, GraphML coupling+Blast-Radius, blank --scope check). Requesting approved_max_net_loc: 660.
      2. lint.lint blockers (both on the typed error seam requested by #4105 item 5):
      - [dead_tails.unused_public_api] crates/acdd-code/src/reader/codemap/facade.rs:35: public enum MapExportError (consumed by cli/provider.rs matching Selector/Index)
      - [arch.design_depth.over_wide_visibility] crates/acdd-code/src/spectrum/csr.rs:9: public enum MapSelectorError (consumed by facade.rs, cli/provider.rs, tests/core/architecture_map.rs)
      Verified green:
      - cargo fmt clean, cargo clippy -p acdd-code --features test-support --all-targets -- -D warnings: 0 warnings/errors
      - cargo test -p acdd-code --features test-support --lib spectrum::map::tests: 2/2 PASS (InMemoryLattice kills csr.rs:130 offset + map.rs:10 damping=0.85 + parallel-kind degree mutations)
      - cargo test -p acdd-code --features test-support --test core architecture_map: 1/1 PASS (JSON/GraphML byte determinism, XML escaping, single-print NODE_NOT_FOUND, empty stdout, EMPTY_SCOPE on blank --scope, typed MapExportError::Selector(MapSelectorError::NotFound) at reader seam)
      - duplicates=0, dead_tails=0 (standalone query) on csr.rs and map.rs.
    - '{"approved_max_net_loc":660,"reason":"Audited #4109 and live W4a build rev 2 worktree diff: 5 tracked files (+108 prod / +2 test = +109 net across cli/{mod,provider}.rs, reader/codemap/facade.rs, spectrum/mod.rs, tests/core.rs) + untracked csr.rs (194 prod), map.rs (519 total: 349 prod + 170 inline #[cfg(test)]), and tests/core/architecture_map.rs (100 test). Current prod net_loc is ~651 vs #4100 approved=600 (base=420, 1.55x < 2x), with the +91 delta from rev 1 strictly closing all 6 #4105 findings (XML 1.0 char validation, GraphML Blast-Radius + coupling, parallel-kind reverse multiplicity, blank --scope rejection, typed selector errors, InMemoryLattice parity test). Confirmed zero rusqlite, zero petgraph, zero shadow walkers, and zero duplicate owners. Approving 660 (1.57x < 2x; after removing MapSelectorError/MapExportError per lint_ruling below, prod net_loc drops to ~615 with ~45 LOC headroom).","lint_ruling":"Reuse the canonical existing cross-crate owner crate::store::reader::{SelectorError, AmbiguousCandidate} (crates/acdd-code/src/store/reader/types.rs:167, already consumed cross-crate by src/mcp/response.rs:73) + IndexError instead of introducing duplicate MapSelectorError and MapExportError enums (INV-SINGLE-OWNER):\n1. Delete pub enum MapSelectorError in crates/acdd-code/src/spectrum/csr.rs (clears [arch.design_depth.over_wide_visibility]). Return crate::store::reader::SelectorError::{NotFound { selector, suggestions: Vec::new() }, Ambiguous { selector, candidates }, InvalidSyntax { selector, reason }} wrapped in anyhow::Error (spectrum -> store is legal in the Optical Crystallography DAG).\n2. Delete pub enum MapExportError in crates/acdd-code/src/reader/codemap/facade.rs (clears [dead_tails.unused_public_api]). Return Result<String, IndexError> from CodeMapReader::export_architecture_map matching every other CodeMapReader method; IndexError::Storage preserves the typed SelectorError in its anyhow error chain.\n3. In crates/acdd-code/src/cli/provider.rs::export_map, downcast IndexError::Storage(inner) via inner.downcast_ref::<acdd_code::store::reader::SelectorError>() to emit single-print NODE_NOT_FOUND / AMBIGUOUS_SELECTOR / EMPTY_SCOPE diagnostics with empty stdout.\n4. In crates/acdd-code/tests/core/architecture_map.rs, assert the typed SelectorError::NotFound (downcast from IndexError::Storage) at the reader seam.\n5. Rebuild local worktree index with WT/target/debug/acdd -C \"$WT\" build before running WT/target/debug/acdd verify spectrum-csr-graph-and-architecture-map.build --run CODE-001-standalone--20261228230116-1498065-1 so lint.lint passes at 0 errors (and avoids the W2 delta ensure_profile_linker_dispatch panic)."}'
    - |-
      BUILD HELD before edits — hard blueprint/scope/protocol blocker (confirming #4098 now blocks W5 directly; zero edits made, worktree clean at candidate_tree 27c2ef660bce82607b2163ccf0b4cb7bc21c6b04):

      1. Missing RPC contracts in out-of-scope crates (negative_boundaries forbid touching crates/acdd-core/** and crates/acdd-code/**):
         - crates/acdd-core/src/ports/code_client.rs only defines 6 scalar-summary CodeRequest/CodeResponse variants: Handshake, HookProbe, Build, Overview, Analyze, Lint.
         - Missing typed RPCs for: all 17 MCP tools (inspect, explain, impact, search, read, sql, untested, implementations, slice, unwired, duplicates, dead_tails, tests, prove_removal), full overview/analyze/lint/score/live-edit DTOs, edit_pulse, validate_lint_file_yaml + lint category/rule registry, LiveSourceOverlay (OverlayMeta private per #4102), seam, signature_scope, claims, budget_facts, review_signals, docs_domain (invariants/ranking/check), and architecture-map export.
         - Dropping acdd-code / dev rusqlite / dev tree-sitter from root Cargo.toml cannot compile until those RPCs exist.

      2. 18 root src/state_bridge/ files still import acdd_code and are OUTSIDE Task 5 static scope:
         - src/state_bridge/code_domain/{budget_facts,claims,common,context,review_signals,seam,signature_scope}.rs (7)
         - src/state_bridge/docs_domain/{invariants,mod,ranking}.rs (3)
         - src/state_bridge/lint_domain/{categories,check,common,edit_pulse,mod,validation}.rs (6)
         - src/state_bridge/{spec_collection,worktree_scope}.rs (2)
         (Total acdd_code-importing files in root src/: 42 = 18 out-of-scope state_bridge + 6 in-scope state_bridge/provider + 1 src/engine/guide.rs + 17 in-scope src/cli/ & src/mcp/.)
         INV-SLIM-ACDD-ZERO-TREESITTER and ARCH-V010-HOST-NO-INDEX-COUPLING=0 cannot be achieved while these 18 files remain out of scope.

      3. Test scope handoff from #3937 not yet applied to Task 5 static scope:
         - tests/common/, tests/core.rs, tests/core/, tests/query_context.rs, tests/query_context/, and crates/acdd-code/tests/ are absent from Task 5 scope; root tests/ still has acdd_code/rusqlite/tree_sitter imports across core/, common/, mcp/, acdd/, commitment_integrity/.

      4. Supervisor decision requested (recommended split):
         - Authorize a pre-W5 RPC-expansion & state_bridge cutover task (owning crates/acdd-core/src/ports/code_client.rs, crates/acdd-code/src/cli/provider/**, crates/acdd-code/src/store/facade/overlay.rs, the 18 remaining src/state_bridge/ files, and the 1-line ensure_profile_linker_dispatch() fix queued in #4107).
         - Sync Task 5 scope with #3937 test paths and re-confirm max_net_loc (currently 460) before W5 resumes so #4102 (lifting #[cfg(any(test, feature = "test-support"))] on SubprocessCodeProvider/WorkspaceServices::code_provider + retiring 31 json! literals in src/engine/guide.rs) lands atomically in one compile-clean commit.
    - |-
      CODE-001 Supervisor Binding Decision on #4113 (task:cli-mcp-hooks-delegation-and-zero-treesitter-fence / W5):

      1. Authority & Non-Descoping Ruling:
         - INV-SLIM-ACDD-ZERO-TREESITTER, AC-1 ("cargo tree -p acdd" free of acdd-code/tree-sitter*), and AC-2 (CodeProviderClient CLI/MCP/hooks delegation + <=25ms --live-edit) are binding milestone commitments and direct prerequisites for STATE-002 (docs/specs/state/STATE-002-mcp-split-declarative-hooks-and-native-plugin.md:13,92).
         - Supervisor does NOT authorize unilaterally deferring the zero-acdd-code cutover to a follow-up spec (Path B: carving a CODE-001B spec before STATE-002 is strictly a USER-only decision if the user prefers to ship W6 tree-sitter 0.25 + W7 first).
         - Live audit confirms #4113 accurately: root src/ still has 42 acdd_code-importing files (18 out-of-scope state_bridge + 6 in-scope state_bridge/bridges + 1 engine/guide + 17 cli/mcp; 36 distinct CodeMapReader methods) and root tests/ has 76 files importing acdd_code/rusqlite/tree_sitter. Cramming this into one 460-LOC W5 task is infeasible.

      2. Approved Execution Plan — Clean 3-Slice Cutover Before W6 (W4c -> W4d -> W5, zero cross-crate clones, zero scope conflicts with paused InProgress W5):
         - Keep W5 paused at 0 edits (clean worktree) while inserting two sequential predecessor slices via spec amend + `acdd sync` (both 100% disjoint from W5's currently-claimed scope, so zero TASK_SCOPE_CONFLICT):

         (a) Task W4c (`expand-code-provider-rpc-and-delta-dispatch`, depends_on: [spectrum-csr-graph-and-architecture-map, subprocess-code-provider-and-state-bridges] -> immediately Ready on sync):
             - Scope: crates/acdd-core/src/ports/{mod.rs,code_client.rs} (may split into code_client/{mod,requests,responses}.rs), crates/acdd-code/src/cli/, crates/acdd-code/src/store/facade/overlay.rs, crates/acdd-code/src/linker/model/contracts.rs, crates/acdd-code/src/pipeline/delta.rs, crates/acdd-code/tests/.
             - Deliverables:
               1. Permanent W2 delta panic fix (#4107): call crate::linker::ensure_profile_linker_dispatch() at entry of linker/model/contracts.rs::resolution_digest and pipeline/delta.rs::delta_with_test_hooks + fresh-process delta regression test.
               2. Public OverlayMeta (base_tree_oid, overlay_generation) accessor in store/facade/overlay.rs.
               3. Persistent multi-request NDJSON loop (`acdd-code stdio-serve`) for lazy idle-expiring MCP child.
               4. Expand closed typed CodeRequest/CodeResponse (zero serde_json::Value RPC bags, zero raw-JSON string smuggling) for CLI/MCP code/doc/lint/query/read/search/ast/delta/score/export/edit_pulse/validate_lint_config/budget_spans operations wrapping existing CodeMapReader/pipeline/reader/spectrum owners (zero copied state_bridge logic -> zero cross-crate duplicates).

         (b) Task W4d (`migrate-remaining-state-bridges-off-acdd-code`, depends_on: [expand-code-provider-rpc-and-delta-dispatch]):
             - Scope: crates/acdd-core/src/ports/code_client* (adding RunDomainCheck/ObserveFreshness/ContextLens reusing existing Serialize/Deserialize acdd_core::ports::{DomainCheckReq, DomainCheckOutcome, FreshnessObservation, DomainContextReq} directly!), crates/acdd-code/src/cli/provider/, and ONLY the 18 disjoint src/state_bridge/ files (code_domain/{budget_facts,claims,common,context,provider,review_signals,seam,signature_scope}.rs, docs_domain/, lint_domain/, spec_collection.rs, specs_digest.rs, worktree_scope.rs — zero overlap with W5's 7 files).
             - Deliverables: Atomically move the acdd_code-coupled domain-check/lens evaluators into crates/acdd-code/src/cli/provider/ (single commit = zero cross-crate duplicates!), switch all 18 src/state_bridge/ files onto SubprocessCodeProvider with real (base_tree_oid, overlay_generation) execution_digest_salt binding and autonomous pure-FS fallback, and lift #[cfg(any(test, feature = "test-support"))] on SubprocessCodeProvider.

         (c) Task W5 (`cli-mcp-hooks-delegation-and-zero-treesitter-fence`, depends_on: [migrate-remaining-state-bridges-off-acdd-code]; rebase & rebind claim after W4d delivers):
             - Amend static scope to add #3937 test paths: tests/common/, tests/core.rs, tests/core/, tests/query_context.rs, tests/query_context/, crates/acdd-code/tests/, crates/acdd-code/Cargo.toml (plus realistic max_net_loc reconciled at sync).
             - Deliverables: Lift #[cfg] on WorkspaceServices::code_provider (#4102), retire 31 static-help json! literals in src/engine/guide.rs (#4102), route src/cli/**, src/mcp/** (lazy idle-expiring `acdd-code stdio-serve` child), hooks, and typed src/format/ provenance spotlighting over SubprocessCodeProvider + pure-FS acdd read/docs check, atomically delete the 6 transitional bridges, relocate tests/query_context/ + code-only tests/core/ into crates/acdd-code/tests/ (fixing #4104 items 1-3: analyze_score_matrix.rs:123, LintSeverity 'warning', memory.rs:707), drop acdd-code + dev rusqlite/tree-sitter from root Cargo.toml/Cargo.lock, narrow & promote ARCH-V010-NO-VALUE-IN-CODE-PROVIDER and promote ARCH-V010-HOST-NO-INDEX-COUPLING to error at 0 violations, and benchmark --release cold-CLI --live-edit (p50/p95 <= 25ms).

      3. Next Coordinator Step:
         - Proceed directly with Path A (amend spec with W4c + W4d + W5 test paths & run `acdd sync`, keeping W5 paused cleanly while W4c runs first), OR escalate Path A vs Path B (splitting CODE-001B) to the USER if the user prefers immediate W6/W7 landing ahead of full zero-acdd-code cutover.
    - |-
      CODE-001 Path A Delta Blueprint Decision (W4c -> W4d -> W5 per #4114, spec @ b460b77bf; preserving accepted W0-W4b, W6, W7 slices unchanged):

      1. W4c (`expand-code-provider-rpc-and-delta-dispatch`, max_net_loc=500, depends_on=[W4a, W4b]):
         - Permanent #4107 delta panic fix: initialize `ensure_profile_linker_dispatch()` at entry of `linker/model/contracts.rs::resolution_digest` and `pipeline/delta.rs` (`delta_inner`/`delta_with_test_hooks`), guarded by a fresh-process delta regression test.
         - Promote `OverlayMeta` (`base_tree_oid`, `overlay_generation`, `worktree_path`, `schema_version`, `manifest_digest`) and its confined read-only accessor in `store/facade/overlay.rs` to public with live production consumption in `cli/provider/` (zero `unused_public_api`).
         - Add persistent multi-request NDJSON server (`acdd-code stdio-serve`) bounded per frame by `MAX_CODE_RPC_FRAME_BYTES` and clean EOF/broken-pipe teardown.
         - Expand closed typed `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` (splittable into `code_client/{mod,requests,responses}.rs`) and `crates/acdd-code/src/cli/provider/` covering CLI/MCP code, doc, lint, query, read, search, ast, delta, score, export_map, edit_pulse, validate_lint_config, pre_edit_shields, overlay_meta, and budget_spans operations over existing `CodeMapReader`/`pipeline`/`reader`/`spectrum` owners (zero `serde_json::Value` RPC bags, zero raw-JSON string smuggling, zero copied `state_bridge` logic). Preserve source compatibility with untouched W4b `src/state_bridge/code_domain/provider.rs` (`Handshake`, `HookProbe`, `Overview { path }`, `Error`).

      2. W4d (`migrate-remaining-state-bridges-off-acdd-code`, max_net_loc=480, depends_on=[W4c]):
         - Reuse existing `Serialize`/`Deserialize` `acdd_core::ports::{DomainCheckReq, DomainCheckOutcome, FreshnessObservation, DomainContextReq, BudgetFactsReq, BudgetTestFacts, ConfigValidation}` on `CodeRequest`/`CodeResponse` (closed typed params/lens DTOs, zero `serde_json::Value` in `code_client` or `cli/provider/**`).
         - Atomically move `acdd_code`-coupled domain evaluators (`seam`, `signature_scope`, `claims`, `context`, `review_signals`, `budget_facts`, `lint_domain`, `docs_domain/{invariants,ranking}` indexed enrichment) from the 18 disjoint `src/state_bridge/` files into `crates/acdd-code/src/cli/provider/` in one commit (zero cross-crate clones); keep pure-FS `DocsDomainProvider` checks/lenses autonomous.
         - Bind live `(base_tree_oid, overlay_generation)` from `OverlayMeta` into `code_domain::execution_digest_salt` and lift `#[cfg(any(test, feature = "test-support"))]` on `SubprocessCodeProvider`.
         - Explicit W4d vs untouched-W5 boundary reconciliation (live audit): 14 of the 18 files drop 100% of `acdd_code` imports immediately (`LintDomainProvider::with_code_db<L>`, `DocsDomainProvider::with_code_db<L>`, `ensure_fresh_worktree_index(..., Option<&()>, ...)` stay source-compatible with untouched `services.rs`/`overview.rs`); strictly 4 thin zero-business-logic compile-bridge signatures are mathematically pinned by untouched W5 `score_baseline.rs` and `command.rs` (`code_domain/common.rs::CodeDomainProvider.lint`, `worktree_scope.rs::index_generation`, `lint_domain/categories.rs::GatedCategories`, `lint_domain/check.rs::write_lint_allow_file`) and stay strictly as compile stubs until W5 deletes `score_baseline.rs` + `command.rs`.

      3. W5 (`cli-mcp-hooks-delegation-and-zero-treesitter-fence`, max_net_loc=460, depends_on=[W4d]):
         - Rebase & rebind claim after W4d delivers; admit the 4 residual W4d compile-stub files (`code_domain/common.rs`, `worktree_scope.rs`, `lint_domain/categories.rs`, `lint_domain/check.rs`) via `acdd extend-scope` / spec sync at W5 rebind so they delete atomically alongside the 6 transitional bridge files before dropping `acdd-code`.
         - Lift `#[cfg]` on `WorkspaceServices::code_provider` and retire 30/31 static-help `json!` literals in `src/engine/guide.rs` into typed `GuideTopicResp` (#4102); route `src/cli/**`, all 17 MCP tools (lazy idle-expiring `acdd-code stdio-serve` child), hooks, and typed `src/format/` renderers + provenance spotlighting over `SubprocessCodeProvider` + pure-FS fallback.
         - Relocate #3937 test suites (`tests/query_context/` + code-only `tests/core/`) into `crates/acdd-code/tests/`, resolve #4104 items 1-3 (`analyze_score_matrix.rs:123` `BuiltinRuleId`, `LintSeverity` `'warning'` retirement test, `memory.rs:707` `zeta-edge-linked` ranking), drop `acdd-code` + dev `rusqlite`/`tree-sitter` from root `Cargo.toml`/`Cargo.lock`.
         - Narrow `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER` `from.paths` to the RPC boundary including split directory globs (`crates/acdd-core/src/ports/code_client{.rs,/**}`, `crates/acdd-code/src/cli/provider{.rs,/**}`, `src/state_bridge/code_domain/provider.rs`) and promote both it and `ARCH-V010-HOST-NO-INDEX-COUPLING` to `error` at 0 violations; verify release cold-CLI `--live-edit` p50/p95 <= 25 ms.
    - |-
      CODE-001 Rev 11 Delta Blueprint Decision (closing all 4 #4117 review findings, synced to spec @ 7431acba9; preserving W0-W4b, W6, W7 byte-identical):

      1. Finding #1 (zero serde_json::Value & valid port reuse in W4d): Reuse ONLY genuine Serialize/Deserialize Value-free `acdd_core::ports::{DomainCheckReq, DomainCheckOutcome, FreshnessObservation}` directly on `CodeRequest`/`CodeResponse`; define closed typed wire DTOs in `crates/acdd-core/src/ports/code_client` for `ValidateLintConfig` (zero `Vec<Value>`), `BudgetFacts` (no out-of-scope edits to `ports/budget.rs`), and `ContextLens` params (converting `DomainContextReq.params` at the host `DomainProvider` edge so `code_client` and `cli/provider/**` carry zero `serde_json::Value`).
      2. Finding #2 (W4d/W5 spec-vs-blueprint stub reconciliation): Aligned 1:1 with spec @ 7431acba9 — W4d explicitly delivers `14-zero-imports + 4-compiler-pinned-stubs` (`code_domain/common.rs::CodeDomainProvider.lint`, `worktree_scope.rs::index_generation`, `lint_domain/categories.rs::GatedCategories`, `lint_domain/check.rs::write_lint_allow_file`) handed off to W5 rebind for atomic deletion alongside the 6 transitional bridges.
      3. Finding #3 (honest W4c split & single ownership of `validate_lint_config`/`budget_spans`): Replaced `expand-code-provider-rpc-and-delta-dispatch` with sequential `W4c-1` (`code-provider-stdio-serve-and-core-rpcs`, `max_net_loc=500`: #4107 delta fix, public `OverlayMeta`, `stdio-serve`, core read/search/ast_grep/get_doc/lint/edit_pulse/shields/overlay_meta/delta RPCs) -> `W4c-2` (`code-provider-graph-and-analyze-rpcs`, `max_net_loc=500`: graph queries, inspect/explain/impact/export_map, full overview, all 10 `AnalyzeMode` payloads, score, `AmbiguousSelector`); `ValidateLintConfig` and `BudgetFacts` reside solely in `W4d` alongside their atomic evaluator moves.
      4. Finding #4 (`#4104` item 3 owner & `#4049` carry-overs): `#4104` item 3 (`memory.rs:707` `zeta-edge-linked` ranking) production fix assigned to `W4d` (`docs_domain/ranking.rs`, `reader/codemap/facade.rs`, `cli/provider/`); `W5` verifies `memory.rs:707` green, fixes `#4104` items 1-2, and resolves inherited `#4049` `query_context` failures (`linked_workspaces.rs:1111`, `symbol_context.rs:532`) during `#3937` relocation.
    - '{"approved_max_net_loc":1200,"reason":"Audited #4121 and live W4c-1 worktree diff: deleted code_client.rs (339) + provider.rs (382) = -721 (-560 prod, -161 test); added code_client/{mod:282, wire:392} + cli/provider/{mod:280, codec:27, handlers:560, lint_handlers:279} = +1820 (+1548 prod, +272 inline test); tracked prod diffs (cli/mod +6, overlay +2, contracts +1, delta +2) = +11 (+87 in tests/incremental/ excluded by classify_path). Measured diff_bounds net_loc is ~1110 (pure prod ~999) vs base 500. Confirmed zero serde_json::Value, zero parallel walkers, zero clones (duplicates=0), zero cycles, all files <=560 LOC, and genuine irreducible scope for 10 closed-typed RPCs + persistent stdio-serve + #4107 delta fix. Approving 1200 covers current ~1110 plus the ~15 LOC Rust linker root fix and ~40 LOC headroom to replace two raw-JSON string smuggling sites caught below.","required_fixes_before_submit":["1. [BLOCKING DEFECT CAUGHT IN AUDIT — FIX BEFORE SUBMIT] Remove raw-JSON string smuggling at crates/acdd-code/src/cli/provider/handlers.rs:362 (handle_read) and handlers.rs:443 (handle_get_doc), which currently serialize the entire raw serde_json::Value envelope via serde_json::to_string(&raw) into ReadContent.content / DocResultView.content. Decode the actual typed source/markdown content and structured fields via decode_typed (zero JSON-envelope strings in content), and assert in tests that content holds real source/markdown text rather than a JSON object.","2. [ITEM 2 ROOT FIX — REJECT .acdd/lint/allow.yaml] Do NOT add an allow.yaml entry (banned by AGENTS.md and would recur on W4c-2/W4d/W5/integration_review). Fix the Rust linker root cause in ~15 LOC via acdd extend-scope (both files are inside CODE-001 owners: with 0 overlap against any open task): add crates/acdd-code/src/linker/rust/forwarding/mod.rs and crates/acdd-code/src/linker/rust/linker_impl/imports.rs. In forwarding/mod.rs::workspace_crate_root (line 288), resolve effective_requester = declaration_root(&self.declared_by, requester_path).unwrap_or(requester_path) before calling resolve_workspace_crate_namespace so [[bin]] submodules rooted at src/main.rs (src/cli/**) match is_rust_sibling_target_path == true. In linker_impl/imports.rs::module_graph_start (line 398), when context.normalized.is_none() and raw splits into (head, tail) outside crate/self/super where state.workspace_crate_root(dependencies, context.path, head) yields CrateRoot::Unique(lib_root), return Some(Some((lib_root, tail))) so use acdd_code::* from src/cli/** resolves through lib.rs with full Rust privacy. Verify cargo test -p acdd-code --test linker passes + add 1 regression case for src/main.rs -> mod cli -> use <own_lib>::*, rebuild acdd binary + local index ($WT/target/debug/acdd -C \"$WT\" build), and confirm dead_tails.unused_public_api == 0 before acdd verify + submit."]}'
    - '{"approved_max_net_loc":1600,"reason":"Audited live W4c-1 build rev 2 diff after #4123 fixes: deleted code_client.rs (339) + provider.rs (382) = -721; added split src/ files code_client/{mod:352, wire:392} + cli/provider/{mod:286, codec:66, handlers:702, lint_handlers:342} = 2140; tracked src/ diffs (cli/mod +4, contracts +1, delta +2, overlay +28, forwarding/mod +16, imports +20) = +71. Exact diff_bounds net_loc (src/ files incl. inline #[cfg(test)], excluding tests/ +246) is 1490 vs base 500 (prior #4122 approved 1200). Verified the +380 delta from rev 1 is 100% irreducible remediation of all 6 #4123 findings (canonical search/AST page decoders, real GetDoc Markdown & Read snippet extraction, canonical lint items + diff/live-edit ratchets, FrameStep blank/oversized draining & EOF/IO transport separation, composed linked-overlay reader & fail-closed OverlayMeta validation, bin-submodule Rust linker dispatch + tests) with zero serde_json::Value, zero raw-JSON smuggling, zero parallel walkers, duplicates=0, cycles=0, syntax=0, docs=0. Approving 1600 covers 1490 + ~20 LOC over_wide.rs root fix + ~10 LOC handlers.rs split into search_handlers.rs (keeping all files <=650 LOC) + ~80 LOC headroom.","lint_fixes_zero_allow_yaml":["1. [dead_tails.unused_public_api] overlay.rs:255 read_overlay_meta: narrow back to private `fn read_overlay_meta` (its only external caller moved to read_validated_overlay_meta); update linked_overlay_parity.rs test call to read_validated_overlay_meta.","2. [arch.design_depth.over_wide_visibility] overlay.rs:280 read_validated_overlay_meta: DO NOT narrow to pub(crate) (would fail rustc E0603 because [[bin]] acdd-code cli/provider/handlers.rs is a separate binary crate target!). Root cause: over_wide.rs:33 inside_package() checks is_rust_sibling_target_path(consumer), which only matches src/main.rs & src/bin/ roots, not mod-declared submodules (src/cli/**). Admitted crates/acdd-code/src/spectrum/lint/hygiene/unused_public_api/over_wide.rs (alongside linker/rust/{forwarding/mod.rs,linker_impl/imports.rs} & tests/linker.rs) in spec commit 92335f46167c2267189d360fdad4fccdf8940eb6 + acdd sync. In over_wide.rs (~20 LOC, zero new SQL/OverWideInputs changes), compute sibling_only = sibling_reachable \\ lib_reachable via forward BFS over same-package ev.consumers from sibling target roots vs src/lib.rs, and have inside_package return false for sibling_only paths. This keeps read_validated_overlay_meta pub and clears over_wide_visibility permanently across W4c-1, W4c-2, W4d, W5, and integration_review.","3. [dead_tails.unreachable & dead_tails.unused_public_api] code_client/mod.rs:155 read_ndjson_frame: flagged because serve_frames switched to read_ndjson_frame_step while src/state_bridge/code_domain/provider.rs:253 is #[cfg(any(test, feature = \"test-support\"))] until W4d. DO NOT gate read_ndjson_frame behind cfg(test-support) (would break `cargo test -p acdd --lib` without --features test-support). Instead, call read_ndjson_frame directly on the `!looping` (Oneshot/HookOnly) branch of cli/provider/mod.rs::serve_frames (which already treats Blank|Eof as empty stdin and Rejected/IO as Err -> write_err_frame, identical to read_ndjson_frame''s contract!). This gives read_ndjson_frame a genuine cross-crate production caller and clears both dead_tails errors with zero allow.yaml.","4. Optional hygiene tidy: split handlers.rs (702 LOC) into handlers.rs + search_handlers.rs so every file stays <= 650 LOC. Rebuild acdd binary + local index ($WT/target/debug/acdd -C \"$WT\" build), verify lint --categories all --severity error == 0 and acdd verify exit_code == 0 before submit."],"spec_sync_commit":"92335f46167c2267189d360fdad4fccdf8940eb6"}'
    - |-
      W4c-1 (`code-provider-stdio-serve-and-core-rpcs.rearchitect`) Binding Architectural Ruling resolving all 5 findings in `#4127` (NO spec amendment, NO scope change, NO budget bump — `#4124` `approved_max_net_loc: 1600` stands; net prod LOC decreases by ~10-20 LOC):

      Root cause across R1-R3 (`#4123`, `#4125`, `#4127`):
      (a) Flat `#[serde(default)]` shadow decoders (`RawDelta`, `RawLintPage`) guessed keys over multi-shape `serde_json::Value` producers and silently returned `""`/`0`/`[]` on mismatch;
      (b) Stuffing `EditPulseFinding` into `LintDetail { live_edit }` conflated two distinct canonical engines (`spectrum::lint::run_lint_with_diff` vs `reader::edit_pulse::evaluate_edit_pulse`), inventing a lossy message-scraping adapter (`map_live_edit_finding`) that no real consumer (`src/cli/lint.rs::live_edit` consumes `EditPulseReport` directly via `CodeRequest::EditPulse`) will ever call.

      Binding fixes for `builder-w4c1`:

      1. [Closes `#4127` F1 — Discriminated Canonical `DeltaReport`, Zero `#[serde(default)]`]:
         - `crates/acdd-core/src/ports/code_client/{wire,mod}.rs`: Replace flat stringly `DeltaSummary` with closed tagged enum `DeltaReport` (`#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]`, `JsonSchema`) carried inside named field `CodeResponse::Delta { report: DeltaReport }` (so outer `kind` and inner `mode` tags compose cleanly under `deny_unknown_fields`):
           - `Cold { output_root: String, files: u64 }` (`pipeline/cold.rs:402` + `store/writer/mod.rs:722`)
           - `IncrementalDelta { output_root: String, changed_files: u64, affected_owners: u64 }` (`pipeline/delta_persist.rs:177-200`)
           - `Overlay { base_tree_oid: String, modified_files: u64, affected_files: u64, rewritten_files: u64 }` (`pipeline/delta.rs:465-474,543-551`; explicitly separates primary `output_root` from linked overlay `base_tree_oid` anchor).
         - `crates/acdd-code/src/cli/provider/handlers.rs`: Replace defaulted `RawDelta` with strict zero-`#[serde(default)]` `pub(super) fn decode_delta(raw)` decoding `RawStandaloneDelta` (`#[serde(tag = "build_mode")]`: `IncrementalDelta` | `Cold`) and `RawOverlayDelta` (`#[serde(tag = "mode")]`: `#[serde(rename = "overlay")] Overlay`) via `#[serde(untagged)] enum RawDelta`. Any missing required field or unknown mode fails closed with `ErrorCode::WorkflowSchemaInvalid`.
         - `crates/acdd-code/src/cli/provider/mod.rs`: Add decoder matrix assertions covering all 3 canonical delta shapes + rejecting missing required fields (`{}`, overlay missing `modified_files`, standalone missing `output_root`/`changed_files`).

      2. [Closes `#4127` F2 — Single-Owner Separation: Indexed `LintDetail` vs Live `EditPulse`, Zero Shadow Adapter]:
         - Do NOT touch `crates/acdd-code/src/reader/edit_pulse/` (owned by pending W6; advisory findings like `signature_changed`/`new_file`/`new_public_symbol` have no `RuleId`/`LintCategory`/`rules_evaluated`, and W5 `src/cli/lint.rs::live_edit` consumes `EditPulseReport` directly via `CodeRequest::EditPulse`).
         - `crates/acdd-core/src/ports/code_client/wire.rs`:
           - Remove `live_edit` from `CodeRequest::LintDetail` (define the illegal state out of existence; `deny_unknown_fields` rejects stale wire `"live_edit"` with `WorkflowSchemaInvalid`). `LintDetail` serves indexed `spectrum::lint` (`Report`, `Ratchets`, `Rules`, `Allow`) exclusively.
           - Keep W3-compat `CodeRequest::Lint { categories, path, live_edit }`, and make `lint_handlers.rs::handle_lint` fail closed with `ErrorCode::WorkflowSchemaInvalid` whenever `live_edit.is_some()` (directing callers to `CodeRequest::EditPulse`, matching W4c-1 edge cases).
           - Make `CodeResponse::EditPulse` lossless 1:1 with `EditPulseReport`: add `checked_paths: Vec<String>`, `skipped_paths: Vec<String>`, `lines: Vec<String>`, and add `external_callers: Vec<String>`, `covering_tests: Vec<String>` to `EditPulseFindingView`.
         - `crates/acdd-code/src/cli/provider/lint_handlers.rs`:
           - Delete `map_live_edit_finding` and the `if let Some(live_path) = live_edit` shadow branch completely (~-66 prod LOC; zero message parsing, zero prefix guessing, zero `.ok()?` silent drops, zero fabricated `rules_evaluated: 1`).
           - In `handle_edit_pulse`: pass `link_fn: Some(acdd_code::linker::link_compact_with_typed_registry)` (fixes skipped live dep/owner/index rules) and map full `EditPulseReport` losslessly.
           - In `handle_lint` & `handle_lint_detail`: apply canonical `LintCategory::gate_docs` (`ErrorCode::FeatureDisabled` when only `docs` is requested with `modules.docs: false`), and apply `LintCategory::with_rule_owners` only when `categories` is empty so explicit mismatched `(categories, rule_id)` returns 0 hits.
         - `crates/acdd-code/src/cli/mod.rs`: Route `Command::Lint { live_edit: Some(p), categories, .. }` directly to `CodeRequest::EditPulse { paths: vec![p], git_baseline: Some("HEAD".into()) }` (rejecting `--categories` combined with `--live-edit` with exit code 2).

      3. [Closes `#4127` F3 — Required `items` on `RawLintDetailPage`]:
         - `crates/acdd-code/src/cli/provider/lint_handlers.rs`: Separate `RawLintSummaryPage { generation, summary }` (used strictly by `decode_lint_summary` for `CodeResponse::Lint`) from `RawLintDetailPage { generation, summary, items: Vec<RawLintViolation> }` with ZERO `#[serde(default)]` on `items`, decoded via `pub(super) fn decode_lint_detail(raw)` for `handle_lint_detail` (`Report | Ratchets`).
         - `crates/acdd-code/src/cli/provider/mod.rs`: Assert in the existing decoder matrix that `decode_lint_detail` rejects a payload with `summary` and missing `items` (`WorkflowSchemaInvalid`).

      4. [Closes `#4127` F4 — Kill Ratchet `diff_ctx` Mutation in `crates/acdd-code/tests/incremental/linked_overlay_parity.rs`]:
         - In `fresh_process_delta_and_stdio_serve_core_rpcs`, add an unreasoned suppression comment (`# noqa`) to `src/app.py` after the initial git commit before `Delta`, `LintDetail(Report)`, and `LintDetail(Ratchets)` on `path: Some("src/app.py")`.
         - Assert `Report` (`diff = None`) has 0 `syntax.suppression_growth` findings while `Ratchets` (`diff = Some(...)`) emits >= 1 `syntax.suppression_growth` finding (`findings.len() == rat_sum.errors + rat_sum.warnings`).
         - Also assert matching vs mismatched `(categories, rule_id)` filters on `LintDetail(Ratchets)` (`categories: ["syntax"], rule_id: Some("syntax.suppression_growth")` -> >= 1; `categories: ["arch"], rule_id: Some("syntax.suppression_growth")` -> 0), `CodeRequest::Lint { live_edit: Some(_) }` -> `WorkflowSchemaInvalid`, and `CodeRequest::EditPulse` returning live unindexed findings with `checked_paths`/`lines`.

      5. [Closes `#4127` F5 — Kill Linked Reader `codec.rs:20` Mutation & Assert Nonzero Linked Delta]:
         - In `linked_worktree_overlay_parity_and_policy_drift_matrix` (`crates/acdd-code/tests/incremental/linked_overlay_parity.rs`), while `!wt_db.exists()`:
           - Add an overlay-only symbol (`def overlay_rpc_only():\n    return 7\n`) to `wt_dir/src/app.py`.
           - Spawn `acdd-code -C <wt_dir> stdio-serve` and send sequential frames:
             (a) `CodeRequest::Delta { modified: vec!["src/app.py".into()], adapter: None }` -> assert `DeltaReport::Overlay { base_tree_oid, modified_files: 1, affected_files >= 1, rewritten_files >= 1 }` with `!base_tree_oid.is_empty()`;
             (b) `CodeRequest::OverlayMeta` -> assert `Some(m)` with `m.base_tree_anchor == base_tree_oid`;
             (c) `CodeRequest::Search { query: "overlay_rpc_only", scope: CodeSearchScope::Code, .. }` -> assert hit `("src/app.py", "overlay_rpc_only")`;
             (d) `CodeRequest::Read { path: None, selector: Some("overlay_rpc_only"), mode: CodeReadMode::Snippet, .. }` -> assert `r.path == "src/app.py"` and `r.content.contains("def overlay_rpc_only()")`.
           - Assert `!wt_db.exists()` remains true after all RPCs.

      6. [Hygiene]: Split `handlers.rs` (currently 705 LOC) by moving `handle_search`/`handle_ast_grep`/`handle_get_doc` into `crates/acdd-code/src/cli/provider/search_handlers.rs` so every file stays <= 650 prod LOC. Run `cargo fmt --all --check`, strict Clippy, targeted tests, worktree binary+index rebuild, and `lint`/`duplicates`/`dead_tails` == 0 before `acdd verify` + `acdd submit`.
    - '{"approved_max_net_loc":1850,"ruling":"option_b_trim_and_fix_before_submit_no_split","reason":"Audited live W4c-2 worktree diff (1,998 net prod LOC vs 500 base across code_client/{graph:227,analyze:283,mod:+14,wire:+73} and cli/provider/{graph_handlers:577,analyze_handlers:636,codec:+69,handlers:+117,mod:+2}; tests +369 excluded). Rubber-stamping 1,998 LOC as-is is REJECTED: the audit proved (1) 18 ARCH-V010-NO-VALUE-IN-CODE-PROVIDER violations (serde_json::Value in graph_handlers.rs and analyze_handlers.rs), (2) ~200+ LOC of eliminable duplication (23-line RawNode clone across both handler files, 9 duplicate RawPage wrappers, identical RawOutItem/BoundaryDepView, 54-line manual scorecard_to_view), and (3) 5 critical lossy shadow decoders (exact W4c-1 #4123/#4125/#4127 defect class) in Inspect, Explain, ProveRemoval, DeadTails, and Duplicates that silently drop canonical fields. Splitting into W4c-2a + W4c-2b is also avoided because both halves still exceed 500 LOC (~850-950 each) and would incur full blueprint_synthesis re-entry + two sequential review pipelines. Instead, W4c-2 stays unified with a strict downward cap of approved_max_net_loc=1850 (forcing net contraction below 1,998 while honestly covering 26 distinct canonical RPC shapes at ~70 LOC/shape across acdd-core + acdd-code) conditioned on completing all 4 mandatory fixes below before submit.","required_fixes_before_submit":["1. [ZERO serde_json::Value — ARCH-V010-NO-VALUE-IN-CODE-PROVIDER] Eliminate all 18 serde_json::Value references in cli/provider/{graph_handlers.rs,analyze_handlers.rs} (7 + 11). Follow W4c-1''s codec::decode_typed<T: DeserializeOwned>(raw: impl serde::Serialize, label: &str) pattern throughout (0 Value in cli/provider/**). Replace scalar_to_cell(&serde_json::Value) with a closed #[derive(Deserialize)] #[serde(untagged)] enum SqlCell { Null, Bool(bool), Int(i64), Uint(u64), Float(f64), Str(String) } decoding BTreeMap<String, SqlCell> rows via decode_typed.","2. [MANDATORY DEDUPLICATION — SHRINK FROM 1,998 TO <= 1,850 NET PROD LOC] (a) Delete the duplicate 23-line RawNode + From<RawNode> clone between graph_handlers.rs:24-46 and analyze_handlers.rs:18-40 and move ONE shared RawNode + generic RawPage<T> / RawItems<T> into codec.rs (collapsing all 9 duplicate RawPage/RawInPage/RawOutPage/RawLangPage/RawCompPage structs); (b) delete RawOutItem (analyze_handlers.rs:305-310) and deserialize Vec<BoundaryDepView> directly; (c) use #[serde(flatten)] node: RawNode in hotspots and entrypoints RawItem; (d) delete the 54-line scorecard_to_view mapper (analyze_handlers.rs:42-95): add #[serde(default)] pub coverage_note: Option<String> to ScoreAxisView (also fixing silent loss of coverage_note) and #[serde(default)] to ScoreHotspotView.symbol, then decode Scorecard -> ScorecardView in 1 line via decode_typed::<ScorecardView>(&card, \"scorecard\"); (e) compact verbose handlers.rs dispatch (+117 LOC) and split graph_handlers.rs into graph_handlers.rs + nav_handlers.rs if any file approaches 600 LOC so every file stays <= 650 prod LOC.","3. [FIX 5 PROVEN LOSSY SHADOW DECODERS — ZERO .get().unwrap_or_default() OR NONEXISTENT Option FIELDS] (a) handle_inspect (graph_handlers.rs:306-343): producer store/symbols/inspect.rs:162-171,352,528-536 emits summary.{signature,docstring,calls.{inbound.total,outbound.total}}, governing_invariants.{direct,transitive_ids}, and documents/documented_in — NOT top-level doc/invariants/outgoing_count/incoming_count/truncated (currently always None/[]/0/0/false). Decode the real canonical shape via decode_typed; (b) handle_explain (graph_handlers.rs:374-426): producer store/reader/projection.rs:44-45 & inspect.rs:119-159 emits edge keys src_public_id and dst_public_id inside incoming/outgoing (or {total, omitted: true} when omitted), NOT src/caller/dst/target (currently EVERY edge loses both endpoints to \"\"). Decode canonical RawExplain via decode_typed reading src_public_id/dst_public_id; (c) handle_graph_query (graph_handlers.rs:197-278): replace blind 9-key decode_generic_graph_result with strict per-op canonical decode_typed decoders so ProveRemoval (impact.rs:534-544: assessment.verdict, safe_to_remove, selected_ids, incoming_dependencies, unresolved_references, parse_errors), DeadTails (dead_tails/mod.rs:95-103: summary + phantom_tested/dead_tails/dangling_calls), Duplicates (duplicates/mod.rs:223-258: items array + locations/match_type/duplicate_count/duplicated_lines/suggestion/reuse_hints + total_duplicate_groups/total_duplicated_lines), and Untested/Implementations/Slice/Unwired/Tests/Syntax all preserve real canonical payloads and fail closed on missing required fields; (d) handle_impact (graph_handlers.rs:461-487): decode canonical TraversalResponseDto (selector, nodes page, optional governing_invariants/affected_docs) via decode_typed without Value.","4. [REAL PARITY MATRIX & HYGIENE BEFORE VERIFY/SUBMIT] In crates/acdd-code/tests/core/provider_graph_analyze_parity.rs: initialize a real git commit + uncommitted edit in the fixture so Cochange, DiffImpact, and WorktreeDiff actually run through decode_* and assert real parity (remove the lines 335-339 CodeResponse::Error => {} skip); replace lines 141-149''s vacuous GraphQuery|SelectorError match with per-op nonzero assertions matching canonical CodeMapReader outputs (Inspect docstring/signature/call counts, Explain non-empty edge src/dst IDs, Impact reached callers, ProveRemoval blocked vs safe verdict + incoming count, DeadTails real finding, Duplicates real clone group, Syntax real parse diagnostic, all 10 AnalyzeModes real values). Rebuild $WT/target/debug/acdd + local index ($WT/target/debug/acdd -C \"$WT\" build), verify cargo fmt --all --check, clippy --all-targets --features test-support -D warnings, ARCH-V010-NO-VALUE-IN-CODE-PROVIDER == 0 in cli/provider/**, duplicates == 0, dead_tails == 0, lint --categories all --severity error == 0, and acdd verify exit_code == 0 with net_loc <= 1850 before submit."]}'
    - '{"approved_max_net_loc":2050,"supersedes_budget":4131,"reason":"Verified all 4 mandatory #4131 fixes on the live W4c-2 worktree: (1) ARCH-V010-NO-VALUE-IN-CODE-PROVIDER == 0 across crates/acdd-code/src/cli/provider/** (0 errors, 0 warnings) and 0 serde_json::Value in crates/acdd-core/src/ports/code_client/**; (2) analyze_handlers.rs contracted from 636 -> 486 LOC (deleted RawNode clone, RawOutItem, duplicate Raw*Page wrappers, and 54-line scorecard_to_view in favor of 1-line decode_typed::<ScorecardView>); (3) graph_handlers.rs split cleanly into graph_handlers.rs (372 LOC) + nav_handlers.rs (348 LOC) with strict per-op canonical decode_typed decoders for ProveRemoval, DeadTails, Duplicates, Inspect, Explain (src_public_id/dst_public_id), and Impact (every file <= 486 LOC); (4) parity test exercises a real Git repo with zero skipped errors; (5) lint --categories all --severity error == 0 (duplicates=0, dead_tails=0) and acdd verify passed (exit_code=0, execution_digest=15e03d9a28294f011523c1517028a00266690be7a16552e8945e8858478496f8). Measured engine net_loc is 2025 (~78 LOC/shape across 26 closed-typed canonical RPC shapes + rustfmt expansion of lossless per-op decoders); approving 2050 for clean submit with zero shadow logic or duplication."}'
    - 'User directive: Added task `type-codemap-reader-and-retire-raw-shims` into `.worktrees/CODE-001-standalone-acdd-code-extraction/docs/specs/code/CODE-001-standalone-acdd-code-extraction-and-linter-unification.md` directly after W5 (`cli-mcp-hooks-delegation-and-zero-treesitter-fence`) and before W6 (`tree-sitter-025-grammar-fidelity-and-parse-gap`), updating W6 `depends_on` accordingly (`acdd validate` passed: 16 tasks). Rationale: W5 detaches all `src/` callers from `CodeMapReader`; typing `CodeMapReader` (`reader/codemap/`), `spectrum/{analyze,traversal}/`, and `store/{reader,symbols}/` directly onto `acdd_core::ports::code_client::*View` and deleting the transitional `Value -> Raw* -> *View` shims in `crates/acdd-code/src/cli/provider/` immediately after W5 prevents W6 (`parse_gap`) and `CODE-002..006` from maintaining double JSON envelopes. Supervisor action: commit the spec amendment on `run/CODE-001-standalone-acdd-code-extraction` and run `acdd sync`.'
    - |-
      CODE-001 W4c-2 Rearchitect Ruling (resolving #4134 impl_review F1–F5; aligned with #4133 `type-codemap-reader-and-retire-raw-shims`; zero scope/spec changes):

      ROOT CAUSE & CORE SEAM PIVOT ("Direct-Decode Canonical DTOs — Zero Shadow Decoders"):
      All 4 production defects (F1–F4) stem from projecting 26 canonical `CodeMapReader`/`spectrum`/`store` outputs through lossy flat structs (`GraphQueryItemView`, `Vec<Vec<String>>`) and hand-written `Raw*` mappers in `cli/provider/`. Replace them with closed, 100%-lossless wire DTOs in `crates/acdd-core/src/ports/code_client/` that model each canonical producer shape directly with `#[serde(deny_unknown_fields)]` and `JsonSchema` parity (zero `serde_json::Value`, zero `#[serde(alias)]`/`#[schemars(skip)]`). Every `cli/provider/` handler then decodes canonical JSON directly via `decode_typed::<WireView>` (deleting `RawNode`/`RawPage`/`RawItems` in `codec.rs` and ~780 LOC of shadow `Raw*` structs across `graph_handlers.rs`, `nav_handlers.rs`, and `analyze_handlers.rs`). Note serde rejects `deny_unknown_fields` + `flatten`: list flattened canonical node fields explicitly on flat item structs (e.g., `HotspotEntryView`, `EntrypointEntryView`, `DeadTailItemView`, `PhantomTestedItemView`, `ReachedNodeView`, `ChangedSymbolView`, `TestDiscoveryNodeView`, `BoundaryInternalPublicView`, `WorktreeImpactedCallerView`) and use `#[serde(default, skip_serializing_if = ...)]` strictly where canonical producers omit absent keys.

      ACYCLIC MODULE TOPOLOGY (`code_client/` 7/15 files, every file <= 550 prod LOC, `cycles.scc == 0`):
      - `common.rs` (leaf): `CodePageView<T>` (`total, offset, limit, has_more, next_offset, items, generation` matching `store/paging.rs::value()`), `CodeNodeRefView` (`id, kind, name, qualname, path, line, end_line, language`), `GraphEdgeView` (`src_public_id, dst_public_id, kind, path, line, confidence, occurrence_count`), `DirectedEdgeView`, `ViaPredecessorView`, `ReachedNodeView`, `CycleComponentView`, `CyclesSummaryView`, `InvariantSourceView`, `GoverningInvariantItemView`, `GoverningInvariantsView`, `AnalysisGapView`, `LineRangeView`, `ChangedFileView`, `DiffChangesView`, `ChangedSymbolView`, `VerifiedCallPathNodeView`, `ReachingTestConnectionView`, `ReachingTestView`, `UnmappedChangeView`.
      - `score.rs` (leaf): `ScoreAxisView`, `ScoreDenominatorsView`, `ScoreHotspotView`, `ScorecardView`, `SettingProposalView`, `RuleProposalView`, `RuleSuggestionView` (carrying optional typed `setting` and `rule` proposals without `lint_contract` coupling), `ScoreResultView`.
      - `graph.rs` (imports `common` + `nav::SymbolImpactView`, or place `SymbolImpactView` in `common.rs` so `graph`/`nav`/`analyze` are strictly parallel leaves).
      - `nav.rs` (imports `common`): navigation, export, selector errors, and workspace/scoped overview DTOs.
      - `analyze.rs` (imports `common`, `score`): all 10 `AnalyzePayload` mode views + `AnalyzeResultView`.
      - `wire.rs` (imports `common`, `graph`, `nav`, `analyze`, `score`): `CodeRequest`, `CodeResponse`, W4c-1 DTOs.
      - `mod.rs`: `CodeProviderClient`, NDJSON framing, re-exports.

      BINDING FIXES FOR F1–F5:

      1. F1 & F2 — Graph Queries (`graph.rs`, `graph_handlers.rs`):
         - Delete flat `GraphQueryItemView` and `GraphQueryResultView`. Replace `CodeResponse::GraphQuery` with adjacently tagged `#[serde(tag = "op", content = "data", rename_all = "snake_case", deny_unknown_fields)] pub enum GraphQueryPayload` with 10 lossless variants matching canonical producers 1:1:
           * `Sql(SqlQueryView)`: `{ rows: CodePageView<BTreeMap<String, SqlCellView>>, ordering: String }` where `#[serde(untagged)] pub enum SqlCellView { Null, Bool(bool), Int(i64), Float(f64), Text(String) }` (fixes F4 cell type erasure: `1`, `'1'`, `NULL`, `'null'`, `1.5` remain distinct closed scalars). Keep `reader.classify_sql(sql)` precheck in `graph_handlers.rs` returning `ErrorCode::WorkflowSchemaInvalid` (`ACDD_WORKFLOW_SCHEMA_INVALID`) for empty/mutating/multi-statement/non-SQL inputs (distinct from reader's `ErrorCode::StorageError`).
           * `Untested(UntestedQueryView)`: `{ nodes: CodePageView<UntestedNodeView /* CodeNodeRef + signature: Option<String> */>, meaning: String }`.
           * `Implementations(ImplementationsQueryView)`: `{ selector: String, nodes: CodePageView<CodeNodeRefView> }`.
           * `Slice(SliceQueryView)`: closed `#[serde(untagged)]` enum `Directory(DirectorySliceView)` (`selector: {kind, path}`, `scope`, `direction`, `requested_depth`, `graph_depth_applied`, `nodes`, `edges: CodePageView<GraphEdgeView>`, `boundary_contract: {exported_symbols, inbound_modules, outbound_modules}`, `hint`) | `Traversal(SymbolImpactView)`.
           * `Unwired(UnwiredQueryView)`: `{ nodes: CodePageView<CodeNodeRefView>, summary: { excluded_entrypoints_count: u64 }, meaning: String }`.
           * `Duplicates(DuplicatesQueryView)`: closed `#[serde(tag = "level", rename_all = "snake_case", deny_unknown_fields)]` enum `Symbol { operation, scope, min_lines, total_duplicate_groups, total_duplicated_lines, items: Vec<SymbolDuplicateGroupView { name, kind, line_count, match_type, locations: Vec<{path, line, end_line}>, duplicate_count, duplicated_lines, suggestion }>, total, offset, limit, has_more, next_offset, generation, reuse_hints, stale_files }` | `File { operation, scope, total_duplicate_groups, total_duplicated_bytes, items: Vec<FileDuplicateGroupView { digest, size_bytes, duplicate_count, locations: Vec<String>, suggestion }>, total, offset, limit, has_more, next_offset, generation }` (fixes F1.2 & F2).
           * `DeadTails(DeadTailsQueryView)`: `{ operation, scope, generation, summary: { phantom_tested_count, dead_tails_count, dangling_calls_count }, phantom_tested: CodePageView<PhantomTestedItemView>, dead_tails: CodePageView<DeadTailItemView>, dangling_calls: CodePageView<DanglingCallView> }`.
           * `Tests(TestsQueryView)`: `{ selector: CodeNodeRefView, direction, nodes: CodePageView<TestDiscoveryNodeView /* + test_role, connection */>, discovery_method, unresolved_references, scope }`.
           * `ProveRemoval(ProveRemovalQueryView)`: `{ assessment: { verdict, blocking_reasons: Vec<{ kind, scope, count?, at_least? }> }, selector, selected_ids: CodePageView<{ id }>, incoming_dependencies: CodePageView<GraphEdgeView>, safe_to_remove, unresolved_references, parse_errors, proof_scope, generation }`.
           * `Syntax(SyntaxQueryView)`: `{ target, mode, status, diagnostics: CodePageView<{ rule_id, severity, language, path, line, message, message_truncated }>, coverage: { scope, indexed_source_files, other_indexed_files, languages: Vec<{ language, files, diagnostic_scope }>, unindexed_files, checks, limitations }, generation }`.

      2. F1 & F2 — Navigation, Impact & FullOverview (`nav.rs`, `nav_handlers.rs`, `wire.rs`):
         - Split traversal directions to make illegal states unrepresentable: `CodeExplainDirection { Both, Incoming, Outgoing }` for `CodeRequest::Explain` and `CodeImpactDirection { Inbound, Outbound }` for `CodeRequest::Impact` (eliminates `Impact` echoing `Both` while running `Inbound`). Add optional `#[serde(default)] offset: Option<usize>` on `Inspect`/`Explain`/`Impact`/`FullOverview` and `#[serde(default)] generation: Option<String>` on `FullOverview` for continuation parity.
         - `InspectResultView`: direct canonical shape `{ generation, node: CodeNodeRefView, documents: InspectDocumentsView /* Paged(CodePageView<InspectDocumentView>) | Empty { total } */, documented_in: CodePageView<DocumentedInRowView>, governing_invariants: GoverningInvariantsView, analysis_gaps: CodePageView<AnalysisGapView>, summary: SymbolSummaryView /* signature, docstring, container, calls.{inbound,outbound}.{count,occurrences,preview}, method? */ }`.
         - `ExplainResultView`: direct canonical shape `{ generation, direction: CodeExplainDirection, node: CodeNodeRefView, documents: InspectDocumentsView, incoming: ExplainRelationView, outgoing: ExplainRelationView, summary: SymbolSummaryView, analysis_gaps: CodePageView<AnalysisGapView>, implementors: Vec<ExplainImplementorView>, implements: Vec<ExplainImplementedView> }`, where `#[serde(untagged)] pub enum ExplainRelationView { Paged(CodePageView<ExplainEdgeView>), Omitted(OmittedRelationView { total, omitted, hint }) }` (fixes F1.1).
         - `ImpactResultView`: closed `#[serde(tag = "impact_kind", content = "data", rename_all = "snake_case", deny_unknown_fields)]` enum `Symbol(SymbolImpactView)` (`selector: CodeNodeRefView, direction: CodeImpactDirection, depth, mode, edge_types?, nodes: CodePageView<ReachedNodeView>, governing_invariants?, affected_docs?`) | `GitChanges(GitChangesImpactView)` (`selector: {kind, mode}, direction, depth, mode, generation, graph_generation, changes, changed_symbols, nodes, tests, unmapped_changes, complete`). `handle_impact` dispatches deterministically on `args.changes.is_some()`.
         - `FullOverviewView`: closed `#[serde(tag = "scope_kind", content = "data", rename_all = "snake_case", deny_unknown_fields)]` enum `Workspace(WorkspaceOverviewView)` | `Scoped(ScopedOverviewView)` (fixes F1.3 & F2):
           * `WorkspaceOverviewView`: `generation` required; EVERY aspect field `Option<...>` (`topology`, `entrypoints`, `components`, `counts` [with optional `primary`/`linked`], `skipped_files`, `directory_coverage`, `languages`, `coverage_by_workspace` [with typed `resolution_health` and `diagnostic_reasons` enum], `compiled_profiles`, `cycles: Option<CyclesSummaryView>`, `metadata`, `lint_zones: Option<BTreeMap<String, Vec<String>>>`, `active_rules`, `canonical_owners`), so any valid aspect subset omitting `counts` succeeds cleanly.
           * `ScopedOverviewView`: `path`, `counts`, `languages: CodePageView<{ language, files }>`, `files: CodePageView<{ path, language: Option<String>, symbols }>`, `lint_zones: Vec<String>`, `active_rules: Vec<String>`, `skipped_files: Option<OverviewSkippedFilesView>`, `generation`.

      3. F1 & F3 — All 10 `AnalyzeMode` Payloads, `WorktreeDiff` Generation & `Score` (`analyze.rs`, `score.rs`, `analyze_handlers.rs`):
         - Make `AnalyzePayload` adjacently tagged (`#[serde(tag = "analyze_mode", content = "data", rename_all = "snake_case", deny_unknown_fields)]`) so every mode wraps its exact canonical `*AnalyzeView` directly decoded via `decode_typed`:
           * `Hotspots(HotspotsAnalyzeView)`: `mode, target, pagerank: { damping, iterations, converged, graph_nodes, graph_edges }, summary, hotspots: CodePageView<HotspotEntryView /* + test_gap */>, generation`.
           * `Boundary(BoundaryAnalyzeView)`: `mode, target, summary, inbound_callers: CodePageView<BoundaryCallerView>, outbound_dependencies: CodePageView<BoundaryDepView { target, scope, edge_count, kinds: Vec<String>, targets: Vec<String> }>, internal_only_public: CodePageView<BoundaryInternalPublicView>, generation` (fixes F1.4 & F3).
           * `Entrypoints(EntrypointsAnalyzeView)`: `mode, target: EntrypointTargetView /* Scope(String) | Symbol(CodeNodeRefView) — fixes latent non-empty target crash */, summary, roots: CodePageView<EntrypointEntryView /* + edge_kinds */>, generation`.
           * `FileDomains(FileDomainsAnalyzeView)`: `mode, target, summary, files: CodePageView<FileDomainEntryView { path, classification, prod_lines, clusters: Vec<{lines, symbols}>, hubs: Vec<String>, top_callables: Vec<{name, cognitive_complexity}>, split_plan: Vec<String> }>, generation` (deletes nonexistent `domains`/`oversized_callables` `IgnoredAny`).
           * `Cochange(CochangeAnalyzeView)`: `mode, target, base, summary: { commits_scanned, commits_skipped_large, max_commits, max_files_per_commit, unlinked_pairs }, pairs: CodePageView<CochangePairView>, generation, graph_generation`.
           * `Summary(SummaryAnalyzeView)`: `target, scope, total_errors, total_unresolved, total_external_imports, untested_public_surface: CodePageView<CodeNodeRefView>, resolution_languages, cycles: AnalyzeCyclesView /* Omitted { omitted, hint } | Computed(CyclesSummaryView) */, generation`, plus optional summary-scope (`top_files, resolution_statuses, resolution_causes, parse_error_languages, cause_note, continuation_hint`) and file-scope (`errors, resolution, external_imports, doc_diagnostics`) fields.
           * `DiffImpact(DiffImpactAnalyzeView)`: `mode, target, base, generation, graph_generation, changes, changed_symbols, nodes, tests, uncovered_symbols, affected_docs, unmapped_changes, complete`.
           * `WorktreeDiff(WorktreeDiffAnalyzeView)`: `mode, target, read_only, primary_root, base_tree_oid, summary, worktrees, overlapping_files, overlapping_symbols, impacted_callers, diagnostics`.
           * `Score(ScorecardView)` + `ScoreResultView` carrying full `ScorecardView` and `RuleSuggestionView` (including optional `setting`/`rule` proposals).
           * `Path(PathAnalyzeView)`: `mode, from: CodeNodeRefView, to: CodeNodeRefView, reachable, shortest_hops, max_depth, total_paths, paths, generation`.
         - `WorktreeDiff` fail-closed generation contract (confined to `cli/provider/analyze_handlers.rs`, zero edits to `spectrum/analyze/worktree_diff.rs`):
           1. Read primary/composed index generation via `reader.generation(&QueryOptions { offset: 0, generation: None, .. })` (avoiding premature failure on snapshot-fingerprint tokens).
           2. Compute `WorktreeDiffAnalyzeView` via `reader.analyze_with_mode(&req)` and derive a deterministic SHA-256 `fingerprint` via `acdd_core::format::sha256_serde_json` over `(reader_gen, target, primary_root, base_tree_oid, worktrees_state[path, head, overlay_status, base_tree_oid, changed_files])` — mirroring `cochange.rs` and `change_impact.rs`.
           3. Fail closed with `ErrorCode::StorageError` if `args.offset.unwrap_or(0) > 0 && args.generation.is_none()` (`"continuation requires generation from the previous page"`) OR if `args.generation` is `Some(prev)` and `!(prev.len() >= 8 && fingerprint.starts_with(prev))` (`"worktree_diff generation changed; restart at offset 0 without generation"`).
           4. Return `AnalyzeResultView { generation: fingerprint, payload: AnalyzePayload::WorktreeDiff(view) }` (always non-empty).

      4. F5 — Parity Matrix Killing All 5 Mutations (`crates/acdd-code/tests/core/provider_graph_analyze_parity.rs`):
         - Keep existing test name `w4c2_graph_navigation_export_overview_analyze_and_score_parity_matrix` (delegate into modular helpers so every test fn stays `< 500` LOC).
         - Enrich the real Git fixture with: `#[test]` covering caller + unreachable/phantom-tested functions, Markdown invariant doc referencing `alpha`/`src/lib.rs`, cross-file outbound dependency & external import, byte-identical duplicate file pair + >=5-line duplicate symbol pair, 2+ commits + uncommitted diff, and a linked worktree + overlay for `WorktreeDiff`.
         - Assert exact canonical parity (`serde_json::to_value(&rpc_view) == canon_reader_json`) AND non-empty/alternate-shape checks across BOTH `stdio-serve` and `stdio-oneshot` for:
           * All 10 `GraphQuery` ops: `Sql` typed scalars (`1`, `'1'`, `NULL`, `'null'`, `1.5`) + `ErrorCode::WorkflowSchemaInvalid` on mutating/multi-statement/empty SQL (kills `graph_handlers.rs` SQL precheck removal); `Duplicates` both `symbol` & `file`; `DeadTails` non-empty summary/pages; `ProveRemoval` both blocked (`alpha`) and safe symbol (kills negated `safe_to_remove`); `Slice` directory & symbol; `Unwired` `excluded_entrypoints_count`; `Untested`; `Implementations`; `Tests`; `Syntax`.
           * `Inspect` with non-empty docs/invariants/call counts (kills `incoming_count + 1`); `Explain` across `Both`, `Incoming`, `Outgoing` (kills `src_public_id` rename & verifies omitted relation); `Impact` both `Symbol` (`Inbound`/`Outbound`) and `GitChanges`; `ExportMap` JSON/GraphML + typed errors; `FullOverview` default workspace, aspect subset omitting `counts` (`["topology","entrypoints","languages"]`), and scoped path (`src/lib.rs`).
           * All 10 `AnalyzeMode`s + `Score` (`Scorecard` + `suggest_rules`): `Hotspots` exact `pagerank` (kills `graph_nodes + 1`), `Boundary` with outbound `kinds`/`targets` + `internal_only_public`, `Entrypoints` global & symbol target, `FileDomains` exact file, `Cochange`, `Summary` (`include_cycles=false`, `include_cycles=true`, exact file), `DiffImpact`, `WorktreeDiff` (non-empty linked worktree + missing-gen-on-offset>0 failure + stale-gen failure + valid continuation + post-mutation invalidation), `Path` (reachable & unreachable), `Score`.
         - Verify `cargo fmt --all --check`, `cargo clippy --package acdd-code --all-targets --features test-support -- -D warnings`, `duplicates == 0`, `dead_tails == 0`, `cycles == 0`, `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER == 0`, and `acdd verify` green.

      5. SCOPE & BUDGET ASSESSMENT:
         - Scope/Spec: ZERO changes required (`code_client/`, `cli/provider/`, `crates/acdd-code/tests/core/` all already admitted; zero protected paths or upstream reader/spectrum/store edits).
         - Budget (`approved_max_net_loc: 2050` in #4132): Current net prod LOC is `2,025/2,050` (25 LOC left). Eliminating shadow `Raw*` decoders shrinks `cli/provider/` by ~-780 to -830 LOC, while lossless closed canonical DTOs across 26 RPC shapes in `code_client/` expand by ~+1,050 to +1,200 LOC -> honest projected net prod LOC `~2,150–2,450`. Recommend supervisor raise `approved_max_net_loc` from `2050` to `2500` (conditioned on verifying `cli/provider/` contraction, zero `Raw*` shadow structs, zero `Value`, zero duplicates/dead_tails/cycles before submit).
    - '{"approved_max_net_loc":2500,"supersedes_budget":4132,"reason":"Audited #4134 impl_review findings (F1-F5) and #4135 rearchitect ruling (aligned with user-owner directive #4133 type-codemap-reader-and-retire-raw-shims). The pivot replaces lossy flat projections and ~780-830 LOC of shadow Raw* mappers in crates/acdd-code/src/cli/provider/ with 100%-lossless, closed, deny_unknown_fields + JsonSchema canonical wire DTOs in crates/acdd-core/src/ports/code_client/{common,graph,nav,analyze,score,wire,mod}.rs (7/15 files, <=550 prod LOC each, acyclic leaf topology) decoded directly via decode_typed with exact canonical JSON parity and WorktreeDiff SHA-256 generation fencing. Projected net prod LOC is ~2,150-2,450 (zero parallel walkers, zero serde_json::Value, zero scope/spec changes). Approving 2500 conditioned on pre-submit verification of: (1) cli/provider/ contraction with zero shadow Raw* translation structs, (2) ARCH-V010-NO-VALUE-IN-CODE-PROVIDER == 0 and 0 serde_json::Value in code_client/ and cli/provider/, (3) every file <= 650 prod LOC, (4) duplicates == 0, dead_tails == 0, cycles == 0, lint --categories all --severity error == 0, and (5) parity matrix killing all 5 #4134 mutations with verbatim canonical equality across stdio-serve and stdio-oneshot."}'
    - 'Addendum to #4133 (same CODE-001 spec file in run worktree): Updated W5 (`cli-mcp-hooks-delegation-and-zero-treesitter-fence`) target to explicitly fix both stale literal file paths in `.acdd/lint/rules-v010-migration.yaml` dropped by earlier directory splits — line 359 (`crates/acdd-core/src/ports/code_client.rs` -> `crates/acdd-core/src/ports/code_client/**`) and line 1687 (`crates/acdd-code/src/spectrum/lint/docs_catalog.rs` -> `crates/acdd-code/src/spectrum/lint/docs/**`). Include with #4133 in the next `acdd sync`.'
    - '{"approved_max_net_loc":2950,"supersedes_budget":4136,"reason":"Verified all 5 #4136 pre-submit conditions on the live W4c-2 worktree: (1) cli/provider/ contracted by -881 LOC with zero struct Raw* shadow decoders (graph_handlers:96, nav_handlers:188, analyze_handlers:221, codec:128); (2) 0 serde_json::Value AST matches in both crates/acdd-core/src/ports/code_client/ and crates/acdd-code/src/cli/provider/ (ARCH-V010-NO-VALUE-IN-CODE-PROVIDER == 0); (3) 0 serde(alias) in code_client/ and every file <= 564 prod LOC (common:361, score:131, graph:484, nav:558, analyze:564, wire:495, mod:371); (4) exact canonical byte-for-byte JSON parity across 26+ shapes and WorktreeDiff SHA-256 generation fencing; (5) fresh acdd verify passed (exit_code=0, lint.lint 0 errors / 0 warnings / 192 rules, duplicates=0, dead_tails=0, cycles=0). Engine-measured net_loc is 2903 (pure lossless canonical DTO declarations feeding #4133 type-codemap-reader-and-retire-raw-shims); approving 2950 so builder-w4c2 can submit immediately without invalidating the fresh verify trace."}'
    - |-
      CODE-001 W4c-2 Rearchitect Rev 2 Binding Ruling (resolving #4139 R1–R5 + 3 latent producer mismatches found during exhaustive source audit; ZERO redesign — #4135 direct-decode canonical DTO seam holds; ZERO scope/spec/handler changes needed):

      ROOT CAUSE:
      `#4135` seam (`code_client/{common,graph,nav,analyze,score}` + zero-`Raw*` direct `decode_typed` in `cli/provider/`) is sound and stays intact. All 200/1453 live-sweep `ACDD_WORKFLOW_SCHEMA_INVALID` errors came from hand-inventoried fields in `code_client/` diverging from live `store/`/`spectrum/`/`reader/` SQL/`json!` projections (plus `skip_serializing_if = "Option::is_none"` dropping explicit producer `null`s). Below is the complete, source-verified field-by-field diff for `builder-w4c2`.

      1. **R1 — Git-change DTOs (`crates/acdd-core/src/ports/code_client/{common,nav,analyze}.rs`)**:
         - `ChangedFileView` (`common.rs:222`, producer `spectrum/traversal/change_impact.rs:515-518`): add `#[serde(default, skip_serializing_if = "Option::is_none")] pub old_path: Option<String>`.
         - `DiffChangesView` (`:231`) & `ImpactChangesView` (`:242`, producer `change_impact.rs:748,788`): delete speculative `truncated`.
         - `ChangedSymbolView` (`:252`, producer `change_impact.rs:75-114,491-495`): delete speculative `change`; make `pub signature_touched: bool` required; keep `#[serde(default, skip_serializing_if = "Option::is_none")] pub language: Option<String>` (present on `changed_symbols`, omitted on `uncovered_symbols`).
         - Separate diff-impact test rows from `test_discovery` rows:
           * Keep `ReachingTestView` + `ReachingTestConnectionView` solely for `TestsQueryView.nodes` (`spectrum/traversal/test_discovery.rs:248-303,394-408`): drop `skip_serializing_if` from `language: Option<String>` and `test_role: Option<String>` (SQL always emits both keys; `test_role` can be explicit `null` on outbound prod nodes), and make `pub connection: ReachingTestConnectionView` non-Option.
           * Add closed `DiffReachingTestConnectionView { pub kind: String, pub call_path: Vec<String>, pub verified_call_path_nodes: Vec<VerifiedCallPathNodeView> }` and `DiffReachingTestView { pub id: String, pub kind: String, pub name: String, pub qualname: String, pub path: String, pub line: i64, pub end_line: Option<i64>, pub language: Option<String>, pub test_role: Option<String>, pub hops: u64, pub connection: DiffReachingTestConnectionView }` (no `skip_serializing_if`; producer `change_impact.rs:368-414`). Wire `GitChangesImpactView.tests` (`nav.rs:261`) and `DiffImpactAnalyzeView.tests` (`analyze.rs:398`) to `CodePageView<DiffReachingTestView>`.
         - `UnmappedChangeView` (`common.rs:318`, producers `change_impact/snapshot.rs:214-220,275-295` & `change_impact.rs:585`): remove nonexistent `status` and `ranges`; model exact union of all 4 emitters:
           `{ pub path: String, pub reason: String, #[serde(default, skip_serializing_if = "Option::is_none")] pub old_path: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] pub start: Option<u64>, #[serde(default, skip_serializing_if = "Option::is_none")] pub end: Option<u64>, #[serde(default, skip_serializing_if = "Option::is_none")] pub limit: Option<u64> }` (note `snapshot.rs:292-295` emits `start`/`end` on `no_indexed_symbol`).
         - **[Bonus latent defect in `DiffImpactAnalyzeView.affected_docs`]** (`analyze.rs:400`, producer `change_impact.rs:434-475` `governed_affected_docs_page`): `DiffImpact.affected_docs` emits `{doc_id, path, section_title, doc_type, invariant_id, rule, line, target_symbol}` (with explicit `rule: null` on the 2nd UNION arm), NOT `SymbolImpact`'s 5-column `AffectedDocView`. Add closed `GovernedAffectedDocView` in `common.rs` (`doc_key` renamed `"doc_id"`, `path`, `section_title`, `doc_type`, `invariant_id: String`, `rule: Option<String>` [no `skip_serializing_if`], `line: Option<i64>` [no `skip_serializing_if`], `target_symbol: String`) and wire `DiffImpactAnalyzeView.affected_docs: CodePageView<GovernedAffectedDocView>`.

      2. **R2 — `AffectedDocView` & `GoverningInvariantsView` (`common.rs`)**:
         - `AffectedDocView` (`:329`, producer `spectrum/traversal/impact.rs:379-396`): add `pub line: Option<i64>` WITHOUT `skip_serializing_if` (always selected; `CAST(json_extract(...))` can emit explicit `null`).
         - `InvariantSourceView`, `GoverningInvariantItemView`, `OmittedInvariantSourceView`, `GoverningInvariantsView` (`:164-192`, producer `store/lattice/sqlite/traversal.rs:88-124`):
           * `InvariantSourceView`: `{ pub path: String, pub line: i64 }` (delete speculative `section_title`).
           * `GoverningInvariantItemView` (`direct`, `:90`): `{ pub id: String, pub rule: Option<String>, pub source: InvariantSourceView }` (NO `skip_serializing_if` on `rule` — explicit `null` preserved; delete speculative `title`, `hops`).
           * Add `OmittedInvariantSourceView` (`omitted_sources`, `:105-114`): `{ pub id: String, pub source: InvariantSourceView, #[serde(default, skip_serializing_if = "Option::is_none")] pub rule: Option<String> }` (`rule` omitted when null/empty).
           * Change `GoverningInvariantsView.omitted_sources: Vec<String>` -> `Vec<OmittedInvariantSourceView>`.
         - Cleanup speculative fields in `common.rs` (offsets net LOC): shrink `ViaPredecessorView` (`:86-109`, producer `spectrum/traversal/types.rs:10-16`) to exact `{ pub id: String, pub name: String, pub kind: String }` (delete 8 speculative fields); delete speculative `depth`, `is_test`, `signature` from `ReachedNodeView` (`:114-138`, producer `types.rs:27-48`).

      3. **R3 — `Inspect` & `Explain` (`nav.rs`, `common.rs`)**:
         - `SymbolMethodSummaryView` (`nav.rs:104`, producer `store/symbols/inspect.rs:483,538-542`): change `pub is_static: bool` -> `pub is_static: Option<bool>` (NO `skip_serializing_if` — preserves explicit `null`).
         - `AnalysisGapView` (`common.rs:197`, producer `store/symbols/inspect.rs:304-321`): replace speculative fields with exact 5 columns `{ pub path: String, pub line: i64, pub reason: String, pub evidence: String, pub scope_symbol: String }`.
         - `InspectDocumentView` (`nav.rs:122`, producer `store/reader/projection.rs:28-41` & `store/schema.rs:172-183`): replace speculative `doc_line`/`line`/`content` with exact 6 `projection::docs` columns `{ #[serde(rename = "doc_id")] pub doc_key: String, pub path: String, pub section_title: String, pub doc_type: String, pub size: u64, pub is_invariant: i64 }`.

      4. **R4 — `AnalyzeDetail::Summary` on Exact Files (`analyze.rs`)**:
         - `SummaryResolutionRowView` (`analyze.rs:323`, producer `reader/diagnostics.rs:150-163,268-308`): delete speculative `context`; keep `#[serde(default, skip_serializing_if = "Option::is_none")] pub cause: Option<String>` (present on `resolution`, absent on `external_imports`); make `pub reason: Option<String>` and `pub snippet: Option<String>` WITHOUT `skip_serializing_if` (explicit `null` preserved!).
         - Replace `SummaryAnalyzeView.doc_diagnostics: Option<CodePageView<SummaryErrorRowView>>` (`analyze.rs:383`) with `Option<CodePageView<SummaryDocDiagnosticView>>` matching `spectrum/lint/docs/invariants.rs:275-300` & `claims.rs:163,374-376,413-422,483-491`:
           * `DocSymbolClaimView { pub name: String, pub target_path: String, pub start_line: Option<i64>, pub end_line: Option<i64> }` (NO `skip_serializing_if` on `start_line`/`end_line`!).
           * `DocSuggestedSymbolView { pub name: String, pub path: String, pub line: i64 }`.
           * `DocClaimTargetView { pub id: String, pub path: String, pub line: i64, pub end_line: i64 }`.
           * `#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)] pub enum SummaryDocDiagnosticView`:
             - `BrokenDocLink { path: String, line: i64, target: String }`
             - `DeadDocSymbol { path: String, line: i64, claim: DocSymbolClaimView, #[serde(default, skip_serializing_if = "Option::is_none")] suggested_symbol: Option<DocSuggestedSymbolView> }`
             - `StaleDocSections { reason: String, path: String, line: i64, claim: DocSymbolClaimView, target: DocClaimTargetView, generation: String }`

      5. **Bonus Latent Producer Mismatches Verified in Same Source Audit (fix in this pass)**:
         - `RuleProposalView` (`score.rs:96`, `#4139` `unreproduced_note`, producer `spectrum/analyze/score_suggest.rs:52-76` & `lint_contract/rule.rs:73-74`): add `#[serde(default)] pub include_tests: bool` (NO `skip_serializing_if`, matching `ArchRuleSpec`).
         - `WorktreeDiffAnalyzeView.impacted_callers` (`analyze.rs:497`, producer `spectrum/analyze/worktree_diff.rs:326-334` + `analyze/common.rs:55-68`): producer emits `NodeSummary` + `target_symbols: Vec<String>` + `worktrees: Vec<String>`, NOT `CodeNodeRefView`. Add closed `WorktreeImpactedCallerView { pub id: String, pub kind: String, pub name: String, pub qualname: String, pub path: String, pub line: i64, pub end_line: i64, pub language: String, pub target_symbols: Vec<String>, pub worktrees: Vec<String> }` and wire `WorktreeDiffAnalyzeView.impacted_callers: Vec<WorktreeImpactedCallerView>`.
         - `OverviewSkippedFilesView` (`nav.rs:347`, producer `reader/codemap/search.rs:433-440`): add `OverviewSkippedFileEntryView { pub path: String, pub status: String, pub reason: String, pub bytes: i64, pub language: String }` and `pub largest: Vec<OverviewSkippedFileEntryView>` to `OverviewSkippedFilesView`.
         - Keep every `code_client/*.rs` submodule `<= 650` prod LOC (`analyze.rs` lands at ~630 total / ~550 prod LOC; `common.rs` ~376; `nav.rs` ~565; `score.rs` ~133).

      6. **R5 — Parity Matrix & Live-Index Sweep (`crates/acdd-code/tests/core/provider_graph_analyze_parity.rs`)**:
         - Enrich the single existing fixture so every optional row shape above is NON-EMPTY and verified with `assert_exact_parity` (`serde_json::to_value(&rpc) == canon`):
           * R1: staged rename (`old_path`), edit to tested & invariant-governed `alpha()` (`DiffReachingTestView` with `hops`/`kind` + `GovernedAffectedDocView` with `invariant_id`/`rule`/`target_symbol`), unmapped comment/blank-line hunk (`no_indexed_symbol` + `start`/`end`) and unindexed/deleted file (`path`/`reason`/`old_path?`).
           * R2: documented symbol (`AffectedDocView.line`) + direct & neighbor-transitive governing invariants (`direct` with `rule` & `source:{path,line}` + non-empty `omitted_sources` objects).
           * R3: method with `is_static: null`/bool, trait-object dispatch (`dyn Greet`) producing real `AnalysisGapView` row, and `references_doc` edge producing non-empty `InspectDocumentsView::Paged` with `size`/`is_invariant`.
           * R4: exact `.rs` file with unresolved ref + external import (`SummaryResolutionRowView` with `snippet` and preserved `null`s), and exact `.md` file with broken link + missing symbol claim + stale line-range claim exercising all 3 `SummaryDocDiagnosticView` variants.
           * Missing `#4135` item 4 cases folded into existing tables (no new test functions): `Explain Outgoing` (`incoming` Omitted), `Impact Outbound`, unreachable `Path` (`reachable: false, shortest_hops: None`), linked Git worktree + overlay modifying called symbol (non-empty `WorktreeImpactedCallerView`) + post-mutation `WorktreeDiff` stale-generation invalidation, `ExportMap` ambiguous seed (`solo`) & blank scope (`"   "`), `Score` `suggestions` parity against `score_suggest::suggest_rules(&canon_card)` (plus `RuleProposalView` round-trip with `include_tests: false`), and driving the FULL parity request tables through BOTH `stdio-serve` AND `stdio-oneshot`.
         - **Mandatory pre-verify live-corpus sweep**: Before `acdd verify`/`submit`, run a quick live `acdd-code stdio-serve` sweep against this repository's own `.acdd/code-map.sqlite` covering sampled `Inspect`, `Explain` (Both/Incoming/Outgoing), `Impact` (Symbol Inbound/Outbound + `changes: "head"`), `FullOverview` (default/subset/scoped), all 10 `GraphQuery` ops, all 10 `AnalyzeDetail` modes (including `Summary` on `.rs` & `.md` files, `DiffImpact`, `WorktreeDiff`, `Path` reachable+unreachable), and `Score` (`include_suggestions: true`) and confirm **0 `ACDD_WORKFLOW_SCHEMA_INVALID`** errors.

      7. **BUDGET ASSESSMENT (`approved_max_net_loc`)**:
         - Current: `2903 / 2950` (`47` LOC left).
         - Deleting speculative fields (`ViaPredecessorView`, `ReachedNodeView`, `AnalysisGapView`, `InspectDocumentView`, `InvariantSourceView`, `DiffChangesView`, `ImpactChangesView`, `ChangedSymbolView`, `SummaryResolutionRowView`) recovers ~40 LOC, while adding the required closed structs/enums (`DiffReachingTest*`, `GovernedAffectedDocView`, `OmittedInvariantSourceView`, `SummaryDocDiagnosticView` + 3 claim structs, `WorktreeImpactedCallerView`, `OverviewSkippedFileEntryView`, `RuleProposalView.include_tests`) adds ~130 LOC -> net production delta `~+85 to +110 LOC` -> projected `net_loc` `~2988–3013` (`0` LOC in `cli/provider/`, test changes excluded).
         - Recommend Supervisor bump `approved_max_net_loc` from `2950` -> **`3050`** (`+100` LOC / `+3.4%`, strictly for lossless producer-verified DTO parity, conditioned on `0` `ACDD_WORKFLOW_SCHEMA_INVALID` on the live repo sweep and green `acdd verify` / `duplicates == 0` / `dead_tails == 0` / `lint == 0`).
    - '{"approved_max_net_loc":3050,"supersedes_budget":4138,"reason":"Audited #4139 impl_review live-corpus sweep findings (R1-R5) and #4140 rearchitect rev 2 ruling. Zero redesign, zero cli/provider/ edits, zero serde_json::Value, zero scope/spec edits, and every code_client/*.rs module stays <= 650 prod LOC. Deleting ~40 LOC of speculative nonexistent fields offsets ~130 LOC of source-verified producer row types (DiffReachingTest*, GovernedAffectedDocView, OmittedInvariantSourceView, SummaryDocDiagnosticView + claim DTOs, WorktreeImpactedCallerView, OverviewSkippedFileEntryView, RuleProposalView.include_tests), yielding an irreducible net delta of ~+85..+110 LOC (2903 -> ~2988-3013). Approving 3050 (+100 / +3.4% over #4138) conditioned on completing all #4140 R1-R5 + bonus fixes, passing the pre-verify live-repo sweep with 0 ACDD_WORKFLOW_SCHEMA_INVALID errors, and passing acdd verify with duplicates=0, dead_tails=0, cycles=0, and lint --categories all --severity error == 0."}'
    - |-
      CODE-001 W4c-2 Rearchitect Rev 3 Binding Ruling (resolving #4142 R5 findings ONLY — ZERO production redesign, ZERO prod LOC changes, `2,996 / 3,050` budget from #4141 stands unchanged):

      1. PRODUCTION CODE LOCKED (0 PROD EDITS):
         - `#4142` confirmed `1,565 / 1,565` live repo-index requests + `5` isolated Git probes = `0` `ACDD_WORKFLOW_SCHEMA_INVALID`, `0` lint errors/warnings, and 100% producer-shape parity across all `#4140` R1–R4 + bonus DTOs.
         - Do NOT edit `crates/acdd-core/src/ports/code_client/**`, `crates/acdd-code/src/cli/provider/**`, specs, or scope. Confine edits strictly to `crates/acdd-code/tests/core/provider_graph_analyze_parity.rs`.
         - Preserve the existing test function name `w4c2_graph_navigation_export_overview_analyze_and_score_parity_matrix` unchanged (zero new `#[test]` functions; keep helpers modular and `< 500` LOC each).

      2. FIXTURE & NON-EMPTY PARITY UPGRADES (closing #4142 Finding 1 — killing all 4 surviving mutations):
         Extend `setup_fixture` (lines 99–133) and parity assertions so every `#4140` R1–R4 + bonus row shape is NON-EMPTY and verified via `assert_exact_parity`:
         - **R1 (`DiffImpact` / `Impact(changes="head")`)**:
           * Add a staged file rename (`git mv` committed file) and assert `changes.files` contains `old_path.is_some()` (kills `old_path` removal at `analyze_handlers.rs:172`).
           * Edit tested & invariant-governed `alpha()` in the working tree and assert non-empty `changed_symbols`, `tests` (`DiffReachingTestView` with `hops`/`connection`), and `affected_docs` (`GovernedAffectedDocView` with `invariant_id`/`rule`/`target_symbol`) (kills governed `affected_docs` removal at `analyze_handlers.rs:172`).
           * Add unmapped working-tree changes (comment/blank-line hunk producing `no_indexed_symbol` with `start`/`end`, plus an unindexed or deleted file) and assert non-empty `unmapped_changes`.
         - **R2 (`AffectedDocView` & `GoverningInvariantsView`)**:
           * Ensure direct invariant (with `rule` and `source:{path,line}`) on `alpha` and transitive neighbor invariants produce non-empty `affected_docs` (with `line`), `governing_invariants.direct`, and `governing_invariants.omitted_sources` (`OmittedInvariantSourceView`).
         - **R3 (`Inspect` & `Explain`)**:
           * Inspect an impl method (e.g. `Bot::hi`) exercising `summary.method` (`is_static: Option<bool>`).
           * Include a dynamic-dispatch call (e.g. `&dyn Greet`) producing non-empty `analysis_gaps` (`AnalysisGapView`).
           * Include a real `references_doc` link producing non-empty `InspectDocumentsView::Paged` (`size`, `is_invariant`).
         - **R4 (`AnalyzeMode::Summary` on exact `.rs` & `.md` files)**:
           * Exact `.rs` file with an unresolved call and external import exercising non-empty `resolution` and `external_imports` (`SummaryResolutionRowView` preserving explicit `null`s).
           * Exact `.md` file triggering all 3 `SummaryDocDiagnosticView` variants (`BrokenDocLink`, `DeadDocSymbol`, `StaleDocSections`) and assert `doc_diagnostics.as_ref().is_some_and(|p| p.total >= 3)` + all 3 kinds present (kills `Summary` `doc_diagnostics` removal at `analyze_handlers.rs:167`).
         - **Bonus DTO rows**:
           * Create a linked Git worktree inside the test `Workspace` tempdir with an overlay modifying a called symbol (`alpha`) so `AnalyzeMode::WorktreeDiff` emits non-empty `worktrees` and non-empty `impacted_callers` (`WorktreeImpactedCallerView` with `target_symbols`/`worktrees`; assert `!v.impacted_callers.is_empty()` — kills `WorktreeDiff` `impacted_callers` removal at `analyze_handlers.rs:104`).
           * Include a skipped fixture file (e.g. oversized/binary skipped file) so `FullOverview(Workspace)` emits non-empty `skipped_files.largest` (`OverviewSkippedFileEntryView`).
           * Verify non-empty `Score` suggestions and typed `RuleProposalView` (`include_tests`) round-trip parity.

      3. FULL DUAL-TRANSPORT & MISSING-CASE MATRIX (closing #4142 Finding 2):
         - Add a shared dual-transport helper (e.g. `call_both_transports(root, db, reqs)`) that sends the SAME full graph, navigation, export, overview, analyze, and score request tables through BOTH `stdio-serve` AND `stdio-oneshot`, asserting `serve.len() == reqs.len()` and exact equality between `stdio-serve` and `stdio-oneshot` responses for every entry (replacing serve-only loops at lines 290–381 and 552–580).
         - Fold all missing cases into the existing tables:
           1. `Explain` `CodeExplainDirection::Outgoing` (`assert_exact_parity` + `matches!(v.incoming, ExplainRelationView::Omitted(_))`).
           2. `Impact` `CodeImpactDirection::Outbound` on `Symbol` (`assert_exact_parity` + non-empty outbound nodes).
           3. `AnalyzeMode::Path` unreachable pair (e.g. `safe_unused -> alpha`, `assert_exact_parity` + `!v.reachable && v.shortest_hops.is_none()`).
           4. `ExportMap` blank scope (`Some("   ")`, typed error) and ambiguous seed (`Some("solo")`, `SelectorFailureView::Ambiguous` with `candidates.len() >= 2`).
           5. Linked overlay post-mutation `WorktreeDiff` invalidation: run read-only parity + valid `wt_gen` continuation + SQLite immutability check (`db_bytes_before == db_bytes_after`) first, then mutate a file in the linked worktree + refresh overlay and assert the previous `wt_gen` fails closed (`CodeResponse::Error`) while a fresh `offset: 0, generation: None` request succeeds with a new generation (`!= wt_gen`). Keep linked worktrees inside the test `Workspace` tempdir so `/tmp/contextunity-test-*` leaks remain 0.
           6. Exact `Score` suggestion parity: assert `assert_exact_parity("score suggestions", &v.suggestions, &serde_json::to_value(acdd_code::spectrum::analyze::score_suggest::suggest_rules(&canon_card)).unwrap())` across both transports (plus explicit `RuleProposalView` `include_tests` assertion).

      4. PRE-SUBMIT PROOF:
         - Verify `git diff --stat` touches ONLY `crates/acdd-code/tests/core/provider_graph_analyze_parity.rs` (`0` prod LOC delta).
         - Locally confirm each of the 4 `#4142` mutations (`old_path`, governed `affected_docs`, `Summary` `doc_diagnostics`, `WorktreeDiff` `impacted_callers`) fails the upgraded matrix (and revert probes before verify).
         - Pass `cargo fmt --all --check`, `cargo clippy --package acdd-code --all-targets --features test-support -- -D warnings`, `acdd verify`, and confirm `lint --severity error == 0`, `duplicates == 0`, `dead_tails == 0`.
    - |-
      CODE-001 W4c-2 Rearchitect Rev 4 Binding Ruling (reaffirming #4143 to close #4144 on final review cycle 4/5 -> rev 5; ZERO prod changes, `2,996 / 3,050` budget from #4141 unchanged):

      1. PRODUCTION CODE LOCKED (0 PROD EDITS):
         - `#4144` confirmed Finding 2 (dual-transport tables) is CLOSED and 4/7 mutations are KILLED (`old_path`, `Summary doc_diagnostics`, `unmapped_changes`, `Score suggestions`).
         - Do NOT edit `crates/acdd-core/src/ports/code_client/**`, `crates/acdd-code/src/cli/provider/**`, specs, or scope. Confine rev 5 edits strictly to `crates/acdd-code/tests/core/provider_graph_analyze_parity.rs` (preserve single `#[test]` `w4c2_graph_navigation_export_overview_analyze_and_score_parity_matrix`).

      2. MANDATORY FIXTURE & NON-EMPTY ASSERTION FIXES (closing #4144 Findings 1 & 2):
         Every row shape below MUST be non-empty in canonical + RPC payloads and asserted directly beside `assert_exact_parity`:
         - **Real body/signature edit on `alpha()` governed by `INV-TEST` (`DiffImpact` / `Impact(changes="head")`)**:
           * Edit a real body/signature line inside tested `alpha()` (not only its doc comment, which maps to `no_indexed_symbol`).
           * Bind an `INV-*` declaration in `docs/spec.md` to `alpha` via a live `governs` edge (or an `is_invariant` `references_doc` link so `change_impact.rs:434-463` returns `GovernedAffectedDocView` rows).
           * Assert `changed_symbols` contains `alpha`, `!tests.items.is_empty()` (`DiffReachingTestView`), and `!affected_docs.items.is_empty()` (`GovernedAffectedDocView`).
         - **Real linked-worktree overlay build + overlay-content `WorktreeDiff` invalidation**:
           * Place the primary index where the overlay resolver expects it, modify `alpha` in the linked worktree, and build the linked overlay via `CodeMapStore::new(linked, linked_db).delta(..)` (per `tests/incremental/linked_overlay_parity.rs:148-157`).
           * Assert `overlays_scanned >= 1`, linked `worktrees[]` has non-empty `modified_symbols` containing `alpha`, and `!impacted_callers.is_empty()` (`WorktreeImpactedCallerView` with `target_symbols`/`worktrees`).
           * For post-mutation invalidation (after read-only parity, valid `wt_gen` continuation, and `db_bytes_before == db_bytes_after`): modify the linked worktree WITHOUT committing and refresh the linked overlay via `delta(..)`, then assert the previous `wt_gen` fails closed (`CodeResponse::Error`) while fresh `offset: 0, generation: None` succeeds with a new generation (`!= wt_gen`). Keep linked worktrees inside the test `Workspace` tempdir (`0` `/tmp/contextunity-test-*` leaks).
         - **Direct invariants + `omitted_sources` (`R2`)**:
           * Assert non-empty `governing_invariants.direct` (with `rule` and `source:{path,line}`), non-empty `governing_invariants.omitted_sources` (`OmittedInvariantSourceView`), and `affected_docs` with `line`.
         - **Inspect `analysis_gaps` (`R3`)**:
           * Inspect the symbol that actually holds the dynamic-dispatch (`&dyn Greet`) gap (not only `alpha`/`Bot::hi`, which return `total == 0`) and assert `analysis_gaps.total >= 1` (`!analysis_gaps.items.is_empty()`), alongside `summary.method` (`is_static`) and non-empty `InspectDocumentsView::Paged`.
         - **All 3 `SummaryDocDiagnosticView` kinds (`R4`)**:
           * Trigger and assert `doc_diagnostics.as_ref().is_some_and(|p| p.total >= 3)` with all 3 enum variants present: `BrokenDocLink`, `DeadDocSymbol`, and `StaleDocSections` (replacing `total >= 1`).
         - **Overview `skipped_files` (`OverviewSkippedFileEntryView`)**:
           * Include a file the indexer actually records as skipped (e.g. oversized `.rs` exceeding `max_file_bytes`, not unrecorded `src/blob.bin`) and assert `skipped_files.as_ref().is_some_and(|s| !s.largest.is_empty())`.

      3. MANDATORY PRE-SUBMIT MUTATION VERIFICATION (`builder-w4c2`, FINAL CYCLE 4/5):
         - Before running `acdd verify` and submitting rev 5, `builder-w4c2` MUST temporarily apply and confirm FAIL (then restore clean SHA-256) for ALL 3 surviving `#4144` mutations:
           1. `analyze_handlers.rs:172` clearing `affected_docs.items` after decode -> MUST FAIL.
           2. `analyze_handlers.rs:172` clearing `tests.items` after decode -> MUST FAIL.
           3. `analyze_handlers.rs:104` clearing `impacted_callers` after decode -> MUST FAIL.
         - Verify `git diff --stat` vs rev 4 touches ONLY `crates/acdd-code/tests/core/provider_graph_analyze_parity.rs` (`0` prod LOC delta), `cargo fmt --all --check`, strict `clippy`, `lint --severity error == 0`, `duplicates == 0`, `dead_tails == 0`, `0` `/tmp/contextunity-test-*` leaks, and `acdd verify` green.
    - |-
      CODE-001 Blueprint Delta Decision (Rev 13, superseding #4118 for #4133 + #4137; spec commit e3d9432e5, 16 tasks):
      1. Strictly sequential remaining chain (W4d -> W5 -> type-codemap-reader-and-retire-raw-shims -> W6 -> W7): verified ZERO TASK_SCOPE_CONFLICT across all 5 remaining tasks. W4d remains 100% disjoint from paused InProgress W5; type-codemap-reader-and-retire-raw-shims depends on W5 and precedes W6. All 15 prior slices (W0-W4c-2, W4d, W6, W7) remain intact except #4137 lint-path delta + outgoing seam on W5 and incoming seam on W6.
      2. #4137 (W5 .acdd/lint/rules-v010-migration.yaml stale paths): fix line 359 (`crates/acdd-core/src/ports/code_client.rs` -> `crates/acdd-core/src/ports/code_client/**`) while narrowing `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER` to the RPC boundary and promoting it + `ARCH-V010-HOST-NO-INDEX-COUPLING` to `error` at 0 violations; fix line 1687 (`ARCH-V010-LINT-NO-DIRECT-FS`: remove stale `crates/acdd-code/src/spectrum/lint/docs_catalog.rs` and deduplicate repeated `allow.rs`, `edit_pulse/**`, `production_paths.rs` across lines 1685-1692 down to the 4 canonical entries).
      3. #4133 (`type-codemap-reader-and-retire-raw-shims`, max_net_loc: 300, post-W5 / pre-W6):
         - Measured baseline -> target: `cli/provider/` holds 27 `Raw*` structs (`handlers.rs`: 10 + `TagProbe`, `lint_handlers.rs`: 4, `search_handlers.rs`: 13; `graph_handlers`/`nav_handlers`/`analyze_handlers` already hold 0 `Raw*` from W4c-2) and 39 `decode_typed` calls + `codec.rs::decode_typed` -> target 0 `Raw*` and 0 `decode_typed` round-trips. `ARCH-V010-CODE-NO-VALUE-RETURNS` holds 179 warnings across `crates/acdd-code/src/{store,spectrum,pipeline,reader}/**` (with duplicate path lines 528-534 to clean up).
         - Direct-typed seam: `CodeMapReader` (`reader/`), `pipeline/`, `spectrum/{analyze,traversal,lint/runner/response,lint/syntax}/`, and `store/{reader,symbols}/` return closed typed `acdd_core::ports::code_client::*View` structs directly (reusing W4c-2's lossless canonical DTOs and adding closed canonical DTOs in `code_client/` for the 6 W4c-1 shapes: `Build`, `Read`, `Search`, `AstGrep`, `GetDoc`, `Lint` while keeping `code_client/` <= 10/15 files and <= 650 prod LOC per file; net LOC stays negative to <= 300 after deleting ~300-400 LOC of `Raw*` shims + `json!` builders).
         - Lint precision: extend `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER` (`forbid_dependency: serde_json::Value`, `error`) strictly to the migrated pure typed producer modules (`reader/codemap/**`, `reader/mod.rs`, `reader/shields.rs`, `pipeline/{cold,delta,delta_persist}.rs`, `spectrum/analyze/**`, `spectrum/traversal/**`, `spectrum/lint/runner/response.rs`, `spectrum/lint/syntax/mod.rs`, `store/reader/{inspect,docs,sql}.rs`, `store/symbols/{inspect.rs,search/**}`, plus `store/ast_search.rs` once admitted) rather than blanket `spectrum/lint/**` or `reader/diagnostics.rs` (which legitimately parse internal SQLite `details_json`/SQL console), while burning down `ARCH-V010-CODE-NO-VALUE-RETURNS` warnings across migrated producers.
      4. Upfront Scope Gap Flagged for Coordinator (zero conflict, all in CODE-001 `owners:`): live producer audit shows 4 `store/` paths outside `type-codemap-reader-and-retire-raw-shims`'s current 11-entry `scope:` sit directly beneath its AC-2 producers — `crates/acdd-code/src/store/ast_search.rs` (3 hits, backing `ast_grep`), `crates/acdd-code/src/store/paging.rs` (5 hits / 60+ callers needing generic `CodePageView<T>` pagination), `crates/acdd-code/src/store/lattice/` (~33 hits across `LatticeView`/`LintLattice`/`AnalyzeLattice` `Result<Value>` methods), and `crates/acdd-code/src/store/writer/mod.rs` (`populate_owned` backing `pipeline/cold.rs`). Admit these 4 paths pre-claim (or via bounded `extend_scope` once W5 completes) so `Value` is retired at the root without shadow `Value -> *View` decoders inside `reader/`/`pipeline/`/`spectrum/`. Also note 34+ `crates/acdd-code/tests/` files (plus relocated `tests/query_context/` from W5) consume these signatures and must be updated cleanly with stable test function names.
    - '{"ruling":"approved_all_three_pre_edit_rulings","spec_commit":"2f8ac26aadd3d4bc9251858dd1603faeea555163","spec_digest":"8a57ee86d46aa028c8bc891ee4b094645187e778f947330a9f30021ebeab4984","decisions":{"1_change_impact_4104_item_3":"APPROVED. Verified live bug at crates/acdd-code/src/spectrum/traversal/change_impact.rs:647-653 (o.values().next() reads alphabetical BTreeMap key ''name'' instead of ''node_hash'', leaving changed_hashes always empty). Admitted crates/acdd-code/src/spectrum/traversal/change_impact.rs into W4d static scope (already inside CODE-001 owners:, zero overlap with paused W5 or W6). Apply the 1-line root fix row[\"node_hash\"].as_i64() and verify tests/acdd/spec_schemas/memory.rs:707 (zeta-edge-linked ranking) passes.","2_with_code_db_compat_stubs":"APPROVED (12-zero-imports + 6-compiler-pinned-stubs). Verified untouched W5 callers src/state_bridge/services.rs:53,59 and src/state_bridge/overview.rs:169,175 call LintDomainProvider::with_code_db and DocsDomainProvider::with_code_db with acdd_code::lint_contract::ArchitectureConfig. Updated W4d and W5 spec contracts to pin those 2 constructor signatures alongside the 4 prior stubs (6 total: code_domain/common.rs, worktree_scope.rs, lint_domain/categories.rs, lint_domain/check.rs, lint_domain/common.rs, docs_domain/mod.rs). Condition: the 2 with_code_db stubs must contain ZERO business logic reading ArchitectureConfig (accept/ignore parameter only for W4d->W5 compilation until W5 deletes all 6 stubs atomically).","3_domain_rs_json_schema":"APPROVED. Verified zero Wave-1 sibling spec overlap on crates/acdd-core/src/ports/domain.rs (no STATE-001/CAS-001/SEC-001 ownership) and verified WorkspacePathPolicy (path_policy.rs:17) + all ids.rs types (RunId/NodeCursor/GateId/TreeOid) already derive/implement JsonSchema (zero edits to path_policy.rs or ids.rs). Admitted crates/acdd-core/src/ports/domain.rs into CODE-001 owners: and W4d static scope. Add #[derive(schemars::JsonSchema)] strictly on DomainCheckReq, DomainCheckOutcome, and FreshnessObservation (zero Value fields, zero #[schemars(skip)], preserving JsonSchema on CodeRequest/CodeResponse)."},"builder_note":"W4d worktree has zero edits; fast-forward/rebase onto run/CODE-001-standalone-acdd-code-extraction (2f8ac26a) before editing if desired so local spec matches synced digest 8a57ee86."}'
    - '{"approved_max_net_loc":950,"spec_commit":"4811f738a6a5603b71c9859068b1a659ea26c477","spec_digest":"1da1fe701b1e40f2fc9f3ac383eb1716704e2495004bca9fe26292d5f09a8e29","reason":"Audited live W4d worktree diff (25 tracked files +662/-2701 = -2,039 net; 9 new files +2,897 = +858 net_loc vs 480 base, 1.79x < 2x). Confirmed zero parallel walkers/shadow AST passes and genuine atomic migration of domain evaluators from src/state_bridge/ into crates/acdd-code/src/cli/provider/ plus +328 LOC closed wire DTOs in code_client/domain.rs. Approving 950 (+92 headroom over current +858, offset by ~-56 LOC from deduplicating lint_check_input_schema) conditioned on closing all architectural, modularity, and lint findings below before verify/submit.","ruling_1_shared_provider_owner":"CANONICAL OWNER: src/state_bridge/common.rs (admitted in 4811f738; already in CODE-001 owners: line 67, already in bridge_common zone per zones.yaml:111, zero overlap with paused W5, and explicitly named by .acdd/lint/rules.yaml:53). Do NOT create src/state_bridge/code_provider.rs (requires editing paused-W5 src/state_bridge/mod.rs) and do NOT touch worktree_db.rs (owned by W5). Move SubprocessCodeProvider + code_provider_for (and tests) from src/state_bridge/code_domain/provider.rs into src/state_bridge/common.rs (~620 prod LOC <= 650, zero zones.yaml edits), keep `pub use super::common::SubprocessCodeProvider;` in src/state_bridge/code_domain/mod.rs so untouched W5 services.rs:314,317 compiles cleanly, update code_domain/lint_domain/docs_domain callers to import from common, and delete empty code_domain/provider.rs. Clears all 8 ARCH-BRIDGE-DOCS-ISOLATION errors.","ruling_2_budget_and_required_fixes":["1. [wide_directory 16/15 IN cli/provider/ — FIX BEFORE SUBMIT] crates/acdd-code/src/cli/provider/ currently has 16 files (> 15 ceiling). Move the 8 new W4d domain evaluator files under a clean subdirectory crates/acdd-code/src/cli/provider/domain/ (mod.rs, helpers.rs, seam.rs, sig.rs, claims.rs, context.rs, lint_checks.rs, budget_validation.rs), dropping cli/provider/ from 16 -> 9/15 entries while keeping domain/ <= 9/15. Also note code_checks_seam.rs is 707 prod LOC (tests start at line 708): under 1000 ceiling, and splitting its ~120 LOC state-prep into domain/seam_state.rs (keeping every new file <= 650 prod LOC) fits cleanly at 9/15.","2. [ZERO serde_json::Value IN ports/code_client/** + DEDUP lint_check_input_schema] Audit caught 2 serde_json::Value matches in code_client/domain.rs:82,89 AND duplicates.block (domain.rs:92 duplicating crates/acdd-code/src/lint_contract/check_input.rs:8, while omitting additional_properties=false). Admitted crates/acdd-code/src/lint_contract/check_input.rs in 4811f738: move the single canonical `pub fn lint_check_input_schema() -> SchemaDef` (with AdditionalPropertiesDef::Boolean(false)) into crates/acdd-core/src/ports/domain.rs (already in W4d scope and outside ports/code_client/**), delete lint_check_input_schema_wire from code_client/domain.rs, call acdd_core::ports::domain::lint_check_input_schema() from src/state_bridge/lint_domain/mod.rs:44, and have crates/acdd-code/src/lint_contract/check_input.rs::lint_check_input_schema() delegate 1-line to acdd_core::ports::domain::lint_check_input_schema(). Clears both duplicates.block and the 2 Value matches (~-56 LOC).","3. [REMAINING LINT ERRORS -> 0 ACROSS ALL 192 RULES] (a) cycles.scc + ARCH-ACYCLIC-WORKSPACE-MODULES (code_client/wire.rs:15): change `use crate::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};` -> `use super::super::domain::{...};` (1-line break of the 3-node ports/mod <-> code_client/mod <-> wire cycle); (b) ARCH-TYPED-DOMAIN-ID (code_client/domain.rs:158): type LintConfigWarningWire.rule_id as acdd_core::contracts::ids::RuleId; (c) perf.no_io_in_loop (cli/provider/mod.rs:132 serve_frames): change private serve_frames off `&dyn CodeProviderClient` (use concrete &LocalCodeProvider or private handler callback) so lifting cfg(test) on SubprocessCodeProvider does not create a polymorphic call edge to Command::new (zero allow.yaml); (d) perf.no_io_in_loop (lint_check_handlers.rs:127 compute_live_digest): admitted .acdd/lint/allow.yaml in 4811f738 strictly to relocate the EXISTING permanent entry at lines 73-78 (src/state_bridge/lint_domain/check.rs::hash_scoped_lint_sources -> crates/acdd-code/src/cli/provider/domain/lint_checks.rs::compute_live_digest/hash_scoped_lint_sources; 0 net new allows, 0 stale allows); (e) close shallow_module (codec.rs, domain/helpers.rs), cognitive_complexity + duplicates.block (scoped_worktree_files), and all 4 syntax.swallowed_error sites.","4. Rebase onto 4811f738 if needed, rebuild $WT/target/debug/acdd + local index ($WT/target/debug/acdd -C \"$WT\" build), verify 0 serde_json::Value in code_client/** and cli/provider/**, 0 lint errors across all 192 rules, duplicates=0, dead_tails=0, cycles=0, and acdd verify green before submit."]}'
    - '{"approved_max_net_loc":950,"spec_commit":"3a855e402f1e3cbf11fff3aceeb5aba2c3a5dc23","spec_digest":"84fb512e05d13baf7497cabf83a7097450b89d5f92d1c6317f1de88a2d8bc0a6","reason":"Follow-up scope ruling preserving #4153 approved_max_net_loc=950 and resolving the final 2 scope-boundary lint items with zero W5 overlap and zero serde_json::Value in ports/code_client/**.","ruling_1_arch_subprocess_confined":"APPROVED. Admitted .acdd/lint/rules.yaml (already in CODE-001 owners: line 49, zero W5/W6/W7 overlap) into W4d static scope. Replace `src/state_bridge/code_domain/**` and `crates/acdd/src/state_bridge/code_domain/**` in ARCH-SUBPROCESS-CONFINED (rules.yaml:386-387) with `src/state_bridge/common.rs` and `crates/acdd/src/state_bridge/common.rs` to match SubprocessCodeProvider''s canonical bridge_common home.","ruling_2_check_input_and_zero_value":"DO NOT admit tests/acdd/support.rs (owned by paused W5 -> TASK_SCOPE_CONFLICT). Instead: (a) Move `pub fn lint_check_input_schema() -> SchemaDef` OUT of crates/acdd-core/src/ports/code_client/domain.rs into crates/acdd-core/src/ports/domain.rs and re-export `pub use domain::lint_check_input_schema;` in newly admitted crates/acdd-core/src/ports/mod.rs (zero Wave-1/W5 overlap) — this eliminates the last 2 serde_json::Value AST matches inside ports/code_client/** (critical for W5''s widened ARCH-V010-NO-VALUE-IN-CODE-PROVIDER error promotion) while keeping `mod domain;` private, and update src/state_bridge/lint_domain/mod.rs:44 to call `acdd_core::ports::lint_check_input_schema()`; (b) Admitted crates/acdd-code/src/lint_contract/mod.rs alongside check_input.rs: gate BOTH `crates/acdd-code/src/lint_contract/check_input.rs::lint_check_input_schema` (delegating to `acdd_core::ports::lint_check_input_schema()`) AND its re-export at `lint_contract/mod.rs:29` behind `#[cfg(any(test, feature = \"test-support\"))]` (verified Cargo.toml:126-128 requires `test-support` for `[[test]] acdd`, and lint_contract/mod.rs:219 is `#[cfg(test)]`). Clears dead_tails.phantom_tested & unused_public_api with zero W5 conflict (W5 retires check_input.rs when switching tests/acdd/support.rs:144)."}'
    - '{"approved_max_net_loc":950,"spec_commit":"a2c3dd509e337b1bd2816c92b0b6c8eefb2961b8","spec_digest":"ef3d930478771fd3931d935ee3a1c001ac8555c85971f9c43d5f06a5f7331b3eb","reason":"Verified zero Wave-1 sibling or paused-W5 overlap on src/state_bridge/diff_paths.rs. Admitted src/state_bridge/diff_paths.rs into CODE-001 owners: and W4d static scope (contract_revision=6) to delete dead collect_git_diff_paths (and unused WorkspacePathPolicy import) cleanly under clippy -D warnings; preserves #4153/#4154 approved_max_net_loc=950."}'
    - '{"approved_max_net_loc":1200,"supersedes_budget":4153,"reason":"Verified all #4153/#4154/#4155 conditions on the live W4d worktree: (1) cli/provider/ is 9/15 entries and cli/provider/domain/ is 9/15 entries; (2) 0 serde_json::Value AST matches in both crates/acdd-core/src/ports/code_client/** and crates/acdd-code/src/cli/provider/**; (3) exact 12-zero-import + 6-compiler-pinned-stubs boundary holds across the 18 scoped src/state_bridge/ files (plus #[cfg(test)] only in common.rs moved from deleted provider.rs); (4) raw diff is +933 total (+1129/-3208 tracked +3012 new), and engine-measured prod-only net_loc is 1171 solely because prod-only accounting excludes #[cfg(test)] deletions in provider.rs/seam.rs/context.rs while including re-wired append_orientation_hits/append_cochange_hints clearing facade.rs dead_tails; (5) fresh acdd verify is 100% green (exit_code=0, lint.lint 0 errors / 192 rules, duplicates=0, dead_tails=0, cycles=0, #4104 item 3 PASS, execution_digest=2b16ba1f62dbfc44983a51fcf7f44ed694a3eca3af0c5e5be6aa4c9c80564651). Approving 1200 so builder-w4d can submit immediately without disturbing the fresh verify trace."}'
    - |-
      W4d Rearchitect Binding Ruling (resolving #4157 findings F1–F10 + mutation audit; keeping cli/provider/ <= 9/15, cli/provider/domain/ <= 12/15, every module <= 650 prod LOC, 0 serde_json::Value in code_client/** & cli/provider/**, and exact 12-zero-import + 6-inert-stub boundary):

      1. [F1 | src/state_bridge/common.rs & cli/provider/codec.rs — Linked-worktree DB routing & snapshot-bound salt]
         - Root cause: `code_provider_for` routed linked-worktree default DB (`explicit_db=None`) to `primary_db`, which `SubprocessCodeProvider::run_oneshot` passed as `--db <primary_db>`, causing `acdd-code`'s `boundary_entry(worktree, Some(db))` to treat it as a custom `--db` (bypassing overlay composition, dropping overlay salt, and failing with "database belongs to a different workspace"). Separately, `helpers.rs::format_salt` re-queried overlay metadata outside the opened reader snapshot, and `common.rs` kept a dead `#[cfg(test)]` duplicate `execution_digest_salt`.
         - Binding fix:
           (a) In `code_provider_for(root, worktree, explicit_db)`: resolve `(wt_db, _)` via `worktree_code_db_candidate(root, worktree, explicit_db)` and ALWAYS bind `SubprocessCodeProvider::new(worktree.to_path_buf(), wt_db)` — NEVER fall back to `primary_db` on the host. Keep `SubprocessCodeProvider::new(root, db)` source-compatible for untouched W5 `services.rs:317`; in `run_oneshot`, pass `--db <self.db>` ONLY when `self.db != resolve_code_db_path(&self.root, None)` so default-DB intent stays unambiguous for `boundary_entry`.
           (b) In `crates/acdd-code/src/cli/provider/codec.rs`: add `OpenedCodeSnapshot { pub reader: Option<CodeMapReader>, pub overlay_meta: Option<OverlayMeta> }` returned by `open_snapshot_if_present(db, root)` (with `open_reader_if_present` delegating to it). When `boundary_entry(root, Some(db))` yields `Some(primary_root)` and `overlay_path.is_file()`, open `CodeMapReader::open_with_overlay(&primary_db, &overlay_path)` and read `read_validated_overlay_meta(&primary_db, &overlay_path)` together so facts and `(base_tree_oid, overlay_generation)` come from the same validated overlay snapshot.
           (c) Delete `helpers.rs::overlay_salt_pair` and host `common.rs::execution_digest_salt` duplicate; make `format_salt(index_generation, live_files_digest, overlay_meta: Option<&OverlayMeta>)` the single owner consuming `OpenedCodeSnapshot.overlay_meta`.
           (d) Mutation-killing test (kills #4157 mutation on `helpers.rs:52`): add a real linked-worktree overlay test calling `code_provider_for(primary, linked_wt, None)` over `SubprocessCodeProvider` that verifies no workspace-mismatch error, observes real non-empty `base_tree_oid` and `overlay_generation` in `execution_digest_salt`, mutates + refreshes the linked overlay, and asserts `salt_before != salt_after` with a changed `overlay_generation` value.

      2. [F2 | cli/provider/domain/lint_checks.rs & refresh.rs — Canonical live index/overlay refresh before lint.lint]
         - Root cause: `run_lint_check` bypassed refresh whenever a DB already existed, binding live source digests to stale facts (`lint_gate_and_docs_profile.rs:541, 1049`).
         - Binding fix:
           (a) Create canonical single-owner `crates/acdd-code/src/cli/provider/domain/refresh.rs::ensure_fresh_index(worktree, db, adapter, explicit_db)` handling BOTH linked-worktree overlays (`boundary_entry` -> fail-closed `PRIMARY_INDEX_MISSING`, `open_locked(&primary_db, &primary)`, policy drift check, `overlay_inventory_if_anchored_locked`, watched scan, manifest digest, `diff_inventory_paths`, `pipeline::delta_with_selection_and_guard`) and standalone/primary DBs (`validate_target`, `open_locked`, policy/manifest drift -> rebuild, `diff_inventory_paths` -> `store.delta` with `is_source_snapshot_mismatch` rebuild fallback; empty scan -> `Ok(false)` returning `"no-index"`).
           (b) Call `ensure_fresh_index` in `run_lint_check` BEFORE opening `OpenedCodeSnapshot`, then read `index_gen` and `overlay_meta` from the post-refresh snapshot and fold them into `execution_digest_salt`.
           (c) Keep `observe_lint_freshness` strictly read-only (zero writes / zero `ensure_fresh_index`, preserving `lint_gate_and_docs_profile.rs:526` DB byte-equality).

      3. [F3 | cli/provider/domain/helpers.rs & code_client/domain.rs — Carry effective Adapter & enforce path policy]
         - Root cause: `helpers.rs::load_wt_config` reloaded disk `acdd.yaml` (`load_workspace(worktree, None)`), silently dropping in-memory host `Adapter` settings (`sensitive`, `file_roles`, `docs`, `roots`, `ignored_names`, `limits`, `modules`, `lint_dirs`, `frameworks_dirs`, `spec_paths`, `digest`, `adapter_path`, `index_zones`, `linked_workspaces`), breaking `code_seam_live_worktree.rs:1093` and feeding wrong config into claims, lint, budget_facts, and context lenses.
         - Binding fix:
           (a) Add closed `#[serde(deny_unknown_fields)]` `JsonSchema` Value-free `EffectiveAdapterWire` (plus small flat wire sub-structs for `FileRolePatterns`, `ScannerLimits`, `LinkedWorkspace`, and subsystem flags `docs_enabled`/`lint_enabled`/`code_enabled`) in `crates/acdd-core/src/ports/code_client/domain.rs`, carrying the exact `Adapter` fields consumed by `acdd-code` (zero edits to out-of-scope `crates/acdd-core/src/config/**`).
           (b) Add pure-core `resolve_worktree_adapter(root, worktree, fallback)` in `src/state_bridge/common.rs` (mirroring `worktree_db::resolve_worktree_config` precedence: load local `acdd.yaml` via `acdd_core::config::load_adapter` only when a local adapter file exists on `worktree`, else clone `fallback`; zero `acdd_code` dependency) and convert it via `EffectiveAdapterWire::from_adapter` at the host edge.
           (c) Pass `adapter: EffectiveAdapterWire` on `RunDomainCheck`, `ObserveFreshness`, `ValidateLintConfig`, `BudgetFacts`, `ContextLens` (`CodeSymbols`, `CodeTests`, `CodeExternalCallers`), and `RefreshWorktreeIndex` (and `adapter: Option<EffectiveAdapterWire>` on `EditPulse` so CLI callers stay unchanged while `lint.edit_pulse` forwards effective adapter).
           (d) In `cli/provider/domain/helpers.rs`: reconstruct `Adapter` from `EffectiveAdapterWire` and load `ArchitectureConfig` via `load_architecture(worktree, &adapter.lint_dirs)` only where lint rules are needed (never during single-file `ValidateLintConfig`). Enforce both reconstructed `Adapter` (`sensitive`, `limits.max_file_bytes`, `file_roles`, `modules`) and `req.path_policy` consistently across all evaluators.

      4. [F4 | cli/provider/domain/code_context.rs & src/state_bridge/code_domain/context.rs — Restore full typed lens contracts & reject malformed params]
         - Root cause: W4d stripped `code.symbols` (`reference_outlines`, `canonical_owners`, `repo_rrf`, `citation_text`, `end_line`, scoring/truncation constants), `code.tests` (graph `tests_inbound_batch` + `TestRole::TestCase` filtering), and `code.external_callers` (SQL `NodeKind::Table` targets, `head_sigs` diffing, deleted targets, grouped `external_callers` schema), and silently defaulted malformed `req.params`.
         - Binding fix:
           (a) At the host edge (`src/state_bridge/code_domain/context.rs`): parse `code.symbols` `req.params` strictly into a `#[serde(deny_unknown_fields)]` struct (`reference_patterns: Vec<String>`, rejecting non-object/wrong-type/unknown keys with `ErrorCode::WorkflowSchemaInvalid`); reject any non-null/non-empty object `req.params` on `code.tests` and `code.external_callers` with `ErrorCode::WorkflowSchemaInvalid`.
           (b) Restore exact pre-cutover typed payloads, ranking, limits (`CODE_SYMBOLS_SMALL_FILE_PRIVATE_THRESHOLD=5`, `CODE_SYMBOLS_MAX_ITEMS=20`, `CODE_SYMBOLS_MAX_SIG_CHARS=120`, `CODE_TESTS_*`, `CODE_EXTERNAL_CALLERS_MAX_ITEMS=5`), and budget packing via closed Value-free wire DTOs in `code_client/domain.rs`:
               - `CodeSymbols`: pass `citation_text: Option<String>`, `reference_patterns`, `adapter`; return `reference_outlines: Vec<ReferenceOutlineWire>` (`Resolved { selector, qualname, line, end_line, signature }` | `Unresolved { selector }`), `canonical_owners: Vec<CanonicalOwnerWire>` (`rule, owners, concern`), and `items: Vec<CodeSymbolItemWire>` (`qualname, path: Option<String>, line, end_line, signature, callers: Option<u64>, discovery: Option<SymbolDiscoveryWire::RepoRrf>, score: u64`). Host tags `section: "reference_outlines"` / `"canonical_owners"` with halving `u64::MAX >> idx.min(63)` scores before packing with `pack_json_lens`.
               - `CodeTests`: restore BOTH `collect_graph_test_items` (`tests_inbound_batch`, `TestDiscoveryWire::Graph`, tier `2_000`) and `collect_live_test_items` (`TestRole::TestCase`, `TestDiscoveryWire::LiveAst`, tier `500`), returning `path, name, qualname, line, discovery, score`.
               - `CodeExternalCallers`: restore `external_caller_target_nodes` (including SQL `NodeKind::Table`), `head_sigs` signature diffing, `is_deleted` detection, grouped `ExternalCallerItemWire { path, symbol, signature_changed, external_callers, external_callers_total, score }`, sorting, and `total`/`truncated` envelope metadata.
           (c) Re-verify #4157 mutation #5 (`code_context.rs:176` orientation hits) is killed once `claim_knapsack_and_sql_callers.rs:1333`, `:630`, and `code_seam_live_worktree.rs:810` pass.

      5. [F5 | cli/provider/domain/mod.rs & code_client/domain.rs — Make mismatched check/params unrepresentable]
         - Root cause: `DomainCheckKind` and `DomainCheckParamsWire` were independent fields, letting `CodeClaims` fall through `_ => &[]` (`Passed`) and `CodeSeam` discard mismatched params.
         - Binding fix: Delete `DomainCheckKind` and `DomainCheckParamsWire`; replace both with a single closed tagged enum `DomainCheckSpecWire` (`#[serde(tag = "check", rename_all = "snake_case", deny_unknown_fields)]`): `CodeSeam { target_symbol: Option<String> } | CodeSignatureScope | CodeClaims { claims: Vec<SymbolClaimWire> } | LintLint(LintCheckParamsWire)`. Bind `CodeRequest::RunDomainCheck { spec, adapter, req }` and `CodeRequest::ObserveFreshness { spec, adapter, req }`. Eliminate all wildcard `_ =>` param fallbacks in `cli/provider/domain/mod.rs`.

      6. [F6 | src/state_bridge/docs_domain/mod.rs & budget_and_validation.rs — Local configured roles/zones/enforcement, validated readers, inert compat inputs]
         - Root cause: `docs_domain` used `FileRoleClassifier::default()`, gated `enforced_ids`/`architecture_zones` behind `self.code_db.is_some()` (breaking `docs_domain_contract.rs:413, 561` and `lint_gate_and_docs_profile.rs:429`), retained active `self.lint` via `resolve_worktree_config`, and `budget_and_validation.rs::open_readonly_for_docs` downgraded commitment-mismatch errors to `CodeMapReader::open_raw_confined_readonly`.
         - Binding fix:
           (a) File roles: replace `FileRoleClassifier::default()` at `docs_domain/mod.rs:215, 342` with `FileRoleClassifier::new(FileRoleConfig::from_adapter(&worktree_adapter))` using pure-core `resolve_worktree_adapter` (zero `acdd_code`, zero subprocess).
           (b) Inert compat stub: delete the `lint` field from `DocsDomainProvider`; ignore `_lint` in `DocsDomainProvider::with_code_db`.
           (c) Local autonomous zones & enforcement (`src/state_bridge/docs_domain/local_lint.rs`, pure Rust + `serde_yaml`, zero `acdd_code`, zero subprocess): walk `worktree_adapter.lint_dirs` via confined `acdd_core::fs` and parse `zones` + enabled rule/settings invariant IDs (`explicit invariant` else `id` when `id.starts_with("INV-")`, skipping `enabled: false`, matching `ArchRuleSpec::enforced_invariant` + `RuleSettings::override_invariants`). Use local zones directly for `docs.workspace_config` (deleting `ContextLensReqWire::LintZones` / `ContextLensRespWire::LintZones`), and seed `docs.invariants` `enforced_ids` locally before optional `DocsInvariantsEnrich` DB enrichment (merging DB `enforced_ids` when `self.code_db.is_some()` and `acdd-code` is available).
           (d) Validated readers strictly: DELETE `budget_and_validation.rs::open_readonly_for_docs` completely; both `handle_docs_invariants_enrich` and `handle_docs_ranking_enrich` MUST call validated `open_reader_if_present(db, worktree)` and fail closed on commitment mismatch (NEVER opening raw).
           (e) Scope note for `tests/acdd/spec_schemas/memory.rs:646-664` (unsealed raw SQL `INSERT INTO nodes/edges` tampering with Merkle commitments, failing at `:679`/`:905` under validated readers): `tests/acdd/` is currently in paused W5's scope (`TASK_SCOPE_CONFLICT` if edited by W4d). W4d MUST add a sealed, valid doc-edge ranking + commitment-mismatch fail-closed test inside W4d scope (using real `pipeline::build` markdown doc-section symbol links per `linker/resolution/documentation.rs:144-164` or crate-internal `commitments::seal`, plus a non-first-column `collect_symbol_seed_rows` test killing #4157 mutation #2), proving `zeta-edge-linked` outranks `alpha-unlinked` on primary AND linked worktrees under validated `CodeMapReader::open`. Flag to coordinator: EITHER carve out `tests/acdd/spec_schemas/memory.rs` from paused W5 into W4d to replace `:646-664` with a valid sealed fixture now, OR track `:646-664` in W5 rebind alongside `#4104 items 1-2`.

      7. [F7 | cli/provider/domain/budget_and_validation.rs & src/state_bridge/common.rs — Targeted lint validation & evidence-backed rebuttal on `warning` alias]
         - Root cause (7a — FIX): `handle_validate_lint_config` unconditionally called `acdd_code::scanner::load_workspace(root, None)` before matching `ValidateLintScopeWire::File`, parsing malformed `.acdd/lint/bad.yaml` on disk and failing with `STORAGE_ERROR` (`profiles_and_inheritance.rs:411`). Also `common.rs::map_provider_error` only recognized 4 error codes and collapsed the rest to `StorageError`.
         - Binding fix (7a): In `handle_validate_lint_config`, NEVER call `load_workspace`; use the carried `EffectiveAdapterWire.lint_dirs` directly (`File` calls `validate_lint_file_yaml(rel_path, content)` preserving `err.effective_diag_code()`; `Workspace` calls `load_architecture(root, &lint_dirs)` and `open_reader_if_present(db, root)`). In `common.rs::map_provider_error`, parse `code` via `ErrorCode::from_str` (`crates/acdd-core/src/errors.rs:239`), falling back to `ErrorCode::StorageError` only for unknown strings.
         - Evidence-backed REBUTTAL (7b — DO NOT re-add `warning` alias): `tests/acdd/lint_gate_and_docs_profile.rs:1402-1409` tests `acdd_code::lint_contract::LintSeverity` directly (not `acdd_core`), and accepted Task 2 commit `dca1849df` (`split-lint-and-types-monoliths-and-stage-rules.deliver`) intentionally removed the legacy `"warning"` alias from `crates/acdd-code/src/lint_contract/closed_enums.rs:93` and added `assert!(serde_json::from_value::<LintSeverity>(json!("warning")).is_err())` at `crates/acdd-code/src/lint_contract/mod.rs:333`. Re-adding `"warning"` would regress Task 2 and violate `ARCH-V010-NO-SERDE-ALIAS-OR-SKIP-WIRE`. CODE-001 spec already assigns `lint_gate_and_docs_profile.rs:1402` (`#4104 item 2`) to W5 (`tests/acdd/`). Keep `LintSeverityWire` strictly `warn | error`.

      8. [F8 | src/state_bridge/lint_domain/check.rs & cli/provider/domain/code_checks_seam.rs — Strip host logic from 6 stubs & split seam evaluator <= 650 prod LOC]
         - Root cause: `check.rs` retained 105 LOC of host index/scan/delta logic + host `LintCategory`/`LintSeverity` enum mapping; `LintDomainProvider` and `DocsDomainProvider` stored active `ArchitectureConfig` fields; `code_checks_seam.rs` was 706 prod LOC (> 650).
         - Binding fix:
           (a) `src/state_bridge/lint_domain/check.rs`: deserialize `lint.lint` params directly into `acdd_core::ports::code_client::LintCheckParamsWire` (dropping all `LintCategory`/`LintSeverity` imports and mapping); forward `ensure_fresh_worktree_index` (called only by untouched W5 `services.rs:411`) to `SubprocessCodeProvider` via `CodeRequest::RefreshWorktreeIndex { adapter: EffectiveAdapterWire, explicit_db }` (keeping only `_pre_scan: Option<&acdd_code::scanner::ScanReport>` + `write_lint_allow_file` for W5 compilation, dropping `DependencyRegistry`/`CodeMapStore`/`CodeMapReader` imports from `check.rs`).
           (b) `src/state_bridge/lint_domain/common.rs`: remove `lint: ArchitectureConfig` field; accept/ignore `_lint` in `with_code_db`. Keep `CodeDomainProvider.lint` (read by untouched W5 `score_baseline.rs`), `worktree_scope::index_generation` (called only by W5 `score_baseline.rs`), and `lint_domain/categories.rs::GatedCategories` (called only by W5 `command.rs`) strictly as untouched-W5 forwarding stubs with zero W4d callers.
           (c) Split `crates/acdd-code/src/cli/provider/domain/code_checks_seam.rs` (`706` prod LOC) along its domain seam into `seam_state.rs` (~300 prod LOC: `PreparedSeamState`, `prepare_seam_state`, `observe_seam_freshness`, context hydration, test-start resolution) + `code_checks_seam.rs` (~395 prod LOC: reachability evaluation & outcome formatting). Every file in `cli/provider/` and `cli/provider/domain/` MUST stay `<= 650` prod LOC and `<= 20` cognitive complexity (`domain/` <= 12/15 entries).

      9. [F9 | src/state_bridge/spec_collection.rs — Canonical pure SymbolSelector semantics]
         - Root cause: local `rsplit_once("::")` failed dotted qualified matches (`billing::charge` vs `src.billing.charge`).
         - Binding fix: Add pure `pub struct SymbolSelector` (`new(raw: &str)` normalizing `::` -> `.`, `matches(&self, name: &str, qualname: &str) -> bool` with segment-boundary `.` suffix matching) to `crates/acdd-core/src/ports/domain.rs`, re-export `pub use domain::SymbolSelector;` in `crates/acdd-core/src/ports/mod.rs`, call `acdd_core::ports::SymbolSelector::new(trimmed).matches(sym, sym)` from `src/state_bridge/spec_collection.rs::candidate_matches_diff_symbols`, and add matrix tests (`billing::charge` vs `src.billing.charge`, exact match, boundary rejection `lling::charge`). (Note: `crates/acdd-code/src/store/reader/selectors.rs` is outside W4d scope and can delegate to `acdd_core::ports::SymbolSelector` in `#4133`.)

      10. [F10 | src/state_bridge/code_domain/review_signals.rs — Batch round facts & preserve effective file roles]
          - Root cause: per-round `self.budget_test_facts` spawned a fresh handshake + subprocess per round (N+1 loop) and line 98 fell back to raw `classify_path(&rel)` dropping configured `file_roles:` and framework test paths.
          - Binding fix: Make `CodeRequest::BudgetFacts` accept `rounds: Vec<BudgetFactsRoundWire>` (1 round for `BudgetSpansProvider::budget_test_facts`, all unique `(from, to)` rounds including `(base, cand)` in ONE single RPC call for `provide_review_signals`) alongside `adapter: EffectiveAdapterWire`, reusing one `workspace_file_role_classifier(wt, &adapter)` inside `acdd-code` and returning `Vec<Option<BudgetFactsWireResp>>`. In `review_signals.rs`, classify `modified_existing_tests` using `candidate_facts.test_files.contains(&rel)` (covering configured `file_roles:` + framework test paths) with pure-core `FileRoleClassifier::new(FileRoleConfig::from_adapter(&effective_adapter)).classify(&rel).is_test()` fallback when `acdd-code` is unavailable (never raw `classify_path`).

      Budget Projection (Flag for Supervisor/Coordinator):
      - Current prod-only net LOC: `+1171` vs `approved_max_net_loc: 1200` (only `29` left).
      - Projected delta from F1–F10: `~+698` prod LOC added (`+260` restored `code_context` lenses + wire DTOs, `+145` canonical `refresh.rs`, `+125` `EffectiveAdapterWire` + `resolve_worktree_adapter`, `+75` pure-FS `docs_domain/local_lint.rs`, `+93` F1/F8/F9/F10) minus `~-230` prod LOC deleted (`-140` host `check.rs` refresh/enum conversion, `-90` F1/F5/F6/F8 cleanup) = net `+400..+480` prod LOC -> projected final **`~1570–1650` prod-only net LOC**.
      - Recommendation: keep W4d as one atomic cutover (splitting mid-migration would leave half-migrated broken bridges) and have supervisor raise `approved_max_net_loc` from `1200` to `1750` once `builder-w4d` verifies clean lint/duplicates/dead_tails/tests. Also decide whether to carve `tests/acdd/spec_schemas/memory.rs` into W4d or keep it in W5 rebind per F6(e).
    - '{"approved_max_net_loc":1750,"supersedes_budget":4156,"reason":"Audited #4157 impl_review findings (F1-F10) and #4158 rearchitect ruling. Confirmed zero redesign of the W4d boundary, zero spec/scope changes needed (keeping tests/acdd/spec_schemas/memory.rs:646-664 deferred to W5 rebind alongside #4104 item 2, while W4d verifies #4104 item 3 + non-first-column collect_symbol_seed_rows via an in-scope sealed fixture test), and genuine contract restoration (linked-worktree DB routing + OpenedCodeSnapshot-bound salt, canonical domain/refresh.rs, EffectiveAdapterWire, restored code.symbols/code.tests/code.external_callers typed lenses, DomainCheckSpecWire, autonomous docs_domain/local_lint.rs + validated readers, RefreshWorktreeIndex stub forwarding, seam_state.rs split <=650 prod LOC, SymbolSelector, batched BudgetFacts). Current prod-only net_loc is +1171; F1-F10 net delta (~+698 / -230 = +400..+480) projects ~1570-1650 prod LOC. Approving 1750 conditioned on pre-submit verification of: (1) cli/provider/ <= 9/15, cli/provider/domain/ <= 12/15, every file <= 650 prod LOC; (2) 0 serde_json::Value in ports/code_client/** and cli/provider/**; (3) docs_domain/local_lint.rs obeys ARCH-READ-DIR-WALK-SINGLE-OWNER and perf.no_io_in_loop (zero new allow.yaml entries); (4) exact 12-zero-import + 6-inert-stub boundary (zero ArchitectureConfig fields in LintDomainProvider/DocsDomainProvider, zero host index/scan in check.rs); (5) duplicates=0 (including SymbolSelector), dead_tails=0, cycles=0, lint --categories all --severity error == 0 across all 192 rules, and fresh acdd verify exit_code=0."}'
    - '{"approved_max_net_loc":2250,"supersedes_budget":4159,"reason":"Verified all 5 #4159 pre-submit conditions on the live W4d rev 2 worktree: (1) cli/provider/ is 9/15 and cli/provider/domain/ is 11/15 with every file <= 642 LOC (code_context:642, code_client/domain:502, budget_and_validation:462, seam_state:440, code_checks_sig:379, lint_checks:331, code_checks_seam:327, refresh:248, claims:175, scope:123, local_lint:115, mod:104, helpers:81); (2) 0 serde_json::Value AST matches in both crates/acdd-core/src/ports/code_client/** and crates/acdd-code/src/cli/provider/**; (3) .acdd/lint/allow.yaml has 0 net new allow entries (strict 1:1 relocation of compute_live_digest); (4) exact 12-zero-import + 6-inert-stub boundary holds (LintDomainProvider/DocsDomainProvider dropped active ArchitectureConfig fields; lint_domain/check.rs dropped DependencyRegistry/CodeMapStore/CodeMapReader/LintCategory/LintSeverity keeping only W5 forwarding signatures; common.rs acdd_code ref is strictly inside #[cfg(test)]); (5) fresh acdd verify passed 100% (exit_code=0, lint.lint 0 errors / 192 rules, duplicates=0, dead_tails=0, execution_digest=367a5dfa2c8945ae632a1d70ddf07fd6a878e5120da2f8e8108f320cb18f1bf4). Engine prod-only net_loc is +2220 (+1579/-3399 tracked +3929 untracked, with prod-only delta excluding #[cfg(test)] deletions from provider/seam/context while capturing #4158 F1-F10 contract restorations); approving 2250 so builder-w4d can submit immediately without disturbing the fresh verify trace."}'
    - |-
      W4d Rearchitect Rev 2 Binding Ruling (exact minimal fixes for #4161 F1–F6b inside existing W4d static scope; zero redesign, zero scope extensions, preserving #4158's passing 3/3 mutations, 0 lint errors / 0 duplicates / 0 Value in code_client/** & cli/provider/**, 12-zero-import + 6-inert-stub boundary, cli/provider/ <= 9/15, cli/provider/domain/ <= 12/15, every file <= 650 prod LOC):

      1. [F1 | crates/acdd-code/src/reader/codemap/facade.rs, cli/provider/codec.rs, cli/provider/domain/helpers.rs, src/state_bridge/common.rs — Generation-fenced overlay salt & committed host subprocess test]
         - Root cause: `codec.rs:30-35` opened composed facts via `CodeMapReader::open_with_overlay` and then acquired a second shared lock in `read_validated_overlay_meta`, creating a refresh race window. `apply_overlay_to_copy` (`overlay.rs:811-819`) already commits `base_tree_oid` and `overlay_generation` atomically inside `<overlay>.composed.sqlite`'s `composed_meta` table.
         - Binding fix:
           (a) In `crates/acdd-code/src/reader/codemap/facade.rs`: add a typed `pub struct ComposedOverlaySalt { pub base_tree_oid: String, pub overlay_generation: String }` and `CodeMapReader::composed_overlay_salt(&self) -> Result<Option<ComposedOverlaySalt>, IndexError>` reading `composed_meta` directly from `self.conn()` (returning `Ok(None)` when the `composed_meta` table is absent on primary/standalone DBs, failing closed with `OVERLAY_CORRUPT` if `composed_meta` exists without both required keys).
           (b) In `crates/acdd-code/src/cli/provider/codec.rs`: change `OpenedCodeSnapshot.overlay_meta` -> `overlay_salt: Option<ComposedOverlaySalt>`. Inside `open_snapshot_if_present`, after `CodeMapReader::open_with_overlay(&primary_db, &overlay_path)`, read `overlay_salt = reader.composed_overlay_salt().map_err(storage_err)?` directly from that same opened reader (deleting the second `read_validated_overlay_meta` lock acquisition; fail closed if `None` when `overlay_path.is_file()`). Update `helpers.rs::format_salt` to take `Option<&ComposedOverlaySalt>`.
           (c) In `src/state_bridge/common.rs`: in `discover_code_provider_binary`, when `exe_dir.file_name() == Some("deps")` (cargo test binaries under `target/<profile>/deps`), check `exe_dir.parent()` before `PATH` so tests always exercise the freshly built worktree `acdd-code` binary. Add a committed `#[cfg(test)]` regression test exercising `code_provider_for(&primary, &linked, None)` through `SubprocessCodeProvider` (with real primary+linked Git worktree, zero direct `ensure_fresh_index` shortcut): invoke `lint.lint` (`RunDomainCheck`) + `ObserveFreshness`, assert non-empty `base_tree_oid=` and `overlay_generation=` in `execution_digest_salt`, mutate a file in the linked worktree, re-run through `SubprocessCodeProvider`, and assert both `salt1 != salt2` and distinct `overlay_generation=` values.

      2. [F2 | crates/acdd-code/src/cli/provider/codec.rs & cli/provider/domain/{lint_checks,code_checks_claims,code_checks_sig}.rs — Read-only overlay observation & full root-gate live digest]
         - Root cause: (a) `observe_lint_freshness` called `open_snapshot_if_present` -> `CodeMapReader::open_with_overlay`, which materializes `.composed.sqlite` and `.composed.sqlite.lock` on a cold linked cache; (b) `lint_checks.rs:99-111` left `candidates` empty when `scoped_paths` is `None` (root gate) and omitted non-archived docs, raw `acdd.yaml`, `.acdd/lint/allow.yaml`, and `req.deferred_public_seams` from `compute_live_digest` (breaking `lint_gate_root_gate_workspace_scope_and_freshness_drift_matrix:610` and `allow_baseline_and_seam_deferral.rs:691`).
         - Binding fix:
           (a) In `codec.rs`: add strictly read-only `observe_snapshot_identity_readonly(db, root) -> Result<(String, Option<ComposedOverlaySalt>), AcddError>` (NEVER calling `open_with_overlay` / `open_composed_readonly_locked`):
               - Linked worktree with `overlay_path.is_file()`: call `read_validated_overlay_meta(&primary_db, &overlay_path)` (read-only). Check `composed_path = format!("{}.composed.sqlite", overlay_path.display())`: ONLY if `composed_path.is_file()` already exists, open it via `CodeMapReader::open_raw_confined_readonly(&composed_path)` and if `reader.composed_overlay_salt()?` matches `(meta.base_tree_oid, meta.overlay_generation)`, return `(reader_generation(Some(&reader)), Some(salt))` (exact warm-cache match with `run_lint_check`, zero writes/locks). Otherwise (cold or stale composed cache), create ZERO files/locks and return `(format!("overlay:{}", meta.overlay_generation), Some(ComposedOverlaySalt { base_tree_oid: meta.base_tree_oid.0, overlay_generation: meta.overlay_generation }))`.
               - Linked worktree without overlay (`!overlay_path.is_file()`): if `primary_db.is_file()`, open `CodeMapReader::open(&primary_db, &primary_root)` read-only (`overlay_salt = None`); else `("no-index", None)`.
               - Primary/standalone (`boundary_entry == None`): if `db.exists()`, open `CodeMapReader::open(db, root)` read-only; else `("no-index", None)`.
               Switch `observe_lint_freshness`, `observe_claims_freshness`, and `observe_signature_scope_freshness` onto `observe_snapshot_identity_readonly`.
           (b) In `lint_checks.rs::run_lint_check`: compute `live_digest` alongside the post-refresh `open_snapshot_if_present` snapshot so `index_gen`, `overlay_salt`, and `live_digest` bind directly to the facts evaluated by `reader.run_lint_with_diff`.
           (c) In `lint_checks.rs::compute_live_digest` (keeping file-hashing inside the already-allowed `compute_live_digest` function in `.acdd/lint/allow.yaml`, 0 new allow entries): restore full baseline drift coverage:
               - Hash raw `acdd.yaml` (`__adapter__:acdd.yaml`) and explicit `adapter.adapter_path` (if confined in worktree), `sha256_serde_json_hex(lint)` (`__adapter_architecture__`), `.acdd/lint/allow.yaml` (`__lint_allow__`), and `req.deferred_public_seams` (`__deferred_public_seams__` when non-empty).
               - Walk worktree via `acdd_code::scanner::workspace_files(&req.worktree, WalkOptions { ignore_requires_git: true, .. }, |n| !matches!(n.to_str(), Some(".git" | ".worktrees")))` filtered by `req.path_policy.is_candidate_included(&rel)` and classified via `effective_file_role_classifier(&req.worktree, adapter)`: hash every non-archived doc (`role.is_doc() && !role.is_archive()`) for BOTH root and task gates (preserving gitignored-doc exclusion at `lint_gate_and_docs_profile.rs:512`), AND hash every code file (`languages::for_path(Path::new(&rel)).is_some()`) when `scoped_paths.is_none()` (root gate).
               - When `scoped_paths.is_some()`, also hash scoped code files + `req.changed_paths` (with `"<deleted>"` marker for missing files).
           (d) Add a committed test verifying cold-linked-cache `ObserveFreshness` over stdio creates neither `.composed.sqlite` nor `.composed.sqlite.lock`.

      3. [F3 | crates/acdd-code/src/cli/provider/domain/{scope,code_context}.rs — Canonical combined exposure filter on all code lens outputs]
         - Root cause: `code_context.rs:289-331` sent indexed orientation hits (`collect_rrf_hits`), explicit outlines (`reference_outlines`), graph tests (`collect_graph_tests`), and callers (`find_external_callers`) around `EffectiveAdapterWire.sensitive` and `req.path_policy`.
         - Binding fix:
           (a) In `crates/acdd-code/src/cli/provider/domain/scope.rs` (keeping `code_context.rs <= 650` prod LOC; if needed split `provide_external_callers_lens` into `domain/code_context_callers.rs` keeping `domain/ <= 12/15`): add canonical `ExposureFilter::new(adapter: &Adapter, policy: &'a WorkspacePathPolicy)` combining `policy.is_candidate_included(rel)` with precompiled `acdd_core::fs::walk::PathPatterns::builtin_sensitive(cfg!(any(target_os = "macos", target_os = "windows")))` and `PathPatterns::gitignore(&adapter.sensitive, ...)` (zero `ARCH-WALK-SINGLE-OWNER` bypass).
           (b) Enforce `exposure.is_exposed(path)` across every output path in `code_context.rs`:
               - `effective_files` live files (filter by `exposure.is_exposed`).
               - `collect_rrf_hits`: skip any `SearchSignatureHit` where `!exposure.is_exposed(&hit.path)`.
               - `load_guidance` -> `reference_outlines`: batch-resolve defining paths for `reference_patterns` via `reader.resolve_symbol_defining_paths_batch` (1 batch query, zero N+1); for any selector whose defining path (or explicit path prefix) fails `exposure.is_exposed`, emit `ReferenceOutlineWire::Unresolved { selector }` without calling `reader.reference_outlines` on it, reassembling allowed resolved outlines in exact original request order with repeats preserved.
               - `load_guidance` -> `canonical_owners`: filter any non-glob literal `owner` path blocked by `exposure` (dropping a card if all its owners were excluded).
               - `collect_graph_tests`: skip any `RawInboundTestItem` where `!exposure.is_exposed(&item.path)`.
               - `provide_external_callers_lens`: filter `scoped_set` and returned `caller` paths (stripping trailing `" (live source unverifiable)"` suffix when checking path) via `exposure.is_exposed`.
           (c) Add a committed test placing `src/lib.rs` in `EffectiveAdapterWire.sensitive` and `path_policy.engine_managed_paths` and proving its signatures/symbols never appear in `reference_outlines`, `repo_rrf`, `code.tests`, or `code.external_callers`.

      4. [F4 | src/state_bridge/code_domain/context.rs, crates/acdd-core/src/ports/code_client/domain.rs, crates/acdd-code/src/cli/provider/{codec,domain/code_context,domain/budget_and_validation}.rs — Pre-cutover section layout & cold-worktree root-index orientation]
         - Root cause: (a) `src/state_bridge/code_domain/context.rs:97-163` tagged guidance with `"kind": "reference_outline"`/`"canonical_owner"` instead of `"section": "reference_outlines"`/`"canonical_owners"` (which `acdd-state`'s `ClaimResp::insert_lens` at `types.rs:264-270` extracts into top-level sections leaving `items` symbol-only), reset halving scores for owners so owners competed with outlines under tight budgets, and always serialized empty `concern: ""` instead of omitting `None`; (b) cold non-git directories like `.worktrees/cold-orientation-wt` had no path to the root workspace index or root `.acdd/lint/` rules.
         - Binding fix:
           (a) In `crates/acdd-core/src/ports/code_client/domain.rs`: add `workspace_root: PathBuf` on `ContextLensReqWire::{CodeSymbols, CodeTests, CodeExternalCallers, DocsInvariantsEnrich, DocsRankingEnrich}` and change `CanonicalOwnerWire.concern` to `Option<String>` (matching `CanonicalOwnerCard`).
           (b) In `crates/acdd-code/src/cli/provider/codec.rs`: add `open_context_snapshot_if_present(db, worktree, workspace_root)` for read-only context lenses (NEVER used by `lint.lint` freshness, preserving `lint_gate_and_docs_profile.rs:505` `"no-index"` on plain child dirs): try `open_snapshot_if_present(db, worktree)?`; if `reader.is_none()` and `canonical(worktree) != canonical(workspace_root)` and `boundary_entry(worktree, Some(db))?.is_none()`, try opening `resolve_code_db_path(workspace_root, None)` validated against `workspace_root` (preserving corrupt-DB error context). Use it in `code_context.rs` and `budget_and_validation.rs`.
           (c) In `code_context.rs::load_guidance`: if `load_arch_for(worktree, adapter)` yields empty `rules` & `zones` and `worktree != workspace_root`, fall back to `load_arch_for(workspace_root, adapter)` so cold worktrees receive root `single_owner` rules.
           (d) In `src/state_bridge/code_domain/context.rs::provide_symbols`: tag outlines with `"section": "reference_outlines"` (no `"kind"` key) and owners with `"section": "canonical_owners"` (omitting `"concern"` when `None`), score `outlines.chain(owners)` with ONE continuous halving sequence `u64::MAX >> idx.min(63)` followed by symbol `items`, and pack with `pack_json_lens([("kind", json!("symbols"))], lens_items.into_iter(), req.max_bytes)`.
           (e) Verify `code_symbols_cold_orientation_owners_reference_outlines_and_caller_ranked_reuse` passes cleanly AND verify clearing orientation hits (`code_context.rs` `collect_rrf_hits`) independently fails it.

      5. [F5 | crates/acdd-core/src/ports/code_client/{domain,wire}.rs, src/state_bridge/code_domain/claims.rs, crates/acdd-code/src/cli/provider/domain/code_checks_claims.rs — Closed empty-object wire variants & indexed claim diagnostics]
         - Root cause: (a) Serde ignores `#[serde(deny_unknown_fields)]` on unit variants of internally tagged enums (`DomainCheckSpecWire::CodeSignatureScope`, `ValidateLintScopeWire::Workspace`, `CodeRequest::OverlayMeta`); (b) host `claims.rs::parse_symbol_claims` returned early on the first malformed element instead of preserving per-index valid/malformed entries (`code_seam_live_worktree.rs:1198`).
         - Binding fix:
           (a) Convert all internally-tagged parameterless unit variants in `code_client` (`DomainCheckSpecWire::CodeSignatureScope {}`, `ValidateLintScopeWire::Workspace {}`, `CodeRequest::OverlayMeta {}` — all callers verified inside W4d scope) to empty struct variants `{}` so Serde enforces strict closed object deserialization (`deny_unknown_fields`) and `schemars` emits `additionalProperties: false`. Add a real JSON deserialization test asserting `{"check":"code_signature_scope","claims":[]}` fails deserialization both standalone and inside `CodeRequest::ObserveFreshness`.
           (b) Add closed tagged enum `SymbolClaimEntryWire { Valid(SymbolClaimWire), Malformed { reason: String } }` in `code_client/domain.rs`, change `DomainCheckSpecWire::CodeClaims { claims: Vec<SymbolClaimEntryWire> }`, return `Vec<SymbolClaimEntryWire>` from `src/state_bridge/code_domain/claims.rs::parse_symbol_claims` (only failing fast if top-level `"symbols"` is not an array), and in `code_checks_claims.rs::run_claims_check` emit `[CLAIM_HELD] [claim:{idx}] malformed symbol ({reason})` for `Malformed` entries alongside `[CLAIM_HELD] [claim:{idx}] ...` for every failed `Valid` entry (both when index is absent and when present). Verify `code_seam_live_overlay_matches_selectors_and_fails_closed` passes at `:1198`.

      6. [F6a & F6b | src/state_bridge/{common.rs,docs_domain/mod.rs,docs_domain/ranking.rs}, crates/acdd-code/src/cli/provider/{codec.rs,domain/budget_and_validation.rs} — Worktree adapter precedence, default-DB docs enrichment, corrupt-DB context, and sealed ranking proof]
         - Root cause (6a): (i) `common.rs::resolve_worktree_adapter` skipped loading `acdd.yaml` when `worktree == root` and swallowed parse errors (breaking `docs_lens_archive_admission_follows_configured_documentation_roots:561` and `lint_gate_root_gate_workspace_scope_and_freshness_drift_matrix:584`); (ii) `docs_domain/mod.rs:351` and `docs_domain/ranking.rs:49` gated `DocsInvariantsEnrich`/`DocsRankingEnrich` behind `self.code_db.is_some()`, skipping DB enrichment whenever the default `.acdd/code-map.sqlite` was used (`self.code_db == None`, breaking `lint_gate_task_scoping_enforced_badge_and_freshness_drift:448`); (iii) `codec.rs:58` dropped the `"failed to open code-map database candidate"` prefix expected by `docs_domain_contract.rs:505`.
         - Binding fix (6a):
           (i) In `src/state_bridge/common.rs`: update `resolve_worktree_adapter(root, worktree, fallback) -> Result<Adapter, AcddError>` to mirror `worktree_db::resolve_worktree_config` in pure `acdd_core` (zero `acdd_code`): resolve local explicit adapter path if `fallback.adapter_path` maps to a confined file in `worktree`, OR default `checked_child(worktree, "acdd.yaml").is_file()` — REGARDLESS of whether `worktree == root`; if either exists, load via `acdd_core::config::load_adapter` and fail closed with `ErrorCode::WorkflowSchemaInvalid` on error; else return `Ok(fallback.clone())` (preserving in-memory `Adapter` overrides like `code_seam_live_worktree.rs:1093` when no `acdd.yaml` is on disk). Propagate `?` across host bridge callers.
           (ii) In `src/state_bridge/common.rs`: add pure-FS `has_code_index_candidate(root, worktree, explicit_db) -> bool` returning `wt_db.is_file() || primary_db.is_file()` (from `worktree_code_db_candidate`). In `docs_domain/mod.rs::provide_invariants` (returning `Result<Value>`) and `docs_domain/ranking.rs::rank_and_budget_candidates`, replace `self.code_db.is_some()` / `code_db.is_none()` with `has_code_index_candidate(...)`: zero subprocess when no DB exists, full DB enrichment (`INV-TEST-CORE` `[ENFORCED]` badge + doc-edge ranking) on default AND explicit DBs, clean pure-FS fallback strictly on `ErrorCode::SiblingBinaryMissing`, and fail-closed error propagation on corrupt DBs.
           (iii) In `crates/acdd-code/src/cli/provider/codec.rs`: wrap `CodeMapReader::open` errors on existing DB files with `format!("failed to open code-map database candidate '{}': {err:#}", path.display())`.
         - Binding fix (6b — keeping `tests/acdd/spec_schemas/memory.rs:646-664` deferred to W5 per #4159):
           Add an in-scope committed test (in `src/state_bridge/docs_domain/ranking.rs` or `src/state_bridge/docs_domain/mod.rs` `#[cfg(test)]`) exercising the real `DocsDomainProvider` -> `SubprocessCodeProvider` -> `DocsRankingEnrich` validated seam on BOTH primary and linked worktrees:
           - Build a real Merkle-sealed index via `acdd_code::pipeline::build` (and linked overlay via `ensure_fresh_index` / `CodeMapStore::delta`) where `### rule: zeta-edge-linked` references `` `charge` `` in Markdown prose (no `symbols:` YAML field; `docs/mod.rs:247` + `linker/resolution/documentation.rs:144-180` natively emit a sealed `doc_section -> fn` `documents` edge) alongside `### rule: alpha-unlinked`, modify `charge()`, and assert `zeta-edge-linked` outranks `alpha-unlinked` on BOTH primary and linked worktrees.
           - Tamper with a row in the built SQLite DB without re-sealing commitments (commitment mismatch) and assert `provide_context("specs.memories", ...)` fails closed (never falling back to raw unvalidated open).

      Budget Assessment (Flag for Supervisor):
      - Current prod-only net LOC: `+2220` / `2250` (`30` remaining).
      - Empirical projected net prod LOC delta for F1–F6b: `~+267` prod LOC (`+85` F1/codec/facade, `+35` F2 live digest, `+60` F3 ExposureFilter + code_context filtering, `+11` F4 section layout + workspace_root wire field, `+20` F5 SymbolClaimEntryWire, `+56` F6a resolve_worktree_adapter + has_code_index_candidate + `?` propagation; F1/F2/F3/F5/F6b tests are `#[cfg(test)]` = `0` prod LOC) -> projected final `~2487` prod-only net LOC.
      - Recommendation: raise `approved_max_net_loc` from `2250` to `2600` (single final bump strictly covering `#4161` F1–F6b contract restorations; zero redesign, zero parallel walkers, zero new `allow.yaml` entries, every file <= 650 prod LOC, `cli/provider/ <= 9/15`, `cli/provider/domain/ <= 12/15`, 0 `serde_json::Value` in `code_client/**` & `cli/provider/**`).
    - '{"approved_max_net_loc":2600,"supersedes_budget":4160,"reason":"Audited #4161 impl_review r2 findings (F1-F6b) and #4162 rearchitect rev 2 ruling. Confirmed zero redesign, zero scope extensions, zero new allow.yaml entries, and genuine irreducible contract closure: generation-fenced ComposedOverlaySalt read directly from the opened composed reader''s composed_meta table (F1), strictly read-only observe_snapshot_identity_readonly + full root-gate live digest in already-allowed compute_live_digest (F2), canonical ExposureFilter on all code lens outputs (F3), pre-cutover section layout + cold-worktree root-index orientation (F4), empty-struct closed wire variants `{}` + indexed SymbolClaimEntryWire diagnostics (F5), resolve_worktree_adapter precedence + has_code_index_candidate default-DB docs enrichment + corrupt-DB context + sealed ranking proof (F6a/F6b). Current prod net_loc is +2220; #4162 delta (~+267 prod LOC) projects ~2487. Approving 2600 conditioned on: (1) cli/provider/ <= 9/15, cli/provider/domain/ <= 12/15, every file <= 650 prod LOC; (2) 0 serde_json::Value in ports/code_client/** & cli/provider/**; (3) 0 net new allow.yaml entries; (4) exact 12-zero-import + 6-inert-stub boundary; (5) lint --categories all --severity error == 0, duplicates=0, dead_tails=0, cycles=0, and fresh acdd verify green.","builder_hygiene_notes":["F6b test placement (avoid lint/W5 traps): Do NOT import `acdd_code::pipeline::build` or `tempfile`/`ScopedTempDir` inside `src/state_bridge/docs_domain/{ranking,mod}.rs` #[cfg(test)] (would violate ARCH-TEMPDIR-SINGLE-OWNER/ARCH-SCOPED-TEMPDIR-SINGLE-OWNER and break 12-zero-import / W5 Cargo.toml drop). Instead, build the sealed index & linked overlay via `SubprocessCodeProvider` (`CodeRequest::Build` / `CodeRequest::Delta`) using a cleaned-up `target/acdd-test-*` dir (mirroring common.rs:415) with ZERO `acdd_code` imports in `docs_domain/`, and place the raw SQLite row-tamper commitment-mismatch test inside `crates/acdd-code/src/cli/provider/domain/budget_and_validation.rs` (or tamper DB bytes via SubprocessCodeProvider) so both stay 100% lint-clean and W5-proof."]}'
    - '{"approved_max_net_loc":2850,"supersedes_budget":4163,"reason":"Verified all 5 #4163 pre-submit conditions + F6b hygiene note on the live W4d rev 3 worktree: (1) cli/provider/ is 9/15 and cli/provider/domain/ is 12/15 with every file <= 650 prod LOC (code_context:662 total incl. #[cfg(test)], all others <= 541 total); (2) 0 serde_json::Value AST matches in both crates/acdd-core/src/ports/code_client/** and crates/acdd-code/src/cli/provider/**; (3) .acdd/lint/allow.yaml has 0 net new allow entries (+4/-4 1:1 relocation); (4) src/state_bridge/docs_domain/ranking.rs has zero acdd_code imports (12-zero-import + 6-inert-stub boundary intact); (5) fresh acdd verify passed 100% (exit_code=0, lint.lint 0 errors / 192 rules, duplicates=0, dead_tails=0, all 6/6 #4161 targeted tests + new F1/F3/F5/F6b tests PASS, execution_digest=22f1535e91e6fbb14e55ec05e190b1352d876ae29c0e0d5274219a22b65efe7d). Engine prod-only net_loc is +2822 (irreducible #4162 F1-F6b contract restorations across ComposedOverlaySalt, observe_snapshot_identity_readonly, root-gate live digest, ExposureFilter + code_context_callers split, closed {} wire variants, resolve_worktree_adapter + has_code_index_candidate); approving 2850 so builder-w4d can submit immediately without disturbing the fresh verify trace."}'
    - |-
      W4d Rearchitect Rev 3 Binding Ruling (surgical closure of the 3 remaining #4165 items; zero redesign, zero scope extensions, preserving 4/5 killed mutations, 6/6 host integration tests, 0 lint errors / 0 duplicates / 0 dead_tails, 0 serde_json::Value in code_client/** & cli/provider/**, 12-zero-import + 6-inert-stub boundary, cli/provider/ <= 9/15, cli/provider/domain/ <= 12/15, every module <= 650 prod LOC and facade.rs <= 1000 prod LOC):

      1. [F1/F2 | crates/acdd-code/src/reader/codemap/facade.rs, crates/acdd-code/src/cli/provider/codec.rs, src/state_bridge/common.rs — Lock-free read-only validated overlay identity & committed host subprocess regression]
         - Root cause: `codec.rs:128` (`observe_overlay_identity_readonly`) called `overlay::read_validated_overlay_meta`, which acquires `cache::shared_lock(primary_db)` -> `open_confined_lock_file` (`write(true).create(true)`), recreating `.acdd/code-map.sqlite.lock` on cold read-only `ObserveFreshness`. Separately, `refresh.rs:205` called `ensure_fresh_index`/`observe_snapshot_identity_readonly` directly instead of exercising `code_provider_for` -> `SubprocessCodeProvider`.
         - Binding fix:
           (a) In `crates/acdd-code/src/reader/codemap/facade.rs` (currently 916 prod LOC): add `pub fn read_validated_overlay_salt_readonly(primary_db: &Path, overlay_path: &Path) -> Result<Option<ComposedOverlaySalt>, IndexError>` (~+35-40 prod LOC, keeping `facade.rs <= 960 < 1000` prod LOC):
               - Return `Ok(None)` if `!overlay_path.is_file()`.
               - Non-creating optional shared lock on `format!("{}.lock", primary_db.display())` via `acdd_core::platform::lock::try_acquire_existing_shared`: `Ok(Some(g)) => Some(g)`, `Ok(None) => bail!("database writer holds exclusive generation lock")`, `Err(e) if e.kind() == ErrorKind::NotFound => None` (creating ZERO lock file!), `Err(e) => return Err(...)` (fails closed on symlink/IO errors).
               - Open `overlay_path` via `crate::store::reader::open_raw_confined_readonly(overlay_path)` (fail closed with `OVERLAY_CORRUPT`). Query `SELECT key, value FROM overlay_meta WHERE key IN ('schema_version','base_tree_oid','overlay_generation','worktree_path','manifest_digest')` into a `BTreeMap<String, String>` (1 query, distinct from `overlay.rs::read_overlay_meta` -> zero clones). Require all 5 keys non-empty (else `OVERLAY_CORRUPT`); if `schema_version != acdd_core::config::ENGINE_SCHEMA_VERSION` return `Ok(None)`.
               - Open `primary_db` via `crate::store::reader::open_raw_confined_readonly(primary_db)`, read `SELECT value FROM metadata WHERE key='output_root'`, and verify `base_tree_oid == output_root` (else fail closed with `OVERLAY_STALE_ANCHOR: overlay base_tree_oid '...' does not match primary output_root '...'; re-run 'acdd delta' in the linked worktree`).
               - Return `Ok(Some(ComposedOverlaySalt { base_tree_oid: OverlayAnchor(base_tree_oid), overlay_generation }))`.
           (b) In `crates/acdd-code/src/cli/provider/codec.rs`: replace `read_validated_overlay_meta(primary_db, overlay_path)` at line 128 with `CodeMapReader::read_validated_overlay_salt_readonly(primary_db, overlay_path).map_err(storage_err)?` and drop the unused `read_validated_overlay_meta` import (0 net prod LOC).
           (c) In `src/state_bridge/common.rs` `#[cfg(test)]` (0 prod LOC; Drop-guarded `target/acdd-linked-subproc-<pid>`, zero `tempfile`/`ScopedTempDir`, zero new `acdd_code` imports): add a committed host subprocess test using real `primary` + `git worktree add` `linked`:
               - Build primary index via `code_provider_for(&primary, &primary, None).call(&CodeRequest::Build { output: None })`.
               - Edit `linked/src/lib.rs`, run `RunDomainCheck(LintLint)` via `code_provider_for(&primary, &linked, None)`, parse non-empty `base_tree_oid=<oid>` and `overlay_generation=<gen1>` from `execution_digest_salt`.
               - Delete `<overlay>.composed.sqlite`, `<overlay>.composed.sqlite.lock`, AND `<primary>/.acdd/code-map.sqlite.lock`; snapshot the sorted directory listing under `<primary>/.acdd` (recursively) and `<linked>`; run `ObserveFreshness` via `code_provider_for(&primary, &linked, None)`; assert it returns the SAME `base_tree_oid=<oid>` and `overlay_generation=<gen1>` AND the filesystem snapshot is completely unchanged (specifically primary `.lock`, `.composed.sqlite`, and `.composed.sqlite.lock` remain absent).
               - Edit `linked/src/lib.rs` again, re-run `RunDomainCheck(LintLint)` + `ObserveFreshness` through `code_provider_for(&primary, &linked, None)`, and assert `salt1 != salt2`, identical `base_tree_oid`, and `gen1 != gen2`.

      2. [F3 | crates/acdd-code/src/cli/provider/domain/code_context.rs — Independent adapter-sensitive vs engine-managed exposure matrix + external_callers]
         - Root cause: `code_context.rs:608-612` placed `src/lib.rs` in BOTH `adapter.sensitive` and `policy.engine_managed_paths`, so engine-managed rejection masked deleting the `adapter_sensitive` guard at `scope.rs:47`; `code.external_callers` was also omitted.
         - Binding fix (`#[cfg(test)]` only, 0 prod LOC — keep test fn name `code_symbols_and_tests_exclude_sensitive_and_engine_managed_paths` unchanged so `syntax.weakened_assertion` never fires):
           - Index a sealed 5-file workspace with default adapter (`src/visible.rs`, `src/secret_adapter.rs`, `src/engine_managed.rs`, `src/caller.rs` calling all three, and `src/secret_caller.rs` calling `visible_fn`, plus a `#[test]` in each target file).
           - Assert 3 independent cases across `provide_symbols_lens` (`reference_outlines` + `repo_rrf`/`items`), `provide_tests_lens` (`code.tests`), AND `provide_external_callers_lens` (`code.external_callers`):
             (1) Positive control (empty `adapter.sensitive`, default `policy`): all three targets appear resolved/present and both callers appear for `visible_fn`.
             (2) Adapter-sensitive ONLY (`adapter.sensitive = ["src/secret_adapter.rs", "src/secret_caller.rs"]`, empty `policy.engine_managed_paths`): `secret_fn` is `Unresolved` and excluded from `items`/`code.tests`/`code.external_callers`, `src/secret_caller.rs` is excluded from `visible_fn`'s `external_callers` while `src/caller.rs` and `visible_fn` remain visible. (Kills `scope.rs:47` mutation.)
             (3) Policy-only (`adapter.sensitive` empty, `policy.engine_managed_paths = {"src/engine_managed.rs"}`): `managed_fn` is `Unresolved` and excluded from `items`/`code.tests`/`code.external_callers` while `visible_fn` remains visible.

      3. [F6b | crates/acdd-code/src/cli/provider/domain/budget_and_validation.rs, src/state_bridge/docs_domain/mod.rs — Match canonical sealed `NodeKind::Document` section endpoints + primary & linked host ranking test]
         - Root cause: `crates/acdd-code/src/pipeline/shared.rs:303` emits real sealed Markdown heading sections as `NodeKind::Document` (`"document"`, with `name = doc.section_title`, e.g. `"rule: zeta-edge-linked"`) and `linker/resolution/documentation.rs:125,164` links those `"document"` nodes to referenced symbols (`documents`/`references_doc`). `budget_and_validation.rs:460` checked only `doc_kind == "doc_section"` (matching only the deferred legacy raw-SQL row in `tests/acdd/spec_schemas/memory.rs:651`), dropping all real sealed section-level boosts.
         - Binding fix:
           (a) In `crates/acdd-code/src/cli/provider/domain/budget_and_validation.rs:460`: change `&& doc_kind == "doc_section"` to `&& matches!(doc_kind, "document" | "doc_section")` (0 net prod LOC; uses canonical sealed per-heading `"document"` endpoint facts while remaining compatible with the deferred W5 legacy `memory.rs:651` fixture).
           (b) In `src/state_bridge/docs_domain/mod.rs` `#[cfg(test)]` (0 prod LOC; Drop-guarded `target/acdd-docs-rank-<pid>`, zero `tempfile`/`ScopedTempDir`, zero `acdd_code` imports — construct `DocsDomainProvider { root, config, code_db: None }` directly): add committed test `docs_memories_sealed_section_edge_outranks_unlinked_on_primary_and_linked_worktrees`:
               - Create `primary` + `git worktree add -b wt linked` with `acdd.yaml` (`roots: [src]`, `docs: [docs/memories]`, `specs: { memories: { path: docs/memories, base: memory, roadmap: false } }`), `src/billing/mod.rs` (`pub fn refund()` + `pub fn charge()`), and `docs/memories/edge_boost.md` (`spec: memories`, `### rule: alpha-unlinked` and `### rule: zeta-edge-linked` with NO `symbols:` field and prose `See [\`charge\`](../../src/billing/mod.rs).`).
               - Build a real Merkle-sealed index via `code_provider_for(&primary, &primary, None).call(&CodeRequest::Build { output: None })` (zero raw SQL).
               - Primary check: modify `charge()` in `primary/src/billing/mod.rs`, invoke `DocsDomainProvider::provide_context("specs.memories", ...)` with `admitted_scope: ["src/billing/**"]` and `baseline_ref: Some("HEAD")`, assert `zeta-edge-linked` strictly precedes `alpha-unlinked`; then `git checkout -- src/billing/mod.rs`.
               - Linked check: modify `charge()` in `linked/src/billing/mod.rs`, refresh linked overlay via `code_provider_for(&primary, &linked, None).call(&CodeRequest::Delta { modified: vec!["src/billing/mod.rs".to_owned()], adapter: None })`, invoke `DocsDomainProvider::provide_context("specs.memories", ...)` targeting `worktree: linked` / `workspace_root: primary`, assert `zeta-edge-linked` strictly precedes `alpha-unlinked`.
           (c) Keep `tests/acdd/spec_schemas/memory.rs` untouched (deferred to W5).

      Budget Projection (Flag for Supervisor):
      - Current engine prod-only net LOC: `+2822 / 2850` (`28` remaining).
      - Projected net prod LOC delta: `~+35..+45` prod LOC strictly from `facade.rs::read_validated_overlay_salt_readonly` (`codec.rs` and `budget_and_validation.rs` are 0 net prod LOC; all 3 regressions are `#[cfg(test)]` = 0 prod LOC) -> projected final `~2857..2867` prod-only net LOC.
      - Recommendation: raise `approved_max_net_loc` from `2850` -> `2950` (`+100` headroom) so `builder-w4d` can verify (remembering `cargo build --bin acdd-code` before running host subprocess unit tests) and submit cleanly.
    - '{"approved_max_net_loc":2950,"supersedes_budget":4164,"reason":"Audited #4165 impl_review r3 findings (F1/F2, F3, F6b) and #4166 rearchitect rev 3 ruling. Confirmed zero redesign, zero scope extensions, read_validated_overlay_meta retains live caller handlers.rs:613 (dead_tails=0), acdd_core::platform::lock::try_acquire_existing_shared exists at platform/lock.rs:201, and facade.rs stays <= 960 < 1000 prod LOC. Only ~+35..+45 prod LOC are added (facade.rs::read_validated_overlay_salt_readonly; codec.rs & budget_and_validation.rs are 0 net prod LOC; all 3 regressions are #[cfg(test)] = 0 prod LOC), projecting ~2857..2867 vs current +2822. Approving 2950 conditioned on: (1) zero lock/composed file creation during cold linked ObserveFreshness; (2) scope.rs:47 adapter-sensitive mutation killed independently of engine-managed policy; (3) primary & linked sealed zeta-edge-linked ranking passes through host DocsDomainProvider with zero acdd_code imports in docs_domain/; (4) lint --categories all --severity error == 0, duplicates=0, dead_tails=0, cycles=0, and fresh acdd verify green."}'
    - '{"ruling":"option_a_approved","spec_commit":"a2554569efaa3f1ab8a623960870e2bcd87214f4","spec_digest":"7da0fdf8c9a854a6056fc7456c4e3943a6b49b237b36738d200e3bd5304f33e4","admitted_paths":["crates/acdd-core/src/ports/code_client/","crates/acdd-code/src/cli/","crates/acdd-code/tests/incremental/linked_overlay_parity.rs","src/state_bridge/diff_paths.rs"],"reason":"APPROVED Option A. W5 is the sole active InProgress task (W4d completed; #4133 type-codemap-reader-and-retire-raw-shims, W6, and W7 are Pending downstream) and has already achieved the zero-Tree-sitter cutover at -3,199 net LOC across 124 clean files (zero acdd-code/tree-sitter*/petgraph/direct-or-dev rusqlite in `cargo tree -p acdd -e normal,dev`; ARCH-V010-HOST-NO-INDEX-COUPLING & ARCH-V010-NO-VALUE-IN-CODE-PROVIDER at error with 0 violations). Splitting out a separate pre-W5 task would discard/rebase 124 files for 4 additive RPC DTO gaps, cold --live-edit latency, and 1 dead helper. All 4 admitted paths are already inside CODE-001 owners: with zero active overlap. Admitted `crates/acdd-code/src/cli/` (covering cli/mod.rs:147,164 Build/EditPulse constructors alongside cli/provider/**) and `crates/acdd-code/tests/incremental/linked_overlay_parity.rs` (13 existing CodeRequest::{Read,Search,LintDetail,EditPulse} struct literals) so W5 compiles cleanly in one pass without a follow-up amendment.","binding_guardrails":["1. [ZERO Value & ZERO Raw* Shadow Regressions] All additions to `crates/acdd-core/src/ports/code_client/` (Blockers 1-4: Read, Search, LintDetail, Build) must use closed typed `#[serde(deny_unknown_fields)]` + `JsonSchema` wire DTOs with direct canonical `decode_typed` in `cli/provider/` (aligned with #4135/#4140/#4133), keeping both `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER` and `ARCH-V010-HOST-NO-INDEX-COUPLING` at `error` with `0` violations.","2. [Modularity & wide_directory Bounds] Keep every file <= 650 prod LOC and every directory <= 15 entries (`code_client/` currently 8/15, `cli/provider/` 9/15, `cli/provider/domain/` 12/15).","3. [Blocker 5 — Cold-CLI --live-edit <= 25ms p50/p95 WITHOUT weakening advisories] Profile and optimize the genuine cold path across `src/cli/lint.rs`, `SubprocessCodeProvider`, and `crates/acdd-code/src/cli/` (eliminate double subprocess spawn if Handshake+EditPulse spawn separately, avoid full workspace docs/acdd-rule reload when only live-editing a single file, reuse fast/cached architecture loading — NEVER stub out or drop real edit_pulse findings to hit 25ms).","4. [Blocker 6 — Dead Tail] Delete unused `collect_staged_diff_paths` at `src/state_bridge/diff_paths.rs:71`.","5. [Verification] Close all failing `tests/acdd` (12) and `tests/mcp` (69) cases, keep `query_context` 121/121, `commitment_integrity` 8/8, `core` 34/34, `linked_overlay_parity` green, verify `duplicates=0`, `dead_tails=0`, `cycles=0`, `lint --categories all --severity error == 0`, and stay deeply below `max_net_loc: 460` (currently -3,199; no budget override expected)."]}'
    - '{"approved_max_net_loc":3500,"reason":"Audited live W5 worktree diff (overall -448 LOC across 162 files; tracked prod 60 files +6005/-5044 = +961 net; 9 new prod files +2611 all <= 509 LOC; engine-measured prod net_loc = +3413). Confirmed zero parallel walkers, zero shadow duplication, and 100% adherence to every #4171 Option A guardrail: (1) 0 serde_json::Value AST matches in both crates/acdd-core/src/ports/code_client/** and crates/acdd-code/src/cli/provider/**; (2) both ARCH-V010-HOST-NO-INDEX-COUPLING and ARCH-V010-NO-VALUE-IN-CODE-PROVIDER promoted to error (with stale docs_catalog.rs/code_client.rs paths fixed) at 0 violations; (3) all directories <= 15 (code_client: 10/15, cli/provider: 10/15, cli/provider/domain: 12/15, mcp/server: 6/15, format: 15/15); (4) growth comes strictly from #4171 typed RPC DTOs/handlers (read_search:509, discovery:103, read_handlers:388), lazy idle-expiring MCP child (code_child:237), modular split of mcp/tools/code_tools/{analyze,nav,overview,query,shared} (+1374 offset by -647 in code_tools/mod.rs), typed CLI/guide/format delegation; (5) handle_edit_pulse runs full evaluate_edit_pulse without stubbing while cold --release --live-edit achieves p50=23ms p95=24ms (<= 25ms); (6) cargo tree -p acdd has 0 forbidden edges and fresh acdd verify passed 100% (exit_code=0, lint.lint 0 errors / 0 warnings across 192 rules). Approving 3500 so W5 can submit immediately without disturbing the fresh verify trace."}'
    - |-
      W5.rearchitect resolved all 7 #4174 architectural_drift findings (Option A synced at 514150dd):
      - F1: Unified CLI+MCP providerless pure-FS read fallback into one deep owner `src/state_bridge/code_domain/read_surface.rs` (`PureFsReadRequest::try_execute` + `resolve_read_mode`), supporting Lines/Raw/Search (literal+regex+context), rejecting `--selector`/index modes with `SIBLING_BINARY_MISSING`, and bounding serialized payloads strictly inside `ResponsePolicy::max_output_bytes`.
      - F2: `docs_check::check` and `Cli::run_selected` return `Result<Option<i32>>` so `docs check --format json` failures write one JSON report (`schema_version: 1`) on stdout, exit 2, with empty stderr.
      - F3: `read_handlers.rs` resolves single-snippet selector failures through `CodeMapReader::inspect_with_path_options` so `SelectorError::Ambiguous` never collapses to `STORAGE_ERROR`; host `read_surface::{selector_failure_err,format_ambiguous_selector_payload}` + `present::render_cli_error` preserve `AMBIGUOUS_SELECTOR` (exit 2, JSON stdout / clean stderr) across CLI and MCP.
      - F4: Encapsulated `CodeChildSlot` with private fields, background idle reaper interval in `serve_session` (Unix+non-Unix), `shutdown_code_child` (`kill`+`wait` before `exec()` on SIGHUP/binary-drift reload and before `parent_exited`), and fail-current/recover-next on in-flight transport errors (removed in-request retry).
      - F5: Deleted `RawGraphPulse`/`RawBatchItem`/`RawReadPayload` shadow structs and manual rehydration in `read_handlers.rs`; aligned `ReadContent`/`ReadGraphPulseView`/`ReadGovernanceView`/`ReadDeltaPulseView`/`ReadBatchItemView` 1:1 with `acdd_read_tool_with_digest` (`deny_unknown_fields`, zero aliases) via direct `decode_typed::<ReadContent>`.
      - F6: Removed 5ms flat sleep in `SubprocessCodeProvider::run_frames` (yield + µs backoff), fast-pathed `BaselineSource::Git` `load_git_blobs` to 1 `git cat-file --batch` spawn, and deferred `changed_origins()`/`deleted_origins` in `edit_pulse/mod.rs` until a file is absent at baseline or introduces a new public/over-CC callable. Fresh `--release` 41-run indexed Git fixture: `p50=23.55ms`, `p95=24.34ms`, `max=24.75ms` (<=25ms; `acdd->acdd-code` delta ~1.4ms; ~6ms faster than pre-W5 monolithic 29.5ms). Repo-scale WT `src/cli/lint.rs`: `p50=532.4ms` vs `533.2ms` direct `acdd-code` (delegation delta ~0-2ms; remaining time in untouched `lint_contract` + `duplicates/similarity.rs`).
      - F7: `hooks::evaluate_write` enforces active state-claim scope independently of code-map snapshot presence; optional `PreEditShields` gated on snapshot presence.
    - '{"approved_max_net_loc":3950,"supersedes_budget":4172,"reason":"Audited #4174/#4175/#4176 and live W5 rev 2 worktree diff (tracked prod 63 files +6326/-5118, 10 new prod files all <= 563 LOC; measured prod net_loc = 3912 vs #4172''s 3500, +412 delta). Confirmed zero shadow duplication or parallel walkers: (1) read_handlers.rs contracted 388 -> 230 LOC (-158) with 0 struct Raw* shadow decoders; (2) 0 serde_json::Value AST matches in both crates/acdd-core/src/ports/code_client/** and crates/acdd-code/src/cli/provider/**; (3) all directories <= 15 (code_client:10, cli/provider:10, domain:12, mcp/server:6, format:15, state_bridge:12, cli:14); (4) the +412 delta is strictly irreducible F1-F7 closure (single-owner read_surface.rs:416, CodeChildSlot idle reaper + reload shutdown +110, direct lossless ReadContent fields +54, single-git baseline_source & deferred edit_pulse hitting p50=23.55ms p95=24.34ms, single-JSON docs_check, snapshot-independent hooks); (5) fresh acdd verify passed (exit_code=0, lint.lint passed, execution_digest=df173882e58929590f99451a7ea7ea87ffa3a8aa51c10714b53fff947dbaf540). Approving 3950 so W5 rev 2 can submit immediately without disturbing the fresh verify trace."}'
    - |-
      #4133 (`type-codemap-reader-and-retire-raw-shims.rearchitect`) Binding Architectural Verdict (auditing existing worktree diff `+836` prod net LOC / `+4,137/-3,301` against `#4180`, `INV-SLIM-ACDD-ZERO-TREESITTER`, `INV-SINGLE-OWNER`, `INV-NO-DEAD-CODE-SHIMS`, and `max_net_loc: 300`):

      ## 1. Audit Summary (F1–F3 & Extended Scope)
      - **F1 (`crates/acdd-code/src/cli/provider/`) — CLOSED (KEEP)**: All 15 `struct Raw*` shadow structs and `codec.rs::decode_typed` are deleted (`-807` net LOC across 13 files; `0` production `serde_json::Value`; remaining structs are borrowed arg bags/local state/fingerprint helpers). Clean up stale comment at `cli/provider/read_handlers.rs:127` (`Result<Value, String>`) and unstage `MM crates/acdd-code/src/spectrum/lint/mod.rs` (revert accidental staged hunk on `collect_doc_catalog_errors`).
      - **F2 (`facade.rs`, `spectrum/analyze/`, `store/`, `reader/`, `pipeline/`, `ports/code_client/`) — KEEP CORE MIGRATION, EXECUTE 4 MANDATORY TRIMS (`~-220 to -255` prod LOC)**:
        - **KEEP**: `spectrum/analyze/**` (`0` `Value`, `decode_analyze_view` deleted, all 10 modes typed; `Scorecard::into_view` + `RuleSuggestion::into_view` cleanly preserve `INV-CORE-LEAF`), `spectrum/lint/{mod,runner/response}.rs` (`LintPageView`), `pipeline/{delta,delta_persist}.rs` (`DeltaReport`), `store/symbols/**`, `store/ast_search.rs`, `store/reader/{inspect,batch}.rs`, `reader/codemap/{batch_facade,context_facade}.rs`, `reader/governance.rs`, `ports/code_client/{wire,common,domain,mod}.rs` (`+119` net LOC: `LintPageView`, `BuildReportView`, `LintRuleSourceView`, boxed `NodeDetailsExtendedView`; `0` `Value`, `0` host `src/`/`tests/` struct-literal breaks). All directory entry ceilings pass (`acdd-code/src` 15/15, `reader/` 11/15, `cli/provider/` 10/15, `domain/` 12/15, `code_client/` 10/15).
        - **MANDATORY TRIMS FOR `builder` (DO NOT SKIP)**:
          1. **`crates/acdd-code/src/store/paging.rs` (`+185/-0` -> `995` total / `898` prod LOC; `~-105 to -120` prod LOC)**: Stacked `query_typed_raw` (L132–180) + `collect_typed_rows` (L182–238) verbatim alongside legacy `Value` twins `query_with_mode` (L285–334) + `collect_rows` (L810–865) (even duplicating the `SQL exceeds64KiB` typo and `COUNT(*) OVER()` / `is_sqlite_too_big` fallback / `QueryBudget` loop). Unify onto ONE generic paged query/row-collection helper parameterized by row mapper/byte accountant so `query_typed_page`, `query_typed_doc_page`, and legacy `query_with_mode`/`rows_with_mode_and_bytes` share one implementation (keeps `paging.rs < 900` total LOC and prevents `duplicates` errors).
          2. **`crates/acdd-code/src/store/reader/docs.rs` (`+231` net LOC; `~-65 to -75` prod LOC)**: Delete redundant shadow mirror structs `DocSearchHit` & `DocSearchPage` plus `into_bucket_hit`/`into_bucket_page` (L19–87, 68 LOC) and their `store/reader/mod.rs` re-exports (`DocSearchHit.rank` has `0` readers across `src/` and `tests/`). Populate `SearchBucketHitView` / `SearchBucketPageView` directly in `search_docs_inner` (keep `rank` in SQL `ORDER BY` only; retain `DocSearchResult { pub sections: SearchBucketPageView }` if needed by test callers).
          3. **`crates/acdd-code/src/spectrum/traversal/change_impact.rs` (L359–375, L886–906) + `facade.rs:891` (`~-25` prod LOC)**: Delete the `verified_reaching_tests_page` `serde_json::to_value` shim (update 1 unit test at `spectrum/traversal/mod.rs:232` to call the typed fn) and type `changed_impact_with_path_options` directly to `Result<GitChangesImpactView>` (all `CoreChangeImpact` fields are already typed), removing the `Struct -> Value -> Struct` round-trip and `serde_json::from_value` at `facade.rs:891`.
          4. **`crates/acdd-code/src/pipeline/cold.rs` (L94, L187, L457–478; `~-15 to -20` prod LOC)**: Build `BuildReportView` directly inside `atomic_build` right after `populate_owned_session` instead of inserting stage timings into a `serde_json::Value` map and scraping 10 fields back out via `report.get(...).and_then(Value::as_*)` (zero edits to out-of-scope `store/facade/pipeline_facade.rs`).
      - **Explicit Boundary Ruling on Remaining Internal `from_value` Sub-Producers (Defer — Do NOT Inflate Scope)**:
        `CodeMapReader` public signatures and `cli/provider/` are 100% typed (`0` `Value` on the seam), while 4 deep internal sub-producers still emit internal `Value` decoded once inside `facade.rs`/`reader/mod.rs`/`reader/diagnostics.rs` (15 internal `from_value` sites after Trim #3): `reader/codemap/search.rs` (overview/hubs), `reader/mod.rs` (`read_with_options`), `spectrum/traversal/{impact,duplicates,dead_tails,slice,test_discovery,cycles}.rs` + `store/lattice/` `Value` trait methods, and `spectrum/lint/{syntax,docs/invariants}.rs` + `diagnostics::sql_paged`. Migrating those 4 sub-producers here would add `+400–600` LOC (`~4×` budget) and collide with W6 (`reader/codemap/`, `reader/diagnostics.rs`, `spectrum/lint/{syntax,docs}/`, `spectrum/traversal/impact.rs`). **Keep those 4 internal sub-producers deferred to a post-W6 / CODE-002 follow-up** rather than expanding scope/LOC here.
      - **F3 (`.acdd/lint/rules-v010-migration.yaml`)**: Existing 11 added producer paths at `error` are sound; additionally append `crates/acdd-code/src/store/reader/docs.rs`, `crates/acdd-code/src/store/reader/inspect.rs`, and `crates/acdd-code/src/store/reader/batch.rs` (all verified `0` `serde_json::Value`) and confirm `0` violations.
      - **Extended Scope (4 entries) — APPROVED (Conflict-Free)**: `scanner/discovery.rs`, `scanner/discovery` (`ecosystems.rs`, `model.rs`; `-9` net LOC, retires `Component::into_value` + last `decode_typed` in `nav_handlers.rs`) and `lint_contract/{mod.rs,settings/mod.rs}` (`0` net LOC, re-exports `EffectiveSettingValue` for `lint_handlers.rs`) have zero overlap with pending W6 or W7.

      ## 2. Budget Ruling (`max_net_loc: 300`, `> 2×` Rule)
      - **Untrimmed `+836` (`2.79×`) is REJECTED** because ~220–255 LOC is eliminable duplication/shadow wrappers (Trims #1–#4).
      - **Do NOT split the task**: F1–F3 form one atomic `CodeMapReader` -> `cli/provider/` + `crates/acdd-code/tests/` cutover. After `builder` executes Trims #1–#4, the irreducible typed-SQL-decoder delta lands at **`~+580–615` prod net LOC** (`~1.9–2.05×` of `300`), strictly justified by replacing dynamic `Value` SQL-map decoding with static typed row mappers across 60+ producer files.
      - **Recommendation to Supervisor**: Approve **`approved_max_net_loc: 650`** strictly AFTER `builder` lands Trims #1–#4 and proves clean hygiene/verification.

      ## 3. Builder Verification Checklist
      1. Unstage `crates/acdd-code/src/spectrum/lint/mod.rs`; apply Trims #1–#4, `read_handlers.rs:127` comment fix, and the 3 additional `store/reader/{docs,inspect,batch}.rs` paths in `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER`.
      2. Rebuild BOTH worktree binaries (`cargo build --bins`) AND refresh the standalone worktree DB (`"$WT/target/debug/acdd-code" -C "$WT" build`) so `standalone.rs::is_matching_standalone_worktree_db` matches cleanly (prevents `STORAGE_ERROR: incompatible index semantics` fallback to primary `dev` DB).
      3. Verify: `cargo fmt --all --check`, `cargo clippy -p acdd-code --all-targets --features test-support -- -D warnings`, `cargo check -p acdd-code --no-default-features --features lang-rust`, `cargo check -p acdd-code --all-features`, `lint --categories all --severity error --changed == 0`, `duplicates == 0`, `dead_tails == 0`, `cycles == 0`, and `acdd verify type-codemap-reader-and-retire-raw-shims.build` green before requesting Supervisor `approved_max_net_loc: 650` and submitting.
    - '{"approved_max_net_loc":650,"reason":"Audited live worktree diff for task:type-codemap-reader-and-retire-raw-shims against #4180 and #4181 rearchitect verdict. Verified all #4181 requirements: (1) 0 struct Raw* and 0 decode_typed AST matches in crates/acdd-code/src/cli/provider/**; (2) 0 serde_json::Value AST matches in both crates/acdd-core/src/ports/code_client/** and crates/acdd-code/src/cli/provider/**; (3) ARCH-V010-NO-VALUE-IN-CODE-PROVIDER extended at error across all 14 migrated producer paths including store/reader/{batch,docs,inspect}.rs with 0 violations; (4) .acdd/lint/allow.yaml untouched (0 allow hacks) and 0 untracked shadow files; (5) all 4 #4181 trims contracted untrimmed +836 down to measured +641 net LOC (pure typed SQL row decoders replacing Value envelopes across 92 files with zero parallel walkers/shadow duplication); (6) fresh acdd verify passed (exit_code=0, lint.lint 0 errors / 0 warnings across 192 rules, execution_digest=f0b84daa02bb229af926a45b82b189659f8a795f22b57f30e193871dc9219c31). Approving 650 so builder can submit immediately without disturbing the fresh verify trace."}'
    - '{"approved_max_net_loc":850,"supersedes_budget":4184,"reason":"Audited #4185 impl_review findings (F4, F5, F6) and live worktree delta (+183 LOC from +641 -> +824 measured net_loc). Confirmed zero shadow duplication or parallel walkers: (1) 0 struct Raw*, 0 decode_typed, and 0 serde_json::Value AST matches across crates/acdd-core/src/ports/code_client/** and crates/acdd-code/src/cli/provider/**; (2) store/paging.rs trimmed to 898 total lines (< 900 target) with exact pre-materialization serialized-JSON byte accounting (F6); (3) .acdd/lint/allow.yaml untouched; (4) the +183 delta is strictly irreducible typed-field restoration for F4 (full BuildReportView observability + cleanup_error on CodeResponse::Build + dispatch_code.rs +25) and F5 (partial_rules + diff_reuse_hints on LintPageView/CodeResponse::LintDetail + shared.rs +4); (5) fresh acdd verify passed (exit_code=0, lint.lint 0 errors / 0 warnings across 192 rules, execution_digest=8cd16e2ae9331e28f01e21ed15ac1efbae90c544a3cda4273ea65791b163442d). Approving 850 so builder can submit immediately without disturbing the fresh verify trace."}'
    - '{"ruling":"w6_f4_bash_stays_best_effort_mempalace_canary_is_parse_gap","spec_authority_reconciliation":{"spec_line_92":"INV-GRAMMAR-FIDELITY-025 classifies BestEffort grammars as syntax.parse_gap (warn), Authoritative as syntax.parse (error).","spec_line_122":"Explicitly mandates ''106 Omarchy / 30 MemPalace parse errors -> 0 hard CSS/Bash errors (<= 22 Omarchy BestEffort syntax.parse_gap warnings; MemPalace canary preserved)''.","spec_line_810":"Task 16 AC-3 explicitly mandates ''0 hard errors'' across all 7+1 control repositories.","live_verification":"Both builder and impl-reviewer-w6-sol (#4211) independently confirmed `bash -n hooks/antigravity/mempal_wake_hook_antigravity.sh` exits 0 on pinned MemPalace commit 2b8b2a3199b35f569d161aab4f83e057a9d9c3b5; all 5 tree-sitter-bash diagnostics in the repo are genuine parser gaps inside its escaped-quote multi-line $(python -c \"...\") block, not syntax defects."},"binding_decision":["1. Bash MUST remain GrammarFidelity::BestEffort (with zero path-based special cases or hard-error rebadging). Changing Bash to Authoritative would violate CODE-001 lines 92, 122, and 810 as well as Omarchy''s 0 hard CSS/Bash error requirement.","2. MemPalace''s canary (`hooks/antigravity/mempal_wake_hook_antigravity.sh`) is preserved at its canonical BestEffort severity (`syntax.parse_gap` warning, 5 findings, 0 hard errors), matching Omarchy''s CSS/Bash `retained_defects` (`whatsapp.css`, `image-target.sh`).","3. Task 16 (`build-scripts-docs-and-live-corpus-baseline-gate`, sole owner of `scripts/live-corpus/manifest.json`) MUST update both Omarchy''s and MemPalace''s `retained_defects` entries from `syntax.parse:<path>` to `syntax.parse_gap:<path>` and lower `max_errors` from 106/30 to 0 in `scripts/live-corpus/manifest.json` (and verify `verify-live-corpus.sh` passes with 0 hard errors across all 7+1 control repositories)."]}'
    - '{"approved_max_net_loc":580,"reason":"Audited #4211 impl_review findings and live W6 worktree diff (106 tracked files +1496/-451 incl. +508 test lines; 0 untracked files; measured prod net_loc = 572 vs blueprint 480, 1.19x < 2x, +94 delta over prior 478). Confirmed zero parallel walkers or shadow duplication: the +94 prod LOC delta strictly closes W6-F1 (canonical GrammarFidelity gating on stored-doc diagnostics in spectrum/lint/docs/claims.rs and both lattices), W6-F2 (parse_errors/parse_gaps split on real Impact RPC + src/format/traversal.rs), W6-F3 (merged-interval O(log K) AnalysisGapIndex::is_poisoned, full symbol-span over_wide_visibility check, exact occurrence-location dangling_calls check), and W6-F5 (test-only assertions killing both surviving end_line and transitive-poisoning mutations). W6-F4 reconciled cleanly in #4212. Fresh acdd verify passed (exit_code=0, lint.lint 0 errors / 0 warnings across 192 rules, execution_digest=a8c00e4a6a94c87ef64434ee47367dcd5650ca6e03da763e6c3b11d9f93724e1). Approving 580 so builder-w6 can submit immediately without disturbing the fresh verify trace."}'
    deferred_findings:
    - 'Slice ownership gap, not a blocker for this gate: #4031 and #4033 assigned W1b the removal of rusqlite signatures and raw-parser calls from spectrum/lint/. Still live: 33 rusqlite lines, and 6 ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM warnings (hygiene/production_paths.rs:255,430,482; hygiene/revision_scopes.rs:239; syntax/cognitive.rs:45; syntax/file_lines.rs:53). #4031 plans only the other 3 parser hits for W1c, yet W1c promotes both SPECTRUM-NO-SQLITE and NO-RAW-PARSER to error at 0 violations. When the coordinator inserts W1c, its scope and budget must include this spectrum/lint/ residue.'
    - 'Inherited failures, not caused by W1c, that will block run_tests. Two query_context tests fail deterministically on the W1c candidate and identically in the delivered W1b worktree (dfa568873, clean): (1) linked_workspaces::standalone_worktree_db_bypasses_overlay_drift_while_overlay_stays_fail_closed, linked_workspaces.rs:1111: `acdd -C <wt-pack> query overview` succeeds where the test expects an overlay drift failure. (2) symbol_context::compact_summary_call_counts_obey_vm_budget_and_reset_connection, symbol_context.rs:532: the test expects "interrupt" in the error but gets "graph query exceeded 2s SQLite budget". The commit that introduced them was not identified. They need an owner task before run_tests.'
    - '{"candidate_tree":"e1610777f01c783fa8a64c46b52e87100c3bd3e6","source":4187,"items":[{"path":"src/cli/lint.rs:234","owner":"host CLI lint renderer","disposition":"out-of-scope","detail":"Unchanged CLI projection discards partial_rules and diff_reuse_hints via ..; file is not admitted. Keep provider/MCP forwarding separate from CLI presentation."},{"path":"crates/acdd-code/src/pipeline/delta_persist.rs:217","owner":"delta reporting and framework-manifest docs","disposition":"deferred by #4181","detail":"Legacy delta report computed diagnostics; the existing RPC projection never exposed them. Follow-up needs an explicit DeltaReport/doc contract decision; not a quick_fix."},{"path":"crates/acdd-code/src/store/paging.rs:743","owner":"code store paging","disposition":"non-blocking cleanup","detail":"Both callers supply col_key_bytes as context initializer; removing the generic context is optional, not a byte-cap or ownership violation."}],"dismissed":[{"path":"src/format/lint.rs:97-98","detail":"LintSkippedRuleView.rule_key uses serde rename=rule_id (wire.rs:345); the renderer reads the actual serialized key, so no blank-id defect."}]}'
  metrics_summary:
    decisions_count: 91
    deferred_findings_count: 3
    failed_traces: 54
    passed_traces: 137
    schema_version: 1
    task_receipts_count: 16
    tasks_cancelled: 2
    tasks_completed: 16
    tasks_total: 18
    total_claims: 246
    total_review_cycles: 17
    total_traces: 246
---

# CODE-001: Priority extraction of unified `crates/acdd-code` (`[[bin]] acdd-code`) absorbing indexer and linter, zero-Tree-sitter slim `acdd`, `CodeProviderClient` seam, and Tree-sitter `0.25` grammar fidelity

`CODE-001` runs in **Wave 1** directly after `CORE-001` ([ADR 0018](../../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0022](../../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)) without waiting on `CAS-001` or `STATE-001`. It merges `crates/acdd-index` and `crates/acdd-lint` into `crates/acdd-code` (`[[bin]] acdd-code`), folds top-level modules so `crates/acdd-code/src/` stays `<= 15` entries (`wide_directory`), updates all `.acdd/lint/rules.yaml` and `tests/commitment_integrity/` paths, enforces a closed typed `CodeProviderClient` boundary turning `acdd` into an instant-startup control-plane binary with zero Tree-sitter dependencies, and upgrades the isolated `acdd-code` grammar runtime to `tree-sitter 0.25` (`tree-sitter-kotlin-ng 1.1.0`) with integer `ENGINE_SCHEMA_VERSION` and `GrammarFidelity`.

## Supersedes

| Retired Spec ID | Disposition in `CODE-001` |
|---|---|
| `AR-011-code-split` | Absorbed across crate unification, `SubprocessCodeProvider`, and zero-Tree-sitter root fence |
| `UX-007-map-projection` | `Spectrum` graph projections (`spectrum/map.rs`: PageRank, Kosaraju SCCs, coupling, Blast-Radius, JSON/GraphML export) |
| `LS-021-parser-runtime-025-and-grammar-fidelity` | `tree-sitter 0.25` (`kotlin-ng 1.1.0`), `Authoritative` vs `BestEffort` `syntax.parse_gap`, `errors.end_line` spans, score/diagnostics separation, and minimal gap-span fail-open |

## Quantified Baseline and Target

- Root `src/` files importing `acdd_index::*` or `acdd_lint::*`: **`41` files -> `0` files** (`cargo tree -p acdd` has zero `acdd-code` or `tree-sitter*` edges across normal and dev dependencies).
- Intermediate crates retired: **`crates/acdd-index` + `crates/acdd-lint` -> 1 unified `crates/acdd-code` crate** (`[lib]` + `[[bin]] acdd-code`, `15/15` top-level `src/` entries).
- Code-plane integration suites relocated from root `tests/` to `crates/acdd-code/tests/`: **`7` code suites + `3` Merkle commitment modules (`cold_sealing`, `parallel_sealing`, `disk_index`)**, proving **bit-identical 17-domain Merkle `output_root` parity** on pure relocation in Wave 0.
- Oversized monoliths split inside `crates/acdd-code`: `spectrum/lint/mod.rs` (`873` prod / `1,185` total LOC) and `languages/types/mod.rs` (`989` prod LOC `multi_domain`) -> **all resulting modules `<= 650` prod LOC**.
- Grammar runtime & parse diagnostics (`tree-sitter 0.22 -> 0.25`, `tree-sitter-kotlin-ng 1.1.0`): **`106` Omarchy / `30` MemPalace parse errors -> `0` hard CSS/Bash errors** (`<= 22` Omarchy `BestEffort` `syntax.parse_gap` warnings; MemPalace canary preserved).
- Live-edit latency across the subprocess boundary (`--release`): **`acdd lint --live-edit` `p50 <= 25 ms`, `p95 <= 25 ms`**.
- Control-repository baseline across **7 pinned repositories + `contextunity-acdd`**: locked once on `acdd` + `acdd-code` + `tree-sitter 0.25` via green `./scripts/verify-live-corpus.sh`.

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0018](../../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | `crates/acdd-code` depends solely on `acdd-core`; root `acdd` delegates code, graph, and lint operations across closed typed `CodeProviderClient` (`SubprocessCodeProvider`). |
| [ADR 0016](../../../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | `acdd-lint` merges into pure Stage-0 leaf `crates/acdd-code/src/lint_contract/` (`#![forbid(unsafe_code)]`, zero SQLite/Tree-sitter); Cargo `feature = "lint"` is retired inside standalone `acdd-code` (eliminating 175 `#[cfg]` seams and `lint_config.rs` stub) while compile-time `lang-*` / `all-languages` feature cells stay intact. |
| [ADR 0022](../../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md) | Enforces the strictly acyclic Optical Crystallography DAG (`models -> semantic -> lint_contract -> syntax_primitives -> language_contracts -> ast_helpers -> profiles_and_discovery(languages,docs,scanner) -> ast_engine -> linker -> store -> (pipeline || spectrum) -> reader -> cli`) across `15/15` top-level entries: `store/` (Lattice) confines 100% of `rusqlite` behind `LatticeView` (`SqliteLattice` + `InMemoryLattice`); `spectrum/` (Spectrum) holds zero SQLite/Tree-sitter/thread-locals; `reader/` (Spectrometer & Assay Bench) hosts `reader/codemap/`, `governance`, `diagnostics`, `shields`, `edit_pulse/`, and `eval.rs` above both `store/` and `spectrum/` with zero upward cycles. |

## Tasks in this milestone

### task: merge-index-and-lint-into-acdd-code

```yaml
task_ref: merge-index-and-lint-into-acdd-code
target: 'Relocate crates/acdd-index and crates/acdd-lint into crates/acdd-code while physically splitting db/ into store/ (Lattice: absorbing commitments.rs and SymbolClassification::sql_code() out of acdd-core/src/response.rs, keeping store-level overlay handles in store/facade/overlay.rs + store/reader/{open,inspect}.rs + store/symbols/ with zero store -> reader, store -> spectrum, or store -> pipeline edges), spectrum/ (Spectrum: traversal/ including relocated test_discovery.rs, analyze/, lint/), and reader/ (Spectrometer & Assay Bench: placing CodeMapReader and its facade impls batch_facade/context_facade/hook_facts/read_facade/deferred_tx/overlay openers under reader/codemap/, hoisting overview and lint-zone search enrichment out of store/ into reader/, plus governance.rs, diagnostics.rs, shields.rs, edit_pulse/, eval.rs so reader/ stays <= 11/15), folding interner.rs -> models/ and typed_facts/ -> semantic/ (keeping crates/acdd-code/src/ <= 13/15 in Wave 0, reserving 2 slots for main.rs + cli/ in Wave 3), authoring crates/acdd-code/AGENTS.md with the full Optical Crystallography submodule ownership map and deleting retired crates/acdd-{index,lint}/AGENTS.md, retiring Cargo feature = "lint" inside standalone crates/acdd-code (deleting 175 #[cfg(feature = "lint")] gates, lint_config.rs stand-in, duplicated constants, and crate-wide allow(dead_code) while keeping lang-*/all-languages feature cells), scoping build.rs ACDD_LANGUAGE_PROFILE_DIGEST strictly to languages/ + ast/ + vocabularies/ + build*.rs and emitting workspace-relative paths in build_manifests.rs (with build_vocabularies.rs relocated alongside), unifying docs/ heading slugging (dropping duplicate 325-LOC Unicode table and raw std::fs::metadata in docs/links.rs), deleting legacy adapter.milestones from scanner/walk.rs (ARCH-V010-CORE-NO-LEGACY-CONFIG-OR-IDS), migrating config::loader::policy() and read_policy_from_value() -> derived typed PersistedAdapterSnapshot (retiring raw Value/Mapping codec under ARCH-V010-CORE-NO-VALUE-ADAPTER-CODEC), landing central SchemaVersionRegistry (crates/acdd-core/src/config/versions.rs) and composite ConfigEpoch (crates/acdd-core/src/config/epoch.rs) in crates/acdd-core/src/config/, injecting WorkspaceConfig into store/source.rs (breaking store/source.rs -> pipeline/mod.rs and ARCH-V010-NO-NESTED-LOAD-ADAPTER) and loading .acdd/frameworks via Adapter.frameworks_dirs + ConfinedDir in languages/dependency_registry/collect.rs (ARCH-V010-NO-HARDCODED-ACDD-DOTDIR), deleting Adapter.{milestones,plans} + retired _cache_dir params + check_legacy_tasks_db_collision, updating .acdd/lint/{allow,rules,zones,rules-v010-migration}.yaml, .acdd/workflows/default.yaml, .github/workflows/ci.yml, scripts/{check-full-repo.sh,generate_vocabularies.py,test-macos-ssh.sh}, tests/commitment_integrity/, tests/{common,acdd,mcp}/, and host imports, moving code-plane and Merkle tests into crates/acdd-code/tests/, and proving bit-identical 17-domain Merkle output_root parity'
scope:
- Cargo.toml
- Cargo.lock
- crates/acdd-core/src/markdown.rs
- crates/acdd-core/src/response.rs
- crates/acdd-core/src/config/
- crates/acdd-code/Cargo.toml
- crates/acdd-code/build.rs
- crates/acdd-code/build_manifests.rs
- crates/acdd-code/build_vocabularies.rs
- crates/acdd-code/AGENTS.md
- crates/acdd-code/src/
- crates/acdd-code/tests/
- crates/acdd-code/vocabularies/
- crates/acdd-code/vendor/
- crates/acdd-index/Cargo.toml
- crates/acdd-index/AGENTS.md
- crates/acdd-index/build.rs
- crates/acdd-index/build_manifests.rs
- crates/acdd-index/build_vocabularies.rs
- crates/acdd-index/src/
- crates/acdd-index/vendor/
- crates/acdd-index/vocabularies/
- crates/acdd-lint/Cargo.toml
- crates/acdd-lint/AGENTS.md
- crates/acdd-lint/src/
- .acdd/lint/allow.yaml
- .acdd/lint/rules.yaml
- .acdd/lint/zones.yaml
- .acdd/lint/rules-v010-migration.yaml
- .acdd/workflows/default.yaml
- .github/workflows/ci.yml
- scripts/check-full-repo.sh
- scripts/generate_vocabularies.py
- scripts/test-macos-ssh.sh
- src/lib.rs
- src/main.rs
- src/cli/
- src/mcp/
- src/engine/
- src/state_bridge/code_domain/
- src/state_bridge/lint_domain/
- src/state_bridge/docs_domain/
- src/state_bridge/services.rs
- src/state_bridge/common.rs
- src/state_bridge/diff_paths.rs
- src/state_bridge/overview.rs
- src/state_bridge/spec_collection.rs
- src/state_bridge/specs_digest.rs
- src/state_bridge/worktree_db.rs
- src/state_bridge/worktree_scope.rs
- tests/
tags:
- default
invariants:
- 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `crates/acdd-code/src/` stays `<= 13/15` top-level entries in Wave 0 (`15/15` after Wave 3; `reader/` `<= 11/15`), `store/` carries zero upward imports to `reader/`, `spectrum/`, or `pipeline/`, `lint_contract/` and `spectrum/lint/` enforce `#![forbid(unsafe_code)]`, Cargo `feature = "lint"` is retired inside standalone `acdd-code` (deleting 175 `#[cfg]` gates, `lint_config.rs` stub, and crate-wide `allow(dead_code)` while keeping `lang-*` and `all-languages` feature cells intact), `crates/acdd-code/AGENTS.md` publishes the submodule ownership map while retired `acdd-{index,lint}/AGENTS.md` are deleted, `.acdd/lint/rules.yaml` updates all `acdd-index`/`acdd-lint` paths (including `ARCH-INDEX-DEPS` adding `exclude_paths: ["crates/acdd-code/src/cli/**"]`, `ARCH-TREE-SITTER-CONFINED`, `ARCH-INDEX-SQLITE-CONFINED`, `ARCH-SCOPED-TEMPDIR-SINGLE-OWNER` -> `store/reader/open.rs`, `ARCH-UNSAFE-CONFINED` -> `crates/acdd-code/src/{languages/markup/proto.rs,reader/codemap/**,store/cache.rs}`, and `PERF-TABLE-SINGLE-WRITER-*`), and all 4 `ENGINE_SCHEMA_VERSION` test callers (`disk_index.rs`, `directory_slice.rs`, `scanner_guard_limits.rs`, `coverage_diagnostics.rs`) relocate into `crates/acdd-code/tests/`.'
acceptance_criteria:
- 'AC-1: `crates/acdd-code` compiles under default, `--no-default-features --features lang-rust`, and `--all-features` with zero `#[cfg(feature = "lint")]` gates and zero `store -> reader/spectrum/pipeline` edges; `crates/acdd-index` and `crates/acdd-lint` are removed; `config::loader::policy()` returns typed `PersistedAdapterSnapshot` and `Adapter.{milestones,plans}` are deleted; `scripts/test-macos-ssh.sh` targets `acdd-code`; all relocated suites and `tests/{common,acdd,mcp,commitment_integrity}` compile and pass; `acdd lint --categories all` passes with zero `wide_directory`, cycle, or stale-path errors; and 17-domain Merkle `output_root` values match bit-for-bit across all 7+1 control repositories.'
contract_revision: 4
status: completed
subtasks:
- subtask_ref: merge-crates-fold-dirs-and-relocate-tests
  title: Merge crates/acdd-index and crates/acdd-lint into crates/acdd-code (folding dirs <= 15), move code-plane/Merkle tests, migrate policy()/Adapter.{milestones,plans}, and update workspace imports + scripts/generate_vocabularies.py
  status: completed
  evidence: Merged acdd-index and acdd-lint into unified crates/acdd-code (13/15 top-level src, 11/15 reader), retired feature=lint gates, added SchemaVersionRegistry/ConfigEpoch/PersistedAdapterSnapshot, removed Adapter.{milestones,plans} and check_legacy_tasks_db_collision, updated root src/ and tests/ imports, authored crates/acdd-code/AGENTS.md; verified acdd-code lang-rust/all-features/lib(149/149), acdd-core config(5/5), and root acdd check green.
- subtask_ref: update-rules-fences-and-verify-merkle-parity
  title: Update .acdd/lint/{allow,rules,zones,rules-v010-migration}.yaml (incl. ARCH-INDEX-DEPS exclude_paths crates/acdd-code/src/cli/**, ARCH-SCOPED-TEMPDIR-SINGLE-OWNER, ARCH-UNSAFE-CONFINED, cli/provider/**), .acdd/workflows/default.yaml, .github/workflows/ci.yml (feature-cells -p acdd-code), scripts/check-full-repo.sh (-p acdd-code), and tests/commitment_integrity/ to crates/acdd-code (relocating db/reader/ -> store/reader/ and all 4 ENGINE_SCHEMA_VERSION tests into crates/acdd-code/tests/) and verify bit-identical 17-domain Merkle output_root parity
  status: completed
  evidence: Updated .acdd/lint/{allow,rules,zones,rules-v010-migration}.yaml (incl. ARCH-INDEX-DEPS exclude_paths crates/acdd-code/src/cli/**, ARCH-SCOPED-TEMPDIR-SINGLE-OWNER, ARCH-UNSAFE-CONFINED), .acdd/workflows/default.yaml, scripts/{check-full-repo,test-macos-ssh}.sh, scripts/generate_vocabularies.py, and tests/commitment_integrity/*; commitment_integrity 15/15 passed including all Merkle cold/disk/parallel sealing tests.
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:merge-index-and-lint-into-acdd-code.deliver
  gate_id: deliver
  worker_id: code001-w0-deliver-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: d65d2e5eddc2a620962e39a87e16646aba901dfe
  committed_oid: 1598e8302fbef4bda8c367014187fb4c54cb3f9a
  accepted_at: 2026-12-29T06:09:32.826Z
  need_proofs:
    merge-index-and-lint-into-acdd-code.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 71/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=5da8a70b48aa0f0a7df6d7145d11068e33c57372;candidate=d65d2e5eddc2a620962e39a87e16646aba901dfe;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1633 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-code/src/lib.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/reader/codemap/facade.rs:927 — new public callable `open_with_overlay`'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/reader/codemap/facade.rs:941 — new public callable `open_with_overlay`'
        - '[edit_pulse.new_file] crates/acdd-code/src/reader/codemap/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/spectrum/lint/hygiene/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/spectrum/mod.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/deltas.rs'' relates to ''tests/acdd/spec_schemas/memory.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/verification_and_git/review_signals.rs'' relates to ''tests/acdd/verification_and_git/quick_fix_reconcile.rs'' (21 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/items.rs'' relates to ''tests/acdd/spec_schemas/memory.rs'' (20 shared commits/callees)'
        execution_digest_salt: index_generation=70e15445093c1372dbbf5876a18168a9246c2807e80fc672cda4528477a1d8ce;live_files_digest=289d3ae38e5552a09f045ef81a7574b008538051d79d1bdc5aabf80dddc01dbe
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `crates/acdd-code/src/` stays `<= 13/15` top-level entries in Wave 0 (`15/15` after Wave 3; `reader/` `<= 11/15`), `store/` carries zero upward imports to `reader/`, `spectrum/`, or `pipeline/`, `lint_contract/` and `spectrum/lint/` enforce `#![forbid(unsafe_code)]`, Cargo `feature = "lint"` is retired inside standalone `acdd-code` (deleting 175 `#[cfg]` gates, `lint_config.rs` stub, and crate-wide `allow(dead_code)` while keeping `lang-*` and `all-languages` feature cells intact), `crates/acdd-code/AGENTS.md` publishes the submodule ownership map while retired `acdd-{index,lint}/AGENTS.md` are deleted, `.acdd/lint/rules.yaml` updates all `acdd-index`/`acdd-lint` paths (including `ARCH-INDEX-DEPS` adding `exclude_paths: ["crates/acdd-code/src/cli/**"]`, `ARCH-TREE-SITTER-CONFINED`, `ARCH-INDEX-SQLITE-CONFINED`, `ARCH-SCOPED-TEMPDIR-SINGLE-OWNER` -> `store/reader/open.rs`, `ARCH-UNSAFE-CONFINED` -> `crates/acdd-code/src/{languages/markup/proto.rs,reader/codemap/**,store/cache.rs}`, and `PERF-TABLE-SINGLE-WRITER-*`), and all 4 `ENGINE_SCHEMA_VERSION` test callers (`disk_index.rs`, `directory_slice.rs`, `scanner_guard_limits.rs`, `coverage_diagnostics.rs`) relocate into `crates/acdd-code/tests/`.'
      verified: []
    review_summary: 'feat(acdd-code): merge acdd-index and acdd-lint into standalone acdd-code crate'
```

### task: introduce-lattice-view-and-decouple-spectrum

```yaml
task_ref: introduce-lattice-view-and-decouple-spectrum
target: 'Slice 1 of LatticeView decoupling: add crates/acdd-code/src/store/lattice/{mod.rs,view.rs,sqlite.rs} (LatticeView trait + SqliteLattice with <= 900 IN-clause chunking + impl LatticeView for rusqlite::Connection, deferring InMemoryLattice to decouple-lint-analyze-and-in-memory-assay); migrate 100% of crates/acdd-code/src/spectrum/traversal/ (17 files) + spectrum/analyze/file_domains.rs onto &dyn LatticeView (0 rusqlite imports in spectrum/traversal/** and analyze/file_domains.rs); fold crates/acdd-code/src/ast/visitor/special_case.rs (-373 LOC) into single-pass models/facts.rs Atom extraction (deleting hidden on-demand tree_sitter::Parser::new()); retire store/paging.rs (ACTIVE_BUDGETS/LAST_EXPIRED_BUDGET) and store/symbols/preview.rs (LINE_FTS -> OnceLock<Mutex<Option<Connection>>>) thread_local! blocks; wrap sqlite3_trace_v2 in reader/codemap/facade.rs in a panic-safe RAII TraceGuard Drop with explicit // SAFETY: comment; precompile globs via CompiledGlobSet in lint_contract/selector.rs and reader/governance.rs; and promote ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE from warn to error in .acdd/lint/rules-v010-migration.yaml'
scope:
- crates/acdd-code/src/models/
- crates/acdd-code/src/ast/visitor/
- crates/acdd-code/src/store/
- crates/acdd-code/src/spectrum/
- crates/acdd-code/src/reader/
- crates/acdd-code/src/lint_contract/selector.rs
- .acdd/lint/rules-v010-migration.yaml
depends_on:
- merge-index-and-lint-into-acdd-code
tags:
- default
invariants:
- 'INV-CODE-FOUR-STAGE-PIPELINE: `store/lattice/` exposes `LatticeView` + `SqliteLattice` (`<= 900` IN-clause chunking) + `impl LatticeView for rusqlite::Connection`; `spectrum/traversal/**` and `spectrum/analyze/file_domains.rs` carry zero `rusqlite` imports; `store/paging.rs` and `store/symbols/preview.rs` carry zero `thread_local!` blocks; `ast/visitor/special_case.rs` is folded into single-pass `models/facts.rs` Atom extraction; `sqlite3_trace_v2` unwinds via RAII `Drop`; and `ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE` is promoted to `error` at `0` violations.'
acceptance_criteria:
- 'AC-3: `spectrum/traversal/**` and `spectrum/analyze/file_domains.rs` compile and pass over `&dyn LatticeView` with `0` `rusqlite` imports; `store/paging.rs` and `store/symbols/preview.rs` pass with `0` `thread_local!` blocks (preserving `LINE_FTS` diacritic parity); `sqlite3_trace_v2` unwinds safely via RAII `Drop`; `> 900`-node IN-clause queries batch without SQLite variable-limit failures; `ast/visitor/special_case.rs` is deleted and folded into `models/facts.rs`; `lint_contract/selector.rs` and `reader/governance.rs` use `CompiledGlobSet`; and `ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE` enforces `error` at `0` violations.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: introduce-lattice-view-and-in-memory-assay
  title: Introduce store::LatticeView (SqliteLattice with <=900-var IN chunking + InMemoryLattice), retire all 3 thread-locals (ACTIVE_LINT_CACHE/LAST_EXPIRED_BUDGET/LINE_FTS), wrap sqlite3_trace_v2 in RAII Drop, and migrate reader/{eval.rs,edit_pulse/} onto InMemoryLattice
  status: completed
  evidence: 'Added store::lattice::{LatticeView,SqliteLattice} with <=900 IN chunking and fwd_lattice! Connection impl; retired store/paging.rs and store/symbols/preview.rs thread_local! blocks; wrapped sqlite3_trace_v2 in RAII TraceGuard Drop with SAFETY comments. InMemoryLattice + eval.rs/edit_pulse/ deferred to W1b per #4003.'
- subtask_ref: decouple-spectrum-and-promote-v010-error-rules
  title: Fold special_case.rs into models/facts.rs Atom extraction, migrate spectrum/ onto LatticeView + WorkspaceSourcePort + typed NodeKind/LanguageId + CompiledGlobSet, and promote all 6 owned ARCH-V010 rules to error
  status: completed
  evidence: 'Migrated 15 traversal/file_domains files to &dyn LatticeView (0 non-test rusqlite); folded & deleted ast/visitor/special_case.rs into ast/visitor/mod.rs using shared warm parse_tree; migrated selector.rs and governance.rs to CompiledGlobSet; promoted ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE to error. Remaining 5 rules deferred to W1b per #4003.'
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:introduce-lattice-view-and-decouple-spectrum.deliver
  gate_id: deliver
  worker_id: code001-w1-deliver-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 8f4821372eced7a4423695b98252fcec49e5e45a
  committed_oid: 02e6f352929caf4b4f7c7dde78cfd053136ea4b9
  accepted_at: 2026-12-29T09:32:09.927Z
  need_proofs:
    introduce-lattice-view-and-decouple-spectrum.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 92/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=f7cdfd95a6b5dd9850e055f32616f895630705d8;candidate=8f4821372eced7a4423695b98252fcec49e5e45a;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (721 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/models/facts.rs:36 — new public callable `push_literal`'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/models/facts.rs:52 — new public callable `push_env_read`'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/models/facts.rs:56 — new public callable `mark_incomplete`'
        - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/sqlite.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/store/lattice/sqlite.rs:22 — new public callable `verified_calls_covered_cte`'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/spectrum/lint/registry.rs'' relates to ''crates/acdd-code/src/spectrum/lint/mod.rs'' (16 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/reader/eval.rs'' relates to ''crates/acdd-code/src/spectrum/lint/mod.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/ast/visitor/declaration.rs'' relates to ''crates/acdd-code/src/ast/visitor/mod.rs'' (10 shared commits/callees)'
        execution_digest_salt: index_generation=76043fb8151167a4cef5104c0ea654abde0ad19416562f5ad09ad1be4d860b2b;live_files_digest=94db8e2411eca343a0ab26ee9d3134485318ec7b9a7a0e226f8cdce06fcff6fd
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CODE-FOUR-STAGE-PIPELINE: 100% of `rusqlite` inside `crates/acdd-code` is confined to `store/` behind `LatticeView` (`SqliteLattice` + `InMemoryLattice`); `spectrum/` holds zero `rusqlite`, zero raw Tree-sitter, zero `std::fs`, and zero `thread_local!` sidechannels; `reader/eval.rs` and `reader/edit_pulse/` run over `InMemoryLattice` with zero `:memory:` SQLite or `populate_eval_db`; `ARCH-V010-SPECTRUM-NO-SQLITE`, `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM`, `ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS`, `ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE`, `ARCH-V010-LINT-NO-RAW-DB-OPEN`, and `ARCH-V010-LINT-NO-DIRECT-FS` are promoted to `error` at `0` violations.'
      verified: []
```

### task: decouple-lint-analyze-and-in-memory-assay

```yaml
task_ref: decouple-lint-analyze-and-in-memory-assay
target: 'Slice 2a of LatticeView decoupling (per #4031, delivered; W1c/W1d split out for remaining analyze/traversal/lint residue and InMemoryLattice): split store/lattice/sqlite.rs (877 prod LOC) along domain seams into store/lattice/sqlite/{mod.rs,traversal.rs,lint.rs,types.rs} below 1000 LOC, extend LatticeView with typed lint read methods + pinned worker-lane snapshot handles (zero SQL string tunneling, #4005 Ruling 3), migrate primary spectrum/lint/ queries off rusqlite onto LatticeView/LintLattice (remaining 33 rusqlite lines, 6 raw-parser hits, and catalog/rules.rs:542-546 SymbolSelector::new per node visit carried over to W1c per #4038/#4040), retire ACTIVE_LINT_CACHE thread-local (spectrum/lint/mod.rs -> SpectrumContext), retire open_raw_confined_readonly in spectrum/lint/registry.rs via pinned LatticeView handle, type IndexedNode.{kind: NodeKind, language: LanguageId} and IndexedFile.language (LINT-NO-RAW-NODE-STRINGS), precompile globs in lint/{types/scope,catalog/rules}.rs (CODE-NO-AD-HOC-GLOB-MATCHES), add delta_linked_worktree_overlay auto-fallback on manifests_changed || adapter_changed in crates/acdd-code/src/pipeline/delta.rs (updating crates/acdd-code/tests/incremental/linked_overlay_parity.rs while keeping linked_worktree_overlay_parity_and_policy_drift_matrix stable), and promote ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS, ARCH-V010-LINT-NO-RAW-DB-OPEN, ARCH-V010-CODE-NO-AD-HOC-GLOB-MATCHES, and ARCH-V010-LINT-NO-RAW-NODE-STRINGS from warn to error in .acdd/lint/rules-v010-migration.yaml'
scope:
- crates/acdd-code/src/store/
- crates/acdd-code/src/spectrum/
- crates/acdd-code/src/reader/
- crates/acdd-code/src/pipeline/delta.rs
- crates/acdd-code/tests/incremental/linked_overlay_parity.rs
- .acdd/lint/rules-v010-migration.yaml
depends_on:
- introduce-lattice-view-and-decouple-spectrum
tags:
- default
invariants:
- 'INV-CODE-FOUR-STAGE-PIPELINE: `store/lattice/sqlite/` is domain-split below 1000 prod LOC with typed lint reads and pinned snapshots (zero SQL tunneling); `ACTIVE_LINT_CACHE`, `open_raw_confined_readonly` in `spectrum/lint/registry.rs`, raw `IndexedNode` strings, and ad-hoc globs are retired; `delta_linked_worktree_overlay` auto-falls back to a local standalone cold build on `manifests_changed || adapter_changed`; and `ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS`, `ARCH-V010-LINT-NO-RAW-DB-OPEN`, `ARCH-V010-CODE-NO-AD-HOC-GLOB-MATCHES`, and `ARCH-V010-LINT-NO-RAW-NODE-STRINGS` enforce `error` at `0` violations.'
acceptance_criteria:
- 'AC-3: `spectrum/lint/` runs primary lint evaluation over typed `LatticeView` with `0` violations on the 4 promoted error-severity `ARCH-V010-*` rules (`CODE-NO-THREAD-LOCAL-SIDECHANNELS`, `LINT-NO-RAW-DB-OPEN`, `CODE-NO-AD-HOC-GLOB-MATCHES`, `LINT-NO-RAW-NODE-STRINGS`); `delta_linked_worktree_overlay` clears the overlay bundle (including `.verified.json` sidecar) and rebuilds locally via `cold::build_with_selection_and_guard` on `manifests_changed || adapter_changed` instead of failing with `OVERLAY_POLICY_DRIFT` (covered by test).'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: add-in-memory-lattice-and-migrate-assay
  title: 'Add store/lattice/memory.rs (InMemoryLattice), extend LatticeView/SqliteLattice for lint/analyze + pinned snapshots, and migrate reader/eval.rs and reader/edit_pulse/ off :memory: SQLite and populate_eval_db'
  status: cancelled
  evidence: 'Deferred to W1d per Supervisor Decision #4031 (bottom-up lint-first split).'
- subtask_ref: decouple-lint-analyze-delta-fallback-and-promote-rules
  title: Migrate spectrum/lint/ and remaining spectrum/analyze/ off rusqlite/raw parser/thread-local/raw fs/raw strings, add delta_linked_worktree_overlay auto-fallback on manifests_changed || adapter_changed in pipeline/delta.rs, and promote the remaining 5 ARCH-V010 rules to error
  status: completed
  evidence: 'Slice 2a verified and passed (#4031/#4033/#4036/#4040): sqlite/{mod,traversal,lint,types}.rs split, 0 prod SQL in spectrum/lint/, 4 ARCH-V010-* rules promoted to error, delta.rs auto-fallback + linked_overlay_parity matrix, F1-F5 closed. Remaining 33 rusqlite signature/import lines + 6 extract_typed deferred to W1c per #4038; analyze/traversal/InMemoryLattice/eval/edit_pulse deferred to W1c/W1d.'
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:decouple-lint-analyze-and-in-memory-assay.deliver
  gate_id: deliver
  worker_id: code001-w1b-deliver-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 07a88296b27b20cd314cc00372aefd7149bb9015
  committed_oid: dfa568873ab9aab212f2839f25c3c2fcec73af64
  accepted_at: 2026-12-29T11:51:24.657Z
  need_proofs:
    decouple-lint-analyze-and-in-memory-assay.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 63/200 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=190886254113fbc4df26af438e920d62baf5d1c0;candidate=07a88296b27b20cd314cc00372aefd7149bb9015;max=200;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (453 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/sqlite/lint.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/sqlite/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/sqlite/traversal.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/store/lattice/sqlite/types.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/store/lattice/sqlite/types.rs:35 — new public callable `open_pinned`'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/store/lattice/view.rs:238 — new public callable `lint_indexed_files`'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/reader/eval.rs'' relates to ''crates/acdd-code/src/reader/edit_pulse/rules.rs'' (16 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/store/writer/delta.rs'' relates to ''crates/acdd-code/src/store/facade/overlay.rs'' (16 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/pipeline/cold.rs'' relates to ''crates/acdd-code/src/pipeline/delta.rs'' (14 shared commits/callees)'
        execution_digest_salt: index_generation=8721d4a76ffd99e470043204ca77abc4fddd0ef6069e68f92c4cfaa5462e3086;live_files_digest=81b813a18384d9d29242f04c2025ee36f5d541dc7cc7bbc0e1d36aada8d0f2b4
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CODE-FOUR-STAGE-PIPELINE: 100% of `rusqlite` inside `crates/acdd-code` is confined to `store/` behind `LatticeView` (`SqliteLattice` + `InMemoryLattice`); `spectrum/` holds zero `rusqlite`, zero raw Tree-sitter, zero `std::fs`, and zero `thread_local!` sidechannels; `reader/eval.rs` and `reader/edit_pulse/` run over `InMemoryLattice` with zero `:memory:` SQLite or `populate_eval_db`; `delta_linked_worktree_overlay` auto-falls back to a local standalone cold build on `manifests_changed || adapter_changed`; and `ARCH-V010-SPECTRUM-NO-SQLITE`, `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM`, `ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS`, `ARCH-V010-LINT-NO-RAW-DB-OPEN`, and `ARCH-V010-LINT-NO-DIRECT-FS` are promoted to `error` at `0` violations.'
      verified: []
```

### task: decouple-analyze-and-traversal-off-sqlite

```yaml
task_ref: decouple-analyze-and-traversal-off-sqlite
target: 'Slice 2b of LatticeView decoupling (per #4031, #4038, #4040, and #4044): add crates/acdd-code/src/store/lattice/sqlite/analyze.rs (+ typed analyze read methods on LatticeView/AnalyzeLattice, zero SQL string tunneling, plus OwnedSqliteLattice read-only opener for dual worktree_diff.rs:298,467 overlay+primary opens and LatticeView::with_budget replacing paging::QueryBudget::inherit_or at spectrum/lint/mod.rs:121); migrate spectrum/traversal/mod.rs:24,51 (query_with_path_options, deferred from W1 in #4005 Ruling 2) and 100% of spectrum/analyze/ (11 files, 139 ARCH-V010-SPECTRUM-NO-SQLITE warnings, incl. worktree_diff.rs and score/collect.rs onto evaluate_lint(&dyn LatticeView)); clear the deferred spectrum/lint/ residue from #4038 (119 ARCH-V010-SPECTRUM-NO-SQLITE warnings and 6 ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM hits across hygiene/production_paths.rs:255,430,482, hygiene/revision_scopes.rs:239, syntax/cognitive.rs:45, syntax/file_lines.rs:53) plus the remaining 3 parser hits (spectrum/traversal/duplicates/baseline.rs:156, store/symbols/preview.rs:487, store/test_scope.rs:42) via a canonical SourceExtractor trait + concrete AstSourceExtractor adapter owned in crates/acdd-code/src/ast/ (injected from reader/ where needed; keeping store::test_scope::source_test_spans source-compatible for external caller src/state_bridge/code_domain/budget_facts.rs:54); hoist SymbolSelector::new preparation out of the per-node loop in spectrum/lint/catalog/rules.rs:542-546 (#4040 R3-F5); and promote ARCH-V010-SPECTRUM-NO-SQLITE (260 -> 0: 119 lint + 139 analyze + 2 traversal) and ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM (9 -> 0) from warn to error in .acdd/lint/rules-v010-migration.yaml'
scope:
- crates/acdd-code/src/ast/
- crates/acdd-code/src/store/
- crates/acdd-code/src/reader/
- crates/acdd-code/src/spectrum/lint/
- crates/acdd-code/src/spectrum/analyze/
- crates/acdd-code/src/spectrum/traversal/
- .acdd/lint/rules-v010-migration.yaml
depends_on:
- decouple-lint-analyze-and-in-memory-assay
tags:
- default
invariants:
- 'INV-CODE-FOUR-STAGE-PIPELINE: `spectrum/` carries zero `rusqlite` imports and zero raw AST extractor calls across `spectrum/lint/`, `spectrum/analyze/`, and `spectrum/traversal/`; `SourceExtractor` + `AstSourceExtractor` live in `crates/acdd-code/src/ast/` (zero raw extractors in `store/` or `spectrum/`); `store/lattice/sqlite/analyze.rs` serves typed analyze reads and `OwnedSqliteLattice` with zero SQL string tunneling; and `ARCH-V010-SPECTRUM-NO-SQLITE` (`260 -> 0`) plus `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM` (`9 -> 0`) enforce `error`.'
acceptance_criteria:
- 'AC-3: `spectrum/analyze/**` (139), `spectrum/lint/**` (119), and `spectrum/traversal/mod.rs` (2) compile and pass over `&dyn LatticeView` / `OwnedSqliteLattice` with `0` `ARCH-V010-SPECTRUM-NO-SQLITE` violations; all 9 `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM` hits clear via `crates/acdd-code/src/ast/` `SourceExtractor` (preserving `store::test_scope::source_test_spans` for `src/state_bridge/code_domain/budget_facts.rs:54`); `spectrum/lint/catalog/rules.rs:542-546` prepares `SymbolSelector` outside per-node visits; and both rules enforce `error` in `.acdd/lint/rules-v010-migration.yaml`.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: add-analyze-lattice-and-decouple-analyze-traversal
  title: Add store/lattice/sqlite/analyze.rs with typed AnalyzeLattice reads and migrate query_with_path_options plus 100% of spectrum/analyze/ off rusqlite and open_raw_confined_readonly
  status: completed
  evidence: 'Verified by arch_review rev 4 & impl_review rev 4 (Sol, 8/8 integration tests, 5/5 mutations killed): store/lattice/sqlite/analyze.rs (typed AnalyzeLattice, <=900 IN chunking, streaming limits, cfg(test)/test_only filters), LockedConnection forwarding, unwired_paged, empty-scope hotspots fast path.'
- subtask_ref: clear-lint-residue-and-promote-spectrum-rules
  title: 'Clear #4038 spectrum/lint/ residue (33 rusqlite lines + 6 raw-parser hits) and 3 remaining parser hits, prepare SymbolSelector outside per-node visits in catalog/rules.rs, and promote SPECTRUM-NO-SQLITE and NO-RAW-PARSER-IN-SPECTRUM to error'
  status: completed
  evidence: 'Verified by arch_review rev 4 & impl_review rev 4 (Sol): #4038 spectrum/lint/ rusqlite+parser residue cleared, ast::SourceExtractor + store/source.rs migrated, #4040 SymbolSelector hoisted, fallback QueryBudget active across reads, ARCH-V010-SPECTRUM-NO-SQLITE and ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM promoted to error at 0 violations.'
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:decouple-analyze-and-traversal-off-sqlite.deliver
  gate_id: deliver
  worker_id: code001-w1c-deliver-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 54ecdbc983c032a059eca8710269eef4304c7dfd
  committed_oid: 18861eecf0d6c821cdc783f5ab2fa29634b33fd4
  accepted_at: 2026-12-29T14:19:45.497Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CODE-FOUR-STAGE-PIPELINE: `spectrum/` carries zero `rusqlite` imports and zero raw AST extractor calls across `spectrum/lint/`, `spectrum/analyze/`, and `spectrum/traversal/`; `SourceExtractor` + `AstSourceExtractor` live in `crates/acdd-code/src/ast/` (zero raw extractors in `store/` or `spectrum/`); `store/lattice/sqlite/analyze.rs` serves typed analyze reads and `OwnedSqliteLattice` with zero SQL string tunneling; and `ARCH-V010-SPECTRUM-NO-SQLITE` (`260 -> 0`) plus `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM` (`9 -> 0`) enforce `error`.'
      verified: []
```

### task: add-in-memory-lattice-and-migrate-assay

```yaml
task_ref: add-in-memory-lattice-and-migrate-assay
target: 'Slice 2c of LatticeView decoupling (per #4031 and #4044): add pure-Rust crates/acdd-code/src/store/lattice/memory.rs (InMemoryLattice, zero SQLite, zero SQL execution) implementing the LatticeView/LintLattice surface; add canonical WorkspaceSourcePort (confined read_dir + symlink_metadata) to crates/acdd-code/src/store/source.rs; migrate reader/eval.rs (deleting populate_eval_db, -216 LOC) and reader/edit_pulse/ (deleting :memory: SQLite and with_text_only_neighbor_annotations, injecting WorkspaceSourcePort for edit_pulse/rules.rs:109,123 while keeping evaluate_edit_pulse callers source-compatible); migrate spectrum/lint/arch/perf_io.rs tests off populate_eval_db and add an InMemoryLattice vs SqliteLattice parity matrix; and promote ARCH-V010-LINT-NO-DIRECT-FS from warn to error at 0 violations in .acdd/lint/rules-v010-migration.yaml (completing 100% of INV-CODE-FOUR-STAGE-PIPELINE storage-vs-spectroscopy separation)'
scope:
- crates/acdd-code/src/store/lattice/
- crates/acdd-code/src/store/source.rs
- crates/acdd-code/src/reader/eval.rs
- crates/acdd-code/src/reader/edit_pulse/
- crates/acdd-code/src/spectrum/lint/arch/perf_io.rs
- .acdd/lint/rules-v010-migration.yaml
depends_on:
- decouple-analyze-and-traversal-off-sqlite
tags:
- default
invariants:
- 'INV-CODE-FOUR-STAGE-PIPELINE: `reader/eval.rs` and `reader/edit_pulse/` execute over pure-Rust `InMemoryLattice` with zero `:memory:` SQLite, zero `populate_eval_db`, zero `with_text_only_neighbor_annotations`, and zero direct `std::fs` calls (routed through canonical `WorkspaceSourcePort` in `crates/acdd-code/src/store/source.rs`); `ARCH-V010-LINT-NO-DIRECT-FS` enforces `error` at `0` violations.'
acceptance_criteria:
- 'AC-3: `store/lattice/memory.rs` provides pure-Rust `InMemoryLattice` with parity against `SqliteLattice`; `store/source.rs` owns `WorkspaceSourcePort` (confined `read_dir` + `symlink_metadata`); `reader/eval.rs`, `reader/edit_pulse/`, and `spectrum/lint/arch/perf_io.rs` pass with `populate_eval_db` and `:memory:` SQLite deleted and `evaluate_edit_pulse` callers untouched; and `ARCH-V010-LINT-NO-DIRECT-FS` enforces `error` at `0` violations.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: add-in-memory-lattice-and-migrate-assay
  title: 'Add pure-Rust store/lattice/memory.rs (InMemoryLattice) and migrate reader/eval.rs and reader/edit_pulse/ off :memory: SQLite, populate_eval_db, and direct fs'
  status: completed
  evidence: 'Verified by arch_review rev 4 & impl_review rev 4 on tree a8428f373a79437ec37e7d52363d95a985c05dee: pure-Rust InMemoryLattice added, reader/eval.rs and reader/edit_pulse/ migrated off :memory: SQLite, populate_eval_db, and direct fs.'
- subtask_ref: migrate-perf-io-tests-and-promote-direct-fs-rule
  title: Migrate spectrum/lint/arch/perf_io.rs tests off populate_eval_db, add InMemoryLattice vs SqliteLattice parity matrix, and promote ARCH-V010-LINT-NO-DIRECT-FS to error
  status: completed
  evidence: 'Verified by arch_review rev 4 & impl_review rev 4 on tree a8428f373a79437ec37e7d52363d95a985c05dee: spectrum/lint/arch/perf_io.rs migrated off populate_eval_db, InMemoryLattice vs SqliteLattice parity matrix added, and ARCH-V010-LINT-NO-DIRECT-FS promoted to error.'
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:add-in-memory-lattice-and-migrate-assay.deliver
  gate_id: deliver
  worker_id: code001-w1d-deliver-helium
  claim_revision: 1
  contract_revision: 1
  candidate_tree: a8428f373a79437ec37e7d52363d95a985c05dee
  committed_oid: 1101810ebf73bf3975ce690c03f420e0abb04141
  accepted_at: 2026-12-29T16:12:19.168Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CODE-FOUR-STAGE-PIPELINE: `reader/eval.rs` and `reader/edit_pulse/` execute over pure-Rust `InMemoryLattice` with zero `:memory:` SQLite, zero `populate_eval_db`, zero `with_text_only_neighbor_annotations`, and zero direct `std::fs` calls (routed through canonical `WorkspaceSourcePort` in `crates/acdd-code/src/store/source.rs`); `ARCH-V010-LINT-NO-DIRECT-FS` enforces `error` at `0` violations.'
      verified: []
```

### task: split-lint-and-types-monoliths-and-stage-rules

```yaml
task_ref: split-lint-and-types-monoliths-and-stage-rules
target: 'Split spectrum/lint/mod.rs (873 prod / 1,185 total LOC) into spectrum/lint/runner/ and fold docs_catalog.rs+docs_lint.rs into spectrum/lint/docs/ (bringing spectrum/lint/ <= 12/15), split languages/types/mod.rs (989 prod LOC) into cohesive submodules all <= 650 prod LOC, eliminate every reverse-stage and cyclic dependency inside Stages 0-2 (relocating ReferenceLinker/TypeLinker/ValueFlowLinker/profile_owners wiring from languages/profile/, languages/import_context.rs, and languages/markup/html/linker.rs into linker/; decoupling ast/scope_analysis.rs onto Box<dyn ScopeVisitor> constructed by languages/programming/{python,rust,typescript}/mod.rs and profile/language_profile.rs; moving languages/types/mod.rs:851 -> ast/relations.rs and languages/programming/rust/patterns.rs -> ast/visitor/value_position.rs helpers onto their canonical acyclic sub-stage owners; injecting language lookup into docs/), add explicit // SAFETY: comment on languages/markup/proto.rs:14 (closing AUD-001-02), harden lint_contract/ (key RuleSettings by BuiltinRuleId, remove legacy ''warning'' alias, replace 5 serde_json::json! sites in settings/common.rs with typed EffectiveSettingValue, add #[serde(deny_unknown_fields)] on LintReport/SkippedRule/LintViolation/FileEntry/AttributeRoles, accept optional version: 1 failing closed on unknown version via SchemaVersionRegistry), reconcile crates/acdd-code/AGENTS.md with split submodule paths and sub-stage zones, and encode the strictly acyclic Optical Crystallography zone DAG + acdd_core::spec::frontmatter-only spec rule in .acdd/lint/zones.yaml and .acdd/lint/rules-code.yaml'
scope:
- crates/acdd-code/src/ast/
- crates/acdd-code/src/docs/
- crates/acdd-code/src/languages/import_context.rs
- crates/acdd-code/src/languages/manifests/activation.rs
- crates/acdd-code/src/languages/manifests/semantic.rs
- crates/acdd-code/tests/framework_manifests/activation/user_manifests.rs
- crates/acdd-code/src/languages/mod.rs
- crates/acdd-code/src/languages/markup/html/linker.rs
- crates/acdd-code/src/languages/markup/html/mod.rs
- crates/acdd-code/src/languages/markup/proto.rs
- crates/acdd-code/src/languages/profile/
- crates/acdd-code/src/languages/types/
- crates/acdd-code/src/languages/programming/python/mod.rs
- crates/acdd-code/src/languages/programming/rust/mod.rs
- crates/acdd-code/src/languages/programming/rust/patterns.rs
- crates/acdd-code/src/languages/programming/typescript/mod.rs
- crates/acdd-code/src/linker/
- crates/acdd-code/src/lint_contract/
- crates/acdd-code/src/models/details.rs
- crates/acdd-code/src/models/facts.rs
- crates/acdd-code/src/models/types.rs
- crates/acdd-code/src/pipeline/delta_frontiers/polymorphic.rs
- crates/acdd-code/src/semantic/typed_facts/binary.rs
- crates/acdd-code/src/semantic/typed_facts/string_table.rs
- crates/acdd-code/src/spectrum/analyze/score_suggest.rs
- crates/acdd-code/src/spectrum/lint/
- crates/acdd-code/src/reader/codemap/
- crates/acdd-code/src/reader/edit_pulse/docs.rs
- crates/acdd-code/src/reader/eval.rs
- crates/acdd-code/tests/core/arch_lint/registry_and_examples.rs
- crates/acdd-code/tests/core/arch_lint/selectors_and_ast_patterns.rs
- crates/acdd-code/tests/languages/profiles/baseline.rs
- crates/acdd-code/AGENTS.md
- .acdd/lint/zones.yaml
- .acdd/lint/rules-code.yaml
extended_scope:
- path: crates/acdd-code/src/models/details.rs
  reason: 'Required by task target: add #[serde(deny_unknown_fields)] on AttributeRoles.'
- path: crates/acdd-code/src/pipeline/delta_frontiers/polymorphic.rs
  reason: 1-line ProfileLinker import update after relocating linker/profile/mod.rs.
depends_on:
- add-in-memory-lattice-and-migrate-assay
tags:
- default
invariants:
- 'INV-CODE-FOUR-STAGE-PIPELINE: `.acdd/lint/zones.yaml` and `.acdd/lint/rules-code.yaml` define and enforce the strictly acyclic Optical Crystallography stage/sub-stage DAG (`code_models -> code_semantic -> code_lint_contract -> code_syntax_primitives -> code_language_contracts -> code_ast_helpers -> code_profiles_and_discovery -> code_ast_engine -> code_linker -> code_store -> (code_pipeline || code_spectrum) -> code_reader -> code_cli`) with `0` violations, zero `languages -> linker` or `languages <-> ast` cycles, `acdd_core::spec::frontmatter` as the sole spec parser inside `crates/acdd-code`, and all split modules `<= 650` prod LOC.'
acceptance_criteria:
- 'AC-3: `spectrum/lint/mod.rs` and `languages/types/mod.rs` split into cohesive sibling modules each `<= 650` prod LOC (`spectrum/lint/ <= 12/15`); `languages/markup/proto.rs:14` carries an explicit `// SAFETY:` comment; `lint_contract/` keys `RuleSettings` by `BuiltinRuleId`, retires raw `json!` and legacy `warning` alias, enforces `#[serde(deny_unknown_fields)]`, and validates optional `version: 1` fail-closed; and `acdd lint --categories all` plus `acdd lint eval` pass with `0` cycle, reverse-stage, or frontmatter violations.'
contract_revision: 7
status: completed
subtasks:
- subtask_ref: split-monoliths-and-break-stage-cycles
  title: Split spectrum/lint/mod.rs and languages/types/mod.rs <= 650 prod LOC, break languages<->ast / languages->linker / docs->languages cycles across their acyclic sub-stages, add proto.rs // SAFETY:, and harden lint_contract/
  status: completed
  evidence: Verified by arch_review rev 3 & impl_review rev 3 on tree 8ecef2fb839ea41278688324dbf024101e311f61
- subtask_ref: split-spectrum-lint-and-introduce-lattice-view
  title: Decompose spectrum/lint/mod.rs and languages/types/mod.rs below 650 prod LOC, introduce store/ LatticeView (SqliteLattice + InMemoryLattice), remove rusqlite/Tree-sitter/std::fs from spectrum/, fold special_case.rs into Atom, and run reader/{eval,edit_pulse} over InMemoryLattice
  status: completed
  evidence: Verified by arch_review rev 3 & impl_review rev 3 on tree 8ecef2fb839ea41278688324dbf024101e311f61
- subtask_ref: encode-crystallography-dag-and-frontmatter-rules
  title: Add 6-stage Optical Crystallography zone DAG rules (models->semantic->lint_contract->...->store->spectrum->reader->cli), promote ARCH-V010-SPECTRUM-NO-SQLITE / NO-RAW-PARSER-IN-SPECTRUM / LINT-NO-RAW-DB-OPEN / LINT-NO-DIRECT-FS to error, and enforce acdd_core::spec::frontmatter in .acdd/lint/rules-code.yaml
  status: completed
  evidence: Verified by arch_review rev 3 & impl_review rev 3 on tree 8ecef2fb839ea41278688324dbf024101e311f61
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:split-lint-and-types-monoliths-and-stage-rules.deliver
  gate_id: deliver
  worker_id: code001-w2-deliver-helium
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 8ecef2fb839ea41278688324dbf024101e311f61
  committed_oid: 955c8deaaf34c9a3be82d43727c1a01d1f4a1b43
  accepted_at: 2026-12-29T18:58:01.173Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CODE-FOUR-STAGE-PIPELINE: `.acdd/lint/zones.yaml` and `.acdd/lint/rules-code.yaml` define and enforce the strictly acyclic Optical Crystallography stage/sub-stage DAG (`code_models -> code_semantic -> code_lint_contract -> code_syntax_primitives -> code_language_contracts -> code_ast_helpers -> code_profiles_and_discovery -> code_ast_engine -> code_linker -> code_store -> (code_pipeline || code_spectrum) -> code_reader -> code_cli`) with `0` violations, zero `languages -> linker` or `languages <-> ast` cycles, `acdd_core::spec::frontmatter` as the sole spec parser inside `crates/acdd-code`, and all split modules `<= 650` prod LOC.'
      verified: []
```

### task: code-provider-protocol-cli-and-metrics

```yaml
task_ref: code-provider-protocol-cli-and-metrics
target: 'Move AnalyzeMode into crates/acdd-core/src/contracts/facts.rs (re-exporting in crates/acdd-code/src/spectrum/analyze/mod.rs so acdd-core ports, acdd-code, and root host share one SSOT without layer inversion), define closed typed CodeRequest/CodeResponse enums (#[serde(deny_unknown_fields)]) + protocol/integer-compatible ENGINE_SCHEMA_VERSION handshake (CODE_PROVIDER_VERSION_SKEW) + bounded single-line NDJSON framing capped by MAX_CODE_RPC_FRAME_BYTES in crates/acdd-core/src/ports/code_client.rs (and flip mod capabilities; -> pub mod capabilities; in crates/acdd-core/src/ports/mod.rs for Wave 2 STATE-002 disjointness), add clap and [[bin]] acdd-code to crates/acdd-code/Cargo.toml, implement [[bin]] acdd-code CLI/stdio-oneshot/hook-probe under crates/acdd-code/src/{main.rs,cli/} (matching ARCH-CLAP-SINGLE-OWNER, returning std::process::ExitCode with zero std::process::exit(), and keeping top-level entries == 15/15; Class 3 BinaryManifestBundle describe-manifest publication wires in Wave 4 GW-003 + Wave 5 CODE-005), and wire atomic O_NOFOLLOW schema_version: 1 #[serde(deny_unknown_fields)] .acdd/codemap-metrics.json emission from store/metrics.rs directly into cold build and delta publication (pipeline/{cold.rs,delta_persist.rs} and store/writer/mod.rs)'
scope:
- Cargo.lock
- .acdd/lint/allow.yaml
- .acdd/lint/rules.yaml
- crates/acdd-core/src/config/mod.rs
- crates/acdd-core/src/config/versions.rs
- crates/acdd-core/src/config/epoch.rs
- crates/acdd-core/src/contracts/facts.rs
- crates/acdd-core/src/ports/mod.rs
- crates/acdd-core/src/ports/domain.rs
- crates/acdd-core/src/ports/code_client.rs
- crates/acdd-code/Cargo.toml
- crates/acdd-code/src/lib.rs
- crates/acdd-code/src/main.rs
- crates/acdd-code/src/cli/
- crates/acdd-code/src/pipeline/cold.rs
- crates/acdd-code/src/pipeline/delta_persist.rs
- crates/acdd-code/src/spectrum/analyze/mod.rs
- crates/acdd-code/src/store/mod.rs
- crates/acdd-code/src/store/metrics.rs
- crates/acdd-code/src/store/writer/mod.rs
- crates/acdd-code/src/reader/codemap/
- crates/acdd-code/tests/
extended_scope:
- path: crates/acdd-core/src/config/mod.rs
  reason: 'Carry-over #3855: land ConfigEpoch, CODE_PROVIDER_PROTOCOL_VERSION, and CODEMAP_METRICS_SCHEMA_VERSION'
- path: crates/acdd-core/src/config/versions.rs
  reason: 'Carry-over #3855: land ConfigEpoch, CODE_PROVIDER_PROTOCOL_VERSION, and CODEMAP_METRICS_SCHEMA_VERSION'
- path: crates/acdd-core/src/config/epoch.rs
  reason: 'Carry-over #3855: land ConfigEpoch, CODE_PROVIDER_PROTOCOL_VERSION, and CODEMAP_METRICS_SCHEMA_VERSION'
depends_on:
- split-lint-and-types-monoliths-and-stage-rules
tags:
- default
invariants:
- 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `acdd-code` entrypoints under `crates/acdd-code/src/cli/` serve closed typed `CodeRequest`/`CodeResponse` enums (sharing `acdd_core::contracts::facts::AnalyzeMode` with zero `serde_json::Value` RPC bags) over `stdio-oneshot` and `hook-probe` with `CODE_PROVIDER_VERSION_SKEW` checking, return `std::process::ExitCode` with zero `std::process::exit()`, keep `crates/acdd-code/src/` at `15/15` entries, and emit `.acdd/codemap-metrics.json` atomically (`O_NOFOLLOW`) from cold build and delta publication with zero `unused_public_api`.'
acceptance_criteria:
- 'AC-1: `acdd_core::contracts::facts::AnalyzeMode` is the single canonical owner; `acdd-code` compiles as `[[bin]] acdd-code` exposing CLI subcommands, `stdio-oneshot`, and `hook-probe` over closed typed `CodeRequest`/`CodeResponse` enums with bounded `MAX_CODE_RPC_FRAME_BYTES` framing and `CODE_PROVIDER_VERSION_SKEW` checking; and cold/delta builds atomically emit `schema_version = 1` `.acdd/codemap-metrics.json` while refusing symlinks.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: define-code-client-port-and-analyze-mode
  title: Move AnalyzeMode into acdd-core/src/contracts/facts.rs, expose ports::capabilities, and define closed typed CodeRequest/CodeResponse/CodeHandshake + bounded NDJSON framing in acdd-core/src/ports/code_client.rs
  status: completed
  evidence: AnalyzeMode moved to crates/acdd-core/src/contracts/facts.rs (re-exported in spectrum/analyze/mod.rs), ports::capabilities exposed, CodeProviderClient/CodeRequest/CodeResponse/CodeHandshake/MAX_CODE_RPC_FRAME_BYTES/read_ndjson_frame/write_ndjson_frame live in ports/code_client.rs; cargo test ports::code_client PASS, lint 0 errors
- subtask_ref: implement-acdd-code-cli-and-metrics-publish
  title: Add clap + [[bin]] acdd-code to crates/acdd-code/Cargo.toml, implement cli/ stdio-oneshot and hook-probe handlers, and wire atomic O_NOFOLLOW .acdd/codemap-metrics.json emission into cold/delta publication
  status: completed
  evidence: 'clap + [[bin]] acdd-code added (15/15 src entries, ExitCode only), LocalCodeProvider implements CodeProviderClient and serves stdio-oneshot/hook-probe with MAX_CODE_RPC_FRAME_BYTES, atomic O_NOFOLLOW .acdd/codemap-metrics.json wired into cold/delta with ConfigEpoch (allow.yaml entry added per #3855/#4087); cli::provider + store::metrics + core::codemap_metrics PASS, lint 0 errors across cli/, metrics.rs, code_client.rs, versions.rs, epoch.rs'
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:code-provider-protocol-cli-and-metrics.deliver
  gate_id: deliver
  worker_id: code001-w3-deliver-helium
  claim_revision: 1
  contract_revision: 2
  candidate_tree: d4eb456f969172370205445464aa58108398d981
  committed_oid: 5829de95278018b7ee4496e779747b5bbd1d9c54
  accepted_at: 2026-12-29T20:47:21.362Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `acdd-code` entrypoints under `crates/acdd-code/src/cli/` serve closed typed `CodeRequest`/`CodeResponse` enums (sharing `acdd_core::contracts::facts::AnalyzeMode` with zero `serde_json::Value` RPC bags) over `stdio-oneshot` and `hook-probe` with `CODE_PROVIDER_VERSION_SKEW` checking, return `std::process::ExitCode` with zero `std::process::exit()`, keep `crates/acdd-code/src/` at `15/15` entries, and emit `.acdd/codemap-metrics.json` atomically (`O_NOFOLLOW`) from cold build and delta publication with zero `unused_public_api`.'
      verified: []
```

### task: spectrum-csr-graph-and-architecture-map

```yaml
task_ref: spectrum-csr-graph-and-architecture-map
target: Add flat Compressed Sparse Row graph (CsrGraph) projected from LatticeView in crates/acdd-code/src/spectrum/csr.rs, implement Spectrum Architecture Map projections (deterministic PageRank, Kosaraju SCCs, complexity/coupling, Blast-Radius, and JSON/GraphML export DTOs) in crates/acdd-code/src/spectrum/map.rs (superseding UX-007-map-projection), and expose the acdd-code query export (JSON/GraphML) CLI subcommand via reader/codemap/ and cli/ with zero unused_public_api
scope:
- crates/acdd-code/src/spectrum/mod.rs
- crates/acdd-code/src/spectrum/csr.rs
- crates/acdd-code/src/spectrum/map.rs
- crates/acdd-code/src/reader/codemap/
- crates/acdd-code/src/cli/
- crates/acdd-code/tests/
depends_on:
- code-provider-protocol-cli-and-metrics
tags:
- default
invariants:
- 'INV-CODE-FOUR-STAGE-PIPELINE: `spectrum/csr.rs` and `spectrum/map.rs` operate strictly over `&dyn LatticeView` with zero `rusqlite`, zero `petgraph` leaks outside `spectrum/`, strictly deterministic node/SCC/PageRank/GraphML output ordering, and live production callers via `acdd-code query export` (zero `unused_public_api`).'
acceptance_criteria:
- 'AC-3: `spectrum/csr.rs` constructs a flat deterministic `CsrGraph` over `LatticeView`; `spectrum/map.rs` produces byte-deterministic PageRank, Kosaraju SCC, complexity/coupling, Blast-Radius, and XML-escaped JSON/GraphML export DTOs across empty, disconnected, and cyclic graphs; and `acdd-code query export` exposes JSON/GraphML output consumed by `UI-001`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: build-csr-graph-and-spectrum-map
  title: Implement flat CsrGraph in spectrum/csr.rs and deterministic PageRank, Kosaraju SCC, complexity/coupling, Blast-Radius, and JSON/GraphML projections in spectrum/map.rs
  status: completed
  evidence: Implemented CsrGraph in spectrum/csr.rs and deterministic PageRank, iterative Kosaraju SCC, Blast-Radius, JSON/GraphML export in spectrum/map.rs; zero rusqlite/petgraph/std::fs/HashMap iteration order.
- subtask_ref: wire-query-export-cli-and-contract-tests
  title: Wire query export JSON/GraphML through reader/codemap/ and acdd-code cli/ and verify determinism and edge cases over InMemoryLattice
  status: completed
  evidence: Wired CodeMapReader::export_architecture_map and acdd-code query export --format json|graphml; clippy -D warnings clean and architecture_map 2/2 PASS (0.30s).
- subtask_ref: add-spectrum-map-and-graphml-projections
  title: add-spectrum-map-and-graphml-projections
  status: completed
  evidence: Verified by arch_review & impl_review on spectrum-csr-graph-and-architecture-map; ready for deliver
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:spectrum-csr-graph-and-architecture-map.deliver
  gate_id: deliver
  worker_id: code001-w4a-deliver-helium
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 80ef589c450e386160e985f050cc835b6d3f67a3
  committed_oid: 1df1596a3702a283b3e958eb05f17c9a4bf147f7
  accepted_at: 2026-12-29T22:09:43.158Z
  need_proofs:
    spectrum-csr-graph-and-architecture-map.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 58/200 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=d7bf8d07ca79aa4049fe0e77c4a0f91d1852724c;candidate=80ef589c450e386160e985f050cc835b6d3f67a3;max=200;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (40 warning(s), 192 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/reader/codemap/facade.rs:662 — new public callable `export_architecture_map`'
        - '[edit_pulse.new_file] crates/acdd-code/src/spectrum/csr.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/csr.rs:33 — new public callable `from_lattice`'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/csr.rs:99 — new public callable `out_neighbors`'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/csr.rs:105 — new public callable `in_neighbors`'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/csr.rs:110 — new public callable `find_node`'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/store/reader/open.rs'' relates to ''crates/acdd-code/src/reader/codemap/facade.rs'' (6 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/tests/core/reader_row_limits.rs'' relates to ''crates/acdd-code/src/reader/codemap/facade.rs'' (6 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/ports/code_client.rs'' relates to ''crates/acdd-code/src/cli/provider.rs'' (6 shared commits/callees)'
        execution_digest_salt: index_generation=5950917ce779f2ebaccf2855b3c58276ab4e5c5753a9a693a963f1c2e7d2c03d;live_files_digest=c37e3a09b27055bbb8a7c7665ef49fd089701a7cccf65ac3e845c7225c32558c
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CODE-FOUR-STAGE-PIPELINE: `spectrum/csr.rs` and `spectrum/map.rs` operate strictly over `&dyn LatticeView` with zero `rusqlite`, zero `petgraph` leaks outside `spectrum/`, strictly deterministic node/SCC/PageRank/GraphML output ordering, and live production callers via `acdd-code query export` (zero `unused_public_api`).'
      verified: []
```

### task: subprocess-code-provider-and-state-bridges

```yaml
task_ref: subprocess-code-provider-and-state-bridges
target: Implement SubprocessCodeProvider in src/state_bridge/code_domain/provider.rs and migrate CodeDomainProvider, LintDomainProvider, BudgetSpansProvider, DocsDomainProvider (remaining CodeMapReader/LintConfig/SymbolSelector decoupling, aligning docs_domain::run_links_check with cli/docs_check.rs doc_catalog_errors without re-reading acdd.yaml), worktree_db/worktree_scope, spec_collection (replacing duplicate parse_frontmatter_metadata with acdd_core::spec::frontmatter::split_frontmatter)/specs_digest, overview.rs (replacing 62 raw json! domain-lens/check DTOs across src/state_bridge/* with typed Serialize structs), and src/engine/ (retiring all 31 raw json! sites in guide.rs/init.rs into typed GuideTopicResp/InitResp DTOs, fixing guide.rs 17-vs-18 tool & query->pattern drift, and updating init.rs template to docs/specs + state_store + .acdd/cas/ + .acdd/hooks.yaml with typed AcddError) onto typed CodeProviderClient with autonomous pure-FS fallback, while retaining strictly the 6 thin transitional host-internal adapter signatures in services.rs, worktree_db.rs, overview.rs, code_domain/{command,score_baseline}.rs, and engine/guide.rs invoked by unmigrated Task 5 CLI/MCP callers until Task 5 retires them atomically
scope:
- src/state_bridge/code_domain/
- src/state_bridge/lint_domain/
- src/state_bridge/docs_domain/
- src/state_bridge/services.rs
- src/state_bridge/common.rs
- src/state_bridge/diff_paths.rs
- src/state_bridge/overview.rs
- src/state_bridge/spec_collection.rs
- src/state_bridge/specs_digest.rs
- src/state_bridge/worktree_db.rs
- src/state_bridge/worktree_scope.rs
- src/engine/
depends_on:
- code-provider-protocol-cli-and-metrics
tags:
- default
invariants:
- 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: `DocsDomainProvider` (`paths.*`, `specs.*`, `docs.links`, `docs.specs`, filesystem `docs.invariants`) and `SpecDomainProvider` run in-process without `acdd-code` or `code-map.sqlite`, while all `DomainProvider` indexed checks bind `(base_tree_oid, overlay_generation)` into `execution_digest_salt` and route 100% of business logic through `SubprocessCodeProvider` (`CodeProviderClient`), leaving only the 6 thin transitional CLI/MCP compile-bridge signatures for Task 5 deletion.'
acceptance_criteria:
- 'AC-2: `SubprocessCodeProvider` (`src/state_bridge/code_domain/provider.rs`) validates the `acdd-code` handshake (`CODE_PROVIDER_VERSION_SKEW`) and binds `(base_tree_oid, overlay_generation)` into `execution_digest_salt`; all `DomainProvider` implementations (`code_domain`, `lint_domain`, `docs_domain`), `spec_collection`, `specs_digest`, `worktree_scope`, `common`, typed `overview` DTOs, and `src/engine/{guide,init}.rs` (retiring all 62+31 raw `json!` sites) execute over `CodeProviderClient` or autonomous pure-FS fallback and degrade cleanly on missing `acdd-code`, while untouched `src/cli/*` and `src/mcp/*` remain compile-clean until Task 5 deletes the 6 thin transitional adapters.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: implement-subprocess-code-provider-and-salt
  title: Build SubprocessCodeProvider with sibling/PATH discovery, version handshake verification, and execution_digest_salt binding
  status: completed
  evidence: src/state_bridge/code_domain/provider.rs (301 LOC, SubprocessCodeProvider + CodeProviderClient + execution_digest_salt + discovery + handshake + error mapping matrix; 0 dup/dead_tails/lint errors; provider unit tests pass)
- subtask_ref: migrate-state-bridges-and-engine-to-client
  title: Migrate CodeDomainProvider, LintDomainProvider, BudgetSpansProvider, DocsDomainProvider, worktree_db/scope, and src/engine/ onto CodeProviderClient
  status: completed
  evidence: 'Migrated spec_collection frontmatter to acdd_core::spec::frontmatter::split_frontmatter, overview.rs & specs_digest.rs raw json! -> typed Serialize structs (typed RunId/ProfileId), engine/init.rs -> typed InitResp + v0.10 template + AcddError, engine/guide.rs 18->17 tools & query->pattern drift; posted #4098 blueprint_gap for missing CodeRequest RPC variants pending Task 5'
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:subprocess-code-provider-and-state-bridges.deliver
  gate_id: deliver
  worker_id: code001-w4b-deliver-helium
  claim_revision: 1
  contract_revision: 1
  candidate_tree: cc5516b392246d1f263c1d330dafa8c36ad4e582
  committed_oid: 5692b9c5fcc1e0a61cdc680ba1a0982ad61d1f1c
  accepted_at: 2026-12-29T21:42:14.929Z
  need_proofs:
    subprocess-code-provider-and-state-bridges.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 196/200 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=ab46f7624f8252c327af07905d222824374bc7d8;candidate=cc5516b392246d1f263c1d330dafa8c36ad4e582;max=200;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (202 warning(s), 192 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] src/state_bridge/code_domain/provider.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''src/state_bridge/worktree_db.rs'' relates to ''src/state_bridge/lint_domain/check.rs'' (19 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/state_bridge/code_domain/context.rs'' relates to ''src/state_bridge/code_domain/signature_scope.rs'' (17 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/cli/mod.rs'' relates to ''src/state_bridge/services.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=e2df2a52be98d875ce4ab97031ec5fea9c864fb106cf418a303f3f06b62b0b8b;live_files_digest=6bb8132453b65dde92c89a0cb421890242f0af1323597e63862827c562ead033
  rollup:
    verified_invariants:
      applicable:
      - 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: `DocsDomainProvider` (`paths.*`, `specs.*`, `docs.links`, `docs.specs`, filesystem `docs.invariants`) and `SpecDomainProvider` run in-process without `acdd-code` or `code-map.sqlite`, while all `DomainProvider` indexed checks bind `(base_tree_oid, overlay_generation)` into `execution_digest_salt` and route 100% of business logic through `SubprocessCodeProvider` (`CodeProviderClient`), leaving only the 6 thin transitional CLI/MCP compile-bridge signatures for Task 5 deletion.'
      verified: []
```

### task: code-provider-stdio-serve-and-core-rpcs

```yaml
task_ref: code-provider-stdio-serve-and-core-rpcs
target: Fix the W2 ensure_profile_linker_dispatch() delta panic permanently at the entry of crates/acdd-code/src/linker/model/contracts.rs::resolution_digest and crates/acdd-code/src/pipeline/delta.rs::delta_with_test_hooks with a fresh-process delta regression test (#4107); expose public OverlayMeta (base_tree_oid, overlay_generation, worktree_path, schema_version, manifest_digest) and its confined read-only accessor in crates/acdd-code/src/store/facade/overlay.rs; add persistent multi-request NDJSON server mode (acdd-code stdio-serve) bounded per frame by MAX_CODE_RPC_FRAME_BYTES for lazy idle-expiring MCP child management; and expand closed typed CodeRequest/CodeResponse enums in crates/acdd-core/src/ports/code_client (zero serde_json::Value RPC bags, zero raw-JSON string smuggling) + crates/acdd-code/src/cli/provider/ covering core read, search, ast_grep, get_doc, full lint (report + ratchets + rules/allow), edit_pulse, pre_edit_shields, overlay_meta, and delta operations over existing CodeMapReader/pipeline/reader/spectrum owners (validate_lint_config and budget_spans remain solely in W4d)
scope:
- crates/acdd-core/src/ports/mod.rs
- crates/acdd-core/src/ports/domain.rs
- crates/acdd-core/src/ports/code_client.rs
- crates/acdd-core/src/ports/code_client/
- crates/acdd-code/src/cli/
- crates/acdd-code/src/store/facade/overlay.rs
- crates/acdd-code/src/linker/model/contracts.rs
- crates/acdd-code/src/linker/rust/forwarding/mod.rs
- crates/acdd-code/src/linker/rust/linker_impl/imports.rs
- crates/acdd-code/src/pipeline/delta.rs
- crates/acdd-code/src/spectrum/lint/hygiene/unused_public_api/over_wide.rs
- crates/acdd-code/tests/core/
- crates/acdd-code/tests/incremental/
- crates/acdd-code/tests/linker.rs
extended_scope:
- path: crates/acdd-code/src/linker/rust/forwarding/mod.rs
  reason: Resolve self-package bin->lib namespace root (#4122)
- path: crates/acdd-code/src/linker/rust/linker_impl/imports.rs
  reason: Resolve self-package bin->lib module_graph_start (#4122)
depends_on:
- spectrum-csr-graph-and-architecture-map
- subprocess-code-provider-and-state-bridges
tags:
- default
invariants:
- 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` carries closed typed wire DTOs (zero `serde_json::Value` RPC bags) for core read/search/docs/lint/edit_pulse/shields/overlay_meta/delta operations over `acdd-code stdio-oneshot` and persistent `acdd-code stdio-serve`, `store/facade/overlay.rs` exposes typed `OverlayMeta`, and fresh-process `delta` initializes `ensure_profile_linker_dispatch()` without panicking.'
acceptance_criteria:
- 'AC-2: Fresh-process delta refresh passes without `ensure_profile_linker_dispatch()` panic; `OverlayMeta` (`base_tree_oid`, `overlay_generation`) is publicly readable; `acdd-code stdio-serve` serves multiple typed NDJSON `CodeRequest` frames until EOF; and all core read/search/ast_grep/get_doc/lint/edit_pulse/shields/overlay_meta/delta typed RPC variants pass round-trip parity tests with zero `serde_json::Value` on the RPC boundary.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: fix-delta-dispatch-and-overlay-meta
  title: Call ensure_profile_linker_dispatch() in resolution_digest and delta_with_test_hooks with fresh-process regression test, and expose public OverlayMeta in store/facade/overlay.rs
  status: completed
  evidence: 'Fixed #4107 ensure_profile_linker_dispatch() in contracts.rs/delta.rs, exposed OverlayMeta + read_validated_overlay_meta with stale-schema-first and shared-lock anchor validation, and fixed #4122 bin->lib linker + over_wide.rs; verified green across build rev4, arch_review rev4, impl_review rev4 (2/2 mutations killed), and quick_fix (#4129).'
- subtask_ref: add-stdio-serve-and-core-rpcs
  title: Add persistent acdd-code stdio-serve loop and closed typed CodeRequest/CodeResponse contracts and handlers for read, search, ast_grep, get_doc, lint, edit_pulse, pre_edit_shields, overlay_meta, and delta
  status: completed
  evidence: Implemented persistent stdio-serve NDJSON loop (FrameStep + bounded drain_until_newline) and closed typed core RPCs (read, search, ast_grep, get_doc, lint, lint_detail, edit_pulse, pre_edit_shields, overlay_meta, DeltaReport) with zero serde_json::Value; verified green in linked_overlay_parity (2/2), linker (114/114), lint.lint (0 errors / 192 rules), and quick_fix (#4129).
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:code-provider-stdio-serve-and-core-rpcs.deliver
  gate_id: deliver
  worker_id: deliverer-w4c1
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 306ca7a33f561a95afccfe7681422780c870abf2
  committed_oid: 66497594886a126a329c16f0a3861de4b3c54a6f
  accepted_at: 2026-12-30T01:07:07.925Z
  need_proofs:
    code-provider-stdio-serve-and-core-rpcs.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 148/200 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=cea03f0cb87b346c1090e97d66f7a54fd3b1fcf4;candidate=306ca7a33f561a95afccfe7681422780c870abf2;max=200;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (37 warning(s), 192 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/codec.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/handlers.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/lint_handlers.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/search_handlers.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/store/facade/overlay.rs:296 — new public callable `read_validated_overlay_meta`'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/linker/rust/forwarding/alias_resolver.rs'' relates to ''crates/acdd-code/src/linker/rust/forwarding/mod.rs'' (16 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/store/writer/delta.rs'' relates to ''crates/acdd-code/src/store/facade/overlay.rs'' (16 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/pipeline/cold.rs'' relates to ''crates/acdd-code/src/pipeline/delta.rs'' (14 shared commits/callees)'
        execution_digest_salt: index_generation=ebcbde562a20f29763192294f9592905ed299136d8c3f1884ee1f4bf7f2f7769;live_files_digest=07984e4cb9d1b14279ac7e107d15663e2a34e9647363c2d7d9926eaa4d9e70b3
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` carries closed typed wire DTOs (zero `serde_json::Value` RPC bags) for core read/search/docs/lint/edit_pulse/shields/overlay_meta/delta operations over `acdd-code stdio-oneshot` and persistent `acdd-code stdio-serve`, `store/facade/overlay.rs` exposes typed `OverlayMeta`, and fresh-process `delta` initializes `ensure_profile_linker_dispatch()` without panicking.'
      verified: []
    review_summary: 'Add stdio-serve, closed typed core RPCs, OverlayMeta, and #4107/#4122 linker fixes'
```

### task: code-provider-graph-and-analyze-rpcs

```yaml
task_ref: code-provider-graph-and-analyze-rpcs
target: Expand closed typed CodeRequest/CodeResponse enums in crates/acdd-core/src/ports/code_client (zero serde_json::Value RPC bags, zero raw-JSON string smuggling) + crates/acdd-code/src/cli/provider/ covering graph queries (sql, untested, implementations, slice, unwired, duplicates, dead_tails, tests, prove_removal, syntax), inspect, explain, impact, export_map, full overview, all 10 AnalyzeMode per-mode typed payloads, score, and typed AmbiguousSelector candidates over existing CodeMapReader/spectrum owners
scope:
- crates/acdd-core/src/ports/code_client.rs
- crates/acdd-core/src/ports/code_client/
- crates/acdd-code/src/cli/
- crates/acdd-code/tests/core/
depends_on:
- code-provider-stdio-serve-and-core-rpcs
tags:
- default
invariants:
- 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` carries closed typed wire DTOs (zero `serde_json::Value` RPC bags) for all graph query, inspect/explain/impact, export_map, full overview, all 10 `AnalyzeMode` payloads, score, and typed `AmbiguousSelector` candidates over `acdd-code stdio-oneshot` and `stdio-serve`.'
acceptance_criteria:
- 'AC-2: All graph query, inspect, explain, impact, export_map, full overview, all 10 `AnalyzeMode` per-mode payloads, score, and `AmbiguousSelector` typed RPC variants pass round-trip parity tests against canonical `CodeMapReader` outputs on a shared index generation with zero `serde_json::Value` on the RPC boundary.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: add-graph-query-and-export-rpcs
  title: Add closed typed CodeRequest/CodeResponse DTOs and handlers for graph queries, inspect, explain, impact, export_map, full overview, and AmbiguousSelector candidates
  status: completed
  evidence: Closed typed graph (all 10 ops + SqlCell + read-only SQL guard), nav (inspect/explain/impact + AmbiguousSelector), export_map, full overview DTOs and handlers with zero serde_json::Value
- subtask_ref: add-all-analyze-modes-and-score-rpcs
  title: Add closed typed per-mode AnalyzeMode (all 10 modes) and score RPC DTOs, server handlers, and canonical parity tests
  status: completed
  evidence: All 10 AnalyzeMode strict per-mode payloads + Score (direct ScorecardView decode + suggestions), parity test green on real git fixture
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:code-provider-graph-and-analyze-rpcs.deliver
  gate_id: deliver
  worker_id: deliverer-w4c2
  claim_revision: 1
  contract_revision: 1
  candidate_tree: b3550adf7b5c76901422bed1524e863cf2ec9dba
  committed_oid: c692393226a6bb14b2b3d5222338067e7b8a1fa3
  accepted_at: 2026-12-30T03:41:07.359Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` carries closed typed wire DTOs (zero `serde_json::Value` RPC bags) for all graph query, inspect/explain/impact, export_map, full overview, all 10 `AnalyzeMode` payloads, score, and typed `AmbiguousSelector` candidates over `acdd-code stdio-oneshot` and `stdio-serve`.'
      verified: []
    review_summary: Add closed lossless graph/navigation/export/overview/analyze/score RPC DTOs and direct-decode handlers with dual-transport parity
```

### task: migrate-remaining-state-bridges-off-acdd-code

```yaml
task_ref: migrate-remaining-state-bridges-off-acdd-code
target: 'Reuse existing Serialize/Deserialize acdd_core::ports::{DomainCheckReq, DomainCheckOutcome, FreshnessObservation} (adding #[derive(JsonSchema)] in crates/acdd-core/src/ports/domain.rs) directly on CodeRequest/CodeResponse and define closed typed wire DTOs in crates/acdd-core/src/ports/code_client for ValidateLintConfig (zero Vec<Value>), BudgetFacts (BudgetFactsReq/BudgetTestFacts wire DTOs), and ContextLens params (converting DomainContextReq.params at the host DomainProvider edge so code_client and cli/provider/** carry zero serde_json::Value); atomically move acdd_code-coupled domain-check and lens evaluators (seam, signature_scope, claims, budget_facts, review_signals, lint_domain, docs_domain/{invariants,ranking}) from the 18 disjoint src/state_bridge/ files into crates/acdd-code/src/cli/provider/ (single commit = zero cross-crate duplicates); fix #4104 item 3 (tests/acdd/spec_schemas/memory.rs:707 zeta-edge-linked ranking) at its root cause in crates/acdd-code/src/spectrum/traversal/change_impact.rs::collect_symbol_seed_rows (row["node_hash"].as_i64() instead of alphabetical BTreeMap o.values().next()); switch the 18 src/state_bridge/ files onto SubprocessCodeProvider with real (base_tree_oid, overlay_generation) execution_digest_salt binding and autonomous pure-FS fallback (12 files drop 100% of acdd_code imports immediately, while strictly 6 thin zero-business-logic compiler-pinned signatures remain for untouched W5 callers until W5 deletes them atomically); and lift #[cfg(any(test, feature = "test-support"))] on SubprocessCodeProvider'
scope:
- .acdd/lint/allow.yaml
- .acdd/lint/rules.yaml
- crates/acdd-core/src/ports/mod.rs
- crates/acdd-core/src/ports/domain.rs
- crates/acdd-core/src/ports/code_client.rs
- crates/acdd-core/src/ports/code_client/
- crates/acdd-code/src/cli/
- crates/acdd-code/src/lint_contract/mod.rs
- crates/acdd-code/src/lint_contract/check_input.rs
- crates/acdd-code/src/reader/codemap/facade.rs
- crates/acdd-code/src/spectrum/traversal/change_impact.rs
- crates/acdd-code/tests/incremental/linked_overlay_parity.rs
- src/state_bridge/common.rs
- src/state_bridge/diff_paths.rs
- src/state_bridge/code_domain/budget_facts.rs
- src/state_bridge/code_domain/claims.rs
- src/state_bridge/code_domain/common.rs
- src/state_bridge/code_domain/context.rs
- src/state_bridge/code_domain/mod.rs
- src/state_bridge/code_domain/provider.rs
- src/state_bridge/code_domain/review_signals.rs
- src/state_bridge/code_domain/seam.rs
- src/state_bridge/code_domain/signature_scope.rs
- src/state_bridge/docs_domain/
- src/state_bridge/lint_domain/
- src/state_bridge/spec_collection.rs
- src/state_bridge/specs_digest.rs
- src/state_bridge/worktree_scope.rs
depends_on:
- code-provider-graph-and-analyze-rpcs
tags:
- default
invariants:
- 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: Strictly 12 of the 18 migrated `src/state_bridge/` files carry zero `acdd_code` imports while strictly 6 thin zero-business-logic compile stubs (`code_domain/common.rs::CodeDomainProvider.lint`, `worktree_scope.rs::index_generation`, `lint_domain/categories.rs::GatedCategories`, `lint_domain/check.rs::write_lint_allow_file`, `lint_domain/common.rs::LintDomainProvider::with_code_db`, `docs_domain/mod.rs::DocsDomainProvider::with_code_db`) remain compiler-pinned for untouched W5 callers (`score_baseline.rs`/`command.rs`/`services.rs`/`overview.rs`) until W5 deletes them atomically; all indexed domain checks/lenses bind live `(base_tree_oid, overlay_generation)` into `execution_digest_salt` and route over live `SubprocessCodeProvider` via closed typed wire DTOs with full `JsonSchema` parity (zero `serde_json::Value` in `code_client` or `cli/provider/**`); and pure-FS `DocsDomainProvider` checks/lenses remain autonomous when `acdd-code` is absent.'
acceptance_criteria:
- 'AC-2: `SubprocessCodeProvider` compiles unconditionally (no `#[cfg(any(test, feature = "test-support"))]` gate) with live production callers across `CodeDomainProvider`, `LintDomainProvider`, `BudgetSpansProvider`, and `DocsDomainProvider`; exact `12-zero-imports + 6-compiler-pinned-stubs` boundary holds across the 18 scoped `src/state_bridge/` files (zero business logic reading `ArchitectureConfig` inside the `with_code_db` constructor stubs); closed typed wire DTOs in `code_client` + `#[derive(JsonSchema)]` on `DomainCheckReq`/`DomainCheckOutcome`/`FreshnessObservation` cover `ValidateLintConfig`, `BudgetFacts`, and `ContextLens` params with zero `serde_json::Value` in `code_client`/`cli/provider/**` (`DomainContextReq.params` converted at the host `DomainProvider` edge); `(base_tree_oid, overlay_generation)` from `OverlayMeta` binds into `execution_digest_salt`; `#4104` item 3 (`zeta-edge-linked` memory ranking via `change_impact.rs::collect_symbol_seed_rows` `row["node_hash"].as_i64()`) is fixed at its production owner; and untouched CLI/MCP callers stay compile-clean via the 6 thin transitional bridges + 6 stubs pending Task 5.'
contract_revision: 6
status: completed
subtasks:
- subtask_ref: move-domain-evaluators-into-code-provider
  title: Add RunDomainCheck/ObserveFreshness/ContextLens RPCs reusing acdd_core::ports::{DomainCheckReq,DomainCheckOutcome,FreshnessObservation,DomainContextReq} and move acdd_code check/lens evaluators atomically into crates/acdd-code/src/cli/provider/
  status: completed
  evidence: 'Moved seam/signature_scope/claims/context/budget_facts/lint_domain/docs_domain evaluators into crates/acdd-code/src/cli/provider/domain/ behind closed Value-free wire DTOs in code_client/domain.rs (RuleId typed, zero serde_json::Value in cli/provider/**); fixed #4104 item 3 in change_impact.rs (seed_hash alias + node_hash lookup, memory.rs:707 PASS in 2.22s); canonical lint_check_input_schema in acdd_core::ports; lint 0 errors across 192 rules, duplicates=0, dead_tails=0.'
- subtask_ref: switch-18-state-bridge-files-to-subprocess
  title: Switch all 18 disjoint src/state_bridge/ files onto SubprocessCodeProvider with live (base_tree_oid, overlay_generation) salt binding, autonomous pure-FS fallback, and unconditional SubprocessCodeProvider visibility
  status: completed
  evidence: 'Switched 18 state_bridge files onto unconditional SubprocessCodeProvider relocated to src/state_bridge/common.rs per #4153/#4154 (12 zero-import + 6 compiler-pinned stubs for untouched W5); real (base_tree_oid, overlay_generation) salt binding in format_salt; ARCH-BRIDGE-DOCS-ISOLATION=0, ARCH-SUBPROCESS-CONFINED=0, fmt --check PASS, net_loc=878 <= approved_max_net_loc=950.'
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:migrate-remaining-state-bridges-off-acdd-code.deliver
  gate_id: deliver
  worker_id: deliverer-w4d
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 580b63becc92931b0a76dfb5a3234d22d60144d7
  committed_oid: 5bc2e277d9da85d76fc396dc769ded1ee66c362b
  accepted_at: 2026-12-30T12:13:15.453Z
  need_proofs:
    migrate-remaining-state-bridges-off-acdd-code.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 58/200 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=311fb42f8c15e64d7555ab8eae53ae94342c4906;candidate=580b63becc92931b0a76dfb5a3234d22d60144d7;max=200;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (99 warning(s), 192 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.file_growth] crates/acdd-code/src/reader/codemap/facade.rs:1096 — production lines 984 -> 1096 (limit 1000)'
        - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/domain/budget_and_validation.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/domain/code_checks_claims.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/domain/code_checks_seam.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/domain/code_checks_sig.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/domain/code_context.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/spectrum/traversal/impact.rs'' relates to ''crates/acdd-code/src/spectrum/traversal/change_impact.rs'' (18 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/state_bridge/services.rs'' relates to ''src/state_bridge/common.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/spec_schemas/items.rs'' relates to ''crates/acdd-core/src/ports/mod.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=ec84261f15e3f62a68a8986ce853e101a25cc3aaa47e0a1179f7a1beea6474b6;live_files_digest=e4d6e35f3236a5ab517a87fcb90df7acc42ab55ed83d40eca2ad7198e7b48a29
  rollup:
    verified_invariants:
      applicable:
      - 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: Strictly 12 of the 18 migrated `src/state_bridge/` files carry zero `acdd_code` imports while strictly 6 thin zero-business-logic compile stubs (`code_domain/common.rs::CodeDomainProvider.lint`, `worktree_scope.rs::index_generation`, `lint_domain/categories.rs::GatedCategories`, `lint_domain/check.rs::write_lint_allow_file`, `lint_domain/common.rs::LintDomainProvider::with_code_db`, `docs_domain/mod.rs::DocsDomainProvider::with_code_db`) remain compiler-pinned for untouched W5 callers (`score_baseline.rs`/`command.rs`/`services.rs`/`overview.rs`) until W5 deletes them atomically; all indexed domain checks/lenses bind live `(base_tree_oid, overlay_generation)` into `execution_digest_salt` and route over live `SubprocessCodeProvider` via closed typed wire DTOs with full `JsonSchema` parity (zero `serde_json::Value` in `code_client` or `cli/provider/**`); and pure-FS `DocsDomainProvider` checks/lenses remain autonomous when `acdd-code` is absent.'
      verified: []
    review_summary: 'Migrate 18 state_bridge files to SubprocessCodeProvider (12 zero-import + 6 inert stubs), add closed domain RPCs, EffectiveAdapterWire, lock-free overlay salt, and #4104/#4169 fixes'
```

### task: cli-mcp-hooks-delegation-and-zero-treesitter-fence

```yaml
task_ref: cli-mcp-hooks-delegation-and-zero-treesitter-fence
target: 'Route all remaining root CLI files (src/cli/{commands/code.rs,commands/code/,hooks/,dispatch_code.rs,lint.rs,score.rs,paths.rs,docs_check.rs,mod.rs}, typing DocsCheckReport with schema_version: 1 + #[serde(deny_unknown_fields)] in docs_check.rs and retiring raw json! while ensuring --format json emits a single JSON ErrorEnvelope without duplicate stdout+stderr error noise), all 17 MCP tools (lazy idle-expiring acdd-code stdio-serve child, ErrorCode::AmbiguousSelector from CORE-001, consuming acdd_core::contracts::facts::AnalyzeMode in src/mcp/tools/inputs/mod.rs so ARCH-V010-HOST-NO-INDEX-COUPLING reaches 0, and deduplicating the 90-LOC federated search between dispatch_code.rs and mcp/tools/code_tools/search.rs), and typed src/format/ rendering + provenance spotlighting through CodeProviderClient; lift #[cfg(any(test, feature = "test-support"))] on WorkspaceServices::code_provider (#4102) and retire the 31 static-help json! literals in src/engine/guide.rs (#4102); atomically delete all 6 transitional acdd_code adapter wrappers in src/state_bridge/{mod.rs,services.rs,worktree_db.rs,overview.rs,code_domain/command.rs,code_domain/score_baseline.rs} and src/engine/guide.rs plus the 6 residual W4d compiler-pinned stubs (code_domain/common.rs, worktree_scope.rs, lint_domain/categories.rs, lint_domain/check.rs, lint_domain/common.rs, docs_domain/mod.rs admitted at W5 rebind after W4d delivers); relocate remaining code-plane tests (tests/query_context/ + code-only tests/core/) into crates/acdd-code/tests/, resolve #4104 items 1-2 (analyze_score_matrix.rs:123 BuiltinRuleId, LintSeverity ''warning'' test) + verify #4104 item 3 (memory.rs:707 fixed in W4d) + resolve inherited #4049 query_context failures (linked_workspaces overlay drift & symbol_context budget message); drop acdd-code plus dev-dependencies rusqlite and tree-sitter from root Cargo.toml; narrow ARCH-V010-NO-VALUE-IN-CODE-PROVIDER from.paths in .acdd/lint/rules-v010-migration.yaml strictly to the CodeProviderClient RPC boundary (fixing stale literal paths: crates/acdd-core/src/ports/code_client.rs -> crates/acdd-core/src/ports/code_client/** at line 359 and crates/acdd-code/src/spectrum/lint/docs_catalog.rs -> crates/acdd-code/src/spectrum/lint/docs/** at line 1687, alongside crates/acdd-code/src/cli/provider/** and src/state_bridge/code_domain/provider.rs) and promote both it and ARCH-V010-HOST-NO-INDEX-COUPLING to error at 0 violations; and benchmark cold-CLI --live-edit latency'
scope:
- crates/acdd-core/src/ports/code_client/
- crates/acdd-code/src/cli/
- crates/acdd-code/tests/incremental/linked_overlay_parity.rs
- crates/acdd-code/tests/core/provider_graph_analyze_parity.rs
- crates/acdd-code/tests/core/adapter_source_boundary.rs
- crates/acdd-code/tests/core/database_guard.rs
- crates/acdd-code/tests/core/storage_batches/storage_persistence.rs
- crates/acdd-code/src/reader/edit_pulse/mod.rs
- crates/acdd-code/src/spectrum/lint/hygiene/baseline_source.rs
- src/state_bridge/code_domain/read_surface.rs
- src/cli/commands/code.rs
- src/cli/commands/code/
- src/cli/hooks/
- src/cli/dispatch_code.rs
- src/cli/lint.rs
- src/cli/score.rs
- src/cli/paths.rs
- src/cli/docs_check.rs
- src/cli/mod.rs
- src/mcp/
- src/format/
- src/state_bridge/mod.rs
- src/state_bridge/diff_paths.rs
- src/state_bridge/services.rs
- src/state_bridge/worktree_db.rs
- src/state_bridge/overview.rs
- src/state_bridge/code_domain/command.rs
- src/state_bridge/code_domain/common.rs
- src/state_bridge/code_domain/mod.rs
- src/state_bridge/code_domain/score_baseline.rs
- src/engine/guide.rs
- Cargo.toml
- Cargo.lock
- crates/acdd-code/Cargo.toml
- crates/acdd-code/tests/core.rs
- crates/acdd-code/tests/query_context.rs
- crates/acdd-code/tests/query_context/
- crates/acdd-code/tests/common/
- .acdd/lint/rules-v010-migration.yaml
- tests/common/
- tests/core.rs
- tests/core/
- tests/query_context.rs
- tests/query_context/
- tests/mcp/
- tests/acdd/
- tests/commitment_integrity/
extended_scope:
- path: src/state_bridge/worktree_scope.rs
  reason: 'W5 cutover: retire the residual W4d compiler-pinned acdd_code stubs and update the single ArchitectureConfig::default() call in state_bridge/common.rs:743'
- path: src/state_bridge/lint_domain/categories.rs
  reason: 'W5 cutover: retire the residual W4d compiler-pinned acdd_code stubs and update the single ArchitectureConfig::default() call in state_bridge/common.rs:743'
- path: src/state_bridge/lint_domain/check.rs
  reason: 'W5 cutover: retire the residual W4d compiler-pinned acdd_code stubs and update the single ArchitectureConfig::default() call in state_bridge/common.rs:743'
- path: src/state_bridge/lint_domain/common.rs
  reason: 'W5 cutover: retire the residual W4d compiler-pinned acdd_code stubs and update the single ArchitectureConfig::default() call in state_bridge/common.rs:743'
- path: src/state_bridge/docs_domain/mod.rs
  reason: 'W5 cutover: retire the residual W4d compiler-pinned acdd_code stubs and update the single ArchitectureConfig::default() call in state_bridge/common.rs:743'
- path: src/state_bridge/common.rs
  reason: 'W5 cutover: retire the residual W4d compiler-pinned acdd_code stubs and update the single ArchitectureConfig::default() call in state_bridge/common.rs:743'
- path: src/state_bridge/lint_domain/mod.rs
  reason: 'W5 cutover: remove retired write_lint_allow_file and GatedCategories re-exports from lint_domain/mod.rs'
- path: src/cli/ctx.rs
  reason: 'W5 cutover: remove deleted QueryMode, CodeEnv, and services.lint() references from CliCodeCtx'
- path: src/cli/commands/present.rs
  reason: auto:lazy_scope
- path: tests/mcp.rs
  reason: auto:lazy_scope
depends_on:
- migrate-remaining-state-bridges-off-acdd-code
tags:
- default
invariants:
- 'INV-SLIM-ACDD-ZERO-TREESITTER: `cargo tree -p acdd` contains zero `acdd-code`, `tree-sitter*`, `petgraph`, or code-map `rusqlite` dependencies across normal and dev targets; root `src/` carries zero `acdd_code` imports (`ARCH-V010-HOST-NO-INDEX-COUPLING` = 0); and narrowed `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER` is promoted to `error` at `0` violations.'
acceptance_criteria:
- 'AC-2: CLI, MCP, hook, and commitment_integrity tests pass across typed `CodeProviderClient` delegation with provenance spotlighting hooks and typed code formatters (`src/format/`); all 6 transitional state_bridge/engine bridge adapters plus the 6 residual W4d compiler-pinned stubs (`code_domain/common.rs`, `worktree_scope.rs`, `lint_domain/categories.rs`, `lint_domain/check.rs`, `lint_domain/common.rs`, `docs_domain/mod.rs`, admitted at W5 rebind) are deleted; remaining `tests/query_context/` and code-only `tests/core/` tests relocate into `crates/acdd-code/tests/` (resolving `#4104` items 1–2, verifying `#4104` item 3 fixed in W4d, and resolving inherited `#4049` `linked_workspaces`/`symbol_context` failures); root `Cargo.toml` drops `acdd-code` and `[dev-dependencies]` `tree-sitter`/`rusqlite`; pure-FS `acdd read` and `acdd docs check` succeed when `acdd-code` is absent; and `--release` cold-CLI `acdd lint --live-edit` (`spawn(acdd) -> spawn(acdd-code)`, ad-hoc `codesign`ed on macOS) achieves `p50 <= 25 ms` and `p95 <= 25 ms`.'
contract_revision: 10
status: completed
subtasks:
- subtask_ref: delegate-cli-hooks-and-format-provenance
  title: Delegate src/cli/{commands/code/,hooks/,dispatch_code,lint,score,paths,docs_check,mod} onto SubprocessCodeProvider/pure-FS fallback and migrate code formatters in src/format/ off serde_json::Value with provenance spotlighting
  status: completed
  evidence: Delegated src/cli/{commands/code,hooks,dispatch_code,lint,score,paths,docs_check,mod} onto SubprocessCodeProvider/pure-FS fallback, retired transitional bridge adapters/stubs, promoted ARCH-V010-NO-VALUE-IN-CODE-PROVIDER and ARCH-V010-HOST-NO-INDEX-COUPLING to error (0 violations), and verified tests/acdd 157/157 + tests/core 34/34 + tests/commitment_integrity 8/8.
- subtask_ref: wire-lazy-mcp-child-drop-crate-dep-and-bench
  title: Manage lazy idle-expiring acdd-code child in acdd mcp, drop acdd-code and dev tree-sitter/rusqlite from root Cargo.toml, update tests/{mcp,acdd,commitment_integrity}, and benchmark --release cold-CLI <= 25 ms --live-edit p50/p95
  status: completed
  evidence: Wired lazy idle-expiring acdd-code child in src/mcp/server/code_child.rs, dropped acdd-code and dev tree-sitter/rusqlite from root Cargo.toml (cargo tree -p acdd has 0 forbidden edges), relocated code-only tests to crates/acdd-code/tests/ (query_context 121/121, database_guard 5/5, provider_graph_analyze_parity 1/1, linked_overlay_parity 2/2), verified tests/mcp 247/247, and benchmarked cold --release acdd lint --live-edit at p50=23ms p95=24ms (<=25ms).
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:cli-mcp-hooks-delegation-and-zero-treesitter-fence.deliver
  gate_id: deliver
  worker_id: deliverer-w5
  claim_revision: 1
  contract_revision: 4
  candidate_tree: c584afd7ee95196572fa5be5782369d378d806b6
  committed_oid: d053ae2ab7e4e16140d0b4a2ea32d5cf02ed6063
  accepted_at: 2026-12-30T21:39:11.737Z
  need_proofs:
    cli-mcp-hooks-delegation-and-zero-treesitter-fence.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 198/200 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=50cd7d876ef8b1514b8808055c89ec7ea9150bbd;candidate=c584afd7ee95196572fa5be5782369d378d806b6;max=200;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (875 warning(s), 192 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.file_growth] src/cli/dispatch_code.rs:1061 — production lines 749 -> 1061 (limit 1000)'
        - '[edit_pulse.file_growth] src/engine/guide.rs:1043 — production lines 565 -> 1043 (limit 1000)'
        - '[edit_pulse.new_file] crates/acdd-code/src/cli/provider/read_handlers.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-core/src/ports/code_client/discovery.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-core/src/ports/code_client/read_search.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] src/mcp/server/code_child.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''tests/acdd/swarm/blackboard_and_ops.rs'' relates to ''tests/acdd/swarm/schema_and_storage.rs'' (23 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/swarm/concurrency_and_contention.rs'' relates to ''tests/acdd/swarm/handoff_and_worktrees.rs'' (23 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''tests/acdd/swarm/handoff_and_worktrees.rs'' (20 shared commits/callees)'
        execution_digest_salt: index_generation=7f09823153cb8badaaa2da98bd2a01365f93b61ff6781df22fd2556c77d3bb12;live_files_digest=04022d2101785219a846192b71170118a70d0f9394e9417e56827ee167b07a76
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SLIM-ACDD-ZERO-TREESITTER: `cargo tree -p acdd` contains zero `acdd-code`, `tree-sitter*`, `petgraph`, or code-map `rusqlite` dependencies across normal and dev targets; root `src/` carries zero `acdd_code` imports (`ARCH-V010-HOST-NO-INDEX-COUPLING` = 0); and narrowed `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER` is promoted to `error` at `0` violations.'
      verified: []
    review_summary: 'feat(acdd): delegate CLI/MCP/hooks to acdd-code RPC and enforce zero-treesitter host fence'
```

### task: type-codemap-reader-and-retire-raw-shims

```yaml
task_ref: type-codemap-reader-and-retire-raw-shims
target: 'Now that W5 has detached root src/ from acdd-code, eliminate the transitional Value -> Raw* -> *View double-translation layer inside acdd-code: migrate CodeMapReader (reader/), pipeline/ (build/delta), spectrum/{analyze,traversal,lint}/, and store/{reader,symbols}/ producers off untyped serde_json::Value onto direct closed typed acdd_core::ports::code_client::*View returns (matching analyze_score -> Scorecard), delete ALL transitional Raw* structs and serde_json::Value decoders in crates/acdd-code/src/cli/provider/{handlers,graph_handlers,nav_handlers,analyze_handlers,lint_handlers,search_handlers,codec}.rs, extend ARCH-V010-NO-VALUE-IN-CODE-PROVIDER in .acdd/lint/rules-v010-migration.yaml to cover these typed producer modules, and update relocated crates/acdd-code/tests/ assertions so W6 (tree-sitter 0.25 parse_gap) and CODE-002..006 operate directly on typed structs with zero shadow JSON envelopes'
scope:
- crates/acdd-core/src/ports/code_client/
- crates/acdd-code/src/reader/
- crates/acdd-code/src/pipeline/
- crates/acdd-code/src/spectrum/analyze/
- crates/acdd-code/src/spectrum/traversal/
- crates/acdd-code/src/spectrum/lint/
- crates/acdd-code/src/store/reader/
- crates/acdd-code/src/store/symbols/
- crates/acdd-code/src/store/ast_search.rs
- crates/acdd-code/src/store/paging.rs
- crates/acdd-code/src/store/lattice/
- crates/acdd-code/src/store/writer/mod.rs
- crates/acdd-code/src/cli/provider/
- crates/acdd-code/tests/
- .acdd/lint/rules-v010-migration.yaml
extended_scope:
- path: crates/acdd-code/src/scanner/discovery.rs
  reason: 'Type scanner::discovery::manifest_components directly to ManifestComponentsView so cli/provider/nav_handlers.rs retires its last decode_typed call and codec.rs deletes decode_typed completely (F1 in #4180)'
- path: crates/acdd-code/src/scanner/discovery
  reason: Delete dead Component::into_value and type add_diagnostic directly to ManifestDiagnosticView alongside scanner/discovery.rs
- path: crates/acdd-code/src/lint_contract/settings/mod.rs
  reason: re-export pub EffectiveSettingValue for pub field EffectiveSetting.value to eliminate decode_typed in cli/provider/lint_handlers.rs
- path: crates/acdd-code/src/lint_contract/mod.rs
  reason: re-export pub EffectiveSettingValue for cli/provider/lint_handlers.rs
- path: src/cli/dispatch_code.rs
  reason: Update exhaustive CodeResponse::Build match for cleanup_error field (#4185 F4)
- path: src/mcp/tools/code_tools/shared.rs
  reason: Update exhaustive CodeResponse::LintDetail match for partial_rules and diff_reuse_hints (#4185 F5)
depends_on:
- cli-mcp-hooks-delegation-and-zero-treesitter-fence
tags:
- default
invariants:
- 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeMapReader` (`reader/`), `pipeline/`, `spectrum/{analyze,traversal,lint}/`, and `store/{reader,symbols}/` return closed typed `acdd_core::ports::code_client::*View` structs directly (zero `serde_json::Value` envelopes on the `cli/provider/` seam), and all transitional `Raw*` decoder structs in `crates/acdd-code/src/cli/provider/` are deleted.'
acceptance_criteria:
- 'AC-2: `CodeMapReader` (`analyze_with_mode`, `query_with_path_options`, `inspect`, `explain`, `impact`, `overview`, `read`, `search`, `ast_grep`, `get_doc`), `pipeline/` (`build`/`delta`), and `spectrum/lint/` return closed typed `acdd_core::ports::code_client::*View` DTOs directly; transitional `Raw*` structs and `serde_json::Value` decoders in `crates/acdd-code/src/cli/provider/` are deleted (net LOC negative or <= 300); `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER` covers the migrated producer paths at `error`; and all `crates/acdd-code/tests/` suites plus `acdd lint --categories all --severity error` pass with 0 errors and 0 duplicates.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: type-analyze-and-graph-producers
  title: Migrate CodeMapReader (reader/), pipeline/, spectrum/{analyze,traversal,lint}/, and store/{reader,symbols}/ off serde_json::Value onto direct closed typed acdd_core::ports::code_client::*View returns
  status: completed
  evidence: Verified in accepted candidate tree 480652291fca0ab357bf770f9ca6ccaa3170122b
- subtask_ref: retire-provider-raw-shims-and-update-tests
  title: Delete transitional Raw* structs and Value decoders in crates/acdd-code/src/cli/provider/, extend ARCH-V010-NO-VALUE-IN-CODE-PROVIDER in .acdd/lint/rules-v010-migration.yaml, update relocated crates/acdd-code/tests/, and verify 0 lint/duplicate errors
  status: completed
  evidence: Verified in accepted candidate tree 480652291fca0ab357bf770f9ca6ccaa3170122b
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:type-codemap-reader-and-retire-raw-shims.deliver
  gate_id: deliver
  worker_id: deliverer-4133
  claim_revision: 1
  contract_revision: 7
  candidate_tree: 480652291fca0ab357bf770f9ca6ccaa3170122b
  committed_oid: 4b1c67cbcff22fec761ab90e61e3a40661149fbe
  accepted_at: 2026-12-31T04:11:30.691Z
  need_proofs:
    type-codemap-reader-and-retire-raw-shims.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 23/200 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=e1610777f01c783fa8a64c46b52e87100c3bd3e6;candidate=480652291fca0ab357bf770f9ca6ccaa3170122b;max=200;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (126 warning(s), 192 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.file_growth] crates/acdd-code/src/reader/codemap/facade.rs:1099 — production lines 1096 -> 1099 (limit 1000)'
        - '[edit_pulse.file_growth] src/cli/dispatch_code.rs:1086 — production lines 1061 -> 1086 (limit 1000)'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/reader/codemap/hook_facts.rs:11 — new public callable `hook_path_facts`'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/reader/codemap/hook_facts.rs:20 — new public callable `hook_symbol_matches`'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/analyze/score/model.rs:19 — new public callable `as_str`'
        - '[edit_pulse.new_public_symbol] crates/acdd-code/src/spectrum/analyze/score/model.rs:54 — new public callable `as_str`'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/spectrum/lint/runner/mod.rs'' relates to ''crates/acdd-code/src/spectrum/lint/runner/response.rs'' (16 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/store/lattice/memory/lint.rs'' relates to ''crates/acdd-code/src/store/lattice/memory/mod.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/tests/core/fact_persistence.rs'' relates to ''crates/acdd-code/tests/incremental/scope.rs'' (12 shared commits/callees)'
        execution_digest_salt: index_generation=b64a3b4f7b0b95dc2d7bde60b38f7c036c1cbe2b44200cb1ef829d013416335c;live_files_digest=f294cb94faa0f42fb041abd44e5cfa2196aae17a7bb0433722043ef716801e64
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeMapReader` (`reader/`), `pipeline/`, `spectrum/{analyze,traversal,lint}/`, and `store/{reader,symbols}/` return closed typed `acdd_core::ports::code_client::*View` structs directly (zero `serde_json::Value` envelopes on the `cli/provider/` seam), and all transitional `Raw*` decoder structs in `crates/acdd-code/src/cli/provider/` are deleted.'
      verified: []
    review_summary: 'refactor(acdd-code): type CodeMapReader producers and retire transitional Raw* shims'
```

### task: tree-sitter-025-grammar-fidelity-and-parse-gap

```yaml
task_ref: tree-sitter-025-grammar-fidelity-and-parse-gap
target: 'Sole CODE-001 schema-bump owner: promote ENGINE_SCHEMA_VERSION to integer in crates/acdd-core/src/config/constants.rs (and reconcile CodeHandshake/wire DTOs across code_client.rs, acdd-code cli/, state_bridge/{code_domain,overview}, and src/format/), upgrade bundled grammars in isolated crates/acdd-code to tree-sitter 0.25 (tree-sitter-kotlin-ng 1.1.0 + vendor/proto + build.rs + ast/visitor/value_position.rs + languages/{routes/bindings.rs,manifests/toml_manifest.rs}), add Authoritative vs BestEffort syntax.parse_gap with persisted errors.end_line spans (models/types.rs, ast/visitor/, pipeline/{delta,shared,cold_extraction}, store/) separated from syntax.parse and score across overview/diagnostics/impact/edit_pulse/docs_lint (reader/{codemap/,diagnostics.rs,edit_pulse/}, spectrum/{lint/{syntax,hygiene,design_depth,docs},analyze,traversal/impact.rs}), propagate a local/1-hop Poisoned/AnalysisGap bit (from syntax.parse_gap spans and opaque unexpanded macros, never transitively across callers), and add minimal closed-world gap-span fail-open'
scope:
- Cargo.toml
- Cargo.lock
- crates/acdd-core/src/config/constants.rs
- crates/acdd-core/src/ports/code_client.rs
- crates/acdd-core/src/ports/code_client/
- crates/acdd-code/Cargo.toml
- crates/acdd-code/build.rs
- crates/acdd-code/vendor/
- crates/acdd-code/src/models/types.rs
- crates/acdd-code/src/ast/visitor/
- crates/acdd-code/src/languages/
- crates/acdd-code/src/store/
- crates/acdd-code/src/pipeline/delta.rs
- crates/acdd-code/src/pipeline/shared.rs
- crates/acdd-code/src/pipeline/cold_extraction.rs
- crates/acdd-code/src/reader/codemap/
- crates/acdd-code/src/reader/diagnostics.rs
- crates/acdd-code/src/reader/edit_pulse/
- crates/acdd-code/src/spectrum/lint/syntax/
- crates/acdd-code/src/spectrum/lint/hygiene/
- crates/acdd-code/src/spectrum/lint/design_depth/
- crates/acdd-code/src/spectrum/lint/docs/
- crates/acdd-code/src/spectrum/analyze/
- crates/acdd-code/src/spectrum/traversal/impact.rs
- crates/acdd-code/src/cli/
- crates/acdd-code/tests/
- src/state_bridge/code_domain/
- src/state_bridge/overview.rs
- src/format/
extended_scope:
- path: crates/acdd-code/src/semantic/typed_facts/binary.rs
  reason: W6 Diagnostic.end_line binary codec, BuiltinRuleId::SyntaxParseGap declaration/metadata/registry dispatch, and shared LintIndexData gap-span owner
- path: crates/acdd-code/src/semantic/typed_facts/string_table.rs
  reason: W6 Diagnostic.end_line binary codec, BuiltinRuleId::SyntaxParseGap declaration/metadata/registry dispatch, and shared LintIndexData gap-span owner
- path: crates/acdd-code/src/lint_contract/settings/decl.rs
  reason: W6 Diagnostic.end_line binary codec, BuiltinRuleId::SyntaxParseGap declaration/metadata/registry dispatch, and shared LintIndexData gap-span owner
- path: crates/acdd-code/src/lint_contract/metadata.rs
  reason: W6 Diagnostic.end_line binary codec, BuiltinRuleId::SyntaxParseGap declaration/metadata/registry dispatch, and shared LintIndexData gap-span owner
- path: crates/acdd-code/src/spectrum/lint/registry.rs
  reason: W6 Diagnostic.end_line binary codec, BuiltinRuleId::SyntaxParseGap declaration/metadata/registry dispatch, and shared LintIndexData gap-span owner
- path: crates/acdd-code/src/spectrum/lint/types/mod.rs
  reason: W6 Diagnostic.end_line binary codec, BuiltinRuleId::SyntaxParseGap declaration/metadata/registry dispatch, and shared LintIndexData gap-span owner
- path: crates/acdd-code/src/ast/parse.rs
  reason: tree-sitter 0.25 deprecated Parser::set_timeout_micros under clippy -D warnings
- path: crates/acdd-code/src/ast/search/budget.rs
  reason: tree-sitter 0.25 deprecated Parser::set_timeout_micros under clippy -D warnings
- path: crates/acdd-code/src/pipeline/cold.rs
  reason: Resolve pre-existing Arc<DependencyRegistry>::framework_rule_diagnostics dead_tails lint error in languages/ scope
- path: crates/acdd-code/src/spectrum/traversal/liveness/reachability.rs
  reason: 'W6-F3 (#4211): carry authoritative occurrence lines on DanglingCall for span-local gap filtering instead of file-wide poisoning'
- path: crates/acdd-code/src/spectrum/traversal/change_impact.rs
  reason: 'W6-F2 (#4211): initialize parse_errors/parse_gaps on GitChangesImpactView in changed_impact_with_path_options'
depends_on:
- type-codemap-reader-and-retire-raw-shims
tags:
- default
invariants:
- 'INV-GRAMMAR-FIDELITY-025: `Authoritative` parse errors stay `syntax.parse` (`error`); `BestEffort` parse gaps emit `syntax.parse_gap` (`warn`) with `errors.end_line`, set a local/1-hop `Poisoned / AnalysisGap` bit on affected symbols and opaque unexpanded macros (never propagated transitively across callers), appear separately in `overview`/`diagnostics`/`impact`/`edit_pulse`/`docs_lint` and host `src/format/`, exclude cleanly from cleanliness score, and keep closed-world rules fail-open inside gap spans.'
acceptance_criteria:
- 'AC-3: All default and `--all-features` grammars compile on `tree-sitter 0.25` with integer `ENGINE_SCHEMA_VERSION` while `cargo tree -p acdd` stays free of `tree-sitter*`; broken `Authoritative` syntax remains `error`; Omarchy CSS & Bash hard `parse_errors = 0` (`<= 22` `syntax.parse_gap` files); MemPalace canary survives intact; and `overview`/`diagnostics`/`impact`/`edit_pulse` plus host wire DTOs and formatters separate `parse_gap` from `parse_errors`.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: upgrade-tree-sitter-025-and-schema-bump
  title: Promote ENGINE_SCHEMA_VERSION to integer in acdd-core/src/config/constants.rs, upgrade tree-sitter 0.25 (+ kotlin-ng 1.1.0), bump schema.rs once, and persist errors.end_line spans
  status: completed
  evidence: Verified in accepted candidate tree b7f74313b53972e734f06d1f1b4b198eb50c8440 (ENGINE_SCHEMA_VERSION=23, tree-sitter 0.25 + kotlin-ng 1.1.0, errors.end_line spans persisted)
- subtask_ref: separate-parse-gap-and-minimal-gap-fail-open
  title: Separate syntax.parse_gap from syntax.parse in overview/diagnostics/impact and score, set local/1-hop Poisoned bit, and add minimal closed-world gap-span fail-open
  status: completed
  evidence: Verified in accepted candidate tree b7f74313b53972e734f06d1f1b4b198eb50c8440 (syntax.parse_gap separated from syntax.parse/score across overview/diagnostics/impact, local AnalysisGapIndex/Poisoned bit, closed-world gap-span fail-open)
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:tree-sitter-025-grammar-fidelity-and-parse-gap.deliver
  gate_id: deliver
  worker_id: deliverer-w6
  claim_revision: 1
  contract_revision: 6
  candidate_tree: b7f74313b53972e734f06d1f1b4b198eb50c8440
  committed_oid: b13c94b034d71b6353e741e00fbcb2cc62956134
  accepted_at: 2026-12-31T08:03:11.591Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-GRAMMAR-FIDELITY-025: `Authoritative` parse errors stay `syntax.parse` (`error`); `BestEffort` parse gaps emit `syntax.parse_gap` (`warn`) with `errors.end_line`, set a local/1-hop `Poisoned / AnalysisGap` bit on affected symbols and opaque unexpanded macros (never propagated transitively across callers), appear separately in `overview`/`diagnostics`/`impact`/`edit_pulse`/`docs_lint` and host `src/format/`, exclude cleanly from cleanliness score, and keep closed-world rules fail-open inside gap spans.'
      verified: []
    review_summary: 'feat(acdd-code): upgrade to tree-sitter 0.25, bump schema to v23, and add parse_gap with local AnalysisGapIndex'
```

### task: build-scripts-docs-and-live-corpus-baseline-gate

```yaml
task_ref: build-scripts-docs-and-live-corpus-baseline-gate
target: Update TESTS.md, AGENTS.md, ADR 0016, architecture/reference/languages docs, website, scripts/verify-live-corpus.sh (retiring hardcoded PF-012 milestone default and verifying sibling acdd-code binary), and scripts/live-corpus/manifest.json for the two-binary boundary and tree-sitter 0.25 grammar fidelity policy, and run workspace + live-corpus baseline verification
scope:
- scripts/verify-live-corpus.sh
- scripts/live-corpus/manifest.json
- TESTS.md
- AGENTS.md
- docs/adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md
- docs/architecture/indexing.md
- docs/architecture/modularity.md
- docs/reference/cli-acdd-code.md
- docs/reference/languages.md
- website/
depends_on:
- tree-sitter-025-grammar-fidelity-and-parse-gap
tags:
- default
invariants:
- 'INV-CODE-FOUR-STAGE-PIPELINE: Documentation, verification gates, scripts, and live-corpus manifest reflect the `acdd` + `acdd-code` binary split and `tree-sitter 0.25` `GrammarFidelity` contract with zero stale `acdd-index`/`acdd-lint` references.'
acceptance_criteria:
- 'AC-3: `cargo test --workspace --all-targets --features test-support`, `acdd docs check`, `acdd validate`, `./website/build.sh --check`, and `./scripts/verify-live-corpus.sh` pass across all 7+1 control repositories (`0` hard errors, `0` self-repo warnings, `<= 22` expected Omarchy `BestEffort` `syntax.parse_gap` warnings, `0` partial rules, `0` `/tmp` leaks).'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: reconcile-adr-architecture-and-cli-docs
  title: Update TESTS.md, AGENTS.md (plus verify crates/acdd-code/AGENTS.md matches Optical Crystallography & ADR 0023 Class 3 manifest), ADR 0016, architecture docs, cli-acdd-code.md, languages.md, and website/ for the two-binary split and tree-sitter 0.25 fidelity policy
  status: completed
  evidence: Reconciled TESTS.md, AGENTS.md, ADR 0016, architecture/reference docs, website, and INV-CODE-FOUR-STAGE-PIPELINE declaration on candidate fba9a058d4cd847fe15c6b8d7c3d4f268efa941e.
- subtask_ref: lock-two-binary-live-corpus-baseline
  title: Run workspace tests and ./scripts/verify-live-corpus.sh across all 7+1 control repositories on tree-sitter 0.25 and lock manifest.json baseline
  status: completed
  evidence: Verified workspace tests, docs check, validate, website build, and verify-live-corpus.sh across 7+1 control repos and locked manifest.json baseline on candidate fba9a058d4cd847fe15c6b8d7c3d4f268efa941e.
receipt:
  run_id: CODE-001-standalone--20261228230116-1498065-1
  node_cursor: root:build-scripts-docs-and-live-corpus-baseline-gate.deliver
  gate_id: deliver
  worker_id: deliverer-w7
  claim_revision: 1
  contract_revision: 1
  candidate_tree: fba9a058d4cd847fe15c6b8d7c3d4f268efa941e
  committed_oid: 550177fbb334b8622f3e4e2c0a00abafad569c95
  accepted_at: 2026-12-31T08:40:29.327Z
  need_proofs:
    build-scripts-docs-and-live-corpus-baseline-gate.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 1/200 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=ff923dd87d17197a5e6c87ac3bab45d5607888aa;candidate=fba9a058d4cd847fe15c6b8d7c3d4f268efa941e;max=200;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 192 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''ROADMAP.md'' relates to ''website/templates/index.html'' (5 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''website/pages/next_release.md.in'' relates to ''website/templates/index.html'' (5 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-code/src/languages/programming/typescript/grammar.rs'' relates to ''docs/reference/languages.md'' (4 shared commits/callees)'
        execution_digest_salt: index_generation=f51a1b8708be8fe3e3c99962f5b464cad3403c3174e4ebeccf56182e970ced40;live_files_digest=2501cd6b0e0b99cd618d2fb1d8c6d96aa165e039c82301e8cd3dcb9855f44c32
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CODE-FOUR-STAGE-PIPELINE: Documentation, verification gates, scripts, and live-corpus manifest reflect the `acdd` + `acdd-code` binary split and `tree-sitter 0.25` `GrammarFidelity` contract with zero stale `acdd-index`/`acdd-lint` references.'
      verified: []
    review_summary: 'docs(code-001): reconcile two-binary docs, website, verify-live-corpus.sh, and CODE-001 corpus baseline'
```
