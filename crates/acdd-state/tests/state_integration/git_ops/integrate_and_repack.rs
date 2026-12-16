use super::*;

#[test]
fn integrate_rebase_ff_conflict_abort_and_completeness_matrix() {
    let run_id = RunId::new("run-int-01").expect("run_id");
    let policy = WorkspacePathPolicy::default();

    // 1. Happy-path rebase-ff integration with Acdd-Integrated trailer and completeness check.
    {
        let tmp = TempDir::new().expect("tempdir");
        let primary = tmp.path().join("primary");
        let _main_head = init_test_repo(&primary);

        let run_wt = tmp.path().join("run-wt");
        let created_run = create_managed_worktree(
            &CreateWorktreeReq {
                primary_worktree: primary.clone(),
                worktree_path: run_wt,
                branch_name: "milestone/run-0".to_owned(),
                base_ref: "main".to_owned(),
                copy_uncommitted_paths: vec![],
            },
            None,
        )
        .expect("run wt");

        let task_wt = tmp.path().join("task-wt");
        let task_branch = "task/t-0".to_owned();
        let created_task = create_task_worktree(
            &CreateWorktreeReq {
                primary_worktree: primary.clone(),
                worktree_path: task_wt,
                branch_name: task_branch.clone(),
                base_ref: "milestone/run-0".to_owned(),
                copy_uncommitted_paths: vec![],
            },
            None,
        )
        .expect("task wt");

        let initial_claim_tree =
            current_scope_tree(&created_task.worktree, None, &policy).expect("claim tree");
        fs::write(
            created_task.worktree.join("src/feature_0.rs"),
            "pub fn f0() -> i32 { 0 }\n",
        )
        .expect("write task file");
        let accepted_tree =
            current_scope_tree(&created_task.worktree, None, &policy).expect("accepted tree");
        create_scoped_commit_with_expected(
            &ScopedCommitReq {
                worktree: created_task.worktree.clone(),
                run_id: run_id.clone(),
                node_id: "task:t0:deliver".to_owned(),
                claim_revision: 1,
                base_head: created_task.head_commit.clone(),
                admitted_scope: vec!["src/**".to_owned()],
                path_policy: policy.clone(),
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
        let resp = integrate_task_branch(&IntegrateTaskReq {
            target_worktree: created_run.worktree.clone(),
            source_worktree: Some(created_task.worktree.clone()),
            source_branch: task_branch,
            run_id: run_id.clone(),
            task_ref: task_ref.clone(),
            accepted_tree: accepted_tree.clone(),
            allow_main: false,
        })
        .expect("integrate rebase-ff");

        let check_input = [TaskIntegrationCheckInput {
            task_ref: task_ref.clone(),
            initial_claim_tree,
            accepted_tree: accepted_tree.clone(),
            admitted_scope: vec!["src/**".to_owned()],
            downstream_tasks: vec![],
        }];
        let missing = verify_tasks_integrated(&run_id, &created_run.worktree, &check_input)
            .expect("verify integrated");

        let landed = resp.integrated_commit.expect("landed commit");
        assert_eq!(missing, Vec::<TaskRef>::new());
        let msg = git_ok(
            &created_run.worktree,
            &["show", "-s", "--format=%B", landed.as_str()],
        );
        let expected_trailer =
            format!("Acdd-Integrated: {}/{}/{}", run_id, task_ref, accepted_tree);
        assert!(msg.contains(&expected_trailer), "{msg}");
    }

    // 2. Conflict abort cleanly restores worktrees on rebase-ff conflict.
    {
        let tmp = TempDir::new().expect("tempdir");
        let primary = tmp.path().join("primary");
        let _ = init_test_repo(&primary);
        let run_wt = tmp.path().join("run-wt");
        let created_run = create_managed_worktree(
            &CreateWorktreeReq {
                primary_worktree: primary.clone(),
                worktree_path: run_wt,
                branch_name: "milestone/conflict".to_owned(),
                base_ref: "main".to_owned(),
                copy_uncommitted_paths: vec![],
            },
            None,
        )
        .expect("run wt");
        let task_wt = tmp.path().join("task-wt");
        let created_task = create_task_worktree(
            &CreateWorktreeReq {
                primary_worktree: primary.clone(),
                worktree_path: task_wt,
                branch_name: "task/conflict".to_owned(),
                base_ref: "milestone/conflict".to_owned(),
                copy_uncommitted_paths: vec![],
            },
            None,
        )
        .expect("task wt");

        fs::write(
            created_task.worktree.join("src/lib.rs"),
            "pub fn task_side() {}\n",
        )
        .expect("t");
        let accepted_tree =
            current_scope_tree(&created_task.worktree, None, &policy).expect("accepted");
        git_ok(&created_task.worktree, &["add", "src/lib.rs"]);
        git_ok(&created_task.worktree, &["commit", "-m", "task conflict"]);

        fs::write(
            created_run.worktree.join("src/lib.rs"),
            "pub fn run_side() {}\n",
        )
        .expect("r");
        git_ok(&created_run.worktree, &["add", "src/lib.rs"]);
        git_ok(&created_run.worktree, &["commit", "-m", "run conflict"]);

        let err = integrate_task_branch(&IntegrateTaskReq {
            target_worktree: created_run.worktree.clone(),
            source_worktree: Some(created_task.worktree.clone()),
            source_branch: "task/conflict".to_owned(),
            run_id: run_id.clone(),
            task_ref: TaskRef::new("t-conf").expect("t"),
            accepted_tree,
            allow_main: false,
        })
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

    // 3. TASK_NOT_INTEGRATED revert detection & transitive downstream takeover.
    let tmp = TempDir::new().expect("tempdir");
    let primary = tmp.path().join("primary");
    let _ = init_test_repo(&primary);
    let run_wt = tmp.path().join("run-wt");
    let created_run = create_managed_worktree(
        &CreateWorktreeReq {
            primary_worktree: primary.clone(),
            worktree_path: run_wt,
            branch_name: "milestone/complete-check".to_owned(),
            base_ref: "main".to_owned(),
            copy_uncommitted_paths: vec![],
        },
        None,
    )
    .expect("run wt");

    let task_a_wt = tmp.path().join("task-a");
    let created_a = create_task_worktree(
        &CreateWorktreeReq {
            primary_worktree: primary.clone(),
            worktree_path: task_a_wt,
            branch_name: "task/a".to_owned(),
            base_ref: "milestone/complete-check".to_owned(),
            copy_uncommitted_paths: vec![],
        },
        None,
    )
    .expect("wt a");
    let init_a = current_scope_tree(&created_a.worktree, None, &policy).expect("init a");
    fs::write(
        created_a.worktree.join("src/lib.rs"),
        "pub fn a() -> i32 { 10 }\n",
    )
    .expect("a");
    let acc_a = current_scope_tree(&created_a.worktree, None, &policy).expect("acc a");
    git_ok(&created_a.worktree, &["add", "src/lib.rs"]);
    git_ok(&created_a.worktree, &["commit", "-m", "a"]);

    let int_a = integrate_task_branch(&IntegrateTaskReq {
        target_worktree: created_run.worktree.clone(),
        source_worktree: Some(created_a.worktree.clone()),
        source_branch: "task/a".to_owned(),
        run_id: run_id.clone(),
        task_ref: TaskRef::new("t-a").expect("t-a"),
        accepted_tree: acc_a.clone(),
        allow_main: false,
    })
    .expect("integrate a");
    let merge_a = int_a.integrated_commit.expect("merge a");

    // Revert t-a back to initial_claim_tree -> verify_tasks_integrated MUST catch revert!
    git_ok(
        &created_run.worktree,
        &["revert", "--no-edit", merge_a.as_str()],
    );
    let task_a_ref = TaskRef::new("t-a").expect("t-a");
    let task_b_ref = TaskRef::new("t-b").expect("t-b");
    let missing_after_revert = verify_tasks_integrated(
        &run_id,
        &created_run.worktree,
        &[TaskIntegrationCheckInput {
            task_ref: task_a_ref.clone(),
            initial_claim_tree: init_a.clone(),
            accepted_tree: acc_a.clone(),
            admitted_scope: vec!["src/**".to_owned()],
            downstream_tasks: vec![],
        }],
    )
    .expect("check after revert");
    assert_eq!(missing_after_revert, vec![task_a_ref.clone()]);

    // Transitive downstream task B overwrites src/lib.rs -> satisfies A via rule (c)!
    let task_b_wt = tmp.path().join("task-b");
    let created_b = create_task_worktree(
        &CreateWorktreeReq {
            primary_worktree: primary,
            worktree_path: task_b_wt,
            branch_name: "task/b".to_owned(),
            base_ref: "milestone/complete-check".to_owned(),
            copy_uncommitted_paths: vec![],
        },
        None,
    )
    .expect("wt b");
    let init_b = current_scope_tree(&created_b.worktree, None, &policy).expect("init b");
    fs::write(
        created_b.worktree.join("src/lib.rs"),
        "pub fn b() -> i32 { 20 }\n",
    )
    .expect("b");
    let acc_b = current_scope_tree(&created_b.worktree, None, &policy).expect("acc b");
    git_ok(&created_b.worktree, &["add", "src/lib.rs"]);
    git_ok(&created_b.worktree, &["commit", "-m", "b"]);
    integrate_task_branch(&IntegrateTaskReq {
        target_worktree: created_run.worktree.clone(),
        source_worktree: Some(created_b.worktree),
        source_branch: "task/b".to_owned(),
        run_id: run_id.clone(),
        task_ref: task_b_ref.clone(),
        accepted_tree: acc_b.clone(),
        allow_main: false,
    })
    .expect("integrate b");

    let missing_with_downstream = verify_tasks_integrated(
        &run_id,
        &created_run.worktree,
        &[
            TaskIntegrationCheckInput {
                task_ref: task_a_ref.clone(),
                initial_claim_tree: init_a.clone(),
                accepted_tree: acc_a.clone(),
                admitted_scope: vec!["src/**".to_owned()],
                downstream_tasks: vec![task_b_ref.clone()],
            },
            TaskIntegrationCheckInput {
                task_ref: task_b_ref.clone(),
                initial_claim_tree: init_b.clone(),
                accepted_tree: acc_b.clone(),
                admitted_scope: vec!["src/**".to_owned()],
                downstream_tasks: vec![],
            },
        ],
    )
    .expect("check downstream");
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
        let missing_rule_c = verify_tasks_integrated(
            &run_id,
            &created_run.worktree,
            &[
                TaskIntegrationCheckInput {
                    task_ref: unintegrated_ref.clone(),
                    initial_claim_tree: init_a.clone(),
                    accepted_tree: acc_a.clone(),
                    admitted_scope: vec!["src/**".to_owned()],
                    downstream_tasks: vec![task_b_ref.clone()],
                },
                TaskIntegrationCheckInput {
                    task_ref: task_b_ref.clone(),
                    initial_claim_tree: ds_init,
                    accepted_tree: ds_acc,
                    admitted_scope: ds_scope,
                    downstream_tasks: vec![],
                },
            ],
        )
        .expect("check hardened rule c");
        assert_eq!(missing_rule_c, vec![unintegrated_ref.clone()], "{label}");
    }

    // Rule (a): manual post-integration overwrite (not reverting to initial_claim_tree) passes via Acdd-Integrated trailer.
    fs::write(
        created_run.worktree.join("src/lib.rs"),
        "pub fn drifted() -> i32 { 99 }\n",
    )
    .expect("drift");
    git_ok(&created_run.worktree, &["add", "src/lib.rs"]);
    git_ok(
        &created_run.worktree,
        &["commit", "-m", "manual drift after integrate"],
    );
    let missing_after_drift = verify_tasks_integrated(
        &run_id,
        &created_run.worktree,
        &[TaskIntegrationCheckInput {
            task_ref: task_a_ref.clone(),
            initial_claim_tree: init_a.clone(),
            accepted_tree: acc_a.clone(),
            admitted_scope: vec!["src/**".to_owned()],
            downstream_tasks: vec![],
        }],
    )
    .expect("check after drift");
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
    let missing_after_second_revert = verify_tasks_integrated(
        &run_id,
        &created_run.worktree,
        &[TaskIntegrationCheckInput {
            task_ref: task_a_ref.clone(),
            initial_claim_tree: init_a,
            accepted_tree: acc_a,
            admitted_scope: vec!["src/**".to_owned()],
            downstream_tasks: vec![],
        }],
    )
    .expect("check after revert to initial");
    assert_eq!(missing_after_second_revert, vec![task_a_ref]);

    // 4. File-mode-only `(mode, oid)` checks for Rules (b) and (c): 100644 -> 100755 without blob change.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let tmp_mode = TempDir::new().expect("tempdir mode");
        let primary_mode = tmp_mode.path().join("primary");
        let _ = init_test_repo(&primary_mode);
        let created_run_mode = create_managed_worktree(
            &CreateWorktreeReq {
                primary_worktree: primary_mode.clone(),
                worktree_path: tmp_mode.path().join("run-wt"),
                branch_name: "milestone/mode-check".to_owned(),
                base_ref: "main".to_owned(),
                copy_uncommitted_paths: vec![],
            },
            None,
        )
        .expect("run wt mode");

        let created_t1 = create_task_worktree(
            &CreateWorktreeReq {
                primary_worktree: primary_mode.clone(),
                worktree_path: tmp_mode.path().join("task-m1"),
                branch_name: "task/m1".to_owned(),
                base_ref: "milestone/mode-check".to_owned(),
                copy_uncommitted_paths: vec![],
            },
            None,
        )
        .expect("wt m1");
        let init_m1 = current_scope_tree(&created_t1.worktree, None, &policy).expect("init m1");
        let lib_path = created_t1.worktree.join("src/lib.rs");
        let mut perms = fs::metadata(&lib_path).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&lib_path, perms).expect("chmod 755");
        let acc_m1 = current_scope_tree(&created_t1.worktree, None, &policy).expect("acc m1");
        let m1_ref = TaskRef::new("t-m1").expect("t-m1");
        let m2_ref = TaskRef::new("t-m2").expect("t-m2");

        // Before integrating t-m1, mode-only change must NOT pass Rule (b) via identical blob OID.
        let unlanded_mode = verify_tasks_integrated(
            &run_id,
            &created_run_mode.worktree,
            &[TaskIntegrationCheckInput {
                task_ref: m1_ref.clone(),
                initial_claim_tree: init_m1.clone(),
                accepted_tree: acc_m1.clone(),
                admitted_scope: vec!["src/**".to_owned()],
                downstream_tasks: vec![],
            }],
        )
        .expect("verify unlanded mode");
        assert_eq!(unlanded_mode, vec![m1_ref.clone()]);

        // Downstream task t-m2 applies a mode-only change (`100644 -> 100755`) and integrates -> Rule (c) covers t-m1!
        let created_t2 = create_task_worktree(
            &CreateWorktreeReq {
                primary_worktree: primary_mode,
                worktree_path: tmp_mode.path().join("task-m2"),
                branch_name: "task/m2".to_owned(),
                base_ref: "milestone/mode-check".to_owned(),
                copy_uncommitted_paths: vec![],
            },
            None,
        )
        .expect("wt m2");
        let init_m2 = current_scope_tree(&created_t2.worktree, None, &policy).expect("init m2");
        let lib_path2 = created_t2.worktree.join("src/lib.rs");
        let mut perms2 = fs::metadata(&lib_path2).expect("meta2").permissions();
        perms2.set_mode(0o755);
        fs::set_permissions(&lib_path2, perms2).expect("chmod 755 2");
        let acc_m2 = current_scope_tree(&created_t2.worktree, None, &policy).expect("acc m2");
        git_ok(&created_t2.worktree, &["add", "src/lib.rs"]);
        git_ok(
            &created_t2.worktree,
            &["commit", "-m", "chmod +x in downstream"],
        );
        integrate_task_branch(&IntegrateTaskReq {
            target_worktree: created_run_mode.worktree.clone(),
            source_worktree: Some(created_t2.worktree),
            source_branch: "task/m2".to_owned(),
            run_id: run_id.clone(),
            task_ref: m2_ref.clone(),
            accepted_tree: acc_m2.clone(),
            allow_main: false,
        })
        .expect("integrate m2");

        let covered_mode = verify_tasks_integrated(
            &run_id,
            &created_run_mode.worktree,
            &[
                TaskIntegrationCheckInput {
                    task_ref: m1_ref,
                    initial_claim_tree: init_m1,
                    accepted_tree: acc_m1,
                    admitted_scope: vec!["src/**".to_owned()],
                    downstream_tasks: vec![m2_ref.clone()],
                },
                TaskIntegrationCheckInput {
                    task_ref: m2_ref,
                    initial_claim_tree: init_m2,
                    accepted_tree: acc_m2,
                    admitted_scope: vec!["src/**".to_owned()],
                    downstream_tasks: vec![],
                },
            ],
        )
        .expect("verify covered mode");
        assert_eq!(covered_mode, Vec::<TaskRef>::new());
    }

    // 5. Rebase-ff integration failure on dirty tracked local edits must NEVER wipe them.
    let tmp_dirty = TempDir::new().expect("tempdir dirty");
    let primary_dirty = tmp_dirty.path().join("primary");
    let _ = init_test_repo(&primary_dirty);
    let created_run_dirty = create_managed_worktree(
        &CreateWorktreeReq {
            primary_worktree: primary_dirty.clone(),
            worktree_path: tmp_dirty.path().join("run-dirty"),
            branch_name: "milestone/dirty-rebase".to_owned(),
            base_ref: "main".to_owned(),
            copy_uncommitted_paths: vec![],
        },
        None,
    )
    .expect("run wt dirty");
    let created_task_dirty = create_task_worktree(
        &CreateWorktreeReq {
            primary_worktree: primary_dirty,
            worktree_path: tmp_dirty.path().join("task-dirty"),
            branch_name: "task/dirty".to_owned(),
            base_ref: "milestone/dirty-rebase".to_owned(),
            copy_uncommitted_paths: vec![],
        },
        None,
    )
    .expect("task wt dirty");
    fs::write(
        created_task_dirty.worktree.join("src/lib.rs"),
        "pub fn task_edit() {}\n",
    )
    .expect("t");
    let dirty_acc = current_scope_tree(&created_task_dirty.worktree, None, &policy).expect("acc");
    git_ok(&created_task_dirty.worktree, &["add", "src/lib.rs"]);
    git_ok(
        &created_task_dirty.worktree,
        &["commit", "-m", "task dirty"],
    );

    fs::write(
        created_run_dirty.worktree.join("src/lib.rs"),
        "pub fn local_dirty_edit() {}\n",
    )
    .expect("local dirty");
    let dirty_err = integrate_task_branch(&IntegrateTaskReq {
        target_worktree: created_run_dirty.worktree.clone(),
        source_worktree: Some(created_task_dirty.worktree),
        source_branch: "task/dirty".to_owned(),
        run_id,
        task_ref: TaskRef::new("t-dirty").expect("t-dirty"),
        accepted_tree: dirty_acc,
        allow_main: false,
    })
    .unwrap_err();
    assert_eq!(dirty_err.code, ErrorCode::GitIntegrationConflict);
    assert_eq!(
        fs::read_to_string(created_run_dirty.worktree.join("src/lib.rs")).expect("read preserved"),
        "pub fn local_dirty_edit() {}\n",
        "integration failure must preserve pre-existing tracked local edits"
    );

    // #6: A cleanly staged manual `git merge --squash` (`SQUASH_MSG` with zero unmerged paths)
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

    // #7: Rule (a) fallback to `Acdd-Claim: <run_id>/task:<task_ref>:deliver/<rev>` with
    // post-delivery polish, anti-revert guard, and rejection of foreign run_id / non-deliver gates.
    {
        let claim_tmp = TempDir::new().expect("claim tempdir");
        let crepo = claim_tmp.path();
        let _ = init_test_repo(crepo);
        git_ok(crepo, &["checkout", "-b", "milestone/claim-rule-a"]);

        let claim_run_id = RunId::new("run-claim-07").expect("claim run_id");
        let t_claim = TaskRef::new("t-claim").expect("t-claim");
        let init_tree = current_scope_tree(crepo, None, &policy).expect("init tree");
        let base_head = CommitOid::new(git_ok(crepo, &["rev-parse", "HEAD"]).trim()).expect("head");

        fs::write(
            crepo.join("src/lib.rs"),
            "pub fn delivered() -> i32 { 1 }\n",
        )
        .unwrap();
        let acc_tree = current_scope_tree(crepo, None, &policy).expect("acc tree");
        create_scoped_commit_with_expected(
            &ScopedCommitReq {
                worktree: crepo.to_path_buf(),
                run_id: claim_run_id.clone(),
                node_id: "task:t-claim:deliver".to_owned(),
                claim_revision: 1,
                base_head,
                admitted_scope: vec!["src/**".to_owned()],
                path_policy: policy.clone(),
                message: "deliver t-claim".to_owned(),
                allow_main: false,
            },
            None,
        )
        .expect("deliver commit");

        // Follow-up polish/fmt commit modifying the delivered file passes Rule (a) via Acdd-Claim.
        fs::write(
            crepo.join("src/lib.rs"),
            "pub fn delivered() -> i32 {\n    1\n}\n",
        )
        .unwrap();
        git_ok(crepo, &["add", "src/lib.rs"]);
        git_ok(crepo, &["commit", "-m", "cargo fmt polish"]);

        let check_input = [TaskIntegrationCheckInput {
            task_ref: t_claim.clone(),
            initial_claim_tree: init_tree.clone(),
            accepted_tree: acc_tree.clone(),
            admitted_scope: vec!["src/**".to_owned()],
            downstream_tasks: vec![],
        }];
        assert_eq!(
            verify_tasks_integrated(&claim_run_id, crepo, &check_input).expect("claim polish pass"),
            Vec::<TaskRef>::new()
        );

        // Different run_id MUST NOT match the Acdd-Claim deliver trailer.
        let other_run = RunId::new("run-other-99").expect("other run_id");
        assert_eq!(
            verify_tasks_integrated(&other_run, crepo, &check_input).expect("foreign run reject"),
            vec![t_claim.clone()]
        );

        // Non-deliver gates (`build`, `review`) MUST NOT satisfy Rule (a).
        for gate in ["build", "review"] {
            let t_gate = TaskRef::new(format!("t-{gate}")).expect("t-gate");
            let file_rel = format!("src/{gate}_only.rs");
            let gate_init = current_scope_tree(crepo, None, &policy).expect("gate init");
            let gate_head =
                CommitOid::new(git_ok(crepo, &["rev-parse", "HEAD"]).trim()).expect("head");
            fs::write(
                crepo.join(&file_rel),
                format!("pub fn {gate}() -> i32 {{ 1 }}\n"),
            )
            .unwrap();
            let gate_acc = current_scope_tree(crepo, None, &policy).expect("gate acc");
            create_scoped_commit_with_expected(
                &ScopedCommitReq {
                    worktree: crepo.to_path_buf(),
                    run_id: claim_run_id.clone(),
                    node_id: format!("task:t-{gate}:{gate}"),
                    claim_revision: 1,
                    base_head: gate_head,
                    admitted_scope: vec!["src/**".to_owned()],
                    path_policy: policy.clone(),
                    message: format!("{gate} commit"),
                    allow_main: false,
                },
                None,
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
                verify_tasks_integrated(
                    &claim_run_id,
                    crepo,
                    &[TaskIntegrationCheckInput {
                        task_ref: t_gate.clone(),
                        initial_claim_tree: gate_init,
                        accepted_tree: gate_acc,
                        admitted_scope: vec!["src/**".to_owned()],
                        downstream_tasks: vec![],
                    }],
                )
                .expect("non-deliver reject"),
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
                verify_tasks_integrated(
                    &claim_run_id,
                    crepo,
                    &[TaskIntegrationCheckInput {
                        task_ref: t_bad.clone(),
                        initial_claim_tree: bad_init,
                        accepted_tree: bad_acc,
                        admitted_scope: vec!["src/**".to_owned()],
                        downstream_tasks: vec![],
                    }],
                )
                .expect("bad rev reject"),
                vec![t_bad],
                "invalid deliver revision '{bad_rev}' must not satisfy Rule (a)"
            );
        }

        // Reverting `src/lib.rs` back to initial_claim_tree still fails TASK_NOT_INTEGRATED.
        git_ok(crepo, &["checkout", "main", "--", "src/lib.rs"]);
        git_ok(crepo, &["commit", "-m", "revert delivered file to initial"]);
        assert_eq!(
            verify_tasks_integrated(&claim_run_id, crepo, &check_input).expect("revert reject"),
            vec![t_claim]
        );
    }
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
