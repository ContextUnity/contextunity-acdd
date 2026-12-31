---
name: acdd
description: Load for repository onboarding to ACDD, code discovery, symbol lookup, dependency tracing, impact analysis, graph hygiene, or ACDD task operations. Routes navigation, structural search, and task coordination through ACDD MCP.
---

# ContextUnity ACDD

Use `acdd snapshot save|restore|list|clear [<target>] [--all] [--rev N] [--run RUN] [--delete] [--older-than DUR] [--worktree PATH]` or `acdd_state(action: "snapshot", snapshot_action: "save|restore|clear|list", task_ref: ..., name: ..., delete: ..., older_than: ..., worktree: ...)` for task and standalone (`_adhoc/<label>`) checkpoints. See [task snapshots](../../docs/reference/tasks.md#task-snapshots).

Use ACDD's indexed code graph, AST search, documentation graph, and task tools.
Prefer registered MCP tools; use the CLI (`acdd ...`) for offline operations it
owns, and fall back to local search only when ACDD is unavailable. Active tool
schemas are the authority; see [tool catalog](references/tool-catalog.md) for
signatures, [workflow reference](references/workflow-reference.md) for `WorkflowDef`
options, [lint rules guide](references/lint-rules.md) for authoring repository lint
rules, [architectural & anti-slop audit playbook](references/architectural-audit.md) for running `audit` workflows and closing `lint_guard` findings, and [routing example](references/agents.md.example) for repo setup.
Follow the [STE-inspired writing guide](references/ste-writing.md) when you write instructions, guidance, skills, or documentation.

For repository onboarding or setup, follow the
[onboarding guide](references/onboarding.md). Before authoring or refactoring any
test, load `test-suite-rules`.

## Orient and select workspace

Start with `code_map_overview()` (optionally scoped with `path="..."`) to verify the root, components, languages, and
coverage before assuming a symbol or dependency is absent. All 17 `contextunity-acdd` MCP tools (including `acdd_read`, `acdd_search`, `code_map_*`, `get_doc`, `acdd_claim`, `acdd_verify`, `acdd_submit`, and `acdd_blackboard`) accept `worktree`; pass `worktree` when targeting another checkout rather than dropping to CLI `-C` or full-file `read_file`. Omitting `worktree` uses the canonical server root regardless of active claims.

Worktree selectors resolve explicit paths first, then exact directory name,
literal or zero-normalized numeric prefix, suffix, and substring (first nonempty
tier must be unique). Git-linked worktrees resolve `<primary_worktree>/.acdd/state.sqlite`
and shared locks automatically.

When invoking `acdd` from the CLI (`acdd` on `$PATH`, or a pre-built binary when testing uncommitted schema changes):
- **Builder execution discipline**: Prefer `acdd_read` / `acdd read` on indexed code (`ctx_read` fallback only for unindexed files), batch edits before invoking `cargo`, and run scoped `cargo test -q <filter>` instead of unfiltered workspace test runs.
- **Avoid `-C` / `cd` repetition**: Omit `-C` when your shell CWD is already the target worktree. From another directory, pass relative `-C .worktrees/<name>` (short alias for `--root`) or set `export ACDD_WORKSPACE_ROOT=<worktree> ACDD_RUN=<run>` once per compound command (`ACDD_WORKSPACE_ROOT` -> `ACDD_WORKTREE`; `ACDD_RUN` is inherited by all `--run` options).
- **Batch read-only queries**: Combine independent `acdd query`/`acdd read`/`acdd docs` calls in one shell command instead of issuing many single-command round trips.

### CLI-Only / Swarm Quick Reference (exact flags)

```sh
# 1. Orient, search & inspect code (no rg/grep/cat/read_file on indexed code)
acdd query overview
acdd search "SymbolName" [--scope code|docs|rules|config|all] [--path src/] [--kind function] [--classification production] [--limit 15]
acdd query inspect "src/mod.rs:SymbolName" [--show-source]
acdd query explain "src/mod.rs:SymbolName"
acdd query impact "src/mod.rs:SymbolName" --depth 1    # or: acdd query impact --changes unstaged
acdd query tests "src/mod.rs:SymbolName"
acdd query remove "src/mod.rs:SymbolName"
acdd query analyze [src/] --mode hotspots|boundary|diff_impact|cochange|file_domains [--base main]
acdd ast grep 'fn $NAME($$$ARGS) {}' [--lang rust] [--path src/]

# 2. Layered reads & indexed Markdown docs
acdd read --selector SymbolName [src/mod.rs | --path src/mod.rs] [--detail full]
acdd read src/mod.rs --mode outline|delta|search [--pattern "literal"] [--start-line 1 --line-count 80] [--detail full]
acdd search "query terms" --scope docs [--doc-type architecture]
acdd docs get docs/guide.md [--detail compact | --section "Heading Title"]
acdd docs check

# 3. Hygiene, lint & index refresh (prefer `acdd delta` after edits; reserve `acdd build` for initial/schema rebuilds)
acdd delta [src/mod.rs ...]                            # fast incremental index update for changed files (preferred after edits)
acdd build                                             # full cold/warm rebuild (only when DB is missing or schema/config changed)
acdd lint [src/] --categories all                     # at most one positional [TARGET]
acdd lint --list-rules                                 # list active repo + embedded rules with origin and fix text
acdd lint --categories syntax --no-baseline          # full cognitive-complexity debt without Git baseline suppression (ceiling breaches always report)
acdd lint --live-edit src/mod.rs                       # optional PostToolUse read-only advisory pulse (silent on clean, exit 0; no paths: harness envelope on stdin)
acdd query run duplicates --level symbol --min-lines 5 --path src/
acdd query run dead_tails --path src/

# 4. State lifecycle, blackboard, scope & worktree exec (omit -C on `acdd exec`)
acdd status && acdd next
acdd claim <node_cursor> --worker <worker_id> [--detail full]
acdd context [<node_cursor>] [--worker <worker_id>] [--detail compact|full]
acdd extend-scope <node_cursor> --path "src/extra/**" --reason "justification"
acdd blackboard --action read|post|wait [--topic findings|decisions] [--author <id>] [--recipient @<id>] [--thread-id <cur>] [--since-seq N] [--timeout SEC]
acdd swarm claim|pulse|wait [--container <cur>] [--worker <id>] [--timeout SEC]
acdd verify <node_cursor> [--test <filter>]
acdd submit <node_cursor> --action pass|reject --worker <id> [--evidence @.acdd/tmp/proof.json] [--findings @.acdd/tmp/findings.json]
acdd exec [--run <id|name>] [--worker <worker_id>] -- <program> [args...]
```

## Discovery & read protocol (ACDD-First)

Start every codebase and documentation lookup with ACDD's structural graph and docs tools (MCP when registered, otherwise the `acdd` CLI commands above). Do not use `cat`, `sed`, `head`, or `tail` on indexed code or docs, and do not default to `read_file`/`rg`/`grep` for symbol or doc discovery. Permitted exceptions: use `rg -n` for gitignored/unadmitted paths (`.acdd/run/**`, `.acdd/tmp/**`, `/tmp/**`, build artifacts), exhaustive literal/comment leftover sweeps after renames or removals, or when ACDD is unavailable; use `read_file` for unadmitted/unindexed files or narrow edit-prep fallback when `acdd_read` is unavailable.

1. **Discover symbols, implementations & syntax (`acdd_search`, `ast_grep_search`, `code_map_query`, `code_map_analyze`)**:
   - Locate definitions by name, prefix, FTS5 tokens, or type signature with `acdd_search(pattern=..., scope="code" | "docs" | "rules" | "config" | "all", detail="compact")` (`takes:Type`, `returns:Type`, `prefix*`; filter with `kind:`, `classification: "production" | "test" | "documentation"`, `path:` / `file_path:`). Symbol hits include `inbound_callers` counts and `inspect_selector` arguments; reuse returned `signature` and previews instead of re-reading files.
   - Match structural syntax with `ast_grep_search` (`$NAME`, `$$$SEQ` over `complete_syntax`, `declaration_without_body`, `fragment_probe`).
   - Query covering tests, removal safety, architectural slices, trait/class implementors, untested surfaces, or custom relations with `code_map_query(operation="tests" | "prove_removal" | "slice" | "implementations" | "untested" | "unwired" | "sql")`.
   - Run read-only architecture and change diagnostics with `code_map_analyze(mode="summary" | "hotspots" | "boundary" | "path" | "entrypoints" | "diff_impact" | "cochange" | "file_domains", target=..., to=..., base=...)`.
2. **Trace relationships, callers & blast radius (`code_map_inspect`, `code_map_explain`, `code_map_impact`)**:
   - Call `code_map_inspect` for one declaration's summary, up to 5 direct callers/callees, linked docs, and governing `INV-*` invariants (pass `show_source: true` only when source is missing from previews).
   - Call `code_map_explain` for full paged `incoming`/`outgoing` edges of every kind (`calls`, `imports`, `implements`, `inherits`, `mutates`, `queries_table`, ...).
   - Call `code_map_impact` (`depth: 1`, `direction: "inbound" | "outbound"`, or `changes: "staged" | "unstaged" | "head"`) and `ast_grep_search` across `archive`/`sync`/`restore`/examples/sibling docs before modifying or removing interfaces. `code_map_query(operation="prove_removal")` checks static incoming dependencies (`possible_calls` included) without substituting for runtime tests.
   - Check adjacent modules/formatters for semantic duplicates before adding local grouping/matching/walk helpers, inspect already-populated DTO/domain fields before re-deriving data downstream, split touched production files and callables that exceed the configured `syntax.file_prod_lines_exceeded` / `syntax.cognitive_complexity_exceeded` limits along domain seams (cohesive clusters of mutually referencing symbols), never by line count or into `helpers`/`utils` modules, and guard byte-index slicing with UTF-8 `is_char_boundary` plus empty-scope fail-closed checks.
   - Call `code_map_query(operation="tests")` to traverse verified `calls` paths from `test_case` nodes (`possible_calls` and lexical suggestions remain hints, not verified coverage).
   - *(Unified aliases: `symbol` aliases `selector` and `file_path` aliases `path` across `inspect`, `explain`, `impact`, `query`, and `acdd_read`.)*
3. **Discover & read documentation (`acdd_search(scope="docs")`, `get_doc`)**:
   - Search guides, ADRs, and architecture docs with `acdd_search(pattern=..., scope="docs", include_excerpt=true)`.
   - Inspect structure with `get_doc(path_or_id=..., detail="compact")` (accepts `path`, `file_path`, `doc_id`, or `selector`), then read only the needed section via `get_doc(path_or_id=..., section="...")` (pass `include_candidates=true` only when ambiguous symbol candidates are needed). Archived `*/archive/` docs are excluded from default search and emit no graph edges.
4. **Targeted `acdd_read` (`<= 20 KiB` default; `detail="full"` up to `48 KiB`)**:
   - Mode-aware `pre_edit_shield` summaries specialize per `ReadMode` (`outline`, `snippet`, `lines`, `search`, `delta`), while MCP `acdd_read` applies a 60s-TTL per-server dedup cache on repeated reads.
   - **Full symbol body (`selector=` / `symbol=`)**: Use `acdd_read(selector="SymbolName", context=3)` (optionally `path="..."`, `worktree="..."`) for `edit_file` prep and when a symbol's full body is needed beyond `acdd_search`/`inspect` previews, instead of repeated full-file `read_file`; follow `source_offset` + `generation`.
   - **File outline (`mode="outline"`)**: Use `acdd_read(path=..., mode="outline")` for a declaration/heading map of a known file (`paths: [...]` batches multiple files with `next_path_index` / `remaining_count` continuation).
   - **Git diff (`mode="delta"`)**: Use `acdd_read(path=..., mode="delta")` in code reviews and to inspect uncommitted/baseline diffs on a known file via strict read-only snapshot admission (`open_strict_readonly_snapshot`, zero SQLite writes or rebuilds) plus `evaluate_edit_pulse` advisories, instead of re-reading whole files.
   - **Targeted lines (`mode="lines"`)**: Use for narrow known line coordinates (`<= 20 KiB` default), and pass `detail="full"` (up to `48 KiB`) when a larger slice is needed rather than many small line pages, continuing truncated reads with `next_start_line` / `next_path_index` (read tools never write files). Read Markdown docs (`docs/**`, ADRs, `AGENTS.md`, specs) via `get_doc` / `acdd_search(scope="docs")`, and use `selector`, `outline`, or `mode="search"` before line ranges.
   - **Literal text search (`mode="search"`)**: Use for literal config values, YAML/TOML keys, or string constants scoped with `path:` (`regex=true|false`); use `rg -n` for gitignored or unadmitted paths.
   - **Tool help (`acdd_guide`)**: Call `acdd_guide` / `acdd guide` for built-in schema, tool, and workflow help.
- **Graph hygiene & unified lint (`duplicates`, `dead_tails`, `code_map_lint`)**: Before submitting `build`,
  `polish`, or any code review, run `code_map_query(operation="duplicates", level="symbol", min_lines=5, path=...)` (asymmetric Probe-vs-Workspace scan promoting newly introduced `>= 0.80` diff clones to `Error` and surfacing graph-ranked `0.45..0.80` `reuse_hints` plus Diff X-Ray untouched siblings on passing `verify`),
  `code_map_query(operation="dead_tails", path=...)` (workspace-wide without
  `path`/`target` on integration reviews), and `code_map_lint` (`acdd lint`; defaults to
  `[arch, syntax, docs]`, or `categories: ["arch","duplicates","dead_tails","cycles","syntax","docs"]` / `--categories all`). `syntax` checks stored parser diagnostics (`syntax.parse`), `fact_budget_exceeded`, and `intra_crate_type_homonym` (severity and thresholds come from the lint `settings:` mapping, while AST `cognitive_complexity` and `max_nesting_depth` are recorded in `node.details` telemetry); `cycles` isolates multi-node non-test/non-archive module `imports` SCCs (enforceable at `error` via `forbid_cycles`); `dead_tails` computes workspace-wide
  production liveness first, then reports `phantom_tested`, `dead_tails` (`unreachable`),
  `dangling_calls` (`crate::*`/`super::*`/`self::*`), and—when the lint `settings:` mapping enables it—`dead_tails.unused_public_api`
  (`error` on unused/test-only `pub use` re-exports and `pub` items lacking non-test
  cross-module production callers; in dual `[lib]` + `[[bin]]` crates, binary modules must use explicit `use <crate_name>::...;` imports so cross-target liveness resolves cleanly). Eliminate or reject new
  clones, phantom-tested dead code, dead tails, dangling calls, unused public compatibility APIs, module import cycles, and `acdd-rule` / doc-integrity lint errors.
- **Executable `acdd-rule` blocks & rule settings**: Pair machine-enforceable `INV-*` invariants in
  docs with fenced `acdd-rule` YAML blocks (or `.acdd/lint/*.yaml` `zones`/`rules`/`settings`)
  so `code_map_lint` / `lint.lint` enforces boundaries and `docs.invariants` surfaces `[ENFORCED]`.
  Use `--severity error` for rapid iteration, and `--rule <id>` with full `--generation` pagination
  when reporting workspace totals (never treat page 1 as a total when `has_more` is true).
- **SQL & bounds**: Supply one alias per parameter (`sql` or `query` for read-only
  `SELECT`/`WITH` joins over `path_dictionary` and `node_hash`; see
  [tool catalog](references/tool-catalog.md#sql-columns-and-joins-code-mapsqlite)).
  Queries have a 2s budget, 96 KiB cap, and default page size 20 (max 100); continue
  with the returned `next_offset` / `next_source_offset` and `generation` (`>= 8`-char prefix).

## ACDD workflows and task operations

Embedded workflows (`base`, `code`, `documentation`) or repository `.acdd/workflows/default.yaml`
and `.acdd/workflows/<name>.yaml` overlays (`version: 2`, validated via `acdd validate`, plus ready-to-copy `audit`, `spec_planning`, and `hotfix` templates in `references/acdd-workflow-examples/` and spec schema templates in `references/acdd-spec-examples/`) govern gates,
proof schemas, contours, isolation (`--in-place` overrides to `git.isolation: in_place`, `save: none`,
preserving `immutable: true` on non-committing gates), and `save.report` (written strictly under
`.acdd/reports/*.{md,json}` on pass). Do not assume a hardcoded gate sequence:

| Workflow (`--workflow` / `inherit`) | Purpose & Gate Flow | Typical Launch Command |
|---|---|---|
| `code` (default) | Full software lifecycle (`blueprint_synthesis` -> `tasks` -> `run_tests` -> `polish` -> `integration_review` -> `handoff`) | `acdd start [<spec_path> ...]` or `acdd start --goal "..."` |
| `base` | Minimal worktree-isolated baseline (`gates: []`, `save: commit`) for custom non-code overlays | `acdd start --goal "..." --workflow base` |
| `documentation` | Compiler-free living docs & `acdd-rule` invariant lifecycle gated on `docs.links` + `lint.lint` (`[arch, docs]`) | `acdd start [<spec_path> ...] --workflow documentation` or `acdd start --goal "..." --workflow documentation` |
| `audit` (template) | Read-only `in_place` (`save: none`) review/SAST/hygiene (`recon -> analyze -> triage`) writing `.acdd/reports/{run_name}.md` | `acdd start --goal "..." --workflow audit` (or path to template) |
| `spec_planning` (template) | Read-only `in_place` synthesis & review (`synthesize -> review`) aware of `acdd.yaml` `specs.*` configurations | `acdd start --goal "..." --workflow spec_planning` (or path to template) |
| Custom (`.acdd/workflows/<name>.yaml`, e.g. `hotfix`) | Repo-local workflow overlays (`gates_patch:` / `inherit:`), e.g. `hotfix` (`goal.build -> goal.review -> goal.deliver -> run_tests -> handoff`, skipping `blueprint_synthesis` & `integration_review`) | `acdd start --goal "..." --workflow hotfix --scope <path>...` |

1. Inspect cross-worktree specs, dependency waves, critical paths, and scope-overlap markers via CLI `acdd roadmap [spec_id] [--spec NAME] [--all] [--tag TAG] [--field KEY=VALUE] [--group-by AXIS] [--color auto|always|never] [--ready] [--active] [--tasks]` (MCP `acdd_state` is active-run-only and redirects `roadmap`/`draft` to CLI), then start a run with one of the workflow commands above (adding `--in-place`, `--scope <glob>`, or `--worktree` as needed).
2. Inspect ready cursors (`acdd_state(action="next")` / `acdd next`). For `mode: subagent` gates, the coordinator dispatches `(run, node_cursor, worker_id)` and the **worker itself** calls `acdd_claim` / `acdd claim` first before editing files (default `<= 24 KiB` compact soft cap with `omitted_sections`; pass `detail="full"` for up to `48 KiB`; omit `worktree` under `git.worktrees: managed` so `claim` creates/reuses `.worktrees/<run_name>-<task_ref>`, because passing an explicit `worktree` overrides auto-creation; `session_fingerprint` and full `ClaimResp` bind to the real worker process, which then indexes/syncs `ClaimResp.worktree` via `acdd -C <ClaimResp.worktree> build` or MCP `worktree` before reading/querying code and works strictly inside `ClaimResp.worktree`); after initial claim, reload state via read-only `acdd context` / `acdd_state(action="context")` instead of re-invoking `acdd_claim`. The coordinator calls `acdd_claim` directly only for `mode: inline` gates or dead-worker recovery.
3. Follow `ClaimResp` (`contract`, `guidance`, `unresolved_findings`, `pre_task_slice`
   including `predecessor_proofs`, `blackboard`, and `context_lenses`). Stay within
   admitted write scope (`in_write_scope: ALLOWED`). Use
   `acdd_state(action="extend_scope", ...)` (`acdd extend-scope`) for paths
   inside the spec `owners` roots; the engine rejects paths outside them
   (`OUT_OF_SCOPE_CHANGES`) and paths any other open task declares
   (`TASK_SCOPE_CONFLICT`). Escalate on `acdd_blackboard`
   (`topic: decisions`) instead of extending into another task's surface. Keep scratch files in `.acdd/tmp/`. When updating
   documentation or running a pre-handoff documentation scan in a repository
   that maintains a `website/` site (`website/pages/`, `website/templates/`,
   `website/sync-docs.py`), reconcile affected `website/` sources in the same
   scope and verify `./website/build.sh --check` (`sync-docs.py && zola build && zola check`).
4. Verify via `acdd_verify(node=..., test_target=...)` (`acdd verify <cursor> [--test <filter>]`)
   before submitting command/check gates, targeting the same claimed worktree
   (`ClaimResp.worktree`) for both `verify` and `submit` so `execution_digest` and
   candidate trees bind (`TASK_PROOF_UNOBSERVED` otherwise).
5. Submit via `acdd_submit` / `acdd submit` (`pass` or `reject`). Note that `rearchitect` is a strictly **read-only architectural diagnosis and spec-amendment role** — coordinators must never ask `rearchitect` to edit production code. For review gates, supply each `custom_evidence.contours.<name>` entry as an object (`{"applicable": true, "evidence": "..."}`), not a plain string. For large JSON proofs (`> 8 KiB`, e.g. `blueprint`), write `.acdd/tmp/<name>.json` and submit via `acdd submit <cursor> --action pass --evidence @.acdd/tmp/<name>.json`, keeping `tasks` keys as plain unquoted `task_ref` IDs (no extra inner quotes or `{}`). Note `acdd run`
   requires shell `runner:` commands on roles (`WORKFLOW_RUNNER_REQUIRED` when roles
   use `mode: subagent` without `runner:`); subagent orchestration coordinates
   explicit `claim` / `verify` / `submit` steps. On `TASK_CANDIDATE_MISMATCH`,
   restore via Git or `acdd reopen` and renew verification/review.



## Large scopes & parallel subtasks

- **Prefer separate same-wave tasks** (each with its own worktree and disjoint `scope:`) whenever independent modules or crates can land separately.
- **Use `subtasks` inside one wide task** when multiple crates/packages or `>15-20` files must land in one atomic commit (e.g., a repo-wide refactor or shared lint-threshold ratchet):
  1. Declare per-crate/per-module `subtasks` with strictly disjoint write paths in the task spec (plus an optional final sequential subtask for shared config/threshold updates).
  2. Never send one builder to edit 3+ crates at once: dispatch one worker per `subtask_ref` inside the claimed task worktree — **in parallel** only across strictly disjoint paths (never two writers on the same file), or **sequentially** when files overlap.
  3. Each worker marks `acdd subtask <task_ref> <subtask_ref> --status in_progress`, runs scoped check/tests for its slice, and records terminal proof via `acdd subtask <task_ref> <subtask_ref> --status completed --evidence "<verified summary>"` (MCP: `acdd_state(action="subtask", ...)`).
  4. Once every subtask is `completed` or `cancelled`, run the task-level `acdd verify` and `acdd submit` (`save: commit | handoff` enforces terminal evidence on all subtasks).

## Context refresh after compaction

When a host session compacts context (Claude `PostCompact` or Codex `SessionStart(compact)` hooks), reload gate authority without re-claiming:

```bash
acdd context [<node>] [--run <name>] [--worker <id>] [--detail compact|full]
```

MCP equivalent:

```json
{"action": "context", "node": "T-03.build", "worker_id": "builder", "detail": "compact", "format": "json"}
```

This call is strictly read-only (`SQLITE_OPEN_READ_ONLY`) and must not create `.acdd/state.sqlite` or mutate `claim_revision`.

## Tool hooks (`acdd init --hooks`)

Prose rules lose to habit over long sessions; install physical hooks once per repository instead:

```sh
acdd init --hooks all --dry-run          # preview merged configs and snippets, writes nothing
acdd init --hooks claude [--mode advisory]   # or codex | cursor | gemini | antigravity | all
```

It idempotently merges a `PreToolUse` entry (`acdd hook pre-tool`, redirects raw `Grep`/`Glob`/full-file `Read`/`rg`/`cat`/`sed`/`lean-ctx` on indexed code to ACDD, and blocks writes outside the claim `scope:`) and a `PostToolUse` entry (`acdd lint --live-edit --harness <h>`, a read-only post-edit advisory that reads the harness envelope from stdin and answers in that harness's native response shape: silent and exit `0` when clean) into `.claude/settings.json`, `.cursor/hooks.json`, and `.gemini/settings.json`, preserving your own hooks; Codex (`.codex/hooks.json`, trust the project hooks) and Antigravity (`.agents/hooks.json`) print JSON to paste into that file. Existing empty or malformed files are errors, never overwritten. Reruns report `unchanged`.

- A blocked call names the replacement command; follow it. `hooks.mode: advisory` (or `--mode advisory`) allows and only advises.
- Escape hatches: `ACDD_HOOKS=off` in the environment, `hooks.enabled: false` or `hooks.scope_guard: false` in `acdd.yaml`; unindexed, gitignored, and narrow reads are always allowed. To widen scope after a scope-guard block, run `acdd extend-scope`.
- `pre_edit_shield` (from `acdd read`) lists the rules governing the file (`inv=`, `callers=`) with `lines=X/max`, `dir_entries=Y/max`, and active lint counts; `acdd claim` adds Canonical Owners, a projected `pre_task_slice` when the blueprint overflows, and live `budget` (`max_net_loc`, `approved`, `net_loc`, `remaining`); `acdd verify` reports ratchet findings (`file_growth`, `complexity_regression`, `new_public_symbol`, `new_file`).
- Manual wiring for `acdd lint --live-edit` takes either explicit paths or the envelope on stdin:

```json
{ "hooks": { "PostToolUse": [ { "matcher": "Edit|Write|MultiEdit", "hooks": [ { "type": "command", "command": "acdd lint --live-edit" } ] } ] } }
```

Workflows that opt into `lint.edit_pulse` in gate `context:` also surface uncommitted edit-pulse advisories and `specs.memories` owner overlaps during `acdd context` / `acdd_claim`.

## Blackboard

- **Semantic `acdd blackboard` (`read | post | wait`)**: Topics are `draft`, `notes`, `findings`, `blockers`, `decisions`, and `deferred`
  (`action: "read" | "post" | "wait"`). Use `notes` only for non-obvious technical context—do
  not duplicate routine passing checks or gate status. Record accepted architectural
  decisions (`decisions`), blocking constraints (`blockers`), and non-blocking
  follow-ups (`deferred` with an owner) before delivery; blackboard supplements
  authority and never replaces proof. Use `--recipient @<worker_id>|@coordinator|@agent:<name>|@all`, `--thread-id`, `--since-seq`, and `--action wait --timeout <sec>` (`mentions_only: true` by default) for zero-token peer coordination.
- **Periodic architect audit & configurable intervals**: Workers bound in `.acdd/run/sessions.json` emit a debounced `@agent:coordinator [ACDD Audit Pulse]` note on `blackboard` every `auditIntervalMinutes` (default `15`, configured in `.agents/guard-budget.json`, env `ACDD_GUARD_AUDIT_MINUTES`, or overridden per session via `"audit_interval_minutes": <N>` in `.acdd/run/sessions.json` by the coordinator or architect). Background architects inspect the live diff and post targeted directives by name (`@<worker_id>` to steer/adjust, or `@agent:coordinator` with a replacement prompt to kill and respawn the worker).
- **Operational `acdd swarm` (`claim | pulse | wait`)**: Use `acdd swarm claim` (`acdd_state(action="swarm_claim")`) to atomically claim the next ready shard, `acdd swarm pulse` (`swarm_pulse`) for a `< 5 ms` read-only status snapshot, and `acdd swarm wait --timeout <sec>` (`swarm_wait`) to block until a swarm or container settles. Whenever `swarm.supervisor` posts a `Wake` message on `blackboard` (`@agent:supervisor`, e.g., `escalated`/`stuck`/`stalled`/`reject`/`failed`), the coordinator MUST manually launch the configured `swarm.supervisor.agent` model/agent to inspect and unblock the stalled/escalated work (until `acdd up` automates it) rather than leaving the wake unread.

Before rejecting a review, post structured `findings` naming the affected code,
defect, and concrete remediation, then reference that returned message ID in
`rejection_findings.blackboard_message_id` on `acdd_submit(action="reject")` (with
`kind` matching the gate's `fail:` route map—e.g. `"defect"` or `"architectural_drift"` for `reset_context: true`).
After claim, `ClaimResp.unresolved_findings` carries open findings while
`ClaimResp.blackboard` carries active context (`decisions`, `blockers`, untargeted/current-gate
messages); use `acdd_blackboard(action="read", ...)` (`limit` default `50`, max `100`, narrowed with `topic`, `since_seq`, or a smaller `limit` on large runs to stay under response byte caps)
if a message payload was truncated.
