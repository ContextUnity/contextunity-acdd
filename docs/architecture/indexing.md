---
doc_type: architecture
title: Indexing architecture
---

# Indexing architecture

ACDD builds a local SQLite graph from admitted source and Markdown. The CLI creates or updates the index; the MCP server checks freshness before reads. Readers resolve selectors and return bounded graph or document results.

```text
CLI build / scan / delta             MCP request
          |                               |
          +---- scanner and adapter ------+
                       |
             language and Markdown extraction
                       |
                    linker
                       |
                SQLite index
                       |
             CLI and MCP readers
```

## Ownership and data flow

> [!IMPORTANT]
> Invariant: Every capability exposed through the MCP JSON-RPC protocol maintains
> equivalent CLI command coverage under `acdd`. Both surfaces
> share the same underlying storage, analysis, and execution engines (see [ADR 0006](../adr/0006-budgeted-gate-context-and-dual-surface-parity.md)).

- `src/cli/` owns command parsing, build commands, and command output (`lint.rs` owns the `acdd lint` argument surface and dispatch, `ctx.rs` the shared code-command context and argument helpers), `crates/acdd-code/src/lint_contract/rule_examples.rs` owns the `RuleExampleFixture` schema (including `baseline_files`) shared by validation and `acdd lint eval`, and `src/state_bridge/services.rs` (`WorkspaceServices`) is the single host runtime composition root delegating code/lint operations over the typed NDJSON `CodeProviderClient` seam (`ENGINE_SCHEMA_VERSION = 23`) to the sibling `acdd-code` binary.
- `src/mcp/` owns the 17 built-in static tool schemas plus dynamic `DomainProvider` plugin tools (`<domain>_<name>`), request validation, freshness checks, and bounded responses with zero `tree-sitter*` dependencies in slim `acdd`.
- `crates/acdd-code/src/scanner/` owns admitted file inventory, roots, ignores, linked workspaces, and scan limits.
- [`FileRoleClassifier`](../../crates/acdd-core/src/file_roles.rs) classifies every indexed path as production, test, bench, archive, generated, or documentation. Cold and delta builds stamp `FileEntry.role` after dependency manifests load (the declared `file_roles:` patterns, framework `test_context_paths` across all workspaces, and `docs:`/spec roots as inputs) and persist it as `files.file_role`; `files.is_test` derives from it and `nodes.is_test` is the syntax evidence OR the file role, so indexed consumers read the persisted columns and call `classify_path` only for live paths without a `files` row. Inline test spans (`is_test` or `#[cfg(test)]` nodes, from their outer attributes) come from one node rule shared by persisted spans (`load_test_line_spans`) and in-memory sources (`source_test_spans`); the submit `max_net_loc` budget reads them from the exact baseline and candidate Git blobs through `BudgetSpansProvider` before `repo.lock` is taken (`ValidatedObservations.budget_test_facts`), discarding facts bound to another tree.
  Generated detection has one owner: extraction supplies `GeneratedEvidence` (`Header` for a generator marker in a comment line within the first 10 lines, `DeclarationStub` when `LanguageProfile::is_declaration_file` (the only owner of that fact: Python declares `.pyi`, TypeScript `.d.ts`/`.d.mts`/`.d.cts`) reports a compiled `.pyi`/`.d.ts` companion or ambient stub) to `FileRoleClassifier::classify_with`, which applies declared `file_roles.production` over every evidence kind and path convention (`test_*` marks a test file except in Rust, where `src/test_*.rs` is production; `conftest.py` is a test). `pipeline::shared::mark_generated` stamps `nodes.generated` in cold and delta extraction alike, and persistence derives `files.generated`, `local_facts.generated`, and `files.file_role = generated` from it, so generated owners leave resolution-health totals (`coverage_language_counts` consumers) and hygiene lints such as `syntax.test_strength`. A declaration file shares its runtime module's qualname (`foo.d.ts` and `foo.js` are both `foo`; `mod.pyi` and `mod.py` are both `mod`), and `prefer_runtime_module` in `crates/acdd-code/src/linker/indexing.rs` pairs them for every language: imports select the runtime module, whose declarations win for shared names, while names only the declaration file declares resolve to it (TypeScript merges them into the runtime module's package-export table, so re-exports and namespace members see them too). A declaration file without a runtime sibling resolves as the module itself and stays `generated`.
- `crates/acdd-code/src/languages/` and `crates/acdd-code/src/ast/` extract syntax facts for enabled `tree-sitter 0.25` language profiles (`GrammarFidelity::Authoritative` emits `syntax.parse` errors; `GrammarFidelity::BestEffort` for CSS and Bash emits `syntax.parse_gap` warnings with local/1-hop fail-open poisoning). A `LanguageProfile` owns parsing, import normalization, and optional `SyntaxGrammarSpec`, while crate-private `ProfileLinker::linker()` dispatches to its `LanguageLinker` and `FileContext` stores typed extractor state in `LanguageFileState`. `GENERIC_LINKER` handles multi-file packages, external import aliases, wildcard/static imports, and `ModulePrefix` normalization, while language-specific `LanguageLinker` implementations own custom import, receiver, and incremental-linking rules. The shared linker builds namespace indexes and graph edges through those contracts. `crates/acdd-code/src/docs/mod.rs` extracts Markdown documents and heading sections, `crates/acdd-code/src/docs/links.rs` (`collect_link_errors`) validates Markdown links and anchors, and `crates/acdd-code/src/reader/` (`acdd_read_tool`) owns layered file and symbol reads.
- `crates/acdd-code/src/linker/semantic_context/` exposes borrowed, read-only access to prebuilt language member indexes through `LanguageMemberLookup`. `crates/acdd-code/src/linker/framework/framework_relations.rs` composes cross-language route and template relationships after ordinary reference resolution; its graph output joins through the common deterministic sort.
- Each linking pass builds one borrowed [`LinkerInterner`](../../crates/acdd-code/src/models/interner.rs). Prepared semantic tables use `PathId`; common member keys and semantic target sets use `SymbolId`. Graph emission restores the existing string identities and ordering.
- The linker connects facts using indexed files and configured workspace boundaries. An edge may remain unresolved or external when its target cannot be established statically. During cold builds, the linker operates over a lightweight `SymbolCatalog` (`crates/acdd-code/src/semantic/typed_facts/catalog.rs`, `crates/acdd-code/src/linker/model/compact.rs`), which decouples reference linking from heavy AST details and avoids workspace-wide fact maps.
- Cold builds reuse compatible pre-indexed `local_facts` from configured linked workspaces (`LinkedLocalFactsIndex`), while linked Git worktrees persist only their changed/deleted file frontier and tombstones in `<primary>/.acdd/overlays/<worktree>.sqlite` anchored to `base_tree_oid`. Each extraction worker reuses its source buffer and validates length, source metadata, and digest for every file.
- [`NodeSemanticEntry`](../../crates/acdd-code/src/models/semantic.rs) stores admitted bindings, rebindings and parameter types natively. Public node serialization overlays the original JSON fields, preserving parameter order and malformed raw values. [`ValueFlowFacts`](../../crates/acdd-code/src/semantic/types/model.rs) allocates its boxed framework/template facts only for scopes that need them; serialization retains the existing flat fields.
- `crates/acdd-code/src/store/` confines all `rusqlite` code-map access behind lattice traits (`LatticeView`/`LintLattice`/`AnalyzeLattice`) and `reader/codemap/` (`CodeMapReader`, `LockedCodeMapSession`, leaf `IndexError`), storing generations, nodes, edges, documents, and source metadata; `store/reader/` owns connection admission, SQL row budgets, search, and document projections, `store/symbols/` owns symbol inspection, explanation, previews, search, and test discovery, `spectrum/lint/` owns `#![forbid(unsafe_code)]` unified `arch`/`duplicates`/`dead_tails`/`cycles`/`syntax`/`docs` linting (`run_lint_with_diff`), and `spectrum/traversal/` isolates impact/BFS traversal, directory boundary slices, Git change impact, and the unified typed `Liveness` graph (`spectrum/traversal/liveness/`, shared by `dead_tails`, `score`, and lint hygiene consumers) behind typed boundary enums (`ImpactDirection`, `TraversalMode`, `GraphQueryOp`) and `[offset..offset+limit]` paged JSON materialization. Local syntax facts use Zstandard-compressed JSON, reverse dependency lookups use the target index on `dependencies`, and repeated resolution evidence uses a shared dictionary.

## Documentation references and verification

The scanner selects configured Markdown and MDX files, and the documentation
extractor splits them into heading sections and records links and code claims.
The linker resolves code claims within the eligible workspace or an explicitly
linked source file. Only a unique declaration in the first non-empty candidate
tier creates a verified documentation edge; ambiguous candidates remain
available for navigation and do not count as verified coverage. A code claim
within an `INV-*` node's line span can create a verified `governs` edge when
that declaration resolves uniquely. Explicit source links confine resolution;
unscoped claims use the document's workspace. A GitHub alert callout's
`is_invariant` section flag is a separate discovery signal.

For the current implementation, follow [`collect_documentation_paths`](../../crates/acdd-code/src/scanner/walk.rs),
[`extract_with_details_with_zones`](../../crates/acdd-code/src/docs/mod.rs), and
[`document_symbol_candidates`](../../crates/acdd-code/src/linker/resolution/context.rs).
The incremental parity test
[`source_delta_relinks_affected_docs_with_bare_suffix_references`](../../crates/acdd-code/tests/incremental/doc_parity.rs)
checks documentation links, invariant claims, diagnostics, and cold/delta
parity. The [MCP documentation query contract](../reference/mcp-tools.md#documentation-queries)
defines the candidate and verified-edge response distinction.

Callable bodies carry `call_sites` facts (callee, line, per-argument forwarded identifier, keyword arguments) recorded in the shared walk from each profile's `SyntaxGrammarSpec::call_syntax` tables; `pass_through` and `test_only_param` join them to `edge_occurrences` lines and never re-read source ([ADR 0017](../adr/0017-call-site-facts-from-profile-declared-syntax.md)).

Scopes also carry `test_facts` (strict, presence, and other assertion counts, skip markers, decoded expected literals of strict assertions, `sleep_lines`, and bounded prefix-matched `candidates` capped at `MAX_CANDIDATES = 32` per scope) and `suppressions` (marker, whether it states a reason, line), recorded in the same walk from each profile's `SyntaxGrammarSpec::test_facts` and `suppressions` tables (callee names, `assertion_callee_prefixes`, `fluent_assertion_roots` requiring a depth `>= 1` member chain, assertion statements, a macro-invocation form such as `assert_eq!`, skip attributes, suppressing attributes with their reason key, comment markers with their reason separator, and casts). Facts of an anonymous callback fold into the enclosing scope, and a profile without the tables records none. `syntax.test_strength` verifies `AssertionCandidate` entries per owning node against `edge_occurrences` (`calls` and `possible_calls`) so only external or unresolved prefix-matched callees receive credit. `syntax.weakened_assertion` and `syntax.suppression_growth` extract both revisions of the changed files through `ast::extract_typed`, pair scopes by `(path, qualname)` with `credit_moves` (stripping candidate and sleep line numbers from `by_facts` rename keys and excluding unverified candidates from AST-only diffs via `has_ast_facts`), and are listed in the lint response `skipped_rules` with the reason when no baseline revision applies; they never scan source text.

Scopes also carry `error_handling_facts` (`discards` and `handlers`, each capped at `MAX_ERROR_SITES = 64` per callable; explicit-discard comments are filtered during extraction with an internal line buffer capped at `2 * MAX_ERROR_SITES`), extracted in the same walk from `SyntaxGrammarSpec::error_handling` (`fallible_return_patterns`, `discard_binding_kinds`, `discard_methods`, `closure_discard_methods`, `closure_kinds`, `propagation_kinds`, `wrapper_expr_kinds`, `ok_if_let_kinds`, `result_arms`, `match_arm_kinds`, `handler_kinds`, `callback_handlers`, `noop_statements`, `propagate_statements`, `bare_return_kinds`, `void_unary_operators`, `noop_identifiers`, `log_callees`, `log_receivers`, `cleanup_callees`, and explicit-discard markers with separator). `error_handling_facts` is stripped from linker resolution digests (`linker/model/contracts.rs`). `syntax.swallowed_error` (`db/lint/hygiene/error_handling.rs`) covers Rust discard forms and handler shapes, while Python, TypeScript, and JavaScript are handler-only (empty/no-op and log-only `except`/`catch` blocks, plus TypeScript/JavaScript declarative Promise callback error handlers such as `.catch(fn)` and `.then(onOk, onErr)` with empty, `empty_statement`, bare-return, `undefined`, `void`, or log-only bodies and direct log callee references anchored at the property line; no return-type discard heuristics). Call-based discards join by `call_line` (falling back to display `line`) against confirmed `edge_occurrences` (`kind = 'calls'`, `owner_id = src.path_id`), a uniquely matching recorded `call_sites` entry, and the target's persisted `return_type.expr` (`TypeExpr`), failing closed on unknown, ambiguous, missing-site, `call_sites_unrecorded`, or `call_sites_truncated` sites and decoding malformed fact JSON as an error. Parameter-scrutinee `Err(_)` arms verify the parameter's persisted `param_types.<name>.expr` against `fallible_return_patterns`, and closure-discard parameters prefixed with `_` are checked for actual reads before flagging.

> - INV-ERROR-DISCARD-EXPLICIT: Fallible errors are propagated, handled with their error used, or explicitly discarded with a reason via a profile-declared directive; empty/no-op/log-only handlers, wildcard discards, `.ok()` conversions, `unwrap_or_default`/`unwrap_or_else(|_| ...)` on fallible results, `if let Ok` without `else`, and empty/log-only catch-all `Err(_)` arms are reported by `syntax.swallowed_error`, while propagation, Option defaults, recovery values, error-using closures, and profile-declared cleanup callees are exempt.

Parameter, receiver (`receiver_type`), implemented-trait (`impl_trait`), and Rust alias-target (`alias_target`) annotations persist as `{text, expr}`: the annotation as declared plus a normalised `TypeExpr::Path` (path segments, generic arguments, reference and mutability flags) that each profile derives at extraction from its declared `LanguageProfile::type_syntax()` vocabulary (separator, generic delimiters, reference prefixes). Linker typing, arch rules, `field_leak`, and duplicates provenance read `expr`; an annotation that is not a plain type path persists `Unknown` and the consumers skip it. Standard-library roots come from `LanguageProfile::is_stdlib`, and standard conversion mapper traits from the profile's `is_prelude_mapper_trait` / `is_standard_mapper_path`.

Attribute and decorator roles persist as one `attribute_roles` detail (`test_only`, `wire_schema`, `tool`, `macro_use`, attribute `lines`) that each profile computes at extraction through `LanguageProfile::attribute_roles` (the Rust profile evaluates `cfg(test)` conditions); `NodeDetailFlags` only reads it, so shared code never parses attribute text. Member access and implicit-field mutations take the receiver from the owner declaration's persisted `receiver_name` (or a profile-declared ambient receiver such as TypeScript `this`). Collection-callback method names come from `LanguageProfile::collection_callbacks`.

A root workspace owns the index under its `.acdd` directory by default. Linked workspaces add files to that same index when enabled and available. Each linked workspace has its own roots and ignore settings. See [linked workspaces configuration](../reference/configuration.md#linked-workspaces-linked_workspaces) for path resolution. A source root is an inventory boundary; it does not by itself declare an import prefix. Use the actual package and module structure when interpreting imports.

Linked Git worktrees persist incremental delta frontiers and tombstones in `<primary>/.acdd/overlays/<slug>-<hash>.sqlite` anchored to `overlay_meta.base_tree_oid` (`metadata.output_root`) via [`crates/acdd-code/src/store/facade/overlay.rs`](../../crates/acdd-code/src/store/facade/overlay.rs). Readers compose `base ∪ overlay − tombstones` without mutating the primary index or creating a full per-worktree `code-map.sqlite`, failing closed on missing primary indexes, stale anchors, or policy drift (see [`OVERLAY_POLICY_DRIFT`](../runbooks/limits-and-freshness.md#overlay_policy_drift)), and pruning orphaned overlays for removed worktrees via `list_owned_worktrees_info`.

`build` creates a full index. `delta` updates it from changed and deleted files. `scan` reports admitted files without creating an index. The MCP server checks indexed ownership, source inventory, adapter configuration, and file changes before serving database-backed requests. When the indexed state is stale, it updates affected files or rebuilds as needed. CLI readers use the index already on disk; run `build` or `delta` after editing source before relying on CLI results.

> [!IMPORTANT]
> Invariant: `acdd-owner-sha256-v2` commits sorted FTS5 instance postings for `node_search` and `doc_search`, plus each index's configuration rows. Verification derives each active document's per-column token counts from those postings and checks them against FTS5 document-size rows, which preserves ranking-length integrity without depending on shadow segment layout. Cold builds and deltas over identical admitted inputs retain the bit-identical root required by [ADR 0008](../adr/0008-merkle-commitments-and-compressed-fact-storage.md); reindexing and vacuuming do not change it.

The indexing pipeline in `crates/acdd-code/src/pipeline/` (exposed via `CodeMapStore`) separates budgeting, hooks, cold extraction, staging, invalidation, hydration, and delta orchestration into focused modules. `store::writer::PayloadStore` stages owned memory payloads within its allowance and spills overflow as positioned `SpoolSlice` values; `TempTableGuard` owns temporary frontier table lifetimes. The scanner returns candidates, manifests, and counters as `ColdScanResult`.

A full build collects candidate metadata and dependency manifests in one traversal, then sends candidates through the memory-budgeted extraction pipeline. Staged payloads remain in RAM up to `min(memory_budget / 16, 128 MiB)`; excess payloads use positioned reads and writes in `payloads.bin`. Before publication the builder checks the candidate schema with `PRAGMA integrity_check(sqlite_schema)`, verifies a positive page count, checkpoints, and switches to DELETE journal mode. ACDD readers hold a shared database lock during each query; the builder takes an exclusive lock before replacing the index. The MCP server reuses a `CodeMapReader` (`LockedCodeMapSession`) between requests, starts a read transaction for each request, and discards the reader when the database identity changes. It reuses a successful source-inventory check for up to five seconds when the adapter digest and database identity remain valid. Adapter loading and database identity checks still occur during admission; see [performance guidance](performance.md) for the current boundary.

## Resolving a query

`code_map_search` ranks fuzzy matches using weighted Reciprocal Rank Fusion across structural tiers, SQLite FTS5 BM25, and bounded non-containment graph degree. The database orders module `indexed_text` hits after concrete matches before page slicing. Navigation enrichment preserves that order. Prefix wildcards such as `dispatch*` use RRF with bounded graph degree. Type filters and arbitrary wildcards such as `*dispatch*` skip graph ranking. Exact requests skip graph reads during ranking and navigation. `include_pulse: false` skips navigation pulse reads independently of ranking. See [hybrid RRF search](performance.md#2-hybrid-rrf-search-structural--fts5-bm25--bounded-graph-degree) for ranking details.

`include_docs` admits Markdown nodes, and `group_by_file` groups the returned page by path. `code_map_inspect` resolves a selector to one node and its immediate evidence. `code_map_explain`, `code_map_impact`, and related `code_map_query` operations traverse indexed edges with depth and size limits. `code_map_query(operation="tests")` bounds graph traversal to four steps and uses indexed test-file names when inbound graph links produce no tests. `ast_grep_search` uses indexed declaration-name selection where the index covers the query. General structural patterns scan the bounded indexed file set because `node_search` excludes arbitrary body literals. Each candidate's source digest is checked before parsing. `acdd_search(scope="docs")` and `get_doc` read indexed Markdown, including sections extracted from headings. `code_map_analyze` executes bounded read-only queries over the index (`summary`, PageRank `hotspots`, `boundary`, `path`, `entrypoints`, `diff_impact`, and `cochange`).

Selectors must identify one target. For example, `package/settings.py:load_config` names a function in a file, while `package/settings.py#L12` resolves the narrowest indexed symbol at that line. If a bare name matches more than one target, the resolver reports ambiguity and requires a path or exact symbol identifier. See the [MCP tool reference](../reference/mcp-tools.md) for selector syntax and response bounds.

## Declarative framework extraction

`DependencyRegistry` loads and validates bundled and workspace-local framework manifests before parallel extraction. It prepares merged typed rules for the effective project scopes and shares an immutable `Arc<LanguageContext>` across files; AST extraction uses `extract_typed_with_registry` in both the cold writer and delta paths. Profiles receive those rules through the existing extraction hooks, together with a per-file `RouteContext` for static router and controller prefixes. Extraction does not reread manifest files for each syntax node.

Grammar-bound syntax classification and route/DI dispatch use numeric kind IDs in tables sized to the actual grammar. [`with_warm_parser`](../../crates/acdd-code/src/languages/types/mod.rs) reuses thread-local parsers for ordinary files, Vue script islands and HTML JavaScript fragments, resetting and selecting the actual grammar before parsing. Embedded facts retain their original source offsets.

Class-hierarchy rules feed canonical Python receiver lookup through the inheritance index. Import provenance, method shadowing, and unknown external bases still bound resolution. Route and DI rules produce ordinary syntax facts and references. Configured route facts retain include modules, route names, and namespaces; static include-prefix composition runs before persistence, including after incremental fact hydration. Manifest digest changes invalidate the indexed rule snapshot so an update cannot retain extraction from an old rule set.

Closed syntax operations select provider APIs, keyword and attribute names, object factories, template dialects, component configuration, receiver types, and directory conventions from validated data. Profiles receive the effective rules during preparation and embedded-language extraction. Typed render contexts and component configurations retain pack/rule origin; loader and registration facts retain the same identity. Context indexes use project scope and rule provenance. No framework identity selects a private cache or linker branch.

Finite symbol attachments, factory results, named definitions/references and
endpoint requests use four bounded typed vectors. The existing canonical
resolution projection includes their complete operands and uncertainty states,
including facts owned by functions. Named joins prepare one borrowed index by
effective project, domain and key. Compact internal reference selectors feed
indexed delta invalidation for old and new provider keys, including missing and
unknown targets. Selected providers hydrate from compressed local facts through
the existing typed dispatcher. Each newly hydrated frontier contributes its own
named selectors until the same convergence completes; linking does not recover
provider source. HTML embedded definitions publish selectors after their typed
finalizer. Known endpoint URL/method pairs feed ordinary request references and
the existing route index; uncertain inputs retain typed unresolved evidence.

`RouteContext` completes lexical binding and Python write summaries in one
prepass before resolving buffered route candidates. Assignments, prefix
providers and route receiver queries reuse those summaries. Existing non-route
compatibility callers retain their recursive collectors.

Dependency collection prepares effective contexts for the collected workspace/package-scope boundaries before file workers run, and `DependencyRegistry` memoizes `language_context_for_path` per directory scope so member and reference resolution does not reconstruct package-scope keys. Route and DI rules compile once per workspace into immutable `RuleIR` tables keyed by the actual Tree-sitter grammar and shared across project contexts. Normal file and embedded-island binding uses lookup and `Arc` sharing without a rule-cache lock or recompilation; direct bundled/manual registry callers retain bounded thread-local context reuse, and custom grammars retain the legacy compilation fallback. AST hooks select candidates by `kind_id` and retain their existing semantic checks. JavaScript/TypeScript projection hooks merge prepared callee/member/root index slices in effective rule order, without scanning unrelated syntax rules. Their callback-summary cleanup remains independent of publication. Active file-provider indices select the target language before existing project/path proof. Full build and ordinary delta expose sorted, typed `framework_rule_diagnostics` from the complete current inventory; manifest-change fallback rebuilds recompute them. These ephemeral reports compare eligible identities, including equal-count losses, without writing parser errors or changing commitment domains.

The [framework manifest reference](../reference/framework-manifests.md) owns fields, merge behavior and diagnostic identities. New rule data uses existing language hooks; a manifest does not register a grammar or introduce arbitrary extraction code.

## Extending a language profile

Language extraction belongs to its profile and the shared AST layer. Add a grammar-backed profile through the language registry and compile-time feature configuration, then add a `LanguageLinker` only when that language needs import, receiver, or incremental-linking behavior beyond the generic implementation. Python package initializers, paired declaration files, re-exports, and external import aliases live in the Python linker. Verify facts against parser fixtures and linker tests. A profile does not change the selector or database contracts. Keep unresolved references visible instead of guessing a target from a name alone.

Builtin, standard-library, DOM global, POSIX/Bash CLI utility, Python stdlib external-base/factory, and Django/Jinja template-filter tables come from one compile-time generated SSOT in `crates/acdd-code/src/languages/profile/vocabularies.rs`. Checked-in sorted, deduplicated data files live under `crates/acdd-code/vocabularies/` (regenerated offline via `python3 scripts/generate_vocabularies.py` and verified for drift with `--check`). `crates/acdd-code/build_vocabularies.rs` validates strict sorting/uniqueness at build time, emits static `O(log N)` binary-search slices into `OUT_DIR/generated_vocabularies.rs`, and folds every vocabulary file into `ACDD_LANGUAGE_PROFILE_DIGEST` with zero runtime SDK or network dependencies.

The built-in SQL profile uses a deterministic scanner without a Tree-sitter grammar. It emits table, view, and column declarations and table references from SQL files; language hooks record static SQL literals from Rust, Python, and TypeScript. Declarative Python class-attribute rules supply ORM table references. The cross-language linker joins those persisted references to uniquely identified tables or views, so table edges participate in ordinary graph queries and delta linking. AST search is unavailable for the SQL profile.

Rust import resolution follows named bindings from existing `use` references and public export facts. A bounded forwarding index is prepared with the namespace indexes and shared by import resolution and Rust member lookup. Private parent bindings are available only to descendants; public `use` bindings on file modules and scoped inline `ModuleDeclaration` nodes participate in package and module exports. Ambiguous targets, cycles, and exhausted alias walks stay unresolved. The root Cargo package name, or an explicit `[lib].name`, maps to the indexed conventional `src/lib.rs` only within the same manifest scope; custom library paths and foreign same-name packages do not acquire that mapping. Existing Rust member lookup resolves associated methods after the canonical type is selected. A `mod` declaration, also inside an inline module, binds exactly the file rustc would load: the module layout under the declaring module's directory, or a static `#[path = "..."]` literal (beside lint, doc, or `cfg` attributes only) relative to the declaring file's directory, or, inside inline modules, to the directory their files would occupy. A `use self::name;` binds no file: only the out-of-line declaration the importing module writes at that exact source position does. A declaration that cannot exist (an unparsable `cfg` predicate or one that can never hold, such as `cfg(any())` or `cfg(not(all()))`, while `cfg(all())` and `cfg(any(any(), feature = "x"))` may hold, on it or on an enclosing inline module, or a `cfg_attr` or attribute macro on that module), a literal that escapes the workspace, and one that names no indexed file stay unresolved. A file module's `super` is the module whose `mod` declaration includes the file. In a package's integration tests, `crate::` names the binary root (`tests/<bin>.rs` or `tests/<bin>/main.rs`) whose `mod` declaration chain includes the file, also a file outside `tests/` that the chain includes, through that root's items and bindings and the files its inline modules declare; never `src/lib.rs`, a sibling binary, or a member the root does not declare. A file two modules declare (two binaries, or the library and a binary, sharing it), its descendants, and a test file outside every root's chain leave `crate::` and an unresolved `super` unbound, never falling back to `src/lib.rs`. `self` and `super` inside an inline module resolve against that module for each importer by whole path components (`self::supervisor` is no `super`), even when modules in one file write the same path, and these owner-relative paths obey Rust privacy: a sibling module's private item stays unresolved, and qualified paths advance one segment at a time, so a private intermediate module hides its public items. A `use` inside a `#[cfg(test)]` inline module binds in that module, while a `#[cfg(test)] use` in a production module stays out of the module's bindings.

## Static value flow

The shared `SinglePassExtractor` accumulates Python, Rust, TypeScript, and declarative `GenericScopeAnalysis` profiles' body bindings and typed value-flow facts through `ValueFlowCollectorCore` (`ScopeState` / `ScopeFrameFlags`) and language hooks, then finalizes each owner at scope exit. Public profile defaults remain compatible; body summaries do not rerun the legacy recursive collectors. The shared schema in `crates/acdd-code/src/semantic/types/model.rs` records source positions, assignments, annotations, fields, aliases, return contracts, and branch-join alternatives. Branch joins use a separate transfer-fact array, so binding facts stay one-to-one with source writes. The internal `TypedFacts` envelope (`ACDD-LOCAL-FACTS\0\x07` binary codec, including `FileActivationSignals`, `CallableSignature`, and `StatementFingerprint` payloads) stores these facts separately from dynamic node details. The linker borrows them directly. Serialization views preserve the public `details.value_flow` representation, property order, compressed local facts, and commitment bytes. Legacy hydration retains malformed metadata and original encoding. The Rust expression evaluator (`languages/rust/value_flow/expr/`, driver in `expr.rs`, projection vocabulary in `expr/calls.rs`) evaluates child-first: a driver evaluates the children a node kind declares under the adapter-chain depth bound, and per-kind handlers only combine those values, with projection methods declared as profile vocabulary (`PROJECTION_MEMBERS`) rather than compared in handler code. Embedded JavaScript uses the same typed AST extraction contract with source offsets and explicit owners.

Each profile may declare its string-literal forms in `SyntaxGrammarSpec::string_literals` (`StringLiteralSpec`: literal, content, escape, and interpolation kinds plus raw and byte prefix letters, whether octal, bell, and UTF-16 surrogate escapes apply, whether an unknown escape drops its backslash, whether a line continuation skips indentation, a concatenation kind joining adjacent fragments, and a raw template tag matched by the object and property fields of its member-access callee (`String.raw`, spacing and comments included)). `CompiledSyntaxGrammar` validates them against the grammar and compiles them into per-kind `StringRole`s and field ids, so matching never compares kind strings. `ast/string_literal.rs::decode_string_literal` is the one AST literal decoder: it decodes regular, raw, raw-tagged, byte (UTF-8 only), escaped (standard, hex with strict digits, Unicode outside byte literals, LF and CRLF line continuations, and the declared octal, bell, UTF-16 surrogate-pair, and identity escapes), and empty literals plus declared concatenations as one literal, and returns `None` for interpolated literals and for concatenations with an interpolated fragment or mixing byte and text fragments; Python `\N{NAME}` escapes and JavaScript legacy octal escapes stay outside this contract; Rust string unquoting uses it too.

Profiles also declare their grammar node-kind tables inside `SyntaxGrammarSpec`, `MetricsGrammarSpec`, and `BindingGrammarSpec` (validated fail-closed during `SyntaxGrammarSpec::compile`, including anonymous `logical_ops` and ensuring `callable_scopes` belong to `scopes`). Shared AST modules (`ast/fingerprints.rs`, `ast/bindings.rs`, `ast/declarations.rs`, `ast/relations.rs`, `ast/visitor/`, `ast/search/`) inspect only compiled `KindFlag` bits and rule enums rather than grammar node-kind literals or substring heuristics. Pattern wrappers (`pattern_wrappers`) and expression wrappers (`expression_wrappers`) are declared separately, and callable binding scopes are derived strictly from `scopes` paired with callable `DeclarationRole`s (`Function`, `Method`, `Constructor`) or `BindingGrammarSpec::callable_scopes` (never from complexity `closures`).

`crates/acdd-code/src/linker/value_flow/` reduces facts against canonical import and symbol admission in `semantic_context/`. It builds receiver and computed-call caches before parallel reference linking. `LanguageMemberIndex` implementations supply Python inheritance, Rust inherent and visible trait implementations, and TypeScript class/interface inheritance through `LanguageMemberLookup`, while Tier-2 object-oriented profiles (Go, Java, Kotlin, C#, C++, PHP, and Ruby) use the shared class-member and inheritance index. Inferred edges always point to actual indexed declarations; external evidence retains its import provenance.

Optional typed call-site evidence retains the inner source position, bounded nested receiver and up to four positional literal/Unknown slots inside existing compressed value-flow facts. Direct computed hints carry the same typed call value. Legacy calls without evidence retain their prior behavior. Finite hierarchy/nominal receiver authority and exact literal mappings are prepared from effective manifest rules; reference linking does not reread source or decode per-reference JSON. Existing contracts retain resolution-relevant call discriminators, and the existing engine-source/profile fingerprint invalidates incompatible cached facts on rebuild. Generic fallback is retained only when independently proven; configured subtype properties are checked before generic platform normalization. JavaScript/TypeScript read references can select finite property types after ordinary local-member proof. Call resolution does not use that property lookup, so a string-valued property does not become callable.

Rust projects the first payload of standard `Option<T>`, `Result<T, E>`, and `anyhow::Result<T>` only after an explicit `?`, `.unwrap()`, or `.expect()` operation. The same typed projection supports initializer bindings and computed receivers; ordinary wrapper values retain container identity. TypeScript and JavaScript await bindings expose an annotated Promise parameter or local alias payload, or a bounded async constructor return. Unawaited wrapper values do not expose the payload, and writes or conditional bindings fence prior Promise proof. Python parameters and local bindings project one non-None payload from `typing.Optional[T]`, `typing.Union[T, None]`, and PEP 604 binary union expressions (`T | None` or `None | T`), resolving member calls to the inner type. Multi-nonnull unions (`A | B`), unions with `NoneType`, and malformed wrapper arities retain unresolved semantics.

Rust trait-object calls link to the indexed trait method with inferred confidence and record an explicit `trait_object_dispatch` analysis gap. It is `resolved` only when the trait's workspace implementor set is closed: every impl is written out with an enumerable receiver (a local type, a uniform generic wrapper, or a primitive or standard receiver such as `impl Trait for u64`) and at most eight impls exist, counting impls that share an inherited default body. A blanket `impl<T: Bound> Trait for T`, an impl on `&T` or another opaque receiver, an impl a macro generates (`my_macro!(Type)` over a body `impl Trait for $ty`, whose body is opaque), zero impls, or more than eight leave it `unresolved` with only the declaration edge. A closed set adds one `possible_calls` edge per distinct body in implementor id order, except an inherited default, which is the declaration the `calls` edge already names. Closure is over the indexed workspace: implementations outside it, including those a downstream crate could add to a public trait, are not considered. Primitive associated constants from a finite table (`usize::MAX`, `f64::EPSILON`, `char::REPLACEMENT_CHARACTER`) classify as standard-library `language_builtin` only where the type resolves to the builtin primitive; unknown constants (`u64::DOES_NOT_EXIST`) and ambiguous or workspace-shadowed types stay unresolved. Prelude and imported standard conversions such as `Vec::from` and `PathBuf::from` (after `use std::path::PathBuf`) classify as external standard-library calls. Python abstract methods (`abc.ABC`) and interface methods similarly link to the base declaration with inferred confidence and emit up to eight `possible_calls` edges to concrete subclass overrides in the workspace. Macro transcription tokens contribute macro-owned references to statically named calls and types. Invocation links to the macro declaration and retains the opaque expansion gap; extraction does not expand or execute the macro.

`mutates` edges run from the writing callable to the `Field` node of the receiver's resolved type, for any receiver rather than only `self`/`this`/`cls`. The Rust, Python, and TypeScript/JavaScript profiles share one mutation vocabulary (`MutationShape`, whose `PlaceVocab` declares each language's places and binders; the language-neutral place resolver in `ast/places.rs` holds no node-kind or method-name literals) and emit it for plain, compound, and update assignment to a member path, indexed writes through a field (`a.items[i] = x`, `a.items[i].name = x`, normalized to the member path `a.items.[].name`, whose element segment the linker resolves through the collection item type, including rustfmt-broken chains), Rust `*place` stores and `&mut place` field borrows, TypeScript `delete a.x`, and Python annotated assignments that carry a value (annotation-only `a.x: int` stores nothing), and calls of a closed per-language list of mutating methods on a field, defined in each profile's `mutations.rs` (`languages/{rust,python,typescript}/mutations.rs`, the authoritative method sets; for Rust, collection mutators plus interior-mutability and `Option` writers such as `push`, `insert`, `set`, `take`, `borrow_mut`, `lock`; borrowing accessors such as `iter_mut`, `get_mut`, `as_mut`, and `entry` are not writes by themselves, but a store through one is, including through a local alias or a loop element: `*m.get_mut(k).unwrap() = v`, `a.items.get_mut(0).unwrap().name = v`, `let d = a.items.get_mut(0).unwrap(); d.name = v`, `*m.entry(k).or_default() += 1`, `m.entry(k).or_insert(v)` (entry verbs store only on an entry accessor result), and `x.name = v` or `*x = v` inside `for x in a.items.iter_mut()` or `for (i, x) in a.items.iter_mut().enumerate()`, also through an iterator alias or adapter such as `take`; an `enumerate` index binds no element). The lists are name-based and receiver-type-agnostic: Rust `lock` counts as a mutation even for read-only acquisition, and read-only calls such as `replace`, `contains`, or `len` never emit an edge. The value-flow receiver resolver binds the member to the owning type's field, walking multi-segment paths (`a.obj.name`, `a.items.[].name`) through declared field types and collection item types from a typed parameter or a flow-typed local; untyped, shadowed, external, or tuple-index receivers produce no edge and no unresolved-coverage row, and macro-expanded writes are not analyzed. `arch.design_depth.field_leak` reads these edges and exempts methods of the owning type. Rust declarations with a restricted visibility (`pub(crate)`, `pub(super)`, `pub(in path)`) persist the normalized restriction in `details.restricted_visibility` (a restricted field carries no `is_public` flag), so visibility consumers never re-parse signature text. All 11 programming language profiles declare `SyntaxGrammarSpec::value_position` (`ValuePositionSyntax`), walked by one language-free walker (`ast/visitor/value_position.rs`, bounded at `256` references, `1024` nodes, and depth `16`) that emits `ReceiverHint::ValuePosition` (binary tag `16`). In `linker/resolution/value_flow_phase/mod.rs`, call arguments keep only resolved `Function | Method | Constructor` targets as `possible_calls`, while value slots, containers, spreads, struct bodies, assignments, fields, returns, and branches emit `references` to resolved callables and value bindings; member keys, literals, plain data identifiers, and shadowed locals emit zero edges and zero `unresolved` coverage rows. Each profile declares binders (Rust `let`, `let … else`, `if let`/`while let`, match arm bound to the matched value and its guard, `for`, closure parameters; Python assignments, walrus, `with`/`case` `as` targets, `for` targets, lambda parameters, and nested `def`/`class` names; TypeScript declarators, the parameters of every function, generator, arrow and method form, function, generator, class and abstract class names, assignments, `for` targets and `catch` parameters) as data; a node may match several binders (a function binds its parameters in its own frame and its name in the enclosing scope), routed by the kinds the profile's `SyntaxGrammarSpec::mutations` lists. The visitor dispatches the shared emitter with the binding sites each extractor scope frame owns ([`FrameSites`](../../crates/acdd-code/src/ast/places.rs), embedded in the scope frame, embedded script islands included), so binding sites close with their frame and never outlive their tree. Each site records its reach from the traversal's ancestors (Rust `let` and TypeScript `let`/`const`/`class`/`function` to their block, `for` statement or `switch` body, TypeScript `var` to its callable, a root reassignment as far as the binding it rebinds; a declaration without a value, `let a: T;`, still declares `a` for a later assignment, while a Python annotation-only `a: T` or a TypeScript `var a;` binds nothing; writes are attributed in one pass, so a hoisted declaration or a comprehension variable does not cover writes that precede it in source order; Python `except … as e` (the grammar exposes no field for it) and `global`/`nonlocal` declarations, TypeScript `for (var a of …)` and `for (a of …)` without a declaration, and the own name of a named function expression bind nothing) and an origin: parameter, alias of another place together with the binding its root resolved to, or other value. Python and TypeScript bindings alias a place expression; Rust bindings alias only borrows (`&mut`, `ref` patterns, borrowing accessor results) and references moved on from an alias, possibly through iterator adapters (`let taken = it.take(1)`), so an owned copy (`let mut c = *r`, `let mut c = a.row`, `let mut c = a.rows.clone()`), or an owned value moved on to another local, binds an owned origin and extracts no write (the owned-copy guarantee holds at extraction, not in the linker); a loop over an aliased collection borrow binds its elements. A single-name payload pattern (`Some(x)`, `Some(mut row)`, `for mut item in …`, `Ok(x)`, any one-field tuple-struct variant) over a value that aliases a place (a borrowing accessor result, a `&mut` borrow, or an alias of either; `if let Some(x) = a.items.get_mut(0)`, `while let`, `let … else`, a match arm) binds the aliased place; nested or multi-name patterns (`Some(Wrap(x))`, `Some((k, v))`, `Some(Row { n })`) and closure parameters of iterator callbacks (`iter_mut().for_each(|x| …)`) bind values, so their writes produce no edge; a closure parameter whose declared type restates the type of the same-named enclosing parameter (`|a: &mut Acc|` inside `fn f(a: &mut Acc)`) is that parameter's own binding. Typed stores resolve at link time: a `HashMap`/`BTreeMap` field yields its value type through the map projections (`get_mut`, `iter_mut`, `values_mut`) so `get_mut(k).unwrap().x = v` reaches the value type's field, and `opt.as_mut().unwrap().x = v` reaches the payload of a typed `Option`; untyped receivers produce no edge. A TypeScript class static block is its own scope, and its `this.x` writes reach the class field. A write resolves its root to the nearest live site, searching enclosing frames outward, and splices an alias only when the rendered root still names the same binding at the write; otherwise, or when a rebinding shadows a parameter, it is dropped, so writes before the rebinding or after its scope still resolve to the typed parameter. Accessor results (entry, element, iterator) are checked after the root resolves: an entry alias stores, a look-alike `or_insert` does not, and an iterator is never a written place. Annotated Python and TypeScript sequences (`list[Row]`, `Row[]`, `Array<Row>`) keep their element type for element writes, and Python fields declared in the class body without a value (`n: int`) are members of the class for multi-segment writes.

Python joins direct identifier assignments from complete local `if`/`elif`/`else` paths, and shared `BranchJoin` evaluation in `crates/acdd-code/src/linker/value_flow/evaluate.rs` joins `Tuple`/`RustTuple` elements and `Option`/`Result` payloads element-wise while preserving known fields across branches and monotonic static types across loop/branch reassignments across compiled profiles. A missing `else` contributes the incoming value, and unknown alternatives make the result incomplete. The reducer retains at most eight distinct local declaration identities; overflow widens the whole result and emits no truncated prefix. Candidate alternatives live in compressed typed value-flow facts, not `nodes.details` or FTS text. Candidate members are persisted as separate `possible_calls` edges; they never create exact `calls` edges or certify removal safety. Candidate coverage is ambiguous when multiple complete call targets remain and unresolved for one target, unknown alternatives, or overflow. Inbound impact and removal assessment include possible edges as dependencies; exact call counts continue to use only `calls`. The CLI and MCP share the same stored graph contract.

### Universal principles for language coverage expansion

When extending semantic resolution or coverage across existing and new language profiles, implementations must adhere to three universal invariants:

1. **Explicit Unwrapping**: Every language explicitly un-nests its container/wrapped types without implicit or guessed resolutions (`Result`/`Option` in Rust, `Promise` in TS/JS, `Optional`/`Union` in Python). Negative cases (un-unwrapped calls) must remain unresolved to prevent phantom edges.
2. **Bounded Polymorphic Dispatch**: When resolving calls on abstract interfaces / traits / base classes (`dyn Trait` in Rust, `ABC`/Protocol/subclasses in Python, interfaces in TS), the engine emits an inferred `calls` edge to the declaration and bounded `possible_calls` ($K \le 8$) to concrete implementations in the workspace, retaining uncertainty in `analysis_gaps`. Overflows beyond $K=8$ widen to Unknown/Incomplete and emit zero concrete candidates.
3. **Parser-Owned Structured Facts for Delta**: Language syntax distinctions (such as module vs named imports and re-exports) belong in language parsers (`crates/acdd-code/src/languages/`). The existing build/parser owner reads changed or invalidated inputs. `crates/acdd-code/src/store/writer/delta.rs` relinking and dependency-frontier logic consume stored facts and indexes; they do not open source to recover missing framework semantics (`INV-DELTA-NO-SOURCE-IO`). Manifest/dependency digest changes use the existing full-build boundary.

Assignments take effect after their right-hand expression completes. Unknown writes and ambiguous declarations block stale proofs. Explicit return annotations take precedence over bounded summaries of complete straight-line returns. Inference records dependencies on return, binding, and field summaries and reevaluates expressions when those summaries change, preserving owner order and the bounded iteration count. Alias cycles, unsupported dynamic values, and exhausted inference limits retain uncertainty. Reference linking uses cached receivers; it does not parse JSON or consult disk or SQL for each method call.

The internal graph stores node kinds, languages, edge kinds, and confidence values as closed enums. Public edge adapters retain string fields and reject unrecognized edge kinds or confidence values when converting to the internal graph. SQLite persistence uses bounded multi-value batches, shared key ownership, and reusable search buffers; serialization and graph ordering use the same string values across both representations.

HTML classic scopes decode legacy empty `bindings` and `fields` slots as empty sections and serialize the canonical typed flow projection. Other scopes retain strict value-flow decoding. Coverage commitment leaves preload dictionaries and stream borrowed canonical rows; noncanonical SQLite storage retains the generic encoding path. Partial sealing loads dictionaries for the selected owners.

Incremental dependency keys include value-flow types, constructors, aliases, return expressions, computed-call hints, and export facts. A changed provider expands the consumer frontier before the language linker hydrates required facts. Full and incremental indexing share the same reducer and symbol admission rules.

Delta compares resolution identities for non-component nodes as a sorted set of 16-byte SHA-256 digests. Each digest covers the admitted node identity tuple and `Contracts::details`, so source positions do not trigger resolution invalidation while normalized contracts do. Direct importers of a changed provider are always refreshed. Later hops expand only when indexed exports or return contracts show that the importer exposes the changed provider; missing or ambiguous facts expand conservatively. Import syntax comes from extracted facts, and delta reads no source files. Rust importers use the same frontier, with changed trait implementation shapes also refreshing persisted trait-object dispatch candidates.

Body edits refresh the changed owner's facts, call edges, coverage, and commitments. Consumer invalidation compares semantic return and field contracts, signatures, exports, and import identities rather than body-local positions. Changes to inferred factory types, scoped imports, or inference validity limits expand the consumer frontier; equivalent internal call changes retain the existing consumer links.

`ACDD_PROFILE_LINKER=1` writes phase timings to stderr for namespace/export indexing, inheritance, semantic admission, value flow, reference linking, and graph sorting. It leaves graph facts and commitments unchanged.

Manifest `call_to_file` rules reuse the Python lexical import/literal owners and the shared linker composition pass. Core-owned semantic DTOs remain native in the owner-indexed `SemanticStore` during typed extraction and linking. Serialization overlays the existing `details.semantic_facts` slot; public extraction materializes that same representation. Compact navigation metadata omits parser-only flow and semantic payloads while full-facts serialization retains them. Legacy payloads hydrate at the compatibility boundary, retaining original values and invalid raw evidence. Actual module providers and call consumers share a typed project/path/projection identity, whose opaque dependency key feeds existing delta owner invalidation. Exact promotion aggregates every matching rule and namespace and requires one actual target plus canonical external-import proof.

## Executable Layer 2 and Hot-Path Rules

> - INV-DELTA-NO-SOURCE-IO: Delta relinking and dependency-frontier logic (`crates/acdd-code/src/store/writer/delta*.rs`) consumes stored facts and indexes; it never opens workspace source files, so framework semantics come from parser-owned facts.

`PERF-L2-HOTPATH-NO-REGEX-NEW` and its `-QUALIFIED` variant (which differ in path scope) ban `Regex::new` in `crates/acdd-code` production code; `crates/acdd-code/src/reader/search.rs` is the named owner that compiles the caller-supplied `acdd_read` search pattern once per request.

`PERF-L2-HOTPATH-NO-GLOB-MATCH` bans uncompiled `glob_matches` calls under `crates/acdd-code/src/spectrum/lint/arch/`: each rule compiles its selector globs once (`CompiledGlob` in `PathMembership` and `SelectorPaths`, `spectrum/lint/catalog/membership.rs`, shared with AST-pattern file selection and the live edit pulse) and matches each distinct path once, evaluates each distinct `(src_path, dst_path)` file pair once, and reads external occurrences already gated by archive, scope, and test policy once per run, so per-edge and per-occurrence loops only run node predicates on survivors. The AST-pattern pass walks each file's tree once for all of its matchers. Arch evaluation is linear in distinct files, not rules x edges x globs. Independent rule families run in parallel lanes (`spectrum/lint/runner/lanes.rs`): while the arch rules run on the caller's connection, the syntax and design-depth passes, the dead-tail pass, and the duplicate, cycle, and parse passes each run on their own read-only connection to the same index file, pinned to the caller's generation and holding a forked `LintIndexData` that shares one dependency registry, one decoded `local_facts` bundle, and one cached `Liveness` graph (`spectrum/traversal/liveness/`, carrying typed `RootReason` roots, `Proven | Possible` edge strength, edge-kind filtering, and `LanguageProfile::tracks_data_container_reads` fail-open data-owner semantics). Findings merge in sequential pass order, so the output is the same as a sequential run. An in-memory database, a connection that cannot open, or a connection at another generation runs that lane in sequence on the caller's connection. The typed `LintReport` is evaluated once per (generation, request, diff, live architecture config) and paged from the `CodeMapReader` cache, so repeated MCP pages and `--write-allow` do not re-evaluate. `acdd lint` and `code_map_lint` also reuse a report an earlier process persisted for the same key plus the engine build (`ReportReuse::Persisted`): private `<index>.lint-report-<n>.json` sidecars beside the index (`lint_reports` in `store/cache.rs`, written by atomic rename and ignored when unsafe, corrupt, or keyed differently). The CLI and MCP open a freshness-checked index first, so any source, manifest, or adapter edit changes the generation and the key. `acdd lint --no-cache` re-evaluates and refreshes the sidecar. Gate checks (`lint.lint`) evaluate through `CodeMapReader::run_lint_with_diff`, which reuses no report and never reads a sidecar.

```acdd-rule
- id: ARCH-L2-LINKER-BOUNDARY-ENTRY
  severity: error
  kind: boundary_entry
  from:
    paths: ["src/**"]
  to:
    paths: ["crates/acdd-code/src/linker/**"]
  entrypoints:
    - "crates/acdd-code/src/linker/mod.rs"
    - "crates/acdd-code/src/linker/model/contracts.rs"
  message: "Host callers in src/** must enter crates/acdd-code/src/linker through its canonical facade entrypoints"

- id: ARCH-L2-LINKER-NO-DB
  severity: error
  kind: forbid_dependency
  from:
    paths: ["crates/acdd-code/src/linker/**"]
  to:
    zones: [index_db]
  message: "crates/acdd-code/src/linker must remain decoupled from SQLite store persistence"

- id: ARCH-L2-EXTRACTOR-NO-LINKER-RESOLUTION
  severity: error
  kind: forbid_dependency
  from:
    paths: ["crates/acdd-code/src/languages/**"]
  to:
    paths: ["crates/acdd-code/src/linker/resolution/**"]
  message: "Language extractors must not depend on internal linker/resolution phases"

- id: PERF-L2-HOTPATH-NO-REGEX-NEW
  severity: error
  kind: ast_pattern
  from:
    zones: [index]
    languages: ["rust"]
  ast_pattern: "Regex::new($PAT)"
  include_tests: false
  message: "Ban Regex::new allocations in crates/acdd-code production code"
  fix: "Reuse a LazyLock<Regex> owner or match with plain string/AST facts instead of compiling a Regex in production code."
  examples:
    fail:
      - path: "crates/acdd-code/src/sample.rs"
        code: |
          use regex::Regex;
          pub fn bad(s: &str) -> bool { Regex::new("a+").unwrap().is_match(s) }
      - name: bare_form_in_reader_search_is_not_excluded
        path: "crates/acdd-code/src/reader/search.rs"
        code: |
          use regex::Regex;
          pub fn bad(p: &str) -> bool { Regex::new(p).is_ok() }
    pass:
      - path: "crates/acdd-code/src/sample.rs"
        code: |
          pub fn good(s: &str) -> bool { s.contains('a') }

- id: PERF-L2-HOTPATH-NO-REGEX-NEW-QUALIFIED
  severity: error
  kind: ast_pattern
  from:
    zones: [index]
    exclude_paths: ["crates/acdd-code/src/reader/search.rs"]
    languages: ["rust"]
  ast_pattern: "regex::Regex::new($PAT)"
  include_tests: false
  message: "Ban regex::Regex::new allocations in crates/acdd-code production code"
  fix: "Reuse a LazyLock<Regex> owner or match with plain string/AST facts instead of compiling a Regex in production code."
  examples:
    fail:
      - path: "crates/acdd-code/src/sample.rs"
        code: |
          pub fn bad(s: &str) -> bool { regex::Regex::new("a+").unwrap().is_match(s) }
    pass:
      - path: "crates/acdd-code/src/sample.rs"
        code: |
          pub fn good(s: &str) -> bool { s.contains('a') }
    skip:
      - path: "crates/acdd-code/src/reader/search.rs"
        code: |
          pub fn owner(p: &str) -> bool { regex::Regex::new(p).is_ok() }

- id: PERF-L2-HOTPATH-NO-GLOB-MATCH
  severity: error
  kind: ast_pattern
  from:
    paths: ["crates/acdd-code/src/spectrum/lint/arch/**"]
    languages: ["rust"]
  ast_pattern:
    any_of: ["glob_matches($PAT, $PATH)", "path_policy::glob_matches($PAT, $PATH)"]
  include_tests: false
  message: "Ban uncompiled glob_matches calls in per-edge arch lint evaluation"
  fix: "Compile the globs once per rule (CompiledGlob::new) and match the compiled form inside the loop."
  examples:
    fail:
      - path: "crates/acdd-code/src/spectrum/lint/arch/sample.rs"
        code: |
          use acdd_core::path_policy::glob_matches;
          pub fn bad(pats: &[String], p: &str) -> bool { pats.iter().any(|g| glob_matches(g, p)) }
      - name: qualified
        path: "crates/acdd-code/src/spectrum/lint/arch/sample.rs"
        code: |
          use acdd_core::path_policy;
          pub fn bad(g: &str, p: &str) -> bool { path_policy::glob_matches(g, p) }
    pass:
      - path: "crates/acdd-code/src/spectrum/lint/arch/sample.rs"
        code: |
          use acdd_core::path_policy::CompiledGlob;
          pub fn good(g: &CompiledGlob, p: &str) -> bool { g.matches(p) }
    skip:
      - path: "crates/acdd-code/src/spectrum/lint/catalog/sample.rs"
        code: |
          use acdd_core::path_policy::glob_matches;
          pub fn outside_arch(g: &str, p: &str) -> bool { glob_matches(g, p) }

- id: ARCH-DELTA-NO-SOURCE-IO
  invariant: INV-DELTA-NO-SOURCE-IO
  severity: error
  kind: forbid_dependency
  from:
    paths: ["crates/acdd-code/src/store/writer/delta*.rs"]
  to:
    external_symbols: ["std::fs", "acdd_core::fs::confined_io::read_confined_utf8", "acdd_core::fs::confined_io::open_confined", "VerifiedSourceCache"]
  message: "Delta relinking and frontier logic consume stored facts and indexes and never open workspace source files"
  fix: "Extend the parser-owned fact producer in crates/acdd-code/src/languages/ and read the stored fact in delta instead of opening source."
  examples:
    fail:
      - path: "crates/acdd-code/src/store/writer/delta.rs"
        code: |
          use std::fs;
          pub fn bad() { let _ = fs::read_to_string("a"); }
    pass:
      - path: "crates/acdd-code/src/store/writer/delta.rs"
        code: |
          pub fn good(facts: &[u8]) -> usize { facts.len() }
    skip:
      - path: "crates/acdd-code/src/pipeline/cold.rs"
        code: |
          use std::fs;
          pub fn allowed() { let _ = fs::read_to_string("a"); }

- id: PERF-L2-HOTPATH-NO-SHRINK-TO-FIT
  severity: warn
  kind: ast_pattern
  from:
    zones: [index]
    languages: ["rust"]
  ast_pattern: "$VEC.shrink_to_fit()"
  include_tests: false
  message: "Avoid shrink_to_fit reallocations on indexed fact buffers"

- id: ARCH-L2-NO-RAW-NODE-DETAILS-INDEX
  severity: error
  kind: ast_pattern
  from:
    zones: [index]
    languages: ["rust"]
  ast_pattern: "$NODE.details[$KEY]"
  include_tests: false
  message: "Prefer typed TypedFacts / NodeSemanticEntry / NodeDetailKey projections over raw node.details[key] indexing"
```

## Query Projections: Governance, Enclosing Symbols, and Federated Search

- **File governance & overview zones (`spectrum/lint/catalog/rules.rs`, `store/reader/inspect.rs`, `store/reader/search.rs`, `spectrum/traversal/test_discovery.rs`)**: governance, overview, federated rule/config search, and file-domain analysis never read lint configuration from the code map: the host passes its live resolved lint configuration into each entry point (`preload_governance`, `OverviewOptions::lint`, `FederatedSearch::lint`, `AnalyzeRequest::lint`, `enforced_invariant_ids`), and a caller that passes none gets governance-free output. Only zone definitions are part of the index identity, so editing lint rules, settings, or allow entries never forces a reindex while the lint gate proof still goes stale through the live lint digest. `preload_governance` / `PreloadedGovernance` reuses the canonical validated `spectrum/lint/catalog/rules.rs` loader once per read boundary, batching file languages, direct `INV-*` invariants, and transitive verified `calls` covering `test_case` targets (via `spectrum/traversal/test_discovery.rs`) across all requested paths with `json_each` in a constant number of SQL statements, and serving `cached_summary` (with workflow `protected_paths` via `WorkspacePathPolicy::is_protected_path`). `overview_with_options` projects workspace-wide configured `lint_zones` and all validated `active_rules` directly, whereas `overview_for_path` evaluates applicable zones and rules over real indexed files in the requested scope.
- **Compiled capability (`ENGINE_SCHEMA_VERSION = 23`)**: the writer records `compiled_capability` (compiled language profiles) and integer `ENGINE_SCHEMA_VERSION = 23` in code-map metadata. The strict reader refuses an index with a different capability or schema version, and the writer rebuilds it cold. Lint contracts and evaluators are always compiled into `acdd-code` (see [ADR 0016](../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md)).
- **Batched enclosing-symbol lookup (`store/reader/inspect.rs`)**: `batch_enclosing_ranges` resolves innermost enclosing symbols for arbitrary `(start_line, end_line)` ranges (whole-range-first with start-line fallback and disambiguated selectors) in a single SQLite query per file.
- **Batched `inbound_callers` & federated search (`store/symbols/search/`)**: `search_with_options` (when `!exact`) and `search_results_with_navigation` (when `!exact && include_pulse`, delegating through `search_federated(SearchScope::Code)` to `search_code_with_navigation`) attach batched distinct `inbound_callers` counts via one `json_each` query over `edges`; exact and `include_pulse=false` paths skip both caller-count queries and `edges`-backed graph ranking. `search_federated` validates and normalizes workspace-relative paths once before dispatch, fans out across `SearchScope` (`code`, `docs`, `rules`, `config`, `all`) with generation-fenced pagination, applies literal path filtering in docs before ranking/counting/paging, and derives scoped config zones strictly from the admitted file inventory.
