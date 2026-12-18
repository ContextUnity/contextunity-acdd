use super::{
    confined_dirs::{
        ensure_confined_dir_all_abs, reject_parent_dir_components, resolve_confined_abs,
    },
    confined_io::checked_child,
    path_identity::is_system_root_symlink,
    path_primitives::{normalize_path, path_error, same_file_identity},
};
use anyhow::{bail, Context, Result};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

static NONCE: AtomicU64 = AtomicU64::new(0);

/// Atomically stage and publish a new file confined within `root` without overwriting
/// any existing target (`AlreadyExists` if the target already exists).
pub fn write_new_confined(root: &Path, relative: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = checked_child(root, relative)?;
    let parent = target
        .parent()
        .ok_or_else(|| path_error("missing parent"))?;
    ensure_confined_dir_all_abs(parent).map_err(std::io::Error::other)?;
    let temporary = parent.join(format!(
        ".acdd-new-{}-{}",
        std::process::id(),
        NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    commit_atomic_temp(&target, &temporary, bytes, Some(false), true, false).map_err(|err| {
        err.downcast::<std::io::Error>()
            .unwrap_or_else(std::io::Error::other)
    })
}

fn ensure_target_not_symlink(absolute: &Path) -> Result<()> {
    match fs::symlink_metadata(absolute) {
        Ok(meta) if meta.file_type().is_symlink() => bail!("output must not be a symlink"),
        Ok(meta) if meta.is_dir() => bail!("output must not be a directory"),
        Ok(_) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                let mut probe = OpenOptions::new();
                probe.read(true).custom_flags(libc::O_NOFOLLOW);
                if let Err(err) = probe.open(absolute) {
                    if err.raw_os_error() == Some(libc::ELOOP) {
                        bail!("output must not be a symlink");
                    }
                }
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

/// Atomically writes `bytes` to `path` via a confined temporary sibling file and rename.
pub fn atomic_write(path: &Path, bytes: &[u8], executable: bool) -> Result<()> {
    reject_parent_dir_components(path)?;
    let absolute = if path.is_absolute() {
        normalize_path(path)
    } else {
        normalize_path(&std::env::current_dir()?.join(path))
    };
    let parent = absolute.parent().context("missing parent")?;
    ensure_confined_dir_all_abs(parent)?;
    ensure_target_not_symlink(&absolute)?;
    let temporary = parent.join(format!(
        ".acdd-write-{}-{}",
        std::process::id(),
        NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    commit_atomic_temp(&absolute, &temporary, bytes, Some(executable), true, true)
}

/// Atomically replace a file with the supplied contents.
pub fn atomic_replace(path: &Path, contents: &[u8]) -> Result<()> {
    let absolute = resolve_confined_abs(path)?;
    ensure_target_not_symlink(&absolute)?;
    let name = absolute
        .file_name()
        .context("milestone filename missing")?
        .to_string_lossy();
    let temporary = absolute.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    commit_atomic_temp(&absolute, &temporary, contents, None, true, true)
}

fn commit_atomic_temp(
    path: &Path,
    temporary: &Path,
    bytes: &[u8],
    executable: Option<bool>,
    sync_parent: bool,
    replace_existing: bool,
) -> Result<()> {
    let result = commit_atomic_temp_inner(
        path,
        temporary,
        bytes,
        executable,
        sync_parent,
        replace_existing,
    );
    if result.is_err() {
        #[expect(clippy::let_underscore_must_use, reason = "best-effort temp cleanup")]
        let _ = fs::remove_file(temporary);
    }
    result
}

fn commit_atomic_temp_inner(
    path: &Path,
    temporary: &Path,
    bytes: &[u8],
    executable: Option<bool>,
    sync_parent: bool,
    replace_existing: bool,
) -> Result<()> {
    #[cfg(unix)]
    let existing_permissions = read_existing_permissions(path, executable)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(if executable == Some(true) {
                0o755
            } else {
                0o600
            })
            .custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = options.open(temporary)?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    if let Some(permissions) = existing_permissions {
        file.set_permissions(permissions)?;
    }
    file.sync_all()?;
    ensure_target_not_symlink(path)?;
    let parent_file = sync_parent
        .then(|| open_parent_dir_for_sync(path))
        .transpose()?;
    publish_atomic_temp(path, temporary, parent_file, replace_existing)
}

#[cfg(unix)]
fn read_existing_permissions(
    path: &Path,
    executable: Option<bool>,
) -> Result<Option<fs::Permissions>> {
    if executable.is_some() {
        return Ok(None);
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => bail!("output must not be a symlink"),
        Ok(meta) => Ok(Some(meta.permissions())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn open_parent_dir_for_sync(path: &Path) -> Result<fs::File> {
    let parent = path.parent().context("missing parent")?;
    let mut parent_opts = OpenOptions::new();
    parent_opts.read(true);
    #[cfg(unix)]
    if !is_system_root_symlink(parent) {
        use std::os::unix::fs::OpenOptionsExt;
        parent_opts.custom_flags(libc::O_NOFOLLOW);
    }
    Ok(parent_opts.open(parent)?)
}

fn publish_atomic_temp(
    path: &Path,
    temporary: &Path,
    parent_file: Option<fs::File>,
    replace_existing: bool,
) -> Result<()> {
    if replace_existing {
        fs::rename(temporary, path)?;
        if let Some(pf) = parent_file {
            pf.sync_all()?;
        }
        return Ok(());
    }
    fs::hard_link(temporary, path)?;
    if let Some(pf) = parent_file {
        if let Err(err) = pf.sync_all() {
            if same_file_identity(path, temporary, false) {
                #[expect(clippy::let_underscore_must_use, reason = "rollback; error returned")]
                let _ = fs::remove_file(path);
            }
            return Err(err.into());
        }
    }
    #[expect(clippy::let_underscore_must_use, reason = "linked; temp is redundant")]
    let _ = fs::remove_file(temporary);
    Ok(())
}
