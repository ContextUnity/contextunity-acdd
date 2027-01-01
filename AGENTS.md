# ContextUnity ACDD — Agent Router

## Instruction Authority (SSOT)

- **Root [`AGENTS.md`](AGENTS.md)** owns workspace routing, tool and script boundaries, worker self-claim, Git/worktree permissions, and the handoff workflow.
- **Domain/Owner `AGENTS.md` + [`TESTS.md`](TESTS.md) + [`docs/AGENTS.md`](docs/AGENTS.md)** own detailed architecture, `INV-SINGLE-OWNER`, test harness and placement rules, and documentation governance. `paths.instructions` loads them by scope.
- **Workflow `ClaimResp.guidance` (`.acdd/workflows/default.yaml` <- `code` <- `base`)** owns concise gate-specific and role-specific checklists. `acdd_claim` / `acdd claim` injects them.
- **Skills (`skills/*/SKILL.md`) & `acdd_guide`** own step-by-step procedures, evidence schemas, and SQLite/AST usage examples. Load them on demand.
- **Writing style**: Follow the [STE-inspired writing guide](skills/acdd/references/ste-writing.md) for instructions, guidance, skills, and documentation.

## Tool Routing (ACDD-First — Mandatory)

Start every code, symbol, architecture, and Markdown documentation lookup with ACDD.

- **Rule**: Use registered ACDD MCP tools first. All 17 `contextunity-acdd` MCP tools (`acdd_*`, `code_map_*`, `get_doc`, `ast_grep_search`) accept `worktree: ".worktrees/<name>"` — pass `worktree` when targeting a worktree instead of falling back to CLI `-C` or full-file `read_file`.
- **Builder execution discipline**:
  - Use `acdd_read` / `acdd read` for indexed code (with `ctx_read` fallback only for unindexed files) instead of full-file `read_file`.
  - Batch all planned edits across touched files before running `cargo`.
  - Run scoped `cargo test -q <filter>` (never unfiltered workspace `cargo test`) during `build` and `quick_fix`.
- **Exception**: Use the `acdd` CLI directly in these cases:
  - MCP is absent, for example in `swarm` workers.
  - A worktree changes `acdd.yaml`, `.acdd/lint/`, or workflow schemas ahead of `~/.local/bin/acdd`.
- **Do NOT use `cat`, `sed`, `head`, `tail`, or `lean-ctx` (`ctx_read`) on indexed code or docs.**
- **Do NOT default to `read_file`/`rg`/`grep` for symbol or doc discovery.**

Permitted targeted exceptions:

- **`rg -n`**:
  1. Gitignored or unadmitted paths (`.acdd/run/**`, `.acdd/tmp/**`, `/tmp/**`, `website/**`, `scripts/**`).
  2. Exhaustive literal, comment, or leftover sweeps across the whole repo after renames or removals.
  3. Fallback when `acdd` is unavailable or fails.
- **`read_file`**:
  1. Unadmitted, binary, or unindexed files.
  2. Narrow edit-prep fallback when `acdd_read` is unavailable.

| Intent | MCP (preferred when registered) | Exact CLI (`acdd` — omit `-C` when CWD is already the worktree) |
|---|---|---|
| Docs / ADRs / `AGENTS.md` / specs | `acdd_search(scope="docs")` -> `get_doc(path_or_id, detail="compact"\|"full", section=...)` | `acdd search "<query>" --scope docs` / `acdd docs search "<query>"` -> `acdd docs get <path> [--detail compact\|full] [--section "<heading>"]` |
| Orient & symbol discovery | `code_map_overview` -> `acdd_search(detail="compact")` -> `ast_grep_search` | `acdd query overview` -> `acdd search "<pat>" [--path <dir>] [--kind <k>]` -> `acdd ast grep '<pat>' [--path <dir>]` |
| Relations, callers, tests, removal | `code_map_inspect`, `code_map_explain`, `code_map_impact`, `code_map_analyze`, `code_map_query` | `acdd query inspect\|explain\|impact\|tests\|remove <sel> [--path <p>]`, `acdd query analyze [<target>] [--mode ...]`, `acdd query sql "<SQL>"` |
| Symbol body, outline, diff, literal search | `acdd_read(selector="Sym")` / `mode="outline"\|"delta"\|"search"` (`detail="full"` up to `48 KiB`) | `acdd read --selector <Sym> [<path>\|--path <p>]`, `acdd read <path> --mode outline\|delta\|search --pattern "<pat>" [--detail full]` |
| Hygiene & unified lint | `code_map_lint`, `code_map_query(operation="duplicates"\|"dead_tails", path=...)` | `acdd lint [<target>] [--categories all] [--live-edit <path>]`, `acdd query run duplicates --level symbol [--min-lines 5] --path <p>`, `acdd query run dead_tails --path <p>` |
| Built-in tool / workflow help | `acdd_guide(topic=...)` | `acdd guide [code\|query\|docs\|ast\|lifecycle\|acdd]` |
| Active run, gates & blackboard | `acdd_state`, `acdd_claim`, `acdd_verify`, `acdd_submit`, `acdd_blackboard` | `acdd start\|next\|status\|show\|context\|claim\|verify\|submit`, `acdd extend-scope <node> --path <glob> --reason "<why>"`, `acdd blackboard --action read\|post --topic <t> --author <id> --payload "<msg>" [--recipient-node <cur>]` |

### CLI Efficiency & Execution Rules

- **No repeated `cd /abs/path` or 200-char `-C` prefixes**:
  - Omit `-C` completely when your shell CWD is already the target worktree.
  - From another directory, pass relative `-C .worktrees/<name>`.
  - For a batched command, you can instead set `export ACDD_WORKSPACE_ROOT=.worktrees/<name> ACDD_RUN=<run>` once at the top.
  - Do **not** leave `ACDD_RUN` exported when you invoke `acdd verify run_tests`. Child `cargo test` processes then fail with `RUN_SELECTOR_AMBIGUOUS`. Pass `--run` explicitly or unset `ACDD_RUN`.
- **Budget overrides**: Always pass `--node` (for example, `task:<task_ref>`) when you post `approved_max_net_loc` decisions on `acdd_blackboard`. Without it, `submit` silently ignores the override.
- **Lint counts**: Use `acdd lint --severity error` for rapid edit iteration. Use `--rule <id>` with full `--generation` pagination to report workspace totals.
- **Batch read-only CLI queries**: Combine independent `acdd query ...` / `acdd read ...` / `acdd docs get ...` lookups into one shell command. Do not issue 10–30 sequential calls.
- **Worktree commands (`acdd exec`)**: Run `git`/`cargo` inside an active worktree via `acdd exec [--run <id|name>] [--worker <worker_id>] -- <program> [args...]`. OMIT `-C` on `acdd exec`. Pass inline shell snippets via `bash -c '...'` rather than `bash -s` (non-interactive stdin can hang).
- **Pre-built binary & code/schema skew**:
  - Use `acdd` on `$PATH` by default.
  - Exception: use pre-built `./target/release/acdd` / `./target/debug/acdd` (with sibling `acdd-code` in the same directory) when the worktree modifies Rust code, `acdd.yaml`, `.acdd/lint/*.yaml`, or workflow schemas ahead of `~/.local/bin/acdd`.
  - Never invoke `cargo run -- ...` for routine queries when a binary exists.
  - After you land code or schema changes onto `main`, rebuild and reinstall `~/.local/bin/acdd` and `~/.local/bin/acdd-code`. Then run `acdd reload`.
- **Shell & script discipline**:
  - Never run inline Python (`python3 -c` / heredocs) or ad-hoc `.py` edit/verification scripts.
  - Run heavy commands ONLY in `run_command(WaitMsBeforeAsync: 500)`. Heavy commands are `cargo build`, `cargo test`, `cargo clippy`, `acdd verify run_tests`, `./scripts/test-macos-ssh.sh`, and benchmarks.
  - Use `ctx_shell` for lightweight shell commands when compressed output helps; keep heavy builds/tests in `run_command(WaitMsBeforeAsync: 500)`.

## Read before work

- Read [documentation instructions](docs/AGENTS.md) before documentation changes.
- Read [architecture](docs/architecture/README.md) and [decisions](docs/adr/README.md) before structural changes.
- Read [src/AGENTS.md](src/AGENTS.md) and the crate instructions ([`acdd-core`](crates/acdd-core/AGENTS.md), [`acdd-code`](crates/acdd-code/AGENTS.md), [`acdd-state`](crates/acdd-state/AGENTS.md), [`acdd-cas`](crates/acdd-cas/AGENTS.md), [`acdd-gw`](crates/acdd-gw/AGENTS.md), [`acdd-ui`](crates/acdd-ui/AGENTS.md)) before source code changes.
- Read [roadmap](ROADMAP.md) and [specifications](docs/specs/README.md) for admitted direction and commitments.
- Read [tests/AGENTS.md](tests/AGENTS.md) for test placement and authoring boundaries.

## Routes

- Task & standalone checkpoints: Use `acdd snapshot save|restore|list|clear [<target>] [--all] [--rev N] [--run RUN] [--delete] [--older-than DUR] [--worktree PATH]` or `acdd_state(action: "snapshot")`. See [task snapshots](docs/reference/tasks.md#task-snapshots).
- Runtime behavior and setup: [README.md](README.md) and [docs](docs/).
- Architecture and modularity: [src/AGENTS.md](src/AGENTS.md), [architecture](docs/architecture/README.md), and [decisions](docs/adr/README.md).
- Interfaces: [configuration and tools](docs/reference/README.md), [task operations](docs/reference/tasks.md), [ACDD navigation](docs/reference/acdd.md), and [CLI commands](docs/reference/cli.md).
- Operations: [runbooks](docs/runbooks/README.md).
- Planning & live DAG waves: Use `acdd roadmap [spec_id] [--spec NAME] [--ready] [--active] [--tasks]` alongside [roadmap](ROADMAP.md) and [specifications](docs/specs/README.md).
- Roadmap updates: When you author specifications or refine milestone scope, sequencing, or release lines with the user, update [roadmap](ROADMAP.md) in the same change.
- Verification: [required gates](TESTS.md) and [test invariants](tests/AGENTS.md).
- ACDD tool discovery and task operations: Load the shared `acdd` skill.
- Blackboard: Follow the [Blackboard procedure](skills/acdd/SKILL.md#blackboard) for claim context, progress reports, and gate or agent handoffs.

### Canonical ownership & architecture rules

- Enforce `INV-CORE-LEAF`, `INV-STATE-NO-INDEX`, and `INV-STATE-BRIDGE-BOUNDARY` ([ADR 0001](docs/adr/0001-crate-dag-and-layer-boundaries.md)).
- Enforce `INV-STATE-PURE-MACHINE` and `INV-STATE-SQLITE-CONFINED` ([ADR 0003](docs/adr/0003-unified-profile-graph-and-state-machine.md)).
- Enforce `INV-SINGLE-OWNER`, `INV-GIT-SINGLE-OWNER`, and `INV-NO-DEAD-CODE-SHIMS` ([modularity](docs/architecture/modularity.md#single-owner-and-modularity-invariants)).
- Before you author a local grouping, matching, or walk helper, search existing owners via `acdd_search` / `ast_grep_search`. Search adjacent crates and formatters (`crates/*` vs `src/format/`, `acdd-core/path_policy.rs`).
- Inspect already-populated DTO/domain fields before you re-derive data downstream.
- Apply `INV-SPLIT-ALONG-DOMAIN-SEAMS` ([modularity](docs/architecture/modularity.md#single-owner-and-modularity-invariants)) whenever you touch an oversized file or callable:
  - Split production files above `1000` LOC (warning). The error ceiling is `1200`.
  - Split callables above cognitive complexity `20`.
  - Split along domain seams, never by line count.
- Escalate via `acdd_blackboard` (`topic: decisions` / `--action escalate`) before you add any new subsystem or exceed `~80-100` net production LOC for a defect fix.
- **Deep analysis, cohesive domain blocks & refactor-on-sight ("Replace, Don't Stack")**:
  - Before editing, analyze the owning crate's live graph (`code_map_analyze(mode="file_domains"|"hotspots")`, `code_map_impact`, and `acdd lint --categories arch --rule ARCH-V010-*`) so changes reinforce each crate's canonical architecture metaphor (`acdd-core` Constitution `core_pure` & Border `core_host`, `acdd-code` Optical Crystallography acyclic `models -> semantic -> lint_contract -> languages/scanner/docs -> ast -> linker -> pipeline -> store -> spectrum -> reader -> cli`, `acdd` Control Tower + pure `machine` + `StateStoreFactory`) rather than layering procedural spaghetti.
  - Inside the touched seam, burn down non-blocking `ARCH-V010-*` migration warnings (`.acdd/lint/rules-v010-migration.yaml`), delete retired shims/aliases/untyped `Value`/`anyhow` leaks, and promote each owned `ARCH-V010-*` rule from `warn` to `error` once its slice reaches `0` violations.
- **Mandatory crate `AGENTS.md` & lint-zone co-evolution**: Whenever a task creates, splits, folds, or changes a crate's or subsystem's architecture, ownership seams, or invariants, create or update that crate's `AGENTS.md` (`crates/acdd-{core,code,cas,gw,ui}/AGENTS.md`, `crates/acdd/AGENTS.md`, `src/AGENTS.md`) with an explicit submodule ownership map **in Wave 0 / Task 1 of the spec** so every subsequent builder and `arch_review` inside the same spec receives the live ownership map via `paths.instructions`, and delete retired crate routers. Verify `pre_edit_shield` zones and rules on newly split or relocated paths so file splits never drop `.acdd/lint/` rule coverage.
- **Custom wire codecs & `JsonSchema` parity**: When a wire or config type implements manual `Serialize`/`Deserialize`, implement matching manual `schemars::JsonSchema` in the same file. Never pair custom string serialization with `#[derive(JsonSchema)]`.
- **No scope-avoidance shadow logic**: Never re-derive upstream facts via secondary AST walkers, text scans, or `db/` SQL passes to stay inside a narrow task `scope:`. Extend scope to the canonical upstream producer (`ScopeTraversal`/`ScopeAnalysis`/linker facts) or escalate to `rearchitect`.
- **No `approved_max_net_loc` rubber-stamping**: Before approving any `approved_max_net_loc` override above a task budget (or `> 400` prod LOC), verify on `acdd_blackboard` that the growth does not come from a parallel walker/pass duplicating an existing owner (`SinglePassExtractor`, `ScopeAnalysis`, `CallableRoles`, `Liveness`).

### Mandatory clone & dead-tail hygiene

Run these checks before you submit `build` or pass `review` / `integration_review`:

1. `code_map_query(operation="duplicates", path=<scope>)`. CLI equivalent: `acdd query run duplicates`.
2. `code_map_query(operation="dead_tails", path=<scope>)`. CLI equivalent: `acdd query run dead_tails`.
3. `acdd lint` (`code_map_lint`).

For `integration_review`, run the queries workspace-wide without `path`/`target`.
Builders eliminate and independent reviewers reject introduced `>= 5`-line clones, `phantom_tested` dead code, `dead_tails`, `dangling_calls`, and lint errors.
Every new inherent struct method or constructor requires a live non-test production caller in the same task; gate test-only constructors behind `#[cfg(any(test, feature = "test-support"))]`.
In dual `[lib]` + `[[bin]]` crates (such as `crates/acdd-code/src/cli/**`), import library symbols in binary handlers via explicit `use <crate_name>::...;` paths (for example `use acdd_code::...;`) so cross-target production liveness resolves cleanly without false-positive `dead_tails`.
Keep existing test function names stable during `build` and `quick_fix` so `syntax.weakened_assertion` never fires false `(test removed)` diagnostics.
Do not use temporary exclusion lists.

### Blackboard notes and rejection findings

- Use Blackboard `notes` for non-obvious technical context. Do not post routine gate status, passing tests, or SHAs that add no context.
- Before you reject a review, post structured `findings` with concrete remediation. Then include the message ID in the required typed rejection findings. See the [Blackboard procedure](skills/acdd/SKILL.md#blackboard).

### Workflow and gates

- Follow the active `WorkflowDef` (`.acdd/workflows/default.yaml`) and `ClaimResp` (`contract` and `guidance`) for gate sequence, proof policy, roles, models, and contours.
- `acdd_state` is active-run-only. Use CLI `acdd roadmap` / `acdd draft` for spec planning and drafting.
- Repository roles in `.acdd/workflows/default.yaml` (`code`) use `mode: subagent` without shell `runner:` commands. Coordinators MUST NOT call `acdd run` (`WORKFLOW_RUNNER_REQUIRED`).
- Orchestrate gates explicitly via `claim`/`verify`/`submit`. Complete `blueprint_synthesis.synthesize` -> `blueprint_synthesis.review` before you claim tasks. Task reviews run sequentially: `build` -> `arch_review` -> `impl_review` -> `deliver` (with `minor_defect` on `impl_review` routing to `quick_fix -> deliver` and `on_exhausted: rearchitect`). `rearchitect` is a **read-only architectural diagnosis and spec-amendment role** — coordinators must never ask `rearchitect` to edit production code. After tasks complete, `reconcile` runs before `run_tests` (`tasks -> reconcile -> run_tests`).
- Task builds and reviews run scoped seam tests and strict Clippy. They do not force the full suite. Follow [TESTS.md](TESTS.md) for verification commands and counts.
- The workflow registers `rust-check-and-test` as strict Clippy, scoped tests (`{scope_target}` + `{test_filter}`), and `cargo test --test commitment_integrity`.
- For automated gates (`build`), run these commands against the same claimed worktree, without manual evidence assembly:
  1. `acdd verify <node_cursor> --test <module_path::test_fn>` (or MCP `acdd_verify`).
  2. `acdd submit <node_cursor> --action pass` (or `acdd_submit`).
- Delivery infers proof from the accepted candidate tree.
- Review and schema-defined gates provide their declared typed evidence payload (`custom_evidence`).
- Write temporary agent or workflow scratch files (inventories, baselines, scratch JSON/notes) under `.acdd/tmp/`, not directly in `.acdd/`. Exception: engine-managed files.

**Hotfix workflow (`.acdd/workflows/hotfix.yaml`)**:

- Use it for localized bugfixes that do not need a milestone spec, `blueprint_synthesis`, or `integration_review`.
- Start an ephemeral run via `acdd start --goal "<summary>" --workflow hotfix [--scope <path> ...]`. Add `--worktree` when you need isolated branch execution.
- Run `goal.build` -> `goal.impl_review` -> `goal.deliver` -> `run_tests` -> `handoff` (with `minor_defect -> goal.quick_fix -> goal.deliver`). A `run_tests` or `handoff` failure routes to `polish`.

**Release workflow (`.acdd/workflows/release.yaml`)**:

- Use it to cut a release: version bump, `CHANGELOG.md`, landing/nightly sync, full verification, and independent review.
- Run `acdd start --goal "Release vX.Y.Z" --workflow release --worktree`.
- `git push`, tagging, and publishing still need explicit user approval.

<!-- acdd:agents-verification:start -->
### Contract authoring and capability tests

- Follow [`tests/AGENTS.md`](tests/AGENTS.md) and [`TESTS.md`](TESTS.md) for these rules:
  - Place tests inside existing canonical binaries (`tests/core.rs`, `tests/mcp.rs`, `tests/acdd.rs`, `tests/commitment_integrity.rs`, `crates/acdd-code/tests/{core,query_context,linker,languages,commitment_integrity}.rs`, `crates/acdd-state/tests/state_integration.rs`).
  - Reuse `RunHarness::in_memory()` / `PersistedSnapshot`.
  - Use table-driven contract matrices.
  - Add zero review-fix test bloat.
  - Leave zero `/tmp/contextunity-test-*` leaks (`BEFORE == AFTER`).
- **Build seam proof**:
  - Author compiling, passing scoped tests directly in `build`, within `exit_code == 0` and `max_net_loc` budgets. Do not add separate runtime-red `contract` steps.
  - `.acdd/workflows/default.yaml` configures `lint.lint` + `rust-check-and-test`.
  - `code.seam` AST reachability remains active in the embedded `code` workflow and opt-in overrides.
- **Scope extension**: Extend scope via `acdd extend-scope` / `acdd_state(action: "extend_scope")` within the limits stated in `ClaimResp.guidance`.
<!-- acdd:agents-verification:end -->

<!-- acdd:contract-synthesis:start -->
## Architectural Blueprint Synthesis Gate (`blueprint_synthesis`)

`blueprint_synthesis` runs before tasks: `synthesize` (agent: `architect`) $\to$ `review` (agent: `blueprint_reviewer`). Load [`contract-planning`](skills/contract-planning/SKILL.md). Then follow these rules:

1. Keep blueprints strictly at the **architectural seam level**:
   - Include canonical owners, layer boundaries, invariants, `incoming_seams`/`outgoing_seams`, `negative_boundaries`, `max_net_loc <= ~400-500` prod LOC, and behavioral `verification_seam`s.
   - Write zero pseudocode, exact CLI flag recipes, or raw SQL in prose.
   - Run `code_map_impact` for breaking changes before you set `scope:`.
   - Separate unrelated `AC-*`/subsystems across tasks.
   - Verify live file paths vs directory modules. Whenever a task splits a file covered by `.acdd/lint/rules-v010-migration.yaml` (`foo.rs -> foo/`), admit `.acdd/lint/rules-v010-migration.yaml` in that task's `scope:` or widen the rule path to `foo/**` so `ARCH-V010-*` coverage never drops.
   - Keep milestone invariants aligned 1:1 with ADRs.
   - Never stack `serde_json::Value -> Raw* -> *View` translation shims across `acdd-core`/`acdd-code` without either typing the upstream producer first or scheduling an immediate post-cutover cleanup task in the same spec.
   - Escalate or split unrelated upstream gaps. Do not inflate task scope.
2. Keep `protected_paths` (`Cargo.toml`, `crates/*/Cargo.toml`, `.acdd/workflows/**`, `.acdd/lint/**`) off-limits without explicit authorization (`allow_protected_paths` or narrowed non-wildcard static `task.scope`).
3. Before you submit, post a concise architectural decision on `acdd_blackboard` (`topic: decisions`) and materialize per-task slices (`proof.tasks[<task_ref>]`).
4. Independent blueprint reviewers verify architecture, owners, scopes, and seams. They never demand pseudocode or low-level code recipes during `blueprint_synthesis.review`.
<!-- acdd:contract-synthesis:end -->

## First-Class Audits & `reconcile` Governance Loop ([ADR 0023](docs/adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md))

- **Audit specs (`docs/specs/audit/`)**: Populated strictly via intentional runs of `.acdd/workflows/audit.yaml` following [architectural & anti-slop audit playbook](skills/acdd/references/architectural-audit.md) (never dump out-of-scope defects into `audit/` ad-hoc during normal `build`/`review`). Every finding declares `affected_paths` and mandatory `lint_guard` (`rule | planned_rule | not_lintable`). Completed audit scopes archive to `docs/specs/audit/archive/`.
- **Planning & closure**: `blueprint_synthesis.synthesize` reviews `docs/specs/audit/` for assigned `owner_spec` findings and unassigned `planned` findings overlapping `scope:`; `integration_review` verifies every assigned finding is closed (`status: completed` + `verified_in`, `0` violations on `lint_guard.rules`) before `handoff`.
- **`reconcile` feedback loop**: Right after `tasks`, evaluate both (1) **executable lint rule gaps** (add/tighten `.acdd/lint/` rules for recurring task defects) and (2) **instruction/guidance sufficiency** (fix missing or ambiguous rules in `AGENTS.md`, crate `AGENTS.md`, or `skills/` directly in `reconcile`). Reserve `docs/memories/` + `.retro/` strictly for cross-run empirical traps and post-mortem evidence — never duplicate active `AGENTS.md` instructions or `docs/specs/audit/` defect ledgers.

## Documentation scan before handoff

Before terminal handoff, launch a documentation agent in the run worktree.

1. Give the agent these inputs:
   - The spec manifest.
   - The final diff against the selected target base.
   - The accepted task evidence.
   - An explicit admitted documentation write scope. Include `website/` whenever user-facing docs, CLI/MCP, workflows, or configuration change.
2. Require the agent to load `agent-instructions` and to read `docs/AGENTS.md` and affected owner instructions.
3. Require the agent to reconcile these surfaces with live code and tests:
   - Behavior, CLI/MCP, configuration, workflows, architecture, invariant descriptions, skills, and examples.
   - `website/` (`website/pages/`, `website/templates/`, `website/sync-docs.py`).
4. Run `rg -n` for removed or renamed config keys, lens names, and workflow identifiers across `README.md`, `AGENTS.md`, `docs/AGENTS.md`, `docs/adr/`, `docs/specs/AGENTS.md`, and `website/pages/*.md.in`. `sync-docs.py` does not rewrite hand-authored `.md.in` prose outside sync markers.
5. Update affected pages. Explain when no update is needed. Preserve task-level documentation co-evolution.
6. Route source defects to their task owner. Route architecture decision changes to owner approval.
7. Post the scanned content binding, updates, checks, and unresolved findings on `acdd_blackboard`.
8. Submit the documentation edits for independent review.
9. Run the final checks in `TESTS.md`. Include `cargo run -- docs check`, `cargo run -- validate`, and `./website/build.sh --check` (covers `sync-docs.py && zola build && zola check`).
10. If implementation changes afterward, repeat the affected scan.

The coordinator launches the agent. This step adds no ACDD gate or runtime launcher.

## Worktrees and Git permissions

Worktrees live at `.worktrees/<run_name>` for isolated runs and `.worktrees/<run_name>-<task_ref>` for concurrent tasks.

### Permitted Git operations inside active ACDD workflows

- Task commits:
  - With `save: commit`, ACDD creates the atomic plumbing delivery commit on `acdd submit` and stamps `Acdd-Claim`. Do not create duplicate commits.
  - Commit messages: Write meaningful conventional subjects that describe what changed and why. Never use bare `GOAL-<id>` or raw run-ID placeholders.
  - Candidate immutability: Keep accepted candidate trees (`save: { commit: { immutable: true } }` / `save: handoff`) immutable.
  - Candidate drift: Rebind drift via `acdd reopen` or confined Git restore. Then renew required verification (`acdd verify`) and obtain independent review before a terminal receipt.
  - Delivery fails closed (`TASK_CANDIDATE_MISMATCH`) on un-rebound drift. Follow the [task reference](docs/reference/tasks.md) for recovery.
- History integration:
  - Keep run branch history strictly linear: one `deliver` commit per task, an optional `polish` commit, and one `handoff` commit.
  - `acdd run` lands completed task branches via `rebase-ff` (`integrate_task_branch`).
  - Manual worktree runs MUST also integrate via linear `rebase-ff`. Run `git rebase <run-branch>` in the task worktree, then `git merge --ff-only <task-branch>` in the run worktree.
  - Never create non-FF `Merge branch 'task/...'` commits. Never create ad-hoc manual commits on the run branch outside `deliver` / `polish` / `handoff`.
  - Terminal verification confirms content equivalence by Git `TreeOid` (`verify_tasks_integrated` / `TASK_NOT_INTEGRATED`).
  - Before handoff, obtain independent `integration_review` and repository verification bound to the final content. Follow the task and CLI references.
- Branch integration: Integrate delivered task branches into the run branch, delete temporary task branches, and remove task worktrees (`git worktree remove <worktree-path>`).

### Terminal Run Verification and Handoff Procedure

When every task in the run is completed or cancelled:

1. **Absorb Polish & Verify Repository Gates (`run_tests`)**:
   - Commit all working-tree polish in the run worktree. Then run `acdd verify run_tests`.
   - The command executes `check_full_repo` from `.acdd/workflows/default.yaml` via `./scripts/check-full-repo.sh`.
   - The script first runs `commitment_integrity`, workspace strict Clippy, `docs check`, and `validate` sequentially.
   - The script then runs `cargo test --workspace --all-targets --features acdd/test-support,acdd/failpoints,acdd-state/test-support,acdd-state/failpoints` on Linux and `./scripts/test-macos-ssh.sh` on the configured macOS SSH host in parallel.
   - `polish` runs fast `polish_check` without duplicating full Linux + macOS test suites.
   - Verify `/tmp/contextunity-test-*` `BEFORE == AFTER` locally. Remote macOS leak checks run inside `scripts/test-macos-ssh.sh`.
   - Never assemble manual `ssh`/`rsync` commands for macOS verification. Always invoke `acdd verify run_tests` or `./scripts/test-macos-ssh.sh`.

2. **Submit `run_tests`, Independent `integration_review`, and Pre-Handoff Retrospective**:
   1. Submit `acdd submit run_tests --action pass`.
   2. Claim and complete `integration_review` with an independent reviewer (`custom_evidence` across declared contours).
   3. Before handoff, write the pre-handoff retrospective to primary `docs/memories/.retro/<workflow>/` via a dedicated coordinator.
   4. Submit `acdd submit handoff --action pass`. It runs `save: handoff` with `archive: true`, `prune: true`. It moves the completed spec to `archive/` and prunes the active run into `run_tombstones`.

3. **Run Landing**:
   In the primary worktree (`main`), fast-forward the run branch, remove the run worktree, and delete the run branch:
   `git merge --ff-only <run-branch>`
   `git worktree remove .worktrees/<run_name>`
   `git branch -d <run-branch>`

### Operations requiring explicit user approval

- Commits on `main`: Do not create Git commits directly on `main` without explicit user approval.
- Dangerous Git operations: These require explicit user approval:
  - History rewrites (`git reset --hard`, destructive rebases, force pushes).
  - Branch deletion outside task/milestone cleanup.
  - Repository-level state clearing.
- Remote publications: `git push`, tagging, releases, and credential publication require explicit user approval.
- Benchmarks: Do not run benchmarks without explicit user approval. Read [benchmark instructions](benchmarks/AGENTS.md) before benchmarking.

## Versioning and Release Notes

- **Mandatory Changelog Update**: When you bump crate versions in `Cargo.toml` / workspace member manifests or prepare a release tag, update [`CHANGELOG.md`](CHANGELOG.md) in the same change.
  - Record user-visible additions, behavioral changes, fixes, and migration/breaking notes under `## [<version>] - YYYY-MM-DD`.
  - Move relevant entries out of `[Unreleased]`.
- **Workspace Version Sync**: Keep `Cargo.toml`, `crates/*/Cargo.toml`, installation guides (`INSTALL.md`), and workspace contract tests synchronized to the same version.

## Worker Orchestration & Background Reviews

Execute `mode: subagent` gates via native subagents, swarm workers, or background `codex exec` processes. Run `codex exec` with `run_command` and `WaitMsBeforeAsync: 500`. Use reactive wakeup without polling.

### Worker self-claim, navigation & thin coordinator prompt (mandatory for `mode: subagent`)

The parent/coordinator session follows these rules:

- It MUST NOT call `acdd_claim` / `acdd claim` on a subagent's behalf.
- It MUST NOT pre-author code recipes or `custom_evidence` JSON payloads.
- It MUST launch workers with only `(run, node_cursor, worker_id, worktree)`. Exception: add the pre-built binary path only if a worktree changed schema ahead of `$PATH` `acdd`.

Instruct every worker to follow these steps:

1. Call `acdd_claim` / `acdd claim` first to obtain `ClaimResp.worktree`. Omit `--worktree` on `managed` task gates.
2. Index or sync that worktree once. Run `acdd build` only when `.acdd/code-map.sqlite` is absent. After edits, use incremental `acdd delta [paths...]` instead of full `acdd build`.
3. Read `paths.instructions`, `ClaimResp.contract`, `ClaimResp.guidance`, `pre_task_slice`, `unresolved_findings`, and `blackboard`.
4. Navigate and read indexed code and docs first via ACDD MCP or the `acdd` CLI (`acdd query ...`, `acdd read --selector ...`, `acdd docs get|search`, `acdd ast grep`, `acdd lint`). Batch independent read-only CLI calls. Follow the prohibitions and exceptions in [Tool Routing](#tool-routing-acdd-first--mandatory).
5. Omit `-C` when already in `ClaimResp.worktree`, or set `ACDD_WORKSPACE_ROOT`/`ACDD_RUN` once. Run `git`/`cargo` via `acdd exec [--worker <id>] [--run <run>] -- <cmd>`. OMIT `-C` on `acdd exec`.

### Round-1 builder discipline

- Before you edit, run workspace-wide `code_map_impact` / `ast_grep_search` across `archive`/`sync`/`restore`/examples/sibling docs to find every caller and doc.
- When you touch a file past 1000 non-test LOC or a callable past cognitive complexity 20, split it along domain seams (`INV-SPLIT-ALONG-DOMAIN-SEAMS`), never by line count.
- Enforce UTF-8 `is_char_boundary` on byte-index string slicing.
- Enforce fail-closed empty-scope checks.
- Reuse canonical owners to eliminate duplicate walkers and parsers.

### Builder continuity, context hygiene & budget authority

- On a first lightweight `review` rejection, reuse the same builder worker or `codex exec resume <SESSION_ID>`. This applies only when its session context is still compact (`< ~100K` tokens / small-to-medium diff).
- Spawn a **fresh** builder session when the builder's context is already heavy (`>= ~100K` tokens or large multi-file tasks) or on a repeated (`>= 2nd`) rejection.
- On repeated `>= 2` multi-boundary rejections, also escalate or upgrade the worker model.
- The worktree `git diff`, `ClaimResp.unresolved_findings`, and `acdd_blackboard` preserve full state for a fresh session. They carry no stale context or confirmation bias.
- On any rejection, complete these steps before you submit `polish`:
  1. Load `close-review-findings`.
  2. Trace the full owner path across all ingress surfaces (`CLI`, `MCP`, internal handlers).
  3. Run a live `CLI`/`MCP` smoke check against `--state-db` (or a stateful fixture).
- Apply budget, review-loop, and spec-amendment limits from the role guidance returned with each dispatched gate (`acdd next`).

### Independent review

Instruct an independent reviewer to self-claim and submit `review` / `integration_review`. The reviewer has a distinct `worker_id`, enforced by `independent_from`. The reviewer follows these rules:

- Check every spec `AC` 1:1.
- Verify measured net LOC against the approved budget.
- Run `code_map_query` (`duplicates` & `dead_tails`). Run it workspace-wide on `integration_review`.
- Verify non-fallback fast-path proofs.
- Route repeated multi-surface defects to `architectural_drift` (`rearchitect`).

### Supervisor wakeups (`swarm.supervisor`)

- **Trigger**: `swarm.supervisor` posts a `Wake` message on `blackboard` (`@agent:supervisor`, e.g., `escalated`/`stuck`/`stalled`/`reject`/`failed`).
- **Rule**: The coordinator MUST manually launch the configured `swarm.supervisor.agent` model/agent to inspect and unblock the stalled or escalated work. This rule applies until `acdd up` automates the launch.
- Do not leave the wake unread.
