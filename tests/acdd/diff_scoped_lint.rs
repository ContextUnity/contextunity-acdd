use super::support::{git_cmd, init_git_repo_on_branch};
use crate::common::Workspace;
use serde_json::Value;
use std::path::Path;
use std::process::Output;

fn run_acdd(root: &Path, args: &[&str]) -> Output {
    crate::common::cli::run_acdd_with_root("--root", root, args)
}

fn parse_lint_json(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "invalid lint JSON ({e}): stdout={}, stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

fn item_paths(val: &Value) -> Vec<String> {
    val["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["path"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn cli_diff_scoped_lint_staged_changed_base_weakened_assertion_and_cross_crate_reuse_hint() {
    let ws = Workspace::new();
    init_git_repo_on_branch(ws.root(), "main");

    ws.write(
        "acdd.yaml",
        "roots: [.]\nmodules:\n  code: true\n  docs: true\n",
    );
    ws.write(
        ".acdd/lint/rules.yaml",
        r#"rules:
  - id: ARCH-NO-UNWRAP
    kind: ast_pattern
    severity: error
    from:
      paths: ["src/**"]
      languages: ["rust"]
    ast_pattern: "$EXPR.unwrap()"
    message: "Avoid .unwrap() in production code"
    fix: "Use ? or unwrap_or instead of .unwrap()."
"#,
    );
    // Pre-existing violation in baseline that must stay out of diff-scoped runs.
    ws.write(
        "src/existing.rs",
        "pub fn legacy(x: Option<i32>) -> i32 { x.unwrap() }\n",
    );
    ws.write(
        "src/staged.rs",
        "pub fn ok_staged(x: Option<i32>) -> i32 { x.unwrap_or(0) }\n",
    );
    ws.write(
        "src/unstaged.rs",
        "pub fn ok_unstaged(x: Option<i32>) -> i32 { x.unwrap_or(0) }\n",
    );
    ws.write(
        "src/deleted.rs",
        "pub fn to_delete(x: Option<i32>) -> i32 { x.unwrap_or(0) }\n",
    );
    ws.write(
        "crates/core_pkg/src/helper.rs",
        r#"pub fn compute_score(a: i32, b: i32) -> i32 {
    let x1 = a + 1;
    let x2 = b + 2;
    let x3 = x1 * 3;
    let x4 = x2 * 4;
    let x5 = x3 + x4;
    let x6 = x5 - 7;
    let x7 = x6 * 2;
    x7 + 1
}
"#,
    );
    ws.write(
        "crates/core_pkg/src/lib.rs",
        "pub mod helper;\npub fn run_score(a: i32, b: i32) -> i32 { helper::compute_score(a, b) }\n",
    );
    ws.write(
        "tests/unit_test.rs",
        r#"#[test]
fn checks_math() {
    let sum = 2 + 2;
    assert_eq!(sum, 4);
    assert_ne!(sum, 5);
}
"#,
    );
    git_cmd(ws.root(), &["add", "."]);
    git_cmd(ws.root(), &["commit", "-m", "baseline"]);
    let base_oid = git_cmd(ws.root(), &["rev-parse", "HEAD"]);

    // Second commit for --base testing.
    ws.write(
        "src/committed.rs",
        "pub fn committed_bad(x: Option<i32>) -> i32 { x.unwrap() }\n",
    );
    git_cmd(ws.root(), &["add", "src/committed.rs"]);
    git_cmd(ws.root(), &["commit", "-m", "committed change"]);

    let build = run_acdd(ws.root(), &["build"]);
    assert!(
        build.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );

    // 1. Mutually exclusive flags fail closed.
    for args in [
        &["lint", "--staged", "--changed"][..],
        &["lint", "--staged", "--base", "HEAD"][..],
        &["lint", "--changed", "--base", "HEAD"][..],
    ] {
        let bad = run_acdd(ws.root(), args);
        assert!(
            !bad.status.success(),
            "expected mutual exclusion failure for {args:?}"
        );
    }

    // 2. Empty diff -> 0 findings and exit 0.
    for args in [
        &["--format", "json", "lint", "--staged"][..],
        &["--format", "json", "lint", "--changed"][..],
        &["--format", "json", "lint", "--base", "HEAD"][..],
    ] {
        let empty = run_acdd(ws.root(), args);
        assert!(
            empty.status.success(),
            "empty diff {args:?} failed: {}",
            String::from_utf8_lossy(&empty.stderr)
        );
        let val = parse_lint_json(&empty);
        assert_eq!(val["summary"]["total"], 0);
        assert_eq!(val["summary"]["errors"], 0);
    }

    // 3. Stage a violation + delete a file, leave another violation unstaged.
    ws.write(
        "src/staged.rs",
        "pub fn bad_staged(x: Option<i32>) -> i32 { x.unwrap() }\n",
    );
    git_cmd(ws.root(), &["rm", "src/deleted.rs"]);
    git_cmd(ws.root(), &["add", "src/staged.rs"]);
    ws.write(
        "src/unstaged.rs",
        "pub fn bad_unstaged(x: Option<i32>) -> i32 { x.unwrap() }\n",
    );

    let staged_out = run_acdd(ws.root(), &["--format", "json", "lint", "--staged"]);
    assert!(
        !staged_out.status.success(),
        "expected non-zero exit for staged error"
    );
    let staged_json = parse_lint_json(&staged_out);
    let staged_paths = item_paths(&staged_json);
    assert_eq!(staged_paths, vec!["src/staged.rs".to_owned()]);

    let changed_out = run_acdd(ws.root(), &["--format", "json", "lint", "--changed"]);
    assert!(
        !changed_out.status.success(),
        "expected non-zero exit for changed error"
    );
    let changed_paths = item_paths(&parse_lint_json(&changed_out));
    assert!(changed_paths.contains(&"src/staged.rs".to_owned()));
    assert!(changed_paths.contains(&"src/unstaged.rs".to_owned()));
    assert!(!changed_paths.contains(&"src/existing.rs".to_owned()));
    assert!(!changed_paths.contains(&"src/committed.rs".to_owned()));

    let base_out = run_acdd(
        ws.root(),
        &["--format", "json", "lint", "--base", &base_oid],
    );
    assert!(
        !base_out.status.success(),
        "expected non-zero exit for base error"
    );
    let base_paths = item_paths(&parse_lint_json(&base_out));
    assert!(base_paths.contains(&"src/committed.rs".to_owned()));
    assert!(base_paths.contains(&"src/staged.rs".to_owned()));
    assert!(base_paths.contains(&"src/unstaged.rs".to_owned()));
    assert!(!base_paths.contains(&"src/existing.rs".to_owned()));

    // 4. Reset code errors and test warning-only diff: weakened assertion + cross-crate reuse hint.
    git_cmd(
        ws.root(),
        &[
            "checkout",
            "HEAD",
            "--",
            "src/staged.rs",
            "src/unstaged.rs",
            "src/deleted.rs",
        ],
    );
    // Relax assert_eq! -> assert! in test file, and remove assert! from non-test file.
    ws.write(
        "tests/unit_test.rs",
        r#"#[test]
fn checks_math() {
    let sum = 2 + 2;
    assert!(sum > 0);
    assert_ne!(sum, 5);
}
"#,
    );
    ws.write(
        "src/app_helper.rs",
        r#"pub fn calc_metric(a: i32, b: i32) -> i32 {
    let x1 = a + 1;
    let x2 = b + 2;
    let x3 = x1 * 3;
    let x4 = x2 * 4;
    let x5 = x3 + x4;
    let y6 = x5.wrapping_abs();
    let y7 = y6.saturating_add(9);
    y7 - 3
}
"#,
    );
    // Non-test file with assert! removed is ignored by weakened_assertion.
    ws.write(
        "src/unstaged.rs",
        "pub fn ok_unstaged(x: Option<i32>) -> i32 { assert!(x.is_some()); x.unwrap_or(0) }\n",
    );

    let warn_only = run_acdd(ws.root(), &["--format", "json", "lint", "--changed"]);
    assert!(
        warn_only.status.success(),
        "warning-only diff must exit 0, stderr={}",
        String::from_utf8_lossy(&warn_only.stderr)
    );
    let warn_json = parse_lint_json(&warn_only);
    assert_eq!(warn_json["summary"]["errors"], 0);
    let items = warn_json["items"].as_array().expect("items array");
    assert!(
        items.iter().any(|i| {
            i["rule_id"] == "syntax.weakened_assertion" && i["path"] == "tests/unit_test.rs"
        }),
        "expected syntax.weakened_assertion on tests/unit_test.rs, got: {warn_json}"
    );
    assert!(
        !items.iter().any(|i| {
            i["rule_id"] == "syntax.weakened_assertion" && i["path"] == "src/unstaged.rs"
        }),
        "non-test file must not trigger syntax.weakened_assertion"
    );
    assert!(
        items.iter().any(|i| {
            i["rule_id"] == "duplicates.reuse_hint"
                && i["path"] == "src/app_helper.rs"
                && i["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("cross-package reuse_hint"))
                && i["fix"].as_str().is_some()
        }),
        "expected cross-package duplicates.reuse_hint on src/app_helper.rs, got: {warn_json}"
    );
}

const WEAKENED_BASELINE: &str = "#[test]\nfn a() {\n    assert_eq!(1 + 1, 2);\n    assert_eq!(2 + 2, 4);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n    assert_eq!(2 + 2, 4);\n}\n";

#[test]
fn cli_weakened_assertion_is_helper_aware_but_strict_on_removal_and_skips() {
    let mut cases: Vec<(&str, &str, &str, &str, bool)> = vec![
        (
            "baseline_already_calls_helper",
            "tests/unit_test.rs",
            "fn a() {\n    crate::shared::check();\n    assert_eq!(3, 3);\n    assert_eq!(4, 4);\n}\n",
            "fn a() {\n    crate::shared::check();\n}\n",
            true,
        ),
        (
            "removed",
            "tests/unit_test.rs",
            WEAKENED_BASELINE,
            "#[test]\nfn a() {\n    assert_eq!(1 + 1, 2);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n}\n",
            true,
        ),
        (
            "ignored",
            "tests/unit_test.rs",
            WEAKENED_BASELINE,
            "#[ignore]\n#[test]\nfn a() {\n    assert_eq!(1 + 1, 2);\n    assert_eq!(2 + 2, 4);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n    assert_eq!(2 + 2, 4);\n}\n",
            true,
        ),
        (
            "ignore_fixture_string",
            "tests/unit_test.rs",
            WEAKENED_BASELINE,
            "#[test]\nfn a() {\n    let sample = \"#[ignore]\";\n    let _ = sample;\n    assert_eq!(1 + 1, 2);\n    assert_eq!(2 + 2, 4);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n    assert_eq!(2 + 2, 4);\n}\n",
            false,
        ),
        (
            "same_file_helper",
            "tests/unit_test.rs",
            WEAKENED_BASELINE,
            "fn check() {\n    assert_eq!(1 + 1, 2);\n    assert_eq!(2 + 2, 4);\n}\n#[test]\nfn a() {\n    check();\n}\n#[test]\nfn b() {\n    check();\n}\n",
            false,
        ),
        (
            "cross_file_helper",
            "tests/unit_test.rs",
            WEAKENED_BASELINE,
            "#[test]\nfn a() {\n    crate::shared::check();\n}\n#[test]\nfn b() {\n    crate::shared::check();\n}\n",
            false,
        ),
        (
            "python_skip",
            "tests/test_py.py",
            "def test_a():\n    assert 1 == 1\n",
            concat!("@pytest", ".mark.skip\ndef test_a():\n    assert 1 == 1\n"),
            true,
        ),
        (
            "ts_skip",
            "tests/unit.test.ts",
            "it('a', () => {\n  expect(1).toBe(1);\n});\n",
            concat!("it.", "skip('a', () => {\n  expect(1).toBe(1);\n});\n"),
            true,
        ),
        (
            "ts_matcher_relaxed_inside_callback",
            "tests/unit.test.ts",
            "it('a', () => {\n  expect(1).toBe(1);\n});\n",
            "it('a', () => {\n  expect(1).toBeTruthy();\n});\n",
            true,
        ),
        (
            "expected_literal_changed",
            "tests/unit_test.rs",
            "#[test]\nfn a() {\n    assert_eq!(name(), \"alpha\");\n}\n",
            "#[test]\nfn a() {\n    assert_eq!(name(), \"beta\");\n}\n",
            true,
        ),
        (
            "assertion_gained_with_production_change",
            "tests/unit_test.rs",
            "#[test]\nfn a() {\n    assert_eq!(1, 1);\n}\n",
            "#[test]\nfn a() {\n    assert_eq!(1, 1);\n    assert_eq!(2, 2);\n}\n",
            false,
        ),
        (
            "weakened_without_production_change",
            "tests/unit_test.rs",
            WEAKENED_BASELINE,
            "#[test]\nfn a() {\n    assert_eq!(1 + 1, 2);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n}\n",
            false,
        ),
        ("staged_ignores_unstaged_production", "tests/unit_test.rs", WEAKENED_BASELINE, "#[test]\nfn a() {\n    assert_eq!(1 + 1, 2);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n}\n", false),
        ("unresolvable_base", "tests/unit_test.rs", WEAKENED_BASELINE, "#[test]\nfn a() {}\n", false),
        ("signature_only_production_change", "tests/unit_test.rs", WEAKENED_BASELINE, "#[test]\nfn a() {\n    assert_eq!(1 + 1, 2);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n}\n", true),
        ("renamed_test_same_facts", "tests/unit_test.rs", "#[test]\nfn a() {\n    assert_eq!(1, 1);\n}\n", "#[test]\nfn renamed() {\n    assert_eq!(1, 1);\n}\n", false),
        ("parse_error_keeps_assertions", "tests/unit_test.rs", "#[test]\nfn a() {\n    assert_eq!(1, 1);\n}\n", "#[test]\nfn a() {\n    assert_eq!(1, 1);\n}\nfn broken( {\n", false),
        ("diagnostic_message_only", "tests/unit_test.rs", "#[test]\nfn a() {\n    assert_eq!(name(), \"ok\", \"msg-a\");\n}\n", "#[test]\nfn a() {\n    assert_eq!(name(), \"ok\", \"msg-b\");\n}\n", false),
        ("suppress_added_without_reason", "src/other.rs", "pub fn g() {}\n", "#[allow(dead_code)]\npub fn g() {}\n", true),
        ("suppress_reason_stated", "src/other.rs", "pub fn g() {}\n", "#[allow(dead_code, reason = \"kept for FFI\")]\npub fn g() {}\n", false),
        ("suppress_empty_reason", "src/other.rs", "pub fn g() {}\n", "#[allow(dead_code, reason = \"\")]\npub fn g() {}\n", true),
        ("suppress_bare_reason_key", "src/other.rs", "pub fn g() {}\n", "#[allow(dead_code, reason)]\npub fn g() {}\n", true),
        ("suppress_pure_move", "src/other.rs", "#[allow(dead_code)]\npub fn g() {}\n", "#[allow(dead_code)]\npub fn g() {}\n", false),
        ("suppress_comment_lookalike", "src/other.py", "def g():\n    pass\n", "def g():\n    pass  # noqa_extra\n", false),
        ("suppress_unreadable_baseline", "src/other.rs", "pub fn g() {}\n", "#[allow(dead_code)]\npub fn g() {}\n", false),
        ("staged_ignores_unstaged_edit", "tests/unit_test.rs", WEAKENED_BASELINE, "// staged\n#[test]\nfn a() {\n    assert_eq!(1 + 1, 2);\n    assert_eq!(2 + 2, 4);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n    assert_eq!(2 + 2, 4);\n}\n", false),
        ("staged_ignores_unstaged_deletion", "tests/unit_test.rs", WEAKENED_BASELINE, "#[test]\nfn a() {\n    assert_eq!(1 + 1, 2);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n}\n", false),
        ("staged_weakened_staged_prod", "tests/unit_test.rs", WEAKENED_BASELINE, "#[test]\nfn a() {\n    assert_eq!(1 + 1, 2);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n}\n", true),
        ("staged_weakened_staged_deletion", "tests/unit_test.rs", WEAKENED_BASELINE, "#[test]\nfn a() {\n    assert_eq!(1 + 1, 2);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n}\n", true),
        ("staged_unreadable_staged_prod", "tests/unit_test.rs", WEAKENED_BASELINE, "#[test]\nfn a() {\n    assert_eq!(1 + 1, 2);\n}\n#[test]\nfn b() {\n    assert_eq!(1 + 1, 2);\n}\n", false),
        ("staged_suppress_staged_prod", "src/other.rs", "pub fn g() {}\n", "#[allow(dead_code)]\npub fn g() {}\n", true),
    ];
    #[cfg(feature = "lang-go")]
    cases.push((
        "go_skip",
        "tests/unit_test.go",
        "package p\nfunc TestA(t *testing.T) {\n\tassert.Equal(t, 1, 1)\n}\n",
        concat!(
            "package p\nfunc TestA(t *testing.T) {\n\tt",
            ".Skip(\"later\")\n\tassert.Equal(t, 1, 1)\n}\n"
        ),
        true,
    ));
    #[cfg(feature = "lang-java")]
    cases.push((
        "java_assert",
        "tests/UnitTest.java",
        "class UnitTest { void a() { assertEquals(1, 1); assertTrue(true); } }\n",
        "class UnitTest { void a() { assertTrue(true); } }\n",
        true,
    ));
    #[cfg(feature = "lang-kotlin")]
    cases.push((
        "kotlin_has_no_assertion_facts",
        "tests/UnitTest.kt",
        "class UnitTest { fun a() { assertEquals(1, 1) } }\n",
        "class UnitTest { fun a() { } }\n",
        false,
    ));
    #[cfg(feature = "lang-ruby")]
    cases.push((
        "ruby_assert",
        "tests/unit_spec.rb",
        "it 'a' do\n  expect(1).to eq(1)\nend\n",
        "it 'a' do\nend\n",
        true,
    ));
    #[cfg(feature = "lang-bash")]
    cases.push((
        "bash_no_vocabulary",
        "tests/test_run.sh",
        "assert_eq 1 1\n",
        "echo ok\n",
        false,
    ));
    for (name, rel_path, base, changed, flagged) in cases {
        let ws = Workspace::new();
        init_git_repo_on_branch(ws.root(), "main");
        ws.write("acdd.yaml", "roots: [.]\nmodules:\n  code: true\n");
        ws.write(
            "tests/shared.rs",
            "pub fn check() {\n    assert_eq!(1 + 1, 2);\n    assert_eq!(2 + 2, 4);\n}\n",
        );
        match name {
            "suppress_unreadable_baseline" => ws.write_bytes(rel_path, b"pub fn g() {}\n// \xff\n"),
            _ => ws.write(rel_path, base),
        }
        ws.write("src/lib.rs", "pub fn f() -> u32 {\n    1\n}\n");
        git_cmd(ws.root(), &["add", "."]);
        git_cmd(ws.root(), &["commit", "-m", "baseline"]);
        let rel_path = if name == "suppress_pure_move" {
            git_cmd(ws.root(), &["mv", rel_path, "src/moved.rs"]);
            "src/moved.rs"
        } else {
            rel_path
        };
        let unreadable = name == "staged_unreadable_staged_prod";
        if unreadable {
            ws.write_bytes(
                rel_path,
                &[WEAKENED_BASELINE.as_bytes(), b"// \xff\n"].concat(),
            );
            git_cmd(ws.root(), &["add", rel_path]);
        }
        ws.write(rel_path, changed);
        let staged = name.starts_with("staged_");
        if staged && !unreadable {
            git_cmd(ws.root(), &["add", rel_path]);
        }
        let production = match name {
            "weakened_without_production_change" | "staged_weakened_staged_deletion" => None,
            "signature_only_production_change" => Some("pub fn f() -> u64 {\n    1\n}\n"),
            _ => Some("pub fn f() -> u32 {\n    2\n}\n"),
        };
        if let Some(production) = production {
            ws.write("src/lib.rs", production);
            if name.ends_with("_staged_prod") {
                git_cmd(ws.root(), &["add", "src/lib.rs"]);
            }
        }
        match name {
            // Worktree-only edits of staged paths stay out of a staged run.
            "staged_ignores_unstaged_edit" => ws.write(
                rel_path,
                &WEAKENED_BASELINE.replace("    assert_eq!(2 + 2, 4);\n", ""),
            ),
            "staged_weakened_staged_deletion" => {
                git_cmd(ws.root(), &["rm", "src/lib.rs"]);
            }
            "staged_ignores_unstaged_deletion" => {
                std::fs::remove_file(ws.root().join("src/lib.rs")).unwrap()
            }
            _ => {}
        }
        let build = run_acdd(ws.root(), &["build"]);
        assert!(build.status.success(), "{name}: build failed");
        let mode: &[&str] = match name {
            "unresolvable_base" => &["--base", "no-such-ln006-ref"],
            _ if staged => &["--staged"],
            _ => &["--changed"],
        };
        let out = run_acdd(
            ws.root(),
            &[&["--format", "json", "lint"][..], mode].concat(),
        );
        let rule = if name.contains("suppress_") {
            "syntax.suppression_growth"
        } else {
            "syntax.weakened_assertion"
        };
        let report = parse_lint_json(&out);
        let items = report["items"].as_array().into_iter().flatten();
        let hit = { items }.any(|i| i["rule_id"] == rule);
        assert_eq!(hit, flagged, "{name}");
        if name == "unresolvable_base" {
            let reasons: Vec<&str> = (report["skipped_rules"].as_array().into_iter().flatten())
                .filter_map(|r| r["reason"].as_str())
                .collect();
            assert_eq!(reasons.len(), 3, "{report}");
            assert!(
                reasons.iter().all(|r| r.contains("cannot be resolved")),
                "{reasons:?}"
            );
        }
        if name == "removed" {
            let skipped = (parse_lint_json(&out)).get("skipped_rules").cloned();
            assert!(skipped.is_none(), "a diff-scoped run has a baseline");
            let full = parse_lint_json(&run_acdd(ws.root(), &["--format", "json", "lint"]));
            let ids: Vec<&str> = (full["skipped_rules"].as_array().into_iter().flatten())
                .filter_map(|r| r["rule_id"].as_str())
                .collect();
            assert_eq!(
                ids,
                [
                    "syntax.weakened_assertion",
                    "syntax.suppression_growth",
                    "arch.design_depth.extracted_state_carrier",
                ]
            );
        }
    }
}

#[test]
fn cli_extracted_state_carrier_staged_isolation_and_rename_preservation() {
    let py_caller = |branches: usize, call: Option<&str>| {
        let mut s = format!(
            "def process(a, b, c, d, e):\n    total = 0\n{}",
            "    if a:\n        total += 1\n".repeat(branches)
        );
        if let Some(expr) = call {
            s.push_str(&format!("    total += {expr}\n"));
        }
        s.push_str("    return total\n");
        s
    };
    let helper = "def _step(p0, p1, p2, p3):\n    return p0\n\n";
    let existing = "def _existing(p0, p1, p2, p3):\n    return p0\n\n";
    let rule = "arch.design_depth.extracted_state_carrier";
    let cases = [
        ("staged_comment_only_ignores_worktree_helper", true, false),
        ("staged_helper_reported", true, true),
        ("rename_new_helper_reported", false, true),
        ("rename_existing_helper_suppressed", false, false),
    ];
    for (name, staged, expected) in cases {
        let ws = Workspace::new();
        init_git_repo_on_branch(ws.root(), "main");
        ws.write("acdd.yaml", "roots: [.]\nmodules:\n  code: true\n");
        let base_src = if name == "rename_existing_helper_suppressed" {
            format!("{existing}{}", py_caller(22, None))
        } else {
            py_caller(22, None)
        };
        ws.write("app/work.py", &base_src);
        git_cmd(ws.root(), &["add", "."]);
        git_cmd(ws.root(), &["commit", "-m", "baseline"]);
        let edited = if name == "rename_existing_helper_suppressed" {
            format!("{existing}{}", py_caller(19, Some("_existing(a, b, c, d)")))
        } else {
            format!("{helper}{}", py_caller(19, Some("_step(a, b, c, d)")))
        };
        match name {
            "staged_comment_only_ignores_worktree_helper" => {
                ws.write("app/work.py", &format!("# note\n{base_src}"));
                git_cmd(ws.root(), &["add", "app/work.py"]);
                ws.write("app/work.py", &edited);
            }
            "staged_helper_reported" => {
                ws.write("app/work.py", &edited);
                git_cmd(ws.root(), &["add", "app/work.py"]);
            }
            _ => {
                git_cmd(ws.root(), &["mv", "app/work.py", "app/moved.py"]);
                ws.write("app/moved.py", &edited);
                git_cmd(ws.root(), &["add", "app/moved.py"]);
            }
        }
        let build = run_acdd(ws.root(), &["build"]);
        assert!(build.status.success(), "{name}: build failed");
        let has_rule = |mode: &[&str]| {
            let args = [&["--format", "json", "lint", "--rule", rule][..], mode].concat();
            let report = parse_lint_json(&run_acdd(ws.root(), &args));
            let hit = report["items"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|i| i["rule_id"] == rule);
            (hit, report)
        };
        let mode: &[&str] = if staged {
            &["--staged"]
        } else {
            &["--base", "HEAD"]
        };
        let (hit, report) = has_rule(mode);
        assert_eq!(hit, expected, "{name}: {report}");
        if name == "staged_comment_only_ignores_worktree_helper" {
            // Default cache must keep --staged and --base HEAD reports separate in both orders.
            let (base_hit, base_report) = has_rule(&["--base", "HEAD"]);
            assert!(
                base_hit,
                "{name} (cached --base HEAD after --staged): {base_report}"
            );
            let (staged_hit, staged_report) = has_rule(&["--staged"]);
            assert!(
                !staged_hit,
                "{name} (cached --staged after --base HEAD): {staged_report}"
            );
        }
    }
}

#[test]
fn cli_weakened_assertion_allows_removing_test_for_deleted_production() {
    let ws = Workspace::new();
    init_git_repo_on_branch(ws.root(), "main");
    ws.write("acdd.yaml", "roots: [.]\nmodules:\n  code: true\n");
    ws.write(
        "src/legacy.rs",
        "pub fn legacy_compute(x: i32) -> i32 { x + 1 }\n",
    );
    ws.write(
        "src/keep.rs",
        "pub fn keep_compute(x: i32) -> i32 { x * 2 }\n",
    );
    ws.write(
        "tests/legacy_test.rs",
        "#[test]\nfn legacy_works() {\n    let got = legacy_compute(1);\n    assert_eq!(got, 2);\n}\n#[test]\nfn legacy_other() {\n    assert_eq!(1 + 1, 2);\n}\n",
    );
    ws.write(
        "tests/keep_test.rs",
        "#[test]\nfn keep_works() {\n    let got = keep_compute(2);\n    assert_eq!(got, 4);\n}\n#[test]\nfn keep_other() {\n    assert_eq!(2 + 2, 4);\n}\n",
    );
    git_cmd(ws.root(), &["add", "."]);
    git_cmd(ws.root(), &["commit", "-m", "baseline"]);

    // Delete legacy production + its test fn, AND modify keep.rs while removing keep_works.
    std::fs::remove_file(ws.root().join("src/legacy.rs")).expect("remove legacy.rs");
    ws.write(
        "tests/legacy_test.rs",
        "#[test]\nfn legacy_other() {\n    assert_eq!(1 + 1, 2);\n}\n",
    );
    ws.write(
        "src/keep.rs",
        "pub fn keep_compute(x: i32) -> i32 {\n    let scaled = x * 2;\n    let adjusted = scaled + 0;\n    adjusted\n}\n",
    );
    ws.write(
        "tests/keep_test.rs",
        "#[test]\nfn keep_other() {\n    assert_eq!(2 + 2, 4);\n}\n",
    );

    let build = run_acdd(ws.root(), &["build"]);
    assert!(build.status.success(), "build failed");
    let report = parse_lint_json(&run_acdd(
        ws.root(),
        &["--format", "json", "lint", "--changed"],
    ));
    let hits: Vec<&str> = report["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["rule_id"] == "syntax.weakened_assertion")
        .filter_map(|i| i["path"].as_str())
        .collect();
    assert!(
        !hits.contains(&"tests/legacy_test.rs"),
        "removed test for deleted production must not be flagged: {report}"
    );
    assert!(
        hits.contains(&"tests/keep_test.rs"),
        "removed test for surviving changed production must still be flagged: {report}"
    );
}
