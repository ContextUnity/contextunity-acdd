use super::*;

#[test]
fn worktree_layout_macos_var_symlink_and_snapshot_guards_matrix() {
    let tmp = TempDir::new().expect("tempdir");

    // 1. /var -> /private/var symlink alias + linked worktree git-common-dir resolution.
    let private_repo = tmp.path().join("private/var/repo");
    let _base_head = init_test_repo(&private_repo);
    #[cfg(unix)]
    let aliased_repo = {
        let alias_var = tmp.path().join("var");
        std::os::unix::fs::symlink(tmp.path().join("private/var"), &alias_var)
            .expect("symlink var");
        alias_var.join("repo")
    };
    #[cfg(not(unix))]
    let aliased_repo = private_repo.clone();

    assert_eq!(
        canonicalize_macos_var(&aliased_repo),
        private_repo.canonicalize().expect("canonical private repo")
    );
    let primary_layout = resolve_repo_layout(&aliased_repo).expect("primary layout");
    assert_eq!(
        primary_layout.primary_worktree,
        private_repo.canonicalize().expect("canonical")
    );
    assert_eq!(
        primary_layout.git_common_dir,
        primary_layout.primary_worktree.join(".git")
    );
    assert_eq!(
        primary_layout.repo_lock_path,
        primary_layout.git_common_dir.join("acdd/repo.lock")
    );

    // Create managed run worktree with uncommitted spec_path copied over.
    let run_id = RunId::new("run-wt-01").expect("run_id");
    fs::create_dir_all(private_repo.join("docs/milestones")).expect("docs dir");
    fs::write(
        private_repo.join("docs/milestones/AC-001.md"),
        "# Uncommitted Spec\n",
    )
    .expect("write spec");

    let wt_dir = tmp.path().join("private/var/worktrees/run-wt-01");
    let created_wt = create_managed_worktree(
        &CreateWorktreeReq {
            primary_worktree: aliased_repo.clone(),
            worktree_path: wt_dir.clone(),
            branch_name: "milestone/AC-001".to_owned(),
            base_ref: "main".to_owned(),
            copy_uncommitted_paths: vec!["docs/milestones/AC-001.md".to_owned()],
        },
        None,
    )
    .expect("create run worktree");
    assert!(created_wt
        .worktree
        .join("docs/milestones/AC-001.md")
        .is_file());

    let linked_layout = resolve_repo_layout(&created_wt.worktree).expect("linked layout");
    assert_eq!(
        (
            &linked_layout.primary_worktree,
            &linked_layout.git_common_dir,
            &linked_layout.repo_lock_path,
            &linked_layout.backup_lock_path,
            &linked_layout.traces_lock_path,
            &linked_layout.state_bak_path,
            &linked_layout.target_worktree,
        ),
        (
            &primary_layout.primary_worktree,
            &primary_layout.git_common_dir,
            &primary_layout.repo_lock_path,
            &primary_layout.backup_lock_path,
            &primary_layout.traces_lock_path,
            &primary_layout.state_bak_path,
            &created_wt.worktree,
        )
    );

    // 2. Scoped tree + InPlace vs Worktree diff.
    let policy = WorkspacePathPolicy::new(
        ["docs/milestones/AC-001.md".to_owned()],
        ".acdd/state.sqlite",
        ".acdd/code-map.sqlite",
    );
    fs::create_dir_all(created_wt.worktree.join(".acdd")).expect(".acdd");
    fs::write(created_wt.worktree.join(".acdd/state.sqlite"), "db-bytes").expect("db");

    let full_base_tree =
        current_scope_tree(&created_wt.worktree, None, &policy).expect("full base tree");
    let base_scope_tree =
        current_scope_tree(&created_wt.worktree, Some(&["src/**".to_owned()]), &policy)
            .expect("base scope tree");
    assert_ne!(full_base_tree, base_scope_tree);
    assert!(blob_oid_at(
        &created_wt.worktree,
        created_wt.head_commit.as_str(),
        "src/lib.rs"
    )
    .expect("blob check")
    .is_some());

    // Sequential in_place diff_scope_changed_paths ignores prior task's uncommitted changes in claim_tree.
    fs::write(created_wt.worktree.join("src/task_a.rs"), "pub fn a() {}\n").expect("task a");
    let wt_changed = diff_scope_changed_paths(
        &created_wt.worktree,
        IsolationMode::Worktree,
        Some(&created_wt.head_commit),
        None,
        &policy,
    )
    .expect("worktree diff");
    assert_eq!(wt_changed, vec!["src/task_a.rs".to_owned()]);

    let claim_tree_b =
        current_scope_tree(&created_wt.worktree, None, &policy).expect("claim tree b");
    fs::write(created_wt.worktree.join("src/task_b.rs"), "pub fn b() {}\n").expect("task b");
    let in_place_changed = diff_scope_changed_paths(
        &created_wt.worktree,
        IsolationMode::InPlace,
        None,
        Some(&claim_tree_b),
        &policy,
    )
    .expect("in_place diff");
    assert_eq!(in_place_changed, vec!["src/task_b.rs".to_owned()]);

    // 3. Table-driven binary / submodule / >16 MiB guards matrix under configured opt-in limits.
    let strict_policy = policy
        .clone()
        .with_snapshot_limits(Some(16 * 1024 * 1024), Some(BTreeSet::new()));
    enum GuardKind {
        Binary,
        Large,
        NestedGit,
    }
    let guard_cases = [
        ("binary", "src/evil.bin", GuardKind::Binary),
        ("gt_16mib", "src/huge.txt", GuardKind::Large),
        ("submodule", "src/nested_sub", GuardKind::NestedGit),
    ];
    for (label, rel, kind) in guard_cases {
        let p = created_wt.worktree.join(rel);
        match kind {
            GuardKind::Binary => {
                fs::write(&p, b"abc\x00def").expect("write binary");
            }
            GuardKind::Large => {
                let f = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&p)
                    .expect("create sparse");
                f.set_len(16 * 1024 * 1024 + 1).expect("set_len >16 MiB");
            }
            GuardKind::NestedGit => {
                fs::create_dir_all(&p).expect("nested dir");
                git_ok(&p, &["init"]);
                fs::write(p.join("x.txt"), "hi").expect("nested file");
            }
        }
        let err = current_scope_tree(
            &created_wt.worktree,
            Some(&["src/**".to_owned()]),
            &strict_policy,
        )
        .expect_err(&format!("guard {label} should fail"));
        assert_eq!(err.code, ErrorCode::ExternalGitDrift, "{label}: {err}");
        if p.is_dir() {
            fs::remove_dir_all(&p).expect("cleanup dir");
        } else {
            fs::remove_file(&p).expect("cleanup file");
        }
    }

    // 4. Cleanup run refs across primary + separate linked repo (including legacy v0.6.0 snapshot/keep refs) & remove worktree/branch.
    let linked_repo = tmp.path().join("linked-repo");
    let linked_head = init_test_repo(&linked_repo);
    git_ok(
        &created_wt.worktree,
        &[
            "update-ref",
            "refs/acdd/runs/run-wt-01/state",
            created_wt.head_commit.as_str(),
        ],
    );
    // Cleanup deletes this observed OID through update-ref's compare-and-delete form.
    git_ok(
        &created_wt.worktree,
        &[
            "update-ref",
            "refs/acdd/runs/run-wt-01/cas",
            created_wt.head_commit.as_str(),
        ],
    );
    git_ok(
        &created_wt.worktree,
        &[
            "update-ref",
            "refs/acdd/snapshots/run-wt-01/task-t1/pre",
            created_wt.head_commit.as_str(),
        ],
    );
    git_ok(
        &created_wt.worktree,
        &[
            "update-ref",
            "refs/acdd/keep/run-wt-01/k1",
            created_wt.head_commit.as_str(),
        ],
    );
    git_ok(
        &created_wt.worktree,
        &[
            "update-ref",
            "refs/acdd/snapshots/run-wt-02/state",
            created_wt.head_commit.as_str(),
        ],
    );
    git_ok(
        &linked_repo,
        &[
            "update-ref",
            "refs/acdd/runs/run-wt-01/state",
            linked_head.as_str(),
        ],
    );

    let cleaned = cleanup_run_refs(
        None,
        &[created_wt.worktree.clone(), linked_repo.clone()],
        &run_id,
    )
    .expect("cleanup refs");
    assert_eq!(cleaned.len(), 5);
    assert_eq!(
        git_ok(
            &private_repo,
            &["for-each-ref", "--format=%(refname)", "refs/acdd/"]
        )
        .trim(),
        "refs/acdd/snapshots/run-wt-02/state"
    );
    assert!(git_ok(&linked_repo, &["for-each-ref", "refs/acdd/"]).is_empty());

    remove_worktree_and_branch(
        &private_repo,
        Some(&created_wt.worktree),
        Some("milestone/AC-001"),
        true,
    )
    .expect("remove worktree and branch");
    assert!(!created_wt.worktree.exists());
}

#[test]
fn scoped_commit_plumbing_and_archive_matrix() {
    let tmp = TempDir::new().expect("tempdir");
    let repo = tmp.path().join("repo");
    let base_head = init_test_repo(&repo);
    let run_id = RunId::new("run-commit-01").expect("run_id");
    let policy = WorkspacePathPolicy::new(
        [
            "docs/milestones/AC-002.md".to_owned(),
            "docs/milestones/archive/AC-002.md".to_owned(),
        ],
        ".acdd/state.sqlite",
        ".acdd/code-map.sqlite",
    );

    // 1. MainBranchProtected on main (unless allow_main: true).
    fs::write(repo.join("src/lib.rs"), "pub fn base() -> i32 { 2 }\n").expect("edit");
    let protected_err = create_scoped_commit_with_expected(
        &ScopedCommitReq {
            worktree: repo.clone(),
            run_id: run_id.clone(),
            node_id: acdd_core::contracts::ids::NodeId::new("task:t1:deliver").unwrap(),
            claim_revision: 1,
            base_head: base_head.clone(),
            admitted_scope: vec!["src/**".to_owned()],
            path_policy: policy.clone(),
            message: "deliver t1".to_owned(),
            allow_main: false,
        },
        None,
    )
    .expect_err("main protected");
    assert_eq!(protected_err.code, ErrorCode::MainBranchProtected);

    // Switch to task branch for remaining commit checks.
    git_ok(&repo, &["checkout", "-b", "task/t1"]);
    // Dirty unrelated file out of scope: must NEVER be committed or staged!
    fs::write(repo.join("README.md"), "# Dirty Out Of Scope\n").expect("dirty readme");
    fs::write(repo.join("untracked_out.txt"), "keep out\n").expect("untracked");

    // 2. Plumbing commit bypasses mutating pre-commit hook and syncs .git/index only for committed paths.
    #[cfg(unix)]
    install_hook(
        &repo,
        "pre-commit",
        "#!/bin/sh\nblob=$(printf 'hooked' | git hash-object -w --stdin)\ngit update-index --add --cacheinfo 100644,\"$blob\",src/lib.rs\nexit 0\n",
    );

    let plumbing_resp = create_scoped_commit_with_expected(
        &ScopedCommitReq {
            worktree: repo.clone(),
            run_id: run_id.clone(),
            node_id: acdd_core::contracts::ids::NodeId::new("task:t1:deliver").unwrap(),
            claim_revision: 1,
            base_head: base_head.clone(),
            admitted_scope: vec!["src/**".to_owned()],
            path_policy: policy.clone(),
            message: "deliver t1 plumbing".to_owned(),
            allow_main: false,
        },
        None,
    )
    .expect("plumbing commit");
    let plumbing_oid = plumbing_resp.committed_oid.clone().expect("oid");
    assert!(!plumbing_resp.recovered_idempotently);
    assert_eq!(
        git_ok(&repo, &["show", &format!("{plumbing_oid}:src/lib.rs")]),
        "pub fn base() -> i32 { 2 }"
    );
    assert_eq!(
        git_ok(&repo, &["show", &format!("{plumbing_oid}:README.md")]),
        "# Test Repo"
    );
    let msg = git_ok(&repo, &["show", "-s", "--format=%B", plumbing_oid.as_str()]);
    assert!(msg.contains("Acdd-Claim: run-commit-01/task:t1:deliver/1"));
    // Default index synced for src/lib.rs, README.md still modified unstaged.
    let status = git_ok(&repo, &["status", "--porcelain"]);
    assert!(status.contains(" M README.md"), "status: {status}");
    assert!(!status.contains("M  src/lib.rs"), "status: {status}");

    // 3. Broad `**` scope never stages engine-managed spec/archive paths, and concurrent drift fails closed with TaskCandidateMismatch.
    fs::create_dir_all(repo.join("docs/milestones")).expect("mkdir");
    fs::write(
        repo.join("docs/milestones/AC-002.md"),
        "---\nid: AC-002\ntitle: S\nstatus: active\n---\n",
    )
    .expect("spec");
    fs::write(repo.join("src/broad.rs"), "pub fn broad() {}\n").expect("broad");
    let broad_tree = current_scope_tree(&repo, None, &policy).expect("broad tree");
    let broad_commit = create_scoped_commit_with_expected(
        &ScopedCommitReq {
            worktree: repo.clone(),
            run_id: run_id.clone(),
            node_id: acdd_core::contracts::ids::NodeId::new("task:t1:broad").unwrap(),
            claim_revision: 4,
            base_head: plumbing_oid,
            admitted_scope: vec!["**".to_owned()],
            path_policy: policy.clone(),
            message: "broad commit".to_owned(),
            allow_main: false,
        },
        Some(&broad_tree),
    )
    .expect("broad commit");
    let broad_oid = broad_commit.committed_oid.expect("broad oid");
    let tree = acdd_core::git::resolve_git_tree_oid(&repo, broad_oid.as_str()).unwrap();
    let expected = acdd_core::git::list_git_tree_entries_multi(&repo, "HEAD", &["src"]).unwrap();
    for reference in [tree.as_str(), broad_oid.as_str(), "HEAD"] {
        assert_eq!(
            acdd_core::git::list_git_tree_entries_multi(&repo, reference, &["src"]).unwrap(),
            expected
        );
    }
    for (reference, directory, code) in [
        ("-invalid", "src", ErrorCode::WorkflowSchemaInvalid),
        (tree.as_str(), "../src", ErrorCode::WorkflowSchemaInvalid),
        (
            "0000000000000000000000000000000000000000",
            "src",
            ErrorCode::ExternalGitDrift,
        ),
        ("missing-reference", "src", ErrorCode::ExternalGitDrift),
    ] {
        assert_eq!(
            acdd_core::git::list_git_tree_entries_multi(&repo, reference, &[directory])
                .unwrap_err()
                .code,
            code
        );
    }
    assert!(
        blob_oid_at(&repo, broad_oid.as_str(), "docs/milestones/AC-002.md")
            .expect("blob check")
            .is_none(),
        "broad `**` scope must never stage engine-managed spec path"
    );

    fs::write(
        repo.join("src/broad.rs"),
        "pub fn concurrently_edited() {}\n",
    )
    .expect("concurrent edit");
    let commit_mismatch = create_scoped_commit_with_expected(
        &ScopedCommitReq {
            worktree: repo.clone(),
            run_id: run_id.clone(),
            node_id: acdd_core::contracts::ids::NodeId::new("task:t1:drift").unwrap(),
            claim_revision: 5,
            base_head: broad_oid.clone(),
            admitted_scope: vec!["src/**".to_owned()],
            path_policy: policy.clone(),
            message: "stale commit".to_owned(),
            allow_main: false,
        },
        Some(&broad_tree),
    )
    .unwrap_err();
    assert_eq!(commit_mismatch.code, ErrorCode::TaskCandidateMismatch);
    assert_eq!(
        current_head_commit(&repo).expect("head unchanged"),
        broad_oid
    );

    // 4. Staged `git mv` rename + staged addition inside admitted scope commits identically to unstaged move,
    // while ignoring out-of-scope staged entries (`README.md`).
    git_ok(&repo, &["checkout", "--", "src/broad.rs"]);
    git_ok(&repo, &["mv", "src/broad.rs", "src/renamed.rs"]);
    fs::write(repo.join("src/staged_new.rs"), "pub fn staged_new() {}\n").expect("staged_new");
    git_ok(&repo, &["add", "src/staged_new.rs"]);
    fs::write(repo.join("README.md"), "# Staged Out Of Scope\n").expect("staged readme");
    git_ok(&repo, &["add", "README.md"]);
    let staged_scope_tree = current_scope_tree(&repo, Some(&["src/**".to_owned()]), &policy)
        .expect("staged scope tree");
    let mv_commit = create_scoped_commit_with_expected(
        &ScopedCommitReq {
            worktree: repo.clone(),
            run_id: run_id.clone(),
            node_id: acdd_core::contracts::ids::NodeId::new("task:t1:git-mv").unwrap(),
            claim_revision: 6,
            base_head: broad_oid.clone(),
            admitted_scope: vec!["src/**".to_owned()],
            path_policy: policy.clone(),
            message: "commit git mv rename".to_owned(),
            allow_main: false,
        },
        Some(&staged_scope_tree),
    )
    .expect("git mv staged rename must commit cleanly");
    let mv_oid = mv_commit.committed_oid.expect("mv oid");
    assert!(blob_oid_at(&repo, mv_oid.as_str(), "src/renamed.rs")
        .unwrap()
        .is_some());
    assert!(blob_oid_at(&repo, mv_oid.as_str(), "src/staged_new.rs")
        .unwrap()
        .is_some());
    assert!(blob_oid_at(&repo, mv_oid.as_str(), "src/broad.rs")
        .unwrap()
        .is_none());
    assert_eq!(
        git_ok(&repo, &["show", &format!("{mv_oid}:README.md")]),
        "# Dirty Out Of Scope"
    );

    // 5. Archive commit moves spec to archive/ cleanly even with pre-commit hook present,
    // and rewrites incoming links in archive/ siblings and tracked docs/ files.
    fs::create_dir_all(repo.join("docs/milestones/archive")).expect("mkdir archive");
    fs::create_dir_all(repo.join("docs/adr")).expect("mkdir adr");
    fs::write(
        repo.join("docs/milestones/archive/AR-008.md"),
        "Follow-up [AC-002](../AC-002.md) and old [code](../../../src/deleted.rs).\n",
    )
    .expect("archived sibling");
    fs::write(
        repo.join("docs/adr/0001.md"),
        "Tracked reference [AC-002](../milestones/AC-002.md).\n",
    )
    .expect("tracked adr");
    git_ok(
        &repo,
        &[
            "add",
            "docs/milestones/archive/AR-008.md",
            "docs/adr/0001.md",
        ],
    );
    git_ok(
        &repo,
        &["commit", "--no-verify", "-m", "seed archive link refs"],
    );
    let archive_md = "# Archived Spec\nSee [AR-008](archive/AR-008.md).\n";
    let arch_resp = archive_spec_with_git(&ArchiveCommitReq {
        worktree: repo.clone(),
        run_id,
        node_id: acdd_core::contracts::ids::NodeId::new("root:handoff").unwrap(),
        claim_revision: 1,
        run_base_head: Some(base_head),
        spec_relpath: "docs/milestones/AC-002.md".to_owned(),
        archive_relpath: "docs/milestones/archive/AC-002.md".to_owned(),
        rendered_archive_markdown: archive_md.to_owned(),
        rendered_archive_digest: sha256_hex(archive_md.as_bytes()),
        should_commit: true,
        allow_main: false,
        commit_message: "archive AC-002".to_owned(),
    })
    .expect("archive success");
    let arch_oid = arch_resp.committed_oid.expect("archive commit oid");
    assert!(!repo.join("docs/milestones/AC-002.md").exists());
    assert!(repo.join("docs/milestones/archive/AC-002.md").is_file());
    assert!(git_ok(
        &repo,
        &[
            "show",
            &format!("{arch_oid}:docs/milestones/archive/AC-002.md")
        ]
    )
    .contains("[AR-008](AR-008.md)"));
    assert_eq!(
        git_ok(
            &repo,
            &[
                "show",
                &format!("{arch_oid}:docs/milestones/archive/AR-008.md")
            ]
        ),
        "Follow-up [AC-002](AC-002.md) and old [code](../../../src/deleted.rs)."
    );
    assert_eq!(
        git_ok(&repo, &["show", &format!("{arch_oid}:docs/adr/0001.md")]),
        "Tracked reference [AC-002](../milestones/archive/AC-002.md)."
    );
}
