//! Worktree-aware code-map snapshot admission and worktree adapter resolution.

use acdd_core::config::{Adapter, ACDD_CONFIG_FILE};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::git::primary_worktree_root;
use acdd_index::db::{CodeMapReader, LockedCodeMapSession};
use acdd_index::lint_config::LintConfig;
use std::path::{Path, PathBuf};

pub(super) fn worktree_code_db_candidate(
    root: &Path,
    worktree: &Path,
    code_db: Option<&Path>,
) -> (PathBuf, PathBuf) {
    let primary = primary_worktree_root(worktree)
        .or_else(|| primary_worktree_root(root))
        .unwrap_or_else(|| root.to_path_buf());
    let wt_override: Option<PathBuf> = code_db.filter(|p| p.is_absolute()).and_then(|p| {
        let canon = acdd_core::fs::path_identity::canonicalize_macos_var(p);
        canon
            .strip_prefix(acdd_core::fs::path_identity::canonicalize_macos_var(
                worktree,
            ))
            .or_else(|_| {
                canon.strip_prefix(acdd_core::fs::path_identity::canonicalize_macos_var(
                    &primary,
                ))
            })
            .or_else(|_| {
                canon.strip_prefix(acdd_core::fs::path_identity::canonicalize_macos_var(root))
            })
            .ok()
            .map(Path::to_path_buf)
    });
    let primary_override: Option<PathBuf> = code_db.filter(|p| p.is_absolute()).and_then(|p| {
        let canon = acdd_core::fs::path_identity::canonicalize_macos_var(p);
        canon
            .strip_prefix(acdd_core::fs::path_identity::canonicalize_macos_var(
                worktree,
            ))
            .or_else(|_| {
                canon.strip_prefix(acdd_core::fs::path_identity::canonicalize_macos_var(root))
            })
            .ok()
            .map(Path::to_path_buf)
    });
    let wt_candidate =
        acdd_core::config::resolve_code_db_path(worktree, wt_override.as_deref().or(code_db));
    let primary_candidate =
        acdd_core::config::resolve_code_db_path(&primary, primary_override.as_deref().or(code_db));
    (wt_candidate, primary_candidate)
}

pub(super) fn open_code_db_readonly_result(
    root: &Path,
    worktree: &Path,
    code_db: Option<&Path>,
) -> Result<Option<CodeMapReader>, AcddError> {
    let (wt_candidate, primary_candidate) = worktree_code_db_candidate(root, worktree, code_db);
    let mut errors = Vec::new();
    for candidate in [wt_candidate, primary_candidate] {
        if candidate.is_file() {
            match CodeMapReader::open_raw_confined_readonly(&candidate) {
                Ok(reader) => return Ok(Some(reader)),
                Err(err) => errors.push(format!("{}: {err}", candidate.display())),
            }
        }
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
