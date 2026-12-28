---
title: "Language Engine Modularity and Extensibility Contracts"
doc_type: architecture
---

# Language Engine Modularity and Extensibility Contracts

## Architecture Overview

ContextUnity ACDD separates code parsing, AST fact extraction, cross-file symbol linking, and storage graph generation into modular, decoupled layers.

```text
crates/acdd-index/src/
├── ast/                    # Tree-sitter extraction and relation facts
├── languages/
│   ├── mod.rs              # Layer 2 facade: LanguageProfile, LanguageFileState, SyntaxGrammarSpec
│   ├── support/            # Shared syntax extraction & value-flow helpers
│   │   ├── mod.rs
│   │   ├── c_family.rs
│   │   └── value_flow_core.rs # ScopeFrameFlags, ScopeState, ValueFlowCollectorCore, GenericScopeAnalysis
│   ├── template.rs         # Shared byte-preserving template masker
│   ├── markup/             # Markup and data profiles discovered by build.rs (family directory, no mod.rs)
│   │   ├── html/           # HTML extraction and configured request attributes
│   │   │   ├── mod.rs
│   │   │   ├── javascript.rs   # Embedded JavaScript islands
│   │   │   └── request_attributes.rs # Manifest-driven HTML request operation
│   │   ├── vue/            # Vue grammar and template extraction
│   │   │   ├── mod.rs
│   │   │   ├── setup_facts.rs
│   │   │   └── template.rs
│   │   └── css.rs, json.rs, proto.rs, toml.rs, yaml.rs # Style, data, and schema profiles
│   ├── programming/        # Programming-language profiles discovered by build.rs (family directory, no mod.rs)
│   │   ├── python/         # Python profile extraction
│   │   │   ├── mod.rs
│   │   │   ├── dependencies.rs # Python package dependency extraction
│   │   │   ├── logging_factories.rs # Finite logging.getLogger factory eligibility
│   │   │   └── value_flow/     # Python value-flow, annotations, and TYPE_CHECKING analysis
│   │   ├── rust/           # Rust profile extraction, registrations.rs, cli_registration.rs, value_flow/, macros/
│   │   ├── typescript/     # TypeScript/JavaScript profile extraction
│   │   ├── bash.rs         # Default shell profile on SyntaxGrammarSpec
│   │   └── go.rs, java.rs, kotlin.rs, csharp.rs, php.rs, ruby.rs, c.rs, cpp.rs # Tier-2 declarative profiles
│   ├── manifests/          # Typed framework rule data, ActivationCondition & manifests/{rust,python,typescript,web}/; build_manifest.rs and toml_manifest.rs dependency traversal
│   ├── dependency_registry/ # Modular ManifestParser plugins, Ecosystem, & framework rules
│   │   ├── mod.rs
│   │   ├── parser.rs       # ManifestParser trait, MANIFEST_PARSERS, ModulePrefix
│   │   ├── registry.rs     # DependencyRegistry, its dependency and framework-context queries
│   │   ├── collect.rs      # Manifest collection and framework manifest loading
│   │   ├── framework_packs.rs # Scoped type-flow policy preparation and component pack helpers
│   │   └── parsers/        # Per-ecosystem parsers (cargo, npm, python, go, jvm, php, csharp, ruby, c_cpp)
│   └── registries/         # JavaScript package and TypeScript path registries
└── linker/                 # Shared graph construction and dispatch (`mod.rs`)
    ├── traits.rs
    ├── framework_relations.rs
    ├── resolution/
    │   ├── mod.rs          # Per-file resolver and phase order
    │   ├── imports.rs
    │   ├── framework_projections.rs
    │   ├── value_flow_phase/
    │   └── documentation.rs
    ├── semantic_context/
    │   └── components.rs
    ├── value_flow/
    ├── value_flow/initialize.rs
    ├── python/             # Python receiver, resolution, semantic context, and flow
    ├── rust/               # Rust resolution support, forwarding, cli_dispatch, semantic context, and flow
    ├── javascript/         # JavaScript-family CommonJS bindings and resolution
    ├── typescript/         # TypeScript resolution and semantic context
    ├── vue/                # Vue resolution, semantic context, and value flow
    └── html/               # HTML relation, script, and template linking
```

## Extensibility Contracts

### 1. `LanguageProfile`
Encapsulates language-specific discovery and AST extraction:
- File extensions and filename patterns.
- Comment syntax and token boundary rules.
- Grammar definitions and Tree-sitter query conventions.
- Extraction of declarations (functions, methods, classes, types, interfaces).

### 2. `TemplateMasker`
Preprocesses mixed template syntax before the HTML or embedded JavaScript parser runs:
- Replaces `{% ... %}`, `{{ ... }}`, and `{# ... #}` bytes with spaces while retaining newline bytes and exact offsets.
- Reports original tag content and line to HTML extraction so `include` and `extends` remain structural references.
- Lets Vue extract interpolation references from original source spans between DOM nodes, including spans that the masked HTML parser omits as whitespace.
- Returns the borrowed source without a byte scan when no template marker is present.

### 3. `LanguageLinker`
Decouples language-specific import and receiver resolutions from the core SQLite graph builder:
- Import resolution (e.g. Python `__init__.py` re-export chains, TypeScript `tsconfig.json` path mapping, Rust `use crate::` paths).
- Receiver inference (method binding on class instances, struct instances, or prototypes).
- Standard library and external package classification, ensuring third-party symbols are properly marked `external_origin` rather than leaking into `unresolved`.
- Framework semantics come from typed `FrameworkManifest` data consumed by finite operations. Bundled tables live under `crates/acdd-index/src/languages/manifests/{rust,python,typescript,web}/`, discovered recursively at build time by `build_manifests.rs`, and embedded in the binary. Workspace manifests load from `.acdd/frameworks/` and are available in their workspace. They merge project rules before bundled rules by default or with `extend: true`; `replace: true` selects the project table alone. Unknown top-level fields are rejected, so manifests cannot add opaque legacy string sections. Typed AST rules compile into grammar-specific `RuleIR` candidates; class receivers retain their borrowed linker rule lookup, and `semantic_rules` facts join through the shared linker. See [Framework manifests](../reference/framework-manifests.md) for authoring and language-extension guidance.
- `DependencyRegistry` (`crates/acdd-index/src/languages/dependency_registry/`) owns workspace dependency discovery via `ManifestParser` (`MANIFEST_PARSERS`), `ModulePrefix` extraction, and framework-manifest loading. JavaScript package metadata and TypeScript path mappings live in `languages/registries/`; Python dependency declarations are extracted in `python/dependencies.rs`. `LanguageProfile::manifest_filenames` continues to describe external package metadata inputs. `ProfileLinker::linker(&self)` binds each `LanguageProfile` to its crate-private `LanguageLinker` (defaulting to `GENERIC_LINKER`), and `FileContext.state` stores typed `LanguageFileState`.

### 4. Three-Tier Language Architecture
Languages and extensions decompose into three explicit tiers:
- **Tier 1 (Declarative `SyntaxGrammarSpec`)**: Typed mappings (`DeclarationRole`, `ImportKind`, `CallForm`, `Visibility`) alongside `typed_bindings`, `constructors`, `member_calls`, `heritage`, and `conditionals` selectors compiled once into `CompiledSyntaxGrammar` supply structural language support. Explicit unknown selectors fail through the parser error result; they never dispatch as kind zero.
- **Tier 2 (Single-Pass AST Extractor & `ValueFlowCollectorCore`)**: `SinglePassExtractor` creates declaration identities on entry, accumulates body bindings and value flow during a shared DFS via `ValueFlowCollectorCore` / `GenericScopeAnalysis` (`ScopeState` / `ScopeFrameFlags`), and finalizes each owner on exit through a `ScopeFrame` stack. Nested owner frames retain their own summaries.
- **Tier 3 (Polyglot Semantic Linker)**: Deep language-specific member index construction, C3 inheritance resolution, and cross-layer framework relation composition.

The shared body traversal replaces recursive declaration-body binding, value-flow and final-return collectors. Occurrence-local conservative import and template-loader proofs may revisit lexical syntax. TypeScript's returned-object proof may inspect its enclosing function to establish same-object receiver metadata. These queries do not produce body summaries or replace scope-exit analysis. TypeScript module-alias preparation and DOM processing remain separate. This boundary does not claim that every parser operation visits every node only once. Tree-sitter query experiments remain opt-in research outside default indexing.

## Framework data boundary

> [!IMPORTANT]
> Invariant: Framework semantics belong to validated manifest data. Production code has no framework-specific branches keyed by framework IDs, package names, namespaces, API spellings, constructors, decorators, keywords, attributes, or directory names. The registry discovers pack identity from manifest files; generic operations apply the selectors and activation configured in typed rules.
> - INV-FRAMEWORK-DATA-BOUNDARY: Keep framework API identities, receiver families, keyword and attribute names, directory conventions, and activation rules in typed `FrameworkManifest` tables rather than hardcoded Rust parser/linker branches. [`named_kind`](../../crates/acdd-index/src/languages/manifests/mod.rs)

## Single-Owner and Modularity Invariants

> [!IMPORTANT]
> Invariant: Shared infrastructure, validation, Git execution, surface compatibility, and graph hygiene have canonical single owners across the workspace.
> - INV-SINGLE-OWNER: Shared workspace configuration (`acdd_core::config`), error taxonomy (`acdd_core::errors`), path confinement and brace-aware glob matching (`acdd_core::{fs, path_policy}`), advisory locking (`acdd_core::platform::lock`), system/telemetry primitives (`acdd_core::{platform::{sys, telemetry}, format}`), lint contracts and configuration (`acdd_lint`, [ADR 0016](../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md)), and `validate`/`WhenExpr` (`acdd_state`) have one canonical owner with zero downstream duplicates. [`glob_matches`](../../crates/acdd-core/src/path_policy.rs) [`load_adapter`](../../crates/acdd-core/src/config/loader.rs)
> - INV-LIMITS-SINGLE-OWNER: Operational query-budget classes (`LiveEditPulse`, `Interactive`, `AstSearch`, `WorkspaceScan`), SQLite `busy_timeout` values, file-lock timeouts and polls, and AST parse/search/evaluation deadlines have one canonical leaf owner in `acdd_core::contracts::limits`; fenced production paths forbid raw `QueryBudget::new`, legacy limit constants (`SCORE_QUERY_BUDGET_SECS`, `SECONDARY_LOCK_TIMEOUT`, `SECONDARY_LOCK_POLL_INTERVAL`), `Duration::from_*` inside `QueryBudget::with_duration`, raw numeric `PageRankConfig.budget`, raw numeric AST/edit-pulse/lock deadlines, and numeric `busy_timeout` literals (`tests/commitment_integrity`). [`QueryBudgetClass`](../../crates/acdd-core/src/contracts/limits.rs)
> - INV-QUERY-BUDGET-INHERITANCE: Nested queries inherit the active outer deadline and class on the same connection via `QueryBudget::inherit_or` instead of shrinking to `Interactive` (2s). `WorkspaceScan` (60s) covers `acdd lint` (propagated into spawned worker lanes) and `acdd score` / `AnalyzeMode::Score` (including `acdd query analyze --mode score`); interactive MCP/CLI point queries and all non-score `acdd query analyze` modes (including the ADR 0012 SQL sandbox in `AnalyzeMode::Summary`) stay `Interactive` (2s). [`inherit_or`](../../crates/acdd-index/src/db/paging.rs)
> - INV-BUDGET-DIAGNOSTIC-HONEST: `IndexError::OperationInterrupted` carries typed active budget metadata populated from `QueryBudget::check` and drop telemetry without misattributing external `progress_handler` cancels, and `budget_exhaustion_hint` renders the actual duration (`0ms`, `500ms`, `2s`, `60s`) for CLI and MCP without string parsing. [`budget_exhaustion_hint`](../../src/state_bridge/code_domain/command.rs)
> - INV-FILE-ROLE-SINGLE-OWNER: Every test, bench, archive, generated, and documentation decision goes through `acdd_core::file_roles::FileRoleClassifier` (one case policy; declared `file_roles:` patterns, framework `test_context_paths`, and documentation roots as inputs; declared `production` wins over built-in conventions). The index persists the role as `files.file_role` at ingest, `files.is_test` and `nodes.is_test` (syntax evidence OR role) derive from it, and lint, analysis, reader, and `acdd-state` budget consumers read the persisted columns, calling `classify_path` only for live paths without a `files` row. [`FileRoleClassifier`](../../crates/acdd-core/src/file_roles.rs)
> - INV-CANONICAL-WALK-OWNER: Directory walks and gitignore-syntax matching (sensitive policies, search globs) are built only by `acdd_core::fs::walk` and `acdd_index::scanner`; no other module constructs `ignore` walkers, gitignore, or override matchers (`ARCH-WALK-SINGLE-OWNER` in `.acdd/lint/rules.yaml`). Every workspace file walk, including the host `state_bridge` collection and digest walkers, goes through [`workspace_files_ignoring`](../../crates/acdd-core/src/fs/walk.rs) and `should_skip_walk_dir` (`ARCH-WALK-SINGLE-OWNER` also confines `walkdir` to `acdd_core::fs::walk` and the scanner; `ARCH-READ-DIR-WALK-SINGLE-OWNER` confines stack-driven `read_dir` walks to the spec and workflow-ref owners). [`workspace_files`](../../crates/acdd-core/src/fs/walk.rs) [`PathPatterns`](../../crates/acdd-core/src/fs/walk.rs)
> - INV-CANONICAL-PATH-NORMALIZATION: Workspace-relative path and pattern normalization goes through `acdd_core::path_policy`; production code does not hand-roll `trim_start_matches("./")` prefix trimming (`ARCH-PATH-NORMALIZE-SINGLE-OWNER`). [`normalize_rel_path`](../../crates/acdd-core/src/path_policy.rs) [`normalize_rel_path_or_root`](../../crates/acdd-core/src/path_policy.rs)
> - INV-NO-FS-TESTS-IN-CRATE-SRC: Filesystem and tempdir tests live in canonical `tests/` binaries; in `src/` and crate sources, inline tests included, only `acdd_core::fs` calls `std::env::temp_dir()`, only the `acdd-state` test-support harness uses `tempfile`, and `ScopedTempDir::create` is confined to its production owners (`acdd_core::{fs,git}`, `acdd_index` `db/reader/open.rs`, `acdd_state` `git_ops/{commit,exec,integrate,snapshot}.rs`, `usecases/queries.rs`, and `harness.rs`) (`ARCH-TEMPDIR-SINGLE-OWNER`, `ARCH-SCOPED-TEMPDIR-SINGLE-OWNER`). [`temp_dir_root`](../../crates/acdd-core/src/fs/temp.rs) [`RunHarness`](../../crates/acdd-state/src/harness.rs)
> - No cyclic self `dev-dependencies`: Zero workspace manifests declare cyclic `path = "."` self `dev-dependencies`; integration test binaries that require `test-support` (or `failpoints`) declare `required-features` in their Cargo manifest test entries, and verification scripts/CI pass `--all-features` or the matching `--features` flags so no test binary is silently skipped.
> - INV-GIT-SINGLE-OWNER: Raw `std::process::Command::new("git")` invocations are strictly confined to `crates/acdd-core/src/git/` (`acdd_core::git`); all downstream Git workflows in `acdd-state` and host `src/` route through `acdd_core::git`. [`git_command`](../../crates/acdd-core/src/git/exec.rs) `run_git_raw` is the single raw-output Git runner (`acdd-state` carries no duplicate).
> - INV-SURFACE-COMPATIBILITY: Preserve active CLI/MCP wire and DTO contracts and `ErrorCode` semantics without mirror `Mcp*` clone structs or duplicate `ClaimResp` Markdown renderers, while forbidding dead or test-only `pub` / `pub use` compatibility shims across internal workspace crates. [`render_claim_prompt_markdown`](../../crates/acdd-state/src/context/markdown/mod.rs)
> - INV-NO-DEAD-CODE-SHIMS: Ban `#![allow(dead_code, unused_imports)]`, `#[allow(dead_code)]`, `#[expect(dead_code)]`, legacy re-export shims (`src/core/*`, `src/db/*`), `>= 5`-line clones, `phantom_tested` dead code, `dead_tails`, `dangling_calls`, and opt-in `dead_tails.unused_public_api` violations. [`collect_dead_tails_with_root`](../../crates/acdd-index/src/db/traversal/dead_tails/mod.rs)
> - INV-BOUNDED-STRUCTURAL-COMPLEXITY: Production callables stay within ValueFlow extraction budgets (`syntax.fact_budget_exceeded`) and maintain unique intra-crate module-scope nominal type names (`syntax.intra_crate_type_homonym`; function-local types are exempt) bounded test files and test callables (`syntax.test_file_lines_exceeded`, `syntax.test_function_lines_exceeded`), with AST `cognitive_complexity` and `max_nesting_depth` recorded as `node.details` telemetry without fragmenting flat lookup tables or cohesive functions into single-use micro-helpers. [`run`](../../crates/acdd-index/src/db/lint/registry.rs)
> - INV-SPLIT-ALONG-DOMAIN-SEAMS: A change that touches a production file above `max_file_prod_lines` (800 lines warns; 1000 is the error ceiling) or a callable above the cognitive complexity limit (20) leaves that file or callable smaller or simpler, never larger. Split files along domain seams: move each cohesive cluster of mutually referencing symbols (a type with its methods, a DTO family, a pipeline stage) into its own module. Decompose complex callables into named domain steps. Never split by line count or into `helpers`, `utils`, or `partN` modules, and never extract single-use helpers that forward many parameters. Reject a split that introduces `shallow_module`, `pass_through`, or `wide_directory` warnings. When a file is large because of a few oversized callables, reduce their complexity instead of moving them. [`collect_file_prod_lines_violations`](../../crates/acdd-index/src/db/lint/syntax/file_lines.rs)
> - INV-FILE-DOMAIN-ANALYSIS: For any indexed production file, ACDD partitions its production symbols into domain clusters over intra-file graph edges (`calls`, `references`, `contains`, `implements`, `mutates`) after discounting hub symbols that would merge unrelated clusters. An oversized file is classified `multi_domain` (two or more non-trivial clusters, each a candidate module; a cluster is a connected component of at least two symbols, including a single contracted unit such as a type plus its impl, owning at least 15% of the file's lines measured as the union of its symbol ranges), `oversized_callables` (one cluster whose size comes from callables above the cognitive complexity limit), or `cohesive` (no domain seam found), never a third split outcome. The result is deterministic for a given index generation and is shared by `acdd query analyze --mode file_domains`, `code_map_analyze(mode="file_domains")`, and the `syntax.file_prod_lines_exceeded` diagnostic. [`classify_files`](../../crates/acdd-index/src/db/analyze/file_domains.rs)
> - INV-COMPLEXITY-ABSOLUTE-CEILING: `syntax.cognitive_complexity_exceeded` reports every production callable above the configured `max_cognitive_complexity_ceiling` regardless of the Git baseline (at the rule's configured severity, under the same rule id), while callables between the limit and the ceiling keep the growth-only ratchet. The full debt above the limit is listable without a Git baseline (`acdd lint --no-baseline`, `code_map_lint(no_baseline)`). [`report_cognitive_complexity`](../../crates/acdd-index/src/db/lint/syntax/cognitive.rs)
> - INV-DESIGN-DEPTH-LINTS: Built-in language-agnostic design-depth lints (`arch.design_depth.tangle`, `arch.design_depth.shallow_module`, `arch.design_depth.wide_directory`, `arch.design_depth.field_leak`, `arch.design_depth.over_wide_visibility`) evaluate exclusively over indexed SQLite graph facts and path dictionaries (excluding generated files and thin module stubs for `wide_directory` and `shallow_module`) with thresholds configured through the `settings:` mapping in `.acdd/lint/*.yaml` (declared options per rule id) and operator-managed `.acdd/lint/allow.yaml` baselines whose entries carry their own owner-accepted `reason`. `shallow_module` measures depth, not a free-function ratio: free functions and methods of a type declared in another file form the module surface once called from outside, a callable nothing outside calls (each private method included) is hidden depth once the module reaches it (through calls or references from its surface, unused public callables, interfaces, entrypoints, trait hooks, or module-level code, where a same-file unresolved reference reaches the callables it names only once its enclosing node is reached; an unreachable private method hides nothing, and an unused public callable hides depth only when another root reaches it), and methods of a type declared in the module (the declaration whose qualified name the method extends, never a same-named type) belong to that type's interface, as do declared entrypoints (any `entrypoint` category). A module whose outside callers all sit in one other module is a sole-caller split and is measured together with that module. `over_wide_visibility` shares the one public-surface fact load of `dead_tails.unused_public_api` and flags public items of any indexed language (persisted `is_public` fact plus package scope) whose every consumer sits inside the declaring package source root (re-export targets, signature-reachable types, entrypoints, trait members, and items consumed by sibling Cargo targets stay public). This repository enforces every design-depth, structural, duplicate, dead-tail, and cycle rule at `severity: error` with an empty `.acdd/lint/allow.yaml`. [`run`](../../crates/acdd-index/src/db/lint/registry.rs) [`RuleDecl`](../../crates/acdd-lint/src/settings/decl.rs)
> - INV-BUILTIN-RULE-PACK: Language-agnostic universal rules (`arch.design_depth.pass_through`, `arch.design_depth.test_only_param`, `syntax.cognitive_complexity_exceeded`, and the LN-002 design-depth lints) ship embedded in the binary with default thresholds, `fix` guidance, and `fail`/`pass`/`skip` example fixtures generated for the resolved settings only when `acdd lint eval` runs; one registry of built-in evaluators runs every built-in rule, live and in eval, and applies its resolved settings to the findings; repositories override thresholds, severity, invariant, or enablement of any embedded rule by exact ID under `settings:` in `.acdd/lint/*.yaml`; the defaults come from the one declaration set in `acdd-core`. [`embedded_universal_rules`](../../crates/acdd-index/src/db/lint/catalog/rules.rs) [`RuleSettings::rule`](../../crates/acdd-lint/src/settings/mod.rs) [`embedded_examples`](../../crates/acdd-index/src/db/lint/catalog/embedded_examples.rs) [`run`](../../crates/acdd-index/src/db/lint/registry.rs)
> - INV-AR003-CANONICAL-INVARIANT-AUTHORITY: Every architectural invariant has one canonical `INV-*` declaration in `docs/architecture/*.md` or `docs/adr/*.md` with verified symbol links (and `acdd-rule` blocks for machine-enforceable boundaries), while `**/AGENTS.md` files stay concise operational routers. [`enforced_invariant_ids`](../../crates/acdd-index/src/db/lint/catalog/rules.rs)

```acdd-rule
id: INV-GIT-SINGLE-OWNER
invariant: INV-GIT-SINGLE-OWNER
severity: error
kind: ast_pattern
from:
  paths: ["src/**", "crates/**"]
  exclude_paths: ["crates/acdd-core/src/git/**"]
  languages: ["rust"]
ast_pattern:
  any_of:
    - 'Command::new("git")'
    - 'std::process::Command::new("git")'
include_tests: false
examples:
  fail:
    - name: short
      path: "src/sample.rs"
      code: |
        pub fn f() { let _ = Command::new("git"); }
    - name: qualified
      path: "src/sample.rs"
      code: |
        pub fn f() { let _ = std::process::Command::new("git"); }
  pass:
    - path: "src/sample.rs"
      code: |
        pub fn g() -> usize { 1 }
  skip:
    - path: "crates/acdd-core/src/git/exec.rs"
      code: |
        pub fn owner() { let _ = Command::new("git"); }
```

Host transport and presentation callers (`src/cli`, `src/mcp`, `src/engine`) open the code-map through `WorkspaceServices` (`open_locked_codemap`, `open_or_rebuild_codemap`, `open_strict_readonly_codemap`). `src/mcp/server/admission.rs` is the MCP connection-cache owner and opens it directly. The MCP delta read (`src/mcp/tools/code_tools/read.rs`) takes its snapshot from the `state_bridge` owner (`open_strict_readonly_code_snapshot`, worktree first, primary checkout fallback), and `src/engine/guide.rs` takes its reader from its caller (`src/engine` cannot import `src/state_bridge` under `ARCH-ENGINE-PURE`); neither opens the code-map itself. `WorkspaceServices::open_or_rebuild_codemap` and `open_locked_codemap` resolve one code-map path. `src/state_bridge/**` is the composition root itself and is outside these rules.

Code, lint, query, and analyze requests from CLI and MCP share one transport-neutral `CodeCommand` layer (`src/state_bridge/code_domain/command.rs`), so index refresh, diff flags, and budget-exhaustion formatting have one owner. Built-in tool names and presentation titles come from the `acdd-core` `ToolId` and `PresentationKey` enums beside `SubsystemId` (`crates/acdd-core/src/subsystems.rs`); only registration tables spell literal names. `WorkspaceServices::load_adapter` is the host adapter loader and `acdd_index::scanner::load_adapter` the zone-bound one; `Server::load_adapter` no longer exists.

```acdd-rule
id: ARCH-TRANSPORT-USE-CODE-COMMAND
severity: error
kind: ast_pattern
from:
  paths: ["src/cli/**", "src/mcp/**"]
  languages: ["rust"]
ast_pattern:
  any_of:
    - "$READER.query_with_path_options($$$ARGS)"
    - "$READER.analyze_with_path_options($$$ARGS)"
    - "$READER.impact_with_path_options($$$ARGS)"
    - "evaluate_lint($$$ARGS)"
include_tests: false
message: "CLI and MCP code, query, analyze, impact, and lint requests dispatch through CodeCommand instead of calling the reader directly"
fix: "Build the matching CodeCommand variant and call CodeCommand::execute, which owns index refresh, diff flags, and budget-exhaustion formatting."
examples:
  fail:
    - name: query
      path: "src/cli/sample.rs"
      code: |
        pub fn bad(reader: &Reader, q: &Query) { let _ = reader.query_with_path_options(q); }
    - name: impact
      path: "src/mcp/sample.rs"
      code: |
        pub fn bad(reader: &Reader, q: &Query) { let _ = reader.impact_with_path_options(q); }
    - name: lint
      path: "src/cli/sample.rs"
      code: |
        pub fn bad(conn: &Conn, request: &Request) { let _ = evaluate_lint(conn, request, None); }
  pass:
    - path: "src/cli/sample.rs"
      code: |
        pub fn good(env: &Env, reader: &Reader, cmd: CodeCommand) { let _ = cmd.execute(env, reader); }
  skip:
    - path: "src/state_bridge/code_domain/command.rs"
      code: |
        pub fn owner(reader: &Reader, q: &Query) { let _ = reader.query_with_path_options(q); }
```

```acdd-rule
id: ARCH-TRANSPORT-USE-WORKSPACE-LOAD-ADAPTER
invariant: INV-WORKSPACE-SERVICES-SINGLE-OWNER
severity: error
kind: ast_pattern
from:
  paths: ["src/cli/**", "src/mcp/**"]
  languages: ["rust"]
ast_pattern:
  any_of:
    - "acdd_core::config::load_adapter($$$ARGS)"
    - "config::load_adapter($$$ARGS)"
    - "acdd_index::scanner::load_adapter($$$ARGS)"
    - "scanner::load_adapter($$$ARGS)"
    - "acdd_index::scanner::load_adapter_with_lint($$$ARGS)"
    - "scanner::load_adapter_with_lint($$$ARGS)"
include_tests: false
message: "CLI and MCP load the workspace adapter through WorkspaceServices instead of the core or scanner loaders"
fix: "Call WorkspaceServices::load_adapter (or Server::adapter_for in MCP), the zone-bound host adapter loader."
examples:
  fail:
    - name: core_loader
      path: "src/cli/sample.rs"
      code: |
        pub fn bad(root: &std::path::Path) { let _ = acdd_core::config::load_adapter(root, None); }
    - name: scanner_loader
      path: "src/mcp/sample.rs"
      code: |
        pub fn bad(root: &std::path::Path) { let _ = scanner::load_adapter_with_lint(root, None); }
  pass:
    - path: "src/cli/sample.rs"
      code: |
        pub fn good(root: &std::path::Path) { let _ = WorkspaceServices::load_adapter(root, None); }
  skip:
    - path: "src/state_bridge/services.rs"
      code: |
        pub fn owner(root: &std::path::Path) { let _ = acdd_index::scanner::load_adapter_with_lint(root, None); }
```

```acdd-rule
id: ARCH-NO-RAW-TOOL-NAME-LITERALS
severity: error
kind: ast_pattern
from:
  paths: ["src/cli/**", "src/format/**"]
  languages: ["rust"]
ast_pattern:
  any_of:
    - '"acdd_search"'
    - '"acdd_read"'
    - '"acdd_guide"'
    - '"acdd_state"'
    - '"acdd_claim"'
    - '"acdd_verify"'
    - '"acdd_submit"'
    - '"acdd_blackboard"'
    - '"code_map_overview"'
    - '"code_map_inspect"'
    - '"code_map_impact"'
    - '"code_map_analyze"'
    - '"code_map_explain"'
    - '"code_map_query"'
    - '"code_map_lint"'
include_tests: false
message: "CLI and presentation code name built-in tools through ToolId instead of raw tool-name string literals"
fix: "Use the acdd-core ToolId variant (ToolId::as_str) or PresentationKey from crates/acdd-core/src/subsystems.rs."
examples:
  fail:
    - name: code_map
      path: "src/format/sample.rs"
      code: |
        pub fn bad() -> &'static str { "code_map_lint" }
    - name: acdd
      path: "src/cli/sample.rs"
      code: |
        pub fn bad(name: &str) -> bool { name == "acdd_claim" }
  pass:
    - path: "src/format/sample.rs"
      code: |
        pub fn good() -> &'static str { ToolId::CodeMapLint.as_str() }
  skip:
    - path: "src/mcp/sample.rs"
      code: |
        pub fn registration() -> &'static str { "code_map_lint" }
```

```acdd-rule
id: INV-WORKSPACE-SERVICES-SINGLE-OWNER
invariant: INV-WORKSPACE-SERVICES-SINGLE-OWNER
severity: error
kind: ast_pattern
from:
  paths: ["src/cli/**", "src/mcp/**", "src/engine/**"]
  exclude_paths: ["src/mcp/server/admission.rs"]
  languages: ["rust"]
ast_pattern:
  any_of:
    - "CodeMapReader::$OPEN($$$ARGS)"
    - "acdd_index::db::CodeMapReader::$OPEN($$$ARGS)"
    - "LockedCodeMapSession::$OPEN($$$ARGS)"
    - "acdd_index::db::LockedCodeMapSession::$OPEN($$$ARGS)"
include_tests: false
message: "Host callers open the code-map and its sessions through WorkspaceServices instead of constructing CodeMapReader or LockedCodeMapSession directly"
fix: "Call WorkspaceServices::open_locked_codemap, open_or_rebuild_codemap, or open_strict_readonly_codemap instead of CodeMapReader::open* or LockedCodeMapSession::open*."
examples:
  fail:
    - name: reader_short
      path: "src/cli/sample.rs"
      code: |
        pub fn bad(db: &std::path::Path, root: &std::path::Path) { let _ = CodeMapReader::open_locked(db, root); }
    - name: reader_qualified
      path: "src/cli/sample.rs"
      code: |
        pub fn bad(db: &std::path::Path, root: &std::path::Path) { let _ = acdd_index::db::CodeMapReader::open(db, root); }
    - name: session_short
      path: "src/cli/sample.rs"
      code: |
        pub fn bad(db: &std::path::Path, root: &std::path::Path) { let _ = LockedCodeMapSession::open_strict_readonly_snapshot(db, root, None); }
    - name: session_qualified
      path: "src/cli/sample.rs"
      code: |
        pub fn bad(db: &std::path::Path, root: &std::path::Path) { let _ = acdd_index::db::LockedCodeMapSession::open_strict_readonly_snapshot(db, root, None); }
  pass:
    - path: "src/cli/sample.rs"
      code: |
        pub fn good(services: &Services) { let _ = services.open_locked_codemap(); }
  skip:
    - path: "src/mcp/server/admission.rs"
      code: |
        pub fn owner(db: &std::path::Path, root: &std::path::Path) { let _ = CodeMapReader::open(db, root); }
```

```acdd-rule
id: INV-NO-DEAD-CODE-SHIMS
invariant: INV-NO-DEAD-CODE-SHIMS
severity: error
kind: ast_pattern
from:
  paths: ["src/**", "crates/**"]
  languages: ["rust"]
ast_pattern:
  any_of:
    - "#[allow(dead_code)]"
    - "#![allow(dead_code)]"
    - "#[expect(dead_code)]"
    - "#![expect(dead_code)]"
include_tests: false
examples:
  fail:
    - name: outer_allow
      path: "src/sample.rs"
      code: |
        #[allow(dead_code)]
        fn f() {}
    - name: inner_allow
      path: "src/sample.rs"
      code: |
        #![allow(dead_code)]
        fn f() {}
    - name: outer_expect
      path: "src/sample.rs"
      code: |
        #[expect(dead_code)]
        fn f() {}
    - name: inner_expect
      path: "src/sample.rs"
      code: |
        #![expect(dead_code)]
        fn f() {}
  pass:
    - path: "src/sample.rs"
      code: |
        pub fn g() -> usize { 1 }
```

```acdd-rule
id: ARCH-NO-ANY-DOWNCAST
severity: error
kind: forbid_dependency
from:
  paths: ["src/**", "crates/**"]
to:
  external_symbols: ["std::any"]
message: "Do not introduce runtime std::any::Any type erasure across production modules; use typed traits or enums"
```

```acdd-rule
id: ARCH-NO-PRIVATE-INTERFACES-ESCAPE
severity: error
kind: ast_pattern
from:
  paths: ["src/**", "crates/**"]
  languages: ["rust"]
ast_pattern:
  any_of:
    - "#[allow(private_interfaces)]"
    - "#![allow(private_interfaces)]"
    - "#[expect(private_interfaces)]"
    - "#![expect(private_interfaces)]"
include_tests: false
message: "Do not silence private_interfaces compiler warnings with #[allow(private_interfaces)] or #[expect(private_interfaces)]; keep pub(crate) internal traits private or expose typed wrappers"
examples:
  fail:
    - name: outer_allow
      path: "src/sample.rs"
      code: |
        #[allow(private_interfaces)]
        pub fn f() {}
    - name: inner_allow
      path: "src/sample.rs"
      code: |
        #![allow(private_interfaces)]
        pub fn f() {}
    - name: outer_expect
      path: "src/sample.rs"
      code: |
        #[expect(private_interfaces)]
        pub fn f() {}
    - name: inner_expect
      path: "src/sample.rs"
      code: |
        #![expect(private_interfaces)]
        pub fn f() {}
  pass:
    - path: "src/sample.rs"
      code: |
        pub fn g() -> usize { 1 }
```

```acdd-rule
id: ARCH-LANGUAGE-PROFILE-MUST-IMPLEMENT
severity: error
kind: must_implement
from:
  paths:
    - "crates/acdd-index/src/languages/programming/*.rs"
    - "crates/acdd-index/src/languages/markup/*.rs"
to:
  paths: ["crates/acdd-index/src/languages/profile/language_profile.rs"]
  symbols: ["LanguageProfile"]
```

Keep framework API identities, receiver families, keyword and attribute names,
directory conventions, activation conditions, and graph-relation mappings in
manifests. The generated bundle inventory binds filename-derived pack identities
to included data files; it does not implement pack behavior. Keep Vue syntax in its language profile and
place application-framework conventions in manifest rules.

Validate operation shapes, identifiers, target types, normal paths, and supported
language combinations. Read the particular attribute, path prefix, and callable
from the rule. Implement a missing generic operation in its admitted prerequisite
task with its own extraction, linking, persistence, and proof boundary. A pack
task changes data, domain tests, and affected documentation; extending its file
scope does not admit an engine extension.

Prove manifest causality through the real scanner, extractor, linker, and
persisted graph. Removing or replacing a rule removes its framework facts and
relations while ordinary language calls and imports remain. Renaming configured
API, attribute, keyword, and directory spellings together with the fixture
preserves equivalent results without production changes. Prove missing,
ambiguous, shadowed, and dynamic cases without guessed exact edges. Verify the
same facts and commitments after cold and incremental indexing, including rule
and activation changes. A source-spelling scan supplements these proofs.

Ordinary grammar read candidates remain available to the common resolver.
Framework member admission additionally proves association with an effective
configured factory result; it does not suppress unresolved ordinary reads.
Write-only assignment targets are not read candidates. Language-owned import,
enum, class and same-object resolution is preserved in embedded Vue grammar.

## Language resolution ownership

`semantic_context::LanguageMemberLookup` gives the shared resolver borrowed, read-only access to prebuilt `LanguageMemberIndex` state for Python, Rust, and TypeScript alongside shared class-member and inheritance indexing for Tier-2 object-oriented profiles. Each language index retains its own lookup rules; the shared resolution input does not carry one field per language, and reference linking does not rebuild indexes or perform per-reference database reads.

Rust namespace indexing also prepares one bounded forwarding index from existing `use` references and public export facts (covering file modules and scoped inline `ModuleDeclaration` nodes). Import resolution, package exports, and Rust member lookup share that index. Private parent bindings remain descendant-only, while public named bindings follow the existing export contract; conflicting candidates, cycles, and exhausted alias walks do not produce guessed exact targets. Root crate imports use the root manifest's normalized package or explicit library name only when the conventional `src/lib.rs` is indexed in that same manifest scope.

`framework_relations::compose` joins configured route, HTTP request-attribute, cross-file Rust `cli_dispatch`, and HTML template facts after ordinary reference resolution. It consumes indexed facts, owner sets, flow state, the dependency registry, language profiles, semantic context, and route nodes, then returns graph edges and coverage. The linker merges those results and applies its existing deterministic graph ordering.

## Bounded semantic resolution ownership

Python value flow currently joins direct identifier assignments from every explicit `if`/`elif`/`else` path. A missing `else` includes the incoming value; an unproven incoming value remains unknown. The shared reducer deduplicates by stable declaration identity, orders candidates deterministically, and widens the whole result when more than eight distinct local declarations are found. Other language-specific join syntax remains the responsibility of its language profile.

Exact receiver resolution and possible-target evidence remain separate outcomes. Candidate members use `possible_calls` with possible confidence and never become exact `calls` edges. Unknown alternatives remain incomplete; overflow past K=8 emits no truncated candidate prefix. These edges are persisted for navigation and included in inbound impact and removal assessments, while exact call counts continue to use only `calls`. The type-expression parser depth guard (eight), alias depth (default 64), reducer iteration limits, and candidate cardinality are independent bounds. These rules add no runtime evaluation and do not activate disabled language profiles.

## Documentation Invariants

- **Rust Code**: Standard Rustdoc (`///` with Markdown, `# Arguments`, `# Returns`, `# Errors`, `# Panics`). Every public trait, struct, enum variant, and method must have self-contained documentation explaining ownership, invariants, and performance complexity.
- **Python Code**: Google-style docstrings (PEP 257) with strict section typing (`Args:`, `Returns:`, `Raises:`).
