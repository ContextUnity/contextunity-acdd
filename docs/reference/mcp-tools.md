---
doc_type: api
title: MCP tool reference
---

# MCP tool reference

The server exposes **17 built-in static tools** over standard input and output
(8 code tools, 1 docs tool, 3 core tools, 5 state tools; each tool is owned by exactly one subsystem in the `SUBSYSTEMS` table of `acdd-core`, or is an always-on core tool such as `acdd_search`), plus any dynamic
`<domain>_<name>` plugin tools registered by active `DomainProvider`
implementations. Start with `code_map_overview` to identify the indexed
workspace. Search for a symbol, inspect its exact identifier, then use graph
tools at a narrow scope. Check the reported path and line in source before acting
on a structural inference.

## Description layers

A client receives three texts for this server. Keep each fact in one layer.

| Layer | Source | Write |
| --- | --- | --- |
| Server instructions | `instructions` on the MCP server handler | Cross-tool budget and the first call: 96 KiB maximum (lower configured limits apply), 2 second SQLite budget, start at `code_map_overview`, continue a page with `offset` and `generation`, prefer `detail=compact`. |
| Tool description | `description` on each tool | What that call returns, plus one limit the schema cannot express. |
| Input schema | Description on each input field | Accepted values, defaults, and pairings such as nonzero `offset` with `generation`. |

Selector grammar, SQL shape, proof objects, and examples stay in this page and in `acdd_guide`. Verify a changed sentence against the handler in `src/mcp/tools/` and the query implementation it calls. Connection and the first-call check stay in [MCP setup](mcp-setup.md).

## Efficient navigation

MCP navigation accepts unified parameter spellings alongside the canonical fields:

| Tool | Canonical field | Accepted aliases |
| --- | --- | --- |
| `code_map_overview` | `path` | `file_path` (optional workspace-relative directory or file scope) |
| `acdd_search` | `pattern`, `path` | `query`, `file_path` / `component`; `scope` (`code` [default], `docs`, `rules`, `config`, `all`) |
| `code_map_inspect` | `selector`, `path` | `symbol`, `file_path` respectively |
| `code_map_explain` | `selector`, `path` | `symbol`, `file_path` respectively |
| `code_map_impact` | `selector`, `path` | `symbol`, `file_path` respectively |
| `acdd_read` | `path`, `selector`, `pattern`, `line_count` | `file_path`, `symbol`, `query`, `max_lines` (`lines`) respectively |
| `ast_grep_search` | `pattern`, `path` | `query`, `file_path` respectively |
| `get_doc` | `path_or_id` | `path`, `file_path`, `doc_id`, `selector` |
| `code_map_analyze` | `target`, `mode` | `path`, `file_path`, `selector` alias `target`; optional `mode`, `to`, `base` |
| `code_map_lint` | `target` | `path`, `file_path`; omission lints the full workspace |
| `code_map_query` | `operation`, `selector`, `path` | `symbol` / `query` (`selector`), `file_path` (`path`); `sql` selects read-only SQL mode |

Aliases are explicit optional properties in the published `tools/list` schemas;
the canonical field is not required when an alias supplies the value. Handlers
normalize these fields before querying. Supply one spelling per value; a nonempty
canonical field together with an alias is a duplicate-field error. Unrecognized
parameters fail fast with `rejected_arguments`, returning supported parameters,
fuzzy matches, and cross-tool or parameter redirect hints when common mismatches
occur (such as `query` on `get_doc`).
`code_map_query` resolves its separate optional fields as described under
[SQL](#sql-queries).

Recommended navigation sequence:

- **`code_map_overview`**: confirm workspace root, generation token, and indexed language/doc counts.
- **`acdd_search`**: find candidate symbols, docs, rules, and config (`scope`: `all | code | docs | rules | config`; reuse search previews directly when sufficient).
- **`code_map_inspect` / `code_map_explain`**: inspect one declaration's summary (`inspect`) or direct incoming/outgoing edges (`explain`).
- **`acdd_read`**: read complete digest-verified symbol bodies (`max_body_lines` optional) instead of slicing files manually.
- **`acdd_search(scope="docs")` / `get_doc`**: triage sections with `acdd_search(scope="docs", include_excerpt=true)`, view outlines with `get_doc(detail="compact")`, and read one section with `get_doc(section="...")`.
- **`code_map_query(operation="tests" | "prove_removal")`**: trace verified `calls` paths from `test_case` nodes and assess static incoming dependencies before deleting symbols.
- **`code_map_lint` & `code_map_analyze`**: run unified architectural/hygiene rules (`code_map_lint`), summary diagnostics/cycles/syntax (`mode="summary"`), or read-only `hotspots`, `boundary`, `path`, `entrypoints`, `diff_impact`, `cochange`, `file_domains`, `score` (with optional `base` for exact baseline deltas), and `worktree_diff` (read-only cross-worktree overlap/conflict slice) analysis (`code_map_analyze`).
- **`worktree` selector**: pass optional `worktree` on any tool call when targeting a secondary Git worktree (see [worktree selection](#worktree-selection)).

## Output format

Every tool schema accepts an optional `format` value: `markdown` or `json`.
Omit it for readable Markdown; `format: "json"` returns the semantic value as
JSON text for clients that decode the result. The same selection is available on
navigation, docs, guide, state, and plugin tools. Invalid values are rejected
before the operation runs. Formatting does not change query scope, pagination,
or state evidence.

Markdown blackboard reads preserve topic, gate, status (`open | acknowledged | resolved | carried_over`),
and newest-first ordering. Blockers use a caution callout that retains their
identity and available metadata.

State tools use the dedicated lifecycle layout: summaries retain dependencies,
run/gate statuses, budgeted `ClaimResp` tiers (`contract`, `guidance`, `diff`,
`context`, `blackboard`, `traces`), and verification observations. See the
[task lifecycle Markdown contract](mcp-markdown-contracts.md#task-lifecycle).

Claim/context blackboard bundles include untargeted and current-gate messages.
Active `decisions`, `findings`, and `blockers` also remain eligible across gates,
retaining their original gate and subject to the 6-tier `ClaimResp` byte budget.
Explicit gate `tools` / `tools_add` / `tools_remove` declare role tool
allowlists layered over `default_tools` in the active v2 `WorkflowDef`.

## Tools

### Layered file reader

`acdd_read` and CLI `acdd read` share one layered file and symbol reader and respect `response.detail` (`compact` by default):

- **Modes (`mode`)**:
  - `auto` (default): selects `snippet` when `selector` is set, `search` when `pattern` is set, and `lines` otherwise.
  - `lines`: 1-based numbered source lines (`start_line`, `line_count` `1..=10,000`, default `100`; works without an index).
  - `raw`: exact text preserving original line endings (works without an index).
  - `search`: substring or `regex: true` search starting at `start_line` with `context` lines (`0..=100`, default `0`) and `line_count` default `100`; directory/glob searches group hits under `## <path>` headers and exclude `**/archive/**` unless `path` targets `archive`.
  - `delta`: unified Git diff against `baseline`, the active task's candidate baseline, or `HEAD`.
  - `outline`: Markdown heading tree (`docs` module) or AST declaration list (`code` module); `paths: [...]` batches multiple files.
  - `snippet`: complete digest-verified symbol body (`selector` or alias `symbol`, optional `path` to disambiguate), paged cleanly via `source_offset` + `generation`.
- **Argument aliases & helpers**:
  - `end_line`: inclusive end line computed from `start_line`.
  - `lines`: range string (`"100-200"`, `"100..200"`) or integer count.
  - `max_lines` / `file_path` / `query` / `symbol`: aliases for `line_count`, `path`, `pattern`, and `selector` (passing both canonical and alias non-null values is rejected).
  - **Workspace-prefix stripping**: absolute paths inside the workspace automatically normalize to relative paths.
  - **Enclosing symbol footer**: reading raw lines inside an indexed function/struct appends a compact `Enclosing: \`<kind> <name>\` — acdd_read(...)` hint with its exact `selector`.
  - **Pre-edit shield (`pre_edit_shield`)**: names only rules whose `from:` selector governs the read file (never rules where it is merely a `to:` target), ordered `inv=` and `callers=` first so the 1024-byte shield never truncates them, followed by structural headroom (`lines=X/max`, `dir_entries=Y/max`) and the file's active lint counts. CLI `acdd read --mode outline` no longer repeats the full `governance.arch_rules` array. `code_map_overview` and `ClaimResp` add a compact Canonical Owners list derived from the active `single_owner` rules; `hook pre-tool` attaches the shield to in-scope `Edit`/`Write` calls ([CLI](cli.md#workspace-initialization-and-specification-drafting)).
- **Safety & bounds**:
  - **Inline budget & 48 KiB cap**: `lines` and `raw` default to `<= 20,480` bytes (`20 KiB`) inline (`detail="compact"`), returning `truncated: true` with `next_start_line` (single-file) or `next_path_index` and `remaining_count` (batch `paths`); `detail="full"` retains the `48 KiB` slice ceiling (`49,152` bytes), and lines above `1 MiB` error cleanly.
  - **Binary & secret guards**: NUL bytes in the first `8 KiB` return `BINARY_FILE`; symlinks, path traversal, and `sensitive` patterns are blocked on direct file and directory reads, with built-in `SENSITIVE_FILE` denials for `.git`, `.env*`, `.acdd/*.sqlite*`, and `.acdd/command-log-debug--*` (see [sensitive paths](configuration.md#sensitive-reader-paths)).
  - **Active gate hints**: when a task gate is claimed in the selected worktree, responses include `in_write_scope: ALLOWED|OUT_OF_SCOPE` and copy-ready graph/verify/blackboard hints.

### Built-in MCP tools & CLI parity

Every static capability runs over identical index and state engines on both surfaces (`<domain>_<name>` plugin tools map to `acdd tool <domain>_<name>`):

| MCP Tool | CLI Equivalent | Purpose |
| --- | --- | --- |
| `code_map_overview` | `acdd query overview` | Summarize workspace-wide counts, languages, docs hubs, entrypoints, topology, skipped files (`oversized`/`unreadable`/`binary`), tracked-directory coverage, and per-workspace coverage, or scope counts/languages/files to one `path` / `file_path`. |
| `acdd_search` | `acdd search` / `acdd query search` / `acdd docs search` | Unified federated search across code symbols (with `inbound_callers` counts and weighted RRF), indexed Markdown docs (`doc_type`, `include_excerpt`), `ARCH-*`/`INV-*` rules, and config (`scope`: `code` [default], `docs`, `rules`, `config`, `all`). |
| `code_map_inspect` | `acdd query inspect` | Inspect one symbol's signature, docstring, caller/callee summary, governing invariants, and linked docs (`include_coverage` off by default). |
| `acdd_read` | `acdd read` | Read line slices, search matches, Git deltas, outlines, or digest-verified symbol bodies (read-only; never writes files). |
| `code_map_explain` | `acdd query explain` | List direct `incoming`, `outgoing`, or `both` relationship edges and analysis gaps for a symbol. |
| `code_map_impact` | `acdd query impact` | Trace multi-hop blast radius (`inbound` / `outbound`) for a symbol or `--changes staged\|unstaged\|head`. |
| `code_map_query` | `acdd query tests\|remove\|run\|sql` | Execute named graph operations (`tests`, `prove_removal`, `slice`, `unwired`, `untested`, `implementations`, `duplicates`, `dead_tails`, `sql`). |
| `code_map_lint` | `acdd lint` | Evaluate architectural (`acdd-rule` / `.acdd/lint/*.yaml`), `docs`, `syntax`, `duplicates`, `dead_tails`, and `cycles` rules. |
| `code_map_analyze` | `acdd query analyze` / `acdd score` | Read-only diagnostics (`summary`, PageRank `hotspots`, `boundary`, `path` with `to`, `entrypoints`, `diff_impact`, `cochange` with optional `base`, `file_domains` cohesion classification, `score` with optional `base`, `worktree_diff` cross-worktree conflict slice), stored syntax lint, cycles, and read-only SQL. |
| `ast_grep_search` | `acdd ast grep` | Match structural Tree-sitter patterns (`$NAME`, `$$$SEQ`) narrowed by indexed file candidates. |
| `get_doc` | `acdd docs get` | Read a document outline, specific heading section, citations, verified symbol references, and opt-in ambiguous candidates (`include_candidates: true`). |
| `acdd_guide` | `acdd guide` | Return capability-filtered usage guidance across 12 built-in topics (`query`, `code`, `ast`, `lint`, `docs`, `acdd`, ...). |
| `acdd_state` | `acdd start\|status\|swarm\|...` | Drive active-run lifecycle actions (`start`, `status`, `list`, `show`, `next`, `context`, `observability`, `extend_scope`, `reopen`, `sync`, `subtask`, `snapshot`, `clear`, `run`, `swarm_claim`, `swarm_pulse`, `swarm_wait`; `workflow` and `rebind_workflow` parameters; `roadmap`/`draft` redirect to CLI). |
| `acdd_claim` | `acdd claim` | Atomically claim a ready or active gate node and assemble its 6-tier `ClaimResp` envelope (`<= 24 KiB` compact soft cap with `omitted_sections`, `48 KiB` with `detail="full"`). |
| `acdd_verify` | `acdd verify` | Run gate shell `commands:`, `call:`, `checks:` (`code.seam`, `lint.lint`, `docs.specs`, `spec.deltas_applied`), and write-scope barrier without advancing state. |
| `acdd_submit` | `acdd submit` | Submit `pass` or `reject` (`custom_evidence`, structured `findings`, commits, reports, archive/prune). |
| `acdd_blackboard` | `acdd blackboard` | Read, post, or wait on scoped coordination messages (`draft`, `notes`, `findings`, `blockers`, `decisions`, `deferred`) with `@mention` routing, `thread_id`, and monotonic `seq`. |

In addition to the 17 built-in static tools above (with retired `code_map_tests`, `code_map_prove_removal`, `code_map_search`, and `search_docs` permanently reserved and redirecting callers to `code_map_query` / `acdd_search`), active `DomainProvider` plugins
can register domain-scoped tools as `<domain>_<name>` (dispatched dynamically by
`src/mcp/tools/dispatch.rs` when `modules.domains.<domain>` is enabled). See
[state, tasks & lifecycle](tasks.md) for action schemas, receipts, and recovery,
and the `acdd` skill for agent execution workflows.

Look up `acdd.yaml` `preset:` (`full`, `index`, `spec`, `state`, `minimal`) in [configuration](configuration.md#state-storage-and-module-toggles); `preset: spec` enables `get_doc`, `acdd_search`, `acdd_read`, and `acdd_guide` in MCP while keeping state disabled. Registry-local `modules.required` mismatches emit `ACDD_WORKFLOW_SCHEMA_INVALID` with `FEATURE_REQUIRED_BY_PRESET` in `message`, whereas an effective workspace-vs-workflow capability mismatch emits `DOMAIN_CAPABILITY_UNAVAILABLE`.

### `acdd_state` parameters (`start` / `sync` / `show` / `context`)

Both `start` and `sync` payloads enforce `#[serde(deny_unknown_fields)]` (unknown or removed fields fail closed during deserialization):

- **`action="start"` (`StateInput` → `StartReq`)**: MCP `StateInput` accepts `spec_path?`, `spec_paths?`, `goal?`, `run_name?`, `workflow?` (`base | code | documentation | debloat | <path>`), `scope?` (list of globs for `--goal`), `target_base?`, `create_worktree?`, `in_place?`, `worktree_path?`, and `worktree` (`true` to create a managed worktree, or a worktree selector), which `src/mcp/tools/state_tools.rs` maps onto `StartReq` (`spec_path?`, `spec_paths`, `goal?`, `run_name?`, `workflow?`, `scope`, `target_base?`, `worktree: bool`, `in_place: bool`, `worktree_path?`).
- **`action="sync"` (`SyncReq` → `SyncResp`)**: `SyncReq` accepts `run?` and `rebind_workflow` (`bool`, rebinding non-completed gates against the latest resolved workflow); `SyncResp` returns `run_id`, `spec_digest`, `rebound_workflow` (`bool`), `added_nodes`, and `updated_nodes`.
- **`action="show"` (`StateInput` → `ShowReq`)**: accepts `run?`, `node?`, `artifact?` (`proof | findings | receipt | all` to include parsed artifact JSON payloads alongside default artifact metadata), and `include_profile?` (`bool`, defaulting to `false` to omit `run.profile_json` on node-level output).
- **`action="context"` (`StateInput` → `ContextReq`)**: accepts `run?`, `node?`, `worker_id?`, and `detail?` (`compact` default `<= 24 KiB`, or `full` up to `48 KiB`).
- **`action="swarm_claim" | "swarm_pulse" | "swarm_wait"` (`StateInput`)**: operational swarm actions accepting `run?`, `container?`, `node?` / `worker_id?` (`swarm_claim`), and mandatory `timeout_seconds` (`> 0` for `swarm_wait`). `swarm_pulse` runs `< 5 ms` read-only (`SwarmPulseResp`); `acdd_blackboard(action="wait")` accepts `thread_id?`, `since_seq?`, `recipient?`, `mentions_only?` (default `true`), and mandatory `timeout_seconds`.
- **CLI-only spec DTOs**: `DraftReq` / `DraftResp`, `ValidateReq`, and `RoadmapReq` / `RoadmapSpecEntry` belong to the stateless `crates/acdd-spec` CLI commands (`acdd draft`, `acdd validate`, `acdd roadmap`); see [CLI reference](cli.md) for their exact JSON field contracts.

## Built-in guide

`acdd_guide` and CLI `acdd guide <topic>` use the same producer, resolved
adapter, and response formatter. Omitted or blank MCP topics select `query`. The
`query` response retains its navigation fields and adds a capability-filtered
`topics` array across the 11 topics:

| Topic | Guidance | Required capability |
| --- | --- | --- |
| `query` | Existing navigation and topic index | Always available |
| `init`, `adapter`, `validate` | Configuration creation, syntax, and workspace validation | Always available |
| `code`, `ast` | Verified navigation, structural search, and language capabilities | `code` |
| `docs` | Search, outlines, source reads, frontmatter, and invariants | `docs` |
| `lifecycle` | Claims, verification, submission, role runners, rejection recovery, and commits | `state` |
| `acdd` | Unified `Run` / `WorkflowDef` lifecycle (`worktree`, `in_place`) | `state` |
| `gates` | Conditions, workflow routes, persistence, and `DomainProvider` hooks | `state` |
| `subtasks` | Subtask status, mandatory evidence, and delivery checks | `state` |

Known disabled topics return `{}` on both surfaces. Disabling `blackboard`
removes blackboard fields from `acdd` / `lifecycle` guidance. Unknown topics
return the `unknown guide topic` diagnostic. `init` bypasses adapter loading and
requires `force: true` (CLI `--force`) to replace existing files.

The guidance topics return structured Markdown or JSON (`format: "json"`).
See [headless execution](cli.md#headless-run-execution) and
[CLI server and guide usage](cli.md#server-guide-and-plugin-tools).

## Worktree selection

Every built-in and plugin MCP tool accepts an optional `worktree` selector:

- **Omitted (default)**: targets the MCP server's root workspace (active claims never silently switch roots).
- **`"."` or path with `/` (`\`)**: selects the server root or an explicit directory path (`WORKTREE_NOT_FOUND` if missing).
- **Short name / substring matching** (searches Git-registered worktrees and `.worktrees/*` in tier order):
  1. Exact directory name.
  2. Literal prefix or zero-normalized numeric prefix (`"23"` matches `"023"`).
  3. Literal suffix.
  4. Literal substring (e.g. `worktree: "sql-schema"`).
- **Disambiguation**: the first non-empty tier must match a single worktree (`WORKTREE_AMBIGUOUS` on ties).
- **Database isolation**: each worktree uses its own `acdd.yaml` and `.acdd/code-map.sqlite`, while linked Git worktrees share `<primary_worktree>/.acdd/state.sqlite`.
- **CLI equivalent**: CLI query commands use `--root <PATH>`, while state commands (`claim`, `verify`, `submit`) accept `--worktree <PATH>`.

## Selectors and graph queries

- **Selector syntax**:
  - **Known symbol / file**: pass a unique symbol name directly (or an identifier returned by `acdd_search(scope="code")`), or pass a file path to select that module/file.
  - **Qualified selectors** use `path:name`, `path::name`, `path:known_kind:name` (for registered node kinds), `Type::method` / `path + Type.method`, or `path:line` / `path#Lline` (narrowest symbol covering that line). With a `path` scope, unresolved selectors also check declarations reached by one resolved import binding, including re-exports.
  - **Prefixes & ambiguity**: relative paths accept `./`, `file:`, or `file://`. Add the path when a bare name matches both a module and a symbol. Markdown belongs in `get_doc` / `acdd_search(scope="docs")`.

- **`code_map_query` operations & aliases**:
  - **Supported operations**: `overview`, `inspect`, `explain`, `impact`, `tests`, `prove_removal`, `slice`, `unwired`, `untested`, `implementations`, `duplicates`, `dead_tails`, and `sql` (aliases: `doctor` -> `overview`; `search` / `discover` / `find` -> symbol search).
  - **`impact` & direction**: `code_map_query(operation="impact")` defaults to depth `2`, while `code_map_impact` defaults to depth `1`. Direction defaults to `inbound` (`outbound` follows outgoing dependencies).
  - **`unwired`**: lists functions/methods with no static caller, excluding classified entrypoints (`summary.excluded_entrypoints_count` reports excluded entries; not a dead-code proof).
  - **`dead_tails`**: evaluates workspace-wide production liveness first and returns scoped `phantom_tested` (tests-only), `dead_tails` (zero prod/test reachability), and `dangling_calls` (unresolved `crate::`/`super::`/`self::` refs).
  - **`inspect` & `explain`**: return the same compact symbol summary and citation layout as the dedicated tools (`include_coverage=true` adds resolution coverage).
  - **SQL mode (`operation="sql"` / `code_map_analyze`)**: pass one read-only query statement (`SELECT`, `WITH`, or `VALUES`) in `selector` or `target`. SQLite itself prepares the text: comments, whitespace, and one trailing semicolon are allowed; additional statements, writes, and statements that return no rows (transaction control, `ATTACH`, `PRAGMA` assignments) fail closed. SQL rows preserve requested columns verbatim; structural rows strip internal IDs. Use `limit`, `offset`, and `generation` to page results (see [CLI reference](cli.md)).

- **Traversal & scope caps**: depth is capped at `16`; deep traversals whose first frontier exceeds `1,000` links fail (retry with depth `1` or a narrower selector), and removal proofs reject scopes above `10,000` nodes.

- **`code_map_overview`** accepts a workspace-relative directory or file as `path` (alias `file_path`). It normalizes separators and rejects empty, absolute, drive-prefixed, parent-traversing, and NUL-containing scopes. Omit the field for workspace totals.

- **`acdd_search`** (`scope: "all" | "code" | "docs" | "rules" | "config"`):
  - **`pattern` / `query`**: `query` is an alias for `pattern`. Use `pattern: "*"` with a non-empty `path` or `kind` to enumerate symbols in that scope (`path: ""` searches the whole workspace; bare/repeated `*` is rejected).
  - **Type & decorator filters**: searches indexed parameter types, return types, and decorators via `takes:WorkflowDef`, `returns:Result`, or `@pytest.fixture` (wildcards rejected in type filters; `exact: true` matches names unless a type filter is given).
  - **Top-hit graph pulse** is enabled by default for non-exact searches. Set `include_pulse: false` to skip its graph queries. `exact: true` skips graph reads across ranking and enrichment, including when `include_pulse: true` is supplied.
  - **Paging** uses the indexed ranking, with module `indexed_text` hits ordered after concrete matches before page slicing. Results exceeding the 1,000-row count horizon render `1000+` in Markdown.

- **Impact, slice, tests & removal details**:
  - **`code_map_impact` & `slice`**: mark the seed node with `is_seed=true` and annotate multi-hop nodes with `via` (shortest path predecessor + edge kind). A directory selector in `slice` lists internal nodes (`graph_depth_applied=0`) plus a `boundary_contract`; unique directory suffixes are accepted.
  - **`code_map_query(operation="tests")`**: traces exact `calls` edges from `test_case` roots (`call_path` IDs; `direction: "inbound" | "outbound"`). Helpers/fixtures stay intermediate, `possible_calls` / imports do not count as coverage, and bounded lexical suggestions appear only when no graph path exists. Exceeded traversal budgets fail instead of returning partial coverage.
  - **`code_map_analyze` (`untested_public_surface` & read-only modes)**: `mode="summary"` (default) pages declared-public production symbols lacking exact `calls` paths from `test_case` nodes (visibility follows language syntax, not transitive crate/package re-exports). Optional read-only modes inspect `hotspots` (deterministic PageRank centrality, `damping: 0.85`), `boundary` (module inbound/outbound crossings and internal-only public symbols), `path` (shortest paths from `target` to `to`), `entrypoints` (explicit/public roots), `diff_impact` (changed symbols, declaration-header `signature_touched`, `uncovered_symbols`, governed `affected_docs`, optional `base`), `cochange` (bounded Git co-change pairs filtered by `WorkspacePathPolicy`, optional `base`), `file_domains` (per-file `multi_domain` with facade-hub-discounted clusters and a split plan, `oversized_callables` with top cognitive-complexity callables, or `cohesive`; `syntax.file_prod_lines_exceeded` carries the same classification in `message` and the plan in `fix`), `score` (deterministic 7-axis Architecture Cleanliness Score, AI-Slop Index, Top-N hotspots, and optional `base` for exact baseline deltas), and `worktree_diff` (strictly read-only cross-worktree conflict slice reporting modified symbols, impacted callers, overlapping files/symbols, and stale-overlay diagnostics across active Git worktrees).
  - **`code_map_query(operation="prove_removal")`**: `assessment` returns a candidate-scoped verdict and blocking dependencies without mixing in unrelated workspace diagnostics.

- **`code_map_explain`**:
  - **Direction**: `incoming`, `outgoing`, or `both` (aliases `inbound` / `outbound`).
  - **Payload**: returns signature, docstring, receiver lexical container, distinct-edge/occurrence counts, and up to 5 callers/callees per direction (`include_coverage=true` adds coverage; `show_doc=false` omits linked docs).

- **`analysis_gaps` & edge types**:
  - **`analysis_gaps`**: paged list on `inspect` / `explain` reporting `trait_object_dispatch` (Rust runtime trait dispatch), `macro_expansion_not_analyzed` (indexed macro call preserving navigation to macro declaration), path, line, and resolver evidence.
  - **`calls` vs. `possible_calls`**: `calls` marks exact calls; `possible_calls` (`confidence: "possible"`) marks bounded branch joins (`<= 8` declarations; overflow widens coverage). Inbound impact and removal analysis treat `possible_calls` as incoming dependencies.

Markdown traversal output preserves that distinction: explain marks only exact
`calls` edges as proven and labels `possible_calls` as candidates; deeper impact
paths retain their supplied `via` evidence without invented call-site locations.
Graph-backed test paths render as ordered, linked case-to-helper-to-target
breadcrumbs. Lexical suggestions remain explicitly unverified and have no graph
breadcrumb. JSON continues to return the structured semantic result.

- **Python stub & package imports**: `from package import child` resolves unique child modules or explicit `__init__.py` relative re-exports, preferring `.py` over `.pyi` (falling back to `.pyi` only if runtime omits the symbol).

- **`code_map_analyze` summary & diagnostics**:
  - **Grouping**: aggregates unresolved references by resolver cause, groups parse diagnostics by language/file, and pages `untested_public_surface` (exact `test_case` `calls` only; external imports count toward `external_imports`).
  - **Target rules**: omit `target` for workspace scope; unindexed non-empty targets fail with `PATH_NOT_INDEXED`. Exact indexed file targets emit per-location `snippet` (when digest matches) and resolver `reason`.

- **Declared-public rules by language**:
  - **Python**: module-level names without a leading `_` (excluding nested definitions; ignores `__all__`).
  - **Rust**: declarations with unrestricted `pub` (including inside private modules).
  - **TypeScript / JavaScript**: explicit named/default exports and public/default-public members of exported classes (excluding `private`/`protected`/`#private`, type-only declarations).

- **`code_map_overview` & `explain` / `inspect` details**:
  - **Path-scoped overview**: passing `path` (alias `file_path`) returns scoped `counts`, `languages`, and paged `files` for that workspace-relative directory or file prefix.
  - **Database aspects**: `counts`, `components`, `languages`, `coverage_by_workspace`, `cycles`, `entrypoints`, `entrypoints_with_tests`, `topology`, `compiled_profiles`, and `metadata`.
  - **Discovery aspects**: `discovery`, `manifest_components`, `documentation_hubs`, `runs`, and `milestones`.
  - **Default selection**: omitting `aspects` includes all database aspects + `discovery` except opt-in `cycles`, `topology`, `entrypoints`, and `entrypoints_with_tests` (`entrypoints_with_tests` includes tests; repeat the aspect when paging). Unsupported aspects fail listing valid choices.
  - **`coverage_by_workspace`**: separates persisted primary vs. linked-workspace file/symbol counts across reopens.
  - **Edge rows**: `code_map_explain` returns public endpoint IDs + relative direction (`detail="full"` adds stored evidence); `code_map_inspect` returns `{ "total": 0 }` for empty linked docs.

- **Query operations (`untested`, `implementations`, `duplicates`, `dead_tails`)**:
  - **`untested`**: pages production functions/methods with no inbound `test_case` `calls` edge inside `target`/`selector` (static signal, not runtime coverage; rejects conflicting `target`+`selector`).
  - **`implementations`**: recursively pages subclasses and trait implementors of `selector` (excluding the base type).
  - **`duplicates`**: identifies duplicate functions/methods (`level="symbol"`, default) or identical files (`level="file"`), bounded by `min_lines` (`5` AST statements by default in MCP; `10` in CLI unless set), with `target`/`path` excluding test paths by default unless scoped to tests. Computes `exact` clones (SHA-256 of Type-2 normalized `StatementFingerprint` sequences), `similar` near-clones (`>= 0.80` LCS/Jaccard statement similarity), and `block` coalesced spans alongside actionable refactoring `suggestion` entries.
  - **`dead_tails`**: evaluates workspace-wide liveness first and returns scoped `phantom_tested`, `dead_tails`, and `dangling_calls` alongside `summary` counts.

- **Directory boundary slices (`code_map_query(operation="slice", selector="src/db")`)**:
  - Lists externally referenced internal symbols and groups incoming/outgoing edges by external module directory (up to 5 representative edges per module).
  - Pages internal edges and boundary collections together using `offset`, `limit`, and `generation`.
- **Module topology (`code_map_overview(aspects=["topology"])`)**:
  - Returns paged `topology.modules` (grouped by first 2 path components, or 3 under `src/engine`) and `topology.module_edges` sorted by edge count.
  - Computes module **cohesion** (`internal / (internal + inbound + outbound)`) and classifies each module into `adapter_or_entrypoint`, `foundation`, `data_access`, `orchestrator`, or `domain`.
- **Impact edge details (`code_map_impact`)**:
  - Depth `1` returns exact endpoint IDs, edge kind, path, line, direction, confidence, and occurrence count; depth `> 1` records each node's shortest `via` predecessor.

- **Git change view (`code_map_impact`)**:
  - `changes`: pass `"staged"`, `"unstaged"`, or `"head"` instead of a symbol selector.
  - **Response**: returns changed files plus paged `changed_symbols`, impacted `nodes`, related `tests`, and explicit `unmapped_changes` (`complete: false` if any range cannot be mapped because the Git postimage diverges from the index).
  - **`generation`**: binds both the graph and captured Git change snapshot, invalidating older tokens on any working-tree or staged change.

## Result size and source

- **`acdd_state(action: "snapshot")`**: manages checkpoints via `snapshot_action: "save" | "restore" | "clear" | "list"` (`delete: true` aliases `"clear"`), optional `task_ref`, `name`, `all`, `rev`, `run`, `older_than`, and `worktree` (see [task snapshots](tasks.md#task-snapshots)).
- **Preview & line bounds**:
  - `code_map_inspect` / `code_map_explain`: clamp `leading_lines` (`0..=20`, default `5`) and `max_body_lines` (`1..=500`, default from `response.source_context.max_body_lines` or `100`) with an `8 KiB` source sub-budget.
  - `acdd_read`: returns the full selected symbol when it fits `max_output_bytes` (`1,024–98,304`), honoring explicit `max_body_lines >= 1` and paging strictly on complete line boundaries (oversized single lines return a budget error + local-file hint).
- **Pagination, links & generations**:
  - Code-map tools use `limit` (`1..=100`, default `20`; `ast_grep_search` defaults to `min(15, response.page_size)`), `offset`, `next_offset`, and code-index `generation` (`>= 8`-char prefix accepted; compact Markdown renders 8-char tokens; `source_offset > 0` always requires the previous page's `generation`).
  - Compact Markdown omits `file://` URIs by default (`response.file_uris: false`); pass `file_uris: true` or `detail: "full"` to opt into workspace-confined `file:///` links.
  - Completed zero-result code-map pages return `total` and `items` cleanly without pagination fields; trimming removes tail records cleanly and advances `next_offset`.
  - Task-list pagination (`acdd_state`) reports `total`, `limit`, `offset`, `returned`, `has_more`, and a separate `runs.generation` bound to task/subtask state.
- **Search previews (`acdd_search(scope="code")`)**:
  - Automatically attaches previews when total hits `<= 3` (or whenever `include_preview: true`, up to 3 hits / 20 lines / 12 KiB combined) after verifying the indexed SHA-256 digest.
  - Every hit returns `signature` plus a copy-ready `inspect_selector` object for `code_map_inspect`.

## AST pattern capabilities

- **`ast_grep_search.language`**: accepts any compiled profile ID (`python`, `rust`, `typescript`, etc.) or infers compatible language(s) automatically when omitted (`path` extension if recognized, otherwise every indexed language in scope whose grammar accepts `pattern`, dropping `yaml`/`json`/`toml` when at least one programming language parses cleanly). Default `limit` is `min(15, response.page_size)` (`15` by default) in MCP (`100` in CLI `acdd ast grep`).

Call `acdd_guide` with `topic:"ast"` for the profile matrix and syntax examples. Profiles declare these independent capabilities:

| Capability | Behavior |
| --- | --- |
| `complete_syntax` | Parses a standalone pattern accepted at the grammar root; every profile supports this. |
| `declaration_without_body` | Matches declarations after removing profile-declared function, type, class, interface, or implementation bodies. |
| `fragment_probe` | Wraps root-rejected expressions, calls, macros, or assignments in a profile-provided probe container and unwraps the target syntax node. |
| `attribute` | Matches declared decorators or annotations layered over declarations. |

- **Capability matrix**: Rust supports all 4; Python and TypeScript/JavaScript support `complete_syntax`, `declaration_without_body`, and `attribute`; HTML and Vue support `complete_syntax`.
- **Metavariables**: `$NAME` captures one node; `$$$SEQ` captures zero or more nodes (e.g. `class Widget`, `def target($$$)`, `fn target`). Anonymous `$$$` wildcards omit empty `""` entries from `captures`.
- **Errors**: invalid syntax or unsupported fragments return diagnostic code, language, line/column range, repair hint, and indented examples without raw JSON dumps.

## SQL queries

- **`code_map_query` operations**: `overview`, `inspect`, `explain`, `impact`, `tests`, `prove_removal`, `slice`, `unwired`, `sql`, `untested`, `implementations`, `duplicates`, and `dead_tails`.
- **SQL dispatch**: `sql="..."` or `operation="sql"` (statement in `selector` / `query`) always selects SQL mode, and prepare errors return a schema hint instead of falling back to a named operation; `sql` together with a selector, or with another `operation`, fails closed. Otherwise bare text in `operation` (or in `query` / `selector` when `operation` is omitted) runs as SQL only when SQLite prepares it as SQL, never by keyword; SQL text in `operation` combined with a separate selector fails closed. CLI `acdd query run` resolves through the same owner. Named operations resolve their selector from `target` -> `selector` -> `query` (`target` applies to `untested`, `duplicates`, `dead_tails`).
- **Read-only guard**: allows one read-only query statement under SQLite query & pagination budgets; `code_map_analyze` runs bare SQL only without an explicit `mode` (`mode="summary"` treats the target as a path). Use `code_map_analyze(include_cycles=true)` for structural cycle detection.

### SQL columns and joins

- **SQLite tables (`code-map.sqlite`)**:
  - `nodes(node_id, id, kind, name, qualname, path_id, line, end_line, is_test, language, generated, details, node_hash, owner_path_id)`
  - `path_dictionary(path_id, path)`
  - `edges(src_hash, kind, dst_hash, path_id, line, evidence_id, confidence_id, occurrence_count)`
  - `files(path, status, digest, size, language, is_test, generated, path_hash, file_role)`
  - `doc_sections(doc_id, path, section_title, doc_type, content, invariants, referenced_symbols, is_invariant)`
  - Paths and endpoints use integer IDs/hashes (`nodes.path`, `edges.src`, and `edges.dst` do not exist).

```sql
SELECT n.name, p.path, n.line
FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id
ORDER BY p.path, n.line, n.id;

SELECT src.name AS source, e.kind, dst.name AS target
FROM edges e
JOIN nodes src ON e.src_hash = src.node_hash
JOIN nodes dst ON e.dst_hash = dst.node_hash
ORDER BY src.id, e.kind, dst.id;
```

Missing-table or missing-column SQL errors retain the SQLite error and append a schema hint. State persistence (runs, gates, subtasks, claims, traces, artifacts, blackboard, tombstones) lives separately in `.acdd/state.sqlite`; see [state, tasks & lifecycle](tasks.md).

## Syntax diagnostics on demand

- **Trigger**: call `code_map_analyze` with `lint:true` and an indexed `target` (empty targets the whole workspace; unindexed paths fail with `PATH_NOT_INDEXED`; non-code targets like Markdown preserve compiled-profile errors).
- **Source**: surfaces stored Tree-sitter parse diagnostics (`rule ID`, `severity`, `language`, `path`, `line`, `message`, paged with `generation`) without launching external linters.

```json
{"target":"src","lint":true,"limit":30}
```

- **Scope & limits**: Vue covers embedded `<script>` blocks only (HTML template expressions/styles are skipped); cycle detection requires `code_map_analyze(include_cycles=true)`, and unified rules/hygiene require `code_map_lint`.

## Unified lint and executable `acdd-rule` blocks (`code_map_lint`)

`code_map_lint` (CLI: `acdd lint`) evaluates up to six categories (`arch`, `duplicates`, `dead_tails`, `cycles`, `syntax`, `docs`), defaulting to `["arch", "syntax", "docs"]`:

- **Parameters**: `target` (aliases `path`, `file_path`; file, directory, or glob), `categories`, `rules` (exact rule IDs; repository rules named after an invariant, such as `INV-CORE-LEAF`, match by their `id`), `severity` (minimum `warn` (default) or `error`), `list_rules`, `no_baseline` (list every callable above the complexity limit without Git baseline suppression), `staged`, `changed`, and `base` (diff-scoped lint with the same mutual exclusion and semantics as `acdd lint --staged`/`--changed`/`--base`), and standard paging (`limit`, `offset`, `generation`, `detail`, `worktree`, `format`). `--live-edit`, `--write-allow`/`--allow-file`, and `acdd lint eval` are CLI-only; see [`acdd lint`](cli.md#unified-architectural-and-documentation-lint-acdd-lint).
- **Standalone code engine**: lint contracts and evaluators are always compiled into the sibling `acdd-code` binary (there is no `feature = "lint"` toggle; disabling `modules.code: false` hides `code_map_lint` from `tools/list` and returns `FEATURE_DISABLED`, [configuration](configuration.md#state-storage-and-module-toggles)).
- **`acdd-rule` blocks**: Fenced ` ```acdd-rule ` YAML blocks inside non-archive Markdown docs declare machine-enforced rules (`id`, `enabled?` (default `true`), `invariant?`, `severity?` (default `error`), `kind`, `from?`, `to?`, `owner_paths?`, `entrypoints?`, `zones?`, `depth?`, `edge_kinds?`, `confidences?`, `include_tests?`, `ast_pattern?` (a pattern string, or an object with one `pattern` or non-empty `any_of` narrowed by `not`, `inside`, `has`, `precedes`, and `follows` over exact match spans, where `inside`/`has`/`precedes`/`follows` partners must agree on every shared `$VAR` binding and `precedes`/`follows` partners share a parent node; a node-scoped `from` keeps only matches whose full line span lies inside a matching indexed node), `message?`, `fix?`, `examples?`) validated against `.acdd/lint/*.yaml` `zones`. The schema is the same `ArchRuleSpec` used in `.acdd/lint/*.yaml` `rules:` ([configuration](configuration.md#architectural-zones-rules-and-built-in-rule-settings-lint_dirs--acddlintyaml)).
- **Eight `ArchRuleKind` primitives**: `forbid_dependency`, `allow_only_dependencies`, `single_owner`, `forbid_cycles`, `boundary_entry`, `must_implement`, `doc_integrity`, and `ast_pattern`. A `doc_integrity` rule re-reports the `docs` findings on its `from` paths under its own rule ID in the `arch` category with the rule's `severity` and `fix` (orphan invariants and stale symbol ranges take the rule severity; other findings keep at least their default severity).
- **Allow baseline**: every run filters findings listed in `.acdd/lint/allow.yaml` (`rule_id`, `path`, optional `symbol`/`target`/`caller`; line-independent; an optional non-blank `reason` records why the owner accepts the finding; a `caller` entry only matches findings raised inside that callable) and reports the suppressed count (`summary.suppressed`, plus `summary.suppressed_by_dominance` for findings a higher-ranked finding on the same symbol already reports; each finding adds `caller`, `via`, `axis`, `allow_status`, `suppressed_by_dominance` where known); only CLI `--write-allow` regenerates the file.
- **Report reuse**: a call reuses the report an earlier `acdd lint` or `code_map_lint` process persisted beside the index for the same generation, request, Git baseline, live architecture config, and `acdd` build; `acdd lint --no-cache` (CLI-only) refreshes it. `lint.lint` gate checks always evaluate.
- **Rule catalog (`list_rules: true`)**: Returns the canonical catalog of active repository and embedded rules with `origin`, `category`, `kind`, `severity`, `invariant`, `selectors`, `fix` text, and each embedded rule's effective `settings` (`name`, `value`, override `source`), plus `disabled_rules`, one list of `{id, source}` entries (`source` is the lint file that disabled a built-in rule, or the declaring `path:line` of a disabled repository rule; omitted for a rule off by declaration). Each repository entry's `source` is its declaring `.acdd/lint/<file>.yaml:<line>` or `acdd-rule` block `path:line` (matching `acdd lint --list-rules` and `acdd_guide(topic="lint")`). `list_rules` cannot be combined with `no_baseline` (rejected with an error).

### Built-in lint rule IDs

Embedded rules appear in the rule catalog with `origin: embedded`; configure or disable them through the `settings:` mapping in `.acdd/lint/*.yaml` keyed by exact rule id ([configuration](configuration.md#architectural-zones-rules-and-built-in-rule-settings-lint_dirs--acddlintyaml)); each catalog entry lists its effective `settings` (value and override source).

| Category | Rule ID | Default severity | Reports | Tuning |
| --- | --- | --- | --- | --- |
| `arch` | `arch.design_depth.tangle` | `warn` | Cross-module dependency cycle or intra-module SCC larger than the member limit | `settings` option `max_members` (`7`) |
| `arch` | `arch.design_depth.shallow_module` | `warn` | Module whose externally called surface (free functions and methods of a type declared in another file) is not outnumbered by its hidden depth (callables nothing outside the module calls that the rest of the module reaches, so an unreachable private method hides nothing); externally called methods of a type declared in the module are that type's interface and count as neither, and trait or interface declarations, trait implementation members, synthesized members, generated files, and thin stubs are excluded | `settings` option `min_external_fns` (`7`) |
| `arch` | `arch.design_depth.wide_directory` | `warn` | Directory with too many non-generated, non-stub source files and subdirectories | `settings` option `max_entries` (`15`) |
| `arch` | `arch.design_depth.field_leak` | `warn` | Type field mutated (`mutates` edge: field writes, `&mut` borrows, indexed writes, and mutating calls on a typed receiver) from a callable outside its owning type; writes through own-type `self`/`this`, and same-file writes to a field with indexed module-private visibility, do not count (restricted visibility such as `pub(crate)`/`pub(super)` counts as exported, and languages that emit no field visibility are never exempt) | `settings` options `enabled` and `guarded_types` (owner type names, qualnames, IDs, or path prefixes; empty guards every non-test type) |
| `arch` | `arch.design_depth.pass_through` | `warn` | Production callable forwarding its parameters in one delegation call without logic; trait-impl members, trait or interface default hooks, declared entrypoints (`entrypoint` category such as `#[tool]` handlers), facades that fix an argument of their delegate (a recorded call argument that is not one of the wrapper's parameters), wrappers adapting a callee owned by another manifest package, and exported callables with a production (non-test) caller in another manifest package (package boundary facades) are legitimate seams and excluded | `settings` option `max_lines` (`5`); needs `details.params`, emitted only by the Rust, Python, and TypeScript/JavaScript profiles, so other languages are never reported |
| `arch` | `arch.design_depth.test_only_param` | `warn` | Production callable parameter passed only from test callers (needs `details.params`, emitted only by the Rust, Python, and TypeScript/JavaScript profiles) | `settings` `enabled: false` |
| `arch` | `arch.design_depth.over_wide_visibility` | `warn` | Rust `pub` function, type, trait, or constant with at least one consumer where every consumer sits inside its declaring package source root; zero-consumer items (`dead_tails.unused_public_api`), entrypoints, trait-impl and trait-default members, re-export targets, items reachable from cross-package signatures, and items consumed by sibling Cargo targets (`tests/`, `examples/`, `benches/`, `src/bin/`) are excluded | `settings` `enabled: false` |
| `arch` | `arch.design_depth.extracted_state_carrier` | `warn` | Diff-scoped only: newly added same-file private helper with at least `min_params` non-receiver parameters and a single caller whose cognitive complexity dropped across the ceiling within `ceiling_margin` (listed in `skipped_rules` when no baseline applies) | `min_params` (`4`), `ceiling_margin` (`5`); repository sets `severity: error` |
| `arch` | `arch.unresolved_import` | `warn` | Import that resolves to no workspace symbol, is no standard-library module (`LanguageProfile::is_stdlib`), and names no dependency of the nearest manifest (the finding names that manifest, or `no manifest`); languages without ecosystem manifests and dynamic imports are never reported | `settings` `enabled: false` |

| `syntax` | `syntax.parse` | `error` | Stored Tree-sitter parse error in an admitted source file | — |
| `syntax` | `syntax.fact_budget_exceeded` | `warn` | Callable exceeding the ValueFlow extraction fact budget, or `CONFIG_DATA` file exceeding the per-file non-module node budget (`1000` nodes; module node is retained) | `settings` `severity`, `invariant` |
| `syntax` | `syntax.intra_crate_type_homonym` | `warn` | Duplicate module-scope nominal type name inside one crate/package (function-local types are exempt) | `settings` `severity`, `invariant` |
| `syntax` | `syntax.file_prod_lines_exceeded` | `warn`; `error` for the ratchet | File whose last non-test production line exceeds `max_file_prod_lines`; above `max_file_prod_lines_error` it is an `error` only when the file is new or grew versus the Git baseline | Opt-in: `enabled: true` with `max_file_prod_lines` (required) and `max_file_prod_lines_error` |
| `syntax` | `syntax.cognitive_complexity_exceeded` | `warn` | Production callable above the cognitive complexity limit; in a Git repository only new callables or scores that rose versus the Git baseline are reported, except callables above `max_cognitive_complexity_ceiling`, which are always reported regardless of the baseline (at the rule severity); `no_baseline: true` lists every callable above the limit | `max_cognitive_complexity` (`20`), optional `max_cognitive_complexity_ceiling` |
| `syntax` | `syntax.test_file_lines_exceeded` | `warn` | Test-role source file whose last line exceeds `max_test_file_lines`; data-language files (JSON, YAML, TOML, Markdown) are never measured | `max_test_file_lines` (`1500`) |
| `syntax` | `syntax.test_function_lines_exceeded` | `warn` | Test callable (function or method classified test, including inline `#[cfg(test)]` callables) whose line span exceeds `max_test_function_lines` | `max_test_function_lines` (`500`) |
| `syntax` | `syntax.weakened_assertion` | `warn` | Diff-scoped only: test whose assertions dropped, whose expected literal changed, or that gained a skip marker versus the diff baseline while the diff changes production callables | — |
| `syntax` | `syntax.suppression_growth` | `warn` | Diff-scoped only: lint, type-check, or warning suppression added without a stated reason versus the diff baseline; both diff rules appear in the response `skipped_rules` list (rule id and reason) when no baseline revision applies | — |
| `syntax` | `syntax.special_case` | `warn` | Production callable (in lint scope) matching a profile-declared test-environment read/guard pattern, or holding a decision literal (return value, comparison operand, arm/case pattern) equal to a strict-assertion expected literal of a workspace test that reaches it over confirmed call/reference edges, unless a `CONFIG_DATA` file (JSON/YAML/TOML string value, excluding keys) or another production file holds it; languages without tables report nothing | — |
| `syntax` | `syntax.test_without_production_path` | `warn` | Test case whose closure over confirmed call and reference edges reaches no production callable; a closure reaching a `harness_roots` entry, missing destination, truncated/unrecorded call sites, `possible_calls`, a dynamic source-loader call matching `dynamic_loader_callees()`, or an unresolved/ambiguous call site in `resolution_coverage` is unknown and never reported | `harness_roots` (list of names, empty by default; repo sets `["tests/common"]`) |
| `syntax` | `syntax.reachable_stub` | `warn` | Production callable carrying a profile-declared stub marker or constant-returning literal body reachable from a production entrypoint (reusing the shared liveness graph witness path); feature-gated and test-only stubs are skipped | — |
| `syntax` | `syntax.always_true_equality` | `warn` | Profile-declared equality method whose body returns a constant literal or never reads its other-operand parameter (derived/bodyless equality is skipped) | — |
| `syntax` | `syntax.swallowed_error` | `warn` | Rust fallible error result discarded without propagation, handling, or a reasoned explicit-discard marker (joined via ADR 0017 `call_sites` + `edge_occurrences` and callee `return_type.expr`, failing closed on unknown/unrecorded/truncated sites), or empty/no-op/log-only `except`/`catch` blocks and TS/JS Promise callback error handlers (`.catch(fn)`, `.then(onOk, onErr)`, and direct log callee references such as `.catch(console.error)`) in Python, TypeScript, and JavaScript (handler-only); concise fallback expressions, non-log receivers, cleanup callees, `Option` defaults, and unrelated enums are skipped | — |
| `syntax` | `syntax.test_strength` | `warn` | Test case with only presence/success assertions, no assertions (after transitive test-helper credit, TS/JS fluent `expect(...).<matcher>` chains, and Python external/unresolved `assert*`/`_assert*` prefix calls without a resolved `calls`/`possible_calls` edge), or wall-clock sleeps (directly or in a reached test helper, reported once at the sleep line); polling-loop backoff sleeps inside a loop, tests asserting values alongside presence checks, error/panic-expecting attributes, and production sleeps are skipped | — |
| `duplicates` | `duplicates.<match_type>` (`exact`, `block`, or `similar`) | `warn`; `error` for `exact`/`similar` groups containing a callable changed in the diff scope | Type-2 normalized AST-statement clones of at least `5` lines (a separate test-role pool compares tests only with tests), reported under the group's match type; the rule catalog lists `duplicates.exact`, `duplicates.block`, and `duplicates.similar` as separate rules | `duplicates.similar` options: `min_lines` (`5`) and `min_similar_percent` (`80`, `0..=100`), set under `settings:` in `.acdd/lint/zones.yaml` |
| `duplicates` | `duplicates.reuse_hint` | `warn` | Ranked semantic overlap with an existing canonical owner (also emitted in diff-scoped runs that omit `--categories`); a Cargo owner package the probe's package does not declare as a dependency is never suggested | `min_similar_percent` (`45`, `0..=100`) |
| `duplicates` | `duplicates.parallel_helper` | `warn` | Production callable calling at least `min_callees` workspace callables of which at least `min_similar_percent` of the larger callee set an existing owner also calls; with diff paths only changed callables are reported, otherwise each pair once | `min_callees` (`4`), `min_similar_percent` (`80`, `0..=100`) |
| `duplicates` | `duplicates.signature_homonym` | `warn` | Free function sharing an identical name and non-empty parameter list across multiple files (methods, trait/interface impl members, and test files are excluded) | `settings` `severity`, `invariant` |
| `dead_tails` | `dead_tails.unreachable` | `warn` | Production callable unreachable from entrypoints, manifest exports, framework `subclass_entrypoints`/`test_context_paths`, `status: planned` spec `referenced_symbols`, fail-open top-level data owners, or production generated owners | — |
| `dead_tails` | `dead_tails.phantom_tested` | `warn` | Production callable reachable only from tests | — |
| `dead_tails` | `dead_tails.dangling_call` | `error` | Unresolved internal reference or call | — |
| `dead_tails` | `dead_tails.unused_public_api` | `error` | Unused or test-only `pub use` re-export or internal `pub` item without a non-test cross-module production caller | Opt-in `enabled: true`; task gates defer blueprint `outgoing_seams` |
| `cycles` | `cycles.scc` | `warn` | Multi-node non-test, non-archive module/file `imports` SCC (distinct from call recursion; enforce at `error` with a `forbid_cycles` rule) | — |
| `docs` | `docs.stored_error` | `error` | Indexing error stored for a non-archive Markdown/MDX document (for example invalid frontmatter) | — |
| `docs` | `docs.broken_symbol_claim` | `error` | Code claim that resolves to no indexed declaration in its target file | — |
| `docs` | `docs.stale_symbol_range` | `warn` | Symbol claim whose `#L<start>-L<end>` range no longer matches the indexed declaration, or matches several | — |
| `docs` | `docs.duplicate_invariant` | `error` | Non-contract `INV-*` ID declared in more than one document | — |
| `docs` | `docs.orphan_invariant` | `warn` | Invariant without a verified `governs` link or enforcing `acdd-rule` | — |
| `docs` | `docs.invariant_without_test_reach` | `warn` | Governed invariant whose cited symbols are unreachable from any test (directly or transitively, reusing shared liveness reachability) | — |
| `docs` | `docs.invalid_arch_rule` | `error` | `acdd-rule` block that fails `ArchRuleSpec` validation | — |
| `docs` | `docs.duplicate_rule_id` | `error` | `acdd-rule` ID already declared by another rule | — |
| `docs` | `docs.unused_arch_zone` | `warn` | Declared zone referenced by no rule's `zones`, `from.zones`, or `to.zones` | — |

The `docs` category excludes archived paths (`*/archive/*`) and does not check Markdown links or heading anchors; run `acdd docs check`, the `docs.links` gate check, or `code_map_analyze` on a document for broken links. AST `cognitive_complexity` and `max_nesting_depth` remain available in `node.details` for every callable.

## Documentation queries

Use `acdd_search(scope="docs")`'s optional `component` (alias `path`) for a documentation component or directory
prefix filter, and `query` (alias `pattern`) for search terms. Prefer
`include_excerpt=true` for match-centered triage. Omit `get_doc.section` with
`detail="compact"` to inspect the outline, then supply an exact section title to
read that section.

Markdown search and document results render the actual sections, excerpts when
requested, and selected detail. A path link appears only after the selected
primary or linked workspace root resolves that path. Preserve each returned
collection's page metadata independently. Keep verified document citations,
referenced symbols, and invariant metadata separate from ambiguous candidates;
candidates are navigation, not verified references or governance edges.

- **Document indexing (`DocSection` & `acdd_search(scope="docs")`)**:
  - Admitted Markdown/MDX (including `AGENTS.md`, milestones, and plans) indexes with optional `doc_type`, `title`, and `status`.
  - Section titles carry 3x the BM25 weight of body/invariant text (`include_excerpt=true` adds match-centered excerpts; stop-word-only queries return empty pages).
  - `get_doc` requires a document path and exact heading title (`detail="compact"` returns a content-free outline).
- **Citations & symbol-claim priority**:
  - Relative links and wikilinks create `cites_doc` / `cited_by_doc` edges only when resolving to one indexed section.
  - Code claims check eligibility first (explicit file target or source document's workspace, excluding doc/invariant/component nodes), then select a singleton winner from the first non-empty tier: exact normalized `qualname` (`::` == `.`), exact declared `name`, then qualified segment suffix.
- **Ambiguous candidates (`referenced_symbol_candidates`)**:
  - Opt-in via `include_candidates: true` (CLI `acdd docs get --include-candidates`, default `false`, decoupled from `detail: "full"`) to expose paged `source` + `target` candidate rows for navigation only (zero `documents` or `governs` edges). When omitted, `referenced_symbol_candidates` returns `{ "omitted": true, "hint": ... }`.
- **Reverse links & doc diagnostics**:
  - `code_map_inspect` deduplicates `documented_in` sections per cited section/line (avoiding duplicate `documents` tables); `code_map_explain` keeps `documents`; `code_map_impact` lists `affected_docs`.
  - `code_map_analyze` reports `broken_doc_link`, `dead_doc_symbol` (with optional `suggested_symbol`), and `stale_doc_sections` (disjoint source line ranges).
- **Invariants (`INV-*`) & `governs` edges**:
  - Uniquely resolved symbol claims within an invariant node's line span emit `governs` / `governed_by` edges (surfaced up to 5 direct + 5 one-hop rules cleanly without truncating task contracts or guidance).
- **Archive exclusion rule**:
  - Documents under any `archive/` path are omitted from default `acdd_search(scope="docs")` and overview hubs unless `component`/`path` targets `archive` (though `get_doc` remains available).
  - Archived documents emit no `documents`, `references_doc`, `governs`, or `governed_by` edges; `ClaimResp` lenses (`paths.adrs`, `docs.invariants`, `documented_by`) exclude `archive/**`, `docs/milestones/**`, and `docs/contracts/**` (see [ADR 0006](../adr/0006-budgeted-gate-context-and-dual-surface-parity.md#archive-exclusion-from-documentation-search-and-code-documentation-graph)).
