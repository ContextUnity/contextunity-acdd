//! Bounded-flock pin registry and transitive `GateReceiptV1` reachability.

use crate::digest::CasDigest;
use crate::error::CasError;
use crate::layout::CasLayout;
use crate::receipt::ReceiptStore;
use acdd_core::fs::confined_dirs::check_ancestors_no_symlinks;
use acdd_core::fs::confined_io::{is_symlink_error, open_confined};
use acdd_core::platform::clock::Clock;
use acdd_core::platform::lock::{acquire_exclusive_bounded, FileLockGuard};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

const PIN_SCHEMA_VERSION: u32 = 1;
const PIN_REGISTRY_REL: &str = "pins/registry.json";
const PIN_LOCK_REL: &str = "pins/.lock";
const MAX_PIN_ENTRIES: usize = 65_536;
const MAX_PIN_REGISTRY_BYTES: u64 = 16 * 1024 * 1024;
const LOCK_TIMEOUT: Duration = Duration::from_secs(30);
const LOCK_POLL_INTERVAL: Duration = Duration::from_millis(5);
static PIN_NONCE: AtomicU64 = AtomicU64::new(0);

/// Classification of a pinned CAS object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinKind {
    /// Direct blob pin protecting only this digest.
    Blob,
    /// `GateReceiptV1` manifest pin protecting the manifest and all referenced chunks.
    ReceiptManifest,
}

/// Persisted pin registry entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinEntry {
    pub digest: CasDigest,
    pub kind: PinKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub pinned_at_ms: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PinRegistryFile {
    schema_version: u32,
    entries: Vec<PinEntry>,
}

/// Concurrent-safe, bounded-flock pin registry backed by `pins/registry.json`.
#[derive(Clone)]
pub struct PinRegistry {
    layout: CasLayout,
    clock: Arc<dyn Clock>,
}

impl PinRegistry {
    /// Constructs a [`PinRegistry`] rooted at `layout` and stamped by `clock`.
    pub fn new(layout: CasLayout, clock: Arc<dyn Clock>) -> Self {
        Self { layout, clock }
    }

    /// Inserts or updates a pin for `digest` under the bounded `pins/.lock`.
    pub fn pin(
        &self,
        digest: &CasDigest,
        kind: PinKind,
        label: Option<String>,
    ) -> Result<PinEntry, CasError> {
        let _guard = self.lock_registry()?;
        let mut entries = self.load_entries_locked()?;
        if !entries.contains_key(digest) && entries.len() >= MAX_PIN_ENTRIES {
            return Err(CasError::SizeLimitExceeded {
                actual: entries.len() as u64 + 1,
                max: MAX_PIN_ENTRIES as u64,
            });
        }
        let entry = PinEntry {
            digest: digest.clone(),
            kind,
            label,
            pinned_at_ms: self.clock.unix_epoch_ms(),
        };
        entries.insert(digest.clone(), entry.clone());
        write_registry_atomic(&self.layout, &entries)?;
        Ok(entry)
    }

    /// Removes a direct pin for `digest`, returning `true` if one existed.
    pub fn unpin(&self, digest: &CasDigest) -> Result<bool, CasError> {
        let _guard = self.lock_registry()?;
        let mut entries = self.load_entries_locked()?;
        let removed = entries.remove(digest).is_some();
        if removed {
            write_registry_atomic(&self.layout, &entries)?;
        }
        Ok(removed)
    }

    /// Lists all persisted pin entries in deterministic digest order.
    pub fn list(&self) -> Result<Vec<PinEntry>, CasError> {
        let _guard = self.lock_registry()?;
        Ok(self.load_entries_locked()?.into_values().collect())
    }

    /// Computes all directly pinned digests plus transitive chunks of pinned `GateReceiptV1` manifests.
    /// Fails closed if the pin registry is corrupt/unsupported or if a pinned manifest is missing.
    pub fn reachable_digests(
        &self,
        receipts: &ReceiptStore,
    ) -> Result<BTreeSet<CasDigest>, CasError> {
        self.with_reachable_digests_locked(receipts, |reachable| Ok(reachable.clone()))
    }

    /// Acquires `pins/.lock`, computes transitive reachable digests without re-acquiring the lock,
    /// and invokes `f` while the lock remains held.
    pub(crate) fn with_reachable_digests_locked<T>(
        &self,
        receipts: &ReceiptStore,
        f: impl FnOnce(&BTreeSet<CasDigest>) -> Result<T, CasError>,
    ) -> Result<T, CasError> {
        let _guard = self.lock_registry()?;
        let entries = self.load_entries_locked()?;
        let mut reachable = BTreeSet::new();
        for entry in entries.into_values() {
            reachable.insert(entry.digest.clone());
            if entry.kind == PinKind::ReceiptManifest {
                let receipt = receipts.load_receipt(&entry.digest)?;
                reachable.extend(receipt.referenced_digests());
            }
        }
        f(&reachable)
    }

    fn lock_registry(&self) -> Result<FileLockGuard, CasError> {
        let pins_rel = Path::new("pins");
        check_ancestors_no_symlinks(self.layout.root(), pins_rel)
            .map_err(|e| map_pin_io(pins_rel, e))?;
        let lock_path = self.layout.root().join(PIN_LOCK_REL);
        acquire_exclusive_bounded(&lock_path, LOCK_TIMEOUT, LOCK_POLL_INTERVAL)
            .map_err(|e| map_pin_io(&lock_path, e))
    }

    fn load_entries_locked(&self) -> Result<BTreeMap<CasDigest, PinEntry>, CasError> {
        let rel = Path::new(PIN_REGISTRY_REL);
        let bytes = match self
            .layout
            .read_confined_bounded(rel, MAX_PIN_REGISTRY_BYTES)
        {
            Ok(bytes) => bytes,
            Err(CasError::NotFound(_)) => return Ok(BTreeMap::new()),
            Err(err) => return Err(err),
        };
        let file: PinRegistryFile = serde_json::from_slice(&bytes)
            .map_err(|e| CasError::InvalidInput(format!("corrupt pin registry: {e}")))?;
        if file.schema_version != PIN_SCHEMA_VERSION {
            return Err(CasError::InvalidInput(format!(
                "unsupported pin registry schema version {}",
                file.schema_version
            )));
        }
        if file.entries.len() > MAX_PIN_ENTRIES {
            return Err(CasError::SizeLimitExceeded {
                actual: file.entries.len() as u64,
                max: MAX_PIN_ENTRIES as u64,
            });
        }
        let mut map = BTreeMap::new();
        for entry in file.entries {
            if map.insert(entry.digest.clone(), entry).is_some() {
                return Err(CasError::InvalidInput(
                    "corrupt pin registry: duplicate digest entry".into(),
                ));
            }
        }
        Ok(map)
    }
}

fn write_registry_atomic(
    layout: &CasLayout,
    entries: &BTreeMap<CasDigest, PinEntry>,
) -> Result<(), CasError> {
    let payload = PinRegistryFile {
        schema_version: PIN_SCHEMA_VERSION,
        entries: entries.values().cloned().collect(),
    };
    let bytes = serde_json::to_vec(&payload)
        .map_err(|e| CasError::InvalidInput(format!("serialize pin registry: {e}")))?;
    if bytes.len() as u64 > MAX_PIN_REGISTRY_BYTES {
        return Err(CasError::SizeLimitExceeded {
            actual: bytes.len() as u64,
            max: MAX_PIN_REGISTRY_BYTES,
        });
    }
    let nonce = PIN_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp_rel = Path::new("pins").join(format!(".registry-{}-{nonce}.tmp", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file =
        open_confined(layout.root(), &tmp_rel, &mut opts).map_err(|e| map_pin_io(&tmp_rel, e))?;
    let tmp_path = layout.root().join(&tmp_rel);
    let target = layout.root().join(PIN_REGISTRY_REL);
    let stage = (|| -> Result<(), CasError> {
        file.write_all(&bytes)
            .map_err(|e| CasError::io(format!("write {}", tmp_path.display()), e))?;
        file.sync_all()
            .map_err(|e| CasError::io(format!("fsync {}", tmp_path.display()), e))
    })();
    drop(file);
    if let Err(err) = stage {
        #[expect(clippy::let_underscore_must_use, reason = "best-effort cleanup")]
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, &target) {
        #[expect(clippy::let_underscore_must_use, reason = "best-effort cleanup")]
        let _ = fs::remove_file(&tmp_path);
        return Err(CasError::io(format!("rename {}", target.display()), err));
    }
    layout.sync_parent_dir(Path::new("pins"))
}

fn map_pin_io(path: &Path, err: io::Error) -> CasError {
    if is_symlink_error(&err) || err.to_string().contains("symlink") {
        CasError::SymlinkRejected(path.to_path_buf())
    } else if err.kind() == io::ErrorKind::NotFound {
        CasError::NotFound(path.to_path_buf())
    } else {
        CasError::io(format!("pin registry io {}", path.display()), err)
    }
}
