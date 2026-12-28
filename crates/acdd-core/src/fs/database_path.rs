use super::{
    confined_dirs::resolve_confined_abs, path_identity::resolve_path_with_existing_prefix,
    path_primitives::path_error,
};
use std::{
    fs,
    io::Result,
    path::{Path, PathBuf},
};

/// Validates that `path` and its existing ancestor directories do not traverse a
/// non-system-root symlink, returning `path` with its parent canonicalized so
/// `SQLITE_OPEN_NOFOLLOW` can enforce `O_NOFOLLOW` on the final file even under
/// macOS `/var` -> `/private/var` or `/tmp` -> `/private/tmp` paths.
pub fn confined_database_open_path(path: &Path) -> Result<PathBuf> {
    confined_sqlite_open_path(path, false)
}

/// Variant of `confined_database_open_path` for opening or creating a SQLite database
/// (`SQLITE_OPEN_CREATE | SQLITE_OPEN_NOFOLLOW`) when the target file may not exist yet.
pub fn confined_database_create_path(path: &Path) -> Result<PathBuf> {
    confined_sqlite_open_path(path, true)
}

/// Prepares a symlink-confined path for `SQLITE_OPEN_NOFOLLOW`, rejecting symlink
/// targets and symlinked ancestor directories (`ADR-0002`).
fn confined_sqlite_open_path(path: &Path, allow_missing: bool) -> Result<PathBuf> {
    let absolute = resolve_confined_abs(path)?;
    match fs::symlink_metadata(&absolute) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(path_error("database must not be a symlink"));
        }
        Ok(_) => {}
        Err(err) if allow_missing && err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let parent = absolute
        .parent()
        .ok_or_else(|| path_error("database path needs a parent"))?;
    let file_name = absolute
        .file_name()
        .ok_or_else(|| path_error("database path needs a file name"))?;
    let resolved_parent = if parent.exists() {
        super::path_identity::canonicalize_path(parent)?
    } else {
        resolve_path_with_existing_prefix(parent)
    };
    Ok(resolved_parent.join(file_name))
}
