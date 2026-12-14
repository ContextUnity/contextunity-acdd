use crate::common::Workspace;
use std::process::{Command, Output};

fn check(workspace: &Workspace) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_acdd"));
    crate::common::isolate_acdd_env(&mut cmd)
        .args(["docs", "check", "--root"])
        .arg(workspace.root());
    cmd.output().unwrap()
}

#[test]
fn valid_links_and_anchors_resolve() {
    let workspace = Workspace::new();
    workspace.write("README.md", "[guide](docs/guide.md#hello-world-1)\n[local](#readme)\n# Readme\n\n[ref]: docs/guide.md#custom\n");
    workspace.write("docs/guide.md", "# Hello <em>World</em>!\n# Hello World!\nSetext title\n------------\n## Named {#custom}\n[setext](#setext-title)\n");
    let output = check(&workspace);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "All Markdown links and anchors resolve."
    );
}

#[test]
fn missing_files_and_anchors_report_source_lines() {
    let workspace = Workspace::new();
    workspace.write("README.md", "# Home\n[missing](docs/no.md)\n[bad](docs/guide.md#absent)\n[local](#missing)\n\n[ref]: docs/no-ref.md\n");
    workspace.write("docs/guide.md", "# Present\n");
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
}

#[test]
fn directories_root_paths_and_file_autolinks_resolve() {
    let workspace = Workspace::new();
    workspace.write("docs/guide.md", "# Guide\n");
    workspace.write("skills/example/references/item.txt", "item\n");
    workspace.write("README.md", &format!("[directory](docs/)\n[references](skills/example/references/)\n[root](/docs/guide.md#guide)\n<file://{}>\n[localhost](file://localhost{})\n<https://example.com/>\n", workspace.root().join("docs/guide.md").display(), workspace.root().join("docs/guide.md").display()));
    let output = check(&workspace);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    workspace.write("README.md", "<file:///definitely-not-a-real-acdd-file>\n");
    assert!(!check(&workspace).status.success());
}

#[test]
fn uri_schemes_are_case_insensitive_and_external_links_are_not_files() {
    let workspace = Workspace::new();
    workspace.write("docs/guide.md", "# Guide\n");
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
        workspace.write("README.md", &format!("[external]({scheme}:example)\n"));
        let output = check(&workspace);
        assert!(
            output.status.success(),
            "{scheme}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    workspace.write(
        "README.md",
        &format!(
            "[local](FiLe://{})\n",
            workspace.root().join("docs/guide.md").display()
        ),
    );
    assert!(check(&workspace).status.success());
    workspace.write(
        "README.md",
        "[missing](FILE:///definitely-not-a-real-acdd-file)\n",
    );
    assert!(!check(&workspace).status.success());
    workspace.write("README.md", "[local](docs/a:b.md)\n");
    assert!(!check(&workspace).status.success());
}

#[test]
fn source_line_anchors_check_bounds() {
    let workspace = Workspace::new();
    workspace.write("src/example.rs", "one\ntwo\nthree\n");
    workspace.write("docs/example.md", "one\ntwo\n");
    workspace.write("README.md", "[line](src/example.rs#L1)\n[range](src/example.rs#L2-L3)\n[markdown](docs/example.md#L2)\n");
    assert!(check(&workspace).status.success());
    workspace.write(
        "README.md",
        "[out](src/example.rs#L4)\n[range](src/example.rs#L2-L4)\n[zero](src/example.rs#L0)\n",
    );
    let output = check(&workspace);
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr)
            .matches("missing")
            .count(),
        3
    );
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
    // The indexing scanner prunes exactly the same markdown.
    let adapter = acdd_index::scanner::load_adapter(workspace.root(), None).unwrap();
    let scan = acdd_index::scanner::scan_with_adapter(workspace.root(), &adapter).unwrap();
    let mut scanned: Vec<&str> = scan
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .filter(|path| path.ends_with(".md"))
        .collect();
    scanned.sort_unstable();
    let mut expected = visible.to_vec();
    expected.sort_unstable();
    assert_eq!(scanned, expected);
    // Docs check alone prunes top-level and nested `.acdd` directories.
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
    let run = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_acdd"));
        crate::common::isolate_acdd_env(&mut cmd)
            .args(["docs", "check", "--format", "json", "--root"])
            .arg(workspace.root());
        cmd.output().unwrap()
    };
    let output = run();
    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["status"], "ok");
    assert_eq!(value["files_checked"], 1);
    workspace.write("README.md", "[bad](missing.md)\n");
    let output = run();
    assert!(!output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["status"], "error");
    assert!(value["errors"].as_array().unwrap()[0]
        .as_str()
        .unwrap()
        .contains("missing.md"));

    // Missing root with --format json outputs structured JSON
    let mut missing_cmd = Command::new(env!("CARGO_BIN_EXE_acdd"));
    let missing_root_output = crate::common::isolate_acdd_env(&mut missing_cmd)
        .args([
            "docs",
            "check",
            "--format",
            "json",
            "--root",
            "/nonexistent_acdd_test_dir_12345",
        ])
        .output()
        .unwrap();
    assert!(!missing_root_output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&missing_root_output.stdout).unwrap();
    assert_eq!(value["status"], "error");
    assert!(!value["errors"].as_array().unwrap().is_empty());
}

#[test]
fn line_number_overflow_reports_error() {
    let workspace = Workspace::new();
    workspace.write("src/lib.rs", "pub fn a() {}\n");
    workspace.write(
        "README.md",
        "[overflow](src/lib.rs#L18446744073709551616)\n",
    );
    let output = check(&workspace);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid line range"));
}

#[test]
fn combining_marks_are_preserved_in_heading_slugs() {
    let workspace = Workspace::new();
    workspace.write("README.md", "# Cafe\u{301}\n[heading](#cafe\u{301})\n");
    let output = check(&workspace);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn is_spec_doc_classifies_path_inferred_and_explicit_spec_overrides() {
    let spec_paths = vec!["docs/milestones".to_owned()];
    let cases = [
        ("docs/milestones/AC-001.md", "# Milestone\nBody\n", true),
        (
            "docs/notes/custom.md",
            "---\nspec: research\n---\n# Research\nBody\n",
            true,
        ),
        ("docs/guide.md", "# Guide\nBody\n", false),
        ("docs/milestones/README.md", "# Index\nBody\n", false),
    ];
    for (path, content, expected) in cases {
        let sections = acdd_index::docs::extract_with_details_with_zones(
            path,
            content,
            0.0,
            &spec_paths,
            None,
        )
        .unwrap();
        assert!(
            !sections.is_empty(),
            "{path} must produce at least one section"
        );
        let is_spec_doc = sections[0].1["is_spec_doc"].as_bool();
        assert_eq!(
            is_spec_doc,
            Some(expected),
            "unexpected is_spec_doc for {path}: {:?}",
            sections[0].1
        );
    }

    // End-to-end: Workspace::build() -> nodes.details -> run_lint_with_diff(Docs, None)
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
    ws.build();
    let conn = ws.open();
    let page = acdd_core::response::QueryOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        Some(100),
        0,
        None,
        None,
    )
    .unwrap();
    let lint = acdd_index::db::lint::run_lint_with_diff(
        &conn,
        &acdd_index::db::lint::LintRequest {
            target: None,
            paths: None,
            categories: Some(&[acdd_core::lint::LintCategory::Docs]),
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &page,
        },
        None,
    )
    .unwrap();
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
    // Historical archive doc pointing at deleted Rust source and valid README succeeds;
    // missing doc target inside archive still fails, and missing code target in active doc fails.
    workspace.write(
        "repo/docs/archive/old-milestone.md",
        "[deleted code](../../src/deleted_mod.rs)\n[readme](../../README.md)\n",
    );
    workspace.write(
        "repo/docs/active.md",
        "[readme](../README.md#root)\n[line](../README.md#L1-L1)\n",
    );
    let root = workspace.path("repo");

    let (checked, errors) = acdd_index::docs_check::collect_link_errors(&root, None).unwrap();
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
        let (_, errs) = acdd_index::docs_check::collect_link_errors(&root, None).unwrap();
        assert!(!errs.is_empty(), "expected error for {label}");
        std::fs::write(root.join(rel), prev).unwrap();
    }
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
        return; // permission bits are not enforced (for example when running as root)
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
fn archive_exemption_follows_configured_documentation_roots() {
    let workspace = Workspace::new();
    workspace.write("acdd.yaml", "docs:\n  - handbook\n");
    workspace.write("README.md", "# Root\n");
    // `src/archive` is a production module directory, not an archived documentation collection.
    workspace.write("src/archive/guide.md", "[code](missing.rs)\n");
    workspace.write("handbook/archive/old.md", "[code](missing.rs)\n");
    let (_, errors) =
        acdd_index::docs_check::collect_link_errors(&workspace.path(""), None).unwrap();
    assert_eq!(
        errors.len(),
        1,
        "only the non-archived doc reports: {errors:?}"
    );
    assert!(errors[0].contains("src/archive/guide.md"), "{errors:?}");
}
