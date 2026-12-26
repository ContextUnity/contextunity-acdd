//! Worktree-aware code-map snapshot admission and worktree adapter resolution.

use acdd_core::config::{Adapter, ACDD_CONFIG_FILE};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::git::primary_worktree_root;
use acdd_index::db::{CodeMapReader, LockedCodeMapSession};
use acdd_index::lint_config::LintConfig;
use std::path::{Path, PathBuf};

fn strip_override_rel(code_db: Option<&Path>, prefixes: &[&Path]) -> Option<PathBuf> {
    let abs = code_db.filter(|p| p.is_absolute())?;
    let canon = acdd_core::fs::path_identity::canonicalize_macos_var(abs);
    prefixes.iter().find_map(|prefix| {
        canon
            .strip_prefix(acdd_core::fs::path_identity::canonicalize_macos_var(prefix))
            .ok()
            .map(Path::to_path_buf)
    })
}

pub(super) fn worktree_code_db_candidate(
    root: &Path,
    worktree: &Path,
    code_db: Option<&Path>,
) -> (PathBuf, PathBuf) {
    let primary = primary_worktree_root(worktree)
        .or_else(|| primary_worktree_root(root))
        .unwrap_or_else(|| root.to_path_buf());
    let wt_override = strip_override_rel(code_db, &[worktree, &primary, root]);
    let primary_override = strip_override_rel(code_db, &[worktree, root]);
    let wt_candidate =
        acdd_core::config::resolve_code_db_path(worktree, wt_override.as_deref().or(code_db));
    let primary_candidate =
        acdd_core::config::resolve_code_db_path(&primary, primary_override.as_deref().or(code_db));
    (wt_candidate, primary_candidate)
}

pub(super) fn linked_worktree_overlay_paths(
    worktree: &Path,
    primary_candidate: &Path,
) -> Option<(PathBuf, PathBuf)> {
    // allow-discard: fall back to legacy candidate lookup when worktree overlay path is unavailable
    let primary = acdd_index::db::facade::overlay::boundary_entry(worktree, None).ok()??;
    let overlay =
        // allow-discard: fall back to legacy candidate lookup when overlay path cannot be confined
        acdd_index::db::facade::overlay::overlay_path_for_worktree(&primary, worktree).ok()?;
    if primary_candidate.is_file() && overlay.is_file() {
        Some((primary_candidate.to_path_buf(), overlay))
    } else {
        None
    }
}

pub(super) fn open_code_db_readonly_result(
    root: &Path,
    worktree: &Path,
    code_db: Option<&Path>,
) -> Result<Option<CodeMapReader>, AcddError> {
    let (wt_candidate, primary_candidate) = worktree_code_db_candidate(root, worktree, code_db);
    let default_wt_db = acdd_core::config::resolve_code_db_path(worktree, None);
    if code_db.is_none() && wt_candidate == default_wt_db {
        if let Some((base_db, overlay_path)) =
            linked_worktree_overlay_paths(worktree, &primary_candidate)
        {
            return CodeMapReader::open_with_overlay(&base_db, &overlay_path)
                .map(Some)
                .map_err(|err| {
                    AcddError::new(
                        ErrorCode::BackendConflict,
                        format!("failed to compose worktree overlay: {err}"),
                    )
                });
        }
        if acdd_index::db::facade::overlay::boundary_entry(worktree, None)
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::BackendConflict,
                    format!("failed to resolve primary worktree: {err}"),
                )
            })?
            .is_some()
        {
            if primary_candidate.is_file() {
                return CodeMapReader::open_raw_confined_readonly(&primary_candidate)
                    .map(Some)
                    .map_err(|err| {
                        AcddError::new(
                            ErrorCode::BackendConflict,
                            format!(
                                "failed to open primary code-map database '{}': {err}",
                                primary_candidate.display()
                            ),
                        )
                    });
            }
            return Ok(None);
        }
    }
    let mut errors = Vec::new();
    let mut try_open = |candidate: &Path| {
        if !candidate.is_file() {
            return None;
        }
        match CodeMapReader::open_raw_confined_readonly(candidate) {
            Ok(reader) => Some(reader),
            Err(err) => {
                errors.push(format!("{}: {err}", candidate.display()));
                None
            }
        }
    };
    if let Some(reader) = try_open(&wt_candidate).or_else(|| try_open(&primary_candidate)) {
        return Ok(Some(reader));
    }
    if !errors.is_empty() {
        return Err(AcddError::new(
            ErrorCode::BackendConflict,
            format!(
                "failed to open code-map database candidate(s): {}",
                errors.join("; ")
            ),
        ));
    }
    Ok(None)
}

/// Strictly non-mutating, non-blocking read-only snapshot admission with primary-worktree fallback.
pub(crate) fn open_strict_readonly_code_snapshot(
    root: &Path,
    worktree: &Path,
    code_db: Option<&Path>,
) -> Option<LockedCodeMapSession> {
    let (wt_candidate, primary_candidate) = worktree_code_db_candidate(root, worktree, code_db);
    let default_wt_db = acdd_core::config::resolve_code_db_path(worktree, None);
    if wt_candidate == default_wt_db {
        if let Some((base_db, overlay_path)) =
            linked_worktree_overlay_paths(worktree, &primary_candidate)
        {
            // Never silently serve un-overlaid primary DB when an overlay exists but fails to compose.
            // allow-discard: non-blocking snapshot returns None on overlay error
            return LockedCodeMapSession::open_with_overlay(&base_db, &overlay_path).ok();
        }
        if let Some(primary_root) =
            // allow-discard: non-blocking snapshot returns None when primary lookup fails
            acdd_index::db::facade::overlay::boundary_entry(worktree, None)
                    .ok()
                    .flatten()
        {
            if primary_candidate.is_file() {
                // allow-discard: return None when primary snapshot unavailable
                return LockedCodeMapSession::open_strict_readonly_snapshot(
                    &primary_candidate,
                    &primary_root,
                    None,
                )
                .ok();
            }
            return None;
        }
    }
    if wt_candidate.is_file() {
        if let Ok(locked) = // allow-discard: fall back to primary snapshot or None
            LockedCodeMapSession::open_strict_readonly_snapshot(
                &wt_candidate,
                worktree,
                None,
            )
        {
            return Some(locked);
        }
    }
    if primary_candidate != wt_candidate && primary_candidate.is_file() {
        let primary_root = primary_worktree_root(worktree)
            .or_else(|| primary_worktree_root(root))
            .unwrap_or_else(|| root.to_path_buf());
        // allow-discard: return None when primary snapshot unavailable
        if let Ok(locked) = LockedCodeMapSession::open_strict_readonly_snapshot(
            &primary_candidate,
            &primary_root,
            None,
        ) {
            return Some(locked);
        }
    }
    None
}

pub(super) fn local_adapter_path_for_worktree(
    root: &Path,
    worktree: &Path,
    fallback: &Adapter,
) -> Option<PathBuf> {
    let abs = fallback.adapter_path.as_deref()?;
    let canon = acdd_core::fs::path_identity::canonicalize_macos_var(abs);
    let primary = primary_worktree_root(worktree).or_else(|| primary_worktree_root(root));
    let rel = canon
        .strip_prefix(acdd_core::fs::path_identity::canonicalize_macos_var(
            worktree,
        ))
        .ok()
        .or_else(|| {
            canon
                .strip_prefix(acdd_core::fs::path_identity::canonicalize_macos_var(root))
                .ok()
        })
        .or_else(|| {
            primary.as_deref().and_then(|p| {
                canon
                    .strip_prefix(acdd_core::fs::path_identity::canonicalize_macos_var(p))
                    .ok()
            })
        })?;
    acdd_core::fs::confined_io::checked_child(worktree, rel) // allow-discard: unconfined adapter path returns None
        .ok()
        .filter(|p| p.is_file())
}

/// Worktree workspace adapter with its lint configuration, resolved together.
pub(crate) struct WorktreeConfig {
    pub(crate) adapter: Adapter,
    pub(crate) lint: LintConfig,
}

pub(crate) fn resolve_worktree_config(
    root: &Path,
    worktree: &Path,
    fallback: &Adapter,
    fallback_lint: &LintConfig,
) -> anyhow::Result<WorktreeConfig> {
    let local_path = local_adapter_path_for_worktree(root, worktree, fallback);
    let has_default =
        acdd_core::fs::confined_io::checked_child(worktree, Path::new(ACDD_CONFIG_FILE))
            .is_ok_and(|p| p.is_file());
    if local_path.is_some() || has_default {
        return acdd_index::scanner::load_workspace(worktree, local_path.as_deref())
            .map(|(adapter, lint)| WorktreeConfig { adapter, lint })
            .map_err(|err| {
                anyhow::anyhow!(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("failed to load worktree adapter: {err}"),
                ))
            });
    }
    Ok(WorktreeConfig {
        adapter: fallback.clone(),
        lint: fallback_lint.clone(),
    })
}

/// Computes paths that differ between `previous` and `current` inventories.
fn changed_inventory_paths<'a>(
    previous: &'a [acdd_index::models::FileEntry],
    current: &'a [acdd_index::models::FileEntry],
) -> std::collections::BTreeSet<&'a str> {
    use std::collections::BTreeMap;
    let prev_map: BTreeMap<&str, _> = previous.iter().map(|e| (e.path.as_str(), e)).collect();
    let curr_map: BTreeMap<&str, _> = current.iter().map(|e| (e.path.as_str(), e)).collect();
    prev_map
        .keys()
        .chain(curr_map.keys())
        .filter(|path| match (prev_map.get(**path), curr_map.get(**path)) {
            (Some(old), Some(new)) => {
                old.digest != new.digest
                    || old.language != new.language
                    || old.is_doc != new.is_doc
                    || old.role != new.role
            }
            _ => true,
        })
        .copied()
        .collect()
}

/// Reuses `pre_scan` when present, otherwise scans `worktree` reusing `previous` metadata.
fn scan_or_reuse_inventory<'a>(
    worktree: &Path,
    adapter: &Adapter,
    previous: &[acdd_index::models::FileEntry],
    pre_scan: Option<&'a acdd_index::scanner::ScanReport>,
) -> anyhow::Result<std::borrow::Cow<'a, acdd_index::scanner::ScanReport>> {
    match pre_scan {
        Some(s) => Ok(std::borrow::Cow::Borrowed(s)),
        None => {
            let watched: std::collections::BTreeSet<String> =
                previous.iter().map(|e| e.path.clone()).collect();
            Ok(std::borrow::Cow::Owned(
                acdd_index::scanner::scan_reusing_watching(worktree, adapter, previous, &watched)?,
            ))
        }
    }
}

fn primary_policy_drifted(
    primary_session: &LockedCodeMapSession,
    primary: &Path,
    adapter: &Adapter,
) -> anyhow::Result<bool> {
    let primary_adapter = primary_session.reader().read_policy(primary)?;
    Ok(primary_adapter.digest != adapter.digest
        || primary_adapter.linked_workspaces != adapter.linked_workspaces)
}

fn read_overlay_baseline(
    primary_session: &LockedCodeMapSession,
    primary_db: &Path,
    overlay_path: &Path,
) -> anyhow::Result<Option<(Vec<acdd_index::models::FileEntry>, String)>> {
    if overlay_path.is_file() {
        // Keep `primary_session`'s shared lock held across policy and overlay baseline reads.
        acdd_index::db::facade::overlay::overlay_inventory_if_anchored_locked(
            primary_db,
            overlay_path,
        )
    } else {
        let inv = primary_session.reader().inventory_snapshot()?;
        let digest = primary_session
            .reader()
            .manifest_digest()?
            .unwrap_or_default();
        Ok(Some((inv, digest)))
    }
}

/// Shared linked-worktree overlay freshness check & refresh owner used by both `lint_domain`
/// and MCP admission (available with `--no-default-features`).
///
/// Returns `Ok(true)` when `worktree` is a linked Git worktree (failing closed with
/// `PRIMARY_INDEX_MISSING` when primary DB is absent), or `Ok(false)` for primary/non-git dirs.
pub(crate) fn try_refresh_linked_overlay(
    worktree: &Path,
    db: &Path,
    adapter: &Adapter,
    adapter_path: Option<&Path>,
    cache_dir: Option<&Path>,
    pre_scan: Option<&acdd_index::scanner::ScanReport>,
    before_publish: Option<&(dyn Fn() -> anyhow::Result<()> + Sync)>,
) -> anyhow::Result<bool> {
    let Some(primary) = acdd_index::db::facade::overlay::boundary_entry(worktree, Some(db))? else {
        return Ok(false);
    };
    let primary_db = acdd_core::config::resolve_code_db_path(&primary, None);
    if !primary_db.is_file() {
        anyhow::bail!(
            "PRIMARY_INDEX_MISSING: primary code-map not found at '{}'; run 'acdd build' in the primary worktree first",
            primary_db.display()
        );
    }
    let overlay_path =
        acdd_index::db::facade::overlay::overlay_path_for_worktree(&primary, worktree)?;
    let primary_session = CodeMapReader::open_locked(&primary_db, &primary)?;
    let policy_drifted = primary_policy_drifted(&primary_session, &primary, adapter)?;
    let baseline = read_overlay_baseline(&primary_session, &primary_db, &overlay_path)?;
    drop(primary_session);
    let Some((previous, expected_manifest_digest)) = baseline else {
        acdd_index::pipeline::delta_with_selection_and_guard(
            worktree,
            db,
            &[],
            adapter_path,
            cache_dir,
            before_publish,
        )?;
        return Ok(true);
    };
    let scan = scan_or_reuse_inventory(worktree, adapter, &previous, pre_scan)?;
    let manifests =
        acdd_index::languages::dependency_registry::DependencyRegistry::try_collect_with_paths(
            worktree,
            Some(adapter),
            &scan.dependency_manifests,
        )?;
    let modified: Vec<PathBuf> = changed_inventory_paths(&previous, &scan.entries)
        .into_iter()
        .map(PathBuf::from)
        .collect();
    if policy_drifted || !modified.is_empty() || manifests.digest() != expected_manifest_digest {
        acdd_index::pipeline::delta_with_selection_and_guard(
            worktree,
            db,
            &modified,
            adapter_path,
            cache_dir,
            before_publish,
        )?;
    }
    Ok(true)
}

#[cfg(test)]
#[test]
fn worktree_code_db_candidate_resolves_absolute_override_per_root() {
    let primary = Path::new("/ws-primary");
    let nested = primary.join(".worktrees/wt");
    let own_db = nested.join(".acdd/code.sqlite");
    let primary_db = primary.join(".acdd/code.sqlite");
    // (worktree, code_db, expected worktree candidate, expected primary candidate)
    for (code_db, wt_expected, primary_expected) in [
        (Some(&own_db), own_db.clone(), primary_db.clone()),
        (Some(&primary_db), own_db.clone(), primary_db.clone()),
        // A worktree nested under the primary checkout keeps its own default candidate.
        (
            None,
            nested.join(".acdd/code-map.sqlite"),
            primary.join(".acdd/code-map.sqlite"),
        ),
    ] {
        let (wt, pr) = worktree_code_db_candidate(primary, &nested, code_db.map(PathBuf::as_path));
        assert_eq!(wt, wt_expected, "worktree candidate for {code_db:?}");
        assert_eq!(pr, primary_expected, "primary candidate for {code_db:?}");
    }
}
