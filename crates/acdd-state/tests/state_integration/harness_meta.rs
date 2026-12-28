//! Storage-contract suites for `RunHarness`: DDL constraints, CAS transitions, pagination, and
//! archive/prune, driven through public harness and state-machine APIs.

use acdd_core::contracts::ids::{
    CommitOid, RunId, RunName, SubtaskRef, TaskRef, TreeOid, WorkerId,
};
use acdd_core::errors::ErrorCode;
use acdd_core::spec::SubtaskStatus;
use acdd_state::harness::RunHarness;
use acdd_state::store::sqlite::schema::{CURRENT_SCHEMA_VERSION, DOMAIN_TABLES};
use acdd_state::store::traits::{StateBackend, StateReader};
use acdd_state::types::{
    ArtifactKind, BlackboardListReq, BlackboardRecord, BlackboardStatus, BlackboardStatusPatch,
    BlackboardTopic, ClaimInsertInput, ClaimOutcome, ClaimOutcomePatch, DependencySatisfiedPatch,
    GateArtifactRecord, ListRunsReq, NodeStatus, NodeStatusPatch, NodeVersionExpectation,
    PredecessorTreeExpectation, RunTombstoneRecord, StoragePreconditions, SubtaskRecord,
    TaskDependencyRecord, TerminalStatus, TraceFinishInput, TraceStartInput, TraceStatus,
    TransitionPlan,
};
use rusqlite::Connection;

fn oid_tree(ch: char) -> TreeOid {
    TreeOid::new(ch.to_string().repeat(40)).unwrap()
}

fn oid_commit(ch: char) -> CommitOid {
    CommitOid::new(ch.to_string().repeat(40)).unwrap()
}

const T1_BUILD: &str = "task:T1:build";
const T1_WORKTREE: &str = "/repo/.worktrees/AC-002-T1";

/// Raw SQLite connection on the harness database (foreign keys enabled) for DDL probes.
fn raw_conn(harness: &RunHarness) -> Connection {
    let conn = Connection::open(harness.db_path().expect("disk harness")).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    conn
}

fn table_names(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_schema
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name ASC",
        )
        .unwrap();
    let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

#[test]
fn ddl_schema_constraints_and_partial_unique_indexes_matrix() {
    let harness = RunHarness::on_disk(Vec::new()).unwrap();
    let conn = raw_conn(&harness);
    let tables = table_names(&conn);
    for domain in DOMAIN_TABLES {
        assert!(
            tables.contains(&domain.to_owned()),
            "missing table {domain}"
        );
    }
    assert!(tables.contains(&"_sqlite_meta".to_owned()));
    assert!(!tables.contains(&"op_intents".to_owned()));
    assert_eq!(
        harness.read_meta().unwrap().schema_version,
        CURRENT_SCHEMA_VERSION
    );

    let graph = RunHarness::build_sample_graph(
        "run-ddl-1",
        "AC-001-ddl",
        "/repo",
        Some("/repo/.worktrees/AC-001"),
        &["T1", "T2"],
    )
    .unwrap();
    let seq_before = harness.read_meta().unwrap().write_seq;
    harness.seed_run(&graph).unwrap();
    assert_eq!(harness.read_meta().unwrap().write_seq, seq_before + 1);

    // Table-driven negative DDL constraint and partial unique index checks.
    let negative_sql_cases: &[(&str, &str)] = &[
        (
            "invalid_is_ephemeral",
            "INSERT INTO runs VALUES ('r2','n2',NULL,'/repo','code','{}',NULL,'d',2,'worktree',NULL,NULL,NULL,NULL,'t','active',NULL,0,1,'2026-01-01T00:00:00Z',NULL,NULL,'[]');",
        ),
        (
            "invalid_profile_json",
            "INSERT INTO runs VALUES ('r2','n2',NULL,'/repo','code','{bad',NULL,'d',0,'worktree',NULL,NULL,NULL,NULL,'t','active',NULL,0,1,'2026-01-01T00:00:00Z',NULL,NULL,'[]');",
        ),
        (
            "invalid_attached_specs_json",
            "INSERT INTO runs VALUES ('r2','n2',NULL,'/repo','code','{}',NULL,'d',0,'worktree',NULL,NULL,NULL,NULL,'t','active',NULL,0,1,'2026-01-01T00:00:00Z',NULL,NULL,'{bad');",
        ),
        (
            "uq_runs_active_worktree_collision",
            "INSERT INTO runs VALUES ('r2','n2',NULL,'/repo','code','{}',NULL,'d',0,'worktree',NULL,NULL,NULL,'/repo/.worktrees/AC-001','t','active',NULL,0,1,'2026-01-01T00:00:00Z',NULL,NULL,'[]');",
        ),
        (
            "gate_nodes_gate_cannot_have_dunder_task_gate_id",
            "INSERT INTO gate_nodes (run_id,node_id,parent_id,kind,task_ref,gate_id,seq_order,status,isolation) VALUES ('run-ddl-1','task:T1:bad',NULL,'gate','T1','__task__',9,'ready','worktree');",
        ),
        (
            "gate_nodes_legacy_kind_rejected",
            "INSERT INTO gate_nodes (run_id,node_id,parent_id,kind,task_ref,gate_id,seq_order,status,isolation) VALUES ('run-ddl-1','root:v',NULL,'root_gate',NULL,'v',9,'ready','worktree');",
        ),
        (
            "uq_gate_nodes_task_duplicate_task_ref",
            "INSERT INTO gate_nodes (run_id,node_id,parent_id,kind,task_ref,gate_id,seq_order,status,isolation) VALUES ('run-ddl-1','task:T1:dup',NULL,'container','T1','__task__',9,'ready','worktree');",
        ),
        (
            "task_dependencies_forbid_self_dependency",
            "INSERT INTO task_dependencies VALUES ('run-ddl-1','T1','/repo','run-ddl-1','T1',0);",
        ),
        (
            "subtasks_completed_requires_nonempty_evidence",
            "INSERT INTO subtasks VALUES ('run-ddl-1','task:T1','S1',0,'title','completed','   ','2026-01-01T00:00:00Z');",
        ),
        (
            "gate_claims_active_requires_null_ended_at",
            "INSERT INTO gate_claims (run_id,node_id,claim_revision,worker_id,worktree,span_id,claim_tree,claimed_at,ended_at,outcome) VALUES ('run-ddl-1','task:T1:build',1,'w1','/wt','s1','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','2026-01-01T00:00:00Z','2026-01-01T00:01:00Z','active');",
        ),
        (
            "gate_claims_passed_requires_ended_at",
            "INSERT INTO gate_claims (run_id,node_id,claim_revision,worker_id,worktree,span_id,claim_tree,claimed_at,ended_at,outcome) VALUES ('run-ddl-1','task:T1:build',1,'w1','/wt','s1','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','2026-01-01T00:00:00Z',NULL,'passed');",
        ),
        (
            "gate_traces_running_requires_null_finished_at",
            "INSERT INTO gate_traces (run_id,node_id,claim_revision,contract_revision,execution_digest,status,candidate_tree_before,candidate_tree_after,log_relpath,started_at,finished_at) VALUES ('run-ddl-1','task:T1:build',1,1,'dig','running','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',NULL,'l.log','2026-01-01T00:00:00Z','2026-01-01T00:01:00Z');",
        ),
        (
            "gate_traces_running_requires_null_tree_after",
            "INSERT INTO gate_traces (run_id,node_id,claim_revision,contract_revision,execution_digest,status,candidate_tree_before,candidate_tree_after,log_relpath,started_at,finished_at) VALUES ('run-ddl-1','task:T1:build',1,1,'dig','running','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','l.log','2026-01-01T00:00:00Z',NULL);",
        ),
    ];

    for &(label, sql) in negative_sql_cases {
        assert!(
            conn.execute_batch(sql).is_err(),
            "expected DDL failure for case '{label}'"
        );
    }

    // Completed run can share worktree path, and partial unique indexes allow historical rows.
    conn.execute_batch(
        "INSERT INTO runs VALUES ('r-done','n-done',NULL,'/repo','code','{}',NULL,'d',0,'worktree',NULL,NULL,NULL,'/repo/.worktrees/AC-001','t','completed',NULL,0,1,'2026-01-01T00:00:00Z','2026-01-01T00:05:00Z',NULL,'[]');",
    )
    .unwrap();

    // uq_gate_claims_one_active allows multiple closed claims, rejects second active claim.
    conn.execute_batch(
        "INSERT INTO gate_claims (run_id,node_id,claim_revision,worker_id,worktree,span_id,claim_tree,claimed_at,ended_at,outcome) VALUES ('run-ddl-1','task:T1:build',1,'w1','/wt','s1','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','2026-01-01T00:00:00Z','2026-01-01T00:01:00Z','rejected');
         INSERT INTO gate_claims (run_id,node_id,claim_revision,worker_id,worktree,span_id,claim_tree,claimed_at,ended_at,outcome) VALUES ('run-ddl-1','task:T1:build',2,'w1','/wt','s2','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','2026-01-01T00:02:00Z',NULL,'active');",
    )
    .unwrap();
    assert!(conn
        .execute_batch(
            "INSERT INTO gate_claims (run_id,node_id,claim_revision,worker_id,worktree,span_id,claim_tree,claimed_at,ended_at,outcome) VALUES ('run-ddl-1','task:T1:build',3,'w2','/wt','s3','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','2026-01-01T00:03:00Z',NULL,'active');"
        )
        .is_err());

    // uq_gate_traces_one_running allows multiple finished traces, rejects second running trace.
    conn.execute_batch(
        "INSERT INTO gate_traces (run_id,node_id,claim_revision,contract_revision,execution_digest,status,candidate_tree_before,candidate_tree_after,log_relpath,started_at,finished_at) VALUES ('run-ddl-1','task:T1:build',2,1,'d1','failed','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','l1.log','2026-01-01T00:02:00Z','2026-01-01T00:02:01Z');
         INSERT INTO gate_traces (run_id,node_id,claim_revision,contract_revision,execution_digest,status,candidate_tree_before,candidate_tree_after,log_relpath,started_at,finished_at) VALUES ('run-ddl-1','task:T1:build',2,1,'d2','running','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',NULL,'l2.log','2026-01-01T00:02:05Z',NULL);",
    )
    .unwrap();
    assert!(conn
        .execute_batch(
            "INSERT INTO gate_traces (run_id,node_id,claim_revision,contract_revision,execution_digest,status,candidate_tree_before,candidate_tree_after,log_relpath,started_at,finished_at) VALUES ('run-ddl-1','task:T1:build',2,1,'d3','running','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',NULL,'l3.log','2026-01-01T00:02:06Z',NULL);"
        )
        .is_err());

    // ON DELETE CASCADE cleans all child tables.
    conn.execute_batch("DELETE FROM runs WHERE run_id = 'run-ddl-1';")
        .unwrap();
    assert!(harness
        .load_run_graph(&RunId::new("run-ddl-1").unwrap())
        .unwrap()
        .is_none());

    // Domain newtypes are validated on read: tampered row fails closed.
    conn.execute_batch(
        "INSERT INTO runs VALUES ('bad id with spaces','n-bad',NULL,'/repo','code','{}',NULL,'d',0,'worktree',NULL,NULL,NULL,NULL,'t','active',NULL,0,1,'2026-01-01T00:00:00Z',NULL,NULL,'[]');",
    )
    .unwrap();
    assert!(harness
        .list_runs(&ListRunsReq::default())
        .is_err_and(|e| e.code == ErrorCode::WorkflowSchemaInvalid));
}

fn pre(
    generation: u64,
    node_version: u64,
    claim_revision: Option<u32>,
    worker: Option<&WorkerId>,
) -> StoragePreconditions {
    StoragePreconditions {
        expected_run_generation: generation,
        expected_node_versions: vec![NodeVersionExpectation {
            node_id: acdd_core::contracts::ids::NodeId::new(T1_BUILD).unwrap(),
            expected_version: node_version,
        }],
        expected_claim_revision: claim_revision,
        expected_contract_revision: claim_revision.map(|_| 1),
        expected_worker_id: worker.cloned(),
        required_predecessor_trees: Vec::new(),
    }
}

fn plan(preconditions: StoragePreconditions, node_patch: NodeStatusPatch) -> TransitionPlan {
    TransitionPlan {
        preconditions,
        bump_run_generation: true,
        new_run_status: None,
        new_root_cycle_count: None,
        completed_at: None,
        node_patches: vec![node_patch],
        dependency_patches: Vec::new(),
        claim_patches: Vec::new(),
        new_artifacts: Vec::new(),
        new_blackboard: Vec::new(),
        blackboard_patches: Vec::new(),
        new_subtasks: Vec::new(),
        significant_transition: true,
    }
}

fn admit_t1_build(
    harness: &RunHarness,
    preconditions: StoragePreconditions,
    claim_revision: u32,
    (worker, fingerprint): (&WorkerId, &str),
    (span_id, claimed_at): (&str, &str),
) -> u32 {
    harness
        .exec_tx(|tx| {
            tx.admit_claim(
                &RunId::new("run-cas-1").unwrap(),
                &preconditions,
                &ClaimInsertInput {
                    node_id: acdd_core::contracts::ids::NodeId::new(T1_BUILD).unwrap(),
                    claim_revision,
                    worker_id: worker.clone(),
                    session_fingerprint: Some(fingerprint.to_owned()),
                    worktree: T1_WORKTREE.to_owned(),
                    branch: None,
                    baseline_commit: Some(oid_commit('1')),
                    span_id: span_id.parse().expect("valid span id"),
                    claim_tree: oid_tree('a'),
                    claimed_at: claimed_at.to_owned(),
                },
            )
        })
        .unwrap()
        .claim_revision
}

fn worker(name: &str) -> WorkerId {
    WorkerId::new(name).unwrap()
}

/// Seed `run-cas-1` (T1 -> T2 dependency) and drive T1 build through claim revisions 1..=3.
fn harness_with_claim_rev3() -> RunHarness {
    let harness = RunHarness::in_memory().unwrap();
    let mut graph = RunHarness::build_sample_graph(
        "run-cas-1",
        "AC-002-cas",
        "/repo",
        Some("/repo/.worktrees/AC-002"),
        &["T1", "T2"],
    )
    .unwrap();
    graph.dependencies.push(TaskDependencyRecord {
        run_id: graph.run.run_id.clone(),
        task_ref: TaskRef::new("T2").unwrap(),
        depends_on_workspace: "/repo".to_owned(),
        depends_on_run_id: graph.run.run_id.clone(),
        depends_on_ref: acdd_core::contracts::ids::DepTaskTarget::Task(TaskRef::new("T1").unwrap()),
        satisfied: false,
    });
    harness.seed_run(&graph).unwrap();
    let rid = RunId::new("run-cas-1").unwrap();
    let (worker1, worker2) = (worker("worker-1"), worker("worker-2"));

    assert_eq!(
        admit_t1_build(
            &harness,
            pre(1, 1, Some(0), None),
            1,
            (&worker1, "host:10:1"),
            ("0123456789abcdef", "2026-11-17T10:01:00.000Z"),
        ),
        1
    );
    // Force-supersede active claim rev 1 -> rev 2, then mark_nodes_stale, then re-claim rev 3.
    assert_eq!(
        admit_t1_build(
            &harness,
            pre(2, 2, Some(1), Some(&worker1)),
            2,
            (&worker2, "host:11:1"),
            ("1123456789abcdef", "2026-11-17T10:01:10.000Z"),
        ),
        2
    );
    harness
        .exec_tx(|tx| {
            tx.mark_nodes_stale(
                &rid,
                &pre(3, 3, None, None),
                &[T1_BUILD.to_owned()],
                "2026-11-17T10:01:15.000Z",
            )
        })
        .unwrap();
    assert_eq!(
        harness.load_node(&rid, T1_BUILD).unwrap().unwrap().status,
        NodeStatus::Stale
    );
    assert_eq!(
        harness
            .latest_claim(&rid, T1_BUILD)
            .unwrap()
            .unwrap()
            .outcome,
        ClaimOutcome::Reopened
    );
    assert_eq!(
        admit_t1_build(
            &harness,
            pre(4, 4, Some(2), None),
            3,
            (&worker1, "host:10:1"),
            ("2123456789abcdef", "2026-11-17T10:01:20.000Z"),
        ),
        3
    );
    harness
}

#[test]
fn cas_claim_supersede_resolution_and_conflict_matrix() {
    let harness = harness_with_claim_rev3();
    let rid = RunId::new("run-cas-1").unwrap();
    let (worker1, worker2) = (worker("worker-1"), worker("worker-2"));

    // Resolve active run via task node worktree as well as run worktree.
    for worktree in ["/repo/.worktrees/AC-002", T1_WORKTREE] {
        assert_eq!(
            harness
                .resolve_active_run_by_worktree(worktree)
                .unwrap()
                .map(|r| r.run_id),
            Some(rid.clone())
        );
    }

    // Table-driven CAS conflict matrix for apply_transition_plan.
    let mut missing_predecessor = pre(5, 5, Some(3), Some(&worker1));
    missing_predecessor.required_predecessor_trees = vec![PredecessorTreeExpectation {
        node_id: acdd_core::contracts::ids::NodeId::new(T1_BUILD).unwrap(),
        expected_accepted_tree: oid_tree('f'),
    }];
    let stale_cases: Vec<(&str, StoragePreconditions)> = vec![
        // generation bumped to 5 by claim3
        ("stale_run_generation", pre(4, 5, Some(3), Some(&worker1))),
        // node version bumped to 5
        ("stale_node_version", pre(5, 4, Some(3), Some(&worker1))),
        ("wrong_worker_id", pre(5, 5, Some(3), Some(&worker2))),
        ("missing_predecessor_tree", missing_predecessor),
    ];

    for (label, preconditions) in stale_cases {
        let err = harness
            .exec_tx(|tx| {
                tx.apply_transition_plan(
                    &rid,
                    &plan(
                        preconditions.clone(),
                        NodeStatusPatch::status_only(T1_BUILD, NodeStatus::Completed),
                    ),
                )
            })
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BackendConflict, "case {label}");
    }
}

#[test]
fn cas_trace_transition_plan_pagination_and_archive_prune() {
    let harness = harness_with_claim_rev3();
    let rid = RunId::new("run-cas-1").unwrap();
    let worker1 = worker("worker-1");

    // Start & finish trace
    let trace = harness
        .exec_tx(|tx| {
            tx.start_trace(
                &pre(5, 5, Some(3), Some(&worker1)),
                &TraceStartInput {
                    run_id: rid.clone(),
                    node_id: acdd_core::contracts::ids::NodeId::new(T1_BUILD).unwrap(),
                    claim_revision: 3,
                    contract_revision: 1,
                    execution_digest: "exec1".to_owned(),
                    idempotency_key: None,
                    command_id: Some(
                        acdd_core::contracts::ids::CommandId::new("build_check").unwrap(),
                    ),
                    command_line: Some("cargo check".to_owned()),
                    action_id: None,
                    test_target: None,
                    candidate_tree_before: oid_tree('a'),
                    log_relpath: "logs/t1-build-rev3.log".to_owned(),
                    started_at: "2026-11-17T10:02:00.000Z".to_owned(),
                },
            )
        })
        .unwrap();
    let trace_id = trace.trace_row_id.unwrap();
    harness
        .exec_tx(|tx| {
            tx.finish_trace(&TraceFinishInput {
                trace_row_id: trace_id,
                status: TraceStatus::Passed,
                exit_code: Some(0),
                passed_tests: vec!["t1".to_owned()],
                failed_tests: Vec::new(),
                check_results: Vec::new(),
                candidate_tree_after: Some(oid_tree('b')),
                execution_digest: None,
                finished_at: "2026-11-17T10:02:05.000Z".to_owned(),
            })
        })
        .unwrap();
    assert_eq!(
        harness
            .latest_trace(&rid, T1_BUILD, 3)
            .unwrap()
            .unwrap()
            .status,
        TraceStatus::Passed
    );

    // Apply valid transition plan (completes node, closes claim, satisfies T1->T2 dep, adds subtask, blackboard, artifact)
    let mut node_patch = NodeStatusPatch::status_only(T1_BUILD, NodeStatus::Completed);
    node_patch.accepted_tree = Some(Some(oid_tree('b')));
    let bb_item = BlackboardRecord {
        id: None,
        run_id: rid.clone(),
        node_id: Some(acdd_core::contracts::ids::NodeId::new(T1_BUILD).unwrap()),
        recipient_node_id: None,
        subtask_ref: None,
        gate: Some("build".to_owned()),
        author: "worker-1".to_owned(),
        topic: BlackboardTopic::Notes,
        status: BlackboardStatus::Open,
        payload: "compiled cleanly".to_owned(),
        created_at: "2026-11-17T10:02:06.000Z".to_owned(),
        mentions: Vec::new(),
        thread_id: None,
        seq: 0,
    };
    let mut transition = plan(pre(5, 5, Some(3), Some(&worker1)), node_patch);
    transition.dependency_patches = vec![DependencySatisfiedPatch {
        depends_on_ref: TaskRef::new("T1").unwrap(),
        dependent_task_ref: Some(TaskRef::new("T2").unwrap()),
        satisfied: true,
    }];
    transition.claim_patches = vec![ClaimOutcomePatch {
        node_id: acdd_core::contracts::ids::NodeId::new(T1_BUILD).unwrap(),
        claim_revision: 3,
        outcome: ClaimOutcome::Passed,
        ended_at: "2026-11-17T10:02:06.000Z".to_owned(),
    }];
    transition.new_artifacts = vec![GateArtifactRecord {
        run_id: rid.clone(),
        node_id: acdd_core::contracts::ids::NodeId::new(T1_BUILD).unwrap(),
        claim_revision: 3,
        kind: ArtifactKind::Proof,
        payload_json: r#"{"ok":true}"#.to_owned(),
        snapshot_commit: None,
        created_at: "2026-11-17T10:02:06.000Z".to_owned(),
    }];
    transition.new_blackboard = vec![bb_item.clone()];
    transition.blackboard_patches = vec![BlackboardStatusPatch {
        id: 1,
        status: BlackboardStatus::Resolved,
    }];
    transition.new_subtasks = vec![SubtaskRecord {
        run_id: rid.clone(),
        node_id: acdd_core::contracts::ids::NodeId::new("task:T1").unwrap(),
        subtask_ref: SubtaskRef::new("S1").unwrap(),
        seq_order: 0,
        title: "implement store".to_owned(),
        status: SubtaskStatus::Completed,
        evidence: Some("verified".to_owned()),
        updated_at: "2026-11-17T10:02:06.000Z".to_owned(),
    }];
    harness
        .exec_tx(|tx| {
            tx.insert_blackboard(&BlackboardRecord {
                payload: "first note".to_owned(),
                ..bb_item.clone()
            })?;
            tx.apply_transition_plan(&rid, &transition)
        })
        .unwrap();

    // Pagination & generation pin checks
    let page = harness
        .list_blackboard(
            &rid,
            &BlackboardListReq {
                limit: 1,
                offset: 0,
                generation: Some(6),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.generation, 6);

    let drifted_bb = harness
        .list_blackboard(
            &rid,
            &BlackboardListReq {
                generation: Some(5),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(drifted_bb.code, ErrorCode::BackendConflict);

    let runs_page = harness
        .list_runs(&ListRunsReq {
            limit: 500, // clamped to 100
            generation: Some(6),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(runs_page.limit, 100);
    assert_eq!(runs_page.runs.len(), 1);
    assert_eq!(
        harness.max_spec_number("milestones", "AC").unwrap(),
        Some(2)
    );
    let obs = harness.observability_snapshot().unwrap();
    assert_eq!(obs.active_runs, 1);
    assert_eq!(obs.open_blackboard_items, 1);
    assert_eq!(obs.traces_by_status.get("passed"), Some(&1));

    // Archive & prune run -> tombstone recorded, active graph deleted, cleanup cleared
    harness
        .exec_tx(|tx| {
            tx.archive_and_prune_run(
                &StoragePreconditions {
                    expected_run_generation: 6,
                    expected_node_versions: Vec::new(),
                    expected_claim_revision: None,
                    expected_contract_revision: None,
                    expected_worker_id: None,
                    required_predecessor_trees: Vec::new(),
                },
                &RunTombstoneRecord {
                    run_id: rid.clone(),
                    run_name: RunName::new("AC-002-cas").unwrap(),
                    collection: Some("milestones".to_owned()),
                    workspace: "/repo".to_owned(),
                    spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-002").unwrap()),
                    title: "CAS".to_owned(),
                    profile_id: acdd_core::contracts::ids::ProfileId::new("code").unwrap(),
                    is_ephemeral: false,
                    generation: 6,
                    terminal_status: TerminalStatus::Completed,
                    target_base: Some("main".to_owned()),
                    target_base_commit: Some(oid_commit('1')),
                    archive_path: Some("docs/milestones/archive/AC-002-cas.md".to_owned()),
                    closed_commit: Some(oid_commit('2')),
                    cleanup_pending: true,
                    cleanup_manifest: Vec::new(),
                    summary_json: "{}".to_owned(),
                    metrics_json: "{}".to_owned(),
                    closed_at: "2026-11-17T10:03:00.000Z".to_owned(),
                },
            )?;
            tx.mark_tombstone_cleaned(&rid)
        })
        .unwrap();
    assert!(harness.load_run_graph(&rid).unwrap().is_none());
    assert!(
        !harness
            .load_tombstone(&rid)
            .unwrap()
            .unwrap()
            .cleanup_pending
    );
    assert_eq!(
        harness.max_spec_number("milestones", "AC").unwrap(),
        Some(2)
    );
}

#[test]
fn mark_tombstones_cleaned_batches_dedupes_and_rejects_missing_rows() {
    let harness = RunHarness::in_memory().unwrap();
    let rid1 = RunId::new("run-batch-1").unwrap();
    let rid2 = RunId::new("run-batch-2").unwrap();
    let missing = RunId::new("run-batch-missing").unwrap();
    let seed_tomb = |rid: &RunId, name: &str| {
        let mut graph =
            RunHarness::build_sample_graph(rid.as_str(), name, "/repo", None, &[]).unwrap();
        graph.run.spec_path = None;
        let generation = graph.run.generation;
        harness.seed_run(&graph).unwrap();
        let pre = StoragePreconditions {
            expected_run_generation: generation,
            expected_node_versions: Vec::new(),
            expected_claim_revision: None,
            expected_contract_revision: None,
            expected_worker_id: None,
            required_predecessor_trees: Vec::new(),
        };
        let tomb = RunTombstoneRecord {
            run_id: rid.clone(),
            run_name: RunName::new(name).unwrap(),
            collection: None,
            workspace: "/repo".to_owned(),
            spec_id: None,
            title: name.to_owned(),
            profile_id: acdd_core::contracts::ids::ProfileId::new("code").unwrap(),
            is_ephemeral: false,
            generation: generation + 1,
            terminal_status: TerminalStatus::Completed,
            target_base: Some("main".to_owned()),
            target_base_commit: Some(oid_commit('1')),
            archive_path: None,
            closed_commit: Some(oid_commit('2')),
            cleanup_pending: true,
            cleanup_manifest: Vec::new(),
            summary_json: "{}".to_owned(),
            metrics_json: "{}".to_owned(),
            closed_at: "2026-11-17T10:03:00.000Z".to_owned(),
        };
        harness
            .exec_tx(|tx| tx.archive_and_prune_run(&pre, &tomb))
            .unwrap();
    };
    seed_tomb(&rid1, "batch-1");
    seed_tomb(&rid2, "batch-2");

    // Empty batch is a no-op.
    harness
        .exec_tx(|tx| tx.mark_tombstones_cleaned(&[]))
        .unwrap();
    assert!(
        harness
            .load_tombstone(&rid1)
            .unwrap()
            .unwrap()
            .cleanup_pending
    );

    // Partial missing row fails closed without updating valid rows.
    let err = harness
        .exec_tx(|tx| tx.mark_tombstones_cleaned(&[rid1.clone(), missing.clone()]))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BackendConflict);
    assert!(
        harness
            .load_tombstone(&rid1)
            .unwrap()
            .unwrap()
            .cleanup_pending
    );

    // Deduplicated valid batch clears all tombstones in one transaction.
    harness
        .exec_tx(|tx| tx.mark_tombstones_cleaned(&[rid1.clone(), rid2.clone(), rid1.clone()]))
        .unwrap();
    assert!(
        !harness
            .load_tombstone(&rid1)
            .unwrap()
            .unwrap()
            .cleanup_pending
    );
    assert!(
        !harness
            .load_tombstone(&rid2)
            .unwrap()
            .unwrap()
            .cleanup_pending
    );
}
