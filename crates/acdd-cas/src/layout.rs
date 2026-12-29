//! Confined `0700` CAS root layout, `O_NOFOLLOW` staging/reads, and bounded recursive cleanup.

use crate::digest::CasDigest;
use crate::error::CasError;
use acdd_core::fs::confined_dirs::{check_ancestors_no_symlinks, ensure_confined_dir_all};
use acdd_core::fs::confined_io::{
    checked_child, is_symlink_error, open_confined, open_confined_regular_readonly,
};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

const MAX_CAS_BLOB_BYTES: u64 = 256 * 1024 * 1024;
const MAX_LEASE_TREE_DEPTH: usize = 64;
const STANDARD_SUBDIRS: [&str; 5] = ["blobs/b3", "tmp", "leases", "pins", "receipts"];

/// Confined `~/.acdd/cas/` directory layout manager enforcing `0700` modes and `O_NOFOLLOW`.
#[derive(Debug, Clone)]
pub struct CasLayout {
    root: PathBuf,
}

impl CasLayout {
    /// Opens or bootstraps a confined CAS root and its standard subdirectories with mode `0700`.
    pub fn open(root: &Path) -> Result<Self, CasError> {
        if root.as_os_str().is_empty() {
            return Err(CasError::InvalidInput("CAS root must not be empty".into()));
        }
        check_ancestors_no_symlinks(root, Path::new(".")).map_err(|e| map_confined_err(root, e))?;
        let abs_root = ensure_dir_0700(root, Path::new("."))?;
        for sub in STANDARD_SUBDIRS {
            ensure_dir_0700(&abs_root, Path::new(sub))?;
        }
        Ok(Self { root: abs_root })
    }

    /// Returns the absolute confined CAS root path.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the canonical shard-local blob path `blobs/b3/<ab>/<hash>.zst`.
    pub fn blob_path(&self, digest: &CasDigest) -> PathBuf {
        self.root
            .join("blobs/b3")
            .join(digest.shard_prefix())
            .join(format!("{}.zst", digest.as_hex()))
    }

    /// Ensures `blobs/b3/<ab>/` exists with mode `0700` and no symlink traversal.
    pub fn ensure_shard_dir(&self, digest: &CasDigest) -> Result<PathBuf, CasError> {
        ensure_dir_0700(
            &self.root,
            &Path::new("blobs/b3").join(digest.shard_prefix()),
        )
    }

    /// Opens a brand-new `0600` temp file at `tmp/<name>` with `O_NOFOLLOW`.
    pub fn open_temp_file(&self, name: &str) -> Result<(PathBuf, File), CasError> {
        let mut comps = Path::new(name).components();
        if !matches!(comps.next(), Some(Component::Normal(_))) || comps.next().is_some() {
            return Err(CasError::InvalidInput(format!(
                "temp filename must be a single component: {name}"
            )));
        }
        let rel = Path::new("tmp").join(name);
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let file =
            open_confined(&self.root, &rel, &mut opts).map_err(|e| map_confined_err(&rel, e))?;
        Ok((self.root.join(rel), file))
    }

    /// Opens a confined directory with `O_NOFOLLOW`, verifies descriptor type, and calls `sync_all()`.
    pub fn sync_parent_dir(&self, relative_dir: &Path) -> Result<(), CasError> {
        let mut opts = OpenOptions::new();
        opts.read(true);
        let dir = open_confined(&self.root, relative_dir, &mut opts)
            .map_err(|e| map_confined_err(relative_dir, e))?;
        if !dir
            .metadata()
            .map_err(|e| CasError::io(format!("stat dir {}", relative_dir.display()), e))?
            .is_dir()
        {
            return Err(CasError::InvalidInput(format!(
                "expected directory at '{}'",
                relative_dir.display()
            )));
        }
        dir.sync_all()
            .map_err(|e| CasError::io(format!("sync dir {}", relative_dir.display()), e))
    }

    /// Reads a confined regular file without following symlinks, enforcing `max_bytes`.
    pub fn read_confined_bounded(
        &self,
        relative: &Path,
        max_bytes: u64,
    ) -> Result<Vec<u8>, CasError> {
        let max = max_bytes.min(MAX_CAS_BLOB_BYTES);
        let file = open_confined_regular_readonly(&self.root, relative)
            .map_err(|e| map_confined_err(relative, e))?;
        let actual = file
            .metadata()
            .map_err(|e| CasError::io(format!("stat {}", relative.display()), e))?
            .len();
        if actual > max {
            return Err(CasError::SizeLimitExceeded { actual, max });
        }
        let cap =
            usize::try_from(actual).map_err(|_| CasError::SizeLimitExceeded { actual, max })?;
        let mut buf = Vec::with_capacity(cap);
        file.take(max.saturating_add(1))
            .read_to_end(&mut buf)
            .map_err(|e| CasError::io(format!("read {}", relative.display()), e))?;
        if buf.len() as u64 > max {
            return Err(CasError::SizeLimitExceeded {
                actual: buf.len() as u64,
                max,
            });
        }
        Ok(buf)
    }

    /// Removes a confined file or subtree using bounded-depth direct recursion without
    /// following symlinks or invoking `std::fs::remove_dir_all`.
    pub fn remove_confined_tree(&self, relative: &Path) -> Result<(), CasError> {
        if relative.as_os_str().is_empty() || relative == Path::new(".") {
            return Err(CasError::InvalidInput(
                "refusing to remove empty path or CAS root".into(),
            ));
        }
        let target =
            checked_child(&self.root, relative).map_err(|e| map_confined_err(relative, e))?;
        let meta = match fs::symlink_metadata(&target) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(CasError::io(format!("lstat {}", target.display()), err)),
        };
        if meta.file_type().is_symlink() {
            return Err(CasError::SymlinkRejected(target));
        }
        remove_entry(&target, &meta, 0)
    }
}

fn remove_entry(path: &Path, meta: &fs::Metadata, depth: usize) -> Result<(), CasError> {
    if meta.file_type().is_symlink() {
        return fs::remove_file(path)
            .map_err(|e| CasError::io(format!("unlink {}", path.display()), e));
    }
    if !meta.is_dir() {
        return fs::remove_file(path)
            .map_err(|e| CasError::io(format!("remove {}", path.display()), e));
    }
    if depth > MAX_LEASE_TREE_DEPTH {
        return Err(CasError::DepthLimitExceeded {
            max: MAX_LEASE_TREE_DEPTH,
        });
    }
    ensure_writable_dir(path, meta)?;
    for entry in
        fs::read_dir(path).map_err(|e| CasError::io(format!("read_dir {}", path.display()), e))?
    {
        let child = entry
            .map_err(|e| CasError::io(format!("entry {}", path.display()), e))?
            .path();
        let child_meta = fs::symlink_metadata(&child)
            .map_err(|e| CasError::io(format!("lstat {}", child.display()), e))?;
        remove_entry(&child, &child_meta, depth + 1)?;
    }
    fs::remove_dir(path).map_err(|e| CasError::io(format!("remove_dir {}", path.display()), e))
}

fn map_confined_err(path: &Path, err: io::Error) -> CasError {
    let msg = err.to_string();
    if is_symlink_error(&err) || msg.contains("symlink") {
        CasError::SymlinkRejected(path.to_path_buf())
    } else if err.kind() == io::ErrorKind::NotFound {
        CasError::NotFound(path.to_path_buf())
    } else if err.kind() == io::ErrorKind::InvalidInput || msg.contains("expected directory") {
        CasError::InvalidInput(msg)
    } else {
        CasError::io(format!("confined op {}", path.display()), err)
    }
}

fn set_mode(path: &Path, mode: u32) -> Result<(), CasError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .map_err(|e| CasError::io(format!("chmod {mode:o} {}", path.display()), e))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

fn ensure_dir_0700(root: &Path, rel: &Path) -> Result<PathBuf, CasError> {
    let dir = ensure_confined_dir_all(root, rel).map_err(|e| map_confined_err(rel, e))?;
    set_mode(&dir, 0o700)?;
    Ok(dir)
}

fn ensure_writable_dir(path: &Path, meta: &fs::Metadata) -> Result<(), CasError> {
    if meta.permissions().readonly() {
        set_mode(path, 0o700)?;
    }
    Ok(())
}
