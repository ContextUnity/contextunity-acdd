use crate::machine::submit::parse_findings_artifact;
use crate::types::{FindingItem, FindingSeverity, RejectionKind};

#[test]
fn parse_findings_artifact_handles_reset_fields_and_malformed_json() {
    let payload = serde_json::json!({
        "kind": RejectionKind::architectural_drift(),
        "summary": "drift",
        "blackboard_message_id": null,
        "items": vec![FindingItem {
            severity: FindingSeverity::High,
            path: Some("src/lib.rs".to_owned()),
            message: "bypassed owner".to_owned(),
            remediation: "reset".to_owned(),
        }],
        "reset_worker_context": true,
        "reset_gate_id": "build",
    })
    .to_string();

    let parsed = parse_findings_artifact(&payload).expect("valid findings artifact");
    assert!(parsed.reset_worker_context);
    assert_eq!(
        parsed.reset_gate_id.as_ref().map(|g| g.as_str()),
        Some("build")
    );
    assert_eq!(parsed.findings.kind, RejectionKind::architectural_drift());
    assert!(parse_findings_artifact("not json").is_none());
}

#[cfg(feature = "store-sqlite")]
#[test]
fn swarm_fallback_resolves_unique_definitions_and_fails_closed_on_ambiguity() {
    use crate::harness::RunHarness;
    use crate::machine::{tree::gate_def::resolve_gate_def_in_snapshot, MachineGateDef};
    use crate::types::{IsolationMode, NodeKind};
    use crate::usecases::archive_notes::tests::sample_snapshot;
    use acdd_core::contracts::ids::{GateId, RunId};
    use acdd_core::errors::ErrorCode;
    use acdd_core::{SwarmDef, WithSource};

    let gate = |id: &str| MachineGateDef::minimal(GateId::new(id).unwrap());
    let swarm = |id: &str, gates: Vec<MachineGateDef>| {
        let mut container = gate(id);
        let over = WithSource::Expr("spec.tasks".to_owned());
        container.swarm = Some(SwarmDef {
            over,
            gates,
            max_concurrency: None,
            supervisor: None,
        });
        container
    };
    let unlinked = sample_snapshot(&RunId::new("run-swarm-fallback").unwrap());
    let mut linked = unlinked.clone();
    let mut swarm_node = linked.nodes[0].clone();
    (swarm_node.node_id, swarm_node.gate_id) = (
        acdd_core::contracts::ids::NodeId::new("tasks#0").unwrap(),
        acdd_core::contracts::ids::NodeGateId::new("b").unwrap(),
    );
    (swarm_node.kind, swarm_node.task_ref) = (NodeKind::Container, None);
    linked.nodes[0].parent_id = Some(swarm_node.node_id.clone());
    linked.nodes.push(swarm_node);
    let mut profile = RunHarness::canonical_machine_profile(IsolationMode::Worktree);
    let siblings = || {
        vec![
            swarm("a", vec![gate("deliver")]),
            swarm("b", vec![gate("deliver")]),
        ]
    };
    let nested = vec![swarm(
        "a",
        vec![gate("deliver"), swarm("inner", vec![gate("deliver")])],
    )];
    for (snapshot, gates, resolves) in [
        (&unlinked, vec![swarm("a", vec![gate("deliver")])], true),
        (&linked, siblings(), true),
        (&unlinked, siblings(), false),
        (&unlinked, nested, false),
        (&unlinked, vec![gate("deliver")], false),
    ] {
        profile.gates = gates;
        let node = snapshot
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "task:T1:deliver")
            .unwrap();
        match resolve_gate_def_in_snapshot(snapshot, &profile, node) {
            Ok(found) => assert!(resolves && found.id.as_str() == "deliver"),
            Err(err) => assert!(!resolves && err.code == ErrorCode::WorkflowSchemaInvalid),
        }
    }
}
