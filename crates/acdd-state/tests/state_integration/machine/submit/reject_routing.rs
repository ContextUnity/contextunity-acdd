use super::*;
use acdd_state::context::ClaimResp;
use acdd_state::usecases::dto::{ClaimReq, StartReq, SubmitReq};
use acdd_state::usecases::{StateCommand, StateCommandOutput, StateEngineConfig};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) fn route(kind: RejectionKind, to: &str, reset_context: bool) -> MachineFailRoute {
    MachineFailRoute {
        kind,
        to: to.to_owned(),
        reset_context,
    }
}

fn set_review_routes(profile: &mut MachineProfileInput, routes: Vec<MachineFailRoute>) {
    if let Some(ref mut sw) = profile.gates[0].swarm {
        sw.gates[1].fail = Some(MachineFailRouting::Routes(routes));
    }
}

/// Canonical swarm profile whose `review` fails through `routes` into the extra `recovery` gate.
fn routed_profile(
    routes: Vec<MachineFailRoute>,
    recovery: &str,
    recovery_pass: &str,
) -> MachineProfileInput {
    let mut profile = RunHarness::canonical_machine_profile(IsolationMode::Worktree);
    profile.gates.remove(0);
    set_review_routes(&mut profile, routes);
    if let Some(ref mut sw) = profile.gates[0].swarm {
        sw.gates.push(MachineGateDef {
            agent: Some("architect".to_owned()),
            pass: Some(recovery_pass.to_owned()),
            max_attempts: 3,
            ..MachineGateDef::minimal(g(recovery))
        });
    }
    profile
}

fn drift_profile() -> MachineProfileInput {
    routed_profile(
        vec![
            route(RejectionKind::architectural_drift(), "rearchitect", true),
            route(RejectionKind::defect(), "build", false),
        ],
        "rearchitect",
        "build",
    )
}

fn architecture_routes() -> Vec<MachineFailRoute> {
    vec![
        route(RejectionKind::new("architecture").unwrap(), "retry", true),
        route(RejectionKind::new("bugfix").unwrap(), "build", false),
    ]
}

fn drift_input() -> BuildGraphInput {
    let run = RunId::new("run-drift").unwrap();
    BuildGraphInput {
        run_id: run.clone(),
        run_name: RunName::new("AC-102").unwrap(),
        collection: Some("milestones".to_owned()),
        workspace: "/repo".to_owned(),
        spec_path: Some("docs/milestones/AC-102.md".to_owned()),
        is_ephemeral: false,
        target_base: Some("main".to_owned()),
        target_base_commit: Some(commit('1')),
        branch: Some("milestone/AC-102".to_owned()),
        worktree: Some("/repo/.worktrees/AC-102".to_owned()),
        trace_id: "0123456789abcdef0123456789abcdef"
            .parse()
            .expect("valid trace id"),
        created_at: "2026-11-17T09:00:00.000Z".to_owned(),
        spec: MachineSpecInput {
            tasks: vec![
                make_task("T1", &["code"], &["crates/a/**"], &[], &run),
                make_task("T2", &["code"], &["crates/b/**"], &[], &run),
            ],
            spec_digest: "drift-sha".to_owned(),
        },
    }
}

fn findings(
    kind: RejectionKind,
    summary: &str,
    severity: FindingSeverity,
    path: Option<&str>,
    message: &str,
    remediation: &str,
) -> RejectionFindings {
    RejectionFindings {
        kind,
        summary: summary.to_owned(),
        blackboard_message_id: None,
        items: vec![FindingItem {
            severity,
            path: path.map(str::to_owned),
            message: message.to_owned(),
            remediation: remediation.to_owned(),
        }],
    }
}

fn simple_findings(kind: &str, summary: &str) -> RejectionFindings {
    findings(
        RejectionKind::new(kind).unwrap(),
        summary,
        FindingSeverity::High,
        None,
        "m",
        "r",
    )
}

fn reject_t1_review(
    snap: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    worker: &str,
    claim_revision: u32,
    rejection: RejectionFindings,
) -> Result<TransitionPlan, acdd_core::errors::AcddError> {
    evaluate_submit_plan(
        snap,
        profile,
        &obs_with_tree(tree('a')),
        &SubmitInput {
            rejection_findings: Some(rejection),
            ..task_submit_input(
                "T1",
                "review",
                SubmitAction::Reject,
                worker,
                Some(claim_revision),
            )
        },
    )
}

fn claim_and_reject_t1_review(
    snap: &mut RunGraphSnapshot,
    profile: &MachineProfileInput,
    worker: &str,
    span: &str,
    claim_revision: u32,
    rejection: RejectionFindings,
) {
    claim_and_apply(
        snap,
        profile,
        &obs_with_tree(tree('a')),
        &task_claim_input("T1", "review", worker, span),
    );
    let plan = reject_t1_review(snap, profile, worker, claim_revision, rejection).unwrap();
    apply_plan_in_memory(snap, &plan);
}

fn latest_review_findings(snap: &RunGraphSnapshot) -> serde_json::Value {
    let art = snap
        .artifacts
        .iter()
        .filter(|a| a.node_id.as_str() == "task:T1:review" && a.kind == ArtifactKind::Findings)
        .max_by_key(|a| a.claim_revision)
        .unwrap();
    serde_json::from_str(&art.payload_json).unwrap()
}

/// T1 build Completed + review claimed and rejected with `architectural_drift` (rearchitect route).
fn drift_review_rejected() -> (MachineProfileInput, RunGraphSnapshot) {
    let profile = drift_profile();
    let mut snap = build_initial_run_graph(&profile, &drift_input()).unwrap();
    let build_n = find_node_mut(&mut snap, "task:T1:build");
    build_n.status = NodeStatus::Completed;
    build_n.accepted_tree = Some(tree('a'));
    build_n.accepted_definition_digest = Some("def:build".to_owned());
    build_n.worker_id = Some(w("b1"));
    find_node_mut(&mut snap, "task:T1:review").status = NodeStatus::Ready;
    claim_and_reject_t1_review(
        &mut snap,
        &profile,
        "rev-drift",
        "1000000000000200",
        1,
        findings(
            RejectionKind::architectural_drift(),
            "shadow resolver introduced",
            FindingSeverity::High,
            Some("crates/a/src/lib.rs"),
            "bypassed canonical owner",
            "rearchitect around canonical owner",
        ),
    );
    (profile, snap)
}

/// Drift reject after `rearchitect` was excluded by `when:` falls back to the `fail` route (`build`).
fn drift_fallback_rejected() -> (MachineProfileInput, RunGraphSnapshot) {
    let (profile, mut snap) = drift_review_rejected();
    snap.nodes
        .retain(|n| n.node_id.as_str() != "task:T1:rearchitect");
    snap.claims
        .retain(|c| c.node_id.as_str() != "task:T1:rearchitect");
    snap.artifacts
        .retain(|a| a.node_id.as_str() != "task:T1:rearchitect");
    let build = find_node_mut(&mut snap, "task:T1:build");
    build.status = NodeStatus::Completed;
    build.accepted_tree = Some(tree('a'));
    find_node_mut(&mut snap, "task:T1:review").status = NodeStatus::Ready;
    claim_and_reject_t1_review(
        &mut snap,
        &profile,
        "rev-drift-fb",
        "1000000000000203",
        2,
        findings(
            RejectionKind::architectural_drift(),
            "drift without rearchitect sibling",
            FindingSeverity::High,
            Some("crates/a/src/lib.rs"),
            "bypassed owner",
            "reset and rebuild",
        ),
    );
    (profile, snap)
}

#[test]
fn architectural_drift_reject_resets_build_and_review_then_rearchitect_pass_reopens_build() {
    let (profile, mut snap) = drift_review_rejected();
    let obs_a = obs_with_tree(tree('a'));

    let f_json = latest_review_findings(&snap);
    assert_eq!(f_json["kind"], "architectural_drift");
    assert_eq!(f_json["reset_worker_context"], true);
    assert_eq!(f_json["reset_gate_id"], "build");
    assert_eq!(
        find_node(&snap, "task:T1:rearchitect").status,
        NodeStatus::Ready
    );
    let reset_build = find_node(&snap, "task:T1:build");
    assert_eq!(reset_build.status, NodeStatus::Pending);
    assert_eq!(reset_build.accepted_tree, None);
    assert_eq!(reset_build.accepted_definition_digest, None);
    assert_eq!(reset_build.worker_id, None);
    assert_eq!(reset_build.session_fingerprint, None);
    assert_eq!(reset_build.active_span_id, None);
    assert_eq!(
        find_node(&snap, "task:T1:review").status,
        NodeStatus::Pending
    );

    // Passing `rearchitect` advances `pass: build` to Ready.
    claim_and_apply(
        &mut snap,
        &profile,
        &obs_a,
        &task_claim_input("T1", "rearchitect", "arch-1", "1000000000000201"),
    );
    let pass_arch = evaluate_submit_plan(
        &snap,
        &profile,
        &obs_a,
        &SubmitInput {
            summary: Some("rearchitected".to_owned()),
            ..task_submit_input("T1", "rearchitect", SubmitAction::Pass, "arch-1", Some(1))
        },
    )
    .unwrap();
    apply_plan_in_memory(&mut snap, &pass_arch);
    assert_eq!(find_node(&snap, "task:T1:build").status, NodeStatus::Ready);
}

#[test]
fn deliver_cancels_unused_pending_rearchitect() {
    let profile = drift_profile();
    let obs_a = obs_with_tree(tree('a'));
    let mut snap = build_initial_run_graph(&profile, &drift_input()).unwrap();
    for gid in ["build", "review"] {
        let n = find_node_mut(&mut snap, &format!("task:T2:{gid}"));
        n.status = NodeStatus::Completed;
        n.accepted_tree = Some(tree('a'));
        if gid == "build" {
            n.worker_id = Some(w("b2"));
        }
    }
    find_node_mut(&mut snap, "task:T2:deliver").status = NodeStatus::Ready;
    claim_and_apply(
        &mut snap,
        &profile,
        &obs_a,
        &task_claim_input("T2", "deliver", "rev-t2", "1000000000000202"),
    );
    let pass_d2 = evaluate_submit_plan(
        &snap,
        &profile,
        &obs_a,
        &SubmitInput {
            snapshot_commit: Some(commit('8')),
            summary: Some("delivered".to_owned()),
            ..task_submit_input("T2", "deliver", SubmitAction::Pass, "rev-t2", Some(1))
        },
    )
    .unwrap();
    apply_plan_in_memory(&mut snap, &pass_d2);
    assert_eq!(
        find_node(&snap, "task:T2:rearchitect").status,
        NodeStatus::Cancelled
    );
}

#[test]
fn architectural_drift_without_rearchitect_sibling_falls_back_to_fail_route() {
    let (_, snap) = drift_fallback_rejected();
    assert_eq!(find_node(&snap, "task:T1:build").status, NodeStatus::Ready);
    let fb_stored = latest_review_findings(&snap);
    assert_eq!(fb_stored["reset_worker_context"], serde_json::json!(true));
    assert_eq!(fb_stored["reset_gate_id"], serde_json::json!("build"));
}

#[test]
fn rejection_findings_default_missing_kind_to_defect_and_reject_blank_kind() {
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
}

#[test]
fn undeclared_rejection_kind_fails_closed_with_workflow_schema_invalid() {
    let (mut profile, mut snap) = drift_fallback_rejected();
    set_review_routes(
        &mut profile,
        vec![
            route(
                RejectionKind::new("architecture").unwrap(),
                "rearchitect",
                true,
            ),
            route(RejectionKind::new("bugfix").unwrap(), "build", false),
        ],
    );
    find_node_mut(&mut snap, "task:T1:build").status = NodeStatus::Completed;
    find_node_mut(&mut snap, "task:T1:review").status = NodeStatus::Ready;
    claim_and_apply(
        &mut snap,
        &profile,
        &obs_with_tree(tree('a')),
        &task_claim_input("T1", "review", "rev-drift-fb", "1000000000000204"),
    );
    let bad_kind_err = reject_t1_review(
        &snap,
        &profile,
        "rev-drift-fb",
        3,
        findings(
            RejectionKind::new("undeclared_kind").unwrap(),
            "undeclared",
            FindingSeverity::Low,
            None,
            "m",
            "r",
        ),
    )
    .unwrap_err();
    assert_eq!(bad_kind_err.code, ErrorCode::WorkflowSchemaInvalid);
}

#[test]
fn forward_route_reset_context_resets_recovery_gate_not_unrelated_build() {
    // Forward route `architecture -> { to: retry, reset_context: true }` beside `bugfix -> build`
    // where `retry` passes forward to `deliver` must reset `retry` (not unrelated `build`).
    let profile = routed_profile(architecture_routes(), "retry", "deliver");
    let mut snap = build_initial_run_graph(&profile, &drift_input()).unwrap();
    let build = find_node_mut(&mut snap, "task:T1:build");
    build.status = NodeStatus::Completed;
    build.accepted_tree = Some(tree('a'));
    find_node_mut(&mut snap, "task:T1:review").status = NodeStatus::Ready;
    claim_and_reject_t1_review(
        &mut snap,
        &profile,
        "rev-fwd",
        "1000000000000205",
        1,
        simple_findings("architecture", "forward recovery"),
    );

    let fwd_build = find_node(&snap, "task:T1:build");
    assert_eq!(fwd_build.status, NodeStatus::Completed);
    assert_eq!(fwd_build.accepted_tree, Some(tree('a')));
    assert_eq!(find_node(&snap, "task:T1:retry").status, NodeStatus::Ready);
    assert_eq!(
        find_node(&snap, "task:T1:review").status,
        NodeStatus::Pending
    );
    let fwd_val = latest_review_findings(&snap);
    assert_eq!(fwd_val["reset_worker_context"], serde_json::json!(true));
    assert_eq!(fwd_val["reset_gate_id"], serde_json::json!("retry"));
}

/// Temp git repo + config for end-to-end `RunHarness` workflow runs.
struct WfEnv {
    root: PathBuf,
    cfg: StateEngineConfig,
    prov: Arc<acdd_core::ports::CompositeDomainProvider>,
    _tmp: Box<dyn std::any::Any>,
}

struct WfRun<'a> {
    env: &'a WfEnv,
    h: RunHarness,
    run: String,
}

impl WfEnv {
    fn new(label: &str) -> Self {
        let tmp = make_temp_dir(label);
        let root = tmp.path().to_path_buf();
        init_git_repo(&root, "main");
        std::fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
        let cfg = base_config(&root);
        let (_, prov) = build_provider_with_mock(&cfg.modules);
        Self {
            root,
            cfg,
            prov,
            _tmp: Box::new(tmp),
        }
    }

    fn start(&self, wf_rel: &str, goal: &str, inputs: Option<serde_json::Value>) -> WfRun<'_> {
        let h = RunHarness::in_memory().unwrap();
        let out = h
            .execute(
                &self.cfg,
                &self.prov,
                StateCommand::Start(StartReq {
                    workflow: Some(wf_rel.to_owned()),
                    goal: Some(goal.to_owned()),
                    in_place: true,
                    inputs,
                    ..Default::default()
                }),
            )
            .unwrap();
        let StateCommandOutput::Start(s) = out else {
            panic!("expected Start: {out:?}");
        };
        let run = s.run.run_id.to_string();
        WfRun { env: self, h, run }
    }
}

impl WfRun<'_> {
    fn exec(&self, cmd: StateCommand) -> Result<StateCommandOutput, acdd_core::errors::AcddError> {
        self.h.execute(&self.env.cfg, &self.env.prov, cmd)
    }

    fn claim(&self, node: &str, worker: &str) -> Box<ClaimResp> {
        let out = self
            .exec(StateCommand::Claim(ClaimReq {
                run: Some(self.run.clone()),
                node: Some(node.to_owned()),
                worker_id: w(worker),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: acdd_core::response::Detail::Compact,
            }))
            .unwrap();
        let StateCommandOutput::Claim(c) = out else {
            panic!("expected Claim: {out:?}");
        };
        c
    }

    fn submit(
        &self,
        node: &str,
        worker: &str,
        action: SubmitAction,
        rejection_findings: Option<RejectionFindings>,
    ) -> Result<StateCommandOutput, acdd_core::errors::AcddError> {
        self.exec(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(self.run.clone()),
            node: node.to_owned(),
            action,
            worker_id: w(worker),
            claim_revision: None,
            test_target: None,
            rejection_findings,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })))
    }

    fn pass(&self, node: &str, worker: &str) {
        self.submit(node, worker, SubmitAction::Pass, None).unwrap();
    }

    /// build -> pass, then `wr` claims review and rejects with `architecture`.
    fn reject_review_after_build(
        &self,
        summary: &str,
    ) -> Result<StateCommandOutput, acdd_core::errors::AcddError> {
        self.claim("build", "wb");
        self.pass("build", "wb");
        self.claim("review", "wr");
        self.submit(
            "review",
            "wr",
            SubmitAction::Reject,
            Some(simple_findings("architecture", summary)),
        )
    }

    fn graph(&self) -> RunGraphSnapshot {
        self.h
            .reader()
            .load_run_graph(&RunId::new(&self.run).unwrap())
            .unwrap()
            .unwrap()
    }
}

#[test]
fn claiming_forward_recovery_gate_requires_context_reset_with_fresh_session() {
    // End-to-end RunHarness check: claiming `retry` surfaces `context_reset_required: true`
    // and `session_action: Fresh` while `build` remains `Completed`.
    let env = WfEnv::new("fwd-reset");
    std::fs::write(
        env.root.join(".acdd/workflows/fwd_reset.yaml"),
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
    let run = env.start(".acdd/workflows/fwd_reset.yaml", "fwd-reset", None);
    run.reject_review_after_build("fwd").unwrap();
    let retry_claim = run.claim("retry", "wretry");
    assert!(retry_claim.context_reset_required);
    assert_eq!(
        retry_claim.session_action,
        Some(acdd_state::runner::waves::SessionAction::Fresh)
    );
    assert_eq!(
        find_node(&run.graph(), "root:build").status,
        NodeStatus::Completed
    );
}

fn when_workflow_yaml(label: &str, fail_block: &str, with_retry_pass: bool) -> String {
    let reentry = label == "when_leaf_reentry_skip";
    let pre = if reentry {
        "  - id: pre_build\n    agent: worker\n    when: input.enabled\n    proof: none\n    save: none\n"
    } else {
        ""
    };
    let tail = if reentry {
        "  - id: rearchitect\n    agent: worker\n    proof: none\n    save: none\n    pass: pre_build\n  - id: done\n    proof: none\n    save: none\n"
    } else if with_retry_pass {
        "  - id: retry\n    agent: worker\n    when: input.enabled\n    proof: none\n    save: none\n    pass: done\n  - id: done\n    proof: none\n    save: none\n"
    } else {
        "  - id: done\n    proof: none\n    save: none\n  - id: retry\n    agent: worker\n    when: input.enabled\n    proof: none\n    save: none\n"
    };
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
    )
}

#[test]
fn when_excluded_leaf_recovery_targets_fall_back_or_fail_closed() {
    // #1008 leaf `when:`-excluded recovery targets: fallback (with/without retry.pass), no-fallback atomicity, and re-entry skip.
    let env = WfEnv::new("fwd-reset");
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
        std::fs::write(
            env.root.join(&wf_rel),
            when_workflow_yaml(label, fail_block, with_retry_pass),
        )
        .unwrap();
        let run = env.start(
            &wf_rel,
            label,
            Some(serde_json::json!({ "enabled": false })),
        );
        let rej_res = run.reject_review_after_build(label);
        let w_snap = run.graph();
        if !has_fallback {
            let err = rej_res.expect_err("{label}: no available fallback must fail closed");
            assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}");
            let rev_node = find_node(&w_snap, "root:review");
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
            .rfind(|a| a.node_id.as_str() == "root:review" && a.kind == ArtifactKind::Findings)
            .unwrap();
        let aval: serde_json::Value = serde_json::from_str(&art.payload_json).unwrap();
        assert_eq!(
            aval["reset_worker_context"],
            serde_json::json!(true),
            "{label}"
        );
        assert_eq!(aval["reset_gate_id"], serde_json::json!("build"), "{label}");
        assert_eq!(
            find_node(&w_snap, "root:done").status,
            NodeStatus::Pending,
            "{label}: done must stay Pending"
        );
        if label == "when_leaf_reentry_skip" {
            run.claim("rearchitect", "warch");
            run.pass("rearchitect", "warch");
        }
        let b_claim = run.claim("build", "wb2");
        assert!(
            b_claim.context_reset_required,
            "{label}: fallback/reentry claim must require context reset"
        );
    }
}
