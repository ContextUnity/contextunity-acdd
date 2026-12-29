//! Sandboxed oneshot execution runner with guard PDP enforcement, bounded stdout/stderr
//! capture, process-tree termination on timeout/drop, RAII scratch cleanup, and host-verified
//! `TreeOid` + control-plane diff scanning.

use super::process_tree::kill_process_tree;
use super::tree_snapshot::{capture_working_tree_and_diff, EphemeralScratchDir};
use crate::sandbox::policy::SandboxValidation;
use crate::sandbox::{default_sandbox_provider, scrub_env, SandboxEnforcement, SandboxPolicy};
use acdd_core::contracts::guard::{
    evaluate_guard, GuardDecision, GuardDiffReport, GuardEffect, GuardPolicy, GuardRequest,
    GuardRule, GuardRuleId, GuardRuleKind, GuardVerdict, TaintClass,
};
use acdd_core::errors::{AcddError, ErrorCode};
use serde::Serialize;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const ONESHOT_SCHEMA_VERSION: u32 = 1;
const KILL_GRACE: Duration = Duration::from_millis(250);
const POLL_INTERVAL: Duration = Duration::from_millis(15);

#[cfg(unix)]
static CANCEL_SIGNAL: AtomicI32 = AtomicI32::new(0);
#[cfg(unix)]
static ACTIVE_PGID: AtomicI32 = AtomicI32::new(0);

#[cfg(unix)]
fn install_cancel_handlers() {
    extern "C" fn handle(sig: libc::c_int) {
        CANCEL_SIGNAL.store(sig, Ordering::Release);
        let pgid = ACTIVE_PGID.load(Ordering::Acquire);
        if pgid > 0 {
            // SAFETY: kill(-pgid, SIGTERM) is async-signal-safe.
            unsafe {
                let _ = libc::kill(-pgid, libc::SIGTERM);
            }
        }
    }
    CANCEL_SIGNAL.store(0, Ordering::Release);
    // SAFETY: `handle` is async-signal-safe and only touches atomics + kill.
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = handle as *const () as usize;
        sa.sa_flags = libc::SA_RESTART;
        let _ = libc::sigemptyset(&mut sa.sa_mask);
        let _ = libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
        let _ = libc::sigaction(libc::SIGINT, &sa, std::ptr::null_mut());
        let _ = libc::sigaction(libc::SIGHUP, &sa, std::ptr::null_mut());
    }
}

/// Set `FD_CLOEXEC` on the wrapper error pipe FD so sandboxed children never inherit it.
#[cfg(unix)]
pub(crate) fn seal_wrapper_error_fd(fd: i32) {
    // SAFETY: `fcntl(F_SETFD, FD_CLOEXEC)` only mutates descriptor flags on the wrapper FD.
    unsafe {
        let _ = libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
    }
}

/// Write a sealed control frame (`OK:<code>` or `ERR:<msg>`) to the out-of-band parent pipe.
#[cfg(unix)]
pub(crate) fn write_wrapper_frame(fd: i32, frame: &str) {
    use std::os::unix::io::FromRawFd;
    // SAFETY: `fd` is owned exclusively by the wrapper for the lifetime of this process.
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    let bytes = frame.as_bytes();
    drop(file.write_all(&bytes[..bytes.len().min(4096)]));
}

#[cfg(unix)]
fn parse_wrapper_outcome(raw: &[u8], status: std::process::ExitStatus) -> Result<i32, String> {
    let text = String::from_utf8_lossy(raw);
    let trimmed = text.trim();
    if let Some(msg) = trimmed.strip_prefix("ERR:") {
        return Err(msg.trim().to_owned());
    }
    if let Some(code_s) = trimmed.strip_prefix("OK:") {
        if status.success() {
            if let Ok(code) = code_s.trim().parse::<i32>() {
                return Ok(code);
            }
        }
    }
    Err(format!("sandbox wrapper terminated abnormally ({status})"))
}

#[cfg(unix)]
fn create_wrapper_error_pipe() -> Result<(std::fs::File, std::fs::File, libc::c_int), AcddError> {
    use std::os::unix::io::FromRawFd;
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: `fds` is a valid 2-element stack array.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(gw_err(format!(
            "create wrapper error pipe: {}",
            std::io::Error::last_os_error()
        )));
    }
    seal_wrapper_error_fd(fds[0]);
    seal_wrapper_error_fd(fds[1]);
    // SAFETY: `pipe` returned two valid, freshly opened file descriptors.
    let (read_end, write_end) = unsafe {
        (
            std::fs::File::from_raw_fd(fds[0]),
            std::fs::File::from_raw_fd(fds[1]),
        )
    };
    Ok((read_end, write_end, fds[1]))
}

/// Inputs for a single sandboxed oneshot execution.
pub(crate) struct OneshotRequest {
    pub worktree: PathBuf,
    pub enforcement: SandboxEnforcement,
    pub taint: TaintClass,
    pub timeout_ms: u64,
    pub max_stdout_bytes: usize,
    pub max_stderr_bytes: usize,
    pub json: bool,
    pub program: String,
    pub args: Vec<String>,
}

/// Structured execution receipt emitted by `acdd-gw exec --oneshot`.
#[derive(Debug, Serialize)]
pub(crate) struct OneshotResult {
    pub schema_version: u32,
    pub exit_code: i32,
    pub timed_out: bool,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub verdict: GuardVerdict,
    pub matched_rules: BTreeSet<GuardRuleId>,
    pub pre_tree_oid: String,
    pub post_tree_oid: String,
    pub tree_oid: String,
    pub diff_verdict: GuardVerdict,
    pub diff_findings: usize,
    pub diff_report: GuardDiffReport,
    pub stdout: String,
    pub stderr: String,
}

struct TreeKillGuard {
    pid: u32,
    active: bool,
}

impl Drop for TreeKillGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        ACTIVE_PGID.store(0, Ordering::Release);
        if self.active {
            if let Err(e) = kill_process_tree(self.pid, Some(self.pid), KILL_GRACE, false) {
                eprintln!("acdd-gw: warning: process-tree kill on drop incomplete: {e}");
            }
        }
    }
}

fn gw_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::GuardIsolationUnavailable, msg)
}

fn describe_matched_rule(policy: &GuardPolicy, id: &GuardRuleId) -> String {
    let found: Option<&GuardRule> = policy.rules.iter().find(|r| &r.id == id);
    match found {
        Some(rule) => {
            let kind = match rule.kind {
                GuardRuleKind::Floor => "floor",
                GuardRuleKind::Allow => "allow",
            };
            format!("{id}({kind})")
        }
        None => id.to_string(),
    }
}

/// Evaluate `ProcessExec` against `policy` and fail closed when the verdict is not `Allow`.
pub(crate) fn evaluate_exec_guard(
    policy: &GuardPolicy,
    taint: TaintClass,
) -> Result<GuardDecision, AcddError> {
    let decision = evaluate_guard(
        policy,
        &GuardRequest {
            taint,
            effects: BTreeSet::from([GuardEffect::ProcessExec]),
        },
    );
    if decision.verdict != GuardVerdict::Allow {
        let rules: Vec<String> = decision
            .matched_rules
            .iter()
            .map(|id| describe_matched_rule(policy, id))
            .collect();
        return Err(gw_err(format!(
            "guard PDP verdict {} blocked {} for taint {} (rules: {})",
            decision.verdict,
            GuardEffect::ProcessExec,
            decision.taint,
            rules.join(", ")
        )));
    }
    Ok(decision)
}

fn drain_capped(mut reader: impl Read, max_bytes: usize) -> (Vec<u8>, bool) {
    let (mut kept, mut buf, mut truncated) =
        (Vec::with_capacity(max_bytes.min(8192)), [0u8; 8192], false);
    while let Ok(n) = reader.read(&mut buf) {
        if n == 0 {
            break;
        }
        let room = max_bytes.saturating_sub(kept.len());
        kept.extend_from_slice(&buf[..n.min(room)]);
        truncated |= n > room;
    }
    (kept, truncated)
}

fn spawn_wrapper(
    req: &OneshotRequest,
    policy: &SandboxPolicy,
    scratch: &EphemeralScratchDir,
) -> Result<(std::process::Child, Option<std::fs::File>), AcddError> {
    let exe = std::env::current_exe().map_err(|e| gw_err(format!("resolve acdd-gw: {e}")))?;
    let host_env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    let scrubbed = scrub_env(&host_env, &policy.env_allowlist);
    let enf = match req.enforcement {
        SandboxEnforcement::Required => "required",
        SandboxEnforcement::Advisory => "advisory",
    };
    #[cfg(unix)]
    let (err_read, err_write, write_fd) = create_wrapper_error_pipe()?;
    let mut cmd = Command::new(exe);
    cmd.args(["exec", "--oneshot", "--sandbox-child", "--worktree"])
        .arg(&policy.worktree_root)
        .arg("--scratch-dir")
        .arg(scratch.path());
    #[cfg(unix)]
    cmd.arg("--error-fd").arg(write_fd.to_string());
    cmd.args([
        "--enforcement",
        enf,
        "--taint",
        &req.taint.to_string(),
        "--",
        &req.program,
    ])
    .args(&req.args)
    .current_dir(&policy.worktree_root)
    .env_clear()
    .envs(scrubbed.iter().map(|(k, v)| (k.as_str(), v.as_str())))
    .env("TMPDIR", scratch.path())
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
        // SAFETY: clearing FD_CLOEXEC in pre_exec lets the wrapper inherit its out-of-band error pipe.
        unsafe {
            cmd.pre_exec(move || {
                if libc::fcntl(write_fd, libc::F_SETFD, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    let child = cmd
        .spawn()
        .map_err(|e| gw_err(format!("spawn wrapper: {e}")))?;
    #[cfg(unix)]
    {
        drop(err_write);
        Ok((child, Some(err_read)))
    }
    #[cfg(not(unix))]
    Ok((child, None))
}

/// Run a sandboxed oneshot command with output caps, tree kill, scratch cleanup, and `TreeOid`.
pub(crate) fn run_oneshot(req: &OneshotRequest) -> Result<OneshotResult, AcddError> {
    let decision = evaluate_exec_guard(&GuardPolicy::default(), req.taint)?;
    let mut policy = SandboxPolicy::build(&req.worktree, req.enforcement, req.taint)?;
    policy.resource_limits.timeout_ms = req.timeout_ms;
    policy.resource_limits.max_stdout_bytes = req.max_stdout_bytes;
    policy.resource_limits.max_stderr_bytes = req.max_stderr_bytes;

    let provider = default_sandbox_provider();
    let caps = provider.probe();
    let validation = policy.validate_against(&caps)?;
    #[cfg(target_os = "linux")]
    let pid_ns_enforced = caps.userns == crate::sandbox::probe::UserNsStatus::Available;
    #[cfg(not(target_os = "linux"))]
    let pid_ns_enforced = false;
    if matches!(validation, SandboxValidation::AdvisoryDegraded(_)) && cfg!(target_os = "macos") {
        return Err(gw_err(
            "advisory mode: macOS sandbox-exec unavailable; refusing unconfined exec",
        ));
    }

    if !policy.worktree_root.join(".git").exists() {
        return Err(gw_err(format!(
            "worktree '{}' must be a git repository root containing .git",
            policy.worktree_root.display()
        )));
    }
    let pre_tree_oid = capture_working_tree_and_diff(&policy.worktree_root, req.taint)?
        .tree_oid
        .as_ref()
        .to_owned();

    #[cfg(unix)]
    install_cancel_handlers();
    #[cfg(target_os = "linux")]
    super::process_tree::enable_subreaper();
    let scratch = EphemeralScratchDir::create(&policy.worktree_root)?;
    let (mut child, err_pipe_read) = spawn_wrapper(req, &policy, &scratch)?;
    #[cfg(unix)]
    if let Ok(pgid) = i32::try_from(child.id()) {
        ACTIVE_PGID.store(pgid, Ordering::Release);
    }
    let mut guard = TreeKillGuard {
        pid: child.id(),
        active: true,
    };
    let (out_cap, err_cap) = (req.max_stdout_bytes, req.max_stderr_bytes);
    let (out_pipe, err_pipe) = (child.stdout.take(), child.stderr.take());
    let (out_tx, out_rx) = mpsc::channel();
    let (err_tx, err_rx) = mpsc::channel();
    thread::spawn(move || {
        drop(out_tx.send(out_pipe.map_or((Vec::new(), false), |p| drain_capped(p, out_cap))));
    });
    thread::spawn(move || {
        drop(err_tx.send(err_pipe.map_or((Vec::new(), false), |p| drain_capped(p, err_cap))));
    });

    let deadline = Instant::now() + Duration::from_millis(req.timeout_ms);
    let mut cancelled_sig = 0;
    let exited = loop {
        #[cfg(unix)]
        {
            let sig = CANCEL_SIGNAL.load(Ordering::Acquire);
            if sig != 0 {
                cancelled_sig = sig;
                break None;
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() >= deadline => break None,
            Ok(None) => thread::sleep(POLL_INTERVAL),
            Err(e) => return Err(gw_err(format!("poll sandboxed process: {e}"))),
        }
    };
    let (status, mut timed_out, reported_code) = match exited {
        Some(status) => {
            #[cfg(unix)]
            let outcome = {
                let mut raw = Vec::new();
                if let Some(f) = err_pipe_read {
                    drop(f.take(4096).read_to_end(&mut raw));
                }
                parse_wrapper_outcome(&raw, status)
            };
            #[cfg(not(unix))]
            let outcome: Result<i32, String> = Ok(status.code().unwrap_or(128));
            match outcome {
                Ok(code) => (status, false, Some(code)),
                Err(msg) => {
                    drop(kill_process_tree(
                        std::process::id(),
                        Some(child.id()),
                        KILL_GRACE,
                        true,
                    ));
                    guard.active = false;
                    #[cfg(unix)]
                    ACTIVE_PGID.store(0, Ordering::Release);
                    drop(scratch);
                    return Err(gw_err(msg));
                }
            }
        }
        None => {
            let kill_res = kill_process_tree(child.id(), Some(child.id()), KILL_GRACE, false);
            let status = child
                .wait()
                .map_err(|e| gw_err(format!("wait killed process: {e}")))?;
            kill_res.map_err(|e| gw_err(format!("process-tree kill incomplete: {e}")))?;
            (status, cancelled_sig == 0, None)
        }
    };
    if cancelled_sig != 0 {
        drop(kill_process_tree(
            std::process::id(),
            Some(child.id()),
            KILL_GRACE,
            true,
        ));
        guard.active = false;
        drop(scratch);
        #[cfg(unix)]
        ACTIVE_PGID.store(0, Ordering::Release);
        std::process::exit(128 + cancelled_sig);
    }

    let recv_with_deadline =
        |rx: mpsc::Receiver<(Vec<u8>, bool)>| -> Result<(Vec<u8>, bool), bool> {
            rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|_| true)
        };
    let out_pair = recv_with_deadline(out_rx);
    let err_pair = recv_with_deadline(err_rx);
    timed_out |= out_pair.is_err() || err_pair.is_err();
    guard.active = false;
    #[cfg(unix)]
    ACTIVE_PGID.store(0, Ordering::Release);
    if timed_out || !pid_ns_enforced {
        kill_process_tree(std::process::id(), Some(child.id()), KILL_GRACE, true)
            .map_err(|e| gw_err(format!("process-tree cleanup incomplete: {e}")))?;
    }
    let (stdout_bytes, stdout_truncated) = out_pair.unwrap_or_else(|_| (Vec::new(), true));
    let (stderr_bytes, stderr_truncated) = err_pair.unwrap_or_else(|_| (Vec::new(), true));
    let worktree_root = policy.worktree_root.clone();
    drop(scratch);

    let snap = capture_working_tree_and_diff(&worktree_root, req.taint)?;
    let post_tree_oid = snap.tree_oid.as_ref().to_owned();
    let diff_verdict = snap.report.verdict;
    let diff_findings = snap.report.findings.len();

    Ok(OneshotResult {
        schema_version: ONESHOT_SCHEMA_VERSION,
        exit_code: reported_code.unwrap_or_else(|| status.code().unwrap_or(128)),
        timed_out,
        stdout_truncated,
        stderr_truncated,
        verdict: decision.verdict,
        matched_rules: decision.matched_rules,
        pre_tree_oid,
        post_tree_oid: post_tree_oid.clone(),
        tree_oid: post_tree_oid,
        diff_verdict,
        diff_findings,
        diff_report: snap.report,
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
    })
}
