//! Integration contract matrix for `Impulse` reducer, `TelemetryTap`, `OutboxTap`, and typed payloads.

use acdd_core::contracts::ids::{GateId, NodeCursor, NodeId, RunId, TaskRef, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::temp::ScopedTempDir;
use acdd_state::harness::RunHarness;
use acdd_state::machine::impulse::reduce_events;
use acdd_state::observability::taps::{OutboxTap, StateMetricsSnapshot, StateRunSnapshot};
use acdd_state::observability::{
    ActiveClaimSnapshot, TelemetryTap, TraceEventKind, TraceRecord, STATE_SNAPSHOT_SCHEMA_VERSION,
};
use acdd_state::types::{
    BlackboardPayload, CandidateTree, DecisionPayload, NodeStatus, RunStatus, TerminalStatus,
    TransitionEvent, TransitionEventEnvelope,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

struct RecordingOutbox {
    seen: AtomicUsize,
    fail: bool,
}

impl OutboxTap for RecordingOutbox {
    fn on_events(&self, events: &[TransitionEventEnvelope]) -> Result<(), AcddError> {
        self.seen.fetch_add(events.len(), Ordering::SeqCst);
        if self.fail {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                "simulated tap failure",
            ));
        }
        Ok(())
    }
}

#[test]
fn impulse_reduces_all_variants_deterministically_and_parses_typed_payloads() {
    let graph = RunHarness::build_sample_graph("r-imp", "imp", "/tmp/ws", Some("/tmp/ws"), &["t1"])
        .unwrap();
    let run_id = RunId::new("r-imp").unwrap();
    let nid = NodeId::new("task:t1:build").unwrap();
    let wid = WorkerId::new("w1").unwrap();

    // Per-variant reduction table asserting exact status, bump, and extended_scope.
    let cases = [
        (
            TransitionEvent::Claimed {
                node_id: nid.clone(),
                claim_revision: 2,
                worker_id: wid,
                scope: vec!["src/".into()],
            },
            Some(NodeStatus::InProgress),
            None,
            true,
        ),
        (
            TransitionEvent::ScopeAutoAdmitted {
                node_id: nid.clone(),
                paths: vec!["src/a.rs".into()],
            },
            Some(NodeStatus::Ready),
            None,
            false,
        ),
        (
            TransitionEvent::Verified {
                node_id: nid.clone(),
                claim_revision: 2,
                execution_digest: "d".repeat(64),
                passed: true,
            },
            None,
            None,
            false,
        ),
        (
            TransitionEvent::Passed {
                node_id: nid.clone(),
                claim_revision: 2,
                new_status: NodeStatus::Completed,
            },
            Some(NodeStatus::Completed),
            None,
            true,
        ),
        (
            TransitionEvent::Rejected {
                node_id: nid.clone(),
                claim_revision: 2,
                new_status: NodeStatus::Pending,
            },
            Some(NodeStatus::Pending),
            None,
            true,
        ),
        (
            TransitionEvent::BarrierParked {
                node_id: nid.clone(),
                reason: "wait".into(),
            },
            Some(NodeStatus::Pending),
            None,
            false,
        ),
        (
            TransitionEvent::Exhausted {
                node_id: nid.clone(),
                attempts: 5,
            },
            Some(NodeStatus::Escalated),
            None,
            true,
        ),
        (
            TransitionEvent::Settled {
                node_id: nid.clone(),
                final_status: NodeStatus::Completed,
            },
            Some(NodeStatus::Completed),
            None,
            true,
        ),
        (
            TransitionEvent::RunCompleted {
                terminal_status: TerminalStatus::Completed,
            },
            None,
            Some(RunStatus::Completed),
            true,
        ),
        (
            TransitionEvent::RunCompleted {
                terminal_status: TerminalStatus::Cleared,
            },
            None,
            Some(RunStatus::Cancelled),
            true,
        ),
    ];

    for (idx, (event, exp_status, exp_run_status, exp_bump)) in cases.into_iter().enumerate() {
        let env = TransitionEventEnvelope::new(idx as u64 + 1, run_id.clone(), event);
        let p1 = reduce_events(&graph, std::slice::from_ref(&env));
        let p2 = reduce_events(&graph, std::slice::from_ref(&env));
        assert_eq!(p1, p2);
        assert_eq!(p1.new_run_status, exp_run_status);
        assert_eq!(p1.bump_run_generation, exp_bump);
        assert_eq!(p1.node_patches.first().map(|p| p.new_status), exp_status);
        if matches!(env.event, TransitionEvent::ScopeAutoAdmitted { .. }) {
            let admitted = p1.node_patches[0].extended_scope.as_ref().unwrap();
            assert!(admitted.iter().any(|e| e.path == "src/a.rs"));
        }
    }

    assert_eq!(CandidateTree::from_tree_oid(None), CandidateTree::StateOnly);
    // Typed BlackboardPayload / DecisionPayload round-trip and fail-closed parsing.
    for payload in [
        BlackboardPayload::Note("note".into()),
        BlackboardPayload::Decision(DecisionPayload::Text("text".into())),
    ] {
        let json = serde_json::to_string(&payload).unwrap();
        let back: BlackboardPayload = serde_json::from_str(&json).unwrap();
        assert_eq!(back, payload);
    }
    assert!(matches!(
        BlackboardPayload::parse_decision("{bad json"),
        BlackboardPayload::Decision(DecisionPayload::Text(_))
    ));
    assert!(matches!(
        BlackboardPayload::parse_decision(r#"{"approved_max_net_loc": 500}"#),
        BlackboardPayload::Decision(DecisionPayload::BudgetOverride {
            approved_max_net_loc: 500
        })
    ));

    // GateClaim serializes `session_action: None` as JSON null.
    let trace = TraceRecord::new(
        run_id,
        None,
        TraceEventKind::GateClaim {
            node_cursor: NodeCursor::task(
                TaskRef::new("t1").unwrap(),
                vec![GateId::new("build").unwrap()],
            ),
            claim_revision: 1,
            worker_id: WorkerId::new("w1").unwrap(),
            worktree: "/tmp/ws".into(),
            session_action: None,
            session_reason: None,
        },
    );
    let val = serde_json::to_value(&trace).unwrap();
    assert!(val["event"]["session_action"].is_null());
}

#[test]
fn telemetry_tap_enforces_monotonic_write_seq_active_claim_and_outbox() {
    let tmp = ScopedTempDir::create("impulse-tap-test").unwrap();
    let run_id = RunId::new("r-tap").unwrap();
    let snap = |seq: u64| StateRunSnapshot {
        schema_version: STATE_SNAPSHOT_SCHEMA_VERSION,
        write_seq: seq,
        run_id: run_id.clone(),
        run_status: "active".into(),
        generation: seq,
    };
    let metrics = |seq: u64, active_claims: usize| StateMetricsSnapshot {
        schema_version: STATE_SNAPSHOT_SCHEMA_VERSION,
        write_seq: seq,
        run_id: run_id.clone(),
        nodes_by_status: BTreeMap::new(),
        active_claims,
    };
    assert!(TelemetryTap
        .publish_run_snapshot(tmp.path(), &snap(11), &metrics(11, 2))
        .unwrap());
    // Stale AND equal write_seq are skipped without error.
    assert!(!TelemetryTap
        .publish_run_snapshot(tmp.path(), &snap(10), &metrics(10, 0))
        .unwrap());
    assert!(!TelemetryTap
        .publish_run_snapshot(tmp.path(), &snap(11), &metrics(11, 0))
        .unwrap());
    let persisted: StateRunSnapshot = serde_json::from_slice(
        &std::fs::read(tmp.path().join(".acdd/state-snapshot.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(persisted.write_seq, 11);
    let persisted_metrics: StateMetricsSnapshot = serde_json::from_slice(
        &std::fs::read(tmp.path().join(".acdd/state-metrics.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(persisted_metrics.write_seq, 11);
    assert_eq!(persisted_metrics.active_claims, 2);

    // Corrupt snapshot recovers cleanly.
    std::fs::write(tmp.path().join(".acdd/state-snapshot.json"), b"{corrupt").unwrap();
    assert!(TelemetryTap
        .publish_run_snapshot(tmp.path(), &snap(12), &metrics(12, 1))
        .unwrap());

    let cursor_a = NodeCursor::task(
        TaskRef::new("t1").unwrap(),
        vec![GateId::new("build").unwrap()],
    );
    let cursor_b = NodeCursor::task(
        TaskRef::new("t2").unwrap(),
        vec![GateId::new("build").unwrap()],
    );
    let claim = ActiveClaimSnapshot {
        schema_version: STATE_SNAPSHOT_SCHEMA_VERSION,
        run_id: run_id.clone(),
        node_cursor: cursor_a.clone(),
        claim_revision: 1,
        worker_id: WorkerId::new("w1").unwrap(),
        scope: vec!["src/".into()],
    };
    TelemetryTap
        .write_active_claim(tmp.path(), Some(&claim), None)
        .unwrap();
    assert!(tmp.path().join(".acdd/run/active-claim.json").exists());
    // Mismatched sibling clear (cursor OR claim_revision) preserves the mirror; matching removes it.
    TelemetryTap
        .write_active_claim(tmp.path(), None, Some((&cursor_b, 1)))
        .unwrap();
    assert!(tmp.path().join(".acdd/run/active-claim.json").exists());
    TelemetryTap
        .write_active_claim(tmp.path(), None, Some((&cursor_a, 9)))
        .unwrap();
    assert!(tmp.path().join(".acdd/run/active-claim.json").exists());
    // Mismatched refresh also preserves the mirror.
    let mut wrong_claim = claim.clone();
    wrong_claim.claim_revision = 9;
    TelemetryTap
        .write_active_claim(tmp.path(), Some(&wrong_claim), Some((&cursor_a, 9)))
        .unwrap();
    let stored_after_mismatch: ActiveClaimSnapshot = serde_json::from_slice(
        &std::fs::read(tmp.path().join(".acdd/run/active-claim.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(stored_after_mismatch.claim_revision, 1);
    TelemetryTap
        .write_active_claim(tmp.path(), None, Some((&cursor_a, 1)))
        .unwrap();
    assert!(!tmp.path().join(".acdd/run/active-claim.json").exists());

    // Symlinked .acdd/run refuses deletion and leaves outside target intact.
    #[cfg(unix)]
    {
        let sym_wt = ScopedTempDir::create("impulse-sym-wt").unwrap();
        let outside = ScopedTempDir::create("impulse-outside").unwrap();
        let victim = outside.path().join("active-claim.json");
        std::fs::write(&victim, b"keep").unwrap();
        std::fs::create_dir_all(sym_wt.path().join(".acdd")).unwrap();
        std::os::unix::fs::symlink(outside.path(), sym_wt.path().join(".acdd/run")).unwrap();
        assert!(TelemetryTap
            .write_active_claim(sym_wt.path(), None, None)
            .is_err());
        assert!(victim.exists());
    }

    // ensure_git_info_exclude registers `.acdd/run/` idempotently.
    let git_dir = ScopedTempDir::create("impulse-git-dir").unwrap();
    TelemetryTap
        .ensure_git_info_exclude(git_dir.path())
        .unwrap();
    TelemetryTap
        .ensure_git_info_exclude(git_dir.path())
        .unwrap();
    let exclude = std::fs::read_to_string(git_dir.path().join("info/exclude")).unwrap();
    assert_eq!(exclude.matches(".acdd/run/").count(), 1);

    // observe_events applies plan post-transition and surfaces OutboxTap failure.
    let mut graph =
        RunHarness::build_sample_graph("r-tap", "tap", "/tmp/ws", Some("/tmp/ws"), &["t1"])
            .unwrap();
    // Seed an InProgress container with 0 Active GateClaimRecords so counting containers fails.
    if let Some(shard) = graph.nodes.iter_mut().find(|n| n.is_shard_root()) {
        shard.status = NodeStatus::InProgress;
    }
    let outbox = RecordingOutbox {
        seen: AtomicUsize::new(0),
        fail: true,
    };
    let env = TransitionEventEnvelope::new(
        13,
        run_id.clone(),
        TransitionEvent::RunCompleted {
            terminal_status: TerminalStatus::Completed,
        },
    );
    let build_env = TransitionEventEnvelope::new(
        13,
        run_id,
        TransitionEvent::Passed {
            node_id: NodeId::new("task:t1:build").unwrap(),
            claim_revision: 1,
            new_status: NodeStatus::Completed,
        },
    );
    assert!(TelemetryTap
        .observe_events(tmp.path(), &graph, &[build_env, env], Some(&outbox))
        .is_err());
    assert_eq!(outbox.seen.load(Ordering::SeqCst), 2);
    let post: StateRunSnapshot = serde_json::from_slice(
        &std::fs::read(tmp.path().join(".acdd/state-snapshot.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(post.run_status, "completed");
    assert_eq!(post.generation, graph.run.generation + 1);
    let post_metrics: StateMetricsSnapshot = serde_json::from_slice(
        &std::fs::read(tmp.path().join(".acdd/state-metrics.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        post_metrics.nodes_by_status.get("completed").copied(),
        Some(1)
    );
    // No active GateClaimRecord in graph => active_claims MUST be 0 (never counts InProgress nodes).
    assert_eq!(post_metrics.active_claims, 0);

    // publish_committed_graph publishes exact generation and status without +1 skew.
    assert!(TelemetryTap
        .publish_committed_graph(tmp.path(), &graph, 14)
        .unwrap());
    let exact: StateRunSnapshot = serde_json::from_slice(
        &std::fs::read(tmp.path().join(".acdd/state-snapshot.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(exact.generation, graph.run.generation);
    assert_eq!(exact.run_status, "active");
    let exact_metrics: StateMetricsSnapshot = serde_json::from_slice(
        &std::fs::read(tmp.path().join(".acdd/state-metrics.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(exact_metrics.active_claims, 0);

    // Concurrent writer/reader on WAL SqliteStateBackend: load_run_graph_with_seq must never
    // pair an older graph.run.generation with a newer _sqlite_meta.write_seq.
    {
        use acdd_state::store::sqlite::SqliteStateBackend;
        use acdd_state::store::traits::{StateBackend, StateReader};
        use acdd_state::types::{StoragePreconditions, TransitionPlan};
        use std::sync::{atomic::AtomicBool, Arc};

        let db_dir = ScopedTempDir::create("impulse-wal-seq").unwrap();
        let db_path = db_dir.path().join(".acdd/state.sqlite");
        let backend = Arc::new(SqliteStateBackend::open(&db_path).unwrap());
        let wal_run = RunId::new("r-wal-seq").unwrap();
        let sample = RunHarness::build_sample_graph(
            wal_run.as_str(),
            "wal-seq",
            "/tmp/ws",
            Some("/tmp/ws"),
            &["t1"],
        )
        .unwrap();
        backend.exec_tx(|tx| tx.insert_run_graph(&sample)).unwrap();
        let (base_g, base_seq) = backend.load_run_graph_with_seq(&wal_run).unwrap();
        let base_gen = base_g.unwrap().run.generation;

        let done = Arc::new(AtomicBool::new(false));
        let reader_backend = Arc::clone(&backend);
        let reader_done = Arc::clone(&done);
        let reader_run = wal_run.clone();
        let reader_handle = std::thread::spawn(move || {
            let mut reads = 0usize;
            while !reader_done.load(Ordering::Acquire) || reads < 5 {
                let (g_opt, seq) = reader_backend.load_run_graph_with_seq(&reader_run).unwrap();
                if let Some(g) = g_opt {
                    assert_eq!(
                        seq - base_seq,
                        g.run.generation - base_gen,
                        "torn snapshot: write_seq delta ({}) != generation delta ({})",
                        seq - base_seq,
                        g.run.generation - base_gen
                    );
                    reads += 1;
                }
            }
            reads
        });

        for expected_gen in base_gen..(base_gen + 25) {
            let mut plan = TransitionPlan::new(StoragePreconditions {
                expected_run_generation: expected_gen,
                expected_node_versions: Vec::new(),
                expected_claim_revision: None,
                expected_contract_revision: None,
                expected_worker_id: None,
                required_predecessor_trees: Vec::new(),
            });
            plan.bump_run_generation = true;
            backend
                .exec_tx(|tx| tx.apply_transition_plan(&wal_run, &plan))
                .unwrap();
        }
        done.store(true, Ordering::Release);
        let observed_reads = reader_handle.join().unwrap();
        assert!(observed_reads > 0);

        let (final_g, final_seq) = backend.load_run_graph_with_seq(&wal_run).unwrap();
        let final_g = final_g.unwrap();
        assert_eq!(final_g.run.generation, base_gen + 25);
        assert_eq!(final_seq, base_seq + 25);
        // Out-of-order publish_committed_graph skips stale seqs.
        let pub_dir = ScopedTempDir::create("impulse-wal-pub").unwrap();
        assert!(TelemetryTap
            .publish_committed_graph(pub_dir.path(), &final_g, final_seq)
            .unwrap());
        assert!(!TelemetryTap
            .publish_committed_graph(pub_dir.path(), &sample, base_seq)
            .unwrap());
    }
}

#[test]
fn telemetry_live_save_none_lifecycle_matches_db_and_excludes_mirror() {
    use super::common::{base_config, build_provider_with_mock, init_git_repo, make_temp_dir};
    use acdd_state::store::sqlite::SqliteStateReader;
    use acdd_state::store::traits::StateReader;
    use acdd_state::types::{
        ClaimOutcome, FindingItem, FindingSeverity, RejectionFindings, RejectionKind, SubmitAction,
    };
    use acdd_state::usecases::dto::{ClaimReq, ExtendScopeReq, StartReq, SubmitReq};
    use acdd_state::usecases::{StateCommand, StateCommandOutput, StateEngine};

    let tmp = make_temp_dir("impulse-live-e2e");
    let root = tmp.path();
    init_git_repo(root, "main");
    let wf = root.join("save-none.yaml");
    std::fs::write(
        &wf,
        "version: 2\ninherit: base\ngit:\n  isolation: in_place\nagents:\n  w: { mode: subagent }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: polish\n          proof: none\n          save: none\n          agent: w\n          pass: review\n        - id: review\n          proof: none\n          save: none\n          agent: w\n          fail: polish\n",
    )
    .unwrap();
    let cfg = base_config(root);
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let engine = StateEngine::open(cfg.clone(), provider).unwrap();
    let reader = SqliteStateReader::new(root.join(".acdd/state.sqlite"));

    let assert_files_match_db = |label: &str, run_id: &RunId| {
        let graph = reader.load_run_graph(run_id).unwrap().unwrap();
        let snap: StateRunSnapshot =
            serde_json::from_slice(&std::fs::read(root.join(".acdd/state-snapshot.json")).unwrap())
                .unwrap();
        let metrics: StateMetricsSnapshot =
            serde_json::from_slice(&std::fs::read(root.join(".acdd/state-metrics.json")).unwrap())
                .unwrap();
        assert_eq!(snap.generation, graph.run.generation, "{label}: generation");
        assert_eq!(
            snap.run_status,
            graph.run.status.as_str(),
            "{label}: status"
        );
        let db_active = graph
            .claims
            .iter()
            .filter(|c| c.outcome == ClaimOutcome::Active)
            .count();
        assert_eq!(metrics.active_claims, db_active, "{label}: active_claims");
        let mut db_nodes = BTreeMap::new();
        for n in &graph.nodes {
            *db_nodes
                .entry(n.status.as_str().to_owned())
                .or_insert(0usize) += 1;
        }
        assert_eq!(
            metrics.nodes_by_status, db_nodes,
            "{label}: nodes_by_status"
        );
    };
    let claim = |rid: &RunId, node: &str, w: &WorkerId| {
        StateCommand::Claim(ClaimReq {
            run: Some(rid.to_string()),
            node: Some(format!("goal.{node}")),
            worker_id: w.clone(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        })
    };
    let submit = |rid: &RunId, node: &str, action: SubmitAction, w: &WorkerId, rej| {
        StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.to_string()),
            node: format!("goal.{node}"),
            action,
            worker_id: w.clone(),
            claim_revision: None,
            test_target: None,
            rejection_findings: rej,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            worktree: None,
            allow_main: false,
        }))
    };
    let extend = |rid: &RunId, node: &str, path: &str, w: Option<WorkerId>| {
        StateCommand::ExtendScope(ExtendScopeReq {
            run: Some(rid.to_string()),
            node: format!("goal.{node}"),
            paths: vec![path.into()],
            reason: "scope".into(),
            worker_id: w,
        })
    };

    let StateCommandOutput::Start(started) = engine
        .execute(StateCommand::Start(StartReq {
            goal: Some("save-none parity".into()),
            workflow: Some("save-none.yaml".into()),
            scope: vec!["src/".into()],
            in_place: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected Start")
    };
    let (rid, w1, w2) = (
        started.run.run_id,
        WorkerId::new("w1").unwrap(),
        WorkerId::new("w2").unwrap(),
    );

    engine.execute(claim(&rid, "polish", &w1)).unwrap();
    let exclude = std::fs::read_to_string(root.join(".git/info/exclude")).unwrap();
    assert!(exclude.lines().any(|l| l.trim() == ".acdd/run/"));
    assert!(root.join(".acdd/run/active-claim.json").exists());
    assert_files_match_db("claim polish", &rid);

    engine
        .execute(extend(&rid, "polish", "src/b.rs", Some(w1.clone())))
        .unwrap();
    let mirror: ActiveClaimSnapshot =
        serde_json::from_slice(&std::fs::read(root.join(".acdd/run/active-claim.json")).unwrap())
            .unwrap();
    assert!(mirror.scope.iter().any(|s| s == "src/b.rs"));
    assert_files_match_db("extend polish", &rid);

    engine
        .execute(submit(&rid, "polish", SubmitAction::Pass, &w1, None))
        .unwrap();
    assert!(!root.join(".acdd/run/active-claim.json").exists());
    assert_files_match_db("pass polish", &rid);

    engine
        .execute(extend(&rid, "polish", "src/c.rs", None))
        .unwrap();
    assert!(!root.join(".acdd/run/active-claim.json").exists());
    assert_files_match_db("extend completed polish", &rid);

    engine.execute(claim(&rid, "review", &w2)).unwrap();
    let rej = Some(RejectionFindings {
        kind: RejectionKind::defect(),
        summary: "fix".into(),
        items: vec![FindingItem {
            severity: FindingSeverity::High,
            path: Some("src/a.rs".into()),
            message: "defect".into(),
            remediation: "fix it".into(),
        }],
        blackboard_message_id: None,
    });
    engine
        .execute(submit(&rid, "review", SubmitAction::Reject, &w2, rej))
        .unwrap();
    assert!(!root.join(".acdd/run/active-claim.json").exists());
    assert_files_match_db("reject review", &rid);

    // Terminal pass: completed run publishes exact DB status, node counts, and active_claims == 0.
    // Execute live StateCommand::Verify (save: none proof: none) before passing polish.
    engine.execute(claim(&rid, "polish", &w1)).unwrap();
    let StateCommandOutput::Verify(ver) = engine
        .execute(StateCommand::Verify(acdd_state::usecases::dto::VerifyReq {
            run: Some(rid.to_string()),
            node: "goal.polish".into(),
            worker_id: Some(w1.clone()),
            test_target: None,
            claim_revision: None,
            worktree: None,
        }))
        .unwrap()
    else {
        panic!("expected Verify")
    };
    assert!(ver.passed);
    engine
        .execute(submit(&rid, "polish", SubmitAction::Pass, &w1, None))
        .unwrap();
    engine.execute(claim(&rid, "review", &w2)).unwrap();
    engine
        .execute(submit(&rid, "review", SubmitAction::Pass, &w2, None))
        .unwrap();
    assert!(!root.join(".acdd/run/active-claim.json").exists());
    assert_files_match_db("terminal pass review", &rid);

    // Default EventLogOutboxTap persisted versioned JSONL events across the live lifecycle.
    let events_path = root.join(format!(".acdd/run/{}/events.jsonl", rid.as_str()));
    assert!(
        events_path.exists(),
        "live StateEngine must persist events.jsonl via EventLogOutboxTap"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&events_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "events.jsonl must be 0o600");
    }
    let logged_lines: Vec<TransitionEventEnvelope> = std::fs::read_to_string(&events_path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(
        logged_lines.iter().all(|e| e.schema_version == 1),
        "all logged envelopes must be schema_version = 1"
    );
    assert!(
        logged_lines
            .iter()
            .any(|e| matches!(e.event, TransitionEvent::Claimed { .. })),
        "expected live Claimed event"
    );
    assert!(
        logged_lines
            .iter()
            .any(|e| matches!(e.event, TransitionEvent::ScopeAutoAdmitted { .. })),
        "expected live ScopeAutoAdmitted event"
    );
    assert!(
        logged_lines
            .iter()
            .any(|e| matches!(e.event, TransitionEvent::Verified { passed: true, .. })),
        "expected live Verified(passed=true) event"
    );
    assert!(
        logged_lines
            .iter()
            .any(|e| matches!(e.event, TransitionEvent::Passed { .. })),
        "expected live Passed event"
    );
    assert!(
        logged_lines
            .iter()
            .any(|e| matches!(e.event, TransitionEvent::Rejected { .. })),
        "expected live Rejected event"
    );
    assert!(
        logged_lines
            .iter()
            .any(|e| matches!(e.event, TransitionEvent::Settled { .. })),
        "expected live Settled event"
    );
    assert!(
        logged_lines
            .iter()
            .any(|e| matches!(e.event, TransitionEvent::RunCompleted { .. })),
        "expected live RunCompleted event"
    );

    // Verify escalating submit(Reject) emits BOTH Rejected and Exhausted via OutboxTap.
    let esc_tmp = make_temp_dir("impulse-esc-e2e");
    let esc_root = esc_tmp.path();
    init_git_repo(esc_root, "main");
    let esc_wf = esc_root.join("esc.yaml");
    std::fs::write(
        &esc_wf,
        "version: 2\ninherit: base\ngit:\n  isolation: in_place\nagents:\n  w: { mode: subagent }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: polish\n          proof: none\n          save: none\n          agent: w\n          max_attempts: 1\n",
    )
    .unwrap();
    let esc_events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    struct CaptureOutbox(std::sync::Arc<std::sync::Mutex<Vec<TransitionEventEnvelope>>>);
    impl OutboxTap for CaptureOutbox {
        fn on_events(&self, events: &[TransitionEventEnvelope]) -> Result<(), AcddError> {
            self.0.lock().unwrap().extend_from_slice(events);
            Ok(())
        }
    }
    let esc_cfg = base_config(esc_root);
    let engine_esc = StateEngine::open(
        esc_cfg.clone(),
        build_provider_with_mock(&esc_cfg.modules).1,
    )
    .unwrap()
    .with_outbox_tap(std::sync::Arc::new(CaptureOutbox(esc_events.clone())));
    let StateCommandOutput::Start(esc_started) = engine_esc
        .execute(StateCommand::Start(StartReq {
            goal: Some("esc".into()),
            workflow: Some("esc.yaml".into()),
            scope: vec!["src/".into()],
            in_place: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected Start")
    };
    let esc_rid = esc_started.run.run_id;
    engine_esc.execute(claim(&esc_rid, "polish", &w1)).unwrap();
    let esc_rej = Some(RejectionFindings {
        kind: RejectionKind::defect(),
        summary: "fatal".into(),
        items: vec![FindingItem {
            severity: FindingSeverity::High,
            path: Some("src/a.rs".into()),
            message: "defect".into(),
            remediation: "fix it".into(),
        }],
        blackboard_message_id: None,
    });
    engine_esc
        .execute(submit(
            &esc_rid,
            "polish",
            SubmitAction::Reject,
            &w1,
            esc_rej,
        ))
        .unwrap();
    let captured = esc_events.lock().unwrap();
    assert!(
        captured
            .iter()
            .any(|e| matches!(e.event, TransitionEvent::Rejected { .. })),
        "expected Rejected on escalating reject: {:?}",
        *captured
    );
    assert!(
        captured
            .iter()
            .any(|e| matches!(e.event, TransitionEvent::Exhausted { .. })),
        "expected Exhausted on escalating reject: {:?}",
        *captured
    );

    // Root-container child gate claim (`plan.draft`): no false Settled(root:plan -> InProgress),
    // and idempotent re-claim emits zero extra Claimed events.
    let rc_tmp = make_temp_dir("impulse-root-container-claim");
    let rc_root = rc_tmp.path();
    init_git_repo(rc_root, "main");
    std::fs::write(
        rc_root.join("rc.yaml"),
        "version: 2\ninherit: base\ngit:\n  isolation: in_place\nagents:\n  w: { mode: subagent }\ngates:\n  - id: plan\n    gates:\n      - id: draft\n        proof: none\n        save: none\n        agent: w\n      - id: check\n        proof: none\n        save: none\n        agent: w\n",
    )
    .unwrap();
    let rc_events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let rc_cfg = base_config(rc_root);
    let rc_engine = StateEngine::open(rc_cfg.clone(), build_provider_with_mock(&rc_cfg.modules).1)
        .unwrap()
        .with_outbox_tap(std::sync::Arc::new(CaptureOutbox(rc_events.clone())));
    let rc_reader = SqliteStateReader::new(rc_root.join(".acdd/state.sqlite"));
    let StateCommandOutput::Start(rc_started) = rc_engine
        .execute(StateCommand::Start(StartReq {
            goal: Some("rc".into()),
            workflow: Some("rc.yaml".into()),
            scope: vec!["src/".into()],
            in_place: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected Start")
    };
    let rc_rid = rc_started.run.run_id;
    let draft_claim = StateCommand::Claim(ClaimReq {
        run: Some(rc_rid.to_string()),
        node: Some("plan.draft".into()),
        worker_id: w1.clone(),
        session_fingerprint: Some("fp-rc".into()),
        force: false,
        steal_remote: false,
        worktree: None,
        detail: Default::default(),
    });
    rc_engine.execute(draft_claim).unwrap();
    let draft_reclaim = StateCommand::Claim(ClaimReq {
        run: Some(rc_rid.to_string()),
        node: Some("plan.draft".into()),
        worker_id: w1.clone(),
        session_fingerprint: Some("fp-rc".into()),
        force: false,
        steal_remote: false,
        worktree: None,
        detail: Default::default(),
    });
    rc_engine.execute(draft_reclaim).unwrap();
    let rc_graph = rc_reader.load_run_graph(&rc_rid).unwrap().unwrap();
    let rc_captured = rc_events.lock().unwrap();
    assert_eq!(
        rc_captured
            .iter()
            .filter(|e| matches!(e.event, TransitionEvent::Claimed { .. }))
            .count(),
        1,
        "idempotent re-claim must emit zero extra Claimed events: {:?}",
        *rc_captured
    );
    for env in rc_captured.iter() {
        if let TransitionEvent::Settled {
            node_id,
            final_status,
        } = &env.event
        {
            let db_node = rc_graph
                .nodes
                .iter()
                .find(|n| n.node_id == *node_id)
                .unwrap();
            assert_eq!(
                *final_status, db_node.status,
                "Settled event for {node_id} must match committed DB status"
            );
        }
    }

    // Atomic load_run_graph_with_seq returns consistent graph + write_seq from one read tx.
    let (atomic_graph, atomic_seq) = reader.load_run_graph_with_seq(&rid).unwrap();
    assert!(atomic_graph.is_some());
    assert!(atomic_seq >= atomic_graph.unwrap().run.generation);

    // Passive failing OutboxTap records a warning and never rolls back state transition.
    let failing_tap = std::sync::Arc::new(RecordingOutbox {
        seen: AtomicUsize::new(0),
        fail: true,
    });
    let engine_fail =
        StateEngine::open(cfg, build_provider_with_mock(&base_config(root).modules).1)
            .unwrap()
            .with_outbox_tap(failing_tap.clone());
    let StateCommandOutput::Start(s2) = engine_fail
        .execute(StateCommand::Start(StartReq {
            goal: Some("passive outbox".into()),
            workflow: Some("save-none.yaml".into()),
            scope: vec!["src/".into()],
            in_place: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected Start")
    };
    let rid2 = s2.run.run_id;
    engine_fail.execute(claim(&rid2, "polish", &w1)).unwrap();
    let StateCommandOutput::Submit(sub) = engine_fail
        .execute(submit(&rid2, "polish", SubmitAction::Pass, &w1, None))
        .unwrap()
    else {
        panic!("expected Submit")
    };
    assert_eq!(sub.new_node_status, NodeStatus::Completed);
    assert!(
        sub.warnings
            .iter()
            .any(|w| w.contains("post-commit outbox tap failed")),
        "passive OutboxTap failure must surface as a warning without rollback: {:?}",
        sub.warnings
    );
    assert!(failing_tap.seen.load(Ordering::SeqCst) >= 2);
}

#[test]
fn telemetry_publish_repairs_partial_metrics_failure_at_same_write_seq() {
    let tmp = ScopedTempDir::create("impulse-partial-publish").unwrap();
    let run_id = RunId::new("r-part").unwrap();
    let snap = |seq: u64| StateRunSnapshot {
        schema_version: STATE_SNAPSHOT_SCHEMA_VERSION,
        write_seq: seq,
        run_id: run_id.clone(),
        run_status: "active".into(),
        generation: seq,
    };
    let metrics = |seq: u64, active_claims: usize| StateMetricsSnapshot {
        schema_version: STATE_SNAPSHOT_SCHEMA_VERSION,
        write_seq: seq,
        run_id: run_id.clone(),
        nodes_by_status: BTreeMap::new(),
        active_claims,
    };

    // Simulate partial write: state-snapshot.json committed at seq 20, state-metrics.json missing.
    std::fs::create_dir_all(tmp.path().join(".acdd")).unwrap();
    std::fs::write(
        tmp.path().join(".acdd/state-snapshot.json"),
        serde_json::to_vec(&snap(20)).unwrap(),
    )
    .unwrap();
    // Retrying at the SAME write_seq 20 MUST repair missing state-metrics.json and return Ok(true).
    assert!(TelemetryTap
        .publish_run_snapshot(tmp.path(), &snap(20), &metrics(20, 3))
        .unwrap());
    let repaired: StateMetricsSnapshot = serde_json::from_slice(
        &std::fs::read(tmp.path().join(".acdd/state-metrics.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(repaired.write_seq, 20);
    assert_eq!(repaired.active_claims, 3);
    // Now both mirrors match seq 20 -> repeating returns Ok(false).
    assert!(!TelemetryTap
        .publish_run_snapshot(tmp.path(), &snap(20), &metrics(20, 99))
        .unwrap());
    // Older seq returns Ok(false).
    assert!(!TelemetryTap
        .publish_run_snapshot(tmp.path(), &snap(19), &metrics(19, 99))
        .unwrap());
}
