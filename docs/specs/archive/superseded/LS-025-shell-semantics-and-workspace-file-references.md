---
id: LS-025-shell-semantics-and-workspace-file-references
title: "Declarative workspace path expressions, shell source closure, and loader/subprocess file targets"
spec: contract
status: cancelled
cancellation_reason: "superseded by CODE-003"
depends_on:
  - LS-021-parser-runtime-025-and-grammar-fidelity
  - LS-023-program-units-entry-roots-and-escaping-callables
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/traversal/liveness/
  - crates/acdd-index/src/db/lint/hygiene/production_paths.rs
  - scripts/
  - tests/languages/
  - tests/query_context/
  - docs/reference/languages.md
  - ROADMAP.md
  - docs/milestones/LS-025-shell-semantics-and-workspace-file-references.md
invariants:
  - 'INV-PATH-EXPR-SINGLE-RESOLVER: One language-free path-expression model (`PathAnchor::{ScriptDir, Unknown}`, parent steps, literal segments, plus one-step local constant propagation, persisted on `Reference` in `models/types/reference.rs` and binary codecs `typed_facts/binary.rs` + `typed_facts/string_table.rs` with a `LOCAL_FACTS_BINARY_MAGIC` bump) declared via profile syntax data resolves in one linker owner: anchored expressions resolve exactly, unanchored expressions resolve only on unique indexed-file suffix (lower confidence), and zero/ambiguous matches emit `Unresolved(DynamicPath)` — never silently dropped.'
  - 'INV-DYNAMIC-IMPORT-NEVER-DROPPED: Shell `source` / `.` statements containing `$` (`source "$(dirname "${BASH_SOURCE[0]}")/base-test.sh"`, `source "$ROOT/lib.sh"`) emit path-expression import facts instead of returning early.'
  - 'INV-SHELL-EXTERNAL-REQUIRES-NO-WORKSPACE-CANDIDATE: In shell command resolution, a command resolves in strict precedence: function visible via transitive `source` closure -> unique workspace `Executable` unit by basename -> shell builtin -> closed-world `External` command (only when zero workspace candidate exists).'
acceptance_criteria:
  - 'AC-1: GIVEN Bash scripts sourcing helpers via `source "$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)/base-test.sh"`, `source "$(dirname "$0")/util.sh"`, `ROOT=...; source "$ROOT/common.sh"`, and `. ./sh/base.sh`, PLUS Python `Path(__file__).parents[1] / "bin" / "tool"` and JS `path.join(__dirname, "bridge.py")`, WHEN indexed, THEN anchored expressions resolve to their exact target modules, ambiguous unanchored suffixes emit `Unresolved(DynamicPath)` (never silently dropped), and Bash functions from sourced files resolve across the transitive `source` closure. Proof: path-expression and shell-source tests.'
  - 'AC-2: GIVEN Bash scripts invoking sourced functions, workspace `Executable` scripts (`bin/omarchy-*`), shell builtins, and external system commands (`sudo`, `jq`, `systemctl`, `pacman`), WHEN indexed, THEN sourced functions and workspace `Executable` scripts link via proven edges, builtins resolve cleanly, and external commands classify as `External` (leaving Resolution Health honestly) ONLY when no workspace candidate exists. Proof: shell command resolution matrix.'
  - 'AC-3: GIVEN dynamic source loaders (`SourceFileLoader` loading `bin/omarchy-network-captive-dns`), workspace-targeting subprocess CLI/hook tests (MemPalace shell hook / plugin manifest / README-claim tests, Python `subprocess.run` invoking workspace scripts, Python `exec()` loading sibling fragments), AND negative fixtures (`exec("x=1")`, JS `child_process.exec("echo hi")`, Rust `Command::new("true")`, `assert_eq!(1, 1)`), WHEN `syntax.test_without_production_path` runs, THEN tests referencing a resolved workspace production file pass while ALL negative fixtures stay reported. Proof: `production_paths` positive and negative corpus.'
  - 'AC-4: GIVEN a Wave 2 Omarchy corpus check that still shows material dead_tails/test-reach gaps from multi-language shell heredocs (`node <<JS` or `python3 - <<PY` importing workspace modules), WHEN gated Task 4 runs (otherwise cleanly skipped/cancelled per kill criterion), THEN heredoc bodies extract guest references through a shared byte-preserving `EmbeddedRegion` owner in `ast/`. Proof: heredoc extraction test (or recorded kill-criterion skip).'
  - 'AC-5: GIVEN live-corpus verification on pinned `omarchy @ 28a6604f0537141304416775c67f97e2240bd0c8`, `mempalace @ 2b8b2a3199b35f569d161aab4f83e057a9d9c3b5`, sibling repos, and `contextunity-acdd`, WHEN run, THEN Omarchy Bash `fail`/`pass` unresolved rows drop `11,803 -> 0`, Bash non-external Resolution Health rises from `59.8%` to `>= 90%`, `test_captive_dns.py` `test_without_production_path` drops `4 -> 0`, MemPalace cross-artifact shell/hook/manifest tests drop to `0` FPs, and `contextunity-acdd` stays at 0 findings. Proof: live-corpus verification report and full workspace gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LS-025: Declarative workspace path expressions, shell `source` closure, and loader/subprocess file targets

Empirical profiling of `omarchy` (`17,973` Bash `no_lexical_candidate` rows) and `mempalace` (`407` `test_without_production_path` findings, `161` in five cross-artifact shell/README/manifest test files) proved that four seemingly unrelated issues share one missing primitive — **workspace file references from path expressions**:

1. **65.7% (`11,803`) of Omarchy Bash unresolved calls** are `fail` and `pass` defined in `test/shell.d/base-test.sh`, loaded via `source "$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)/base-test.sh"`. `bash.rs::extract_imports` currently returns early whenever a `source` path contains `$`, dropping the import silently; and there is no Bash `LanguageLinker` computing transitive `source` closures or distinguishing workspace executables (`bin/omarchy-*`) from external system commands (`sudo`, `jq`, `systemctl`).
2. **Dynamic source loaders & subprocess/cross-artifact tests** (`test_captive_dns.py` calling `SourceFileLoader(..., Path(__file__).parents[1] / "bin" / "omarchy-network-captive-dns")`, MemPalace Python tests running shell hooks via `subprocess.run`, and Python `exec()` fragment loaders) construct paths to workspace files. Resolving those path expressions to target module nodes gives a sound, language-filtered, workspace-evidence-backed production path without weakening `test_without_production_path` on `exec("x=1")`, `child_process.exec("echo hi")`, or `Command::new("true")`.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0011](../../../adr/0011-language-linkers-and-framework-manifests.md) | Anchor tokens (`BASH_SOURCE`, `$0`, `__file__`, `__dirname`) and path-join operators are declared as profile data; the path-expression resolver lives once in `crates/acdd-index/src/linker/`. |
| [LS-021](LS-021-parser-runtime-025-and-grammar-fidelity.md) | Provides `tree-sitter-bash 0.25.1` and `GrammarFidelity` gap spans. |
| [LS-023](LS-023-program-units-entry-roots-and-escaping-callables.md) | Provides `ProgramUnitLinkage::Executable` targeted by Bash command resolution. |

Note on local-facts encoding: persisting path-expression payloads on `Reference` (`models/types/reference.rs` + binary codecs `typed_facts/binary.rs` and `typed_facts/string_table.rs`) bumps `LOCAL_FACTS_BINARY_MAGIC` in `crates/acdd-index/src/typed_facts/mod.rs`. Gated Task 4 (`heredoc-embedded-regions`) reuses `EmbeddedRegion` in `ast/` if `LS-024` has already landed, or introduces/generalizes the shared `EmbeddedRegion` seam directly in `ast/` without blocking `LS-025` behind Lua/QML.

## Tasks in this milestone

### task: path-expression-facts-and-resolver

```yaml
task_ref: path-expression-facts-and-resolver
target: "Add declarative path-expression extraction (ScriptDir/Unknown anchor, parent steps, literal segments, one-step local constant propagation) for Bash, Python, and JS/TS plus one shared linker path resolver emitting Unresolved(DynamicPath) on unresolvable/ambiguous paths"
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
  - crates/acdd-index/src/linker/
  - tests/languages/
invariants:
  - 'INV-PATH-EXPR-SINGLE-RESOLVER: One linker owner resolves anchored and unique-suffix unanchored path expressions across Bash, Python, and JS/TS without dropping dynamic paths.'
  - 'INV-DYNAMIC-IMPORT-NEVER-DROPPED: Bash `source`/`.` paths containing `$` emit path-expression import facts.'
acceptance_criteria:
  - 'AC-1: GIVEN Bash `$(dirname "${BASH_SOURCE[0]}")`, `$(dirname "$0")`, `$ROOT/...`, `. ./sh/base.sh`, Python `Path(__file__).parents[1] / ...`, and JS `path.join(__dirname, ...)`, THEN anchored paths resolve exactly and ambiguous unanchored paths emit `Unresolved(DynamicPath)`.'
status: planned
subtasks:
  - subtask_ref: path-expr-syntax-and-extractor
    title: "Declare path anchor/operator syntax per profile and extract PathExpr facts (with one-step local constant propagation)"
  - subtask_ref: shared-path-expr-linker-resolver
    title: "Implement single linker path-expression resolver and UnresolvedReason::DynamicPath with cross-language tests"
```

- **Wave**: `0` | **Budget**: `~320` net production LOC. Escalate before `~430`.

### task: shell-source-closure-and-command-resolution

```yaml
task_ref: shell-source-closure-and-command-resolution
target: "Implement Bash transitive source closure and strict command resolution precedence (sourced function -> unique workspace Executable unit -> shell builtin -> closed-world External command)"
contract_revision: 1
depends_on:
  - path-expression-facts-and-resolver
tags:
  - default
scope:
  - crates/acdd-index/src/languages/programming/bash.rs
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/traversal/liveness/
  - tests/languages/
  - tests/query_context/
invariants:
  - 'INV-SHELL-EXTERNAL-REQUIRES-NO-WORKSPACE-CANDIDATE: Shell commands classify as `External` strictly when no visible sourced function and no workspace `Executable` unit matches.'
acceptance_criteria:
  - 'AC-2: GIVEN Bash scripts sourcing transitive helpers, invoking `bin/omarchy-*` executables, shell builtins, and system commands (`sudo`, `jq`, `systemctl`), THEN sourced functions and workspace executables link with proven edges and system commands classify as `External`.'
status: planned
subtasks:
  - subtask_ref: bash-source-closure-and-linker
    title: "Build transitive Bash source graph and workspace Executable command resolution in linker/"
  - subtask_ref: shell-command-resolution-tests
    title: "Add shell source-closure, workspace-executable, builtin, and external-command matrix tests"
```

- **Wave**: `1` | **Budget**: `~300` net production LOC. Escalate before `~400`.

### task: loader-and-subprocess-file-targets

```yaml
task_ref: loader-and-subprocess-file-targets
target: "Wire dynamic source loaders (SourceFileLoader, importlib, Python exec fragment paths), workspace-targeting subprocess CLI invocations, and workspace-file test subjects onto the shared path-expression resolver so production_paths.rs passes workspace-targeted tests while still flagging negative fixtures"
contract_revision: 1
depends_on:
  - shell-source-closure-and-command-resolution
tags:
  - default
scope:
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/programming/python/
  - crates/acdd-index/src/languages/programming/typescript/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/traversal/liveness/
  - crates/acdd-index/src/db/lint/hygiene/production_paths.rs
  - tests/query_context/
invariants:
  - 'INV-PATH-EXPR-SINGLE-RESOLVER: Language-filtered dynamic loader, `exec`, and subprocess test boundaries require resolved workspace file evidence (never leaking `exec` across languages or masking `exec("x=1")`, JS `child_process.exec("echo hi")`, or `Command::new("true")`).'
acceptance_criteria:
  - 'AC-3: GIVEN `SourceFileLoader` loading `bin/omarchy-network-captive-dns`, Python subprocess tests invoking workspace shell hooks/scripts, Python `exec()` fragment packages, AND negative fixtures (`exec("x=1")`, JS `child_process.exec("echo hi")`, `Command::new("true")`, `assert_eq!(1, 1)`), THEN workspace-targeted tests pass and all negative fixtures stay reported.'
status: planned
subtasks:
  - subtask_ref: wire-loaders-subprocess-and-file-targets
    title: "Connect SourceFileLoader, language-filtered exec, and subprocess/file-subject tests to path-expression module edges in liveness and production_paths.rs"
  - subtask_ref: subprocess-and-loader-corpus-tests
    title: "Add positive and negative test_without_production_path corpus fixtures across Python, Bash, JS, and Rust"
```

- **Wave**: `2` | **Budget**: `~220` net production LOC. Escalate before `~320`.

### task: heredoc-embedded-regions

```yaml
task_ref: heredoc-embedded-regions
target: "Gated task (proceed only if Wave 2 Omarchy corpus check still shows material dead_tails/test-reach gaps from multi-language shell heredocs): extract Bash heredoc bodies targeting another indexed language (node/python3 <<'JS'|'PY') via the shared EmbeddedRegion owner"
contract_revision: 1
depends_on:
  - loader-and-subprocess-file-targets
tags:
  - default
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/programming/bash.rs
  - tests/languages/
  - tests/query_context/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Multi-language heredoc extraction reuses the shared `EmbeddedRegion` owner; kill criterion skips or cancels this task if Wave 2 corpus verification already clears the target threshold.'
acceptance_criteria:
  - 'AC-4: GIVEN a Bash test running `node <<JS` or `python3 - <<PY` importing a workspace module (when task is active per kill criterion), THEN the embedded region extracts guest references cleanly.'
status: planned
subtasks:
  - subtask_ref: bash-heredoc-embedded-regions
    title: "Evaluate Wave 2 corpus kill criterion and, if triggered, wire Bash heredoc guest regions through EmbeddedRegion with tests"
```

- **Wave**: `3` | **Budget**: `~250` net production LOC (0 if skipped by kill criterion). Escalate before `~340`.

### task: docs-and-live-corpus-gate

```yaml
task_ref: docs-and-live-corpus-gate
target: "Document path-expression resolution and shell source semantics in docs/reference/languages.md and verify live-corpus metrics on pinned omarchy, mempalace, sibling repos, and contextunity-acdd"
contract_revision: 1
depends_on:
  - heredoc-embedded-regions
tags:
  - default
scope:
  - scripts/
  - docs/reference/languages.md
  - ROADMAP.md
invariants:
  - 'INV-PATH-EXPR-SINGLE-RESOLVER: Live-corpus verification confirms Omarchy Bash resolution jump (`fail`/`pass` unresolved = 0) and MemPalace cross-artifact test precision.'
acceptance_criteria:
  - 'AC-5: GIVEN live-corpus run on pinned `omarchy`, `mempalace`, sibling repos, and `contextunity-acdd`, THEN Omarchy `fail`/`pass` unresolved = 0, Bash Resolution Health >= 90%, `test_captive_dns.py` = 0 findings, MemPalace cross-artifact hook tests = 0 FPs, and `contextunity-acdd` = 0 findings.'
status: planned
subtasks:
  - subtask_ref: docs-and-ls025-corpus-run
    title: "Update docs/reference/languages.md and record LS-025 live-corpus verification metrics"
```

- **Wave**: `4` | **Budget**: `~30` net production LOC. Escalate before `~80`.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, `cargo test --workspace --all-targets`, plus `./scripts/verify-live-corpus.sh --milestone LS-025`.
