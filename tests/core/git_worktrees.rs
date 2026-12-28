//! `acdd_core::git` repository, worktree ownership, blob, and delta contracts over real Git repositories.

use crate::common::Workspace;
use acdd_core::git::{
    diff_worktree_file_against_rev, git_command, git_common_dir, git_stdout,
    list_owned_worktrees_info, primary_worktree_root, read_git_blob_utf8,
    read_git_blobs_at_paths_batch, read_git_blobs_utf8_batch, run_git_raw, scrub_git_env,
};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(repo: &Path, args: &[&str]) -> bool {
    git_command(repo, args).unwrap().status.success()
}

fn rev_parse(repo: &Path, spec: &str) -> String {
    git_stdout(repo, &["rev-parse", spec], "TEST_GIT_REV_PARSE").unwrap()
}

#[test]
fn git_common_dir_and_primary_worktree_resolve_in_repo_and_linked_worktree() {
    let workspace = Workspace::new();
    let base = workspace.root().to_path_buf();

    let repo = base.join("primary");
    std::fs::create_dir_all(&repo).unwrap();
    assert!(git(&repo, &["init"]));
    assert!(git(&repo, &["config", "user.email", "test@example.com"]));
    assert!(git(&repo, &["config", "user.name", "Test"]));
    std::fs::write(repo.join("README.md"), "hi\n").unwrap();
    assert!(git(&repo, &["add", "README.md"]));
    assert!(git(&repo, &["commit", "-m", "init"]));

    let wt = base.join("linked");
    assert!(git(
        &repo,
        &["worktree", "add", "-b", "wt-branch", wt.to_str().unwrap()],
    ));

    let can_repo = repo.canonicalize().unwrap();
    let can_wt = wt.canonicalize().unwrap();
    let orphan = base.join("orphan");
    assert!(git(
        &repo,
        &[
            "worktree",
            "add",
            "--orphan",
            "-b",
            "orphan-wt",
            orphan.to_str().unwrap()
        ],
    ));
    let can_orphan = orphan.canonicalize().unwrap();
    assert_eq!(git_common_dir(&repo).unwrap(), can_repo.join(".git"));
    assert_eq!(git_common_dir(&wt).unwrap(), can_repo.join(".git"));
    assert_eq!(git_common_dir(&orphan).unwrap(), can_repo.join(".git"));
    assert_eq!(primary_worktree_root(&repo), Some(can_repo.clone()));
    assert_eq!(primary_worktree_root(&wt), Some(can_repo.clone()));
    assert_eq!(primary_worktree_root(&orphan), Some(can_repo.clone()));
    assert_eq!(primary_worktree_root(&base), None);
    let wt_info = list_owned_worktrees_info(&repo).unwrap();
    assert!(wt_info
        .iter()
        .any(|w| w.path == can_repo && w.head.is_some()));
    assert!(wt_info
        .iter()
        .any(|w| w.path == can_wt && w.head.is_some() && w.branch.as_deref() == Some("wt-branch")));
    assert!(wt_info.iter().any(|w| w.path == can_orphan
        && w.head.is_none()
        && w.branch.as_deref() == Some("orphan-wt")));

    let hashed_output =
        run_git_raw(&repo, &["hash-object", "--stdin"], None, &[], Some(b"hi\n")).unwrap();
    assert!(hashed_output.status.success());
    let hashed = String::from_utf8_lossy(&hashed_output.stdout)
        .trim()
        .to_owned();
    assert_eq!(hashed.len(), 40);
    let mut cmd = Command::new("git");
    cmd.env("GIT_DIR", "/nonexistent");
    scrub_git_env(&mut cmd);
    assert!(cmd.get_envs().any(|(k, v)| k == "GIT_DIR" && v.is_none()));

    // Verify read_git_blob_utf8 across present, absent, non-blob, and invalid UTF-8 inputs.
    assert_eq!(
        read_git_blob_utf8(&repo, "HEAD", "README.md")
            .unwrap()
            .as_deref(),
        Some("hi\n")
    );
    assert_eq!(
        read_git_blob_utf8(&repo, "HEAD", "missing.txt").unwrap(),
        None
    );
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    std::fs::write(repo.join("sub/file.txt"), "one\ntwo\n").unwrap();
    std::fs::write(repo.join("bin.dat"), [0xff_u8, 0xfe, 0x00]).unwrap();
    assert!(git(&repo, &["add", "sub/file.txt", "bin.dat"]));
    assert!(git(&repo, &["commit", "-m", "add sub and bin"]));
    assert_eq!(read_git_blob_utf8(&repo, "HEAD", "sub").unwrap(), None);
    assert!(read_git_blob_utf8(&repo, "HEAD", "bin.dat").is_err());

    let blob = rev_parse(&repo, "HEAD:README.md");
    let binary = rev_parse(&repo, "HEAD:bin.dat");
    let tree = rev_parse(&repo, "HEAD^{tree}");
    let commit = rev_parse(&repo, "HEAD");
    let missing = "0000000000000000000000000000000000000000";
    let cases: &[(&[&str], bool)] = &[
        (&[&blob, missing, &tree, &commit, &blob], false),
        (&[], false),
        (&["not-hex"], true),
        (&[""], true),
        (&[&binary], true),
    ];
    let expected = read_git_blobs_utf8_batch(&repo, cases[0].0)
        .unwrap()
        .into_iter()
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        expected,
        vec![Some("hi\n".into()), None, None, None, Some("hi\n".into())]
    );
    let mixed = read_git_blobs_utf8_batch(&repo, &[&blob, &binary, &blob]).unwrap();
    assert_eq!(mixed[0].as_ref().unwrap().as_deref(), Some("hi\n"));
    assert!(mixed[1].is_err());
    assert_eq!(mixed[2].as_ref().unwrap().as_deref(), Some("hi\n"));
    let paths = read_git_blobs_at_paths_batch(
        &repo,
        &[
            ("HEAD", "README.md"),
            ("HEAD", "bin.dat"),
            ("HEAD", "missing"),
            ("HEAD", "../invalid"),
            ("HEAD", "README.md"),
        ],
        &[],
    )
    .unwrap();
    assert_eq!(paths[0].as_ref().unwrap().as_deref(), Some("hi\n"));
    assert!(paths[1].is_err());
    assert!(paths[2].as_ref().unwrap().is_none());
    assert!(paths[3].is_err());
    assert_eq!(paths[4].as_ref().unwrap().as_deref(), Some("hi\n"));
    // Objects of an unpublished candidate resolve only through the alternate-objects environment.
    let alt = repo.join("alt-objects");
    std::fs::create_dir_all(&alt).unwrap();
    let alt_dir = alt.to_str().unwrap();
    let write_alt = |args: &[&str], stdin: &[u8]| {
        let out = run_git_raw(
            &repo,
            args,
            None,
            &[("GIT_OBJECT_DIRECTORY", alt_dir)],
            Some(stdin),
        )
        .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let alt_blob = write_alt(&["hash-object", "-w", "--stdin"], b"alt\n");
    let alt_tree = write_alt(
        &["mktree"],
        format!("100644 blob {alt_blob}\talt.txt\n").as_bytes(),
    );
    let read_alt = |env: &[(&str, &str)]| {
        let mut blobs =
            read_git_blobs_at_paths_batch(&repo, &[(alt_tree.as_str(), "alt.txt")], env).unwrap();
        blobs.remove(0).unwrap()
    };
    assert_eq!(read_alt(&[]), None);
    assert_eq!(
        read_alt(&[("GIT_ALTERNATE_OBJECT_DIRECTORIES", alt_dir)]).as_deref(),
        Some("alt\n")
    );
    for (oids, expect_error) in cases {
        let batch: Result<Vec<_>> = read_git_blobs_utf8_batch(&repo, oids)
            .map_err(anyhow::Error::from)
            .and_then(|items| {
                items
                    .into_iter()
                    .map(|item| item.map_err(anyhow::Error::from))
                    .collect()
            });
        let individual: Result<Vec<_>> = oids
            .iter()
            .map(|oid| {
                read_git_blobs_utf8_batch(&repo, &[*oid])
                    .map_err(anyhow::Error::from)
                    .and_then(|mut items| items.remove(0).map_err(anyhow::Error::from))
            })
            .collect();
        assert_eq!(batch.is_err(), *expect_error, "{oids:?}");
        assert_eq!(individual.is_err(), *expect_error, "{oids:?}");
        if !expect_error {
            assert_eq!(batch.unwrap(), individual.unwrap(), "{oids:?}");
        }
    }
    let many = vec![blob.as_str(); 4096];
    assert_eq!(
        read_git_blobs_utf8_batch(&repo, &many).unwrap().len(),
        many.len()
    );

    // Verify diff_worktree_file_against_rev for tracked, untracked, pre-baseline untracked, deleted, and mode diffs.
    assert_eq!(
        diff_worktree_file_against_rev(&repo, "HEAD", "sub/file.txt", 3).unwrap(),
        ""
    );
    std::fs::write(repo.join("sub/file.txt"), "one\ntwo-edited\n").unwrap();
    let tracked_diff = diff_worktree_file_against_rev(&repo, "HEAD", "sub/file.txt", 3).unwrap();
    assert!(
        tracked_diff.contains("-two\n+two-edited\n"),
        "{tracked_diff}"
    );

    std::fs::write(repo.join("untracked.txt"), "fresh\n").unwrap();
    let untracked_diff = diff_worktree_file_against_rev(&repo, "HEAD", "untracked.txt", 3).unwrap();
    assert!(untracked_diff.contains("--- /dev/null"), "{untracked_diff}");
    assert!(untracked_diff.contains("+fresh\n"), "{untracked_diff}");

    let head_tree = rev_parse(&repo, "HEAD^{tree}");
    std::fs::remove_file(repo.join("sub/file.txt")).unwrap();
    let deleted_diff =
        diff_worktree_file_against_rev(&repo, &head_tree, "sub/file.txt", 3).unwrap();
    assert!(deleted_diff.contains("-one\n-two\n"), "{deleted_diff}");

    // Restore as untracked identical to baseline tree -> empty diff; mode change -> mode diff.
    assert!(git(&repo, &["rm", "--cached", "sub/file.txt"]));
    std::fs::write(repo.join("sub/file.txt"), "one\ntwo\n").unwrap();
    assert_eq!(
        diff_worktree_file_against_rev(&repo, &head_tree, "sub/file.txt", 3).unwrap(),
        ""
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let p = repo.join("sub/file.txt");
        let mut perms = std::fs::metadata(&p).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&p, perms).unwrap();
        let mode_only =
            diff_worktree_file_against_rev(&repo, &head_tree, "sub/file.txt", 3).unwrap();
        assert_eq!(
            mode_only.matches("old mode 100644").count(),
            1,
            "{mode_only}"
        );
        assert_eq!(
            mode_only.matches("new mode 100755").count(),
            1,
            "{mode_only}"
        );
    }

    // Preserve leading/trailing spaces in actual OS filenames while rejecting invalid delta paths.
    std::fs::create_dir_all(repo.join("src")).unwrap();
    let spaced_cases = [
        (
            "src/ leading.rs",
            "pub fn leading_space() -> i32 { 1 }\n",
            "pub fn leading_space() -> i32 { 2 }\n",
        ),
        (
            "src/leading.rs",
            "pub fn plain() -> i32 { 10 }\n",
            "pub fn plain() -> i32 { 20 }\n",
        ),
        (
            "src/trailing.rs ",
            "pub fn trailing_space() -> i32 { 3 }\n",
            "pub fn trailing_space() -> i32 { 4 }\n",
        ),
    ];
    for (rel, base_text, _) in spaced_cases {
        std::fs::write(repo.join(rel), base_text).unwrap();
        assert!(git(&repo, &["add", "--", rel]));
    }
    assert!(git(&repo, &["commit", "-m", "add spaced filenames"]));
    for (rel, _, live_text) in spaced_cases {
        std::fs::write(repo.join(rel), live_text).unwrap();
    }
    for (rel, expected_del, expected_add, forbidden) in [
        (
            "src/ leading.rs",
            "-pub fn leading_space() -> i32 { 1 }",
            "+pub fn leading_space() -> i32 { 2 }",
            "plain()",
        ),
        (
            "./src/ leading.rs",
            "-pub fn leading_space() -> i32 { 1 }",
            "+pub fn leading_space() -> i32 { 2 }",
            "plain()",
        ),
        (
            "src/leading.rs",
            "-pub fn plain() -> i32 { 10 }",
            "+pub fn plain() -> i32 { 20 }",
            "leading_space()",
        ),
        (
            "src/trailing.rs ",
            "-pub fn trailing_space() -> i32 { 3 }",
            "+pub fn trailing_space() -> i32 { 4 }",
            "plain()",
        ),
    ] {
        let diff = diff_worktree_file_against_rev(&repo, "HEAD", rel, 3).unwrap();
        assert!(diff.contains(expected_del), "{rel}: {diff}");
        assert!(diff.contains(expected_add), "{rel}: {diff}");
        assert!(
            !diff.contains(forbidden),
            "{rel} leaked neighbor diff: {diff}"
        );
    }
    for invalid in [
        "",
        ".",
        "./",
        "../escape.rs",
        "/abs.rs",
        "\\win.rs",
        "C:drive.rs",
        "bad\0.rs",
    ] {
        assert!(
            diff_worktree_file_against_rev(&repo, "HEAD", invalid, 3).is_err(),
            "expected invalid delta path '{invalid:?}' to error"
        );
    }
}

#[test]
fn list_owned_worktrees_info_rejects_swapped_worktrees() {
    let workspace = Workspace::new();
    let base = workspace.root().to_path_buf();
    let repo = base.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    assert!(git(&repo, &["init", "-b", "main"]));
    assert!(git(&repo, &["config", "user.name", "Test"]));
    assert!(git(&repo, &["config", "user.email", "test@example.com"]));
    assert!(git(&repo, &["config", "commit.gpgsign", "false"]));
    std::fs::write(repo.join("README.md"), "root\n").unwrap();
    assert!(git(&repo, &["add", "."]));
    assert!(git(&repo, &["commit", "-m", "init"]));

    let wt_a = base.join("wt-a");
    let wt_b = base.join("wt-b");
    let wt_detached = base.join("wt-detached");
    assert!(git(
        &repo,
        &["worktree", "add", "-b", "branch-a", wt_a.to_str().unwrap()]
    ));
    assert!(git(
        &repo,
        &["worktree", "add", "-b", "branch-b", wt_b.to_str().unwrap()]
    ));
    assert!(git(
        &repo,
        &["worktree", "add", "--detach", wt_detached.to_str().unwrap()]
    ));

    let repo_canon = repo.canonicalize().unwrap();
    let wt_a_canon = wt_a.canonicalize().unwrap();
    let wt_b_canon = wt_b.canonicalize().unwrap();
    let wt_detached_canon = wt_detached.canonicalize().unwrap();

    let listed = list_owned_worktrees_info(&repo_canon).unwrap();
    let by_path: std::collections::BTreeMap<_, _> = listed
        .iter()
        .map(|info| (info.path.clone(), info.branch.clone()))
        .collect();
    assert_eq!(by_path.get(&repo_canon), Some(&Some("main".to_owned())));
    assert_eq!(by_path.get(&wt_a_canon), Some(&Some("branch-a".to_owned())));
    assert_eq!(by_path.get(&wt_b_canon), Some(&Some("branch-b".to_owned())));
    assert_eq!(by_path.get(&wt_detached_canon), Some(&None));

    // Git-accepted tab whitespace in HEAD (`ref:\trefs/heads/<branch>`) remains owned.
    let wt_a_git_dir = PathBuf::from(
        git_stdout(
            &wt_a_canon,
            &["rev-parse", "--path-format=absolute", "--git-dir"],
            "TEST_GIT_DIR",
        )
        .unwrap(),
    );
    std::fs::write(wt_a_git_dir.join("HEAD"), b"ref:\trefs/heads/branch-a\n").unwrap();
    let tab_listed = list_owned_worktrees_info(&repo_canon).unwrap();
    let tab_branch = tab_listed
        .iter()
        .find(|info| info.path == wt_a_canon)
        .and_then(|info| info.branch.as_deref());
    assert_eq!(
        tab_branch,
        Some("branch-a"),
        "tab-delimited HEAD symbolic ref must stay owned"
    );

    // Swapping wt_a and wt_b on disk leaves Git's .git/worktrees/*/gitdir stale.
    let swap_tmp = base.join("wt-swap-tmp");
    std::fs::rename(&wt_a, &swap_tmp).unwrap();
    std::fs::rename(&wt_b, &wt_a).unwrap();
    std::fs::rename(&swap_tmp, &wt_b).unwrap();

    for query_root in [&repo_canon, &wt_a_canon, &wt_b_canon] {
        let after_swap = list_owned_worktrees_info(query_root).unwrap();
        let paths: std::collections::BTreeSet<_> =
            after_swap.into_iter().map(|info| info.path).collect();
        assert!(
            paths.contains(&repo_canon),
            "primary root must remain listed from {}",
            query_root.display()
        );
        assert!(
            paths.contains(&wt_detached_canon),
            "unswapped detached worktree must remain listed from {}",
            query_root.display()
        );
        assert!(
            !paths.contains(&wt_a_canon) && !paths.contains(&wt_b_canon),
            "swapped worktrees must be excluded from {}: {paths:?}",
            query_root.display()
        );
    }

    // Detached linked checkout whose `.git` file is repointed to `<primary>/.git`
    // must be rejected while intact detached checkout stays present.
    let wt_alias = base.join("wt-detached-alias");
    assert!(git(
        &repo,
        &["worktree", "add", "--detach", wt_alias.to_str().unwrap()]
    ));
    let wt_alias_canon = wt_alias.canonicalize().unwrap();
    assert!(git(&repo, &["checkout", "--detach", "HEAD"]));
    let primary_git = repo_canon.join(".git");
    std::fs::write(
        wt_alias_canon.join(".git"),
        format!("gitdir: {}\n", primary_git.display()),
    )
    .unwrap();
    let after_alias: std::collections::BTreeSet<_> = list_owned_worktrees_info(&repo_canon)
        .unwrap()
        .into_iter()
        .map(|info| info.path)
        .collect();
    assert!(after_alias.contains(&repo_canon));
    assert!(after_alias.contains(&wt_detached_canon));
    assert!(
        !after_alias.contains(&wt_alias_canon),
        "linked checkout repointed to primary .git must be rejected: {after_alias:?}"
    );

    // Replacing linked checkout `.git` with a symlink to `<primary>/.git` must not
    // misidentify the linked checkout as primary or pass `list_owned_worktrees_info`.
    #[cfg(unix)]
    {
        std::fs::remove_file(wt_alias_canon.join(".git")).unwrap();
        std::os::unix::fs::symlink(&primary_git, wt_alias_canon.join(".git")).unwrap();
        assert_eq!(
            primary_worktree_root(&wt_alias_canon),
            Some(repo_canon.clone()),
            "symlinked .git dir must resolve to primary root, not linked checkout"
        );
        let after_symlink: std::collections::BTreeSet<_> = list_owned_worktrees_info(&repo_canon)
            .unwrap()
            .into_iter()
            .map(|info| info.path)
            .collect();
        assert!(after_symlink.contains(&repo_canon));
        assert!(after_symlink.contains(&wt_detached_canon));
        assert!(
            !after_symlink.contains(&wt_alias_canon),
            "linked checkout with symlinked .git to primary must be rejected: {after_symlink:?}"
        );
    }

    // Trailing carriage return (`\r`) in Unix worktree directory name remains owned.
    #[cfg(unix)]
    {
        let wt_cr_src = base.join("wt-cr-src");
        assert!(git(
            &repo,
            &["worktree", "add", "--detach", wt_cr_src.to_str().unwrap()]
        ));
        let wt_cr_dst = base.join("wt-trailing-\r");
        let output = git_command(
            &repo,
            &[
                "worktree",
                "move",
                wt_cr_src.to_str().unwrap(),
                wt_cr_dst.to_str().unwrap(),
            ],
        )
        .unwrap();
        assert!(output.status.success());
        let wt_cr_canon = wt_cr_dst.canonicalize().unwrap();
        let after_cr: std::collections::BTreeSet<_> = list_owned_worktrees_info(&repo_canon)
            .unwrap()
            .into_iter()
            .map(|info| info.path)
            .collect();
        assert!(
            after_cr.contains(&wt_cr_canon),
            "moved worktree ending in CR must remain owned: {after_cr:?}"
        );
    }

    // Non-UTF-8 Unix worktree directory name (`0xFF`) remains owned after `git worktree move`.
    // macOS APFS rejects non-UTF-8 filenames with EILSEQ.
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::ffi::OsStrExt;
        let wt_raw_src = base.join("wt-raw-src");
        assert!(git(
            &repo,
            &["worktree", "add", "--detach", wt_raw_src.to_str().unwrap()]
        ));
        let wt_raw_dst = base.join(std::ffi::OsStr::from_bytes(b"wt-nonutf8-\xff"));
        let mut move_cmd = Command::new("git");
        move_cmd
            .current_dir(&repo)
            .arg("worktree")
            .arg("move")
            .arg(&wt_raw_src)
            .arg(&wt_raw_dst);
        scrub_git_env(&mut move_cmd);
        assert!(move_cmd.status().unwrap().success());
        let wt_raw_canon = wt_raw_dst.canonicalize().unwrap();
        let after_move: std::collections::BTreeSet<_> = list_owned_worktrees_info(&repo_canon)
            .unwrap()
            .into_iter()
            .map(|info| info.path)
            .collect();
        assert!(
            after_move.contains(&wt_raw_canon),
            "non-UTF-8 moved worktree must remain owned: {after_move:?}"
        );
    }
}

#[test]
fn git_worktree_facade_and_fake_clock_contracts() {
    use acdd_core::git::GitWorktree;
    use acdd_core::platform::clock::{Clock, FakeClock};

    let workspace = Workspace::new();
    let base = workspace.root().to_path_buf();
    let non_git = base.join("not-a-repo");
    std::fs::create_dir_all(&non_git).unwrap();
    assert!(GitWorktree::new(&non_git).head_oid().is_err());

    let repo = base.join("facade");
    std::fs::create_dir_all(&repo).unwrap();
    assert!(git(&repo, &["init"]));
    assert!(git(&repo, &["config", "user.email", "test@example.com"]));
    assert!(git(&repo, &["config", "user.name", "Test"]));
    assert!(git(&repo, &["config", "commit.gpgsign", "false"]));

    let wt = GitWorktree::new(&repo);
    assert_eq!(wt.head_oid().unwrap(), None);
    assert!(wt.resolve_commit("HEAD").is_err());

    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    assert!(git(&repo, &["add", "a.txt"]));
    assert!(git(&repo, &["commit", "-m", "first"]));
    let c1 = wt.resolve_commit("HEAD").unwrap();
    let t1 = wt.resolve_tree("HEAD").unwrap();
    assert_eq!(wt.head_oid().unwrap().as_ref(), Some(&c1));

    std::fs::write(repo.join("dir with space.txt"), "two\n").unwrap();
    assert!(git(&repo, &["add", "dir with space.txt"]));
    assert!(git(&repo, &["commit", "-m", "second"]));
    let t2 = wt.resolve_tree("HEAD").unwrap();

    let diff = wt
        .diff_z(
            t1.as_str(),
            t2.as_str(),
            &["--no-commit-id", "--name-only", "--no-renames", "-r"],
        )
        .unwrap();
    let paths: Vec<_> = diff
        .split(|b| *b == 0)
        .filter(|r| !r.is_empty())
        .map(|r| String::from_utf8_lossy(r).into_owned())
        .collect();
    assert_eq!(paths, vec!["dir with space.txt".to_owned()]);
    assert!(wt
        .list_owned_worktrees_info()
        .unwrap()
        .iter()
        .any(|info| info.head.as_deref() == Some(c1.as_str()) || info.head.is_some()));

    let clock = FakeClock::new(1_767_323_045_678);
    assert_eq!(clock.now_utc_iso_ms(), "2026-01-02T03:04:05.678Z");
    assert_eq!(clock.now_utc_compact(), "20260102030405");
    clock.advance_ms(2_000);
    assert_eq!(clock.unix_epoch_ms(), 1_767_323_047_678);
    assert_eq!(clock.now_utc_compact(), "20260102030407");
}
