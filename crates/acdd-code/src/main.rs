//! Standalone `acdd-code` binary entrypoint returning `std::process::ExitCode`.

mod cli;

use std::process::ExitCode;

fn main() -> ExitCode {
    cli::run_from_env()
}
