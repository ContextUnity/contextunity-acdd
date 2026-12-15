---
id: AR-009-design-depth-remediation-and-compiler-lint-enforcement
title: Design-depth remediation and compiler-lint enforcement
doc_type: contract
status: completed
depends_on:
- LS-005-field-leak-fidelity-and-design-depth-remediation
- AR-008-canonical-file-roles-and-shared-classifiers
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-index/src/
- crates/acdd-index/build.rs
- crates/acdd-index/build_manifests.rs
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
- docs/adr/
- src/AGENTS.md
- crates/acdd-core/AGENTS.md
- crates/acdd-index/AGENTS.md
- crates/acdd-spec/AGENTS.md
- crates/acdd-state/AGENTS.md
- CONTRIBUTING.md
- docs/milestones/AR-009-design-depth-remediation-and-compiler-lint-enforcement.md
- ROADMAP.md
- CHANGELOG.md
- scripts/check-full-repo.sh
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
- 'AC-05: GIVEN the 104 production `#[allow(clippy::too_many_arguments)]` attributes on `dev` after `AR-008`, WHEN `linker-and-reader-contexts` and `state-and-host-contexts` complete, THEN none remain, each recurring parameter cluster is carried by one owning context type, dead parameters inside those functions are deleted, functions above cognitive complexity 40 are listed for `LS-007` with their new signatures rather than split here, and net production LOC decreases.'
- 'AC-06: GIVEN the measured workspace violations of `let_underscore_must_use` (216), `cast_possible_truncation` (144), `cast_possible_wrap` (45), `cast_sign_loss` (43), `allow_attributes` and `allow_attributes_without_reason` (142), `unused_self` (14), `unnecessary_wraps` (17), `wildcard_imports` (25), `struct_excessive_bools` (20), and `fn_params_excessive_bools` (1), WHEN `compiler-lint-enforcement` completes, THEN each is fixed or carries an `#[expect]` with a reason, the lints are denied in `[workspace.lints]`, strict Clippy passes for the whole workspace, and the remaining production `let _ = x;` and `_`-prefixed silencers outside the stated exceptions are removed.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
closure:
  status: completed
  closed_at: 2026-12-15T15:29:45.350Z
  target_base: dev
  target_base_commit: edef12afe12956d3bacde087f3d7e8c9b6a5b271
  task_receipts:
    compiler-lint-enforcement:
      run_id: AR-009-design-depth--20261214140128-79342-1
      node_cursor: root:compiler-lint-enforcement.deliver
      gate_id: deliver
      worker_id: grok-deliver-ar009-compiler-lint
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 2107e67c2e48e39c660c0e50a57bc2ff8f13dc4e
      committed_oid: fa63808efa50c185cf06298758e97479e6dd158c
      accepted_at: 2026-12-15T10:57:18.409Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    core-and-spec-design-depth:
      run_id: AR-009-design-depth--20261214140128-79342-1
      node_cursor: root:core-and-spec-design-depth.deliver
      gate_id: deliver
      worker_id: grok-deliver-ar009-w0
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 9e87076bec35a70e831cfd07af471f863709a30a
      committed_oid: 05a2f7d57442f76c02d2559cfb1db090098f63b4
      accepted_at: 2026-12-14T18:31:38.604Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    deepen-shallow-modules:
      run_id: AR-009-design-depth--20261214140128-79342-1
      node_cursor: root:deepen-shallow-modules.deliver
      gate_id: deliver
      worker_id: grok-deliver-ar009-shallow
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 8c4792f43fc4aa310b4fb83437a0464ecf46c17d
      committed_oid: cef10ffa2fa853f538adf708f44db17d45e19d46
      accepted_at: 2026-12-15T06:45:25.871Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    index-design-depth:
      run_id: AR-009-design-depth--20261214140128-79342-1
      node_cursor: root:index-design-depth.deliver
      gate_id: deliver
      worker_id: grok-deliver-ar009-index
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 3550f9e52a54614cdd4cf253417852c36a60aead
      committed_oid: 1c28791f52d4c90d4acdae44968a1cebb1c6a9db
      accepted_at: 2026-12-14T22:17:09.208Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    linker-and-reader-contexts:
      run_id: AR-009-design-depth--20261214140128-79342-1
      node_cursor: root:linker-and-reader-contexts.deliver
      gate_id: deliver
      worker_id: grok-deliver-ar009-linker-ctx
      claim_revision: 1
      contract_revision: 1
      candidate_tree: a2df0854b1bb6a8f507fc2b20d0f738a06506474
      committed_oid: 991a6c1ab2777d771d8ecbef195a6ba4eeef5dce
      accepted_at: 2026-12-15T08:31:43.810Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    state-and-host-contexts:
      run_id: AR-009-design-depth--20261214140128-79342-1
      node_cursor: root:state-and-host-contexts.deliver
      gate_id: deliver
      worker_id: grok-deliver-ar009-state-ctx
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 668be2cd4b99890428630b2e0b12e6b699a793fa
      committed_oid: 03626d71c7d08831a6f4d41af80aa2ebc0bc0428
      accepted_at: 2026-12-15T09:25:07.507Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    state-and-host-design-depth:
      run_id: AR-009-design-depth--20261214140128-79342-1
      node_cursor: root:state-and-host-design-depth.deliver
      gate_id: deliver
      worker_id: grok-deliver-ar009-state
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 0bfd4474acf0872d20b3724f26b29b50f510f788
      committed_oid: d47116bc51caa9da90db175ec3bee1a78e1f62ec
      accepted_at: 2026-12-14T20:53:56.272Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - |-
      AR-009 Blueprint Architectural Decision (Design A selected over Design B):
      Live baseline measured on run base: pass_through=231 (core=12, spec=8, index=161, state=15, src=34), field_leak=420 (core=0, spec=19, index=253, state=140, src=8), shallow_module=3 active + 57 allow.yaml, too_many_arguments=104 (spec=5, index=63, state=28, src=8).
      Selected Design A (Staged Vertical Ownership & Disjoint Parallel Waves):
      1. Wave 0 (core-and-spec-design-depth) clears acdd-core/acdd-spec pass-throughs and field leaks first, adding owning mutator/builder methods on ScannedSpec while keeping public read access so Wave 1 acdd-state compiles cleanly.
      2. Wave 1 runs index-design-depth and state-and-host-design-depth strictly in parallel with disjoint scopes. Cross-crate consumer finding: src/mcp/tools/inputs.rs mutates 6 ReadRequest fields (owned by acdd-index); state-and-host-design-depth eliminates those by constructing ReadRequest via struct literal from normalized locals rather than adding a cross-wave dependency on acdd-index. Large files >1000 LOC (collector.rs 1289, binary.rs 1143, models/types.rs 1015, verify.rs 1178) split along domain seams in their owning Wave 1 tasks.
      3. Wave 2 (deepen-shallow-modules) refines arch.design_depth.shallow_module to measure hidden depth (crediting private and out-of-file type methods) and adds typed reason preservation to LintAllowEntry / --write-allow after Wave 0-1 eliminates transient wrappers.
      4. Wave 3 runs linker-and-reader-contexts (acdd-index internal contexts reusing ResolutionInput, semantic_context::Context, SetupFactOutputs, ImportContext) in parallel with state-and-host-contexts (SubmitPreflight, machine eval context + transition sink, budget recipient_node_id binding, acdd exec env isolation for test children).
      5. Wave 4 (compiler-lint-enforcement) runs last to avoid double-touch churn on deleted wrappers/reshaped signatures, fixing or justifying all 10 target Clippy lints + silencers and denying them in [workspace.lints.clippy].
      Rejected Design B (Monolithic cross-crate sweeps / early lint denial / parameter-bag wrappers): exceeds ~450 net LOC cap, breaks Wave 1 parallelism on ReadRequest, causes double-touch churn before refactors, and violates deep-module ownership.
    - 'Coordinator note for the synthesize retry: besides #1701, re-estimate max_net_loc honestly per task (index-design-depth: 414 warnings in 450; linker-and-reader-contexts: 63 new parameter contexts in 50). Split a task whose honest estimate exceeds ~450 instead of planning budget overrides. Keep the simplest design: no new subsystems.'
    - |-
      AR-009 Blueprint Revision 2 Decision (remediating #1701 & #1702; Design A retained, zero new subsystems):
      1. DependencyGraphData ownership (#1701-1): Moved DependencyGraphData (pub(super) struct in crates/acdd-spec/src/roadmap/types.rs:196, 18 of acdd-spec's 19 field_leak warnings in roadmap/graph.rs) from index-design-depth to core-and-spec-design-depth. Spec audit note: AR-009 spec's index-design-depth target text carries a typo listing DependencyGraphData under acdd-index.
      2. 231st pass_through warning (#1701-2): Accounted for all 231 workspace pass_through warnings (core=12, spec=8, index/src=161, index/build_manifests.rs=1, state=15, src=34). index-design-depth admits crates/acdd-index/build_manifests.rs and crates/acdd-index/build.rs via extend-scope and inlines build_manifests::generate_framework_manifests (1 caller) into build.rs calling generate_framework_manifests_to.
      3. Wave 1 cross-task seam for 17 #[tool(...)] pass_through warnings in src/mcp/tools/mod.rs (#1701-3): Inlining state_tools.rs (599 LOC) + code_tools.rs (897 LOC) into mod.rs (163 LOC) would violate AC-03 (~1,650 LOC). Assigned language-agnostic decorated/attributed boundary entrypoint exclusion to index-design-depth in crates/acdd-index/src/db/lint/design_depth/universal.rs, reusing already-populated IndexedNode.decorators with acdd lint eval pass/fail/skip fixtures. state-and-host-design-depth verifies all 15 acdd-state + 17 non-attributed src/ pass_throughs == 0 in isolated Wave 1, and workspace 0/0 is verified upon Wave 1 convergence before deepen-shallow-modules.
      4. Invariants & AC-03 >1000 LOC files (#1701-4): Added INV-NO-PASS-THROUGH-LAYERS, INV-FIELDS-CHANGED-BY-OWNER, INV-NO-SILENCED-LINTS, INV-PARAMETER-CONTEXTS-ALONG-SEAMS, and INV-HEURISTIC-RULES-LANGUAGE-AGNOSTIC to cited_invariants. Added src/mcp/tools/inputs.rs (1098 prod LOC) to AC-03 touched >1000 LOC files in state-and-host-design-depth so it ends strictly smaller.
      5. Honest max_net_loc re-estimation (#1702, zero task splits or budget overrides needed):
         - core-and-spec-design-depth: 100 (20 pass_through deletions offset DependencyGraphData/ScannedSpec owning methods).
         - index-design-depth: 450 (162 pass_through deletions [-350..-500] + PlaceFrames removal [-60] offset ~229 field_leak owning methods [+180..+280; call sites 1-for-1], collector/binary splits [+50], decorator-exclusion + visibility lint fixtures [+110], and test-support seeder [+80] => ~+40..+280 net prod LOC).
         - state-and-host-design-depth: 400 (32 pass_through deletions [-100] + 148 field_leak owning constructors [+260] + verify.rs/inputs.rs domain splits [+60] => ~+180..+320 net prod LOC).
         - deepen-shallow-modules: 350 (typed reason + hidden-depth metric + eval fixtures + module merges).
         - linker-and-reader-contexts: 150 (63 functions consolidate into ~8-10 clusters reusing 4 existing types [ResolutionInput, semantic_context::Context, SetupFactOutputs, ImportContext] + ~8-10 small structs [+150..+220] vs 63 deleted allows, dead params, and multi-line positional arg lists [-250..-450] => expected net-negative per AC-05; 150 ceiling absorbs rustfmt wrapping/inline tests).
         - state-and-host-contexts: 150 (41 functions across ~6 clusters => expected net-negative per AC-05; 150 ceiling absorbs budget recipient_node_id binding + acdd exec child env isolation).
         - compiler-lint-enforcement: 400 (667 Clippy fixes + [workspace.lints.clippy]).
    - 'Coordinator: #1704 item 1 resolved in the spec — owners and index-design-depth scope now admit crates/acdd-index/build.rs and build_manifests.rs (synced); the index target no longer names DependencyGraphData. Architect: address #1704 items 2-3 in the blueprint.'
    - |-
      AR-009 Blueprint Revision 3 Decision (remediating #1704 & syncing with #1705; Design A retained):
      1. Build scripts scope (#1704-1 / #1705): Commit 1632ca4a admitted crates/acdd-index/build.rs and crates/acdd-index/build_manifests.rs directly into AR-009 owners and index-design-depth scope and removed DependencyGraphData from index-design-depth target. Blueprint updated to use admitted scope directly (no extend-scope required).
      2. Complete cross-crate field_leak census & Wave 0 -> Wave 1 seams (#1704-2): Exhaustive paginated census across all 420 workspace field_leak warnings confirms exactly 13 cross-crate mutations:
         - FileRolePatterns.test (1 in crates/acdd-index/src/pipeline/shared.rs:30): Wave 0 core-and-spec-design-depth adds owning builder/mutator on acdd-core::file_roles::FileRolePatterns/FileRoleConfig (retaining public field compatibility) -> Wave 1 index-design-depth migrates file_role_classifier without editing acdd-core.
         - SubsystemRegistry.{preset,enabled,disabled,required,domains} (5 in crates/acdd-state/src/workflow/inherit.rs:808-828): Wave 0 core-and-spec-design-depth adds owning mutators on acdd-core::subsystems::SubsystemRegistry (preserving INV-CORE-LEAF with no acdd-state dependency, retaining public field compatibility) -> Wave 1 state-and-host-design-depth migrates merge_modules without editing acdd-core.
         - ScannedSpec.doc (1 in crates/acdd-state/src/validate.rs:361): already modeled as Wave 0 -> Wave 1 seam; counted in acdd-state's 140 warnings.
         - ReadRequest (6 in src/mcp/tools/inputs.rs): Wave 1 state-and-host-design-depth constructs via struct literal from normalized locals (Wave 1 stays parallel and disjoint).
         - Corrected acdd-spec's 19 field_leak warnings breakdown to DependencyGraphData (18) + LinkedWsCache (1 at crates/acdd-spec/src/roadmap/graph.rs:649).
      3. Boundary-entrypoint pass_through exclusion guard (#1704-3): Refined index-design-depth's language-agnostic arch.design_depth.pass_through exclusion to key on already-populated IndexedNode.entrypoint (e.g., entrypoint.is_some(), populated as mcp_tool on src/mcp/tools/mod.rs) rather than any non-empty IndexedNode.decorators vec, with an explicit edge case ensuring compiler/cfg attributes (#[inline], #[cfg(...)], where entrypoint is None) are never exempted.
    - 'Owner constraint on the pass_through boundary exclusion: exempt a callable only when the index already assigned it an entrypoint category (any EntrypointCategory from the existing NodeKind→category mapping). Never match a specific category value, attribute text, decorator name, language, or path (no mcp_tool/#[tool]/src/mcp hardcode). Prove it with eval fixtures in at least two languages.'
    - '{"approved_max_net_loc": 140, "reason": "Overrun is rustfmt expansion of ~110 inlined error-constructor call sites (pass_through removal required by AC-01); roadmap field-leak move nets ~0. Within 2x blueprint budget. Wave 0 cross-crate seam methods dropped (no Wave 0 consumer -> unused_public_api); Wave 1 owners migrate those mutations via struct literals."}'
    - 'Supervisor triage of #1711 (routed to build, not rearchitect — no architecture change needed). Closed list: (1) AC-03: crates/acdd-core/src/ports.rs is touched and still 1111 prod lines — split it along a domain seam so it ends below 1000. (2) Inlining created duplicated decisions in provider dispatch and roadmap assembly: give each decision one owner again (a deep owning method/fn, not a pass-through), and make the five touched functions whose cognitive complexity grew no more complex than before. STRUCK: (3) the three Wave 1 owner APIs — superseded by #1710 (no Wave 0 consumer => unused_public_api error; Wave 1 rebuilds with struct literals). Budget: approved_max_net_loc 140 stands; report the engine number if the split needs more.'
    - '{"approved_max_net_loc": 160, "reason": "Owner approval (second raise): ports.rs AC-03 split into ports/{capabilities,budget}.rs plus rustfmt expansion of inlined error constructors. Also: revert the let-else lint workaround in has_enabled_plugin_tool to a plain one-line delegation to is_domain_enabled; the remaining pass_through on it is removed in W1 (state-and-host-design-depth)."}'
    - 'Owner item for state-and-host-design-depth: switch the caller in src/mcp/tools/dispatch.rs to acdd_core::ports::is_domain_enabled and delete the pass-through wrapper has_enabled_plugin_tool in crates/acdd-core/src/ports.rs (extend scope to that file for this deletion only).'
    - 'Owner: docs/adr/ is now admitted (spec owners + core-and-spec-design-depth scope, synced). Update the ports.rs paths to ports/mod.rs in ADR 0004 (lint errors) and ADR 0015. Leave .acdd/lint/zones.yaml to deepen-shallow-modules.'
    - 'Owner item: W0 moved crates/acdd-core/src/ports.rs to crates/acdd-core/src/ports/mod.rs (+ ports/capabilities.rs, ports/budget.rs). Update the stale ports.rs path in .acdd/lint/zones.yaml so its zone still matches.'
    - 'Owner item (adds to #1718): also update crates/acdd-core/src/ports.rs -> ports/mod.rs in docs/reference/tasks.md and docs/reference/workflows.md.'
    - 'Owner: docs/reference/tasks.md and docs/reference/workflows.md are now in core-and-spec-design-depth scope (synced; task branch fast-forwarded). This round: fix #1720 (keep BuiltinRuleId::resolve private; no public SchemaDef::default producing an invalid empty-type schema) AND update the ports.rs -> ports/mod.rs paths in those two reference docs so docs check passes. #1719 for deepen-shallow-modules is superseded for those two files.'
    - 'Supervisor: #1722 and #1723 are the same single item. Closed list: rebuild SchemaDef::array in crates/acdd-core/src/contracts/schema.rs as one struct expression (no Default, no of_type delegation), keep public signatures and wire values. Nothing else. Budget 160 stands (currently 159).'
    - '{"approved_max_net_loc": 170, "reason": "Owner approval (third raise): SchemaDef::array as one full struct literal to clear pass_through (#1722/#1723)."}'
    - 'Supervisor closed list for the next build round (#1731 + #1732): (1) fix the inverted holds_repo_lock flag in admit_lazy_scope/capture_pre_scope (pass !is_save_none; keep the early return when the unlocked plan admits nothing) and add a regression test covering save:none admitting and non-save:none admitting paths (no deadlock, extension committed under the lock with a fresh snapshot). (2) remove the last field_leak at verify/mod.rs:332 via an impl LoadedRunGraph method. (3) #1713/#1714: extend scope to crates/acdd-core/src/ports/mod.rs only, route the caller in src/mcp/tools/dispatch.rs per #1732 item 3 (validate_plugin_tool_name Ok or DIAG_PLUGIN_DOMAIN_DISABLED), delete has_enabled_plugin_tool. (4) AC-03: crates/acdd-state/src/usecases/queries.rs is touched and >1000 lines — make it end smaller (split along a domain seam). Also run tests/acdd and tests/mcp scoped to what you changed.'
    - 'Owner: #1714 moves to deepen-shallow-modules (its scope holds both crates/acdd-core/src/ and src/). Delete CompositeDomainProvider::has_enabled_plugin_tool in crates/acdd-core/src/ports/mod.rs and route the caller in src/mcp/tools/dispatch.rs via validate_plugin_tool_name (Ok or DIAG_PLUGIN_DOMAIN_DISABLED => plugin route), per #1732 item 3.'
    - 'Owner: item 3 of #1733 (has_enabled_plugin_tool) is struck for state-and-host-design-depth and moved to deepen-shallow-modules (ports/mod.rs is reserved there). Do items 1, 2 and 4 of #1733.'
    - 'Supervisor triage of #1736 (routed to build, not rearchitect; no design change needed). Closed list: (1) save:none lazy admission must revalidate the admission against spec owners and the snapshot re-read under repo.lock before committing (owners read before the lock must not be trusted); add a regression test where the owners/scope change between the unlocked plan and the locked commit and the commit follows the fresh state. (2) TransitionPlan: remove the mutable patch accessor and direct field assignments from sibling modules; mutations go through TransitionPlan owner methods. (3) AC-03 complexity: bring run_gate_checks (verify/checks.rs, 22) and verify_memory_spec_evidence (verify/memory_evidence.rs, 53) to <= 20 by splitting along domain seams, without behavior change. Nothing else.'
    - 'Coordinator/owner: build round 1 is incomplete; reopened to build before review. Closed list: (1) #1708 requires proof in at least two languages for the declared-entrypoint pass_through exemption: since the in-memory eval cannot produce entrypoint facts, add indexed seam tests (tests/core or tests/languages) in two languages showing an entrypoint-category callable is exempt and the same shape without an entrypoint is still flagged; do the same pair for the cross-package-adapter exemption. Each exemption must also have a negative row (#[inline]/#[cfg]/plain decorator not exempt). (2) Do the two task items that were skipped — they are in this task''s spec text, not optional: retire the parallel PlaceFrames stack (embed per-frame place sites in the visitor scope frame) and replace the 11,000-file fixture in tests/core/reader_row_limits.rs with an oversized inventory snapshot seeded through an acdd-index test-support seam. Keep everything else from round 1.'
    - 'Polish item (AR-009): state-and-host-design-depth raised two complexity scores above baseline — validate_document 36->39 and attach_container_blackboard_cleanup 20->21 (crates/acdd-state). Bring them back to <= baseline without behavior change.'
    - 'Supervisor triage of #1745 + #1744-class arch findings (routed to build, not rearchitect — all items are code/spec-completeness, no design change). Closed list: (1) pass_through fixed-argument exemption must not exempt plain forwarding to a callee with optional/default parameters: exempt only when the wrapper passes an explicit fixed value; add the indexed Python fixture row Codex reproduced (flagged) next to a true fixed-value facade (exempt). (2) Remove raw &mut field accessors and direct sibling writes on Node (models/types.rs), ParsedManifest (dependency_registry/parser.rs) and linker resolution context: owner methods only. (3) AC-03: the four touched >1000-line files must end strictly smaller (split along domain seams). (4) Complexity: NodeSemanticEntry::ingest and NavigationDetails::serialize <= 20. (5) Remaining spec items of this task: split typed_facts/binary.rs along its codec seam with byte-compatible output (existing commitment/round-trip tests must pass unchanged); move simple_reference out of typescript/types.rs to its owner; fold rust/value_flow/expr/evaluated.rs back into expr.rs. Out of scope: the --no-default-features build failure (pre-existing on baseline). If the budget is exceeded, stop and report the engine number.'
    - 'Owner polish item: acdd-index fails to build with --no-default-features (25 errors, pre-existing since at least v0.8.2): linker/python, linker/rust, linker/typescript import languages::{python,rust,typescript} which only exist behind lang-* features. Gate those linker modules (and their registration) behind the matching lang-* features so cargo check -p acdd-index --no-default-features compiles, and add that check to scripts/check-full-repo.sh (owners will be amended to admit scripts/check-full-repo.sh before polish).'
    - 'Owner items for deepen-shallow-modules (in addition to #1718/#1719/#1734): docs check currently fails on docs/reference/tasks.md:310 linking crates/acdd-state/src/usecases/verify.rs (moved to verify/mod.rs by state-and-host-design-depth) — fix that link and any other stale verify.rs / render_*_markdown / budget_scored_items references under docs/reference/ and docs/architecture/ (indexing.md PlaceFrames). Workers: use the run-worktree binary .worktrees/AR-009-design-depth-remediation-and-comp/target/debug/acdd (it carries Wave 1 lint rule changes).'
    - |-
      Owner decision on the shallow_module allow list (AC-04) + closed list for build round 2 (together with #1753).
      OWNER:
      A) Single-owner toolkits and confined boundaries (fs, git, format, paths, refs, paging, open, commitments codec, SQLite facades/readers, machine tree/schedule, git_ops, lifecycle entry points, ast syntax/relations, profile registries) keep their entries with their reasons: accepted.
      B) Teach the rule, language-agnostically: a module whose external callers all sit in one other module is measured together with that parent module (sole-caller split). Entries like row_decode, tx_ops, shields, python resolution/value_flow, invalidation, framework_packs, rust semantic_context then disappear without allow entries. Eval rows (fail + pass) in at least two languages, shipped in the lint fixtures.
      C) Entrypoint-category callables (existing EntrypointCategory) do not count as module surface, so endpoint modules such as mcp code_tools drop out. Eval rows.
      D) Deepen or merge the vague shared-helper modules (python/common, db/lint/types, linker value_flow/types, linker model/types, languages/types, and any other entry whose reason is only "shared by X"). No allow entry for them.
      The allow list must end strictly smaller than 58 with NO new entries added.
      #1753 items:
      1) No new suppressions (shrink-only).
      2) Fix same-name type confusion: resolve the owning type by its declaring file / node id, not by name.
      3) --write-allow keeps the accepted reason when a legacy reasonless duplicate exists.
      4) Ship the new method-depth eval rows in the lint fixtures, not only via repo config.
      5) AC-03: call_tool complexity back to 33 or below; the touched linker module ends smaller than its baseline.
      If the budget is exceeded, stop and report the engine number.
    - 'Rebuttal on #1757 item 2 (shallow_member_depth decoy row), evidence-backed; row and rule left as in round 2. (a) The prescribed fixture ''use crate::store::Store; pub struct Store; impl Store {..}'' is not Rust: cargo check on that exact crate fails with E0255 (the name Store is defined multiple times). (b) Indexed with the worktree binary, that fixture yields zero calls edges from user.rs/admin.rs to ops.rs (the linker binds the impl to the local Store, so s.op_i() on crate::store::Store resolves nowhere); with no exposed callables the row cannot fail under any ownership rule, so ''keep it a fail row'' is unsatisfiable. The same fixture without the decoy links all 16 calls into ops.rs and fails as expected (methods_of_type_declared_elsewhere_are_surface). (c) In compiling Rust a same-scope import and local type of one name cannot coexist (E0255/E0428; a glob import is shadowed, so the impl really is the local type''s). The only valid collision shape is a path-qualified impl next to a local type, whose impl qualname is src.ops.crate::store::Store vs struct src.ops.Store (verified in the index), and the shipped fail row same_named_local_type_does_not_own_methods covers exactly that and fails. (d) The impl->type binding is not persisted anywhere today (no edge from impl node to its receiver declaration; imports edges in this fixture target module:src/store.rs, not the struct), so an import-precedence lookup in the lint would also misclassify Python ''from a import Api'' followed by a local ''class Api''. Request: accept the round-2 row/rule, or route a persisted impl->receiver-declaration fact to a linker task.'
    - '{"approved_max_net_loc": 180, "reason": "Coordinator one-time raise 150->180: +176 is the new context-type definitions (SubmitSession, EvalCtx, SpecCheckCtx, Presentation, etc.) replacing 41 too_many_arguments signatures plus the budget-approval binding fix; no unrelated growth."}'
    - '#1782 remediation (round 3). Item 1: numeric budget decisions are rejected at post time (WORKFLOW_SCHEMA_INVALID) unless the effective target (node, else recipient_node) is in the container set that latest_container_budget_approval reads for some node whose submit reaches the lookup (save != None, blueprint max_net_loc present). Single owner: budget::is_unbound_budget_approval reuses budget_container_node_ids (now shared with the lookup); design.review added to the rejection rows; t1.build recipient-only approval still binds. Item 2: deleted ResolvedRun (db/state_db/workflow paths derived from self in run_selected; Path::join already keeps absolute paths), GraphInputs (current_root+current_only -> Option<&Path> current_scope, warnings returned), EntryBuilder (task entries built by a local closure, build_spec_entry takes tasks), LensCaps (hard cap read from req.effective_hard_max_bytes()), BarrierReset (EvalCtx forwarded intact + ResetMode), SyncEnv (SyncPlanBuilder now owns snapshot/target it already indexed), SpecChecker (validate_parsed_spec takes SpecCheckCtx + existing ScannedSpec), ClaimEnv (replaced by ClaimRepo{primary,layout,has_git}, used as a unit by claim_with_loaded and plan_claim_worktree). Kept without unpacking, because more than one function uses each as a unit: SwarmEnv (forwarded intact between materialize_swarm_container, append_gate_subtree and CascadeCtx; carries the known_gates index), SpecCheckCtx (forwarded intact from validate_parsed_spec to validate_spec_static_checks, also built by docs.specs and the spec-boundary test), DepScope (consumed by resolve_dep_target and the archive phase resolve_archived_dep). No too_many_arguments allow returned; touched-callable cognitive complexity unchanged or lower vs HEAD (run_inner 48->42); zero arch/duplicates/dead_tails/lint errors.'
    - 'OWNER DECISION on #1808: both residual heuristic edges (pass_through call matching by bare callee name incl. Python local-annotation calls and delegate(x, x); shallow_module crediting same-named methods via calls on an unresolved receiver) are deferred to LS-006 (Language Facts Layer: call-site and receiver facts in LanguageProfile), recorded there as tasks. They are not AR-009 integration blockers. integration_review re-runs with #1804/#1806 closed and #1808 deferred.'
    deferred_findings:
    - 'Minor doc follow-ups from deepen-shallow-modules arch_review: (1) crates/acdd-index/AGENTS.md:8 still names load_file_roles (renamed to FileRoles::load; outside task write scope); (2) docs/reference/configuration.md shallow_module table row omits mention of sole-caller splits and declared entrypoints (already documented in docs/architecture/modularity.md).'
    - 'Minor polish note: crates/acdd-index/src/db/lint/docs_lint.rs:808 has a pre-existing dead statement ''let _ = ArchRuleKind::DocIntegrity;'' that can be deleted in a future cleanup.'
    - Non-blocking edges on compiler-lint-enforcement, not rejection grounds. (1) crates/acdd-state/src/store/sqlite/notify.rs wait discards sock.set_read_timeout; if that call fails while the fd stays readable, recv is not deadline-bounded. A bad fd still errors out of recv and falls through to the bounded cvar wait. (2) crates/acdd-state/src/git_ops/commit.rs idempotent archive recovery still ignores sync_default_index_paths after removing the spec, then returns recovered_idempotently. A failed index refresh leaves the worktree index stale. (3) crates/acdd-spec/src/draft.rs integer/number defaults for non-finite or out-of-i64 minima now render with {:.0} (inf, or the full float) instead of saturating through i64.
    - 'Partial-feature build edge confirmed on the integration candidate. `cargo check -p acdd-index --no-default-features --features lang-python` and the equivalent `lang-rust` command both exit 101 with E0433 at crates/acdd-index/src/languages/toml_manifest.rs:10. The module is enabled by either profile, but only lang-toml enables tree-sitter-toml-ng (crates/acdd-index/Cargo.toml:76–79). Both commands pass with lang-toml added. The same feature declarations, module gate and parser reference exist on the pinned target base. The admitted empty-feature cargo check passes. Follow-up: make the TOML parser dependency explicit for profiles that use it and check both single-language configurations.'
  metrics_summary:
    decisions_count: 30
    deferred_findings_count: 4
    failed_traces: 1
    passed_traces: 58
    task_receipts_count: 7
    tasks_cancelled: 0
    tasks_completed: 7
    tasks_total: 7
    total_claims: 96
    total_review_cycles: 3
    total_traces: 60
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

Classification: about 65 functions thread a shared context, 17 are constructors that want a parameter struct, 18 do too much (cognitive complexity at least 40; their splitting belongs to [LS-007](../LS-007-cognitive-complexity-staged-remediation.md)), and 4 are internal trait defaults that can take the existing `ImportContext`. The estimated effect is about −500 net production lines.

`dev` already denies `dbg_macro`, `todo`, and `unimplemented` (zero violations). This milestone enables the rest of the agent-mistake Clippy lints once their violations are fixed. Pure style lints with hundreds of hits and little signal (`too_many_lines`, which overlaps `LS-007`; `map_unwrap_or`; `redundant_closure_for_method_calls`) stay off.

Non-goals: no behavior change, no change to wire formats or CLI/MCP output, no splitting of oversized callables (owned by `LS-007`), no `allow.yaml` entries for `pass_through` or `field_leak`, and no context type that only renames a parameter list.

## Tasks in this milestone

### task: core-and-spec-design-depth

```yaml
task_ref: core-and-spec-design-depth
target: Inline or deepen the acdd-core and acdd-spec pass-through wrappers (fs, git, format, path_policy facades) and move external field writes on their types behind owning methods or constructors
scope:
- crates/acdd-core/src/
- crates/acdd-spec/src/
- tests/
- docs/architecture/
- docs/adr/
- docs/reference/tasks.md
- docs/reference/workflows.md
- crates/acdd-core/AGENTS.md
- crates/acdd-spec/AGENTS.md
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-009-design-depth--20261214140128-79342-1
  node_cursor: root:core-and-spec-design-depth.deliver
  gate_id: deliver
  worker_id: grok-deliver-ar009-w0
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 9e87076bec35a70e831cfd07af471f863709a30a
  committed_oid: 05a2f7d57442f76c02d2559cfb1db090098f63b4
  accepted_at: 2026-12-14T18:31:38.604Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: net-negative production LOC. Remediates `acdd-core` and `acdd-spec` pass-through wrappers and field leaks in `v0.9.1` before [AR-010](../AR-010-lint-crate-and-subsystem-registry.md) extracts `crates/acdd-lint/` in the next release wave, so `AR-010` moves already-clean code.

### task: index-design-depth

```yaml
task_ref: index-design-depth
target: Inline or deepen the acdd-index pass-through wrappers (semantic/types push helpers, typed_facts, value_flow with_* helpers, linker semantic_context lookups) and give Facts, Node, and the other acdd-index records owning builders so no sibling module writes their fields
scope:
- crates/acdd-index/src/
- crates/acdd-index/build.rs
- crates/acdd-index/build_manifests.rs
- tests/core/
- tests/languages/
- tests/linker/
- tests/query_context/
- crates/acdd-index/AGENTS.md
depends_on:
- core-and-spec-design-depth
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-009-design-depth--20261214140128-79342-1
  node_cursor: root:index-design-depth.deliver
  gate_id: deliver
  worker_id: grok-deliver-ar009-index
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 3550f9e52a54614cdd4cf253417852c36a60aead
  committed_oid: 1c28791f52d4c90d4acdae44968a1cebb1c6a9db
  accepted_at: 2026-12-14T22:17:09.208Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~450` net prod LOC. `Facts` alone carries 127 warnings; split the linker/db part into a follow-up task if the honest estimate exceeds the budget. Before remediating, confirm that `field_leak` reports a Rust `pub(super)` or `pub(crate)` field written from another module in the same file and exempts only truly private fields; fix the visibility fact first if `LS-005` wave 6 did not land that (blackboard #1263). Embed the per-frame place sites in the visitor's scope frame so the parallel `PlaceFrames` stack and its own `ScopeTraversal.places` and `Place.segs` field-leak warnings disappear (blackboard #1193, #1198). Replace the 11,000-file fixture in `tests/core/reader_row_limits.rs` (`inventory_snapshot_reads_over_limit_and_restores_sqlite_cell_cap`) with an oversized inventory snapshot seeded through an `acdd-index` `test-support` seam that keeps the snapshot commitment valid, so the cell-cap proof needs no file tree and no platform path-length budget (LS-005 integration review, blackboard #1280). Split `crates/acdd-index/src/languages/rust/value_flow/collector.rs` (1289 production lines, above the 1200 ceiling) along its domain seams; give `simple_reference` an owner outside `typescript/types.rs` node-kind classification, and fold `rust/value_flow/expr/evaluated.rs` back into `expr.rs` once its siblings no longer need it (language-module format hotfix, blackboard #1289). Also simplify `NavigationDetails::serialize` and `NodeSemanticEntry::ingest` in `crates/acdd-index/src/models/types.rs` below cognitive complexity 20 alongside the `Node.native_semantic` field-leak cleanup, and split `crates/acdd-index/src/typed_facts/binary.rs` (>1,000 prod lines) along its domain seam (e.g., string-table codec) when touching `typed_facts` (LN-005 blackboard #1349, #1433).

### task: state-and-host-design-depth

```yaml
task_ref: state-and-host-design-depth
target: Inline or deepen the acdd-state and host pass-through wrappers and give GateDef, TransitionPlan, ClaimResp, ResolvedWorkflow, and the other state and host records owning constructors or builders so no sibling module writes their fields, keeping their serialized shape
scope:
- crates/acdd-state/src/
- crates/acdd-state/tests/
- src/
- tests/acdd/
- tests/mcp/
- docs/architecture/
- crates/acdd-state/AGENTS.md
- src/AGENTS.md
depends_on:
- core-and-spec-design-depth
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-009-design-depth--20261214140128-79342-1
  node_cursor: root:state-and-host-design-depth.deliver
  gate_id: deliver
  worker_id: grok-deliver-ar009-state
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 0bfd4474acf0872d20b3724f26b29b50f510f788
  committed_oid: d47116bc51caa9da90db175ec3bee1a78e1f62ec
  accepted_at: 2026-12-14T20:53:56.272Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` (parallel with `index-design-depth`) | **Budget**: `~450` net prod LOC. The last of these three tasks to finish confirms that both rules report 0 warnings workspace-wide.
- Also split `crates/acdd-state/src/usecases/verify.rs` (1162 production lines; `handle_verify_with_failure_return` cognitive complexity 63) along its domain seams, moving the lazy scope-admission step (save-none repo lock, spec owners, plan, transaction, snapshot reload) into one owner, collapsing the four `save: none` lock-acquisition sites, and taking that lock only when an unlocked first plan would admit new paths; the hotfix left `verify.rs` at 1178 production lines and the callable at complexity 66 (blackboard #1283, #1288, lazy-scope-admission hotfix).

### task: deepen-shallow-modules

```yaml
task_ref: deepen-shallow-modules
target: 'Own the residual shallow_module baseline left by LS-005: make the rule measure module depth instead of a raw callable ratio (proven with lint eval rows), deepen or merge each genuinely shallow module into its owner, and shrink .acdd/lint/allow.yaml to the entries with an owner-accepted reason'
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
extended_scope:
- path: docs/adr/0001-crate-dag-and-layer-boundaries.md
  reason: CodeMapReader declaration moved from db/facade/codemap_handle.rs to db/facade/codemap.rs (#1757 item 1); ADR 0001 INV-HOST-SQLITE-CONFINED link must follow it or ARCH-DOCS-INTEGRITY-STRICT fails
depends_on:
- index-design-depth
- state-and-host-design-depth
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-009-design-depth--20261214140128-79342-1
  node_cursor: root:deepen-shallow-modules.deliver
  gate_id: deliver
  worker_id: grok-deliver-ar009-shallow
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 8c4792f43fc4aa310b4fb83437a0464ecf46c17d
  committed_oid: cef10ffa2fa853f538adf708f44db17d45e19d46
  accepted_at: 2026-12-15T06:45:25.871Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | **Budget**: `~400` net prod LOC, mostly moved code. Give `.acdd/lint/allow.yaml` entries a typed `reason` field that `--write-allow` preserves; `LS-005` records the reasons as YAML comments, which regeneration drops. Owner decision 2026-12-11 (`LS-005` wave 4): the 57 findings left after `shallow_module` started counting only callables move here instead of being deepened in `LS-005`. Split the deepening into a follow-up task if the honest estimate exceeds the budget. The interim `LS-005` rule counts only free functions; the depth measure counts methods whose owning type is declared in another file and credits private methods as hidden depth, and each remaining entry gets its own reason instead of the shared boilerplate comment (blackboard #1229).

### task: linker-and-reader-contexts

```yaml
task_ref: linker-and-reader-contexts
target: Carry the linker-index, Python per-file relations, value-flow evaluation, symbol query, reader, edit-pulse, Vue setup state, and edge emission clusters through owning context types (reusing ResolutionInput, semantic_context::Context, SetupFactOutputs, and ImportContext), delete dead parameters, and remove every too_many_arguments allow in acdd-index
scope:
- crates/acdd-index/src/
- tests/core/
- tests/languages/
- tests/linker/
- tests/query_context/
- crates/acdd-index/AGENTS.md
depends_on:
- deepen-shallow-modules
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-009-design-depth--20261214140128-79342-1
  node_cursor: root:linker-and-reader-contexts.deliver
  gate_id: deliver
  worker_id: grok-deliver-ar009-linker-ctx
  claim_revision: 1
  contract_revision: 1
  candidate_tree: a2df0854b1bb6a8f507fc2b20d0f738a06506474
  committed_oid: 991a6c1ab2777d771d8ecbef195a6ba4eeef5dce
  accepted_at: 2026-12-15T08:31:43.810Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `3` (parallel with `state-and-host-contexts`) | **Budget**: net-negative production LOC.

### task: state-and-host-contexts

```yaml
task_ref: state-and-host-contexts
target: Carry the submit session through SubmitPreflight, the machine evaluation through one evaluation context and transition sink, and the usecase environment, spec validation, seam traversal, and MCP presentation clusters through owning context types, delete dead parameters, replace the derivable Default impl with a derive, and remove every too_many_arguments allow in acdd-state, acdd-spec, and the host
scope:
- crates/acdd-state/src/
- crates/acdd-state/tests/
- crates/acdd-spec/src/
- src/
- tests/acdd/
- tests/mcp/
- tests/commitment_integrity/spec_boundaries.rs
- docs/architecture/
- crates/acdd-state/AGENTS.md
- src/AGENTS.md
depends_on:
- deepen-shallow-modules
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-009-design-depth--20261214140128-79342-1
  node_cursor: root:state-and-host-contexts.deliver
  gate_id: deliver
  worker_id: grok-deliver-ar009-state-ctx
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 668be2cd4b99890428630b2e0b12e6b699a793fa
  committed_oid: 03626d71c7d08831a6f4d41af80aa2ebc0bc0428
  accepted_at: 2026-12-15T09:25:07.507Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `3` (parallel with `linker-and-reader-contexts`) | **Budget**: net-negative production LOC. A numeric budget approval posted on `decisions` without `node_id` is silently ignored by the submit budget gate (`usecases/submit/budget.rs` `latest_container_budget_approval`; LN-005 blackboard #1458): bind it through `recipient_node_id` as well, or fail the post with a clear error.
- Also isolate the ACDD run environment from child processes: `acdd exec` exports `ACDD_WORKSPACE_ROOT`, `ACDD_WORKTREE`, and `ACDD_RUN` (`src/cli/mod.rs`) into every child, so a `cargo test` started through it passes them on to the CLI tests, whose `acdd` subprocesses then target the run worktree instead of their fixture workspace (LN-005 wave 0 builder report). Either the test harness clears these variables for every `acdd` subprocess it spawns, or `acdd exec` scopes them so test children do not inherit them; prove it with a CLI test that runs under those variables and still targets its fixture.

### task: compiler-lint-enforcement

```yaml
task_ref: compiler-lint-enforcement
target: 'Fix or justify with #[expect(reason)] every violation of let_underscore_must_use, the possible-truncation, wrap, and sign-loss casts, allow_attributes and allow_attributes_without_reason, unused_self, unnecessary_wraps, wildcard_imports, and the excessive-bools lints, remove the remaining non-exempt let _ = x; and _-prefixed silencers, deny those lints in [workspace.lints], and document the lint policy in CONTRIBUTING.md and src/AGENTS.md'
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
depends_on:
- linker-and-reader-contexts
- state-and-host-contexts
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: AR-009-design-depth--20261214140128-79342-1
  node_cursor: root:compiler-lint-enforcement.deliver
  gate_id: deliver
  worker_id: grok-deliver-ar009-compiler-lint
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 2107e67c2e48e39c660c0e50a57bc2ff8f13dc4e
  committed_oid: fa63808efa50c185cf06298758e97479e6dd158c
  accepted_at: 2026-12-15T10:57:18.409Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `4` | **Budget**: `~400` net prod LOC. `let_underscore_must_use` cleans up discarded must-use results here in `v0.9.1`; [LN-006](../LN-006-agent-integrity-and-error-handling-lint-rules.md) later adds the language-agnostic swallowed-error rule for non-`#[must_use]` discards. The Cargo manifest edits are owner-approved (2026-12-11). The `wildcard_imports` fixes include the `use facts::*` glob in `db/lint/hygiene/unused_public_api/mod.rs` (blackboard #1182). Note from RETRO-008 (LN-005 #1476): `ARCH-UNSAFE-CONFINED` in `.acdd/lint/rules.yaml` currently allowlists four scattered `libc` callers (`crates/acdd-index/src/db/cache.rs`, `crates/acdd-state/src/runner/process.rs`, `crates/acdd-state/src/usecases/lifecycle/io.rs`, `src/cli/reload.rs`) alongside confined `acdd-core` FFI/platform owners; consolidating those `libc` calls behind `crates/acdd-core/src/platform/` allows tightening `ARCH-UNSAFE-CONFINED` `exclude_paths`.
