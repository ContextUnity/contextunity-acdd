use super::{
    confined_dirs::{ensure_confined_dir_all_abs, reject_parent_dir_components},
    confined_io::checked_child,
    path_identity::is_system_root_symlink,
    path_primitives::{normalize_path, path_error, same_file_identity},
};
use std::{
    fs::{self, OpenOptions},
    io::{Result, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

static NONCE: AtomicU64 = AtomicU64::new(0);

/// Persistence durability policy for atomic file writes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WriteDurability {
    /// Flush file data (`sync_all`) before rename and sync parent directory after rename.
    #[default]
    Durable,
    /// Preserve `O_NOFOLLOW` confinement and atomic rename without `file.sync_all` or parent
    /// directory `sync_all`. Strictly for regenerable advisory sidecars.
    AtomicRename,
}

impl WriteDurability {
    /// Atomically writes `bytes` to `path` via a confined temporary sibling file and rename using
    /// this durability policy.
    pub fn atomic_write(self, path: &Path, bytes: &[u8], executable: bool) -> Result<()> {
        atomic_write_with_durability(path, bytes, executable, self)
    }
}

/// Durably flushes `source`, renames it onto `target` with `O_NOFOLLOW` confinement, and syncs
/// the destination parent directory.
pub fn durable_rename(source: &Path, target: &Path) -> Result<()> {
    ensure_target_not_symlink(target)?;
    let parent_file = open_parent_dir_for_sync(target)?;
    let mut source_opts = OpenOptions::new();
    source_opts.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        source_opts.custom_flags(libc::O_NOFOLLOW);
    }
    source_opts.open(source)?.sync_all()?;
    #[cfg(test)]
    record_file_sync();
    fs::rename(source, target)?;
    parent_file.sync_all()?;
    #[cfg(test)]
    record_dir_sync();
    Ok(())
}

/// Atomically stage and publish a new file confined within `root` without overwriting
/// any existing target (`AlreadyExists` if the target already exists).
pub fn write_new_confined(root: &Path, relative: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = checked_child(root, relative)?;
    let parent = target
        .parent()
        .ok_or_else(|| path_error("missing parent"))?;
    ensure_confined_dir_all_abs(parent)?;
    let temporary = parent.join(format!(
        ".acdd-new-{}-{}",
        std::process::id(),
        NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    commit_atomic_temp(
        &target,
        &temporary,
        bytes,
        Some(0o600),
        false,
        WriteDurability::Durable,
        &|| Ok(true),
    )
    .map(drop)
}

fn ensure_target_not_symlink(absolute: &Path) -> Result<()> {
    match fs::symlink_metadata(absolute) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(path_error("output must not be a symlink"))
        }
        Ok(meta) if meta.is_dir() => Err(path_error("output must not be a directory")),
        Ok(_) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                let mut probe = OpenOptions::new();
                probe.read(true).custom_flags(libc::O_NOFOLLOW);
                if let Err(err) = probe.open(absolute) {
                    if err.raw_os_error() == Some(libc::ELOOP) {
                        return Err(path_error("output must not be a symlink"));
                    }
                }
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// Atomically writes `bytes` to `relative` inside `root` with an explicit Unix `mode`
/// and [`WriteDurability`] using the canonical [`commit_atomic_temp`] publisher.
pub(super) fn atomic_write_mode_confined(
    root: &Path,
    relative: &Path,
    bytes: &[u8],
    mode: u32,
    durability: WriteDurability,
) -> Result<std::path::PathBuf> {
    let target = checked_child(root, relative)?;
    let parent = target
        .parent()
        .ok_or_else(|| path_error("confined write target requires a parent directory"))?;
    ensure_confined_dir_all_abs(parent)?;
    ensure_target_not_symlink(&target)?;
    let temporary = parent.join(format!(
        ".acdd-write-{}-{}",
        std::process::id(),
        NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    commit_atomic_temp(
        &target,
        &temporary,
        bytes,
        Some(mode),
        true,
        durability,
        &|| Ok(true),
    )?;
    Ok(target)
}

/// Atomically writes `bytes` to `path` via a confined temporary sibling file and durable rename.
pub fn atomic_write(path: &Path, bytes: &[u8], executable: bool) -> Result<()> {
    WriteDurability::Durable.atomic_write(path, bytes, executable)
}

/// Atomically writes `bytes` to `path` via a confined temporary sibling file and rename with
/// explicit [`WriteDurability`].
pub(crate) fn atomic_write_with_durability(
    path: &Path,
    bytes: &[u8],
    executable: bool,
    durability: WriteDurability,
) -> Result<()> {
    let (absolute, temporary) = staging_paths(path)?;
    let mode = if executable { 0o755 } else { 0o600 };
    commit_atomic_temp(
        &absolute,
        &temporary,
        bytes,
        Some(mode),
        true,
        durability,
        &|| Ok(true),
    )
    .map(drop)
}

/// [`atomic_write`] keeping existing permissions that fully stages `bytes`, then publishes only while
/// `current()` holds at the publish boundary (`Ok(false)`: nothing published). `create` never replaces a
/// file that appeared meanwhile (`AlreadyExists`). Writers that skip the guard can still race the rename.
pub fn atomic_write_if(
    path: &Path,
    bytes: &[u8],
    create: bool,
    current: &dyn Fn() -> Result<bool>,
) -> Result<bool> {
    let (absolute, temporary) = staging_paths(path)?;
    commit_atomic_temp(
        &absolute,
        &temporary,
        bytes,
        None,
        !create,
        WriteDurability::Durable,
        current,
    )
}

fn staging_paths(path: &Path) -> Result<(std::path::PathBuf, std::path::PathBuf)> {
    reject_parent_dir_components(path)?;
    let absolute = if path.is_absolute() {
        normalize_path(path)
    } else {
        normalize_path(&std::env::current_dir()?.join(path))
    };
    let parent = absolute
        .parent()
        .ok_or_else(|| path_error("missing parent"))?;
    ensure_confined_dir_all_abs(parent)?;
    ensure_target_not_symlink(&absolute)?;
    let temporary = parent.join(format!(
        ".acdd-write-{}-{}",
        std::process::id(),
        NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    Ok((absolute, temporary))
}

fn commit_atomic_temp(
    path: &Path,
    temporary: &Path,
    bytes: &[u8],
    mode: Option<u32>,
    replace_existing: bool,
    durability: WriteDurability,
    current: &dyn Fn() -> Result<bool>,
) -> Result<bool> {
    let result = commit_atomic_temp_inner(
        path,
        temporary,
        bytes,
        mode,
        replace_existing,
        durability,
        current,
    );
    if !matches!(result, Ok(true)) {
        #[expect(clippy::let_underscore_must_use, reason = "best-effort temp cleanup")]
        let _ = fs::remove_file(temporary);
    }
    result
}

fn commit_atomic_temp_inner(
    path: &Path,
    temporary: &Path,
    bytes: &[u8],
    mode: Option<u32>,
    replace_existing: bool,
    durability: WriteDurability,
    current: &dyn Fn() -> Result<bool>,
) -> Result<bool> {
    #[cfg(unix)]
    let existing_permissions = read_existing_permissions(path, mode)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(mode.unwrap_or(0o600))
            .custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = options.open(temporary)?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    if let Some(permissions) = existing_permissions {
        file.set_permissions(permissions)?;
    }
    let sync_durable = match durability {
        WriteDurability::Durable => true,
        WriteDurability::AtomicRename => false,
    };
    if sync_durable {
        file.sync_all()?;
        #[cfg(test)]
        record_file_sync();
    }
    ensure_target_not_symlink(path)?;
    let parent_file = open_parent_dir_for_sync(path)?;
    if !current()? {
        return Ok(false);
    }
    publish_atomic_temp(path, temporary, parent_file, replace_existing, sync_durable)?;
    Ok(true)
}

#[cfg(unix)]
fn read_existing_permissions(path: &Path, mode: Option<u32>) -> Result<Option<fs::Permissions>> {
    if mode.is_some() {
        return Ok(None);
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(path_error("output must not be a symlink"))
        }
        Ok(meta) => Ok(Some(meta.permissions())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn open_parent_dir_for_sync(path: &Path) -> Result<fs::File> {
    let parent = path.parent().ok_or_else(|| path_error("missing parent"))?;
    let mut parent_opts = OpenOptions::new();
    parent_opts.read(true);
    #[cfg(unix)]
    if !is_system_root_symlink(parent) {
        use std::os::unix::fs::OpenOptionsExt;
        parent_opts.custom_flags(libc::O_NOFOLLOW);
    }
    parent_opts.open(parent)
}

fn publish_atomic_temp(
    path: &Path,
    temporary: &Path,
    parent_file: fs::File,
    replace_existing: bool,
    sync_durable: bool,
) -> Result<()> {
    if replace_existing {
        fs::rename(temporary, path)?;
        if sync_durable {
            parent_file.sync_all()?;
            #[cfg(test)]
            record_dir_sync();
        }
        return Ok(());
    }
    fs::hard_link(temporary, path)?;
    if sync_durable {
        if let Err(err) = parent_file.sync_all() {
            if same_file_identity(path, temporary, false) {
                #[expect(clippy::let_underscore_must_use, reason = "rollback; error returned")]
                let _ = fs::remove_file(path);
            }
            return Err(err);
        }
        #[cfg(test)]
        record_dir_sync();
    }
    #[expect(clippy::let_underscore_must_use, reason = "linked; temp is redundant")]
    let _ = fs::remove_file(temporary);
    Ok(())
}

#[cfg(test)]
thread_local! {
    static TEST_SYNC_COUNTS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

#[cfg(test)]
fn record_file_sync() {
    TEST_SYNC_COUNTS.with(|c| {
        let (f, d) = c.get();
        c.set((f + 1, d));
    });
}

#[cfg(test)]
fn record_dir_sync() {
    TEST_SYNC_COUNTS.with(|c| {
        let (f, d) = c.get();
        c.set((f, d + 1));
    });
}

#[cfg(test)]
pub(super) fn test_sync_counts() -> (usize, usize) {
    TEST_SYNC_COUNTS.with(std::cell::Cell::get)
}
