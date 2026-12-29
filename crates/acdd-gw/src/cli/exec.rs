//! Initial `acdd-gw exec --oneshot` CLI shell wired to guard PDP and `SandboxProvider`.

use crate::sandbox::{
    default_sandbox_provider, scrub_env, SandboxCommand, SandboxEnforcement, SandboxPolicy,
};
use acdd_core::contracts::guard::{
    evaluate_guard, GuardEffect, GuardPolicy, GuardRequest, GuardVerdict, TaintClass,
};
use acdd_core::errors::{AcddError, ErrorCode};
use clap::Args;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::str::FromStr;

#[derive(Debug, Args)]
pub(super) struct ExecArgs {
    #[arg(long)]
    oneshot: bool,
    #[arg(long, default_value = ".")]
    worktree: PathBuf,
    #[arg(long, default_value = "required")]
    enforcement: String,
    #[arg(long, default_value = "trusted")]
    taint: String,
    #[arg(required = true, last = true)]
    command: Vec<String>,
}

pub(super) fn run_exec(args: ExecArgs) -> Result<(), AcddError> {
    if !args.oneshot {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "acdd-gw exec requires --oneshot in SEC-001",
        ));
    }
    let enforcement = SandboxEnforcement::from_str(&args.enforcement)?;
    let taint = TaintClass::from_str(&args.taint)?;
    let decision = evaluate_guard(
        &GuardPolicy::default(),
        &GuardRequest {
            taint,
            effects: BTreeSet::from([GuardEffect::ProcessExec]),
        },
    );
    if decision.verdict != GuardVerdict::Allow {
        return Err(AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!(
                "guard PDP verdict {:?} blocked process_exec for taint {}",
                decision.verdict, decision.taint
            ),
        ));
    }
    let policy = SandboxPolicy::build(&args.worktree, enforcement, taint)?;
    let host_env: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os().collect();
    let (program, rest) = args.command.split_first().ok_or_else(|| {
        AcddError::new(ErrorCode::WorkflowSchemaInvalid, "missing command program")
    })?;
    let cmd = SandboxCommand {
        program: program.clone(),
        args: rest.to_vec(),
        env: scrub_env(&host_env, &policy.env_allowlist),
    };
    let output = default_sandbox_provider().spawn(&policy, &cmd)?;
    if output.exit_code != 0 {
        return Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("sandboxed process exited with status {}", output.exit_code),
        ));
    }
    Ok(())
}
