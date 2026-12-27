//! Process-local registry of idle readers evicted before database generation changes.

use anyhow::Result;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, Weak},
};

/// Process-local reader eviction callback owned by the reader's lifecycle.
pub type IdleReader = dyn Fn(&Path) -> Result<()> + Send + Sync;
type ReaderRegistry = Vec<(PathBuf, Weak<IdleReader>)>;
/// Guard holding the idle-reader registry lock across database maintenance or delta publication.
pub type IdleReadersGuard = MutexGuard<'static, Vec<(PathBuf, Weak<IdleReader>)>>;
static READERS: OnceLock<Mutex<ReaderRegistry>> = OnceLock::new();

/// Resolve the registry key without following the database leaf.
pub fn registry_path(path: &Path) -> PathBuf {
    path.parent()
        // allow-discard: fall back to raw path when parent cannot be canonicalized
        .and_then(|parent| acdd_core::fs::canonicalize_path(parent).ok())
        .and_then(|parent| path.file_name().map(|name| parent.join(name)))
        .unwrap_or_else(|| path.to_path_buf())
}

/// Registers the current database for a reader, replacing its prior binding.
pub fn register_idle_reader(path: &Path, reader: &Arc<IdleReader>) -> Result<()> {
    let mut readers = READERS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| anyhow::anyhow!("reader registry lock poisoned"))?;
    let weak = Arc::downgrade(reader);
    readers.retain(|(_, entry)| entry.strong_count() > 0 && !entry.ptr_eq(&weak));
    readers.push((registry_path(path), weak));
    Ok(())
}

/// Evicts matching idle readers and fences registrations until the returned guard is dropped.
pub fn release_idle_readers(path: &Path) -> Result<IdleReadersGuard> {
    let path = registry_path(path);
    let mut readers = READERS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| anyhow::anyhow!("reader registry lock poisoned"))?;
    readers.retain(|(_, entry)| entry.strong_count() > 0);
    for (_, reader) in readers.iter().filter(|(key, _)| *key == path) {
        if let Some(reader) = reader.upgrade() {
            reader(&path)?;
        }
    }
    Ok(readers)
}

/// Counts registrations for a reader, for lifecycle regression checks.
#[cfg(any(test, feature = "test-support"))]
pub fn idle_reader_registration_count(reader: &Arc<IdleReader>) -> Result<usize> {
    let readers = READERS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| anyhow::anyhow!("reader registry lock poisoned"))?;
    let weak = Arc::downgrade(reader);
    Ok(readers
        .iter()
        .filter(|(_, entry)| entry.ptr_eq(&weak))
        .count())
}
