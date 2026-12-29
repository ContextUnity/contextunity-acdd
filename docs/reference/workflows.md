---
title: "ACDD Workflows Reference"
doc_type: api
---

# ACDD Workflows Reference

An **ACDD `WorkflowDef` (`version: 2`)** is a single declarative YAML graph that
governs a run: its Git isolation & integration policy (`git:`), persistence mode
(`save:`), tags (`tags:`), roles, commands, domain hooks (`call`, `checks`,
`context`, `tools_add`, `tools_remove`), proofs, guidance slots, review contours,
and ordered verification gates with `pass` / `fail` routing edges.

Workflows use strict schema validation (`deny_unknown_fields`). Legacy or
non-`version: 2` workflows (or those using removed `loop:`, `*_proof` wrappers,
`proof: contract` / `seam_test` / `delivery`, `expected_failure`,
`git.commit_mode`, `git.integrate`, `git_commit_notes`, regex `output:`
scrapers, top-level `specs:` / `roadmap:` keys that belong in `acdd.yaml`, or
legacy `docs.instructions` / `docs.adrs` context lenses — which emit migration
hints to `paths.instructions` / `paths.adrs`) fail closed with
`ACDD_WORKFLOW_SCHEMA_INVALID`.

> [!NOTE]
> Contract and command passes require claim-bound execution observations via
> `acdd verify` / `acdd_verify`. Seam/domain checks (`checks: [code.seam]`) and
> domain actions (`call: <domain>.<action>`) execute through `DomainProvider`
> adapters in `src/state_bridge/`. Headless automated execution is described in
> [CLI commands](cli.md#headless-run-execution).

---

## Workflow Loading Precedence & Embedded Baselines

ACDD resolves the active workflow reference (`--workflow`, `ACDD_WORKFLOW`, spec
`workflow:`, `specs.<name>.workflow`, or the workspace default) as follows:

1. **Built-in embedded baselines** (4 core embedded workflows):
   - `base` ([`base.yaml`](../../crates/acdd-state/src/workflow/embedded/base.yaml)):
     domain-pure worktree-isolated baseline (`gates: []`) with `save: commit`,
     `git.isolation: worktree`, 7 core MCP tools (`acdd_read`, `acdd_guide`,
     `acdd_state`, `acdd_claim`, `acdd_verify`, `acdd_submit`, `acdd_blackboard`),
     universal guidance slots (`core.execution`, `core.review`, `hitl.pro`), and
     three domain-pure review contours (`paths`, `claims`, `administration`).
   - `code` ([`code.yaml`](../../crates/acdd-state/src/workflow/embedded/code.yaml)):
     built-in code-delivery baseline inheriting `base`, adding the milestone
     lifecycle (`blueprint_synthesis` -> `tasks:` -> `reconcile` -> `run_tests` ->
     `polish` -> `integration_review` -> `handoff`), `limits.max_review_cycles: 5`,
     `protected_paths: [".acdd/workflows/**", ".acdd/lint/**"]`, `minor_defect ->
     quick_fix -> deliver` bounded by `code.diff_bounds`, `on_exhausted:
     rearchitect`, `tags: [default, docs]` so `docs`-tagged tasks skip `code.seam`,
     all 17 `default_tools` (including `code_map_lint`), additional contours
     (`architecture`, `concurrency`, `project_isolation`), 4-layer clean guidance
     (`milestone.*` / `task.*`, `core.*`, `code.principles`, `code.tools`,
     `hitl.pro`), `code.seam` + `lint.lint` checks, `paths.*` / `docs.invariants`
     / `code.*` context lenses, and automatic stripping of disabled `code.*` /
     `docs.*` hooks when `modules.code: false` or `modules.docs: false`.
   - `documentation` ([`documentation.yaml`](../../crates/acdd-state/src/workflow/embedded/documentation.yaml)):
     compiler-free living-documentation and invariant authoring pipeline
     inheriting `base` with `modules: { required: [docs, code] }`,
     `tags: [default, docs]`, roles (`architect`, `builder`,
     `independent_reviewer`), `blueprint_synthesis` -> per-task
     `build -> review -> deliver` -> `verify_docs -> polish -> integration_review -> handoff`,
     enforcing `docs.links` and `lint.lint` (`with: { categories: [arch, docs] }`)
     without code-compilation commands.
   - `debloat` ([`debloat.yaml`](../../crates/acdd-state/src/workflow/embedded/debloat.yaml)):
     parallel audit and rule lock-in pipeline inheriting `base` with
     `modules: { required: [code, docs] }`, `tags: [default, docs]`, roles
     (`auditor`, `architect`, `builder`, `independent_reviewer`), and gates
     `audit` (`mode: parallel`: `metrics_hygiene`, `logic_duplication`,
     `security_boundaries`, `architecture_contracts`) -> `triage` (fresh
     `independent_reviewer`, `independent_from` all four `audit.*` children)
     -> `plan -> remediate -> lock_rules -> review -> verify_score -> handoff`.
     `lock_rules` verifies installed/tightened `.acdd/lint/` rules via
     `lint.lint` (`[arch, syntax, docs, duplicates, dead_tails, cycles]`),
     `verify_score` enforces `code.score` (`min_delta: 0.0` against the run's
     `target_base_commit`, carried into the handoff receipt via
     `need_proofs.verify_score.check_results`) alongside unbound `verify_all`,
     and `handoff` requires an independent reviewer distinct from `remediate`
     and `lock_rules`.
   - Auxiliary workflows (`audit.yaml`, `spec_planning.yaml`, `hotfix.yaml`, plus `inherit: audit` overlays) ship as ready-to-copy templates under [`skills/acdd/references/acdd-workflow-examples/`](../../skills/acdd/references/acdd-workflow-examples/README.md).
2. **Automatic workspace default**: When no explicit workflow is specified (`--workflow`,
   `ACDD_WORKFLOW`, spec `workflow:`, or `specs.<name>.workflow`), ACDD uses
   `.acdd/workflows/default.yaml` automatically if present in the workspace root, and
   otherwise falls back to embedded `code` (with disabled domain hooks stripped).
   (`in_place` is selected as an execution mode via `--in-place` or
   `git.isolation: in_place` inside a workflow, not as a separate workflow name.)
3. **Explicit repository paths & `workflows_dirs`**: Any relative path confined to
   the workspace (optionally pinned with `:<sha256_prefix>`, min 7 lowercase hex
   chars) or named workflow discovered in `acdd.yaml` `workflows_dirs`
   (default `[".acdd/workflows"]`).

> [!NOTE]
> Linked workspaces (`linked_workspaces`) do not override the parent ACDD
> workflow. Only the active workspace root governs workflow resolution.

---

## Top-Level `WorkflowDef` Schema (`version: 2`)

Every `v2` workflow requires `version: 2` and supports these top-level fields:

```yaml
version: 2
inherit: code                  # Optional: base | code | documentation | debloat | none | <rel-path>[:<sha256_prefix>]
git:
  isolation: worktree          # worktree | in_place
  worktrees: manual            # manual | managed
save: commit                   # Default save policy (none | readonly | snapshot | commit | handoff)
goal_scope: explicit           # explicit | spec_planning: `start --goal` without `--scope` derives docs/spec/workflow roots
tags: [default, docs]
paths: {}                      # Named non-spec path globs (e.g. instructions, adrs, docs) exposed as paths.<name>
protected_paths: []
default_tools: [acdd_read, acdd_guide, acdd_state, acdd_claim, acdd_verify, acdd_submit, acdd_blackboard]
modules: {}                    # Optional SubsystemRegistryPatch
limits: {}                     # Optional ResourceLimitsPatch
agents: {}                     # AgentDef / AgentPatch map (includes built-in coordinator)
commands: {}                   # CommandDef map (String | Script | Detailed | ByPattern | Unbound)
scope_args_by_pattern: {}      # Optional path-pattern to {scope_target} CLI arguments map
proofs: {}                     # Reusable ProofCatalogDef JSON Schema registry
guidance: {}                   # Keyed GuidanceEntry slots (string or { description, criteria })
contours: {}                   # Keyed ContourDef review lenses ({ description, criteria })
gate_templates: {}             # Reusable GateTemplate subgraphs expanded via `use:`
gates: []                      # Replace parent gates (mutually exclusive with gates_patch)
gates_patch: []                # Patch inherited gates by id/cursor/after/before/null (requires inherit != none)
```

---

## Inheritance (`inherit:`) and `gates:` vs `gates_patch:`

- `inherit: none` (or omitted): Compiles a standalone workflow from scratch with no
  inherited agents, commands, proofs, guidance, contours, or gates.
- `inherit: base | code | documentation | debloat | <path>[:<sha256_prefix>]`:
  - `paths`, `agents`, `commands`, `scope_args_by_pattern`, `proofs`, `guidance`,
    `contours`, `gate_templates`, `limits`, and `modules` merge field-wise / by key
    (supporting `PatchField` null-clearing on nullable fields; `base.yaml`
    provides default `paths` entries for `docs`, `adrs`, and `instructions`).
  - `tags` and `protected_paths` extend or patch inherited sets. When inheriting
    `code`, retain `docs` in `tags:` if `when: "!docs"` gates are used downstream.
  - **`gates:` (replace)**: Replaces the parent's `gates:` list completely when
    declared. When neither `gates:` nor `gates_patch:` is set, inherited gates
    are kept as-is.
  - **`gates_patch:` (patch)**: Mutually exclusive with `gates:` and requires an
    inherited parent (`inherit:` cannot be omitted or `none`). Patches individual
    inherited gates without rewriting the graph:
    - Update a gate by `id` (e.g. `id: polish`) or dotted cursor
      (`id: tasks.build`, `id: blueprint_synthesis.synthesize`).
    - Delete an inherited gate with `- <gate_id>: null`.
    - Insert a new gate at an explicit position with `after: <selector>` or
      `before: <selector>`.

---

## `git:`, `save:`, and `save.report` Policy

- **`git:`**:
  - `isolation`: `worktree` (separate git worktree per task/run) or `in_place`
    (active worktree, single-writer). Passing `--in-place` (or setting
    `git.isolation: in_place` in a workflow) runs directly in the active checkout;
    passing `--in-place` sets `isolation: in_place`, `worktrees: manual`,
    `save: none`, and neutralizes `save: commit` to `none` while
    preserving `immutable: true` checks. Passing `--worktree` overrides workflow
    `in_place` defaults to `isolation: worktree` and `worktrees: managed`.
  - `worktrees`: `manual` or `managed` (engine creates/removes `.worktrees/*` automatically).
- **`save:`**: Mutually exclusive persistence variants controlling working-tree commits, report materialization, and SQLite persistence per gate (also settable at workflow root as scalar `save: none | readonly | snapshot | commit`):
  - `none`: Lock-free execution under SQLite `BEGIN IMMEDIATE` CAS (`claim_revision` + `node_version`) with zero `repo.lock` or Git tree snapshot; supports optional `{ report? }`.
  - `readonly`: Immutable tree check at submit (`TASK_CANDIDATE_MISMATCH` on drift) with no commit; supports optional `{ report? }`.
  - `snapshot`: Writes `refs/acdd/snapshots/<run_id>/<task_ref>/r<claim_revision>` without moving `HEAD` (allowed only on leaf task/shard gates; checkpoint refs auto-clear on deliver, run `clear`, or `handoff`).
  - `commit`: Creates an atomic Git plumbing commit with `Acdd-Claim` on submit (supports `{ immutable?, report? }`) and records a terminal receipt for its container.
  - `handoff`: Terminal or mid-workflow handoff variant (`handoff: { archive, prune, commit_scope, immutable, allowed_scope?, scope_mode?: lazy|strict|off, repack?: none|linear|by_task|last|squash, report? }`) that integrates mutating worktrees, stamps `Acdd-Integrated` trailers, absorbs pre-handoff `polish` under `scope_mode: lazy`, supports fail-closed worktree-only Git repacking (`repack: by_task` folds untagged commits into the neighbouring task group and collapses untagged commits after the last task commit into one trailing polish commit), archives the completed spec, and prunes active SQLite rows into `run_tombstones`. When `immutable: true` and `allowed_scope` is non-empty, `Membrane` admits drift confined to those validated globs; pre-commit failures roll back only `allowed_scope` paths to `claim_tree` without reverting an already-landed claim commit.
  - `report`: Optional normalized workspace-relative template path strictly confined under `.acdd/reports/*.{md,json}` and materialized
    atomically (`checked_child` + `atomic_write`) on `--action pass`, returning
    the expanded path in `SubmitResp.report_path`:
    - Supported template variables: `{run_id}`, `{run_name}`, `{gate_id}`, `{spec_id}` (`"goal"` for ephemeral `--goal` runs). Paths outside `.acdd/reports/*.{md,json}`, paths with `..`, leading `/`, `\`, or unknown `{...}` placeholders fail workflow validation fail-closed.
    - Format: `.json` writes structured pretty JSON (`schema_version: 1`, run/spec/gate metadata, `summary`, submitted `proof`, `predecessor_proofs`, `receipt`, `verified_invariants`, `blackboard`); `.md` renders GitHub-Flavored Markdown with metadata, summary, proof payload, predecessor stage proofs, and blackboard highlights.
    - Destination: `.acdd/reports/` writes under the primary workspace `.acdd/` directory (gitignored by default via `.acdd/reports/`).

---

## Commands and `test_filter`

Each entry in `commands:` is one of:
- **`unbound: true`**: Declared placeholder slot that must be bound by a child
  overlay before any gate referencing it can pass validation (`COMMAND_UNBOUND`).
- **Simple string**: Shell command string.
- **`Script` / `Detailed`**: `{ command, description?, timeout_seconds?, test_filter?, scope_args_by_pattern? }`.
- **`Pattern` (`by_pattern`)**: `{ by_pattern: { "<glob>": ... }, description?, timeout_seconds?, test_filter?, scope_args_by_pattern? }`
  mapping changed/admitted scope globs to language commands via the canonical
  brace-aware glob matcher in `acdd_core::path_policy` (most specific glob wins).
  Top-level `scope_args_by_pattern` propagates as fallback arguments into resolved
  commands (non-placeholder entries match both concrete file globs and
  directory-style scopes such as `dir/`, `dir/**`, or extensionless directory
  paths; `{file_stem}` and `{path}` placeholders expand against concrete
  admitted file paths).

**`test_filter` & `--test`**:
- `test_filter: false` (default on unbound/generic commands if omitted) rejects
  `acdd verify --test <target>` (`COMMAND_TEST_FILTER_UNSUPPORTED`).
- `test_filter: true` appends/substitutes `{test}` using single-argument command
  appending, or `test_filter: "-- {test}"` formats the filter explicitly.
- Chained commands (`&&`, `||`, `;`, `|`) require `{test_filter}` explicitly in
  the command string whenever `test_filter` is enabled
  (`COMMAND_TEST_FILTER_PLACEHOLDER_REQUIRED`).

`limits.diagnostic_inline_bytes` defaults to `4096`; raw trace logs live under
`<primary_worktree>/.acdd/run/<run_id>/traces.jsonl`.

---

## Gates, Conditional `when:`, `pass:` / `fail:` Routing, and `DomainProvider`

### Gate Fields, Execution Modes, & Routing (`mode`, `swarm`, `when`, `pass`, `fail`, `need`, `independent_from`)
- `agent`: Agent ID from `agents:` (`architect`, `builder`, `independent_reviewer`, `coordinator`, etc.).
- `mode`: Container execution mode (`linear` default sequential, or `parallel` opening admitted `gates[]` simultaneously up to `max_concurrency` and joining at one consolidated rejection barrier).
- `retry`: Parallel container retry policy (`all` default, or `failed_only`). Valid only on `mode: parallel` containers with child gates or `swarm`. Under `retry: failed_only`, `Prism` resets only failed child branches at the barrier (plus the resolved `fail:` target if it is a child of the same container) and preserves `Completed` siblings and precompleted `when: false` skipped nodes (`Completed` with `claim_revision == 0` and no `accepted_tree`); under `retry: all`, all non-skipped branches reset while precompleted skipped nodes remain untouched.
- `swarm`: Dynamic sharding executor (`swarm: { over, gates, max_concurrency?, supervisor? }`). `swarm.over` evaluates left-to-right across `spec.<field>`, `input.<field>`, `<gate_id>.<field>`, pipe fallback chains (`spec.tasks | blueprint.tasks`), YAML lists, `{ count: N }`, or `{ items, args }` to the first non-empty collection and binds typed payloads into `ClaimResp.inputs`. Optional lazy `swarm.supervisor: { agent, wake_on, interval_seconds?, max_interventions? }` stays at `0` tokens while shards progress cleanly and closes automatically on `settled`. Whenever `swarm.supervisor` posts a `Wake` message on `blackboard` (`@agent:supervisor`, e.g., `escalated`/`stuck`/`stalled`/`reject`/`failed`), the coordinator MUST manually launch the configured `swarm.supervisor.agent` model/agent to inspect and unblock the stalled/escalated work (until `acdd up` automates it) rather than leaving the wake unread.
- `coordinator`: Optional agent bound to the container (`thread_id = <container_cursor>`) and `@coordinator` mentions.
- `with`: Parameters passed strictly to `call:`/`check:` domain providers.
- `pass`: Explicit sibling gate ID on success (defaults to next sibling gate if omitted).
- `fail`: Declarative rejection/failure routing — either a scalar target sibling gate ID (`fail: build`, routing any rejection kind without context reset) or a non-empty priority-ordered route map `{ <kind>: <gate> | { to: <gate>, reset_context?: bool } }` whose keys must be declared in the gate's (or `mode: parallel` children's) proof `rejection_kinds` (`base.yaml` declares `proofs.review` with `[defect, minor_defect, architectural_drift]`, while `proofs.<name>.rejection_kinds` or `proof: { scheme, rejection_kinds }` declares custom kinds). In `mode: parallel` barriers, the first matching route in YAML declaration order wins deterministically; routes with `reset_context: true` clear cached worker context (`ClaimResp.context_reset_required = true`) and rotate `ACDD_AGENT_SESSION_ID` / reset `last_session_id` on the resumed gate. Legacy `fail_drift:` is rejected fail-closed.
- `on_exhausted`: Optional sibling recovery gate ID (for example, `on_exhausted: rearchitect`) activated when a gate hits `max_attempts` while below `limits.max_review_cycles` and the target gate still has remaining attempts. Routes with `reset_context: true` and resets the exhausted gate's `attempt` counter to `0`.
- `allow_protected_paths`: Optional list of protected path globs (subset of static `gate.scope`) that the declaring gate is allowed to write despite workflow-level `protected_paths` (for example, `[".acdd/lint/**"]` on `reconcile`). `auto:lazy_scope`, `extend_scope`, and `extended_scope` never bypass `protected_paths`.
- `when`: Pure boolean expression (`!`, `&`, `+`, `|`, parentheses) over `tags`, `spec.*`, `input.*`, `<gate_id>.*`, `item.*`, `event.*`, and `diff.*`, parsed and evaluated solely by `acdd_state::workflow::when::WhenExpr` and allowed on root, container, and shard gates. All referenced tags must appear in workflow `tags:` (or `"default"`).
- `max_attempts`: Failure/rejection budget before escalation (default `3`, `>= 1`).
  `acdd reopen` resets this per-gate counter; the task-wide cumulative limit is
  `limits.max_review_cycles`.
- `limits.max_review_cycles`: Cumulative rejected build/review cycles per task
  (default `3`, `>= 1`; `5` in embedded `code.yaml` so `on_exhausted: rearchitect`
  is reachable after `max_attempts: 3`). The count comes from persisted rejection
  findings on the task's gates, so `reopen`, `sync`, and `rearchitect` never reset
  it. The rejection that reaches the limit escalates the rejecting gate. An
  operator `acdd reopen` releases one more claim, and the next rejection escalates
  again.
- `independent_from`: Requires a `worker_id` distinct from the accepted worker of named predecessor gates (`TASK_REVIEW_NOT_INDEPENDENT`).
- `need`: Predecessor gate selectors whose accepted candidate `TreeOid` must match at submit. Supports direct selectors (`- review`) and disjunctive `{ any_of: [review, quick_fix] }` groups that pass iff at least one `Completed` member matches the live `TreeOid`.

### Predecessor Gate Proof Propagation (`predecessor_proofs`)
When sequential gates in the same container (e.g., `recon -> analyze -> triage` in
`audit`) emit typed `ArtifactKind::Proof` payloads (`proof: <schema>`, e.g. `proof: review`),
`GateContextAssembler` automatically injects completed predecessor sibling proofs into
downstream `ClaimResp.pre_task_slice["predecessor_proofs"]` keyed by `gate_id`
(ordered by `seq_order`, subject to Tier 3 response budgeting).

### Pure Gate Optics (`Lens`, `Membrane`, `Resonator`, `Prism`)
`acdd-state` enforces gate invariants through four pure modules under
[`crates/acdd-state/src/machine/gate/`](../../crates/acdd-state/src/machine/gate/mod.rs):
- **`Lens`** (`lens.rs`): Deterministic 6-tier `ClaimResp` budgeting, byte ceilings, and agent-reuse evaluation.
- **`Membrane`** (`membrane.rs`): Worktree binding, scope contention, `extend_scope`, `protected_paths`, spec `owners`, `handoff.allowed_scope`, and `ScopeBarrierPolicy`.
- **`Resonator`** (`resonator.rs`): Target-node freshness, verification trace matching, `need:` tree checks, and proof `max_net_loc` validation.
- **`Prism`** (`prism.rs`): Unified `AttemptLedger`, exhaustion routing, cumulative review-cycle accounting, and `retry: failed_only` shard selection.

### Proofs (`proof:`)
Built-in execution [`ProofKind`](../../crates/acdd-state/src/workflow/schema/commands_proofs.rs) values are strictly:
- `none`: Default when omitted.
- `command`: Passing command verification (`exit_code == 0`, plus any attached `checks:` such as `code.seam`).
- `call`: Domain provider action (`call: <domain>.<action>` with optional `with:`).

Structured review and approval verdicts are expressed declaratively via named catalog proofs (`proof: <id>` referencing `proofs.<id>`) or inline JSON Schemas (`proof: { scheme: ..., rejection_kinds?: [...] }`), validated against `custom_evidence` / `--evidence`:
- `proofs.review` (defined in `base.yaml` and inherited by `code`, `documentation`, and `default.yaml`, admitting `rejection_kinds: [defect, architectural_drift]`): requires `decision: "pass"`, non-empty `summary`, optional `notes`, and `contours` keyed 1:1 to the gate's `contours:` (`{ applicable: bool, evidence: string }`). Workflows with `inherit: none` must declare `proofs.review` explicitly to use `proof: review`.
- Any catalog or inline proof schema declaring `contours` enforces `agent`, non-empty `contours:` without `command:` at `acdd validate` time and 1:1 `gate.contours` key matching on `submit`.
- In the embedded `code` workflow, `proofs.blueprint` requires top-level `rejected_alternatives` (`minItems: 1`, each with `option`, `steelman_strength`, `killer_evidence`, `revisit_when`) plus non-empty `consumers`, `edge_cases`, and `reference_patterns` on every task slice alongside `layer`, `summary`, `exported_interfaces`, `negative_boundaries`, `incoming_seams`, and `outgoing_seams`, and `blueprint_synthesis.review` uses `proofs.blueprint_review` requiring `decision`, `summary`, `contours` (`claims`, `architecture`, `project_isolation`, `administration`), `spec_audit: { verdict: pass }`, and `steelman_audit: { verdict: pass }`.

### `DomainProvider` Extensions (`call`, `checks`, `context`, `tools_add`, `tools_remove`)
Domain-agnostic `acdd-state` delegates domain behavior via `DomainProvider` (`crates/acdd-core/src/ports/domain.rs`; see the [domain extensions guide](../architecture/domain-extensions.md)):
- **`call: <domain>.<action>`** (`with: { ... }`): Executes a registered domain action (with `lookup_action_result` recovery for mutating actions).
- **`checks: [<domain>.<check>]`** (or `{ check, with? }`): Automated domain verifiers executed during `acdd verify` / `acdd_verify` (e.g., `code.seam`, `code.diff_bounds` with `{ against_gate, max_changed_lines, allow_new_files? }`, `lint.lint` supporting `with: { categories: [arch, syntax, docs, duplicates, dead_tails, cycles] }` and failing when `summary.errors > 0`, `code.signature_scope`, `docs.links`, `docs.specs`, `spec.deltas_applied`); `acdd submit` / `acdd_submit` re-validates live freshness against the recorded trace digest without re-running checks.
- **`context: [<ref> | { context: <ref>, with?: { ... } }]`**: Explicit domain context lenses assembled into `ClaimResp` Tier 6, symmetric with `checks:`. Providers declare typed `ContextCapability` entries (`name`, `scope_mode: admitted | node_only`, `default_paths_key`, `input_schema`) and `supports_collection_context: bool` in `DomainCapabilities` (see the complete table below).
- **`tools` / `tools_add` / `tools_remove`**: Per-gate MCP tool allowlists layered over `default_tools` (including built-in tools and `<domain>_<name>` plugin tools).

### Context Lenses (`specs.*`, `paths.*`, `docs.*`, `code.*`) & 5-Tier Diff-Aware Ranking

Every gate declares its exact context lenses in `context:` (either as a string shorthand or `{ context: <ref>, with: { ... } }`; `WorkflowDef.paths:` binds non-spec workspace directories/globs, while `acdd.yaml` `specs:` binds Spec collections):

| Lens | Owner / Source | What It Injects into `ClaimResp.context_lenses` |
|---|---|---|
| `specs.<name\|base>` | `acdd.yaml` `specs.<name>` or built-in base (`DocsDomainProvider`) | Specs and schema-rendered items from the matching Spec collection(s) (e.g. `specs.memories`, `specs.plans`, or base-agnostic `specs.memory`), ranked via the 5-tier diff-aware policy below and packed into the Tier 6 byte budget. |
| `paths.<name>` | `WorkflowDef.paths.<name>` (`DocsDomainProvider`) | Non-spec workspace files/directories declared in the workflow `paths:` map (e.g. `paths.instructions`, `paths.adrs`), ranked via the 5-tier diff-aware policy below. |
| `docs.invariants` | `DocsDomainProvider` | Non-archive `INV-*` invariants governing symbols or paths in `admitted_scope`, marking lint-backed rules with `[ENFORCED]`. |
| `docs.workspace_config` | `DocsDomainProvider` | Summary of active workspace config: `specs`, `docs_roots`, `workflows_dirs`, `available_workflows`, `architecture_zones`, `limits.max_metadata_bytes`, and `modules`. |
| `code.symbols` | `CodeDomainProvider` | Indexed production symbols inside `admitted_scope` plus repo-wide RRF/FTS5 orientation hits (`discovery: repo_rrf`, prioritizing blueprint `cited_symbols`/`canonical_owners`/`exported_interfaces` and `target`, with cold-worktree root-index fallback and bounded indexed signatures). |
| `code.tests` | `CodeDomainProvider` | Deduplicated covering test paths for `admitted_scope` symbols (capped at top 8). |
| `code.external_callers` | `CodeDomainProvider` | Inbound callers and SQL table consumers outside `admitted_scope` (capped at top 5 plus overflow count). |
| `lint.edit_pulse` | `LintDomainProvider` | Opt-in read-only post-edit overlay over active diff/scoped paths (`evaluate_edit_pulse` + `specs.memories` owner overlap); omitted cleanly with zero tokens when clean (activate by declaring `lint.edit_pulse` in a workflow gate `context:` list). |
| `code.review_signals` | `CodeDomainProvider` | Bounded review-gate signals (`round_deltas`, `modified_existing_tests`, `foreign_scope_writes`, with `*_omitted` overflow counts) derived from `DomainContextReq` graph metadata (`baseline_ref`, `candidate_tree`, `rejected_claim_trees`, `reserved_task_scopes`); omitted cleanly when undeclared, non-Git, or lacking a baseline/candidate tree. |

**5-Tier Diff-Aware Relevance Ranking** ([ADR 0006](../adr/0006-budgeted-gate-context-and-dual-surface-parity.md), [ADR 0014](../adr/0014-declarative-spec-schemas-and-items.md), [ADR 0015](../adr/0015-retrospective-memory-and-diff-aware-context.md)):
`specs.<name|base>` and `paths.<name>` lenses rank candidate items/documents deterministically before bounded 0-1 knapsack / `max_bytes` packing (`pack_knapsack_indices`):
1. **Direct ID/title citation** in the current task `target` or owning Spec body (highest priority).
2. **Active `git diff` match** (when the worktree has uncommitted changes): hunk-exact `changed_symbols` / `doc_section` edges (when `modules.code: true` and `code-map.sqlite` exists) > file-diff `scope` / `owners` overlap > file-diff `code_map` edges.
3. **Explicit `admitted_scope` overlap** (`scopes_overlap` between item `scope` / spec `owners` and task `admitted_scope`).
4. **Indexed `code-map.sqlite` doc edges** (`documents`, `references_doc`, `cites_doc`, `governs`, `governed_by` linking the document to any path or symbol in `admitted_scope`).
5. **Global fallback rules** (`scope: ["**"]` or unlinked repo-wide documents — lowest priority, dropped first under budget pressure).

> - INV-DOMAIN-AGNOSTIC-CONTEXT-LENSES: `acdd-state` core context assembly and `DomainContextReq` remain domain-agnostic, deriving context lenses without hardcoding code, test, or review-signal symbols.

### Repository Memory, `memory_synthesis`, and Retrospective Pipeline

- **Embedded `memory_synthesis` template**: Built-in `code.yaml` and `documentation.yaml` ship an opt-in `gate_templates.memory_synthesis` single-role gate template (`use: memory_synthesis`, `scope: [specs.memory]`) that synthesizes durable lessons from run blackboard notes/findings/decisions into `spec: memory` documents across any collection using the `memory` base. Downstream gates receive relevant memory rules automatically via `context: [specs.memories]` (or `specs.memory`) ranked by the 5-tier diff-aware policy above.
- **Declarative retrospective pipeline (`retrospective.yaml` + `memory_optimize.yaml`)**: Repositories can capture structured per-run retrospectives without engine hardcoding by declaring `.acdd/specs/retrospective.yaml` (bound via `specs.retrospectives` at `docs/memories/.retro`, gitignored) and running the standalone `memory_optimize` workflow (`skills/acdd/references/acdd-workflow-examples/memory_optimize.yaml`). `memory_optimize` consolidates unprocessed `docs/memories/.retro/<workflow>/<spec_or_run>.md` files into flat Git-tracked `docs/memories/<domain>.md` (plus `docs/memories/instructions-and-skills.md` and `docs/memories/archive/` for retired rules) and moves processed retrospectives to `.retro/<workflow>/.processed/`.

---

## Reference Examples

- See the starter overlay template in [`acdd_workflow.yaml.example`](acdd_workflow.yaml.example) (symlink into `skills/acdd/references/`) and the complete field guide in [`skills/acdd/references/workflow-reference.md`](../../skills/acdd/references/workflow-reference.md).
- Embedded core workflows: [`base.yaml`](../../crates/acdd-state/src/workflow/embedded/base.yaml), [`code.yaml`](../../crates/acdd-state/src/workflow/embedded/code.yaml), [`documentation.yaml`](../../crates/acdd-state/src/workflow/embedded/documentation.yaml), and [`debloat.yaml`](../../crates/acdd-state/src/workflow/embedded/debloat.yaml). Auxiliary workflow templates (`audit.yaml`, `spec_planning.yaml`, `hotfix.yaml`, `memory_optimize.yaml`) live in [`skills/acdd/references/acdd-workflow-examples/`](../../skills/acdd/references/acdd-workflow-examples/README.md).
- See [Workspace configuration](configuration.md#declarative-acdd-workflow-and-role-configuration) for loading precedence and `acdd.yaml` adapter settings.
