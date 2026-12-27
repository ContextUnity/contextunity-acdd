//! Linked workspace path validation and canonical root collection.

use super::constants::DEFAULT_IGNORED_NAMES;
use super::schema::{LinkedWorkspace, LinkedWorkspaceConfig};
use crate::errors::{AcddError, ErrorCode};
use crate::fs::workspace_paths::safe_relative;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Separates a leading workspace bracket from a relative path, e.g. "[workspace]/foo/bar" -> ("[workspace]", "foo/bar").
pub fn workspace_path(path: &str) -> (&str, &str) {
    match path.split_once('/') {
        Some((head, tail)) if head.starts_with('[') && head.ends_with(']') => (head, tail),
        _ => ("", path),
    }
}

pub(super) fn validate_linked_workspace_target(
    canonical_root: &Path,
    lw_name: &str,
    raw_path_str: &str,
) -> std::result::Result<PathBuf, AcddError> {
    if raw_path_str.trim().is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("linked workspace '{lw_name}' has an empty path"),
        ));
    }
    let raw_path = Path::new(raw_path_str);
    let abs_target = if raw_path.is_relative() && safe_relative(raw_path) {
        resolve_safe_relative_target(canonical_root, lw_name, raw_path_str, raw_path)?
    } else {
        resolve_external_target(canonical_root, lw_name, raw_path_str, raw_path)?
    };
    verify_linked_workspace_dir(&abs_target, raw_path.is_absolute(), lw_name, raw_path_str)?;

    let canonical_ws = crate::fs::canonicalize_path(&abs_target).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "failed to canonicalize linked workspace '{lw_name}' path '{raw_path_str}': {err}"
            ),
        )
    })?;
    if raw_path.is_relative()
        && safe_relative(raw_path)
        && !canonical_ws.starts_with(canonical_root)
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "linked workspace '{lw_name}' path '{raw_path_str}' escapes workspace root via symlink"
            ),
        ));
    }
    Ok(canonical_ws)
}

fn resolve_safe_relative_target(
    canonical_root: &Path,
    lw_name: &str,
    raw_path_str: &str,
    raw_path: &Path,
) -> std::result::Result<PathBuf, AcddError> {
    let mut cursor = canonical_root.to_path_buf();
    for comp in raw_path.components() {
        let name = match comp {
            std::path::Component::CurDir => continue,
            std::path::Component::Normal(n) => n,
            _ => {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("linked workspace '{lw_name}' path '{raw_path_str}' is invalid"),
                ));
            }
        };
        cursor.push(name);
        match fs::symlink_metadata(&cursor) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "linked workspace '{lw_name}' path '{raw_path_str}' traverses or targets a symlink"
                    ),
                ));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("linked workspace '{lw_name}' path '{raw_path_str}' does not exist"),
                ));
            }
            Err(err) => {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "linked workspace '{lw_name}' path '{raw_path_str}' could not be inspected: {err}"
                    ),
                ));
            }
        }
    }
    Ok(cursor)
}

fn resolve_external_target(
    canonical_root: &Path,
    lw_name: &str,
    raw_path_str: &str,
    raw_path: &Path,
) -> std::result::Result<PathBuf, AcddError> {
    let mut abs_target = if raw_path.is_absolute() {
        crate::fs::normalize_path(raw_path)
    } else {
        crate::fs::normalize_path(&canonical_root.join(raw_path))
    };
    if !abs_target.is_absolute() {
        if let Ok(cwd) = std::env::current_dir() {
            abs_target = crate::fs::normalize_path(&cwd.join(abs_target));
        }
    }
    crate::fs::confined_dirs::check_ancestors_no_symlinks_abs(&abs_target).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "linked workspace '{lw_name}' path '{raw_path_str}' traverses a symlink: {err}"
            ),
        )
    })?;
    Ok(abs_target)
}

fn verify_linked_workspace_dir(
    abs_target: &Path,
    is_absolute: bool,
    lw_name: &str,
    raw_path_str: &str,
) -> std::result::Result<(), AcddError> {
    let target_meta = if is_absolute {
        fs::metadata(abs_target)
    } else {
        fs::symlink_metadata(abs_target)
    };
    match target_meta {
        Ok(meta) if !is_absolute && meta.file_type().is_symlink() => Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("linked workspace '{lw_name}' path '{raw_path_str}' must not be a symlink"),
        )),
        Ok(meta) if !meta.is_dir() => Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("linked workspace '{lw_name}' path '{raw_path_str}' is not a directory"),
        )),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("linked workspace '{lw_name}' path '{raw_path_str}' does not exist"),
        )),
        Err(err) => Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "linked workspace '{lw_name}' path '{raw_path_str}' could not be inspected: {err}"
            ),
        )),
    }
}

/// Collect canonicalized, root-confined directories for a linked workspace's `roots` and `docs`.
pub(super) fn collect_confined_canonical_roots(
    canonical_ws: &Path,
    raw_roots: Vec<String>,
    docs: Vec<String>,
) -> Vec<PathBuf> {
    let mut ws_roots = Vec::new();
    let entries = raw_roots
        .into_iter()
        .map(|item| (item, false))
        .chain(docs.into_iter().map(|item| (item, true)));
    for (item, skip_globs) in entries {
        if skip_globs && (item.contains('*') || item.contains('?')) {
            continue;
        }
        if item == "." {
            ws_roots.push(canonical_ws.to_path_buf());
            continue;
        }
        let cand = canonical_ws.join(Path::new(&item));
        if cand.exists() {
            // allow-discard: skip linked root candidate that cannot be canonicalized
            if let Ok(c) = crate::fs::canonicalize_path(&cand) {
                if c.starts_with(canonical_ws) {
                    ws_roots.push(c);
                }
            }
        }
    }
    ws_roots.sort();
    ws_roots.dedup();
    ws_roots
}

pub(super) fn resolve_linked_workspaces(
    canonical_root: &Path,
    configs: Vec<LinkedWorkspaceConfig>,
) -> (Vec<LinkedWorkspace>, Vec<String>) {
    let mut linked_workspaces = Vec::new();
    let mut linked_workspace_errors = Vec::new();
    let mut seen_lw_names = BTreeSet::new();
    let needs_primary_anchor = configs.iter().any(|lw_cfg| {
        !lw_cfg.name.trim().is_empty()
            && lw_cfg.enabled.unwrap_or(true)
            && !lw_cfg.path.trim().is_empty()
            && Path::new(&lw_cfg.path).is_relative()
    });
    let anchor_root = if needs_primary_anchor {
        crate::git::primary_worktree_root(canonical_root)
            .filter(|primary| primary.join(".git").exists())
            .unwrap_or_else(|| canonical_root.to_path_buf())
    } else {
        canonical_root.to_path_buf()
    };

    for lw_cfg in configs {
        let trimmed_name = lw_cfg.name.trim();
        if trimmed_name.is_empty() {
            linked_workspace_errors.push("linked_workspaces entry has an empty name".to_owned());
            continue;
        }
        if !seen_lw_names.insert(trimmed_name.to_owned()) {
            linked_workspace_errors
                .push(format!("duplicate linked_workspaces name '{trimmed_name}'"));
            continue;
        }
        if !lw_cfg.enabled.unwrap_or(true) {
            continue;
        }

        let canonical_ws =
            match validate_linked_workspace_target(&anchor_root, trimmed_name, &lw_cfg.path) {
                Ok(p) => p,
                Err(err) => {
                    linked_workspace_errors.push(err.message);
                    continue;
                }
            };

        let raw_roots = lw_cfg.roots.unwrap_or_else(|| vec![".".into()]);
        let ws_roots = collect_confined_canonical_roots(
            &canonical_ws,
            raw_roots,
            lw_cfg.docs.unwrap_or_default(),
        );

        let mut ignored: BTreeSet<String> = DEFAULT_IGNORED_NAMES
            .iter()
            .copied()
            .map(str::to_owned)
            .collect();
        if let Some(user_ignores) = lw_cfg.ignore {
            ignored.extend(user_ignores);
        }

        linked_workspaces.push(LinkedWorkspace {
            name: trimmed_name.to_owned(),
            path: canonical_ws,
            roots: ws_roots,
            ignored_names: ignored,
            lint: lw_cfg.lint.unwrap_or(false),
        });
    }

    (linked_workspaces, linked_workspace_errors)
}
