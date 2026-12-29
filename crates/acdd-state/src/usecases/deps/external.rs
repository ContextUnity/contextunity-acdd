//! External cross-run/cross-workspace dependency resolution and run-level `depends_on` checks.

use super::snapshot::{
    find_latest_matching_tombstone, load_dep_snapshot, tombstone_superseded_by_cleared,
    DepSnapshot, PreloadedDepContext,
};
use super::syntax::{
    checkout_scoped_target_selector, resolve_observation_context, run_in_checkout,
    run_matches_selector,
};
use crate::store::traits::StateReader;
use crate::store::{StateStoreFactory, StateStoreUrl};
use crate::types::{NodeStatus, RunGraphSnapshot, RunRecord, RunTombstoneRecord, TerminalStatus};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::lifecycle::{list_all_runs, list_all_tombstones, primary_workspace_root};
use acdd_core::config::load_checkout_adapter;
use acdd_core::config::SpecConfig;
use acdd_core::contracts::ids::{CommitOid, RunId, TaskRef};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::workspace_paths::canonical_root;
use acdd_core::git::{list_owned_worktrees, read_git_blob_utf8};
use acdd_core::spec::deps::{
    parse_dep_syntax, resolve_dep_target, DepScope, DepTargetResolution, ParsedDepSyntax,
};
use acdd_core::spec::discovery::collections::parse_spec_at_relpath;
use acdd_core::spec::discovery::confined::read_confined_utf8;
use acdd_core::spec::discovery::repos::{
    is_git_repo, resolve_linked_workspace_root, resolve_spec_repositories,
};
use acdd_core::spec::overlay::{DepRuntimeLookup, RuntimeDepResolution};
use acdd_core::spec::{SpecDocument, SpecStatus};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn verify_archived_task_completed(
    ws_path: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    arch_rel: &str,
    closed_commit: Option<&CommitOid>,
    task_ref: &str,
    dep_label: &str,
) -> Result<(), AcddError> {
    let raw = if is_git_repo(ws_path) {
        if let Some(commit_oid) = closed_commit {
            read_git_blob_utf8(ws_path, commit_oid.as_str(), arch_rel)
                .map_err(|err| AcddError::new(ErrorCode::ExternalGitDrift, err.to_string()))?
                .ok_or_else(|| {
                    AcddError::new(
                        ErrorCode::GateVerificationFailed,
                        format!(
                            "spec dependency '{dep_label}' archive '{arch_rel}' not found in closed commit '{commit_oid}'"
                        ),
                    )
                })?
        } else if let Some(head_blob) = read_git_blob_utf8(ws_path, "HEAD", arch_rel)
            .map_err(|err| AcddError::new(ErrorCode::ExternalGitDrift, err.to_string()))?
        {
            head_blob
        } else {
            read_confined_utf8(ws_path, arch_rel).map_err(|err| {
                AcddError::new(
                    ErrorCode::GateVerificationFailed,
                    format!(
                        "spec dependency '{dep_label}' archive '{arch_rel}' is unreadable: {err}"
                    ),
                )
            })?
        }
    } else {
        read_confined_utf8(ws_path, arch_rel).map_err(|err| {
            AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!("spec dependency '{dep_label}' archive '{arch_rel}' is unreadable: {err}"),
            )
        })?
    };
    let (_, parsed) = parse_spec_at_relpath(&raw, arch_rel, collections).map_err(|err| {
        AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("spec dependency '{dep_label}' archive '{arch_rel}' is invalid: {err}"),
        )
    })?;
    archived_task_outcome(&parsed, arch_rel, task_ref, dep_label)
}

/// Evaluate external cross-run/cross-workspace dependencies via strictly read-only [`SqliteStateReader`].
///
/// Cleared runs (`terminal_status == 'cleared'`) NEVER satisfy dependencies.
pub fn collect_external_satisfied_deps(
    config: &StateEngineConfig,
    graph: &RunGraphSnapshot,
) -> Result<Vec<(String, RunId, acdd_core::contracts::ids::DepTaskTarget)>, AcddError> {
    collect_external_satisfied_deps_with_owned(config, graph, None)
}

pub(crate) fn collect_external_satisfied_deps_with_owned(
    config: &StateEngineConfig,
    graph: &RunGraphSnapshot,
    owned: Option<&[PathBuf]>,
) -> Result<Vec<(String, RunId, acdd_core::contracts::ids::DepTaskTarget)>, AcddError> {
    collect_external_satisfied_deps_cached(config, graph, owned, &mut BTreeMap::new())
}

pub(crate) type ExternalDepCache = BTreeMap<
    (PathBuf, String),
    (
        PathBuf,
        Box<dyn StateReader>,
        BTreeMap<String, SpecConfig>,
        DepSnapshot,
    ),
>;

fn is_dep_externally_satisfied_cached(
    config: &StateEngineConfig,
    primary: &Path,
    owned: &[PathBuf],
    run_id: &RunId,
    dep: &crate::types::TaskDependencyRecord,
    contexts: &mut ExternalDepCache,
) -> Result<bool, AcddError> {
    let requested = Path::new(&dep.depends_on_workspace);
    let scoped = requested != Path::new(".") && owned.iter().any(|checkout| checkout == requested);
    if dep.satisfied && !scoped {
        return Ok(true);
    }
    if dep.depends_on_run_id == *run_id {
        return Ok(false);
    }
    let key = (
        if dep.depends_on_workspace == "." {
            config.worktree.clone()
        } else {
            PathBuf::new()
        },
        dep.depends_on_workspace.clone(),
    );
    if !contexts.contains_key(&key) {
        let ws_path = if dep.depends_on_workspace == "." {
            config.worktree.as_path()
        } else {
            Path::new(&dep.depends_on_workspace)
        };
        let (checkout, db_path, collections) =
            resolve_observation_context(ws_path, primary, config, Some(owned))?;
        let reader = StateStoreFactory::open_reader(StateStoreUrl::Sqlite(db_path))?;
        let (snapshot, _) = load_dep_snapshot(&checkout, &collections, reader.as_ref())?;
        contexts.insert(key.clone(), (checkout, reader, collections, snapshot));
    }
    let (checkout, reader, collections, snapshot) = &contexts[&key];
    let preloaded = snapshot.context();
    is_external_task_satisfied(
        reader.as_ref(),
        checkout,
        collections,
        &dep.depends_on_run_id,
        &dep.depends_on_ref,
        scoped.then_some(Path::new(checkout)),
        &preloaded,
    )
}

pub(crate) fn collect_external_satisfied_deps_cached(
    config: &StateEngineConfig,
    graph: &RunGraphSnapshot,
    owned: Option<&[PathBuf]>,
    contexts: &mut ExternalDepCache,
) -> Result<Vec<(String, RunId, acdd_core::contracts::ids::DepTaskTarget)>, AcddError> {
    let needs_eval = graph.dependencies.iter().any(|dep| {
        dep.depends_on_run_id != graph.run.run_id
            && (!dep.satisfied || Path::new(&dep.depends_on_workspace) != Path::new("."))
    });
    if !needs_eval {
        return Ok(Vec::new());
    }
    let primary = primary_workspace_root(config);
    let owned_buf;
    let owned = match owned {
        Some(cached) => cached,
        None => {
            owned_buf = list_owned_worktrees(&primary).unwrap_or_default(); // allow-discard: non-git repo has no owned worktrees
            &owned_buf
        }
    };
    let config = effective_active_run_config(config, &graph.run, &primary, Some(owned))?;
    let mut satisfied = Vec::new();
    for dep in &graph.dependencies {
        if is_dep_externally_satisfied_cached(
            &config,
            &primary,
            owned,
            &graph.run.run_id,
            dep,
            contexts,
        )? {
            satisfied.push((
                dep.depends_on_workspace.clone(),
                dep.depends_on_run_id.clone(),
                dep.depends_on_ref.clone(),
            ));
        }
    }
    Ok(satisfied)
}

fn archived_task_outcome(
    doc: &SpecDocument,
    path: &str,
    task: &str,
    label: &str,
) -> Result<(), AcddError> {
    match doc.item_status(task) {
        None => Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("spec dependency '{label}' does not contain task '{task}' in '{path}'"),
        )),
        Some(st) if st != SpecStatus::Completed => Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("spec dependency '{label}' task '{task}' is not completed"),
        )),
        Some(_) => Ok(()),
    }
}

pub(crate) fn resolve_active_run_dep(
    reader: &dyn StateReader,
    run_sel: &str,
    task_sel: Option<&str>,
    run_checkout: Option<&Path>,
    preloaded: Option<&PreloadedDepContext<'_>>,
) -> Result<Option<RuntimeDepResolution>, AcddError> {
    let owned_runs;
    let runs = if let Some(ctx) = preloaded {
        ctx.runs
    } else {
        owned_runs = list_all_runs(reader, None)?;
        &owned_runs
    };
    let Some(run) = runs.iter().find(|r| {
        run_checkout.is_none_or(|checkout| run_in_checkout(r, checkout))
            && run_matches_selector(r, run_sel)
    }) else {
        return Ok(None);
    };
    let (task_exists, task_completed) = match task_sel {
        Some(t_ref) => {
            if let Some(ctx) = preloaded {
                ctx.task_statuses
                    .get(&(run.run_id.clone(), format!("task:{t_ref}")))
                    .map_or((false, false), |completed| (true, *completed))
            } else {
                match reader.load_node(&run.run_id, &format!("task:{t_ref}"))? {
                    Some(node) => (true, node.status == NodeStatus::Completed),
                    None => (false, false),
                }
            }
        }
        None => (true, false),
    };
    Ok(Some(RuntimeDepResolution::ActiveRun {
        run_id: run.run_id.clone(),
        spec_id: run.spec_id.clone(),
        task_exists,
        task_completed,
    }))
}

pub(crate) fn resolve_tombstone_dep(
    ws_path: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    reader: &dyn StateReader,
    run_sel: &str,
    task_sel: Option<&str>,
    dep_label: &str,
    preloaded: Option<&PreloadedDepContext<'_>>,
) -> Result<Option<RuntimeDepResolution>, AcddError> {
    let owned_tombs;
    let tombs = if let Some(ctx) = preloaded {
        ctx.tombstones
    } else {
        owned_tombs = list_all_tombstones(reader)?;
        &owned_tombs
    };
    let Some(latest) = find_latest_matching_tombstone(tombs, run_sel) else {
        return Ok(None);
    };
    let cleared = latest.terminal_status != TerminalStatus::Completed
        || tombstone_superseded_by_cleared(tombs, latest);
    let task_outcome = if cleared {
        Ok(())
    } else if let Some(t_ref) = task_sel {
        if let Some(ref arch_rel) = latest.archive_path {
            resolve_archived_tombstone_task(
                ws_path,
                collections,
                latest,
                arch_rel,
                t_ref,
                dep_label,
                preloaded,
            )
        } else if latest.is_ephemeral && t_ref == "goal" {
            Ok(())
        } else {
            Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!("dependency '{dep_label}' has no archive to verify task '{t_ref}'"),
            ))
        }
    } else {
        Ok(())
    };
    Ok(Some(RuntimeDepResolution::Tombstone {
        cleared,
        task_outcome,
    }))
}

fn resolve_archived_tombstone_task(
    ws_path: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    latest: &RunTombstoneRecord,
    arch_rel: &str,
    t_ref: &str,
    dep_label: &str,
    preloaded: Option<&PreloadedDepContext<'_>>,
) -> Result<(), AcddError> {
    if let Some(ctx) = preloaded {
        let checkout_doc = latest
            .closed_commit
            .is_none()
            .then(|| {
                ctx.archived_specs
                    .values()
                    .find(|(rel, _)| rel == arch_rel)
                    .map(|(_, doc)| doc)
            })
            .flatten();
        if let Some(doc) = checkout_doc {
            return archived_task_outcome(doc, arch_rel, t_ref, dep_label);
        }
        let preloaded_entry = (ws_path == ctx.workspace || latest.closed_commit.is_some())
            .then(|| ctx.tombstone_archives.get(&latest.run_id))
            .flatten();
        if let Some(entry) = preloaded_entry {
            return match entry {
                Ok(doc) => archived_task_outcome(doc, arch_rel, t_ref, dep_label),
                Err(err) => Err(err.to_state_error(dep_label)),
            };
        }
    }
    verify_archived_task_completed(
        ws_path,
        collections,
        arch_rel,
        latest.closed_commit.as_ref(),
        t_ref,
        dep_label,
    )
}

struct ReaderRuntimeOverlay<'a> {
    reader: &'a dyn StateReader,
    preloaded: Option<&'a PreloadedDepContext<'a>>,
}

impl DepRuntimeLookup for ReaderRuntimeOverlay<'_> {
    fn resolve_active_run_dep(
        &self,
        _ws_path: &Path,
        _collections: &BTreeMap<String, SpecConfig>,
        run_sel: &str,
        task_sel: Option<&str>,
        run_checkout: Option<&Path>,
    ) -> Result<Option<RuntimeDepResolution>, AcddError> {
        resolve_active_run_dep(self.reader, run_sel, task_sel, run_checkout, self.preloaded)
    }

    fn resolve_tombstone_dep(
        &self,
        ws_path: &Path,
        collections: &BTreeMap<String, SpecConfig>,
        run_sel: &str,
        task_sel: Option<&str>,
        dep_label: &str,
    ) -> Result<Option<RuntimeDepResolution>, AcddError> {
        resolve_tombstone_dep(
            ws_path,
            collections,
            self.reader,
            run_sel,
            task_sel,
            dep_label,
            self.preloaded,
        )
    }
}

fn is_external_task_satisfied(
    reader: &dyn StateReader,
    ws_path: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    target_run_id: &RunId,
    target_task_ref: &acdd_core::contracts::ids::DepTaskTarget,
    run_checkout: Option<&Path>,
    preloaded: &PreloadedDepContext<'_>,
) -> Result<bool, AcddError> {
    let task_sel = target_task_ref.task_ref().map(TaskRef::as_str);
    let persisted = preloaded.runs.iter().find(|r| r.run_id == *target_run_id);
    let target = checkout_scoped_target_selector(persisted, target_run_id.as_str(), run_checkout);
    let overlay = ReaderRuntimeOverlay {
        reader,
        preloaded: Some(preloaded),
    };
    match resolve_dep_target(
        DepScope {
            ws_path,
            collections,
            active_specs: None,
            archived_specs: Some(preloaded.archived_specs),
        },
        &overlay,
        target,
        task_sel,
        target_run_id.as_str(),
        run_checkout,
    )? {
        DepTargetResolution::ActiveSpec { .. } | DepTargetResolution::NotFound => Ok(false),
        DepTargetResolution::ActiveRun { task_completed, .. } => Ok(task_completed),
        DepTargetResolution::Tombstone {
            cleared,
            task_outcome,
        } => Ok(!cleared && task_outcome.is_ok()),
        DepTargetResolution::ArchivedSpec {
            completed_doc,
            task_exists,
            task_completed,
            ..
        } => Ok(completed_doc && task_exists && task_completed),
    }
}

type DepWorkspaceTarget = (
    PathBuf,
    BTreeMap<String, SpecConfig>,
    Option<Box<dyn StateReader>>,
);

fn resolve_dep_workspace_target(
    config: &StateEngineConfig,
    primary: &Path,
    source: &Path,
    spec_repos: &BTreeMap<String, PathBuf>,
    ws_alias_opt: Option<&str>,
    trimmed: &str,
) -> Result<DepWorkspaceTarget, AcddError> {
    let Some(ws_alias) = ws_alias_opt else {
        return Ok((
            config.worktree.clone(),
            acdd_core::spec::effective_spec_collections(&config.spec_collections),
            None,
        ));
    };
    let canon =
        resolve_linked_workspace_root(ws_alias, trimmed, &config.linked_workspaces, spec_repos)?;
    if same_repository(primary, &canon) {
        // allow-discard: fall back to loading checkout adapter
        let collections = if canonical_root(source).ok().as_ref() == Some(&canon) {
            acdd_core::spec::effective_spec_collections(&config.spec_collections)
        } else {
            load_checkout_adapter(&canon)?.specs
        };
        return Ok((canon, collections, None));
    }
    let (checkout, db_path, collections) =
        resolve_observation_context(&canon, primary, config, None)?;
    Ok((
        checkout,
        collections,
        Some(StateStoreFactory::open_reader(StateStoreUrl::Sqlite(
            db_path,
        ))?),
    ))
}

fn validate_dep_target_resolution(
    trimmed: &str,
    task_sel: Option<&str>,
    resolution: DepTargetResolution,
) -> Result<(), AcddError> {
    match resolution {
        DepTargetResolution::Tombstone {
            cleared: false,
            task_outcome,
        } => task_outcome,
        DepTargetResolution::Tombstone { cleared: true, .. } => Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!(
                "spec dependency '{trimmed}' was cleared (terminal_status='cleared') and cannot satisfy depends_on"
            ),
        )),
        DepTargetResolution::ArchivedSpec {
            rel_path,
            completed_doc,
            task_exists,
            task_completed,
        } => {
            if !completed_doc {
                return Err(AcddError::new(
                    ErrorCode::GateVerificationFailed,
                    format!(
                        "spec dependency '{trimmed}' targets non-completed archive '{rel_path}'"
                    ),
                ));
            }
            if let Some(t_ref) = task_sel {
                if !task_exists {
                    return Err(AcddError::new(
                        ErrorCode::GateVerificationFailed,
                        format!(
                            "spec dependency '{trimmed}' does not contain task '{t_ref}' in '{rel_path}'"
                        ),
                    ));
                }
                if !task_completed {
                    return Err(AcddError::new(
                        ErrorCode::GateVerificationFailed,
                        format!("spec dependency '{trimmed}' task '{t_ref}' is not completed"),
                    ));
                }
            }
            Ok(())
        }
        DepTargetResolution::ActiveSpec { .. }
        | DepTargetResolution::ActiveRun { .. }
        | DepTargetResolution::NotFound => Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("spec dependency '{trimmed}' is not completed"),
        )),
    }
}

fn verify_single_run_level_dep(
    config: &StateEngineConfig,
    local_reader: &dyn StateReader,
    primary: &Path,
    source: &Path,
    spec_repos: &BTreeMap<String, PathBuf>,
    dep_raw: &str,
) -> Result<(), AcddError> {
    let trimmed = dep_raw.trim();
    if trimmed.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "spec depends_on entry cannot be empty",
        ));
    }
    let (ws_alias_opt, run_sel, task_sel) = match parse_dep_syntax(trimmed, &BTreeSet::new())? {
        ParsedDepSyntax::LocalSpec {
            spec_id,
            task_ref,
            item_ref,
        } => (None, spec_id, task_ref.or(item_ref)),
        ParsedDepSyntax::LinkedSpec {
            ws_alias,
            spec_id,
            task_ref,
            item_ref,
        } => (Some(ws_alias), spec_id, task_ref.or(item_ref)),
        ParsedDepSyntax::LocalTask(task_ref) => {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("unexpected local task dependency '{task_ref}' in '{trimmed}'"),
            ));
        }
    };
    let (ws_path, ws_collections, reader_owned) = resolve_dep_workspace_target(
        config,
        primary,
        source,
        spec_repos,
        ws_alias_opt.as_deref(),
        trimmed,
    )?;
    let reader: &dyn StateReader = reader_owned.as_deref().unwrap_or(local_reader);
    let overlay = ReaderRuntimeOverlay {
        reader,
        preloaded: None,
    };
    let resolution = resolve_dep_target(
        DepScope {
            ws_path: &ws_path,
            collections: &ws_collections,
            active_specs: None,
            archived_specs: None,
        },
        &overlay,
        run_sel.as_str(),
        task_sel.as_deref(),
        trimmed,
        (trimmed.contains('/')
            && acdd_core::git::primary_worktree_root(&ws_path).as_deref() == Some(primary))
        .then_some(ws_path.as_path()),
    )?;
    validate_dep_target_resolution(trimmed, task_sel.as_deref(), resolution)
}

/// Verify run-level `SpecDocument.depends_on` entries are satisfied by completed tombstones or committed archives.
pub fn verify_run_level_depends_on(
    config: &StateEngineConfig,
    local_reader: &dyn StateReader,
    doc: &SpecDocument,
) -> Result<(), AcddError> {
    if doc.depends_on.is_empty() {
        return Ok(());
    }
    let primary = primary_workspace_root(config);
    let source = &config.worktree;
    let spec_repos = resolve_spec_repositories(source, doc);
    for dep_raw in &doc.depends_on {
        verify_single_run_level_dep(config, local_reader, &primary, source, &spec_repos, dep_raw)?;
    }
    Ok(())
}

fn same_repository(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    acdd_core::git::primary_worktree_root(left)
        .zip(acdd_core::git::primary_worktree_root(right))
        .is_some_and(|(a, b)| a == b)
}

fn effective_active_run_config<'a>(
    config: &'a StateEngineConfig,
    run: &RunRecord,
    primary: &Path,
    owned: Option<&[PathBuf]>,
) -> Result<Cow<'a, StateEngineConfig>, AcddError> {
    let checkout = run
        .worktree
        .as_deref()
        .and_then(|path| canonical_root(Path::new(path)).ok()) // allow-discard: missing worktree borrows base config
        .filter(|path| canonical_root(&config.worktree).ok().as_ref() != Some(path)) // allow-discard: uncanonicalized config wt compared as unequal
        .filter(|path| match owned {
            Some(list) => list.contains(path),
            None => list_owned_worktrees(primary).is_ok_and(|list| list.contains(path)),
        });
    let Some(checkout) = checkout else {
        return Ok(Cow::Borrowed(config));
    };
    let adapter = load_checkout_adapter(&checkout)?;
    let mut effective = config.clone();
    effective.state_db_override = Some(config.resolved_state_db_path().0);
    effective.worktree = checkout;
    effective.spec_collections = adapter.specs;
    effective.linked_workspaces = adapter
        .linked_workspaces
        .into_iter()
        .map(|linked| (linked.name, linked.path))
        .collect();
    Ok(Cow::Owned(effective))
}
