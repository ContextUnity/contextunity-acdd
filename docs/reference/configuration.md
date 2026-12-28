---
doc_type: api
title: Workspace configuration
---

# Workspace configuration

`acdd.yaml` is optional — without it, ACDD scans the workspace root and excludes standard build and cache directories. Run `acdd init` at the repository root to generate a starter `acdd.yaml`, `.acdd/workflows/default.yaml`, and `.gitignore` rules.

- **`--config <PATH>` (`ACDD_CONFIG`)**: overrides the path to `acdd.yaml`.
- **`--state-db <PATH>` (`ACDD_STATE_DB`)**: overrides the path to `.acdd/state.sqlite`.
- **Strict schema validation**: unknown YAML keys fail closed during `acdd validate` and adapter loading.

## Indexing scope

```yaml
preset: full
roots:
  - src
docs:
  - docs
specs:
  milestones:
    path: docs/milestones
    prefixes: [AC]
    digits: 3
  plans:
    path: docs/plans
    prefixes: [PLAN]
    digits: 3
workflows_dirs:
  - .acdd/workflows
specs_dirs:
  - .acdd/specs
lint_dirs:
  - .acdd/lint
frameworks_dirs:
  - .acdd/frameworks
state_store: sqlite://.acdd/state.sqlite
state_db: .acdd/state.sqlite
retain_traces: 20
ignore:
  - target
  - node_modules
linked_workspaces:
  - name: shared-library
    path: ../shared-library
    enabled: true
    roots:
      - src
    docs:
      - docs
```

### Core scope keys

- **`roots`**: relative directories or file paths scanned for compiled language symbols and Markdown/MDX docs (scan roots control indexing only, not language import roots).
- **`docs`**: relative directories or Markdown/MDX files indexed into searchable documentation sections; non-document files inside `docs` stay out of the code index.
- **`ignore`**: literal file or directory basenames excluded from scanning (not glob patterns).
- **Schema strictness**: `AdapterFile`, `LinkedWorkspaceConfig`, and `ScannerLimits` enforce `#[serde(deny_unknown_fields)]`, rejecting unknown or removed keys fail-closed with `ACDD_WORKFLOW_SCHEMA_INVALID`.
- **Default exclusions**: `.git`, `.acdd`, `target`, `node_modules`, `.venv`, `__pycache__`, `build`, `dist`, `coverage`, `.cache`, `.next`, `.nuxt`, `.svelte-kit`, `.pytest_cache`, `.mypy_cache`, `.ruff_cache`, `.gradle`, `.gitignore` rules, and symlinks.
- **Manifest discovery**: indexes package manifests inside admitted roots plus direct root manifests (e.g. `roots: [src]` still picks up root `Cargo.toml` or `package.json` up to `4 MiB`).

### File roles (`file_roles:`)

Every indexed path has one role (`production`, `test`, `bench`, `archive`, `generated`, `documentation`) decided by `acdd_core::file_roles::FileRoleClassifier` and persisted as `files.file_role`; all lint, analysis, reader, submit-budget, and host consumers report that role. Built-in conventions (ASCII case-insensitive): `test`/`tests`/`__tests__` directories, `tests.rs`, `test_*`, `*.test.*`, `*.spec.*`, `*_test.go`/`*_test.py`/`*_spec.rb` are tests; `benches`/`bench`/`benchmarks` directories are benches; `generated/` trees, `*.generated.*`, `*.gen.*`, `*.min.js`, `*.min.css`, minified content shape (long lines or extreme character density), and protobuf/designer outputs are generated; an `archive` directory under a documentation root (`docs:` entries and spec collection paths) is archived; Markdown/rst/adoc files and anything under a documentation root are documentation. `src/foo_tests.rs` and `src/archive/mod.rs` are production, and `requirements.txt` is not documentation.

```yaml
file_roles:
  production: [src/protocol/test/encoder.rs, src/handwritten.gen.ts]
  test: [spec_support, "*_fixture.rs"]
  generated: [src/stubs]
```

- **`production`**: paths that are production code even when a built-in test, bench, or generated convention matches; it wins over those conventions (documentation roots still win over it).
- **`test`**: extra test paths, merged with the framework manifest `test_context_paths`.
- **`generated`**: extra generated-file paths.
- Patterns are a directory (or exact path) matched on whole path segments, or a `prefix*suffix` name pattern. The section is optional, rejects unknown keys, and is part of the index policy, so editing it triggers a cold rebuild.
- `nodes.is_test` is the syntax evidence (`#[test]`, `#[cfg(test)]`, test runners) OR the file role, so a framework test path marks its symbols as test code in every query.

### Specification configurations (`specs:`, `specs_dirs:`)

`specs:` (`SpecConfig`) defines named collections for Git-tracked (or gitignored) Markdown specifications (`milestones` and `plans` by default, plus optional `memories` or declarative custom schemas such as `retrospectives`):

- **`path` / `paths`**: normalized relative directory (or confined globs). Unignored overlaps across configurations fail closed; a child collection inside an ignored subdirectory of a parent collection (for example `docs/memories/.retro` under `docs/memories`) is allowed because their active file sets are disjoint.
- **`ignore`**: optional list of excluded directory/file entry names; defaults to `["archive", ".*", "README.md", "AGENTS.md", "CLAUDE.md"]`. Honored uniformly by `acdd-spec` discovery and `DocsDomainProvider` lenses.
- **`base`**: optional single-hop built-in base (`contract` default, or `memory`). Rules in `memory` specs support an optional `symbols: [...]` list alongside `scope:` for hunk-exact diff-aware ranking.
- **`ref`**: optional external spec schema file resolved from `specs_dirs:` (default `[".acdd/specs"]`) via the shared confined `<name> | <path>[:<sha256_prefix>]` resolver (for example `ref: retrospective` pointing to `.acdd/specs/retrospective.yaml`).
- **`fields` / `items`**: optional `SchemaDef` validation for Spec frontmatter and named `### <item>: <ref>` collections.
- **`prefixes`**: allowed ID prefixes for files in that configuration (e.g. `[AC]`, `[PLAN]`, `[RETRO]`).
- **`digits`**: numeric ID zero-padding width (`1..=16`, default `3`, producing `AC-001-...md`).
- **`workflow`**: optional default `WorkflowDef` name or path applied when starting specs from this configuration (unknown or removed keys fail closed via `#[serde(deny_unknown_fields)]`).
- **`roadmap`**: boolean (`true` by default on `contract`, `false` on `memory`) controlling default inclusion in `acdd roadmap`.
- **Discovery**: `acdd draft <spec> <slug>` allocates the next free ID, and `acdd roadmap` scans all configured entries to compute cross-spec dependency waves.

### Roadmap display configuration (`roadmap:`)

Configure CLI `acdd roadmap` presentation defaults alongside `response:`:

```yaml
roadmap:
  color: auto            # auto | always | never (honors NO_COLOR)
  badges: [status, readiness]
  group_by: wave         # wave | spec | <field>
```

### Linked workspaces (`linked_workspaces:`)

Federate sibling repositories into the same code and documentation graph:

- **`name`**: unique non-empty logical workspace identifier (`acdd validate` rejects empty or duplicate names).
- **`path`**: existing directory path (missing, non-directory, or symlink-escaped targets fail validation). Relative paths resolve against the primary worktree root when loaded from a linked Git worktree, with no existence fallback to the linked checkout; symlink and confinement checks run against that same anchor root. When the primary checkout cannot be resolved (for example, bare common directories, linked worktrees of a `--separate-git-dir` repository, or damaged `.git` pointers), resolution falls back to the loaded checkout root. Because of the primary-anchor rule, a relative path that stays inside the checkout also resolves to the primary checkout's directory (read-only relative to the linked worktree). Package-manager path resolution (such as `uv` or Cargo workspaces) is outside the scope of `linked_workspaces`.
- **`enabled`**: boolean toggle (`true` by default when omitted; `false` skips the workspace).
- **`lint`**: boolean toggle (`false` by default when omitted; when `false`, linked files stay indexed for `get_doc`, `acdd_search(scope="docs")`, `code_map_*`, and `acdd-rule` discovery while `acdd lint` suppresses diagnostics originating inside that linked workspace; set `true` to lint linked files).
- **`roots` / `docs` / `ignore`**: per-workspace scan scope; a linked entry does not inherit the target repo's own `acdd.yaml`.
- **Refresh behavior**: MCP reads auto-refresh when linked files change; CLI queries refresh when you run `acdd build` or `acdd delta`.

### Configuration digest isolation (`adapter.digest`)

Changing workflow, state, or output formatting settings does **not** trigger a cold rebuild of `.acdd/code-map.sqlite`:

- **Rebuilds the code index**: `roots`, `docs`, `ignore`, `sensitive`, `limits`, `linked_workspaces`, `owners`, `aliases`, `lint_dirs`, the **zone definitions** in `.acdd/lint/*.yaml`, and `adapter_version`. Only zones enter the index identity, because they shape indexed facts.
- **Never rebuilds the code index**: lint `rules`, `settings:`, and `.acdd/lint/allow.yaml` entries (hosts resolve them live from the files and pass the resolved lint configuration to every lint, governance, and file-domain entry point; the code map never persists or reads them, and a caller that supplies none gets governance-free output). They still invalidate the lint gate proof through the live lint digest. Also never rebuilding: `specs` (and its `workflow`, `prefixes`, `digits`, `roadmap`), `specs_dirs`, `workflows_dirs`, `roadmap`, `state_db`, `retain_traces`, `modules`, `preset`, `response`, and `debug`.
- A code map written before this identity change carries the full lint configuration in its identity and is rebuilt once on open; it is not migrated. The checkout adapter reader (`load_checkout_adapter`, used by roadmap and dependency resolution) drops the removed top-level `architecture:` and `profiles_dirs:` keys instead of failing on them, and never loads `.acdd/lint`.

### Architectural zones, rules, and built-in rule settings (`lint_dirs:` & `.acdd/lint/*.yaml`)

Architectural zones, static `ArchRuleSpec` boundary rules, and the `settings:` mapping for built-in rules live in external YAML files under `lint_dirs:` (default `[".acdd/lint"]`; every `*.yaml` file except `allow.yaml` is loaded and merged deterministically with fail-closed duplicate-zone/rule/settings checks; inline `architecture:` in `acdd.yaml` is rejected by strict schema validation):

```yaml
# .acdd/lint/settings.yaml
settings:
  dead_tails.unused_public_api:
    enabled: true
  syntax.file_prod_lines_exceeded:
    enabled: true
    max_file_prod_lines: 800
    max_file_prod_lines_error: 1000
  syntax.cognitive_complexity_exceeded:
    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY
    max_cognitive_complexity_ceiling: 60
  arch.design_depth.tangle:
    max_members: 7
  arch.design_depth.test_only_param:
    enabled: false
zones:
  core: ["crates/acdd-core/src/**"]
  state: ["crates/acdd-state/src/**"]
rules:
  - id: INV-CORE-LEAF
    invariant: INV-CORE-LEAF
    severity: error
    kind: forbid_dependency
    from: { zones: ["core"] }
    to: { zones: ["state"], external_symbols: ["rusqlite"] }
  - id: ARCH-ACYCLIC-CORE
    severity: error
    kind: forbid_cycles
    from: { zones: ["core"] }
    depth: 2
```

- **`settings`**: the one place to configure built-in rules. A mapping keyed by exact built-in rule id (the closed set declared in `acdd-core`; see [built-in lint rule IDs](mcp-tools.md#built-in-lint-rule-ids)). Each entry takes the common settings `enabled`, `severity` (`warn` or `error`), and `invariant` (binds the rule to an `INV-*` so `enforced_invariant_ids` marks it `[ENFORCED]`) plus the rule's named options and optional `examples` (see Examples for built-in rules below). Defaults and bounds come from the rule declaration; integer options take `1..=1000000` (`1..=1000` for the cognitive complexity options; percentage options such as `min_similar_percent` take `0..=100`). `enabled`, `severity`, and `invariant` are one common-settings type, decoded and validated the same way in `settings:` entries, `.acdd/lint` rule entries, and `acdd-rule` blocks: an explicit `null` or a wrong-typed value fails with the same message in all three. One built-in id may be configured in only one lint file. A key that is not a built-in id (a typo, a `.acdd/lint` rule id, or an `acdd-rule` block id) fails `acdd validate` and every lint configuration load with the list of built-in ids; repository rules carry `enabled` (default `true`), `severity`, and `invariant` in their own entry instead. Unknown options, wrong types, out-of-bounds values, and violated constraints (`max_file_prod_lines_error >= max_file_prod_lines`, `max_cognitive_complexity_ceiling >= max_cognitive_complexity`) fail closed naming the rule and option. `acdd lint --list-rules` (CLI, MCP `code_map_lint` `list_rules`) shows each embedded rule's effective values (`enabled`, `severity`, `invariant`, and every option, including empty lists) and the lint file that overrides them; `disabled_rules` is one list of `{id, source}` entries: `source` is the lint file that disabled a built-in rule, or the declaring `path:line` of a disabled `.acdd/lint` rule or `acdd-rule` block, and is omitted for a rule that is off by declaration. The loader records the declaring file and line of every `.acdd/lint` rule and zone (`rule_sources` and `zone_sources` on the loaded architecture), so lint findings, `docs.duplicate_rule_id`, `UNMATCHED_RULE_SELECTOR` warnings, `docs.unused_arch_zone`, and the catalog `source` name `.acdd/lint/<file>.yaml:<line>`. Lines come from the same YAML parser that loads the file, so every rule entry and zone key reports its own start line in block and flow layouts alike (inline, multiline, next-line, and root flow collections, quoted or escaped keys, aliases); a block entry whose `-` stands alone reports the line its mapping starts on. Only an entry without its own position falls back to the enclosing `rules:` or `zones:` key line, or line 1 without that key, and only a programmatic configuration without recorded sources shows `lint configuration`. Rules inside one `acdd-rule` block report their own entry start line the same way; a single-mapping block (one rule, whatever nested keys it carries) reports `fence_line + 1`.
  - **Options**: `syntax.file_prod_lines_exceeded` is opt-in (`enabled: true` requires `max_file_prod_lines`; optional `max_file_prod_lines_error`); `syntax.test_file_lines_exceeded` takes `max_test_file_lines` (default `1500`, test-role source files only) and `syntax.test_function_lines_exceeded` takes `max_test_function_lines` (default `500`, test callables); both are enabled by default at `warn`; `syntax.cognitive_complexity_exceeded` takes `max_cognitive_complexity` (default `20`) and optional `max_cognitive_complexity_ceiling` (callables above it are always reported regardless of the Git baseline; callables between the limit and the ceiling keep the growth-only Git ratchet); `arch.design_depth.tangle` takes `max_members` (`7`), `arch.design_depth.shallow_module` `min_external_fns` (`7`; the module surface is its externally called free functions and methods of types declared in other files, hidden depth is every callable nothing outside calls that the rest of the module reaches, methods of a type declared in the module and declared entrypoints count as neither, and a module whose outside callers all sit in one other module is measured together with it), `arch.design_depth.wide_directory` `max_entries` (`15`), `arch.design_depth.field_leak` `guarded_types` (owner type names, qualnames, IDs, or path prefixes; empty guards every non-test type), and `arch.design_depth.pass_through` `max_lines` (`5`), and `arch.design_depth.extracted_state_carrier` `min_params` (`4`, non-receiver parameters) and `ceiling_margin` (`5`, caller drop window below the cognitive-complexity ceiling), and `perf.no_io_in_loop` `max_hops` (`3`, at most `4`; calls from the loop site to the I/O sink). `dead_tails.unused_public_api` is opt-in (`enabled: true`; enabled in this repository's `.acdd/lint/`). `dead_tails.unreachable` and `dead_tails.phantom_tested` accept opt-in `public_surface_roots` (default empty): declared exported root paths are seeded as `RootReason::PublicSurface` during lint runs only (`acdd query dead_tails` runs without lint settings per [ADR 0016](../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md)). `enabled: false` turns any built-in rule off.
  - **Overrides apply to findings**: one registry of built-in evaluators runs every built-in rule once (live lint, the live edit pulse, and `acdd lint eval`) and applies its resolved settings to the findings: a disabled rule reports nothing (a rule family sharing one pass, such as the duplicates, dead-tails, or document-finding rules, runs that pass only while one of its members is enabled and drops the findings of disabled members), an explicit or declared `severity` replaces the finding severity (escalations such as the file-length ratchet error and the error for duplicate groups with a member changed in the diff keep theirs), and the resolved `invariant` (the declared default, or an explicit override) binds every finding, matching the catalog. The live edit pulse ranks syntax, clone, and reuse-hint findings by their resolved severity: `error` takes the top rank, while `warn` keeps each family's default rank.
  - **Git-baseline ratchets**: a file whose last production line exceeds `max_file_prod_lines_error` fails at `error` only when it is new or grew compared with the Git baseline (`HEAD`, the `--base` ref, or the task's claim tree on gates); otherwise it falls back to the `max_file_prod_lines` warning. In a Git repository, `syntax.cognitive_complexity_exceeded` reports only new callables or callables whose score rose above the baseline score; a callable that moved to another file (whole-file rename, split into a new file, or move between modified files) keeps the baseline score of its origin, so the move alone is not growth. An origin is a production function or method of a changed baseline file (with or without a recorded complexity score; an unscored origin counts toward ambiguity but credits no score) that no longer exists as a function or method at its baseline path and qualified name anywhere in the current index (independent of the lint target); the origin in the file Git reports as renamed to the callable's path comes first; otherwise a same-language origin with the same file-relative name gives credit only when it is the only such origin and the callable is the only such destination (a current production function or method with that language and file-relative name that is not a function or method at its baseline path and qualified name; classes, variables, and other declarations never count, counted across the whole index at any score, inside or outside the lint target, tracked or untracked), and each origin credits at most one moved callable. Any ambiguity (several origins or several destinations), a missing origin, or an unavailable baseline revision such as an unborn `HEAD` gives no credit, so the callable reports as new, and `--no-baseline` is unaffected.
  - **Examples for built-in rules**: an `examples:` mapping (`fail`, `pass`, `skip`, in the fixture shape of repository rules, including `baseline_files`) in a `settings:` entry declares multi-file examples for that built-in rule; `acdd validate` and every lint configuration load check them with the same fixture validation as repository rules (an example under an unknown rule id fails with the built-in ids; a fixture path that fails workspace-relative normalization fails validation, and `acdd lint eval` fails closed on one that bypassed it instead of scoring it under its raw spelling). `acdd lint eval` runs every enabled built-in rule's examples on the in-memory fixture index through the evaluator registry with the resolved settings, in every rule family (syntax, design depth, heuristics, duplicates, dead tails, cycles, docs); ratchet rules compare against the fixture's `baseline_files`. A disabled rule is not evaluated.
  - **Embedded eval fixtures**: the embedded examples of the built-in pack are generated only when `acdd lint eval` runs (rule loading, the catalog, and enforced-invariant lookup build none) and follow the resolved options: thresholds set the fixtures' sizes (a cognitive limit, `max_entries`, `min_external_fns`), `guarded_types` names the fixture type, and an accepted value outside the range an example can demonstrate (for example `max_lines` below `3`, `min_literal_tests` outside `2..=3`, a count above `64`, or a `guarded_types` name a fixture language cannot declare as a type, such as the Rust keywords `fn` and `self`) reports the rule's embedded examples as `not_applicable` instead of a failure. `acdd lint eval` without an index runs the same enabled embedded examples that `--list-rules` lists; only indexed `acdd-rule` blocks need the index.
  - **Migration**: the top-level `complexity:`, `design_depth:`, `disabled_rules:`, and `unused_public_api:` keys were removed without aliases and fail closed with a hint naming the `settings:` replacement (`complexity.max_file_prod_lines` becomes `settings.syntax.file_prod_lines_exceeded.max_file_prod_lines` with `enabled: true`, `disabled_rules: [x]` becomes `settings.x.enabled: false`, `design_depth.tangle_max_members` becomes `settings.arch.design_depth.tangle.max_members`, and `unused_public_api: true` becomes `settings.dead_tails.unused_public_api.enabled: true`). Short and hyphenated rule-id spellings no longer exist. `acdd roadmap` and spec or state dependency resolution read another checkout or linked workspace only for its specs, state routing, and linked workspaces and never load its `.acdd/lint`, so a pre-migration checkout neither breaks the roadmap nor marks a dependency invalid; strict lint loading applies to the current workspace's runtime configuration and `acdd validate`; `load_checkout_adapter` (roadmap and dependency resolution) therefore does not validate the current checkout's lint configuration.
- **`zones`**: named path-glob sets reusable across `.acdd/lint/*.yaml` rules and fenced `acdd-rule` blocks inside `docs/**` (zone names referenced in docs are validated during indexing and lint).
- **`rules`**: list of `ArchRuleSpec` lint rules (`allow_only_dependencies`, `forbid_dependency`, `single_owner`, `table_single_writer`, `boundary_entry`, `ast_pattern`, `forbid_cycles`, `must_implement`, `doc_integrity`, `type_contract`), using the same schema as fenced `acdd-rule` blocks. Rule IDs must be unique across files and blocks and must not reuse a built-in rule id (a collision fails validation as a duplicate rule id). `allow_only_dependencies` takes an optional `forbid_external_symbols` list of external symbol prefixes that stay forbidden for `from` even though the `to` selector admits other dependencies, so one atomic rule states a crate's allowed internal dependencies and its forbidden external crates (any other kind rejects the field). This repository keeps `.acdd/lint/` as four files: `zones.yaml` (zones), `settings.yaml` (built-in rule `settings:`), `rules.yaml` (repository rules), and `allow.yaml` (reviewed allow entries); the loader merges every `*.yaml` file under `lint_dirs` regardless of its name, so other repositories may keep any file split.
  - Rule fields: `id`, `kind`, `enabled` (default `true`; `false` skips the rule in lint, the live edit pulse, and `acdd lint eval`, and lists it as disabled in the catalog), `severity` (`warn` or `error`, default `error`), optional `invariant` (binds the rule to an `INV-*` for `[ENFORCED]` marking), `from`/`to` selectors, `owner_paths`, `entrypoints`, `zones`, `depth`, `in_loop` (optional boolean matching only call edges whose ADR 0017 site/occurrence join proves the call is inside or outside a profile-declared loop construct; truncated, unrecorded, or ambiguous sites fail closed), `consistent_param_types` (on `type_contract`, reports parameter names whose nominal types disagree across matched callables, ignoring reference/mutability flags via `TypeExpr`), `edge_kinds` (any of the 34 persisted graph edge kinds, including `calls`, `imports`, `references`, `implements`, `mutates`, table, route, template, injection, and documentation edges; an unknown name fails validation listing the valid kinds), `confidences` (`exact`, `inferred`, `possible`, `heuristic`; when omitted on `forbid_cycles`, `imports` edges use the same runtime-import filter as `cycles.scc`, excluding proven type-only imports and function- or method-local deferred imports while keeping class-body and mixed runtime+type-only edges — an explicit `confidences` list disables both filters), `include_tests` (default `false`), `ast_pattern` (a Tree-sitter pattern string, or an object with one `pattern` or non-empty `any_of` list narrowed conjunctively by `not`, `inside`, and `has`, each a nested pattern up to 16 levels deep; combinators compose exact match byte spans from one parse per file, and a node-scoped `from` (`symbols`, `decorators`, `node_kinds`, `visibility`, `test_roles`, `entrypoint_categories`, `details_keys`) keeps a match only when an indexed node whose line span covers it satisfies the selector), `message`, `fix`, and `examples`.
  - Selector fields (`from`, `to`): `zones`, `paths`, `exclude_paths`, `symbols`, `external_symbols` (prefix match on `::`, `.`, `/`, `\`, and `:` segment boundaries), `decorators`, `languages`, `type_patterns` (optional mapping with `field`, `parameter`, and `return_type` pattern lists matched against persisted `TypeAnnotation` facts on identifier-segment boundaries or globs; unknown keys fail closed), and the node-fact predicates `node_kinds` (any persisted node kind), `visibility` (`public` or `private`; an absent extractor flag resolves through the language default), `test_roles` (`test_case`, `test_fixture`, `test_helper`), `entrypoint_categories` (`test`, `main`, `http_route`, `mcp_tool`, `cli_command`, `event_handler`), and `details_keys` (a node matches when its persisted details carry any listed key, for example `async`, `impl_trait`, or `route_path`; null, empty-string, empty-list, and empty-map values and a `false` `async` or `default_export` flag count as absent; other stored values, including other `false` flags, count as present); a selector needs at least one positive field, and a node-fact predicate alone selects across the workspace. A predicate on a fact a language does not emit (for example `test_roles` for a language without test-role detection) matches nothing and is not an error. An unknown value fails `acdd validate`, `.acdd/lint` loading, and `acdd-rule` block parsing alike, listing the valid values.
  - `fix:` guidance renders alongside each finding and in the rule catalog. `examples:` declares `fail`, `pass`, and `skip` fixtures (each a single `path` + `code`, or a multi-file `files: [{ path, code }]` list, with an optional `name` and optional `baseline_files: [{ path, code }]`, the in-memory baseline revision used by ratchet rules such as `syntax.cognitive_complexity_exceeded`) that `acdd lint eval` evaluates in memory.
  - `acdd validate` (workspace-wide, code module enabled) emits an `UNMATCHED_RULE_SELECTOR` warning when a rule's file/zone selector matches zero indexed files. It reads a strict read-only code-map snapshot of the target worktree and falls back to the primary worktree's code map when the worktree has none, so in a worktree without its own index the warning reflects the primary checkout; it is skipped silently when neither index exists. The warning carries the declaring `path` and `line` of the rule: the `.acdd/lint/<file>.yaml` line for lint-file rules, the entry line for `acdd-rule` blocks; only a programmatic configuration without recorded sources omits both.
- **`.acdd/lint/allow.yaml` (`LintAllowFile`)**: operator-managed baseline file (`version: 1`, `entries: [{ rule_id, path, symbol?, target?, reason? }]`, where `reason` is a non-blank owner-accepted justification that regeneration carries over to the same finding) regenerated via `acdd lint --categories all --write-allow` (or `--allow-file <PATH>`). Excluded from `load_lint_architecture` rule merging and `adapter.digest` so baseline updates never trigger index rebuilds.

### PreToolUse hooks (`hooks:`)

```yaml
hooks:
  enabled: true      # false: `acdd hook pre-tool` allows silently
  mode: block        # block | advisory (advisory allows and attaches the ACDD alternative as context)
  scope_guard: true  # block writes outside the active claim scope or inside protected_paths
  matchers:          # extra harness tool names beyond the built-in table
    - { tool: my_cat_tool, kind: read }
```

`hooks.matchers[].kind` is one of `read`, `read_wrapper`, `search`, `tree`, `shell`, `shell_wrapper`, `write`; tool names are case-insensitive and MCP prefixes (`mcp__<server>__`, `mcp_<server>_`) are ignored. Custom rows win over the built-in table (`Read`, `Grep`, `Glob`, `Bash`, `Edit`/`Write`/`MultiEdit`/`apply_patch`, Gemini and Cursor equivalents, `ctx_read`, `ctx_tree`, `ctx_shell`). Unknown keys are rejected. `acdd init --hooks` ([CLI](cli.md#workspace-initialization-and-specification-drafting)) registers the hooks in each harness. Custom `hooks.matchers` tool names also require adding a matching tool pattern to the harness's hook config so the harness dispatches those calls to `acdd hook pre-tool`.

Escape hatches (the hook then allows with zero output, and `acdd lint --live-edit` on stdin stays silent): `hooks.enabled: false`, the `ACDD_HOOKS=off` environment variable, and a workspace without `acdd.yaml`. `hooks.mode: advisory` (or `--mode advisory`) is not an opt-out: it still prints the ACDD alternative as non-blocking context instead of denying. Reads of unindexed or gitignored paths and narrow reads (`limit <= 80`) are always allowed.

## Cold-build memory budget

Bound transient memory usage during source extraction under `limits`:

```yaml
limits:
  memory_budget_mb: 200
```

- **`limits.memory_budget_mb`**: positive integer in MiB controlling extraction batch size, SQLite cache, and when the linker trims the allocator and compresses intermediate graph parts, without changing indexed graph facts. `-1` means unlimited: no intermediate trimming or compression. `0` and values below `-1` are rejected.
- **`ACDD_MEMORY_BUDGET_MB`**: environment fallback used when YAML omits `memory_budget_mb`, with the same values including `-1` (does not alter `adapter.digest`).
- **Default**: when both are omitted, the builder uses one third of the available system RAM, between 64 MiB and 1.5 GiB.

## Snapshot and commit binary/size limits

Optional candidate-file guards under `limits` (disabled when omitted):

```yaml
limits:
  max_snapshot_file_bytes: 16777216
  allowed_binary_extensions: [mo, png, jpg]
```

- **`limits.max_snapshot_file_bytes`**: positive byte ceiling (`>= 1`); snapshot or commit candidates above this size fail closed with `EXTERNAL_GIT_DRIFT`.
- **`limits.allowed_binary_extensions`**: case-insensitive list of allowed binary extensions (pass `[]` to reject all files containing NUL bytes in their first `8 KiB`).
- **Always-on safety guards**: Git submodule gitlinks (`160000`), nested `.git` directories, and symlinks are always rejected regardless of `limits`.
- **Indexer admission**: during cold and delta indexing, oversized (`max_file_bytes`), unreadable, and binary files are skipped gracefully as persisted non-indexed rows surfaced in `code_map_overview` / `acdd query overview`, while `max_total_bytes` remains a hard stop.

## Source-only linked libraries

Keep generated bundles out of linked-workspace indexes by listing literal folder basenames under each entry's `ignore`:

```yaml
linked_workspaces:
  - name: shared-library
    path: ../shared-library
    roots: [src, frontend, tests]
    docs: [docs]
    ignore: [vendor, vendors, dist, build]
```

- **`coverage_by_workspace`**: `code_map_overview` reports file and symbol counts separately for the primary workspace and each linked workspace.
- **`ignore` scope**: exclude directories like `dist` or `static` only when all of their contents are generated build artifacts rather than authored source contracts.

## State storage and module toggles

- **`frameworks_dirs`**: relative directories searched for framework definitions (default `[".acdd/frameworks"]`).
- **`state_store`**: URI for state storage (default `"sqlite://.acdd/state.sqlite"`). Override via the `ACDD_STATE_STORE_URL` environment variable without writing credentials into `acdd.yaml`. Precedence is `ACDD_STATE_STORE_URL` > `state_store` > `sqlite://<state_db>` > defaults.
- **`state_db`**: SQLite path for runs and gates (defaults to `<primary_worktree>/.acdd/state.sqlite`; see [state, tasks & lifecycle](tasks.md)).
- **`retain_traces`**: number of run trace folders kept under `<primary_worktree>/.acdd/run/<run_id>/` (`>= 1`, default `20`).
- **Standalone index**: code and docs indexing work normally even if state execution is never used.

Toggle MCP and CLI subsystems and `DomainProvider` plugins via top-level `preset:` (or `modules:` flags/`preset: full | index | spec | state | minimal`):

```yaml
preset: full
modules:
  code: true
  lint: true
  docs: true
  spec: true
  state: true
  blackboard: true
  memory: false
  domains:
    code: true
    docs: true
```

| Preset (`preset:`) | Enabled Subsystems | Active CLI / MCP Surface |
| --- | --- | --- |
| `full` *(default)* | `code`, `lint`, `docs`, `spec`, `state`, `blackboard` | All CLI commands and all 17 static MCP tools |
| `index` | `code`, `lint`, `docs` | Code/lint/docs CLI + 12 MCP tools (`code_map_*`, `ast_grep_search`, `acdd_search`, `get_doc`, `acdd_read`, `acdd_guide`) |
| `spec` | `spec`, `docs` | Stateless CLI `acdd validate` / `roadmap` / `draft` + 4 MCP tools (`get_doc`, `acdd_search`, `acdd_read`, `acdd_guide`) with zero `.acdd/state.sqlite` creation |
| `state` | `state`, `blackboard`, `spec` | State/spec CLI + 8 MCP tools (`acdd_state`, `acdd_claim`, `acdd_verify`, `acdd_submit`, `acdd_blackboard`, `acdd_search`, `acdd_read`, `acdd_guide`) |
| `minimal` | *(none)* | Core `acdd_search`, `acdd_read` (index-free text modes), and `acdd_guide` only |

- **`code: false`**: disables source indexing and rejects code-graph queries with `FEATURE_DISABLED`.
- **`docs: false`**: skips Markdown indexing and strips `get_doc` and `docs.*` hooks from built-in workflows.
- **`lint: false`**: disables `acdd lint` and `code_map_lint` (`FEATURE_DISABLED`) and strips `lint.*` hooks from built-in workflows; code tools keep working. `lint` requires `code`. With `docs: false`, lint skips the `docs` category and reports it under `skipped_categories` (CLI and MCP alike).
- **Compiled-out subsystems (`FEATURE_NOT_COMPILED`)**: a binary built without the `lint` Cargo feature (`--no-default-features`) does not compile the `lint` subsystem. Presets leave it off, and `code_map_overview`, `acdd guide`, and `acdd validate` list it under `compiled_out`. Explicitly enabling or requiring it (`modules.enabled`, `modules.required`, or a workflow `lint.*` tool or check) fails with a `FEATURE_NOT_COMPILED` message. `acdd lint` stays in `--help` and `code_map_lint` stays callable; both return error code `FEATURE_NOT_COMPILED`. The code map records its `compiled_capability` (language profiles and compiled subsystems), so switching binaries rebuilds the index.
- **`spec: false`**: disables `acdd validate`, `acdd roadmap`, and `acdd draft` (`FEATURE_DISABLED`).
- **`state: false`**: disables run/gate commands and physically disables `blackboard`.
- **Declared requirements**: each subsystem declares the subsystems it requires in the `SUBSYSTEMS` table (`blackboard` requires `state`). A preset-implied subsystem whose requirement is off silently resolves off; explicitly enabling it (`modules.enabled` or a workflow `required` entry) while the requirement is off fails closed naming the missing subsystem.
- **Required-subsystem validation (`FEATURE_REQUIRED_BY_PRESET` vs. `DOMAIN_CAPABILITY_UNAVAILABLE`)**: `SubsystemRegistry::validate()` ([`subsystems.rs`](../../crates/acdd-core/src/subsystems.rs)) rejects contradictory enable/disable entries and embeds `FEATURE_REQUIRED_BY_PRESET: ACDD subsystem '<name>' is required but disabled` in the `ACDD_WORKFLOW_SCHEMA_INVALID` diagnostic message whenever a single `modules:` registry's `required` list demands a subsystem disabled by that same `preset:` / `modules:` block (either in `acdd.yaml` or workflow-locally). Separately, when a workflow's `modules.required` demands a subsystem disabled by the **workspace** `acdd.yaml` `preset:` / `modules:`, [`validate_workflow`](../../crates/acdd-state/src/workflow/validate/mod.rs) emits structured diagnostic code `DOMAIN_CAPABILITY_UNAVAILABLE` (resolved workflows that satisfy all checks emit `WORKFLOW_VALID`).
- **Core tools**: `acdd_search`, `acdd_read`, and `acdd_guide` remain active in every preset, including `minimal`.
- **`domains.<id>`**: enables or disables registered `DomainProvider` plugins (`true | false`).
- **Database collision guard**: code-map builds refuse to overwrite `state_db`, and state startup rejects code-map databases.

## MCP response policy

```yaml
response:
  detail: compact
  page_size: 20
  file_uris: false
  max_output_bytes: 98304
  source_context:
    enabled_by_default: false
    leading_lines: 5
    max_body_lines: 100
```

- **`detail`**: `compact` (default) or `full`.
- **`page_size`**: items per page (`1..=100`, default `20`).
- **`file_uris`**: emit workspace-confined `file:///` links in compact Markdown (`false` by default; `detail: full` or per-call `file_uris: true` opts in).
- **`max_output_bytes`**: serialized response cap (`1,024..=98,304`, default `98,304`); oversized pages trim whole tail items cleanly and advance `next_offset`.
- **`source_context.enabled_by_default`**: includes or omits source snippets on `code_map_inspect` / `code_map_explain` (`false` by default).
- **`source_context.leading_lines`**: context lines shown above a symbol (`0..=20`, default `5`).
- **`source_context.max_body_lines`**: preview line limit for `inspect` / `explain` (`1..=500`, default `100`).
- **`acdd_read` symbol bodies**: returns the full symbol when it fits `max_output_bytes`, otherwise pages cleanly on line boundaries.

## Declarative ACDD workflow and role configuration

Workflow gates are configured via **`WorkflowDef` (`version: 2`)** YAML files (see [ACDD Workflows Reference](workflows.md)).

### Loading precedence

1. **CLI / env override**: `--workflow <name|path[:sha256_prefix]>` or `ACDD_WORKFLOW`.
2. **Spec frontmatter**: `workflow: <name|path[:sha256_prefix]>` inside the Markdown spec.
3. **Spec default**: `specs.<name>.workflow` in `acdd.yaml`.
4. **Custom workflow folders**: named `<workflow>.yaml` files under `workflows_dirs` (default `[".acdd/workflows"]`).
5. **Workspace default**: `.acdd/workflows/default.yaml` at the repository root (falls back to built-in `code` when absent).
6. **Built-in workflows**: `base`, `code`, `documentation`, and `debloat` (plus copyable `audit`, `spec_planning`, and `hotfix` templates in `skills/acdd/references/acdd-workflow-examples/`; linked workspaces' workflows are ignored).

### Gate capabilities at a glance

- **`id` & `role`**: stable gate identifier (`[A-Za-z0-9_-]`) and assigned worker role (`architect`, `builder`, `independent_reviewer`, ...).
- **Execution & checks**: shell `command:`, plugin action `call: <domain>.<action>` (`with:`), and automated `checks: [<domain>.<check>]`.
- **Context & tools**: dynamic `context: [<domain>.<lens>]` slices and per-gate `tools` / `tools_add` / `tools_remove` allowlists.
- **Proofs**: built-in execution primitives (`none`, `command`, `call`), plus declarative JSON Schemas under `proofs:` (including `base.yaml`'s `proofs.review` with `contours:` and `rejection_kinds:`).
- **Persistence (`save:`)**: `snapshot` checkpoints on leaf task gates (see [task snapshots](tasks.md#task-snapshots)), atomic `commit` receipts on delivery, `report` Markdown outputs, and terminal `archive` / `prune`.
- **Routing & guards**: `pass` and declarative `fail` (`<gate>` or ordered `{ <kind>: <gate> | { to, reset_context? } }`) edges, `need` dependencies, `independent_from` worker separation, and `when` predicates.
- **SHA-256 pinning**: `<path>:<sha256_prefix>` (`>= 7` hex chars) locks parent/custom workflows and fails closed (`ACDD_WORKFLOW_SCHEMA_INVALID`) on unauthorized edits. See [ACDD Workflows Reference](workflows.md) for full schema details.

### Agent and model configuration

Configure execution mode, model preferences, session reuse policy, and optional CLI runners per agent under `agents:` (built-in `coordinator: { mode: inline }` is included by default):

- **`mode`**: `subagent` (default) or `inline`.
- **`reuse`**: `never` (default), `on_reject`, `always`, or `{ policy: never|on_reject|always, max_reuses?, max_context_tokens? }` controlling automatic session reuse vs fresh-session reset.
- **`models`**: ordered preference list (`'model:reasoning'`, `'model'`, or `{ model, reasoning? }`).
- **`guidance`**: coordinator dispatch note surfaced in `acdd next` / `acdd_state(action: "next")`.
- **`runner` / `prompt_template`**: optional shell command and prompt template used by headless `acdd run` (exports `ACDD_AGENT_MODE`, `ACDD_AGENT_MODELS`, `ACDD_MODEL`, and `ACDD_REASONING`).

```yaml
# .acdd/workflows/default.yaml
version: 2
inherit: code

agents:
  builder:
    reuse:
      policy: on_reject
      max_reuses: 1
      max_context_tokens: 100000
    models:
      - gemini-4-neon-low
      - gemini-4-neon-medium
  independent_reviewer:
    mode: subagent
    reuse: never
    models:
      - gemini-4-neon-xhigh
      - gemini-4-neon-high
    guidance: "Spawn an independent fresh reviewer on a high-reasoning model."
```

### Repository `.gitignore` and protected paths

Keep committed assets (`.acdd/workflows/**`, `.acdd/specs/**`, `.acdd/lint/**`, `.acdd/frameworks/**`) tracked in Git while ignoring runtime databases and logs (`acdd init` writes this block automatically):

```gitignore
/.worktrees/
!/.acdd/
!/.acdd/workflows/
!/.acdd/workflows/**
!/.acdd/specs/
!/.acdd/specs/**
!/.acdd/lint/
!/.acdd/lint/**
!/.acdd/frameworks/
!/.acdd/frameworks/**
.acdd/*.sqlite*
.acdd/*.lock
.acdd/*.log
.acdd/*.json
.acdd/*.jsonl
.acdd/reports/
.acdd/run/
.acdd/tmp/
```

See [MCP tools](mcp-tools.md) for response paging and [limits and freshness](../runbooks/limits-and-freshness.md) for query ceilings.

## Sensitive reader paths

Block secret files from `acdd_read` / `acdd read` direct file and directory reads across primary and linked workspaces using gitignore-style patterns:

```yaml
sensitive:
  - 'secrets/**'
```

Built-in denials `.git`, `.env*`, `.acdd/*.sqlite*`, and `.acdd/command-log-debug--*` always apply and return `SENSITIVE_FILE`; configured patterns, including `!` negations, add denials or exceptions among themselves but never re-allow a built-in denial. Paths match by exact filename (whitespace preserved; `./` and repeated separators ignored). Inside a linked workspace, patterns match both the owner-relative path and its `[name]/` display path (escape the brackets, for example `'\[shared\]/vault'`) under the linked root's case rule, whether the request spells it `[name]/…` or as an absolute path. Directory and glob `search` reads skip matching files silently.
