//! Single canonical file-admission owner shared by cold and delta scanning.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io::Read, path::Path};

use acdd_core::contracts::facts::{AdmissionSkipReason, FileRole, FileStatus};
use acdd_core::format::hash::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::models::FileEntry;

fn metadata_identity(metadata: &fs::Metadata) -> [u64; 3] {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        [
            metadata.dev(),
            metadata.ino(),
            metadata
                .ctime()
                .cast_unsigned()
                .wrapping_mul(1_000_000_000)
                .wrapping_add(metadata.ctime_nsec().cast_unsigned()),
        ]
    }
    #[cfg(not(unix))]
    {
        [0; 3]
    }
}

fn metadata_mtime_ns(metadata: &fs::Metadata) -> u128 {
    metadata
        .modified()
        .unwrap_or(SystemTime::UNIX_EPOCH)
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

pub(super) fn metadata_matches(
    metadata: &fs::Metadata,
    bytes: u64,
    mtime_ns: u128,
    identity: [u64; 3],
) -> bool {
    !metadata.file_type().is_symlink()
        && metadata.is_file()
        && bytes == metadata.len()
        && mtime_ns == metadata_mtime_ns(metadata)
        && identity == metadata_identity(metadata)
}

/// Metadata persisted for a workspace file skipped during scanner admission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedFile {
    pub path: String,
    pub bytes: u64,
    pub mtime_ns: u128,
    pub identity: [u64; 3],
    pub language: String,
    pub is_doc: bool,
    pub role: FileRole,
    pub reason: AdmissionSkipReason,
}

impl SkippedFile {
    pub const fn status(&self) -> FileStatus {
        self.reason.into_status()
    }
    pub fn same_observation(&self, other: &Self) -> bool {
        self.reason == other.reason
            && self.bytes == other.bytes
            && self.language == other.language
            && self.is_doc == other.is_doc
    }
}

/// Result of admitting one supported regular file candidate.
#[derive(Debug, Clone)]
pub enum AdmissionOutcome {
    Admit(FileEntry),
    Skip(SkippedFile),
}

struct CandidateMeta<'a> {
    path: &'a str,
    bytes: u64,
    mtime_ns: u128,
    identity: [u64; 3],
    language: &'a str,
    is_doc: bool,
}

impl CandidateMeta<'_> {
    fn into_skipped(self, reason: AdmissionSkipReason) -> SkippedFile {
        SkippedFile {
            path: self.path.to_owned(),
            bytes: self.bytes,
            mtime_ns: self.mtime_ns,
            identity: self.identity,
            language: self.language.to_owned(),
            is_doc: self.is_doc,
            role: acdd_core::file_roles::classify_path(self.path),
            reason,
        }
    }
}

fn admit_cold_metadata(meta: CandidateMeta<'_>, max_file_bytes: u64) -> Option<SkippedFile> {
    (meta.bytes > max_file_bytes).then(|| meta.into_skipped(AdmissionSkipReason::Oversized))
}

pub(super) type ColdMetaOutcome = Result<(u64, u128, [u64; 3]), SkippedFile>;

/// Metadata-only cold-build admission for a discovered path.
/// Returns `(bytes, mtime_ns, identity)` for admitted candidates or `Err(SkippedFile)` for skips.
pub(super) fn admit_cold_path(
    full_path: &Path,
    relative_path: &str,
    language: &str,
    is_doc: bool,
    max_file_bytes: u64,
) -> std::io::Result<Option<ColdMetaOutcome>> {
    let metadata = match fs::symlink_metadata(full_path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            return Ok(Some(Err(CandidateMeta {
                path: relative_path,
                bytes: 0,
                mtime_ns: 0,
                identity: [0; 3],
                language,
                is_doc,
            }
            .into_skipped(AdmissionSkipReason::Unreadable))));
        }
        Err(err) => return Err(err),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Ok(None);
    }
    let mtime_ns = metadata_mtime_ns(&metadata);
    let identity = metadata_identity(&metadata);
    if let Some(skip) = admit_cold_metadata(
        CandidateMeta {
            path: relative_path,
            bytes: metadata.len(),
            mtime_ns,
            identity,
            language,
            is_doc,
        },
        max_file_bytes,
    ) {
        return Ok(Some(Err(skip)));
    }
    Ok(Some(Ok((metadata.len(), mtime_ns, identity))))
}

/// Returns a cloned previous `FileEntry` when stat identity still matches the file on disk.
pub(super) fn admit_cached_entry(
    full_path: &Path,
    rel_path: &str,
    previous: &BTreeMap<&str, &FileEntry>,
) -> Option<FileEntry> {
    let old = previous.get(rel_path)?;
    let metadata = fs::symlink_metadata(full_path).ok()?;
    (metadata_matches(&metadata, old.bytes, old.mtime_ns, old.identity) && old.identity != [0; 3])
        .then(|| (*old).clone())
}

/// Shared confined open + bounded read + binary/unreadable classification result.
pub(crate) enum ClassifiedSource {
    Text { file: fs::File, bytes: Vec<u8> },
    Skip(AdmissionSkipReason),
}

/// Opens `path` confined (`O_NOFOLLOW`) and reads up to `max_file_bytes + 1` bytes.
/// Returns `Ok(None)` for symlinks/non-regular files and `Ok(Some(ClassifiedSource::Skip(_)))`
/// for permission-denied, oversized, or binary (NUL / invalid UTF-8) files.
pub(crate) fn read_classified_source(
    path: &Path,
    max_file_bytes: u64,
) -> std::io::Result<Option<ClassifiedSource>> {
    let Some(file) = open_confined_or_skip(path)? else {
        return Ok(None);
    };
    let file = match file {
        Ok(f) => f,
        Err(reason) => return Ok(Some(ClassifiedSource::Skip(reason))),
    };
    let metadata = match file.metadata() {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            return Ok(Some(ClassifiedSource::Skip(
                AdmissionSkipReason::Unreadable,
            )));
        }
        Err(err) => return Err(err),
    };
    if !metadata.is_file() {
        return Ok(None);
    }
    if metadata.len() > max_file_bytes {
        return Ok(Some(ClassifiedSource::Skip(AdmissionSkipReason::Oversized)));
    }
    read_and_classify_bytes(file, metadata.len(), max_file_bytes)
}

fn open_confined_or_skip(
    path: &Path,
) -> std::io::Result<Option<Result<fs::File, AdmissionSkipReason>>> {
    let (Some(parent), Some(file_name)) = (path.parent(), path.file_name()) else {
        return Ok(None);
    };
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    match acdd_core::fs::confined_io::open_confined(parent, Path::new(file_name), &mut opts) {
        Ok(file) => Ok(Some(Ok(file))),
        Err(err) if acdd_core::fs::confined_io::is_symlink_error(&err) => Ok(None),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            Ok(Some(Err(AdmissionSkipReason::Unreadable)))
        }
        Err(err) => Err(err),
    }
}

fn read_and_classify_bytes(
    file: fs::File,
    expected_len: u64,
    max_file_bytes: u64,
) -> std::io::Result<Option<ClassifiedSource>> {
    let mut bytes =
        Vec::with_capacity(usize::try_from(expected_len).map_or(64 * 1024, |n| n.min(64 * 1024)));
    match (&file)
        .take(max_file_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
    {
        Ok(_) => {}
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::InvalidData
            ) =>
        {
            return Ok(Some(ClassifiedSource::Skip(
                AdmissionSkipReason::Unreadable,
            )));
        }
        Err(err) => return Err(err),
    }
    if bytes.len() as u64 > max_file_bytes {
        return Ok(Some(ClassifiedSource::Skip(AdmissionSkipReason::Oversized)));
    }
    if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
        return Ok(Some(ClassifiedSource::Skip(AdmissionSkipReason::Binary)));
    }
    Ok(Some(ClassifiedSource::Text { file, bytes }))
}

/// Single canonical admission function for reading and classifying a workspace file.
pub(crate) fn admit_file(
    path: &Path,
    relative: String,
    max_file_bytes: u64,
) -> std::io::Result<Option<AdmissionOutcome>> {
    let Some((language, is_doc)) = super::walk::language(path) else {
        return Ok(None);
    };
    match read_classified_source(path, max_file_bytes)? {
        None => Ok(None),
        Some(ClassifiedSource::Skip(reason)) => {
            let meta = fs::symlink_metadata(path).ok();
            let (bytes, mtime_ns, identity) = meta.as_ref().map_or((0, 0, [0; 3]), |m| {
                (m.len(), metadata_mtime_ns(m), metadata_identity(m))
            });
            Ok(Some(AdmissionOutcome::Skip(
                CandidateMeta {
                    path: &relative,
                    bytes,
                    mtime_ns,
                    identity,
                    language,
                    is_doc,
                }
                .into_skipped(reason),
            )))
        }
        Some(ClassifiedSource::Text { file, bytes }) => {
            let metadata = file.metadata()?;
            let actual_bytes = bytes.len() as u64;
            let (mtime_ns, identity) = (metadata_mtime_ns(&metadata), metadata_identity(&metadata));
            let role = acdd_core::file_roles::classify_path(&relative);
            Ok(Some(AdmissionOutcome::Admit(FileEntry {
                path: relative,
                digest: sha256_hex(&bytes),
                bytes: actual_bytes,
                mtime_ns,
                identity,
                language: language.to_owned(),
                is_doc,
                role,
            })))
        }
    }
}

/// Builds the canonical watched-path set covering admitted entries, skipped rows, and extras.
pub fn watched_paths(
    entries: &[FileEntry],
    skipped: &[SkippedFile],
    extra: impl IntoIterator<Item = String>,
) -> BTreeSet<String> {
    entries
        .iter()
        .map(|e| e.path.clone())
        .chain(skipped.iter().map(|s| s.path.clone()))
        .chain(extra)
        .collect()
}

/// Computes all paths whose admitted or skipped inventory state changed between snapshots.
pub fn diff_inventory_paths<'a>(
    previous_entries: &'a [FileEntry],
    previous_skipped: &'a [SkippedFile],
    current_entries: &'a [FileEntry],
    current_skipped: &'a [SkippedFile],
    include_role: bool,
) -> BTreeSet<&'a str> {
    let prev_a: BTreeMap<_, _> = previous_entries
        .iter()
        .map(|e| (e.path.as_str(), e))
        .collect();
    let curr_a: BTreeMap<_, _> = current_entries
        .iter()
        .map(|e| (e.path.as_str(), e))
        .collect();
    let prev_s: BTreeMap<_, _> = previous_skipped
        .iter()
        .map(|s| (s.path.as_str(), s))
        .collect();
    let curr_s: BTreeMap<_, _> = current_skipped
        .iter()
        .map(|s| (s.path.as_str(), s))
        .collect();
    let mut changed = BTreeSet::new();
    for path in prev_a.keys().chain(curr_a.keys()) {
        let same = matches!((prev_a.get(*path), curr_a.get(*path)), (Some(o), Some(n))
            if o.digest == n.digest && o.language == n.language && o.is_doc == n.is_doc && (!include_role || o.role == n.role));
        if !same {
            changed.insert(*path);
        }
    }
    for path in prev_s.keys().chain(curr_s.keys()) {
        if !matches!((prev_s.get(*path), curr_s.get(*path)), (Some(o), Some(n)) if o.same_observation(n))
        {
            changed.insert(*path);
        }
    }
    changed
}
