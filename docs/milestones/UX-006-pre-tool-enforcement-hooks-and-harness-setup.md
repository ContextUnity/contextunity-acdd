---
id: UX-006-pre-tool-enforcement-hooks-and-harness-setup
title: "PreToolUse enforcement hooks (declarative tool matchers across major harnesses) and idempotent hook setup"
doc_type: contract
status: planned
depends_on:
  - AR-010-lint-crate-and-subsystem-registry
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-index/src/
  - crates/acdd-state/src/
  - src/cli/
  - src/format/
  - src/state_bridge/
  - tests/acdd/
  - tests/query_context/
  - docs/reference/
  - skills/acdd/
  - website/
  - ROADMAP.md
  - CHANGELOG.md
  - docs/milestones/UX-006-pre-tool-enforcement-hooks-and-harness-setup.md
invariants:
  - 'INV-HOOK-READONLY-FAST: `acdd hook pre-tool` uses `open_strict_readonly_snapshot` (zero SQLite writes, zero blocking locks, zero index rebuilds), completes in sub-20ms on indexed workspaces, respects `hooks:` config in `acdd.yaml` (`enabled`, `mode`, `scope_guard`) and the `ACDD_HOOKS=off` env escape hatch, and fails open (`allow`) when `acdd.yaml` is absent or on missing/unindexed/ignored paths so global harness hooks never stall non-ACDD repos or legitimate non-code work.'
  - 'INV-HOOK-INDEX-GROUNDED: Interception decisions use a declarative tool-matcher table (built-in defaults for file-read, glob/grep, and shell-wrapper tools including `Read`, `Grep`, `Glob`, `Bash`, `ctx_read`, `ctx_tree`, `ctx_shell`, extensible in `acdd.yaml` without vendor-specific Rust branches) evaluated against the live `acdd-index` symbol and admitted-path sets; unindexed paths (`.acdd/tmp/`, `/tmp/`, gitignored paths), `git grep`, and narrow edit-prep reads (`limit <= 80`) are allowed without friction.'
  - 'INV-HOOK-ACTIONABLE-MESSAGES: Every `block` or `advisory` response emits a concrete, parameterized ACDD MCP or CLI command targeting the exact file or symbol the agent attempted to inspect or edit.'
  - 'INV-HOOK-SCOPE-GUARD-BEFORE-WRITE: When an active ACDD claim owns the current worktree, `Edit`/`Write` interception blocks writes outside `scope:` or inside `protected_paths` before the file is mutated and surfaces `pre_edit_shield` invariants.'
  - 'INV-SHIELD-SOURCE-SCOPED-AND-CANONICAL-OWNERS: `pre_edit_shield` lists only rules whose `from:` selector governs the read file (never rules where the file is merely a `to:` target) alongside structural headroom (`prod_lines`, `dir_entries`) and active file lint counts, and `code_map_overview` / `ClaimResp` auto-derive a compact Canonical Owners summary from configured `single_owner` rules plus compact outlines of declared `reference_patterns`.'
acceptance_criteria:
  - 'AC-01: GIVEN a file governed by `from:` rules, directory/line thresholds, and active lint warnings, WHEN `acdd_read` (`pre_edit_shield`), `code_map_overview`, or `acdd claim` (`build`) runs, THEN `pre_edit_shield` includes only `from:`-matching rules plus compact `lines=X/max`, `dir_entries=Y/max`, and active file lint counts without truncation noise from unrelated `to:` rules, `code_map_overview` and `ClaimResp` surface an auto-derived Canonical Owners list from active `single_owner` rules, and `ClaimResp` includes compact outlines for `pre_task_slice.reference_patterns`.'
  - 'AC-02: GIVEN an indexed workspace, WHEN `acdd hook pre-tool --mode block` receives `PreToolUse` JSON for `Grep`, `Glob`, `Bash` (`rg`/`grep`/`cat`/`sed`/`head`/`tail`), full-file `Read` (> 150 lines without narrow `limit <= 80`), or `lean-ctx` (`ctx_read`, `ctx_tree`, `ctx_shell` wrapping `acdd` or `rg`/`cat`/`sed`) targeting admitted `roots:`/`docs:` paths or indexed symbols, THEN it blocks with a parameterized `acdd_read` / `acdd_search` / `code_map_inspect` / `acdd docs get` command; WHEN the target is unindexed, gitignored, `git grep`, or a narrow `Read` (`limit <= 80`), THEN it exits allow with zero stdout noise.'
  - 'AC-03: GIVEN an active ACDD task worktree with declared `scope:` and `protected_paths`, WHEN `acdd hook pre-tool` receives an `Edit` or `Write` payload outside `scope:` or inside `protected_paths`, THEN it blocks before mutation naming the violating path and `acdd extend-scope` guidance; WHEN the path is inside `scope:`, THEN it allows and optionally attaches `pre_edit_shield` advisory lines.'
  - 'AC-04: GIVEN `hooks:` configuration in `acdd.yaml` (`enabled: bool`, `mode: block | advisory`, `scope_guard: bool`) and `acdd init --hooks <claude|codex|cursor|gemini|antigravity|all> [--mode block|advisory] [--dry-run]`, WHEN `hooks.enabled: false`, `ACDD_HOOKS=off`, or `acdd.yaml` is absent, THEN `acdd hook pre-tool` exits allow immediately with zero output; WHEN `acdd init --hooks` runs repeatedly on a repository, THEN it idempotently merges both `PreToolUse` (`acdd hook pre-tool`) and `PostToolUse` (`acdd lint --live-edit`) hook configurations without clobbering existing user hooks, and prints a copyable snippet for any harness without native `PreToolUse` config files.'
  - 'AC-05: GIVEN a `*.build` claim or `acdd verify` run, WHEN `pre_task_slice` exceeds the compact claim cap, THEN `ClaimResp` attaches a projected core slice (`max_net_loc`, `canonical_owners`, `reference_patterns`, `consumers`, `edge_cases`, `negative_boundaries`) instead of dropping the blueprint whole, surfaces live `budget {max_net_loc, approved, net_loc, remaining}`, `modified_existing_tests`, caller-ranked RRF reuse symbols, and `foreign_scope_writes` escalate hints; WHEN `acdd read --mode outline` runs, THEN `pre_edit_shield` orders `inv=` and `callers=` ahead of truncation and CLI outline stops duplicating the full `governance.arch_rules` array; and `acdd verify` delivers `edit_pulse` ratchet findings (`file_growth`, `complexity_regression`, `new_public_symbol`, `new_file`) and edit-time co-change sibling hints.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
---

# UX-006: PreToolUse enforcement hooks (all major harnesses + `lean-ctx`) and idempotent hook setup

Prose rules in `AGENTS.md` / `CLAUDE.md` achieve ~60-70% compliance over long agent sessions; models routinely fall back to raw `Grep`, full-file `Read`, `Bash(rg|cat|sed)`, or `lean-ctx` (`ctx_read`/`ctx_shell`) on indexed code and docs, burning context tokens and bypassing `pre_edit_shield`. Inspired by [`claude-code-lsp-enforcement-kit`](../reference/related-systems.md#claude-code-lsp-enforcement-kit), this milestone pairs ACDD's existing `PostToolUse` pulse (`acdd lint --live-edit`) with a fast, single-binary Rust `PreToolUse` guard (`acdd hook pre-tool`) and one-command multi-harness setup (`acdd init --hooks`).

## Tasks in this milestone

### task: pre-edit-shield-signal-and-canonical-owners

```yaml
task_ref: pre-edit-shield-signal-and-canonical-owners
target: "Filter pre_edit_shield rules strictly to rules whose from: selector governs the read file, fix 512-byte shield ordering so inv= and callers= are never truncated, stop CLI outline from duplicating governance.arch_rules, surface compact structural headroom (prod_lines/limit, dir_entries/limit) and active file lint counts, auto-derive a compact Canonical Owners card from active single_owner rules in code_map_overview and ClaimResp, inline compact symbol outlines for pre_task_slice.reference_patterns, never drop pre_task_slice whole (emit projected core when full slice overflows), expose live budget {max_net_loc, approved, net_loc, remaining}, modified_existing_tests, caller-ranked RRF symbols, foreign_scope_writes escalate hints, and edit_pulse ratchet findings + co-change siblings on verify"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-lint/src/
  - crates/acdd-index/src/
  - crates/acdd-state/src/
  - src/format/
  - src/state_bridge/
  - tests/acdd/
  - tests/query_context/
status: planned
```

- **Wave**: `0` | **Budget**: `~400` net prod LOC. Keeps `ClaimResp` within `CLAIM_DEFAULT_MAX_BYTES` (`profile_gates_claim_context_window_budget_matrix` with zero omitted core slices) and resolves Fable audit G1–G10.

### task: pre-tool-hook-engine-and-declarative-matchers

```yaml
task_ref: pre-tool-hook-engine-and-declarative-matchers
target: "Add `hooks:` config section (`enabled`, `mode`, `scope_guard`, optional custom tool matchers) to `acdd.yaml` schema and implement `acdd hook pre-tool [--mode block|advisory] [--surface mcp|cli]` over `open_strict_readonly_snapshot` (with `ACDD_HOOKS=off` escape hatch and automatic allow when `acdd.yaml` is absent) using a declarative tool-matcher table covering `Grep`, `Glob`, `Read`, `Bash`, `Edit`/`Write`, and third-party read/shell wrappers (`ctx_read`, `ctx_tree`, `ctx_shell`) on indexed paths/symbols and active-claim scope violations"
contract_revision: 1
depends_on:
  - pre-edit-shield-signal-and-canonical-owners
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-index/src/
  - crates/acdd-state/src/
  - src/cli/
  - src/format/
  - src/state_bridge/
  - tests/acdd/
  - tests/query_context/
status: planned
```

- **Wave**: `1` | **Budget**: `~350` net prod LOC. Normalizes hook JSON envelopes across Claude Code, Cursor, Gemini CLI / Antigravity, and Codex CLI into one pure decision function (`Allow | Advisory | Block`), reusing `open_strict_readonly_snapshot`, `pre_edit_shield`, and active-claim scope resolution without SQLite writes or Node.js dependencies.

### task: multi-harness-hook-installer-and-docs

```yaml
task_ref: multi-harness-hook-installer-and-docs
target: "Add `acdd init --hooks <claude|codex|cursor|gemini|antigravity|all> [--mode block|advisory] [--dry-run]` to idempotently merge `PreToolUse` (`acdd hook pre-tool`) and `PostToolUse` (`acdd lint --live-edit`) into major harness hook configs without clobbering user entries, and document setup and escape hatches in docs/reference/, skills/acdd/, and website/"
contract_revision: 1
depends_on:
  - pre-tool-hook-engine-and-declarative-matchers
tags: [default]
scope:
  - src/cli/
  - tests/acdd/
  - docs/reference/
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `2` | **Budget**: `~250` net prod LOC. Proves idempotent round-trip merging (preserving unrelated user hooks and `--dry-run` no-write safety) in table-driven CLI tests.
