use super::*;
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::AcddError;

fn mk_run_wt(tmp: &Path, primary: &Path, branch: &str) -> CreatedWorktree {
    create_managed_worktree(
        &CreateWorktreeReq {
            primary_worktree: primary.to_path_buf(),
            worktree_path: tmp.join("run-wt"),
            branch_name: branch.to_owned(),
            base_ref: "main".to_owned(),
            copy_uncommitted_paths: vec![],
        },
        None,
    )
    .expect("run wt")
}

fn mk_task_wt(
    tmp: &Path,
    primary: &Path,
    dir: &str,
    branch: &str,
    base_ref: &str,
) -> CreatedWorktree {
    create_task_worktree(
        &CreateWorktreeReq {
            primary_worktree: primary.to_path_buf(),
            worktree_path: tmp.join(dir),
            branch_name: branch.to_owned(),
            base_ref: base_ref.to_owned(),
            copy_uncommitted_paths: vec![],
        },
        None,
    )
    .expect("task wt")
}

/// Creates a task worktree, applies `edit` to it, and returns it with its claim/accepted trees.
fn task_with_edit(
    tmp: &Path,
    primary: &Path,
    dir: &str,
    branch: &str,
    base_ref: &str,
    edit: impl FnOnce(&Path),
) -> (CreatedWorktree, TreeOid, TreeOid) {
    let policy = WorkspacePathPolicy::default();
    let task = mk_task_wt(tmp, primary, dir, branch, base_ref);
    let init = current_scope_tree(&task.worktree, None, &policy).expect("init tree");
    edit(&task.worktree);
    let acc = current_scope_tree(&task.worktree, None, &policy).expect("accepted tree");
    (task, init, acc)
}

fn write_lib(worktree: &Path, body: &str) {
    fs::write(worktree.join("src/lib.rs"), body).expect("write lib");
}

fn commit_lib(worktree: &Path, msg: &str) {
    git_ok(worktree, &["add", "src/lib.rs"]);
    git_ok(worktree, &["commit", "-m", msg]);
}

fn try_integrate(
    run: &CreatedWorktree,
    task: &CreatedWorktree,
    branch: &str,
    run_id: &RunId,
    task_ref: &TaskRef,
    tree: &TreeOid,
) -> Result<IntegrateTaskResp, AcddError> {
    integrate_task_branch(&IntegrateTaskReq {
        target_worktree: run.worktree.clone(),
        source_worktree: Some(task.worktree.clone()),
        source_branch: branch.to_owned(),
        run_id: run_id.clone(),
        task_ref: task_ref.clone(),
        accepted_tree: tree.clone(),
        allow_main: false,
    })
}

fn check_input(
    task_ref: &TaskRef,
    init: &TreeOid,
    acc: &TreeOid,
    downstream: Vec<TaskRef>,
) -> TaskIntegrationCheckInput {
    TaskIntegrationCheckInput {
        task_ref: task_ref.clone(),
        initial_claim_tree: init.clone(),
        accepted_tree: acc.clone(),
        admitted_scope: vec!["src/**".to_owned()],
        downstream_tasks: downstream,
    }
}

fn missing_tasks(
    run_id: &RunId,
    worktree: &Path,
    inputs: &[TaskIntegrationCheckInput],
) -> Vec<TaskRef> {
    verify_tasks_integrated(run_id, worktree, inputs).expect("verify integrated")
}

#[test]
fn integrate_rebase_ff_lands_with_trailer_and_completeness_check() {
    let run_id = RunId::new("run-int-01").expect("run_id");
    let tmp = TempDir::new().expect("tempdir");
    let primary = tmp.path().join("primary");
    let _main_head = init_test_repo(&primary);
    let created_run = mk_run_wt(tmp.path(), &primary, "milestone/run-0");
    let (created_task, initial_claim_tree, accepted_tree) = task_with_edit(
        tmp.path(),
        &primary,
        "task-wt",
        "task/t-0",
        "milestone/run-0",
        |wt| {
            fs::write(wt.join("src/feature_0.rs"), "pub fn f0() -> i32 { 0 }\n")
                .expect("write task file");
        },
    );
    create_scoped_commit_with_expected(
        &ScopedCommitReq {
            worktree: created_task.worktree.clone(),
            run_id: run_id.clone(),
            node_id: acdd_core::contracts::ids::NodeId::new("task:t0:deliver").unwrap(),
            claim_revision: 1,
            base_head: created_task.head_commit.clone(),
            admitted_scope: vec!["src/**".to_owned()],
            path_policy: WorkspacePathPolicy::default(),
            message: "task 0".to_owned(),
            allow_main: false,
        },
        None,
    )
    .expect("commit task");

    // Advance run_wt with a non-conflicting commit so rebase-ff must rebase + fast-forward.
    fs::write(
        created_run.worktree.join("src/unrelated_run.rs"),
        "pub fn u() {}\n",
    )
    .expect("unrelated");
    git_ok(&created_run.worktree, &["add", "src/unrelated_run.rs"]);
    git_ok(&created_run.worktree, &["commit", "-m", "run advance"]);

    let task_ref = TaskRef::new("t0").expect("task ref");
    let resp = try_integrate(
        &created_run,
        &created_task,
        "task/t-0",
        &run_id,
        &task_ref,
        &accepted_tree,
    )
    .expect("integrate rebase-ff");

    let missing = missing_tasks(
        &run_id,
        &created_run.worktree,
        &[check_input(
            &task_ref,
            &initial_claim_tree,
            &accepted_tree,
            vec![],
        )],
    );

    let landed = resp.integrated_commit.expect("landed commit");
    assert_eq!(missing, Vec::<TaskRef>::new());
    let msg = git_ok(
        &created_run.worktree,
        &["show", "-s", "--format=%B", landed.as_str()],
    );
    let expected_trailer = format!("Acdd-Integrated: {}/{}/{}", run_id, task_ref, accepted_tree);
    assert!(msg.contains(&expected_trailer), "{msg}");
}

#[test]
fn integrate_rebase_ff_conflict_aborts_cleanly() {
    let run_id = RunId::new("run-int-01").expect("run_id");
    let tmp = TempDir::new().expect("tempdir");
    let primary = tmp.path().join("primary");
    let _ = init_test_repo(&primary);
    let created_run = mk_run_wt(tmp.path(), &primary, "milestone/conflict");
    let (created_task, _, accepted_tree) = task_with_edit(
        tmp.path(),
        &primary,
        "task-wt",
        "task/conflict",
        "milestone/conflict",
        |wt| write_lib(wt, "pub fn task_side() {}\n"),
    );
    commit_lib(&created_task.worktree, "task conflict");

    write_lib(&created_run.worktree, "pub fn run_side() {}\n");
    commit_lib(&created_run.worktree, "run conflict");

    let err = try_integrate(
        &created_run,
        &created_task,
        "task/conflict",
        &run_id,
        &TaskRef::new("t-conf").expect("t"),
        &accepted_tree,
    )
    .expect_err("conflict expected");
    assert_eq!(err.code, ErrorCode::GitIntegrationConflict);
    assert!(
        err.message.contains("src/lib.rs"),
        "expected conflicting path in error: {}",
        err.message
    );
    assert!(git_ok(&created_run.worktree, &["status", "--porcelain"]).is_empty());
    assert!(git_ok(&created_task.worktree, &["status", "--porcelain"]).is_empty());
    let run_gd = git_dir_path(&created_run.worktree);
    let task_gd = git_dir_path(&created_task.worktree);
    assert!(!run_gd.join("MERGE_HEAD").exists());
    assert!(!run_gd.join("SQUASH_MSG").exists());
    assert!(!task_gd.join("rebase-merge").exists());
    assert!(!task_gd.join("rebase-apply").exists());
}

#[test]
fn verify_tasks_integrated_detects_reverts_downstream_takeover_and_drift() {
    let run_id = RunId::new("run-int-01").expect("run_id");
    // TASK_NOT_INTEGRATED revert detection & transitive downstream takeover.
    let tmp = TempDir::new().expect("tempdir");
    let primary = tmp.path().join("primary");
    let _ = init_test_repo(&primary);
    let created_run = mk_run_wt(tmp.path(), &primary, "milestone/complete-check");
    let base = "milestone/complete-check";
    let (created_a, init_a, acc_a) =
        task_with_edit(tmp.path(), &primary, "task-a", "task/a", base, |wt| {
            write_lib(wt, "pub fn a() -> i32 { 10 }\n")
        });
    commit_lib(&created_a.worktree, "a");

    let task_a_ref = TaskRef::new("t-a").expect("t-a");
    let task_b_ref = TaskRef::new("t-b").expect("t-b");
    let int_a = try_integrate(
        &created_run,
        &created_a,
        "task/a",
        &run_id,
        &task_a_ref,
        &acc_a,
    )
    .expect("integrate a");
    let merge_a = int_a.integrated_commit.expect("merge a");

    // Revert t-a back to initial_claim_tree -> verify_tasks_integrated MUST catch revert!
    git_ok(
        &created_run.worktree,
        &["revert", "--no-edit", merge_a.as_str()],
    );
    let a_alone = [check_input(&task_a_ref, &init_a, &acc_a, vec![])];
    let missing_after_revert = missing_tasks(&run_id, &created_run.worktree, &a_alone);
    assert_eq!(missing_after_revert, vec![task_a_ref.clone()]);

    // Transitive downstream task B overwrites src/lib.rs -> satisfies A via rule (c)!
    let (created_b, init_b, acc_b) =
        task_with_edit(tmp.path(), &primary, "task-b", "task/b", base, |wt| {
            write_lib(wt, "pub fn b() -> i32 { 20 }\n")
        });
    commit_lib(&created_b.worktree, "b");
    try_integrate(
        &created_run,
        &created_b,
        "task/b",
        &run_id,
        &task_b_ref,
        &acc_b,
    )
    .expect("integrate b");

    let missing_with_downstream = missing_tasks(
        &run_id,
        &created_run.worktree,
        &[
            check_input(&task_a_ref, &init_a, &acc_a, vec![task_b_ref.clone()]),
            check_input(&task_b_ref, &init_b, &acc_b, vec![]),
        ],
    );
    assert_eq!(missing_with_downstream, Vec::<TaskRef>::new());

    // Hardened Rule (c): downstream task with empty admitted_scope OR unmodified tree must NOT satisfy an unintegrated upstream task.
    let unintegrated_ref = TaskRef::new("t-unintegrated").expect("t-unint");
    for (label, ds_init, ds_acc, ds_scope) in [
        ("empty_scope", init_b.clone(), acc_b.clone(), Vec::new()),
        (
            "unmodified_downstream",
            acc_b.clone(),
            acc_b.clone(),
            vec!["src/**".to_owned()],
        ),
    ] {
        let missing_rule_c = missing_tasks(
            &run_id,
            &created_run.worktree,
            &[
                check_input(&unintegrated_ref, &init_a, &acc_a, vec![task_b_ref.clone()]),
                TaskIntegrationCheckInput {
                    admitted_scope: ds_scope,
                    ..check_input(&task_b_ref, &ds_init, &ds_acc, vec![])
                },
            ],
        );
        assert_eq!(missing_rule_c, vec![unintegrated_ref.clone()], "{label}");
    }

    // Rule (a): manual post-integration overwrite (not reverting to initial_claim_tree) passes via Acdd-Integrated trailer.
    write_lib(&created_run.worktree, "pub fn drifted() -> i32 { 99 }\n");
    commit_lib(&created_run.worktree, "manual drift after integrate");
    let missing_after_drift = missing_tasks(&run_id, &created_run.worktree, &a_alone);
    assert_eq!(missing_after_drift, Vec::<TaskRef>::new());

    // Rule (a) revert guard: reverting `src/lib.rs` back to initial_claim_tree triggers TASK_NOT_INTEGRATED.
    git_ok(
        &created_run.worktree,
        &["checkout", "main", "--", "src/lib.rs"],
    );
    git_ok(
        &created_run.worktree,
        &["commit", "-m", "revert src/lib.rs to initial"],
    );
    let missing_after_second_revert = missing_tasks(&run_id, &created_run.worktree, &a_alone);
    assert_eq!(missing_after_second_revert, vec![task_a_ref]);
}

/// File-mode-only `(mode, oid)` checks for Rules (b) and (c): 100644 -> 100755 without blob change.
#[cfg(unix)]
#[test]
fn verify_tasks_integrated_honors_file_mode_only_changes() {
    use std::os::unix::fs::PermissionsExt;
    let run_id = RunId::new("run-int-01").expect("run_id");
    let chmod_lib = |wt: &Path| {
        let lib_path = wt.join("src/lib.rs");
        let mut perms = fs::metadata(&lib_path).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&lib_path, perms).expect("chmod 755");
    };
    let tmp_mode = TempDir::new().expect("tempdir mode");
    let primary_mode = tmp_mode.path().join("primary");
    let _ = init_test_repo(&primary_mode);
    let created_run_mode = mk_run_wt(tmp_mode.path(), &primary_mode, "milestone/mode-check");
    let base = "milestone/mode-check";

    let (_created_t1, init_m1, acc_m1) = task_with_edit(
        tmp_mode.path(),
        &primary_mode,
        "task-m1",
        "task/m1",
        base,
        chmod_lib,
    );
    let m1_ref = TaskRef::new("t-m1").expect("t-m1");
    let m2_ref = TaskRef::new("t-m2").expect("t-m2");

    // Before integrating t-m1, mode-only change must NOT pass Rule (b) via identical blob OID.
    let unlanded_mode = missing_tasks(
        &run_id,
        &created_run_mode.worktree,
        &[check_input(&m1_ref, &init_m1, &acc_m1, vec![])],
    );
    assert_eq!(unlanded_mode, vec![m1_ref.clone()]);

    // Downstream task t-m2 applies a mode-only change (`100644 -> 100755`) and integrates -> Rule (c) covers t-m1!
    let (created_t2, init_m2, acc_m2) = task_with_edit(
        tmp_mode.path(),
        &primary_mode,
        "task-m2",
        "task/m2",
        base,
        chmod_lib,
    );
    git_ok(&created_t2.worktree, &["add", "src/lib.rs"]);
    git_ok(
        &created_t2.worktree,
        &["commit", "-m", "chmod +x in downstream"],
    );
    try_integrate(
        &created_run_mode,
        &created_t2,
        "task/m2",
        &run_id,
        &m2_ref,
        &acc_m2,
    )
    .expect("integrate m2");

    let covered_mode = missing_tasks(
        &run_id,
        &created_run_mode.worktree,
        &[
            check_input(&m1_ref, &init_m1, &acc_m1, vec![m2_ref.clone()]),
            check_input(&m2_ref, &init_m2, &acc_m2, vec![]),
        ],
    );
    assert_eq!(covered_mode, Vec::<TaskRef>::new());
}

#[test]
fn integrate_failure_on_dirty_tracked_edits_preserves_them() {
    let run_id = RunId::new("run-int-01").expect("run_id");
    // Rebase-ff integration failure on dirty tracked local edits must NEVER wipe them.
    let tmp_dirty = TempDir::new().expect("tempdir dirty");
    let primary_dirty = tmp_dirty.path().join("primary");
    let _ = init_test_repo(&primary_dirty);
    let created_run_dirty = mk_run_wt(tmp_dirty.path(), &primary_dirty, "milestone/dirty-rebase");
    let (created_task_dirty, _, dirty_acc) = task_with_edit(
        tmp_dirty.path(),
        &primary_dirty,
        "task-dirty",
        "task/dirty",
        "milestone/dirty-rebase",
        |wt| write_lib(wt, "pub fn task_edit() {}\n"),
    );
    commit_lib(&created_task_dirty.worktree, "task dirty");

    write_lib(
        &created_run_dirty.worktree,
        "pub fn local_dirty_edit() {}\n",
    );
    let dirty_err = try_integrate(
        &created_run_dirty,
        &created_task_dirty,
        "task/dirty",
        &run_id,
        &TaskRef::new("t-dirty").expect("t-dirty"),
        &dirty_acc,
    )
    .unwrap_err();
    assert_eq!(dirty_err.code, ErrorCode::GitIntegrationConflict);
    assert_eq!(
        fs::read_to_string(created_run_dirty.worktree.join("src/lib.rs")).expect("read preserved"),
        "pub fn local_dirty_edit() {}\n",
        "integration failure must preserve pre-existing tracked local edits"
    );
}

#[test]
fn abort_in_progress_git_ops_preserves_cleanly_staged_manual_squash() {
    // A cleanly staged manual `git merge --squash` (`SQUASH_MSG` with zero unmerged paths)
    // must NOT be wiped by `abort_in_progress_git_ops`.
    let manual_squash_tmp = TempDir::new().expect("manual squash tempdir");
    let mrepo = manual_squash_tmp.path();
    let _ = init_test_repo(mrepo);
    fs::write(mrepo.join("src/lib.rs"), "pub fn staged_squash() {}\n").unwrap();
    git_ok(mrepo, &["add", "src/lib.rs"]);
    let m_git_dir = mrepo.join(git_ok(mrepo, &["rev-parse", "--git-dir"]).trim());
    fs::write(m_git_dir.join("SQUASH_MSG"), "manual user squash commit\n").unwrap();
    assert!(!abort_in_progress_git_ops(mrepo).expect("abort check"));
    assert!(m_git_dir.join("SQUASH_MSG").is_file());
    assert!(git_ok(mrepo, &["diff", "--cached", "--name-only"]).contains("src/lib.rs"));
}

#[test]
fn verify_tasks_integrated_acdd_claim_deliver_trailer_rule_a_fallback() {
    // Rule (a) fallback to `Acdd-Claim: <run_id>/task:<task_ref>:deliver/<rev>` with
    // post-delivery polish, anti-revert guard, and rejection of foreign run_id / non-deliver gates.
    let policy = WorkspacePathPolicy::default();
    let claim_tmp = TempDir::new().expect("claim tempdir");
    let crepo = claim_tmp.path();
    let _ = init_test_repo(crepo);
    git_ok(crepo, &["checkout", "-b", "milestone/claim-rule-a"]);

    let claim_run_id = RunId::new("run-claim-07").expect("claim run_id");
    let t_claim = TaskRef::new("t-claim").expect("t-claim");
    let init_tree = current_scope_tree(crepo, None, &policy).expect("init tree");
    let base_head = CommitOid::new(git_ok(crepo, &["rev-parse", "HEAD"]).trim()).expect("head");

    write_lib(crepo, "pub fn delivered() -> i32 { 1 }\n");
    let acc_tree = current_scope_tree(crepo, None, &policy).expect("acc tree");
    let scoped_commit = |base_head: CommitOid, node_id: String, message: String| {
        create_scoped_commit_with_expected(
            &ScopedCommitReq {
                worktree: crepo.to_path_buf(),
                run_id: claim_run_id.clone(),
                node_id: acdd_core::contracts::ids::NodeId::new(node_id).unwrap(),
                claim_revision: 1,
                base_head,
                admitted_scope: vec!["src/**".to_owned()],
                path_policy: policy.clone(),
                message,
                allow_main: false,
            },
            None,
        )
    };
    scoped_commit(
        base_head,
        "task:t-claim:deliver".to_owned(),
        "deliver t-claim".to_owned(),
    )
    .expect("deliver commit");

    // Follow-up polish/fmt commit modifying the delivered file passes Rule (a) via Acdd-Claim.
    write_lib(crepo, "pub fn delivered() -> i32 {\n    1\n}\n");
    commit_lib(crepo, "cargo fmt polish");

    let check = [check_input(&t_claim, &init_tree, &acc_tree, vec![])];
    assert_eq!(
        missing_tasks(&claim_run_id, crepo, &check),
        Vec::<TaskRef>::new()
    );

    // Different run_id MUST NOT match the Acdd-Claim deliver trailer.
    let other_run = RunId::new("run-other-99").expect("other run_id");
    assert_eq!(
        missing_tasks(&other_run, crepo, &check),
        vec![t_claim.clone()]
    );

    // Non-deliver gates (`build`, `review`) MUST NOT satisfy Rule (a).
    for gate in ["build", "review"] {
        let t_gate = TaskRef::new(format!("t-{gate}")).expect("t-gate");
        let file_rel = format!("src/{gate}_only.rs");
        let gate_init = current_scope_tree(crepo, None, &policy).expect("gate init");
        let gate_head = CommitOid::new(git_ok(crepo, &["rev-parse", "HEAD"]).trim()).expect("head");
        fs::write(
            crepo.join(&file_rel),
            format!("pub fn {gate}() -> i32 {{ 1 }}\n"),
        )
        .unwrap();
        let gate_acc = current_scope_tree(crepo, None, &policy).expect("gate acc");
        scoped_commit(
            gate_head,
            format!("task:t-{gate}:{gate}"),
            format!("{gate} commit"),
        )
        .expect("non-deliver commit");
        fs::write(
            crepo.join(&file_rel),
            format!("pub fn {gate}() -> i32 {{ 2 }}\n"),
        )
        .unwrap();
        git_ok(crepo, &["add", &file_rel]);
        git_ok(crepo, &["commit", "-m", "modify non-deliver file"]);
        assert_eq!(
            missing_tasks(
                &claim_run_id,
                crepo,
                &[check_input(&t_gate, &gate_init, &gate_acc, vec![])],
            ),
            vec![t_gate],
            "non-deliver gate {gate} must not satisfy Rule (a)"
        );
    }

    // Invalid deliver revision suffixes (`0`, `abc`, `1/extra`) MUST NOT satisfy Rule (a).
    for (idx, bad_rev) in ["0", "abc", "1/extra"].iter().enumerate() {
        let t_bad = TaskRef::new(format!("t-bad-{idx}")).expect("t-bad");
        let file_rel = format!("src/bad_{idx}.rs");
        let bad_init = current_scope_tree(crepo, None, &policy).expect("bad init");
        fs::write(
            crepo.join(&file_rel),
            format!("pub fn bad_{idx}() -> i32 {{ 1 }}\n"),
        )
        .unwrap();
        let bad_acc = current_scope_tree(crepo, None, &policy).expect("bad acc");
        git_ok(crepo, &["add", &file_rel]);
        git_ok(
            crepo,
            &[
                "commit",
                "-m",
                &format!(
                    "bad rev commit\n\nAcdd-Claim: {}/task:t-bad-{idx}:deliver/{bad_rev}",
                    claim_run_id.as_str()
                ),
            ],
        );
        fs::write(
            crepo.join(&file_rel),
            format!("pub fn bad_{idx}() -> i32 {{ 2 }}\n"),
        )
        .unwrap();
        git_ok(crepo, &["add", &file_rel]);
        git_ok(crepo, &["commit", "-m", "modify bad rev file"]);
        assert_eq!(
            missing_tasks(
                &claim_run_id,
                crepo,
                &[check_input(&t_bad, &bad_init, &bad_acc, vec![])],
            ),
            vec![t_bad],
            "invalid deliver revision '{bad_rev}' must not satisfy Rule (a)"
        );
    }

    // Reverting `src/lib.rs` back to initial_claim_tree still fails TASK_NOT_INTEGRATED.
    git_ok(crepo, &["checkout", "main", "--", "src/lib.rs"]);
    git_ok(crepo, &["commit", "-m", "revert delivered file to initial"]);
    assert_eq!(missing_tasks(&claim_run_id, crepo, &check), vec![t_claim]);
}

#[test]
fn repack_by_task_folds_untagged_commits_matrix() {
    let tmp = TempDir::new().expect("tempdir");
    let repo = tmp.path();
    let base = init_test_repo(repo);
    // (file, message): tagged tasks A/B, interior untagged sync, trailing untagged chores.
    let commits = [
        ("a1", "feat: a1\n\nAcdd-Integrated: run/A"),
        ("sync", "chore(acdd): sync run spec"),
        ("b1", "feat: b1\n\nAcdd-Integrated: run/B"),
        ("c1", "chore(acdd): manual"),
        ("c2", "acdd(polish): final"),
    ];
    for (file, msg) in commits {
        fs::write(repo.join(file), file).expect("write");
        git_ok(repo, &["add", file]);
        git_ok(repo, &["commit", "-m", msg]);
    }
    let tree_before = git_ok(repo, &["rev-parse", "HEAD^{tree}"]);
    let resp = repack_run_worktree(&RepackWorktreeReq {
        worktree: repo.to_path_buf(),
        base_commit: base.clone(),
        mode: acdd_state::workflow::schema::HandoffRepackMode::ByTask,
        allow_main: true,
        squash_message: None,
    })
    .expect("repack by_task");
    assert_eq!(resp.commit_count, 3);
    assert_eq!(git_ok(repo, &["rev-parse", "HEAD^{tree}"]), tree_before);
    let subjects = git_ok(
        repo,
        &["log", "--reverse", "--format=%s", &format!("{base}..HEAD")],
    );
    assert_eq!(subjects, "feat: a1\nfeat: b1\nacdd(polish): final");
}

#[test]
fn resolve_rebound_target_base_requires_ancestor_and_succeeds_after_rebase() {
    let dir = TempDir::new().expect("tempdir");
    let repo = dir.path();
    let base_branch = "dev";
    init_git_repo(repo, base_branch);

    git_ok(repo, &["checkout", "-b", "run/rebind-test"]);
    fs::write(repo.join("run.txt"), "run").expect("write");
    git_ok(repo, &["add", "run.txt"]);
    git_ok(repo, &["commit", "-m", "run commit"]);

    git_ok(repo, &["checkout", base_branch]);
    fs::write(repo.join("base.txt"), "base").expect("write");
    git_ok(repo, &["add", "base.txt"]);
    git_ok(repo, &["commit", "-m", "advance base"]);
    let advanced_base = git_ok(repo, &["rev-parse", "HEAD"]);

    git_ok(repo, &["checkout", "run/rebind-test"]);
    let err = acdd_state::git_ops::integrate::resolve_rebound_target_base(repo, base_branch)
        .expect_err("unrebased run branch must fail closed");
    assert_eq!(err.code, ErrorCode::ExternalGitDrift);

    git_ok(repo, &["rebase", base_branch]);
    let rebound = acdd_state::git_ops::integrate::resolve_rebound_target_base(repo, base_branch)
        .expect("rebased run branch rebinds cleanly");
    assert_eq!(rebound.as_str(), advanced_base);
}
