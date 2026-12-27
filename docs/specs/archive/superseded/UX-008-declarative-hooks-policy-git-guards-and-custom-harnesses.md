---
id: UX-008-declarative-hooks-policy-git-guards-and-custom-harnesses
title: "Declarative hooks.yaml policy, role-scoped git guard rules, and custom harness definitions"
spec: contract
status: cancelled
cancellation_reason: "superseded by STATE-002"
depends_on: []
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/config/
  - crates/acdd-state/src/workflow/
  - src/cli/hooks/
  - tests/acdd/
  - docs/reference/
  - docs/milestones/
  - website/pages/
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-HOOKS-POLICY-SEPARATION: Hook mechanics (shell tokenization, `git -C`/`cd` tracking, path confinement, and built-in harness codecs) remain in Rust (`src/cli/hooks/`), while YAML declares hook type, enabled state, per-rule `block | advisory | allow` overrides, role binding, and custom harness descriptors — zero raw shell regexes in YAML.'
  - 'INV-HOOKS-BUILTIN-COMPAT: Built-in harnesses and existing `acdd.yaml` `hooks:` settings continue to work with zero required `hooks.yaml` file (`<20ms` design budget on built-in `pre-tool` hot path).'
  - 'INV-HOOKS-NO-STOP-HOOK: Hooks remain scoped to `pre_tool` and `post_tool`; no `Stop`-hook nudge loop is introduced.'
acceptance_criteria:
  - 'AC-1: A declarative hook policy file (e.g. `.acdd/workflows/hooks.yaml` or workflow-referenced path) validates through `acdd validate` with `#[serde(deny_unknown_fields)]`, supporting built-in rule ID overrides (`enabled`, `mode: block | advisory | allow`, optional `roles`) and failing closed on unknown rule IDs or malformed harness descriptors.'
  - 'AC-2: `src/cli/hooks/shell.rs` parses `cd` and `git -C` segments into closed typed `git.*` actions (`git.push`, `git.force_push`, `git.reset_hard`, `git.rebase_rewrite`, `git.other_repo`) evaluated against the active hook policy (defaults opt-in / role-bound so manual sessions and `release` roles can override cleanly without rebuilding `acdd`).'
  - 'AC-3: Built-in harness codecs remain compiled in Rust (`protocol.rs`), and custom harness entries declared in YAML (`dest`, `pre`/`post` event names, `container`, `nested`, `tool_key`/`input_key`/`path_key`/`command_key`, matchers) work identically in `acdd hook pre-tool --harness <name>`, `acdd lint --live-edit --harness <name>`, and `acdd init --hooks <name>`.'
  - 'AC-4: When a workflow references a hook policy (or role override), `acdd hook pre-tool` resolves the effective policy from the active claim/role with deterministic precedence (`role override > workflow policy > acdd.yaml hooks: > built-in defaults`).'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# UX-008: Declarative hooks.yaml policy, role-scoped git guard rules, and custom harness definitions

`UX-006` introduced compiled `acdd hook pre-tool` enforcement and `acdd init --hooks` with flat `hooks:` toggles in `acdd.yaml`. Adding role-scoped `git.*` guardrails (inspired by `fox-os`'s `guard.py`) or supporting additional coding harnesses beyond the 5 compiled entries currently requires editing Rust code. Following the same built-in-defaults + YAML-overrides pattern used by `.acdd/lint/`, this milestone separates typed Rust hook mechanics from declarative YAML policy and adds declarative custom harness descriptors.

## Tasks in this milestone

### task: hooks-policy-schema-and-workflow-binding

```yaml
task_ref: hooks-policy-schema-and-workflow-binding
target: "Define declarative hooks.yaml policy schema (per-rule overrides, hook types, custom harness descriptors) with strict validation and optional WorkflowDef attachment"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/config/hooks.rs
  - crates/acdd-state/src/workflow/
  - tests/acdd/hooks_install_cli.rs
invariants:
  - 'INV-HOOKS-BUILTIN-COMPAT: Existing acdd.yaml hooks: configs remain valid when no hooks.yaml policy file is present.'
acceptance_criteria:
  - 'AC-1: `acdd validate` validates `hooks.yaml` and fails closed on unknown fields, unknown rule IDs, or invalid custom harness descriptors.'
  - 'AC-4: Policy resolution applies deterministic precedence (`role override > workflow policy > acdd.yaml hooks: > built-in defaults`).'
status: planned
subtasks:
  - subtask_ref: hooks-yaml-schema
    title: "Add typed hook policy override and custom harness config types with deny_unknown_fields"
  - subtask_ref: workflow-hooks-binding
    title: "Attach optional hooks policy reference and per-role overrides to WorkflowDef and acdd validate"
```

### task: git-guard-actions-in-shell-hook

```yaml
task_ref: git-guard-actions-in-shell-hook
target: "Parse git subcommands across cd and git -C segments in src/cli/hooks/shell.rs into closed typed git.* rule actions evaluated against the effective policy"
contract_revision: 1
depends_on:
  - hooks-policy-schema-and-workflow-binding
tags:
  - default
scope:
  - src/cli/hooks/shell.rs
  - src/cli/hooks/decision.rs
  - src/cli/hooks/mod.rs
  - tests/acdd/live_edit_cli_and_context.rs
invariants:
  - 'INV-HOOKS-POLICY-SEPARATION: Git command parsing lives in Rust with zero raw shell regexes in YAML.'
  - 'INV-HOOKS-NO-STOP-HOOK: Scope is strictly pre_tool and post_tool; no Stop hook is added.'
acceptance_criteria:
  - 'AC-2: `git.push`, `git.force_push`, `git.reset_hard`, `git.rebase_rewrite`, and `git.other_repo` are detected across chained `cd`/`git -C` commands and enforced according to `block | advisory | allow` policy overrides.'
status: planned
subtasks:
  - subtask_ref: typed-git-action-classifier
    title: "Extend shell tokenizer with cd/git -C tracking and closed git.* action classification"
  - subtask_ref: policy-verdict-wiring
    title: "Evaluate effective role/workflow policy on git.* actions with table-driven matrix tests"
```

### task: custom-harness-descriptors-and-docs

```yaml
task_ref: custom-harness-descriptors-and-docs
target: "Load YAML-declared custom harness descriptors alongside compiled HARNESSES across pre-tool, live-edit, and init --hooks, and update docs and website"
contract_revision: 1
depends_on:
  - hooks-policy-schema-and-workflow-binding
tags:
  - default
scope:
  - src/cli/hooks/protocol.rs
  - src/cli/hooks/install.rs
  - src/cli/hooks/mod.rs
  - tests/acdd/hooks_install_cli.rs
  - docs/reference/configuration.md
  - docs/reference/cli.md
  - docs/reference/workflows.md
  - website/pages/
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-HOOKS-BUILTIN-COMPAT: Compiled built-in harnesses stay zero-I/O on the default fast path.'
acceptance_criteria:
  - 'AC-3: Custom harnesses declared in YAML work across `acdd hook pre-tool --harness <name>`, `acdd lint --live-edit --harness <name>`, and `acdd init --hooks <name>` with fail-closed validation on duplicate or incomplete names.'
status: planned
subtasks:
  - subtask_ref: custom-harness-codec-loader
    title: "Merge YAML custom harness descriptors onto the shared HARNESSES table for decode, output, and install"
  - subtask_ref: hooks-docs-and-website
    title: "Document hooks.yaml schema, git.* rule IDs, and custom harness definitions across docs and website"
```
