//! Blob and chunked-stream CLI handlers (`put`, `cat`, `materialize`, `seal-stream`, `tail-live`).

use crate::cli::output::{
    emit, parse_digest, read_input_bounded, CliContext, CliError, CliFormat, LiveTailOutput,
    MaterializeOutput, PutOutput, SealStreamOutput, MAX_CLI_BLOB_BYTES,
};
use acdd_cas::{
    materialize_tail_chunks, BlobEntry, CasContentClass, LiveLogTailer, MaterializeMode,
    StreamMode, StreamScrubber, StreamSealer, CURRENT_SCRUBBER_VERSION,
};
use clap::{Args, ValueEnum};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum ClassArg {
    Stream,
    Opaque,
}

impl From<ClassArg> for CasContentClass {
    fn from(c: ClassArg) -> Self {
        match c {
            ClassArg::Stream => Self::Stream,
            ClassArg::Opaque => Self::Opaque,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum ModeArg {
    Isolated,
    ReadonlyHardlink,
}

impl From<ModeArg> for MaterializeMode {
    fn from(m: ModeArg) -> Self {
        match m {
            ModeArg::Isolated => Self::Isolated,
            ModeArg::ReadonlyHardlink => Self::ReadOnlyHardlink,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum StreamModeArg {
    Raw,
    Compact,
}

impl From<StreamModeArg> for StreamMode {
    fn from(m: StreamModeArg) -> Self {
        match m {
            StreamModeArg::Raw => Self::Raw,
            StreamModeArg::Compact => Self::Compact,
        }
    }
}

#[derive(Debug, Args)]
pub(crate) struct PutArgs {
    #[arg(long, value_enum, default_value_t = ClassArg::Opaque)]
    class: ClassArg,
    #[arg(long)]
    input: Option<PathBuf>,
    #[arg(long, default_value_t = MAX_CLI_BLOB_BYTES)]
    max_bytes: u64,
}

#[derive(Debug, Args)]
pub(crate) struct CatArgs {
    digest: String,
}

#[derive(Debug, Args)]
pub(crate) struct MaterializeArgs {
    digest: String,
    #[arg(long)]
    dst: PathBuf,
    #[arg(long, value_enum, default_value_t = ModeArg::Isolated)]
    mode: ModeArg,
}

#[derive(Debug, Args)]
pub(crate) struct SealStreamArgs {
    #[arg(long, value_enum, default_value_t = StreamModeArg::Raw)]
    mode: StreamModeArg,
    #[arg(long)]
    input: Option<PathBuf>,
    #[arg(long)]
    live_log: Option<PathBuf>,
    #[arg(long)]
    tail_chunks: Option<usize>,
    #[arg(long, default_value_t = MAX_CLI_BLOB_BYTES)]
    max_bytes: u64,
}

const DEFAULT_LIVE_TAIL_MAX_BYTES: u64 = 262_144;

#[derive(Debug, Args)]
pub(crate) struct TailLiveArgs {
    path: PathBuf,
    #[arg(long, default_value_t = DEFAULT_LIVE_TAIL_MAX_BYTES)]
    max_bytes: u64,
}

pub(crate) fn run_put(ctx: &CliContext, format: CliFormat, args: PutArgs) -> Result<(), CliError> {
    let store = ctx.blob_store();
    let data = read_input_bounded(args.input.as_deref(), args.max_bytes)?;
    let class: CasContentClass = args.class.into();
    let ((digest, outcome), scrubber_version) = match class {
        CasContentClass::Opaque => (store.put(class, &data)?, None),
        CasContentClass::Stream => {
            let mut scrubber = StreamScrubber::new();
            let mut scrubbed = Vec::with_capacity(data.len());
            scrubber.scrub_chunk(&data, &mut scrubbed);
            scrubber.finish(&mut scrubbed);
            (store.put(class, &scrubbed)?, Some(CURRENT_SCRUBBER_VERSION))
        }
    };
    let entry: Option<BlobEntry> = store.blob_metadata(&digest)?;
    let dto = PutOutput::new(
        digest,
        outcome,
        entry.map(|e| e.compressed_len),
        scrubber_version,
    );
    emit(format, &dto, &dto.digest)
}

pub(crate) fn run_cat(ctx: &CliContext, args: CatArgs) -> Result<(), CliError> {
    let store = ctx.blob_store();
    let digest = parse_digest(&args.digest)?;
    let bytes = store.cat(&digest)?;
    io::stdout()
        .lock()
        .write_all(&bytes)
        .map_err(|e| CliError::from(acdd_cas::CasError::io("write stdout", e)))
}

pub(crate) fn run_materialize(
    ctx: &CliContext,
    format: CliFormat,
    args: MaterializeArgs,
) -> Result<(), CliError> {
    let store = ctx.blob_store();
    let digest = parse_digest(&args.digest)?;
    let method = store.materialize(&digest, &args.dst, args.mode.into())?;
    let dto = MaterializeOutput {
        digest: digest.to_uri(),
        destination: args.dst.display().to_string(),
        method: format!("{method:?}"),
    };
    emit(
        format,
        &dto,
        &format!("{} -> {} ({})", dto.digest, dto.destination, dto.method),
    )
}

pub(crate) fn run_seal_stream(
    ctx: &CliContext,
    root: &Path,
    format: CliFormat,
    args: SealStreamArgs,
) -> Result<(), CliError> {
    let store = ctx.blob_store();
    let data = read_input_bounded(args.input.as_deref(), args.max_bytes)?;
    let live_rel = args.live_log.as_deref();
    let live_pair = live_rel.map(|rel| (root, rel));
    let mut sealer = StreamSealer::new(&store, args.mode.into(), live_pair)?;
    sealer.push(&data)?;
    let sealed = sealer.finish()?;
    let tail = match args.tail_chunks {
        Some(n) => Some(materialize_tail_chunks(&store, &sealed.chunks, n)?),
        None => None,
    };
    let dto = SealStreamOutput::new(sealed, tail);
    let text = format!(
        "scrubber={} total_bytes={} chunks={}",
        dto.scrubber_version,
        dto.total_bytes,
        dto.chunks.len()
    );
    emit(format, &dto, &text)
}

pub(crate) fn run_tail_live(
    root: &Path,
    format: CliFormat,
    args: TailLiveArgs,
) -> Result<(), CliError> {
    let mut tailer = LiveLogTailer::open(root, &args.path)?;
    let max_bytes = usize::try_from(args.max_bytes.min(MAX_CLI_BLOB_BYTES)).unwrap_or(usize::MAX);
    let bytes = tailer.read_available(max_bytes)?;
    match format {
        CliFormat::Text => io::stdout()
            .lock()
            .write_all(&bytes)
            .map_err(|e| CliError::from(acdd_cas::CasError::io("write stdout", e))),
        CliFormat::Json => {
            let dto = LiveTailOutput {
                path: args.path.display().to_string(),
                offset: tailer.offset(),
                bytes_read: bytes.len(),
                content_utf8: String::from_utf8_lossy(&bytes).into_owned(),
            };
            emit(CliFormat::Json, &dto, "")
        }
    }
}
