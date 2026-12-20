//! Findings artifact codec and the barrier-pending predicates read from persisted findings.

use crate::types::{
    ArtifactKind, GateArtifactRecord, GateNodeRecord, NodeStatus, RejectionFindings,
    RunGraphSnapshot,
};
use acdd_core::errors::{AcddError, ErrorCode};
use serde::Deserialize;
use serde_json::json;

/// Reset and barrier metadata recorded alongside a findings artifact.
#[derive(Default)]
pub(in crate::machine::submit) struct FindingsMeta<'a> {
    pub reset_worker_context: bool,
    pub reset_gate_id: Option<&'a acdd_core::contracts::ids::NodeGateId>,
    pub barrier_pending: Option<bool>,
    pub trace_row_id: Option<i64>,
}

/// Build an [`ArtifactKind::Findings`] record with optional reset and barrier metadata.
pub(in crate::machine::submit) fn build_findings_artifact(
    run_id: &acdd_core::contracts::ids::RunId,
    node_id: &str,
    claim_revision: u32,
    findings: &RejectionFindings,
    meta: FindingsMeta<'_>,
    now_utc: &str,
) -> Result<GateArtifactRecord, AcddError> {
    let FindingsMeta {
        reset_worker_context,
        reset_gate_id,
        barrier_pending,
        trace_row_id,
    } = meta;
    let mut payload = json!({
        "kind": findings.kind,
        "reset_worker_context": reset_worker_context,
        "reset_gate_id": reset_gate_id,
        "summary": findings.summary,
        "blackboard_message_id": findings.blackboard_message_id,
        "items": findings.items,
    });
    if let Some(map) = payload.as_object_mut() {
        if let Some(bp) = barrier_pending {
            map.insert("barrier_pending".into(), json!(bp));
        }
        if let Some(tid) = trace_row_id {
            map.insert("trace_row_id".into(), json!(tid));
        }
    }
    let payload_json = serde_json::to_string(&payload).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("failed to serialize findings artifact: {err}"),
        )
    })?;
    Ok(GateArtifactRecord {
        run_id: run_id.clone(),
        node_id: acdd_core::contracts::ids::NodeId::new(node_id)?,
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

pub(super) fn node_has_barrier_pending(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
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

pub(crate) fn has_barrier_pending_siblings(
    snapshot: &RunGraphSnapshot,
    parent_id: &str,
    exclude_node_id: Option<&str>,
) -> bool {
    snapshot.nodes.iter().any(|n| {
        n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_id)
            && exclude_node_id != Some(n.node_id.as_str())
            && node_has_barrier_pending(snapshot, n)
    })
}

/// Internal storage view of a persisted [`ArtifactKind::Findings`] JSON payload.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct StoredFindingsArtifact {
    #[serde(flatten)]
    pub(crate) findings: RejectionFindings,
    #[serde(default)]
    pub(crate) reset_worker_context: bool,
    #[serde(default)]
    pub(crate) reset_gate_id: Option<acdd_core::contracts::ids::NodeGateId>,
    #[serde(default)]
    pub(crate) barrier_pending: bool,
}
