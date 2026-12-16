use super::support::{
    base_engine_config, git_cmd, init_git_repo_on_branch, pass_review_json, TestProvider,
};
use crate::common::Workspace;
use acdd_core::contracts::ids::WorkerId;
use acdd_core::errors::ErrorCode;
use acdd_state::types::{
    BlackboardTopic, FindingItem, FindingSeverity, NodeStatus, RejectionFindings, RejectionKind,
    RunStatus, SubmitAction,
};
use acdd_state::usecases::dto::{
    BlackboardPostReq, ClaimReq, ListReq, RunReq, StartReq, SubmitReq, SyncReq, VerifyReq,
};
use acdd_state::usecases::{
    StateCommand, StateCommandOutput, StateEngine, StateQuery, StateQueryEngine, StateQueryOutput,
};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

const GIT_E2E_PROFILE: &str = r#"version: 2
inherit: base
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

#[test]
fn code_review_signals_real_git_multi_round_and_budget_matrix() {
    use acdd_core::config::Adapter;
    use acdd_core::contracts::ids::{GateId, NodeCursor, RunId, RunName, TaskRef, TreeOid};
    use acdd_core::path_policy::WorkspacePathPolicy;
    use acdd_core::ports::{DomainContextReq, DomainTaskScope};
    use acdd_state::context::render_claim_prompt_markdown;
    use acdd_state::usecases::dto::{ContextReq, ExtendScopeReq};
    use contextunity_acdd::state_bridge::services::build_domain_providers;
    use serde_json::json;

    let ws = Workspace::new();
    let repo = ws.root();
    init_git_repo_on_branch(repo, "main");
    ws.write(".gitignore", ".acdd/\n.worktrees/\n");
    ws.write("src/a.rs", "pub fn a() -> i32 {\n    1\n}\n");
    ws.write("src/shared.rs", "pub fn s() -> i32 {\n    0\n}\n");
    ws.write("src/done.rs", "pub fn d() -> i32 {\n    0\n}\n");
    ws.write("src/extended.rs", "pub fn ext() -> i32 {\n    0\n}\n");
    ws.write(
        "tests/existing_test.rs",
        "#[test]\nfn check_vals() {\n    let x = 1;\n    assert_eq!(x, 1);\n    let y = 2;\n    assert_eq!(y, 2);\n    let z = 3;\n    assert_eq!(z, 3);\n}\n",
    );
    ws.write(
        "tests/deleted_test.rs",
        "#[test]\nfn gone() {\n    assert_eq!(1, 1);\n}\n",
    );
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::write(repo.join("tests/test_binary.bin"), [0u8, 1, 2, 3]).unwrap();
    ws.write(
        "tests/таб\ttest.rs",
        "#[test]\nfn utf8_tab() {\n    let v = 1;\n    assert_eq!(v, 1);\n    assert_eq!(v + 1, 2);\n}\n",
    );
    ws.write(
        "tests/case[1].rs",
        "#[test]\nfn bracket_case() {\n    assert_eq!(1, 1);\n}\n",
    );
    ws.write(
        "tests/case1.rs",
        "#[test]\nfn plain_case() {\n    assert_eq!(1, 1);\n    assert_eq!(2, 2);\n}\n",
    );
    for name in ["z1_test.rs", "z2_test.rs", "z3_test.rs"] {
        ws.write(format!("tests/{name}"), "#[test]\nfn z() {}\n");
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        fs::write(
            repo.join(OsStr::from_bytes(b"tests/raw_\xff_test.rs")),
            "#[test]\nfn raw_byte() {\n    assert_eq!(1, 1);\n}\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/raw_\u{fffd}_test.rs"),
            "#[test]\nfn repl_char() {\n    assert_eq!(1, 1);\n    assert_eq!(2, 2);\n}\n",
        )
        .unwrap();
    }
    let _ = git_cmd(repo, &["config", "diff.noprefix", "true"]);

    ws.write(
        ".acdd/workflows/review-signals.yaml",
        r#"
version: 2
inherit: base
git: { isolation: worktree, worktrees: managed }
agents:
  builder: { mode: subagent }
  independent_reviewer: { mode: subagent }
contours:
  claims: { description: "ok", criteria: ["ok"] }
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
          context: [code.review_signals]
          independent_from: [build]
          need: [build]
          save:
            readonly: { immutable: true }
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          proof: none
          save: commit
"#,
    );
    ws.write(
        ".acdd/workflows/no-lens.yaml",
        r#"
version: 2
inherit: base
git: { isolation: worktree, worktrees: managed }
agents:
  builder: { mode: subagent }
  independent_reviewer: { mode: subagent }
contours:
  claims: { description: "ok", criteria: ["ok"] }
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
          need: [build]
          save:
            readonly: { immutable: true }
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          proof: none
          save: commit
"#,
    );
    let spec = "docs/milestones/AC-RS.md";
    ws.write(
        spec,
        r#"---
id: AC-RS
title: Review Signals
status: planned
---
### task: t3
```yaml
task_ref: t3
scope: [src/done.rs]
```
### task: t1
```yaml
task_ref: t1
scope: [src/a.rs, src/shared.rs, src/done.rs, tests/existing_test.rs, tests/new_test.rs]
```
### task: t2
```yaml
task_ref: t2
scope: [src/shared.rs]
```
"#,
    );
    let _ = git_cmd(repo, &["add", "."]);
    let _ = git_cmd(repo, &["commit", "-m", "seed baseline"]);

    let cfg = base_engine_config(repo);
    let provider = build_domain_providers(repo, &Adapter::default(), None, Vec::new()).unwrap();
    let engine = StateEngine::open(cfg.clone(), provider.clone()).unwrap();

    let claim_in = |run: &str, node: &str, worker: &str| {
        let StateCommandOutput::Claim(resp) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(run.to_owned()),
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
            panic!("expected ClaimResp");
        };
        resp
    };
    let pass_in = |run: &str, node: &str, worker: &str, review: Option<Value>| {
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(run.to_owned()),
                node: node.to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new(worker).unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: None,
                custom_evidence: review,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();
    };

    // 1. Workflow omitting code.review_signals never injects code.review_signals.
    let StateCommandOutput::Start(no_lens_start) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(spec.to_owned()),
            run_name: Some(RunName::new("no-lens").unwrap()),
            workflow: Some(".acdd/workflows/no-lens.yaml".to_owned()),
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let no_lens_rid = no_lens_start.run.run_id.to_string();
    claim_in(&no_lens_rid, "t3.build", "b0");
    pass_in(&no_lens_rid, "t3.build", "b0", None);
    let no_lens_rev = claim_in(&no_lens_rid, "t3.review", "r0");
    assert!(
        !no_lens_rev
            .context_lenses
            .contains_key("code.review_signals"),
        "workflow without code.review_signals must omit lens"
    );

    // 2. Declarative code.review_signals run: complete t3, extend t2, then run multi-round t1.
    let StateCommandOutput::Start(start) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(spec.to_owned()),
            run_name: Some(RunName::new("with-lens").unwrap()),
            workflow: Some(".acdd/workflows/review-signals.yaml".to_owned()),
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let rid = start.run.run_id.to_string();

    let claim_node = |node: &str, worker: &str| claim_in(&rid, node, worker);
    let pass_node = |node: &str, worker: &str, review: Option<Value>| {
        pass_in(&rid, node, worker, review);
    };
    let review_ok = Some(pass_review_json(&["claims"], "ok"));

    claim_node("t3.build", "b3");
    pass_node("t3.build", "b3", None);
    let r3 = claim_node("t3.review", "rev3");
    assert!(r3.context_lenses.contains_key("code.review_signals"));
    pass_node("t3.review", "rev3", review_ok);
    claim_node("t3.deliver", "rev3");
    pass_node("t3.deliver", "rev3", None);

    engine
        .execute(StateCommand::ExtendScope(ExtendScopeReq {
            run: Some(rid.clone()),
            node: "t2".to_owned(),
            paths: vec!["src/extended.rs".to_owned()],
            reason: "t2 extended scope".to_owned(),
            worker_id: None,
        }))
        .unwrap();

    // Round 1 on t1: non-review build gate omits code.review_signals.
    let b1 = claim_node("t1.build", "b1");
    assert!(!b1.context_lenses.contains_key("code.review_signals"));
    let wt = PathBuf::from(&b1.worktree);
    let _ = git_cmd(&wt, &["config", "diff.noprefix", "true"]);
    fs::write(
        wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a1() -> i32 {\n    2\n}\n",
    )
    .unwrap();
    fs::write(
        wt.join("src/shared.rs"),
        "pub fn s() -> i32 {\n    0\n}\npub fn s2() -> i32 { 1 }\n",
    )
    .unwrap();
    fs::write(
        wt.join("src/done.rs"),
        "pub fn d() -> i32 {\n    0\n}\npub fn d2() -> i32 { 1 }\n",
    )
    .unwrap();
    fs::write(
        wt.join("src/extended.rs"),
        "pub fn ext() -> i32 {\n    0\n}\npub fn ext2() -> i32 { 1 }\n",
    )
    .unwrap();
    fs::write(
        wt.join("tests/new_test.rs"),
        "#[test]\nfn brand_new() {\n    assert_eq!(1, 1);\n}\n",
    )
    .unwrap();
    fs::write(
        wt.join("tests/existing_test.rs"),
        "#[test]\nfn check_vals() {\n    let x = 1;\n    let y = 2;\n    // assert_eq!(y, 2);\n    let z = 3;\n    assert!(z > 0);\n}\n",
    )
    .unwrap();
    fs::remove_file(wt.join("tests/deleted_test.rs")).unwrap();
    fs::write(wt.join("tests/test_binary.bin"), [0u8, 1, 2, 3, 4]).unwrap();
    fs::write(
        wt.join("tests/таб\ttest.rs"),
        "#[test]\nfn utf8_tab() {\n    let v = 1;\n    if false {\n    assert_eq!(v, 1);\n    }\n    debug_assert_eq!(v + 1, 2);\n}\n",
    )
    .unwrap();
    fs::write(
        wt.join("tests/case[1].rs"),
        "#[test]\nfn bracket_case() {\n    let keep = 1;\n    assert_eq!(keep, 1);\n}\n",
    )
    .unwrap();
    fs::write(
        wt.join("tests/case1.rs"),
        "#[test]\nfn plain_case() {\n    assert_eq!(1, 1);\n}\n",
    )
    .unwrap();
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        fs::remove_file(wt.join(OsStr::from_bytes(b"tests/raw_\xff_test.rs"))).unwrap();
        fs::write(
            wt.join("tests/raw_\u{fffd}_test.rs"),
            "#[test]\nfn repl_char() {\n}\n",
        )
        .unwrap();
    }
    pass_node("t1.build", "b1", None);

    let q_engine = StateQueryEngine::open_read_only(cfg, provider.clone()).unwrap();
    let query_review_context = || {
        let StateQueryOutput::Context(ctx) = q_engine
            .query(StateQuery::Context(ContextReq {
                run: Some(rid.clone()),
                node: Some("t1.review".to_owned()),
                worker_id: Some(WorkerId::new("rev1").unwrap()),
                detail: Some(acdd_core::response::Detail::Compact),
            }))
            .unwrap()
        else {
            panic!("expected Context");
        };
        ctx
    };
    let ctx_ready1 = query_review_context();

    let rev1 = claim_node("t1.review", "rev1");
    assert!(rev1.total_bytes <= 24_576, "claim must fit default budget");
    let sig1 = &rev1.context_lenses["code.review_signals"];
    assert_eq!(ctx_ready1.candidate_tree, rev1.candidate_tree);
    assert_eq!(
        ctx_ready1.context_lenses.get("code.review_signals"),
        Some(sig1)
    );
    assert_eq!(sig1["round_deltas"], json!([{ "round": 1, "net_loc": 5 }]));
    assert!(sig1.get("modified_existing_tests_omitted").is_none());

    let mut expected_tests = vec![
        json!({ "path": "tests/case1.rs", "added": 0, "removed": 1 }),
        json!({ "path": "tests/case[1].rs", "added": 2, "removed": 1 }),
        json!({ "path": "tests/deleted_test.rs", "added": 0, "removed": 4 }),
        json!({ "path": "tests/existing_test.rs", "added": 2, "removed": 3 }),
    ];
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        expected_tests.push(json!({ "path": "tests/raw_\\xff_test.rs", "added": 0, "removed": 4 }));
        expected_tests
            .push(json!({ "path": "tests/raw_\u{fffd}_test.rs", "added": 0, "removed": 2 }));
    }
    expected_tests.push(json!({ "path": "tests/test_binary.bin", "added": 0, "removed": 0 }));
    expected_tests.push(json!({ "path": "tests/таб\ttest.rs", "added": 3, "removed": 1 }));
    assert_eq!(sig1["modified_existing_tests"], json!(expected_tests));
    assert_eq!(
        sig1["foreign_scope_writes"],
        json!([
            { "path": "src/extended.rs", "task_ref": "t2" },
            { "path": "src/shared.rs", "task_ref": "t2" }
        ])
    );

    let md1 = render_claim_prompt_markdown(&rev1, None);
    assert!(md1.contains("code.review_signals"), "{md1}");
    assert!(md1.contains("`src/extended.rs`"), "{md1}");
    assert!(md1.contains("`tests/case[1].rs`"), "{md1}");

    let ctx1 = query_review_context();
    assert_eq!(ctx1.context_lenses.get("code.review_signals"), Some(sig1));

    let reject_req = |rev| {
        Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.review".to_owned(),
            action: SubmitAction::Reject,
            worker_id: WorkerId::new("rev1").unwrap(),
            claim_revision: Some(rev),
            test_target: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::defect(),
                summary: "fix signals".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: Some("src/a.rs".to_owned()),
                    message: "bad".to_owned(),
                    remediation: "fix".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })
    };
    engine
        .execute(StateCommand::Submit(reject_req(rev1.claim_revision)))
        .unwrap();

    // Round 2: identical candidate_tree dedup.
    claim_node("t1.build", "b1");
    pass_node("t1.build", "b1", None);
    let rev2 = claim_node("t1.review", "rev1");
    assert_eq!(
        rev2.context_lenses["code.review_signals"]["round_deltas"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    engine
        .execute(StateCommand::Submit(reject_req(rev2.claim_revision)))
        .unwrap();

    // Round 3: +2 prod LOC -> distinct R1 (+5) and R2 (+2), and >8 modified tests truncate with omission count.
    claim_node("t1.build", "b1");
    fs::write(
        wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a1() -> i32 {\n    2\n}\npub fn a2() -> i32 {\n    3\n",
    )
    .unwrap();
    for name in ["z1_test.rs", "z2_test.rs", "z3_test.rs"] {
        fs::write(
            wt.join("tests").join(name),
            "#[test]\nfn z() {\n    assert!(true);\n}\n",
        )
        .unwrap();
    }
    pass_node("t1.build", "b1", None);
    // Add one more scoped line AFTER submitting build so ready context must snapshot live worktree, not accepted_tree.
    fs::write(
        wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a1() -> i32 {\n    2\n}\npub fn a2() -> i32 {\n    3\npub fn a3() -> i32 { 4 }\n",
    )
    .unwrap();
    let ctx_ready3 = query_review_context();
    let rev3 = claim_node("t1.review", "rev1");
    let sig3 = &rev3.context_lenses["code.review_signals"];
    assert_eq!(ctx_ready3.candidate_tree, rev3.candidate_tree);
    assert_eq!(
        ctx_ready3.context_lenses.get("code.review_signals"),
        Some(sig3)
    );
    assert_eq!(
        sig3["round_deltas"],
        json!([
            { "round": 1, "net_loc": 5 },
            { "round": 2, "net_loc": 3 }
        ])
    );
    assert_eq!(sig3["modified_existing_tests"].as_array().unwrap().len(), 8);
    let expected_omitted = if cfg!(all(unix, not(target_os = "macos"))) {
        3
    } else {
        1
    };
    assert_eq!(
        sig3["modified_existing_tests_omitted"],
        json!(expected_omitted)
    );

    // 3. Direct CodeDomainProvider::provide_context('review_signals') edge cases:
    //    zero/missing candidate_tree, missing baseline_ref, non-git worktree, tight max_bytes, ultra-tight max_bytes.
    let base_ctx_req = DomainContextReq {
        run_id: RunId::new("rs-edge").unwrap(),
        node_cursor: "t1.review".parse::<NodeCursor>().unwrap(),
        gate_id: GateId::new("review").unwrap(),
        workspace_root: repo.to_path_buf(),
        worktree: wt.clone(),
        admitted_scope: vec![
            "src/a.rs".to_owned(),
            "src/shared.rs".to_owned(),
            "src/done.rs".to_owned(),
        ],
        target: None,
        max_bytes: 16_384,
        path_policy: WorkspacePathPolicy::default(),
        baseline_ref: Some("HEAD".to_owned()),
        candidate_tree: Some(rev3.candidate_tree.clone()),
        candidate_object_dir: None,
        rejected_claim_trees: vec![rev1.candidate_tree.clone()],
        reserved_task_scopes: vec![DomainTaskScope {
            task_ref: TaskRef::new("t2").unwrap(),
            scope: vec!["src/shared.rs".to_owned(), "src/extended.rs".to_owned()],
        }],
        lens_globs: Vec::new(),
        citation_text: None,
        params: serde_json::Value::Null,
    };
    let non_git = Workspace::new();
    for (label, bad_req) in [
        (
            "zero candidate_tree",
            DomainContextReq {
                candidate_tree: Some(TreeOid::new("0".repeat(40)).unwrap()),
                ..base_ctx_req.clone()
            },
        ),
        (
            "missing candidate_tree",
            DomainContextReq {
                candidate_tree: None,
                ..base_ctx_req.clone()
            },
        ),
        (
            "missing baseline_ref",
            DomainContextReq {
                baseline_ref: None,
                ..base_ctx_req.clone()
            },
        ),
        (
            "non-git worktree",
            DomainContextReq {
                worktree: non_git.root().to_path_buf(),
                ..base_ctx_req.clone()
            },
        ),
    ] {
        let val = provider
            .provide_context("code.review_signals", &bad_req)
            .unwrap();
        assert_eq!(val["items"], json!([]), "{label}: {val}");
        assert_eq!(val["total"], json!(0), "{label}: {val}");
        assert_eq!(val["truncated"], json!(false), "{label}: {val}");
    }

    // Tight max_bytes trims tests/foreign writes and retains latest round + omitted counts within max_bytes.
    let tight = provider
        .provide_context(
            "code.review_signals",
            &DomainContextReq {
                max_bytes: 220,
                ..base_ctx_req.clone()
            },
        )
        .unwrap();
    assert!(
        acdd_core::format::estimate_json_bytes(&tight) <= 220,
        "{tight}"
    );
    assert!(
        tight.get("round_deltas").is_some()
            && tight["modified_existing_tests_omitted"]
                .as_u64()
                .unwrap_or(0)
                > 0,
        "{tight}"
    );

    // Ultra-tight max_bytes returns exhausted items envelope cleanly so Tier 6 records omitted_sections.
    let exhausted = provider
        .provide_context(
            "code.review_signals",
            &DomainContextReq {
                max_bytes: 16,
                ..base_ctx_req
            },
        )
        .unwrap();
    assert_eq!(exhausted["items"], json!([]), "{exhausted}");
    assert_eq!(exhausted["truncated"], json!(true), "{exhausted}");

    // 4. Ready-context parity with a valid `save: none` predecessor (zero accepted_tree, nonzero live review tree).
    ws.write(
        ".acdd/workflows/save-none-build.yaml",
        r#"
version: 2
inherit: base
git: { isolation: worktree, worktrees: manual }
agents:
  builder: { mode: subagent }
  independent_reviewer: { mode: subagent }
contours:
  claims: { description: "ok", criteria: ["ok"] }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: none
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          contours: [claims]
          context: [code.review_signals]
          independent_from: [build]
          need: [build]
          save:
            readonly: { immutable: true }
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          proof: none
          save: commit
"#,
    );
    let StateCommandOutput::Start(sn_start) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(spec.to_owned()),
            run_name: Some(RunName::new("save-none-pred").unwrap()),
            workflow: Some(".acdd/workflows/save-none-build.yaml".to_owned()),
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let collect_objects = |root: &std::path::Path| -> std::collections::BTreeSet<PathBuf> {
        let mut out = std::collections::BTreeSet::new();
        let mut stack = vec![root.join(".git/objects")];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Ok(rel) = p.strip_prefix(root) {
                    out.insert(rel.to_path_buf());
                }
            }
        }
        out
    };
    let has_git_object = |repo_root: &std::path::Path, oid: &str| -> bool {
        std::process::Command::new("git")
            .current_dir(repo_root)
            .args(["cat-file", "-e", oid])
            .output()
            .unwrap()
            .status
            .success()
    };
    let blob_oid_readonly = |repo_root: &std::path::Path, file: &std::path::Path| -> String {
        let bytes = fs::read(file).unwrap();
        let out = std::process::Command::new("git")
            .current_dir(repo_root)
            .args(["hash-object", "--stdin"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                child.stdin.take().unwrap().write_all(&bytes)?;
                child.wait_with_output()
            })
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };

    let sn_rid = sn_start.run.run_id.to_string();
    claim_in(&sn_rid, "t1.build", "b_sn");
    ws.write(
        "src/a.rs",
        "pub fn a() -> i32 {\n    1\n}\npub fn a_sn() -> i32 { 2 }\n",
    );
    pass_in(&sn_rid, "t1.build", "b_sn", None);
    let sn_unstaged_blob = blob_oid_readonly(repo, &repo.join("src/a.rs"));
    let objs_before_sn = collect_objects(repo);
    assert!(
        !has_git_object(repo, &sn_unstaged_blob),
        "unstaged blob must not exist in .git/objects before Context"
    );
    let StateQueryOutput::Context(sn_ctx_ready) = q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(sn_rid.clone()),
            node: Some("t1.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_sn").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap()
    else {
        panic!("expected Context");
    };
    let objs_after_sn = collect_objects(repo);
    assert_eq!(
        objs_before_sn, objs_after_sn,
        "StateQuery::Context must not write any files into .git/objects"
    );
    assert!(
        !has_git_object(repo, &sn_unstaged_blob),
        "StateQuery::Context must keep unstaged blob absent from .git/objects"
    );
    let sn_rev = claim_in(&sn_rid, "t1.review", "rev_sn");
    assert!(
        !sn_ctx_ready
            .candidate_tree
            .as_str()
            .bytes()
            .all(|b| b == b'0'),
        "ready context after save:none predecessor must resolve nonzero live tree"
    );
    assert_eq!(sn_ctx_ready.candidate_tree, sn_rev.candidate_tree);
    assert_eq!(
        sn_ctx_ready.context_lenses.get("code.review_signals"),
        sn_rev.context_lenses.get("code.review_signals")
    );
    assert_eq!(
        sn_rev.context_lenses["code.review_signals"]["round_deltas"],
        json!([{ "round": 1, "net_loc": 1 }])
    );

    // 5. Managed task worktrees + `save: none` predecessor (#1028): ready context & show match
    //    subsequent claim's pending managed task checkout and write zero `.git/objects` files.
    ws.write(
        ".acdd/workflows/save-none-managed.yaml",
        r#"
version: 2
inherit: base
git: { isolation: worktree, worktrees: managed }
agents:
  builder: { mode: subagent }
  independent_reviewer: { mode: subagent }
contours:
  claims: { description: "ok", criteria: ["ok"] }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: none
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          contours: [claims]
          context: [code.review_signals]
          independent_from: [build]
          need: [build]
          save:
            readonly: { immutable: true }
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          proof: none
          save: commit
"#,
    );
    let StateCommandOutput::Start(mg_start) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(spec.to_owned()),
            run_name: Some(RunName::new("save-none-managed").unwrap()),
            workflow: Some(".acdd/workflows/save-none-managed.yaml".to_owned()),
            worktree: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let mg_rid = mg_start.run.run_id.to_string();
    let mg_build = claim_in(&mg_rid, "t1.build", "b_mg");
    let mg_run_wt = PathBuf::from(&mg_build.worktree);
    let _ = git_cmd(&mg_run_wt, &["config", "diff.noprefix", "true"]);
    fs::write(
        mg_run_wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a_committed() -> i32 { 2 }\n",
    )
    .unwrap();
    git_cmd(&mg_run_wt, &["add", "src/a.rs"]);
    git_cmd(&mg_run_wt, &["commit", "-m", "scoped commit"]);
    fs::write(
        mg_run_wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a_committed() -> i32 { 2 }\npub fn a_unstaged() -> i32 { 3 }\n",
    )
    .unwrap();
    pass_in(&mg_rid, "t1.build", "b_mg", None);

    let mg_unstaged_blob = blob_oid_readonly(repo, &mg_run_wt.join("src/a.rs"));
    let objs_before_mg = collect_objects(repo);
    assert!(
        !has_git_object(repo, &mg_unstaged_blob),
        "unstaged blob must be absent from .git/objects before managed ready Context"
    );
    let StateQueryOutput::Context(mg_ctx_ready) = q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(mg_rid.clone()),
            node: Some("t1.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_mg").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap()
    else {
        panic!("expected Context");
    };
    let _ = q_engine
        .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
            run: Some(mg_rid.clone()),
            node: Some("t1.review".to_owned()),
            ..Default::default()
        }))
        .unwrap();
    let objs_after_mg = collect_objects(repo);
    assert_eq!(
        objs_before_mg, objs_after_mg,
        "StateQuery::Context/Show must not write any files into .git/objects"
    );
    assert!(
        !has_git_object(repo, &mg_unstaged_blob),
        "managed ready Context/Show must keep unstaged blob absent from .git/objects"
    );
    let mg_rev = claim_in(&mg_rid, "t1.review", "rev_mg");
    assert_eq!(mg_ctx_ready.candidate_tree, mg_rev.candidate_tree);
    assert_eq!(
        mg_ctx_ready.context_lenses.get("code.review_signals"),
        mg_rev.context_lenses.get("code.review_signals")
    );
    assert_eq!(
        mg_rev.context_lenses["code.review_signals"]["round_deltas"],
        json!([{ "round": 1, "net_loc": 0 }])
    );

    // 6. Tracked relative symlink parity (Context/Show/Claim) and staged gitlink shared ExternalGitDrift (#1033/#1034).
    let ws_sym = Workspace::new();
    let sym_repo = ws_sym.root();
    init_git_repo_on_branch(sym_repo, "main");
    ws_sym.write(".gitignore", ".acdd/\n.worktrees/\n");
    ws_sym.write("src/a.rs", "pub fn a() -> i32 { 1 }\n");
    ws_sym.write("src/b.rs", "pub fn b() -> i32 { 2 }\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink("a.rs", sym_repo.join("src/link.rs")).unwrap();
    ws_sym.write(
        ".acdd/workflows/sym.yaml",
        r#"
version: 2
inherit: base
git: { isolation: worktree, worktrees: managed }
agents:
  builder: { mode: subagent }
  independent_reviewer: { mode: subagent }
contours:
  claims: { description: "ok", criteria: ["ok"] }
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
          context: [code.review_signals]
          independent_from: [build]
          need: [build]
          save:
            readonly: { immutable: true }
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          proof: none
          save: commit
"#,
    );
    let sym_spec = "docs/milestones/AC-SYM.md";
    ws_sym.write(
        sym_spec,
        r#"---
id: AC-SYM
title: Symlink And Gitlink Parity
status: planned
---
### task: t1
```yaml
task_ref: t1
scope: [src/a.rs, src/b.rs, src/link.rs]
```
### task: t2
```yaml
task_ref: t2
scope: [src/a.rs, src/submod]
```
"#,
    );
    let _ = git_cmd(sym_repo, &["add", "."]);
    let _ = git_cmd(sym_repo, &["commit", "-m", "seed sym baseline"]);
    let sym_head = git_cmd(sym_repo, &["rev-parse", "HEAD"]);

    let sym_cfg = base_engine_config(sym_repo);
    let sym_provider =
        build_domain_providers(sym_repo, &Adapter::default(), None, Vec::new()).unwrap();
    let sym_engine = StateEngine::open(sym_cfg.clone(), sym_provider.clone()).unwrap();
    let sym_q_engine = StateQueryEngine::open_read_only(sym_cfg, sym_provider).unwrap();

    let StateCommandOutput::Start(sym_start) = sym_engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(sym_spec.to_owned()),
            run_name: Some(RunName::new("sym-parity").unwrap()),
            workflow: Some(".acdd/workflows/sym.yaml".to_owned()),
            worktree: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let sym_rid = sym_start.run.run_id.to_string();

    let sym_claim = |node: &str, worker: &str| {
        sym_engine.execute(StateCommand::Claim(ClaimReq {
            run: Some(sym_rid.clone()),
            node: Some(node.to_owned()),
            worker_id: WorkerId::new(worker).unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
    };
    let sym_pass_build = |node: &str, worker: &str| {
        sym_engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(sym_rid.clone()),
                node: node.to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new(worker).unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();
    };

    #[cfg(unix)]
    {
        let StateCommandOutput::Claim(t1_b) = sym_claim("t1.build", "b_sym").unwrap() else {
            panic!("expected ClaimResp");
        };
        let t1_wt = PathBuf::from(&t1_b.worktree);
        sym_pass_build("t1.build", "b_sym");

        fs::remove_file(t1_wt.join("src/link.rs")).unwrap();
        std::os::unix::fs::symlink("b.rs", t1_wt.join("src/link.rs")).unwrap();

        let objs_before_sym = collect_objects(sym_repo);
        let StateQueryOutput::Context(ctx_sym) = sym_q_engine
            .query(StateQuery::Context(ContextReq {
                run: Some(sym_rid.clone()),
                node: Some("t1.review".to_owned()),
                worker_id: Some(WorkerId::new("rev_sym").unwrap()),
                detail: Some(acdd_core::response::Detail::Compact),
            }))
            .unwrap()
        else {
            panic!("expected Context");
        };
        let StateQueryOutput::Show(show_sym) = sym_q_engine
            .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
                run: Some(sym_rid.clone()),
                node: Some("t1.review".to_owned()),
                ..Default::default()
            }))
            .unwrap()
        else {
            panic!("expected Show");
        };
        let objs_after_sym = collect_objects(sym_repo);
        assert_eq!(
            objs_before_sym, objs_after_sym,
            "symlink Context/Show preview must not write to .git/objects"
        );

        let StateCommandOutput::Claim(claim_sym) = sym_claim("t1.review", "rev_sym").unwrap()
        else {
            panic!("expected ClaimResp");
        };
        assert_eq!(ctx_sym.candidate_tree, claim_sym.candidate_tree);
        assert_eq!(
            ctx_sym.context_lenses.get("code.review_signals"),
            claim_sym.context_lenses.get("code.review_signals")
        );
        let show_preview = show_sym
            .context_preview
            .as_ref()
            .expect("show context_preview");
        assert_eq!(
            show_preview["candidate_tree"].as_str(),
            Some(claim_sym.candidate_tree.as_str())
        );
        assert_eq!(
            show_preview["context_lenses"].get("code.review_signals"),
            claim_sym.context_lenses.get("code.review_signals")
        );
        assert_eq!(
            claim_sym.context_lenses["code.review_signals"]["round_deltas"],
            json!([{ "round": 1, "net_loc": 0 }])
        );
    }

    let StateCommandOutput::Claim(t2_b) = sym_claim("t2.build", "b_gitlink").unwrap() else {
        panic!("expected ClaimResp");
    };
    let t2_wt = PathBuf::from(&t2_b.worktree);
    sym_pass_build("t2.build", "b_gitlink");
    git_cmd(
        &t2_wt,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sym_head},src/submod"),
        ],
    );

    let objs_before_gl = collect_objects(sym_repo);
    let ctx_gl_err = sym_q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(sym_rid.clone()),
            node: Some("t2.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_gl").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap_err();
    let show_gl_err = sym_q_engine
        .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
            run: Some(sym_rid.clone()),
            node: Some("t2.review".to_owned()),
            ..Default::default()
        }))
        .unwrap_err();
    let objs_after_gl = collect_objects(sym_repo);
    assert_eq!(
        objs_before_gl, objs_after_gl,
        "gitlink failure in Context/Show must not write to .git/objects"
    );
    let claim_gl_err = sym_claim("t2.review", "rev_gl").unwrap_err();
    assert_eq!(
        ctx_gl_err.code,
        acdd_core::errors::ErrorCode::ExternalGitDrift
    );
    assert_eq!(
        show_gl_err.code,
        acdd_core::errors::ErrorCode::ExternalGitDrift
    );
    assert_eq!(
        claim_gl_err.code,
        acdd_core::errors::ErrorCode::ExternalGitDrift
    );

    // 7. Pending managed save:none parity (#1035/#1036): colon in repo path, occupied planned
    //    worktree directory, and oversized committed file in pending_base (with zero ODB writes).
    let ws_p = Workspace::new();
    let p_dir_name = if cfg!(unix) {
        "ac012:review-probe"
    } else {
        "ac012-review-probe"
    };
    let p_repo = ws_p.root().join(p_dir_name);
    fs::create_dir_all(p_repo.join("src")).unwrap();
    fs::create_dir_all(p_repo.join(".acdd/workflows")).unwrap();
    fs::create_dir_all(p_repo.join("docs/milestones")).unwrap();
    init_git_repo_on_branch(&p_repo, "main");
    fs::write(p_repo.join(".gitignore"), ".acdd/\n.worktrees/\n").unwrap();
    fs::write(p_repo.join("src/a.rs"), "pub fn a() -> i32 { 1 }\n").unwrap();
    fs::write(
        p_repo.join(".acdd/workflows/save-none-managed.yaml"),
        r#"
version: 2
inherit: base
git: { isolation: worktree, worktrees: managed }
agents:
  builder: { mode: subagent }
  independent_reviewer: { mode: subagent }
contours:
  claims: { description: "ok", criteria: ["ok"] }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: none
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          contours: [claims]
          context: [code.review_signals]
          independent_from: [build]
          need: [build]
          save:
            readonly: { immutable: true }
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          proof: none
          save: commit
"#,
    )
    .unwrap();
    let p_spec = "docs/milestones/AC-P1035.md";
    fs::write(
        p_repo.join(p_spec),
        r#"---
id: AC-P1035
title: Pending Managed Parity Matrix
status: planned
---
### task: t1
```yaml
task_ref: t1
scope: [src/a.rs]
```
### task: t2
```yaml
task_ref: t2
scope: [src/a.rs]
```
### task: t3
```yaml
task_ref: t3
scope: [src/blocked.rs]
```
"#,
    )
    .unwrap();
    let _ = git_cmd(&p_repo, &["add", "."]);
    let _ = git_cmd(&p_repo, &["commit", "-m", "seed p1035 baseline"]);

    let mut p_cfg = base_engine_config(&p_repo);
    p_cfg.max_snapshot_file_bytes = Some(4096);
    let p_provider =
        build_domain_providers(&p_repo, &Adapter::default(), None, Vec::new()).unwrap();
    let p_engine = StateEngine::open(p_cfg.clone(), p_provider.clone()).unwrap();
    let p_q_engine = StateQueryEngine::open_read_only(p_cfg, p_provider).unwrap();
    let StateCommandOutput::Start(p_start) = p_engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(p_spec.to_owned()),
            run_name: Some(RunName::new("p1035").unwrap()),
            workflow: Some(".acdd/workflows/save-none-managed.yaml".to_owned()),
            worktree: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let p_rid = p_start.run.run_id.to_string();
    let p_claim = |node: &str, worker: &str| {
        p_engine.execute(StateCommand::Claim(ClaimReq {
            run: Some(p_rid.clone()),
            node: Some(node.to_owned()),
            worker_id: WorkerId::new(worker).unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
    };
    let p_pass = |node: &str, worker: &str| {
        p_engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(p_rid.clone()),
                node: node.to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new(worker).unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();
    };

    // 7a. Colon in repo path preserves Context/Show/Claim parity and zero ODB writes.
    let StateCommandOutput::Claim(p_t1_b) = p_claim("t1.build", "b_p1").unwrap() else {
        panic!("expected ClaimResp");
    };
    let p_run_wt = PathBuf::from(&p_t1_b.worktree);
    fs::write(p_run_wt.join("src/a.rs"), "pub fn a() -> i32 { 42 }\n").unwrap();
    git_cmd(&p_run_wt, &["add", "src/a.rs"]);
    git_cmd(&p_run_wt, &["commit", "-m", "update a in colon repo"]);
    p_pass("t1.build", "b_p1");

    let objs_before_p1 = collect_objects(&p_repo);
    let StateQueryOutput::Context(ctx_p1) = p_q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(p_rid.clone()),
            node: Some("t1.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_p1").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap()
    else {
        panic!("expected Context");
    };
    let StateQueryOutput::Show(show_p1) = p_q_engine
        .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
            run: Some(p_rid.clone()),
            node: Some("t1.review".to_owned()),
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!("expected Show");
    };
    let objs_after_p1 = collect_objects(&p_repo);
    assert_eq!(
        objs_before_p1, objs_after_p1,
        "colon-path Context/Show preview must not write to .git/objects"
    );
    let StateCommandOutput::Claim(claim_p1) = p_claim("t1.review", "rev_p1").unwrap() else {
        panic!("expected ClaimResp");
    };
    assert_eq!(ctx_p1.candidate_tree, claim_p1.candidate_tree);
    assert_eq!(
        ctx_p1.context_lenses.get("code.review_signals"),
        claim_p1.context_lenses.get("code.review_signals")
    );
    let show_p1_preview = show_p1
        .context_preview
        .as_ref()
        .expect("show p1 context_preview");
    assert_eq!(
        show_p1_preview["candidate_tree"].as_str(),
        Some(claim_p1.candidate_tree.as_str())
    );
    assert_eq!(
        show_p1_preview["context_lenses"].get("code.review_signals"),
        claim_p1.context_lenses.get("code.review_signals")
    );

    // 7b. Occupied planned managed worktree path fails with ExternalGitDrift across Context/Show/Claim.
    let _ = p_claim("t2.build", "b_p2").unwrap();
    p_pass("t2.build", "b_p2");
    let occupied_wt = p_repo.join(".worktrees").join("p1035-t2");
    fs::create_dir_all(&occupied_wt).unwrap();
    let objs_before_p2 = collect_objects(&p_repo);
    let ctx_p2_err = p_q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(p_rid.clone()),
            node: Some("t2.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_p2").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap_err();
    let show_p2_err = p_q_engine
        .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
            run: Some(p_rid.clone()),
            node: Some("t2.review".to_owned()),
            ..Default::default()
        }))
        .unwrap_err();
    let objs_after_p2 = collect_objects(&p_repo);
    assert_eq!(
        objs_before_p2, objs_after_p2,
        "occupied-worktree Context/Show failure must not write to .git/objects"
    );
    let claim_p2_err = p_claim("t2.review", "rev_p2").unwrap_err();
    assert_eq!(
        ctx_p2_err.code,
        acdd_core::errors::ErrorCode::ExternalGitDrift
    );
    assert_eq!(
        show_p2_err.code,
        acdd_core::errors::ErrorCode::ExternalGitDrift
    );
    assert_eq!(
        claim_p2_err.code,
        acdd_core::errors::ErrorCode::ExternalGitDrift
    );

    // 7c. Committed oversized file in pending_base fails with ExternalGitDrift across Context/Show/Claim.
    let _ = p_claim("t3.build", "b_p3").unwrap();
    fs::write(p_run_wt.join("src/blocked.rs"), "a".repeat(5001)).unwrap();
    git_cmd(&p_run_wt, &["add", "src/blocked.rs"]);
    git_cmd(&p_run_wt, &["commit", "-m", "commit oversized file"]);
    p_pass("t3.build", "b_p3");

    let objs_before_p3 = collect_objects(&p_repo);
    let ctx_p3_err = p_q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(p_rid.clone()),
            node: Some("t3.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_p3").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap_err();
    let show_p3_err = p_q_engine
        .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
            run: Some(p_rid.clone()),
            node: Some("t3.review".to_owned()),
            ..Default::default()
        }))
        .unwrap_err();
    let objs_after_p3 = collect_objects(&p_repo);
    assert_eq!(
        objs_before_p3, objs_after_p3,
        "oversized pending_base Context/Show failure must not write to .git/objects"
    );
    let claim_p3_err = p_claim("t3.review", "rev_p3").unwrap_err();
    assert_eq!(
        ctx_p3_err.code,
        acdd_core::errors::ErrorCode::ExternalGitDrift
    );
    assert_eq!(
        show_p3_err.code,
        acdd_core::errors::ErrorCode::ExternalGitDrift
    );
    assert_eq!(
        claim_p3_err.code,
        acdd_core::errors::ErrorCode::ExternalGitDrift
    );
}

#[test]
fn scoped_prod_net_loc_is_content_bound_and_credits_only_inline_test_lines() {
    use acdd_core::config::Adapter;
    use acdd_core::path_policy::WorkspacePathPolicy;
    use acdd_core::ports::BudgetFactsReq;
    use acdd_state::git_ops::snapshot::current_scope_tree;
    use contextunity_acdd::state_bridge::services::build_domain_providers;

    const MODULE: &str = "#[cfg(test)]\nmod tests {\n    fn a() {}\n    fn b() {}\n}\n";
    let lib = |prod: &str, tests: &str| {
        format!("{prod}pub fn base() {{}}\n#[cfg(test)]\nmod tests {{\n{tests}}}\n")
    };
    // (name, baseline files, candidate files, net with content-bound facts, net with the unavailable-facts fallback,
    // user `diff.noprefix`)
    let encoder = "src/protocol/test/encoder.rs";
    let cases = [
        (
            "replacement keeps prod lines, drops inline test lines and test-role files",
            vec![("src/lib.rs", lib("", "    fn a() {}\n"))],
            vec![
                (
                    "src/lib.rs",
                    lib(
                        "fn p1() {}\nfn p2() {}\n",
                        "    fn a() {}\n    fn n1() {}\n    fn n2() {}\n",
                    ),
                ),
                (
                    "src/foo_tests.rs",
                    "fn x() {}\nfn y() {}\nfn z() {}\n".into(),
                ),
                ("tests/it.rs", "fn t() {}\n".repeat(10)),
            ],
            2 + 3,
            2 + 2 + 3,
            false,
        ),
        (
            "user diff.noprefix keeps inline test lines excluded",
            vec![("src/lib.rs", lib("", "    fn a() {}\n"))],
            vec![(
                "src/lib.rs",
                lib("fn p1() {}\n", "    fn a() {}\n    fn n1() {}\n"),
            )],
            1,
            1 + 1,
            true,
        ),
        (
            "declared production override counts prod lines and still drops inline test lines",
            vec![(encoder, "pub fn base() {}\n".into())],
            vec![(encoder, lib("fn p1() {}\nfn p2() {}\n", "    fn a() {}\n"))],
            2,
            0,
            false,
        ),
        (
            "whole test-module deletion is not credited to production",
            vec![("src/lib.rs", format!("pub fn base() {{}}\n{MODULE}"))],
            vec![(
                "src/lib.rs",
                "pub fn base() {}\nfn p1() {}\nfn p2() {}\nfn p3() {}\n".into(),
            )],
            3,
            3 - 5,
            false,
        ),
        (
            "test-role framework path stays excluded",
            vec![("src/lib.rs", "pub fn base() {}\n".into())],
            vec![
                ("src/lib.rs", "pub fn base() {}\nfn p1() {}\n".into()),
                ("src/spec_support/h.rs", "fn h() {}\n".repeat(4)),
            ],
            1,
            1 + 4,
            false,
        ),
    ];
    for (name, before, after, bound, fallback, noprefix) in cases {
        let ws = Workspace::new();
        let repo = ws.root();
        init_git_repo_on_branch(repo, "main");
        let adapter = Adapter {
            file_roles: acdd_core::file_roles::FileRolePatterns {
                test: vec!["spec_support".into()],
                production: vec![encoder.into()],
                ..Default::default()
            },
            ..Adapter::default()
        };
        ws.write(
            "acdd.yaml",
            &format!("roots: [src, tests]\nfile_roles:\n  test: [spec_support]\n  production: [{encoder}]\n"),
        );
        if noprefix {
            git_cmd(repo, &["config", "diff.noprefix", "true"]);
        }
        for (path, content) in &before {
            ws.write(path, content);
        }
        git_cmd(repo, &["add", "."]);
        git_cmd(repo, &["commit", "-m", "baseline"]);
        let baseline = git_cmd(repo, &["rev-parse", "HEAD"]);
        for (path, content) in &after {
            ws.write(path, content);
        }
        let policy = WorkspacePathPolicy::default();
        let tree = current_scope_tree(repo, None, &policy).expect("tree");
        let provider = build_domain_providers(repo, &adapter, None, Vec::new()).unwrap();
        let facts_req = BudgetFactsReq {
            worktree: repo.to_path_buf(),
            baseline: baseline.clone(),
            candidate_tree: tree.clone(),
            scope: Vec::new(),
            path_policy: policy.clone(),
            alt_object_dir: None,
        };
        let facts = provider.budget_test_facts(&facts_req).expect("facts");
        let net = |facts: Option<&acdd_core::ports::BudgetTestFacts>| {
            acdd_state::usecases::submit::compute_scoped_prod_net_loc(
                repo,
                &baseline,
                &tree,
                &[],
                &policy,
                facts,
                None,
            )
            .expect("net loc")
        };
        assert_eq!(net(Some(&facts)), bound, "{name}");
        assert_eq!(net(None), fallback, "{name} (fallback)");
        // The budget reads the exact blobs, so reindexing the live worktree never moves it.
        ws.write("src/lib.rs", "pub fn changed_after_the_candidate() {}\n");
        ws.build();
        let again = provider
            .budget_test_facts(&facts_req)
            .expect("facts after reindex");
        assert_eq!(net(Some(&again)), bound, "{name} (after reindex)");
        // Facts bound to another tree are discarded in favour of the fallback.
        let stale = acdd_core::ports::BudgetTestFacts {
            candidate_tree: baseline_tree(repo),
            ..facts
        };
        assert_eq!(net(Some(&stale)), fallback, "{name} (stale facts)");
    }
}

fn baseline_tree(repo: &std::path::Path) -> acdd_core::contracts::ids::TreeOid {
    acdd_core::contracts::ids::TreeOid::new(git_cmd(repo, &["rev-parse", "HEAD^{tree}"]))
        .expect("tree oid")
}
