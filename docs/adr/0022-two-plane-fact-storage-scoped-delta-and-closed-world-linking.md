---
title: "ADR 0022: Two-Plane Fact Storage (ValenceShell / CoreBody), Scoped Symbol-Diff Delta, Unified Bond Linker, and Closed-World Lint Preconditions"
doc_type: adr
status: accepted
---

# ADR 0022: Two-Plane Fact Storage (`ValenceShell` / `CoreBody`), Scoped Symbol-Diff Delta, Unified `Bond` Linker, and Closed-World Lint Preconditions

## Status

Accepted for `crates/acdd-code` (`CODE-001..CODE-005`). Extends and refines [ADR 0008](0008-merkle-commitments-and-compressed-fact-storage.md), [ADR 0009](0009-incremental-delta-and-transitive-relinking.md), [ADR 0010](0010-static-value-flow-and-receiver-resolution.md), [ADR 0011](0011-language-linkers-and-framework-manifests.md), [ADR 0016](0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md), and [ADR 0017](0017-call-site-facts-from-profile-declared-syntax.md).

## Context

Empirical profiling and live-corpus audits across `contextunity-acdd`, seven pinned multi-language control repositories (`omarchy`, `mempalace`, `contextunity`, `contextunity-erp`, `contextunity-ext-commerce`, `grid-view-spec`, `traverse-pim`), and the `75,287`-file Linux kernel (`1.50 GiB`) exposed six systemic flaws in how facts are stored and linked:

1. **Line-coupled file-level `resolution_digest` + untyped `Node.details` JSON**: `Node.id` (`{prefix}:{path}:{line}:{name}`) embeds source line numbers, and `Contracts::resolution_digest` hashes a file-level `BTreeSet` over `(&node.id, ..., details)` via `serde_json::to_writer` after manually deleting eight hardcoded body keys. Inserting one comment line shifts `node.line`, mutates `node.id` for every symbol below it, and marks the whole file as a cross-file resolution change.
2. **Token-bag `shared_owners` delta explosion (`89.7%` repo fan-out)**: `TypedFacts::collect_reference_keys` splits every expression and type string on `['.', ':', '/']` and persists every alphanumeric token (`"str"`, `"new"`, `"unwrap"`, `"0"`, `"1"`, `"path"`, `"crate"`, `"self"`) in `shared_owners` (`363,215` rows for `1,683` files). Combined with dumping all top-level names of any changed file into `load_shared_owners_for_names`, fail-open `module_exposes_provider_contract`, and workspace-wide `macro_projection_workspaces` Rust hydration, editing 70 files invalidates `89.2–89.7%` of the repository (`24.4 s` overlay SQL rebuilds).
3. **Secondary AST subtree walks & Python-only `SymbolCatalog` packing**: Recursive `ValuePositionSyntax` `node.walk()` cursors regressed cold builds by `+36.6%` while emitting heap `Reference` structs for plain local variables, and `SymbolCatalog` restricted Zstd occurrence packing to `LanguageId::Python` (keeping `receiver_hint.is_some()` uncompressed in RAM) alongside unbounded `journal_mode=MEMORY` candidate SQLite staging — exhausting `30+ GiB` RAM on kernel-scale builds.
4. **Split file-identity and import-resolution owners**: `languages::for_path` misses `#!` shebang scripts (`0%` coverage on `792` Omarchy scripts) and is re-called in 39 downstream sites instead of reading persisted `files.language`; Python non-package `sys.path[0]` sibling imports are accepted by `arch.unresolved_import` yet marked `External(MissingIndexedImport)` by the linker, creating false `phantom_tested` dead code; Bash `source` drops `$` paths (`11,803` false `no_lexical_candidate` calls in Omarchy); and C `<linux/...>` headers lack workspace include-root resolution and lazy wildcard lookup.
5. **Builtin/stdlib receiver method-name collisions & missing linkage edges**: Untyped Python builtin literals/constructors and stdlib factories lack propagated `TypeOrigin::External` provenance on locals and `self.<attr>`, causing any workspace `.get()` / `.execute()` / `.append()` method to poison repo-wide builtin calls as `unresolved_receiver_type` (`47.4%` in MemPalace). Meanwhile generic `db/` code hardcodes Rust entry paths and `"<lambda>"` instead of consuming typed `ProgramUnitLinkage`, FFI/PEP 621/Cargo `[[bin]]` entrypoints, OO `Instantiates` edges, and escaping inline-callable edges.
6. **Scattered closed-world lint assumptions**: Closed-world lints assert absence without a unified `ClosedWorldPrecondition` check covering `BestEffort` parser gap spans (`tree-sitter 0.25`), `ProgramUnitLinkage::Importable`, shareable link namespaces, `ProfileFlags::NO_TYPE_NAMESPACE`, `FileRole::Bench`, or per-parameter `CallSite::passes` fail-open on `UnresolvedReceiverType` / `Ambiguous` production calls.

## Decision

### 1. Complete Optical Crystallography Architecture (`Formula -> Atom -> Bond -> Lattice/Epitaxy -> Spectrum -> Spectrometer`) and Two-Plane Fact Storage

`crates/acdd-code` organizes all 15 top-level `src/` modules into one strictly unidirectional **Optical Crystallography** pipeline (`models -> semantic -> lint_contract -> scanner/docs/languages -> ast -> linker -> pipeline -> store -> spectrum -> reader -> cli`) with **zero internal cycles**, **100% SQLite confinement inside `store/`**, and **retired `feature = "lint"`** (lint is an integral read-only spectroscopy layer of standalone `acdd-code`, while `lang-*` grammars remain optional):

```text
  Stage 0: Formula (Pure Leaf Laws — 0 I/O, 0 SQLite, 0 Tree-sitter, #![forbid(unsafe_code)] on lint_contract)
        • models/ (NodeKind, LanguageId, SymbolKeyHash, interner)
        • semantic/ (ValenceShell, CoreBody, TypedFacts contracts)
        • lint_contract/ (Selection Rules: declarative rule schemas, BuiltinRuleId, selectors, settings, allow types)
        │
        ▼
  Stage 1: Atom (Source Admission & Single-Pass Extraction — Tree-sitter confined here)
        • scanner/, docs/, languages/, ast/ (single open_confined handle + single TreeCursor pass,
          zero secondary node.walk(), zero hidden on-demand Tree-sitter parsers like special_case.rs)
        ├──► Plane A: ValenceShell (position-independent exported contract)
        │      • ProgramUnitHeader (LanguageId, FileRole, ProgramUnitLinkage:
        │        Importable | Executable | Embedded | Sourced, GrammarFidelity,
        │        analysis_gap_spans, local/1-hop Poisoned/AnalysisGap bit in AtomFlags)
        │      • ExportedSymbolTable & DeclarationSignatures keyed by
        │        LogicalSymbolKey (path + qualname + kind + disambiguator) -> SymbolKeyHash(i64)
        │        -> symbol_valence_digest (excludes start_line, end_line, byte_start/byte_end,
        │        doc, and body lint facts; line/byte spans persist on nodes as non-valence attributes)
        │      • Promoted hidden-valence facts extracted during Atom: straight-line inferred
        │        ReturnContracts (Python/JS/TS unannotated return expressions) and constructor
        │        instance-field assignments (e.g. self.client = SqliteClient() in __init__)
        │      • ImportBindings (Static, LazyWildcard, OptionalImportGuard,
        │        and typed framework route-composition exports)
        │      • StructuralContractKeys (typed Python Protocol / TS interface method keys)
        │      • MacroProjectionExport (macro rules/exports separated from call sites)
        │
        └──► Plane B: CoreBody (universally Zstd-packed under MemoryPermit)
               • OccurrenceTable (closed RefOp enum, Span, ReceiverProvenance,
                 body PathExpr call anchors, IN_LOOP/GUARD flags;
                 proven non-callable local/param value identifiers filtered lexically)
               • OwnerInlineEdges (lexical owner -> escaping inline callable / IIFE)
               • BodyLintFacts (CallSites, TestFacts, ErrorHandlingFacts,
                 Suppressions, StatementSkeletons, InlineTemplateSinks, ContractFacts)
        │
        ▼
  Stage 2: Bond (linker/ — 4-State Resolution: Resolved | Orbital | External | Radical; 0 SQLite, 0 FS)
        │
        ▼
  Stage 3: Lattice / Epitaxy (pipeline/ -> store/ — 100% of rusqlite confined here)
        • Persisted SQLite crystal, worktree Epitaxy overlays (store/facade/overlay.rs), Merkle sealing,
          commitments/, metrics.rs, and pure low-level symbol/node queries (store/reader/{open,inspect}.rs)
        • Exposes typed read-only `LatticeView` trait implemented by BOTH `SqliteLattice` (disk/overlay)
          and `InMemoryLattice` (constructed directly from Atom + Bond outputs without SQLite)
        │
        ▼
  Stage 4: Spectrum (spectrum/ — Pure Read-Only Spectroscopy: 0 rusqlite, 0 Tree-sitter, 0 thread_local!, 0 std::fs)
        • Consumes strictly `&dyn LatticeView` + `&SpectrumContext` (LintReportCache, WorkspaceSourcePort,
          SourceExtractor for diff baselines)
        • Owns flat `CsrGraph`, `Liveness`, `CallableRoles`, clones, cycles, `map.rs`, 7-axis `Score`,
          `ClosedWorldPrecondition`, and all 110+ lint evaluators
        │
        ▼
  Stage 5: Spectrometer & Assay Bench (reader/ — Composes Lattice + Spectrum + Atom downward; 0 cycles)
        • `CodeMapReader` facade (reader/codemap.rs), `governance`, `diagnostics`, `shields`
        • `reader/edit_pulse/` (live-edit `< 25 ms` via single-file Atom -> Bond -> `InMemoryLattice` -> Spectrum;
          zero `:memory:` SQLite, zero `populate_eval_db`, zero `with_text_only_neighbor_annotations`)
        • `reader/eval.rs` (Assay Bench running `acdd-code lint eval` over `InMemoryLattice` -> Spectrum)
        │
        ▼
  Stage 6: Instrument Interface (cli/ — [[bin]] acdd-code, stdio-oneshot, hook-probe, describe-manifest [ADR 0023], --gw)
```

- **Flat `CsrGraph` in `spectrum/` & SQLite-Free Spectroscopy**: `store/` is the sole owner of `rusqlite` and exposes typed `LatticeView` projections (`SqliteLattice` for persisted/overlay crystals; `InMemoryLattice` for `reader/eval.rs` and `reader/edit_pulse/`). In-memory graph analytics (`spectrum/map.rs` PageRank/Kosaraju SCCs, `Liveness`, structural field-read reachability) operate over a compact Compressed Sparse Row graph (`CsrGraph`: `offsets: Vec<u32>`, `targets: Vec<u32>`, `kinds: Vec<u8>`) projected from `LatticeView` inside `SpectrumView`, replacing scattered `HashMap<i64, Vec<...>>` adjacency allocations and ~60 raw SQL queries inside `db/lint/`.
- **Zero untyped JSON, zero `feature = "lint"` scars, and zero legacy binary decoders (`Replace, Don't Stack`)**: Retiring Cargo `feature = "lint"` inside standalone `crates/acdd-code` removes 175 `#[cfg(feature = "lint")]` gates, the `lint_config.rs` stand-in, duplicated threshold constants, and crate-wide `#![allow(dead_code)]`. `Bond` and `spectrum/` read typed `ValenceShell` tables, streamed `CoreBody` `OccurrenceTable` slices, `LatticeView` snapshots, and injected `AtomFacts` without materializing `serde_json::Value` maps, scanning magic `:included:` string sentinels, or preserving legacy decoders (`STATEMENT_SKELETONS_MAGIC_V1`, un-tabled `TypedFacts::decode`, `NodeSemanticEntry::ingest` malformed-JSON fallback, `FlowState::Invalid(Value)`, legacy empty HTML-scope slot decoding, `NodeDocumentation` `Option<Value>`, or `decode_param_types_lenient`). On binary upgrade, `acdd-code` performs one clean cold rebuild; public JSON `nodes.details` projections render strictly at the read/query boundary.
- **Persisted language & role SSOT**: `languages::detect` (extension -> dialect content claim -> `filenames()` -> bounded `#!` shebang/`env -S` sniffing) classifies each file once at admission; all indexed consumers read persisted `files.language` and `files.file_role` (`INV-PERSISTED-LANGUAGE-SSOT`).

### 2. Position-Independent `LogicalSymbolKey` -> `SymbolKeyHash` Edges, Scoped `DeltaSymbolDiff`, Salsa Early Cutoff, and Metamorphic Oracle

During `CODE-002`'s schema bump, `edges` and `edge_occurrences` key strictly on position-independent `SymbolKeyHash(i64)` derived from `LogicalSymbolKey` (`path + qualname + kind + disambiguator`), while `start_line`, `end_line`, and byte offsets (`byte_start`/`byte_end`, eliminating source re-parsing in `preview.rs`) live strictly as non-valence attributes on `nodes` (preserving SQLite `enclosing_symbol` and `acdd query sql` range queries while updating edited files in $O(N_{\text{file}})$ without rewriting caller edges). Incremental delta (`pipeline/delta`) and worktree overlays compute `DeltaSymbolDiff(old_shell, new_shell)` per modified file (`INV-DELTA-VALENCE-SCOPED`):

1. **Body-only edits & pure line-anchor shifts (`old_shell == new_shell`, including inserting comments at line 1)**: Because `ValenceShell` promotes inferred body return contracts and constructor field assignments and edges key on position-independent `SymbolKeyHash`, `affected_owners == modified` ($O(1)$ file-local update and persistence; **zero** neighbor hydration and **zero** caller edge rewrites).
2. **Contract change (`old_shell != new_shell`) & Salsa-Style Early Cutoff**: Only the exact added, removed, or signature-modified `SymbolKeyHash`es in `DeltaSymbolDiff` seed reverse-dependency lookup:
   - `shared_owners` stops indexing literals, numeric tokens, punctuation, language builtins, raw `ty.text` strings, and method-call RHS tokens; it indexes strictly cross-file candidate keys: module specifiers, open/unqualified symbol references, `TypeExpr::Path` segments, trait/type impl targets, **typed structural contract-interface method keys (Python `Protocol` / TS `interface` so adding a structurally conforming class updates `PossibleCalls` without imports)**, framework named-domain keys, and doc symbol claims.
   - **Salsa-style early cutoff**: Transitive barrel re-exports (`pub use`, `__init__.py`, `index.ts`) and `MacroProjectionExport` rules evaluate iteratively (bounded hop depth `<= 4`) and halt downstream invalidation waves immediately whenever the recomputed intermediate exported contract digest matches the prior digest.
   - `module_exposes_provider_contract` evaluates typed `ValenceShell` re-exports and `ReturnContracts` without fail-open cascades on private functions, and macro re-projection scopes strictly to files invoking changed `MacroProjectionExport` rules rather than all workspace Rust files.
3. **Bit-identical Merkle parity & Metamorphic Incremental Oracle**: A deterministic metamorphic oracle in `crates/acdd-code/tests/incremental/` verifies both (a) cold-build file-order permutation invariance and (b) multi-step `delta_chain` + single-pass CoW `.composed.sqlite` overlay equivalence (`cold == delta_chain == composed` 17-domain `acdd-owner-sha256-v2` `output_root` across all 21+ languages).

### 3. Unified Four-State `Bond` Linker and Single Upstream Semantic Owners

Every cross-file and intra-file reference resolves through one canonical owner per semantic class into four closed states (`Resolved`, `Orbital` `2..=8` `possible_calls`, `External` with `ExternalOrigin`, or `Radical` with typed `UnresolvedReason`):

- **Single Import & `PathExpr` Resolver (`INV-IMPORT-RESOLVER-SINGLE-OWNER`)**: Shared by `Bond` edge emission and `arch.unresolved_import` (zero linker-vs-lint disagreement), covering workspace include roots for C/C++ `<...>` headers with lazy wildcard module lookup, non-package Python `sys.path[0]` script-directory imports, `try`-guarded `OptionalImportGuard` imports, cross-platform stdlib/PyPI aliases, opt-in `ambient_modules` and `package_fragments`, and anchored/unique-suffix `PathExpr` targets across Bash transitive `source` closures, shell command precedence (`sourced fn -> workspace Executable -> builtin -> External`), dynamic loaders (`SourceFileLoader`, `importlib`), and workspace-targeting subprocess tests.
- **Collision-Free `TypeOrigin` Receiver Resolution & Intra-File Tarjan SCC Summaries (`INV-BUILTIN-RECEIVER-COLLISION-FREE`)**: Intra-file return and receiver type transfers evaluate bottom-up as compact summaries over condensed Tarjan SCCs (single deterministic pass on acyclic SCCs, bounded `<= 8` fail-closed widening inside cyclic SCCs; cross-file calls consume published `ValenceShell` `ReturnContract`s to preserve delta locality). Proven `TypeOrigin::External` / `Builtin` receivers (from literals, comprehensions, stdlib constructors/factories, `self.<attr>` field propagation, verified external superclasses, and JS+TS WebIDL DOM rules) short-circuit directly to `External` before workspace method-name lookup, preventing workspace `.get`/`.execute`/`.append` homonyms from polluting unrelated calls while leaving genuinely untyped parameters honestly `UnresolvedReceiverType`.
- **Language-Free Liveness Rooting**: `Liveness` roots `ProgramUnitLinkage::Executable`, manifest-declared FFI exports (`PyO3`, `napi-rs`, `wasm-bindgen`, `pybind11`), PEP 621/Poetry/`setup.cfg` entrypoints, and Cargo `[[bin]]` / `CARGO_BIN_EXE_*` targets, propagates OO `Instantiates` (`new Foo(...)`) edges strictly to live-class constructors (`INV-CONSTRUCTOR-INSTANTIATION-GATED`), and propagates lexical-owner liveness to escaping inline closures and IIFEs (`INV-INLINE-CALLABLE-OWNER-LIVENESS`) with zero hardcoded language path or `"<lambda>"` literals in `store/` or `lint/`.

### 4. Unified `ClosedWorldPrecondition`, Bounded Kernel Staging, and Mandatory Live-Corpus Gate

- **Shared `ClosedWorldPrecondition` & Bounded Local `Poisoned` Bit (`INV-CLOSED-WORLD-PRECONDITIONS`)**: All closed-world rules (`unused_public_api`, `over_wide_visibility`, `dead_tails`, `signature_homonym`, `intra_crate_type_homonym`, `pass_through`, `test_only_param`, `test_without_production_path`) evaluate one declarative precondition contract honoring the local/1-hop `Poisoned / AnalysisGap` bit (set strictly on symbols overlapping `BestEffort` `errors.end_line` parse-gap spans under `tree-sitter 0.25`, opaque unexpanded macros, `FlowOverflowSummary`, and their direct 1-hop members — **never propagated transitively across callers** so dead-code canaries stay sharp), `ProgramUnitLinkage::Importable`, shareable link namespaces, `ProfileFlags::NO_TYPE_NAMESPACE`, `FileRole::Bench` vs `Test`, complete Python dunder hooks, and per-parameter `CallSite::passes` fail-open on `UnresolvedReceiverType`/`Ambiguous` prod calls, surfacing identical typed skip reasons in `code_map_explain`.
- **Kernel-Scale Bounded-RAM Staging**: Unpublished candidate SQLite databases stage with `journal_mode=OFF`, bounded page cache, disk-backed `temp_store`, and chunked `GraphPart::Packed` merge before transitioning to verified `journal_mode=DELETE` on publication; degraded budget-sliced `LintReport` runs never write to `.lint-report-*.json` sidecar caches.
- **Mandatory Control-Repository Verification Gate**: Every `CODE-*` milestone must pass `tests/commitment_integrity` (`cold == delta == composed` `output_root`), `--features all-languages` test parity, and `./scripts/verify-live-corpus.sh` across all seven pinned control repositories plus `contextunity-acdd` (and `~/Projects/linux` for scale milestones) with ratcheted error, warning, resolution-health, and delta fan-out bounds.

## Consequences

- Localized edits relink in $O(\text{actual dependents})$ (`< 5–10%` vs `89.7%` fan-out) while preserving cryptographic cold/delta/overlay Merkle equivalence.
- Kernel-scale (`75k+` files, `1.5 GiB`) multi-language repositories index within bounded RAM without OOM or `-EIO` failures.
- Systemic linker-vs-linter disagreements and closed-world false positives across Python, Rust, JS/TS, Bash, HTML/CSS, and C/C++ are eliminated at their root representation rather than patched rule-by-rule.
