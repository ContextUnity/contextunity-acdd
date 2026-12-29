//! Typed output formats, shared CLI helpers, DTOs, and error envelopes for `acdd-cas`.

use acdd_cas::{
    BlobStore, CasDigest, CasError, CasLayout, GcReport, LeaseReapReport, PinEntry, PutOutcome,
    ScrubberVersion, SealedStream, StreamMode,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_dirs::check_ancestors_no_symlinks;
use acdd_core::fs::confined_io::{is_symlink_error, open_confined_regular_readonly};
use acdd_core::platform::clock::{Clock, SystemClock};
use clap::ValueEnum;
use serde::Serialize;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

pub(crate) const MAX_CLI_BLOB_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub(crate) enum CliFormat {
    #[default]
    Text,
    Json,
}

#[derive(Debug)]
pub(crate) struct CliError {
    pub(crate) code: ErrorCode,
    pub(crate) diag: String,
    pub(crate) message: String,
    pub(crate) hint: &'static str,
}

impl CliError {
    pub(crate) fn pinned(digest: &CasDigest) -> Self {
        Self {
            code: ErrorCode::OutOfScopeChanges,
            diag: "CAS_BLOB_PINNED".into(),
            message: format!("blob is pinned: {digest}; pass --force to shred"),
            hint: "pass --force to shred a pinned blob",
        }
    }

    pub(crate) fn usage(message: String) -> Self {
        Self {
            code: ErrorCode::WorkflowSchemaInvalid,
            diag: "CAS_CLI_USAGE".into(),
            message,
            hint: "run acdd-cas --help for usage",
        }
    }

    pub(crate) fn exit_code(&self) -> ExitCode {
        ExitCode::from(u8::try_from(self.code.exit_code()).unwrap_or(1))
    }
}

impl From<CasError> for CliError {
    fn from(err: CasError) -> Self {
        let acdd = AcddError::from(err);
        Self {
            code: acdd.code,
            diag: acdd.diag_code.unwrap_or_else(|| "CAS_ERROR".into()),
            message: acdd.message,
            hint: "check input paths, digests, and CAS root",
        }
    }
}

#[derive(Serialize)]
struct ErrorEnvelope<'a> {
    error_code: &'a str,
    exit_code: i32,
    message: &'a str,
    hint: &'a str,
}

#[derive(Serialize)]
pub(crate) struct PutOutput {
    pub(crate) digest: String,
    pub(crate) outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) compressed_len: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) scrubber_version: Option<&'static str>,
}

impl PutOutput {
    pub(crate) fn new(
        digest: CasDigest,
        outcome: PutOutcome,
        compressed_len: Option<u64>,
        scrubber_version: Option<&'static str>,
    ) -> Self {
        let label = match outcome {
            PutOutcome::Stored => "stored",
            PutOutcome::Deduplicated => "deduplicated",
        };
        Self {
            digest: digest.to_uri(),
            outcome: label,
            compressed_len,
            scrubber_version,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct MaterializeOutput {
    pub(crate) digest: String,
    pub(crate) destination: String,
    pub(crate) method: String,
}

#[derive(Serialize)]
pub(crate) struct LiveTailOutput {
    pub(crate) path: String,
    pub(crate) offset: u64,
    pub(crate) bytes_read: usize,
    pub(crate) content_utf8: String,
}

#[derive(Serialize)]
pub(crate) struct SealStreamOutput {
    pub(crate) mode: &'static str,
    pub(crate) scrubber_version: ScrubberVersion,
    pub(crate) chunks: Vec<String>,
    pub(crate) total_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tail_utf8: Option<String>,
}

impl SealStreamOutput {
    pub(crate) fn new(sealed: SealedStream, tail: Option<Vec<u8>>) -> Self {
        let mode = match sealed.mode {
            StreamMode::Raw => "raw",
            StreamMode::Compact => "compact",
        };
        Self {
            mode,
            scrubber_version: sealed.scrubber_version,
            chunks: sealed.chunks.iter().map(CasDigest::to_uri).collect(),
            total_bytes: sealed.total_bytes,
            tail_utf8: tail.map(|b| String::from_utf8_lossy(&b).into_owned()),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct DigestOutput {
    pub(crate) digest: String,
    pub(crate) schema_version: &'static str,
}

#[derive(Serialize)]
pub(crate) struct LeaseAcquireOutput {
    pub(crate) lease_id: String,
    pub(crate) path: String,
    pub(crate) work_dir: String,
    pub(crate) ttl_ms: u64,
    pub(crate) created_at_ms: u128,
}

#[derive(Serialize)]
pub(crate) struct LeaseReapOutput {
    pub(crate) inspected: usize,
    pub(crate) reclaimed: usize,
    pub(crate) active_lock_skipped: usize,
    pub(crate) unexpired_skipped: usize,
}

impl From<LeaseReapReport> for LeaseReapOutput {
    fn from(r: LeaseReapReport) -> Self {
        Self {
            inspected: r.inspected,
            reclaimed: r.reclaimed,
            active_lock_skipped: r.active_lock_skipped,
            unexpired_skipped: r.unexpired_skipped,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct PinListOutput {
    pub(crate) pins: Vec<PinEntry>,
}

#[derive(Serialize)]
pub(crate) struct BoolOutput {
    pub(crate) digest: String,
    pub(crate) changed: bool,
}

#[derive(Serialize)]
pub(crate) struct GcOutput {
    pub(crate) scanned: usize,
    pub(crate) bytes_before: u64,
    pub(crate) bytes_after: u64,
    pub(crate) evicted: Vec<String>,
    pub(crate) protected_pinned: usize,
    pub(crate) protected_leased: usize,
    pub(crate) protected_extra: usize,
    pub(crate) protected_grace: usize,
}

impl From<GcReport> for GcOutput {
    fn from(r: GcReport) -> Self {
        Self {
            scanned: r.scanned,
            bytes_before: r.bytes_before,
            bytes_after: r.bytes_after,
            evicted: r.evicted.iter().map(CasDigest::to_uri).collect(),
            protected_pinned: r.protected_pinned,
            protected_leased: r.protected_leased,
            protected_extra: r.protected_extra,
            protected_grace: r.protected_grace,
        }
    }
}

pub(crate) struct CliContext {
    layout: CasLayout,
    clock: Arc<dyn Clock>,
}

impl CliContext {
    pub(crate) fn open(root: &Path) -> Result<Self, CliError> {
        Ok(Self {
            layout: CasLayout::open(root).map_err(CliError::from)?,
            clock: Arc::new(SystemClock),
        })
    }

    pub(crate) fn layout(&self) -> CasLayout {
        self.layout.clone()
    }

    pub(crate) fn clock(&self) -> Arc<dyn Clock> {
        self.clock.clone()
    }

    pub(crate) fn blob_store(&self) -> BlobStore {
        BlobStore::open(self.layout.clone(), self.clock.clone())
    }

    pub(crate) fn pin_registry(&self) -> acdd_cas::PinRegistry {
        acdd_cas::PinRegistry::new(self.layout.clone(), self.clock.clone())
    }
}

pub(crate) fn parse_digest(raw: &str) -> Result<CasDigest, CliError> {
    if raw.starts_with("cas://") {
        CasDigest::parse_uri(raw)
    } else {
        CasDigest::parse_hex(raw)
    }
    .map_err(CliError::from)
}

pub(crate) fn read_input_bounded(path: Option<&Path>, max_bytes: u64) -> Result<Vec<u8>, CliError> {
    let limit = max_bytes.min(MAX_CLI_BLOB_BYTES);
    match path {
        Some(p) => read_file_confined(p, limit).map_err(CliError::from),
        None => read_reader_bounded(io::stdin().lock(), limit, "stdin").map_err(CliError::from),
    }
}

fn read_file_confined(path: &Path, max: u64) -> Result<Vec<u8>, CasError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| CasError::InvalidInput(format!("invalid input path: {}", path.display())))?;
    check_ancestors_no_symlinks(parent, Path::new(name)).map_err(|e| map_cli_io_err(path, e))?;
    let file = open_confined_regular_readonly(parent, Path::new(name))
        .map_err(|e| map_cli_io_err(path, e))?;
    read_reader_bounded(file, max, &path.display().to_string())
}

fn read_reader_bounded(reader: impl Read, max: u64, label: &str) -> Result<Vec<u8>, CasError> {
    let mut buf = Vec::new();
    reader
        .take(max.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| CasError::io(format!("read {label}"), e))?;
    let actual = buf.len() as u64;
    if actual > max {
        return Err(CasError::SizeLimitExceeded { actual, max });
    }
    Ok(buf)
}

fn map_cli_io_err(path: &Path, err: io::Error) -> CasError {
    if is_symlink_error(&err) {
        CasError::SymlinkRejected(path.to_path_buf())
    } else if err.kind() == io::ErrorKind::NotFound {
        CasError::NotFound(path.to_path_buf())
    } else {
        CasError::io(format!("open {}", path.display()), err)
    }
}

pub(crate) fn emit<T: Serialize>(format: CliFormat, value: &T, text: &str) -> Result<(), CliError> {
    let mut out = io::stdout().lock();
    let res = match format {
        CliFormat::Json => serde_json::to_writer_pretty(&mut out, value)
            .map_err(|e| CasError::io("serialize json output", io::Error::other(e)))
            .and_then(|()| writeln!(out).map_err(|e| CasError::io("write stdout", e))),
        CliFormat::Text => writeln!(out, "{text}").map_err(|e| CasError::io("write stdout", e)),
    };
    res.map_err(CliError::from)
}

pub(crate) fn emit_error(format: CliFormat, err: &CliError) -> ExitCode {
    let mut stderr = io::stderr().lock();
    #[expect(
        clippy::let_underscore_must_use,
        reason = "stderr is the last-resort sink"
    )]
    match format {
        CliFormat::Json => {
            let env = ErrorEnvelope {
                error_code: &err.diag,
                exit_code: err.code.exit_code(),
                message: &err.message,
                hint: err.hint,
            };
            if let Ok(line) = serde_json::to_string(&env) {
                let _ = writeln!(stderr, "{line}");
            }
        }
        CliFormat::Text => {
            let _ = writeln!(stderr, "error[{}]: {}", err.diag, err.message);
        }
    }
    err.exit_code()
}
