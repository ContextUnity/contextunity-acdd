use super::support::git_cmd;
use acdd_core::{
    config::Adapter,
    fs::temp::ScopedTempDir,
    git::materialize_git_tree,
    path_policy::WorkspacePathPolicy,
    ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation},
};
use acdd_index::pipeline;
use contextunity_acdd::state_bridge::build_domain_providers;
use serde_json::{json, Map, Value};
use std::{fs, path::Path, process::Command};

fn acdd_bin() -> &'static str {
    env!("CARGO_BIN_EXE_acdd")
}

fn init_fixture_repo(root: &Path) {
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/lib.rs"),
        "pub fn alpha() -> i32 { 1 }\n\
         pub fn beta() -> i32 { 1 }\n\
         pub fn dup_a(x: i32) -> i32 {\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}\n\
         pub fn dup_b(x: i32) -> i32 {\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}\n\
         pub fn dup_c(x: i32) -> i32 {\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}\n\
         pub fn dup_d(x: i32) -> i32 {\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}\n\
         pub fn swallow_a(r: Result<(), ()>) { let _ = r; }\n\
         pub fn swallow_b(r: Result<(), ()>) { let _ = r; }\n",
    )
    .unwrap();
    git_cmd(root, &["init", "-b", "main"]);
    git_cmd(root, &["config", "user.email", "test@example.com"]);
    git_cmd(root, &["config", "user.name", "Test"]);
    git_cmd(root, &["config", "commit.gpgsign", "false"]);
    git_cmd(root, &["add", "."]);
    git_cmd(root, &["commit", "-m", "baseline"]);
}

fn run_acdd(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(acdd_bin())
        .current_dir(root)
        .env_remove("ACDD_RUN")
        .env_remove("ACDD_WORKSPACE_ROOT")
        .env_remove("ACDD_WORKTREE")
        .args(args)
        .output()
        .expect("run acdd")
}

#[test]
fn score_baseline_materialization_domain_check_cli_and_rule_suggestions() {
    let dir = ScopedTempDir::create("contextunity-test-ln007").unwrap();
    let root = dir.path();
    init_fixture_repo(root);

    // 1. Confined materialization + unresolved ref rejection + clean drop.
    let (oid, mat) = materialize_git_tree(root, "HEAD", "acdd-score-test").unwrap();
    assert!(!oid.is_empty());
    assert!(mat.path().join("src/lib.rs").is_file());
    let mat_path = mat.path().to_path_buf();
    drop(mat);
    assert!(!mat_path.exists(), "ScopedTempDir must clean up on drop");
    assert!(materialize_git_tree(root, "refs/heads/does-not-exist", "acdd-score-test").is_err());

    // Symlink rejection in a committed tree.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("src/lib.rs", root.join("link.rs")).unwrap();
        git_cmd(root, &["add", "link.rs"]);
        git_cmd(root, &["commit", "-m", "add symlink"]);
        let err = materialize_git_tree(root, "HEAD", "acdd-score-sym")
            .err()
            .expect("symlink tree must fail closed")
            .to_string();
        assert!(err.contains("BASELINE_SYMLINK_REJECTED"), "{err}");
        git_cmd(root, &["reset", "--hard", "HEAD~1"]);
    }

    // Submodule (gitlink 160000) rejection in a committed tree.
    let head_oid = git_cmd(root, &["rev-parse", "HEAD"]);
    git_cmd(
        root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{head_oid},submod"),
        ],
    );
    git_cmd(root, &["commit", "-m", "add submodule"]);
    let sub_err = materialize_git_tree(root, "HEAD", "acdd-score-sub")
        .err()
        .expect("submodule tree must fail closed")
        .to_string();
    assert!(sub_err.contains("BASELINE_SUBMODULE_REJECTED"), "{sub_err}");
    git_cmd(root, &["reset", "--hard", "HEAD~1"]);

    // 2. Index fixture and run `acdd score --format json --base HEAD --top 5 --suggest-rules`.
    let db = root.join(".acdd/code-map.sqlite");
    pipeline::build(root, &db, None).unwrap();
    let out = run_acdd(
        root,
        &[
            "score",
            "--format",
            "json",
            "--base",
            "HEAD",
            "--top",
            "5",
            "--suggest-rules",
        ],
    );
    assert!(
        out.status.success(),
        "acdd score failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let score_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(score_json["mode"], "score");
    assert_eq!(score_json["axes"].as_array().unwrap().len(), 6);
    assert_eq!(score_json["delta"]["overall_delta"], 0.0);

    // Markdown output smoke check.
    let adapter = Adapter::default();
    let lint = crate::common::lint_of(root, &adapter);
    let md_out = run_acdd(root, &["score", "--base", "HEAD", "--suggest-rules"]);
    assert!(md_out.status.success());
    let md = String::from_utf8_lossy(&md_out.stdout);
    assert!(md.contains("Cleanliness Score"), "{md}");
    assert!(md.contains("Baseline Delta"), "{md}");
    assert!(md.contains("Findings Delta"), "{md}");

    // 3. `code.score` domain check: missing baseline, passing (full per-axis receipt), failing, freshness salt sensitivity.
    let providers = build_domain_providers(root, &adapter, &lint, Some(&db), Vec::new()).unwrap();
    let mut req = DomainCheckReq {
        run_id: "ln007-test".parse().unwrap(),
        node_cursor: "t1.build".parse().unwrap(),
        gate_id: "build".parse().unwrap(),
        workspace_root: root.to_path_buf(),
        worktree: root.to_path_buf(),
        admitted_scope: vec!["src/".to_owned()],
        changed_paths: Vec::new(),
        test_target: None,
        path_policy: WorkspacePathPolicy::from_workspace_config(
            ".acdd/state.sqlite",
            ".acdd/code-map.sqlite",
            Vec::new(),
        ),
        baseline_ref: None,
        node_tags: Vec::new(),
        deferred_public_seams: Vec::new(),
    };
    assert!(matches!(
        providers.run_check("code.score", &json!({}), &req).unwrap(),
        DomainCheckOutcome::Failed { .. }
    ));

    req.baseline_ref = Some("HEAD".to_owned());
    let pass = providers.run_check("code.score", &json!({}), &req).unwrap();
    let receipt_str = match pass {
        DomainCheckOutcome::Passed {
            ref diagnostics, ..
        } => diagnostics
            .first()
            .expect("code.score must emit receipt JSON"),
        other => panic!("expected code.score Passed, got {other:?}"),
    };
    let receipt: Value = serde_json::from_str(receipt_str).unwrap();
    assert!(receipt["before"]["overall_score"].is_number(), "{receipt}");
    assert!(receipt["after"]["overall_score"].is_number(), "{receipt}");
    assert_eq!(receipt["delta"]["axes"].as_array().unwrap().len(), 6);
    assert_eq!(receipt["baseline_oid"].as_str().unwrap().len(), 40);

    let fail = providers
        .run_check("code.score", &json!({ "min_delta": 10.0 }), &req)
        .unwrap();
    assert!(
        matches!(fail, DomainCheckOutcome::Failed { .. }),
        "{fail:?}"
    );

    let salt_a = match providers
        .observe_freshness("code.score", &json!({ "min_delta": 0.0 }), &req)
        .unwrap()
    {
        FreshnessObservation::Passed {
            execution_digest_salt: Some(s),
            ..
        } => s,
        other => panic!("expected FreshnessObservation::Passed, got {other:?}"),
    };
    let salt_b = match providers
        .observe_freshness("code.score", &json!({ "min_delta": 1.0 }), &req)
        .unwrap()
    {
        FreshnessObservation::Passed {
            execution_digest_salt: Some(s),
            ..
        } => s,
        other => panic!("expected FreshnessObservation::Passed, got {other:?}"),
    };
    assert!(salt_a.contains("baseline_oid="), "{salt_a}");
    assert_ne!(salt_a, salt_b, "freshness salt must change with min_delta");

    // 4. Draft rule suggestions MUST be non-empty, enforcing (no kind=builtin no-ops), and pass `acdd validate`.
    let suggestions = score_json["suggested_rules"]
        .as_array()
        .expect("suggested_rules must be present");
    assert!(
        !suggestions.is_empty(),
        "fixture with recurring smells must emit suggestions: {score_json}"
    );
    let mut tightened_any = false;
    let mut rules = Vec::new();
    let mut settings = Map::new();
    for s in suggestions {
        let kind = s["kind"].as_str().unwrap();
        assert!(
            matches!(kind, "settings" | "rule"),
            "unexpected non-enforcing suggestion kind: {s}"
        );
        assert!(
            s["count"].as_u64().unwrap() >= 2,
            "must filter count=1 noise: {s}"
        );
        if let Some(rule) = s.get("rule") {
            assert_ne!(
                rule["kind"], "builtin",
                "must not emit no-op builtin rule: {s}"
            );
            rules.push(rule.clone());
        }
        if let Some(setting) = s.get("setting") {
            let sid = setting["id"].as_str().unwrap().to_owned();
            if let Ok(builtin) = sid.parse::<acdd_lint::BuiltinRuleId>() {
                let default_sev = format!("{}", builtin.decl().severity);
                if setting["severity"].as_str() != Some(default_sev.as_str()) {
                    tightened_any = true;
                }
                for opt in builtin.decl().options {
                    let default_val = match opt.kind {
                        acdd_lint::OptionKind::Count(d) => Some(d),
                        acdd_lint::OptionKind::Percent(d) => Some(d),
                        _ => None,
                    };
                    if let (Some(d), Some(proposed)) =
                        (default_val, setting["options"][opt.name.as_str()].as_u64())
                    {
                        if proposed < d as u64 {
                            tightened_any = true;
                        }
                    }
                }
            }
            let mut entry = serde_json::Map::new();
            entry.insert("enabled".to_owned(), setting["enabled"].clone());
            entry.insert("severity".to_owned(), setting["severity"].clone());
            if let Some(opts) = setting.get("options").and_then(Value::as_object) {
                for (k, v) in opts {
                    entry.insert(k.clone(), v.clone());
                }
            }
            settings.insert(sid, Value::Object(entry));
        }
    }
    assert!(
        tightened_any,
        "at least one draft setting must tighten severity or thresholds beyond defaults: {suggestions:?}"
    );
    fs::create_dir_all(root.join(".acdd/lint")).unwrap();
    fs::write(root.join("acdd.yaml"), "lint_dirs:\n  - .acdd/lint\n").unwrap();
    let mut doc = Map::new();
    if !rules.is_empty() {
        doc.insert("rules".to_owned(), Value::Array(rules));
    }
    if !settings.is_empty() {
        doc.insert("settings".to_owned(), Value::Object(settings));
    }
    fs::write(
        root.join(".acdd/lint/draft.yaml"),
        serde_yaml::to_string(&Value::Object(doc)).unwrap(),
    )
    .unwrap();
    let val = run_acdd(root, &["validate", "--format", "json"]);
    let val_json: Value = serde_json::from_slice(&val.stdout).unwrap();
    let lint_ok = val_json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["code"] == "LINT_CONFIG_VALID" && d["status"] == "pass");
    assert!(lint_ok, "acdd validate rejected draft rules: {val_json}");

    // Freshness salt changes when worktree lint config changes (min_delta held fixed at 0.0).
    let salt_after_lint = match providers
        .observe_freshness("code.score", &json!({ "min_delta": 0.0 }), &req)
        .unwrap()
    {
        FreshnessObservation::Passed {
            execution_digest_salt: Some(s),
            ..
        } => s,
        other => panic!("expected FreshnessObservation::Passed, got {other:?}"),
    };
    assert_ne!(
        salt_a, salt_after_lint,
        "freshness salt must change when worktree lint config changes"
    );
}
