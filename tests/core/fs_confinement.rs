//! `acdd_core::fs` confinement, atomic replace, and executable-identity contracts over real temporary directories.

use acdd_core::fs::{
    atomic::*, confined_dirs::*, confined_io::*, database_path::*, path_identity::*, temp::*,
    test_support, ExecutableDrift,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[cfg(unix)]
#[test]
fn test_confined_database_open_path_canonicalizes_parent_and_rejects_symlinks() {
    use std::os::unix::fs::symlink;

    let dir = ScopedTempDir::create("acdd_core_db_open").unwrap();
    let base = dir.path();
    let real_dir = base.join("real");
    fs::create_dir_all(&real_dir).unwrap();
    let db = real_dir.join("code-map.sqlite");
    fs::write(&db, b"sqlite").unwrap();

    let resolved = confined_database_open_path(&db).unwrap();
    assert_eq!(resolved, db);

    let symlink_file = base.join("alias.sqlite");
    symlink(&db, &symlink_file).unwrap();
    assert!(confined_database_open_path(&symlink_file).is_err());

    let symlink_dir = base.join("link_dir");
    symlink(&real_dir, &symlink_dir).unwrap();
    assert!(confined_database_open_path(&symlink_dir.join("code-map.sqlite")).is_err());

    check_ancestors_no_symlinks(base, Path::new("real/missing/state.sqlite")).unwrap();
    assert_eq!(
        check_ancestors_no_symlinks(base, Path::new("link_dir/state.sqlite"))
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidInput
    );
    assert_eq!(
        check_ancestors_no_symlinks(base, Path::new("../outside.sqlite"))
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidInput
    );
    // `check_git_entry_no_symlinks`: allows missing, dir, and regular-file `.git`; rejects symlink `.git` and symlink ancestor.
    check_git_entry_no_symlinks(&real_dir).unwrap();
    let wt_ptr = base.join("wt_ptr");
    fs::create_dir_all(&wt_ptr).unwrap();
    fs::write(wt_ptr.join(".git"), "gitdir: ../real/.git\n").unwrap();
    check_git_entry_no_symlinks(&wt_ptr).unwrap();
    let repo_dir = base.join("repo_dir");
    fs::create_dir_all(repo_dir.join(".git")).unwrap();
    check_git_entry_no_symlinks(&repo_dir).unwrap();
    let sym_git = base.join("sym_git");
    fs::create_dir_all(sym_git.join(".git.real")).unwrap();
    symlink(".git.real", sym_git.join(".git")).unwrap();
    assert_eq!(
        check_git_entry_no_symlinks(&sym_git).unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );
    assert_eq!(
        check_git_entry_no_symlinks(&symlink_dir)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidInput
    );
    let created_dir = ensure_confined_dir_all(base, Path::new("real/nested/logs")).unwrap();
    assert_eq!(created_dir, real_dir.join("nested/logs"));
    assert!(created_dir.is_dir());
    assert_eq!(
        ensure_confined_dir_all(base, Path::new("link_dir/escape"))
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidInput
    );
    assert_eq!(
        canonicalize_macos_var(&real_dir.join("missing.txt")),
        real_dir.join("missing.txt")
    );
}

#[cfg(unix)]
#[test]
fn test_checked_child_allows_uncanonicalized_root_and_rejects_child_symlinks() {
    use std::os::unix::fs::symlink;

    let dir = ScopedTempDir::create("acdd_core_checked_child").unwrap();
    let base = dir.path();
    let real_root = base.join("private_var/ws");
    fs::create_dir_all(real_root.join("src")).unwrap();
    fs::write(real_root.join("src/lib.rs"), b"pub fn ok() {}").unwrap();

    let alias_root = base.join("var_ws");
    symlink(&real_root, &alias_root).unwrap();
    assert_eq!(
        checked_child(&alias_root, Path::new("src/lib.rs")).unwrap(),
        alias_root.join("src/lib.rs")
    );

    let outside = base.join("outside.rs");
    fs::write(&outside, b"pub fn secret() {}").unwrap();
    symlink(&outside, real_root.join("src/escape.rs")).unwrap();
    assert!(checked_child(&alias_root, Path::new("src/escape.rs")).is_err());
}

#[cfg(unix)]
#[test]
fn test_atomic_replace_preserves_existing_permissions_and_applies_default_for_new() {
    use std::os::unix::fs::PermissionsExt;

    let dir = ScopedTempDir::create("acdd_core_atomic_replace").unwrap();
    let base = dir.path();

    let private_file = base.join("secret.md");
    fs::write(&private_file, b"v1").unwrap();
    fs::set_permissions(&private_file, fs::Permissions::from_mode(0o600)).unwrap();
    atomic_write_if(&private_file, b"v2", false, &|| Ok(true)).unwrap();
    assert_eq!(
        fs::metadata(&private_file).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let script_file = base.join("run.sh");
    fs::write(&script_file, b"#!/bin/sh\n").unwrap();
    fs::set_permissions(&script_file, fs::Permissions::from_mode(0o755)).unwrap();
    atomic_write_if(&script_file, b"#!/bin/sh\necho ok\n", false, &|| Ok(true)).unwrap();
    assert_eq!(
        fs::metadata(&script_file).unwrap().permissions().mode() & 0o777,
        0o755
    );

    let new_file = base.join("brand-new.md");
    atomic_write_if(&new_file, b"hello", false, &|| Ok(true)).unwrap();
    assert_eq!(fs::read(&new_file).unwrap(), b"hello");
}

#[cfg(unix)]
#[test]
fn test_same_filesystem_path_matches_absent_files_under_symlinked_ancestors() {
    use std::os::unix::fs::symlink;

    let dir = ScopedTempDir::create("acdd_core_same_fs").unwrap();
    let base = dir.path();
    let real_root = base.join("real");
    fs::create_dir_all(&real_root).unwrap();
    let alias_root = base.join("alias");
    symlink(&real_root, &alias_root).unwrap();

    let absent_real = real_root.join(".acdd/state.sqlite");
    let absent_alias = alias_root.join(".acdd/sub/../state.sqlite");
    assert!(same_filesystem_path(&absent_real, &absent_alias));

    let other_absent = alias_root.join(".acdd/code-map.sqlite");
    assert!(!same_filesystem_path(&absent_real, &other_absent));
}

#[test]
fn executable_identity_detects_replacement_missing_and_bound_launch_paths() {
    let dir = ScopedTempDir::create("acdd_bin_id").unwrap();
    let bin = dir.write_private_file("acdd-bin", b"version-1").unwrap();
    let captured = test_support::capture_executable_identity(&bin, &bin).unwrap();
    assert_eq!(
        captured.check_current(Some(&bin)).unwrap(),
        ExecutableDrift::Current
    );

    let backup = dir.path().join("acdd-bin.bak");
    let bound = test_support::bound_installed_path(
        &backup,
        &bin,
        Some(bin.as_os_str()),
        Some(dir.path()),
        None,
    )
    .unwrap();
    assert_eq!(bound, fs::canonicalize(&bin).unwrap());

    let unrelated = dir.path().join("other/fake");
    assert!(test_support::bound_installed_path(
        &bin,
        &bin,
        Some(unrelated.as_os_str()),
        Some(dir.path()),
        None,
    )
    .is_err());

    let same_dir_sibling = dir
        .write_private_file("unrelated-sibling", b"sibling")
        .unwrap();
    assert!(test_support::bound_installed_path(
        &bin,
        &bin,
        Some(same_dir_sibling.as_os_str()),
        Some(dir.path()),
        None,
    )
    .is_err());

    let replaced_distinct = dir
        .write_private_file("acdd-bin-v2", b"version-2-distinct")
        .unwrap();
    assert!(test_support::bound_installed_path(
        &backup,
        &bin,
        Some(replaced_distinct.as_os_str()),
        Some(dir.path()),
        None,
    )
    .is_err());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let non_exec_dir = dir.path().join("non-exec-path");
        fs::create_dir_all(&non_exec_dir).unwrap();
        let non_exec_bin = non_exec_dir.join("acdd-bin");
        fs::write(&non_exec_bin, b"not-executable").unwrap();
        let mut perms = fs::metadata(&bin).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin, perms).unwrap();
        let path_val = std::env::join_paths([
            PathBuf::new(),
            non_exec_dir.clone(),
            dir.path().to_path_buf(),
        ])
        .unwrap();
        let resolved_via_path = test_support::bound_installed_path(
            &bin,
            &bin,
            Some(std::ffi::OsStr::new("acdd-bin")),
            Some(&non_exec_dir),
            Some(path_val.as_os_str()),
        )
        .unwrap();
        assert_eq!(resolved_via_path, fs::canonicalize(&bin).unwrap());
    }

    std::fs::write(&bin, b"version-2").unwrap();
    assert_eq!(
        captured.check_current(Some(&bin)).unwrap(),
        ExecutableDrift::Replaced {
            live_path: bin.clone()
        }
    );

    std::fs::remove_file(&bin).unwrap();
    assert_eq!(
        captured.check_current(Some(&bin)).unwrap(),
        ExecutableDrift::Missing { live_path: bin }
    );
}

#[cfg(unix)]
#[test]
fn symlink_refusal_is_typed_and_independent_of_message_wording() {
    let dir = ScopedTempDir::create("acdd_core_symlink_signal").unwrap();
    fs::create_dir_all(dir.path().join("real")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("link")).unwrap();

    let refused = checked_child(dir.path(), Path::new("link/file.txt")).unwrap_err();
    assert!(is_symlink_error(&refused));
    let escaped = checked_child(dir.path(), Path::new("../escape")).unwrap_err();
    assert!(!is_symlink_error(&escaped));
    let lookalike = std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "path must not traverse a symlink",
    );
    assert!(!is_symlink_error(&lookalike));
}

#[cfg(unix)]
#[test]
fn confined_dir_reads_confined_files_and_rejects_escapes() {
    use acdd_core::fs::ConfinedDir;
    use std::io::Read;
    use std::os::unix::fs::symlink;

    let dir = ScopedTempDir::create("acdd_core_confined_dir").unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("docs/guide.md"), "# Guide\n").unwrap();
    let outside = dir.path().join("secret.md");
    fs::write(&outside, "secret").unwrap();
    symlink(&outside, root.join("docs/escape.md")).unwrap();

    // Non-directory and missing roots fail closed.
    assert!(ConfinedDir::open(root.join("docs/guide.md")).is_err());
    assert!(ConfinedDir::open(root.join("missing")).is_err());

    let confined = ConfinedDir::open(&root).unwrap();
    assert_eq!(confined.read_utf8("docs/guide.md").unwrap(), "# Guide\n");
    assert_eq!(confined.read_bytes("docs/guide.md").unwrap(), b"# Guide\n");
    let mut ro_buf = String::new();
    confined
        .open_ro("docs/guide.md")
        .unwrap()
        .read_to_string(&mut ro_buf)
        .unwrap();
    assert_eq!(ro_buf, "# Guide\n");

    for (rel, expect_symlink, label) in [
        ("docs/escape.md", true, "symlink escape"),
        ("../secret.md", false, "parent traversal"),
        ("/etc/hosts", false, "absolute path"),
        ("docs", false, "directory instead of regular file"),
    ] {
        let err = confined
            .read_utf8(rel)
            .expect_err(&format!("expected failure for {label}"));
        assert_eq!(
            is_symlink_error(&err),
            expect_symlink,
            "{label}: unexpected error {err}"
        );
    }
}

#[test]
fn nested_files_ignoring_for_globs_prunes_non_matching_subdirectories() {
    use acdd_core::fs::walk::{nested_files_ignoring_for_globs, WalkOptions};
    use acdd_core::path_policy::CompiledGlobSet;
    use std::collections::BTreeSet;

    let dir = ScopedTempDir::create("acdd_core_glob_walk_prune").unwrap();
    let ws = dir.path();
    fs::create_dir_all(ws.join("docs/adr/archive")).unwrap();
    fs::create_dir_all(ws.join("docs/guides")).unwrap();
    fs::write(ws.join("docs/adr/0001.md"), "# ADR\n").unwrap();
    fs::write(ws.join("docs/adr/archive/old.md"), "# Old\n").unwrap();
    fs::write(ws.join("docs/guides/intro.md"), "# Intro\n").unwrap();

    let collect = |root: &Path, patterns: &[&str]| {
        let mut rels: Vec<String> = nested_files_ignoring_for_globs(
            ws,
            root,
            WalkOptions::default(),
            BTreeSet::new(),
            CompiledGlobSet::new(patterns),
        )
        .filter_map(|p| {
            p.strip_prefix(ws)
                .ok()
                .map(|r| r.to_string_lossy().replace('\\', "/"))
        })
        .collect();
        rels.sort();
        rels
    };

    assert_eq!(
        collect(&ws.join("docs/adr"), &["docs/adr/*.md"]),
        vec!["docs/adr/0001.md"],
        "docs/adr/archive must be pruned during descent for docs/adr/*.md"
    );
    assert_eq!(
        collect(ws, &["docs/**/*.md"]),
        vec![
            "docs/adr/0001.md",
            "docs/adr/archive/old.md",
            "docs/guides/intro.md",
        ],
        "deep glob docs/**/*.md must preserve all descendants"
    );
}
