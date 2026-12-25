---
id: PF-010-worktree-linked-workspace-primary-anchor
title: Worktree primary-anchored linked paths and lock-free idle linked-repo cleanup
spec: contract
status: completed
depends_on:
- PF-007-worktree-delta-overlays-build-diet-and-throughput
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/config/
- crates/acdd-core/src/git/mod.rs
- crates/acdd-core/src/platform/lock.rs
- crates/acdd-state/src/git_ops/ref_cleanup.rs
- crates/acdd-state/src/usecases/submit/post_save.rs
- crates/acdd-state/src/usecases/commands/task_ops.rs
- crates/acdd-state/tests/state_integration/
- tests/core.rs
- tests/core/
- tests/incremental/
- docs/reference/
- docs/architecture/
- docs/runbooks/
- skills/acdd/references/
- website/
- ROADMAP.md
- docs/milestones/PF-010-worktree-linked-workspace-primary-anchor.md
invariants:
- 'INV-LINKED-PATH-PRIMARY-ANCHOR: In a linked Git worktree, every relative `linked_workspaces[].path` resolves against the primary worktree root, so the resolved linked workspace set equals the set that the primary checkout resolves from the same `acdd.yaml`. The primary checkout, a directory outside Git, and absolute paths resolve exactly as before this milestone.'
- 'INV-LINKED-PATH-CONFINEMENT-FAIL-CLOSED: Linked workspace path validation keeps every existing rejection (empty path, missing target, non-directory target, symlink component, symlink target, symlink escape) with error code `ACDD_WORKFLOW_SCHEMA_INVALID`. The anchor change adds no accepted path that the primary checkout rejects.'
- 'INV-OVERLAY-POLICY-DRIFT-FAIL-CLOSED: The overlay update keeps the `OVERLAY_POLICY_DRIFT` rejection for a real difference between the worktree and the primary index (changed adapter digest, changed linked workspace set, changed dependency manifest digest). This milestone removes only the false difference that worktree-relative path resolution creates.'
- 'INV-LINKED-PATH-SINGLE-OWNER: `crates/acdd-core/src/config/linked.rs` stays the one owner of linked workspace path resolution, and `primary_worktree_root` in `crates/acdd-core/src/git/mod.rs` stays the one owner of primary root discovery (`INV-SINGLE-OWNER`, `INV-GIT-SINGLE-OWNER`). No consumer re-derives a linked workspace path.'
- 'INV-LINKED-CLEANUP-IDLE-SKIP: Cross-repo ref cleanup (`crates/acdd-state/src/git_ops/ref_cleanup.rs`) inspects each secondary linked repository lock-free (`git for-each-ref --count=1`) for matching run/snapshot refs before acquiring its `repo.lock`; secondary repositories with zero matching refs are never locked (unless targeted by an active snapshot write). When a secondary repository does hold matching refs or is a snapshot target, lock acquisition uses bounded retry (`acquire_exclusive_bounded`) and returns `BackendConflict` on timeout without AB-BA deadlock.'
acceptance_criteria:
- 'AC-1: GIVEN a Git repository whose `acdd.yaml` declares a linked workspace with a relative path that leaves the checkout (for example `../sibling`) and a linked worktree of that repository under `.worktrees/<name>`, WHEN the adapter loads from the worktree root, THEN the resolved linked workspace list equals the list that loads from the primary root, and the load reports zero linked workspace errors. Proof: config seam test with a real Git worktree fixture.'
- 'AC-2: GIVEN the primary checkout, a directory outside Git, and an absolute `path`, WHEN the adapter loads, THEN the resolved paths and the diagnostics equal the pre-milestone results. Proof: table-driven config seam test.'
- 'AC-3: GIVEN a linked worktree and a relative `path` that is missing, is not a directory, has a symlink component, or leaves the anchor root through a symlink, WHEN the adapter loads, THEN the entry is rejected with `ACDD_WORKFLOW_SCHEMA_INVALID` and the same message text that the primary checkout returns for that fault, and the raw configured path stays in the message. Proof: table-driven config seam test (Unix cases for symlinks).'
- 'AC-4: GIVEN the AC-1 fixture, WHEN workspace validation runs on the worktree root, THEN it returns no `invalid linked_workspaces in acdd.yaml` diagnostic; GIVEN the linked target is removed, THEN validation on the worktree and on the primary both fail with `ACDD_WORKFLOW_SCHEMA_INVALID`. Proof: state validation seam test.'
- 'AC-5: GIVEN the AC-1 fixture with a built primary index and one modified file in the worktree, WHEN the worktree delta runs, THEN it writes an overlay under `<primary>/.acdd/overlays/`, returns no `OVERLAY_POLICY_DRIFT`, and a symbol from the sibling linked workspace is readable through the composed overlay reader. Proof: index pipeline seam test with real Git and a sibling directory.'
- 'AC-6: GIVEN the AC-5 fixture, WHEN the `acdd.yaml` in the worktree adds, removes, or repoints a linked workspace relative to the primary index, THEN the worktree delta still fails with `OVERLAY_POLICY_DRIFT`. Proof: negative case in the same pipeline seam test.'
- 'AC-7: GIVEN a primary repository with a linked sibling repository whose `repo.lock` is held by another session and that holds zero `refs/acdd/*` refs for the current run, WHEN `submit` (task delivery / handoff), `clear`, or `snapshot clear` runs, THEN cleanup skips locking the sibling repository and completes immediately without `BackendConflict`; GIVEN the sibling repository DOES hold a matching ref for the current run and its `repo.lock` is released briefly (within the bounded wait), THEN bounded retry acquires the lock and deletes the ref; GIVEN the lock stays held past the timeout while a matching ref exists, THEN cleanup returns `BackendConflict` and existing deferred-cleanup recovery (`cleanup_pending`) stays intact. Proof: `acdd-state` integration tests in `snapshots_and_queries.rs`.'
- 'AC-8: GIVEN the delivered behavior, WHEN a reader opens the configuration reference, the worktree sections of the task reference, the indexing architecture page, and the onboarding and adapter skill references, THEN each page states the anchor rule and linked-repo cleanup behavior or links to its one owner page, and `acdd docs check`, `acdd validate`, and `./website/build.sh --check` pass. Proof: documentation gates.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-25T07:32:49.427Z
  target_base: dev
  target_base_commit: d517096d1394de6dc972bfc7bd3cf2e538514a2d
  task_receipts:
    anchor-relative-linked-paths-to-primary-root:
      run_id: PF-010-worktree-link-20261225022940-3271207-1
      node_cursor: root:anchor-relative-linked-paths-to-primary-root.deliver
      gate_id: deliver
      worker_id: pf010-t1-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 57bb317cbc80619b307b1cf9106401b2dd7ed32a
      committed_oid: 24bf476de0241f1ba6997e2fdd63b715ae16af24
      accepted_at: 2026-12-25T04:01:13.612Z
      need_proofs:
        anchor-relative-linked-paths-to-primary-root.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''tests/acdd/allow_baseline_and_seam_deferral.rs'' relates to ''tests/core/config_adapters.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/config_adapters.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/schema.rs'' relates to ''tests/core/config_adapters.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=7fe35259497090bd453fdd56424080c8bdc930527b2e99ba2df5eb762f60a4cf;live_files_digest=4d98922c9dc575fefc10b15ad447a6c860cdec58df1ee89ed03906dabd40b1e7
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LINKED-PATH-PRIMARY-ANCHOR: Worktree and primary loads of the same `acdd.yaml` return equal linked workspace lists.'
          - 'INV-LINKED-PATH-CONFINEMENT-FAIL-CLOSED: No rejection is removed and no error code or message text changes.'
          - 'INV-LINKED-PATH-SINGLE-OWNER: The anchor root comes from `primary_worktree_root`; no second Git or path-normalization helper is added.'
          verified: []
        review_summary: 'fix(config): anchor relative linked_workspaces paths to primary worktree root'
    document-worktree-linked-workspace-resolution:
      run_id: PF-010-worktree-link-20261225022940-3271207-1
      node_cursor: root:document-worktree-linked-workspace-resolution.deliver
      gate_id: deliver
      worker_id: pf010-t4-deliver-2
      claim_revision: 2
      contract_revision: 1
      candidate_tree: 835234c6c84a5cb8ef31b2c20be7bd8c8e7ad597
      committed_oid: 4060ce5a5be691136bbe4298895f02062599f328
      accepted_at: 2026-12-25T07:00:49.917Z
      need_proofs:
        document-worktree-linked-workspace-resolution.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''docs/reference/tasks.md'' relates to ''docs/runbooks/limits-and-freshness.md'' (2 shared commits/callees)'
            execution_digest_salt: index_generation=1133be98b028c965867004c48c0a938287de2390735cf15f38b7b88963f2528b;live_files_digest=da28a5d820e58d53740c85f91e9fa3e6f5682eae2b2ceeb14157f23198b9ce40
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LINKED-PATH-SINGLE-OWNER: The configuration reference owns the anchor rule; other pages link to it and do not restate it in different words.'
          verified: []
        review_summary: 'docs(runbooks): place cross-repo cleanup lock guidance under index freshness'
    skip-idle-linked-repo-cleanup-locks:
      run_id: PF-010-worktree-link-20261225022940-3271207-1
      node_cursor: root:skip-idle-linked-repo-cleanup-locks.deliver
      gate_id: deliver
      worker_id: pf010-t3-deliver-2
      claim_revision: 2
      contract_revision: 2
      candidate_tree: 2be93e242b9a0067aeab7e2016c3e10e1f4d7b3d
      committed_oid: d74da9e9c9ecb04d4e1a73ece7564e3772b76db0
      accepted_at: 2026-12-25T06:03:17.079Z
      need_proofs:
        skip-idle-linked-repo-cleanup-locks.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/draft_and_start.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/snapshots_and_queries.rs'' (34 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/roadmap_query_waves/multi_run_and_next.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/snapshots_and_queries.rs'' (26 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/snapshots_and_queries.rs'' (26 shared commits/callees)'
            execution_digest_salt: index_generation=1076cec35979ca4e295df287610cdef5cd9f96f47a9ef17eda26c57c482b5039;live_files_digest=69158c2a5128e05a47ad96eae3f4332890ddc31ba583039218b1f90b8fba7431
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LINKED-CLEANUP-IDLE-SKIP: Secondary linked repositories with zero matching `refs/acdd/*` refs are never locked during cleanup; secondary repositories that do require locking use bounded retry (`acquire_exclusive_bounded`) and fail closed with `BackendConflict` on timeout.'
          verified: []
        review_summary: 'refactor(lock): remove unused try_acquire_exclusive and migrate test callers'
    worktree-linked-workspace-overlay-parity:
      run_id: PF-010-worktree-link-20261225022940-3271207-1
      node_cursor: root:worktree-linked-workspace-overlay-parity.deliver
      gate_id: deliver
      worker_id: pf010-t2-deliver-1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 8a6c0e7226c317a05783b74300ce2e7a7e3aa941
      committed_oid: 50d7b8871efd1626882aa46a2fea058bb94e3847
      accepted_at: 2026-12-25T04:42:31.453Z
      need_proofs:
        worktree-linked-workspace-overlay-parity.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/draft_and_start.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' (37 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/roadmap_query_waves/multi_run_and_next.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' (32 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/cleanup_and_context.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' (29 shared commits/callees)'
            execution_digest_salt: index_generation=95087b879ee2c9288a59c6812668783894784385bcd1a83b550b777eb5da2dac;live_files_digest=817cd427dbd3a20c1800658ae745affcc8172c85110d7ef058036f412e51b282
      rollup:
        verified_invariants:
          applicable:
          - 'INV-LINKED-PATH-PRIMARY-ANCHOR: The overlay update sees an equal linked workspace set and an equal dependency manifest digest for an unchanged configuration.'
          - 'INV-OVERLAY-POLICY-DRIFT-FAIL-CLOSED: A changed linked workspace set in the worktree still fails with `OVERLAY_POLICY_DRIFT`.'
          verified: []
        review_summary: 'test(overlay): prove linked worktree overlay parity, validation, and policy drift'
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LINKED-PATH-PRIMARY-ANCHOR: Worktree and primary loads of the same `acdd.yaml` return equal linked workspace lists.'
      - 'INV-LINKED-PATH-CONFINEMENT-FAIL-CLOSED: No rejection is removed and no error code or message text changes.'
      - 'INV-LINKED-PATH-SINGLE-OWNER: The anchor root comes from `primary_worktree_root`; no second Git or path-normalization helper is added.'
      - 'INV-LINKED-PATH-PRIMARY-ANCHOR: The overlay update sees an equal linked workspace set and an equal dependency manifest digest for an unchanged configuration.'
      - 'INV-OVERLAY-POLICY-DRIFT-FAIL-CLOSED: A changed linked workspace set in the worktree still fails with `OVERLAY_POLICY_DRIFT`.'
      - 'INV-LINKED-CLEANUP-IDLE-SKIP: Secondary linked repositories with zero matching `refs/acdd/*` refs are never locked during cleanup; secondary repositories that do require locking use bounded retry (`acquire_exclusive_bounded`) and fail closed with `BackendConflict` on timeout.'
      - 'INV-LINKED-PATH-SINGLE-OWNER: The configuration reference owns the anchor rule; other pages link to it and do not restate it in different words.'
      verified: []
    decisions:
    - |-
      PF-010 Architectural Decision (Blueprint Synthesis):
      1. Primary-Anchored Linked Paths (acdd-core leaf, INV-CORE-LEAF, INV-SINGLE-OWNER, ADR 0002):
         - crates/acdd-core/src/config/linked.rs resolves every relative linked_workspaces[].path against primary_worktree_root(&canonical_root) with no existence heuristic, preserving a single root parameter for both resolution and symlink confinement.
         - Hoist primary_worktree_root lookup outside the config-entry loop (only when an enabled entry has a non-empty relative path) to guarantee zero Git subprocesses when unused and stay statically clean under perf.no_io_in_loop (INV-NO-IO-IN-LOOP-ZERO-WARNINGS).
         - Guard against bare common_dir fallback (path lacking a working checkout .git entry) and damaged .git pointers by falling back to canonical_root. Keep all WorkflowSchemaInvalid codes, message texts, and raw path reporting unchanged.
         - Verified no double-mapping in acdd-spec/src/deps.rs, acdd-state/src/usecases/deps/, acdd-index scanner/overlay/source, or host bridges. No ADR text edits (ADR 0009 unchanged; anchor rule owned solely by docs/reference/configuration.md).
      2. Lock-Free Idle Linked-Repo Cleanup & Bounded Retry (acdd-state, INV-STATE-NO-INDEX, INV-SINGLE-OWNER, INV-GIT-SINGLE-OWNER):
         - crates/acdd-state/src/git_ops/ref_cleanup.rs remains sole cross-repo ref cleanup owner. lock_cleanup_repos accepts the cleanup ref prefixes and an optional active snapshot target layout (for should_snapshot in post_save.rs).
         - Primary repo (matching locked.git_common_dir) stays in the locked set without extra pre-check; non-Git siblings stay skipped; secondary Git repos run a lock-free read-only prefix existence check first (empty prefix list forbidden; Git errors fail closed as ExternalGitDrift) and skip repo.lock when empty unless they are the active snapshot write target.
         - Secondary repos that require locking use acdd_core::platform::lock::acquire_exclusive_bounded (mirroring generation_lock), mapping timeout/lock failures to ErrorCode::BackendConflict to avoid AB-BA deadlock while preserving cleanup_pending deferred recovery.
         - All 3 lock_cleanup_repos and 3 try_lock_secondary_repo call sites sit inside task scope (ref_cleanup.rs, post_save.rs, task_ops.rs); cleanup_run_refs preserves its signature.
      3. Disjoint 2-Wave DAG:
         - Wave 0 (parallel, disjoint crates): anchor-relative-linked-paths-to-primary-root (acdd-core + config tests + configuration.md), skip-idle-linked-repo-cleanup-locks (acdd-state + snapshots_and_queries.rs).
         - Wave 1 (parallel, disjoint test vs docs scopes): worktree-linked-workspace-overlay-parity (tests/core.rs, tests/incremental/, state_integration/validate.rs), document-worktree-linked-workspace-resolution (tasks.md, indexing.md, limits-and-freshness.md, skill references, website/).
    - 'Authority decision closing #3139/#3140/#3146/#3147: Live Git probe confirmed git init --separate-git-dir <ext.git> <primary> stores zero back-pointer to <primary> in <ext.git>/config (core.worktree is unset) and git worktree list --porcelain from a linked worktree prints ''worktree <ext.git>''. Recovering <primary> from a linked worktree of a --separate-git-dir repo is physically impossible in Git metadata. Therefore --separate-git-dir linked worktrees fall under PF-010''s existing ''Primary root cannot be resolved -> fall back to the checkout root'' contract (while --separate-git-dir primary checkouts resolve against themselves). Amending PF-010 edge-case text explicitly to list --separate-git-dir alongside bare common directories and damaged .git pointers.'
    - '{"approved_max_net_loc": 25, "reason": "Docs-only task: +18 net Markdown lines across 5 scoped documentation files; zero source code changes"}'
    deferred_findings:
    - 'Non-blocking, owner: PF-010 architect. Bare repository stored as proj/.git with worktree proj/wt: primary_worktree_root returns proj, so ../sibling anchors to <parent of proj>/sibling instead of proj/sibling. This follows the current primary_worktree_root contract and the state_db precedent, and the spec does not name this layout. Decide whether to keep and document it.'
    - 'Non-blocking, owner: PF-010 architect. Linked worktree of a --separate-git-dir primary: primary .git is a pointer file, so the prescribed .git-is-dir guard falls back to the checkout root. Live check: primary validate loads ../sibling; nested .worktrees/wt fails ''does not exist''. Distinguishing that primary from a linked worktree needs gitdir-pointer inspection, which the round-1 remediation forbade as a second Git helper. Spec problem statement and edge cases cover normal .git-directory primaries and bare common-dir fallback, not this layout. Decide whether a later owner change to primary_worktree_root should admit it.'
    - 'Non-blocking: crates/acdd-state/src/git_ops/ref_cleanup.rs derives the runs/snapshots/keep prefix list twice (cleanup_refs for the lock probe, cleanup_locked_refs None branch for deletion). Only cleanup_refs can reach the None branch. If one list gains a ref kind and the other does not, idle-skip could leave refs behind. Suggested: pass the already computed prefixes into cleanup_locked_refs and remove the None branch. No current behavior defect; both lists are identical.'
    - 'Non-blocking, test helper reuse. (1) crates/acdd-state/tests/state_integration/validate.rs validate_workspace_worktree_primary_anchored_linked_workspace defines a local git closure that repeats state_integration/common.rs:git_ok; call git_ok and pass or configure the Git identity instead. (2) tests/incremental/linked_overlay_parity.rs git and query_ids nearly repeat the git and query_set closures in tests/incremental/directory_slice.rs linked_worktree_overlay_parity_tombstones_anchor_and_pruning; move one copy to shared core test support and delete the others (test-suite-rules section 5). Not rejected: acdd duplicates reports 0 on both scopes and the verified behavior is correct.'
    - Non-blocking. (1) docs/architecture/indexing.md links the anchor rule but not cleanup locking. AC-8 read literally asks each listed page for both; the blueprint assigns only the configuration link to this page. (2) The 'Cross-repo cleanup locks' bullet in the OVERLAY_POLICY_DRIFT runbook section is unrelated to that error; a separate bullet outside the subsection is clearer. (3) skills/acdd/SKILL.md:8 already has a relative link that leaves the skill directory.
    - 'Optional, non-blocking (PF-010 docs task): skills/acdd/references/adapters.md:9 and onboarding.md:67 name owner pages as code paths. The canonical repository URL form used in framework-packs.md:8 would give installed readers a clickable link.'
    - 'Non-blocking, from integration_review of 4060ce5a5. (1) Decision #3150 said the PF-010 edge-case text would name linked worktrees of --separate-git-dir repositories; the spec text does not, although docs/reference/configuration.md states the fallback. (2) tests/core/storage_batches/catalog_semantics.rs exclusive-lock contention now asserts is_err() and accepts any error; tests/core/file_locks.rs still asserts TimedOut exactly. (3) macOS verification is outstanding: run_tests rev 3 used SKIP_MACOS_SSH=1 because the SSH host was unreachable. (4) acdd lint --base dev did not complete in this review: SQLite interrupt on the installed binary, incompatible index semantics on the worktree debug binary.'
    review_summary: 'chore(PF-010): handoff worktree primary-anchored linked paths and lock-free idle linked-repo cleanup'
  metrics_summary:
    decisions_count: 3
    deferred_findings_count: 7
    failed_traces: 2
    passed_traces: 24
    task_receipts_count: 4
    tasks_cancelled: 0
    tasks_completed: 4
    tasks_total: 4
    total_claims: 52
    total_review_cycles: 0
    total_traces: 30
---

# PF-010: Worktree primary-anchored linked paths and lock-free idle linked-repo cleanup

Two operational defects affect every repository that links sibling workspaces in `acdd.yaml`:

1. **Worktree-relative linked workspace paths**: `PF-007` anchors worktree indexes to the primary checkout as delta overlays, but linked workspace path resolution still resolves relative `linked_workspaces[].path` against the worktree checkout root. For a worktree at `<repo>/.worktrees/<run>`, `../sibling` points at `<repo>/.worktrees/sibling`, which does not exist, making managed task worktrees unusable (`ACDD_WORKFLOW_SCHEMA_INVALID` / `OVERLAY_POLICY_DRIFT`).
2. **Unconditional secondary-repo locking during ref cleanup**: During `submit` (`post_save.rs:325`), `clear` (`ref_cleanup.rs:48`), and `snapshot clear` (`task_ops.rs:172`), `lock_cleanup_repos` unconditionally calls non-blocking `try_acquire_exclusive` on every configured linked repository's `repo.lock` before checking whether that repository holds any `refs/acdd/*` refs for the run. Whenever another ACDD session holds a sibling repository's lock, submission fails immediately with `BackendConflict` trying to delete refs that do not exist.

## Problem statement

Observed in two consumer repositories with `acdd -C .worktrees/<run> <command>`:

- `acdd validate` fails: `invalid linked_workspaces in acdd.yaml: linked workspace '<name>' path '../<name>' does not exist`.
- `acdd build` and `acdd lint` print `linked workspace ... does not exist; skipping` and index without the linked workspaces.
- The overlay update fails: `OVERLAY_POLICY_DRIFT: linked worktree adapter or dependency manifest digest differs from primary index; rebuild primary index before updating overlay`. The suggested recovery cannot help, because the primary index is correct.
- The `lint.lint` gate check cannot pass in a managed task worktree.

## Audit of live source

These facts were verified against source before drafting. Line numbers refer to `dev` at authoring time.

| Question | Finding | Location |
|---|---|---|
| Where does the resolution root come from? | The adapter loader canonicalizes the checkout root that the command runs in and passes it to linked workspace resolution. No primary-root lookup happens. | `crates/acdd-core/src/config/loader.rs:332`, `:430-432` |
| Which branch handles `../sibling`? | A path with a `..` component is not a safe relative path. It takes the external branch: join to the root, normalize, reject symlinked ancestors. | `crates/acdd-core/src/config/linked.rs:31-35`, `:108-133`; `crates/acdd-core/src/fs/workspace_paths.rs:14-22` |
| What does the symlink-escape rule cover? | Only safe relative paths (no `..`): each component must not be a symlink, and the canonical target must stay under the root. External and absolute paths get the ancestor-symlink check only. | `crates/acdd-core/src/config/linked.rs:46-56`, `:60-106` |
| Does the adapter digest include linked workspace paths? | No. The digest payload holds identity, module toggles, and spec paths. | `crates/acdd-core/src/config/loader.rs:410-422` |
| What does the drift check compare? | The adapter digest, the resolved linked workspace list by value (canonical absolute `path`, canonical `roots`, ignores, `lint`), and the dependency manifest digest. A dropped or differently rooted linked workspace changes the second and third inputs. | `crates/acdd-index/src/pipeline/delta.rs:353`, `:365-368`, `:409-413`; `crates/acdd-index/src/scanner/discovery.rs:174-177`, `:250-256` |
| Which adapter is the comparison base? | The adapter stored with the primary index, opened from the primary root. | `crates/acdd-index/src/pipeline/delta.rs:343` |
| How do the diagnostics differ by command? | Index and query commands log each error and skip the entry. Validation turns the same errors into `ACDD_WORKFLOW_SCHEMA_INVALID`. | `crates/acdd-core/src/config/loader.rs:149-152`, `:179-182`; `crates/acdd-spec/src/validate.rs:104-117` |
| Is primary-root discovery cheap? | A primary checkout returns after one metadata call. A linked worktree reads the `.git` pointer file and `commondir`. A Git subprocess runs only as a fallback. | `crates/acdd-core/src/git/mod.rs:207-244` |
| Is there a sibling pattern? | Spec `repositories:` paths already fall back to the primary root in a linked worktree, with an existence heuristic. | `crates/acdd-spec/src/discovery/repos.rs:43-61` |
| Which tests exist? | Config validation matrix and root confinement; linked workspace indexing; overlay parity in a real linked worktree without a linked workspace. No test combines a linked worktree with a relative linked workspace, and no test asserts `OVERLAY_POLICY_DRIFT`. | `tests/core/config_adapters.rs:176`, `:526`, `:557`; `tests/query_context/linked_workspaces.rs:210-622`; `tests/incremental/directory_slice.rs:646` |

One consequence of the drift check: a tracked linked workspace inside the checkout (safe relative path) also fails today in a worktree, because `<worktree>/<path>` and `<primary>/<path>` are different canonical paths.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0001](../../adr/0001-crate-dag-and-layer-boundaries.md) | `INV-CORE-LEAF` for path resolution (`acdd-core`); `INV-STATE-NO-INDEX` for ref cleanup (`acdd-state` calling `acdd_core::platform::lock::acquire_exclusive_bounded`). No new crate dependency. |
| [ADR 0002](../../adr/0002-workspace-confinement-and-path-policy.md) | Path confinement and symlink rejection stay fail-closed. The anchor root replaces the checkout root as the confinement root for relative linked paths; no check is removed. |
| [ADR 0009](../../adr/0009-incremental-delta-and-transitive-relinking.md), section 3 | Overlays stay anchored to the primary index and `base_tree_oid`. `PRIMARY_INDEX_MISSING`, `OVERLAY_STALE_ANCHOR`, and `OVERLAY_POLICY_DRIFT` keep their conditions. `INV-OVERLAY-TRANSITIVE-PARITY` is unchanged. |
| [Modularity](../../architecture/modularity.md#single-owner-and-modularity-invariants) | `INV-SINGLE-OWNER`, `INV-GIT-SINGLE-OWNER`: one resolver, one primary-root owner. |

This milestone changes no ADR text. If the owner wants the anchor rule recorded in ADR 0009, that amendment needs owner approval and is outside task scope.

## Design decision

Chosen: in a linked Git worktree, every relative `linked_workspaces[].path` resolves against the primary worktree root. The rule has no existence heuristic.

Rejected: resolve against the worktree first and fall back to the primary root when the target is missing (the pattern of `resolve_spec_repositories`). A directory that happens to exist at the worktree-relative location would then change the resolved path, and the overlay drift check compares paths by value. The result would depend on unrelated filesystem state.

Rejected: anchor only paths with `..` and keep safe relative paths on the worktree root. A safe relative linked workspace would keep a path that differs from the primary index, so the overlay would still fail.

Consequence to document: for a linked workspace inside the checkout, a worktree reads the copy in the primary checkout. Linked workspaces are read-only inputs of the index; the overlay records only files of the worktree itself.

## Non-goals

- Python or `uv` path sources (`[tool.uv.sources]`), Cargo `path` dependencies, and other package-manager paths in a worktree. Those belong to the consumer repository and its build tools.
- `roots`, `docs`, `specs`, `lint_dirs`, and `state_db` resolution. They keep their current roots.
- Spec `repositories:` resolution in `crates/acdd-spec/src/discovery/repos.rs`.
- Changes to overlay storage, overlay composition, or the drift comparison inputs.
- New configuration keys, CLI flags, MCP fields, or error codes.

## Consumer census

The resolved type and field set of a linked workspace do not change. Only the value of `path` and `roots` changes, and only in a linked worktree.

| Consumer | Effect |
|---|---|
| Adapter loading (`crates/acdd-core/src/config/loader.rs`, all load modes) | Changed: passes the anchor root to the resolver. |
| Scanner walk and manifest discovery (`crates/acdd-index/src/scanner/`) | Unchanged code. Receives the primary-equal paths, so the manifest digest matches. |
| Cold build and delta admission (`crates/acdd-index/src/pipeline/cold.rs`, `delta.rs`) | Unchanged code. The by-value comparison now matches when the configuration is the same. |
| Workspace validation (`crates/acdd-spec/src/validate.rs`, `crates/acdd-state/src/validate.rs`) | Unchanged code. Fewer false errors in a worktree. |
| Cross-workspace task dependencies (`crates/acdd-state/src/usecases/deps/`, `crates/acdd-spec/src/deps.rs`) | Unchanged code. These already normalize a linked workspace to its primary root; verify no double mapping in review. |
| Lint, reader, MCP admission, presentation URIs (`src/state_bridge/`, `src/mcp/server/`, `src/format/presentation_uris.rs`, `crates/acdd-index/src/reader/`) | Unchanged code. Consume resolved paths. |
| Documentation and skills | Changed in tasks 1 and 3. |

## Tasks in this milestone

### task: anchor-relative-linked-paths-to-primary-root

```yaml
task_ref: anchor-relative-linked-paths-to-primary-root
target: Resolve relative linked_workspaces paths against the primary worktree root when the adapter loads from a linked Git worktree, keep every confinement rejection and all primary, non-Git, and absolute-path results unchanged, prove it with a table-driven config seam matrix on a real Git worktree, and state the rule in the configuration reference
scope:
- crates/acdd-core/src/config/linked.rs
- crates/acdd-core/src/config/loader.rs
- crates/acdd-core/src/git/mod.rs
- tests/core/config_adapters.rs
- docs/reference/configuration.md
tags:
- default
invariants:
- 'INV-LINKED-PATH-PRIMARY-ANCHOR: Worktree and primary loads of the same `acdd.yaml` return equal linked workspace lists.'
- 'INV-LINKED-PATH-CONFINEMENT-FAIL-CLOSED: No rejection is removed and no error code or message text changes.'
- 'INV-LINKED-PATH-SINGLE-OWNER: The anchor root comes from `primary_worktree_root`; no second Git or path-normalization helper is added.'
acceptance_criteria:
- 'AC-1: Worktree load equals primary load for a relative path that leaves the checkout.'
- 'AC-2: Primary checkout, non-Git directory, and absolute path results are unchanged.'
- 'AC-3: Missing, non-directory, symlink-component, and symlink-escape faults keep `ACDD_WORKFLOW_SCHEMA_INVALID` and their message text in a worktree.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: primary-anchor-resolution
  title: Select the primary worktree root as the anchor for relative linked workspace paths in a linked worktree
  status: completed
  evidence: 'Candidate 57bb317c: resolve_linked_workspaces (crates/acdd-core/src/config/linked.rs) derives one anchor_root from primary_worktree_root, falling back to the checkout root; crates/acdd-core/src/git/mod.rs selects only a primary checkout. Accepted by impl_review r4 and arch_review.'
- subtask_ref: anchor-and-confinement-matrix
  title: Add a table-driven config seam matrix over checkout kind, path kind, and fault kind
  status: completed
  evidence: 'Candidate 57bb317c: tests/core/config_adapters.rs::linked_workspace_paths_anchor_to_primary_worktree_and_keep_confinement_matrix covers primary, linked, separate-git-dir, bare, non-Git and damaged checkouts, relative and absolute paths, and the fault rows. Accepted by impl_review r4 and arch_review.'
- subtask_ref: configuration-reference-rule
  title: State the anchor rule and its in-checkout consequence under the `path` key in the configuration reference
  status: completed
  evidence: 'Candidate 57bb317c: docs/reference/configuration.md linked_workspaces path key states the primary-anchor rule, checkout-root fallback, and in-checkout consequence. Accepted by impl_review r4 and arch_review.'
receipt:
  run_id: PF-010-worktree-link-20261225022940-3271207-1
  node_cursor: root:anchor-relative-linked-paths-to-primary-root.deliver
  gate_id: deliver
  worker_id: pf010-t1-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 57bb317cbc80619b307b1cf9106401b2dd7ed32a
  committed_oid: 24bf476de0241f1ba6997e2fdd63b715ae16af24
  accepted_at: 2026-12-25T04:01:13.612Z
  need_proofs:
    anchor-relative-linked-paths-to-primary-root.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''tests/acdd/allow_baseline_and_seam_deferral.rs'' relates to ''tests/core/config_adapters.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/incremental/directory_slice.rs'' relates to ''tests/core/config_adapters.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/schema.rs'' relates to ''tests/core/config_adapters.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=7fe35259497090bd453fdd56424080c8bdc930527b2e99ba2df5eb762f60a4cf;live_files_digest=4d98922c9dc575fefc10b15ad447a6c860cdec58df1ee89ed03906dabd40b1e7
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LINKED-PATH-PRIMARY-ANCHOR: Worktree and primary loads of the same `acdd.yaml` return equal linked workspace lists.'
      - 'INV-LINKED-PATH-CONFINEMENT-FAIL-CLOSED: No rejection is removed and no error code or message text changes.'
      - 'INV-LINKED-PATH-SINGLE-OWNER: The anchor root comes from `primary_worktree_root`; no second Git or path-normalization helper is added.'
      verified: []
    review_summary: 'fix(config): anchor relative linked_workspaces paths to primary worktree root'
```

- **Wave**: `0` | **Budget**: `~60` net production LOC. Escalate on `acdd_blackboard` before exceeding `~100`.
- **Owner and seams**: `crates/acdd-core/src/config/linked.rs` owns resolution. Incoming seam: the adapter loader. Outgoing seam: [`primary_worktree_root`](../../../crates/acdd-core/src/git/mod.rs). The resolver keeps one root parameter for anchor and confinement; do not add a second root that only some branches use.
- **Reference pattern**: the default `state_db` already resolves to `<primary>/.acdd/state.sqlite` in a linked worktree. Follow its fallback: when no primary root resolves, use the checkout root. Deviation from `resolve_spec_repositories`: no existence heuristic (see the design decision).
- **Operational bound**: adapter loading is a hot path. A configuration with no enabled relative linked workspace must not start a Git subprocess. A primary checkout must keep its current cost.
- **Negative boundaries**: do not change `roots`, `docs`, `specs`, or `state_db` resolution. Do not relax the drift check in `crates/acdd-index/src/pipeline/delta.rs`. Do not add a configuration key. Do not edit `.acdd/lint/**` or `Cargo.toml`.
- **Verification seam**: `load_adapter_report` and `load_adapter` in the `core` test binary (`tests/core/config_adapters.rs`). Use real Git only for the worktree fixture. Mutation to catch: resolving against the checkout root in a worktree; skipping the escape check for the anchor root.

Edge cases (`condition -> outcome`):

- Primary checkout -> same paths and diagnostics as before.
- Directory outside Git -> anchor is the directory itself; same results as before.
- Linked worktree under `<repo>/.worktrees/<name>` and `../sibling` -> `<parent of repo>/sibling`.
- Linked worktree outside the repository directory -> the same primary-relative target.
- A directory exists at the worktree-relative location -> ignored; the primary-relative target wins.
- Absolute path -> unchanged in every checkout kind.
- Safe relative path inside the checkout -> the directory in the primary checkout; equal to the primary load.
- Target missing under the primary root -> `does not exist` with the raw configured path.
- Target is a file -> `is not a directory`.
- Safe relative path with a symlink component, or a canonical target outside the anchor root -> rejected with the current messages.
- Path with `..` and a symlinked ancestor -> `traverses a symlink`.
- Primary root cannot be resolved (damaged `.git` pointer, bare common directory where `primary_worktree_root` falls back to `common_dir`) -> fall back to the checkout root; the load does not fail for this reason alone.
- `enabled: false`, empty name, duplicate name -> unchanged handling, no anchor lookup needed.
- Explicit adapter path -> same anchor rule as the default `acdd.yaml`.

### task: worktree-linked-workspace-overlay-parity

```yaml
task_ref: worktree-linked-workspace-overlay-parity
target: Prove in a real linked Git worktree with a sibling linked workspace that workspace validation passes, the worktree delta composes an overlay without OVERLAY_POLICY_DRIFT, linked symbols stay readable through the overlay, and a real linked workspace difference still fails closed
scope:
- tests/core.rs
- tests/incremental/
- crates/acdd-state/tests/state_integration/validate.rs
extended_scope:
- path: crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs
  reason: 'Update pre-PF-010 LINKED_ACDD_YAML fixture (path: .) in lifecycle_and_verify.rs to align with INV-LINKED-PATH-PRIMARY-ANCHOR (#3163)'
depends_on:
- anchor-relative-linked-paths-to-primary-root
tags:
- default
invariants:
- 'INV-LINKED-PATH-PRIMARY-ANCHOR: The overlay update sees an equal linked workspace set and an equal dependency manifest digest for an unchanged configuration.'
- 'INV-OVERLAY-POLICY-DRIFT-FAIL-CLOSED: A changed linked workspace set in the worktree still fails with `OVERLAY_POLICY_DRIFT`.'
acceptance_criteria:
- 'AC-4: Workspace validation on the worktree returns no linked workspace diagnostic; a removed target fails on worktree and primary with `ACDD_WORKFLOW_SCHEMA_INVALID`.'
- 'AC-5: The worktree delta writes an overlay under the primary root and a sibling linked symbol is readable through the composed reader.'
- 'AC-6: A worktree `acdd.yaml` that adds, removes, or repoints a linked workspace fails with `OVERLAY_POLICY_DRIFT`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: overlay-parity-with-sibling-linked-workspace
  title: Add an overlay seam test with a primary repository, a sibling linked workspace, and a linked worktree
  status: completed
  evidence: Added tests/incremental/linked_overlay_parity.rs (registered in tests/core.rs) with primary repo, sibling ../sibling linked workspace, and linked worktree under primary/.worktrees/wt-linked; verifies PRIMARY_INDEX_MISSING when primary index absent, no overlay when 0 files modified, overlay written under primary/.acdd/overlays/ and [sibling]/src/lib.py:sibling_helper readable through composed CodeMapReader; cargo test --test core --features lang-python linked_overlay_parity passed (0.76s).
- subtask_ref: policy-drift-negative-matrix
  title: Assert OVERLAY_POLICY_DRIFT for added, removed, and repointed linked workspaces
  status: completed
  evidence: Table-driven matrix in linked_worktree_overlay_parity_and_policy_drift_matrix asserts OVERLAY_POLICY_DRIFT and no per-worktree code-map.sqlite when worktree acdd.yaml adds, removes, or repoints a linked workspace, and when sibling directory is removed after primary build.
- subtask_ref: worktree-validation-seam
  title: Assert workspace validation results on the worktree root and on the primary root
  status: completed
  evidence: Added validate_workspace_worktree_primary_anchored_linked_workspace in crates/acdd-state/tests/state_integration/validate.rs asserting both primary and linked worktree validate cleanly with 1 linked workspace and fail with ACDD_WORKFLOW_SCHEMA_INVALID when sibling target is removed; cargo test -p acdd-state --test state_integration validate_workspace_worktree_primary_anchored_linked_workspace passed (0.04s).
receipt:
  run_id: PF-010-worktree-link-20261225022940-3271207-1
  node_cursor: root:worktree-linked-workspace-overlay-parity.deliver
  gate_id: deliver
  worker_id: pf010-t2-deliver-1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 8a6c0e7226c317a05783b74300ce2e7a7e3aa941
  committed_oid: 50d7b8871efd1626882aa46a2fea058bb94e3847
  accepted_at: 2026-12-25T04:42:31.453Z
  need_proofs:
    worktree-linked-workspace-overlay-parity.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/draft_and_start.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' (37 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/roadmap_query_waves/multi_run_and_next.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' (32 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/cleanup_and_context.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' (29 shared commits/callees)'
        execution_digest_salt: index_generation=95087b879ee2c9288a59c6812668783894784385bcd1a83b550b777eb5da2dac;live_files_digest=817cd427dbd3a20c1800658ae745affcc8172c85110d7ef058036f412e51b282
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LINKED-PATH-PRIMARY-ANCHOR: The overlay update sees an equal linked workspace set and an equal dependency manifest digest for an unchanged configuration.'
      - 'INV-OVERLAY-POLICY-DRIFT-FAIL-CLOSED: A changed linked workspace set in the worktree still fails with `OVERLAY_POLICY_DRIFT`.'
      verified: []
    review_summary: 'test(overlay): prove linked worktree overlay parity, validation, and policy drift'
```

- **Wave**: `1` | **Budget**: `0` net production LOC. This task is the first end-to-end consumer proof of task 1 through the index and validation seams.
- **Reference pattern**: `linked_worktree_overlay_parity_tombstones_anchor_and_pruning` in `tests/incremental/directory_slice.rs` (worktree fixture, primary build, delta, composed reader) and the fixtures in `tests/query_context/linked_workspaces.rs`. Register the new module in the existing `incremental` module of the `core` test binary. Do not add a test binary. Do not grow `directory_slice.rs`.
- **Fixture rule**: create the primary repository and the sibling directory as two children of one test workspace root, so the sibling path is `../<name>` from the primary root. Leave zero `/tmp/contextunity-test-*` entries.
- **Production defects**: if the overlay still reports drift after task 1 because another value is derived from the worktree root, post the finding on `acdd_blackboard` and extend scope to the owning file. Do not weaken the assertion.
- **Negative boundaries**: no assertion on wall-clock time; no change to overlay storage or composition code.
- **Mutation to catch**: a worktree that silently drops its linked workspaces and still writes an overlay; a drift check that accepts a changed linked workspace set.

Edge cases (`condition -> outcome`):

- Unchanged configuration, one modified worktree file -> overlay written; `mode` is `overlay`; no drift.
- Unchanged configuration, no modified file -> overlay cleared or absent; no drift.
- Worktree `acdd.yaml` adds, removes, or repoints a linked workspace -> `OVERLAY_POLICY_DRIFT`.
- Sibling linked workspace removed after the primary build -> validation fails on both roots; index commands log and skip on both roots, and the overlay update reports `OVERLAY_POLICY_DRIFT` until the primary index is rebuilt.
- Primary index missing -> `PRIMARY_INDEX_MISSING`, unchanged.
- Primary index rebuilt after the overlay -> `OVERLAY_STALE_ANCHOR`, unchanged (covered by the existing test; do not duplicate).

### task: skip-idle-linked-repo-cleanup-locks

```yaml
task_ref: skip-idle-linked-repo-cleanup-locks
target: Pre-check secondary linked repositories lock-free for matching refs/acdd/* prefixes before acquiring repo.lock during submit, clear, and snapshot clear, use bounded retry (acquire_exclusive_bounded) only when a secondary repository actually holds matching refs or is the active snapshot target, and cover idle-locked, transient-locked, and persistently-locked cases in state_integration
scope:
- crates/acdd-core/src/platform/lock.rs
- crates/acdd-state/src/git_ops/ref_cleanup.rs
- crates/acdd-state/src/usecases/submit/post_save.rs
- crates/acdd-state/src/usecases/commands/task_ops.rs
- crates/acdd-state/tests/state_integration/common.rs
- crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/snapshots_and_queries.rs
- tests/core/file_locks.rs
- tests/core/storage_batches/catalog_semantics.rs
extended_scope:
- path: crates/acdd-core/src/platform/lock.rs
  reason: 'Fix run_tests dead_tails.unused_public_api: remove dead pub fn try_acquire_exclusive in lock.rs and migrate 4 test callers'
- path: crates/acdd-state/tests/state_integration/common.rs
  reason: 'Fix run_tests dead_tails.unused_public_api: remove dead pub fn try_acquire_exclusive in lock.rs and migrate 4 test callers'
- path: tests/core/file_locks.rs
  reason: 'Fix run_tests dead_tails.unused_public_api: remove dead pub fn try_acquire_exclusive in lock.rs and migrate 4 test callers'
- path: tests/core/storage_batches/catalog_semantics.rs
  reason: 'Fix run_tests dead_tails.unused_public_api: remove dead pub fn try_acquire_exclusive in lock.rs and migrate 4 test callers'
tags:
- default
invariants:
- 'INV-LINKED-CLEANUP-IDLE-SKIP: Secondary linked repositories with zero matching `refs/acdd/*` refs are never locked during cleanup; secondary repositories that do require locking use bounded retry (`acquire_exclusive_bounded`) and fail closed with `BackendConflict` on timeout.'
acceptance_criteria:
- 'AC-7: GIVEN a locked sibling linked repository with zero refs for the current run, WHEN `submit`, `clear`, or `snapshot clear` runs, THEN it succeeds immediately without touching the sibling lock; GIVEN a sibling repository WITH matching refs whose lock releases within the bounded timeout, THEN cleanup retries and deletes the ref; GIVEN a sibling repository WITH matching refs whose lock stays held past the timeout, THEN `BackendConflict` and deferred `cleanup_pending` recovery stay intact.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: lock-free-prefix-precheck
  title: Pass cleanup ref prefixes (and optional active snapshot target) into lock_cleanup_repos and skip secondary repos whose read-only git for-each-ref --count=1 is empty
  status: completed
  evidence: Added has_matching_ref_prefix (git for-each-ref --count=1 --format=%(refname) with empty-prefix guard failing closed as ExternalGitDrift) and expanded lock_cleanup_repos(locked, workspaces, prefixes, active_target) across ref_cleanup.rs, post_save.rs (single cleanup_prefix + active_target for should_snapshot), and task_ops.rs.
- subtask_ref: bounded-secondary-lock-retry
  title: Replace immediate try_acquire_exclusive in try_lock_secondary_repo with acdd_core::platform::lock::acquire_exclusive_bounded mapping TimedOut to BackendConflict
  status: completed
  evidence: Replaced try_acquire_exclusive in try_lock_secondary_repo with acdd_core::platform::lock::acquire_exclusive_bounded (500ms timeout / 15ms poll), mapping TimedOut/lock errors to ErrorCode::BackendConflict.
- subtask_ref: linked-lock-contention-tests
  title: Add state_integration tests for idle locked sibling repo (pass), briefly locked sibling with refs (retry pass), and persistently locked sibling with refs (deferred cleanup)
  status: completed
  evidence: Added mutation-resistant seam_snapshot_idle_locked_sibling_skipped_and_transient_lock_retried in snapshots_and_queries.rs covering F2 active should_snapshot target lock-on-write, F1 primary_lock-handshaked transient lock retry (both mutations empirically confirmed to fail), idle-locked sibling skip using foreign_head for other_ref, alongside existing persistent-lock cleanup_pending tests.
receipt:
  run_id: PF-010-worktree-link-20261225022940-3271207-1
  node_cursor: root:skip-idle-linked-repo-cleanup-locks.deliver
  gate_id: deliver
  worker_id: pf010-t3-deliver-2
  claim_revision: 2
  contract_revision: 2
  candidate_tree: 2be93e242b9a0067aeab7e2016c3e10e1f4d7b3d
  committed_oid: d74da9e9c9ecb04d4e1a73ece7564e3772b76db0
  accepted_at: 2026-12-25T06:03:17.079Z
  need_proofs:
    skip-idle-linked-repo-cleanup-locks.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/draft_and_start.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/snapshots_and_queries.rs'' (34 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/roadmap_query_waves/multi_run_and_next.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/snapshots_and_queries.rs'' (26 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/lifecycle_and_verify.rs'' relates to ''crates/acdd-state/tests/state_integration/usecases_queries_lifecycle/snapshots_and_queries.rs'' (26 shared commits/callees)'
        execution_digest_salt: index_generation=1076cec35979ca4e295df287610cdef5cd9f96f47a9ef17eda26c57c482b5039;live_files_digest=69158c2a5128e05a47ad96eae3f4332890ddc31ba583039218b1f90b8fba7431
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LINKED-CLEANUP-IDLE-SKIP: Secondary linked repositories with zero matching `refs/acdd/*` refs are never locked during cleanup; secondary repositories that do require locking use bounded retry (`acquire_exclusive_bounded`) and fail closed with `BackendConflict` on timeout.'
      verified: []
    review_summary: 'refactor(lock): remove unused try_acquire_exclusive and migrate test callers'
```

- **Wave**: `0` | **Budget**: `~55` net production LOC. Disjoint from `anchor-relative-linked-paths-to-primary-root` (`acdd-state` vs `acdd-core`), so both Wave 0 tasks run in parallel.
- **Owner and seams**: `crates/acdd-state/src/git_ops/ref_cleanup.rs` stays the single owner of cross-repo ref cleanup locking (`INV-SINGLE-OWNER`, `INV-GIT-SINGLE-OWNER`). Outgoing lock seam: `acdd_core::platform::lock::acquire_exclusive_bounded`.
- **Edge cases**: active snapshot write targeting a secondary linked worktree (`should_snapshot == true` in `post_save.rs`) -> still locks that target repo even before any ref exists there; primary repo already locked (`locked.git_common_dir == target.git_common_dir`) -> `Ok(None)` unchanged; two repos mutually linking each other -> bounded timeout (e.g. `<= 1s` with `~25ms` poll) prevents AB-BA deadlock and keeps `seam_snapshot_clear_run_defers_locked_ref_cleanup_and_recovers_after_state_loss` fast and deterministic; non-Git sibling directory -> skipped as today.
- **Mutation to catch**: acquiring `repo.lock` on an idle linked repo before `for-each-ref`; blocking indefinitely without timeout (deadlock); skipping the lock when `should_snapshot` is writing a new snapshot to a linked target worktree; breaking `cleanup_pending` when a secondary repo with matching refs remains locked.

### task: document-worktree-linked-workspace-resolution

```yaml
task_ref: document-worktree-linked-workspace-resolution
target: Align the consumer documentation of linked workspaces and worktrees with the primary-anchor rule and lock-free idle linked-repo cleanup behavior, and document OVERLAY_POLICY_DRIFT recovery
scope:
- docs/reference/tasks.md
- docs/architecture/indexing.md
- docs/runbooks/limits-and-freshness.md
- skills/acdd/references/adapters.md
- skills/acdd/references/onboarding.md
- website/
depends_on:
- anchor-relative-linked-paths-to-primary-root
- skip-idle-linked-repo-cleanup-locks
tags:
- default
invariants:
- 'INV-LINKED-PATH-SINGLE-OWNER: The configuration reference owns the anchor rule; other pages link to it and do not restate it in different words.'
acceptance_criteria:
- 'AC-8: Each listed page states or links the anchor rule and linked-repo cleanup locking behavior, the runbook names the causes and recovery of `OVERLAY_POLICY_DRIFT`, and the documentation gates pass.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: worktree-and-linked-repository-sections
  title: Link the anchor rule from the worktree and linked repository sections of the task reference and from the indexing architecture page
  status: completed
  evidence: Linked configuration.md#linked-workspaces-linked_workspaces from docs/reference/tasks.md (linked repository tasks + advisory locks) and docs/architecture/indexing.md; documented lock_cleanup_repos idle-repo lock skip and bounded retry; acdd docs check passed.
- subtask_ref: overlay-policy-drift-runbook
  title: Add causes and recovery of OVERLAY_POLICY_DRIFT to the limits and freshness runbook
  status: completed
  evidence: Added OVERLAY_POLICY_DRIFT section with causes, recovery, linked-repo cleanup locking link, and link to configuration.md#linked-workspaces-linked_workspaces in docs/runbooks/limits-and-freshness.md; verified against crates/acdd-index/src/pipeline/delta.rs.
- subtask_ref: skill-references-and-website-sync
  title: Update the adapter and onboarding skill references and regenerate the website pages
  status: completed
  evidence: Updated skills/acdd/references/adapters.md and onboarding.md linking configuration.md#linked-workspaces-linked_workspaces and noting lock-free idle repo cleanup; ./website/build.sh --check synced 31 docs, built 24 pages (0 orphan), and passed zola check.
receipt:
  run_id: PF-010-worktree-link-20261225022940-3271207-1
  node_cursor: root:document-worktree-linked-workspace-resolution.deliver
  gate_id: deliver
  worker_id: pf010-t4-deliver-2
  claim_revision: 2
  contract_revision: 1
  candidate_tree: 835234c6c84a5cb8ef31b2c20be7bd8c8e7ad597
  committed_oid: 4060ce5a5be691136bbe4298895f02062599f328
  accepted_at: 2026-12-25T07:00:49.917Z
  need_proofs:
    document-worktree-linked-workspace-resolution.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''docs/reference/tasks.md'' relates to ''docs/runbooks/limits-and-freshness.md'' (2 shared commits/callees)'
        execution_digest_salt: index_generation=1133be98b028c965867004c48c0a938287de2390735cf15f38b7b88963f2528b;live_files_digest=da28a5d820e58d53740c85f91e9fa3e6f5682eae2b2ceeb14157f23198b9ce40
  rollup:
    verified_invariants:
      applicable:
      - 'INV-LINKED-PATH-SINGLE-OWNER: The configuration reference owns the anchor rule; other pages link to it and do not restate it in different words.'
      verified: []
    review_summary: 'docs(runbooks): place cross-repo cleanup lock guidance under index freshness'
```

- **Wave**: `1` | **Budget**: `0` net production LOC. Scope is disjoint from task 2.
- **Content rules**: follow `docs/AGENTS.md` and the STE writing guide. State the non-goal for package-manager path sources (`uv`, Cargo) in one sentence on the owner page reference, so that consumers do not expect ACDD to rewrite them.
- **Stale claim to correct**: `skills/acdd/references/adapters.md` says that linked workspace adapters live in sibling repositories; add that a worktree resolves those siblings from the primary checkout.
- **Negative boundaries**: no ADR edit; no edit of archived milestones; no new documentation page.
- **Verification**: `acdd build && acdd validate && acdd docs check && acdd lint --categories arch,docs`, then `./website/build.sh --check`.

## Verification summary

| AC | Task | Seam | Test kind |
|---|---|---|---|
| AC-1, AC-2, AC-3 | `anchor-relative-linked-paths-to-primary-root` | Adapter load report | Table-driven config seam test, real Git worktree fixture |
| AC-4 | `worktree-linked-workspace-overlay-parity` | Workspace validation | State integration test |
| AC-5, AC-6 | `worktree-linked-workspace-overlay-parity` | Worktree delta and composed overlay reader | Index pipeline seam test with real Git |
| AC-7 | `skip-idle-linked-repo-cleanup-locks` | Cross-repo ref cleanup & submit | State integration test with real Git locks |
| AC-8 | `document-worktree-linked-workspace-resolution` | Documentation gates | `acdd docs check`, `acdd validate`, website check |

Error codes and message fragments that must stay unchanged: `ACDD_WORKFLOW_SCHEMA_INVALID`, `invalid linked_workspaces in acdd.yaml`, `does not exist`, `is not a directory`, `must not be a symlink`, `traverses or targets a symlink`, `traverses a symlink`, `escapes workspace root via symlink`, `OVERLAY_POLICY_DRIFT`, `PRIMARY_INDEX_MISSING`, `OVERLAY_STALE_ANCHOR`.

## Resolved decisions

1. **In-checkout linked workspaces**: A linked workspace inside the checkout reads the primary checkout copy from a worktree (read-only index input). Do not add a separate safe-relative rule.
2. **ADR 0009**: Keep the anchor rule in `docs/reference/configuration.md` only. Do not amend `ADR 0009` in this milestone.
3. **`resolve_spec_repositories`**: Keep its current existence heuristic untouched in this milestone; align it separately in a later task if needed.
