---
id: AR-009-design-depth-remediation-and-compiler-lint-enforcement
title: "Design-depth remediation and compiler-lint enforcement"
doc_type: contract
status: planned
depends_on:
  - LS-005-field-leak-fidelity-and-design-depth-remediation
  - AR-008-canonical-file-roles-and-shared-classifiers
  - LS-006-language-facts-layer-and-tier2-parity
  - LN-006-agent-integrity-and-error-handling-lint-rules
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - tests/
  - crates/acdd-state/tests/
  - Cargo.toml
  - crates/acdd-core/Cargo.toml
  - crates/acdd-index/Cargo.toml
  - crates/acdd-spec/Cargo.toml
  - crates/acdd-state/Cargo.toml
  - .acdd/lint/
  - docs/architecture/
  - docs/reference/
  - src/AGENTS.md
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
  - crates/acdd-spec/AGENTS.md
  - crates/acdd-state/AGENTS.md
  - CONTRIBUTING.md
  - docs/milestones/AR-009-design-depth-remediation-and-compiler-lint-enforcement.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-NO-PASS-THROUGH-LAYERS: A callable that only forwards to another callable is either inlined into its callers or deepened so it hides a decision; legitimate seams (trait-implementation members, cross-package boundary facades, and other classes the `pass_through` rule excludes) stay, and `arch.design_depth.pass_through` reports 0 warnings without an `allow.yaml` entry.'
  - 'INV-FIELDS-CHANGED-BY-OWNER: A field of a type is changed only by that type''s own methods or inside the file that owns a non-exported field; records built by sibling builders get an owning constructor or builder method instead of public-field writes, and `arch.design_depth.field_leak` reports 0 warnings without an `allow.yaml` entry.'
  - 'INV-NO-SILENCED-LINTS: Production code carries no `#[allow(...)]`; the rare justified exception uses `#[expect(..., reason = "...")]`, which the workspace lint table enforces through `allow_attributes` and `allow_attributes_without_reason`. Unused parameters and values are removed from signatures instead of being silenced with `let _ = x;` or a `_` prefix, except in trait implementations, callbacks fixed by an external API, and `cfg`-gated platform or feature stubs.'
  - 'INV-PARAMETER-CONTEXTS-ALONG-SEAMS: Parameters that travel together through a pass, a visit, or a session are carried by one context type that owns that domain (reusing existing holders such as `SubmitPreflight`, `ResolutionInput`, `SetupFactOutputs`, and `ImportContext`), not threaded positionally, and no context type is a bag of unrelated fields created only to satisfy a parameter count.'
acceptance_criteria:
  - 'AC-01: GIVEN the residual `arch.design_depth.pass_through` warnings listed in the `LS-005` `triage-and-remediate-pass-through` receipt (219 at hand-off: `acdd-core` fs, git, format, and path_policy facades with same-crate callers only, `semantic/types.rs` push helpers, typed_facts, value_flow `with_*` helpers, linker semantic_context lookups), WHEN the per-crate design-depth tasks complete, THEN each wrapper is inlined into its callers or deepened, any newly found legitimate seam class is excluded by a language-agnostic rule refinement proven with `acdd lint eval` examples, and the rule reports 0 warnings.'
  - 'AC-02: GIVEN the residual `arch.design_depth.field_leak` warnings listed in the same receipt (419 at hand-off, led by `Facts` 127, `GateDef` 37, `TransitionPlan` 26, `ClaimResp` 19, `ResolvedWorkflow` 18, `DependencyGraphData` 18, and `Node` 13), WHEN the per-crate design-depth tasks complete, THEN every external field write goes through an owning method, constructor, or builder of that type, wire DTOs keep their serialized shape, and the rule reports 0 warnings.'
  - 'AC-03: GIVEN each task in this milestone, WHEN it completes, THEN its crate reports no new `shallow_module`, `pass_through`, `field_leak`, `wide_directory`, or cognitive-complexity warnings, touched files above 1000 lines end smaller, and net production LOC does not grow beyond the task budget.'
  - 'AC-04: GIVEN the residual `shallow_module` entries that `LS-005` left in `.acdd/lint/allow.yaml` (57 at hand-off, each with a reason), WHEN `deepen-shallow-modules` completes, THEN the rule measures module depth (hidden behavior behind the public surface) rather than a raw callable ratio, every remaining finding is either deepened or merged into its owning module or recorded with an owner-accepted reason, the list does not grow, and `acdd lint --categories all` reports 0 errors.'
  - 'AC-05: GIVEN the 104 production `#[allow(clippy::too_many_arguments)]` attributes on `dev` after `LS-006` (minus those removed by `LS-006` rewrites), WHEN `linker-and-reader-contexts` and `state-and-host-contexts` complete, THEN none remain, each recurring parameter cluster is carried by one owning context type, dead parameters inside those functions are deleted, functions above cognitive complexity 40 are listed for `LS-007` with their new signatures rather than split here, and net production LOC decreases.'
  - 'AC-06: GIVEN the measured workspace violations of `let_underscore_must_use` (216), `cast_possible_truncation` (144), `cast_possible_wrap` (45), `cast_sign_loss` (43), `allow_attributes` and `allow_attributes_without_reason` (142), `unused_self` (14), `unnecessary_wraps` (17), `wildcard_imports` (25), `struct_excessive_bools` (20), and `fn_params_excessive_bools` (1), WHEN `compiler-lint-enforcement` completes, THEN each is fixed or carries an `#[expect]` with a reason, the lints are denied in `[workspace.lints]`, strict Clippy passes for the whole workspace, and the remaining production `let _ = x;` and `_`-prefixed silencers outside the stated exceptions are removed.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
---

# AR-009: Design-depth remediation and compiler-lint enforcement

Blackboard posts before 2026-12-12 call the pass-through and field-leak part of this milestone `AR-010` and the shallow-module part `AR-008 deepen-shallow-modules`.

The code carries design debt that the lints now measure, and it silences the compiler instead of fixing what it reports. This milestone clears both, in this order: pass-through wrappers and field leaks, the residual shallow modules, parameter clusters, and the compiler-lint policy.

## Design-depth remediation

`LS-005` made `pass_through` and `field_leak` measure real code: `Mutates` edges now reach cross-type field writes, and the rules skip trait-implementation members, cross-package boundary facades, and non-exported fields mutated inside their own file. The 638 warnings left after that triage are real design debt: thin forwarding wrappers and public-field records that sibling modules assemble field by field. Clearing them needs about 590 edits across four crates, so `LS-005` hands them over here (owner decision, 2026-12-11). The 57 `shallow_module` findings left after that rule started counting only callables move here for the same reason.

The receipt posted by `LS-005` `triage-and-remediate-pass-through` (blackboard #1264, which supersedes #1259 and #1262) is the authoritative starting list; re-measure with `acdd lint --categories arch` before each task, because earlier tasks change the counts.

## Parameter contexts and compiler-lint enforcement

An audit on the `LS-005` run branch found:

| Silencer | Count | What it hides |
|---|---:|---|
| `#[allow(clippy::too_many_arguments)]` in production | 104 in 63 files | recurring parameter clusters passed positionally (6–17 params); several already have an owning struct that callers do not pass |
| `let _ = <param>;` outside `cfg` gates | 12 | unused parameters |
| `_`-prefixed parameters in non-trait functions | about 22 truly dead | unused parameters |
| `#[cfg_attr(not(test), allow(dead_code))]` | 1 | a trait method only tests use |
| `#[allow(clippy::derivable_impls)]` | 1 | a `Default` impl a derive replaces |

The parameter clusters, from the audit:

| Cluster | Functions | Owning type |
|---|---:|---|
| linker indexes (`all`, `interner`, `by_id`, `by_qual`, `by_module`, bindings, dependencies, exports, imports, namespaces) | ~20 | extract a linker-index view that `ResolutionInput` and `semantic_context::Context` both embed |
| submit session (`config`, `backend`, snapshot, node, gate, cursor, tree, scope, policy, worktree, profile, request, time) | 8 | existing `SubmitPreflight` |
| machine evaluation (snapshot, profile, observations, swarm context, claim revision, input, plus watch ids and transition outputs) | 9 | new evaluation context plus a transition sink |
| reader (`root`, `adapter`, request, page, source, connection, node context, preloaded, targets, budget) | 5 + 3 | new read environment plus a scan sink |
| Python per-file relations, value-flow evaluation, symbol query, usecase environment, spec validation, edit pulse, Vue setup state, seam traversal, MCP presentation, edge emission | 2–6 each | existing `SetupFactOutputs`, `ImportContext`, or one new context per domain |

Classification: about 65 functions thread a shared context, 17 are constructors that want a parameter struct, 18 do too much (cognitive complexity at least 40; their splitting belongs to [LS-007](LS-007-cognitive-complexity-staged-remediation.md)), and 4 are internal trait defaults that can take the existing `ImportContext`. The estimated effect is about −500 net production lines.

`dev` already denies `dbg_macro`, `todo`, and `unimplemented` (zero violations). This milestone enables the rest of the agent-mistake Clippy lints once their violations are fixed. Pure style lints with hundreds of hits and little signal (`too_many_lines`, which overlaps `LS-007`; `map_unwrap_or`; `redundant_closure_for_method_calls`) stay off.

Non-goals: no behavior change, no change to wire formats or CLI/MCP output, no splitting of oversized callables (owned by `LS-007`), no `allow.yaml` entries for `pass_through` or `field_leak`, and no context type that only renames a parameter list.

## Tasks in this milestone

### task: core-and-spec-design-depth

```yaml
task_ref: core-and-spec-design-depth
target: "Inline or deepen the acdd-core and acdd-spec pass-through wrappers (fs, git, format, path_policy facades) and move external field writes on their types behind owning methods or constructors"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-spec/src/
  - tests/
  - docs/architecture/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-spec/AGENTS.md
status: planned
```

- **Wave**: `0` | **Budget**: net-negative production LOC.

### task: index-design-depth

```yaml
task_ref: index-design-depth
target: "Inline or deepen the acdd-index pass-through wrappers (semantic/types push helpers, typed_facts, value_flow with_* helpers, linker semantic_context lookups) and give Facts, Node, DependencyGraphData, and the other acdd-index records owning builders so no sibling module writes their fields"
contract_revision: 1
depends_on:
  - core-and-spec-design-depth
tags: [default]
scope:
  - crates/acdd-index/src/
  - tests/
  - docs/architecture/
  - crates/acdd-index/AGENTS.md
status: planned
```

- **Wave**: `1` | **Budget**: `~450` net prod LOC. `Facts` alone carries 127 warnings; split the linker/db part into a follow-up task if the honest estimate exceeds the budget. Before remediating, confirm that `field_leak` reports a Rust `pub(super)` or `pub(crate)` field written from another module in the same file and exempts only truly private fields; fix the visibility fact first if `LS-005` wave 6 did not land that (blackboard #1263). Embed the per-frame place sites in the visitor's scope frame so the parallel `PlaceFrames` stack and its own `ScopeTraversal.places` and `Place.segs` field-leak warnings disappear (blackboard #1193, #1198). Replace the 11,000-file fixture in `tests/core/reader_row_limits.rs` (`inventory_snapshot_reads_over_limit_and_restores_sqlite_cell_cap`) with an oversized inventory snapshot seeded through an `acdd-index` `test-support` seam that keeps the snapshot commitment valid, so the cell-cap proof needs no file tree and no platform path-length budget (LS-005 integration review, blackboard #1280). Split `crates/acdd-index/src/languages/rust/value_flow/collector.rs` (1289 production lines, above the 1200 ceiling) along its domain seams; give `simple_reference` an owner outside `typescript/types.rs` node-kind classification, and fold `rust/value_flow/expr/evaluated.rs` back into `expr.rs` once its siblings no longer need it (language-module format hotfix, blackboard #1289).

### task: state-and-host-design-depth

```yaml
task_ref: state-and-host-design-depth
target: "Inline or deepen the acdd-state and host pass-through wrappers and give GateDef, TransitionPlan, ClaimResp, ResolvedWorkflow, and the other state and host records owning constructors or builders so no sibling module writes their fields, keeping their serialized shape"
contract_revision: 1
depends_on:
  - index-design-depth
tags: [default]
scope:
  - crates/acdd-state/src/
  - crates/acdd-state/tests/
  - src/
  - tests/
  - docs/architecture/
  - crates/acdd-state/AGENTS.md
  - src/AGENTS.md
status: planned
```

- **Wave**: `2` | **Budget**: `~450` net prod LOC. The last of these three tasks to finish confirms that both rules report 0 warnings workspace-wide.
- Also split `crates/acdd-state/src/usecases/verify.rs` (1162 production lines; `handle_verify_with_failure_return` cognitive complexity 63) along its domain seams, moving the lazy scope-admission step (save-none repo lock, spec owners, plan, transaction, snapshot reload) into one owner, collapsing the four `save: none` lock-acquisition sites, and taking that lock only when an unlocked first plan would admit new paths; the hotfix left `verify.rs` at 1178 production lines and the callable at complexity 66 (blackboard #1283, #1288, lazy-scope-admission hotfix).

### task: deepen-shallow-modules

```yaml
task_ref: deepen-shallow-modules
target: "Own the residual shallow_module baseline left by LS-005: make the rule measure module depth instead of a raw callable ratio (proven with lint eval rows), deepen or merge each genuinely shallow module into its owner, and shrink .acdd/lint/allow.yaml to the entries with an owner-accepted reason"
contract_revision: 1
depends_on:
  - state-and-host-design-depth
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/reference/
status: planned
```

- **Wave**: `3` | **Budget**: `~400` net prod LOC, mostly moved code. Give `.acdd/lint/allow.yaml` entries a typed `reason` field that `--write-allow` preserves; `LS-005` records the reasons as YAML comments, which regeneration drops. Owner decision 2026-12-11 (`LS-005` wave 4): the 57 findings left after `shallow_module` started counting only callables move here instead of being deepened in `LS-005`. Split the deepening into a follow-up task if the honest estimate exceeds the budget. The interim `LS-005` rule counts only free functions; the depth measure counts methods whose owning type is declared in another file and credits private methods as hidden depth, and each remaining entry gets its own reason instead of the shared boilerplate comment (blackboard #1229).

### task: linker-and-reader-contexts

```yaml
task_ref: linker-and-reader-contexts
target: "Carry the linker-index, Python per-file relations, value-flow evaluation, symbol query, reader, edit-pulse, Vue setup state, and edge emission clusters through owning context types (reusing ResolutionInput, semantic_context::Context, SetupFactOutputs, and ImportContext), delete dead parameters, and remove every too_many_arguments allow in acdd-index"
contract_revision: 1
depends_on:
  - deepen-shallow-modules
tags: [default]
scope:
  - crates/acdd-index/src/
  - tests/
  - docs/architecture/
  - crates/acdd-index/AGENTS.md
status: planned
```

- **Wave**: `4` | **Budget**: net-negative production LOC.

### task: state-and-host-contexts

```yaml
task_ref: state-and-host-contexts
target: "Carry the submit session through SubmitPreflight, the machine evaluation through one evaluation context and transition sink, and the usecase environment, spec validation, seam traversal, and MCP presentation clusters through owning context types, delete dead parameters, replace the derivable Default impl with a derive, and remove every too_many_arguments allow in acdd-state, acdd-spec, and the host"
contract_revision: 1
depends_on:
  - linker-and-reader-contexts
tags: [default]
scope:
  - crates/acdd-state/src/
  - crates/acdd-state/tests/
  - crates/acdd-spec/src/
  - src/
  - tests/
  - docs/architecture/
  - crates/acdd-state/AGENTS.md
  - src/AGENTS.md
status: planned
```

- **Wave**: `5` | **Budget**: net-negative production LOC.

### task: compiler-lint-enforcement

```yaml
task_ref: compiler-lint-enforcement
target: "Fix or justify with #[expect(reason)] every violation of let_underscore_must_use, the possible-truncation, wrap, and sign-loss casts, allow_attributes and allow_attributes_without_reason, unused_self, unnecessary_wraps, wildcard_imports, and the excessive-bools lints, remove the remaining non-exempt let _ = x; and _-prefixed silencers, deny those lints in [workspace.lints], and document the lint policy in CONTRIBUTING.md and src/AGENTS.md"
contract_revision: 1
depends_on:
  - state-and-host-contexts
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - tests/
  - crates/acdd-state/tests/
  - Cargo.toml
  - crates/acdd-core/Cargo.toml
  - crates/acdd-index/Cargo.toml
  - crates/acdd-spec/Cargo.toml
  - crates/acdd-state/Cargo.toml
  - CONTRIBUTING.md
  - src/AGENTS.md
status: planned
```

- **Wave**: `6` | **Budget**: `~400` net prod LOC. `let_underscore_must_use` overlaps `LN-006` `swallowed-error-remediation`: discarded results that hide real errors are fixed there first, so this task handles only what remains. The Cargo manifest edits are owner-approved (2026-12-11). The `wildcard_imports` fixes include the `use facts::*` glob in `db/lint/hygiene/unused_public_api/mod.rs` (blackboard #1182).
