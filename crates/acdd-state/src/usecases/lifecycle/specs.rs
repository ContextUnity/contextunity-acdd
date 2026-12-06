//! Spec collections, archive relpaths, profile-to-machine conversion, cursor resolution, and archive reconciliation.

use super::cleanup::{build_tombstone_cleanup_manifest, CleanupManifestInput};
use crate::machine::compute_schedule;
use crate::store::sqlite::backup::RestoredActiveRun;
use crate::types::{
    GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot, RunRecord, RunTombstoneRecord,
    TerminalStatus, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use crate::workflow::ResolvedWorkflow;
use acdd_core::config::SpecConfig;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::checked_child;
use acdd_core::git::{git_common_dir, git_stdout, read_git_blob_utf8};
use acdd_core::ids::{CommitOid, NodeCursor, RunId, RunName, WorkerId};
use acdd_spec::{
    effective_spec_collections as spec_effective_collections, match_spec_collection,
    parse_spec_with_collections, SpecDocument, SpecStatus,
};
use std::collections::BTreeMap;
use std::path::Path;

/// Return configured spec collections or the default `milestones` + `plans` map.
pub fn effective_spec_collections(config: &StateEngineConfig) -> BTreeMap<String, SpecConfig> {
    spec_effective_collections(&config.spec_collections)
}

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

/// Parse raw spec content using `collection_hint` / `rel_path` owning collection resolution.
pub(crate) fn parse_spec_in_collections(
    raw: &str,
    collections: &BTreeMap<String, SpecConfig>,
    collection_hint: Option<&str>,
    rel_path: Option<&str>,
) -> Result<SpecDocument, AcddError> {
    let owning = owning_collection_for(collections, collection_hint, rel_path);
    parse_spec_with_collections(raw, owning, collections)
}

/// Derive the archive relative path for an active run's `spec_relpath`.
pub(crate) fn compute_archive_relpath(
    config: &StateEngineConfig,
    run_collection: Option<&str>,
    spec_relpath: &str,
) -> Result<String, AcddError> {
    let collections = effective_spec_collections(config);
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
        snapshot.nodes.iter().any(|n| {
            n.kind == NodeKind::Task && n.task_ref.as_ref().is_some_and(|t| t.as_str() == seg)
        })
    })
    .map_err(AcddError::from)
}

/// Auto-select the next ready gate cursor when `ClaimReq.node` is omitted.
pub fn auto_select_ready_cursor(
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
) -> Result<NodeCursor, AcddError> {
    auto_select_ready_cursor_in(snapshot, obs, None)
}

/// Auto-select the next ready gate cursor, optionally restricted to a swarm container subtree.
pub(crate) fn auto_select_ready_cursor_in(
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    container: Option<&str>,
) -> Result<NodeCursor, AcddError> {
    let scope = match container {
        Some(raw) => {
            let (container_nid, _) =
                crate::usecases::swarm_ops::resolve_container_node_id(snapshot, raw)?;
            let parent_map: std::collections::HashMap<&str, Option<&str>> = snapshot
                .nodes
                .iter()
                .map(|n| (n.node_id.as_str(), n.parent_id.as_deref()))
                .collect();
            Some((raw, container_nid, parent_map))
        }
        None => None,
    };
    let in_scope = |nid: &str| -> bool {
        match &scope {
            None => true,
            Some((_, container_nid, parent_map)) => {
                nid == container_nid
                    || crate::usecases::swarm_ops::node_has_ancestor(parent_map, nid, container_nid)
            }
        }
    };

    let schedule = compute_schedule(snapshot, obs)?;
    if let Some(root_node_id) = schedule.ready_root_nodes.iter().find(|nid| in_scope(nid)) {
        return NodeCursor::from_node_id(root_node_id).map_err(AcddError::from);
    }
    for task_ref in &schedule.ready_tasks {
        let parent_id = format!("task:{task_ref}");
        if let Some(gate_node) = snapshot
            .nodes
            .iter()
            .filter(|n| {
                n.kind == NodeKind::TaskGate
                    && n.parent_id.as_deref() == Some(parent_id.as_str())
                    && matches!(n.status, NodeStatus::Ready | NodeStatus::InProgress)
                    && in_scope(&n.node_id)
            })
            .min_by_key(|n| n.seq_order)
        {
            return NodeCursor::from_node_id(&gate_node.node_id).map_err(AcddError::from);
        }
    }
    if let Some(in_prog) = snapshot
        .nodes
        .iter()
        .filter(|n| {
            matches!(n.kind, NodeKind::RootGate | NodeKind::TaskGate)
                && n.status == NodeStatus::Ready
                && in_scope(&n.node_id)
        })
        .min_by_key(|n| n.seq_order)
    {
        return NodeCursor::from_node_id(&in_prog.node_id).map_err(AcddError::from);
    }
    if let Some((raw, _, _)) = scope {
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

/// Auto-select the single active claimed or ready gate when `ContextReq.node` is omitted.
pub fn auto_select_context_cursor(
    snapshot: &RunGraphSnapshot,
    worker_id: Option<&WorkerId>,
) -> Result<NodeCursor, AcddError> {
    let is_gate = |n: &GateNodeRecord| matches!(n.kind, NodeKind::RootGate | NodeKind::TaskGate);
    let matches_worker =
        |n: &GateNodeRecord| worker_id.is_none_or(|w| n.worker_id.as_ref() == Some(w));
    let to_cursors = |nodes: &[&GateNodeRecord]| -> Result<Vec<String>, AcddError> {
        nodes
            .iter()
            .map(|n| NodeCursor::from_node_id(&n.node_id).map(|c| c.to_string()))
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
        1 => return NodeCursor::from_node_id(&claimed[0].node_id).map_err(AcddError::from),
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
        1 => NodeCursor::from_node_id(&ready[0].node_id).map_err(AcddError::from),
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

fn candidate_archive_relpaths(spec_path: &str, spec_collection_paths: &[String]) -> Vec<String> {
    let mut candidates = Vec::new();
    let normalized = spec_path.trim().replace('\\', "/");
    let norm_spec = normalized.strip_prefix("./").unwrap_or(&normalized);
    let path = Path::new(norm_spec);
    let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
        return candidates;
    };

    let parent = path
        .parent()
        .and_then(|p| p.to_str())
        .unwrap_or("")
        .trim_end_matches('/');

    let mut matched_col: Option<String> = None;
    let mut matched_len = 0usize;
    for col_path in spec_collection_paths {
        let trimmed = col_path.trim().replace('\\', "/");
        let trimmed = trimmed
            .strip_prefix("./")
            .unwrap_or(&trimmed)
            .trim_end_matches('/');
        if !trimmed.is_empty()
            && path.starts_with(Path::new(trimmed))
            && trimmed.len() > matched_len
        {
            matched_len = trimmed.len();
            matched_col = Some(trimmed.to_owned());
        }
    }

    if !parent.is_empty() && parent != "." && parent != "archive" && !parent.ends_with("/archive") {
        candidates.push(format!("{parent}/archive/{file_name}"));
        if let Some(col) = matched_col {
            if col != parent {
                let col_rel = format!("{col}/archive/{file_name}");
                if !candidates.contains(&col_rel) {
                    candidates.push(col_rel);
                }
            }
        }
        return candidates;
    }

    // Absent or non-standard parent fallback (e.g., bare filename or already under archive/).
    for col_path in spec_collection_paths {
        let trimmed = col_path.trim().replace('\\', "/");
        let trimmed = trimmed
            .strip_prefix("./")
            .unwrap_or(&trimmed)
            .trim_end_matches('/');
        if !trimmed.is_empty() {
            let rel = format!("{trimmed}/archive/{file_name}");
            if !candidates.contains(&rel) {
                candidates.push(rel);
            }
        }
    }
    let root_rel = format!("archive/{file_name}");
    if !candidates.contains(&root_rel) {
        candidates.push(root_rel);
    }
    candidates
}

fn git_refs_to_probe(row: &RestoredActiveRun) -> Vec<String> {
    let mut refs = vec!["HEAD".to_owned()];
    if let Some(ref br) = row.branch {
        let trimmed = br.trim();
        if !trimmed.is_empty() && trimmed != "HEAD" {
            let full_ref = if trimmed.starts_with("refs/") {
                trimmed.to_owned()
            } else {
                format!("refs/heads/{trimmed}")
            };
            if !refs.contains(&full_ref) {
                refs.push(full_ref);
            }
        }
    }
    refs
}

fn archive_matches_run(doc: &SpecDocument, row: &RestoredActiveRun) -> bool {
    if doc.status != SpecStatus::Completed {
        return false;
    }
    if let Some(ref expected_spec_id) = row.spec_id {
        if &doc.id != expected_spec_id {
            return false;
        }
    }
    if let Some(ref closure) = doc.closure {
        if closure.status != SpecStatus::Completed {
            return false;
        }
        if closure
            .task_receipts
            .values()
            .any(|r| r.run_id.as_str() != row.run_id)
        {
            return false;
        }
    }
    !doc.tasks
        .iter()
        .filter_map(|t| t.receipt.as_ref())
        .any(|r| r.run_id.as_str() != row.run_id)
}

fn find_committed_matching_archive(
    ws_root: &Path,
    is_git_repo: bool,
    row: &RestoredActiveRun,
    candidates: &[String],
    collections: &BTreeMap<String, SpecConfig>,
) -> Option<(String, Option<String>, SpecDocument)> {
    let refs = git_refs_to_probe(row);
    for archive_rel in candidates {
        let Ok(child_path) = checked_child(ws_root, Path::new(archive_rel)) else {
            continue;
        };
        if is_git_repo {
            for git_ref in &refs {
                let Ok(Some(content)) = read_git_blob_utf8(ws_root, git_ref, archive_rel) else {
                    continue;
                };
                let Ok(doc) = parse_spec_in_collections(
                    &content,
                    collections,
                    row.collection.as_deref(),
                    Some(archive_rel),
                ) else {
                    continue;
                };
                if archive_matches_run(&doc, row) {
                    return Some((archive_rel.clone(), Some(git_ref.clone()), doc));
                }
            }
        } else if child_path.is_file() {
            let Ok(content) = acdd_core::fs::read_confined_utf8(ws_root, Path::new(archive_rel))
            else {
                continue;
            };
            let Ok(doc) = parse_spec_in_collections(
                &content,
                collections,
                row.collection.as_deref(),
                Some(archive_rel),
            ) else {
                continue;
            };
            if archive_matches_run(&doc, row) {
                return Some((archive_rel.clone(), None, doc));
            }
        }
    }
    None
}

/// Reconcile restored active non-ephemeral runs against committed `<collection>/archive/*.md`,
/// producing terminal `completed` tombstones for runs whose archive already landed.
pub(crate) fn reconcile_restored_runs_with_archives(
    active_runs: &[RestoredActiveRun],
    workspace_root: Option<&Path>,
    spec_collection_paths: &[String],
    spec_collections: &BTreeMap<String, SpecConfig>,
) -> Result<Vec<RunTombstoneRecord>, AcddError> {
    let effective_collections = spec_effective_collections(spec_collections);
    let mut tombstones = Vec::new();
    for row in active_runs {
        if row.is_ephemeral {
            continue;
        }
        let Some(ref spec_path) = row.spec_path else {
            continue;
        };
        let ws_root = workspace_root.unwrap_or_else(|| Path::new(&row.workspace));
        let is_git_repo = ws_root.join(".git").exists() || git_common_dir(ws_root).is_ok();
        let candidates = candidate_archive_relpaths(spec_path, spec_collection_paths);
        let Some((archive_rel, matched_ref, doc)) = find_committed_matching_archive(
            ws_root,
            is_git_repo,
            row,
            &candidates,
            &effective_collections,
        ) else {
            continue;
        };

        let spec_id = Some(doc.id).or_else(|| row.spec_id.clone());
        let title = if doc.title.trim().is_empty() {
            row.run_name.clone()
        } else {
            doc.title
        };

        let closed_commit = if let Some(ref git_ref) = matched_ref {
            git_stdout(
                ws_root,
                &["log", "-n", "1", "--format=%H", git_ref, "--", &archive_rel],
                "GIT_LOG_FAILED",
            )
            .ok()
            .and_then(|oid| CommitOid::new(oid).ok())
        } else {
            None
        };

        let task_refs: Vec<(Option<&str>, Option<&str>)> = row
            .task_worktrees_and_branches
            .iter()
            .map(|(wt, br)| (wt.as_deref(), br.as_deref()))
            .collect();
        let cleanup_manifest = build_tombstone_cleanup_manifest(
            &CleanupManifestInput {
                spec_path: Some(spec_path.as_str()),
                run_worktree: row.worktree.as_deref(),
                run_branch: row.branch.as_deref(),
                task_worktrees_and_branches: &task_refs,
            },
            ws_root,
        );

        let run_id = RunId::new(row.run_id.clone())?;
        let run_name = RunName::new(row.run_name.clone())?;
        let generation = u64::try_from(row.generation).map_err(|_| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("negative generation on restored run '{}'", row.run_id),
            )
        })?;
        let target_base_commit = row
            .target_base_commit
            .clone()
            .map(CommitOid::new)
            .transpose()?;

        tombstones.push(RunTombstoneRecord {
            run_id,
            run_name,
            collection: row.collection.clone(),
            workspace: row.workspace.clone(),
            spec_id,
            title,
            profile_id: row.profile_id.clone(),
            is_ephemeral: false,
            generation,
            terminal_status: TerminalStatus::Completed,
            target_base: row.target_base.clone(),
            target_base_commit,
            archive_path: Some(archive_rel),
            closed_commit,
            cleanup_pending: true,
            cleanup_manifest,
            summary_json: r#"{"reconciled_from_archive":true}"#.to_owned(),
            metrics_json: "{}".to_owned(),
            closed_at: acdd_core::telemetry::now_utc_iso_ms(),
        });
    }
    Ok(tombstones)
}
