use super::*;

#[test]
fn binary_files_and_snapshot_guards_matrix() {
    let tmp = TempDir::new().expect("tempdir");
    let repo = tmp.path().join("repo");
    let _init_head = init_test_repo(&repo);
    git_ok(&repo, &["checkout", "-b", "task/binaries"]);

    fs::create_dir_all(repo.join("assets/locale/uk/LC_MESSAGES")).expect("locale dir");
    fs::create_dir_all(repo.join("data")).expect("data dir");
    let initial_mo = b"\xde\x12\x04\x95\x00initial-mo";
    let initial_png = b"\x89PNG\r\n\x1a\n\x00initial-png";
    let initial_bin = b"\x00\x01\x02initial-committed-bin";
    fs::write(
        repo.join("assets/locale/uk/LC_MESSAGES/django.mo"),
        initial_mo,
    )
    .expect("write mo");
    fs::write(repo.join("assets/logo.png"), initial_png).expect("write png");
    fs::write(repo.join("data/committed.bin"), initial_bin).expect("write committed bin");
    git_ok(
        &repo,
        &[
            "add",
            "assets/locale/uk/LC_MESSAGES/django.mo",
            "assets/logo.png",
            "data/committed.bin",
        ],
    );
    git_ok(&repo, &["commit", "-m", "seed tracked binaries"]);

    let cfg = base_config(&repo);
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let engine = StateEngine::open(cfg, provider).expect("open engine");
    let policy = WorkspacePathPolicy::default();
    let run_id = RunId::new("run-bin-01").expect("run_id");
    let mut head = current_head_commit(&repo).expect("head");

    // 1. Positive contract matrix: tracked (clean + modified) and newly added untracked NUL binaries
    // succeed across current_scope_tree, create_scoped_commit, and snapshot save/restore.
    struct BinaryCase {
        label: &'static str,
        rel: &'static str,
        saved_bytes: &'static [u8],
        mutated_bytes: &'static [u8],
        scope_pat: &'static str,
    }
    let binary_cases = [
        BinaryCase {
            label: "tracked_mo_modified",
            rel: "assets/locale/uk/LC_MESSAGES/django.mo",
            saved_bytes: b"\xde\x12\x04\x95\x00updated-mo",
            mutated_bytes: b"\xde\x12\x04\x95\x00mutated-mo",
            scope_pat: "assets/**",
        },
        BinaryCase {
            label: "tracked_bin_modified",
            rel: "data/committed.bin",
            saved_bytes: b"\x00\xffupdated-bin",
            mutated_bytes: b"\x00\xfeother-bin",
            scope_pat: "data/**",
        },
        BinaryCase {
            label: "untracked_jpg_added",
            rel: "assets/photo.jpg",
            saved_bytes: b"\xff\xd8\xff\xe0\x00\x10JFIF",
            mutated_bytes: b"\xff\xd8\xff\xe0\x00\x11MUTATED",
            scope_pat: "assets/**",
        },
        BinaryCase {
            label: "untracked_bin_added",
            rel: "src/payload.bin",
            saved_bytes: b"abc\x00def\x00123",
            mutated_bytes: b"abc\x00mutated",
            scope_pat: "src/**",
        },
    ];

    for (rev, case) in (1_u32..).zip(binary_cases) {
        let abs = repo.join(case.rel);
        fs::write(&abs, case.saved_bytes).expect("write saved binary");

        let _full = current_scope_tree(&repo, None, &policy).expect(case.label);
        let scoped = current_scope_tree(&repo, Some(&[case.scope_pat.to_owned()]), &policy)
            .expect(case.label);
        assert_ne!(
            scoped,
            current_scope_tree(&repo, Some(&["README.md".to_owned()]), &policy).expect(case.label)
        );

        let snap_name = format!("snap-{rev}");
        let snapshot_cmd = |action| {
            engine.execute(StateCommand::Snapshot(SnapshotReq {
                run: None,
                action,
                task_ref: None,
                all: false,
                revision: None,
                name: Some(snap_name.clone()),
                worktree: Some(repo.clone()),
                older_than: None,
            }))
        };
        snapshot_cmd(SnapshotAction::Save).expect("save binary snapshot");
        fs::write(&abs, case.mutated_bytes).expect("mutate binary");
        snapshot_cmd(SnapshotAction::Restore).expect("restore binary snapshot");
        assert_eq!(
            fs::read(&abs).expect("read restored"),
            case.saved_bytes,
            "{}",
            case.label
        );

        let resp = create_scoped_commit_with_expected(
            &ScopedCommitReq {
                worktree: repo.clone(),
                run_id: run_id.clone(),
                node_id: acdd_core::contracts::ids::NodeId::new(format!("task:bin:{rev}")).unwrap(),
                claim_revision: rev,
                base_head: head.clone(),
                admitted_scope: vec![case.scope_pat.to_owned()],
                path_policy: policy.clone(),
                message: case.label.to_owned(),
                allow_main: false,
            },
            Some(&scoped),
        )
        .expect(case.label);
        head = resp.committed_oid.expect("committed oid");
        assert_eq!(
            git_command_bytes(&repo, head.as_str(), case.rel),
            case.saved_bytes,
            "{}",
            case.label
        );
    }

    // 2. Default policy keeps size ceiling disabled (>16 MiB passes), while structural guards always fail.
    let huge_path = repo.join("src/large_default.bin");
    {
        let f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&huge_path)
            .expect("open large default");
        f.set_len(16 * 1024 * 1024 + 1).expect("set_len >16 MiB");
    }
    current_scope_tree(&repo, Some(&["src/large_default.bin".to_owned()]), &policy)
        .expect("default policy disables size ceiling");
    fs::remove_file(&huge_path).expect("cleanup large default");

    // 3. Real `acdd.yaml` opt-in limits (`max_snapshot_file_bytes` + `allowed_binary_extensions`)
    // plus `Some([])` strict-all-binary mode and unconditional structural guards.
    fs::write(
        repo.join(ACDD_CONFIG_FILE),
        "limits:\n  max_snapshot_file_bytes: 16777216\n  allowed_binary_extensions:\n    - \".PNG\"\n    - mo\n",
    )
    .expect("write acdd.yaml");
    let adapter = load_adapter(&repo, None).expect("load_adapter");
    let mut cfg = base_config(&repo);
    cfg.max_snapshot_file_bytes = adapter.limits.max_snapshot_file_bytes;
    cfg.allowed_binary_extensions = adapter
        .limits
        .allowed_binary_extensions
        .as_ref()
        .map(normalize_binary_extensions)
        .transpose()
        .expect("normalize extensions");
    let reader = SqliteStateReader::new(cfg.resolved_state_db_path().0);
    let configured_policy =
        build_path_policy(&cfg, &reader, &[], None, None).expect("build_path_policy");
    assert_eq!(
        configured_policy.max_snapshot_file_bytes,
        Some(16 * 1024 * 1024)
    );
    assert_eq!(
        configured_policy.allowed_binary_extensions,
        Some(BTreeSet::from(["mo".to_owned(), "png".to_owned()]))
    );

    // Allowed `.png` & `.mo` pass under configured policy; `.jpg`/`.bin` & `>16 MiB` fail closed.
    current_scope_tree(
        &repo,
        Some(&["assets/logo.png".to_owned(), "assets/locale/**".to_owned()]),
        &configured_policy,
    )
    .expect("allowed .png/.mo pass");
    let reject_all_policy = policy
        .clone()
        .with_snapshot_limits(Some(16 * 1024 * 1024), Some(BTreeSet::new()));

    enum FailKind {
        DisallowedBin,
        RejectAllBin,
        Gt16MibBinary,
        NestedGit,
        Gitlink160000,
        #[cfg(unix)]
        SymlinkEscape,
    }
    let fail_cases = [
        (
            "disallowed_bin_extension",
            "src/payload.bin",
            FailKind::DisallowedBin,
        ),
        (
            "empty_allowlist_rejects_png",
            "assets/logo.png",
            FailKind::RejectAllBin,
        ),
        ("gt_16mib_binary", "src/huge.bin", FailKind::Gt16MibBinary),
        ("nested_git", "src/nested_sub", FailKind::NestedGit),
        ("gitlink_160000", "src/submod", FailKind::Gitlink160000),
        #[cfg(unix)]
        (
            "symlink_escape",
            "assets/escape_dir/escape.png",
            FailKind::SymlinkEscape,
        ),
    ];
    for (label, rel, kind) in fail_cases {
        let abs = repo.join(rel);
        let active_policy = match kind {
            FailKind::DisallowedBin => &configured_policy,
            FailKind::RejectAllBin => &reject_all_policy,
            FailKind::Gt16MibBinary => {
                let f = OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&abs)
                    .expect("open large binary");
                f.set_len(16 * 1024 * 1024 + 1).expect("set_len >16 MiB");
                &configured_policy
            }
            FailKind::NestedGit => {
                fs::create_dir_all(&abs).expect("nested dir");
                git_ok(&abs, &["init"]);
                fs::write(abs.join("x.txt"), "hi").expect("nested file");
                &policy
            }
            FailKind::Gitlink160000 => {
                git_ok(
                    &repo,
                    &[
                        "update-index",
                        "--add",
                        "--cacheinfo",
                        &format!("160000,{},{rel}", head.as_str()),
                    ],
                );
                &policy
            }
            #[cfg(unix)]
            FailKind::SymlinkEscape => {
                let outside = tmp.path().join("outside");
                fs::create_dir_all(&outside).expect("outside dir");
                fs::write(outside.join("escape.png"), b"\x89PNG\x00escape").expect("outside png");
                std::os::unix::fs::symlink(&outside, repo.join("assets/escape_dir"))
                    .expect("symlink dir");
                &policy
            }
        };
        let scope = vec![rel.to_owned()];
        let err = current_scope_tree(&repo, Some(&scope), active_policy).expect_err(label);
        assert_eq!(err.code, ErrorCode::ExternalGitDrift, "{label}: {err}");
        match kind {
            FailKind::DisallowedBin | FailKind::RejectAllBin => {}
            FailKind::Gt16MibBinary => fs::remove_file(&abs).expect("cleanup huge"),
            FailKind::NestedGit => fs::remove_dir_all(&abs).expect("cleanup nested"),
            FailKind::Gitlink160000 => {
                git_ok(&repo, &["rm", "--cached", "--quiet", rel]);
            }
            #[cfg(unix)]
            FailKind::SymlinkEscape => {
                fs::remove_file(repo.join("assets/escape_dir")).expect("cleanup symlink")
            }
        }
    }
}

/// Child-process body for `failpoint_crash_recovery_matrix` (re-executed with `ACDD_FAILPOINT`).
#[cfg(feature = "failpoints")]
#[expect(clippy::let_underscore_must_use, reason = "failpoints abort the child")]
fn run_failpoint_child(case: &str, repo: &Path) {
    let run_id = RunId::new("run-fp-01").expect("run_id");
    let policy = WorkspacePathPolicy::new(
        [
            "docs/milestones/AC-FP.md".to_owned(),
            "docs/milestones/archive/AC-FP.md".to_owned(),
        ],
        ".acdd/state.sqlite",
        ".acdd/code-map.sqlite",
    );
    match case {
        "commit_plumbing_after_ref" => {
            let base_head = current_head_commit(repo).expect("base");
            // allow-discard: failpoint child aborts inside commit_plumbing_after_ref or returns error
            let _ = create_scoped_commit_with_expected(
                &ScopedCommitReq {
                    worktree: repo.to_path_buf(),
                    run_id,
                    node_id: acdd_core::contracts::ids::NodeId::new("task:t1:deliver").unwrap(),
                    claim_revision: 1,
                    base_head,
                    admitted_scope: vec!["src/**".to_owned()],
                    path_policy: policy,
                    message: "failpoint commit".to_owned(),
                    allow_main: false,
                },
                None,
            );
        }
        "integrate_rebase_conflict" => {
            let target_wt = repo.join("run-wt");
            let source_wt = repo.join("task-wt");
            let accepted_tree = current_scope_tree(&source_wt, None, &policy).expect("accepted");
            // allow-discard: failpoint child aborts inside integrate_rebase_conflict or returns error
            let _ = integrate_task_branch(&IntegrateTaskReq {
                target_worktree: target_wt,
                source_worktree: Some(source_wt),
                source_branch: "task/fp".to_owned(),
                run_id,
                task_ref: TaskRef::new("t1").expect("t1"),
                accepted_tree,
                allow_main: false,
            });
        }
        "archive_after_commit" | "archive_after_write_no_commit" => {
            let should_commit = case == "archive_after_commit";
            let archive_md = "# Archived Failpoint Spec\n";
            let base_raw = std::env::var("ACDD_FAILPOINT_BASE").ok();
            let run_base_head = base_raw.map(|s| CommitOid::new(s).expect("oid"));
            // allow-discard: failpoint child aborts inside archive_spec_with_git or returns error
            let _ = archive_spec_with_git(&ArchiveCommitReq {
                worktree: repo.to_path_buf(),
                run_id,
                node_id: acdd_core::contracts::ids::NodeId::new("root:handoff").unwrap(),
                claim_revision: 1,
                run_base_head,
                spec_relpath: "docs/milestones/AC-FP.md".to_owned(),
                archive_relpath: "docs/milestones/archive/AC-FP.md".to_owned(),
                rendered_archive_markdown: archive_md.to_owned(),
                rendered_archive_digest: sha256_hex(archive_md.as_bytes()),
                should_commit,
                allow_main: false,
                commit_message: "archive failpoint".to_owned(),
            });
        }
        other => panic!("unknown failpoint child case '{other}'"),
    }
}

/// Crash-recovery matrix driven through `ACDD_FAILPOINT` child processes.
///
/// Failpoints fire only in builds with the `failpoints` feature, which the crate's
/// self dev-dependency enables for every `cargo test` build.
#[cfg(feature = "failpoints")]
#[test]
fn failpoint_crash_recovery_matrix() {
    use std::process::Command;
    const SELF_TEST: &str =
        "state_integration::git_ops::binary_and_failpoint::failpoint_crash_recovery_matrix";
    if let Ok(child_case) = std::env::var("ACDD_GIT_OPS_FAILPOINT_CHILD") {
        let repo =
            PathBuf::from(std::env::var("ACDD_FAILPOINT_REPO").expect("ACDD_FAILPOINT_REPO"));
        run_failpoint_child(&child_case, &repo);
        return;
    }

    let exe = std::env::current_exe().expect("current_exe");
    let run_id = RunId::new("run-fp-01").expect("run_id");
    let policy = WorkspacePathPolicy::new(
        [
            "docs/milestones/AC-FP.md".to_owned(),
            "docs/milestones/archive/AC-FP.md".to_owned(),
        ],
        ".acdd/state.sqlite",
        ".acdd/code-map.sqlite",
    );

    // 1. Commit crash recovery (plumbing after update-ref, external drift).
    {
        let (case, fp_spec) = (
            "commit_plumbing_after_ref",
            "git_commit_after_update_ref:exit",
        );
        let tmp = TempDir::new().expect("tempdir");
        let repo = tmp.path().join("repo");
        let base_head = init_test_repo(&repo);
        git_ok(&repo, &["checkout", "-b", "task/fp"]);
        fs::write(repo.join("src/lib.rs"), "pub fn fp() -> i32 { 42 }\n").expect("edit");

        let child = Command::new(&exe)
            .args(["--exact", SELF_TEST, "--quiet"])
            .env("TMPDIR", tmp.path())
            .env("ACDD_GIT_OPS_FAILPOINT_CHILD", case)
            .env("ACDD_FAILPOINT", fp_spec)
            .env("ACDD_FAILPOINT_REPO", &repo)
            .output()
            .expect("spawn failpoint child");
        assert!(!child.status.success(), "{case} child should crash");

        let crashed_head = current_head_commit(&repo).expect("crashed head");
        assert_ne!(crashed_head, base_head);

        // Retry create_scoped_commit_with_expected under repo.lock semantics -> idempotently recovers crashed commit.
        let retry = create_scoped_commit_with_expected(
            &ScopedCommitReq {
                worktree: repo.clone(),
                run_id: run_id.clone(),
                node_id: acdd_core::contracts::ids::NodeId::new("task:t1:deliver").unwrap(),
                claim_revision: 1,
                base_head: base_head.clone(),
                admitted_scope: vec!["src/**".to_owned()],
                path_policy: policy.clone(),
                message: "failpoint commit".to_owned(),
                allow_main: false,
            },
            None,
        )
        .expect("idempotent commit recovery");
        assert!(retry.recovered_idempotently, "{case}");
        assert_eq!(retry.committed_oid, Some(crashed_head));
        assert!(git_ok(&repo, &["status", "--porcelain"]).is_empty());

        // Unrelated external commit on top of base_head -> fail-closed EXTERNAL_GIT_DRIFT.
        fs::write(repo.join("README.md"), "# External Drift\n").expect("drift");
        git_ok(&repo, &["add", "README.md"]);
        git_ok(&repo, &["commit", "-m", "external drift"]);
        let drift_err = create_scoped_commit_with_expected(
            &ScopedCommitReq {
                worktree: repo,
                run_id: run_id.clone(),
                node_id: acdd_core::contracts::ids::NodeId::new("task:t1:deliver").unwrap(),
                claim_revision: 1,
                base_head,
                admitted_scope: vec!["src/**".to_owned()],
                path_policy: policy.clone(),
                message: "failpoint commit".to_owned(),
                allow_main: false,
            },
            None,
        )
        .expect_err("external drift expected");
        assert_eq!(drift_err.code, ErrorCode::ExternalGitDrift);
    }

    // 2. Dangling rebase-merge crash cleanup.
    {
        let case = "integrate_rebase_conflict";
        let tmp = TempDir::new().expect("tempdir");
        let primary = tmp.path().join("primary");
        let _ = init_test_repo(&primary);
        let run_wt = tmp.path().join("run-wt");
        let created_run = create_managed_worktree(
            &CreateWorktreeReq {
                primary_worktree: primary.clone(),
                worktree_path: run_wt,
                branch_name: "milestone/fp".to_owned(),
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
                branch_name: "task/fp".to_owned(),
                base_ref: "milestone/fp".to_owned(),
                copy_uncommitted_paths: vec![],
            },
            None,
        )
        .expect("task wt");

        fs::write(created_task.worktree.join("src/lib.rs"), "pub fn t() {}\n").expect("t");
        git_ok(&created_task.worktree, &["add", "src/lib.rs"]);
        git_ok(&created_task.worktree, &["commit", "-m", "task"]);

        fs::write(created_run.worktree.join("src/lib.rs"), "pub fn r() {}\n").expect("r");
        git_ok(&created_run.worktree, &["add", "src/lib.rs"]);
        git_ok(&created_run.worktree, &["commit", "-m", "run"]);

        let child = Command::new(&exe)
            .args(["--exact", SELF_TEST, "--quiet"])
            .env("TMPDIR", tmp.path())
            .env("ACDD_GIT_OPS_FAILPOINT_CHILD", case)
            .env("ACDD_FAILPOINT", "git_integrate_before_abort:exit")
            .env("ACDD_FAILPOINT_REPO", tmp.path())
            .output()
            .expect("spawn integrate child");
        assert!(!child.status.success(), "{case} child should crash");

        let gd = git_dir_path(&created_task.worktree);
        assert!(gd.join("rebase-merge").exists() || gd.join("rebase-apply").exists());
        assert!(abort_in_progress_git_ops(&created_task.worktree).expect("abort rebase"));
        assert!(git_ok(&created_run.worktree, &["status", "--porcelain"]).is_empty());
        assert!(git_ok(&created_task.worktree, &["status", "--porcelain"]).is_empty());
    }

    // 3. Archive crash retry matrix (after commit even with later commits in run_base_head..HEAD, and after write without commit).
    for (case, fp_spec, should_commit) in [
        ("archive_after_commit", "archive_after_commit:exit", true),
        (
            "archive_after_write_no_commit",
            "archive_after_write:exit",
            false,
        ),
    ] {
        let tmp = TempDir::new().expect("tempdir");
        let repo = tmp.path().join("repo");
        let run_base_head = init_test_repo(&repo);
        git_ok(&repo, &["checkout", "-b", "milestone/fp-arch"]);
        fs::create_dir_all(repo.join("docs/milestones")).expect("dir");
        fs::write(repo.join("docs/milestones/AC-FP.md"), "# Active FP\n").expect("spec");
        git_ok(&repo, &["add", "docs/milestones/AC-FP.md"]);
        git_ok(&repo, &["commit", "-m", "add spec"]);

        let child = Command::new(&exe)
            .args(["--exact", SELF_TEST, "--quiet"])
            .env("TMPDIR", tmp.path())
            .env("ACDD_GIT_OPS_FAILPOINT_CHILD", case)
            .env("ACDD_FAILPOINT", fp_spec)
            .env("ACDD_FAILPOINT_REPO", &repo)
            .env("ACDD_FAILPOINT_BASE", run_base_head.as_str())
            .output()
            .expect("spawn archive child");
        assert!(!child.status.success(), "{case} child should crash");

        // Spec still exists on disk because crash occurred before spec deletion.
        assert!(repo.join("docs/milestones/AC-FP.md").is_file());
        assert!(repo.join("docs/milestones/archive/AC-FP.md").is_file());

        let expected_oid = should_commit.then(|| current_head_commit(&repo).expect("arch oid"));
        if should_commit {
            // Even if a subsequent commit lands on top, run_base_head..HEAD finds the archive commit!
            fs::write(repo.join("README.md"), "# Later Commit\n").expect("later");
            git_ok(&repo, &["add", "README.md"]);
            git_ok(&repo, &["commit", "-m", "later commit on top"]);
        }

        let archive_md = "# Archived Failpoint Spec\n";
        let retry = archive_spec_with_git(&ArchiveCommitReq {
            worktree: repo.clone(),
            run_id: run_id.clone(),
            node_id: acdd_core::contracts::ids::NodeId::new("root:handoff").unwrap(),
            claim_revision: 1,
            run_base_head: Some(run_base_head),
            spec_relpath: "docs/milestones/AC-FP.md".to_owned(),
            archive_relpath: "docs/milestones/archive/AC-FP.md".to_owned(),
            rendered_archive_markdown: archive_md.to_owned(),
            rendered_archive_digest: sha256_hex(archive_md.as_bytes()),
            should_commit,
            allow_main: false,
            commit_message: "archive failpoint".to_owned(),
        })
        .expect("archive idempotent retry");
        assert!(retry.recovered_idempotently, "{case}");
        assert_eq!(retry.committed_oid, expected_oid);
        assert_eq!(
            repo.join("docs/milestones/AC-FP.md").exists(),
            !should_commit,
            "{case}"
        );
        assert!(repo.join("docs/milestones/archive/AC-FP.md").is_file());
    }
}
