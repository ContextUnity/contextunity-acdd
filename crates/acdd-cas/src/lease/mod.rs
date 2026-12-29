//! TTL-governed `leases/<id>/` directory lifecycle, bounded `flock`, heartbeat, and reaper.

use crate::{digest::CasDigest, error::CasError, layout::CasLayout};
use acdd_core::fs::confined_dirs::ensure_confined_dir_all;
use acdd_core::fs::confined_io::{is_symlink_error, open_confined};
use acdd_core::platform::{
    clock::Clock,
    lock::{acquire_exclusive_bounded, try_acquire_existing_shared, FileLockGuard},
};
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::BTreeSet,
    fmt,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};

const SCHEMA_VER: u32 = 1;
const LOCK_FILE: &str = ".lock";
const META_FILE: &str = ".lease.json";
const LIFECYCLE_LOCK: &str = ".lifecycle.lock";
const STAGING_PREFIX: &str = ".staging-";
const MAX_METADATA_BYTES: u64 = 1024 * 1024;
static NONCE: AtomicU64 = AtomicU64::new(0);

/// Validated single-segment ASCII alphanumeric-hyphen lease identifier.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct LeaseId(String);

impl LeaseId {
    pub fn parse(raw: &str) -> Result<Self, CasError> {
        if raw.is_empty()
            || raw.len() > 128
            || !raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(CasError::InvalidInput(format!("invalid lease id '{raw}'")));
        }
        Ok(Self(raw.to_string()))
    }

    pub fn generate(clock: &dyn Clock) -> Self {
        let now = clock.unix_epoch_ms();
        let mut hasher = blake3::Hasher::new();
        hasher.update(&now.to_be_bytes());
        hasher.update(&std::process::id().to_be_bytes());
        hasher.update(&NONCE.fetch_add(1, Ordering::Relaxed).to_be_bytes());
        Self(format!("{now:013x}-{}", &hasher.finalize().to_hex()[..16]))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl fmt::Display for LeaseId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl<'de> Deserialize<'de> for LeaseId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// Persisted schema-versioned heartbeat and referenced-digest metadata for a lease.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeaseMetadata {
    pub schema_version: u32,
    pub lease_id: LeaseId,
    pub created_at_ms: u128,
    pub heartbeat_at_ms: u128,
    pub ttl_ms: u64,
    pub referenced_digests: Vec<CasDigest>,
}

impl LeaseMetadata {
    pub fn is_expired(&self, now_ms: u128) -> bool {
        now_ms >= self.heartbeat_at_ms.saturating_add(u128::from(self.ttl_ms))
    }
}
/// Active handle owning a `0700` `leases/<id>/` directory and its exclusive flock.
pub struct LeaseDir {
    layout: CasLayout,
    clock: Arc<dyn Clock>,
    lease_id: LeaseId,
    dir_path: PathBuf,
    work_dir: PathBuf,
    metadata: LeaseMetadata,
    _lock: FileLockGuard,
}

impl LeaseDir {
    /// Creates a `0700` lease dir, acquires a bounded flock, and writes initial metadata.
    pub fn acquire(
        layout: CasLayout,
        clock: Arc<dyn Clock>,
        ttl_ms: u64,
        referenced_digests: Vec<CasDigest>,
    ) -> Result<Self, CasError> {
        let lease_id = LeaseId::generate(clock.as_ref());
        let now = clock.unix_epoch_ms();
        let metadata = LeaseMetadata {
            schema_version: SCHEMA_VER,
            lease_id: lease_id.clone(),
            created_at_ms: now,
            heartbeat_at_ms: now,
            ttl_ms,
            referenced_digests,
        };
        let bytes = serialize_metadata_bounded(&metadata)?;
        create_lease_dir_0700(layout.root(), Path::new("leases"))?;
        let _fence = lock_lifecycle(layout.root())?;
        let rel_dir = lease_rel_dir(&lease_id);
        let stage_rel = Path::new("leases").join(format!("{STAGING_PREFIX}{}", lease_id.as_str()));
        let dir_path = layout.root().join(&rel_dir);
        let work_dir = dir_path.join("work");
        let stage_dir = create_lease_dir_0700(layout.root(), &stage_rel)?;
        let _lock = (|| -> Result<FileLockGuard, CasError> {
            create_lease_dir_0700(layout.root(), &stage_rel.join("work"))?;
            let lp = stage_dir.join(LOCK_FILE);
            let lock =
                acquire_exclusive_bounded(&lp, Duration::from_secs(5), Duration::from_millis(5))
                    .map_err(|e| map_err(&lp, e))?;
            write_metadata_bytes_atomic(&layout, &stage_rel, &bytes)?;
            fs::rename(&stage_dir, &dir_path).map_err(|e| CasError::io("publish lease dir", e))?;
            Ok(lock)
        })()
        .map_err(|err| rollback(&layout, &stage_rel, err))?;
        if let Err(err) = layout.sync_parent_dir(Path::new("leases")) {
            return Err(rollback(&layout, &rel_dir, err));
        }
        Ok(Self {
            layout,
            clock,
            lease_id,
            dir_path,
            work_dir,
            metadata,
            _lock,
        })
    }

    pub fn lease_id(&self) -> &LeaseId {
        &self.lease_id
    }
    pub fn path(&self) -> &Path {
        &self.dir_path
    }
    pub fn work_dir(&self) -> &Path {
        &self.work_dir
    }
    pub fn metadata(&self) -> &LeaseMetadata {
        &self.metadata
    }

    pub fn renew_heartbeat(&mut self) -> Result<(), CasError> {
        let mut next = self.metadata.clone();
        next.heartbeat_at_ms = next.heartbeat_at_ms.max(self.clock.unix_epoch_ms());
        self.persist_metadata(next)
    }

    pub fn set_referenced_digests(&mut self, digests: Vec<CasDigest>) -> Result<(), CasError> {
        let mut next = self.metadata.clone();
        next.referenced_digests = digests;
        self.persist_metadata(next)
    }

    fn persist_metadata(&mut self, next: LeaseMetadata) -> Result<(), CasError> {
        let bytes = serialize_metadata_bounded(&next)?;
        let _fence = lock_lifecycle(self.layout.root())?;
        write_metadata_bytes_atomic(&self.layout, &lease_rel_dir(&self.lease_id), &bytes)?;
        self.metadata = next;
        Ok(())
    }
}

/// Telemetry returned by [`LeaseReaper::reap_expired`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeaseReapReport {
    pub inspected: usize,
    pub reclaimed: usize,
    pub active_lock_skipped: usize,
    pub unexpired_skipped: usize,
}

/// Non-blocking orphan lease-dir reaper and active-lease digest enumerator for GC.
#[derive(Clone)]
pub struct LeaseReaper {
    layout: CasLayout,
    clock: Arc<dyn Clock>,
}

impl LeaseReaper {
    pub fn new(layout: CasLayout, clock: Arc<dyn Clock>) -> Self {
        Self { layout, clock }
    }

    /// Reclaims unlocked expired, corrupt, or abandoned staging lease trees without following symlinks.
    pub fn reap_expired(&self) -> Result<LeaseReapReport, CasError> {
        let now = self.clock.unix_epoch_ms();
        let mut r = LeaseReapReport::default();
        let Some(_) = check_leases_dir(self.layout.root())? else {
            return Ok(r);
        };
        let _fence = lock_lifecycle(self.layout.root())?;
        self.for_each_lease_dir(true, |rel, dir, is_staging| {
            r.inspected += 1;
            let lp = dir.join(LOCK_FILE);
            let guard = match acquire_exclusive_bounded(&lp, Duration::ZERO, Duration::ZERO) {
                Ok(g) => g,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    r.active_lock_skipped += 1;
                    return Ok(());
                }
                Err(e) => return Err(map_err(&lp, e)),
            };
            if !is_staging
                && read_metadata_lenient(&self.layout, rel)?.is_some_and(|m| !m.is_expired(now))
            {
                r.unexpired_skipped += 1;
                return Ok(());
            }
            self.layout.remove_confined_tree(rel)?;
            drop(guard);
            r.reclaimed += 1;
            Ok(())
        })?;
        Ok(r)
    }

    /// Holds `leases/.lifecycle.lock` (creating `leases/` with `0700` if absent) for `f`
    /// so GC cannot race with `LeaseDir::acquire`, `persist_metadata`, or `reap_expired`.
    pub(crate) fn with_lifecycle_lock<T>(
        &self,
        f: impl FnOnce() -> Result<T, CasError>,
    ) -> Result<T, CasError> {
        create_lease_dir_0700(self.layout.root(), Path::new("leases"))?;
        let _fence = lock_lifecycle(self.layout.root())?;
        f()
    }

    /// Collects all digests referenced by actively locked or unexpired published leases.
    pub fn active_lease_digests(&self) -> Result<BTreeSet<CasDigest>, CasError> {
        let now = self.clock.unix_epoch_ms();
        let mut digests = BTreeSet::new();
        self.for_each_lease_dir(false, |rel, dir, _| {
            let lp = dir.join(LOCK_FILE);
            let locked = match try_acquire_existing_shared(&lp) {
                Ok(Some(_)) => false,
                Ok(None) => true,
                Err(e) if e.kind() == io::ErrorKind::NotFound => false,
                Err(e) => return Err(map_err(&lp, e)),
            };
            if let Some(m) = read_metadata_lenient(&self.layout, rel)? {
                if locked || !m.is_expired(now) {
                    digests.extend(m.referenced_digests);
                }
            }
            Ok(())
        })?;
        Ok(digests)
    }

    fn for_each_lease_dir<F>(&self, include_staging: bool, mut f: F) -> Result<(), CasError>
    where
        F: FnMut(&Path, &Path, bool) -> Result<(), CasError>,
    {
        let Some(root) = check_leases_dir(self.layout.root())? else {
            return Ok(());
        };
        for entry in fs::read_dir(&root).map_err(|e| CasError::io("read_dir leases", e))? {
            let p = entry.map_err(|e| CasError::io("entry leases", e))?.path();
            let meta = match fs::symlink_metadata(&p) {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(CasError::io("lstat lease", e)),
            };
            if meta.file_type().is_symlink() || !meta.is_dir() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let is_staging = name
                .strip_prefix(STAGING_PREFIX)
                .is_some_and(|rest| LeaseId::parse(rest).is_ok());
            if LeaseId::parse(name).is_ok() || (include_staging && is_staging) {
                f(&Path::new("leases").join(name), &p, is_staging)?;
            }
        }
        Ok(())
    }
}

fn check_leases_dir(root: &Path) -> Result<Option<PathBuf>, CasError> {
    let dir = root.join("leases");
    match fs::symlink_metadata(&dir) {
        Ok(m) if m.file_type().is_symlink() => Err(CasError::SymlinkRejected(dir)),
        Ok(_) => Ok(Some(dir)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(CasError::io("lstat leases", e)),
    }
}

fn lock_lifecycle(root: &Path) -> Result<FileLockGuard, CasError> {
    let lp = root.join("leases").join(LIFECYCLE_LOCK);
    acquire_exclusive_bounded(&lp, Duration::from_secs(5), Duration::from_millis(5))
        .map_err(|e| map_err(&lp, e))
}

fn lease_rel_dir(id: &LeaseId) -> PathBuf {
    Path::new("leases").join(id.as_str())
}

fn serialize_metadata_bounded(meta: &LeaseMetadata) -> Result<Vec<u8>, CasError> {
    let bytes = serde_json::to_vec(meta).map_err(|e| CasError::InvalidInput(e.to_string()))?;
    let actual = bytes.len() as u64;
    if actual > MAX_METADATA_BYTES {
        return Err(CasError::SizeLimitExceeded {
            actual,
            max: MAX_METADATA_BYTES,
        });
    }
    Ok(bytes)
}

fn rollback(l: &CasLayout, rel: &Path, err: CasError) -> CasError {
    match l.remove_confined_tree(rel) {
        Ok(()) => err,
        Err(ce) => CasError::io(format!("{err}; rollback failed"), io::Error::other(ce)),
    }
}

fn write_metadata_bytes_atomic(l: &CasLayout, rel: &Path, bytes: &[u8]) -> Result<(), CasError> {
    let tmp_rel = rel.join(format!(
        "{META_FILE}.tmp.{}",
        NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = open_confined(l.root(), &tmp_rel, &mut opts).map_err(|e| map_err(&tmp_rel, e))?;
    let (tmp, dst) = (l.root().join(&tmp_rel), l.root().join(rel).join(META_FILE));
    let wr = f.write_all(bytes).and_then(|()| f.sync_all());
    drop(f);
    if let Err(e) = wr.and_then(|()| fs::rename(&tmp, &dst)) {
        return Err(match fs::remove_file(&tmp) {
            Err(ce) if ce.kind() != io::ErrorKind::NotFound => {
                CasError::io(format!("write/rename {e}; cleanup failed"), ce)
            }
            _ => CasError::io("write/rename lease", e),
        });
    }
    l.sync_parent_dir(rel)
}

fn read_metadata_lenient(l: &CasLayout, rel: &Path) -> Result<Option<LeaseMetadata>, CasError> {
    let bytes = match l.read_confined_bounded(&rel.join(META_FILE), MAX_METADATA_BYTES) {
        Ok(b) => b,
        Err(CasError::NotFound(_)) => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok(serde_json::from_slice::<LeaseMetadata>(&bytes)
        .ok()
        .filter(|m| m.schema_version == SCHEMA_VER))
}

fn create_lease_dir_0700(root: &Path, rel: &Path) -> Result<PathBuf, CasError> {
    let dir = ensure_confined_dir_all(root, rel).map_err(|e| map_err(rel, e))?;
    #[cfg(unix)]
    fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))
        .map_err(|e| CasError::io("chmod 700", e))?;
    Ok(dir)
}

fn map_err(path: &Path, err: io::Error) -> CasError {
    if is_symlink_error(&err) || err.to_string().contains("symlink") {
        CasError::SymlinkRejected(path.to_path_buf())
    } else {
        CasError::io(format!("lease op {}", path.display()), err)
    }
}
