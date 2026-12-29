//! Findings artifact codec and the barrier-pending predicates read from persisted findings.

use crate::types::{
    ArtifactKind, FindingItem, GateArtifactRecord, GateNodeRecord, NodeStatus, RejectionFindings,
    RejectionKind, RunGraphSnapshot,
};
use acdd_core::errors::{AcddError, ErrorCode};
use serde::{Deserialize, Serialize};

fn default_findings_schema_version() -> u32 {
    1
}

/// Closed tri-state indicating whether a findings artifact leaves a parallel barrier pending.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum BarrierPendingState {
    /// Non-barrier rejection; omits `barrier_pending` in serialized JSON.
    #[default]
    NotApplicable,
    /// Rejecting branch is parked waiting for active siblings (`barrier_pending: true`).
    Pending,
    /// Consolidated barrier failure artifact (`barrier_pending: false`).
    Settled,
}

impl BarrierPendingState {
    pub(crate) fn is_not_applicable(&self) -> bool {
        *self == Self::NotApplicable
    }

    pub(crate) fn is_pending(self) -> bool {
        self == Self::Pending
    }
}

impl serde::Serialize for BarrierPendingState {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(*self == Self::Pending)
    }
}

impl<'de> serde::Deserialize<'de> for BarrierPendingState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(if bool::deserialize(deserializer)? {
            Self::Pending
        } else {
            Self::Settled
        })
    }
}

/// Reset and barrier metadata recorded alongside a findings artifact.
#[derive(Default)]
pub(in crate::machine::submit) struct FindingsMeta<'a> {
    pub reset_worker_context: bool,
    pub reset_gate_id: Option<&'a acdd_core::contracts::ids::NodeGateId>,
    pub barrier_pending: BarrierPendingState,
    pub trace_row_id: Option<i64>,
}

/// Typed persisted payload for [`ArtifactKind::Findings`] (`schema_version: 1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FindingsArtifact {
    /// Artifact payload schema version (must equal `1`).
    #[serde(default = "default_findings_schema_version")]
    pub(crate) schema_version: u32,
    /// Classification of the rejection.
    #[serde(default)]
    pub(crate) kind: RejectionKind,
    /// Whether cached worker context must be reset on resume.
    #[serde(default)]
    pub(crate) reset_worker_context: bool,
    /// Optional target gate whose cached worker context should be reset.
    #[serde(default)]
    pub(crate) reset_gate_id: Option<acdd_core::contracts::ids::NodeGateId>,
    /// Concise summary of why the gate was rejected.
    pub(crate) summary: String,
    /// Optional blackboard message ID referencing the findings thread.
    #[serde(default)]
    pub(crate) blackboard_message_id: Option<i64>,
    /// Structured finding items.
    pub(crate) items: Vec<FindingItem>,
    /// Parallel-barrier pending state (`true` -> `Pending`, `false` -> `Settled`, omitted -> `NotApplicable`).
    #[serde(
        default,
        skip_serializing_if = "BarrierPendingState::is_not_applicable"
    )]
    pub(crate) barrier_pending: BarrierPendingState,
    /// Optional originating `gate_traces.trace_row_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) trace_row_id: Option<i64>,
}

/// Build an [`ArtifactKind::Findings`] record with typed `FindingsArtifact` payload.
pub(in crate::machine::submit) fn build_findings_artifact(
    run_id: &acdd_core::contracts::ids::RunId,
    node_id: &str,
    claim_revision: u32,
    findings: &RejectionFindings,
    meta: FindingsMeta<'_>,
    now_utc: &str,
) -> Result<GateArtifactRecord, AcddError> {
    let payload = FindingsArtifact {
        schema_version: default_findings_schema_version(),
        kind: findings.kind.clone(),
        reset_worker_context: meta.reset_worker_context,
        reset_gate_id: meta.reset_gate_id.cloned(),
        summary: findings.summary.clone(),
        blackboard_message_id: findings.blackboard_message_id,
        items: findings.items.clone(),
        barrier_pending: meta.barrier_pending,
        trace_row_id: meta.trace_row_id,
    };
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

fn parse_raw_findings_artifact(payload_json: &str) -> Option<FindingsArtifact> {
    let artifact = serde_json::from_str::<FindingsArtifact>(payload_json).ok()?;
    (artifact.schema_version == 1).then_some(artifact)
}

/// Deserialize a persisted [`ArtifactKind::Findings`] JSON payload through typed [`FindingsArtifact`].
pub(crate) fn parse_findings_artifact(payload_json: &str) -> Option<StoredFindingsArtifact> {
    let artifact = parse_raw_findings_artifact(payload_json)?;
    Some(StoredFindingsArtifact {
        findings: RejectionFindings {
            kind: artifact.kind,
            summary: artifact.summary,
            blackboard_message_id: artifact.blackboard_message_id,
            items: artifact.items,
        },
        reset_worker_context: artifact.reset_worker_context,
        reset_gate_id: artifact.reset_gate_id,
        barrier_pending: artifact.barrier_pending.is_pending(),
    })
}

pub(crate) fn node_has_barrier_pending(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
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
#[derive(Debug, Clone)]
pub(crate) struct StoredFindingsArtifact {
    pub(crate) findings: RejectionFindings,
    pub(crate) reset_worker_context: bool,
    pub(crate) reset_gate_id: Option<acdd_core::contracts::ids::NodeGateId>,
    pub(crate) barrier_pending: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::FindingSeverity;
    use acdd_core::contracts::ids::RunId;

    #[test]
    fn findings_artifact_round_trips_trace_row_id_and_rejects_unknown_fields() {
        let run_id = RunId::new("run-1").expect("run id");
        let findings = RejectionFindings {
            kind: RejectionKind::defect(),
            summary: "needs fix".to_owned(),
            blackboard_message_id: Some(7),
            items: vec![FindingItem {
                severity: FindingSeverity::High,
                path: Some("src/lib.rs".to_owned()),
                message: "bug".to_owned(),
                remediation: "fix".to_owned(),
            }],
        };
        let build = |bp: BarrierPendingState| {
            build_findings_artifact(
                &run_id,
                "task:a:review",
                2,
                &findings,
                FindingsMeta {
                    reset_worker_context: true,
                    reset_gate_id: None,
                    barrier_pending: bp,
                    trace_row_id: Some(42),
                },
                "2026-12-28T00:00:00Z",
            )
            .expect("build findings artifact")
        };

        let pending_rec = build(BarrierPendingState::Pending);
        let parsed = parse_raw_findings_artifact(&pending_rec.payload_json).expect("parse pending");
        assert_eq!(parsed.trace_row_id, Some(42));
        assert_eq!(parsed.barrier_pending, BarrierPendingState::Pending);
        assert!(parsed.reset_worker_context);

        let linear_rec = build(BarrierPendingState::NotApplicable);
        let linear_val: serde_json::Value =
            serde_json::from_str(&linear_rec.payload_json).expect("valid json");
        assert!(linear_val.get("barrier_pending").is_none());
        assert_eq!(
            parse_raw_findings_artifact(&linear_rec.payload_json)
                .unwrap()
                .barrier_pending,
            BarrierPendingState::NotApplicable
        );

        let mut bad_ver = linear_val.clone();
        bad_ver["schema_version"] = serde_json::json!(2);
        assert!(parse_raw_findings_artifact(&bad_ver.to_string()).is_none());

        let mut raw = linear_val;
        raw["unknown_extra"] = serde_json::json!(true);
        assert!(parse_findings_artifact(&raw.to_string()).is_none());
    }
}
