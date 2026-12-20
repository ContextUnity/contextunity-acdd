//! Pure `parent_id` tree navigation and subtree queries.

use crate::types::{GateNodeRecord, RunGraphSnapshot};
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeSet;

/// Find a node record in `snapshot` by canonical `node_id`.
pub fn find_node<'a>(
    snapshot: &'a RunGraphSnapshot,
    node_id: &str,
) -> Result<&'a GateNodeRecord, AcddError> {
    snapshot
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == node_id)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "node '{node_id}' does not exist in run '{}'",
                    snapshot.run.run_id
                ),
            )
        })
}

pub(crate) fn ancestors<'a>(
    snapshot: &'a RunGraphSnapshot,
    start: &'a GateNodeRecord,
) -> impl Iterator<Item = &'a GateNodeRecord> {
    std::iter::successors(Some(start), |cur| {
        cur.parent_id
            .as_ref()
            .and_then(|pid| snapshot.nodes.iter().find(|n| n.node_id == *pid))
    })
}

/// Return the owning shard-root container (`kind == Container && task_ref.is_some() && gate_id == "__task__"`)
/// for `node` by walking `parent_id` upward (returning `Some(node)` if `node` is already a shard-root).
pub fn find_shard_root<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
) -> Option<&'a GateNodeRecord> {
    node.task_ref.as_ref()?;
    ancestors(snapshot, node).find(|n| n.is_shard_root())
}

/// Collect all descendant nodes of `root_id` in snapshot order.
pub(crate) fn collect_descendant_nodes<'a>(
    snapshot: &'a RunGraphSnapshot,
    root_id: &str,
) -> Vec<&'a GateNodeRecord> {
    collect_descendant_nodes_with_added(snapshot, &[], root_id)
}

/// Return the currently active claim record (`outcome == Active`) for `node_id`, if any.
pub(crate) fn active_claim_for_node<'a>(
    snapshot: &'a RunGraphSnapshot,
    node_id: &str,
) -> Option<&'a crate::types::GateClaimRecord> {
    snapshot
        .claims
        .iter()
        .filter(|c| {
            c.node_id.as_str() == node_id && c.outcome == crate::types::ClaimOutcome::Active
        })
        .max_by_key(|c| c.claim_revision)
}

/// Collect all descendant nodes of `root_id` across `snapshot` and `added` in order.
pub(crate) fn collect_descendant_nodes_with_added<'a>(
    snapshot: &'a RunGraphSnapshot,
    added: &'a [GateNodeRecord],
    root_id: &str,
) -> Vec<&'a GateNodeRecord> {
    let mut out = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut frontier = vec![root_id];
    while let Some(pid) = frontier.pop() {
        for n in snapshot.nodes.iter().chain(added.iter()) {
            if n.parent_id.as_ref().map(|p| p.as_str()) == Some(pid)
                && seen.insert(n.node_id.as_str())
            {
                out.push(n);
                frontier.push(n.node_id.as_str());
            }
        }
    }
    out
}
