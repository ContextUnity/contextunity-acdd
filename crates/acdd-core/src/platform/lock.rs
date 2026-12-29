//! Blocking and bounded-retry OS file locks with symlink confinement (`ADR-0002`).

use crate::fs::confined_dirs::ensure_confined_dir_all_abs;
use crate::fs::path_primitives::path_error;
use std::cell::RefCell;
use std::fs::{self, File, OpenOptions};
use std::io::Result;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Strict lock-acquisition ordering ranks preventing lock-inversion deadlocks.
///
/// Locks held simultaneously on the same thread MUST be acquired in strictly ascending rank order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum LockRank {
    /// Repository-level write serialization lock (`repo.lock`).
    Repo = 1,
    /// Linked-worktree overlay lock (`overlay.lock`).
    Overlay = 2,
    /// SQLite backup/restore lock (`backup.lock`).
    Backup = 3,
    /// Atomic state snapshot publication lock (`state-snapshot.lock`).
    StateSnapshot = 4,
    /// Hook installation lock (`hooks.lock`).
    HooksInstall = 5,
    /// Trace artifact lock (`traces.lock`).
    Traces = 6,
}

thread_local! {
    static HELD_LOCK_RANKS: RefCell<Vec<LockRank>> = const { RefCell::new(Vec::new()) };
}

/// An exclusive or shared OS file lock guard that explicitly unlocks on drop.
///
/// Explicit `unlock()` prevents inherited file descriptors across `fork()` from
/// holding the lock after the owning operation completes.
#[derive(Debug)]
pub struct FileLockGuard {
    file: File,
    rank: Option<LockRank>,
}

impl Drop for FileLockGuard {
    fn drop(&mut self) {
        if let Some(rank) = self.rank.take() {
            HELD_LOCK_RANKS.with(|ranks| {
                let mut stack = ranks.borrow_mut();
                if let Some(pos) = stack.iter().rposition(|r| *r == rank) {
                    stack.remove(pos);
                }
            });
        }
        #[expect(
            clippy::let_underscore_must_use,
            reason = "Drop cannot report errors; closing the descriptor releases the lock anyway"
        )]
        let _ = self.file.unlock();
    }
}

fn resolve_confined_lock_target(path: &Path) -> Result<(PathBuf, PathBuf)> {
    if path.as_os_str().is_empty() || path == Path::new(":memory:") {
        return Err(path_error("file lock requires a filesystem path"));
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let parent = absolute
        .parent()
        .ok_or_else(|| path_error("file lock path requires a parent directory"))?
        .to_path_buf();
    Ok((absolute, parent))
}

fn open_confined_lock_file(path: &Path) -> Result<File> {
    let (absolute, parent) = resolve_confined_lock_target(path)?;
    ensure_confined_dir_all_abs(&parent)?;
    if fs::symlink_metadata(&absolute).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(path_error(format!(
            "file lock must not be a symlink: {}",
            absolute.display()
        )));
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    crate::fs::confined_io::open_regular_nofollow(&absolute, &mut options, 0)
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
                return Ok(FileLockGuard { file, rank: None });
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
                    ));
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
            Err(std::fs::TryLockError::Error(err)) => return Err(err),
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

/// Acquires a ranked exclusive lock on `lock_path`, enforcing strictly ascending [`LockRank`]
/// ordering on the current thread and retrying up to `timeout` every `poll_interval`.
pub fn acquire_ranked(
    rank: LockRank,
    lock_path: &Path,
    timeout: Duration,
    poll_interval: Duration,
) -> Result<FileLockGuard> {
    HELD_LOCK_RANKS.with(|ranks| {
        let stack = ranks.borrow();
        if let Some(&held) = stack.last() {
            if rank <= held {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Deadlock,
                    format!(
                        "lock rank inversion: cannot acquire {rank:?} ({}) while holding {held:?} ({})",
                        rank as u8, held as u8
                    ),
                ));
            }
        }
        Ok(())
    })?;
    let mut guard = acquire_bounded(lock_path, true, timeout, poll_interval)?;
    guard.rank = Some(rank);
    HELD_LOCK_RANKS.with(|ranks| ranks.borrow_mut().push(rank));
    Ok(guard)
}

/// Acquires a blocking exclusive lock on `path` using `std::fs::File::lock`.
pub fn acquire_exclusive(path: &Path) -> Result<FileLockGuard> {
    let file = open_confined_lock_file(path)?;
    file.lock()?;
    Ok(FileLockGuard { file, rank: None })
}

/// Attempts a non-creating, non-blocking read-only shared lock on an existing regular file at `path`.
pub fn try_acquire_existing_shared(path: &Path) -> Result<Option<FileLockGuard>> {
    let (absolute, parent) = resolve_confined_lock_target(path)?;
    crate::fs::confined_dirs::check_ancestors_no_symlinks_abs(&absolute)?;
    let name = absolute
        .file_name()
        .ok_or_else(|| path_error("file lock path requires a file name"))?;
    let file = crate::fs::confined_io::open_confined_regular_readonly(&parent, Path::new(name))?;
    match file.try_lock_shared() {
        Ok(()) => Ok(Some(FileLockGuard { file, rank: None })),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(err)) => Err(err),
    }
}
