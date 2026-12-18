---
id: LS-009-strict-lint-zero-debt-and-error-enforcement
title: "Strict lint zero-debt remediation and error-level enforcement"
doc_type: contract
status: planned
depends_on:
  - AR-010-lint-crate-and-subsystem-registry
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-spec/src/
  - crates/acdd-index/
  - crates/acdd-state/src/
  - crates/acdd-state/tests/
  - src/
  - tests/
  - .acdd/lint/
  - docs/
  - ROADMAP.md
  - CHANGELOG.md
  - docs/milestones/LS-009-strict-lint-zero-debt-and-error-enforcement.md
invariants:
  - 'INV-ZERO-LINT-DEBT: After this milestone closes, `acdd lint --categories all` reports 0 errors and 0 warnings across the entire workspace, `.acdd/lint/allow.yaml` holds `entries: []`, and no ratchet exemption or `severity: warn` downgrade masks a strict lint rule.'
  - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every oversized file or directory decomposition splits along cohesive domain seams without introducing pass-through wrappers, helper shredding, or compatibility re-export shims.'
acceptance_criteria:
  - 'AC-01: GIVEN the 59 `arch.design_depth.field_leak` warnings, 1 `arch.design_depth.tangle`, 1 `syntax.cognitive_complexity_exceeded` (`crates/acdd-index/build.rs`), and remaining `arch.design_depth.wide_directory` warnings after `AR-010`, WHEN `remediate-field-leaks-tangle-and-dirs` completes, THEN all four rules report 0 warnings workspace-wide without adding `allow.yaml` entries.'
  - 'AC-02: GIVEN the 23 `syntax.file_prod_lines_exceeded` files (>1000 prod LOC), 5 `duplicates.reuse_hint` warnings, and unpoliced `file_role = test` monoliths/clones, WHEN `remediate-oversized-files-and-test-hygiene` completes, THEN every production file sits at `<= 1000` prod LOC along domain seams, `duplicates.reuse_hint` reports 0 warnings, and built-in `syntax.test_file_lines_exceeded` (`<= 1500` lines) plus block-level `duplicates` on `file_role = test` report 0 violations.'
  - 'AC-03: GIVEN ~176 over-exposed `pub` items in `crates/*/src/` with zero cross-crate callers, the 30 `.acdd/lint/allow.yaml` baseline entries (`29` `shallow_module`, `1` `wide_directory`), and warn-level / ratchet settings in `.acdd/lint/{design_depth,zones}.yaml`, WHEN `over-wide-visibility-and-strict-error-enforcement` completes, THEN built-in `arch.design_depth.over_wide_visibility` narrows intra-package/intra-module symbols to `pub(crate)`/private with 0 warnings, `.acdd/lint/allow.yaml` has `entries: []`, all strict design-depth and structural rules are enforced at `severity: error` (`max_file_prod_lines_error: 1000`, `max_test_file_lines: 1500`, `max_test_function_lines: 500`, `max_cognitive_complexity_ceiling: 20`), and `acdd lint --categories all` reports `0` errors and `0` warnings.'
  - 'AC-04: GIVEN test callables of unbounded length and `syntax.weakened_assertion` still at `warn`, WHEN `remediate-oversized-files-and-test-hygiene` and `over-wide-visibility-and-strict-error-enforcement` complete, THEN built-in `syntax.test_function_lines_exceeded` (default ceiling `500` lines; `end_line - start_line` over indexed callables with `classification = test`; language-agnostic, no control-flow regex heuristics) reports 0 violations and `syntax.weakened_assertion` is promoted to `severity: error` under strict mode with 0 violations.'
required_skills:
  - acdd
  - code-quality
---

# LS-009: Strict lint zero-debt remediation and error-level enforcement

After `v0.9.1` (`LN-004`, `LS-005`, `LN-005`, `AR-008`, `AR-009`, `LS-007`) and `AR-010`, the workspace sits at `0` lint errors, `92` warnings (59 `field_leak`, 23 `file_prod_lines_exceeded`, 5 `reuse_hint`, 3 `wide_directory` of which `acdd-core/src` clears in `AR-010`, 1 `tangle`, 1 `build.rs` cognitive complexity), and `30` `.acdd/lint/allow.yaml` baseline entries (`29` `shallow_module`, `1` `wide_directory`). This milestone burns every remaining warning, ratchet exemption, and allow-list entry to zero and promotes all strict structural and design-depth rules to `severity: error`.

## Tasks in this milestone

### task: remediate-field-leaks-tangle-and-dirs

```yaml
task_ref: remediate-field-leaks-tangle-and-dirs
target: "Encapsulate all remaining arch.design_depth.field_leak mutations behind owning struct methods/builders across 19 files, break the 4-function tangle in crates/acdd-index/src/linker/value_flow/evaluate.rs, decompose crates/acdd-index/build.rs::generate_profiles below cognitive complexity 20, and group crates/acdd-index/src/languages/{python,typescript} below the 15-entry wide_directory limit"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-spec/src/
  - crates/acdd-index/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - docs/
  - tests/
status: planned
```

- **Wave**: `0` | Partition across disjoint crate/module subtasks when touching >15 files.

### task: remediate-oversized-files-and-test-hygiene

```yaml
task_ref: remediate-oversized-files-and-test-hygiene
target: "Decompose all remaining >1000 prod-LOC files (crates/acdd-core/src/fs.rs is already split into crates/acdd-core/src/fs/{mod,executable_identity,path_primitives}.rs at <1000 prod LOC; including crates/acdd-index/src/languages/profile.rs, and multi_domain modules) below 1000 prod LOC along cohesive domain seams, resolve all 5 duplicates.reuse_hint warnings, and add built-in syntax.test_file_lines_exceeded (default 1500), syntax.test_function_lines_exceeded (default 500; end_line - start_line ceiling on classification = test callables), plus block-level duplicate checks across file_role = test with 0 violations"
contract_revision: 1
depends_on:
  - remediate-field-leaks-tangle-and-dirs
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-index/src/
  - crates/acdd-state/src/
  - crates/acdd-state/tests/
  - src/
  - .acdd/lint/
  - docs/
  - tests/
status: planned
```

- **Wave**: `1` | Partition across disjoint crate/module subtasks when touching >15 files; sweep `acdd-rule` blocks and doc links after any module split.

### task: over-wide-visibility-and-strict-error-enforcement

```yaml
task_ref: over-wide-visibility-and-strict-error-enforcement
target: "Ship language-agnostic arch.design_depth.over_wide_visibility (flagging non-entrypoint, non-package-facade public symbols whose inbound graph edges stay within the same file or package) and narrow all ~176 over-exposed pub items in crates/*/src/, eliminate all 30 .acdd/lint/allow.yaml entries to entries: [], remove remaining warn-band ratchets (max_file_prod_lines_error: 1000, max_test_file_lines: 1500, max_test_function_lines: 500, max_cognitive_complexity_ceiling: 20), and promote all strict design-depth and structural rules to severity: error with 0 errors and 0 warnings across acdd lint --categories all"
contract_revision: 1
depends_on:
  - remediate-oversized-files-and-test-hygiene
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-spec/src/
  - crates/acdd-index/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - docs/
  - tests/
  - ROADMAP.md
  - CHANGELOG.md
status: planned
```

- **Wave**: `2` | Ends with `acdd lint --categories all` reporting `0` errors, `0` warnings, and `.acdd/lint/allow.yaml` containing `entries: []`.
