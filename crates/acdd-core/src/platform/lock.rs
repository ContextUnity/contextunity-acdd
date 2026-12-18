//! Blocking and bounded-retry OS file locks with symlink confinement (`ADR-0002`).

use crate::fs::confined_dirs::ensure_confined_dir_all_abs;
use anyhow::{bail, Context, Result};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// An exclusive or shared OS file lock guard that explicitly unlocks on drop.
///
/// Explicit `unlock()` prevents inherited file descriptors across `fork()` from
/// holding the lock after the owning operation completes.
#[derive(Debug)]
pub struct FileLockGuard {
    file: File,
}

impl Drop for FileLockGuard {
    fn drop(&mut self) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "Drop cannot report errors; closing the descriptor releases the lock anyway"
        )]
        let _ = self.file.unlock();
    }
}

fn resolve_confined_lock_target(path: &Path) -> Result<(PathBuf, PathBuf)> {
    if path.as_os_str().is_empty() || path == Path::new(":memory:") {
        bail!("file lock requires a filesystem path");
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let parent = absolute
        .parent()
        .context("file lock path requires a parent directory")?
        .to_path_buf();
    Ok((absolute, parent))
}

fn open_confined_lock_file(path: &Path) -> Result<File> {
    let (absolute, parent) = resolve_confined_lock_target(path)?;
    ensure_confined_dir_all_abs(&parent)?;
    if fs::symlink_metadata(&absolute).is_ok_and(|meta| meta.file_type().is_symlink()) {
        bail!("file lock must not be a symlink: {}", absolute.display());
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(&absolute)?;
    if !file.metadata()?.is_file() {
        bail!("file lock must be a regular file: {}", absolute.display());
    }
    Ok(file)
}

fn acquire_bounded(
    lock_path: &Path,
    exclusive: bool,
    timeout: Duration,
    poll_interval: Duration,
) -> Result<FileLockGuard> {
    let file = open_confined_lock_file(lock_path)?;
    let started = Instant::now();
    loop {
        let attempt = if exclusive {
            file.try_lock()
        } else {
            file.try_lock_shared()
        };
        match attempt {
            Ok(()) => {
                return Ok(FileLockGuard { file });
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                let elapsed = started.elapsed();
                if elapsed >= timeout {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        format!(
                            "timed out acquiring {} lock on '{}' after {:?}",
                            if exclusive { "exclusive" } else { "shared" },
                            lock_path.display(),
                            timeout
                        ),
                    )
                    .into());
                }
                let remaining = timeout.saturating_sub(elapsed);
                if poll_interval.is_zero() {
                    std::thread::yield_now();
                } else {
                    std::thread::sleep(poll_interval.min(remaining));
                }
            }
            Err(std::fs::TryLockError::Error(err))
                if err.kind() == std::io::ErrorKind::Interrupted =>
            {
                continue;
            }
            Err(std::fs::TryLockError::Error(err)) => return Err(err.into()),
        }
    }
}

/// Acquires an exclusive lock on `lock_path`, retrying up to `timeout` every `poll_interval`.
pub fn acquire_exclusive_bounded(
    lock_path: &Path,
    timeout: Duration,
    poll_interval: Duration,
) -> Result<FileLockGuard> {
    acquire_bounded(lock_path, true, timeout, poll_interval)
}

/// Acquires a shared lock on `lock_path`, retrying up to `timeout` every `poll_interval`.
pub fn acquire_shared_bounded(
    lock_path: &Path,
    timeout: Duration,
    poll_interval: Duration,
) -> Result<FileLockGuard> {
    acquire_bounded(lock_path, false, timeout, poll_interval)
}

/// Acquires a blocking exclusive lock on `path` using `std::fs::File::lock`.
pub fn acquire_exclusive(path: &Path) -> Result<FileLockGuard> {
    let file = open_confined_lock_file(path)?;
    file.lock()?;
    Ok(FileLockGuard { file })
}

/// Attempts to acquire an exclusive lock on `path` without blocking.
pub fn try_acquire_exclusive(path: &Path) -> Result<Option<FileLockGuard>> {
    let file = open_confined_lock_file(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(FileLockGuard { file })),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(err)) => Err(err.into()),
    }
}

/// Attempts a non-creating, non-blocking read-only shared lock on an existing regular file at `path`.
pub fn try_acquire_existing_shared(path: &Path) -> Result<Option<FileLockGuard>> {
    let (absolute, parent) = resolve_confined_lock_target(path)?;
    crate::fs::confined_dirs::check_ancestors_no_symlinks_abs(&absolute)?;
    let name = absolute
        .file_name()
        .context("file lock path requires a file name")?;
    let file = crate::fs::confined_io::open_confined_regular_readonly(&parent, Path::new(name))?;
    match file.try_lock_shared() {
        Ok(()) => Ok(Some(FileLockGuard { file })),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(err)) => Err(err.into()),
    }
}
