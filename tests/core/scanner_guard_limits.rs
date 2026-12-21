use crate::common::Workspace;
use acdd_index::pipeline as writer;
use acdd_index::scanner;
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
        ("configured byte limit", "limits:\n  max_file_bytes: 100\n", &byte_files[..], Expected::Error("file exceeds byte limit")),
        ("default byte boundary", "limits:\n  max_file_bytes: 5242880\n  max_total_bytes: 6000000\n  allow_broad_root: true\n", &boundary_files[..], Expected::SuccessFiles(1)),
        ("one byte over", "limits:\n  max_file_bytes: 5242880\n  max_total_bytes: 6000000\n  allow_broad_root: true\n", &oversized_files[..], Expected::Error("file exceeds byte limit")),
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
        candidates: mut collected,
        dependency_manifests: manifests,
        report: collected_report,
    } = scanner::collect_for_build(workspace.root(), &adapter).unwrap();
    let mut streamed = Vec::new();
    let stream_report = scanner::stream_for_build(workspace.root(), &adapter, |candidate| {
        streamed.push(candidate);
        Ok(())
    })
    .unwrap();
    collected.sort_by(|a, b| a.path.cmp(&b.path));
    streamed.sort_by(|a, b| a.path.cmp(&b.path));
    for (left, right) in collected.iter().zip(&streamed) {
        assert_eq!(
            (
                &left.path,
                left.bytes,
                left.mtime_ns,
                left.identity,
                &left.language,
                left.is_doc
            ),
            (
                &right.path,
                right.bytes,
                right.mtime_ns,
                right.identity,
                &right.language,
                right.is_doc
            )
        );
    }
    assert_eq!(collected.len(), streamed.len());
    assert_eq!(
        (collected_report.files, collected_report.bytes),
        (stream_report.files, stream_report.bytes)
    );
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
            Some("file exceeds byte limit"),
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
        writer::build_with_cache_dir(
            workspace.root(),
            &database,
            Some(&adapter),
            &workspace.path(".acdd/extraction-cache"),
        )
        .unwrap();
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
            Some(&workspace.path(".acdd/extraction-cache")),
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
            assert_eq!(version, acdd_core::config::ENGINE_SCHEMA_VERSION);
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
            acdd_index::languages::dependency_registry::is_dependency_manifest_filename(name),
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
