//! `acdd-gw secret set|delete|check` and `acdd-gw run <runner> [-- args...]` subcommands.

use crate::config::GwConfig;
use crate::exec::spawn::{spawn_with_secrets, StdioMode};
use crate::secrets::{
    delete_keyring_secret, read_bounded_secret, set_keyring_secret, SecretBroker, MAX_SECRET_BYTES,
};
use acdd_core::errors::{AcddError, ErrorCode};
use clap::{Args, Subcommand};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Args)]
pub(super) struct SecretArgs {
    #[command(subcommand)]
    command: SecretCommand,
}

#[derive(Debug, Subcommand)]
enum SecretCommand {
    /// Store a secret in the OS keyring from bounded stdin.
    Set {
        #[arg(long)]
        service: String,
        #[arg(long)]
        account: String,
    },
    /// Delete a secret from the OS keyring.
    Delete {
        #[arg(long)]
        service: String,
        #[arg(long)]
        account: String,
    },
    /// Validate gw.yaml and verify every declared SecretRef resolves.
    Check {
        #[arg(long, default_value = "gw.yaml")]
        config: PathBuf,
    },
}

#[derive(Debug, Args)]
pub(super) struct RunArgs {
    #[arg(long, default_value = "gw.yaml")]
    config: PathBuf,
    runner: String,
    #[arg(last = true)]
    extra_args: Vec<String>,
}

pub(super) fn run_secret(args: SecretArgs) -> Result<(), AcddError> {
    match args.command {
        SecretCommand::Set { service, account } => {
            let secret = read_bounded_secret(std::io::stdin(), MAX_SECRET_BYTES)?;
            if secret.is_empty() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "stdin secret empty",
                ));
            }
            set_keyring_secret(&service, &account, secret)?;
            println!("stored keyring://{service}/{account}");
        }
        SecretCommand::Delete { service, account } => {
            delete_keyring_secret(&service, &account)?;
            println!("deleted keyring://{service}/{account}");
        }
        SecretCommand::Check { config } => {
            let cfg = GwConfig::load(&config)?;
            let broker = SecretBroker::from_env(cfg.gopass_allowed_prefix.clone());
            let map: BTreeMap<String, _> = cfg
                .all_secret_refs()
                .into_iter()
                .enumerate()
                .map(|(i, r)| (i.to_string(), r.clone()))
                .collect();
            let count = broker.resolve_map(&map)?.len();
            println!("ok: verified {count} secret refs");
        }
    }
    Ok(())
}

pub(super) fn run_runner(args: RunArgs) -> Result<ExitCode, AcddError> {
    let cfg = GwConfig::load(&args.config)?;
    let runner = cfg.runners.get(&args.runner).ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("unknown runner '{}'", args.runner),
        )
    })?;
    let broker = SecretBroker::from_env(cfg.gopass_allowed_prefix.clone());
    let resolved = broker.resolve_map(&runner.secrets)?;
    let mut full_args = runner.args.clone();
    full_args.extend(args.extra_args);
    let mut child =
        spawn_with_secrets(&runner.command, &full_args, &resolved, StdioMode::Inherited)?;
    drop(resolved);
    let status = child.wait().map_err(|e| {
        AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!("wait '{}': {e}", args.runner),
        )
    })?;
    let code = status.code().unwrap_or(1);
    Ok(ExitCode::from(
        u8::try_from(code.clamp(0, 255)).unwrap_or(1),
    ))
}
