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

fn init_git_repo(root: &Path) {
    git_cmd(root, &["init", "-b", "main"]);
    git_cmd(root, &["config", "user.email", "test@example.com"]);
    git_cmd(root, &["config", "user.name", "Test"]);
    git_cmd(root, &["config", "commit.gpgsign", "false"]);
    git_cmd(root, &["add", "."]);
    git_cmd(root, &["commit", "-m", "baseline"]);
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
    init_git_repo(root);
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
    let (oid, mat) = materialize_git_tree(root, "HEAD", "acdd-score-test", false).unwrap();
    assert!(!oid.is_empty());
    assert!(mat.path().join("src/lib.rs").is_file());
    let mat_path = mat.path().to_path_buf();
    drop(mat);
    assert!(!mat_path.exists(), "ScopedTempDir must clean up on drop");
    assert!(
        materialize_git_tree(root, "refs/heads/does-not-exist", "acdd-score-test", false).is_err()
    );

    // Symlink rejection in a committed tree.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("src/lib.rs", root.join("link.rs")).unwrap();
        git_cmd(root, &["add", "link.rs"]);
        git_cmd(root, &["commit", "-m", "add symlink"]);
        let err = materialize_git_tree(root, "HEAD", "acdd-score-sym", false)
            .err()
            .expect("symlink tree must fail closed")
            .to_string();
        assert!(err.contains("BASELINE_SYMLINK_REJECTED"), "{err}");
        let (_oid_skip, mat_skip) =
            materialize_git_tree(root, "HEAD", "acdd-score-sym-skip", true).unwrap();
        assert!(mat_skip.path().join("src/lib.rs").is_file());
        assert!(
            std::fs::symlink_metadata(mat_skip.path().join("link.rs")).is_err(),
            "skipped symlink must not be materialized on disk"
        );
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
    let sub_err = materialize_git_tree(root, "HEAD", "acdd-score-sub", false)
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
    assert_eq!(score_json["axes"].as_array().unwrap().len(), 7);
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
        candidate_tree: None,
        gate_trees: Default::default(),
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
    assert_eq!(receipt["delta"]["axes"].as_array().unwrap().len(), 7);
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
                assert!(
                    setting.get("options").is_none()
                        || setting["options"].as_object().is_some_and(|o| o.is_empty()),
                    "setting suggestion must preserve calibrated built-in option defaults: {setting}"
                );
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

const AUDIT_GATES: [&str; 4] = [
    "audit.metrics_hygiene",
    "audit.logic_duplication",
    "audit.security_boundaries",
    "audit.architecture_contracts",
];

#[test]
fn debloat_workflow_end_to_end_improves_score_and_records_receipt() {
    let dir = ScopedTempDir::create("contextunity-test-ln007-debloat").unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();
    // Baseline bloated fixture: entry-point reaches symbols so duplication_dead_weight is not
    // floored at 0.0, allowing remediation to raise and regression to lower the overall score.
    fs::write(
        root.join("src/lib.rs"),
        "pub fn alpha() -> i32 { 1 }\n\
         pub fn beta() -> i32 { 2 }\n\
         pub fn dup_a(x: i32) -> i32 {\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}\n\
         pub fn dup_b(x: i32) -> i32 {\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}\n\
         pub fn helper_1(x: i32) -> i32 { x + 1 }\n\
         pub fn helper_2(x: i32) -> i32 { x + 2 }\n\
         pub fn helper_3(x: i32) -> i32 { x + 3 }\n\
         pub fn helper_4(x: i32) -> i32 { x + 4 }\n\
         pub fn helper_5(x: i32) -> i32 { x + 5 }\n\
         pub fn helper_6(x: i32) -> i32 { x + 6 }\n\
         pub fn main() {\n\
             let _ = (alpha(), beta(), dup_a(1), dup_b(2));\n\
             let _ = (helper_1(1), helper_2(1), helper_3(1), helper_4(1), helper_5(1), helper_6(1));\n\
         }\n",
    )
    .unwrap();
    init_git_repo(root);

    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::create_dir_all(root.join(".acdd/lint")).unwrap();
    fs::write(root.join("acdd.yaml"), "lint_dirs:\n  - .acdd/lint\n").unwrap();
    fs::write(
        root.join(".acdd/workflows/debloat-local.yaml"),
        "version: 2\ninherit: debloat\ncommands:\n  verify_all: \"true\"\n",
    )
    .unwrap();
    git_cmd(root, &["add", "."]);
    git_cmd(root, &["commit", "-m", "add debloat overlay"]);

    // Embedded `debloat` resolves with unbound verify_all (fails closed until bound).
    let unbound = run_acdd(
        root,
        &[
            "start",
            "--goal",
            "Debloat unbound check",
            "--workflow",
            "debloat",
            "--in-place",
            "--format",
            "json",
        ],
    );
    assert!(
        !unbound.status.success(),
        "unbound embedded debloat must fail closed"
    );

    let db = root.join(".acdd/code-map.sqlite");
    pipeline::build(root, &db, None).unwrap();

    // Start ephemeral debloat run using overlay binding verify_all.
    let start = run_acdd(
        root,
        &[
            "start",
            "--goal",
            "Debloat synthetic fixture",
            "--workflow",
            ".acdd/workflows/debloat-local.yaml",
            "--in-place",
            "--format",
            "json",
        ],
    );
    assert!(
        start.status.success(),
        "acdd start failed: {}\n{}",
        String::from_utf8_lossy(&start.stdout),
        String::from_utf8_lossy(&start.stderr)
    );
    let start_json: Value = serde_json::from_slice(&start.stdout).unwrap();
    let start_payload = &start_json["Start"];
    let target_base_commit = start_payload["run"]["target_base_commit"]
        .as_str()
        .expect("target_base_commit")
        .to_owned();
    let run_id = start_payload["run"]["run_id"]
        .as_str()
        .unwrap_or_else(|| panic!("missing run_id in start_json: {start_json}"))
        .to_owned();
    let cursors: Vec<&str> = start_payload["gate_plan"]
        .as_array()
        .expect("gate_plan")
        .iter()
        .filter_map(|g| g["cursor"].as_str())
        .collect();
    let mut expected_cursors: Vec<&str> = AUDIT_GATES.to_vec();
    expected_cursors.extend([
        "triage",
        "plan",
        "remediate",
        "lock_rules",
        "review",
        "verify_score",
        "handoff",
    ]);
    assert_eq!(cursors, expected_cursors);

    let run_step = |args: &[&str], label: &str| -> Value {
        let out = run_acdd(root, args);
        assert!(
            out.status.success(),
            "{label} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)
    };

    let pass_gate = |run: &str, gate: &str, worker: &str| {
        run_step(
            &[
                "claim", gate, "--run", run, "--worker", worker, "--format", "json",
            ],
            &format!("claim {gate}"),
        );
        run_step(
            &[
                "submit", gate, "--run", run, "--worker", worker, "--action", "pass", "--format",
                "json",
            ],
            &format!("submit {gate}"),
        );
    };

    // 1. audit.* (parallel) -> triage reject -> re-audit -> triage pass -> plan
    assert_triage_reject_reactivates_audit_children(&run_id, &run_step, &pass_gate);
    pass_gate(&run_id, "plan", "w-plan");

    // 2. remediate: deduplicate and remove swallowed errors in src/lib.rs.
    run_step(
        &[
            "claim",
            "remediate",
            "--run",
            &run_id,
            "--worker",
            "w-build",
            "--format",
            "json",
        ],
        "claim remediate",
    );
    fs::write(
        root.join("src/lib.rs"),
        "pub fn alpha() -> i32 { 1 }\n\
         pub fn beta() -> i32 { 2 }\n\
         pub fn compute(x: i32) -> i32 {\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}\n\
         pub fn helper_1(x: i32) -> i32 { x + 1 }\n\
         pub fn helper_2(x: i32) -> i32 { x + 2 }\n\
         pub fn helper_3(x: i32) -> i32 { x + 3 }\n\
         pub fn helper_4(x: i32) -> i32 { x + 4 }\n\
         pub fn helper_5(x: i32) -> i32 { x + 5 }\n\
         pub fn helper_6(x: i32) -> i32 { x + 6 }\n\
         pub fn main() {\n\
             let _ = (alpha(), beta(), compute(1));\n\
             let _ = (helper_1(1), helper_2(1), helper_3(1), helper_4(1), helper_5(1), helper_6(1));\n\
         }\n",
    )
    .unwrap();
    pipeline::build(root, &db, None).unwrap();
    run_step(
        &[
            "submit",
            "remediate",
            "--run",
            &run_id,
            "--worker",
            "w-build",
            "--action",
            "pass",
            "--format",
            "json",
        ],
        "submit remediate",
    );

    // 3. lock_rules: install a locked lint rule and pass lint.lint.
    run_step(
        &[
            "claim",
            "lock_rules",
            "--run",
            &run_id,
            "--worker",
            "w-build",
            "--format",
            "json",
        ],
        "claim lock_rules",
    );
    fs::write(
        root.join(".acdd/lint/locked.yaml"),
        "settings:\n  syntax.swallowed_error:\n    enabled: true\n    severity: error\n",
    )
    .unwrap();
    let verify_lock = &run_step(
        &[
            "verify",
            "lock_rules",
            "--run",
            &run_id,
            "--worker",
            "w-build",
            "--format",
            "json",
        ],
        "verify lock_rules",
    )["Verify"];
    assert_eq!(verify_lock["passed"], true, "{verify_lock}");
    run_step(
        &[
            "submit",
            "lock_rules",
            "--run",
            &run_id,
            "--worker",
            "w-build",
            "--action",
            "pass",
            "--format",
            "json",
        ],
        "submit lock_rules",
    );

    // 3b. review: independent reviewer approves before verify_score runs.
    pass_gate(&run_id, "review", "w-reviewer");

    // 4. verify_score: first prove a score-regressing candidate fails closed against pre-debloat baseline.
    let clean_lib = fs::read_to_string(root.join("src/lib.rs")).unwrap();
    run_step(
        &[
            "claim",
            "verify_score",
            "--run",
            &run_id,
            "--worker",
            "w-verify",
            "--format",
            "json",
        ],
        "claim verify_score",
    );
    fs::write(
        root.join("src/lib.rs"),
        format!(
            "{clean_lib}\n\
             pub fn reg_a(x: i32) -> i32 {{\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}}\n\
             pub fn reg_b(x: i32) -> i32 {{\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}}\n\
             pub fn reg_c(x: i32) -> i32 {{\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}}\n\
             pub fn reg_d(x: i32) -> i32 {{\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}}\n\
             pub fn reg_e(x: i32) -> i32 {{\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}}\n\
             pub fn reg_f(x: i32) -> i32 {{\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d * 5\n}}\n\
             pub fn reg_swallow(r: Result<(), ()>) {{ let _ = r; }}\n\
             pub fn reg_swallow2(r: Result<(), ()>) {{ let _ = r; }}\n\
             pub fn reg_big(x: i32) -> i32 {{\n\
                 if x > 0 {{\n\
                     if x > 1 {{\n\
                         if x > 2 {{\n\
                             if x > 3 {{\n\
                                 if x > 4 {{\n\
                                     if x > 5 {{\n\
                                         if x > 6 {{ return 7; }}\n\
                                     }}\n\
                                 }}\n\
                             }}\n\
                         }}\n\
                     }}\n\
                 }}\n\
                 0\n\
             }}\n"
        ),
    )
    .unwrap();
    pipeline::build(root, &db, None).unwrap();
    let reg_out = run_acdd(
        root,
        &[
            "verify",
            "verify_score",
            "--run",
            &run_id,
            "--worker",
            "w-verify",
            "--format",
            "json",
        ],
    );
    let reg_json: Value = serde_json::from_slice(&reg_out.stdout).unwrap_or(Value::Null);
    let reg_stderr = String::from_utf8_lossy(&reg_out.stderr);
    assert!(
        !reg_out.status.success() || reg_json["Verify"]["passed"] == false,
        "regressing candidate must fail verify_score: status={} out={} err={reg_stderr}",
        reg_out.status,
        String::from_utf8_lossy(&reg_out.stdout),
    );
    let reg_failed_score = reg_stderr.contains("code.score regressed")
        || reg_json["Verify"]["check_results"]
            .as_array()
            .is_some_and(|arr| {
                arr.iter()
                    .any(|c| c["domain"] == "code" && c["check"] == "score" && c["passed"] == false)
            });
    assert!(
        reg_failed_score,
        "regressing verify_score must report code.score regression: out={reg_json} err={reg_stderr}"
    );
    let blocked_submit = run_acdd(
        root,
        &[
            "submit",
            "verify_score",
            "--run",
            &run_id,
            "--worker",
            "w-verify",
            "--action",
            "pass",
            "--format",
            "json",
        ],
    );
    let blocked_submit_err = String::from_utf8_lossy(&blocked_submit.stderr);
    assert!(
        !blocked_submit.status.success() && blocked_submit_err.contains("TASK_PROOF_UNOBSERVED"),
        "submit verify_score must fail with TASK_PROOF_UNOBSERVED after score regression: {blocked_submit_err}"
    );
    let blocked_reg_handoff = run_acdd(
        root,
        &[
            "claim",
            "handoff",
            "--run",
            &run_id,
            "--worker",
            "reviewer-reg",
            "--format",
            "json",
        ],
    );
    let blocked_reg_handoff_err = String::from_utf8_lossy(&blocked_reg_handoff.stderr);
    assert!(
        !blocked_reg_handoff.status.success()
            && blocked_reg_handoff_err.contains("GATE_VERIFICATION_FAILED")
            && blocked_reg_handoff_err.contains("in status 'pending'"),
        "claim handoff must fail with GATE_VERIFICATION_FAILED after score regression: {blocked_reg_handoff_err}"
    );
    // Restore remediated code and verify_score passes with strictly improved score vs target_base_commit.
    fs::write(root.join("src/lib.rs"), &clean_lib).unwrap();
    pipeline::build(root, &db, None).unwrap();
    let verify_score = &run_step(
        &[
            "verify",
            "verify_score",
            "--run",
            &run_id,
            "--worker",
            "w-verify",
            "--format",
            "json",
        ],
        "verify verify_score",
    )["Verify"];
    assert_eq!(verify_score["passed"], true, "{verify_score}");
    let score_check = verify_score["check_results"]
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find(|c| c["domain"] == "code" && c["check"] == "score")
        })
        .unwrap_or_else(|| panic!("code.score check result must be recorded: {verify_score}"));
    assert_eq!(score_check["passed"], true, "{score_check}");
    let receipt_str = score_check["diagnostics"][0]
        .as_str()
        .expect("code.score receipt json");
    let receipt: Value = serde_json::from_str(receipt_str).unwrap();
    assert_eq!(
        receipt["baseline_oid"].as_str(),
        Some(target_base_commit.as_str()),
        "code.score must compare against pre-debloat target_base_commit: {receipt}"
    );
    let overall_before = receipt["delta"]["overall_before"].as_f64().unwrap();
    let overall_after = receipt["delta"]["overall_after"].as_f64().unwrap();
    assert!(
        overall_after > overall_before,
        "expected score_after > score_before strictly on bloated fixture: {receipt}"
    );
    run_step(
        &[
            "submit",
            "verify_score",
            "--run",
            &run_id,
            "--worker",
            "w-verify",
            "--action",
            "pass",
            "--format",
            "json",
        ],
        "submit verify_score",
    );

    // 5. handoff (independent worker).
    run_step(
        &[
            "claim",
            "handoff",
            "--run",
            &run_id,
            "--worker",
            "reviewer-1",
            "--format",
            "json",
        ],
        "claim handoff",
    );
    let handoff = &run_step(
        &[
            "submit",
            "handoff",
            "--run",
            &run_id,
            "--worker",
            "reviewer-1",
            "--action",
            "pass",
            "--format",
            "json",
        ],
        "submit handoff",
    )["Submit"];
    assert_eq!(handoff["run_status"], "completed", "{handoff}");
    let handoff_checks = handoff["receipt"]["need_proofs"]["verify_score"]["check_results"]
        .as_array()
        .unwrap_or_else(|| {
            panic!("handoff receipt must carry verify_score check_results: {handoff}")
        });
    let handoff_score = handoff_checks
        .iter()
        .find(|c| c["domain"] == "code" && c["check"] == "score")
        .unwrap_or_else(|| panic!("handoff receipt missing code.score: {handoff}"));
    let handoff_score_json: Value =
        serde_json::from_str(handoff_score["diagnostics"][0].as_str().unwrap()).unwrap();
    assert!(
        handoff_score_json["delta"]["overall_after"]
            .as_f64()
            .unwrap()
            > handoff_score_json["delta"]["overall_before"]
                .as_f64()
                .unwrap(),
        "handoff receipt scorecard must record strict improvement: {handoff_score_json}"
    );
    // Durable post-prune check: tombstone summary_json persists need_proofs.verify_score scorecard.
    let backend =
        acdd_state::store::sqlite::SqliteStateBackend::open(root.join(".acdd/state.sqlite"))
            .unwrap();
    let tombstone = acdd_state::store::traits::StateReader::load_tombstone(
        &backend,
        &acdd_core::contracts::ids::RunId::new(&run_id).unwrap(),
    )
    .unwrap()
    .expect("completed ephemeral debloat run must persist tombstone");
    let tomb_summary: Value = serde_json::from_str(&tombstone.summary_json).unwrap();
    let tomb_checks = tomb_summary["need_proofs"]["verify_score"]["check_results"]
        .as_array()
        .unwrap_or_else(|| panic!("tombstone summary_json missing need_proofs: {tomb_summary}"));
    let tomb_score = tomb_checks
        .iter()
        .find(|c| c["domain"] == "code" && c["check"] == "score")
        .unwrap_or_else(|| panic!("tombstone summary_json missing code.score: {tomb_summary}"));
    let tomb_score_json: Value =
        serde_json::from_str(tomb_score["diagnostics"][0].as_str().unwrap()).unwrap();
    assert!(
        tomb_score_json["delta"]["overall_after"].as_f64().unwrap()
            > tomb_score_json["delta"]["overall_before"].as_f64().unwrap(),
        "tombstone summary_json must preserve strict improvement: {tomb_score_json}"
    );

    // 6. Fail-closed verify_all: failing command must block verify_score.
    assert_verify_all_failure_blocks_debloat(root, &run_step);

    // 7. Divergent explicit --target-base in managed worktree mode binds target_base_commit to that ref.
    assert_divergent_target_base_worktree_start(root, &run_step);
}

fn assert_triage_reject_reactivates_audit_children(
    run_id: &str,
    run_step: &dyn Fn(&[&str], &str) -> Value,
    pass_gate: &dyn Fn(&str, &str, &str),
) {
    for gate in AUDIT_GATES {
        pass_gate(run_id, gate, "w-auditor");
    }
    run_step(
        &[
            "claim",
            "triage",
            "--run",
            run_id,
            "--worker",
            "w-triage-r1",
            "--format",
            "json",
        ],
        "claim triage r1",
    );
    run_step(
        &[
            "submit",
            "triage",
            "--run",
            run_id,
            "--worker",
            "w-triage-r1",
            "--action",
            "reject",
            "--findings",
            r#"{"summary":"need deeper proof","items":[{"severity":"high","message":"incomplete trace","remediation":"re-run audit"}]}"#,
            "--format",
            "json",
        ],
        "reject triage r1",
    );
    let next = run_step(
        &["next", "--run", run_id, "--format", "json"],
        "next after triage reject",
    );
    let next_str = next.to_string();
    for gate in AUDIT_GATES {
        assert!(
            next_str.contains(gate),
            "expected {gate} ready after triage reject: {next_str}"
        );
    }
    for gate in AUDIT_GATES {
        pass_gate(run_id, gate, "w-auditor-r2");
    }
    pass_gate(run_id, "triage", "w-triage-r2");
}

fn assert_divergent_target_base_worktree_start(
    root: &Path,
    run_step: &dyn Fn(&[&str], &str) -> Value,
) {
    let main_oid = git_cmd(root, &["rev-parse", "HEAD"]);
    git_cmd(root, &["branch", "other", "HEAD~1"]);
    let other_oid = git_cmd(root, &["rev-parse", "other"]);
    assert_ne!(main_oid, other_oid);
    let custom_wt = root.join(".worktrees/explicit-divergent");
    let custom_wt_str = custom_wt.to_string_lossy().into_owned();
    let div_start = run_step(
        &[
            "start",
            "--goal",
            "Debloat divergent target base",
            "--workflow",
            ".acdd/workflows/debloat-local.yaml",
            "--target-base",
            "other",
            "--worktree-path",
            &custom_wt_str,
            "--format",
            "json",
        ],
        "start divergent target-base run",
    );
    assert_eq!(
        div_start["Start"]["run"]["target_base_commit"].as_str(),
        Some(other_oid.as_str()),
        "explicit --target-base must bind target_base_commit to ref start commit: {div_start}"
    );
    let wt_head = git_cmd(&custom_wt, &["rev-parse", "HEAD"]);
    assert_eq!(
        wt_head, other_oid,
        "managed checkout HEAD must equal recorded target_base_commit"
    );
    // Linked checkout with --target-base HEAD must resolve HEAD in source (linked), not primary (main).
    fs::create_dir_all(custom_wt.join(".acdd/workflows")).unwrap();
    fs::write(
        custom_wt.join(".acdd/workflows/debloat-local.yaml"),
        "version: 2\ninherit: debloat\ncommands:\n  verify_all: \"true\"\n",
    )
    .unwrap();
    git_cmd(&custom_wt, &["add", ".acdd/workflows/debloat-local.yaml"]);
    git_cmd(&custom_wt, &["commit", "-m", "linked workflow"]);
    let linked_oid = git_cmd(&custom_wt, &["rev-parse", "HEAD"]);
    assert_ne!(linked_oid, main_oid);
    let linked_start_out = run_acdd(
        &custom_wt,
        &[
            "start",
            "--goal",
            "Debloat linked HEAD base",
            "--workflow",
            ".acdd/workflows/debloat-local.yaml",
            "--target-base",
            "HEAD",
            "--worktree",
            "--format",
            "json",
        ],
    );
    assert!(
        linked_start_out.status.success(),
        "linked start failed: {}",
        String::from_utf8_lossy(&linked_start_out.stderr)
    );
    let linked_start: Value = serde_json::from_slice(&linked_start_out.stdout).unwrap();
    let linked_wt_str = linked_start["Start"]["run"]["worktree"]
        .as_str()
        .expect("linked worktree");
    assert_eq!(
        linked_start["Start"]["run"]["target_base_commit"].as_str(),
        Some(linked_oid.as_str()),
        "linked --target-base HEAD must record linked HEAD: {linked_start}"
    );
    assert_eq!(
        git_cmd(Path::new(linked_wt_str), &["rev-parse", "HEAD"]),
        linked_oid,
        "linked --target-base HEAD checkout must start at linked HEAD, not primary HEAD"
    );
    git_cmd(root, &["worktree", "remove", "--force", linked_wt_str]);
    git_cmd(root, &["worktree", "remove", "--force", &custom_wt_str]);
}

fn assert_verify_all_failure_blocks_debloat(
    root: &Path,
    run_step: &dyn Fn(&[&str], &str) -> Value,
) {
    fs::write(
        root.join(".acdd/workflows/debloat-fail.yaml"),
        "version: 2\ninherit: debloat\ncommands:\n  verify_all: \"false\"\n",
    )
    .unwrap();
    let fail_start = run_step(
        &[
            "start",
            "--goal",
            "Debloat verify_all fail check",
            "--workflow",
            ".acdd/workflows/debloat-fail.yaml",
            "--in-place",
            "--format",
            "json",
        ],
        "start fail run",
    );
    let fail_run_id = fail_start["Start"]["run"]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    for gate in AUDIT_GATES {
        run_step(
            &[
                "claim",
                gate,
                "--run",
                &fail_run_id,
                "--worker",
                "w-fail-auditor",
                "--format",
                "json",
            ],
            &format!("claim {gate} (fail run)"),
        );
        run_step(
            &[
                "submit",
                gate,
                "--run",
                &fail_run_id,
                "--worker",
                "w-fail-auditor",
                "--action",
                "pass",
                "--format",
                "json",
            ],
            &format!("submit {gate} (fail run)"),
        );
    }
    for action in ["claim", "submit"] {
        let mut args = vec![
            action,
            "triage",
            "--run",
            &fail_run_id,
            "--worker",
            "w-fail-triage",
        ];
        if action == "submit" {
            args.extend(["--action", "pass"]);
        }
        args.extend(["--format", "json"]);
        run_step(&args, &format!("{action} triage (fail run)"));
    }
    for gate in ["plan", "remediate", "lock_rules"] {
        run_step(
            &[
                "claim",
                gate,
                "--run",
                &fail_run_id,
                "--worker",
                "w-fail",
                "--format",
                "json",
            ],
            &format!("claim {gate} (fail run)"),
        );
        if gate == "lock_rules" {
            run_step(
                &[
                    "verify",
                    gate,
                    "--run",
                    &fail_run_id,
                    "--worker",
                    "w-fail",
                    "--format",
                    "json",
                ],
                "verify lock_rules (fail run)",
            );
        }
        run_step(
            &[
                "submit",
                gate,
                "--run",
                &fail_run_id,
                "--worker",
                "w-fail",
                "--action",
                "pass",
                "--format",
                "json",
            ],
            &format!("submit {gate} (fail run)"),
        );
    }
    for action in ["claim", "submit"] {
        let mut args = vec![
            action,
            "review",
            "--run",
            &fail_run_id,
            "--worker",
            "w-fail-rev",
        ];
        if action == "submit" {
            args.extend(["--action", "pass"]);
        }
        args.extend(["--format", "json"]);
        run_step(&args, &format!("{action} review (fail run)"));
    }
    run_step(
        &[
            "claim",
            "verify_score",
            "--run",
            &fail_run_id,
            "--worker",
            "w-fail",
            "--format",
            "json",
        ],
        "claim verify_score (fail run)",
    );
    let fail_verify = run_acdd(
        root,
        &[
            "verify",
            "verify_score",
            "--run",
            &fail_run_id,
            "--worker",
            "w-fail",
            "--format",
            "json",
        ],
    );
    let fail_verify_json: Value =
        serde_json::from_slice(&fail_verify.stdout).unwrap_or(Value::Null);
    let fail_stderr = String::from_utf8_lossy(&fail_verify.stderr);
    assert!(
        !fail_verify.status.success() || fail_verify_json["Verify"]["passed"] == false,
        "failing verify_all must fail verify_score: out={fail_verify_json} err={fail_stderr}"
    );
    assert!(
        fail_verify_json["Verify"]["exit_code"].as_i64() == Some(1)
            || fail_stderr.contains("exited with Some(1)"),
        "verify_all: false must report exit_code 1: out={fail_verify_json} err={fail_stderr}"
    );
    let backend =
        acdd_state::store::sqlite::SqliteStateBackend::open(root.join(".acdd/state.sqlite"))
            .unwrap();
    let fail_snap = acdd_state::store::traits::StateReader::load_run_graph(
        &backend,
        &acdd_core::contracts::ids::RunId::new(&fail_run_id).unwrap(),
    )
    .unwrap()
    .expect("fail run graph must exist");
    let fail_trace = fail_snap
        .traces
        .iter()
        .rev()
        .find(|t| t.node_id.as_str() == "root:verify_score")
        .expect("verify_score trace must be persisted even on verify_all failure");
    assert_eq!(fail_trace.exit_code, Some(1), "{fail_trace:?}");
    let fail_score_check = fail_trace
        .check_results
        .iter()
        .find(|c| c.domain == "code" && c.check == "score")
        .expect("code.score must still run when verify_all fails");
    assert!(
        fail_score_check.passed,
        "code.score must pass while verify_all fails: {fail_score_check:?}"
    );
    let blocked_fail_submit = run_acdd(
        root,
        &[
            "submit",
            "verify_score",
            "--run",
            &fail_run_id,
            "--worker",
            "w-fail",
            "--action",
            "pass",
            "--format",
            "json",
        ],
    );
    let blocked_fail_submit_err = String::from_utf8_lossy(&blocked_fail_submit.stderr);
    assert!(
        !blocked_fail_submit.status.success()
            && blocked_fail_submit_err.contains("TASK_PROOF_UNOBSERVED"),
        "submit verify_score must fail with TASK_PROOF_UNOBSERVED after verify_all failure: {blocked_fail_submit_err}"
    );
    let blocked_handoff = run_acdd(
        root,
        &[
            "claim",
            "handoff",
            "--run",
            &fail_run_id,
            "--worker",
            "reviewer-fail",
            "--format",
            "json",
        ],
    );
    let blocked_handoff_err = String::from_utf8_lossy(&blocked_handoff.stderr);
    assert!(
        !blocked_handoff.status.success()
            && blocked_handoff_err.contains("GATE_VERIFICATION_FAILED")
            && blocked_handoff_err.contains("in status 'pending'"),
        "claim handoff must fail with GATE_VERIFICATION_FAILED when verify_score failed: {blocked_handoff_err}"
    );
}

#[test]
fn cold_build_emits_link_wait_and_ci_scripts_guard_acdd_temp_prefixes() {
    let dir = acdd_core::fs::temp::ScopedTempDir::create("pf012-telemetry-").unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "pub fn f() -> i32 { 1 }\n").unwrap();
    let db = dir.path().join(".acdd/code-map.sqlite");
    let report = acdd_index::pipeline::build(dir.path(), &db, None).unwrap();
    let link_wait = report["link_wait_ms"]
        .as_f64()
        .expect("link_wait_ms emitted");
    assert!(link_wait >= 0.0, "link_wait_ms must be non-negative");
    let sum: f64 = [
        "scan_ms",
        "extract_wall_ms",
        "components_ms",
        "persist_ms",
        "link_wait_ms",
        "verify_ms",
        "publish_ms",
    ]
    .into_iter()
    .map(|k| report[k].as_f64().unwrap_or_else(|| panic!("missing {k}")))
    .sum();
    let elapsed = report["elapsed_ms"].as_f64().expect("elapsed_ms emitted");
    assert!(
        sum > 0.0 && sum <= elapsed + 50.0 && elapsed >= sum * 0.5,
        "phase sum {sum} must reconcile positively with elapsed {elapsed}"
    );

    let leak_probe = dir.path().join("tmp-probe");
    std::fs::create_dir_all(leak_probe.join("contextunity-test-one")).unwrap();
    std::fs::create_dir_all(leak_probe.join("acdd-two")).unwrap();
    std::fs::create_dir_all(leak_probe.join("unrelated-dir")).unwrap();
    for rel in ["scripts/check-full-repo.sh", "scripts/test-macos-ssh.sh"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(r#""$dir"/contextunity-test-* "$dir"/acdd-*"#),
            "{rel} must watch both contextunity-test-* and acdd-* inside run_tmp"
        );
    }
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/check-full-repo.sh");
    let fn_text = std::fs::read_to_string(&script)
        .unwrap()
        .lines()
        .skip_while(|l| !l.starts_with("count_tmp_leaks_in_dir()"))
        .take_while(|l| *l != "}")
        .collect::<Vec<_>>()
        .join("\n")
        + "\n}";
    let out = std::process::Command::new("bash")
        .args([
            "-c",
            &format!("{fn_text}\ncount_tmp_leaks_in_dir \"$1\""),
            "_",
            &leak_probe.to_string_lossy(),
        ])
        .output()
        .expect("run count_tmp_leaks_in_dir");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "2");
}
