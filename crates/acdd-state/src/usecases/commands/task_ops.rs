//! Task/node mutation and plugin handlers (`extend_scope`, `reopen`, `subtask`, `blackboard_post`, `call_plugin_tool`).

use crate::git_ops::ref_cleanup::{
    cleanup_locked_refs, lock_cleanup_repos, try_lock_secondary_repo,
};
use crate::git_ops::snapshot::current_scope_tree;
use crate::git_ops::task_snapshot::{
    list_snapshot_refs, parse_canonical_revision, restore_task_snapshot, save_task_snapshot,
    snapshot_prefix, validate_snapshot_label,
};
use crate::git_ops::worktree::{canonicalize_macos_var, resolve_repo_layout, RepoWorktreeLayout};
use crate::machine::{
    container_scope, evaluate_transition, ExtendScopeInput, ReopenInput, TransitionInput,
    TransitionOutcome,
};
use crate::store::traits::{exec_tx_with, StateBackend, StateReader};
use crate::types::{
    BlackboardRecord, BlackboardStatus, BlackboardTopic, GateNodeRecord, IsolationMode,
    RunGraphSnapshot, RunRecord, SubtaskRecord, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::dto::{
    BlackboardPostReq, BlackboardPostResp, CallPluginToolReq, CallPluginToolResp, ExtendScopeReq,
    ExtendScopeResp, ReopenReq, ReopenResp, SnapshotAction, SnapshotReq, SnapshotResp, SubtaskReq,
    SubtaskResp,
};
use crate::usecases::lifecycle::{
    acquire_repo_lock, build_path_policy, ensure_blackboard_enabled, ensure_state_enabled,
    load_active_run_graph, parse_cursor_for_snapshot, primary_workspace_root, resolve_active_run,
    resolve_node_worktree, resolve_repo_layout_optional, resolve_run_optional,
    snapshot_worktree_layout, with_repo_lock_and_maintenance,
    with_repo_lock_and_maintenance_unchecked,
};
use acdd_core::config::SNAPSHOT_REF_PREFIX;
use acdd_core::contracts::ids::{NodeCursor, RunId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_dirs::{check_ancestors_no_symlinks, check_git_entry_no_symlinks};
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::platform::clock::Clock;
use acdd_core::platform::lock::FileLockGuard;
use acdd_core::ports::{CompositeDomainProvider, DomainToolReq};
use acdd_core::spec::SubtaskStatus;
use acdd_core::subsystems::SubsystemId;
use std::path::{Path, PathBuf};

fn resolve_snapshot_worktree(
    config: &StateEngineConfig,
    req: &SnapshotReq,
    task_run: Option<&RunRecord>,
    task_node: Option<&GateNodeRecord>,
) -> Result<PathBuf, AcddError> {
    let io = matches!(req.action, SnapshotAction::Save | SnapshotAction::Restore);
    let (Some(run), Some(node)) = (task_run, task_node) else {
        let raw = req
            .worktree
            .as_deref()
            .map(Path::new)
            .unwrap_or(&config.worktree);
        check_git_entry_no_symlinks(raw)
            .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
        return Ok(raw.to_path_buf());
    };
    if io && node.isolation == IsolationMode::Worktree && node.worktree.is_none() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "snapshot task has no assigned worktree",
        ));
    }
    let literal = node
        .worktree
        .as_deref()
        .or(run.worktree.as_deref())
        .map(Path::new)
        .unwrap_or(&config.worktree);
    check_git_entry_no_symlinks(literal)
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
    if let Some(raw) = req.worktree.as_deref() {
        check_git_entry_no_symlinks(raw)
            .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
    }
    let assigned = resolve_node_worktree(config, run, node, None);
    if req
        .worktree
        .as_ref()
        .is_some_and(|path| canonicalize_macos_var(path) != assigned)
    {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            "explicit worktree does not match assigned task worktree",
        ));
    }
    Ok(if io || req.action == SnapshotAction::List {
        assigned
    } else {
        req.worktree
            .clone()
            .unwrap_or_else(|| config.worktree.clone())
    })
}

fn list_matching_snapshot_refs(
    worktree: &Path,
    prefix: &str,
    named: bool,
    revision: Option<u32>,
) -> Result<Vec<String>, AcddError> {
    let matches = |reference: &String| {
        let Some(tail) = reference.strip_prefix(prefix) else {
            return false;
        };
        let rev = match (named, tail.split_once('/')) {
            (true, _) => parse_canonical_revision(tail, ""),
            (false, Some((label, rev)))
                if !rev.contains('/') && validate_snapshot_label(label).is_ok() =>
            {
                parse_canonical_revision(rev, "")
            }
            (false, _) => None,
        };
        rev.is_some_and(|rev| revision.is_none_or(|want| want == rev))
    };
    Ok(list_snapshot_refs(worktree, prefix)?
        .into_iter()
        .map(|(reference, _)| reference)
        .filter(matches)
        .collect())
}

fn snapshot_flags_conflict(req: &SnapshotReq, named: bool, explicit: bool, picked: bool) -> bool {
    let io = matches!(req.action, SnapshotAction::Save | SnapshotAction::Restore);
    let clear = req.action == SnapshotAction::Clear;
    (io && (!named || (explicit && !picked)))
        || (req.all && (!clear || named))
        || (clear && !named && !req.all && req.revision.is_none() && req.older_than.is_none())
}

fn clear_snapshot_refs(
    (config, layout): (&StateEngineConfig, Option<&RepoWorktreeLayout>),
    task_bound: bool,
    wt: &Path,
    prefix: String,
    named: bool,
    req: &SnapshotReq,
    clock: &dyn Clock,
) -> Result<Vec<String>, AcddError> {
    let bad = |m: &str| AcddError::new(ErrorCode::WorkflowSchemaInvalid, m.to_owned());
    let exact = req
        .revision
        .filter(|_| named)
        .map(|rev| format!("{prefix}r{rev}"));
    let suffix = req
        .revision
        .filter(|_| !named)
        .map(|rev| format!("/r{rev}"));
    let cutoff = req
        .older_than
        .as_deref()
        .map(|raw| {
            let now = u64::try_from(clock.unix_epoch_ms() / 1000)
                .map_err(|_| bad("duration exceeds unix epoch"))?;
            now.checked_sub(parse_older_than(raw)?)
                .and_then(|c| i64::try_from(c).ok())
                .ok_or_else(|| bad("duration exceeds unix epoch"))
        })
        .transpose()?;
    if task_bound && req.worktree.is_some() {
        snapshot_worktree_layout(config, layout, wt)?;
    }
    let repos = if task_bound {
        lock_cleanup_repos(
            layout,
            config.linked_workspaces.values(),
            std::slice::from_ref(&prefix),
            None,
        )?
    } else {
        lock_cleanup_repos(
            None,
            std::iter::once(&wt.to_path_buf()),
            std::slice::from_ref(&prefix),
            None,
        )?
    };
    cleanup_locked_refs(
        &repos,
        &RunId::new("adhoc").expect("id"),
        Some(prefix),
        exact.as_deref(),
        suffix.as_deref(),
        cutoff,
    )
}

struct SnapshotTaskContext {
    task_run: Option<RunRecord>,
    task_node: Option<GateNodeRecord>,
    scope: Option<Vec<String>>,
    picked: bool,
    _primary_lock: Option<FileLockGuard>,
}

fn resolve_initial_snapshot_run(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    run_selector: Option<&str>,
    explicit: bool,
) -> Result<Option<RunRecord>, AcddError> {
    if explicit {
        return Ok(Some(resolve_active_run(
            config,
            reader,
            run_selector,
            None,
        )?));
    }
    match resolve_run_optional(config, reader, None, None, true) {
        Ok(run) => Ok(run),
        Err(err) if err.code == ErrorCode::RunSelectorAmbiguous => Ok(None),
        Err(err) => Err(err),
    }
}

fn resolve_snapshot_task_context(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    layout: Option<&RepoWorktreeLayout>,
    req: &SnapshotReq,
    target_str: Option<&str>,
) -> Result<SnapshotTaskContext, AcddError> {
    let bad = |m: &str| AcddError::new(ErrorCode::WorkflowSchemaInvalid, m.to_owned());
    let explicit = req.run.is_some();
    let mut primary_lock = explicit
        .then(|| acquire_repo_lock(layout))
        .transpose()?
        .flatten();
    let mut run = resolve_initial_snapshot_run(config, reader, req.run.as_deref(), explicit)?;
    let adhoc_only = !explicit
        && req.action == SnapshotAction::Clear
        && (req.older_than.is_some() || req.revision.is_some());
    let mut graph = run
        .as_ref()
        .map(|run| reader.load_run_graph(&run.run_id))
        .transpose()?
        .flatten();
    if (explicit || (run.is_some() && !adhoc_only)) && graph.is_none() {
        return Err(bad("run graph missing"));
    }
    let find_picked = |g: Option<&RunGraphSnapshot>| {
        (!adhoc_only)
            .then_some(target_str)
            .flatten()
            .and_then(|want| {
                g?.nodes.iter().position(|n| {
                    n.is_shard_root() && n.task_ref.as_ref().is_some_and(|t| t.as_str() == want)
                })
            })
    };
    let mut picked = find_picked(graph.as_ref());
    if let Some(target) = target_str.filter(|_| explicit) {
        acdd_core::contracts::ids::TaskRef::new(target).map_err(|e| bad(&e.to_string()))?;
        if picked.is_none() {
            return Err(bad("snapshot task does not exist"));
        }
    }
    if !adhoc_only && picked.is_some() && primary_lock.is_none() {
        primary_lock = acquire_repo_lock(layout)?;
        run = Some(resolve_active_run(
            config,
            reader,
            req.run.as_deref(),
            None,
        )?);
        graph = run
            .as_ref()
            .map(|run| reader.load_run_graph(&run.run_id))
            .transpose()?
            .flatten();
        picked = find_picked(graph.as_ref());
    }
    let task_run = (!adhoc_only && (explicit || picked.is_some()))
        .then_some(run)
        .flatten();
    let mut scope = None;
    let task_node = if task_run.is_some() {
        let g = graph.as_ref().ok_or_else(|| bad("run graph missing"))?;
        picked.map(|i| {
            scope = Some(container_scope(g, &g.nodes[i]));
            g.nodes[i].clone()
        })
    } else {
        target_str.map(validate_snapshot_label).transpose()?;
        drop(primary_lock.take());
        None
    };
    Ok(SnapshotTaskContext {
        task_run,
        task_node,
        scope,
        picked: picked.is_some(),
        _primary_lock: primary_lock,
    })
}

fn save_snapshot_for_target(
    wt: &Path,
    prefix: &str,
    revision: Option<u32>,
    task_node: Option<&GateNodeRecord>,
    scope: Option<&[String]>,
    policy: &WorkspacePathPolicy,
) -> Result<String, AcddError> {
    let rev = match (revision, task_node) {
        (Some(rev), _) => rev,
        (None, Some(node)) => node.claim_revision,
        (None, None) => list_snapshot_refs(wt, prefix)?
            .iter()
            .filter_map(|(n, _)| parse_canonical_revision(n, prefix))
            .max()
            .map(|n| {
                n.checked_add(1).ok_or_else(|| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        "snapshot revision overflow",
                    )
                })
            })
            .transpose()?
            .unwrap_or(1),
    };
    let reference = format!("{prefix}r{rev}");
    save_task_snapshot(
        wt,
        &reference,
        &current_scope_tree(wt, scope, policy)?,
        task_node.is_none() && revision.is_none(),
    )?;
    Ok(reference)
}

pub(crate) fn handle_snapshot_dyn(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    req: SnapshotReq,
    clock: &dyn Clock,
) -> Result<SnapshotResp, AcddError> {
    use SnapshotAction::{Clear, List, Save};
    check_git_entry_no_symlinks(&config.workspace_root)
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
    let primary = primary_workspace_root(config);
    check_ancestors_no_symlinks(&primary, Path::new(".git/acdd/repo.lock"))
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
    let target_str = req
        .task_ref
        .as_ref()
        .map(|t| t.as_str().to_owned())
        .or_else(|| req.name.clone());
    let layout = resolve_repo_layout_optional(&primary)?;
    let explicit = req.run.is_some();
    let ctx = resolve_snapshot_task_context(
        config,
        reader,
        layout.as_ref(),
        &req,
        target_str.as_deref(),
    )?;
    let (task_run, task_node, scope, _primary_lock) =
        (ctx.task_run, ctx.task_node, ctx.scope, ctx._primary_lock);
    if snapshot_flags_conflict(&req, target_str.is_some(), explicit, ctx.picked) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "snapshot flags do not match save, restore, list, or clear",
        ));
    }
    let prefix = match (task_run.as_ref(), target_str.as_deref()) {
        (Some(run), _) => snapshot_prefix(
            &run.run_id,
            task_node.as_ref().and_then(|node| node.task_ref.as_ref()),
        ),
        (None, Some(name)) => format!("{SNAPSHOT_REF_PREFIX}_adhoc/{name}/"),
        (None, None) => format!("{SNAPSHOT_REF_PREFIX}_adhoc/"),
    };
    let io = matches!(req.action, Save | SnapshotAction::Restore);
    let worktree = resolve_snapshot_worktree(config, &req, task_run.as_ref(), task_node.as_ref())?;
    let target = if (io || req.action == List) && task_node.is_some() {
        snapshot_worktree_layout(config, layout.as_ref(), &worktree)?
    } else {
        resolve_repo_layout(&worktree)?
    };
    if (req.worktree.is_some() || task_node.is_none())
        && canonicalize_macos_var(&worktree) != target.target_worktree
    {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            "snapshot worktree must be a git worktree root".to_owned(),
        ));
    }
    let wt = target.target_worktree.clone();
    let _standalone_guard = (task_run.is_none() && req.action != Clear)
        .then(|| acquire_repo_lock(Some(&target)))
        .transpose()?
        .flatten();
    let _held = (task_run.is_some() && req.action != Clear)
        .then(|| try_lock_secondary_repo(layout.as_ref(), &target))
        .transpose()?
        .flatten();
    if req.action == List {
        let refs = list_matching_snapshot_refs(&wt, &prefix, target_str.is_some(), req.revision)?;
        return Ok(SnapshotResp { refs });
    }
    if req.action == Clear {
        let refs = clear_snapshot_refs(
            (config, layout.as_ref()),
            task_run.is_some(),
            &wt,
            prefix,
            target_str.is_some(),
            &req,
            clock,
        )?;
        return Ok(SnapshotResp { refs });
    }
    let policy = build_path_policy(config, reader, &[], task_run.as_ref(), Some(&wt))?;
    let reference = if req.action == Save {
        save_snapshot_for_target(
            &wt,
            &prefix,
            req.revision,
            task_node.as_ref(),
            scope.as_deref(),
            &policy,
        )?
    } else {
        restore_task_snapshot(&wt, &prefix, req.revision, scope.as_deref(), &policy)?
    };
    Ok(SnapshotResp {
        refs: vec![reference],
    })
}

pub(crate) fn handle_extend_scope_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    req: ExtendScopeReq,
    clock: &dyn Clock,
) -> Result<ExtendScopeResp, AcddError> {
    with_repo_lock_and_maintenance(config, backend, |_primary, _layout| {
        let loaded = load_active_run_graph(config, backend, req.run.as_deref(), None)?;
        let cursor = parse_cursor_for_snapshot(&loaded.snapshot, &req.node)?;
        let run = &loaded.snapshot.run;
        let run_wt = run
            .worktree
            .as_deref()
            .map(Path::new)
            .unwrap_or(&config.worktree);
        let policy = loaded.path_policy(config, backend, Some(run_wt))?;
        let owners = crate::context::slices::spec_owners_for_admission(config, run)?;
        let obs = ValidatedObservations {
            path_policy: Some(policy),
            now_utc: clock.now_utc_iso_ms(),
            ..ValidatedObservations::default()
        };

        let outcome = evaluate_transition(
            &loaded.snapshot,
            &loaded.machine_profile,
            &obs,
            &TransitionInput::ExtendScope(ExtendScopeInput {
                node_cursor: cursor.clone(),
                paths: req.paths,
                reason: req.reason,
                worker_id: req.worker_id,
                owners,
            }),
        )?;
        let TransitionOutcome::Plan(plan) = outcome else {
            unreachable!();
        };

        let contract_revision = plan
            .node_patches
            .first()
            .and_then(|p| p.contract_revision)
            .unwrap_or(1);
        let mut admitted_scope = Vec::new();
        let node_id = cursor.to_node_id()?;
        if let Some(orig) = loaded
            .snapshot
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == node_id)
        {
            let mut merged = container_scope(&loaded.snapshot, orig);
            if let Some(ext) = plan
                .node_patches
                .first()
                .and_then(|p| p.extended_scope.as_ref())
            {
                for e in ext {
                    if !merged.contains(&e.path) {
                        merged.push(e.path.clone());
                    }
                }
            }
            admitted_scope = merged;
        }

        exec_tx_with(backend, |tx| {
            tx.apply_transition_plan(&loaded.snapshot.run.run_id, &plan)
        })?;
        publish_extend_scope_telemetry(
            config,
            backend,
            &loaded.snapshot,
            run_wt,
            &cursor,
            &node_id,
            &admitted_scope,
        );

        Ok(ExtendScopeResp {
            run_id: loaded.snapshot.run.run_id,
            node_cursor: cursor,
            contract_revision,
            admitted_scope,
        })
    })
}

fn publish_extend_scope_telemetry(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    snapshot: &crate::types::RunGraphSnapshot,
    run_wt: &Path,
    cursor: &NodeCursor,
    node_id: &str,
    admitted_scope: &[String],
) {
    let active_orig = snapshot.nodes.iter().find(|n| {
        n.node_id.as_str() == node_id && n.status == crate::types::NodeStatus::InProgress
    });
    let claim_wt = active_orig
        .and_then(|o| o.worktree.as_deref())
        .map(Path::new)
        .unwrap_or(run_wt);
    let claim_snap = active_orig.and_then(|orig| {
        orig.worker_id
            .as_ref()
            .map(|wid| crate::observability::ActiveClaimSnapshot {
                schema_version: crate::observability::STATE_SNAPSHOT_SCHEMA_VERSION,
                run_id: snapshot.run.run_id.clone(),
                node_cursor: cursor.clone(),
                claim_revision: orig.claim_revision,
                worker_id: wid.clone(),
                scope: admitted_scope.to_vec(),
            })
    });
    let expected = active_orig.map(|orig| (cursor, orig.claim_revision));
    let primary = crate::usecases::lifecycle::primary_workspace_root(config);
    crate::usecases::lifecycle::publish_post_commit_telemetry(
        backend,
        &primary,
        Some(crate::usecases::lifecycle::ClaimMirrorUpdate {
            worktree: claim_wt,
            snapshot: claim_snap.as_ref(),
            expected,
        }),
        snapshot,
        true,
        |store_seq, post_graph| {
            let target_node_id = post_graph
                .nodes
                .iter()
                .find(|n| n.node_id.as_str() == node_id)
                .map(|n| n.node_id.clone())
                .unwrap_or_else(|| post_graph.nodes[0].node_id.clone());
            vec![crate::types::TransitionEventEnvelope::new(
                store_seq,
                post_graph.run.run_id.clone(),
                crate::types::TransitionEvent::ScopeAutoAdmitted {
                    node_id: target_node_id,
                    paths: admitted_scope.to_vec(),
                },
            )]
        },
        None,
    );
}

pub(crate) fn handle_reopen_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    req: ReopenReq,
    clock: &dyn Clock,
) -> Result<ReopenResp, AcddError> {
    with_repo_lock_and_maintenance(config, backend, |_primary, _layout| {
        let loaded = load_active_run_graph(config, backend, req.run.as_deref(), None)?;
        let cursor = parse_cursor_for_snapshot(&loaded.snapshot, &req.node)?;
        let obs = ValidatedObservations {
            now_utc: clock.now_utc_iso_ms(),
            ..ValidatedObservations::default()
        };

        let outcome = evaluate_transition(
            &loaded.snapshot,
            &loaded.machine_profile,
            &obs,
            &TransitionInput::Reopen(ReopenInput {
                node_cursor: cursor.clone(),
                cascade: req.cascade,
                reason: req.reason.clone(),
            }),
        )?;
        let TransitionOutcome::Plan(mut plan) = outcome else {
            unreachable!();
        };

        if let Some(ref reason) = req.reason {
            if !reason.trim().is_empty()
                && config.modules.is_subsystem_enabled(SubsystemId::Blackboard)
            {
                plan.push_blackboard(BlackboardRecord {
                    id: None,
                    run_id: loaded.snapshot.run.run_id.clone(),
                    node_id: Some(acdd_core::contracts::ids::NodeId::new(
                        cursor.to_node_id()?,
                    )?),
                    recipient_node_id: None,
                    subtask_ref: None,
                    gate: None,
                    author: "operator".to_owned(),
                    topic: BlackboardTopic::Notes,
                    status: BlackboardStatus::Open,
                    payload: format!("Reopened {cursor}: {}", reason.trim()),
                    created_at: obs.now_utc.clone(),
                    mentions: Vec::new(),
                    thread_id: None,
                    seq: 0,
                });
            }
        }

        let affected_nodes: Vec<String> = plan
            .node_patches
            .iter()
            .map(|p| p.node_id.as_str().to_owned())
            .collect();
        exec_tx_with(backend, |tx| {
            tx.apply_transition_plan(&loaded.snapshot.run.run_id, &plan)
        })?;

        Ok(ReopenResp {
            run_id: loaded.snapshot.run.run_id,
            node_cursor: cursor,
            affected_nodes,
        })
    })
}

pub(crate) fn handle_subtask_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    req: SubtaskReq,
    clock: &dyn Clock,
) -> Result<SubtaskResp, AcddError> {
    ensure_state_enabled(config)?;
    if matches!(
        req.status,
        SubtaskStatus::Completed | SubtaskStatus::Cancelled
    ) && req.evidence.as_deref().is_none_or(|e| e.trim().is_empty())
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "subtask '{}' status '{}' requires non-empty evidence",
                req.subtask_ref, req.status
            ),
        ));
    }

    with_repo_lock_and_maintenance_unchecked(config, backend, |_primary, _layout| {
        let run = resolve_active_run(config, backend, req.run.as_deref(), None)?;
        let snapshot = backend
            .load_run_graph(&run.run_id)?
            .ok_or_else(|| AcddError::new(ErrorCode::RunSelectorAmbiguous, "run missing"))?;
        let task_node_id = format!("task:{}", req.task_ref);
        if !snapshot
            .nodes
            .iter()
            .any(|n| n.node_id.as_str() == task_node_id)
        {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "task '{}' does not exist in run '{}'",
                    req.task_ref, run.run_id
                ),
            ));
        }

        let existing = snapshot
            .subtasks
            .iter()
            .find(|s| s.node_id.as_str() == task_node_id && s.subtask_ref == req.subtask_ref);
        let (seq_order, title) = match existing {
            Some(s) => (s.seq_order, s.title.clone()),
            None => {
                let next_seq = snapshot
                    .subtasks
                    .iter()
                    .filter(|s| s.node_id.as_str() == task_node_id)
                    .map(|s| s.seq_order + 1)
                    .max()
                    .unwrap_or(0);
                (next_seq, req.subtask_ref.as_str().to_owned())
            }
        };

        let record = SubtaskRecord {
            run_id: snapshot.run.run_id,
            node_id: acdd_core::contracts::ids::NodeId::new(task_node_id)?,
            subtask_ref: req.subtask_ref,
            seq_order,
            title,
            status: req.status,
            evidence: req.evidence,
            updated_at: clock.now_utc_iso_ms(),
        };

        exec_tx_with(backend, |tx| tx.upsert_subtask(&record))?;
        Ok(SubtaskResp { subtask: record })
    })
}

pub(crate) fn handle_blackboard_post_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    req: BlackboardPostReq,
    clock: &dyn Clock,
) -> Result<BlackboardPostResp, AcddError> {
    ensure_blackboard_enabled(config)?;
    if req.author.trim().is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "blackboard post invalid: empty 'author' (expected non-empty worker/agent identifier)",
        ));
    }
    if req.payload.trim().is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "blackboard post invalid: empty 'payload' (expected non-empty message text or JSON payload)",
        ));
    }

    with_repo_lock_and_maintenance_unchecked(config, backend, |_primary, _layout| {
        let crate::usecases::lifecycle::LoadedRunGraph {
            snapshot,
            profile,
            machine_profile,
        } = load_active_run_graph(config, backend, req.run.as_deref(), None)?;

        let node_id = req
            .node
            .as_deref()
            .map(|raw| {
                parse_cursor_for_snapshot(&snapshot, raw)?
                    .to_node_id()
                    .map_err(AcddError::from)
            })
            .transpose()?;
        let recipient_node_id = req
            .recipient_node
            .as_deref()
            .map(|raw| {
                parse_cursor_for_snapshot(&snapshot, raw)?
                    .to_node_id()
                    .map_err(AcddError::from)
            })
            .transpose()?;

        let target = node_id.as_deref().or(recipient_node_id.as_deref());
        if req.topic == BlackboardTopic::Decisions
            && crate::usecases::submit::is_unbound_budget_approval(
                &snapshot,
                &machine_profile,
                &req.payload,
                target,
            )?
        {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "blackboard post invalid: a numeric budget approval needs a target 'node' or 'recipient_node' that is a budget-enforced task gate (e.g. a build gate) or its own container (task:<ref>) in run '{}' (got {target:?}); any other target never lifts a budget",
                    snapshot.run.run_id
                ),
            ));
        }

        let (mentions, thread_id) = crate::usecases::swarm_ops::extract_blackboard_mentions(
            &snapshot,
            &profile,
            target,
            recipient_node_id.as_deref(),
            &req.payload,
        );

        let item = BlackboardRecord {
            id: None,
            run_id: snapshot.run.run_id,
            node_id: node_id
                .map(acdd_core::contracts::ids::NodeId::new)
                .transpose()?,
            recipient_node_id: recipient_node_id
                .map(acdd_core::contracts::ids::NodeId::new)
                .transpose()?,
            subtask_ref: req.subtask_ref,
            gate: req.gate,
            author: req.author,
            topic: req.topic,
            status: BlackboardStatus::Open,
            payload: req.payload,
            created_at: clock.now_utc_iso_ms(),
            mentions,
            thread_id: thread_id
                .map(acdd_core::contracts::ids::ThreadId::new)
                .transpose()?,
            seq: 0,
        };

        let stored = exec_tx_with(backend, |tx| tx.insert_blackboard(&item))?;
        Ok(BlackboardPostResp { entry: stored })
    })
}

type PluginToolContext = (Option<RunId>, Option<NodeCursor>, Option<PathBuf>);

fn resolve_plugin_tool_context(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    req: &CallPluginToolReq,
) -> Result<PluginToolContext, AcddError> {
    if req.run.is_none() && req.node.is_none() {
        return Ok((
            None,
            None,
            req.worktree.as_deref().map(canonicalize_macos_var),
        ));
    }
    ensure_state_enabled(config)?;
    let run = resolve_active_run(config, backend, req.run.as_deref(), req.worktree.as_deref())?;
    let snapshot = backend
        .load_run_graph(&run.run_id)?
        .ok_or_else(|| AcddError::new(ErrorCode::RunSelectorAmbiguous, "run missing"))?;
    let cursor = req
        .node
        .as_deref()
        .map(|raw| parse_cursor_for_snapshot(&snapshot, raw))
        .transpose()?;
    let wt = if let Some(ref c) = cursor {
        let node_id = c.to_node_id()?;
        let node = snapshot
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == node_id)
            .ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("node '{c}' does not exist in run '{}'", run.run_id),
                )
            })?;
        let inherited = (req.worktree.is_none() && node.worktree.is_none())
            .then(|| {
                node.parent_id
                    .as_ref()
                    .and_then(|pid| snapshot.nodes.iter().find(|n| n.node_id == *pid))
                    .and_then(|p| p.worktree.as_deref())
                    .map(|p| canonicalize_macos_var(Path::new(p)))
            })
            .flatten();
        Some(inherited.unwrap_or_else(|| {
            resolve_node_worktree(config, &snapshot.run, node, req.worktree.as_deref())
        }))
    } else {
        req.worktree
            .as_deref()
            .map(canonicalize_macos_var)
            .or_else(|| {
                run.worktree
                    .as_deref()
                    .map(|p| canonicalize_macos_var(Path::new(p)))
            })
    };
    Ok((Some(run.run_id), cursor, wt))
}

pub(crate) fn handle_call_plugin_tool_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: CallPluginToolReq,
) -> Result<CallPluginToolResp, AcddError> {
    let primary = primary_workspace_root(config);
    let (run_id, node_cursor, worktree) = resolve_plugin_tool_context(config, backend, &req)?;

    let tool_req = DomainToolReq {
        workspace_root: primary,
        worktree,
        run_id,
        node_cursor,
    };

    let output = provider.call_tool(&req.tool_name, &req.args, &tool_req)?;

    Ok(CallPluginToolResp {
        tool_name: req.tool_name,
        output,
    })
}

fn parse_older_than(raw: &str) -> Result<u64, AcddError> {
    let bad = || {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid duration '{raw}'"),
        )
    };
    let (n, unit) = (!raw.is_empty() && raw.is_ascii())
        .then(|| raw.split_at(raw.len() - 1))
        .ok_or_else(bad)?;
    let mult = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        "w" => 604800,
        _ => return Err(bad()),
    };
    n.parse::<u64>()
        .ok()
        .filter(|v| *v > 0)
        .and_then(|v| v.checked_mul(mult))
        .ok_or_else(bad)
}
