//! Read-only `show` query handler, artifact collection, and fail-safe context preview assembly.

use crate::store::traits::StateReader;
use crate::types::{ArtifactKind, GateNodeRecord, NodeKind, RunGraphSnapshot, SubtaskRecord};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::dto::{ArtifactSelector, GateArtifactEntry, ShowReq, ShowResp};
use crate::usecases::lifecycle::{
    parse_cursor_for_snapshot, parse_profile_from_run, resolve_run_optional,
};
use acdd_core::errors::{AcddError, ErrorCode, DIAG_INDEX_UNAVAILABLE, DIAG_OVERLAY_STALE_ANCHOR};

fn collect_show_artifacts(
    graph: &RunGraphSnapshot,
    node_id: Option<&str>,
    selector: Option<ArtifactSelector>,
) -> Vec<GateArtifactEntry> {
    let mut rows: Vec<(usize, &crate::types::GateArtifactRecord)> = graph
        .artifacts
        .iter()
        .enumerate()
        .filter(|(_, art)| {
            matches!(
                art.kind,
                ArtifactKind::Proof | ArtifactKind::Findings | ArtifactKind::Receipt
            ) && node_id.is_none_or(|nid| art.node_id.as_str() == nid)
        })
        .collect();
    rows.sort_by(|(idx_a, a), (idx_b, b)| {
        a.claim_revision
            .cmp(&b.claim_revision)
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| idx_a.cmp(idx_b))
    });
    rows.into_iter()
        .map(|(_, art)| {
            let include_payload = selector.is_some_and(|sel| sel.matches_kind(art.kind));
            let payload = include_payload.then(|| {
                serde_json::from_str::<serde_json::Value>(&art.payload_json)
                    .unwrap_or_else(|_| serde_json::Value::String(art.payload_json.clone()))
            });
            GateArtifactEntry {
                node_id: art.node_id.clone(),
                kind: art.kind,
                claim_revision: art.claim_revision,
                created_at: art.created_at.clone(),
                snapshot_commit: art.snapshot_commit.clone(),
                payload_bytes: art.payload_json.len(),
                payload,
            }
        })
        .collect()
}

pub(super) fn handle_show(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    req: ShowReq,
    assemble_preview: impl FnOnce(
        &RunGraphSnapshot,
        &GateNodeRecord,
    ) -> Result<Option<crate::context::ClaimResp>, AcddError>,
) -> Result<ShowResp, AcddError> {
    let run = resolve_run_optional(config, reader, req.run.as_deref(), None, false)?.ok_or_else(
        || {
            AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                "no run found matching show request",
            )
        },
    )?;

    let mut graph = reader.load_run_graph(&run.run_id)?.ok_or_else(|| {
        AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!("run '{}' no longer exists in active storage", run.run_id),
        )
    })?;

    let Some(ref raw_node) = req.node else {
        let gate_artifacts = collect_show_artifacts(&graph, None, req.artifact);
        if !req.include_profile && req.artifact.is_some() {
            graph.run.drop_profile_json();
        }
        return Ok(ShowResp {
            run: graph.run,
            node: None,
            subtasks: graph.subtasks,
            gate_artifacts,
            context_preview: None,
            review_cycles: None,
        });
    };

    let cursor = parse_cursor_for_snapshot(&graph, raw_node)?;
    let node_id = cursor.to_node_id()?;
    let node = graph
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == node_id)
        .cloned()
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("node '{raw_node}' does not exist in run '{}'", run.run_id),
            )
        })?;

    let subtask_owner_id = if node.task_ref.is_some() {
        crate::machine::graph::find_shard_root(&graph, &node)
            .map(|sr| sr.node_id.as_str().to_owned())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let subtasks: Vec<SubtaskRecord> = if subtask_owner_id.is_empty() {
        Vec::new()
    } else {
        graph
            .subtasks
            .iter()
            .filter(|s| s.node_id.as_str() == subtask_owner_id.as_str())
            .cloned()
            .collect()
    };

    let gate_artifacts = collect_show_artifacts(&graph, Some(node.node_id.as_str()), req.artifact);
    let context_preview = if node.kind == NodeKind::Gate {
        build_show_context_preview(&graph, &node, assemble_preview)?
    } else {
        None
    };
    let review_cycles = if node.task_ref.is_some() {
        let limit = parse_profile_from_run(&graph.run)?.limits.max_review_cycles;
        crate::machine::task_review_cycles(&graph, &node, limit)
    } else {
        None
    };

    if !req.include_profile {
        graph.run.drop_profile_json();
    }

    Ok(ShowResp {
        run: graph.run,
        node: Some(node),
        subtasks,
        gate_artifacts,
        context_preview,
        review_cycles,
    })
}

fn is_degradable_context_preview_error(err: &AcddError) -> bool {
    matches!(
        err.diag_code.as_deref(),
        Some(DIAG_OVERLAY_STALE_ANCHOR | DIAG_INDEX_UNAVAILABLE)
    )
}

fn build_show_context_preview(
    graph: &RunGraphSnapshot,
    node: &GateNodeRecord,
    assemble_preview: impl FnOnce(
        &RunGraphSnapshot,
        &GateNodeRecord,
    ) -> Result<Option<crate::context::ClaimResp>, AcddError>,
) -> Result<Option<serde_json::Value>, AcddError> {
    let assembled = match assemble_preview(graph, node) {
        Ok(opt) => opt,
        Err(err) if is_degradable_context_preview_error(&err) => return Ok(None),
        Err(err) => return Err(err),
    };
    assembled
        .map(|resp| {
            serde_json::to_value(resp).map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("failed to serialize context preview: {err}"),
                )
            })
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::is_degradable_context_preview_error;
    use acdd_core::errors::{
        AcddError, ErrorCode, DIAG_INDEX_UNAVAILABLE, DIAG_OVERLAY_STALE_ANCHOR,
        DIAG_PLUGIN_DOMAIN_DISABLED,
    };

    #[test]
    fn degradable_context_preview_error_matrix() {
        let cases = [
            (
                AcddError::new(ErrorCode::BackendConflict, "stale overlay")
                    .with_diag_code(DIAG_OVERLAY_STALE_ANCHOR),
                true,
            ),
            (
                AcddError::new(ErrorCode::BackendConflict, "index unreadable")
                    .with_diag_code(DIAG_INDEX_UNAVAILABLE),
                true,
            ),
            (
                AcddError::new(
                    ErrorCode::BackendConflict,
                    "CAS conflict updating run state",
                ),
                false,
            ),
            (
                AcddError::new(ErrorCode::DomainCapabilityUnavailable, "disabled")
                    .with_diag_code(DIAG_PLUGIN_DOMAIN_DISABLED),
                false,
            ),
            (
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "OVERLAY_STALE_ANCHOR prose only without diag_code",
                ),
                false,
            ),
        ];
        for (err, expected) in cases {
            assert_eq!(is_degradable_context_preview_error(&err), expected, "{err}");
        }
    }
}
