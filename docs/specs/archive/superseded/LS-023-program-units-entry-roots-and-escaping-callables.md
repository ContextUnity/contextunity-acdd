---
id: LS-023-program-units-entry-roots-and-escaping-callables
title: "Language-free program units, entry-point rooting without path hardcodes, and escaping inline callable liveness"
spec: contract
status: cancelled
cancellation_reason: "superseded by CODE-003"
depends_on:
  - LS-022-file-identity-and-shebang-detection
  - LN-009-framework-convention-facts-for-lint-rules
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/lint/hygiene/unused_public_api/
  - crates/acdd-index/src/db/lint/design_depth/common.rs
  - crates/acdd-index/src/db/lint/edit_pulse/rules.rs
  - scripts/
  - tests/languages/
  - tests/query_context/
  - docs/reference/languages.md
  - ROADMAP.md
  - docs/milestones/LS-023-program-units-entry-roots-and-escaping-callables.md
invariants:
  - 'INV-ENTRY-FACTS-LANGUAGE-FREE: Every module or embedded region carries a typed `ProgramUnitLinkage` fact (`Importable`, `Executable`, `Embedded`, `Sourced`, persisted on the unit node via a typed `NodeDetailKey` whitelisted in `NodeDetailKey::persisted()` at `models/navigation.rs` so `db/` reads it directly with zero SQLite DDL or `LOCAL_FACTS_BINARY_MAGIC` bump) with explicit evidence (shebang, main guard, manifest binary/script, document root) computed by language profiles and manifests (HTML documents carry `Executable` while each extracted `<script>` region carries `Embedded`); generic code in `db/` contains zero hardcoded language entry filenames (`src/main.rs`, `src/bin/`, `main.rs`, `build.rs`, `is_bin_or_build_path`), `liveness/nodes.rs` reads `TypeSyntax::package_root_files`, and `edit_pulse/rules.rs` reads profile-declared package/module root files (`languages/types/root_files.rs` combining `package_root_files` + `module_root_files` and profile source-root prefixes) so TS/JS/Python/`mod.rs`/`tests/ -> src/lib.rs` neighbor discovery stays intact.'
  - 'INV-INLINE-CALLABLE-OWNER-LIVENESS: Inline callable literals in value position (call arguments, IIFE callees, non-local assignments, return values, container elements) receive a `References`/`Calls` edge from their lexical owner via `LS-016` declarative `ValuePositionSyntax` across all languages (deleting the hardcoded Python `"<lambda>"` bypass in `liveness/graph.rs:299` and fixing `is_iife_callee` in `typescript/mod.rs:467`); unreferenced local inline callables and callables inside dead owners remain dead.'
acceptance_criteria:
  - 'AC-1: GIVEN Rust `src/main.rs` / `src/bin/*.rs` / `build.rs`, Python scripts with `if __name__ == "__main__":` or shebang, Bash shebang scripts, standalone `.html` documents (with document-level `Executable` and distinct `<script>`-region `Embedded` linkage), and importable library modules, WHEN indexed, THEN each unit persists its exact `ProgramUnitLinkage` via a typed `NodeDetailKey` from profile/manifest evidence without any hardcoded path string in `crates/acdd-index/src/db/`. Proof: program-unit fact matrix and grep/lint check.'
  - 'AC-2: GIVEN `Liveness` rooting `Executable` units as `RootReason::Entrypoint`, migration of `unused_public_api/facts.rs` (`is_bin_or_build_path`, line 82 `name == "main"`, and line 277 SQL `build.rs`), `liveness/graph.rs:304`, and `design_depth/common.rs:75` to `ProgramUnitLinkage`, migration of `liveness/nodes.rs:31` (qualname normalization) to `TypeSyntax::package_root_files`, AND migration of `edit_pulse/rules.rs:252` (unindexed sibling root files) to combined `TypeSyntax` root files (`package_root_files` + `module_root_files` + profile source-root prefixes, preserving `mod.rs`/`index.ts`/`index.js`/`__init__.py`/`src/lib.rs`), WHEN `dead_tails`, `unused_public_api`, `edit_pulse`, and `contextunity-acdd` self-lint run, THEN Rust binaries/build scripts and TS/JS/Python/`tests/` edit-pulse neighbors behave identically, standalone Python/Bash executables root cleanly, and `contextunity-acdd` remains at 0 findings. Proof: liveness, edit-pulse neighbor, and entry-root regression tests.'
  - 'AC-3: GIVEN JS/HTML `addEventListener("keydown", e => helper())`, IIFE `(() => { init(); })()`, Python `register(lambda x: helper(x))`, an unreferenced local `const unused = () => {}`, AND a callback inside a dead uncalled function `function deadOuter() { addEventListener("click", () => deadInner()); }`, WHEN `dead_tails` runs, THEN live argument callbacks, IIFEs, and functions reachable from them (`helper`, `init`) report 0 `dead_tails`, while `unused`, `deadOuter`, and `deadInner` remain reported as dead. Proof: escaping-callable liveness matrix.'
  - 'AC-4: GIVEN live-corpus verification on pinned `omarchy @ 28a6604f0537141304416775c67f97e2240bd0c8`, `mempalace @ 2b8b2a3199b35f569d161aab4f83e057a9d9c3b5`, sibling repos, and `contextunity-acdd`, WHEN run, THEN Omarchy `dead_tails` on argument-position anonymous callbacks and IIFEs (`default/games/*.html`, `.js`) drops to `0` (`100+ -> 0`) while genuinely dead named functions remain reported, and `contextunity-acdd` stays at 0 findings. Proof: recorded live-corpus verification report and full workspace gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LS-023: Language-free program units, entry-point rooting without path hardcodes, and escaping inline callable liveness

Audits on Omarchy and MemPalace revealed two structural leaks in `crates/acdd-index/src/db/`:

1. **Rust layout hardcodes inside generic `db/` code** (`unused_public_api/facts.rs::is_bin_or_build_path` plus line 82 `name == "main"` and line 277 SQL `build.rs`, `liveness/graph.rs:304`, `design_depth/common.rs:75` — all needing `ProgramUnitLinkage`; `liveness/nodes.rs:31` — needing `TypeSyntax::package_root_files`; plus `edit_pulse/rules.rs:252` — needing combined `TypeSyntax` package + module root files from `languages/types/root_files.rs` and profile source-root prefixes for unindexed neighbors): non-Rust executable scripts (Python CLI scripts, Bash `bin/omarchy-*`, standalone HTML documents) have no typed linkage identity, causing hundreds of false `dead_tails` and `over_wide_visibility` findings while violating `INV-SHARED-CODE-LANGUAGE-FREE`.
2. **Orphaned inline callbacks & IIFEs across JS/TS/HTML**: `typescript/mod.rs:467` returns early on `is_iife_callee` without emitting a `Calls` edge to `anonymous@line:col`, and `liveness/graph.rs:299` only spared Python lambdas via a hardcoded `node.name == "<lambda>"` check — leaving JS/HTML `addEventListener("keydown", e => ...)` callbacks and 1,482-line IIFEs (`vibes-studio.html:284`) marked dead, cascading to every helper they call.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0011](../../../adr/0011-language-linkers-and-framework-manifests.md) | Profiles and manifests supply `ProgramUnitLinkage` evidence; generic `db/` code stays 100% language-free. |
| [LS-016](../LS-016-value-position-references-and-unified-liveness.md) | Inline callable value-position references extend `ValuePositionSyntax` and flow into unified `Liveness`. |
| [LN-009](../LN-009-framework-convention-facts-for-lint-rules.md) | Runs before `LS-023` so `db/traversal/liveness/` and `unused_public_api/` have one clean sequential owner. |

Note on persistence: `ProgramUnitLinkage` is persisted on module/region nodes via a typed `NodeDetailKey` (whitelisted in `NodeDetailKey::persisted()` at `crates/acdd-index/src/models/navigation.rs` and `NodeDetailFlags`) so `db/traversal/` and `db/lint/` read it directly with **zero** SQLite DDL schema bump and **zero** `LOCAL_FACTS_BINARY_MAGIC` bump (since `Node.details` JSON already serializes generically inside `local_facts`). HTML documents carry `Executable` at the document node while extracted `<script>` regions carry `Embedded` independently.

## Tasks in this milestone

### task: program-unit-facts

```yaml
task_ref: program-unit-facts
target: "Introduce typed ProgramUnitLinkage (Importable | Executable | Embedded | Sourced) with evidence variants and profile hooks computing it during single-pass extraction (shebang, main guard, Rust bin/build, document root, inline region)"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/languages/
  - tests/languages/
invariants:
  - 'INV-ENTRY-FACTS-LANGUAGE-FREE: `ProgramUnitLinkage` is computed by language profiles and persisted cleanly via `typed_facts` without hardcoded language names in generic extraction.'
acceptance_criteria:
  - 'AC-1: GIVEN Rust `src/main.rs`/`src/bin/`, Python `__main__`/shebang scripts, Bash shebang scripts, HTML documents, embedded `<script>`, and importable modules, THEN each emits its exact `ProgramUnitLinkage` fact.'
status: planned
subtasks:
  - subtask_ref: linkage-fact-and-profile-hooks
    title: "Add ProgramUnitLinkage in acdd-core/models/typed_facts and implement profile linkage evidence hooks across Rust, Python, Bash, TS/JS, and HTML/Vue"
  - subtask_ref: linkage-extraction-tests
    title: "Add unit and extraction matrix tests verifying ProgramUnitLinkage across all program archetypes"
```

- **Wave**: `0` | **Budget**: `~240` net production LOC. Escalate before `~340`.

### task: entry-roots-from-program-units

```yaml
task_ref: entry-roots-from-program-units
target: "Root Executable program units in unified Liveness from ProgramUnitLinkage (via NodeDetailKey), migrate liveness/nodes.rs to TypeSyntax::package_root_files and edit_pulse/rules.rs to combined TypeSyntax package/module root files + profile source-root prefixes, and delete all hardcoded Rust entry-path/name literals (including unused_public_api/facts.rs:82 and :277) from generic db/ code"
contract_revision: 1
depends_on:
  - program-unit-facts
tags:
  - default
scope:
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/lint/hygiene/unused_public_api/
  - crates/acdd-index/src/db/lint/design_depth/common.rs
  - crates/acdd-index/src/db/lint/edit_pulse/rules.rs
  - tests/query_context/
invariants:
  - 'INV-ENTRY-FACTS-LANGUAGE-FREE: Zero `src/main.rs`, `src/bin/`, `build.rs`, or `main.rs` path literals remain in generic `db/` modules.'
acceptance_criteria:
  - 'AC-2: GIVEN `dead_tails`, `unused_public_api`, `design_depth`, and `edit_pulse`, THEN linkage consumers read `ProgramUnitLinkage` (via `NodeDetailKey`), `liveness/nodes.rs` reads `TypeSyntax::package_root_files`, and `edit_pulse/rules.rs` reads combined `TypeSyntax` root files + source-root prefixes, preserving Rust binary/build behavior and TS/JS/Python/`tests/` edit-pulse discovery while rooting standalone Python/Bash executables.'
status: planned
subtasks:
  - subtask_ref: migrate-liveness-and-delete-rust-hardcodes
    title: "Root Executable units in Liveness, migrate liveness/nodes.rs and edit_pulse/rules.rs to TypeSyntax root-file owners, and remove all hardcoded Rust entry checks (incl. facts.rs:82,277) from db/"
  - subtask_ref: entry-root-parity-tests
    title: "Add cross-language entry-root parity tests for Rust, Python, Bash, and HTML executables vs importable libraries"
```

- **Wave**: `1` | **Budget**: `~170` net production LOC. Escalate before `~260`.

### task: escaping-inline-callable-liveness

```yaml
task_ref: escaping-inline-callable-liveness
target: "Emit owner-to-inline-callable References/Calls edges for escaping value-position closures and IIFEs across all languages, and delete the hardcoded Python '<lambda>' check in liveness/graph.rs"
contract_revision: 1
depends_on:
  - entry-roots-from-program-units
tags:
  - default
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/programming/typescript/mod.rs
  - crates/acdd-index/src/db/traversal/liveness/
  - tests/languages/
  - tests/query_context/
invariants:
  - 'INV-INLINE-CALLABLE-OWNER-LIVENESS: Escaping inline callables (arguments, IIFEs, returns, non-local assignments, containers) inherit liveness strictly from their lexical owner; unused locals and closures inside dead owners stay dead.'
acceptance_criteria:
  - 'AC-3: GIVEN JS/HTML `addEventListener` arrows, IIFEs, Python lambdas, unreferenced local arrow functions, and callbacks inside dead outer functions, THEN live escaping closures and their callees are live while unused locals and dead-owner closures stay reported.'
status: planned
subtasks:
  - subtask_ref: value-position-inline-callable-and-iife-edges
    title: "Emit owner->inline-callable edges for escaping value-position closures and IIFEs and remove hardcoded '<lambda>' bypass in liveness/graph.rs"
  - subtask_ref: escaping-callable-liveness-tests
    title: "Add positive and negative escaping-callable liveness tests across JS, HTML, and Python"
```

- **Wave**: `2` | **Budget**: `~170` net production LOC. Escalate before `~260`.

### task: docs-and-live-corpus-gate

```yaml
task_ref: docs-and-live-corpus-gate
target: "Document ProgramUnitLinkage and escaping-callable liveness in docs/reference/languages.md and verify live-corpus metrics across pinned omarchy, mempalace, sibling repos, and contextunity-acdd"
contract_revision: 1
depends_on:
  - escaping-inline-callable-liveness
tags:
  - default
scope:
  - scripts/
  - docs/reference/languages.md
  - ROADMAP.md
invariants:
  - 'INV-INLINE-CALLABLE-OWNER-LIVENESS: Live-corpus verification confirms 0 false dead_tails on argument-position callbacks/IIFEs without hiding dead named functions.'
acceptance_criteria:
  - 'AC-4: GIVEN live-corpus run on pinned `omarchy`, `mempalace`, sibling repos, and `contextunity-acdd`, THEN Omarchy anonymous callback/IIFE dead_tails = 0, retained dead helpers stay reported, and `contextunity-acdd` = 0 findings.'
status: planned
subtasks:
  - subtask_ref: docs-and-ls023-corpus-run
    title: "Update docs/reference/languages.md and record LS-023 live-corpus verification metrics"
```

- **Wave**: `3` | **Budget**: `~30` net production LOC. Escalate before `~80`.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, `cargo test --workspace --all-targets`, plus `./scripts/verify-live-corpus.sh --milestone LS-023`.
