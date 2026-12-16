use super::super::support::{
    base_engine_config, git_cmd, init_git_repo_on_branch, pass_review_json, TestProvider,
};
use super::GIT_E2E_PROFILE;
use crate::common::Workspace;
use acdd_core::contracts::ids::WorkerId;
use acdd_core::errors::ErrorCode;
use acdd_state::types::{
    FindingItem, FindingSeverity, NodeStatus, RejectionFindings, RejectionKind, RunStatus,
    SubmitAction,
};
use acdd_state::usecases::dto::{ClaimReq, ListReq, StartReq, SubmitReq, SyncReq, VerifyReq};
use acdd_state::usecases::{
    StateCommand, StateCommandOutput, StateEngine, StateQuery, StateQueryEngine, StateQueryOutput,
};
use std::fs;
use std::path::PathBuf;

#[test]
fn git_verify_submit_commit_and_archive_e2e() {
    let ws = Workspace::new();
    init_git_repo_on_branch(ws.root(), "main");
    ws.write(".acdd/workflows/e2e.yaml", GIT_E2E_PROFILE);
    ws.write(
        "docs/milestones/AC-010-e2e.md",
        r#"---
id: AC-010
title: E2E Git Flow
status: planned
---

# E2E Git Flow

### task: t1
```yaml
task_ref: t1
target: Implement t1
scope: [src/lib.rs]
```
"#,
    );
    git_cmd(
        ws.root(),
        &[
            "add",
            ".acdd/workflows/e2e.yaml",
            "docs/milestones/AC-010-e2e.md",
        ],
    );
    git_cmd(ws.root(), &["commit", "-m", "add e2e spec and profile"]);

    let cfg = base_engine_config(ws.root());
    let engine = StateEngine::open(cfg.clone(), TestProvider::full_composite()).unwrap();

    let StateCommandOutput::Start(started) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some("docs/milestones/AC-010-e2e.md".to_owned()),
            workflow: Some(".acdd/workflows/e2e.yaml".to_owned()),
            worktree: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let rid = started.run.run_id.to_string();

    let w_build = WorkerId::new("builder-1").unwrap();
    let w_rev = WorkerId::new("reviewer-1").unwrap();

    // 1. Build gate: verify -> immutable drift caught.
    let StateCommandOutput::Claim(c_build) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.clone()),
            node: Some("t1.build".to_owned()),
            worker_id: w_build.clone(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
        .unwrap()
    else {
        panic!("expected ClaimResp");
    };
    let task_wt = PathBuf::from(&c_build.worktree);
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(rid.clone()),
            node: "t1.build".to_owned(),
            worker_id: Some(w_build.clone()),
            test_target: None,
            claim_revision: Some(c_build.claim_revision),
            worktree: None,
        }))
        .unwrap();
    fs::write(task_wt.join("src/lib.rs"), "pub fn feat() -> i32 { 42 }\n").unwrap();
    let immut_err = engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.build".to_owned(),
            action: SubmitAction::Pass,
            worker_id: w_build.clone(),
            claim_revision: Some(c_build.claim_revision),
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })))
        .unwrap_err();
    assert_eq!(immut_err.code, ErrorCode::TaskCandidateMismatch);

    // Re-claim with a fresh session fingerprint (`--force` updates `claim_tree`), verify, and pass build.
    let StateCommandOutput::Claim(c_build3) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.clone()),
            node: Some("t1.build".to_owned()),
            worker_id: w_build.clone(),
            session_fingerprint: Some("s-reclaim-2".to_owned()),
            force: true,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
        .unwrap()
    else {
        panic!("expected ClaimResp");
    };
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(rid.clone()),
            node: "t1.build".to_owned(),
            worker_id: Some(w_build.clone()),
            test_target: None,
            claim_revision: Some(c_build3.claim_revision),
            worktree: None,
        }))
        .unwrap();
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.build".to_owned(),
            action: SubmitAction::Pass,
            worker_id: w_build.clone(),
            claim_revision: Some(c_build3.claim_revision),
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })))
        .unwrap();

    // 3. Review gate: same worker rejected (TaskReviewNotIndependent), distinct reviewer Reject -> Pass.
    let StateCommandOutput::Claim(c_rev_self) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.clone()),
            node: Some("t1.review".to_owned()),
            worker_id: w_build.clone(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
        .unwrap()
    else {
        panic!("expected ClaimResp");
    };
    let review_ev = pass_review_json(&["claims"], "verified feat");
    let self_err = engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.review".to_owned(),
            action: SubmitAction::Pass,
            worker_id: w_build.clone(),
            claim_revision: Some(c_rev_self.claim_revision),
            test_target: None,
            rejection_findings: None,
            custom_evidence: Some(review_ev.clone()),
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })))
        .unwrap_err();
    assert_eq!(self_err.code, ErrorCode::TaskReviewNotIndependent);

    let StateCommandOutput::Claim(c_rev1) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.clone()),
            node: Some("t1.review".to_owned()),
            worker_id: w_rev.clone(),
            session_fingerprint: None,
            force: true,
            steal_remote: true,
            worktree: None,
            detail: Default::default(),
        }))
        .unwrap()
    else {
        panic!("expected ClaimResp");
    };
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.review".to_owned(),
            action: SubmitAction::Reject,
            worker_id: w_rev.clone(),
            claim_revision: Some(c_rev1.claim_revision),
            test_target: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::defect(),
                summary: "add doc comment".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::Low,
                    path: Some("src/lib.rs".to_owned()),
                    message: "missing docs".to_owned(),
                    remediation: "add ///".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })))
        .unwrap();

    // Pass build again -> pass review (plumbing commit) -> pass deliver.
    let StateCommandOutput::Claim(c_build4) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.clone()),
            node: Some("t1.build".to_owned()),
            worker_id: w_build.clone(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
        .unwrap()
    else {
        panic!("expected ClaimResp");
    };
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(rid.clone()),
            node: "t1.build".to_owned(),
            worker_id: Some(w_build.clone()),
            test_target: None,
            claim_revision: Some(c_build4.claim_revision),
            worktree: None,
        }))
        .unwrap();
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.build".to_owned(),
            action: SubmitAction::Pass,
            worker_id: w_build.clone(),
            claim_revision: Some(c_build4.claim_revision),
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })))
        .unwrap();

    let StateCommandOutput::Claim(c_rev2) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.clone()),
            node: Some("t1.review".to_owned()),
            worker_id: w_rev.clone(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
        .unwrap()
    else {
        panic!("expected ClaimResp");
    };
    let StateCommandOutput::Submit(rev_pass) = engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.review".to_owned(),
            action: SubmitAction::Pass,
            worker_id: w_rev.clone(),
            claim_revision: Some(c_rev2.claim_revision),
            test_target: None,
            rejection_findings: None,
            custom_evidence: Some(review_ev),
            verified_invariants: Vec::new(),
            summary: Some("review ok".to_owned()),
            allow_main: false,
            worktree: None,
        })))
        .unwrap()
    else {
        panic!("expected SubmitResp");
    };
    assert!(rev_pass.committed_oid.is_some());

    let StateCommandOutput::Claim(c_del) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.clone()),
            node: Some("t1.deliver".to_owned()),
            worker_id: w_build.clone(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
        .unwrap()
    else {
        panic!("expected ClaimResp");
    };
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.deliver".to_owned(),
            action: SubmitAction::Pass,
            worker_id: w_build,
            claim_revision: Some(c_del.claim_revision),
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: Some("delivered".to_owned()),
            allow_main: false,
            worktree: None,
        })))
        .unwrap();

    // 4. Before branch landing, claiming `handoff` fails with TaskNotIntegrated.
    let not_int_err = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.clone()),
            node: Some("handoff".to_owned()),
            worker_id: w_rev.clone(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
        .unwrap_err();
    assert_eq!(not_int_err.code, ErrorCode::TaskNotIntegrated);

    // 5. Fast-forward task branch onto run worktree -> claim & submit handoff -> verify archive, tombstone, backup.
    let run_wt = PathBuf::from(started.run.worktree.as_deref().unwrap());
    let task_branch = git_cmd(&task_wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git_cmd(&run_wt, &["merge", "--ff-only", task_branch.trim()]);

    let StateCommandOutput::Claim(c_hand) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.clone()),
            node: Some("handoff".to_owned()),
            worker_id: w_rev.clone(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
        .unwrap()
    else {
        panic!("expected ClaimResp");
    };
    let StateCommandOutput::Submit(h_sub) = engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid),
            node: "handoff".to_owned(),
            action: SubmitAction::Pass,
            worker_id: w_rev,
            claim_revision: Some(c_hand.claim_revision),
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: Some("milestone closed".to_owned()),
            allow_main: false,
            worktree: None,
        })))
        .unwrap()
    else {
        panic!("expected SubmitResp");
    };
    assert_eq!(h_sub.new_node_status, NodeStatus::Completed);
    assert_eq!(h_sub.run_status, RunStatus::Completed);
    assert!(
        !ws.path("docs/milestones/archive/AC-010-e2e.md").exists(),
        "committed archive must stay in run/AC-010 until --ff-only landing"
    );
    assert!(
        ws.path("docs/milestones/AC-010-e2e.md").is_file(),
        "worktree handoff must not delete Git-tracked spec from primary checkout before --ff-only landing"
    );
    git_cmd(ws.root(), &["merge", "--ff-only", "run/AC-010"]);
    assert!(ws.path("docs/milestones/archive/AC-010-e2e.md").is_file());
    assert!(!ws.path("docs/milestones/AC-010-e2e.md").exists());

    let query_engine =
        StateQueryEngine::open_read_only(cfg, TestProvider::full_composite()).unwrap();
    let StateQueryOutput::List(listed) = query_engine
        .query(StateQuery::List(ListReq {
            include_tombstones: true,
            ..ListReq::default()
        }))
        .unwrap()
    else {
        panic!("expected ListResp");
    };
    assert!(listed.page.runs.is_empty());
    assert_eq!(listed.page.tombstones.len(), 1);
    assert_eq!(listed.page.tombstones[0].spec_id.as_deref(), Some("AC-010"));
    assert!(ws.path(".git/acdd/state.bak.sqlite").is_file());
}

/// INV-RUN-SCOPED-SPEC-SSOT (`AC-04`): the run worktree spec is the single source for an active run.
#[test]
fn run_worktree_spec_ssot_sync_commit_task_copy_and_digest_guard() {
    let ws = Workspace::new();
    init_git_repo_on_branch(ws.root(), "main");
    let spec = "docs/milestones/AC-011-ssot.md";
    let spec_body = |target: &str| {
        format!("---\nid: AC-011\ntitle: Spec SSOT\nstatus: planned\n---\n### task: t1\n```yaml\ntask_ref: t1\ntarget: {target}\nscope: [src/lib.rs]\n```\n")
    };
    ws.write(".acdd/workflows/e2e.yaml", GIT_E2E_PROFILE);
    ws.write(spec, &spec_body("original"));
    git_cmd(ws.root(), &["add", "."]);
    git_cmd(ws.root(), &["commit", "-m", "seed ssot spec"]);
    let engine = StateEngine::open(
        base_engine_config(ws.root()),
        TestProvider::full_composite(),
    )
    .unwrap();
    let StateCommandOutput::Start(started) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(spec.to_owned()),
            workflow: Some(".acdd/workflows/e2e.yaml".to_owned()),
            worktree: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let rid = started.run.run_id.to_string();
    let run_wt = PathBuf::from(started.run.worktree.clone().unwrap());
    let run_branch = started.run.branch.clone().unwrap();

    fs::write(run_wt.join(spec), spec_body("amended")).unwrap();
    ws.write(spec, &spec_body("primary draft"));
    engine
        .execute(StateCommand::Sync(SyncReq {
            run: Some(rid.clone()),
            rebind_workflow: false,
            rebind_base: false,
        }))
        .unwrap();
    assert_eq!(
        git_cmd(ws.root(), &["show", &format!("{run_branch}:{spec}")]).trim_end(),
        spec_body("amended").trim_end()
    );
    assert!(git_cmd(&run_wt, &["status", "--porcelain", "--", spec]).is_empty());

    let claim = |force: bool| {
        engine.execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.clone()),
            node: Some("t1.build".to_owned()),
            worker_id: WorkerId::new("builder-ssot").unwrap(),
            session_fingerprint: force.then(|| "ssot-reclaim".to_owned()),
            force,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
    };
    let StateCommandOutput::Claim(claimed) = claim(false).unwrap() else {
        panic!("expected ClaimResp");
    };
    let task_wt = PathBuf::from(&claimed.worktree);
    assert_ne!(task_wt, run_wt);
    assert_eq!(
        fs::read_to_string(task_wt.join(spec)).unwrap(),
        spec_body("amended")
    );
    assert_eq!(claimed.contract["target"], "amended");

    fs::write(task_wt.join(spec), spec_body("diverged")).unwrap();
    assert_eq!(claim(true).unwrap_err().code, ErrorCode::SpecSchemaInvalid);
    #[cfg(unix)]
    {
        fs::remove_file(task_wt.join(spec)).unwrap();
        std::os::unix::fs::symlink("missing.md", task_wt.join(spec)).unwrap();
        assert_eq!(claim(true).unwrap_err().code, ErrorCode::SpecSchemaInvalid);
        fs::remove_file(task_wt.join(spec)).unwrap();
    }

    git_cmd(&task_wt, &["checkout", "--", spec]);
    fs::write(run_wt.join(spec), spec_body("amended twice")).unwrap();
    engine
        .execute(StateCommand::Sync(SyncReq {
            run: Some(rid.clone()),
            rebind_workflow: false,
            rebind_base: false,
        }))
        .unwrap();
    assert_eq!(
        fs::read_to_string(task_wt.join(spec)).unwrap(),
        spec_body("amended")
    );
    assert_eq!(claim(true).unwrap_err().code, ErrorCode::SpecSchemaInvalid);
    git_cmd(&task_wt, &["rebase", &run_branch]);
    let StateCommandOutput::Claim(reclaimed) = claim(true).unwrap() else {
        panic!("expected ClaimResp");
    };
    assert_eq!(reclaimed.contract["target"], "amended twice");
}
