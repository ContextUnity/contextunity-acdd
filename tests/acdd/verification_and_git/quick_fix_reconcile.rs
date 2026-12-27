//! End-to-end tests for `code.diff_bounds`, `minor_defect -> quick_fix -> deliver`,
//! `protected_paths` vs `allow_protected_paths`, universal `reconcile`, and `hotfix.yaml`.

use super::super::support::{
    base_engine_config, git_cmd, init_git_repo_on_branch, pass_review_json, TestProvider,
};
use acdd_core::contracts::ids::{GateId, NodeCursor, RunId, TreeOid, WorkerId};
use acdd_core::errors::ErrorCode;
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq};
use acdd_state::types::{
    FindingItem, FindingSeverity, NodeStatus, RejectionFindings, RejectionKind, SubmitAction,
};
use acdd_state::usecases::dto::{ClaimReq, StartReq, StatusReq, SubmitReq, VerifyReq};
use acdd_state::usecases::{
    StateCommand, StateCommandOutput, StateEngine, StateQuery, StateQueryEngine, StateQueryOutput,
};
use acdd_state::workflow::resolve_workflow_ref_with_dirs;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

fn write_spec(repo: &Path, name: &str, scope: &str) -> String {
    let rel = format!("docs/milestones/{name}.md");
    std::fs::create_dir_all(repo.join("docs/milestones")).unwrap();
    std::fs::write(
        repo.join(&rel),
        format!(
            "---\nid: {name}\ntitle: {name}\nstatus: planned\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [{scope}]\n```\n"
        ),
    )
    .unwrap();
    rel
}

fn commit_all(repo: &Path, msg: &str) {
    let _ = git_cmd(repo, &["add", "."]);
    let _ = git_cmd(repo, &["commit", "-m", msg]);
}

fn minor_defect_findings(summary: &str) -> RejectionFindings {
    RejectionFindings {
        kind: RejectionKind::new("minor_defect").unwrap(),
        summary: summary.to_owned(),
        blackboard_message_id: None,
        items: vec![FindingItem {
            severity: FindingSeverity::Low,
            path: Some("src/lib.rs".to_owned()),
            message: "minor nit".to_owned(),
            remediation: "apply bounded fix".to_owned(),
        }],
    }
}

fn claim_node(eng: &StateEngine, rid: &str, node: &str, worker: &str) -> u32 {
    let StateCommandOutput::Claim(c) = eng
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.to_owned()),
            node: Some(node.to_owned()),
            worker_id: WorkerId::new(worker).unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
        .unwrap()
    else {
        panic!("expected claim");
    };
    c.claim_revision
}

fn verify_node(eng: &StateEngine, rid: &str, node: &str, worker: &str, rev: u32) {
    eng.execute(StateCommand::Verify(VerifyReq {
        run: Some(rid.to_owned()),
        node: node.to_owned(),
        worker_id: Some(WorkerId::new(worker).unwrap()),
        claim_revision: Some(rev),
        test_target: None,
        worktree: None,
    }))
    .unwrap();
}

fn submit_pass(
    eng: &StateEngine,
    rid: &str,
    node: &str,
    worker: &str,
    rev: u32,
    evidence: Option<Value>,
) -> Result<StateCommandOutput, acdd_core::errors::AcddError> {
    eng.execute(StateCommand::Submit(Box::new(SubmitReq {
        run: Some(rid.to_owned()),
        node: node.to_owned(),
        worker_id: WorkerId::new(worker).unwrap(),
        claim_revision: Some(rev),
        action: SubmitAction::Pass,
        test_target: None,
        custom_evidence: evidence,
        rejection_findings: None,
        verified_invariants: Vec::new(),
        summary: None,
        allow_main: true,
        worktree: None,
    })))
}

fn submit_reject(
    eng: &StateEngine,
    rid: &str,
    node: &str,
    worker: &str,
    rev: u32,
    findings: RejectionFindings,
) {
    eng.execute(StateCommand::Submit(Box::new(SubmitReq {
        run: Some(rid.to_owned()),
        node: node.to_owned(),
        worker_id: WorkerId::new(worker).unwrap(),
        claim_revision: Some(rev),
        action: SubmitAction::Reject,
        test_target: None,
        custom_evidence: None,
        rejection_findings: Some(findings),
        verified_invariants: Vec::new(),
        summary: None,
        allow_main: true,
        worktree: None,
    })))
    .unwrap();
}

fn node_status(query: &StateQueryEngine, run_id: &str, node_id: &str) -> Option<NodeStatus> {
    let StateQueryOutput::Status(status) = query
        .query(StateQuery::Status(StatusReq {
            run: Some(run_id.to_owned()),
        }))
        .unwrap()
    else {
        panic!("expected status output");
    };
    status
        .nodes
        .into_iter()
        .find(|n| n.node_id.as_str() == node_id)
        .map(|n| n.status)
}

#[test]
fn code_diff_bounds_enforces_line_limit_and_new_file_ban() {
    let tmp = ScopedTempDir::create("contextunity-test-diff-bounds").unwrap();
    let repo = tmp.path();
    init_git_repo_on_branch(repo, "main");
    let t1 = TreeOid::new(git_cmd(repo, &["rev-parse", "HEAD^{tree}"])).unwrap();

    // Bounded edit (+2 changed lines, no new files) -> Pass.
    std::fs::write(
        repo.join("src/lib.rs"),
        "pub fn base() -> i32 { 2 }\npub fn ok() {}\n",
    )
    .unwrap();
    commit_all(repo, "t2 bounded");
    let t2_ok = TreeOid::new(git_cmd(repo, &["rev-parse", "HEAD^{tree}"])).unwrap();

    // Over-budget edit (+30 lines) -> Fail.
    let mut big = String::from("pub fn base() -> i32 { 2 }\n");
    for i in 0..30 {
        big.push_str(&format!("pub fn f{i}() {{}}\n"));
    }
    std::fs::write(repo.join("src/lib.rs"), big).unwrap();
    commit_all(repo, "t2 over budget");
    let t2_big = TreeOid::new(git_cmd(repo, &["rev-parse", "HEAD^{tree}"])).unwrap();

    // New file added -> Fail when allow_new_files=false.
    std::fs::write(repo.join("src/lib.rs"), "pub fn base() -> i32 { 2 }\n").unwrap();
    std::fs::write(repo.join("src/extra.rs"), "pub fn e() {}\n").unwrap();
    commit_all(repo, "t2 new file");
    let t2_new = TreeOid::new(git_cmd(repo, &["rev-parse", "HEAD^{tree}"])).unwrap();

    let adapter = acdd_core::config::Adapter::default();
    let arch = acdd_lint::ArchitectureConfig::default();
    let provider = contextunity_acdd::state_bridge::build_domain_providers(
        repo,
        &adapter,
        &arch,
        None,
        vec![],
    )
    .expect("domain providers");
    let make_req = |cand: Option<TreeOid>, gate_trees: BTreeMap<String, TreeOid>| DomainCheckReq {
        run_id: RunId::new("run-db").unwrap(),
        node_cursor: "t1.quick_fix".parse::<NodeCursor>().unwrap(),
        gate_id: GateId::new("quick_fix").unwrap(),
        workspace_root: repo.to_path_buf(),
        worktree: repo.to_path_buf(),
        admitted_scope: vec!["src/**".to_owned()],
        changed_paths: vec![],
        test_target: None,
        path_policy: WorkspacePathPolicy::default(),
        baseline_ref: None,
        node_tags: vec![],
        deferred_public_seams: vec![],
        candidate_tree: cand,
        gate_trees,
    };
    let params = json!({
        "against_gate": "review",
        "max_changed_lines": 25,
        "allow_new_files": false,
    });
    let with_review = BTreeMap::from([("review".to_owned(), t1.clone())]);

    let ok_res = provider
        .run_check(
            "code.diff_bounds",
            &params,
            &make_req(Some(t2_ok), with_review.clone()),
        )
        .unwrap();
    assert!(
        matches!(ok_res, DomainCheckOutcome::Passed { .. }),
        "{ok_res:?}"
    );

    let big_res = provider
        .run_check(
            "code.diff_bounds",
            &params,
            &make_req(Some(t2_big), with_review.clone()),
        )
        .unwrap();
    assert!(
        matches!(big_res, DomainCheckOutcome::Failed { ref summary, .. } if summary.contains("max_changed_lines")),
        "{big_res:?}"
    );

    let new_res = provider
        .run_check(
            "code.diff_bounds",
            &params,
            &make_req(Some(t2_new.clone()), with_review),
        )
        .unwrap();
    assert!(
        matches!(new_res, DomainCheckOutcome::Failed { ref summary, .. } if summary.contains("new files disallowed")),
        "{new_res:?}"
    );

    let allow_new_params = json!({
        "against_gate": "review",
        "max_changed_lines": 25,
        "allow_new_files": true,
    });
    let allowed = provider
        .run_check(
            "code.diff_bounds",
            &allow_new_params,
            &make_req(
                Some(t2_new.clone()),
                BTreeMap::from([("review".to_owned(), t1)]),
            ),
        )
        .unwrap();
    assert!(
        matches!(allowed, DomainCheckOutcome::Passed { .. }),
        "{allowed:?}"
    );

    // Binary file rewrite + 2-line edit -> Fail closed (must not count binary diff as 0 lines).
    std::fs::remove_file(repo.join("src/extra.rs")).unwrap();
    std::fs::write(repo.join("src/blob.bin"), [0u8, 1, 2]).unwrap();
    commit_all(repo, "t1 bin seed");
    let t1_bin = TreeOid::new(git_cmd(repo, &["rev-parse", "HEAD^{tree}"])).unwrap();
    std::fs::write(
        repo.join("src/lib.rs"),
        "pub fn base() -> i32 { 3 }\npub fn b_ok() {}\n",
    )
    .unwrap();
    let big_bin: Vec<u8> = (0u32..5000).map(|i| (i % 251) as u8).collect();
    std::fs::write(repo.join("src/blob.bin"), &big_bin).unwrap();
    commit_all(repo, "t2 bin rewrite");
    let t2_bin = TreeOid::new(git_cmd(repo, &["rev-parse", "HEAD^{tree}"])).unwrap();

    let missing_base = provider
        .run_check(
            "code.diff_bounds",
            &params,
            &make_req(Some(t2_new), BTreeMap::new()),
        )
        .unwrap();
    assert!(
        matches!(missing_base, DomainCheckOutcome::Failed { ref summary, .. } if summary.contains("no non-zero")),
        "{missing_base:?}"
    );

    let bin_res = provider
        .run_check(
            "code.diff_bounds",
            &params,
            &make_req(
                Some(t2_bin),
                BTreeMap::from([("review".to_owned(), t1_bin)]),
            ),
        )
        .unwrap();
    assert!(
        matches!(bin_res, DomainCheckOutcome::Failed { ref summary, .. } if summary.contains("binary files disallowed") && summary.contains("src/blob.bin")),
        "{bin_res:?}"
    );
}

#[test]
fn quick_fix_reconcile_protected_paths_and_hotfix_e2e() {
    let tmp = ScopedTempDir::create("contextunity-test-qf-e2e").unwrap();
    let repo = tmp.path();
    init_git_repo_on_branch(repo, "main");
    let spec = write_spec(repo, "AC-QF", "src/lib.rs");
    std::fs::create_dir_all(repo.join(".acdd/workflows")).unwrap();
    std::fs::write(
        repo.join(".acdd/workflows/qf.yaml"),
        r#"version: 2
inherit: code
git: { isolation: in_place, worktrees: manual }
commands:
  build_check: { command: "true" }
  verify_all: { command: "true" }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: snapshot
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          contours: [claims]
          independent_from: [build]
          save: { readonly: { immutable: true } }
          pass: deliver
          on_exhausted: rearchitect
          fail:
            architectural_drift: { to: rearchitect, reset_context: true }
            defect: build
            minor_defect: quick_fix
        - id: quick_fix
          agent: builder
          proof: command
          command: build_check
          checks:
            - check: code.diff_bounds
              with:
                against_gate: build
                max_changed_lines: 25
                allow_new_files: false
          save: snapshot
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          independent_from: [build, quick_fix]
          need:
            - any_of: [review, quick_fix]
          context: [code.review_signals]
          save: { commit: { immutable: true } }
          fail: build
        - id: rearchitect
          agent: architect
          pass: build
          max_attempts: 3
  - id: reconcile
    agent: builder
    proof: reconcile
    scope: ["paths.docs", ".acdd/lint/**"]
    allow_protected_paths: [".acdd/lint/**"]
    save: commit
    pass: run_tests
  - id: run_tests
    command: verify_all
    proof: command
    pass: handoff
    fail: polish
  - id: polish
    agent: builder
    scope: ["paths.docs"]
    command: verify_all
    proof: command
    pass: run_tests
  - id: handoff
    agent: independent_reviewer
    save: { handoff: { immutable: true, commit_scope: true, archive: true, prune: true } }
"#,
    )
    .unwrap();
    commit_all(repo, "seed qf");

    let cfg = base_engine_config(repo);
    let adapter = acdd_core::config::Adapter::default();
    let arch = acdd_lint::ArchitectureConfig::default();
    let prov = contextunity_acdd::state_bridge::build_domain_providers(
        repo,
        &adapter,
        &arch,
        None,
        vec![],
    )
    .expect("domain providers");
    let eng = StateEngine::open(cfg.clone(), Arc::clone(&prov)).unwrap();
    let q = StateQueryEngine::open_read_only(cfg, prov).unwrap();

    let StateCommandOutput::Start(started) = eng
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(spec),
            workflow: Some(".acdd/workflows/qf.yaml".to_owned()),
            in_place: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected start");
    };
    let rid = started.run.run_id.to_string();

    // Protected path write (.acdd/lint/**) fails closed on task build.
    let b1 = claim_node(&eng, &rid, "t1.build", "b1");
    std::fs::create_dir_all(repo.join(".acdd/lint")).unwrap();
    std::fs::write(repo.join(".acdd/lint/rules.yaml"), "rules: []\n").unwrap();
    std::fs::write(repo.join("src/lib.rs"), "pub fn base() -> i32 { 10 }\n").unwrap();
    let blocked = submit_pass(&eng, &rid, "t1.build", "b1", b1, None).unwrap_err();
    assert_eq!(blocked.code, ErrorCode::OutOfScopeChanges, "{blocked}");
    std::fs::remove_dir_all(repo.join(".acdd/lint")).unwrap();

    // Path A: build (T1) -> review rejects minor_defect -> quick_fix (T2) -> deliver (T2) without build mismatch!
    submit_pass(&eng, &rid, "t1.build", "b1", b1, None).unwrap();

    let r1 = claim_node(&eng, &rid, "t1.review", "r1");
    submit_reject(
        &eng,
        &rid,
        "t1.review",
        "r1",
        r1,
        minor_defect_findings("tiny nit"),
    );
    assert_eq!(
        node_status(&q, &rid, "task:t1:quick_fix"),
        Some(NodeStatus::Ready)
    );

    let qf1 = claim_node(&eng, &rid, "t1.quick_fix", "b2");
    std::fs::write(repo.join("src/lib.rs"), "pub fn base() -> i32 { 11 }\n").unwrap();
    verify_node(&eng, &rid, "t1.quick_fix", "b2", qf1);
    submit_pass(&eng, &rid, "t1.quick_fix", "b2", qf1, None).unwrap();

    let d1 = claim_node(&eng, &rid, "t1.deliver", "r2");
    submit_pass(&eng, &rid, "t1.deliver", "r2", d1, None).unwrap();

    // After tasks complete, reconcile becomes Ready!
    assert_eq!(
        node_status(&q, &rid, "root:reconcile"),
        Some(NodeStatus::Ready)
    );

    // Zero-edit reconcile passes cleanly with proofs.reconcile, opening run_tests.
    let rec = claim_node(&eng, &rid, "reconcile", "b1");
    submit_pass(
        &eng,
        &rid,
        "reconcile",
        "b1",
        rec,
        Some(json!({
            "decision": "pass",
            "summary": "all surfaces reconciled",
            "dispositions": [{"surface": "docs", "status": "unchanged", "reason": "no doc changes"}]
        })),
    )
    .unwrap();
    assert_eq!(
        node_status(&q, &rid, "root:run_tests"),
        Some(NodeStatus::Ready)
    );

    // Verify run_tests -> polish -> run_tests loop-back works cleanly without TASK_CANDIDATE_MISMATCH.
    let rt1 = claim_node(&eng, &rid, "run_tests", "ops");
    submit_reject(
        &eng,
        &rid,
        "run_tests",
        "ops",
        rt1,
        RejectionFindings {
            kind: RejectionKind::defect(),
            summary: "needs polish".to_owned(),
            blackboard_message_id: None,
            items: vec![FindingItem {
                severity: FindingSeverity::Low,
                path: None,
                message: "doc".to_owned(),
                remediation: "polish".to_owned(),
            }],
        },
    );
    assert_eq!(
        node_status(&q, &rid, "root:polish"),
        Some(NodeStatus::Ready)
    );

    let pol = claim_node(&eng, &rid, "polish", "b1");
    verify_node(&eng, &rid, "polish", "b1", pol);
    submit_pass(&eng, &rid, "polish", "b1", pol, None).unwrap();

    let rt2 = claim_node(&eng, &rid, "run_tests", "ops");
    verify_node(&eng, &rid, "run_tests", "ops", rt2);
    submit_pass(&eng, &rid, "run_tests", "ops", rt2, None).unwrap();

    // Verify hotfix.yaml resolves without reconcile gate.
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let hotfix =
        resolve_workflow_ref_with_dirs(".acdd/workflows/hotfix.yaml", Some(repo_root), None, None)
            .unwrap();
    assert!(!hotfix.gates.iter().any(|g| g.id == "reconcile"));

    // Verify code.yaml defaults.
    let code_p = resolve_workflow_ref_with_dirs("code", None, None, None).unwrap();
    assert!(code_p.protected_paths.iter().any(|p| p == ".acdd/lint/**"));
    let rec_gate = code_p.gates.iter().find(|g| g.id == "reconcile").unwrap();
    assert_eq!(
        rec_gate.allow_protected_paths,
        vec![".acdd/lint/**".to_owned()]
    );
    assert_eq!(code_p.limits.max_review_cycles, 5);
}

#[test]
fn normal_review_pass_cancels_quick_fix() {
    let tmp = ScopedTempDir::create("contextunity-test-qf-cancel").unwrap();
    let repo = tmp.path();
    init_git_repo_on_branch(repo, "main");
    let spec = write_spec(repo, "AC-QFC", "src/lib.rs");
    std::fs::create_dir_all(repo.join(".acdd/workflows")).unwrap();
    std::fs::write(
        repo.join(".acdd/workflows/qfc.yaml"),
        r#"version: 2
inherit: code
git: { isolation: in_place, worktrees: manual }
commands:
  build_check: { command: "true" }
  verify_all: { command: "true" }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: snapshot
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          contours: [claims]
          independent_from: [build]
          save: { readonly: { immutable: true } }
          pass: deliver
          fail:
            defect: build
            minor_defect: quick_fix
        - id: quick_fix
          agent: builder
          proof: command
          command: build_check
          checks:
            - check: code.diff_bounds
              with:
                against_gate: build
                max_changed_lines: 25
                allow_new_files: false
          save: snapshot
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          independent_from: [build, quick_fix]
          need:
            - any_of: [review, quick_fix]
          save: { commit: { immutable: true } }
          fail: build
  - id: done
    agent: independent_reviewer
    save: none
"#,
    )
    .unwrap();
    commit_all(repo, "seed qfc");

    let cfg = base_engine_config(repo);
    let prov = TestProvider::full_composite();
    let eng = StateEngine::open(cfg.clone(), Arc::clone(&prov)).unwrap();
    let q = StateQueryEngine::open_read_only(cfg, prov).unwrap();
    let StateCommandOutput::Start(started) = eng
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(spec),
            workflow: Some(".acdd/workflows/qfc.yaml".to_owned()),
            in_place: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected start");
    };
    let rid = started.run.run_id.to_string();

    let b = claim_node(&eng, &rid, "t1.build", "b1");
    submit_pass(&eng, &rid, "t1.build", "b1", b, None).unwrap();

    let r = claim_node(&eng, &rid, "t1.review", "r1");
    submit_pass(
        &eng,
        &rid,
        "t1.review",
        "r1",
        r,
        Some(pass_review_json(&["claims"], "looks good")),
    )
    .unwrap();

    let d = claim_node(&eng, &rid, "t1.deliver", "r2");
    submit_pass(&eng, &rid, "t1.deliver", "r2", d, None).unwrap();

    assert_eq!(
        node_status(&q, &rid, "task:t1:quick_fix"),
        Some(NodeStatus::Cancelled)
    );
}
