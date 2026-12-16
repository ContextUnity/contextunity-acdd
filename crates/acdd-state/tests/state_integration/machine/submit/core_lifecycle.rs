use super::*;

#[test]
fn submit_independence_immutable_need_drift_reject_escalation_and_receipt_closure() {
    let (profile, mut snap) =
        RunHarness::build_machine_sample_graph(IsolationMode::Worktree, false);
    let t_a = tree('a');
    let t_b = tree('b');
    let obs_a = obs_with_tree(t_a.clone());

    // Claim & verify T1.build by builder-1
    let c1 = admit_claim(
        &snap,
        &profile,
        &obs_a,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
            worker_id: w("builder-1"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: t_a.clone(),
            span_id: "1000000000000001".to_owned(),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut snap, &c1);

    // Missing trace fails with TASK_PROOF_UNOBSERVED.
    assert_eq!(
        evaluate_submit_plan(
            &snap,
            &profile,
            &obs_a,
            &SubmitInput {
                node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
                action: SubmitAction::Pass,
                worker_id: w("builder-1"),
                claim_revision: Some(1),
                expected_execution_digest: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                snapshot_commit: None,
                summary: None,
            },
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskProofUnobserved
    );

    let v1 = evaluate_verify(
        &snap,
        &profile,
        &obs_a,
        &VerifyInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
            worker_id: Some(w("builder-1")),
            claim_revision: Some(1),
            test_target: None,
            command_id: Some("build_check".to_owned()),
            command_line: Some("cargo test".to_owned()),
            resolved_commands: vec!["cargo test".to_owned()],
            action_id: None,
            index_generation: None,
            live_files_digest: None,
            log_relpath: "logs/b1.log".to_owned(),
            started_at: "2026-11-17T09:59:00.000Z".to_owned(),
            exec_obs: VerifyExecutionObservation {
                timed_out: false,
                aborted: false,
                exit_code: Some(0),
                stderr_tail: String::new(),
                check_results: Vec::new(),
                action_outcome: None,
                candidate_tree_before: t_a.clone(),
                candidate_tree_after: Some(t_a.clone()),
            },
        },
    )
    .unwrap();
    record_verify_in_memory(&mut snap, &v1);

    let p1 = evaluate_submit_plan(
        &snap,
        &profile,
        &obs_a,
        &SubmitInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
            action: SubmitAction::Pass,
            worker_id: w("builder-1"),
            claim_revision: Some(1),
            expected_execution_digest: Some(v1.execution_digest),
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: None,
        },
    )
    .unwrap();
    apply_plan_in_memory(&mut snap, &p1);

    // 1. Self-review on `review` triggers TASK_REVIEW_NOT_INDEPENDENT.
    let c_r_bad = admit_claim(
        &snap,
        &profile,
        &obs_a,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            worker_id: w("builder-1"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: t_a.clone(),
            span_id: "1000000000000002".to_owned(),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut snap, &c_r_bad);
    let rev_ev = pass_review_json(&["paths", "claims"], "ok");
    assert_eq!(
        evaluate_submit_plan(
            &snap,
            &profile,
            &obs_a,
            &SubmitInput {
                node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
                action: SubmitAction::Pass,
                worker_id: w("builder-1"),
                claim_revision: Some(1),
                expected_execution_digest: None,
                rejection_findings: None,
                custom_evidence: Some(rev_ev.clone()),
                verified_invariants: Vec::new(),
                snapshot_commit: None,
                summary: None,
            },
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskReviewNotIndependent
    );

    // Takeover by independent reviewer
    let c_r_ok = admit_claim(
        &snap,
        &profile,
        &obs_a,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            worker_id: w("rev-2"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: t_a.clone(),
            span_id: "1000000000000003".to_owned(),
            force: true,
            steal_remote: true,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut snap, &c_r_ok);

    // 2. When both `immutable: true` and `need:` drift simultaneously, `evaluate_submit` emits
    // `MarkStaleAndReject` BEFORE failing on `immutable` so drifted `need:` predecessors don't stay Completed.
    let obs_b = obs_with_tree(t_b.clone());
    let both_drift = evaluate_submit(
        &snap,
        &profile,
        &obs_b,
        &SubmitInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            action: SubmitAction::Pass,
            worker_id: w("rev-2"),
            claim_revision: Some(2),
            expected_execution_digest: None,
            rejection_findings: None,
            custom_evidence: Some(rev_ev.clone()),
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: None,
        },
    )
    .unwrap();
    match both_drift {
        SubmitEvaluation::MarkStaleAndReject {
            stale_node_ids,
            error,
            ..
        } => {
            assert_eq!(stale_node_ids, vec!["task:T1:build".to_owned()]);
            assert_eq!(error.code, ErrorCode::TaskCandidateMismatch);
        }
        other => {
            panic!("expected MarkStaleAndReject when both need: and immutable drift, got {other:?}")
        }
    }

    // When `need:` matches `t_b` while `claim_tree` is still `t_a`, `immutable: true` still rejects directly.
    snap.nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:build")
        .unwrap()
        .accepted_tree = Some(t_b.clone());
    assert_eq!(
        evaluate_submit_plan(
            &snap,
            &profile,
            &obs_b,
            &SubmitInput {
                node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
                action: SubmitAction::Pass,
                worker_id: w("rev-2"),
                claim_revision: Some(2),
                expected_execution_digest: None,
                rejection_findings: None,
                custom_evidence: Some(rev_ev.clone()),
                verified_invariants: Vec::new(),
                snapshot_commit: None,
                summary: None,
            },
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskCandidateMismatch
    );
    snap.nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:build")
        .unwrap()
        .accepted_tree = Some(t_a.clone());

    // 3. `need:` drift when claim_tree == current_tree == t_b while predecessor `build` had `accepted_tree == t_a`:
    // produces `MarkStaleAndReject { stale_node_ids: ["task:T1:build"], ... }`.
    snap.nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:review")
        .unwrap()
        .claim_tree = Some(t_b.clone());
    let need_drift = evaluate_submit(
        &snap,
        &profile,
        &obs_b,
        &SubmitInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            action: SubmitAction::Pass,
            worker_id: w("rev-2"),
            claim_revision: Some(2),
            expected_execution_digest: None,
            rejection_findings: None,
            custom_evidence: Some(rev_ev.clone()),
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: None,
        },
    )
    .unwrap();
    match need_drift {
        SubmitEvaluation::MarkStaleAndReject {
            stale_node_ids,
            error,
            ..
        } => {
            assert_eq!(stale_node_ids, vec!["task:T1:build".to_owned()]);
            assert_eq!(error.code, ErrorCode::TaskCandidateMismatch);
        }
        other => panic!("expected MarkStaleAndReject, got {other:?}"),
    }

    // Restore claim_tree to t_a before 3x reject -> Escalated!
    snap.nodes
        .iter_mut()
        .find(|n| n.node_id == "task:T1:review")
        .unwrap()
        .claim_tree = Some(t_a.clone());

    // Review reject 3 times -> Escalated
    for attempt in 1..=3 {
        let c_r = admit_claim(
            &snap,
            &profile,
            &obs_a,
            &ClaimInput {
                node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
                worker_id: w("rev-2"),
                session_fingerprint: None,
                worktree: "/repo/.worktrees/T1".to_owned(),
                branch: Some("task/T1".to_owned()),
                baseline_commit: Some(commit('1')),
                claim_tree: t_a.clone(),
                span_id: format!("100000000000010{attempt}"),
                force: false,
                steal_remote: false,
                previous_local_pid_alive: None,
            },
        )
        .unwrap();
        apply_claim_in_memory(&mut snap, &c_r);
        let rej = evaluate_submit_plan(
            &snap,
            &profile,
            &obs_a,
            &SubmitInput {
                node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
                action: SubmitAction::Reject,
                worker_id: w("rev-2"),
                claim_revision: None,
                expected_execution_digest: None,
                rejection_findings: Some(RejectionFindings {
                    kind: RejectionKind::defect(),
                    summary: "needs fix".to_owned(),
                    blackboard_message_id: Some(7),
                    items: vec![FindingItem {
                        severity: FindingSeverity::High,
                        path: Some("crates/a/src/lib.rs".to_owned()),
                        message: "missing guard".to_owned(),
                        remediation: "add guard".to_owned(),
                    }],
                }),
                custom_evidence: None,
                verified_invariants: Vec::new(),
                snapshot_commit: None,
                summary: None,
            },
        )
        .unwrap();
        apply_plan_in_memory(&mut snap, &rej);
        if attempt < 3 {
            // Re-claim & re-pass build for next cycle
            snap.nodes
                .iter_mut()
                .find(|n| n.node_id == "task:T1:build")
                .unwrap()
                .status = NodeStatus::Completed;
            snap.nodes
                .iter_mut()
                .find(|n| n.node_id == "task:T1:build")
                .unwrap()
                .accepted_tree = Some(t_a.clone());
            snap.nodes
                .iter_mut()
                .find(|n| n.node_id == "task:T1:review")
                .unwrap()
                .status = NodeStatus::Ready;
        }
    }
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id == "task:T1:review")
            .unwrap()
            .status,
        NodeStatus::Escalated
    );

    // Reopen review, pass review, then deliver (testing subtask missing evidence failure first!).
    let TransitionOutcome::Plan(reopen_rev) = evaluate_transition(
        &snap,
        &profile,
        &obs_a,
        &TransitionInput::Reopen(ReopenInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            cascade: false,
            reason: None,
        }),
    )
    .unwrap() else {
        panic!("expected transition plan");
    };
    apply_plan_in_memory(&mut snap, &reopen_rev);
    let c_r = admit_claim(
        &snap,
        &profile,
        &obs_a,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            worker_id: w("rev-2"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: t_a.clone(),
            span_id: "1000000000000099".to_owned(),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut snap, &c_r);
    let p_r = evaluate_submit_plan(
        &snap,
        &profile,
        &obs_a,
        &SubmitInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("review")]),
            action: SubmitAction::Pass,
            worker_id: w("rev-2"),
            claim_revision: None,
            expected_execution_digest: None,
            rejection_findings: None,
            custom_evidence: Some(rev_ev),
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: None,
        },
    )
    .unwrap();
    apply_plan_in_memory(&mut snap, &p_r);

    // Claim deliver
    let c_d = admit_claim(
        &snap,
        &profile,
        &obs_a,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("deliver")]),
            worker_id: w("rev-2"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: t_a,
            span_id: "1000000000000100".to_owned(),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut snap, &c_d);

    // Subtask without evidence blocks deliver!
    snap.subtasks[0].evidence = Some("   ".to_owned());
    assert_eq!(
        evaluate_submit_plan(
            &snap,
            &profile,
            &obs_a,
            &SubmitInput {
                node_cursor: NodeCursor::task(t("T1"), vec![g("deliver")]),
                action: SubmitAction::Pass,
                worker_id: w("rev-2"),
                claim_revision: Some(1),
                expected_execution_digest: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: vec!["INV-1".to_owned()],
                snapshot_commit: Some(commit('9')),
                summary: Some("delivered".to_owned()),
            },
        )
        .unwrap_err()
        .code,
        ErrorCode::GateVerificationFailed
    );

    // Restore evidence and deliver -> marks task T1 Completed, satisfied = true, unblocks T2!
    snap.subtasks[0].evidence = Some("verified".to_owned());
    let p_d = evaluate_submit_plan(
        &snap,
        &profile,
        &obs_a,
        &SubmitInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("deliver")]),
            action: SubmitAction::Pass,
            worker_id: w("rev-2"),
            claim_revision: Some(1),
            expected_execution_digest: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: vec!["INV-1".to_owned()],
            snapshot_commit: Some(commit('9')),
            summary: Some("delivered".to_owned()),
        },
    )
    .unwrap();
    apply_plan_in_memory(&mut snap, &p_d);

    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id == "task:T1")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    assert!(
        snap.dependencies
            .iter()
            .find(|d| d.task_ref == t("T2"))
            .unwrap()
            .satisfied
    );
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id == "task:T2")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id == "task:T2:build")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert!(snap
        .artifacts
        .iter()
        .any(|a| a.node_id == "task:T1:deliver" && a.kind == ArtifactKind::Receipt));

    // Verify blackboard cleanup helper (notes/draft -> Resolved, deferred -> CarriedOver).
    let bb_items = vec![
        BlackboardRecord {
            id: Some(1),
            run_id: snap.run.run_id.clone(),
            node_id: Some("task:T1:build".to_owned()),
            recipient_node_id: None,
            subtask_ref: None,
            gate: None,
            author: "b".to_owned(),
            topic: BlackboardTopic::Notes,
            status: BlackboardStatus::Open,
            payload: "note".to_owned(),
            created_at: "t".to_owned(),
            mentions: Vec::new(),
            thread_id: None,
            seq: 1,
        },
        BlackboardRecord {
            id: Some(2),
            run_id: snap.run.run_id.clone(),
            node_id: Some("task:T1".to_owned()),
            recipient_node_id: None,
            subtask_ref: None,
            gate: None,
            author: "b".to_owned(),
            topic: BlackboardTopic::Deferred,
            status: BlackboardStatus::Open,
            payload: "defer".to_owned(),
            created_at: "t".to_owned(),
            mentions: Vec::new(),
            thread_id: None,
            seq: 2,
        },
    ];
    let bb_patches = plan_container_blackboard_cleanup(&snap, "task:T1", &bb_items);
    assert_eq!(bb_patches.len(), 2);
    assert_eq!(bb_patches[0].status, BlackboardStatus::Resolved);
    assert_eq!(bb_patches[1].status, BlackboardStatus::CarriedOver);
}
