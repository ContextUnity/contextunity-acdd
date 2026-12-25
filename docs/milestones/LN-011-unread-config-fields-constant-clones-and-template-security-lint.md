---
id: LN-011-unread-config-fields-constant-clones-and-template-security-lint
title: "Unread config fields and parameters, constant-table clones, and template/response security lint rules"
spec: contract
status: planned
depends_on:
  - LS-016-value-position-references-and-unified-liveness
  - LS-018-structural-interface-and-protocol-satisfaction
  - LN-009-framework-convention-facts-for-lint-rules
guidance:
  hitl: pro
owners:
  - crates/acdd-lint/src/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - tests/acdd/
  - tests/languages/
  - tests/query_context/
  - docs/reference/
  - website/
  - ROADMAP.md
  - docs/milestones/LN-011-unread-config-fields-constant-clones-and-template-security-lint.md
invariants:
  - 'INV-LIVENESS-READ-WRITE-PARITY: Unread field and parameter checks extend the unified `Liveness` graph and `LanguageProfile` / `SyntaxGrammarSpec` with structural field-read/member-access edges and fail-open framing via `LN-009` (`CallableRole` / `FrameworkManifest`) and `LS-018` (`Protocol` / `interface` contracts). They add zero shadow analyzers and zero framework hardcoding in `db/traversal/` or `db/lint/`.'
  - 'INV-CONSTANT-CLONE-SINGLE-OWNER: Constant-table and sibling-module clone checks extend the single canonical `duplicates` fingerprint engine (`db/traversal/duplicates/` and `db/lint/duplicates.rs`) with language-free alpha-normalized (Type-2) structural fingerprints for non-callable literal containers (`Constant`/`Variable` collections) and renamed/sibling callables across modules. They add zero separate palette or name checkers.'
  - 'INV-SECURITY-LINT-LANGUAGE-FREE: `syntax.inline_template_script` reads declarative HTML/template AST facts uniformly across all template languages. `syntax.unescaped_html_sink` reads declarative `raw_html_sinks` from `FrameworkManifest` packs (from `LN-009`) paired with one language-free AST check for interpolated/concatenated non-literal arguments. Generic Rust in `db/lint/` contains zero hardcoded framework sink names (`HttpResponse`, `mark_safe`, `Markup`, `innerHTML`, `dangerouslySetInnerHTML`, `template.HTML`).'
  - 'INV-LN011-EVAL-PROOF: Every new built-in rule ships with passing, failing, and skip eval fixtures validated by `acdd lint eval`, and keeps repository lint findings at zero.'
acceptance_criteria:
  - 'AC-1: GIVEN a config or domain struct with an unread field (written or defaulted but never read outside constructors/tests) or a production function with an unread parameter (not part of a `CallableRole` contract/override/hook from `LN-009` or `Protocol`/`interface` contract from `LS-018`), WHEN `acdd lint --categories all` runs, THEN the unread field or parameter is reported, AND fields read via structural member-access edges, destructuring, serialization, or `FrameworkManifest` serializer/ORM/DTO conventions produce zero findings. Proof: `acdd lint eval` fixtures and `tests/query_context/` seam matrix.'
  - 'AC-2: GIVEN duplicated non-callable literal containers/tables (`Constant`/`Variable` collections) or alpha-renamed sibling callables across modules, WHEN `acdd lint --categories duplicates` runs, THEN the canonical `duplicates` fingerprint engine reports the Type-2 structural clone group with single-owner reuse guidance, AND protocol stubs, test fixtures, and structurally distinct tables produce zero findings. Proof: `acdd lint eval` fixtures and `tests/query_context/` seam matrix.'
  - 'AC-3: GIVEN inline `<script>` elements lacking `src` and non-executable `type` (such as `application/json`), inline `on*=` attributes, or `javascript:` URLs in any template language, WHEN `syntax.inline_template_script` runs, THEN each finding is reported uniformly from declarative HTML/template AST facts; GIVEN interpolated or concatenated non-literal arguments reaching a sink declared in `FrameworkManifest` `raw_html_sinks`, WHEN `syntax.unescaped_html_sink` runs, THEN each finding is reported with a fix hint, AND literal arguments, escaped templates, and safe wrappers produce zero findings. Proof: `acdd lint eval` fixtures and `tests/languages/` seam matrix.'
  - 'AC-4: GIVEN updated rule catalog documentation and website pages, WHEN `acdd docs check`, `acdd validate`, `acdd lint eval`, and `./website/build.sh --check` run, THEN all pass cleanly with zero new lint warnings in this repository. Proof: documentation, eval, and website gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LN-011: Unread config fields and parameters, constant-table clones, and template/response security lint rules

Multi-agent audits run through `debloat` and `audit.yaml` repeatedly surface three structural defect classes. Every capability in this milestone extends an existing canonical owner with language-free, declarative mechanics—never ad-hoc hole-patching or framework-name hardcoding:

1. **Unread config fields and parameters**: Extend the unified `Liveness` graph and `LanguageProfile` / `SyntaxGrammarSpec` with structural field-read/member-access edges. Apply fail-open framing via `LN-009` (`CallableRole` and `FrameworkManifest` serializer/ORM/DTO conventions) and `LS-018` (`Protocol`/`interface` parameter contracts) with zero framework hardcoding in `db/traversal/` or `db/lint/`.
2. **Constant-table and sibling-module clones**: Extend the single canonical `duplicates` fingerprint engine with language-free alpha-normalized (Type-2) structural fingerprints for both non-callable literal containers/tables (`Constant`/`Variable` collections) and renamed/sibling callables across modules—no separate palette or name checker.
3. **Template and response security sinks**: Add two 100% declarative, data-driven rules with zero hardcoded framework sink names in generic Rust:
   - **`syntax.inline_template_script`**: Driven by declarative HTML/template AST facts (inline `<script>` lacking `src` and non-executable `type` such as `application/json`, inline `on*=` attributes, `javascript:` URLs) uniformly across all template languages.
   - **`syntax.unescaped_html_sink`**: Driven by declarative `raw_html_sinks` in `FrameworkManifest` packs (from `LN-009` — e.g. Django `HttpResponse`/`mark_safe`, Flask `Markup`, JS `innerHTML`/`dangerouslySetInnerHTML`, Go `template.HTML`) paired with one language-free AST check for interpolated/concatenated non-literal arguments reaching a declared sink.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [LS-016](LS-016-value-position-references-and-unified-liveness.md) | Reuse cached `Liveness` graph and unified reference/read facts for unread-surface checks. |
| [LS-018](LS-018-structural-interface-and-protocol-satisfaction.md) | Respect structural `Protocol`/`interface` satisfaction so contract parameters are not flagged as unread. |
| [LN-009](LN-009-framework-convention-facts-for-lint-rules.md) | Reuse `CallableRole` and `FrameworkManifest` conventions (serializer/ORM/DTO carriers, `raw_html_sinks`). |
| [ADR 0016](../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | Keep lint rule contracts in `crates/acdd-lint/src/` and evaluators in `crates/acdd-index/src/db/lint/`. |

This milestone requires no SQLite schema version bump.

## Tasks in this milestone

### task: unread-fields-and-params

```yaml
task_ref: unread-fields-and-params
target: "Extend the unified Liveness graph and LanguageProfile/SyntaxGrammarSpec with structural field-read/member-access edges and fail-open LN-009/LS-018 framing to detect unread config/struct fields and unused parameters"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-lint/src/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/languages/
  - tests/query_context/
  - docs/reference/
  - website/
invariants:
  - 'INV-LIVENESS-READ-WRITE-PARITY: Extend unified `Liveness` and `LanguageProfile`/`SyntaxGrammarSpec` with zero shadow analyzers and zero framework hardcoding in `db/traversal/` or `db/lint/`.'
acceptance_criteria:
  - 'AC-1: Unread struct/config fields and non-contract unused production parameters are reported with fix hints; structural member-access reads, serializer/ORM/DTO FrameworkManifest conventions, overrides, and Protocol/interface contracts produce zero findings.'
status: planned
subtasks:
  - subtask_ref: structural-field-read-edges
    title: "Emit structural field-read/member-access edges via LanguageProfile and SyntaxGrammarSpec into unified Liveness"
  - subtask_ref: unread-field-and-param-rules
    title: "Add built-in unread field and unused parameter rules with fail-open LN-009 CallableRole/FrameworkManifest and LS-018 Protocol exemptions"
  - subtask_ref: unread-surface-evals-and-docs
    title: "Add fail/pass/skip eval fixtures, query_context seam tests, and rule catalog documentation"
```

### task: constant-table-and-sibling-clones

```yaml
task_ref: constant-table-and-sibling-clones
target: "Extend the single canonical duplicates fingerprint engine with language-free alpha-normalized (Type-2) structural fingerprints for non-callable literal containers and renamed/sibling callables across modules"
contract_revision: 1
depends_on:
  - unread-fields-and-params
tags:
  - default
scope:
  - crates/acdd-lint/src/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/traversal/duplicates/
  - tests/query_context/
  - docs/reference/
invariants:
  - 'INV-CONSTANT-CLONE-SINGLE-OWNER: Extend `db/traversal/duplicates/` and `db/lint/duplicates.rs` with Type-2 structural fingerprints; add zero separate palette or name checkers.'
acceptance_criteria:
  - 'AC-2: Duplicated non-callable Constant/Variable literal containers and alpha-renamed sibling callables across modules are reported with canonical-owner reuse hints; generated files, protocol stubs, and test fixtures produce zero findings.'
status: planned
subtasks:
  - subtask_ref: type2-container-and-callable-fingerprints
    title: "Add language-free alpha-normalized (Type-2) structural fingerprints for literal containers and sibling callables in db/traversal/duplicates/"
  - subtask_ref: sibling-clone-rule-and-evals
    title: "Expose built-in lint rule with calibrated defaults, eval fixtures, and duplicate seam tests"
```

### task: template-and-response-security-lint

```yaml
task_ref: template-and-response-security-lint
target: "Add declarative syntax.inline_template_script (uniform template AST facts) and syntax.unescaped_html_sink (FrameworkManifest raw_html_sinks + non-literal AST flow check) with zero hardcoded framework names in generic Rust"
contract_revision: 1
depends_on:
  - constant-table-and-sibling-clones
tags:
  - default
scope:
  - crates/acdd-lint/src/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - tests/languages/
  - tests/acdd/
  - docs/reference/
  - website/
invariants:
  - 'INV-SECURITY-LINT-LANGUAGE-FREE: Keep raw_html_sinks declarative in FrameworkManifest packs and inline script facts declarative in HTML/template AST extraction; keep db/lint/ evaluators language-agnostic.'
acceptance_criteria:
  - 'AC-3: syntax.inline_template_script catches inline <script> without src/non-executable type, on*= attributes, and javascript: URLs across template languages; syntax.unescaped_html_sink catches interpolated/concatenated non-literal args reaching declared raw_html_sinks while literal/escaped calls pass.'
  - 'AC-4: acdd docs check, acdd validate, acdd lint eval, and ./website/build.sh --check pass cleanly.'
status: planned
subtasks:
  - subtask_ref: inline-template-script-ast-facts
    title: "Extract declarative inline <script>, on*=, and javascript: AST facts uniformly across template languages for syntax.inline_template_script"
  - subtask_ref: raw-html-sinks-manifest-and-evaluator
    title: "Declare raw_html_sinks in FrameworkManifest packs and implement one language-free non-literal argument check for syntax.unescaped_html_sink"
  - subtask_ref: security-evals-and-website-sync
    title: "Add fail/pass/skip eval fixtures, language seam tests, rule catalog docs, and website sync"
```
