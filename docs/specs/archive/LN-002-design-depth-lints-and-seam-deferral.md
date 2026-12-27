---
id: LN-002-design-depth-lints-and-seam-deferral
title: Design-depth lints (tangle, shallow-module, field-leak, wide-directory), allow-file baselines, outgoing-seam deferral, and opt-in linked-workspace linting
doc_type: contract
status: completed
depends_on:
- LN-001-canonical-owner-lint-rules
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/lint.rs
- crates/acdd-core/src/ports.rs
- crates/acdd-core/src/config/
- crates/acdd-index/src/db/lint/
- crates/acdd-state/src/context/
- crates/acdd-state/src/usecases/
- crates/acdd-state/src/validate.rs
- crates/acdd-state/tests/state_integration/validate.rs
- src/state_bridge/code_domain/
- src/state_bridge/docs_domain/tests.rs
- src/cli/
- src/mcp/
- .acdd/lint/
- tests/core/
- tests/query_context/
- tests/acdd/
- tests/mcp/harness_contract.rs
- docs/reference/
- docs/architecture/modularity.md
- website/
- CHANGELOG.md
- docs/milestones/LN-002-design-depth-lints-and-seam-deferral.md
invariants:
- 'INV-DESIGN-DEPTH-LINTS: tangle, shallow-module, field-leak, and wide-directory are computed from indexed graph and layout facts (no new parser), report the members, modules, and sites a reader needs to fix them holistically (with a compact text picture of the shape, capped within the lint output budget), and ship as built-in language-agnostic rules with default thresholds that .acdd/lint can tune or disable by id.'
- 'INV-ALLOW-BASELINE: An allow file records accepted existing findings by stable key; lint fails only on findings absent from it, and regenerating it is an explicit operator command, never an automatic gate side effect.'
- 'INV-SEAM-DEFERRED-PUBLIC-API: On task build/review, unused_public_api exempts only public items the blueprint slice declares in outgoing_seams for a later task; integration_review and run_tests evaluate them without exemption.'
- 'INV-STABLE-INPLACE-RATCHET-BASELINE: In-place runs compare the file-size ratchet against the tree captured at the task first claim (resolved from the earliest GateClaimRecord.claim_tree across the task gates, with parent_task.claim_tree as fallback), so re-claims that recapture claim_tree never raise an oversized file allowance.'
- 'INV-LINKED-WORKSPACE-LINT-OPT-IN: linked_workspaces[].lint defaults to false so linked workspaces remain indexed for docs/code queries and acdd-rule discovery without emitting lint violations unless explicitly opted in with lint: true.'
acceptance_criteria:
- 'AC-01: GIVEN fixtures with a cross-module symbol cycle (tangle), a module whose externally used functions exceed the threshold while hiding no more than it shows (shallow-module), a directory with more source members than the threshold (wide-directory), and an indexed cross-type field mutates edge (field-leak seam; full cross-type write/borrow/index/method-call extraction deferred to a follow-up indexer milestone), WHEN acdd lint runs, THEN each lint reports exactly its fixture with members and sites, and the clean fixture reports nothing.'
- 'AC-02: GIVEN an allow file listing existing findings, WHEN a change adds a new finding of any rule kind, THEN lint fails only on the new finding; removing a listed finding never fails.'
- 'AC-03: GIVEN a blueprint slice declaring a public symbol in outgoing_seams, WHEN the producer task build runs code.lint with dead_tails, THEN unused_public_api skips that symbol, still reports undeclared unused public symbols, and integration_review reports the declared symbol if it has no production caller.'
- 'AC-04: GIVEN acdd.yaml with linked_workspaces entries where lint is omitted/false vs true, WHEN acdd lint runs, THEN diagnostics originating in lint: false linked workspaces are suppressed while indexing (get_doc, acdd_search, code_map_*, acdd-rule discovery) stays intact, and diagnostics from lint: true linked workspaces are emitted.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
closure:
  status: completed
  closed_at: 2026-12-08T12:21:08.066Z
  target_base: dev
  target_base_commit: 16bcbe5535c1b1059d92649c47a5110e3f446f33
  task_receipts:
    allow-baseline-and-seam-deferral:
      run_id: LN-002-design-depth--20261208075221-2254745-1
      node_cursor: root:allow-baseline-and-seam-deferral.deliver
      gate_id: deliver
      worker_id: deliver-allow-baseline
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 2ae18772acb81b0311666f947953673114f6e7d6
      committed_oid: 618e9dc39f72a8f016211f5268d08f47bd28e93d
      accepted_at: 2026-12-08T09:10:38.023Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    design-depth-lints:
      run_id: LN-002-design-depth--20261208075221-2254745-1
      node_cursor: root:design-depth-lints.deliver
      gate_id: deliver
      worker_id: deliver-design-depth
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 2f038c49d61b22d155139950f8864d4d725bbdda
      committed_oid: c7040ce87fcadb84cd934e3a36107eaa2fd185ad
      accepted_at: 2026-12-08T11:46:00.203Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    linked-workspaces-lint-flag:
      run_id: LN-002-design-depth--20261208075221-2254745-1
      node_cursor: root:linked-workspaces-lint-flag.deliver
      gate_id: deliver
      worker_id: deliver-linked-lint
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 5d2d696d2418010eac40d71b728f129abb0e0d12
      committed_oid: bdfc432084a794b20705d5ac1580daa6fab3f9d5
      accepted_at: 2026-12-08T08:59:37.005Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - 'LN-002 Architectural Decisions & Census: (1) Allow baseline: dedicated .acdd/lint/allow.yaml (excluded from load_lint_architecture rule merging so regeneration never triggers cold index rebuilds via adapter.digest; pure schema/stable key in acdd-core::lint, confined I/O+filter in acdd-index::db::lint::allow, explicit CLI flag on acdd lint, read-only in code.lint/MCP); rejected inline rules.yaml embedding. (2) Seam deferral: carry outgoing_seams contract_refs from acdd-state::context::slices into DomainCheckReq.deferred_public_seams -> LintRequest -> unused_public_api on task gates only (empty on integration_review/run_tests); rejected direct state DB reads from acdd-index (violates INV-STATE-NO-INDEX). (3) Stable in-place ratchet: resolve first-claim tree via parent_task.claim_tree (set once in claim.rs) / earliest GateClaimRecord in baseline_ref_for_node(&snapshot, node); rejected schema v7 column migration. (4) Design-depth lints: evaluate tangle, shallow-module, wide-directory, and field-leak as built-in rules under LintCategory::Arch with ArchitectureConfig.design_depth threshold/severity/disable overrides (works with default acdd lint and --rule); rejected new LintCategory wire variant. (5) Live census findings: (a) linked_workspaces[].lint already landed in v0.8.1 (c57ee65a) — linked-workspaces-lint-flag closes AC-04 end-to-end tests/query_context/linked_workspaces.rs + validate tests + leak audit without touching db/lint/mod.rs (keeping Wave 0 disjoint); (b) field-leak live index audit confirms 6643 fields, 2302 references, 21 mutates (all self.* inside own methods, 0 cross-type) and no read/write/borrow/index/method-call classification — ship tangle/shallow-module/wide-directory + mutates-based field-leak seam in design-depth-lints and split upstream extractor/linker field-access classification into a dedicated task/milestone per spec deferral clause; (c) ~16-18 LN-001 ScopedTempDir cfg(test) modules across 3 crates are outside LN-002 owners/scope and test private items — split into a dedicated follow-up task per spec clause; (d) allow-baseline-and-seam-deferral requires builder scope extension for DomainCheckReq/LintRequest/CLI consumers (usecases/verify.rs, usecases/submit/freshness.rs, db/lint/dead_tails.rs, db/lint/allow.rs, src/cli/args.rs, src/cli/dispatch_code.rs, src/mcp/tools/code_tools.rs).'
    - 'LN-002 Blueprint Rev 2 (resolving #1050): (1) Added crates/acdd-core/src/config/loader.rs to both allow-baseline-and-seam-deferral (explicitly exclude allow.yaml from collect_confined_yaml_files / load_lint_architecture & adapter.digest) and design-depth-lints (add design_depth: Option<DesignDepthConfig> to LintFileConfig and merge in load_lint_architecture). (2) Admitted all affected production and DomainCheckReq struct-literal consumers directly into spec owners: and allow-baseline-and-seam-deferral scope: (verify.rs, freshness.rs, dead_tails.rs, allow.rs, duplicates/types.rs, code_domain/mod.rs, docs_domain/tests.rs, src/cli/args.rs, src/cli/dispatch_code.rs, src/mcp/tools/code_tools.rs, tests/mcp/harness_contract.rs, docs/reference/cli.md, docs/reference/tasks.md); kept LintRequest non-breaking by forwarding deferred_public_seams via LintDiffContext so all 5 test binaries and code_tools.rs LintRequest literals remain unaffected. (3) Removed crates/acdd-index/src/db/lint/mod.rs from linked-workspaces-lint-flag and split docs/reference/ to cli.md+tasks.md vs configuration.md so Wave 0 declared scopes are strictly disjoint. (4) Amended AC-01 in spec to match live indexer fidelity (tangle, shallow-module, wide-directory, and mutates-edge field-leak seam; cross-type write/borrow/index/method-call extraction deferred to follow-up indexer milestone) and clarified INV-STABLE-INPLACE-RATCHET-BASELINE to resolve earliest GateClaimRecord.claim_tree across the task''s gates first (since parent_task.claim_tree is only set when save != SavePolicy::None), with parent_task.claim_tree as fallback. Synced via acdd sync (21 nodes updated, acdd validate + acdd docs check green).'
    - '{"approved_max_net_loc": 850, "reason": "Approved for design-depth-lints: ~520 Rust prod LOC plus ~296 lines for arch.design_depth.* allow.yaml baseline (98 entries; syntax.* warnings remain visible)."}'
    - '{"approved_max_net_loc": 850, "reason": "Approved for design-depth-lints: ~520 Rust prod LOC plus 296 lines for arch.design_depth.* allow.yaml baseline (98 entries; syntax.* warnings remain visible)."}'
  metrics_summary:
    decisions_count: 4
    deferred_findings_count: 0
    failed_traces: 5
    passed_traces: 15
    task_receipts_count: 3
    tasks_cancelled: 0
    tasks_completed: 3
    tasks_total: 3
    total_claims: 27
    total_review_cycles: 3
    total_traces: 21
---

# LN-002: Design-depth lints, allow-file baselines, and seam deferral

## Goal & Non-goals

**Goal.** Adopt the structural checks from [`deslop-please`](https://github.com/deterministic-machines/deslop-please) (after *A Philosophy of Software Design*: deep modules, narrow interfaces) on top of the existing ACDD code map, add an allow-file baseline so new rules can turn on without a big-bang cleanup, stop per-task `unused_public_api` from forcing producer tasks to wire consumers early, and make linked-workspace linting opt-in via `linked_workspaces[].lint` (default `false`).

| Lint | Signal | ACDD source |
|---|---|---|
| `tangle` | Symbols that know each other in a circle across more than one module, or more members than a reader holds in mind (7) | `calls`/`references` edges, SCC over symbols |
| `shallow-module` | A module with children that shows more than 7 functions to outside code while hiding no more than it shows | `contains` + inbound `calls` from outside the module subtree |
| `field-leak` | A guarded type's field written, borrowed, indexed, or method-called outside the type's own methods | field nodes + `references`/`mutates` edges. The index records 6,258 fields and 2,200 `references` into them but only 23 `mutates`, without read vs write/borrow/index/method-call kinds; `field-leak` waits for field-access classification from the indexer audit and ships last or moves to its own task |
| `wide-directory` | More than 15 source files/directories in one directory | path dictionary |

**Carry-over from LN-001.** About 15 `#[cfg(test)]` modules under `crates/**/src` still build filesystem state through `acdd_core::fs::temp::ScopedTempDir`, which the LN-001 tempdir rules do not catch; most exercise private items. Relocate them through public seams in the `design-depth-lints` task (or a dedicated task if they need API changes), then extend `ARCH-TEMPDIR-SINGLE-OWNER` to `ScopedTempDir` in crate `src`.

**Non-goals.**
- Running `deslop-please` as an external dependency.
- `module-cycle` and `long-file`: already covered by `cycles` / `forbid_cycles` and the file-size ratchet.

## Tasks in this milestone

### task: allow-baseline-and-seam-deferral

```yaml
task_ref: allow-baseline-and-seam-deferral
target: Add an operator-regenerated allow-file baseline for lint findings, carry blueprint outgoing_seams into code.lint so unused_public_api defers declared seam symbols on task gates only, and persist the first-claim tree as the in-place ratchet baseline
scope:
- crates/acdd-core/src/lint.rs
- crates/acdd-core/src/ports.rs
- crates/acdd-core/src/config/loader.rs
- crates/acdd-index/src/db/lint/allow.rs
- crates/acdd-index/src/db/lint/mod.rs
- crates/acdd-index/src/db/lint/dead_tails.rs
- crates/acdd-index/src/db/lint/unused_public_api.rs
- crates/acdd-index/src/db/lint/duplicates/types.rs
- crates/acdd-state/src/context/
- crates/acdd-state/src/usecases/verify.rs
- crates/acdd-state/src/usecases/submit/freshness.rs
- src/state_bridge/code_domain/lint.rs
- src/state_bridge/code_domain/mod.rs
- src/state_bridge/docs_domain/tests.rs
- src/cli/args.rs
- src/cli/dispatch_code.rs
- src/mcp/tools/code_tools.rs
- tests/acdd/
- tests/mcp/harness_contract.rs
- docs/reference/cli.md
- docs/reference/tasks.md
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-002-design-depth--20261208075221-2254745-1
  node_cursor: root:allow-baseline-and-seam-deferral.deliver
  gate_id: deliver
  worker_id: deliver-allow-baseline
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 2ae18772acb81b0311666f947953673114f6e7d6
  committed_oid: 618e9dc39f72a8f016211f5268d08f47bd28e93d
  accepted_at: 2026-12-08T09:10:38.023Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~350` net prod LOC.

### task: linked-workspaces-lint-flag

```yaml
task_ref: linked-workspaces-lint-flag
target: Add optional linked_workspaces[].lint (default false) in acdd.yaml and suppress acdd lint diagnostics from non-opted-in linked workspaces while preserving full indexing and acdd-rule discovery
scope:
- crates/acdd-core/src/config/schema.rs
- crates/acdd-core/src/config/linked.rs
- crates/acdd-index/src/db/lint/types.rs
- crates/acdd-state/src/validate.rs
- crates/acdd-state/tests/state_integration/validate.rs
- tests/core/
- tests/query_context/
- docs/reference/configuration.md
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-002-design-depth--20261208075221-2254745-1
  node_cursor: root:linked-workspaces-lint-flag.deliver
  gate_id: deliver
  worker_id: deliver-linked-lint
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 5d2d696d2418010eac40d71b728f129abb0e0d12
  committed_oid: bdfc432084a794b20705d5ac1580daa6fab3f9d5
  accepted_at: 2026-12-08T08:59:37.005Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~100` net prod LOC.

### task: design-depth-lints

```yaml
task_ref: design-depth-lints
target: Implement tangle, shallow-module, field-leak, and wide-directory over indexed facts with configurable thresholds, then turn them on for this repository through the allow baseline
scope:
- crates/acdd-index/src/db/lint/
- crates/acdd-core/src/lint.rs
- crates/acdd-core/src/config/loader.rs
- .acdd/lint/
- tests/query_context/
- docs/architecture/modularity.md
- website/
- CHANGELOG.md
depends_on:
- allow-baseline-and-seam-deferral
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-002-design-depth--20261208075221-2254745-1
  node_cursor: root:design-depth-lints.deliver
  gate_id: deliver
  worker_id: deliver-design-depth
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 2f038c49d61b22d155139950f8864d4d725bbdda
  committed_oid: c7040ce87fcadb84cd934e3a36107eaa2fd185ad
  accepted_at: 2026-12-08T11:46:00.203Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~450` net prod LOC; split per lint if the field-access fidelity check shows extractor work is needed.
