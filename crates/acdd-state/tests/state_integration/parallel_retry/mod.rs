//! End-to-end integration matrices for parallel `retry: failed_only` (`Prism`),
//! target-node freshness (`Resonator`), and `PreparedSubmit` crash recovery without
//! reviving `when: false` skipped nodes.

use super::common::{git_ok, write_profile};
use acdd_core::contracts::ids::{RunId, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::response::{Detail, ResponsePolicy};
use acdd_core::subsystems::SubsystemRegistry;
use acdd_state::context::ClaimResp;
use acdd_state::types::{
    FindingItem, FindingSeverity, GateNodeRecord, NodeStatus, RejectionFindings, RejectionKind,
    RunStatus, SubmitAction,
};
use acdd_state::usecases::config::StateEngineConfig;
use acdd_state::usecases::dto::{
    ClaimReq, StartReq, StartResp, StatusReq, StatusResp, SubmitReq, SubmitResp, VerifyReq,
};
use acdd_state::usecases::{
    StateCommand, StateCommandOutput, StateEngine, StateQuery, StateQueryEngine, StateQueryOutput,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use tempfile::TempDir;

fn engine_config(root: &Path) -> StateEngineConfig {
    StateEngineConfig {
        workspace_root: root.to_path_buf(),
        worktree: root.to_path_buf(),
        state_db_override: Some(root.join(".acdd/state.sqlite")),
        code_db_path: None,
        spec_collections: BTreeMap::new(),
        workflows_dirs: Vec::new(),
        linked_workspaces: BTreeMap::new(),
        modules: SubsystemRegistry::default(),
        response_policy: ResponsePolicy::default(),
        retain_traces: 5,
        max_snapshot_file_bytes: None,
        allowed_binary_extensions: None,
        claim_envelope_budget: None,
    }
}

fn open_engine(root: &Path) -> StateEngine {
    StateEngine::open(
        engine_config(root),
        Arc::new(CompositeDomainProvider::default()),
    )
    .expect("open engine")
}

fn init_repo(workflow_yaml: &str) -> (TempDir, PathBuf, StateEngine, String) {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path().to_path_buf();
    for (rel, body) in [
        (".gitignore", ".acdd/\n"),
        ("src/lib.rs", "pub fn v() -> u32 { 1 }\n"),
    ] {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().expect("parent")).expect("mkdir parent");
        fs::write(p, body).expect("write fixture");
    }
    let wf_rel = write_profile(&root, "parallel_retry.yaml", workflow_yaml);
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.name", "Test"][..],
        &["config", "user.email", "test@example.com"][..],
        &["config", "commit.gpgsign", "false"][..],
        &["add", "."][..],
        &["commit", "-m", "init"][..],
        &["checkout", "-b", "run/parallel-retry"][..],
    ] {
        git_ok(&root, args);
    }
    let eng = open_engine(&root);
    (tmp, root, eng, wf_rel)
}

fn start_run(eng: &StateEngine, wf_rel: &str) -> StartResp {
    match eng
        .execute(StateCommand::Start(StartReq {
            goal: Some("Parallel retry E2E".to_owned()),
            workflow: Some(wf_rel.to_owned()),
            scope: vec!["src/lib.rs".to_owned()],
            in_place: false,
            ..StartReq::default()
        }))
        .expect("start run")
    {
        StateCommandOutput::Start(resp) => *resp,
        other => panic!("expected Start output, got {other:?}"),
    }
}

fn claim_gate(eng: &StateEngine, run_id: &RunId, gate: &str, worker: &str) -> ClaimResp {
    match eng
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(run_id.to_string()),
            node: Some(gate.to_owned()),
            worker_id: WorkerId::new(worker).expect("worker id"),
            force: false,
            worktree: None,
            session_fingerprint: None,
            steal_remote: false,
            detail: Detail::Compact,
        }))
        .expect("claim gate")
    {
        StateCommandOutput::Claim(resp) => *resp,
        other => panic!("expected Claim output, got {other:?}"),
    }
}

fn verify_gate(eng: &StateEngine, run_id: &RunId, gate: &str, worker: &str, claim_revision: u32) {
    match eng
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(run_id.to_string()),
            node: gate.to_owned(),
            worker_id: Some(WorkerId::new(worker).expect("worker id")),
            test_target: None,
            claim_revision: Some(claim_revision),
            worktree: None,
        }))
        .expect("verify gate")
    {
        StateCommandOutput::Verify(_) => {}
        other => panic!("expected Verify output, got {other:?}"),
    }
}

fn submit_gate(
    eng: &StateEngine,
    run_id: &RunId,
    gate: &str,
    worker: &str,
    claim_revision: u32,
    action: SubmitAction,
    rejection_findings: Option<RejectionFindings>,
) -> Result<SubmitResp, AcddError> {
    eng.execute(StateCommand::Submit(Box::new(SubmitReq {
        run: Some(run_id.to_string()),
        node: gate.to_owned(),
        action,
        worker_id: WorkerId::new(worker).expect("worker id"),
        claim_revision: Some(claim_revision),
        test_target: None,
        rejection_findings,
        custom_evidence: (gate == "checks.b" && action == SubmitAction::Pass)
            .then(|| serde_json::json!({})),
        verified_invariants: Vec::new(),
        summary: None,
        allow_main: false,
        worktree: None,
    })))
    .map(|out| match out {
        StateCommandOutput::Submit(resp) => *resp,
        other => panic!("expected Submit output, got {other:?}"),
    })
}

fn status_of(root: &Path, run_id: &RunId) -> StatusResp {
    let q = StateQueryEngine::open_read_only(
        engine_config(root),
        Arc::new(CompositeDomainProvider::default()),
    )
    .expect("open query engine");
    match q
        .query(StateQuery::Status(StatusReq {
            run: Some(run_id.to_string()),
        }))
        .expect("status")
    {
        StateQueryOutput::Status(resp) => *resp,
        other => panic!("expected Status output, got {other:?}"),
    }
}

fn node_of<'a>(status: &'a StatusResp, node_id: &str) -> &'a GateNodeRecord {
    status
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == node_id)
        .unwrap_or_else(|| panic!("missing node '{node_id}'"))
}

fn assert_precompleted_skip(status: &StatusResp, node_id: &str, context: &str) {
    let node = node_of(status, node_id);
    assert_eq!(
        node.status,
        NodeStatus::Completed,
        "{context}: status (nodes={:?})",
        status
            .nodes
            .iter()
            .map(|n| (n.node_id.as_str(), n.status))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        node.claim_revision, 0,
        "{context}: skipped node must never be claimed/revived"
    );
    assert!(
        node.accepted_tree.is_none(),
        "{context}: skipped node must have no accepted_tree"
    );
}

fn defect_findings(message: &str) -> RejectionFindings {
    RejectionFindings {
        kind: RejectionKind::defect(),
        summary: message.to_owned(),
        blackboard_message_id: None,
        items: vec![FindingItem {
            severity: FindingSeverity::High,
            path: Some("src/lib.rs".to_owned()),
            message: message.to_owned(),
            remediation: "fix and retry".to_owned(),
        }],
    }
}

fn parallel_workflow(retry: &str, shard_a_cmd: bool, shard_b_save: &str) -> String {
    let proof_a = if shard_a_cmd {
        "proof: command\n        command: ok_cmd"
    } else {
        "proof: none"
    };
    let save_b = if shard_b_save == "commit" {
        "save: commit"
    } else {
        "save: none"
    };
    format!(
        r#"
version: 2
inherit: none
tags: [docs]
git: {{ isolation: worktree, worktrees: manual }}
commands:
  ok_cmd: "true"
agents:
  builder: {{ mode: subagent }}
  reviewer: {{ mode: subagent }}
proofs:
  rev:
    rejection_kinds: [defect]
    schema:
      type: object
gates:
  - id: build
    agent: builder
    proof: none
    save: none
    pass: checks
  - id: checks
    mode: parallel
    retry: {retry}
    fail:
      defect: build
    gates:
      - id: a
        agent: reviewer
        {proof_a}
        save: none
      - id: b
        agent: reviewer
        proof: rev
        {save_b}
      - id: c
        agent: reviewer
        when: "docs"
        proof: none
        save: none
  - id: done
    agent: builder
    proof: none
    save: none
"#
    )
}

#[test]
fn prism_parallel_retry_matrix_preserves_skipped_and_completed_nodes() {
    let cases = [
        ("failed_only", NodeStatus::Completed),
        ("all", NodeStatus::Ready),
    ];
    for (retry, expected_a_after_rebuild) in cases {
        let (_tmp, root, eng, wf) = init_repo(&parallel_workflow(retry, false, "none"));
        let run_id = start_run(&eng, &wf).run.run_id;

        let b1 = claim_gate(&eng, &run_id, "build", "w-build");
        submit_gate(
            &eng,
            &run_id,
            "build",
            "w-build",
            b1.claim_revision,
            SubmitAction::Pass,
            None,
        )
        .expect("build pass 1");

        let st = status_of(&root, &run_id);
        assert_precompleted_skip(&st, "root:checks.c", "initial skip");

        let a1 = claim_gate(&eng, &run_id, "checks.a", "w-a");
        submit_gate(
            &eng,
            &run_id,
            "checks.a",
            "w-a",
            a1.claim_revision,
            SubmitAction::Pass,
            None,
        )
        .expect("checks.a pass 1");

        let s1 = claim_gate(&eng, &run_id, "checks.b", "w-b");
        submit_gate(
            &eng,
            &run_id,
            "checks.b",
            "w-b",
            s1.claim_revision,
            SubmitAction::Reject,
            Some(defect_findings("broken check b")),
        )
        .expect("checks.b defect");

        let b2 = claim_gate(&eng, &run_id, "build", "w-build");
        submit_gate(
            &eng,
            &run_id,
            "build",
            "w-build",
            b2.claim_revision,
            SubmitAction::Pass,
            None,
        )
        .expect("build pass 2");

        let st_retry = status_of(&root, &run_id);
        assert_eq!(
            node_of(&st_retry, "root:checks.a").status,
            expected_a_after_rebuild,
            "retry={retry}: checks.a status after rebuild"
        );
        assert_eq!(
            node_of(&st_retry, "root:checks.b").status,
            NodeStatus::Ready,
            "retry={retry}: failed shard must reset"
        );
        assert_precompleted_skip(&st_retry, "root:checks.c", "after rebuild");

        if retry == "all" {
            let a2 = claim_gate(&eng, &run_id, "checks.a", "w-a");
            submit_gate(
                &eng,
                &run_id,
                "checks.a",
                "w-a",
                a2.claim_revision,
                SubmitAction::Pass,
                None,
            )
            .expect("checks.a pass 2");
        }
        let s2 = claim_gate(&eng, &run_id, "checks.b", "w-b");
        submit_gate(
            &eng,
            &run_id,
            "checks.b",
            "w-b",
            s2.claim_revision,
            SubmitAction::Pass,
            None,
        )
        .expect("checks.b pass 2");

        assert_precompleted_skip(&status_of(&root, &run_id), "root:checks.c", "before done");
        let d = claim_gate(&eng, &run_id, "done", "w-build");
        let done = submit_gate(
            &eng,
            &run_id,
            "done",
            "w-build",
            d.claim_revision,
            SubmitAction::Pass,
            None,
        )
        .expect("done pass");
        assert_eq!(done.run_status, RunStatus::Completed);
    }
}

#[test]
fn resonator_requires_fresh_trace_on_parallel_command_shard_without_reviving_skipped() {
    let (_tmp, root, eng, wf) = init_repo(&parallel_workflow("failed_only", true, "none"));
    let run_id = start_run(&eng, &wf).run.run_id;

    let b1 = claim_gate(&eng, &run_id, "build", "w-build");
    submit_gate(
        &eng,
        &run_id,
        "build",
        "w-build",
        b1.claim_revision,
        SubmitAction::Pass,
        None,
    )
    .expect("build pass");

    let a1 = claim_gate(&eng, &run_id, "checks.a", "w-a");
    let err = submit_gate(
        &eng,
        &run_id,
        "checks.a",
        "w-a",
        a1.claim_revision,
        SubmitAction::Pass,
        None,
    )
    .expect_err("missing trace must fail closed via Resonator");
    assert_eq!(err.code, ErrorCode::TaskProofUnobserved);

    verify_gate(&eng, &run_id, "checks.a", "w-a", a1.claim_revision);
    let sub = |g, w, r, a, f| submit_gate(&eng, &run_id, g, w, r, a, f);
    let (rej, pass) = (SubmitAction::Reject, SubmitAction::Pass);
    let d = Some(defect_findings("retry"));
    sub("checks.a", "w-a", a1.claim_revision, rej, d).expect("rej a");
    let b2 = claim_gate(&eng, &run_id, "build", "w-build");
    sub("build", "w-build", b2.claim_revision, pass, None).expect("b2");
    let a1 = claim_gate(&eng, &run_id, "checks.a", "w-a");
    let e = sub("checks.a", "w-a", a1.claim_revision, pass, None).unwrap_err();
    assert_eq!(e.code, ErrorCode::TaskProofUnobserved);
    verify_gate(&eng, &run_id, "checks.a", "w-a", a1.claim_revision);
    submit_gate(
        &eng,
        &run_id,
        "checks.a",
        "w-a",
        a1.claim_revision,
        SubmitAction::Pass,
        None,
    )
    .expect("fresh trace allows pass");

    let s1 = claim_gate(&eng, &run_id, "checks.b", "w-b");
    submit_gate(
        &eng,
        &run_id,
        "checks.b",
        "w-b",
        s1.claim_revision,
        SubmitAction::Pass,
        None,
    )
    .expect("checks.b pass");

    let st = status_of(&root, &run_id);
    assert_precompleted_skip(&st, "root:checks.c", "after resonator pass");
    assert_eq!(node_of(&st, "root:checks").status, NodeStatus::Completed);
}

#[test]
fn prepared_submit_crash_recovery_in_parallel_retry_leaves_no_orphan_commit() {
    const SELF_TEST: &str =
        "state_integration::parallel_retry::prepared_submit_crash_recovery_in_parallel_retry_leaves_no_orphan_commit";
    if let Ok(repo_str) = std::env::var("ACDD_PARALLEL_FP_REPO") {
        let root = Path::new(&repo_str);
        let run_id =
            RunId::new(std::env::var("ACDD_PARALLEL_FP_RUN").expect("run")).expect("run id");
        let rev: u32 = std::env::var("ACDD_PARALLEL_FP_REV")
            .expect("rev")
            .parse()
            .expect("parse rev");
        let eng = open_engine(root);
        submit_gate(
            &eng,
            &run_id,
            "checks.b",
            "w-b",
            rev,
            SubmitAction::Pass,
            None,
        )
        .expect("failpoint child should exit before returning");
        return;
    }

    let (_tmp, root, eng, wf) = init_repo(&parallel_workflow("failed_only", false, "commit"));
    let run_id = start_run(&eng, &wf).run.run_id;

    let b1 = claim_gate(&eng, &run_id, "build", "w-build");
    submit_gate(
        &eng,
        &run_id,
        "build",
        "w-build",
        b1.claim_revision,
        SubmitAction::Pass,
        None,
    )
    .expect("build pass");

    let a1 = claim_gate(&eng, &run_id, "checks.a", "w-a");
    submit_gate(
        &eng,
        &run_id,
        "checks.a",
        "w-a",
        a1.claim_revision,
        SubmitAction::Pass,
        None,
    )
    .expect("checks.a pass");

    let sub = |g, w, r, a, f| submit_gate(&eng, &run_id, g, w, r, a, f);
    let (rej, pass) = (SubmitAction::Reject, SubmitAction::Pass);
    let s0 = claim_gate(&eng, &run_id, "checks.b", "w-b");
    let d = Some(defect_findings("r"));
    sub("checks.b", "w-b", s0.claim_revision, rej, d).expect("rej b");
    let b2 = claim_gate(&eng, &run_id, "build", "w-build");
    sub("build", "w-build", b2.claim_revision, pass, None).expect("b2");
    let s1 = claim_gate(&eng, &run_id, "checks.b", "w-b");
    fs::write(root.join("src/lib.rs"), "pub fn v() -> u32 { 99 }\n").expect("edit lib.rs");

    let exe = std::env::current_exe().expect("current_exe");
    let status = Command::new(exe)
        .args(["--exact", SELF_TEST, "--nocapture"])
        .env("ACDD_FAILPOINT", "submit_commit_after_git:exit")
        .env("ACDD_PARALLEL_FP_REPO", &root)
        .env("ACDD_PARALLEL_FP_RUN", run_id.as_str())
        .env("ACDD_PARALLEL_FP_REV", s1.claim_revision.to_string())
        .status()
        .expect("spawn failpoint child");
    assert_eq!(status.code(), Some(137), "child must exit on failpoint");
    assert_eq!(git_ok(&root, &["rev-list", "--count", "main..HEAD"]), "1");
    let head_oid = git_ok(&root, &["rev-parse", "HEAD"]);

    let resp = submit_gate(
        &eng,
        &run_id,
        "checks.b",
        "w-b",
        s1.claim_revision,
        SubmitAction::Pass,
        None,
    )
    .expect("retry after failpoint must recover idempotently");
    assert_eq!(
        resp.committed_oid.as_ref().map(|c| c.as_str()),
        Some(head_oid.as_str())
    );
    assert_eq!(git_ok(&root, &["rev-list", "--count", "main..HEAD"]), "1");

    let st = status_of(&root, &run_id);
    assert_eq!(node_of(&st, "root:checks").status, NodeStatus::Completed);
    assert_eq!(node_of(&st, "root:checks.a").status, NodeStatus::Completed);
    assert_precompleted_skip(&st, "root:checks.c", "after failpoint recovery");
}
