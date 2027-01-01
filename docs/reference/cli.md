---
doc_type: api
title: CLI reference
---

# CLI reference

`acdd` provides a command-line interface and a stdio MCP server. Run `acdd --help` or append `--help` to any command for accepted arguments. Commands other than `serve` print readable Markdown by default. Pass global `--format json` to retain machine-readable JSON output.

Sibling binary CLI references: [acdd-code](cli-acdd-code.md), [acdd-cas](cli-acdd-cas.md), [acdd-gw](cli-acdd-gw.md), and [acdd-ui](cli-acdd-ui.md).

## Global options

| Option | Behavior |
| --- | --- |
| `-C <PATH>`, `--root <PATH>` | Workspace or worktree root for all commands. Defaults to the current directory; `ACDD_WORKSPACE_ROOT` or fallback `ACDD_WORKTREE` sets it when `--root`/`-C` is omitted. |
| `--db <PATH>` | Code-index path, relative to the selected root. Defaults to `<root>/.acdd/code-map.sqlite`; `ACDD_DB` can set it. Does not select the state store. In a linked worktree, passing an explicit `--db` (or `ACDD_DB`) reads that standalone database directly, bypassing linked-worktree overlay composition (see [limits and freshness](../runbooks/limits-and-freshness.md)). |
| `--state-db <PATH>` | State SQLite database path override (`ACDD_STATE_DB`). Defaults to `state_db` in `acdd.yaml` (`.acdd/state.sqlite` under the primary Git worktree). |
| `--config <PATH>` | Root-confined ACDD YAML configuration; `ACDD_CONFIG` can set it. Explicit missing files fail. Defaults to `<root>/acdd.yaml` when present. |
| `--workflow <REF>` | Explicit gate workflow name (`base \| code \| documentation \| debloat`), `workflows_dirs` entry, or root-confined YAML path (`[:<sha256_prefix>]`); `ACDD_WORKFLOW` can set it. |
| `--format markdown|json` | Output format for command results. Defaults to `markdown`; invalid values fail before a command runs. |

- **Positional root**: `build`, `scan`, and `delta` also accept a positional workspace path (when combined with `-C`/`--root`, both must resolve to the same directory).
- **Flag & env precedence**: CLI flags override matching `ACDD_*` environment variables once per invocation; `-C`/`--root` overrides `ACDD_WORKSPACE_ROOT`, which overrides `ACDD_WORKTREE`. All CLI `--run` options accept `ACDD_RUN` as an environment fallback so nested `acdd` invocations inside an active worktree shell inherit the active run automatically; explicit `--run` overrides `-C`/`--worktree` and positional selectors, while explicit `-C`/`--worktree` (and positional `clear` target) overrides ambient `ACDD_RUN`.
- **Unified worktree targeting (`-C <worktree>`)**: passing `-C <worktree>` works uniformly for both code/docs commands (`build`, `delta`, `read`, `query`, `ast`, `lint`, `docs`) and state commands (`status`, `show`, `next`, `context`, `blackboard`, `claim`, `verify`, `submit`) without redundant `--run` or `--worktree` flags (resolving the primary repository via `--git-common-dir` and the active run via the target worktree).
- **Workflow precedence**: `--workflow` / `ACDD_WORKFLOW` → spec `workflow:` → `specs.<name>.workflow` → `workflows_dirs` → `.acdd/workflows/default.yaml` → built-in `code` (plus `base`, `documentation`, `debloat`). Removed CLI flags fail via Clap argument parsing.
- **State DB resolution**: `--state-db` → `state_db` in `acdd.yaml` → `<primary_worktree>/.acdd/state.sqlite` (resolved via `--git-common-dir`).
- **Runner vs. command environments**: spawned agent runners receive `ACDD_RUN_ID`, `ACDD_NODE_CURSOR`, `ACDD_CLAIM_REVISION`, `ACDD_WORKER_ID`, `ACDD_AGENT_SESSION_ID`, `ACDD_WORKTREE`, `ACDD_STATE_DB`, `ACDD_CODE_DB`, `ACDD_AGENT_*`, `ACDD_MODEL`, `ACDD_REASONING`, and `TRACEPARENT`; project build/test commands run in a sanitized environment with `TRACEPARENT`, internal `ACDD_*` variables (`ACDD_CONFIG`, `ACDD_DB`, `ACDD_WORKFLOW`, `ACDD_STATE_DB`, `ACDD_CODE_DB`, `ACDD_WORKSPACE_ROOT`, `ACDD_AGENT_SESSION_ID`, `ACDD_AGENT_*`, `ACDD_MODEL`, `ACDD_REASONING`), and `GIT_*` variables scrubbed.
- **`serve` & `delta` config retention**: `serve` keeps its resolved config/workflow across reloads; `delta` reuses the persisted index adapter unless `--config` is passed explicitly.

## Inventory and indexing

```sh
acdd scan .
acdd build .
acdd build /path/to/repository --output /path/to/index.sqlite
acdd delta . src/module.py src/other.py
```

- **`scan`**: reports admitted files without writing an index.
- **`build`**: creates or refreshes the SQLite code & docs index. Unchanged workspaces short-circuit via `BuildMode::UpToDate`, and small (`1..=5`-file) edits delegate conservatively to delta unless `--full` is passed to force a cold rebuild. Oversized (`max_file_bytes`), unreadable, and binary files are skipped gracefully as persisted non-indexed rows surfaced in `query overview` (`max_total_bytes` remains a hard stop). With `--format json`, reports `build_mode`, `edges`, `doc_sections`, post-publish `publish_ms`/`elapsed_ms`, typed `persistence` and `linker` phase breakdowns, explicit wall-clock parallel pipeline duration (`extract_wall_ms`, bracketing `run_cold_pipeline`), `link_wait_ms` (time spent waiting on overlapped linking), process CPU time summed across all threads during that interval (`extract_cpu_ms`, via `CLOCK_PROCESS_CPUTIME_ID` on Unix; omitted on unsupported targets), and `extract_ms` (summed per-worker `Instant::elapsed()` extraction time) for compatibility.
- **`delta`**: updates the listed changed or deleted paths in an existing index.
- **`--adapter <PATH>`**: selects a workspace configuration file for `scan`/`build` (fails if conflicting with `--config`).
- **`open_or_rebuild`**: `query`, `docs`, and `ast grep` build a missing or schema-incompatible index automatically, though existing indexed files still require `build` or `delta` after source edits.

## File and symbol reads

```sh
acdd read notes.txt --start-line 20 --line-count 40
acdd read notes.txt --mode search --pattern 'timeout' --context 2
acdd read notes.txt --mode search --pattern 'error|warning' --regex
acdd read docs/reference/tasks.md --mode outline
acdd read --selector acdd_read_tool
acdd read crates/acdd-code/src/reader/mod.rs --selector acdd_read_tool
acdd read --selector acdd_read_tool --path crates/acdd-code/src/reader/mod.rs
acdd read notes.txt --mode delta --baseline HEAD
acdd read notes.txt --mode raw --detail full --format json > .acdd/tmp/read.json
```

- **`read [<path> | --path <path>]`**: shares the same layered reader, response detail policy (`response.detail`, `compact` by default), and budgets as MCP `acdd_read` (`lines`/`search` default `line_count` `100`; default `<= 20,480` bytes (`20 KiB`) inline with `next_start_line` continuation; pass `--detail full` for the `48 KiB` slice ceiling, or redirect stdout to a file; `search` accepts `--pattern` or `--query`, defaults to `--context 0`, groups directory matches under `## <path>`, and excludes `**/archive/**` unless targeting `archive`; see [layered file reader](mcp-tools.md#layered-file-reader)). Positional `<path>` is optional when `--selector` or `--path` (`--file-path`) is passed.
- **Auto mode**: selects `snippet` when `--selector` is given, `search` when `--pattern` is given, and `lines` otherwise (or pass a symbol selector directly with `--mode snippet`).
- **Index requirements**: `lines`, `raw`, `search`, and `delta` run without an index; `delta` uses strictly non-blocking, non-mutating read-only snapshot admission (`open_strict_readonly_snapshot` with primary-worktree or RAM-only fallback, bypassing exclusive/blocking index locks); Markdown `outline` requires `docs`; code `outline` and `snippet` require the code index.
- **Symbol paging**: bound output with `--max-body-lines` and `--leading-lines`, and continue across pages using `--source-offset` + `--generation`.

## Queries

```sh
acdd search 'parse*' --scope all --path src/ --kind function --limit 30
acdd search 'ARCH-' --scope rules
acdd query overview
acdd query overview --aspects entrypoints
acdd query overview --aspects entrypoints_with_tests
acdd query overview --aspects topology
acdd query search 'parse*' --path src/ --kind function --classification production --limit 30
acdd query search 'takes:WorkflowDef'
acdd query search 'returns:Result'
acdd query inspect 'src/module.py:parse' --show-source
acdd query explain 'src/module.py:parse'
acdd query impact 'src/module.py:parse' --depth 1
acdd query impact --changes staged --depth 1
acdd query tests 'src/module.py:parse' --direction inbound
acdd query remove 'src/module.py:parse'
acdd query analyze 'SELECT name FROM nodes ORDER BY name'
acdd query analyze --mode hotspots src/
acdd query analyze --mode diff_impact --base main
acdd query run slice 'src/module.py:parse' --depth 1 --limit 30
acdd query run slice src/db --limit 30
acdd query run untested src/core --limit 30
acdd query run implementations LanguageLinker --limit 30
acdd query run duplicates --level symbol --min-lines 5 --limit 30
acdd query run duplicates src --level file --limit 30
acdd query run dead_tails --path crates/acdd-state --limit 30
acdd --format json query overview
```

- **`acdd search <pattern>`**: top-level unified federated search matching MCP `acdd_search` (`--scope all|code|docs|rules|config`, defaulting to `all`; plus `--kind`, `--classification`, `--path`, `--limit`, `--exact`, `--include-docs`, `--include-preview`, `--doc-type`, and `--include-excerpt`). Renders categorized Markdown buckets (`Nodes`, `Docs`, `Rules`, `Config`) or structured JSON.
- **`query overview`**: summarizes indexed counts, tracked-directory coverage (`directory_coverage`), and persisted non-indexed skipped files (`skipped_files`: `total`, `by_reason`, `largest`).
- **`query overview --aspects`**: accepts comma-separated aspects:
  - `entrypoints`: production entrypoints (excludes tests).
  - `entrypoints_with_tests`: entrypoints plus covering tests.
  - `topology`: opt-in paged module metrics and dependency edges; directory slices include bounded boundary summaries (see [MCP reference](mcp-tools.md#selectors-and-graph-queries)).
- **`query impact`**: defaults to depth 1 and accepts either one symbol selector or `--changes staged|unstaged|head` (plus optional `--path`, `--limit 1..100`, `--offset`, and `--generation`):
  - Change views return `changed_symbols`, impacted `nodes` and `tests`, and explicit `unmapped_changes` (`complete: false` when Git postimages diverge from the index).
  - `query run impact` keeps depth `2` as its default; both forms accept `--depth`.
- **`query tests`**: supports `--direction inbound` (covering tests) and `--direction outbound` (production targets exercised by a test).
- **`query search`** orders module indexed-text matches behind concrete matches before selecting the page. It includes the top-hit graph pulse for navigation. See the [MCP search reference](mcp-tools.md#selectors-and-graph-queries) for ranking and MCP request options.
- **`query run <op>`**: executes `overview`, `inspect`, `explain`, `impact`, `tests`, `prove_removal`, `slice`, `unwired`, `sql`, `untested`, `implementations`, `duplicates`, or `dead_tails`. For `sql`, join `resolution_coverage.reason_id` against `coverage_reasons(reason_id, name)` instead of hardcoding numeric reason IDs.
- **`query analyze`**: accepts an indexed path, empty workspace target, or, without `--mode`, one read-only SQL statement recognized by SQLite (an explicit `--mode summary` always treats the target as a path). `summary` is the default mode, computing cycles in CLI diagnostic mode (MCP uses `include_cycles: true`); other modes are `--mode hotspots|boundary|path|entrypoints|diff_impact|cochange|file_domains|score|worktree_diff` (with `--to` for `path`, optional `--base` for `diff_impact`/`cochange`/`score`, and read-only cross-worktree overlay conflict slice for `worktree_diff`).
- **`query inspect --show-source`** returns the digest-checked symbol body (omitting resolution `coverage` by default, matching MCP `code_map_inspect`). Continue with `--source-offset` and the previous page's `--generation`. Source pages break on line boundaries, and terminal JSON previews retain null continuation fields. See [limits and freshness](../runbooks/limits-and-freshness.md).
- **`--format markdown|json`**: global output flag valid before or after any subcommand; Markdown renders verified vs. candidate edge evidence, while JSON preserves exact structured payloads.
- **`analysis_gaps` & explain edges**: `inspect` and `explain` include paged `analysis_gaps` (reason, path, line, scope, evidence) plus `calls` (exact) and `possible_calls` (`possible`, bounded branch joins), including `trait_object_dispatch` and `macro_expansion_not_analyzed`.

## Documentation and syntax search

```sh
acdd docs search 'dependency' --doc-type architecture
acdd docs get 'docs/architecture/indexing.md' --detail compact
acdd docs get 'docs/architecture/indexing.md' --section 'Ownership and data flow'
acdd ast grep 'print($VALUE)' --lang python --path src
```

- **`docs search` / `docs get`**: query indexed Markdown sections (`--component`, `--doc-type`, `--limit`); `acdd docs get` returns full content by default (`--detail full`), accepts `--detail compact` for a heading outline or `--section <heading>` for one section, and accepts `--include-candidates` to opt into ambiguous documentary symbol reference candidates (omitted by default). `acdd --config <file> docs check` threads the resolved adapter through link and ignore checks without reloading the checkout default `acdd.yaml`.
- **`ast grep`**: narrows candidate files from the index, verifies file digests, and matches Tree-sitter patterns (infers compatible language(s) from `--path` or pattern grammar when `--lang` is omitted, dropping `yaml`/`json`/`toml` whenever at least one programming language parses cleanly; omits empty capture entries for anonymous `$$$` wildcards; `--limit 1..=100` matches MCP page objects while defaulting to `100` on CLI vs `min(15, response.page_size)` (`15` by default) on MCP `ast_grep_search`, and `101..=10000` returns CLI-only aggregate matches).

### Architecture cleanliness scorecard (`acdd score`)

```sh
acdd score
acdd score src/state_bridge --format json --top 10
acdd score --base main --format json --suggest-rules
```

`acdd score [TARGET]` computes the deterministic 7-axis Architecture Cleanliness Score (0–100, grade `A`–`F`), complementary AI-Slop Index (`100 - score`), per-axis raw counts and size-normalized densities, and Top-N remediation hotspots over `.acdd/code-map.sqlite` (matching MCP `code_map_analyze` with `mode="score"`):
- `--format <markdown|json>`: global output format flag (`markdown` by default).
- `--base <REF>`: materializes `<REF>` into a confined RAII temporary directory (rejecting symlinks, submodules, non-blobs, missing blobs, and unsafe paths without mutating the working tree), indexes it with the canonical indexer, runs `AnalyzeMode::Score` on both trees, and reports exact per-axis deltas and regressions.
- `--top <N>`: maximum number of ranked hotspots (default `10`, capped at `100`; `0` omits hotspots). Markdown lists each hotspot as `path :: symbol [top_signals]` and renders the score and density of an `unavailable` axis as `—`. Allow-baseline findings never penalize their axis: an `allow.yaml` entry with `caller` and `reason` costs `0.0`, a legacy entry without them costs `0.5` `lint.allow_override`, and findings already reported by a higher-ranked finding on the same `(path, symbol)` (`dead_tails` > visibility > shape) are counted as `suppressed_by_dominance` instead of scoring.
- `--suggest-rules`: emits deterministic, read-only, `acdd validate`-clean draft `.acdd/lint/` proposals (`settings:` overrides for recurring canonical built-in rules and `forbid_cycles` / `doc_integrity` repository rules for `count >= 2`). Never writes to `.acdd/lint/`.

### Unified architectural and documentation lint (`acdd lint`)

```sh
acdd lint
acdd lint crates/acdd-state --categories arch,docs --severity warn
acdd lint --rule INV-CORE-LEAF --format json
acdd lint --categories all --limit 50 --offset 0
acdd lint --live-edit src/lib.rs
acdd lint --staged
acdd lint --changed
acdd lint --base main
acdd lint --categories all --write-allow
acdd lint --allow-file .acdd/lint/allow.yaml
acdd lint eval
acdd lint eval --rule ARCH-CORE-PURE-NO-IO --format json
```

`acdd lint [TARGET]` runs the unified language-agnostic lint engine over `.acdd/code-map.sqlite` (matching MCP `code_map_lint`):
- Without the `lint` Cargo feature (`--no-default-features`), `acdd lint` stays in `--help` and fails at dispatch with `FEATURE_NOT_COMPILED` ([configuration](configuration.md#state-storage-and-module-toggles)).
- `--live-edit [<PATH>...]`: strictly read-only, non-blocking post-edit advisory pulse (`evaluate_edit_pulse`) designed for `PostToolUse` hooks. Evaluates the live file contents in RAM against a read-only index snapshot and reports, in priority order, syntax errors and `error` rule hits, local duplicate clones, `warn` rule hits, changed public signatures with their external callers and covering tests, reuse hints, and broken doc links. Uses `open_strict_readonly_snapshot` with primary-worktree or RAM-only fallback (zero SQLite writes, blocking locks, or rebuilds), silently skips missing/deleted/ignored/symlink-escaping paths, emits **zero stdout bytes with exit `0`** when clean, and emits `<= 6` priority-sorted advisory lines with exit `0` when triggered (`--format json` returns the full `EditPulseReport`). Without paths it reads one harness `PostToolUse` envelope from stdin (Claude, Codex, Cursor, Gemini, Antigravity shapes) and checks its edit targets (`Edit`, `Write`, `MultiEdit`, `apply_patch`, `replace`, ...), staying silent with exit `0` for empty input, non-edit tools, paths outside the checkout, `hooks.enabled: false`, or `ACDD_HOOKS=off`; `--harness <claude|codex|cursor|gemini|antigravity>` answers a non-empty advisory in that harness's native PostToolUse shape (Claude/Codex `hookSpecificOutput.additionalContext`, Gemini `hookSpecificOutput.additionalContext` for `AfterTool`, Cursor `additional_context`, Antigravity `overwriteResult` = tool result plus advisory; plain stdout would be discarded by Codex) and stays silent when clean; `acdd init --hooks` registers this command with the matching `--harness`.
- `--staged`, `--changed`, `--base <REF>` (mutually exclusive, and exclusive with `--live-edit` and `--write-allow`): restrict lint findings to files in the selected Git change set (`--staged` for staged index changes against `HEAD`, `--changed` for working-tree changes against `HEAD` plus untracked files, `--base <REF>` for changes against `<REF>`). The selected base (default `HEAD`) is also the Git baseline for the `syntax.file_prod_lines_exceeded` and `syntax.cognitive_complexity_exceeded` ratchets and for promoting `exact`/`similar` duplicate groups that contain a changed callable to `error`. Empty diffs report zero findings and exit `0`. When diff-scoped, `syntax.weakened_assertion` warns on a test whose strict or total assertions dropped, whose expected literal changed, or that gained a skip marker compared to the baseline while the same diff changes production callables, `syntax.suppression_growth` warns on a lint, type-check, or warning suppression added without a stated reason, `arch.design_depth.extracted_state_carrier` warns (or errors when configured) on a newly added same-file single-caller private helper with at least `min_params` non-receiver parameters whose caller's cognitive complexity dropped across the ceiling within `ceiling_margin` (all three compare facts against the baseline and report `skipped_rules` with the reason when no baseline revision applies, as in a full-workspace run), and `duplicates.reuse_hint` surfaces semantic reuse hints (`warn`) even when `--categories` is omitted. Exits non-zero only when `error`-severity findings remain inside the diff scope.
- `--categories`: comma-separated `arch`, `duplicates`, `dead_tails`, `cycles`, `syntax`, `docs`, or `all` (omitted defaults to `arch,syntax,docs`). `arch` runs repository rules and the embedded `arch.design_depth.*` rules; `syntax` (including `syntax.test_file_lines_exceeded`, `syntax.test_function_lines_exceeded`, `syntax.special_case` for production test-environment reads or decision literals matching reaching strict assertions without config/second-owner evidence, `syntax.test_without_production_path` with `harness_roots` for tests whose confirmed closure reaches no production callable, `syntax.reachable_stub` for production callables carrying a stub marker or constant-returning literal body reachable from a production entrypoint, and `syntax.always_true_equality` for equality methods returning a constant literal or ignoring their other-operand parameter, and `syntax.swallowed_error` for Rust discarded fallible errors and Rust/Python/TS/JS empty or log-only error handlers, and `syntax.test_strength` for tests with only presence/success assertions, no assertions, or wall-clock sleeps), `duplicates` (production clones plus a test-role pool that compares tests only with tests), `dead_tails`, `cycles`, and `docs` run the built-in checks. See [built-in lint rule IDs](mcp-tools.md#built-in-lint-rule-ids) for every embedded rule ID, its default severity, and its tuning key.
- `--write-allow` (alias `--regenerate-allow`): operator-only command that evaluates all matching lint findings without baseline filtering and atomically writes `.acdd/lint/allow.yaml` (or `--allow-file`) keyed by line-independent `(rule_id, path, symbol, target)` plus the enclosing `caller` of repository-rule findings, carrying over the `reason` of every finding the previous file already accepted. An entry with `caller` only suppresses findings raised inside that callable (a new loop elsewhere in the file still fails); an entry without `caller` matches any caller and is legacy. On a full-workspace run (`--categories all`, no target) an entry matching no finding is reported as a `lint.stale_allow_entry` warning, and each JSON finding carries `caller`, `via`, `axis`, `allow_status`, and `suppressed_by_dominance` where known. Normal `acdd lint`, MCP `code_map_lint`, and `lint.lint` gate runs remain strictly read-only against the allow file, suppressing listed findings while failing on new ones and allowing removed findings without error. `allow.yaml` is excluded from `load_lint_architecture` rule merging and `adapter.digest`, so baseline regeneration never invalidates `.acdd/code-map.sqlite`.
- `--allow-file <PATH>`: optional workspace-confined path overriding `.acdd/lint/allow.yaml` (rejecting parent traversal and symlinks).
- `--rule <ID>`: repeat or pass comma-separated exact rule IDs to filter evaluated diagnostics, `--list-rules`, and `lint eval` (repository rules named after an invariant, such as `INV-CORE-LEAF`, match by their `id`; the rule's `invariant:` field is not matched). A `<category>.<rule>` ID (for example `cycles.scc`, `duplicates.*`, `dead_tails.unreachable`) also enables its owning category on top of `--categories` (or the default set), on both CLI and MCP.
- `--list-rules`: list active repository and embedded lint rules (`id`, `origin`, `category`, `kind`, `severity`, `invariant`, `selectors`, `fix`) from the canonical rule catalog (`--format json` or Markdown; also available via `acdd guide lint`).
- `--no-baseline`: list every production callable above the cognitive-complexity limit without Git baseline suppression (the full debt listing; callables above `max_cognitive_complexity_ceiling` are always listed). Exclusive with `--staged`, `--changed`, `--base`, `--live-edit`, `--write-allow`, and `--list-rules`. Without it, the ratchet follows file renames, splits, and moves: a moved callable keeps the baseline score of the production callable that disappeared from a changed baseline file (Git renames first, then an unambiguous same-language namesake).
- `--no-cache`: re-evaluate instead of reusing the lint report persisted beside the index (`.acdd/code-map.sqlite.lint-report-<n>.json`), then refresh it. Without it, `acdd lint` and `code_map_lint` reuse a report an earlier process evaluated for the same index generation, request, diff, Git baseline commit, live architecture config, and `acdd` build. An edit changes the index generation, so it invalidates the report. The allow baseline still applies live on every page, and `lint.lint` gate checks never read the persisted report.
- `eval` (`acdd lint eval [--rule <ID>]`): evaluates per-rule `examples` (`fail`, `pass`, `skip`) fixtures strictly in memory via SQLite `:memory:` without mutating `.acdd/code-map.sqlite`, reporting per-fixture outcomes and exiting `1` on any mismatch. It runs repository rules' examples, the examples declared under `settings:` for any enabled built-in rule, and the enabled embedded examples of the built-in pack generated for the resolved settings, with or without an index (`not_applicable` items report embedded examples that the configured option values cannot demonstrate and never fail the run).
- `--severity <warn|error>` (`warning` is an alias of `warn`): minimum diagnostic severity threshold (default `warn`).
- `--config`, `--workflow`, `--db`, `--state-db`, `-C <ROOT>`: standard configuration, workflow, database, and worktree overrides; `--format json` returns the structured report.
- `--limit`, `--offset`, `--generation`, `--detail <compact|full>`: standard generational paging matching `code_map_lint`.
- **Budget exhaustion**: a graph query that exceeds its active SQLite query budget (`Interactive` `2s` for point queries and non-score `query analyze`; `WorkspaceScan` `60s` for `acdd lint` and `acdd score` / `AnalyzeMode::Score`; see [limits and freshness](../runbooks/limits-and-freshness.md)) exits non-zero with the same active-budget recovery hint MCP returns (one shared `CodeCommand` layer in `src/state_bridge/` serves CLI and MCP lint, query, and analyze dispatch).
- Exits non-zero when `summary.errors > 0`.

## Unified state lifecycle

Flat `Run` and `WorkflowDef` commands backed by `crates/acdd-state`, `crates/acdd-spec` (`draft`, `roadmap`, `validate`), and `src/state_bridge/` (see [state, tasks & lifecycle](tasks.md) for schemas, locks, and error codes).

### Workspace initialization and specification drafting

```sh
acdd init [--force]
acdd init --hooks <claude|codex|cursor|gemini|antigravity|all> [--mode block|advisory] [--dry-run]
acdd hook pre-tool [--mode block|advisory] [--surface mcp|cli] [--harness claude|codex|cursor|gemini|antigravity]
acdd draft <spec> <slug> [--prefix PREFIX] [--title "Title"]
```

- `init [--force]`: Writes starter `acdd.yaml` (`preset: full`, `workflows_dirs: [.acdd/workflows]`), `.acdd/workflows/default.yaml` (`inherit: code` when `code` module is enabled, otherwise `inherit: base`), and the canonical `.acdd/` protection block in `.gitignore` (keeping `.acdd/workflows/**`, `.acdd/specs/**`, `.acdd/lint/**`, and `.acdd/frameworks/**` trackable), verifying via `git check-ignore` that `.acdd/state.sqlite` is ignored and `.acdd/workflows/default.yaml` stays trackable.
- `init --hooks <harness>`: runs instead of workspace initialization (no `acdd.yaml` rewrite; conflicts with `--force`; plain `acdd init` is unchanged) and idempotently registers the ACDD `PreToolUse` entry (`acdd hook pre-tool [--mode <m>] --harness <h>`) and `PostToolUse` entry (`acdd lint --live-edit --harness <h>`), preserving every foreign key and hook. ACDD-owned entries are exactly those generated shapes (plus the formerly documented `acdd lint --live-edit "$TOOL_INPUT_FILE_PATH"` wiring) and are updated in place (a changed `--mode` never duplicates them); user hooks that only share the prefix, such as `acdd lint --live-edit src/custom.rs`, stay untouched. Native JSON files merged in place: Claude `.claude/settings.json`, Cursor `.cursor/hooks.json`, Gemini `.gemini/settings.json`. Codex (`.codex/hooks.json`) and Antigravity (`.agents/hooks.json`, entries nested under an `acdd` hook group with `PreToolUse`/`PostToolUse` events and Antigravity's own tool names) are delivered as snippets (`status: snippet`): the default output prints the copyable JSON and the file to paste it into, `--format json` returns it as `content`. Merge it into that file yourself; Codex only runs project hooks after you trust them (its hook review prompt). `all` covers every harness. `--mode` is passed through to the registered hook (omit it to follow `hooks.mode`); `--dry-run` writes nothing and prints the merged JSON. Each harness reports `created`, `updated`, `unchanged`, `snippet`, or `error`; an existing file that is malformed, empty, whitespace-only, or mistyped is an `error` for that harness only (bytes untouched, others still processed, exit `1`). Installers are serialized by `.acdd/hooks-install.lock`. The merged file is staged first and published atomically only while the file still matches the merged revision (a new file never replaces one created meanwhile); otherwise it is re-merged (an `error` after repeated changes). An editor save that lands during the final rename itself can still be overwritten.
- `hook pre-tool`: read-only PreToolUse guard. Reads one harness envelope from stdin and prints that harness's native verdict (`--harness`; every harness's keys when omitted), or nothing to allow. It redirects full-file reads, `Grep`/`Glob`, `rg`/`grep`/`cat`/`sed` shell calls, and `lean-ctx` wrappers on indexed paths to `acdd read`/`search`/`docs get` (`--surface mcp` phrases MCP tools), and with `hooks.scope_guard` blocks writes outside the active claim `scope:` or inside `protected_paths` (`acdd extend-scope` guidance) plus `pre_edit_shield` advisories. It opens the index read-only (no writes, rebuilds, or blocking locks) and allows silently on any failure: malformed envelope, unknown tool, unindexed or ignored path, missing index, no `acdd.yaml`, `hooks.enabled: false`, or `ACDD_HOOKS=off`. `--mode` overrides `hooks.mode`. Configuration: [`hooks:`](configuration.md#pretooluse-hooks-hooks).
- `draft <spec> <slug>`: Creates the next sequentially zero-padded specification Markdown file in the configured `specs.<spec>` directory (`milestones` or `plans` by default) via `crates/acdd-core/src/spec/` under `SubsystemId::Spec` without creating `.acdd/state.sqlite`. Populates `DraftReq` (`spec`, `slug`, `prefix?`, `title?`, `workflow?`) and returns `DraftResp` (`spec_id`, `spec_path`, `spec`) under `--format json`.

### Run startup, inspection, and ready queue

```sh
acdd start [<spec> ...] [--goal TEXT] [--name RUN_NAME] [--workflow WORKFLOW] [--scope PATH ...] [--target-base REF] [--worktree | --in-place] [--worktree-path PATH]
acdd status [--run RUN_ID_OR_NAME]
acdd list [--workspace NAME] [--status active|completed|cancelled] [--include-tombstones] [--limit 1..100] [--offset N] [--generation GEN]
acdd show [<node>] [--run RUN_ID_OR_NAME] [--artifact proof|findings|receipt|all] [--include-profile]
acdd context [<node>] [--run RUN_ID_OR_NAME] [--worker WORKER_ID] [--detail compact|full]
acdd next [--run RUN_ID_OR_NAME] [--limit N]
acdd roadmap [spec_id] [--spec NAME] [--all] [--tag TAG] [--field KEY=VALUE] [--group-by AXIS] [--color auto|always|never] [--ready] [--active] [--tasks]
```

- `start`: Starts a new `Run` from `0..N` spec files (`[<spec> ...]`, where the first is the primary spec and any additional specs are persisted in `runs.attached_specs_json`) or an ephemeral `--goal` (materializing `.acdd/run/<run_id>/spec.md`, attaching `--scope` globs as task scope or frontmatter `owners:` on taskless workflows like `audit`), optionally passing `--inputs <JSON|@path>` and `--event <JSON|@path>`. Selects `worktree` (`--worktree`, `--worktree-path`, `--target-base`) or `--in-place` isolation (neutralizing `save: commit` to `none` while preserving `immutable: true`). Maps to `StartReq` (`spec_path?`, `spec_paths`, `goal?`, `run_name?`, `workflow?`, `scope`, `target_base?`, `worktree`, `in_place`, `worktree_path?`, `inputs?`, `event?`, `#[serde(deny_unknown_fields)]`).
- **`status`**: renders active run summary, current gate status, and each task's cumulative review cycles (`review_cycles`: `{count, limit}` against `limits.max_review_cycles`).
- **`list`**: lists runs (`--include-tombstones` includes cleared/completed/cancelled `run_tombstones` with `runs.generation` paging).
- **`show`**: renders the full run tree or one dotted node cursor (`<gate>`, `<task_ref>`, `<task_ref>.<gate>`). Lists persisted `gate_artifacts` metadata (`proof`, `findings`, `receipt`) by default; pass `--artifact proof|findings|receipt|all` for full parsed JSON payloads and `--include-profile` to retain `run.profile_json` on node-level output. Task and task-gate nodes also report `review_cycles` (`{count, limit}`).
- **`next`**: lists currently ready node cursors and topological execution waves.
- **`context`**: reads `.acdd/state.sqlite` (`SQLITE_OPEN_READ_ONLY`) to refresh `ClaimResp` + blackboard without mutating claims or advancing `claim_revision` (ideal for `PostCompact` / `SessionStart(compact)` hooks); pass `--detail compact|full` (`compact` defaults to `<= 24 KiB`; `full` allows up to `48 KiB`).
- **`roadmap`**: displays cross-spec runs, dependency waves, critical-path order, and scope overlaps via `crates/acdd-core/src/spec/` + `SpecRuntimeOverlay` under `SubsystemId::Spec` (by default showing collections with `roadmap: true`; pass `--all` to include `roadmap: false` collections such as `memories`, `--spec <CONFIG_KEY>` to filter by configured `specs:` key, `--tag <TAG>` and `--field KEY=VALUE` to filter by schema tags/fields, `--group-by <AXIS>` to group by `wave`, `spec`, or a schema field, `--color auto|always|never` respecting `NO_COLOR`, and `--tasks` / positional `[SPEC_ID]` to drill down; never creates `state.sqlite`). Maps to `RoadmapReq` (`spec_id?`, `spec?`, `all`, `tags`, `fields`, `group_by?`, `badges`, `ready_only`, `active_only`, `include_tasks`, `archived`, `current_only`) and emits `RoadmapResp` (`group_by?`, `groups`, `waves`, ...) with [`RoadmapSpecEntry`](../../crates/acdd-core/src/spec/types.rs) items (`spec_id`, `title`, `spec`, `path`, `doc_type`, `status`, `badges`, `run_id?`, `worktree?`, `source_worktree?`, `divergence`, `completed_tasks`, `total_tasks`, `active_gates`, `unblocks_specs`, `unblocks_tasks`, `parallel_safe`, `scope_overlaps`, `depends_on`, `blocks`, `tasks`) under `--format json`.

### Gate execution: `claim`, `verify`, `submit`

```sh
acdd claim [<node>] [--run RUN] [--worker ID] [--session-fingerprint FP] [--force] [--steal-remote] [--worktree PATH] [--detail compact|full]
acdd verify <node> [--run RUN] [--worker ID] [--test TARGET] [--claim-revision REV] [--worktree PATH]
acdd submit <node> --action pass|reject [--run RUN] [--worker ID] [--claim-revision REV] [--test TARGET] [--evidence JSON_OR_@PATH] [--findings JSON_OR_@PATH] [--invariant ID ...] [--summary TEXT] [--allow-main] [--worktree PATH]
```

- `claim`: Claims `<node>` (or auto-selects the next ready cursor when `<node>` is omitted) under optimistic concurrency (`claim_revision` + `node_version`), returning the 6-tier budgeted `ClaimResp` (`<= 24 KiB` compact soft cap with `omitted_sections` on overflow, or up to `48 KiB` with `--detail full`). Pass `--force` to take over an active claim (`--steal-remote` required across different host session fingerprints). New managed task worktrees copy the spec from the run worktree; the claim fails with `ACDD_SPEC_SCHEMA_INVALID` when the spec file in the claimed worktree differs from the run `spec_digest`.
- `verify`: Executes the node's `command:`, `call:`, `checks:` (`DomainProvider`), and write-scope perimeter barrier without advancing state. `--test` passes the targeted test filter to `{test_filter}` and `code.seam` (for example on `build` gates).
- **`submit`**: submits `--action pass` or `--action reject` for `claim_revision`:
  - Requires a fresh passing `verify` trace bound to the active `claim_revision` and working tree on gates with `command:`, `call:`, `checks:`, or `proof: command|call` (failing closed with `TASK_PROOF_UNOBSERVED` when absent or stale; `--test` checks trace digest parity without auto-running `verify`), `--evidence` on schema-defined gates (`proofs.review`, `proofs.blueprint`, custom `proofs:`, or inline `scheme:`), and structured `--findings` (optional `kind` defaulting to `defect`, routed via the gate's `fail:` policy) on `reject`. Invalid `--action`, malformed inline JSON / confined `@path` payloads, unsupported `--evidence` on `proof: none` gates, or invalid custom-proof or rejection evidence schemas emit actionable `hint:` diagnostics naming the expected flags, gate schema inspection (`acdd show <node> [--run <run>]` or `acdd --root '<worktree>' show <node>`), and JSON fields.
  - Creates scoped plumbing commits on `save: commit | handoff` (blocking `main`/`master` unless `--allow-main`) and materializes `save.report` (`report_path`).

### Scope, reopening, sync, subtasks, and blackboard

- **`acdd snapshot <save|restore|list|clear>`**: manages Git checkpoints:
  - `--run RUN`: keeps per-task refs (`refs/acdd/snapshots/<run_id>/<task_ref>/r<rev>`); omitting `--run` resolves unambiguously matching active tasks, otherwise standalone `refs/acdd/snapshots/_adhoc/<label>/r<rev>`.
  - `--delete` / `clear`: supports `--rev N`, `--older-than <N><s|m|h|d|w>`, or `--all` (using `--rev`/`--older-than` without `--run` targets standalone refs; see [task snapshots](tasks.md#task-snapshots)).

```sh
acdd extend-scope <node> --path PATH [--path PATH ...] --reason TEXT [--run RUN] [--worker ID]
acdd reopen <node> [--run RUN] [--cascade] [--reason TEXT]
acdd sync [--run RUN] [--rebind-workflow] [--rebind-base]
acdd subtask <task_ref> <subtask_ref> --status pending|in_progress|completed|cancelled [--evidence TEXT] [--run RUN]
acdd blackboard [--action read|post|wait] [--run RUN] [--node CURSOR] [--recipient-node CURSOR] [--subtask-ref REF] [--gate GATE] [--author WORKER] [--topic draft|notes|findings|blockers|decisions|deferred] [--payload TEXT] [--status open|acknowledged|resolved|carried_over] [--limit N] [--offset N] [--generation GEN] [--thread-id CURSOR] [--since-seq N] [--recipient MENTION] [--mentions-only true|false] [--timeout SEC]
acdd swarm claim --worker ID [--run RUN] [--container CURSOR] [--node CURSOR] [--force] [--detail compact|full]
acdd swarm pulse [--run RUN] [--container CURSOR]
acdd swarm wait --timeout SEC [--run RUN] [--container CURSOR]
```

- `extend-scope`: Expands `admitted_scope`. Paths under `.acdd/**` or `protected_paths`, and paths outside the spec `owners` roots when the spec declares them, fail with `OUT_OF_SCOPE_CHANGES`; paths overlapping the declared scope of any other non-terminal task fail with `TASK_SCOPE_CONFLICT`, regardless of worktree isolation. `ScopeMode::Lazy` auto-admission during `verify` applies the same checks.
- `reopen`: Reopens a gate or task container; `--cascade` marks downstream `in_progress`/`completed` dependent tasks stale.
- `sync`: Reconciles spec edits from the run worktree into an active run; in an ACDD-managed run worktree it commits an amended spec to the run branch after the sync plan commits, leaving live task worktrees untouched (`SyncReq`: `run?`, `rebind_workflow`, `rebind_base`); `--rebind-workflow` rebinds non-completed gates against the latest workflow, and `--rebind-base` rebinds `runs.target_base_commit` to the current commit of `target_base` after rebasing the run branch (failing closed with `EXTERNAL_GIT_DRIFT` when `target_base` is not an ancestor of run `HEAD`), returning `SyncResp` (`run_id`, `spec_digest`, `rebound_workflow`, `rebound_base`, `target_base_commit?`, `added_nodes`, `updated_nodes`).
- `subtask`: Transitions subtask state; terminal `completed` or `cancelled` requires non-empty `--evidence`.
- `blackboard`: Reads, posts, or waits on scoped collaboration messages (`open | acknowledged | resolved | carried_over`) across topics `draft | notes | findings | blockers | decisions | deferred` with `@mention` routing (`@<worker_id>`, `@coordinator`, `@agent:<name>`, `@all`), `thread_id`, and monotonic `seq`. `--action wait` requires `--timeout > 0` and defaults `--mentions-only` to `true`. Missing `--topic`/`--payload` on `--action post` or invalid `--action`/`--topic`/`--status` values emit actionable `hint:` diagnostics listing valid options.
- `swarm`: Operational swarm control (`claim` atomically claims the next ready shard/gate; `pulse` returns a `< 5 ms` read-only `SwarmPulseResp`; `wait` blocks up to `--timeout` seconds until the swarm/container settles).

### Run cleanup and integration

```sh
acdd clear [<run_id>] [--run RUN] [--reason TEXT] [--force] [--purge]
```

- `clear`: Cancels/clears a run into `run_tombstones(terminal_status = 'cleared')` and cleans managed worktrees (`--force` overrides dirty worktree checks); `--purge` deletes a single matching already-cleared (`terminal_status = 'cleared'`) tombstone row after manual completion/archival while refusing active runs and `completed`/`cancelled` tombstones.
- Task branch integration: Headless `acdd run` waves land completed task branches internally via `rebase-ff` (`integrate_task_branch`); manual worktree runs integrate via standard `git merge` or `git rebase`, and terminal verification confirms content equivalence by Git `TreeOid` (`TASK_NOT_INTEGRATED`).

### Headless run execution

```sh
acdd run [--run RUN] [--jobs N] [--allow-main] [--dry-run]
```

`acdd run` drives the active `Run` across topological DAG waves using the
resolved `WorkflowDef`:
- Executes mechanical `command:` / `call:` gates directly via `verify` + `submit`.
- Spawns configured `agents.<agent>.runner` processes for agent-assigned gates (clamped to `--jobs 1` when `git.isolation: in_place`), streaming child output and collecting accepted submissions.
- `--dry-run` computes schedulable waves without mutating storage or spawning runners.
- Agent-assigned gates without a configured `runner:` command fail closed with `WORKFLOW_RUNNER_REQUIRED` (manual/subagent orchestration uses `claim` -> `verify` -> `submit` directly).

### Worktree command transit (`exec`)

```sh
acdd exec [--run <RUN_ID_OR_NAME>] [--worker <WORKER_ID>] -- <PROGRAM> [ARGS...]
acdd -C <WORKTREE> exec -- <PROGRAM> [ARGS...]
```

- Resolves the target checkout directory and optional active `run_id` strictly read-only (respecting `SubsystemId::State` and never creating `.acdd/state.sqlite` when absent) in deterministic priority order:
  1. Explicit `-C`/`--root` (or current working directory already inside a linked Git worktree) uses that checkout directory and resolves its bound active run if present.
  2. Explicit `--worker <WORKER_ID>` queries active `in_progress` gate claims across active runs and selects the claimed node/run worktree (failing closed on `0` or `>1` active claims).
  3. Explicit `--run <RUN_ID_OR_NAME>` (or `ACDD_RUN`) resolves the active run and selects `run.worktree` (or the primary root for `in_place`).
  4. Otherwise queries active runs and selects the single active run's worktree (failing closed on `0` runs or `>1` active runs listing candidates).
- Executes `<PROGRAM> [ARGS...]` with `current_dir` set to the resolved worktree, setting `ACDD_WORKSPACE_ROOT`, `ACDD_WORKTREE`, and `ACDD_RUN` (when bound to a run; removed when unbound), inheriting stdio, and exiting with the child's exact exit code (`128 + signal` on Unix signals).

## Server, guide, and plugin tools

```sh
acdd --root /path/to/repository serve
acdd reload
acdd guide init [--force]
acdd guide [topic] [--mcp]
acdd guide query
acdd guide lifecycle --format json
acdd guide acdd
acdd guide gates
acdd guide subtasks
acdd guide code
acdd guide code --mcp
acdd guide docs
acdd tool <domain>_<name> [--args JSON] [--run RUN] [--node CURSOR] [--worktree PATH]
```

- `serve` / `reload`: Starts the stdio MCP server (17 built-in tools + active `DomainProvider` `<domain>_<name>` plugin tools) or reloads running MCP server processes via `SIGHUP`.
- `guide`: Returns capability-filtered CLI-focused guidance across the 11 topics (`query`, `init`, `adapter`, `validate`, `code`, `ast`, `docs`, `lifecycle`, `acdd`, `gates`, `subtasks`), or pass `--mcp` for MCP-tool guidance matching `acdd_guide`.
- `tool`: Invokes a `<domain>_<name>` plugin tool exposed by an active `DomainProvider` with JSON arguments validated against `DomainToolDef.input_schema`.

## Validation

```sh
acdd validate [<PATH>]
```

- **`validate [<PATH>]`**: runs the unified validator (`ValidateReq`: `path?`, `explicit_config?`, `explicit_workflow?`, invoked through `acdd_state::validate` whenever `SubsystemId::Spec` is enabled; `modules.state` controls whether live `StateRuntimeOverlay` run/tombstone checks and bound workflow `commands:` checks run; never creates `.acdd/state.sqlite`):
  - **Config (`acdd.yaml`)**: validates schema keys (`load_adapter_report`, rejecting unknown or removed keys such as inline `architecture:` via `#[serde(deny_unknown_fields)]`), `specs:` entries, `specs_dirs:` (`.acdd/specs/*.yaml`), `lint_dirs:` (`.acdd/lint/*.yaml`), and `linked_workspaces` paths.
  - **Provider-owned config**: `lint_dirs` files (`LINT_VALID`) and workspace unmatched rule-selector warnings are produced by the `code` provider through `DomainProvider::validate_config`; `acdd-state` only merges the findings in `acdd_state::validate`, so the CLI `acdd validate` summary (including warning counts) comes from one path; MCP exposes no validate tool. A provider error appears as a failing diagnostic; no enabled provider means no extra findings.
  - **Workflows (`.acdd/workflows/default.yaml`)**: verifies inheritance, fields, bound commands (when `modules.state` is enabled), `DomainProvider` capabilities, and `modules.required` (`WORKFLOW_VALID` on pass; `ACDD_WORKFLOW_SCHEMA_INVALID` with `FEATURE_REQUIRED_BY_PRESET` in `message` for registry-local requirement mismatches, or `DOMAIN_CAPABILITY_UNAVAILABLE` when a workflow requires a subsystem disabled by workspace `preset:` / `modules:`).
  - **Specs**: validates prefixes, zero-padded digits, `SchemaDef` frontmatter fields and named `items`, unarchived terminal specs, task/item DAG cycles, cross-spec/cross-workspace `depends_on`, scope globs, and protected paths, plus non-blocking `SCOPE_PATH_NONEXISTENT` / `SCOPE_GLOB_UNMATCHED` / `SCOPE_OUTSIDE_OWNERS` warnings for task `scope` entries whose literal directory prefix is missing, whose glob matches no workspace file, or that leave the spec `owners` (`ACDD_SPEC_SCHEMA_INVALID` with structured `diag_code` `SPEC_FIELD_UNKNOWN`, `SPEC_ITEM_UNKNOWN`, or `ITEM_DEPENDENCY_UNKNOWN` on error; omitting `<PATH>` checks the entire workspace).
