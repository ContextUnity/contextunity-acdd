use crate::common::{sqlite::query_strings, Workspace};
use acdd_core::contracts::facts::FileRole::{self, *};
use acdd_core::file_roles::{
    has_archive_segment, FileRoleClassifier, FileRoleConfig, FileRolePatterns,
};
use acdd_core::response::{QueryOptions, ResponsePolicy};
use acdd_index::db::reader;

#[test]
fn classifier_matrix_applies_one_case_policy_conventions_and_configured_inputs() {
    let default = FileRoleClassifier::default();
    let custom = FileRoleClassifier::new(FileRoleConfig {
        patterns: FileRolePatterns {
            production: vec![
                "src/protocol/test/encoder.rs".into(),
                "src/hand.gen.ts".into(),
            ],
            test: vec!["spec_support".into(), "*_fixture.rs".into()],
            generated: vec!["gen_out".into()],
        },
        documentation_roots: vec!["handbook/**".into()],
    });
    for (path, role, classifier) in [
        ("src/foo_test.rs", Production, &default),
        ("src/foo_tests.rs", Production, &default),
        ("src/foo/tests.rs", Test, &default),
        ("__tests__/a.ts", Test, &default),
        ("web/test/x.ts", Test, &default),
        ("a_test.go", Test, &default),
        ("benches/x.rs", Bench, &default),
        ("Tests/Foo.rs", Test, &default),
        ("SRC/ARCHIVE/mod.rs", Production, &default),
        ("src/archive/mod.rs", Production, &default),
        ("src/archive/user-guide.md", Documentation, &default),
        ("docs/milestones/archive/AC-1.md", Archive, &default),
        ("Docs/Milestones/ARCHIVE/AC-1.md", Archive, &default),
        ("requirements.txt", Production, &default),
        ("docs/notes.txt", Documentation, &default),
        ("README.md", Documentation, &default),
        ("src/api.pb.go", Generated, &default),
        ("src/config.gen.ts", Generated, &default),
        ("src/protocol/test/encoder.rs", Test, &default),
        ("src/protocol/test/encoder.rs", Production, &custom),
        ("src/hand.gen.ts", Production, &custom),
        ("src/other.gen.ts", Generated, &custom),
        ("web/test/x.ts", Test, &custom),
        ("pkg/spec_support/h.py", Test, &custom),
        ("x_fixture.rs", Test, &custom),
        ("gen_out/a.rs", Generated, &custom),
        ("handbook/guide.txt", Documentation, &custom),
        ("handbook/Archive/old.md", Archive, &custom),
        ("docs/notes.txt", Production, &custom),
    ] {
        assert_eq!(classifier.classify(path), role, "{path}");
    }
    for (path, archived) in [
        ("docs/Archive/x.md", true),
        ("a/ARCHIVE", true),
        ("src/archived/x.rs", false),
    ] {
        assert_eq!(has_archive_segment(path), archived, "{path}");
    }
}

#[cfg(all(
    feature = "lang-rust",
    feature = "lang-typescript",
    feature = "lang-python"
))]
#[test]
fn every_surface_reports_the_persisted_role_of_a_configured_workspace() {
    let workspace = Workspace::with_files(&[
        (
            "acdd.yaml",
            "roots: [src, tests, fixtures, web, py, handbook]\ndoc_roots: [docs, handbook]\nfile_roles:\n  production: [src/protocol/test/encoder.rs, src/handwritten.gen.rs, web/test/prod.ts, py/tests/prod.py]\n  test: [src/manual_spec]\n  generated: [src/stubs]\n",
        ),
        ("web/test/prod.ts", "export function tsProd() { return 1; }\n"),
        ("py/tests/prod.py", "def test_prod():\n    return 1\n"),
        ("fixtures/helpers/h.ts", "export function tsHelper() { return 1; }\n"),
        ("fixtures/helpers/h.py", "def test_py_helper():\n    return 1\n"),
        ("fixtures/helpers/dup_a.rs", "pub fn fixture_dup() -> u8 { 7 }\n"),
        ("fixtures/helpers/dup_b.rs", "pub fn fixture_dup() -> u8 { 7 }\n"),
        ("tests/helpers/dup_a.rs", "pub fn tests_dup() -> u8 { 8 }\n"),
        ("tests/helpers/dup_b.rs", "pub fn tests_dup() -> u8 { 8 }\n"),
        ("src/cyc.rs", "pub fn cyc_ping() { cyc_pong() }\npub fn cyc_pong() { cyc_ping() }\n"),
        ("handbook/archive/archived.rs", "pub fn archived_ping() { archived_pong() }\npub fn archived_pong() { archived_ping() }\n"),
        ("handbook/archive/archived.md", "# Archived\n\nUses `live` and `archived_ping`.\n"),
        ("docs/rules.md", "# Rules\n\nUses `live`.\n"),
        (
            ".acdd/frameworks/custom.toml",
            "subclass_entrypoints = [\"CustomPlugin\"]\ntest_context_paths = [\"fixtures/helpers\"]\n",
        ),
        ("src/lib.rs", "pub fn live() {}\n"),
        ("src/foo_tests.rs", "pub fn prod_named_like_test() {}\n"),
        ("src/archive/mod.rs", "pub fn archive_module() {}\n"),
        ("src/protocol/test/encoder.rs", "pub fn encode() {}\n"),
        ("src/handwritten.gen.rs", "pub fn handwritten() {}\n"),
        ("src/auto.gen.rs", "pub fn auto() {}\n"),
        ("src/manual_spec/m.rs", "pub fn manual() {}\n"),
        ("src/stubs/s.rs", "pub fn stub() {}\n"),
        ("tests/it.rs", "#[test]\nfn it() {}\n"),
        ("fixtures/helpers/h.rs", "pub fn helper() {}\n"),
        ("docs/guide.md", "# Guide\n"),
        ("docs/milestones/archive/AC-1.md", "# Old\n"),
        ("docs/notes/ARCHIVE/AC-2.md", "# Shouting\n"),
    ]);
    workspace.build();
    let conn = workspace.open();
    let rows = query_strings(
        &conn,
        "SELECT path || '|' || file_role || '|' || is_test FROM files ORDER BY path",
        [],
    );
    let expected: Vec<String> = [
        ("docs/guide.md", Documentation, 0),
        ("docs/milestones/archive/AC-1.md", Archive, 0),
        ("docs/notes/ARCHIVE/AC-2.md", Archive, 0),
        ("docs/rules.md", Documentation, 0),
        ("fixtures/helpers/dup_a.rs", Test, 1),
        ("fixtures/helpers/dup_b.rs", Test, 1),
        ("fixtures/helpers/h.py", Test, 1),
        ("fixtures/helpers/h.rs", Test, 1),
        ("fixtures/helpers/h.ts", Test, 1),
        ("handbook/archive/archived.md", Archive, 0),
        ("handbook/archive/archived.rs", Archive, 0),
        ("py/tests/prod.py", Production, 0),
        ("src/archive/mod.rs", Production, 0),
        ("src/auto.gen.rs", Generated, 0),
        ("src/cyc.rs", Production, 0),
        ("src/foo_tests.rs", Production, 0),
        ("src/handwritten.gen.rs", Production, 0),
        ("src/lib.rs", Production, 0),
        ("src/manual_spec/m.rs", Test, 1),
        ("src/protocol/test/encoder.rs", Production, 0),
        ("src/stubs/s.rs", Generated, 0),
        ("tests/helpers/dup_a.rs", Test, 1),
        ("tests/helpers/dup_b.rs", Test, 1),
        ("tests/it.rs", Test, 1),
        ("web/test/prod.ts", Production, 0),
    ]
    .into_iter()
    .map(|(path, role, is_test): (&str, FileRole, u8)| format!("{path}|{role}|{is_test}"))
    .collect();
    assert_eq!(rows, expected);
    let nodes = query_strings(
        &conn,
        "SELECT p.path || '|' || n.name || '|' || n.is_test || '|' \
         || COALESCE(json_extract(n.details, '$.test_role'), '-') \
         FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id \
         WHERE n.kind = 'function' ORDER BY p.path, n.name",
        [],
    );
    assert_eq!(
        nodes,
        [
            "fixtures/helpers/dup_a.rs|fixture_dup|1|-",
            "fixtures/helpers/dup_b.rs|fixture_dup|1|-",
            "fixtures/helpers/h.py|test_py_helper|1|test_case",
            "fixtures/helpers/h.rs|helper|1|-",
            "fixtures/helpers/h.ts|tsHelper|1|test_helper",
            "handbook/archive/archived.rs|archived_ping|0|-",
            "handbook/archive/archived.rs|archived_pong|0|-",
            "py/tests/prod.py|test_prod|0|-",
            "src/archive/mod.rs|archive_module|0|-",
            "src/auto.gen.rs|auto|0|-",
            "src/cyc.rs|cyc_ping|0|-",
            "src/cyc.rs|cyc_pong|0|-",
            "src/foo_tests.rs|prod_named_like_test|0|-",
            "src/handwritten.gen.rs|handwritten|0|-",
            "src/lib.rs|live|0|-",
            "src/manual_spec/m.rs|manual|1|-",
            "src/protocol/test/encoder.rs|encode|0|-",
            "src/stubs/s.rs|stub|0|-",
            "tests/helpers/dup_a.rs|tests_dup|1|-",
            "tests/helpers/dup_b.rs|tests_dup|1|-",
            "tests/it.rs|it|1|test_case",
            "web/test/prod.ts|tsProd|0|-",
        ]
    );
    let options =
        QueryOptions::resolve(&ResponsePolicy::default(), Some(50), 0, None, None).unwrap();
    let untested = |path: &str| {
        let analysis = crate::common::analyze_summary(&conn, path, None, &options).unwrap();
        analysis["untested_public_surface"]["items"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| item["name"].as_str().unwrap().to_owned())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    assert!(untested("fixtures/helpers").is_empty());
    assert_eq!(untested("src/protocol"), ["encode"]);
    // Archived code under a configured documentation root stays out of Analyze and cycles; src/archive stays visible.
    assert!(untested("handbook").is_empty());
    assert_eq!(untested("src/archive"), ["archive_module"]);
    let cycles = |path: &str| {
        crate::common::analyze_summary(&conn, path, Some(true), &options).unwrap()["cycles"]
            ["total"]
            .clone()
    };
    assert_eq!(cycles("src/cyc.rs"), 1);
    assert_eq!(cycles("handbook"), 0);
    let doc_edges = |path: &str| {
        query_strings(
            &conn,
            "SELECT e.kind FROM edges e JOIN path_dictionary p ON p.path_id = e.path_id \
             WHERE p.path = ?1 AND e.kind IN ('documents', 'governs')",
            [path],
        )
    };
    assert_eq!(doc_edges("docs/rules.md"), ["documents"]);
    assert!(doc_edges("handbook/archive/archived.md").is_empty());
    let adapter = acdd_core::config::load_checkout_adapter(workspace.root()).unwrap();
    let pulse = acdd_index::db::evaluate_edit_pulse(
        None,
        &acdd_index::db::lint::EditPulseRequest {
            workspace_root: workspace.root(),
            paths: &[
                "handbook/archive/archived.rs".into(),
                "src/archive/mod.rs".into(),
            ],
            architecture: None,
            policy: &acdd_core::path_policy::WorkspacePathPolicy::default(),
            git_baseline: None,
            adapter: Some(&adapter),
            link_fn: None,
        },
    )
    .unwrap();
    assert_eq!(pulse.skipped_paths, ["handbook/archive/archived.rs"]);
    assert_eq!(pulse.checked_paths, ["src/archive/mod.rs"]);
    // A scope of framework-declared test files includes its test pairs exactly like a tests/ scope; unscoped excludes both.
    let file_dups = |path: Option<&str>| {
        acdd_index::db::traversal::duplicates_paged(&conn, None, path, Some("file"), None, &options)
            .unwrap()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| group["locations"].to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        file_dups(Some("fixtures/helpers")),
        [r#"["fixtures/helpers/dup_a.rs","fixtures/helpers/dup_b.rs"]"#]
    );
    assert_eq!(
        file_dups(Some("tests/helpers")),
        [r#"["tests/helpers/dup_a.rs","tests/helpers/dup_b.rs"]"#]
    );
    assert!(file_dups(None).is_empty());
    let docs_total = |query: &str, component: Option<&str>| {
        let request = reader::DocSearchOptions {
            doc_type: None,
            component,
            include_excerpt: false,
            page: &options,
        };
        reader::search_docs_with_options(&conn, query, &request).unwrap()["sections"]["total"]
            .as_u64()
    };
    for (query, component, total) in [
        ("Guide", None, 1),
        ("Old", None, 0),
        ("Shouting", None, 0),
        ("Shouting", Some("docs/notes/ARCHIVE"), 1),
        ("Old", Some("docs/milestones/archive"), 1),
    ] {
        assert_eq!(
            docs_total(query, component),
            Some(total),
            "{query} in {component:?}"
        );
    }
}

#[test]
fn file_roles_edit_changes_adapter_identity_forces_cold_rebuild_and_invalidates_cache() {
    fn facts(dir: &std::path::Path) -> std::collections::BTreeSet<std::path::PathBuf> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flat_map(|entry| {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    facts(&path).into_iter().collect()
                } else if path.extension().is_some_and(|ext| ext == "facts") {
                    vec![path]
                } else {
                    vec![]
                }
            })
            .collect()
    }
    let workspace = Workspace::with_files(&[
        ("acdd.yaml", "roots: [src]\n"),
        ("src/lib.rs", "pub fn lib_fn() {}\n"),
    ]);
    let (db, cache) = (workspace.db(), workspace.path(".acdd/cache"));
    let identity = || {
        acdd_core::config::load_checkout_adapter(workspace.root())
            .unwrap()
            .digest
    };
    let role = || {
        query_strings(
            &workspace.open(),
            "SELECT file_role FROM files WHERE path = 'src/lib.rs'",
            [],
        )
    };
    acdd_index::pipeline::build_with_cache_dir(workspace.root(), &db, None, &cache).unwrap();
    let (before, warm) = (identity(), facts(&cache));
    assert!(
        warm.is_empty(),
        "retired ExtractionCache must not populate disk"
    );
    assert_eq!(role(), ["production"]);
    workspace.write(
        "acdd.yaml",
        "roots: [src]\nfile_roles:\n  test: [src/lib.rs]\n",
    );
    assert_ne!(identity(), before);
    let delta = acdd_index::pipeline::delta_with_selection(
        workspace.root(),
        &db,
        &["src/lib.rs".into()],
        None,
        Some(&cache),
    )
    .unwrap();
    assert!(
        delta.get("changed_files").is_none(),
        "cold rebuild expected: {delta}"
    );
    assert_eq!(role(), ["test"]);
    assert!(
        facts(&cache).is_empty(),
        "retired ExtractionCache must stay empty after cold rebuild"
    );
}
