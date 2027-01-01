use super::{
    atomic::{atomic_write_mode_confined, atomic_write_with_durability, WriteDurability},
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
    /// `commit_atomic_temp` publisher using [`WriteDurability::Durable`].
    pub fn atomic_write(
        &self,
        relative: impl AsRef<Path>,
        bytes: &[u8],
        mode: u32,
    ) -> io::Result<PathBuf> {
        self.atomic_write_with_durability(relative, bytes, mode, WriteDurability::Durable)
    }

    /// Atomically write `bytes` to `relative` inside this root with explicit Unix `mode` and
    /// [`WriteDurability`].
    pub fn atomic_write_with_durability(
        &self,
        relative: impl AsRef<Path>,
        bytes: &[u8],
        mode: u32,
        durability: WriteDurability,
    ) -> io::Result<PathBuf> {
        let target = checked_child(self.0.as_path(), relative.as_ref())?;
        if mode == 0o600 || mode == 0o755 {
            atomic_write_with_durability(&target, bytes, mode == 0o755, durability)?;
            return Ok(target);
        }
        atomic_write_mode_confined(self.0.as_path(), relative.as_ref(), bytes, mode, durability)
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

        assert_eq!(WriteDurability::default(), WriteDurability::Durable);
        for (rel, durability, expected_syncs) in [
            ("nested/durable.bin", WriteDurability::Durable, (1, 1)),
            ("nested/sidecar.bin", WriteDurability::AtomicRename, (0, 0)),
        ] {
            let before = crate::fs::atomic::test_sync_counts();
            let p = dir
                .atomic_write_with_durability(rel, b"payload", 0o600, durability)
                .expect("atomic_write_with_durability");
            let after = crate::fs::atomic::test_sync_counts();
            assert_eq!(
                (after.0 - before.0, after.1 - before.1),
                expected_syncs,
                "durability={durability:?}"
            );
            assert_eq!(dir.read_bytes(rel).expect("read"), b"payload");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&p).expect("meta").permissions().mode() & 0o777;
                assert_eq!(mode, 0o600);
            }
        }
        let direct = tmp.path().join("nested/direct-sidecar.bin");
        let before = crate::fs::atomic::test_sync_counts();
        WriteDurability::AtomicRename
            .atomic_write(&direct, b"direct", false)
            .expect("direct AtomicRename");
        let after = crate::fs::atomic::test_sync_counts();
        assert_eq!((after.0 - before.0, after.1 - before.1), (0, 0));
        assert_eq!(fs::read(&direct).expect("read direct"), b"direct");
        let staged = tmp.path().join("nested/staged-gen.sqlite");
        let published = tmp.path().join("nested/published-gen.sqlite");
        fs::write(&staged, b"authoritative-generation").expect("stage");
        let before = crate::fs::atomic::test_sync_counts();
        crate::fs::atomic::durable_rename(&staged, &published).expect("durable_rename");
        let after = crate::fs::atomic::test_sync_counts();
        assert_eq!((after.0 - before.0, after.1 - before.1), (1, 1));
        assert_eq!(
            fs::read(&published).expect("read published"),
            b"authoritative-generation"
        );
        assert!(!staged.exists());
        #[cfg(unix)]
        {
            let staged_sym = tmp.path().join("nested/staged-sym.sqlite");
            fs::write(&staged_sym, b"blocked").expect("stage sym");
            assert!(
                crate::fs::atomic::durable_rename(&staged_sym, &tmp.path().join("link")).is_err()
            );
            assert!(staged_sym.exists());
        }
        assert!(dir
            .atomic_write_with_durability(
                "nested/sub",
                b"dir",
                0o600,
                WriteDurability::AtomicRename
            )
            .is_err());
        #[cfg(unix)]
        assert!(dir
            .atomic_write_with_durability("link", b"x", 0o600, WriteDurability::AtomicRename)
            .is_err());
        // Post-staging Err and Ok(false) must both clean up temp siblings and preserve target
        assert!(
            crate::fs::atomic::atomic_write_if(&direct, b"aborted", false, &|| {
                Err(io::Error::other("injected post-stage failure"))
            })
            .is_err()
        );
        assert!(
            !crate::fs::atomic::atomic_write_if(&direct, b"declined", false, &|| Ok(false))
                .expect("declined atomic_write_if")
        );
        assert_eq!(fs::read(&direct).expect("target preserved"), b"direct");
        let has_stray_temp = fs::read_dir(tmp.path().join("nested"))
            .expect("read_dir")
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().starts_with(".acdd-write-"));
        assert!(
            !has_stray_temp,
            "failed post-staging publish must clean up temp sibling"
        );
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
