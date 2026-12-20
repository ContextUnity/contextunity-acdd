use super::*;

/// T1.build claimed by `builder-1` (span `...01`).
fn claimed_build() -> (MachineProfileInput, RunGraphSnapshot, ValidatedObservations) {
    let (profile, mut snap) =
        RunHarness::build_machine_sample_graph(IsolationMode::Worktree, false);
    let obs_a = obs_with_tree(tree('a'));
    claim_and_apply(
        &mut snap,
        &profile,
        &obs_a,
        &task_claim_input("T1", "build", "builder-1", "1000000000000001"),
    );
    (profile, snap, obs_a)
}

/// Verifies T1.build with a passing command and submits `pass`.
fn verify_and_pass_build(
    profile: &MachineProfileInput,
    snap: &mut RunGraphSnapshot,
    obs_a: &ValidatedObservations,
) {
    let t_a = tree('a');
    let v1 = evaluate_verify(
        snap,
        profile,
        obs_a,
        &VerifyInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
            worker_id: Some(w("builder-1")),
            claim_revision: Some(1),
            test_target: None,
            command_id: Some(acdd_core::contracts::ids::CommandId::new("build_check").unwrap()),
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
                candidate_tree_after: Some(t_a),
            },
        },
    )
    .unwrap();
    record_verify_in_memory(snap, &v1);
    let p1 = evaluate_submit_plan(
        snap,
        profile,
        obs_a,
        &SubmitInput {
            expected_execution_digest: Some(v1.execution_digest),
            ..task_submit_input("T1", "build", SubmitAction::Pass, "builder-1", Some(1))
        },
    )
    .unwrap();
    apply_plan_in_memory(snap, &p1);
}

fn review_evidence() -> serde_json::Value {
    pass_review_json(&["paths", "claims"], "ok")
}

/// Passed build, review first claimed by `builder-1`, then force-taken over by `rev-2`.
fn review_taken_over_by_rev2() -> (MachineProfileInput, RunGraphSnapshot, ValidatedObservations) {
    let (profile, mut snap, obs_a) = claimed_build();
    verify_and_pass_build(&profile, &mut snap, &obs_a);
    claim_and_apply(
        &mut snap,
        &profile,
        &obs_a,
        &task_claim_input("T1", "review", "builder-1", "1000000000000002"),
    );
    claim_and_apply(
        &mut snap,
        &profile,
        &obs_a,
        &ClaimInput {
            force: true,
            steal_remote: true,
            ..task_claim_input("T1", "review", "rev-2", "1000000000000003")
        },
    );
    (profile, snap, obs_a)
}

fn rev2_review_pass(claim_revision: Option<u32>) -> SubmitInput {
    SubmitInput {
        custom_evidence: Some(review_evidence()),
        ..task_submit_input("T1", "review", SubmitAction::Pass, "rev-2", claim_revision)
    }
}

fn assert_build_marked_stale(eval: SubmitEvaluation) {
    match eval {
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
}

/// Review reject loop: three `rev-2` rejections end with `task:T1:review` Escalated.
fn escalate_review(
    profile: &MachineProfileInput,
    snap: &mut RunGraphSnapshot,
    obs_a: &ValidatedObservations,
) {
    for attempt in 1..=3 {
        claim_and_apply(
            snap,
            profile,
            obs_a,
            &task_claim_input(
                "T1",
                "review",
                "rev-2",
                &format!("100000000000010{attempt}"),
            ),
        );
        let rej = evaluate_submit_plan(
            snap,
            profile,
            obs_a,
            &SubmitInput {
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
                ..task_submit_input("T1", "review", SubmitAction::Reject, "rev-2", None)
            },
        )
        .unwrap();
        apply_plan_in_memory(snap, &rej);
        if attempt < 3 {
            // Re-claim & re-pass build for next cycle
            let build = find_node_mut(snap, "task:T1:build");
            build.status = NodeStatus::Completed;
            build.accepted_tree = Some(tree('a'));
            find_node_mut(snap, "task:T1:review").status = NodeStatus::Ready;
        }
    }
}

#[test]
fn submit_requires_trace_and_independent_reviewer() {
    let (profile, mut snap, obs_a) = claimed_build();

    // Missing trace fails with TASK_PROOF_UNOBSERVED.
    assert_eq!(
        evaluate_submit_plan(
            &snap,
            &profile,
            &obs_a,
            &task_submit_input("T1", "build", SubmitAction::Pass, "builder-1", Some(1)),
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskProofUnobserved
    );
    verify_and_pass_build(&profile, &mut snap, &obs_a);

    // Self-review on `review` triggers TASK_REVIEW_NOT_INDEPENDENT.
    claim_and_apply(
        &mut snap,
        &profile,
        &obs_a,
        &task_claim_input("T1", "review", "builder-1", "1000000000000002"),
    );
    let self_review = SubmitInput {
        custom_evidence: Some(review_evidence()),
        ..task_submit_input("T1", "review", SubmitAction::Pass, "builder-1", Some(1))
    };
    assert_eq!(
        evaluate_submit_plan(&snap, &profile, &obs_a, &self_review)
            .unwrap_err()
            .code,
        ErrorCode::TaskReviewNotIndependent
    );
}

#[test]
fn immutable_and_need_drift_mark_predecessor_stale_and_reject() {
    let (profile, mut snap, _) = review_taken_over_by_rev2();
    let t_a = tree('a');
    let t_b = tree('b');
    let obs_b = obs_with_tree(t_b.clone());

    // 2. When both `immutable: true` and `need:` drift simultaneously, `evaluate_submit` emits
    // `MarkStaleAndReject` BEFORE failing on `immutable` so drifted `need:` predecessors don't stay Completed.
    assert_build_marked_stale(
        evaluate_submit(&snap, &profile, &obs_b, &rev2_review_pass(Some(2))).unwrap(),
    );

    // When `need:` matches `t_b` while `claim_tree` is still `t_a`, `immutable: true` still rejects directly.
    find_node_mut(&mut snap, "task:T1:build").accepted_tree = Some(t_b.clone());
    assert_eq!(
        evaluate_submit_plan(&snap, &profile, &obs_b, &rev2_review_pass(Some(2)))
            .unwrap_err()
            .code,
        ErrorCode::TaskCandidateMismatch
    );
    find_node_mut(&mut snap, "task:T1:build").accepted_tree = Some(t_a);

    // 3. `need:` drift when claim_tree == current_tree == t_b while predecessor `build` had `accepted_tree == t_a`:
    // produces `MarkStaleAndReject { stale_node_ids: ["task:T1:build"], ... }`.
    find_node_mut(&mut snap, "task:T1:review").claim_tree = Some(t_b);
    assert_build_marked_stale(
        evaluate_submit(&snap, &profile, &obs_b, &rev2_review_pass(Some(2))).unwrap(),
    );
}

#[test]
fn review_rejected_three_times_escalates() {
    let (profile, mut snap, obs_a) = review_taken_over_by_rev2();
    escalate_review(&profile, &mut snap, &obs_a);
    assert_eq!(
        find_node(&snap, "task:T1:review").status,
        NodeStatus::Escalated
    );
}

#[test]
fn reopened_review_pass_then_deliver_requires_evidence_and_unblocks_dependents() {
    let (profile, mut snap, obs_a) = review_taken_over_by_rev2();
    escalate_review(&profile, &mut snap, &obs_a);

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
    claim_and_apply(
        &mut snap,
        &profile,
        &obs_a,
        &task_claim_input("T1", "review", "rev-2", "1000000000000099"),
    );
    let p_r = evaluate_submit_plan(&snap, &profile, &obs_a, &rev2_review_pass(None)).unwrap();
    apply_plan_in_memory(&mut snap, &p_r);

    claim_and_apply(
        &mut snap,
        &profile,
        &obs_a,
        &task_claim_input("T1", "deliver", "rev-2", "1000000000000100"),
    );
    let deliver = SubmitInput {
        verified_invariants: vec!["INV-1".to_owned()],
        snapshot_commit: Some(commit('9')),
        summary: Some("delivered".to_owned()),
        ..task_submit_input("T1", "deliver", SubmitAction::Pass, "rev-2", Some(1))
    };

    // Subtask without evidence blocks deliver!
    snap.subtasks[0].evidence = Some("   ".to_owned());
    assert_eq!(
        evaluate_submit_plan(&snap, &profile, &obs_a, &deliver)
            .unwrap_err()
            .code,
        ErrorCode::GateVerificationFailed
    );

    // Restore evidence and deliver -> marks task T1 Completed, satisfied = true, unblocks T2!
    snap.subtasks[0].evidence = Some("verified".to_owned());
    let p_d = evaluate_submit_plan(&snap, &profile, &obs_a, &deliver).unwrap();
    apply_plan_in_memory(&mut snap, &p_d);

    assert_eq!(find_node(&snap, "task:T1").status, NodeStatus::Completed);
    assert!(
        snap.dependencies
            .iter()
            .find(|d| d.task_ref == t("T2"))
            .unwrap()
            .satisfied
    );
    assert_eq!(find_node(&snap, "task:T2").status, NodeStatus::Ready);
    assert_eq!(find_node(&snap, "task:T2:build").status, NodeStatus::Ready);
    assert!(snap
        .artifacts
        .iter()
        .any(|a| a.node_id.as_str() == "task:T1:deliver" && a.kind == ArtifactKind::Receipt));

    // Verify blackboard cleanup helper (notes/draft -> Resolved, deferred -> CarriedOver).
    let bb_item = |id: i64, node: &str, topic: BlackboardTopic, payload: &str| BlackboardRecord {
        id: Some(id),
        run_id: snap.run.run_id.clone(),
        node_id: Some(acdd_core::contracts::ids::NodeId::new(node).unwrap()),
        recipient_node_id: None,
        subtask_ref: None,
        gate: None,
        author: "b".to_owned(),
        topic,
        status: BlackboardStatus::Open,
        payload: payload.to_owned(),
        created_at: "t".to_owned(),
        mentions: Vec::new(),
        thread_id: None,
        seq: id,
    };
    let bb_items = vec![
        bb_item(1, "task:T1:build", BlackboardTopic::Notes, "note"),
        bb_item(2, "task:T1", BlackboardTopic::Deferred, "defer"),
    ];
    let bb_patches = plan_container_blackboard_cleanup(&snap, "task:T1", &bb_items);
    assert_eq!(bb_patches.len(), 2);
    assert_eq!(bb_patches[0].status, BlackboardStatus::Resolved);
    assert_eq!(bb_patches[1].status, BlackboardStatus::CarriedOver);
}
