---
id: LS-021-parser-runtime-025-and-grammar-fidelity
title: "Tree-sitter 0.25 runtime upgrade, Kotlin-NG alignment, and grammar fidelity policy"
spec: contract
status: cancelled
cancellation_reason: "superseded by CODE-001"
depends_on: []
guidance:
  hitl: pro
owners:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-core/src/config/constants.rs
  - crates/acdd-lint/src/settings/
  - crates/acdd-index/Cargo.toml
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/linker/rust/
  - crates/acdd-index/src/db/schema.rs
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/analyze/score/collect.rs
  - crates/acdd-index/src/db/traversal/impact.rs
  - crates/acdd-index/src/db/traversal/liveness/
  - crates/acdd-index/src/db/lint/eval.rs
  - crates/acdd-index/src/db/lint/syntax/
  - crates/acdd-index/src/db/lint/hygiene/
  - crates/acdd-index/src/db/lint/catalog/
  - scripts/
  - tests/languages/
  - tests/query_context/
  - docs/reference/languages.md
  - ROADMAP.md
  - docs/milestones/LS-021-parser-runtime-025-and-grammar-fidelity.md
invariants:
  - 'INV-PARSER-GRAMMAR-CURRENT: Tree-sitter `0.25` and aligned grammar crates (including `tree-sitter-python`, `tree-sitter-css`, `tree-sitter-bash`, and `tree-sitter-kotlin-ng 1.1.0` replacing ABI-capped `tree-sitter-kotlin 0.3.8`) compile cleanly under default and `--all-features`, parsing Python 3.10+ soft-keyword `match[i][m]`, CSS `@keyframes` comma-separated percentages and `:has(> ...)` selectors, and Bash multiline `$(...)` / `${1:-{\}}` / `8#$mode` fixtures without `ERROR` nodes.'
  - 'INV-PARSE-GAP-IS-COVERAGE: Each `LanguageProfile` declares `GrammarFidelity::{Authoritative, BestEffort}`. `Authoritative` profiles keep `syntax.parse` at `error`; `BestEffort` profiles (such as context-dependent shell grammars where residual valid constructs like `exec {fd}<>` or extglob in `[[ ]]` still produce parser `ERROR` nodes) emit warning-level `syntax.parse_gap` (declared in `crates/acdd-lint/src/settings/decl.rs`, distinguished from hard `parse_errors` across `db/lint/syntax/mod.rs` `syntax_paged`, `db/reader/{diagnostics,search}.rs`, and `db/traversal/impact.rs`), exclude gap nodes from score error/hotspot penalties (`db/analyze/score/collect.rs`), and persist analysis-gap spans (`end_line` on `Diagnostic` and the `errors` table, bumping `ENGINE_SCHEMA_VERSION` in `acdd-core/src/config/constants.rs` and `LOCAL_FACTS_BINARY_MAGIC` in `typed_facts/mod.rs`, and updating `db/lint/eval.rs` `INSERT INTO errors`) honored by closed-world rules (`dead_tails`, `unused_public_api`, `test_without_production_path`).'
acceptance_criteria:
  - 'AC-1: GIVEN valid Python `match[i][m] = True`, CSS `0%, 100% { ... }` / `25%, 40% { ... }` / `:has(> div#side)`, and Bash multiline `$(python3 -c "... \" ...")` / `"${1:-{\}}"` / `8#$mode` fixtures plus genuinely broken syntax in each language AND all `--all-features` profiles (including Kotlin on `tree-sitter-kotlin-ng`), WHEN compiled and linted, THEN all valid fixtures produce 0 parse errors, broken `Authoritative` syntax still produces `syntax.parse` `error`, and `cargo check --workspace --all-features` passes. Proof: parser and language regression tests.'
  - 'AC-2: GIVEN a `BestEffort` language file containing a residual parser `ERROR` span (e.g. Bash `exec {fd}<>file` or extglob `?(...)` inside `[[ ]]`), WHEN lint and `acdd score` run, THEN it emits `syntax.parse_gap` (`warn`, excluded from score error hotspots) and records a gap span so closed-world rules (`dead_tails`, `test_without_production_path`) fail open for symbols inside that gap span while reporting unaffected defects elsewhere in the file. Proof: grammar-fidelity eval and integration tests.'
  - 'AC-3: GIVEN live-corpus verification against pinned `omarchy @ 28a6604f0537141304416775c67f97e2240bd0c8`, `mempalace @ 2b8b2a3199b35f569d161aab4f83e057a9d9c3b5`, and `contextunity-acdd` (plus remaining corpus repos), WHEN run, THEN Omarchy CSS parse errors drop `3 -> 0`, Omarchy Bash `syntax.parse` errors drop `92 -> 0` (at most `<= 22` files with `syntax.parse_gap` warnings), MemPalace Python/CSS/Bash `syntax.parse` errors drop from `24` to `0` (verified on the full pinned checkout and ratcheted on measured output), and `contextunity-acdd` stays at 0 findings. Proof: recorded live-corpus verification report and full workspace gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LS-021: Tree-sitter 0.25 runtime upgrade, Kotlin-NG alignment, and grammar fidelity policy

Upgrading `tree-sitter` from `0.22` to `0.25` (formerly `LS-019` Task 1) unblocks modern Python/CSS/Bash grammar fixes, `tree-sitter-lua 0.5.0`, and `tree-sitter-qmljs 0.3.1` without waiting on `LN-009`. Live probes on `omarchy` (1,068 `.sh` files) with `tree-sitter 0.25.10` + `tree-sitter-bash 0.25.1` also proved that while CSS reaches `0` errors and all MemPalace Python/CSS/Bash fixtures parse cleanly, `22` valid Bash files still trigger parser `ERROR` nodes because shell syntax is context-dependent (`exec {fd}<>`, extglob in `[[ ]]`, ANSI-C `$'\n'`). Treating a `BestEffort` parser's grammar limitation as a fatal `error` in user code poisons `acdd lint` (`exit 1`) and `acdd score` hotspots.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../../../adr/0001-crate-dag-and-layer-boundaries.md) | `tree-sitter` remains strictly confined to `crates/acdd-index` (`ARCH-HOST-PARSER-FREE`). |
| [ADR 0011](../../../adr/0011-language-linkers-and-framework-manifests.md) | `GrammarFidelity` is declared once per `LanguageProfile`; generic lint and liveness read the trait method without naming any language (`INV-SHARED-CODE-LANGUAGE-FREE`). |

Protected-path authorization: Task 1 explicitly modifies `Cargo.toml`, `crates/acdd-index/Cargo.toml`, and `Cargo.lock` to upgrade `tree-sitter` to `0.25`, align grammar crates, and swap `tree-sitter-kotlin 0.3.8` for `tree-sitter-kotlin-ng 1.1.0`.

Schema & local-facts bumps: Task 2 adds `end_line` to `Diagnostic` and the SQLite `errors` table, bumping `ENGINE_SCHEMA_VERSION` in `crates/acdd-core/src/config/constants.rs` and `LOCAL_FACTS_BINARY_MAGIC` in `crates/acdd-index/src/typed_facts/mod.rs` (plus updating `typed_facts/string_table.rs` and `db/lint/eval.rs`).

## Tasks in this milestone

### task: tree-sitter-runtime-upgrade

```yaml
task_ref: tree-sitter-runtime-upgrade
target: "Upgrade tree-sitter to 0.25, align all bundled grammar crates (including python, css, bash, swapping tree-sitter-kotlin 0.3.8 to tree-sitter-kotlin-ng 1.1.0), adapt any shifted node kinds across profiles/linker, and verify default and --all-features compilation and regression fixtures"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - Cargo.toml
  - Cargo.lock
  - crates/acdd-index/Cargo.toml
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/linker/rust/
  - tests/languages/
invariants:
  - 'INV-PARSER-GRAMMAR-CURRENT: All default and `--all-features` grammars compile cleanly against `tree-sitter 0.25` and parse Python `match[i][m]`, CSS `@keyframes` multi-percentage + `:has(> ...)`, and Bash multiline `$(...)` / `${1:-{\}}` / `8#$mode` without syntax errors.'
acceptance_criteria:
  - 'AC-1: GIVEN valid Python, CSS, Bash, and Kotlin fixtures plus broken syntax fixtures, WHEN compiled (`default` and `--all-features`) and linted, THEN valid fixtures produce 0 parse errors and broken syntax stays reported.'
status: planned
subtasks:
  - subtask_ref: upgrade-tree-sitter-025-and-kotlin-ng
    title: "Bump tree-sitter to 0.25, align grammar crates, and replace tree-sitter-kotlin with tree-sitter-kotlin-ng 1.1.0"
  - subtask_ref: adapt-node-kinds-and-syntax-tests
    title: "Adapt shifted AST node kinds across profiles/linker and add Python, CSS, Bash, and Kotlin regression fixtures"
```

- **Wave**: `0` | **Budget**: `~220` net production LOC (excluding `Cargo.lock`). Escalate before `~340`.

### task: grammar-fidelity-and-parse-gap-policy

```yaml
task_ref: grammar-fidelity-and-parse-gap-policy
target: "Add LanguageProfile::grammar_fidelity() (Authoritative | BestEffort), emit warning-level syntax.parse_gap (excluded from score error hotspots) for BestEffort profiles, and record analysis-gap spans honored by closed-world rules"
contract_revision: 1
depends_on:
  - tree-sitter-runtime-upgrade
tags:
  - default
scope:
  - crates/acdd-core/src/config/constants.rs
  - crates/acdd-lint/src/settings/
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/programming/bash.rs
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/db/schema.rs
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/analyze/score/collect.rs
  - crates/acdd-index/src/db/traversal/impact.rs
  - crates/acdd-index/src/db/traversal/liveness/
  - crates/acdd-index/src/db/lint/eval.rs
  - crates/acdd-index/src/db/lint/syntax/
  - crates/acdd-index/src/db/lint/hygiene/
  - crates/acdd-index/src/db/lint/catalog/
  - tests/languages/
  - tests/query_context/
invariants:
  - 'INV-PARSE-GAP-IS-COVERAGE: `BestEffort` parse errors emit `syntax.parse_gap` (`warn`, declared in `crates/acdd-lint/src/settings/decl.rs`, distinguished from `parse_errors` in `syntax_paged`/`db/reader/`/`impact.rs` and excluded from score hotspot penalties in `score/collect.rs`) and persist analysis-gap spans (`errors.end_line`, bumping `ENGINE_SCHEMA_VERSION` and `LOCAL_FACTS_BINARY_MAGIC`) that fail open closed-world rules for affected spans only.'
acceptance_criteria:
  - 'AC-2: GIVEN a `BestEffort` Bash file with `exec {fd}<>file` alongside an `Authoritative` Python file with a syntax error, THEN Bash emits `syntax.parse_gap` (`warn`, not counted as hard `parse_errors` in `overview`/`syntax_paged`/`diagnostics`, excluded from score error/hotspot penalties) with fail-open persisted gap span while Python keeps `syntax.parse` (`error`).'
status: planned
subtasks:
  - subtask_ref: profile-grammar-fidelity-and-gap-spans
    title: "Add GrammarFidelity enum on LanguageProfile, declare syntax.parse_gap in acdd-lint, persist errors.end_line (bumping ENGINE_SCHEMA_VERSION + LOCAL_FACTS_BINARY_MAGIC and updating eval.rs), separate parse_gap from parse_errors in syntax_paged/db/reader/impact/score, and propagate to closed-world rules"
  - subtask_ref: grammar-fidelity-eval-and-tests
    title: "Add eval fixtures and tests proving Authoritative error vs BestEffort parse_gap + span-scoped fail-open"
```

- **Wave**: `1` | **Budget**: `~170` net production LOC. Escalate before `~250`.

### task: docs-and-live-corpus-gate

```yaml
task_ref: docs-and-live-corpus-gate
target: "Document tree-sitter 0.25 grammar fidelity policy in docs/reference/languages.md and verify live-corpus parse metrics across pinned omarchy, mempalace, and contextunity-acdd"
contract_revision: 1
depends_on:
  - grammar-fidelity-and-parse-gap-policy
tags:
  - default
scope:
  - scripts/
  - docs/reference/languages.md
  - ROADMAP.md
invariants:
  - 'INV-PARSE-GAP-IS-COVERAGE: Reference docs and live-corpus expectations match the shipped `GrammarFidelity` contract.'
acceptance_criteria:
  - 'AC-3: GIVEN updated docs and live-corpus run on pinned `omarchy`, `mempalace`, and `contextunity-acdd`, THEN Omarchy CSS errors = 0, Omarchy Bash errors = 0 (`<= 22` files with `syntax.parse_gap` warnings), MemPalace measured parse errors = 0 (ratcheted), and `contextunity-acdd` = 0 findings.'
status: planned
subtasks:
  - subtask_ref: update-docs-and-run-live-corpus
    title: "Update docs/reference/languages.md and record LS-021 live-corpus verification metrics"
```

- **Wave**: `2` | **Budget**: `~30` net production LOC. Escalate before `~80`.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, `cargo check --workspace --all-features`, `cargo test --workspace --all-targets`, plus live-corpus verification on pinned `omarchy`, `mempalace`, and `contextunity-acdd` (via `./scripts/verify-live-corpus.sh --milestone LS-021` when `PF-012` is landed, or direct read-only `git archive` export otherwise).
