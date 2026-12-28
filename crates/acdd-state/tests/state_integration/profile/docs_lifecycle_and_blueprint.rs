use acdd_core::contracts::ids::TaskRef;
use acdd_state::machine::MachineProfileInput;

use super::*;

fn blueprint_proof(task_ref: &str) -> serde_json::Value {
    json!({
        "cited_invariants": ["INV-CORE-LEAF"],
        "cited_symbols": ["acdd_lint"],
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
}

fn lint_checks(lint_ok: bool) -> Vec<CheckResultRecord> {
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
            domain: "lint".to_owned(),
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
}

fn reject(kind: RejectionKind, summary: &str, path: &str) -> RejectionFindings {
    RejectionFindings {
        kind,
        summary: summary.to_owned(),
        blackboard_message_id: None,
        items: vec![FindingItem {
            severity: FindingSeverity::High,
            path: Some(path.to_owned()),
            message: summary.to_owned(),
            remediation: "Fix finding".to_owned(),
        }],
    }
}

fn root_cur(parts: &[&str]) -> NodeCursor {
    NodeCursor::root(parts.iter().map(|s| GateId::new(*s).unwrap()).collect()).unwrap()
}

/// Submit action plus the optional digest, rejection findings, and evidence it carries.
struct Outcome {
    action: SubmitAction,
    digest: Option<String>,
    findings: Option<RejectionFindings>,
    evidence: Option<serde_json::Value>,
}

impl Outcome {
    fn pass() -> Self {
        Self {
            action: SubmitAction::Pass,
            digest: None,
            findings: None,
            evidence: None,
        }
    }
}

/// In-memory documentation-profile run driven through the pure machine one gate at a time.
struct DocFlow {
    harness: RunHarness,
    rid: RunId,
    mprof: MachineProfileInput,
    obs: ValidatedObservations,
    tree_a: TreeOid,
    t_ref: TaskRef,
    review_evidence: serde_json::Value,
}

impl DocFlow {
    /// Exercise `--goal` (+ `--in-place`: `IsolationMode::InPlace`, `save: none`, zero Git commits).
    fn new(mode: IsolationMode) -> Self {
        let mut prof = resolve_workflow_ref_with_dirs("documentation", None, None, None).unwrap();
        if mode == IsolationMode::InPlace {
            prof.git.isolation = IsolationMode::InPlace;
            prof.git.worktrees = WorktreeLifecycle::Manual;
            prof.save = SaveAction::None;
        }
        let tree_a = TreeOid::new("a".repeat(40)).unwrap();
        let obs = ValidatedObservations {
            current_tree: Some(tree_a.clone()),
            container_tree: Some(tree_a.clone()),
            now_utc: "2026-11-22T00:00:00.000Z".to_owned(),
            ..ValidatedObservations::default()
        };
        let mprof = to_machine_profile(&prof, None).unwrap();
        let rid = RunId::new(format!("run-doc-{mode}")).unwrap();
        let rname = RunName::new(format!("doc-{mode}")).unwrap();
        let goal_md = materialize_ephemeral_goal_spec_with_options(
            &rid,
            &rname,
            "Consolidate AGENTS.md invariants",
            prof.workflow_id.as_str(),
            &["docs/**".to_owned(), "AGENTS.md".to_owned()],
            &[],
            true,
        )
        .unwrap();
        let parsed = acdd_core::spec::parse_spec(&goal_md).unwrap();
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
                trace_id: "0123456789abcdef0123456789abcdef"
                    .parse()
                    .expect("valid trace id"),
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
        Self {
            harness,
            rid,
            mprof,
            obs,
            tree_a,
            t_ref,
            review_evidence: pass_review_json(
                &["paths", "claims", "architecture", "administration"],
                "approved",
            ),
        }
    }

    fn task_cur(&self, gate: &str) -> NodeCursor {
        NodeCursor::task(self.t_ref.clone(), vec![GateId::new(gate).unwrap()])
    }

    fn assert_ready(&self, node_id: &str) {
        assert_eq!(
            self.harness
                .reader()
                .load_node(&self.rid, node_id)
                .unwrap()
                .unwrap()
                .status,
            NodeStatus::Ready
        );
    }

    fn claim(&self, cursor: NodeCursor, worker: &str) -> u32 {
        let snap = self
            .harness
            .reader()
            .load_run_graph(&self.rid)
            .unwrap()
            .unwrap();
        let dec = admit_claim(
            &snap,
            &self.mprof,
            &self.obs,
            &ClaimInput {
                node_cursor: cursor,
                worker_id: WorkerId::new(worker).unwrap(),
                session_fingerprint: None,
                worktree: "/repo".to_owned(),
                branch: None,
                baseline_commit: Some(CommitOid::new("1".repeat(40)).unwrap()),
                claim_tree: self.tree_a.clone(),
                span_id: "0123456789abcdef".parse().expect("valid span id"),
                force: false,
                steal_remote: false,
                previous_local_pid_alive: None,
            },
        )
        .unwrap();
        let ClaimDecision::Admit { claim, transition } = dec else {
            panic!("expected Admit, got {dec:?}");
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
        self.harness
            .exec_tx(|tx| {
                tx.admit_claim(&self.rid, &transition.preconditions, &claim)?;
                if !parent_patches.is_empty() {
                    tx.apply_transition_plan(
                        &self.rid,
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
    }

    fn verify(&self, cursor: NodeCursor, worker: &str, rev: u32, lint_ok: bool) -> String {
        let snap = self
            .harness
            .reader()
            .load_run_graph(&self.rid)
            .unwrap()
            .unwrap();
        let eval = evaluate_verify(
            &snap,
            &self.mprof,
            &self.obs,
            &VerifyInput {
                node_cursor: cursor,
                worker_id: Some(WorkerId::new(worker).unwrap()),
                claim_revision: Some(rev),
                test_target: None,
                command_id: None,
                command_line: None,
                resolved_commands: Vec::new(),
                action_id: None,
                index_generation: None,
                live_files_digest: None,
                log_relpath: "logs/check.log".to_owned(),
                started_at: self.obs.now_utc.clone(),
                exec_obs: VerifyExecutionObservation {
                    timed_out: false,
                    aborted: false,
                    exit_code: None,
                    stderr_tail: String::new(),
                    check_results: lint_checks(lint_ok),
                    action_outcome: None,
                    candidate_tree_before: self.tree_a.clone(),
                    candidate_tree_after: Some(self.tree_a.clone()),
                },
            },
        )
        .unwrap();
        let digest = eval.execution_digest.clone();
        self.harness
            .exec_tx(|tx| {
                let row = tx.start_trace(&eval.preconditions, &eval.trace_start)?;
                let mut fin = eval.trace_finish.clone();
                fin.trace_row_id = row.trace_row_id.unwrap();
                tx.finish_trace(&fin)?;
                if let Some(ref plan) = eval.failure_transition {
                    tx.apply_transition_plan(&self.rid, plan)?;
                }
                Ok(())
            })
            .unwrap();
        digest
    }

    fn submit(&self, cursor: NodeCursor, worker: &str, rev: u32, outcome: Outcome) {
        let input = SubmitInput {
            node_cursor: cursor,
            action: outcome.action,
            worker_id: WorkerId::new(worker).unwrap(),
            claim_revision: Some(rev),
            expected_execution_digest: outcome.digest,
            rejection_findings: outcome.findings,
            custom_evidence: outcome.evidence,
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: None,
        };
        let snap = self
            .harness
            .reader()
            .load_run_graph(&self.rid)
            .unwrap()
            .unwrap();
        let plan = match evaluate_submit(&snap, &self.mprof, &self.obs, &input).unwrap() {
            SubmitEvaluation::Apply(p) => p,
            SubmitEvaluation::MarkStaleAndReject { error, .. } => {
                panic!("unexpected stale: {error}")
            }
        };
        self.harness
            .exec_tx(|tx| tx.apply_transition_plan(&self.rid, &plan))
            .unwrap();
    }

    /// Claim and pass a gate that carries no digest, findings, or evidence.
    fn claim_pass(&self, cursor: NodeCursor, worker: &str) {
        let rev = self.claim(cursor.clone(), worker);
        self.submit(cursor, worker, rev, Outcome::pass());
    }

    /// Claim, verify (lint ok), and pass an automated gate.
    fn build_pass(&self, cursor: NodeCursor, worker: &str) {
        let rev = self.claim(cursor.clone(), worker);
        let digest = self.verify(cursor.clone(), worker, rev, true);
        self.submit(
            cursor,
            worker,
            rev,
            Outcome {
                digest: Some(digest),
                ..Outcome::pass()
            },
        );
    }

    /// Claim and pass a review-style gate with the approved review evidence.
    fn review_pass(&self, cursor: NodeCursor, worker: &str) {
        let rev = self.claim(cursor.clone(), worker);
        let evidence = Some(self.review_evidence.clone());
        self.submit(
            cursor,
            worker,
            rev,
            Outcome {
                evidence,
                ..Outcome::pass()
            },
        );
    }

    fn claim_reject(&self, cursor: NodeCursor, worker: &str, findings: RejectionFindings) {
        let rev = self.claim(cursor.clone(), worker);
        self.submit(
            cursor,
            worker,
            rev,
            Outcome {
                action: SubmitAction::Reject,
                findings: Some(findings),
                ..Outcome::pass()
            },
        );
    }

    /// blueprint_synthesis.synthesize -> blueprint_synthesis.review
    fn run_blueprint_synthesis(&self) {
        let syn_cur = root_cur(&["blueprint_synthesis", "synthesize"]);
        let c_syn = self.claim(syn_cur.clone(), "arch-1");
        let proof = Some(blueprint_proof(self.t_ref.as_str()));
        self.submit(
            syn_cur,
            "arch-1",
            c_syn,
            Outcome {
                evidence: proof,
                ..Outcome::pass()
            },
        );
        self.review_pass(root_cur(&["blueprint_synthesis", "review"]), "rev-1");
    }

    /// tasks.build -> review (reject defect) -> build -> review (reject drift) -> rearchitect
    /// -> build -> review -> deliver
    fn run_task_review_and_drift_routing(&self) {
        let build_cur = self.task_cur("build");
        let rev_cur = self.task_cur("review");
        self.build_pass(build_cur.clone(), "doc-builder");
        self.claim_reject(
            rev_cur.clone(),
            "doc-rev",
            reject(RejectionKind::defect(), "Missing anchor", "docs/AGENTS.md"),
        );
        self.assert_ready(&format!("task:{}:build", self.t_ref));

        self.build_pass(build_cur.clone(), "doc-builder");
        self.claim_reject(
            rev_cur.clone(),
            "doc-rev",
            reject(
                RejectionKind::architectural_drift(),
                "Duplicate INV-*",
                "docs/AGENTS.md",
            ),
        );
        self.assert_ready(&format!("task:{}:rearchitect", self.t_ref));

        self.claim_pass(self.task_cur("rearchitect"), "arch-1");
        self.build_pass(build_cur, "doc-builder");
        self.review_pass(rev_cur, "doc-rev");
        self.claim_pass(self.task_cur("deliver"), "doc-rev");
    }

    /// verify_docs failure -> polish -> verify_docs -> integration_review reject -> polish
    /// -> verify_docs -> integration_review -> handoff
    fn run_verify_docs_polish_and_handoff(&self) {
        let vd_cur = root_cur(&["verify_docs"]);
        let pol_cur = root_cur(&["polish"]);
        let irev_cur = root_cur(&["integration_review"]);

        let c_vd1 = self.claim(vd_cur.clone(), "mech");
        self.verify(vd_cur.clone(), "mech", c_vd1, false);
        self.assert_ready("root:polish");

        self.build_pass(pol_cur.clone(), "doc-builder");
        self.build_pass(vd_cur.clone(), "mech");
        self.claim_reject(
            irev_cur.clone(),
            "int-rev",
            reject(RejectionKind::defect(), "Polish cross-link", "README.md"),
        );
        self.assert_ready("root:polish");

        self.build_pass(pol_cur, "doc-builder");
        self.build_pass(vd_cur, "mech");
        self.review_pass(irev_cur, "int-rev");
        self.claim_pass(root_cur(&["handoff"]), "int-rev");
    }

    fn assert_completed_with_receipt(&self) {
        let final_snap = self
            .harness
            .reader()
            .load_run_graph(&self.rid)
            .unwrap()
            .unwrap();
        assert_eq!(final_snap.run.status, RunStatus::Completed);
        assert!(final_snap
            .artifacts
            .iter()
            .any(|a| a.kind == acdd_state::types::ArtifactKind::Receipt));
    }
}

fn assert_documentation_lifecycle_and_routing(mode: IsolationMode) {
    let flow = DocFlow::new(mode);
    flow.run_blueprint_synthesis();
    flow.run_task_review_and_drift_routing();
    flow.run_verify_docs_polish_and_handoff();
    flow.assert_completed_with_receipt();
}

#[test]
fn embedded_documentation_profile_in_place_lifecycle_and_routing() {
    assert_documentation_lifecycle_and_routing(IsolationMode::InPlace);
}

#[test]
fn embedded_documentation_profile_worktree_lifecycle_and_routing() {
    assert_documentation_lifecycle_and_routing(IsolationMode::Worktree);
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
            trace_id: "0123456789abcdef0123456789abcdef"
                .parse()
                .expect("valid trace id"),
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
                span_id: span_id.parse().expect("valid span id"),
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
            "rejected_alternatives": [{
                "option": "prose-only guidance",
                "steelman_strength": "no schema change or rebuild",
                "killer_evidence": "INV-BLUEPRINT-BEHAVIOR-CONTRACT: prose guidance can be skipped silently",
                "revisit_when": "schema churn exceeds review savings"
            }],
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

    let mut empty_alt_bp = make_blueprint(vec![], &[]);
    empty_alt_bp["rejected_alternatives"] = json!([]);
    let alt_err = evaluate_submit(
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
            custom_evidence: Some(empty_alt_bp),
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: Some("empty rejected_alternatives".to_owned()),
        },
    )
    .unwrap_err();
    assert_eq!(alt_err.code, ErrorCode::WorkflowSchemaInvalid);
    assert!(
        alt_err.message.contains("rejected_alternatives"),
        "{}",
        alt_err.message
    );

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
                "contours": base_contours(),
                "steelman_audit": { "verdict": "pass" }
            }),
            Some("spec_audit"),
        ),
        (
            "missing_spec_audit_verdict",
            json!({
                "decision": "pass",
                "summary": "looks good",
                "contours": base_contours(),
                "spec_audit": {},
                "steelman_audit": { "verdict": "pass" }
            }),
            Some("spec_audit.verdict"),
        ),
        (
            "invalid_spec_audit_verdict",
            json!({
                "decision": "pass",
                "summary": "looks good",
                "contours": base_contours(),
                "spec_audit": { "verdict": "fail" },
                "steelman_audit": { "verdict": "pass" }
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
                "spec_audit": { "verdict": "pass" },
                "steelman_audit": { "verdict": "pass" }
            }),
            Some("administration"),
        ),
        (
            "valid_complete_blueprint_review",
            json!({
                "decision": "pass",
                "summary": "blueprint and spec audited",
                "contours": base_contours(),
                "spec_audit": { "verdict": "pass", "notes": "observable ACs only" },
                "steelman_audit": { "verdict": "pass", "notes": "rejected alternative grounded" }
            }),
            None,
        ),
        (
            "missing_steelman_audit",
            json!({
                "decision": "pass",
                "summary": "looks good",
                "contours": base_contours(),
                "spec_audit": { "verdict": "pass" }
            }),
            Some("steelman_audit"),
        ),
        (
            "invalid_steelman_audit_verdict",
            json!({
                "decision": "pass",
                "summary": "looks good",
                "contours": base_contours(),
                "spec_audit": { "verdict": "pass" },
                "steelman_audit": { "verdict": "fail" }
            }),
            Some("steelman_audit.verdict"),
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
