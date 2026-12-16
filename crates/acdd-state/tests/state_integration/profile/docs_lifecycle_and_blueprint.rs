use super::*;

#[test]
fn embedded_documentation_profile_in_memory_lifecycle_and_routing() {
    let doc_profile = resolve_workflow_ref_with_dirs("documentation", None, None, None).unwrap();
    let tree_a = TreeOid::new("a".repeat(40)).unwrap();
    let obs = ValidatedObservations {
        current_tree: Some(tree_a.clone()),
        container_tree: Some(tree_a.clone()),
        now_utc: "2026-11-22T00:00:00.000Z".to_owned(),
        ..ValidatedObservations::default()
    };
    let make_blueprint_proof = |task_ref: &str| {
        json!({
            "cited_invariants": ["INV-CORE-LEAF"],
            "cited_symbols": ["acdd_core::lint"],
            "global_negative_boundaries": ["zero raw git"],
            "blackboard_decision_id": "#1",
            "tasks": {
                task_ref: {
                    "layer": "docs",
                    "summary": "Consolidate AGENTS.md invariants",
                    "exported_interfaces": ["AGENTS.md"],
                    "negative_boundaries": ["zero raw git"],
                    "incoming_seams": [],
                    "outgoing_seams": []
                }
            }
        })
    };
    let doc_review_ev = pass_review_json(
        &["paths", "claims", "architecture", "administration"],
        "approved",
    );
    let lint_checks = |lint_ok: bool| {
        vec![
            CheckResultRecord {
                domain: "docs".to_owned(),
                check: "links".to_owned(),
                passed: true,
                summary: "links ok".to_owned(),
                diagnostics: Vec::new(),
                execution_digest_salt: None,
            },
            CheckResultRecord {
                domain: "code".to_owned(),
                check: "lint".to_owned(),
                passed: lint_ok,
                summary: if lint_ok {
                    "0 violations"
                } else {
                    "1 doc violation"
                }
                .to_owned(),
                diagnostics: if lint_ok {
                    Vec::new()
                } else {
                    vec!["broken rule".to_owned()]
                },
                execution_digest_salt: Some("gen1".to_owned()),
            },
        ]
    };

    let claim_step = |harness: &RunHarness,
                      rid: &RunId,
                      mprof: &acdd_state::machine::MachineProfileInput,
                      cursor: NodeCursor,
                      worker: &str| {
        let snap = harness.reader().load_run_graph(rid).unwrap().unwrap();
        let dec = admit_claim(
            &snap,
            mprof,
            &obs,
            &ClaimInput {
                node_cursor: cursor,
                worker_id: WorkerId::new(worker).unwrap(),
                session_fingerprint: None,
                worktree: "/repo".to_owned(),
                branch: None,
                baseline_commit: Some(CommitOid::new("1".repeat(40)).unwrap()),
                claim_tree: tree_a.clone(),
                span_id: "0123456789abcdef".to_owned(),
                force: false,
                steal_remote: false,
                previous_local_pid_alive: None,
            },
        )
        .unwrap();
        if let ClaimDecision::Admit { claim, transition } = dec {
            let parent_patches: Vec<_> = transition
                .node_patches
                .iter()
                .filter(|p| p.node_id != claim.node_id)
                .cloned()
                .collect();
            let parent_versions: Vec<_> = parent_patches
                .iter()
                .filter_map(|p| {
                    snap.nodes.iter().find(|n| n.node_id == p.node_id).map(|n| {
                        NodeVersionExpectation {
                            node_id: n.node_id.clone(),
                            expected_version: n.node_version,
                        }
                    })
                })
                .collect();
            harness
                .exec_tx(|tx| {
                    tx.admit_claim(rid, &transition.preconditions, &claim)?;
                    if !parent_patches.is_empty() {
                        tx.apply_transition_plan(
                            rid,
                            &TransitionPlan {
                                preconditions: StoragePreconditions {
                                    expected_run_generation: transition
                                        .preconditions
                                        .expected_run_generation
                                        + 1,
                                    expected_node_versions: parent_versions,
                                    expected_claim_revision: None,
                                    expected_contract_revision: None,
                                    expected_worker_id: None,
                                    required_predecessor_trees: Vec::new(),
                                },
                                bump_run_generation: false,
                                new_run_status: None,
                                new_root_cycle_count: None,
                                completed_at: None,
                                node_patches: parent_patches,
                                dependency_patches: Vec::new(),
                                claim_patches: Vec::new(),
                                new_artifacts: Vec::new(),
                                new_blackboard: Vec::new(),
                                blackboard_patches: Vec::new(),
                                new_subtasks: Vec::new(),
                                significant_transition: true,
                            },
                        )?;
                    }
                    Ok(())
                })
                .unwrap();
            claim.claim_revision
        } else {
            panic!("expected Admit, got {dec:?}");
        }
    };

    let verify_step = |harness: &RunHarness,
                       rid: &RunId,
                       mprof: &acdd_state::machine::MachineProfileInput,
                       cursor: NodeCursor,
                       worker: Option<&str>,
                       rev: u32,
                       lint_ok: bool|
     -> String {
        let snap = harness.reader().load_run_graph(rid).unwrap().unwrap();
        let eval = evaluate_verify(
            &snap,
            mprof,
            &obs,
            &VerifyInput {
                node_cursor: cursor,
                worker_id: worker.map(|w| WorkerId::new(w).unwrap()),
                claim_revision: Some(rev),
                test_target: None,
                command_id: None,
                command_line: None,
                resolved_commands: Vec::new(),
                action_id: None,
                index_generation: None,
                live_files_digest: None,
                log_relpath: "logs/check.log".to_owned(),
                started_at: obs.now_utc.clone(),
                exec_obs: VerifyExecutionObservation {
                    timed_out: false,
                    aborted: false,
                    exit_code: None,
                    stderr_tail: String::new(),
                    check_results: lint_checks(lint_ok),
                    action_outcome: None,
                    candidate_tree_before: tree_a.clone(),
                    candidate_tree_after: Some(tree_a.clone()),
                },
            },
        )
        .unwrap();
        let digest = eval.execution_digest.clone();
        harness
            .exec_tx(|tx| {
                let row = tx.start_trace(&eval.preconditions, &eval.trace_start)?;
                let mut fin = eval.trace_finish.clone();
                fin.trace_row_id = row.trace_row_id.unwrap();
                tx.finish_trace(&fin)?;
                if let Some(ref plan) = eval.failure_transition {
                    tx.apply_transition_plan(rid, plan)?;
                }
                Ok(())
            })
            .unwrap();
        digest
    };

    let submit_step = |harness: &RunHarness,
                       rid: &RunId,
                       mprof: &acdd_state::machine::MachineProfileInput,
                       cursor: NodeCursor,
                       worker: &str,
                       rev: u32,
                       action: SubmitAction,
                       expected_execution_digest: Option<String>,
                       rejection_findings: Option<RejectionFindings>,
                       custom_evidence: Option<serde_json::Value>| {
        let input = SubmitInput {
            node_cursor: cursor,
            action,
            worker_id: WorkerId::new(worker).unwrap(),
            claim_revision: Some(rev),
            expected_execution_digest,
            rejection_findings,
            custom_evidence,
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: None,
        };
        let snap = harness.reader().load_run_graph(rid).unwrap().unwrap();
        let plan = match evaluate_submit(&snap, mprof, &obs, &input).unwrap() {
            SubmitEvaluation::Apply(p) => p,
            SubmitEvaluation::MarkStaleAndReject { error, .. } => {
                panic!("unexpected stale: {error}")
            }
        };
        harness
            .exec_tx(|tx| tx.apply_transition_plan(rid, &plan))
            .unwrap();
    };
    let reject = |kind: RejectionKind, summary: &str, path: &str| RejectionFindings {
        kind,
        summary: summary.to_owned(),
        blackboard_message_id: None,
        items: vec![FindingItem {
            severity: FindingSeverity::High,
            path: Some(path.to_owned()),
            message: summary.to_owned(),
            remediation: "Fix finding".to_owned(),
        }],
    };
    let root_cur = |parts: &[&str]| {
        NodeCursor::root(parts.iter().map(|s| GateId::new(*s).unwrap()).collect()).unwrap()
    };

    // Exercise `--goal` + `--in-place` (`IsolationMode::InPlace`, `save: none`, zero Git commits)
    // and full review / drift / polish routing across all gates in `RunHarness::in_memory()`.
    for mode in [IsolationMode::InPlace, IsolationMode::Worktree] {
        let mut prof = doc_profile.clone();
        if mode == IsolationMode::InPlace {
            prof.git.isolation = IsolationMode::InPlace;
            prof.git.worktrees = WorktreeLifecycle::Manual;
            prof.save = SaveAction::None;
        }
        let mprof = to_machine_profile(&prof, None).unwrap();
        let rid = RunId::new(format!("run-doc-{mode}")).unwrap();
        let rname = RunName::new(format!("doc-{mode}")).unwrap();
        let goal_md = materialize_ephemeral_goal_spec_with_options(
            &rid,
            &rname,
            "Consolidate AGENTS.md invariants",
            &prof.workflow_id,
            &["docs/**".to_owned(), "AGENTS.md".to_owned()],
            &[],
            true,
        )
        .unwrap();
        let parsed = acdd_spec::parse_spec(&goal_md).unwrap();
        assert_eq!(parsed.tasks.len(), 1);
        let t_ref = parsed.tasks[0].task_ref.clone();

        let snap = build_initial_run_graph(
            &mprof,
            &BuildGraphInput {
                run_id: rid.clone(),
                run_name: rname,
                collection: None,
                workspace: "/repo".to_owned(),
                spec_path: None,
                is_ephemeral: true,
                target_base: None,
                target_base_commit: None,
                branch: None,
                worktree: None,
                trace_id: "0123456789abcdef0123456789abcdef".to_owned(),
                created_at: obs.now_utc.clone(),
                spec: MachineSpecInput {
                    tasks: vec![MachineTaskSpec {
                        task_ref: t_ref.clone(),
                        scope: parsed.tasks[0].scope.clone(),
                        extended_scope: Vec::new(),
                        depends_on: Vec::new(),
                        tags: parsed.tasks[0].tags.clone(),
                        invariants: Vec::new(),
                        subtasks: Vec::new(),
                    }],
                    spec_digest: parsed.digest.clone(),
                },
            },
        )
        .unwrap();

        let harness = RunHarness::in_memory().unwrap();
        harness.seed_run(&snap).unwrap();

        // 1. blueprint_synthesis.synthesize -> blueprint_synthesis.review
        let syn_cur = root_cur(&["blueprint_synthesis", "synthesize"]);
        let brev_cur = root_cur(&["blueprint_synthesis", "review"]);
        let c_syn = claim_step(&harness, &rid, &mprof, syn_cur.clone(), "arch-1");
        submit_step(
            &harness,
            &rid,
            &mprof,
            syn_cur,
            "arch-1",
            c_syn,
            SubmitAction::Pass,
            None,
            None,
            Some(make_blueprint_proof(t_ref.as_str())),
        );
        let c_brev = claim_step(&harness, &rid, &mprof, brev_cur.clone(), "rev-1");
        submit_step(
            &harness,
            &rid,
            &mprof,
            brev_cur,
            "rev-1",
            c_brev,
            SubmitAction::Pass,
            None,
            None,
            Some(doc_review_ev.clone()),
        );

        // 2. tasks.build -> review (reject defect) -> build -> review (reject drift) -> rearchitect -> build -> review -> deliver
        let build_cur = NodeCursor::task(t_ref.clone(), vec![GateId::new("build").unwrap()]);
        let rev_cur = NodeCursor::task(t_ref.clone(), vec![GateId::new("review").unwrap()]);
        let del_cur = NodeCursor::task(t_ref.clone(), vec![GateId::new("deliver").unwrap()]);
        let rearch_cur = NodeCursor::task(t_ref.clone(), vec![GateId::new("rearchitect").unwrap()]);

        let c_b1 = claim_step(&harness, &rid, &mprof, build_cur.clone(), "doc-builder");
        let d_b1 = verify_step(
            &harness,
            &rid,
            &mprof,
            build_cur.clone(),
            Some("doc-builder"),
            c_b1,
            true,
        );
        submit_step(
            &harness,
            &rid,
            &mprof,
            build_cur.clone(),
            "doc-builder",
            c_b1,
            SubmitAction::Pass,
            Some(d_b1),
            None,
            None,
        );
        let c_r1 = claim_step(&harness, &rid, &mprof, rev_cur.clone(), "doc-rev");
        submit_step(
            &harness,
            &rid,
            &mprof,
            rev_cur.clone(),
            "doc-rev",
            c_r1,
            SubmitAction::Reject,
            None,
            Some(reject(
                RejectionKind::defect(),
                "Missing anchor",
                "docs/AGENTS.md",
            )),
            None,
        );
        assert_eq!(
            harness
                .reader()
                .load_node(&rid, &format!("task:{t_ref}:build"))
                .unwrap()
                .unwrap()
                .status,
            NodeStatus::Ready
        );

        let c_b2 = claim_step(&harness, &rid, &mprof, build_cur.clone(), "doc-builder");
        let d_b2 = verify_step(
            &harness,
            &rid,
            &mprof,
            build_cur.clone(),
            Some("doc-builder"),
            c_b2,
            true,
        );
        submit_step(
            &harness,
            &rid,
            &mprof,
            build_cur.clone(),
            "doc-builder",
            c_b2,
            SubmitAction::Pass,
            Some(d_b2),
            None,
            None,
        );
        let c_r2 = claim_step(&harness, &rid, &mprof, rev_cur.clone(), "doc-rev");
        submit_step(
            &harness,
            &rid,
            &mprof,
            rev_cur.clone(),
            "doc-rev",
            c_r2,
            SubmitAction::Reject,
            None,
            Some(reject(
                RejectionKind::architectural_drift(),
                "Duplicate INV-*",
                "docs/AGENTS.md",
            )),
            None,
        );
        assert_eq!(
            harness
                .reader()
                .load_node(&rid, &format!("task:{t_ref}:rearchitect"))
                .unwrap()
                .unwrap()
                .status,
            NodeStatus::Ready
        );

        let c_ra = claim_step(&harness, &rid, &mprof, rearch_cur.clone(), "arch-1");
        submit_step(
            &harness,
            &rid,
            &mprof,
            rearch_cur,
            "arch-1",
            c_ra,
            SubmitAction::Pass,
            None,
            None,
            None,
        );
        let c_b3 = claim_step(&harness, &rid, &mprof, build_cur.clone(), "doc-builder");
        let d_b3 = verify_step(
            &harness,
            &rid,
            &mprof,
            build_cur.clone(),
            Some("doc-builder"),
            c_b3,
            true,
        );
        submit_step(
            &harness,
            &rid,
            &mprof,
            build_cur,
            "doc-builder",
            c_b3,
            SubmitAction::Pass,
            Some(d_b3),
            None,
            None,
        );
        let c_r3 = claim_step(&harness, &rid, &mprof, rev_cur.clone(), "doc-rev");
        submit_step(
            &harness,
            &rid,
            &mprof,
            rev_cur,
            "doc-rev",
            c_r3,
            SubmitAction::Pass,
            None,
            None,
            Some(doc_review_ev.clone()),
        );
        let c_del = claim_step(&harness, &rid, &mprof, del_cur.clone(), "doc-rev");
        submit_step(
            &harness,
            &rid,
            &mprof,
            del_cur,
            "doc-rev",
            c_del,
            SubmitAction::Pass,
            None,
            None,
            None,
        );

        // 3. verify_docs failure -> polish -> verify_docs -> integration_review reject -> polish -> verify_docs -> integration_review -> handoff
        let vd_cur = root_cur(&["verify_docs"]);
        let pol_cur = root_cur(&["polish"]);
        let irev_cur = root_cur(&["integration_review"]);
        let handoff_cur = root_cur(&["handoff"]);

        let c_vd1 = claim_step(&harness, &rid, &mprof, vd_cur.clone(), "mech");
        verify_step(
            &harness,
            &rid,
            &mprof,
            vd_cur.clone(),
            Some("mech"),
            c_vd1,
            false,
        );
        assert_eq!(
            harness
                .reader()
                .load_node(&rid, "root:polish")
                .unwrap()
                .unwrap()
                .status,
            NodeStatus::Ready
        );

        let c_pol1 = claim_step(&harness, &rid, &mprof, pol_cur.clone(), "doc-builder");
        let d_pol1 = verify_step(
            &harness,
            &rid,
            &mprof,
            pol_cur.clone(),
            Some("doc-builder"),
            c_pol1,
            true,
        );
        submit_step(
            &harness,
            &rid,
            &mprof,
            pol_cur.clone(),
            "doc-builder",
            c_pol1,
            SubmitAction::Pass,
            Some(d_pol1),
            None,
            None,
        );
        let c_vd2 = claim_step(&harness, &rid, &mprof, vd_cur.clone(), "mech");
        let d_vd2 = verify_step(
            &harness,
            &rid,
            &mprof,
            vd_cur.clone(),
            Some("mech"),
            c_vd2,
            true,
        );
        submit_step(
            &harness,
            &rid,
            &mprof,
            vd_cur.clone(),
            "mech",
            c_vd2,
            SubmitAction::Pass,
            Some(d_vd2),
            None,
            None,
        );

        let c_ir1 = claim_step(&harness, &rid, &mprof, irev_cur.clone(), "int-rev");
        submit_step(
            &harness,
            &rid,
            &mprof,
            irev_cur.clone(),
            "int-rev",
            c_ir1,
            SubmitAction::Reject,
            None,
            Some(reject(
                RejectionKind::defect(),
                "Polish cross-link",
                "README.md",
            )),
            None,
        );
        assert_eq!(
            harness
                .reader()
                .load_node(&rid, "root:polish")
                .unwrap()
                .unwrap()
                .status,
            NodeStatus::Ready
        );

        let c_pol2 = claim_step(&harness, &rid, &mprof, pol_cur.clone(), "doc-builder");
        let d_pol2 = verify_step(
            &harness,
            &rid,
            &mprof,
            pol_cur.clone(),
            Some("doc-builder"),
            c_pol2,
            true,
        );
        submit_step(
            &harness,
            &rid,
            &mprof,
            pol_cur,
            "doc-builder",
            c_pol2,
            SubmitAction::Pass,
            Some(d_pol2),
            None,
            None,
        );
        let c_vd3 = claim_step(&harness, &rid, &mprof, vd_cur.clone(), "mech");
        let d_vd3 = verify_step(
            &harness,
            &rid,
            &mprof,
            vd_cur.clone(),
            Some("mech"),
            c_vd3,
            true,
        );
        submit_step(
            &harness,
            &rid,
            &mprof,
            vd_cur,
            "mech",
            c_vd3,
            SubmitAction::Pass,
            Some(d_vd3),
            None,
            None,
        );
        let c_ir2 = claim_step(&harness, &rid, &mprof, irev_cur.clone(), "int-rev");
        submit_step(
            &harness,
            &rid,
            &mprof,
            irev_cur,
            "int-rev",
            c_ir2,
            SubmitAction::Pass,
            None,
            None,
            Some(doc_review_ev.clone()),
        );
        let c_ho = claim_step(&harness, &rid, &mprof, handoff_cur.clone(), "int-rev");
        submit_step(
            &harness,
            &rid,
            &mprof,
            handoff_cur,
            "int-rev",
            c_ho,
            SubmitAction::Pass,
            None,
            None,
            None,
        );

        let final_snap = harness.reader().load_run_graph(&rid).unwrap().unwrap();
        assert_eq!(final_snap.run.status, RunStatus::Completed);
        assert!(final_snap
            .artifacts
            .iter()
            .any(|a| a.kind == acdd_state::types::ArtifactKind::Receipt));
    }
}

#[test]
fn blueprint_behavior_contract_matrix() {
    let code_p = resolve_workflow_ref_with_dirs("code", None, None, None).unwrap();
    let mprof = to_machine_profile(&code_p, None).unwrap();
    let tree_a = TreeOid::new("a".repeat(40)).unwrap();
    let obs = ValidatedObservations {
        current_tree: Some(tree_a.clone()),
        container_tree: Some(tree_a.clone()),
        now_utc: "2026-12-07T00:00:00.000Z".to_owned(),
        ..ValidatedObservations::default()
    };
    let rid = RunId::new("run-bp-contract").unwrap();
    let initial_snap = build_initial_run_graph(
        &mprof,
        &BuildGraphInput {
            run_id: rid.clone(),
            run_name: RunName::new("AC-BP").unwrap(),
            collection: None,
            workspace: "/repo".to_owned(),
            spec_path: Some("docs/milestones/AC-BP.md".to_owned()),
            is_ephemeral: false,
            target_base: None,
            target_base_commit: None,
            branch: Some("main".to_owned()),
            worktree: Some("/repo".to_owned()),
            trace_id: "0123456789abcdef0123456789abcdef".to_owned(),
            created_at: obs.now_utc.clone(),
            spec: MachineSpecInput {
                tasks: vec![MachineTaskSpec {
                    task_ref: acdd_core::contracts::ids::TaskRef::new("T1").unwrap(),
                    tags: vec!["default".to_owned()],
                    scope: vec!["src/lib.rs".to_owned()],
                    extended_scope: Vec::new(),
                    invariants: Vec::new(),
                    depends_on: Vec::new(),
                    subtasks: Vec::new(),
                }],
                spec_digest: "deadbeef".to_owned(),
            },
        },
    )
    .unwrap();
    let harness = RunHarness::in_memory().unwrap();
    harness.seed_run(&initial_snap).unwrap();

    let claim_node = |cursor: NodeCursor, worker: &str, span_id: &str| {
        let snap = harness.reader().load_run_graph(&rid).unwrap().unwrap();
        let ClaimDecision::Admit { claim, transition } = admit_claim(
            &snap,
            &mprof,
            &obs,
            &ClaimInput {
                node_cursor: cursor,
                worker_id: WorkerId::new(worker).unwrap(),
                session_fingerprint: None,
                worktree: "/repo".to_owned(),
                branch: Some("main".to_owned()),
                baseline_commit: Some(CommitOid::new("1".repeat(40)).unwrap()),
                claim_tree: tree_a.clone(),
                span_id: span_id.to_owned(),
                force: false,
                steal_remote: false,
                previous_local_pid_alive: None,
            },
        )
        .unwrap() else {
            panic!("expected claim admit");
        };
        let parent_patches: Vec<_> = transition
            .node_patches
            .iter()
            .filter(|p| p.node_id != claim.node_id)
            .cloned()
            .collect();
        let parent_versions: Vec<_> = parent_patches
            .iter()
            .filter_map(|p| {
                snap.nodes
                    .iter()
                    .find(|n| n.node_id == p.node_id)
                    .map(|n| NodeVersionExpectation {
                        node_id: n.node_id.clone(),
                        expected_version: n.node_version,
                    })
            })
            .collect();
        harness
            .exec_tx(|tx| {
                tx.admit_claim(&rid, &transition.preconditions, &claim)?;
                if !parent_patches.is_empty() {
                    tx.apply_transition_plan(
                        &rid,
                        &TransitionPlan {
                            preconditions: StoragePreconditions {
                                expected_run_generation: transition
                                    .preconditions
                                    .expected_run_generation
                                    + 1,
                                expected_node_versions: parent_versions,
                                expected_claim_revision: None,
                                expected_contract_revision: None,
                                expected_worker_id: None,
                                required_predecessor_trees: Vec::new(),
                            },
                            bump_run_generation: false,
                            new_run_status: None,
                            new_root_cycle_count: None,
                            completed_at: None,
                            node_patches: parent_patches,
                            dependency_patches: Vec::new(),
                            claim_patches: Vec::new(),
                            new_artifacts: Vec::new(),
                            new_blackboard: Vec::new(),
                            blackboard_patches: Vec::new(),
                            new_subtasks: Vec::new(),
                            significant_transition: true,
                        },
                    )?;
                }
                Ok(())
            })
            .unwrap();
        claim.claim_revision
    };

    let syn_cur = NodeCursor::root(vec![
        GateId::new("blueprint_synthesis").unwrap(),
        GateId::new("synthesize").unwrap(),
    ])
    .unwrap();
    let syn_rev = claim_node(syn_cur.clone(), "arch-1", "1000000000000001");
    let syn_snap = harness.reader().load_run_graph(&rid).unwrap().unwrap();

    let make_blueprint = |overrides: Vec<(&str, serde_json::Value)>, remove: &[&str]| {
        let mut slice = serde_json::Map::from_iter([
            ("layer".to_owned(), json!("state")),
            ("summary".to_owned(), json!("Enforce schema")),
            ("exported_interfaces".to_owned(), json!(["code.yaml"])),
            ("negative_boundaries".to_owned(), json!(["no shims"])),
            (
                "consumers".to_owned(),
                json!(["code.yaml — enforce required fields"]),
            ),
            (
                "edge_cases".to_owned(),
                json!(["missing consumers -> WorkflowSchemaInvalid"]),
            ),
            ("reference_patterns".to_owned(), json!(["proofs.blueprint"])),
            ("incoming_seams".to_owned(), json!([])),
            ("outgoing_seams".to_owned(), json!([])),
        ]);
        for key in remove {
            slice.remove(*key);
        }
        for (k, v) in overrides {
            slice.insert(k.to_owned(), v);
        }
        json!({
            "cited_invariants": ["INV-BLUEPRINT-BEHAVIOR-CONTRACT"],
            "cited_symbols": ["code.yaml"],
            "global_negative_boundaries": ["no shims"],
            "blackboard_decision_id": "1",
            "tasks": { "T1": serde_json::Value::Object(slice) }
        })
    };

    type InvalidBlueprintCase<'a> = (
        &'a str,
        Vec<(&'a str, serde_json::Value)>,
        &'a [&'a str],
        &'a [&'a str],
    );
    let invalid_blueprint_cases: Vec<InvalidBlueprintCase<'_>> = vec![
        ("missing_consumers", vec![], &["consumers"], &["consumers"]),
        (
            "missing_edge_cases",
            vec![],
            &["edge_cases"],
            &["edge_cases"],
        ),
        (
            "missing_reference_patterns",
            vec![],
            &["reference_patterns"],
            &["reference_patterns"],
        ),
        (
            "empty_consumers",
            vec![("consumers", json!([]))],
            &[],
            &["consumers", "at least 1 items"],
        ),
        (
            "empty_edge_cases",
            vec![("edge_cases", json!([]))],
            &[],
            &["edge_cases", "at least 1 items"],
        ),
        (
            "empty_reference_patterns",
            vec![("reference_patterns", json!([]))],
            &[],
            &["reference_patterns", "at least 1 items"],
        ),
        (
            "blank_item_consumers",
            vec![("consumers", json!([""]))],
            &[],
            &["consumers[0]", "at least 1 characters"],
        ),
        (
            "blank_item_edge_cases",
            vec![("edge_cases", json!([""]))],
            &[],
            &["edge_cases[0]", "at least 1 characters"],
        ),
        (
            "blank_item_reference_patterns",
            vec![("reference_patterns", json!([""]))],
            &[],
            &["reference_patterns[0]", "at least 1 characters"],
        ),
    ];

    for (label, overrides, remove, expected_fragments) in invalid_blueprint_cases {
        let proof = make_blueprint(overrides, remove);
        let err = evaluate_submit(
            &syn_snap,
            &mprof,
            &obs,
            &SubmitInput {
                node_cursor: syn_cur.clone(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new("arch-1").unwrap(),
                claim_revision: Some(syn_rev),
                expected_execution_digest: None,
                rejection_findings: None,
                custom_evidence: Some(proof),
                verified_invariants: Vec::new(),
                snapshot_commit: None,
                summary: Some("invalid bp".to_owned()),
            },
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}: {err}");
        for frag in expected_fragments {
            assert!(
                err.message.contains(frag),
                "{label}: expected '{frag}' in '{}'",
                err.message
            );
        }
    }

    let valid_bp = make_blueprint(vec![], &[]);
    let SubmitEvaluation::Apply(syn_pass) = evaluate_submit(
        &syn_snap,
        &mprof,
        &obs,
        &SubmitInput {
            node_cursor: syn_cur,
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("arch-1").unwrap(),
            claim_revision: Some(syn_rev),
            expected_execution_digest: None,
            rejection_findings: None,
            custom_evidence: Some(valid_bp),
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: Some("valid bp".to_owned()),
        },
    )
    .unwrap() else {
        panic!("expected blueprint_synthesis.synthesize pass");
    };
    harness
        .exec_tx(|tx| tx.apply_transition_plan(&rid, &syn_pass))
        .unwrap();

    let brev_cur = NodeCursor::root(vec![
        GateId::new("blueprint_synthesis").unwrap(),
        GateId::new("review").unwrap(),
    ])
    .unwrap();
    let brev_rev = claim_node(brev_cur.clone(), "rev-1", "1000000000000002");
    let brev_snap = harness.reader().load_run_graph(&rid).unwrap().unwrap();

    let base_contours = || {
        json!({
            "claims": { "applicable": true, "evidence": "ACs mapped" },
            "architecture": { "applicable": true, "evidence": "owners verified" },
            "project_isolation": { "applicable": true, "evidence": "scopes disjoint" },
            "administration": { "applicable": true, "evidence": "budgets realistic" }
        })
    };
    let review_cases: Vec<(&str, serde_json::Value, Option<&str>)> = vec![
        (
            "missing_spec_audit",
            json!({
                "decision": "pass",
                "summary": "looks good",
                "contours": base_contours()
            }),
            Some("spec_audit"),
        ),
        (
            "missing_spec_audit_verdict",
            json!({
                "decision": "pass",
                "summary": "looks good",
                "contours": base_contours(),
                "spec_audit": {}
            }),
            Some("spec_audit.verdict"),
        ),
        (
            "invalid_spec_audit_verdict",
            json!({
                "decision": "pass",
                "summary": "looks good",
                "contours": base_contours(),
                "spec_audit": { "verdict": "fail" }
            }),
            Some("spec_audit.verdict"),
        ),
        (
            "missing_contour_administration",
            json!({
                "decision": "pass",
                "summary": "looks good",
                "contours": {
                    "claims": { "applicable": true, "evidence": "ok" },
                    "architecture": { "applicable": true, "evidence": "ok" },
                    "project_isolation": { "applicable": true, "evidence": "ok" }
                },
                "spec_audit": { "verdict": "pass" }
            }),
            Some("administration"),
        ),
        (
            "valid_complete_blueprint_review",
            json!({
                "decision": "pass",
                "summary": "blueprint and spec audited",
                "contours": base_contours(),
                "spec_audit": { "verdict": "pass", "notes": "observable ACs only" }
            }),
            None,
        ),
    ];

    for (label, evidence, expected_err_frag) in review_cases {
        let res = evaluate_submit(
            &brev_snap,
            &mprof,
            &obs,
            &SubmitInput {
                node_cursor: brev_cur.clone(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new("rev-1").unwrap(),
                claim_revision: Some(brev_rev),
                expected_execution_digest: None,
                rejection_findings: None,
                custom_evidence: Some(evidence),
                verified_invariants: Vec::new(),
                snapshot_commit: None,
                summary: None,
            },
        );
        match expected_err_frag {
            Some(frag) => {
                let err = res.unwrap_err();
                assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}: {err}");
                assert!(
                    err.message.contains(frag),
                    "{label}: expected '{frag}' in '{}'",
                    err.message
                );
            }
            None => assert!(
                matches!(res, Ok(SubmitEvaluation::Apply(_))),
                "{label}: {res:?}"
            ),
        }
    }
}
