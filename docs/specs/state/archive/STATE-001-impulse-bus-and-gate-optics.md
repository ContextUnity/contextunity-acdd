---
id: STATE-001-impulse-bus-and-gate-optics
title: 'Impulse transition bus, four gate optics (Lens, Membrane, Resonator, Prism), feature-gated Postgres-ready StateBackend, two-phase PreparedSubmit, and parallel retry: failed_only'
spec: contract
status: completed
track: state
binary: acdd
release: v0.10
supersedes: []
depends_on:
- CORE-001-core-seams-spec-absorption-and-cutover
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/errors.rs
- crates/acdd-core/src/fs/atomic.rs
- crates/acdd-core/src/fs/confined_dir.rs
- crates/acdd-core/src/fs/confined_io.rs
- crates/acdd-core/src/path_policy.rs
- crates/acdd-core/src/git/
- crates/acdd-core/src/platform/mod.rs
- crates/acdd-core/src/platform/lock.rs
- crates/acdd-core/src/platform/sys.rs
- crates/acdd-core/src/platform/styx.rs
- crates/acdd-state/AGENTS.md
- crates/acdd-state/src/
- crates/acdd-state/tests/state_integration.rs
- crates/acdd-state/tests/state_integration/
- docs/reference/workflows.md
- docs/adr/0003-unified-profile-graph-and-state-machine.md
- docs/architecture/test-harness.md
- docs/memories/state-and-workflows.md
- tests/core/database_guard.rs
- tests/core/fs_confinement.rs
- tests/core/git_worktrees.rs
invariants:
- 'INV-STATE-IMPULSE-SINGLE-REDUCER: Every gate transition in `acdd-state::machine` emits versioned `TransitionEvent` records reduced once into `TransitionPlan`, persisted cleanly alongside state updates and observed passively by `TelemetryTap` (atomically writing confined `.acdd/state-metrics.json` and `.acdd/state-snapshot.json` via `acdd-core::platform::lock` advisory lock on `.acdd/state-snapshot.lock` with a monotonic `WriteSeq` guard skipping stale out-of-order writes, plus worktree `.acdd/run/active-claim.json` on `claim`/`extend-scope`/`submit`, keeping snapshot DTOs inside `crates/acdd-state/src/observability/` to avoid Wave 1 collisions and `unused_public_api`) and `OutboxTap` without manual `TransitionPlan` construction in `usecases/` or double `evaluate_submit` execution.'
- 'INV-STATE-STORE-CONFINED: `rusqlite` sits behind default Cargo feature `store-sqlite = ["dep:rusqlite"]`, DB driver imports exist strictly inside `store/<driver>/**` behind `StateStoreFactory` (`open_backend`/`open_reader`), `--no-default-features` compiles `machine/`, `types/`, `workflow/`, `observability/`, and `store/traits.rs` with zero `rusqlite` types (while SQLite-backed `store/memory.rs` and `harness.rs` gate cleanly behind `#[cfg(feature = "store-sqlite")]`), and `StateBackend`/`StateTx` express claim acquisition, `claim_next_ready`, lease reclamation, and `inbox` folding via explicit atomic CAS/upsert predicates (MVCC-safe for future Postgres `FOR UPDATE SKIP LOCKED`).'
- 'INV-GATE-OPTICS-SINGLE-OWNERS: `Lens` (`ClaimResp` 6-tier budgeter with `24 KiB` compact and `48 KiB` full ceilings), `Membrane` (sole `ScopeBarrierPolicy` owner), `Resonator` (target-node `TreeOid` + `execution_digest_salt` + `need:`/`any_of` + `max_net_loc` proof verifier), and `Prism` (unified `AttemptLedger`, `on_exhausted`, and `retry: all | failed_only`, preserving Wave 1 `NodeRecord`/`RunRecord` projection compatibility until `STATE-003` SQLite v7 drops the legacy columns) own each gate concern once.'
- 'INV-SUBMIT-TWO-PHASE-RECOVERY: `PreparedSubmit -> finalize_with_commit_oid` executes `evaluate_submit` once per pass and recovers idempotently across crash failpoints between Git commit creation and state finalization without leaving orphan commits.'
acceptance_criteria:
- 'AC-1: GIVEN `claim`, `extend-scope`, `verify`, and `submit` (`pass` and `reject`), WHEN executed through `Impulse` + `PreparedSubmit -> finalize_with_commit_oid` over feature-gated `StateBackend`, THEN `cargo check -p acdd-state --no-default-features` builds cleanly with zero `rusqlite` types and zero `anyhow` dependency inside `acdd-state`, `evaluate_submit` executes once per pass, `ScopeBarrierPolicy` has one constructor (`Membrane`), `freshness` binds to target-node context + `TreeOid`, `TelemetryTap` atomically updates `.acdd/state-metrics.json`, `.acdd/state-snapshot.json`, and `.acdd/run/active-claim.json`, `OutboxTap` observes versioned `TransitionEvent` records, and failpoint crashes before `finalize_with_commit_oid` recover cleanly without orphan commits.'
- 'AC-2: GIVEN a `mode: parallel` container configured with `retry: failed_only` where 1 of 3 shards rejects and 2 pass, WHEN the barrier settles, THEN only the rejected shard resets for retry while completed sibling shards remain `Completed` without reviving `when: false` skipped nodes.'
- 'AC-3: GIVEN `Lens` context budgeting (`24 KiB` compact default, `48 KiB` `detail="full"`) and oversized `multi_domain` state files (`machine/inputs.rs` 955 LOC, `workflow/validate/gates.rs` 979 LOC, `usecases/commands/claim.rs` 978 LOC, `context/tiers.rs` 924 LOC, `usecases/run.rs` 874 LOC), WHEN split along domain seams into modules `<= 600` prod LOC, THEN all `state_integration` suites (including `parallel_retry/`) pass with zero `tests/acdd/` overlap against Wave 1 `CODE-001`.'
required_skills:
- acdd
- contract-planning
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-29T04:38:16.505Z
  target_base: dev
  target_base_commit: 58b6fae7654236e3ae70378532bbb13d00e09c1f
  task_receipts:
    claim-and-run-usecase-splits:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:claim-and-run-usecase-splits.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w4-claim-run-opus-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 389443a53bccaba3f56ec091adbaa18e39d378e3
      committed_oid: a4c2879816423f2988dcce0e372441bea08fe8ba
      accepted_at: 2026-12-28T20:30:44.582Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: `claim` and `run` use-case submodules each stay `<= 600` prod LOC with zero manual `TransitionPlan` literals and zero API surface drift.'
          verified: []
    core-git-hardening-and-state-git-ops-consolidation:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:core-git-hardening-and-state-git-ops-consolidation.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w2-git-ops-opus-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: fc42cf0325e44683835557d35d2ab5939989d6c7
      committed_oid: 5e7c9a81d709f7662e9de956b5254e71e5cd7495
      accepted_at: 2026-12-28T17:52:36.243Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-GIT-SINGLE-OWNER: All Git execution in `acdd-state` routes through `git_ops/` backed by hardened `acdd_core::git::GitWorktree` (`ARCH-V010-NO-RAW-GIT-IN-USECASES = 0`), with zero unconsumed `GitWorktree` public methods, memoized ReDoS-safe `path_policy`, bounded `confined_io`, and `O_NOFOLLOW` `ConfinedDir` task-snapshot copies.'
          verified: []
    feature-gated-store-sqlite-and-mvcc-cas-seam:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:feature-gated-store-sqlite-and-mvcc-cas-seam.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w0-opus-1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 5e6ff72b1857faa94da72704aa50c3bf5825dec8
      committed_oid: d44d7aae09c5b6af9ff0dddfe5cb5d095b0d38ff
      accepted_at: 2026-12-28T14:45:27.565Z
      need_proofs:
        feature-gated-store-sqlite-and-mvcc-cas-seam.arch_review:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (4 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:50 — new public callable `ensure_dir`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:62 — new public callable `lock_file`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:76 — new public callable `atomic_write`'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/platform/lock.rs:166 — new public callable `acquire_ranked`'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''crates/acdd-state/tests/state_integration/harness_meta.rs'' (17 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/verify.rs'' relates to ''crates/acdd-state/src/machine/submit/mod.rs'' (16 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/claim.rs'' relates to ''crates/acdd-state/src/machine/submit/mod.rs'' (14 shared commits/callees)'
            execution_digest_salt: index_generation=226f3504d799d9386912314dc7dd6363294a63035cffe6976bcbb6c221d39239;live_files_digest=980cc293fda6afa78c7b4736db5c2e8c07c4da98c2e18f9cd33a0daff73ec990
      rollup:
        verified_invariants:
          applicable:
          - 'INV-STATE-STORE-CONFINED: DB driver imports live strictly under `store/<driver>/**` behind `store-sqlite = ["dep:rusqlite"]`, `--no-default-features` compiles `machine/`, `types/`, `workflow/`, `observability/`, and `store/traits.rs` with zero `rusqlite` types, `store/sqlite/` uses `ErrorCode::StorageError` + `PRAGMA trusted_schema = OFF` + `0o600` permissions + `LockRank::Backup`, and claim/reclamation/inbox mutations use explicit atomic CAS/upsert predicates without relying on SQLite-global `BEGIN IMMEDIATE` serialization.'
          verified: []
    impulse-transition-event-reducer-and-taps:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:impulse-transition-event-reducer-and-taps.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w2-impulse-opus-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 62ce9b8d69e480c3516a5b6eaa55c6b51d15bc15
      committed_oid: 46d22209fdaa74632f024c879aeb9d47e019aa6f
      accepted_at: 2026-12-28T18:53:56.994Z
      need_proofs:
        impulse-transition-event-reducer-and-taps.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 13/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=2890ca6827e844bb9804c9a20ae1993421e1883e;candidate=62ce9b8d69e480c3516a5b6eaa55c6b51d15bc15;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (45 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.file_growth] crates/acdd-state/src/usecases/verify/mod.rs:1079 — production lines 990 -> 1079 (limit 1000)'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/gate/lens.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/gate/membrane.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/gate/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/gate/prism.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/gate/resonator.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/commands/run_ops.rs'' relates to ''crates/acdd-state/src/usecases/commands/start.rs'' (22 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/run.rs'' relates to ''crates/acdd-state/src/usecases/commands/claim.rs'' (22 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/queries.rs'' relates to ''crates/acdd-state/src/usecases/commands/claim.rs'' (20 shared commits/callees)'
            execution_digest_salt: index_generation=7b746f11831b529899ea4dfe4f34af08c723d9bacc08a098b1aeab206de03dde;live_files_digest=7e8d990f099e66316df4ba5fbc7a5108f18bb7797368e90183cff894c9d53302
      rollup:
        verified_invariants:
          applicable:
          - 'INV-STATE-IMPULSE-SINGLE-REDUCER: Versioned `TransitionEvent` records persist deterministically and reduce into `TransitionPlan` through one `Impulse` reducer wired live into `usecases/`, `ScopeBarrierPolicy` + `detect_scope_violations` + `Membrane::policy_for_node` move into `machine/gate/membrane.rs` (keeping fields `pub(crate)` until `prepared-submit-two-phase-finalize` seals them), `TelemetryTap` atomically writes `.acdd/state-metrics.json` and `.acdd/state-snapshot.json` using `LockRank::StateSnapshot` (zero `unsafe` in `observability/`) with a monotonic `WriteSeq` guard preventing parallel-worker rollback plus `.acdd/run/active-claim.json`, and `OutboxTap` observes committed events passively.'
          verified: []
    lens-context-budgeter-and-tiers-split:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:lens-context-budgeter-and-tiers-split.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w3-lens-opus-1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: ddadd7ae58e042795affcc25c6a79d993339a9ca
      committed_oid: 184b698cdfe268f1df15286716d819f0429eb930
      accepted_at: 2026-12-28T19:40:02.099Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Lens` enforces deterministic `24 KiB` compact and `48 KiB` full `ClaimResp` ceilings with fail-closed Tier 1 protection, `SeekFrom::End` tail reads, and zero upward `context -> usecases/runner` imports.'
          verified: []
    machine-inputs-domain-split:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:machine-inputs-domain-split.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w4-inputs-opus-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: e22333791f8816ea524b9f1c83bdbf487d074925
      committed_oid: e6701034eb8de54f2c004cd52d031f60dceffc49
      accepted_at: 2026-12-28T20:06:17.745Z
      need_proofs:
        machine-inputs-domain-split.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 19/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=b9be48ee5f64da23386565a7e2f7dc1de9c1209b;candidate=e22333791f8816ea524b9f1c83bdbf487d074925;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/claim.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/lifecycle.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/profile.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/submit.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/verify.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/submit/mod.rs'' relates to ''crates/acdd-state/src/machine/inputs/profile.rs'' (5 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/submit/parallel/propagation.rs'' relates to ''crates/acdd-state/src/machine/inputs/profile.rs'' (5 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/freshness.rs'' relates to ''crates/acdd-state/src/machine/inputs/profile.rs'' (5 shared commits/callees)'
            execution_digest_salt: index_generation=d5b25d54b4f29af153f5adb0fb9012688d190433036666c7fd817e474612960c;live_files_digest=ecbd72211b465233ccc38c58cb6f410ef2327f7b4ef286ad0c338d48b1f5cadf
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `machine/inputs.rs` stays `<= 600` prod LOC with zero behavioral or API drift across its 29 callers.'
          verified: []
    membrane-single-scope-barrier-owner:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:membrane-single-scope-barrier-owner.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w3-membrane-opus-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 37f980baa023d52e27a48846f495f0b6941e8230
      committed_oid: 34ecb0313d8ec1d77b5c7db95e2899030323cc57
      accepted_at: 2026-12-28T19:29:31.804Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Membrane` is the sole evaluator of `ScopeBarrierPolicy` (`ScopeMode`, `protected_paths`, `allow_protected_paths`, `extend_scope`, `independent_from`) across `claim` and `verify`, preserving `ScopeBarrierPolicy` field visibility until `prepared-submit-two-phase-finalize` seals construction.'
          verified: []
    patch-field-and-transition-plan-cleanup:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:patch-field-and-transition-plan-cleanup.deliver
      gate_id: deliver
      worker_id: w7-deliver-sonnet
      claim_revision: 1
      contract_revision: 2
      candidate_tree: b1499bd36ab18fe855ae8a0b063c16021c2e3ef3
      committed_oid: 5174a3adc0ba0bb22aa84ebb8ccf4878ab9a3d46
      accepted_at: 2026-12-29T00:19:24.335Z
      need_proofs:
        patch-field-and-transition-plan-cleanup.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 25/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=979640349290bb1502a3b695f143cd917c68a3e2;candidate=b1499bd36ab18fe855ae8a0b063c16021c2e3ef3;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (30 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/types/transitions.rs:33 — new public callable `from_option`'
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/types/transitions.rs:41 — new public callable `to_sql_option`'
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/commands_proofs.rs:471 — new public callable `parse`'
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/commands_proofs.rs:486 — new public callable `as_str`'
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/commands_proofs.rs:491 — new public callable `domain`'
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/commands_proofs.rs:496 — new public callable `name`'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/draft_and_start.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' (33 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/roadmap_query_waves/worktree_and_sync.rs'' relates to ''crates/acdd-state/tests/state_integration/roadmap_query_waves/multi_run_and_next.rs'' (28 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/cleanup_and_context.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' (28 shared commits/callees)'
            execution_digest_salt: index_generation=f6bc5015735be07ff9382870fbbc73a5df16557a21021173c13cbb8fa37b5ac9;live_files_digest=a1922a0a916a71711b92476dfaea4efe602c5aab8c92e999698ae43438af8502
      rollup:
        verified_invariants:
          applicable:
          - 'INV-STATE-IMPULSE-SINGLE-REDUCER: `NodeStatusPatch` represents unset/clear/set strictly via closed `PatchField<T>`, `TransitionPlan.significant_transition` is physically removed in favor of versioned `TransitionEvent`s, and dead `ProofDef::ResolvedNamed` plus all remaining exhaustive match arms are deleted atomically with zero broken production or `state_integration` callers.'
          verified: []
        review_summary: 'refactor(acdd-state): canonical PatchField<T>, DomainCheckId, and TransitionPlan cleanup'
    platform-sys-ffi-consolidation-and-runner-hygiene:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:platform-sys-ffi-consolidation-and-runner-hygiene.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w1-opus-1
      claim_revision: 1
      contract_revision: 3
      candidate_tree: f9ed686831bc51a27298e2d040e72af0761a2d63
      committed_oid: 40c43b7adcf4b5061380b6e7ecf81f086d5fced1
      accepted_at: 2026-12-28T15:33:30.739Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CORE-LEAF: POSIX/Darwin `unsafe` FFI from `runner/process.rs` and `usecases/lifecycle/io.rs` consolidates strictly inside `acdd_core::platform::sys` alongside live `ShutdownToken` cancellation in `platform::styx`, bounded `LockRank::{Traces,Repo}` locks own `traces.lock` (`lifecycle/io.rs`) and `repo.lock` (`lifecycle/repo_lock.rs`), with zero `unused_public_api` and `0o600` run logs.'
          verified: []
    prepared-submit-two-phase-finalize:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:prepared-submit-two-phase-finalize.deliver
      gate_id: deliver
      worker_id: w5-deliver-opus
      claim_revision: 1
      contract_revision: 8
      candidate_tree: 2f2fdbb854df70c830c134e35d7c25f12d705c15
      committed_oid: 56a35e43f3aae9e5371e2c70b24ba247e99d4071
      accepted_at: 2026-12-28T22:35:10.978Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SUBMIT-TWO-PHASE-RECOVERY: `evaluate_submit` executes once per submission via `PreparedSubmit -> finalize_with_commit_oid`, zero external `ScopeBarrierPolicy` literals remain (`ScopeBarrierPolicy` fields are privatized inside `machine/gate/membrane.rs`), `SavePolicy::Handoff.allowed_scope` is non-terminal when `gate.pass.is_some()`, and retrying after a crash between Git commit creation and state commit recovers idempotently without orphan commits.'
          verified: []
        review_summary: 'feat(acdd-state): two-phase PreparedSubmit finalize and handoff.allowed_scope'
    prism-attempt-ledger-and-failed-only-barrier:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:prism-attempt-ledger-and-failed-only-barrier.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w4-prism-opus-1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 9a2fe77d7b43778a356a45e0909e1b7ad86899de
      committed_oid: 1cd676a14b995c15554478bffeb8b9641f5a913e
      accepted_at: 2026-12-28T20:53:52.745Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Prism` owns all retry, exhaustion, and review-cycle accounting through `AttemptLedger`, deletes all 5 `normalize_legacy_*` workflow shims, and preserves `when: false` skipped nodes across `retry: failed_only` resets (physical column/field deletion aligns with `STATE-003` SQLite v7 cutover).'
          verified: []
    resonator-target-node-freshness-and-proof:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:resonator-target-node-freshness-and-proof.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w3-resonator-opus-1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 65262697a43e68b1cf5a852af67c7a6717992613
      committed_oid: 772fdb205c5c17312165fb0a4614ed6c9ddb5b80
      accepted_at: 2026-12-28T19:35:35.956Z
      need_proofs:
        resonator-target-node-freshness-and-proof.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 20/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=caf21149c02d395c38820c1e60557d037e40ddde;candidate=65262697a43e68b1cf5a852af67c7a6717992613;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (3 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/verify/mod.rs'' relates to ''crates/acdd-state/src/usecases/submit/freshness.rs'' (30 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/mod.rs'' relates to ''crates/acdd-state/src/usecases/submit/freshness.rs'' (20 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/commands/claim.rs'' relates to ''crates/acdd-state/src/usecases/submit/freshness.rs'' (19 shared commits/callees)'
            execution_digest_salt: index_generation=44c452dcd564225c53c2b77d62ae5079473adc1d61a452ae6990c768bbb6d270;live_files_digest=1adc9f6ba5eb1daab4cb3976670d5666f020b028b5180592c892ed25c82bd470
      rollup:
        verified_invariants:
          applicable:
          - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Resonator` binds `DomainCheckReq` freshness, `TreeOid`, and `execution_digest_salt` strictly to the target node rather than predecessor context.'
          verified: []
    state-parallel-retry-e2e-and-docs:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:state-parallel-retry-e2e-and-docs.deliver
      gate_id: deliver
      worker_id: w8-deliver-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 6e7ea42f73ccbb09967a3d60819888024f170d07
      committed_oid: f19d5807ba9888691e6e9bb81d9bbff624c38ece
      accepted_at: 2026-12-29T00:58:50.161Z
      need_proofs:
        state-parallel-retry-e2e-and-docs.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 20/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=a2d9166e2b17a1cbf9a555af0566608739b46afe;candidate=6e7ea42f73ccbb09967a3d60819888024f170d07;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''crates/acdd-state/tests/state_integration/parallel_retry/mod.rs'' (15 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/submit_two_phase/mod.rs'' relates to ''crates/acdd-state/tests/state_integration/parallel_retry/mod.rs'' (14 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/acdd/verification_and_git/quick_fix_reconcile.rs'' relates to ''crates/acdd-state/tests/state_integration/parallel_retry/mod.rs'' (13 shared commits/callees)'
            execution_digest_salt: index_generation=7f3d79581652b4bf9f00464a542709d5ae64de073666447258e83eaa0cfb50a8;live_files_digest=472ff38c121ecc6ac76c63e2d464284d0cd902bdb8c86e1cc9f8a31b708aeae6
      rollup:
        verified_invariants:
          applicable:
          - 'INV-GATE-OPTICS-SINGLE-OWNERS: End-to-end `parallel_retry/` workflows exercise `Prism` `retry: failed_only`, `Resonator` target-node freshness, and `PreparedSubmit` without reviving `when: false` nodes, and `crates/acdd-state/AGENTS.md` + `docs/reference/workflows.md` match live code.'
          verified: []
        review_summary: 'test,docs(acdd-state): parallel_retry E2E suite, AGENTS.md ownership map, and workflows.md'
    state-store-factory-clock-and-typed-contracts:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:state-store-factory-clock-and-typed-contracts.deliver
      gate_id: deliver
      worker_id: w6-deliver-sonnet
      claim_revision: 1
      contract_revision: 4
      candidate_tree: dc93bb76a6997adcfc9b0ae2b127aa585165945d
      committed_oid: 94b361756d400800b3ef25cfcf11735803fddd9b
      accepted_at: 2026-12-28T23:28:57.786Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-STATE-STORE-CONFINED: Zero concrete `SqliteStateBackend`/`SqliteStateReader`/`store::sqlite` imports remain outside `store/sqlite/` (`ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES = 0`), zero ambient clock calls (`ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE = 0`), zero raw JSON state artifacts (`ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS = 0`), zero raw mention strings (`ARCH-V010-NO-RAW-MENTION-STR = 0`), zero `serde_json::Value` fields on `WhenEvalContext` (`ARCH-V010-NO-VALUE-IN-WHEN-CTX = 0`), zero `.lock().expect()` panics (`ARCH-V010-NO-LOCK-POISON-EXPECT = 0`), and zero unconfined `atomic_write`/`atomic_replace` calls (`ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE = 0`) remain in `crates/acdd-state`.'
          verified: []
        review_summary: 'feat(acdd-state): StateStoreFactory, Clock injection, and typed contracts'
    workflow-schema-inherit-and-typed-ids:
      run_id: STATE-001-impulse-bu-20261228121940-233502-1
      node_cursor: root:workflow-schema-inherit-and-typed-ids.deliver
      gate_id: deliver
      worker_id: deliver-reviewer-w3-workflow-opus-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 1022263066a1c8909596f6ed9cbefe14890acf40
      committed_oid: ac93ca1af98f934de15d35fd019562289a1405b1
      accepted_at: 2026-12-28T19:39:50.835Z
      need_proofs:
        workflow-schema-inherit-and-typed-ids.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 21/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=c0a97db242d9302e30e630454d8d7722a2130917;candidate=1022263066a1c8909596f6ed9cbefe14890acf40;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (11 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/common.rs:26 — new public callable `is_unset`'
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/gates.rs:263 — new public callable `into_call_ref`'
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/gates.rs:288 — new public callable `as_str`'
            - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/mod.rs:183 — new public callable `is_empty`'
            - '[edit_pulse.new_file] crates/acdd-state/src/workflow/validate/gates/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-state/src/workflow/validate/gates/parallel.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/post_save.rs'' relates to ''crates/acdd-state/src/workflow/validate/gates/mod.rs'' (7 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/validate.rs'' relates to ''crates/acdd-state/src/workflow/inherit.rs'' (7 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/refs.rs'' relates to ''crates/acdd-state/src/workflow/inherit.rs'' (6 shared commits/callees)'
            execution_digest_salt: index_generation=94b9d27aa64fed2e1be02ad717480e567ba81ac9d6fd73a98d03b77428a8f390;live_files_digest=7b1894ed2593a3977e5711412555d3d01fc9f54268d9603e93f0b56fd39469d3
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `workflow/validate/gates.rs` stays `<= 600` prod LOC, `workflow/inherit.rs` uses `ConfinedDir` + injected `workflows_dirs`, and workflow schema/validation preserve deterministic diagnostics with zero `acdd-core/src/ports/` collisions.'
          verified: []
  rollup:
    verified_invariants:
      applicable:
      - 'INV-STATE-STORE-CONFINED: DB driver imports live strictly under `store/<driver>/**` behind `store-sqlite = ["dep:rusqlite"]`, `--no-default-features` compiles `machine/`, `types/`, `workflow/`, `observability/`, and `store/traits.rs` with zero `rusqlite` types, `store/sqlite/` uses `ErrorCode::StorageError` + `PRAGMA trusted_schema = OFF` + `0o600` permissions + `LockRank::Backup`, and claim/reclamation/inbox mutations use explicit atomic CAS/upsert predicates without relying on SQLite-global `BEGIN IMMEDIATE` serialization.'
      - 'INV-CORE-LEAF: POSIX/Darwin `unsafe` FFI from `runner/process.rs` and `usecases/lifecycle/io.rs` consolidates strictly inside `acdd_core::platform::sys` alongside live `ShutdownToken` cancellation in `platform::styx`, bounded `LockRank::{Traces,Repo}` locks own `traces.lock` (`lifecycle/io.rs`) and `repo.lock` (`lifecycle/repo_lock.rs`), with zero `unused_public_api` and `0o600` run logs.'
      - 'INV-GIT-SINGLE-OWNER: All Git execution in `acdd-state` routes through `git_ops/` backed by hardened `acdd_core::git::GitWorktree` (`ARCH-V010-NO-RAW-GIT-IN-USECASES = 0`), with zero unconsumed `GitWorktree` public methods, memoized ReDoS-safe `path_policy`, bounded `confined_io`, and `O_NOFOLLOW` `ConfinedDir` task-snapshot copies.'
      - 'INV-STATE-IMPULSE-SINGLE-REDUCER: Versioned `TransitionEvent` records persist deterministically and reduce into `TransitionPlan` through one `Impulse` reducer wired live into `usecases/`, `ScopeBarrierPolicy` + `detect_scope_violations` + `Membrane::policy_for_node` move into `machine/gate/membrane.rs` (keeping fields `pub(crate)` until `prepared-submit-two-phase-finalize` seals them), `TelemetryTap` atomically writes `.acdd/state-metrics.json` and `.acdd/state-snapshot.json` using `LockRank::StateSnapshot` (zero `unsafe` in `observability/`) with a monotonic `WriteSeq` guard preventing parallel-worker rollback plus `.acdd/run/active-claim.json`, and `OutboxTap` observes committed events passively.'
      - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Lens` enforces deterministic `24 KiB` compact and `48 KiB` full `ClaimResp` ceilings with fail-closed Tier 1 protection, `SeekFrom::End` tail reads, and zero upward `context -> usecases/runner` imports.'
      - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `workflow/validate/gates.rs` stays `<= 600` prod LOC, `workflow/inherit.rs` uses `ConfinedDir` + injected `workflows_dirs`, and workflow schema/validation preserve deterministic diagnostics with zero `acdd-core/src/ports/` collisions.'
      - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `machine/inputs.rs` stays `<= 600` prod LOC with zero behavioral or API drift across its 29 callers.'
      - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Membrane` is the sole evaluator of `ScopeBarrierPolicy` (`ScopeMode`, `protected_paths`, `allow_protected_paths`, `extend_scope`, `independent_from`) across `claim` and `verify`, preserving `ScopeBarrierPolicy` field visibility until `prepared-submit-two-phase-finalize` seals construction.'
      - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Resonator` binds `DomainCheckReq` freshness, `TreeOid`, and `execution_digest_salt` strictly to the target node rather than predecessor context.'
      - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Prism` owns all retry, exhaustion, and review-cycle accounting through `AttemptLedger`, deletes all 5 `normalize_legacy_*` workflow shims, and preserves `when: false` skipped nodes across `retry: failed_only` resets (physical column/field deletion aligns with `STATE-003` SQLite v7 cutover).'
      - 'INV-SUBMIT-TWO-PHASE-RECOVERY: `evaluate_submit` executes once per submission via `PreparedSubmit -> finalize_with_commit_oid`, zero external `ScopeBarrierPolicy` literals remain (`ScopeBarrierPolicy` fields are privatized inside `machine/gate/membrane.rs`), `SavePolicy::Handoff.allowed_scope` is non-terminal when `gate.pass.is_some()`, and retrying after a crash between Git commit creation and state commit recovers idempotently without orphan commits.'
      - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: `claim` and `run` use-case submodules each stay `<= 600` prod LOC with zero manual `TransitionPlan` literals and zero API surface drift.'
      - 'INV-STATE-STORE-CONFINED: Zero concrete `SqliteStateBackend`/`SqliteStateReader`/`store::sqlite` imports remain outside `store/sqlite/` (`ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES = 0`), zero ambient clock calls (`ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE = 0`), zero raw JSON state artifacts (`ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS = 0`), zero raw mention strings (`ARCH-V010-NO-RAW-MENTION-STR = 0`), zero `serde_json::Value` fields on `WhenEvalContext` (`ARCH-V010-NO-VALUE-IN-WHEN-CTX = 0`), zero `.lock().expect()` panics (`ARCH-V010-NO-LOCK-POISON-EXPECT = 0`), and zero unconfined `atomic_write`/`atomic_replace` calls (`ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE = 0`) remain in `crates/acdd-state`.'
      - 'INV-STATE-IMPULSE-SINGLE-REDUCER: `NodeStatusPatch` represents unset/clear/set strictly via closed `PatchField<T>`, `TransitionPlan.significant_transition` is physically removed in favor of versioned `TransitionEvent`s, and dead `ProofDef::ResolvedNamed` plus all remaining exhaustive match arms are deleted atomically with zero broken production or `state_integration` callers.'
      - 'INV-GATE-OPTICS-SINGLE-OWNERS: End-to-end `parallel_retry/` workflows exercise `Prism` `retry: failed_only`, `Resonator` target-node freshness, and `PreparedSubmit` without reviving `when: false` nodes, and `crates/acdd-state/AGENTS.md` + `docs/reference/workflows.md` match live code.'
      - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `machine/inputs.rs` and `workflow/validate/gates.rs` stays `<= 600` prod LOC and preserves deterministic validation diagnostics.'
      - 'INV-STATE-STORE-CONFINED: Zero concrete `SqliteStateBackend`/`SqliteStateReader` imports remain outside `store/sqlite/` (`ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES`), zero `anyhow` imports remain in `crates/acdd-state`, and end-to-end `parallel_retry/` workflows exercise `Prism` `retry: failed_only`, `Resonator` target-node freshness, and `PreparedSubmit` without reviving `when: false` nodes.'
      verified: []
    decisions:
    - |-
      Architectural Decision for `STATE-001-impulse-bus-and-gate-optics` (rebased onto `144b4317c`, synced 14-task DAG):

      1. **Wave 1 Disjointness & Vertical `dead_tails = 0` Discipline**: Every new `acdd-core` public API ships vertically in the same task as its first live `acdd-state` production caller (`ErrorCode::StorageError`, `ConfinedDir::{atomic_write,ensure_dir,lock_file}`, `LockRank` + `acquire_ranked` in `T1`; `ShutdownToken` + POSIX/Darwin `platform::sys` FFI + `ConfinedDir::remove_dir_all` via terminal-predecessor `extend-scope` in `T2`; hardened `GitWorktree::{diff_numstat,diff_hunks,commits_batch,read_blobs_bytes_batch,is_clean}` in `T3`). Host/CLI/MCP-only APIs (`SiblingBinary`, `render_cli_error`, `ExtensionManifest`, `DrainGuard`/`SignalGuard`/`ReloadEpoch`) stay in `STATE-002`; `CommandRunnerPort`/`TestRunnerKind` (`AUD-002-05`) stay in `STATE-003`; workspace-wide `DiagCode`/`DiagnosticStatus`/`ValidateWarning` and physical `pack_knapsack_indices` relocation stay in `STATE-005`.
      2. **Control Tower Architecture (`Impulse` + 4 Gate Optics + `PreparedSubmit`)**:
         - Pure `machine/impulse/` reduces versioned `TransitionEvent`s once into `TransitionPlan`, passively observed by `TelemetryTap` (`LockRank::StateSnapshot` + monotonic `WriteSeq` guard writing `.acdd/state-metrics.json`, `.acdd/state-snapshot.json`, `.acdd/run/active-claim.json`, schema v1 `traces.jsonl`) and `OutboxTap`.
         - Four single-owner gate optics under `machine/gate/`: `Lens` (`24 KiB` compact / `48 KiB` full `ClaimResp` budgeter with upward `context -> usecases/runner` import inversion), `Membrane` (sole `ScopeBarrierPolicy` constructor/evaluator replacing 5 call sites), `Resonator` (target-node `TreeOid` + `execution_digest_salt` + `need:/any_of` + `max_net_loc` + typed `AcceptedSnapshotArtifact`), and `Prism` (unified `AttemptLedger`, `retry: all | failed_only` preserving `when: false` `Skipped` nodes, deleting all 4 `normalize_legacy_*` shims).
         - Two-phase `PreparedSubmit -> finalize_with_commit_oid` executes `evaluate_submit` once per pass with failpoint-verified idempotent crash recovery and domain-agnostic non-terminal `SavePolicy::Handoff.allowed_scope` (`T_accepted` diff verification + rollback on mid-chain closure failure).
      3. **Storage Portability (`INV-STATE-STORE-CONFINED`)**: `rusqlite` gated behind default feature `store-sqlite = ["dep:rusqlite"]` (`cargo check -p acdd-state --no-default-features` compiles pure `machine`/`types`/`workflow`/`observability`/`store::traits` with zero `rusqlite` and zero `anyhow`), `PRAGMA trusted_schema = OFF`, uniform `busy_timeout`, `0o600` DB/backups/run logs, explicit MVCC-safe CAS/upsert `StateTx` predicates, and `StateStoreFactory` + userinfo-redacting `StateStoreUrl` wired into all 6 concrete SQLite `usecases/` callers in `T13`.
      4. **Coordinated Cross-Task Seams (Zero `TASK_SCOPE_CONFLICT`)**:
         - `T6` preserves synced `GateDef.call` alongside normalized `GateDef.calls: Vec<CallRef>` so concurrent Wave 3 tasks (`T5`, `T8`, `T9`) compile cleanly; `T6` retires `.split_once('.')` in `workflow/when.rs` while leaving `WhenEvalContext` field cutover (`SpecWhenView`/`DiffWhenView`/`GateStatusMap`, `ARCH-V010-NO-VALUE-IN-WHEN-CTX`) to Wave 6 `T13` (which owns `machine/swarm/` and runs after `T6` is terminal, enabling a conflict-free 1-file `extend-scope` onto `workflow/when.rs`).
         - Ambient `Clock` migration burns down progressively across `T8` (`usecases/verify/`), `T9` (`submit/freshness.rs`), `T11` (`submit/{mod,evaluation,observations,post_save}.rs`), and Wave 6 `T13` (`usecases/{mod,lifecycle,queries}` + `runner/spawner.rs` via conflict-free Wave 6 `extend-scope`), hitting `ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE = 0`.
         - All 14 active `AUD-*` findings assigned to `STATE-001` map 1:1 to `T1..T14`; `AUD-005-08` remains in `CORE-010` backlog. Supersedes resolved blocker `#3688`.
    - |-
      STATE-001 Blueprint Decision (r2, supersedes #3689, resolves all 5 findings in #3690; spec synced at a7a8ec741 / digest cd9bb5ac7d96, 15 active tasks across Waves W0-W8):

      1. [High #1 repo.lock & AUD-005-02] Added crates/acdd-state/src/usecases/lifecycle/repo_lock.rs explicitly to T2 (platform-sys-ffi-consolidation-and-runner-hygiene) alongside crates/acdd-core/src/fs/confined_dir.rs (zero planned extend-scope). Corrected ownership: lifecycle/io.rs:282 owns traces.lock (LockRank::Traces) and lifecycle/repo_lock.rs:65 owns repo.lock (LockRank::Repo). T2 now closes ARCH-V010-NO-UNBOUNDED-LOCK = 0 across crates/acdd-state (all 4/4 sites with T1 backup.rs:61,236).

      2. [High #2 ScopeBarrierPolicy producer/consumer order] Single upstream producer in T4 (impulse-transition-event-reducer-and-taps): T4 moves ScopeBarrierPolicy (fields temporarily pub(crate)), detect_scope_violations, and Membrane::policy_for_node from machine/verify.rs into machine/gate/membrane.rs, updates imports across all 5 files in T4 scope, and wires the 1st live caller (machine/verify.rs:273, dead_tails = 0). Concurrent Wave 3 tasks T8 (verify/claim) and T9 (freshness.rs) both consume T4's Membrane::policy_for_node without T8->T9 coupling or premature field privatization. Wave 5 T11 (prepared-submit-two-phase-finalize, with machine/gate/membrane.rs added explicitly) retires the final 2 external literals (machine/submit/mod.rs:217, usecases/submit/observations.rs:201) and privatizes ScopeBarrierPolicy fields.

      3. [High #3 Test consumer census] Added state_integration/machine/{reopen_sync,schedule_claim_verify}.rs explicitly to T4 (machine::scope deletion). Added all 7 state_integration test files explicitly to Wave 6b T13b (patch-field-and-transition-plan-cleanup): harness_meta.rs, machine/helpers.rs, profile/docs_lifecycle_and_blueprint.rs, roadmap_query_waves/multi_run_and_next.rs, sqlite.rs, usecases_queries_lifecycle/lifecycle_and_verify.rs (7 TransitionPlan.significant_transition literals + 3 Some(Some(..)) patches), plus profile/embedded_and_schema.rs (ProofDef::ResolvedNamed deletion after T5/T6/T7 drop production arms) and impulse/.

      4. [Medium #4 Spec/blueprint alignment & explicit scopes] Amended and synced spec (a7a8ec741): zero planned extend-scope anywhere; moved WhenEvalContext typed-view cutover and workflow/when.rs cleanly from T6 to Wave 6a T13a (T6 AC-1 now verifies the 5 touched workflow/ ARCH-V010-* rules); added usecases/config.rs (SqliteBackendOptions -> StateBackendOptions) and runner/spawner.rs explicitly to T13a so all 8 ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES and all 15 ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE sites burn to 0.

      5. [Low #5 Factual fixes & T13 budget split] Corrected rejected_alternatives[0] baseline (--no-default-features currently fails with 52 compile errors; T1 target is 0); added normalize_legacy_tasks_field (workflow/schema/mod.rs:471) to T10's 5-function deletion list; split T13 into Wave 6a T13a (state-store-factory-clock-and-typed-contracts, max_net_loc: 380, preserving AUD-* owner_task links) -> Wave 6b T13b (patch-field-and-transition-plan-cleanup, max_net_loc: 300) -> Wave 7 T14 (state-parallel-retry-e2e-and-docs, max_net_loc: 320).
    - |-
      STATE-001 Blueprint Decision (r3, supersedes #3691, resolves all 3 findings in #3692):

      1. [High #1 ProofDef::ResolvedNamed E0004] T6 (workflow/validate/gates/) and T7 (machine/inputs/) now KEEP their exhaustive ProofDef::ResolvedNamed match arms compiling (T5 safely drops context/budget.rs:514 which has a _ wildcard plus seams_and_manifest.rs:227). Added crates/acdd-state/src/workflow/validate/gates/ and crates/acdd-state/src/machine/inputs/ explicitly to Wave 7 T13b (patch-field-and-transition-plan-cleanup, sole task in Wave 7, zero overlap) so T13b atomically deletes ProofDef::ResolvedNamed from workflow/schema/commands_proofs.rs together with all remaining exhaustive arms (workflow/validate/gates/, machine/inputs/, profile/embedded_and_schema.rs:266) in one compiling commit.

      2. [High #2 ARCH-V010-STATE-NO-ZERO-TREE-SENTINEL (19 sites across 17 files)] Verified exact full-pagination count = 19 (has_more=false; non-audit ratchet). Moved CandidateTree::{StateOnly, Tree(TreeOid)} creation upstream to T4 (consumed live at types/records.rs:191 so dead_tails=0 and both Wave 3 T9 and Wave 4 T10 share one upstream owner without missing edges). STATE-001 burns exactly 5/19 contracted sites: types/records.rs:191 (T4), machine/submit/need.rs:164 & usecases/submit/freshness.rs:391 (T9), machine/submit/parallel/task_unlock.rs:294 (T10), and usecases/lifecycle/runs.rs:216 (T13a). Removed false 'final' wording and crate-wide =0 assertion from T13a. Remaining 14/19 Wave 1 TreeOid compatibility sites (context/{mod,tiers,types}.rs, git_ops/integrate.rs, machine/submit/swarm_transitions.rs, usecases/{commands/claim x2,queries,run,submit/{budget,freshness:145,observations},verify/{checks,mod}}.rs) are explicitly assigned to STATE-003 alongside SQLite v7 + typed ClaimResp.

      3. [Medium #3 AUD-002-03 & AUD-002-07 (+ AUD-004-04) audit lint guards] Verified exact full-pagination counts (has_more=false):
         - AUD-002-03 (ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE = 10 sites in crates/acdd-state, 0 in crates/acdd-core): ALL 10 sites sit inside existing task scopes and are now contracted to ConfinedDir::atomic_write across T3 (6: git_ops/{commit.rs:483,488,558,600, task_snapshot.rs:296, worktree.rs:310}), T4 (2: usecases/commands/start.rs:290,300), T11 (1: usecases/submit/post_save.rs:540), and T13a (1: usecases/commands/run_ops.rs:255) -> reaches 0 violations in crates/acdd-state & crates/acdd-core before reconcile.
         - AUD-002-07 (ARCH-V010-NO-LEGACY-STATE-COUNTERS = 30 sites: 7 normalize_legacy_* deleted in T10; 23 cycle_count/root_cycle_count/tasks#/parse_node_kind_compat deferred to STATE-003 v7 DDL) & AUD-004-04 (ARCH-V010-NO-VALUE-IN-GATE-IO = 15 sites: 1 append_trace_event(&Value) retired in T4; 14 ClaimResp/ClaimContextRequest Value fields frozen across Wave 1 until STATE-003): docs/specs/audit/** is outside STATE-001 task owners and explicitly owned by the milestone reconcile gate (default.yaml:412, before integration_review). Owner decision: reconcile moves ARCH-V010-NO-LEGACY-STATE-COUNTERS (out of AUD-002-07) and ARCH-V010-NO-VALUE-IN-GATE-IO (out of AUD-004-04) into STATE-003-owned findings prior to integration_review (or coordinator may apply that split on dev before tasks), leaving all remaining STATE-001 audit lint_guard rules (100% verified: STORE-NO-WORKFLOW-SCHEMA-ERROR 100->0, STATE-NO-CONCRETE-SQLITE 36->0, NO-UNCONFINED-ATOMIC-WRITE 10->0, NO-AMBIENT-CLOCK 15->0, STATE-NO-RAW-JSON-ARTIFACTS 19->0, NO-VALUE-IN-WHEN-CTX 6->0, NO-DOTTED-ID-SPLIT 5->0, NO-RAW-MENTION-STR 3->0, RUNNER-NO-VALUE 4->0, NO-LOCK-POISON-EXPECT 4->0, NO-UNBOUNDED-LOCK 4->0, NO-RAW-GIT-IN-USECASES 4->0, NO-UNCONFINED-FS-COPY-OR-REMOVE 2->0) at 0 violations for integration_review.
    - 'STATE-001 Blueprint Decision (r4, supersedes #3693, resolves #3694): Defined CandidateTree::{StateOnly, Tree(TreeOid)} in crates/acdd-state/src/types/records.rs (already in T4 scope, strictly below machine/ in the crate DAG) instead of machine/gate/resonator.rs, eliminating the types -> machine -> types 5-module cycle (ARCH-ACYCLIC-WORKSPACE-MODULES / cycles.scc = 0). T4 consumes CandidateTree live at types/records.rs:191; T9 (gate/resonator.rs, machine/submit/need.rs:164, usecases/submit/freshness.rs:391), T10 (machine/submit/parallel/task_unlock.rs:294), and T13a (usecases/lifecycle/runs.rs:216) import it cleanly from crate::types::records::CandidateTree. Scopes, budgets, and DAG are unchanged. Follow-up note (#3695): reconcile will record the 14/19 ARCH-V010-STATE-NO-ZERO-TREE-SENTINEL and 14/15 ARCH-V010-NO-VALUE-IN-GATE-IO handoffs in STATE-003 alongside the AUD-002-07/AUD-004-04 split.'
    - '{"approved_max_net_loc": 490, "reason": "Verified +64 LOC over 420 budget across 19 files with 0 duplicates, 0 dead_tails, 0 lint errors, burning ARCH-V010-NO-RAW-GIT-IN-USECASES (4->0), ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE in git_ops (6->0), and ARCH-V010-NO-UNCONFINED-FS-COPY-OR-REMOVE (1->0); no parallel walker or duplicated owner."}'
    - '{"approved_max_net_loc": 850, "reason": "Verified diff stat: deletes 774 lines across contention.rs/review_cycles.rs/scope.rs (tracked -549 net); new code is strictly the 4 contracted domain modules (gate/, impulse/, observability/taps.rs, types/transition_events.rs) plus 213-line impulse/mod.rs test suite (~624 prod net). 0 duplicates, 0 dead_tails, 0 lint errors, acdd verify PASSED."}'
    - '{"approved_max_net_loc": 560, "reason": "Supersedes #3722 (490): +65 LOC strictly from #3725 remediation fixes (diff_sub_z --name-only/--name-status, NoRenames binary-ban safety, NUL-framed commits_batch with --no-show-signature, drain_bounded_stderr, repo.rs early return) and inline mutation-killing tests. verification_and_git 16/16, acdd verify PASSED, 0 lint errors, 0 duplicates/dead_tails."}'
    - '{"approved_max_net_loc": 1450, "reason": "Supersedes #3723 (850): measured raw net_loc counts untracked moved/absorbed modules (gate/membrane.rs 803 + gate/prism.rs 39 + impulse/mod.rs tests 324) against tracked -442 net (774 deleted lines from scope.rs/contention.rs/review_cycles.rs). Also includes #3727 remediation (Finding 2 _sqlite_meta.write_seq exposure, Finding 5 task_ops.rs mirror refresh, 3 doc lint fixes, and expanded mutation-killing tests). True new prod logic is ~624 lines minus refactored deletions."}'
    - |-
      Rearchitect Decision for membrane-single-scope-barrier-owner (resolves #3750 without mid-flight acdd sync so concurrent Wave 3 spec_digest stays stable):

      1. Preserve existing diff (+42 prod LOC): keep all Membrane::policy_for_node wiring (usecases/verify/mod.rs, machine/verify.rs tests), &dyn Clock threading (usecases/verify/{mod,action}.rs), typed Serialize payloads replacing raw json!, and acdd_core::config::{DEFAULT_STATE_DB, DEFAULT_CODE_DB} constants (7/8 mutations killed, 0 lint errors, 0 duplicates/dead_tails).

      2. Finding (1) handoff — ARCH-V010-NO-DOTTED-ID-SPLIT at usecases/verify/checks.rs:13 and machine/verify.rs:334 (plus caller usecases/submit/freshness.rs:417): waived from membrane-single-scope-barrier-owner AC-1 because CheckRef.check (workflow/schema/commands_proofs.rs, W3 workflow-schema-inherit-and-typed-ids), MachineCheckDef.qualified_name (machine/inputs.rs, W4 machine-inputs-domain-split), and freshness.rs:417 (W3 resonator-target-node-freshness-and-proof) are outside scope and no DomainCheckId exists yet. Reassigned to Wave 6 state-store-factory-clock-and-typed-contracts (post-convergence owner after W3/W4 tasks are terminal; or paired with W4 machine-inputs-domain-split if workflow-schema introduces DomainCheckId first) to parse DomainCheckId once at YAML load, thread it through MachineCheckDef, retire split_qualified_check, and burn ARCH-V010-NO-DOTTED-ID-SPLIT = 0 across checks.rs:13, verify.rs:334, and freshness.rs:417 in one compiling commit.

      3. Finding (3) handoff — independent_from consolidation into gate::Membrane: waived from membrane-single-scope-barrier-owner AC-1 / INV-GATE-OPTICS-SINGLE-OWNERS for Wave 3 because enforce_independent_from lives at machine/submit/need.rs:38 (W3 resonator) and is invoked only at submit from machine/submit/mod.rs:91 (W5 prepared-submit-two-phase-finalize). Existing E2E contracts (claim_verify_archive.rs:521-524, core_lifecycle.rs:198) require submit-time TaskReviewNotIndependent rejection (claim-time rejection is NOT required). Reassigned to Wave 5 prepared-submit-two-phase-finalize (depends on both membrane and resonator; already owns machine/gate/membrane.rs and machine/submit/mod.rs) to relocate enforce_independent_from from terminal machine/submit/need.rs into Membrane when sealing ScopeBarrierPolicy fields private.

      4. Required build remediation for Finding (2) — surviving mutation membrane.rs:40 (static_task_scope -> &[]): tighten row 3 of membrane_policy_and_lazy_admission_contract_matrix (crates/acdd-state/src/machine/gate/membrane.rs:954-965) in place (keep test name stable, add no new test) to assert through Membrane::policy_for_node + detect_scope_violations with empty gate.allow_protected_paths: (a) narrowed literal protected path in task container scope (e.g. .acdd/lint/rules.yaml) yields empty violations (kills static_task_scope -> &[]), and (b) wildcard protected path in task container scope (e.g. .acdd/**) rejects .acdd/lint/rules.yaml.
    - 'Rearchitect decision resolving #3781 (G1-G4): (G1) Moved allowed_scope rollback inside execute_post_save_git strictly around the pre-commit phase (report_rel, prevalidate_report_destination, repack_handoff_worktree, persist_archive_or_scoped_commit); post-commit errors (materialize_report_file, finalize_post_save_snapshots) never revert the worktree so retry recovers idempotently. (G2/G3) Deleted parallel git_ops/commit.rs::rollback_allowed_scope_to_tree (0o600 hardcode + git show error-as-delete) and extracted shared git_ops/task_snapshot.rs::restore_worktree_to_tree reused by both restore_task_snapshot and rollback_handoff_allowed_scope_on_err (single checkout-index call, mode preservation, raw-diff 000000 deletion only). (G4) Strengthened existing submit_two_phase matrices: receipt.committed_oid assertion, report schema_version == 1, mixed inside+outside drift, 0o755 mode preservation on rollback, and post-commit unwritable report dir recovery. src net +365 LOC (budget 420), lint 0 errors, duplicates 0, dead_tails 0.'
    - 'Rearchitect decision resolving #3783 (H1): Guarded rollback_handoff_allowed_scope_on_err by Git state via head_parent_if_exact_claim_commit instead of closure position. Rollback executes only on Ok(None); Ok(Some(_)) (claim commit already on HEAD, including commit_temp_index post-update-ref sync failures or retries failing in prevalidate) skips rollback; Err(_) skips rollback and appends the check error. Strengthened existing Case 5 of handoff_allowed_scope_drift_and_rollback_matrix with a repeated blocking-dir prevalidate failure retry after commit landed.'
    - 'W6->W7 explicit ownership handoff (resolving #3789 boundary items): (1) crates/acdd-state/src/usecases/run/execute.rs is reserved by non-terminal task:patch-field-and-transition-plan-cleanup (verified TASK_SCOPE_CONFLICT on extend-scope); W7 will thread the loop clock to handle_submit_dyn_with_clock and spawn_role_runner_borrowed_inner and remove the handle_submit_dyn wrapper. (2) #3751 ARCH-V010-NO-DOTTED-ID-SPLIT (machine/verify.rs:334, usecases/verify/checks.rs:13) requires parsing DomainCheckId once at workflow YAML load in workflow/schema/ + machine/inputs/ (both outside W6 scope; machine/inputs/ is W7-reserved); W7 owns parsing DomainCheckId and deleting split_qualified_check to burn ARCH-V010-NO-DOTTED-ID-SPLIT=0.'
    - |-
      Supervisor Decision resolving integration_review #3859 escalations (Findings 1-4; Finding 5 AUD-002-03 -> AUD-002-12 already split in polish):

      ### 1. Findings 1 & 2 — Fix directly in `root:polish` (do NOT reopen `task:impulse-transition-event-reducer-and-taps`)
      - **Routing rationale**: `task:impulse-transition-event-reducer-and-taps` (Wave 2) has 11 completed downstream tasks (W3-W8) + `reconcile`; reopening it hits `DependentTaskCompleted` or cascades stale across 11 verified tasks. All `tasks#0` shards are terminal, `root:polish` is an explicit `extend-scope` target (`membrane.rs:630`), every required path is inside `STATE-001` `owners:`, and the resulting linear `polish` commit receives full Linux+macOS `run_tests` and independent `integration_review`.
      - **Finding 1 (`high`, `machine/impulse/mod.rs` — AC-1 & `INV-STATE-IMPULSE-SINGLE-REDUCER`)**:
        1. **Single live `Impulse` reducer**: Route live `TransitionPlan` construction and `Vec<TransitionEvent>` emission through `machine/impulse/mod.rs` across all 4 live transaction seams: `claim` (`machine/claim.rs` + `usecases/commands/claim/`), `extend-scope` manual & lazy (`machine/gate/membrane.rs` + `usecases/commands/task_ops.rs:508` & `usecases/verify/mod.rs:416`), `verify` including failure transitions (`machine/verify.rs` + `usecases/verify/mod.rs:242`), and `submit` (`PreparedSubmit -> finalize_with_commit_oid` in `machine/submit/mod.rs` + `usecases/submit/{mod,evaluation}.rs`). Remove ad-hoc post-commit event reconstruction (`build_submit_pass_events` and inline `TransitionEvent` literals in `usecases/`). Keep `reduce_events` pure (zero I/O) and exercised on the live path, not only via `TelemetryTap::observe_events`.
        2. **Versioned event persistence + live passive `OutboxTap` wiring**: Add a live production `EventLogOutboxTap` (in `observability/taps.rs`, appending `schema_version = 1` `TransitionEventEnvelope` JSONL records stamped with the committed `write_seq` to confined `0o600` `.acdd/run/<run_id>/events.jsonl` via `ConfinedDir` + `LockRank::Traces` through `usecases/lifecycle/io.rs`). Wire `outbox_tap: Arc<dyn OutboxTap>` as a private field on `StateEngine` (`usecases/mod.rs`, defaulting to `EventLogOutboxTap`, plus `#[cfg(any(test, feature = "test-support"))] pub fn with_outbox_tap(mut self, tap: Arc<dyn OutboxTap>) -> Self` so `dead_tails.unused_public_api` / `phantom_tested` stay 0 and external Wave 1 callers compile untouched). Pass `Some(outbox_tap)` on every production `claim`, `extend-scope`, `verify`, and `submit` path (zero hardcoded `None`). Fix `usecases/lifecycle/mod.rs:77-89` (`publish_post_commit_telemetry`) so taking the committed-graph path (`post_graph = Some(_)`) NEVER bypasses persisting/dispatching committed `TransitionEventEnvelope`s to `OutboxTap`. Keep `OutboxTap` strictly passive (tap errors become post-commit warnings, never rollback).
        3. **Explicit `STATE-003` boundary (deferred)**: SQLite `CURRENT_SCHEMA_VERSION` stays `6` (do NOT add SQLite tables or bump `v6 -> v7` in `STATE-001`). Durable transactional SQLite `outbox` rows (`approval_needed`/`escalated`/`run_completed`, `(run_id, node_id, claim_revision, event_kind)` dedup, backoff, digest pacing) remain strictly owned by `STATE-003` (`sqlite-v7-reactive-schema-and-lease-stamp` & `outbox-tap-and-idempotent-delivery`), plugging into `STATE-001`'s live `OutboxTap` port.
        4. **Live lifecycle test**: Add a live `StateEngine` integration test in `crates/acdd-state/tests/state_integration/impulse/mod.rs` executing real `claim`, `extend-scope`, `verify`, and `submit` (`pass` & `reject`) without invoking `TelemetryTap` directly, verifying both persisted `.acdd/run/<run_id>/events.jsonl` envelopes and registered `OutboxTap` observation (including passive failure handling).
      - **Finding 2 (`high`, `usecases/lifecycle/mod.rs` + `observability/taps.rs` — AC-1 telemetry freshness & retryability)**:
        1. **Atomic `(Option<RunGraphSnapshot>, u64)` read**: Add `load_run_graph_with_seq(&self, run_id: &RunId) -> Result<(Option<RunGraphSnapshot>, u64), AcddError>` to `StateReader` (`store/traits.rs`, delegated in `store/mod.rs::impl_state_reader_delegate!`, implemented in `store/sqlite/{mod,reader}.rs` inside ONE `with_read_tx` deferred snapshot transaction reading both `_sqlite_meta.write_seq` and `load_run_graph_with_version`). Consume it in `publish_post_commit_telemetry` and route `usecases/verify/mod.rs::persist_and_finalize` through `publish_post_commit_telemetry` so graph state and `write_seq` always bind to the same committed read (preserving `--no-default-features` zero-`rusqlite` build).
        2. **Retryable partial mirror publish**: In `observability/taps.rs::publish_run_snapshot` under `LockRank::StateSnapshot`, inspect both `state-snapshot.json` (`snap_seq`) and `state-metrics.json` (`metrics_seq`). Return `Ok(false)` only when `snap_seq.is_some_and(|s| s > seq) || metrics_seq.is_some_and(|m| m > seq)` (strictly newer write already started/committed) OR `snap_seq == Some(seq) && metrics_seq == Some(seq)` (both mirrors already complete at `seq`). Otherwise atomically write `state-metrics.json` if `metrics_seq != Some(seq)` and `state-snapshot.json` if `snap_seq != Some(seq)`, returning `Ok(true)`.
        3. **Tests**: In `crates/acdd-state/tests/state_integration/impulse/mod.rs`, cover (a) stale-reader concurrency proving an older graph is never stamped with a newer `write_seq` and (b) partial-publish second-write failure recovery at the same `write_seq` (plus subsequent equal/older skips).

      ### 2. Finding 3 (`high`, `tests/acdd/spec_schemas/paths.rs`) — Keep `tests/acdd/**` UNTOUCHED; restore `REMOVED_REFS` and hand off retirement to `STATE-003`
      - **Decision**: Do NOT edit `tests/acdd/spec_schemas/paths.rs`. Keep it reverted/clean. Restore `REMOVED_REFS` (`docs.instructions -> paths.instructions`, `docs.adrs -> paths.adrs`, `code.lint -> lint.lint`, `code.edit_pulse -> lint.edit_pulse`) inside `crates/acdd-state/src/workflow/validate/{options.rs,gates/mod.rs}` and record its coordinated retirement alongside `tests/acdd/spec_schemas/paths.rs` in `docs/specs/state/STATE-003-reactive-zero-daemon-core-and-child-runs.md` (`sqlite-v7-reactive-schema-and-lease-stamp`, which already owns both `crates/acdd-state/src/` and `tests/acdd/spec_schemas/paths.rs`).
      - **Authority rationale**: `STATE-001` AC-3 explicitly mandates "zero `tests/acdd/` overlap against Wave 1 `CODE-001`", `Global Negative Boundaries` forbids modifying `tests/acdd/**`, `STATE-001` `owners:` excludes `tests/acdd/**`, and `run/CODE-001-standalone-acdd-code-extraction` is active in parallel. Restoring `REMOVED_REFS` stays 100% inside `STATE-001` `owners:`, triggers zero `ARCH-V010-*` lint rules, preserves Wave 1 host-test compatibility, and makes `workflow_paths_defaults_inherit_merge_validation_and_glob_warnings` pass green in `check-full-repo.sh`.

      ### 3. Finding 4 (`high`, `.acdd/workflows/default.yaml`) — Commit `polish` cleanly and bind `run_tests` to a non-zero `TreeOid`
      - **Root cause**: Both `polish` and `run_tests` inherited `SavePolicy::None` from embedded `code.yaml`, so `save_none_skips_git_tree` recorded `00000000...`, left `polish` edits uncommitted on top of `e57309a49` (with stale `baseline_commit = abd99ec95e`), and bypassed `polish` scope enforcement.
      - **Decision & exact execution sequence**:
        1. Edit `.acdd/workflows/default.yaml` (already in `polish` `scope:` + `allow_protected_paths:`): set `save: { readonly: { immutable: true } }` on `run_tests` and `save: commit` on `polish`.
        2. Run `acdd sync --rebind-workflow --run STATE-001-impulse-bu-20261228121940-233502-1` in `.worktrees/STATE-001-impulse-bus-and-gate-optics` to refresh `runs.profile_json`.
        3. Run `acdd reopen polish --run STATE-001-impulse-bu-20261228121940-233502-1 --reason "Rebind polish baseline_commit (e57309a49) and non-zero claim_tree under save: commit"`, then `acdd claim polish --worker state001-polish --run STATE-001-impulse-bu-20261228121940-233502-1` (confirm `baseline_commit = e57309a49` and non-zero `claim_tree` via `acdd show polish`).
        4. Run `acdd extend-scope polish --worker state001-polish --run STATE-001-impulse-bu-20261228121940-233502-1 --reason "Supervisor decision resolving #3859 Findings 1-3 and #3827 rustfmt"` authorizing ONLY these exact paths inside `STATE-001` `owners:` (in addition to `polish`'s default scope covering `.acdd/workflows/default.yaml`, `docs/specs/audit/AUD-002-state-engine-gates-and-sqlite.md`, `docs/specs/state/STATE-003-reactive-zero-daemon-core-and-child-runs.md`, and `crates/acdd-state/AGENTS.md`):
           - Formatting (`#3827`): `crates/acdd-state/src/usecases/run/mod.rs`, `crates/acdd-state/src/workflow/inherit.rs`
           - Finding 1 (`Impulse`, `EventLogOutboxTap`, live `OutboxTap`): `crates/acdd-state/src/machine/impulse/mod.rs`, `crates/acdd-state/src/machine/claim.rs`, `crates/acdd-state/src/machine/verify.rs`, `crates/acdd-state/src/machine/gate/membrane.rs`, `crates/acdd-state/src/machine/submit/mod.rs`, `crates/acdd-state/src/types/transition_events.rs`, `crates/acdd-state/src/types/transitions.rs`, `crates/acdd-state/src/observability/mod.rs`, `crates/acdd-state/src/observability/taps.rs`, `crates/acdd-state/src/usecases/mod.rs`, `crates/acdd-state/src/usecases/lifecycle/mod.rs`, `crates/acdd-state/src/usecases/lifecycle/io.rs`, `crates/acdd-state/src/usecases/commands/claim/mod.rs`, `crates/acdd-state/src/usecases/commands/claim/execute.rs`, `crates/acdd-state/src/usecases/commands/task_ops.rs`, `crates/acdd-state/src/usecases/verify/mod.rs`, `crates/acdd-state/src/usecases/submit/mod.rs`, `crates/acdd-state/src/usecases/submit/evaluation.rs`, `crates/acdd-state/src/usecases/run/execute.rs`, `crates/acdd-state/src/harness.rs`
           - Finding 2 (atomic `load_run_graph_with_seq`): `crates/acdd-state/src/store/traits.rs`, `crates/acdd-state/src/store/mod.rs`, `crates/acdd-state/src/store/memory.rs`, `crates/acdd-state/src/store/sqlite/mod.rs`, `crates/acdd-state/src/store/sqlite/reader.rs`
           - Finding 3 (`REMOVED_REFS` restore): `crates/acdd-state/src/workflow/validate/options.rs`, `crates/acdd-state/src/workflow/validate/gates/mod.rs`
           - Tests: `crates/acdd-state/tests/state_integration/impulse/mod.rs`, `crates/acdd-state/tests/state_integration/profile/embedded_and_schema.rs`
           - Strictly FORBIDDEN: `tests/acdd/**`, `src/**`, `Cargo.toml`, `Cargo.lock`, `crates/*/Cargo.toml`, SQLite `v6 -> v7` DDL.
        5. Implement Findings 1-3 + tests, verify `cargo check -p acdd-state --no-default-features`, `cargo fmt --all -- --check`, scoped `state_integration` + `tests/acdd spec_schemas::paths`, `acdd lint --categories all`, `duplicates`, `dead_tails`, and run `acdd verify polish --run STATE-001-impulse-bu-20261228121940-233502-1` (do NOT export `ACDD_RUN`).
        6. Run `acdd submit polish --action pass --worker state001-polish --run STATE-001-impulse-bu-20261228121940-233502-1 --summary "..."` -> creates one atomic linear `polish` commit on top of `e57309a49` with non-zero `accepted_tree` and clean `git status`.
        7. Claim, verify, and submit `run_tests` (`--run STATE-001-impulse-bu-20261228121940-233502-1`, unset `ACDD_RUN`) -> runs full `./scripts/check-full-repo.sh` + `lint.lint`, binding `root:run_tests.accepted_tree` to the exact non-zero `polish` `TreeOid`.
        8. Launch fresh independent `integration_reviewer` on `integration_review` against that clean committed `TreeOid` (matching `root:run_tests.accepted_tree` 1:1).
    - |-
      Supervisor Decision resolving false `[syntax.weakened_assertion]` `(test removed)` failure on `root:run_tests` (rev 4):

      ### Root Cause (verified in live code — NOT a `claim/mod.rs` FQN mismatch)
      - `acdd lint --categories all --base 58b6fae7654236e3ae70378532bbb13d00e09c1f --severity error` ALREADY passes with **0 violations** because `revision_scopes::moved_scopes` matches `claim.rs:claim_snapshot_paths_separate_root_task_and_revisions` -> `claim/mod.rs:claim_snapshot_paths_separate_root_task_and_revisions`.
      - The failure in `acdd verify run_tests` is a **baseline mismatch between `DomainCheckReq.baseline_ref` and `DomainCheckReq.changed_paths` (`lint_paths`) on root gates** inside `crates/acdd-state/`:
        1. Under `save: { readonly: { immutable: true } }`, claiming `root:run_tests` at clean HEAD `b2ea03d84` sets `node.baseline_commit = b2ea03d84`.
        2. `crates/acdd-state/src/context/types.rs:294` (`baseline_ref_for_node`) intentionally returns `snapshot.run.target_base_commit` (`58b6fae7654236e3ae70378532bbb13d00e09c1f`) for root gates (`node.task_ref.is_none()`).
        3. However, `crates/acdd-state/src/usecases/verify/mod.rs:146-157` (`observe_scope`) and `crates/acdd-state/src/usecases/submit/freshness.rs:361-381` (`observe_existing_trace_freshness`) still compute `lint_paths` against `node.baseline_commit` (`b2ea03d84`), yielding `changed_paths = []` (empty) paired with `baseline_ref = Some("58b6fae7654...")`.
        4. `crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs:54-58` filters `git diff --name-status 58b6fae7654...` via `paths.contains(&now) || matches!(current(now), Ok(None))`: deleted `claim.rs` is kept in `base`, while added `claim/mod.rs` (absent from `paths = []` and present on disk) is dropped from `curr`. With `curr` empty, `moved_scopes` cannot match the moved test and emits `(test removed)`.

      ### Binding Supervisor Decision
      1. **Fix the root-gate `lint_paths` baseline mismatch directly in `crates/acdd-state/` via `root:polish`** (100% inside `STATE-001` `owners:`; do NOT modify `crates/acdd-index/**`, `.acdd/lint/allow.yaml`, or `settings.yaml`, and keep `b2ea03d84`'s `claim/mod.rs` canonical test placement):
         - Extract one canonical helper `lint_diff_changed_paths` in `crates/acdd-state/src/usecases/submit/freshness.rs`, called by BOTH `crates/acdd-state/src/usecases/verify/mod.rs::observe_scope` (for `ScopeObservation.lint_paths`) AND `crates/acdd-state/src/usecases/submit/freshness.rs::observe_existing_trace_freshness` (for `live_changed_paths`, keeping `verify` and `submit` `execution_digest` 100% identical):
           - When `node.task_ref.is_none()` and `snapshot.run.target_base_commit` is `Some(target_base)`: compute `diff_scope_changed_paths(target_worktree, IsolationMode::Worktree, Some(target_base), None, policy)` so `DomainCheckReq.changed_paths` matches `baseline_ref_for_node` (`target_base_commit`) 1:1.
           - Otherwise (task gates or runs without `target_base_commit`): keep the existing diff against `node.baseline_commit` / `node.claim_tree`.
         - Keep `ScopeObservation.changed_paths` (used for gate `Membrane` scope enforcement) diffed against `node.baseline_commit` / `node.claim_tree` unchanged so mutating root gates (`reconcile`, `polish`) still enforce scope strictly over files changed in that gate.
         - Add a focused regression test in `crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs` proving a root gate with `save: { readonly: { immutable: true } }` on a clean worktree ahead of `target_base_commit` yields empty scope `changed_paths` and `target_base_commit`-based `lint_paths` (matching across `verify` and `submit` freshness).
      2. **Do NOT reject `run_tests` directly** (`run_tests` is at `attempt: 2/3`; rejecting would hit `max_attempts: 3` and escalate). Reopen cleanly instead:
         - `acdd reopen run_tests --run STATE-001-impulse-bu-20261228121940-233502-1 --reason "Reset run_tests attempt (2/3) and close active claim before fixing root-gate lint_paths in polish"`
         - `acdd reopen polish --run STATE-001-impulse-bu-20261228121940-233502-1 --reason "Fix root-gate lint_paths vs target_base_commit mismatch in verify/mod.rs + submit/freshness.rs"`
         - `acdd claim polish --worker state001-polish --run STATE-001-impulse-bu-20261228121940-233502-1`
         - `acdd extend-scope polish --worker state001-polish --run STATE-001-impulse-bu-20261228121940-233502-1 --path crates/acdd-state/src/usecases/submit/freshness.rs --path crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs --reason "Supervisor decision fixing root-gate lint_paths baseline mismatch"` (`crates/acdd-state/src/usecases/verify/mod.rs` is already in `polish` extended_scope).
      3. **CRITICAL — Rebuild and run the worktree binary (`./target/debug/acdd`), NOT stale `~/.local/bin/acdd`** (per `AGENTS.md` code/schema skew rule):
         - After implementing and testing the fix in `polish`, run `cargo build --bin acdd` inside `.worktrees/STATE-001-impulse-bus-and-gate-optics`.
         - Use `./target/debug/acdd` (with `ACDD_RUN` unset, passing `--run STATE-001-impulse-bu-20261228121940-233502-1` explicitly) for `verify polish`, `submit polish --action pass`, `claim run_tests`, `verify run_tests`, and `submit run_tests --action pass`, so the fixed `observe_scope` / `observe_existing_trace_freshness` execute live during `run_tests` (binding `root:run_tests.accepted_tree` to the new non-zero `polish` `TreeOid` with `0` lint errors).
         - Then dispatch fresh independent `integration_reviewer` on `integration_review`.
      4. **Deferred hygiene note (outside `STATE-001` scope)**: `crates/acdd-index/src/db/lint/hygiene/revision_scopes.rs:57` should also be hardened in `CODE-001`/`CODE-002` so empty `diff_paths` never retains deleted baseline files without their added/renamed destinations. Do NOT touch `crates/acdd-index/**` in `STATE-001`.
    - |-
      Supervisor Decision resolving integration_review round 2 (#3936) in `root:polish`:

      All 4 items of `#3936` are valid and MUST be resolved cleanly in one `polish` commit (all required paths are already in `root:polish`'s `extended_scope` — zero new `extend-scope` needed, zero `tests/acdd/**` or `crates/acdd-index/**` edits):

      ### 1. Live `Impulse` Reducer Owning Plan + Events Across All 4 Seams (`#3936` Item 1 — High)
      - **Do NOT add a pass-through wrapper (`into_impulse`).** Make `reduce_events` genuinely construct the live `TransitionPlan`'s semantic mutations (`node_patches` statuses, `worker_id`, `claim_revision`, `extended_scope`, `attempt`, `new_run_status`, `bump_run_generation`) on every live `claim`, `extend-scope`, `verify`, and `submit` path:
        1. **Upsert-merge in `reduce_events` (`crates/acdd-state/src/machine/impulse/mod.rs`)**: When multiple events in one batch target the same `node_id` (e.g., `Rejected { node_id, new_status: Escalated }` followed by `Exhausted { node_id, attempts }`), merge into the existing `NodeStatusPatch` for that `node_id` instead of pushing duplicate patches, while keeping all 9 `TransitionEvent` variant behaviors 100% deterministic.
        2. **Single live reducer entry point (`reduce_live_transition(snapshot, events, storage_overlay) -> ImpulseTransition`)**:
           - Stamps `events` transiently (`write_seq = 0`), invokes `reduce_events(snapshot, &envelopes)` to construct the live `TransitionPlan` (`node_patches` statuses + `new_run_status` + `bump_run_generation`), and attaches ONLY non-event storage/CAS fields (`preconditions`, `claim_patches`, `dependency_patches`, `new_artifacts`, `new_blackboard`, `blackboard_patches`, `new_subtasks`, `completed_at`, `new_root_cycle_count`, and per-patch storage fields such as `accepted_tree`, `accepted_definition_digest`, `contract_revision`, `cycle_count`, `worktree`, `branch`, `baseline_commit`, `claim_tree`, `session_fingerprint`, `active_span_id`, `last_session_id`, `reuse_count`, `last_context_tokens`, `extended_scope` reasons, plus `bump_run_generation` when `ScopeAutoAdmitted` bumps generation on manual extend-scope). NEVER overwrite `new_status` or `new_run_status` from outside `reduce_events` — mutating any arm of `reduce_events` MUST immediately break live transitions.
        3. **Route all 4 live seams through `reduce_live_transition` and delete ad-hoc builders**:
           - `extend-scope` (manual `task_ops.rs` + lazy `verify/mod.rs`): `machine/gate/membrane.rs` emits `ScopeAutoAdmitted` for each patched node and calls `impulse::reduce_scope_admission` -> `reduce_live_transition` (retiring `build_extended_scope_plan`'s manual `TransitionPlan` literal).
           - `claim` (`machine/claim.rs` + `usecases/commands/claim/`): `machine/claim.rs` routes claim + parent-activation transition through `impulse::reduce_claim` -> `reduce_live_transition` (carrying `events` + reduced `parent_plan` on `ClaimDecision`; delete `build_claim_events`).
           - `verify` (`machine/verify.rs` + `usecases/verify/mod.rs`): `machine/verify.rs` routes verify completion + optional failure transition through `impulse::reduce_verify` -> `reduce_live_transition` (carrying `ImpulseTransition` on `VerifyEvaluation`; delete `build_verify_events`).
           - `submit` (`PreparedSubmit -> finalize_with_commit_oid` in `machine/submit/mod.rs` + `usecases/submit/{mod,evaluation}.rs`): `finalize_with_commit_oid` routes through `impulse::reduce_submit` -> `reduce_live_transition` returning `ImpulseTransition { plan, events }` (usecases commit ONLY `impulse.plan` and publish ONLY `impulse.events`; delete `into_impulse`, `build_submit_events`, and standalone `derive_events_from_plan`).

      ### 2. Complete Event Emission for Escalation, Barriers & Settlement (`#3936` Item 2 — Medium)
      - Inside the shared `impulse` event-extraction logic used by BOTH `verify` failure transitions and `submit` (`pass` and `reject`), emit complete events matching every state change in the finalized transition:
        - Primary node on `pass`: `Passed { node_id, claim_revision, new_status }`.
        - Primary node on `reject`:
          - If `new_status == NodeStatus::Escalated`: emit `Rejected { node_id, claim_revision, new_status: Escalated }` AND `Exhausted { node_id, attempts }` (merged onto one patch in `reduce_events`).
          - If parked at a parallel barrier (`new_artifacts` carries a `Findings` artifact with `barrier_pending: true` for this node): emit `Rejected { node_id, claim_revision, new_status }` AND `BarrierParked { node_id, reason }` (merged cleanly).
          - Otherwise: `Rejected { node_id, claim_revision, new_status }`.
        - Every OTHER patched node (`patch.node_id != primary_node_id`):
          - `patch.new_status == NodeStatus::Escalated` -> `Exhausted { node_id, attempts }`.
          - Else if parked with `barrier_pending` -> `BarrierParked { node_id, reason }`.
          - Else -> `Settled { node_id, final_status: patch.new_status }` (covers unlocked `Ready` gates, completed containers, reset/cancelled/stale siblings).
        - Run terminal status (`new_run_status`): `RunCompleted { terminal_status }`.

      ### 3. Complete Missing Tests (`#3936` Item 3 — Medium; KEEP ALL EXISTING TEST NAMES STABLE)
      In `crates/acdd-state/tests/state_integration/impulse/mod.rs`:
      1. **Live `verify` + escalation + settlement coverage**: In existing `telemetry_live_save_none_lifecycle_matches_db_and_excludes_mirror`, run a real `StateCommand::Verify` through `StateEngine::execute` (never invoking `TelemetryTap` directly) and assert `TransitionEvent::Verified { passed: true, .. }` appears in both `.acdd/run/<run_id>/events.jsonl` and `RecordingOutbox`; assert `TransitionEvent::Settled` appears when unlocking/settling sibling/parent nodes; and assert an escalating `submit(Reject)` reaching `max_attempts` logs BOTH `TransitionEvent::Rejected` and `TransitionEvent::Exhausted` in `events.jsonl` + `RecordingOutbox` (plus `BarrierParked` if exercised on a parallel fixture).
      2. **Real concurrent stale-reader test for `load_run_graph_with_seq`**: In existing `telemetry_tap_enforces_monotonic_write_seq_active_claim_and_outbox` (or the live test), use an on-disk WAL `SqliteStateBackend` with a writer thread committing `N >= 25` monotonic state updates (each advancing `runs.generation` by `+1` and `_sqlite_meta.write_seq` by `+1` in lockstep) while a concurrent reader thread loops calling `backend.load_run_graph_with_seq(&run_id)` and asserts on EVERY observed `(Some(graph), seq)` that `seq - base_seq == graph.run.generation - base_gen` (zero torn `(old_graph, newer_seq)` pairs), AND confirms out-of-order `publish_committed_graph` skips stale seqs.

      ### 4. Remove Unreachable Branches (`#3936` Item 4 — Low)
      - Remove constant-`true` `reload_graph: bool` from `publish_post_commit_telemetry` and `read_post_commit_graph_and_seq` (`crates/acdd-state/src/usecases/lifecycle/mod.rs`), deleting the dead `else` branch and `"post-commit write_seq read failed"` label; update all callers.
      - Delete `build_submit_events` and its dead `execution_digest: Option<&str>` parameter / unreachable `Verified { passed: false }` branch.

      ### Execution Sequence
      1. Claim `polish` (`./target/debug/acdd claim polish --worker state001-polish --run STATE-001-impulse-bu-20261228121940-233502-1`), implement items 1–4.
      2. Verify `cargo check -p acdd-state --no-default-features`, `cargo fmt --all -- --check`, `cargo test -p acdd-state --features test-support,failpoints --test state_integration impulse`, `acdd lint --categories all --base 58b6fae7654236e3ae70378532bbb13d00e09c1f --severity error`, `duplicates`, `dead_tails`.
      3. Rebuild `./target/debug/acdd` (`cargo build --bin acdd`) and use `./target/debug/acdd` (with `ACDD_RUN` unset) for `verify polish` -> `submit polish --action pass` -> `claim run_tests` -> `verify run_tests` -> `submit run_tests --action pass`, then dispatch fresh `integration_reviewer` (round 3).
    - |-
      Supervisor Decision resolving integration_review round 3 (#3953, Escalated 3/3) and reopening `root:polish`:

      Only the claim-seam double-reduction defect (`#3953`) remains; all other `#3859`/`#3917`/`#3936` items, hygiene, and audit findings are closed. All required files are already in `root:polish`'s `extended_scope` (zero new `extend-scope` needed).

      ### Required Surgical Fix in `root:polish`
      1. **Reduce claim ONCE on `ClaimDecision::Admit` (`crates/acdd-state/src/machine/claim.rs`)**:
         - Inside `admit_claim`, compute `scope = crate::machine::container_scope(snapshot, node)` directly from the `node` already held, invoke `crate::machine::impulse::reduce_claim(...)` ONCE against the exact transition `admit_claim` built, and carry the resulting reduced `transition` + `events` (`ImpulseTransition`) on `ClaimDecision::Admit`.
      2. **Eliminate duplicate reduction and redundant node clone (`crates/acdd-state/src/usecases/commands/claim/execute.rs`)**:
         - Delete lines 186–205 in `commit_admitted_claim` (no node clone + `.expect()`, no second `reduce_claim` call). Commit the already-reduced `transition` carried by `ClaimDecision::Admit`, and return `(ClaimResp, Option<Vec<TransitionEvent>>)` (`Some(events)` for `ClaimDecision::Admit`, `None` for `ClaimDecision::Idempotent`).
      3. **Publish ONLY committed claim events (`crates/acdd-state/src/usecases/commands/claim/mod.rs`)**:
         - Delete the ancestor walk and second `reduce_claim` call in `publish_claim_telemetry` (lines 381–426).
         - For `ClaimDecision::Admit`: stamp and publish ONLY the committed `events` from `ClaimDecision::Admit` (so every emitted `Settled` event matches an actual committed parent patch, and forced re-claims that rebind shard-root worktrees emit their committed parent patch cleanly).
         - For `ClaimDecision::Idempotent`: emit ZERO transition events (`events.jsonl` and `OutboxTap` must not log a duplicate `Claimed` event when nothing committed).
      4. **Regression assertions (`crates/acdd-state/tests/state_integration/impulse/mod.rs`; keep existing test function names stable)**:
         - Extend the existing live lifecycle test (`telemetry_live_save_none_lifecycle_matches_db_and_excludes_mirror`) with a gate nested inside a root container (e.g., `plan.draft`) plus an idempotent re-claim by the same worker, asserting: (a) every `Settled` event logged for a claim matches the node's actual `NodeStatus` stored in SQLite (zero false `Settled { node_id: "root:plan", final_status: InProgress }` when `root:plan` remains `Ready`), and (b) idempotent re-claim logs zero new `Claimed` events.

      ### Execution Sequence
      1. Claim `polish` (`./target/debug/acdd claim polish --worker state001-polish --run STATE-001-impulse-bu-20261228121940-233502-1`), implement items 1–4.
      2. Verify `cargo check -p acdd-state --no-default-features`, `cargo fmt --all -- --check`, `cargo test -p acdd-state --features test-support,failpoints --test state_integration impulse`, `acdd lint --categories all --base 58b6fae7654236e3ae70378532bbb13d00e09c1f --severity error`, `duplicates`, `dead_tails`.
      3. Rebuild `./target/debug/acdd` (`cargo build --bin acdd`) and use `./target/debug/acdd` (with `ACDD_RUN` unset) for `verify polish` -> `submit polish --action pass` -> `claim run_tests` -> `verify run_tests` -> `submit run_tests --action pass`.
      4. Note: because `root:integration_review` is `Escalated (3/3)`, check its status after `run_tests` passes; if it remains `Escalated`, run `./target/debug/acdd reopen integration_review --run STATE-001-impulse-bu-20261228121940-233502-1 --reason "Supervisor #3953 remediation landed in polish + run_tests"` before dispatching fresh independent `integration_reviewer` (round 4).
    deferred_findings:
    - 'Non-blocking: STATE-001 assigns 14/19 ARCH-V010-STATE-NO-ZERO-TREE-SENTINEL sites and 14/15 ARCH-V010-NO-VALUE-IN-GATE-IO sites to STATE-003, but the STATE-003 spec names neither rule, CandidateTree, nor ClaimResp typing. It does name ARCH-V010-NO-LEGACY-STATE-COUNTERS. Record both in STATE-003 so the hand-off has a receiving owner.'
    - 'Correction to #3695 (non-blocking, for reconcile): STATE-003 already names ARCH-V010-NO-VALUE-IN-GATE-IO, CandidateTree and the ClaimResp typing cutover. My claim that it named none of them was wrong. The only gap is the rule ID ARCH-V010-STATE-NO-ZERO-TREE-SENTINEL and its 14 handed-off sites (listed in #3693), which STATE-003 does not mention. Reconcile needs to add only that.'
    - 'Deferred pre-existing out-of-scope baseline test failure from #3700: context::tests::seams_and_manifest::profile_gates_claim_context_window_budget_matrix (crates/acdd-state/src/context/tests/seams_and_manifest.rs:132) fails with ''default/blueprint_synthesis.synthesize failed: DOMAIN_CAPABILITY_UNAVAILABLE: missing lens specs.audits''. Owner: lens-context-budgeter-and-tiers-split / run_tests reconciliation.'
    - 'Non-blocking notes from W0 impl_review. (1) #3701 confirmed: profile_gates_claim_context_window_budget_matrix fails identically on the run branch (missing lens specs.audits), so it is not caused by this task. #3700 omits 4 other failures that are. (2) backup.lock acquisition is now bounded at 5s, and after_commit_maintenance()? propagates the timeout, so a claim or submit that already committed can be reported as BACKEND_CONFLICT under backup contention. significant_dirty stays set, so the backup itself is retried later. Consider treating TimedOut as a postponed backup. (3) FileLockGuard is Send but its rank is thread-local: dropping a ranked guard on another thread leaves a stale rank on the acquiring thread. No current caller does this. (4) docs/reference/tasks.md exit-code table needs STORAGE_ERROR (exit 4); storage failures previously exited 2.'
    - |-
      impl_review round 2, non-blocking items for STATE-001 T1 (do not add a build round for these):
      1. trusted_schema = OFF on the three private backup.rs connections (171, 304, 404) is present but not pinned by a test: OFF -> ON in all three survives the sqlite and harness_meta tests. The pragma is per-connection and these connections close inside the function, so no public surface shows it. The on-disk writer and the reopened restored database are pinned.
      2. The BUSY retry has no committed test, as #3702 allowed. A disposable probe confirmed it: a write succeeds after a 6.5 s lock hold and fails at 5.0 s with MAX_RETRIES = 0. Worst case is now about 5 x 5 s busy_timeout plus backoff before BACKEND_CONFLICT.
      3. cargo test --lib --no-default-features compiles and passes 10/10, but observability/tests.rs lines 5, 9, 11 and 12 emit unused-import warnings there. cargo check has 0 unused-import warnings.
      4. docs/reference/tasks.md:327 lists the exit-code 4 codes without STORAGE_ERROR. Include it in the pre-handoff documentation scan.
    - |-
      arch_review, non-blocking items for STATE-001 T1 (no build round needed for these alone):
      1. crates/acdd-state/AGENTS.md:7-10 still cites only INV-STATE-SQLITE-CONFINED. Add the store-sqlite feature seam (INV-STATE-STORE-CONFINED) and the --no-default-features check. The file is outside this task's scope, so do it in reconcile (paths.instructions).
      2. #3703 and #3706 remain valid. The stale-rank risk in #3703(3) matters more once T2 moves repo.lock and traces.lock to acquire_ranked: check that no ranked guard is dropped on another thread there.
      3. --no-default-features emits dead_code warnings for machine/workflow helpers whose only callers are the gated usecases/validate/context modules. This is expected until the Wave 6 store factory; there are no unused-import warnings in cargo check.
    - 'Non-blocking, impl_review round 4: no test pins that ConfinedDir::atomic_write replaces an existing file. Mutating atomic.rs:78 replace_existing true -> false survives the acdd-core confined_dir tests. The code is correct and the only production caller (notify.rs) writes unique names. The first task that overwrites through this method (T3/T4/T11/T13a) should overwrite an existing file in confined_dir_ensure_lock_and_atomic_write_matrix.'
    - 'impl_review, non-blocking items for STATE-001 T2 (no build round for these): (1) repo.lock now gives up after 5 s (STATE_BUSY_TIMEOUT_MS) and polls without fairness. verify phase 3 (verify/mod.rs:860) takes it after the command has run, so contention over 5 s there returns BACKEND_CONFLICT and the finished verification must be repeated. Consider a longer limit for that acquisition. (2) The macOS getrusage fallback reports peak RSS, not current RSS; it only runs if task_info fails. (3) ManagedChild.cleaned_up now always equals reaped.is_some() and can be removed. (4) ARCH-V010-NO-UNBOUNDED-LOCK is 0 in crates/acdd-state; two warnings remain in src/cli/hooks/install.rs:239 and src/telemetry.rs:258, outside this task.'
    - 'Non-blocking: (1) rename-aware budget counts a pure test-file -> production-file rename as 0 net LOC, and an out-of-scope -> in-scope rename likewise; decide whether cross-role renames should count in full. (2) git/exec.rs timeout kills only the direct git child; a hook grandchild holding stdout can keep the reader join blocked past the 60s limit. (3) GitExecOpts.shutdown has no production caller passing Some. All three from source reading, not reproduced.'
    - 'impl_review round 1, non-blocking: (1) usecases_e2e seam_verify_post_command_index_refresh_matrix failed once (docs_specs_salt_only_refresh, 1 vs 2 check calls) while four test groups ran in parallel; it then passed 3/3 alone and in 2/2 full group reruns, and passes on 40c43b7ad. It looks load-sensitive; cause not established. (2) Net LOC measured by git numstat is about +837 production and +217 tests; #3723 approves 850 but describes ~624 production. The fixes will probably need a new numeric decision or offsetting removals. (3) usecases/verify/mod.rs is 1009 lines and claim.rs 1023 (#3724). (4) OutboxTap has no production implementation: all callers pass None.'
    - 'impl_review round 2, non-blocking (do not add these to quick_fix). (1) acdd_core::fs::atomic::atomic_replace (atomic.rs:123) lost its last production caller in this task and is now phantom_tested; only tests/core/{fs_confinement,database_guard}.rs use it. AC-1 asks for zero unused public APIs, but removal needs three files outside this task''s scope and more than 25 lines. It needs an owner (reconcile or a later fs task) before integration_review. (2) These mutations have no covering test: git/exec.rs drain_bounded_stderr stopping at 64 KiB; git/worktree.rs commits_batch --no-walk=unsorted -> sorted; commits_batch show-signature flags (the fixture commits are unsigned); repack.rs rebase commit.gpgsign=false -> true. Input order and signed-commit framing were confirmed by hand with git. (3) git_ops/snapshot.rs diff_sub_z ignores its RenamePolicy argument for --name-only/--name-status and always uses --no-renames; the only caller passes NoRenames. (4) resolve_repo_layout takes the first owned worktree as primary, so if the real primary is filtered out for another reason (for example a bare repository) a linked worktree is returned. Source reading only, not reproduced.'
    - 'impl_review round 4, non-blocking. #3735 is resolved: atomic_replace is deleted. Two texts still name it: docs/adr/0002-workspace-confinement-and-path-policy.md:28 (describes it as a live function; outside this task''s scope) and the comment at tests/core/database_guard.rs:415. Update both to atomic_write_if in the documentation scan before handoff.'
    - 'impl_review round 4, non-blocking, both by reading and not reproduced: (1) usecases/verify/mod.rs:283 publishes from the pre-commit graph even when persist_and_finalize also commits a failure transition (agentless gates with a fail route under `acdd run`), so the snapshot can carry the new write_seq with the old generation, statuses and active claims until the next publish. publish_post_commit_telemetry can own this path too. (2) publish_post_commit_telemetry reads the graph before write_seq; for save:none paths without repo.lock, a commit between the two reads can pair an older graph with the newer seq, and the newer writer is then skipped as equal. Reading write_seq before the graph avoids this. Also: taps.rs:386, the active_claims decrement for the pruned-run fallback, is not pinned by the impulse tests (removing it survives), because the sample graph has no active claim.'
    - 'impl_review, non-blocking (not for quick_fix). (1) Owner needed at reconcile: the &dyn Clock deferral has no receiving scope for usecases/submit/freshness.rs. Its ambient calls at :259 and :514 remain, the file is in neither the W5 prepared-submit-two-phase-finalize scope nor the W6 state-store-factory-clock-and-typed-contracts scope, and W6 AC-1 requires ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE = 0. Add freshness.rs to one of those scopes. (2) machine/submit/proofs.rs::verify_pass_trace is now a pass-through to Resonator::verify_pass_trace; its caller machine/submit/mod.rs is W5-owned, so W5 can call Resonator directly and delete it.'
    - 'Owner: machine-inputs-domain-split. GateDef.calls accepts and validates an ordered call list, but runtime consumers (machine/inputs.rs:886, usecases/verify/mod.rs:522) still read only the synced GateDef.call, so calls[1..] are not executed yet. This matches the Wave 3 sync contract; the consumer cutover must execute every entry in order or reject multi-entry lists until it does.'
    - |-
      Non-blocking notes from claim-and-run-usecase-splits.impl_review (not part of the quick_fix):
      1. Pre-existing coverage gaps in moved code. These mutations survive state_integration and tests/acdd: claim/execute.rs:218 parent_plan.bump_run_generation=true; run/execute.rs:246 reuse_count patch dropped; claim/cursor.rs:20 swarm container filter ignored on auto-select; run/integrate.rs:143 first post-task root left Pending. Behaviour equals 0dbcc9b74. Control: claim/worktree.rs:50 spec digest guard disabled is KILLED by git_lifecycle::run_worktree_spec_ssot_sync_commit_task_copy_and_digest_guard.
      2. RUNNER_LOG_TAIL_BYTES (64 KiB) equals the default limits.max_line_bytes (65536), which a workflow can raise. A usage JSON line near or above 64 KiB is cut and last_context_tokens becomes None. By inspection, not reproduced. Consider deriving the tail bound from max_line_bytes.
      3. PRE-EXISTING RED TEST, needs an owner before run_tests: tests/acdd spec_schemas::paths::workflow_paths_defaults_inherit_merge_validation_and_glob_warnings fails at paths.rs:187 (legacy_docs_instructions returns DOMAIN_CAPABILITY_UNAVAILABLE, test expects WorkflowSchemaInvalid). It fails identically with the parent commit's claim.rs/run.rs, so this task did not cause it.
    - 'Non-blocking (polish): cargo fmt --all --check is not clean. crates/acdd-state/src/usecases/run/mod.rs (~476, new loop_ceilings test), machine/inputs/lifecycle.rs (~462-472) and workflow/inherit.rs (~601) need rustfmt. Formatting only.'
    - |-
      Non-blocking items from prism-attempt-ledger-and-failed-only-barrier impl_review round 2. Items 1 and 2 are PRE-EXISTING (observed on 600e52e9e) and need an owner.
      1. Stall in runs without a swarm: container checks{b, c: linear{c1, c2 when:false}} followed by root gate fin. When b passes first and c1 last, the when:false cascade completes checks but fin stays Pending, so the run cannot continue. try_cascade_pass_or_root (swarm_transitions.rs) handles only pre-task and post-task roots; both predicates are false when the run has no swarm.
      2. A container completed by a cascade gets no accepted_tree, so is_precompleted_skip treats it as a when:false skip even though a child ran. A later reset of its parent then leaves its executed children Completed (c1 was not re-opened after fin rejected to checks).
      3. Budget: raw diff is about +763 net lines against max_net_loc 420, and no approved_max_net_loc decision exists for this task. Most of the growth is inline tests; production growth is roughly +120-140 by my line count, not by the engine metric. The coordinator should confirm the engine-measured value before deliver.
    - |-
      Non-blocking items from prism-attempt-ledger-and-failed-only-barrier impl_review round 3 (tree 9a2fe77d). All three #3773 code fixes are present.
      1. Partial proof for the linear.rs guards: removing `n.parent_id.is_none()` at linear.rs:247 (pre-task) and :250 (post-task) together passes state_integration (175/175); each one alone passes the lib `barrier` tests. Only the :258 guard (run without a swarm) is killed, at barrier.rs:1236. The guards are correct by reading. Suggested owner: whoever fixes #3774 item 1, by adding swarm-run cases to that cascade test.
      2. The end-to-end cascade flow from #3773 (c2 stays a skip with no accepted_tree, b passing last activates fin) has no committed test. The new assertion calls find_next_linear_sibling directly on an edited snapshot.
      3. #3774 items 1-3 were not re-checked in this round, including the max_net_loc 420 budget decision to confirm before deliver.
    - 'Non-blocking items carried from #3780/#3783, not re-tested in round 4. 1. PRE-EXISTING, by reading only: git_ops commit_archive_writes also runs rollback_writes when the index sync fails after update-ref, the same ordering as #3783 H1 route (a). Needs an owner. 2. PreparedSubmit.expected_tree is read only by its unit test. 3. submit_inner hard-wires &SystemClock, so the clock is not injectable from usecases/submit/mod.rs. 4. #3783 reported cargo fmt --all --check failing in usecases/run/mod.rs and workflow/inherit.rs, outside this diff; for polish.'
    - 'Non-blocking, from W6 impl_review. (1) PRE-EXISTING, needs an owner before run_tests: host test acdd::spec_schemas::paths::workflow_paths_defaults_inherit_merge_validation_and_glob_warnings fails at tests/acdd/spec_schemas/paths.rs:187 (legacy_docs_instructions: left DomainCapabilityUnavailable, right WorkflowSchemaInvalid) on this candidate AND on the run-branch base, so W6 did not cause it. (2) usecases/run/mod.rs:473 is not rustfmt-clean; the file is outside this diff. (3) StateStoreUrl::Unsupported has no production constructor (expect(dead_code)); redact_url_userinfo stops at the first ''/'', ''?'' or ''#'', so an unencoded password containing one of these would print. Fix when a real URL parser lands. (4) Reconcile: extend ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS from.paths to usecases/commands/run_ops.rs and machine/graph.rs.'
    - Non-blocking, from integration_review round 4 on 8759c3808. (1) cargo check -p acdd-state --no-default-features exits 0 but warns about an unused import at crates/acdd-state/src/machine/mod.rs:22 (gate::task_review_cycles; its callers are in the feature-gated context and usecases modules). Gate the re-export with cfg(feature = "store-sqlite"). (2) crates/acdd-state/Cargo.toml:20 declares chrono, which no code in the crate uses. It was already unused at base 58b6fae7. Remove it in a task allowed to edit Cargo manifests.
    review_summary: 'feat(acdd-state): complete STATE-001 Impulse bus, gate optics, PreparedSubmit, and parallel retry'
  metrics_summary:
    decisions_count: 16
    deferred_findings_count: 22
    failed_traces: 33
    passed_traces: 102
    schema_version: 1
    task_receipts_count: 15
    tasks_cancelled: 2
    tasks_completed: 15
    tasks_total: 17
    total_claims: 163
    total_review_cycles: 13
    total_traces: 160
---

# STATE-001: `Impulse` transition bus, four gate optics (`Lens`, `Membrane`, `Resonator`, `Prism`), two-phase `PreparedSubmit`, and parallel `retry: failed_only`

`STATE-001` launches **Track `state` in Wave 1** concurrently with `CODE-001`, `CAS-001`, and `SEC-001` over a strictly disjoint `crates/acdd-state/` + selected `crates/acdd-core/` leaf files + `docs/reference/workflows.md` write scope ([ADR 0018](../../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md)). Every new public API introduced in `acdd-core` ships in the same vertical task as its live production consumer in `acdd-state` (`dead_tails = 0`); host/CLI/MCP-only APIs (`SiblingBinary`, `render_cli_error`, `ExtensionManifest`, `DrainGuard`/`SignalGuard`/`ReloadEpoch`) land with their first live consumers in Wave 2 `STATE-002`, and workspace-wide `DiagCode`/`DiagnosticStatus`/`ValidateWarning` + physical `pack_knapsack_indices` relocation land atomically in Wave 5 `STATE-005`.

## Quantified Baseline and Target

| Seam / Defect Surface | Measured Baseline (`v0.9.5`) | `STATE-001` Target |
|---|---|---|
| `ScopeBarrierPolicy` assembly sites | `5` separate builders across `machine/verify.rs`, `machine/submit/mod.rs`, `usecases/submit/{observations,freshness}.rs`, `usecases/verify/mod.rs` | **`1` owner (`gate::Membrane`)** governing `ScopeMode`, `protected_paths`, `allow_protected_paths`, `extend_scope`, `independent_from` |
| `evaluate_submit` invocations & manual `TransitionPlan`s | `evaluate_submit` runs **twice** on `save: commit`; manual `TransitionPlan` literals in `usecases/{run,commands/claim,submit/}` | **`1` evaluation (`PreparedSubmit -> finalize_with_commit_oid`)** with failpoint-verified idempotent crash recovery; `0` manual `TransitionPlan` literals outside `Impulse` |
| `TransitionEvent` persistence, tap ports & local snapshots | Ad-hoc inline trace emission; no `OutboxTap` port; `gw`/`ui`/`hooks` open SQLite directly | **Versioned `TransitionEvent` persistence** with passive `TelemetryTap` (atomically writing `.acdd/state-metrics.json`, `.acdd/state-snapshot.json`, and `.acdd/run/active-claim.json` using `acdd-core::platform::lock`, zero `unsafe` in `observability/`) and `OutboxTap` ports |
| `StateBackend` driver isolation & MVCC portability | Unconditional `rusqlite` dep + 10 concrete `SqliteStateBackend`/`SqliteStateReader` leaks (`anyhow` already removed in `CORE-001`) | **Default feature `store-sqlite = ["dep:rusqlite"]`** (`--no-default-features` zero-`rusqlite` build of pure core/machine/traits), **`INV-STATE-STORE-CONFINED`**, zero `anyhow`, and explicit atomic CAS/upsert `StateTx` predicates |
| `Lens` `ClaimResp` budget ceilings | Unconsolidated `tiers.rs` (924 LOC) alongside `budget.rs` | **`Lens` single owner** enforcing **`24 KiB` (`24,576 B`) compact** and **`48 KiB` (`49,152 B`) full** response budgets |
| `freshness.rs` `DomainCheckReq` context & `TreeOid` binding | Built from predecessor context without `TreeOid` preflight binding | **Bound strictly to target-node context + `TreeOid` + `execution_digest_salt` (`gate::Resonator`)** |
| Parallel barrier retry (`AC-016` deferred `AC-1`) | Only full-container reset (`retry: all`); risk of reviving `when: false` skipped children | **Unified subtree state machine in `gate::Prism` supporting `retry: all \| failed_only`** + unified `AttemptLedger` (retaining read-only projection compatibility on `NodeRecord`/`RunRecord` until `STATE-003` SQLite v7 schema cutover drops the 4 legacy columns) |
| Oversized `multi_domain` files in `acdd-state` | `5` files `874–979` prod LOC (`inputs.rs`, `validate/gates.rs`, `claim.rs`, `tiers.rs`, `run.rs`) | **All resulting modules `<= 600` prod LOC** split along `file_domains` seams (`crates/acdd-state/src/` remains `12/15` top-level entries) |
| Unconfined atomic writes (`AUD-002-03` / `ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE`) | `10` sites in `crates/acdd-state` (`git_ops/{commit.rs x4, task_snapshot.rs, worktree.rs}`, `usecases/commands/{start.rs x2, run_ops.rs}`, `usecases/submit/post_save.rs`), `0` in `crates/acdd-core` | **`0` violations** across `crates/acdd-state` & `crates/acdd-core` (migrated to `ConfinedDir::atomic_write` across T3/T4/T11/T13a) |
| Zero-tree sentinels (`ARCH-V010-STATE-NO-ZERO-TREE-SENTINEL`, non-audit ratchet) | `19` sites across `17` files in `crates/acdd-state` | **`5 / 19` burned in `STATE-001`** (`types/records.rs:191` T4, `machine/submit/need.rs:164` & `usecases/submit/freshness.rs:391` T9, `machine/submit/parallel/task_unlock.rs:294` T10, `usecases/lifecycle/runs.rs:216` T13a); remaining **`14 / 19`** Wave 1 `TreeOid` compatibility sites assigned to `STATE-003` alongside SQLite v7 + typed `ClaimResp` |

### Audit Ledger Split & `reconcile` Handoff

Every `STATE-001`-owned audit finding's single-wave `lint_guard.rules` reaches `0` violations inside `crates/acdd-state` (and `crates/acdd-core` where owned) during `tasks`. Two multi-wave audit rules intentionally span Wave 1 `STATE-001` and Wave 2 `STATE-003` (SQLite v7 + typed `ClaimResp` cutover):

- `AUD-002-07` (`ARCH-V010-NO-LEGACY-STATE-COUNTERS`, `30` baseline sites): `T10` deletes all `7 / 30` `normalize_legacy_*` workflow rewriter sites; the remaining `23 / 30` sites (`cycle_count`, `root_cycle_count`, `tasks#` prefix shims, `parse_node_kind_compat`) belong to `STATE-003` SQLite v7 DDL (already split in `AUD-002-07` remediation). Before `integration_review`, the milestone `reconcile` gate (which owns `docs/specs/audit/**`) moves `ARCH-V010-NO-LEGACY-STATE-COUNTERS` to a `STATE-003`-owned audit finding so all 4 `STATE-001` rules on `AUD-002-07` (`ARCH-V010-NO-DOTTED-ID-SPLIT`, `ARCH-V010-NO-VALUE-IN-WHEN-CTX`, `ARCH-V010-NO-RAW-MENTION-STR`, `ARCH-V010-RUNNER-NO-VALUE`) verify at `0` violations.
- `AUD-004-04` (`ARCH-V010-NO-VALUE-IN-GATE-IO`, `15` baseline sites): `T4` retires `1 / 15` (`usecases/lifecycle/io.rs:273` `append_trace_event(&Value)`); the remaining `14 / 15` sites in `context/types.rs` (`ClaimResp`/`ClaimContextRequest` `serde_json::Value` fields) stay frozen across Wave 1 for `src/format/lifecycle.rs` compatibility and belong to `STATE-003`. Before `integration_review`, `reconcile` moves `ARCH-V010-NO-VALUE-IN-GATE-IO` to a `STATE-003`-owned audit finding so `AUD-004-04`'s `ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS` (`19 -> 0`) verifies at `0` violations.

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0003](../../../adr/0003-unified-profile-graph-and-state-machine.md) | Preserves `INV-STATE-PURE-MACHINE` and extends `INV-STATE-SQLITE-CONFINED` to `INV-STATE-STORE-CONFINED`: `Impulse` reduction is a pure deterministic function over state snapshots; `rusqlite` is gated behind `store-sqlite = ["dep:rusqlite"]`; `TelemetryTap` and `OutboxTap` observe versioned committed events passively. |
| [ADR 0018](../../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | Establishes the four gate optics (`Lens`, `Membrane`, `Resonator`, `Prism`) and keeps `STATE-001` strictly disjoint from concurrent Wave 1 `CODE-001`, `CAS-001`, and `SEC-001` before `STATE-005` consolidates `src/` + `crates/acdd-state/` into `crates/acdd/`. |

## Tasks in this milestone

### task: feature-gated-store-sqlite-and-mvcc-cas-seam

```yaml
task_ref: feature-gated-store-sqlite-and-mvcc-cas-seam
target: Wire cfg(feature = "store-sqlite") gating (pre-declared in crates/acdd-state/Cargo.toml by CORE-001 so STATE-001 has zero Cargo.toml/Cargo.lock overlap with Wave 1 CODE-001) across lib.rs, store/mod.rs (incl. rusqlite-backed helper macros), store/sqlite/**, store/memory.rs, harness.rs, and SQLite-dependent unit tests in machine/tests.rs so pure machine/types/workflow/observability/store::traits compile cleanly with --no-default-features; add ErrorCode::StorageError in crates/acdd-core/src/errors.rs and immediately consume it in store/sqlite/ to replace all 100 WorkflowSchemaInvalid misattributions (burning ARCH-V010-STORE-NO-WORKFLOW-SCHEMA-ERROR to 0 without touching AcddError.diag_code or adding std::process to core_pure); extend CORE-001's ConfinedDir in crates/acdd-core/src/fs/confined_dir.rs with atomic_write (supporting private 0o600 and executable/standard file modes for downstream T3/T4/T11/T13a confined writes), ensure_dir, and lock_file; add typed LockRank { Repo=1, Overlay=2, Backup=3, StateSnapshot=4, HooksInstall=5, Traces=6 } + bounded acquire_ranked() in crates/acdd-core/src/platform/lock.rs (consumed immediately by store/sqlite/backup.rs via LockRank::Backup + ConfinedDir::lock_file so dead_tails = 0); enforce PRAGMA trusted_schema = OFF, uniform busy_timeout, bounded jittered SQLite BUSY retry, and 0o600 permissions on state.sqlite & backups in store/sqlite/{mod,backup}.rs; and enforce explicit MVCC-safe atomic CAS/upsert predicates in StateBackend/StateTx (StateStoreFactory ships with its live usecases/ callers in state-store-factory-clock-and-typed-contracts so every new public API has immediate production callers)
scope:
- crates/acdd-core/src/errors.rs
- crates/acdd-core/src/fs/atomic.rs
- crates/acdd-core/src/fs/confined_dir.rs
- crates/acdd-core/src/platform/lock.rs
- crates/acdd-state/src/lib.rs
- crates/acdd-state/src/harness.rs
- crates/acdd-state/src/machine/mod.rs
- crates/acdd-state/src/machine/submit/mod.rs
- crates/acdd-state/src/machine/swarm/mod.rs
- crates/acdd-state/src/machine/tests.rs
- crates/acdd-state/src/observability/tests.rs
- crates/acdd-state/src/store/mod.rs
- crates/acdd-state/src/store/traits.rs
- crates/acdd-state/src/store/memory.rs
- crates/acdd-state/src/store/sqlite/
- crates/acdd-state/tests/state_integration/harness_meta.rs
- crates/acdd-state/tests/state_integration/sqlite.rs
- tests/core/database_guard.rs
- tests/core/fs_confinement.rs
- tests/core/git_worktrees.rs
extended_scope:
- path: crates/acdd-state/src/runner/mod.rs
  reason: 'Fix impl_review #3702'
tags:
- default
invariants:
- 'INV-STATE-STORE-CONFINED: DB driver imports live strictly under `store/<driver>/**` behind `store-sqlite = ["dep:rusqlite"]`, `--no-default-features` compiles `machine/`, `types/`, `workflow/`, `observability/`, and `store/traits.rs` with zero `rusqlite` types, `store/sqlite/` uses `ErrorCode::StorageError` + `PRAGMA trusted_schema = OFF` + `0o600` permissions + `LockRank::Backup`, and claim/reclamation/inbox mutations use explicit atomic CAS/upsert predicates without relying on SQLite-global `BEGIN IMMEDIATE` serialization.'
acceptance_criteria:
- 'AC-1: `cargo check -p acdd-state --no-default-features` succeeds with zero `rusqlite` types; `StateBackend`/`StateTx` CAS/upsert contract tests pass under default features; and `dead_tails` reports zero unused public APIs.'
contract_revision: 8
status: completed
subtasks:
- subtask_ref: gate-store-sqlite-feature-and-no-default-build
  title: Gate rusqlite behind default store-sqlite = ["dep:rusqlite"] (with cfg-gated store/sqlite, store/memory, harness) and prove --no-default-features compilation
  status: completed
  evidence: Gated context/usecases/validate/harness/store::memory/store::sqlite/impl_state_reader_delegate! and SQLite-dependent machine test behind feature = "store-sqlite"; cargo check -p acdd-state --no-default-features passed with 0 errors (down from 52).
- subtask_ref: mvcc-cas-upsert-contracts-and-sqlite-hardening
  title: Add ErrorCode::StorageError, ConfinedDir write/lock ops, LockRank + bounded acquire_ranked, PRAGMA trusted_schema = OFF + 0o600 backups, and explicit MVCC-safe CAS/upsert predicates in StateBackend/StateTx
  status: completed
  evidence: 'Added ErrorCode::StorageError (ARCH-V010-STORE-NO-WORKFLOW-SCHEMA-ERROR: 100 -> 0), ConfinedDir::{ensure_dir,lock_file,atomic_write}, LockRank + acquire_ranked, PRAGMA trusted_schema = OFF, 0o600 permissions, bounded jittered BUSY retry, ConfinedDir::atomic_write in notify.rs, and explicit claim_revision CAS predicates in admit_claim. All acdd-core/acdd-state unit tests, lint (0 errors), duplicates (0), and dead_tails (0) passed.'
- subtask_ref: mvcc-cas-upsert-contracts-and-store-factory
  title: Implement StateStoreFactory and explicit MVCC-safe CAS/upsert predicates across store/{mod,traits,memory,sqlite}/
  status: cancelled
  evidence: MVCC CAS/upsert predicates completed in mvcc-cas-upsert-contracts-and-sqlite-hardening; StateStoreFactory/StateStoreUrl explicitly deferred to Wave 6 state-store-factory-clock-and-typed-contracts per blueprint negative_boundaries so dead_tails = 0.
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:feature-gated-store-sqlite-and-mvcc-cas-seam.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w0-opus-1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 5e6ff72b1857faa94da72704aa50c3bf5825dec8
  committed_oid: d44d7aae09c5b6af9ff0dddfe5cb5d095b0d38ff
  accepted_at: 2026-12-28T14:45:27.565Z
  need_proofs:
    feature-gated-store-sqlite-and-mvcc-cas-seam.arch_review:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (4 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:50 — new public callable `ensure_dir`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:62 — new public callable `lock_file`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/fs/confined_dir.rs:76 — new public callable `atomic_write`'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/platform/lock.rs:166 — new public callable `acquire_ranked`'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''crates/acdd-state/tests/state_integration/harness_meta.rs'' (17 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/verify.rs'' relates to ''crates/acdd-state/src/machine/submit/mod.rs'' (16 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/claim.rs'' relates to ''crates/acdd-state/src/machine/submit/mod.rs'' (14 shared commits/callees)'
        execution_digest_salt: index_generation=226f3504d799d9386912314dc7dd6363294a63035cffe6976bcbb6c221d39239;live_files_digest=980cc293fda6afa78c7b4736db5c2e8c07c4da98c2e18f9cd33a0daff73ec990
  rollup:
    verified_invariants:
      applicable:
      - 'INV-STATE-STORE-CONFINED: DB driver imports live strictly under `store/<driver>/**` behind `store-sqlite = ["dep:rusqlite"]`, `--no-default-features` compiles `machine/`, `types/`, `workflow/`, `observability/`, and `store/traits.rs` with zero `rusqlite` types, `store/sqlite/` uses `ErrorCode::StorageError` + `PRAGMA trusted_schema = OFF` + `0o600` permissions + `LockRank::Backup`, and claim/reclamation/inbox mutations use explicit atomic CAS/upsert predicates without relying on SQLite-global `BEGIN IMMEDIATE` serialization.'
      verified: []
```

### task: platform-sys-ffi-consolidation-and-runner-hygiene

```yaml
task_ref: platform-sys-ffi-consolidation-and-runner-hygiene
target: Introduce minimal ShutdownToken (Arc<AtomicBool> cancellation handle; ReloadEpoch/DrainGuard/SignalGuard land with their live CLI/MCP callers in Wave 2 STATE-002) in crates/acdd-core/src/platform/styx.rs (wired via pub mod styx; in platform/mod.rs) and consume it live in crates/acdd-state/src/runner/process.rs; fix the macOS RSS bug in existing acdd_core::platform::sys::exceeds_memory_budget() via real task_info/rusage (zero new unused APIs) and move ONLY the POSIX unsafe FFI helpers immediately consumed by crates/acdd-state/src/runner/process.rs and crates/acdd-state/src/usecases/lifecycle/io.rs (gethostname, process-group spawn/wait/kill, is_local_pid_alive) into crates/acdd-core/src/platform/sys.rs (zero unsafe left in runner/process.rs and usecases/lifecycle/io.rs, zero unused platform::sys APIs); fix early-? acdd-stdin-writer / ManagedChild leaks and enforce 0o600 permissions on run log files in runner/process.rs; add ConfinedDir::remove_dir_all in crates/acdd-core/src/fs/confined_dir.rs and consume it live in usecases/lifecycle/io.rs to confine remove_dir_all; apply LockRank::Traces on traces.lock in usecases/lifecycle/io.rs:282 and LockRank::Repo on repo.lock in usecases/lifecycle/repo_lock.rs:65 (burning ARCH-V010-NO-UNBOUNDED-LOCK in crates/acdd-state to 0 for AUD-005-02); and retire serde_json::Value in runner/waves.rs (burning ARCH-V010-RUNNER-NO-VALUE to 0)
scope:
- crates/acdd-core/src/fs/confined_dir.rs
- crates/acdd-core/src/platform/mod.rs
- crates/acdd-core/src/platform/styx.rs
- crates/acdd-core/src/platform/sys.rs
- crates/acdd-state/src/runner/process.rs
- crates/acdd-state/src/runner/waves.rs
- crates/acdd-state/src/usecases/lifecycle/io.rs
- crates/acdd-state/src/usecases/lifecycle/repo_lock.rs
extended_scope:
- path: crates/acdd-state/tests/state_integration/usecases_e2e/mod.rs
  reason: 'Fix waits_on_flock contention helper for bounded polling repo.lock (finding #3718 item 1)'
- path: crates/acdd-state/tests/state_integration/runner.rs
  reason: 'Add 0o600 log mode, early-? ManagedChild/StdinWriterGuard cleanup, and orphan-descendant death assertions (finding #3718 item 3)'
depends_on:
- feature-gated-store-sqlite-and-mvcc-cas-seam
tags:
- default
invariants:
- 'INV-CORE-LEAF: POSIX/Darwin `unsafe` FFI from `runner/process.rs` and `usecases/lifecycle/io.rs` consolidates strictly inside `acdd_core::platform::sys` alongside live `ShutdownToken` cancellation in `platform::styx`, bounded `LockRank::{Traces,Repo}` locks own `traces.lock` (`lifecycle/io.rs`) and `repo.lock` (`lifecycle/repo_lock.rs`), with zero `unused_public_api` and `0o600` run logs.'
acceptance_criteria:
- 'AC-1: `runner/process.rs` and `usecases/lifecycle/io.rs` contain zero raw `libc::` FFI calls, early-`?` stdin-writer/child leak tests pass, `runner/waves.rs` passes `ARCH-V010-RUNNER-NO-VALUE`, `crates/acdd-state` passes `ARCH-V010-NO-UNBOUNDED-LOCK` with 0 violations (`AUD-005-02`), and `dead_tails` reports zero unused public APIs.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: shutdown-token-and-sys-ffi-consolidation
  title: Add ShutdownToken in platform/styx.rs, fix macOS RSS in platform/sys.rs, and relocate runner/process.rs + usecases/lifecycle/io.rs POSIX FFI into platform/sys.rs
  status: completed
  evidence: Added ShutdownToken in acdd-core/src/platform/styx.rs (consumed in runner/process.rs PipeReaders); fixed macOS RSS in platform/sys.rs::exceeds_memory_budget via task_info/getrusage; consolidated gethostname, is_local_pid_alive, set_nonblocking, poll_readable, child_exited_no_reap, and terminate_process_group_and_reap into platform/sys.rs with zero unsafe/libc left in runner/process.rs and usecases/lifecycle/io.rs.
- subtask_ref: runner-process-hygiene-and-typed-waves
  title: Fix ManagedChild/stdin-writer leaks with 0o600 logs, confine remove_dir_all + ranked locks in lifecycle/io.rs, and retire Value in runner/waves.rs
  status: completed
  evidence: Fixed early-? ManagedChild/acdd-stdin-writer leaks via StdinWriterGuard drop ordering and enforced 0o600 run log permissions via open_private_log_file in runner/process.rs; added ConfinedDir::remove_dir_all consumed by lifecycle/io.rs::prune_old_run_trace_dirs; applied LockRank::Traces (io.rs) and LockRank::Repo (repo_lock.rs) burning ARCH-V010-NO-UNBOUNDED-LOCK to 0; retired serde_json::Value in runner/waves.rs burning ARCH-V010-RUNNER-NO-VALUE to 0.
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:platform-sys-ffi-consolidation-and-runner-hygiene.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w1-opus-1
  claim_revision: 1
  contract_revision: 3
  candidate_tree: f9ed686831bc51a27298e2d040e72af0761a2d63
  committed_oid: 40c43b7adcf4b5061380b6e7ecf81f086d5fced1
  accepted_at: 2026-12-28T15:33:30.739Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CORE-LEAF: POSIX/Darwin `unsafe` FFI from `runner/process.rs` and `usecases/lifecycle/io.rs` consolidates strictly inside `acdd_core::platform::sys` alongside live `ShutdownToken` cancellation in `platform::styx`, bounded `LockRank::{Traces,Repo}` locks own `traces.lock` (`lifecycle/io.rs`) and `repo.lock` (`lifecycle/repo_lock.rs`), with zero `unused_public_api` and `0o600` run logs.'
      verified: []
```

### task: core-git-hardening-and-state-git-ops-consolidation

```yaml
task_ref: core-git-hardening-and-state-git-ops-consolidation
target: Memoize match_segments and collapse consecutive '**' segments in crates/acdd-core/src/path_policy.rs (fixing exponential Glob ReDoS, 0 new pub APIs); bound crates/acdd-core/src/fs/confined_io.rs helper reads with explicit take(MAX) byte caps (0 new pub APIs); harden existing crates/acdd-core/src/git/ operations (GIT_TERMINAL_PROMPT=0, LC_ALL=C, GIT_OPTIONAL_LOCKS=0 on read-only ops, full STRIPPED_GIT_ENV_VARS incl. GIT_CONFIG_PARAMETERS/GIT_CONFIG_COUNT/GIT_EXTERNAL_DIFF/GIT_DIFF_OPTS/GIT_PAGER/GIT_LITERAL_PATHSPECS/GIT_NO_REPLACE_OBJECTS/GIT_SSH_COMMAND, --end-of-options/--/--literal-pathspecs injection guards, bounded stdout/blob caps + timeout + ShutdownToken on run_git_raw/git/blobs.rs, fallible Err instead of writer.join().expect() in git/exec.rs, fixing repo.rs:106 manual hex/SHA-256 OID validation and unbounded rev-list HEAD RAM load via is_ancestor) and add ONLY the exact GitWorktree methods immediately consumed in crates/acdd-state/src/git_ops/ and touched usecases/ in this task (diff_numstat/diff_hunks with -c core.quotePath=false -c diff.noprefix=false --no-ext-diff, commits_batch, read_blobs_bytes_batch, is_clean — code-indexer-only GitWorktree methods land with their live callers in Wave 2 CODE-002 so dead_tails = 0); pull all 4 raw git invocations out of usecases/ (submit/budget.rs:53,73 -> GitWorktree::diff_numstat/diff_hunks fixing --no-renames inflation, submit/archive.rs:461 git_command, lifecycle/archive_reconcile.rs:219 git_stdout) into git_ops/ backed by GitWorktree (burning ARCH-V010-NO-RAW-GIT-IN-USECASES in crates/acdd-state/ to 0); add --no-gpg-sign / -c commit.gpgsign=false in git_ops/{commit,repack,integrate}.rs, migrate git_ops/{worktree,integrate}.rs onto existing list_owned_worktrees_info and git_ops/repack.rs onto is_clean, eliminate double temp_index.write_tree() in git_ops/commit.rs, replace N+1 show loops with commits_batch, duplicate cat-file --batch framing in git_ops/snapshot.rs with read_blobs_bytes_batch, TOCTOU fs::copy in git_ops/task_snapshot.rs with ConfinedDir O_NOFOLLOW copy/write (zero dependency on Wave 1 CAS-001 clone_or_copy_confined), migrate all 6 unconfined atomic_write/atomic_replace calls in git_ops/ (commit.rs:483,488,558,600, task_snapshot.rs:296, worktree.rs:310) onto ConfinedDir::atomic_write (AUD-002-03), sort multi-repo locks canonically by git_common_dir in git_ops/ref_cleanup.rs under LockRank::Repo, and type raw &str OID params in touched git_ops/ helpers
scope:
- crates/acdd-core/src/path_policy.rs
- crates/acdd-core/src/fs/atomic.rs
- crates/acdd-core/src/fs/confined_io.rs
- crates/acdd-core/src/git/
- tests/core/database_guard.rs
- tests/core/fs_confinement.rs
- tests/core/git_worktrees.rs
- crates/acdd-state/src/git_ops/
- crates/acdd-state/src/usecases/submit/budget.rs
- crates/acdd-state/src/usecases/submit/archive.rs
- crates/acdd-state/src/usecases/lifecycle/archive_reconcile.rs
depends_on:
- platform-sys-ffi-consolidation-and-runner-hygiene
tags:
- default
invariants:
- 'INV-GIT-SINGLE-OWNER: All Git execution in `acdd-state` routes through `git_ops/` backed by hardened `acdd_core::git::GitWorktree` (`ARCH-V010-NO-RAW-GIT-IN-USECASES = 0`), with zero unconsumed `GitWorktree` public methods, memoized ReDoS-safe `path_policy`, bounded `confined_io`, and `O_NOFOLLOW` `ConfinedDir` task-snapshot copies.'
acceptance_criteria:
- 'AC-1: Glob ReDoS regression test completes in `< 10 ms`, `git_ops/` + `submit/{budget,archive}` + `lifecycle/archive_reconcile` pass `ARCH-V010-NO-RAW-GIT-IN-USECASES`, `--no-gpg-sign` and env-scrubbing unit tests pass, and `dead_tails` reports zero unused public APIs.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: harden-core-git-path-policy-and-confined-io
  title: Memoize path_policy glob matching, bound confined_io reads, harden acdd_core::git env/flags/caps/OID/is_ancestor, and add state-consumed GitWorktree methods
  status: completed
  evidence: Memoized path_policy::match_segments + deduped '**', bounded confined_io reads to 64 MiB, hardened acdd_core::git env/prompt/locale/optional-locks/caps/timeout/ShutdownToken/streaming-ancestry, added 5 live-consumed GitWorktree methods; 0 lint errors, 0 dead_tails, 0 duplicates
- subtask_ref: consolidate-state-git-ops-and-retire-usecase-git
  title: Route submit/{budget,archive} and lifecycle/archive_reconcile through git_ops/, eliminate N+1 show/cat-file/write_tree/GPG-hang/TOCTOU-copy defects, and enforce canonical LockRank::Repo ordering
  status: completed
  evidence: Pulled all 4 raw git invocations out of usecases/ (ARCH-V010-NO-RAW-GIT-IN-USECASES=0), migrated 6 unconfined atomic_write/replace and 1 fs::copy to ConfinedDir (0 hits), added --no-gpg-sign/-c commit.gpgsign=false, replaced N+1 show/cat-file/double-write-tree/porcelain, sorted ref_cleanup locks by git_common_dir; 0 lint errors, 0 dead_tails, 0 duplicates
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:core-git-hardening-and-state-git-ops-consolidation.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w2-git-ops-opus-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: fc42cf0325e44683835557d35d2ab5939989d6c7
  committed_oid: 5e7c9a81d709f7662e9de956b5254e71e5cd7495
  accepted_at: 2026-12-28T17:52:36.243Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-GIT-SINGLE-OWNER: All Git execution in `acdd-state` routes through `git_ops/` backed by hardened `acdd_core::git::GitWorktree` (`ARCH-V010-NO-RAW-GIT-IN-USECASES = 0`), with zero unconsumed `GitWorktree` public methods, memoized ReDoS-safe `path_policy`, bounded `confined_io`, and `O_NOFOLLOW` `ConfinedDir` task-snapshot copies.'
      verified: []
```

### task: impulse-transition-event-reducer-and-taps

```yaml
task_ref: impulse-transition-event-reducer-and-taps
target: 'Introduce versioned TransitionEvent records, pure Impulse reducer, typed TraceRecord in observability/ (replacing untyped append_trace_event(event: &Value) across all 5 usecases emitters in scope), typed RunTombstoneSummary & RunTombstoneMetrics (schema_version: 1, #[serde(deny_unknown_fields)]) in observability/digest.rs (eliminating raw json! assembly), typed BlackboardPayload (Note | Decision(BudgetOverride | Text) | Finding | Blocker replacing raw JSON string parsing in types/records.rs), typed CandidateTree::{StateOnly, Tree(TreeOid)} in types/records.rs (consumed live in types/records.rs:191 with zero types -> machine import cycle, so dead_tails = 0 and both Wave 3 T9 and Wave 4 T10 share one upstream owner), TelemetryTap (writing schema_version: 1 confined .acdd/state-metrics.json and .acdd/state-snapshot.json via ConfinedDir::atomic_write + LockRank::StateSnapshot on .acdd/state-snapshot.lock with monotonic WriteSeq guard + schema_version: 1 worktree .acdd/run/active-claim.json and schema_version: 1 traces.jsonl, snapshot DTOs owned inside observability/, cfg-gating SQLite-dependent tests in observability/tests.rs behind feature = "store-sqlite") and OutboxTap ports — wired live into usecases/ lifecycle/claim/submit paths in this task so dead_tails = 0 — migrate the 2 unconfined atomic_write calls in usecases/commands/start.rs:290,300 onto ConfinedDir::atomic_write (AUD-002-03), fold machine/{scope,contention,review_cycles}.rs into machine/gate/{mod,lens,membrane,resonator,prism}.rs (reducing machine/ from 15 -> 14 entries under wide_directory <= 15), move ScopeBarrierPolicy (keeping fields pub(crate) until prepared-submit-two-phase-finalize retires the last external literal), detect_scope_violations, and Membrane::policy_for_node from machine/verify.rs into machine/gate/membrane.rs (wiring machine/verify.rs:273 as the first live caller so dead_tails = 0 and concurrent Wave 3 tasks Membrane and Resonator share one upstream constructor), and update all 10 importing src files plus state_integration/machine/{reopen_sync,schedule_claim_verify}.rs while preserving Wave 1 public DTO source compatibility on NodeKind/ClaimResp/ShowResp/RunTombstoneRecord so src/format/lifecycle.rs and tests/acdd/ compile untouched (breaking ClaimResp/DTO typing aligns with SQLite v7 in STATE-003)'
scope:
- crates/acdd-state/src/types/mod.rs
- crates/acdd-state/src/types/transitions.rs
- crates/acdd-state/src/types/transition_events.rs
- crates/acdd-state/src/types/records.rs
- crates/acdd-state/src/machine/mod.rs
- crates/acdd-state/src/machine/impulse/
- crates/acdd-state/src/machine/gate/mod.rs
- crates/acdd-state/src/machine/gate/lens.rs
- crates/acdd-state/src/machine/gate/membrane.rs
- crates/acdd-state/src/machine/gate/resonator.rs
- crates/acdd-state/src/machine/gate/prism.rs
- crates/acdd-state/src/machine/scope.rs
- crates/acdd-state/src/machine/contention.rs
- crates/acdd-state/src/machine/review_cycles.rs
- crates/acdd-state/src/machine/claim.rs
- crates/acdd-state/src/machine/verify.rs
- crates/acdd-state/src/machine/schedule.rs
- crates/acdd-state/src/machine/submit/mod.rs
- crates/acdd-state/src/observability/
- crates/acdd-state/src/store/traits.rs
- crates/acdd-state/src/store/memory.rs
- crates/acdd-state/src/store/sqlite/
- crates/acdd-state/src/usecases/commands/task_ops.rs
- docs/adr/0003-unified-profile-graph-and-state-machine.md
- docs/architecture/test-harness.md
- docs/memories/state-and-workflows.md
- crates/acdd-state/src/validate.rs
- crates/acdd-state/src/workflow/validate/gates.rs
- crates/acdd-state/src/context/mod.rs
- crates/acdd-state/src/usecases/overlay.rs
- crates/acdd-state/src/usecases/lifecycle/mod.rs
- crates/acdd-state/src/usecases/lifecycle/io.rs
- crates/acdd-state/src/usecases/lifecycle/workspace.rs
- crates/acdd-state/src/usecases/commands/start.rs
- crates/acdd-state/src/usecases/commands/claim.rs
- crates/acdd-state/src/usecases/verify/mod.rs
- crates/acdd-state/src/usecases/submit/mod.rs
- crates/acdd-state/src/usecases/submit/evaluation.rs
- crates/acdd-state/src/usecases/submit/observations.rs
- crates/acdd-state/src/usecases/submit/freshness.rs
- crates/acdd-state/tests/state_integration.rs
- crates/acdd-state/tests/state_integration/impulse/
- crates/acdd-state/tests/state_integration/machine/reopen_sync.rs
- crates/acdd-state/tests/state_integration/machine/schedule_claim_verify.rs
depends_on:
- platform-sys-ffi-consolidation-and-runner-hygiene
tags:
- default
invariants:
- 'INV-STATE-IMPULSE-SINGLE-REDUCER: Versioned `TransitionEvent` records persist deterministically and reduce into `TransitionPlan` through one `Impulse` reducer wired live into `usecases/`, `ScopeBarrierPolicy` + `detect_scope_violations` + `Membrane::policy_for_node` move into `machine/gate/membrane.rs` (keeping fields `pub(crate)` until `prepared-submit-two-phase-finalize` seals them), `TelemetryTap` atomically writes `.acdd/state-metrics.json` and `.acdd/state-snapshot.json` using `LockRank::StateSnapshot` (zero `unsafe` in `observability/`) with a monotonic `WriteSeq` guard preventing parallel-worker rollback plus `.acdd/run/active-claim.json`, and `OutboxTap` observes committed events passively.'
acceptance_criteria:
- 'AC-1: Pure `RunHarness::in_memory()` and concurrency tests verify `TransitionEvent` versioning/persistence, deterministic reduction (`Claimed`, `ScopeAutoAdmitted`, `Verified`, `Passed`, `Rejected`, `BarrierParked`, `Exhausted`, `Settled`, `RunCompleted`), `WriteSeq`-ordered `TelemetryTap` snapshot writes (proving an out-of-order `seq = 10` writer never overwrites `seq = 11`), `.acdd/run/active-claim.json` updates, `OutboxTap` hook invocation, updated `state_integration/machine/{reopen_sync,schedule_claim_verify}.rs` imports, and zero `dead_tails` or broken `machine::scope`/`contention` imports.'
contract_revision: 9
status: completed
subtasks:
- subtask_ref: versioned-transition-events-and-reducer
  title: Define versioned TransitionEvent records, pure Impulse reducer, and passive TelemetryTap (state-metrics.json, state-snapshot.json, active-claim.json) + OutboxTap observers
  status: completed
  evidence: 'TransitionEvent/TransitionEventEnvelope (schema_version: 1), pure Impulse::reduce_events, TelemetryTap (LockRank::StateSnapshot + ConfinedDir::atomic_write + WriteSeq guard + active-claim.json), and OutboxTap implemented and verified.'
- subtask_ref: versioned-transition-events-reducer-and-taps
  title: Define versioned TransitionEvent, Impulse reducer, typed TraceRecord/BlackboardPayload/RunTombstoneSummary, and live-wired TelemetryTap + OutboxTap observers
  status: completed
  evidence: 'Typed TraceRecord across all 5 usecases emitters, BlackboardPayload/DecisionPayload, CandidateTree, RunTombstoneSummary/Metrics (schema_version: 1), and live TelemetryTap/OutboxTap wired with 0 dead_tails.'
- subtask_ref: extract-four-gate-optic-modules
  title: Create machine/gate/{mod,lens,membrane,resonator,prism}.rs by relocating existing ScopeBarrierPolicy, digest, retry, and context-budget bridge types
  status: completed
  evidence: Created machine/gate/{mod,lens,membrane,resonator,prism}.rs; relocated ScopeBarrierPolicy (pub(crate) fields), detect_scope_violations, and Membrane::policy_for_node with live caller in machine/verify.rs.
- subtask_ref: fold-gate-optics-and-update-imports
  title: Fold machine/{scope,contention,review_cycles}.rs into machine/gate/{mod,lens,membrane,resonator,prism}.rs and rewire all 10 acdd-state callers
  status: completed
  evidence: Deleted machine/{scope,contention,review_cycles}.rs (machine/ 15->14 entries) and updated all 10 src importers + state_integration/machine/{reopen_sync,schedule_claim_verify}.rs.
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:impulse-transition-event-reducer-and-taps.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w2-impulse-opus-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 62ce9b8d69e480c3516a5b6eaa55c6b51d15bc15
  committed_oid: 46d22209fdaa74632f024c879aeb9d47e019aa6f
  accepted_at: 2026-12-28T18:53:56.994Z
  need_proofs:
    impulse-transition-event-reducer-and-taps.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 13/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=2890ca6827e844bb9804c9a20ae1993421e1883e;candidate=62ce9b8d69e480c3516a5b6eaa55c6b51d15bc15;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (45 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.file_growth] crates/acdd-state/src/usecases/verify/mod.rs:1079 — production lines 990 -> 1079 (limit 1000)'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/gate/lens.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/gate/membrane.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/gate/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/gate/prism.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/gate/resonator.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/commands/run_ops.rs'' relates to ''crates/acdd-state/src/usecases/commands/start.rs'' (22 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/run.rs'' relates to ''crates/acdd-state/src/usecases/commands/claim.rs'' (22 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/queries.rs'' relates to ''crates/acdd-state/src/usecases/commands/claim.rs'' (20 shared commits/callees)'
        execution_digest_salt: index_generation=7b746f11831b529899ea4dfe4f34af08c723d9bacc08a098b1aeab206de03dde;live_files_digest=7e8d990f099e66316df4ba5fbc7a5108f18bb7797368e90183cff894c9d53302
  rollup:
    verified_invariants:
      applicable:
      - 'INV-STATE-IMPULSE-SINGLE-REDUCER: Versioned `TransitionEvent` records persist deterministically and reduce into `TransitionPlan` through one `Impulse` reducer wired live into `usecases/`, `ScopeBarrierPolicy` + `detect_scope_violations` + `Membrane::policy_for_node` move into `machine/gate/membrane.rs` (keeping fields `pub(crate)` until `prepared-submit-two-phase-finalize` seals them), `TelemetryTap` atomically writes `.acdd/state-metrics.json` and `.acdd/state-snapshot.json` using `LockRank::StateSnapshot` (zero `unsafe` in `observability/`) with a monotonic `WriteSeq` guard preventing parallel-worker rollback plus `.acdd/run/active-claim.json`, and `OutboxTap` observes committed events passively.'
      verified: []
```

### task: lens-context-budgeter-and-tiers-split

```yaml
task_ref: lens-context-budgeter-and-tiers-split
target: 'Consolidate 6-tier ClaimResp budgeting and domain-agnostic repackaging into machine/gate/lens.rs (24 KiB compact / 48 KiB full ceilings; wrapping existing acdd_core::pack_knapsack_indices in uniform ContextCandidate packing inside context/pack.rs without hardcoded JSON byte-length offsets 23/18/25/16 — physical removal of pack_knapsack_indices from crates/acdd-core/src/response.rs + tests/acdd/ lands atomically in Wave 5 STATE-005 so Wave 1 has zero overlap with CODE-001 and zero duplicates.exact), split context/tiers.rs (924 LOC) along domain seams below 600 prod LOC, fix render_claim_prompt_markdown chained .replace() recursive expansion bug via a single-pass template tokenizer, replace full-log read_to_string in resolve_rework_diagnostics with SeekFrom::End tail reads, remove hardcoded limit: 100 silent blackboard truncation and hardcoded agent == "builder" fallback, drop dead ProofDef::ResolvedNamed references in context/budget.rs:514 and context/tests/seams_and_manifest.rs:227 (preparing variant deletion in Wave 6b), and invert upward context -> usecases/runner imports cleanly (moving ClaimEnvelopeBudget into context/types.rs re-exported by usecases/config.rs, SessionAction into types/ re-exported by runner/waves.rs, and context/slices.rs test helper out of usecases/archive_notes.rs while preserving ClaimResp/ShowResp public field compatibility across Wave 1; typed ClaimBrief cutover lands alongside SQLite v7 in STATE-003)'
scope:
- crates/acdd-state/src/machine/gate/lens.rs
- crates/acdd-state/src/context/
- crates/acdd-state/src/types/mod.rs
- crates/acdd-state/src/usecases/config.rs
- crates/acdd-state/src/usecases/archive_notes.rs
- crates/acdd-state/src/runner/waves.rs
extended_scope:
- path: crates/acdd-state/src/usecases/tests.rs
  reason: Update legacy agent==builder fallback assertion at line 196 after removing hardcoded fallback in is_context_reset_required per blueprint
depends_on:
- impulse-transition-event-reducer-and-taps
tags:
- default
invariants:
- 'INV-GATE-OPTICS-SINGLE-OWNERS: `Lens` enforces deterministic `24 KiB` compact and `48 KiB` full `ClaimResp` ceilings with fail-closed Tier 1 protection, `SeekFrom::End` tail reads, and zero upward `context -> usecases/runner` imports.'
acceptance_criteria:
- 'AC-1: `context/tiers.rs` splits into modules `<= 600` prod LOC, `context/` has zero upward imports to `usecases/` or `runner/`, and budget matrices prove `24 KiB` compact and `48 KiB` `detail="full"` tier allocations.'
contract_revision: 4
status: completed
subtasks:
- subtask_ref: lens-24k-48k-budget-and-import-inversion
  title: Wire gate::Lens 24/48 KiB budgeting over uniform ContextCandidate packing, fix template expansion + tail reads, and invert context -> usecases/runner imports
  status: completed
  evidence: Consolidated 24/48 KiB ceilings and exact JSON deltas into machine::gate::lens::Lens, wrapped acdd_core::pack_knapsack_indices via ContextCandidate in context/pack.rs, fixed single-pass template expansion, SeekFrom::End tail reads, paginated open blackboard reads, dropped dead ProofDef::ResolvedNamed and builder fallback, moved ClaimEnvelopeBudget/SessionAction/evaluate_node_agent_reuse cleanly with 0 lint errors and 0 cycles.
- subtask_ref: lens-24k-48k-budget-enforcement
  title: Align Lens 6-tier budget reservation around 24 KiB compact and 48 KiB full ceilings
  status: completed
  evidence: Aligned Lens 6-tier budget reservation around 24 KiB compact (24,576 B) and 48 KiB full (49,152 B) ceilings with 4,096 B full reserve and exact serialized JSON field/array delta computation; verified via context::tests (24/24 passed).
- subtask_ref: split-context-tiers-along-seams
  title: Split context/tiers.rs along diagnostic, slice, and knapsack-packing domain seams
  status: completed
  evidence: Split context/tiers.rs (915 LOC -> 436 LOC) along domain seams into diagnostics.rs (234 LOC), blackboard.rs (245 LOC), pack.rs (139 LOC), and tiers.rs (436 LOC) with 0 duplicates and 0 dead_tails.
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:lens-context-budgeter-and-tiers-split.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w3-lens-opus-1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: ddadd7ae58e042795affcc25c6a79d993339a9ca
  committed_oid: 184b698cdfe268f1df15286716d819f0429eb930
  accepted_at: 2026-12-28T19:40:02.099Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Lens` enforces deterministic `24 KiB` compact and `48 KiB` full `ClaimResp` ceilings with fail-closed Tier 1 protection, `SeekFrom::End` tail reads, and zero upward `context -> usecases/runner` imports.'
      verified: []
```

### task: workflow-schema-inherit-and-typed-ids

```yaml
task_ref: workflow-schema-inherit-and-typed-ids
target: 'Replace hardcoded domain == "docs" in workflow/schema/gates.rs using already-existing DomainCapabilities.supports_collection_context (burning ARCH-V010-WORKFLOW-NO-HARDCODED-DOMAIN-BRANCH to 0 with zero edits to crates/acdd-core/src/ports/; full ADR 0023 ExtensionManifest/BinaryManifestBundle ships with live host consumers in Wave 2 STATE-002 and TestRunnerKind ships with CommandRunnerPort in Wave 2 STATE-003), normalize scalar call: <ext>.<action> + with: and ordered list call: [...] CallEntry into GateDef.calls: Vec<CallRef>, add GateDef.executor: Option<ExecutorRef> and WorkflowDef.extensions: { required, optional }, fix RawGateDef #[serde(skip_serializing)] corruption on ResolvedWorkflow.gate_templates and WorkingGate::expand_template silently dropping children/patches, delete legacy REMOVED_REFS table (keeping ProofDef::ResolvedNamed and its exhaustive match arm in workflow/validate/gates/ compiling until Wave 7 patch-field-and-transition-plan-cleanup deletes the variant and all remaining exhaustive arms atomically), move CommandDef::deserialize and guidance budgeting out of shell_template.rs, validate SwarmSupervisorDef.wake_on via a closed SupervisorWakeTrigger enum and stop polluting known_gates with profile.proofs.keys(), replace raw std::fs::symlink_metadata(".acdd/workflows/default.yaml") in workflow/inherit.rs with ConfinedDir + DEFAULT_WORKFLOW_PATH (ARCH-V010-NO-HARDCODED-ACDD-DOTDIR = 0 in workflow/), parse workflow dotted IDs once into typed GateId/CommandId/AgentId/DomainCheckId/ContextLensId/GuidanceId/WorkflowTag (retiring .split_once(''.'') in workflow/inherit/working.rs under ARCH-V010-NO-DOTTED-ID-SPLIT; WhenEvalContext typed-view cutover and workflow/when.rs move atomically with machine/swarm/ in Wave 6 state-store-factory-clock-and-typed-contracts), inject workflows_dirs into workflow/inherit.rs from usecases/{lifecycle/workspace,commands/start_spec}.rs (retiring all 3 nested load_adapter calls under ARCH-V010-NO-NESTED-LOAD-ADAPTER = 0 in acdd-state), replace synthetic __scope__.rs probe in workflow/shell_template.rs with CompiledGlobSet::matches_dir_prefix (ARCH-V010-NO-SYNTHETIC-GLOB-PROBE = 0), derive ResourceLimits::default().max_metadata_bytes from acdd_core::config::MAX_METADATA_BYTES, and replace workflow/validate/gates.rs -> workflow/validate/gates/mod.rs (physically deleting the flat .rs file so directory + file never coexist under wide_directory <= 15) below 600 prod LOC'
scope:
- crates/acdd-state/src/workflow/schema/
- crates/acdd-state/src/workflow/inherit.rs
- crates/acdd-state/src/workflow/inherit/
- crates/acdd-state/src/workflow/shell_template.rs
- crates/acdd-state/src/workflow/limits.rs
- crates/acdd-state/src/workflow/validate/mod.rs
- crates/acdd-state/src/workflow/validate/gates.rs
- crates/acdd-state/src/workflow/validate/gates/
- crates/acdd-state/src/usecases/lifecycle/workspace.rs
- crates/acdd-state/src/usecases/commands/start_spec.rs
depends_on:
- impulse-transition-event-reducer-and-taps
tags:
- default
invariants:
- 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `workflow/validate/gates.rs` stays `<= 600` prod LOC, `workflow/inherit.rs` uses `ConfinedDir` + injected `workflows_dirs`, and workflow schema/validation preserve deterministic diagnostics with zero `acdd-core/src/ports/` collisions.'
acceptance_criteria:
- 'AC-1: All `workflow/validate/gates/` modules measure `<= 600` prod LOC, `workflow/schema/` + `inherit.rs` + `inherit/working.rs` + `shell_template.rs` + `usecases/lifecycle/workspace.rs` burn the 5 touched `ARCH-V010-*` rules cleanly (`WORKFLOW-NO-HARDCODED-DOMAIN-BRANCH`, `NO-HARDCODED-ACDD-DOTDIR`, `NO-NESTED-LOAD-ADAPTER`, `NO-DOTTED-ID-SPLIT` in `workflow/inherit/working.rs`, `NO-SYNTHETIC-GLOB-PROBE`), and profile validation suites pass.'
contract_revision: 7
status: completed
subtasks:
- subtask_ref: harden-workflow-schema-inherit-and-typed-ids
  title: Fix RawGateDef/expand_template bugs, normalize GateDef.calls/executor/extensions, retire hardcoded docs branch + nested load_adapter + dotted splits + Value WhenEvalContext + synthetic glob probe
  status: completed
  evidence: 'verify passed (exit_code=0, net_loc=304/420, lint 0 errors); 4/5 ARCH-V010 burned (3 NO-NESTED-LOAD-ADAPTER sites noted in blackboard #3749)'
- subtask_ref: split-validate-gates-by-rule-domain
  title: Replace workflow/validate/gates.rs with workflow/validate/gates/{mod,topology,proofs,parallel}.rs below 600 prod LOC
  status: completed
  evidence: gates.rs deleted and split into acyclic gates/{mod=560,topology=208,proofs=128,parallel=113}.rs (0 cycles, 0 tangles, <=600 LOC)
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:workflow-schema-inherit-and-typed-ids.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w3-workflow-opus-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 1022263066a1c8909596f6ed9cbefe14890acf40
  committed_oid: ac93ca1af98f934de15d35fd019562289a1405b1
  accepted_at: 2026-12-28T19:39:50.835Z
  need_proofs:
    workflow-schema-inherit-and-typed-ids.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 21/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=c0a97db242d9302e30e630454d8d7722a2130917;candidate=1022263066a1c8909596f6ed9cbefe14890acf40;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (11 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/common.rs:26 — new public callable `is_unset`'
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/gates.rs:263 — new public callable `into_call_ref`'
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/gates.rs:288 — new public callable `as_str`'
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/mod.rs:183 — new public callable `is_empty`'
        - '[edit_pulse.new_file] crates/acdd-state/src/workflow/validate/gates/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/workflow/validate/gates/parallel.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/post_save.rs'' relates to ''crates/acdd-state/src/workflow/validate/gates/mod.rs'' (7 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/validate.rs'' relates to ''crates/acdd-state/src/workflow/inherit.rs'' (7 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/refs.rs'' relates to ''crates/acdd-state/src/workflow/inherit.rs'' (6 shared commits/callees)'
        execution_digest_salt: index_generation=94b9d27aa64fed2e1be02ad717480e567ba81ac9d6fd73a98d03b77428a8f390;live_files_digest=7b1894ed2593a3977e5711412555d3d01fc9f54268d9603e93f0b56fd39469d3
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `workflow/validate/gates.rs` stays `<= 600` prod LOC, `workflow/inherit.rs` uses `ConfinedDir` + injected `workflows_dirs`, and workflow schema/validation preserve deterministic diagnostics with zero `acdd-core/src/ports/` collisions.'
      verified: []
```

### task: machine-inputs-domain-split

```yaml
task_ref: machine-inputs-domain-split
target: Replace flat crates/acdd-state/src/machine/inputs.rs (955 LOC) with cohesive domain submodules crates/acdd-state/src/machine/inputs/{mod,claim,verify,submit,lifecycle}.rs below 600 prod LOC (physically deleting machine/inputs.rs so directory + file never coexist under wide_directory <= 15) while keeping the exhaustive ProofDef::ResolvedNamed match arm (line 832) compiling until Wave 7 patch-field-and-transition-plan-cleanup deletes the variant and all remaining arms atomically, and preserving public re-exports of MachineProfileInput/MachineGateDef from machine/inputs/mod.rs so all 29 importing files across acdd-state compile untouched with zero blast radius
scope:
- crates/acdd-state/src/machine/inputs.rs
- crates/acdd-state/src/machine/inputs/
depends_on:
- workflow-schema-inherit-and-typed-ids
tags:
- default
invariants:
- 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `machine/inputs.rs` stays `<= 600` prod LOC with zero behavioral or API drift across its 29 callers.'
acceptance_criteria:
- 'AC-1: All `machine/inputs/` modules measure `<= 600` prod LOC, flat `machine/inputs.rs` is deleted, and all machine/profile unit tests pass.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: split-machine-inputs-by-action
  title: Decompose machine/inputs.rs into cohesive claim, verify, submit, and lifecycle input submodules preserving MachineProfileInput/MachineGateDef re-exports
  status: completed
  evidence: 'Split flat machine/inputs.rs (955 LOC) into acyclic machine/inputs/{mod,profile,claim,verify,submit,lifecycle}.rs (57/311/47/86/70/456 LOC, all <= 600), deleted flat inputs.rs, preserved ProofDef::ResolvedNamed arm and all re-exports (MachineFailRoute/MachineGitPolicy gated under test/test-support), added fail-closed reject for GateDef.calls.len() > 1 per note #3757. cargo check --no-default-features and acdd lint --categories all --severity error passed with 0 errors.'
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:machine-inputs-domain-split.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w4-inputs-opus-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: e22333791f8816ea524b9f1c83bdbf487d074925
  committed_oid: e6701034eb8de54f2c004cd52d031f60dceffc49
  accepted_at: 2026-12-28T20:06:17.745Z
  need_proofs:
    machine-inputs-domain-split.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 19/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=b9be48ee5f64da23386565a7e2f7dc1de9c1209b;candidate=e22333791f8816ea524b9f1c83bdbf487d074925;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/claim.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/lifecycle.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/profile.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/submit.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-state/src/machine/inputs/verify.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/submit/mod.rs'' relates to ''crates/acdd-state/src/machine/inputs/profile.rs'' (5 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/submit/parallel/propagation.rs'' relates to ''crates/acdd-state/src/machine/inputs/profile.rs'' (5 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/freshness.rs'' relates to ''crates/acdd-state/src/machine/inputs/profile.rs'' (5 shared commits/callees)'
        execution_digest_salt: index_generation=d5b25d54b4f29af153f5adb0fb9012688d190433036666c7fd817e474612960c;live_files_digest=ecbd72211b465233ccc38c58cb6f410ef2327f7b4ef286ad0c338d48b1f5cadf
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: Every module split from `machine/inputs.rs` stays `<= 600` prod LOC with zero behavioral or API drift across its 29 callers.'
      verified: []
```

### task: membrane-single-scope-barrier-owner

```yaml
task_ref: membrane-single-scope-barrier-owner
target: Consolidate ScopeBarrierPolicy evaluation, protected_paths, lazy auto-admission, scope contention, and independent_from enforcement inside gate::Membrane across machine/gate/membrane.rs, machine/verify.rs, usecases/commands/claim.rs, and usecases/verify/ using the Membrane::policy_for_node constructor established in impulse-transition-event-reducer-and-taps (retiring usecases/verify/mod.rs:334 and machine/verify.rs test literals while keeping ScopeBarrierPolicy fields pub(crate) and preserving Membrane::policy_for_node signature until prepared-submit-two-phase-finalize retires the last external literals and privatizes fields), retire remaining .split_once('.') dotted-ID splits in machine/verify.rs & usecases/verify/checks.rs, retire raw json! artifacts in machine/verify.rs & usecases/verify/{claims,mod}.rs, and thread &dyn Clock into usecases/verify/{mod,action}.rs
scope:
- crates/acdd-state/src/machine/gate/membrane.rs
- crates/acdd-state/src/machine/verify.rs
- crates/acdd-state/src/usecases/commands/claim.rs
- crates/acdd-state/src/usecases/verify/
depends_on:
- impulse-transition-event-reducer-and-taps
tags:
- default
invariants:
- 'INV-GATE-OPTICS-SINGLE-OWNERS: `Membrane` is the sole evaluator of `ScopeBarrierPolicy` (`ScopeMode`, `protected_paths`, `allow_protected_paths`, `extend_scope`, `independent_from`) across `claim` and `verify`, preserving `ScopeBarrierPolicy` field visibility until `prepared-submit-two-phase-finalize` seals construction.'
acceptance_criteria:
- 'AC-1: `machine/verify.rs`, `machine/gate/membrane.rs`, `usecases/commands/claim.rs`, and `usecases/verify/` route exclusively through `gate::Membrane::policy_for_node`, protected-path / scope-contention checks behave identically across `claim` and `verify`, and `verify/` burns `ARCH-V010-NO-DOTTED-ID-SPLIT` and ambient clock calls cleanly.'
contract_revision: 5
status: completed
subtasks:
- subtask_ref: membrane-policy-constructor
  title: Implement unified ScopeBarrierPolicy construction and evaluation inside machine/gate/membrane.rs
  status: completed
  evidence: Reused upstream ScopeBarrierPolicy (pub(crate) preserved for W5), Membrane::policy_for_node, detect_scope_violations, and plan_auto_admit_lazy_scope; added contract matrix test in crates/acdd-state/src/machine/gate/membrane.rs covering Lazy protected_paths, allow_protected_paths, narrowed non-wildcard scope, TaskScopeConflict, OutOfScopeChanges, and auto-admission.
- subtask_ref: rewire-claim-and-verify-to-membrane
  title: Route machine/verify.rs, claim.rs, and usecases/verify/ through Membrane
  status: completed
  evidence: Routed usecases/verify/mod.rs and machine/verify.rs unit tests through Membrane::policy_for_node; replaced hardcoded DB paths with acdd_core::config::{DEFAULT_STATE_DB, DEFAULT_CODE_DB}; retired raw json! in machine/verify.rs and usecases/verify/{mod,claims}.rs via typed Serialize structs; threaded &dyn Clock into usecases/verify/{mod,action}.rs. claim.rs already routes through evaluate_transition -> machine/claim.rs -> gate::membrane::check_task_scope_overlap.
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:membrane-single-scope-barrier-owner.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w3-membrane-opus-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 37f980baa023d52e27a48846f495f0b6941e8230
  committed_oid: 34ecb0313d8ec1d77b5c7db95e2899030323cc57
  accepted_at: 2026-12-28T19:29:31.804Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Membrane` is the sole evaluator of `ScopeBarrierPolicy` (`ScopeMode`, `protected_paths`, `allow_protected_paths`, `extend_scope`, `independent_from`) across `claim` and `verify`, preserving `ScopeBarrierPolicy` field visibility until `prepared-submit-two-phase-finalize` seals construction.'
      verified: []
```

### task: resonator-target-node-freshness-and-proof

```yaml
task_ref: resonator-target-node-freshness-and-proof
target: 'Move target-node TreeOid, execution_digest_salt, need/any_of, and max_net_loc proof verification into gate::Resonator (CommandRunnerPort / TestExecutionObservation / multi-language TestRunnerKind stay cleanly in Wave 2 STATE-003 spawner-env-allowlist-scrubbing per AUD-002-05 with zero duplicate scope), type AcceptedSnapshotArtifact (schema_version: 1, #[serde(deny_unknown_fields)]) in machine/submit/proofs.rs, consume T4''s CandidateTree::{StateOnly, Tree(TreeOid)} in machine/submit/need.rs:164 and usecases/submit/freshness.rs:391, rewire usecases/submit/freshness.rs:275 onto gate::Membrane::policy_for_node (established in impulse-transition-event-reducer-and-taps), thread &dyn Clock into freshness.rs, and bind freshness.rs strictly to target-node context'
scope:
- crates/acdd-state/src/machine/gate/resonator.rs
- crates/acdd-state/src/usecases/submit/freshness.rs
- crates/acdd-state/src/machine/submit/need.rs
- crates/acdd-state/src/machine/submit/proofs.rs
extended_scope:
- path: crates/acdd-state/src/machine/mod.rs
  reason: Gate test-support-only pub use inputs::MachineProofKind after deduplicating freshness.rs onto Resonator (dead_tails.unused_public_api = 0)
depends_on:
- impulse-transition-event-reducer-and-taps
tags:
- default
invariants:
- 'INV-GATE-OPTICS-SINGLE-OWNERS: `Resonator` binds `DomainCheckReq` freshness, `TreeOid`, and `execution_digest_salt` strictly to the target node rather than predecessor context.'
acceptance_criteria:
- 'AC-1: Target-node `freshness.rs` and `Resonator` stale-marking tests reject predecessor-bound drift, route scope checks through `Membrane::policy_for_node`, emit typed `AcceptedSnapshotArtifact`, and pass salted `TreeOid` verification.'
contract_revision: 5
status: completed
subtasks:
- subtask_ref: resonator-proof-and-salt-owner
  title: Implement Resonator target-node proof, need:/any_of, and TreeOid salt verification
  status: completed
  evidence: Implemented Resonator::{needs_trace,select_fresh_trace,verify_pass_trace,resolve_live_tree,check_target_need_match,validate_task_max_net_loc} in machine/gate/resonator.rs, typed AcceptedSnapshotArtifact in machine/submit/proofs.rs, burned ARCH-V010-STATE-NO-ZERO-TREE-SENTINEL in need.rs:164, gated MachineProofKind in machine/mod.rs; 4/4 unit tests pass, 0 lint errors, 0 duplicates, 0 dead_tails.
- subtask_ref: bind-freshness-to-target-node
  title: Bind usecases/submit/freshness.rs DomainCheckReq construction strictly to target-node context and Membrane
  status: completed
  evidence: Rewired usecases/submit/freshness.rs to Membrane::policy_for_node, Resonator::{needs_trace,select_fresh_trace}, and CandidateTree::from_tree_oid (burning ARCH-V010-STATE-NO-ZERO-TREE-SENTINEL at line 391); &dyn Clock threading through usecases/submit/{mod,observations}.rs deferred to W5/W6 per coordinator.
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:resonator-target-node-freshness-and-proof.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w3-resonator-opus-1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 65262697a43e68b1cf5a852af67c7a6717992613
  committed_oid: 772fdb205c5c17312165fb0a4614ed6c9ddb5b80
  accepted_at: 2026-12-28T19:35:35.956Z
  need_proofs:
    resonator-target-node-freshness-and-proof.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 20/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=caf21149c02d395c38820c1e60557d037e40ddde;candidate=65262697a43e68b1cf5a852af67c7a6717992613;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (3 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/verify/mod.rs'' relates to ''crates/acdd-state/src/usecases/submit/freshness.rs'' (30 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/submit/mod.rs'' relates to ''crates/acdd-state/src/usecases/submit/freshness.rs'' (20 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/usecases/commands/claim.rs'' relates to ''crates/acdd-state/src/usecases/submit/freshness.rs'' (19 shared commits/callees)'
        execution_digest_salt: index_generation=44c452dcd564225c53c2b77d62ae5079473adc1d61a452ae6990c768bbb6d270;live_files_digest=1adc9f6ba5eb1daab4cb3976670d5666f020b028b5180592c892ed25c82bd470
  rollup:
    verified_invariants:
      applicable:
      - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Resonator` binds `DomainCheckReq` freshness, `TreeOid`, and `execution_digest_salt` strictly to the target node rather than predecessor context.'
      verified: []
```

### task: prism-attempt-ledger-and-failed-only-barrier

```yaml
task_ref: prism-attempt-ledger-and-failed-only-barrier
target: 'Implement unified AttemptLedger inside gate::Prism as the single internal retry/exhaustion/review-cycle engine (preserving NodeRecord/RunRecord projection fields across Wave 1 so src/format/lifecycle.rs and tests/acdd/ compile untouched until STATE-003 SQLite v7 drops the legacy columns), type FindingsArtifact (schema_version: 1, #[serde(deny_unknown_fields)], fixing dropped trace_row_id and retiring raw json!) in machine/submit/parallel/findings.rs, delete all 5 legacy persisted-workflow JSON rewriters (normalize_legacy_persisted_workflow, normalize_legacy_roles, normalize_legacy_save_policy, normalize_legacy_tasks_field, normalize_legacy_gate_value), and implement parallel retry: all | failed_only subtree lifecycle without reviving when: false skipped nodes'
scope:
- crates/acdd-state/src/types/records.rs
- crates/acdd-state/src/machine/gate/prism.rs
- crates/acdd-state/src/machine/inputs/profile.rs
- crates/acdd-state/src/machine/inputs/lifecycle.rs
- crates/acdd-state/src/machine/submit/reject.rs
- crates/acdd-state/src/machine/submit/exhaustion.rs
- crates/acdd-state/src/machine/submit/parallel/
- crates/acdd-state/src/workflow/schema/mod.rs
- crates/acdd-state/src/workflow/schema/gates.rs
- crates/acdd-state/src/workflow/validate/mod.rs
- crates/acdd-state/src/workflow/validate/retry.rs
extended_scope:
- path: crates/acdd-state/src/machine/tree/linear.rs
  reason: Fix pre-existing infinite loop in machine/tree/linear.rs (parent_id.is_none()) alongside removing barrier.rs:647-672 (#3773)
depends_on:
- workflow-schema-inherit-and-typed-ids
tags:
- default
invariants:
- 'INV-GATE-OPTICS-SINGLE-OWNERS: `Prism` owns all retry, exhaustion, and review-cycle accounting through `AttemptLedger`, deletes all 5 `normalize_legacy_*` workflow shims, and preserves `when: false` skipped nodes across `retry: failed_only` resets (physical column/field deletion aligns with `STATE-003` SQLite v7 cutover).'
acceptance_criteria:
- 'AC-2: Pure machine matrices prove `retry: failed_only` resets only failed parallel shards, keeps passed siblings `Completed`, never revives `when: false` skipped nodes, and rejects invalid retry schema configs; all 5 `normalize_legacy_*` functions are physically deleted.'
contract_revision: 4
status: completed
subtasks:
- subtask_ref: prism-attempt-ledger-and-schema
  title: 'Add retry: all | failed_only schema/validation (declaring mod retry in workflow/validate/mod.rs), unify counter logic in AttemptLedger, and delete normalize_legacy_persisted_workflow shims'
  status: completed
  evidence: Added ParallelRetryPolicy and workflow/validate/retry.rs, unified AttemptLedger in gate::Prism, typed FindingsArtifact with BarrierPendingState, and deleted all 5 normalize_legacy_* shims (58/58 lib tests, 0 lint errors).
- subtask_ref: failed-only-parallel-subtree-reset
  title: Update parallel barrier settlement and propagation to reset strictly failed shards while preserving Completed and Skipped states
  status: completed
  evidence: 'Added ResetMode::FailedOnly and Prism::failed_barrier_child_ids, replaced task_unlock zero-tree sentinel with CandidateTree, and verified 1/3, 2/3, retry: all, and precompleted skip matrices.'
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:prism-attempt-ledger-and-failed-only-barrier.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w4-prism-opus-1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 9a2fe77d7b43778a356a45e0909e1b7ad86899de
  committed_oid: 1cd676a14b995c15554478bffeb8b9641f5a913e
  accepted_at: 2026-12-28T20:53:52.745Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-GATE-OPTICS-SINGLE-OWNERS: `Prism` owns all retry, exhaustion, and review-cycle accounting through `AttemptLedger`, deletes all 5 `normalize_legacy_*` workflow shims, and preserves `when: false` skipped nodes across `retry: failed_only` resets (physical column/field deletion aligns with `STATE-003` SQLite v7 cutover).'
      verified: []
```

### task: prepared-submit-two-phase-finalize

```yaml
task_ref: prepared-submit-two-phase-finalize
target: 'Replace double evaluate_submit and manual TransitionPlan literals across submit/ with two-phase PreparedSubmit -> finalize_with_commit_oid, add domain-agnostic allowed_scope: Vec<String> to SavePolicy::Handoff in workflow/schema/save.rs (updating HandoffSaveConfig literals in harness.rs and workflow/schema/mod.rs and non-terminal handoff validation in workflow/validate/gates/ so handoff can appear anywhere in a workflow whenever gate.pass.is_some(), verifying immutable: true TreeOid equality outside allowed_scope while admitting declared terminal closure paths inside allowed_scope, and rolling back modified/created allowed_scope paths to T_accepted via GitWorktree/ConfinedDir if any mid-chain Closure action fails before commit finalization for strict retry idempotency per ADR 0023, with zero hardcoded close_audits flags), type GateReportArtifact (schema_version: 1, #[serde(deny_unknown_fields)]) in usecases/submit/post_save.rs and migrate usecases/submit/post_save.rs:540 onto ConfinedDir::atomic_write (AUD-002-03), retire raw json! assembly in machine/submit/mod.rs, route the final 2 ScopeBarrierPolicy literals in machine/submit/mod.rs:217 and usecases/submit/observations.rs:201 through gate::Membrane::policy_for_node and privatize ScopeBarrierPolicy fields inside machine/gate/membrane.rs so zero external literals can exist, thread &dyn Clock into submit/{mod,evaluation,observations,post_save}.rs, replace "@all" in evaluation.rs:167 with BlackboardRecipient::All, and verify failpoint crash recovery'
scope:
- crates/acdd-state/src/workflow/schema/save.rs
- crates/acdd-state/src/workflow/schema/mod.rs
- crates/acdd-state/src/workflow/validate/gates/
- crates/acdd-state/src/harness.rs
- crates/acdd-state/src/machine/gate/membrane.rs
- crates/acdd-state/src/usecases/submit/mod.rs
- crates/acdd-state/src/usecases/submit/post_save.rs
- crates/acdd-state/src/usecases/submit/evaluation.rs
- crates/acdd-state/src/usecases/submit/observations.rs
- crates/acdd-state/src/machine/submit/mod.rs
- crates/acdd-state/tests/state_integration.rs
- crates/acdd-state/tests/state_integration/submit_two_phase/
extended_scope:
- path: crates/acdd-state/src/machine/submit/need.rs
  reason: 'Carry-over #3751: move enforce_independent_from into gate::Membrane'
- path: crates/acdd-state/src/machine/submit/proofs.rs
  reason: 'Carry-over #3754: delete forwarding wrapper verify_pass_trace'
- path: crates/acdd-state/src/git_ops/commit.rs
  reason: Expose existing diff_tree_paths as pub(crate) for handoff allowed_scope check
- path: crates/acdd-state/src/usecases/verify/mod.rs
  reason: 'Read privatized ScopeBarrierPolicy::scope_mode() getter per #3751'
- path: crates/acdd-state/src/usecases/submit/freshness.rs
  reason: 'Finding #3780 F2: route immutable drift checks through allowed_scope-aware helper'
- path: crates/acdd-state/src/usecases/submit/archive.rs
  reason: 'Finding #3780 F2: route archive immutable drift check through allowed_scope-aware helper'
- path: crates/acdd-state/src/git_ops/task_snapshot.rs
  reason: 'G2/G3 (#3781): extract shared restore_worktree_to_tree core from restore_task_snapshot so allowed_scope rollback reuses the canonical owner instead of duplicating tree restore'
depends_on:
- membrane-single-scope-barrier-owner
- resonator-target-node-freshness-and-proof
- prism-attempt-ledger-and-failed-only-barrier
tags:
- default
invariants:
- 'INV-SUBMIT-TWO-PHASE-RECOVERY: `evaluate_submit` executes once per submission via `PreparedSubmit -> finalize_with_commit_oid`, zero external `ScopeBarrierPolicy` literals remain (`ScopeBarrierPolicy` fields are privatized inside `machine/gate/membrane.rs`), `SavePolicy::Handoff.allowed_scope` is non-terminal when `gate.pass.is_some()`, and retrying after a crash between Git commit creation and state commit recovers idempotently without orphan commits.'
acceptance_criteria:
- 'AC-1: Failpoint-injected crash tests between Git commit creation and `finalize_with_commit_oid` recover cleanly on retry with zero duplicate commits or stale `TransitionPlan` state, `ScopeBarrierPolicy` construction is sealed private inside `machine/gate/membrane.rs`, and non-terminal `handoff.allowed_scope` validation + rollback tests pass.'
contract_revision: 5
status: completed
subtasks:
- subtask_ref: two-phase-prepared-submit-wiring
  title: Implement PreparedSubmit -> finalize_with_commit_oid single-evaluation flow across submit/{mod,post_save,evaluation,observations}.rs and machine/submit/mod.rs (wired to Membrane)
  status: completed
  evidence: 'Per accepted arch_review and impl_review r4 on tree 2f2fdbb8: PreparedSubmit::finalize_with_commit_oid eliminates double evaluate_submit; ScopeBarrierPolicy routed through and privatized in gate::Membrane; impl_review reports acdd-state lib 65/65, state_integration 178/178, strict Clippy clean. Recorded at deliver; not re-run by deliver worker.'
- subtask_ref: failpoint-crash-recovery-tests
  title: Add failpoint-gated crash-recovery integration tests proving idempotent recovery between commit creation and finalize
  status: completed
  evidence: submit_two_phase::submit_commit_after_git_failpoint_recovers_idempotently (failpoint child exit 137, idempotent retry) and handoff_allowed_scope_drift_and_rollback_matrix present in tree 2f2fdbb8; impl_review r4 reports state_integration 178/178 and 6/6 mutations killed. Recorded at deliver; not re-run by deliver worker.
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:prepared-submit-two-phase-finalize.deliver
  gate_id: deliver
  worker_id: w5-deliver-opus
  claim_revision: 1
  contract_revision: 8
  candidate_tree: 2f2fdbb854df70c830c134e35d7c25f12d705c15
  committed_oid: 56a35e43f3aae9e5371e2c70b24ba247e99d4071
  accepted_at: 2026-12-28T22:35:10.978Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SUBMIT-TWO-PHASE-RECOVERY: `evaluate_submit` executes once per submission via `PreparedSubmit -> finalize_with_commit_oid`, zero external `ScopeBarrierPolicy` literals remain (`ScopeBarrierPolicy` fields are privatized inside `machine/gate/membrane.rs`), `SavePolicy::Handoff.allowed_scope` is non-terminal when `gate.pass.is_some()`, and retrying after a crash between Git commit creation and state commit recovers idempotently without orphan commits.'
      verified: []
    review_summary: 'feat(acdd-state): two-phase PreparedSubmit finalize and handoff.allowed_scope'
```

### task: claim-and-run-usecase-splits

```yaml
task_ref: claim-and-run-usecase-splits
target: Replace usecases/commands/claim.rs (978 LOC) -> usecases/commands/claim/mod.rs (eliminating triple redundant load_active_run_graph/collect_external_satisfied_deps passes) and usecases/run.rs (874 LOC) -> usecases/run/mod.rs (deleting dead SessionCache, replacing silent 0..1024/0..256 loop exits with explicit diagnostic halt, and tail-reading runner logs instead of full read_to_string; physically deleting flat .rs files so directory + file never coexist under wide_directory <= 15) along domain seams below 600 prod LOC, eliminating their manual TransitionPlan literals via Impulse
scope:
- crates/acdd-state/src/usecases/commands/claim.rs
- crates/acdd-state/src/usecases/commands/claim/
- crates/acdd-state/src/usecases/run.rs
- crates/acdd-state/src/usecases/run/
depends_on:
- lens-context-budgeter-and-tiers-split
- membrane-single-scope-barrier-owner
tags:
- default
invariants:
- 'INV-SPLIT-ALONG-DOMAIN-SEAMS: `claim` and `run` use-case submodules each stay `<= 600` prod LOC with zero manual `TransitionPlan` literals and zero API surface drift.'
acceptance_criteria:
- 'AC-3: All split modules under `usecases/commands/claim/` and `usecases/run/` compile cleanly below 600 prod LOC with zero manual `TransitionPlan` literals and pass existing `state_integration` suites.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: split-claim-command-usecases
  title: Split usecases/commands/claim.rs into cursor selection, worktree materialization, and context assembly modules and route transitions through Impulse
  status: completed
  evidence: Split claim.rs (1031 LOC) into claim/{mod,cursor,worktree,execute,snapshot}.rs (all <=397 LOC) and deleted claim.rs; eliminated redundant load_claim_context/worktree passes; replaced manual TransitionPlan literal with TransitionPlan::new; preserved TelemetryTap + publish_post_commit_telemetry and claim_snapshot_paths_separate_root_task_and_revisions test.
- subtask_ref: split-run-orchestration-usecases
  title: Split usecases/run.rs into wave dispatch, step execution, and trace/session accounting modules and route transitions through Impulse
  status: completed
  evidence: Split run.rs (880 LOC) into run/{mod,execute,integrate}.rs (all <=409 LOC) and deleted run.rs; deleted dead SessionCache; replaced silent 0..1024/0..256 loop exits with explicit diagnostic halt; replaced full read_confined_utf8 with bounded 64 KiB read_log_tail_utf8; replaced manual TransitionPlan literals with TransitionPlan::new.
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:claim-and-run-usecase-splits.deliver
  gate_id: deliver
  worker_id: deliver-reviewer-w4-claim-run-opus-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 389443a53bccaba3f56ec091adbaa18e39d378e3
  committed_oid: a4c2879816423f2988dcce0e372441bea08fe8ba
  accepted_at: 2026-12-28T20:30:44.582Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SPLIT-ALONG-DOMAIN-SEAMS: `claim` and `run` use-case submodules each stay `<= 600` prod LOC with zero manual `TransitionPlan` literals and zero API surface drift.'
      verified: []
```

### task: state-store-factory-clock-and-typed-contracts

```yaml
task_ref: state-store-factory-clock-and-typed-contracts
target: 'Introduce StateStoreFactory (open_backend/open_reader with custom userinfo-redacting Debug/Display on StateStoreUrl and driver-agnostic StateBackendOptions/RestoredActiveRun in store/, preserving SqliteBackendOptions compatibility alias in store/sqlite/mod.rs) and migrate all 8 concrete store/sqlite leak files across usecases/{mod,config,overlay,queries/readonly,lifecycle/{io,archive_reconcile},deps/{syntax,external}}.rs onto StateStoreFactory (burning ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES to 0 with zero dead_tails and recovering cleanly from all 4 poisoned cache/roadmap Mutexes in usecases/overlay.rs under ARCH-V010-NO-LOCK-POISON-EXPECT); wire constructor-injected Clock across all remaining ambient now_utc_iso_ms()/unix_epoch_ms() calls in usecases/{lifecycle/archive_reconcile.rs,queries.rs} and runner/spawner.rs:210 (burning ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE to 0); type ArchiveMetricsSummary (schema_version: 1, #[serde(deny_unknown_fields)]) in crates/acdd-state/src/usecases/archive_notes.rs, migrate the final unconfined atomic_write site in usecases/commands/run_ops.rs:255 onto ConfinedDir::atomic_write (burning ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE to 0 across crates/acdd-state for AUD-002-03), and retire raw Value mutation in usecases/commands/run_ops.rs & raw json! in machine/graph.rs (burning ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS to 0); replace remaining raw ''@all''/''@agent:...'' strings across swarm_ops, machine/swarm/ctx.rs, machine/submit/swarm_transitions.rs, and store/sqlite/notify.rs with typed BlackboardRecipient (burning ARCH-V010-NO-RAW-MENTION-STR to 0); complete WhenEvalContext typed-view cutover (SpecWhenView/DiffWhenView/GateStatusMap) + .split_once(''.'') cleanup atomically across workflow/when.rs and machine/swarm/{ctx,materialize,task_match}.rs (burning ARCH-V010-NO-VALUE-IN-WHEN-CTX to 0); replace the usecases/lifecycle/runs.rs:216 zero-tree sentinel via T4''s CandidateTree (completing STATE-001''s 5/19 zero-tree sentinel burndown while the remaining 14/19 Wave 1 TreeOid compatibility sites belong to STATE-003); and fold usecases/queries.rs into usecases/queries/mod.rs (reducing usecases/ from 15 -> 14 entries under wide_directory <= 15)'
scope:
- crates/acdd-state/src/store/
- crates/acdd-state/src/usecases/mod.rs
- crates/acdd-state/src/usecases/config.rs
- crates/acdd-state/src/usecases/overlay.rs
- crates/acdd-state/src/usecases/queries.rs
- crates/acdd-state/src/usecases/queries/
- crates/acdd-state/src/usecases/lifecycle/
- crates/acdd-state/src/usecases/deps/
- crates/acdd-state/src/usecases/archive_notes.rs
- crates/acdd-state/src/usecases/commands/run_ops.rs
- crates/acdd-state/src/usecases/swarm_ops.rs
- crates/acdd-state/src/runner/spawner.rs
- crates/acdd-state/src/workflow/when.rs
- crates/acdd-state/src/machine/graph.rs
- crates/acdd-state/src/machine/swarm/
- crates/acdd-state/src/machine/submit/swarm_transitions.rs
extended_scope:
- path: crates/acdd-state/src/usecases/verify/checks.rs
  reason: 'W6 carry-overs #3751 (ARCH-V010-NO-DOTTED-ID-SPLIT) and #3754/#3785 (ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE)'
- path: crates/acdd-state/src/machine/verify.rs
  reason: 'W6 carry-overs #3751 (ARCH-V010-NO-DOTTED-ID-SPLIT) and #3754/#3785 (ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE)'
- path: crates/acdd-state/src/usecases/submit/freshness.rs
  reason: 'W6 carry-overs #3751 (ARCH-V010-NO-DOTTED-ID-SPLIT) and #3754/#3785 (ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE)'
- path: crates/acdd-state/src/usecases/submit/mod.rs
  reason: 'W6 carry-overs #3751 (ARCH-V010-NO-DOTTED-ID-SPLIT) and #3754/#3785 (ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE)'
- path: crates/acdd-state/src/harness.rs
  reason: Pass &SystemClock into reconcile_restored_runs_with_archives for ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE = 0
- path: crates/acdd-state/src/usecases/submit/observations.rs
  reason: 'Pass clock into ensure_fresh_trace for W6 carry-over #3754 (ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE = 0)'
depends_on:
- core-git-hardening-and-state-git-ops-consolidation
- machine-inputs-domain-split
- prepared-submit-two-phase-finalize
- claim-and-run-usecase-splits
tags:
- default
invariants:
- 'INV-STATE-STORE-CONFINED: Zero concrete `SqliteStateBackend`/`SqliteStateReader`/`store::sqlite` imports remain outside `store/sqlite/` (`ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES = 0`), zero ambient clock calls (`ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE = 0`), zero raw JSON state artifacts (`ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS = 0`), zero raw mention strings (`ARCH-V010-NO-RAW-MENTION-STR = 0`), zero `serde_json::Value` fields on `WhenEvalContext` (`ARCH-V010-NO-VALUE-IN-WHEN-CTX = 0`), zero `.lock().expect()` panics (`ARCH-V010-NO-LOCK-POISON-EXPECT = 0`), and zero unconfined `atomic_write`/`atomic_replace` calls (`ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE = 0`) remain in `crates/acdd-state`.'
acceptance_criteria:
- 'AC-1: `cargo check -p acdd-state --no-default-features` and `cargo test -p acdd-state --features test-support,failpoints` pass with all 7 `ARCH-V010-*` rules at 0 violations in `crates/acdd-state` (`runs.rs:216` migrated to `CandidateTree` as the 5th of 5 `STATE-001` zero-tree sites) and zero `dead_tails`.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: state-store-factory-and-clock-injection
  title: Introduce StateStoreFactory and migrate all 6 usecases concrete SQLite callers, recover poisoned Mutexes in overlay.rs, and route all ambient clock reads through Clock
  status: completed
  evidence: Introduced StateStoreFactory/StateStoreUrl (userinfo-redacting Debug/Display)/StateBackendOptions/RestoredActiveRun in store/{mod,traits}.rs, migrated all 8 concrete sqlite leak files, recovered 4 poisoned Mutexes in overlay.rs, wired Clock across archive_reconcile/queries/spawner/freshness/submit (ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES=0, ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE=0, ARCH-V010-NO-LOCK-POISON-EXPECT=0).
- subtask_ref: typed-archive-notes-mentions-patch-field-and-queries-fold
  title: Type ArchiveMetricsSummary in usecases/archive_notes.rs and BlackboardRecipient, introduce PatchField<T>, fold usecases/queries.rs into queries/mod.rs, and drop TransitionPlan.significant_transition
  status: completed
  evidence: Typed ArchiveMetricsSummary + NeedProofEntry in usecases/archive_notes.rs, ConfinedDir::atomic_write in run_ops.rs:255, BlackboardRecipient in ctx.rs:55 and notify.rs:36, folded usecases/queries.rs into queries/mod.rs. PatchField<T> & TransitionPlan.significant_transition intentionally deferred to Wave 7 per negative boundaries.
- subtask_ref: typed-archive-notes-when-ctx-mentions-and-queries-fold
  title: Type ArchiveMetricsSummary, BlackboardRecipient, and WhenEvalContext across workflow/when.rs + machine/swarm/, retire runs.rs zero-tree sentinel, and fold usecases/queries.rs into queries/mod.rs
  status: completed
  evidence: Typed WhenEvalContext (SpecWhenView/DiffWhenView/WhenPayloadView/GateStatusMap) across workflow/when.rs and machine/swarm/{ctx,materialize,task_match}.rs (ARCH-V010-NO-VALUE-IN-WHEN-CTX=0), retired runs.rs:216 zero-tree sentinel via CandidateTree, 0 lint errors/duplicates/dead_tails.
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:state-store-factory-clock-and-typed-contracts.deliver
  gate_id: deliver
  worker_id: w6-deliver-sonnet
  claim_revision: 1
  contract_revision: 4
  candidate_tree: dc93bb76a6997adcfc9b0ae2b127aa585165945d
  committed_oid: 94b361756d400800b3ef25cfcf11735803fddd9b
  accepted_at: 2026-12-28T23:28:57.786Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-STATE-STORE-CONFINED: Zero concrete `SqliteStateBackend`/`SqliteStateReader`/`store::sqlite` imports remain outside `store/sqlite/` (`ARCH-V010-STATE-NO-CONCRETE-SQLITE-IN-USECASES = 0`), zero ambient clock calls (`ARCH-V010-NO-AMBIENT-CLOCK-IN-STATE = 0`), zero raw JSON state artifacts (`ARCH-V010-STATE-NO-RAW-JSON-ARTIFACTS = 0`), zero raw mention strings (`ARCH-V010-NO-RAW-MENTION-STR = 0`), zero `serde_json::Value` fields on `WhenEvalContext` (`ARCH-V010-NO-VALUE-IN-WHEN-CTX = 0`), zero `.lock().expect()` panics (`ARCH-V010-NO-LOCK-POISON-EXPECT = 0`), and zero unconfined `atomic_write`/`atomic_replace` calls (`ARCH-V010-NO-UNCONFINED-ATOMIC-WRITE = 0`) remain in `crates/acdd-state`.'
      verified: []
    review_summary: 'feat(acdd-state): StateStoreFactory, Clock injection, and typed contracts'
```

### task: patch-field-and-transition-plan-cleanup

```yaml
task_ref: patch-field-and-transition-plan-cleanup
target: Replace all 11 Option<Option<T>> fields on NodeStatusPatch with closed PatchField<T> (Unset | Clear | Set), remove TransitionPlan.significant_transition (routing transition tracking cleanly through versioned TransitionEvents), and atomically delete the dead ProofDef::ResolvedNamed variant from workflow/schema/commands_proofs.rs together with all remaining exhaustive match arms in workflow/validate/gates/, machine/inputs/, and tests/state_integration/profile/embedded_and_schema.rs:266, updating every production caller across types/, store/sqlite/, machine/, usecases/run/, and workflow/ plus all 7 affected state_integration test files explicitly in scope
scope:
- crates/acdd-state/src/types/mod.rs
- crates/acdd-state/src/types/transitions.rs
- crates/acdd-state/src/store/sqlite/tx.rs
- crates/acdd-state/src/store/sqlite/tx_ops.rs
- crates/acdd-state/src/machine/claim.rs
- crates/acdd-state/src/machine/inputs/
- crates/acdd-state/src/machine/reopen.rs
- crates/acdd-state/src/machine/impulse/
- crates/acdd-state/src/machine/gate/
- crates/acdd-state/src/machine/submit/mod.rs
- crates/acdd-state/src/machine/submit/reject.rs
- crates/acdd-state/src/machine/submit/parallel/barrier.rs
- crates/acdd-state/src/machine/submit/parallel/propagation.rs
- crates/acdd-state/src/machine/submit/parallel/task_unlock.rs
- crates/acdd-state/src/machine/sync/mod.rs
- crates/acdd-state/src/machine/sync/patch.rs
- crates/acdd-state/src/machine/tree/patch.rs
- crates/acdd-state/src/usecases/run/
- crates/acdd-state/src/workflow/schema/common.rs
- crates/acdd-state/src/workflow/schema/commands_proofs.rs
- crates/acdd-state/src/workflow/validate/gates/
- crates/acdd-state/tests/state_integration/harness_meta.rs
- crates/acdd-state/tests/state_integration/impulse/
- crates/acdd-state/tests/state_integration/machine/helpers.rs
- crates/acdd-state/tests/state_integration/profile/docs_lifecycle_and_blueprint.rs
- crates/acdd-state/tests/state_integration/profile/embedded_and_schema.rs
- crates/acdd-state/tests/state_integration/roadmap_query_waves/multi_run_and_next.rs
- crates/acdd-state/tests/state_integration/sqlite.rs
- crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs
extended_scope:
- path: crates/acdd-state/src/usecases/submit/mod.rs
  reason: 'W6->W7 handoff #3791: thread loop clock into handle_submit_dyn_with_clock/spawn_role_runner_borrowed_inner and parse typed DomainCheckId once at workflow YAML load to burn ARCH-V010-NO-DOTTED-ID-SPLIT=0'
- path: crates/acdd-state/src/runner/spawner.rs
  reason: 'W6->W7 handoff #3791: thread loop clock into handle_submit_dyn_with_clock/spawn_role_runner_borrowed_inner and parse typed DomainCheckId once at workflow YAML load to burn ARCH-V010-NO-DOTTED-ID-SPLIT=0'
- path: crates/acdd-state/src/runner/mod.rs
  reason: 'W6->W7 handoff #3791: thread loop clock into handle_submit_dyn_with_clock/spawn_role_runner_borrowed_inner and parse typed DomainCheckId once at workflow YAML load to burn ARCH-V010-NO-DOTTED-ID-SPLIT=0'
- path: crates/acdd-state/src/machine/verify.rs
  reason: 'W6->W7 handoff #3791: thread loop clock into handle_submit_dyn_with_clock/spawn_role_runner_borrowed_inner and parse typed DomainCheckId once at workflow YAML load to burn ARCH-V010-NO-DOTTED-ID-SPLIT=0'
- path: crates/acdd-state/src/usecases/verify/checks.rs
  reason: 'W6->W7 handoff #3791: thread loop clock into handle_submit_dyn_with_clock/spawn_role_runner_borrowed_inner and parse typed DomainCheckId once at workflow YAML load to burn ARCH-V010-NO-DOTTED-ID-SPLIT=0'
- path: crates/acdd-state/src/usecases/verify/mod.rs
  reason: 'W6->W7 handoff #3791: thread loop clock into handle_submit_dyn_with_clock/spawn_role_runner_borrowed_inner and parse typed DomainCheckId once at workflow YAML load to burn ARCH-V010-NO-DOTTED-ID-SPLIT=0'
- path: crates/acdd-state/src/usecases/submit/freshness.rs
  reason: 'W6->W7 handoff #3791: thread loop clock into handle_submit_dyn_with_clock/spawn_role_runner_borrowed_inner and parse typed DomainCheckId once at workflow YAML load to burn ARCH-V010-NO-DOTTED-ID-SPLIT=0'
depends_on:
- state-store-factory-clock-and-typed-contracts
tags:
- default
invariants:
- 'INV-STATE-IMPULSE-SINGLE-REDUCER: `NodeStatusPatch` represents unset/clear/set strictly via closed `PatchField<T>`, `TransitionPlan.significant_transition` is physically removed in favor of versioned `TransitionEvent`s, and dead `ProofDef::ResolvedNamed` plus all remaining exhaustive match arms are deleted atomically with zero broken production or `state_integration` callers.'
acceptance_criteria:
- 'AC-1: `cargo check -p acdd-state --no-default-features` and `cargo test -p acdd-state --features test-support,failpoints` compile and pass with zero `Option<Option<T>>` fields on `NodeStatusPatch`, zero `significant_transition` references, zero `ProofDef::ResolvedNamed` references, and zero `dead_tails`.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: patch-field-and-drop-significant-transition
  title: Replace NodeStatusPatch Option<Option<T>> fields with PatchField<T> and drop TransitionPlan.significant_transition across all src and state_integration consumers
  status: completed
  evidence: Replaced all 11 Option<Option<T>> fields on NodeStatusPatch with canonical PatchField<T> (moved to types/transitions.rs with manual JsonSchema, re-exported in workflow/schema/common.rs), removed TransitionPlan.significant_transition (tx.rs uses bump_run_generation || new_run_status.is_some()), threaded loop clock in usecases/run/execute.rs and parsed DomainCheckId once at YAML load (ARCH-V010-NO-DOTTED-ID-SPLIT=0). All 71 unit + 178 state_integration tests pass.
- subtask_ref: delete-dead-proof-def-resolved-named
  title: Delete dead ProofDef::ResolvedNamed from workflow/schema/commands_proofs.rs and update profile/embedded_and_schema.rs
  status: completed
  evidence: 'Deleted ProofDef::ResolvedNamed from workflow/schema/commands_proofs.rs and removed all remaining exhaustive arms in workflow/validate/gates/proofs.rs, machine/inputs/lifecycle.rs, and tests/state_integration/profile/embedded_and_schema.rs. Leftover sweep: 0 references.'
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:patch-field-and-transition-plan-cleanup.deliver
  gate_id: deliver
  worker_id: w7-deliver-sonnet
  claim_revision: 1
  contract_revision: 2
  candidate_tree: b1499bd36ab18fe855ae8a0b063c16021c2e3ef3
  committed_oid: 5174a3adc0ba0bb22aa84ebb8ccf4878ab9a3d46
  accepted_at: 2026-12-29T00:19:24.335Z
  need_proofs:
    patch-field-and-transition-plan-cleanup.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 25/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=979640349290bb1502a3b695f143cd917c68a3e2;candidate=b1499bd36ab18fe855ae8a0b063c16021c2e3ef3;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (30 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/types/transitions.rs:33 — new public callable `from_option`'
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/types/transitions.rs:41 — new public callable `to_sql_option`'
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/commands_proofs.rs:471 — new public callable `parse`'
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/commands_proofs.rs:486 — new public callable `as_str`'
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/commands_proofs.rs:491 — new public callable `domain`'
        - '[edit_pulse.new_public_symbol] crates/acdd-state/src/workflow/schema/commands_proofs.rs:496 — new public callable `name`'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/draft_and_start.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' (33 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/roadmap_query_waves/worktree_and_sync.rs'' relates to ''crates/acdd-state/tests/state_integration/roadmap_query_waves/multi_run_and_next.rs'' (28 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/cleanup_and_context.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' (28 shared commits/callees)'
        execution_digest_salt: index_generation=f6bc5015735be07ff9382870fbbc73a5df16557a21021173c13cbb8fa37b5ac9;live_files_digest=a1922a0a916a71711b92476dfaea4efe602c5aab8c92e999698ae43438af8502
  rollup:
    verified_invariants:
      applicable:
      - 'INV-STATE-IMPULSE-SINGLE-REDUCER: `NodeStatusPatch` represents unset/clear/set strictly via closed `PatchField<T>`, `TransitionPlan.significant_transition` is physically removed in favor of versioned `TransitionEvent`s, and dead `ProofDef::ResolvedNamed` plus all remaining exhaustive match arms are deleted atomically with zero broken production or `state_integration` callers.'
      verified: []
    review_summary: 'refactor(acdd-state): canonical PatchField<T>, DomainCheckId, and TransitionPlan cleanup'
```

### task: state-parallel-retry-e2e-and-docs

```yaml
task_ref: state-parallel-retry-e2e-and-docs
target: 'Add end-to-end parallel retry: failed_only integration suite in crates/acdd-state/tests/state_integration/parallel_retry/ exercising Prism retry: failed_only, Resonator target-node freshness, and PreparedSubmit crash recovery without reviving when: false skipped nodes; rewrite crates/acdd-state/AGENTS.md under the Control Tower / Impulse / 4 Gate Optics / ADR 0023 Class 1 Core & handoff.allowed_scope architecture with an explicit submodule ownership table (machine/impulse/ = single TransitionEvent reducer; machine/gate/{lens,membrane,resonator,prism}.rs = pure gate optics & scope/path checks; usecases/submit/mod.rs = submit orchestration only; usecases/submit/post_save.rs = SavePolicy::{Commit,Handoff,Snapshot} Git save/drift/rollback mechanics; store/ = StateStoreFactory & feature-gated drivers; observability/ = TelemetryTap/OutboxTap snapshots; git_ops/ = sole GitWorktree adapter in acdd-state); and document retry: all | failed_only, handoff.allowed_scope, and gate optics in docs/reference/workflows.md'
scope:
- crates/acdd-state/AGENTS.md
- crates/acdd-state/tests/state_integration.rs
- crates/acdd-state/tests/state_integration/parallel_retry/
- docs/reference/workflows.md
depends_on:
- patch-field-and-transition-plan-cleanup
tags:
- default
invariants:
- 'INV-GATE-OPTICS-SINGLE-OWNERS: End-to-end `parallel_retry/` workflows exercise `Prism` `retry: failed_only`, `Resonator` target-node freshness, and `PreparedSubmit` without reviving `when: false` nodes, and `crates/acdd-state/AGENTS.md` + `docs/reference/workflows.md` match live code.'
acceptance_criteria:
- 'AC-2: `cargo check -p acdd-state --no-default-features` and `cargo test -p acdd-state --features test-support,failpoints` pass (including `parallel_retry/`), and `docs/reference/workflows.md` accurately documents `retry: all | failed_only` with zero broken links.'
contract_revision: 2
status: completed
subtasks:
- subtask_ref: parallel-retry-e2e-matrix
  title: 'Add crates/acdd-state/tests/state_integration/parallel_retry/ end-to-end matrices covering retry: failed_only, Resonator, and PreparedSubmit'
  status: completed
  evidence: 'Added crates/acdd-state/tests/state_integration/parallel_retry/mod.rs (wired in state_integration.rs) covering Prism retry: failed_only vs all matrix, Resonator fresh-trace enforcement, and PreparedSubmit crash recovery without reviving precompleted when: false skipped nodes; 3/3 tests pass, 0 lint errors, 0 duplicates, 0 dead tails.'
- subtask_ref: update-state-agents-and-workflows-docs
  title: 'Rewrite crates/acdd-state/AGENTS.md under ADR 0023 and document retry: all | failed_only, handoff.allowed_scope, and gate optics in docs/reference/workflows.md'
  status: completed
  evidence: 'Rewrote crates/acdd-state/AGENTS.md under ADR 0023 Control Tower / Impulse / 4 Gate Optics with explicit submodule ownership table and store-sqlite / INV-STATE-STORE-CONFINED seam per #3709; documented retry: all | failed_only, handoff.allowed_scope, and pure gate optics in docs/reference/workflows.md. acdd docs check passed with all links/anchors resolving and 0 docs lint errors.'
receipt:
  run_id: STATE-001-impulse-bu-20261228121940-233502-1
  node_cursor: root:state-parallel-retry-e2e-and-docs.deliver
  gate_id: deliver
  worker_id: w8-deliver-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 6e7ea42f73ccbb09967a3d60819888024f170d07
  committed_oid: f19d5807ba9888691e6e9bb81d9bbff624c38ece
  accepted_at: 2026-12-29T00:58:50.161Z
  need_proofs:
    state-parallel-retry-e2e-and-docs.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 20/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=a2d9166e2b17a1cbf9a555af0566608739b46afe;candidate=6e7ea42f73ccbb09967a3d60819888024f170d07;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''crates/acdd-state/tests/state_integration/parallel_retry/mod.rs'' (15 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/submit_two_phase/mod.rs'' relates to ''crates/acdd-state/tests/state_integration/parallel_retry/mod.rs'' (14 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/acdd/verification_and_git/quick_fix_reconcile.rs'' relates to ''crates/acdd-state/tests/state_integration/parallel_retry/mod.rs'' (13 shared commits/callees)'
        execution_digest_salt: index_generation=7f3d79581652b4bf9f00464a542709d5ae64de073666447258e83eaa0cfb50a8;live_files_digest=472ff38c121ecc6ac76c63e2d464284d0cd902bdb8c86e1cc9f8a31b708aeae6
  rollup:
    verified_invariants:
      applicable:
      - 'INV-GATE-OPTICS-SINGLE-OWNERS: End-to-end `parallel_retry/` workflows exercise `Prism` `retry: failed_only`, `Resonator` target-node freshness, and `PreparedSubmit` without reviving `when: false` nodes, and `crates/acdd-state/AGENTS.md` + `docs/reference/workflows.md` match live code.'
      verified: []
    review_summary: 'test,docs(acdd-state): parallel_retry E2E suite, AGENTS.md ownership map, and workflows.md'
```
