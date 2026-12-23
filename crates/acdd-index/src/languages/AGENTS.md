# Language Extractors (`crates/acdd-index/src/languages/`)

## Ownership

- `crates/acdd-index/src/languages/mod.rs` is the Layer 2 facade. It owns:
  - `LanguageProfile`.
  - `LanguageFileState` (with crate-private `linker(&self)` on `languages::profile::ProfileLinker`).
  - Declarative `SyntaxGrammarSpec` (`DeclarationRole`, `ImportKind`, `CallForm`, `Visibility`, compiled once into `CompiledSyntaxGrammar`).
- Language modules own single-pass Tree-sitter AST traversal. They emit canonical `TypedFacts`, `Node`, `Reference`, `ValueFlowFacts`, and `FileActivationSignals` into `acdd_index::{models, typed_facts}`.
- Keep grammar-specific syntax decoding inside the language module: `ast::visitor::ScopeAnalysis`, `support::value_flow_core::{ScopeState, ScopeFrameFlags, ValueFlowCollectorCore, GenericScopeAnalysis}`, scope tracking, receiver hints, and local value-flow.
- Route ecosystem dependency/prefix parsing through `dependency_registry::parser::ManifestParser` (`MANIFEST_PARSERS`).
- Route these items through declarative `.toml` manifests in [`manifests/`](manifests/):
  - All framework semantics, route/template rules, and ORM projections.
  - Two-tier rule activation (`ActivationCondition`, `FileActivationSignals`).
- Do not hardcode framework package names, decorator lists, or cross-file resolution policies in language parsers or `linker/indexing.rs` / `linker/resolution/`.
- Do not duplicate AST walks across sibling submodules.
- Do not store untyped `serde_json::Value` maps when a typed field on `TypedFacts` or `ValueFlowFacts` applies.

## Extraction throughput

- Visit each file in a single cursor pass (`TreeCursor` / `ScopeAnalysis`) with a compact state struct. Do not pass more than five mutable arguments or rescan subtrees.
- Slice source text directly (`&source[node.byte_range()]`). Defer string allocation until a fact is committed.
- Never compile regexes, parse manifests, or lock global mutexes per AST node.
- Never allocate temporary `HashMap`/`Vec` collections per AST node when stack arrays or small slices suffice.
- Never call `.shrink_to_fit()` inside per-node or per-file extraction loops.
- Never clone full `Node` graphs or serialize JSON on hot extraction paths.

## Formatting

Run `rustfmt --edition 2021` directly on every touched file under `crates/acdd-index/src/languages/**` before submitting `build`. `cargo fmt` skips build-script `include!`-ed language modules. Late formatting can expand line counts across ratcheted `file_prod_lines` ceilings.

## Profile discovery

- Profiles live in family directories (`programming/`, `markup/`) or directly under `languages/`.
- `build.rs` discovers a profile as `<name>.rs` or `<name>/mod.rs` with a declared `lang-<name>` feature.
- The profile is either directly under `languages/` or one level inside a directory without `mod.rs`.
- The generated `#[path]` modules keep the logical `languages::<name>` paths.
