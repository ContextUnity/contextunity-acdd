//! Atomic plaintext-BLAKE3 + Zstd blob store with grace-TTL touch and CoW materialization.

use crate::digest::{CasContentClass, CasDigest};
use crate::error::CasError;
use crate::layout::CasLayout;
use crate::scrub::StreamScrubber;
use acdd_core::fs::confined_dirs::check_ancestors_no_symlinks;
use acdd_core::fs::confined_io::{checked_child, is_symlink_error, open_confined_regular_readonly};
use acdd_core::fs::{clone_or_copy_confined, CopyMethod};
use acdd_core::platform::clock::Clock;
use acdd_core::platform::lock::{acquire_exclusive_bounded, FileLockGuard};
use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{self, Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

const MAX_BLOB_BYTES: u64 = 256 * 1024 * 1024;
const ZSTD_LEVEL: i32 = 3;
const LOCK_TIMEOUT: Duration = Duration::from_secs(30);
const LOCK_POLL_INTERVAL: Duration = Duration::from_millis(5);
static TEMP_NONCE: AtomicU64 = AtomicU64::new(0);

/// Materialization strategy for exposing a stored blob at a destination path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterializeMode {
    /// Decompresses, BLAKE3-verifies, and publishes isolated writable `0600` plaintext via CoW/copy.
    Isolated,
    /// Hardlinks the immutable `0400` stored `.zst` blob directly (read-only framed callers only).
    ReadOnlyHardlink,
}

/// Result of [`BlobStore::put`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PutOutcome {
    Stored,
    Deduplicated,
}

/// GC-facing metadata record for a stored blob file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobEntry {
    pub digest: CasDigest,
    pub compressed_len: u64,
    pub mtime_unix_ms: u128,
}

/// Content-addressed Zstd blob store keyed by uncompressed plaintext BLAKE3 digest.
#[derive(Clone)]
pub struct BlobStore {
    layout: CasLayout,
    clock: Arc<dyn Clock>,
}

impl BlobStore {
    /// Opens a [`BlobStore`] backed by `layout` and driven by `clock` for grace-TTL mtimes.
    pub fn open(layout: CasLayout, clock: Arc<dyn Clock>) -> Self {
        Self { layout, clock }
    }

    /// Compresses and stores `plaintext` under its uncompressed BLAKE3 digest.
    /// `Stream` payloads are scrubbed pre-hash at ingress; `Opaque` bytes are stored bit-identically.
    pub fn put(
        &self,
        class: CasContentClass,
        plaintext: &[u8],
    ) -> Result<(CasDigest, PutOutcome), CasError> {
        let len = plaintext.len() as u64;
        if len > MAX_BLOB_BYTES {
            return Err(CasError::SizeLimitExceeded {
                actual: len,
                max: MAX_BLOB_BYTES,
            });
        }
        let prepared: Cow<'_, [u8]> = match class {
            CasContentClass::Opaque => Cow::Borrowed(plaintext),
            CasContentClass::Stream => {
                let mut scrubber = StreamScrubber::new();
                let mut scrubbed = Vec::with_capacity(plaintext.len());
                scrubber.scrub_chunk(plaintext, &mut scrubbed);
                scrubber.finish(&mut scrubbed);
                Cow::Owned(scrubbed)
            }
        };
        self.put_prescrubbed(prepared.as_ref())
    }

    /// Stores bytes already scrubbed (or classified `Opaque`) under their uncompressed BLAKE3 digest.
    pub(crate) fn put_prescrubbed(
        &self,
        plaintext: &[u8],
    ) -> Result<(CasDigest, PutOutcome), CasError> {
        let len = plaintext.len() as u64;
        if len > MAX_BLOB_BYTES {
            return Err(CasError::SizeLimitExceeded {
                actual: len,
                max: MAX_BLOB_BYTES,
            });
        }
        let digest = CasDigest::from_bytes(plaintext);
        let target = self.layout.blob_path(&digest);
        let shard = shard_rel(&digest);
        let rel = blob_rel(&digest);
        self.layout.ensure_shard_dir(&digest)?;

        let mut compressed = None;
        for _ in 0..4 {
            if self.try_refresh_existing(&rel, &shard)? {
                return Ok((digest, PutOutcome::Deduplicated));
            }
            let bytes = compressed
                .get_or_insert_with(|| zstd::encode_all(Cursor::new(plaintext), ZSTD_LEVEL));
            let data = bytes.as_ref().map_err(|e| {
                CasError::io(
                    "zstd compress blob",
                    io::Error::new(e.kind(), e.to_string()),
                )
            })?;
            let (tmp_path, mut tmp_file) = self.open_temp()?;
            let stage = (|| -> Result<(), CasError> {
                tmp_file
                    .write_all(data)
                    .map_err(|e| io_err("write", &tmp_path, e))?;
                set_mode_0400(&tmp_path)?;
                set_mtime(&tmp_file, self.clock.unix_epoch_ms())?;
                tmp_file
                    .sync_all()
                    .map_err(|e| io_err("fsync", &tmp_path, e))
            })();
            drop(tmp_file);
            if let Err(err) = stage {
                #[expect(clippy::let_underscore_must_use, reason = "best-effort cleanup")]
                let _ = fs::remove_file(&tmp_path);
                return Err(err);
            }
            let _guard = self.lock_store().inspect_err(|_| {
                #[expect(clippy::let_underscore_must_use, reason = "best-effort cleanup")]
                let _ = fs::remove_file(&tmp_path);
            })?;
            let link_res = fs::hard_link(&tmp_path, &target);
            #[expect(clippy::let_underscore_must_use, reason = "best-effort cleanup")]
            let _ = fs::remove_file(&tmp_path);
            match link_res {
                Ok(()) => {
                    self.layout.sync_parent_dir(&shard)?;
                    return Ok((digest, PutOutcome::Stored));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    if self.refresh_existing_locked(&rel, &shard)? {
                        return Ok((digest, PutOutcome::Deduplicated));
                    }
                    // Winner vanished before refresh; retry publication.
                }
                Err(e) => return Err(io_err("link", &target, e)),
            }
        }
        Err(CasError::io(
            "put blob",
            io::Error::new(
                io::ErrorKind::Interrupted,
                "concurrent removal retry exhausted",
            ),
        ))
    }

    /// Decompresses a blob with a strict byte cap and verifies its uncompressed BLAKE3 digest.
    pub fn cat(&self, digest: &CasDigest) -> Result<Vec<u8>, CasError> {
        let rel = shard_rel(digest).join(format!("{}.zst", digest.as_hex()));
        let file = open_confined_regular_readonly(self.layout.root(), &rel)
            .map_err(|e| map_blob_io(&rel, e))?;
        let decoder = zstd::stream::read::Decoder::new(file)
            .map_err(|e| CasError::io("init zstd decoder", e))?;
        let mut out = Vec::new();
        decoder
            .take(MAX_BLOB_BYTES.saturating_add(1))
            .read_to_end(&mut out)
            .map_err(|e| CasError::io("decompress blob", e))?;
        if out.len() as u64 > MAX_BLOB_BYTES {
            return Err(CasError::SizeLimitExceeded {
                actual: out.len() as u64,
                max: MAX_BLOB_BYTES,
            });
        }
        let actual = CasDigest::from_bytes(&out);
        if actual != *digest {
            return Err(CasError::InvalidDigest(format!(
                "blob integrity mismatch: expected {}, got {}",
                digest.as_hex(),
                actual.as_hex()
            )));
        }
        Ok(out)
    }

    /// Materializes `digest` to `dst`: `Isolated` publishes verified `0600` plaintext via CoW/copy;
    /// `ReadOnlyHardlink` links the immutable `0400` `.zst` blob directly.
    pub fn materialize(
        &self,
        digest: &CasDigest,
        dst: &Path,
        mode: MaterializeMode,
    ) -> Result<CopyMethod, CasError> {
        match mode {
            MaterializeMode::Isolated => {
                let plaintext = self.cat(digest)?;
                let (tmp_path, mut tmp_file) = self.open_temp()?;
                let res = (|| -> Result<CopyMethod, CasError> {
                    tmp_file
                        .write_all(&plaintext)
                        .map_err(|e| io_err("write", &tmp_path, e))?;
                    tmp_file
                        .sync_all()
                        .map_err(|e| io_err("fsync", &tmp_path, e))?;
                    drop(tmp_file);
                    clone_or_copy_confined(&tmp_path, dst).map_err(|e| map_blob_io(dst, e))
                })();
                #[expect(clippy::let_underscore_must_use, reason = "best-effort cleanup")]
                let _ = fs::remove_file(&tmp_path);
                res
            }
            MaterializeMode::ReadOnlyHardlink => {
                let src = self.confined_blob_path(digest)?;
                if regular_blob_meta(&src)?.is_none() {
                    return Err(CasError::NotFound(src));
                }
                if dst.components().any(|c| matches!(c, Component::ParentDir)) {
                    return Err(CasError::InvalidInput(
                        "destination must not contain parent traversal".into(),
                    ));
                }
                let dst_name = dst.file_name().ok_or_else(|| {
                    CasError::InvalidInput("destination requires a filename".into())
                })?;
                let parent = dst
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                check_ancestors_no_symlinks(parent, Path::new(dst_name))
                    .map_err(|e| map_blob_io(dst, e))?;
                let checked_dst = parent.join(dst_name);
                if let Ok(m) = fs::symlink_metadata(&checked_dst) {
                    if m.file_type().is_symlink() {
                        return Err(CasError::SymlinkRejected(checked_dst));
                    }
                    return Err(io_err(
                        "hardlink",
                        &checked_dst,
                        io::Error::new(io::ErrorKind::AlreadyExists, "destination exists"),
                    ));
                }
                fs::hard_link(&src, &checked_dst)
                    .map_err(|e| io_err("hardlink", &checked_dst, e))?;
                Ok(CopyMethod::Reflink)
            }
        }
    }

    /// Enumerates canonical stored `.zst` blobs under `blobs/b3/<ab>/`, rejecting symlinks.
    pub fn list_blobs(&self) -> Result<Vec<BlobEntry>, CasError> {
        let base_rel = Path::new("blobs/b3");
        let base =
            checked_child(self.layout.root(), base_rel).map_err(|e| map_blob_io(base_rel, e))?;
        let mut out = Vec::new();
        for shard in fs::read_dir(&base).map_err(|e| io_err("read_dir", &base, e))? {
            let entry = shard.map_err(|e| io_err("entry", &base, e))?;
            let sp = entry.path();
            let sm = fs::symlink_metadata(&sp).map_err(|e| io_err("lstat", &sp, e))?;
            if sm.file_type().is_symlink() {
                return Err(CasError::SymlinkRejected(sp));
            }
            if !sm.is_dir() {
                continue;
            }
            let Ok(shard_name) = entry.file_name().into_string() else {
                continue;
            };
            if !is_shard_name(&shard_name) {
                continue;
            }
            for item in fs::read_dir(&sp).map_err(|e| io_err("read_dir", &sp, e))? {
                let p = item.map_err(|e| io_err("entry", &sp, e))?.path();
                let Some(meta) = regular_blob_meta(&p)? else {
                    continue;
                };
                if let Some(hex) = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".zst"))
                {
                    let Ok(digest) = CasDigest::parse_hex(hex) else {
                        continue;
                    };
                    if digest.shard_prefix() != shard_name {
                        continue;
                    }
                    out.push(to_entry(digest, &meta));
                }
            }
        }
        out.sort_by(|a, b| a.digest.cmp(&b.digest));
        Ok(out)
    }

    /// Returns compressed size and mtime metadata for `digest`, or `Ok(None)` if absent.
    pub fn blob_metadata(&self, digest: &CasDigest) -> Result<Option<BlobEntry>, CasError> {
        let path = self.confined_blob_path(digest)?;
        Ok(regular_blob_meta(&path)?.map(|m| to_entry(digest.clone(), &m)))
    }

    /// Deletes a stored blob file without following symlinks and syncs its shard directory.
    pub fn remove_blob(&self, digest: &CasDigest) -> Result<bool, CasError> {
        self.remove_blob_if_older_than(digest, u128::MAX)
    }

    /// Deletes a stored blob only if its mtime is `<= max_mtime_unix_ms`, re-checking under the
    /// cross-process store lock so GC cannot unlink a blob concurrently refreshed by `put`.
    pub fn remove_blob_if_older_than(
        &self,
        digest: &CasDigest,
        max_mtime_unix_ms: u128,
    ) -> Result<bool, CasError> {
        let _guard = self.lock_store()?;
        let path = self.confined_blob_path(digest)?;
        let Some(meta) = regular_blob_meta(&path)? else {
            return Ok(false);
        };
        if mtime_unix_ms(&meta) > max_mtime_unix_ms {
            return Ok(false);
        }
        fs::remove_file(&path).map_err(|e| io_err("unlink", &path, e))?;
        self.layout.sync_parent_dir(&shard_rel(digest))?;
        Ok(true)
    }

    fn lock_store(&self) -> Result<FileLockGuard, CasError> {
        let lock_path = self.layout.root().join(".cas.lock");
        acquire_exclusive_bounded(&lock_path, LOCK_TIMEOUT, LOCK_POLL_INTERVAL)
            .map_err(|e| map_blob_io(&lock_path, e))
    }

    fn try_refresh_existing(&self, rel: &Path, shard: &Path) -> Result<bool, CasError> {
        let _guard = self.lock_store()?;
        self.refresh_existing_locked(rel, shard)
    }

    fn refresh_existing_locked(&self, rel: &Path, shard: &Path) -> Result<bool, CasError> {
        match open_confined_regular_readonly(self.layout.root(), rel) {
            Ok(f) => {
                let existing_ms = f.metadata().ok().map_or(0, |m| mtime_unix_ms(&m));
                let now = self.clock.unix_epoch_ms();
                if now > existing_ms {
                    set_mtime(&f, now)?;
                }
                self.layout.sync_parent_dir(shard)?;
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(map_blob_io(rel, e)),
        }
    }

    fn confined_blob_path(&self, digest: &CasDigest) -> Result<PathBuf, CasError> {
        let rel = blob_rel(digest);
        checked_child(self.layout.root(), &rel).map_err(|e| map_blob_io(&rel, e))
    }

    fn open_temp(&self) -> Result<(PathBuf, File), CasError> {
        let name = format!(
            "blob-{}-{}.tmp",
            std::process::id(),
            TEMP_NONCE.fetch_add(1, Ordering::Relaxed)
        );
        self.layout.open_temp_file(&name)
    }
}

fn shard_rel(digest: &CasDigest) -> PathBuf {
    Path::new("blobs/b3").join(digest.shard_prefix())
}

fn blob_rel(digest: &CasDigest) -> PathBuf {
    shard_rel(digest).join(format!("{}.zst", digest.as_hex()))
}

fn is_shard_name(name: &str) -> bool {
    name.len() == 2
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn regular_blob_meta(path: &Path) -> Result<Option<fs::Metadata>, CasError> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Err(CasError::SymlinkRejected(path.to_path_buf())),
        Ok(m) if m.is_file() => Ok(Some(m)),
        Ok(_) => Err(CasError::InvalidInput(format!(
            "expected regular blob file at '{}'",
            path.display()
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_err("lstat", path, e)),
    }
}

fn mtime_unix_ms(meta: &fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis())
}

fn to_entry(digest: CasDigest, meta: &fs::Metadata) -> BlobEntry {
    BlobEntry {
        digest,
        compressed_len: meta.len(),
        mtime_unix_ms: mtime_unix_ms(meta),
    }
}

fn set_mode_0400(path: &Path) -> Result<(), CasError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o400))
            .map_err(|e| io_err("chmod 0400", path, e))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn set_mtime(file: &File, epoch_ms: u128) -> Result<(), CasError> {
    let millis = u64::try_from(epoch_ms).unwrap_or(u64::MAX);
    file.set_modified(UNIX_EPOCH + Duration::from_millis(millis))
        .map_err(|e| CasError::io("set blob mtime", e))
}

fn io_err(op: &str, path: &Path, err: io::Error) -> CasError {
    CasError::io(format!("{op} {}", path.display()), err)
}

fn map_blob_io(path: &Path, err: io::Error) -> CasError {
    if is_symlink_error(&err) || err.to_string().contains("symlink") {
        CasError::SymlinkRejected(path.to_path_buf())
    } else if err.kind() == io::ErrorKind::NotFound {
        CasError::NotFound(path.to_path_buf())
    } else {
        io_err("blob io", path, err)
    }
}
