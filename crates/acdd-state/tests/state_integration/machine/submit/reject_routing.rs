use super::*;

#[test]
fn submit_reject_routing_reset_context_and_when_fallback_matrix() {
    let t_a = tree('a');
    let obs_a = obs_with_tree(t_a.clone());

    // Verify `architectural_drift -> rearchitect -> build` resets stale `build`/`review` and
    // unused `rearchitect` becomes `Cancelled` when `deliver` completes the task.
    let mut drift_profile = RunHarness::canonical_machine_profile(IsolationMode::Worktree);
    drift_profile.gates.remove(0);
    if let Some(ref mut sw) = drift_profile.gates[0].swarm {
        sw.gates[1].fail = Some(MachineFailRouting::Routes(vec![
            MachineFailRoute {
                kind: RejectionKind::architectural_drift(),
                to: "rearchitect".to_owned(),
                reset_context: true,
            },
            MachineFailRoute {
                kind: RejectionKind::defect(),
                to: "build".to_owned(),
                reset_context: false,
            },
        ]));
        sw.gates.push(MachineGateDef {
            agent: Some("architect".to_owned()),
            pass: Some("build".to_owned()),
            max_attempts: 3,
            ..MachineGateDef::minimal(g("rearchitect"))
        });
    }
    let drift_run = RunId::new("run-drift").unwrap();
    let drift_input = BuildGraphInput {
        run_id: drift_run.clone(),
        run_name: RunName::new("AC-102").unwrap(),
        collection: Some("milestones".to_owned()),
        workspace: "/repo".to_owned(),
        spec_path: Some("docs/milestones/AC-102.md".to_owned()),
        is_ephemeral: false,
        target_base: Some("main".to_owned()),
        target_base_commit: Some(commit('1')),
        branch: Some("milestone/AC-102".to_owned()),
        worktree: Some("/repo/.worktrees/AC-102".to_owned()),
        trace_id: "0123456789abcdef0123456789abcdef".to_owned(),
        created_at: "2026-11-17T09:00:00.000Z".to_owned(),
        spec: MachineSpecInput {
            tasks: vec![
                make_task("T1", &["code"], &["crates/a/**"], &[], &drift_run),
                make_task("T2", &["code"], &["crates/b/**"], &[], &drift_run),
            ],
            spec_digest: "drift-sha".to_owned(),
        },
    };
    let mut d_snap = build_initial_run_graph(&drift_profile, &drift_input).unwrap();
    // Simulate completed build & active review on T1, then reject with ArchitecturalDrift.
    {
        let build_n = d_snap
            .nodes
            .iter_mut()
            .find(|n| n.node_id == "task:T1:build")
            .unwrap();
        build_n.status = NodeStatus::Completed;
        build_n.accepted_tree = Some(t_a.clone());
        build_n.accepted_definition_digest = Some("def:build".to_owned());
        build_n.worker_id = Some(w("b1"));
        d_snap
            .nodes
            .iter_mut()
            .find(|n| n.node_id == "task:T1:review")
            .unwrap()
            .status = NodeStatus::Ready;
    }
    let c_dr = admit_claim(
        &d_snap,
        &drift_profile,
        &obs_a,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            worker_id: w("rev-drift"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: t_a.clone(),
            span_id: "1000000000000200".to_owned(),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut d_snap, &c_dr);
    let rej_drift = evaluate_submit_plan(
        &d_snap,
        &drift_profile,
        &obs_a,
        &SubmitInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            action: SubmitAction::Reject,
            worker_id: w("rev-drift"),
            claim_revision: Some(1),
            expected_execution_digest: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::architectural_drift(),
                summary: "shadow resolver introduced".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: Some("crates/a/src/lib.rs".to_owned()),
                    message: "bypassed canonical owner".to_owned(),
                    remediation: "rearchitect around canonical owner".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: None,
        },
    )
    .unwrap();
    apply_plan_in_memory(&mut d_snap, &rej_drift);

    let findings_art = d_snap
        .artifacts
        .iter()
        .find(|a| a.node_id == "task:T1:review" && a.kind == ArtifactKind::Findings)
        .unwrap();
    let f_json: serde_json::Value = serde_json::from_str(&findings_art.payload_json).unwrap();
    assert_eq!(f_json["kind"], "architectural_drift");
    assert_eq!(f_json["reset_worker_context"], true);
    assert_eq!(f_json["reset_gate_id"], "build");
    assert_eq!(
        d_snap
            .nodes
            .iter()
            .find(|n| n.node_id == "task:T1:rearchitect")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    let reset_build = d_snap
        .nodes
        .iter()
        .find(|n| n.node_id == "task:T1:build")
        .unwrap();
    assert_eq!(reset_build.status, NodeStatus::Pending);
    assert_eq!(reset_build.accepted_tree, None);
    assert_eq!(reset_build.accepted_definition_digest, None);
    assert_eq!(reset_build.worker_id, None);
    assert_eq!(reset_build.session_fingerprint, None);
    assert_eq!(reset_build.active_span_id, None);
    assert_eq!(
        d_snap
            .nodes
            .iter()
            .find(|n| n.node_id == "task:T1:review")
            .unwrap()
            .status,
        NodeStatus::Pending
    );

    // Passing `rearchitect` advances `pass: build` to Ready.
    let c_arch = admit_claim(
        &d_snap,
        &drift_profile,
        &obs_a,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("rearchitect")]),
            worker_id: w("arch-1"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: t_a.clone(),
            span_id: "1000000000000201".to_owned(),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut d_snap, &c_arch);
    let pass_arch = evaluate_submit_plan(
        &d_snap,
        &drift_profile,
        &obs_a,
        &SubmitInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("rearchitect")]),
            action: SubmitAction::Pass,
            worker_id: w("arch-1"),
            claim_revision: Some(1),
            expected_execution_digest: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: Some("rearchitected".to_owned()),
        },
    )
    .unwrap();
    apply_plan_in_memory(&mut d_snap, &pass_arch);
    assert_eq!(
        d_snap
            .nodes
            .iter()
            .find(|n| n.node_id == "task:T1:build")
            .unwrap()
            .status,
        NodeStatus::Ready
    );

    // Happy-path deliver on T2 cancels unused Pending `rearchitect`.
    {
        for gid in ["build", "review"] {
            let n = d_snap
                .nodes
                .iter_mut()
                .find(|n| n.node_id == format!("task:T2:{gid}"))
                .unwrap();
            n.status = NodeStatus::Completed;
            n.accepted_tree = Some(t_a.clone());
            if gid == "build" {
                n.worker_id = Some(w("b2"));
            }
        }
        d_snap
            .nodes
            .iter_mut()
            .find(|n| n.node_id == "task:T2:deliver")
            .unwrap()
            .status = NodeStatus::Ready;
    }
    let c_d2 = admit_claim(
        &d_snap,
        &drift_profile,
        &obs_a,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T2"), vec![g("deliver")]),
            worker_id: w("rev-t2"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T2".to_owned(),
            branch: Some("task/T2".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: t_a.clone(),
            span_id: "1000000000000202".to_owned(),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut d_snap, &c_d2);
    let pass_d2 = evaluate_submit_plan(
        &d_snap,
        &drift_profile,
        &obs_a,
        &SubmitInput {
            node_cursor: NodeCursor::task(t("T2"), vec![g("deliver")]),
            action: SubmitAction::Pass,
            worker_id: w("rev-t2"),
            claim_revision: Some(1),
            expected_execution_digest: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            snapshot_commit: Some(commit('8')),
            summary: Some("delivered".to_owned()),
        },
    )
    .unwrap();
    apply_plan_in_memory(&mut d_snap, &pass_d2);
    assert_eq!(
        d_snap
            .nodes
            .iter()
            .find(|n| n.node_id == "task:T2:rearchitect")
            .unwrap()
            .status,
        NodeStatus::Cancelled
    );

    // ArchitecturalDrift when `fail_drift` sibling (`rearchitect`) was excluded by `when:` falls back to `fail` (`build`).
    d_snap.nodes.retain(|n| n.node_id != "task:T1:rearchitect");
    d_snap.claims.retain(|c| c.node_id != "task:T1:rearchitect");
    d_snap
        .artifacts
        .retain(|a| a.node_id != "task:T1:rearchitect");
    d_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:build")
        .unwrap()
        .status = NodeStatus::Completed;
    d_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:build")
        .unwrap()
        .accepted_tree = Some(t_a.clone());
    d_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:review")
        .unwrap()
        .status = NodeStatus::Ready;
    let c_rev_fallback = admit_claim(
        &d_snap,
        &drift_profile,
        &obs_a,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            worker_id: w("rev-drift-fb"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: t_a,
            span_id: "1000000000000203".to_owned(),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut d_snap, &c_rev_fallback);
    let rej_fallback = evaluate_submit_plan(
        &d_snap,
        &drift_profile,
        &obs_a,
        &SubmitInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            action: SubmitAction::Reject,
            worker_id: w("rev-drift-fb"),
            claim_revision: Some(2),
            expected_execution_digest: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::architectural_drift(),
                summary: "drift without rearchitect sibling".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: Some("crates/a/src/lib.rs".to_owned()),
                    message: "bypassed owner".to_owned(),
                    remediation: "reset and rebuild".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: None,
        },
    )
    .unwrap();
    apply_plan_in_memory(&mut d_snap, &rej_fallback);
    assert_eq!(
        d_snap
            .nodes
            .iter()
            .find(|n| n.node_id == "task:T1:build")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    let fb_art = d_snap
        .artifacts
        .iter()
        .filter(|a| a.node_id == "task:T1:review" && a.kind == ArtifactKind::Findings)
        .max_by_key(|a| a.claim_revision)
        .unwrap();
    let fb_stored: serde_json::Value = serde_json::from_str(&fb_art.payload_json).unwrap();
    assert_eq!(fb_stored["reset_worker_context"], serde_json::json!(true));
    assert_eq!(fb_stored["reset_gate_id"], serde_json::json!("build"));

    // Custom declarative rejection kinds dispatch to custom routes, fail closed on undeclared kind,
    // and RejectionFindings defaults missing kind to "defect" while rejecting blank kinds.
    let parsed_default: RejectionFindings = serde_json::from_value(serde_json::json!({
        "summary": "s",
        "items": [{ "severity": "low", "message": "m", "remediation": "r" }]
    }))
    .unwrap();
    assert_eq!(parsed_default.kind, RejectionKind::defect());
    assert!(
        serde_json::from_value::<RejectionFindings>(serde_json::json!({
            "kind": "   ",
            "summary": "s",
            "items": [{ "severity": "low", "message": "m", "remediation": "r" }]
        }))
        .is_err()
    );

    if let Some(ref mut sw) = drift_profile.gates[0].swarm {
        sw.gates[1].fail = Some(MachineFailRouting::Routes(vec![
            MachineFailRoute {
                kind: RejectionKind::new("architecture").unwrap(),
                to: "rearchitect".to_owned(),
                reset_context: true,
            },
            MachineFailRoute {
                kind: RejectionKind::new("bugfix").unwrap(),
                to: "build".to_owned(),
                reset_context: false,
            },
        ]));
    }
    d_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:build")
        .unwrap()
        .status = NodeStatus::Completed;
    d_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:review")
        .unwrap()
        .status = NodeStatus::Ready;
    let c_undecl = admit_claim(
        &d_snap,
        &drift_profile,
        &obs_a,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            worker_id: w("rev-drift-fb"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: tree('a'),
            span_id: "1000000000000204".to_owned(),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut d_snap, &c_undecl);
    let bad_kind_err = evaluate_submit_plan(
        &d_snap,
        &drift_profile,
        &obs_a,
        &SubmitInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            action: SubmitAction::Reject,
            worker_id: w("rev-drift-fb"),
            claim_revision: Some(3),
            expected_execution_digest: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::new("undeclared_kind").unwrap(),
                summary: "undeclared".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::Low,
                    path: None,
                    message: "m".to_owned(),
                    remediation: "r".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: None,
        },
    )
    .unwrap_err();
    assert_eq!(bad_kind_err.code, ErrorCode::WorkflowSchemaInvalid);

    // Forward route `architecture -> { to: retry, reset_context: true }` beside `bugfix -> build`
    // where `retry` passes forward to `deliver` must reset `retry` (not unrelated `build`) and
    // surface `context_reset_required: true` when `retry` is claimed.
    let mut fwd_profile = RunHarness::canonical_machine_profile(IsolationMode::Worktree);
    fwd_profile.gates.remove(0);
    if let Some(ref mut sw) = fwd_profile.gates[0].swarm {
        sw.gates[1].fail = Some(MachineFailRouting::Routes(vec![
            MachineFailRoute {
                kind: RejectionKind::new("architecture").unwrap(),
                to: "retry".to_owned(),
                reset_context: true,
            },
            MachineFailRoute {
                kind: RejectionKind::new("bugfix").unwrap(),
                to: "build".to_owned(),
                reset_context: false,
            },
        ]));
        sw.gates.push(MachineGateDef {
            agent: Some("architect".to_owned()),
            pass: Some("deliver".to_owned()),
            max_attempts: 3,
            ..MachineGateDef::minimal(g("retry"))
        });
    }
    let mut fwd_snap = build_initial_run_graph(&fwd_profile, &drift_input).unwrap();
    fwd_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:build")
        .unwrap()
        .status = NodeStatus::Completed;
    fwd_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:build")
        .unwrap()
        .accepted_tree = Some(tree('a'));
    fwd_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:review")
        .unwrap()
        .status = NodeStatus::Ready;
    let c_fwd_rev = admit_claim(
        &fwd_snap,
        &fwd_profile,
        &obs_a,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            worker_id: w("rev-fwd"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: tree('a'),
            span_id: "1000000000000205".to_owned(),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut fwd_snap, &c_fwd_rev);
    let rej_fwd = evaluate_submit_plan(
        &fwd_snap,
        &fwd_profile,
        &obs_a,
        &SubmitInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            action: SubmitAction::Reject,
            worker_id: w("rev-fwd"),
            claim_revision: Some(1),
            expected_execution_digest: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::new("architecture").unwrap(),
                summary: "forward recovery".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: None,
                    message: "m".to_owned(),
                    remediation: "r".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: None,
        },
    )
    .unwrap();
    apply_plan_in_memory(&mut fwd_snap, &rej_fwd);

    let fwd_build = fwd_snap
        .nodes
        .iter()
        .find(|n| n.node_id == "task:T1:build")
        .unwrap();
    assert_eq!(fwd_build.status, NodeStatus::Completed);
    assert_eq!(fwd_build.accepted_tree, Some(tree('a')));
    assert_eq!(
        fwd_snap
            .nodes
            .iter()
            .find(|n| n.node_id == "task:T1:retry")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        fwd_snap
            .nodes
            .iter()
            .find(|n| n.node_id == "task:T1:review")
            .unwrap()
            .status,
        NodeStatus::Pending
    );
    let fwd_art = fwd_snap
        .artifacts
        .iter()
        .find(|a| a.node_id == "task:T1:review" && a.kind == ArtifactKind::Findings)
        .unwrap();
    let fwd_val: serde_json::Value = serde_json::from_str(&fwd_art.payload_json).unwrap();
    assert_eq!(fwd_val["reset_worker_context"], serde_json::json!(true));
    assert_eq!(fwd_val["reset_gate_id"], serde_json::json!("retry"));

    // End-to-end RunHarness check: claiming `retry` surfaces `context_reset_required: true`
    // and `session_action: Fresh` while `build` remains `Completed`.
    let tmp_fwd = make_temp_dir("fwd-reset");
    let root_fwd = tmp_fwd.path();
    init_git_repo(root_fwd, "main");
    std::fs::create_dir_all(root_fwd.join(".acdd/workflows")).unwrap();
    std::fs::write(
        root_fwd.join(".acdd/workflows/fwd_reset.yaml"),
        r#"version: 2
inherit: none
agents:
  worker: { mode: subagent, reuse: on_reject }
proofs:
  rev_custom:
    rejection_kinds: [architecture, bugfix]
    schema: { type: object }
gates:
  - id: build
    agent: worker
    proof: none
    save: none
    pass: review
  - id: review
    agent: worker
    proof: rev_custom
    save: none
    fail:
      architecture:
        to: retry
        reset_context: true
      bugfix: build
    pass: done
  - id: retry
    agent: worker
    proof: none
    save: none
    pass: done
  - id: done
    proof: none
    save: none
"#,
    )
    .unwrap();
    let cfg_fwd = base_config(root_fwd);
    let (_, prov_fwd) = build_provider_with_mock(&cfg_fwd.modules);
    let h_fwd = RunHarness::in_memory().unwrap();
    let run_fwd = match h_fwd
        .execute(
            &cfg_fwd,
            &prov_fwd,
            acdd_state::usecases::StateCommand::Start(acdd_state::usecases::dto::StartReq {
                workflow: Some(".acdd/workflows/fwd_reset.yaml".to_owned()),
                goal: Some("fwd-reset".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        acdd_state::usecases::StateCommandOutput::Start(s) => s.run.run_id.to_string(),
        other => panic!("expected Start: {other:?}"),
    };
    let claim_fwd = |node: &str, worker: &str| {
        acdd_state::usecases::StateCommand::Claim(acdd_state::usecases::dto::ClaimReq {
            run: Some(run_fwd.clone()),
            node: Some(node.to_owned()),
            worker_id: w(worker),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: acdd_core::response::Detail::Compact,
        })
    };
    h_fwd
        .execute(&cfg_fwd, &prov_fwd, claim_fwd("build", "wb"))
        .unwrap();
    h_fwd
        .execute(
            &cfg_fwd,
            &prov_fwd,
            acdd_state::usecases::StateCommand::Submit(Box::new(
                acdd_state::usecases::dto::SubmitReq {
                    run: Some(run_fwd.clone()),
                    node: "build".to_owned(),
                    action: SubmitAction::Pass,
                    worker_id: w("wb"),
                    claim_revision: None,
                    test_target: None,
                    rejection_findings: None,
                    custom_evidence: None,
                    verified_invariants: Vec::new(),
                    summary: None,
                    allow_main: false,
                    worktree: None,
                },
            )),
        )
        .unwrap();
    h_fwd
        .execute(&cfg_fwd, &prov_fwd, claim_fwd("review", "wr"))
        .unwrap();
    h_fwd
        .execute(
            &cfg_fwd,
            &prov_fwd,
            acdd_state::usecases::StateCommand::Submit(Box::new(
                acdd_state::usecases::dto::SubmitReq {
                    run: Some(run_fwd.clone()),
                    node: "review".to_owned(),
                    action: SubmitAction::Reject,
                    worker_id: w("wr"),
                    claim_revision: None,
                    test_target: None,
                    rejection_findings: Some(RejectionFindings {
                        kind: RejectionKind::new("architecture").unwrap(),
                        summary: "fwd".to_owned(),
                        blackboard_message_id: None,
                        items: vec![FindingItem {
                            severity: FindingSeverity::High,
                            path: None,
                            message: "m".to_owned(),
                            remediation: "r".to_owned(),
                        }],
                    }),
                    custom_evidence: None,
                    verified_invariants: Vec::new(),
                    summary: None,
                    allow_main: false,
                    worktree: None,
                },
            )),
        )
        .unwrap();
    let retry_claim = match h_fwd
        .execute(&cfg_fwd, &prov_fwd, claim_fwd("retry", "wretry"))
        .unwrap()
    {
        acdd_state::usecases::StateCommandOutput::Claim(c) => c,
        other => panic!("expected Claim: {other:?}"),
    };
    assert!(retry_claim.context_reset_required);
    assert_eq!(
        retry_claim.session_action,
        Some(acdd_state::runner::waves::SessionAction::Fresh)
    );
    let snap_after = h_fwd
        .reader()
        .load_run_graph(&RunId::new(&run_fwd).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        snap_after
            .nodes
            .iter()
            .find(|n| n.node_id == "root:build")
            .unwrap()
            .status,
        NodeStatus::Completed
    );

    // #1008 leaf `when:`-excluded recovery targets: fallback (with/without retry.pass), no-fallback atomicity, and re-entry skip.
    let when_cases = [
        (
            "when_leaf_fallback_final_retry",
            "      architecture:\n        to: retry\n        reset_context: true\n      bugfix: build",
            false,
            true,
        ),
        (
            "when_leaf_fallback_retry_pass_done",
            "      architecture:\n        to: retry\n        reset_context: true\n      bugfix: build",
            true,
            true,
        ),
        (
            "when_leaf_no_fallback",
            "      architecture:\n        to: retry\n        reset_context: true",
            false,
            false,
        ),
        (
            "when_leaf_reentry_skip",
            "      architecture:\n        to: rearchitect\n        reset_context: true\n      bugfix: build",
            false,
            true,
        ),
    ];
    for (label, fail_block, with_retry_pass, has_fallback) in when_cases {
        let wf_rel = format!(".acdd/workflows/{label}.yaml");
        let pre = if label == "when_leaf_reentry_skip" {
            "  - id: pre_build\n    agent: worker\n    when: input.enabled\n    proof: none\n    save: none\n"
        } else {
            ""
        };
        let tail = if label == "when_leaf_reentry_skip" {
            "  - id: rearchitect\n    agent: worker\n    proof: none\n    save: none\n    pass: pre_build\n  - id: done\n    proof: none\n    save: none\n"
        } else if with_retry_pass {
            "  - id: retry\n    agent: worker\n    when: input.enabled\n    proof: none\n    save: none\n    pass: done\n  - id: done\n    proof: none\n    save: none\n"
        } else {
            "  - id: done\n    proof: none\n    save: none\n  - id: retry\n    agent: worker\n    when: input.enabled\n    proof: none\n    save: none\n"
        };
        std::fs::write(
            root_fwd.join(&wf_rel),
            format!(
                r#"version: 2
inherit: none
agents:
  worker: {{ mode: subagent, reuse: on_reject }}
proofs:
  rev_custom:
    rejection_kinds: [architecture, bugfix]
    schema: {{ type: object }}
gates:
{pre}  - id: build
    agent: worker
    proof: none
    save: none
    pass: review
  - id: review
    agent: worker
    proof: rev_custom
    save: none
    fail:
{fail_block}
    pass: done
{tail}"#
            ),
        )
        .unwrap();
        let h_w = RunHarness::in_memory().unwrap();
        let w_run = match h_w
            .execute(
                &cfg_fwd,
                &prov_fwd,
                acdd_state::usecases::StateCommand::Start(acdd_state::usecases::dto::StartReq {
                    workflow: Some(wf_rel),
                    goal: Some(label.to_owned()),
                    in_place: true,
                    inputs: Some(serde_json::json!({ "enabled": false })),
                    ..Default::default()
                }),
            )
            .unwrap()
        {
            acdd_state::usecases::StateCommandOutput::Start(s) => s.run.run_id.to_string(),
            other => panic!("expected Start: {other:?}"),
        };
        let claim_w = |node: &str, worker: &str| {
            acdd_state::usecases::StateCommand::Claim(acdd_state::usecases::dto::ClaimReq {
                run: Some(w_run.clone()),
                node: Some(node.to_owned()),
                worker_id: w(worker),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: acdd_core::response::Detail::Compact,
            })
        };
        let pass_w = |node: &str, worker: &str| {
            acdd_state::usecases::StateCommand::Submit(Box::new(
                acdd_state::usecases::dto::SubmitReq {
                    run: Some(w_run.clone()),
                    node: node.to_owned(),
                    action: SubmitAction::Pass,
                    worker_id: w(worker),
                    claim_revision: None,
                    test_target: None,
                    rejection_findings: None,
                    custom_evidence: None,
                    verified_invariants: Vec::new(),
                    summary: None,
                    allow_main: false,
                    worktree: None,
                },
            ))
        };
        h_w.execute(&cfg_fwd, &prov_fwd, claim_w("build", "wb"))
            .unwrap();
        h_w.execute(&cfg_fwd, &prov_fwd, pass_w("build", "wb"))
            .unwrap();
        h_w.execute(&cfg_fwd, &prov_fwd, claim_w("review", "wr"))
            .unwrap();
        let rej_res = h_w.execute(
            &cfg_fwd,
            &prov_fwd,
            acdd_state::usecases::StateCommand::Submit(Box::new(
                acdd_state::usecases::dto::SubmitReq {
                    run: Some(w_run.clone()),
                    node: "review".to_owned(),
                    action: SubmitAction::Reject,
                    worker_id: w("wr"),
                    claim_revision: None,
                    test_target: None,
                    rejection_findings: Some(RejectionFindings {
                        kind: RejectionKind::new("architecture").unwrap(),
                        summary: label.to_owned(),
                        blackboard_message_id: None,
                        items: vec![FindingItem {
                            severity: FindingSeverity::High,
                            path: None,
                            message: "m".to_owned(),
                            remediation: "r".to_owned(),
                        }],
                    }),
                    custom_evidence: None,
                    verified_invariants: Vec::new(),
                    summary: None,
                    allow_main: false,
                    worktree: None,
                },
            )),
        );
        let w_snap = h_w
            .reader()
            .load_run_graph(&RunId::new(&w_run).unwrap())
            .unwrap()
            .unwrap();
        if !has_fallback {
            let err = rej_res.expect_err("{label}: no available fallback must fail closed");
            assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}");
            let rev_node = w_snap
                .nodes
                .iter()
                .find(|n| n.node_id == "root:review")
                .unwrap();
            assert_eq!(rev_node.status, NodeStatus::InProgress, "{label}");
            assert_eq!(rev_node.attempt, 0, "{label}");
            assert!(
                !w_snap
                    .artifacts
                    .iter()
                    .any(|a| a.kind == ArtifactKind::Findings),
                "{label}"
            );
            continue;
        }
        rej_res.expect("{label}: fallback must succeed");
        let art = w_snap
            .artifacts
            .iter()
            .rfind(|a| a.node_id == "root:review" && a.kind == ArtifactKind::Findings)
            .unwrap();
        let aval: serde_json::Value = serde_json::from_str(&art.payload_json).unwrap();
        assert_eq!(
            aval["reset_worker_context"],
            serde_json::json!(true),
            "{label}"
        );
        assert_eq!(aval["reset_gate_id"], serde_json::json!("build"), "{label}");
        assert_eq!(
            w_snap
                .nodes
                .iter()
                .find(|n| n.node_id == "root:done")
                .unwrap()
                .status,
            NodeStatus::Pending,
            "{label}: done must stay Pending"
        );
        if label == "when_leaf_reentry_skip" {
            h_w.execute(&cfg_fwd, &prov_fwd, claim_w("rearchitect", "warch"))
                .unwrap();
            h_w.execute(&cfg_fwd, &prov_fwd, pass_w("rearchitect", "warch"))
                .unwrap();
        }
        let b_claim = match h_w
            .execute(&cfg_fwd, &prov_fwd, claim_w("build", "wb2"))
            .unwrap()
        {
            acdd_state::usecases::StateCommandOutput::Claim(c) => c,
            other => panic!("expected Claim: {other:?}"),
        };
        assert!(
            b_claim.context_reset_required,
            "{label}: fallback/reentry claim must require context reset"
        );
    }
}
