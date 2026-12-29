use super::helpers::*;
use acdd_core::contracts::ids::NodeCursor;
use acdd_core::errors::ErrorCode;
use acdd_core::spec::SubtaskStatus;
use acdd_state::machine::graph::is_post_task_root_node;
use acdd_state::machine::schedule::{compute_schedule_with_specs, task_dependencies_satisfied};
use acdd_state::types::{IsolationMode, NodeKind, NodeStatus, TaskDependencyRecord};

fn plan_sync(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &SyncInput,
) -> Result<SyncPlan, acdd_core::errors::AcddError> {
    let TransitionOutcome::Sync(plan) = evaluate_transition(
        snapshot,
        profile,
        obs,
        &TransitionInput::Sync(input.clone()),
    )?
    else {
        unreachable!("Sync input must yield TransitionOutcome::Sync");
    };
    Ok(*plan)
}

fn plan_extend_scope(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    input: &ExtendScopeInput,
) -> Result<TransitionPlan, acdd_core::errors::AcddError> {
    let TransitionOutcome::Plan(plan) = evaluate_transition(
        snapshot,
        profile,
        &ValidatedObservations::default(),
        &TransitionInput::ExtendScope(input.clone()),
    )?
    else {
        unreachable!("ExtendScope input must yield TransitionOutcome::Plan");
    };
    Ok(*plan)
}

fn plan_reopen(
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    input: &ReopenInput,
) -> Result<TransitionPlan, acdd_core::errors::AcddError> {
    let (dummy_profile, _) = RunHarness::build_machine_sample_graph(IsolationMode::Worktree, true);
    let TransitionOutcome::Plan(plan) = evaluate_transition(
        snapshot,
        &dummy_profile,
        obs,
        &TransitionInput::Reopen(input.clone()),
    )?
    else {
        unreachable!("Reopen input must yield TransitionOutcome::Plan");
    };
    Ok(*plan)
}

const OWNERS: &[&str] = &["crates/", "docs/"];

type Fixture = (MachineProfileInput, RunGraphSnapshot, ValidatedObservations);

/// Worktree sample graph after `blueprint_synthesis` completed with a `tasks:` fan-out artifact,
/// T1/T3 `Ready` and T2 pending behind T1.
fn blueprint_done_fixture() -> Fixture {
    let (profile, mut snap) = RunHarness::build_machine_sample_graph(IsolationMode::Worktree, true);
    set_nodes_status(
        &mut snap,
        &[
            "root:blueprint_synthesis.synthesize",
            "root:blueprint_synthesis.review",
            "root:blueprint_synthesis",
        ],
        NodeStatus::Completed,
    );
    snap.artifacts.push(acdd_state::types::GateArtifactRecord {
        run_id: snap.run.run_id.clone(),
        node_id: acdd_core::contracts::ids::NodeId::new("root:blueprint_synthesis.synthesize")
            .unwrap(),
        claim_revision: 1,
        kind: ArtifactKind::Proof,
        payload_json: r#"{"tasks":{"T1":{}}}"#.to_owned(),
        snapshot_commit: None,
        created_at: "2026-11-17T09:10:00.000Z".to_owned(),
    });
    set_nodes_status(
        &mut snap,
        &["task:T1", "task:T1:build", "task:T3", "task:T3:build"],
        NodeStatus::Ready,
    );
    (profile, snap, obs_with_tree(tree('a')))
}

/// Spec with T1..T4 where T2 depends on `t2_deps`; T1's subtask is reset to Pending without evidence.
fn spec_t1_to_t4(run_id: &RunId, digest: &str, t2_deps: &[&str]) -> MachineSpecInput {
    let mut spec = MachineSpecInput {
        tasks: vec![
            make_task("T1", &["code"], &["crates/a/**"], &[], run_id),
            make_task("T2", &["code"], &["crates/b/**"], t2_deps, run_id),
            make_task("T3", &["docs"], &["docs/guide/**"], &[], run_id),
            make_task("T4", &["docs"], &["docs/extra/**"], &[], run_id),
        ],
        spec_digest: digest.to_owned(),
    };
    spec.tasks[0].subtasks[0].status = SubtaskStatus::Pending;
    spec.tasks[0].subtasks[0].evidence = None;
    spec
}

fn build_claim(task: &str, worker: &str, span: &str) -> ClaimInput {
    ClaimInput {
        branch: None,
        baseline_commit: None,
        ..task_claim_input(task, "build", worker, span)
    }
}

fn extend_t1(
    snap: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    path: &str,
    owners: &[&str],
) -> Result<TransitionPlan, acdd_core::errors::AcddError> {
    plan_extend_scope(
        snap,
        profile,
        &ExtendScopeInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
            paths: vec![path.to_owned()],
            reason: "scope matrix".to_owned(),
            worker_id: Some(w("w1")),
            owners: owners.iter().map(|o| (*o).to_owned()).collect(),
        },
    )
}

/// `blueprint_done_fixture` with T1.build claimed by `w1`.
fn t1_claimed_fixture() -> Fixture {
    let (profile, mut snap, obs) = blueprint_done_fixture();
    claim_and_apply(
        &mut snap,
        &profile,
        &obs,
        &build_claim("T1", "w1", "aaaaaaaaaaaaaaaa"),
    );
    (profile, snap, obs)
}

/// T1.build claimed and extended with `crates/shared/**`, T3.build claimed by `w3`.
fn scope_extended_fixture() -> Fixture {
    let (profile, mut snap, obs) = t1_claimed_fixture();
    let ext_ok = extend_t1(&snap, &profile, "crates/shared/**", OWNERS).unwrap();
    apply_plan_in_memory(&mut snap, &ext_ok);
    claim_and_apply(
        &mut snap,
        &profile,
        &obs,
        &build_claim("T3", "w3", "bbbbbbbbbbbbbbbb"),
    );
    (profile, snap, obs)
}

fn root_polish_extend(
    snap: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    cursor: NodeCursor,
    path: &str,
    reason: &str,
) -> Result<TransitionPlan, acdd_core::errors::AcddError> {
    plan_extend_scope(
        snap,
        profile,
        &ExtendScopeInput {
            node_cursor: cursor,
            paths: vec![path.to_owned()],
            reason: reason.to_owned(),
            worker_id: None,
            owners: Vec::new(),
        },
    )
}

fn reopen_t1(
    snap: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    cascade: bool,
    reason: Option<&str>,
) -> Result<TransitionPlan, acdd_core::errors::AcddError> {
    plan_reopen(
        snap,
        obs,
        &ReopenInput {
            node_cursor: NodeCursor::task(t("T1"), vec![]),
            cascade,
            reason: reason.map(str::to_owned),
        },
    )
}

fn complete_t1_with_t2_in_progress(snap: &mut RunGraphSnapshot) {
    find_node_mut(snap, "task:T1").status = NodeStatus::Completed;
    snap.dependencies[0].satisfied = true;
    find_node_mut(snap, "task:T2").status = NodeStatus::InProgress;
}

/// T1 completed, T2 in progress, then T1 reopened with `--cascade` (T2 turns Stale) and
/// T1/T2 carrying overlapping `src/t2.rs` extended scopes.
fn cascade_reopened_fixture() -> Fixture {
    let (profile, mut snap, obs) = scope_extended_fixture();
    complete_t1_with_t2_in_progress(&mut snap);
    let cascade_plan = reopen_t1(&snap, &obs, true, Some("fix T1")).unwrap();
    apply_plan_in_memory(&mut snap, &cascade_plan);
    let shared_entry = acdd_core::spec::ExtendedScopeEntry {
        path: "src/t2.rs".to_owned(),
        reason: "overlap check".to_owned(),
    };
    find_node_mut(&mut snap, "task:T1")
        .extended_scope
        .push(shared_entry);
    let t2_task = find_node_mut(&mut snap, "task:T2");
    t2_task.claim_revision = 1;
    t2_task
        .extended_scope
        .push(acdd_core::spec::ExtendedScopeEntry {
            path: "src/t2.rs".to_owned(),
            reason: "downstream prior claim".to_owned(),
        });
    (profile, snap, obs)
}

/// Reopens `blueprint_synthesis.synthesize` (T3 stays Completed), then plans a `sync` that adds T4,
/// drops the T2 -> T1 edge and rebinds a profile with a new TaskGate `lint` + RootGate `audit`.
fn plan_rebind_sync_after_reopen(
    snap: &mut RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
) -> (SyncPlan, MachineProfileInput) {
    find_node_mut(snap, "task:T3").status = NodeStatus::Completed;
    let reopen_pre = plan_reopen(
        snap,
        obs,
        &ReopenInput {
            node_cursor: NodeCursor::root(vec![g("blueprint_synthesis"), g("synthesize")]).unwrap(),
            cascade: false,
            reason: None,
        },
    )
    .unwrap();
    apply_plan_in_memory(snap, &reopen_pre);
    assert_eq!(snap.run.root_cycle_count, 0);

    // Preserve runtime subtask status/evidence on T1 and remove T2->T1 dependency to promote T2 Ready.
    let t1_sub = snap
        .subtasks
        .iter_mut()
        .find(|s| s.node_id.as_str() == "task:T1")
        .unwrap();
    t1_sub.status = SubtaskStatus::InProgress;
    t1_sub.evidence = Some("runtime wip".to_owned());
    let mut spec = spec_t1_to_t4(&snap.run.run_id, "spec-v2", &[]); // Remove T2 -> T1 edge (#17).
    spec.tasks[2].scope = vec!["docs/should-not-overwrite-completed/**".to_owned()];

    let mut rebound_profile = profile.clone();
    if let Some(ref mut sw) = rebound_profile.gates[1].swarm {
        sw.gates.insert(1, MachineGateDef::minimal(g("lint")));
    }
    rebound_profile
        .gates
        .insert(3, MachineGateDef::minimal(g("audit")));
    let plan = plan_sync(
        snap,
        profile,
        obs,
        &SyncInput {
            spec,
            new_profile: Some(rebound_profile.clone()),
            rebind_workflow: true,
        },
    )
    .unwrap();
    (plan, rebound_profile)
}

fn t1_only_spec(snap: &RunGraphSnapshot, digest: &str) -> MachineSpecInput {
    MachineSpecInput {
        tasks: vec![make_task(
            "T1",
            &[],
            &["crates/a/**"],
            &[],
            &snap.run.run_id,
        )],
        spec_digest: digest.to_owned(),
    }
}

/// Prunes the sample graph to T1, then applies a `rebind_workflow` sync onto `rebound`.
fn rebind_t1_only(
    snap: &mut RunGraphSnapshot,
    base: &MachineProfileInput,
    rebound: MachineProfileInput,
    digest: &str,
    obs: &ValidatedObservations,
) {
    let spec = t1_only_spec(snap, digest);
    snap.nodes
        .retain(|n| n.task_ref.as_ref().is_none_or(|tr| *tr == t("T1")));
    snap.subtasks.retain(|s| s.node_id.as_str() == "task:T1");
    let plan = plan_sync(
        snap,
        base,
        obs,
        &SyncInput {
            spec,
            new_profile: Some(rebound),
            rebind_workflow: true,
        },
    )
    .unwrap();
    apply_sync_plan_in_memory(snap, &plan);
}

/// Prepending a top-level root gate before the unclaimed `blueprint_synthesis` container.
fn prepended_root_gate_fixture() -> Fixture {
    let (base, mut snap) = RunHarness::build_machine_sample_graph(IsolationMode::Worktree, true);
    let mut rebound = base.clone();
    rebound
        .gates
        .insert(0, MachineGateDef::minimal(g("pre_root")));
    rebind_t1_only(&mut snap, &base, rebound, "rc5", &obs_with_tree(tree('a')));
    (base, snap, obs_with_tree(tree('a')))
}

fn completed_t4_node(
    run_id: &RunId,
    node_id: &str,
    parent_id: &str,
    kind: NodeKind,
    gate_id: &str,
    seq_order: u32,
) -> GateNodeRecord {
    GateNodeRecord {
        run_id: run_id.clone(),
        node_id: acdd_core::contracts::ids::NodeId::new(node_id).unwrap(),
        parent_id: Some(acdd_core::contracts::ids::NodeId::new(parent_id).unwrap()),
        kind,
        task_ref: Some(t("T4")),
        gate_id: acdd_core::contracts::ids::NodeGateId::new(gate_id).unwrap(),
        seq_order,
        status: NodeStatus::Completed,
        node_version: 1,
        isolation: IsolationMode::Worktree,
        attempt: 0,
        cycle_count: 0,
        max_attempts: 3,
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
        tags: vec!["code".to_owned()],
        invariants: InvariantsState::default(),
        scope: vec!["crates/c/**".to_owned()],
        extended_scope: Vec::new(),
        active_span_id: None,
        last_session_id: None,
        reuse_count: 0,
        last_context_tokens: None,
    }
}

#[test]
fn sync_adding_task_after_pretask_fan_out_fails_with_stale_artifact() {
    let (profile, snap, obs) = blueprint_done_fixture();
    assert_eq!(
        plan_sync(
            &snap,
            &profile,
            &obs,
            &SyncInput {
                spec: spec_t1_to_t4(&snap.run.run_id, "spec-v2", &["T1"]),
                new_profile: None,
                rebind_workflow: false,
            },
        )
        .unwrap_err()
        .code,
        ErrorCode::PreTaskArtifactStale
    );
}

#[test]
fn extend_scope_reserves_task_scopes_and_lazy_admission_matches_manual_policy() {
    // `extend_scope` (INV-RESERVED-TASK-SCOPES): with T1.build claimed, T2 pending and T3 ready,
    // every non-terminal task's declared scope is reserved and extensions stay inside spec owners.
    let (profile, mut snap, obs) = t1_claimed_fixture();
    for (path, owners, expected) in [
        ("Cargo.toml", &[][..], Some(ErrorCode::OutOfScopeChanges)),
        (
            "crates/b/lib.rs",
            &[][..],
            Some(ErrorCode::TaskScopeConflict),
        ),
        ("docs/guide/**", OWNERS, Some(ErrorCode::TaskScopeConflict)),
        ("src/outside.rs", OWNERS, Some(ErrorCode::OutOfScopeChanges)),
        ("crates/shared/**", OWNERS, None),
        // A single-segment owner glob never admits recursive widening.
        ("lib/**", &["lib/*"][..], Some(ErrorCode::OutOfScopeChanges)),
    ] {
        match (extend_t1(&snap, &profile, path, owners), expected) {
            (Ok(_), None) => {}
            (Err(err), Some(code)) => assert_eq!(err.code, code, "{path}: {err}"),
            (res, exp) => panic!("{path}: expected {exp:?}, got {res:?}"),
        }
    }

    // Lazy verify auto-admission shares the policy: same error (code, message, hint) as manual
    // `extend_scope` for owners and pending/claimed reservations; passing paths admit silently.
    let t1_build = find_node(&snap, "task:T1:build");
    for (path, owners) in [
        ("crates/b/lib.rs", &[][..]),
        ("docs/guide/page.md", OWNERS),
        ("src/outside.rs", OWNERS),
        ("lib/a/b.rs", &["lib/*"][..]),
        ("crates/shared/x.rs", OWNERS),
    ] {
        let manual = extend_t1(&snap, &profile, path, owners);
        let lazy = acdd_state::machine::gate::membrane::plan_auto_admit_lazy_scope(
            &snap,
            &profile,
            &ValidatedObservations::default(),
            t1_build,
            &[path.to_owned()],
            &owners.iter().map(|o| (*o).to_owned()).collect::<Vec<_>>(),
        );
        match (manual, lazy) {
            (Err(m), Err(l)) => {
                assert_eq!((m.code, m.message, m.hint), (l.code, l.message, l.hint))
            }
            (Ok(_), Ok(Some(plan))) => assert!(
                plan.node_patches
                    .iter()
                    .all(|p| p.contract_revision.is_none()),
                "{path}: lazy admission must not bump contract_revision"
            ),
            (m, l) => panic!("{path}: manual {m:?} diverged from lazy {l:?}"),
        }
    }

    let ext_ok = extend_t1(&snap, &profile, "crates/shared/**", OWNERS).unwrap();
    apply_plan_in_memory(&mut snap, &ext_ok);
    assert_eq!(find_node(&snap, "task:T1:build").contract_revision, 2);

    claim_and_apply(
        &mut snap,
        &profile,
        &obs,
        &build_claim("T3", "w3", "bbbbbbbbbbbbbbbb"),
    );

    // Claimed T3 in a distinct worktree still reserves its scope against extend_scope.
    assert_eq!(
        extend_t1(&snap, &profile, "docs/guide/page.md", OWNERS)
            .unwrap_err()
            .code,
        ErrorCode::TaskScopeConflict
    );
}

#[test]
fn extend_scope_supports_non_terminal_root_polish_only() {
    // `#459`: `extend_scope` supports non-terminal `root:polish`, rejects other `RootGate`s and `protected_paths`, and rejects terminal `root:polish`.
    let (profile, snap, _) = scope_extended_fixture();
    let mut polish_snap = snap.clone();
    let polish_scope = vec![
        "docs/**".to_owned(),
        "ROADMAP.md".to_owned(),
        "TESTS.md".to_owned(),
    ];
    if let Some(existing) = polish_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id.as_str() == "root:polish")
    {
        existing.status = NodeStatus::Ready;
        existing.scope = polish_scope;
    } else {
        let mut polish_node = find_node(&polish_snap, "root:handoff").clone();
        polish_node.node_id = acdd_core::contracts::ids::NodeId::new("root:polish").unwrap();
        polish_node.gate_id = acdd_core::contracts::ids::NodeGateId::new("polish").unwrap();
        polish_node.status = NodeStatus::Ready;
        polish_node.scope = polish_scope;
        polish_snap.nodes.push(polish_node);
    }
    let polish_cursor = || NodeCursor::root(vec![g("polish")]).unwrap();

    let polish_ext = root_polish_extend(
        &polish_snap,
        &profile,
        polish_cursor(),
        "crates/polish-extra.md",
        "polish extra",
    )
    .unwrap();
    apply_plan_in_memory(&mut polish_snap, &polish_ext);
    let updated_polish = find_node(&polish_snap, "root:polish");
    assert_eq!(updated_polish.contract_revision, 2);
    assert!(
        acdd_state::machine::container_scope(&polish_snap, updated_polish)
            .contains(&"crates/polish-extra.md".to_owned())
    );

    for (cursor, path, exp_code) in [
        (
            NodeCursor::root(vec![g("handoff")]).unwrap(),
            "docs/x.md",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (polish_cursor(), "Cargo.toml", ErrorCode::OutOfScopeChanges),
    ] {
        assert_eq!(
            root_polish_extend(&polish_snap, &profile, cursor, path, "negative check")
                .unwrap_err()
                .code,
            exp_code
        );
    }
    find_node_mut(&mut polish_snap, "root:polish").status = NodeStatus::Completed;
    assert_eq!(
        root_polish_extend(
            &polish_snap,
            &profile,
            polish_cursor(),
            "docs/late.md",
            "terminal polish"
        )
        .unwrap_err()
        .code,
        ErrorCode::GateVerificationFailed
    );
}

#[test]
fn reopen_requires_cascade_when_dependent_task_in_progress() {
    // `reopen` completed T1 when dependent T2 is `InProgress` requires `--cascade`.
    let (_, mut snap, obs) = scope_extended_fixture();
    complete_t1_with_t2_in_progress(&mut snap);
    assert_eq!(
        reopen_t1(&snap, &obs, false, None).unwrap_err().code,
        ErrorCode::DependentTaskCompleted
    );
}

#[test]
fn reopen_cascade_stales_dependents_and_stale_overlap_does_not_block_claim() {
    let (profile, snap, obs) = cascade_reopened_fixture();
    assert!(!snap.dependencies[0].satisfied);
    assert_eq!(find_node(&snap, "task:T2").status, NodeStatus::Stale);
    assert_eq!(find_node(&snap, "task:T1").status, NodeStatus::Ready);
    assert_eq!(find_node(&snap, "task:T1").claim_revision, 2);
    assert_eq!(find_node(&snap, "task:T1:build").claim_revision, 2);

    // A cascade-Stale downstream task with claim_revision >= 1 and overlapping extended_scope must NOT block claiming reopened T1.
    admit_claim(
        &snap,
        &profile,
        &obs,
        &build_claim("T1", "w1", "cccccccccccccccc"),
    )
    .unwrap();
}

#[test]
fn sync_rebind_after_reopening_synthesize_adds_nodes_and_preserves_runtime_state() {
    let (profile, mut snap, obs) = cascade_reopened_fixture();
    let (sync_ok, _) = plan_rebind_sync_after_reopen(&mut snap, &profile, &obs);
    let added = |id: &str| sync_ok.added_nodes.iter().any(|n| n.node_id.as_str() == id);
    assert!(added("task:T4"));
    assert!(added("task:T1:lint"));
    assert!(added("task:T2:lint"));
    assert!(added("task:T4:lint"));
    assert!(!added("task:T3:lint"));
    assert!(added("root:audit"));
    assert_eq!(sync_ok.removed_dependencies.len(), 1);
    assert_eq!(sync_ok.removed_dependencies[0].task_ref, t("T2"));
    // Completed T3 must NOT appear in `node_patches`!
    assert!(!sync_ok
        .transition
        .node_patches
        .iter()
        .any(|p| p.node_id.as_str() == "task:T3"));

    apply_sync_plan_in_memory(&mut snap, &sync_ok);
    // Runtime subtask status/evidence survived sync.
    let t1_sub = snap
        .subtasks
        .iter()
        .find(|s| s.node_id.as_str() == "task:T1")
        .unwrap();
    assert_eq!(t1_sub.status, SubtaskStatus::InProgress);
    assert_eq!(t1_sub.evidence.as_deref(), Some("runtime wip"));
}

#[test]
fn sync_dependency_removal_promotes_pending_task_and_post_task_roots() {
    let (profile, mut snap, obs) = cascade_reopened_fixture();
    let (sync_ok, rebound_profile) = plan_rebind_sync_after_reopen(&mut snap, &profile, &obs);
    apply_sync_plan_in_memory(&mut snap, &sync_ok);

    // Re-complete pre-task barrier and place Pending T2 behind T2->T1 to verify dependency removal promotion.
    set_nodes_status(
        &mut snap,
        &[
            "root:blueprint_synthesis.synthesize",
            "root:blueprint_synthesis.review",
            "root:blueprint_synthesis",
        ],
        NodeStatus::Completed,
    );
    set_nodes_status(
        &mut snap,
        &["task:T2", "task:T2:build"],
        NodeStatus::Pending,
    );
    snap.dependencies.push(TaskDependencyRecord {
        run_id: snap.run.run_id.clone(),
        task_ref: t("T2"),
        depends_on_workspace: "/repo".to_owned(),
        depends_on_run_id: snap.run.run_id.clone(),
        depends_on_ref: acdd_core::contracts::ids::DepTaskTarget::Task(t("T1")),
        satisfied: false,
    });
    let sync_promote = plan_sync(
        &snap,
        &rebound_profile,
        &obs,
        &SyncInput {
            spec: spec_t1_to_t4(&snap.run.run_id, "spec-v3", &[]),
            new_profile: None,
            rebind_workflow: false,
        },
    )
    .unwrap();
    apply_sync_plan_in_memory(&mut snap, &sync_promote);
    assert!(snap.dependencies.is_empty());
    assert_eq!(find_node(&snap, "task:T2").status, NodeStatus::Ready);
    assert_eq!(find_node(&snap, "task:T2:build").status, NodeStatus::Ready);
    assert!(is_post_task_root_node(
        &snap,
        find_node(&snap, "root:verify")
    ));
    assert!(is_post_task_root_node(
        &snap,
        find_node(&snap, "root:audit")
    ));
}

#[test]
fn transitive_cascade_reopen_keeps_downstream_task_blocked_until_dependency_completes() {
    // #19: Transitive A -> B -> C cascade reopen clears B -> C satisfaction and schedule blocks C until B completes.
    let (profile, _, obs) = blueprint_done_fixture();
    let (_, mut chain_snap) =
        RunHarness::build_machine_sample_graph(IsolationMode::Worktree, false);
    let t4 = t("T4");
    let run_id = chain_snap.run.run_id.clone();
    chain_snap.nodes.push(completed_t4_node(
        &run_id,
        "task:T4",
        "tasks#0",
        NodeKind::Container,
        "__task__",
        50,
    ));
    chain_snap.nodes.push(completed_t4_node(
        &run_id,
        "task:T4:build",
        "task:T4",
        NodeKind::Gate,
        "build",
        51,
    ));
    set_nodes_status(
        &mut chain_snap,
        &["task:T1", "task:T2", "task:T3"],
        NodeStatus::Completed,
    );
    chain_snap.dependencies[0].satisfied = true; // T2 -> T1
    chain_snap.dependencies.push(TaskDependencyRecord {
        run_id: run_id.clone(),
        task_ref: t4.clone(),
        depends_on_workspace: "/repo".to_owned(),
        depends_on_run_id: run_id,
        depends_on_ref: acdd_core::contracts::ids::DepTaskTarget::Task(t("T2")),
        satisfied: true,
    });
    let chain_cascade = reopen_t1(&chain_snap, &obs, true, Some("reopen root")).unwrap();
    apply_plan_in_memory(&mut chain_snap, &chain_cascade);
    assert!(chain_snap.dependencies.iter().all(|d| !d.satisfied));

    // Reopening T4 while T2 is Stale must NOT make T4 claimable or scheduled as ready.
    let reopen_t4 = plan_reopen(
        &chain_snap,
        &obs,
        &ReopenInput {
            node_cursor: NodeCursor::task(t4.clone(), vec![]),
            cascade: false,
            reason: None,
        },
    )
    .unwrap();
    apply_plan_in_memory(&mut chain_snap, &reopen_t4);
    assert!(!task_dependencies_satisfied(&chain_snap, &t4, &obs));
    assert!(!compute_schedule_with_specs(&chain_snap, &obs, None)
        .unwrap()
        .ready_tasks
        .contains(&t4));
    // Even if dep.satisfied were corrupted true while T2 is Stale, schedule still refuses T4.
    chain_snap.dependencies[1].satisfied = true;
    assert!(!task_dependencies_satisfied(&chain_snap, &t4, &obs));
    assert_eq!(
        admit_claim(
            &chain_snap,
            &profile,
            &obs,
            &build_claim("T4", "w4", "cccccccccccccccc"),
        )
        .unwrap_err()
        .code,
        ErrorCode::GateVerificationFailed
    );
}

#[test]
fn rebind_profile_inserting_task_gate_demotes_unclaimed_ready_sibling() {
    // #9: `rebind_profile` inserting a new gate ahead of an unclaimed `Ready` sibling gate
    // demotes that unclaimed sibling back to `Pending` and activates the newly inserted gate first.
    let (base, mut snap) = RunHarness::build_machine_sample_graph(IsolationMode::Worktree, false);
    find_node_mut(&mut snap, "task:T1:build").status = NodeStatus::Completed;
    let review = find_node_mut(&mut snap, "task:T1:review");
    review.status = NodeStatus::Ready;
    review.claim_revision = 0;
    let mut rebound = base.clone();
    for item in &mut rebound.gates {
        if let Some(ref mut sw) = item.swarm {
            sw.gates.insert(1, MachineGateDef::minimal(g("check")));
            break;
        }
    }
    rebind_t1_only(&mut snap, &base, rebound, "p9", &obs_with_tree(tree('a')));
    assert_eq!(
        find_node(&snap, "task:T1:check").status,
        NodeStatus::Ready,
        "newly inserted earlier gate must become Ready"
    );
    assert_eq!(
        find_node(&snap, "task:T1:review").status,
        NodeStatus::Pending,
        "unclaimed later Ready sibling gate must demote to Pending"
    );
}

#[test]
fn rebind_profile_inserting_root_child_gate_demotes_unclaimed_ready_sibling() {
    // #5: Root gate demotion when `rebind_profile` inserts an earlier root sibling gate ahead of unclaimed `Ready` sibling.
    let (base, mut snap) = RunHarness::build_machine_sample_graph(IsolationMode::Worktree, true);
    let mut rebound = base.clone();
    if let Some(bp) = rebound.gates.first_mut() {
        bp.children.insert(0, MachineGateDef::minimal(g("early")));
    }
    rebind_t1_only(&mut snap, &base, rebound, "r5", &obs_with_tree(tree('a')));
    assert_eq!(
        find_node(&snap, "root:blueprint_synthesis.early").status,
        NodeStatus::Ready,
        "newly inserted earlier root child gate must become Ready"
    );
    assert_eq!(
        find_node(&snap, "root:blueprint_synthesis.synthesize").status,
        NodeStatus::Pending,
        "unclaimed later Ready root sibling gate must demote to Pending"
    );
}

#[test]
fn rebind_profile_prepending_root_gate_demotes_container_and_its_unclaimed_child() {
    // Prepending a top-level root gate before unclaimed `blueprint_synthesis` container must
    // demote BOTH the container and its unclaimed `Ready` child gate, making the prepended root gate Ready.
    let (_, snap, _) = prepended_root_gate_fixture();
    assert_eq!(
        find_node(&snap, "root:pre_root").status,
        NodeStatus::Ready,
        "prepended top-level root gate must become Ready"
    );
    assert_eq!(
        find_node(&snap, "root:blueprint_synthesis").status,
        NodeStatus::Pending,
        "unclaimed root container following prepended root gate must demote to Pending"
    );
    assert_eq!(
        find_node(&snap, "root:blueprint_synthesis.synthesize").status,
        NodeStatus::Pending,
        "unclaimed descendant of demoted root container must also demote to Pending"
    );
}

#[test]
fn rebind_profile_fails_closed_on_kind_change_and_skips_children_under_completed_ancestor() {
    // Rebinding Container <-> RootGate fails closed (`WorkflowSchemaInvalid`), and adding child gates
    // under a Completed/Cancelled ancestor never inserts orphaned children.
    let (rc_base, mut rc_snap, obs) = prepended_root_gate_fixture();
    let rc_spec = t1_only_spec(&rc_snap, "rc5");
    let mut kind_flip = rc_base.clone();
    kind_flip.gates[0] = MachineGateDef::minimal(g("blueprint_synthesis"));
    let flip_err = plan_sync(
        &rc_snap,
        &rc_base,
        &obs,
        &SyncInput {
            spec: rc_spec.clone(),
            new_profile: Some(kind_flip),
            rebind_workflow: true,
        },
    )
    .unwrap_err();
    assert_eq!(flip_err.code, ErrorCode::WorkflowSchemaInvalid);
    assert!(flip_err.message.contains("across node kind change"));

    set_nodes_status(
        &mut rc_snap,
        &[
            "root:blueprint_synthesis",
            "root:blueprint_synthesis.synthesize",
            "root:blueprint_synthesis.review",
        ],
        NodeStatus::Completed,
    );
    let mut add_under_done = rc_base.clone();
    add_under_done.gates[0]
        .children
        .push(MachineGateDef::minimal(g("late_extra")));
    let done_sync = plan_sync(
        &rc_snap,
        &rc_base,
        &obs,
        &SyncInput {
            spec: rc_spec,
            new_profile: Some(add_under_done),
            rebind_workflow: true,
        },
    )
    .unwrap();
    assert!(!done_sync
        .added_nodes
        .iter()
        .any(|n| n.node_id.as_str() == "root:blueprint_synthesis.late_extra"));
}

#[test]
fn unified_evaluate_transition_routes_all_variants() {
    let (profile, snap) = RunHarness::build_machine_sample_graph(IsolationMode::Worktree, false);
    let obs = obs_with_tree(tree('a'));
    let out = evaluate_transition(
        &snap,
        &profile,
        &obs,
        &TransitionInput::Claim(ClaimInput {
            node_cursor: NodeCursor::task(t("T1"), vec![g("build")]),
            worker_id: w("w1"),
            session_fingerprint: None,
            worktree: "/repo/.worktrees/T1".to_owned(),
            branch: None,
            baseline_commit: None,
            claim_tree: tree('a'),
            span_id: "0123456789abcdef".parse().expect("valid span id"),
            force: false,
            steal_remote: false,
            previous_local_pid_alive: None,
        }),
    )
    .unwrap();
    assert!(
        matches!(out, TransitionOutcome::Claim(b) if matches!(*b, ClaimDecision::Admit { .. }))
    );
}

#[test]
fn unified_tree_nested_shards_when_empty_and_reopen_sync_matrix() {
    use crate::state_integration::common::{base_config, make_temp_dir, pass_req, write_profile};
    use acdd_core::{ports::CompositeDomainProvider, response::Detail};
    use acdd_state::machine::{MachineGateDef as Mg, MachineProfileInput as Mp, MachineSpecInput};
    use acdd_state::types::NodeStatus as S;
    use acdd_state::usecases::dto::{
        ClaimReq, ReopenReq, StartReq, StateCommand as Cmd, StateCommandOutput as Out,
    };
    let tmp = make_temp_dir("nested-shards");
    let root = tmp.path();
    std::fs::write(root.join("spec.md"), "---\nid: AC-N1\ntitle: N\nstatus: planned\n---\n### task: S1\n```yaml\ntarget: s1\nscope: [\"crates/a/**\"]\n```\n### task: S2\n```yaml\ntarget: s2\nscope: [\"crates/b/**\"]\ndepends_on: [\"S1\"]\n```\n").unwrap();
    let wf = write_profile(root, "nest.yaml", "version: 2\ninherit: none\ngit: { isolation: in_place, worktrees: manual }\nagents: { w: { mode: inline } }\ngates:\n  - id: work\n    swarm:\n      over: \"spec.tasks\"\n      gates:\n        - { id: skip_me, when: \"input.enable_skip\" }\n        - id: stage\n          mode: linear\n          gates:\n            - { id: step_a, agent: w }\n            - { id: opt_skip, when: \"input.enable_skip\" }\n            - { id: step_rev, agent: w, when: \"item.task_ref & !diff.has_changes\", pass: inner_swarm_with_long_prefix_30, fail: step_a }\n            - id: inner_swarm_with_long_prefix_30\n              swarm: { over: { items: [\"nested_item_id_long_for_cap_check_32chars_total\"] }, gates: [{ id: sub, agent: w }] }\n  - { id: all_skipped, swarm: { over: { items: [\"e1\"] }, gates: [{ id: only_skip, when: \"input.enable_skip\" }] } }\n  - { id: def, swarm: { over: { count: 1 }, gates: [{ id: g, agent: w }] } }\n");
    let mut cfg = base_config(root);
    cfg.spec_collections.get_mut("milestones").unwrap().path = Some(".".into());
    let (pv, mem) = (
        CompositeDomainProvider::default(),
        RunHarness::in_memory().unwrap(),
    );
    let cmd = |c| mem.execute(&cfg, &pv, c);
    let snap = |r: &RunId| mem.load_run_graph(r).unwrap().unwrap();
    let Out::Start(s) = cmd(Cmd::Start(StartReq {
        spec_path: Some("spec.md".into()),
        workflow: Some(wf),
        ..Default::default()
    }))
    .unwrap() else {
        unreachable!()
    };
    let rid = s.run.run_id;
    let st = |id: &str| {
        snap(&rid)
            .nodes
            .into_iter()
            .find(|n| n.node_id.as_str() == id)
            .unwrap()
            .status
    };
    let step = |c: &str| {
        let cr = ClaimReq {
            run: Some(rid.as_str().into()),
            node: Some(c.into()),
            worker_id: w("w"),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        };
        cmd(Cmd::Claim(cr)).unwrap();
        cmd(Cmd::Submit(Box::new(pass_req(
            rid.as_str(),
            c,
            "w",
            None,
            false,
        ))))
        .unwrap();
    };
    assert!(snap(&rid)
        .nodes
        .iter()
        .any(|n| n.gate_id.as_str() == "skip_me"
            && n.status == S::Completed
            && n.claim_revision == 0
            && n.accepted_tree.is_none()));
    let (mut s1_sub, mut pre_reop) = (String::new(), snap(&rid));
    for s in ["S1", "S2"] {
        step(&format!("{s}.stage.step_a"));
        step(&format!("{s}.stage.step_rev"));
        let tr = snap(&rid)
            .nodes
            .into_iter()
            .find(|n| n.gate_id.as_str() == "sub" && n.status == S::Ready)
            .and_then(|n| n.task_ref)
            .unwrap();
        assert!(tr.as_str().len() <= 64);
        if s == "S1" {
            s1_sub = format!("{tr}.sub");
        } else {
            pre_reop = snap(&rid);
        }
        step(&format!("{tr}.sub"));
    }
    assert_eq!(st("tasks#1"), S::Completed);
    let reop = |n: &str, cas: bool| {
        let rq = ReopenReq {
            run: Some(rid.as_str().into()),
            node: n.into(),
            cascade: cas,
            reason: None,
        };
        cmd(Cmd::Reopen(rq))
    };
    assert_eq!(
        reop(&s1_sub, false).unwrap_err().code,
        ErrorCode::DependentTaskCompleted
    );
    reop("S1.stage", true).unwrap();
    assert_eq!(st("task:S2:stage.step_a"), S::Stale);
    assert_eq!(st("task:S1:stage"), S::Ready);
    assert_eq!(st("task:S1:stage.opt_skip"), S::Completed);

    let cur = snap(&rid);
    let pj: acdd_state::workflow::ResolvedWorkflow =
        serde_json::from_str(&cur.run.profile_json).unwrap();
    let prof = acdd_state::machine::inputs::to_machine_profile(&pj, None).unwrap();
    let tasks = vec![
        make_task("S1", &[], &["crates/a/**"], &[], &rid),
        make_task("S2", &[], &["crates/b/**"], &["S1"], &rid),
    ];
    let spec = MachineSpecInput {
        tasks,
        spec_digest: cur.run.spec_digest.clone(),
    };
    let obs_a = obs_with_tree(tree('a'));
    fn st_c(x: &mut Mp) -> &mut Vec<Mg> {
        &mut x.gates[0].swarm.as_mut().unwrap().gates[1].children
    }
    fn push_sw(m: &mut Mg, id: &str) {
        m.swarm.as_mut().unwrap().gates.push(Mg::minimal(g(id)));
    }
    let run_sync = |b: &_, rb: bool, f: fn(&mut Mp)| {
        let mut p = prof.clone();
        f(&mut p);
        let i = SyncInput {
            spec: spec.clone(),
            new_profile: Some(p),
            rebind_workflow: rb,
        };
        plan_sync(b, &prof, &obs_a, &i)
    };
    let sp0 = run_sync(&cur, false, |p| {
        p.gates[1].swarm.as_mut().unwrap().over =
            acdd_core::contracts::swarm::WithSource::List(vec!["e1".into(), "e2".into()])
    })
    .unwrap();
    assert!(
        sp0.transition
            .node_patches
            .iter()
            .all(|x| x.new_status != S::Cancelled)
            && sp0
                .added_nodes
                .iter()
                .all(|n| n.task_ref.as_ref() != Some(&t("e2")))
    );
    type SyncCase<'a> = (&'a RunGraphSnapshot, bool, fn(&mut Mp));
    let cases: [SyncCase<'_>; 7] = [
        (&cur, false, |p| {
            st_c(p)[0].children.push(Mg::minimal(g("leaf")))
        }),
        (&cur, false, |p| p.gates[0].swarm = None),
        (&cur, true, |p| push_sw(&mut st_c(p)[3], "sub2")),
        (&cur, true, |p| st_c(p)[0].when = Some("input.skip".into())),
        (&cur, true, |p| st_c(p)[0].when = Some("event.pr".into())),
        (&pre_reop, true, |p| push_sw(&mut p.gates[2], "h")),
        (&pre_reop, true, |p| {
            p.gates.retain(|x| x.id != g("all_skipped"))
        }),
    ];
    for (base, hint, f) in cases {
        let e = run_sync(base, true, f).unwrap_err();
        assert!(
            e.code == ErrorCode::WorkflowSchemaInvalid
                && (!hint || e.hint.as_deref().is_some_and(|x| x.contains("acdd reopen")))
        );
    }
    let mut term = cur;
    for n in &mut term.nodes {
        if n.task_ref
            .as_ref()
            .is_some_and(|x| x.as_str() != "S1" && x.as_str() != "S2")
        {
            n.status = S::Completed;
        }
    }
    let sp_t = run_sync(&term, true, |p| push_sw(&mut p.gates[0], "lint")).unwrap();
    assert!(sp_t
        .added_nodes
        .iter()
        .any(|n| n.node_id.as_str() == "task:S1:lint"));
}
