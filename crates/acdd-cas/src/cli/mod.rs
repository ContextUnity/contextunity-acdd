//! `clap` parser and command dispatcher for the standalone `acdd-cas` binary.

mod blob_stream;
mod output;
mod receipt_lease_gc;

use blob_stream::{CatArgs, MaterializeArgs, PutArgs, SealStreamArgs, TailLiveArgs};
use clap::{error::ErrorKind, Parser, Subcommand};
use output::{emit_error, CliContext, CliError, CliFormat};
use receipt_lease_gc::{GcArgs, LeaseCommand, PinCommand, ReceiptCommand, ShredArgs};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(name = "acdd-cas", version, about = "ACDD Content-Addressed Vault CLI")]
struct Cli {
    #[arg(long, global = true, default_value = ".acdd/cas")]
    root: PathBuf,
    #[arg(long, global = true, value_enum, default_value_t = CliFormat::Text)]
    format: CliFormat,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Put(PutArgs),
    Cat(CatArgs),
    Materialize(MaterializeArgs),
    SealStream(SealStreamArgs),
    TailLive(TailLiveArgs),
    Receipt {
        #[command(subcommand)]
        cmd: ReceiptCommand,
    },
    LeaseDir {
        #[command(subcommand)]
        cmd: LeaseCommand,
    },
    Pin {
        #[command(subcommand)]
        cmd: PinCommand,
    },
    Gc(GcArgs),
    Shred(ShredArgs),
}

pub(crate) fn run_from_env() -> ExitCode {
    let raw_args: Vec<OsString> = std::env::args_os().collect();
    let json_hint = wants_json(&raw_args);
    match Cli::try_parse_from(&raw_args) {
        Ok(cli) => {
            let format = cli.format;
            match dispatch(cli) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => emit_error(format, &err),
            }
        }
        Err(err) => match err.kind() {
            ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
                if let Err(print_err) = err.print() {
                    return emit_error(json_hint, &CliError::usage(print_err.to_string()));
                }
                ExitCode::SUCCESS
            }
            _ => emit_error(json_hint, &CliError::usage(err.to_string())),
        },
    }
}

fn wants_json(args: &[OsString]) -> CliFormat {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--format=json" {
            return CliFormat::Json;
        }
        if arg == "--format" && iter.next().is_some_and(|v| v == "json") {
            return CliFormat::Json;
        }
    }
    CliFormat::Text
}

fn dispatch(cli: Cli) -> Result<(), CliError> {
    let root = &cli.root;
    let ctx = CliContext::open(root)?;
    match cli.command {
        Command::Put(args) => blob_stream::run_put(&ctx, cli.format, args),
        Command::Cat(args) => blob_stream::run_cat(&ctx, args),
        Command::Materialize(args) => blob_stream::run_materialize(&ctx, cli.format, args),
        Command::SealStream(args) => blob_stream::run_seal_stream(&ctx, root, cli.format, args),
        Command::TailLive(args) => blob_stream::run_tail_live(root, cli.format, args),
        Command::Receipt { cmd } => receipt_lease_gc::run_receipt(&ctx, cli.format, cmd),
        Command::LeaseDir { cmd } => receipt_lease_gc::run_lease(&ctx, cli.format, cmd),
        Command::Pin { cmd } => receipt_lease_gc::run_pin(&ctx, cli.format, cmd),
        Command::Gc(args) => receipt_lease_gc::run_gc(&ctx, cli.format, args),
        Command::Shred(args) => receipt_lease_gc::run_shred(&ctx, cli.format, args),
    }
}
