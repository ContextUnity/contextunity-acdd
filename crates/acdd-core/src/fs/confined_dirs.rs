use super::{
    path_identity::{canonicalize_macos_var, is_system_root_symlink},
    path_primitives::{normalize_path, path_error},
};
use anyhow::Result;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn reject_parent_dir_components(path: &Path) -> std::io::Result<()> {
    if path
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(path_error(format!(
            "path must not contain parent traversal: {}",
            path.display()
        )));
    }
    Ok(())
}

pub(super) fn resolve_confined_abs(path: &Path) -> Result<PathBuf> {
    reject_parent_dir_components(path)?;
    let absolute = if path.is_absolute() {
        normalize_path(path)
    } else {
        normalize_path(&std::env::current_dir()?.join(path))
    };
    check_ancestors_no_symlinks_abs(&absolute)?;
    Ok(absolute)
}

fn resolve_confined_path(root: &Path, target: &Path) -> std::io::Result<PathBuf> {
    if target.as_os_str().is_empty() {
        return Err(path_error("path must not be empty"));
    }
    reject_parent_dir_components(target)?;
    let abs_root = if root.is_absolute() {
        normalize_path(root)
    } else {
        normalize_path(&std::env::current_dir()?.join(root))
    };
    if target.is_relative() {
        return Ok(normalize_path(&abs_root.join(target)));
    }
    let norm_target = normalize_path(target);
    if norm_target.starts_with(&abs_root)
        || canonicalize_macos_var(&norm_target).starts_with(canonicalize_macos_var(&abs_root))
    {
        Ok(norm_target)
    } else {
        Err(path_error(format!(
            "path '{}' escapes confined root '{}'",
            target.display(),
            root.display()
        )))
    }
}

pub(crate) fn check_ancestors_no_symlinks_abs(abs_target: &Path) -> std::io::Result<()> {
    reject_parent_dir_components(abs_target)?;
    let normalized = normalize_path(abs_target);
    let parent = normalized
        .parent()
        .ok_or_else(|| path_error("path requires a parent directory"))?;
    let mut ancestor = PathBuf::new();
    for part in parent.components() {
        ancestor.push(part);
        match fs::symlink_metadata(&ancestor) {
            Ok(meta) if meta.file_type().is_symlink() && !is_system_root_symlink(&ancestor) => {
                return Err(path_error(format!(
                    "path parent must not traverse a symlink: {}",
                    ancestor.display()
                )));
            }
            Ok(meta) if !meta.is_dir() && !is_system_root_symlink(&ancestor) => {
                return Err(path_error(format!(
                    "expected directory at '{}'",
                    ancestor.display()
                )));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn verify_confined_dir_meta(
    current: &Path,
    meta: &fs::Metadata,
    allow_system_root: bool,
) -> std::io::Result<()> {
    if meta.file_type().is_symlink() && !is_system_root_symlink(current) {
        return Err(path_error(format!(
            "directory must not traverse a symlink: {}",
            current.display()
        )));
    }
    if !meta.is_dir() && !(allow_system_root && is_system_root_symlink(current)) {
        return Err(path_error(format!(
            "expected directory at '{}'",
            current.display()
        )));
    }
    Ok(())
}

pub(crate) fn ensure_confined_dir_all_abs(abs_dir: &Path) -> std::io::Result<()> {
    reject_parent_dir_components(abs_dir)?;
    let normalized = normalize_path(abs_dir);
    let mut current = PathBuf::new();
    for component in normalized.components() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(meta) => verify_confined_dir_meta(&current, &meta, true)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                match fs::create_dir(&current) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        let meta = fs::symlink_metadata(&current)?;
                        verify_confined_dir_meta(&current, &meta, false)?;
                    }
                    Err(e) => return Err(e),
                }
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// Verifies that `target` is confined within `root` and that none of its existing ancestor
/// directories traverse a non-system-root symlink (`ADR-0002`).
pub fn check_ancestors_no_symlinks(root: &Path, target: &Path) -> std::io::Result<()> {
    let abs_target = resolve_confined_path(root, target)?;
    check_ancestors_no_symlinks_abs(&abs_target)
}

/// Verifies that `root` and its `<root>/.git` entry do not traverse or resolve through a
/// non-system-root symlink, while still permitting a regular-file `.git` pointer in linked
/// worktrees or an absent `.git` entry (`ADR-0002`).
pub fn check_git_entry_no_symlinks(root: &Path) -> std::io::Result<()> {
    let abs_git = resolve_confined_path(root, Path::new(".git"))?;
    check_ancestors_no_symlinks_abs(&abs_git)?;
    match fs::symlink_metadata(&abs_git) {
        Ok(meta) if meta.file_type().is_symlink() => Err(path_error(format!(
            "git entry must not be a symlink: {}",
            abs_git.display()
        ))),
        Ok(meta) if meta.is_dir() || meta.is_file() => Ok(()),
        Ok(_) => Err(path_error(format!(
            "unexpected git entry at '{}'",
            abs_git.display()
        ))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// Creates `dir` (and missing parent directories) confined within `root`, rejecting any
/// non-system-root symlink or non-directory ancestor (`ADR-0002`).
pub fn ensure_confined_dir_all(root: &Path, dir: &Path) -> std::io::Result<PathBuf> {
    let abs_dir = resolve_confined_path(root, dir)?;
    ensure_confined_dir_all_abs(&abs_dir)?;
    Ok(abs_dir)
}
