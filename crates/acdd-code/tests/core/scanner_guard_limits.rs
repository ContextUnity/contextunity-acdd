use crate::common::Workspace;
use acdd_code::pipeline as writer;
use acdd_code::scanner;
use rusqlite::Connection;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[test]
fn scanner_scope_and_limits_matrix() {
    let workspace = Workspace::new();
    workspace.write("repo1/.git/config", "");
    workspace.write("repo1/src/lib.py", "def a(): pass");
    workspace.write("repo2/.git/config", "");
    workspace.write("repo2/src/lib.py", "def b(): pass");
    for (root, allow_broad, manifest, expected_error) in [
        (
            Path::new("/"),
            false,
            false,
            Some("refusing to index filesystem root"),
        ),
        (Path::new("/"), true, false, None),
        (
            workspace.root(),
            false,
            false,
            Some("multi-repository container"),
        ),
        (workspace.root(), true, false, None),
        (workspace.root(), false, true, None),
    ] {
        if manifest {
            workspace.write("acdd.yaml", "limits:\n  allow_broad_root: true\n");
        }
        let result = acdd_core::config::paths::check_root_scope(root, allow_broad);
        if let Some(message) = expected_error {
            assert!(result.unwrap_err().to_string().contains(message));
        } else {
            result.unwrap();
        }
    }
    for repo in ["repo1", "repo2"] {
        fs::remove_dir_all(workspace.path(repo)).unwrap();
    }

    workspace.write(
        "acdd.yaml",
        r#"
limits:
  max_files: 50
  max_file_bytes: 1000
  max_total_bytes: 50000
  allow_broad_root: true
"#,
    );

    let adapter = scanner::load_adapter_with_lint(workspace.root(), None).unwrap();
    assert_eq!(adapter.limits.max_files, 50);
    assert_eq!(adapter.limits.max_file_bytes, 1000);
    assert_eq!(adapter.limits.max_total_bytes, 50000);
    assert!(adapter.limits.allow_broad_root);

    workspace.write(".git/config", "");

    enum Expected {
        Error(&'static str),
        SuccessFiles(usize),
        SuccessWithSkipped(usize, usize),
    }

    let large = "x = 1\n".repeat(50);
    let boundary =
        "x".repeat(usize::try_from(acdd_core::config::constants::DEFAULT_MAX_FILE_BYTES).unwrap());
    let oversized = format!("{boundary}x");
    let byte_files = [
        ("src/large.py", large.as_str()),
        ("src/small.py", "x = 1\n"),
    ];
    let boundary_files = [("src/boundary.py", boundary.as_str())];
    let oversized_files = [("src/oversized.py", oversized.as_str())];
    let cases = [
        ("configured byte limit", "limits:\n  max_file_bytes: 100\n", &byte_files[..], Expected::SuccessWithSkipped(1, 1)),
        ("default byte boundary", "limits:\n  max_file_bytes: 5242880\n  max_total_bytes: 6000000\n  allow_broad_root: true\n", &boundary_files[..], Expected::SuccessFiles(1)),
        ("one byte over", "limits:\n  max_file_bytes: 5242880\n  max_total_bytes: 6000000\n  allow_broad_root: true\n", &oversized_files[..], Expected::SuccessWithSkipped(0, 1)),
        (
            "configured file count limit",
            "limits:\n  max_files: 2\n  allow_broad_root: true\n",
            &[
                ("src/a.py", "x = 1\n"),
                ("src/b.py", "x = 1\n"),
                ("src/c.py", "x = 1\n"),
            ][..],
            Expected::Error("workspace exceeds file limit"),
        ),
        (
            "aggregate byte limit",
            "limits:\n  max_total_bytes: 6\n  allow_broad_root: true\n",
            &[("src/a.py", "abc\n"), ("src/b.py", "def\n")][..],
            Expected::Error("workspace exceeds total byte limit"),
        ),
        (
            "file count limit ignores unrecognized files",
            "limits:\n  max_files: 2\n  allow_broad_root: true\n",
            &[
                ("src/a.py", "x = 1\n"),
                ("src/b.py", "y = 2\n"),
                ("notes.txt", "not indexed\n"),
            ][..],
            Expected::SuccessFiles(2),
        ),
    ];

    for (name, config, files, expected) in cases {
        crate::common::remove_dir_all_if_exists(workspace.path("src"));
        crate::common::remove_file_if_exists(workspace.path("notes.txt"));
        workspace.write("acdd.yaml", config);
        for &(file_path, content) in files {
            workspace.write(file_path, content);
        }

        let canonical = scanner::canonical_root(workspace.root()).unwrap();
        let adapter = scanner::load_adapter_with_lint(&canonical, None).unwrap();
        match (scanner::scan_with_adapter(&canonical, &adapter), expected) {
            (Err(err), Expected::Error(expected_msg)) => {
                assert!(
                    err.to_string().contains(expected_msg),
                    "{name}: expected error containing '{expected_msg}', got: {err}"
                );
            }
            (Ok(report), Expected::SuccessFiles(expected_count)) => {
                assert_eq!(
                    report.files, expected_count,
                    "{name}: expected {expected_count} files, got {}",
                    report.files
                );
            }
            (Ok(report), Expected::SuccessWithSkipped(expected_count, expected_skipped)) => {
                assert_eq!(
                    report.files, expected_count,
                    "{name}: indexed count mismatch"
                );
                assert_eq!(
                    report.skipped.len(),
                    expected_skipped,
                    "{name}: skipped count mismatch"
                );
                assert_eq!(
                    report.skipped[0].reason,
                    acdd_core::contracts::facts::AdmissionSkipReason::Oversized
                );
            }
            (result, _) => {
                panic!("{name}: unexpected result: {result:?}");
            }
        }
    }
    fs::remove_dir_all(workspace.path("src")).unwrap();
    fs::remove_file(workspace.path("acdd.yaml")).unwrap();

    workspace.write(".git/config", "");
    let source = workspace.root().join("src");
    fs::create_dir_all(&source).unwrap();
    let mut created_paths = 0;
    for group_start in (0..=acdd_core::config::constants::DEFAULT_MAX_FILES).step_by(100) {
        let group_end =
            (group_start + 100).min(acdd_core::config::constants::DEFAULT_MAX_FILES + 1);
        let seed = workspace
            .root()
            .join(format!(".file-limit-seed-{group_start}.data"));
        fs::write(&seed, "x=1\n").unwrap();
        for index in group_start..group_end {
            // Distinct directory entries share fixture bytes in bounded groups.
            let path = source.join(format!("file_{index}.py"));
            match fs::hard_link(&seed, &path) {
                Ok(()) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
                    ) =>
                {
                    fs::write(path, "x=1\n").unwrap();
                }
                Err(error) => panic!("create distinct scanner fixture path: {error}"),
            }
            created_paths += 1;
        }
        fs::remove_file(seed).unwrap();
    }

    assert_eq!(acdd_core::config::constants::DEFAULT_MAX_FILES, 100_000);
    assert_eq!(created_paths, 100_001);
    assert_eq!(
        created_paths,
        acdd_core::config::constants::DEFAULT_MAX_FILES + 1
    );
    let canonical = scanner::canonical_root(workspace.root()).unwrap();
    let default_adapter = scanner::load_adapter_with_lint(&canonical, None).unwrap();
    let error = scanner::scan_with_adapter(&canonical, &default_adapter)
        .map(|report| report.files)
        .expect_err("one path beyond the default limit must be rejected");
    let msg = error.to_string();
    let prefix = "workspace exceeds file limit (100001 > max_files 100000) at src/";
    assert!(msg.starts_with(prefix) && msg.len() > prefix.len(), "{msg}");
    fs::remove_dir_all(workspace.path("src")).unwrap();

    workspace.write("src/main.py", "def source(): pass\n");
    workspace.write("src/build_helpers.py", "def source(): pass\n");
    for directory in [
        ".git",
        ".acdd",
        ".venv",
        "vendor",
        "target",
        "node_modules",
        "build",
        "dist",
        "coverage",
        ".cache",
        ".next",
        ".nuxt",
        ".svelte-kit",
        ".pytest_cache",
        ".mypy_cache",
        ".ruff_cache",
        ".gradle",
        "__pycache__",
    ] {
        workspace.write(format!("{directory}/generated.py"), "def source(): pass\n");
    }

    let canonical = scanner::canonical_root(workspace.root()).unwrap();
    let adapter = scanner::load_adapter_with_lint(&canonical, None).unwrap();
    let report = scanner::scan_with_adapter(&canonical, &adapter).unwrap();
    let scanner::ColdScanResult {
        candidates: collected,
        skipped: _,
        dependency_manifests: manifests,
        report: collected_report,
    } = scanner::collect_for_build(workspace.root(), &adapter).unwrap();
    assert_eq!(collected.len(), collected_report.files);
    assert_eq!(
        manifests,
        scanner::dependency_manifests_for_build(workspace.root(), &adapter).unwrap()
    );
    let paths: Vec<_> = report
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(paths, ["src/build_helpers.py", "src/main.py"]);

    let budget = acdd_core::platform::sys::memory_budget_bytes();
    assert!(
        (64 * 1024 * 1024..=16 * 1024 * 1024 * 1024).contains(&budget),
        "budget must retain its 64 MiB floor and 16 GiB cap"
    );
}

#[test]
fn scanner_delta_policy_matrix() {
    let workspace = Workspace::new();
    workspace.write("repo-a/.git/config", "");
    workspace.write("repo-b/.git/config", "");
    let database = workspace.path(".acdd/code-map.sqlite");
    let adapter = workspace.path("adapter.yaml");
    for (name, limits, stale, expected_error) in [
        (
            "file bytes",
            "  max_file_bytes: 3\n  max_files: 10\n  max_total_bytes: 100000\n",
            false,
            None::<&str>,
        ),
        ("broad root", "", false, None),
        ("stale explicit policy", "", true, None),
    ] {
        workspace.write("repo-a/src/a.py", "x");
        workspace.write("repo-b/src/b.py", "y");
        workspace.write(
            "adapter.yaml",
            &format!(
                "roots: [repo-a/src, repo-b/src]\nlimits:\n  allow_broad_root: true\n{limits}"
            ),
        );
        writer::build(workspace.root(), &database, Some(&adapter)).unwrap();
        let conn = Connection::open(&database).unwrap();
        let previous_digest: String = conn
            .query_row(
                "SELECT digest FROM source_inventory WHERE path='repo-a/src/a.py'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        if stale {
            let raw: String = conn
                .query_row(
                    "SELECT value FROM metadata WHERE key='adapter'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            let mut policy: serde_json::Value = serde_json::from_str(&raw).unwrap();
            assert!(policy.as_object_mut().unwrap().remove("limits").is_some());
            conn.execute(
                "UPDATE metadata SET value=?1 WHERE key='adapter'",
                [policy.to_string()],
            )
            .unwrap();
            conn.execute(
                "UPDATE metadata SET value='13' WHERE key='schema_version'",
                [],
            )
            .unwrap();
        }
        drop(conn);
        workspace.write("repo-a/src/a.py", "x = 3\n");
        let result = writer::delta_with_selection(
            workspace.root(),
            &database,
            &[PathBuf::from("repo-a/src/a.py")],
            None,
        );
        if let Some(message) = expected_error {
            let error = result.unwrap_err();
            assert!(error.to_string().contains(message), "{name}: {error:#}");
        } else {
            result.unwrap();
            let conn = Connection::open(&database).unwrap();
            let digest: String = conn
                .query_row(
                    "SELECT digest FROM source_inventory WHERE path='repo-a/src/a.py'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_ne!(digest, previous_digest, "{name}");
            let version: String = conn
                .query_row(
                    "SELECT value FROM metadata WHERE key='schema_version'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(
                version.parse::<u32>().ok(),
                Some(acdd_core::config::ENGINE_SCHEMA_VERSION)
            );
            let raw: String = conn
                .query_row(
                    "SELECT value FROM metadata WHERE key='adapter'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            let policy: serde_json::Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(policy["adapter_path"], "adapter.yaml");
            assert_eq!(policy["limits"]["allow_broad_root"], true);
        }
    }
}

#[test]
fn resolve_file_path_handles_dot_slash_and_absolute_paths() {
    let workspace = Workspace::new();
    workspace.write("test.rs", "pub fn test() {}");
    let temp_dir = workspace.canonical_root();
    let file_path = temp_dir.join("test.rs");

    let adapter = acdd_core::config::Adapter {
        roots: vec![temp_dir.clone()],
        ..Default::default()
    };

    // 1. Plain relative
    let resolved = acdd_core::config::resolve_file_path(&temp_dir, &adapter, "test.rs").unwrap();
    assert_eq!(resolved, file_path);

    // 2. Leading ./
    let resolved = acdd_core::config::resolve_file_path(&temp_dir, &adapter, "./test.rs").unwrap();
    assert_eq!(resolved, file_path);

    // 3. Absolute path inside root
    let resolved =
        acdd_core::config::resolve_file_path(&temp_dir, &adapter, file_path.to_str().unwrap())
            .unwrap();
    assert_eq!(resolved, file_path);

    // 4. Absolute path outside root
    let outside = std::env::temp_dir().join("some_outside_file_123.rs");
    let err = acdd_core::config::resolve_file_path(&temp_dir, &adapter, outside.to_str().unwrap())
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn check_root_scope_rejects_system_and_macos_private_roots_but_allows_projects() {
    for system in [
        "/var",
        "/tmp",
        "/etc",
        "/private/var",
        "/private/tmp",
        "/private/etc",
    ] {
        let err = acdd_core::config::check_root_scope(Path::new(system), false).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{system}");
    }

    let workspace = Workspace::new();
    workspace.write("Cargo.toml", "[package]\nname = \"ok\"\n");
    assert!(acdd_core::config::check_root_scope(&workspace.canonical_root(), false).is_ok());
}

#[test]
fn exact_path_requires_reported_component_spelling() {
    let workspace = Workspace::new();
    workspace.write("Parent/Foo.rs", "");
    let root = workspace.canonical_root();
    let adapter = scanner::load_adapter_with_lint(&root, None).unwrap();
    let exists = |path: &str| {
        scanner::exact_paths_exist(&root, &adapter, [path])
            .unwrap()
            .contains(path)
    };
    assert!(exists("Parent/Foo.rs"));
    assert!(!exists("parent/Foo.rs"));
    assert!(!exists("Parent/foo.rs"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        workspace.write("Foo.rs", "pub fn source() {}\n");
        fs::hard_link(root.join("Foo.rs"), root.join("other.rs")).unwrap();
        assert_eq!(
            fs::metadata(root.join("Foo.rs")).unwrap().ino(),
            fs::metadata(root.join("other.rs")).unwrap().ino()
        );
        assert!(exists("Foo.rs"));
        assert!(exists("other.rs"));
        assert!(!exists("foo.rs"));
    }
}

#[test]
fn watched_inventory_entries() {
    let workspace = Workspace::new();
    workspace.write("notes.txt", "excluded");
    workspace.write("acdd.yaml", "ignore: [ignored.rs]\n");
    workspace.write("ignored.rs", "pub fn ignored() {}\n");
    let root = workspace.canonical_root();
    let adapter = scanner::load_adapter_with_lint(&root, None).unwrap();
    for (case_id, paths, rejected_key) in [
        (
            "watched_excluded_entries_are_collected_by_inventory_walk",
            vec!["notes.txt", "ignored.rs"],
            None::<&str>,
        ),
        #[cfg(unix)]
        (
            "watched_symlink_is_rejected_with_its_key",
            vec!["leaf.rs"],
            Some("leaf.rs"),
        ),
    ] {
        #[cfg(unix)]
        if rejected_key.is_some() {
            workspace.write("target.rs", "pub fn target() {}\n");
            std::os::unix::fs::symlink(root.join("target.rs"), root.join("leaf.rs")).unwrap();
        }
        let watched = paths.into_iter().map(str::to_owned).collect();
        let result = scanner::scan_reusing_watching(&root, &adapter, &[], &watched);
        if let Some(key) = rejected_key {
            let err = result.unwrap_err();
            assert!(err.to_string().contains(key), "{case_id}: {err}");
        } else {
            assert_eq!(result.unwrap().matched_excluded, watched, "{case_id}");
        }
    }
}

#[test]
fn build_scan_excludes_ignored_manifests_from_source_root_ancestors() {
    let workspace = Workspace::new();
    workspace.write(
        "acdd.yaml",
        "roots: [packages/pkg/src]\nignore: [package.json]\n",
    );
    workspace.write("packages/pkg/package.json", "{}");
    workspace.write("packages/package.json", "{}");
    workspace.write("packages/pyproject.toml", "[project]\nname='kept'\n");
    workspace.write("packages/pkg/src/index.ts", "export const value = 1;\n");

    let root = workspace.canonical_root();
    let adapter = scanner::load_adapter_with_lint(&root, None).unwrap();
    let manifests = scanner::dependency_manifests_for_build(&root, &adapter).unwrap();

    assert!(
        manifests
            .iter()
            .any(|path| path.ends_with("packages/pyproject.toml")),
        "ancestor traversal should retain an eligible manifest: {manifests:?}"
    );
    assert!(
        manifests
            .iter()
            .all(|path| path.file_name().is_none_or(|name| name != "package.json")),
        "ignored basenames must be excluded at every source-root ancestor: {manifests:?}"
    );
}

#[test]
fn scan_respects_modules_code_and_docs_flags() {
    let workspace = Workspace::new();
    workspace.write("src/lib.rs", "pub fn alpha() {}\n");
    workspace.write("docs/guide.md", "# Guide\n");
    let root = workspace.canonical_root();

    for (cfg_yaml, expect_code, expect_docs) in [
        ("modules:\n  code: true\n  docs: false\n", true, false),
        ("modules:\n  code: false\n  docs: true\n", false, true),
        ("modules:\n  code: false\n  docs: false\n", false, false),
    ] {
        workspace.write("acdd.yaml", cfg_yaml);
        let adapter = scanner::load_adapter_with_lint(&root, None).unwrap();
        let report = scanner::scan_with_adapter(&root, &adapter).unwrap();
        let has_code = report.entries.iter().any(|e| !e.is_doc);
        let has_docs = report.entries.iter().any(|e| e.is_doc);
        assert_eq!(
            (has_code, has_docs),
            (expect_code, expect_docs),
            "{cfg_yaml}"
        );
    }
}

#[test]
fn workspace_root_markers_are_registered_manifests_that_detect_any_ecosystem_root() {
    let workspace = Workspace::new();
    workspace.write("repo1/.git/config", "");
    workspace.write("repo2/.git/config", "");
    for name in acdd_core::config::constants::WORKSPACE_MANIFEST_NAMES {
        assert!(
            acdd_code::languages::dependency_registry::is_dependency_manifest_filename(name),
            "{name} must match a registered manifest parser"
        );
        assert!(acdd_core::config::paths::check_root_scope(workspace.root(), false).is_err());
        workspace.write(name, "");
        acdd_core::config::paths::check_root_scope(workspace.root(), false).unwrap();
        workspace.remove(name);
    }
}

#[test]
fn walk_policy_enters_explicit_dotdir_root_and_prunes_nested_ephemeral_dirs() {
    let workspace = Workspace::new();
    for path in [
        ".acdd/memories/a.md",
        ".acdd/run/skip.md",
        ".acdd/tmp/skip.md",
        ".acdd/extraction-cache/skip.md",
        "build/skip.md",
    ] {
        workspace.write(path, "x\n");
    }
    let ignored = std::collections::BTreeSet::from(["build".to_owned(), ".acdd".to_owned()]);
    let names = |root: PathBuf| {
        let mut found: Vec<String> = scanner::workspace_files_ignoring(
            &root,
            scanner::WalkOptions::default(),
            ignored.clone(),
        )
        .map(|path| {
            path.strip_prefix(workspace.root())
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
        found.sort();
        found
    };
    // The explicitly targeted `.acdd` root is entered; its ephemeral children stay pruned.
    assert_eq!(names(workspace.path(".acdd")), [".acdd/memories/a.md"]);
    // From the workspace root `.acdd` stays enterable while `build` is pruned.
    assert_eq!(
        names(workspace.root().to_path_buf()),
        [".acdd/memories/a.md"]
    );
}

#[test]
fn graceful_skip_persists_filters_duplicates_and_matches_cold_delta_merkle() {
    let workspace = Workspace::new();
    workspace.write(".git/config", "");
    workspace.write(
        "acdd.yaml",
        "limits:\n  max_file_bytes: 64\n  max_total_bytes: 1000\n  allow_broad_root: true\n",
    );
    workspace.write("src/ok.py", "def ok():\n    return 1\n");
    workspace.write("src/big_a.py", &"x = 1\n".repeat(20));
    workspace.write("src/big_b.py", &"y = 2\n".repeat(25));
    let db = workspace.path(".acdd/code-map.sqlite");
    let cold_report = writer::build(workspace.root(), &db, None).unwrap();
    let cold_root = cold_report.output_root.clone();

    let reader = acdd_code::reader::codemap::CodeMapReader::open(&db, workspace.root()).unwrap();
    let skipped = reader.skipped_files().unwrap();
    drop(reader);
    let conn = Connection::open(&db).unwrap();
    assert_eq!(skipped.len(), 2);
    assert_eq!(skipped[0].path, "src/big_a.py");
    assert_eq!(skipped[1].path, "src/big_b.py");

    let page = acdd_core::response::QueryOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        None,
        0,
        None,
        None,
    )
    .unwrap();
    let overview = acdd_code::reader::codemap::search::overview_with_options(
        &conn,
        &acdd_code::store::reader::OverviewOptions {
            page: &page,
            aspects: None,
            lint: None,
        },
    )
    .unwrap();
    assert_eq!(overview["counts"]["files"], 1);
    assert_eq!(overview["skipped_files"]["total"], 2);
    assert_eq!(
        overview["skipped_files"]["largest"][0]["path"],
        "src/big_b.py"
    );

    // Two skipped files with empty digests must produce zero false file duplicates.
    let dups = acdd_code::spectrum::traversal::duplicates_paged(
        &conn,
        None,
        None,
        Some("file"),
        None,
        &page,
    )
    .unwrap();
    assert_eq!(dups["total_duplicate_groups"], 0);
    drop(conn);

    // Shrink one skipped file below max_file_bytes; delta must match a fresh cold build Merkle root.
    workspace.write("src/big_a.py", "def shrunk():\n    return 2\n");
    let delta_report = writer::delta_with_selection(
        workspace.root(),
        &db,
        &[PathBuf::from("src/big_a.py")],
        None,
    )
    .unwrap();
    let delta_root = serde_json::to_value(&delta_report).unwrap()["output_root"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(delta_root, cold_root);

    let fresh_db = workspace.path(".acdd/fresh.sqlite");
    let fresh_report = writer::build(workspace.root(), &fresh_db, None).unwrap();
    assert_eq!(delta_root, fresh_report.output_root);

    // Pure skip-only delta fast path: add a new oversized file; must skip frontier/hydration.
    workspace.write("src/big_c.py", &"z = 3\n".repeat(25));
    let skip_only = writer::delta_with_selection(
        workspace.root(),
        &db,
        &[PathBuf::from("src/big_c.py")],
        None,
    )
    .unwrap();
    let skip_only_val = serde_json::to_value(&skip_only).unwrap();
    assert_eq!(skip_only_val["affected_owners"], 0);
    assert_eq!(skip_only_val["reparsed_files"], 0);
    let fresh_skip_db = workspace.path(".acdd/fresh_skip.sqlite");
    let fresh_skip = writer::build(workspace.root(), &fresh_skip_db, None).unwrap();
    assert_eq!(fresh_skip.cleanup_error, None);
    assert_eq!(
        skip_only_val["output_root"].as_str(),
        Some(fresh_skip.output_root.as_str())
    );

    // Binary (NUL + invalid UTF-8) files are skipped cleanly in both cold and delta.
    fs::write(workspace.path("src/nul.js"), b"const a = 1;\0").unwrap();
    fs::write(workspace.path("src/bad_utf8.py"), b"\xff\xfe\xfd").unwrap();
    let bin_db = workspace.path(".acdd/bin.sqlite");
    writer::build(workspace.root(), &bin_db, None).unwrap();
    let bin_reader =
        acdd_code::reader::codemap::CodeMapReader::open(&bin_db, workspace.root()).unwrap();
    let bin_skipped = bin_reader.skipped_files().unwrap();
    assert!(bin_skipped.iter().any(|s| {
        s.path == "src/nul.js"
            && s.reason == acdd_core::contracts::facts::AdmissionSkipReason::Binary
    }));
    assert!(bin_skipped.iter().any(|s| {
        s.path == "src/bad_utf8.py"
            && s.reason == acdd_core::contracts::facts::AdmissionSkipReason::Binary
    }));
    drop(bin_reader);

    // Unreadable (chmod 000 on Unix) file skips cleanly without aborting cold build.
    #[cfg(unix)]
    let with_chmod_000 =
        |path: &Path, run: &mut dyn FnMut() -> anyhow::Result<serde_json::Value>| {
            use std::os::unix::fs::PermissionsExt;
            fs::write(path, "def s(): pass\n").unwrap();
            let orig = fs::metadata(path).unwrap().permissions();
            let mut denied = orig.clone();
            denied.set_mode(0o000);
            fs::set_permissions(path, denied).unwrap();
            let res = run();
            fs::set_permissions(path, orig).unwrap();
            res
        };
    #[cfg(unix)]
    {
        let secret = workspace.path("src/secret.py");
        let perm_db = workspace.path(".acdd/perm.sqlite");
        with_chmod_000(&secret, &mut || {
            Ok(serde_json::to_value(writer::build(
                workspace.root(),
                &perm_db,
                None,
            )?)?)
        })
        .unwrap();
        let perm_reader =
            acdd_code::reader::codemap::CodeMapReader::open(&perm_db, workspace.root()).unwrap();
        assert!(perm_reader.skipped_files().unwrap().iter().any(|s| {
            s.path == "src/secret.py"
                && s.reason == acdd_core::contracts::facts::AdmissionSkipReason::Unreadable
        }));
    }

    // is_doc consistency: docs/big.json (is_doc=false) vs docs/archive/big.md (is_doc=true).
    workspace.write("docs/big.json", &"a".repeat(80));
    workspace.write("docs/archive/big.md", &"b".repeat(80));
    let doc_db = workspace.path(".acdd/doc.sqlite");
    writer::build(workspace.root(), &doc_db, None).unwrap();
    let doc_reader =
        acdd_code::reader::codemap::CodeMapReader::open(&doc_db, workspace.root()).unwrap();
    let doc_skipped = doc_reader.skipped_files().unwrap();
    let json_s = doc_skipped
        .iter()
        .find(|s| s.path == "docs/big.json")
        .unwrap();
    let md_s = doc_skipped
        .iter()
        .find(|s| s.path == "docs/archive/big.md")
        .unwrap();
    assert!(!json_s.is_doc);
    assert!(md_s.is_doc);
    let scan_adapter = scanner::load_adapter_with_lint(workspace.root(), None).unwrap();
    let doc_scan = scanner::scan_with_adapter(workspace.root(), &scan_adapter).unwrap();
    let doc_inv = doc_reader.inventory_snapshot().unwrap();
    let changed = scanner::diff_inventory_paths(
        &doc_inv,
        &doc_skipped,
        &doc_scan.entries,
        &doc_scan.skipped,
        false,
    );
    assert!(changed.is_empty(), "is_doc drift: {changed:?}");
    drop(doc_reader);

    // Docs-only cold build preserves skipped rows.
    workspace.write(
        "acdd.yaml",
        "modules:\n  code: false\n  docs: true\nlimits:\n  max_file_bytes: 64\n  max_total_bytes: 1000\n  allow_broad_root: true\n",
    );
    let docs_only_db = workspace.path(".acdd/docs_only.sqlite");
    writer::build(workspace.root(), &docs_only_db, None).unwrap();
    let docs_only_reader =
        acdd_code::reader::codemap::CodeMapReader::open(&docs_only_db, workspace.root()).unwrap();
    assert!(docs_only_reader
        .skipped_files()
        .unwrap()
        .iter()
        .any(|s| s.path == "docs/archive/big.md"));
    drop(docs_only_reader);

    // indexed -> skipped cold==delta Merkle parity.
    workspace.write(
        "acdd.yaml",
        "limits:\n  max_file_bytes: 64\n  max_total_bytes: 1000\n  allow_broad_root: true\n",
    );
    let grow_db = workspace.path(".acdd/grow.sqlite");
    writer::build(workspace.root(), &grow_db, None).unwrap();
    workspace.write("src/ok.py", &"def ok():\n    return 1\n".repeat(10));
    let grow_delta = writer::delta_with_selection(
        workspace.root(),
        &grow_db,
        &[PathBuf::from("src/ok.py")],
        None,
    )
    .unwrap();
    let grow_fresh = writer::build(
        workspace.root(),
        &workspace.path(".acdd/grow_fresh.sqlite"),
        None,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&grow_delta).unwrap()["output_root"].as_str(),
        Some(grow_fresh.output_root.as_str())
    );

    // Path-scoped overview_for_path includes skipped_files only for matching prefixes.
    let scope_reader =
        acdd_code::reader::codemap::CodeMapReader::open(&doc_db, workspace.root()).unwrap();
    let scoped_src =
        serde_json::to_value(scope_reader.overview_for_path("src", &page, None).unwrap()).unwrap();
    assert_eq!(scoped_src["skipped_files"]["total"], 4);
    let scoped_empty =
        serde_json::to_value(scope_reader.overview_for_path("nope", &page, None).unwrap()).unwrap();
    assert!(scoped_empty.get("skipped_files").is_none());
    // file_digest, lint, analyze_score, and impact ignore skipped files.
    assert!(scope_reader.file_digest("src/big_b.py").is_none());
    assert!(scope_reader.file_digest("src/ok.py").is_some());
    let lint_out = serde_json::to_value(
        scope_reader
            .run_lint_with_diff(
                &acdd_code::spectrum::lint::LintRequest {
                    target: None,
                    paths: None,
                    categories: Some(acdd_code::lint_contract::LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: None,
                    architecture: None,
                    workspace_root: Some(workspace.root()),
                    page: &page,
                },
                None,
            )
            .unwrap(),
    )
    .unwrap();
    assert!(
        lint_out["items"].as_array().unwrap().iter().all(|v| {
            let p = v["path"].as_str().unwrap_or("");
            p != "src/big_b.py"
                && p != "src/big_c.py"
                && p != "src/nul.js"
                && p != "src/bad_utf8.py"
        }),
        "lint must ignore skipped files: {lint_out}"
    );
    let score = scope_reader
        .analyze_score(&acdd_code::spectrum::analyze::AnalyzeRequest {
            mode: acdd_code::spectrum::analyze::AnalyzeMode::Score,
            target: "",
            to: None,
            include_cycles: None,
            page: &page,
            root: Some(workspace.root()),
            base: None,
            policy: None,
            lint: None,
        })
        .unwrap();
    assert!(
        score.axes.iter().all(|a| a.score.is_finite()),
        "score axes must stay finite with skipped files"
    );
    let impact = scope_reader
        .impact_with_path_options(
            workspace.root(),
            Some("ok"),
            None,
            None,
            &acdd_code::spectrum::traversal::TraversalOptions {
                depth: 1,
                direction: acdd_code::spectrum::traversal::ImpactDirection::Inbound,
                mode: acdd_code::spectrum::traversal::TraversalMode::All,
                edge_types: None,
                page: &page,
            },
        )
        .unwrap();
    assert!(serde_json::to_value(&impact).unwrap().is_object());
    drop(scope_reader);

    // Non-Git workspace omits directory_coverage cleanly.
    let nogit = Workspace::new();
    nogit.write(
        "acdd.yaml",
        "limits:\n  max_file_bytes: 64\n  max_total_bytes: 1000\n  allow_broad_root: true\n",
    );
    nogit.write("src/a.py", "def a():\n    return 1\n");
    let nogit_db = nogit.path(".acdd/code-map.sqlite");
    writer::build(nogit.root(), &nogit_db, None).unwrap();
    let nogit_reader =
        acdd_code::reader::codemap::CodeMapReader::open(&nogit_db, nogit.root()).unwrap();
    let nogit_ov = serde_json::to_value(
        nogit_reader
            .overview_with_options(&acdd_code::store::reader::OverviewOptions {
                page: &page,
                aspects: None,
                lint: None,
            })
            .unwrap(),
    )
    .unwrap();
    assert!(nogit_ov.get("directory_coverage").is_none());
    drop(nogit_reader);

    // Configured file_roles: cold==delta Merkle parity for Oversized + Binary (+ Unreadable on Unix).
    let role_ws = Workspace::new();
    role_ws.write(".git/config", "");
    role_ws.write(
        "acdd.yaml",
        "file_roles:\n  test: [qa]\nlimits:\n  max_file_bytes: 64\n  max_total_bytes: 1000\n  allow_broad_root: true\n",
    );
    role_ws.write("qa/small.py", "def small():\n    return 1\n");
    let role_db = role_ws.path(".acdd/delta.sqlite");
    writer::build(role_ws.root(), &role_db, None).unwrap();
    role_ws.write("qa/big.py", &"x = 1\n".repeat(20));
    fs::write(role_ws.path("qa/bin.py"), b"x = 1\0").unwrap();
    fs::write(role_ws.path("qa/bad_utf8.py"), b"\xff\xfe\xfd").unwrap();
    let mut delta_paths = vec![
        PathBuf::from("qa/big.py"),
        PathBuf::from("qa/bin.py"),
        PathBuf::from("qa/bad_utf8.py"),
    ];
    let role_cold_db = role_ws.path(".acdd/cold.sqlite");
    #[cfg(unix)]
    let (role_delta, role_cold) = {
        delta_paths.push(PathBuf::from("qa/secret.py"));
        let mut role_delta = None;
        let role_cold = with_chmod_000(&role_ws.path("qa/secret.py"), &mut || {
            role_delta = Some(
                writer::delta_with_selection(role_ws.root(), &role_db, &delta_paths, None).unwrap(),
            );
            Ok(serde_json::to_value(writer::build(
                role_ws.root(),
                &role_cold_db,
                None,
            )?)?)
        })
        .unwrap();
        (role_delta.unwrap(), role_cold)
    };
    #[cfg(not(unix))]
    let (role_delta, role_cold) = (
        writer::delta_with_selection(role_ws.root(), &role_db, &delta_paths, None).unwrap(),
        serde_json::to_value(writer::build(role_ws.root(), &role_cold_db, None).unwrap()).unwrap(),
    );
    assert_eq!(
        serde_json::to_value(&role_delta).unwrap()["output_root"].as_str(),
        role_cold["output_root"].as_str(),
        "configured file_roles cold==delta Merkle root mismatch for skipped files"
    );
    let role_conn = Connection::open(&role_db).unwrap();
    for skipped_path in ["qa/big.py", "qa/bin.py", "qa/bad_utf8.py"] {
        let role: String = role_conn
            .query_row(
                "SELECT file_role FROM files WHERE path=?1",
                [skipped_path],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(role, "test", "{skipped_path} must inherit configured role");
    }
    drop(role_conn);

    // Cumulative admitted bytes exceeding max_total_bytes must still fail closed.
    workspace.write(
        "acdd.yaml",
        "limits:\n  max_file_bytes: 64\n  max_total_bytes: 30\n  allow_broad_root: true\n",
    );
    let err = writer::build(workspace.root(), &workspace.path(".acdd/over.sqlite"), None)
        .expect_err("max_total_bytes must stay a hard stop");
    assert!(
        err.to_string()
            .contains("workspace exceeds total byte limit"),
        "{err}"
    );
}
