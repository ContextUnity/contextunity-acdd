//! Archive reconciliation for restored active runs (`spec -> archive` tombstone recovery).

use super::cleanup::{build_tombstone_cleanup_manifest, CleanupManifestInput};
use super::specs::owning_collection_for;
use crate::store::sqlite::backup::RestoredActiveRun;
use crate::types::{RunTombstoneRecord, TerminalStatus};
use acdd_core::config::SpecConfig;
use acdd_core::contracts::ids::{CommitOid, RunName};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::git::{git_common_dir, git_stdout, read_git_blob_utf8};
use acdd_core::spec::{parse_spec_with_collections, SpecDocument, SpecStatus};
use std::collections::BTreeMap;
use std::path::Path;

/// Parse raw spec content using `collection_hint` / `rel_path` owning collection resolution.
fn parse_reconcile_spec_in_collections(
    raw: &str,
    collections: &BTreeMap<String, SpecConfig>,
    collection_hint: Option<&str>,
    rel_path: Option<&str>,
) -> Result<SpecDocument, AcddError> {
    let owning = owning_collection_for(collections, collection_hint, rel_path);
    parse_spec_with_collections(raw, owning, collections)
}

fn normalize_collection_dir(col_path: &str) -> String {
    let normalized = col_path.trim().replace('\\', "/");
    normalized
        .strip_prefix("./")
        .unwrap_or(&normalized)
        .trim_end_matches('/')
        .to_owned()
}

fn push_unique_candidate(candidates: &mut Vec<String>, rel: String) {
    if !candidates.contains(&rel) {
        candidates.push(rel);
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

    let matched_col = spec_collection_paths
        .iter()
        .map(|p| normalize_collection_dir(p))
        .filter(|trimmed| !trimmed.is_empty() && path.starts_with(Path::new(trimmed)))
        .max_by_key(String::len);

    if !parent.is_empty() && parent != "." && parent != "archive" && !parent.ends_with("/archive") {
        candidates.push(format!("{parent}/archive/{file_name}"));
        if let Some(col) = matched_col.filter(|col| col != parent) {
            push_unique_candidate(&mut candidates, format!("{col}/archive/{file_name}"));
        }
        return candidates;
    }

    for col in spec_collection_paths
        .iter()
        .map(|p| normalize_collection_dir(p))
        .filter(|trimmed| !trimmed.is_empty())
    {
        push_unique_candidate(&mut candidates, format!("{col}/archive/{file_name}"));
    }
    push_unique_candidate(&mut candidates, format!("archive/{file_name}"));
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
        if doc.id != expected_spec_id.as_str() {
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
            .any(|r| r.run_id != row.run_id)
        {
            return false;
        }
    }
    !doc.tasks
        .iter()
        .filter_map(|t| t.receipt.as_ref())
        .any(|r| r.run_id != row.run_id)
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
                let Ok(doc) = parse_reconcile_spec_in_collections(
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
            let Ok(content) =
                acdd_core::fs::confined_io::read_confined_utf8(ws_root, Path::new(archive_rel))
            else {
                continue;
            };
            let Ok(doc) = parse_reconcile_spec_in_collections(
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
    let effective_collections = acdd_core::spec::effective_spec_collections(spec_collections);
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

        let spec_id = acdd_core::contracts::ids::SpecId::new(doc.id)
            .ok()
            .or_else(|| row.spec_id.clone());
        let title = if doc.title.trim().is_empty() {
            row.run_name.clone()
        } else {
            doc.title
        };

        let closed_commit = if let Some(ref git_ref) = matched_ref {
            // allow-discard: optional closed_commit lookup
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

        let run_id = row.run_id.clone();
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
            closed_at: acdd_core::platform::telemetry::now_utc_iso_ms(),
        });
    }
    Ok(tombstones)
}
