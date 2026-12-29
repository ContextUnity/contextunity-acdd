//! Deterministic 64-256 KiB chunked stream sealer and `live.log` hot tailer.

use crate::blob::BlobStore;
use crate::digest::{CasContentClass, CasDigest, ScrubberVersion};
use crate::error::CasError;
use crate::scrub::StreamScrubber;
use acdd_core::fs::confined_io::{
    checked_child, is_symlink_error, open_confined, open_confined_regular_readonly,
};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const MIN_CHUNK_BYTES: usize = 64 * 1024;
const MAX_CHUNK_BYTES: usize = 256 * 1024;

/// Stream transcript track classification recorded on [`SealedStream`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamMode {
    Raw,
    Compact,
}

/// Sealed manifest summary for a scrubbed chunked stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedStream {
    pub mode: StreamMode,
    pub scrubber_version: ScrubberVersion,
    pub chunks: Vec<CasDigest>,
    pub total_bytes: u64,
}

/// Continuously scrubs stream bytes before deterministic chunking and BLAKE3+Zstd storage.
pub struct StreamSealer<'a> {
    blobs: &'a BlobStore,
    mode: StreamMode,
    scrubber: StreamScrubber,
    scrubbed: Vec<u8>,
    live_log: Option<File>,
    chunks: Vec<CasDigest>,
    total_bytes: u64,
}

impl<'a> StreamSealer<'a> {
    /// Creates a new sealer piping continuously through [`StreamScrubber`] into `blobs`,
    /// optionally attaching a confined `0600` append-mode `live.log` receiving scrubbed bytes only.
    pub fn new(
        blobs: &'a BlobStore,
        mode: StreamMode,
        live_log: Option<(&Path, &Path)>,
    ) -> Result<Self, CasError> {
        let live_log = match live_log {
            Some((root, relative)) => {
                let mut opts = OpenOptions::new();
                opts.create(true).append(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(0o600);
                }
                Some(
                    open_confined(root, relative, &mut opts)
                        .map_err(|err| map_stream_io_err(relative, err))?,
                )
            }
            None => None,
        };
        Ok(Self {
            blobs,
            mode,
            scrubber: StreamScrubber::new(),
            scrubbed: Vec::new(),
            live_log,
            chunks: Vec::new(),
            total_bytes: 0,
        })
    }

    /// Feeds raw bytes into the continuous scrubber, updates `live.log`, and seals full chunks.
    pub fn push(&mut self, input: &[u8]) -> Result<(), CasError> {
        for slice in input.chunks(MIN_CHUNK_BYTES) {
            let prev = self.scrubbed.len();
            self.scrubber.scrub_chunk(slice, &mut self.scrubbed);
            flush_live_log(self.live_log.as_mut(), &self.scrubbed[prev..])?;
            seal_chunks(
                self.blobs,
                &mut self.scrubbed,
                &mut self.chunks,
                &mut self.total_bytes,
                false,
            )?;
        }
        Ok(())
    }

    /// Flushes any buffered scrubber tail, updates `live.log`, and seals final chunks.
    pub fn finish(self) -> Result<SealedStream, CasError> {
        let version = self.scrubber.version().clone();
        let prev = self.scrubbed.len();
        let Self {
            blobs,
            mode,
            scrubber,
            mut scrubbed,
            mut live_log,
            mut chunks,
            mut total_bytes,
        } = self;
        scrubber.finish(&mut scrubbed);
        flush_live_log(live_log.as_mut(), &scrubbed[prev..])?;
        if let Some(mut file) = live_log.take() {
            file.flush()
                .map_err(|e| CasError::io("flush live.log", e))?;
        }
        seal_chunks(blobs, &mut scrubbed, &mut chunks, &mut total_bytes, true)?;
        Ok(SealedStream {
            mode,
            scrubber_version: version,
            chunks,
            total_bytes,
        })
    }
}

fn seal_chunks(
    blobs: &BlobStore,
    scrubbed: &mut Vec<u8>,
    chunks: &mut Vec<CasDigest>,
    total_bytes: &mut u64,
    eof: bool,
) -> Result<(), CasError> {
    while let Some(len) = next_chunk_len(scrubbed, eof) {
        let (digest, _) = blobs.put(CasContentClass::Stream, &scrubbed[..len])?;
        *total_bytes = total_bytes.saturating_add(len as u64);
        chunks.push(digest);
        scrubbed.drain(..len);
    }
    Ok(())
}

/// Incremental, confinement-checked reader for a concurrently growing `live.log`.
pub struct LiveLogTailer {
    root: PathBuf,
    relative: PathBuf,
    offset: u64,
}

impl LiveLogTailer {
    /// Opens a tailer pinned to `relative` beneath `root`, rejecting symlinks and escapes.
    pub fn open(root: &Path, relative: &Path) -> Result<Self, CasError> {
        let _ = checked_child(root, relative).map_err(|err| map_stream_io_err(relative, err))?;
        if std::fs::symlink_metadata(root.join(relative)).is_ok_and(|m| m.file_type().is_symlink())
        {
            return Err(CasError::SymlinkRejected(relative.to_path_buf()));
        }
        Ok(Self {
            root: root.to_path_buf(),
            relative: relative.to_path_buf(),
            offset: 0,
        })
    }

    /// Reads up to `max_bytes` appended since the previous call, returning empty at EOF or zero cap.
    pub fn read_available(&mut self, max_bytes: usize) -> Result<Vec<u8>, CasError> {
        if max_bytes == 0 {
            return Ok(Vec::new());
        }
        let mut file = open_confined_regular_readonly(&self.root, &self.relative)
            .map_err(|err| map_stream_io_err(&self.relative, err))?;
        let len = file
            .metadata()
            .map_err(|e| CasError::io("stat live.log", e))?
            .len();
        if len <= self.offset {
            return Ok(Vec::new());
        }
        file.seek(SeekFrom::Start(self.offset))
            .map_err(|e| CasError::io("seek live.log", e))?;
        let cap = usize::try_from((len - self.offset).min(max_bytes as u64)).unwrap_or(max_bytes);
        let mut out = Vec::with_capacity(cap);
        file.take(max_bytes as u64)
            .read_to_end(&mut out)
            .map_err(|e| CasError::io("read live.log", e))?;
        self.offset = self.offset.saturating_add(out.len() as u64);
        Ok(out)
    }

    /// Returns the monotonic byte offset consumed so far.
    pub fn offset(&self) -> u64 {
        self.offset
    }
}

/// Materializes strictly the trailing `max_chunks` blobs without reading leading chunks.
pub fn materialize_tail_chunks(
    blobs: &BlobStore,
    chunks: &[CasDigest],
    max_chunks: usize,
) -> Result<Vec<u8>, CasError> {
    if max_chunks == 0 || chunks.is_empty() {
        return Ok(Vec::new());
    }
    let start = chunks.len().saturating_sub(max_chunks);
    chunks[start..].iter().try_fold(Vec::new(), |mut acc, d| {
        acc.extend_from_slice(&blobs.cat(d)?);
        Ok(acc)
    })
}

fn flush_live_log(live_log: Option<&mut File>, bytes: &[u8]) -> Result<(), CasError> {
    if let Some(file) = live_log.filter(|_| !bytes.is_empty()) {
        file.write_all(bytes)
            .map_err(|e| CasError::io("append live.log", e))?;
    }
    Ok(())
}

fn next_chunk_len(buf: &[u8], eof: bool) -> Option<usize> {
    if buf.is_empty() {
        return None;
    }
    if buf.len() < MIN_CHUNK_BYTES {
        return eof.then_some(buf.len());
    }
    let window = buf.len().min(MAX_CHUNK_BYTES);
    if let Some(rel) = buf[MIN_CHUNK_BYTES - 1..window]
        .iter()
        .position(|&b| b == b'\n')
    {
        return Some(MIN_CHUNK_BYTES + rel);
    }
    if eof {
        return (buf.len() <= MAX_CHUNK_BYTES)
            .then_some(buf.len())
            .or_else(|| utf8_forced_cut(buf, MAX_CHUNK_BYTES, true));
    }
    if buf.len() < MAX_CHUNK_BYTES {
        return None;
    }
    utf8_forced_cut(buf, MAX_CHUNK_BYTES, false)
}

fn utf8_forced_cut(buf: &[u8], limit: usize, eof: bool) -> Option<usize> {
    for back in 1..=3.min(limit) {
        let start = limit - back;
        let seq_len = match buf[start] {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => continue,
        };
        if back < seq_len {
            let end = start + seq_len;
            if end <= buf.len() {
                if std::str::from_utf8(&buf[start..end]).is_ok() {
                    return Some(start);
                }
            } else if !eof && buf[start + 1..].iter().all(|&b| (b & 0xC0) == 0x80) {
                return None;
            }
        }
    }
    Some(limit)
}

fn map_stream_io_err(path: &Path, err: io::Error) -> CasError {
    if is_symlink_error(&err) || err.to_string().contains("symlink") {
        CasError::SymlinkRejected(path.to_path_buf())
    } else if err.kind() == io::ErrorKind::NotFound {
        CasError::NotFound(path.to_path_buf())
    } else if err.kind() == io::ErrorKind::InvalidInput {
        CasError::InvalidInput(err.to_string())
    } else {
        CasError::io(format!("confined op {}", path.display()), err)
    }
}
