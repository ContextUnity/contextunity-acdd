use crate::common::Workspace;
use std::ffi::OsString;
use std::process::Output;

fn check(workspace: &Workspace) -> Output {
    crate::common::cli::run_cli(workspace, &["docs", "check"])
}

#[test]
fn docs_check_links_anchors_and_uri_schemes_matrix() {
    let workspace = Workspace::new();
    workspace.write("docs/guide.md", "# Hello <em>World</em>!\n# Hello World!\nSetext title\n------------\n## Named {#custom}\n[setext](#setext-title)\n# Guide\n");
    workspace.write("skills/example/references/item.txt", "item\n");
    workspace.write("src/example.rs", "one\ntwo\nthree\n");
    workspace.write("docs/example.md", "one\ntwo\n");
    workspace.write("src/lib.rs", "pub fn a() {}\n");

    let valid_readme = "README.md";
    for (label, content, expected_stdout) in [
        (
            "valid_links_and_anchors",
            "[guide](docs/guide.md#hello-world-1)\n[local](#readme)\n# Readme\n\n[ref]: docs/guide.md#custom\n",
            Some("All Markdown links and anchors resolve."),
        ),
        (
            "combining_marks",
            "# Cafe\u{301}\n[heading](#cafe\u{301})\n",
            None,
        ),
        (
            "source_line_anchors_valid",
            "[line](src/example.rs#L1)\n[range](src/example.rs#L2-L3)\n[markdown](docs/example.md#L2)\n",
            None,
        ),
    ] {
        workspace.write(valid_readme, content);
        let output = check(&workspace);
        assert!(
            output.status.success(),
            "{label}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        if let Some(stdout) = expected_stdout {
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), stdout);
        }
    }

    workspace.write(
        valid_readme,
        &format!(
            "[directory](docs/)\n[references](skills/example/references/)\n[root](/docs/guide.md#guide)\n<file://{}>\n[localhost](file://localhost{})\n<https://example.com/>\n",
            workspace.root().join("docs/guide.md").display(),
            workspace.root().join("docs/guide.md").display()
        ),
    );
    let output = check(&workspace);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    for scheme in [
        "http",
        "HTTPS",
        "HtTpS",
        "MAILTO",
        "tel",
        "data",
        "urn",
        "custom+v1",
    ] {
        workspace.write(valid_readme, &format!("[external]({scheme}:example)\n"));
        let output = check(&workspace);
        assert!(
            output.status.success(),
            "{scheme}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    workspace.write(
        valid_readme,
        &format!(
            "[local](FiLe://{})\n",
            workspace.root().join("docs/guide.md").display()
        ),
    );
    assert!(check(&workspace).status.success());

    workspace.write(
        valid_readme,
        "# Home\n[missing](docs/no.md)\n[bad](docs/guide.md#absent)\n[local](#missing)\n\n[ref]: docs/no-ref.md\n",
    );
    let output = check(&workspace);
    assert_eq!(output.status.code(), Some(1));
    let errors = String::from_utf8_lossy(&output.stderr);
    for expected in [
        "README.md:2: missing target",
        "README.md:3: missing anchor #absent",
        "README.md:4: missing anchor #missing",
        "README.md:6: missing target",
    ] {
        assert!(
            errors.contains(expected),
            "missing {expected:?} in {errors}"
        );
    }

    for (label, content, expected_err_substr, expected_missing_count) in [
        (
            "bad_file_autolink",
            "<file:///definitely-not-a-real-acdd-file>\n",
            None,
            None,
        ),
        (
            "bad_file_scheme_case",
            "[missing](FILE:///definitely-not-a-real-acdd-file)\n",
            None,
            None,
        ),
        (
            "colon_in_relative_path",
            "[local](docs/a:b.md)\n",
            None,
            None,
        ),
        (
            "source_line_out_of_bounds",
            "[out](src/example.rs#L4)\n[range](src/example.rs#L2-L4)\n[zero](src/example.rs#L0)\n",
            None,
            Some(3usize),
        ),
        (
            "line_number_overflow",
            "[overflow](src/lib.rs#L18446744073709551616)\n",
            Some("invalid line range"),
            None,
        ),
    ] {
        workspace.write(valid_readme, content);
        let output = check(&workspace);
        assert!(!output.status.success(), "{label}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        if let Some(sub) = expected_err_substr {
            assert!(stderr.contains(sub), "{label}: {stderr}");
        }
        if let Some(count) = expected_missing_count {
            assert_eq!(
                stderr.matches("missing").count(),
                count,
                "{label}: {stderr}"
            );
        }
    }
}

#[test]
fn discovers_workspace_markdown_and_excludes_generated_directories() {
    let workspace = Workspace::new();
    workspace.write(
        "acdd.yaml",
        "ignore:\n  - website\n  - custom\n  - nested/generated/**\n",
    );
    workspace.write(".gitignore", "git_ignored/\n");
    let visible = ["AGENTS.md", "skills/example/SKILL.md", "other/note.md"];
    let pruned = [
        "target/note.md",
        ".git/note.md",
        ".worktrees/example/note.md",
        "website/note.md",
        "custom/note.md",
        "build/note.md",
        "dist/note.md",
        ".venv/note.md",
        "git_ignored/note.md",
        "nested/generated/note.md",
    ];
    for path in visible.into_iter().chain(pruned) {
        workspace.write(path, "[missing](missing.md)\n");
    }
    let output = check(&workspace);
    let errors = String::from_utf8_lossy(&output.stderr);
    for path in visible {
        assert!(errors.contains(path), "{errors}");
    }
    for path in pruned {
        assert!(!errors.contains(path), "{errors}");
    }
    workspace.build();
    let sql = workspace.sql_json(
        None,
        "SELECT path FROM files WHERE path LIKE '%.md' ORDER BY path",
    );
    let mut scanned: Vec<String> = sql["rows"]["items"]
        .as_array()
        .expect("rows.items")
        .iter()
        .filter_map(|row| row["path"].as_str().map(str::to_owned))
        .collect();
    scanned.sort_unstable();
    let mut expected: Vec<String> = visible.iter().map(|s| (*s).to_owned()).collect();
    expected.sort_unstable();
    assert_eq!(scanned, expected);
    for path in [".acdd/note.md", "nested/.acdd/internal.md"] {
        workspace.write(path, "[missing](missing.md)\n");
    }
    let errors = String::from_utf8_lossy(&check(&workspace).stderr).into_owned();
    assert!(
        errors.contains("AGENTS.md") && !errors.contains(".acdd/"),
        "{errors}"
    );
}

#[test]
fn json_output_reports_success_and_failure() {
    let workspace = Workspace::new();
    workspace.write("README.md", "# Home\n");
    let run_json = |root: &std::path::Path| {
        crate::common::cli::run_cli_args(&[
            OsString::from("docs"),
            OsString::from("check"),
            OsString::from("--format"),
            OsString::from("json"),
            OsString::from("--root"),
            root.as_os_str().to_os_string(),
        ])
    };
    let output = run_json(workspace.root());
    assert!(output.status.success());
    assert!(
        output.stderr.is_empty(),
        "docs check --format json success must emit empty stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["status"], "ok");
    assert_eq!(value["files_checked"], 1);
    workspace.write("README.md", "[bad](missing.md)\n");
    let output = run_json(workspace.root());
    assert_eq!(output.status.code(), Some(2));
    assert!(
        output.stderr.is_empty(),
        "docs check --format json failure must emit empty stderr (single JSON envelope on stdout): {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["status"], "error");
    assert!(value["errors"].as_array().unwrap()[0]
        .as_str()
        .unwrap()
        .contains("missing.md"));
    let missing_root_output = run_json(std::path::Path::new("/nonexistent_acdd_test_dir_12345"));
    assert_eq!(missing_root_output.status.code(), Some(2));
    assert!(
        missing_root_output.stderr.is_empty(),
        "docs check --format json missing-root failure must emit empty stderr: {}",
        String::from_utf8_lossy(&missing_root_output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&missing_root_output.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["status"], "error");
    assert!(!value["errors"].as_array().unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn unreadable_directories_fail_unless_ignored() {
    use std::os::unix::fs::PermissionsExt;

    let workspace = Workspace::new();
    workspace.write("acdd.yaml", "ignore:\n  - nested/private/**\n");
    workspace.write("README.md", "# Readme\n");
    workspace.write("docs/private/note.md", "# Note\n");
    for rel in ["nested/private/note.md", ".acdd/private/note.md"] {
        workspace.write(rel, "# Note\n");
    }
    let lock = |rel: &str, mode: u32| {
        std::fs::set_permissions(
            workspace.root().join(rel),
            std::fs::Permissions::from_mode(mode),
        )
        .unwrap();
    };
    for rel in ["nested/private", ".acdd/private"] {
        lock(rel, 0o000);
    }
    let ignored_only = check(&workspace);
    lock("docs/private", 0o000);
    let readable = std::fs::read_dir(workspace.root().join("docs/private")).is_ok();
    let both = check(&workspace);
    lock("docs/private", 0o755);
    for rel in ["nested/private", ".acdd/private"] {
        lock(rel, 0o755);
    }
    if readable {
        return;
    }
    let errors = String::from_utf8_lossy(&ignored_only.stderr);
    assert!(
        ignored_only.status.success(),
        "ignored directory must be pruned: {errors}"
    );
    assert!(
        !both.status.success(),
        "unreadable docs/private must fail the check"
    );
    let errors = String::from_utf8_lossy(&both.stderr);
    assert!(errors.contains("docs/private"), "{errors}");
}

#[test]
fn is_spec_doc_classifies_path_inferred_and_explicit_spec_overrides() {
    // End-to-end: Workspace::build() -> nodes.details -> acdd-code lint --categories docs
    let ws = Workspace::new();
    ws.write(
        "docs/arch.md",
        "# Arch\n- INV-SPEC-FILTER: canonical rule.\n",
    );
    ws.write(
        "docs/dup.md",
        "# Dup\n- INV-SPEC-FILTER: duplicate in non-spec doc.\n",
    );
    ws.write(
        "docs/milestones/AC-001.md",
        "# Milestone\n- INV-SPEC-FILTER: path-inferred spec doc must not trigger duplicate.\n",
    );
    ws.write(
        "docs/notes/custom.md",
        "---\nspec: research\n---\n# Research\n- INV-SPEC-FILTER: explicit spec override must not trigger duplicate.\n",
    );
    ws.write("docs/guide.md", "# Guide\nBody\n");
    ws.write("docs/milestones/README.md", "# Index\nBody\n");
    ws.build();
    let details_sql = ws.sql_json(
        None,
        "SELECT p.path, n.details FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id WHERE n.kind = 'document' ORDER BY p.path",
    );
    let rows = details_sql["rows"]["items"]
        .as_array()
        .expect("doc_section rows");
    for (path, expected) in [
        ("docs/milestones/AC-001.md", true),
        ("docs/notes/custom.md", true),
        ("docs/guide.md", false),
        ("docs/milestones/README.md", false),
    ] {
        let row = rows
            .iter()
            .find(|r| r["path"].as_str() == Some(path))
            .unwrap_or_else(|| panic!("missing doc_section row for {path}: {rows:?}"));
        let details: serde_json::Value =
            serde_json::from_str(row["details"].as_str().unwrap_or("{}")).unwrap();
        assert_eq!(
            details["is_spec_doc"].as_bool(),
            Some(expected),
            "unexpected is_spec_doc for {path}: {details}"
        );
    }

    let out = ws.run_acdd_bin(&["--format", "json", "lint", "--categories", "docs"]);
    let lint: serde_json::Value = serde_json::from_slice(&out.stdout).expect("lint json");
    let items = lint["items"].as_array().unwrap();
    let has_dup_at = |path: &str| {
        items.iter().any(|it| {
            it["rule_id"] == "docs.duplicate_invariant" && it["path"].as_str() == Some(path)
        })
    };
    assert!(has_dup_at("docs/arch.md"), "{items:?}");
    assert!(has_dup_at("docs/dup.md"), "{items:?}");
    assert!(!has_dup_at("docs/milestones/AC-001.md"), "{items:?}");
    assert!(!has_dup_at("docs/notes/custom.md"), "{items:?}");
}

#[test]
fn archive_skips_missing_code_targets_while_active_docs_still_fail() {
    let workspace = Workspace::new();
    workspace.write("outside.md", "# Outside\n");
    workspace.write("repo/README.md", "# Root\n");
    workspace.write(
        "repo/docs/archive/old-milestone.md",
        "[deleted code](../../src/deleted_mod.rs)\n[readme](../../README.md)\n",
    );
    workspace.write(
        "repo/docs/active.md",
        "[readme](../README.md#root)\n[line](../README.md#L1-L1)\n",
    );
    let root = workspace.path("repo");

    let (checked, errors) = acdd_core::markdown::collect_link_errors(&root, None).unwrap();
    assert!(checked >= 3);
    assert!(errors.is_empty(), "expected no errors, got {errors:?}");

    let cases = [
        (
            "docs/active.md",
            "[missing code](../src/missing.rs)\n",
            "active doc missing code target",
        ),
        (
            "docs/active.md",
            "[missing anchor](../README.md#missing-anchor)\n",
            "active doc missing anchor across .. traversal",
        ),
        (
            "docs/active.md",
            "[bad line](../README.md#L99-L99)\n",
            "active doc out-of-range line anchor across .. traversal",
        ),
        (
            "docs/active.md",
            "[escape](../../outside.md#root)\n",
            "active doc escaping workspace root",
        ),
        (
            "docs/archive/old-milestone.md",
            "[missing doc](../gone.md)\n",
            "archive doc missing markdown target",
        ),
    ];
    for (rel, content, label) in cases {
        let prev = std::fs::read_to_string(root.join(rel)).unwrap();
        std::fs::write(root.join(rel), content).unwrap();
        let (_, errs) = acdd_core::markdown::collect_link_errors(&root, None).unwrap();
        assert!(!errs.is_empty(), "expected error for {label}");
        std::fs::write(root.join(rel), prev).unwrap();
    }
}

#[test]
fn archive_exemption_follows_configured_documentation_roots() {
    let workspace = Workspace::new();
    workspace.write("acdd.yaml", "docs:\n  - handbook\n");
    workspace.write("README.md", "# Root\n");
    workspace.write("src/archive/guide.md", "[code](missing.rs)\n");
    workspace.write("handbook/archive/old.md", "[code](missing.rs)\n");
    let (_, errors) = acdd_core::markdown::collect_link_errors(&workspace.path(""), None).unwrap();
    assert_eq!(
        errors.len(),
        1,
        "only the non-archived doc reports: {errors:?}"
    );
    assert!(errors[0].contains("src/archive/guide.md"), "{errors:?}");
}

#[test]
fn compiled_glob_set_matches_and_dir_prefix_matrix() {
    use acdd_core::path_policy::CompiledGlobSet;

    let set = CompiledGlobSet::new([
        "**/*.md",
        "docs/{adr,specs}/*.yaml",
        "crates/acdd-core/src/lib.rs",
    ]);
    for (path, expect_match) in [
        ("README.md", true),
        ("docs/adr/0001.md", true),
        ("docs/adr/index.yaml", true),
        ("docs/specs/core.yaml", true),
        ("docs/other/index.yaml", false),
        ("crates/acdd-core/src/lib.rs", true),
        ("src/main.rs", false),
        ("../escape.md", false),
    ] {
        assert_eq!(set.matches(path), expect_match, "matches({path:?})");
    }

    let scoped = CompiledGlobSet::new(["docs/{adr,specs}/**/*.md", "crates/acdd-core/src/lib.rs"]);
    for (dir_prefix, expect_keep) in [
        ("docs", true),
        ("docs/adr", true),
        ("docs/specs/core", true),
        ("docs/guides", false),
        ("crates", true),
        ("crates/acdd-core", true),
        ("crates/acdd-index", false),
        ("src", false),
        ("../escape", false),
    ] {
        assert_eq!(
            scoped.matches_dir_prefix(dir_prefix),
            expect_keep,
            "matches_dir_prefix({dir_prefix:?})"
        );
    }

    let deep = CompiledGlobSet::new(["**/*.md"]);
    assert!(deep.matches_dir_prefix("src/nested"));
}
