//! Spec collections, archive relpaths, profile-to-machine conversion, and cursor resolution.

use crate::types::{GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot, RunRecord};
use crate::usecases::config::StateEngineConfig;
use crate::workflow::ResolvedWorkflow;
use acdd_core::config::SpecConfig;
use acdd_core::contracts::ids::{NodeCursor, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::spec::match_spec_collection;
use std::collections::BTreeMap;
use std::path::Path;

/// Resolve the owning collection `(key, &SpecConfig)` from an explicit hint or workspace-relative path.
pub(crate) fn owning_collection_for<'a>(
    collections: &'a BTreeMap<String, SpecConfig>,
    collection_hint: Option<&str>,
    rel_path: Option<&str>,
) -> Option<(&'a str, &'a SpecConfig)> {
    let key = collection_hint
        .filter(|k| collections.contains_key(*k))
        .map(str::to_owned)
        .or_else(|| rel_path.and_then(|p| match_spec_collection(collections, p)))?;
    collections
        .get_key_value(&key)
        .map(|(k, v)| (k.as_str(), v))
}

/// Derive the archive relative path for an active run's `spec_relpath`.
pub(crate) fn compute_archive_relpath(
    config: &StateEngineConfig,
    run_collection: Option<&str>,
    spec_relpath: &str,
) -> Result<String, AcddError> {
    let collections = acdd_core::spec::effective_spec_collections(&config.spec_collections);
    let col_key = run_collection
        .map(str::to_owned)
        .or_else(|| match_spec_collection(&collections, spec_relpath));

    let file_name = Path::new(spec_relpath)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("spec_path '{spec_relpath}' has no file name"),
            )
        })?;

    if let Some(key) = col_key {
        if let Some(cfg) = collections.get(&key) {
            if let Some(root_dir) = cfg.matched_concrete_root(spec_relpath) {
                return Ok(format!("{root_dir}/archive/{file_name}"));
            }
            if let Some(dir) = cfg.default_draft_dir() {
                return Ok(format!("{dir}/archive/{file_name}"));
            }
        }
    }
    let parent = Path::new(spec_relpath)
        .parent()
        .and_then(|p| p.to_str())
        .unwrap_or("")
        .trim_end_matches('/');
    if parent.is_empty() {
        Ok(format!("archive/{file_name}"))
    } else {
        Ok(format!("{parent}/archive/{file_name}"))
    }
}

/// Parse a `ResolvedWorkflow` from `runs.profile_json`.
pub fn parse_profile_from_run(run: &RunRecord) -> Result<ResolvedWorkflow, AcddError> {
    ResolvedWorkflow::from_persisted_json(&run.profile_json).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("corrupt runs.profile_json for '{}': {err}", run.run_id),
        )
    })
}

pub use crate::machine::inputs::to_machine_profile;

/// Parse a user-supplied node cursor string against the tasks present in `snapshot`.
pub fn parse_cursor_for_snapshot(
    snapshot: &RunGraphSnapshot,
    raw: &str,
) -> Result<NodeCursor, AcddError> {
    let trimmed = raw.trim();
    NodeCursor::parse_with_task_lookup(trimmed, |seg| {
        snapshot
            .nodes
            .iter()
            .any(|n| n.is_shard_root() && n.task_ref.as_ref().is_some_and(|t| t.as_str() == seg))
    })
    .map_err(AcddError::from)
}

/// Auto-select the single active claimed or ready gate when `ContextReq.node` is omitted.
pub fn auto_select_context_cursor(
    snapshot: &RunGraphSnapshot,
    worker_id: Option<&WorkerId>,
) -> Result<NodeCursor, AcddError> {
    let is_gate = |n: &GateNodeRecord| n.kind == NodeKind::Gate;
    let matches_worker =
        |n: &GateNodeRecord| worker_id.is_none_or(|w| n.worker_id.as_ref() == Some(w));
    let to_cursors = |nodes: &[&GateNodeRecord]| -> Result<Vec<String>, AcddError> {
        nodes
            .iter()
            .map(|n| NodeCursor::from_node_id(n.node_id.as_str()).map(|c| c.to_string()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(AcddError::from)
    };

    let mut claimed: Vec<_> = snapshot
        .nodes
        .iter()
        .filter(|n| is_gate(n) && n.status == NodeStatus::InProgress && matches_worker(n))
        .collect();
    claimed.sort_by_key(|n| n.seq_order);
    match claimed.len() {
        1 => return NodeCursor::from_node_id(claimed[0].node_id.as_str()).map_err(AcddError::from),
        n if n > 1 => {
            let cursors = to_cursors(&claimed)?;
            return Err(AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                format!(
                    "multiple active claimed gates match context request: {}; specify `node`",
                    cursors.join(", ")
                ),
            ));
        }
        _ => {}
    }

    let mut ready: Vec<_> = snapshot
        .nodes
        .iter()
        .filter(|n| is_gate(n) && n.status == NodeStatus::Ready && matches_worker(n))
        .collect();
    ready.sort_by_key(|n| n.seq_order);
    match ready.len() {
        1 => NodeCursor::from_node_id(ready[0].node_id.as_str()).map_err(AcddError::from),
        n if n > 1 => {
            let cursors = to_cursors(&ready)?;
            Err(AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                format!(
                    "multiple ready gates match context request: {}; specify `node`",
                    cursors.join(", ")
                ),
            ))
        }
        _ => Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!(
                "no active claimed or ready gate found for context in run '{}'",
                snapshot.run.run_id
            ),
        )),
    }
}
