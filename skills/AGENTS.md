# Skills & Examples Governance

Read the [root instructions](../AGENTS.md) and load `agent-instructions` before editing any skill, template, or workflow example under `skills/`.

## Boundaries & Domain Agnosticism

- **Keep skills repository- and language-agnostic**: Reusable skills (`SKILL.md`, `references/`, `scripts/`) express generic procedures, tool orchestration, and invariants. Never hardcode domain business logic, single-repo directory trees, proprietary schemas, or single-language commands into a bundled `SKILL.md`.
- **Route local behavior to the consuming repository**:
  - Express repository-specific commands, paths, test lanes, and policies in the target repo's `AGENTS.md`, `.acdd/workflows/default.yaml`, or `.agents/skills/<skill>/ADDON.md`.
  - Never put them inside `~/.agents/skills/<name>/SKILL.md`.
  - Do not shadow a bundled skill with a local `SKILL.md` of the same name.
- **Keep bundled skill trees self-contained on install**: [`./skills/install.sh`](install.sh) syncs each `skills/<name>/` directory into `~/.agents/skills/<name>/`.
  - **Rule**: Resolve every relative Markdown link inside `SKILL.md` or skill references strictly inside that skill's directory.
  - **Exception**: Host-workspace template catalogs explicitly scoped under [`acdd/references/acdd-workflow-examples/`](acdd/references/acdd-workflow-examples/README.md).
- **Keep external prerequisites decoupled**: Document external skills (such as `review-authority` used by `close-review-findings`) in [`skills/README.md`](README.md). Do not copy their definitions into `skills/`.

## Synchronizing Skills and Workflow Examples

1. **Co-evolve on every surface change**: When CLI flags, MCP tools, workflow fields (`deny_unknown_fields`, `inherit`, `save`, `guidance`, `proofs`), or ADR contracts change, update these items in the same change:
   - Affected `skills/<name>/SKILL.md` procedure sections.
   - Canonical templates in [`skills/acdd/references/`](acdd/references/acdd_workflow.yaml.example) (`acdd_workflow.yaml.example`, `workflow-reference.md`, `acdd.yaml.example`, `agents.md.example`, `docs-agents.md.example`, `gitignore.example`, `spec_manifest.md.example`).
   - Workflow templates (`audit.yaml`, `spec_planning.yaml`, `hotfix.yaml`) and `inherit: audit` scenario examples (`{scenario}.workflow.yaml`) under [`skills/acdd/references/acdd-workflow-examples/`](acdd/references/acdd-workflow-examples/README.md).
2. **Keep examples concise and distinct**: Write distinct examples instead of cloning overlapping ones. Keep [`acdd-workflow-examples/`](acdd/references/acdd-workflow-examples/README.md) focused on two groups:
   - Distinct standalone workflows.
   - `inherit: audit` specializations (`security-sast`, `pr-code-review`, `architecture-hygiene`) that use `gates_patch:` and `save.report`.
3. **Preserve present-tense style**: Follow `agent-instructions`. State current rules in affirmative imperatives (`Use`, `Run`, `Keep`, `Verify`) and direct prohibitions (`Do not`). Write zero historical migration notes inside skill instructions.

## Validation & Host Distribution

- Before committing, run `acdd validate <path>` on modified YAML workflow examples and `acdd docs check` on Markdown updates.
- Run `git diff --check` across `skills/`.
- **Host sync guard**: Do not mutate `~/.agents/` automatically during automated `cargo` tests or sandboxed milestone task runs. Run `./skills/install.sh` (or `./skills/install.sh --dry-run` for inspection) only from explicit installer/user-requested sync workflows.
