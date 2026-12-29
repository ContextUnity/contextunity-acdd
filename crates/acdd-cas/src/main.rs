//! CLI entry point for `acdd-cas`.

#![forbid(unsafe_code)]

mod cli;

fn main() -> std::process::ExitCode {
    cli::run_from_env()
}
