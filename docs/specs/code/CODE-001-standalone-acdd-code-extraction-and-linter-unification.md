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
  - crates/acdd-core/src/ports/
  - crates/acdd-core/src/config/
  - crates/acdd-code/Cargo.toml
  - crates/acdd-code/build.rs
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
  - .github/workflows/ci.yml
  - scripts/check-full-repo.sh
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
  - src/state_bridge/overview.rs
  - src/state_bridge/spec_collection.rs
  - src/state_bridge/specs_digest.rs
  - src/state_bridge/worktree_db.rs
  - src/state_bridge/worktree_scope.rs
  - src/format/
  - tests/
  - scripts/generate_vocabularies.py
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
  - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `crates/acdd-code` unifies AST indexing, linking, storage, and the 110+ rule linter (`crates/acdd-index` and `crates/acdd-lint` retired), folds top-level modules (`lint_config.rs` -> `lint_contract/`, `commitments.rs` -> `store/commitments/`, `interner.rs` -> `models/`, `typed_facts/` -> `semantic/`, `provider/` -> `cli/provider/`) so `crates/acdd-code/src/` stays `<= 15` entries (`wide_directory`), enforces `#![forbid(unsafe_code)]` across lint contract and evaluator modules, and reads specifications exclusively via `acdd_core::spec::frontmatter`.'
  - 'INV-CODE-FOUR-STAGE-PIPELINE: `crates/acdd-code/src/` follows the unidirectional Optical Crystal DAG (`models` -> `semantic` -> `codec` -> `scanner`/`docs`/`languages` -> `ast` -> `linker` -> `pipeline` -> `store` -> `spectrum` -> `reader` -> `cli`), physically separating `store/` (Lattice: SQLite storage, overlays, Merkle sealing, generic `Page<T>`, typed `StoreError` with zero `LAST_EXPIRED_BUDGET` thread-local) from `spectrum/` (`SpectrumView` over `GraphSnapshot` + `Liveness` + `CallableRoles`, clones, cycles, `map.rs`, `ClosedWorldPrecondition`, 110+ rules, `EditPulse`, zero `ACTIVE_LINT_CACHE` thread-local), injecting `SourceProvider`/`SourceExtractor` (`AtomFacts`) so `store/` and `spectrum/` never invoke raw Tree-sitter parsers (`ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM`), and enforcing monotonic zone boundaries in `.acdd/lint/rules-code.yaml`.'
  - 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: When `code-map.sqlite` or `acdd-code` is absent, `acdd read` (`lines`, `raw`, `search`), `DocsDomainProvider` (`paths.*`, `specs.*`, `docs.links`, `docs.specs`, filesystem `docs.invariants`), and `SpecDomainProvider` succeed in-process inside `acdd` with zero `acdd_code` imports.'
  - 'INV-GRAMMAR-FIDELITY-025: All bundled grammars run on `tree-sitter 0.25` (`tree-sitter-kotlin-ng 1.1.0`); `Authoritative` parse errors stay `syntax.parse` (`error`), while `BestEffort` parse gaps emit `syntax.parse_gap` (`warn`) with persisted `errors.end_line` spans, report separately in `overview`/`diagnostics`/`impact`, exclude from cleanliness score, and keep closed-world rules fail-open inside gap spans.'
acceptance_criteria:
  - 'AC-1: GIVEN the workspace after `CORE-001`, WHEN `crates/acdd-index` and `crates/acdd-lint` merge into `crates/acdd-code` (`[lib]` + `[[bin]] acdd-code`, `<= 15` top-level `src/` entries), `.acdd/lint/{rules,zones,rules-v010-migration}.yaml` and `tests/commitment_integrity/` update to `crates/acdd-code/src/{store,spectrum}/**`, `config::loader::policy()` migrates to typed `PersistedAdapterPolicy` (removing `Adapter.{milestones,plans}`), and code-plane + Merkle tests move into `crates/acdd-code/tests/`, THEN every 17-domain Merkle `output_root` across all 7+1 control repositories stays bit-identical on pure relocation prior to the `tree-sitter 0.25` upgrade, and root `acdd` shows zero `acdd-code` or `tree-sitter*` edges in `cargo tree -p acdd`.'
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

- Root `src/` files importing `acdd_index::*` or `acdd_lint::*`: **`40` files -> `0` files** (`cargo tree -p acdd` has zero `acdd-code` or `tree-sitter*` edges across normal and dev dependencies).
- Intermediate crates retired: **`crates/acdd-index` + `crates/acdd-lint` -> 1 unified `crates/acdd-code` crate** (`[lib]` + `[[bin]] acdd-code`, `15/15` top-level `src/` entries).
- Code-plane integration suites relocated from root `tests/` to `crates/acdd-code/tests/`: **`7` code suites + `3` Merkle commitment modules (`cold_sealing`, `parallel_sealing`, `disk_index`)**, proving **bit-identical 17-domain Merkle `output_root` parity** on pure relocation in Wave 0.
- Oversized monoliths split inside `crates/acdd-code`: `spectrum/lint/mod.rs` (`1,067` prod LOC) and `languages/types/mod.rs` (`989` prod LOC `multi_domain`) -> **all resulting modules `<= 650` prod LOC**.
- Grammar runtime & parse diagnostics (`tree-sitter 0.22 -> 0.25`, `tree-sitter-kotlin-ng 1.1.0`): **`106` Omarchy / `30` MemPalace parse errors -> `0` hard CSS/Bash errors** (`<= 22` Omarchy `BestEffort` `syntax.parse_gap` warnings; MemPalace canary preserved).
- Live-edit latency across the subprocess boundary (`--release`): **`acdd lint --live-edit` `p50 <= 25 ms`, `p95 <= 25 ms`**.
- Control-repository baseline across **7 pinned repositories + `contextunity-acdd`**: locked once on `acdd` + `acdd-code` + `tree-sitter 0.25` via green `./scripts/verify-live-corpus.sh`.

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | `crates/acdd-code` depends solely on `acdd-core`; root `acdd` delegates code, graph, and lint operations across closed typed `CodeProviderClient` (`SubprocessCodeProvider`). |
| [ADR 0016](../../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | `acdd-lint` merges into `crates/acdd-code/src/lint_contract/` (absorbing `lint_config.rs`) while retaining `#![forbid(unsafe_code)]` and compile-time `lint` / `lang-*` feature cells. |
| [ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md) | Physically separates `crates/acdd-code/src/store/` (absorbing `commitments.rs`) from `crates/acdd-code/src/spectrum/` alongside `ast/`, `docs/`, `languages/`, `linker/`, `lint_contract/`, `models/` (absorbing `interner.rs`), `pipeline/`, `reader/`, `scanner/`, `semantic/` (absorbing `typed_facts/`), `cli/` (including `cli/provider/`), `lib.rs`, and `main.rs` (`<= 15` top-level entries), enforcing monotonic zone boundaries in `.acdd/lint/rules-code.yaml`. |

## Tasks in this milestone

### task: merge-index-and-lint-into-acdd-code

```yaml
task_ref: merge-index-and-lint-into-acdd-code
target: "Relocate crates/acdd-index and crates/acdd-lint into crates/acdd-code while physically splitting db/ into store/ (absorbing commitments.rs) and spectrum/, folding lint_config.rs -> lint_contract/, interner.rs -> models/, and typed_facts/ -> semantic/ (keeping crates/acdd-code/src/ <= 15 entries), migrating config::loader::policy() -> PersistedAdapterPolicy and deleting Adapter.{milestones,plans}, deleting crate-wide allow(dead_code) plus retired _cache_dir params + check_legacy_tasks_db_collision, updating .acdd/lint/{rules,zones,rules-v010-migration}.yaml, .acdd/workflows/default.yaml, tests/commitment_integrity/, tests/{common,acdd,mcp}/, src/state_bridge/{worktree_db,worktree_scope}.rs, and scripts/generate_vocabularies.py, moving code-plane and Merkle tests into crates/acdd-code/tests/, and proving bit-identical 17-domain Merkle output_root parity"
max_net_loc: 460
contract_revision: 2
depends_on: []
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-core/src/config/
  - crates/acdd-code/Cargo.toml
  - crates/acdd-code/build.rs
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
  - src/state_bridge/overview.rs
  - src/state_bridge/spec_collection.rs
  - src/state_bridge/specs_digest.rs
  - src/state_bridge/worktree_db.rs
  - src/state_bridge/worktree_scope.rs
  - tests/
invariants:
  - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `crates/acdd-code/src/` stays `<= 15` top-level entries, lint contract and evaluator modules enforce `#![forbid(unsafe_code)]`, `.acdd/lint/rules.yaml` updates all `acdd-index`/`acdd-lint` paths (including `ARCH-INDEX-DEPS` adding `exclude_paths: ["crates/acdd-code/src/cli/**"]`, `ARCH-TREE-SITTER-CONFINED`, `ARCH-INDEX-SQLITE-CONFINED`, `ARCH-SCOPED-TEMPDIR-SINGLE-OWNER` -> `store/reader/open.rs`, `ARCH-UNSAFE-CONFINED` -> `crates/acdd-code/src/{languages/markup/proto.rs,store/facade/codemap.rs,store/cache.rs}`, and `PERF-TABLE-SINGLE-WRITER-*`) to `crates/acdd-code/src/{store,spectrum}/**`, all 4 `ENGINE_SCHEMA_VERSION` test callers (`disk_index.rs`, `directory_slice.rs`, `scanner_guard_limits.rs`, `coverage_diagnostics.rs`) relocate into `crates/acdd-code/tests/`, and compile-time `lint`, `lang-*`, and `all-languages` feature cells stay intact.'
acceptance_criteria:
  - 'AC-1: `crates/acdd-code` compiles under default, `--no-default-features --features lang-rust`, and `--all-features`; `crates/acdd-index` and `crates/acdd-lint` are removed; `config::loader::policy()` returns typed `PersistedAdapterPolicy` and `Adapter.{milestones,plans}` are deleted; all relocated suites and `tests/{common,acdd,mcp,commitment_integrity}` compile and pass; `acdd lint --categories all` passes with zero `wide_directory` or stale-path errors; and 17-domain Merkle `output_root` values match bit-for-bit across all 7+1 control repositories.'
status: planned
subtasks:
  - subtask_ref: merge-crates-fold-dirs-and-relocate-tests
    title: "Merge crates/acdd-index and crates/acdd-lint into crates/acdd-code (folding dirs <= 15), move code-plane/Merkle tests, migrate policy()/Adapter.{milestones,plans}, and update workspace imports + scripts/generate_vocabularies.py"
  - subtask_ref: update-rules-fences-and-verify-merkle-parity
    title: "Update .acdd/lint/{allow,rules,zones,rules-v010-migration}.yaml (incl. ARCH-INDEX-DEPS exclude_paths crates/acdd-code/src/cli/**, ARCH-SCOPED-TEMPDIR-SINGLE-OWNER, ARCH-UNSAFE-CONFINED, cli/provider/**), .acdd/workflows/default.yaml, .github/workflows/ci.yml (feature-cells -p acdd-code), scripts/check-full-repo.sh (-p acdd-code), and tests/commitment_integrity/ to crates/acdd-code (relocating db/reader/ -> store/reader/ and all 4 ENGINE_SCHEMA_VERSION tests into crates/acdd-code/tests/) and verify bit-identical 17-domain Merkle output_root parity"
```

### task: split-lint-and-types-monoliths-and-stage-rules

```yaml
task_ref: split-lint-and-types-monoliths-and-stage-rules
target: "Split spectrum/lint/mod.rs (1067 prod LOC) into spectrum/lint/runner/ and fold docs_catalog.rs+docs_lint.rs into spectrum/lint/docs/ (bringing spectrum/lint/ <= 14/15 under wide_directory), split languages/types/mod.rs (989 prod LOC) below 650 prod LOC, route spectrum/ diff/live-edit/preview/test_scope paths through injected SourceProvider/SourceExtractor (AtomFacts) eliminating all 12 raw ast::extract*/find_symbol_byte_ranges calls in spectrum/, replace ACTIVE_LINT_CACHE thread-local and ad-hoc Liveness-bypass SQL with SpectrumView, and lock the acyclic internal zone DAG + frontmatter-only spec rule in .acdd/lint/rules-code.yaml & rules-v010-migration.yaml"
max_net_loc: 420
contract_revision: 3
depends_on:
  - merge-index-and-lint-into-acdd-code
tags:
  - default
scope:
  - crates/acdd-code/src/spectrum/lint/
  - crates/acdd-code/src/languages/types/
  - .acdd/lint/rules-code.yaml
  - .acdd/lint/rules-v010-migration.yaml
invariants:
  - 'INV-CODE-FOUR-STAGE-PIPELINE: `.acdd/lint/rules-code.yaml` enforces the acyclic internal zone DAG (`models -> semantic -> codec -> scanner/docs/languages -> ast -> linker -> pipeline -> store -> spectrum -> reader -> cli`), promotes `ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM`, `ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS`, and `ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE` to `error`, and enforces `acdd_core::spec::frontmatter` as the sole spec parser inside `crates/acdd-code`.'
acceptance_criteria:
  - 'AC-3: `spectrum/lint/mod.rs` and `languages/types/mod.rs` split into cohesive sibling modules each `<= 650` prod LOC, `spectrum/lint/` diff rules and `--live-edit` consume injected `AtomFacts` without invoking Tree-sitter directly, and `acdd-code lint --categories all` plus `acdd-code lint eval` pass with zero reverse-stage or frontmatter violations.'
status: planned
subtasks:
  - subtask_ref: split-spectrum-lint-and-inject-atom-facts
    title: "Decompose spectrum/lint/mod.rs and languages/types/mod.rs below 650 prod LOC and route revision_scopes/edit_pulse/cognitive diff rules through injected AtomFacts"
  - subtask_ref: encode-four-stage-dag-and-frontmatter-rules
    title: "Add 4-stage monotonic zone DAG rules (store/ vs spectrum/), promote ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM to error, and enforce acdd_core::spec::frontmatter in .acdd/lint/rules-code.yaml"
```

### task: code-provider-server-entrypoints-and-spectrum-map

```yaml
task_ref: code-provider-server-entrypoints-and-spectrum-map
target: "Define closed typed CodeRequest/CodeResponse enums + protocol/ENGINE_SCHEMA_VERSION handshake (CODE_PROVIDER_VERSION_SKEW) in crates/acdd-core/src/ports/code_client.rs, implement [[bin]] acdd-code CLI/stdio-oneshot/hook-probe under crates/acdd-code/src/cli/ (matching ARCH-CLAP-SINGLE-OWNER and keeping top-level entries <= 15), emit atomic .acdd/codemap-metrics.json from store/metrics.rs on build/delta publication (keeping pipeline/ <= 15 under wide_directory), add flat CsrGraph in spectrum/csr.rs, and implement Spectrum Architecture Map projections (PageRank, Kosaraju SCCs, complexity/coupling, Blast-Radius, JSON/GraphML export) in spectrum/map.rs"
max_net_loc: 460
contract_revision: 3
depends_on:
  - merge-index-and-lint-into-acdd-code
tags:
  - default
scope:
  - crates/acdd-core/src/ports/mod.rs
  - crates/acdd-core/src/ports/code_client.rs
  - crates/acdd-code/src/lib.rs
  - crates/acdd-code/src/main.rs
  - crates/acdd-code/src/cli/
  - crates/acdd-code/src/spectrum/mod.rs
  - crates/acdd-code/src/spectrum/csr.rs
  - crates/acdd-code/src/spectrum/map.rs
  - crates/acdd-code/src/store/mod.rs
  - crates/acdd-code/src/store/metrics.rs
invariants:
  - 'INV-CODE-UNIFIED-LINTER-FORBID-UNSAFE: `acdd-code` entrypoints under `crates/acdd-code/src/cli/` serve closed typed `CodeRequest`/`CodeResponse` enums (`ARCH-V010-NO-VALUE-IN-CODE-PROVIDER`) over `stdio-oneshot` and `hook-probe` with `CODE_PROVIDER_VERSION_SKEW` checking, emit `.acdd/codemap-metrics.json` atomically (`O_NOFOLLOW`), and compute deterministic `spectrum/map.rs` graph projections over `CsrGraph` with zero `unused_public_api`.'
acceptance_criteria:
  - 'AC-1: `acdd-code` exposes CLI subcommands (including `query export` for JSON/GraphML parity consumed by `UI-001`), `stdio-oneshot`, and `hook-probe` over closed typed `CodeRequest`/`CodeResponse` enums with `CODE_PROVIDER_VERSION_SKEW` checking, atomically writes `.acdd/codemap-metrics.json` on build/delta publication, and `spectrum/map.rs` produces deterministic PageRank, Kosaraju cycle, complexity/coupling, Blast-Radius, and JSON/GraphML export DTOs.'
status: planned
subtasks:
  - subtask_ref: implement-acdd-code-cli-and-stdio-entrypoints
    title: "Define CodeRequest/CodeResponse in acdd-core/src/ports/code_client.rs, wire [[bin]] acdd-code cli/ stdio-oneshot/hook-probe handlers with handshake checks, and emit atomic .acdd/codemap-metrics.json"
  - subtask_ref: add-spectrum-map-and-graphml-projections
    title: "Implement flat CsrGraph in spectrum/csr.rs and Spectrum PageRank, Kosaraju SCC, complexity/coupling, Blast-Radius, and JSON/GraphML export projections in spectrum/map.rs"
```

### task: subprocess-code-provider-and-state-bridges

```yaml
task_ref: subprocess-code-provider-and-state-bridges
target: "Implement SubprocessCodeProvider in root src/state_bridge/code_domain/ and migrate CodeDomainProvider, LintDomainProvider, BudgetSpansProvider, DocsDomainProvider (remaining CodeMapReader/LintConfig/SymbolSelector decoupling), worktree_db/worktree_scope, spec_collection/specs_digest, and src/engine/ onto typed CodeProviderClient with autonomous pure-FS fallback"
max_net_loc: 440
contract_revision: 2
depends_on:
  - code-provider-server-entrypoints-and-spectrum-map
tags:
  - default
scope:
  - src/state_bridge/code_domain/
  - src/state_bridge/lint_domain/
  - src/state_bridge/docs_domain/
  - src/state_bridge/services.rs
  - src/state_bridge/common.rs
  - src/state_bridge/overview.rs
  - src/state_bridge/spec_collection.rs
  - src/state_bridge/specs_digest.rs
  - src/state_bridge/worktree_db.rs
  - src/state_bridge/worktree_scope.rs
  - src/engine/
invariants:
  - 'INV-AUTONOMOUS-TEXT-READ-AND-DOCS: `DocsDomainProvider` (`paths.*`, `specs.*`, `docs.links`, `docs.specs`, filesystem `docs.invariants`) and `SpecDomainProvider` run in-process without `acdd-code` or `code-map.sqlite`, while indexed checks bind `(base_tree_oid, overlay_generation)` into `execution_digest_salt` and import zero `acdd_code` symbols.'
acceptance_criteria:
  - 'AC-2: All state bridges (`code_domain`, `lint_domain`, `docs_domain`, `spec_collection`, `specs_digest`, `worktree_db`, `worktree_scope`, `services`, `common`, `overview`) and `src/engine/` compile with zero `acdd_code` imports, validate the `acdd-code` version handshake, bind `(base_tree_oid, overlay_generation)` into `execution_digest_salt`, and degrade cleanly on missing `acdd-code`.'
status: planned
subtasks:
  - subtask_ref: implement-subprocess-code-provider-and-salt
    title: "Build SubprocessCodeProvider with sibling/PATH discovery, version handshake verification, and execution_digest_salt binding"
  - subtask_ref: migrate-state-bridges-and-engine-to-client
    title: "Migrate CodeDomainProvider, LintDomainProvider, BudgetSpansProvider, DocsDomainProvider, worktree_db/scope, and src/engine/ onto CodeProviderClient"
```

### task: cli-mcp-hooks-delegation-and-zero-treesitter-fence

```yaml
task_ref: cli-mcp-hooks-delegation-and-zero-treesitter-fence
target: "Route all remaining root CLI files (src/cli/{commands/code/,hooks/,dispatch_code.rs,lint.rs,score.rs,paths.rs,docs_check.rs,mod.rs}), all 17 MCP tools (lazy idle-expiring acdd-code child, ErrorCode::AmbiguousSelector from CORE-001), and typed src/format/ rendering + provenance spotlighting through CodeProviderClient, drop acdd-code plus dev-dependencies rusqlite and tree-sitter from root Cargo.toml, promote ARCH-V010-NO-VALUE-IN-CODE-PROVIDER to error, and benchmark cold-CLI --live-edit latency"
max_net_loc: 460
contract_revision: 3
depends_on:
  - split-lint-and-types-monoliths-and-stage-rules
  - subprocess-code-provider-and-state-bridges
tags:
  - default
scope:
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
  - Cargo.toml
  - Cargo.lock
  - .acdd/lint/rules-v010-migration.yaml
  - tests/mcp/
  - tests/acdd/
  - tests/commitment_integrity/
invariants:
  - 'INV-SLIM-ACDD-ZERO-TREESITTER: `cargo tree -p acdd` contains zero `acdd-code`, `tree-sitter*`, `petgraph`, or code-map `rusqlite` dependencies across normal and dev targets.'
acceptance_criteria:
  - 'AC-2: CLI, MCP, hook, and commitment_integrity tests pass across typed `CodeProviderClient` delegation with provenance spotlighting hooks and typed code formatters (`src/format/`), root `Cargo.toml` drops `acdd-code` and `[dev-dependencies]` `tree-sitter`/`rusqlite`, pure-FS `acdd read` and `acdd docs check` succeed when `acdd-code` is absent, and `--release` cold-CLI `acdd lint --live-edit` (`spawn(acdd) -> spawn(acdd-code)`, ad-hoc `codesign`ed on macOS) achieves `p50 <= 25 ms` and `p95 <= 25 ms`.'
status: planned
subtasks:
  - subtask_ref: delegate-cli-hooks-and-format-provenance
    title: "Delegate src/cli/{commands/code/,hooks/,dispatch_code,lint,score,paths,docs_check,mod} onto SubprocessCodeProvider/pure-FS fallback and migrate code formatters in src/format/ off serde_json::Value with provenance spotlighting"
  - subtask_ref: wire-lazy-mcp-child-drop-crate-dep-and-bench
    title: "Manage lazy idle-expiring acdd-code child in acdd mcp, drop acdd-code and dev tree-sitter/rusqlite from root Cargo.toml, update tests/{mcp,acdd,commitment_integrity}, and benchmark --release cold-CLI <= 25 ms --live-edit p50/p95"
```

### task: tree-sitter-025-grammar-fidelity-and-parse-gap

```yaml
task_ref: tree-sitter-025-grammar-fidelity-and-parse-gap
target: "Sole CODE-001 schema-bump owner: promote ENGINE_SCHEMA_VERSION to integer in crates/acdd-core/src/config/constants.rs, upgrade bundled grammars in isolated crates/acdd-code to tree-sitter 0.25 (kotlin-ng 1.1.0), add Authoritative vs BestEffort syntax.parse_gap with errors.end_line spans separated from syntax.parse and score, propagate a local/1-hop Poisoned/AnalysisGap bit (from syntax.parse_gap spans and opaque unexpanded macros, never transitively across callers), and add minimal closed-world gap-span fail-open"
max_net_loc: 420
contract_revision: 2
depends_on:
  - split-lint-and-types-monoliths-and-stage-rules
  - cli-mcp-hooks-delegation-and-zero-treesitter-fence
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-core/src/config/constants.rs
  - crates/acdd-code/Cargo.toml
  - crates/acdd-code/src/languages/mod.rs
  - crates/acdd-code/src/languages/types/
  - crates/acdd-code/src/languages/programming/
  - crates/acdd-code/src/languages/markup/
  - crates/acdd-code/src/store/
  - crates/acdd-code/src/pipeline/delta.rs
  - crates/acdd-code/src/spectrum/lint/syntax/
  - crates/acdd-code/src/spectrum/lint/hygiene/
  - crates/acdd-code/src/spectrum/lint/design_depth/
  - crates/acdd-code/src/spectrum/analyze/
  - crates/acdd-code/tests/
invariants:
  - 'INV-GRAMMAR-FIDELITY-025: `Authoritative` parse errors stay `syntax.parse` (`error`); `BestEffort` parse gaps emit `syntax.parse_gap` (`warn`) with `errors.end_line`, set a local/1-hop `Poisoned / AnalysisGap` bit on affected symbols and opaque unexpanded macros (never propagated transitively across callers), appear separately in `overview`/`diagnostics`/`impact`, exclude cleanly from cleanliness score, and keep closed-world rules fail-open inside gap spans.'
acceptance_criteria:
  - 'AC-3: All default and `--all-features` grammars compile on `tree-sitter 0.25` with integer `ENGINE_SCHEMA_VERSION` while `cargo tree -p acdd` stays free of `tree-sitter*`; broken `Authoritative` syntax remains `error`; Omarchy CSS & Bash hard `parse_errors = 0` (`<= 22` `syntax.parse_gap` files); MemPalace canary survives intact; and `overview`/`diagnostics`/`impact` separate `parse_gap` from `parse_errors`.'
status: planned
subtasks:
  - subtask_ref: upgrade-tree-sitter-025-and-schema-bump
    title: "Promote ENGINE_SCHEMA_VERSION to integer in acdd-core/src/config/constants.rs, upgrade tree-sitter 0.25 (+ kotlin-ng 1.1.0), bump schema.rs once, and persist errors.end_line spans"
  - subtask_ref: separate-parse-gap-and-minimal-gap-fail-open
    title: "Separate syntax.parse_gap from syntax.parse in overview/diagnostics/impact and score, set local/1-hop Poisoned bit, and add minimal closed-world gap-span fail-open"
```

### task: build-scripts-docs-and-live-corpus-baseline-gate

```yaml
task_ref: build-scripts-docs-and-live-corpus-baseline-gate
target: "Update TESTS.md, AGENTS.md, ADR 0016, architecture/reference/languages docs, website, and scripts/live-corpus/manifest.json for the two-binary boundary and tree-sitter 0.25 grammar fidelity policy, and run workspace + live-corpus baseline verification"
max_net_loc: 300
contract_revision: 2
depends_on:
  - tree-sitter-025-grammar-fidelity-and-parse-gap
tags:
  - default
scope:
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
  - 'INV-CODE-FOUR-STAGE-PIPELINE: Documentation, verification gates, and live-corpus manifest reflect the `acdd` + `acdd-code` binary split and `tree-sitter 0.25` `GrammarFidelity` contract with zero stale `acdd-index`/`acdd-lint` references.'
acceptance_criteria:
  - 'AC-3: `cargo test --workspace --all-targets --features test-support`, `acdd docs check`, `acdd validate`, `./website/build.sh --check`, and `./scripts/verify-live-corpus.sh` pass across all 7+1 control repositories (`0` hard errors, `0` self-repo warnings, `<= 22` expected Omarchy `BestEffort` `syntax.parse_gap` warnings, `0` partial rules, `0` `/tmp` leaks).'
status: planned
subtasks:
  - subtask_ref: reconcile-adr-architecture-and-cli-docs
    title: "Update TESTS.md, AGENTS.md, ADR 0016, architecture docs, cli-acdd-code.md, languages.md, and website/ for the two-binary split and tree-sitter 0.25 fidelity policy"
  - subtask_ref: lock-two-binary-live-corpus-baseline
    title: "Run workspace tests and ./scripts/verify-live-corpus.sh across all 7+1 control repositories on tree-sitter 0.25 and lock manifest.json baseline"
```
