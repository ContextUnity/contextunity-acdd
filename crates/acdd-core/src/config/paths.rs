//! Workspace path resolution, DB path resolution, and root scope checks.

use super::constants::{
    ACDD_CONFIG_FILE, DEFAULT_CODE_DB, DEFAULT_STATE_DB, WORKSPACE_MANIFEST_NAMES,
};
use super::env::AcddEnv;
use super::schema::Adapter;
use crate::errors::{AcddError, ErrorCode};
use crate::fs::confined_io::checked_child;
use std::fs;
use std::path::{Path, PathBuf};

fn invalid_input(message: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message.into())
}

/// Resolves the configured `state_db` path against the primary workspace root.
pub fn resolve_state_db_path(root: &Path, adapter: &Adapter) -> PathBuf {
    adapter.resolve_state_db_path(root)
}

/// Formats a `state_db` filesystem path as a `sqlite://` state store URI.
fn format_sqlite_store_uri(state_db: &str) -> String {
    format!("sqlite://{state_db}")
}

fn validate_state_store_uri(raw: &str, source: &str) -> Result<String, AcddError> {
    let trimmed = raw.trim();
    let valid = trimmed
        .split_once("://")
        .is_some_and(|(scheme, target)| !scheme.trim().is_empty() && !target.trim().is_empty());
    if !valid {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{source} must be a non-empty URI with scheme (e.g. sqlite://.acdd/state.sqlite)"
            ),
        ));
    }
    Ok(trimmed.to_owned())
}

/// Resolves `(state_store, state_db)` with precedence:
/// `env_url` (`ACDD_STATE_STORE_URL`) > `raw_state_store` > `sqlite://<raw_state_db>` > defaults.
pub fn resolve_state_store_and_db(
    raw_state_store: Option<&str>,
    raw_state_db: Option<&str>,
    env_url: Option<&str>,
) -> Result<(String, String), AcddError> {
    let validated_db = match raw_state_db {
        Some(db) if db.trim().is_empty() => {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "state_db must not be empty",
            ));
        }
        Some(db) => Some(db.to_owned()),
        None => None,
    };
    let file_store = raw_state_store
        .map(|s| validate_state_store_uri(s, "state_store"))
        .transpose()?;
    let env_store = env_url
        .filter(|s| !s.trim().is_empty())
        .map(|s| validate_state_store_uri(s, super::constants::STATE_STORE_URL_ENV))
        .transpose()?;
    let state_store = env_store.or(file_store).unwrap_or_else(|| {
        format_sqlite_store_uri(validated_db.as_deref().unwrap_or(DEFAULT_STATE_DB))
    });
    let state_db = state_store
        .strip_prefix("sqlite://")
        .filter(|rest| !rest.trim().is_empty())
        .map(str::to_owned)
        .or(validated_db)
        .unwrap_or_else(|| DEFAULT_STATE_DB.to_owned());
    Ok((state_store, state_db))
}

/// Resolves an optional explicit DB path override against `root`, ignoring empty/whitespace values.
pub fn resolve_custom_db_path(root: &Path, custom_db: Option<&Path>) -> Option<PathBuf> {
    match custom_db {
        Some(p)
            if !p.as_os_str().is_empty() && !p.to_str().is_some_and(|s| s.trim().is_empty()) =>
        {
            Some(if p.is_absolute() {
                p.to_path_buf()
            } else {
                root.join(p)
            })
        }
        _ => None,
    }
}

/// Resolves the effective `state.sqlite` path from `primary`, optional explicit override, and [`Adapter`].
pub fn resolve_effective_state_db_path(
    primary: &Path,
    custom_db: Option<&Path>,
    adapter: &Adapter,
) -> PathBuf {
    resolve_custom_db_path(primary, custom_db)
        .unwrap_or_else(|| adapter.resolve_state_db_path(primary))
}

/// Resolves the code-map database path against `root`, defaulting to `.acdd/code-map.sqlite`.
pub fn resolve_code_db_path(root: &Path, custom_db: Option<&Path>) -> PathBuf {
    resolve_custom_db_path(root, custom_db).unwrap_or_else(|| root.join(DEFAULT_CODE_DB))
}

/// Resolves a workspace-relative file path against workspace root and linked workspaces.
pub fn resolve_file_path(
    root: &Path,
    adapter: &Adapter,
    file_path: &str,
) -> std::io::Result<PathBuf> {
    if let Some((prefix, rest)) = file_path.strip_prefix('[').and_then(|s| s.split_once("]/")) {
        if let Some(lw) = adapter.linked_workspaces.iter().find(|w| w.name == prefix) {
            let cleaned = rest.strip_prefix("./").unwrap_or(rest);
            return checked_child(&lw.path, Path::new(cleaned));
        }
    }
    let p = Path::new(file_path);
    if p.is_absolute() {
        return resolve_absolute_file_path(root, adapter, p);
    }
    let cleaned = file_path.strip_prefix("./").unwrap_or(file_path);
    checked_child(root, Path::new(cleaned))
}

fn resolve_absolute_file_path(
    root: &Path,
    adapter: &Adapter,
    p: &Path,
) -> std::io::Result<PathBuf> {
    if p.components()
        .any(|comp| matches!(comp, std::path::Component::ParentDir))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "path must be a relative plain path without parent traversal",
        ));
    }
    // Reject any absolute path that traverses a symlink before considering fallback.
    let mut cur = PathBuf::new();
    for comp in p.components() {
        cur.push(comp);
        if std::fs::symlink_metadata(&cur).is_ok_and(|m| {
            m.file_type().is_symlink() && !crate::fs::path_identity::is_system_root_symlink(&cur)
        }) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path must not traverse a symlink",
            ));
        }
    }
    for base in
        std::iter::once(root).chain(adapter.linked_workspaces.iter().map(|w| w.path.as_path()))
    {
        if let Ok(rel) = p.strip_prefix(base) {
            return checked_child(base, rel);
        }
        if let (Ok(can_p), Ok(can_base)) = (
            crate::fs::canonicalize_path(p),
            crate::fs::canonicalize_path(base),
        ) {
            if let Ok(rel) = can_p.strip_prefix(&can_base) {
                return checked_child(&can_base, rel);
            }
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "path must be a relative plain path",
    ))
}

fn check_system_or_home_dir(root: &Path) -> std::io::Result<()> {
    let Some(parent) = root.parent() else {
        return Ok(());
    };
    let name = root.file_name().unwrap_or_default().to_string_lossy();
    let is_top_system_dir = parent == Path::new("/")
        && matches!(
            name.as_ref(),
            "home" | "Users" | "var" | "tmp" | "usr" | "etc" | "opt"
        );
    let is_macos_private_system_dir =
        parent == Path::new("/private") && matches!(name.as_ref(), "var" | "tmp" | "etc");
    if is_top_system_dir || is_macos_private_system_dir {
        return Err(invalid_input(format!(
            "refusing to index system directory '{root:?}'; specify a repository directory or set limits.allow_broad_root: true"
        )));
    }
    if parent == Path::new("/home") || parent == Path::new("/Users") {
        return Err(invalid_input(format!(
            "refusing to index user home directory '{root:?}'; specify a repository directory or set limits.allow_broad_root: true"
        )));
    }
    Ok(())
}

fn count_git_subdirs_in(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|ft| ft.is_dir()))
        .filter(|entry| entry.path().join(".git").exists())
        .count()
}

fn has_multiple_git_subdirs(root: &Path) -> Option<usize> {
    let entries = fs::read_dir(root).ok()?;
    let mut git_subdirs = 0;
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            continue;
        }
        let path = entry.path();
        if path.join(".git").exists() {
            git_subdirs += 1;
        } else {
            git_subdirs += count_git_subdirs_in(&path);
        }
        if git_subdirs >= 2 {
            return Some(git_subdirs);
        }
    }
    None
}

/// Checks root scope against filesystem roots, system directories, user home directories, and multi-repository containers.
pub fn check_root_scope(root: &Path, allow_broad: bool) -> std::io::Result<()> {
    check_root_scope_with_env(root, allow_broad, &AcddEnv::from_process())
}

pub(crate) fn check_root_scope_with_env(
    root: &Path,
    allow_broad: bool,
    env: &AcddEnv,
) -> std::io::Result<()> {
    if allow_broad || env.allow_broad_root {
        return Ok(());
    }

    if root == Path::new("/") {
        return Err(invalid_input(
            "refusing to index filesystem root '/'; specify a repository directory or set limits.allow_broad_root: true",
        ));
    }

    check_system_or_home_dir(root)?;

    let is_git_repo = root.join(".git").exists();
    let has_manifest = root.join(ACDD_CONFIG_FILE).exists()
        || WORKSPACE_MANIFEST_NAMES
            .iter()
            .any(|name| root.join(name).exists());

    if !is_git_repo && !has_manifest {
        if let Some(git_subdirs) = has_multiple_git_subdirs(root) {
            return Err(invalid_input(format!(
                "workspace root '{root:?}' appears to be a multi-repository container ({git_subdirs}+ repos detected); specify a single repository or set limits.allow_broad_root: true"
            )));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_constants_and_db_path_resolution_matrix() {
        assert_eq!(
            super::super::constants::ACDD_CONFIG_FILE,
            super::super::ACDD_CONFIG_FILE
        );
        assert_eq!(super::super::constants::ACDD_DIR, ".acdd");
        assert_eq!(super::super::constants::WORKTREES_DIR, ".worktrees");
        assert_eq!(
            super::super::constants::DEFAULT_STATE_DB,
            ".acdd/state.sqlite"
        );
        assert_eq!(
            super::super::constants::DEFAULT_CODE_DB,
            ".acdd/code-map.sqlite"
        );
        assert_eq!(
            super::super::constants::SNAPSHOT_REF_PREFIX,
            "refs/acdd/snapshots/"
        );
        assert_eq!(super::super::constants::CLAIM_TRAILER_KEY, "Acdd-Claim");

        let root = Path::new("/repo");
        let adapter = Adapter::default();
        assert_eq!(
            resolve_effective_state_db_path(root, None, &adapter),
            root.join(".acdd/state.sqlite")
        );
        assert_eq!(
            resolve_effective_state_db_path(root, Some(Path::new("   ")), &adapter),
            root.join(".acdd/state.sqlite")
        );
        assert_eq!(
            resolve_effective_state_db_path(root, Some(Path::new("alt/state.sqlite")), &adapter),
            root.join("alt/state.sqlite")
        );
    }
}
