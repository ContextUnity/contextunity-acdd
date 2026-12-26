---
doc_type: guide
title: Limits and index freshness
---

# Limits and index freshness

ACDD bounds file admission, graph traversal, queries, and tool responses. A rejected request returns an error with the relevant limit; narrow the scope or page through results.

## Current limits

| Area | Limit | How to proceed |
| --- | --- | --- |
| Scan inventory | 100,000 files; 5 MiB per file; 500 MiB total | Reduce configured roots or ignore generated files. |
| MCP page size | Default 12; range 1–100 | Use `offset` or the returned continuation. |
| MCP response bytes | Configurable 1,024–98,304; default 98,304 | Request fewer rows or less detail; complete collection records are trimmed from the page tail with accurate continuation metadata. |
| Graph depth | At most 16 | Start at depth 1 and expand only where needed. |
| Deep graph frontier | More than 1,000 immediate links blocks depth above 1 | Narrow the selector or retry with depth 1. |
| Removal scope | More than 10,000 nodes is rejected | Analyze a smaller file, package, or symbol. |
| Direct test links | More than 1,000 links is rejected | Narrow the selected scope. |
| AST search | `offset + limit` at most 10,000 matches; 1,000,000 steps and 2 seconds per file; 5-second `AstSearch` request budget | Constrain the path and pattern. |
| SQL analysis | 2-second `Interactive` query progress budget; 8 MiB converted result budget | Page results and limit selected columns. |
| Query budget classes | `LiveEditPulse` (500ms live edit-pulse AST search), `Interactive` (2s point queries and non-score `query analyze`), `AstSearch` (5s AST grep), `WorkspaceScan` (60s `acdd lint` and `acdd score` / `AnalyzeMode::Score`) | Owned in `acdd_core::contracts::limits`; nested queries inherit the active outer class. |
| SQLite & lock timeouts | `busy_timeout`: 5,000ms reader/writer/state, 2,000ms delta, 100ms linked facts, 10ms snapshot probe; cache lock 30s/25ms; secondary ref-cleanup lock 500ms/15ms | Centralized in `acdd_core::contracts::limits`; see [modularity invariants](../architecture/modularity.md#single-owner-and-modularity-invariants). |
| Cycle analysis | At most 1,000,000 selected nodes for a path target; 500,000 edges across the graph | Omit cycles if the graph exceeds the edge budget. |
| State pagination | Default 50; range 1–100 (`list`, `blackboard`) | Pass `--limit`, `--offset`, and `--generation` (`runs.generation`). |

These are protective ceilings, not latency promises. A query may finish earlier, return a partial page, or fail on a narrower budget. The configured response limit is independent of the index size.

## Keeping the index current

- **`worktree` selector**: supported across all 17 built-in MCP tools and `<domain>_<name>` plugin tools (omission keeps the server root; explicit selection uses that worktree's adapter and `.acdd/code-map.sqlite`, while Git worktrees share `<primary_worktree>/.acdd/state.sqlite` via `git rev-parse --path-format=absolute --git-common-dir`).
- **`--db` / `ACDD_DB`**: overrides the default code index path (`<root>/.acdd/code-map.sqlite`). An existing database built for a different workspace root fails closed with `DB_WORKSPACE_ROOT_MISMATCH` (never rebuilt or read); pass the matching database or omit `--db`.
- **CLI trace spans**: lifecycle commands (`claim`, `verify`, `submit`, ...) append to the active run `traces.jsonl`; read-only commands (`query`, `read`, `search`, `lint`, `status`, ...) do so only under an explicit `--run`, `ACDD_RUN`, or `TRACEPARENT`.
- **`--state-db` / `ACDD_STATE_DB` / `state_db`**: overrides the default state DB (`<primary_worktree>/.acdd/state.sqlite`).
- **`--root` / `ACDD_WORKSPACE_ROOT`**: selects the target repository root (defaults to `.`).
- **MCP freshness vs. CLI**: MCP validates workspace identity and `adapter.digest` per call and auto-runs `delta` or `build` (reusing warm inventory checks for up to 5 seconds), whereas CLI queries read the on-disk index until you run `build` or `delta`.
- **Digest staleness**: `acdd_read` snippet mode fails closed when on-disk source differs from the indexed digest (core text modes still read live files).
- **What triggers reindexing**: changes to `roots`, `specs.*.path`, `linked_workspaces`, `modules.code`, `modules.docs`, or language profiles change `adapter.digest` and trigger rebuilds; changes to `response.*`, `state_db`, `retain_traces`, `workflows_dirs`, `preset`, or `modules.state` do not.
- **Cross-repo cleanup locks**: `refs/acdd/*` cleanup skips locking idle linked repositories with zero matching refs and uses bounded retry (`BACKEND_CONFLICT` if busy); see [linked repository tasks](../reference/tasks.md#linked-repository-tasks).

### `OVERLAY_POLICY_DRIFT`

Worktree delta overlay updates fail closed with `OVERLAY_POLICY_DRIFT` when the worktree's index policy or dependency inputs no longer match the primary index.

- **Causes**:
  - The worktree's `acdd.yaml` `adapter.digest` differs from the primary index (for example, changed `roots`, `docs`, `ignore`, or `.acdd/lint/` zones).
  - The worktree's `linked_workspaces` list differs from the primary index (added, removed, or repointed entry). See [linked workspaces configuration](../reference/configuration.md#linked-workspaces-linked_workspaces) for path resolution.
  - The dependency manifest digest (`manifest_digest`) differs from the primary index (for example, modified manifests or a sibling linked workspace removed after the primary build).
- **Recovery**:
  - Revert unintended worktree edits to `acdd.yaml` or dependency manifests, or restore a missing sibling linked workspace.
  - When the change is intentional, apply the matching `acdd.yaml`, lint zone, or dependency manifest change in the primary checkout first, run `acdd build` there, and retry the worktree delta. If the primary checkout already holds matching inputs and its index is older, run `acdd build` there and retry.
  - To inspect or lint a linked worktree with its own divergent `acdd.yaml` or `.acdd/frameworks/*.yaml` pack without touching the primary index, run `acdd -C <worktree> build` to create a standalone `<worktree>/.acdd/code-map.sqlite`. Passing `--db <worktree>/.acdd/code-map.sqlite` (or omitting `--db` while that standalone DB matches the worktree root, schema, adapter digest, and manifest digest) reads and refreshes it directly without `OVERLAY_POLICY_DRIFT`. Delta overlays under `<primary>/.acdd/overlays/*.sqlite` remain strictly fail-closed on drift.

## Query and source safety

- **Read-only diagnostics (`code_map_analyze`)**: defaults to `mode="summary"` (accepts one read-only `SELECT` or `WITH` statement, `lint=true`, or `include_cycles=true`), or selects read-only `hotspots` (deterministic PageRank within the 2-second `Interactive` budget), `boundary`, `path` (with `to`), `entrypoints`, `diff_impact`, or `cochange` (with optional `base`). Only `score` (`acdd score`, `acdd query analyze --mode score`) and `acdd lint` (including spawned worker lanes) run under `WorkspaceScan` (60s); all other `query analyze` modes stay `Interactive` (2s), and nested queries inherit the active outer deadline instead of shrinking it. Structural results reflect indexed syntax, not runtime behavior.
- **Inspect/explain source previews**: omitted by default; when enabled, default to `5` leading lines and configured `max_body_lines` (default `100`, valid `1..=500`).
- **`acdd_claim` inline budget**: defaults to `<= 24,576` bytes (`24 KiB`) compact soft cap (`detail="compact"`, recording dropped optional tiers in `omitted_sections` within `ResponsePolicy.max_output_bytes`), expanding up to `48 KiB` when `detail="full"` is passed.
- **`acdd_read` symbol paging**: returns the entire symbol when serialized output fits `max_output_bytes` (`1,024–98,304`); otherwise pages cleanly at complete line boundaries requiring `generation` on continuations (an explicit `max_body_lines` is normalized to `>= 1`; an oversized single line returns a budget error + recovery hint).
- **Read-only state reads**: `acdd status|list|show|next|blackboard --action read`, `acdd_state` reads, and `acdd_blackboard(action="read")` open `state.sqlite` strictly via `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON` without creating missing DB files (`list` and `blackboard` bind `runs.generation`). See [MCP tools](../reference/mcp-tools.md).

## Reader layer admission

- **Text modes**: `mode="lines"` (index-free), `mode="raw"` (preserves line endings), and `mode="search"` (`pattern`, `regex`, bounded `context`).
- **Inline 20 KiB default & 48 KiB full cap**: `acdd_read` and `acdd read` default to `<= 20,480` bytes (`20 KiB`) inline (`detail="compact"`), setting `truncated: true` plus `next_start_line` (single-file `lines`/`raw`) or `next_path_index` and `remaining_count` (batch `paths`); pass `detail="full"` for the `48 KiB` slice ceiling (`49,152` bytes).
- **Layer fallback**: core text reads still succeed even if the optional code index is absent; graph hints appear only when an index is admitted.
- **`sensitive` & read-only reads**: built-in denials (`.git`, `.env*`, `.acdd/*.sqlite*`, `.acdd/command-log-debug--*`) and configured `sensitive` glob/regex rules block protected files before reading; read tools never write files (see [layered reader inputs](../reference/mcp-tools.md#layered-file-reader)).
