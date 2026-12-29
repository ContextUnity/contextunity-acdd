use super::{
    atomic::atomic_write_mode_confined,
    confined_dirs::ensure_confined_dir_all_abs,
    confined_io::{checked_child, open_confined_regular_readonly},
    path_identity::CanonicalPath,
    path_primitives::path_error,
};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

/// Typed root-bound handle binding confined filesystem operations to a canonical directory (`ADR-0002`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfinedDir(CanonicalPath);

impl ConfinedDir {
    /// Canonicalize `root` and verify that it refers to an existing directory.
    pub fn open(root: impl AsRef<Path>) -> io::Result<Self> {
        let canonical = CanonicalPath::new(root)?;
        if !canonical.is_dir() {
            return Err(path_error(format!(
                "confined root must be a directory: {}",
                canonical.display()
            )));
        }
        Ok(Self(canonical))
    }

    /// Open `relative` as a read-only regular file confined within this root without following
    /// symlinks (`O_NOFOLLOW`) or blocking on FIFOs (`O_NONBLOCK`).
    pub fn open_ro(&self, relative: impl AsRef<Path>) -> io::Result<fs::File> {
        open_confined_regular_readonly(self.0.as_path(), relative.as_ref())
    }

    /// Read `relative` as UTF-8 text confined within this root via [`Self::open_ro`].
    pub fn read_utf8(&self, relative: impl AsRef<Path>) -> io::Result<String> {
        io::read_to_string(self.open_ro(relative)?)
    }

    /// Read `relative` as raw bytes confined within this root via [`Self::open_ro`].
    pub fn read_bytes(&self, relative: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        let mut buf = Vec::new();
        self.open_ro(relative)?.read_to_end(&mut buf)?;
        Ok(buf)
    }

    /// Ensure `relative` directory exists within this root without traversing symlinks.
    pub fn ensure_dir(&self, relative: impl AsRef<Path>) -> io::Result<PathBuf> {
        let rel = relative.as_ref();
        let target = if rel == Path::new(".") || rel.as_os_str().is_empty() {
            self.0.as_path().to_path_buf()
        } else {
            checked_child(self.0.as_path(), rel)?
        };
        ensure_confined_dir_all_abs(&target)?;
        Ok(target)
    }

    /// Resolve a confined lock-file path inside this root without traversing symlinks.
    pub fn lock_file(&self, relative: impl AsRef<Path>) -> io::Result<PathBuf> {
        let target = checked_child(self.0.as_path(), relative.as_ref())?;
        if fs::symlink_metadata(&target).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(path_error(format!(
                "lock file must not be a symlink: {}",
                target.display()
            )));
        }
        Ok(target)
    }

    /// Atomically write `bytes` to `relative` inside this root with explicit Unix `mode`
    /// (e.g., `0o600` private, `0o644` standard, `0o755` executable) via the canonical
    /// `commit_atomic_temp` publisher.
    pub fn atomic_write(
        &self,
        relative: impl AsRef<Path>,
        bytes: &[u8],
        mode: u32,
    ) -> io::Result<PathBuf> {
        atomic_write_mode_confined(self.0.as_path(), relative.as_ref(), bytes, mode)
    }

    /// Recursively remove directory `relative` inside this root without traversing or removing
    /// a symlinked target. Refuses to remove the confined root itself.
    pub fn remove_dir_all(&self, relative: impl AsRef<Path>) -> io::Result<()> {
        let rel = relative.as_ref();
        if rel.as_os_str().is_empty() || rel == Path::new(".") {
            return Err(path_error("refusing to remove confined root directory"));
        }
        let target = checked_child(self.0.as_path(), rel)?;
        let meta = fs::symlink_metadata(&target)?;
        if meta.file_type().is_symlink() {
            return Err(path_error(format!(
                "directory to remove must not be a symlink: {}",
                target.display()
            )));
        }
        if !meta.is_dir() {
            return Err(path_error(format!(
                "expected directory at '{}'",
                target.display()
            )));
        }
        fs::remove_dir_all(&target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confined_dir_ensure_lock_and_atomic_write_matrix() {
        let tmp = crate::fs::temp::ScopedTempDir::create("confined-dir-test").expect("tempdir");
        let dir = ConfinedDir::open(tmp.path()).expect("open ConfinedDir");
        let sub = dir.ensure_dir("nested/sub").expect("ensure_dir");
        assert!(sub.is_dir());

        let written = dir
            .atomic_write("nested/secret.bin", b"ok", 0o600)
            .expect("atomic_write 0o600");
        assert_eq!(dir.read_bytes("nested/secret.bin").expect("read"), b"ok");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&written).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let exec_path = dir
                .atomic_write("nested/run.sh", b"#!/bin/sh\n", 0o755)
                .expect("atomic_write 0o755");
            let exec_mode = fs::metadata(&exec_path).expect("meta").permissions().mode() & 0o777;
            assert_eq!(exec_mode, 0o755);

            std::os::unix::fs::symlink(
                tmp.path().join("nested/secret.bin"),
                tmp.path().join("link"),
            )
            .expect("symlink");
            assert!(dir.lock_file("link").is_err());
            assert!(dir.atomic_write("link", b"x", 0o600).is_err());
            assert!(dir.remove_dir_all("link").is_err());
        }
        assert!(dir.lock_file("nested/backup.lock").is_ok());
        assert!(dir.lock_file("../escape.lock").is_err());

        dir.ensure_dir("rm_target/deep").expect("ensure rm_target");
        dir.atomic_write("rm_target/deep/file.txt", b"bye", 0o600)
            .expect("write inside rm_target");
        assert!(dir.remove_dir_all(".").is_err());
        assert!(dir.remove_dir_all("../escape").is_err());
        assert!(dir.remove_dir_all("rm_target/deep/file.txt").is_err());
        dir.remove_dir_all("rm_target").expect("remove_dir_all");
        assert!(!tmp.path().join("rm_target").exists());
    }

    #[test]
    fn ranked_lock_enforces_ascending_order_and_bounds_timeout() {
        use crate::platform::lock::{acquire_ranked, LockRank};
        use std::time::Duration;

        let tmp = crate::fs::temp::ScopedTempDir::create("ranked-lock-test").expect("tempdir");
        let repo_lock = tmp.path().join("repo.lock");
        let backup_lock = tmp.path().join("backup.lock");
        let g1 = acquire_ranked(
            LockRank::Repo,
            &repo_lock,
            Duration::from_millis(100),
            Duration::from_millis(5),
        )
        .expect("acquire Repo");
        let g2 = acquire_ranked(
            LockRank::Backup,
            &backup_lock,
            Duration::from_millis(100),
            Duration::from_millis(5),
        )
        .expect("acquire Backup above Repo");
        let inv = acquire_ranked(
            LockRank::Repo,
            &repo_lock,
            Duration::from_millis(50),
            Duration::from_millis(5),
        )
        .expect_err("rank inversion must fail");
        assert_eq!(inv.kind(), std::io::ErrorKind::Deadlock);
        let same_rank = acquire_ranked(
            LockRank::Backup,
            &backup_lock,
            Duration::from_millis(50),
            Duration::from_millis(5),
        )
        .expect_err("same-rank re-acquisition must fail");
        assert_eq!(same_rank.kind(), std::io::ErrorKind::Deadlock);

        let backup_copy = backup_lock.clone();
        let timeout_err = std::thread::spawn(move || {
            acquire_ranked(
                LockRank::Backup,
                &backup_copy,
                Duration::from_millis(30),
                Duration::from_millis(5),
            )
            .expect_err("contention must time out")
        })
        .join()
        .expect("thread join");
        assert_eq!(timeout_err.kind(), std::io::ErrorKind::TimedOut);

        drop(g2);
        drop(g1);
        assert!(acquire_ranked(
            LockRank::Repo,
            &repo_lock,
            Duration::from_millis(50),
            Duration::from_millis(5),
        )
        .is_ok());
    }
}
