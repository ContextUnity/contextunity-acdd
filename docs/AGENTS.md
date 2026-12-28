---
title: "Documentation governance"
doc_type: guide
---

# Documentation governance

## Authority and style

- Read the [root instructions](../AGENTS.md) and relevant owner instructions.
- Follow the [STE-inspired writing guide](../skills/acdd/references/ste-writing.md) for sentence, verb, and term rules.
- Verify runtime claims against live Rust source, configuration, and tests.
- Write documentation in English. Use Ukrainian for illustrative narrative examples.
- Describe inputs, effects, results, and failure conditions directly in present tense.
- Express instructions as affirmative imperatives (`Use`, `Write`, `Keep`, `Verify`, `Preserve`).
- Preserve explicit validation boundaries and security checks.

## Canonical ownership

- Follow the documentation layers in the shared `acdd` skill.
- Keep each contract on one page and link its consumers.
- Record accepted decisions in `adr/` under owner approval. Delivery agents escalate decision changes to that process.
- Use [`ROADMAP.md`](../ROADMAP.md) for release direction and strategic context.
- Read admitted commitments, ordering, and dependencies from `specs/`.
- In [`ROADMAP.md`](../ROADMAP.md), state version numbers only for shipped releases and the single active release currently in development.
- Group all subsequent planned and future waves without version numbers (for example, `Next`, `Upcoming`, `Future`).

## MCP client surface

Keep connection steps in [MCP setup](reference/mcp-setup.md). Keep tool behavior in [MCP tools](reference/mcp-tools.md).

These rules apply when you edit server instructions, tool descriptions, or input-schema text in `src/mcp/tools/` (`mod.rs` and `inputs.rs`):

- Assign each fact to one layer.
- Match each fact to the handler before you write it.
- Update [MCP tools](reference/mcp-tools.md) in the same change when the contract changes.

## ACDD MCP indexing rules

ACDD MCP parses documentation into searchable sections. It links the sections directly
to code symbols in the SQLite code map. Follow these structural standards:

1. **YAML frontmatter**:
   Begin every Markdown file at byte 0 with valid YAML:
   ```yaml
   ---
   title: "Descriptive Document Title"
   doc_type: architecture
   ---
   ```
   ACDD uses `doc_type` for filtered documentation search (`acdd_search(scope="docs")`).

2. **Heading chunking**:
   Use clear second-level (`##`) and third-level (`###`) headings. ACDD splits
   documents at headings into indexed sections (`DocSection`). Each section forms
   an independent BM25 full-text search unit.

3. **Symbol linkage**:
   For repository-specific code claims, use the exact indexed declaration name.
   Link the name to its source file when a path is needed to identify the intended declaration.
   Do not invent a qualified name. Do not present an approximate symbol as a verified code claim.
   For example, this claim names a real declaration and explicitly selects its source file:
   [`extract_with_details_with_zones`](../crates/acdd-index/src/docs/mod.rs).
   Use ordinary inline code for commands, configuration keys, and other technical text.
   A code span alone does not certify that its contents match an indexed declaration.
   - ACDD resolves each code claim against eligible declarations. An explicit
     normalized file target confines eligibility to that file. An unscoped claim
     is limited to the source document's workspace. Document, invariant, and
     component nodes do not verify code claims.
   - Only a unique declaration in the first non-empty match tier creates a
     verified documentation reference.
   - ACDD can show ambiguous candidates for navigation. They do not create verified
     documentation or governance edges, and they do not count as verified coverage.
     Do not describe candidate matches as verified references.
   - See [Documentation queries](reference/mcp-tools.md#documentation-queries)
     for the current eligibility, priority-tier, and candidate-response contract.
   - Code inspections (`code_map_inspect`, `code_map_explain`) return verified
     linked documentation sections alongside signature and relationship
     evidence.

4. **Architectural invariants**:
   A GitHub alert callout containing `Invariant:` marks the section for
   prioritized display during impact analysis and symbol inspection:
   ```markdown
   > [!IMPORTANT]
   > Invariant: Every reader holds the shared database snapshot lock while reading and rejects a result if the snapshot identity changes.
   ```
   Supported alert tags: `[!IMPORTANT]`, `[!WARNING]`, `[!NOTE]`.
   ACDD marks such a section with `is_invariant: true`. This section flag alone
   does not create an invariant node or a `governs` edge.
   To declare a linked invariant, put its `INV-*` identifier and an exact code claim
   within the invariant node's line span. Use a source link to confine resolution when needed.
   The declaration must resolve uniquely for ACDD to create a verified governance edge.
   This guide declares the resolver's actual priority rule:
   - INV-DOC-FIRST-MATCH-TIER: Candidate resolution returns the first non-empty eligible declaration tier. [`document_symbol_candidates`](../crates/acdd-index/src/linker/resolution/context.rs).

   The identifier remains documentation authority. The code link identifies
   the governed declaration. Follow these rules for invariants:
   - Pair machine-enforceable architectural invariants with fenced `acdd-rule` YAML blocks
     (`arch_rules`). Reference `.acdd/lint/*.yaml` `zones` (loaded via `lint_dirs:`) or path globs.
   - Keep illustrative `INV-*` examples inside fenced code blocks. `docs/mod.rs`
     `declared_invariants` skips these blocks.
   - Keep each `INV-*` bullet self-contained so the rule and its forbidden pattern read cleanly without chasing other sections.
   - Verify with `acdd lint` (`code_map_lint`), `acdd lint eval` (when editing rules), and `acdd docs check` (including after archiving specifications).
   - See [documentation queries](reference/mcp-tools.md#documentation-queries)
     for the distinction between invariant discovery and verified governance.

5. **Relative links**:
   - Resolve cross-document links using relative repository paths.
   - Use a link to a file without a heading fragment for whole-document navigation.
   - Add a heading fragment when the link identifies one specific indexed section.
   - Check configured roots before you treat an existing but unadmitted file as a broken filesystem link.
   - In historical audits, write file paths as inline code relative to
     the repository root, for example `docs/reference/tasks.md`. Do not use links.
   - After you archive a document, verify its links and links to its former path with `acdd docs check`.

## Milestone and plan authoring

When creating, reviewing, or materially amending an organ specification (`docs/specs/<organ>/`) or backlog contract (`docs/specs/backlog/`):
- **Mandatory skill**: Load and execute the [`contract-planning`](../skills/contract-planning/SKILL.md) skill.
- **Architectural viability audit**: Evaluate whether the proposed architecture is appropriate and minimal (Occam's razor). Challenge unnecessary code creation or in-binary bloat before you commit to task boundaries.
- **ADR and invariant reconciliation**: Reconcile the proposal against `docs/adr/`, `docs/architecture/`, and active repository invariants. Reconcile past architectural trade-offs. Do not silently overturn them.
- **Probe weak spots and ambiguities**: Before implementation starts, identify ambiguous completion criteria, operational pitfalls (I/O amplification, concurrency bottlenecks, cross-platform traps), and failure modes.
- **Synthesize constructive improvements**: Formulate simpler, durable designs. Use existing codebase patterns so that builder agents have unambiguous, viable targets.

## Milestone documentation alignment

- Rely on the `ClaimResp` guidance and contract returned by `acdd claim` / `acdd_claim` for current gates, operational rules, and review criteria.
- Use the [state & task operations reference](reference/tasks.md) for schema definitions and offline operations.
- When a milestone task or contract modifies public interfaces, CLI/MCP tools, lifecycle diagnostics, or architecture, admit the corresponding documentation files (under `docs/`) directly in the task's initial `scope`. Code and documentation then co-evolve without scope extension friction.
- Do not defer documentation changes caused by the task's own contract.
- When a task splits or relocates indexed Rust modules outside its doc `scope`, update affected doc symbol links during `reconcile` and verify `acdd lint --categories docs --severity error` reports zero `docs.broken_symbol_claim` errors before `run_tests`.
- Include stale architecture or runbook pages in the authorized write scope. Align them with verified source.
- Apply clear accepted rules autonomously. Escalate direct decision conflicts and irreversible database or data-loss choices.
- Validate metadata, relative links, scan admission, and documentation retrieval.
- Follow root `AGENTS.md` ACDD permissions for task/archive commits and their branch merges.
- Obtain explicit approval for publication.

## Shared skill and example maintenance

When modifying architecture, workflows, schemas, CLI commands, or standing Git permissions:
- Update the repository skill [`skills/acdd/SKILL.md`](../skills/acdd/SKILL.md) and reference examples under [`skills/acdd/references/`](../skills/acdd/references/) (`workflow-reference.md`, `agents.md.example`, `acdd.yaml.example`, `spec_manifest.md.example`, `gitignore.example`). Match active system behavior and schemas.
- Ensure that all example configurations parse cleanly and obey strict validation invariants (e.g. `deny_unknown_fields`, valid `guidance` keys, and accurate model specs).
- Do not write to external agent directories (`~/.agents/`) directly during task execution. Installer workflows and dedicated distribution commands handle external installation and distribution.

## Website synchronization (`website/`)

When you change user-facing CLI/MCP surfaces, workflows, presets, configuration,
architecture, or reference docs, follow these steps:

1. Update `website/` (`website/pages/`, `website/templates/`, `website/sync-docs.py`) in the same documentation scope.
2. Run `rg -n` for removed or renamed config keys, lens names, and workflow identifiers
   across `README.md`, `AGENTS.md`, `docs/adr/`, `docs/specs/AGENTS.md`, and
   `website/pages/*.md.in`. `sync-docs.py` does not rewrite surrounding `.md.in` prose.
3. Verify that `./website/build.sh --check` (`sync-docs.py && zola build && zola check`)
   passes with zero errors and zero orphaned pages. Do this before you submit documentation
   updates or complete a pre-handoff documentation scan.

## Delivery documentation

- Follow root [AGENTS.md](../AGENTS.md#worktrees-and-git-permissions) and [TESTS.md](../TESTS.md#milestone-handoff-gate) for verification, archival, integration, and worktree cleanup.
- Include changed reference, architecture, runbook pages, shared skills, reference examples, and `website/`
  pages/templates/`sync-docs.py` in the reviewed delivery scope.
- Verify these conditions before authorized publication:
  - All workflow and configuration examples parse and validate cleanly.
  - Documentation links and frontmatter validate (`acdd docs check` and `acdd validate`).
  - `./website/build.sh --check` passes.
