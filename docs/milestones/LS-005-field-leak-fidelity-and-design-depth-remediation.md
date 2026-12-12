---
id: LS-005-field-leak-fidelity-and-design-depth-remediation
title: "Cross-type field_leak indexer fidelity and design-depth baseline remediation"
doc_type: contract
status: planned
depends_on:
  - LN-003-rule-evals-builtin-pack-and-rule-catalog
  - LN-004-file-domain-analysis-and-complexity-ceiling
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
  - docs/architecture/
  - docs/reference/
  - docs/adr/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
  - crates/acdd-spec/AGENTS.md
  - crates/acdd-state/AGENTS.md
  - src/AGENTS.md
  - docs/milestones/LS-005-field-leak-fidelity-and-design-depth-remediation.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-FIELD-LEAK-CROSS-TYPE-FIDELITY: Cross-type field writes, mutable borrows, and indexed/interior-mutability mutations emit `EdgeKind::Mutates` edges in `crates/acdd-index`, and Rust functions passed as values (function-pointer arguments) emit reference edges, so `arch.design_depth.field_leak` and `dead_tails` reflect real code across workspaces.'
  - 'INV-ZERO-ALLOW-BASELINE: After `LS-005` remediation, `.acdd/lint/allow.yaml` is empty and `acdd lint --categories all` reports zero errors; the only remaining structural warnings are the oversized `oversized_callables` files deferred to `LS-006`, the oversized `cohesive` files, and cognitive-complexity warnings owned by `LS-006`, each listed in a task receipt.'
  - 'INV-TEMPDIR-OWNERSHIP-COMPLETE: All non-owner `ScopedTempDir` test uses are relocated to canonical `tests/` integration binaries, and `ARCH-TEMPDIR-SINGLE-OWNER` forbids `ScopedTempDir` in `crates/**/src` and host `src/` except the test-support owner and the production users named as explicit exclusions.'
acceptance_criteria:
  - 'AC-01: GIVEN fixtures in Rust, Python, and TypeScript where an external function writes, mutably borrows, or mutates a struct/class field, WHEN `acdd build` and `acdd lint --categories arch` run, THEN `EdgeKind::Mutates` edges are emitted and `arch.design_depth.field_leak` flags external mutations while excluding own-type methods.'
  - 'AC-02: GIVEN the 3 baselined `tangle` SCCs, 4 baselined `wide_directory` folders plus the unbaselined `crates/acdd-index/src/db/lint`, 36 `dead_tails` (19 `unreachable`, 17 `phantom_tested`), and 8 `duplicates` (5 `reuse_hint`, 3 `similar`) warnings, WHEN `remediate-tangles-wide-dirs-and-dead-tails` completes, THEN all four categories report 0 violations across the workspace.'
  - 'AC-03: GIVEN the 90 live baselined `shallow_module` entries (plus 1 stale entry for `crates/acdd-index/src/db/lint/rules.rs`), 60 `syntax.file_prod_lines_exceeded` warnings at the 1000-line threshold (38 files above the 1200-line error ceiling), 12 `syntax.intra_crate_type_homonym` warnings, and 32 non-owner files using `ScopedTempDir` (7 in `acdd-core`, 9 in `acdd-index`, 8 in `acdd-state`, 9 in host `src/`; at least 7 are production users, not tests), WHEN `remediate-shallow-modules-and-homonyms` and `split-multi-domain-files-and-tempdir` complete, THEN every file that LN-004 classifies `multi_domain` is split along its reported clusters and is below 1000 lines, every file classified `oversized_callables` is listed in the task receipt and deferred to LS-006 rather than split by line count, every oversized file classified `cohesive` is listed in the receipt as a remaining warning rather than split by line count, test uses of `ScopedTempDir` move into canonical `tests/` binaries while its production users are named as explicit rule exclusions, no split introduces `shallow_module`, `pass_through`, or `wide_directory` warnings, `.acdd/lint/allow.yaml` is empty, `acdd lint --categories all` passes with 0 errors, and `ARCH-TEMPDIR-SINGLE-OWNER` matches `ScopedTempDir` as well as `std::env::temp_dir()` and passes workspace-wide.'
  - 'AC-04: GIVEN the 374 `arch.design_depth.pass_through` and 1 `arch.design_depth.test_only_param` warnings produced by the `LN-003` built-in rule pack, plus the new `arch.design_depth.field_leak` warnings surfaced by `cross-type-field-leak-mutates-extraction`, WHEN `triage-and-remediate-pass-through` completes, THEN every remaining wrapper that is a legitimate seam is excluded by a rule refinement proven with `examples:` fixtures through `acdd lint eval`, every other wrapper is inlined or deepened, every external field mutation is moved behind an own-type method or covered by `field_leak_guarded_types`, and all three rules report 0 warnings without an `allow.yaml` entry.'
  - 'AC-05: GIVEN the rule audit on `dev` after `LN-003` (37 `ARCH-PROOF-KIND-EXECUTION-ONLY-*` / `ARCH-STATE-CONTEXT-*` rules guarding deleted symbols, the dead `src/state_bridge/spec_domain/**` zone glob, the catalog id `duplicates.ast_clone` that no emitter produces while `duplicates.{exact,block,similar}` are absent, `docs.*` ids absent from the catalog, the missed qualified `regex::Regex::new` call, the unenforced `INV-WORKSPACE-SERVICES-SINGLE-OWNER` and `INV-DELTA-NO-SOURCE-IO`, the `test_only_param` false positive on `pub(super)`, and the `pass_through` invariant mismatch), WHEN `rule-catalog-hygiene-and-enforcement-gaps` completes, THEN every catalog id is emitted and every emitted id is catalogued, no repo rule guards a symbol or glob that no longer exists, the new rules ship with `fix:` hints and pass/fail `examples:` proven by `acdd lint eval`, and `--rule` help text matches its exact-rule-id behavior.'
required_skills:
  - acdd
  - contract-planning
  - code-quality
  - test-suite-rules
  - agent-instructions
---

# LS-005: Cross-type `field_leak` indexer fidelity and design-depth baseline remediation

Promotes the post-`LN-002` remediation plan into an execution milestone after [LN-004](archive/LN-004-file-domain-analysis-and-complexity-ceiling.md) in the `v0.9.1` lint-debt release: first complete cross-type `EdgeKind::Mutates` extraction in `crates/acdd-index`, then burn down all `allow.yaml` baseline entries, structural warnings, and `LN-001` `ScopedTempDir` carry-overs across the workspace, then triage the warnings reported by the `LN-003` built-in rule pack, and repair the rule catalog. Oversized files are split along domain seams using the [LN-004](archive/LN-004-file-domain-analysis-and-complexity-ceiling.md) classification (`INV-SPLIT-ALONG-DOMAIN-SEAMS`); cognitive-complexity debt belongs to [LS-006](LS-006-cognitive-complexity-staged-remediation.md).

Baseline measured on `dev` after `LN-003` with `acdd lint --categories all` and the file-size warning threshold at 800 lines: 0 errors and 522 warnings (97 more suppressed by `.acdd/lint/allow.yaml`, which holds 91 `shallow_module`, 4 `wide_directory`, and 3 `tangle` entries).

| Rule | Warnings | Task |
|---|---:|---|
| `arch.design_depth.pass_through` | 373 | `triage-and-remediate-pass-through` |
| `syntax.file_prod_lines_exceeded` | 92 at 800 lines; 63 at the new 1000-line threshold (38 above 1200) | `split-multi-domain-files-and-tempdir` |
| `dead_tails.unreachable` / `dead_tails.phantom_tested` | 19 / 17 | `remediate-tangles-wide-dirs-and-dead-tails` |
| `syntax.intra_crate_type_homonym` | 12 | `remediate-shallow-modules-and-homonyms` |
| `duplicates.reuse_hint` / `duplicates.similar` | 5 / 3 | `remediate-tangles-wide-dirs-and-dead-tails` |
| `arch.design_depth.test_only_param` | 1 | `triage-and-remediate-pass-through` |
| `arch.design_depth.field_leak` | 0 today; new warnings appear once Wave 0 emits `Mutates` edges | `triage-and-remediate-pass-through` |
| `syntax.cognitive_complexity_exceeded` | 0 reported; 521 hidden by the Git-baseline ratchet | LN-004 (ceiling), LS-006 (remediation) |

The rule audit also found catalog and enforcement defects that report no warnings: 37 repo rules (re-measured on `dev` after LN-004; each must be checked against live symbols) guard deleted symbols, the `duplicates` catalog id does not match the emitted ids, and two architecture invariants have no enforcing rule. `rule-catalog-hygiene-and-enforcement-gaps` owns them.

## Tasks in this milestone

### task: cross-type-field-leak-mutates-extraction

```yaml
task_ref: cross-type-field-leak-mutates-extraction
target: "Emit EdgeKind::Mutates edges for cross-type field writes, &mut field borrows, and indexed/interior-mutability mutations across crates/acdd-index/src/languages/ and linker/ so arch.design_depth.field_leak enforces real encapsulation, and emit reference edges for Rust functions passed as values (function-pointer arguments such as the decode_*_row helpers in acdd-state row_decode.rs) so dead_tails stops reporting them as unreachable; never delete those helpers"
contract_revision: 3
depends_on: []
tags: [default]
scope:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/relations.rs
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/db/lint/design_depth/
  - tests/languages/
  - tests/linker/
  - tests/query_context/
  - docs/architecture/indexing.md
  - crates/acdd-index/AGENTS.md
status: planned
```

- **Wave**: `0` | **Budget**: `~500` net prod LOC (450 for Mutates extraction plus ~50 for function-as-value references, with a tests/languages or tests/linker fixture).

### task: remediate-tangles-wide-dirs-and-dead-tails

```yaml
task_ref: remediate-tangles-wide-dirs-and-dead-tails
target: "Break the 3 tangle SCCs, reorganize the 5 wide_directory folders (4 baselined plus crates/acdd-index/src/db/lint), and resolve all 36 dead_tails and 8 duplicates warnings"
contract_revision: 3
depends_on:
  - rule-catalog-hygiene-and-enforcement-gaps
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-state/src/
  - src/mcp/server/
  - src/state_bridge/
  - .acdd/lint/
  - tests/
  - docs/adr/
  - docs/architecture/
  - docs/reference/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
  - crates/acdd-spec/AGENTS.md
  - crates/acdd-state/AGENTS.md
  - src/AGENTS.md
status: planned
```

- **Wave**: `2` | **Budget**: `~500` net prod LOC. Runs after `rule-catalog-hygiene-and-enforcement-gaps`: the wave-1 remediation tasks share `crates/acdd-index/src/`, `.acdd/lint/`, and `tests/`, so they run sequentially instead of concurrently.

### task: remediate-shallow-modules-and-homonyms

```yaml
task_ref: remediate-shallow-modules-and-homonyms
target: "Deepen genuine shallow modules, empty .acdd/lint/allow.yaml, and disambiguate the intra-crate type homonyms (rename types or refine the rule for function-local types, proven with lint eval)"
contract_revision: 3
depends_on:
  - remediate-tangles-wide-dirs-and-dead-tails
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/adr/
  - docs/architecture/
  - docs/reference/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
  - crates/acdd-spec/AGENTS.md
  - crates/acdd-state/AGENTS.md
  - src/AGENTS.md
status: planned
```

- **Wave**: `3` | **Budget**: `~250` net prod LOC.

### task: split-multi-domain-files-and-tempdir

```yaml
task_ref: split-multi-domain-files-and-tempdir
target: "First fix the LN-004 file_domains defects found by the post-merge audit (size-1 contracted units such as a type plus its impl must count as clusters and as hub sides when they pass the line-share test; overlapping units in one component are measured as one union, never double-counted; lint eval normalizes baseline_files paths with normalize_rel_path before scoring), each with a regression fixture, then split every multi_domain file along its LN-004 clusters below 1000 lines, list oversized_callables files (deferred to LS-006) and cohesive files (remaining warnings) in the receipt, move test uses of ScopedTempDir into canonical tests/ binaries, and extend ARCH-TEMPDIR-SINGLE-OWNER to ScopedTempDir with the production users named as exclusions"
contract_revision: 4
depends_on:
  - remediate-shallow-modules-and-homonyms
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/adr/
  - docs/architecture/
  - docs/reference/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
  - crates/acdd-spec/AGENTS.md
  - crates/acdd-state/AGENTS.md
  - src/AGENTS.md
status: planned
```

- **Wave**: `4` | **Budget**: `~310` net prod LOC (+60 for the LN-004 file_domains and eval fixes, which must land before any split). Re-run `acdd query analyze --mode file_domains` before splitting: the `Mutates` edges from Wave 0 can change the clusters.


### task: triage-and-remediate-pass-through

```yaml
task_ref: triage-and-remediate-pass-through
target: "Triage the 374 arch.design_depth.pass_through and 1 test_only_param warnings: refine the rules where a wrapper is a legitimate seam (proven with examples fixtures via acdd lint eval), inline or deepen every other wrapper, and reach zero warnings without allow.yaml entries"
contract_revision: 3
depends_on:
  - split-multi-domain-files-and-tempdir
  - rule-catalog-hygiene-and-enforcement-gaps
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/adr/
  - docs/architecture/
  - docs/reference/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
  - crates/acdd-spec/AGENTS.md
  - crates/acdd-state/AGENTS.md
  - src/AGENTS.md
status: planned
```

- **Wave**: `5` | **Budget**: `~500` net prod LOC (rule refinement stays small; wrapper inlining is expected to be net-negative).

### task: rule-catalog-hygiene-and-enforcement-gaps

```yaml
task_ref: rule-catalog-hygiene-and-enforcement-gaps
target: "Align the rule catalog with emitted ids (duplicates.*, docs.*), delete the repo rules (37 candidates) guarding deleted review symbols and the dead spec_domain zone glob, add a qualified-path variant to ARCH-L2-HOTPATH-NO-REGEX-NEW, add rules for INV-WORKSPACE-SERVICES-SINGLE-OWNER and INV-DELTA-NO-SOURCE-IO and remediate their violations, fix the test_only_param pub(super) false positive and the pass_through invariant binding, link rules to their invariants, and add field_leak fail examples"
contract_revision: 4
depends_on:
  - cross-type-field-leak-mutates-extraction
tags: [default]
scope:
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/languages/types.rs
  - crates/acdd-index/src/languages/python/mod.rs
  - crates/acdd-index/src/languages/typescript/mod.rs
  - crates/acdd-index/src/languages/typescript/params.rs
  - crates/acdd-index/src/languages/rust/mod.rs
  - crates/acdd-index/src/languages/rust/params.rs
  - crates/acdd-index/src/models/details.rs
  - crates/acdd-index/src/ast/visitor.rs
  - crates/acdd-index/src/languages/manifests/
  - crates/acdd-index/src/reader/
  - src/state_bridge/
  - src/engine/
  - src/mcp/server/
  - src/cli/
  - .acdd/lint/
  - docs/reference/
  - docs/architecture/
  - tests/
status: planned
```

- **Wave**: `1` | **Budget**: `~300` net prod LOC (deleting the stale rules is net-negative).
