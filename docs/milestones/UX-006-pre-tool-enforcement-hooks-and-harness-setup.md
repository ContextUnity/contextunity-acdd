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
  - crates/acdd-index/src/
  - src/cli/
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
acceptance_criteria:
  - 'AC-01: GIVEN an indexed workspace, WHEN `acdd hook pre-tool --mode block` receives `PreToolUse` JSON for `Grep`, `Glob`, `Bash` (`rg`/`grep`/`cat`/`sed`/`head`/`tail`), full-file `Read` (> 150 lines without narrow `limit <= 80`), or `lean-ctx` (`ctx_read`, `ctx_tree`, `ctx_shell` wrapping `acdd` or `rg`/`cat`/`sed`) targeting admitted `roots:`/`docs:` paths or indexed symbols, THEN it blocks with a parameterized `acdd_read` / `acdd_search` / `code_map_inspect` / `acdd docs get` command; WHEN the target is unindexed, gitignored, `git grep`, or a narrow `Read` (`limit <= 80`), THEN it exits allow with zero stdout noise.'
  - 'AC-02: GIVEN an active ACDD task worktree with declared `scope:` and `protected_paths`, WHEN `acdd hook pre-tool` receives an `Edit` or `Write` payload outside `scope:` or inside `protected_paths`, THEN it blocks before mutation naming the violating path and `acdd extend-scope` guidance; WHEN the path is inside `scope:`, THEN it allows and optionally attaches `pre_edit_shield` advisory lines.'
  - 'AC-03: GIVEN `hooks:` configuration in `acdd.yaml` (`enabled: bool`, `mode: block | advisory`, `scope_guard: bool`) and `acdd init --hooks <claude|codex|cursor|gemini|antigravity|all> [--mode block|advisory] [--dry-run]`, WHEN `hooks.enabled: false`, `ACDD_HOOKS=off`, or `acdd.yaml` is absent, THEN `acdd hook pre-tool` exits allow immediately with zero output; WHEN `acdd init --hooks` runs repeatedly on a repository, THEN it idempotently merges both `PreToolUse` (`acdd hook pre-tool`) and `PostToolUse` (`acdd lint --live-edit`) hook configurations without clobbering existing user hooks, and prints a copyable snippet for any harness without native `PreToolUse` config files.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
---

# UX-006: PreToolUse enforcement hooks (all major harnesses + `lean-ctx`) and idempotent hook setup

Prose rules in `AGENTS.md` / `CLAUDE.md` achieve ~60-70% compliance over long agent sessions; models routinely fall back to raw `Grep`, full-file `Read`, `Bash(rg|cat|sed)`, or `lean-ctx` (`ctx_read`/`ctx_shell`) on indexed code and docs, burning context tokens and bypassing `pre_edit_shield`. Inspired by [`claude-code-lsp-enforcement-kit`](../reference/related-systems.md#claude-code-lsp-enforcement-kit), this milestone pairs ACDD's existing `PostToolUse` pulse (`acdd lint --live-edit`) with a fast, single-binary Rust `PreToolUse` guard (`acdd hook pre-tool`) and one-command multi-harness setup (`acdd init --hooks`).

## Tasks in this milestone

### task: pre-tool-hook-engine-and-declarative-matchers

```yaml
task_ref: pre-tool-hook-engine-and-declarative-matchers
target: "Add `hooks:` config section (`enabled`, `mode`, `scope_guard`, optional custom tool matchers) to `acdd.yaml` schema and implement `acdd hook pre-tool [--mode block|advisory] [--surface mcp|cli]` over `open_strict_readonly_snapshot` (with `ACDD_HOOKS=off` escape hatch and automatic allow when `acdd.yaml` is absent) using a declarative tool-matcher table covering `Grep`, `Glob`, `Read`, `Bash`, `Edit`/`Write`, and third-party read/shell wrappers (`ctx_read`, `ctx_tree`, `ctx_shell`) on indexed paths/symbols and active-claim scope violations"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - src/cli/
  - src/state_bridge/
  - tests/acdd/
  - tests/query_context/
status: planned
```

- **Wave**: `0` | **Budget**: `~350` net prod LOC. Normalizes hook JSON envelopes across Claude Code, Cursor, Gemini CLI / Antigravity, and Codex CLI into one pure decision function (`Allow | Advisory | Block`), reusing `open_strict_readonly_snapshot`, `pre_edit_shield`, and active-claim scope resolution without SQLite writes or Node.js dependencies.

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

- **Wave**: `1` | **Budget**: `~250` net prod LOC. Proves idempotent round-trip merging (preserving unrelated user hooks and `--dry-run` no-write safety) in table-driven CLI tests.
