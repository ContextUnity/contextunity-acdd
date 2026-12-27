---
id: LS-022-file-identity-and-shebang-detection
title: "Single-owner file identity: shebang detection, filenames, content claims, and persisted language SSOT"
spec: contract
status: cancelled
cancellation_reason: "superseded by CODE-002"
depends_on:
  - PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/ast/visitor/
  - crates/acdd-index/src/docs/mod.rs
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/reader/mod.rs
  - crates/acdd-index/src/scanner/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/db/
  - src/state_bridge/
  - .acdd/lint/rules.yaml
  - scripts/
  - tests/core/
  - tests/languages/
  - tests/query_context/
  - tests/incremental/
  - docs/reference/languages.md
  - docs/reference/configuration.md
  - ROADMAP.md
  - docs/milestones/LS-022-file-identity-and-shebang-detection.md
invariants:
  - 'INV-FILE-IDENTITY-SINGLE-OWNER: One `languages::detect` function determines file language from `(path, head_bytes, overrides)` in deterministic precedence: configured override -> file extension (refined by registered dialect content claims for that extension, reading bounded head bytes when the extension has registered dialect claims) -> profile-declared `filenames()` -> profile-declared `interpreters()` parsed from `#!` (including `env` and `env -S` forms) -> fallback content claims. No interpreter table lives in `scanner/`.'
  - 'INV-PERSISTED-LANGUAGE-SSOT: After scan/ingest, persisted `files.language` (resolved via `languages::by_id`) is the sole language source for indexed files across linkers, `ast/visitor/special_case.rs`, `languages/{dependency_registry/registry.rs,types/path_any.rs}`, lint evaluators, and `state_bridge`; unindexed live-disk/git-baseline/eval readers (`reader/mod.rs`, `edit_pulse/`, `eval.rs`, `cognitive.rs`, `duplicates/baseline.rs`) call `languages::detect(path, bytes, ...)`; non-file Markdown token checks (`docs/mod.rs::is_rule_id_ref`) use an explicit extension predicate; and `languages::for_path` is confined behind an `.acdd/lint/rules.yaml` rule so extensionless shebang scripts never silently lose their language downstream.'
acceptance_criteria:
  - 'AC-1: GIVEN extensionless scripts with `#!/bin/bash`, `#!/usr/bin/env bash`, `#!/usr/bin/env -S python3 -u`, `#!/bin/sh` / `ash`, and `#!/usr/bin/env node`, PLUS a `.sh` file with a `#!/usr/bin/env python3` shebang, a dialect-claim extension test verifying head-byte dialect refinement runs AFTER extension selection, and an unprofiled `#!/usr/bin/env perl` script, WHEN indexed cold and updated via `acdd delta`, THEN all supported shebang scripts are indexed with the exact profile language, precedence (`override` -> `extension + dialect claim` -> `filenames` -> `shebang`) matches the documented contract, and `perl` is reported cleanly under unprofiled files without error. Proof: detector unit/integration and cold-vs-delta parity tests.'
  - 'AC-2: GIVEN an extensionless Python or Bash script indexed via shebang, WHEN `acdd_read`, `code_map_inspect`, `acdd lint` (`cognitive`, `production_paths`, `syntax`), and `state_bridge` (`seam.rs`) inspect it, THEN all read its persisted `files.language` identically to a `.py`/`.sh` file, AND an `.acdd/lint/rules.yaml` guard prevents new `languages::for_path` leaks on indexed paths. Proof: downstream consumer parity tests and `acdd lint --categories all`.'
  - 'AC-3: GIVEN live-corpus verification on pinned `omarchy @ 28a6604f0537141304416775c67f97e2240bd0c8` (plus `mempalace`, `contextunity-erp`, `grid-view-spec`, `contextunity`, `traverse-pim`, and `contextunity-acdd`), WHEN run, THEN at least `791 / 792` Omarchy extensionless scripts (`bin/omarchy-*`, `bash`/`python3`/`ash`) are indexed with accurate languages, zero regressions occur on sibling repos, and `contextunity-acdd` stays at 0 findings. Proof: live-corpus verification report and full workspace gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LS-022: Single-owner file identity: shebang detection, filenames, content claims, and persisted language SSOT

In Omarchy, `751 / 751` core CLI scripts under `bin/omarchy-*` (and `792` tracked extensionless scripts total) have `0.0%` index coverage because `languages::for_path` returns `None` whenever `path.extension()` is absent. Furthermore, 43 `for_path` occurrences across 28 files (39 non-definition, non-test call sites across 26 files — spanning indexed DB/linker/lint/state_bridge consumers, unindexed live-disk/git-baseline/eval readers, and one Markdown backtick-token heuristic in `docs/mod.rs:144`) re-derive language from `path` alone, which would silently drop shebang-detected files even after fixing the scanner.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0009](../../../adr/0009-incremental-delta-and-transitive-relinking.md) | Cold build and `acdd delta` (including changing a script's `#!` line) MUST agree on detected language. |
| [ADR 0011](../../../adr/0011-language-linkers-and-framework-manifests.md) | Profiles declare `interpreters()`, `filenames()`, and dialect content claims; `scanner/` holds zero language names (`INV-SHARED-CODE-LANGUAGE-FREE`). |
| [PF-012](../PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db.md) | Reuses the single admission file handle in `scanner/` so bounded head-byte sniffing adds zero extra file opens. |

Protected-path authorization: Task 2 explicitly updates `.acdd/lint/rules.yaml` to add the `languages::for_path` confinement rule.

## Tasks in this milestone

### task: language-detector-single-owner

```yaml
task_ref: language-detector-single-owner
target: "Implement one languages::detect owner using profile-declared interpreters(), filenames(), and extension-refining dialect content claims plus configured overrides, reading bounded head bytes inside PF-012 admission when extension is missing or has registered dialect claims"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/scanner/
  - crates/acdd-index/src/pipeline/
  - tests/core/
  - tests/languages/
  - tests/incremental/
invariants:
  - 'INV-FILE-IDENTITY-SINGLE-OWNER: `languages::detect` is the sole language classifier; profiles own `interpreters()`, `filenames()`, and content claims.'
acceptance_criteria:
  - 'AC-1: GIVEN extensionless `bash`/`python3`/`node`/`ruby`/`ash` shebang scripts (including `env` and `env -S`), precedence cases, and delta edits changing a shebang line, THEN cold and delta builds classify every file accurately.'
status: planned
subtasks:
  - subtask_ref: profile-interpreters-and-detect-owner
    title: "Add interpreters()/filenames()/content_claim hooks on LanguageProfile and implement languages::detect with env/-S shebang parsing"
  - subtask_ref: scanner-head-sniff-and-delta-parity
    title: "Wire bounded head-byte sniffing into scanner admission and add unit + cold/delta parity tests"
```

- **Wave**: `0` | **Budget**: `~230` net production LOC. Escalate before `~320`.

### task: persisted-language-as-identity

```yaml
task_ref: persisted-language-as-identity
target: "Migrate all production languages::for_path call sites appropriately (persisted files.language + by_id for indexed files in db/, linker/, ast/visitor/special_case.rs, languages/{dependency_registry/registry.rs,types/path_any.rs}, state_bridge/; languages::detect for live-disk/baseline/eval readers in reader/mod.rs, edit_pulse, eval.rs, cognitive.rs, duplicates/baseline.rs; pure extension predicate for docs/mod.rs:144 Markdown token check) and enforce confinement with an .acdd/lint/rules.yaml rule"
contract_revision: 1
depends_on:
  - language-detector-single-owner
tags:
  - default
scope:
  - crates/acdd-index/src/ast/visitor/
  - crates/acdd-index/src/docs/mod.rs
  - crates/acdd-index/src/languages/mod.rs
  - crates/acdd-index/src/languages/dependency_registry/registry.rs
  - crates/acdd-index/src/languages/types/path_any.rs
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/reader/mod.rs
  - crates/acdd-index/src/db/
  - src/state_bridge/
  - .acdd/lint/rules.yaml
  - tests/query_context/
invariants:
  - 'INV-PERSISTED-LANGUAGE-SSOT: Indexed-file consumers read persisted `files.language` via `by_id`; `for_path` is confined by `.acdd/lint/rules.yaml`.'
acceptance_criteria:
  - 'AC-2: GIVEN extensionless shebang scripts, THEN readers, linkers, lint evaluators (`cognitive`, `production_paths`, `syntax`), and `state_bridge` resolve their language identically to extension-bearing files, and `acdd lint --categories all` passes with 0 findings.'
status: planned
subtasks:
  - subtask_ref: migrate-for-path-to-persisted-language
    title: "Migrate indexed-file callers to files.language + by_id, live-disk/baseline/eval readers to languages::detect, and docs/mod.rs:144 to an extension predicate"
  - subtask_ref: confine-for-path-rule-and-tests
    title: "Add .acdd/lint/rules.yaml confinement guard and extensionless downstream consumer tests"
```

- **Wave**: `1` | **Budget**: `~110` net production LOC. Escalate before `~180`.

### task: docs-and-live-corpus-gate

```yaml
task_ref: docs-and-live-corpus-gate
target: "Document shebang/file-identity precedence in docs/reference/{languages,configuration}.md and run live-corpus verification confirming >= 791/792 Omarchy extensionless scripts are indexed"
contract_revision: 1
depends_on:
  - persisted-language-as-identity
tags:
  - default
scope:
  - scripts/
  - docs/reference/languages.md
  - docs/reference/configuration.md
  - ROADMAP.md
invariants:
  - 'INV-FILE-IDENTITY-SINGLE-OWNER: Documentation and live-corpus expectations match the shipped detection precedence.'
acceptance_criteria:
  - 'AC-3: GIVEN live-corpus verification on pinned `omarchy`, sibling repos, and `contextunity-acdd`, THEN `>= 791 / 792` Omarchy extensionless scripts are indexed cleanly with zero regressions elsewhere.'
status: planned
subtasks:
  - subtask_ref: docs-and-ls022-corpus-run
    title: "Update docs/reference/{languages,configuration}.md and record LS-022 live-corpus verification metrics"
```

- **Wave**: `2` | **Budget**: `~30` net production LOC. Escalate before `~80`.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, `cargo test --workspace --all-targets`, plus `./scripts/verify-live-corpus.sh --milestone LS-022`.
