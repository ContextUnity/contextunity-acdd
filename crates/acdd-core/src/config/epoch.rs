//! Deterministic workspace configuration epoch digest (`ConfigEpoch`).

use crate::config::constants::{ACDD_CONFIG_FILE, DEFAULT_FRAMEWORKS_DIR, DEFAULT_LINT_DIR};
use crate::fs::confined_dir::ConfinedDir;
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path};

/// SHA-256 hex digest over workspace config inputs (`acdd.yaml`, `.acdd/lint/`, `.acdd/frameworks/`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigEpoch(String);

impl ConfigEpoch {
    /// Computes the deterministic configuration epoch digest for `root` using confined `O_NOFOLLOW` reads.
    pub fn compute(root: &Path) -> io::Result<Self> {
        let dir = ConfinedDir::open(root)?;
        let mut files = Vec::new();
        let adapter = root.join(ACDD_CONFIG_FILE);
        if fs::symlink_metadata(&adapter).is_ok_and(|m| m.file_type().is_file()) {
            files.push(ACDD_CONFIG_FILE.to_owned());
        }
        for rel in [DEFAULT_LINT_DIR, DEFAULT_FRAMEWORKS_DIR] {
            if !has_symlink_component(root, rel)? {
                collect_files_sorted(root, rel, &mut files)?;
            }
        }
        files.sort_unstable();
        let mut hasher = Sha256::new();
        files.into_iter().try_for_each(|rel| {
            hasher.update(rel.as_bytes());
            hasher.update([0u8]);
            hasher.update(dir.read_bytes(&rel)?);
            hasher.update([0u8]);
            io::Result::Ok(())
        })?;
        Ok(Self(hex::encode(hasher.finalize())))
    }

    /// Returns the lowercase hex SHA-256 digest string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn has_symlink_component(root: &Path, rel: &str) -> io::Result<bool> {
    let mut cur = root.to_path_buf();
    for part in Path::new(rel).components() {
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => return Ok(true),
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(err) => return Err(err),
        }
    }
    Ok(false)
}

fn collect_files_sorted(root: &Path, rel_dir: &str, out: &mut Vec<String>) -> io::Result<()> {
    let abs = root.join(rel_dir);
    let mut entries = match fs::read_dir(&abs) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    entries.try_for_each(|entry| {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 config filename"))?;
        let rel = format!("{rel_dir}/{name}");
        let ft = fs::symlink_metadata(entry.path())?.file_type();
        if ft.is_symlink() {
            Ok(())
        } else if ft.is_dir() {
            collect_files_sorted(root, &rel, out)
        } else if ft.is_file() {
            out.push(rel);
            Ok(())
        } else {
            Ok(())
        }
    })
}
