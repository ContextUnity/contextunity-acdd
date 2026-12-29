use super::helpers::*;
use acdd_core::contracts::ids::{NodeCursor, RunName};
use acdd_core::errors::ErrorCode;
use acdd_state::machine::inputs::effective_task_tags;
use acdd_state::machine::schedule::compute_schedule_with_specs;
use acdd_state::machine::verify::ExecutionDigestInput;
use acdd_state::types::{CheckResultRecord, IsolationMode, NodeKind, NodeStatus, TraceStatus};
use serde_json::json;

#[test]
fn graph_construction_node_ids_and_when_filtering() {
    let allowed = BTreeSet::from(["code".to_owned(), "docs".to_owned()]);
    assert_eq!(
        effective_task_tags(&[], &allowed).unwrap(),
        vec!["default".to_owned()]
    );
    assert_eq!(
        effective_task_tags(&["nope".to_owned()], &allowed)
            .unwrap_err()
            .code,
        ErrorCode::WorkflowSchemaInvalid
    );
    let (mut profile, _) = RunHarness::build_machine_sample_graph(IsolationMode::Worktree, true);
    // Add `when: "code"` to `build` gate so `T3` (`docs`) skips `build`.
    if let Some(ref mut sw) = profile.gates[1].swarm {
        sw.gates[0].when = Some("code".to_owned());
    }
    let run_id = RunId::new("run-when").unwrap();
    let input = BuildGraphInput {
        run_id: run_id.clone(),
        run_name: RunName::new("AC-101").unwrap(),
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
        created_at: "2026-11-17T09:00:00.000Z".to_owned(),
        spec: MachineSpecInput {
            tasks: vec![
                make_task("T1", &["code"], &["crates/a/**"], &[], &run_id),
                make_task("T3", &["docs"], &["docs/**"], &[], &run_id),
            ],
            spec_digest: "ephemeral".to_owned(),
        },
    };
    let snap = build_initial_run_graph(&profile, &input).unwrap();
    let ids: BTreeSet<&str> = snap.nodes.iter().map(|n| n.node_id.as_str()).collect();
    assert!(ids.contains("root:blueprint_synthesis"));
    assert!(ids.contains("root:blueprint_synthesis.synthesize"));
    assert!(ids.contains("root:blueprint_synthesis.review"));
    assert!(ids.contains("tasks#0"));
    assert!(ids.contains("task:T1"));
    assert!(ids.contains("task:T1:build"));
    assert!(ids.contains("task:T3"));
    let t3_build = snap
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "task:T3:build")
        .expect("when:false shard gate must be emitted as pre-completed");
    assert_eq!(t3_build.status, NodeStatus::Completed);
    assert_eq!(t3_build.claim_revision, 0);
    assert!(t3_build.accepted_tree.is_none());
    assert!(ids.contains("task:T3:review"));
    assert!(ids.contains("root:verify"));

    // Pre-task gate starts Ready; tasks start Pending behind pre-task barrier.
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:blueprint_synthesis.synthesize")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id.as_str() == "task:T1")
            .unwrap()
            .status,
        NodeStatus::Pending
    );

    // Cycle in task_dependencies must fail closed.
    let mut bad_input = input.clone();
    bad_input.spec.tasks[0].depends_on.push(MachineTaskDep {
        depends_on_workspace: "/repo".to_owned(),
        depends_on_run_id: run_id.clone(),
        depends_on_ref: acdd_core::contracts::ids::DepTaskTarget::Task(t("T3")),
    });
    bad_input.spec.tasks[1].depends_on.push(MachineTaskDep {
        depends_on_workspace: "/repo".to_owned(),
        depends_on_run_id: run_id,
        depends_on_ref: acdd_core::contracts::ids::DepTaskTarget::Task(t("T1")),
    });
    assert_eq!(
        build_initial_run_graph(&profile, &bad_input)
            .unwrap_err()
            .code,
        ErrorCode::WorkflowSchemaInvalid
    );
}

#[test]
fn schedule_waves_scope_overlap_and_in_place_constraints() {
    // 1. Pure pattern overlap matrix.
    let overlap_cases: &[(&str, &str, bool)] = &[
        ("crates/a/**", "crates/b/**", false),
        ("crates/a", "crates/a/src/lib.rs", true),
        ("crates/a", "crates/ab/src/lib.rs", false),
        ("crates/a/*.rs", "crates/a/*.md", false),
        ("crates/a/*.rs", "crates/a/foo.*", true),
        ("**", "Cargo.toml", true),
    ];
    for &(a, b, expected) in overlap_cases {
        assert_eq!(
            acdd_core::path_policy::patterns_overlap(a, b),
            expected,
            "patterns_overlap({a:?}, {b:?})"
        );
    }

    // 2. Worktree wave schedule vs overlapping tasks.
    let (_, mut wt_snap) = RunHarness::build_machine_sample_graph(IsolationMode::Worktree, false);
    // Make T3 overlap T1's scope so T1 and T3 split across wave 0 and wave 1!
    wt_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id.as_str() == "task:T3")
        .unwrap()
        .scope = vec!["crates/a/docs.md".to_owned()];
    let obs = obs_with_tree(tree('a'));
    let wt_sched = compute_schedule_with_specs(&wt_snap, &obs, None).unwrap();
    assert!(wt_sched.pre_task_satisfied);
    assert_eq!(wt_sched.waves.len(), 2);
    assert_eq!(wt_sched.waves[0], vec![t("T1")]);
    assert_eq!(wt_sched.waves[1], vec![t("T2"), t("T3")]);

    // 3. In-place isolation caps every wave at 1 task.
    let (_, ip_snap) = RunHarness::build_machine_sample_graph(IsolationMode::InPlace, false);
    let ip_sched = compute_schedule_with_specs(&ip_snap, &obs, None).unwrap();
    assert!(ip_sched.waves.iter().all(|w| w.len() == 1));
    assert_eq!(ip_sched.waves.len(), 3);

    // 4. Post-task integration barrier returns TASK_NOT_INTEGRATED when unintegrated_tasks non-empty.
    for n in &mut wt_snap.nodes {
        if n.task_ref.is_some() {
            n.status = NodeStatus::Completed;
        }
    }
    let mut unint_obs = obs.clone();
    unint_obs.unintegrated_tasks = vec![t("T1")];
    let blocked_sched = compute_schedule_with_specs(&wt_snap, &unint_obs, None).unwrap();
    assert_eq!(
        blocked_sched.post_task_blocked_reason,
        Some(ErrorCode::TaskNotIntegrated)
    );
    assert_eq!(
        check_post_task_integration_barrier(&wt_snap, &unint_obs)
            .unwrap_err()
            .code,
        ErrorCode::TaskNotIntegrated
    );
}

#[test]
fn claim_idempotency_force_takeover_in_place_and_scope_conflict_matrix() {
    let (mut profile, mut snap) =
        RunHarness::build_machine_sample_graph(IsolationMode::Worktree, false);
    let obs = obs_with_tree(tree('a'));

    let claim_t1 = ClaimInput {
        node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
        worker_id: w("worker-1"),
        session_fingerprint: Some("host:100:1".to_owned()),
        worktree: "/repo/.worktrees/T1".to_owned(),
        branch: Some("task/T1".to_owned()),
        baseline_commit: Some(commit('1')),
        claim_tree: tree('a'),
        span_id: "0011223344556677".parse().expect("valid span id"),
        force: false,
        steal_remote: false,
        previous_local_pid_alive: None,
    };
    let d1 = admit_claim(&snap, &profile, &obs, &claim_t1).unwrap();
    apply_claim_in_memory(&mut snap, &d1);

    struct ClaimCase<'a> {
        label: &'a str,
        worker: &'a str,
        fp: Option<&'a str>,
        worktree: &'a str,
        force: bool,
        steal: bool,
        pid_alive: Option<bool>,
        expected: Result<bool, ErrorCode>,
    }

    let cases = [
        ClaimCase {
            label: "idempotent_same",
            worker: "worker-1",
            fp: Some("host:100:1"),
            worktree: "/repo/.worktrees/T1",
            force: false,
            steal: false,
            pid_alive: None,
            expected: Ok(true),
        },
        ClaimCase {
            label: "other_worker_no_force",
            worker: "worker-2",
            fp: Some("host:200:2"),
            worktree: "/repo/.worktrees/T1",
            force: false,
            steal: false,
            pid_alive: None,
            expected: Err(ErrorCode::TaskAlreadyClaimed),
        },
        ClaimCase {
            label: "other_worker_force_live_pid",
            worker: "worker-2",
            fp: Some("host:200:2"),
            worktree: "/repo/.worktrees/T1",
            force: true,
            steal: false,
            pid_alive: Some(true),
            expected: Err(ErrorCode::TaskAlreadyClaimed),
        },
        ClaimCase {
            label: "same_worker_force_new_fp",
            worker: "worker-1",
            fp: Some("host:101:2"),
            worktree: "/repo/.worktrees/T1",
            force: true,
            steal: false,
            pid_alive: Some(true),
            expected: Ok(false),
        },
        ClaimCase {
            label: "other_worker_dead_pid",
            worker: "worker-2",
            fp: Some("host:200:2"),
            worktree: "/repo/.worktrees/T1",
            force: true,
            steal: false,
            pid_alive: Some(false),
            expected: Ok(false),
        },
        ClaimCase {
            label: "other_worker_steal_remote",
            worker: "worker-3",
            fp: Some("remote:999:9"),
            worktree: "/repo/.worktrees/T1",
            force: true,
            steal: true,
            pid_alive: None,
            expected: Ok(false),
        },
    ];

    for case in cases {
        let req = ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
            worker_id: w(case.worker),
            session_fingerprint: case.fp.map(str::to_owned),
            worktree: case.worktree.to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: tree('a'),
            span_id: "1122334455667788".parse().expect("valid span id"),
            force: case.force,
            steal_remote: case.steal,
            previous_local_pid_alive: case.pid_alive,
        };
        let res = admit_claim(&snap, &profile, &obs, &req);
        match case.expected {
            Ok(expect_idemp) => {
                let dec = res.unwrap_or_else(|e| panic!("{}: unexpected err {e}", case.label));
                assert_eq!(
                    matches!(dec, ClaimDecision::Idempotent(_)),
                    expect_idemp,
                    "{}",
                    case.label
                );
            }
            Err(code) => {
                assert_eq!(res.unwrap_err().code, code, "{}", case.label);
            }
        }
    }

    // Scope overlap against already-claimed unfinished mutating task T1 fails with TASK_SCOPE_CONFLICT.
    for g in profile.gates.iter_mut().flat_map(|g| {
        g.swarm
            .as_mut()
            .into_iter()
            .flat_map(|sw| sw.gates.iter_mut())
    }) {
        if g.id.as_str() == "build" {
            g.save = acdd_state::workflow::SavePolicy::Readonly(Default::default());
        }
    }
    snap.nodes
        .iter_mut()
        .find(|n| n.node_id.as_str() == "task:T3")
        .unwrap()
        .scope = vec!["crates/a/sub/**".to_owned()];
    let claim_t3 = ClaimInput {
        node_cursor: NodeCursor::task(t("T3"), vec![g("build")]),
        worker_id: w("worker-2"),
        session_fingerprint: None,
        worktree: "/repo/.worktrees/T3".to_owned(),
        branch: None,
        baseline_commit: None,
        claim_tree: tree('a'),
        span_id: "2233445566778899".parse().expect("valid span id"),
        force: false,
        steal_remote: false,
        previous_local_pid_alive: None,
    };
    // Under IsolationMode::Worktree (`ScopeMode::Lazy`), distinct canonical worktrees bypass scope overlap.
    assert!(admit_claim(&snap, &profile, &obs, &claim_t3).is_ok());

    // Shared explicit/manual worktree falls back to strict TASK_SCOPE_CONFLICT.
    let mut claim_t3_shared = claim_t3.clone();
    claim_t3_shared.worktree = "/repo/.worktrees/T1".to_owned();
    assert_eq!(
        admit_claim(&snap, &profile, &obs, &claim_t3_shared)
            .unwrap_err()
            .code,
        ErrorCode::TaskScopeConflict
    );

    // Even with disjoint scopes, two claimed unfinished tasks sharing a canonical worktree are
    // fenced to `ScopeMode::Strict` (preventing `auto:lazy_scope` cross-task drift).
    let mut shared_snap = snap.clone();
    shared_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id.as_str() == "task:T3")
        .unwrap()
        .scope = vec!["crates/disjoint/**".to_owned()];
    let c3_shared = admit_claim(&shared_snap, &profile, &obs, &claim_t3_shared).unwrap();
    apply_claim_in_memory(&mut shared_snap, &c3_shared);
    let t1_build = shared_snap
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "task:T1:build")
        .unwrap();
    let t3_build = shared_snap
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "task:T3:build")
        .unwrap();
    assert_eq!(
        acdd_state::machine::gate::membrane::effective_scope_mode(&shared_snap, t1_build),
        acdd_state::machine::gate::membrane::ScopeMode::Strict
    );
    assert_eq!(
        acdd_state::machine::gate::membrane::effective_scope_mode(&shared_snap, t3_build),
        acdd_state::machine::gate::membrane::ScopeMode::Strict
    );

    // `in_place` permits concurrent `save: none` siblings in the same `swarm:` container,
    // while rejecting unrelated active nodes outside any shared `parallel`/`swarm` container.
    let (mut ip_profile, mut ip_snap) =
        RunHarness::build_machine_sample_graph(IsolationMode::InPlace, false);
    let ip_claim_t1 = ClaimInput {
        worktree: "/repo".to_owned(),
        branch: None,
        ..claim_t1
    };
    let d_ip = admit_claim(&ip_snap, &ip_profile, &obs, &ip_claim_t1).unwrap();
    apply_claim_in_memory(&mut ip_snap, &d_ip);
    let ip_claim_t3 = ClaimInput {
        worktree: "/repo".to_owned(),
        branch: None,
        ..claim_t3
    };
    assert!(
        admit_claim(&ip_snap, &ip_profile, &obs, &ip_claim_t3).is_ok(),
        "concurrent save:none swarm sibling must be admitted in_place"
    );
    ip_profile
        .gates
        .insert(0, MachineGateDef::minimal(GateId::new("audit").unwrap()));
    ip_snap.nodes.insert(
        0,
        GateNodeRecord {
            run_id: ip_snap.run.run_id.clone(),
            node_id: acdd_core::contracts::ids::NodeId::new("root:audit").unwrap(),
            parent_id: None,
            kind: NodeKind::Gate,
            task_ref: None,
            gate_id: acdd_core::contracts::ids::NodeGateId::new("audit").unwrap(),
            seq_order: 0,
            status: NodeStatus::Ready,
            node_version: 1,
            isolation: IsolationMode::InPlace,
            attempt: 0,
            cycle_count: 0,
            max_attempts: 1,
            claim_revision: 0,
            contract_revision: 1,
            worker_id: None,
            session_fingerprint: None,
            branch: None,
            worktree: None,
            baseline_commit: None,
            claim_tree: None,
            accepted_tree: None,
            accepted_definition_digest: None,
            tags: Vec::new(),
            invariants: Default::default(),
            scope: Vec::new(),
            extended_scope: Vec::new(),
            active_span_id: None,
            last_session_id: None,
            reuse_count: 0,
            last_context_tokens: None,
        },
    );
    let ip_claim_audit = ClaimInput {
        node_cursor: NodeCursor::root(vec![g("audit")]).unwrap(),
        worktree: "/repo".to_owned(),
        branch: None,
        ..ip_claim_t1
    };
    assert_eq!(
        admit_claim(&ip_snap, &ip_profile, &obs, &ip_claim_audit)
            .unwrap_err()
            .code,
        ErrorCode::TaskAlreadyClaimed
    );

    // Pre-task barrier error names the exact pending pre-task gate cursor and suggests claiming it next.
    let (pre_profile, pre_snap) =
        RunHarness::build_machine_sample_graph(IsolationMode::Worktree, true);
    let pre_err = admit_claim(
        &pre_snap,
        &pre_profile,
        &obs,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
            worker_id: w("worker-1"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: None,
            baseline_commit: None,
            claim_tree: tree('a'),
            span_id: "3344556677889900".parse().expect("valid span id"),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap_err();
    assert_eq!(pre_err.code, ErrorCode::GateVerificationFailed);
    assert!(
        pre_err.message.contains("blueprint_synthesis.synthesize"),
        "expected pending pre-task cursor in error: {}",
        pre_err.message
    );
    assert!(
        pre_err
            .hint
            .as_deref()
            .is_some_and(|h| h.contains("blueprint_synthesis.synthesize")),
        "expected claim hint for pre-task cursor: {:?}",
        pre_err.hint
    );
}

#[test]
fn verify_command_scope_and_mechanical_cycle_guard_matrix() {
    let (profile, mut snap) =
        RunHarness::build_machine_sample_graph(IsolationMode::Worktree, false);
    let t_a = tree('a');
    let obs = obs_with_tree(t_a.clone());

    // Claim T1.build
    let claim = admit_claim(
        &snap,
        &profile,
        &obs,
        &ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
            worker_id: w("builder-1"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: Some("task/T1".to_owned()),
            baseline_commit: Some(commit('1')),
            claim_tree: t_a.clone(),
            span_id: "aaaaaaaaaaaaaaaa".parse().expect("valid span id"),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        },
    )
    .unwrap();
    apply_claim_in_memory(&mut snap, &claim);

    struct CommandCase<'a> {
        label: &'a str,
        exit_code: Option<i32>,
        timed_out: bool,
        aborted: bool,
        changed: &'a [&'a str],
        exp_trace: TraceStatus,
        exp_err: Option<ErrorCode>,
    }

    let command_cases = [
        CommandCase {
            label: "valid_zero_exit",
            exit_code: Some(0),
            timed_out: false,
            aborted: false,
            changed: &[],
            exp_trace: TraceStatus::Passed,
            exp_err: None,
        },
        CommandCase {
            label: "nonzero_exit_fails",
            exit_code: Some(1),
            timed_out: false,
            aborted: false,
            changed: &[],
            exp_trace: TraceStatus::Failed,
            exp_err: Some(ErrorCode::GateVerificationFailed),
        },
        CommandCase {
            label: "missing_exit_fails",
            exit_code: None,
            timed_out: false,
            aborted: false,
            changed: &[],
            exp_trace: TraceStatus::Failed,
            exp_err: Some(ErrorCode::GateVerificationFailed),
        },
        CommandCase {
            label: "aborted",
            exit_code: None,
            timed_out: false,
            aborted: true,
            changed: &[],
            exp_trace: TraceStatus::Aborted,
            exp_err: Some(ErrorCode::GateVerificationFailed),
        },
        CommandCase {
            label: "timed_out",
            exit_code: None,
            timed_out: true,
            aborted: false,
            changed: &[],
            exp_trace: TraceStatus::TimedOut,
            exp_err: Some(ErrorCode::GateVerificationFailed),
        },
        CommandCase {
            label: "out_of_scope",
            exit_code: Some(0),
            timed_out: false,
            aborted: false,
            changed: &["Cargo.toml"],
            exp_trace: TraceStatus::ScopeViolation,
            exp_err: Some(ErrorCode::OutOfScopeChanges),
        },
    ];

    for case in command_cases {
        let mut case_obs = obs.clone();
        case_obs.changed_paths = case.changed.iter().map(|s| (*s).to_owned()).collect();
        let req = VerifyInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
            worker_id: Some(w("builder-1")),
            claim_revision: Some(1),
            test_target: Some("tests::seam".to_owned()),
            command_id: Some(acdd_core::contracts::ids::CommandId::new("build_check").unwrap()),
            command_line: Some("cargo test tests::seam".to_owned()),
            resolved_commands: vec!["cargo test tests::seam".to_owned()],
            action_id: None,
            index_generation: None,
            live_files_digest: None,
            log_relpath: "logs/t1-build.log".to_owned(),
            started_at: "2026-11-17T09:59:00.000Z".to_owned(),
            exec_obs: VerifyExecutionObservation {
                timed_out: case.timed_out,
                aborted: case.aborted,
                exit_code: case.exit_code,
                stderr_tail: String::new(),
                check_results: Vec::new(),
                action_outcome: None,
                candidate_tree_before: t_a.clone(),
                candidate_tree_after: Some(t_a.clone()),
            },
        };
        let eval = evaluate_verify(&snap, &profile, &case_obs, &req).unwrap();
        assert_eq!(eval.trace_finish.status, case.exp_trace, "{}", case.label);
        assert_eq!(
            eval.outcome.as_ref().err().map(|e| e.code),
            case.exp_err,
            "{}",
            case.label
        );
    }

    // Verify RFC-8785 execution_digest determinism regardless of JSON key order in call_with.
    let d1 = compute_execution_digest(&ExecutionDigestInput {
        contract_revision: 1,
        gate_def_digest: "d".to_owned(),
        admitted_scope: vec!["crates/a/**".to_owned()],
        resolved_commands: vec!["cargo test".to_owned()],
        test_target: Some("tests::seam".to_owned()),
        call_with: json!({"b": 2, "a": 1}),
        checks_params: json!([]),
        index_generation: Some("42".to_owned()),
        live_files_digest: Some("deadbeef".to_owned()),
    })
    .unwrap();
    let d2 = compute_execution_digest(&ExecutionDigestInput {
        contract_revision: 1,
        gate_def_digest: "d".to_owned(),
        admitted_scope: vec!["crates/a/**".to_owned()],
        resolved_commands: vec!["cargo test".to_owned()],
        test_target: Some("tests::seam".to_owned()),
        call_with: json!({"a": 1, "b": 2}),
        checks_params: json!([]),
        index_generation: Some("42".to_owned()),
        live_files_digest: Some("deadbeef".to_owned()),
    })
    .unwrap();
    assert_eq!(d1, d2);

    // Mechanical root gate `verify -> polish` increments `root_cycle_count` and escalates at `max_attempts = 3`.
    let mut root_snap = snap.clone();
    for n in &mut root_snap.nodes {
        if n.task_ref.is_some() {
            n.status = NodeStatus::Completed;
        }
    }
    root_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id.as_str() == "root:verify")
        .unwrap()
        .status = NodeStatus::Ready;
    for cycle in 1..=3u32 {
        let c_v = admit_claim(
            &root_snap,
            &profile,
            &obs,
            &ClaimInput {
                node_cursor: NodeCursor::root(vec![g("verify")]).unwrap(),
                worker_id: w("mech"),
                session_fingerprint: None,
                worktree: "/repo/.worktrees/AC-100".to_owned(),
                branch: Some("milestone/AC-100".to_owned()),
                baseline_commit: Some(commit('1')),
                claim_tree: t_a.clone(),
                span_id: format!("ddddddddddddddd{cycle}")
                    .parse()
                    .expect("valid span id"),
                force: false,
                steal_remote: false,
                previous_local_pid_alive: None,
            },
        )
        .unwrap();
        apply_claim_in_memory(&mut root_snap, &c_v);
        let ev = evaluate_verify(
            &root_snap,
            &profile,
            &obs,
            &VerifyInput {
                node_cursor: NodeCursor::root(vec![g("verify")]).unwrap(),
                worker_id: None,
                claim_revision: None,
                test_target: None,
                command_id: Some(acdd_core::contracts::ids::CommandId::new("verify_all").unwrap()),
                command_line: Some("cargo test".to_owned()),
                resolved_commands: vec!["cargo test".to_owned()],
                action_id: None,
                index_generation: None,
                live_files_digest: None,
                log_relpath: "logs/verify.log".to_owned(),
                started_at: "2026-11-17T09:59:00.000Z".to_owned(),
                exec_obs: VerifyExecutionObservation {
                    timed_out: false,
                    aborted: false,
                    exit_code: Some(1),
                    stderr_tail: String::new(),
                    check_results: Vec::new(),
                    action_outcome: None,
                    candidate_tree_before: t_a.clone(),
                    candidate_tree_after: Some(t_a.clone()),
                },
            },
        )
        .unwrap();
        record_verify_in_memory(&mut root_snap, &ev);
        assert_eq!(root_snap.run.root_cycle_count, cycle);
        let v_node = root_snap
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:verify")
            .unwrap();
        if cycle < 3 {
            assert_eq!(v_node.status, NodeStatus::Pending);
            assert_eq!(
                root_snap
                    .nodes
                    .iter()
                    .find(|n| n.node_id.as_str() == "root:polish")
                    .unwrap()
                    .status,
                NodeStatus::Ready
            );
            // Reset polish -> verify Ready for next cycle test
            root_snap
                .nodes
                .iter_mut()
                .find(|n| n.node_id.as_str() == "root:polish")
                .unwrap()
                .status = NodeStatus::Pending;
            root_snap
                .nodes
                .iter_mut()
                .find(|n| n.node_id.as_str() == "root:verify")
                .unwrap()
                .status = NodeStatus::Ready;
        } else {
            assert_eq!(v_node.status, NodeStatus::Escalated);
        }
    }

    // MutatingActionUncertainOutcome check
    let mut call_profile = profile.clone();
    let vgate = &mut call_profile.gates[2];
    vgate.proof = MachineProofKind::Call;
    vgate.call = Some("http.deploy".to_owned());
    vgate.command = None;
    let mut call_snap = snap.clone();
    let v_node = call_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id.as_str() == "root:verify")
        .unwrap();
    v_node.status = NodeStatus::InProgress;
    v_node.claim_revision = 1;
    v_node.worker_id = Some(w("deploy-bot"));
    let uncertain = evaluate_verify(
        &call_snap,
        &call_profile,
        &obs,
        &VerifyInput {
            node_cursor: NodeCursor::root(vec![g("verify")]).unwrap(),
            worker_id: Some(w("deploy-bot")),
            claim_revision: Some(1),
            test_target: None,
            command_id: None,
            command_line: None,
            resolved_commands: Vec::new(),
            action_id: Some(acdd_core::contracts::ids::ActionId::new("http.deploy").unwrap()),
            index_generation: None,
            live_files_digest: None,
            log_relpath: "logs/deploy.log".to_owned(),
            started_at: "2026-11-17T09:59:00.000Z".to_owned(),
            exec_obs: VerifyExecutionObservation {
                timed_out: false,
                aborted: false,
                exit_code: None,
                stderr_tail: String::new(),
                check_results: vec![CheckResultRecord {
                    domain: "http".to_owned(),
                    check: "health".to_owned(),
                    passed: true,
                    summary: "ok".to_owned(),
                    diagnostics: Vec::new(),
                    execution_digest_salt: None,
                }],
                action_outcome: Some(ActionExecutionOutcome::UncertainCrash),
                candidate_tree_before: t_a.clone(),
                candidate_tree_after: Some(t_a),
            },
        },
    )
    .unwrap();
    assert_eq!(uncertain.trace_finish.status, TraceStatus::Aborted);
    assert_eq!(
        uncertain.outcome.unwrap_err().code,
        ErrorCode::MutatingActionUncertainOutcome
    );
    assert!(uncertain.failure_transition.is_none());
}

#[test]
fn parallel_task_sibling_claim_scope_and_concurrency_matrix() {
    use acdd_core::GateMode;
    use acdd_state::machine::inputs::{MachineFailRouting, MachineGateDef, MachineProofKind};
    use acdd_state::workflow::schema::SaveOptions;
    use acdd_state::workflow::SavePolicy;

    let build_parallel_snap = |isolation: IsolationMode,
                               review_max_conc: Option<usize>,
                               mut_max_conc: Option<usize>| {
        let (mut profile, _) = RunHarness::build_machine_sample_graph(isolation, false);
        let review_par = MachineGateDef {
            mode: GateMode::Parallel,
            max_concurrency: review_max_conc,
            pass: Some("mut_par".to_owned()),
            children: vec![
                MachineGateDef {
                    agent: Some("independent_reviewer".to_owned()),
                    proof: MachineProofKind::CustomSchema("review".to_owned()),
                    contours: vec!["paths".to_owned()],
                    save: SavePolicy::Readonly(SaveOptions::default()),
                    ..MachineGateDef::minimal(g("impl_review"))
                },
                MachineGateDef {
                    agent: Some("independent_reviewer".to_owned()),
                    proof: MachineProofKind::CustomSchema("review".to_owned()),
                    contours: vec!["claims".to_owned()],
                    save: SavePolicy::Readonly(SaveOptions::default()),
                    ..MachineGateDef::minimal(g("arch_review"))
                },
            ],
            ..MachineGateDef::minimal(g("review"))
        };
        let mut_par = MachineGateDef {
            mode: GateMode::Parallel,
            max_concurrency: mut_max_conc,
            pass: Some("deliver".to_owned()),
            children: vec![
                MachineGateDef {
                    agent: Some("builder".to_owned()),
                    save: SavePolicy::Commit(SaveOptions::default()),
                    ..MachineGateDef::minimal(g("branch_a"))
                },
                MachineGateDef {
                    agent: Some("builder".to_owned()),
                    save: SavePolicy::Snapshot(SaveOptions::default()),
                    ..MachineGateDef::minimal(g("branch_b"))
                },
            ],
            ..MachineGateDef::minimal(g("mut_par"))
        };
        let build = MachineGateDef {
            agent: Some("builder".to_owned()),
            proof: MachineProofKind::Command,
            command: Some("build_check".to_owned()),
            pass: Some("review".to_owned()),
            save: SavePolicy::None,
            ..MachineGateDef::minimal(g("build"))
        };
        let deliver = MachineGateDef {
            agent: Some("independent_reviewer".to_owned()),
            fail: Some(MachineFailRouting::Scalar("build".to_owned())),
            save: SavePolicy::None,
            ..MachineGateDef::minimal(g("deliver"))
        };
        profile.gates[0].swarm.as_mut().unwrap().gates = vec![build, review_par, mut_par, deliver];

        let run_id = RunId::new("run-par-claim").unwrap();
        let input = BuildGraphInput {
            run_id: run_id.clone(),
            run_name: RunName::new("AC-PAR").unwrap(),
            collection: None,
            workspace: "/repo".to_owned(),
            spec_path: None,
            is_ephemeral: true,
            target_base: None,
            target_base_commit: None,
            branch: None,
            worktree: (isolation == IsolationMode::Worktree)
                .then(|| "/repo/.worktrees/AC-PAR".to_owned()),
            trace_id: "0123456789abcdef0123456789abcdef"
                .parse()
                .expect("valid trace id"),
            created_at: "2026-11-17T09:00:00.000Z".to_owned(),
            spec: MachineSpecInput {
                tasks: vec![
                    make_task("T1", &["code"], &["crates/a/**"], &[], &run_id),
                    make_task("T3", &["code"], &["crates/a/sub/**"], &[], &run_id),
                ],
                spec_digest: "ephemeral".to_owned(),
            },
        };
        let mut snap = build_initial_run_graph(&profile, &input).unwrap();
        // Advance T1 past `build` so `review` parallel container is active.
        for (nid, status) in [
            ("task:T1", NodeStatus::InProgress),
            ("task:T1:build", NodeStatus::Completed),
            ("task:T1:review", NodeStatus::Ready),
            ("task:T1:review.impl_review", NodeStatus::Ready),
            ("task:T1:review.arch_review", NodeStatus::Ready),
        ] {
            snap.nodes
                .iter_mut()
                .find(|n| n.node_id.as_str() == nid)
                .unwrap()
                .status = status;
        }
        snap.nodes
            .iter_mut()
            .find(|n| n.node_id.as_str() == "task:T1")
            .unwrap()
            .claim_revision = 1;
        (profile, snap)
    };

    let obs = obs_with_tree(tree('a'));
    let mk_claim = |cursor: NodeCursor, worker: &str, wt: &str| ClaimInput {
        node_cursor: cursor,
        worker_id: w(worker),
        session_fingerprint: None,
        worktree: wt.to_owned(),
        branch: Some("task/T1".to_owned()),
        baseline_commit: Some(commit('1')),
        claim_tree: tree('a'),
        span_id: "0011223344556677".parse().expect("valid span id"),
        force: false,
        steal_remote: false,
        previous_local_pid_alive: None,
    };

    // 1. Worktree: SavePolicy::Readonly siblings inside the same `mode: parallel` container claim concurrently.
    let (wt_profile, mut wt_snap) = build_parallel_snap(IsolationMode::Worktree, None, None);
    let c_impl = admit_claim(
        &wt_snap,
        &wt_profile,
        &obs,
        &mk_claim(
            NodeCursor::task(t("T1"), vec![g("review"), g("impl_review")]),
            "rev-1",
            "/repo/.worktrees/T1",
        ),
    )
    .expect("first readonly parallel sibling claims cleanly");
    apply_claim_in_memory(&mut wt_snap, &c_impl);

    let sibling_matrix = [
        (
            "same_worktree_readonly_sibling",
            NodeCursor::task(t("T1"), vec![g("review"), g("arch_review")]),
            "rev-2",
            "/repo/.worktrees/T1",
            Ok(()),
        ),
        (
            "distinct_task_readonly_same_worktree_blocked",
            NodeCursor::task(t("T3"), vec![g("review"), g("impl_review")]),
            "rev-3",
            "/repo/.worktrees/T1",
            Err(ErrorCode::TaskScopeConflict),
        ),
    ];
    for (label, cursor, worker, wt, expected) in sibling_matrix {
        let mut check_snap = wt_snap.clone();
        if cursor.to_string().starts_with("T3") {
            check_snap
                .nodes
                .iter_mut()
                .find(|n| n.node_id.as_str() == "task:T3:review.impl_review")
                .unwrap()
                .status = NodeStatus::Ready;
        }
        let res = admit_claim(
            &check_snap,
            &wt_profile,
            &obs,
            &mk_claim(cursor, worker, wt),
        );
        match expected {
            Ok(()) => assert!(res.is_ok(), "{label}: unexpected err {:?}", res.err()),
            Err(code) => assert_eq!(res.unwrap_err().code, code, "{label}"),
        }
    }

    // 2. Mutating parallel siblings (`save: commit` / `save: snapshot`) with overlapping scopes
    //    must still fail with TASK_SCOPE_CONFLICT in the same worktree, while distinct worktrees pass.
    let (mut_profile, mut mut_snap) = build_parallel_snap(IsolationMode::Worktree, None, None);
    for (nid, status) in [
        ("task:T1:review", NodeStatus::Completed),
        ("task:T1:review.impl_review", NodeStatus::Completed),
        ("task:T1:review.arch_review", NodeStatus::Completed),
        ("task:T1:mut_par", NodeStatus::Ready),
        ("task:T1:mut_par.branch_a", NodeStatus::Ready),
        ("task:T1:mut_par.branch_b", NodeStatus::Ready),
    ] {
        mut_snap
            .nodes
            .iter_mut()
            .find(|n| n.node_id.as_str() == nid)
            .unwrap()
            .status = status;
    }
    let c_mut_a = admit_claim(
        &mut_snap,
        &mut_profile,
        &obs,
        &mk_claim(
            NodeCursor::task(t("T1"), vec![g("mut_par"), g("branch_a")]),
            "mut-1",
            "/repo/.worktrees/T1",
        ),
    )
    .expect("first mutating branch claims cleanly");
    apply_claim_in_memory(&mut mut_snap, &c_mut_a);
    assert_eq!(
        admit_claim(
            &mut_snap,
            &mut_profile,
            &obs,
            &mk_claim(
                NodeCursor::task(t("T1"), vec![g("mut_par"), g("branch_b")]),
                "mut-2",
                "/repo/.worktrees/T1",
            ),
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskScopeConflict
    );
    assert!(
        admit_claim(
            &mut_snap,
            &mut_profile,
            &obs,
            &mk_claim(
                NodeCursor::task(t("T1"), vec![g("mut_par"), g("branch_b")]),
                "mut-2",
                "/repo/.worktrees/T1-b",
            ),
        )
        .is_ok(),
        "mutating parallel sibling in distinct worktree must succeed"
    );

    // 3. `max_concurrency: 1` still rejects excess sibling claims with TaskAlreadyClaimed.
    let (cap_profile, mut cap_snap) = build_parallel_snap(IsolationMode::Worktree, Some(1), None);
    let c_cap = admit_claim(
        &cap_snap,
        &cap_profile,
        &obs,
        &mk_claim(
            NodeCursor::task(t("T1"), vec![g("review"), g("impl_review")]),
            "cap-1",
            "/repo/.worktrees/T1",
        ),
    )
    .unwrap();
    apply_claim_in_memory(&mut cap_snap, &c_cap);
    assert_eq!(
        admit_claim(
            &cap_snap,
            &cap_profile,
            &obs,
            &mk_claim(
                NodeCursor::task(t("T1"), vec![g("review"), g("arch_review")]),
                "cap-2",
                "/repo/.worktrees/T1",
            ),
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskAlreadyClaimed
    );

    // 4. `InPlace`: parallel `SavePolicy::Readonly` siblings claim concurrently, while unrelated
    //    gates outside the parallel container fail with TaskAlreadyClaimed.
    let (mut ip_profile, mut ip_snap) = build_parallel_snap(IsolationMode::InPlace, None, None);
    ip_profile
        .gates
        .insert(0, MachineGateDef::minimal(g("audit")));
    ip_snap.nodes.insert(
        0,
        GateNodeRecord {
            run_id: ip_snap.run.run_id.clone(),
            node_id: acdd_core::contracts::ids::NodeId::new("root:audit").unwrap(),
            parent_id: None,
            kind: NodeKind::Gate,
            task_ref: None,
            gate_id: acdd_core::contracts::ids::NodeGateId::new("audit").unwrap(),
            seq_order: 0,
            status: NodeStatus::Ready,
            node_version: 1,
            isolation: IsolationMode::InPlace,
            attempt: 0,
            cycle_count: 0,
            max_attempts: 1,
            claim_revision: 0,
            contract_revision: 1,
            worker_id: None,
            session_fingerprint: None,
            branch: None,
            worktree: None,
            baseline_commit: None,
            claim_tree: None,
            accepted_tree: None,
            accepted_definition_digest: None,
            tags: Vec::new(),
            invariants: Default::default(),
            scope: Vec::new(),
            extended_scope: Vec::new(),
            active_span_id: None,
            last_session_id: None,
            reuse_count: 0,
            last_context_tokens: None,
        },
    );
    let c_ip_impl = admit_claim(
        &ip_snap,
        &ip_profile,
        &obs,
        &mk_claim(
            NodeCursor::task(t("T1"), vec![g("review"), g("impl_review")]),
            "ip-1",
            "/repo",
        ),
    )
    .unwrap();
    apply_claim_in_memory(&mut ip_snap, &c_ip_impl);
    assert!(
        admit_claim(
            &ip_snap,
            &ip_profile,
            &obs,
            &mk_claim(
                NodeCursor::task(t("T1"), vec![g("review"), g("arch_review")]),
                "ip-2",
                "/repo",
            ),
        )
        .is_ok(),
        "in_place readonly parallel sibling must claim concurrently"
    );
    assert_eq!(
        admit_claim(
            &ip_snap,
            &ip_profile,
            &obs,
            &mk_claim(NodeCursor::root(vec![g("audit")]).unwrap(), "ip-3", "/repo"),
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskAlreadyClaimed
    );

    // 5. `InPlace` commit-neutralized branches (`SavePolicy::Readonly` + `mutates_workspace: true`)
    //    must still enforce `TaskScopeConflict` on overlapping parallel siblings.
    let (mut ip_mut_profile, mut ip_mut_snap) =
        build_parallel_snap(IsolationMode::InPlace, None, None);
    let mut_par_gate = ip_mut_profile.gates[0]
        .swarm
        .as_mut()
        .unwrap()
        .gates
        .iter_mut()
        .find(|gate| gate.id.as_str() == "mut_par")
        .unwrap();
    for child in &mut mut_par_gate.children {
        child.save = SavePolicy::Readonly(SaveOptions::default());
        child.mutates_workspace = true;
    }
    for (nid, status) in [
        ("task:T1:build", NodeStatus::Completed),
        ("task:T1:review", NodeStatus::Completed),
        ("task:T1:review.impl_review", NodeStatus::Completed),
        ("task:T1:review.arch_review", NodeStatus::Completed),
        ("task:T1:mut_par", NodeStatus::Ready),
        ("task:T1:mut_par.branch_a", NodeStatus::Ready),
        ("task:T1:mut_par.branch_b", NodeStatus::Ready),
    ] {
        ip_mut_snap
            .nodes
            .iter_mut()
            .find(|n| n.node_id.as_str() == nid)
            .unwrap()
            .status = status;
    }
    let c_ip_mut_a = admit_claim(
        &ip_mut_snap,
        &ip_mut_profile,
        &obs,
        &mk_claim(
            NodeCursor::task(t("T1"), vec![g("mut_par"), g("branch_a")]),
            "ip-mut-1",
            "/repo",
        ),
    )
    .expect("first in_place commit-neutralized branch claims cleanly");
    apply_claim_in_memory(&mut ip_mut_snap, &c_ip_mut_a);
    assert_eq!(
        admit_claim(
            &ip_mut_snap,
            &ip_mut_profile,
            &obs,
            &mk_claim(
                NodeCursor::task(t("T1"), vec![g("mut_par"), g("branch_b")]),
                "ip-mut-2",
                "/repo",
            ),
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskScopeConflict
    );
}

#[test]
fn ac06_error_propagation_matrix() {
    let (profile, mut snap) = RunHarness::build_machine_sample_graph(IsolationMode::Worktree, true);
    let obs = ValidatedObservations::default();
    // Corrupt stored workflow JSON fails schedule instead of silently returning empty profile.
    snap.run.profile_json = "{not-valid-workflow".to_owned();
    let err = compute_schedule_with_specs(&snap, &obs, None).unwrap_err();
    assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
    assert!(
        err.message.contains(snap.run.run_id.as_str()),
        "expected run id in error message, got: {}",
        err.message
    );
    // Shard root whose parent_id points to a missing enclosing swarm container fails closed.
    let mut bad_parent_snap = snap.clone();
    let shard_node = bad_parent_snap
        .nodes
        .iter_mut()
        .find(|n| n.is_shard_root())
        .expect("sample graph has shard root");
    shard_node.parent_id =
        Some(acdd_core::contracts::ids::NodeId::new("missing-swarm-parent").unwrap());
    let child_gate = bad_parent_snap
        .nodes
        .iter()
        .find(|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some("task:T1"))
        .expect("sample graph has child gate")
        .clone();
    let err = acdd_state::machine::graph::resolve_gate_def_in_snapshot(
        &bad_parent_snap,
        &profile,
        &child_gate,
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
    assert!(
        err.message.contains("missing-swarm-parent"),
        "expected missing parent id in error message, got: {}",
        err.message
    );
    // Precompleted linear sibling with unresolvable gate definition fails gate_closes_container.
    let (_, mut bad_sib_snap) =
        RunHarness::build_machine_sample_graph(IsolationMode::Worktree, true);
    let mut t1_children: Vec<_> = bad_sib_snap
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.parent_id.as_ref().map(|p| p.as_str()) == Some("task:T1"))
        .map(|(i, n)| (i, n.seq_order))
        .collect();
    t1_children.sort_by_key(|&(_, seq)| seq);
    let (first_idx, sib_idx) = (t1_children[0].0, t1_children[1].0);
    let first_gate = bad_sib_snap.nodes[first_idx].clone();
    let mut first_def = acdd_state::machine::graph::resolve_gate_def_in_snapshot(
        &bad_sib_snap,
        &profile,
        &first_gate,
    )
    .expect("first gate resolves")
    .clone();
    first_def.pass = None;
    first_def.save = acdd_state::workflow::SavePolicy::None;
    let sib = &mut bad_sib_snap.nodes[sib_idx];
    sib.status = NodeStatus::Completed;
    sib.claim_revision = 0;
    sib.accepted_tree = None;
    sib.node_id = acdd_core::contracts::ids::NodeId::new("task:T1:missing-sibling-gate").unwrap();
    sib.gate_id = acdd_core::contracts::ids::NodeGateId::new("missing-sibling-gate").unwrap();
    let err = profile
        .gate_closes_container(&bad_sib_snap, &first_gate, &first_def)
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
    assert!(
        err.message.contains("missing-sibling-gate"),
        "expected missing sibling gate id in error message, got: {}",
        err.message
    );
    // R5-01: Earlier cancelled removed sibling gate is skipped during recovery classification.
    let (_, mut cancelled_snap) =
        RunHarness::build_machine_sample_graph(IsolationMode::Worktree, true);
    let mut removed = first_gate.clone();
    removed.node_id =
        acdd_core::contracts::ids::NodeId::new("task:T1:removed-earlier-gate").unwrap();
    removed.gate_id = acdd_core::contracts::ids::NodeGateId::new("removed-earlier-gate").unwrap();
    removed.status = NodeStatus::Cancelled;
    removed.seq_order = first_gate.seq_order - 1;
    cancelled_snap.nodes.push(removed);
    assert!(!profile
        .gate_closes_container(&cancelled_snap, &first_gate, &first_def)
        .expect("cancelled removed sibling is skipped"));
    // R5-02: Task gate with present dangling parent_id fails gate_closes_container.
    let mut dangling = first_gate.clone();
    dangling.parent_id =
        Some(acdd_core::contracts::ids::NodeId::new("missing-parent-container").unwrap());
    let err = profile
        .gate_closes_container(&bad_sib_snap, &dangling, &first_def)
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
    assert!(err.message.contains("missing-parent-container"));
}

#[test]
fn triage_reject_reactivates_parallel_container_respecting_max_concurrency() {
    use acdd_core::contracts::ids::GateId;
    use acdd_core::GateMode;
    use acdd_state::machine::inputs::SubmitEvaluation;
    use acdd_state::machine::inputs::{MachineFailRouting, MachineGateDef, MachineProofKind};
    use acdd_state::machine::submit::evaluate_submit;
    use acdd_state::types::{
        ClaimOutcome, FindingItem, GateClaimRecord, RejectionFindings, SubmitAction,
    };
    use acdd_state::workflow::SavePolicy;

    let (mut profile, _) = RunHarness::build_machine_sample_graph(IsolationMode::InPlace, false);
    profile.gates = vec![
        MachineGateDef {
            mode: GateMode::Parallel,
            max_concurrency: Some(2),
            pass: Some("triage".to_owned()),
            children: ["m", "d", "s", "a"]
                .into_iter()
                .map(|id| MachineGateDef {
                    agent: Some("auditor".to_owned()),
                    save: SavePolicy::None,
                    ..MachineGateDef::minimal(GateId::new(id).unwrap())
                })
                .collect(),
            ..MachineGateDef::minimal(GateId::new("audit").unwrap())
        },
        MachineGateDef {
            agent: Some("independent_reviewer".to_owned()),
            proof: MachineProofKind::None,
            fail: Some(MachineFailRouting::Scalar("audit".to_owned())),
            max_attempts: 3,
            save: SavePolicy::None,
            ..MachineGateDef::minimal(GateId::new("triage").unwrap())
        },
    ];

    let run_id = RunId::new("run-par-reject").unwrap();
    let t_oid = TreeOid::new("a".repeat(40)).unwrap();
    let mut snap = build_initial_run_graph(
        &profile,
        &BuildGraphInput {
            run_id: run_id.clone(),
            run_name: RunName::new("AC-PAR-REJ").unwrap(),
            collection: None,
            workspace: "/repo".to_owned(),
            spec_path: None,
            is_ephemeral: true,
            target_base: None,
            target_base_commit: None,
            branch: None,
            worktree: None,
            trace_id: "0123456789abcdef0123456789abcdef".parse().unwrap(),
            created_at: "2026-12-25T00:00:00Z".to_owned(),
            spec: MachineSpecInput {
                tasks: Vec::new(),
                spec_digest: "d".to_owned(),
            },
        },
    )
    .unwrap();

    for (id, status) in [
        ("root:audit", NodeStatus::Completed),
        ("root:audit.m", NodeStatus::Completed),
        ("root:audit.d", NodeStatus::Completed),
        ("root:audit.s", NodeStatus::Completed),
        ("root:audit.a", NodeStatus::Completed),
        ("root:triage", NodeStatus::InProgress),
    ] {
        let node = snap
            .nodes
            .iter_mut()
            .find(|n| n.node_id.as_str() == id)
            .unwrap();
        node.status = status;
        node.claim_revision = 1;
        if id == "root:triage" {
            node.worker_id = Some(WorkerId::new("w-triage").unwrap());
            node.claim_tree = Some(t_oid.clone());
        }
    }
    snap.claims.push(GateClaimRecord {
        claim_id: Some(1),
        run_id,
        node_id: acdd_core::contracts::ids::NodeId::new("root:triage").unwrap(),
        claim_revision: 1,
        worker_id: WorkerId::new("w-triage").unwrap(),
        session_fingerprint: None,
        worktree: "/repo".to_owned(),
        span_id: "0123456789abcdef".parse().unwrap(),
        claim_tree: t_oid.clone(),
        claimed_at: "2026-12-25T00:00:01Z".to_owned(),
        ended_at: None,
        outcome: ClaimOutcome::Active,
    });

    let obs = obs_with_tree(t_oid);
    let plan = match evaluate_submit(
        &snap,
        &profile,
        &obs,
        &SubmitInput {
            node_cursor: NodeCursor::root(vec![GateId::new("triage").unwrap()]).unwrap(),
            action: SubmitAction::Reject,
            worker_id: WorkerId::new("w-triage").unwrap(),
            claim_revision: Some(1),
            expected_execution_digest: None,
            rejection_findings: Some(RejectionFindings {
                summary: "need deeper audit proof".to_owned(),
                kind: acdd_state::types::RejectionKind::defect(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: acdd_state::types::FindingSeverity::High,
                    path: None,
                    message: "missing trace".to_owned(),
                    remediation: "re-run audit".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            snapshot_commit: None,
            summary: None,
        },
    )
    .expect("triage reject back to parallel container must succeed")
    {
        SubmitEvaluation::Apply(p) => p,
        other => panic!("expected Apply, got {other:?}"),
    };

    let status_of = |id: &str| {
        plan.node_patches
            .iter()
            .rev()
            .find(|p| p.node_id.as_str() == id)
            .map(|p| p.new_status)
            .unwrap_or_else(|| panic!("missing patch for {id}: {:?}", plan.node_patches))
    };
    assert_eq!(status_of("root:audit"), NodeStatus::Ready);
    assert_eq!(status_of("root:audit.m"), NodeStatus::Ready);
    assert_eq!(status_of("root:audit.d"), NodeStatus::Ready);
    assert_eq!(status_of("root:audit.s"), NodeStatus::Pending);
    assert_eq!(status_of("root:audit.a"), NodeStatus::Pending);
    assert_eq!(status_of("root:triage"), NodeStatus::Pending);
}
