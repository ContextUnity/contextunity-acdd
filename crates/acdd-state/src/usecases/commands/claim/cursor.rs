//! Cursor resolution and ready-gate auto-selection for `claim` commands.

use crate::machine::schedule::compute_schedule_with_specs;
use crate::types::{NodeKind, NodeStatus, RunGraphSnapshot, ValidatedObservations};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::lifecycle::parse_cursor_for_snapshot;
use acdd_core::contracts::ids::NodeCursor;
use acdd_core::errors::{AcddError, ErrorCode};

pub(super) fn resolve_claim_cursor(
    config: &StateEngineConfig,
    snapshot: &RunGraphSnapshot,
    sched_obs: &ValidatedObservations,
    node: Option<&str>,
    container: Option<&str>,
) -> Result<NodeCursor, AcddError> {
    if let Some(raw) = node {
        return parse_cursor_for_snapshot(snapshot, raw);
    }
    auto_select_ready_cursor_in(config, snapshot, sched_obs, container)
}

/// Auto-select the next ready gate cursor, optionally restricted to a swarm container subtree.
pub(super) fn auto_select_ready_cursor_in(
    config: &StateEngineConfig,
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    container: Option<&str>,
) -> Result<NodeCursor, AcddError> {
    let scope = container
        .map(|raw| crate::usecases::swarm_ops::ContainerScope::resolve(snapshot, raw))
        .transpose()?;
    let in_scope = |nid: &str| scope.as_ref().is_none_or(|s| s.contains(nid));

    let schedule = compute_schedule_with_specs(snapshot, obs, Some(&config.spec_collections))?;
    if let Some(root_node_id) = schedule.ready_root_nodes.iter().find(|nid| in_scope(nid)) {
        return NodeCursor::from_node_id(root_node_id).map_err(AcddError::from);
    }
    for task_ref in &schedule.ready_tasks {
        if let Some(gate_node) = snapshot
            .nodes
            .iter()
            .filter(|n| {
                n.kind == NodeKind::Gate
                    && n.task_ref.as_ref() == Some(task_ref)
                    && matches!(n.status, NodeStatus::Ready | NodeStatus::InProgress)
                    && in_scope(n.node_id.as_str())
            })
            .min_by_key(|n| n.seq_order)
        {
            return NodeCursor::from_node_id(gate_node.node_id.as_str()).map_err(AcddError::from);
        }
    }
    if let Some(in_prog) = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::Gate
                && n.status == NodeStatus::Ready
                && in_scope(n.node_id.as_str())
        })
        .min_by_key(|n| n.seq_order)
    {
        return NodeCursor::from_node_id(in_prog.node_id.as_str()).map_err(AcddError::from);
    }
    if let Some(raw) = container {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("no ready shard/gate found under container '{raw}'"),
        ));
    }
    Err(AcddError::new(
        ErrorCode::GateVerificationFailed,
        format!(
            "no ready gate nodes available to claim in run '{}'",
            snapshot.run.run_id
        ),
    ))
}
