//! Post-save Git persistence (`save.post`) and container blackboard cleanup.

use super::commit_message::{
    clean_spec_title, extract_spec_title, format_gate_commit_message, read_spec_title,
    CommitMessageCtx,
};
use super::freshness::SubmitPreflight;
use crate::context::slices::extract_predecessor_gate_proofs;
use crate::git_ops::commit::{
    archive_spec_with_git, create_scoped_commit_with_expected, current_branch_name,
    current_head_commit, head_parent_if_exact_claim_commit, is_protected_main_branch,
    ArchiveCommitReq, ScopedCommitReq,
};
use crate::git_ops::ref_cleanup::{
    cleanup_locked_refs, lock_cleanup_repos, try_lock_secondary_repo,
};
use crate::git_ops::repack::{repack_run_worktree, RepackWorktreeReq};
use crate::git_ops::snapshot::{current_scope_tree, diff_scope_changed_paths};
use crate::git_ops::task_snapshot::{save_task_snapshot, snapshot_prefix};
use crate::git_ops::worktree::RepoWorktreeLayout;
use crate::machine::inputs::MachineProofKind;
use crate::machine::plan_container_blackboard_cleanup;
use crate::store::traits::StateBackend;
use crate::types::{
    BlackboardListReq, BlackboardRecord, BlackboardStatus, BlackboardStatusPatch, BlackboardTopic,
    GateNodeRecord, IsolationMode, RunGraphSnapshot, SaveAction, TransitionPlan,
};
use crate::usecases::archive_notes::{build_archive_render_input, build_provisional_receipt};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::dto::SubmitReq;
use crate::usecases::lifecycle::{
    compute_archive_relpath, owning_collection_for, read_confined_utf8, snapshot_worktree_layout,
};
use crate::workflow::schema::{HandoffRepackMode, SavePolicy};
use acdd_core::contracts::ids::{
    CommitOid, NodeCursor, NodeGateId, ProfileId, RunId, RunName, SpecId, SubtaskRef, TreeOid,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_dir::ConfinedDir;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::fs::workspace_paths::is_normalized_relative;
use acdd_core::path_policy::{has_json_extension, WorkspacePathPolicy};
use acdd_core::spec::{is_safe_path_segment_id, render_archive_markdown_with_collections};
use acdd_core::subsystems::SubsystemId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

fn deserialize_node_cursor<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<NodeCursor, D::Error> {
    let s = String::deserialize(deserializer)?;
    s.parse::<NodeCursor>().map_err(serde::de::Error::custom)
}

/// Typed, versioned report artifact emitted when a gate configures `save.report` (`*.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GateReportArtifact {
    pub(crate) schema_version: u32,
    pub(crate) run_id: RunId,
    pub(crate) run_name: RunName,
    pub(crate) profile_id: ProfileId,
    pub(crate) spec_id: Option<SpecId>,
    pub(crate) spec_path: Option<String>,
    pub(crate) gate_id: NodeGateId,
    #[serde(
        serialize_with = "crate::machine::submit::serialize_display",
        deserialize_with = "deserialize_node_cursor"
    )]
    pub(crate) node_cursor: NodeCursor,
    pub(crate) claim_revision: u32,
    pub(crate) worker_id: acdd_core::contracts::ids::WorkerId,
    pub(crate) accepted_at: String,
    pub(crate) candidate_tree: TreeOid,
    pub(crate) committed_oid: Option<CommitOid>,
    pub(crate) report_path: String,
    pub(crate) summary: Option<String>,
    pub(crate) proof: Option<Value>,
    pub(crate) predecessor_proofs: Option<serde_json::Map<String, Value>>,
    pub(crate) receipt: Option<acdd_core::spec::Receipt>,
    pub(crate) verified_invariants: Vec<String>,
    pub(crate) blackboard: Vec<BlackboardRecord>,
}

pub(super) type PersistPostSaveOutcome = (Option<CommitOid>, Option<String>, Option<String>);

fn prevalidate_report_destination(
    pf: &SubmitPreflight<'_>,
    req: &SubmitReq,
    rel: &str,
    closes_container: bool,
    now_utc: &str,
) -> Result<(), AcddError> {
    let dest = checked_child(&pf.primary, Path::new(rel)).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid confined save.report path '{rel}': {err}"),
        )
    })?;
    match std::fs::symlink_metadata(&dest) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "save.report target '{}' must be a regular file",
                    dest.display()
                ),
            ));
        }
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed inspecting save.report '{}': {err}", dest.display()),
            ));
        }
    }
    render_gate_report(pf, req, rel, closes_container, None, now_utc)?;
    Ok(())
}

fn persist_archive_or_scoped_commit(
    pf: &SubmitPreflight<'_>,
    req: &SubmitReq,
    should_commit: bool,
    repack_base_head: Option<CommitOid>,
    expected_scoped_tree: &TreeOid,
    now_utc: &str,
) -> Result<(Option<CommitOid>, Option<String>), AcddError> {
    let SubmitPreflight {
        config,
        backend,
        ref primary,
        ref target_worktree,
        snapshot,
        node,
        machine_gate,
        ref cursor,
        ref admitted_scope,
        ref policy,
        ref current_tree,
        ..
    } = *pf;
    if machine_gate.save.archive() && !snapshot.run.is_ephemeral {
        let spec_rel = snapshot.run.spec_path.as_deref().ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "non-ephemeral run missing spec_path for archive",
            )
        })?;
        let archive_rel =
            compute_archive_relpath(config, snapshot.run.collection.as_deref(), spec_rel)?;
        let original_raw = read_confined_utf8(target_worktree, spec_rel)
            .or_else(|_| read_confined_utf8(primary, spec_rel))?;

        let provisional_receipt = build_provisional_receipt(
            snapshot,
            node,
            pf.machine_profile,
            current_tree,
            None,
            now_utc,
            req,
        )?;
        let blackboard_items = list_all_blackboard_items(config, backend, &snapshot.run.run_id)?;
        let render_input = build_archive_render_input(
            snapshot,
            Some(&provisional_receipt),
            &blackboard_items,
            None,
            now_utc,
            req.summary.as_deref(),
        );
        let collections = acdd_core::spec::effective_spec_collections(&config.spec_collections);
        let owning = owning_collection_for(
            &collections,
            snapshot.run.collection.as_deref(),
            Some(spec_rel),
        );
        let (rendered_md, rendered_digest) = render_archive_markdown_with_collections(
            &original_raw,
            &render_input,
            owning,
            &collections,
        )?;
        if should_commit {
            ensure_commit_branch_allowed(target_worktree, req.allow_main, "archive")?;
        }
        let arch_resp = archive_spec_with_git(&ArchiveCommitReq {
            worktree: target_worktree.to_path_buf(),
            run_id: snapshot.run.run_id.clone(),
            node_id: node.node_id.clone(),
            claim_revision: node.claim_revision,
            run_base_head: snapshot.run.target_base_commit.clone(),
            spec_relpath: spec_rel.to_owned(),
            archive_relpath: archive_rel,
            rendered_archive_markdown: rendered_md,
            rendered_archive_digest: rendered_digest,
            should_commit,
            allow_main: req.allow_main,
            commit_message: match extract_spec_title(&original_raw, snapshot.run.run_name.as_str())
            {
                Some(title) => format!(
                    "chore(archive): close {title}\n\nGate: {cursor}\nRun: {}",
                    snapshot.run.run_name
                ),
                None => format!(
                    "acdd(archive): close {} ({})",
                    snapshot.run.run_name, cursor
                ),
            },
        })?;
        return Ok((arch_resp.committed_oid, Some(arch_resp.archive_path)));
    }
    if !should_commit {
        return Ok((None, None));
    }
    ensure_commit_branch_allowed(target_worktree, req.allow_main, "scoped")?;
    let base_head = match repack_base_head.or_else(|| node.baseline_commit.clone()) {
        Some(head) => head,
        None => current_head_commit(target_worktree)?,
    };
    let head_unchanged_from_baseline = node
        .baseline_commit
        .as_ref()
        .is_some_and(|baseline| baseline == &base_head);
    if matches!(machine_gate.save, SavePolicy::Handoff(_))
        && head_unchanged_from_baseline
        && current_head_commit(target_worktree)? == base_head
        && current_scope_tree(target_worktree, None, policy)? == *expected_scoped_tree
    {
        let changed = diff_scope_changed_paths(
            target_worktree,
            IsolationMode::Worktree,
            Some(&base_head),
            None,
            policy,
        )?;
        let has_scoped_changes = if admitted_scope.is_empty() {
            !changed.is_empty()
        } else {
            changed
                .iter()
                .any(|p| policy.is_scope_admitted(p, admitted_scope))
        };
        if !has_scoped_changes {
            return Ok((Some(base_head), None));
        }
    }
    let commit_scope = if admitted_scope.is_empty() {
        vec!["**".to_owned()]
    } else {
        admitted_scope.to_vec()
    };
    let commit_resp = create_scoped_commit_with_expected(
        &ScopedCommitReq {
            worktree: target_worktree.to_path_buf(),
            run_id: snapshot.run.run_id.clone(),
            node_id: node.node_id.clone(),
            claim_revision: node.claim_revision,
            base_head,
            admitted_scope: commit_scope,
            path_policy: policy.clone(),
            message: {
                let spec_doc = crate::context::slices::read_spec_readonly(config, &snapshot.run);
                let spec_title = spec_doc
                    .as_ref()
                    .and_then(|doc| clean_spec_title(&doc.title, snapshot.run.run_name.as_str()))
                    .or_else(|| {
                        read_spec_title(
                            primary,
                            target_worktree,
                            snapshot.run.spec_path.as_deref(),
                            snapshot.run.run_name.as_str(),
                        )
                    });
                let task_target = match (cursor, spec_doc.as_ref()) {
                    (NodeCursor::Task { task, .. }, Some(doc)) => doc
                        .tasks
                        .iter()
                        .find(|t| t.task_ref == *task)
                        .and_then(|t| t.target.as_deref()),
                    _ => None,
                };
                format_gate_commit_message(&CommitMessageCtx {
                    cursor,
                    snapshot,
                    req,
                    spec_title: spec_title.as_deref(),
                    task_target,
                })
            },
            allow_main: req.allow_main,
        },
        Some(expected_scoped_tree),
    )?;
    Ok((commit_resp.committed_oid, None))
}

pub(super) fn execute_post_save_git(
    pf: &SubmitPreflight<'_>,
    req: &SubmitReq,
    locked: Option<&RepoWorktreeLayout>,
    closes_container: bool,
    expected_scoped_tree: &TreeOid,
    now_utc: &str,
) -> Result<PersistPostSaveOutcome, AcddError> {
    let SubmitPreflight {
        config,
        ref target_worktree,
        snapshot,
        machine_profile,
        node,
        machine_gate,
        ref policy,
        ..
    } = *pf;
    let protected_paths = &machine_profile.protected_paths;
    let should_commit = machine_gate.save.post_action() == SaveAction::Commit;
    let should_snapshot = machine_gate.save.post_action() == SaveAction::Snapshot;
    let cleanup_run_snapshots = locked.is_some()
        && (matches!(machine_gate.save, SavePolicy::Handoff(_))
            || (closes_container && node.task_ref.is_none()));
    let snapshot_task = node
        .task_ref
        .as_ref()
        .filter(|_| should_snapshot || (locked.is_some() && closes_container));
    let target = if locked.is_some() || should_snapshot {
        snapshot_task
            .map(|_| snapshot_worktree_layout(config, locked, target_worktree))
            .transpose()?
    } else {
        None
    };
    let cleanup_prefix = match snapshot_task {
        Some(task) => closes_container.then(|| snapshot_prefix(&snapshot.run.run_id, Some(task))),
        None => cleanup_run_snapshots.then(|| snapshot_prefix(&snapshot.run.run_id, None)),
    };
    let repos = match (locked, cleanup_prefix.as_ref()) {
        (Some(_), Some(prefix)) => Some(lock_cleanup_repos(
            locked,
            config.linked_workspaces.values(),
            std::slice::from_ref(prefix),
            target.as_ref().filter(|_| should_snapshot),
        )?),
        _ => None,
    };
    let _guard = if repos.is_none() {
        target
            .as_ref()
            .map(|layout| try_lock_secondary_repo(locked, layout))
            .transpose()?
    } else {
        None
    };
    // Roll back allowed_scope only if a pre-commit step fails; once the Git commit lands,
    // keep the worktree aligned with HEAD so retry recovers idempotently.
    let (report_rel, committed_oid, archive_path) = (|| {
        let report_rel = machine_gate
            .save
            .report()
            .map(|tpl| expand_report_relpath(tpl, snapshot, node, protected_paths, policy))
            .transpose()?;

        if let Some(ref rel) = report_rel {
            prevalidate_report_destination(pf, req, rel, closes_container, now_utc)?;
        }

        let repack_base_head = repack_handoff_worktree(pf, req, should_commit)?;
        let (committed_oid, archive_path) = persist_archive_or_scoped_commit(
            pf,
            req,
            should_commit,
            repack_base_head,
            expected_scoped_tree,
            now_utc,
        )?;
        Ok((report_rel, committed_oid, archive_path))
    })()
    .map_err(|err| rollback_handoff_allowed_scope_on_err(pf, err))?;

    let written_report = report_rel
        .as_deref()
        .map(|rel| {
            materialize_report_file(
                pf,
                req,
                rel,
                closes_container,
                committed_oid.as_ref(),
                now_utc,
            )
        })
        .transpose()?;

    finalize_post_save_snapshots(
        pf,
        snapshot_task,
        should_snapshot,
        cleanup_prefix,
        expected_scoped_tree,
        repos.as_deref(),
    )?;

    if archive_path.is_some() {
        acdd_core::platform::failpoint::hit("submit_archive_after_git");
    } else if should_commit {
        acdd_core::platform::failpoint::hit("submit_commit_after_git");
    }

    Ok((committed_oid, archive_path, written_report))
}

fn finalize_post_save_snapshots(
    pf: &SubmitPreflight<'_>,
    snapshot_task: Option<&acdd_core::contracts::ids::TaskRef>,
    should_snapshot: bool,
    cleanup_prefix: Option<String>,
    expected_scoped_tree: &TreeOid,
    repos: Option<
        &[(
            RepoWorktreeLayout,
            Option<acdd_core::platform::lock::FileLockGuard>,
        )],
    >,
) -> Result<(), AcddError> {
    let run_id = &pf.snapshot.run.run_id;
    if let Some(task) = snapshot_task.filter(|_| should_snapshot) {
        let reference = format!(
            "{}r{}",
            snapshot_prefix(run_id, Some(task)),
            pf.node.claim_revision
        );
        save_task_snapshot(&pf.target_worktree, &reference, expected_scoped_tree, false)?;
    }
    if let (Some(locked_repos), Some(prefix)) = (repos, cleanup_prefix) {
        cleanup_locked_refs(locked_repos, run_id, Some(prefix), None, None, None)?;
    }
    Ok(())
}

fn repack_handoff_worktree(
    pf: &SubmitPreflight<'_>,
    req: &SubmitReq,
    should_commit: bool,
) -> Result<Option<CommitOid>, AcddError> {
    let SubmitPreflight {
        snapshot,
        node,
        machine_gate,
        ref target_worktree,
        ..
    } = *pf;
    let SavePolicy::Handoff(handoff) = &machine_gate.save else {
        return Ok(None);
    };
    let Some(mode) = handoff.repack.filter(|m| *m != HandoffRepackMode::None) else {
        return Ok(None);
    };
    let Some(base_commit) = snapshot.run.target_base_commit.clone() else {
        return Ok(None);
    };
    let ephemeral_commit = should_commit && snapshot.run.is_ephemeral;
    if ephemeral_commit {
        if let Some(parent) = head_parent_if_exact_claim_commit(
            target_worktree,
            &snapshot.run.run_id,
            node.node_id.as_str(),
            node.claim_revision,
        )? {
            return Ok(Some(parent));
        }
        if let Some(baseline) = &node.baseline_commit {
            let actual_head = current_head_commit(target_worktree)?;
            if actual_head != *baseline {
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!(
                        "HEAD drifted from baseline commit '{baseline}' to '{actual_head}' before handoff repack"
                    ),
                ));
            }
        }
    }
    let rep = repack_run_worktree(&RepackWorktreeReq {
        worktree: target_worktree.to_path_buf(),
        base_commit,
        mode,
        allow_main: req.allow_main,
        squash_message: None,
    })?;
    Ok(ephemeral_commit.then_some(rep.head_after))
}

fn ensure_commit_branch_allowed(
    worktree: &Path,
    allow_main: bool,
    commit_kind: &str,
) -> Result<(), AcddError> {
    let branch = current_branch_name(worktree)?;
    if is_protected_main_branch(branch.as_deref()) && !allow_main {
        return Err(AcddError::new(
            ErrorCode::MainBranchProtected,
            format!(
                "refusing {commit_kind} commit onto protected branch '{}' without --allow-main",
                branch.as_deref().unwrap_or("main")
            ),
        ));
    }
    Ok(())
}

fn expand_report_relpath(
    template: &str,
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    protected_paths: &[String],
    policy: &WorkspacePathPolicy,
) -> Result<String, AcddError> {
    let spec_id = snapshot.run.spec_id.as_ref().map_or("goal", |s| s.as_str());
    for (label, value) in [
        ("run_id", snapshot.run.run_id.as_str()),
        ("run_name", snapshot.run.run_name.as_str()),
        ("gate_id", node.gate_id.as_str()),
        ("spec_id", spec_id),
    ] {
        if !is_safe_path_segment_id(value) || value.contains(['{', '}']) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "gate '{}' cannot expand unsafe save.report placeholder '{{{label}}}' = '{value}'",
                    node.gate_id
                ),
            ));
        }
    }
    let rendered = template
        .trim()
        .replace("{run_id}", snapshot.run.run_id.as_str())
        .replace("{run_name}", snapshot.run.run_name.as_str())
        .replace("{gate_id}", node.gate_id.as_str())
        .replace("{spec_id}", spec_id)
        .replace('\\', "/");
    if rendered.is_empty()
        || rendered.contains(['{', '}'])
        || !is_normalized_relative(Path::new(&rendered))
        || !policy.is_valid_report_path(&rendered, protected_paths)
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "gate '{}' rendered invalid or prohibited save.report path '{rendered}'",
                node.gate_id
            ),
        ));
    }
    Ok(rendered)
}

fn materialize_report_file(
    pf: &SubmitPreflight<'_>,
    req: &SubmitReq,
    report_rel: &str,
    closes_container: bool,
    committed_oid: Option<&CommitOid>,
    now_utc: &str,
) -> Result<String, AcddError> {
    let dest = checked_child(&pf.primary, Path::new(report_rel)).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid confined save.report path '{report_rel}': {err}"),
        )
    })?;
    let bytes = render_gate_report(
        pf,
        req,
        report_rel,
        closes_container,
        committed_oid,
        now_utc,
    )?;
    let confined = ConfinedDir::open(&pf.primary).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("failed to open confined primary root for save.report: {err}"),
        )
    })?;
    confined
        .atomic_write(report_rel, &bytes, 0o600)
        .map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to write save.report '{}': {err}", dest.display()),
            )
        })?;
    Ok(report_rel.to_owned())
}

/// Check `save.immutable: true` by comparing identical full-scope `claim_tree` and `current_tree`
/// and delegating admission modulo `SavePolicy::Handoff.allowed_scope` to [`crate::machine::gate::membrane::Membrane`].
pub(super) fn check_immutable_tree_drift(
    worktree: &Path,
    node: &GateNodeRecord,
    gate: &crate::machine::MachineGateDef,
    current_tree: &TreeOid,
    policy: &WorkspacePathPolicy,
) -> Result<(), AcddError> {
    if !gate.save.immutable() || node.claim_tree.as_ref() == Some(current_tree) {
        return Ok(());
    }
    let changed_since_claim = match (&node.claim_tree, &gate.save) {
        (Some(claim_tree), SavePolicy::Handoff(h)) if !h.allowed_scope.is_empty() => {
            crate::git_ops::commit::diff_tree_paths(
                worktree,
                claim_tree.as_str(),
                current_tree.as_str(),
            )?
        }
        _ => Vec::new(),
    };
    crate::machine::gate::membrane::Membrane::check_immutable_drift(
        node,
        gate,
        current_tree,
        &changed_since_claim,
        policy,
    )
}

/// Best-effort rollback of `SavePolicy::Handoff.allowed_scope` paths to `claim_tree` on failure,
/// strictly only when `HEAD` does not already carry the exact claim commit.
fn rollback_handoff_allowed_scope_on_err(
    pf: &SubmitPreflight<'_>,
    mut err: AcddError,
) -> AcddError {
    if let (Some(claim_tree), SavePolicy::Handoff(h)) = (&pf.node.claim_tree, &pf.machine_gate.save)
    {
        if h.immutable && !h.allowed_scope.is_empty() {
            match head_parent_if_exact_claim_commit(
                &pf.target_worktree,
                &pf.snapshot.run.run_id,
                pf.node.node_id.as_str(),
                pf.node.claim_revision,
            ) {
                Ok(None) => {
                    if let Err(rb_err) = crate::git_ops::task_snapshot::restore_worktree_to_tree(
                        &pf.target_worktree,
                        claim_tree,
                        Some(&h.allowed_scope),
                        &pf.policy,
                    ) {
                        err.message
                            .push_str(&format!("; allowed_scope rollback also failed: {rb_err}"));
                    }
                }
                Ok(Some(_)) => {}
                Err(check_err) => {
                    err.message.push_str(&format!(
                        "; allowed_scope rollback skipped (claim commit check failed: {check_err})"
                    ));
                }
            }
        }
    }
    err
}

fn render_gate_report(
    pf: &SubmitPreflight<'_>,
    req: &SubmitReq,
    report_rel: &str,
    closes_container: bool,
    committed_oid: Option<&CommitOid>,
    now_utc: &str,
) -> Result<Vec<u8>, AcddError> {
    let SubmitPreflight {
        config,
        backend,
        snapshot,
        node,
        machine_gate,
        ref cursor,
        ref current_tree,
        ..
    } = *pf;
    let proof_value = match &machine_gate.proof {
        MachineProofKind::CustomSchema(_) => req.custom_evidence.clone(),
        _ => None,
    };
    let predecessor_proofs = extract_predecessor_gate_proofs(snapshot, node);
    let receipt = if closes_container {
        Some(build_provisional_receipt(
            snapshot,
            node,
            pf.machine_profile,
            current_tree,
            committed_oid.cloned(),
            now_utc,
            req,
        )?)
    } else {
        None
    };
    let blackboard_items = list_all_blackboard_items(config, backend, &snapshot.run.run_id)?;
    let highlights: Vec<&BlackboardRecord> = blackboard_items
        .iter()
        .filter(|b| {
            matches!(
                b.topic,
                BlackboardTopic::Findings
                    | BlackboardTopic::Decisions
                    | BlackboardTopic::Deferred
                    | BlackboardTopic::Blockers
            ) && !b.payload.trim().is_empty()
                && !matches!(b.status, BlackboardStatus::Resolved)
        })
        .collect();

    if has_json_extension(report_rel) {
        let payload = GateReportArtifact {
            schema_version: 1,
            run_id: snapshot.run.run_id.clone(),
            run_name: snapshot.run.run_name.clone(),
            profile_id: snapshot.run.profile_id.clone(),
            spec_id: snapshot.run.spec_id.clone(),
            spec_path: snapshot.run.spec_path.clone(),
            gate_id: node.gate_id.clone(),
            node_cursor: cursor.clone(),
            claim_revision: node.claim_revision,
            worker_id: req.worker_id.clone(),
            accepted_at: now_utc.to_owned(),
            candidate_tree: current_tree.clone(),
            committed_oid: committed_oid.cloned(),
            report_path: report_rel.to_owned(),
            summary: req.summary.clone(),
            proof: proof_value,
            predecessor_proofs,
            receipt,
            verified_invariants: req.verified_invariants.clone(),
            blackboard: highlights.into_iter().cloned().collect(),
        };
        let text = serde_json::to_string_pretty(&payload).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to serialize save.report JSON: {err}"),
            )
        })?;
        return Ok(format!("{text}\n").into_bytes());
    }

    let report = MarkdownGateReport {
        pf,
        req,
        committed_oid,
        now_utc,
        proof: proof_value.as_ref(),
        predecessors: predecessor_proofs.as_ref(),
        highlights: &highlights,
    };
    let mut md = String::new();
    write!(md, "{report}").map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("failed to render save.report markdown: {err}"),
        )
    })?;
    Ok(md.into_bytes())
}

/// Markdown `save.report` body rendered through `fmt::Display` so formatting errors propagate.
struct MarkdownGateReport<'a, 'pf> {
    pf: &'a SubmitPreflight<'pf>,
    req: &'a SubmitReq,
    committed_oid: Option<&'a CommitOid>,
    now_utc: &'a str,
    proof: Option<&'a Value>,
    predecessors: Option<&'a serde_json::Map<String, Value>>,
    highlights: &'a [&'a BlackboardRecord],
}

impl std::fmt::Display for MarkdownGateReport<'_, '_> {
    fn fmt(&self, md: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (snapshot, req) = (self.pf.snapshot, self.req);
        writeln!(
            md,
            "# Report: {} ({})\n",
            snapshot.run.run_name, self.pf.cursor
        )?;
        writeln!(md, "- **Run ID:** `{}`", snapshot.run.run_id)?;
        writeln!(md, "- **Profile:** `{}`", snapshot.run.profile_id)?;
        if let Some(ref sid) = snapshot.run.spec_id {
            writeln!(md, "- **Spec ID:** `{sid}`")?;
        }
        if let Some(ref sp) = snapshot.run.spec_path {
            writeln!(md, "- **Spec Path:** `{sp}`")?;
        }
        writeln!(md, "- **Worker:** `{}`", req.worker_id)?;
        writeln!(md, "- **Accepted At:** `{}`", self.now_utc)?;
        writeln!(md, "- **Candidate Tree:** `{}`", self.pf.current_tree)?;
        if let Some(oid) = self.committed_oid {
            writeln!(md, "- **Committed OID:** `{oid}`")?;
        }
        if !req.verified_invariants.is_empty() {
            writeln!(
                md,
                "- **Verified Invariants:** {}",
                req.verified_invariants
                    .iter()
                    .map(|i| format!("`{i}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )?;
        }

        if let Some(summary) = req.summary.as_deref().filter(|s| !s.trim().is_empty()) {
            writeln!(md, "\n## Summary\n\n{summary}")?;
        }

        if let Some(proof) = self.proof {
            writeln!(md, "\n## Gate Proof (`{}`)\n", self.pf.node.gate_id)?;
            if let Some(exec_sum) = proof.get("executive_summary").and_then(Value::as_str) {
                if !exec_sum.trim().is_empty() {
                    writeln!(md, "{exec_sum}\n")?;
                }
            }
            let pretty = serde_json::to_string_pretty(proof).unwrap_or_default();
            writeln!(md, "```json\n{pretty}\n```")?;
        }

        if let Some(preds) = self.predecessors {
            writeln!(md, "\n## Predecessor Stage Proofs")?;
            for (pred_gate, pred_val) in preds {
                let pretty = serde_json::to_string_pretty(pred_val).unwrap_or_default();
                writeln!(md, "\n### `{pred_gate}`\n\n```json\n{pretty}\n```")?;
            }
        }

        if !self.highlights.is_empty() {
            writeln!(md, "\n## Blackboard Highlights\n")?;
            for item in self.highlights.iter().take(20) {
                writeln!(
                    md,
                    "- **[{} · {}]** `{}`: {}",
                    item.topic.as_str(),
                    item.status.as_str(),
                    item.author,
                    item.payload.trim()
                )?;
            }
        }
        Ok(())
    }
}

pub(super) fn list_all_blackboard_items(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    run_id: &RunId,
) -> Result<Vec<BlackboardRecord>, AcddError> {
    if !config.modules.is_subsystem_enabled(SubsystemId::Blackboard) {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    let mut offset = 0usize;
    loop {
        let page = backend.list_blackboard(
            run_id,
            &BlackboardListReq {
                limit: 100,
                offset,
                ..BlackboardListReq::default()
            },
        )?;
        let fetched = page.items.len();
        items.extend(page.items);
        if fetched == 0 || items.len() >= page.total {
            break;
        }
        offset += fetched;
    }
    Ok(items)
}

pub(super) fn attach_container_blackboard_cleanup(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    closes_container: bool,
    now_utc: &str,
    plan: &mut TransitionPlan,
) -> Result<(), AcddError> {
    if !closes_container || !config.modules.is_subsystem_enabled(SubsystemId::Blackboard) {
        return Ok(());
    }
    let Some(ref container_id) = node.parent_id else {
        return Ok(());
    };
    let all_items = list_all_blackboard_items(config, backend, &snapshot.run.run_id)?;
    let patches = plan_container_blackboard_cleanup(snapshot, container_id.as_str(), &all_items);

    let mut seen_patch_ids: BTreeSet<i64> = plan.blackboard_patches.iter().map(|p| p.id).collect();
    for patch in patches {
        if seen_patch_ids.insert(patch.id) {
            plan.push_blackboard_patch(patch);
        }
    }

    // Track already-existing run-level CarriedOver Deferred payloads to prevent duplication on retry.
    let mut existing_carried: BTreeSet<(Option<SubtaskRef>, String)> = all_items
        .iter()
        .filter(|item| {
            item.node_id.is_none()
                && item.topic == BlackboardTopic::Deferred
                && item.status == BlackboardStatus::CarriedOver
        })
        .map(|item| (item.subtask_ref.clone(), item.payload.clone()))
        .collect();
    for bb in &plan.new_blackboard {
        if bb.node_id.is_none()
            && bb.topic == BlackboardTopic::Deferred
            && bb.status == BlackboardStatus::CarriedOver
        {
            existing_carried.insert((bb.subtask_ref.clone(), bb.payload.clone()));
        }
    }

    // Promote carried-over deferred items at run level by inserting carried-over notice if needed.
    let notices = carried_over_notices(
        &snapshot.run.run_id,
        &all_items,
        &plan.blackboard_patches,
        &mut existing_carried,
        now_utc,
    );
    for notice in notices {
        plan.push_blackboard(notice);
    }
    Ok(())
}

fn carried_over_notices(
    run_id: &RunId,
    all_items: &[BlackboardRecord],
    patches: &[BlackboardStatusPatch],
    existing_carried: &mut BTreeSet<(Option<SubtaskRef>, String)>,
    now_utc: &str,
) -> Vec<BlackboardRecord> {
    let mut notices = Vec::new();
    for p in patches {
        if p.status != BlackboardStatus::CarriedOver {
            continue;
        }
        let Some(src) = all_items.iter().find(|i| i.id == Some(p.id)) else {
            continue;
        };
        if existing_carried.insert((src.subtask_ref.clone(), src.payload.clone())) {
            notices.push(BlackboardRecord {
                id: None,
                run_id: run_id.clone(),
                node_id: None,
                recipient_node_id: None,
                subtask_ref: src.subtask_ref.clone(),
                gate: src.gate.clone(),
                author: src.author.clone(),
                topic: BlackboardTopic::Deferred,
                status: BlackboardStatus::CarriedOver,
                payload: src.payload.clone(),
                created_at: now_utc.to_owned(),
                mentions: src.mentions.clone(),
                thread_id: src.thread_id.clone(),
                seq: 0,
            });
        }
    }
    notices
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::memory::MemoryStateBackend;
    use crate::store::traits::exec_tx_with;
    use crate::types::StoragePreconditions;
    use crate::usecases::config::StateEngineConfig;
    use acdd_core::contracts::ids::SubtaskRef;
    use acdd_core::response::ResponsePolicy;
    use acdd_core::subsystems::SubsystemRegistry;
    use std::collections::BTreeMap;
    use std::path::Path;

    #[test]
    fn blackboard_cleanup_paginates_beyond_100_without_duplicating_carried_over() {
        let run_id = RunId::new("run-bb-page").expect("run_id");
        let snapshot = crate::usecases::archive_notes::tests::sample_snapshot(&run_id);
        let backend = MemoryStateBackend::new().expect("memory backend");
        let config = StateEngineConfig {
            workspace_root: Path::new("/tmp/ws").to_path_buf(),
            worktree: Path::new("/tmp/ws").to_path_buf(),
            state_db_override: None,
            code_db_path: None,
            spec_collections: BTreeMap::new(),
            workflows_dirs: Vec::new(),
            linked_workspaces: BTreeMap::new(),
            modules: SubsystemRegistry::default(),
            response_policy: ResponsePolicy::default(),
            retain_traces: 5,
            max_snapshot_file_bytes: None,
            allowed_binary_extensions: None,
            claim_envelope_budget: None,
        };
        let s1 = SubtaskRef::new("S1").expect("subtask_ref");
        exec_tx_with(&backend, |tx| {
            tx.insert_run_graph(&snapshot)?;
            // Insert >100 container draft notes plus an already carried-over deferred item.
            for idx in 0..105 {
                tx.insert_blackboard(&BlackboardRecord {
                    id: None,
                    run_id: run_id.clone(),
                    node_id: Some(acdd_core::contracts::ids::NodeId::new("task:T1").unwrap()),
                    recipient_node_id: None,
                    subtask_ref: None,
                    gate: None,
                    author: "w1".to_owned(),
                    topic: BlackboardTopic::Draft,
                    status: BlackboardStatus::Open,
                    payload: format!("draft-{idx}"),
                    created_at: "2026-01-01T00:00:00Z".to_owned(),
                    mentions: Vec::new(),
                    thread_id: None,
                    seq: 0,
                })?;
            }
            tx.insert_blackboard(&BlackboardRecord {
                id: None,
                run_id: run_id.clone(),
                node_id: Some(acdd_core::contracts::ids::NodeId::new("task:T1").unwrap()),
                recipient_node_id: None,
                subtask_ref: Some(s1.clone()),
                gate: None,
                author: "w1".to_owned(),
                topic: BlackboardTopic::Deferred,
                status: BlackboardStatus::Open,
                payload: "defer-once".to_owned(),
                created_at: "2026-01-01T00:00:01Z".to_owned(),
                mentions: Vec::new(),
                thread_id: None,
                seq: 0,
            })?;
            tx.insert_blackboard(&BlackboardRecord {
                id: None,
                run_id: run_id.clone(),
                node_id: None,
                recipient_node_id: None,
                subtask_ref: Some(s1),
                gate: None,
                author: "w1".to_owned(),
                topic: BlackboardTopic::Deferred,
                status: BlackboardStatus::CarriedOver,
                payload: "defer-once".to_owned(),
                created_at: "2026-01-01T00:00:02Z".to_owned(),
                mentions: Vec::new(),
                thread_id: None,
                seq: 0,
            })?;
            Ok(())
        })
        .expect("seed >100 bb");

        let mut plan = TransitionPlan::new(StoragePreconditions {
            expected_run_generation: 1,
            expected_node_versions: vec![],
            expected_claim_revision: None,
            expected_contract_revision: None,
            expected_worker_id: None,
            required_predecessor_trees: vec![],
        });
        let deliver = &snapshot.nodes[1];

        attach_container_blackboard_cleanup(
            &config,
            &backend,
            &snapshot,
            deliver,
            true,
            "2026-01-01T00:00:03Z",
            &mut plan,
        )
        .expect("cleanup pagination");

        // All 105 drafts + 1 deferred container item are patched (> 100!).
        assert_eq!(plan.blackboard_patches.len(), 106);
        // Existing run-level CarriedOver record prevented duplication.
        assert!(plan.new_blackboard.is_empty());
    }
}
