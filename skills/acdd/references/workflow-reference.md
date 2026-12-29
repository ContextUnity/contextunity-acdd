[mode overridden: auto -> full, reason=instruction file requires complete content]

# ACDD `WorkflowDef` Reference (`version: 2`)

Every `WorkflowDef` YAML document uses strict `deny_unknown_fields` validation
and compiles via `acdd validate`. Repository defaults live in `.acdd/workflows/default.yaml`
(or fallback to embedded `code`); custom workflows live in `.acdd/workflows/`.

## 1. Inheritance & Execution Modes

- **`version: 2`** (required).
- **`inherit`**:
  - `base`: domain-pure worktree-isolated baseline (`gates: []`, `save: commit`, `contours: [paths, claims, administration]`, 7 core tools).
  - `code`: inherits `base`, adds full software lifecycle (`blueprint_synthesis` -> `tasks:` -> `reconcile` -> `run_tests` -> `polish` -> `integration_review` -> `handoff`), `limits.max_review_cycles: 5`, `protected_paths: [".acdd/workflows/**", ".acdd/lint/**"]`, `minor_defect -> quick_fix -> deliver` bounded by `code.diff_bounds`, `on_exhausted: rearchitect`, `tags: [default, docs]`, all 17 tools, `architecture`/`concurrency`/`project_isolation` contours, `code.seam` + `lint.lint` checks, and automatic stripping of disabled `code.*`/`docs.*` hooks when `modules.code: false` or `modules.docs: false`.
  - `documentation`: inherits `base`, sets `modules: { required: [docs, code] }`, and provides a compiler-free documentation/invariant lifecycle (`blueprint_synthesis` -> per-task `build`/`review`/`deliver` -> `verify_docs` -> `polish` -> `integration_review` -> `handoff`) gated on `docs.links` and `lint.lint` (`[arch, docs]`).
  - `none`: standalone graph with zero inherited settings.
  - `<relpath>[:<sha256_prefix>]`: inherit from a repo-confined YAML file (optional min-7-hex SHA-256 content pin; ready-to-copy `audit.yaml`, `spec_planning.yaml`, and `hotfix.yaml` templates ship under `references/acdd-workflow-examples/`).

Inherited maps (`paths`, `roles`, `commands`, `scope_args_by_pattern`, `proofs`,
`guidance`, `contours`, `gate_templates`) merge by key (`key: null` clears an
inherited entry; `base.yaml` defines default `paths` for `docs`, `adrs`, and
`instructions`). Workflows reject top-level `specs:` / `roadmap:` keys (which
belong in `acdd.yaml`) and legacy `docs.instructions` / `docs.adrs` context
lenses (redirecting to `paths.instructions` / `paths.adrs`) with
`ACDD_WORKFLOW_SCHEMA_INVALID`. Passing `--in-place` on `acdd start` overrides isolation to `in_place`,
`worktrees: manual`, top-level `save: none`, and neutralizes `save: commit`
to `none` while preserving `immutable: true`.

### Invoking Embedded & Custom Workflows

`--workflow` accepts an embedded baseline name (`base`, `code`, `documentation`), a custom workflow name resolved inside `.acdd/workflows/<name>.yaml`, or a root-confined `.yaml` path:

```sh
acdd start docs/milestones/<spec>.md                                              # default repo .acdd/workflows/default.yaml (or embedded code)
acdd start --goal "Localized bugfix" --workflow hotfix --scope src/x.rs           # repo overlay .acdd/workflows/hotfix.yaml (when present)
acdd start --goal "Update architecture docs" --workflow documentation             # compiler-free doc/invariant workflow
acdd start --goal "Draft AC-010 spec" --workflow .acdd/workflows/spec_planning.yaml # in-place planning copied from references/acdd-workflow-examples/
acdd start --goal "Audit auth paths" --workflow .acdd/workflows/audit.yaml --scope src/auth # read-only report under .acdd/reports/
acdd validate .acdd/workflows/hotfix.yaml                                         # validate any custom overlay standalone
```

## 2. Top-Level Policy Keys

| Key | Type / Allowed Values | Purpose & Defaults |
|---|---|---|
| `git` | `{ isolation: worktree \| in_place, worktrees: manual \| managed }` | Defaults: `worktree`, `manual`. `managed` creates/cleans task & run worktrees. |
| `save` | `none \| commit` | Default save action for terminal root gate (default `commit` in `base`). |
| `tags` | `[<string>, ...]` or `null` | Allowed task tags (`default` is always permitted; `code` adds `docs`). |
| `paths` | `{ <name>: [<glob>, ...] }` | Named non-spec path globs exposed as `paths.<name>` (`base.yaml` defaults: `docs`, `adrs`, `instructions`). |
| `protected_paths` | `[<glob>, ...]` | Paths protected from normal task edits even if matched elsewhere. |
| `default_tools` | `[<tool_name>, ...]` | Default MCP allowlist for gates omitting `tools:`. |
| `modules` | `{ preset?, enabled?, disabled?, required?, domains? }` | Subsystem preset/toggles (`domains.<id>: false \| null` patches domains). |
| `limits` | Object of 9 numeric caps | Bounds logs, guidance, diagnostics, metadata, execution timeouts, and cumulative review cycles per task. |

**`limits:` defaults**: `max_guidance_bytes: 32768`, `max_log_bytes: 1048576`,
`max_capture_bytes: 262144`, `max_line_bytes: 65536`, `diagnostic_inline_bytes: 4096`,
`max_metadata_bytes: 2048`, `max_trace_summary_bytes: 2048`,
`max_command_timeout_seconds: 1800`, `max_review_cycles: 3`.

## 3. Agents, Commands, Proofs & Reusable Catalogs

- **`agents.<id>`** (built-in `coordinator: { mode: inline }` is included by default):
  - `mode`: `subagent` (default) | `inline`.
  - `reuse`: `never` (default) | `on_reject` | `always` | `{ policy: never|on_reject|always, max_reuses?, max_context_tokens? }` (controls automatic session reuse vs fresh-session reset).
  - `models`: `["model", "model:reasoning", { model, reasoning? }]` (advisory ordered preferences).
  - `guidance`: inline agent instruction string (`null` clears).
  - `runner`: shell command template required for headless `acdd run` execution. Receives `ACDD_RUN_ID`, `ACDD_NODE_CURSOR`, `ACDD_CLAIM_REVISION`, `ACDD_WORKER_ID`, `ACDD_AGENT_SESSION_ID`, `ACDD_WORKTREE`, `ACDD_STATE_DB`, `ACDD_CODE_DB`, `TRACEPARENT`, and rendered `ClaimResp` over `stdin`.
  - `prompt_template`: optional stdin prompt template rendered before delivery to `runner`.

- **`commands.<id>`** (four YAML forms; `null` removes an inherited slot):
  - `{ unbound: true, description? }`: abstract slot (must be overridden before use).
  - `"<shell command>"`: plain command string.
  - `{ command, description?, timeout_seconds?, test_filter?, scope_args_by_pattern? }`: detailed command (`test_filter: true | false | "-- {test}"` expands `{test_filter}` from `--test <filter>`; `{scope_target}` expands from `scope_args_by_pattern` matching task scope globs).
  - `{ by_pattern: { "<glob>": "<command>", ... }, description?, timeout_seconds?, test_filter?, scope_args_by_pattern? }` (or YAML list of `{ pattern, command, ... }`): selects the most specific scope-matching command.

- **`proofs.<id>`**: `{ description?, schema: <JSON Schema>, rejection_kinds?: [...] }` reusable schema catalog referenced by `proof: <id>` (`base.yaml` defines `proofs.review` with `rejection_kinds: [defect, minor_defect, architectural_drift]` and `contours`; `code.yaml` adds `proofs.reconcile`).
- **`guidance.<id>`**: plain string or `{ description, criteria: [...] }` reusable slot referenced on gates (inline overrides use `{ inline: "..." }`).
- **`contours.<id>`**: `{ description, criteria: [...] }` required when referenced in a review gate's `contours:`.
- **`gate_templates.<id>`**: `{ gates: [...], command?, guidance?, max_attempts? }` expanded into any gate setting `use: <id>`.

## 4. Gates (`gates:` vs. `gates_patch:`)

`gates:` replaces inherited gates; `gates_patch:` patches inherited gates by
matching `id` or cursor (`"tasks.build"`, `"blueprint_synthesis.review"`)
(mutually exclusive with `gates:`, forbidden with `inherit: none`).

Inside `gates_patch`:
- `- <gate_id_or_cursor>: null` deletes an inherited gate.
- `after: <sibling_id>` or `before: <sibling_id>` inserts a new gate relative to an existing sibling.
- `PatchField` properties accept explicit `null` to clear an inherited value (`agent: null`, `command: null`).

### Gate, Container, & Swarm Fields

- `id`: unique gate name.
- `mode`: `linear` (default sequential) | `parallel` (simultaneous heterogeneous `gates[]` up to `max_concurrency` joining at one consolidated rejection barrier).
- `gates: [...]`: nested child gates (marks this gate a container).
- `swarm: { over, gates, max_concurrency?, supervisor? }`: dynamic sharding executor evaluating `swarm.over` (`spec.<field>`, `input.<field>`, `<gate_id>.<field>`, pipe fallback chains, YAML lists, `{ count: N }`, `{ items, args }`) into `ClaimResp.inputs`. Optional `supervisor: { agent, wake_on, interval_seconds?, max_interventions? }` stays at `0` tokens when shards progress cleanly and closes on `settled`.
- `coordinator`: optional container coordinator agent bound to `thread_id = <container_cursor>` and `@coordinator`.
- `when`: pure boolean expression (`!`, `&`, `+`, `|`, parentheses) over `tags`, `spec.*`, `input.*`, `<gate_id>.*`, `item.*`, `event.*`, and `diff.*` (allowed on root, container, and shard gates).
- `use`: expand named template from `gate_templates`.
- `agent`, `command`, `call` (`"<domain>.<action>"`), `with` (JSON arguments strictly for `call:`/`check:`).
- `checks`: list of `"<domain>.<check>"` or `{ check, with? }` (e.g. `code.seam`, `code.diff_bounds` with `{ against_gate, max_changed_lines, allow_new_files? }`, `lint.lint`, `code.signature_scope`, `docs.links`, `docs.specs`, `spec.deltas_applied`).
- `context`: list of domain context lenses as string shorthand (`"<ref>"`) or parameterized object (`{ context: "<ref>", with?: { ... } }`), e.g. `specs.memories`, `specs.memory` (base-agnostic), `paths.instructions`, `paths.adrs`, `docs.invariants`, `code.symbols`, `code.tests`, `code.external_callers`.
- `proof`: `none` (default) | `command` | `call` | `<catalog_id>` (including inherited `review` from `base.yaml` requiring `agent` + non-empty `contours`) | `{ scheme: <JSON Schema>, rejection_kinds?: [...] }` (`code` enforces `proofs.blueprint` with `rejected_alternatives` and non-empty `consumers`, `edge_cases`, and `reference_patterns` per task slice, and `proofs.blueprint_review` with `contours`, `spec_audit`, and `steelman_audit` verdicts on `blueprint_synthesis.review`).
- `tools` / `tools_add` / `tools_remove`: replace or adjust `default_tools` (validated fail-closed against static + registered `DomainProvider` plugin tools).
- `guidance`, `contours`, `scope` (`[<glob>, ...]` explicit gate scope e.g. `polish`, `reconcile`), `allow_protected_paths` (`[<glob>, ...]` subset of static `gate.scope` bypassing `protected_paths`).
- `save`: mutually exclusive variants `none` | `readonly` | `snapshot` | `commit` | `handoff` (`{ archive, prune, commit_scope, immutable, scope_mode?: lazy|strict|off, repack?: none|linear|by_task|last|squash, report? }`), plus scalar `none | readonly | snapshot | commit` shorthand. `save: snapshot` is valid only on leaf task/shard gates. `save.report` writes `.md` or `.json` strictly under `.acdd/reports/` using `{run_id}`, `{run_name}`, `{gate_id}`, `{spec_id}`.
- `max_attempts` (default `3`), `independent_from: [<cursor>]`, `need: [<cursor> | { any_of: [<cursor>, ...] }]` (enforces predecessor accepted tree match), `pass`, `on_exhausted` (sibling recovery gate when `max_attempts` is hit below `limits.max_review_cycles`), `fail` (scalar `<gate>` or ordered `{ <kind>: <gate> | { to, reset_context? } }` map validated against proof `rejection_kinds`).
- Passing a container predecessor gate with `proof` propagates structured outputs into downstream `ClaimResp.pre_task_slice` (`tasks[<task_ref>]` and `predecessor_proofs`).

```yaml
# Minimal repository overlay example (inherit: code + gates_patch + command bindings)
version: 2
inherit: code
tags: [default, docs]

commands:
  build_check: "pytest -q {scope_target} {test_filter}"
  verify_all: "pytest -q"

scope_args_by_pattern:
  "src/**/*.py": "tests/"

gates_patch:
  - id: tasks.build
    max_attempts: 4
```


## Context & Token Economy for Workflows

Keep agent runs fast and low-token without losing failure diagnostics:

1. **Order reviews fail-fast (`arch_review` -> `impl_review`)**: Run `arch_review` first on a fast model with lean `context:` (`paths.instructions`, `paths.adrs`, `docs.invariants`, `code.review_signals`, `code.external_callers` — omit heavy `code.symbols` and `specs.memories`). Route small non-architectural notes via `blackboard` (`topic: notes`) so `impl_review` bundles them into a single `minor_defect -> quick_fix -> deliver` pass.
2. **Assign light models to mechanical gates**: Pin a small, fast model to `tasks.deliver` (candidate `TreeOid` + `submit`) instead of inheriting a heavy reviewer model; keep command-only gates (`run_tests`) agentless.
3. **Quiet-on-pass command output**: Pass `-q` to `cargo clippy -q`, `cargo test -q`, `cargo check -q`, and use `--detail quiet` (`-q`) on verbose validators (`acdd validate`, `acdd lint eval`) so passing runs emit zero noise while failures still print full diagnostics.
4. **Silent subagent execution & terse receipts**: Add a `repo.terse_reply` guidance block instructing subagents to invoke batched tool calls silently and return only a 3–5 line receipt (`status`, `gate`, `tree_oid`, `blackboard_id`) without repeating `custom_evidence` or `blackboard` `findings`.
5. **Share compilation cache across parallel worktrees**: Enable `sccache` (`rustc-wrapper = "sccache"` in `~/.cargo/config.toml`) when `max_concurrency > 1`.
