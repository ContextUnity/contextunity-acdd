//! `acdd-gw sandbox` subcommands.

use crate::sandbox::policy::{SandboxGitEntryKind, SandboxResourceLimits};
use crate::sandbox::{probe_host_sandbox, SandboxEnforcement, SandboxPolicy};
use acdd_core::contracts::guard::TaintClass;
use acdd_core::errors::{AcddError, ErrorCode};
use clap::{Args, Subcommand};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Args)]
pub(super) struct SandboxArgs {
    #[command(subcommand)]
    command: SandboxSubcommand,
}

#[derive(Debug, Subcommand)]
enum SandboxSubcommand {
    /// Probe host kernel sandbox capabilities and print remediation hints.
    Probe {
        #[arg(long)]
        json: bool,
        /// Optional worktree root to inspect resolved sandbox policy exclusions.
        #[arg(long)]
        worktree: Option<PathBuf>,
    },
}

#[derive(Serialize)]
struct PolicySummary {
    git_entry: SandboxGitEntryKind,
    denied_paths: Vec<PathBuf>,
    overmount_targets: Vec<PathBuf>,
    ro_toolchain_prefixes: Vec<PathBuf>,
    resource_limits: SandboxResourceLimits,
}

#[derive(Serialize)]
struct ProbeReport {
    #[serde(flatten)]
    capabilities: crate::sandbox::probe::SandboxCapabilities,
    #[serde(skip_serializing_if = "Option::is_none")]
    policy: Option<PolicySummary>,
}

pub(super) fn run_sandbox(args: SandboxArgs) -> Result<(), AcddError> {
    match args.command {
        SandboxSubcommand::Probe { json, worktree } => {
            let caps = probe_host_sandbox();
            let policy = match worktree {
                Some(path) => {
                    let built = SandboxPolicy::build(
                        &path,
                        SandboxEnforcement::Required,
                        TaintClass::Trusted,
                    )?;
                    Some(PolicySummary {
                        git_entry: built.exclusions.git_entry,
                        denied_paths: built.exclusions.denied_paths,
                        overmount_targets: built.exclusions.overmount_targets,
                        ro_toolchain_prefixes: built.ro_toolchain_prefixes,
                        resource_limits: built.resource_limits,
                    })
                }
                None => None,
            };
            if json {
                let report = ProbeReport {
                    capabilities: caps,
                    policy,
                };
                let text = serde_json::to_string_pretty(&report).map_err(|e| {
                    AcddError::new(
                        ErrorCode::GuardIsolationUnavailable,
                        format!("failed to serialize probe output: {e}"),
                    )
                })?;
                println!("{text}");
            } else {
                println!(
                    "os={:?} landlock={:?} userns={:?} seccomp={:?} seatbelt={:?}",
                    caps.os, caps.landlock_abi, caps.userns, caps.seccomp, caps.seatbelt
                );
                if let Some(p) = policy {
                    println!(
                        "git_entry={:?} denied={} overmounts={} toolchain_ro={}",
                        p.git_entry,
                        p.denied_paths.len(),
                        p.overmount_targets.len(),
                        p.ro_toolchain_prefixes.len()
                    );
                }
                for hint in &caps.hints {
                    println!("hint: {hint}");
                }
            }
            Ok(())
        }
    }
}
