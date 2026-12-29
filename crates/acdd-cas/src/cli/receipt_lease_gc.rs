//! Receipt, lease-dir, pin, GC, and shred CLI handlers.

use crate::cli::output::{
    emit, parse_digest, read_input_bounded, BoolOutput, CliContext, CliError, CliFormat,
    DigestOutput, GcOutput, LeaseAcquireOutput, LeaseReapOutput, PinListOutput, MAX_CLI_BLOB_BYTES,
};
use acdd_cas::{
    CasError, GateReceiptV1, GcEngine, GcPolicy, LeaseDir, LeaseId, LeaseMetadata, LeaseReaper,
    PinKind, ReceiptStore, ShredPolicy, TranscriptStreams, TranscriptTrack, GATE_RECEIPT_V1_SCHEMA,
};
use clap::{Args, Subcommand, ValueEnum};
use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub(crate) enum ReceiptCommand {
    Store {
        #[arg(long)]
        input: Option<PathBuf>,
    },
    Load {
        digest: String,
    },
    Tail {
        digest: String,
        #[arg(long, value_enum, default_value_t = TrackArg::Verify)]
        track: TrackArg,
        #[arg(long, default_value_t = 4)]
        max_chunks: usize,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum TrackArg {
    Verify,
    Raw,
    Compact,
}

#[derive(Debug, Subcommand)]
pub(crate) enum LeaseCommand {
    Acquire {
        #[arg(long, default_value_t = 60_000)]
        ttl_ms: u64,
        #[arg(long = "ref")]
        refs: Vec<String>,
    },
    Reap,
}

#[derive(Debug, Subcommand)]
pub(crate) enum PinCommand {
    Add {
        digest: String,
        #[arg(long, value_enum, default_value_t = PinKindArg::Blob)]
        kind: PinKindArg,
        #[arg(long)]
        label: Option<String>,
    },
    Unpin {
        digest: String,
    },
    List,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum PinKindArg {
    Blob,
    ReceiptManifest,
}

impl From<PinKindArg> for PinKind {
    fn from(k: PinKindArg) -> Self {
        match k {
            PinKindArg::Blob => Self::Blob,
            PinKindArg::ReceiptManifest => Self::ReceiptManifest,
        }
    }
}

const DEFAULT_GC_GRACE_TTL_MS: u64 = 60_000;

#[derive(Debug, Args)]
pub(crate) struct GcArgs {
    #[arg(long = "max-size", default_value_t = u64::MAX)]
    max_size_bytes: u64,
    #[arg(long, default_value_t = DEFAULT_GC_GRACE_TTL_MS)]
    grace_ttl_ms: u64,
    #[arg(long = "protect")]
    extra_protected: Vec<String>,
}

#[derive(Debug, Args)]
pub(crate) struct ShredArgs {
    digest: String,
    #[arg(long)]
    force: bool,
}

pub(crate) fn run_receipt(
    ctx: &CliContext,
    format: CliFormat,
    cmd: ReceiptCommand,
) -> Result<(), CliError> {
    let store = ReceiptStore::new(ctx.blob_store());
    match cmd {
        ReceiptCommand::Store { input } => {
            let bytes = read_input_bounded(input.as_deref(), MAX_CLI_BLOB_BYTES)?;
            let receipt = GateReceiptV1::from_json_bytes(&bytes)?;
            let digest = store.store_receipt(&receipt)?;
            let dto = DigestOutput {
                digest: digest.to_uri(),
                schema_version: GATE_RECEIPT_V1_SCHEMA,
            };
            emit(format, &dto, &dto.digest)
        }
        ReceiptCommand::Load { digest } => {
            let receipt = store.load_receipt(&parse_digest(&digest)?)?;
            let streams: &TranscriptStreams = &receipt.session_transcript_chunks;
            let text = format!(
                "{} raw_chunks={} compact_chunks={}",
                String::from_utf8_lossy(&receipt.to_json_bytes()?),
                streams.raw.len(),
                streams.compact.len()
            );
            emit(format, &receipt, &text)
        }
        ReceiptCommand::Tail {
            digest,
            track,
            max_chunks,
        } => {
            let receipt = store.load_receipt(&parse_digest(&digest)?)?;
            let bytes = match track {
                TrackArg::Verify => store.tail_verify_output(&receipt, max_chunks)?,
                TrackArg::Raw => {
                    store.tail_transcript(&receipt, TranscriptTrack::Raw, max_chunks)?
                }
                TrackArg::Compact => {
                    store.tail_transcript(&receipt, TranscriptTrack::Compact, max_chunks)?
                }
            };
            io::stdout()
                .lock()
                .write_all(&bytes)
                .map_err(|e| CliError::from(CasError::io("write stdout", e)))
        }
    }
}

pub(crate) fn run_lease(
    ctx: &CliContext,
    format: CliFormat,
    cmd: LeaseCommand,
) -> Result<(), CliError> {
    let layout = ctx.layout();
    let clk = ctx.clock();
    match cmd {
        LeaseCommand::Acquire { ttl_ms, refs } => {
            let digests = refs
                .iter()
                .map(|s| parse_digest(s))
                .collect::<Result<Vec<_>, _>>()?;
            let lease = LeaseDir::acquire(layout, clk, ttl_ms, digests)?;
            let id: &LeaseId = lease.lease_id();
            let meta: &LeaseMetadata = lease.metadata();
            let dto = LeaseAcquireOutput {
                lease_id: id.as_str().to_owned(),
                path: lease.path().display().to_string(),
                work_dir: lease.work_dir().display().to_string(),
                ttl_ms: meta.ttl_ms,
                created_at_ms: meta.created_at_ms,
            };
            emit(format, &dto, &dto.lease_id)
        }
        LeaseCommand::Reap => {
            let report = LeaseReaper::new(layout, clk).reap_expired()?;
            let dto = LeaseReapOutput::from(report);
            let text = format!(
                "inspected={} reclaimed={} active_skipped={} unexpired_skipped={}",
                dto.inspected, dto.reclaimed, dto.active_lock_skipped, dto.unexpired_skipped
            );
            emit(format, &dto, &text)
        }
    }
}

pub(crate) fn run_pin(
    ctx: &CliContext,
    format: CliFormat,
    cmd: PinCommand,
) -> Result<(), CliError> {
    let pins = ctx.pin_registry();
    match cmd {
        PinCommand::Add {
            digest,
            kind,
            label,
        } => {
            let entry = pins.pin(&parse_digest(&digest)?, kind.into(), label)?;
            emit(format, &entry, &entry.digest.to_uri())
        }
        PinCommand::Unpin { digest } => {
            let d = parse_digest(&digest)?;
            let changed = pins.unpin(&d)?;
            let dto = BoolOutput {
                digest: d.to_uri(),
                changed,
            };
            emit(format, &dto, &format!("{}: removed={changed}", dto.digest))
        }
        PinCommand::List => {
            let entries = pins.list()?;
            let dto = PinListOutput { pins: entries };
            let text = dto
                .pins
                .iter()
                .map(|p| p.digest.to_uri())
                .collect::<Vec<_>>()
                .join("\n");
            emit(format, &dto, &text)
        }
    }
}

fn build_gc_engine(ctx: &CliContext) -> GcEngine {
    let layout = ctx.layout();
    let clk = ctx.clock();
    let blobs = ctx.blob_store();
    let receipts = ReceiptStore::new(blobs.clone());
    let leases = LeaseReaper::new(layout.clone(), clk.clone());
    let pins = ctx.pin_registry();
    GcEngine::new(blobs, receipts, leases, pins, clk)
}

pub(crate) fn run_gc(ctx: &CliContext, format: CliFormat, args: GcArgs) -> Result<(), CliError> {
    let engine = build_gc_engine(ctx);
    let extra_protected: BTreeSet<_> = args
        .extra_protected
        .iter()
        .map(|s| parse_digest(s))
        .collect::<Result<_, _>>()?;
    let policy = GcPolicy {
        max_size_bytes: args.max_size_bytes,
        grace_ttl_ms: args.grace_ttl_ms,
        extra_protected,
    };
    let report = engine.collect_garbage(&policy)?;
    let dto = GcOutput::from(report);
    let text = format!(
        "scanned={} evicted={} bytes_before={} bytes_after={}",
        dto.scanned,
        dto.evicted.len(),
        dto.bytes_before,
        dto.bytes_after
    );
    emit(format, &dto, &text)
}

pub(crate) fn run_shred(
    ctx: &CliContext,
    format: CliFormat,
    args: ShredArgs,
) -> Result<(), CliError> {
    let engine = build_gc_engine(ctx);
    let digest = parse_digest(&args.digest)?;
    let policy = if args.force {
        ShredPolicy::Force
    } else {
        ShredPolicy::RespectPins
    };
    let removed = match engine.shred(&digest, policy) {
        Ok(b) => b,
        Err(CasError::InvalidInput(msg)) if msg.starts_with("blob is pinned:") => {
            return Err(CliError::pinned(&digest));
        }
        Err(err) => return Err(CliError::from(err)),
    };
    let dto = BoolOutput {
        digest: digest.to_uri(),
        changed: removed,
    };
    emit(format, &dto, &format!("{}: shredded={removed}", dto.digest))
}
