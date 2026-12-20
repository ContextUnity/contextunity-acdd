//! Compact in-memory unit tests for crate-internal `usecases` helpers
//! (`check_post_runner_completion`, `resolve_commands`, and `is_context_reset_required`).

use crate::harness::RunHarness;
use crate::store::traits::StateBackend;
use crate::types::{RunGraphSnapshot, RunTombstoneRecord, StoragePreconditions, TerminalStatus};
use crate::workflow::{resolve_workflow_from_str_with_dirs, CommandDef};
use acdd_core::contracts::ids::{RunId, RunName};
use acdd_core::errors::ErrorCode;
use serde_json::json;
use std::collections::BTreeMap;

/// Synthetic workspace label; these tests never touch the filesystem.
const FAKE_WORKSPACE: &str = "/nonexistent/acdd-usecases-unit";

fn empty_preconditions(expected_run_generation: u64) -> StoragePreconditions {
    StoragePreconditions {
        expected_run_generation,
        expected_node_versions: Vec::new(),
        expected_claim_revision: None,
        expected_contract_revision: None,
        expected_worker_id: None,
        required_predecessor_trees: Vec::new(),
    }
}

fn seed_minimal_graph(rid: &str, rname: &str, ws: &str) -> RunGraphSnapshot {
    RunHarness::build_sample_graph(rid, rname, ws, None, &["t1"]).unwrap()
}

#[test]
fn check_post_runner_completion_tombstone_matrix() {
    let harness = RunHarness::in_memory().unwrap();
    let spawn_ok = crate::runner::RoleSpawnOutcome {
        exit_code: Some(0),
        timed_out: false,
        agent_session_id: acdd_core::contracts::ids::SessionId::new("sess-1").unwrap(),
        log_relpath: "logs/run.log".to_owned(),
    };
    for (idx, (rid_str, rname, st, expect_ok)) in [
        (
            "run-pruned-done",
            "AC-DONE",
            TerminalStatus::Completed,
            true,
        ),
        (
            "run-pruned-cleared",
            "AC-CLR",
            TerminalStatus::Cleared,
            false,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let tomb = RunTombstoneRecord {
            run_id: RunId::new(rid_str).unwrap(),
            run_name: RunName::new(rname).unwrap(),
            collection: Some("milestones".to_owned()),
            workspace: FAKE_WORKSPACE.to_owned(),
            spec_id: None,
            title: format!("{rname} title"),
            profile_id: acdd_core::contracts::ids::ProfileId::new("default").unwrap(),
            is_ephemeral: false,
            generation: 1,
            terminal_status: st,
            target_base: None,
            target_base_commit: None,
            archive_path: None,
            closed_commit: None,
            cleanup_pending: false,
            cleanup_manifest: Vec::new(),
            summary_json: "{}".to_owned(),
            metrics_json: "{}".to_owned(),
            closed_at: "2026-11-17T10:00:00.000Z".to_owned(),
        };
        let mut g = seed_minimal_graph(rid_str, rname, FAKE_WORKSPACE);
        g.run.worktree = Some(format!("{FAKE_WORKSPACE}-{idx}"));
        harness.seed_run(&g).unwrap();
        harness
            .exec_tx(|tx| tx.archive_and_prune_run(&empty_preconditions(g.run.generation), &tomb))
            .unwrap();
        let res = crate::usecases::run::check_post_runner_completion(
            &harness,
            &tomb.run_id,
            "root:handoff",
            1,
            &spawn_ok,
        );
        if expect_ok {
            assert!(res.unwrap());
        } else {
            assert_eq!(res.unwrap_err().code, ErrorCode::RunnerNoSubmission);
        }
    }
}

#[test]
fn resolve_commands_context_reset_and_v060_compat_unit() {
    // `{scope_target}` changes rendered command lines inside `resolve_commands` (`execution_digest` sensitivity).
    let mut scope_prof = resolve_workflow_from_str_with_dirs(
        "version: 2\ninherit: code\ngit: { isolation: in_place, worktrees: manual }\ncommands:\n  test:\n    command: \"true\"\n    test_filter: \"--filter {test}\"\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: none\n        - id: review\n          agent: independent_reviewer\n          proof: none\n",
        "loc",
        None,
        None,
        None,
        None,
    )
    .unwrap();
    scope_prof.commands.insert(
        "scoped".to_owned(),
        CommandDef::Detailed(Box::new(crate::workflow::schema::DetailedCommandDef {
            command: "cargo check {scope_target}".to_owned(),
            description: None,
            timeout_seconds: None,
            test_filter: None,
            scope_args_by_pattern: BTreeMap::from([("src/**".to_owned(), "--lib".to_owned())]),
        })),
    );
    let scope_gate = crate::workflow::GateDef {
        id: "scoped_gate".to_owned(),
        command: Some("scoped".to_owned()),
        ..Default::default()
    };
    let cmds_src = crate::usecases::verify::resolve_commands(
        &scope_prof,
        &scope_gate,
        &["src/lib.rs".to_owned()],
        None,
    )
    .unwrap();
    let cmds_docs = crate::usecases::verify::resolve_commands(
        &scope_prof,
        &scope_gate,
        &["docs/readme.md".to_owned()],
        None,
    )
    .unwrap();
    assert_ne!(cmds_src, cmds_docs);

    // Custom non-`builder` role context reset uses persisted `reset_gate_id` when present, falling back to `builder` only when absent.
    let mut reset_snap = seed_minimal_graph("run-loc-unit", "AC-LOC", FAKE_WORKSPACE);
    let loc_rid = reset_snap.run.run_id.clone();
    let impl_node = reset_snap
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "task:t1:build")
        .unwrap()
        .clone();
    reset_snap.nodes.push(crate::types::GateNodeRecord {
        node_id: acdd_core::contracts::ids::NodeId::new("task:t1:review").unwrap(),
        gate_id: acdd_core::contracts::ids::NodeGateId::new("review").unwrap(),
        seq_order: impl_node.seq_order + 1,
        ..impl_node.clone()
    });
    let mut impl_gate = crate::workflow::GateDef {
        id: "build".to_owned(),
        agent: Some("implementer".to_owned()),
        ..Default::default()
    };
    reset_snap.artifacts.push(crate::types::GateArtifactRecord {
        run_id: loc_rid.clone(),
        node_id: acdd_core::contracts::ids::NodeId::new("task:t1:review").unwrap(),
        claim_revision: 9,
        kind: crate::types::ArtifactKind::Findings,
        payload_json: json!({
            "kind": "architectural_drift",
            "reset_worker_context": true,
            "reset_gate_id": "build",
            "summary": "custom role drift",
            "items": [{ "severity": "high", "message": "drift", "remediation": "rebuild" }]
        })
        .to_string(),
        snapshot_commit: None,
        created_at: "2099-01-01T00:00:00Z".to_owned(),
    });
    assert!(crate::usecases::commands::is_context_reset_required(
        &reset_snap,
        &impl_node,
        &impl_gate
    ));
    reset_snap.artifacts.last_mut().unwrap().payload_json = json!({
        "kind": "architectural_drift",
        "reset_worker_context": true,
        "summary": "legacy without reset_gate_id",
        "items": [{ "severity": "high", "message": "drift", "remediation": "rebuild" }]
    })
    .to_string();
    assert!(!crate::usecases::commands::is_context_reset_required(
        &reset_snap,
        &impl_node,
        &impl_gate
    ));
    impl_gate.agent = Some("builder".to_owned());
    assert!(crate::usecases::commands::is_context_reset_required(
        &reset_snap,
        &impl_node,
        &impl_gate
    ));
}
