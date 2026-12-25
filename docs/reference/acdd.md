---
title: "Augmented Context & Dispatch Discipline (ACDD)"
doc_type: guide
---

# Augmented Context & Dispatch Discipline (ACDD)

**Augmented Context & Dispatch Discipline (ACDD)** is ACDD's declarative lifecycle
state machine (`crates/acdd-state`, `crates/acdd-spec`, and `crates/acdd-core`) for structured AI and
human software engineering. Instead of letting coding agents run open-ended
loops over an entire repository, ACDD binds Git-tracked specifications, SQLite
run state, and declarative `v2` YAML `WorkflowDef` graphs into atomic, verifiable
**gates** that deliver only the context needed for the active step.

---

## 1. What ACDD Is

ACDD separates *what* must be built from *how* work is governed and verified:

1. **Git-Tracked Authority (`docs/milestones/*.md`, `docs/plans/*.md`)**: Humans
   and architects keep contracts, `### task:` specifications, write perimeters
   (`scope`), dependency edges (`depends_on`), and proof policies in Markdown
   under Git (`specs:` configurations in `acdd.yaml`, parsed and validated by
   `crates/acdd-spec` over `SpecRuntimeOverlay`). Milestone and task `spec`
   references and `acceptance_criteria` project only the claimed task's criteria
   into `ClaimResp.contract`.
2. **Persistent Run Queue & Proof Store (`.acdd/state.sqlite`)**: ACDD
   synchronizes specifications and workflow graphs into the primary worktree's
   `.acdd/state.sqlite` (`runs`, `gate_nodes`, `task_dependencies`, `subtasks`,
   `gate_claims`, `gate_traces`, `gate_artifacts`, `blackboard`,
   `run_tombstones`). Rebuilding `.acdd/code-map.sqlite` never resets active run
   state or traces.
3. **Declarative Governance Workflow (`version: 2` `WorkflowDef`)**: Defines Git
   isolation/integration (`git:`), persistence (`save:`), roles, commands,
   `DomainProvider` hooks (`call`, `checks`, `context`, `tools_add`/`tools_remove`),
   proof schemas, guidance slots, review contours, and ordered gates with `pass` /
   `fail` edges.

### Stage-Tailored Context Injection (`ClaimResp`)

Claiming a gate returns the budgeted `ClaimResp` bundle ([ADR 0006](../adr/0006-budgeted-gate-context-and-dual-surface-parity.md), [`crates/acdd-state/src/context/mod.rs`](../../crates/acdd-state/src/context/mod.rs))
ordered across 6 priority tiers inside a default `<= 24,576`-byte (`24 KiB`) compact soft inline budget (or `detail="full"` up to `48 KiB`, bounded by `ResponsePolicy.max_output_bytes`):

1. **Tier 1 (`contract` + `guidance`)**: Mandatory claimed task/gate specification
   and resolved gate guidance entries (never truncated; settled at its exact
   `total_bytes` fixpoint and fails with `GUIDANCE_BUDGET_EXCEEDED` only when
   mandatory Tier 1 plus required omission notices exceeds
   `max_guidance_bytes.min(ResponsePolicy.max_output_bytes)`, degrading
   gracefully when compact Tier 1 exceeds `24,576` bytes within that hard cap).
2. **Tier 2 (`unresolved_findings` + failed trace tail)**: Structured findings and
   the tail of the latest failed trace log after a reject/fail rewind (omitted
   into `omitted_sections` when exceeding compact budget).
3. **Tier 3 (`pre_task_slice`)**: Pre-task blueprint slice (`proof.tasks[<task_ref>]`,
   including optional `consumers`, `edge_cases`, and `reference_patterns`)
   emitted by `blueprint_synthesis`, and `predecessor_proofs` from completed
   upstream sibling gates in the same container (e.g., `audit` `recon -> analyze -> triage`).
   When the full slice exceeds the compact claim cap, `ClaimResp` attaches a
   projected core slice (`max_net_loc`, `canonical_owners`, `reference_patterns`
   with compact symbol outlines, `consumers`, `edge_cases`, `negative_boundaries`)
   instead of dropping the blueprint whole. `*.build` claims and `acdd verify`
   also surface the live `budget` (`BudgetStatus`: `max_net_loc`, `approved`,
   `net_loc`, `remaining`), `modified_existing_tests`, caller-ranked reuse symbols,
   and `foreign_scope_writes` escalate hints; `acdd verify` delivers `edit_pulse`
   ratchet findings (`file_growth`, `complexity_regression`, `new_public_symbol`,
   `new_file`) and edit-time co-change sibling hints.
4. **Tier 4 (`dependency_receipts`)**: Receipts from completed dependency tasks.
5. **Tier 5 (`blackboard`)**: Up to 8 relevant blackboard `notes`, `blockers`,
   and `decisions` entries capped at 1200 characters each (excludes `findings`,
   which arrive in Tier 2 `unresolved_findings`), recording omitted counts in
   `omitted_sections` whenever `shown < relevant_total`.
6. **Tier 6 (`context_lenses`)**: Dynamic `DomainProvider` lenses declared on the
   gate's `context:` list (e.g., `specs.memories`, `paths.instructions`, `paths.adrs`, `docs.invariants`,
   `code.symbols`, `code.tests`, `code.external_callers`), compacted upfront at
   the producer and trimmed cleanly by section if needed and reported in `omitted_sections`
   with actionable CLI/MCP inspection hints in Markdown.

MCP state tools and flat CLI commands share `src/format/lifecycle.rs` Markdown
rendering (delegating `ClaimResp` prompt formatting to
[`render_claim_prompt_markdown`](../../crates/acdd-state/src/context/markdown/mod.rs)) by
default, or structured JSON via `format: "json"` / `--format json`;
see the [task lifecycle Markdown contract](mcp-markdown-contracts.md#task-lifecycle).

Read-only **`StateQuery::Roadmap`** (CLI `acdd roadmap`, backed by `crates/acdd-spec` + optional `SpecRuntimeOverlay`)
aggregates specs across configured `specs:` entries with active runs, dependency
waves, critical-path ordering, scope-overlap markers, and optional per-spec task
drill-down. Formatting lives in `src/format/roadmap.rs`; the query opens
`.acdd/state.sqlite` read-only when present and does not create a missing database.

### One Unified `Run` + `WorkflowDef` Engine

Under [ADR 0003](../adr/0003-unified-profile-graph-and-state-machine.md)
and [ADR 0004](../adr/0004-domain-provider-spi-and-plugin-tools.md),
ACDD runs all workflows through one state machine (`crates/acdd-state`), selected
by `WorkflowDef` `git:` and `save:` policies:

| Mode / Embedded Workflow | Spec / Input | Isolation & `save` | Primary Use Case |
| --- | --- | --- | --- |
| **`base`** | Any spec or `--goal` | `git.isolation: worktree`, `save: commit` | Domain-pure baseline (`gates: []`) for custom overlays |
| **`code`** (default) | `docs/milestones/*.md` or custom spec | `git.isolation: worktree`, `save: commit` | Multi-task milestones with `blueprint_synthesis`, task worktrees, and verified `handoff` |
| **`documentation`** | Any spec or `--goal` | `git.isolation: worktree`, `save: commit` | Compiler-free documentation and `acdd-rule` authoring gated on `docs.links` and `lint.lint` (`[arch, docs]`) |
| **`debloat`** | Any spec or `--goal` | `git.isolation: worktree`, `save: commit` | Parallel audit and cleanup pipeline (`audit.{metrics_hygiene,logic_duplication,security_boundaries,architecture_contracts} -> triage -> plan -> remediate -> lock_rules -> review -> verify_score -> handoff`) gated on `lint.lint`, `code.score` (`min_delta: 0.0`), and `verify_all` |
| **Templates (`audit`, `spec_planning`, `hotfix`)** | Any spec or `--goal` | `in_place` / `worktree` (`skills/acdd/references/acdd-workflow-examples/`) | Copyable overlays for read-only audits, spec synthesis, or localized bugfixes |
| **In-place / `--goal`** | Materialized `.acdd/run/<run_id>/spec.md` + `--scope` | Defaults to `code` (`worktree`) unless `--in-place` (`save: none`) or `--workflow` overlay | Taskless goal sweeps, autonomous QA, and single-branch runs |

---

## 2. How Gates Work

Everything in a `v2` `WorkflowDef` is a **gate** declared under `gates:`. Every
gate uses one primary proof/execution contract:

- **Agent / review / delivery gate** (`agent: <agent_id>`): Claimed via `acdd claim`
  / `acdd_claim` and completed via `acdd submit` / `acdd_submit`. Review gates
  declare `proof: review` (inherited from `base.yaml`'s `proofs.review` catalog
  schema) and non-empty `contours:`; delivery/handoff gates
  declare `save: commit` or `save: handoff` (or `none` in `in_place`).
- **Command gate** (`command: <command_id>`, optionally paired with an `agent:`):
  Executed via `acdd verify` / `acdd_verify` (or headless `acdd run`) against the
  registered command slot and `test_filter`. Passing `command` proofs require
  exit code `0` (plus any attached `checks:` such as `code.seam`).
- **Domain action / check gate** (`call: <domain>.<action>`, `checks: [<domain>.<check>]`):
  Invokes `DomainProvider` capabilities registered in `src/state_bridge/` (such
  as `code.seam` reachability, `lint.lint` architectural/doc lint, and
  `code.signature_scope` in `src/state_bridge/code_domain/`, `docs.links` and
  `docs.specs` in `src/state_bridge/docs_domain/`, or `spec.deltas_applied` in
  `SpecDomainProvider` (`src/state_bridge/spec_domain.rs`)).
  (`docs.invariants` stamps `"enforced": true` / `[ENFORCED]` on invariants backed
  by `acdd-rule`, `.acdd/lint/*.yaml` `rules`, or `.acdd/lint/*.yaml` `settings:` `invariant` entries,
  evaluated over the caller's whole resolved lint configuration.
  `lint.lint` proof freshness follows the live lint digest of `acdd.yaml`, `.acdd/lint/*.yaml`, and
  `allow.yaml`, which is separate from the code-map index identity: a rule, setting, or allow edit makes
  the proof stale without reindexing, while only a zone edit rebuilds the index.)
- **Container gate** (`mode: linear | parallel`, `gates: [...]`): Groups sequential
  or parallel child gates under dotted hierarchical cursors (e.g.,
  `blueprint_synthesis.synthesize` -> `blueprint_synthesis.review`).
- **Swarm container** (`swarm: { over, gates, max_concurrency?, supervisor? }`):
  Expands its child gate sequence across each item resolved by `swarm.over`
  (e.g. `spec.tasks | blueprint.tasks`), scheduled in topological DAG waves
  from `depends_on` / `task_dependencies`.

### Hierarchical gate cursors and `code.seam` checks

Workflow containers expand into `gate_nodes` rows (`container`, `gate`)
addressed by dotted/hierarchical `NodeCursor` identifiers
(`blueprint_synthesis.synthesize`, `tasks[<task_ref>].build`, `verify`, `handoff`).
Pre-task root gates run before `swarm:` task containers unlock; when a pre-task gate
like `blueprint_synthesis.synthesize` submits `proof: blueprint` containing
`tasks.<task_ref>`, `acdd-state` injects strictly that task's slice as Tier 3
(`pre_task_slice`) when claiming that task.

Domain checks wired via `checks: [code.seam]` (implemented in
[`src/state_bridge/code_domain/mod.rs`](../../src/state_bridge/code_domain/mod.rs)) verify
indexed test reachability into admitted production scope (`calls`, `imports`,
`possible_calls`, etc.) and reject out-of-scope public signature callers before
completion.

`code_map_query(operation: "duplicates")` pages duplicate symbol bodies and
repeated normalized AST statement blocks in the indexed graph. At `level: "symbol"`
(default), `duplicates_paged` and MCP `code_map_query(operation: "duplicates")`
default `min_lines` (minimum AST statement count) to **5** when the argument is omitted; the CLI
`acdd query run duplicates --min-lines` flag still defaults to **10** unless set
explicitly. **`exact`** whole-symbol groups hash the callable's normalized AST
statement fingerprint sequence (`StatementFingerprint` extracted in
`crates/acdd-index/src/ast/fingerprints.rs`, skipping pure delimiter/comment trivia,
normalizing local identifiers for Type-2 clones, and collapsing multi-line formatting
within a statement; tests are excluded by default unless the target scope is a test
path). **`similar`** near-clones cluster callables across names with `>= 0.80`
LCS/Jaccard AST statement similarity. **`block`** windows hash each `>= min_lines`
contiguous AST statement slice across symbols/files
or at non-overlapping positions within one function and coalesce overlapping
adjacent window matches into maximal clone spans. Block
groups that only repeat an already-reported whole-symbol **`exact`** or
**`similar`** clone are suppressed. See [mcp-tools.md](mcp-tools.md) and
[cli.md](cli.md) for pagination and scope options.

### Independence, Routing, Conditions, and Persistence

- **Independent Worker Enforcement (`independent_from`)**: Claim and submission
  verify that `worker_id` differs from the accepted worker of each named
  predecessor gate (`TASK_REVIEW_NOT_INDEPENDENT`).
- **Forward & Rejection Routing (`pass`, `fail`)**: Passing advances sequentially
  or to `pass:`. Rejecting (`--action reject`) or failing routes along `fail:`
  (scalar `<gate>` or priority-ordered `{ <kind>: <gate> | { to, reset_context? } }`
  map validated against proof `rejection_kinds`, e.g., `architectural_drift -> rearchitect`
  with `reset_context: true` -> `build` triggering worker context reset) with
  mandatory structured `RejectionFindings`. Agents with `reuse: on_reject`
  instruct the runner/coordinator to return findings to the prior worker on non-reset rejections.
- **Conditional `when:` & Retry Budgets (`max_attempts`)**: Root, container,
  and shard gates support boolean `when:` expressions (`tags`, `spec.*`, `input.*`,
  `<gate_id>.*`, `item.*`, `event.*`, `diff.*`). Explicit
  `max_attempts` (default `3`, `>= 1`) caps failures per gate before escalation;
  `limits.max_review_cycles` (default `3`) caps cumulative rejected build/review
  cycles per task, and `reopen` never resets that count.
- **Save & Candidate Immutability (`save`)**: Claim admission records `claim_tree`
  from the scoped candidate tree (`TreeOid`); `readonly` / `immutable: true` rejects
  candidate drift at submit (`TASK_CANDIDATE_MISMATCH`); `save: commit`
  creates a scoped Git plumbing commit (`Acdd-Claim`) without
  polluting untracked engine paths excluded by `WorkspacePathPolicy`; `save: snapshot`
  on leaf task/shard gates writes confined checkpoint refs under `refs/acdd/snapshots/...`
  (see [task snapshots](tasks.md#task-snapshots)); `save: handoff` integrates mutating worktrees, archives the spec, and prunes active rows.

---

## 3. Embedded Workflows & Repository Overlays

Workflows follow the loading precedence documented in [ACDD workflows](workflows.md)
and [Workspace configuration](configuration.md#declarative-acdd-workflow-and-role-configuration).
Repositories typically rely on the automatic workspace default (`.acdd/workflows/default.yaml`
when present, else built-in `code`) and customize `.acdd/workflows/default.yaml` with `version: 2`,
`inherit: code` (or `base` / `documentation` / `debloat`), `gates_patch:`, and project
command bindings:

```yaml
version: 2
inherit: code
gates_patch: []

commands:
  test: "cargo test --lib {test_filter}"
  build_check: "cargo clippy --all-targets -- -D warnings && cargo test --lib"
  verify_all: "cargo clippy --all-targets --all-features -- -D warnings && cargo test --all-targets"
```

---

## Built-in Default Workflow Walkthrough (`base.yaml`, `code.yaml`, `documentation.yaml`, & `debloat.yaml`)

[`crates/acdd-state/src/workflow/embedded/base.yaml`](../../crates/acdd-state/src/workflow/embedded/base.yaml)
defines the domain-pure baseline (`gates: []`, 7 core `default_tools`,
universal `core.execution`, `core.review`, and `hitl.pro` guidance, and three
core contours `paths`, `claims`, and `administration`). Embedded
[`code.yaml`](../../crates/acdd-state/src/workflow/embedded/code.yaml) (the
built-in code-delivery fallback when `.acdd/workflows/default.yaml` is absent) inherits `base`, adds the three-phase
milestone lifecycle (`commands: build_check` and `verify_all` are marked
`unbound: true`), sets `tags: [default, docs]` (`docs`-tagged tasks skip
`code.seam`), binds the 18 `default_tools`, attaches `code.seam` and `lint.lint` checks and
`paths.*` / `docs.invariants` / `code.*` context lenses, adds `code.principles` and `code.tools`, and
automatically strips disabled `code.*` / `docs.*` tools, checks, and lenses when
`modules.code: false` or `modules.docs: false`. Embedded [`documentation.yaml`](../../crates/acdd-state/src/workflow/embedded/documentation.yaml)
inherits `base` with `modules: { required: [docs, code] }`, providing a
compiler-free lifecycle (`blueprint_synthesis` -> tasks `build`/`review`/`deliver`
-> `verify_docs` -> `polish` -> `integration_review` -> `handoff`) gated by
`docs.links` and `lint.lint` (`[arch, docs]`). Ready-to-copy `audit.yaml`,
`spec_planning.yaml`, and `hotfix.yaml` templates live in
[`skills/acdd/references/acdd-workflow-examples/`](../../skills/acdd/references/acdd-workflow-examples/README.md).

```text
Phase 1: Pre-Task Root Container (`blueprint_synthesis`)
  └─ synthesize (agent: architect, proof: blueprint) ──► review (agent: independent_reviewer, fail -> synthesize)
          │
          ▼  (fans out per-task blueprint slices; unlocks `tasks` swarm wave)
Phase 2: Per-Task Swarm Container (`swarm: { over: spec.tasks }`, executed in topological waves)
  └─ build (agent: builder, command: build_check, proof: command, save: snapshot)
        └─► review (agent: independent_reviewer, proof: review, 6 contours, save: readonly, fail.defect -> build, fail.architectural_drift -> rearchitect)
              └─► deliver (agent: independent_reviewer, need [build, review], save: commit)
        (rearchitect: agent: architect, pass -> build with builder context reset)
          │
          ▼  (all non-cancelled tasks completed)
Phase 3: Post-Task Closure
  └─ run_tests (command: verify_all, proof: command, max_attempts: 3)
       ├─ fail ──► polish (agent: builder, command: verify_all, explicit polish scope, pass -> run_tests)
       └─ pass ──► integration_review (agent: independent_reviewer, independent_from [polish, tasks.build], need [run_tests], save: readonly, fail -> polish)
                     └─ pass ──► handoff (agent: independent_reviewer, need [run_tests, integration_review], save: { handoff: { immutable: true, archive: true, prune: true } })
```

### Agents, Contours, and Guidance Slots in `base.yaml` & `code.yaml`

- **Agents** (`code.yaml`): `architect` (`subagent`, `reuse: on_reject`),
  `builder` (`subagent`, `reuse: on_reject`), `independent_reviewer`
  (`subagent`, `reuse: never`), and `coordinator` (`inline`).
- **Contours**: `paths`, `claims`, and `administration` (in `base.yaml`);
  `architecture` (single-owner reuse, minimal complexity, strict layer
  boundaries, and zero shadow subsystems), `concurrency`, and `project_isolation`
  (in `code.yaml`).
- **Guidance slots**:
  - Universal (`base.yaml`): `core.execution` (admitted scope, proportional
    verification, and `REBUTTAL OVER BLIND REWRITE`), `core.review` (`BURDEN OF
    PROOF` and `acdd_blackboard` deferred routing), and `hitl.pro`.
  - Code & milestone (`code.yaml`): `code.principles`, `code.tools`,
    `milestone.synthesis`, `milestone.blueprint_review`, `milestone.polish`,
    `milestone.review`, `milestone.handoff`, `task.code`, `task.review`, and
    `task.rearchitect` (each gate composes four clean layers: task/stage slot,
    `core.*`, `code.principles` + `code.tools`, and `hitl.pro`).

---

## 4. Headless Execution (`acdd run`)

`acdd run` (`--jobs N`, `--allow-main`, `--dry-run`) drives the active `Run`'s
DAG waves using `crates/acdd-state/src/runner/`:
- Mechanical `command:` / `call:` gates run directly via `verify` + `submit`.
- Agent-assigned gates require an explicit `runner:` template on `agents.<agent>`
  (otherwise failing closed with `WORKFLOW_RUNNER_REQUIRED`).
- Each spawned runner receives a fresh session fingerprint, isolated process
  group, and rendered `ClaimResp` on stdin; exit status `0` without an accepted
  submission fails closed with `RUNNER_NO_SUBMISSION`.
- See [CLI reference](cli.md#headless-run-execution) and
  [State, tasks & lifecycle](tasks.md) for wave execution and recovery details.

---

## 5. Documentation and instructions co-evolution

A task that changes observable behavior, public interfaces, workflows, configuration, or operational assumptions updates matching documentation and agent instructions during its `build` stage (and includes those paths in its initial `scope`). Follow the [shared skill's task guidance](../../skills/acdd/SKILL.md#acdd-workflows-and-task-operations).

## Cleanliness scoring coverage and telemetry log retention

- **`ScoreAxisId::Performance` coverage**: `code_map_analyze(mode: "score")` derives `Performance` coverage from the lint evaluation's active `evaluated_rule_ids` (covering configured rules, indexed Markdown `acdd-rule` definitions, and embedded rules, while excluding disabled or skipped rules). When zero `PERF-*` rules are evaluated, `Performance` reports `coverage: "unavailable"` (`score: 0.0`, `density: 0.0`) and its `0.10` weight is omitted from `overall_score` rather than inflating the score with a vacuous `100.0`.
- **Debug command log retention**: `.acdd/command-log-debug--*.jsonl` logs share the `retain_traces` count cap and `max_retained_trace_mib` byte-size cap (default `128` MiB) with `.acdd/run/*` trace pruning. Historical logs are evicted strictly oldest-first (newest filename/mtime first, never keeping an older file after discarding a newer one) without following symlinks. On active-day writes, appending past the byte cap rotates (truncates) the active file and single entries exceeding the cap are skipped so total debug log size stays bounded.

## Manifest coordinates and import provenance

- **Lockfiles are manifests**: `uv.lock`, `Cargo.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, and (with `lang-go`) `go.sum` register their resolved third-party packages for the manifest scope that contains them. Discovery reads them from every workspace and linked-workspace root through the canonical non-symlink walk, which honors `.gitignore` and skips only the built-in directories (`node_modules`, `.venv`, `target`, `.worktrees`, `.acdd/{run,tmp,extraction-cache}`), never `roots`, `ignore`, or exclude settings; a finding names a scope's manifest, not the lockfile next to it. Workspace members never count as dependencies, including a `uv.lock` workspace member another member depends on, and scoped npm names keep their `@scope/pkg` coordinate. A lockfile of an ancestor scope (a workspace-root `uv.lock` above `app/pyproject.toml`) attests transitive dependencies of its subprojects; a sibling subproject's lockfile never does.
- **PyPI aliases**: a declared Python distribution also registers the module it provides when the names differ (`python-dotenv` -> `dotenv`, `PyYAML` -> `yaml`, `protobuf` -> `google.protobuf`, `psycopg[pool]` -> `psycopg_pool`, and the other mapped distributions); undeclared or mistyped modules stay unresolved.
- **Python import roots**: `pyrightconfig.json` and `[tool.pyright]` register top-level `extraPaths` and `executionEnvironments[].extraPaths` next to `pythonpath`; an execution environment's `extraPaths` apply only to files under its `root`, a file belongs to the first declared environment containing it (environments are never combined), and an environment without a confined string `root` is ignored.
- **`arch.unresolved_import` provenance**: an import is explained only by a closed provenance for its importing file: a manifest or lockfile of the nearest or an ancestor manifest scope, or a module whose complete coordinate below an import root is the imported module or lies inside it. The import roots are the importer's nearest manifest scope (its own directory chain when it has no manifest), its Python import roots, and a linked workspace's source roots, each with its `src/` directory (linked workspaces explain primary-workspace imports even when `linked_workspaces[].lint` is `false`). Classes, types, and same-name nested directories never explain an import, an indexed package `pkg` does not explain a missing `pkg.missing`, and a definition in a sibling subproject never does.
- **Discovery diagnostics**: root-level manifests join `manifest_components` through the scanner's manifest inventory, and a workspace member (`[workspace].members`, `[tool.uv.workspace].members`, `workspaces`) that resolves outside its workspace root, lexically relative to the declaring manifest or through a symlink (including one before a glob such as `link/*`), reports an `out_of_root_subproject` diagnostic naming the manifest and member instead of being dropped; a `../sibling` that stays inside the workspace does not.
- **Templates**: a primary-workspace `{% load name %}` resolves a template tag library exported by a linked workspace when no library of that name exists in its own scope; several matches stay ambiguous.

## Compiled language profiles

`acdd-index` selects tree-sitter language grammars at compile time through Cargo features (with built-in `sql` always enabled):

- **Default build (`default` feature set)**: `lang-html` (`html` for `.html`, `.htm`, `.j2`), `lang-yaml` (`yaml`), `lang-toml` (`toml`), `lang-bash` (`bash` for `.sh`, `.bash`, `.zsh`), `lang-css` (`css` for `.css`), `lang-json` (`json` for `.json`), `lang-python` (`python`), `lang-rust` (`rust`), `lang-typescript` (`typescript`, `javascript`, `tsx`, `jsx`), `lang-vue` (`vue`), `lang-proto` (`proto`), plus built-in `sql`.
- **Optional Tier-2 profiles (`all-languages` or individual `lang-*` features)**: `lang-go` (`go`), `lang-java` (`java`), `lang-csharp` (`csharp`), `lang-kotlin` (`kotlin`), `lang-php` (`php`), `lang-ruby` (`ruby`), `lang-c` (`c`), `lang-cpp` (`cpp`). Build with `--features all-languages` or `--features lang-<id>` to index repositories using those languages.
