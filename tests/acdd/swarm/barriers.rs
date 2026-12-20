use super::{
    setup_swarm_test_repo, start_in_mem_run, swarm_claim_cmd, swarm_pass_cmd, swarm_reject_cmd,
};
use acdd_core::contracts::ids::{RunId, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::response::Detail;
use acdd_state::harness::RunHarness;
use acdd_state::machine::schedule::compute_schedule_with_specs;
use acdd_state::types::{
    ArtifactKind, ClaimOutcome, FindingItem, FindingSeverity, NodeStatus, RejectionFindings,
    RejectionKind, SubmitAction, ValidatedObservations,
};
use acdd_state::usecases::dto::{ClaimReq, StartReq, StateCommand, StateCommandOutput, SubmitReq};
use acdd_state::usecases::StateEngineConfig;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[test]
fn parallel_mode_admission_next_concurrency_and_consolidated_barrier_rejection() {
    let wf_window = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: checks
    mode: parallel
    max_concurrency: 2
    gates:
      - id: a
        agent: worker
        proof: none
        save: none
      - id: b
        agent: worker
        proof: none
        save: none
      - id: c
        agent: worker
        proof: none
        save: none
    pass: done
  - id: done
    proof: none
    save: none
"#;
    let wf_fail_target = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
proofs:
  par_review:
    rejection_kinds: [architectural_drift, defect]
    schema: { type: object }
gates:
  - id: build
    agent: worker
    proof: none
    save: none
    pass: checks
  - id: checks
    mode: parallel
    max_concurrency: 2
    fail:
      architectural_drift:
        to: build
        reset_context: true
      defect: build
    gates:
      - id: a
        agent: worker
        proof: par_review
        save: none
      - id: b
        agent: worker
        proof: par_review
        save: none
      - id: c
        agent: worker
        proof: par_review
        save: none
    pass: done
  - id: done
    proof: none
    save: none
"#;
    let wf_escalate = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: checks
    mode: parallel
    max_concurrency: 2
    max_attempts: 2
    gates:
      - id: a
        agent: worker
        proof: none
        save: none
        max_attempts: 1
      - id: b
        agent: worker
        proof: none
        save: none
      - id: c
        agent: worker
        proof: none
        save: none
"#;

    let tmp = ScopedTempDir::create("acdd-swarm-parallel-inmem").expect("tempdir");
    let root = tmp.path().to_path_buf();
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::write(root.join(".acdd/workflows/parallel.yaml"), wf_window).unwrap();
    fs::write(
        root.join(".acdd/workflows/parallel_fail.yaml"),
        wf_fail_target,
    )
    .unwrap();
    fs::write(
        root.join(".acdd/workflows/parallel_escalate.yaml"),
        wf_escalate,
    )
    .unwrap();

    let h = RunHarness::in_memory().unwrap();
    let cfg = super::super::support::base_engine_config(&root);
    let provider = CompositeDomainProvider::default();

    let claim_req = |run_id: &str, node: &str, worker: &str| {
        StateCommand::Claim(ClaimReq {
            run: Some(run_id.to_owned()),
            node: Some(node.to_owned()),
            worker_id: WorkerId::new(worker).unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        })
    };
    let submit_pass_with_evidence =
        |run_id: &str, node: &str, worker: &str, custom_evidence: Option<serde_json::Value>| {
            StateCommand::Submit(Box::new(SubmitReq {
                run: Some(run_id.to_owned()),
                node: node.to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new(worker).unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: None,
                custom_evidence,
                verified_invariants: Vec::new(),
                summary: Some("passed".to_owned()),
                allow_main: false,
                worktree: None,
            }))
        };
    let submit_pass = |run_id: &str, node: &str, worker: &str| {
        submit_pass_with_evidence(run_id, node, worker, None)
    };
    let ready_cursors = |run_id: &RunId| -> Vec<String> {
        let snap = h.reader().load_run_graph(run_id).unwrap().unwrap();
        let sched =
            compute_schedule_with_specs(&snap, &ValidatedObservations::default(), None).unwrap();
        sched
            .ready_root_nodes
            .into_iter()
            .map(|id| {
                acdd_core::contracts::ids::NodeCursor::from_node_id(&id)
                    .unwrap()
                    .to_string()
            })
            .collect()
    };

    // 1. Sliding window `max_concurrency: 2` admission and promotion.
    let run1 = match h
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/parallel.yaml".to_owned()),
                goal: Some("parallel window".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id,
        other => panic!("unexpected start output: {other:?}"),
    };
    let run1_str = run1.to_string();
    assert_eq!(ready_cursors(&run1), vec!["checks.a", "checks.b"]);

    for (cursor, worker) in [("checks.a", "w-a"), ("checks.b", "w-b")] {
        h.execute(&cfg, &provider, claim_req(&run1_str, cursor, worker))
            .unwrap();
    }
    h.execute(&cfg, &provider, submit_pass(&run1_str, "checks.a", "w-a"))
        .unwrap();
    assert_eq!(ready_cursors(&run1), vec!["checks.c"]);

    // 2. Consolidated barrier rejection -> fail target `ClaimResp.unresolved_findings` + `context_reset_required`.
    let h2 = RunHarness::in_memory().unwrap();
    let run2 = match h2
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/parallel_fail.yaml".to_owned()),
                goal: Some("parallel consolidated reject".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id,
        other => panic!("unexpected start output: {other:?}"),
    };
    let run2_str = run2.to_string();
    h2.execute(&cfg, &provider, claim_req(&run2_str, "build", "w-build"))
        .unwrap();
    h2.execute(&cfg, &provider, submit_pass(&run2_str, "build", "w-build"))
        .unwrap();

    for (cursor, worker) in [("checks.a", "w-a"), ("checks.b", "w-b")] {
        h2.execute(&cfg, &provider, claim_req(&run2_str, cursor, worker))
            .unwrap();
    }

    h2.execute(
        &cfg,
        &provider,
        submit_pass_with_evidence(&run2_str, "checks.a", "w-a", Some(serde_json::json!({}))),
    )
    .unwrap();
    h2.execute(&cfg, &provider, claim_req(&run2_str, "checks.c", "w-c"))
        .unwrap();

    h2.execute(
        &cfg,
        &provider,
        StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run2_str.clone()),
            node: "checks.c".to_owned(),
            action: SubmitAction::Reject,
            worker_id: WorkerId::new("w-c").unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::defect(),
                summary: "branch c defect".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: Some("src/c.rs".to_owned()),
                    message: "issue c".to_owned(),
                    remediation: "fix c".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })),
    )
    .unwrap();

    let b_resp = match h2
        .execute(
            &cfg,
            &provider,
            StateCommand::Submit(Box::new(SubmitReq {
                run: Some(run2_str.clone()),
                node: "checks.b".to_owned(),
                action: SubmitAction::Reject,
                worker_id: WorkerId::new("w-b").unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: Some(RejectionFindings {
                    kind: RejectionKind::architectural_drift(),
                    summary: "branch b drift".to_owned(),
                    blackboard_message_id: None,
                    items: vec![FindingItem {
                        severity: FindingSeverity::High,
                        path: Some("src/b.rs".to_owned()),
                        message: "issue b".to_owned(),
                        remediation: "fix b".to_owned(),
                    }],
                }),
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })),
        )
        .unwrap()
    {
        StateCommandOutput::Submit(s) => s,
        other => panic!("unexpected submit output: {other:?}"),
    };
    assert_eq!(b_resp.new_node_status, NodeStatus::Pending);

    let snap = h2.reader().load_run_graph(&run2).unwrap().unwrap();
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:build")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    let c_round2 = snap
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "root:checks.c")
        .unwrap();
    assert_eq!(c_round2.status, NodeStatus::Pending);
    assert_eq!(
        c_round2.claim_revision, 2,
        "reset must advance checks.c claim_revision past its Round-1 barrier_pending artifact"
    );
    let consolidated = snap
        .artifacts
        .iter()
        .rfind(|a| a.node_id.as_str() == "root:checks" && a.kind == ArtifactKind::Findings)
        .expect("consolidated findings artifact on root:checks");
    let val: serde_json::Value = serde_json::from_str(&consolidated.payload_json).unwrap();
    assert_eq!(val["kind"], "architectural_drift");
    assert_eq!(val["reset_gate_id"], "build");
    let summary = val["summary"].as_str().unwrap();
    assert!(summary.contains("branch c defect"), "{summary}");
    assert!(summary.contains("branch b drift"), "{summary}");
    assert_eq!(val["items"].as_array().unwrap().len(), 2);

    let build_reclaim = match h2
        .execute(&cfg, &provider, claim_req(&run2_str, "build", "w-build-2"))
        .unwrap()
    {
        StateCommandOutput::Claim(c) => c,
        other => panic!("unexpected claim output: {other:?}"),
    };
    assert!(build_reclaim.context_reset_required);
    assert_eq!(
        build_reclaim.session_action,
        Some(acdd_state::runner::waves::SessionAction::Fresh)
    );
    let uf = build_reclaim
        .unresolved_findings
        .expect("build reclaim must receive consolidated unresolved_findings");
    let uf_summary = uf["findings"]["summary"].as_str().unwrap();
    assert!(uf_summary.contains("branch c defect"), "{uf_summary}");
    assert!(uf_summary.contains("branch b drift"), "{uf_summary}");

    h2.execute(
        &cfg,
        &provider,
        submit_pass(&run2_str, "build", "w-build-2"),
    )
    .unwrap();
    let snap_r2 = h2.reader().load_run_graph(&run2).unwrap().unwrap();
    assert_eq!(
        snap_r2
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.c")
            .unwrap()
            .status,
        NodeStatus::Pending
    );
    for (cursor, worker) in [("checks.a", "w-a2"), ("checks.b", "w-b2")] {
        h2.execute(&cfg, &provider, claim_req(&run2_str, cursor, worker))
            .unwrap();
        h2.execute(
            &cfg,
            &provider,
            submit_pass_with_evidence(&run2_str, cursor, worker, Some(serde_json::json!({}))),
        )
        .unwrap();
    }
    h2.execute(&cfg, &provider, claim_req(&run2_str, "checks.c", "w-c2"))
        .unwrap();
    h2.execute(
        &cfg,
        &provider,
        submit_pass_with_evidence(&run2_str, "checks.c", "w-c2", Some(serde_json::json!({}))),
    )
    .unwrap();
    let done_claim = match h2
        .execute(&cfg, &provider, claim_req(&run2_str, "done", "w-done"))
        .unwrap()
    {
        StateCommandOutput::Claim(c) => c,
        other => panic!("unexpected claim output: {other:?}"),
    };
    assert!(
        done_claim.unresolved_findings.is_none(),
        "completed container findings must not leak to downstream done: {:?}",
        done_claim.unresolved_findings
    );

    // 3. Barrier `max_attempts` escalation when a parked sibling exhausted attempts and the final sibling passes.
    let h3 = RunHarness::in_memory().unwrap();
    let run3 = match h3
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/parallel_escalate.yaml".to_owned()),
                goal: Some("parallel escalation".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id,
        other => panic!("unexpected start output: {other:?}"),
    };
    let run3_str = run3.to_string();
    for (cursor, worker) in [("checks.a", "w-a"), ("checks.b", "w-b")] {
        h3.execute(&cfg, &provider, claim_req(&run3_str, cursor, worker))
            .unwrap();
    }
    h3.execute(
        &cfg,
        &provider,
        StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run3_str.clone()),
            node: "checks.a".to_owned(),
            action: SubmitAction::Reject,
            worker_id: WorkerId::new("w-a").unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::defect(),
                summary: "exhausted branch a".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: Some("src/a.rs".to_owned()),
                    message: "fatal a".to_owned(),
                    remediation: "fix a".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })),
    )
    .unwrap();
    h3.execute(&cfg, &provider, submit_pass(&run3_str, "checks.b", "w-b"))
        .unwrap();

    let snap3 = h3.reader().load_run_graph(&run3).unwrap().unwrap();
    let status_of = |id: &str| {
        snap3
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == id)
            .map(|n| n.status)
            .unwrap()
    };
    assert_eq!(status_of("root:checks"), NodeStatus::Escalated);
    assert_eq!(status_of("root:checks.a"), NodeStatus::Escalated);
    assert_eq!(status_of("root:checks.b"), NodeStatus::Completed);
    assert_eq!(status_of("root:checks.c"), NodeStatus::Cancelled);
}

#[test]
fn parallel_barrier_declarative_priority_matrix() {
    fn pass_cmd(
        run: &str,
        node: &str,
        worker: &str,
        custom_evidence: Option<serde_json::Value>,
    ) -> StateCommand {
        StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run.to_owned()),
            node: node.to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new(worker).unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: None,
            custom_evidence,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        }))
    }

    fn reject_cmd(run: &str, node: &str, worker: &str, kind: &str) -> StateCommand {
        StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run.to_owned()),
            node: node.to_owned(),
            action: SubmitAction::Reject,
            worker_id: WorkerId::new(worker).unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::new(kind).unwrap(),
                summary: format!("{node} {kind}"),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: None,
                    message: "msg".to_owned(),
                    remediation: "fix".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        }))
    }

    fn start_and_claim_checks(
        root: &Path,
        cfg: &StateEngineConfig,
        provider: &CompositeDomainProvider,
        label: &str,
        wf_rel: String,
        wf: &str,
        inputs: Option<serde_json::Value>,
    ) -> (RunHarness, RunId, String) {
        fs::write(root.join(&wf_rel), wf).unwrap();
        let h = RunHarness::in_memory().unwrap();
        let run_id = match h
            .execute(
                cfg,
                provider,
                StateCommand::Start(StartReq {
                    workflow: Some(wf_rel),
                    goal: Some(label.to_owned()),
                    in_place: true,
                    inputs,
                    ..Default::default()
                }),
            )
            .unwrap()
        {
            StateCommandOutput::Start(s) => s.run.run_id,
            other => panic!("{label}: expected Start: {other:?}"),
        };
        let rstr = run_id.to_string();
        h.execute(cfg, provider, swarm_claim_cmd(&rstr, Some("build"), "wb"))
            .unwrap();
        h.execute(cfg, provider, pass_cmd(&rstr, "build", "wb", None))
            .unwrap();
        for (br, w) in [("checks.a", "wa"), ("checks.b", "wc")] {
            h.execute(cfg, provider, swarm_claim_cmd(&rstr, Some(br), w))
                .unwrap();
        }
        (h, run_id, rstr)
    }

    fn assert_rejected_submit_unchanged(
        h: &RunHarness,
        run_id: &RunId,
        label: &str,
        err: AcddError,
    ) {
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}");
        let unchanged = h.reader().load_run_graph(run_id).unwrap().unwrap();
        let node_a = unchanged
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.a")
            .unwrap();
        assert_eq!(node_a.status, NodeStatus::InProgress, "{label}");
        assert_eq!(node_a.attempt, 0, "{label}");
        assert!(
            unchanged
                .claims
                .iter()
                .any(|c| c.node_id.as_str() == "root:checks.a" && c.outcome == ClaimOutcome::Active),
            "{label}: active claim must remain intact"
        );
        assert!(
            !unchanged
                .artifacts
                .iter()
                .any(|a| a.kind == ArtifactKind::Findings),
            "{label}: invalid reject must not persist findings"
        );
    }

    let tmp = ScopedTempDir::create("acdd-swarm-par-priority").expect("tempdir");
    let root = tmp.path().to_path_buf();
    let cfg = super::super::support::base_engine_config(&root);
    let provider = CompositeDomainProvider::default();
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();

    let cases = [
        (
            "arch_first_bugfix_then_arch",
            "      architecture:\n        to: rearchitect\n        reset_context: true\n      bugfix: build",
            "checks.a",
            "bugfix",
            "checks.b",
            "architecture",
            "architecture",
            "root:rearchitect",
            true,
        ),
        (
            "arch_first_arch_then_bugfix",
            "      architecture:\n        to: rearchitect\n        reset_context: true\n      bugfix: build",
            "checks.b",
            "architecture",
            "checks.a",
            "bugfix",
            "architecture",
            "root:rearchitect",
            true,
        ),
        (
            "bugfix_first_bugfix_then_arch",
            "      bugfix: build\n      architecture:\n        to: rearchitect\n        reset_context: true",
            "checks.a",
            "bugfix",
            "checks.b",
            "architecture",
            "bugfix",
            "root:build",
            false,
        ),
        (
            "bugfix_first_arch_then_bugfix",
            "      bugfix: build\n      architecture:\n        to: rearchitect\n        reset_context: true",
            "checks.b",
            "architecture",
            "checks.a",
            "bugfix",
            "bugfix",
            "root:build",
            false,
        ),
    ];

    for (
        label,
        fail_block,
        first_branch,
        first_kind,
        second_branch,
        second_kind,
        expected_kind,
        expected_ready_node,
        expected_reset,
    ) in cases
    {
        let wf_rel = format!(".acdd/workflows/{label}.yaml");
        let wf = format!(
            r#"version: 2
inherit: none
agents:
  worker: {{ mode: subagent }}
proofs:
  custom_par:
    rejection_kinds: [architecture, bugfix]
    schema: {{ type: object }}
gates:
  - id: build
    agent: worker
    proof: none
    save: none
    pass: checks
  - id: checks
    mode: parallel
    max_concurrency: 2
    fail:
{fail_block}
    gates:
      - id: a
        agent: worker
        proof: custom_par
        save: none
      - id: b
        agent: worker
        proof: custom_par
        save: none
    pass: done
  - id: rearchitect
    agent: worker
    proof: none
    save: none
    pass: build
  - id: done
    proof: none
    save: none
"#
        );
        let (h, run_id, rstr) =
            start_and_claim_checks(&root, &cfg, &provider, label, wf_rel, &wf, None);
        let workers = BTreeMap::from([("checks.a", "wa"), ("checks.b", "wc")]);
        for (br, k) in [(first_branch, first_kind), (second_branch, second_kind)] {
            h.execute(&cfg, &provider, reject_cmd(&rstr, br, workers[br], k))
                .unwrap();
        }

        let snap = h.reader().load_run_graph(&run_id).unwrap().unwrap();
        assert_eq!(
            snap.nodes
                .iter()
                .find(|n| n.node_id.as_str() == expected_ready_node)
                .unwrap()
                .status,
            NodeStatus::Ready,
            "{label}: expected {expected_ready_node} to become Ready"
        );
        let art = snap
            .artifacts
            .iter()
            .rfind(|a| a.node_id.as_str() == "root:checks" && a.kind == ArtifactKind::Findings)
            .unwrap();
        let val: serde_json::Value = serde_json::from_str(&art.payload_json).unwrap();
        assert_eq!(val["kind"], expected_kind, "{label}");
        assert_eq!(val["reset_worker_context"], expected_reset, "{label}");
        if expected_reset {
            assert_eq!(val["reset_gate_id"], "build", "{label}");
        } else {
            assert!(val["reset_gate_id"].is_null(), "{label}");
        }
    }

    let mixed_cases = [
        (
            "mixed_parent_map_child_scalar",
            "      bugfix: build",
            "        fail: b",
            true,
        ),
        (
            "mixed_parent_scalar_child_map",
            "    fail: build",
            "        fail:\n          bugfix:\n            to: b\n            reset_context: true",
            false,
        ),
    ];
    for (label, parent_fail, child_a_fail, reject_unknown_kind) in mixed_cases {
        let wf_rel = format!(".acdd/workflows/{label}.yaml");
        let parent_fail_block = if parent_fail.trim_start().starts_with("fail:") {
            parent_fail.to_owned()
        } else {
            format!("    fail:\n{parent_fail}")
        };
        let wf = format!(
            r#"version: 2
inherit: none
agents:
  worker: {{ mode: subagent }}
proofs:
  custom_par:
    rejection_kinds: [bugfix]
    schema: {{ type: object }}
gates:
  - id: build
    agent: worker
    proof: none
    save: none
    pass: checks
  - id: checks
    mode: parallel
    max_concurrency: 2
{parent_fail_block}
    gates:
      - id: a
        agent: worker
        proof: custom_par
        save: none
{child_a_fail}
      - id: b
        agent: worker
        proof: custom_par
        save: none
    pass: done
  - id: done
    proof: none
    save: none
"#
        );
        let (h, run_id, rstr) =
            start_and_claim_checks(&root, &cfg, &provider, label, wf_rel, &wf, None);

        if reject_unknown_kind {
            let err = h
                .execute(
                    &cfg,
                    &provider,
                    reject_cmd(&rstr, "checks.a", "wa", "unknown_kind"),
                )
                .unwrap_err();
            assert_rejected_submit_unchanged(&h, &run_id, label, err);
        }

        h.execute(
            &cfg,
            &provider,
            reject_cmd(&rstr, "checks.a", "wa", "bugfix"),
        )
        .unwrap();
        h.execute(
            &cfg,
            &provider,
            pass_cmd(&rstr, "checks.b", "wc", Some(json!({}))),
        )
        .unwrap();

        let snap = h.reader().load_run_graph(&run_id).unwrap().unwrap();
        assert_eq!(
            snap.nodes
                .iter()
                .find(|n| n.node_id.as_str() == "root:build")
                .unwrap()
                .status,
            NodeStatus::Ready,
            "{label}: parent fail route must activate build"
        );
        assert_eq!(
            snap.nodes
                .iter()
                .find(|n| n.node_id.as_str() == "root:checks.b")
                .unwrap()
                .status,
            NodeStatus::Pending,
            "{label}: child b must reset with barrier"
        );
        let art = snap
            .artifacts
            .iter()
            .rfind(|a| a.node_id.as_str() == "root:checks" && a.kind == ArtifactKind::Findings)
            .unwrap();
        let val: serde_json::Value = serde_json::from_str(&art.payload_json).unwrap();
        assert_eq!(val["kind"], "bugfix", "{label}");
        assert_eq!(val["reset_worker_context"], false, "{label}");
        assert!(val["reset_gate_id"].is_null(), "{label}");
    }

    for (label, has_fallback) in [
        ("when_parallel_fallback", true),
        ("when_parallel_no_fallback", false),
    ] {
        let wf_rel = format!(".acdd/workflows/{label}.yaml");
        let fallback_line = if has_fallback {
            "      bugfix: build\n"
        } else {
            ""
        };
        let wf = format!(
            r#"version: 2
inherit: none
agents:
  worker: {{ mode: subagent, reuse: on_reject }}
proofs:
  custom_par:
    rejection_kinds: [architecture, bugfix]
    schema: {{ type: object }}
gates:
  - id: build
    agent: worker
    proof: none
    save: none
    pass: checks
  - id: checks
    mode: parallel
    max_concurrency: 2
    fail:
      architecture:
        to: retry
        reset_context: true
{fallback_line}    gates:
      - id: a
        agent: worker
        proof: custom_par
        save: none
      - id: b
        agent: worker
        proof: custom_par
        save: none
    pass: done
  - id: retry
    agent: worker
    when: input.enabled
    proof: none
    save: none
    pass: done
  - id: done
    proof: none
    save: none
"#
        );
        let (h, run_id, rstr) = start_and_claim_checks(
            &root,
            &cfg,
            &provider,
            label,
            wf_rel,
            &wf,
            Some(json!({ "enabled": false })),
        );
        let rej_res = h.execute(
            &cfg,
            &provider,
            reject_cmd(&rstr, "checks.a", "wa", "architecture"),
        );
        if !has_fallback {
            let err = rej_res.expect_err(&format!(
                "{label}: no-fallback must fail closed before parking"
            ));
            assert_rejected_submit_unchanged(&h, &run_id, label, err);
            continue;
        }
        rej_res.unwrap();
        h.execute(
            &cfg,
            &provider,
            pass_cmd(&rstr, "checks.b", "wc", Some(json!({}))),
        )
        .unwrap();
        let snap = h.reader().load_run_graph(&run_id).unwrap().unwrap();
        assert_eq!(
            snap.nodes
                .iter()
                .find(|n| n.node_id.as_str() == "root:build")
                .unwrap()
                .status,
            NodeStatus::Ready,
            "{label}: fallback must activate build"
        );
        assert_eq!(
            snap.nodes
                .iter()
                .find(|n| n.node_id.as_str() == "root:done")
                .unwrap()
                .status,
            NodeStatus::Pending,
            "{label}: done must stay Pending"
        );
        let art = snap
            .artifacts
            .iter()
            .rfind(|a| a.node_id.as_str() == "root:checks" && a.kind == ArtifactKind::Findings)
            .unwrap();
        let val: serde_json::Value = serde_json::from_str(&art.payload_json).unwrap();
        assert_eq!(val["reset_worker_context"], true, "{label}");
        assert_eq!(val["reset_gate_id"], "build", "{label}");
        let b_claim = match h
            .execute(
                &cfg,
                &provider,
                swarm_claim_cmd(&rstr, Some("build"), "wb2"),
            )
            .unwrap()
        {
            StateCommandOutput::Claim(c) => c,
            other => panic!("{label}: expected Claim: {other:?}"),
        };
        assert!(
            b_claim.context_reset_required,
            "{label}: fallback build claim must require context reset"
        );
    }
}

#[test]
fn parallel_barrier_escalation_cancels_in_progress_task_gate_claims() {
    let (_tmp, cfg, provider) = setup_swarm_test_repo("wave3-r4-par-esc");
    let root = _tmp.path();
    std::fs::write(
        root.join(".acdd/workflows/r4_parallel_escalate.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
  a2: { mode: inline }
  a3: { mode: inline }
gates:
  - id: par_esc
    mode: parallel
    gates:
      - id: work
        agent: a1
        save: none
        swarm:
          over:
            items: ["s1", "s2"]
      - id: rev1
        agent: a2
        save: none
        max_attempts: 1
        fail: work
      - id: rev2
        agent: a3
        save: none
        max_attempts: 1
        fail: work
"#,
    )
    .unwrap();
    let h6 = RunHarness::in_memory().unwrap();
    let run6 = start_in_mem_run(
        &h6,
        &cfg,
        &provider,
        ".acdd/workflows/r4_parallel_escalate.yaml",
        "par-esc",
    )
    .as_str()
    .to_owned();
    h6.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run6, Some("0.work"), "a1"),
    )
    .unwrap();
    h6.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run6, Some("par_esc.rev1"), "a2"),
    )
    .unwrap();
    h6.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run6, Some("par_esc.rev2"), "a3"),
    )
    .unwrap();
    h6.execute(
        &cfg,
        &provider,
        swarm_reject_cmd(&run6, "par_esc.rev1", "a2"),
    )
    .unwrap();
    h6.execute(&cfg, &provider, swarm_pass_cmd(&run6, "0.work", "a1"))
        .unwrap();
    h6.execute(&cfg, &provider, swarm_pass_cmd(&run6, "par_esc.rev2", "a3"))
        .unwrap();
    let g6_done = h6
        .reader()
        .load_run_graph(&RunId::new(&run6).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        g6_done
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "task:1:work")
            .unwrap()
            .status,
        NodeStatus::Cancelled,
        "escalated parallel barrier must cancel unsettled nested TaskGate"
    );
    assert!(
        g6_done.claims.iter().all(|c| c.ended_at.is_some()),
        "all claims including nested TaskGate must be closed on escalation"
    );
}
