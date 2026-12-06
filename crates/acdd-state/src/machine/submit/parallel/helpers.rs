//! Shared parallel container helpers, findings artifact codecs, and window activation.

use crate::machine::graph::resolve_gate_def_in_snapshot;
use crate::machine::inputs::{MachineGateDef, MachineProfileInput};
use crate::types::{
    ArtifactKind, GateArtifactRecord, GateNodeRecord, NodeKind, NodeStatus, NodeStatusPatch,
    RejectionFindings, RejectionKind, RunGraphSnapshot,
};
use acdd_core::errors::{AcddError, ErrorCode};
use serde::Deserialize;
use serde_json::json;

/// Internal storage view of a persisted [`ArtifactKind::Findings`] JSON payload.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct StoredFindingsArtifact {
    #[serde(flatten)]
    pub(crate) findings: RejectionFindings,
    #[serde(default)]
    pub(crate) reset_worker_context: bool,
    #[serde(default)]
    pub(crate) reset_gate_id: Option<String>,
    #[serde(default)]
    pub(crate) barrier_pending: bool,
}

/// Return `true` when `branch` (or any descendant of a `NodeKind::Container` / `NodeKind::Task` branch) is `InProgress`.
pub(crate) fn is_branch_in_progress(snapshot: &RunGraphSnapshot, branch: &GateNodeRecord) -> bool {
    if branch.status == NodeStatus::InProgress {
        return true;
    }
    matches!(branch.kind, NodeKind::Container | NodeKind::Task)
        && snapshot.nodes.iter().any(|child| {
            child.parent_id.as_deref() == Some(branch.node_id.as_str())
                && is_branch_in_progress(snapshot, child)
        })
}

fn collect_branch_watch_ids<'a>(
    snapshot: &'a RunGraphSnapshot,
    branch: &'a GateNodeRecord,
    watch_ids: &mut Vec<&'a str>,
) {
    watch_ids.push(branch.node_id.as_str());
    if matches!(branch.kind, NodeKind::Container | NodeKind::Task) {
        for child in &snapshot.nodes {
            if child.parent_id.as_deref() == Some(branch.node_id.as_str()) {
                collect_branch_watch_ids(snapshot, child, watch_ids);
            }
        }
    }
}

/// Return `true` if `parent_id` has any sibling branch (other than `exclude_node_id`) currently
/// `InProgress` (including descendants of nested `Container` branches), recording watched IDs.
pub(crate) fn has_in_progress_sibling_branch<'a>(
    snapshot: &'a RunGraphSnapshot,
    parent_id: &str,
    exclude_node_id: &str,
    watch_ids: &mut Vec<&'a str>,
) -> bool {
    let mut found = false;
    for child in &snapshot.nodes {
        if child.parent_id.as_deref() == Some(parent_id)
            && child.node_id != exclude_node_id
            && is_branch_in_progress(snapshot, child)
        {
            found = true;
            collect_branch_watch_ids(snapshot, child, watch_ids);
        }
    }
    found
}

pub(crate) use crate::machine::graph::shares_parallel_ancestor;

/// Resolve the owning parallel container node and definition when `node` is a direct child of a `mode: parallel` container.
pub(crate) fn resolve_parallel_parent<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
) -> Option<(&'a GateNodeRecord, &'a MachineGateDef)> {
    let parent_id = node.parent_id.as_deref()?;
    let parent_node = crate::machine::graph::find_node(snapshot, parent_id).ok()?;
    let parent_gate = resolve_gate_def_in_snapshot(snapshot, profile, parent_node).ok()?;
    (parent_gate.mode == acdd_core::GateMode::Parallel).then_some((parent_node, parent_gate))
}

/// Build an [`ArtifactKind::Findings`] record with optional reset and barrier metadata.
#[allow(clippy::too_many_arguments)]
pub(in crate::machine::submit) fn build_findings_artifact(
    run_id: &acdd_core::ids::RunId,
    node_id: &str,
    claim_revision: u32,
    findings: &RejectionFindings,
    reset_gate_id: Option<&str>,
    barrier_pending: Option<bool>,
    trace_row_id: Option<i64>,
    now_utc: &str,
) -> Result<GateArtifactRecord, AcddError> {
    let reset_worker_context = findings.kind == RejectionKind::ArchitecturalDrift;
    let mut payload = serde_json::Map::new();
    payload.insert("kind".to_owned(), json!(findings.kind));
    payload.insert(
        "reset_worker_context".to_owned(),
        json!(reset_worker_context),
    );
    payload.insert("reset_gate_id".to_owned(), json!(reset_gate_id));
    if let Some(bp) = barrier_pending {
        payload.insert("barrier_pending".to_owned(), json!(bp));
    }
    payload.insert("summary".to_owned(), json!(findings.summary));
    payload.insert(
        "blackboard_message_id".to_owned(),
        json!(findings.blackboard_message_id),
    );
    payload.insert("items".to_owned(), json!(findings.items));
    if let Some(tid) = trace_row_id {
        payload.insert("trace_row_id".to_owned(), json!(tid));
    }
    let payload_json =
        serde_json::to_string(&serde_json::Value::Object(payload)).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to serialize findings artifact: {err}"),
            )
        })?;
    Ok(GateArtifactRecord {
        run_id: run_id.clone(),
        node_id: node_id.to_owned(),
        claim_revision,
        kind: ArtifactKind::Findings,
        payload_json,
        snapshot_commit: None,
        created_at: now_utc.to_owned(),
    })
}

/// Deserialize a persisted [`ArtifactKind::Findings`] JSON payload.
pub(crate) fn parse_findings_artifact(payload_json: &str) -> Option<StoredFindingsArtifact> {
    serde_json::from_str::<StoredFindingsArtifact>(payload_json).ok()
}

pub(in crate::machine::submit) fn node_has_barrier_pending(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
) -> bool {
    if node.status != NodeStatus::Pending || node.claim_revision == 0 {
        return false;
    }
    snapshot
        .artifacts
        .iter()
        .filter(|a| {
            a.node_id == node.node_id
                && a.claim_revision == node.claim_revision
                && a.kind == ArtifactKind::Findings
        })
        .max_by_key(|a| a.created_at.as_str())
        .and_then(|a| parse_findings_artifact(&a.payload_json))
        .is_some_and(|parsed| parsed.barrier_pending)
}

pub(in crate::machine::submit) fn has_barrier_pending_siblings(
    snapshot: &RunGraphSnapshot,
    parent_id: &str,
    exclude_node_id: Option<&str>,
) -> bool {
    snapshot.nodes.iter().any(|n| {
        n.parent_id.as_deref() == Some(parent_id)
            && exclude_node_id != Some(n.node_id.as_str())
            && node_has_barrier_pending(snapshot, n)
    })
}

pub(crate) fn has_barrier_pending_siblings_pub(
    snapshot: &RunGraphSnapshot,
    parent_id: &str,
    exclude_node_id: Option<&str>,
) -> bool {
    has_barrier_pending_siblings(snapshot, parent_id, exclude_node_id)
}

pub(in crate::machine::submit) fn subtree_activation_limit(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &GateNodeRecord,
) -> usize {
    if node.kind == NodeKind::Container {
        resolve_gate_def_in_snapshot(snapshot, profile, node)
            .ok()
            .map(|g| match g.mode {
                acdd_core::GateMode::Parallel => g.max_concurrency.unwrap_or(usize::MAX).max(1),
                acdd_core::GateMode::Linear => 1,
            })
            .unwrap_or(1)
    } else {
        1
    }
}

pub(crate) fn activate_node_and_parallel_children<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    target: &'a GateNodeRecord,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) {
    watch_ids.push(target.node_id.as_str());
    node_patches.push(NodeStatusPatch::status_only(
        &target.node_id,
        NodeStatus::Ready,
    ));
    if matches!(target.kind, NodeKind::Container | NodeKind::Task) {
        let limit = subtree_activation_limit(snapshot, profile, target);
        let mut children: Vec<&GateNodeRecord> = snapshot
            .nodes
            .iter()
            .filter(|n| n.parent_id.as_deref() == Some(target.node_id.as_str()))
            .collect();
        children.sort_by_key(|n| n.seq_order);
        for child in children.into_iter().take(limit) {
            activate_node_and_parallel_children(snapshot, profile, child, watch_ids, node_patches);
        }
    }
}

pub(crate) fn promote_parallel_window<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    parent_id: &str,
    parent_gate: &MachineGateDef,
    completed_node_id: &str,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) {
    let limit = parent_gate.max_concurrency.unwrap_or(usize::MAX).max(1);
    let active_count = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_deref() == Some(parent_id)
                && n.node_id != completed_node_id
                && matches!(
                    crate::machine::swarm::effective_node_status(
                        snapshot,
                        node_patches,
                        &n.node_id
                    ),
                    Some(NodeStatus::Ready | NodeStatus::InProgress)
                )
        })
        .count();
    let mut pending_children: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_deref() == Some(parent_id)
                && n.node_id != completed_node_id
                && crate::machine::swarm::effective_node_status(snapshot, node_patches, &n.node_id)
                    == Some(NodeStatus::Pending)
                && !node_has_barrier_pending(snapshot, n)
        })
        .collect();
    pending_children.sort_by_key(|n| n.seq_order);
    for child in pending_children
        .into_iter()
        .take(limit.saturating_sub(active_count))
    {
        activate_node_and_parallel_children(snapshot, profile, child, watch_ids, node_patches);
    }
}
