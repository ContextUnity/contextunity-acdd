use super::*;

fn ac016_claim_and_submit(
    snap: &mut RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    gates: Vec<&str>,
    worker: &str,
    action: SubmitAction,
    findings: Option<RejectionFindings>,
) {
    let cursor =
        acdd_core::contracts::ids::NodeCursor::task(t("t1"), gates.into_iter().map(g).collect());
    let node_id = cursor.to_node_id().unwrap();
    let claim_in = ClaimInput {
        node_cursor: cursor.clone(),
        worker_id: w(worker),
        session_fingerprint: None,
        worktree: "/repo/.worktrees/t1".to_owned(),
        branch: Some("task/t1".to_owned()),
        baseline_commit: Some(commit('1')),
        claim_tree: obs.current_tree.clone().unwrap(),
        span_id: "0123456789abcdef".parse().unwrap(),
        force: false,
        steal_remote: false,
        previous_local_pid_alive: None,
    };
    if find_node(snap, &node_id).status != NodeStatus::InProgress {
        claim_and_apply(snap, profile, obs, &claim_in);
    }
    let rev = find_node(snap, &node_id).claim_revision;
    let sub_in = SubmitInput {
        node_cursor: cursor,
        action,
        worker_id: w(worker),
        claim_revision: Some(rev),
        expected_execution_digest: None,
        rejection_findings: findings,
        custom_evidence: None,
        verified_invariants: Vec::new(),
        snapshot_commit: None,
        summary: None,
    };
    let SubmitEvaluation::Apply(plan) = evaluate_submit(snap, profile, obs, &sub_in).unwrap()
    else {
        panic!("expected Apply for {node_id}");
    };
    apply_plan_in_memory(snap, &plan);
}

fn ac016_reject_findings(kind: &str, summary: &str) -> RejectionFindings {
    RejectionFindings {
        kind: RejectionKind::new(kind).unwrap(),
        summary: summary.to_owned(),
        blackboard_message_id: None,
        items: vec![FindingItem {
            message: summary.to_owned(),
            remediation: "fix it".to_owned(),
            path: None,
            severity: FindingSeverity::High,
        }],
    }
}

fn ac016_graph(profile: &MachineProfileInput) -> RunGraphSnapshot {
    build_initial_run_graph(
        profile,
        &BuildGraphInput {
            run_id: "ac016-run-1".parse().unwrap(),
            run_name: "ac016-run-1".parse().unwrap(),
            collection: None,
            workspace: "/repo".to_owned(),
            spec_path: Some("docs/milestones/AC-016.md".to_owned()),
            is_ephemeral: false,
            target_base: Some("main".to_owned()),
            target_base_commit: Some(commit('1')),
            branch: Some("ac016-run-1".to_owned()),
            worktree: Some("/repo/.worktrees/ac016".to_owned()),
            trace_id: "0123456789abcdef0123456789abcdef".parse().unwrap(),
            created_at: "2026-12-27T00:00:00.000Z".to_owned(),
            spec: MachineSpecInput {
                tasks: vec![make_task(
                    "t1",
                    &["default"],
                    &["src/"],
                    &[],
                    &"ac016-run-1".parse().unwrap(),
                )],
                spec_digest: "0".repeat(64),
            },
        },
    )
    .unwrap()
}

fn ac016_sel(s: &str) -> acdd_core::contracts::ids::GateSelector {
    s.parse().unwrap()
}

fn ac016_base_profile() -> MachineProfileInput {
    let mut profile = RunHarness::canonical_machine_profile(IsolationMode::Worktree);
    profile.gates.remove(0);
    profile.max_review_cycles = 5;
    profile
}

#[test]
fn ac016_on_exhausted_routing_counter_reset_and_any_of_need() {
    use acdd_state::workflow::schema::NeedRequirement;

    let sel = ac016_sel;
    let mut profile = ac016_base_profile();
    let sw = profile.gates[0].swarm.as_mut().unwrap();
    let build = MachineGateDef {
        pass: Some("review".to_owned()),
        ..MachineGateDef::minimal(g("build"))
    };
    let review = MachineGateDef {
        max_attempts: 3,
        on_exhausted: Some("rearchitect".to_owned()),
        fail: Some(MachineFailRouting::Scalar("build".to_owned())),
        pass: Some("deliver".to_owned()),
        ..MachineGateDef::minimal(g("review"))
    };
    let rearchitect = MachineGateDef {
        max_attempts: 2,
        pass: Some("build".to_owned()),
        ..MachineGateDef::minimal(g("rearchitect"))
    };
    let deliver = MachineGateDef {
        need: vec![NeedRequirement::AnyOf {
            any_of: vec![sel("review"), sel("rearchitect")],
        }],
        ..MachineGateDef::minimal(g("deliver"))
    };
    sw.gates = vec![build, review, rearchitect, deliver];

    let mut snap = ac016_graph(&profile);
    let obs1 = obs_with_tree(tree('1'));
    for round in 1..=2 {
        ac016_claim_and_submit(
            &mut snap,
            &profile,
            &obs1,
            vec!["build"],
            "wb",
            SubmitAction::Pass,
            None,
        );
        ac016_claim_and_submit(
            &mut snap,
            &profile,
            &obs1,
            vec!["review"],
            "wr",
            SubmitAction::Reject,
            Some(ac016_reject_findings("defect", &format!("r{round}"))),
        );
        assert_eq!(find_node(&snap, "task:t1:build").status, NodeStatus::Ready);
    }
    // 3rd rejection exhausts review.max_attempts=3 (< max_review_cycles=5) -> routes to rearchitect & resets counters.
    ac016_claim_and_submit(
        &mut snap,
        &profile,
        &obs1,
        vec!["build"],
        "wb",
        SubmitAction::Pass,
        None,
    );
    ac016_claim_and_submit(
        &mut snap,
        &profile,
        &obs1,
        vec!["review"],
        "wr",
        SubmitAction::Reject,
        Some(ac016_reject_findings("defect", "r3")),
    );
    assert_eq!(
        find_node(&snap, "task:t1:rearchitect").status,
        NodeStatus::Ready
    );
    let rev_node = find_node(&snap, "task:t1:review");
    assert_eq!(rev_node.attempt, 0);
    assert_eq!(rev_node.cycle_count, 0);

    // After rearchitect -> build, rejection #4 routes to build (not falsely escalated on stale cycle_count).
    ac016_claim_and_submit(
        &mut snap,
        &profile,
        &obs1,
        vec!["rearchitect"],
        "wa",
        SubmitAction::Pass,
        None,
    );
    ac016_claim_and_submit(
        &mut snap,
        &profile,
        &obs1,
        vec!["build"],
        "wb",
        SubmitAction::Pass,
        None,
    );
    ac016_claim_and_submit(
        &mut snap,
        &profile,
        &obs1,
        vec!["review"],
        "wr",
        SubmitAction::Reject,
        Some(ac016_reject_findings("defect", "r4")),
    );
    assert_eq!(find_node(&snap, "task:t1:build").status, NodeStatus::Ready);
    assert_eq!(find_node(&snap, "task:t1:review").attempt, 1);

    // Rejection #5 hits limits.max_review_cycles=5 -> Escalated.
    ac016_claim_and_submit(
        &mut snap,
        &profile,
        &obs1,
        vec!["build"],
        "wb",
        SubmitAction::Pass,
        None,
    );
    ac016_claim_and_submit(
        &mut snap,
        &profile,
        &obs1,
        vec!["review"],
        "wr",
        SubmitAction::Reject,
        Some(ac016_reject_findings("defect", "r5")),
    );
    assert_eq!(
        find_node(&snap, "task:t1:review").status,
        NodeStatus::Escalated
    );

    // Cancelled claim on recovery target does NOT count against its max_attempts.
    let mut c_snap = ac016_graph(&profile);
    c_snap.claims.push(acdd_state::types::GateClaimRecord {
        claim_id: None,
        run_id: c_snap.run.run_id.clone(),
        node_id: "task:t1:rearchitect".parse().unwrap(),
        claim_revision: 1,
        worker_id: w("wc"),
        session_fingerprint: None,
        worktree: "/repo/.worktrees/t1".to_owned(),
        span_id: "0123456789abcdef".parse().unwrap(),
        claim_tree: tree('1'),
        outcome: acdd_state::types::ClaimOutcome::Cancelled,
        claimed_at: "2026-12-27T00:00:00.000Z".to_owned(),
        ended_at: Some("2026-12-27T00:00:01.000Z".to_owned()),
    });
    for round in 1..=3 {
        ac016_claim_and_submit(
            &mut c_snap,
            &profile,
            &obs1,
            vec!["build"],
            "wb",
            SubmitAction::Pass,
            None,
        );
        ac016_claim_and_submit(
            &mut c_snap,
            &profile,
            &obs1,
            vec!["review"],
            "wr",
            SubmitAction::Reject,
            Some(ac016_reject_findings("defect", &format!("c{round}"))),
        );
    }
    assert_eq!(
        find_node(&c_snap, "task:t1:rearchitect").status,
        NodeStatus::Ready
    );

    // Finding 1: ScopeMode::Lazy worktree task `build` honors allow_protected_paths and narrowed static task.scope.
    for (label, gate_allow, task_scope, expect_ok) in [
        ("unexempted_blocked", vec![], vec!["src/"], false),
        ("wildcard_blocked", vec![], vec!["**"], false),
        ("allow_protected_ok", vec!["Cargo.toml"], vec!["src/"], true),
        ("static_narrowed_ok", vec![], vec!["Cargo.toml"], true),
    ] {
        let mut p = RunHarness::canonical_machine_profile(IsolationMode::Worktree);
        p.gates.remove(0);
        p.protected_paths = vec!["Cargo.toml".to_owned()];
        p.gates[0].swarm.as_mut().unwrap().gates = vec![MachineGateDef {
            allow_protected_paths: gate_allow.into_iter().map(str::to_owned).collect(),
            ..MachineGateDef::minimal(g("build"))
        }];
        let mut s = ac016_graph(&p);
        find_node_mut(&mut s, "task:t1").scope =
            task_scope.into_iter().map(str::to_owned).collect();
        let mut o = obs_with_tree(tree('1'));
        o.changed_paths = vec!["Cargo.toml".to_owned()];
        claim_and_apply(
            &mut s,
            &p,
            &o,
            &task_claim_input("t1", "build", "wb", "0123456789abcdef"),
        );
        let res = evaluate_submit(
            &s,
            &p,
            &o,
            &task_submit_input(
                "t1",
                "build",
                SubmitAction::Pass,
                "wb",
                Some(find_node(&s, "task:t1:build").claim_revision),
            ),
        );
        assert_eq!(res.is_ok(), expect_ok, "lazy scope case '{label}': {res:?}");
    }

    // Finding 4: parallel on_exhausted writes reset_worker_context=true and reset_gate_id in saved Findings.
    let mut pp = RunHarness::canonical_machine_profile(IsolationMode::Worktree);
    pp.gates.remove(0);
    pp.max_review_cycles = 5;
    pp.gates[0].swarm.as_mut().unwrap().gates = vec![
        MachineGateDef {
            pass: Some("review".to_owned()),
            ..MachineGateDef::minimal(g("build"))
        },
        MachineGateDef {
            mode: acdd_core::GateMode::Parallel,
            max_attempts: 1,
            on_exhausted: Some("rearchitect".to_owned()),
            children: vec![MachineGateDef {
                fail: Some(MachineFailRouting::Scalar("build".to_owned())),
                ..MachineGateDef::minimal(g("impl_review"))
            }],
            ..MachineGateDef::minimal(g("review"))
        },
        MachineGateDef {
            pass: Some("build".to_owned()),
            ..MachineGateDef::minimal(g("rearchitect"))
        },
    ];
    let mut ps = ac016_graph(&pp);
    ac016_claim_and_submit(
        &mut ps,
        &pp,
        &obs1,
        vec!["build"],
        "wb",
        SubmitAction::Pass,
        None,
    );
    ac016_claim_and_submit(
        &mut ps,
        &pp,
        &obs1,
        vec!["review", "impl_review"],
        "wi",
        SubmitAction::Reject,
        Some(ac016_reject_findings("defect", "exhaust parallel")),
    );
    let p_art = ps
        .artifacts
        .iter()
        .rfind(|a| a.node_id.as_str() == "task:t1:review" && a.kind == ArtifactKind::Findings)
        .expect("consolidated findings");
    let p_val: serde_json::Value = serde_json::from_str(&p_art.payload_json).unwrap();
    assert_eq!(
        find_node(&ps, "task:t1:rearchitect").status,
        NodeStatus::Ready
    );
    assert_eq!(p_val["reset_worker_context"], serde_json::json!(true));
    assert_eq!(p_val["reset_gate_id"], serde_json::json!("build"));

    // Finding 6: mechanical command gate exhaustion routes to on_exhausted and resets attempt/cycle_count.
    let mut mp = RunHarness::canonical_machine_profile(IsolationMode::Worktree);
    mp.gates.remove(0);
    mp.max_review_cycles = 5;
    mp.gates[0].swarm.as_mut().unwrap().gates = vec![
        MachineGateDef {
            proof: MachineProofKind::Command,
            command: Some("build_check".to_owned()),
            max_attempts: 1,
            fail: Some(MachineFailRouting::Scalar("fix".to_owned())),
            on_exhausted: Some("rearchitect".to_owned()),
            ..MachineGateDef::minimal(g("build"))
        },
        MachineGateDef::minimal(g("fix")),
        MachineGateDef::minimal(g("rearchitect")),
    ];
    let mut ms = ac016_graph(&mp);
    let m_cursor = acdd_core::contracts::ids::NodeCursor::task(t("t1"), vec![g("build")]);
    claim_and_apply(
        &mut ms,
        &mp,
        &obs1,
        &ClaimInput {
            node_cursor: m_cursor.clone(),
            worker_id: w("wb"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/t1".to_owned(),
            branch: Some("task/t1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: tree('1'),
            span_id: "0123456789abcdef".parse().unwrap(),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    );
    let v_eval = acdd_state::machine::evaluate_verify(
        &ms,
        &mp,
        &obs1,
        &acdd_state::machine::VerifyInput {
            node_cursor: m_cursor,
            claim_revision: Some(find_node(&ms, "task:t1:build").claim_revision),
            worker_id: Some(w("wb")),
            command_id: None,
            command_line: None,
            resolved_commands: Vec::new(),
            action_id: None,
            test_target: None,
            index_generation: None,
            live_files_digest: None,
            log_relpath: String::new(),
            started_at: "2026-12-27T00:00:00.000Z".to_owned(),
            exec_obs: acdd_state::machine::VerifyExecutionObservation {
                timed_out: false,
                aborted: false,
                exit_code: Some(1),
                stderr_tail: String::new(),
                check_results: Vec::new(),
                action_outcome: None,
                candidate_tree_before: tree('1'),
                candidate_tree_after: Some(tree('1')),
            },
        },
    )
    .unwrap();
    let fplan = v_eval.failure_transition.expect("mechanical failure plan");
    apply_plan_in_memory(&mut ms, &fplan);
    assert_eq!(
        find_node(&ms, "task:t1:rearchitect").status,
        NodeStatus::Ready
    );
    assert_eq!(find_node(&ms, "task:t1:build").attempt, 0);
    assert_eq!(find_node(&ms, "task:t1:build").cycle_count, 0);

    // ExhaustionMode::MechanicalFailure matrix (max_review_cycles=3, 2 prior review rejections,
    // command gate max_attempts=3, fail: fix):
    // attempt 1-2 route to fix (no Escalated); attempt 3 escalates without on_exhausted,
    // routes to on_exhausted when cycles.count < limit, refuses on_exhausted when cycles.count >= limit.
    let run_mech_attempt = |s: &mut RunGraphSnapshot, p: &MachineProfileInput| {
        let cur = acdd_core::contracts::ids::NodeCursor::task(t("t1"), vec![g("build")]);
        if find_node(s, "task:t1:build").status != NodeStatus::InProgress {
            claim_and_apply(
                s,
                p,
                &obs1,
                &ClaimInput {
                    node_cursor: cur.clone(),
                    worker_id: w("wb"),
                    session_fingerprint: None,
                    worktree: "/repo/.worktrees/t1".to_owned(),
                    branch: Some("task/t1".to_owned()),
                    baseline_commit: Some(commit('1')),
                    claim_tree: tree('1'),
                    span_id: "0123456789abcdef".parse().unwrap(),
                    force: false,
                    steal_remote: false,
                    previous_local_pid_alive: None,
                },
            );
        }
        let ve = acdd_state::machine::evaluate_verify(
            s,
            p,
            &obs1,
            &acdd_state::machine::VerifyInput {
                node_cursor: cur,
                claim_revision: Some(find_node(s, "task:t1:build").claim_revision),
                worker_id: Some(w("wb")),
                command_id: None,
                command_line: None,
                resolved_commands: Vec::new(),
                action_id: None,
                test_target: None,
                index_generation: None,
                live_files_digest: None,
                log_relpath: String::new(),
                started_at: "2026-12-27T00:00:00.000Z".to_owned(),
                exec_obs: acdd_state::machine::VerifyExecutionObservation {
                    timed_out: false,
                    aborted: false,
                    exit_code: Some(1),
                    stderr_tail: String::new(),
                    check_results: Vec::new(),
                    action_outcome: None,
                    candidate_tree_before: tree('1'),
                    candidate_tree_after: Some(tree('1')),
                },
            },
        )
        .unwrap();
        let fp = ve.failure_transition.expect("mechanical failure plan");
        apply_plan_in_memory(s, &fp);
    };
    for (prior_rejects, on_ex, expected_final_status, expected_final_target) in [
        (2, None, NodeStatus::Escalated, "task:t1:build"),
        (
            2,
            Some("rearchitect"),
            NodeStatus::Ready,
            "task:t1:rearchitect",
        ),
        (
            3,
            Some("rearchitect"),
            NodeStatus::Escalated,
            "task:t1:build",
        ),
    ] {
        let mut p = RunHarness::canonical_machine_profile(IsolationMode::Worktree);
        p.gates.remove(0);
        p.max_review_cycles = 3;
        p.gates[0].swarm.as_mut().unwrap().gates = vec![
            MachineGateDef {
                proof: MachineProofKind::Command,
                command: Some("build_check".to_owned()),
                max_attempts: 3,
                fail: Some(MachineFailRouting::Scalar("fix".to_owned())),
                on_exhausted: on_ex.map(str::to_owned),
                ..MachineGateDef::minimal(g("build"))
            },
            MachineGateDef {
                pass: Some("build".to_owned()),
                ..MachineGateDef::minimal(g("fix"))
            },
            MachineGateDef::minimal(g("rearchitect")),
            MachineGateDef::minimal(g("review")),
        ];
        let mut s = ac016_graph(&p);
        for i in 0..prior_rejects {
            s.artifacts.push(acdd_state::types::GateArtifactRecord {
                run_id: s.run.run_id.clone(),
                node_id: "task:t1:review".parse().unwrap(),
                claim_revision: i + 1,
                kind: ArtifactKind::Findings,
                snapshot_commit: None,
                payload_json: serde_json::json!({
                    "kind": "defect",
                    "summary": format!("r{i}"),
                    "items": []
                })
                .to_string(),
                created_at: format!("2026-12-27T00:00:0{i}.000Z"),
            });
        }
        for _ in 0..2 {
            run_mech_attempt(&mut s, &p);
            assert_eq!(find_node(&s, "task:t1:fix").status, NodeStatus::Ready);
            assert_ne!(find_node(&s, "task:t1:build").status, NodeStatus::Escalated);
            ac016_claim_and_submit(
                &mut s,
                &p,
                &obs1,
                vec!["fix"],
                "wf",
                SubmitAction::Pass,
                None,
            );
        }
        run_mech_attempt(&mut s, &p);
        assert_eq!(
            find_node(&s, expected_final_target).status,
            expected_final_status,
            "prior_rejects={prior_rejects}, on_ex={on_ex:?}"
        );
    }
}

#[test]
fn ac016_forward_remediation_bypasses_review_cycle_escalation() {
    use acdd_state::workflow::schema::NeedRequirement;

    let mut qf_profile = ac016_base_profile();
    qf_profile.max_review_cycles = 2;
    qf_profile.gates[0].swarm.as_mut().unwrap().gates = vec![
        MachineGateDef {
            pass: Some("review".to_owned()),
            ..MachineGateDef::minimal(g("build"))
        },
        MachineGateDef {
            max_attempts: 3,
            on_exhausted: Some("rearchitect".to_owned()),
            fail: Some(MachineFailRouting::Routes(vec![
                acdd_state::machine::inputs::MachineFailRoute {
                    kind: acdd_state::types::RejectionKind::new("defect").unwrap(),
                    to: "build".to_owned(),
                    reset_context: false,
                },
                acdd_state::machine::inputs::MachineFailRoute {
                    kind: acdd_state::types::RejectionKind::new("minor_defect").unwrap(),
                    to: "quick_fix".to_owned(),
                    reset_context: false,
                },
            ])),
            pass: Some("deliver".to_owned()),
            ..MachineGateDef::minimal(g("review"))
        },
        MachineGateDef {
            pass: Some("deliver".to_owned()),
            ..MachineGateDef::minimal(g("quick_fix"))
        },
        MachineGateDef {
            need: vec![NeedRequirement::AnyOf {
                any_of: vec![ac016_sel("review"), ac016_sel("quick_fix")],
            }],
            ..MachineGateDef::minimal(g("deliver"))
        },
        MachineGateDef {
            pass: Some("build".to_owned()),
            ..MachineGateDef::minimal(g("rearchitect"))
        },
    ];
    let obs1 = obs_with_tree(tree('1'));
    let mut qf_snap = ac016_graph(&qf_profile);
    ac016_claim_and_submit(
        &mut qf_snap,
        &qf_profile,
        &obs1,
        vec!["build"],
        "wb",
        SubmitAction::Pass,
        None,
    );
    ac016_claim_and_submit(
        &mut qf_snap,
        &qf_profile,
        &obs1,
        vec!["review"],
        "wr",
        SubmitAction::Reject,
        Some(ac016_reject_findings("defect", "qf1")),
    );
    assert_eq!(
        find_node(&qf_snap, "task:t1:build").status,
        NodeStatus::Ready
    );
    ac016_claim_and_submit(
        &mut qf_snap,
        &qf_profile,
        &obs1,
        vec!["build"],
        "wb",
        SubmitAction::Pass,
        None,
    );
    // Rejection #2 hits max_review_cycles=2, but `minor_defect -> quick_fix -> deliver` exits the
    // review loop instead of opening another cycle, so it activates `quick_fix` without escalating.
    ac016_claim_and_submit(
        &mut qf_snap,
        &qf_profile,
        &obs1,
        vec!["review"],
        "wr",
        SubmitAction::Reject,
        Some(ac016_reject_findings("minor_defect", "qf2")),
    );
    assert_eq!(
        find_node(&qf_snap, "task:t1:quick_fix").status,
        NodeStatus::Ready
    );
    assert_eq!(
        find_node(&qf_snap, "task:t1:review").status,
        NodeStatus::Pending
    );
    ac016_claim_and_submit(
        &mut qf_snap,
        &qf_profile,
        &obs1,
        vec!["quick_fix"],
        "wqf",
        SubmitAction::Pass,
        None,
    );
    assert_eq!(
        find_node(&qf_snap, "task:t1:deliver").status,
        NodeStatus::Ready
    );
}
