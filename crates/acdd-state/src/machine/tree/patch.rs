//! Patch-overlay status queries and claim/subtree reset patches.

use crate::types::{
    GateNodeRecord, NodeKind, NodeStatus, NodeStatusPatch, PatchField, RunGraphSnapshot,
    TransitionPlan,
};

/// Construct a [`NodeStatusPatch`] that clears active claim ownership (and optionally accepted tree/digest).
pub(crate) fn clear_claim_patch(
    node_id: &str,
    status: NodeStatus,
    clear_accepted: bool,
) -> NodeStatusPatch {
    let mut patch = NodeStatusPatch::status_only(node_id, status);
    if clear_accepted {
        patch.accepted_tree = PatchField::Clear;
        patch.accepted_definition_digest = PatchField::Clear;
    }
    patch.worker_id = PatchField::Clear;
    patch.session_fingerprint = PatchField::Clear;
    patch.active_span_id = PatchField::Clear;
    patch
}

/// Effective post-transition status of `node_id` given pending `patches`.
pub(crate) fn effective_node_status(
    snapshot: &RunGraphSnapshot,
    patches: &[NodeStatusPatch],
    node_id: &str,
) -> Option<NodeStatus> {
    if let Some(patch) = patches.iter().rev().find(|p| p.node_id.as_str() == node_id) {
        return Some(patch.new_status);
    }
    snapshot
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == node_id)
        .map(|n| n.status)
}

/// Watches `node_id` and merges `patch` into `plan`, or only sets its status for `status_only`.
pub(crate) fn upsert_patch<'a>(
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
    node_id: &'a str,
    patch: NodeStatusPatch,
    status_only: Option<NodeStatus>,
) {
    if !watch_ids.contains(&node_id) {
        watch_ids.push(node_id);
    }
    match status_only {
        Some(status) => plan.set_node_status(node_id, status),
        None => plan.merge_node_patch(patch),
    }
}

pub(crate) fn reset_subtree<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
    status: NodeStatus,
    clear_claims: bool,
    exclude_id: Option<&str>,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) {
    if is_precompleted_skip(snapshot, &plan.node_patches, node)
        || effective_node_status(snapshot, &plan.node_patches, node.node_id.as_str())
            == Some(NodeStatus::Cancelled)
    {
        return;
    }
    let id = node.node_id.as_str();
    if exclude_id != Some(id) {
        let patch = if clear_claims {
            clear_claim_patch(id, status, true)
        } else {
            let mut p = NodeStatusPatch::status_only(id, status);
            p.accepted_tree = PatchField::Clear;
            p.accepted_definition_digest = PatchField::Clear;
            p
        };
        upsert_patch(watch_ids, plan, id, patch, None);
    }
    if node.kind == NodeKind::Container {
        for c in snapshot
            .nodes
            .iter()
            .filter(|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some(id))
        {
            reset_subtree(
                snapshot,
                c,
                NodeStatus::Pending,
                clear_claims,
                exclude_id,
                watch_ids,
                plan,
            );
        }
    }
}

/// Return `true` when effective status is `Completed` or `Cancelled`.
pub(crate) fn is_terminal_eff(
    snapshot: &RunGraphSnapshot,
    patches: &[NodeStatusPatch],
    node_id: &str,
) -> bool {
    matches!(
        effective_node_status(snapshot, patches, node_id),
        Some(NodeStatus::Completed | NodeStatus::Cancelled)
    )
}

/// Return `true` when `node` was pre-completed via `when: false` (or as an all-skipped container)
/// rather than executed via a claim or normal container completion.
pub(crate) fn is_precompleted_skip(
    snapshot: &RunGraphSnapshot,
    patches: &[NodeStatusPatch],
    node: &GateNodeRecord,
) -> bool {
    !node.is_shard_root()
        && effective_node_status(snapshot, patches, node.node_id.as_str())
            == Some(NodeStatus::Completed)
        && node.claim_revision == 0
        && node.accepted_tree.is_none()
        && !patches
            .iter()
            .rev()
            .any(|p| p.node_id == node.node_id && matches!(p.accepted_tree, PatchField::Set(_)))
}
