use super::{
    confined_io::open_confined_regular_readonly, path_identity::CanonicalPath,
    path_primitives::path_error,
};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

/// Typed root-bound handle binding confined read operations to a canonical directory (`ADR-0002`).
///
/// Write, directory-creation, and locking methods are intentionally deferred until their first
/// consuming milestones so every exported method remains production-reachable.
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
}
