use super::support::{base_engine_config, git_cmd, init_git_repo_on_branch, TestProvider};
use crate::common::Workspace;
use acdd_core::errors::ErrorCode;
use acdd_core::ids::WorkerId;
use acdd_state::types::{
    BlackboardTopic, FindingItem, FindingSeverity, NodeStatus, RejectionFindings, RejectionKind,
    ReviewContourResult, ReviewEvidence, RunStatus, SubmitAction,
};
use acdd_state::usecases::dto::{
    BlackboardPostReq, ClaimReq, ListReq, RunReq, StartReq, SubmitReq, SyncReq, VerifyReq,
};
use acdd_state::usecases::{
    StateCommand, StateCommandOutput, StateEngine, StateQuery, StateQueryEngine, StateQueryOutput,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

const GIT_E2E_PROFILE: &str = r#"version: 2
inherit: none
git:
  isolation: worktree
  worktrees: managed
save: commit
contours:
  claims:
    description: "Verify claims"
    criteria: ["Verify claims"]
agents:
  builder: {}
  independent_reviewer:
    reuse: never
commands:
  test_build:
    command: "printf 'test result: ok. 1 passed; 0 failed\nRunning target/debug/deps/seam\ntest seam_ok ... ok\n'"
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: command
          command: test_build
          save:
            readonly:
              immutable: true
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          independent_from: [build]
          contours: [claims]
          pass: deliver
          fail: build
          save: commit
        - id: deliver
          need: [build, review]
          save: none
  - id: handoff
    need: [tasks.deliver]
    save:
      handoff:
        commit_scope: true
        archive: true
        prune: true
"#;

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

    // Start managed worktree run off `main`.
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

    // 1. Build gate: out-of-scope blocked -> verify -> immutable drift caught.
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
    // Verify, then drift in-scope file -> immutable gate returns TaskCandidateMismatch.
    let c_build2 = c_build;
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(rid.clone()),
            node: "t1.build".to_owned(),
            worker_id: Some(w_build.clone()),
            test_target: None,
            claim_revision: Some(c_build2.claim_revision),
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
            claim_revision: Some(c_build2.claim_revision),
            test_target: None,
            review_evidence: None,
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
            review_evidence: None,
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
    let mut contours = BTreeMap::new();
    contours.insert(
        "claims".to_owned(),
        ReviewContourResult {
            applicable: true,
            evidence: "verified feat".to_owned(),
        },
    );
    let self_err = engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.review".to_owned(),
            action: SubmitAction::Pass,
            worker_id: w_build.clone(),
            claim_revision: Some(c_rev_self.claim_revision),
            test_target: None,
            review_evidence: Some(ReviewEvidence {
                decision: SubmitAction::Pass,
                contours: contours.clone(),
                summary: "self".to_owned(),
                notes: None,
            }),
            rejection_findings: None,
            custom_evidence: None,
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
            review_evidence: None,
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
            review_evidence: None,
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
            review_evidence: Some(ReviewEvidence {
                decision: SubmitAction::Pass,
                contours,
                summary: "LGTM".to_owned(),
                notes: None,
            }),
            rejection_findings: None,
            custom_evidence: None,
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
            review_evidence: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: Some("delivered".to_owned()),
            allow_main: false,
            worktree: None,
        })))
        .unwrap();

    // 4. Before branch landing, claiming `handoff` fails with TaskNotIntegrated!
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

    // 5. Fast-forward task branch onto run worktree -> claim & submit handoff -> verify archive, tombstone, backup!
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
            review_evidence: None,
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

    // Amend in the run worktree while the primary checkout holds a different uncommitted copy.
    fs::write(run_wt.join(spec), spec_body("amended")).unwrap();
    ws.write(spec, &spec_body("primary draft"));
    engine
        .execute(StateCommand::Sync(SyncReq {
            run: Some(rid.clone()),
            rebind_workflow: false,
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

    // A diverging spec copy, or a symlink in its place, fails closed in the claimed worktree.
    fs::write(task_wt.join(spec), spec_body("diverged")).unwrap();
    assert_eq!(claim(true).unwrap_err().code, ErrorCode::SpecSchemaInvalid);
    #[cfg(unix)]
    {
        fs::remove_file(task_wt.join(spec)).unwrap();
        std::os::unix::fs::symlink("missing.md", task_wt.join(spec)).unwrap();
        assert_eq!(claim(true).unwrap_err().code, ErrorCode::SpecSchemaInvalid);
        fs::remove_file(task_wt.join(spec)).unwrap();
    }

    // A later sync commits only to the run branch and leaves the live task candidate untouched;
    // the task claim fails closed until the task branch is rebased onto the run branch.
    git_cmd(&task_wt, &["checkout", "--", spec]);
    fs::write(run_wt.join(spec), spec_body("amended twice")).unwrap();
    engine
        .execute(StateCommand::Sync(SyncReq {
            run: Some(rid.clone()),
            rebind_workflow: false,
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

#[test]
fn blueprint_max_net_loc_and_architectural_drift_runner_seams() {
    let providers = TestProvider::full_composite();

    // (a) `blueprint.max_net_loc` budget overrun fails closed on `tasks.build` unless escalated in `decisions`,
    // and `tasks.review` rejecting with `ArchitecturalDrift` routes through `tasks.rearchitect` -> `pass: build`
    // setting `ClaimResp.context_reset_required == true`.
    {
        let ws = Workspace::new();
        init_git_repo_on_branch(ws.root(), "dev");
        ws.write(".gitignore", ".acdd/\n");
        ws.write("tests/t1_seam.rs", "#[test] fn seam_ok() {}\n");
        ws.write(
            "docs/milestones/AC-DRIFT.md",
            "---\nid: AC-DRIFT\ntitle: Drift Seam\nstatus: planned\n---\n# Drift\n\n### task: t1\n```yaml\ntask_ref: t1\ntarget: Exercise max_net_loc and architectural_drift seams\nscope: [src/lib.rs, tests/t1_seam.rs]\n```\n",
        );
        ws.write(
            ".acdd/workflows/drift.yaml",
            r#"version: 2
inherit: code
git: { isolation: in_place, worktrees: manual }
limits: { max_review_cycles: 2 }
commands:
  test:
    command: "true"
    test_filter: "--filter {test}"
  build_check: { command: "true" }
  verify_all: { command: "true" }
proofs:
  drift_review:
    rejection_kinds: [architectural_drift, defect]
    schema: { type: object }
gates:
  - id: blueprint_synthesis
    gates:
      - id: synthesize
        agent: architect
        proof: blueprint
        pass: review
      - id: review
        agent: independent_reviewer
        proof: none
        independent_from: [synthesize]
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: readonly
          pass: review
        - id: review
          agent: independent_reviewer
          proof: drift_review
          independent_from: [build]
          need: [build]
          pass: deliver
          fail:
            architectural_drift:
              to: rearchitect
              reset_context: true
            defect: build
        - id: rearchitect
          agent: architect
          proof: none
          pass: build
        - id: deliver
          need: [build, review]
  - id: finish
    need: [tasks.deliver]
    save: commit
"#,
        );
        git_cmd(ws.root(), &["add", "."]);
        git_cmd(ws.root(), &["commit", "-m", "seed drift spec"]);

        let engine = StateEngine::open(base_engine_config(ws.root()), providers.clone()).unwrap();
        let StateCommandOutput::Start(start) = engine
            .execute(StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-DRIFT.md".to_owned()),
                workflow: Some(".acdd/workflows/drift.yaml".to_owned()),
                in_place: true,
                ..StartReq::default()
            }))
            .unwrap()
        else {
            panic!("expected StartResp");
        };
        let rid = start.run.run_id.to_string();

        let w_arch = WorkerId::new("w-arch").unwrap();
        let w_rev = WorkerId::new("w-rev").unwrap();
        let w_build = WorkerId::new("w-build").unwrap();

        let StateCommandOutput::Claim(c_syn) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(rid.clone()),
                node: Some("blueprint_synthesis.synthesize".to_owned()),
                worker_id: w_arch.clone(),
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
                node: "blueprint_synthesis.synthesize".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_arch.clone(),
                claim_revision: Some(c_syn.claim_revision),
                test_target: None,
                review_evidence: None,
                rejection_findings: None,
                custom_evidence: Some(serde_json::json!({
                    "cited_invariants": ["INV-SINGLE-OWNER"],
                    "cited_symbols": ["base"],
                    "global_negative_boundaries": ["none"],
                    "blackboard_decision_id": "bb-01",
                    "tasks": {
                        "t1": {
                            "layer": "core",
                            "summary": "extend base cleanly",
                            "exported_interfaces": ["base"],
                            "negative_boundaries": ["no shadow helpers"],
                            "canonical_owners": ["src/lib.rs::base"],
                            "mechanism_rules": ["stay within max_net_loc unless escalated"],
                            "consumers": ["src/lib.rs::base — extend cleanly"],
                            "edge_cases": ["net prod delta > max_net_loc -> fail closed"],
                            "reference_patterns": ["src/lib.rs::base"],
                            "max_net_loc": 2,
                            "incoming_seams": [],
                            "outgoing_seams": []
                        }
                    }
                })),
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();
        let StateCommandOutput::Claim(c_syn_rev) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(rid.clone()),
                node: Some("blueprint_synthesis.review".to_owned()),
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
        assert!(
            c_syn_rev
                .pre_task_slice
                .as_ref()
                .and_then(|s| s.pointer("/predecessor_proofs/synthesize/tasks/t1/summary"))
                .is_some(),
            "blueprint_synthesis.review must receive synthesize blueprint proof in pre_task_slice: {:?}",
            c_syn_rev.pre_task_slice
        );
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "blueprint_synthesis.review".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_rev.clone(),
                claim_revision: Some(c_syn_rev.claim_revision),
                test_target: None,
                review_evidence: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();

        let StateCommandOutput::Claim(c_b1) = engine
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
        // Add +4 prod LOC (plus large test additions which must not trip production LOC budget).
        ws.write(
            "tests/t1_seam.rs",
            &(0..8)
                .map(|i| format!("#[test] fn seam_{i}() {{}}\n"))
                .collect::<String>(),
        );
        ws.write(
            "src/lib.rs",
            "pub fn base() -> i32 { 1 }\npub fn a() {}\npub fn b() {}\npub fn c() {}\npub fn d() {}\n",
        );
        let budget_err = engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "t1.build".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_build.clone(),
                claim_revision: Some(c_b1.claim_revision),
                test_target: None,
                review_evidence: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap_err();
        assert_eq!(budget_err.code, ErrorCode::GateVerificationFailed);
        assert!(
            budget_err.message.contains("max_net_loc"),
            "unexpected budget error: {budget_err}"
        );

        engine
            .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(rid.clone()),
                node: Some("t1.build".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("build".to_owned()),
                author: "w-build".to_owned(),
                topic: BlackboardTopic::Decisions,
                payload: "Budget exception denied.".to_owned(),
            }))
            .unwrap();
        assert_eq!(
            engine
                .execute(StateCommand::Submit(Box::new(SubmitReq {
                    run: Some(rid.clone()),
                    node: "t1.build".to_owned(),
                    action: SubmitAction::Pass,
                    worker_id: w_build.clone(),
                    claim_revision: Some(c_b1.claim_revision),
                    test_target: None,
                    review_evidence: None,
                    rejection_findings: None,
                    custom_evidence: None,
                    verified_invariants: Vec::new(),
                    summary: None,
                    allow_main: false,
                    worktree: None,
                })))
                .unwrap_err()
                .code,
            ErrorCode::GateVerificationFailed
        );
        // Builder self-posting a numeric approval must be rejected; only architect/coordinator/operator may authorize it.
        engine
            .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(rid.clone()),
                node: Some("t1.build".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("build".to_owned()),
                author: "w-build".to_owned(),
                topic: BlackboardTopic::Decisions,
                payload: "{\"approved_max_net_loc\": 10, \"reason\": \"self-approved attempt\"}"
                    .to_owned(),
            }))
            .unwrap();
        let self_override_err = engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "t1.build".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_build.clone(),
                claim_revision: Some(c_b1.claim_revision),
                test_target: None,
                review_evidence: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap_err();
        assert_eq!(self_override_err.code, ErrorCode::GateVerificationFailed);
        assert!(
            self_override_err
                .message
                .contains("cannot be self-approved"),
            "unexpected self-override error: {self_override_err}"
        );

        engine
            .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(rid.clone()),
                node: Some("t1.build".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("build".to_owned()),
                author: "architect".to_owned(),
                topic: BlackboardTopic::Decisions,
                payload:
                    "{\"approved_max_net_loc\": 4, \"reason\": \"justified helper expansion\"}"
                        .to_owned(),
            }))
            .unwrap();
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "t1.build".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_build.clone(),
                claim_revision: Some(c_b1.claim_revision),
                test_target: None,
                review_evidence: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();

        let StateCommandOutput::Claim(c_rev) = engine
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
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "t1.review".to_owned(),
                action: SubmitAction::Reject,
                worker_id: w_rev.clone(),
                claim_revision: Some(c_rev.claim_revision),
                test_target: None,
                review_evidence: None,
                rejection_findings: Some(RejectionFindings {
                    kind: RejectionKind::architectural_drift(),
                    summary: "shadow helpers bypass canonical owner".to_owned(),
                    blackboard_message_id: None,
                    items: vec![FindingItem {
                        severity: FindingSeverity::High,
                        path: Some("src/lib.rs".to_owned()),
                        message: "duplicated helper".to_owned(),
                        remediation: "route via rearchitect".to_owned(),
                    }],
                }),
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();

        let StateCommandOutput::Claim(c_rearch) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(rid.clone()),
                node: Some("t1.rearchitect".to_owned()),
                worker_id: w_arch.clone(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Default::default(),
            }))
            .unwrap()
        else {
            panic!("expected ClaimResp on t1.rearchitect");
        };
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "t1.rearchitect".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_arch,
                claim_revision: Some(c_rearch.claim_revision),
                test_target: None,
                review_evidence: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();

        let StateCommandOutput::Claim(c_b2) = engine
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
            panic!("expected ClaimResp on t1.build after rearchitect");
        };
        assert!(
            c_b2.context_reset_required,
            "t1.build claim after rearchitect must require builder context reset"
        );

        // The drift rejection persists across rearchitect -> build, and the configured
        // `limits.max_review_cycles: 2` escalates review on the second cumulative rejection.
        let submit =
            |node: &str, worker: &WorkerId, rev: u32, findings: Option<RejectionFindings>| {
                engine.execute(StateCommand::Submit(Box::new(SubmitReq {
                    run: Some(rid.clone()),
                    node: node.to_owned(),
                    action: if findings.is_some() {
                        SubmitAction::Reject
                    } else {
                        SubmitAction::Pass
                    },
                    worker_id: worker.clone(),
                    claim_revision: Some(rev),
                    test_target: None,
                    review_evidence: None,
                    rejection_findings: findings,
                    custom_evidence: None,
                    verified_invariants: Vec::new(),
                    summary: None,
                    allow_main: false,
                    worktree: None,
                })))
            };
        submit("t1.build", &w_build, c_b2.claim_revision, None).unwrap();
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
            panic!("expected ClaimResp on t1.review after rearchitect");
        };
        assert_eq!(
            c_rev2.review_cycles.map(|c| (c.count, c.limit)),
            Some((1, 2))
        );
        let defect = RejectionFindings {
            kind: RejectionKind::defect(),
            summary: "still incomplete".to_owned(),
            blackboard_message_id: None,
            items: vec![FindingItem {
                severity: FindingSeverity::Low,
                path: Some("src/lib.rs".to_owned()),
                message: "incomplete".to_owned(),
                remediation: "finish".to_owned(),
            }],
        };
        let rejected = submit("t1.review", &w_rev, c_rev2.claim_revision, Some(defect)).unwrap();
        let StateCommandOutput::Submit(rejected) = rejected else {
            panic!("expected SubmitResp");
        };
        assert_eq!(rejected.new_node_status, NodeStatus::Escalated);
    }

    // (b) Driven via `StateCommand::Run` + `RoleDef.runner`: a `defect` rejection reuses the cached
    // builder `ACDD_AGENT_SESSION_ID`, while `ArchitecturalDrift` -> `rearchitect` rotates it and
    // injects the CONTEXT RESET banner on stdin.
    {
        let ws = Workspace::new();
        init_git_repo_on_branch(ws.root(), "dev");
        ws.write(".gitignore", ".acdd/\n");
        ws.write(
            "docs/milestones/AC-RUN-DRIFT.md",
            "---\nid: AC-RUN-DRIFT\ntitle: Runner Drift Rotation\nstatus: planned\n---\n# Run\n\n### task: t1\n```yaml\ntask_ref: t1\ntarget: Rotate builder session ID on architectural_drift\nscope: [src/lib.rs]\n```\n",
        );
        let acdd_bin = env!("CARGO_BIN_EXE_acdd");
        ws.write(
            ".acdd/runner-builder.sh",
            &format!(
                "#!/bin/sh\nset -eu\nPROMPT=$(cat)\nRESET=no\ncase \"$PROMPT\" in\n  *\"CONTEXT RESET REQUIRED\"*) RESET=yes ;;\nesac\nprintf 'build:%s:%s\\n' \"$ACDD_AGENT_SESSION_ID\" \"$RESET\" >> .acdd/role-sessions.log\nexec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action pass --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\"\n"
            ),
        );
        ws.write(
            ".acdd/runner-review.sh",
            &format!(
                "#!/bin/sh\nset -eu\ncat >/dev/null\nif [ ! -f .acdd/defect-once ]; then\n  : > .acdd/defect-once\n  exec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action reject --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\" --findings '{{\"kind\":\"defect\",\"summary\":\"minor defect\",\"items\":[{{\"severity\":\"low\",\"path\":\"src/lib.rs\",\"message\":\"typo\",\"remediation\":\"fix typo\"}}]}}'\nfi\nif [ ! -f .acdd/drift-once ]; then\n  : > .acdd/drift-once\n  exec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action reject --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\" --findings '{{\"kind\":\"architectural_drift\",\"summary\":\"drift\",\"items\":[{{\"severity\":\"high\",\"path\":\"src/lib.rs\",\"message\":\"drift\",\"remediation\":\"rearchitect\"}}]}}'\nfi\nexec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action pass --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\" --evidence '{{}}'\n"
            ),
        );
        ws.write(
            ".acdd/runner-arch.sh",
            &format!(
                "#!/bin/sh\nset -eu\ncat >/dev/null\nprintf 'arch:%s\\n' \"$ACDD_AGENT_SESSION_ID\" >> .acdd/role-sessions.log\nexec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action pass --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\"\n"
            ),
        );
        ws.write(
            ".acdd/workflows/drift-run.yaml",
            r#"version: 2
inherit: none
git: { isolation: in_place, worktrees: manual }
agents:
  builder:
    mode: subagent
    reuse: on_reject
    runner: "sh .acdd/runner-builder.sh"
  independent_reviewer:
    mode: subagent
    reuse: never
    runner: "sh .acdd/runner-review.sh"
  architect:
    mode: subagent
    runner: "sh .acdd/runner-arch.sh"
proofs:
  drift_review:
    rejection_kinds: [architectural_drift, defect]
    schema: { type: object }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: readonly
          pass: review
        - id: review
          agent: independent_reviewer
          proof: drift_review
          independent_from: [build]
          need: [build]
          pass: deliver
          fail:
            architectural_drift:
              to: rearchitect
              reset_context: true
            defect: build
        - id: rearchitect
          agent: architect
          proof: none
          pass: build
        - id: deliver
          need: [build, review]
  - id: finish
    need: [tasks.deliver]
    save: commit
"#,
        );
        git_cmd(ws.root(), &["add", "."]);
        git_cmd(ws.root(), &["commit", "-m", "seed runner drift spec"]);

        let engine = StateEngine::open(base_engine_config(ws.root()), providers).unwrap();
        let StateCommandOutput::Start(start) = engine
            .execute(StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-RUN-DRIFT.md".to_owned()),
                workflow: Some(".acdd/workflows/drift-run.yaml".to_owned()),
                in_place: true,
                ..StartReq::default()
            }))
            .unwrap()
        else {
            panic!("expected StartResp");
        };
        let StateCommandOutput::Run(run_resp) = engine
            .execute(StateCommand::Run(RunReq {
                run: Some(start.run.run_id.to_string()),
                ..RunReq::default()
            }))
            .unwrap()
        else {
            panic!("expected RunResp");
        };
        assert_eq!(run_resp.report.halted_reason, None);

        let log = fs::read_to_string(ws.path(".acdd/role-sessions.log")).unwrap();
        let build_entries: Vec<(&str, &str)> = log
            .lines()
            .filter_map(|line| {
                let mut parts = line.split(':');
                match (parts.next(), parts.next(), parts.next()) {
                    (Some("build"), Some(sid), Some(reset)) => Some((sid, reset)),
                    _ => None,
                }
            })
            .collect();
        assert_eq!(
            build_entries.len(),
            3,
            "expected three builder invocations in role-sessions.log:\n{log}"
        );
        assert_eq!(build_entries[0].1, "no", "{log}");
        assert_eq!(build_entries[1].1, "no", "{log}");
        assert_eq!(build_entries[2].1, "yes", "{log}");
        assert_eq!(
            build_entries[0].0, build_entries[1].0,
            "defect rejection must reuse builder session:\n{log}"
        );
        assert_ne!(
            build_entries[1].0, build_entries[2].0,
            "architectural_drift -> rearchitect must rotate ACDD_AGENT_SESSION_ID:\n{log}"
        );
    }
}
