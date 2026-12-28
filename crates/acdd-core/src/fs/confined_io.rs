use super::{path_primitives::path_error, workspace_paths::safe_relative};
use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

/// Typed source of the `io::Error` raised when a path component is a symlink.
#[derive(Debug)]
struct SymlinkTraversal;

impl std::fmt::Display for SymlinkTraversal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("path must not traverse a symlink")
    }
}

impl std::error::Error for SymlinkTraversal {}

/// Whether `err` refused a symlink (`checked_child` traversal or an `O_NOFOLLOW` `ELOOP` open).
pub fn is_symlink_error(err: &std::io::Error) -> bool {
    #[cfg(unix)]
    if err.raw_os_error() == Some(libc::ELOOP) {
        return true;
    }
    err.get_ref()
        .is_some_and(|source| source.is::<SymlinkTraversal>())
}

/// Resolve a relative path without traversing a symlink component.
pub fn checked_child(root: &Path, relative: &Path) -> std::io::Result<PathBuf> {
    if !safe_relative(relative) {
        return Err(path_error("path must be a relative plain path"));
    }
    let target = root.join(relative);
    let mut current = root.to_path_buf();
    for component in relative.components() {
        let name = match component {
            std::path::Component::CurDir => continue,
            std::path::Component::Normal(name) => name,
            _ => return Err(path_error("path must be relative")),
        };
        current.push(name);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    SymlinkTraversal,
                ));
            }
            Ok(_) => {}
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                // Remaining nonexistent components cannot contain symlinks; recorded deletions retain admission.
                return Ok(target);
            }
            Err(source) => return Err(source),
        }
    }
    if target.exists() {
        let canonical_root = super::path_identity::canonicalize_path(root)?;
        if !super::path_identity::canonicalize_path(&target)?.starts_with(&canonical_root) {
            return Err(path_error("path escapes workspace root"));
        }
    }
    Ok(target)
}

/// Opens `relative` confined within `root` without traversing any symlink component,
/// enforcing `O_NOFOLLOW` on Unix (`ADR-0002`).
pub fn open_confined(
    root: &Path,
    relative: &Path,
    options: &mut OpenOptions,
) -> std::io::Result<fs::File> {
    let target = checked_child(root, relative)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(target)
}

/// Opens `target` with `options` using `O_NOFOLLOW | extra_flags` on Unix and verifies the opened
/// descriptor refers to a regular file.
pub(crate) fn open_regular_nofollow(
    target: &Path,
    options: &mut OpenOptions,
    extra_flags: i32,
) -> std::io::Result<fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | extra_flags);
    }
    #[cfg(not(unix))]
    let _ = extra_flags;
    let file = options.open(target)?;
    if !file.metadata()?.is_file() {
        return Err(path_error(format!(
            "path must be a regular file: {}",
            target.display()
        )));
    }
    Ok(file)
}

/// Opens an existing regular file confined within `root` read-only, rejecting symlinks
/// (`O_NOFOLLOW`) and non-regular files such as FIFOs/sockets without blocking (`O_NONBLOCK`).
pub fn open_confined_regular_readonly(root: &Path, relative: &Path) -> std::io::Result<fs::File> {
    let target = checked_child(root, relative)?;
    let meta = fs::symlink_metadata(&target)?;
    if !meta.is_file() {
        return Err(path_error(format!(
            "path must be a regular file: {}",
            target.display()
        )));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    let extra = libc::O_NONBLOCK;
    #[cfg(not(unix))]
    let extra = 0;
    open_regular_nofollow(&target, &mut options, extra)
}

/// Reads an existing regular UTF-8 file confined within `root` without following symlinks or blocking on FIFOs.
pub fn read_confined_regular_utf8(root: &Path, relative: &Path) -> std::io::Result<String> {
    let file = open_confined_regular_readonly(root, relative)?;
    std::io::read_to_string(file)
}

/// Read a UTF-8 file confined within `root` without following symlinks (`O_NOFOLLOW`).
pub fn read_confined_utf8(root: &Path, relative: &Path) -> std::io::Result<String> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    let file = open_confined(root, relative, &mut opts)?;
    std::io::read_to_string(file)
}
