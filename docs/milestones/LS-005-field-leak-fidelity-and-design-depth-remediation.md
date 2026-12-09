---
id: LS-005-field-leak-fidelity-and-design-depth-remediation
title: "Cross-type field_leak indexer fidelity and design-depth baseline remediation"
doc_type: contract
status: planned
depends_on:
  - LN-003-rule-evals-builtin-pack-and-rule-catalog
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/architecture/modularity.md
  - docs/milestones/LS-005-field-leak-fidelity-and-design-depth-remediation.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-FIELD-LEAK-CROSS-TYPE-FIDELITY: Cross-type field writes, mutable borrows, and indexed/interior-mutability mutations emit `EdgeKind::Mutates` edges in `crates/acdd-index` so `arch.design_depth.field_leak` enforces encapsulation across real workspaces.'
  - 'INV-ZERO-ALLOW-BASELINE: After `LN-003` rule calibration and `LS-005` remediation, `.acdd/lint/allow.yaml` is empty and `acdd lint --categories all` reports zero errors and zero unresolved structural warnings across owned crates.'
  - 'INV-TEMPDIR-OWNERSHIP-COMPLETE: All non-owner `#[cfg(test)]` `ScopedTempDir` filesystem tests are relocated to canonical `tests/` integration binaries and `ARCH-TEMPDIR-SINGLE-OWNER` forbids `ScopedTempDir` in non-owner `crates/**/src` modules.'
acceptance_criteria:
  - 'AC-01: GIVEN fixtures in Rust, Python, and TypeScript where an external function writes, mutably borrows, or mutates a struct/class field, WHEN `acdd build` and `acdd lint --categories arch` run, THEN `EdgeKind::Mutates` edges are emitted and `arch.design_depth.field_leak` flags external mutations while excluding own-type methods.'
  - 'AC-02: GIVEN the 3 `tangle` SCCs, 4 `wide_directory` folders, 36 `dead_tails`, and 8 `duplicates` warnings, WHEN `remediate-tangles-wide-dirs-and-dead-tails` completes, THEN all four categories report 0 violations across the workspace.'
  - 'AC-03: GIVEN the 91 baselined `shallow_module` entries, `syntax.file_prod_lines_exceeded` / `syntax.intra_crate_type_homonym` warnings, and ~15 `LN-001` `ScopedTempDir` modules in `crates/**/src`, WHEN `remediate-shallow-modules-syntax-and-tempdir` completes, THEN `.acdd/lint/allow.yaml` is empty, `acdd lint --categories all` passes with 0 errors, and `ARCH-TEMPDIR-SINGLE-OWNER` passes workspace-wide.'
required_skills:
  - acdd
  - contract-planning
  - code-quality
  - test-suite-rules
  - agent-instructions
---

# LS-005: Cross-type `field_leak` indexer fidelity and design-depth baseline remediation

Promotes the post-`LN-002` remediation plan into an execution milestone immediately after [LN-003](archive/LN-003-rule-evals-builtin-pack-and-rule-catalog.md) (closing `v0.9.0` before `v0.10.0`): first complete cross-type `EdgeKind::Mutates` extraction in `crates/acdd-index`, then burn down all `allow.yaml` baseline entries, structural warnings, and `LN-001` `ScopedTempDir` carry-overs across the workspace.

## Tasks in this milestone

### task: cross-type-field-leak-mutates-extraction

```yaml
task_ref: cross-type-field-leak-mutates-extraction
target: "Emit EdgeKind::Mutates edges for cross-type field writes, &mut field borrows, and indexed/interior-mutability mutations across crates/acdd-index/src/languages/ and linker/ so arch.design_depth.field_leak enforces real encapsulation"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/lint/design_depth/
  - tests/languages/
  - tests/linker/
  - tests/query_context/
status: planned
```

- **Wave**: `0` | **Budget**: `~450` net prod LOC.

### task: remediate-tangles-wide-dirs-and-dead-tails

```yaml
task_ref: remediate-tangles-wide-dirs-and-dead-tails
target: "Break the 3 tangle SCCs, reorganize the 4 wide_directory folders, and resolve all 36 dead_tails and 8 duplicates warnings"
contract_revision: 1
depends_on:
  - cross-type-field-leak-mutates-extraction
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-state/src/
  - tests/
status: planned
```

- **Wave**: `1` | **Budget**: `~500` net prod LOC.

### task: remediate-shallow-modules-syntax-and-tempdir

```yaml
task_ref: remediate-shallow-modules-syntax-and-tempdir
target: "Deepen genuine shallow modules, empty .acdd/lint/allow.yaml, split oversized syntax files, disambiguate intra-crate type homonyms, relocate ~15 ScopedTempDir test modules out of crates/**/src, and tighten ARCH-TEMPDIR-SINGLE-OWNER"
contract_revision: 1
depends_on:
  - cross-type-field-leak-mutates-extraction
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - tests/
status: planned
```

- **Wave**: `1` | **Budget**: `~500` net prod LOC.
