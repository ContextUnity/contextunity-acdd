//! `acdd-gw exec --oneshot` CLI subcommand wired to guard PDP, `SandboxProvider`,
//! bounded output capture, process-tree kill, and host-verified `TreeOid` diff scanning.

use crate::exec::oneshot::{evaluate_exec_guard, run_oneshot, OneshotRequest};
use crate::sandbox::policy::{effective_toolchain_homes, SandboxResourceLimits};
use crate::sandbox::{
    default_sandbox_provider, scrub_env, SandboxCommand, SandboxEnforcement, SandboxPolicy,
};
use acdd_core::contracts::guard::{
    GuardDiffFindingKind, GuardPolicy, GuardVerdict, HiddenUnicodeKind, TaintClass,
};
use acdd_core::errors::{AcddError, ErrorCode};
use clap::Args;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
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
    #[arg(long)]
    timeout_ms: Option<u64>,
    #[arg(long)]
    max_stdout_bytes: Option<usize>,
    #[arg(long)]
    max_stderr_bytes: Option<usize>,
    #[arg(long)]
    json: bool,
    /// Internal child-wrapper entrypoint used by `exec::oneshot`.
    #[arg(long, hide = true)]
    sandbox_child: bool,
    /// Ephemeral scratch directory passed by parent to `--sandbox-child` (keeps host `HOME` for policy).
    #[arg(long, hide = true)]
    scratch_dir: Option<PathBuf>,
    /// Out-of-band pipe FD for reporting wrapper isolation failures without colliding with child exit codes.
    #[arg(long, hide = true)]
    error_fd: Option<i32>,
    #[arg(required = true, last = true)]
    command: Vec<String>,
}

fn split_command(command: &[String]) -> Result<(String, Vec<String>), AcddError> {
    let (program, rest) = command.split_first().ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "acdd-gw exec requires a command after --",
        )
    })?;
    Ok((program.clone(), rest.to_vec()))
}

fn hidden_unicode_label(kind: HiddenUnicodeKind) -> &'static str {
    match kind {
        HiddenUnicodeKind::ZeroWidth => "zero_width",
        HiddenUnicodeKind::BidiControl => "bidi_control",
        HiddenUnicodeKind::TagCharacter => "tag_character",
        HiddenUnicodeKind::InvalidUtf8InTextClaim => "invalid_utf8_in_text_claim",
    }
}

fn summarize_hidden_unicode(findings: &[acdd_core::contracts::guard::GuardDiffFinding]) -> String {
    let mut labels: Vec<&'static str> = findings
        .iter()
        .filter(|f| f.kind == GuardDiffFindingKind::HiddenUnicode)
        .filter_map(|f| {
            f.message
                .split_whitespace()
                .find_map(|tok| HiddenUnicodeKind::from_str(tok).ok())
                .map(hidden_unicode_label)
        })
        .collect();
    labels.sort_unstable();
    labels.dedup();
    if labels.is_empty() {
        String::new()
    } else {
        format!(" [unicode: {}]", labels.join(","))
    }
}

fn exit_code_from_i32(code: i32) -> ExitCode {
    drop(std::io::stdout().flush());
    drop(std::io::stderr().flush());
    let byte = u8::try_from(code.clamp(1, 255)).unwrap_or(1);
    ExitCode::from(byte)
}

fn run_sandbox_child(args: &ExecArgs) -> Result<(), AcddError> {
    #[cfg(unix)]
    {
        crate::exec::process_tree::ignore_sigterm();
        if let Some(fd) = args.error_fd {
            crate::exec::oneshot::seal_wrapper_error_fd(fd);
        }
    }
    match run_sandbox_child_inner(args) {
        Ok(code) => {
            #[cfg(unix)]
            if let Some(fd) = args.error_fd {
                crate::exec::oneshot::write_wrapper_frame(fd, &format!("OK:{code}"));
            }
            Ok(())
        }
        Err(err) => {
            #[cfg(unix)]
            if let Some(fd) = args.error_fd {
                crate::exec::oneshot::write_wrapper_frame(fd, &format!("ERR:{err}"));
            }
            Err(err)
        }
    }
}

fn run_sandbox_child_inner(args: &ExecArgs) -> Result<i32, AcddError> {
    #[cfg(target_os = "linux")]
    crate::exec::process_tree::enable_subreaper();
    let enforcement = SandboxEnforcement::from_str(&args.enforcement)?;
    let taint = TaintClass::from_str(&args.taint)?;
    let _ = evaluate_exec_guard(&GuardPolicy::default(), taint)?;
    // Policy MUST be built using the host's real HOME before child env overrides.
    let policy = SandboxPolicy::build(&args.worktree, enforcement, taint)?;
    let host_env: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os().collect();
    let mut child_env = scrub_env(&host_env, &policy.env_allowlist);
    if let Some(ref scratch) = args.scratch_dir {
        let host_home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        let (rustup_home, cargo_home) = effective_toolchain_homes(
            host_home.as_deref(),
            std::env::var_os("RUSTUP_HOME").as_deref(),
            std::env::var_os("CARGO_HOME").as_deref(),
        );
        let s = scratch.to_string_lossy().into_owned();
        child_env.retain(|(k, _)| k != "HOME" && k != "TMPDIR");
        child_env.push(("HOME".to_owned(), s.clone()));
        child_env.push(("TMPDIR".to_owned(), s));
        if let Some(p) = rustup_home.filter(|p| p.is_dir()) {
            child_env.retain(|(k, _)| k != "RUSTUP_HOME");
            child_env.push(("RUSTUP_HOME".to_owned(), p.to_string_lossy().into_owned()));
        }
        if let Some(p) = cargo_home.filter(|p| p.is_dir()) {
            child_env.retain(|(k, _)| k != "CARGO_HOME");
            child_env.push(("CARGO_HOME".to_owned(), p.to_string_lossy().into_owned()));
        }
    }
    let (program, rest) = split_command(&args.command)?;
    let out = default_sandbox_provider().spawn(
        &policy,
        &SandboxCommand {
            program,
            args: rest,
            env: child_env,
        },
    )?;
    Ok(out.exit_code)
}

pub(super) fn run_exec(args: ExecArgs) -> Result<ExitCode, AcddError> {
    if !args.oneshot {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "acdd-gw exec requires --oneshot in SEC-001",
        ));
    }
    if args.sandbox_child {
        return run_sandbox_child(&args).map(|()| ExitCode::SUCCESS);
    }
    let defaults = SandboxResourceLimits::default();
    let (program, rest) = split_command(&args.command)?;
    let req = OneshotRequest {
        worktree: args.worktree,
        enforcement: SandboxEnforcement::from_str(&args.enforcement)?,
        taint: TaintClass::from_str(&args.taint)?,
        timeout_ms: args.timeout_ms.unwrap_or(defaults.timeout_ms),
        max_stdout_bytes: args.max_stdout_bytes.unwrap_or(defaults.max_stdout_bytes),
        max_stderr_bytes: args.max_stderr_bytes.unwrap_or(defaults.max_stderr_bytes),
        json: args.json,
        program,
        args: rest,
    };
    let result = run_oneshot(&req)?;
    if req.json {
        let text = serde_json::to_string_pretty(&result)
            .map_err(|e| AcddError::new(ErrorCode::GuardIsolationUnavailable, e.to_string()))?;
        println!("{text}");
    } else {
        let io_err = |e| AcddError::new(ErrorCode::GuardIsolationUnavailable, format!("io: {e}"));
        std::io::stdout()
            .write_all(result.stdout.as_bytes())
            .map_err(io_err)?;
        std::io::stderr()
            .write_all(result.stderr.as_bytes())
            .map_err(io_err)?;
    }
    if result.timed_out {
        return Err(AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!(
                "oneshot command timed out after {}ms (process tree killed)",
                req.timeout_ms
            ),
        ));
    }
    if result.diff_verdict != GuardVerdict::Allow {
        let note = summarize_hidden_unicode(&result.diff_report.findings);
        return Err(AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!(
                "post-exec guard diff verdict {} ({} findings){note}",
                result.diff_verdict, result.diff_findings
            ),
        ));
    }
    if result.exit_code != 0 {
        return Ok(exit_code_from_i32(result.exit_code));
    }
    Ok(ExitCode::SUCCESS)
}
