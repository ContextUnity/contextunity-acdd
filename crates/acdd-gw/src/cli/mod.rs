//! Top-level clap CLI router for `acdd-gw`.

mod exec;
mod guard;
mod mcp;
mod sandbox;
mod secret;
mod serve;

use clap::{Parser, Subcommand};
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "acdd-gw",
    version,
    about = "Sandboxed execution gateway for ACDD"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Inspect host kernel sandbox isolation capabilities.
    Sandbox(sandbox::SandboxArgs),
    /// Scan working-tree and control-plane diffs for guard hazards.
    Guard(guard::GuardArgs),
    /// Execute a command inside the configured process sandbox.
    Exec(exec::ExecArgs),
    /// Manage OS keyring secrets and validate gw.yaml SecretRef handles.
    Secret(secret::SecretArgs),
    /// Execute a configured gw.yaml runner with per-child SecretRef injection.
    Run(secret::RunArgs),
    /// Run the local NDJSON stdio channel supervisor daemon.
    Serve(serve::ServeArgs),
    /// Run a filtered stdio MCP proxy exposing only selected gw.yaml tool_packs.
    Mcp(mcp::McpArgs),
}

/// Parse process arguments, execute the selected command, and return a drop-safe exit code.
pub fn run_from_env() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Sandbox(args) => sandbox::run_sandbox(args).map(|()| ExitCode::SUCCESS),
        Command::Guard(args) => guard::run_guard(args).map(|()| ExitCode::SUCCESS),
        Command::Exec(args) => exec::run_exec(args),
        Command::Secret(args) => secret::run_secret(args).map(|()| ExitCode::SUCCESS),
        Command::Run(args) => secret::run_runner(args),
        Command::Serve(args) => serve::run_serve(args).map(|()| ExitCode::SUCCESS),
        Command::Mcp(args) => mcp::run_mcp(args).map(|()| ExitCode::SUCCESS),
    };
    match result {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(2)
        }
    }
}
