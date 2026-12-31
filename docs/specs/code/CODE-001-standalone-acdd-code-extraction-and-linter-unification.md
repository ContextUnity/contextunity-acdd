---
id: CODE-001-standalone-acdd-code-extraction-and-linter-unification
title: "Priority extraction of unified crates/acdd-code ([[bin]] acdd-code) absorbing indexer and linter, zero-Tree-sitter slim acdd, CodeProviderClient seam, and Tree-sitter 0.25 grammar fidelity"
spec: contract
status: planned
track: code
binary: acdd-code
release: "v0.10"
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
---

# CODE-001: Priority extraction of unified `crates/acdd-code` (`[[bin]] acdd-code`) absorbing indexer and linter, zero-Tree-sitter slim `acdd`, `CodeProviderClient` seam, and Tree-sitter `0.25` grammar fidelity

`CODE-001` runs in **Wave 1** directly after `CORE-001` ([ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)) without waiting on `CAS-001` or `STATE-001`. It merges `crates/acdd-index` and `crates/acdd-lint` into `crates/acdd-code` (`[[bin]] acdd-code`), folds top-level modules so `crates/acdd-code/src/` stays `<= 15` entries (`wide_directory`), updates all `.acdd/lint/rules.yaml` and `tests/commitment_integrity/` paths, enforces a closed typed `CodeProviderClient` boundary turning `acdd` into an instant-startup control-plane binary with zero Tree-sitter dependencies, and upgrades the isolated `acdd-code` grammar runtime to `tree-sitter 0.25` (`tree-sitter-kotlin-ng 1.1.0`) with integer `ENGINE_SCHEMA_VERSION` and `GrammarFidelity`.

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
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | `crates/acdd-code` depends solely on `acdd-core`; root `acdd` delegates code, graph, and lint operations across closed typed `CodeProviderClient` (`SubprocessCodeProvider`). |
| [ADR 0016](../../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | `acdd-lint` merges into pure Stage-0 leaf `crates/acdd-code/src/lint_contract/` (`#![forbid(unsafe_code)]`, zero SQLite/Tree-sitter); Cargo `feature = "lint"` is retired inside standalone `acdd-code` (eliminating 175 `#[cfg]` seams and `lint_config.rs` stub) while compile-time `lang-*` / `all-languages` feature cells stay intact. |
| [ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md) | Enforces the strictly acyclic Optical Crystallography DAG (`models -> semantic -> lint_contract -> syntax_primitives -> language_contracts -> ast_helpers -> profiles_and_discovery(languages,docs,scanner) -> ast_engine -> linker -> store -> (pipeline || spectrum) -> reader -> cli`) across `15/15` top-level entries: `store/` (Lattice) confines 100% of `rusqlite` behind `LatticeView` (`SqliteLattice` + `InMemoryLattice`); `spectrum/` (Spectrum) holds zero SQLite/Tree-sitter/thread-locals; `reader/` (Spectrometer & Assay Bench) hosts `reader/codemap/`, `governance`, `diagnostics`, `shields`, `edit_pulse/`, and `eval.rs` above both `store/` and `spectrum/` with zero upward cycles. |

## Tasks in this milestone

### task: merge-index-and-lint-into-acdd-code

```yaml
task_ref: merge-index-and-lint-into-acdd-code
target: "Relocate crates/acdd-index and crates/acdd-lint into crates/acdd-code while physically splitting db/ into store/ (Lattice: absorbing commitments.rs and SymbolClassification::sql_code() out of acdd-core/src/response.rs, keeping store-level overlay handles in store/facade/overlay.rs + store/reader/{open,inspect}.rs + store/symbols/ with zero store -> reader, store -> spectrum, or store -> pipeline edges), spectrum/ (Spectrum: traversal/ including relocated test_discovery.rs, analyze/, lint/), and reader/ (Spectrometer & Assay Bench: placing CodeMapReader and its facade impls batch_facade/context_facade/hook_facts/read_facade/deferred_tx/overlay openers under reader/codemap/, hoisting overview and lint-zone search enrichment out of store/ into reader/, plus governance.rs, diagnostics.rs, shields.rs, edit_pulse/, eval.rs so reader/ stays <= 11/15), folding interner.rs -> models/ and typed_facts/ -> semantic/ (keeping crates/acdd-code/src/ <= 13/15 in Wave 0, reserving 2 slots for main.rs + cli/ in Wave 3), authoring crates/acdd-code/AGENTS.md with the full Optical Crystallography submodule ownership map and deleting retired crates/acdd-{index,lint}/AGENTS.md, retiring Cargo feature = \"lint\" inside standalone crates/acdd-code (deleting 175 #[cfg(feature = \"lint\")] gates, lint_config.rs stand-in, duplicated constants, and crate-wide allow(dead_code) while keeping lang-*/all-languages feature cells), scoping build.rs ACDD_LANGUAGE_PROFILE_DIGEST strictly to languages/ + ast/ + vocabularies/ + build*.rs and emitting workspace-relative paths in build_manifests.rs (with build_vocabularies.rs relocated alongside), unifying docs/ heading slugging (dropping duplicate 325-LOC Unicode table and raw std::fs::metadata in docs/links.rs), deleting legacy adapter.milestones from scanner/walk.rs (ARCH-V010-CORE-NO-LEGACY-CONFIG-OR-IDS), migrating config::loader::policy() and read_policy_from_value() -> derived typed PersistedAdapterSnapshot (retiring raw Value/Mapping codec under ARCH-V010-CORE-NO-VALUE-ADAPTER-CODEC), landing central SchemaVersionRegistry (crates/acdd-core/src/config/versions.rs) and composite ConfigEpoch (crates/acdd-core/src/config/epoch.rs) in crates/acdd-core/src/config/, injecting WorkspaceConfig into store/source.rs (breaking store/source.rs -> pipeline/mod.rs and ARCH-V010-NO-NESTED-LOAD-ADAPTER) and loading .acdd/frameworks via Adapter.frameworks_dirs + ConfinedDir in languages/dependency_registry/collect.rs (ARCH-V010-NO-HARDCODED-ACDD-DOTDIR), deleting Adapter.{milestones,plans} + retired _cache_dir params + check_legacy_tasks_db_collision, updating .acdd/lint/{allow,rules,zones,rules-v010-migration}.yaml, .acdd/workflows/default.yaml, .github/workflows/ci.yml, scripts/{check-full-repo.sh,generate_vocabularies.py,test-macos-ssh.sh}, tests/commitment_integrity/, tests/{common,acdd,mcp}/, and host imports, moving code-plane and Merkle tests into crates/acdd-code/tests/, and proving bit-identical 17-domain Merkle output_root parity"
max_net_loc: 460
contract_revision: 4
depends_on: []
tags:
  - default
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
invariants:
  - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `crates/acdd-code/src/` stays `<= 13/15` top-level entries in Wave 0 (`15/15` after Wave 3; `reader/` `<= 11/15`), `store/` carries zero upward imports to `reader/`, `spectrum/`, or `pipeline/`, `lint_contract/` and `spectrum/lint/` enforce `#![forbid(unsafe_code)]`, Cargo `feature = "lint"` is retired inside standalone `acdd-code` (deleting 175 `#[cfg]` gates, `lint_config.rs` stub, and crate-wide `allow(dead_code)` while keeping `lang-*` and `all-languages` feature cells intact), `crates/acdd-code/AGENTS.md` publishes the submodule ownership map while retired `acdd-{index,lint}/AGENTS.md` are deleted, `.acdd/lint/rules.yaml` updates all `acdd-index`/`acdd-lint` paths (including `ARCH-INDEX-DEPS` adding `exclude_paths: ["crates/acdd-code/src/cli/**"]`, `ARCH-TREE-SITTER-CONFINED`, `ARCH-INDEX-SQLITE-CONFINED`, `ARCH-SCOPED-TEMPDIR-SINGLE-OWNER` -> `store/reader/open.rs`, `ARCH-UNSAFE-CONFINED` -> `crates/acdd-code/src/{languages/markup/proto.rs,reader/codemap/**,store/cache.rs}`, and `PERF-TABLE-SINGLE-WRITER-*`), and all 4 `ENGINE_SCHEMA_VERSION` test callers (`disk_index.rs`, `directory_slice.rs`, `scanner_guard_limits.rs`, `coverage_diagnostics.rs`) relocate into `crates/acdd-code/tests/`.'
acceptance_criteria:
  - 'AC-1: `crates/acdd-code` compiles under default, `--no-default-features --features lang-rust`, and `--all-features` with zero `#[cfg(feature = "lint")]` gates and zero `store -> reader/spectrum/pipeline` edges; `crates/acdd-index` and `crates/acdd-lint` are removed; `config::loader::policy()` returns typed `PersistedAdapterSnapshot` and `Adapter.{milestones,plans}` are deleted; `scripts/test-macos-ssh.sh` targets `acdd-code`; all relocated suites and `tests/{common,acdd,mcp,commitment_integrity}` compile and pass; `acdd lint --categories all` passes with zero `wide_directory`, cycle, or stale-path errors; and 17-domain Merkle `output_root` values match bit-for-bit across all 7+1 control repositories.'
status: planned
subtasks:
  - subtask_ref: merge-crates-fold-dirs-and-relocate-tests
    title: "Merge crates/acdd-index and crates/acdd-lint into crates/acdd-code (reader/codemap/, zero store upward edges, <= 13/15 top-level entries, build_{manifests,vocabularies}.rs, crates/acdd-code/AGENTS.md), move code-plane/Merkle tests, migrate policy() -> PersistedAdapterSnapshot / Adapter.{milestones,plans}, and update workspace imports + scripts/{generate_vocabularies.py,test-macos-ssh.sh}"
  - subtask_ref: update-rules-fences-and-verify-merkle-parity
    title: "Update .acdd/lint/{allow,rules,zones,rules-v010-migration}.yaml (incl. ARCH-INDEX-DEPS exclude_paths crates/acdd-code/src/cli/**, ARCH-SCOPED-TEMPDIR-SINGLE-OWNER, ARCH-UNSAFE-CONFINED -> reader/codemap/**, cli/provider/**), .acdd/workflows/default.yaml, .github/workflows/ci.yml (feature-cells -p acdd-code), scripts/check-full-repo.sh (-p acdd-code), and tests/commitment_integrity/ to crates/acdd-code and verify bit-identical 17-domain Merkle output_root parity"
```

### task: introduce-lattice-view-and-decouple-spectrum

```yaml
task_ref: introduce-lattice-view-and-decouple-spectrum
target: "Slice 1 of LatticeView decoupling: add crates/acdd-code/src/store/lattice/{mod.rs,view.rs,sqlite.rs} (LatticeView trait + SqliteLattice with <= 900 IN-clause chunking + impl LatticeView for rusqlite::Connection, deferring InMemoryLattice to decouple-lint-analyze-and-in-memory-assay); migrate 100% of crates/acdd-code/src/spectrum/traversal/ (17 files) + spectrum/analyze/file_domains.rs onto &dyn LatticeView (0 rusqlite imports in spectrum/traversal/** and analyze/file_domains.rs); fold crates/acdd-code/src/ast/visitor/special_case.rs (-373 LOC) into single-pass models/facts.rs Atom extraction (deleting hidden on-demand tree_sitter::Parser::new()); retire store/paging.rs (ACTIVE_BUDGETS/LAST_EXPIRED_BUDGET) and store/symbols/preview.rs (LINE_FTS -> OnceLock<Mutex<Option<Connection>>>) thread_local! blocks; wrap sqlite3_trace_v2 in reader/codemap/facade.rs in a panic-safe RAII TraceGuard Drop with explicit // SAFETY: comment; precompile globs via CompiledGlobSet in lint_contract/selector.rs and reader/governance.rs; and promote ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE from warn to error in .acdd/lint/rules-v010-migration.yaml"
max_net_loc: 460
contract_revision: 1
depends_on:
  - merge-index-and-lint-into-acdd-code
tags:
  - default
scope:
  - crates/acdd-code/src/models/
  - crates/acdd-code/src/ast/visitor/
  - crates/acdd-code/src/store/
  - crates/acdd-code/src/spectrum/
  - crates/acdd-code/src/reader/
  - crates/acdd-code/src/lint_contract/selector.rs
  - .acdd/lint/rules-v010-migration.yaml
invariants:
  - 'INV-CODE-FOUR-STAGE-PIPELINE: `store/lattice/` exposes `LatticeView` + `SqliteLattice` (`<= 900` IN-clause chunking) + `impl LatticeView for rusqlite::Connection`; `spectrum/traversal/**` and `spectrum/analyze/file_domains.rs` carry zero `rusqlite` imports; `store/paging.rs` and `store/symbols/preview.rs` carry zero `thread_local!` blocks; `ast/visitor/special_case.rs` is folded into single-pass `models/facts.rs` Atom extraction; `sqlite3_trace_v2` unwinds via RAII `Drop`; and `ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE` is promoted to `error` at `0` violations.'
acceptance_criteria:
  - 'AC-3: `spectrum/traversal/**` and `spectrum/analyze/file_domains.rs` compile and pass over `&dyn LatticeView` with `0` `rusqlite` imports; `store/paging.rs` and `store/symbols/preview.rs` pass with `0` `thread_local!` blocks (preserving `LINE_FTS` diacritic parity); `sqlite3_trace_v2` unwinds safely via RAII `Drop`; `> 900`-node IN-clause queries batch without SQLite variable-limit failures; `ast/visitor/special_case.rs` is deleted and folded into `models/facts.rs`; `lint_contract/selector.rs` and `reader/governance.rs` use `CompiledGlobSet`; and `ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE` enforces `error` at `0` violations.'
status: planned
subtasks:
  - subtask_ref: introduce-lattice-view-and-retire-store-thread-locals
    title: "Add store::lattice::{mod.rs,view.rs,sqlite.rs} (LatticeView + SqliteLattice with <=900-var IN chunking + impl for rusqlite::Connection), retire store/paging.rs and store/symbols/preview.rs thread_local! blocks, and wrap sqlite3_trace_v2 in RAII TraceGuard"
  - subtask_ref: decouple-traversal-fold-special-case-and-promote-dead-code-rule
    title: "Migrate spectrum/traversal/ and spectrum/analyze/file_domains.rs onto &dyn LatticeView, fold ast/visitor/special_case.rs into models/facts.rs, precompile globs in selector.rs and governance.rs, and promote ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE to error"
```

### task: decouple-lint-analyze-and-in-memory-assay

```yaml
task_ref: decouple-lint-analyze-and-in-memory-assay
target: "Slice 2a of LatticeView decoupling (per #4031, delivered; W1c/W1d split out for remaining analyze/traversal/lint residue and InMemoryLattice): split store/lattice/sqlite.rs (877 prod LOC) along domain seams into store/lattice/sqlite/{mod.rs,traversal.rs,lint.rs,types.rs} below 1000 LOC, extend LatticeView with typed lint read methods + pinned worker-lane snapshot handles (zero SQL string tunneling, #4005 Ruling 3), migrate primary spectrum/lint/ queries off rusqlite onto LatticeView/LintLattice (remaining 33 rusqlite lines, 6 raw-parser hits, and catalog/rules.rs:542-546 SymbolSelector::new per node visit carried over to W1c per #4038/#4040), retire ACTIVE_LINT_CACHE thread-local (spectrum/lint/mod.rs -> SpectrumContext), retire open_raw_confined_readonly in spectrum/lint/registry.rs via pinned LatticeView handle, type IndexedNode.{kind: NodeKind, language: LanguageId} and IndexedFile.language (LINT-NO-RAW-NODE-STRINGS), precompile globs in lint/{types/scope,catalog/rules}.rs (CODE-NO-AD-HOC-GLOB-MATCHES), add delta_linked_worktree_overlay auto-fallback on manifests_changed || adapter_changed in crates/acdd-code/src/pipeline/delta.rs (updating crates/acdd-code/tests/incremental/linked_overlay_parity.rs while keeping linked_worktree_overlay_parity_and_policy_drift_matrix stable), and promote ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS, ARCH-V010-LINT-NO-RAW-DB-OPEN, ARCH-V010-CODE-NO-AD-HOC-GLOB-MATCHES, and ARCH-V010-LINT-NO-RAW-NODE-STRINGS from warn to error in .acdd/lint/rules-v010-migration.yaml"
max_net_loc: 460
contract_revision: 2
depends_on:
  - introduce-lattice-view-and-decouple-spectrum
tags:
  - default
scope:
  - crates/acdd-code/src/store/
  - crates/acdd-code/src/spectrum/
  - crates/acdd-code/src/reader/
  - crates/acdd-code/src/pipeline/delta.rs
  - crates/acdd-code/tests/incremental/linked_overlay_parity.rs
  - .acdd/lint/rules-v010-migration.yaml
invariants:
  - 'INV-CODE-FOUR-STAGE-PIPELINE: `store/lattice/sqlite/` is domain-split below 1000 prod LOC with typed lint reads and pinned snapshots (zero SQL tunneling); `ACTIVE_LINT_CACHE`, `open_raw_confined_readonly` in `spectrum/lint/registry.rs`, raw `IndexedNode` strings, and ad-hoc globs are retired; `delta_linked_worktree_overlay` auto-falls back to a local standalone cold build on `manifests_changed || adapter_changed`; and `ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS`, `ARCH-V010-LINT-NO-RAW-DB-OPEN`, `ARCH-V010-CODE-NO-AD-HOC-GLOB-MATCHES`, and `ARCH-V010-LINT-NO-RAW-NODE-STRINGS` enforce `error` at `0` violations.'
acceptance_criteria:
  - 'AC-3: `spectrum/lint/` runs primary lint evaluation over typed `LatticeView` with `0` violations on the 4 promoted error-severity `ARCH-V010-*` rules (`CODE-NO-THREAD-LOCAL-SIDECHANNELS`, `LINT-NO-RAW-DB-OPEN`, `CODE-NO-AD-HOC-GLOB-MATCHES`, `LINT-NO-RAW-NODE-STRINGS`); `delta_linked_worktree_overlay` clears the overlay bundle (including `.verified.json` sidecar) and rebuilds locally via `cold::build_with_selection_and_guard` on `manifests_changed || adapter_changed` instead of failing with `OVERLAY_POLICY_DRIFT` (covered by test).'
status: planned
subtasks:
  - subtask_ref: add-in-memory-lattice-and-migrate-assay
    title: "Split store/lattice/sqlite.rs into domain modules and extend LatticeView/SqliteLattice with typed lint reads and pinned snapshots (InMemoryLattice + assay migration deferred to W1d per #4031)"
  - subtask_ref: decouple-lint-analyze-delta-fallback-and-promote-rules
    title: "Migrate primary spectrum/lint/ reads off rusqlite/thread-local/raw db open/raw strings, add delta_linked_worktree_overlay auto-fallback in pipeline/delta.rs, and promote 4 ARCH-V010 rules to error (analyze/traversal + lint residue deferred to W1c per #4031/#4038)"
```

### task: decouple-analyze-and-traversal-off-sqlite

```yaml
task_ref: decouple-analyze-and-traversal-off-sqlite
target: "Slice 2b of LatticeView decoupling (per #4031, #4038, #4040, and #4044): add crates/acdd-code/src/store/lattice/sqlite/analyze.rs (+ typed analyze read methods on LatticeView/AnalyzeLattice, zero SQL string tunneling, plus OwnedSqliteLattice read-only opener for dual worktree_diff.rs:298,467 overlay+primary opens and LatticeView::with_budget replacing paging::QueryBudget::inherit_or at spectrum/lint/mod.rs:121); migrate spectrum/traversal/mod.rs:24,51 (query_with_path_options, deferred from W1 in #4005 Ruling 2) and 100% of spectrum/analyze/ (11 files, 139 ARCH-V010-SPECTRUM-NO-SQLITE warnings, incl. worktree_diff.rs and score/collect.rs onto evaluate_lint(&dyn LatticeView)); clear the deferred spectrum/lint/ residue from #4038 (119 ARCH-V010-SPECTRUM-NO-SQLITE warnings and 6 ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM hits across hygiene/production_paths.rs:255,430,482, hygiene/revision_scopes.rs:239, syntax/cognitive.rs:45, syntax/file_lines.rs:53) plus the remaining 3 parser hits (spectrum/traversal/duplicates/baseline.rs:156, store/symbols/preview.rs:487, store/test_scope.rs:42) via a canonical SourceExtractor trait + concrete AstSourceExtractor adapter owned in crates/acdd-code/src/ast/ (injected from reader/ where needed; keeping store::test_scope::source_test_spans source-compatible for external caller src/state_bridge/code_domain/budget_facts.rs:54); hoist SymbolSelector::new preparation out of the per-node loop in spectrum/lint/catalog/rules.rs:542-546 (#4040 R3-F5); and promote ARCH-V010-SPECTRUM-NO-SQLITE (260 -> 0: 119 lint + 139 analyze + 2 traversal) and ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM (9 -> 0) from warn to error in .acdd/lint/rules-v010-migration.yaml"
max_net_loc: 420
contract_revision: 2
depends_on:
  - decouple-lint-analyze-and-in-memory-assay
tags:
  - default
scope:
  - crates/acdd-code/src/ast/
  - crates/acdd-code/src/store/
  - crates/acdd-code/src/reader/
  - crates/acdd-code/src/spectrum/lint/
  - crates/acdd-code/src/spectrum/analyze/
  - crates/acdd-code/src/spectrum/traversal/
  - .acdd/lint/rules-v010-migration.yaml
invariants:
  - 'INV-CODE-FOUR-STAGE-PIPELINE: `spectrum/` carries zero `rusqlite` imports and zero raw AST extractor calls across `spectrum/lint/`, `spectrum/analyze/`, and `spectrum/traversal/`; `SourceExtractor` + `AstSourceExtractor` live in `crates/acdd-code/src/ast/` (zero raw extractors in `store/` or `spectrum/`); `store/lattice/sqlite/analyze.rs` serves typed analyze reads and `OwnedSqliteLattice` with zero SQL string tunneling; and `ARCH-V010-SPECTRUM-NO-SQLITE` (`260 -> 0`) plus `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM` (`9 -> 0`) enforce `error`.'
acceptance_criteria:
  - 'AC-3: `spectrum/analyze/**` (139), `spectrum/lint/**` (119), and `spectrum/traversal/mod.rs` (2) compile and pass over `&dyn LatticeView` / `OwnedSqliteLattice` with `0` `ARCH-V010-SPECTRUM-NO-SQLITE` violations; all 9 `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM` hits clear via `crates/acdd-code/src/ast/` `SourceExtractor` (preserving `store::test_scope::source_test_spans` for `src/state_bridge/code_domain/budget_facts.rs:54`); `spectrum/lint/catalog/rules.rs:542-546` prepares `SymbolSelector` outside per-node visits; and both rules enforce `error` in `.acdd/lint/rules-v010-migration.yaml`.'
status: planned
subtasks:
  - subtask_ref: add-analyze-lattice-and-decouple-analyze-traversal
    title: "Add store/lattice/sqlite/analyze.rs (AnalyzeLattice + OwnedSqliteLattice + LatticeView::with_budget) and migrate query_with_path_options plus 100% of spectrum/analyze/ off rusqlite and open_raw_confined_readonly"
  - subtask_ref: clear-lint-residue-and-promote-spectrum-rules
    title: "Add SourceExtractor + AstSourceExtractor in ast/, clear all 9 raw-parser hits (keeping budget_facts.rs:54 compatible) and 119 lint SPECTRUM-NO-SQLITE warnings, prepare SymbolSelector outside per-node visits in catalog/rules.rs, and promote SPECTRUM-NO-SQLITE and NO-RAW-PARSER-IN-SPECTRUM to error"
```

### task: add-in-memory-lattice-and-migrate-assay

```yaml
task_ref: add-in-memory-lattice-and-migrate-assay
target: "Slice 2c of LatticeView decoupling (per #4031 and #4044): add pure-Rust crates/acdd-code/src/store/lattice/memory.rs (InMemoryLattice, zero SQLite, zero SQL execution) implementing the LatticeView/LintLattice surface; add canonical WorkspaceSourcePort (confined read_dir + symlink_metadata) to crates/acdd-code/src/store/source.rs; migrate reader/eval.rs (deleting populate_eval_db, -216 LOC) and reader/edit_pulse/ (deleting :memory: SQLite and with_text_only_neighbor_annotations, injecting WorkspaceSourcePort for edit_pulse/rules.rs:109,123 while keeping evaluate_edit_pulse callers source-compatible); migrate spectrum/lint/arch/perf_io.rs tests off populate_eval_db and add an InMemoryLattice vs SqliteLattice parity matrix; and promote ARCH-V010-LINT-NO-DIRECT-FS from warn to error at 0 violations in .acdd/lint/rules-v010-migration.yaml (completing 100% of INV-CODE-FOUR-STAGE-PIPELINE storage-vs-spectroscopy separation)"
max_net_loc: 460
contract_revision: 2
depends_on:
  - decouple-analyze-and-traversal-off-sqlite
tags:
  - default
scope:
  - crates/acdd-code/src/store/lattice/
  - crates/acdd-code/src/store/source.rs
  - crates/acdd-code/src/reader/eval.rs
  - crates/acdd-code/src/reader/edit_pulse/
  - crates/acdd-code/src/spectrum/lint/arch/perf_io.rs
  - .acdd/lint/rules-v010-migration.yaml
invariants:
  - 'INV-CODE-FOUR-STAGE-PIPELINE: `reader/eval.rs` and `reader/edit_pulse/` execute over pure-Rust `InMemoryLattice` with zero `:memory:` SQLite, zero `populate_eval_db`, zero `with_text_only_neighbor_annotations`, and zero direct `std::fs` calls (routed through canonical `WorkspaceSourcePort` in `crates/acdd-code/src/store/source.rs`); `ARCH-V010-LINT-NO-DIRECT-FS` enforces `error` at `0` violations.'
acceptance_criteria:
  - 'AC-3: `store/lattice/memory.rs` provides pure-Rust `InMemoryLattice` with parity against `SqliteLattice`; `store/source.rs` owns `WorkspaceSourcePort` (confined `read_dir` + `symlink_metadata`); `reader/eval.rs`, `reader/edit_pulse/`, and `spectrum/lint/arch/perf_io.rs` pass with `populate_eval_db` and `:memory:` SQLite deleted and `evaluate_edit_pulse` callers untouched; and `ARCH-V010-LINT-NO-DIRECT-FS` enforces `error` at `0` violations.'
status: planned
subtasks:
  - subtask_ref: add-in-memory-lattice-and-migrate-assay
    title: "Add pure-Rust store/lattice/memory.rs (InMemoryLattice), add WorkspaceSourcePort in store/source.rs, and migrate reader/eval.rs and reader/edit_pulse/ off :memory: SQLite, populate_eval_db, and direct fs"
  - subtask_ref: migrate-perf-io-tests-and-promote-direct-fs-rule
    title: "Migrate spectrum/lint/arch/perf_io.rs tests off populate_eval_db, add InMemoryLattice vs SqliteLattice parity matrix, and promote ARCH-V010-LINT-NO-DIRECT-FS to error"
```

### task: split-lint-and-types-monoliths-and-stage-rules

```yaml
task_ref: split-lint-and-types-monoliths-and-stage-rules
target: "Split spectrum/lint/mod.rs (873 prod / 1,185 total LOC) into spectrum/lint/runner/ and fold docs_catalog.rs+docs_lint.rs into spectrum/lint/docs/ (bringing spectrum/lint/ <= 12/15), split languages/types/mod.rs (989 prod LOC) into cohesive submodules all <= 650 prod LOC, eliminate every reverse-stage and cyclic dependency inside Stages 0-2 (relocating ReferenceLinker/TypeLinker/ValueFlowLinker/profile_owners wiring from languages/profile/, languages/import_context.rs, and languages/markup/html/linker.rs into linker/; decoupling ast/scope_analysis.rs onto Box<dyn ScopeVisitor> constructed by languages/programming/{python,rust,typescript}/mod.rs and profile/language_profile.rs; moving languages/types/mod.rs:851 -> ast/relations.rs and languages/programming/rust/patterns.rs -> ast/visitor/value_position.rs helpers onto their canonical acyclic sub-stage owners; injecting language lookup into docs/), add explicit // SAFETY: comment on languages/markup/proto.rs:14 (closing AUD-001-02), harden lint_contract/ (key RuleSettings by BuiltinRuleId, remove legacy 'warning' alias, replace 5 serde_json::json! sites in settings/common.rs with typed EffectiveSettingValue, add #[serde(deny_unknown_fields)] on LintReport/SkippedRule/LintViolation/FileEntry/AttributeRoles, accept optional version: 1 failing closed on unknown version via SchemaVersionRegistry), reconcile crates/acdd-code/AGENTS.md with split submodule paths and sub-stage zones, and encode the strictly acyclic Optical Crystallography zone DAG + acdd_core::spec::frontmatter-only spec rule in .acdd/lint/zones.yaml and .acdd/lint/rules-code.yaml"
max_net_loc: 460
contract_revision: 7
depends_on:
  - add-in-memory-lattice-and-migrate-assay
tags:
  - default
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
invariants:
  - 'INV-CODE-FOUR-STAGE-PIPELINE: `.acdd/lint/zones.yaml` and `.acdd/lint/rules-code.yaml` define and enforce the strictly acyclic Optical Crystallography stage/sub-stage DAG (`code_models -> code_semantic -> code_lint_contract -> code_syntax_primitives -> code_language_contracts -> code_ast_helpers -> code_profiles_and_discovery -> code_ast_engine -> code_linker -> code_store -> (code_pipeline || code_spectrum) -> code_reader -> code_cli`) with `0` violations, zero `languages -> linker` or `languages <-> ast` cycles, `acdd_core::spec::frontmatter` as the sole spec parser inside `crates/acdd-code`, and all split modules `<= 650` prod LOC.'
acceptance_criteria:
  - 'AC-3: `spectrum/lint/mod.rs` and `languages/types/mod.rs` split into cohesive sibling modules each `<= 650` prod LOC (`spectrum/lint/ <= 12/15`); `languages/markup/proto.rs:14` carries an explicit `// SAFETY:` comment; `lint_contract/` keys `RuleSettings` by `BuiltinRuleId`, retires raw `json!` and legacy `warning` alias, enforces `#[serde(deny_unknown_fields)]`, and validates optional `version: 1` fail-closed; and `acdd lint --categories all` plus `acdd lint eval` pass with `0` cycle, reverse-stage, or frontmatter violations.'
status: planned
subtasks:
  - subtask_ref: split-monoliths-and-break-stage-cycles
    title: "Split spectrum/lint/mod.rs and languages/types/mod.rs <= 650 prod LOC, break languages<->ast / languages->linker / docs->languages cycles across their acyclic sub-stages, add proto.rs // SAFETY:, and harden lint_contract/"
  - subtask_ref: encode-crystallography-dag-and-frontmatter-rules
    title: "Define acyclic Optical Crystallography zones in .acdd/lint/zones.yaml, enforce stage DAG + acdd_core::spec::frontmatter-only spec rules in .acdd/lint/rules-code.yaml at 0 violations, and reconcile crates/acdd-code/AGENTS.md"
```

### task: code-provider-protocol-cli-and-metrics

```yaml
task_ref: code-provider-protocol-cli-and-metrics
target: "Move AnalyzeMode into crates/acdd-core/src/contracts/facts.rs (re-exporting in crates/acdd-code/src/spectrum/analyze/mod.rs so acdd-core ports, acdd-code, and root host share one SSOT without layer inversion), define closed typed CodeRequest/CodeResponse enums (#[serde(deny_unknown_fields)]) + protocol/integer-compatible ENGINE_SCHEMA_VERSION handshake (CODE_PROVIDER_VERSION_SKEW) + bounded single-line NDJSON framing capped by MAX_CODE_RPC_FRAME_BYTES in crates/acdd-core/src/ports/code_client.rs (and flip mod capabilities; -> pub mod capabilities; in crates/acdd-core/src/ports/mod.rs for Wave 2 STATE-002 disjointness), add clap and [[bin]] acdd-code to crates/acdd-code/Cargo.toml, implement [[bin]] acdd-code CLI/stdio-oneshot/hook-probe under crates/acdd-code/src/{main.rs,cli/} (matching ARCH-CLAP-SINGLE-OWNER, returning std::process::ExitCode with zero std::process::exit(), and keeping top-level entries == 15/15; Class 3 BinaryManifestBundle describe-manifest publication wires in Wave 4 GW-003 + Wave 5 CODE-005), and wire atomic O_NOFOLLOW schema_version: 1 #[serde(deny_unknown_fields)] .acdd/codemap-metrics.json emission from store/metrics.rs directly into cold build and delta publication (pipeline/{cold.rs,delta_persist.rs} and store/writer/mod.rs)"
max_net_loc: 460
contract_revision: 1
depends_on:
  - split-lint-and-types-monoliths-and-stage-rules
tags:
  - default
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
invariants:
  - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `acdd-code` entrypoints under `crates/acdd-code/src/cli/` serve closed typed `CodeRequest`/`CodeResponse` enums (sharing `acdd_core::contracts::facts::AnalyzeMode` with zero `serde_json::Value` RPC bags) over `stdio-oneshot` and `hook-probe` with `CODE_PROVIDER_VERSION_SKEW` checking, return `std::process::ExitCode` with zero `std::process::exit()`, keep `crates/acdd-code/src/` at `15/15` entries, and emit `.acdd/codemap-metrics.json` atomically (`O_NOFOLLOW`) from cold build and delta publication with zero `unused_public_api`.'
acceptance_criteria:
  - 'AC-1: `acdd_core::contracts::facts::AnalyzeMode` is the single canonical owner; `acdd-code` compiles as `[[bin]] acdd-code` exposing CLI subcommands, `stdio-oneshot`, and `hook-probe` over closed typed `CodeRequest`/`CodeResponse` enums with bounded `MAX_CODE_RPC_FRAME_BYTES` framing and `CODE_PROVIDER_VERSION_SKEW` checking; and cold/delta builds atomically emit `schema_version = 1` `.acdd/codemap-metrics.json` while refusing symlinks.'
status: planned
subtasks:
  - subtask_ref: define-code-client-port-and-analyze-mode
    title: "Move AnalyzeMode into acdd-core/src/contracts/facts.rs, expose ports::capabilities, and define closed typed CodeRequest/CodeResponse/CodeHandshake + bounded NDJSON framing in acdd-core/src/ports/code_client.rs"
  - subtask_ref: implement-acdd-code-cli-and-metrics-publish
    title: "Add clap + [[bin]] acdd-code to crates/acdd-code/Cargo.toml, implement cli/ stdio-oneshot and hook-probe handlers, and wire atomic O_NOFOLLOW .acdd/codemap-metrics.json emission into cold/delta publication"
```

### task: spectrum-csr-graph-and-architecture-map

```yaml
task_ref: spectrum-csr-graph-and-architecture-map
target: "Add flat Compressed Sparse Row graph (CsrGraph) projected from LatticeView in crates/acdd-code/src/spectrum/csr.rs, implement Spectrum Architecture Map projections (deterministic PageRank, Kosaraju SCCs, complexity/coupling, Blast-Radius, and JSON/GraphML export DTOs) in crates/acdd-code/src/spectrum/map.rs (superseding UX-007-map-projection), and expose the acdd-code query export (JSON/GraphML) CLI subcommand via reader/codemap/ and cli/ with zero unused_public_api"
max_net_loc: 420
contract_revision: 1
depends_on:
  - code-provider-protocol-cli-and-metrics
tags:
  - default
scope:
  - crates/acdd-code/src/spectrum/mod.rs
  - crates/acdd-code/src/spectrum/csr.rs
  - crates/acdd-code/src/spectrum/map.rs
  - crates/acdd-code/src/reader/codemap/
  - crates/acdd-code/src/cli/
  - crates/acdd-code/tests/
invariants:
  - 'INV-CODE-FOUR-STAGE-PIPELINE: `spectrum/csr.rs` and `spectrum/map.rs` operate strictly over `&dyn LatticeView` with zero `rusqlite`, zero `petgraph` leaks outside `spectrum/`, strictly deterministic node/SCC/PageRank/GraphML output ordering, and live production callers via `acdd-code query export` (zero `unused_public_api`).'
acceptance_criteria:
  - 'AC-3: `spectrum/csr.rs` constructs a flat deterministic `CsrGraph` over `LatticeView`; `spectrum/map.rs` produces byte-deterministic PageRank, Kosaraju SCC, complexity/coupling, Blast-Radius, and XML-escaped JSON/GraphML export DTOs across empty, disconnected, and cyclic graphs; and `acdd-code query export` exposes JSON/GraphML output consumed by `UI-001`.'
status: planned
subtasks:
  - subtask_ref: build-csr-graph-and-spectrum-map
    title: "Implement flat CsrGraph in spectrum/csr.rs and deterministic PageRank, Kosaraju SCC, complexity/coupling, Blast-Radius, and JSON/GraphML projections in spectrum/map.rs"
  - subtask_ref: wire-query-export-cli-and-contract-tests
    title: "Wire query export JSON/GraphML through reader/codemap/ and acdd-code cli/ and verify determinism and edge cases over InMemoryLattice"
```

### task: subprocess-code-provider-and-state-bridges

```yaml
task_ref: subprocess-code-provider-and-state-bridges
target: "Implement SubprocessCodeProvider in src/state_bridge/code_domain/provider.rs and migrate CodeDomainProvider, LintDomainProvider, BudgetSpansProvider, DocsDomainProvider (remaining CodeMapReader/LintConfig/SymbolSelector decoupling, aligning docs_domain::run_links_check with cli/docs_check.rs doc_catalog_errors without re-reading acdd.yaml), worktree_db/worktree_scope, spec_collection (replacing duplicate parse_frontmatter_metadata with acdd_core::spec::frontmatter::split_frontmatter)/specs_digest, overview.rs (replacing 62 raw json! domain-lens/check DTOs across src/state_bridge/* with typed Serialize structs), and src/engine/ (retiring all 31 raw json! sites in guide.rs/init.rs into typed GuideTopicResp/InitResp DTOs, fixing guide.rs 17-vs-18 tool & query->pattern drift, and updating init.rs template to docs/specs + state_store + .acdd/cas/ + .acdd/hooks.yaml with typed AcddError) onto typed CodeProviderClient with autonomous pure-FS fallback, while retaining strictly the 6 thin transitional host-internal adapter signatures in services.rs, worktree_db.rs, overview.rs, code_domain/{command,score_baseline}.rs, and engine/guide.rs invoked by unmigrated Task 5 CLI/MCP callers until Task 5 retires them atomically"
max_net_loc: 440
contract_revision: 3
depends_on:
  - code-provider-protocol-cli-and-metrics
tags:
  - default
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
invariants:
  - 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: `DocsDomainProvider` (`paths.*`, `specs.*`, `docs.links`, `docs.specs`, filesystem `docs.invariants`) and `SpecDomainProvider` run in-process without `acdd-code` or `code-map.sqlite`, while all `DomainProvider` indexed checks bind `(base_tree_oid, overlay_generation)` into `execution_digest_salt` and route 100% of business logic through `SubprocessCodeProvider` (`CodeProviderClient`), leaving only the 6 thin transitional CLI/MCP compile-bridge signatures for Task 5 deletion.'
acceptance_criteria:
  - 'AC-2: `SubprocessCodeProvider` (`src/state_bridge/code_domain/provider.rs`) validates the `acdd-code` handshake (`CODE_PROVIDER_VERSION_SKEW`) and binds `(base_tree_oid, overlay_generation)` into `execution_digest_salt`; all `DomainProvider` implementations (`code_domain`, `lint_domain`, `docs_domain`), `spec_collection`, `specs_digest`, `worktree_scope`, `common`, typed `overview` DTOs, and `src/engine/{guide,init}.rs` (retiring all 62+31 raw `json!` sites) execute over `CodeProviderClient` or autonomous pure-FS fallback and degrade cleanly on missing `acdd-code`, while untouched `src/cli/*` and `src/mcp/*` remain compile-clean until Task 5 deletes the 6 thin transitional adapters.'
status: planned
subtasks:
  - subtask_ref: implement-subprocess-code-provider-and-salt
    title: "Build SubprocessCodeProvider in src/state_bridge/code_domain/provider.rs with sibling/PATH discovery, version handshake verification, and execution_digest_salt binding"
  - subtask_ref: migrate-state-bridges-and-engine-to-client
    title: "Migrate CodeDomainProvider, LintDomainProvider, BudgetSpansProvider, DocsDomainProvider, spec_collection/specs_digest, worktree_db/scope, overview, and src/engine/ onto CodeProviderClient and typed Serialize DTOs"
```

### task: code-provider-stdio-serve-and-core-rpcs

```yaml
task_ref: code-provider-stdio-serve-and-core-rpcs
target: "Fix the W2 ensure_profile_linker_dispatch() delta panic permanently at the entry of crates/acdd-code/src/linker/model/contracts.rs::resolution_digest and crates/acdd-code/src/pipeline/delta.rs::delta_with_test_hooks with a fresh-process delta regression test (#4107); expose public OverlayMeta (base_tree_oid, overlay_generation, worktree_path, schema_version, manifest_digest) and its confined read-only accessor in crates/acdd-code/src/store/facade/overlay.rs; add persistent multi-request NDJSON server mode (acdd-code stdio-serve) bounded per frame by MAX_CODE_RPC_FRAME_BYTES for lazy idle-expiring MCP child management; and expand closed typed CodeRequest/CodeResponse enums in crates/acdd-core/src/ports/code_client (zero serde_json::Value RPC bags, zero raw-JSON string smuggling) + crates/acdd-code/src/cli/provider/ covering core read, search, ast_grep, get_doc, full lint (report + ratchets + rules/allow), edit_pulse, pre_edit_shields, overlay_meta, and delta operations over existing CodeMapReader/pipeline/reader/spectrum owners (validate_lint_config and budget_spans remain solely in W4d)"
max_net_loc: 500
contract_revision: 1
depends_on:
  - spectrum-csr-graph-and-architecture-map
  - subprocess-code-provider-and-state-bridges
tags:
  - default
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
invariants:
  - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` carries closed typed wire DTOs (zero `serde_json::Value` RPC bags) for core read/search/docs/lint/edit_pulse/shields/overlay_meta/delta operations over `acdd-code stdio-oneshot` and persistent `acdd-code stdio-serve`, `store/facade/overlay.rs` exposes typed `OverlayMeta`, and fresh-process `delta` initializes `ensure_profile_linker_dispatch()` without panicking.'
acceptance_criteria:
  - 'AC-2: Fresh-process delta refresh passes without `ensure_profile_linker_dispatch()` panic; `OverlayMeta` (`base_tree_oid`, `overlay_generation`) is publicly readable; `acdd-code stdio-serve` serves multiple typed NDJSON `CodeRequest` frames until EOF; and all core read/search/ast_grep/get_doc/lint/edit_pulse/shields/overlay_meta/delta typed RPC variants pass round-trip parity tests with zero `serde_json::Value` on the RPC boundary.'
status: planned
subtasks:
  - subtask_ref: fix-delta-dispatch-and-overlay-meta
    title: "Call ensure_profile_linker_dispatch() in resolution_digest and delta_with_test_hooks with fresh-process regression test, and expose public OverlayMeta in store/facade/overlay.rs"
  - subtask_ref: add-stdio-serve-and-core-rpcs
    title: "Add persistent acdd-code stdio-serve loop and closed typed CodeRequest/CodeResponse contracts and handlers for read, search, ast_grep, get_doc, lint, edit_pulse, pre_edit_shields, overlay_meta, and delta"
```

### task: code-provider-graph-and-analyze-rpcs

```yaml
task_ref: code-provider-graph-and-analyze-rpcs
target: "Expand closed typed CodeRequest/CodeResponse enums in crates/acdd-core/src/ports/code_client (zero serde_json::Value RPC bags, zero raw-JSON string smuggling) + crates/acdd-code/src/cli/provider/ covering graph queries (sql, untested, implementations, slice, unwired, duplicates, dead_tails, tests, prove_removal, syntax), inspect, explain, impact, export_map, full overview, all 10 AnalyzeMode per-mode typed payloads, score, and typed AmbiguousSelector candidates over existing CodeMapReader/spectrum owners"
max_net_loc: 500
contract_revision: 1
depends_on:
  - code-provider-stdio-serve-and-core-rpcs
tags:
  - default
scope:
  - crates/acdd-core/src/ports/code_client.rs
  - crates/acdd-core/src/ports/code_client/
  - crates/acdd-code/src/cli/
  - crates/acdd-code/tests/core/
invariants:
  - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeRequest`/`CodeResponse` in `crates/acdd-core/src/ports/code_client` carries closed typed wire DTOs (zero `serde_json::Value` RPC bags) for all graph query, inspect/explain/impact, export_map, full overview, all 10 `AnalyzeMode` payloads, score, and typed `AmbiguousSelector` candidates over `acdd-code stdio-oneshot` and `stdio-serve`.'
acceptance_criteria:
  - 'AC-2: All graph query, inspect, explain, impact, export_map, full overview, all 10 `AnalyzeMode` per-mode payloads, score, and `AmbiguousSelector` typed RPC variants pass round-trip parity tests against canonical `CodeMapReader` outputs on a shared index generation with zero `serde_json::Value` on the RPC boundary.'
status: planned
subtasks:
  - subtask_ref: add-graph-query-and-export-rpcs
    title: "Add closed typed CodeRequest/CodeResponse DTOs and handlers for graph queries, inspect, explain, impact, export_map, full overview, and AmbiguousSelector candidates"
  - subtask_ref: add-all-analyze-modes-and-score-rpcs
    title: "Add closed typed per-mode AnalyzeMode (all 10 modes) and score RPC DTOs, server handlers, and canonical parity tests"
```

### task: migrate-remaining-state-bridges-off-acdd-code

```yaml
task_ref: migrate-remaining-state-bridges-off-acdd-code
target: "Reuse existing Serialize/Deserialize acdd_core::ports::{DomainCheckReq, DomainCheckOutcome, FreshnessObservation} (adding #[derive(JsonSchema)] in crates/acdd-core/src/ports/domain.rs) directly on CodeRequest/CodeResponse and define closed typed wire DTOs in crates/acdd-core/src/ports/code_client for ValidateLintConfig (zero Vec<Value>), BudgetFacts (BudgetFactsReq/BudgetTestFacts wire DTOs), and ContextLens params (converting DomainContextReq.params at the host DomainProvider edge so code_client and cli/provider/** carry zero serde_json::Value); atomically move acdd_code-coupled domain-check and lens evaluators (seam, signature_scope, claims, budget_facts, review_signals, lint_domain, docs_domain/{invariants,ranking}) from the 18 disjoint src/state_bridge/ files into crates/acdd-code/src/cli/provider/ (single commit = zero cross-crate duplicates); fix #4104 item 3 (tests/acdd/spec_schemas/memory.rs:707 zeta-edge-linked ranking) at its root cause in crates/acdd-code/src/spectrum/traversal/change_impact.rs::collect_symbol_seed_rows (row[\"node_hash\"].as_i64() instead of alphabetical BTreeMap o.values().next()); switch the 18 src/state_bridge/ files onto SubprocessCodeProvider with real (base_tree_oid, overlay_generation) execution_digest_salt binding and autonomous pure-FS fallback (12 files drop 100% of acdd_code imports immediately, while strictly 6 thin zero-business-logic compiler-pinned signatures remain for untouched W5 callers until W5 deletes them atomically); and lift #[cfg(any(test, feature = \"test-support\"))] on SubprocessCodeProvider"
max_net_loc: 480
contract_revision: 6
depends_on:
  - code-provider-graph-and-analyze-rpcs
tags:
  - default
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
invariants:
  - 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: Strictly 12 of the 18 migrated `src/state_bridge/` files carry zero `acdd_code` imports while strictly 6 thin zero-business-logic compile stubs (`code_domain/common.rs::CodeDomainProvider.lint`, `worktree_scope.rs::index_generation`, `lint_domain/categories.rs::GatedCategories`, `lint_domain/check.rs::write_lint_allow_file`, `lint_domain/common.rs::LintDomainProvider::with_code_db`, `docs_domain/mod.rs::DocsDomainProvider::with_code_db`) remain compiler-pinned for untouched W5 callers (`score_baseline.rs`/`command.rs`/`services.rs`/`overview.rs`) until W5 deletes them atomically; all indexed domain checks/lenses bind live `(base_tree_oid, overlay_generation)` into `execution_digest_salt` and route over live `SubprocessCodeProvider` via closed typed wire DTOs with full `JsonSchema` parity (zero `serde_json::Value` in `code_client` or `cli/provider/**`); and pure-FS `DocsDomainProvider` checks/lenses remain autonomous when `acdd-code` is absent.'
acceptance_criteria:
  - 'AC-2: `SubprocessCodeProvider` compiles unconditionally (no `#[cfg(any(test, feature = "test-support"))]` gate) with live production callers across `CodeDomainProvider`, `LintDomainProvider`, `BudgetSpansProvider`, and `DocsDomainProvider`; exact `12-zero-imports + 6-compiler-pinned-stubs` boundary holds across the 18 scoped `src/state_bridge/` files (zero business logic reading `ArchitectureConfig` inside the `with_code_db` constructor stubs); closed typed wire DTOs in `code_client` + `#[derive(JsonSchema)]` on `DomainCheckReq`/`DomainCheckOutcome`/`FreshnessObservation` cover `ValidateLintConfig`, `BudgetFacts`, and `ContextLens` params with zero `serde_json::Value` in `code_client`/`cli/provider/**` (`DomainContextReq.params` converted at the host `DomainProvider` edge); `(base_tree_oid, overlay_generation)` from `OverlayMeta` binds into `execution_digest_salt`; `#4104` item 3 (`zeta-edge-linked` memory ranking via `change_impact.rs::collect_symbol_seed_rows` `row["node_hash"].as_i64()`) is fixed at its production owner; and untouched CLI/MCP callers stay compile-clean via the 6 thin transitional bridges + 6 stubs pending Task 5.'
status: planned
subtasks:
  - subtask_ref: move-domain-evaluators-into-code-provider
    title: "Add #[derive(JsonSchema)] to DomainCheckReq/DomainCheckOutcome/FreshnessObservation, add closed typed RunDomainCheck/ObserveFreshness/ValidateLintConfig/BudgetFacts/ContextLens RPCs (zero Value), move acdd_code check/lens evaluators atomically into crates/acdd-code/src/cli/provider/, and fix #4104 item 3 in change_impact.rs"
  - subtask_ref: switch-18-state-bridge-files-to-subprocess
    title: "Switch the 18 disjoint src/state_bridge/ files onto SubprocessCodeProvider (12 zero-imports + 6 compiler-pinned stubs) with live (base_tree_oid, overlay_generation) salt binding, autonomous pure-FS fallback, and unconditional SubprocessCodeProvider visibility"
```

### task: cli-mcp-hooks-delegation-and-zero-treesitter-fence

```yaml
task_ref: cli-mcp-hooks-delegation-and-zero-treesitter-fence
target: "Route all remaining root CLI files (src/cli/{commands/code.rs,commands/code/,hooks/,dispatch_code.rs,lint.rs,score.rs,paths.rs,docs_check.rs,mod.rs}, typing DocsCheckReport with schema_version: 1 + #[serde(deny_unknown_fields)] in docs_check.rs and retiring raw json! while ensuring --format json emits a single JSON ErrorEnvelope without duplicate stdout+stderr error noise), all 17 MCP tools (lazy idle-expiring acdd-code stdio-serve child, ErrorCode::AmbiguousSelector from CORE-001, consuming acdd_core::contracts::facts::AnalyzeMode in src/mcp/tools/inputs/mod.rs so ARCH-V010-HOST-NO-INDEX-COUPLING reaches 0, and deduplicating the 90-LOC federated search between dispatch_code.rs and mcp/tools/code_tools/search.rs), and typed src/format/ rendering + provenance spotlighting through CodeProviderClient; lift #[cfg(any(test, feature = \"test-support\"))] on WorkspaceServices::code_provider (#4102) and retire the 31 static-help json! literals in src/engine/guide.rs (#4102); atomically delete all 6 transitional acdd_code adapter wrappers in src/state_bridge/{mod.rs,services.rs,worktree_db.rs,overview.rs,code_domain/command.rs,code_domain/score_baseline.rs} and src/engine/guide.rs plus the 6 residual W4d compiler-pinned stubs (code_domain/common.rs, worktree_scope.rs, lint_domain/categories.rs, lint_domain/check.rs, lint_domain/common.rs, docs_domain/mod.rs admitted at W5 rebind after W4d delivers); relocate remaining code-plane tests (tests/query_context/ + code-only tests/core/) into crates/acdd-code/tests/, resolve #4104 items 1-2 (analyze_score_matrix.rs:123 BuiltinRuleId, LintSeverity 'warning' test) + verify #4104 item 3 (memory.rs:707 fixed in W4d) + resolve inherited #4049 query_context failures (linked_workspaces overlay drift & symbol_context budget message); drop acdd-code plus dev-dependencies rusqlite and tree-sitter from root Cargo.toml; narrow ARCH-V010-NO-VALUE-IN-CODE-PROVIDER from.paths in .acdd/lint/rules-v010-migration.yaml strictly to the CodeProviderClient RPC boundary (fixing stale literal paths: crates/acdd-core/src/ports/code_client.rs -> crates/acdd-core/src/ports/code_client/** at line 359 and crates/acdd-code/src/spectrum/lint/docs_catalog.rs -> crates/acdd-code/src/spectrum/lint/docs/** at line 1687, alongside crates/acdd-code/src/cli/provider/** and src/state_bridge/code_domain/provider.rs) and promote both it and ARCH-V010-HOST-NO-INDEX-COUPLING to error at 0 violations; and benchmark cold-CLI --live-edit latency"
max_net_loc: 460
contract_revision: 10
depends_on:
  - migrate-remaining-state-bridges-off-acdd-code
tags:
  - default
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
invariants:
  - 'INV-SLIM-ACDD-ZERO-TREESITTER: `cargo tree -p acdd` contains zero `acdd-code`, `tree-sitter*`, `petgraph`, or code-map `rusqlite` dependencies across normal and dev targets; root `src/` carries zero `acdd_code` imports (`ARCH-V010-HOST-NO-INDEX-COUPLING` = 0); and narrowed `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER` is promoted to `error` at `0` violations.'
acceptance_criteria:
  - 'AC-2: CLI, MCP, hook, and commitment_integrity tests pass across typed `CodeProviderClient` delegation with provenance spotlighting hooks and typed code formatters (`src/format/`); all 6 transitional state_bridge/engine bridge adapters plus the 6 residual W4d compiler-pinned stubs (`code_domain/common.rs`, `worktree_scope.rs`, `lint_domain/categories.rs`, `lint_domain/check.rs`, `lint_domain/common.rs`, `docs_domain/mod.rs`, admitted at W5 rebind) are deleted; remaining `tests/query_context/` and code-only `tests/core/` tests relocate into `crates/acdd-code/tests/` (resolving `#4104` items 1–2, verifying `#4104` item 3 fixed in W4d, and resolving inherited `#4049` `linked_workspaces`/`symbol_context` failures); root `Cargo.toml` drops `acdd-code` and `[dev-dependencies]` `tree-sitter`/`rusqlite`; pure-FS `acdd read` and `acdd docs check` succeed when `acdd-code` is absent; and `--release` cold-CLI `acdd lint --live-edit` (`spawn(acdd) -> spawn(acdd-code)`, ad-hoc `codesign`ed on macOS) achieves `p50 <= 25 ms` and `p95 <= 25 ms`.'
status: planned
subtasks:
  - subtask_ref: delegate-cli-hooks-and-format-provenance
    title: "Delegate src/cli/{commands/code/,hooks/,dispatch_code,lint,score,paths,docs_check,mod} onto SubprocessCodeProvider/pure-FS fallback, deduplicate federated search, migrate code formatters in src/format/ off serde_json::Value with provenance spotlighting, and retire the 6 transitional state_bridge/engine bridge adapters"
  - subtask_ref: wire-lazy-mcp-child-drop-crate-dep-and-bench
    title: "Manage lazy idle-expiring acdd-code child in acdd mcp, drop acdd-code and dev tree-sitter/rusqlite from root Cargo.toml, narrow and promote ARCH-V010-NO-VALUE-IN-CODE-PROVIDER to error, update tests/{mcp,acdd,commitment_integrity}, and benchmark --release cold-CLI <= 25 ms --live-edit p50/p95"
```

### task: type-codemap-reader-and-retire-raw-shims

```yaml
task_ref: type-codemap-reader-and-retire-raw-shims
target: "Now that W5 has detached root src/ from acdd-code, eliminate the transitional Value -> Raw* -> *View double-translation layer inside acdd-code: migrate CodeMapReader (reader/), pipeline/ (build/delta), spectrum/{analyze,traversal,lint}/, and store/{reader,symbols}/ producers off untyped serde_json::Value onto direct closed typed acdd_core::ports::code_client::*View returns (matching analyze_score -> Scorecard), delete ALL transitional Raw* structs and serde_json::Value decoders in crates/acdd-code/src/cli/provider/{handlers,graph_handlers,nav_handlers,analyze_handlers,lint_handlers,search_handlers,codec}.rs, extend ARCH-V010-NO-VALUE-IN-CODE-PROVIDER in .acdd/lint/rules-v010-migration.yaml to cover these typed producer modules, and update relocated crates/acdd-code/tests/ assertions so W6 (tree-sitter 0.25 parse_gap) and CODE-002..006 operate directly on typed structs with zero shadow JSON envelopes"
max_net_loc: 300
contract_revision: 1
depends_on:
  - cli-mcp-hooks-delegation-and-zero-treesitter-fence
tags:
  - default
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
invariants:
  - 'INV-SLIM-ACDD-ZERO-TREESITTER: `CodeMapReader` (`reader/`), `pipeline/`, `spectrum/{analyze,traversal,lint}/`, and `store/{reader,symbols}/` return closed typed `acdd_core::ports::code_client::*View` structs directly (zero `serde_json::Value` envelopes on the `cli/provider/` seam), and all transitional `Raw*` decoder structs in `crates/acdd-code/src/cli/provider/` are deleted.'
acceptance_criteria:
  - 'AC-2: `CodeMapReader` (`analyze_with_mode`, `query_with_path_options`, `inspect`, `explain`, `impact`, `overview`, `read`, `search`, `ast_grep`, `get_doc`), `pipeline/` (`build`/`delta`), and `spectrum/lint/` return closed typed `acdd_core::ports::code_client::*View` DTOs directly; transitional `Raw*` structs and `serde_json::Value` decoders in `crates/acdd-code/src/cli/provider/` are deleted (net LOC negative or <= 300); `ARCH-V010-NO-VALUE-IN-CODE-PROVIDER` covers the migrated producer paths at `error`; and all `crates/acdd-code/tests/` suites plus `acdd lint --categories all --severity error` pass with 0 errors and 0 duplicates.'
status: planned
subtasks:
  - subtask_ref: type-analyze-and-graph-producers
    title: "Migrate CodeMapReader (reader/), pipeline/, spectrum/{analyze,traversal,lint}/, and store/{reader,symbols}/ off serde_json::Value onto direct closed typed acdd_core::ports::code_client::*View returns"
  - subtask_ref: retire-provider-raw-shims-and-update-tests
    title: "Delete transitional Raw* structs and Value decoders in crates/acdd-code/src/cli/provider/, extend ARCH-V010-NO-VALUE-IN-CODE-PROVIDER in .acdd/lint/rules-v010-migration.yaml, update relocated crates/acdd-code/tests/, and verify 0 lint/duplicate errors"
```

### task: tree-sitter-025-grammar-fidelity-and-parse-gap

```yaml
task_ref: tree-sitter-025-grammar-fidelity-and-parse-gap
target: "Sole CODE-001 schema-bump owner: promote ENGINE_SCHEMA_VERSION to integer in crates/acdd-core/src/config/constants.rs (and reconcile CodeHandshake/wire DTOs across code_client.rs, acdd-code cli/, state_bridge/{code_domain,overview}, and src/format/), upgrade bundled grammars in isolated crates/acdd-code to tree-sitter 0.25 (tree-sitter-kotlin-ng 1.1.0 + vendor/proto + build.rs + ast/visitor/value_position.rs + languages/{routes/bindings.rs,manifests/toml_manifest.rs}), add Authoritative vs BestEffort syntax.parse_gap with persisted errors.end_line spans (models/types.rs, ast/visitor/, pipeline/{delta,shared,cold_extraction}, store/) separated from syntax.parse and score across overview/diagnostics/impact/edit_pulse/docs_lint (reader/{codemap/,diagnostics.rs,edit_pulse/}, spectrum/{lint/{syntax,hygiene,design_depth,docs},analyze,traversal/impact.rs}), propagate a local/1-hop Poisoned/AnalysisGap bit (from syntax.parse_gap spans and opaque unexpanded macros, never transitively across callers), and add minimal closed-world gap-span fail-open"
max_net_loc: 480
contract_revision: 3
depends_on:
  - type-codemap-reader-and-retire-raw-shims
tags:
  - default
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
invariants:
  - 'INV-GRAMMAR-FIDELITY-025: `Authoritative` parse errors stay `syntax.parse` (`error`); `BestEffort` parse gaps emit `syntax.parse_gap` (`warn`) with `errors.end_line`, set a local/1-hop `Poisoned / AnalysisGap` bit on affected symbols and opaque unexpanded macros (never propagated transitively across callers), appear separately in `overview`/`diagnostics`/`impact`/`edit_pulse`/`docs_lint` and host `src/format/`, exclude cleanly from cleanliness score, and keep closed-world rules fail-open inside gap spans.'
acceptance_criteria:
  - 'AC-3: All default and `--all-features` grammars compile on `tree-sitter 0.25` with integer `ENGINE_SCHEMA_VERSION` while `cargo tree -p acdd` stays free of `tree-sitter*`; broken `Authoritative` syntax remains `error`; Omarchy CSS & Bash hard `parse_errors = 0` (`<= 22` `syntax.parse_gap` files); MemPalace canary survives intact; and `overview`/`diagnostics`/`impact`/`edit_pulse` plus host wire DTOs and formatters separate `parse_gap` from `parse_errors`.'
status: planned
subtasks:
  - subtask_ref: upgrade-tree-sitter-025-and-schema-bump
    title: "Promote ENGINE_SCHEMA_VERSION to integer across acdd-core/code_client/acdd-code, upgrade tree-sitter 0.25 (+ kotlin-ng 1.1.0, vendor/proto, ast/visitor, languages/**), bump schema.rs once, and persist errors.end_line spans"
  - subtask_ref: separate-parse-gap-and-minimal-gap-fail-open
    title: "Separate syntax.parse_gap from syntax.parse across reader/{codemap,diagnostics,edit_pulse}, spectrum/{lint,analyze,traversal/impact}, cli/, state_bridge, and src/format/, set local/1-hop Poisoned bit, and add minimal closed-world gap-span fail-open"
```

### task: build-scripts-docs-and-live-corpus-baseline-gate

```yaml
task_ref: build-scripts-docs-and-live-corpus-baseline-gate
target: "Update TESTS.md, AGENTS.md, ADR 0016, architecture/reference/languages docs, website, scripts/verify-live-corpus.sh (retiring hardcoded PF-012 milestone default and verifying sibling acdd-code binary), and scripts/live-corpus/manifest.json for the two-binary boundary and tree-sitter 0.25 grammar fidelity policy, and run workspace + live-corpus baseline verification"
max_net_loc: 300
contract_revision: 3
depends_on:
  - tree-sitter-025-grammar-fidelity-and-parse-gap
tags:
  - default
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
invariants:
  - 'INV-CODE-FOUR-STAGE-PIPELINE: Documentation, verification gates, scripts, and live-corpus manifest reflect the `acdd` + `acdd-code` binary split and `tree-sitter 0.25` `GrammarFidelity` contract with zero stale `acdd-index`/`acdd-lint` references.'
acceptance_criteria:
  - 'AC-3: `cargo test --workspace --all-targets --features test-support`, `acdd docs check`, `acdd validate`, `./website/build.sh --check`, and `./scripts/verify-live-corpus.sh` pass across all 7+1 control repositories (`0` hard errors, `0` self-repo warnings, `<= 22` expected Omarchy `BestEffort` `syntax.parse_gap` warnings, `0` partial rules, `0` `/tmp` leaks).'
status: planned
subtasks:
  - subtask_ref: reconcile-adr-architecture-and-cli-docs
    title: "Update TESTS.md, AGENTS.md (plus verify crates/acdd-code/AGENTS.md matches Optical Crystallography & ADR 0023 Class 3 manifest), ADR 0016, architecture docs, cli-acdd-code.md, languages.md, and website/ for the two-binary split and tree-sitter 0.25 fidelity policy"
  - subtask_ref: lock-two-binary-live-corpus-baseline
    title: "Update scripts/verify-live-corpus.sh for CODE-001 two-binary verification, run workspace tests and ./scripts/verify-live-corpus.sh across all 7+1 control repositories on tree-sitter 0.25, and lock manifest.json baseline"
```
